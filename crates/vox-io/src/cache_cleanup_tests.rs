//! `clean_cache` と `measure_cache` のテスト。 期待値は literal で書く。
//! 偽の `FileOps` でファイルの大きさと更新時刻を与え、時刻は `now` との差を秒で与える (sleep しない)。

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vox_model::SourceHash;

use crate::cache_cleanup::{CleanupReport, clean_cache, measure_cache};
use crate::fs_ops::{EntryInfo, EntryKind, FileOps, LockProbe, RealFileOps};
use crate::instance_lock::InstanceLock;
use crate::pins::PcmPins;
use crate::test_support::TempDir;

/// 偽のファイルシステムの 1 エントリ。
#[derive(Clone, Copy)]
struct Entry {
    kind: EntryKind,
    len: u64,
    modified: SystemTime,
}

/// 木を `BTreeMap` で持つ偽の操作。 `inspect`・`list_dir`・`remove_file`・`exists` 以外は使わない。
#[derive(Default)]
struct FakeFs {
    entries: Mutex<BTreeMap<PathBuf, Entry>>,
    list_calls: Mutex<Vec<PathBuf>>,
    remove_calls: Mutex<Vec<PathBuf>>,
    deny_inspect: HashSet<PathBuf>,
    deny_list: HashSet<PathBuf>,
    deny_remove: HashSet<PathBuf>,
    /// 消そうとすると (別のプロセスが先に消したように) `NotFound` で失敗する。
    gone_on_remove: HashSet<PathBuf>,
    /// `probe_lock` が `Held` (ほかのプロセスがロックしている) を返すパス。
    held: HashSet<PathBuf>,
    /// `probe_lock` がエラー (調べられない) を返すパス。
    deny_probe: HashSet<PathBuf>,
}

impl FakeFs {
    fn insert(&self, path: &Path, entry: Entry) {
        let mut entries = self.entries.lock().unwrap();
        for ancestor in path.ancestors().skip(1) {
            if ancestor.as_os_str().is_empty() {
                continue;
            }
            entries.entry(ancestor.to_path_buf()).or_insert(Entry {
                kind: EntryKind::Dir,
                len: 0,
                modified: at(0),
            });
        }
        entries.insert(path.to_path_buf(), entry);
    }

    fn file(&self, path: &Path, len: u64, modified: SystemTime) {
        self.insert(
            path,
            Entry {
                kind: EntryKind::File,
                len,
                modified,
            },
        );
    }

    fn reparse(&self, path: &Path, len: u64, modified: SystemTime) {
        self.insert(
            path,
            Entry {
                kind: EntryKind::Reparse,
                len,
                modified,
            },
        );
    }

    fn has(&self, path: &Path) -> bool {
        self.entries.lock().unwrap().contains_key(path)
    }

    fn remove_calls(&self) -> Vec<PathBuf> {
        self.remove_calls.lock().unwrap().clone()
    }

    fn list_calls(&self) -> Vec<PathBuf> {
        self.list_calls.lock().unwrap().clone()
    }
}

impl FileOps for FakeFs {
    fn inspect(&self, path: &Path) -> io::Result<EntryInfo> {
        if self.deny_inspect.contains(path) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
        }
        let entries = self.entries.lock().unwrap();
        match entries.get(path) {
            Some(entry) => Ok(EntryInfo {
                kind: entry.kind,
                len: entry.len,
                modified: entry.modified,
            }),
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        self.list_calls.lock().unwrap().push(path.to_path_buf());
        if self.deny_list.contains(path) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
        }
        let entries = self.entries.lock().unwrap();
        match entries.get(path) {
            None => Err(io::ErrorKind::NotFound.into()),
            Some(entry) if entry.kind != EntryKind::Dir => Err(io::Error::other("not a directory")),
            // 名前の降順で返す。 掃除が列挙の順に頼らず、名前の昇順に並べ直すことを確かめるため
            Some(_) => Ok(entries
                .keys()
                .rev()
                .filter(|child| child.parent() == Some(path))
                .cloned()
                .collect()),
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        if self.deny_remove.contains(path) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
        }
        let removed = self.entries.lock().unwrap().remove(path);
        if self.gone_on_remove.contains(path) || removed.is_none() {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.remove_calls.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.has(path)
    }

