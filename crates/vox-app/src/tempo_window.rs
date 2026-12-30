//! 「テンポと拍子」ウィンドウ。 再生位置の区切りの BPM、拍子、小節の頭、区切りを手で直す。
//!
//! 書き換えの規則は vox-core のコマンドだけが持つ。 ここは開閉、入力中の BPM の欄、ボタンを押したフレームの再生位置を
//! 持ち、ボタンを選べるかは同じコマンドを `Command::apply_to` で試して決める。 欄の文字の解釈は egui を持たない
//! 純粋な関数 (`bpm_command`) で行う。

use eframe::egui;
use vox_core::{Command, Seconds, Session, TEMPO_BPM_MAX, TEMPO_BPM_MIN, TimeSignature};

use crate::availability::Availability;
use crate::number_input::parse_number;
use crate::toolbar::format_bpm_value;
use crate::{menu_style, theme};

/// ウィンドウの題。
const TITLE: &str = "テンポと拍子";
/// 中身の幅 (px)。
const CONTENT_WIDTH: f32 = 240.0;
/// BPM の欄の幅 (px)。
const FIELD_WIDTH: f32 = 80.0;

const BAR_START: &str = "再生位置を小節の頭にする";
const ADD_SECTION: &str = "再生位置からテンポを変える";
/// 選べないボタンの理由 (feature doc f199 の `### 理由の表`)。
const NO_TEMPO: &str = "BPM を入力すると使えます";
const BPM_OUT_OF_RANGE: &str = "BPM が 20〜400 の外になるため、使えません";
const SECTION_STARTS_HERE: &str = "この位置では、もうテンポが切り替わっています";
const FIRST_SECTION: &str = "最初のテンポは削除できません";
const NO_DETECTED_TEMPO: &str = "自動で判定した値がありません";
const TEMPO_AS_DETECTED: &str = "自動で判定した値のままです";

/// ウィンドウの表示状態。 値 (テンポと拍子) はセッションのドキュメントが持つ。
#[derive(Default)]
pub struct TempoWindow {
    open: bool,
    /// BPM の欄にフォーカスがある間の入力。
    edit: Option<BpmEdit>,
    /// 再生位置を使うボタンを押したフレームの、ボタンの名前と再生位置。 ボタンを離すまで持つ。
    pressed_at: Option<(&'static str, Seconds)>,
}

/// BPM の欄の入力。
struct BpmEdit {
    /// 入力を始めたときの再生位置。 確定は、この位置の区切りに行う。
    at: Seconds,
    /// 入力を始めたときの表示。
    shown: String,
    /// 入力中の文字列。
    text: String,
}

/// ウィンドウの識別子。 前に出すときに、描くときと同じ層を指せるように固定する。
fn window_id() -> egui::Id {
    egui::Id::unique("tempo_window")
}

impl TempoWindow {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// ツールバーの BPM か拍子を押したとき。 閉じるときは入力中の欄を確定する。
    pub fn toggle(&mut self, session: &mut Session) {
        if self.open {
            self.commit_pending(session);
            self.close_and_discard();
        } else {
            self.open = true;
        }
    }

