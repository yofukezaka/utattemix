//! WAV の安全な書き込みのテスト (f145 の W8〜W10 と、呼ぶ側の誤り)。 期待値は literal で書く。

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder};
use crate::error::SinkError;
use crate::fs_ops::{FileOps, RealFileOps};
use crate::test_support::TempDir;
use crate::wav_export::{WavBodyError, WavExportError, export_wav, export_wav_with_remover};
use crate::wav_write::{WavFormat, WavSamples, WavSpec};

const OLD: &[u8] = b"old content";

type Calls = Arc<Mutex<Vec<&'static str>>>;

/// 失敗を差し込めて、呼び出しの順を記録するファイル操作 (差し込まない操作は実際のファイルシステム)。
#[derive(Default)]
struct TestFs {
    /// `create_new` の先頭のこの回数は、同じ名前のファイルを先に置いてから本物を呼ぶ。
    occupied_creates: usize,
    create_error: Option<io::ErrorKind>,
    /// `write` の呼び出しのうち、この番号 (1 始まり) のものを失敗させる。
    fail_write_number: Option<usize>,
    flush_error: bool,
    sync_error: bool,
    rename_error: Option<io::ErrorKind>,
    remove_error: bool,
    /// `create_new` に渡されたパス。
    created: Mutex<Vec<PathBuf>>,
    writes: Arc<AtomicUsize>,
    /// `create`、`write`、`flush`、`close`、`sync`、`rename`、`remove` の順。
    calls: Calls,
}

impl TestFs {
    fn created(&self) -> Vec<PathBuf> {
        self.created.lock().unwrap().clone()
    }

    fn writes(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }

    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    fn record(&self, call: &'static str) {
        self.calls.lock().unwrap().push(call);
    }
}

struct TestOutput {
    inner: Box<dyn Write + Send>,
    fail_write_number: Option<usize>,
    flush_error: bool,
    writes: Arc<AtomicUsize>,
    calls: Calls,
}

impl Write for TestOutput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.calls.lock().unwrap().push("write");
        let number = self.writes.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_write_number == Some(number) {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        // 1 回の呼び出しで全部を書く (呼び出しの回数を、本番コードの書き出しの回数と同じにする)
        self.inner.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.calls.lock().unwrap().push("flush");
        if self.flush_error {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        self.inner.flush()
    }
}

impl Drop for TestOutput {
    fn drop(&mut self) {
        self.calls.lock().unwrap().push("close");
    }
}

impl FileOps for TestFs {
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        self.record("create");
        let index = {
            let mut created = self.created.lock().unwrap();
            created.push(path.to_path_buf());
            created.len() - 1
        };
        if let Some(kind) = self.create_error {
            return Err(io::Error::from(kind));
        }
        if index < self.occupied_creates {
            fs::write(path, b"someone else")?;
        }
        Ok(Box::new(TestOutput {
            inner: RealFileOps.create_new(path)?,
            fail_write_number: self.fail_write_number,
            flush_error: self.flush_error,
            writes: self.writes.clone(),
            calls: self.calls.clone(),
        }))
    }

    fn sync_all(&self, path: &Path) -> io::Result<()> {
        self.record("sync");
        if self.sync_error {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        RealFileOps.sync_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.record("rename");
        if let Some(kind) = self.rename_error {
            return Err(io::Error::from(kind));
        }
        RealFileOps.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.record("remove");
        if self.remove_error {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.remove_file(path)
    }
}

pub(crate) fn spec(format: WavFormat, channels: u16, frames: u64) -> WavSpec {
    WavSpec {
        sample_rate: 48000,
        channels,
        format,
        frames,
    }
}

pub(crate) fn no_leftover(path: &Path, error: &io::Error) {
    panic!("後始末の失敗は起きないはず: {path:?} {error}");
}

/// `samples` を 1 回で書いて、置き換える。
pub(crate) fn export(
    fs: &dyn FileOps,
    dest: &Path,
    spec: &WavSpec,
    samples: WavSamples<'_>,
) -> Result<(), WavExportError<&'static str>> {
    export_wav(
        fs,
        dest,
        spec,
        |writer| {
            writer.write(samples)?;
            Ok(())
        },
        || Ok(()),
        &no_leftover,
    )
}