    /// 偽のエントリがあれば `Free`、なければ `Gone`。 `held`・`deny_probe` のパスは `Held`・エラー。
    /// 相対パスの実ファイルは開かない。
    fn probe_lock(&self, path: &Path) -> io::Result<LockProbe> {
        if self.deny_probe.contains(path) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
        }
        if self.held.contains(path) {
            return Ok(LockProbe::Held);
        }
        if self.has(path) {
            Ok(LockProbe::Free)
        } else {
            Ok(LockProbe::Gone)
        }
    }
}

/// 基準の時刻から `secs` 秒後。
fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
}

/// 掃除の時刻 (`now`)。 `at(0)` の 1,000,000 秒後の固定の値。
fn now() -> SystemTime {
    at(1_000_000)
}

/// `now` から `secs` 秒前。
fn ago(secs: u64) -> SystemTime {
    now() - Duration::from_secs(secs)
}

/// `n` を 32 回繰り返した 64 桁の小文字の 16 進数 (`SourceHash([n; 32])` の表示)。
fn hex(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

fn cache_dir() -> PathBuf {
    PathBuf::from("cache")
}

/// 掃除が消す候補のパス。 `pcm_path` を使わず、`format!` で literal に作る。
fn pcm(n: u8) -> PathBuf {
    cache_dir().join("pcm").join(format!("{}.pcm", hex(n)))
}

fn tmp(n: u8, ids: &str) -> PathBuf {
    cache_dir()
        .join("pcm")
        .join(format!("{}.{ids}.pcm.tmp", hex(n)))
}

/// `pcm(1)`・`pcm(2)`・`pcm(3)` を 100・200・300 バイト、更新時刻 t+1・t+2・t+3 で置いた偽のファイルシステム。
fn three_pcm() -> FakeFs {
    let fs = FakeFs::default();
    fs.file(&pcm(1), 100, at(1));
    fs.file(&pcm(2), 200, at(2));
    fs.file(&pcm(3), 300, at(3));
    fs
}

fn run(fs: &FakeFs, limit: u64) -> CleanupReport {
    run_with(fs, limit, &PcmPins::new())
}

fn run_with(fs: &FakeFs, limit: u64, pins: &PcmPins) -> CleanupReport {
    clean_cache(
        &cache_dir(),
        limit,
        now(),
        fs,
        pins,
        &AtomicBool::new(false),
        None,
    )
}

#[test]
fn c5_usage_equal_to_the_limit_removes_nothing() {
    let fs = three_pcm();
    let report = run(&fs, 600);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 600);
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
}

#[test]
fn c5_one_byte_over_removes_the_oldest_until_within_the_limit() {
    let fs = three_pcm();
    let report = run(&fs, 599);
    assert_eq!(report.removed, vec![pcm(1)]);
    assert_eq!(report.bytes_after, 500);
    assert!(fs.has(&pcm(2)) && fs.has(&pcm(3)));

    let fs = three_pcm();
    let report = run(&fs, 399);
    assert_eq!(report.removed, vec![pcm(1), pcm(2)]);
    assert_eq!(report.bytes_after, 300);
    assert!(fs.has(&pcm(3)));

    // 後の使用量がちょうど上限になったところで止める
    let fs = three_pcm();
    let report = run(&fs, 300);
    assert_eq!(report.removed, vec![pcm(1), pcm(2)]);
    assert_eq!(report.bytes_after, 300);
    assert!(fs.has(&pcm(3)));
}

