//! 分離のモデルの小さな一覧と、GPU の調べの答えと分離の振る舞いを決められる `VocalSeparator` の偽物。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vox_analysis::AnalysisProgress;
use vox_io::{WavBodyError, WavChunk, WavFormat, WavSamples, WavSpec, write_wav};
use vox_model::{SeparationModel, SeparationModelFile, SourceHash};

use crate::test_doubles::stop::{StopHandle, StopPoint};
use crate::vocal_separator::{
    GpuAdapter, SeparationDevice, SeparationError, SeparationRequest, VocalSeparator,
};

/// `SEPARATION_MODELS` と同じ組み立て (CPU で動く 2 ファイルと、GPU が要る 1 ファイル) の小さな一覧。
/// ファイルの中身は `small_content`。
pub const SMALL_MODELS: &[SeparationModel] = &[
    SeparationModel {
        id: "small-distilled",
        setting_name: "distilled",
        display_name: "蒸留版",
        size_label: "1 MB",
        author: "test",
        license: "Apache-2.0",
        source: "huggingface.co/test/small-distilled",
        revision: "r1",
        min_gpu_bytes: 3_000_000_000,
        runs_on_cpu: true,
        files: &[
            SeparationModelFile {
                name: "core.onnx",
                bytes: 14,
                sha256: "e3e2a22dedfe365268506c2d0f776fe414737e3ee0fb3693f1aa56105efc0f7b",
            },
            SeparationModelFile {
                name: "core.onnx.data",
                bytes: 19,
                sha256: "9cc040ef26dc15e74b24c42296ce611045aa890a3ed899bb949bc8f13a2fdfbd",
            },
        ],
    },
    SeparationModel {
        id: "small-full",
        setting_name: "full",
        display_name: "本家版",
        size_label: "2 MB",
        author: "test",
        license: "MIT",
        source: "huggingface.co/test/small-full",
        revision: "r2",
        min_gpu_bytes: 6_000_000_000,
        runs_on_cpu: false,
        files: &[SeparationModelFile {
            name: "full.onnx",
            bytes: 10,
            sha256: "cafd2b9b01ab6c070c62e139f5b12a72ab2e610cd8345c9279d84bfa161a315e",
        }],
    },
];

/// `SMALL_MODELS` のファイル `name` の中身。
pub fn small_content(name: &str) -> &'static [u8] {
    match name {
        "core.onnx" => b"distilled core",
        "core.onnx.data" => b"distilled core data",
        "full.onnx" => b"full model",
        _ => b"",
    }
}

/// `SMALL_MODELS` の `model` のファイルを、モデルのフォルダ `dir` に置く。
pub fn place_small_model(dir: &Path, model: &SeparationModel) {
    std::fs::create_dir_all(dir).expect("モデルのフォルダを作れる");
    for file in model.files {
        std::fs::write(dir.join(file.name), small_content(file.name)).expect("モデルを置ける");
    }
}

/// 偽物のボーカルの出力の 4 フレーム (どのチャンネルも同じ値)。
pub const FAKE_VOCALS: [f32; 4] = [0.25, -0.25, 0.125, 0.0];
/// 偽物のカラオケの出力の 4 フレーム。
pub const FAKE_INSTRUMENTAL: [f32; 4] = [0.5, -0.5, 0.25, 0.0];

/// 分離の 1 回の振る舞い。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SeparateStep {
    Fail(SeparationError),
    /// 割合を報告してから失敗する。
    FailAfter(f64, SeparationError),
    /// 2 つの WAV を書いて成功する。
    Succeed,
    /// 成功と答えるが、出力の WAV を残さない。
    SucceedWithoutFiles,
    /// 成功と答えるが、出力は WAV ではない。
    SucceedWithBrokenFiles,
    Panic,
}

/// 分離を呼ばれた 1 回分の内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparationCall {
    pub model: &'static str,
    pub device: SeparationDevice,
    pub origin: SourceHash,
    pub input: PathBuf,
    pub vocals: PathBuf,
    pub instrumental: PathBuf,
    /// 呼ばれた時点で、出力の場所にファイルがあったか。
    pub found_outputs: bool,
}

