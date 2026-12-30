//! 書き出しの画面のホバーのテスト (feature doc `docs/superpowers/specs/2026-12-28-f203-reduce-explanations.md` の
//! 検証項目 J18〜J20)。 期待値は feature doc の `### 書き出しの画面` の表の literal。
//!
//! 行の全体 (間の空きを含む) で説明を出すことは、feature doc
//! `docs/superpowers/specs/2026-12-29-f218-export-hint-gap.md` の検証項目 H1〜H5 と、実装計画の Review Focus。
//! 外側の出方、一覧を開いている間の出方、空きを押したときと Tab と読み上げの期待値は、変える前のコードで出た値の literal。
//!
//! feature doc `docs/superpowers/specs/2026-12-29-f220-correction-test-gaps.md` の検証項目 T4 (除くのは確認の画面の
//! ボタンの説明だけ) も確かめる。

use egui::accesskit::Role;
use egui::{Rect, pos2};
use egui_kittest::Harness;
use vox_core::FakeOutput;

use super::audio::speakers;
use super::autosave::stopped_write_scene;
use super::export::{Alone, alone};
use super::project::CONFIRM;
use super::*;
use crate::export_window::{ExportView, ExportWindow};
use crate::test_shapes::small_texts;
use crate::theme;

const RATE: &str = "サンプルレート";
const DEPTH: &str = "ビット深度";
const CHANNELS: &str = "チャンネル";
const DITHER: &str = "小さな音のざらつきを抑える（ディザ）";
const STEREO: &str = "ステレオ";
const MONO: &str = "モノラル";

const RATE_HINT: &str =
    "1 秒間の音を、どれだけ細かく記録するかです。 投稿先に指定がなければ、そのままで大丈夫です";
const DEPTH_HINT: &str = "音の大きさを、どれだけ細かく記録するかです。 迷ったら 24 bit のままにしてください。 16 bit は投稿先に指定されたとき、32 bit float はほかの音楽ソフトで続きを作るときに選びます";
const MONO_HINT: &str = "左右を混ぜて 1 つにします";
const DITHER_HINT: &str = "とても小さな雑音を混ぜて、小さな音が荒く聞こえるのを防ぎます。 必要のない所には混ぜません。 迷ったらそのままで大丈夫です";
const FLOAT_REASON: &str = "32 bit float では必要ありません";
/// `閉じる` の確認の画面の `保存しない` の説明。
const DISCARD_HINT: &str = "保存していない変更は消えて、元に戻せません";

/// 書き出しの画面の 4 つの部品の、ホバーの行。 それぞれ 2 か所 (名前と欄、ディザは箱と文字) に重ねる。
#[derive(Debug, PartialEq)]
struct Hovers {
    rate: [Vec<String>; 2],
    depth: [Vec<String>; 2],
    channels: [Vec<String>; 2],
    dither: [Vec<String>; 2],
}

/// 2 か所とも、`text` の 1 行だけ (`text` が空なら何も出ない)。
fn both(text: &str) -> [Vec<String>; 2] {
    let lines: Vec<String> = std::iter::once(text)
        .filter(|text| !text.is_empty())
        .map(String::from)
        .collect();
    [lines.clone(), lines]
}

fn hovers(rate: &str, depth: &str, channels: &str, dither: &str) -> Hovers {
    Hovers {
        rate: both(rate),
        depth: both(depth),
        channels: both(channels),
        dither: both(dither),
    }
}

fn no_hovers() -> Hovers {
    hovers("", "", "", "")
}

impl Hovers {
    /// `閉じる` の確認の画面のボタン (`保存しない`) の説明だけを除く。 その画面は、書き出しの画面の上に重なる。
    fn without_confirm_button_hints(mut self) -> Hovers {
        let parts = [
            &mut self.rate,
            &mut self.depth,
            &mut self.channels,
            &mut self.dither,
        ];
        for lines in parts.into_iter().flatten() {
            lines.retain(|line| line != DISCARD_HINT);
        }
        self
    }
}

impl Fixture {
    /// 選択の部品 `name` の、名前の中心と欄の中心。
    #[track_caller]
    fn name_and_box(&self, name: &str) -> [Pos2; 2] {
        let label = self.export_node(Role::Label, name).map(|node| node.rect());
        let combo = self.combo_node(name).map(|node| node.rect());
        [must(label, name).center(), must(combo, name).center()]
    }

    /// ディザの、箱の上と文字の上。
    #[track_caller]
    fn dither_box_and_text(&self) -> [Pos2; 2] {
        let check = self
            .export_node(Role::CheckBox, DITHER)
            .map(|node| node.rect());
        let check = must(check, DITHER);
        let y = check.center().y;
        [pos2(check.left() + 8.0, y), pos2(check.right() - 8.0, y)]
    }