    /// 「解析」の「テンポと拍子…」を選んだとき。 すでに開いていれば、閉じずに前に出す (閉じていたウィンドウは、
    /// egui が前に出す)。
    pub fn open(&mut self, ctx: &egui::Context) {
        if self.open {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, window_id()));
        }
        self.open = true;
    }

    /// 入力中の欄があれば、フォーカスが外れたときと同じ規則で確定する。
    pub fn commit_pending(&mut self, session: &mut Session) {
        self.commit(session, Commit::Blur);
    }

    /// 確定せずに閉じる (ドキュメントの差し替え)。
    pub fn close_and_discard(&mut self) {
        *self = TempoWindow::default();
    }

    /// 描く。 押されたボタンか選ばれた拍子のコマンドを返す (適用は呼び出し側)。 BPM の欄の確定は中で適用する。
    /// `enabled` が偽なら、ウィンドウの全体を操作できない。 閉じていれば何もしない。
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        session: &mut Session,
        default_pos: egui::Pos2,
        enabled: bool,
    ) -> Option<Command> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let mut command = None;
        let window = egui::Window::new(TITLE)
            .id(window_id())
            .open(&mut open)
            .enabled(enabled)
            .collapsible(false)
            .resizable(false)
            // 指定しないと egui の既定の幅が残り、中身の右に余白ができる
            .default_width(CONTENT_WIDTH)
            .default_pos(default_pos);
        theme::show_window(window, ctx, |ui| {
            ui.set_width(CONTENT_WIDTH);
            command = self.show_rows(ui, session);
        });
        if !open {
            // 題の横の閉じるボタン (×) で閉じたフレーム
            self.commit_pending(session);
            self.close_and_discard();
        }
        // 開いたままの拍子の一覧は別の層なので、ウィンドウを無効にしても選べる
        command.filter(|_| enabled)
    }

    /// 中身を上から順に描く。
    fn show_rows(&mut self, ui: &mut egui::Ui, session: &mut Session) -> Option<Command> {
        // 最上段の行は場所だけを先に空け、BPM の欄の後で描く (欄が入力を始めた・終えた描画でも、欄の区切りを示す)
        let (_, section_rect) =
            ui.allocate_space(egui::vec2(CONTENT_WIDTH, theme::TEXT_ROW_HEIGHT));
        self.bpm_row(ui, session);
        let at = self
            .edit
            .as_ref()
            .map_or_else(|| session.playhead_seconds(), |edit| edit.at);
        section_title(ui, section_rect, session, at);

        // ここから下は、BPM の欄の確定を反映した版で、選べるかを決める
        let now = session.playhead_seconds();
        let grid = session.grid();
        let document = session.document();
        let changes = |command: &Command| command.apply_to(document, session.registry()).is_some();
        let has_tempo = document.tempo().layers.effective().is_some();
        // テンポがあるのに選べないときの理由は、ボタンごとに違う
        let blocked = |with_tempo| if has_tempo { with_tempo } else { NO_TEMPO };
        let mut chosen = None;

        ui.horizontal(|ui| {
            let width = (CONTENT_WIDTH - ui.spacing().item_spacing.x) / 2.0;
            for (label, factor) in [("半分にする", 0.5), ("2 倍にする", 2.0)] {
                let command = |at| {
                    grid.as_ref().map(|grid| Command::SetTempoBpm {
                        at,
                        bpm: grid.bpm_at(at) * factor,
                        keep_beats: true,
                    })
                };
                let reason = blocked(BPM_OUT_OF_RANGE);
                if let Some(command) =
                    self.position_button(ui, label, width, now, command, changes, reason)
                {
                    chosen = Some(command);
                }
            }
        });

        if let Some(time_signature) = time_signature_row(ui, document.tempo().time_signature) {
            chosen = Some(Command::SetTimeSignature { time_signature });
        }

        // 既に小節の頭にあると変化がないので、試さずにテンポの有無で決める
        if let Some(command) = self.position_button(
            ui,
            BAR_START,
            CONTENT_WIDTH,
            now,
            |at| Some(Command::SetBarStart { at }),
            |_| has_tempo,
            NO_TEMPO,
        ) {
            chosen = Some(command);
        }
        if let Some(command) = self.position_button(
            ui,
            ADD_SECTION,
            CONTENT_WIDTH,
            now,
            |at| Some(Command::AddTempoSection { at }),
            changes,
            blocked(SECTION_STARTS_HERE),
        ) {
            chosen = Some(command);
        }
        if let Some(command) = self.position_button(
            ui,
            "この区切りを削除する",
            CONTENT_WIDTH,
            now,
            |at| Some(Command::RemoveTempoSection { at }),
            changes,
            blocked(FIRST_SECTION),
        ) {
            chosen = Some(command);
        }
        let reset = Command::ResetTempo;
        let resettable = Availability::when(changes(&reset), || {
            Some(if document.tempo().layers.detected.is_none() {
                NO_DETECTED_TEMPO
            } else {
                TEMPO_AS_DETECTED
            })
        });
        if wide_button(ui, "自動判定の値に戻す", CONTENT_WIDTH, resettable).clicked() {
            chosen = Some(reset);
        }

        // 離したフレームのクリックは上で受けた。 外へ出て離したときもここで忘れる
        if !ui.input(|input| input.pointer.primary_down()) {
            self.pressed_at = None;
        }
        chosen
    }

    /// 再生位置の区切りか再生位置そのものを使う、幅が `width` のボタン。 ポインターで押したときは、押したフレームの
    /// 再生位置のコマンドを返す (再生中は、離すまでに再生位置が進み、区切りが変わりうる)。 選べるかも、押している間は
    /// 同じ位置で決める。 `command` が `None` なら選べない。 選べないときは `reason` をホバーで出す。
    #[allow(clippy::too_many_arguments)]
    fn position_button(
        &mut self,
        ui: &mut egui::Ui,
        label: &'static str,
        width: f32,
        now: Seconds,
        command: impl Fn(Seconds) -> Option<Command>,
        enabled: impl Fn(&Command) -> bool,
        reason: &'static str,
    ) -> Option<Command> {
        let pressed = self
            .pressed_at
            .filter(|(pressed, _)| *pressed == label)
            .map(|(_, at)| at);
        let command = command(pressed.unwrap_or(now));
        let availability =
            Availability::when(command.as_ref().is_some_and(enabled), || Some(reason));
        let response = wide_button(ui, label, width, availability);
        if response.enabled()
            && response.is_pointer_button_down_on()
            && ui.input(|input| input.pointer.primary_pressed())
        {
            self.pressed_at = Some((label, now));
        }
        command.filter(|_| response.clicked())
    }

    /// `BPM` の行。 フォーカスがない間は再生位置の区切りの値を出す。 Enter かほかをクリックして外れたら確定し、
    /// Esc で外れたら捨てる。
    fn bpm_row(&mut self, ui: &mut egui::Ui, session: &mut Session) {
        let at = session.playhead_seconds();
        let shown = session
            .grid()
            .map_or_else(String::new, |grid| format_bpm_value(grid.bpm_at(at)));
        let mut text = self
            .edit
            .as_ref()
            .map_or_else(|| shown.clone(), |edit| edit.text.clone());
        ui.horizontal(|ui| {
            let label = ui.label("BPM");
            let response = ui
                .add(
                    theme::text_field(&mut text)
                        .id(egui::Id::unique("tempo_window_bpm"))
                        .desired_width(FIELD_WIDTH),
                )
                .labelled_by(label.id);
            // 無効にした欄が外れても確定しない。 入力は残し、呼び出し側の `commit_pending` に任せる
            if !ui.is_enabled() {
                return;
            }
            if response.lost_focus() {
                // フォーカスが外れた次の描画でも真になるので、入力が残っているときだけ扱う
                let (escaped, entered) = ui.input(|input| {
                    (
                        input.key_pressed(egui::Key::Escape),
                        input.key_pressed(egui::Key::Enter),
                    )
                });
                if escaped {
                    self.edit = None;
                } else if let Some(edit) = &mut self.edit {
                    edit.text = text;
                    let commit = if entered { Commit::Enter } else { Commit::Blur };
                    self.commit(session, commit);
                }
            } else if response.has_focus() {
                match &mut self.edit {
                    Some(edit) => edit.text = text,
                    None => self.edit = Some(BpmEdit { at, shown, text }),
                }
            }
        });
    }

    /// 入力中の欄を確定して、入力を終える。
    fn commit(&mut self, session: &mut Session, commit: Commit) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        let current = session.grid().map(|grid| grid.bpm_at(edit.at));
        if let Some(command) = bpm_command(&edit.shown, &edit.text, commit, edit.at, current) {
            session.apply(command);
        }
    }
}