#[test]
fn c5_equal_times_are_removed_in_name_order() {
    // 偽の `list_dir` は名前の降順 (09 → 02) で返す。 更新時刻が同じ 2 つは、並べ替えで名前の昇順 (02 → 09) になって消える
    let build = || {
        let fs = FakeFs::default();
        fs.file(&pcm(9), 100, at(1));
        fs.file(&pcm(2), 100, at(1));
        fs.file(&pcm(5), 300, at(2));
        fs
    };
    let fs = build();
    let report = run(&fs, 400);
    assert_eq!(report.removed, vec![pcm(2)]);
    assert_eq!(report.bytes_after, 400);
    assert!(fs.has(&pcm(9)));

    let fs = build();
    let report = run(&fs, 300);
    assert_eq!(report.removed, vec![pcm(2), pcm(9)]);
    assert_eq!(report.bytes_after, 300);
}

#[test]
fn c6_a_pinned_pcm_is_kept_even_if_it_is_the_oldest() {
    let fs = three_pcm();
    let pins = Arc::new(PcmPins::new());
    let _pin = pins.pin(&cache_dir(), SourceHash([1; 32]));

    let report = run_with(&fs, 599, &pins);
    assert_eq!(report.removed, vec![pcm(2)]);
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 400);
    assert!(fs.has(&pcm(1)) && fs.has(&pcm(3)));
}

#[test]
fn c6_a_pcm_that_cannot_be_removed_is_skipped() {
    let mut fs = three_pcm();
    fs.deny_remove.insert(pcm(1));

    let report = run(&fs, 599);
    assert_eq!(report.failed, vec![pcm(1)]);
    assert_eq!(report.removed, vec![pcm(2)]);
    assert_eq!(report.bytes_after, 400);
    assert!(fs.has(&pcm(1)));
}

#[test]
fn c6_a_pcm_that_is_already_gone_counts_as_removed_by_someone_else() {
    let mut fs = three_pcm();
    fs.gone_on_remove.insert(pcm(1));

    // 最も古いものはすでにない: 使用量から引き、removed にも failed にも入れない。 これで上限以下になるので次は消さない
    let report = run(&fs, 599);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 500);
    assert!(fs.has(&pcm(2)) && fs.has(&pcm(3)));
}

#[test]
fn c6_staying_over_the_limit_ends_quietly() {
    let mut fs = three_pcm();
    let pins = Arc::new(PcmPins::new());
    let _pin_1 = pins.pin(&cache_dir(), SourceHash([1; 32]));
    let _pin_3 = pins.pin(&cache_dir(), SourceHash([3; 32]));
    fs.deny_remove.insert(pcm(2));

    let report = run_with(&fs, 100, &pins);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, vec![pcm(2)]);
    assert_eq!(report.bytes_after, 600);
}

#[test]
fn c7_tmp_files_older_than_24_hours_are_removed() {
    let fs = FakeFs::default();
    fs.file(&tmp(1, "1-1"), 10, ago(86_401));
    fs.file(&tmp(2, "1-2"), 20, ago(86_400));
    fs.file(&tmp(3, "1-3"), 30, ago(86_399));
    fs.file(&tmp(4, "1-4"), 40, now() + Duration::from_secs(1));

    // 上限を大きく下回っていても消える
    let report = run(&fs, 1_000_000);
    assert_eq!(report.removed, vec![tmp(1, "1-1")]);
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 90);
    assert!(!fs.has(&tmp(1, "1-1")));
    assert!(fs.has(&tmp(2, "1-2")) && fs.has(&tmp(3, "1-3")) && fs.has(&tmp(4, "1-4")));
}

#[test]
fn c7_a_tmp_file_that_is_already_gone_is_not_reported_as_failed() {
    let mut fs = FakeFs::default();
    fs.file(&tmp(1, "1-1"), 10, ago(86_401));
    fs.file(&tmp(2, "1-2"), 20, ago(0));
    fs.gone_on_remove.insert(tmp(1, "1-1"));

    let report = run(&fs, 1_000_000);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 20);
}

#[test]
fn c7_a_tmp_file_that_cannot_be_removed_is_reported_as_failed() {
    let mut fs = FakeFs::default();
    fs.file(&tmp(1, "1-1"), 10, ago(86_401));
    fs.deny_remove.insert(tmp(1, "1-1"));

    let report = run(&fs, 1_000_000);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, vec![tmp(1, "1-1")]);
    assert_eq!(report.bytes_after, 10);
}

