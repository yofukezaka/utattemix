//! カラオケのテンポとキーの判定のジョブの定義 (f134)。 使うカラオケのデコード済み PCM をモノラルにし、テンポ
//! (`analyze_tempo`) とキー (`analyze_key`) の計算を、ワーカープール (rayon の `ThreadPool`) の中で 1 つの
//! ジョブとして続けて動かす。 結果は UI スレッドで `Session::complete_karaoke_analysis` が反映する。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::ThreadPool;
use vox_analysis::{AnalysisProgress, KeyAnalysis, TempoAnalysis, analyze_key, analyze_tempo};
use vox_io::PcmMap;
use vox_model::{SourceHash, TrackId};

use crate::analyze_job::{AnalysisFailure, JobProgress, SAMPLE_RATE_RANGE, to_mono};
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome};
use crate::session::{Session, SessionEvent};

/// 進み具合の重み。 約 4 分の伴奏を release ビルドで測った、テンポとキーの計算の時間の比
/// (`docs/thoughts/2026-12-25-f134-plan-decisions.md`)。
const TEMPO_WEIGHT: f64 = 0.85;
const KEY_WEIGHT: f64 = 0.15;

/// 判定の計算。 テストは、止める・決めた結果を返す実装を差し込む。
pub trait KaraokeAnalyzer {
    /// モノラルの PCM から判定する。 キャンセルなら `None`。
    fn analyze(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        tempo_progress: &dyn AnalysisProgress,
        key_progress: &dyn AnalysisProgress,
    ) -> Option<(TempoAnalysis, KeyAnalysis)>;
}

/// 本物の計算。 テンポの後にキーを求める。
struct BuiltinKaraokeAnalyzer;

impl KaraokeAnalyzer for BuiltinKaraokeAnalyzer {
    fn analyze(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        tempo_progress: &dyn AnalysisProgress,
        key_progress: &dyn AnalysisProgress,
    ) -> Option<(TempoAnalysis, KeyAnalysis)> {
        let tempo = analyze_tempo(pcm, sample_rate, tempo_progress)?;
        let key = analyze_key(pcm, sample_rate, key_progress)?;
        Some((tempo, key))
    }
}

/// この起動で最後まで動いた判定の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KaraokeAnalysisRun {
    /// テンポとキーの少なくとも一方を判定できた。
    Detected,
    /// どちらも判定できなかった。
    Undetectable,
}

/// 判定のジョブの結果。
pub(crate) enum KaraokeOutput {
    /// 判定が最後まで動いた。
    Analyzed {
        tempo: TempoAnalysis,
        key: KeyAnalysis,
    },
    /// 失敗した。
    Failed(AnalysisFailure),
    /// キャンセルで止まった。
    Cancelled,
}

/// カラオケ 1 つのテンポとキーを判定するジョブ。
pub(crate) struct KaraokeAnalysisJob {
    track: TrackId,
    source: SourceHash,
    /// ジョブを始めた時点のカラオケのトラックの名前 (ステータス表示の行と、失敗の知らせに使う)。
    track_name: String,
    source_path: PathBuf,
    sample_rate: u32,
    channels: u16,
    /// ソースのデコード済み PCM。 読めなければ `None` (本体は `SourceUnreadable` で失敗する)。
    pcm: Option<Arc<PcmMap>>,
    /// ワーカープール。 作れなければ `None` (本体は `Internal` で失敗する)。
    pool: Option<Arc<ThreadPool>>,
    /// 差し込んだ計算。 `None` なら本物の計算。
    analyzer: Option<Arc<dyn KaraokeAnalyzer + Send + Sync>>,
    /// カラオケの読み込みで自動で始めた判定か。
    by_load: bool,
}