/// 最上段の、欄の値がどの区切りのものかを示す行。 `at` は欄の値の再生位置 (入力中は、入力を始めた位置)。 区切りが
/// 1 つ以下なら何も描かない (場所は呼び出し側がいつも空けていて、下の部品は動かない)。
fn section_title(ui: &mut egui::Ui, rect: egui::Rect, session: &Session, at: Seconds) {
    let Some(grid) = session.grid().filter(|grid| grid.section_count() >= 2) else {
        return;
    };
    let number = grid.section_first_bar(grid.section_at(at));
    // 子の `Ui` は、親の配置のカーソルを動かさない
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout))
        .label(format!("{number} 小節目からのテンポ"));
}

/// `拍子` の選択。 別の拍子を選んだときだけ返す。
fn time_signature_row(ui: &mut egui::Ui, current: TimeSignature) -> Option<TimeSignature> {
    let mut chosen = None;
    ui.horizontal(|ui| {
        let label = ui.label("拍子");
        let combo = egui::ComboBox::from_id_salt("tempo_window_time_signature")
            .selected_text(current.name());
        menu_style::combo_box(combo)
            .show_ui(ui, |ui| {
                for time_signature in TimeSignature::ALL {
                    let is_selected = time_signature == current;
                    let name = time_signature.name();
                    if menu_style::list_item(ui, is_selected, true, name).clicked() && !is_selected
                    {
                        chosen = Some(time_signature);
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
    chosen
}

/// 幅が `width` のボタン。 `availability` が押せなければ無効で、理由があればホバーで出す。
fn wide_button(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    availability: Availability,
) -> egui::Response {
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    let response = ui
        .add_enabled_ui(availability.enabled(), |ui| {
            ui.add_sized(size, egui::Button::new(label))
        })
        .inner;
    theme::hints(response, None, availability.reason())
}

/// 欄の確定のしかた。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Commit {
    Enter,
    Blur,
}

/// 欄の文字を確定するコマンド。 `current` は、入力を始めたときの区切りの今の BPM (テンポがなければ `None`)。
/// 文字を変えずに Enter を押したら、表示の文字ではなく `current` を手の値にする。
fn bpm_command(
    shown: &str,
    text: &str,
    commit: Commit,
    at: Seconds,
    current: Option<f64>,
) -> Option<Command> {
    let bpm = if text.trim() == shown {
        match commit {
            Commit::Enter => current?,
            Commit::Blur => return None,
        }
    } else {
        // 桁の多い数は無限大になる。 コマンドは有限でない値を拒むので、ここで範囲の端に収める
        parse_number(text)?.clamp(TEMPO_BPM_MIN, TEMPO_BPM_MAX)
    };
    Some(Command::SetTempoBpm {
        at,
        bpm,
        keep_beats: false,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use vox_core::{FakeOutput, SessionConfig, fake_device};
    use vox_testkit::TempDir;

    use super::*;

    const BAR_START: &str = "再生位置を小節の頭にする";
    const ADD_SECTION: &str = "再生位置からテンポを変える";

    fn set_bpm(bpm: f64) -> Option<Command> {
        Some(Command::SetTempoBpm {
            at: Seconds(1.0),
            bpm,
            keep_beats: false,
        })
    }

    fn command(shown: &str, text: &str, commit: Commit, current: Option<f64>) -> Option<Command> {
        bpm_command(shown, text, commit, Seconds(1.0), current)
    }

    #[test]
    fn w4_enter_without_a_change_keeps_the_exact_value() {
        assert_eq!(
            command("113.25", "113.25", Commit::Enter, Some(113.254)),
            set_bpm(113.254)
        );
    }

    #[test]
    fn w4_blur_without_a_change_does_nothing() {
        assert_eq!(
            command("113.25", "113.25", Commit::Blur, Some(113.254)),
            None
        );
        assert_eq!(
            command("113.25", " 113.25 ", Commit::Blur, Some(113.254)),
            None
        );
    }

    #[test]
    fn w3_a_changed_text_is_committed_by_enter_and_blur() {
        for commit in [Commit::Enter, Commit::Blur] {
            assert_eq!(
                command("113.25", "113.3", commit, Some(113.254)),
                set_bpm(113.3),
                "{commit:?}"
            );
        }
    }

    #[test]
    fn w3_the_ends_of_the_range() {
        let cases = [
            ("20", 20.0),
            ("19.99", 20.0),
            ("400", 400.0),
            ("400.01", 400.0),
            ("-5", 20.0),
        ];
        for (text, expected) in cases {
            assert_eq!(
                command("100", text, Commit::Enter, Some(100.0)),
                set_bpm(expected),
                "入力: {text}"
            );
        }
    }

    #[test]
    fn w3_a_very_long_number_is_the_upper_end() {
        let long = format!("1{}", "0".repeat(400));
        assert_eq!(
            command("100", &long, Commit::Enter, Some(100.0)),
            set_bpm(400.0)
        );
    }

    #[test]
    fn w3_an_unreadable_text_does_nothing() {
        for text in ["", "abc", "１２０", "1e2"] {
            for commit in [Commit::Enter, Commit::Blur] {
                assert_eq!(
                    command("100", text, commit, Some(100.0)),
                    None,
                    "入力: {text:?} {commit:?}"
                );
            }
        }
    }

    #[test]
    fn w3_enter_on_the_empty_field_without_tempo_does_nothing() {
        assert_eq!(command("", "", Commit::Enter, None), None);
    }

    // ---- 部品 (アプリにつながない形) ----

    struct State {
        window: TempoWindow,
        session: Session,
        returned: Vec<Command>,
        enabled: bool,
        // セッションより後に捨てる
        _dir: TempDir,
    }

    /// 偽のデバイスと一時フォルダの設定のセッションで、部品だけを描く。 テンポは 0 秒からの 120 BPM。
    fn harness(label: &str) -> Harness<'static, State> {
        let dir = TempDir::new(&format!("tempo-window-{label}"));
        let config = SessionConfig {
            cache_dir: dir.path().join("cache"),
            output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
            settings_dir: dir.path().join("settings"),
            models_dir: dir.path().join("models"),
            model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
            auto_analyze: false,
            ..SessionConfig::default()
        };
        let mut session = Session::new(config);
        assert!(session.apply(Command::SetTempoBpm {
            at: Seconds(0.0),
            bpm: 120.0,
            keep_beats: false,
        }));
        let state = State {
            window: TempoWindow::default(),
            session,
            returned: Vec::new(),
            enabled: true,
            _dir: dir,
        };
        Harness::builder()
            .with_size(egui::vec2(600.0, 600.0))
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, state: &mut State| {
                    let command = state.window.show(
                        ui.ctx(),
                        &mut state.session,
                        egui::pos2(20.0, 20.0),
                        state.enabled,
                    );
                    state.returned.extend(command);
                },
                state,
            )
    }

    fn open(harness: &mut Harness<'static, State>) {
        let state = harness.state_mut();
        state.window.toggle(&mut state.session);
        harness.run_steps(3);
        assert!(
            harness
                .query_by_role_and_label(Role::TextInput, "BPM")
                .is_some(),
            "BPM の欄がある"
        );
    }

    fn field_value(harness: &Harness<'static, State>) -> Option<String> {
        harness
            .get_by_role_and_label(Role::TextInput, "BPM")
            .accesskit_node()
            .value()
    }

    /// BPM の欄にフォーカスを移し、中身を `text` に打ち替える (確定はしない)。
    fn type_bpm(harness: &mut Harness<'static, State>, text: &str) {
        harness
            .get_by_role_and_label(Role::TextInput, "BPM")
            .click();
        harness.run_steps(2);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.event(egui::Event::Text(text.to_string()));
        harness.run_steps(2);
    }

    fn seek(harness: &mut Harness<'static, State>, seconds: f64) {
        harness.state_mut().session.seek(Seconds(seconds));
        harness.run_steps(2);
    }

    fn bpms(harness: &Harness<'static, State>) -> Vec<f64> {
        let tempo = harness.state().session.document().tempo();
        tempo
            .layers
            .effective()
            .map(|sections| sections.as_slice().iter().map(|s| s.bpm).collect())
            .unwrap_or_default()
    }

    fn add_section_at_8_seconds(harness: &mut Harness<'static, State>, bpm: f64) {
        let session = &mut harness.state_mut().session;
        assert!(session.apply(Command::AddTempoSection { at: Seconds(8.0) }));
        assert!(session.apply(Command::SetTempoBpm {
            at: Seconds(8.0),
            bpm,
            keep_beats: false,
        }));
        harness.run_steps(2);
    }

    #[test]
    fn w3_the_input_goes_to_the_section_where_it_started() {
        let mut harness = harness("field-section");
        add_section_at_8_seconds(&mut harness, 60.0);
        open(&mut harness);
        seek(&mut harness, 7.9);
        type_bpm(&mut harness, "100");
        seek(&mut harness, 9.0);
        assert_eq!(field_value(&harness).as_deref(), Some("100"), "打った文字");
        harness.key_press(egui::Key::Enter);
        harness.run_steps(3);
        assert_eq!(bpms(&harness), [100.0, 60.0]);
        assert_eq!(field_value(&harness).as_deref(), Some("60"), "再生位置の値");
    }

    #[test]
    fn w2_the_heading_names_the_section_of_the_input_while_editing() {
        let mut harness = harness("heading");
        add_section_at_8_seconds(&mut harness, 60.0);
        open(&mut harness);
        type_bpm(&mut harness, "100");
        seek(&mut harness, 8.0);
        assert!(harness.query_by_label("1 小節目からのテンポ").is_some());
        assert!(harness.query_by_label("5 小節目からのテンポ").is_none());
        harness.key_press(egui::Key::Enter);
        harness.run_steps(3);
        assert!(harness.query_by_label("5 小節目からのテンポ").is_some());
    }

    #[test]
    fn w3_escape_discards_the_input() {
        let mut harness = harness("escape");
        open(&mut harness);
        type_bpm(&mut harness, "100");
        harness.key_press(egui::Key::Escape);
        harness.run_steps(3);
        assert_eq!(bpms(&harness), [120.0]);
        assert_eq!(field_value(&harness).as_deref(), Some("120"));
    }

    #[test]
    fn w1_closing_commits_the_input_and_discarding_drops_it() {
        let mut harness = harness("close");
        open(&mut harness);
        type_bpm(&mut harness, "100");
        let state = harness.state_mut();
        state.window.toggle(&mut state.session);
        harness.run_steps(3);
        assert!(!harness.state().window.is_open());
        assert_eq!(bpms(&harness), [100.0]);

        open(&mut harness);
        type_bpm(&mut harness, "90");
        harness.state_mut().window.close_and_discard();
        harness.run_steps(3);
        assert!(!harness.state().window.is_open());
        assert_eq!(bpms(&harness), [100.0]);
    }

    #[test]
    fn w2_the_buttons_do_not_move_when_a_section_is_added() {
        let mut harness = harness("layout");
        open(&mut harness);
        let before = harness.get_by_label(ADD_SECTION).rect();
        assert!(harness.query_by_label("1 小節目からのテンポ").is_none());
        add_section_at_8_seconds(&mut harness, 60.0);
        assert!(harness.query_by_label("1 小節目からのテンポ").is_some());
        assert_eq!(harness.get_by_label(ADD_SECTION).rect(), before);
    }

    #[test]
    fn w7_a_pointer_press_uses_the_position_of_the_press_frame() {
        let mut harness = harness("press");
        open(&mut harness);
        seek(&mut harness, 1.0);
        let center = harness.get_by_label(BAR_START).rect().center();
        harness.hover_at(center);
        harness.run_steps(2);
        harness.drag_at(center);
        harness.step();
        seek(&mut harness, 2.0);
        harness.drop_at(center);
        harness.run_steps(2);
        assert_eq!(
            harness.state().returned,
            [Command::SetBarStart { at: Seconds(1.0) }]
        );
    }

    #[test]
    fn w7_a_press_released_outside_does_nothing_and_is_forgotten() {
        let mut harness = harness("release-outside");
        open(&mut harness);
        seek(&mut harness, 1.0);
        let center = harness.get_by_label(BAR_START).rect().center();
        let outside = egui::pos2(500.0, 500.0);
        harness.hover_at(center);
        harness.run_steps(2);
        harness.drag_at(center);
        harness.step();
        harness.hover_at(outside);
        harness.step();
        harness.drop_at(outside);
        harness.run_steps(2);
        assert_eq!(harness.state().returned, []);
        // ポインターを使わずに押すと、前に押した位置ではなく今の再生位置を使う
        seek(&mut harness, 2.0);
        harness.get_by_label(BAR_START).click_accesskit();
        harness.run_steps(2);
        assert_eq!(
            harness.state().returned,
            [Command::SetBarStart { at: Seconds(2.0) }]
        );
    }

    #[test]
    fn the_disabled_window_takes_no_input() {
        let mut harness = harness("disabled");
        harness.state_mut().enabled = false;
        open(&mut harness);
        for label in [BAR_START, ADD_SECTION, "半分にする", "2 倍にする"] {
            assert!(
                harness.get_by_label(label).accesskit_node().is_disabled(),
                "{label}"
            );
        }
        harness.get_by_label(BAR_START).click();
        harness.run_steps(3);
        assert_eq!(harness.state().returned, []);
    }
}
