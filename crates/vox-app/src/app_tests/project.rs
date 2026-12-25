//! プロジェクトの「ファイル」メニュー・確認のダイアログ・ステータス表示・エラーの文・参照切れと再リンクの画面の
//! テスト (feature doc f006 の `## テスト` の U1〜U18 と、ステータス表示・「エラー」ウィンドウ・レーンの文を
//! 期待値に含む S の行、受け入れ条件 5 の f003 の U10 の再実行)。
//!
//! 期待値は feature doc の表の literal。 ファイルは一時フォルダに書く。 止まる・失敗する偽のファイル操作は
//! `ScriptFs` で差し込み、同期は `StopHandle` (チャンネルと条件変数) と、状態の変化を待つ描画で取る
//! (待ちの上限は止まったテストを失敗させるためだけに使い、正しさのために sleep しない)。

// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::sync::atomic::AtomicU64;

use eframe::egui::{Key, ViewportCommand, ViewportEvent, ViewportId};
use vox_core::{
    AnalysisFrames, AnalysisHash, Cents, Command, FrameClass, NoteId, Seconds, TrackId,
    ViewSettings, VocalAnalysis,
};

use super::*;
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
use vox_testkit::wav_f32;

/// 編集履歴なしで開いたときのステータス表示の文。
pub(super) const LOST_HISTORY: &str = "編集履歴を読み込めなかったため、編集履歴なしで開きました。";
/// 未保存の変更の確認のダイアログの文。
pub(super) const CONFIRM: &str = "変更を保存しますか?";
pub(super) const UNSAVED: &str = " (未保存の変更あり)";

pub(super) fn cannot_open_message(path: &Path) -> String {
    format!(
        "「{}」はプロジェクトとして開けません。project.json が見つからないか、壊れています。",
        path.display()
    )
}

pub(super) fn newer_version_message(path: &Path) -> String {
    format!(
        "「{}」は新しいバージョンの Utattemix で保存されたため開けません。Utattemix を更新してください。",
        path.display()
    )
}

fn save_failed_message(path: &Path) -> String {
    format!(
        "プロジェクトを「{}」に保存できませんでした。保存先に書き込めるか、ディスクの空き容量を確かめてください。前回保存した内容は変わっていません。",
        path.display()
    )
}

// ---- 止まる・失敗する偽のファイル操作 ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    OpenRead,
    CreateNew,
    /// 書き込み口を閉じたファイルをディスクに書き出す (名前はファイルの名前で照合する)。
    SyncAll,
    Rename,
    RemoveFile,
    /// ファイルがあるかの確認 (失敗の規則は効かず、止める規則だけが効く)。
    Exists,
}

/// 照合するパス。 区切り文字を含まなければファイル名の一致、含めばパスの末尾の一致。
fn path_matches(path: &Path, pattern: &str) -> bool {
    if pattern.contains(['\\', '/']) {
        path.to_string_lossy().ends_with(pattern)
    } else {
        path.file_name().is_some_and(|name| name == pattern)
    }
}

/// 最初の 1 回だけ、テストが再開させるまで止まる。
pub(super) struct StopSignal {
    arrived: SyncSender<()>,
    gate: Arc<Gate>,
    fired: AtomicBool,
}

impl StopSignal {
    pub(super) fn new() -> (Arc<StopSignal>, Arc<StopHandle>) {
        let (arrived_tx, arrived_rx) = sync_channel(1);
        let gate = Gate::new();
        let handle = Arc::new(StopHandle {
            arrived: Mutex::new(arrived_rx),
            gate: Arc::clone(&gate),
        });
        let signal = Arc::new(StopSignal {
            arrived: arrived_tx,
            gate,
            fired: AtomicBool::new(false),
        });
        (signal, handle)
    }

    pub(super) fn fire(&self) {
        if !self.fired.swap(true, Ordering::SeqCst) {
            let _ = self.arrived.send(());
            self.gate.wait_open();
        }
    }
}

enum Action {
    Fail(io::ErrorKind),
    Stop(Arc<StopSignal>),
}

struct Rule {
    op: Op,
    pattern: String,
    action: Action,
    /// 残りの回数 (失敗の規則だけ。 `u64::MAX` は常に)。
    remaining: AtomicU64,
}

/// 読み取りの途中 (読み終えたバイト数が `after_bytes` になった時点) で止まる規則。
struct ReadStop {
    pattern: String,
    after_bytes: u64,
    signal: Arc<StopSignal>,
}

/// 規則に従って、止まる・失敗する偽のファイル操作。 規則のない操作は実ファイルに委ねる。
#[derive(Default)]
pub(super) struct ScriptFs {
    rules: Mutex<Vec<Rule>>,
    read_stops: Mutex<Vec<Arc<ReadStop>>>,
    calls: Mutex<Vec<(Op, PathBuf)>>,
}

impl ScriptFs {
    pub(super) fn new() -> Arc<ScriptFs> {
        Arc::new(ScriptFs::default())
    }

    /// `op` で `pattern` に合うパスの操作を、`times` 回 (`u64::MAX` なら常に) `kind` のエラーで失敗させる。
    pub(super) fn fail(&self, op: Op, pattern: &str, kind: io::ErrorKind, times: u64) {
        self.rules.lock().unwrap().push(Rule {
            op,
            pattern: pattern.to_string(),
            action: Action::Fail(kind),
            remaining: AtomicU64::new(times),
        });
    }

    /// `op` で `pattern` に合うパスの最初の操作を、テストが再開させるまで止める。
    pub(super) fn stop(&self, op: Op, pattern: &str) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.rules.lock().unwrap().push(Rule {
            op,
            pattern: pattern.to_string(),
            action: Action::Stop(signal),
            remaining: AtomicU64::new(u64::MAX),
        });
        handle
    }

    /// `pattern` に合うファイルの最初の読み取りを、`bytes` バイト読んだ後で止める。
    pub(super) fn stop_read_after(&self, pattern: &str, bytes: u64) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.read_stops.lock().unwrap().push(Arc::new(ReadStop {
            pattern: pattern.to_string(),
            after_bytes: bytes,
            signal,
        }));
        handle
    }

    /// `op` で `pattern` に合うパスの操作が呼ばれた回数 (規則で失敗・停止したものを含む)。
    pub(super) fn count(&self, op: Op, pattern: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(called, path)| *called == op && path_matches(path, pattern))
            .count()
    }

    /// 操作を記録し、規則があれば失敗させるか止める。
    fn apply(&self, op: Op, path: &Path) -> io::Result<()> {
        self.calls.lock().unwrap().push((op, path.to_path_buf()));
        let mut stop = None;
        let mut failure = None;
        {
            let rules = self.rules.lock().unwrap();
            for rule in rules.iter() {
                if rule.op != op || !path_matches(path, &rule.pattern) {
                    continue;
                }
                match &rule.action {
                    Action::Fail(kind) => {
                        let left = rule.remaining.load(Ordering::SeqCst);
                        if left == 0 {
                            continue;
                        }
                        if left != u64::MAX {
                            rule.remaining.fetch_sub(1, Ordering::SeqCst);
                        }
                        failure = Some(*kind);
                    }
                    Action::Stop(signal) => stop = Some(Arc::clone(signal)),
                }
                break;
            }
        }
        // 止まる間は、規則の表のロックを持たない
        if let Some(signal) = stop {
            signal.fire();
        }
        match failure {
            Some(kind) => Err(io::Error::new(kind, "偽のファイル操作の失敗 (テスト)")),
            None => Ok(()),
        }
    }
}

/// 読み終えたバイト数が指定の値になったら止まる入力。
struct StoppingReader {
    inner: Box<dyn ReadSeek + Send>,
    served: u64,
    stop: Arc<ReadStop>,
}

impl Read for StoppingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.served >= self.stop.after_bytes {
            self.stop.signal.fire();
            let read = self.inner.read(buf)?;
            self.served += read as u64;
            return Ok(read);
        }
        let room = usize::try_from(self.stop.after_bytes - self.served).unwrap_or(usize::MAX);
        let limit = buf.len().min(room);
        let read = self.inner.read(&mut buf[..limit])?;
        self.served += read as u64;
        Ok(read)
    }
}

impl Seek for StoppingReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl FileOps for ScriptFs {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        self.apply(Op::OpenRead, path)?;
        let real = RealFileOps.open_read(path)?;
        let stop = self
            .read_stops
            .lock()
            .unwrap()
            .iter()
            .find(|stop| path_matches(path, &stop.pattern))
            .cloned();
        match stop {
            Some(stop) => Ok(Box::new(StoppingReader {
                inner: real,
                served: 0,
                stop,
            })),
            None => Ok(real),
        }
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        self.apply(Op::CreateNew, path)?;
        RealFileOps.create_new(path)
    }

    fn sync_all(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::SyncAll, path)?;
        RealFileOps.sync_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.apply(Op::Rename, from)?;
        RealFileOps.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::RemoveFile, path)?;
        RealFileOps.remove_file(path)
    }

    fn exists(&self, path: &Path) -> bool {
        // 有無は失敗にできないので、結果は捨てる
        let _ = self.apply(Op::Exists, path);
        RealFileOps.exists(path)
    }
}

// ---- 別のセッションで作るプロジェクト ----

/// 画面を通さず、別のセッションで `sources` を歌ってみたボーカルとして順に読み込み (識別子は 1 から)、
/// 識別子 1 のトラックの音量を `volumes` の順に変えて、`<root>\<name>` に保存する。 保存先 (`.voxproj` を付けた後) を返す。
pub(super) fn make_project(root: &Path, name: &str, sources: &[&Path], volumes: &[f64]) -> PathBuf {
    make_project_undone(root, name, sources, volumes, 0)
}

/// `make_project` で、音量を変えた後に Undo を `undos` 回してから保存する (Redo できる版を持つプロジェクト)。
fn make_project_undone(
    root: &Path,
    name: &str,
    sources: &[&Path],
    volumes: &[f64],
    undos: usize,
) -> PathBuf {
    let config = SessionConfig {
        cache_dir: root.join("helper-cache"),
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir: root.join("helper-settings"),
        auto_analyze: false,
        ..SessionConfig::default()
    };
    let mut session = Session::new(config);
    for source in sources {
        session.start_load(TrackRole::CoverVocal, source.to_path_buf());
        poll_until(&mut session, |session| !session.has_running_jobs());
    }
    for &db in volumes {
        session.apply(Command::SetVolume {
            track: TrackId(1),
            db,
        });
    }
    for _ in 0..undos {
        assert!(session.undo());
    }
    let dir = root.join(name);
    assert!(session.save_project(
        dir.clone(),
        ViewSettings::default(),
        root.to_path_buf(),
        false
    ));
    poll_until(&mut session, |session| !session.is_saving());
    session.cancel_all_and_wait();
    root.join(format!("{name}.voxproj"))
}

/// `done` が真になるまで、セッションの `poll` を繰り返す (上限つき)。
pub(super) fn poll_until(session: &mut Session, done: impl Fn(&Session) -> bool) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while !done(session) {
        session.poll();
        assert!(Instant::now() < deadline, "状態が変わらない");
        std::thread::yield_now();
    }
    session.poll();
}

/// `project.json` や `history.bin` のテキストから、キー `key` の値 (最初の 1 つ) の文字列。
pub(super) fn json_field(dir: &Path, key: &str) -> String {
    let text = std::fs::read_to_string(dir.join("project.json")).expect("project.json を読める");
    let marker = format!("\"{key}\": ");
    let start = text.find(&marker).unwrap_or_else(|| {
        panic!("project.json に {key} がある: {text}");
    }) + marker.len();
    let rest = &text[start..];
    let end = rest.find([',', '\n']).unwrap_or(rest.len());
    rest[..end].trim().to_string()
}

pub(super) fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---- 画面の準備 ----

impl Fixture {
    /// `fs` を差し込んだ画面で起動する。 `fs` が止める手は、画面を捨てるときに再開する。
    pub(super) fn with_fs(label: &str, fs: Arc<ScriptFs>) -> Fixture {
        Fixture::with_config(label, move |config, _| config.fs = fs)
    }

    /// 止める手を、画面を捨てるときに再開するようにして返す。
    pub(super) fn guard(&self, handle: Arc<StopHandle>) -> Arc<StopHandle> {
        self.stops.lock().unwrap().push(Arc::clone(&handle));
        handle
    }

    /// `done` が真になるまで描画を進める (上限つき)。
    pub(super) fn step_until(&mut self, what: &str, done: impl Fn(&Fixture) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !done(self) {
            self.harness.step();
            assert!(Instant::now() < deadline, "{what}");
            std::thread::yield_now();
        }
        self.harness.run();
    }

    pub(super) fn wait_saved(&mut self) {
        self.step_until("保存が終わらない", |fixture| {
            !fixture.session().is_saving()
        });
    }

    /// 長さ 4 フレームの `a.wav` (L1) を一時フォルダに書く。
    pub(super) fn write_a(&self) -> PathBuf {
        self.tmp.write("a.wav", &l1_wav())
    }

    /// `a.wav` を歌ってみたボーカルとして読み込む。
    pub(super) fn load_a(&mut self) -> PathBuf {
        let path = self.write_a();
        self.load(&path);
        path
    }

    /// 「ファイル」メニューの項目を選ぶ (保存・開く・新規の項目。 ダイアログや保存は完了を待たない)。
    pub(super) fn file_item(&mut self, item: &str) {
        self.click_label("ファイル");
        self.click_button(item);
    }

    /// 保存用のダイアログが `<一時フォルダ>\<name>` を返すようにして「名前を付けて保存」し、保存の終わりを待つ。
    /// 保存先 (`.voxproj` を付けた後) を返す。
    pub(super) fn save_as(&mut self, name: &str) -> PathBuf {
        let dir = self.tmp.path().join(name);
        self.dialog.push_save(Some(dir));
        self.file_item("名前を付けて保存…");
        self.wait_saved();
        self.tmp.path().join(format!("{name}.voxproj"))
    }

    /// 識別子 1 のトラックの音量を変える (コマンドとして履歴に積む)。
    pub(super) fn set_volume(&mut self, db: f64) {
        self.session_mut().apply(Command::SetVolume {
            track: TrackId(1),
            db,
        });
        self.harness.run();
    }

    pub(super) fn volume(&self) -> f64 {
        self.track_at(0).volume_db
    }

