//! WAV の書き出しのジョブ (f146)。 足りない音を作る → 最大を測る (16・24 bit だけ) → 一時ファイルに書く →
//! 置き換える、の順に進む。 一時ファイルと後始末は vox-io の `export_wav` が持つ。
//!
//! 置き換えの直前に、書き出し先が使用中の音源かをもう一度調べ、置き換えが済むまで一覧のロックを持つ
//! (`docs/thoughts/2026-12-24-export-dest-in-use.md`)。

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vox_analysis::AnalysisProgress;
use vox_dsp::{Attenuation, PeakMeter, Quantizer, mix_to_mono};
use vox_engine::{ExportBlock, ExportMixError};
use vox_io::{FileOps, WavBodyError, WavExportError, WavSamples, WavWriter, export_wav};
use vox_model::Seconds;

use crate::export_audio::{ExportAudio, ExportAudioError, ExportMix};
use crate::export_request::{ExportFormat, PreparedExport};
use crate::files_in_use::{FilesInUse, LockRefusal};
use crate::job::{
    JobContext, JobDefinition, JobId, JobKind, JobOutcome, StageProgress, default_percent,
    file_name_of,
};
use crate::session::{Session, SessionEvent};

/// 段の重み。 音を作る、最大を測る、書く。
const RENDER_WEIGHT: f64 = 6.0;
const MEASURE_WEIGHT: f64 = 1.0;
const WRITE_WEIGHT: f64 = 3.0;

/// 音を作る段の番号。
const RENDER_STAGE: usize = 0;

/// 書き出しを始められない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartExportError {
    /// 書き出しがすでに動いている (キャンセルを要求して、結果を受け取る前のものも数える)。
    AlreadyRunning,
    /// 書き出し先が、使用中の音源のファイルである。
    SourceInUse,
}

/// 書き出しの失敗の原因。 トラックの名前は、内容を決めた時点のもの。
#[derive(Debug, Clone, PartialEq)]
pub enum ExportFailure {
    /// 編集があるのに、解析のデータがない。
    MissingAnalysis {
        track_name: String,
    },
    /// 音を作れなかった。 `at` は曲の頭からの時刻。
    RenderFailed {
        track_name: String,
        at: Seconds,
    },
    /// 書き出し先が、始めた後に使用中の音源になった。
    SourceInUse,
    /// 一時ファイルを書き込めない。
    Write,
    /// 書き出し先を置き換えられない。
    Replace,
    Other,
}

impl ExportFailure {
    /// ログの `error`。 トラックの名前は含めない。
    fn log_reason(&self) -> &'static str {
        match self {
            ExportFailure::MissingAnalysis { .. } => "missing analysis",
            ExportFailure::RenderFailed { .. } => "render failed",
            ExportFailure::SourceInUse => "destination in use",
            ExportFailure::Write => "write failed",
            ExportFailure::Replace => "replace failed",
            ExportFailure::Other => "other",
        }
    }
}

/// 書き出しの段の区切り。 テストが見分けて、処理を差し込む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportStep {
    /// 音を作る段の、進み具合の報告。
    Render,
    /// 測る段の、区切りの始め。
    Measure,
    /// 書く段の、区切りの始め。
    Write,
    /// 置き換えの直前の確認の始め。
    Replace,
    /// 一覧のロックを取った後、最後にキャンセルを確かめる前。
    Locked,
    /// 置き換えた後。
    Done,
}

/// テストが、書き出しの段の区切りごとに差し込む処理。
#[cfg(test)]
pub(crate) type ExportStepHook = Arc<dyn Fn(ExportStep, &JobContext) + Send + Sync>;

/// ジョブの結果。
pub(crate) enum ExportOutput {
    /// 書き出し先を置き換えた。 値は下げた量 (0.1 dB 単位)。
    Completed(Option<u32>),
    Failed(ExportFailure),
    Cancelled,
}

/// 途中でやめる理由。
enum Halt {
    Cancelled,
    Failed(ExportFailure),
}

