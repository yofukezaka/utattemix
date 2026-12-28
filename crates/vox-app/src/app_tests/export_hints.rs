//! 書き出しの画面のホバーのテスト (feature doc `docs/superpowers/specs/2026-12-28-f203-reduce-explanations.md` の
//! 検証項目 J18〜J20)。 期待値は feature doc の `### 書き出しの画面` の表の literal。

use egui::accesskit::Role;
use egui::pos2;
use egui_kittest::Harness;

use super::autosave::stopped_write_scene;
use super::export::{Alone, alone};
use super::project::CONFIRM;
use super::*;
use crate::test_shapes::small_texts;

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
    /// 書き出しの画面の説明と理由だけを残す。 上に重なる画面の部品の説明は除く。
    fn only_of_the_export_window(mut self) -> Hovers {
        let own = [RATE_HINT, DEPTH_HINT, MONO_HINT, DITHER_HINT, FLOAT_REASON];
        let parts = [
            &mut self.rate,
            &mut self.depth,
            &mut self.channels,
            &mut self.dither,
        ];
        for lines in parts.into_iter().flatten() {
            lines.retain(|line| own.contains(&line.as_str()));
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
            fixture.export_hovers().only_of_the_export_window(),
            no_hovers(),
            "{depth}"
        );
    }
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
