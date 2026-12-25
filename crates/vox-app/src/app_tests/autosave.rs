//! 自動保存と復旧の画面のテスト (feature doc f007 の `## テスト` のうち、ステータス表示・提案のダイアログ・
//! 「エラー」ウィンドウ・ウィンドウを閉じる操作を読む U1・U2・A6〜A12・A14・A16〜A19・A21〜A25・A30・A32・A34・A36〜A40・
//! A42・A43・A46・A47)。
//!
//! 期待値は feature doc の表の literal。 時刻は `FakeClock` にテストから整数のナノ秒で与える (「N 秒」は単調な時刻で、
//! 壁時計は別に書かない限り同じ値)。 止める・失敗させる偽のファイル操作は `AutoFs` (自動保存のフォルダ) と
//! `ScriptFs` (ソースの読み取り) で差し込み、同期は `StopHandle` (チャンネルと条件変数) と、状態の変化を待つ
//! `poll` と描画で取る (待ちの上限は止まったテストを失敗させるためだけに使い、正しさのために sleep しない)。
//! 「残ったセッション」は、別のセッションで自動保存して、`session.lock` を閉じたまま残したもの。

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::os::windows::fs::OpenOptionsExt;

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, ViewportCommand};
use vox_core::test_estimator::GatedVocalAligner;
use vox_core::{
    AlignmentPeak, AlignmentSearch, AnalysisFrames, AutosaveFs, AutosaveSession, BeatResolution,
    Cents, Clock, Command, FrameClass, JobKind, LockHandle, Note, NoteId, Phrase, RealAutosaveFs,
    TimeSignature, TrackId, VocalAnalysis,
};

use super::audio::NO_COVER_VOCAL_NOTICE;
use super::calibrate::assert_layout_settled;
use super::edit_during_save::{Entrance, saved_scene};
use super::guide::two_note_wav;
use super::panes::set_switch_view;
use super::project::{
    CONFIRM, LOST_HISTORY, Op as SrcOp, ScriptFs, StopSignal, UNSAVED, accepts_close, edit_project,
    json_field, make_project, newer_version_message, poll_until, set_value,
};
use super::*;
use crate::auto_correction::TimingStrength;
use crate::local_offset::LocalOffset;
use crate::startup;
use vox_testkit::wav_f32;

/// 自分のセッションのフォルダ名に入るプロセス ID。
const PID: u32 = 4242;
/// 残ったセッションを作ったプロセス ID。
const OTHER_PID: u32 = 7;

/// 提案のダイアログの 1 行目。
const QUESTION: &str =
    "前回、Utattemix が正常に終了しなかったため、自動保存した作業が残っています。復旧しますか?";
/// 復旧するセッションの `project.json` を読めないときの、「エラー」ウィンドウの文。
const BROKEN: &str = "自動保存した作業を復旧できませんでした。自動保存のデータが壊れています。";

/// 秒をナノ秒にする。
fn s(seconds: u64) -> u64 {
    seconds * 1_000_000_000
}

/// ミリ秒をナノ秒にする。
fn ms(milliseconds: u64) -> u64 {
    milliseconds * 1_000_000
}

// ---- 偽の時刻と時差 ----

/// テストから与える時刻。 単調な時刻と壁時計の時刻を別々に動かせる。
struct FakeClock {
    monotonic: AtomicU64,
    wall: Mutex<i128>,
}

impl FakeClock {
    fn new(wall_ns: i128) -> Arc<FakeClock> {
        Arc::new(FakeClock {
            monotonic: AtomicU64::new(0),
            wall: Mutex::new(wall_ns),
        })
    }

    /// 単調な時刻と壁時計の時刻を同じ値にする。
    fn set(&self, ns: u64) {
        self.set_both(ns, i128::from(ns));
    }

    fn set_both(&self, monotonic_ns: u64, wall_ns: i128) {
        self.monotonic.store(monotonic_ns, Ordering::SeqCst);
        *self.wall.lock().unwrap() = wall_ns;
    }
}

impl Clock for FakeClock {
    fn monotonic_ns(&self) -> u64 {
        self.monotonic.load(Ordering::SeqCst)
    }

    fn wall_ns(&self) -> i128 {
        *self.wall.lock().unwrap()
    }
}

/// テストから与える時差 (秒)。
struct FixedOffset(i32);

impl LocalOffset for FixedOffset {
    fn offset_seconds(&self) -> i32 {
        self.0
    }
}

// ---- 偽の自動保存のファイル操作 ----

/// 差し替えられる自動保存のファイル操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AOp {
    CreateDirAll,
    CreateDir,
    CreateLock,
    WriteFile,
    /// 書き込んだ一時ファイルをディスクに書き出す。
    SyncFile,
    RemoveFile,
}

/// 操作を記録し、指定した操作を失敗させる・止める偽のファイル操作。 規則のない操作は実ファイルに委ねる。
/// 規則のファイル名 `pattern` は、空なら任意のパスに合う。
struct AutoFs {
    calls: Mutex<Vec<(AOp, PathBuf)>>,
    failing: Mutex<Vec<(AOp, &'static str)>>,
    stops: Mutex<Vec<(AOp, &'static str, Arc<StopSignal>)>>,
}

impl AutoFs {
    fn new() -> Arc<AutoFs> {
        Arc::new(AutoFs {
            calls: Mutex::new(Vec::new()),
            failing: Mutex::new(Vec::new()),
            stops: Mutex::new(Vec::new()),
        })
    }

    /// `op` で `pattern` に合うパスの操作を、`allow` を呼ぶまで失敗させる。
    fn fail(&self, op: AOp, pattern: &'static str) {
        self.failing.lock().unwrap().push((op, pattern));
    }

    /// 失敗させる規則をすべて外す。
    fn allow(&self) {
        self.failing.lock().unwrap().clear();
    }

    /// `op` で `pattern` に合うパスの最初の操作を、テストが再開させるまで止める。
    fn stop(&self, op: AOp, pattern: &'static str) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.stops.lock().unwrap().push((op, pattern, signal));
        handle
    }

    /// `op` を呼んだ順に、パスのファイル名 (フォルダ名)。
    fn names(&self, op: AOp) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(called, _)| *called == op)
            .map(|(_, path)| name_of(path))
            .collect()
    }

    fn apply(&self, op: AOp, path: &Path) -> io::Result<()> {
        self.calls.lock().unwrap().push((op, path.to_path_buf()));
        let name = name_of(path);
        let matches =
            |rule_op: AOp, pattern: &str| rule_op == op && (pattern.is_empty() || pattern == name);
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

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl AutosaveFs for AutoFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.apply(AOp::CreateDirAll, path)?;
        RealAutosaveFs.create_dir_all(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        self.apply(AOp::CreateDir, path)?;
        RealAutosaveFs.create_dir(path)
    }

    fn create_lock(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
        self.apply(AOp::CreateLock, path)?;
        RealAutosaveFs.create_lock(path)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.apply(AOp::WriteFile, path)?;
        RealAutosaveFs.write_file(path, bytes)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.apply(AOp::SyncFile, path)?;
        RealAutosaveFs.sync_file(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.apply(AOp::RemoveFile, path)?;
        RealAutosaveFs.remove_file(path)
    }
}

// ---- 残ったセッションを作る ----

/// 残ったセッションの内容。 `start_ms` と `pid` がフォルダ名 `<start_ms>-<pid>` になる。
#[derive(Clone)]
struct Spec {
    start_ms: u64,
    pid: u32,
    saved_at: i64,
    project_path: Option<PathBuf>,
    /// トラックの数 (1 か 2。 `sine.wav`、`sine2.wav` の順に読み込む)。
    tracks: usize,
    /// 音量の変更 (トラックの識別子, dB)。
    volumes: Vec<(u32, f64)>,
    /// トラック 1 の解析結果の音符 (1 個ずつのフレーズ)。 空なら解析結果を持たせない。
    notes: Vec<Note>,
}

impl Spec {
    /// トラック 2 つと音量の変更 2 回の、一度も保存していないセッション。
    fn new(start_ms: u64, saved_at: i64) -> Spec {
        Spec {
            start_ms,
            pid: OTHER_PID,
            saved_at,
            project_path: None,
            tracks: 2,
            volumes: vec![(1, -3.0), (2, -6.0)],
            notes: Vec::new(),
        }
    }

    fn path(mut self, project_path: PathBuf) -> Spec {
        self.project_path = Some(project_path);
        self
    }
}

/// `path` を JSON の文字列にする。
fn json_path(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\"))
}

/// 別のセッションで `spec` の内容を自動保存し、`session.lock` を閉じたまま残す (異常終了を模す)。
/// `session.json` は、`project_path` と `saved_at` を `spec` の値にした 1 行の JSON に書き換える。
/// 残したセッションのフォルダを返す。
fn make_leftover(tmp: &TempDir, root: &Path, spec: &Spec) -> PathBuf {
    // 解析のフレームはキャッシュに置かれるので、解析結果を持たせるときは、復旧する側と同じキャッシュを使う
    let (mut session, clock) =
        start_leftover(tmp, root, spec, !spec.notes.is_empty(), |_config| {});
    for name in ["sine.wav", "sine2.wav"].iter().take(spec.tracks) {
        let path = tmp.write(name, &l1_wav());
        session.start_load(TrackRole::CoverVocal, path);
        poll_until(&mut session, |session| !session.has_running_jobs());
    }
    if !spec.notes.is_empty() {
        // 復旧の読み込みは、解析のフレームのサンプルレートが音源 (L1 の 44100 Hz) と違うと解析結果を捨てる
        let frames = session.insert_analysis_frames(
            AnalysisFrames::new(
                44100,
                220,
                1,
                vec![None],
                vec![None],
                vec![0.5],
                vec![-30.0],
                vec![FrameClass::Silence],
            )
            .expect("列の長さがそろっている"),
        );
        let phrases = spec
            .notes
            .iter()
            .map(|note| Arc::new(Phrase::new(vec![note.clone()]).expect("音符 1 個のフレーズ")))
            .collect();
        let analysis = VocalAnalysis {
            frames,
            phrases,
            next_note_id: NoteId(100),
        };
        let document = session
            .document()
            .with_track_analysis(TrackId(1), Some(analysis))
            .expect("トラック 1 がある");
        session.push_version_for_test(document);
    }
    for &(track, db) in &spec.volumes {
        session.apply(Command::SetVolume {
            track: TrackId(u64::from(track)),
            db,
        });
    }
    leave_leftover(session, &clock, spec)
}

/// 残ったセッションを作る側のセッションを、自動保存を組み込んで起動する。 `shares_cache` が真なら、解析のフレームを
/// 復旧する側と同じキャッシュに置く。 `configure` は、設定を足す。
fn start_leftover(
    tmp: &TempDir,
    root: &Path,
    spec: &Spec,
    shares_cache: bool,
    configure: impl FnOnce(&mut SessionConfig),
) -> (Session, Arc<FakeClock>) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let cache_dir = if shares_cache {
        tmp.cache_dir()
    } else {
        tmp.path().join(format!("leftover-cache-{n}"))
    };
    let mut config = SessionConfig {
        cache_dir,
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir: tmp.path().join(format!("leftover-settings-{n}")),
        auto_analyze: false,
        ..SessionConfig::default()
    };
    configure(&mut config);
    let mut session = Session::new(config);
    let clock = FakeClock::new(i128::from(spec.start_ms) * 1_000_000);
    session.attach_autosave(AutosaveSession::start(
        root.to_path_buf(),
        Arc::clone(&clock) as Arc<dyn Clock>,
        Arc::new(RealAutosaveFs),
        spec.pid,
    ));
    (session, clock)
}

/// 今の内容を自動保存してから、`session.lock` を閉じたまま残し、`session.json` を `spec` の値にする。
/// 残したセッションのフォルダを返す。
fn leave_leftover(mut session: Session, clock: &FakeClock, spec: &Spec) -> PathBuf {
    clock.set_both(s(60), i128::from(spec.saved_at) * 1_000_000_000);
    session.autosave_tick();
    poll_until(&mut session, |session| !session.autosave_in_flight());
    assert_eq!(session.autosave_count(), 1, "残ったセッションを作れる");
    let folder = session.autosave_folder().expect("セッションのフォルダ");
    drop(session);
    let project_path = spec
        .project_path
        .as_deref()
        .map_or_else(|| "null".to_string(), json_path);
    std::fs::write(
        folder.join("session.json"),
        format!(
            "{{\"project_path\": {project_path}, \"saved_at\": {}}}",
            spec.saved_at
        ),
    )
    .unwrap();
    folder
}

/// フォルダの直下のファイルの全バイト (`session.lock` を除く)。
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| name_of(path) != "session.lock")
        .map(|path| (name_of(&path), std::fs::read(&path).unwrap()))
        .collect()
}

/// `session.lock` を排他で開けるか (開けるなら、どのプロセスも開いていない)。
pub(super) fn lock_is_free(path: &Path) -> bool {
    std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(path)
        .is_ok()
}

// ---- 画面の準備 ----

/// 起動の前の準備 (一時フォルダと自動保存のフォルダを受け取る)。
type Prepare = Box<dyn FnOnce(&TempDir, &Path)>;

