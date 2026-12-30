//! 使用中の音源のファイルの一覧。 書き出し先が、登録している音源か、読み込みの途中か読み込みを待つファイルかを
//! 調べる。
//! `Session` (UI スレッド) とジョブが共有する。
//!
//! ネットワークの場所は応答が遅いか、返らないことがある。 そのため、UI スレッドは絶対パスの比較
//! (`is_same_place`) だけを行う。 場所の正規化は、ジョブ (`check_unused`・`lock_unless_used`) が別のスレッドで
//! 行い、応答を待たずにやめられる。 一覧のロックを持ったまま、正規化などのファイル操作をしない。 ロックを持った
//! まま置き換える理由は `docs/thoughts/2026-12-24-export-dest-in-use.md`。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use vox_io::FileOps;

use crate::place_query::{PlaceQueries, QueryError, QueryKind};

#[derive(Default)]
struct List {
    /// 登録簿のすべての音源の場所 (参照切れと、「元に戻す」で戻る音源を含む) と、読み込み・再リンクに成功した
    /// ファイルの場所。
    registered: Vec<PathBuf>,
    /// 読み込みの途中と、読み込みを待つ (`SourceFileHold`) ファイル。 `(印の番号, 場所)`。
    reading: Vec<(u64, PathBuf)>,
    next_guard: u64,
    /// 一覧を変えるたびに増える番号。
    revision: u64,
}

/// 使用中の音源のファイルの一覧。 複製は同じ一覧を指す。
#[derive(Clone, Default)]
pub(crate) struct FilesInUse {
    list: Arc<Mutex<List>>,
}

/// 読み込みの途中か、読み込みを待つ (`SourceFileHold`) ファイルの印。 生きている間、ファイルは使用中で、捨てると
/// 一覧から外れる。
pub(crate) struct ReadingGuard {
    files: FilesInUse,
    number: u64,
}

impl Drop for ReadingGuard {
    fn drop(&mut self) {
        let mut list = self.files.list();
        list.reading.retain(|(number, _)| *number != self.number);
        list.revision += 1;
    }
}

/// 読み込みを待つファイルを、書き出し先に選べないようにする印 (`Session::hold_source_file`)。 生きている間、
/// ファイルは使用中で、捨てると外れる。
#[must_use = "捨てると、ファイルはすぐに使用中でなくなる"]
pub struct SourceFileHold {
    pub(crate) _reading: ReadingGuard,
}

/// 一覧を変えられない間の印。 持っている間、`reading` と `set_registered` は待つ。
///
/// これを持つスレッドで、`ReadingGuard` を捨てたり、`reading`・`set_registered`・`is_same_place`・
/// `check_unused`・`lock_unless_used` を呼んだりすると、自分のロックを待って止まる。
pub(crate) struct FilesInUseLock<'a> {
    _list: MutexGuard<'a, List>,
}

/// 一覧のロックを返せない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LockRefusal {
    /// 使用中のファイルである。
    InUse,
    /// 調べている途中で中止した。
    Cancelled,
    /// 調べられなかった (問い合わせのスレッドを作れないか、panic した)。
    Failed,
}

/// 使用中かを調べる問い合わせの出し方。
pub(crate) struct Lookup {
    pub(crate) fs: Arc<dyn FileOps>,
    pub(crate) queries: PlaceQueries,
    pub(crate) kind: QueryKind,
    /// 中止の旗。 問い合わせのスレッドと共有し、真なら、結果を待つのをやめ、続きの場所も調べない。
    pub(crate) cancel: Arc<AtomicBool>,
}

impl FilesInUse {
    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// `path` を、読み込みの途中か読み込みを待つファイルとして一覧に加える。
    pub(crate) fn reading(&self, path: &Path) -> ReadingGuard {
        let mut list = self.list();
        let number = list.next_guard;
        list.next_guard += 1;
        list.reading.push((number, path.to_path_buf()));
        list.revision += 1;
        ReadingGuard {
            files: self.clone(),
            number,
        }
    }

    /// `path` が読み込みの途中か読み込みを待つファイルか。 ファイル操作はしない。
    pub(crate) fn is_being_read(&self, path: &Path) -> bool {
        let key = key_text(&absolute_place(path));
        self.list()
            .reading
            .iter()
            .any(|(_, reading)| key_text(&absolute_place(reading)) == key)
    }

    /// 登録している音源の場所を、`paths` に入れ替える。
    pub(crate) fn set_registered(&self, paths: Vec<PathBuf>) {
        let mut list = self.list();
        list.registered = paths;
        list.revision += 1;
    }

    /// その時点の、番号と、一覧のすべての場所。
    fn snapshot(&self) -> (u64, Vec<PathBuf>) {
        let list = self.list();
        let paths = list
            .registered
            .iter()
            .chain(list.reading.iter().map(|(_, path)| path))
            .cloned()
            .collect();
        (list.revision, paths)
    }

    /// `dest` が、使用中のファイルか `also` のどれかと、絶対パスで同じ場所か。 大文字と小文字、`..`、`\\?\` の
    /// 有無の違いは同じとする。 ファイルシステムに問い合わせないので、UI スレッドから呼べる。 リンクをたどらないと
    /// 分からない同じファイルは、`check_unused` と `lock_unless_used` が調べる。
    pub(crate) fn is_same_place(&self, dest: &Path, also: &[PathBuf]) -> bool {
        let (_, paths) = self.snapshot();
        let dest_key = key_text(&absolute_place(dest));
        also.iter()
            .chain(&paths)
            .any(|path| key_text(&absolute_place(path)) == dest_key)
    }

