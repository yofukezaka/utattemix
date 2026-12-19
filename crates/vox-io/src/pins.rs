//! `.pcm` の保護。 読み込み中・使用中の `.pcm` を、キャッシュの掃除が消さないようにする。

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use vox_model::SourceHash;

use crate::cache::pcm_path;
use crate::fs_ops::FileOps;

/// `remove_unless_pinned` の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    Pinned,
    /// 消そうとしたとき、すでにファイルがなかった (別のプロセスが先に消した)。
    Gone,
    Failed,
}

/// 保護の表。 `PcmPins` の 1 つの `Mutex` の中に持つ。
#[derive(Debug, Default)]
struct PinTable {
    /// `.pcm` のパスごとの保護の数。
    counts: HashMap<PathBuf, usize>,
    /// 消している最中のパス。 保護の数とは別に持ち、`is_pinned` の意味 (保護の数) に混ぜない。
    removing: HashSet<PathBuf>,
    /// `Condvar` で待っているスレッドの数。 テストが「待っている」ことを観測するために使う。
    waiting: usize,
}

/// `.pcm` のパスごとの保護の数と、削除中のパスの印。
#[derive(Debug, Default)]
pub struct PcmPins {
    table: Mutex<PinTable>,
    /// 削除中の印が外れたときに、待っているスレッドを起こす。
    removal_done: Condvar,
}

/// 1 つの保護。 `Drop` で参照の数を減らす。
#[derive(Debug)]
pub struct PcmPin {
    pins: Arc<PcmPins>,
    path: PathBuf,
}

/// 削除中の印を持つ間だけ存在する。 `Drop` (panic の巻き戻しを含む) で印を外して待っているスレッドを起こす。
struct RemovingGuard<'a> {
    pins: &'a PcmPins,
    path: &'a Path,
}

impl Drop for RemovingGuard<'_> {
    fn drop(&mut self) {
        let mut table = self.pins.lock();
        table.removing.remove(self.path);
        // ロックを持ったまま起こす。 待つ側は起きたあとロックを取り直して条件を確かめ直す
        self.pins.removal_done.notify_all();
    }
}

impl PcmPins {
    pub fn new() -> PcmPins {
        PcmPins::default()
    }

    /// `cache_dir` の `pcm` フォルダの `<hash>.pcm` を保護する。 返した `PcmPin` を drop すると外れる。
    /// そのパスを消している最中なら、消し終わるまで待つ。 返ったあとは、drop されるまでそのファイルを消されない。
    pub fn pin(self: &Arc<Self>, cache_dir: &Path, hash: SourceHash) -> PcmPin {
        let path = pcm_path(&cache_dir.join("pcm"), &hash.to_string());
        let mut table = self.lock();
        while table.removing.contains(&path) {
            table = self.wait(table);
        }
        *table.counts.entry(path.clone()).or_insert(0) += 1;
        drop(table);
        PcmPin {
            pins: Arc::clone(self),
            path,
        }
    }

    /// 保護されていなければ `fs` で消す。 すでにファイルがなければ `Gone`。 判定と削除中の印はロックの中で行い、
    /// 削除の I/O はロックの外で行う。 印がある間、同じパスの `pin` と `remove_unless_pinned` は削除の終わりを待つため、
    /// 判定の後に保護が取られることも、消している最中に保護が取られることもない。 別のパスの `pin` と `PcmPin` の
    /// `drop` は待たない。 前の削除が失敗していたときは、待っていた `remove_unless_pinned` が判定をやり直して消そうとする。
    pub fn remove_unless_pinned(&self, path: &Path, fs: &dyn FileOps) -> Removal {
        {
            let mut table = self.lock();
            loop {
                if table.counts.contains_key(path) {
                    return Removal::Pinned;
                }
                if !table.removing.contains(path) {
                    break;
                }
                table = self.wait(table);
            }
            table.removing.insert(path.to_path_buf());
        }
        let _removing = RemovingGuard { pins: self, path };
        match fs.remove_file(path) {
            Ok(()) => Removal::Removed,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Removal::Gone,
            Err(_) => Removal::Failed,
        }
    }

    /// テスト用。 `path` が保護されているか。
    pub fn is_pinned(&self, path: &Path) -> bool {
        self.lock().counts.contains_key(path)
    }

