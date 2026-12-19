//! `CacheCleaner` と `Session` のキャッシュの上限・使用量の API のテスト (f057 の C3・C6・C9・C10・C13)。
//! 期待値は literal で書く。 `cache_cleanup_fs` に偽の `FileOps` を差し込み、読み込みの `fs` には差し込まない。
//! 待ち合わせはゲートと、期限付きの `poll` の繰り返しで行い、`sleep` しない。

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::json;
use vox_io::{EntryInfo, FileOps, RealFileOps};

use crate::cache_cleaner::CacheCleaner;
use crate::test_support::{
    Capture, FakeSettingsFs, Gate, StopHandle, TempDir, WAIT_LIMIT, config, l1_wav, load_and_wait,
    pcm_file, settings_dir_beside,
};
use crate::{CacheUsage, Command, Session, SessionEvent, TrackId, TrackRole};

/// 偽の `FileOps` が記録・止める操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Op {
    ListDir,
    Inspect,
    RemoveFile,
}

/// 操作に入ったことを知らせる送り口と、止める門。
type Block = (Sender<()>, Arc<Gate>);

/// 掃除のスレッドが呼ぶ `list_dir`・`inspect`・`remove_file` を記録し、止め、失敗や panic をさせられる `FileOps`。
/// 差し替えない操作は実ファイルに委ねる。
#[derive(Default)]
struct CleanupFs {
    /// 呼んだスレッドの名前 (呼んだ順)。
    calls: Mutex<Vec<(Op, String)>>,
    /// 0 より大きければ、`inspect` が 1 回につき 1 減らして panic する。
    panics_left: AtomicUsize,
    fail_remove: AtomicBool,
    /// 操作ごとの止める門。 その操作に入った時点で到着を知らせ、門が開くまで止まる。
    blocks: Mutex<HashMap<Op, Block>>,
}

impl CleanupFs {
    fn new() -> Arc<CleanupFs> {
        Arc::new(CleanupFs::default())
    }

    /// 最初の `count` 回の `inspect` を panic させる。
    fn panicking(count: usize) -> Arc<CleanupFs> {
        let fs = CleanupFs::default();
        fs.panics_left.store(count, Ordering::SeqCst);
        Arc::new(fs)
    }

    fn set_panics(&self, count: usize) {
        self.panics_left.store(count, Ordering::SeqCst);
    }

    fn set_fail_remove(&self, value: bool) {
        self.fail_remove.store(value, Ordering::SeqCst);
    }

    /// 以後の `op` を、テストが `release` するまで止める。
    fn block(&self, op: Op) -> StopHandle {
        let (arrived_tx, arrived_rx): (Sender<()>, Receiver<()>) = unbounded();
        let gate = Gate::new();
        self.blocks
            .lock()
            .unwrap()
            .insert(op, (arrived_tx, Arc::clone(&gate)));
        StopHandle::new(arrived_rx, gate)
    }

    /// 止めているすべての門を開ける (テストの後始末)。
    fn release_all(&self) {
        for (_, gate) in self.blocks.lock().unwrap().values() {
            gate.open();
        }
    }

    fn calls(&self) -> Vec<(Op, String)> {
        self.calls.lock().unwrap().clone()
    }

    fn enter(&self, op: Op) {
        let name = std::thread::current().name().unwrap_or("").to_string();
        self.calls.lock().unwrap().push((op, name));
        let block = self.blocks.lock().unwrap().get(&op).cloned();
        if let Some((arrived, gate)) = block {
            let _ = arrived.send(());
            gate.wait_open();
        }
        if op == Op::Inspect {
            let left = self.panics_left.load(Ordering::SeqCst);
            if left > 0 {
                self.panics_left.store(left - 1, Ordering::SeqCst);
                panic!("掃除の panic (テスト)");
            }
        }
    }
}