#[test]
fn c7_tmp_names_outside_the_rule_are_kept() {
    let pcm_dir = cache_dir().join("pcm");
    let old = ago(86_401);
    let names = [
        "abc.1-2.pcm.tmp".to_string(),
        format!("{}.x-2.pcm.tmp", hex(1)),
        format!("{}.1-x.pcm.tmp", hex(1)),
        format!("{}.1-.pcm.tmp", hex(1)),
        format!("{}.-2.pcm.tmp", hex(1)),
        format!("{}.12.pcm.tmp", hex(1)),
        format!("{}.1-2-3.pcm.tmp", hex(1)),
        format!("{}.1-2.pcm.tmp.bak", hex(1)),
        format!("{}.1-2.pcm.tmp", "AB".repeat(32)),
        format!("{}.1-2.pcm", hex(1)),
    ];
    let fs = FakeFs::default();
    for name in &names {
        fs.file(&pcm_dir.join(name), 10, old);
    }
    // 名前は規則どおりでも、`pcm\` の直下でないもの
    fs.file(
        &cache_dir().join(format!("{}.1-2.pcm.tmp", hex(1))),
        10,
        old,
    );
    fs.file(
        &pcm_dir.join("sub").join(format!("{}.1-2.pcm.tmp", hex(1))),
        10,
        old,
    );

    let report = run(&fs, 1_000_000);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 120);
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
}

/// 数えるだけで消えないファイルを置いた偽のファイルシステム。 合計は 90 バイト。
fn uncounted_names_fs() -> FakeFs {
    let fs = FakeFs::default();
    let old = ago(1_000_000);
    fs.file(&cache_dir().join("other.bin"), 7, old);
    fs.file(&cache_dir().join("sub").join("deep.bin"), 11, old);
    fs.file(
        &cache_dir()
            .join("pcm")
            .join("sub")
            .join(format!("{}.pcm", hex(1))),
        13,
        old,
    );
    fs.file(&cache_dir().join("pcm").join("foo.pcm"), 17, old);
    fs.file(&tmp(1, "1-2"), 19, ago(0));
    fs.file(&cache_dir().join(format!("{}.pcm", hex(2))), 23, old);
    fs
}

#[test]
fn c8_usage_counts_every_file_under_the_folder() {
    let fs = uncounted_names_fs();

    // どれも `.pcm` の候補ではないので、上限を超えていても何も消えない
    let report = run(&fs, 1);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 90);
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
}

#[test]
fn c8_reparse_points_are_not_followed_or_counted() {
    let fs = FakeFs::default();
    fs.file(&cache_dir().join("real.bin"), 5, ago(0));
    fs.reparse(&cache_dir().join("link"), 0, ago(0));
    fs.file(&cache_dir().join("link").join("inner.bin"), 100, ago(0));
    fs.reparse(&pcm(1), 500, ago(1_000_000));

    let report = run(&fs, 0);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 5);
    assert!(
        !fs.list_calls().contains(&cache_dir().join("link")),
        "再解析ポイントの子を列挙しない"
    );
    assert!(fs.has(&pcm(1)));
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
}

#[test]
fn c8_a_reparse_point_or_a_file_as_the_cache_folder_is_zero() {
    let fs = FakeFs::default();
    fs.reparse(&cache_dir(), 0, ago(0));
    fs.file(&cache_dir().join("a.bin"), 50, ago(0));
    let report = run(&fs, 0);
    assert_eq!(report, CleanupReport::default());
    assert_eq!(fs.list_calls(), Vec::<PathBuf>::new());

    let fs = FakeFs::default();
    fs.file(&cache_dir(), 99, ago(0));
    assert_eq!(run(&fs, 0), CleanupReport::default());
    assert_eq!(measure_cache(&cache_dir(), &fs, &AtomicBool::new(false)), 0);
}