    /// 「プロジェクト: 」で始まるステータス表示の行 (「プロジェクトを…」の行は含まない)。
    pub(super) fn project_line(&self) -> Option<String> {
        let lines: Vec<String> = self
            .harness
            .query_all_by_label_contains("プロジェクト: ")
            .filter_map(|node| node_text(&node))
            .filter(|text| text.starts_with("プロジェクト: "))
            .collect();
        assert!(lines.len() <= 1, "名前の行は 1 つ以下: {lines:?}");
        lines.into_iter().next()
    }

    /// 文言が `prefix` で始まるラベル。
    pub(super) fn labels_starting_with(&self, prefix: &str) -> Vec<String> {
        self.harness
            .query_all_by_label_contains(prefix)
            .filter_map(|node| node_text(&node))
            .filter(|text| text.starts_with(prefix))
            .collect()
    }

    pub(super) fn ctrl_s(&mut self) {
        self.harness.key_press_modifiers(CTRL, Key::S);
        self.harness.run();
    }

    /// 閉じる要求を出す。
    pub(super) fn push_close(&mut self) {
        self.harness
            .input_mut()
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
    }

    /// 直近の描画で出たビューポートのコマンド。
    pub(super) fn last_commands(&self) -> Vec<ViewportCommand> {
        self.harness
            .output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|output| output.commands.clone())
            .unwrap_or_default()
    }

    /// 閉じる要求を出して 1 回描画し、その描画で出たコマンドを返す。
    pub(super) fn request_close(&mut self) -> Vec<ViewportCommand> {
        self.push_close();
        self.harness.step();
        let commands = self.last_commands();
        // ダイアログの出る描画 (大きさを測る最初の描画の後) まで進める
        self.harness.run();
        commands
    }

    /// 描画を `frames` 回進めて、出たコマンドをすべて返す。
    pub(super) fn commands_over(&mut self, frames: usize) -> Vec<ViewportCommand> {
        let mut all = Vec::new();
        for _ in 0..frames {
            self.harness.step();
            all.extend(self.last_commands());
        }
        all
    }

    /// `done` が真になるまで描画を進め、その間に出たコマンドをすべて返す (上限つき)。
    pub(super) fn commands_until(
        &mut self,
        what: &str,
        done: impl Fn(&Fixture) -> bool,
    ) -> Vec<ViewportCommand> {
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut all = Vec::new();
        while !done(self) {
            self.harness.step();
            all.extend(self.last_commands());
            assert!(Instant::now() < deadline, "{what}");
            std::thread::yield_now();
        }
        all.extend(self.commands_over(2));
        all
    }

    /// ボタンを押して、その後の数フレームで出たコマンドをすべて返す。
    pub(super) fn click_button_commands(&mut self, label: &str) -> Vec<ViewportCommand> {
        let button = self.query_part(egui::accesskit::Role::Button, label);
        assert!(button.is_some(), "「{label}」のボタンが表示されている");
        if let Some(button) = button {
            button.click();
        }
        self.commands_over(4)
    }

    /// メニューの項目が無効か (メニューは開いたままにする)。
    pub(super) fn file_item_disabled(&self, item: &str) -> bool {
        self.item_disabled(item)
    }

    /// ボタンが表示されているか。
    pub(super) fn has_button(&self, label: &str) -> bool {
        self.query_part(egui::accesskit::Role::Button, label)
            .is_some()
    }
}

pub(super) fn accepts_close(commands: &[ViewportCommand]) -> bool {
    !commands.contains(&ViewportCommand::CancelClose)
}

// ---- U1〜U7、U9〜U11: メニューとステータス表示 ----

#[test]
fn u1_the_app_starts_and_the_status_shows_the_untitled_project() {
    let mut fixture = Fixture::new("p-u1");
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題")
    );
}

#[test]
fn u2_loading_a_track_marks_the_untitled_project_as_changed() {
    let mut fixture = Fixture::new("p-u2");
    fixture.load_a();
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );
}

#[test]
fn u3_saving_names_the_project_and_undo_returns_to_the_saved_version() {
    let mut fixture = Fixture::new("p-u3");
    fixture.load_a();
    fixture.save_as("song");
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj")
    );
    fixture.set_volume(-6.0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj (未保存の変更あり)")
    );
    fixture.edit_menu("元に戻す");
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj")
    );
}

#[test]
fn u4_new_project_asks_first_and_cancel_keeps_the_document() {
    let mut fixture = Fixture::new("p-u4");
    fixture.load_a();
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_count(), 1);
    fixture.click_button("キャンセル");
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_count(), 1);

    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM));
    fixture.click_button("保存しない");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題")
    );
}

#[test]
fn u5_new_project_does_not_ask_when_nothing_changed() {
    let mut fixture = Fixture::new("p-u5");
    fixture.load_a();
    fixture.save_as("song");
    assert_eq!(fixture.track_count(), 1);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_count(), 0);
}

#[test]
fn u6_ctrl_s_saves_to_the_same_folder_or_asks_for_a_folder() {
    let mut fixture = Fixture::new("p-u6");
    fixture.load_a();
    let song = fixture.save_as("song");
    assert_eq!(fixture.dialog.save_calls(), 1);
    fixture.set_volume(-6.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(
        fixture.dialog.save_calls(),
        1,
        "保存用のダイアログは出さない"
    );
    assert_eq!(json_field(&song, "volume_db"), "-6.0");

    let mut untitled = Fixture::new("p-u6b");
    untitled.load_a();
    untitled.ctrl_s();
    assert_eq!(untitled.dialog.save_calls(), 1);
}

#[test]
fn g7_ctrl_shift_s_does_not_start_saving() {
    let mut fixture = Fixture::new("p-g7");
    fixture.load_a();
    fixture.harness.key_press_modifiers(CTRL_SHIFT, Key::S);
    fixture.harness.run();
    assert_eq!(
        fixture.dialog.save_calls(),
        0,
        "Ctrl+Shift+S では保存を始めない"
    );
    assert!(!fixture.session().is_saving());

    fixture.ctrl_s();
    assert_eq!(fixture.dialog.save_calls(), 1, "Ctrl+S は保存を始める");
}

#[test]
fn g8_the_file_menu_shows_the_save_shortcut_text() {
    let mut fixture = Fixture::new("p-g8");
    fixture.click_label("ファイル");
    // 表記は `ShortcutTable` から作り、文字列は `Ctrl+S` (表記を出す項目は M8 で確かめる)
    let save = ShortcutTable::menu_text(ShortcutAction::SaveProject);
    assert_eq!(save, "Ctrl+S");
    let texts = fixture.painted_texts();
    assert_eq!(texts.iter().filter(|text| **text == save).count(), 1);
}

#[test]
fn u7_save_then_new_writes_the_change_and_clears_the_document() {
    let mut fixture = Fixture::new("p-u7");
    fixture.load_a();
    let song = fixture.save_as("song");
    fixture.set_volume(3.0);
    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存する");
    fixture.step_until("保存して新規にならない", |f| {
        f.track_count() == 0
    });
    fixture.wait_reopen();
    assert_eq!(json_field(&song, "volume_db"), "3.0");
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題")
    );
}

#[test]
fn u9_returning_the_value_by_a_new_command_is_still_a_change() {
    let mut fixture = Fixture::new("p-u9");
    fixture.load_a();
    fixture.save_as("song");
    fixture.set_volume(3.0);
    fixture.set_volume(0.0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj (未保存の変更あり)")
    );
}

#[test]
fn u10_ctrl_s_commits_the_focused_input_before_saving() {
    let mut fixture = Fixture::new("p-u10");
    fixture.show_detail();
    fixture.load_a();
    let song = fixture.save_as("song");
    fixture.click_row(0);
    let history = fixture.history();
    fixture.replace_text("名前", "vocal2");
    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(json_field(&song, "name"), "\"vocal2\"");
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj")
    );
}

#[test]
fn u11_the_menu_items_call_the_save_and_folder_dialogs() {
    let mut fixture = Fixture::new("p-u11");
    fixture.dialog.push_save(None);
    fixture.file_item("名前を付けて保存…");
    assert_eq!(fixture.dialog.save_calls(), 1);
    assert_eq!(fixture.dialog.folder_calls(), 0);
    fixture.dialog.push_folder(None);
    fixture.file_item("開く…");
    assert_eq!(fixture.dialog.folder_calls(), 1);
}

// ---- U8、U12: 確認のダイアログと元の操作 ----

#[test]
fn u8_a_closing_asks_and_cancel_keeps_the_app_running() {
    let mut fixture = Fixture::new("p-u8a");
    fixture.load_a();
    let commands = fixture.request_close();
    assert!(!accepts_close(&commands), "{commands:?}");
    assert!(fixture.has_label(CONFIRM));
    let commands = fixture.click_button_commands("キャンセル");
    assert!(!fixture.has_label(CONFIRM));
    assert!(
        !commands.contains(&ViewportCommand::Close),
        "終了しない: {commands:?}"
    );
}

#[test]
fn u8_b_cancel_on_open_keeps_the_document_and_skips_the_folder_dialog() {
    let mut fixture = Fixture::new("p-u8b");
    fixture.load_a();
    fixture.file_item("開く…");
    assert!(fixture.has_label(CONFIRM));
    fixture.click_button("キャンセル");
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.dialog.folder_calls(), 0);
}

#[test]
fn u8_c_discarding_then_opening_another_project_opens_it() {
    let mut fixture = Fixture::new("p-u8c");
    let a = fixture.write_a();
    let other = make_project(fixture.tmp.path(), "other", &[&a], &[2.0]);
    fixture.load_a();
    fixture.file_item("開く…");
    fixture.dialog.push_folder(Some(other));
    fixture.click_button("保存しない");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: other.voxproj")
    );
}

#[test]
fn u12_cancelling_the_save_dialog_abandons_the_original_operation() {
    // 一度も保存していない状態でトラックを 1 つ読み込み、保存用のダイアログがキャンセルを返す
    let mut closing = Fixture::new("p-u12a");
    closing.load_a();
    closing.request_close();
    let commands = closing.click_button_commands("保存する");
    assert_eq!(closing.dialog.save_calls(), 1);
    assert!(!commands.contains(&ViewportCommand::Close), "{commands:?}");
    assert!(
        !file_names(closing.tmp.path())
            .iter()
            .any(|n| n.ends_with(".voxproj"))
    );
    assert_eq!(closing.track_count(), 1);
    assert_eq!(
        closing.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );

    let mut new = Fixture::new("p-u12b");
    new.load_a();
    new.file_item("新規プロジェクト");
    new.click_button("保存する");
    assert_eq!(new.dialog.save_calls(), 1);
    assert_eq!(new.track_count(), 1);
    assert_eq!(
        new.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );

    let mut open = Fixture::new("p-u12c");
    open.load_a();
    open.file_item("開く…");
    open.click_button("保存する");
    assert_eq!(open.dialog.save_calls(), 1);
    assert_eq!(open.dialog.folder_calls(), 0);
    assert!(
        open.labels_starting_with("プロジェクトを開いています: ")
            .is_empty()
    );
    assert_eq!(open.track_count(), 1);
    assert_eq!(
        open.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );

    // 「保存しない」を選び、フォルダの選択がキャンセルを返す
    let mut folder = Fixture::new("p-u12d");
    folder.load_a();
    folder.file_item("開く…");
    folder.click_button("保存しない");
    assert_eq!(folder.dialog.folder_calls(), 1);
    assert!(
        folder
            .labels_starting_with("プロジェクトを開いています: ")
            .is_empty()
    );
    assert_eq!(folder.track_count(), 1);
    assert_eq!(
        folder.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );
}

#[test]
fn u13_the_confirmation_dialog_is_modal_and_escape_cancels() {
    let mut fixture = Fixture::new("p-u13");
    fixture.load_a();
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM));
    let saves = fixture.dialog.save_calls();

    // (a) Ctrl+S は何もしない
    fixture.ctrl_s();
    assert_eq!(fixture.dialog.save_calls(), saves);
    assert!(!fixture.session().is_saving());
    // (b) メニューバーの「ファイル」は開かない
    fixture.harness.get_by_label("ファイル").click();
    fixture.harness.run();
    assert!(!fixture.has_button("開く…"));
    // (c) ウィンドウを閉じる操作を受け付けず、ダイアログは 1 つのまま
    let commands = fixture.request_close();
    assert!(!accepts_close(&commands), "{commands:?}");
    assert_eq!(fixture.label_count(CONFIRM), 1);
    // (d) Esc は「キャンセル」と同じ
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );
}

#[test]
fn u13_the_dialog_has_no_close_button() {
    let mut fixture = Fixture::new("p-u13b");
    fixture.load_a();
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM));
    for button in ["×", "✕", "閉じる"] {
        assert!(!fixture.has_button(button), "{button} のボタンがない");
    }
    for button in ["保存する", "保存しない", "キャンセル"] {
        assert!(fixture.has_button(button), "{button} のボタンがある");
    }
}

/// G7: 確認のダイアログを出した状態。 履歴は「読み込み」「音量 2.0」の 2 件が元に戻せ、「音量 -6.0」が
/// やり直せる (Ctrl+Z も Ctrl+Y も、効けばドキュメントか履歴が変わる)。
fn g7_confirmation_with_undo_and_redo_available(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_a();
    fixture.set_volume(2.0);
    fixture.set_volume(-6.0);
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM));
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.session().history_len(), 2);
    assert!(fixture.session().can_undo());
    assert!(fixture.session().can_redo());
    fixture
}

#[test]
fn g7_ctrl_z_does_nothing_while_the_confirmation_dialog_is_shown() {
    let mut fixture = g7_confirmation_with_undo_and_redo_available("p-g7a");
    let version = fixture.session().current_version_id();

    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run();

    assert!(fixture.has_label(CONFIRM));
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.session().history_len(), 2);
    assert!(fixture.session().can_redo());
    assert_eq!(fixture.session().current_version_id(), version);
}

#[test]
fn g7_ctrl_y_does_nothing_while_the_confirmation_dialog_is_shown() {
    let mut fixture = g7_confirmation_with_undo_and_redo_available("p-g7b");
    let version = fixture.session().current_version_id();

    fixture.harness.key_press_modifiers(CTRL, Key::Y);
    fixture.harness.run();

    assert!(fixture.has_label(CONFIRM));
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(fixture.session().history_len(), 2);
    assert!(fixture.session().can_redo());
    assert_eq!(fixture.session().current_version_id(), version);
}

// ---- U14〜U16: 保存の最中 ----

