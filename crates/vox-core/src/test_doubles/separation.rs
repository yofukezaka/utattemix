//! 分離のモデルの小さな一覧と、GPU の調べの答えを決められる `VocalSeparator` の偽物。

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use vox_analysis::AnalysisProgress;
use vox_model::{SeparationModel, SeparationModelFile};

use crate::vocal_separator::{GpuAdapter, SeparationError, SeparationRequest, VocalSeparator};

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

/// GPU の調べの答えを決めた偽物。 分離はしない。
pub struct FakeSeparator {
    /// `None` なら調べが panic する。
    answer: Option<Result<Option<GpuAdapter>, SeparationError>>,
    /// 立っている間は、調べが戻らない。 キャンセルでは戻る。
    held: AtomicBool,
    probes: AtomicUsize,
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
        })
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
        _request: &SeparationRequest<'_>,
        _progress: &dyn AnalysisProgress,
    ) -> Result<(), SeparationError> {
        Err(SeparationError::Other)
    }
}