#[test]
fn c8_a_missing_folder_is_zero_and_nothing_is_created() {
    let tmp = TempDir::new("cleanup-missing");
    let missing = tmp.path().join("no-such-cache");

    let report = clean_cache(
        &missing,
        0,
        now(),
        &RealFileOps,
        &PcmPins::new(),
        &AtomicBool::new(false),
        None,
    );
    assert_eq!(report, CleanupReport::default());
    assert_eq!(
        measure_cache(&missing, &RealFileOps, &AtomicBool::new(false)),
        0
    );
    assert!(!missing.exists(), "フォルダを作らない");
}

#[test]
fn c8_unreadable_entries_are_skipped() {
    let mut fs = FakeFs::default();
    fs.file(&cache_dir().join("a.bin"), 10, ago(0));
    fs.file(&cache_dir().join("bad.bin"), 100, ago(0));
    fs.deny_inspect.insert(cache_dir().join("bad.bin"));
    fs.file(&cache_dir().join("baddir").join("x.bin"), 50, ago(0));
    fs.deny_list.insert(cache_dir().join("baddir"));
    fs.file(&pcm(1), 200, at(1));
    fs.deny_inspect.insert(pcm(1));
    fs.file(&pcm(2), 300, at(2));

    // 読めるのは a.bin (10) と pcm(2) (300)。 読めない .pcm は候補にならず、消えない
    let report = run(&fs, 0);
    assert_eq!(report.removed, vec![pcm(2)]);
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 10);
    assert!(fs.has(&pcm(1)));
    assert!(fs.has(&cache_dir().join("bad.bin")));
    assert!(fs.has(&cache_dir().join("baddir").join("x.bin")));
}

#[test]
fn measure_counts_like_cleanup_and_removes_nothing() {
    let fs = three_pcm();
    fs.file(&tmp(7, "1-1"), 40, ago(86_401));
    fs.file(&cache_dir().join("other.bin"), 5, ago(0));

    let bytes = measure_cache(&cache_dir(), &fs, &AtomicBool::new(false));
    assert_eq!(bytes, 645);
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
    assert!(fs.has(&tmp(7, "1-1")) && fs.has(&pcm(1)));

    let fs = uncounted_names_fs();
    assert_eq!(
        measure_cache(&cache_dir(), &fs, &AtomicBool::new(false)),
        90
    );
}

#[test]
fn a_set_stop_flag_ends_the_work_early() {
    let fs = three_pcm();
    fs.file(&tmp(7, "1-1"), 40, ago(86_401));
    let stop = AtomicBool::new(true);

    let report = clean_cache(&cache_dir(), 0, now(), &fs, &PcmPins::new(), &stop, None);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
    assert!(fs.has(&pcm(1)) && fs.has(&tmp(7, "1-1")));
}

/// 実際のファイルシステムに `.pcm` を `size` バイトで作り、更新時刻を `secs` 秒にする。
fn real_pcm(cache: &Path, n: u8, size: usize, secs: u64) -> PathBuf {
    let path = cache.join("pcm").join(format!("{}.pcm", hex(n)));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, vec![n; size]).unwrap();
    RealFileOps.set_modified(&path, at(secs)).unwrap();
    path
}

#[test]
fn real_files_are_removed_oldest_first() {
    let tmp = TempDir::new("cleanup-real");
    // 名前の順と更新時刻の順を逆にする (名前や作った順ではなく、更新時刻で決まることを確かめる)
    let newest = real_pcm(tmp.path(), 1, 100, 3);
    let oldest = real_pcm(tmp.path(), 3, 100, 1);
    let middle = real_pcm(tmp.path(), 2, 100, 2);

    let report = clean_cache(
        tmp.path(),
        250,
        now(),
        &RealFileOps,
        &PcmPins::new(),
        &AtomicBool::new(false),
        None,
    );
    assert_eq!(report.removed, vec![oldest.clone()]);
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 200);
    assert!(!oldest.exists());
    assert!(middle.exists() && newest.exists());
}

