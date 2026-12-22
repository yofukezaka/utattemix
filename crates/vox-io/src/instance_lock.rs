//! アプリごとのロックのファイル。 起動したアプリは、キャッシュのフォルダの下の `instances\` に自分だけの
//! ロックのファイルを作り、OS のファイルロックを終了まで持つ。 掃除は自分以外のロックのファイルにロックを試し、
//! 取れないものがあれば、ほかのアプリが動いているとして `.pcm` を消さない。
//!
//! ロックのファイルは、Rust の既定の共有モード (Windows では読み・書き・削除を共有) で開く。
//! 共有を許さずに開くと、ほかのアプリの試しのロックが開けず、常に「動いている」側になってしまう。

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::fs_ops::{EntryKind, FileOps, LockProbe, RealFileOps};

/// キャッシュのフォルダの下の、ロックのファイルを置くフォルダの名前。
pub const INSTANCES_DIR: &str = "instances";

/// ロックのファイルの拡張子。
const LOCK_EXTENSION: &str = "lock";

/// 異常終了で残ったロックのファイルを消す年齢の境。 これより大きく古いものだけ消す。
const STALE_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// 名前が重なったときに、末尾の `-<n>` を付けて作り直す最大の回数。
const MAX_NAME_RETRIES: u32 = 100;

/// 自分のロック。 ロックのファイルを作って排他のロックを持ち、`Drop` でロックを外してファイルを消す。
pub struct InstanceLock {
    /// ロックを持つハンドル。 `Drop` で閉じてからファイルを消す。
    file: Option<File>,
    path: PathBuf,
}

