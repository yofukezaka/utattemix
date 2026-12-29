//! WAV の書き出しのジョブ (f146、f221)。 書き出し先のファイルがあるかを調べる (`ExistingDest::Ask` だけ) →
//! 書き出し先が使用中の音源かを調べる → 足りない音を作る → 最大を測る (16・24 bit だけ) → 一時ファイルに書く →
//! もう一度使用中かを調べて置き換える、の順に進む。 一時ファイルと後始末の順は vox-io の
//! `export_wav_with_remover` が持ち、消し方はここで決める。
//!
//! 2 回の使用中の確認と名前の有無の問い合わせは別のスレッドで行い (`place_query`)、応答を待たずにキャンセル
//! できる。 置き換えの直前の確認では、置き換えが済むまで一覧のロックを持つ
//! (`docs/thoughts/2026-12-24-export-dest-in-use.md`)。 この確認の途中か直後にやめたときは、一時ファイルの削除も
//! 別のスレッドで行い、`TMP_REMOVAL_WAIT` を上限に待つ。

use std::cell::Cell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vox_analysis::AnalysisProgress;
use vox_dsp::{Attenuation, PeakMeter, Quantizer, mix_to_mono};
use vox_engine::{ExportBlock, ExportMixError};
use vox_io::{
    FileOps, WavBodyError, WavExportError, WavSamples, WavWriter, export_wav_with_remover,
};
use vox_model::Seconds;

use crate::export_audio::{ExportAudio, ExportAudioError, ExportMix};
use crate::export_request::{ExportFormat, PreparedExport};
use crate::files_in_use::{FilesInUse, FilesInUseLock, LockRefusal, Lookup};
use crate::job::{
    JobContext, JobDefinition, JobId, JobKind, JobOutcome, StageProgress, default_percent,
    file_name_of,
};
use crate::place_query::{PlaceQueries, QueryError, QueryKind};
use crate::session::{Session, SessionEvent};

/// 段の重み。 音を作る、最大を測る、書く。
const RENDER_WEIGHT: f64 = 6.0;
const MEASURE_WEIGHT: f64 = 1.0;
const WRITE_WEIGHT: f64 = 3.0;

/// 音を作る段の番号。
const RENDER_STAGE: usize = 0;

/// 最後の確認でやめたときに、一時ファイルの削除を待つ上限。
const TMP_REMOVAL_WAIT: Duration = Duration::from_millis(500);

/// 書き出し先に同じ名前のファイルがあるかを、ジョブが調べるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExistingDest {
    /// 調べる。 ファイルがあるか、あるかを調べられなければ、書き出さずに、上書きの確認が要ると知らせる。
    Ask,
    /// 調べない (上書きしてよいと分かっている)。
    Overwrite,
}

/// 書き出しを始められない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartExportError {
    /// 書き出しがすでに動いている (キャンセルを要求して、結果を受け取る前のものも数える)。
    AlreadyRunning,
    /// 書き出し先が、使用中の音源と同じ絶対パスである。 ほかの書き方で同じファイルを指す場所は、ジョブが調べて
    /// `ExportFailure::SourceInUse` で知らせる。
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
    /// ジョブが調べて、書き出し先が使用中の音源のファイルだと分かった (別の書き方の場所か、始めた後に使用中に
    /// なった)。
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
    /// 書き出し先にファイルがあるか、あるかを調べられないので、書き出さなかった。
    OverwriteConfirmNeeded,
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