/// 実際のファイルシステムに、先頭 8 バイトが `magic` の `.pcm` を 100 バイトで作り、更新時刻を `secs` 秒にする。
fn real_pcm_with_magic(cache: &Path, n: u8, magic: &[u8; 8], secs: u64) -> PathBuf {
    let path = cache.join("pcm").join(format!("{}.pcm", hex(n)));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut bytes = magic.to_vec();
    bytes.resize(100, n);
    std::fs::write(&path, bytes).unwrap();
    RealFileOps.set_modified(&path, at(secs)).unwrap();
    path
}

#[test]
fn c5_cleanup_removes_outdated_pcm_files_like_current_ones() {
    let tmp = TempDir::new("cleanup-outdated");
    // 古い版 (`VOXPCM01`) と新しい版 (`VOXPCM02`) を混ぜ、名前の順と更新時刻の順を逆にする
    let protected_oldest = real_pcm_with_magic(tmp.path(), 4, b"VOXPCM01", 1);
    let outdated_old = real_pcm_with_magic(tmp.path(), 3, b"VOXPCM01", 2);
    let current_middle = real_pcm_with_magic(tmp.path(), 2, b"VOXPCM02", 3);
    let outdated_newest = real_pcm_with_magic(tmp.path(), 1, b"VOXPCM01", 4);
    let pins = Arc::new(PcmPins::new());
    let pin = pins.pin(tmp.path(), SourceHash([4; 32]));

    // 使用量 400 バイトが上限 250 バイトを超えているので、保護されていない更新時刻の古いものから 2 つ消す
    let report = clean_cache(
        tmp.path(),
        250,
        now(),
        &RealFileOps,
        &pins,
        &AtomicBool::new(false),
        None,
    );

    assert_eq!(
        report.removed,
        vec![outdated_old.clone(), current_middle.clone()]
    );
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 200);
    assert!(!outdated_old.exists() && !current_middle.exists());
    assert!(protected_oldest.exists(), "保護した古い版は消えない");
    assert!(outdated_newest.exists());
    drop(pin);
}

#[test]
fn real_files_a_pcm_pinned_with_pin_is_kept() {
    let tmp = TempDir::new("cleanup-real-pinned");
    // 名前の順と更新時刻の順を逆にする
    let oldest = real_pcm(tmp.path(), 3, 100, 1);
    let middle = real_pcm(tmp.path(), 2, 100, 2);
    let newest = real_pcm(tmp.path(), 1, 100, 3);
    let pins = Arc::new(PcmPins::new());
    // 保護のキーは `PcmPins::pin` が作る。 消す候補のパスは掃除が作り、同じ形になる
    let pin = pins.pin(tmp.path(), SourceHash([3; 32]));

    let report = clean_cache(
        tmp.path(),
        250,
        now(),
        &RealFileOps,
        &pins,
        &AtomicBool::new(false),
        None,
    );
    assert_eq!(report.removed, vec![middle.clone()]);
    assert_eq!(report.bytes_after, 200);
    assert!(oldest.exists(), "保護した最も古いものは消えない");
    assert!(!middle.exists());
    assert!(newest.exists());

    // 保護を外すと、同じ掃除で消える
    drop(pin);
    let report = clean_cache(
        tmp.path(),
        150,
        now(),
        &RealFileOps,
        &pins,
        &AtomicBool::new(false),
        None,
    );
    assert_eq!(report.removed, vec![oldest.clone()]);
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 100);
    assert!(!oldest.exists());
    assert!(newest.exists());
}

/// 実際のファイルで、`instances\<name>` に、ほかのハンドルでロックしたファイルを作る (動いているほかのアプリの代わり)。
fn other_app_lock(cache: &Path, name: &str) -> (PathBuf, std::fs::File) {
    let path = cache.join("instances").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap();
    file.lock().unwrap();
    (path, file)
}

/// 実際のファイルで、`instances\<name>` に、ロックしていないファイル (異常終了の跡) を作る。
fn stale_lock_file(cache: &Path, name: &str, modified: SystemTime) -> PathBuf {
    let path = cache.join("instances").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"").unwrap();
    RealFileOps.set_modified(&path, modified).unwrap();
    path
}

fn real_run(cache: &Path, limit: u64, own_lock: Option<&Path>) -> CleanupReport {
    clean_cache(
        cache,
        limit,
        now(),
        &RealFileOps,
        &PcmPins::new(),
        &AtomicBool::new(false),
        own_lock,
    )
}

