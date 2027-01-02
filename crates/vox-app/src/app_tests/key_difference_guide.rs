//! ②-1 の原曲とのキーの差の行の画面のテスト (feature doc f231 の `### ②-1 の行` と T1・T2・T6・T9・T10)。
//!
//! 音符は解析せず、`push_version_for_test` で直に置く。 お手本は別に用意したオリジナルボーカル `prepared`、自分の歌は
//! 歌ってみたボーカル `cover` である。 期待値は feature doc の literal。

use egui::CornerRadius;
use egui::accesskit::Role;
use vox_core::test_doubles::autosave_fs::ScriptAutosaveFs;
use vox_core::test_estimator::GatedEstimator;
use vox_core::{
    AnalysisHash, AutosaveFs, Cents, Command, NoteId, Phrase, Pyin, TransposeSemitones,
    VocalAnalysis,
};

use super::guide::must_part;
use super::icon_button_disabled::{Look, faded, look_at, normal, pressed};
use super::vocal_separation::{Part, Scene, Setup, load_button, sentence};
use super::*;
use crate::guide_key_difference::KeyDifferencePress;
use crate::test_notes::base_note;
use crate::test_shapes::{corners_at, keep_long_presses, text_styles};

const LABEL: &str = "原曲とのキーの差";
const DOWN: &str = "半音下げる";
const UP: &str = "半音上げる";
const RESET: &str = "自動に戻す";
const ESTIMATED: &str = "推定";
/// 自信がないときの文。 迷う相手がないもの。
const LOW_CONFIDENCE: &str =
    "キーの差をはっきり推定できませんでした。合わないときは − と ＋ で直してください";
/// 迷う相手があるもの。 歌ってみたがお手本より 245 セント高いとき。
const LOW_CONFIDENCE_245: &str = "キーの差をはっきり推定できませんでした（＋2: 55%、＋3: 45%）。合わないときは − と ＋ で直してください";
const LABEL_HINT: &str = "自分の歌がオリジナルの歌より何半音高いか（＋）、低いか（−）を表します";
const UNKNOWN_HINT: &str =
    "お手本か歌ってみたボーカルの音符が少ないため、推定できません。 − と ＋ で決められます";
const AT_MIN: &str = "−24 より下げられません";
const AT_MAX: &str = "＋24 より上げられません";
const DASH: &str = "—";
const STEP_2: &str = "オリジナル基準で補正";
/// 位置の丸めの許容差 (px)。
const PIXEL_ROUNDING: f32 = 0.5;
/// 押せる `−`・`＋` の背景と記号の色。
const BUTTON_FILL: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const SYMBOL_COLOR: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEE);
/// 無効の `−`・`＋` の背景と記号の色 (上の 2 色を不透明度 0.5 にした色)。
const FADED_FILL: Color32 = Color32::from_rgba_premultiplied(21, 24, 29, 128);
const FADED_SYMBOL_COLOR: Color32 = Color32::from_rgba_premultiplied(115, 116, 119, 128);
/// ボタンの角。
const BUTTON_CORNER: CornerRadius = CornerRadius::same(18);

/// `vox-analysis` の推定のテストの旋律と同じ高さ (6000 セントからの差)。
const STEPS: [f64; 24] = [
    0.0, 200.0, 400.0, 400.0, 200.0, 0.0, 700.0, 700.0, 900.0, 700.0, 400.0, 200.0, 0.0, 0.0,
    200.0, 400.0, 500.0, 400.0, 200.0, 0.0, -500.0, -300.0, 0.0, 0.0,
];

/// 旋律の音符 1 つの長さ (44100 Hz で 0.5 秒)。
const HALF_SECOND: u64 = 22_050;

/// `count` 個の音符を持つ解析結果。 高さは旋律の繰り返しに `cents` を足したもの。
fn song(count: usize, cents: f64) -> VocalAnalysis {
    let notes = (0..count)
        .map(|index| {
            let mut note = base_note(index as u64 + 1, index as u64 * HALF_SECOND, HALF_SECOND);
            note.center.base = Cents(6000.0 + STEPS[index % STEPS.len()] + cents);
            note
        })
        .collect();
    VocalAnalysis {
        frames: AnalysisHash([0xcd; 32]),
        phrases: vec![Arc::new(Phrase::new(notes).expect("順に並んだ音符"))],
        next_note_id: NoteId(count as u64 + 1),
    }
}

pub(super) fn melody() -> VocalAnalysis {
    song(24, 0.0)
}

/// 24 個の旋律の高さを `cents` 動かしたもの。
pub(super) fn shifted(cents: f64) -> VocalAnalysis {
    song(24, cents)
}

/// 音符が足りず、キーの差を推定できない解析結果。
fn too_few_notes() -> VocalAnalysis {
    song(3, 0.0)
}

// ---- 期待する部品 ----

fn label() -> Part {
    sentence(LABEL)
}

fn down(disabled: bool) -> Part {
    (Role::Button, DOWN.to_string(), disabled)
}

fn up(disabled: bool) -> Part {
    (Role::Button, UP.to_string(), disabled)
}

fn estimated() -> Part {
    sentence(ESTIMATED)
}