/// フォルダの中の名前を、並べて返す。
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("フォルダを一覧できる")
        .map(|entry| {
            entry
                .expect("エントリを読める")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// 元のファイル (`out.wav`) がある一時フォルダ。
fn dir_with_old(label: &str) -> (TempDir, PathBuf) {
    let dir = TempDir::new(label);
    let dest = dir.path().join("out.wav");
    fs::write(&dest, OLD).expect("書ける");
    (dir, dest)
}

/// 元のファイルが変わらず、ほかのファイル (一時ファイル) が残っていない。
fn assert_untouched(label: &str, dir: &TempDir, dest: &Path) {
    assert_eq!(
        names(dir.path()),
        ["out.wav"],
        "{label}: 一時ファイルが残る"
    );
    assert_eq!(
        fs::read(dest).ok().as_deref(),
        Some(OLD),
        "{label}: 元のファイル"
    );
}

/// 書き出し先 (`out.wav`) がすでにある (`existed`) か、まだない一時フォルダ。
fn dir_for(label: &str, existed: bool) -> (TempDir, PathBuf) {
    if existed {
        return dir_with_old(label);
    }
    let dir = TempDir::new(label);
    let dest = dir.path().join("out.wav");
    (dir, dest)
}

/// 書き出しの前のまま。 元のファイルがあれば変わらず、なければ書き出し先も作られない。 どちらも一時ファイルが残らない。
fn assert_as_before(label: &str, existed: bool, dir: &TempDir, dest: &Path) {
    let label = format!("{label} (existed {existed})");
    if existed {
        assert_untouched(&label, dir, dest);
    } else {
        assert_eq!(
            names(dir.path()),
            Vec::<String>::new(),
            "{label}: 書き出し先か一時ファイルが残る"
        );
    }
}

struct Collect(Vec<f32>);

impl DecodeSink for Collect {
    fn format(&mut self, _format: AudioFormat) -> Result<(), SinkError> {
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.0.extend_from_slice(interleaved);
        Ok(())
    }
}

/// 今の読み込みで読む。 読めなければ `None`。
pub(crate) fn decode(path: &Path) -> Option<(AudioFormat, Vec<f32>)> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut sink = Collect(Vec::new());
    let format = DefaultDecoder.decode(&mut file, len, &mut sink).ok()?;
    Some((format, sink.0))
}

pub(crate) fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

fn panic_text(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_string())
        })
        .unwrap_or_default()
}

// ---- W8: 上限を超える書き出し ----

#[test]
fn w8_export_above_the_limit_is_too_large_and_creates_no_file() {
    let (dir, dest) = dir_with_old("wav-too-large");
    let fs_ops = TestFs::default();
    let body_called = Cell::new(false);
    let result: Result<(), WavExportError<&str>> = export_wav(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 2, 1_073_741_813),
        |_| {
            body_called.set(true);
            Ok(())
        },
        || Ok(()),
        &no_leftover,
    );
    assert!(
        matches!(result, Err(WavExportError::TooLarge)),
        "{result:?}"
    );
    assert!(!body_called.get(), "body は呼ばない");
    assert_eq!(fs_ops.calls(), Vec::<&str>::new());
    assert_untouched("上限", &dir, &dest);
}

// ---- W9: 置き換え ----

/// 16 bit モノラル 40000 フレーム (80000 バイト)。 まとめて渡す大きさを超えるので、`body` の中で書き出される。
fn big_spec() -> WavSpec {
    spec(WavFormat::Int16, 1, 40000)
}

fn big_samples() -> Vec<i32> {
    vec![1234; 40000]
}

#[test]
fn w9_replaces_the_destination_only_after_everything_is_written() {
    for existed in [true, false] {
        let dir = TempDir::new("wav-w9");
        let dest = dir.path().join("out.wav");
        if existed {
            fs::write(&dest, OLD).expect("書ける");
        }
        let before = existed.then(|| OLD.to_vec());
        let samples = big_samples();
        let in_body = RefCell::new(None);
        let in_before_replace = RefCell::new(None);

        let result: Result<(), WavExportError<&str>> = export_wav(
            &RealFileOps,
            &dest,
            &big_spec(),
            |writer| {
                writer.write(WavSamples::Int(&samples))?;
                *in_body.borrow_mut() = Some((fs::read(&dest).ok(), names(dir.path())));
                Ok(())
            },
            || {
                *in_before_replace.borrow_mut() = Some((fs::read(&dest).ok(), names(dir.path())));
                Ok(())
            },
            &no_leftover,
        );
        assert!(result.is_ok(), "{result:?}");

        for (point, seen) in [("body", in_body), ("before_replace", in_before_replace)] {
            let seen = seen.into_inner();
            assert!(seen.is_some(), "{point} を呼ぶ");
            let (content, listed) = seen.unwrap_or_default();
            assert_eq!(content, before, "{point}: 書き出し先はまだ変わらない");
            // 一時ファイルは、同じフォルダにある
            let temps: Vec<&String> = listed.iter().filter(|name| *name != "out.wav").collect();
            assert_eq!(temps.len(), 1, "{point}: {listed:?}");
            let parts: Vec<&str> = temps[0]
                .strip_prefix("utattemix-export-")
                .and_then(|rest| rest.strip_suffix(".tmp"))
                .map(|rest| rest.split('-').collect())
                .unwrap_or_default();
            assert_eq!(parts.len(), 3, "{point}: {}", temps[0]);
            assert_eq!(parts[0], std::process::id().to_string(), "{point}");
            assert!(
                parts[1..].iter().all(|part| part.parse::<u128>().is_ok()),
                "{point}: {}",
                temps[0]
            );
        }
        assert_eq!(names(dir.path()), ["out.wav"]);
        assert_eq!(
            fs::metadata(&dest).ok().map(|m| m.len()),
            Some(80044),
            "新しい内容"
        );
        assert_eq!(decode(&dest).map(|(_, s)| s.len()), Some(40000), "読める");
    }
}