impl From<ExportAudioError> for Halt {
    fn from(error: ExportAudioError) -> Halt {
        let (track, at, failure) = match error {
            ExportAudioError::MissingAnalysis { track, name, at } => (
                track,
                at,
                ExportFailure::MissingAnalysis { track_name: name },
            ),
            ExportAudioError::RenderFailed { track, name, at } => (
                track,
                at,
                ExportFailure::RenderFailed {
                    track_name: name,
                    at,
                },
            ),
            ExportAudioError::Cancelled => return Halt::Cancelled,
        };
        // トラックは番号で書く (名前は書かない)。 `at` は曲の頭からの秒
        tracing::warn!(track = track.0, at = at.0, "export audio not built");
        Halt::Failed(failure)
    }
}

impl From<ExportMixError> for Halt {
    fn from(error: ExportMixError) -> Halt {
        tracing::warn!(error = ?error, "export mix failed");
        Halt::Failed(ExportFailure::Other)
    }
}

impl From<WavExportError<Halt>> for Halt {
    fn from(error: WavExportError<Halt>) -> Halt {
        let failure = match error {
            WavExportError::Stopped(halt) => return halt,
            WavExportError::Write(error) => {
                tracing::warn!(error = %error, "export write failed");
                ExportFailure::Write
            }
            WavExportError::Replace(error) => {
                tracing::warn!(error = %error, "export replace failed");
                ExportFailure::Replace
            }
            WavExportError::FrameCount { expected, actual } => {
                tracing::warn!(expected, actual, "export frame count mismatch");
                ExportFailure::Other
            }
            WavExportError::TooLarge => {
                tracing::warn!("export file too large");
                ExportFailure::Other
            }
        };
        Halt::Failed(failure)
    }
}

/// 書き出しのジョブ。
pub(crate) struct ExportJob {
    /// 本体が 1 回だけ取り出して使う。
    prepared: Mutex<Option<PreparedExport>>,
    format: ExportFormat,
    dest: PathBuf,
    fs: Arc<dyn FileOps>,
    files_in_use: FilesInUse,
    #[cfg(test)]
    hook: Option<ExportStepHook>,
}

impl ExportJob {
    pub(crate) fn new(
        prepared: PreparedExport,
        dest: PathBuf,
        fs: Arc<dyn FileOps>,
        files_in_use: FilesInUse,
    ) -> ExportJob {
        ExportJob {
            format: prepared.format,
            prepared: Mutex::new(Some(prepared)),
            dest,
            fs,
            files_in_use,
            #[cfg(test)]
            hook: None,
        }
    }

    /// 段の区切りごとに `hook` を呼ぶ。
    #[cfg(test)]
    pub(crate) fn with_step_hook(mut self, hook: Option<ExportStepHook>) -> ExportJob {
        self.hook = hook;
        self
    }

    /// 段の区切り。 テストは、差し込んだ処理をここで呼ぶ。
    #[cfg(test)]
    fn step(&self, step: ExportStep, ctx: &JobContext) {
        if let Some(hook) = &self.hook {
            hook(step, ctx);
        }
    }

    /// 段の区切り。 本番では何もしない。
    #[cfg(not(test))]
    fn step(&self, _step: ExportStep, _ctx: &JobContext) {}

    /// 書く段の番号。 32 bit float では、測る段を置かない。
    fn write_stage(&self) -> usize {
        match self.format.int_depth() {
            Some(_) => 2,
            None => 1,
        }
    }