    fn export_hovers(&mut self) -> Hovers {
        let rate = self.name_and_box(RATE);
        let depth = self.name_and_box(DEPTH);
        let channels = self.name_and_box(CHANNELS);
        let dither = self.dither_box_and_text();
        let mut lines = |positions: [Pos2; 2]| positions.map(|pos| self.tooltip_lines(pos));
        Hovers {
            rate: lines(rate),
            depth: lines(depth),
            channels: lines(channels),
            dither: lines(dither),
        }
    }

    /// `チャンネル` の一覧を開き、(`ステレオ` の項目の中心, `モノラル` の項目の中心) を返す。
    #[track_caller]
    fn open_channel_list(&mut self) -> (Pos2, Pos2) {
        self.combo_choices(CHANNELS);
        (self.choice_center(STEREO), self.choice_center(MONO))
    }
}

/// 歌ってみたボーカルを読み込んで、書き出しの画面を開いた場面。
fn export_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    let path = fixture
        .tmp
        .write("v.wav", &wav_pcm16(1, 8000, &[1000; 100]));
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    fixture.open_export();
    fixture
}

// ---- J18: 説明のホバー ----

#[test]
fn j18_each_setting_explains_itself_only_under_the_pointer() {
    let mut fixture = export_scene("eh-j18");
    fixture.harness.run_steps(30);
    let painted = fixture.painted_texts();
    for text in [RATE_HINT, DEPTH_HINT, MONO_HINT, DITHER_HINT, FLOAT_REASON] {
        assert!(
            !painted.iter().any(|shown| shown.contains(text)),
            "重ねる前: {text}"
        );
    }

    assert_eq!(
        fixture.export_hovers(),
        hovers(RATE_HINT, DEPTH_HINT, "", DITHER_HINT),
        "24 bit"
    );
    fixture.choose_export(DEPTH, "16 bit");
    assert_eq!(
        fixture.export_hovers(),
        hovers(RATE_HINT, DEPTH_HINT, "", DITHER_HINT),
        "16 bit"
    );
}

// ---- J19: モノラル ----

#[test]
fn j19_the_mono_hint_follows_the_mono_item_and_the_mono_choice() {
    let mut fixture = export_scene("eh-j19");
    for (chosen, expected) in [(STEREO, ""), (MONO, MONO_HINT), (STEREO, "")] {
        fixture.choose_export(CHANNELS, chosen);
        assert_eq!(fixture.combo_text(CHANNELS).as_deref(), Some(chosen));
        let positions = fixture.name_and_box(CHANNELS);
        assert_eq!(
            positions.map(|pos| fixture.tooltip_lines(pos)),
            both(expected),
            "{chosen}: 名前と欄"
        );

        let (stereo, mono) = fixture.open_channel_list();
        assert_eq!(
            fixture.tooltip_lines(mono),
            [MONO_HINT],
            "{chosen}: モノラルの項目"
        );
        assert_eq!(
            fixture.tooltip_lines(stereo),
            Vec::<String>::new(),
            "{chosen}: ステレオの項目"
        );
        fixture.harness.key_press(egui::Key::Escape);
        fixture.harness.run_steps(3);
    }
}

// ---- J20: 32 bit float と、画面の全体が押せないとき ----

#[test]
fn j20_the_float_dither_shows_the_reason_instead_of_the_description() {
    let mut fixture = export_scene("eh-j20-float");
    for (depth, expected) in [
        ("24 bit", DITHER_HINT),
        ("32 bit float", FLOAT_REASON),
        ("24 bit", DITHER_HINT),
    ] {
        fixture.choose_export(DEPTH, depth);
        let positions = fixture.dither_box_and_text();
        assert_eq!(
            positions.map(|pos| fixture.tooltip_lines(pos)),
            both(expected),
            "{depth}"
        );
    }
}

#[test]
fn j20_the_confirm_dialog_leaves_no_hover() {
    for depth in ["24 bit", "32 bit float"] {
        let mut fixture = export_scene("eh-j20-modal");
        fixture.choose_export(CHANNELS, MONO);
        fixture.choose_export(DEPTH, depth);
        // 一覧を開いたまま、クリックせずに確認の画面を出す
        let (_, mono) = fixture.open_channel_list();
        assert_eq!(
            fixture.tooltip_lines(mono),
            [MONO_HINT],
            "{depth}: 確認の前"
        );
        fixture.push_close();
        fixture.harness.run_steps(3);
        assert!(fixture.has_label(CONFIRM), "{depth}: 確認の画面がある");

        assert_eq!(
            fixture.tooltip_lines(mono),
            Vec::<String>::new(),
            "{depth}: 一覧の項目があった所"
        );
        // 確認の画面のボタンが重なる所では、そのボタンの説明が出る
        assert_eq!(
            fixture.export_hovers().without_confirm_button_hints(),
            no_hovers(),
            "{depth}"
        );
    }
}