/// 「p0」: 一時フォルダの `a.wav` のトラックを 1 つ持ち、`p0` に保存した直後 (未保存の変更なし)。
/// その後に、`project.json.tmp` の作成が止まる規則を加える。
fn p0_with_stopping_save(label: &str) -> (Fixture, Arc<ScriptFs>, Arc<StopHandle>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    fixture.load_a();
    fixture.save_as("p0");
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    (fixture, fs, stop)
}

#[test]
fn u14_repaint_is_requested_within_100ms_while_saving() {
    let (mut fixture, _fs, stop) = p0_with_stopping_save("p-u14");
    fixture.file_item("保存");
    stop.wait_arrived();
    assert!(fixture.session().is_saving());
    fixture.harness.step();
    let interval = fixture.app().requested_repaint_after();
    assert!(
        interval.is_some_and(|d| d <= Duration::from_millis(100)),
        "保存の最中: {interval:?}"
    );
    stop.release();
    fixture.wait_saved();
    fixture.harness.step();
    let interval = fixture.app().requested_repaint_after();
    assert!(
        interval.is_none_or(|d| d > Duration::from_millis(100)),
        "保存の後: {interval:?}"
    );
}

#[test]
fn u15_the_save_items_are_disabled_and_ctrl_s_does_nothing_while_saving() {
    let (mut fixture, fs, stop) = p0_with_stopping_save("p-u15");
    fixture.show_detail();
    fixture.file_item("保存");
    stop.wait_arrived();
    fixture.harness.run();
    let started = fs.count(Op::CreateNew, "project.json.tmp");
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを保存しています: "),
        ["プロジェクトを保存しています: p0.voxproj"]
    );
    assert!(
        !fixture.has_button("キャンセル"),
        "保存はキャンセルできない"
    );

    fixture.click_label("ファイル");
    for item in ["保存", "名前を付けて保存…", "新規プロジェクト", "開く…"] {
        assert!(fixture.file_item_disabled(item), "「{item}」は無効");
    }
    // メニューを閉じる
    fixture.click_label("ファイル");

    fixture.click_row(0);
    let history = fixture.history();
    fixture.replace_text("名前", "a-zz");
    fixture.ctrl_s();
    assert_eq!(
        fs.count(Op::CreateNew, "project.json.tmp"),
        started,
        "保存の開始の回数"
    );
    assert_eq!(fixture.history(), history);
    assert!(fixture.field_value("名前").ends_with("zz"));
    stop.release();
    fixture.wait_saved();
}

#[test]
fn u16_closing_waits_for_the_save_and_then_accepts_the_close() {
    let (mut fixture, _fs, stop) = p0_with_stopping_save("p-u16");
    fixture.file_item("保存");
    stop.wait_arrived();
    let commands = fixture.request_close();
    assert!(!accepts_close(&commands), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM));
    assert!(!fixture.commands_over(2).contains(&ViewportCommand::Close));

    stop.release();
    let commands = fixture.commands_until("保存が終わらない", |f| !f.session().is_saving());
    assert!(commands.contains(&ViewportCommand::Close), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM), "保存した版が現在の版");
    // 閉じる要求が届けば、受け入れて終了に進む
    let commands = fixture.request_close();
    assert!(accepts_close(&commands), "{commands:?}");
}

// ---- U17: 開くジョブの完了と確認のダイアログ ----

/// 「P0」で音量を 5.0 にし、S4 の 1 つ目のプロジェクトを開くジョブを `a.wav` の読み取りで止めて、
/// 閉じる操作で確認のダイアログを出した状態。 保留した差し替えを持つところまで進める。
fn u17_setup(label: &str) -> (Fixture, PathBuf) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    let a = fixture.load_a();
    fixture.save_as("p0");
    let s4 = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    fixture.set_volume(5.0);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.dialog.push_folder(Some(s4.clone()));
    fixture.file_item("開く…");
    fixture.click_button("保存しない");
    stop.wait_arrived();
    fixture.harness.run();
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));
    stop.release();
    fixture.step_until("開くジョブが完了しない", |f| {
        f.session().has_pending_replacement()
    });
    assert_eq!(
        fixture.volume(),
        5.0,
        "確認のダイアログの表示中は差し替えない"
    );
    (fixture, s4)
}

#[test]
fn u17_a_cancel_replaces_the_document_after_the_dialog_closes() {
    let (mut fixture, _s4) = u17_setup("p-u17a");
    let commands = fixture.click_button_commands("キャンセル");
    assert!(!commands.contains(&ViewportCommand::Close), "{commands:?}");
    fixture.step_until("差し替わらない", |f| {
        !f.session().has_pending_replacement()
    });
    assert_eq!(fixture.volume(), 3.0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: s4a.voxproj")
    );
}

#[test]
fn u17_b_discard_proceeds_to_close_without_replacing() {
    let (mut fixture, _s4) = u17_setup("p-u17b");
    let commands = fixture.click_button_commands("保存しない");
    assert!(commands.contains(&ViewportCommand::Close), "{commands:?}");
    assert_eq!(fixture.volume(), 5.0);
    assert!(!fixture.session().has_pending_replacement());
}

// ---- U18: 別のプロジェクトの上書きの確認 ----

/// 「P0」を音量 2.0 にし、別の既存のプロジェクト `song.voxproj` を保存先に選ぶ。 確認のダイアログが出るまで進める。
fn u18_setup(label: &str) -> (Fixture, PathBuf, PathBuf) {
    let mut fixture = Fixture::new(label);
    let a = fixture.load_a();
    let p0 = fixture.save_as("p0");
    let song = make_project(fixture.tmp.path(), "song", &[&a], &[]);
    fixture.set_volume(2.0);
    fixture.dialog.push_save(Some(song.clone()));
    fixture.file_item("名前を付けて保存…");
    let text = format!(
        "「{}」には別のプロジェクトがあります。上書きしますか?",
        song.display()
    );
    fixture.step_until("確認のダイアログが出ない", |f| {
        f.has_label(&text)
    });
    assert!(fixture.has_button("上書きする"));
    assert!(fixture.has_button("キャンセル"));
    (fixture, p0, song)
}

#[test]
fn u18_a_cancel_keeps_the_other_project_untouched() {
    let (mut fixture, _p0, song) = u18_setup("p-u18a");
    let before = std::fs::read(song.join("project.json")).unwrap();
    fixture.click_button("キャンセル");
    fixture.harness.run();
    assert_eq!(std::fs::read(song.join("project.json")).unwrap(), before);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: p0.voxproj (未保存の変更あり)")
    );
}

#[test]
fn u18_b_overwrite_saves_to_the_other_project() {
    let (mut fixture, _p0, song) = u18_setup("p-u18b");
    fixture.click_button("上書きする");
    fixture.wait_saved();
    assert_eq!(json_field(&song, "volume_db"), "2.0");
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj")
    );
}

#[test]
fn u18_c_saving_over_the_current_project_does_not_ask() {
    let mut fixture = Fixture::new("p-u18c");
    fixture.load_a();
    let p0 = fixture.save_as("p0");
    fixture.set_volume(3.0);
    fixture.dialog.push_save(Some(p0.clone()));
    fixture.file_item("名前を付けて保存…");
    fixture.wait_saved();
    assert!(
        fixture
            .labels_starting_with("「")
            .iter()
            .all(|text| !text.contains("別のプロジェクト"))
    );
    assert_eq!(json_field(&p0, "volume_db"), "3.0");
}

// ---- f003 の U10 (受け入れ条件 5): 本 feature で加えたメニュー項目を含む状態 ----

#[test]
fn u10_no_label_of_out_of_scope_features_in_the_file_menu() {
    let mut fixture = Fixture::new("p-f003-u10");
    fixture.click_menu("ファイル");
    // あるはずのラベルは、メニューのポップアップを含めて集める (ツールバーの外のノード)
    let mut labels = fixture.texts_outside_toolbar();
    // 禁止語を探す範囲からは、メニューのポップアップを除く (メニューの項目は M2・M7 で確かめる)。
    // ツールバーは B12 で確かめるため、ツールバーの外のノードだけを集める
    let mut scanned = fixture.texts_to_scan_for_forbidden_words();
    // 読み込みの項目は「トラック」メニューに移った
    fixture.click_menu("ファイル");
    fixture.click_menu("トラック");
    labels.extend(fixture.texts_outside_toolbar());
    scanned.extend(fixture.texts_to_scan_for_forbidden_words());
    for expected in [
        "新規プロジェクト",
        "開く…",
        "保存",
        "名前を付けて保存…",
        "トラック",
        "カラオケ音源を読み込む…",
    ] {
        assert!(
            labels.iter().any(|l| l == expected),
            "「{expected}」を含む: {labels:?}"
        );
    }
    for word in [
        "書き出し",
        "エフェクト",
        "小節",
        "拍",
        "テンポ",
        "A/B",
        "左右",
        "ピッチ",
        "自動保存",
        "復旧",
        "最近",
    ] {
        // 「ファイル」>「最近使ったプロジェクト」の項目 (Phase 3 の機能) そのものは許す。 ほかのラベルには出ない
        assert!(
            !scanned
                .iter()
                .filter(|l| !l.contains("最近使ったプロジェクト"))
                .any(|l| l.contains(word)),
            "{word} を含むラベルがある: {scanned:?}"
        );
    }
}

// ---- 手で書き換えるファイル ----

/// `dir` の `file` のテキストを `edit` で書き換える。 書き換えで内容が変わらなければテストを失敗させる。
pub(super) fn edit_text(dir: &Path, file: &str, edit: impl FnOnce(&str) -> String) {
    let path = dir.join(file);
    let before = std::fs::read_to_string(&path).expect("ファイルを読める");
    let after = edit(&before);
    assert_ne!(before, after, "書き換えで {file} の内容が変わる");
    std::fs::write(&path, after).unwrap();
}

pub(super) fn edit_project(dir: &Path, edit: impl FnOnce(&str) -> String) {
    edit_text(dir, "project.json", edit);
}

/// `edit_project` と同じだが、書き換えで内容が変わらなくてもよい (境界の値が元の値と同じ場合)。
fn edit_project_lenient(dir: &Path, edit: impl FnOnce(&str) -> String) {
    let path = dir.join("project.json");
    let before = std::fs::read_to_string(&path).expect("ファイルを読める");
    std::fs::write(&path, edit(&before)).unwrap();
}

/// `history.bin` の先頭 12 バイトを残し、その後ろの JSON のテキストを書き換える。
fn edit_history(dir: &Path, edit: impl FnOnce(&str) -> String) {
    let path = dir.join("history.bin");
    let bytes = std::fs::read(&path).expect("history.bin を読める");
    let (head, body) = bytes.split_at(12);
    let before = String::from_utf8(body.to_vec()).expect("JSON は UTF-8");
    let after = edit(&before);
    assert_ne!(before, after, "書き換えで history.bin の内容が変わる");
    let mut out = head.to_vec();
    out.extend_from_slice(after.as_bytes());
    std::fs::write(&path, out).unwrap();
}

/// `history.bin` のヘッダーのスキーマバージョン (先頭 8 バイトの後ろの u32 リトルエンディアン) を書き換える。
fn set_history_header_version(dir: &Path, version: u32) {
    let path = dir.join("history.bin");
    let mut bytes = std::fs::read(&path).expect("history.bin を読める");
    bytes[8..12].copy_from_slice(&version.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
}

/// JSON のテキストで、キー `key` の最初の値 (`"key": 値` か `"key":値` の値) を `value` に置き換える。
pub(super) fn set_value(text: &str, key: &str, value: &str) -> String {
    let marker = format!("\"{key}\":");
    let start = text
        .find(&marker)
        .unwrap_or_else(|| panic!("{key} がある: {text}"))
        + marker.len();
    let mut value_start = start;
    if text[start..].starts_with(' ') {
        value_start += 1;
    }
    let rest = &text[value_start..];
    let end = rest.find([',', '\n', '}']).unwrap_or(rest.len());
    format!("{}{}{}", &text[..value_start], value, &rest[end..])
}

/// `project.json` の `document` の最初のトラックの JSON テキスト (インデントを含む) の範囲を複製する。
fn duplicate_first_track(text: &str) -> String {
    let start = text
        .find("      {\n        \"id\": 1")
        .expect("トラックがある");
    let close = "\n      }";
    let end = text[start..].find(close).expect("トラックの終わり") + start + close.len();
    format!("{},\n{}{}", &text[..end], &text[start..end], &text[end..])
}

/// `project.json` の `sources` の最初の項目を複製する。
fn duplicate_first_source(text: &str) -> String {
    let start = text.find("    {\n      \"hash\"").expect("ソースがある");
    let close = "\n    }";
    let end = text[start..].find(close).expect("ソースの終わり") + start + close.len();
    format!("{},\n{}{}", &text[..end], &text[start..end], &text[end..])
}

/// `project.json` の `document.tracks` の配列を `replacement` に置き換える。
fn replace_tracks_array(text: &str, replacement: &str) -> String {
    let marker = "\"tracks\": [";
    let start = text.find(marker).expect("tracks がある");
    let end = text[start..].find("\n    ]").expect("tracks の終わり") + start + "\n    ]".len();
    format!(
        "{}\"tracks\": {}{}",
        &text[..start],
        replacement,
        &text[end..]
    )
}

// ---- 開く操作の治具 ----

/// 開いた結果。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// 開けた (編集履歴なしの文は出ていない)。
    Opened,
    /// 開けた。 ステータス表示に編集履歴なしの文が出ている。
    OpenedWithoutHistory,
    /// 開けず、「エラー」ウィンドウに文が増えた。 最後の文。
    Error(String),
}

impl Fixture {
    /// 保存したことのない、まだ何も読み込んでいない状態から、フォルダの選択が `dir` を返すようにして開く。
    /// ジョブの完了と出力ストリームの開き直しの完了まで描画する。
    pub(super) fn open_dir(&mut self, dir: &Path) {
        self.dialog.push_folder(Some(dir.to_path_buf()));
        self.file_item("開く…");
        self.wait_jobs_and_reopen();
    }

    /// 一時フォルダの `source_name` (読み込み済みの音源) を 1 つ参照する別のプロジェクトを作り、ファイルの選択を
    /// 通さずにセッションで開いて、差し替えのジョブの完了と出力ストリームの開き直しの完了まで描画する。
    /// ポインターのボタンを押したままでも差し替えられる (メニューの操作は押す・離すを届けるため、
    /// 押している操作の最中の差し替えには使えない)。
    pub(super) fn replace_by_opening_a_project(&mut self, source_name: &str) {
        let source = self.tmp.path().join(source_name);
        let dir = make_project(self.tmp.path(), "replacement", &[&source], &[]);
        assert!(self.session_mut().open_project(dir).is_some());
        self.wait_jobs_and_reopen();
    }

