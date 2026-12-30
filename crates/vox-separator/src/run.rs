//! 引数を受けてから終了コードを返すまでの流れ。

use std::cell::OnceCell;
use std::convert::Infallible;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use serde_json::json;
use vox_io::{
    AudioFormat, DecodeSink, Decoder, DefaultDecoder, SinkError, WavChunk, WavFormat, WavSamples,
    WavSpec, check_format, write_wav,
};
use vox_model::SeparationModel;

use crate::adapter::select_adapter;
use crate::backend::{Backend, Device, ModelRunner};
use crate::cli::{self, Command, DeviceChoice, Request};
use crate::convert::{from_model_output, make_stems, sanitize, to_model_input};
use crate::layout::ModelLayout;
use crate::pipeline::{SeparateError, segment_count, separate_stereo};
use crate::protocol::{
    Failure, FailureKind, done_line, error_line, gpu_line, progress_line, write_line,
};

/// 出力の WAV で、分離元とモデルを入れる独自のチャンクの名前。
const ORIGIN_CHUNK_ID: [u8; 4] = *b"utsp";
/// 出力の WAV に一度に渡すサンプル数。 どちらのチャンネル数でもフレームの途中で切れない数。
const WRITE_SAMPLES: usize = 8 * 1024;

/// `args` はプログラムの名前を除いたもの。 戻り値は終了コード。
pub fn run(
    args: impl Iterator<Item = OsString>,
    backend: &dyn Backend,
    stdout: &mut dyn Write,
) -> u8 {
    let Err(failure) = execute(args, backend, stdout) else {
        return 0;
    };
    match write_line(stdout, &error_line(&failure)) {
        Ok(()) => failure.kind.exit_code(),
        // アプリに行が届かないときは、もとの種類でなく `other` で終える
        Err(unreported) => unreported.kind.exit_code(),
    }
}

fn execute(
    args: impl Iterator<Item = OsString>,
    backend: &dyn Backend,
    stdout: &mut dyn Write,
) -> Result<(), Failure> {
    let command = cli::parse(args)?;
    // DLL がないことを、この後の GPU の失敗と取り違えないために先に確かめる
    backend
        .check_runtime()
        .map_err(|message| Failure::new(FailureKind::Runtime, message))?;
    match command {
        Command::Probe => probe(backend, stdout),
        Command::Separate(request) => separate(&request, backend, stdout),
    }
}

fn probe(backend: &dyn Backend, stdout: &mut dyn Write) -> Result<(), Failure> {
    let adapters = backend.adapters().unwrap_or_else(|message| {
        // `eprintln!` は書けないと panic する
        let _ = writeln!(io::stderr(), "cannot list the GPUs: {message}");
        Vec::new()
    });
    write_line(stdout, &gpu_line(select_adapter(&adapters)))
}

fn separate(
    request: &Request,
    backend: &dyn Backend,
    stdout: &mut dyn Write,
) -> Result<(), Failure> {
    let Song {
        samples: mut mix,
        format,
    } = read_song(&request.input)?;
    sanitize(&mut mix);
    let model_input = to_model_input(&mix, format.sample_rate, format.channels);
    // 区間のほかに、モデルの読み込みと出力の書き込みを 1 つずつ数える
    let total = segment_count(request.layout, model_input[0].len()) + 2;
    write_line(stdout, &progress_line(0, total))?;

    let device = choose_device(request.model, request.device, backend)?;
    let mut runner = backend.open(request.model, request.layout, &request.model_dir, device)?;
    write_line(stdout, &progress_line(1, total))?;

    // 長い曲で最大のメモリを抑えるため、44.1 kHz の音は使い終えたところで手放す
    let vocals = {
        let separated = separate_song(model_input, request.layout, runner.as_mut(), stdout, total)?;
        from_model_output(
            &separated,
            format.sample_rate,
            format.channels,
            mix.len() / usize::from(format.channels),
        )
    };
    let stems = make_stems(&mix, &vocals);

    let body = json!({"from": request.origin.to_string(), "model": request.model.id}).to_string();
    let chunk = WavChunk {
        id: ORIGIN_CHUNK_ID,
        body: body.as_bytes(),
    };
    write_stem(&request.vocals, format, &chunk, &stems.vocals)?;
    write_stem(&request.instrumental, format, &chunk, &stems.instrumental)?;
    write_line(stdout, &progress_line(total, total))?;
    write_line(stdout, &done_line())
}