/// f220 の T4 と実装計画の Review Focus 3: 除くのは確認の画面のボタンの説明だけで、同じ位置に一緒に出た書き出しの
/// 画面の説明と、知らない文は残る。
#[test]
fn t4_only_the_hints_of_the_confirm_buttons_are_left_out() {
    let lines = |texts: &[&str]| -> Vec<String> { texts.iter().map(|t| t.to_string()).collect() };
    let shown = Hovers {
        rate: [lines(&[DISCARD_HINT]), lines(&[DISCARD_HINT, RATE_HINT])],
        depth: [lines(&[DEPTH_HINT]), lines(&[FLOAT_REASON, DISCARD_HINT])],
        channels: [lines(&["知らない文"]), lines(&[])],
        dither: [lines(&[DITHER_HINT]), lines(&[MONO_HINT])],
    };
    let expected = Hovers {
        rate: [lines(&[]), lines(&[RATE_HINT])],
        depth: [lines(&[DEPTH_HINT]), lines(&[FLOAT_REASON])],
        channels: [lines(&["知らない文"]), lines(&[])],
        dither: [lines(&[DITHER_HINT]), lines(&[MONO_HINT])],
    };
    assert_eq!(shown.without_confirm_button_hints(), expected);
}

#[test]
fn j20_the_waiting_shutdown_leaves_no_hover() {
    for (depth, dither) in [("24 bit", DITHER_HINT), ("32 bit float", FLOAT_REASON)] {
        let (mut fixture, stop) = stopped_write_scene("eh-j20-closing");
        fixture.open_export();
        fixture.choose_export(CHANNELS, MONO);
        fixture.choose_export(DEPTH, depth);
        assert_eq!(
            fixture.export_hovers(),
            hovers(RATE_HINT, DEPTH_HINT, MONO_HINT, dither),
            "{depth}: 閉じる要求の前"
        );

        fixture.push_close();
        fixture.harness.step();
        fixture.harness.run_steps(2);
        assert!(
            fixture.export_button_disabled("閉じる"),
            "{depth}: 終了の待ち"
        );
        assert_eq!(fixture.export_hovers(), no_hovers(), "{depth}");
        stop.release();
    }
}

/// 画面が押せなくなる前から開いていた一覧は、別の層なので重ねられる。 そこにも説明を出さない。
#[test]
fn j20_a_list_opened_before_the_window_is_disabled_shows_no_hint() {
    for (enabled, expected) in [(true, vec![MONO_HINT.to_string()]), (false, Vec::new())] {
        let mut harness = alone(&[], true);
        let combo = harness.root().children_recursive().find(|node| {
            node.accesskit_node().role() == Role::ComboBox
                && node.accesskit_node().label().as_deref() == Some(CHANNELS)
        });
        assert!(combo.is_some(), "「{CHANNELS}」がある");
        if let Some(combo) = combo {
            combo.click();
        }
        harness.run();

        harness.state_mut().view.enabled = enabled;
        harness.run();
        assert_eq!(hover_item(&mut harness, MONO), expected, "{enabled}");
    }
}

/// 名前が `label` の項目にポインターを置いて待ち、出た 12 px の文を返す。
#[track_caller]
fn hover_item(harness: &mut Harness<'_, Alone>, label: &str) -> Vec<String> {
    harness.run_steps(30);
    assert_eq!(small_texts(harness), Vec::<String>::new(), "重ねる前");
    let pos = harness
        .get_by_role_and_label(Role::Button, label)
        .rect()
        .center();
    harness.hover_at(pos);
    for _ in 0..30 {
        harness.step();
    }
    small_texts(harness)
}

// ---- f218: 行の全体で同じ説明を出す ----

/// 画面に出た名前と選ぶ欄の 1 行。 名前の列の右端は、いちばん長い名前の右端。 行の上端と下端は、高い方である選ぶ欄の
/// 上端と下端。
#[derive(Clone, Copy)]
struct RowRects {
    label: Rect,
    combo: Rect,
    column_right: f32,
}

impl RowRects {
    fn at(&self, x: f32) -> Pos2 {
        pos2(x, self.combo.center().y)
    }