    /// `dir` を開いて、結果を読む。
    fn open_outcome(&mut self, dir: &Path) -> Outcome {
        let before = self.error_messages().len();
        self.open_dir(dir);
        let messages = self.error_messages();
        if messages.len() > before {
            return Outcome::Error(messages[messages.len() - 1].clone());
        }
        if self.has_label(LOST_HISTORY) {
            Outcome::OpenedWithoutHistory
        } else {
            Outcome::Opened
        }
    }

    /// 「プロジェクト: …」の行が `expected` と等しいか。
    fn project_line_is(&self, expected: &str) -> bool {
        self.project_line().as_deref() == Some(expected)
    }

    /// トラック一覧で `参照切れ` を出している行の番号 (上から 0 始まり)。
    fn missing_rows(&self) -> Vec<usize> {
        let tops = self.app().layout().track_list_row_tops.clone();
        self.harness
            .query_all_by_label("参照切れ")
            .filter_map(|node| {
                let y = node.rect().center().y;
                tops.iter().position(|top| y >= *top && y < *top + 80.0)
            })
            .collect()
    }

    /// レーンに描いた文のうち、`prefix` で始まるもの。
    fn lane_texts(&self, prefix: &str) -> Vec<String> {
        self.painted_texts()
            .into_iter()
            .filter(|text| text.starts_with(prefix))
            .collect()
    }

    /// 音源 `hash` のパス。
    fn source_path(&self, index: usize) -> PathBuf {
        let track = self.track_at(index);
        let source = self.session().registry().get(&track.source);
        assert!(source.is_some(), "ソースが登録されている");
        source.map(|source| source.path.clone()).unwrap_or_default()
    }
}

/// 「P0」: 一時フォルダの `a.wav` のトラックを 1 つ (音量 0.0) 持ち、`p0` に保存した直後 (未保存の変更なし)。
fn p0(label: &str) -> (Fixture, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    fixture.load_a();
    fixture.save_as("p0");
    (fixture, fs)
}

/// S14: `a.wav` のトラックと、サンプル `[0.25]` が続く別のトラック (48000 Hz、モノラル) を保存し、`a.wav` を削除してから開く。
/// 画面、`a.wav` のパス、プロジェクトのフォルダを返す。
pub(super) fn s14(label: &str, fs: Option<Arc<ScriptFs>>) -> (Fixture, PathBuf, PathBuf) {
    let mut fixture = match fs {
        Some(fs) => Fixture::with_fs(label, fs),
        None => Fixture::new(label),
    };
    let a = fixture.write_a();
    let other = fixture.tmp.write("q.wav", &wav_f32(1, 48000, &[0.25]));
    let project = make_project(fixture.tmp.path(), "two", &[&a, &other], &[]);
    std::fs::remove_file(&a).unwrap();
    fixture.open_dir(&project);
    (fixture, a, project)
}

// ---- S6、S6b、S9、S11、S11b、S25、S37、S45、S50、S54: 保存の失敗と戻し ----

#[test]
fn s6_a_failed_save_shows_the_message_and_keeps_the_previous_files() {
    let (mut fixture, fs) = p0("p-s6");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    fixture.set_volume(1.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    let json = std::fs::read(p0_dir.join("project.json")).unwrap();
    let history = std::fs::read(p0_dir.join("history.bin")).unwrap();

    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.set_volume(2.0);
    fixture.ctrl_s();
    fixture.wait_saved();

    assert_eq!(std::fs::read(p0_dir.join("project.json")).unwrap(), json);
    assert_eq!(std::fs::read(p0_dir.join("history.bin")).unwrap(), history);
    assert_eq!(file_names(&p0_dir), ["history.bin", "project.json"]);
    assert_eq!(fixture.error_messages(), [save_failed_message(&p0_dir)]);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));
}

#[test]
fn p11_a_failed_sync_shows_the_same_message_as_a_failed_save() {
    let (mut fixture, fs) = p0("p-p11");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    fixture.set_volume(1.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    let json = std::fs::read(p0_dir.join("project.json")).unwrap();
    let history = std::fs::read(p0_dir.join("history.bin")).unwrap();

    fs.fail(
        Op::SyncAll,
        "history.bin.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.set_volume(2.0);
    fixture.ctrl_s();
    fixture.wait_saved();

    assert_eq!(std::fs::read(p0_dir.join("project.json")).unwrap(), json);
    assert_eq!(std::fs::read(p0_dir.join("history.bin")).unwrap(), history);
    assert_eq!(file_names(&p0_dir), ["history.bin", "project.json"]);
    assert_eq!(fixture.error_messages(), [save_failed_message(&p0_dir)]);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));
}

#[test]
fn s6b_a_project_left_with_only_backups_opens_without_the_lost_history_message() {
    // (a) .bak だけがあり、project.json と history.bin がない
    let mut a_case = Fixture::new("p-s6b-a");
    let a = a_case.write_a();
    let dir = make_project(a_case.tmp.path(), "bak", &[&a], &[1.0]);
    for file in ["project.json", "history.bin"] {
        std::fs::rename(dir.join(file), dir.join(format!("{file}.bak"))).unwrap();
    }
    a_case.open_dir(&dir);
    assert_eq!(a_case.volume(), 1.0);
    assert!(!a_case.has_label(LOST_HISTORY));
    assert_eq!(file_names(&dir), ["history.bin", "project.json"]);

    // (b) 新しい history.bin と、古い .bak 2 つがあり、project.json がない
    let mut b_case = Fixture::new("p-s6b-b");
    let a = b_case.write_a();
    let dir = make_project(b_case.tmp.path(), "bak", &[&a], &[1.0]);
    let newer = make_project(b_case.tmp.path(), "newer", &[&a], &[2.0]);
    for file in ["project.json", "history.bin"] {
        std::fs::rename(dir.join(file), dir.join(format!("{file}.bak"))).unwrap();
    }
    std::fs::copy(newer.join("history.bin"), dir.join("history.bin")).unwrap();
    b_case.open_dir(&dir);
    assert_eq!(b_case.volume(), 1.0);
    assert!(!b_case.has_label(LOST_HISTORY));
    assert_eq!(file_names(&dir), ["history.bin", "project.json"]);
}

// ---- f033 B7: 名前と中身の合わない解析結果のファイルを、保存し直して開く ----

/// 2 フレームの解析結果 (1 つ目のフレームの F0 が `center` セント)。
fn two_frames(center: f64) -> AnalysisFrames {
    // サンプルレートは、読み込む `a.wav` (L1) と同じ 44100 Hz (違うと、開くときに使えない解析結果になる)
    AnalysisFrames::new(
        44100,
        441,
        1,
        vec![Some(Cents(center)), None],
        vec![Some(Cents(1.5)), None],
        vec![0.9, 0.1],
        vec![-20.0, -30.0],
        vec![FrameClass::Voiced, FrameClass::Unvoiced],
    )
    .expect("列の長さがそろっている")
}

impl Fixture {
    /// 識別子 1 のトラックが `frames` の解析結果を参照する版を、履歴に積む。 解析結果のハッシュを返す。
    fn push_analysis_version(&mut self, frames: AnalysisFrames) -> AnalysisHash {
        let hash = self.session_mut().insert_analysis_frames(frames);
        let analysis = VocalAnalysis {
            frames: hash,
            phrases: Vec::new(),
            next_note_id: NoteId(1),
        };
        let document = self
            .session()
            .document()
            .with_track_analysis(TrackId(1), Some(analysis))
            .expect("トラックがある");
        self.session_mut().push_version_for_test(document);
        hash
    }
}

/// `a.wav` を読み込み、版 1 が解析結果 F、版 2 が解析結果 G を参照する編集履歴にして、`song.voxproj` に保存する。
/// `(画面, F のハッシュ, G のハッシュ, 保存先)`。
fn saved_with_two_analysis_versions(label: &str) -> (Fixture, AnalysisHash, AnalysisHash, PathBuf) {
    let mut fixture = Fixture::new(label);
    fixture.load_a();
    let hash_f = fixture.push_analysis_version(two_frames(6900.0));
    let hash_g = fixture.push_analysis_version(two_frames(7000.0));
    let dir = fixture.save_as("song");
    (fixture, hash_f, hash_g, dir)
}

/// `corrupted` のファイルを 1 バイト化けさせ、編集履歴を持ったままの画面で保存し直し、別の画面で開く。
fn b7_case(label: &str, corrupt_current_version: bool) {
    let (mut writer, hash_f, hash_g, dir) = saved_with_two_analysis_versions(label);
    let corrupted = if corrupt_current_version {
        hash_g
    } else {
        hash_f
    };
    let path = dir.join("analysis").join(format!("{corrupted}.bin"));
    let good = std::fs::read(&path).unwrap();
    let mut broken = good.clone();
    let last = broken.len() - 1;
    broken[last] ^= 0x01;
    std::fs::write(&path, &broken).unwrap();

    writer.file_item("保存");
    writer.wait_saved();

    assert_eq!(writer.error_messages(), Vec::<String>::new());
    // 別の画面で開く: 編集履歴なしの文が出ず、両方の解析結果を引け、Undo できる
    let mut reader = Fixture::new(&format!("{label}-reader"));
    assert_eq!(reader.open_outcome(&dir), Outcome::Opened);
    assert!(!reader.has_label(LOST_HISTORY));
    assert!(reader.session().can_undo());
    assert_eq!(
        reader.session().analysis_frames(&hash_g).as_deref(),
        Some(&two_frames(7000.0))
    );
    assert_eq!(
        reader.session().analysis_frames(&hash_f).as_deref(),
        Some(&two_frames(6900.0))
    );
    // 保存し直すと、化けたファイルが正しいバイト列に置き換わっている
    assert_eq!(std::fs::read(&path).unwrap(), good);
}

#[test]
fn b7_a_broken_file_of_the_current_version_is_replaced_by_a_save_and_the_open_shows_no_lost_history()
 {
    b7_case("p-b7a", true);
}

#[test]
fn b7_a_broken_file_that_only_an_old_version_references_is_replaced_by_a_save_and_the_open_shows_no_lost_history()
 {
    b7_case("p-b7b", false);
}

#[test]
fn s9_opening_a_folder_without_project_json_shows_the_message_and_keeps_the_document() {
    let (mut fixture, _fs) = p0("p-s9");
    let empty = fixture.tmp.path().join("empty.voxproj");
    std::fs::create_dir_all(&empty).unwrap();
    fixture.open_dir(&empty);
    assert_eq!(fixture.error_messages(), [cannot_open_message(&empty)]);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 0.0);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj"));
}

#[test]
fn s11_a_folder_that_is_not_a_project_is_not_saved_to() {
    let mut fixture = Fixture::new("p-s11");
    fixture.load_a();
    let other = fixture.tmp.path().join("other.voxproj");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("a.txt"), b"x").unwrap();
    fixture.dialog.push_save(Some(other.clone()));
    fixture.file_item("名前を付けて保存…");
    fixture.wait_saved();
    assert_eq!(
        fixture.error_messages(),
        [format!(
            "「{}」はプロジェクトではないフォルダのため、保存できません。別の名前を選んでください。",
            other.display()
        )]
    );
    assert_eq!(file_names(&other), ["a.txt"]);
    assert!(fixture.project_line_is("プロジェクト: 無題 (未保存の変更あり)"));
}

#[test]
fn s11b_an_existing_empty_folder_is_saved_to_without_an_error() {
    let mut fixture = Fixture::new("p-s11b");
    fixture.load_a();
    let new = fixture.tmp.path().join("new.voxproj");
    std::fs::create_dir_all(&new).unwrap();
    fixture.dialog.push_save(Some(new.clone()));
    fixture.file_item("名前を付けて保存…");
    fixture.wait_saved();
    assert_eq!(file_names(&new), ["history.bin", "project.json"]);
    assert!(fixture.error_messages().is_empty());
    assert!(fixture.project_line_is("プロジェクト: new.voxproj"));
}

#[test]
fn s25_a_failed_save_before_new_keeps_the_document() {
    let (mut fixture, fs) = p0("p-s25");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    fixture.set_volume(2.0);
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存する");
    fixture.wait_saved();
    assert_eq!(fixture.error_messages(), [save_failed_message(&p0_dir)]);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 2.0);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));
}

#[test]
fn s37_a_failed_save_as_keeps_the_old_name_and_ctrl_s_saves_to_it() {
    let (mut fixture, fs) = p0("p-s37");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    let other = fixture.tmp.path().join("other.voxproj");
    fixture.set_volume(2.0);
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture
        .dialog
        .push_save(Some(fixture.tmp.path().join("other")));
    fixture.file_item("名前を付けて保存…");
    fixture.wait_saved();
    assert_eq!(fixture.error_messages(), [save_failed_message(&other)]);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));

    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(json_field(&p0_dir, "volume_db"), "2.0");
    assert!(!other.join("project.json").exists());
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj"));
}

