//! 読み込みのジョブの定義。 ハッシュの計算、デコードとキャッシュファイルの書き込み、波形ピークの作成を、
//! 1 つのバックグラウンドのジョブとして実行する。 進捗・キャンセル・panic の捕捉・結果の受け渡しは、共通の部品
//! (`JobDefinition`・`JobContext`) が行う。

use std::path::{Path, PathBuf};

use vox_io::{LoadEnv, LoadError, PcmMap};
use vox_model::{Source, SourceHash, TrackRole};

use crate::files_in_use::{FilesInUse, ReadingGuard};
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome, file_name_of};
use crate::peaks::WaveformPeaks;
use crate::session::{Session, SessionEvent};
use crate::source_holds::RegisteredPlaces;
use crate::source_load::{PreparedSource, SourceToPrepare, prepare_source};

/// 読み込みのジョブの結果。
// `PcmMap` が保護を持つので大きい。 結果は音源 1 つにつき 1 回だけ受け渡すので、箱にはしない
#[allow(clippy::large_enum_variant)]
pub(crate) enum LoadOutput {
    /// 読み込みが完了した。
    Loaded {
        source: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
        /// 同じ中身の中に置く音源が登録されていたら、その読む場所。
        registered: Option<CheckedPlace>,
    },
    /// 失敗した (panic とスレッドを作れなかった場合を含む)。
    Failed(LoadError),
    /// キャンセルで止まった。
    Cancelled,
}

/// ワーカーが調べた、登録している読む場所と、そこにファイルがあるか。
pub(crate) struct CheckedPlace {
    pub(crate) path: PathBuf,
    pub(crate) exists: bool,
}

/// 読み込みのジョブ。 完了したら、`role` のトラックを加える。
pub(crate) struct LoadJob {
    role: TrackRole,
    path: PathBuf,
    cache_dir: PathBuf,
    env: LoadEnv,
    /// 登録簿の写し。
    places: RegisteredPlaces,
    file_name: String,
    /// 読むファイルを使用中にする印。 定義が持つので、結果の反映が済むまで残る。
    _reading: ReadingGuard,
}

impl LoadJob {
    pub(crate) fn new(
        role: TrackRole,
        path: PathBuf,
        cache_dir: PathBuf,
        env: LoadEnv,
        places: RegisteredPlaces,
        files_in_use: &FilesInUse,
    ) -> LoadJob {
        let file_name = file_name_of(&path);
        let reading = files_in_use.reading(&path);
        LoadJob {
            role,
            path,
            cache_dir,
            env,
            places,
            file_name,
            _reading: reading,
        }
    }

    /// `hash` が参照切れでない中に置く音源として登録されていれば、読む場所のファイルの有無を調べる。
    fn check_registered(&self, hash: &SourceHash) -> Option<CheckedPlace> {
        let place = self
            .places
            .get(hash)
            .filter(|place| place.generated && !place.missing)?;
        Some(CheckedPlace {
            exists: self.env.fs.exists(&place.path),
            path: place.path,
        })
    }

    fn failed(&self) -> LoadOutput {
        LoadOutput::Failed(LoadError::DecodeFailed {
            file_name: self.file_name.clone(),
        })
    }
}

impl JobDefinition for LoadJob {
    type Output = LoadOutput;

    fn kind(&self) -> JobKind {
        JobKind::Load
    }

    fn row_name(&self) -> String {
        self.file_name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.path
    }

    fn thread_prefix(&self) -> &'static str {
        "load-job"
    }

    /// ハッシュ、デコード、ピーク (重み 1 ずつ)。
    fn stages(&self) -> Vec<f64> {
        vec![1.0, 1.0, 1.0]
    }

    /// ハッシュの計算とデコードの後、波形ピークを作る。
    fn run(&self, ctx: &JobContext) -> LoadOutput {
        let source = SourceToPrepare {
            path: &self.path,
            cache_dir: &self.cache_dir,
            expected: None,
            first_stage: 0,
        };
        match prepare_source(ctx, &self.env, &source) {
            Err(error) => LoadOutput::Failed(error),
            Ok(PreparedSource::Cancelled) => LoadOutput::Cancelled,
            // 期待するハッシュを渡さない読み込みでは起きない
            Ok(PreparedSource::HashMismatch) => LoadOutput::Cancelled,
            Ok(PreparedSource::Ready { info, pcm, peaks }) => LoadOutput::Loaded {
                registered: self.check_registered(&info.hash),
                source: info,
                pcm,
                peaks,
            },
        }
    }

    fn on_panic(&self) -> LoadOutput {
        self.failed()
    }

    fn on_spawn_failed(&self) -> LoadOutput {
        self.failed()
    }

    fn outcome(&self, output: &LoadOutput) -> JobOutcome {
        match output {
            LoadOutput::Loaded { .. } => JobOutcome::Completed,
            LoadOutput::Failed(error) => JobOutcome::Failed(format!("{error:?}")),
            LoadOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: LoadOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        match output {
            LoadOutput::Loaded {
                source,
                pcm,
                peaks,
                registered,
            } => {
                session.complete_load(
                    self.role,
                    &self.file_name,
                    source,
                    pcm,
                    peaks,
                    registered,
                    events,
                );
            }
            LoadOutput::Failed(error) => events.push(SessionEvent::LoadFailed(error)),
            LoadOutput::Cancelled => {}
        }
    }
}