#[test]
fn c1_no_pcm_is_removed_while_another_app_holds_its_lock() {
    let tmp = TempDir::new("cleanup-c1");
    let first = real_pcm(tmp.path(), 1, 100, 1);
    let second = real_pcm(tmp.path(), 2, 100, 2);
    let third = real_pcm(tmp.path(), 3, 100, 3);
    let (_lock_path, _handle) = other_app_lock(tmp.path(), "100-1.lock");

    // 上限を 1 バイト超えている
    let report = real_run(tmp.path(), 299, None);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 300);
    assert!(report.other_instances_running);
    assert!(first.exists() && second.exists() && third.exists());

    // 上限ちょうど
    let report = real_run(tmp.path(), 300, None);
    assert!(report.other_instances_running);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 300);
    assert!(first.exists() && second.exists() && third.exists());
}

#[test]
fn c1_pcm_files_are_removed_again_once_the_other_app_lets_go() {
    let tmp = TempDir::new("cleanup-c1-release");
    let first = real_pcm(tmp.path(), 1, 100, 1);
    let second = real_pcm(tmp.path(), 2, 100, 2);
    let (lock_path, handle) = other_app_lock(tmp.path(), "100-1.lock");
    assert!(real_run(tmp.path(), 0, None).other_instances_running);
    assert!(first.exists() && second.exists());

    // ほかのアプリが正常に終了した (ロックを外してファイルを消した)
    drop(handle);
    std::fs::remove_file(&lock_path).unwrap();
    let report = real_run(tmp.path(), 0, None);
    assert!(!report.other_instances_running);
    assert_eq!(report.removed, vec![first.clone(), second.clone()]);
    assert_eq!(report.bytes_after, 0);
}

#[test]
fn c2_unlocked_lock_files_do_not_stop_the_usual_removal() {
    let tmp = TempDir::new("cleanup-c2");
    // 名前の順と更新時刻の順を逆にする
    let newest = real_pcm(tmp.path(), 1, 100, 3);
    let oldest = real_pcm(tmp.path(), 3, 100, 1);
    let middle = real_pcm(tmp.path(), 2, 100, 2);
    let lock = stale_lock_file(tmp.path(), "100-1.lock", ago(0));

    let report = real_run(tmp.path(), 150, None);
    assert!(!report.other_instances_running);
    assert_eq!(report.removed, vec![oldest.clone(), middle.clone()]);
    assert_eq!(report.failed, Vec::<PathBuf>::new());
    assert_eq!(report.locks_removed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 100);
    assert!(newest.exists());
    assert!(lock.exists(), "新しいロックのファイルは消さない");
}

#[test]
fn c2_a_stale_lock_file_is_removed_and_reported_apart_from_the_pcm_files() {
    let tmp = TempDir::new("cleanup-c2-stale");
    let pcm_file = real_pcm(tmp.path(), 1, 100, 1);
    let stale = stale_lock_file(tmp.path(), "100-1.lock", ago(86_401));

    // 使用量が上限以下でも、異常終了の跡は消す
    let report = real_run(tmp.path(), 1_000, None);
    assert!(!report.other_instances_running);
    assert_eq!(report.locks_removed, vec![stale.clone()]);
    assert_eq!(report.locks_failed, Vec::<PathBuf>::new());
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert!(!stale.exists());
    assert!(pcm_file.exists());
}

#[test]
fn c2_the_own_lock_file_is_not_another_app() {
    let tmp = TempDir::new("cleanup-c2-own");
    let pcm_file = real_pcm(tmp.path(), 1, 100, 1);
    let own = InstanceLock::acquire(tmp.path(), now());
    assert!(own.is_ok(), "ロックを取れる: {:?}", own.as_ref().err());
    let own = own.unwrap();

    // 自分のロックのパスを渡すと、動いていない側として消す
    let report = real_run(tmp.path(), 0, Some(own.path()));
    assert!(!report.other_instances_running);
    assert_eq!(report.removed, vec![pcm_file.clone()]);
    assert!(own.path().exists(), "自分のロックのファイルは消さない");

    // 渡さない (自分のロックを取れなかった) と、全部を試すので、自分のロックが「ほかのアプリ」になる
    let pcm_file = real_pcm(tmp.path(), 1, 100, 1);
    let report = real_run(tmp.path(), 0, None);
    assert!(report.other_instances_running);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert!(pcm_file.exists());
}

