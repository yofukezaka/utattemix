//! 分離の結果の受け口 (f223 の `f226 との契約`)。 f226 のジョブのワーカーが `GeneratedIntake::place` で結果を
//! 自分のセッションの `sources\` に置き、UI スレッドが `Session::accept_placed` で登録する。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use vox_io::source_files::{
    CopyOutcome, SOURCES_DIR, copy_source_file, separation_file_name, source_file_name,
};
use vox_io::{LoadEnv, LoadError, PcmMap, hash_file};
use vox_model::{GeneratedFrom, Source, SourceHash};

use crate::job::JobContext;
use crate::peaks::WaveformPeaks;
use crate::project_session::{lock_folder, same_folder};
use crate::source_holds::{RegisteredPlaces, SourceHold, SourceHolds};
use crate::source_load::{PreparedSource, SourceToPrepare, prepare_source};

/// 分離の一時ファイルの番号。 起動の間で重ならない。
static NEXT_SEPARATION_FILE: AtomicU64 = AtomicU64::new(1);

/// 分離の結果と一時ファイルの受け口。 ワーカーへ渡せる。
#[derive(Clone)]
pub(crate) struct GeneratedIntake {
    /// 自分のセッションのフォルダの `sources\` (絶対パス)。
    sources_dir: PathBuf,
    cache_dir: PathBuf,
    env: LoadEnv,
    holds: SourceHolds,
    places: RegisteredPlaces,
}

/// 分離の一時ファイルの場所。 捨てると返す。
pub(crate) struct SeparationFile {
    path: PathBuf,
    _hold: SourceHold,
}

impl SeparationFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// `place` が失敗した理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlaceError {
    /// 渡された WAV を読めない。
    Unreadable,
    /// `sources\` に置けない。
    WriteFailed,
    /// 置いた音源を用意できない。
    Prepare(LoadError),
    Cancelled,
}

/// `place` の結果。
#[must_use = "登録せずに捨てると、置いた音源はすぐに掃除から守られなくなる"]
pub(crate) struct PlacedSource {
    content: Placed,
    hold: SourceHold,
}

// `PcmMap` が保護を持つので大きい。 結果は音源 1 つにつき 1 回だけ受け渡すので、箱にはしない
#[allow(clippy::large_enum_variant)]
pub(crate) enum Placed {
    /// 今の登録とファイルを使う。
    Existing(SourceHash),
    /// `sources\` に置いた。
    New {
        source: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
    },
}

impl PlacedSource {
    pub(crate) fn into_parts(self) -> (Placed, SourceHold) {
        (self.content, self.hold)
    }
}

/// 登録した分離の結果。 トラックの追加が確定するか、結果を捨てるまで持つ。
#[must_use = "トラックを加える前に捨てると、音源はすぐに掃除から守られなくなる"]
pub(crate) struct AcceptedSource {
    pub(crate) source: Source,
    pub(crate) _hold: SourceHold,
}

impl GeneratedIntake {
    /// `session` は、`session.lock` を開いている自分のセッションのフォルダ。
    pub(crate) fn new(
        session: &Path,
        cache_dir: PathBuf,
        env: LoadEnv,
        holds: SourceHolds,
        places: RegisteredPlaces,
    ) -> GeneratedIntake {
        let session = std::path::absolute(session).unwrap_or_else(|_| session.to_path_buf());
        GeneratedIntake {
            sources_dir: session.join(SOURCES_DIR),
            cache_dir,
            env,
            holds,
            places,
        }
    }

    /// 分離の一時ファイルの場所を登録する。 番号は起動の間で重ならない。 捨てると返す。 ファイルは作らない。
    pub(crate) fn separation_file(&self) -> SeparationFile {
        let number = NEXT_SEPARATION_FILE.fetch_add(1, Ordering::SeqCst);
        let path = self.sources_dir.join(separation_file_name(number));
        let hold = self.holds.hold_file(&path);
        SeparationFile { path, _hold: hold }
    }