fn reset() -> Part {
    (Role::Button, RESET.to_string(), false)
}

/// 数字が `number` で、右に `right` を出し、どのボタンも押せる行。
fn key_row(number: &str, right: Option<Part>) -> Vec<Part> {
    [label(), down(false), sentence(number), up(false)]
        .into_iter()
        .chain(right)
        .collect()
}

fn confident(number: &str) -> Vec<Part> {
    key_row(number, Some(estimated()))
}

/// 数字が `number` で、下に自信がないときの文 `text` を出す行。
fn low_confidence(number: &str, text: &str) -> Vec<Part> {
    let mut parts = confident(number);
    parts.push(sentence(text));
    parts
}

fn manual(number: &str) -> Vec<Part> {
    key_row(number, Some(reset()))
}

fn unknown() -> Vec<Part> {
    key_row(DASH, None)
}

// ---- 場面 ----

/// お手本と歌ってみたボーカルを読み込み、② を開いた場面。 どちらも未解析。
fn loaded(setup: Setup, label: &str) -> Scene {
    let mut scene = setup.launch(label);
    scene.open_more();
    scene.load_as("オリジナルボーカル", "prepared");
    scene.load_as("歌ってみたボーカル", "cover");
    scene
}

/// お手本の音符が `reference`、歌ってみたボーカルの音符が `own` の場面。 自動の解析はしない。
fn scene_of(label: &str, reference: VocalAnalysis, own: VocalAnalysis) -> Scene {
    let mut scene = loaded(Setup::new().manual_only(), label);
    scene.set_analysis("prepared", Some(reference));
    scene.set_analysis("cover", Some(own));
    scene
}

impl Scene {
    /// トラック `name` の解析結果を替えた版を積んで、描き直す。
    #[track_caller]
    fn set_analysis(&mut self, name: &str, analysis: Option<VocalAnalysis>) {
        let document = self.session().committed_document();
        let found = document.tracks().iter().find(|track| track.name == name);
        assert!(found.is_some(), "トラック「{name}」がある");
        let track = found.map(|track| track.id).unwrap();
        let document = document
            .with_track_analysis(track, analysis)
            .expect("トラックがある");
        self.session_mut().push_version_for_test(document);
        self.harness.run_steps(3);
    }

    /// お手本の行より下で、② の手順 2 より上の部品と文を、行ごとに、上の行から順、行の中は左から順に。 お手本の行が
    /// なければ空。
    fn key_lines(&self) -> Vec<Vec<(Part, egui::Rect)>> {
        let nodes = self.guide_nodes();
        let Some(top) = nodes
            .iter()
            .find(|(_, text, _, _)| text.starts_with("お手本の音符数 "))
            .map(|(_, _, _, rect)| rect.bottom())
        else {
            return Vec::new();
        };
        let bottom = nodes
            .iter()
            .find(|(_, text, _, _)| text == STEP_2)
            .map_or(f32::INFINITY, |(_, _, _, rect)| rect.center().y - 14.0);
        let mut below: Vec<_> = nodes
            .into_iter()
            .filter(|(_, _, _, rect)| rect.center().y > top && rect.center().y < bottom)
            .collect();
        below.sort_by(|a, b| a.3.center().y.total_cmp(&b.3.center().y));
        let mut lines: Vec<Vec<(Part, egui::Rect)>> = Vec::new();
        for (role, text, disabled, rect) in below {
            let part = ((role, text, disabled), rect);
            match lines.last_mut() {
                Some(line) if (rect.center().y - line[0].1.center().y).abs() < 12.0 => {
                    line.push(part);
                }
                _ => lines.push(vec![part]),
            }
        }
        for line in &mut lines {
            line.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        }
        lines
    }

    /// `key_lines` の部品を、折り返しに依らない順に並べたもの。
    fn key_parts(&self) -> Vec<Part> {
        self.key_lines()
            .into_iter()
            .flatten()
            .map(|(part, _)| part)
            .collect()
    }

    /// `key_lines` の文言を、行ごとに。
    fn key_texts(&self) -> Vec<Vec<String>> {
        self.key_lines()
            .into_iter()
            .map(|line| line.into_iter().map(|((_, text, _), _)| text).collect())
            .collect()
    }

    fn transpose(&self) -> Option<(bool, i32)> {
        self.session().effective_transpose().map(|value| {
            let manual = matches!(value, vox_core::EffectiveTranspose::Manual(_));
            (manual, value.semitones().get())
        })
    }

    /// 手の値を `semitones` にして描き直す。
    #[track_caller]
    fn set_manual(&mut self, semitones: i32) {
        assert!(TransposeSemitones::new(semitones).is_some(), "範囲の中");
        assert!(
            self.session_mut()
                .apply(Command::SetTransposeSemitones { semitones }),
            "手の値を決める"
        );
        self.harness.run_steps(3);
    }

    fn history_len(&self) -> usize {
        self.session().history_len()
    }

    /// 読み上げの名前が `name` のガイドのボタンの、一番上に描いた背景の (塗り, 角)。
    #[track_caller]
    fn button_fill(&self, name: &str) -> (Color32, CornerRadius) {
        let rect = must_part(self.guide_part(Role::Button, name)).0;
        let fill = corners_at(&self.shapes(), rect).pop();
        assert!(fill.is_some(), "「{name}」の背景を描く");
        fill.unwrap()
    }