/// 原曲。 サンプルは交互に並べた列。
struct Song {
    samples: Vec<f32>,
    format: AudioFormat,
}

struct Collect {
    file_name: String,
    samples: Vec<f32>,
}

impl DecodeSink for Collect {
    fn format(&mut self, format: AudioFormat) -> Result<(), SinkError> {
        Ok(check_format(&self.file_name, &format)?)
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// 入力を読む。 返すサンプルは 1 フレーム以上。
fn read_song(path: &Path) -> Result<Song, Failure> {
    let failed = |reason: String| {
        Failure::new(
            FailureKind::Input,
            format!("cannot read {}: {reason}", path.display()),
        )
    };
    let mut file = File::open(path).map_err(|error| failed(error.to_string()))?;
    let len = file
        .metadata()
        .map_err(|error| failed(error.to_string()))?
        .len();
    let mut collect = Collect {
        file_name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        samples: Vec::new(),
    };
    let format = DefaultDecoder
        .decode(&mut file, len, &mut collect)
        .map_err(|error| failed(error.to_string()))?;
    if collect.samples.is_empty() {
        return Err(failed("no samples".to_owned()));
    }
    Ok(Song {
        samples: collect.samples,
        format,
    })
}

fn choose_device(
    model: &SeparationModel,
    choice: DeviceChoice,
    backend: &dyn Backend,
) -> Result<Device, Failure> {
    if choice == DeviceChoice::Cpu {
        return Ok(Device::Cpu);
    }
    let failed = |message: String| Failure::new(FailureKind::Gpu, message);
    let adapters = backend.adapters().map_err(failed)?;
    let adapter =
        select_adapter(&adapters).ok_or_else(|| failed("there is no usable GPU".to_owned()))?;
    // アプリが調べた後に GPU が変わることがあるので、ここでも下限を確かめる
    if !model.gpu_is_sufficient(adapter.dedicated_bytes) {
        return Err(failed(format!(
            "{} has {} bytes of dedicated memory, {} needs {}",
            adapter.name, adapter.dedicated_bytes, model.id, model.min_gpu_bytes
        )));
    }
    Ok(Device::Gpu(adapter.luid))
}

/// 44.1 kHz のステレオからボーカルを作り、区間を終えるたびに進み具合を書く。
fn separate_song(
    model_input: [Vec<f32>; 2],
    layout: &ModelLayout,
    runner: &mut dyn ModelRunner,
    stdout: &mut dyn Write,
    total: usize,
) -> Result<[Vec<f32>; 2], Failure> {
    let mut done = 1;
    // 書けなくなった (アプリが終わった) 後は、残りの区間を計算しない
    let unwritten = OnceCell::new();
    let separated = separate_stereo(
        &model_input,
        layout,
        &mut |input| match unwritten.get() {
            Some(failure) => Err(Failure::clone(failure)),
            None => runner.run(input),
        },
        &mut || {
            done += 1;
            if let Err(failure) = write_line(stdout, &progress_line(done, total)) {
                let _ = unwritten.set(failure);
            }
        },
    );
    if let Some(failure) = unwritten.into_inner() {
        return Err(failure);
    }
    separated.map_err(|error| match error {
        SeparateError::Model(failure) => failure,
        SeparateError::BadOutput(message) => Failure::new(FailureKind::Other, message),
    })
}

/// 16 bit の WAV を `path` に直接書く。 一時ファイルを使うと、途中で止められたときに、呼び出す側が
/// 知らない名前のファイルが残る。
fn write_stem(
    path: &Path,
    format: AudioFormat,
    chunk: &WavChunk<'_>,
    samples: &[i16],
) -> Result<(), Failure> {
    let spec = WavSpec {
        sample_rate: format.sample_rate,
        channels: format.channels,
        format: WavFormat::Int16,
        frames: (samples.len() / usize::from(format.channels)) as u64,
    };
    write_wav::<Infallible>(path, &spec, Some(chunk), |writer| {
        let mut wide = Vec::with_capacity(WRITE_SAMPLES);
        for piece in samples.chunks(WRITE_SAMPLES) {
            wide.clear();
            wide.extend(piece.iter().map(|&sample| i32::from(sample)));
            writer.write(WavSamples::Int(&wide))?;
        }
        Ok(())
    })
    .map_err(|error| {
        Failure::new(
            FailureKind::Output,
            format!("cannot write {}: {error:?}", path.display()),
        )
    })
}