    /// `dest` が、使用中のファイルとも `also` のどれとも違うかを、今の一覧で 1 回だけ調べる。 調べる間に一覧が
    /// 変わっても、調べ直さない (置き換えの直前の `lock_unless_used` が調べ直す)。
    pub(crate) fn check_unused(
        &self,
        dest: &Path,
        also: &[PathBuf],
        lookup: &Lookup,
    ) -> Result<(), LockRefusal> {
        self.compare(dest, also, lookup).map(|_| ())
    }

    /// `dest` が、使用中のファイルとも `also` のどれとも違えば、一覧のロックを返す。 場所の正規化はロックの外の
    /// 別のスレッドで行い、その間に一覧が変わったら調べ直す。 `lookup.cancel` が真になれば、応答を待たずにやめる。
    pub(crate) fn lock_unless_used(
        &self,
        dest: &Path,
        also: &[PathBuf],
        lookup: &Lookup,
    ) -> Result<FilesInUseLock<'_>, LockRefusal> {
        loop {
            let revision = self.compare(dest, also, lookup)?;
            let list = self.list();
            if list.revision == revision {
                return Ok(FilesInUseLock { _list: list });
            }
        }
    }

    /// 今の一覧と `also` を、`dest` と比べる。 使っていなければ、比べた一覧の番号を返す。 比べるのは別のスレッドで
    /// 行う。 そのスレッドは一覧に触れないので、置き去りになっても、読み込みと次の書き出しを止めない。
    fn compare(&self, dest: &Path, also: &[PathBuf], lookup: &Lookup) -> Result<u64, LockRefusal> {
        let (revision, mut paths) = self.snapshot();
        paths.splice(0..0, also.iter().cloned());
        let (fs, cancel) = (Arc::clone(&lookup.fs), Arc::clone(&lookup.cancel));
        let dest = dest.to_path_buf();
        let used = lookup.queries.ask(lookup.kind, &lookup.cancel, move || {
            is_one_of(fs.as_ref(), &dest, &paths, &cancel)
        });
        match used {
            Ok(Some(false)) => Ok(revision),
            Ok(Some(true)) => Err(LockRefusal::InUse),
            Ok(None) | Err(QueryError::Cancelled) => Err(LockRefusal::Cancelled),
            Err(QueryError::Failed | QueryError::TimedOut) => Err(LockRefusal::Failed),
        }
    }

    /// 一覧のロックを誰かが持っているか (テスト用)。
    #[cfg(test)]
    pub(crate) fn is_locked(&self) -> bool {
        matches!(
            self.list.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }
}

/// `dest` が `paths` のどれかと同じファイルか。 `cancel` が真になって途中でやめたら `None`。
fn is_one_of(
    fs: &dyn FileOps,
    dest: &Path,
    paths: &[PathBuf],
    cancel: &AtomicBool,
) -> Option<bool> {
    // 書き出し先の鍵も、調べ直すたびに作り直す (ファイルやフォルダができると、鍵が増える)
    let dest_keys = file_keys(fs, dest, cancel)?;
    for path in paths {
        if share_a_key(&file_keys(fs, path, cancel)?, &dest_keys) {
            return Some(true);
        }
    }
    Some(false)
}