#[test]
fn c2_a_lock_folder_that_cannot_be_listed_counts_as_another_app() {
    let mut fs = three_pcm();
    fs.file(&cache_dir().join("instances").join("100-1.lock"), 0, ago(0));
    fs.deny_list.insert(cache_dir().join("instances"));

    let report = run(&fs, 0);
    assert!(report.other_instances_running);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(report.bytes_after, 600);
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
}

#[test]
fn c2_a_fake_lock_that_is_held_or_cannot_be_probed_counts_as_another_app() {
    let lock = cache_dir().join("instances").join("100-1.lock");
    let mut fs = three_pcm();
    fs.file(&lock, 0, ago(86_401));
    fs.held.insert(lock.clone());
    let report = run(&fs, 0);
    assert!(report.other_instances_running);
    assert_eq!(report.removed, Vec::<PathBuf>::new());
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());

    let mut fs = three_pcm();
    fs.file(&lock, 0, ago(86_401));
    fs.deny_probe.insert(lock.clone());
    let report = run(&fs, 0);
    assert!(report.other_instances_running);
    assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());

    // ロックされていない古いファイルは、動いていないアプリのものとして消す
    let fs = three_pcm();
    fs.file(&lock, 0, ago(86_401));
    let report = run(&fs, 0);
    assert!(!report.other_instances_running);
    assert_eq!(report.locks_removed, vec![lock]);
    assert_eq!(report.removed.len(), 3);
}

#[test]
fn c2_an_instances_folder_that_is_a_reparse_point_or_a_file_counts_as_another_app() {
    for kind_is_reparse in [true, false] {
        let fs = three_pcm();
        let folder = cache_dir().join("instances");
        if kind_is_reparse {
            fs.reparse(&folder, 0, ago(0));
        } else {
            fs.file(&folder, 0, ago(0));
        }
        let report = run(&fs, 0);
        assert!(report.other_instances_running, "{kind_is_reparse}");
        assert_eq!(report.removed, Vec::<PathBuf>::new(), "{kind_is_reparse}");
        assert_eq!(report.bytes_after, 600, "{kind_is_reparse}");
        assert_eq!(fs.remove_calls(), Vec::<PathBuf>::new());
        assert!(
            !fs.list_calls().contains(&folder),
            "再解析ポイントやファイルは列挙しない"
        );
    }
}

#[test]
fn c3_old_tmp_files_are_still_removed_while_another_app_is_running() {
    let tmp = TempDir::new("cleanup-c3");
    let pcm_file = real_pcm(tmp.path(), 1, 100, 1);
    let tmp_path = |ids: &str| {
        tmp.path()
            .join("pcm")
            .join(format!("{}.{ids}.pcm.tmp", hex(7)))
    };
    let old = tmp_path("1-1");
    let exact = tmp_path("1-2");
    let future = tmp_path("1-3");
    for (path, modified) in [
        (&old, ago(86_401)),
        (&exact, ago(86_400)),
        (&future, now() + Duration::from_secs(1)),
    ] {
        std::fs::write(path, [0u8; 10]).unwrap();
        RealFileOps.set_modified(path, modified).unwrap();
    }
    let (_lock_path, _handle) = other_app_lock(tmp.path(), "100-1.lock");

    let report = real_run(tmp.path(), 0, None);
    assert!(report.other_instances_running);
    assert_eq!(report.removed, vec![old.clone()]);
    assert_eq!(report.bytes_after, 120);
    assert!(!old.exists());
    assert!(exact.exists() && future.exists());
    assert!(pcm_file.exists(), ".pcm は消さない");
}