    /// 読み上げの名前が `name` のガイドのボタンの中に描いた、記号 `symbol` の色 (不透明度を掛けた後の色)。
    #[track_caller]
    fn symbol_color(&self, name: &str, symbol: &str) -> Color32 {
        let rect = must_part(self.guide_part(Role::Button, name)).0;
        let colors: Vec<Color32> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text)
                    if text.galley.text() == symbol
                        && rect.contains(text.visual_bounding_rect().center()) =>
                {
                    Some(text.galley.rows[0].row.visuals.mesh.vertices[0].color)
                }
                _ => None,
            })
            .collect();
        assert_eq!(colors.len(), 1, "「{name}」の記号は 1 つ");
        colors[0]
    }

    /// `−` か `＋` の (背景の塗り, 角, 記号の色) が、無効なら薄い色、でなければふつうの色であること。
    #[track_caller]
    fn assert_step_button_look(&self, name: &str, symbol: &str, faded: bool, what: &str) {
        let (fill, color) = if faded {
            (FADED_FILL, FADED_SYMBOL_COLOR)
        } else {
            (BUTTON_FILL, SYMBOL_COLOR)
        };
        assert_eq!(
            (self.button_fill(name), self.symbol_color(name, symbol)),
            ((fill, BUTTON_CORNER), color),
            "{what}: 「{name}」"
        );
    }

    /// `−` か `＋` に描いたすべての背景の塗りと記号の色。 背景を重ねて描くと、塗りが 2 つになる。
    #[track_caller]
    fn step_button_colors(&self, name: &str) -> Look {
        let rect = must_part(self.guide_part(Role::Button, name)).0;
        look_at(&self.shapes(), rect)
    }
}

// ---- T9: 状態の表 ----

#[test]
fn t9_a_confident_estimate_has_the_number_and_the_estimated_mark() {
    let scene = scene_of("f231-t9-confident", melody(), shifted(-300.0));
    assert_eq!(scene.key_parts(), confident("\u{2212}3"));
    assert_eq!(scene.done_count(), 1);
}

#[test]
fn t1_a_cover_above_the_reference_has_a_plus_number() {
    let scene = scene_of("f231-t1-above", melody(), shifted(300.0));
    assert_eq!(scene.key_parts(), confident("\u{FF0B}3"));
}

#[test]
fn t9_a_low_confidence_estimate_has_the_sentence_until_a_manual_value_is_set() {
    let mut scene = scene_of("f231-t9-low", melody(), shifted(245.0));
    assert_eq!(
        scene.key_parts(),
        low_confidence("\u{FF0B}2", LOW_CONFIDENCE_245)
    );

    scene.click_guide(UP);
    assert_eq!(scene.key_parts(), manual("\u{FF0B}3"));

    scene.click_guide(RESET);
    assert_eq!(
        scene.key_parts(),
        low_confidence("\u{FF0B}2", LOW_CONFIDENCE_245)
    );
}

/// 割合の付いた文は、1 位の値が数字の欄と同じで先にあり、符号も同じ書き方である。
#[test]
fn t9_the_sentence_has_the_two_values_with_the_number_first() {
    let mut scene = scene_of("f231-t9-rival", melody(), shifted(-345.0));
    for (cents, number, text) in [
        (
            -345.0,
            "\u{2212}3",
            "キーの差をはっきり推定できませんでした（−3: 55%、−4: 45%）。合わないときは − と ＋ で直してください",
        ),
        (
            -255.0,
            "\u{2212}3",
            "キーの差をはっきり推定できませんでした（−3: 55%、−2: 45%）。合わないときは − と ＋ で直してください",
        ),
        (
            45.0,
            "0",
            "キーの差をはっきり推定できませんでした（0: 55%、＋1: 45%）。合わないときは − と ＋ で直してください",
        ),
    ] {
        scene.set_analysis("cover", Some(shifted(cents)));
        assert_eq!(scene.key_parts(), low_confidence(number, text), "{cents}");
    }

    // `−` を押しても文は消え、`自動に戻す` で戻る
    scene.set_analysis("cover", Some(shifted(-345.0)));
    scene.click_guide(DOWN);
    assert_eq!(scene.key_parts(), manual("\u{2212}4"));
    scene.click_guide(RESET);
    assert_eq!(
        scene.key_parts(),
        low_confidence(
            "\u{2212}3",
            "キーの差をはっきり推定できませんでした（−3: 55%、−4: 45%）。合わないときは − と ＋ で直してください"
        )
    );
}

/// 隣の半音と迷うのでなければ、割合を入れない。 歌ってみたがお手本より 2500 セント高いと、中央値の差から離れた
/// ＋13 になる。
#[test]
fn t9_the_sentence_without_a_rival_has_no_shares() {
    let scene = scene_of("f231-t9-no-rival", melody(), shifted(2500.0));
    assert_eq!(
        scene.key_parts(),
        low_confidence("\u{FF0B}13", LOW_CONFIDENCE)
    );
}