/// 絶対パス。 作れない場所 (空のパス) は、そのまま使う。 ファイルシステムには問い合わせない。
fn absolute_place(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// 場所を比べるための鍵の組。 どれか 1 つでも同じなら、同じファイルとする。
///
/// ファイルやフォルダの有無が変わっても比べられるように、次を並べる: 絶対パス、ファイルがあれば正規化した場所、
/// 親のフォルダがあれば、親を正規化して名前をつないだ場所。
///
/// 正規化の問い合わせの前に毎回 `cancel` を見て、真ならやめて `None` を返す。
fn file_keys(fs: &dyn FileOps, path: &Path, cancel: &AtomicBool) -> Option<Vec<String>> {
    let absolute = absolute_place(path);
    // 外の `None` はやめたこと、内の `None` は正規化できないこと
    let resolve =
        |place: &Path| (!cancel.load(Ordering::SeqCst)).then(|| fs.canonicalize(place).ok());
    let resolved = resolve(&absolute)?;
    let in_resolved_folder = match absolute.parent().zip(absolute.file_name()) {
        Some((folder, name)) => resolve(folder)?.map(|folder| folder.join(name)),
        None => None,
    };
    Some(
        [Some(absolute), resolved, in_resolved_folder]
            .into_iter()
            .flatten()
            .map(|form| key_text(&form))
            .collect(),
    )
}

/// 小文字にして、`\\?\` の付いた書き方と付かない書き方を同じにする (`canonicalize` の結果には付く)。
fn key_text(path: &Path) -> String {
    let text = path.to_string_lossy().to_lowercase();
    if let Some(share) = text.strip_prefix(r"\\?\unc\") {
        format!(r"\\{share}")
    } else if let Some(local) = text.strip_prefix(r"\\?\") {
        local.to_string()
    } else {
        text
    }
}

/// 2 つの鍵の組に、同じ鍵があるか。
fn share_a_key(a: &[String], b: &[String]) -> bool {
    a.iter().any(|key| b.contains(key))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use crossbeam_channel::bounded;
    use vox_io::{RealFileOps, Stage};

    use super::*;
    use crate::project_tests::f030::{F, name_of, saved_f_and_g};
    use crate::project_tests::{Rig, RigOptions, missing_project, rewrite_json};
    use crate::test_doubles::project_fs::{Op, ScriptFs};
    use crate::test_support::{
        TempDir, WAIT_LIMIT, junction, l1_wav, panicking_hook, stopping_hook, wait_idle,
    };
    use crate::{SessionEvent, TrackRole};
    use vox_testkit::wav_pcm16;

    /// 「ロックを持っている間は戻らない」ことを確かめるときに待つ時間。
    const BLOCKED_FOR: Duration = Duration::from_millis(200);

    /// `fs` に問い合わせ、`cancel` で中止する出し方。
    fn lookup(fs: Arc<dyn FileOps>, cancel: &Arc<AtomicBool>) -> Lookup {
        Lookup {
            fs,
            queries: PlaceQueries::default(),
            kind: QueryKind::LastCheck,
            cancel: Arc::clone(cancel),
        }
    }

    /// 実ファイルに問い合わせ、中止しない出し方。
    fn real_lookup() -> Lookup {
        lookup(Arc::new(RealFileOps), &Arc::default())
    }

    /// 問い合わせる場所を受け取る処理。
    type PathHook = Box<dyn FnMut(&Path) + Send>;

    /// 正規化の問い合わせのたびに、処理を差し込むファイル操作。
    struct HookFs(Mutex<PathHook>);

    impl HookFs {
        fn new(hook: impl FnMut(&Path) + Send + 'static) -> Arc<HookFs> {
            Arc::new(HookFs(Mutex::new(Box::new(hook))))
        }
    }

    impl FileOps for HookFs {
        fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
            (self.0.lock().unwrap())(path);
            RealFileOps.canonicalize(path)
        }
    }

    /// `HookFs` を通して調べ、ロックを返すか、返せない理由を返す。 1 つ目のファイル `at` の正規化で、`then` を
    /// 1 回だけ行う。
    fn refusal_with(
        files: &FilesInUse,
        dest: &Path,
        at: &Path,
        then: impl FnOnce() + Send + 'static,
    ) -> Option<LockRefusal> {
        let at = at.to_path_buf();
        let mut then = Some(then);
        let watched = files.clone();
        let fs = HookFs::new(move |path| {
            assert!(!watched.is_locked(), "場所の正規化の間は、ロックを持たない");
            if path == at
                && let Some(then) = then.take()
            {
                then();
            }
        });
        files
            .lock_unless_used(dest, &[], &lookup(fs, &Arc::default()))
            .err()
    }

    /// ロックを返せない理由。 返せるなら `None`。
    fn refusal(files: &FilesInUse, dest: &Path, also: &[PathBuf]) -> Option<LockRefusal> {
        files.lock_unless_used(dest, also, &real_lookup()).err()
    }

    /// `path` が使用中のファイルか。
    fn contains(files: &FilesInUse, path: &Path) -> bool {
        refusal(files, path, &[]).is_some()
    }

    fn in_use(rig: &Rig, path: &Path) -> bool {
        contains(rig.session.files_in_use(), path)
    }

    /// 2 つの場所が、同じファイルとして比べられるか。
    fn is_same_file(a: &Path, b: &Path) -> bool {
        let keys = |path| file_keys(&RealFileOps, path, &AtomicBool::new(false));
        share_a_key(&keys(a).unwrap(), &keys(b).unwrap())
    }

    /// `a.wav` と中身の違う WAV。
    fn other_wav() -> Vec<u8> {
        wav_pcm16(1, 44100, &[0, 16384, -32768, 32766])
    }

    /// 開くジョブが終わり、差し替えを保留しているところまで進める。
    fn wait_staged(rig: &mut Rig) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !rig.session.has_pending_replacement() {
            rig.session.poll();
            assert!(Instant::now() < deadline, "開くジョブが終わらない");
            std::thread::yield_now();
        }
    }

    /// 2 つの音源 (`a.wav`、`b.wav`) を持つプロジェクトを保存する。 `(プロジェクト, a のパス, b のパス)`。
    fn two_source_project(writer: &mut Rig) -> (PathBuf, PathBuf, PathBuf) {
        let (a, _) = writer.add_file("a.wav", &l1_wav());
        let (b, _) = writer.add_file("b.wav", &other_wav());
        writer.save(&writer.dir("two"));
        (writer.dir("two.voxproj"), a, b)
    }

    // ---- 一覧の比べ方 ----

    #[test]
    fn a_verbatim_network_place_is_spelled_the_plain_way() {
        assert_eq!(
            key_text(Path::new(r"\\?\UNC\Server\Share\A.wav")),
            r"\\server\share\a.wav"
        );
    }

    #[test]
    fn the_same_file_is_found_by_other_spellings() {
        let tmp = TempDir::new("in-use-spellings");
        // `a.wav` はファイルがある場合、`c.wav` はファイルがない場合
        tmp.write("a.wav", b"a");
        tmp.write("b.wav", b"b");
        std::fs::create_dir_all(tmp.path().join("sub")).unwrap();

        for name in ["a.wav", "c.wav"] {
            let base = tmp.path().join(name);
            let upper = tmp.path().join(name.to_uppercase());
            let detour = tmp.path().join("sub").join("..").join(name);
            assert!(is_same_file(&base, &upper), "{name}: 大文字と小文字");
            assert!(is_same_file(&base, &detour), "{name}: `..` を通る書き方");
            let verbatim = PathBuf::from(format!(r"\\?\{}", base.display()));
            assert!(
                is_same_file(&base, &verbatim),
                "{name}: `\\\\?\\` の付いた書き方"
            );
            assert!(
                !is_same_file(&base, &tmp.path().join("b.wav")),
                "{name}: 別のファイル"
            );
        }
    }

    #[test]
    fn the_registered_files_and_the_extra_files_are_in_use() {
        let tmp = TempDir::new("in-use-extra");
        let registered = tmp.write("a.wav", b"a");
        let extra = tmp.write("e.wav", b"e");
        let free = tmp.path().join("out.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![registered.clone()]);
        let also = [extra.clone()];

        assert_eq!(
            refusal(&files, &tmp.path().join("A.WAV"), &also),
            Some(LockRefusal::InUse)
        );
        assert_eq!(
            refusal(&files, &tmp.path().join("E.WAV"), &also),
            Some(LockRefusal::InUse)
        );
        assert_eq!(refusal(&files, &free, &also), None);
        // 一覧を替えると、前の場所は外れる
        files.set_registered(vec![free.clone()]);
        assert!(!contains(&files, &registered));
        assert!(contains(&files, &free));
    }

    #[test]
    fn a_place_that_is_not_absolute_does_not_panic() {
        let tmp = TempDir::new("in-use-relative");
        let files = FilesInUse::default();
        files.set_registered(vec![PathBuf::new(), PathBuf::from("rel\\missing.wav")]);

        assert!(!contains(&files, &tmp.path().join("out.wav")));
        assert!(contains(&files, Path::new("rel\\missing.wav")));
    }

    #[test]
    fn reading_files_are_in_use_until_the_guard_is_dropped() {
        let tmp = TempDir::new("in-use-reading");
        let path = tmp.write("a.wav", b"a");
        let files = FilesInUse::default();
        let first = files.reading(&path);
        let second = files.reading(&path);
        assert!(contains(&files, &path), "読み込みの途中");

        drop(first);
        assert!(contains(&files, &path), "もう 1 つが読み込みの途中");
        drop(second);
        assert!(!contains(&files, &path), "どちらも終わった");
    }

    #[test]
    fn f223_a_file_is_being_read_only_while_a_reading_guard_of_it_lives() {
        let files = FilesInUse::default();
        let path = Path::new("C:\\u\\a.wav");
        files.set_registered(vec![PathBuf::from("C:\\u\\b.wav")]);
        assert!(!files.is_being_read(path), "読み始める前");

        let guard = files.reading(path);

        assert!(files.is_being_read(Path::new("c:\\U\\x\\..\\A.WAV")));
        assert!(files.is_being_read(Path::new("\\\\?\\C:\\u\\a.wav")));
        assert!(
            !files.is_being_read(Path::new("C:\\u\\b.wav")),
            "登録しているだけ"
        );
        drop(guard);
        assert!(!files.is_being_read(path), "捨てた後");
    }

    #[test]
    fn the_lock_blocks_new_readers() {
        let tmp = TempDir::new("in-use-lock");
        let dest = tmp.path().join("out.wav");
        let files = FilesInUse::default();
        let lock = files.lock_unless_used(&dest, &[], &real_lookup());
        assert!(lock.is_ok(), "使っていないファイルはロックできる");

        let (read_tx, read_rx) = bounded(1);
        let (set_tx, set_rx) = bounded(1);
        let reader = {
            let files = files.clone();
            let dest = dest.clone();
            std::thread::spawn(move || {
                let guard = files.reading(&dest);
                let _ = read_tx.send(());
                drop(guard);
            })
        };
        let setter = {
            let files = files.clone();
            std::thread::spawn(move || {
                files.set_registered(Vec::new());
                let _ = set_tx.send(());
            })
        };

        assert!(read_rx.recv_timeout(BLOCKED_FOR).is_err(), "読み込みは待つ");
        assert!(
            set_rx.recv_timeout(BLOCKED_FOR).is_err(),
            "登録の写しは待つ"
        );
        drop(lock);
        assert!(read_rx.recv_timeout(WAIT_LIMIT).is_ok(), "読み込みが進む");
        assert!(set_rx.recv_timeout(WAIT_LIMIT).is_ok(), "登録の写しが進む");
        reader.join().unwrap();
        setter.join().unwrap();
    }

    #[test]
    fn a_reader_that_starts_while_comparing_is_found_and_no_lock_is_held_then() {
        let tmp = TempDir::new("in-use-recheck");
        let dest = tmp.path().join("out.wav");
        let other = tmp.path().join("other.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![other.clone()]);
        let added = Arc::new(Mutex::new(None));
        let (kept, reader, read) = (Arc::clone(&added), files.clone(), dest.clone());

        // 一覧の場所を比べている間に、書き出し先の読み込みが始まる
        let refused = refusal_with(&files, &dest, &other, move || {
            *kept.lock().unwrap() = Some(reader.reading(&read));
        });

        assert!(
            added.lock().unwrap().is_some(),
            "比べている間に読み込みが始まった"
        );
        assert_eq!(
            refused,
            Some(LockRefusal::InUse),
            "調べ直して、使用中と分かる"
        );
    }

    #[test]
    fn a_file_created_while_comparing_is_still_found() {
        let tmp = TempDir::new("in-use-created");
        let dest = tmp.path().join("out.wav");
        let other = tmp.path().join("other.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![other.clone()]);
        let added = Arc::new(Mutex::new(None));
        let (kept, reader, read) = (Arc::clone(&added), files.clone(), dest.clone());

        // 書き出し先の鍵を作った後で、そのファイルが作られて、読み込みが始まる
        let refused = refusal_with(&files, &dest, &other, move || {
            std::fs::write(&read, b"a").unwrap();
            *kept.lock().unwrap() = Some(reader.reading(&read));
        });

        assert!(
            added.lock().unwrap().is_some(),
            "比べている間に読み込みが始まった"
        );
        assert_eq!(
            refused,
            Some(LockRefusal::InUse),
            "できたばかりのファイルも、使用中と分かる"
        );
    }

    #[test]
    fn a_link_to_a_file_is_the_same_file() {
        let tmp = TempDir::new("in-use-file-link");
        let target = tmp.write("a.wav", b"a");
        std::fs::create_dir_all(tmp.path().join("other")).unwrap();
        let link = tmp.path().join("other").join("link.wav");
        match std::os::windows::fs::symlink_file(&target, &link) {
            Ok(()) => {}
            // ファイルのシンボリックリンクは、開発者モードでない一般のユーザーには作れない
            // (ERROR_PRIVILEGE_NOT_HELD)。 その環境では確かめられないので、ここで終える
            Err(error) if error.raw_os_error() == Some(1314) => return,
            Err(error) => panic!("リンクを作れない: {error}"),
        }
        let files = FilesInUse::default();
        files.set_registered(vec![target]);

        assert!(contains(&files, &link), "リンクの指す先が使用中");
    }

    #[test]
    fn a_folder_spelled_another_way_is_found_without_the_file() {
        let tmp = TempDir::new("in-use-junction");
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link");
        junction(&link, &real);
        let files = FilesInUse::default();

        // `a.wav` はない (参照切れの音源の元の場所)
        files.set_registered(vec![real.join("a.wav")]);
        assert!(
            contains(&files, &link.join("A.WAV")),
            "ジャンクションを通る場所"
        );
        assert!(!contains(&files, &link.join("b.wav")), "別の名前");
        files.set_registered(vec![link.join("a.wav")]);
        assert!(contains(&files, &real.join("a.wav")), "実体の場所");
    }

    #[test]
    fn the_keys_of_the_destination_are_made_again_when_checking_again() {
        let tmp = TempDir::new("in-use-remake");
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link");
        let dest = link.join("out.wav");
        let other = tmp.path().join("other.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![other.clone()]);
        let added = Arc::new(Mutex::new(None));
        let (kept, reader) = (Arc::clone(&added), files.clone());

        // 書き出し先の鍵を作った後で、そのフォルダがジャンクションとしてでき、実体の場所の読み込みが始まる
        let refused = refusal_with(&files, &dest, &other, move || {
            junction(&link, &real);
            *kept.lock().unwrap() = Some(reader.reading(&real.join("out.wav")));
        });

        assert!(
            added.lock().unwrap().is_some(),
            "比べている間に読み込みが始まった"
        );
        assert_eq!(
            refused,
            Some(LockRefusal::InUse),
            "書き出し先の鍵を作り直して、使用中と分かる"
        );
    }

    #[test]
    fn another_file_starting_while_comparing_only_causes_a_recheck() {
        let tmp = TempDir::new("in-use-unrelated");
        let dest = tmp.path().join("out.wav");
        let first = tmp.path().join("a.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![first.clone()]);
        let added = Arc::new(Mutex::new(None));
        let (kept, reader) = (Arc::clone(&added), files.clone());
        let unrelated = tmp.path().join("b.wav");

        let refused = refusal_with(&files, &dest, &first, move || {
            *kept.lock().unwrap() = Some(reader.reading(&unrelated));
        });

        assert!(
            added.lock().unwrap().is_some(),
            "比べている間に読み込みが始まった"
        );
        assert_eq!(refused, None, "調べ直して、ロックを返す");
    }

    #[test]
    fn a_cancel_is_checked_for_every_file() {
        let tmp = TempDir::new("in-use-cancel");
        let folder = tmp.path().to_path_buf();
        let dest = folder.join("out.wav");
        let first = folder.join("a.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![first.clone(), folder.join("b.wav")]);
        let cancel = Arc::new(AtomicBool::new(false));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let fs = {
            let (cancel, asked, first) = (Arc::clone(&cancel), Arc::clone(&asked), first.clone());
            HookFs::new(move |path| {
                asked.lock().unwrap().push(path.to_path_buf());
                // 1 つ目の音源を調べている間に中止する
                if path == first {
                    cancel.store(true, Ordering::SeqCst);
                }
            })
        };

        let refused = files
            .lock_unless_used(&dest, &[], &lookup(fs.clone(), &cancel))
            .err();

        assert_eq!(refused, Some(LockRefusal::Cancelled));
        // 置き去りにした問い合わせが終わってから確かめる
        wait_until_alone(&fs);
        assert_eq!(
            *asked.lock().unwrap(),
            vec![dest.clone(), folder, first.clone()],
            "中止の後は、同じ音源のフォルダも、次の音源も調べない"
        );
        // 一覧のほかのファイルを調べる前にも確かめる
        files.set_registered(Vec::new());
        asked.lock().unwrap().clear();
        let refused = files
            .lock_unless_used(&dest, &[first], &lookup(fs.clone(), &cancel))
            .err();
        assert_eq!(refused, Some(LockRefusal::Cancelled));
        assert_eq!(asked.lock().unwrap().len(), 0, "何も調べない");
    }

    /// `fs` を持つのがテストだけになる (問い合わせのスレッドが終わる) まで待つ。
    fn wait_until_alone(fs: &Arc<HookFs>) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while Arc::strong_count(fs) > 1 {
            assert!(Instant::now() < deadline, "問い合わせが終わらない");
            std::thread::yield_now();
        }
    }

    #[test]
    fn s5_the_same_place_is_told_from_the_absolute_paths_alone() {
        let tmp = TempDir::new("in-use-same-place");
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link");
        junction(&link, &real);
        let registered = real.join("a.wav");
        std::fs::write(&registered, b"a").unwrap();
        let reading = tmp.path().join("r.wav");
        let extra = tmp.path().join("e.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![registered.clone()]);
        let _guard = files.reading(&reading);
        let also = [extra.clone()];
        let verbatim = PathBuf::from(format!(r"\\?\{}", registered.display()));

        for (what, dest) in [
            ("登録した場所", registered.clone()),
            ("大文字", real.join("A.WAV")),
            (
                "`..` を通る書き方",
                real.join("..").join("real").join("a.wav"),
            ),
            ("`\\\\?\\` の付いた書き方", verbatim),
            ("読み込みの途中", reading.clone()),
            ("内容の音源", extra.clone()),
        ] {
            assert!(files.is_same_place(&dest, &also), "{what}");
        }
        assert!(
            !files.is_same_place(&tmp.path().join("out.wav"), &also),
            "別の場所"
        );
        // リンクをたどらないと分からない場所は、ここでは同じとしない
        assert!(
            !files.is_same_place(&link.join("a.wav"), &also),
            "ジャンクションを通る場所"
        );
        assert!(contains(&files, &link.join("a.wav")), "前提: 同じファイル");
    }

    #[test]
    fn one_check_does_not_check_again_when_the_list_changes() {
        let tmp = TempDir::new("in-use-once");
        let dest = tmp.path().join("out.wav");
        let other = tmp.path().join("other.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![other.clone()]);
        let added = Arc::new(Mutex::new(None));
        let fs = {
            let (added, reader, read) = (Arc::clone(&added), files.clone(), dest.clone());
            let other = other.clone();
            HookFs::new(move |path| {
                let mut added = added.lock().unwrap();
                if path == other && added.is_none() {
                    *added = Some(reader.reading(&read));
                }
            })
        };
        let cancel = Arc::default();

        let first = files.check_unused(&dest, &[], &lookup(fs.clone(), &cancel));

        assert_eq!(first, Ok(()), "調べ始めた時点の一覧で調べる");
        assert!(!files.is_locked(), "ロックを返さない");
        assert_eq!(
            files.check_unused(&dest, &[], &lookup(fs, &cancel)),
            Err(LockRefusal::InUse),
            "次の確認は、今の一覧で調べる"
        );
    }

    #[test]
    fn s10_a_check_that_cannot_ask_is_reported_as_failed() {
        let tmp = TempDir::new("in-use-failed");
        let dest = tmp.path().join("out.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![tmp.path().join("other.wav")]);

        let cannot_start = Lookup {
            queries: PlaceQueries::failing(Some(QueryKind::LastCheck)),
            ..real_lookup()
        };
        assert_eq!(
            files.check_unused(&dest, &[], &cannot_start),
            Err(LockRefusal::Failed)
        );
        assert_eq!(
            files.lock_unless_used(&dest, &[], &cannot_start).err(),
            Some(LockRefusal::Failed)
        );
        let panics = || lookup(HookFs::new(|_| panic!("panic (テスト)")), &Arc::default());
        assert_eq!(
            files.check_unused(&dest, &[], &panics()),
            Err(LockRefusal::Failed)
        );
        assert_eq!(
            files.lock_unless_used(&dest, &[], &panics()).err(),
            Some(LockRefusal::Failed)
        );
    }

    // ---- セッションとジョブ ----

    #[test]
    fn the_list_follows_the_registry() {
        let mut writer = Rig::new();
        let (a_path, hash) = missing_project(&mut writer);
        std::fs::remove_file(&a_path).unwrap();
        let project = writer.dir("m.voxproj");

        // 読み込みの完了
        let mut rig = Rig::new();
        let (loaded, _) = rig.add_file("loaded.wav", &other_wav());
        assert!(in_use(&rig, &loaded), "読み込んだ音源");
        // 追加を「元に戻す」しても、登録に残る
        assert!(rig.session.undo());
        assert_eq!(rig.track_count(), 0);
        assert!(in_use(&rig, &loaded), "元に戻した音源");

        // 開く (参照切れの音源の元の場所も含む)
        rig.open(&project);
        assert!(!in_use(&rig, &loaded), "差し替える前の音源");
        assert!(in_use(&rig, &a_path), "参照切れの元の場所");

        // 再リンク
        let copy = rig.tmp.write("other/copy.wav", &l1_wav());
        assert!(rig.session.start_relink(hash, copy.clone()).is_some());
        wait_idle(&mut rig.session);
        assert!(in_use(&rig, &copy), "再リンクした新しい場所");
        assert!(!in_use(&rig, &a_path), "古い場所");

        // 新規
        assert!(rig.session.new_project());
        assert!(!in_use(&rig, &copy));

        // 「音声を読み込む」で参照切れが解けた場合
        rig.open(&project);
        let again = rig.tmp.write("other/again.wav", &l1_wav());
        rig.session.start_load(TrackRole::CoverVocal, again.clone());
        wait_idle(&mut rig.session);
        assert!(in_use(&rig, &again), "読み込みで解けた新しい場所");
        assert!(!in_use(&rig, &a_path), "読み込みで解けた古い場所");
    }

    #[test]
    fn a_second_file_with_the_same_content_stays_in_use() {
        let mut rig = Rig::new();
        let (first, _) = rig.add_file("a.wav", &l1_wav());
        let (second, _) = rig.add_file("same.wav", &l1_wav());
        assert!(in_use(&rig, &first), "最初の場所");
        assert!(in_use(&rig, &second), "中身が同じ別のファイル");
        assert!(rig.session.undo());
        assert!(in_use(&rig, &second), "追加を元に戻した後");

        assert!(rig.session.new_project());
        assert!(!in_use(&rig, &first), "差し替えた後");
        assert!(!in_use(&rig, &second), "差し替えた後");
    }

    #[test]
    fn a_relink_that_finishes_after_the_source_was_found_stays_in_use() {
        let mut writer = Rig::new();
        let (a_path, hash) = missing_project(&mut writer);
        std::fs::remove_file(&a_path).unwrap();
        // 開くジョブ (0 番目) は止めず、再リンクのジョブ (1 番目) だけを止める
        let (inner, handles) = stopping_hook(Stage::Hash, 0.0);
        let mut rig = Rig::with(RigOptions {
            hook: Some(crate::test_support::only_for_job(1, inner)),
            ..RigOptions::default()
        });
        rig.open(&writer.dir("m.voxproj"));
        let relinked = rig.tmp.write("other/relinked.wav", &l1_wav());
        let loaded = rig.tmp.write("other/loaded.wav", &l1_wav());
        assert!(rig.session.start_relink(hash, relinked.clone()).is_some());
        let handle = handles.lock().unwrap()[0].clone();
        handle.wait_arrived();
        // 再リンクの途中で、「音声を読み込む」が参照切れを解く
        rig.session
            .start_load(TrackRole::CoverVocal, loaded.clone());
        rig.wait_loads();
        assert_eq!(rig.session.missing_source(&hash), None, "前提: 解けた");

        handle.release();
        wait_idle(&mut rig.session);

        assert!(in_use(&rig, &relinked), "後から終わった再リンクのファイル");
        assert!(in_use(&rig, &loaded), "参照切れを解いたファイル");
        assert!(!in_use(&rig, &a_path), "参照切れだった古い場所");
    }

    #[test]
    fn the_sources_are_in_use_as_soon_as_the_project_is_read() {
        let (writer, project) = saved_f_and_g();
        let source = writer.tmp.path().join("f030.wav");
        let fs = ScriptFs::new();
        let mut rig = Rig::with(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        // 解析結果のファイルは、`project.json` を読んだ後で読む
        let stop = fs.stop(Op::OpenRead, &name_of(F));
        rig.start_open(&project);
        stop.wait_arrived();

        assert!(in_use(&rig, &source), "解析結果を読んでいる間");
        stop.release();
        rig.wait_open();
    }

    #[test]
    fn a_loading_file_is_in_use() {
        // 成功、失敗 (デコードできない)、キャンセル
        for (name, bytes, cancel) in [
            ("ok.wav", l1_wav(), false),
            ("broken.wav", b"not audio".to_vec(), false),
            ("cancel.wav", l1_wav(), true),
        ] {
            let (hook, handles) = stopping_hook(Stage::Hash, 0.0);
            let mut rig = Rig::with(RigOptions {
                hook: Some(hook),
                ..RigOptions::default()
            });
            let path = rig.tmp.write(name, &bytes);
            let id = rig.session.start_load(TrackRole::CoverVocal, path.clone());
            let handle = handles.lock().unwrap()[0].clone();
            handle.wait_arrived();
            assert!(in_use(&rig, &path), "{name}: 読み込みの途中");
            if cancel {
                rig.session.cancel_job(id);
            }
            handle.release();
            assert!(in_use(&rig, &path), "{name}: 結果を受け取る前");

            wait_idle(&mut rig.session);
            assert_eq!(
                in_use(&rig, &path),
                name == "ok.wav",
                "{name}: 結果を受け取った後"
            );
        }
    }

    #[test]
    fn a_load_that_panics_or_cannot_start_leaves_the_list() {
        let (hook, armed) = panicking_hook(false);
        let mut rig = Rig::with(RigOptions {
            hook: Some(hook),
            ..RigOptions::default()
        });
        armed.store(true, std::sync::atomic::Ordering::SeqCst);
        let path = rig.tmp.write("p.wav", &l1_wav());
        rig.session.start_load(TrackRole::CoverVocal, path.clone());
        assert!(in_use(&rig, &path), "結果を受け取る前");
        wait_idle(&mut rig.session);
        assert!(!in_use(&rig, &path), "panic の後");

        rig.session.job_host().fail_next_spawn();
        rig.session.start_load(TrackRole::CoverVocal, path.clone());
        assert!(in_use(&rig, &path), "結果を受け取る前");
        wait_idle(&mut rig.session);
        assert!(!in_use(&rig, &path), "スレッドを作れなかった後");
    }

    #[test]
    fn a_relinking_file_is_in_use() {
        let mut writer = Rig::new();
        let (a_path, hash) = missing_project(&mut writer);
        std::fs::remove_file(&a_path).unwrap();
        let project = writer.dir("m.voxproj");

        // 失敗 (内容が違う) と、キャンセル
        for (name, bytes, cancel) in [
            ("mismatch.wav", other_wav(), false),
            ("cancel.wav", l1_wav(), true),
        ] {
            // 開くジョブ (0 番目) は止めず、再リンクのジョブ (1 番目) だけを止める
            let (inner, handles) = stopping_hook(Stage::Hash, 0.0);
            let mut rig = Rig::with(RigOptions {
                hook: Some(crate::test_support::only_for_job(1, inner)),
                ..RigOptions::default()
            });
            rig.open(&project);
            let path = rig.tmp.write(name, &bytes);
            let id = rig
                .session
                .start_relink(hash, path.clone())
                .expect("再リンクを始められる");
            let handle = handles.lock().unwrap()[0].clone();
            handle.wait_arrived();
            assert!(in_use(&rig, &path), "{name}: 再リンクの途中");
            if cancel {
                rig.session.cancel_job(id);
            }
            handle.release();
            assert!(in_use(&rig, &path), "{name}: 結果を受け取る前");

            wait_idle(&mut rig.session);
            assert!(!in_use(&rig, &path), "{name}: 結果を受け取った後");
            assert!(in_use(&rig, &a_path), "{name}: 参照切れの元の場所は残る");
        }
    }

    #[test]
    fn a_staged_project_keeps_its_files_in_use() {
        let mut writer = Rig::new();
        let (project, a, b) = two_source_project(&mut writer);
        let fs = ScriptFs::new();
        let mut rig = Rig::with(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        let stop = fs.stop(Op::OpenRead, "a.wav");
        rig.session.hold_replacement(true);
        rig.start_open(&project);
        stop.wait_arrived();
        assert!(in_use(&rig, &a), "読んでいる音源");
        assert!(in_use(&rig, &b), "まだ読んでいない音源");

        stop.release();
        wait_staged(&mut rig);
        assert!(rig.session.jobs().is_empty());
        assert!(in_use(&rig, &a), "差し替えを待つ間");
        assert!(in_use(&rig, &b), "差し替えを待つ間");

        rig.session.hold_replacement(false);
        let events = rig.wait_open();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::ProjectOpened { .. }))
        );
        assert!(in_use(&rig, &a), "差し替えた後");
        assert!(in_use(&rig, &b), "差し替えた後");

        assert!(rig.session.new_project());
        assert!(!in_use(&rig, &a));
        assert!(!in_use(&rig, &b));
    }

    #[test]
    fn a_dropped_replacement_and_a_cancelled_open_leave_the_list() {
        let mut writer = Rig::new();
        let (project, a, b) = two_source_project(&mut writer);

        // 差し替えの取りやめ
        let mut rig = Rig::new();
        rig.session.hold_replacement(true);
        rig.start_open(&project);
        wait_staged(&mut rig);
        assert!(in_use(&rig, &a));
        rig.session.discard_pending_replacement();
        assert!(!in_use(&rig, &a), "取りやめた後");
        assert!(!in_use(&rig, &b), "取りやめた後");

        // 差し替えを待つ間に閉じる
        rig.start_open(&project);
        wait_staged(&mut rig);
        assert!(in_use(&rig, &a));
        rig.session.cancel_all_and_wait();
        assert!(!in_use(&rig, &a), "閉じた後");

        // 読み取りの途中のキャンセル
        let fs = ScriptFs::new();
        let mut rig = Rig::with(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        let stop = fs.stop(Op::OpenRead, "a.wav");
        let id = rig.start_open(&project);
        stop.wait_arrived();
        assert!(in_use(&rig, &b));
        rig.session.cancel_job(id);
        stop.release();
        rig.wait_open();
        assert!(!in_use(&rig, &a), "キャンセルの後");
        assert!(!in_use(&rig, &b), "キャンセルの後");
    }

    #[test]
    fn a_source_with_a_relative_place_is_listed_without_a_panic() {
        let mut writer = Rig::new();
        writer.add_file("a.wav", &l1_wav());
        writer.save(&writer.dir("rel"));
        let project = writer.dir("rel.voxproj");
        rewrite_json(&project, "project.json", |json| {
            json["sources"][0]["path"] = "gone\\a.wav".into();
        });
        let mut rig = Rig::new();

        rig.open(&project);

        assert_eq!(rig.track_count(), 1);
        assert!(in_use(&rig, Path::new("gone\\a.wav")));
        assert!(!in_use(&rig, &rig.dir("out.wav")));
    }
}