impl FileOps for CleanupFs {
    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        self.enter(Op::ListDir);
        RealFileOps.list_dir(path)
    }

    fn inspect(&self, path: &Path) -> io::Result<EntryInfo> {
        self.enter(Op::Inspect);
        RealFileOps.inspect(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.enter(Op::RemoveFile);
        if self.fail_remove.load(Ordering::SeqCst) {
            return Err(io::Error::other("削除の失敗 (テスト)"));
        }
        RealFileOps.remove_file(path)
    }
}

/// `.pcm` を `size` バイトで置き、更新時刻を 1970 年から `modified_secs` 秒後にする。 ファイル名は
/// `letter` を 64 回並べた 16 進数。
fn place(tmp: &TempDir, letter: char, size: usize, modified_secs: u64) -> PathBuf {
    let path = pcm_file(tmp, &letter.to_string().repeat(64));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, vec![0u8; size]).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(modified_secs))
        .unwrap();
    path
}

/// 100・200・300 バイトで、更新時刻が古い順の `.pcm` を 3 つ置く (合計 600 バイト)。 名前の 1 文字目は a・b・c。
fn place_three(tmp: &TempDir) {
    place(tmp, 'a', 100, 1000);
    place(tmp, 'b', 200, 2000);
    place(tmp, 'c', 300, 3000);
}

/// フィールドは、セッションが一時フォルダより先に捨てられる順に並べる。
struct Rig {
    session: Session,
    fs: Arc<CleanupFs>,
    settings_fs: Arc<FakeSettingsFs>,
    tmp: TempDir,
}

impl Drop for Rig {
    /// 止めたままの掃除があっても、セッションを捨てるときにスレッドが戻れるようにする。
    fn drop(&mut self) {
        self.fs.release_all();
    }
}

impl Rig {
    fn new(label: &str) -> Rig {
        Rig::with(label, CleanupFs::new(), |_| {})
    }

    /// `setup` でセッションを作る前にキャッシュのフォルダへファイルを置く。
    fn with(label: &str, fs: Arc<CleanupFs>, setup: impl FnOnce(&TempDir)) -> Rig {
        let tmp = TempDir::new(label);
        setup(&tmp);
        let settings_fs = FakeSettingsFs::new();
        let mut session_config = config(tmp.cache_dir());
        session_config.cache_cleanup_fs = fs.clone();
        session_config.settings_fs = settings_fs.clone();
        Rig {
            session: Session::new(session_config),
            fs,
            settings_fs,
            tmp,
        }
    }

    /// 使用量が `Measuring` でなくなるまで `poll` を繰り返し、その間の出来事を集める。
    fn settle(&mut self) -> Vec<SessionEvent> {
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut events = Vec::new();
        while self.session.cache_usage() == CacheUsage::Measuring {
            events.extend(self.session.poll());
            assert!(Instant::now() < deadline, "使用量が確定しない");
            std::thread::yield_now();
        }
        events
    }

    fn read_settings_json(&self) -> serde_json::Value {
        let path = settings_dir_beside(&self.tmp.cache_dir()).join("settings.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    fn settings_writes(&self) -> usize {
        self.settings_fs.renames.load(Ordering::SeqCst)
    }
}

// ---- 上限 (C3) ----

#[test]
fn c3_values_just_outside_the_range_are_clamped() {
    let mut rig = Rig::new("c3-clamp");
    for (given, expected) in [(0, 1), (1000, 1000), (1, 1), (1001, 1000)] {
        rig.session.set_cache_limit_gb(given);
        rig.session.wait_audio_idle();
        assert_eq!(rig.session.cache_limit_gb(), expected, "given {given}");
        assert_eq!(
            rig.read_settings_json()["cache_limit_gb"],
            json!(expected),
            "given {given}"
        );
    }
}

#[test]
fn c3_the_same_value_requests_nothing_and_a_new_value_one_write_and_one_cleanup() {
    let mut rig = Rig::new("c3-same");
    rig.session.wait_audio_idle();
    let writes = rig.settings_writes();
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);