#[test]
fn t9_the_sentence_with_shares_wraps_inside_a_narrow_side_pane() {
    let mut scene = scene_of("f231-t9-rival-narrow", melody(), shifted(245.0));
    for width in [280.0, 200.0] {
        scene.drag_side_pane_to(width);
        let right_edge = scene.guide_area().right() - 8.0;
        // (行の数, 省略したか, 描いた範囲の右端)
        let drawn: Vec<(usize, bool, f32)> = scene
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == LOW_CONFIDENCE_245 => Some((
                    text.galley.rows.len(),
                    text.galley.elided,
                    text.visual_bounding_rect().right(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(drawn.len(), 1, "幅 {width}: 全文を 1 回描く");
        let (rows, elided, right) = drawn[0];
        assert!(
            rows >= 2 && !elided && right <= right_edge + PIXEL_ROUNDING,
            "幅 {width}: {rows} 行、省略 {elided}、右端 {right} は {right_edge} の内側"
        );
    }
}

#[test]
fn t9_a_manual_value_has_the_reset_button() {
    let mut scene = scene_of("f231-t9-manual", melody(), shifted(-300.0));
    scene.set_manual(5);
    assert_eq!(scene.key_parts(), manual("\u{FF0B}5"));
    scene.set_manual(0);
    assert_eq!(scene.key_parts(), manual("0"));
}

#[test]
fn t9_too_few_notes_show_the_dash_and_the_done_mark() {
    let scene = scene_of("f231-t9-unknown", melody(), too_few_notes());
    assert_eq!(scene.key_parts(), unknown());
    assert_eq!(scene.done_count(), 1);
}

#[test]
fn t9_the_row_needs_an_analyzed_cover_vocal() {
    let mut scene = Setup::new().manual_only().launch("f231-t9-no-cover");
    scene.open_more();
    scene.load_as("オリジナルボーカル", "prepared");
    scene.set_analysis("prepared", Some(melody()));
    let without = [load_button(), sentence("お手本の音符数 24")];
    assert_eq!(scene.original_step(), without, "歌ってみたボーカルがない");

    scene.load_as("歌ってみたボーカル", "cover");
    assert_eq!(scene.original_step(), without, "歌ってみたボーカルが未解析");

    scene.set_analysis("cover", Some(shifted(-300.0)));
    assert_eq!(scene.key_parts(), confident("\u{2212}3"));
}

#[test]
fn t9_the_row_needs_an_analyzed_reference() {
    let mut scene = loaded(Setup::new().manual_only(), "f231-t9-reference");
    scene.set_analysis("cover", Some(shifted(-300.0)));
    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            (Role::Button, "音符に分ける".to_string(), false)
        ]
    );
}

#[test]
fn t9_the_row_is_hidden_while_the_reference_is_analyzed_again() {
    let gate = GatedEstimator::new(Pyin::new());
    let setup = Setup::new().manual_only().estimator(gate.clone());
    let mut scene = loaded(setup, "f231-t9-reference-again");
    scene.set_analysis("prepared", Some(melody()));
    scene.set_analysis("cover", Some(shifted(-300.0)));
    assert_eq!(scene.key_parts(), confident("\u{2212}3"), "前提");

    scene.choose_menu_item("解析", "お手本の音符を解析し直す");
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence("お手本を音符に分けています… 10%")]
    );

    scene.click_button("キャンセル");
    scene.wait_jobs();
    assert_eq!(scene.key_parts(), confident("\u{2212}3"));
}

#[test]
fn t9_the_row_stays_while_the_cover_vocal_is_analyzed_again() {
    let gate = GatedEstimator::new(Pyin::new());
    let setup = Setup::new().manual_only().estimator(gate.clone());
    let mut scene = loaded(setup, "f231-t9-cover-again");
    scene.set_analysis("prepared", Some(melody()));
    scene.set_analysis("cover", Some(shifted(-300.0)));

    // トラック一覧は、歌ってみたボーカルが上に並ぶ
    scene.click_row(0);
    let cover = scene.track_id(1);
    assert_eq!(scene.app().selected_track(), Some(cover), "前提");
    scene.choose_menu_item("解析", "音符を解析し直す");
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert!(scene.session().analysis_running(cover), "前提");
    assert_eq!(scene.key_parts(), confident("\u{2212}3"));

    scene.click_button("キャンセル");
    scene.wait_jobs();
}

#[test]
fn t9_the_manual_value_comes_back_with_the_reference() {
    let mut scene = scene_of("f231-t9-removed", melody(), shifted(-300.0));
    scene.set_manual(-5);

    // お手本は、トラック一覧では歌ってみたボーカルの下に並ぶ
    scene.delete_row(1);
    assert_eq!(scene.original_step(), [load_button()]);
    assert_eq!(scene.transpose(), Some((true, -5)), "手の値は残る");

    scene.undo();
    assert_eq!(scene.key_parts(), manual("\u{2212}5"));

    scene.delete_row(1);
    scene.load_as("オリジナルボーカル", "another");
    scene.set_analysis("another", Some(shifted(100.0)));
    assert_eq!(scene.key_parts(), manual("\u{2212}5"));
}

// ---- T2: 歌ってみたボーカルが複数 ----