#[test]
fn s45_a_failed_backup_removal_is_a_successful_save_and_the_next_save_cleans_up() {
    let (mut fixture, fs) = p0("p-s45");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    fs.fail(
        Op::RemoveFile,
        "project.json.bak",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.set_volume(2.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    assert!(fixture.error_messages().is_empty());
    assert_eq!(json_field(&p0_dir, "volume_db"), "2.0");
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj"));
    assert!(p0_dir.join("project.json.bak").exists());

    fixture.set_volume(3.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(json_field(&p0_dir, "volume_db"), "3.0");
    assert_eq!(file_names(&p0_dir), ["history.bin", "project.json"]);
}

#[test]
fn s50_a_missing_history_is_restored_from_its_backup_and_project_json_is_kept() {
    let (mut fixture, fs) = p0("p-s50");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    fs.fail(
        Op::RemoveFile,
        "project.json.bak",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.set_volume(2.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    std::fs::rename(p0_dir.join("history.bin"), p0_dir.join("history.bin.bak")).unwrap();
    let json = std::fs::read(p0_dir.join("project.json")).unwrap();

    fixture.open_dir(&p0_dir);
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(std::fs::read(p0_dir.join("project.json")).unwrap(), json);
    assert!(p0_dir.join("history.bin").exists());
    assert!(!fixture.has_label(LOST_HISTORY));
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.volume(), 0.0);
}

#[test]
fn s54_a_backup_removal_that_keeps_failing_is_a_failed_save() {
    let (mut fixture, fs) = p0("p-s54");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    fs.fail(
        Op::RemoveFile,
        "project.json.bak",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.set_volume(2.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    let json = std::fs::read(p0_dir.join("project.json")).unwrap();
    let history = std::fs::read(p0_dir.join("history.bin")).unwrap();

    fs.fail(
        Op::RemoveFile,
        "project.json.bak",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    fixture.set_volume(3.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(fixture.error_messages(), [save_failed_message(&p0_dir)]);
    assert_eq!(std::fs::read(p0_dir.join("project.json")).unwrap(), json);
    assert_eq!(std::fs::read(p0_dir.join("history.bin")).unwrap(), history);
    assert!(
        !file_names(&p0_dir)
            .iter()
            .any(|name| name.ends_with(".tmp"))
    );
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));
}

// ---- S36、S23、S38、S40、S46: 保存の最中の表示 ----

#[test]
fn s36_the_saving_row_shows_the_target_name_and_the_project_name_changes_after_it_succeeds() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("p-s36", Arc::clone(&fs));
    fixture.load_a();
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    fixture
        .dialog
        .push_save(Some(fixture.tmp.path().join("song")));
    fixture.file_item("名前を付けて保存…");
    stop.wait_arrived();
    fixture.harness.run();
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを保存しています: "),
        ["プロジェクトを保存しています: song.voxproj"]
    );
    assert!(fixture.project_line_is("プロジェクト: 無題 (未保存の変更あり)"));
    stop.release();
    fixture.wait_saved();
    assert!(fixture.project_line_is("プロジェクト: song.voxproj"));
    assert!(
        fixture
            .labels_starting_with("プロジェクトを保存しています: ")
            .is_empty()
    );
}

#[test]
fn s23_a_save_writes_the_version_and_view_from_its_start() {
    let (mut fixture, fs) = p0("p-s23");
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    fixture.set_volume(2.0);
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    fixture.file_item("保存");
    stop.wait_arrived();
    let started = fs.count(Op::CreateNew, "project.json.tmp");
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    fixture.click_button("拡大");
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    fixture.set_volume(4.0);
    fixture.ctrl_s();
    assert_eq!(
        fs.count(Op::CreateNew, "project.json.tmp"),
        started,
        "保存の開始の回数"
    );
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを保存しています: "),
        ["プロジェクトを保存しています: p0.voxproj"]
    );
    stop.release();
    fixture.wait_saved();
    assert_eq!(json_field(&p0_dir, "volume_db"), "2.0");
    assert_eq!(json_field(&p0_dir, "pixels_per_second"), "100.0");
    assert!(
        fixture
            .labels_starting_with("プロジェクトを保存しています: ")
            .is_empty()
    );
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));
}

#[test]
fn s38_a_relink_completed_during_a_save_leaves_the_project_changed() {
    let fs = ScriptFs::new();
    let (mut fixture, a, _project) = s14("p-s38", Some(Arc::clone(&fs)));
    fixture.show_detail();
    let copy_dir = fixture.tmp.path().join("copies");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy = copy_dir.join("a-copy.wav");
    std::fs::write(&copy, l1_wav()).unwrap();
    let rl = fixture.save_as("rl");
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    fixture.file_item("保存");
    stop.wait_arrived();

    fixture.click_row(0);
    fixture.dialog.push(Some(copy.clone()));
    fixture.click_button("再リンク");
    fixture.step_until("再リンクが終わらない", |f| {
        !f.session().has_running_jobs() && f.missing_rows().is_empty()
    });
    stop.release();
    fixture.wait_saved();
    assert_eq!(
        json_field(&rl, "path"),
        format!("{:?}", a.to_string_lossy()).replace("\\\\\\\\", "\\\\"),
        "保存を始めた時点のパス"
    );
    assert!(fixture.project_line_is("プロジェクト: rl.voxproj (未保存の変更あり)"));

    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(
        json_field(&rl, "path"),
        format!("{:?}", copy.to_string_lossy()),
        "再リンクの後のパス"
    );
    assert!(fixture.project_line_is("プロジェクト: rl.voxproj"));
}

#[test]
fn s40_a_replacement_waits_for_a_running_save() {
    let (mut fixture, fs) = p0("p-s40");
    let a = fixture.tmp.path().join("a.wav");
    let s4 = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    let p0_dir = fixture.tmp.path().join("p0.voxproj");
    let open_stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.dialog.push_folder(Some(s4));
    fixture.file_item("開く…");
    open_stop.wait_arrived();
    fixture.set_volume(5.0);
    let save_stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    fixture.file_item("保存");
    save_stop.wait_arrived();

    open_stop.release();
    fixture.step_until("開くジョブが完了しない", |f| {
        f.session().has_pending_replacement()
    });
    assert_eq!(fixture.volume(), 5.0, "保存が終わるまでは差し替えない");
    save_stop.release();
    fixture.wait_saved();
    fixture.step_until("差し替わらない", |f| {
        !f.session().has_pending_replacement()
    });
    assert_eq!(json_field(&p0_dir, "volume_db"), "5.0");
    assert_eq!(fixture.volume(), 3.0);
    assert!(fixture.project_line_is("プロジェクト: s4a.voxproj"));
}

#[test]
fn s46_a_save_waits_for_the_open_job_that_is_reading_the_same_folder() {
    // (a) Ctrl+S (b) 同じ保存先を選んだ「名前を付けて保存」
    for via_save_as in [false, true] {
        let (mut fixture, fs) = p0(if via_save_as { "p-s46b" } else { "p-s46a" });
        let p0_dir = fixture.tmp.path().join("p0.voxproj");
        fixture.set_volume(5.0);
        let stop = fixture.guard(fs.stop(Op::OpenRead, "history.bin"));
        fixture.dialog.push_folder(Some(p0_dir.clone()));
        fixture.file_item("開く…");
        fixture.click_button("保存しない");
        stop.wait_arrived();
        fixture.harness.run();

        if via_save_as {
            fixture.dialog.push_save(Some(p0_dir.clone()));
            fixture.file_item("名前を付けて保存…");
        } else {
            fixture.ctrl_s();
        }
        fixture.harness.run_steps(3);
        assert_eq!(
            fs.count(Op::CreateNew, ".tmp"),
            0,
            "保存は手順 1 を始めない"
        );
        assert!(
            !file_names(&p0_dir)
                .iter()
                .any(|name| name.ends_with(".tmp") || name.ends_with(".bak"))
        );

        stop.release();
        fixture.wait_saved();
        fixture.step_until("開くジョブが終わらない", |f| {
            !f.session().has_running_jobs()
        });
        fixture.open_dir(&p0_dir);
        assert!(!fixture.has_label(LOST_HISTORY));
        assert_eq!(fixture.volume(), 5.0);
        assert!(
            !file_names(&p0_dir)
                .iter()
                .any(|name| name.ends_with(".tmp") || name.ends_with(".bak"))
        );
    }
}

// ---- S8、S8b、S13、S21、S32、S33、S48、S53: 開けない・編集履歴なしのとき ----

#[test]
fn s8_the_schema_version_decides_between_open_newer_and_broken() {
    // (版の書き換え, 期待する結果)。 パスは `v<番号>.voxproj`
    type Case = (&'static str, fn(&str) -> String, bool, bool);
    let cases: [Case; 6] = [
        ("9", |t| format!("{}\n", t.trim_end()), true, false),
        ("10", |t| set_value(t, "schema_version", "10"), false, true),
        ("0", |t| set_value(t, "schema_version", "0"), false, false),
        (
            "1.5",
            |t| set_value(t, "schema_version", "1.5"),
            false,
            false,
        ),
        (
            "string",
            |t| set_value(t, "schema_version", "\"1\""),
            false,
            false,
        ),
        (
            "missing",
            |t| t.replacen("  \"schema_version\": 9,\n", "", 1),
            false,
            false,
        ),
    ];
    for (index, (label, edit, opens, newer)) in cases.into_iter().enumerate() {
        let mut fixture = Fixture::new("p-s8");
        let a = fixture.write_a();
        let dir = make_project(fixture.tmp.path(), &format!("v{index}"), &[&a], &[]);
        if !opens {
            edit_project(&dir, edit);
        }
        let outcome = fixture.open_outcome(&dir);
        let expected = if opens {
            Outcome::Opened
        } else if newer {
            Outcome::Error(newer_version_message(&dir))
        } else {
            Outcome::Error(cannot_open_message(&dir))
        };
        assert_eq!(outcome, expected, "schema_version = {label}");
    }
}

#[test]
fn s8b_the_history_header_version_decides_between_newer_and_lost_history() {
    let mut newer = Fixture::new("p-s8b-a");
    let a = newer.write_a();
    let dir = make_project(newer.tmp.path(), "h", &[&a], &[]);
    set_history_header_version(&dir, 10);
    assert_eq!(
        newer.open_outcome(&dir),
        Outcome::Error(newer_version_message(&dir))
    );
    assert_eq!(newer.track_count(), 0);

    let mut zero = Fixture::new("p-s8b-b");
    let a = zero.write_a();
    let dir = make_project(zero.tmp.path(), "h", &[&a], &[]);
    set_history_header_version(&dir, 0);
    assert_eq!(zero.open_outcome(&dir), Outcome::OpenedWithoutHistory);
    assert_eq!(zero.track_count(), 1);
}

#[test]
fn s13_a_broken_history_opens_the_current_version_without_history() {
    let mut fixture = Fixture::new("p-s13");
    let a = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    std::fs::write(dir.join("history.bin"), b"broken").unwrap();
    assert_eq!(fixture.open_outcome(&dir), Outcome::OpenedWithoutHistory);
    assert_eq!(fixture.volume(), 3.0);
    assert!(!fixture.session().can_undo());
}

#[test]
fn s21_a_newer_project_leaves_the_document_and_shows_the_message() {
    let (mut fixture, _fs) = p0("p-s21");
    let a = fixture.tmp.path().join("a.wav");
    let dir = make_project(fixture.tmp.path(), "future", &[&a], &[]);
    edit_project(&dir, |text| set_value(text, "schema_version", "10"));
    let version = fixture.session().current_version_id();
    fixture.open_dir(&dir);
    assert_eq!(fixture.error_messages(), [newer_version_message(&dir)]);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.session().current_version_id(), version);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj"));
}

#[test]
fn s32_a_folder_whose_name_is_not_voxproj_is_refused_without_a_job() {
    let (mut fixture, _fs) = p0("p-s32");
    let a = fixture.tmp.path().join("a.wav");
    let song = make_project(fixture.tmp.path(), "song", &[&a], &[]);
    for (name, opens) in [("plain", false), ("Upper.VOXPROJ", true)] {
        let copy = fixture.tmp.path().join(name);
        std::fs::create_dir_all(&copy).unwrap();
        for file in ["project.json", "history.bin"] {
            std::fs::copy(song.join(file), copy.join(file)).unwrap();
        }
        let version = fixture.session().current_version_id();
        fixture.dialog.push_folder(Some(copy.clone()));
        fixture.file_item("開く…");
        // 開くジョブを始めないため、ステータス表示の行は一度も出ない
        for _ in 0..3 {
            assert!(!fixture.session().is_opening() || opens);
            fixture.harness.step();
        }
        fixture.wait_jobs_and_reopen();
        if opens {
            assert_eq!(fixture.track_count(), 1);
            assert!(fixture.project_line_is("プロジェクト: Upper.VOXPROJ"));
        } else {
            assert_eq!(
                fixture.error_messages(),
                [format!(
                    "「{}」はプロジェクトとして開けません。プロジェクトのフォルダは名前が .voxproj で終わります。プロジェクトのフォルダを選んでください。",
                    copy.display()
                )]
            );
            assert!(
                fixture
                    .labels_starting_with("プロジェクトを開いています: ")
                    .is_empty()
            );
            assert_eq!(fixture.volume(), 0.0);
            assert_eq!(fixture.session().current_version_id(), version);
        }
    }
}

#[test]
fn s33_a_track_that_refers_to_a_source_missing_from_the_list_cannot_be_opened() {
    let (mut fixture, _fs) = p0("p-s33");
    let a = fixture.tmp.path().join("a.wav");
    let dir = make_project(fixture.tmp.path(), "r1", &[&a], &[]);
    edit_project(&dir, |text| {
        let start = text.find("\"sources\": [").expect("sources がある");
        let end = text[start..].find("\n  ],").expect("sources の終わり") + start + "\n  ]".len();
        format!("{}\"sources\": []{}", &text[..start], &text[end..])
    });
    let version = fixture.session().current_version_id();
    fixture.open_dir(&dir);
    assert_eq!(fixture.error_messages(), [cannot_open_message(&dir)]);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.session().current_version_id(), version);
}

#[test]
fn s48_an_unreadable_number_in_an_unused_history_track_loses_only_the_history() {
    let mut fixture = Fixture::new("p-s48");
    let a = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    edit_history(&dir, |text| set_value(text, "volume_db", "1e999"));
    assert_eq!(fixture.open_outcome(&dir), Outcome::OpenedWithoutHistory);
    assert_eq!(fixture.volume(), 3.0);
}

#[test]
fn s53_an_unreadable_project_json_is_reported_and_the_document_stays() {
    let fs = ScriptFs::new();
    let (mut fixture, _fs) = {
        let (fixture, _) = p0("p-s53-unused");
        drop(fixture);
        let mut fixture = Fixture::with_fs("p-s53", Arc::clone(&fs));
        fixture.load_a();
        fixture.save_as("p0");
        (fixture, Arc::clone(&fs))
    };
    let a = fixture.tmp.path().join("a.wav");
    let song = make_project(fixture.tmp.path(), "song", &[&a], &[]);
    fs.fail(
        Op::OpenRead,
        "project.json",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    let version = fixture.session().current_version_id();
    fixture.open_dir(&song);
    assert_eq!(fixture.error_messages(), [cannot_open_message(&song)]);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.session().current_version_id(), version);
}

// ---- S19、S20、S30、S47: 開くジョブの最中の表示 ----

#[test]
fn s19_the_open_job_row_and_cancel_button_show_while_the_old_document_stays_editable() {
    let (mut fixture, fs) = p0("p-s19");
    let a = fixture.tmp.path().join("a.wav");
    let s4 = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.dialog.push_folder(Some(s4));
    fixture.file_item("開く…");
    stop.wait_arrived();
    fixture.harness.run();

    assert_eq!(
        fixture
            .labels_starting_with("プロジェクトを開いています: ")
            .len(),
        1
    );
    assert!(fixture.has_button("キャンセル"));
    fixture.set_volume(5.0);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 5.0);
    fixture.click_label("ファイル");
    assert!(fixture.file_item_disabled("新規プロジェクト"));
    assert!(fixture.file_item_disabled("開く…"));
    fixture.click_label("ファイル");

    stop.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.volume(), 3.0);
    for _ in 0..3 {
        assert!(fixture.session_mut().undo());
    }
    fixture.harness.run();
    assert_eq!(fixture.volume(), 0.0);
    assert!(fixture.project_line_is("プロジェクト: s4a.voxproj (未保存の変更あり)"));
}