    /// 内容を書き出す。 返すのは、下げた量 (0.1 dB 単位)。
    fn export(&self, ctx: &JobContext, prepared: PreparedExport) -> Result<Option<u32>, Halt> {
        let (rate, range) = prepared.span();
        let PreparedExport {
            content,
            spec,
            sources,
            ..
        } = prepared;
        let audio = content.render(&RenderProgress { job: self, ctx })?;
        let channels = spec.channels;
        let int = self.format.int_depth();
        let attenuation = match int {
            Some(_) => Attenuation::for_peak(self.measure(ctx, &audio, rate, &range, channels)?),
            None => None,
        };
        let quantizer = int.map(|(depth, dither)| Quantizer::new(depth, channels, dither));

        // 置き換えの直前に取り、置き換えが済むまで持つ
        let mut lock = None;
        let written = export_wav(
            self.fs.as_ref(),
            &self.dest,
            &spec,
            |writer| {
                self.write(
                    ctx,
                    writer,
                    &audio,
                    rate,
                    &range,
                    channels,
                    attenuation,
                    quantizer.as_ref(),
                )
            },
            || {
                self.step(ExportStep::Replace, ctx);
                let held = self
                    .files_in_use
                    .lock_unless_used(&self.dest, &sources, &|| ctx.is_cancelled())
                    .map_err(|refusal| match refusal {
                        LockRefusal::InUse => Halt::Failed(ExportFailure::SourceInUse),
                        LockRefusal::Cancelled => Halt::Cancelled,
                    })?;
                lock = Some(held);
                self.step(ExportStep::Locked, ctx);
                // キャンセルを確かめる最後の場所
                if ctx.is_cancelled() {
                    return Err(Halt::Cancelled);
                }
                Ok(())
            },
            &|path, error| {
                tracing::warn!(
                    path = %path.display(), error = %error, "export temporary file not removed"
                );
            },
        );
        drop(lock);
        written?;
        Ok(attenuation.map(Attenuation::tenths_db))
    }

    /// 範囲の音の、絶対値の最大。 混ぜる口は、戻るときに捨てる (書く回と同時に持たない)。
    fn measure(
        &self,
        ctx: &JobContext,
        audio: &ExportAudio,
        rate: u32,
        range: &Range<u64>,
        channels: u16,
    ) -> Result<f32, Halt> {
        let mix = audio.mix(rate, range.clone())?;
        let mut blocks = Blocks::new(self, ctx, mix, channels, 1);
        let mut meter = PeakMeter::default();
        while let Some((_, samples)) = blocks.next()? {
            meter.push(samples);
        }
        Ok(meter.peak())
    }

    /// 範囲の音を `writer` に書く。 `quantizer` がなければ 32 bit float で、下げる処理と整数化を通さない。
    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        ctx: &JobContext,
        writer: &mut WavWriter<'_>,
        audio: &ExportAudio,
        rate: u32,
        range: &Range<u64>,
        channels: u16,
        attenuation: Option<Attenuation>,
        quantizer: Option<&Quantizer>,
    ) -> Result<(), WavBodyError<Halt>> {
        let mix = audio
            .mix(rate, range.clone())
            .map_err(|error| WavBodyError::Stopped(error.into()))?;
        let mut blocks = Blocks::new(self, ctx, mix, channels, self.write_stage());
        let mut ints = Vec::new();
        while let Some((first_frame, samples)) = blocks.next().map_err(WavBodyError::Stopped)? {
            match quantizer {
                Some(quantizer) => {
                    if let Some(attenuation) = attenuation {
                        attenuation.apply(samples);
                    }
                    ints.clear();
                    quantizer.quantize(first_frame, samples, &mut ints);
                    writer.write(WavSamples::Int(&ints))?;
                }
                None => writer.write(WavSamples::Float(samples))?,
            }
        }
        Ok(())
    }
}

/// 音を作る段の進み具合と中止を、ジョブに伝える。
struct RenderProgress<'a> {
    job: &'a ExportJob,
    ctx: &'a JobContext,
}

impl AnalysisProgress for RenderProgress<'_> {
    fn report(&self, fraction: f64) {
        self.ctx.report(RENDER_STAGE, fraction);
        self.job.step(ExportStep::Render, self.ctx);
    }

    fn is_cancelled(&self) -> bool {
        self.ctx.is_cancelled()
    }
}

/// 範囲の音を、書き出すチャンネルにそろえて、区切りごとに作る。 区切りごとに、中止を確かめ、進み具合を報告する。
struct Blocks<'a> {
    job: &'a ExportJob,
    ctx: &'a JobContext,
    mix: ExportMix,
    mono: bool,
    /// 進み具合を報告する段の番号。
    stage: usize,
    /// 返す区切りの中身。
    buffer: Vec<f32>,
    /// 次の区切りの先頭の、ファイルの中のフレームの番号。
    frame: u64,
}