    rig.session.set_cache_limit_gb(10);
    rig.session.wait_audio_idle();
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);
    assert_eq!(rig.settings_writes(), writes);

    rig.session.set_cache_limit_gb(11);
    rig.session.wait_audio_idle();
    assert_eq!(rig.session.cache_limit_gb(), 11);
    assert_eq!(rig.session.cleanup_requests_for_test(), 2);
    assert_eq!(rig.settings_writes(), writes + 1);

    // 範囲にそろえた後の値が今と同じ (1000) なら、何もしない
    rig.session.set_cache_limit_gb(1000);
    rig.session.set_cache_limit_gb(5000);
    rig.session.wait_audio_idle();
    assert_eq!(rig.session.cache_limit_gb(), 1000);
    assert_eq!(rig.session.cleanup_requests_for_test(), 3);
    assert_eq!(rig.settings_writes(), writes + 2);
}

#[test]
fn c3_the_cleanup_is_requested_with_the_new_limit_in_bytes() {
    let mut rig = Rig::new("c3-bytes");
    assert_eq!(
        rig.session.last_cleanup_limit_bytes_for_test(),
        Some(10_737_418_240)
    );

    rig.session.set_cache_limit_gb(11);
    assert_eq!(
        rig.session.last_cleanup_limit_bytes_for_test(),
        Some(11_811_160_064)
    );

    rig.session.set_cache_limit_gb(1);
    assert_eq!(
        rig.session.last_cleanup_limit_bytes_for_test(),
        Some(1_073_741_824)
    );

    // 同じ値では掃除を依頼しない
    rig.session.set_cache_limit_gb(1);
    assert_eq!(rig.session.cleanup_requests_for_test(), 3);
}

// ---- 起動時の掃除 (C9) ----

#[test]
fn c9_a_session_cleans_up_at_startup() {
    let rig = Rig::new("c9-startup");
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
}

#[test]
fn c9_the_startup_cleanup_uses_the_limit_in_settings_json() {
    let rig = Rig::with("c9-startup-limit", CleanupFs::new(), |tmp| {
        let dir = settings_dir_beside(&tmp.cache_dir());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), br#"{"cache_limit_gb": 3}"#).unwrap();
    });

    assert_eq!(rig.session.cache_limit_gb(), 3);
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);
    assert_eq!(
        rig.session.last_cleanup_limit_bytes_for_test(),
        Some(3_221_225_472)
    );
}

// ---- UI スレッドで行わない (C10) ----

#[test]
fn c10_cleanup_runs_off_the_ui_thread() {
    let mut rig = Rig::with("c10-thread", CleanupFs::new(), place_three);
    rig.session.set_cache_limit_bytes_for_test(350);
    rig.session.measure_cache_usage();
    rig.settle();

    let calls = rig.fs.calls();
    for op in [Op::ListDir, Op::Inspect, Op::RemoveFile] {
        assert!(
            calls.iter().any(|(called, _)| *called == op),
            "{op:?} が呼ばれる"
        );
    }
    for (op, name) in &calls {
        assert_eq!(name, "cache-cleanup", "{op:?}");
    }
}

#[test]
fn c10_poll_and_edits_return_while_a_cleanup_is_blocked() {
    let mut rig = Rig::new("c10-blocked");
    let wav = rig.tmp.write("vocal.wav", &l1_wav());
    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &wav);
    place(&rig.tmp, 'a', 1000, 1000);
    rig.settle();
    let stop = rig.fs.block(Op::RemoveFile);

    // 読み込んだ 48 バイトの `.pcm` と合わせて 500 バイトを超えるので、古い `a` の削除まで進んで止まる
    rig.session.set_cache_limit_bytes_for_test(500);
    stop.wait_arrived();

    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
    let events = rig.session.poll();
    assert_eq!(events, vec![]);
    assert!(rig.session.apply(Command::SetVolume {
        track: TrackId(1),
        db: -3.0,
    }));
    assert_eq!(rig.session.document().tracks()[0].volume_db, -3.0);
    assert!(rig.session.undo());
    assert_eq!(rig.session.document().tracks()[0].volume_db, 0.0);
    assert_eq!(rig.session.jobs(), vec![]);

    stop.release();
    rig.settle();
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 48 }
    );
}