impl KaraokeAnalysisJob {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        track: TrackId,
        source: SourceHash,
        track_name: String,
        source_path: PathBuf,
        sample_rate: u32,
        channels: u16,
        pcm: Option<Arc<PcmMap>>,
        pool: Option<Arc<ThreadPool>>,
        analyzer: Option<Arc<dyn KaraokeAnalyzer + Send + Sync>>,
    ) -> KaraokeAnalysisJob {
        KaraokeAnalysisJob {
            track,
            source,
            track_name,
            source_path,
            sample_rate,
            channels,
            pcm,
            pool,
            analyzer,
            by_load: false,
        }
    }

    /// カラオケの読み込みで自動で始めた判定にする。 最後まで動いたら、手の印のあるボーカルの結果の行を出す。
    pub(crate) fn by_load(mut self, by_load: bool) -> KaraokeAnalysisJob {
        self.by_load = by_load;
        self
    }

    /// 判定するカラオケのトラックと音源の組。 同じカラオケかどうかは、この組で決める。
    pub(crate) fn pair(&self) -> (TrackId, SourceHash) {
        (self.track, self.source)
    }
}

impl JobDefinition for KaraokeAnalysisJob {
    type Output = KaraokeOutput;

    fn kind(&self) -> JobKind {
        JobKind::AnalyzeKaraoke
    }

    fn row_name(&self) -> String {
        self.track_name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.source_path
    }

    fn thread_prefix(&self) -> &'static str {
        "karaoke-analysis-job"
    }

    /// 段階はテンポとキーの 2 つ。
    fn stages(&self) -> Vec<f64> {
        vec![TEMPO_WEIGHT, KEY_WEIGHT]
    }

    /// モノラルにした PCM を、プールの中で判定する。 PCM がなければ `SourceUnreadable`、サンプルレートが範囲の外なら
    /// `UnsupportedSampleRate`、プールがなければ `Internal` で `Failed` (この順に確かめ、その後でキャンセルを確かめる)。
    /// キャンセルで止まれば `Cancelled`。 終わったら進捗を 100 にする。
    fn run(&self, ctx: &JobContext) -> KaraokeOutput {
        let Some(pcm) = &self.pcm else {
            return KaraokeOutput::Failed(AnalysisFailure::SourceUnreadable);
        };
        if !SAMPLE_RATE_RANGE.contains(&self.sample_rate) {
            return KaraokeOutput::Failed(AnalysisFailure::UnsupportedSampleRate {
                sample_rate: self.sample_rate,
            });
        }
        let Some(pool) = &self.pool else {
            return KaraokeOutput::Failed(AnalysisFailure::Internal);
        };
        if ctx.is_cancelled() {
            return KaraokeOutput::Cancelled;
        }
        let mono = to_mono(pcm.samples(), self.channels);
        let analyzer: &(dyn KaraokeAnalyzer + Send + Sync) = match &self.analyzer {
            Some(analyzer) => analyzer.as_ref(),
            None => &BuiltinKaraokeAnalyzer,
        };
        let sample_rate = self.sample_rate;
        // panic はここから呼び出し元に伝わり、共通の部品が捕らえる
        let output = pool.install(|| {
            analyzer.analyze(
                &mono,
                sample_rate,
                &JobProgress { ctx, stage: 0 },
                &JobProgress { ctx, stage: 1 },
            )
        });
        match output {
            Some((tempo, key)) => {
                ctx.finish();
                KaraokeOutput::Analyzed { tempo, key }
            }
            None => KaraokeOutput::Cancelled,
        }
    }

    fn on_panic(&self) -> KaraokeOutput {
        KaraokeOutput::Failed(AnalysisFailure::Internal)
    }

    fn on_spawn_failed(&self) -> KaraokeOutput {
        KaraokeOutput::Failed(AnalysisFailure::Internal)
    }

    fn outcome(&self, output: &KaraokeOutput) -> JobOutcome {
        match output {
            KaraokeOutput::Analyzed { .. } => JobOutcome::Completed,
            KaraokeOutput::Failed(_) => JobOutcome::Failed("KaraokeAnalysisFailed".to_string()),
            KaraokeOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: KaraokeOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        match output {
            KaraokeOutput::Analyzed { tempo, key } => {
                session.complete_karaoke_analysis(
                    self.track,
                    self.source,
                    tempo,
                    key,
                    self.by_load,
                );
            }
            KaraokeOutput::Failed(failure) => {
                session.karaoke_analysis_failed(
                    self.track,
                    self.source,
                    &self.track_name,
                    failure,
                    events,
                );
            }
            KaraokeOutput::Cancelled => {}
        }
    }
}