/// 準備で残したフォルダ (またはファイル) と、そのときの全バイト。
type Prepared = Arc<Mutex<Vec<(PathBuf, BTreeMap<String, Vec<u8>>)>>>;

/// 起動の設定。
struct Opts {
    wall_ns: i128,
    offset: i32,
    /// 自動保存のフォルダ (絶対パス)。 なければ一時フォルダの下の `sub`。
    root: Option<PathBuf>,
    sub: &'static str,
    fs: Arc<AutoFs>,
    source_fs: Option<Arc<ScriptFs>>,
    /// 起動の前に、一時フォルダと自動保存のフォルダを受け取って準備する。
    before: Option<Prepare>,
    /// 出力の差し替え。 なければ `Fixture::with_parts` の既定の出力。
    output: Option<FakeOutput>,
}

impl Opts {
    fn new() -> Opts {
        Opts {
            wall_ns: 0,
            offset: 0,
            root: None,
            sub: "autosave",
            fs: AutoFs::new(),
            source_fs: None,
            before: None,
            output: None,
        }
    }

    fn output(mut self, fake: &FakeOutput) -> Opts {
        self.output = Some(fake.clone());
        self
    }

    fn fs(mut self, fs: &Arc<AutoFs>) -> Opts {
        self.fs = Arc::clone(fs);
        self
    }

    fn source_fs(mut self, fs: &Arc<ScriptFs>) -> Opts {
        self.source_fs = Some(Arc::clone(fs));
        self
    }

    fn offset(mut self, seconds: i32) -> Opts {
        self.offset = seconds;
        self
    }

    fn root(mut self, root: PathBuf) -> Opts {
        self.root = Some(root);
        self
    }

    fn sub(mut self, sub: &'static str) -> Opts {
        self.sub = sub;
        self
    }

    fn before(mut self, before: impl FnOnce(&TempDir, &Path) + 'static) -> Opts {
        self.before = Some(Box::new(before));
        self
    }
}

/// 自動保存を組み込んで起動した画面と、偽の時刻・偽のファイル操作。
pub(super) struct AutoFixture {
    fixture: Fixture,
    clock: Arc<FakeClock>,
    /// 自動保存のフォルダ。
    root: PathBuf,
}

impl Deref for AutoFixture {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        &self.fixture
    }
}

impl DerefMut for AutoFixture {
    fn deref_mut(&mut self) -> &mut Fixture {
        &mut self.fixture
    }
}

impl AutoFixture {
    fn start(label: &str, opts: Opts) -> AutoFixture {
        let Opts {
            wall_ns,
            offset,
            root,
            sub,
            fs,
            source_fs,
            before,
            output,
        } = opts;
        let clock = FakeClock::new(wall_ns);
        let started_clock = Arc::clone(&clock);
        let given_root = root.clone();
        let fixture = Fixture::with_parts(
            label,
            move |config, _| {
                if let Some(source_fs) = source_fs {
                    config.fs = source_fs;
                }
                if let Some(output) = output {
                    config.output = Arc::new(output);
                }
            },
            move |session, tmp| {
                let root = given_root.unwrap_or_else(|| tmp.path().join(sub));
                if let Some(before) = before {
                    before(tmp, &root);
                }
                startup::start_autosave(session, root, started_clock, fs, PID);
            },
            move |app| app.with_local_offset(Arc::new(FixedOffset(offset))),
        );
        let root = root.unwrap_or_else(|| fixture.tmp.path().join(sub));
        AutoFixture {
            fixture,
            clock,
            root,
        }
    }

    fn new(label: &str) -> AutoFixture {
        AutoFixture::start(label, Opts::new())
    }

    /// 同じ自動保存の場所で、もう 1 つの画面を起動する (この画面は残したまま)。
    pub(super) fn restart(&self, label: &str) -> AutoFixture {
        AutoFixture::start(label, Opts::new().root(self.root.clone()))
    }

    /// 時刻を `ns` にして 1 回描画する (判定は描画のたびに行う)。 書き込みの完了は待たない。
    fn at(&mut self, ns: u64) {
        self.clock.set(ns);
        self.fixture.harness.step();
    }

    /// 書き込みが終わるまで `poll` を繰り返す (描画も判定もしない)。 止めている書き込みがあれば終わらない。
    fn settle(&mut self) {
        poll_until(self.fixture.session_mut(), |session| {
            !session.autosave_in_flight()
        });
    }

    /// 時刻を `ns` にして判定し、始まった書き込みの完了を待ち、画面に反映する。
    fn tick_at(&mut self, ns: u64) {
        self.at(ns);
        self.settle();
        self.fixture.harness.run();
    }

    fn count(&self) -> u64 {
        self.fixture.session().autosave_count()
    }

    fn attempts(&self) -> u64 {
        self.fixture.session().autosave_attempts()
    }

    /// 自分のセッションのフォルダ。
    fn folder(&self) -> PathBuf {
        self.fixture
            .session()
            .autosave_folder()
            .expect("セッションのフォルダがある")
    }

    /// 自動保存のフォルダの直下のフォルダ名 (並べ替え済み)。
    fn folders(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.root)
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    /// 提案のダイアログが出ているか。
    pub(super) fn proposal_shown(&self) -> bool {
        self.fixture.has_label(QUESTION)
    }

    /// `自動保存に失敗しました。` で始まるステータス表示の行。
    fn failure_lines(&self) -> Vec<String> {
        self.fixture
            .labels_starting_with("自動保存に失敗しました。")
    }

    /// `自動保存の準備ができませんでした。` で始まるステータス表示の行。
    fn prepare_lines(&self) -> Vec<String> {
        self.fixture
            .labels_starting_with("自動保存の準備ができませんでした。")
    }

    fn write_failure_text(&self) -> String {
        format!(
            "自動保存に失敗しました。ディスクの空き容量と、フォルダ「{}」に書き込めるかを確かめてください。編集は続けられます。",
            self.root.display()
        )
    }

    fn prepare_failure_text(&self) -> String {
        format!(
            "自動保存の準備ができませんでした。フォルダ「{}」に書き込めるかを確かめてください。編集は続けられますが、異常終了したときに作業を復旧できません。",
            self.root.display()
        )
    }

    /// 確認のダイアログの選択の後などに、アプリが `Close` を送ったか (閉じる要求を経ない終了の始まり)。
    fn closes(commands: &[ViewportCommand]) -> bool {
        commands.contains(&ViewportCommand::Close)
    }

    /// 閉じる要求に対して、アプリが終了に進んだか。 閉じる要求を通した (`CancelClose` を送らなかった) か、`Close` を送った。
    fn exits(commands: &[ViewportCommand]) -> bool {
        commands.contains(&ViewportCommand::Close) || accepts_close(commands)
    }

    /// 閉じる要求を出して、数フレームの間に終了に進んだか。 確認のダイアログは出さずに通す場合に使う。
    fn close_exits(&mut self) -> bool {
        self.fixture.push_close();
        self.fixture.harness.step();
        let mut commands = self.fixture.last_commands();
        commands.extend(self.fixture.commands_over(4));
        Self::exits(&commands)
    }

    /// 復旧の最中でなく、強制の自動保存の書き込みも終わるまで描画する。
    fn wait_recovered(&mut self) {
        self.fixture.step_until("復旧が終わらない", |fixture| {
            !fixture.session().recovery_in_progress()
                && !fixture.session().autosave_in_flight()
                && !fixture.session().leftover_cleanup_running()
        });
    }

    /// `wait_recovered` の後に、出力ストリームの開き直しの完了まで待つ。 開き直しが起きないとき (復旧に失敗したときなど) は待ち続けずに戻る (Issue #204)。
    pub(super) fn wait_recovered_and_reopen(&mut self) {
        self.wait_recovered();
        self.fixture.wait_reopen();
    }

    /// 「復旧する」を押す。
    pub(super) fn recover(&mut self) {
        self.fixture.click_button("復旧する");
    }

    /// 提案のダイアログの `自動保存した日時: ` で始まる行。
    fn proposal_time(&self) -> Vec<String> {
        self.fixture.labels_starting_with("自動保存した日時: ")
    }
}

/// 一時フォルダの `song.voxproj` (実在しなくてよい) を `project_path` にした、A8 の残ったセッションの内容。
fn song_spec(tmp: &TempDir, saved_at: i64) -> Spec {
    Spec::new(saved_at as u64 * 1000, saved_at).path(tmp.path().join("song.voxproj"))
}

// ---- U1、U2、A6: 起動と描画の要求 ----

#[test]
fn u1_the_app_starts_without_a_proposal_when_nothing_is_left() {
    let mut fixture = AutoFixture::new("a-u1");
    fixture.harness.run_steps(3);
    assert!(!fixture.proposal_shown());
    assert!(
        fixture.session().autosave_folder().is_some(),
        "起動時にセッションのフォルダを作る"
    );
}

#[test]
fn u2_an_idle_frame_requests_the_next_frame_and_judges_without_input() {
    let mut fixture = AutoFixture::new("a-u2");
    fixture.load_a();
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.harness.step();
    let interval = fixture
        .app()
        .requested_repaint_after()
        .expect("次の描画を要求している");
    assert!(
        interval > Duration::from_millis(100),
        "100 ms より長い: {interval:?}"
    );
    assert!(
        interval <= Duration::from_millis(1000),
        "1000 ms 以下: {interval:?}"
    );
    assert_eq!(fixture.count(), 0, "60 秒の前は自動保存しない");

    fixture.at(s(60));
    fixture.settle();
    assert_eq!(fixture.count(), 1, "入力なしの描画で判定する");
}

#[test]
fn u2_b_the_judgement_runs_in_the_logic_pass_without_drawing() {
    // 最小化中は `App::ui` が呼ばれず、`App::logic` だけが呼ばれる。 その呼び出しだけで判定する
    let mut fixture = AutoFixture::new("a-u2b");
    fixture.load_a();
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.clock.set(s(60));
    let ctx = fixture.harness.ctx.clone();
    fixture.fixture.harness.state_mut().logic_pass(&ctx, None);
    fixture.settle();
    assert_eq!(fixture.count(), 1);
    let requested = fixture.app().requested_repaint_after();
    assert!(
        requested.is_some_and(|after| after <= Duration::from_millis(1000)),
        "{requested:?}"
    );
}

#[test]
fn a6_a_normal_exit_removes_the_session_folder() {
    let mut fixture = AutoFixture::new("a-a6");
    let folder = fixture.folder();
    assert!(folder.exists());
    assert!(fixture.close_exits());
    assert!(!folder.exists(), "このセッションのフォルダが残っていない");
}

