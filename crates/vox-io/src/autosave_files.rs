//! 自動保存のセッションのフォルダのファイル操作 (f007)。 排他の `session.lock`、3 つのファイルの書き込み
//! (一時ファイルに書いてからリネーム)、決めた順序での削除を持つ。 `project.json` と `history.bin` の中身は
//! f006 の保存と共用の関数 (`project::serialize_project`・`serialize_history`) で作る。 ユーザー向けの文は持たない。

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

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
    pub fn write(&self, fs: &dyn AutosaveFs, files: &AutosaveFiles) -> io::Result<()> {
        let folder = self
            .folder
            .as_deref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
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
            all_removed &= removed(fs.remove_file(&path));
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
        failing: Mutex<Vec<(&'static str, &'static str)>>,
    }

    impl ScriptFs {
        fn new() -> ScriptFs {
            ScriptFs {
                calls: Mutex::new(Vec::new()),
                failing: Mutex::new(Vec::new()),
            }
        }

        fn fail(&self, op: &'static str, name: &'static str) {
            self.failing.lock().unwrap().push((op, name));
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
}