#[test]
fn s19_the_name_row_is_clean_after_the_job_and_the_job_row_is_gone() {
    let (mut fixture, _fs) = p0("p-s19b");
    let a = fixture.tmp.path().join("a.wav");
    let s4 = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    fixture.open_dir(&s4);
    assert!(fixture.project_line_is("プロジェクト: s4a.voxproj"));
    assert!(
        fixture
            .labels_starting_with("プロジェクトを開いています: ")
            .is_empty()
    );
}

#[test]
fn s20_cancelling_the_open_job_keeps_everything() {
    let (mut fixture, fs) = p0("p-s20");
    let a = fixture.tmp.path().join("a.wav");
    let s4 = make_project(fixture.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    fixture.set_volume(5.0);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.dialog.push_folder(Some(s4));
    fixture.file_item("開く…");
    fixture.click_button("保存しない");
    stop.wait_arrived();
    let version = fixture.session().current_version_id();
    fixture.click_button("キャンセル");
    stop.release();
    fixture.wait_jobs();
    assert_eq!(fixture.volume(), 5.0);
    assert_eq!(fixture.session().current_version_id(), version);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));
    assert!(
        fixture
            .labels_starting_with("プロジェクトを開いています: ")
            .is_empty()
    );
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.volume(), 0.0);
}

#[test]
fn s47_the_progress_text_follows_the_processed_share() {
    // (a) 1 つ目のソースのハッシュの計算を始める前: (1 ÷ 3) × 100 = 33.3…
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("p-s47a", Arc::clone(&fs));
    let a = fixture.write_a();
    let b = fixture
        .tmp
        .write("b.wav", &wav_f32(1, 48000, &vec![0.25; 131072]));
    let two = make_project(fixture.tmp.path(), "two", &[&a, &b], &[]);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.dialog.push_folder(Some(two.clone()));
    fixture.file_item("開く…");
    stop.wait_arrived();
    fixture.harness.run();
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを開いています: "),
        ["プロジェクトを開いています: two.voxproj 33%"]
    );
    stop.release();
    fixture.wait_jobs();

    // (b) 1 つ目のソースが終わり、2 つ目のハッシュの読み取りがファイルの半分: (1 + 1 + 0.5 ÷ 3) ÷ 3 × 100 = 72.2…
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("p-s47b", Arc::clone(&fs));
    let a = fixture.write_a();
    let b = fixture
        .tmp
        .write("b.wav", &wav_f32(1, 48000, &vec![0.25; 131072]));
    let two = make_project(fixture.tmp.path(), "two", &[&a, &b], &[]);
    let stop = fixture.guard(fs.stop_read_after("b.wav", 262144));
    fixture.dialog.push_folder(Some(two));
    fixture.file_item("開く…");
    stop.wait_arrived();
    fixture.harness.run();
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを開いています: "),
        ["プロジェクトを開いています: two.voxproj 72%"]
    );
    stop.release();
    fixture.wait_jobs();

    // (c) ソースのない (トラックのない) プロジェクトで、ファイルの読み取りの前: 分母は 1
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("p-s47c", Arc::clone(&fs));
    let none = make_project(fixture.tmp.path(), "none", &[], &[]);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "project.json"));
    fixture.dialog.push_folder(Some(none));
    fixture.file_item("開く…");
    stop.wait_arrived();
    fixture.harness.run();
    assert_eq!(
        fixture.labels_starting_with("プロジェクトを開いています: "),
        ["プロジェクトを開いています: none.voxproj 0%"]
    );
    stop.release();
    fixture.wait_jobs();
}

#[test]
fn s30_a_replacement_clears_the_selection_the_range_and_the_uncommitted_input() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("p-s30a", Arc::clone(&fs));
    fixture.show_detail();
    let long = fixture.tmp.write("long.wav", &silent_wav(2, &[]));
    fixture.load(&long);
    fixture.save_as("p0");
    let s4 = make_project(fixture.tmp.path(), "s4a", &[&long], &[1.0, 2.0, 3.0]);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "long.wav"));
    fixture.dialog.push_folder(Some(s4));
    fixture.file_item("開く…");
    stop.wait_arrived();

    fixture.click_row(0);
    let (from, to) = (fixture.ruler_pos(25.0), fixture.ruler_pos(50.0));
    fixture.drag(from, to);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.25), Seconds(0.5)))
    );
    fixture.replace_text("名前", "zz");
    stop.release();
    fixture.wait_jobs_and_reopen();

    assert!(fixture.inspector_has("トラックを選んでください"));
    assert_eq!(fixture.app().selection(), None);
    assert_eq!(fixture.track_at(0).name, "long");
    for _ in 0..3 {
        assert!(fixture.session_mut().undo());
    }
    assert_eq!(fixture.volume(), 0.0);
}

#[test]
fn s30_b_new_project_resets_the_vertical_scroll_without_asking() {
    let mut fixture = Fixture::new("p-s30b");
    fixture.show_detail();
    fixture.load_long_tracks(10);
    fixture.save_as("ten");
    let lanes = fixture.lanes_pos(100.0, 50.0);
    fixture.hover(lanes);
    fixture.lines(4.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 160.0);
    fixture.click_row(2);
    let (from, to) = (fixture.ruler_pos(25.0), fixture.ruler_pos(50.0));
    fixture.drag(from, to);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.25), Seconds(0.5)))
    );

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.inspector_has("トラックを選んでください"));
    assert_eq!(fixture.app().selection(), None);
    assert_eq!(fixture.app().vertical_scroll(), 0.0);
}

#[test]
fn s34_a_save_during_a_drag_writes_the_committed_version() {
    let mut fixture = Fixture::new("p-s34");
    fixture.show_detail();
    fixture.load_a();
    let p0_dir = fixture.save_as("p0");
    fixture.set_volume(2.0);
    fixture.click_row(0);
    let start = fixture.volume_slider_at(0.5);
    let end = fixture.volume_slider_at(1.0);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.hover_at(end);
    fixture.harness.run();
    assert!(fixture.session().in_transaction());
    assert_eq!(fixture.volume(), 6.0, "ドラッグの仮の版");

    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(json_field(&p0_dir, "volume_db"), "2.0");
    assert!(
        fixture.session().in_transaction(),
        "Ctrl+S の後もドラッグは続く"
    );
    fixture.harness.drop_at(end);
    fixture.harness.run();
    assert_eq!(fixture.volume(), 6.0);
    assert!(fixture.project_line_is("プロジェクト: p0.voxproj (未保存の変更あり)"));

    let mut other = Fixture::new("p-s34b");
    other.open_dir(&p0_dir);
    assert_eq!(other.volume(), 2.0);
    assert!(!other.has_label(LOST_HISTORY));
    other.edit_menu("元に戻す");
    assert_eq!(other.volume(), 0.0);
}

// ---- S18: 編集履歴なしの文の寿命 ----

/// S13 の状態 (`編集履歴を読み込めなかったため…` が出ている)。
fn s13_state(label: &str) -> (Fixture, PathBuf) {
    let mut fixture = Fixture::new(label);
    let a = fixture.write_a();
    let broken = make_project(fixture.tmp.path(), "broken", &[&a], &[1.0, 2.0, 3.0]);
    std::fs::write(broken.join("history.bin"), b"broken").unwrap();
    assert_eq!(fixture.open_outcome(&broken), Outcome::OpenedWithoutHistory);
    (fixture, broken)
}

#[test]
fn s18_the_lost_history_message_clears_on_save_new_and_a_good_open() {
    // (a) 保存
    let (mut fixture, _) = s13_state("p-s18a");
    fixture.file_item("保存");
    fixture.wait_saved();
    assert!(!fixture.has_label(LOST_HISTORY));
    // (b) 新規
    let (mut fixture, _) = s13_state("p-s18b");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(!fixture.has_label(CONFIRM));
    assert!(!fixture.has_label(LOST_HISTORY));
    // (c) 編集履歴が正常な別のプロジェクト (S4 の 2 つ目: Undo を 1 回してから保存)
    let (mut fixture, _) = s13_state("p-s18c");
    let a = fixture.tmp.path().join("a.wav");
    let good = make_project_undone(fixture.tmp.path(), "s4b", &[&a], &[1.0, 2.0, 3.0], 1);
    assert_eq!(fixture.open_outcome(&good), Outcome::Opened);
}

#[test]
fn s18_the_lost_history_message_stays_after_a_cancelled_or_failed_open_and_returns_for_another_broken_one()
 {
    // (d) 開くジョブを始めて「キャンセル」を押す
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("p-s18d", Arc::clone(&fs));
    let a = fixture.write_a();
    let broken = make_project(fixture.tmp.path(), "broken", &[&a], &[1.0, 2.0, 3.0]);
    std::fs::write(broken.join("history.bin"), b"broken").unwrap();
    fixture.open_dir(&broken);
    assert!(fixture.has_label(LOST_HISTORY));
    let good = make_project(fixture.tmp.path(), "good", &[&a], &[1.0]);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.dialog.push_folder(Some(good));
    fixture.file_item("開く…");
    stop.wait_arrived();
    fixture.harness.run();
    fixture.click_button("キャンセル");
    stop.release();
    fixture.wait_jobs();
    assert!(fixture.has_label(LOST_HISTORY));

    // (e) project.json のないフォルダを開く (ジョブが失敗する)
    let (mut fixture, _) = s13_state("p-s18e");
    let empty = fixture.tmp.path().join("empty.voxproj");
    std::fs::create_dir_all(&empty).unwrap();
    fixture.open_dir(&empty);
    assert!(fixture.has_label(LOST_HISTORY));

    // (f) 編集履歴の壊れた別のプロジェクトを開く: 差し替えた後も文が 1 つ出ている
    let (mut fixture, _) = s13_state("p-s18f");
    let a = fixture.tmp.path().join("a.wav");
    let other = make_project(fixture.tmp.path(), "other", &[&a], &[2.0]);
    std::fs::write(other.join("history.bin"), b"broken").unwrap();
    fixture.open_dir(&other);
    assert_eq!(fixture.label_count(LOST_HISTORY), 1);
}

// ---- S12、S42: 表示設定 ----

#[test]
fn s12_the_view_settings_are_saved_and_restored_after_new_project() {
    let mut fixture = Fixture::new("p-s12");
    let long = fixture.tmp.write("long30.wav", &silent_wav(30, &[]));
    fixture.load(&long);
    fixture.calibrate_default(Some(1000.0));
    fixture.click_button("拡大");
    fixture.harness.state_mut().set_view_start(Seconds(12.5));
    fixture.harness.run();
    fixture.toggle_panel("右ペイン");
    let handle = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    let song = fixture.save_as("view");
    assert_eq!(json_field(&song, "track_list_width"), "300.0");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_count(), 0);
    // 開く前に別の幅にする。 開いても、ファイルの幅 (300) ではなく画面の幅のまま
    let handle = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.drag(handle, handle - vec2(50.0, 0.0));
    fixture.open_dir(&song);
    let view = fixture.app().view_settings();
    assert_eq!(view.pixels_per_second, 200.0);
    assert_eq!(view.view_start, Seconds(12.5));
    assert!(!view.panels.inspector);
    assert_eq!(view.track_list_width, 250.0);
}

#[test]
fn s42_new_project_restores_the_default_view_settings() {
    let mut fixture = Fixture::new("p-s42");
    let long = fixture.tmp.write("long10.wav", &silent_wav(10, &[]));
    fixture.load(&long);
    fixture.calibrate_default(Some(1000.0));
    fixture.click_button("拡大");
    fixture.click_button("拡大");
    fixture.harness.state_mut().set_view_start(Seconds(3.0));
    fixture.harness.run();
    let handle = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    let inspector_handle =
        must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(inspector_handle, inspector_handle - vec2(120.0, 0.0));
    fixture.save_as("custom");
    let before = fixture.app().view_settings();
    assert_eq!(before.pixels_per_second, 400.0);
    assert_eq!(before.view_start, Seconds(3.0));
    assert_eq!(before.track_list_width, 300.0);
    assert_eq!(before.inspector_width, 400.0);

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    let view = fixture.app().view_settings();
    assert_eq!(view.pixels_per_second, 100.0);
    assert_eq!(view.view_start, Seconds(0.0));
    // 幅は既定に戻らず、変えた幅のまま
    assert_eq!(view.track_list_width, 300.0);
    assert_eq!(view.inspector_width, 400.0);
    // f021: ツールバーとトランスポートは常に表示するため、この 2 つの値は確かめない (保存する値は B9 で確かめる)
    assert!(view.panels.track_list);
    assert!(view.panels.inspector);
    assert!(view.panels.status);
}

// ---- f174 の P3: 幅はプロジェクトに書く ----

#[test]
fn p3_saving_writes_the_screen_widths_even_for_hidden_panes() {
    let mut fixture = Fixture::new("p-f174-p3a");
    fixture.resize_panes();
    fixture.toggle_panel("トラック一覧");
    fixture.toggle_panel("右ペイン");
    let saved = fixture.save_as("p3");
    assert_eq!(json_field(&saved, "schema_version"), "9");
    assert_eq!(json_field(&saved, "track_list_width"), "300.0");
    assert_eq!(json_field(&saved, "inspector_width"), "400.0");
}

#[test]
fn p3_saving_writes_the_widths_of_the_time_the_save_started() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("p-f174-p3b", Arc::clone(&fs));
    fixture.resize_panes();
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    let dir = fixture.tmp.path().join("p3");
    fixture.dialog.push_save(Some(dir));
    fixture.file_item("名前を付けて保存…");
    stop.wait_arrived();
    fixture.harness.run();
    assert!(fixture.session().is_saving());

    let list = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.drag(list, list + vec2(20.0, 0.0));
    let side = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(side, side - vec2(20.0, 0.0));
    assert_close(fixture.app().track_list_width(), 320.0, "保存中に変えた幅");
    assert_close(fixture.app().side_pane_width(), 420.0, "保存中に変えた幅");

    stop.release();
    fixture.wait_saved();
    let saved = fixture.tmp.path().join("p3.voxproj");
    assert_eq!(json_field(&saved, "track_list_width"), "300.0");
    assert_eq!(json_field(&saved, "inspector_width"), "400.0");
}