/// キャッシュのフォルダの `instances\` の直下の `.lock` のファイルの数 (f083)。
fn instance_lock_count(fixture: &AutoFixture) -> usize {
    std::fs::read_dir(fixture.tmp.cache_dir().join("instances"))
        .map(|entries| {
            entries
                .filter(|entry| {
                    entry
                        .as_ref()
                        .unwrap()
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "lock")
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn f083_a_normal_exit_releases_the_instance_lock_in_on_exit() {
    let mut fixture = AutoFixture::new("a-f083-exit");
    assert_eq!(instance_lock_count(&fixture), 1);
    // 閉じる要求を経て、終了の 2 段目まで済んでいても、`on_exit` で自分のロックを外す
    assert!(fixture.close_exits());
    assert_eq!(instance_lock_count(&fixture), 1);

    eframe::App::on_exit(fixture.fixture.harness.state_mut());

    assert_eq!(instance_lock_count(&fixture), 0);
}

#[test]
fn f083_an_exit_without_a_close_request_releases_the_instance_lock_in_on_exit() {
    let mut fixture = AutoFixture::new("a-f083-exit-direct");
    assert_eq!(instance_lock_count(&fixture), 1);

    eframe::App::on_exit(fixture.fixture.harness.state_mut());

    assert_eq!(instance_lock_count(&fixture), 0);
}

// ---- A10、A11、A14、A18: 自動保存の最中と失敗の表示 ----

#[test]
fn a10_the_ui_keeps_working_while_an_autosave_write_is_stopped() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-a10", Opts::new().fs(&fs));
    fixture.load_a();
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.at(s(60));
    stop.wait_arrived();
    assert!(fixture.session().autosave_in_flight());
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    fixture.click_button("拡大");
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
}

#[test]
fn a11_a_write_failure_is_shown_in_the_status_and_cleared_by_a_success() {
    let fs = AutoFs::new();
    fs.fail(AOp::WriteFile, "");
    let mut fixture = AutoFixture::start("a-a11", Opts::new().fs(&fs));
    assert!(
        fixture.prepare_lines().is_empty(),
        "起動時は準備の失敗の文なし"
    );
    fixture.load_a();

    fixture.tick_at(s(60));
    assert_eq!(fixture.failure_lines(), [fixture.write_failure_text()]);
    assert!(fixture.prepare_lines().is_empty());
    fixture.set_volume(-6.0);
    assert_eq!(fixture.volume(), -6.0, "その後も音量を変えられる");
    assert_eq!(fixture.attempts(), 1);

    fixture.at(ms(119_999));
    fixture.settle();
    assert_eq!(fixture.attempts(), 1, "119.999 秒では試みない");
    fixture.at(s(120));
    fixture.settle();
    assert_eq!(fixture.attempts(), 2, "120.000 秒で試みる");

    fs.allow();
    fixture.tick_at(s(180));
    assert_eq!(fixture.count(), 1);
    assert!(fixture.failure_lines().is_empty(), "成功したら文が消える");
}

#[test]
fn p11_a_failed_autosave_sync_shows_the_same_status_as_a_failed_write() {
    let fs = AutoFs::new();
    fs.fail(AOp::SyncFile, "");
    let mut fixture = AutoFixture::start("a-p11", Opts::new().fs(&fs));
    assert!(
        fixture.prepare_lines().is_empty(),
        "起動時は準備の失敗の文なし"
    );
    fixture.load_a();

    fixture.tick_at(s(60));
    assert_eq!(fixture.failure_lines(), [fixture.write_failure_text()]);
    assert!(fixture.prepare_lines().is_empty());
    assert_eq!(fixture.count(), 0);

    fs.allow();
    fixture.tick_at(s(120));
    assert_eq!(fixture.count(), 1);
    assert!(fixture.failure_lines().is_empty(), "成功したら文が消える");
}

#[test]
fn a14_a_prepare_failure_is_shown_and_retried_at_the_interval() {
    let fs = AutoFs::new();
    fs.fail(AOp::CreateDirAll, "");
    let mut fixture = AutoFixture::start("a-a14", Opts::new().fs(&fs));
    fixture.harness.run();
    assert_eq!(fixture.prepare_lines(), [fixture.prepare_failure_text()]);
    fixture.load_a();

    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 0);
    assert_eq!(fixture.session().autosave_prepare_retries(), 1);
    assert!(
        fixture.failure_lines().is_empty(),
        "`自動保存に失敗しました。…` の文は出さない"
    );
    assert_eq!(fixture.prepare_lines(), [fixture.prepare_failure_text()]);

    fs.allow();
    // 書き込めるように切り替えた後に変更する (変更がなければ、120 秒でも自動保存しない)
    fixture.set_volume(-6.0);
    fixture.at(ms(119_999));
    fixture.settle();
    assert_eq!(
        fixture.session().autosave_prepare_retries(),
        1,
        "119.999 秒では作成を試みない"
    );
    assert_eq!(fixture.count(), 0);
    fixture.tick_at(s(120));
    assert_eq!(fixture.count(), 1);
    assert_eq!(fixture.session().autosave_prepare_retries(), 2);
    assert!(fixture.prepare_lines().is_empty(), "準備の失敗の文が消える");
}

#[test]
fn a30_a_missing_autosave_folder_is_created_without_a_warning() {
    let mut fixture = AutoFixture::start("a-a30", Opts::new().sub("x/y"));
    fixture.harness.run();
    assert!(fixture.root.ends_with("x\\y") || fixture.root.ends_with("x/y"));
    let folder = fixture.folder();
    assert_eq!(folder.parent(), Some(fixture.root.as_path()));
    assert!(folder.join("session.lock").exists());
    assert!(
        fixture
            .labels_starting_with("自動保存の準備ができませんでした。")
            .is_empty()
    );
}

#[test]
fn a42_a_missing_lock_is_created_in_the_same_folder_at_the_next_attempt() {
    let fs = AutoFs::new();
    fs.fail(AOp::CreateLock, "");
    let mut fixture = AutoFixture::start("a-a42", Opts::new().fs(&fs));
    fixture.harness.run();
    assert_eq!(fixture.prepare_lines(), [fixture.prepare_failure_text()]);
    fs.allow();
    fixture.load_a();
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.tick_at(s(60));
    assert_eq!(
        fixture.folders(),
        ["0-4242"],
        "前の試みで作ったフォルダを使い直す"
    );
    let folder = fixture.root.join("0-4242");
    assert!(folder.join("session.lock").exists());
    assert!(folder.join("project.json").exists());
    assert_eq!(fixture.count(), 1);
    assert!(fixture.prepare_lines().is_empty());
}

#[test]
fn a18_nothing_is_shown_while_a_write_is_stopped_and_the_second_judgement_waits() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-a18", Opts::new().fs(&fs));
    fixture.load_a();
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.at(s(60));
    stop.wait_arrived();
    fixture.at(s(70));
    fixture.set_volume(-12.0);
    fixture.at(s(120));
    assert_eq!(fixture.attempts(), 1, "最中の判定は試みに数えない");
    fixture.harness.run();
    assert!(
        fixture.labels_starting_with("自動保存").is_empty(),
        "止まっている間、自動保存の行がない"
    );

    stop.release();
    fixture.settle();
    assert_eq!(fixture.count(), 1);
    assert_eq!(
        json_field(&fixture.folder(), "volume_db"),
        "-6.0",
        "1 つ目は 10 秒に変えた値"
    );
    fixture.tick_at(s(180));
    assert_eq!(fixture.count(), 2);
    assert_eq!(json_field(&fixture.folder(), "volume_db"), "-12.0");
}

#[test]
fn a24_a_drag_in_progress_is_not_written_and_continues() {
    let mut fixture = AutoFixture::new("a-a24");
    fixture.show_detail();
    fixture.load_a();
    fixture.click_row(0);
    fixture.at(s(10));
    fixture.set_volume(2.0);
    let history = fixture.history();
    let start = fixture.volume_slider_at((2.0 + 60.0) / 66.0);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    let moved = fixture.volume_slider_at((-6.0 + 60.0) / 66.0);
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 1);
    let folder = fixture.folder();
    assert_eq!(
        json_field(&folder, "volume_db"),
        "2.0",
        "最後に commit した版"
    );
    assert!(
        fixture.session().in_transaction(),
        "判定の後もドラッグは続く"
    );

    // 書いた `project.json` と `history.bin` を f006 の手順で開く (`.voxproj` のフォルダへ写して開く)
    let copy = fixture.tmp.path().join("copy.voxproj");
    std::fs::create_dir_all(&copy).unwrap();
    for name in ["project.json", "history.bin"] {
        std::fs::copy(folder.join(name), copy.join(name)).unwrap();
    }
    let mut reader = Session::new(SessionConfig {
        cache_dir: fixture.tmp.path().join("reader-cache"),
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir: fixture.tmp.path().join("reader-settings"),
        auto_analyze: false,
        ..SessionConfig::default()
    });
    reader.open_project(copy);
    poll_until(&mut reader, |session| !session.has_running_jobs());
    assert!(!reader.opened_without_history(), "編集履歴なしにならない");
    assert_eq!(reader.document().tracks()[0].volume_db, 2.0);
    assert!(reader.undo());
    assert_eq!(
        reader.document().tracks()[0].volume_db,
        0.0,
        "Undo 1 回で 0.0"
    );

    let end = fixture.volume_slider_at((-6.0 + 60.0) / 66.0);
    fixture.harness.drop_at(end);
    fixture.harness.run();
    assert_eq!(fixture.history(), history + 1);
    // 許容 ±0.5 dB: ドラッグの値はスライダーの画素の位置から求めるため、画素への量子化 (1 画素ぶん) の誤差が入る
    assert!(
        (fixture.volume() - -6.0).abs() <= 0.5,
        "{}",
        fixture.volume()
    );
}

// ---- A19、A21、A40、A47: ウィンドウを閉じる ----

#[test]
fn a19_closing_waits_for_a_stopped_write_and_then_removes_the_folder() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-a19", Opts::new().fs(&fs));
    fixture.load_a();
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.at(s(60));
    stop.wait_arrived();
    let folder = fixture.folder();

    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));
    let commands = fixture.click_button_commands("保存しない");
    assert!(!AutoFixture::closes(&commands), "{commands:?}");
    assert!(folder.exists(), "止まっている間は、フォルダが残っている");
    let waiting = fixture.commands_over(3);
    assert!(!AutoFixture::closes(&waiting), "{waiting:?}");
    assert!(folder.exists());

    stop.release();
    let commands = fixture.commands_until("書き込みの後に終了に進まない", |_| {
        !folder.exists()
    });
    assert!(!folder.exists(), "書き込みが終わった後に、フォルダが消える");
    assert!(
        AutoFixture::closes(&commands) || AutoFixture::closes(&fixture.commands_over(2)),
        "{commands:?}"
    );
}

#[test]
fn a19_b_closing_without_unsaved_changes_waits_for_a_stopped_write_without_closing_the_window() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-a19b", Opts::new().fs(&fs));
    fixture.load_a();
    fixture.save_as("p0");
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: p0.voxproj"),
        "未保存の変更がない"
    );
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(60));
    stop.wait_arrived();
    let folder = fixture.folder();

    // 確認のダイアログは出ず、閉じる要求は取り消される (ウィンドウを閉じない)。 `Close` も送らない
    fixture.push_close();
    fixture.harness.step();
    let commands = fixture.last_commands();
    assert!(
        commands.contains(&ViewportCommand::CancelClose),
        "{commands:?}"
    );
    assert!(!AutoFixture::closes(&commands), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM));
    assert!(folder.exists(), "止まっている間は、フォルダが残っている");
    // 待っている間に届き直す閉じる要求も取り消す
    fixture.push_close();
    fixture.harness.step();
    let again = fixture.last_commands();
    assert!(again.contains(&ViewportCommand::CancelClose), "{again:?}");
    assert!(folder.exists());

    stop.release();
    let commands = fixture.commands_until("書き込みの後に終了に進まない", |_| {
        !folder.exists()
    });
    assert!(!folder.exists(), "書き込みが終わった後に、フォルダが消える");
    assert!(
        AutoFixture::closes(&commands) || AutoFixture::closes(&fixture.commands_over(2)),
        "{commands:?}"
    );
}

#[test]
fn a19_c_closing_right_after_a_discard_waits_for_the_cleanup_worker() {
    let fs = AutoFs::new();
    let leftover: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&leftover);
    let mut fixture = AutoFixture::start(
        "a-a19c",
        Opts::new().fs(&fs).before(move |tmp, root| {
            *recorded.lock().unwrap() = Some(make_leftover(tmp, root, &Spec::new(1000, 1000)));
        }),
    );
    fixture.harness.run();
    let folder = leftover.lock().unwrap().take().unwrap();
    let own = fixture.folder();
    let stop = fixture.guard(fs.stop(AOp::RemoveFile, "project.json"));
    fixture.click_button("破棄する");
    stop.wait_arrived();
    assert!(fixture.session().leftover_cleanup_running());

    // 残ったセッションを消すワーカーが動いている間は、閉じる要求を取り消して描画を続ける
    fixture.push_close();
    fixture.harness.step();
    let commands = fixture.last_commands();
    assert!(
        commands.contains(&ViewportCommand::CancelClose),
        "{commands:?}"
    );
    assert!(!AutoFixture::closes(&commands), "{commands:?}");
    assert!(
        own.exists(),
        "待っている間は、このセッションのフォルダが残る"
    );

    stop.release();
    let commands = fixture.commands_until("ワーカーの後に終了に進まない", |_| {
        !own.exists() && !folder.exists()
    });
    assert!(
        AutoFixture::closes(&commands) || AutoFixture::closes(&fixture.commands_over(2)),
        "{commands:?}"
    );
}

#[test]
fn a21_a_cancelled_save_or_confirmation_keeps_the_session_folder() {
    // (a) 保存用のダイアログをキャンセルする
    let mut fixture = AutoFixture::new("a-a21a");
    fixture.load_a();
    let folder = fixture.folder();
    fixture.request_close();
    let commands = fixture.click_button_commands("保存する");
    assert!(!AutoFixture::closes(&commands), "{commands:?}");
    assert!(folder.exists());
    assert!(!lock_is_free(&folder.join("session.lock")));

    // (b) 確認のダイアログで「キャンセル」を押す
    let mut fixture = AutoFixture::new("a-a21b");
    fixture.load_a();
    let folder = fixture.folder();
    fixture.request_close();
    let commands = fixture.click_button_commands("キャンセル");
    assert!(!AutoFixture::closes(&commands), "{commands:?}");
    assert!(folder.exists());
    assert!(!lock_is_free(&folder.join("session.lock")));
}

/// A40: 10 秒に音量を変えて 60 秒に自動保存し、`fs` の削除の規則でウィンドウを閉じる。 削除を試みた順序を返す。
fn a40_close_with(label: &str, fs: &Arc<AutoFs>) -> (AutoFixture, PathBuf, Vec<String>) {
    let mut fixture = AutoFixture::start(label, Opts::new().fs(fs));
    fixture.load_a();
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 1);
    let folder = fixture.folder();
    fixture.request_close();
    let commands = fixture.click_button_commands("保存しない");
    assert!(AutoFixture::closes(&commands), "{commands:?}");
    assert!(
        fixture.error_messages().is_empty(),
        "「エラー」ウィンドウに文が出ない"
    );
    assert!(
        fixture.labels_starting_with("自動保存").is_empty(),
        "ステータス表示に文が出ない"
    );
    let order = fs.names(AOp::RemoveFile);
    (fixture, folder, order)
}