#[derive(Default)]
struct Separations {
    steps: VecDeque<SeparateStep>,
    /// 次の呼び出しを、この割合を報告した所で止める。
    hold: Option<(f64, StopPoint)>,
    /// 次の呼び出しを、キャンセルに気付いた後でもう一度止める。
    linger: Option<StopPoint>,
    calls: Vec<SeparationCall>,
    /// `Succeed` のボーカルの出力 (`None` は `FAKE_VOCALS`)。
    vocals: Option<Vec<f32>>,
    running: usize,
    most_running: usize,
}

/// GPU の調べの答えと、分離の振る舞いを決めた偽物。
pub struct FakeSeparator {
    /// `None` なら調べが panic する。
    answer: Option<Result<Option<GpuAdapter>, SeparationError>>,
    /// 立っている間は、調べが戻らない。 キャンセルでは戻る。
    held: AtomicBool,
    probes: AtomicUsize,
    separations: Mutex<Separations>,
}

impl FakeSeparator {
    pub fn answering(answer: Result<Option<GpuAdapter>, SeparationError>) -> Arc<FakeSeparator> {
        FakeSeparator::new(Some(answer))
    }

    /// 専用メモリが `dedicated_bytes` の GPU がある PC。
    pub fn with_gpu(dedicated_bytes: u64) -> Arc<FakeSeparator> {
        FakeSeparator::answering(Ok(Some(GpuAdapter {
            name: "Test GPU".to_string(),
            dedicated_bytes,
        })))
    }

    pub fn panicking() -> Arc<FakeSeparator> {
        FakeSeparator::new(None)
    }

    fn new(answer: Option<Result<Option<GpuAdapter>, SeparationError>>) -> Arc<FakeSeparator> {
        Arc::new(FakeSeparator {
            answer,
            held: AtomicBool::new(false),
            probes: AtomicUsize::new(0),
            separations: Mutex::default(),
        })
    }

    fn separations_state(&self) -> MutexGuard<'_, Separations> {
        self.separations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// 以後の分離の振る舞い。 呼ばれた順に使い、なくなれば `Succeed`。
    pub fn plan_separations(&self, steps: impl IntoIterator<Item = SeparateStep>) {
        self.separations_state().steps.extend(steps);
    }

    /// 以後の `Succeed` のボーカルの出力を `samples` にする (どのチャンネルも同じ値)。
    pub fn set_vocals(&self, samples: Vec<f32>) {
        self.separations_state().vocals = Some(samples);
    }

    /// 次の分離を、割合 `fraction` を報告した所で止める。 キャンセルでは戻る。
    pub fn hold_separation_at(&self, fraction: f64) -> StopHandle {
        let (point, handle) = StopPoint::new();
        self.separations_state().hold = Some((fraction, point));
        handle
    }

    /// 次の分離が、止まっている間のキャンセルに気付いたら、戻る前にもう一度止める (終わりに時間のかかるプロセス)。
    pub fn linger_after_cancel(&self) -> StopHandle {
        let (point, handle) = StopPoint::new();
        self.separations_state().linger = Some(point);
        handle
    }

    /// 分離を呼ばれた内容 (呼ばれた順)。
    pub fn separations(&self) -> Vec<SeparationCall> {
        self.separations_state().calls.clone()
    }

    /// 同時に動いていた分離の最大の数。
    pub fn most_running_at_once(&self) -> usize {
        self.separations_state().most_running
    }

    /// 以後の調べを、`release` まで戻さない。
    pub fn hold(&self) {
        self.held.store(true, Ordering::SeqCst);
    }

    pub fn release(&self) {
        self.held.store(false, Ordering::SeqCst);
    }

    /// 調べを呼ばれた回数。
    pub fn probe_count(&self) -> usize {
        self.probes.load(Ordering::SeqCst)
    }
}