#[test]
fn w9_closes_and_syncs_the_temporary_file_before_asking_and_renaming() {
    let (_dir, dest) = dir_with_old("wav-order");
    let fs_ops = TestFs::default();
    let result: Result<(), WavExportError<&str>> = export_wav(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 2),
        |writer| {
            writer.write(WavSamples::Int(&[1, 2]))?;
            Ok(())
        },
        || {
            fs_ops.record("before_replace");
            Ok(())
        },
        &no_leftover,
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        fs_ops.calls(),
        [
            "create",
            "write",
            "flush",
            "close",
            "sync",
            "before_replace",
            "rename"
        ]
    );
}

// ---- W10: 失敗、やめる、panic ----

/// 失敗を差し込んで大きいファイルを書き、結果を返す。 書き出し先が前のままで、一時ファイルが残らないことを確かめる。
fn export_failing(
    label: &str,
    existed: bool,
    fs_ops: &TestFs,
) -> Result<(), WavExportError<&'static str>> {
    let (dir, dest) = dir_for("wav-w10", existed);
    let samples = big_samples();
    let result = export(fs_ops, &dest, &big_spec(), WavSamples::Int(&samples));
    assert_as_before(label, existed, &dir, &dest);
    result
}

#[test]
fn w10_failures_before_the_rename_are_write_errors() {
    // 成功するときの `write` の回数を数え、最後の書き込みの番号にする
    let counting = TestFs::default();
    let (_dir, dest) = dir_with_old("wav-count");
    let samples = big_samples();
    let result = export(&counting, &dest, &big_spec(), WavSamples::Int(&samples));
    assert!(result.is_ok(), "{result:?}");
    let last = counting.writes();
    assert!(last >= 2, "最初と最後の書き込みが別になる: {last}");

    for existed in [true, false] {
        let cases = [
            (
                "作成",
                TestFs {
                    create_error: Some(io::ErrorKind::PermissionDenied),
                    ..TestFs::default()
                },
                io::ErrorKind::PermissionDenied,
            ),
            (
                "最初の write",
                TestFs {
                    fail_write_number: Some(1),
                    ..TestFs::default()
                },
                io::ErrorKind::StorageFull,
            ),
            (
                "最後の write",
                TestFs {
                    fail_write_number: Some(last),
                    ..TestFs::default()
                },
                io::ErrorKind::StorageFull,
            ),
            (
                "flush",
                TestFs {
                    flush_error: true,
                    ..TestFs::default()
                },
                io::ErrorKind::StorageFull,
            ),
            (
                "同期",
                TestFs {
                    sync_error: true,
                    ..TestFs::default()
                },
                io::ErrorKind::StorageFull,
            ),
        ];
        for (label, fs_ops, kind) in cases {
            let result = export_failing(label, existed, &fs_ops);
            assert!(
                matches!(&result, Err(WavExportError::Write(e)) if e.kind() == kind),
                "{label} (existed {existed}): {result:?}"
            );
            assert!(
                !fs_ops.calls().contains(&"rename"),
                "{label} (existed {existed}): 置き換えない"
            );
        }
    }
}

#[test]
fn w10_a_failing_rename_is_a_replace_error_whatever_its_kind() {
    for existed in [true, false] {
        for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::StorageFull] {
            let fs_ops = TestFs {
                rename_error: Some(kind),
                ..TestFs::default()
            };
            let result = export_failing("リネーム", existed, &fs_ops);
            assert!(
                matches!(&result, Err(WavExportError::Replace(e)) if e.kind() == kind),
                "{kind:?}: {result:?}"
            );
            assert_eq!(fs_ops.calls().last(), Some(&"remove"), "{kind:?}: 消す");
        }
    }
}