// ---- ST3、ST4: 表示設定の panels.status ----

#[test]
fn st3_opening_or_recovering_with_status_false_still_draws_the_status_bar() {
    // `false` と `true` のどちらを開いても、開けて、ステータス表示が描かれる。 その後に「新規プロジェクト」にしても描かれる
    for value in ["false", "true"] {
        let mut fixture = Fixture::new("p-st3");
        let source = fixture.write_a();
        let dir = make_project(fixture.tmp.path(), "p", &[&source], &[]);
        if value == "false" {
            // 書き出した値は true。 false の場合だけ書き換える (書き換えで内容が変わらないとテストが失敗するため)
            edit_project(&dir, |text| set_value(text, "status", "false"));
        }
        fixture.open_dir(&dir);
        assert_eq!(fixture.track_count(), 1, "status={value}");
        assert!(fixture.app().layout().status.is_some(), "status={value}");
        assert!(fixture.project_line().is_some(), "status={value}");

        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 0, "status={value}");
        assert!(fixture.app().layout().status.is_some(), "status={value}");
    }
}

#[test]
fn st4_saving_writes_status_true() {
    let mut fixture = Fixture::new("p-st4");
    let source = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "p", &[&source], &[]);
    edit_project(&dir, |text| set_value(text, "status", "false"));
    fixture.open_dir(&dir);
    // 右ペインだけを隠してから保存する。 `status` のほかの値は、そのときの表示のとおり
    fixture.toggle_panel("右ペイン");
    let saved = fixture.save_as("st4");
    let text = std::fs::read_to_string(saved.join("project.json")).unwrap();
    assert!(text.contains("\"status\": true"), "{text}");
    assert!(text.contains("\"track_list\": true"), "{text}");
    assert!(text.contains("\"inspector\": false"), "{text}");

    // 左のトラック一覧だけを隠した場合も、`status` は `true`
    fixture.toggle_panel("右ペイン");
    fixture.toggle_panel("トラック一覧");
    let saved = fixture.save_as("st4b");
    let text = std::fs::read_to_string(saved.join("project.json")).unwrap();
    assert!(text.contains("\"status\": true"), "{text}");
    assert!(text.contains("\"track_list\": false"), "{text}");
    assert!(text.contains("\"inspector\": true"), "{text}");
}

// ---- S28、S28b、S28c、S28d: 手で書き換えたファイル ----

/// 48000 Hz、モノラル、48000 フレームの `n.wav` のトラックを 1 つ持つプロジェクト `c<index>` を作る。
fn n_project(fixture: &Fixture, index: usize) -> PathBuf {
    let n = fixture
        .tmp
        .write("n.wav", &wav_f32(1, 48000, &vec![0.0; 48000]));
    make_project(fixture.tmp.path(), &format!("c{index}"), &[&n], &[])
}

#[test]
fn s28_a_values_outside_the_ranges_are_clamped_and_the_history_is_dropped() {
    let mut fixture = Fixture::new("p-s28a");
    let a = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "c", &[&a], &[]);
    edit_project(&dir, |text| {
        let text = set_value(text, "volume_db", "100.0");
        let text = set_value(&text, "pan", "-3.0");
        let text = set_value(&text, "pixels_per_second", "0.1");
        set_value(&text, "track_list_width", "1000.0")
    });
    let handle = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_eq!(fixture.open_outcome(&dir), Outcome::OpenedWithoutHistory);
    assert_eq!(fixture.volume(), 6.0);
    assert_eq!(fixture.track_at(0).pan, -1.0);
    let view = fixture.app().view_settings();
    assert_eq!(view.pixels_per_second, 0.5);
    // ファイルの幅は使わず、画面の幅のまま (端に丸めることは vox-io の s28_a で確かめる)
    assert_eq!(view.track_list_width, 300.0);
}

#[test]
fn s28_b_a_number_beyond_f64_cannot_be_opened() {
    let mut fixture = Fixture::new("p-s28b");
    let a = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "c", &[&a], &[]);
    edit_project(&dir, |text| set_value(text, "volume_db", "1e999"));
    assert_eq!(
        fixture.open_outcome(&dir),
        Outcome::Error(cannot_open_message(&dir))
    );
}

#[test]
fn s28_c_the_view_settings_are_clamped_at_both_edges() {
    // (キー, 書き込む値, 表示設定を読む関数, 期待値)
    type Read = fn(&ViewSettings) -> f64;
    // 幅の行は、ファイルの幅を使わないので、期待値は画面の幅 (右ペイン 400、トラック一覧 300)。 端に丸めることは
    // vox-io の s28_c で確かめる
    let cases: Vec<(&str, &str, Read, f64)> = vec![
        ("inspector_width", "199", |v| v.inspector_width, 400.0),
        ("inspector_width", "200", |v| v.inspector_width, 400.0),
        ("inspector_width", "480", |v| v.inspector_width, 400.0),
        ("inspector_width", "481", |v| v.inspector_width, 400.0),
        ("view_start", "-0.5", |v| v.view_start.0, 0.0),
        ("view_start", "0", |v| v.view_start.0, 0.0),
        (
            "pixels_per_second",
            "65536",
            |v| v.pixels_per_second,
            65536.0,
        ),
        (
            "pixels_per_second",
            "65537",
            |v| v.pixels_per_second,
            65536.0,
        ),
        ("pixels_per_second", "0.5", |v| v.pixels_per_second, 0.5),
        ("pixels_per_second", "0.49", |v| v.pixels_per_second, 0.5),
        ("track_list_width", "119", |v| v.track_list_width, 300.0),
        ("track_list_width", "120", |v| v.track_list_width, 300.0),
        ("track_list_width", "480", |v| v.track_list_width, 300.0),
        ("track_list_width", "481", |v| v.track_list_width, 300.0),
    ];
    for (index, (key, value, read, expected)) in cases.into_iter().enumerate() {
        let mut fixture = Fixture::new("p-s28c");
        let a = fixture.write_a();
        let dir = make_project(fixture.tmp.path(), &format!("c{index}"), &[&a], &[]);
        edit_project_lenient(&dir, |text| set_value(text, key, value));
        fixture.resize_panes();
        assert_eq!(
            fixture.open_outcome(&dir),
            Outcome::Opened,
            "{key} = {value}"
        );
        assert_eq!(fixture.track_count(), 1, "{key} = {value}");
        assert_eq!(
            read(&fixture.app().view_settings()),
            expected,
            "{key} = {value}"
        );
    }
}

/// S28b の 1 項目: トラックのキーと書き込む値、読み出して比べる値。
#[derive(Debug, Clone, Copy)]
enum Field {
    Volume(f64),
    Pan(f64),
    FadeIn(u64),
    FadeOut(u64),
    Offset(i64),
}

#[test]
fn s28b_the_track_settings_are_clamped_at_both_edges_without_the_lost_history_message() {
    // (JSON に書く値, 読み出す値)
    let cases: Vec<(&str, &str, Field)> = vec![
        ("volume_db", "-60.0", Field::Volume(-60.0)),
        ("volume_db", "6.0", Field::Volume(6.0)),
        ("volume_db", "5.9", Field::Volume(5.9)),
        ("volume_db", "6.1", Field::Volume(6.0)),
        ("volume_db", "-60.1", Field::Volume(-60.0)),
        ("pan", "-1.0", Field::Pan(-1.0)),
        ("pan", "1.0", Field::Pan(1.0)),
        ("pan", "0.99", Field::Pan(0.99)),
        ("pan", "1.01", Field::Pan(1.0)),
        ("pan", "-1.01", Field::Pan(-1.0)),
        ("fade_in", "48000", Field::FadeIn(48000)),
        ("fade_in", "48001", Field::FadeIn(48000)),
        ("fade_in", "0", Field::FadeIn(0)),
        ("fade_in", "-1", Field::FadeIn(0)),
        ("fade_out", "47999", Field::FadeOut(47999)),
        ("fade_out", "48000", Field::FadeOut(48000)),
        ("fade_out", "48001", Field::FadeOut(48000)),
        ("fade_out", "0", Field::FadeOut(0)),
        ("fade_out", "-1", Field::FadeOut(0)),
        ("offset", "172800000", Field::Offset(172800000)),
        ("offset", "172800001", Field::Offset(172800000)),
        ("offset", "-172800000", Field::Offset(-172800000)),
        ("offset", "-172800001", Field::Offset(-172800000)),
    ];
    for (index, (key, value, expected)) in cases.into_iter().enumerate() {
        let mut fixture = Fixture::new("p-s28bb");
        let dir = n_project(&fixture, index);
        let hash = json_field(&dir, "source");
        edit_project_lenient(&dir, |text| set_value(text, key, value));
        // history.bin は、書き換えた後のトラックだけを持つ 1 つの版 (`tracks` のキーは書き換える前のまま) にする
        let track = format!(
            "{{\"id\":1,\"role\":\"CoverVocal\",\"source\":{hash},\"name\":\"n\",\"volume_db\":{},\"pan\":{},\"fade_in\":{},\"fade_out\":{},\"mute\":false,\"solo\":false,\"visible\":true,\"offset\":{},\"offset_by_hand\":false,\"key\":null,\"analysis\":null}}",
            if key == "volume_db" { value } else { "0.0" },
            if key == "pan" { value } else { "0.0" },
            if key == "fade_in" { value } else { "0" },
            if key == "fade_out" { value } else { "0" },
            if key == "offset" { value } else { "0" },
        );
        edit_history(&dir, |_| {
            format!(
                "{{\"phrases\":{{}},\"tracks\":{{\"k\":{track}}},\"versions\":[{{\"next_track_id\":2,\"tracks\":[\"k\"],\"key\":{{\"detected\":null,\"manual\":null}},\"tempo\":{{\"origin\":{{\"track\":null,\"seconds\":0.0}},\"detected\":null,\"manual\":null,\"time_signature\":\"4/4\"}},\"analyzed_karaoke\":null,\"auto_pitch\":null}}],\"current\":0}}"
            )
        });
        assert_eq!(
            fixture.open_outcome(&dir),
            Outcome::Opened,
            "{key} = {value}"
        );
        let opened = fixture.track_at(0);
        match expected {
            Field::Volume(v) => assert_eq!(opened.volume_db, v, "{key} = {value}"),
            Field::Pan(v) => assert_eq!(opened.pan, v, "{key} = {value}"),
            Field::FadeIn(v) => assert_eq!(opened.fade_in.0, v, "{key} = {value}"),
            Field::FadeOut(v) => assert_eq!(opened.fade_out.0, v, "{key} = {value}"),
            Field::Offset(v) => assert_eq!(opened.offset.0, v, "{key} = {value}"),
        }
    }
}

#[test]
fn s28c_broken_project_json_cannot_be_opened_and_broken_history_loses_only_the_history() {
    use Outcome::{Opened, OpenedWithoutHistory};
    // (ラベル, 書き換え (プロジェクトのフォルダを受け取る), 期待する結果。 `None` は「開けない」の文)
    type Edit = Box<dyn Fn(&Path)>;
    let project =
        |edit: fn(&str) -> String| -> Edit { Box::new(move |dir: &Path| edit_project(dir, edit)) };
    let history =
        |edit: fn(&str) -> String| -> Edit { Box::new(move |dir: &Path| edit_history(dir, edit)) };
    let cases: Vec<(&str, Edit, Option<Outcome>)> = vec![
        (
            "(a) name が空",
            project(|t| set_value(t, "name", "\"\"")),
            None,
        ),
        (
            "(b) role が Lead",
            project(|t| set_value(t, "role", "\"Lead\"")),
            None,
        ),
        (
            "(c) fade_in が 1.5",
            project(|t| set_value(t, "fade_in", "1.5")),
            None,
        ),
        (
            "(d) offset が 1.0",
            project(|t| set_value(t, "offset", "1.0")),
            None,
        ),
        (
            "(e) schema_version が 1.0",
            project(|t| set_value(t, "schema_version", "1.0")),
            None,
        ),
        ("(f) id が重なる", project(duplicate_first_track), None),
        (
            "(g) next_track_id が 1",
            project(|t| set_value(t, "next_track_id", "1")),
            None,
        ),
        (
            "(h) current が versions の数",
            history(|t| set_value(t, "current", "2")),
            Some(OpenedWithoutHistory),
        ),
        (
            "(i) tracks にないハッシュ",
            history(|t| {
                t.replacen(
                    "\"versions\":[{\"next_track_id\":1,\"tracks\":[]",
                    &format!(
                        "\"versions\":[{{\"next_track_id\":1,\"tracks\":[\"{}\"]",
                        "0".repeat(64)
                    ),
                    1,
                )
            }),
            Some(OpenedWithoutHistory),
        ),
        (
            "(m) 現在の版の next_track_id が 1",
            history(|t| {
                let at = t
                    .rfind("\"next_track_id\":2")
                    .expect("next_track_id がある");
                format!(
                    "{}\"next_track_id\":1{}",
                    &t[..at],
                    &t[at + "\"next_track_id\":2".len()..]
                )
            }),
            Some(OpenedWithoutHistory),
        ),
        (
            "(n) mute が文字列",
            project(|t| set_value(t, "mute", "\"yes\"")),
            None,
        ),
        (
            "(o) name が数",
            project(|t| set_value(t, "name", "1")),
            None,
        ),
        (
            "(p) tracks がオブジェクト",
            project(|t| replace_tracks_array(t, "{}")),
            None,
        ),
        (
            "(q) sources が重なる",
            project(duplicate_first_source),
            None,
        ),
        (
            "(r) 未知のキー",
            project(|t| {
                let t = t.replacen(
                    "\"schema_version\": 9,",
                    "\"schema_version\": 9,\n  \"extra\": 1,",
                    1,
                );
                let t = t.replacen(
                    "\"next_track_id\": 2,",
                    "\"extra\": 1,\n    \"next_track_id\": 2,",
                    1,
                );
                t.replacen("\"id\": 1,", "\"extra\": 1,\n        \"id\": 1,", 1)
            }),
            Some(Opened),
        ),
        (
            "(s) current が -1",
            history(|t| set_value(t, "current", "-1")),
            Some(OpenedWithoutHistory),
        ),
        (
            "(t) fade_in が 1e2",
            project(|t| set_value(t, "fade_in", "1e2")),
            None,
        ),
    ];
    for (index, (label, edit, expected)) in cases.into_iter().enumerate() {
        let mut fixture = Fixture::new("p-s28c");
        let a = fixture.write_a();
        let dir = make_project(fixture.tmp.path(), &format!("c{index}"), &[&a], &[]);
        edit(&dir);
        let expected = expected.unwrap_or_else(|| Outcome::Error(cannot_open_message(&dir)));
        assert_eq!(fixture.open_outcome(&dir), expected, "{label}");
    }
}