#[test]
fn a40_a_failed_project_json_removal_keeps_the_folder_intact_and_it_is_proposed_again() {
    let fs = AutoFs::new();
    fs.fail(AOp::RemoveFile, "project.json");
    let (first, folder, order) = a40_close_with("a-a40a", &fs);
    assert_eq!(order.first().map(String::as_str), Some("project.json"));
    assert_eq!(
        snapshot(&folder).keys().cloned().collect::<Vec<_>>(),
        ["history.bin", "project.json", "session.json"]
    );
    assert!(folder.join("session.lock").exists());

    let next = AutoFixture::start("a-a40a2", Opts::new().root(first.root.clone()));
    assert!(next.proposal_shown(), "そのフォルダの復旧の提案が出る");
}

#[test]
fn a40_b_a_failed_later_removal_keeps_only_session_json_and_the_lock() {
    let fs = AutoFs::new();
    fs.fail(AOp::RemoveFile, "session.json");
    let (first, folder, order) = a40_close_with("a-a40b", &fs);
    assert_eq!(order.first().map(String::as_str), Some("project.json"));
    assert_eq!(
        snapshot(&folder).keys().cloned().collect::<Vec<_>>(),
        ["session.json"]
    );
    assert!(folder.join("session.lock").exists());

    let next = AutoFixture::start("a-a40b2", Opts::new().root(first.root.clone()));
    assert!(!next.proposal_shown(), "提案は出ない");
    assert!(!folder.exists(), "残ったフォルダは消える");
}

#[test]
fn a47_closing_without_a_lock_removes_the_folder_silently() {
    let fs = AutoFs::new();
    fs.fail(AOp::CreateLock, "");
    let mut fixture = AutoFixture::start("a-a47", Opts::new().fs(&fs));
    assert_eq!(fixture.folders(), ["0-4242"], "フォルダだけ作ってある");
    assert!(fixture.close_exits());
    assert!(fixture.error_messages().is_empty());
    assert!(
        fixture.folders().is_empty(),
        "このセッションのフォルダが残っていない: {:?}",
        fixture.folders()
    );
}

// ---- A25、A7、A9、A22、A34: 提案のダイアログ ----

#[test]
fn a25_the_proposal_shows_the_time_at_the_given_offset_and_the_original_project() {
    // (a) 元のプロジェクトがある
    let mut with_path = AutoFixture::start(
        "a-a25a",
        Opts::new().offset(32400).before(|tmp, root| {
            make_leftover(tmp, root, &song_spec(tmp, 1_767_225_600));
        }),
    );
    with_path.harness.run();
    let project = with_path.tmp.path().join("song.voxproj");
    assert!(with_path.has_label(QUESTION));
    assert!(with_path.has_label("自動保存した日時: 2026-01-01 09:00:00"));
    assert!(with_path.has_label(&format!("元のプロジェクト: {}", project.display())));

    // (b) 一度も保存していない
    let mut untitled = AutoFixture::start(
        "a-a25b",
        Opts::new().offset(32400).before(|tmp, root| {
            make_leftover(tmp, root, &Spec::new(1000, 1_767_225_600));
        }),
    );
    untitled.harness.run();
    assert!(untitled.has_label(QUESTION));
    assert!(untitled.has_label("自動保存した日時: 2026-01-01 09:00:00"));
    assert!(untitled.has_label("元のプロジェクト: 無題"));
}

/// 1 つ目の残ったセッション (saved_at 1000) を作り、`edit` でそのフォルダを書き換えた後のパスを返す。
fn leftover_edited(
    tmp: &TempDir,
    root: &Path,
    edit: impl FnOnce(&Path) -> PathBuf,
) -> Vec<PathBuf> {
    let folder = make_leftover(tmp, root, &Spec::new(1000, 1000));
    vec![edit(&folder)]
}

/// `session.json` を `text` にする。
fn set_session_json(text: &'static str) -> impl FnOnce(&Path) -> PathBuf {
    move |folder| {
        std::fs::write(folder.join("session.json"), text).unwrap();
        folder.to_path_buf()
    }
}

/// フォルダの名前を `name` に変える。
fn rename_to(name: &'static str) -> impl FnOnce(&Path) -> PathBuf {
    move |folder| {
        let renamed = folder.parent().unwrap().join(name);
        std::fs::rename(folder, &renamed).unwrap();
        renamed
    }
}

/// フォルダの全バイト (フォルダでなければファイルの全バイト)。
fn snapshot_any(path: &Path) -> BTreeMap<String, Vec<u8>> {
    if path.is_dir() {
        snapshot(path)
    } else {
        BTreeMap::from([(name_of(path), std::fs::read(path).unwrap())])
    }
}

type Setup = fn(&TempDir, &Path) -> Vec<PathBuf>;