/// 使うのは、無音でない音符の合計時間が長いほうで、選んでいるトラックでは替わらない。 短いほうの `cover` は 20 個
/// (10 秒) でお手本より 3 半音高く、長いほうの `cover2` は 24 個 (12 秒) で 3 半音低い。
#[test]
fn t2_the_selected_track_does_not_change_the_number() {
    let mut scene = loaded(Setup::new().manual_only(), "f231-t2-selected");
    scene.load_as("歌ってみたボーカル", "cover2");
    scene.set_analysis("prepared", Some(melody()));
    scene.set_analysis("cover", Some(song(20, 300.0)));
    assert_eq!(
        scene.key_parts(),
        confident("\u{FF0B}3"),
        "前提: 短いほうを使うと別の数字"
    );
    scene.set_analysis("cover2", Some(shifted(-300.0)));
    assert_eq!(scene.key_parts(), confident("\u{2212}3"), "長いほうを使う");

    let mut selected = Vec::new();
    for row in 0..3 {
        scene.click_row(row);
        let id = scene.app().selected_track();
        let document = scene.session().committed_document();
        let found = document.tracks().iter().find(|track| Some(track.id) == id);
        selected.push(found.map(|track| track.name.clone()));
        assert_eq!(scene.key_parts(), confident("\u{2212}3"), "行 {row}");
    }
    assert_eq!(
        selected,
        ["cover", "cover2", "prepared"].map(|name| Some(name.to_string())),
        "3 本を順に選んだ"
    );
}

// ---- T10: 操作 ----

#[test]
fn t10_the_buttons_move_a_semitone_from_the_effective_value() {
    let mut scene = scene_of("f231-t10-press", melody(), shifted(-300.0));

    scene.click_guide(DOWN);
    assert_eq!(scene.key_parts(), manual("\u{2212}4"));
    assert_eq!(scene.transpose(), Some((true, -4)));

    scene.click_guide(RESET);
    assert_eq!(scene.key_parts(), confident("\u{2212}3"));
    assert_eq!(scene.transpose(), Some((false, -3)));

    scene.click_guide(UP);
    assert_eq!(scene.key_parts(), manual("\u{2212}2"));

    // 自動の値と同じ数に戻しても、手の値のまま
    scene.click_guide(DOWN);
    assert_eq!(scene.key_parts(), manual("\u{2212}3"));
    assert_eq!(scene.transpose(), Some((true, -3)));
}

#[test]
fn t10_from_the_dash_the_buttons_start_at_zero() {
    let mut scene = scene_of("f231-t10-dash", melody(), too_few_notes());

    scene.click_guide(DOWN);
    assert_eq!(scene.key_parts(), manual("\u{2212}1"));

    scene.click_guide(RESET);
    assert_eq!(scene.key_parts(), unknown());

    scene.click_guide(UP);
    assert_eq!(scene.key_parts(), manual("\u{FF0B}1"));
}

#[test]
fn t10_only_the_button_toward_the_end_of_the_range_is_disabled() {
    let mut scene = scene_of("f231-t10-ends", melody(), shifted(-300.0));
    for (value, number, down_disabled, up_disabled) in [
        (-24, "\u{2212}24", true, false),
        (-23, "\u{2212}23", false, false),
        (23, "\u{FF0B}23", false, false),
        (24, "\u{FF0B}24", false, true),
    ] {
        scene.set_manual(value);
        assert_eq!(
            scene.key_parts(),
            [
                label(),
                down(down_disabled),
                sentence(number),
                up(up_disabled),
                reset()
            ],
            "{value}"
        );
    }

    // 押せないボタンを押しても変わらない
    let history = scene.history_len();
    scene.click_guide(UP);
    assert_eq!(scene.transpose(), Some((true, 24)));
    assert_eq!(scene.history_len(), history);
}

#[test]
fn t10_a_disabled_button_is_drawn_as_the_enabled_one_at_half_opacity() {
    let mut scene = scene_of("f231-t10-look", melody(), shifted(-300.0));
    for (value, down_faded, up_faded) in [
        (-24, true, false),
        (-23, false, false),
        (23, false, false),
        (24, false, true),
    ] {
        scene.set_manual(value);
        scene.harness.remove_cursor();
        scene.harness.run_steps(3);
        let what = format!("{value}");
        scene.assert_step_button_look(DOWN, "\u{2212}", down_faded, &what);
        scene.assert_step_button_look(UP, "\u{FF0B}", up_faded, &what);
    }
}

/// 終了の待ちの間は画面の全体が無効になる。 薄くする不透明度は 1 回だけ掛かり、`自動に戻す` (ふつうのボタン) と
/// 同じ背景になる。
#[test]
fn t10_the_buttons_are_faded_only_once_while_closing() {
    let fs = ScriptAutosaveFs::new();
    let setup = Setup::new()
        .manual_only()
        .autosave(Arc::clone(&fs) as Arc<dyn AutosaveFs>);
    let mut scene = loaded(setup, "f231-t10-look-closing");
    scene.set_analysis("prepared", Some(melody()));
    scene.set_analysis("cover", Some(shifted(-300.0)));
    scene.set_manual(-4);
    let stop = scene.stop_the_shutdown(&fs);
    scene.harness.remove_cursor();
    scene.harness.run_steps(3);

    assert_eq!(scene.button_fill(RESET).0, FADED_FILL, "ふつうのボタン");
    scene.assert_step_button_look(DOWN, "\u{2212}", true, "終了の待ち");
    scene.assert_step_button_look(UP, "\u{FF0B}", true, "終了の待ち");
    stop.release();
}