impl InstanceLock {
    /// `cache_dir\instances\<プロセス ID>-<now の UNIX 時刻のナノ秒>.lock` を作り、排他のロックを取る。
    /// 同じ名前があれば、末尾に `-<n>` (n = 1, 2, …、最大 100) を付けて作り直す。
    /// すでにあるファイルは開かない。 ロックがほかのハンドルに握られている間は、外れるまで待つ。
    pub fn acquire(cache_dir: &Path, now: SystemTime) -> io::Result<InstanceLock> {
        let dir = cache_dir.join(INSTANCES_DIR);
        std::fs::create_dir_all(&dir)?;
        // 再解析ポイント (ジャンクションなど) やフォルダでないものはたどらない。 キャッシュの外にロックのファイルを作らない
        if RealFileOps.inspect(&dir)?.kind != EntryKind::Dir {
            return Err(io::Error::other(
                "instances is not a plain folder (reparse point or file)",
            ));
        }
        let nanos = now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let base = format!("{}-{nanos}", std::process::id());
        for retry in 0..=MAX_NAME_RETRIES {
            let name = if retry == 0 {
                format!("{base}.{LOCK_EXTENSION}")
            } else {
                format!("{base}-{retry}.{LOCK_EXTENSION}")
            };
            let path = dir.join(name);
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => {
                    if let Err(error) = lock_waiting(&file) {
                        drop(file);
                        let _ = std::fs::remove_file(&path);
                        return Err(error);
                    }
                    return Ok(InstanceLock {
                        file: Some(file),
                        path,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// ロックのファイルのパス。
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for InstanceLock {
    /// ロックを外し、ハンドルを閉じて、ファイルを消す。 失敗しても無視する (残っても、次の掃除が消す)。
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
            drop(file);
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// 排他のロックを、取れるまで待って取る。 判定の試しのロックはすぐ外れるので、待つ時間は短い。
fn lock_waiting(file: &File) -> io::Result<()> {
    file.lock()
}

/// `check_other_instances` の結果。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OtherInstances {
    /// ほかのアプリが動いている (ロックが取れない、または調べられないロックのファイルがある)。
    pub running: bool,
    /// 異常終了で残ったロックのファイルのうち、消したもの。
    pub removed: Vec<PathBuf>,
    /// 異常終了で残ったロックのファイルのうち、消そうとして失敗したもの。
    pub failed: Vec<PathBuf>,
}

/// ほかのアプリが動いているかを調べる。 `cache_dir\instances\` の直下の `.lock` のファイルのうち、
/// `own` (自分のロックのファイル。 ファイル名で比べる) 以外にロックを試す。
///
/// - `instances\` がない・ロックのファイルがない: 動いていない
/// - `instances\` が再解析ポイント (ジャンクションなど) やフォルダでない、または調べられない: 動いている
///   (たどらず、何も消さない)
/// - ロックを取れない (`Held`)、ロックのファイルやフォルダを調べられない: 動いている (`.pcm` を消さない側に倒す)
/// - ロックを取れた (`Free`): 動いていない。 更新から 24 時間より長く経っていれば、異常終了の跡として消す
/// - 列挙の後に消えた (`Gone`): 無視する
///
/// 試しのロックは、返す前に必ず外す。
pub fn check_other_instances(
    cache_dir: &Path,
    own: Option<&Path>,
    now: SystemTime,
    fs: &dyn FileOps,
) -> OtherInstances {
    let mut found = OtherInstances::default();
    let instances = cache_dir.join(INSTANCES_DIR);
    match fs.inspect(&instances) {
        Ok(info) if info.kind == EntryKind::Dir => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return found,
        // 再解析ポイント、フォルダでないもの、調べられないもの: たどらず、何も消さず、動いているとする
        _ => {
            found.running = true;
            return found;
        }
    }
    let entries = match fs.list_dir(&instances) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return found,
        Err(_) => {
            found.running = true;
            return found;
        }
    };
    let own_name = own.and_then(Path::file_name);
    for path in entries {
        if path
            .extension()
            .is_none_or(|extension| extension != LOCK_EXTENSION)
        {
            continue;
        }
        if own_name.is_some() && path.file_name() == own_name {
            continue;
        }
        let info = match fs.inspect(&path) {
            Ok(info) => info,
            // 列挙の後に消えた
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                found.running = true;
                continue;
            }
        };
        if info.kind != EntryKind::File {
            continue;
        }
        match fs.probe_lock(&path) {
            Ok(LockProbe::Held) | Err(_) => found.running = true,
            Ok(LockProbe::Gone) => {}
            Ok(LockProbe::Free) => {
                // 更新時刻が `now` より後のもの (`duration_since` が失敗するもの) は消さない
                let is_stale = now
                    .duration_since(info.modified)
                    .is_ok_and(|age| age > STALE_AGE);
                if !is_stale {
                    continue;
                }
                match fs.remove_file(&path) {
                    Ok(()) => found.removed.push(path),
                    // 別のアプリが先に消した
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => found.failed.push(path),
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_ops::{EntryInfo, EntryKind, LockProbe, RealFileOps};
    use crate::test_support::TempDir;
    use std::fs::{File, OpenOptions, TryLockError};
    use std::sync::Mutex;
    use std::time::{Duration, Instant, UNIX_EPOCH};

    /// 判定の時刻 (固定)。
    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(2_000_000_000)
    }

    fn ago(secs: u64) -> SystemTime {
        now() - Duration::from_secs(secs)
    }

    fn instances_dir(cache: &Path) -> PathBuf {
        cache.join("instances")
    }

    /// `instances\<name>` を作って閉じる (異常終了の跡と同じ、ロックされていないファイル)。 更新時刻は `modified`。
    fn free_lock_file(cache: &Path, name: &str, modified: SystemTime) -> PathBuf {
        let path = instances_dir(cache).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
        RealFileOps.set_modified(&path, modified).unwrap();
        path
    }

    /// `free_lock_file` のあと、別のハンドルで排他のロックを取って返す (ほかのプロセスのロックの代わり)。
    fn held_lock_file(cache: &Path, name: &str, modified: SystemTime) -> (PathBuf, File) {
        let path = free_lock_file(cache, name, modified);
        let handle = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        handle.lock().unwrap();
        (path, handle)
    }

    fn acquire_ok(cache: &Path) -> InstanceLock {
        let result = InstanceLock::acquire(cache, now());
        assert!(
            result.is_ok(),
            "ロックを取れる: {:?}",
            result.as_ref().err()
        );
        result.unwrap()
    }

    fn check(cache: &Path, own: Option<&Path>) -> OtherInstances {
        check_other_instances(cache, own, now(), &RealFileOps)
    }

    fn can_lock_with_another_handle(path: &Path) -> bool {
        let handle = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        match handle.try_lock() {
            Ok(()) => {
                let _ = handle.unlock();
                true
            }
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(error)) => panic!("予期しない失敗: {error}"),
        }
    }

    #[test]
    fn l1_a_missing_or_empty_instances_folder_means_no_other_app() {
        let tmp = TempDir::new("lock-l1-none");
        assert_eq!(check(tmp.path(), None), OtherInstances::default());
        assert!(!instances_dir(tmp.path()).exists(), "フォルダを作らない");

        std::fs::create_dir_all(instances_dir(tmp.path())).unwrap();
        assert_eq!(check(tmp.path(), None), OtherInstances::default());
    }

    #[test]
    fn l1_a_locked_file_means_another_app_is_running() {
        let tmp = TempDir::new("lock-l1-held");
        let (path, _handle) = held_lock_file(tmp.path(), "100-1.lock", ago(0));
        let found = check(tmp.path(), None);
        assert!(found.running);
        assert_eq!(found.removed, Vec::<PathBuf>::new());
        assert_eq!(found.failed, Vec::<PathBuf>::new());
        assert!(path.exists());
    }

    #[test]
    fn l1_one_locked_file_among_unlocked_ones_is_enough() {
        let tmp = TempDir::new("lock-l1-mixed");
        free_lock_file(tmp.path(), "100-1.lock", ago(0));
        let (_path, _handle) = held_lock_file(tmp.path(), "200-2.lock", ago(0));
        assert!(check(tmp.path(), None).running);
    }

    #[test]
    fn l1_files_without_the_lock_extension_and_folders_are_ignored() {
        let tmp = TempDir::new("lock-l1-ignored");
        // ロックされていても、拡張子が .lock でないものは数えない
        let (other, _handle) = held_lock_file(tmp.path(), "100-1.txt", ago(86_401));
        // 名前が .lock のフォルダは数えず、消さない
        let folder = instances_dir(tmp.path()).join("300-3.lock");
        std::fs::create_dir_all(&folder).unwrap();

        assert_eq!(check(tmp.path(), None), OtherInstances::default());
        assert!(other.exists() && folder.is_dir());
    }

    #[test]
    fn l2_the_own_lock_file_is_not_probed() {
        let tmp = TempDir::new("lock-l2");
        let own = acquire_ok(tmp.path());

        assert_eq!(
            check(tmp.path(), Some(own.path())),
            OtherInstances::default()
        );
        // 自分のロックを取れなかったとき (own が None) は、全部を試す
        assert!(check(tmp.path(), None).running);
    }

    #[test]
    fn l2_the_own_lock_file_is_recognized_by_its_file_name() {
        let tmp = TempDir::new("lock-l2-name");
        let own = acquire_ok(tmp.path());
        let same_name_elsewhere = Path::new("somewhere-else").join(own.path().file_name().unwrap());

        assert!(!check(tmp.path(), Some(&same_name_elsewhere)).running);
    }

    #[test]
    fn l2_another_app_next_to_the_own_lock_file_is_found() {
        let tmp = TempDir::new("lock-l2-other");
        let own = acquire_ok(tmp.path());
        let (_path, _handle) = held_lock_file(tmp.path(), "100-1.lock", ago(0));
        assert!(check(tmp.path(), Some(own.path())).running);
    }

    #[test]
    fn l3_unlocked_files_mean_no_other_app_and_the_probe_lock_is_released() {
        let tmp = TempDir::new("lock-l3");
        let path = free_lock_file(tmp.path(), "100-1.lock", ago(0));

        let found = check(tmp.path(), None);
        assert!(!found.running);
        assert!(path.exists(), "新しいファイルは消さない");
        assert!(
            can_lock_with_another_handle(&path),
            "試しのロックが外れている"
        );
    }

    /// 偽の `FileOps`。 `instances\` の中身を 1 つの `.lock` ファイルだけにし、各操作の結果を決める。
    struct StubFs {
        list: Result<Vec<PathBuf>, io::ErrorKind>,
        inspect: Result<EntryKind, io::ErrorKind>,
        /// `instances\` 自体の `inspect` の結果。
        folder: Result<EntryKind, io::ErrorKind>,
        probe: Result<LockProbe, io::ErrorKind>,
        remove: Result<(), io::ErrorKind>,
        modified: SystemTime,
        remove_calls: Mutex<Vec<PathBuf>>,
    }

    fn lock_path() -> PathBuf {
        PathBuf::from("cache").join("instances").join("100-1.lock")
    }

    impl StubFs {
        /// 古い (24 時間より長く経った) ロックされていないファイルが 1 つある状態。
        fn stale() -> StubFs {
            StubFs {
                list: Ok(vec![lock_path()]),
                inspect: Ok(EntryKind::File),
                folder: Ok(EntryKind::Dir),
                probe: Ok(LockProbe::Free),
                remove: Ok(()),
                modified: ago(86_401),
                remove_calls: Mutex::new(Vec::new()),
            }
        }

        fn check(&self) -> OtherInstances {
            check_other_instances(Path::new("cache"), None, now(), self)
        }
    }

    impl FileOps for StubFs {
        fn list_dir(&self, _path: &Path) -> io::Result<Vec<PathBuf>> {
            self.list.clone().map_err(io::Error::from)
        }

        fn inspect(&self, path: &Path) -> io::Result<EntryInfo> {
            let result = if path == Path::new("cache").join("instances") {
                self.folder
            } else {
                self.inspect
            };
            result
                .map(|kind| EntryInfo {
                    kind,
                    len: 0,
                    modified: self.modified,
                })
                .map_err(io::Error::from)
        }

        fn probe_lock(&self, _path: &Path) -> io::Result<LockProbe> {
            self.probe.map_err(io::Error::from)
        }

        fn remove_file(&self, path: &Path) -> io::Result<()> {
            self.remove_calls.lock().unwrap().push(path.to_path_buf());
            self.remove.map_err(io::Error::from)
        }
    }

    #[test]
    fn l3_a_folder_that_cannot_be_listed_counts_as_running_but_a_missing_one_does_not() {
        let mut fs = StubFs::stale();
        fs.list = Err(io::ErrorKind::PermissionDenied);
        assert!(fs.check().running);

        fs.list = Err(io::ErrorKind::NotFound);
        assert_eq!(fs.check(), OtherInstances::default());
    }

    #[test]
    fn l3_an_instances_folder_that_is_a_reparse_point_or_a_file_is_not_followed() {
        for kind in [EntryKind::Reparse, EntryKind::File] {
            let mut fs = StubFs::stale();
            fs.folder = Ok(kind);
            let found = fs.check();
            assert!(found.running, "{kind:?}");
            assert_eq!(found.removed, Vec::<PathBuf>::new(), "{kind:?}");
            assert_eq!(fs.remove_calls.lock().unwrap().len(), 0, "{kind:?}");
        }
        // 調べられないときも、動いているとして何も消さない
        let mut fs = StubFs::stale();
        fs.folder = Err(io::ErrorKind::PermissionDenied);
        assert!(fs.check().running);
        assert_eq!(fs.remove_calls.lock().unwrap().len(), 0);
        // ない (NotFound) ときは動いていない
        fs.folder = Err(io::ErrorKind::NotFound);
        assert_eq!(fs.check(), OtherInstances::default());
    }

    /// `link` を `target` へのジャンクションにする。 作れなければ `false` を返す。
    /// `mklink` が成功しても、`link` からフォルダに届かなければ (指す先がないなど) `false`。
    /// 呼び出し側は、作れないときにテストを失敗させる。
    #[cfg(windows)]
    fn make_junction(link: &Path, target: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|output| output.status.success())
            && link.is_dir()
    }

    #[cfg(windows)]
    #[test]
    fn make_junction_needs_both_the_command_and_a_reachable_folder() {
        let tmp = TempDir::new("lock-make-junction");
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();

        // 指す先のフォルダがある
        let link = tmp.path().join("link");
        assert!(make_junction(&link, &target));
        std::fs::remove_dir(&link).unwrap();

        // `link` の場所にすでにフォルダがある (`mklink` は失敗し、`link.is_dir()` は真)
        let occupied = tmp.path().join("occupied");
        std::fs::create_dir(&occupied).unwrap();
        assert!(!make_junction(&occupied, &target));
        assert!(occupied.is_dir());

        // 指す先がない (`mklink` は成功し、`link.is_dir()` は偽)
        let dangling = tmp.path().join("dangling");
        assert!(!make_junction(&dangling, &tmp.path().join("missing")));
        assert!(
            std::fs::symlink_metadata(&dangling).is_ok(),
            "ジャンクション自体はできている"
        );
        assert!(!dangling.is_dir());
        std::fs::remove_dir(&dangling).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn l3_a_junction_as_the_instances_folder_is_not_followed_and_nothing_outside_is_removed() {
        let tmp = TempDir::new("lock-l3-junction");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let victim = outside.join("100-1.lock");
        std::fs::write(&victim, b"").unwrap();
        RealFileOps.set_modified(&victim, ago(86_401 * 2)).unwrap();
        let cache = tmp.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let link = instances_dir(&cache);
        assert!(
            make_junction(&link, &outside),
            "ジャンクションを作れない: {link:?} -> {outside:?}"
        );

        let found = check(&cache, None);
        assert!(found.running);
        assert_eq!(found.removed, Vec::<PathBuf>::new());
        assert!(victim.exists(), "キャッシュの外のファイルを消さない");
        // 後始末: ジャンクションだけを消す
        std::fs::remove_dir(&link).unwrap();
    }

    #[test]
    fn l4_acquire_fails_when_instances_is_a_junction_or_a_file() {
        let tmp = TempDir::new("lock-l4-not-plain");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let cache = tmp.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        #[cfg(windows)]
        {
            let link = instances_dir(&cache);
            assert!(
                make_junction(&link, &outside),
                "ジャンクションを作れない: {link:?} -> {outside:?}"
            );
            assert!(InstanceLock::acquire(&cache, now()).is_err());
            assert_eq!(
                std::fs::read_dir(&outside).unwrap().count(),
                0,
                "キャッシュの外に作らない"
            );
            std::fs::remove_dir(&link).unwrap();
        }

        // フォルダでなくファイルのとき
        let file_cache = tmp.path().join("file-cache");
        std::fs::create_dir_all(&file_cache).unwrap();
        std::fs::write(instances_dir(&file_cache), b"x").unwrap();
        assert!(InstanceLock::acquire(&file_cache, now()).is_err());
    }

    #[test]
    fn l3_a_lock_file_that_cannot_be_probed_counts_as_running() {
        let mut fs = StubFs::stale();
        fs.probe = Err(io::ErrorKind::PermissionDenied);
        let found = fs.check();
        assert!(found.running);
        assert_eq!(fs.remove_calls.lock().unwrap().len(), 0, "消さない");
    }

    #[test]
    fn l3_a_lock_file_that_cannot_be_inspected_counts_as_running() {
        let mut fs = StubFs::stale();
        fs.inspect = Err(io::ErrorKind::PermissionDenied);
        assert!(fs.check().running);

        // 列挙の後に消えたものは、動いているとしない
        fs.inspect = Err(io::ErrorKind::NotFound);
        assert_eq!(fs.check(), OtherInstances::default());
    }

    #[test]
    fn l3_a_lock_file_gone_after_listing_is_not_running() {
        let mut fs = StubFs::stale();
        fs.probe = Ok(LockProbe::Gone);
        assert_eq!(fs.check(), OtherInstances::default());
        assert_eq!(fs.remove_calls.lock().unwrap().len(), 0);
    }

    #[test]
    fn l5_an_unlocked_file_older_than_24_hours_is_removed() {
        let tmp = TempDir::new("lock-l5-old");
        let path = free_lock_file(tmp.path(), "100-1.lock", ago(86_401));

        let found = check(tmp.path(), None);
        assert!(!found.running);
        assert_eq!(found.removed, vec![path.clone()]);
        assert_eq!(found.failed, Vec::<PathBuf>::new());
        assert!(!path.exists());
    }

    #[test]
    fn l5_exactly_24_hours_and_future_files_are_kept() {
        let tmp = TempDir::new("lock-l5-keep");
        let exact = free_lock_file(tmp.path(), "100-1.lock", ago(86_400));
        let future = free_lock_file(tmp.path(), "200-2.lock", now() + Duration::from_secs(1));

        let found = check(tmp.path(), None);
        assert_eq!(found, OtherInstances::default());
        assert!(exact.exists() && future.exists());
    }

    #[test]
    fn l5_a_locked_file_is_kept_even_if_old() {
        let tmp = TempDir::new("lock-l5-held");
        let (path, _handle) = held_lock_file(tmp.path(), "100-1.lock", ago(86_401));

        let found = check(tmp.path(), None);
        assert!(found.running);
        assert_eq!(found.removed, Vec::<PathBuf>::new());
        assert!(path.exists());
    }

    #[test]
    fn l5_a_file_that_cannot_be_removed_is_reported_and_is_not_running() {
        let mut fs = StubFs::stale();
        fs.remove = Err(io::ErrorKind::PermissionDenied);
        let found = fs.check();
        assert!(!found.running);
        assert_eq!(found.failed, vec![lock_path()]);
        assert_eq!(found.removed, Vec::<PathBuf>::new());

        // すでになかった (別のアプリが先に消した) ものは、どちらにも入れない
        fs.remove = Err(io::ErrorKind::NotFound);
        assert_eq!(fs.check(), OtherInstances::default());

        fs.remove = Ok(());
        let found = fs.check();
        assert_eq!(found.removed, vec![lock_path()]);
    }

    #[test]
    fn acquire_makes_a_lock_file_named_with_the_process_id_and_the_time() {
        let tmp = TempDir::new("lock-acquire");
        let lock = acquire_ok(tmp.path());

        let expected = instances_dir(tmp.path()).join(format!(
            "{}-{}.lock",
            std::process::id(),
            2_000_000_000_000_000_000u64
        ));
        assert_eq!(lock.path(), expected);
        assert!(expected.is_file());
        let modified = std::fs::metadata(&expected).unwrap().modified().unwrap();
        let age = SystemTime::now()
            .duration_since(modified)
            .unwrap_or_default();
        assert!(
            age < Duration::from_secs(60),
            "更新時刻は作った時刻: {age:?}"
        );
    }

    #[test]
    fn acquire_holds_the_lock_and_drop_removes_the_file() {
        let tmp = TempDir::new("lock-acquire-drop");
        let lock = acquire_ok(tmp.path());
        let path = lock.path().to_path_buf();
        assert!(!can_lock_with_another_handle(&path), "ロックを持っている");

        drop(lock);
        assert!(!path.exists());
        assert!(instances_dir(tmp.path()).is_dir(), "フォルダは残す");
    }

    #[test]
    fn acquire_adds_a_numeric_suffix_when_the_name_is_taken() {
        let tmp = TempDir::new("lock-acquire-suffix");
        let base = format!("{}-{}", std::process::id(), 2_000_000_000_000_000_000u64);
        let existing = free_lock_file(tmp.path(), &format!("{base}.lock"), ago(0));

        let first = acquire_ok(tmp.path());
        assert_eq!(
            first.path().file_name().unwrap().to_str().unwrap(),
            format!("{base}-1.lock")
        );
        let second = acquire_ok(tmp.path());
        assert_eq!(
            second.path().file_name().unwrap().to_str().unwrap(),
            format!("{base}-2.lock")
        );
        assert!(existing.exists(), "すでにあるファイルは開かず、消さない");
    }

    #[test]
    fn acquire_gives_up_after_100_suffixes() {
        let tmp = TempDir::new("lock-acquire-exhausted");
        let base = format!("{}-{}", std::process::id(), 2_000_000_000_000_000_000u64);
        free_lock_file(tmp.path(), &format!("{base}.lock"), ago(0));
        for n in 1..=100 {
            free_lock_file(tmp.path(), &format!("{base}-{n}.lock"), ago(0));
        }
        let result = InstanceLock::acquire(tmp.path(), now());
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );

        // 100 番目で空きがあれば取れる
        std::fs::remove_file(instances_dir(tmp.path()).join(format!("{base}-100.lock"))).unwrap();
        let lock = acquire_ok(tmp.path());
        assert_eq!(
            lock.path().file_name().unwrap().to_str().unwrap(),
            format!("{base}-100.lock")
        );
    }

    #[test]
    fn acquire_fails_when_the_cache_folder_cannot_be_made() {
        let tmp = TempDir::new("lock-acquire-fail");
        let blocker = tmp.path().join("not-a-folder");
        std::fs::write(&blocker, b"x").unwrap();

        assert!(InstanceLock::acquire(&blocker.join("cache"), now()).is_err());
    }

    #[test]
    fn lock_waiting_waits_until_the_other_handle_lets_go() {
        let tmp = TempDir::new("lock-waiting");
        let (path, other) = held_lock_file(tmp.path(), "100-1.lock", ago(0));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();

        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(other);
        });
        let started = Instant::now();
        let result = lock_waiting(&file);
        let waited = started.elapsed();
        releaser.join().unwrap();

        assert!(result.is_ok(), "{result:?}");
        assert!(
            waited >= Duration::from_millis(80),
            "待った時間: {waited:?}"
        );
        assert!(
            !can_lock_with_another_handle(&path),
            "取れたロックを持っている"
        );
    }
}