#[test]
fn w10_stopping_in_the_middle_of_the_body_returns_the_given_value() {
    for existed in [true, false] {
        let (dir, dest) = dir_for("wav-stop-body", existed);
        let fs_ops = TestFs::default();
        let samples = big_samples();
        let asked = Cell::new(false);
        let result = export_wav(
            &fs_ops,
            &dest,
            &spec(WavFormat::Int16, 1, 80000),
            |writer| {
                writer.write(WavSamples::Int(&samples))?;
                Err(WavBodyError::Stopped("cancelled in body"))
            },
            || {
                asked.set(true);
                Ok(())
            },
            &no_leftover,
        );
        assert!(
            matches!(result, Err(WavExportError::Stopped("cancelled in body"))),
            "{result:?}"
        );
        assert!(!asked.get(), "before_replace は呼ばない");
        assert!(fs_ops.writes() >= 1, "途中まで書いている");
        // 開いたファイルを閉じてから消す
        let calls = fs_ops.calls();
        assert_eq!(calls[calls.len().saturating_sub(2)..], ["close", "remove"]);
        assert_as_before("body でやめる", existed, &dir, &dest);
    }
}

#[test]
fn w10_stopping_before_the_replace_returns_the_given_value() {
    for existed in [true, false] {
        let (dir, dest) = dir_for("wav-stop-replace", existed);
        let fs_ops = TestFs::default();
        let result = export_wav(
            &fs_ops,
            &dest,
            &spec(WavFormat::Int16, 1, 1),
            |writer| {
                writer.write(WavSamples::Int(&[5]))?;
                Ok(())
            },
            || Err("cancelled before replace"),
            &no_leftover,
        );
        assert!(
            matches!(
                result,
                Err(WavExportError::Stopped("cancelled before replace"))
            ),
            "{result:?}"
        );
        let calls = fs_ops.calls();
        assert_eq!(calls[calls.len().saturating_sub(2)..], ["sync", "remove"]);
        assert_as_before("before_replace でやめる", existed, &dir, &dest);
    }
}

#[test]
fn w10_a_panic_in_the_body_reaches_the_caller_and_leaves_nothing() {
    for existed in [true, false] {
        let (dir, dest) = dir_for("wav-panic-body", existed);
        let fs_ops = TestFs::default();
        let samples = big_samples();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            export_wav::<&str>(
                &fs_ops,
                &dest,
                &big_spec(),
                |writer| {
                    writer.write(WavSamples::Int(&samples))?;
                    panic!("boom in body");
                },
                || Ok(()),
                &no_leftover,
            )
        }));
        assert!(outcome.is_err(), "panic が伝わる: {outcome:?}");
        if let Err(payload) = outcome {
            assert_eq!(panic_text(payload.as_ref()), "boom in body");
        }
        let calls = fs_ops.calls();
        assert_eq!(calls[calls.len().saturating_sub(2)..], ["close", "remove"]);
        assert_as_before("body の panic", existed, &dir, &dest);
    }
}

#[test]
fn w10_a_panic_before_the_replace_reaches_the_caller_and_leaves_nothing() {
    for existed in [true, false] {
        let (dir, dest) = dir_for("wav-panic-replace", existed);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            export_wav::<&str>(
                &RealFileOps,
                &dest,
                &spec(WavFormat::Int16, 1, 1),
                |writer| {
                    writer.write(WavSamples::Int(&[5]))?;
                    Ok(())
                },
                || panic!("boom before replace"),
                &no_leftover,
            )
        }));
        assert!(outcome.is_err(), "panic が伝わる: {outcome:?}");
        if let Err(payload) = outcome {
            assert_eq!(panic_text(payload.as_ref()), "boom before replace");
        }
        assert_as_before("before_replace の panic", existed, &dir, &dest);
    }
}

// ---- フレームの数 ----

#[test]
fn a_different_number_of_frames_is_an_error_and_leaves_nothing() {
    for given in [2u64, 4] {
        let (dir, dest) = dir_with_old("wav-frames");
        let samples = vec![0i32; given as usize * 2];
        let asked = Cell::new(false);
        let result: Result<(), WavExportError<&str>> = export_wav(
            &RealFileOps,
            &dest,
            &spec(WavFormat::Int16, 2, 3),
            |writer| {
                writer.write(WavSamples::Int(&samples))?;
                Ok(())
            },
            || {
                asked.set(true);
                Ok(())
            },
            &no_leftover,
        );
        assert!(
            matches!(
                result,
                Err(WavExportError::FrameCount { expected: 3, actual }) if actual == given
            ),
            "{given}: {result:?}"
        );
        assert!(!asked.get(), "before_replace は呼ばない");
        assert_untouched("フレームの数", &dir, &dest);
    }
}