#[test]
fn a7_a_leftover_is_proposed_and_unusable_folders_are_left_alone() {
    // (名前, 起動の前の準備 (残ったフォルダかファイルを返す), 提案が出るか)
    let cases: Vec<(&str, Setup, bool)> = vec![
        (
            "a",
            |tmp, root| leftover_edited(tmp, root, |f| f.to_path_buf()),
            true,
        ),
        ("c", |_, _| Vec::new(), false),
        (
            "e",
            |tmp, root| {
                leftover_edited(tmp, root, |f| {
                    std::fs::remove_file(f.join("session.lock")).unwrap();
                    f.to_path_buf()
                })
            },
            false,
        ),
        (
            "f",
            |tmp, root| {
                leftover_edited(tmp, root, |f| {
                    std::fs::remove_file(f.join("session.json")).unwrap();
                    f.to_path_buf()
                })
            },
            false,
        ),
        (
            "g-brace",
            |tmp, root| leftover_edited(tmp, root, set_session_json("{")),
            false,
        ),
        (
            "g-string",
            |tmp, root| {
                let text = "{\"project_path\": null, \"saved_at\": \"x\"}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
        (
            "g-fraction",
            |tmp, root| {
                let text = "{\"project_path\": null, \"saved_at\": 1.5}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
        (
            "g-float-form",
            |tmp, root| {
                let text = "{\"project_path\": null, \"saved_at\": 1000.0}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
        (
            "g-exponent",
            |tmp, root| {
                let text = "{\"project_path\": null, \"saved_at\": 1e3}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
        (
            "h",
            |tmp, root| leftover_edited(tmp, root, rename_to("backup")),
            false,
        ),
        (
            "i",
            |_, root| {
                std::fs::create_dir_all(root).unwrap();
                let note = root.join("note.txt");
                std::fs::write(&note, "note").unwrap();
                vec![note]
            },
            false,
        ),
        (
            "j",
            |tmp, root| {
                let text = "{\"project_path\": 1, \"saved_at\": 1000}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
        (
            "k",
            |tmp, root| {
                let text = "{\"saved_at\": 1000}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
        (
            "l",
            |tmp, root| leftover_edited(tmp, root, rename_to("1000-42-2")),
            true,
        ),
        (
            "m",
            |tmp, root| leftover_edited(tmp, root, rename_to("1000-42-2-3")),
            false,
        ),
        (
            "n",
            |tmp, root| leftover_edited(tmp, root, rename_to("1000-x")),
            false,
        ),
        (
            "o",
            |tmp, root| {
                let text = "{\"project_path\": \"\", \"saved_at\": 1000}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
        (
            "p",
            |tmp, root| {
                let text = "{\"project_path\": \"song.voxproj\", \"saved_at\": 1000}";
                leftover_edited(tmp, root, set_session_json(text))
            },
            false,
        ),
    ];
    for (name, setup, proposed) in cases {
        let prepared: Prepared = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&prepared);
        let mut fixture = AutoFixture::start(
            &format!("a-a7-{name}"),
            Opts::new().before(move |tmp, root| {
                *recorded.lock().unwrap() = setup(tmp, root)
                    .into_iter()
                    .map(|path| {
                        let bytes = snapshot_any(&path);
                        (path, bytes)
                    })
                    .collect();
            }),
        );
        fixture.harness.run();
        assert_eq!(fixture.proposal_shown(), proposed, "ケース {name}");
        let prepared = prepared.lock().unwrap();
        for (path, bytes) in prepared.iter() {
            if proposed {
                assert!(
                    !lock_is_free(&path.join("session.lock")),
                    "ケース {name}: 提案の間は lock を開けない"
                );
                continue;
            }
            assert_eq!(&snapshot_any(path), bytes, "ケース {name}: 全バイトが同じ");
            if name == "e" {
                assert!(
                    !path.join("session.lock").exists(),
                    "ケース {name}: lock を作らない"
                );
            } else if path.is_dir() {
                assert!(
                    lock_is_free(&path.join("session.lock")),
                    "ケース {name}: アプリが lock を閉じている"
                );
            }
        }
    }
}

#[test]
fn a7_b_a_session_held_by_another_app_is_not_proposed_and_stays() {
    let held: Arc<Mutex<Option<(PathBuf, std::fs::File)>>> = Arc::new(Mutex::new(None));
    let holder = Arc::clone(&held);
    let mut fixture = AutoFixture::start(
        "a-a7b",
        Opts::new().before(move |tmp, root| {
            let folder = make_leftover(tmp, root, &Spec::new(1000, 1000));
            let lock = std::fs::OpenOptions::new()
                .write(true)
                .share_mode(0)
                .open(folder.join("session.lock"))
                .unwrap();
            *holder.lock().unwrap() = Some((folder, lock));
        }),
    );
    fixture.harness.run();
    assert!(!fixture.proposal_shown());
    let (folder, _lock) = held.lock().unwrap().take().unwrap();
    assert!(folder.join("project.json").exists(), "そのフォルダは残る");
}

#[test]
fn a7_d_a_folder_without_project_json_is_removed_without_a_proposal() {
    let removed: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&removed);
    let mut fixture = AutoFixture::start(
        "a-a7d",
        Opts::new().before(move |tmp, root| {
            let folder = make_leftover(tmp, root, &Spec::new(1000, 1000));
            std::fs::remove_file(folder.join("project.json")).unwrap();
            *recorded.lock().unwrap() = Some(folder);
        }),
    );
    fixture.harness.run();
    assert!(!fixture.proposal_shown());
    let folder = removed.lock().unwrap().take().unwrap();
    assert!(!folder.exists(), "そのフォルダは消える");
}

#[test]
fn a9_a_discarded_session_is_removed_and_the_next_is_proposed() {
    // (a) 破棄する
    let leftover: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&leftover);
    let mut fixture = AutoFixture::start(
        "a-a9a",
        Opts::new().before(move |tmp, root| {
            *recorded.lock().unwrap() = Some(make_leftover(tmp, root, &Spec::new(1000, 1000)));
        }),
    );
    fixture.harness.run();
    let folder = leftover.lock().unwrap().take().unwrap();
    assert!(
        !lock_is_free(&folder.join("session.lock")),
        "提案が出ている間は、lock を開けない"
    );
    fixture.click_button("破棄する");
    fixture.step_until("フォルダが消えない", |_| !folder.exists());
    assert!(!fixture.proposal_shown());
    assert_eq!(fixture.track_count(), 0);

    // (b) 2 つ。 最初の提案は saved_at 2000 で、破棄した後に 1000 を復旧する
    let folders: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&folders);
    let mut fixture = AutoFixture::start(
        "a-a9b",
        Opts::new().before(move |tmp, root| {
            let mut all = recorded.lock().unwrap();
            all.push(make_leftover(tmp, root, &Spec::new(1000, 1000)));
            all.push(make_leftover(tmp, root, &Spec::new(2000, 2000)));
        }),
    );
    fixture.harness.run();
    assert_eq!(
        fixture.proposal_time(),
        ["自動保存した日時: 1970-01-01 00:33:20"]
    );
    fixture.click_button("破棄する");
    fixture.step_until("次の提案が出ない", |f| {
        f.has_label("自動保存した日時: 1970-01-01 00:16:40")
    });
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    let all = folders.lock().unwrap().clone();
    fixture.step_until("フォルダが消えない", |_| {
        all.iter().all(|f| !f.exists())
    });
    assert_eq!(fixture.track_count(), 2);

    // (c) 2 つ。 最初の提案で復旧すると、2 つ目の提案は出ない
    let folders: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&folders);
    let mut fixture = AutoFixture::start(
        "a-a9c",
        Opts::new().before(move |tmp, root| {
            let mut all = recorded.lock().unwrap();
            all.push(make_leftover(tmp, root, &Spec::new(1000, 1000)));
            all.push(make_leftover(tmp, root, &Spec::new(2000, 2000)));
        }),
    );
    fixture.harness.run();
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert!(fixture.proposal_time().is_empty(), "2 つ目の提案は出ない");
    let all = folders.lock().unwrap().clone();
    fixture.step_until("2000 のフォルダが消えない", |_| !all[1].exists());
    assert!(all[0].exists(), "1000 のフォルダは残る");
    assert!(lock_is_free(&all[0].join("session.lock")));
}

#[test]
fn a34_the_order_and_the_range_of_saved_at_decide_what_is_proposed() {
    // 1 つ目: saved_at が同じなら、フォルダ名の降順
    let folders: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&folders);
    let mut fixture = AutoFixture::start(
        "a-a34a",
        Opts::new().before(move |tmp, root| {
            let mut all = recorded.lock().unwrap();
            for start_ms in [5000, 6000] {
                let spec = Spec {
                    pid: 1,
                    ..Spec::new(start_ms, 1000)
                };
                all.push(make_leftover(tmp, root, &spec));
            }
        }),
    );
    fixture.harness.run();
    fixture.click_button("破棄する");
    let all = folders.lock().unwrap().clone();
    fixture.step_until("6000-1 が消えない", |_| !all[1].exists());
    assert!(all[0].exists(), "5000-1 は残る");
    fixture.step_until("2 つ目の提案が出ない", |f| f.has_label(QUESTION));

    // 2 つ目: saved_at 0 は提案される。 -1 は提案されず、残る
    let folders: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&folders);
    let mut fixture = AutoFixture::start(
        "a-a34b",
        Opts::new().before(move |tmp, root| {
            let mut all = recorded.lock().unwrap();
            all.push(make_leftover(tmp, root, &Spec::new(3000, 0)));
            all.push(make_leftover(tmp, root, &Spec::new(4000, -1)));
        }),
    );
    fixture.harness.run();
    assert_eq!(
        fixture.proposal_time(),
        ["自動保存した日時: 1970-01-01 00:00:00"]
    );
    fixture.click_button("破棄する");
    let all = folders.lock().unwrap().clone();
    fixture.step_until("0 のフォルダが消えない", |_| !all[0].exists());
    assert!(!fixture.proposal_shown(), "-1 のものは提案されない");
    assert!(all[1].exists(), "-1 のフォルダは残る");

    // 3 つ目: 253402300799 は提案される。 253402300800 は提案されず、残る
    let folders: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&folders);
    let mut fixture = AutoFixture::start(
        "a-a34c",
        Opts::new().before(move |tmp, root| {
            let mut all = recorded.lock().unwrap();
            all.push(make_leftover(tmp, root, &Spec::new(3000, 253_402_300_799)));
            all.push(make_leftover(tmp, root, &Spec::new(4000, 253_402_300_800)));
        }),
    );
    fixture.harness.run();
    assert_eq!(
        fixture.proposal_time(),
        ["自動保存した日時: 9999-12-31 23:59:59"]
    );
    fixture.click_button("破棄する");
    let all = folders.lock().unwrap().clone();
    fixture.step_until("253402300799 のフォルダが消えない", |_| {
        !all[0].exists()
    });
    assert!(!fixture.proposal_shown());
    assert!(all[1].exists(), "253402300800 のフォルダは残る");
}

/// A22: 残ったセッションが 1 つの状態で起動する。 そのフォルダを返す。
fn a22_start(label: &str) -> (AutoFixture, PathBuf) {
    let leftover: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&leftover);
    let mut fixture = AutoFixture::start(
        label,
        Opts::new().before(move |tmp, root| {
            *recorded.lock().unwrap() = Some(make_leftover(tmp, root, &Spec::new(1000, 1000)));
        }),
    );
    fixture.harness.run();
    assert!(fixture.proposal_shown());
    let folder = leftover.lock().unwrap().take().unwrap();
    (fixture, folder)
}

#[test]
fn a22_the_proposal_is_modal_and_ignores_menus_and_shortcuts() {
    let (mut fixture, _folder) = a22_start("a-a22");
    let history = fixture.history();
    let version = fixture.session().current_version_id();

    // (a) メニューバーの「ファイル」をクリックしても、メニューは開かない
    fixture.click_label("ファイル");
    assert!(
        !fixture.has_button("名前を付けて保存…"),
        "メニューは開かない"
    );
    // (b) Esc を押しても、提案は出たまま
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    assert!(fixture.proposal_shown());
    // (d) Ctrl+Z
    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run();
    assert!(fixture.proposal_shown());
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.session().current_version_id(), version);
    // (e) Ctrl+S
    fixture.ctrl_s();
    assert!(fixture.proposal_shown());
    assert_eq!(
        fixture.dialog.save_calls(),
        0,
        "保存用のダイアログは呼ばれない"
    );
    // 題の横に閉じるボタン (×) はない
    assert!(!fixture.has_button("×") && !fixture.has_button("✖"));
}

/// G7: 復旧の提案を出した状態。 履歴は「読み込み」「音量 2.0」の 2 件が元に戻せ、「音量 -6.0」がやり直せる
/// (提案の表示中は受け付けないため、操作はセッションの API で行う)。
fn g7_proposal_with_undo_and_redo_available(label: &str) -> (AutoFixture, PathBuf) {
    let (mut fixture, folder) = a22_start(label);
    let path = fixture.write_a();
    fixture
        .session_mut()
        .start_load(TrackRole::CoverVocal, path);
    fixture.wait_jobs_and_reopen();
    fixture.set_volume(2.0);
    fixture.set_volume(-6.0);
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert!(fixture.proposal_shown());
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.history(), 2);
    assert!(fixture.session().can_undo());
    assert!(fixture.session().can_redo());
    (fixture, folder)
}

#[test]
fn g7_ctrl_z_does_nothing_while_the_proposal_is_shown() {
    let (mut fixture, _folder) = g7_proposal_with_undo_and_redo_available("a-g7a");
    let version = fixture.session().current_version_id();

    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run();

    assert!(fixture.proposal_shown());
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.history(), 2);
    assert!(fixture.session().can_redo());
    assert_eq!(fixture.session().current_version_id(), version);
}

#[test]
fn g7_ctrl_y_does_nothing_while_the_proposal_is_shown() {
    let (mut fixture, _folder) = g7_proposal_with_undo_and_redo_available("a-g7b");
    let version = fixture.session().current_version_id();

    fixture.harness.key_press_modifiers(CTRL, Key::Y);
    fixture.harness.run();

    assert!(fixture.proposal_shown());
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.history(), 2);
    assert!(fixture.session().can_redo());
    assert_eq!(fixture.session().current_version_id(), version);
}

#[test]
fn a22_c_closing_the_window_leaves_the_leftover_undecided() {
    let (mut fixture, folder) = a22_start("a-a22c");
    let own = fixture.folder();
    assert!(fixture.close_exits(), "アプリが終了する");
    assert!(folder.exists(), "残ったセッションのフォルダは残る");
    assert!(lock_is_free(&folder.join("session.lock")));
    assert!(!own.exists(), "このセッションのフォルダは残っていない");
}

// ---- A8、A8b、A12、A16、A17、A23、A32、A36、A37、A39、A43、A46: 復旧 ----

/// 音符 `notes` (空なら解析結果なし) を持つ歌ってみたボーカル 1 本の、残ったセッションで起動する (復旧の提案が出る)。
pub(super) fn recovery_scene(label: &str, notes: Vec<Note>) -> AutoFixture {
    let mut fixture = AutoFixture::start(
        label,
        Opts::new().before(move |tmp, root| {
            let spec = Spec {
                tracks: 1,
                volumes: Vec::new(),
                notes,
                ..song_spec(tmp, 1000)
            };
            make_leftover(tmp, root, &spec);
        }),
    );
    fixture.harness.run();
    fixture
}

/// カラオケと解析済みのボーカルがあり、ボーカルの歌い出しを 120 ms 前へ合わせた (ほかの候補は 90 ms 後ろ) 残った
/// セッションで起動する (復旧の提案が出る)。
pub(super) fn aligned_recovery_scene(label: &str) -> AutoFixture {
    let mut fixture = AutoFixture::start(
        label,
        Opts::new().before(|tmp, root| {
            let spec = Spec::new(1000, 1000);
            let peak = |shift| AlignmentPeak {
                shift: Seconds(shift),
                fit: 10.0,
            };
            let aligner = GatedVocalAligner::new(AlignmentSearch::Found {
                best: peak(-0.12),
                others: vec![peak(0.09)],
            });
            aligner.release();
            let (mut session, clock) = start_leftover(tmp, root, &spec, true, |config| {
                config.vocal_aligner = Some(aligner);
            });
            for (role, name, wav) in [
                (
                    TrackRole::Karaoke,
                    "karaoke.wav",
                    wav_pcm16(1, 48000, &[100; 4800]),
                ),
                (TrackRole::CoverVocal, "vocal.wav", two_note_wav()),
            ] {
                session.start_load(role, tmp.write(name, &wav));
                poll_until(&mut session, |session| !session.has_running_jobs());
            }
            assert!(session.start_analysis(TrackId(2)).is_some());
            poll_until(&mut session, |session| !session.has_running_jobs());
            assert!(session.start_vocal_alignment(TrackId(2)).is_some());
            poll_until(&mut session, |session| !session.has_running_jobs());
            assert_eq!(session.document().tracks()[1].offset.0, -5760);
            leave_leftover(session, &clock, &spec);
        }),
    );
    fixture.harness.run();
    fixture
}

/// A8: `song.voxproj` に結び付いた、トラック 2 つと音量の変更 2 回の残ったセッションで起動する。
fn a8_start(label: &str, opts: Opts) -> (AutoFixture, PathBuf) {
    let leftover: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&leftover);
    let mut fixture = AutoFixture::start(
        label,
        opts.before(move |tmp, root| {
            *recorded.lock().unwrap() = Some(make_leftover(tmp, root, &song_spec(tmp, 1000)));
        }),
    );
    fixture.harness.run();
    let folder = leftover.lock().unwrap().take().unwrap();
    (fixture, folder)
}

/// f094 T1: 開き直しを止めたまま復旧の終わりを待ち、その後に放す。 補助の関数は開き直しの完了まで戻らない
#[test]
fn t1_wait_recovered_and_reopen_waits_for_the_stream_reopen_after_recovering() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let (mut fixture, _folder) = a8_start("a-f094-t1", Opts::new().output(&fake));
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    fake.block_opens();
    fixture.recover();
    fixture.wait_recovered();
    // 境界: 開き直しの完了が復旧の終わりより後になる
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "復旧の終わりの時点では開き直しが止まっていて知らせが残っている"
    );
    let releaser = {
        let fake = fake.clone();
        std::thread::spawn(move || {
            fake.wait_until_open_blocked();
            std::thread::sleep(Duration::from_secs(1));
            fake.release_opens();
        })
    };
    fixture.wait_recovered_and_reopen();
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "待ちから戻った時点で知らせが消えている"
    );
    assert_layout_settled(
        &mut fixture,
        "待ちから戻った時点で下段の位置が落ち着いている",
    );
    releaser.join().unwrap();
}

/// f105 M2: f094 の T1 と逆向きの境界。 強制の自動保存の書き込みを止めて、開き直しを先に終わらせる。
/// 開き直しの完了が復旧の終わりより前になるとき、補助の関数は開き直しを待ち続けずに戻る。
#[test]
fn t1_wait_recovered_and_reopen_returns_when_the_reopen_finished_before_recovering() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let fs = AutoFs::new();
    let (mut fixture, _folder) = a8_start("a-f105-m2", Opts::new().output(&fake).fs(&fs));
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    let write_stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.recover();
    fixture.step_until("開き直しが終わらない", |f| {
        !f.has_label(NO_COVER_VOCAL_NOTICE)
    });
    write_stop.wait_arrived();
    // 境界: 開き直しの完了が復旧の終わりより前になる
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "開き直しは終わっている"
    );
    assert!(
        fixture.session().autosave_in_flight(),
        "復旧は終わっていない"
    );
    let open_attempts = fake.open_attempts();
    write_stop.release();
    fixture.wait_recovered_and_reopen();
    assert!(
        !fixture.session().recovery_in_progress(),
        "待ちから戻った時点で復旧が終わっている"
    );
    assert!(
        !fixture.session().autosave_in_flight(),
        "待ちから戻った時点で強制の自動保存が終わっている"
    );
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "待ちから戻った時点で知らせが消えたまま"
    );
    assert_eq!(
        fake.open_attempts(),
        open_attempts,
        "待つ間に開き直しが余分に起きない"
    );
    assert_layout_settled(
        &mut fixture,
        "待ちから戻った時点で下段の位置が落ち着いている",
    );
}

#[test]
fn a8_recovering_opens_the_work_and_writes_a_forced_autosave_before_removing_the_original() {
    let (mut fixture, folder) = a8_start("a-a8", Opts::new());
    assert!(fixture.proposal_shown());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj (未保存の変更あり)")
    );
    assert_eq!(fixture.count(), 1, "時刻を進めずに強制の自動保存をする");
    fixture.step_until("元のフォルダが消えない", |_| !folder.exists());
    assert!(fixture.folder().join("project.json").exists());
    fixture.edit_menu("元に戻す");
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.track_at(0).volume_db, 0.0, "Undo を 2 回すると戻る");
    assert_eq!(fixture.track_at(1).volume_db, 0.0);
}

/// f173 (C2): 復旧しても、上段の元の高さは変わらない。
#[test]
fn c2_recovering_keeps_the_preferred_upper_height() {
    let (mut fixture, _folder) = a8_start("a-a8-f173", Opts::new());
    fixture
        .harness
        .state_mut()
        .set_preferred_upper_height(300.0);
    fixture.harness.run();
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(fixture.app().preferred_upper_height(), Some(300.0));
    let upper = must(fixture.app().layout().upper, "upper");
    assert_close(f64::from(upper.height()), 300.0, "復旧のあとの上段");
}

