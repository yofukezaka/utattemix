//! 自動保存のファイル操作の偽物。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vox_io::autosave_files::{AutosaveFs, LockHandle, RealAutosaveFs};

use crate::test_doubles::stop::{StopHandle, StopSignal};

/// 差し替えられる自動保存のファイル操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    CreateDirAll,
    CreateDir,
    CreateLock,
    WriteFile,
    /// 書き込んだ一時ファイルをディスクに書き出す。
    SyncFile,
    /// 名前は移動先で照合する。
    Rename,
    RemoveFile,
    RemoveDir,
}

/// 操作を記録し、指定した操作を失敗させる・止める偽のファイル操作。 規則のない操作は実ファイルに委ねる。
/// 規則のファイル名 `pattern` は、空なら任意のパスに合う。
pub struct ScriptAutosaveFs {
    calls: Mutex<Vec<(Op, PathBuf)>>,
    failing: Mutex<Vec<(Op, String)>>,
    stops: Mutex<Vec<(Op, &'static str, Arc<StopSignal>)>>,
    /// 読み取り (`read_file`) に失敗させるファイル名。 操作の記録 (`calls`) には載せない。
    unreadable: Mutex<Vec<String>>,
}

impl ScriptAutosaveFs {
    pub fn new() -> Arc<ScriptAutosaveFs> {
        Arc::new(ScriptAutosaveFs {
            calls: Mutex::new(Vec::new()),
            failing: Mutex::new(Vec::new()),
            stops: Mutex::new(Vec::new()),
            unreadable: Mutex::new(Vec::new()),
        })
    }

    /// ファイル名が `name` のファイルの `read_file` を、`allow` を呼ぶまで失敗させる (操作の記録には載せない)。
    pub fn make_unreadable(&self, name: &str) {
        self.unreadable.lock().unwrap().push(name.to_string());
    }

    /// `op` で `pattern` に合うパスの操作を、`allow` を呼ぶまで失敗させる。
    pub fn fail(&self, op: Op, pattern: &str) {
        self.failing.lock().unwrap().push((op, pattern.to_string()));
    }

    /// 失敗させる規則 (`fail` と `make_unreadable`) をすべて外す。
    pub fn allow(&self) {
        self.failing.lock().unwrap().clear();
        self.unreadable.lock().unwrap().clear();
    }

    /// `op` で `pattern` に合うパスの最初の操作を、テストが再開させるまで止める。
    pub fn stop(&self, op: Op, pattern: &'static str) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.stops.lock().unwrap().push((op, pattern, signal));
        handle
    }

    /// `op` を呼んだ順に、パスのファイル名 (フォルダ名)。
    pub fn names(&self, op: Op) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(called, _)| *called == op)
            .map(|(_, path)| file_name(path))
            .collect()
    }

    #[track_caller]
    fn apply(&self, op: Op, path: &Path) -> io::Result<()> {
        self.calls.lock().unwrap().push((op, path.to_path_buf()));
        let name = file_name(path);
        let matches =
            |rule_op: Op, pattern: &str| rule_op == op && (pattern.is_empty() || pattern == name);
        let stop = self
            .stops
            .lock()
            .unwrap()
            .iter()
            .find(|(rule_op, pattern, _)| matches(*rule_op, pattern))
            .map(|(_, _, signal)| Arc::clone(signal));
        // 止まる間は、規則の表のロックを持たない
        if let Some(signal) = stop {
            signal.fire();
        }
        let failing = self
            .failing
            .lock()
            .unwrap()
            .iter()
            .any(|(rule_op, pattern)| matches(*rule_op, pattern));
        if failing {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "偽のファイル操作の失敗 (テスト)",
            ))
        } else {
            Ok(())
        }
    }
}

/// パスのファイル名 (フォルダ名)。
pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl AutosaveFs for ScriptAutosaveFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::CreateDirAll, path)?;
        RealAutosaveFs.create_dir_all(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::CreateDir, path)?;
        RealAutosaveFs.create_dir(path)
    }

    fn create_lock(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
        self.apply(Op::CreateLock, path)?;
        RealAutosaveFs.create_lock(path)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.apply(Op::WriteFile, path)?;
        RealAutosaveFs.write_file(path, bytes)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::SyncFile, path)?;
        RealAutosaveFs.sync_file(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.apply(Op::Rename, to)?;
        RealAutosaveFs.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::RemoveFile, path)?;
        RealAutosaveFs.remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::RemoveDir, path)?;
        RealAutosaveFs.remove_dir(path)
    }

    /// 操作の記録には載せない (既存の操作の記録の期待値を変えない)。
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        if self.unreadable.lock().unwrap().contains(&file_name(path)) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "偽の読み取りの失敗 (テスト)",
            ));
        }
        RealAutosaveFs.read_file(path)
    }
}

#[cfg(test)]
mod tests {
    use vox_testkit::TempDir;

    use super::*;

    #[test]
    fn rules_apply_until_allowed_and_calls_are_recorded() {
        let tmp = TempDir::new("autosave-fs-rules");
        let first = tmp.path().join("a.json");
        let second = tmp.path().join("b.json");
        let fs = ScriptAutosaveFs::new();

        fs.fail(Op::WriteFile, "");
        let failed = fs.write_file(&first, b"a");
        assert_eq!(
            failed.map_err(|error| error.kind()),
            Err(io::ErrorKind::PermissionDenied)
        );
        fs.allow();
        assert!(fs.write_file(&second, b"b").is_ok(), "外した後は書ける");
        assert_eq!(fs.names(Op::WriteFile), ["a.json", "b.json"]);

        fs.make_unreadable("b.json");
        assert_eq!(
            fs.read_file(&second).map_err(|error| error.kind()),
            Err(io::ErrorKind::PermissionDenied)
        );
        assert_eq!(fs.calls.lock().unwrap().len(), 2, "読み取りは記録しない");
        fs.allow();
        assert_eq!(fs.read_file(&second).ok(), Some(b"b".to_vec()));
    }

    #[test]
    fn a_rename_is_matched_by_the_destination() {
        let tmp = TempDir::new("autosave-fs-rename");
        let from = tmp.path().join("from.json");
        let to = tmp.path().join("to.json");
        std::fs::write(&from, b"a").unwrap();

        let fs = ScriptAutosaveFs::new();
        fs.fail(Op::Rename, "to.json");
        assert!(fs.rename(&from, &to).is_err(), "移動先の名前に合う");
        assert_eq!(fs.names(Op::Rename), ["to.json"]);

        let fs = ScriptAutosaveFs::new();
        fs.fail(Op::Rename, "from.json");
        assert!(fs.rename(&from, &to).is_ok(), "元の名前には合わない");
    }
}