    /// 名前の列と選ぶ欄の間の中央。
    fn between(&self) -> Pos2 {
        self.at((self.column_right + self.combo.left()) / 2.0)
    }

    /// 名前の列の右端の 1 px 外。 選ぶ欄の縁から 5 px より遠いので、欄の近さでは説明が出ない。
    fn past_column(&self) -> Pos2 {
        self.at(self.column_right + 1.0)
    }

    /// 行の中の空きの点。 名前の列に、文字の右の空きがあれば、その中央を含める。
    fn gaps(&self) -> Vec<(&'static str, Pos2)> {
        let mut gaps = vec![
            ("列と欄の間", self.between()),
            ("列の外", self.past_column()),
        ];
        if self.label.right() < self.column_right - 1.0 {
            let x = (self.label.right() + self.column_right) / 2.0;
            gaps.push(("名前の列の空き", self.at(x)));
        }
        gaps
    }
}

impl Fixture {
    /// 書き出しの画面の、名前が `name` の行。
    #[track_caller]
    fn export_row(&self, name: &str) -> RowRects {
        let label = |name| self.export_node(Role::Label, name).map(|node| node.rect());
        let combo = self.combo_node(name).map(|node| node.rect());
        RowRects {
            label: must(label(name), name),
            combo: must(combo, name),
            column_right: must(label(RATE), RATE).right(),
        }
    }

    /// ポインターを外して、前の吹き出しが消えた時点の 12 px の文。
    fn small_texts_without_pointer(&mut self) -> Vec<String> {
        self.harness.remove_cursor();
        self.harness.run_steps(30);
        small_texts(&self.harness)
    }

    /// ポインターを外さずに `pos` へ動かして待ち、`before` より増えた 12 px の文を行に分けて返す。
    fn moved_lines(&mut self, before: &[String], pos: Pos2) -> Vec<String> {
        self.hover_and_wait(pos);
        self.added_lines(before)
    }

    /// いま描いている 12 px の文のうち、`before` より増えた文を行に分けて返す。
    fn added_lines(&self, before: &[String]) -> Vec<String> {
        let mut before = before.to_vec();
        let mut added = Vec::new();
        for text in small_texts(&self.harness) {
            match before.iter().position(|old| *old == text) {
                Some(index) => {
                    before.remove(index);
                }
                None => added.extend(text.split('\n').map(String::from)),
            }
        }
        added
    }
}

/// 3 行とも説明がある場面 (`チャンネル` は `モノラル`)。
fn mono_scene(label: &str) -> Fixture {
    let mut fixture = export_scene(label);
    fixture.choose_export(CHANNELS, MONO);
    fixture
}

const HINTED_ROWS: [(&str, &str); 3] = [
    (RATE, RATE_HINT),
    (DEPTH, DEPTH_HINT),
    (CHANNELS, MONO_HINT),
];

#[test]
fn h1_the_whole_row_shows_the_same_hint() {
    let mut fixture = mono_scene("eh-h1");
    for (name, hint) in HINTED_ROWS {
        let row = fixture.export_row(name);
        let RowRects { label, combo, .. } = row;
        let mut positions = vec![
            ("名前の中央", label.center()),
            ("名前の左端の内側", row.at(label.left() + 1.0)),
            ("名前の上", pos2(label.center().x, combo.top() + 1.0)),
            ("名前の下", pos2(label.center().x, combo.bottom() - 1.0)),
            ("名前の下の端", pos2(label.center().x, combo.bottom() - 0.5)),
            ("欄の中央", combo.center()),
            ("欄の右端の内側", row.at(combo.right() - 1.0)),
        ];
        positions.extend(row.gaps());
        for (what, pos) in positions {
            assert_eq!(fixture.tooltip_lines(pos), [hint], "{name} の{what}");
        }
    }
}

#[test]
fn h1_the_hint_stays_as_before_outside_the_row() {
    let mut fixture = mono_scene("eh-h1-outside");
    // (名前, 左端の 1 px 外, 上端の 1 px 外, 下端の 1 px 外, 右端の 1 px 外, 右端の 6 px 外)。 変える前のコードで出た値。
    // チャンネルの下は、すぐ下のディザの説明が出る
    let cases: [(&str, [&str; 5]); 3] = [
        (RATE, ["", "", "", RATE_HINT, ""]),
        (DEPTH, ["", "", "", DEPTH_HINT, ""]),
        (CHANNELS, ["", "", DITHER_HINT, MONO_HINT, ""]),
    ];
    for (name, expected) in cases {
        let row = fixture.export_row(name);
        let RowRects { label, combo, .. } = row;
        let positions = [
            row.at(label.left() - 1.0),
            pos2(label.center().x, combo.top() - 1.0),
            pos2(label.center().x, combo.bottom() + 1.0),
            row.at(combo.right() + 1.0),
            row.at(combo.right() + 6.0),
        ];
        let shown = positions.map(|pos| fixture.tooltip_lines(pos).join(""));
        assert_eq!(shown, expected, "{name}");
    }
}