/// f174 (P1): 復旧しても、2 つの幅と上段の高さは変わらない。 提案のダイアログの表示中は境界を操作できないため、
/// 幅と高さは直接与える。
#[test]
fn p1_recovering_keeps_the_pane_widths_and_the_upper_height() {
    let (mut fixture, folder) = a8_start("a-f174-p1", Opts::new());
    set_switch_view(&folder);
    let app = fixture.harness.state_mut();
    app.set_pane_widths(300.0, 400.0);
    app.set_preferred_upper_height(406.0);
    fixture.harness.run();
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(
        fixture.app().viewport().pixels_per_second,
        200.0,
        "表示設定は反映する"
    );
    fixture.assert_resized_panes("復旧");
}

/// f174 (P5): 幅と上段の高さを変えただけでは、未保存の変更にならず、自動保存も始まらない。
#[test]
fn p5_resizing_the_panes_is_not_an_unsaved_change_and_starts_no_autosave() {
    let mut fixture = AutoFixture::new("a-f174-p5");
    fixture.load_a();
    fixture.tick_at(s(60));
    fixture.save_as("f174-p5");
    fixture.tick_at(s(120));
    assert_eq!(fixture.count(), 1);
    assert_eq!(fixture.attempts(), 1);
    assert!(!fixture.session().is_dirty());

    fixture.resize_panes();
    fixture.tick_at(s(600));
    assert!(!fixture.session().is_dirty(), "未保存の変更にならない");
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: f174-p5.voxproj")
    );
    assert_eq!(fixture.count(), 1, "自動保存しない");
    assert_eq!(fixture.attempts(), 1, "自動保存を始めない");
}

/// f174 (P3): 自動保存の `project.json` にも、画面の幅が隠しているペインの分も書かれる。
#[test]
fn p3_an_autosave_writes_the_screen_widths_of_both_panes() {
    let mut fixture = AutoFixture::new("a-f174-p3");
    fixture.load_a();
    fixture.harness.state_mut().set_pane_widths(300.0, 400.0);
    fixture.harness.run();
    fixture.toggle_panel("右ペイン");
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 1);

    let folder = fixture.folder();
    assert_eq!(json_field(&folder, "track_list_width"), "300.0");
    assert_eq!(json_field(&folder, "inspector_width"), "400.0");
}

/// f031 (E10・E11): 復旧しても、ボーカル編集の縦の拡大率とカーブの表示は変わらず、縦の表示位置は置き直す。
#[test]
fn a8_recovering_keeps_the_pitch_zoom_and_the_curve_visibility_and_recenters_the_pitch_axis() {
    let (mut fixture, _folder) = a8_start("a-a8-f031", Opts::new());
    {
        let state = fixture.harness.state_mut().vocal_editor_mut();
        state.axis.zoom_by_notches_at(0.0, -2);
        state.show_curve = false;
    }
    fixture.harness.run();
    assert_eq!(fixture.app().vocal_editor().axis.px_per_semitone(), 29.6875);
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    let vocal_editor = fixture.app().vocal_editor();
    assert_eq!(vocal_editor.axis.px_per_semitone(), 29.6875);
    assert!(!vocal_editor.show_curve);
    // 復旧したトラックには音符がないので、C4 (6000 セント) が表示の高さの中央に来る
    let height = f64::from(must(fixture.app().layout().vocal_editor_area, "area").height());
    assert_close(
        vocal_editor.axis.cents_to_y(Cents(6000.0)),
        height / 2.0,
        "復旧のあとの C4",
    );
}

/// f051 (NS12): 復旧の後に、選んでいる音符は空 (起点もない)。 復旧したトラックには解析結果がないため、版の比べだけでも
/// 空になる。 差し替えで空にする処理は、「開く」の `ns12_new_open_and_recover_clear_the_note_selection` が確かめる
/// (復旧も同じ `reset_for_replacement` を通る)。
#[test]
fn ns12_b_recovering_leaves_the_note_selection_empty() {
    let (mut fixture, _folder) = a8_start("a-ns12b", Opts::new());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    let notes = &fixture.app().selection_state().notes;
    assert!(notes.ids().is_empty());
    assert_eq!(notes.anchor(), None);
}

/// f062 (GC8): 復旧の後に、補正の結果の行は消える (復旧も `reset_for_replacement` を通る)。
#[test]
fn gc8_result_row_is_cleared_by_recovering() {
    let (mut fixture, _folder) = a8_start("a-gc8", Opts::new());
    fixture
        .harness
        .state_mut()
        .set_correction_result_for_test(Some(crate::auto_correction::CorrectionResult::Applied {
            notes: 2,
            hand_edited: 0,
            timing: Vec::new(),
        }));
    fixture.harness.run();
    assert!(fixture.app().correction_result_text().is_some());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2, "復旧した");
    assert_eq!(fixture.app().correction_result_text(), None);
}

/// f141: 復旧しても、①-3 のタイミングの強さ、自動補正の細かさ、「詳細」のタイミングの強さは変わらない (復旧も
/// `reset_for_replacement` を通る)。 提案のダイアログの表示中は部品を操作できないため、値は直接置く。
#[test]
fn f141_recovering_keeps_the_timing_settings() {
    let (mut fixture, _folder) = a8_start("a-f141-keep", Opts::new());
    let app = fixture.harness.state_mut();
    app.set_timing_strengths_for_test(TimingStrength::Weak, 30);
    app.set_correction_resolution_for_test(BeatResolution::Sixteenth);
    fixture.harness.run();
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2, "復旧した");
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Weak);
    assert_eq!(
        fixture.app().correction_resolution(),
        BeatResolution::Sixteenth
    );
    assert_eq!(fixture.app().timing_percent(), 30);
}

/// f064 (ST3): 表示設定の `status` が `false` の自動保存から復旧しても、ステータス表示が描かれる。 その後に「新規プロジェクト」にしても描かれる。
#[test]
fn st3_recovering_with_status_false_still_draws_the_status_bar() {
    let mut fixture = AutoFixture::start(
        "a-st3",
        Opts::new().before(|tmp, root| {
            let folder = make_leftover(tmp, root, &song_spec(tmp, 1000));
            // 書き出した値は true。 以前の版が隠した状態で保存した自動保存を模して false に書き換える
            edit_project(&folder, |text| set_value(text, "status", "false"));
        }),
    );
    fixture.harness.run();
    assert!(fixture.proposal_shown());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2, "開ける");
    assert!(fixture.app().layout().status.is_some());

    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存しない");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.app().layout().status.is_some());
}

/// f064 (ST4): `status` が `false` のプロジェクトを開いて編集すると、自動保存した `project.json` の `status` は `true`。
#[test]
fn st4_an_autosave_writes_status_true() {
    let mut fixture = AutoFixture::new("a-st4");
    let source = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "p", &[&source], &[]);
    edit_project(&dir, |text| set_value(text, "status", "false"));
    fixture.open_dir(&dir);
    fixture.toggle_panel("右ペイン");
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 1);

    let text = std::fs::read_to_string(fixture.folder().join("project.json")).unwrap();
    assert!(text.contains("\"status\": true"), "{text}");
    assert!(text.contains("\"track_list\": true"), "{text}");
    assert!(text.contains("\"inspector\": false"), "{text}");
}

#[test]
fn a8b_a_failed_forced_autosave_keeps_the_original_folder() {
    let fs = AutoFs::new();
    fs.fail(AOp::WriteFile, "");
    let (mut fixture, folder) = a8_start("a-a8b", Opts::new().fs(&fs));
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2, "開ける");
    fixture.harness.run();
    assert_eq!(fixture.failure_lines(), [fixture.write_failure_text()]);
    assert!(folder.join("project.json").exists(), "元のフォルダは残る");
    assert!(lock_is_free(&folder.join("session.lock")));
}

#[test]
fn a12_a_broken_project_json_shows_only_the_corrupt_autosave_sentence() {
    let leftover: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&leftover);
    let mut fixture = AutoFixture::start(
        "a-a12",
        Opts::new().before(move |tmp, root| {
            let folder = make_leftover(tmp, root, &Spec::new(1000, 1000));
            std::fs::write(folder.join("project.json"), "broken").unwrap();
            *recorded.lock().unwrap() = Some(folder);
        }),
    );
    fixture.harness.run();
    let folder = leftover.lock().unwrap().take().unwrap();
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.error_messages(), [BROKEN]);
    fixture.step_until("フォルダが消えない", |_| !folder.exists());
    assert_eq!(fixture.track_count(), 0);
    assert!(!fixture.proposal_shown());
}

/// A16: 復旧するセッションのソースの読み取りを止めて、「復旧する」を押す。
fn a16_start(label: &str) -> (AutoFixture, PathBuf, Arc<StopHandle>) {
    let (fixture, folder, _source_fs, stop) = recovering_scene(label);
    (fixture, folder, stop)
}

/// `a16_start` の場面に、保存などを止めるための、セッションに差した `ScriptFs` を添える。
pub(super) fn recovering_scene(
    label: &str,
) -> (AutoFixture, PathBuf, Arc<ScriptFs>, Arc<StopHandle>) {
    let source_fs = ScriptFs::new();
    let (mut fixture, folder) = a8_start(label, Opts::new().source_fs(&source_fs));
    let stop = fixture.guard(source_fs.stop(SrcOp::OpenRead, "sine.wav"));
    fixture.recover();
    stop.wait_arrived();
    fixture.harness.run();
    (fixture, folder, source_fs, stop)
}

/// f187: 保存に続く新規は、保存の最中に復旧の提案の画面が出ていても、それを待たずに進む。 起動の後の画面の操作では
/// 提案の画面を出したまま新規を選べないので、保存を止めた後に、残ったセッションのある自動保存を組み込む。
#[test]
fn f187_a_new_project_after_a_save_does_not_wait_for_the_proposal() {
    let (mut fixture, fs) = saved_scene("a-f187-proposal");
    let stop = fixture.save_then(&fs, Entrance::New);
    let root = fixture.tmp.path().join("autosave");
    make_leftover(&fixture.tmp, &root, &Spec::new(1000, 1000));
    startup::start_autosave(
        fixture.session_mut(),
        root,
        FakeClock::new(0),
        Arc::new(RealAutosaveFs),
        PID,
    );
    fixture.harness.run();
    assert!(fixture.has_label(QUESTION), "前提: 提案の画面");

    fixture.finish_save(&stop);

    assert_eq!(fixture.track_count(), 0, "新規に進む");
}

#[test]
fn a16_a_cancelling_the_recovery_keeps_the_document_and_the_original() {
    let (mut fixture, folder, stop) = a16_start("a-a16a");
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを開いています: song.voxproj "),
        // 1 つのソースのハッシュの計算を始める前の進捗: (1 ÷ 2) × 100 = 50 (f006 の S47 と同じ分母。 ソース数 + 1)
        ["プロジェクトを開いています: song.voxproj 50%"]
    );
    assert!(fixture.has_button("キャンセル"));
    fixture.click_button("キャンセル");
    stop.release();
    fixture.step_until("復旧のジョブが終わらない", |f| {
        !f.session().recovery_in_progress()
    });
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題")
    );
    assert!(folder.join("project.json").exists(), "元のフォルダは残る");
    assert!(lock_is_free(&folder.join("session.lock")));
    assert_eq!(fixture.count(), 0);
}

#[test]
fn a16_b_a_track_loaded_while_the_recovery_runs_stays_after_cancelling() {
    let (mut fixture, folder, stop) = a16_start("a-a16b");
    let path = fixture.write_a();
    fixture.start_load("カラオケ音源", &path);
    fixture.step_until("読み込みが終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Load)
    });
    assert_eq!(
        fixture.track_count(),
        1,
        "止まっている間に読み込んだトラックが加わる"
    );
    fixture.click_button("キャンセル");
    stop.release();
    fixture.step_until("復旧のジョブが終わらない", |f| {
        !f.session().recovery_in_progress()
    });
    assert_eq!(fixture.track_count(), 1, "`sine` のトラックが残る");
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );
    assert!(folder.join("project.json").exists());
    assert!(lock_is_free(&folder.join("session.lock")));
}

#[test]
fn a37_the_job_row_of_an_untitled_recovery_is_named_untitled() {
    let source_fs = ScriptFs::new();
    let leftover: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&leftover);
    let mut fixture = AutoFixture::start(
        "a-a37",
        Opts::new().source_fs(&source_fs).before(move |tmp, root| {
            *recorded.lock().unwrap() = Some(make_leftover(tmp, root, &Spec::new(1000, 1000)));
        }),
    );
    fixture.harness.run();
    let stop = fixture.guard(source_fs.stop(SrcOp::OpenRead, "sine.wav"));
    fixture.recover();
    stop.wait_arrived();
    fixture.harness.run();
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを開いています: 無題 "),
        ["プロジェクトを開いています: 無題 50%"]
    );
    assert!(fixture.has_button("キャンセル"));
}

