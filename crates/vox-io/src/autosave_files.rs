//! 自動保存のセッションのフォルダのファイル操作 (f007)。 排他の `session.lock`、3 つのファイルの書き込み
//! (一時ファイルに書いてからリネーム)、決めた順序での削除を持つ。 `project.json` と `history.bin` の中身は
//! f006 の保存と共用の関数 (`project::serialize_project`・`serialize_history`) で作る。 ユーザー向けの文は持たない。

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vox_model::{AnalysisFrames, AnalysisHash, PitchMarks, PitchMarksHash};

use crate::analysis_file::{
    ANALYSIS_DIR, ExistingAnalysisFile, analysis_file_name, analysis_hash,
    analysis_hash_in_file_name, check_existing_analysis_file, encode_analysis_frames,
};
use crate::pitch_marks_file::{encode_pitch_marks, pitch_marks_file_name};
use crate::source_files::SOURCES_DIR;

/// セッションのフォルダの中の `session.lock`。
pub const LOCK_FILE: &str = "session.lock";
/// 自動保存した `project.json`。
pub const PROJECT_FILE: &str = "project.json";
/// 自動保存した `history.bin`。
pub const HISTORY_FILE: &str = "history.bin";
/// 自動保存の `session.json`。
pub const SESSION_FILE: &str = "session.json";

/// 開いている `session.lock`。 捨てると (閉じると) ほかのプロセスが開けるようになる。
pub trait LockHandle: Send {}

impl LockHandle for std::fs::File {}

/// 自動保存が使うファイル操作。 テストが個々の操作だけを差し替えられるように、各メソッドは既定で
/// `RealAutosaveFs` に委ねる。
pub trait AutosaveFs: Send + Sync {
    /// フォルダを (親も含めて) 作る。 すでにあればそのまま成功する。
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        RealAutosaveFs.create_dir_all(path)
    }

    /// フォルダを 1 つ作る。 すでにあれば `AlreadyExists` で失敗する。
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        RealAutosaveFs.create_dir(path)
    }

    /// `session.lock` を新しく作り、排他 (ほかのプロセスが開けない共有モード) で開く。 すでにあれば失敗する。
    fn create_lock(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
        RealAutosaveFs.create_lock(path)
    }

    /// `path` に `bytes` を書く (すでにあれば作り直す)。
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        RealAutosaveFs.write_file(path, bytes)
    }

    /// すでにあるファイルの内容をディスクに書き出す (`File::sync_all`)。 ファイルがなければ失敗する。
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        RealAutosaveFs.sync_file(path)
    }

    /// `to` があれば置き換える。
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealAutosaveFs.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealAutosaveFs.remove_file(path)
    }

    /// 空のフォルダを消す。
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        RealAutosaveFs.remove_dir(path)
    }

    /// フォルダの直下のエントリのパスを、順序を決めずに返す。
    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        RealAutosaveFs.list_dir(path)
    }

    /// すでにある `session.lock` だけを、排他で開く (なければ作らず、`NotFound` で失敗する。
    /// ほかのプロセスが開いていれば失敗する)。 残ったセッションを調べるときに使う。
    fn open_lock_existing(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
        RealAutosaveFs.open_lock_existing(path)
    }

    /// ファイルの全バイトを読む。
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        RealAutosaveFs.read_file(path)
    }

    /// `path` があるか。
    fn exists(&self, path: &Path) -> bool {
        RealAutosaveFs.exists(path)
    }

    /// `path` がフォルダか。
    fn is_dir(&self, path: &Path) -> bool {
        RealAutosaveFs.is_dir(path)
    }
}

/// OS のファイルシステムに対する実装。
pub struct RealAutosaveFs;

impl AutosaveFs for RealAutosaveFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir(path)
    }

    fn create_lock(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // 共有モード 0: 開いている間は、ほかのプロセスはこのファイルを開けない
            options.share_mode(0);
        }
        Ok(Box::new(options.open(path)?))
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        // 書き込みで開き直す (Windows では、読み取り専用で開いたファイルの書き出しは失敗する)。 新しくは作らない
        OpenOptions::new().write(true).open(path)?.sync_all()
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        std::fs::read_dir(path)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect()
    }

    fn open_lock_existing(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
        // `create` を付けない: ないファイルは作らず、`NotFound` で失敗する
        let mut options = OpenOptions::new();
        options.write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // 共有モード 0: 開けたら、そのセッションを実行中のほかのアプリはいない。 開いている間は、ほかのプロセスも開けない
            options.share_mode(0);
        }
        Ok(Box::new(options.open(path)?))
    }

    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }
}

/// `session.json` のバイト列。 `{"project_path": <文字列か null>, "saved_at": <Unix 秒>}`。
pub fn session_json(project_path: Option<&Path>, saved_at: i64) -> Vec<u8> {
    let value = serde_json::json!({
        "project_path": project_path.map(|path| path.to_string_lossy().into_owned()),
        "saved_at": saved_at,
    });
    serde_json::to_vec_pretty(&value).unwrap_or_default()
}