/// 名前の左端から選ぶ欄の右端まで、4 px おきの位置で出る。 各位置で吹き出しを出し直す確認と、外さずに続けて動かす
/// 確認の両方をする (開いた吹き出しは egui が名前と欄を囲む範囲の中で残すので、続けて動かすだけでは空きを確かめられない)。
#[test]
fn h2_moving_along_the_row_never_loses_the_hint() {
    let mut fixture = mono_scene("eh-h2");
    for (name, hint) in HINTED_ROWS {
        let row = fixture.export_row(name);
        let end = row.combo.right() - 1.0;
        let mut positions = Vec::new();
        let mut x = row.label.left() + 1.0;
        while x < end {
            positions.push(row.at(x));
            x += 4.0;
        }
        positions.push(row.at(end));

        for pos in &positions {
            assert_eq!(fixture.tooltip_lines(*pos), [hint], "{name} の {pos:?}");
        }
        let before = fixture.small_texts_without_pointer();
        for pos in &positions {
            assert_eq!(
                fixture.moved_lines(&before, *pos),
                [hint],
                "{name} の {pos:?} (続けて動かす)"
            );
        }
    }
}

#[test]
fn h3_rows_without_a_hint_stay_silent_in_the_gap() {
    let mut fixture = export_scene("eh-h3");
    let silent = |fixture: &mut Fixture, name: &str, what: &str| {
        for (place, pos) in fixture.export_row(name).gaps() {
            assert_eq!(
                fixture.tooltip_lines(pos),
                Vec::<String>::new(),
                "{what}: {name} の{place}"
            );
        }
    };
    silent(&mut fixture, "範囲", "はじめ");
    for (chosen, hint) in [(STEREO, ""), (MONO, MONO_HINT), (STEREO, "")] {
        fixture.choose_export(CHANNELS, chosen);
        if hint.is_empty() {
            silent(&mut fixture, CHANNELS, chosen);
            continue;
        }
        for (place, pos) in fixture.export_row(CHANNELS).gaps() {
            assert_eq!(fixture.tooltip_lines(pos), [hint], "{chosen}: {place}");
        }
    }
}

#[test]
fn h3_the_audio_settings_rows_stay_silent_in_the_gap() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("eh-h3-audio", &fake, None);
    fixture.click_label("設定");
    fixture.press("オーディオ設定…");
    fixture.settle();

    let names = ["出力デバイス", "サンプルレート", "バッファサイズ"];
    let window = fixture
        .harness
        .get_by_role_and_label(Role::Window, "オーディオ設定");
    let rects: Vec<(Rect, Rect)> = names
        .iter()
        .map(|name| {
            let label = window
                .children_recursive()
                .find(|node| {
                    node.accesskit_node().role() == Role::Label
                        && node_text(node).as_deref() == Some(name)
                })
                .map(|node| node.rect());
            let combo = fixture.combo_node(name).map(|node| node.rect());
            (must(label, name), must(combo, name))
        })
        .collect();
    let column_right = rects
        .iter()
        .map(|(label, _)| label.right())
        .fold(f32::NEG_INFINITY, f32::max);

    for (name, (label, combo)) in names.iter().zip(rects) {
        let row = RowRects {
            label,
            combo,
            column_right,
        };
        for (place, pos) in row.gaps() {
            assert_eq!(
                fixture.tooltip_lines(pos),
                Vec::<String>::new(),
                "{name} の{place}"
            );
        }
    }
}

/// 説明のある 3 行の空きに重ねたとき、書き出しの画面の説明がどれも出ないこと。 上に重なる画面の部品の説明は除く。
#[track_caller]
fn assert_the_gaps_are_silent(fixture: &mut Fixture, rows: &[RowRects; 3], what: &str) {
    for (row, (name, _)) in rows.iter().zip(HINTED_ROWS) {
        for (place, pos) in row.gaps() {
            let mut lines = fixture.tooltip_lines(pos);
            lines.retain(|line| [RATE_HINT, DEPTH_HINT, MONO_HINT].contains(&line.as_str()));
            assert_eq!(lines, Vec::<String>::new(), "{what}: {name} の{place}");
        }
    }
}

