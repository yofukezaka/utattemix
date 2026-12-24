//! 歌い出しの合う位置を探すジョブの定義 (f135)。 1 つのボーカルのトラックの探索を 1 つのジョブとする。
//! カラオケの発音の強さをジョブごとに求め、始まりの列と突き合わせる。 結果は UI スレッドで
//! `Session::complete_vocal_alignment` が反映する。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::ThreadPool;
use vox_analysis::{
    AlignmentSearch, AnalysisProgress, ShiftRange, onset_envelope, search_alignment,
};
use vox_io::PcmMap;
use vox_model::{Seconds, SourceHash, TrackId};

use crate::analyze_job::{AnalysisFailure, JobProgress, SAMPLE_RATE_RANGE, to_mono};
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome};
use crate::session::{Session, SessionEvent};
use crate::vocal_alignment::{AlignmentInput, AlignmentStart};

/// 進み具合のうち、カラオケの発音の強さが占める割合。 残りは突き合わせ。
const ENVELOPE_PROGRESS: f64 = 0.99;

/// 探索の計算。 テストは、止める・決めた結果を返す実装を差し込む。
pub trait VocalAligner {
    /// カラオケのモノラルの PCM と、ボーカルの始まりの時刻 (カラオケの元音源の秒) から、合う位置を探す。
    /// キャンセルなら `None`。
    fn align(
        &self,
        karaoke_pcm: &[f32],
        sample_rate: u32,
        note_starts: &[Seconds],
        voiced_starts: &[Seconds],
        range: ShiftRange,
        progress: &dyn AnalysisProgress,
    ) -> Option<AlignmentSearch>;
}

/// 本物の計算。 カラオケの発音の強さを求めてから、突き合わせる。
pub(crate) struct BuiltinVocalAligner;

impl VocalAligner for BuiltinVocalAligner {
    fn align(
        &self,
        karaoke_pcm: &[f32],
        sample_rate: u32,
        note_starts: &[Seconds],
        voiced_starts: &[Seconds],
        range: ShiftRange,
        progress: &dyn AnalysisProgress,
    ) -> Option<AlignmentSearch> {
        let envelope = onset_envelope(karaoke_pcm, sample_rate, &EnvelopeProgress(progress))?;
        let search = search_alignment(&envelope, note_starts, voiced_starts, range);
        progress.report(1.0);
        Some(search)
    }
}

/// 発音の強さの進み具合を、全体の `ENVELOPE_PROGRESS` までに写す受け手。
struct EnvelopeProgress<'a>(&'a dyn AnalysisProgress);

impl AnalysisProgress for EnvelopeProgress<'_> {
    fn report(&self, fraction: f64) {
        self.0.report(fraction * ENVELOPE_PROGRESS);
    }

    fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

/// 探索のジョブの結果。
pub(crate) enum AlignOutput {
    Searched(AlignmentSearch),
    Failed(AnalysisFailure),
    Cancelled,
}

/// ボーカルのトラック 1 つの歌い出しを探すジョブ。
pub(crate) struct VocalAlignmentJob {
    start: AlignmentStart,
    /// カラオケの音源のファイル (ログ用)。
    karaoke_path: PathBuf,
    /// カラオケのサンプルレートとチャンネル数。
    sample_rate: u32,
    channels: u16,
    /// カラオケのデコード済み PCM。 読めなければ `None`。
    pcm: Option<Arc<PcmMap>>,
    input: AlignmentInput,
    pool: Option<Arc<ThreadPool>>,
    /// 差し込んだ計算。 `None` なら本物の計算。
    aligner: Option<Arc<dyn VocalAligner + Send + Sync>>,
}

impl VocalAlignmentJob {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        start: AlignmentStart,
        karaoke_path: PathBuf,
        sample_rate: u32,
        channels: u16,
        pcm: Option<Arc<PcmMap>>,
        input: AlignmentInput,
        pool: Option<Arc<ThreadPool>>,
        aligner: Option<Arc<dyn VocalAligner + Send + Sync>>,
    ) -> VocalAlignmentJob {
        VocalAlignmentJob {
            start,
            karaoke_path,
            sample_rate,
            channels,
            pcm,
            input,
            pool,
            aligner,
        }
    }

    /// 探すボーカルのトラックと音源の組。
    pub(crate) fn vocal_pair(&self) -> (TrackId, SourceHash) {
        self.start.vocal_pair()
    }
}

impl JobDefinition for VocalAlignmentJob {
    type Output = AlignOutput;

    fn kind(&self) -> JobKind {
        JobKind::AlignVocal
    }

    fn row_name(&self) -> String {
        self.start.track_name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.karaoke_path
    }

    fn thread_prefix(&self) -> &'static str {
        "vocal-alignment-job"
    }

    fn stages(&self) -> Vec<f64> {
        vec![1.0]
    }

    /// カラオケをモノラルにして、プールの中で探す。 PCM がなければ `SourceUnreadable`、サンプルレートが範囲の外なら
    /// `UnsupportedSampleRate`、プールがなければ `Internal` で `Failed` (この順に確かめ、その後でキャンセルを確かめる)。
    /// キャンセルで止まれば `Cancelled`。 終わったら進捗を 100 にする。
    fn run(&self, ctx: &JobContext) -> AlignOutput {
        let Some(pcm) = &self.pcm else {
            return AlignOutput::Failed(AnalysisFailure::SourceUnreadable);
        };
        if !SAMPLE_RATE_RANGE.contains(&self.sample_rate) {
            return AlignOutput::Failed(AnalysisFailure::UnsupportedSampleRate {
                sample_rate: self.sample_rate,
            });
        }
        let Some(pool) = &self.pool else {
            return AlignOutput::Failed(AnalysisFailure::Internal);
        };
        if ctx.is_cancelled() {
            return AlignOutput::Cancelled;
        }
        let mono = to_mono(pcm.samples(), self.channels);
        let aligner: &(dyn VocalAligner + Send + Sync) = match &self.aligner {
            Some(aligner) => aligner.as_ref(),
            None => &BuiltinVocalAligner,
        };
        let sample_rate = self.sample_rate;
        let input = &self.input;
        // panic はここから呼び出し元に伝わり、共通の部品が捕らえる
        let search = pool.install(|| {
            aligner.align(
                &mono,
                sample_rate,
                &input.note_starts,
                &input.voiced_starts,
                input.range,
                &JobProgress { ctx, stage: 0 },
            )
        });
        match search {
            Some(search) => {
                ctx.finish();
                AlignOutput::Searched(search)
            }
            None => AlignOutput::Cancelled,
        }
    }

    fn on_panic(&self) -> AlignOutput {
        AlignOutput::Failed(AnalysisFailure::Internal)
    }

    fn on_spawn_failed(&self) -> AlignOutput {
        AlignOutput::Failed(AnalysisFailure::Internal)
    }

    fn outcome(&self, output: &AlignOutput) -> JobOutcome {
        match output {
            AlignOutput::Searched(_) => JobOutcome::Completed,
            AlignOutput::Failed(_) => JobOutcome::Failed("VocalAlignmentFailed".to_string()),
            AlignOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: AlignOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        session.complete_vocal_alignment(self.start.clone(), output, events);
    }
}