impl VocalSeparator for FakeSeparator {
    fn probe(
        &self,
        progress: &dyn AnalysisProgress,
    ) -> Result<Option<GpuAdapter>, SeparationError> {
        self.probes.fetch_add(1, Ordering::SeqCst);
        let started = Instant::now();
        while self.held.load(Ordering::SeqCst) {
            if progress.is_cancelled() {
                return Err(SeparationError::Cancelled);
            }
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "止めた調べが再開されない"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        match &self.answer {
            Some(answer) => answer.clone(),
            None => panic!("GPU の調べの panic (テスト)"),
        }
    }

    fn separate(
        &self,
        request: &SeparationRequest<'_>,
        progress: &dyn AnalysisProgress,
    ) -> Result<(), SeparationError> {
        let (step, hold, linger, vocals) = {
            let mut state = self.separations_state();
            state.calls.push(SeparationCall {
                model: request.model.id,
                device: request.device,
                origin: request.origin,
                input: request.input.to_path_buf(),
                vocals: request.vocals.to_path_buf(),
                instrumental: request.instrumental.to_path_buf(),
                found_outputs: request.vocals.exists() || request.instrumental.exists(),
            });
            state.running += 1;
            state.most_running = state.most_running.max(state.running);
            let step = state.steps.pop_front().unwrap_or(SeparateStep::Succeed);
            let vocals = state.vocals.clone();
            (step, state.hold.take(), state.linger.take(), vocals)
        };
        // panic でも数を戻す
        let _running = Running(self);
        let vocals = vocals.as_deref().unwrap_or(&FAKE_VOCALS);
        let result = run_step(request, progress, step, hold, vocals);
        if result == Err(SeparationError::Cancelled)
            && let Some(linger) = linger
        {
            linger.stop();
        }
        result
    }
}

/// 動いている分離 1 つ分の数。 捨てると減らす。
struct Running<'a>(&'a FakeSeparator);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.separations_state().running -= 1;
    }
}

fn run_step(
    request: &SeparationRequest<'_>,
    progress: &dyn AnalysisProgress,
    step: SeparateStep,
    hold: Option<(f64, StopPoint)>,
    vocals: &[f32],
) -> Result<(), SeparationError> {
    // 本物は入力を書いてから起動し、出力は書き進めるので、途中のファイルを置いておく
    for path in [request.input, request.vocals, request.instrumental] {
        std::fs::write(path, b"partial").map_err(|_| SeparationError::Output)?;
    }
    if let Some((fraction, point)) = hold {
        progress.report(fraction);
        point.stop_unless(|| progress.is_cancelled());
    }
    if progress.is_cancelled() {
        return Err(SeparationError::Cancelled);
    }
    match step {
        SeparateStep::Fail(error) => return Err(error),
        SeparateStep::FailAfter(fraction, error) => {
            progress.report(fraction);
            return Err(error);
        }
        // 途中のファイルのままにする
        SeparateStep::SucceedWithBrokenFiles => {}
        SeparateStep::SucceedWithoutFiles => {
            for path in [request.vocals, request.instrumental] {
                std::fs::remove_file(path).map_err(|_| SeparationError::Output)?;
            }
        }
        SeparateStep::Succeed => {
            write_fake_output(request.vocals, request, vocals)?;
            write_fake_output(request.instrumental, request, &FAKE_INSTRUMENTAL)?;
        }
        SeparateStep::Panic => panic!("分離の panic (テスト)"),
    }
    progress.report(1.0);
    Ok(())
}

/// 本物と同じく、分離元のハッシュとモデルの識別子を独自のチャンクに入れた WAV を書く。
fn write_fake_output(
    path: &Path,
    request: &SeparationRequest<'_>,
    frames: &[f32],
) -> Result<(), SeparationError> {
    let spec = WavSpec {
        sample_rate: request.sample_rate,
        channels: request.channels,
        format: WavFormat::Float32,
        frames: frames.len() as u64,
    };
    let body = format!(
        r#"{{"from":"{}","model":"{}"}}"#,
        request.origin, request.model.id
    );
    let chunk = WavChunk {
        id: *b"utsp",
        body: body.as_bytes(),
    };
    let samples: Vec<f32> = frames
        .iter()
        .flat_map(|&value| std::iter::repeat_n(value, usize::from(request.channels)))
        .collect();
    write_wav(path, &spec, Some(&chunk), |writer| {
        writer.write(WavSamples::Float(&samples))?;
        Ok::<(), WavBodyError<()>>(())
    })
    .map_err(|_| SeparationError::Output)
}