#[test]
fn h4_the_confirm_dialog_leaves_no_hint_in_the_gap() {
    for depth in ["24 bit", "32 bit float"] {
        let mut fixture = mono_scene("eh-h4-modal");
        fixture.choose_export(DEPTH, depth);
        let rows = HINTED_ROWS.map(|(name, _)| fixture.export_row(name));
        for (row, (name, hint)) in rows.iter().zip(HINTED_ROWS) {
            assert_eq!(
                fixture.tooltip_lines(row.past_column()),
                [hint],
                "{depth}: {name} の確認の前"
            );
        }

        fixture.push_close();
        fixture.harness.run_steps(3);
        assert!(fixture.has_label(CONFIRM), "{depth}: 確認の画面がある");
        assert_the_gaps_are_silent(&mut fixture, &rows, depth);
    }
}

#[test]
fn h4_the_waiting_shutdown_leaves_no_hint_in_the_gap() {
    let (mut fixture, stop) = stopped_write_scene("eh-h4-closing");
    fixture.open_export();
    fixture.choose_export(CHANNELS, MONO);
    let rows = HINTED_ROWS.map(|(name, _)| fixture.export_row(name));
    for (row, (name, hint)) in rows.iter().zip(HINTED_ROWS) {
        assert_eq!(
            fixture.tooltip_lines(row.past_column()),
            [hint],
            "{name} の閉じる要求の前"
        );
    }

    fixture.push_close();
    fixture.harness.step();
    fixture.harness.run_steps(2);
    assert!(fixture.export_button_disabled("閉じる"), "終了の待ち");
    assert_the_gaps_are_silent(&mut fixture, &rows, "終了の待ち");
    stop.release();
}

/// 一覧を開いている間は、名前も空きも何も出さず、`モノラル` の項目だけが説明を出す (変える前と同じ)。 一覧の項目から
/// 空きへ動かしても、項目の説明は残らない。
#[test]
fn h4_an_open_list_keeps_the_names_and_the_gaps_silent() {
    let mut fixture = mono_scene("eh-h4-list");
    for open in [RATE, DEPTH, CHANNELS] {
        fixture.combo_choices(open);
        let items: Vec<(String, Pos2)> = fixture
            .popup_choices()
            .into_iter()
            .map(|node| {
                let label = node.accesskit_node().label().unwrap_or_default();
                (label, node.rect().center())
            })
            .collect();
        assert!(!items.is_empty(), "{open}: 一覧が開いている");

        for (name, _) in HINTED_ROWS {
            let row = fixture.export_row(name);
            let mut positions = vec![("名前", row.label.center())];
            positions.extend(row.gaps());
            for (place, pos) in positions {
                assert_eq!(
                    fixture.tooltip_lines(pos),
                    Vec::<String>::new(),
                    "{open} の一覧: {name} の{place}"
                );
            }
        }
        for (item, pos) in &items {
            let expected: &[&str] = if item == MONO { &[MONO_HINT] } else { &[] };
            assert_eq!(
                fixture.tooltip_lines(*pos),
                expected,
                "{open} の一覧: {item}"
            );
        }
        if let Some((_, mono)) = items.iter().find(|(item, _)| item == MONO) {
            let row = fixture.export_row(CHANNELS);
            let before = fixture.small_texts_without_pointer();
            assert_eq!(fixture.moved_lines(&before, *mono), [MONO_HINT]);
            assert_eq!(
                fixture.moved_lines(&before, row.past_column()),
                Vec::<String>::new(),
                "項目から空きへ"
            );
        }
        fixture.harness.key_press(egui::Key::Escape);
        fixture.harness.run_steps(3);
    }
}

/// Review Focus 3: 空きから行の外へ出て隣の行の空きへ入ると、隣の行の説明だけになる。
#[test]
fn h2_moving_to_another_row_leaves_no_earlier_hint() {
    let mut fixture = mono_scene("eh-h2-rows");
    let [rate, depth, channels] = HINTED_ROWS.map(|(name, _)| fixture.export_row(name));
    let before = fixture.small_texts_without_pointer();
    let outside = rate.at(rate.combo.right() + 6.0);
    for (what, pos, expected) in [
        ("サンプルレートの空き", rate.past_column(), RATE_HINT),
        ("行の外", outside, ""),
        ("ビット深度の空き", depth.past_column(), DEPTH_HINT),
        ("チャンネルの空き", channels.past_column(), MONO_HINT),
        ("サンプルレートの空きへ戻る", rate.past_column(), RATE_HINT),
    ] {
        assert_eq!(
            fixture.moved_lines(&before, pos).join(""),
            expected,
            "{what}"
        );
    }
}