impl From<LockRefusal> for Halt {
    fn from(refusal: LockRefusal) -> Halt {
        match refusal {
            LockRefusal::InUse => Halt::Failed(ExportFailure::SourceInUse),
            LockRefusal::Cancelled => Halt::Cancelled,
            LockRefusal::Failed => Halt::Failed(ExportFailure::Other),
        }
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
    /// 本体が書き出すときに取り出す。 上書きの確認が要るときは残り、`apply` がアプリに返す。
    prepared: Mutex<Option<PreparedExport>>,
    format: ExportFormat,
    dest: PathBuf,
    existing: ExistingDest,
    queries: PlaceQueries,
    /// 一時ファイルの削除を待つ上限。 テストのほかは `TMP_REMOVAL_WAIT`。
    removal_wait: Duration,
    fs: Arc<dyn FileOps>,
    files_in_use: FilesInUse,
    #[cfg(test)]
    hook: Option<ExportStepHook>,
}

impl ExportJob {
    pub(crate) fn new(
        prepared: PreparedExport,
        dest: PathBuf,
        existing: ExistingDest,
        fs: Arc<dyn FileOps>,
        files_in_use: FilesInUse,
    ) -> ExportJob {
        ExportJob {
            format: prepared.format,
            prepared: Mutex::new(Some(prepared)),
            dest,
            existing,
            queries: PlaceQueries::default(),
            removal_wait: TMP_REMOVAL_WAIT,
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

    /// 問い合わせのうち、`kind` のスレッドの作成を失敗させる。
    #[cfg(test)]
    pub(crate) fn with_failing_query(mut self, kind: Option<QueryKind>) -> ExportJob {
        self.queries = PlaceQueries::failing(kind);
        self
    }

    /// 一時ファイルの削除を待つ上限を `wait` にする。 `None` は変えない。
    #[cfg(test)]
    pub(crate) fn with_removal_wait(mut self, wait: Option<Duration>) -> ExportJob {
        self.removal_wait = wait.unwrap_or(self.removal_wait);
        self
    }

    fn take_prepared(&self) -> Option<PreparedExport> {
        self.prepared
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }

    /// 書き出し先のファイルがあるか。 調べられなければ、あるものとする。 キャンセルされたら `None`。
    fn may_exist(&self, ctx: &JobContext) -> Option<bool> {
        let fs = Arc::clone(&self.fs);
        let dest = self.dest.clone();
        let answer = self
            .queries
            .ask(QueryKind::Existing, &ctx.cancel_flag(), move || {
                fs.try_exists(&dest)
            });
        match answer {
            Ok(found) => Some(found.unwrap_or(true)),
            Err(QueryError::Cancelled) => None,
            Err(QueryError::Failed | QueryError::TimedOut) => Some(true),
        }
    }

    /// 使用中の音源の確認の、問い合わせの出し方。
    fn lookup(&self, ctx: &JobContext, kind: QueryKind) -> Lookup {
        Lookup {
            fs: Arc::clone(&self.fs),
            queries: self.queries,
            kind,
            cancel: ctx.cancel_flag(),
        }
    }

    /// 一時ファイルを別のスレッドで消し、`removal_wait` を上限に待つ。 応答しない書き出し先では削除も止まる
    /// ためである。 一時ファイルの後始末の途中で呼ぶので、panic しない。
    fn remove_within_the_wait(&self, path: &Path) {
        let fs = Arc::clone(&self.fs);
        let tmp = path.to_path_buf();
        let removed = self
            .queries
            .run_within(QueryKind::RemoveTmp, self.removal_wait, move || {
                if let Err(error) = fs.remove_file(&tmp) {
                    log_leftover(&tmp, &error);
                }
            });
        match removed {
            Ok(()) => {}
            Err(QueryError::TimedOut) => tracing::warn!(
                path = %path.display(), "export temporary file removal timed out"
            ),
            // スレッドを作れなければ消さない
            Err(QueryError::Failed | QueryError::Cancelled) => tracing::warn!(
                path = %path.display(), "export temporary file not removed"
            ),
        }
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
        // 始めの確認。 音を作ってから断ることにならないようにする
        self.files_in_use.check_unused(
            &self.dest,
            &sources,
            &self.lookup(ctx, QueryKind::FirstCheck),
        )?;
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
        // 最後の確認の途中か直後にやめた
        let cancelled_at_last_check = Cell::new(false);
        let written = export_wav_with_remover(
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
            || match self.check_before_replace(ctx, &sources) {
                Ok(held) => {
                    lock = Some(held);
                    Ok(())
                }
                Err(halt) => {
                    cancelled_at_last_check.set(matches!(halt, Halt::Cancelled));
                    Err(halt)
                }
            },
            &|path| {
                // ロックを取った後にやめた場合も、ロックは `check_before_replace` を抜けるときに手放しているので、
                // 削除を待つ間、読み込みを待たせない
                if cancelled_at_last_check.get() {
                    self.remove_within_the_wait(path);
                } else if let Err(error) = self.fs.remove_file(path) {
                    log_leftover(path, &error);
                }
            },
        );
        drop(lock);
        written?;
        Ok(attenuation.map(Attenuation::tenths_db))
    }

    /// 置き換えの直前の確認。 使っていなければ、置き換えの間持つ一覧のロックを返す。
    fn check_before_replace(
        &self,
        ctx: &JobContext,
        sources: &[PathBuf],
    ) -> Result<FilesInUseLock<'_>, Halt> {
        self.step(ExportStep::Replace, ctx);
        let held = self.files_in_use.lock_unless_used(
            &self.dest,
            sources,
            &self.lookup(ctx, QueryKind::LastCheck),
        )?;
        self.step(ExportStep::Locked, ctx);
        // キャンセルを確かめる最後の場所
        if ctx.is_cancelled() {
            return Err(Halt::Cancelled);
        }
        Ok(held)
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

/// 消せなかった一時ファイルをログに書く。
fn log_leftover(path: &Path, error: &std::io::Error) {
    tracing::warn!(
        path = %path.display(), error = %error, "export temporary file not removed"
    );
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
        // 音源の場所が応答しなくても上書きの確認を出せるように、名前の有無を先に調べる
        if self.existing == ExistingDest::Ask {
            match self.may_exist(ctx) {
                Some(false) => {}
                Some(true) => return ExportOutput::OverwriteConfirmNeeded,
                None => return ExportOutput::Cancelled,
            }
        }
        let Some(prepared) = self.take_prepared() else {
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
            ExportOutput::OverwriteConfirmNeeded => {
                JobOutcome::Stopped("overwrite confirmation needed".to_string())
            }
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
        session: &mut Session,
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
            ExportOutput::OverwriteConfirmNeeded => {
                if let Some(prepared) = self.take_prepared() {
                    session.return_export(prepared);
                    events.push(SessionEvent::ExportOverwriteConfirmNeeded { path });
                }
            }
        }
    }
}