    /// テスト用。 `Condvar` で待っているスレッドの数。
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.lock().waiting
    }

    /// 削除中の印が外れるまで待つ。 待つ間は `waiting` を 1 つ増やす。
    fn wait<'a>(&'a self, mut table: MutexGuard<'a, PinTable>) -> MutexGuard<'a, PinTable> {
        table.waiting += 1;
        let mut table = self
            .removal_done
            .wait(table)
            .unwrap_or_else(PoisonError::into_inner);
        table.waiting -= 1;
        table
    }

    fn lock(&self) -> MutexGuard<'_, PinTable> {
        // ロックの中では数の足し引き、削除中の印の付け外し、待っている数の増減だけを行う (I/O や panic しうる
        // 処理はしない) ので、ほかのスレッドの panic で毒になっても中身は壊れていない
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for PcmPin {
    fn drop(&mut self) {
        let mut table = self.pins.lock();
        if let Some(count) = table.counts.get_mut(&self.path) {
            *count -= 1;
            if *count == 0 {
                table.counts.remove(&self.path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_ops::RealFileOps;
    use crate::test_support::TempDir;
    use std::io;
    use std::panic::AssertUnwindSafe;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    /// `pin` が使うキーと同じ形の、キャッシュのフォルダの `.pcm` のパス。
    fn pcm_file(cache_dir: &Path, hash: SourceHash) -> PathBuf {
        cache_dir.join("pcm").join(format!("{hash}.pcm"))
    }

    fn cache_with_file(tmp: &TempDir, hash: SourceHash) -> PathBuf {
        let path = pcm_file(tmp.path(), hash);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [1u8, 2, 3]).unwrap();
        path
    }

    #[test]
    fn a_pinned_path_is_not_removed_and_an_unpinned_one_is() {
        let tmp = TempDir::new("pins-basic");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));

        let first = pins.pin(tmp.path(), hash(1));
        let second = pins.pin(tmp.path(), hash(1));
        assert!(pins.is_pinned(&path));
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Pinned
        );
        assert!(path.exists());

        drop(first);
        assert!(
            pins.is_pinned(&path),
            "2 つのうち 1 つを drop しても保護は残る"
        );
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Pinned
        );
        assert!(path.exists());

        drop(second);
        assert!(!pins.is_pinned(&path));
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Removed
        );
        assert!(!path.exists());
    }

    #[test]
    fn a_failing_remove_is_reported_as_failed() {
        struct FailingRemove;
        impl FileOps for FailingRemove {
            fn remove_file(&self, _path: &Path) -> io::Result<()> {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
            }
        }
        let tmp = TempDir::new("pins-failed");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(2));

        assert_eq!(
            pins.remove_unless_pinned(&path, &FailingRemove),
            Removal::Failed
        );
        assert!(path.exists());
    }

    #[test]
    fn a_file_that_is_already_gone_is_reported_as_gone() {
        let tmp = TempDir::new("pins-gone");
        let pins = Arc::new(PcmPins::new());
        let path = pcm_file(tmp.path(), hash(4));

        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Gone
        );
    }

    #[test]
    fn pins_are_per_cache_folder() {
        let tmp_a = TempDir::new("pins-folder-a");
        let tmp_b = TempDir::new("pins-folder-b");
        let pins = Arc::new(PcmPins::new());
        let path_a = cache_with_file(&tmp_a, hash(3));
        let path_b = cache_with_file(&tmp_b, hash(3));

        let _pin = pins.pin(tmp_a.path(), hash(3));
        assert_eq!(
            pins.remove_unless_pinned(&path_b, &RealFileOps),
            Removal::Removed
        );
        assert!(!path_b.exists());
        assert_eq!(
            pins.remove_unless_pinned(&path_a, &RealFileOps),
            Removal::Pinned
        );
        assert!(path_a.exists());
    }

    /// `remove_file` に入ったら `entered` で知らせ、`release` で放されるまで止まってから実際に消す。
    /// `fails` なら、放された後にファイルを消さず `PermissionDenied` を返す。
    struct BlockingRemove {
        entered: Mutex<mpsc::Sender<()>>,
        release: Mutex<mpsc::Receiver<()>>,
        fails: bool,
    }

    impl FileOps for BlockingRemove {
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            self.entered.lock().unwrap().send(()).unwrap();
            self.release.lock().unwrap().recv().unwrap();
            if self.fails {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
            }
            std::fs::remove_file(path)
        }
    }

    /// `(止める FileOps, 削除が I/O に入ったことを知る受け手, 削除を放す送り手)`。
    fn blocking_remove() -> (Arc<BlockingRemove>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        blocking_remove_with(false)
    }

    /// `blocking_remove` の、放された後に失敗する版。
    fn blocking_failing_remove() -> (Arc<BlockingRemove>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        blocking_remove_with(true)
    }

    fn blocking_remove_with(
        fails: bool,
    ) -> (Arc<BlockingRemove>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let blocking = Arc::new(BlockingRemove {
            entered: Mutex::new(entered_tx),
            release: Mutex::new(release_rx),
            fails,
        });
        (blocking, entered_rx, release_tx)
    }

    /// 退行したときにテストが永久に止まらないための番犬。 10 秒後に削除を放して印を立てる。
    /// 時間は失敗の検出にだけ使い、成功の判定には使わない (成功のテストは印が立っていないことを assert する)。
    fn spawn_watchdog(release: mpsc::Sender<()>) -> Arc<AtomicBool> {
        let fired = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&fired);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(10));
            flag.store(true, Ordering::SeqCst);
            let _ = release.send(());
        });
        fired
    }

    /// `pins.waiting() == 1` になる (ちょうど 1 つのスレッドが待ちに入る) か、番犬が放すまで回す。
    fn spin_until_one_waiting(pins: &PcmPins, fired: &AtomicBool) {
        while pins.waiting() != 1 && !fired.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
    }

    #[test]
    fn pins_and_drops_of_other_paths_do_not_wait_for_a_removal() {
        let tmp = TempDir::new("pins-other-paths");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));
        let other = pcm_file(tmp.path(), hash(2));
        let other2 = pcm_file(tmp.path(), hash(3));
        let pre_pin = pins.pin(tmp.path(), hash(3));
        let (blocking, entered, release) = blocking_remove();
        let fired = spawn_watchdog(release.clone());

        let removal = std::thread::scope(|scope| {
            let remover = scope.spawn(|| pins.remove_unless_pinned(&path, &*blocking));
            entered.recv().unwrap();
            // 削除が I/O で止まっている間、別のパスの pin と drop は待たずに戻る
            let other_pin = pins.pin(tmp.path(), hash(2));
            assert!(pins.is_pinned(&other));
            drop(pre_pin);
            assert!(!pins.is_pinned(&other2));
            drop(other_pin);
            release.send(()).unwrap();
            remover.join().unwrap()
        });

        assert_eq!(removal, Removal::Removed);
        assert!(!path.exists());
        assert!(
            !fired.load(Ordering::SeqCst),
            "別のパスの pin または drop が、削除の終わりを待った"
        );
    }

    #[test]
    fn a_pin_of_the_path_being_removed_waits_and_then_protects_it() {
        let tmp = TempDir::new("pins-wait-then-protect");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));
        let (blocking, entered, release) = blocking_remove();
        let fired = spawn_watchdog(release.clone());
        let (pin_tx, pin_rx) = mpsc::channel();

        let removal = std::thread::scope(|scope| {
            let remover = scope.spawn(|| pins.remove_unless_pinned(&path, &*blocking));
            entered.recv().unwrap();
            scope.spawn(|| {
                let pin = pins.pin(tmp.path(), hash(1));
                pin_tx.send(pin).unwrap();
            });
            spin_until_one_waiting(&pins, &fired);
            assert_eq!(pins.waiting(), 1, "同じパスの pin が待ちに入っていない");
            assert!(
                matches!(pin_rx.try_recv(), Err(mpsc::TryRecvError::Empty)),
                "削除の途中なのに pin が戻った"
            );
            release.send(()).unwrap();
            remover.join().unwrap()
        });

        assert_eq!(removal, Removal::Removed);
        let pin = pin_rx.recv().unwrap();
        assert!(pins.is_pinned(&path));
        assert!(!path.exists());
        std::fs::write(&path, [1u8, 2, 3]).unwrap();
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Pinned
        );
        assert!(path.exists());
        drop(pin);
    }

    #[test]
    fn a_second_removal_of_the_same_path_waits_and_then_reports_gone() {
        let tmp = TempDir::new("pins-overlapping-removal");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));
        let (blocking, entered, release) = blocking_remove();
        let fired = spawn_watchdog(release.clone());

        let (first, second) = std::thread::scope(|scope| {
            let first = scope.spawn(|| pins.remove_unless_pinned(&path, &*blocking));
            entered.recv().unwrap();
            let second = scope.spawn(|| pins.remove_unless_pinned(&path, &RealFileOps));
            spin_until_one_waiting(&pins, &fired);
            assert_eq!(
                pins.waiting(),
                1,
                "重なった 2 つ目の削除が待ちに入っていない"
            );
            release.send(()).unwrap();
            (first.join().unwrap(), second.join().unwrap())
        });

        assert_eq!(first, Removal::Removed);
        assert_eq!(second, Removal::Gone);
        assert!(!path.exists());
    }

    #[test]
    fn a_second_removal_after_a_failed_one_tries_to_remove_again() {
        let tmp = TempDir::new("pins-failed-then-removal");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));
        let (blocking, entered, release) = blocking_failing_remove();
        let fired = spawn_watchdog(release.clone());

        let (first, second) = std::thread::scope(|scope| {
            let first = scope.spawn(|| pins.remove_unless_pinned(&path, &*blocking));
            entered.recv().unwrap();
            let second = scope.spawn(|| pins.remove_unless_pinned(&path, &RealFileOps));
            spin_until_one_waiting(&pins, &fired);
            assert_eq!(
                pins.waiting(),
                1,
                "重なった 2 つ目の削除が待ちに入っていない"
            );
            release.send(()).unwrap();
            (first.join().unwrap(), second.join().unwrap())
        });

        assert_eq!(first, Removal::Failed);
        assert_eq!(second, Removal::Removed);
        assert!(!path.exists());
    }

    #[test]
    fn a_pin_waiting_for_a_failed_removal_wakes_and_protects_the_remaining_file() {
        let tmp = TempDir::new("pins-failed-then-pin");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));
        let (blocking, entered, release) = blocking_failing_remove();
        let fired = spawn_watchdog(release.clone());
        let (pin_tx, pin_rx) = mpsc::channel();

        let removal = std::thread::scope(|scope| {
            let remover = scope.spawn(|| pins.remove_unless_pinned(&path, &*blocking));
            entered.recv().unwrap();
            scope.spawn(|| {
                let pin = pins.pin(tmp.path(), hash(1));
                pin_tx.send(pin).unwrap();
            });
            spin_until_one_waiting(&pins, &fired);
            assert_eq!(pins.waiting(), 1, "同じパスの pin が待ちに入っていない");
            release.send(()).unwrap();
            remover.join().unwrap()
        });

        assert_eq!(removal, Removal::Failed);
        let pin = pin_rx.recv().unwrap();
        assert!(pins.is_pinned(&path));
        assert!(path.exists());
        drop(pin);
    }

    #[test]
    fn a_panicking_remove_leaves_no_removing_mark() {
        struct PanickingRemove;
        impl FileOps for PanickingRemove {
            fn remove_file(&self, _path: &Path) -> io::Result<()> {
                panic!("remove panicked");
            }
        }
        let tmp = TempDir::new("pins-panicking-remove");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));

        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
            pins.remove_unless_pinned(&path, &PanickingRemove)
        }));
        assert!(outcome.is_err());

        // 印が残っていれば pin は永久に待つので、別のスレッドで呼び、戻りは 10 秒で諦める (失敗の検出だけに使う)
        let (pin_tx, pin_rx) = mpsc::channel();
        let pins_for_pin = Arc::clone(&pins);
        let cache_dir = tmp.path().to_path_buf();
        std::thread::spawn(move || {
            let pin = pins_for_pin.pin(&cache_dir, hash(1));
            let _ = pin_tx.send(pin);
        });
        let received = pin_rx.recv_timeout(Duration::from_secs(10));
        assert!(
            received.is_ok(),
            "panic の後も削除中の印が残っていて、pin が戻らない"
        );
        let pin = received.unwrap();
        assert_eq!(pins.waiting(), 0);
        assert!(pins.is_pinned(&path));
        drop(pin);
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Removed
        );
        assert!(!path.exists());
    }
}