/// 消す操作の結果。 すでにない (`NotFound`) ものは消せたものとして扱う。
fn removed(result: io::Result<()>) -> bool {
    match result {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// `dir` (`analysis\` か `sources\`) の中のファイルを名前の順にすべて消してから、`dir` を消す。 1 つ失敗しても残りの
/// ファイルは試みる。 すべて消せたら `true`。
fn remove_files_dir(fs: &dyn AutosaveFs, dir: &Path) -> bool {
    let mut files = match fs.list_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(_) => return false,
    };
    files.sort();
    let mut all_removed = true;
    for path in files {
        all_removed &= removed(fs.remove_file(&path));
    }
    all_removed && removed(fs.remove_dir(dir))
}

/// `analysis` の各解析結果を、`dir` (`analysis\`) に書く。 同じ名前のものがあれば、全バイトを読んで `analysis_hash` を
/// 名前のハッシュと比べる (f033)。 一致すれば書かない。 一致しなければ置き換える。 読めなければ書かない
/// (自動保存の失敗にしない)。 書くときは `dir` を (なければ) 作り、`<名前>.tmp` に書いてディスクに書き出し、
/// リネームして既存のものを上書きする (既存のものを先に消さない)。 失敗したら、その `.tmp` を消して失敗を返す。
/// すでに書いた (置き換えた) ファイルは消さない。
fn write_analysis_files(
    fs: &dyn AutosaveFs,
    dir: &Path,
    analysis: &[Arc<AnalysisFrames>],
) -> io::Result<()> {
    for frames in analysis {
        let bytes = encode_analysis_frames(frames);
        let hash = analysis_hash(&bytes);
        write_hashed_file(fs, dir, &analysis_file_name(&hash), &bytes, &hash.0)?;
    }
    Ok(())
}

/// `pitch_marks` の各ピッチマークを、解析結果と同じ規則 (`write_analysis_files` の説明) で `dir` (`analysis\`) に書く。
/// 名前は渡された `PitchMarksHash` で、中身はエンコードしたバイト列。
fn write_pitch_marks_files(
    fs: &dyn AutosaveFs,
    dir: &Path,
    pitch_marks: &[(Arc<PitchMarks>, PitchMarksHash)],
) -> io::Result<()> {
    for (marks, hash) in pitch_marks {
        let bytes = encode_pitch_marks(marks);
        write_hashed_file(fs, dir, &pitch_marks_file_name(hash), &bytes, &hash.0)?;
    }
    Ok(())
}

/// `dir` の `name` のファイルに `bytes` を書く。 同じ名前のものがあれば全バイトを読んで blake3 を `expected` (名前のハッシュ)
/// と比べ、一致すれば書かず、一致しなければ置き換え、読めなければ書かない。
fn write_hashed_file(
    fs: &dyn AutosaveFs,
    dir: &Path,
    name: &str,
    bytes: &[u8],
    expected: &[u8; 32],
) -> io::Result<()> {
    let target = dir.join(name);
    match check_existing_analysis_file(fs.exists(&target), || fs.read_file(&target), expected) {
        ExistingAnalysisFile::Matching | ExistingAnalysisFile::Unreadable => return Ok(()),
        ExistingAnalysisFile::Absent | ExistingAnalysisFile::Mismatched => {}
    }
    if !fs.is_dir(dir) {
        fs.create_dir_all(dir)?;
    }
    let tmp = dir.join(format!("{name}.tmp"));
    let placed = fs
        .write_file(&tmp, bytes)
        .and_then(|()| fs.sync_file(&tmp))
        .and_then(|()| fs.rename(&tmp, &target));
    if let Err(error) = placed {
        // 一時ファイルは残さない (消せなくても、次の書き込みが作り直す)
        let _ = fs.remove_file(&tmp);
        return Err(error);
    }
    Ok(())
}

/// `dir` (`analysis\`) の中の、名前が `<64 桁の小文字の 16 進>.bin` か `.bin.tmp` で、ハッシュが `referenced` (解析結果) にも
/// `pitch_marks` (ピッチマーク) にもないファイルを消す。 そのほかのファイルとフォルダには触れない。 失敗は無視する。
fn remove_unreferenced_analysis(
    fs: &dyn AutosaveFs,
    dir: &Path,
    referenced: &[AnalysisHash],
    pitch_marks: &[(Arc<PitchMarks>, PitchMarksHash)],
) {
    let Ok(entries) = fs.list_dir(dir) else {
        return;
    };
    for path in entries {
        let hash = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(analysis_hash_in_file_name);
        let kept = |hash: &AnalysisHash| {
            referenced.contains(hash) || pitch_marks.iter().any(|(_, listed)| listed.0 == hash.0)
        };
        if hash.is_some_and(|hash| !kept(&hash)) {
            let _ = fs.remove_file(&path);
        }
    }
}

/// 同じ名前のフォルダがあれば `-2`、`-3`、… を付けて、まだない名前のフォルダを作る。
fn create_unique_folder(fs: &dyn AutosaveFs, root: &Path, base_name: &str) -> io::Result<PathBuf> {
    // 同じ名前の衝突が果てしなく続く (偽のファイル操作など) 場合に止める
    const MAX_ATTEMPTS: u32 = 10_000;
    for number in 1..=MAX_ATTEMPTS {
        let name = if number == 1 {
            base_name.to_string()
        } else {
            format!("{base_name}-{number}")
        };
        let path = root.join(name);
        match fs.create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// 1 回の自動保存で書く 3 つのファイルの中身。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutosaveFiles {
    pub project: Vec<u8>,
    pub history: Vec<u8>,
    pub session: Vec<u8>,
}

/// 消した結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveOutcome {
    /// `session.lock` とフォルダを消した。
    Removed,
    /// `project.json` を消せなかった。 ほかのファイルを消さず、`session.lock` を閉じた。
    KeptIntact,
    /// `project.json` の後のファイルを消せなかった。 残りは消し、`session.lock` を閉じて、`session.lock` とフォルダを残した。
    KeptPartial,
}

/// 自分のセッションのフォルダと、開いている `session.lock`。
#[derive(Default)]
pub struct SessionDir {
    folder: Option<PathBuf>,
    lock: Option<Box<dyn LockHandle>>,
}

impl SessionDir {
    pub fn new() -> SessionDir {
        SessionDir::default()
    }

    /// 残ったセッションのフォルダ `folder` と、開いた `session.lock` を引き取る。
    pub fn adopt(folder: PathBuf, lock: Box<dyn LockHandle>) -> SessionDir {
        SessionDir {
            folder: Some(folder),
            lock: Some(lock),
        }
    }

    /// 作ったセッションのフォルダ。 まだなければ `None`。
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// `session.lock` を開いているか。
    pub fn has_lock(&self) -> bool {
        self.lock.is_some()
    }

    /// 自動保存のフォルダ `root` (なければ途中も作る) の下に、セッションのフォルダ `<base_name>` を作り、その中の
    /// `session.lock` を排他で作って開く。 同じ名前のフォルダがあれば `-2`、`-3`、… を付けて、まだない名前で作る。
    /// すでに自分のフォルダを作っていれば新しく作らずにそれを使い、`session.lock` がなければ作る。
    pub fn prepare(&mut self, fs: &dyn AutosaveFs, root: &Path, base_name: &str) -> io::Result<()> {
        if self.folder.is_none() {
            fs.create_dir_all(root)?;
            self.folder = Some(create_unique_folder(fs, root, base_name)?);
        }
        if self.lock.is_none()
            && let Some(folder) = &self.folder
        {
            self.lock = Some(fs.create_lock(&folder.join(LOCK_FILE))?);
        }
        Ok(())
    }

    /// 3 つのファイルを、`history.bin` → `session.json` → `project.json` の順に書く。 それぞれ一時ファイルに書き、
    /// ディスクに書き出してからリネームする。 失敗したら、その一時ファイルを消して失敗を返す (すでに置いたファイルは
    /// そのまま)。
    ///
    /// テスト専用。 解析結果は渡さない (`write_with_analysis` に空を渡すのと同じで、`analysis\` に名前の規則に合うファイルがあれば消す)。
    /// 本番は `write_with_analysis` を使う。
    #[cfg(test)]
    pub fn write(&self, fs: &dyn AutosaveFs, files: &AutosaveFiles) -> io::Result<()> {
        self.write_with_analysis(fs, files, &[], &[], &[])
    }

    /// 解析結果のファイル (`analysis\<ハッシュ>.bin`) を先に書き、続けて `write` と同じ 3 つのファイルを書き、最後に
    /// `referenced` にない解析結果のファイルを消す。 解析結果のファイルは、同じ名前があれば全バイトを読んで
    /// 名前のハッシュと比べ、一致すれば書かず、一致しなければ置き換え、読めなければ書かない (f033)。 書くときは
    /// `<名前>.tmp` に書いてディスクに書き出し、リネームする。 書くものがなければ `analysis\` は作らない。
    /// 解析結果のファイルの後に、ピッチマークのファイル (`analysis\<ハッシュ>.bin`) を同じ規則で書く。
    /// 解析結果かピッチマークのファイルを書けなければ、3 つのファイルを書かずに失敗を返す (すでに置いた・置き換えた
    /// ファイルは残す。 失敗した `.tmp` は消す)。 消す対象は名前が `<64 桁の小文字の 16 進>.bin` か `.bin.tmp` のもので、
    /// ハッシュが `referenced` にも `pitch_marks` にもないものだけで、消せなくても成功とする。
    pub fn write_with_analysis(
        &self,
        fs: &dyn AutosaveFs,
        files: &AutosaveFiles,
        analysis: &[Arc<AnalysisFrames>],
        referenced: &[AnalysisHash],
        pitch_marks: &[(Arc<PitchMarks>, PitchMarksHash)],
    ) -> io::Result<()> {
        let folder = self
            .folder
            .as_deref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let analysis_dir = folder.join(ANALYSIS_DIR);
        write_analysis_files(fs, &analysis_dir, analysis)?;
        write_pitch_marks_files(fs, &analysis_dir, pitch_marks)?;
        for (name, bytes) in [
            (HISTORY_FILE, &files.history),
            (SESSION_FILE, &files.session),
            (PROJECT_FILE, &files.project),
        ] {
            let target = folder.join(name);
            let tmp = folder.join(format!("{name}.tmp"));
            let placed = fs
                .write_file(&tmp, bytes)
                .and_then(|()| fs.sync_file(&tmp))
                .and_then(|()| fs.rename(&tmp, &target));
            if let Err(error) = placed {
                // 一時ファイルは残さない (消せなくても、次の書き込みが作り直す)
                let _ = fs.remove_file(&tmp);
                return Err(error);
            }
        }
        remove_unreferenced_analysis(fs, &analysis_dir, referenced, pitch_marks);
        Ok(())
    }

    /// 自分のセッションのフォルダを消す。 `session.lock` を開いたまま、最初に `project.json`、次にそれ以外のファイルを消し、
    /// その後に `session.lock` を閉じて、`session.lock` とフォルダを消す。 消すファイルがなければ成功として扱う。
    pub fn remove(&mut self, fs: &dyn AutosaveFs) -> RemoveOutcome {
        let Some(folder) = self.folder.clone() else {
            return RemoveOutcome::Removed;
        };
        // 1. `project.json` を最初に消す。 消せなければ、中身をそろったまま残す
        if !removed(fs.remove_file(&folder.join(PROJECT_FILE))) {
            self.lock = None;
            return RemoveOutcome::KeptIntact;
        }
        // 2. `session.lock` 以外の残りを、名前の順に消す。 1 つ失敗しても残りを試みる
        let mut remaining: Vec<PathBuf> = match fs.list_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(_) => {
                self.lock = None;
                return RemoveOutcome::KeptPartial;
            }
        };
        remaining.retain(|path| path.file_name().is_some_and(|name| name != LOCK_FILE));
        remaining.sort();
        let mut all_removed = true;
        for path in remaining {
            let is_files_dir = path
                .file_name()
                .is_some_and(|name| name == ANALYSIS_DIR || name == SOURCES_DIR)
                && fs.is_dir(&path);
            all_removed &= if is_files_dir {
                remove_files_dir(fs, &path)
            } else {
                removed(fs.remove_file(&path))
            };
        }
        // 3. `session.lock` を閉じてから、`session.lock` とフォルダを消す
        self.lock = None;
        if !all_removed {
            return RemoveOutcome::KeptPartial;
        }
        if !removed(fs.remove_file(&folder.join(LOCK_FILE))) || fs.remove_dir(&folder).is_err() {
            return RemoveOutcome::KeptPartial;
        }
        self.folder = None;
        RemoveOutcome::Removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::sync::Mutex;

    /// 操作を記録し、指定した操作を失敗させる偽のファイル操作。 ほかは実ファイルに委ねる。
    struct ScriptFs {
        calls: Mutex<Vec<(&'static str, PathBuf)>>,
        /// 失敗させる (操作名, ファイル名)。 ファイル名は、リネームでは移動先のもの。
        failing: Mutex<Vec<(&'static str, String)>>,
        /// `read_file` を失敗させるファイル名。 `calls` には記録しない。
        unreadable: Mutex<Vec<String>>,
    }

    impl ScriptFs {
        fn new() -> ScriptFs {
            ScriptFs {
                calls: Mutex::new(Vec::new()),
                failing: Mutex::new(Vec::new()),
                unreadable: Mutex::new(Vec::new()),
            }
        }

        fn fail(&self, op: &'static str, name: &str) {
            self.failing.lock().unwrap().push((op, name.to_string()));
        }

        /// `name` のファイルの `read_file` を失敗させる (ほかのファイルは読める)。 読み取りは記録しない。
        fn fail_read(&self, name: &str) {
            self.unreadable.lock().unwrap().push(name.to_string());
        }

        fn stop_failing(&self) {
            self.failing.lock().unwrap().clear();
        }

        /// 記録した操作のうち `op` のものの、ファイル名 (フォルダ名) を呼ばれた順に。
        fn names(&self, op: &str) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(called, _)| *called == op)
                .map(|(_, path)| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        }

        /// 記録した操作のうち `ops` のものを、呼ばれた順に (操作名, ファイル名) で。
        fn sequence(&self, ops: &[&str]) -> Vec<(String, String)> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(called, _)| ops.contains(called))
                .map(|(op, path)| {
                    (
                        (*op).to_string(),
                        path.file_name().unwrap().to_string_lossy().into_owned(),
                    )
                })
                .collect()
        }

        fn record(&self, op: &'static str, path: &Path) -> io::Result<()> {
            self.calls.lock().unwrap().push((op, path.to_path_buf()));
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let failing = self
                .failing
                .lock()
                .unwrap()
                .iter()
                .any(|(failing_op, failing_name)| *failing_op == op && *failing_name == name);
            if failing {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "偽の失敗 (テスト)",
                ))
            } else {
                Ok(())
            }
        }
    }

    impl AutosaveFs for ScriptFs {
        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            self.record("create_dir_all", path)?;
            RealAutosaveFs.create_dir_all(path)
        }

        fn create_dir(&self, path: &Path) -> io::Result<()> {
            self.record("create_dir", path)?;
            RealAutosaveFs.create_dir(path)
        }

        fn create_lock(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
            self.record("create_lock", path)?;
            RealAutosaveFs.create_lock(path)
        }

        fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            self.record("write_file", path)?;
            RealAutosaveFs.write_file(path, bytes)
        }

        fn sync_file(&self, path: &Path) -> io::Result<()> {
            self.record("sync_file", path)?;
            RealAutosaveFs.sync_file(path)
        }

        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.record("rename", to)?;
            RealAutosaveFs.rename(from, to)
        }

        fn remove_file(&self, path: &Path) -> io::Result<()> {
            self.record("remove_file", path)?;
            RealAutosaveFs.remove_file(path)
        }

        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            self.record("remove_dir", path)?;
            RealAutosaveFs.remove_dir(path)
        }

        fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if self.unreadable.lock().unwrap().contains(&name) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "偽の読み取りの失敗 (テスト)",
                ));
            }
            RealAutosaveFs.read_file(path)
        }
    }

    /// 排他で開けるか (開けるなら、ほかのプロセスはこのファイルを開いていない)。
    fn can_open_exclusively(path: &Path) -> bool {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new()
            .write(true)
            .share_mode(0)
            .open(path)
            .is_ok()
    }

    fn files() -> AutosaveFiles {
        AutosaveFiles {
            project: b"project-1".to_vec(),
            history: b"history-1".to_vec(),
            session: b"session-1".to_vec(),
        }
    }

    /// フォルダの直下の名前の一覧 (並べ替え済み)。
    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// 準備して 3 つのファイルを書いた状態。
    fn written(tmp: &TempDir, fs: &dyn AutosaveFs) -> SessionDir {
        let mut dir = SessionDir::new();
        dir.prepare(fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        dir.write(fs, &files()).unwrap();
        dir
    }

    #[test]
    fn the_lock_is_exclusive_while_held_and_free_after_it_is_closed() {
        let tmp = TempDir::new("autosave-lock");
        let path = tmp.path().join("session.lock");

        let held = RealAutosaveFs.create_lock(&path).expect("作れる");
        assert!(path.exists());
        assert_eq!(
            RealAutosaveFs.create_lock(&path).err().map(|e| e.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );
        assert!(!can_open_exclusively(&path), "開いている間は開けない");

        drop(held);
        assert!(can_open_exclusively(&path), "閉じたら開ける");
    }

    #[test]
    fn prepare_makes_the_missing_root_the_folder_and_the_lock() {
        let tmp = TempDir::new("autosave-prepare");
        let root = tmp.path().join("x").join("y");
        let mut dir = SessionDir::new();

        dir.prepare(&RealAutosaveFs, &root, "1000-42").unwrap();

        assert_eq!(dir.folder(), Some(root.join("1000-42").as_path()));
        assert!(dir.has_lock());
        assert!(root.join("1000-42").join("session.lock").is_file());
        assert!(!can_open_exclusively(
            &root.join("1000-42").join("session.lock")
        ));
    }

    #[test]
    fn prepare_appends_a_number_to_a_name_that_is_already_taken() {
        let tmp = TempDir::new("autosave-collision");
        let root = tmp.path().join("autosave");
        std::fs::create_dir_all(root.join("1000-42")).unwrap();

        let mut second = SessionDir::new();
        second.prepare(&RealAutosaveFs, &root, "1000-42").unwrap();
        assert_eq!(second.folder(), Some(root.join("1000-42-2").as_path()));

        let mut third = SessionDir::new();
        third.prepare(&RealAutosaveFs, &root, "1000-42").unwrap();
        assert_eq!(third.folder(), Some(root.join("1000-42-3").as_path()));
        assert_eq!(entries(&root), vec!["1000-42", "1000-42-2", "1000-42-3"]);
    }

    #[test]
    fn prepare_reuses_its_own_folder_when_only_the_lock_failed_before() {
        let tmp = TempDir::new("autosave-reuse");
        let root = tmp.path().join("autosave");
        let fs = ScriptFs::new();
        fs.fail("create_lock", "session.lock");
        let mut dir = SessionDir::new();

        let first = dir.prepare(&fs, &root, "1000-42");
        assert!(first.is_err());
        assert_eq!(dir.folder(), Some(root.join("1000-42").as_path()));
        assert!(!dir.has_lock());

        fs.stop_failing();
        dir.prepare(&fs, &root, "1000-42").unwrap();
        assert!(dir.has_lock());
        assert_eq!(entries(&root), vec!["1000-42"]);
        assert_eq!(fs.names("create_dir"), vec!["1000-42"]);
    }

    #[test]
    fn prepare_fails_and_makes_no_folder_when_the_root_cannot_be_made() {
        let tmp = TempDir::new("autosave-root-fails");
        let root = tmp.path().join("autosave");
        let fs = ScriptFs::new();
        fs.fail("create_dir_all", "autosave");
        let mut dir = SessionDir::new();

        assert!(dir.prepare(&fs, &root, "1000-42").is_err());

        assert_eq!(dir.folder(), None);
        assert!(!dir.has_lock());
        assert!(!root.exists());
    }

    #[test]
    fn write_puts_the_files_in_the_order_history_session_project() {
        let tmp = TempDir::new("autosave-write");
        let fs = ScriptFs::new();
        let dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();

        assert_eq!(
            fs.names("rename"),
            vec!["history.bin", "session.json", "project.json"]
        );
        assert_eq!(
            std::fs::read(folder.join("project.json")).unwrap(),
            b"project-1"
        );
        assert_eq!(
            std::fs::read(folder.join("history.bin")).unwrap(),
            b"history-1"
        );
        assert_eq!(
            std::fs::read(folder.join("session.json")).unwrap(),
            b"session-1"
        );
        assert_eq!(
            entries(&folder),
            vec![
                "history.bin",
                "project.json",
                "session.json",
                "session.lock"
            ]
        );
    }

    #[test]
    fn write_replaces_the_files_of_the_previous_write() {
        let tmp = TempDir::new("autosave-rewrite");
        let dir = written(&tmp, &RealAutosaveFs);

        let second = AutosaveFiles {
            project: b"project-2".to_vec(),
            history: b"history-2".to_vec(),
            session: b"session-2".to_vec(),
        };
        dir.write(&RealAutosaveFs, &second).unwrap();

        let folder = dir.folder().unwrap();
        assert_eq!(
            std::fs::read(folder.join("project.json")).unwrap(),
            b"project-2"
        );
        assert_eq!(
            std::fs::read(folder.join("history.bin")).unwrap(),
            b"history-2"
        );
        assert_eq!(
            std::fs::read(folder.join("session.json")).unwrap(),
            b"session-2"
        );
    }

    #[test]
    fn a_failed_rename_of_project_json_leaves_the_other_two_files_and_no_temporary_file() {
        let tmp = TempDir::new("autosave-write-fails");
        let fs = ScriptFs::new();
        fs.fail("rename", "project.json");
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();

        assert!(dir.write(&fs, &files()).is_err());

        assert_eq!(
            entries(dir.folder().unwrap()),
            vec!["history.bin", "session.json", "session.lock"]
        );
    }

    #[test]
    fn a_failed_write_of_the_first_file_writes_nothing_else() {
        let tmp = TempDir::new("autosave-write-first");
        let fs = ScriptFs::new();
        fs.fail("write_file", "history.bin.tmp");
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();

        assert!(dir.write(&fs, &files()).is_err());

        assert_eq!(entries(dir.folder().unwrap()), vec!["session.lock"]);
        assert!(fs.names("rename").is_empty());
    }

    #[test]
    fn p10_autosave_syncs_each_tmp_file_before_its_rename() {
        let tmp = TempDir::new("autosave-p10");
        let fs = ScriptFs::new();
        let dir = written(&tmp, &fs);

        let pair = |op: &str, name: &str| (op.to_string(), name.to_string());
        assert_eq!(
            fs.sequence(&["write_file", "sync_file", "rename"]),
            vec![
                pair("write_file", "history.bin.tmp"),
                pair("sync_file", "history.bin.tmp"),
                pair("rename", "history.bin"),
                pair("write_file", "session.json.tmp"),
                pair("sync_file", "session.json.tmp"),
                pair("rename", "session.json"),
                pair("write_file", "project.json.tmp"),
                pair("sync_file", "project.json.tmp"),
                pair("rename", "project.json"),
            ]
        );
        assert_eq!(
            std::fs::read(dir.folder().unwrap().join("project.json")).unwrap(),
            b"project-1"
        );
    }

    #[test]
    fn p11_a_failed_autosave_sync_removes_the_tmp_file_and_writes_nothing_later() {
        let tmp = TempDir::new("autosave-p11");
        let fs = ScriptFs::new();
        fs.fail("sync_file", "session.json.tmp");
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();

        assert!(dir.write(&fs, &files()).is_err());

        // history.bin は置いた後。 session.json.tmp は消え、project.json は書かれない
        assert_eq!(
            entries(dir.folder().unwrap()),
            vec!["history.bin", "session.lock"]
        );
        assert_eq!(fs.names("rename"), vec!["history.bin"]);
        assert!(
            fs.names("write_file")
                .iter()
                .all(|n| n != "project.json.tmp")
        );
    }

    #[test]
    fn remove_deletes_project_json_first_then_the_rest_then_the_lock_and_the_folder() {
        let tmp = TempDir::new("autosave-remove");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        let lock_path = folder.join("session.lock");

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::Removed);
        assert_eq!(
            fs.names("remove_file"),
            vec![
                "project.json",
                "history.bin",
                "session.json",
                "session.lock"
            ]
        );
        assert_eq!(fs.names("remove_dir"), vec!["1000-42"]);
        assert!(!folder.exists());
        assert!(!lock_path.exists());
        assert!(!dir.has_lock());
    }

    #[test]
    fn remove_keeps_every_file_when_project_json_cannot_be_removed_and_closes_the_lock() {
        let tmp = TempDir::new("autosave-remove-project-fails");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        fs.fail("remove_file", "project.json");

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::KeptIntact);
        assert_eq!(fs.names("remove_file"), vec!["project.json"]);
        assert_eq!(
            entries(&folder),
            vec![
                "history.bin",
                "project.json",
                "session.json",
                "session.lock"
            ]
        );
        assert!(can_open_exclusively(&folder.join("session.lock")));
        assert!(!dir.has_lock());
    }

    #[test]
    fn remove_tries_every_remaining_file_and_keeps_the_lock_and_folder_when_one_fails() {
        let tmp = TempDir::new("autosave-remove-later-fails");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        fs.fail("remove_file", "session.json");

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::KeptPartial);
        assert_eq!(
            fs.names("remove_file"),
            vec!["project.json", "history.bin", "session.json"]
        );
        assert_eq!(entries(&folder), vec!["session.json", "session.lock"]);
        assert!(can_open_exclusively(&folder.join("session.lock")));
        assert!(fs.names("remove_dir").is_empty());
    }

    #[test]
    fn remove_keeps_the_lock_open_until_the_other_files_are_gone() {
        // 各ファイルを消す時点で、`session.lock` はまだ開いている
        struct Probe {
            lock_path: PathBuf,
            free_at_removal: Mutex<Vec<(String, bool)>>,
        }
        impl AutosaveFs for Probe {
            fn remove_file(&self, path: &Path) -> io::Result<()> {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if name != "session.lock" {
                    self.free_at_removal
                        .lock()
                        .unwrap()
                        .push((name, can_open_exclusively(&self.lock_path)));
                }
                RealAutosaveFs.remove_file(path)
            }
        }
        let tmp = TempDir::new("autosave-remove-lock-open");
        let mut dir = written(&tmp, &RealAutosaveFs);
        let probe = Probe {
            lock_path: dir.folder().unwrap().join("session.lock"),
            free_at_removal: Mutex::new(Vec::new()),
        };

        dir.remove(&probe);

        assert_eq!(
            *probe.free_at_removal.lock().unwrap(),
            vec![
                ("project.json".to_string(), false),
                ("history.bin".to_string(), false),
                ("session.json".to_string(), false),
            ]
        );
    }

    #[test]
    fn remove_treats_a_missing_project_json_as_removed() {
        let tmp = TempDir::new("autosave-remove-nothing-written");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::Removed);
        assert!(!tmp.path().join("autosave").join("1000-42").exists());
    }

    #[test]
    fn remove_without_a_lock_deletes_the_files_and_the_folder() {
        let tmp = TempDir::new("autosave-remove-no-lock");
        let root = tmp.path().join("autosave");
        let fs = ScriptFs::new();
        fs.fail("create_lock", "session.lock");
        let mut dir = SessionDir::new();
        assert!(dir.prepare(&fs, &root, "1000-42").is_err());
        std::fs::write(root.join("1000-42").join("history.bin"), b"x").unwrap();

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::Removed);
        assert!(!root.join("1000-42").exists());
        assert_eq!(entries(&root), Vec::<String>::new());
    }

    #[test]
    fn remove_does_nothing_when_no_folder_was_made() {
        let mut dir = SessionDir::new();
        assert_eq!(dir.remove(&RealAutosaveFs), RemoveOutcome::Removed);
    }

    #[test]
    fn open_lock_existing_opens_a_free_lock_exclusively_and_never_creates_one() {
        let tmp = TempDir::new("autosave-open-existing");
        let missing = tmp.path().join("session.lock");

        // ないファイルは作らず、`NotFound` で失敗する
        assert_eq!(
            RealAutosaveFs
                .open_lock_existing(&missing)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
        assert!(!missing.exists());

        // 閉じているファイルは開け、開いている間はほかが開けない
        std::fs::write(&missing, b"").unwrap();
        let held = RealAutosaveFs.open_lock_existing(&missing);
        assert!(held.is_ok(), "閉じている lock は開ける: {:?}", held.err());
        assert!(!can_open_exclusively(&missing));
        // 開いている lock は、もう一度は開けない
        assert!(RealAutosaveFs.open_lock_existing(&missing).is_err());
        drop(held);
        assert!(can_open_exclusively(&missing));
    }

    #[test]
    fn open_lock_existing_fails_for_a_lock_another_session_holds() {
        let tmp = TempDir::new("autosave-open-held");
        let path = tmp.path().join("session.lock");
        let _held = RealAutosaveFs.create_lock(&path).unwrap();

        assert!(RealAutosaveFs.open_lock_existing(&path).is_err());
    }

    #[test]
    fn sync_file_succeeds_on_an_existing_file_and_fails_on_a_missing_one_without_creating_it() {
        let tmp = TempDir::new("autosave-sync-file");
        let path = tmp.path().join("history.bin.tmp");
        std::fs::write(&path, b"abc").unwrap();
        assert!(RealAutosaveFs.sync_file(&path).is_ok());
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");

        let missing = tmp.path().join("missing.tmp");
        assert_eq!(
            RealAutosaveFs.sync_file(&missing).err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
        assert!(!missing.exists());
    }

    #[test]
    fn the_default_write_sync_and_rename_act_on_the_real_files() {
        /// 何も差し替えない実装。 どのメソッドもトレイトの既定を使う。
        struct Defaults;
        impl AutosaveFs for Defaults {}

        let tmp = TempDir::new("autosave-defaults");
        let from = tmp.path().join("history.bin.tmp");
        let to = tmp.path().join("history.bin");
        std::fs::write(&to, b"old").unwrap();

        Defaults.write_file(&from, b"new").unwrap();
        // 書けていないときも、読みの失敗ではなくこの確認で落ちるようにする
        assert_eq!(
            std::fs::read(&from).ok().as_deref(),
            Some(b"new".as_slice())
        );
        assert!(Defaults.sync_file(&from).is_ok());

        // 移し先があれば置き換える
        Defaults.rename(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());

        assert_eq!(
            Defaults.sync_file(&from).err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
        assert!(!from.exists());
    }

    #[test]
    fn read_file_exists_and_is_dir_report_the_real_files() {
        let tmp = TempDir::new("autosave-read");
        let file = tmp.path().join("session.json");
        std::fs::write(&file, b"{\"a\":1}").unwrap();

        assert_eq!(RealAutosaveFs.read_file(&file).unwrap(), b"{\"a\":1}");
        assert!(RealAutosaveFs.read_file(&tmp.path().join("none")).is_err());
        assert!(RealAutosaveFs.exists(&file));
        assert!(!RealAutosaveFs.exists(&tmp.path().join("none")));
        assert!(RealAutosaveFs.is_dir(tmp.path()));
        assert!(!RealAutosaveFs.is_dir(&file));
        assert!(!RealAutosaveFs.is_dir(&tmp.path().join("none")));
    }

    #[test]
    fn an_adopted_folder_is_removed_in_the_same_order_as_an_own_folder() {
        let tmp = TempDir::new("autosave-adopt");
        let fs = ScriptFs::new();
        let written = written(&tmp, &fs);
        let folder = written.folder().unwrap().to_path_buf();
        // 異常終了を模す: lock を閉じ、別のセッションが開き直して引き取る
        drop(written);
        let lock = RealAutosaveFs.open_lock_existing(&folder.join("session.lock"));
        assert!(
            lock.is_ok(),
            "残った lock を開ける: {:?}",
            lock.as_ref().err()
        );
        let mut adopted = SessionDir::adopt(folder.clone(), lock.unwrap());
        assert_eq!(adopted.folder(), Some(folder.as_path()));
        assert!(adopted.has_lock());
        assert!(!can_open_exclusively(&folder.join("session.lock")));
        let removals_before = fs.names("remove_file").len();

        let outcome = adopted.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::Removed);
        assert_eq!(
            fs.names("remove_file")[removals_before..],
            [
                "project.json",
                "history.bin",
                "session.json",
                "session.lock"
            ]
        );
        assert!(!folder.exists());
    }

    #[test]
    fn session_json_holds_the_project_path_and_the_integer_saved_at() {
        let without = session_json(None, 60);
        let with = session_json(Some(Path::new(r"C:\music\song.voxproj")), 1767225600);

        let without: serde_json::Value = serde_json::from_slice(&without).unwrap();
        let with: serde_json::Value = serde_json::from_slice(&with).unwrap();
        assert_eq!(
            without,
            serde_json::json!({"project_path": null, "saved_at": 60})
        );
        assert_eq!(
            with,
            serde_json::json!({"project_path": r"C:\music\song.voxproj", "saved_at": 1767225600})
        );
        assert!(with["saved_at"].is_i64(), "整数の形で書く");
    }

    // ---- 解析結果のファイル (f030) ----

    /// 2 フレームの解析結果のファイルの全バイトを、feature doc の表の順に literal の値から組み立てる。
    fn analysis_bytes(center: f64) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXANLS1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&48000u32.to_le_bytes());
        bytes.extend_from_slice(&480u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&2u64.to_le_bytes());
        for f0 in [center, f64::NAN] {
            bytes.extend_from_slice(&f0.to_le_bytes());
        }
        for drift in [1.5, f64::NAN] {
            bytes.extend_from_slice(&drift.to_le_bytes());
        }
        for probability in [0.9f32, 0.1] {
            bytes.extend_from_slice(&probability.to_le_bytes());
        }
        for loudness in [-20.0f32, -30.0] {
            bytes.extend_from_slice(&loudness.to_le_bytes());
        }
        bytes.extend_from_slice(&[2u8, 1]);
        bytes
    }

    /// `analysis_bytes(center)` と同じ値。
    fn analysis_frames(center: f64) -> Arc<AnalysisFrames> {
        use vox_model::{Cents, FrameClass};
        let frames = AnalysisFrames::new(
            48000,
            480,
            1,
            vec![Some(Cents(center)), None],
            vec![Some(Cents(1.5)), None],
            vec![0.9, 0.1],
            vec![-20.0, -30.0],
            vec![FrameClass::Voiced, FrameClass::Unvoiced],
        );
        assert!(frames.is_some(), "正しい列");
        Arc::new(frames.unwrap())
    }

    const F: f64 = 6900.0;
    const G: f64 = 7000.0;
    const H: f64 = 7100.0;

    fn hex_of(center: f64) -> String {
        blake3::hash(&analysis_bytes(center)).to_hex().to_string()
    }

    fn hash_of(center: f64) -> AnalysisHash {
        AnalysisHash(*blake3::hash(&analysis_bytes(center)).as_bytes())
    }

    /// 解析結果のファイルの名前 (`<64 桁の小文字の 16 進>.bin`)。
    fn name_of(center: f64) -> String {
        format!("{}.bin", hex_of(center))
    }

    fn tmp_name_of(center: f64) -> String {
        format!("{}.bin.tmp", hex_of(center))
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    /// 準備して、`centers` の解析結果を渡して 3 つのファイルを書いた状態。
    fn written_with(tmp: &TempDir, fs: &dyn AutosaveFs, centers: &[f64]) -> SessionDir {
        let mut dir = SessionDir::new();
        dir.prepare(fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let analysis: Vec<_> = centers.iter().map(|c| analysis_frames(*c)).collect();
        let referenced: Vec<_> = centers.iter().map(|c| hash_of(*c)).collect();
        dir.write_with_analysis(fs, &files(), &analysis, &referenced, &[])
            .unwrap();
        dir
    }

    #[test]
    fn write_with_analysis_puts_the_analysis_files_before_the_three_files() {
        let tmp = TempDir::new("autosave-analysis-order");
        let fs = ScriptFs::new();
        let dir = written_with(&tmp, &fs, &[F, G]);
        let folder = dir.folder().unwrap().to_path_buf();

        let pair = |op: &str, name: String| (op.to_string(), name);
        assert_eq!(
            fs.sequence(&["write_file", "sync_file", "rename"]),
            vec![
                pair("write_file", tmp_name_of(F)),
                pair("sync_file", tmp_name_of(F)),
                pair("rename", name_of(F)),
                pair("write_file", tmp_name_of(G)),
                pair("sync_file", tmp_name_of(G)),
                pair("rename", name_of(G)),
                pair("write_file", "history.bin.tmp".to_string()),
                pair("sync_file", "history.bin.tmp".to_string()),
                pair("rename", "history.bin".to_string()),
                pair("write_file", "session.json.tmp".to_string()),
                pair("sync_file", "session.json.tmp".to_string()),
                pair("rename", "session.json".to_string()),
                pair("write_file", "project.json.tmp".to_string()),
                pair("sync_file", "project.json.tmp".to_string()),
                pair("rename", "project.json".to_string()),
            ]
        );
        assert_eq!(
            entries(&folder),
            vec![
                "analysis",
                "history.bin",
                "project.json",
                "session.json",
                "session.lock"
            ]
        );
        assert_eq!(
            entries(&folder.join("analysis")),
            sorted(vec![name_of(F), name_of(G)])
        );
        assert_eq!(
            std::fs::read(folder.join("analysis").join(name_of(F))).unwrap(),
            analysis_bytes(F)
        );
        assert_eq!(
            std::fs::read(folder.join("analysis").join(name_of(G))).unwrap(),
            analysis_bytes(G)
        );
    }

    #[test]
    fn write_with_analysis_replaces_a_file_whose_name_matches_but_content_does_not() {
        let tmp = TempDir::new("autosave-analysis-existing");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let folder = dir.folder().unwrap().to_path_buf();
        // F は同じ名前のファイルがあるが、中身が名前のハッシュと合わない (置き換える)。 G はない
        std::fs::create_dir(folder.join("analysis")).unwrap();
        std::fs::write(folder.join("analysis").join(name_of(F)), b"existing").unwrap();

        dir.write_with_analysis(
            &fs,
            &files(),
            &[analysis_frames(F), analysis_frames(G)],
            &[hash_of(F), hash_of(G)],
            &[],
        )
        .unwrap();

        let written_tmp: Vec<String> = fs
            .names("write_file")
            .into_iter()
            .filter(|name| name.len() == 64 + ".bin.tmp".len())
            .collect();
        assert_eq!(written_tmp, vec![tmp_name_of(F), tmp_name_of(G)]);
        assert_eq!(
            std::fs::read(folder.join("analysis").join(name_of(F))).unwrap(),
            analysis_bytes(F)
        );
        assert_eq!(
            std::fs::read(folder.join("analysis").join(name_of(G))).unwrap(),
            analysis_bytes(G)
        );
    }

    // ---- 名前と中身の合わない解析結果のファイルの置き換え (f033) ----

    /// `dir` の `analysis\` の中の、解析結果 `center` のファイルのパス。
    fn analysis_path(dir: &SessionDir, center: f64) -> PathBuf {
        dir.folder().unwrap().join("analysis").join(name_of(center))
    }

    /// 同じ `dir` に、`centers` の解析結果を渡してもう一度 `write_with_analysis` する。
    fn write_again(dir: &SessionDir, fs: &dyn AutosaveFs, centers: &[f64]) -> io::Result<()> {
        let analysis: Vec<_> = centers.iter().map(|c| analysis_frames(*c)).collect();
        let referenced: Vec<_> = centers.iter().map(|c| hash_of(*c)).collect();
        dir.write_with_analysis(fs, &files(), &analysis, &referenced, &[])
    }

    /// 記録した `write_file` のうち、解析結果の `.tmp` (名前が 64 桁 + `.bin.tmp`) のもの。
    fn analysis_tmp_writes(fs: &ScriptFs) -> Vec<String> {
        fs.names("write_file")
            .into_iter()
            .filter(|name| name.len() == 64 + ".bin.tmp".len())
            .collect()
    }

    #[test]
    fn b1_autosave_does_not_rewrite_a_file_whose_name_and_content_match() {
        let tmp = TempDir::new("autosave-b1");
        let dir = written_with(&tmp, &RealAutosaveFs, &[F, G]);
        let modified = |center: f64| {
            std::fs::metadata(analysis_path(&dir, center))
                .unwrap()
                .modified()
                .unwrap()
        };
        let (modified_f, modified_g) = (modified(F), modified(G));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let fs = ScriptFs::new();

        write_again(&dir, &fs, &[F, G]).unwrap();

        assert_eq!(modified(F), modified_f);
        assert_eq!(modified(G), modified_g);
        assert_eq!(
            std::fs::read(analysis_path(&dir, F)).unwrap(),
            analysis_bytes(F)
        );
        assert_eq!(
            std::fs::read(analysis_path(&dir, G)).unwrap(),
            analysis_bytes(G)
        );
        assert_eq!(analysis_tmp_writes(&fs), Vec::<String>::new());
    }

    #[test]
    fn b2_autosave_replaces_a_file_with_one_flipped_byte() {
        let tmp = TempDir::new("autosave-b2");
        let dir = written_with(&tmp, &RealAutosaveFs, &[F, G]);
        let mut broken = analysis_bytes(F);
        *broken.last_mut().unwrap() ^= 0x01;
        assert_ne!(broken, analysis_bytes(F));
        std::fs::write(analysis_path(&dir, F), &broken).unwrap();
        let fs = ScriptFs::new();

        write_again(&dir, &fs, &[F, G]).unwrap();

        assert_eq!(
            std::fs::read(analysis_path(&dir, F)).unwrap(),
            analysis_bytes(F)
        );
        assert_eq!(analysis_tmp_writes(&fs), vec![tmp_name_of(F)]);
        assert_eq!(
            entries(&dir.folder().unwrap().join("analysis")),
            sorted(vec![name_of(F), name_of(G)])
        );
    }

    #[test]
    fn b3_autosave_replaces_a_file_that_is_one_byte_shorter_one_byte_longer_or_empty() {
        let correct = analysis_bytes(F);
        let mut shorter = correct.clone();
        shorter.pop();
        let mut longer = correct.clone();
        longer.push(0x00);
        for (label, broken) in [
            ("-1 バイト", shorter),
            ("+1 バイト", longer),
            ("空", Vec::new()),
        ] {
            let tmp = TempDir::new("autosave-b3");
            let dir = written_with(&tmp, &RealAutosaveFs, &[F, G]);
            std::fs::write(analysis_path(&dir, F), &broken).unwrap();
            let fs = ScriptFs::new();

            write_again(&dir, &fs, &[F, G]).unwrap();

            assert_eq!(
                std::fs::read(analysis_path(&dir, F)).unwrap(),
                analysis_bytes(F),
                "{label}"
            );
            assert_eq!(analysis_tmp_writes(&fs), vec![tmp_name_of(F)], "{label}");
        }
    }

    #[test]
    fn b4_autosave_leaves_an_unreadable_file_or_a_folder_alone_and_still_succeeds() {
        // (a) 読み取りの失敗を差し込む。 F は化けたまま残り、F の .tmp は書かない
        let tmp = TempDir::new("autosave-b4-read");
        let dir = written_with(&tmp, &RealAutosaveFs, &[F, G]);
        let mut broken = analysis_bytes(F);
        *broken.last_mut().unwrap() ^= 0x01;
        std::fs::write(analysis_path(&dir, F), &broken).unwrap();
        let fs = ScriptFs::new();
        fs.fail_read(&name_of(F));

        let result = write_again(&dir, &fs, &[F, G]);

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(std::fs::read(analysis_path(&dir, F)).unwrap(), broken);
        assert_eq!(analysis_tmp_writes(&fs), Vec::<String>::new());

        // (b) F の名前のフォルダがある。 フォルダは残る
        let tmp = TempDir::new("autosave-b4-folder");
        let dir = written_with(&tmp, &RealAutosaveFs, &[G]);
        std::fs::create_dir(analysis_path(&dir, F)).unwrap();
        let fs = ScriptFs::new();

        let result = write_again(&dir, &fs, &[F, G]);

        assert!(result.is_ok(), "{result:?}");
        assert!(analysis_path(&dir, F).is_dir());
        assert_eq!(analysis_tmp_writes(&fs), Vec::<String>::new());
    }

    #[test]
    fn b5_a_failed_replacement_writes_none_of_the_three_files_and_keeps_the_broken_file() {
        for (op, name) in [
            ("write_file", tmp_name_of(F)),
            ("sync_file", tmp_name_of(F)),
            ("rename", name_of(F)),
        ] {
            let tmp = TempDir::new("autosave-b5");
            let dir = written_with(&tmp, &RealAutosaveFs, &[F, G]);
            let mut broken = analysis_bytes(F);
            *broken.last_mut().unwrap() ^= 0x01;
            std::fs::write(analysis_path(&dir, F), &broken).unwrap();
            let fs = ScriptFs::new();
            fs.fail(op, &name);

            let result = write_again(&dir, &fs, &[F, G]);

            assert!(result.is_err(), "{op} {name}");
            assert!(
                fs.names("rename")
                    .iter()
                    .all(|renamed| renamed != "history.bin"
                        && renamed != "session.json"
                        && renamed != "project.json"),
                "{op}"
            );
            assert!(
                fs.names("write_file")
                    .iter()
                    .all(|written| written != "history.bin.tmp"
                        && written != "session.json.tmp"
                        && written != "project.json.tmp"),
                "{op}: 3 つのファイルの .tmp は書かない"
            );
            assert_eq!(
                std::fs::read(analysis_path(&dir, F)).unwrap(),
                broken,
                "{op}: 化けたまま残る"
            );
            assert_eq!(
                entries(&dir.folder().unwrap().join("analysis")),
                sorted(vec![name_of(F), name_of(G)]),
                "{op}: .tmp は残らない"
            );
        }
    }

    #[test]
    fn b6_a_replaced_file_stays_when_a_later_step_of_the_autosave_fails() {
        // 置き換えた後に、別の解析結果 H の .tmp の書き込み、または project.json のリネームが失敗する
        for (op, name) in [
            ("write_file", tmp_name_of(H)),
            ("rename", "project.json".to_string()),
        ] {
            let tmp = TempDir::new("autosave-b6");
            let dir = written_with(&tmp, &RealAutosaveFs, &[F, G]);
            let mut broken = analysis_bytes(F);
            *broken.last_mut().unwrap() ^= 0x01;
            std::fs::write(analysis_path(&dir, F), &broken).unwrap();
            let fs = ScriptFs::new();
            fs.fail(op, &name);

            let result = write_again(&dir, &fs, &[F, G, H]);

            assert!(result.is_err(), "{op} {name}");
            assert_eq!(
                std::fs::read(analysis_path(&dir, F)).unwrap(),
                analysis_bytes(F),
                "{op} {name}: 置き換えた F は残る"
            );
        }
    }

    #[test]
    fn write_with_analysis_does_not_make_the_analysis_folder_when_there_is_nothing_to_write() {
        let tmp = TempDir::new("autosave-analysis-none");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();

        dir.write_with_analysis(&fs, &files(), &[], &[], &[])
            .unwrap();

        assert_eq!(
            entries(dir.folder().unwrap()),
            vec![
                "history.bin",
                "project.json",
                "session.json",
                "session.lock"
            ]
        );
        assert!(!fs.names("create_dir_all").contains(&"analysis".to_string()));
    }

    #[test]
    fn a_failure_writing_an_analysis_file_writes_none_of_the_three_files() {
        // 2 つ目のファイル (G) の書き込み・書き出し・リネームのどこで失敗しても、3 つのファイルは書かれず、
        // 失敗した `.tmp` は残らず、すでに置いた F は残る
        for (op, name) in [
            ("write_file", tmp_name_of(G)),
            ("sync_file", tmp_name_of(G)),
            ("rename", name_of(G)),
        ] {
            let tmp = TempDir::new("autosave-analysis-fails");
            let fs = ScriptFs::new();
            fs.fail(op, &name);
            let mut dir = SessionDir::new();
            dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
                .unwrap();
            let folder = dir.folder().unwrap().to_path_buf();

            let result = dir.write_with_analysis(
                &fs,
                &files(),
                &[analysis_frames(F), analysis_frames(G)],
                &[hash_of(F), hash_of(G)],
                &[],
            );

            assert!(result.is_err(), "{op} {name}");
            assert_eq!(entries(&folder), vec!["analysis", "session.lock"], "{op}");
            assert_eq!(
                entries(&folder.join("analysis")),
                vec![name_of(F)],
                "{op}: 書けた F は残り、失敗した G の .tmp は残らない"
            );
            assert!(
                fs.names("rename")
                    .iter()
                    .all(|renamed| renamed != "history.bin"
                        && renamed != "session.json"
                        && renamed != "project.json"),
                "{op}"
            );
        }
    }

    #[test]
    fn a_failure_making_the_analysis_folder_writes_none_of_the_three_files() {
        let tmp = TempDir::new("autosave-analysis-folder-fails");
        let fs = ScriptFs::new();
        fs.fail("create_dir_all", "analysis");
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();

        let result =
            dir.write_with_analysis(&fs, &files(), &[analysis_frames(F)], &[hash_of(F)], &[]);

        assert!(result.is_err());
        assert_eq!(entries(dir.folder().unwrap()), vec!["session.lock"]);
    }

    #[test]
    fn write_with_analysis_removes_only_unreferenced_files_that_follow_the_name_rule() {
        let tmp = TempDir::new("autosave-analysis-cleanup");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let folder = dir.folder().unwrap().to_path_buf();
        let analysis_dir = folder.join("analysis");
        std::fs::create_dir(&analysis_dir).unwrap();
        let other_hex = blake3::hash(b"other").to_hex().to_string();
        let put = |name: &str| std::fs::write(analysis_dir.join(name), b"x").unwrap();
        // どの版も参照しない、名前の規則に合うファイル (消える): H の .bin と .bin.tmp
        put(&name_of(H));
        put(&tmp_name_of(H));
        // 参照するが、渡された解析結果にない G のファイル (残る)
        put(&name_of(G));
        // 名前の規則に合わないもの (残る): 63 桁、大文字の 16 進、`.txt`、サブフォルダ
        put(&format!("{}.bin", &other_hex[..63]));
        put(&format!("{}.bin", other_hex.to_uppercase()));
        put("notes.txt");
        std::fs::create_dir(analysis_dir.join("sub")).unwrap();

        dir.write_with_analysis(
            &fs,
            &files(),
            &[analysis_frames(F)],
            &[hash_of(F), hash_of(G)],
            &[],
        )
        .unwrap();

        assert_eq!(
            entries(&analysis_dir),
            sorted(vec![
                name_of(F),
                name_of(G),
                format!("{}.bin", &other_hex[..63]),
                format!("{}.bin", other_hex.to_uppercase()),
                "notes.txt".to_string(),
                "sub".to_string(),
            ])
        );
    }

    // ---- ピッチマークのファイル (f046) ----

    /// 解析 `center` の組のピッチマーク (音源 `[1; 32]`、48000 Hz、版 1) のファイルの全バイトを、feature doc の表の順に
    /// literal の値から組み立てる。
    fn pitch_bytes(center: f64, marks: &[u64]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXPMRK1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&48000u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&[1; 32]);
        bytes.extend_from_slice(&hash_of(center).0);
        bytes.extend_from_slice(&(marks.len() as u64).to_le_bytes());
        for mark in marks {
            bytes.extend_from_slice(&mark.to_le_bytes());
        }
        bytes
    }

    /// `pitch_bytes(center, values)` と同じ値のピッチマークと、そのファイルのハッシュ。
    fn pitch_marks(center: f64, values: &[u64]) -> (Arc<PitchMarks>, PitchMarksHash) {
        let marks = PitchMarks::new(
            vox_model::SourceHash([1; 32]),
            hash_of(center),
            48000,
            1,
            values
                .iter()
                .map(|value| vox_model::SourceFrame(*value))
                .collect(),
        );
        assert!(marks.is_some(), "狭義に増える列");
        let hash = PitchMarksHash(*blake3::hash(&pitch_bytes(center, values)).as_bytes());
        (Arc::new(marks.unwrap()), hash)
    }

    fn pitch_name(marks: &(Arc<PitchMarks>, PitchMarksHash)) -> String {
        format!("{}.bin", blake3::Hash::from_bytes(marks.1.0).to_hex())
    }

    const PF: [u64; 3] = [100, 209, 318];
    const PG: [u64; 2] = [7, 8];

    #[test]
    fn write_with_analysis_puts_the_pitch_marks_files_after_the_analysis_files_and_before_the_three_files()
     {
        let tmp = TempDir::new("autosave-pitch-order");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let folder = dir.folder().unwrap().to_path_buf();
        let (pf, pg) = (pitch_marks(F, &PF), pitch_marks(G, &PG));

        dir.write_with_analysis(
            &fs,
            &files(),
            &[analysis_frames(F), analysis_frames(G)],
            &[hash_of(F), hash_of(G)],
            &[pf.clone(), pg.clone()],
        )
        .unwrap();

        assert_eq!(
            fs.names("rename"),
            vec![
                name_of(F),
                name_of(G),
                pitch_name(&pf),
                pitch_name(&pg),
                "history.bin".to_string(),
                "session.json".to_string(),
                "project.json".to_string(),
            ]
        );
        assert_eq!(
            entries(&folder.join("analysis")),
            sorted(vec![
                name_of(F),
                name_of(G),
                pitch_name(&pf),
                pitch_name(&pg)
            ])
        );
        assert_eq!(
            std::fs::read(folder.join("analysis").join(pitch_name(&pf))).unwrap(),
            pitch_bytes(F, &PF)
        );
        assert_eq!(
            std::fs::read(folder.join("analysis").join(pitch_name(&pg))).unwrap(),
            pitch_bytes(G, &PG)
        );
    }

    #[test]
    fn write_with_analysis_replaces_a_pitch_marks_file_whose_name_matches_but_content_does_not_and_keeps_a_matching_one()
     {
        let tmp = TempDir::new("autosave-pitch-existing");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let folder = dir.folder().unwrap().to_path_buf();
        let analysis_dir = folder.join("analysis");
        let (pf, pg) = (pitch_marks(F, &PF), pitch_marks(G, &PG));
        // PF は名前と中身が合う。 PG は同じ名前のファイルがあるが、中身が合わない
        std::fs::create_dir(&analysis_dir).unwrap();
        std::fs::write(analysis_dir.join(pitch_name(&pf)), pitch_bytes(F, &PF)).unwrap();
        std::fs::write(analysis_dir.join(pitch_name(&pg)), b"existing").unwrap();

        dir.write_with_analysis(&fs, &files(), &[], &[], &[pf.clone(), pg.clone()])
            .unwrap();

        let written_tmp: Vec<String> = fs
            .names("write_file")
            .into_iter()
            .filter(|name| name.len() == 64 + ".bin.tmp".len())
            .collect();
        assert_eq!(
            written_tmp,
            vec![format!("{}.tmp", pitch_name(&pg))],
            "合わない PG だけを書く"
        );
        assert_eq!(
            std::fs::read(analysis_dir.join(pitch_name(&pg))).unwrap(),
            pitch_bytes(G, &PG)
        );
        assert_eq!(
            std::fs::read(analysis_dir.join(pitch_name(&pf))).unwrap(),
            pitch_bytes(F, &PF)
        );
    }

    #[test]
    fn write_with_analysis_leaves_an_unreadable_pitch_marks_file_alone() {
        let tmp = TempDir::new("autosave-pitch-unreadable");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let analysis_dir = dir.folder().unwrap().join("analysis");
        let pf = pitch_marks(F, &PF);
        std::fs::create_dir(&analysis_dir).unwrap();
        std::fs::write(analysis_dir.join(pitch_name(&pf)), b"existing").unwrap();
        fs.fail_read(&pitch_name(&pf));

        let result = dir.write_with_analysis(&fs, &files(), &[], &[], std::slice::from_ref(&pf));

        assert!(result.is_ok(), "読めないファイルは自動保存の失敗にしない");
        assert_eq!(
            std::fs::read(analysis_dir.join(pitch_name(&pf))).unwrap(),
            b"existing"
        );
    }

    #[test]
    fn a_failure_writing_a_pitch_marks_file_writes_none_of_the_three_files() {
        for (op, failing) in [("write_file", true), ("sync_file", true), ("rename", false)] {
            let tmp = TempDir::new("autosave-pitch-fails");
            let fs = ScriptFs::new();
            let mut dir = SessionDir::new();
            dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
                .unwrap();
            let folder = dir.folder().unwrap().to_path_buf();
            let (pf, pg) = (pitch_marks(F, &PF), pitch_marks(G, &PG));
            let name = if failing {
                format!("{}.tmp", pitch_name(&pg))
            } else {
                pitch_name(&pg)
            };
            fs.fail(op, &name);

            let result = dir.write_with_analysis(
                &fs,
                &files(),
                &[analysis_frames(F)],
                &[hash_of(F), hash_of(G)],
                &[pf.clone(), pg.clone()],
            );

            assert!(result.is_err(), "{op}");
            assert_eq!(entries(&folder), vec!["analysis", "session.lock"], "{op}");
            assert_eq!(
                entries(&folder.join("analysis")),
                sorted(vec![name_of(F), pitch_name(&pf)]),
                "{op}: 書けたものは残り、失敗した PG の .tmp は残らない"
            );
        }
    }

    #[test]
    fn the_cleanup_keeps_the_pitch_marks_files_it_was_given_and_removes_the_others_of_the_same_name_form()
     {
        let tmp = TempDir::new("autosave-pitch-cleanup");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let analysis_dir = dir.folder().unwrap().join("analysis");
        let (pf, pg) = (pitch_marks(F, &PF), pitch_marks(G, &PG));
        std::fs::create_dir(&analysis_dir).unwrap();
        // 前の書き込みの残りのピッチマークのファイル (今回は渡さない) と、その `.tmp`
        std::fs::write(analysis_dir.join(pitch_name(&pg)), pitch_bytes(G, &PG)).unwrap();
        std::fs::write(
            analysis_dir.join(format!("{}.tmp", pitch_name(&pg))),
            b"leftover",
        )
        .unwrap();

        dir.write_with_analysis(&fs, &files(), &[], &[], std::slice::from_ref(&pf))
            .unwrap();

        assert_eq!(entries(&analysis_dir), vec![pitch_name(&pf)]);
    }

    #[test]
    fn the_cleanup_runs_after_the_three_files_and_its_failure_does_not_fail_the_write() {
        let tmp = TempDir::new("autosave-analysis-cleanup-order");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let folder = dir.folder().unwrap().to_path_buf();
        std::fs::create_dir(folder.join("analysis")).unwrap();
        std::fs::write(folder.join("analysis").join(name_of(H)), b"x").unwrap();
        fs.fail("remove_file", &name_of(H));

        let result =
            dir.write_with_analysis(&fs, &files(), &[analysis_frames(F)], &[hash_of(F)], &[]);

        assert!(result.is_ok(), "掃除の失敗は書き込みの失敗にしない");
        assert!(folder.join("analysis").join(name_of(H)).exists());
        // 消そうとしたのは、3 つのファイルを置いた後 (最後の操作)
        let last = fs.sequence(&["rename", "remove_file"]).pop();
        assert_eq!(last, Some(("remove_file".to_string(), name_of(H))));
    }

    #[test]
    fn a_failed_analysis_write_does_not_clean_up() {
        let tmp = TempDir::new("autosave-analysis-no-cleanup");
        let fs = ScriptFs::new();
        let mut dir = SessionDir::new();
        dir.prepare(&fs, &tmp.path().join("autosave"), "1000-42")
            .unwrap();
        let folder = dir.folder().unwrap().to_path_buf();
        std::fs::create_dir(folder.join("analysis")).unwrap();
        std::fs::write(folder.join("analysis").join(name_of(H)), b"x").unwrap();
        fs.fail("write_file", &tmp_name_of(F));

        let result =
            dir.write_with_analysis(&fs, &files(), &[analysis_frames(F)], &[hash_of(F)], &[]);

        assert!(result.is_err());
        assert!(folder.join("analysis").join(name_of(H)).exists());
    }

    #[test]
    fn remove_deletes_the_files_in_the_analysis_folder_then_the_folder() {
        let tmp = TempDir::new("autosave-remove-analysis");
        let fs = ScriptFs::new();
        let mut dir = written_with(&tmp, &fs, &[F, G]);
        let folder = dir.folder().unwrap().to_path_buf();
        let before = fs.names("remove_file").len();

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::Removed);
        let mut expected = vec!["project.json".to_string()];
        expected.extend(sorted(vec![name_of(F), name_of(G)]));
        expected.extend(["history.bin", "session.json", "session.lock"].map(String::from));
        assert_eq!(fs.names("remove_file")[before..], expected[..]);
        assert_eq!(fs.names("remove_dir"), vec!["analysis", "1000-42"]);
        assert!(!folder.exists());
    }

    #[test]
    fn remove_keeps_partial_when_a_file_in_the_analysis_folder_cannot_be_removed() {
        let tmp = TempDir::new("autosave-remove-analysis-fails");
        let fs = ScriptFs::new();
        let mut dir = written_with(&tmp, &fs, &[F, G]);
        let folder = dir.folder().unwrap().to_path_buf();
        fs.fail("remove_file", &name_of(F));

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::KeptPartial);
        // 残りは消し (G、history.bin、session.json)、F とフォルダと session.lock が残る
        assert_eq!(entries(&folder), vec!["analysis", "session.lock"]);
        assert_eq!(entries(&folder.join("analysis")), vec![name_of(F)]);
        assert!(can_open_exclusively(&folder.join("session.lock")));
        assert!(!dir.has_lock());
        assert!(fs.names("remove_dir").is_empty());
    }

    #[test]
    fn remove_keeps_partial_when_the_analysis_folder_cannot_be_removed() {
        let tmp = TempDir::new("autosave-remove-analysis-dir-fails");
        let fs = ScriptFs::new();
        let mut dir = written_with(&tmp, &fs, &[F]);
        let folder = dir.folder().unwrap().to_path_buf();
        fs.fail("remove_dir", "analysis");

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::KeptPartial);
        assert_eq!(entries(&folder), vec!["analysis", "session.lock"]);
        assert_eq!(entries(&folder.join("analysis")), Vec::<String>::new());
    }

    #[test]
    fn remove_deletes_an_empty_analysis_folder() {
        let tmp = TempDir::new("autosave-remove-analysis-empty");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        std::fs::create_dir(folder.join("analysis")).unwrap();

        assert_eq!(dir.remove(&fs), RemoveOutcome::Removed);
        assert!(!folder.exists());
    }

    #[test]
    fn remove_treats_a_file_named_analysis_as_an_ordinary_file() {
        let tmp = TempDir::new("autosave-remove-analysis-file");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        std::fs::write(folder.join("analysis"), b"x").unwrap();

        assert_eq!(dir.remove(&fs), RemoveOutcome::Removed);
        assert_eq!(fs.names("remove_dir"), vec!["1000-42"]);
        assert!(!folder.exists());
    }

    /// `sources\` に、音源、分離の一時ファイル、そのほかのファイルを置く。
    fn put_sources(folder: &Path) {
        std::fs::create_dir(folder.join("sources")).unwrap();
        for name in [
            format!("{}.wav", "ab".repeat(32)),
            "separation-1.wav".to_string(),
            "note.txt".to_string(),
        ] {
            std::fs::write(folder.join("sources").join(name), b"x").unwrap();
        }
    }

    #[test]
    fn remove_deletes_the_files_in_the_sources_folder_then_the_folder() {
        let tmp = TempDir::new("autosave-remove-sources");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        put_sources(&folder);

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::Removed);
        assert_eq!(fs.names("remove_dir"), vec!["sources", "1000-42"]);
        assert!(!folder.exists());
    }

    #[test]
    fn remove_keeps_partial_when_a_file_in_the_sources_folder_cannot_be_removed() {
        let tmp = TempDir::new("autosave-remove-sources-fails");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        put_sources(&folder);
        fs.fail("remove_file", "note.txt");

        let outcome = dir.remove(&fs);

        assert_eq!(outcome, RemoveOutcome::KeptPartial);
        assert_eq!(entries(&folder), vec!["session.lock", "sources"]);
        assert_eq!(entries(&folder.join("sources")), vec!["note.txt"]);
    }

    #[test]
    fn remove_keeps_partial_for_an_unknown_subfolder_as_before() {
        let tmp = TempDir::new("autosave-remove-unknown-subfolder");
        let fs = ScriptFs::new();
        let mut dir = written(&tmp, &fs);
        let folder = dir.folder().unwrap().to_path_buf();
        std::fs::create_dir(folder.join("other")).unwrap();

        assert_eq!(dir.remove(&fs), RemoveOutcome::KeptPartial);
        assert!(folder.join("other").is_dir());
    }
}