/// 範囲の端で押せないことと、終了の待ちが重なっても、薄くするのは 1 回だけである。
#[test]
fn t10_a_button_at_the_end_of_the_range_is_faded_only_once_while_closing() {
    // (手の値, 待ちに入る前の `−`, 待ちに入る前の `＋`)
    for (value, down_before, up_before) in [(-24, faded(), normal()), (24, normal(), faded())] {
        let fs = ScriptAutosaveFs::new();
        let setup = Setup::new()
            .manual_only()
            .autosave(Arc::clone(&fs) as Arc<dyn AutosaveFs>);
        let mut scene = loaded(setup, "f231-t10-look-ends-closing");
        scene.set_analysis("prepared", Some(melody()));
        scene.set_analysis("cover", Some(shifted(-300.0)));
        scene.set_manual(value);
        scene.harness.remove_cursor();
        scene.harness.run_steps(3);
        assert_eq!(
            scene.step_button_colors(DOWN),
            down_before,
            "{value}、前: `−`"
        );
        assert_eq!(scene.step_button_colors(UP), up_before, "{value}、前: `＋`");

        let stop = scene.stop_the_shutdown(&fs);
        scene.harness.remove_cursor();
        scene.harness.run_steps(3);
        assert_eq!(
            scene.step_button_colors(DOWN),
            faded(),
            "{value}、待ちの間: `−`"
        );
        assert_eq!(
            scene.step_button_colors(UP),
            faded(),
            "{value}、待ちの間: `＋`"
        );
        stop.release();
    }
}

/// `−` か `＋` を押したまま終了の待ちに入ると、押下の色ではなく、通常の色を 1 回だけ薄くした色になる。
#[test]
fn t10_a_button_held_while_closing_starts_has_the_normal_colors_faded_once() {
    for (name, label) in [(DOWN, "f231-t10-held-down"), (UP, "f231-t10-held-up")] {
        let fs = ScriptAutosaveFs::new();
        let setup = Setup::new()
            .manual_only()
            .autosave(Arc::clone(&fs) as Arc<dyn AutosaveFs>);
        let mut scene = loaded(setup, label);
        scene.set_analysis("prepared", Some(melody()));
        scene.set_analysis("cover", Some(shifted(-300.0)));
        scene.set_manual(-4);
        // 保存のクリックは押下を離すので、保存してから押す
        scene.save_as("p");
        scene.harness.remove_cursor();
        scene.harness.run_steps(3);
        assert_eq!(scene.step_button_colors(name), normal(), "前: {name}");

        keep_long_presses(&scene.harness.ctx);
        let center = must_part(scene.guide_part(Role::Button, name)).0.center();
        scene.harness.hover_at(center);
        scene.harness.drag_at(center);
        scene.harness.run_steps(3);
        assert_eq!(
            scene.step_button_colors(name),
            pressed(),
            "押している: {name}"
        );

        let stop = scene.stop_the_saved_shutdown(&fs);
        assert!(
            scene
                .harness
                .ctx
                .input(|input| input.pointer.primary_down()),
            "押したまま: {name}"
        );
        assert_eq!(scene.step_button_colors(name), faded(), "待ちの間: {name}");
        stop.release();
    }
}

#[test]
fn t9_the_estimated_mark_and_the_sentence_are_small_text() {
    let scene = scene_of("f231-t9-small", melody(), shifted(245.0));
    assert_eq!(
        scene.key_parts(),
        low_confidence("\u{FF0B}2", LOW_CONFIDENCE_245),
        "前提"
    );
    for text in [ESTIMATED, LOW_CONFIDENCE_245] {
        let sizes: Vec<f32> = text_styles(&scene.harness, text)
            .into_iter()
            .map(|(size, _)| size)
            .collect();
        assert_eq!(sizes, [12.0], "{text}");
    }
}

#[test]
fn t10_the_parts_have_the_hints_of_the_table() {
    let mut scene = scene_of("f231-t10-hints", melody(), shifted(-300.0));
    assert_eq!(scene.key_parts(), confident("\u{2212}3"), "前提");
    let hint = |text: &str| (true, vec![text.to_string()]);
    assert_eq!(scene.guide_shown(Role::Label, LABEL), hint(LABEL_HINT));
    assert_eq!(
        scene.guide_shown(Role::Label, "\u{2212}3"),
        hint(LABEL_HINT)
    );
    assert_eq!(scene.guide_shown(Role::Button, DOWN), hint(DOWN));
    assert_eq!(scene.guide_shown(Role::Button, UP), hint(UP));

    scene.set_manual(-24);
    let blocked = |name: &str, reason: &str| (false, vec![name.to_string(), reason.to_string()]);
    assert_eq!(scene.guide_shown(Role::Button, DOWN), blocked(DOWN, AT_MIN));
    assert_eq!(scene.guide_shown(Role::Button, UP), hint(UP));

    scene.set_manual(24);
    assert_eq!(scene.guide_shown(Role::Button, UP), blocked(UP, AT_MAX));
    assert_eq!(scene.guide_shown(Role::Button, DOWN), hint(DOWN));

    scene.set_analysis("cover", Some(too_few_notes()));
    scene.click_guide(RESET);
    assert_eq!(scene.guide_shown(Role::Label, LABEL), hint(LABEL_HINT));
    assert_eq!(scene.guide_shown(Role::Label, DASH), hint(UNKNOWN_HINT));
}