#[test]
fn c10_a_panicking_cleanup_keeps_the_app_running() {
    let capture = Capture::start();
    let mut rig = Rig::with("c10-panic", CleanupFs::panicking(1), place_three);
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);

    rig.settle();
    assert_eq!(rig.session.cache_usage(), CacheUsage::Unavailable);
    let panics = capture.lines("panic caught");
    assert_eq!(panics.len(), 1);
    assert!(panics[0].contains("cache_cleanup"), "{}", panics[0]);

    // スレッドは生きていて、次の掃除が成功する
    rig.session.set_cache_limit_bytes_for_test(350);
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
    rig.settle();
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 300 }
    );
}

// ---- 使用量の状態 (C13) ----

#[test]
fn c13_usage_goes_from_measuring_to_measured() {
    let mut rig = Rig::with("c13-measure", CleanupFs::new(), place_three);
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
    rig.settle();
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 600 }
    );

    rig.session.measure_cache_usage();
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
    rig.settle();
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 600 }
    );
    // 測定は何も消さない
    assert_eq!(rig.tmp.pcm_files().len(), 3);
}

#[test]
fn c13_the_value_after_a_cleanup_is_the_usage_after_removal() {
    let mut rig = Rig::with("c13-cleanup", CleanupFs::new(), place_three);
    rig.settle();

    rig.session.set_cache_limit_bytes_for_test(350);
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
    rig.settle();

    // 古い順に a (100)・b (200) を消して 300 バイトになり、上限 350 以下で止まる
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 300 }
    );
    assert_eq!(rig.tmp.pcm_files(), vec!["c".repeat(64) + ".pcm"]);
}

#[test]
fn c13_a_panicking_measure_gives_unavailable_and_the_next_one_recovers() {
    let mut rig = Rig::with("c13-panic", CleanupFs::new(), place_three);
    rig.settle();
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 600 }
    );

    rig.fs.set_panics(1);
    rig.session.measure_cache_usage();
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
    rig.settle();
    assert_eq!(rig.session.cache_usage(), CacheUsage::Unavailable);

    rig.session.measure_cache_usage();
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);
    rig.settle();
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 600 }
    );
}

#[test]
fn c13_a_cleanup_requested_during_a_measure_keeps_measuring() {
    let mut rig = Rig::with("c13-overlap", CleanupFs::new(), place_three);
    rig.settle();
    let measure_stop = rig.fs.block(Op::Inspect);
    rig.session.measure_cache_usage();
    measure_stop.wait_arrived();

    // 測定が止まっている間に、削除で止まる掃除を依頼する
    let remove_stop = rig.fs.block(Op::RemoveFile);
    rig.session.set_cache_limit_bytes_for_test(350);
    measure_stop.release();
    remove_stop.wait_arrived();

    // 測定の結果は送られている。 受け取っても、掃除の結果を受け取るまで `Measuring`
    assert_eq!(rig.session.poll(), vec![]);
    assert_eq!(rig.session.cache_usage(), CacheUsage::Measuring);

    remove_stop.release();
    rig.settle();
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 300 }
    );
}

// ---- 上限を超えたままでも知らせない (C6) ----

#[test]
fn c6_no_notice_or_event_when_the_limit_stays_exceeded() {
    let mut rig = Rig::with("c6-exceeded", CleanupFs::new(), place_three);
    rig.settle();
    let notices = rig.session.status_notices();
    rig.fs.set_fail_remove(true);

    // 消せないまま、上限 (350) を超えた 600 バイトで終わる
    rig.session.set_cache_limit_bytes_for_test(350);
    let events = rig.settle();

    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured { bytes: 600 }
    );
    assert_eq!(events, vec![]);
    assert_eq!(rig.session.poll(), vec![]);
    assert_eq!(rig.session.status_notices(), notices);
    assert_eq!(rig.tmp.pcm_files().len(), 3);
}

// ---- ログ ----