/// Review Focus 2: 下にほかの部品があっても、空きでは手前の書き出しの画面の説明だけが出る。
#[test]
fn h3_the_gap_hides_the_hint_of_a_part_under_the_window() {
    const UNDER: &str = "下の部品の説明";
    let mut harness = with_app_fonts(Harness::builder().with_size(INITIAL_SIZE)).build_ui_state(
        |ui, window: &mut ExportWindow| {
            let size = ui.available_size();
            let under = ui.add_sized(size, egui::Button::new(""));
            theme::hover_text(under, UNDER);
            let view = ExportView {
                selection: None,
                loop_range: None,
                match_rate: None,
                analyzing: Vec::new(),
                original_audible: false,
                refusal: Vec::new(),
                enabled: true,
            };
            window.show(ui.ctx(), &view);
        },
        ExportWindow::default(),
    );
    let ctx = harness.ctx.clone();
    harness.state_mut().open(&ctx);
    harness.run();

    let column_right = harness
        .get_by_role_and_label(Role::Label, RATE)
        .rect()
        .right();
    let lines_at = |harness: &mut Harness<'_, ExportWindow>, pos: Pos2| {
        harness.remove_cursor();
        harness.run_steps(30);
        harness.hover_at(pos);
        for _ in 0..30 {
            harness.step();
        }
        small_texts(harness)
    };

    let window = harness.get_by_role_and_label(Role::Window, "MIX 音源を書き出す");
    let outside = pos2(window.rect().left() - 40.0, window.rect().center().y);
    assert_eq!(lines_at(&mut harness, outside), [UNDER], "画面の外");

    for (name, expected) in [
        ("範囲", ""),
        (RATE, RATE_HINT),
        (DEPTH, DEPTH_HINT),
        (CHANNELS, ""),
    ] {
        let combo = harness.get_by_role_and_label(Role::ComboBox, name).rect();
        let pos = pos2(column_right + 1.0, combo.center().y);
        assert_eq!(lines_at(&mut harness, pos).join(""), expected, "{name}");
    }
}

/// 書き出しの画面だけの場面の、(フォーカスのある部品, 4 つの欄の値, 一覧が開いているか)。
fn alone_state(harness: &Harness<'_, Alone>) -> (Option<(Role, String)>, Vec<String>, bool) {
    let values = ["範囲", RATE, DEPTH, CHANNELS]
        .iter()
        .map(|name| {
            harness
                .get_by_role_and_label(Role::ComboBox, name)
                .accesskit_node()
                .value()
                .unwrap_or_default()
        })
        .collect();
    let list = harness.query_by_role(Role::ListBox).is_some();
    (focused_part(harness), values, list)
}

/// ノードの (役割, 名前か値)。
fn part_of(node: &egui_kittest::Node<'_>) -> (Role, String) {
    let access = node.accesskit_node();
    let name = access
        .label()
        .or_else(|| access.value())
        .unwrap_or_default();
    (access.role(), name)
}

fn focused_part(harness: &Harness<'_, Alone>) -> Option<(Role, String)> {
    harness
        .root()
        .children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .map(|node| part_of(&node))
}

/// 空きを押しても、選んだ値は変わらず、一覧も開かず、どこにもフォーカスが移らない。 前からあるフォーカスと開いている
/// 一覧は、欄の外を押したときの egui の扱いのまま (フォーカスは外れ、一覧は閉じる。 変える前と同じ)。
#[test]
fn h5_the_gap_is_not_a_part() {
    let values = vec![
        "曲全体".to_string(),
        "最初のトラックの音源に合わせる".to_string(),
        "24 bit".to_string(),
        "ステレオ".to_string(),
    ];
    let focused_rate = Some((Role::ComboBox, RATE.to_string()));
    for name in ["範囲", RATE, DEPTH, CHANNELS] {
        // (Tab を押す回数, 一覧を開くか, 押す前の状態)
        for (tabs, open, focus) in [
            (0, false, None),
            (4, false, focused_rate.clone()),
            (0, true, None),
        ] {
            let mut harness = alone(&[], true);
            for _ in 0..tabs {
                harness.key_press(egui::Key::Tab);
                harness.run();
            }
            if open {
                harness
                    .get_by_role_and_label(Role::ComboBox, CHANNELS)
                    .click();
                harness.run();
            }
            let what = format!("{name} {tabs} {open}");
            assert_eq!(
                alone_state(&harness),
                (focus, values.clone(), open),
                "{what}: 押す前"
            );

            let column_right = harness
                .get_by_role_and_label(Role::Label, RATE)
                .rect()
                .right();
            let combo = harness.get_by_role_and_label(Role::ComboBox, name).rect();
            let pos = pos2(column_right + 1.0, combo.center().y);
            harness.hover_at(pos);
            harness.drag_at(pos);
            harness.drop_at(pos);
            harness.run();
            assert_eq!(
                alone_state(&harness),
                (None, values.clone(), false),
                "{what}: 押した後"
            );
        }
    }
}