#[test]
fn t10_the_buttons_are_disabled_while_closing() {
    // (手の値, `−` の吹き出し, `＋` の吹き出し)。 範囲の端の理由だけは、閉じる処理の最中も出す
    for (value, down_lines, up_lines) in [
        (-4, vec![DOWN], vec![UP]),
        (-24, vec![DOWN, AT_MIN], vec![UP]),
        (24, vec![DOWN], vec![UP, AT_MAX]),
    ] {
        let fs = ScriptAutosaveFs::new();
        let setup = Setup::new()
            .manual_only()
            .autosave(Arc::clone(&fs) as Arc<dyn AutosaveFs>);
        let mut scene = loaded(setup, "f231-t10-closing");
        scene.set_analysis("prepared", Some(melody()));
        scene.set_analysis("cover", Some(shifted(-300.0)));
        scene.set_manual(value);
        let stop = scene.stop_the_shutdown(&fs);

        let buttons: Vec<Part> = scene
            .key_parts()
            .into_iter()
            .filter(|(role, _, _)| *role == Role::Button)
            .collect();
        assert_eq!(
            buttons,
            [
                down(true),
                up(true),
                (Role::Button, RESET.to_string(), true)
            ],
            "{value}"
        );
        let lines = |expected: Vec<&str>| {
            (
                false,
                expected.into_iter().map(String::from).collect::<Vec<_>>(),
            )
        };
        assert_eq!(scene.guide_shown(Role::Button, DOWN), lines(down_lines));
        assert_eq!(scene.guide_shown(Role::Button, UP), lines(up_lines));
        assert_eq!(scene.guide_shown(Role::Button, RESET), lines(vec![]));

        let history = scene.history_len();
        for name in [DOWN, UP, RESET] {
            scene.click_guide(name);
        }
        scene
            .harness
            .state_mut()
            .press_key_difference(KeyDifferencePress::Reset);
        assert_eq!(scene.history_len(), history, "{value}");
        assert_eq!(scene.transpose(), Some((true, value)));
        stop.release();
    }
}

// ---- T6: 「元に戻す」 ----

#[test]
fn t6_each_press_is_one_undo_step() {
    let mut scene = scene_of("f231-t6-steps", melody(), shifted(-300.0));
    let history = scene.history_len();

    scene.click_guide(DOWN);
    scene.click_guide(DOWN);
    assert_eq!(scene.history_len(), history + 2);
    assert_eq!(scene.transpose(), Some((true, -5)));

    scene.undo();
    assert_eq!(scene.key_parts(), manual("\u{2212}4"));

    scene.click_guide(RESET);
    assert_eq!(scene.history_len(), history + 2);
    scene.undo();
    assert_eq!(scene.key_parts(), manual("\u{2212}4"));
    assert_eq!(scene.history_len(), history + 1);
}

/// 「テンポと拍子」の欄に打っている途中の値がある場面。 BPM は 120 で、欄は `100`。
fn typing_tempo(label: &str) -> Scene {
    let mut scene = scene_of(label, melody(), shifted(-300.0));
    scene.set_bpm(0.0, 120.0);
    scene.harness.run_steps(3);
    scene.open_tempo_window("120 BPM");
    scene.type_tempo("100");
    assert_eq!(scene.bpms(), [120.0], "確定前");
    scene
}

#[track_caller]
fn assert_committed_before_the_key(scene: &mut Scene, history: usize) {
    assert_eq!(scene.bpms(), [100.0], "欄の値が反映される");
    assert_eq!(scene.transpose(), Some((true, -4)));
    assert_eq!(scene.history_len(), history + 2);

    scene.harness.state_mut().session_mut().undo();
    assert_eq!(scene.transpose(), Some((false, -3)), "1 回目はキーの差");
    assert_eq!(scene.bpms(), [100.0]);
    scene.harness.state_mut().session_mut().undo();
    assert_eq!(scene.bpms(), [120.0], "2 回目は欄の値");
}

#[test]
fn t6_the_typed_value_is_a_step_of_its_own() {
    let mut scene = typing_tempo("f231-t6-typing");
    let history = scene.history_len();
    scene.click_guide(DOWN);
    assert_committed_before_the_key(&mut scene, history);
}

/// 欄の値の確定とボタンが同じ描画の中で起きても (欄のフォーカスが外れる前に届いても)、欄の値が先に確定する。
#[test]
fn t6_the_typed_value_is_committed_before_the_press() {
    let mut scene = typing_tempo("f231-t6-typing-direct");
    let history = scene.history_len();
    scene
        .harness
        .state_mut()
        .press_key_difference(KeyDifferencePress::Down);
    scene.harness.run_steps(3);
    assert_committed_before_the_key(&mut scene, history);
}