#[test]
fn c9_removed_files_are_logged_one_line_each() {
    let capture = Capture::start();
    let mut rig = Rig::with("c9-log-removed", CleanupFs::new(), place_three);
    rig.settle();
    rig.session.set_cache_limit_bytes_for_test(350);
    rig.settle();

    let removed = capture.lines("cache file removed");
    assert_eq!(removed.len(), 2, "{removed:?}");
    assert!(removed[0].contains(&"a".repeat(64)), "{}", removed[0]);
    assert!(removed[1].contains(&"b".repeat(64)), "{}", removed[1]);
    assert_eq!(
        capture.lines("cache file not removed"),
        Vec::<String>::new()
    );
}

#[test]
fn c9_files_that_could_not_be_removed_are_logged_one_line_each() {
    let capture = Capture::start();
    let mut rig = Rig::with("c9-log-failed", CleanupFs::new(), place_three);
    rig.settle();
    rig.fs.set_fail_remove(true);
    rig.session.set_cache_limit_bytes_for_test(350);
    rig.settle();

    let failed = capture.lines("cache file not removed");
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert_eq!(capture.lines("cache file removed"), Vec::<String>::new());
}

#[test]
fn c9_a_cleanup_that_removes_nothing_writes_no_log() {
    let capture = Capture::start();
    let mut rig = Rig::with("c9-log-none", CleanupFs::new(), place_three);
    rig.settle();
    rig.session.measure_cache_usage();
    rig.settle();

    assert_eq!(capture.lines("cache file"), Vec::<String>::new());
}

// ---- スレッドを作れないとき ----

#[test]
fn c13_without_a_thread_every_request_gives_unavailable_at_the_next_poll() {
    let mut cleaner = CacheCleaner::without_thread_for_test();

    for _ in 0..2 {
        cleaner.clean(1_000);
        assert_eq!(cleaner.usage(), CacheUsage::Measuring);
        cleaner.poll();
        assert_eq!(cleaner.usage(), CacheUsage::Unavailable);
    }
    cleaner.measure();
    assert_eq!(cleaner.usage(), CacheUsage::Measuring);
    cleaner.poll();
    assert_eq!(cleaner.usage(), CacheUsage::Unavailable);
}

// ---- ほかのアプリが動いている間 (f083 の L4・C4) ----

/// `<cache>\instances\` の直下の `.lock` のファイル (並べ替え済み)。 フォルダがなければ空。
fn lock_files(tmp: &TempDir) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(tmp.cache_dir().join("instances")) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "lock")
        })
        .collect();
    paths.sort();
    paths
}

/// ほかのアプリの代わりに、`instances\` に別のロックのファイルを作って排他のロックを取り、ハンドルを返す。
/// ハンドルを捨てるまでロックは続く。
fn hold_other_instance_lock(tmp: &TempDir) -> std::fs::File {
    let dir = tmp.cache_dir().join("instances");
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(dir.join("99999-1.lock"))
        .unwrap();
    file.lock().unwrap();
    file
}

/// 別のハンドルで開いて、排他のロックを試す。 持ち続けているなら `WouldBlock` で取れない。
fn is_locked_by_someone(path: &Path) -> bool {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

/// 最初の `list_dir` の時点の、`instances\` の `.lock` のファイルの数を覚える `FileOps`。
struct LockCountAtFirstList {
    cache_dir: PathBuf,
    count: Mutex<Option<usize>>,
}

impl FileOps for LockCountAtFirstList {
    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        let mut count = self.count.lock().unwrap();
        if count.is_none() {
            let found = std::fs::read_dir(self.cache_dir.join("instances"))
                .map(|entries| entries.count())
                .unwrap_or(0);
            *count = Some(found);
        }
        drop(count);
        RealFileOps.list_dir(path)
    }
}