/// 2 つの残ったセッション (saved_at 2000 と 1000) で起動する。 `edit` が 2000 のフォルダを書き換える。
fn two_leftovers(
    label: &str,
    opts: Opts,
    edit: impl FnOnce(&Path) + 'static,
) -> (AutoFixture, Vec<PathBuf>) {
    let folders: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&folders);
    let mut fixture = AutoFixture::start(
        label,
        opts.before(move |tmp, root| {
            let newest = make_leftover(tmp, root, &song_spec(tmp, 2000));
            edit(&newest);
            let older = make_leftover(tmp, root, &song_spec(tmp, 1000));
            let mut all = recorded.lock().unwrap();
            all.push(newest);
            all.push(older);
        }),
    );
    fixture.harness.run();
    let all = folders.lock().unwrap().clone();
    (fixture, all)
}

#[test]
fn a17_a_newer_version_is_reported_and_kept_and_the_next_is_proposed() {
    let (mut fixture, folders) = two_leftovers("a-a17", Opts::new(), |folder| {
        super::project::edit_project(folder, |text| {
            super::project::set_value(text, "schema_version", "10")
        });
    });
    assert_eq!(
        fixture.proposal_time(),
        ["自動保存した日時: 1970-01-01 00:33:20"]
    );
    fixture.recover();
    fixture.step_until("復旧のジョブが終わらない", |f| {
        !f.session().recovery_in_progress()
    });
    assert_eq!(
        fixture.error_messages(),
        [newer_version_message(&folders[0])]
    );
    assert!(
        folders[0].join("project.json").exists(),
        "2000 のフォルダは残る"
    );
    fixture.step_until("次の提案が出ない", |f| {
        f.has_label("自動保存した日時: 1970-01-01 00:16:40")
    });
    assert_eq!(fixture.track_count(), 0);
}

#[test]
fn a39_the_error_window_can_be_closed_while_the_proposal_is_shown() {
    let (mut fixture, _folders) = two_leftovers("a-a39", Opts::new(), |folder| {
        super::project::edit_project(folder, |text| {
            super::project::set_value(text, "schema_version", "10")
        });
    });
    fixture.recover();
    fixture.step_until("次の提案が出ない", |f| {
        f.has_label("自動保存した日時: 1970-01-01 00:16:40")
    });
    assert_eq!(
        fixture.error_messages().len(),
        1,
        "「エラー」ウィンドウの文が出ている"
    );
    fixture.click_button("閉じる");
    assert!(
        fixture.error_messages().is_empty(),
        "「エラー」ウィンドウが閉じる"
    );
    assert!(fixture.proposal_shown(), "提案のダイアログは出たまま");
    assert_eq!(
        fixture.proposal_time(),
        ["自動保存した日時: 1970-01-01 00:16:40"]
    );
}

#[test]
fn a23_an_edit_during_a_failing_recovery_is_kept_and_no_other_proposal_follows() {
    let source_fs = ScriptFs::new();
    let (mut fixture, folders) =
        two_leftovers("a-a23", Opts::new().source_fs(&source_fs), |folder| {
            std::fs::write(folder.join("project.json"), "broken").unwrap()
        });
    let stop = fixture.guard(source_fs.stop(SrcOp::OpenRead, "project.json"));
    fixture.recover();
    stop.wait_arrived();
    let path = fixture.write_a();
    fixture.start_load("カラオケ音源", &path);
    fixture.step_until("読み込みが終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Load)
    });
    stop.release();
    fixture.step_until("復旧のジョブが終わらない", |f| {
        !f.session().recovery_in_progress()
    });
    assert_eq!(fixture.error_messages(), [BROKEN]);
    assert_eq!(fixture.track_count(), 1, "読み込んだトラックが残る");
    assert!(!fixture.proposal_shown(), "2 つ目の提案は出ない");
    fixture.step_until("2000 のフォルダが消えない", |_| {
        !folders[0].exists()
    });
    assert!(folders[1].exists(), "1000 のフォルダは残る");
    assert!(lock_is_free(&folders[1].join("session.lock")));
}

#[test]
fn a32_an_untitled_recovery_has_no_project_name_and_ctrl_s_asks_for_a_folder() {
    let mut fixture = AutoFixture::start(
        "a-a32",
        Opts::new().before(|tmp, root| {
            make_leftover(tmp, root, &Spec::new(1000, 1000));
        }),
    );
    fixture.harness.run();
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );
    fixture.ctrl_s();
    assert_eq!(fixture.dialog.save_calls(), 1);
}

#[test]
fn a36_a_recovered_project_stays_changed_after_undo_and_redo() {
    let (mut fixture, _folder) = a8_start("a-a36", Opts::new());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    for _ in 0..2 {
        fixture.edit_menu("元に戻す");
    }
    for _ in 0..2 {
        fixture.edit_menu("やり直す");
    }
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj (未保存の変更あり)")
    );
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM), "確認のダイアログが出る");
}

#[test]
fn a43_the_unsaved_state_ends_with_a_new_project_or_an_opened_one() {
    // (a) 新規プロジェクト
    let (mut fixture, _folder) = a8_start("a-a43a", Opts::new());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存しない");
    fixture.wait_reopen();
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題")
    );

    // (b) 別のプロジェクトを開く
    let (mut fixture, _folder) = a8_start("a-a43b", Opts::new());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    let a = fixture.write_a();
    let s4 = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    fixture.dialog.push_folder(Some(s4));
    fixture.file_item("開く…");
    fixture.click_button("保存しない");
    fixture.wait_jobs_and_reopen();
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: s4a.voxproj")
    );
}

#[test]
fn a46_closing_during_a_recovery_keeps_the_original_folder() {
    let (mut fixture, folder, stop) = a16_start("a-a46");
    let before = snapshot(&folder);
    let own = fixture.folder();
    // 止まった読み取りは、閉じる処理がジョブを待つ前に再開する (どちらの順でも結果は同じ)
    let releaser = Arc::clone(&stop);
    let thread = std::thread::spawn(move || releaser.release());
    assert!(fixture.close_exits(), "アプリは終了する");
    thread.join().unwrap();
    assert_eq!(snapshot(&folder), before, "中のファイルの全バイトが同じ");
    assert!(lock_is_free(&folder.join("session.lock")));
    assert!(!own.exists(), "このセッションのフォルダは残っていない");
}

#[test]
fn a38_closing_while_a_forced_autosave_waits_does_not_start_it() {
    let fs = AutoFs::new();
    let source_fs = ScriptFs::new();
    let (mut fixture, folder) = a8_start("a-a38", Opts::new().fs(&fs).source_fs(&source_fs));
    let before = snapshot(&folder);
    let own = fixture.folder();
    let open_stop = fixture.guard(source_fs.stop(SrcOp::OpenRead, "sine.wav"));
    fixture.clock.set(s(10));
    fixture.recover();
    open_stop.wait_arrived();
    // 止まっている間に L1 の WAV を読み込み (起動直後のドキュメントへの変更)、80 秒の判定で通常の自動保存を始めて止める
    let path = fixture.write_a();
    fixture.start_load("カラオケ音源", &path);
    fixture.step_until("読み込みが終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Load)
    });
    let write_stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(80));
    write_stop.wait_arrived();
    open_stop.release();
    fixture.step_until("開くジョブが終わらない", |f| {
        f.session().recovery_in_progress() && !f.session().is_opening()
    });
    assert_eq!(fixture.count(), 0);
    assert_eq!(fixture.attempts(), 1, "強制の自動保存はまだ始まらない");

    // ウィンドウを閉じる。 確認のダイアログでは「保存しない」
    fixture.request_close();
    let commands = fixture.click_button_commands("保存しない");
    assert!(!AutoFixture::closes(&commands), "{commands:?}");
    let waiting = fixture.commands_over(3);
    assert!(
        !AutoFixture::closes(&waiting),
        "書き込み中の自動保存を待つ: {waiting:?}"
    );
    assert!(folder.exists(), "元のセッションのフォルダは残る");

    write_stop.release();
    let commands = fixture.commands_until("書き込みの後に終了に進まない", |_| {
        !own.exists()
    });
    assert!(
        AutoFixture::closes(&commands) || AutoFixture::closes(&fixture.commands_over(2)),
        "{commands:?}"
    );
    assert_eq!(fixture.attempts(), 1, "強制の自動保存は始めない");
    assert!(!own.exists(), "このセッションのフォルダは消える");
    assert_eq!(snapshot(&folder), before, "元のフォルダの全バイトが同じ");
    assert!(lock_is_free(&folder.join("session.lock")));
}

#[test]
fn recovering_with_an_unreadable_history_opens_without_history_and_says_so() {
    let (mut fixture, folder) = a8_start("a-unreadable-history", Opts::new());
    std::fs::write(folder.join("history.bin"), b"broken").unwrap();
    // 提案を出した後に書き換えても、読み込みのときに検査される
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    assert!(fixture.has_label(LOST_HISTORY));
    assert!(!fixture.session().can_undo());
    let _ = UNSAVED;
}

// ---- A26、A28、A31、A41、A44: 再リンク・編集履歴・強制の自動保存・削除の最中の起動・基準時刻 ----

/// `project.json` の中の `"volume_db"` の数 (トラックの数)。
fn track_count_in(folder: &Path) -> usize {
    std::fs::read_to_string(folder.join("project.json"))
        .unwrap()
        .matches("\"volume_db\"")
        .count()
}

/// A26: f006 の S14 と同じ状態 (`a.wav` が参照切れの 2 トラックのプロジェクト) を 0 秒に開いて完了させる。
/// 一時フォルダに `copies\a-copy.wav` (`a.wav` と同じ内容) も書き、そのパスを返す。
fn a26_start(label: &str) -> (AutoFixture, PathBuf) {
    let mut fixture = AutoFixture::new(label);
    let a = fixture.write_a();
    let other = fixture.tmp.write("q.wav", &wav_f32(1, 48000, &[0.25]));
    let project = make_project(fixture.tmp.path(), "two", &[&a, &other], &[]);
    std::fs::remove_file(&a).unwrap();
    fixture.open_dir(&project);
    assert_eq!(fixture.track_count(), 2);
    let copy_dir = fixture.tmp.path().join("copies");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy = copy_dir.join("a-copy.wav");
    std::fs::write(&copy, l1_wav()).unwrap();
    (fixture, copy)
}

#[test]
fn a26_a_completed_relink_is_a_change_and_the_new_path_is_written() {
    let (mut fixture, copy) = a26_start("a-a26a");
    fixture.show_detail();
    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 1);
    let first = std::fs::read_to_string(fixture.folder().join("project.json")).unwrap();
    assert!(!first.contains("a-copy.wav"), "{first}");

    fixture.at(s(70));
    fixture.click_row(0);
    fixture.dialog.push(Some(copy));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    fixture.settle();
    assert_eq!(fixture.count(), 1, "再リンクだけでは書かない");

    fixture.tick_at(s(120));
    assert_eq!(fixture.count(), 2);
    let text = std::fs::read_to_string(fixture.folder().join("project.json")).unwrap();
    assert!(text.contains("a-copy.wav"), "{text}");
}

#[test]
fn a26_b_without_a_relink_nothing_is_written_at_120_seconds() {
    let (mut fixture, _copy) = a26_start("a-a26b");
    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 1);
    fixture.tick_at(s(120));
    assert_eq!(fixture.count(), 1);
}

#[test]
fn a28_a_history_from_a_later_autosave_opens_without_history_and_says_so() {
    // 2 回目の自動保存で `history.bin` を書いた後、`project.json` を書く前に落ちた状態:
    // `history.bin` だけが、音量の変更を 1 回多く含む
    let leftover: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&leftover);
    let mut fixture = AutoFixture::start(
        "a-a28",
        Opts::new().before(move |tmp, root| {
            let folder = make_leftover(tmp, root, &song_spec(tmp, 1000));
            let later = Spec {
                volumes: vec![(1, -3.0), (2, -6.0), (1, -9.0)],
                ..song_spec(tmp, 1000)
            };
            let other = make_leftover(tmp, &tmp.path().join("later-root"), &later);
            std::fs::copy(other.join("history.bin"), folder.join("history.bin")).unwrap();
            *recorded.lock().unwrap() = Some(folder);
        }),
    );
    fixture.harness.run();
    assert!(fixture.proposal_shown());
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2);
    assert!(fixture.has_label(LOST_HISTORY));
    assert!(!fixture.session().can_undo(), "Undo できない");
}

/// A31 の手順の前半: 10 秒に「復旧する」を押して開くジョブを止め、20 秒に L1 の WAV を読み込み、80 秒の判定で
/// 通常の自動保存を始めて書き込みを止め、開くジョブを再開して完了させる。 (画面, 元のセッションのフォルダ,
/// 自分のセッションのフォルダ, 通常の書き込みの停止) を返す。
fn a31_start(label: &str) -> (AutoFixture, PathBuf, PathBuf, Arc<StopHandle>) {
    let fs = AutoFs::new();
    let source_fs = ScriptFs::new();
    let (mut fixture, folder) = a8_start(label, Opts::new().fs(&fs).source_fs(&source_fs));
    let own = fixture.folder();
    let open_stop = fixture.guard(source_fs.stop(SrcOp::OpenRead, "sine.wav"));
    fixture.clock.set(s(10));
    fixture.recover();
    open_stop.wait_arrived();
    fixture.at(s(20));
    let path = fixture.write_a();
    fixture.start_load("カラオケ音源", &path);
    fixture.step_until("読み込みが終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Load)
    });
    let write_stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(80));
    write_stop.wait_arrived();
    open_stop.release();
    fixture.step_until("開くジョブが終わらない", |f| {
        !f.session().is_opening()
    });
    (fixture, folder, own, write_stop)
}