#[test]
fn t10_a_press_during_a_drag_does_nothing() {
    let mut scene = scene_of("f231-t10-drag", melody(), shifted(-300.0));
    let history = scene.history_len();
    assert!(
        scene.session_mut().begin_transaction(),
        "前提: ドラッグの途中"
    );

    scene
        .harness
        .state_mut()
        .press_key_difference(KeyDifferencePress::Down);
    scene.session_mut().commit_transaction();

    assert_eq!(scene.transpose(), Some((false, -3)));
    assert_eq!(scene.history_len(), history);
}

// ---- T10: 配置 ----

/// キーの差の行の部品が、幅 `width` で何行に並ぶか。 `one_line` と `two_lines` は、その並びになる幅の下限。
fn expected_lines(
    width: f32,
    one_line: f32,
    two_lines: f32,
    number: &str,
    right: Option<&str>,
) -> Vec<Vec<String>> {
    let controls: Vec<String> = [DOWN, number, UP].map(String::from).to_vec();
    let right: Vec<String> = right.into_iter().map(String::from).collect();
    let label = vec![LABEL.to_string()];
    if width >= one_line {
        vec![[label, controls, right].concat()]
    } else if width >= two_lines {
        vec![label, [controls, right].concat()]
    } else if right.is_empty() {
        vec![label, controls]
    } else {
        vec![label, controls, right]
    }
}

#[test]
fn t10_the_buttons_do_not_move_and_nothing_overflows() {
    let mut scene = scene_of("f231-t10-layout", melody(), shifted(-300.0));
    scene.set_manual(0);

    // 幅の切り替わりは、広い右ペインで描いた部品の幅から求める (書体の幅に依らない)
    scene.drag_side_pane_to(480.0);
    assert_eq!(scene.key_parts(), manual("0"), "前提");
    let line = scene.key_lines().remove(0);
    let name = line[0].1;
    let reset_width = line[4].1.width();
    // 右ペインの幅のうち、行の外の幅 (番号の丸の左右と、右の余白 8 px など)
    let outside = 480.0 - (scene.guide_area().right() - 8.0 - name.left());
    // −、数字の欄、＋、`自動に戻す` と、その間の 6 px
    let controls = 32.0 + 6.0 + 40.0 + 6.0 + 32.0 + 6.0 + reset_width;
    let one_line = name.width() + 6.0 + controls + outside;
    let two_lines = controls + outside;
    assert!(
        200.0 < two_lines - 1.0 && one_line + 1.0 < 480.0,
        "切り替わりが幅の範囲の中にある: {two_lines} {one_line}"
    );

    for width in [
        480.0,
        one_line + 1.0,
        one_line - 1.0,
        280.0,
        two_lines + 1.0,
        two_lines - 1.0,
        200.0,
    ] {
        scene.drag_side_pane_to(width);
        let right_edge = scene.guide_area().right() - 8.0;
        let mut buttons = None;
        // (手の値か、歌ってみたボーカルの解析結果, 数字, 右の部品)
        for (manual_value, own, number, right) in [
            (Some(-24), shifted(-300.0), "\u{2212}24", Some(RESET)),
            (Some(0), shifted(-300.0), "0", Some(RESET)),
            (Some(24), shifted(-300.0), "\u{FF0B}24", Some(RESET)),
            (None, shifted(-300.0), "\u{2212}3", Some(ESTIMATED)),
            (None, shifted(245.0), "\u{FF0B}2", Some(ESTIMATED)),
            (None, too_few_notes(), DASH, None),
        ] {
            scene.set_analysis("cover", Some(own));
            match manual_value {
                Some(value) => scene.set_manual(value),
                None => {
                    if matches!(scene.transpose(), Some((true, _))) {
                        assert!(scene.session_mut().apply(Command::ResetTransposeSemitones));
                        scene.harness.run_steps(3);
                    }
                }
            }
            let what = format!("幅 {width}、{number}");
            let mut texts = scene.key_texts();
            if texts
                .last()
                .is_some_and(|line| line[0] == LOW_CONFIDENCE_245)
            {
                texts.pop();
            }
            assert_eq!(
                texts,
                expected_lines(width, one_line, two_lines, number, right),
                "{what}"
            );
            let lines = scene.key_lines();
            for ((_, text, _), rect) in lines.iter().flatten() {
                assert!(
                    rect.right() <= right_edge + PIXEL_ROUNDING,
                    "{what}: 「{text}」{rect:?} は右端 {right_edge} の内側"
                );
            }
            let rect_of = |name: &str| {
                lines
                    .iter()
                    .flatten()
                    .find(|((_, text, _), _)| text == name)
                    .map(|(_, rect)| *rect)
            };
            let found = (rect_of(DOWN), rect_of(UP));
            for rect in [found.0, found.1] {
                assert_eq!(
                    rect.map(|rect| rect.size()),
                    Some(vec2(32.0, 32.0)),
                    "{what}"
                );
            }
            assert_eq!(
                *buttons.get_or_insert(found),
                found,
                "{what}: 位置が動かない"
            );
        }
    }
}
