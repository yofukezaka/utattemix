//! 使用中の音源のファイルの一覧。 書き出し先が、登録している音源か、読み込みの途中のファイルかを調べる。
//! `Session` (UI スレッド) とジョブが共有する。
//!
//! 一覧のロックを持ったまま、場所の正規化などのファイル操作をしない。 UI スレッドが、ネットワークの場所の
//! 遅い応答を待たないようにするためである。 ロックを持ったまま置き換える理由は
//! `docs/thoughts/2026-12-24-export-dest-in-use.md`。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
struct List {
    /// 登録簿のすべての音源の場所 (参照切れと、「元に戻す」で戻る音源を含む) と、読み込み・再リンクに成功した
    /// ファイルの場所。
    registered: Vec<PathBuf>,
    /// 読み込みの途中のファイル。 `(印の番号, 場所)`。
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

/// 読み込みの途中である印。 生きている間、ファイルは使用中で、捨てると一覧から外れる。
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

/// 一覧を変えられない間の印。 持っている間、`reading` と `set_registered` は待つ。
///
/// これを持つスレッドで、`ReadingGuard` を捨てたり、`reading`・`set_registered`・`lock_unless_used` を
/// 呼んだりすると、自分のロックを待って止まる。
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "書き出しのジョブ (Task 4) が置き換えの間持つ")
)]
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
}

impl FilesInUse {
    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// `path` の読み込みの始まりを一覧に加える。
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

    /// 登録している音源の場所を、`paths` に入れ替える。
    pub(crate) fn set_registered(&self, paths: Vec<PathBuf>) {
        let mut list = self.list();
        list.registered = paths;
        list.revision += 1;
    }

    /// `dest` が、使用中のファイルと同じか。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "書き出しの開始 (Task 4) が調べる")
    )]
    pub(crate) fn contains(&self, dest: &Path) -> bool {
        self.lock_unless_used(dest, &[], &|| false).is_err()
    }

    /// `dest` が、使用中のファイルとも `also` のどれとも違えば、一覧のロックを返す。 場所の正規化はロックの外で
    /// 行い、その間に一覧が変わったら調べ直す。 ネットワークの場所は応答が遅いことがあるので、`cancelled` を
    /// ファイル 1 つを調べるごとに見て、真ならやめる。
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "書き出しのジョブ (Task 4) が置き換えの直前に調べる"
        )
    )]
    pub(crate) fn lock_unless_used(
        &self,
        dest: &Path,
        also: &[PathBuf],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<FilesInUseLock<'_>, LockRefusal> {
        self.lock_unless_used_keyed(dest, also, cancelled, file_keys)
    }

    /// `lock_unless_used` の本体。 `key_of` は、比べるための鍵を場所から作る。
    fn lock_unless_used_keyed(
        &self,
        dest: &Path,
        also: &[PathBuf],
        cancelled: &dyn Fn() -> bool,
        mut keys_of: impl FnMut(&Path) -> Vec<String>,
    ) -> Result<FilesInUseLock<'_>, LockRefusal> {
        loop {
            let (revision, paths) = {
                let list = self.list();
                let paths: Vec<PathBuf> = list
                    .registered
                    .iter()
                    .chain(list.reading.iter().map(|(_, path)| path))
                    .cloned()
                    .collect();
                (list.revision, paths)
            };
            // 書き出し先の鍵も、調べ直すたびに作り直す (ファイルやフォルダができると、鍵が増える)
            let dest_keys = keys_of(dest);
            for path in also.iter().chain(&paths) {
                if cancelled() {
                    return Err(LockRefusal::Cancelled);
                }
                if share_a_key(&keys_of(path), &dest_keys) {
                    return Err(LockRefusal::InUse);
                }
            }
            let list = self.list();
            if list.revision == revision {
                return Ok(FilesInUseLock { _list: list });
            }
        }
    }
}

/// 2 つの場所が同じファイルか。 大文字と小文字の違いや、別の書き方のパスも同じとみなす。
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "使い手は書き出しのジョブ (Task 4) で決める")
)]
pub(crate) fn is_same_file(a: &Path, b: &Path) -> bool {
    share_a_key(&file_keys(a), &file_keys(b))
}