#[test]
fn a31_the_forced_autosave_waits_for_the_normal_write_and_then_removes_the_original() {
    let (mut fixture, folder, own, write_stop) = a31_start("a-a31");
    assert_eq!(fixture.count(), 0);
    assert_eq!(fixture.attempts(), 1, "強制の自動保存はまだ始まらない");
    assert!(folder.exists(), "元のセッションのフォルダは残る");

    write_stop.release();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.count(), 2, "通常の後に強制の自動保存が行われる");
    assert_eq!(
        track_count_in(&own),
        2,
        "最後の project.json は復旧したドキュメント"
    );
    fixture.step_until("元のフォルダが消えない", |_| !folder.exists());
}

#[test]
fn a44_the_forced_autosave_moves_the_base_time_to_when_it_started() {
    let (mut fixture, _folder) = a8_start("a-a44", Opts::new());
    fixture.clock.set(s(10));
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.count(), 1, "10 秒に強制の自動保存");
    fixture.at(s(20));
    fixture.set_volume(-12.0);

    fixture.at(ms(69_999));
    fixture.settle();
    assert_eq!(fixture.count(), 1, "69.999 秒では書かない");
    fixture.at(s(70));
    fixture.settle();
    assert_eq!(fixture.count(), 2, "70.000 秒で書く");
}

#[test]
fn a41_a_second_app_does_not_touch_a_session_that_is_being_removed() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-a41", Opts::new().fs(&fs));
    fixture.load_a();
    fixture.at(s(10));
    fixture.set_volume(-6.0);
    fixture.tick_at(s(60));
    assert_eq!(fixture.count(), 1);
    let folder = fixture.folder();
    let root = fixture.root.clone();

    // `project.json` を消した直後 (次の `history.bin` の削除の前) で止める
    let stop = fixture.guard(fs.stop(AOp::RemoveFile, "history.bin"));
    let waiter = Arc::clone(&stop);
    let removing = folder.clone();
    // アプリ 2 は、止まっている間に別のスレッドで起動して調べる (アプリ 1 の閉じる処理が UI スレッドを止めるため)
    let second = std::thread::spawn(move || {
        waiter.wait_arrived();
        let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let before = snapshot(&removing);
            let mut app2 = AutoFixture::start("a-a41-2", Opts::new().root(root));
            app2.harness.run();
            assert!(!app2.proposal_shown(), "アプリ 2 の起動で提案は出ない");
            assert!(
                !lock_is_free(&removing.join("session.lock")),
                "アプリ 1 の session.lock を開けない"
            );
            assert_eq!(snapshot(&removing), before, "アプリ 2 は触らない");
        }));
        waiter.release();
        if let Err(panic) = checked {
            std::panic::resume_unwind(panic);
        }
    });
    fixture.request_close();
    let commands = fixture.click_button_commands("保存しない");
    second.join().unwrap();
    fixture.step_until("アプリ 1 のフォルダが消えない", |_| {
        !folder.exists()
    });
    assert!(
        AutoFixture::closes(&commands) || AutoFixture::closes(&fixture.commands_over(2)),
        "{commands:?}"
    );
}

// ---- 終了の待ちの間は編集を受け付けない ----

/// 保存済みのプロジェクトで音量を変え、自動保存の書き込みを止めた場面。 この後の閉じる要求は、返した停止を放すまで
/// 終了の待ちになる。
pub(super) fn stopped_write_scene(label: &str) -> (AutoFixture, Arc<StopHandle>) {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start(label, Opts::new().fs(&fs));
    fixture.load_a();
    fixture.click_row(0);
    fixture.set_volume(2.0);
    fixture.save_as("p0");
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(60));
    stop.wait_arrived();
    (fixture, stop)
}

#[test]
fn input_is_ignored_while_the_shutdown_waits_for_a_stopped_write() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-wait-input", Opts::new().fs(&fs));
    fixture.show_detail();
    fixture.load_a();
    fixture.click_row(0);
    fixture.set_volume(2.0);
    fixture.save_as("p0");
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(60));
    stop.wait_arrived();
    let history = fixture.history();

    fixture.push_close();
    fixture.harness.step();
    let commands = fixture.last_commands();
    assert!(
        commands.contains(&ViewportCommand::CancelClose),
        "{commands:?}"
    );

    // Ctrl+Z (元に戻す) は効かない
    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run_steps(2);
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.history(), history);
    // インスペクターの音量のスライダーのドラッグは効かない
    let start = fixture.volume_slider_at((2.0 + 60.0) / 66.0);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run_steps(2);
    let moved = fixture.volume_slider_at((-20.0 + 60.0) / 66.0);
    fixture.harness.hover_at(moved);
    fixture.harness.run_steps(2);
    fixture.harness.drop_at(moved);
    fixture.harness.run_steps(2);
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().is_dirty(), "待っている間に編集されない");

    stop.release();
    let commands = fixture.commands_until("書き込みの後に終了に進まない", |f| {
        !f.session().autosave_in_flight()
    });
    assert!(
        AutoFixture::closes(&commands) || AutoFixture::closes(&fixture.commands_over(3)),
        "{commands:?}"
    );
}

/// G7: 終了の待ちの最中 (止めた書き込みを待っている間)。 保存済みのプロジェクトで音量 2.0 に変えた後、待ちの間に
/// セッションの API で元に戻し、やり直せて、保存されていない変更がある状態にする (終了の待ちの間は、画面の操作で
/// 編集も保存もできない)。 履歴は「読み込み」が元に戻せ、「音量 2.0」がやり直せる。
fn g7_shutdown_wait_with_redo_and_unsaved_change(label: &str) -> (AutoFixture, Arc<StopHandle>) {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start(label, Opts::new().fs(&fs));
    fixture.load_a();
    fixture.click_row(0);
    fixture.set_volume(2.0);
    fixture.save_as("p0");
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(60));
    stop.wait_arrived();
    fixture.push_close();
    fixture.harness.step();
    assert!(
        fixture
            .last_commands()
            .contains(&ViewportCommand::CancelClose)
    );

    assert!(fixture.session_mut().undo());
    fixture.harness.run_steps(2);
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.history(), 1);
    assert!(fixture.session().can_redo());
    assert!(fixture.session().is_dirty());
    assert!(!fixture.session().is_saving());
    (fixture, stop)
}

#[test]
fn g7_ctrl_y_does_nothing_while_the_shutdown_waits() {
    let (mut fixture, stop) = g7_shutdown_wait_with_redo_and_unsaved_change("a-g7c");

    fixture.harness.key_press_modifiers(CTRL, Key::Y);
    fixture.harness.run_steps(2);

    assert!(
        fixture.session().autosave_in_flight(),
        "キーを押したあとも、止めた書き込みを待つ終了の待ちにある"
    );
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.history(), 1);
    assert!(fixture.session().can_redo());
    stop.release();
}

#[test]
fn g7_ctrl_s_does_not_save_while_the_shutdown_waits() {
    let (mut fixture, stop) = g7_shutdown_wait_with_redo_and_unsaved_change("a-g7d");

    fixture.ctrl_s();
    fixture.harness.run_steps(2);

    assert!(
        fixture.session().autosave_in_flight(),
        "キーを押したあとも、止めた書き込みを待つ終了の待ちにある"
    );
    assert!(!fixture.session().is_saving());
    assert!(fixture.session().is_dirty(), "保存が始まっていない");
    // 保存用のダイアログは、準備で「名前を付けて保存」を選んだ 1 回だけ
    assert_eq!(fixture.dialog.save_calls(), 1);
    stop.release();
}

/// M9 (f023): 終了の待ちの間は、メニューのボタンを押しても項目が開かず、何も起きない。
#[test]
fn m9_menu_is_disabled_while_shutting_down() {
    let (mut fixture, stop) = g7_shutdown_wait_with_redo_and_unsaved_change("a-m9");
    let history = fixture.history();

    for (menu, item) in [
        ("ファイル", "終了"),
        ("編集", "やり直す"),
        ("トラック", "トラックを削除"),
    ] {
        fixture.click_menu(menu);
        assert!(
            fixture.menu_item(item).is_none(),
            "終了の待ちの間は「{menu}」が開かない"
        );
    }
    fixture.harness.run_steps(2);

    assert!(
        fixture.session().autosave_in_flight(),
        "メニューを押したあとも、止めた書き込みを待つ終了の待ちにある"
    );
    assert_eq!(fixture.history(), history);
    assert!(fixture.session().can_redo(), "やり直しが実行されない");
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.track_count(), 1);
    assert!(!fixture.has_label(CONFIRM));
    assert!(
        !fixture.commands_over(2).contains(&ViewportCommand::Close),
        "書き込みが終わるまで閉じない"
    );
    stop.release();
}

/// f132: 終了の待ちの間は、「テンポと拍子」の画面の部品も操作できない (ウィンドウは別の層で、画面全体を無効にする
/// `ui.disable()` が効かない)。
#[test]
fn the_tempo_window_is_disabled_while_shutting_down() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-tempo-wait", Opts::new().fs(&fs));
    fixture.load_a();
    fixture.set_bpm(0.0, 120.0);
    fixture.save_as("p0");
    fixture.press("120 BPM");
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(60));
    stop.wait_arrived();
    let history = fixture.history();
    fixture.push_close();
    fixture.harness.step();
    assert!(
        fixture
            .last_commands()
            .contains(&ViewportCommand::CancelClose)
    );
    fixture.harness.run_steps(2);

    let parts = [
        (Role::TextInput, "BPM"),
        (Role::ComboBox, "拍子"),
        (Role::Button, "半分にする"),
        (Role::Button, "2 倍にする"),
        (Role::Button, "再生位置を小節の頭にする"),
        (Role::Button, "再生位置からテンポを変える"),
    ];
    for (role, name) in parts {
        assert!(
            fixture.part(role, name).accesskit_node().is_disabled(),
            "{name}"
        );
    }
    // 押しても打っても何も変わらない
    fixture.part(Role::Button, "半分にする").click();
    fixture.harness.run_steps(2);
    fixture.part(Role::TextInput, "BPM").click();
    fixture.harness.run_steps(2);
    fixture.harness.key_press_modifiers(CTRL, Key::A);
    fixture.harness.event(egui::Event::Text("100".to_string()));
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run_steps(4);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().is_dirty());
    assert!(
        fixture.session().autosave_in_flight(),
        "操作したあとも、止めた書き込みを待つ終了の待ちにある"
    );
    stop.release();
}

/// f132: 拍子の一覧を開いたまま終了の待ちに入ると、一覧の項目を押しても拍子は変わらない (一覧はウィンドウとは別の
/// 層で、ウィンドウを無効にしても押せる)。
#[test]
fn the_open_time_signature_list_changes_nothing_while_shutting_down() {
    let fs = AutoFs::new();
    let mut fixture = AutoFixture::start("a-tempo-list", Opts::new().fs(&fs));
    fixture.load_a();
    fixture.set_bpm(0.0, 120.0);
    fixture.save_as("p0");
    fixture.press("120 BPM");
    let stop = fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
    fixture.at(s(60));
    stop.wait_arrived();
    let combo = fixture.combo_node("拍子");
    assert!(combo.is_some(), "拍子の選択がある");
    if let Some(combo) = combo {
        combo.click();
    }
    fixture.harness.run_steps(3);
    let history = fixture.history();

    fixture.push_close();
    fixture.harness.step();
    assert!(
        fixture
            .last_commands()
            .contains(&ViewportCommand::CancelClose)
    );
    fixture.harness.run_steps(2);
    let choice = fixture
        .popup_choices()
        .into_iter()
        .find(|node| node.accesskit_node().label().as_deref() == Some("3/4"));
    assert!(choice.is_some(), "終了の待ちの間も、一覧は残る");
    if let Some(choice) = choice {
        choice.click();
    }
    fixture.harness.run_steps(3);

    assert_eq!(fixture.history(), history);
    assert_eq!(
        fixture.session().document().tempo().time_signature,
        TimeSignature::FourFour
    );
    assert!(
        fixture.session().autosave_in_flight(),
        "押したあとも、止めた書き込みを待つ終了の待ちにある"
    );
    stop.release();
}

/// f078 の U2: 復旧しても、「比較して聴く」の設定 (UI の状態) は変わらない。
#[test]
fn u2_recovering_keeps_the_compare_settings() {
    let (mut fixture, _folder) = a8_start("a-cmp-u2", Opts::new());
    fixture
        .session_mut()
        .set_compare_target(vox_core::CompareTarget::Uncorrected);
    fixture.session_mut().set_split_compare(true);
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2, "復旧した");
    assert_eq!(
        fixture.session().compare_target(),
        vox_core::CompareTarget::Uncorrected
    );
    assert!(fixture.session().split_compare());
}