#[test]
fn s28c_j_broken_project_json_wins_over_a_newer_history_header() {
    let mut fixture = Fixture::new("p-s28cj");
    let a = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "c", &[&a], &[]);
    edit_project(&dir, |text| set_value(text, "name", "\"\""));
    set_history_header_version(&dir, 10);
    assert_eq!(
        fixture.open_outcome(&dir),
        Outcome::Error(cannot_open_message(&dir))
    );
}

#[test]
fn s28c_k_and_l_a_project_without_tracks_needs_a_next_track_id_of_at_least_one() {
    // (k) next_track_id が 0 (project.json と history.bin の両方)
    let mut fixture = Fixture::new("p-s28ck");
    let dir = make_project(fixture.tmp.path(), "none0", &[], &[]);
    edit_project(&dir, |text| set_value(text, "next_track_id", "0"));
    edit_history(&dir, |text| {
        text.replace("\"next_track_id\":1", "\"next_track_id\":0")
    });
    assert_eq!(
        fixture.open_outcome(&dir),
        Outcome::Error(cannot_open_message(&dir))
    );

    // (l) next_track_id が 1: 開ける。 次に読み込んだトラックの識別子は 1
    let mut fixture = Fixture::new("p-s28cl");
    let dir = make_project(fixture.tmp.path(), "none1", &[], &[]);
    assert_eq!(fixture.open_outcome(&dir), Outcome::Opened);
    assert_eq!(fixture.track_count(), 0);
    fixture.load_a();
    assert_eq!(fixture.track_id(0), TrackId(1));
}

#[test]
fn s28d_the_source_list_values_have_exact_edges() {
    // (キー, 書き込む値, 開けるか)
    let cases: Vec<(&str, &str, bool)> = vec![
        ("sample_rate", "7999", false),
        ("sample_rate", "8000", true),
        ("sample_rate", "384000", true),
        ("sample_rate", "384001", false),
        ("channels", "0", false),
        ("channels", "1", true),
        ("channels", "2", true),
        ("channels", "3", false),
        ("frames", "0", false),
        ("frames", "1", true),
        ("id", "0", false),
        ("id", "1", true),
        ("offset", "9223372036854775807", true),
        ("offset", "9223372036854775808", false),
        ("offset", "-9223372036854775808", true),
        ("offset", "-9223372036854775809", false),
    ];
    for (index, (key, value, opens)) in cases.into_iter().enumerate() {
        let mut fixture = Fixture::new("p-s28d");
        let dir = n_project(&fixture, index);
        edit_project_lenient(&dir, |text| set_value(text, key, value));
        let outcome = fixture.open_outcome(&dir);
        if opens {
            assert!(
                matches!(outcome, Outcome::Opened | Outcome::OpenedWithoutHistory),
                "{key} = {value}: {outcome:?}"
            );
            let source = fixture
                .session()
                .registry()
                .get(&fixture.track_at(0).source)
                .cloned();
            let source = source.expect("ソースが登録されている");
            assert_eq!(
                (source.sample_rate, source.channels, source.frames.0),
                (48000, 1, 48000),
                "{key} = {value}: ファイルから用意した値"
            );
            if key == "offset" {
                let expected = if value.starts_with('-') {
                    -172800000
                } else {
                    172800000
                };
                assert_eq!(fixture.track_at(0).offset.0, expected, "{key} = {value}");
            }
        } else {
            assert_eq!(
                outcome,
                Outcome::Error(cannot_open_message(&dir)),
                "{key} = {value}"
            );
        }
    }
}

#[test]
fn s28d_e_a_hash_that_is_not_64_lowercase_hex_digits_cannot_be_opened() {
    for (index, edit) in [
        (|hash: &str| hash.to_uppercase()) as fn(&str) -> String,
        |hash: &str| hash[..hash.len() - 1].to_string(),
    ]
    .into_iter()
    .enumerate()
    {
        let mut fixture = Fixture::new("p-s28de");
        let dir = n_project(&fixture, index);
        let hash = json_field(&dir, "source");
        let hash = hash.trim_matches('"').to_string();
        edit_project(&dir, |text| text.replace(&hash, &edit(&hash)));
        assert_eq!(
            fixture.open_outcome(&dir),
            Outcome::Error(cannot_open_message(&dir))
        );
    }
}

// ---- S14、S15、S16、S22、S26、S35、S49、S51、S52: 参照切れと再リンク ----

#[test]
fn s14_a_deleted_source_shows_the_missing_label_and_the_lane_text() {
    let (mut fixture, a, _project) = s14("p-s14", None);
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(
        fixture.lane_texts("音源が見つかりません: "),
        [format!("音源が見つかりません: {}", a.display())]
    );
    // 参照切れのトラックの音量を変えて Undo できる
    fixture.set_volume(-6.0);
    assert_eq!(fixture.volume(), -6.0);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.missing_rows(), [0]);
}

#[test]
fn s15_relinking_with_a_copy_clears_the_missing_state_and_marks_the_project_changed() {
    let (mut fixture, a, _project) = s14("p-s15", None);
    fixture.show_detail();
    let copy_dir = fixture.tmp.path().join("copies");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy = copy_dir.join("a-copy.wav");
    std::fs::write(&copy, l1_wav()).unwrap();
    fixture.click_row(0);
    fixture.dialog.push(Some(copy.clone()));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    assert!(fixture.missing_rows().is_empty());
    assert!(fixture.lane_texts("音源が見つかりません: ").is_empty());
    assert_eq!(fixture.source_path(0), copy);
    assert!(fixture.project_line_is("プロジェクト: two.voxproj (未保存の変更あり)"));
    assert!(fixture.error_messages().is_empty());
    let _ = a;

    fixture.set_volume(-6.0);
    fixture.edit_menu("元に戻す");
    assert!(fixture.missing_rows().is_empty());
    assert_eq!(fixture.source_path(0), copy);
}

#[test]
fn s15_relinking_with_a_different_file_shows_the_message_and_keeps_the_missing_state() {
    let (mut fixture, a, _project) = s14("p-s15b", None);
    fixture.show_detail();
    let mut other = l1_wav();
    // b.wav: a.wav の最後のサンプルを 32766 に変えた WAV
    let len = other.len();
    other[len - 2..].copy_from_slice(&32766i16.to_le_bytes());
    let b = fixture.tmp.write("b.wav", &other);
    fixture.click_row(0);
    fixture.dialog.push(Some(b));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    assert_eq!(
        fixture.error_messages(),
        [
            "選んだファイルは元の音源と内容が異なるため、再リンクできません。元の音源と同じファイルを選んでください。"
        ]
    );
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(fixture.source_path(0), a);
}

#[test]
fn s16_a_source_overwritten_with_other_content_is_missing_with_its_own_text() {
    let mut fixture = Fixture::new("p-s16");
    let a = fixture.write_a();
    let project = make_project(fixture.tmp.path(), "one", &[&a], &[]);
    let mut other = l1_wav();
    let len = other.len();
    other[len - 2..].copy_from_slice(&32766i16.to_le_bytes());
    std::fs::write(&a, other).unwrap();
    fixture.open_dir(&project);
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(
        fixture.lane_texts("音源の内容が保存時と異なります: "),
        [format!("音源の内容が保存時と異なります: {}", a.display())]
    );
}

#[test]
fn s22_a_source_that_cannot_be_read_is_missing_with_its_own_text() {
    let fs = ScriptFs::new();
    fs.fail(
        Op::OpenRead,
        "a.wav",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    let mut fixture = Fixture::with_fs("p-s22", Arc::clone(&fs));
    let a = fixture.write_a();
    let other = fixture.tmp.write("q.wav", &wav_f32(1, 48000, &[0.25]));
    let project = make_project(fixture.tmp.path(), "two", &[&a, &other], &[]);
    fixture.open_dir(&project);
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(
        fixture.lane_texts("音源を読み込めません: "),
        [format!("音源を読み込めません: {}", a.display())]
    );
}

#[test]
fn s26_the_relink_job_row_has_a_cancel_button_and_an_unreadable_file_shows_the_message() {
    // (a) 読み取りを止め、止まっている間に「キャンセル」を押す
    let fs = ScriptFs::new();
    let (mut fixture, a, _project) = s14("p-s26a", Some(Arc::clone(&fs)));
    fixture.show_detail();
    let copy_dir = fixture.tmp.path().join("copies");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy = copy_dir.join("a-copy.wav");
    std::fs::write(&copy, l1_wav()).unwrap();
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a-copy.wav"));
    fixture.click_row(0);
    fixture.dialog.push(Some(copy.clone()));
    fixture.click_button("再リンク");
    stop.wait_arrived();
    fixture.harness.run();
    assert_eq!(
        fixture
            .labels_starting_with("再リンクしています: a-copy.wav ")
            .len(),
        1
    );
    fixture.click_button("キャンセル");
    stop.release();
    fixture.wait_jobs();
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(fixture.source_path(0), a);
    assert!(
        fixture
            .labels_starting_with("再リンクしています: ")
            .is_empty()
    );

    // (b) a-copy.wav の読み取りが I/O エラーになる
    let fs = ScriptFs::new();
    let (mut fixture, a, _project) = s14("p-s26b", Some(Arc::clone(&fs)));
    fixture.show_detail();
    let copy_dir = fixture.tmp.path().join("copies");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy = copy_dir.join("a-copy.wav");
    std::fs::write(&copy, l1_wav()).unwrap();
    fs.fail(
        Op::OpenRead,
        "a-copy.wav",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    fixture.click_row(0);
    fixture.dialog.push(Some(copy.clone()));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    assert_eq!(
        fixture.error_messages(),
        [format!(
            "「{}」を読み込めなかったため、再リンクできません。ファイルを読み取れるかを確かめてください。",
            copy.display()
        )]
    );
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(fixture.source_path(0), a);
}

#[test]
fn s35_loading_a_same_content_file_relinks_the_missing_tracks() {
    let (mut fixture, _a, _project) = s14("p-s35", None);
    let copy_dir = fixture.tmp.path().join("copies");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy = copy_dir.join("a-copy.wav");
    std::fs::write(&copy, l1_wav()).unwrap();
    fixture.start_load("カラオケ音源", &copy);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 3);
    assert!(fixture.missing_rows().is_empty());
    assert!(fixture.lane_texts("音源が見つかりません: ").is_empty());
    assert_eq!(fixture.source_path(0), copy);
    assert!(
        fixture
            .project_line()
            .is_some_and(|line| line.ends_with(UNSAVED))
    );

    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.track_count(), 2);
    assert!(fixture.missing_rows().is_empty());
    assert_eq!(fixture.source_path(0), copy);
}

/// デコードで常に失敗するデコーダー。
struct FailingDecoder;

impl Decoder for FailingDecoder {
    fn decode(
        &self,
        _src: &mut dyn ReadSeek,
        _len: u64,
        _sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError> {
        Err(DecodeError::Corrupt)
    }
}

#[test]
fn s49_a_source_whose_decoding_fails_opens_as_missing_without_an_error() {
    let mut fixture = Fixture::with_config("p-s49", |config, _| {
        config.decoder = Arc::new(FailingDecoder);
    });
    let a = fixture.write_a();
    let project = make_project(fixture.tmp.path(), "one", &[&a], &[]);
    let _ = std::fs::remove_dir_all(fixture.tmp.cache_dir());
    fixture.open_dir(&project);
    assert!(fixture.error_messages().is_empty());
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(
        fixture.lane_texts("音源を読み込めません: "),
        [format!("音源を読み込めません: {}", a.display())]
    );
}

#[test]
fn s51_the_relink_button_is_disabled_while_that_source_relinks_and_a_load_resolves_it() {
    let fs = ScriptFs::new();
    let (mut fixture, _a, _project) = s14("p-s51", Some(Arc::clone(&fs)));
    fixture.show_detail();
    let copy_dir = fixture.tmp.path().join("copies");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy = copy_dir.join("a-copy.wav");
    std::fs::write(&copy, l1_wav()).unwrap();
    let copy2 = copy_dir.join("a-copy2.wav");
    std::fs::write(&copy2, l1_wav()).unwrap();
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a-copy.wav"));
    fixture.click_row(0);
    // 参照切れのトラックを選ぶと「再リンク」ボタンが出て、ジョブの前は押せる
    assert!(
        !fixture
            .harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "再リンク")
            .accesskit_node()
            .is_disabled()
    );
    fixture.dialog.push(Some(copy));
    fixture.click_button("再リンク");
    stop.wait_arrived();
    fixture.harness.run();
    // (a) ジョブの最中は無効
    assert!(
        fixture
            .harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "再リンク")
            .accesskit_node()
            .is_disabled()
    );
    // (b) 同じ内容の別のコピーを「音声を読み込む」で読み込むと、参照切れが解消する
    fixture.start_load("カラオケ音源", &copy2);
    fixture.step_until("読み込みが終わらない", |f| {
        f.missing_rows().is_empty()
    });
    assert_eq!(fixture.source_path(0), copy2);
    stop.release();
    fixture.wait_jobs();
    assert_eq!(fixture.source_path(0), copy2);
}

#[test]
fn s51_the_relink_button_is_shown_only_for_a_missing_track() {
    let (mut fixture, _a, _project) = s14("p-s51b", None);
    fixture.show_detail();
    fixture.click_row(1);
    assert!(!fixture.has_button("再リンク"));
    fixture.click_row(0);
    assert!(fixture.has_button("再リンク"));
}

#[test]
fn s52_a_relative_source_path_is_missing_with_the_path_as_written() {
    let mut fixture = Fixture::new("p-s52");
    let a = fixture.write_a();
    let project = make_project(fixture.tmp.path(), "rel", &[&a], &[]);
    edit_project(&project, |text| {
        let start = text.find("\"path\": ").expect("path がある");
        let end = text[start..].find('\n').expect("行の終わり") + start;
        format!("{}\"path\": \"a.wav\",{}", &text[..start], &text[end + 1..])
    });
    fixture.open_dir(&project);
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(
        fixture.lane_texts("音源が見つかりません: "),
        ["音源が見つかりません: a.wav"]
    );
}