#[test]
fn h5_the_gap_adds_no_tab_stop_and_no_part() {
    let mut harness = alone(&[], true);
    let parts: Vec<(Role, String)> = harness
        .root()
        .children_recursive()
        .map(|node| part_of(&node))
        .collect();
    let group = (Role::GenericContainer, "");
    let expected = [
        group,
        group,
        group,
        (Role::Window, "MIX 音源を書き出す"),
        group,
        group,
        group,
        group,
        (Role::Button, "Close window"),
        (Role::Unknown, ""),
        group,
        group,
        group,
        group,
        (Role::Label, "範囲"),
        (Role::ComboBox, "範囲"),
        group,
        group,
        (Role::Label, RATE),
        (Role::ComboBox, RATE),
        group,
        group,
        (Role::Label, DEPTH),
        (Role::ComboBox, DEPTH),
        group,
        group,
        (Role::Label, CHANNELS),
        (Role::ComboBox, CHANNELS),
        (Role::CheckBox, DITHER),
        group,
        (Role::Button, "書き出す…"),
        (Role::Button, "閉じる"),
    ]
    .map(|(role, name)| (role, name.to_string()));
    assert_eq!(parts, expected, "読み上げの部品");

    let stops: Vec<Option<(Role, String)>> = (0..12)
        .map(|_| {
            harness.key_press(egui::Key::Tab);
            harness.run();
            focused_part(&harness)
        })
        .collect();
    let expected = [
        (Role::Button, "Close window"),
        (Role::Unknown, ""),
        (Role::ComboBox, "範囲"),
        (Role::ComboBox, RATE),
        (Role::ComboBox, DEPTH),
        (Role::ComboBox, CHANNELS),
        (Role::CheckBox, DITHER),
        (Role::Button, "書き出す…"),
        (Role::Button, "閉じる"),
        (Role::Button, "Close window"),
        (Role::Unknown, ""),
        (Role::ComboBox, "範囲"),
    ]
    .map(|(role, name)| Some((role, name.to_string())));
    assert_eq!(stops, expected, "Tab で止まる部品");
}

/// ボタンを押したまま 60 フレーム待つ。
fn hold(fixture: &mut Fixture, pos: Pos2) {
    fixture.harness.drag_at(pos);
    for _ in 0..60 {
        fixture.harness.step();
    }
}

/// ボタンを離し、欄の上で離して開いた一覧を閉じる。
fn release(fixture: &mut Fixture, pos: Pos2) {
    fixture.harness.drop_at(pos);
    fixture.harness.run_steps(3);
    fixture.harness.key_press(egui::Key::Escape);
    fixture.harness.run_steps(3);
}

/// `モノラル` の行の、名前、空き、欄の点。
fn name_gap_and_combo(fixture: &Fixture) -> [(&'static str, Pos2); 3] {
    let row = fixture.export_row(CHANNELS);
    [
        ("名前", row.label.center()),
        ("空き", row.past_column()),
        ("欄", row.combo.center()),
    ]
}

/// 説明が出る前にボタンを押し、動かさずに待っても、説明は出ない (変える前と同じ)。
#[test]
fn h5_a_press_held_before_the_hint_shows_nothing() {
    let mut fixture = mono_scene("eh-h5-press");
    for (what, pos) in name_gap_and_combo(&fixture) {
        let before = fixture.small_texts_without_pointer();
        fixture.harness.hover_at(pos);
        hold(&mut fixture, pos);
        assert_eq!(fixture.added_lines(&before), Vec::<String>::new(), "{what}");
        release(&mut fixture, pos);
    }
}

/// すでに出ている説明は、ボタンを押しても残る。
#[test]
fn h5_a_shown_hint_stays_while_the_button_is_held() {
    let mut fixture = mono_scene("eh-h5-shown");
    for (what, pos) in name_gap_and_combo(&fixture) {
        let before = fixture.small_texts_without_pointer();
        assert_eq!(
            fixture.moved_lines(&before, pos),
            [MONO_HINT],
            "{what}: 押す前"
        );
        hold(&mut fixture, pos);
        assert_eq!(
            fixture.added_lines(&before),
            [MONO_HINT],
            "{what}: 押している間"
        );
        release(&mut fixture, pos);
    }
}