// ---- 一時ファイルの名前 ----

#[test]
fn a_taken_temporary_name_is_skipped_and_the_existing_file_is_kept() {
    // 16 回目の候補で作れる (境界) 場合を含む
    for occupied in [1usize, 15] {
        let (dir, dest) = dir_with_old("wav-taken");
        let fs_ops = TestFs {
            occupied_creates: occupied,
            ..TestFs::default()
        };
        let result = export(
            &fs_ops,
            &dest,
            &spec(WavFormat::Int16, 1, 1),
            WavSamples::Int(&[7]),
        );
        assert!(result.is_ok(), "{occupied}: {result:?}");
        let created = fs_ops.created();
        assert_eq!(created.len(), occupied + 1, "{occupied}");
        for path in &created[..occupied] {
            assert_eq!(
                fs::read(path).ok().as_deref(),
                Some(&b"someone else"[..]),
                "{occupied}: すでにあるファイルは変わらない"
            );
        }
        assert_eq!(names(dir.path()).len(), occupied + 1, "{occupied}");
        assert_eq!(fs::metadata(&dest).ok().map(|m| m.len()), Some(46));
        assert!(!fs_ops.calls().contains(&"remove"), "{occupied}: 消さない");
    }
}

#[test]
fn sixteen_taken_temporary_names_are_a_write_error() {
    let (dir, dest) = dir_with_old("wav-all-taken");
    let fs_ops = TestFs {
        occupied_creates: usize::MAX,
        ..TestFs::default()
    };
    let result = export(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    assert!(
        matches!(&result, Err(WavExportError::Write(e)) if e.kind() == io::ErrorKind::AlreadyExists),
        "{result:?}"
    );
    let mut created = fs_ops.created();
    assert_eq!(created.len(), 16);
    for path in &created {
        assert_eq!(path.parent(), Some(dir.path()), "同じフォルダ");
        assert_eq!(
            fs::read(path).ok().as_deref(),
            Some(&b"someone else"[..]),
            "すでにあるファイルは変わらない"
        );
    }
    created.sort();
    created.dedup();
    assert_eq!(created.len(), 16, "毎回、別の名前");
    assert_eq!(fs::read(&dest).ok().as_deref(), Some(OLD));
}

#[test]
fn a_destination_with_a_long_japanese_name_can_be_written() {
    let dir = TempDir::new("wav-long-name");
    // 250 文字 (NTFS の名前の上限 255 に近い)。 空白と日本語を含む
    let name = format!("{}.wav", "歌 ".repeat(123));
    assert_eq!(name.chars().count(), 250);
    let dest = dir.path().join(&name);
    let result = export(
        &RealFileOps,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(fs::metadata(&dest).ok().map(|m| m.len()), Some(46));
    assert_eq!(names(dir.path()), [name]);
}

// ---- 後始末の失敗 ----

#[test]
fn a_temporary_file_that_cannot_be_removed_is_reported_once() {
    let (_dir, dest) = dir_with_old("wav-leftover");
    let fs_ops = TestFs {
        remove_error: true,
        ..TestFs::default()
    };
    let reported = RefCell::new(Vec::new());
    let result = export_wav(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        |_| Err(WavBodyError::Stopped("stop")),
        || Ok(()),
        &|path, error| {
            reported
                .borrow_mut()
                .push((path.to_path_buf(), error.kind()));
        },
    );
    assert!(
        matches!(result, Err(WavExportError::Stopped("stop"))),
        "{result:?}"
    );
    let created = fs_ops.created();
    assert_eq!(created.len(), 1);
    assert_eq!(
        reported.into_inner(),
        [(created[0].clone(), io::ErrorKind::PermissionDenied)]
    );
}

#[test]
fn a_successful_export_neither_removes_nor_reports() {
    let (_dir, dest) = dir_with_old("wav-no-leftover");
    let fs_ops = TestFs {
        remove_error: true,
        ..TestFs::default()
    };
    let result = export(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(fs_ops.calls().last(), Some(&"rename"));
}

// ---- 一時ファイルを消す口 ----

/// 消す口に渡されたパス。 呼ばれた順を `fs_ops` の記録にも残す。
fn recording_remover<'a>(
    fs_ops: &'a TestFs,
    handed: &'a RefCell<Vec<PathBuf>>,
) -> impl Fn(&Path) + 'a {
    move |path: &Path| {
        fs_ops.record("remove_tmp");
        handed.borrow_mut().push(path.to_path_buf());
    }
}

/// 一時ファイルが消す口に 1 回だけ渡り、この関数自身は消さず、`out.wav` が変わらない。
#[track_caller]
fn assert_handed_over(
    context: &str,
    dir: &TempDir,
    dest: &Path,
    fs_ops: &TestFs,
    handed: &RefCell<Vec<PathBuf>>,
    previous_call: &str,
) {
    let created = fs_ops.created();
    assert_eq!(created.len(), 1, "{context}");
    assert_eq!(*handed.borrow(), created, "{context}: 1 回だけ渡す");
    let calls = fs_ops.calls();
    assert_eq!(
        calls[calls.len().saturating_sub(2)..],
        [previous_call, "remove_tmp"],
        "{context}"
    );
    assert!(!calls.contains(&"remove"), "{context}: 自分では消さない");
    assert!(created[0].exists(), "{context}: 一時ファイルが残る");
    assert_eq!(names(dir.path()).len(), 2, "{context}");
    assert_eq!(fs::read(dest).ok().as_deref(), Some(OLD), "{context}");
}

#[test]
fn stopping_before_the_replace_hands_the_temporary_file_to_the_remover() {
    let (dir, dest) = dir_with_old("wav-remover-stop");
    let fs_ops = TestFs::default();
    let handed = RefCell::new(Vec::new());
    let result = export_wav_with_remover(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        |writer| {
            writer.write(WavSamples::Int(&[5]))?;
            Ok(())
        },
        || Err("cancelled before replace"),
        &recording_remover(&fs_ops, &handed),
    );
    assert!(
        matches!(
            result,
            Err(WavExportError::Stopped("cancelled before replace"))
        ),
        "{result:?}"
    );
    assert_handed_over("置き換えの前", &dir, &dest, &fs_ops, &handed, "sync");
}

#[test]
fn a_failure_hands_the_closed_temporary_file_to_the_remover() {
    // body がやめる
    let (dir, dest) = dir_with_old("wav-remover-body");
    let fs_ops = TestFs::default();
    let handed = RefCell::new(Vec::new());
    let result = export_wav_with_remover(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        |_| Err(WavBodyError::Stopped("stop in body")),
        || Ok(()),
        &recording_remover(&fs_ops, &handed),
    );
    assert!(
        matches!(result, Err(WavExportError::Stopped("stop in body"))),
        "{result:?}"
    );
    assert_handed_over("body でやめる", &dir, &dest, &fs_ops, &handed, "close");

    // 書き込みの失敗
    let (dir, dest) = dir_with_old("wav-remover-write");
    let fs_ops = TestFs {
        fail_write_number: Some(1),
        ..TestFs::default()
    };
    let handed = RefCell::new(Vec::new());
    let samples = big_samples();
    let result: Result<(), WavExportError<&str>> = export_wav_with_remover(
        &fs_ops,
        &dest,
        &big_spec(),
        |writer| {
            writer.write(WavSamples::Int(&samples))?;
            Ok(())
        },
        || Ok(()),
        &recording_remover(&fs_ops, &handed),
    );
    assert!(
        matches!(result, Err(WavExportError::Write(_))),
        "{result:?}"
    );
    assert_handed_over("書き込みの失敗", &dir, &dest, &fs_ops, &handed, "close");

    // 置き換えの失敗
    let (dir, dest) = dir_with_old("wav-remover-rename");
    let fs_ops = TestFs {
        rename_error: Some(io::ErrorKind::PermissionDenied),
        ..TestFs::default()
    };
    let handed = RefCell::new(Vec::new());
    let result: Result<(), WavExportError<&str>> = export_wav_with_remover(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        |writer| {
            writer.write(WavSamples::Int(&[5]))?;
            Ok(())
        },
        || Ok(()),
        &recording_remover(&fs_ops, &handed),
    );
    assert!(
        matches!(result, Err(WavExportError::Replace(_))),
        "{result:?}"
    );
    assert_handed_over("置き換えの失敗", &dir, &dest, &fs_ops, &handed, "rename");
}

#[test]
fn a_panic_hands_the_closed_temporary_file_to_the_remover() {
    let (dir, dest) = dir_with_old("wav-remover-panic");
    let fs_ops = TestFs::default();
    let handed = RefCell::new(Vec::new());
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        export_wav_with_remover::<&str>(
            &fs_ops,
            &dest,
            &spec(WavFormat::Int16, 1, 1),
            |_| panic!("boom in body"),
            || Ok(()),
            &recording_remover(&fs_ops, &handed),
        )
    }));
    assert!(outcome.is_err(), "panic が伝わる: {outcome:?}");
    assert_handed_over("body の panic", &dir, &dest, &fs_ops, &handed, "close");
}