#[test]
fn l4_instance_lock_is_taken_before_the_first_cleanup_and_held() {
    let tmp = TempDir::new("l4-held");
    let fs = Arc::new(LockCountAtFirstList {
        cache_dir: tmp.cache_dir(),
        count: Mutex::new(None),
    });
    let mut session_config = config(tmp.cache_dir());
    session_config.cache_cleanup_fs = fs.clone();
    let mut session = Session::new(session_config);

    let files = lock_files(&tmp);
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(is_locked_by_someone(&files[0]));
    let deadline = Instant::now() + WAIT_LIMIT;
    while session.cache_usage() == CacheUsage::Measuring {
        session.poll();
        assert!(Instant::now() < deadline, "使用量が確定しない");
        std::thread::yield_now();
    }
    // 最初の掃除がファイルを列挙したとき、すでに自分のロックのファイルがあった
    assert_eq!(*fs.count.lock().unwrap(), Some(1));
    // 掃除を経ても、持ち続けている
    assert!(is_locked_by_someone(&files[0]));
}

#[test]
fn l4_dropping_the_session_removes_its_instance_lock_file() {
    let tmp = TempDir::new("l4-drop");
    let session = Session::new(config(tmp.cache_dir()));
    assert_eq!(lock_files(&tmp).len(), 1);

    drop(session);

    assert_eq!(lock_files(&tmp), Vec::<PathBuf>::new());
}

#[test]
fn l4_release_instance_lock_removes_the_file_and_a_later_drop_is_harmless() {
    let tmp = TempDir::new("l4-release");
    let mut session = Session::new(config(tmp.cache_dir()));
    assert_eq!(lock_files(&tmp).len(), 1);

    session.release_instance_lock();
    assert_eq!(lock_files(&tmp), Vec::<PathBuf>::new());
    // 二重に呼んでも害がない
    session.release_instance_lock();
    drop(session);

    assert_eq!(lock_files(&tmp), Vec::<PathBuf>::new());
}

#[test]
fn l4_an_uncreatable_cache_folder_for_the_instance_lock_still_starts_and_cleans() {
    let tmp = TempDir::new("l4-uncreatable");
    let blocker = tmp.write("blocker", b"file");
    let mut session = Session::new(config(blocker.join("cache")));

    // 自分のロックを取れなくても、起動と掃除の依頼は続く
    assert_eq!(session.cleanup_requests_for_test(), 1);
    // 画面に何も出ない
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while session.cache_usage() == CacheUsage::Measuring {
        events.extend(session.poll());
        assert!(Instant::now() < deadline, "使用量が確定しない");
        std::thread::yield_now();
    }
    assert_eq!(events, vec![]);
    // 知らせは、ロックを取れた (ふつうの) 起動と同じ。 ロックの失敗の分は増えない
    let normal = Session::new(config(TempDir::new("l4-uncreatable-baseline").cache_dir()));
    assert_eq!(session.status_notices(), normal.status_notices());
}

#[test]
fn l4_two_sessions_sharing_a_cache_folder_use_different_instance_lock_files() {
    let tmp = TempDir::new("l4-two");
    let first = Session::new(config(tmp.cache_dir()));
    let second = Session::new(config(tmp.cache_dir()));

    assert_eq!(lock_files(&tmp).len(), 2);

    drop(first);
    drop(second);
    assert_eq!(lock_files(&tmp), Vec::<PathBuf>::new());
}

#[test]
fn c4_the_sessions_own_instance_lock_does_not_stop_a_cleanup() {
    let mut rig = Rig::with("c4-own", CleanupFs::new(), place_three);
    rig.settle();
    assert_eq!(lock_files(&rig.tmp).len(), 1);

    rig.session.set_cache_limit_bytes_for_test(350);
    rig.settle();

    // 自分のロックしかないので、今までどおり古い順に消える
    assert_eq!(rig.tmp.pcm_files(), vec!["c".repeat(64) + ".pcm"]);
}