impl<'a> Blocks<'a> {
    fn new(
        job: &'a ExportJob,
        ctx: &'a JobContext,
        mix: ExportMix,
        channels: u16,
        stage: usize,
    ) -> Blocks<'a> {
        Blocks {
            job,
            ctx,
            mix,
            mono: channels == 1,
            stage,
            buffer: Vec::new(),
            frame: 0,
        }
    }

    /// 次の区切りの、先頭のフレームの番号と音。 範囲の終わりまで作ったら `None`。 範囲の前を捨てる区切りは、
    /// 進み具合だけを進めて、返さない。
    fn next(&mut self) -> Result<Option<(u64, &mut [f32])>, Halt> {
        loop {
            let step = if self.stage == self.job.write_stage() {
                ExportStep::Write
            } else {
                ExportStep::Measure
            };
            self.job.step(step, self.ctx);
            if self.ctx.is_cancelled() {
                return Err(Halt::Cancelled);
            }
            let skipped = match self.mix.next_block()? {
                None => return Ok(None),
                Some(ExportBlock::Skipped) => true,
                Some(ExportBlock::Audio(stereo)) => {
                    self.buffer.clear();
                    if self.mono {
                        mix_to_mono(stereo, &mut self.buffer);
                    } else {
                        self.buffer.extend_from_slice(stereo);
                    }
                    false
                }
            };
            let (done, total) = self.mix.progress();
            self.ctx.report(self.stage, done as f64 / total as f64);
            if !skipped {
                let first = self.frame;
                let channels = if self.mono { 1 } else { 2 };
                self.frame += (self.buffer.len() / channels) as u64;
                return Ok(Some((first, &mut self.buffer)));
            }
        }
    }
}

impl JobDefinition for ExportJob {
    type Output = ExportOutput;

    fn kind(&self) -> JobKind {
        JobKind::Export
    }

    fn row_name(&self) -> String {
        file_name_of(&self.dest)
    }

    fn log_path(&self) -> &Path {
        &self.dest
    }

    fn thread_prefix(&self) -> &'static str {
        "export-job"
    }

    fn stages(&self) -> Vec<f64> {
        match self.format.int_depth() {
            Some(_) => vec![RENDER_WEIGHT, MEASURE_WEIGHT, WRITE_WEIGHT],
            None => vec![RENDER_WEIGHT, WRITE_WEIGHT],
        }
    }

    /// すべての段が終わっても、置き換えるまでは 99 で止める。 100 は、置き換えた後の `JobContext::finish` が出す。
    fn percent(&self, stages: &[StageProgress]) -> u8 {
        default_percent(stages).min(99)
    }

    fn run(&self, ctx: &JobContext) -> ExportOutput {
        let prepared = self
            .prepared
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let Some(prepared) = prepared else {
            tracing::warn!("export content already taken");
            return ExportOutput::Failed(ExportFailure::Other);
        };
        match self.export(ctx, prepared) {
            Ok(attenuation) => {
                ctx.finish();
                self.step(ExportStep::Done, ctx);
                ExportOutput::Completed(attenuation)
            }
            Err(Halt::Cancelled) => ExportOutput::Cancelled,
            Err(Halt::Failed(failure)) => ExportOutput::Failed(failure),
        }
    }

    fn on_panic(&self) -> ExportOutput {
        ExportOutput::Failed(ExportFailure::Other)
    }

    fn on_spawn_failed(&self) -> ExportOutput {
        tracing::warn!("export thread not started");
        ExportOutput::Failed(ExportFailure::Other)
    }

    fn outcome(&self, output: &ExportOutput) -> JobOutcome {
        match output {
            ExportOutput::Completed(_) => JobOutcome::Completed,
            ExportOutput::Failed(failure) => JobOutcome::Failed(failure.log_reason().to_string()),
            ExportOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    /// 置き換えた後は、キャンセルしても取り消せないので、完了として返す。
    fn keeps_result_when_cancelled(&self, output: &ExportOutput) -> bool {
        matches!(output, ExportOutput::Completed(_))
    }

    fn apply(
        &self,
        _id: JobId,
        output: ExportOutput,
        _session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        let path = self.dest.clone();
        match output {
            ExportOutput::Completed(attenuation_tenths_db) => {
                events.push(SessionEvent::ExportCompleted {
                    path,
                    attenuation_tenths_db,
                });
            }
            ExportOutput::Failed(failure) => {
                events.push(SessionEvent::ExportFailed { path, failure });
            }
            ExportOutput::Cancelled => {}
        }
    }
}