#[test]
fn a_successful_export_does_not_call_the_remover() {
    let (dir, dest) = dir_with_old("wav-remover-success");
    let fs_ops = TestFs::default();
    let handed = RefCell::new(Vec::new());
    let result: Result<(), WavExportError<&str>> = export_wav_with_remover(
        &fs_ops,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        |writer| {
            writer.write(WavSamples::Int(&[7]))?;
            Ok(())
        },
        || Ok(()),
        &recording_remover(&fs_ops, &handed),
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(*handed.borrow(), Vec::<PathBuf>::new());
    assert_eq!(fs_ops.calls().last(), Some(&"rename"));
    assert_eq!(names(dir.path()), ["out.wav"]);
    assert_eq!(fs::metadata(&dest).ok().map(|m| m.len()), Some(46));
}

// ---- 失敗を無視する body ----

#[test]
fn a_body_that_ignores_a_failed_write_still_gets_a_write_error() {
    // body が成功を返しても、やめても、最初の書き込みの失敗を返す
    for then_stop in [false, true] {
        let (dir, dest) = dir_with_old("wav-ignore");
        let fs_ops = TestFs {
            fail_write_number: Some(1),
            ..TestFs::default()
        };
        let samples = big_samples();
        let outcomes = RefCell::new(Vec::new());
        let result = export_wav(
            &fs_ops,
            &dest,
            &spec(WavFormat::Int16, 1, 80000),
            |writer| {
                for _ in 0..2 {
                    let written = writer.write(WavSamples::Int(&samples));
                    outcomes.borrow_mut().push(written.is_ok());
                }
                if then_stop {
                    Err(WavBodyError::Stopped("stop"))
                } else {
                    Ok(())
                }
            },
            || Ok(()),
            &no_leftover,
        );
        assert!(
            matches!(&result, Err(WavExportError::Write(e)) if e.kind() == io::ErrorKind::StorageFull),
            "{then_stop}: {result:?}"
        );
        assert_eq!(outcomes.into_inner(), [false, false], "{then_stop}");
        assert_eq!(fs_ops.writes(), 1, "{then_stop}: 失敗の後は書かない");
        assert_untouched("失敗を無視", &dir, &dest);
    }
}

// ---- 書き出し先のフォルダがない ----

#[test]
fn a_destination_in_a_missing_folder_is_a_write_error_of_not_found() {
    let dir = TempDir::new("wav-no-folder");
    let dest = dir.path().join("missing").join("out.wav");
    let result = export(
        &RealFileOps,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    assert!(
        matches!(&result, Err(WavExportError::Write(e)) if e.kind() == io::ErrorKind::NotFound),
        "{result:?}"
    );
    assert_eq!(
        names(dir.path()),
        Vec::<String>::new(),
        "フォルダもファイルも作らない"
    );
}

// ---- 置き換えられない書き出し先 ----

#[test]
fn a_folder_as_the_destination_is_a_replace_error() {
    let dir = TempDir::new("wav-folder");
    let dest = dir.path().join("out.wav");
    fs::create_dir(&dest).expect("作れる");
    fs::write(dest.join("keep.txt"), OLD).expect("書ける");
    let result = export(
        &RealFileOps,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    assert!(
        matches!(result, Err(WavExportError::Replace(_))),
        "{result:?}"
    );
    assert_eq!(names(dir.path()), ["out.wav"]);
    assert_eq!(names(&dest), ["keep.txt"]);
    assert_eq!(fs::read(dest.join("keep.txt")).ok().as_deref(), Some(OLD));
}

#[test]
fn an_empty_folder_as_the_destination_is_a_replace_error() {
    let dir = TempDir::new("wav-empty-folder");
    let dest = dir.path().join("out.wav");
    fs::create_dir(&dest).expect("作れる");
    let result = export(
        &RealFileOps,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    assert!(
        matches!(result, Err(WavExportError::Replace(_))),
        "{result:?}"
    );
    assert_eq!(names(dir.path()), ["out.wav"]);
    assert!(dest.is_dir(), "フォルダのまま");
    assert_eq!(names(&dest), Vec::<String>::new());
}

/// 読み取り専用にしたファイル。 `Drop` で元の属性に戻す (テストが失敗しても、一時フォルダを消せるようにする)。
#[cfg(windows)]
struct ReadOnly<'a> {
    path: &'a Path,
    original: fs::Permissions,
}

#[cfg(windows)]
impl<'a> ReadOnly<'a> {
    fn new(path: &'a Path) -> ReadOnly<'a> {
        let original = fs::metadata(path).expect("属性を読める").permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(path, read_only).expect("読み取り専用にできる");
        ReadOnly { path, original }
    }
}

#[cfg(windows)]
impl Drop for ReadOnly<'_> {
    fn drop(&mut self) {
        let _ = fs::set_permissions(self.path, self.original.clone());
    }
}

#[cfg(windows)]
#[test]
fn a_read_only_destination_is_a_replace_error() {
    let (dir, dest) = dir_with_old("wav-read-only");
    let held = ReadOnly::new(&dest);
    let result = export(
        &RealFileOps,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    assert!(
        matches!(result, Err(WavExportError::Replace(_))),
        "{result:?}"
    );
    assert!(
        fs::metadata(&dest).is_ok_and(|m| m.permissions().readonly()),
        "読み取り専用のまま"
    );
    assert_untouched("読み取り専用の書き出し先", &dir, &dest);
    drop(held);
}

#[cfg(windows)]
#[test]
fn a_destination_opened_without_sharing_is_a_replace_error() {
    use std::os::windows::fs::OpenOptionsExt;

    let (dir, dest) = dir_with_old("wav-in-use");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&dest)
        .expect("開ける");
    let result = export(
        &RealFileOps,
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        WavSamples::Int(&[7]),
    );
    drop(held);
    assert!(
        matches!(result, Err(WavExportError::Replace(_))),
        "{result:?}"
    );
    assert_untouched("使われている書き出し先", &dir, &dest);
}

// ---- 0 フレーム ----

#[test]
fn zero_frames_make_a_file_with_the_header_only() {
    let dir = TempDir::new("wav-zero");
    for (format, len) in [
        (WavFormat::Int16, 44u64),
        (WavFormat::Int24, 44),
        (WavFormat::Float32, 58),
    ] {
        for channels in [1u16, 2] {
            let dest = dir.path().join(format!("{format:?}-{channels}.wav"));
            let spec = spec(format, channels, 0);
            let result: Result<(), WavExportError<&str>> = export_wav(
                &RealFileOps,
                &dest,
                &spec,
                |_| Ok(()),
                || Ok(()),
                &no_leftover,
            );
            assert!(result.is_ok(), "{format:?} {channels}: {result:?}");
            assert_eq!(fs::metadata(&dest).ok().map(|m| m.len()), Some(len));
            assert_eq!(spec.file_size(), Some(len));
            let bytes = fs::read(&dest).unwrap_or_default();
            assert_eq!(bytes[bytes.len() - 4..], [0, 0, 0, 0], "data の大きさは 0");
        }
    }
}

// ---- 呼ぶ側の誤り ----

#[test]
fn misuse_of_the_writer_panics_and_leaves_nothing() {
    let cases: [(&str, WavFormat, u16, WavSamples<'_>, &str); 7] = [
        (
            "整数の形式に float",
            WavFormat::Int16,
            1,
            WavSamples::Float(&[0.0]),
            "形式",
        ),
        (
            "float の形式に整数",
            WavFormat::Float32,
            1,
            WavSamples::Int(&[0]),
            "形式",
        ),
        (
            "フレームの途中",
            WavFormat::Int16,
            2,
            WavSamples::Int(&[0, 0, 0]),
            "フレーム",
        ),
        (
            "16 bit の上",
            WavFormat::Int16,
            1,
            WavSamples::Int(&[32768]),
            "範囲",
        ),
        (
            "16 bit の下",
            WavFormat::Int16,
            1,
            WavSamples::Int(&[-32769]),
            "範囲",
        ),
        (
            "24 bit の上",
            WavFormat::Int24,
            1,
            WavSamples::Int(&[8388608]),
            "範囲",
        ),
        (
            "24 bit の下",
            WavFormat::Int24,
            1,
            WavSamples::Int(&[-8388609]),
            "範囲",
        ),
    ];
    for (label, format, channels, samples, message) in cases {
        let (dir, dest) = dir_with_old("wav-misuse");
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            export(&RealFileOps, &dest, &spec(format, channels, 1), samples)
        }));
        assert!(outcome.is_err(), "{label}: panic する: {outcome:?}");
        if let Err(payload) = outcome {
            let text = panic_text(payload.as_ref());
            assert!(text.contains(message), "{label}: {text}");
        }
        assert_untouched(label, &dir, &dest);
    }
}