#[test]
fn c4_another_instance_keeps_every_pcm_at_all_three_triggers() {
    // 上限の最小 (1 GB) を超える .pcm を、ファイルの長さだけ伸ばして置く
    let one_gb_and_one = 1_073_741_825;
    let mut holder = None;
    let mut rig = Rig::with("c4-other", CleanupFs::new(), |tmp| {
        let dir = settings_dir_beside(&tmp.cache_dir());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), br#"{"cache_limit_gb": 1}"#).unwrap();
        let big = pcm_file(tmp, &"d".repeat(64));
        std::fs::create_dir_all(big.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(one_gb_and_one).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(1000))
            .unwrap();
        holder = Some(hold_other_instance_lock(tmp));
    });
    let other_lock = rig.tmp.cache_dir().join("instances").join("99999-1.lock");
    let big_name = "d".repeat(64) + ".pcm";

    // 起動の掃除
    rig.settle();
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);
    assert_eq!(rig.tmp.pcm_files(), vec![big_name.clone()]);
    assert!(other_lock.exists());

    // 読み込みでキャッシュが増えたときの掃除
    let wav = rig.tmp.write("vocal.wav", &l1_wav());
    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &wav);
    rig.settle();
    assert_eq!(rig.session.cleanup_requests_for_test(), 2);
    assert_eq!(rig.tmp.pcm_files().len(), 2, "{:?}", rig.tmp.pcm_files());
    assert!(rig.tmp.pcm_files().contains(&big_name));
    assert!(other_lock.exists());

    // 上限を変えたときの掃除 (2 GB にしてから、1 GB に戻す)
    rig.session.set_cache_limit_gb(2);
    rig.settle();
    assert_eq!(rig.session.cleanup_requests_for_test(), 3);
    rig.session.set_cache_limit_gb(1);
    rig.settle();
    assert_eq!(rig.session.cleanup_requests_for_test(), 4);
    assert_eq!(rig.tmp.pcm_files().len(), 2, "{:?}", rig.tmp.pcm_files());
    assert!(rig.tmp.pcm_files().contains(&big_name));
    assert!(other_lock.exists());
    assert_eq!(
        rig.session.cache_usage(),
        CacheUsage::Measured {
            bytes: one_gb_and_one + 48
        }
    );
    drop(holder);
}

#[test]
fn c4_a_cleanup_beside_another_instance_logs_that_it_kept_the_pcm_files() {
    let capture = Capture::start();
    let mut holder = None;
    let mut rig = Rig::with("c4-log", CleanupFs::new(), |tmp| {
        place_three(tmp);
        holder = Some(hold_other_instance_lock(tmp));
    });
    rig.settle();
    rig.session.set_cache_limit_bytes_for_test(350);
    rig.settle();

    assert_eq!(rig.tmp.pcm_files().len(), 3);
    assert_eq!(
        capture.lines("other app instances are running").len(),
        2,
        "起動の掃除と上限を変えた掃除の 2 回"
    );
    drop(holder);
}

#[test]
fn c4_a_stale_instance_lock_file_removed_or_not_removed_is_logged() {
    let capture = Capture::start();
    let stale_time = std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
    let place_stale = |tmp: &TempDir| {
        let dir = tmp.cache_dir().join("instances");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("99999-1.lock");
        let file = std::fs::File::create(&path).unwrap();
        file.set_modified(stale_time).unwrap();
        path
    };

    // 異常終了で残った古いロックのファイルを消せたとき
    let mut stale = None;
    let mut rig = Rig::with("c4-log-stale", CleanupFs::new(), |tmp| {
        stale = Some(place_stale(tmp));
    });
    rig.settle();
    let removed = capture.lines("stale instance lock file removed");
    assert_eq!(removed.len(), 1, "{removed:?}");
    assert!(removed[0].contains("99999-1.lock"), "{}", removed[0]);
    assert!(!stale.unwrap().exists());
    assert_eq!(
        capture.lines("stale instance lock file not removed"),
        Vec::<String>::new()
    );
    drop(rig);

    // 消せなかったとき
    let fs = CleanupFs::new();
    fs.set_fail_remove(true);
    let mut stale = None;
    let mut rig = Rig::with("c4-log-stale-failed", fs, |tmp| {
        stale = Some(place_stale(tmp));
    });
    rig.settle();
    let failed = capture.lines("stale instance lock file not removed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].contains("99999-1.lock"), "{}", failed[0]);
    assert!(stale.unwrap().exists());
    assert_eq!(
        capture.lines("stale instance lock file removed").len(),
        1,
        "1 つ目の掃除の 1 行のまま"
    );
}