    /// 分離の一時ファイルを消す (ワーカーで呼ぶ)。 なければ何もしない。 消せなければログに残し、残りは掃除に任せる。
    pub(crate) fn remove_separation_file(&self, file: &SeparationFile) {
        match self.env.fs.remove_file(file.path()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(
                    error = %error,
                    path = %file.path().display(),
                    "separation file not removed"
                );
            }
            _ => {}
        }
    }

    /// `sources\` を作る (ワーカーで呼ぶ)。
    pub(crate) fn create_folder(&self) -> io::Result<()> {
        self.env.fs.create_dir_all(&self.sources_dir)
    }

    /// `wav` を、内容のハッシュの名前で `sources\` に置き、読み込みと同じ確かめをする (ワーカーで呼ぶ)。 同じ音源が
    /// 中に置く音源として登録され、読む場所にファイルがあれば、何も置かない。 `wav` は消さず、変えない。
    /// 段階は `prepare_source` と同じ 3 つ。
    pub(crate) fn place(
        &self,
        ctx: &JobContext,
        first_stage: usize,
        wav: &Path,
        mark: GeneratedFrom,
    ) -> Result<PlacedSource, PlaceError> {
        let hash = hash_file(self.env.fs.as_ref(), wav, &ctx.observer(first_stage))
            .map_err(|_| PlaceError::Unreadable)?
            .ok_or(PlaceError::Cancelled)?;
        // 掃除は、消す直前に排他の中で印を見る。 今あるファイルを探す前に守る
        let hold = self.holds.hold_source(hash);
        if self.usable_place_exists(&hash) {
            return Ok(PlacedSource {
                content: Placed::Existing(hash),
                hold,
            });
        }
        let target = self.sources_dir.join(source_file_name(&hash));
        {
            let _guard = lock_folder(&self.sources_dir);
            match copy_source_file(self.env.fs.as_ref(), wav, &self.sources_dir, &hash) {
                Ok(CopyOutcome::Copied) => {}
                Ok(CopyOutcome::Unusable) => return Err(PlaceError::Unreadable),
                Err(_) => return Err(PlaceError::WriteFailed),
            }
        }
        let to_prepare = SourceToPrepare {
            path: &target,
            cache_dir: &self.cache_dir,
            expected: Some(hash),
            first_stage,
        };
        match prepare_source(ctx, &self.env, &to_prepare) {
            Ok(PreparedSource::Ready {
                mut info,
                pcm,
                peaks,
            }) => {
                info.generated = Some(mark);
                Ok(PlacedSource {
                    content: Placed::New {
                        source: info,
                        pcm,
                        peaks,
                    },
                    hold,
                })
            }
            Ok(PreparedSource::Cancelled) => Err(PlaceError::Cancelled),
            // 写した内容は確かめたので、置いた後にファイルが変わったときだけ起きる
            Ok(PreparedSource::HashMismatch) => Err(PlaceError::WriteFailed),
            Err(error) => Err(PlaceError::Prepare(error)),
        }
    }

    /// `hash` が、参照切れでない中に置く音源として登録され、読む場所にファイルがあるか。 有無は、その場所の
    /// フォルダの排他の中で調べる。
    fn usable_place_exists(&self, hash: &SourceHash) -> bool {
        let Some(place) = self
            .places
            .get(hash)
            .filter(|place| place.generated && !place.missing)
        else {
            return false;
        };
        let Some(parent) = place.path.parent() else {
            return false;
        };
        // 排他の鍵は、自分のセッションの側が `<セッション>\sources`、プロジェクトの側が `<プロジェクト>`
        let folder = if same_folder(parent, &self.sources_dir) {
            parent
        } else {
            parent.parent().unwrap_or(parent)
        };
        let _guard = lock_folder(folder);
        self.env.fs.exists(&place.path)
    }
}