/// 場所を比べるための鍵の組。 どれか 1 つでも同じなら、同じファイルとする。
///
/// ファイルやフォルダの有無が変わっても比べられるように、次を並べる: 絶対パス、ファイルがあれば正規化した場所、
/// 親のフォルダがあれば、親を正規化して名前をつないだ場所。
fn file_keys(path: &Path) -> Vec<String> {
    // 絶対パスを作れない場所 (空のパス) は、そのまま使う
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let resolved = std::fs::canonicalize(&absolute).ok();
    let in_resolved_folder = absolute
        .parent()
        .zip(absolute.file_name())
        .and_then(|(folder, name)| Some(std::fs::canonicalize(folder).ok()?.join(name)));
    [Some(absolute), resolved, in_resolved_folder]
        .into_iter()
        .flatten()
        .map(|form| key_text(&form))
        .collect()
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
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    use crossbeam_channel::bounded;
    use vox_io::Stage;

    use super::*;
    use crate::project_test_support::{Op, ScriptFs};
    use crate::project_tests::f030::{F, name_of, saved_f_and_g};
    use crate::project_tests::{Rig, RigOptions, missing_project, rewrite_json};
    use crate::test_support::{
        TempDir, WAIT_LIMIT, l1_wav, panicking_hook, stopping_hook, wait_idle,
    };
    use crate::{SessionEvent, TrackRole};
    use vox_testkit::wav_pcm16;

    /// 「ロックを持っている間は戻らない」ことを確かめるときに待つ時間。
    const BLOCKED_FOR: Duration = Duration::from_millis(200);

    /// ロックを返せない理由。 返せるなら `None`。
    fn refusal(files: &FilesInUse, dest: &Path, also: &[PathBuf]) -> Option<LockRefusal> {
        files.lock_unless_used(dest, also, &|| false).err()
    }

    fn in_use(rig: &Rig, path: &Path) -> bool {
        rig.session.files_in_use().contains(path)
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

    /// `link` を、`target` のフォルダを指すジャンクションにする。 ジャンクションは、管理者でなくても作れる。
    fn junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .expect("mklink を実行できる");
        assert!(status.success(), "ジャンクションを作れる");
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
        assert!(!files.contains(&registered));
        assert!(files.contains(&free));
    }

    #[test]
    fn a_place_that_is_not_absolute_does_not_panic() {
        let tmp = TempDir::new("in-use-relative");
        let files = FilesInUse::default();
        files.set_registered(vec![PathBuf::new(), PathBuf::from("rel\\missing.wav")]);

        assert!(!files.contains(&tmp.path().join("out.wav")));
        assert!(files.contains(Path::new("rel\\missing.wav")));
    }

    #[test]
    fn reading_files_are_in_use_until_the_guard_is_dropped() {
        let tmp = TempDir::new("in-use-reading");
        let path = tmp.write("a.wav", b"a");
        let files = FilesInUse::default();
        let first = files.reading(&path);
        let second = files.reading(&path);
        assert!(files.contains(&path), "読み込みの途中");

        drop(first);
        assert!(files.contains(&path), "もう 1 つが読み込みの途中");
        drop(second);
        assert!(!files.contains(&path), "どちらも終わった");
    }

    #[test]
    fn the_lock_blocks_new_readers() {
        let tmp = TempDir::new("in-use-lock");
        let dest = tmp.path().join("out.wav");
        let files = FilesInUse::default();
        let lock = files.lock_unless_used(&dest, &[], &|| false);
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
        let files = FilesInUse::default();
        files.set_registered(vec![tmp.path().join("other.wav")]);
        let mut added = None;

        let lock = files.lock_unless_used_keyed(&dest, &[], &|| false, |path| {
            assert!(
                files.list.try_lock().is_ok(),
                "場所の正規化の間は、ロックを持たない"
            );
            // 一覧の場所を比べている間に、書き出し先の読み込みが始まる
            if path != dest && added.is_none() {
                added = Some(files.reading(&dest));
            }
            file_keys(path)
        });

        assert!(added.is_some(), "比べている間に読み込みが始まった");
        assert!(
            matches!(lock, Err(LockRefusal::InUse)),
            "調べ直して、使用中と分かる"
        );
    }

    #[test]
    fn a_file_created_while_comparing_is_still_found() {
        let tmp = TempDir::new("in-use-created");
        let dest = tmp.path().join("out.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![tmp.path().join("other.wav")]);
        let mut added = None;

        let lock = files.lock_unless_used_keyed(&dest, &[], &|| false, |path| {
            // 書き出し先の鍵を作った後で、そのファイルが作られて、読み込みが始まる
            if path != dest && added.is_none() {
                std::fs::write(&dest, b"a").unwrap();
                added = Some(files.reading(&dest));
            }
            file_keys(path)
        });

        assert!(added.is_some(), "比べている間に読み込みが始まった");
        assert!(
            matches!(lock, Err(LockRefusal::InUse)),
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

        assert!(files.contains(&link), "リンクの指す先が使用中");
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
            files.contains(&link.join("A.WAV")),
            "ジャンクションを通る場所"
        );
        assert!(!files.contains(&link.join("b.wav")), "別の名前");
        files.set_registered(vec![link.join("a.wav")]);
        assert!(files.contains(&real.join("a.wav")), "実体の場所");
    }

    #[test]
    fn the_keys_of_the_destination_are_made_again_when_checking_again() {
        let tmp = TempDir::new("in-use-remake");
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link");
        let dest = link.join("out.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![tmp.path().join("other.wav")]);
        let mut added = None;

        let lock = files.lock_unless_used_keyed(&dest, &[], &|| false, |path| {
            // 書き出し先の鍵を作った後で、そのフォルダがジャンクションとしてでき、実体の場所の読み込みが始まる
            if path != dest && added.is_none() {
                junction(&link, &real);
                added = Some(files.reading(&real.join("out.wav")));
            }
            file_keys(path)
        });

        assert!(added.is_some(), "比べている間に読み込みが始まった");
        assert!(
            matches!(lock, Err(LockRefusal::InUse)),
            "書き出し先の鍵を作り直して、使用中と分かる"
        );
    }

    #[test]
    fn another_file_starting_while_comparing_only_causes_a_recheck() {
        let tmp = TempDir::new("in-use-unrelated");
        let dest = tmp.path().join("out.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![tmp.path().join("a.wav")]);
        let mut added = None;

        let lock = files.lock_unless_used_keyed(&dest, &[], &|| false, |path| {
            if path != dest && added.is_none() {
                added = Some(files.reading(&tmp.path().join("b.wav")));
            }
            file_keys(path)
        });

        assert!(added.is_some(), "比べている間に読み込みが始まった");
        assert_eq!(lock.err(), None, "調べ直して、ロックを返す");
    }

    #[test]
    fn a_cancel_is_checked_for_every_file() {
        let tmp = TempDir::new("in-use-cancel");
        let dest = tmp.path().join("out.wav");
        let first = tmp.path().join("a.wav");
        let files = FilesInUse::default();
        files.set_registered(vec![first.clone(), tmp.path().join("b.wav")]);
        let cancelled = Cell::new(false);
        let mut compared = Vec::new();

        let lock = files.lock_unless_used_keyed(&dest, &[], &|| cancelled.get(), |path| {
            // 1 つ目の音源を調べている間に中止する
            if path != dest {
                compared.push(path.to_path_buf());
                cancelled.set(true);
            }
            file_keys(path)
        });

        assert_eq!(lock.err(), Some(LockRefusal::Cancelled));
        assert_eq!(compared, vec![first.clone()], "次の音源は調べない");
        // 一覧のほかのファイルを調べる前にも確かめる
        files.set_registered(Vec::new());
        let lock = files.lock_unless_used(&dest, &[first], &|| true);
        assert_eq!(lock.err(), Some(LockRefusal::Cancelled));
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
