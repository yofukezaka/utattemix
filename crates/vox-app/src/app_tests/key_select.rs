//! ツールバーのキーの選択の画面のテスト (feature doc f060 の検証項目 KA5・KA6・KA7 と、実装計画の Review Focus 2・5)。
//!
//! 期待値は feature doc の literal。 キーの名前は `### キーの型` の表の 24 個と「キーなし」。

use eframe::egui::Modifiers;
use vox_core::{Command, KeyMode, MusicalKey, TrackId};

use super::project::LOST_HISTORY;
use super::*;
use crate::toolbar::ToolbarCommand;

/// 一覧の項目 (上から)。 先頭は「キーなし」、続けて長調を主音の番号の順、短調を主音の番号の順。
pub(super) const NAMES: [&str; 25] = [
    "キーなし",
    "C major",
    "Db major",
    "D major",
    "Eb major",
    "E major",
    "F major",
    "F# major",
    "G major",
    "Ab major",
    "A major",
    "Bb major",
    "B major",
    "C minor",
    "C# minor",
    "D minor",
    "Eb minor",
    "E minor",
    "F minor",
    "F# minor",
    "G minor",
    "G# minor",
    "A minor",
    "Bb minor",
    "B minor",
];
/// 読み上げの名前。
const KEY: &str = "キー";
const NO_KEY: &str = "キーなし";

fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
    MusicalKey::new(tonic, mode).expect("主音の番号は 0 以上 11 以下")
}

impl Fixture {
    /// ツールバーのキーの選択のノード (ガイドの ①-3 にも同じ名前の選択がある)。
    pub(super) fn toolbar_key_node(&self) -> Option<egui_kittest::Node<'_>> {
        let toolbar = self.app().layout().toolbar?;
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == egui::accesskit::Role::ComboBox)
            .filter(|node| node.accesskit_node().label().as_deref() == Some(KEY))
            .find(|node| toolbar.contains(node.rect().center()))
    }

    /// キーの選択の、選んでいる文言。
    pub(super) fn key_text(&self) -> Option<String> {
        self.toolbar_key_node()
            .and_then(|node| node.accesskit_node().value())
    }

    /// キーの選択を押して一覧を開き、項目の文言を上から順に返す。
    fn open_key_list(&mut self) -> Vec<String> {
        let node = self.toolbar_key_node();
        assert!(node.is_some(), "「{KEY}」の選択が表示されている");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run_steps(3);
        self.popup_choices()
            .iter()
            .filter_map(|node| node.accesskit_node().label())
            .collect()
    }

    /// 開いている一覧の項目 `name` のノードの領域。 項目がなければ失敗する。 スクロールで隠れていても領域はある。
    fn key_item_rect(&self, name: &str) -> egui::Rect {
        let item = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name));
        assert!(item.is_some(), "一覧に「{name}」がある");
        item.map_or(egui::Rect::NOTHING, |node| node.rect())
    }

    /// ツールバーの選択の、開いている一覧の見える範囲 (`key_list_viewport_below`)。
    fn key_list_viewport(&self) -> egui::Rect {
        let combo = self.toolbar_key_node().map(|node| node.rect());
        assert!(combo.is_some(), "「{KEY}」の選択が表示されている");
        self.key_list_viewport_below(combo.unwrap_or(egui::Rect::NOTHING))
    }

    /// 選択 `combo` から開いている一覧の、見える範囲。 一覧の項目の文字を描くときの切り取りの範囲 (スクロールの領域) で測る。
    /// (一覧のノード (`Role::ListBox`) は領域を持たないため、ノードからは測れない。) 一覧が開いていなければ失敗する。
    fn key_list_viewport_below(&self, combo: egui::Rect) -> egui::Rect {
        let combo_bottom = combo.bottom();
        // ガイドの ①-3 と「詳細」にも同じ名前のキーの選択がある。 選択に描いた文字は、一覧の項目に数えない
        let combos: Vec<egui::Rect> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == egui::accesskit::Role::ComboBox)
            .filter(|node| node.accesskit_node().label().as_deref() == Some(KEY))
            .map(|node| node.rect())
            .collect();
        let mut viewport: Option<egui::Rect> = None;
        let mut pending: Vec<(&egui::Shape, egui::Rect)> = Vec::new();
        for clipped in &self.harness.output().shapes {
            pending.push((&clipped.shape, clipped.clip_rect));
        }
        while let Some((shape, clip)) = pending.pop() {
            match shape {
                egui::Shape::Vec(shapes) => {
                    pending.extend(shapes.iter().map(|inner| (inner, clip)))
                }
                egui::Shape::Text(text)
                    if NAMES.contains(&text.galley.text())
                        && text.visual_bounding_rect().top() > combo_bottom
                        && !combos
                            .iter()
                            .any(|rect| rect.contains_rect(text.visual_bounding_rect())) =>
                {
                    viewport = Some(viewport.map_or(clip, |found| found.union(clip)));
                }
                _ => {}
            }
        }
        assert!(viewport.is_some(), "一覧の項目が描かれている");
        viewport.unwrap_or(egui::Rect::NOTHING)
    }

    /// 一覧を開き、項目 `name` が一覧の見える範囲に入るまでホイールで送り、押して選ぶ。
    pub(super) fn choose_key(&mut self, name: &str) {
        self.open_key_list();
        let combo = self.toolbar_key_node().map(|node| node.rect());
        assert!(combo.is_some(), "「{KEY}」の選択が表示されている");
        self.choose_from_open_key_list(combo.unwrap_or(egui::Rect::NOTHING), name);
    }

    /// 選択 `combo` から開いている一覧で、項目 `name` が見える範囲に入るまでホイールで送り、押して選ぶ。
    pub(super) fn choose_from_open_key_list(&mut self, combo: egui::Rect, name: &str) {
        // 前に開いたときのスクロールが残っていても、先頭までスクロールして始める
        self.harness
            .hover_at(egui::pos2(combo.center().x, combo.bottom() + 30.0));
        self.pixels(-5000.0, Modifiers::NONE);
        let viewport = self.key_list_viewport_below(combo);
        for _ in 0..20 {
            let rect = self.key_item_rect(name);
            if viewport.contains_rect(rect) {
                break;
            }
            self.harness
                .hover_at(egui::pos2(rect.center().x, viewport.top() + 10.0));
            self.lines(3.0, Modifiers::NONE);
        }
        let rect = self.key_item_rect(name);
        assert!(
            viewport.contains_rect(rect),
            "「{name}」が一覧の見える範囲 {viewport:?} にある: {rect:?}"
        );
        self.click_at(rect.center());
        self.harness.run_steps(3);
    }

    /// キーの選択が有効か。
    fn key_enabled(&self) -> bool {
        self.toolbar_key_node()
            .is_some_and(|node| !node.accesskit_node().is_disabled())
    }

    pub(super) fn set_key(&mut self, key: Option<MusicalKey>) {
        self.session_mut().apply(Command::SetKey { key });
        self.harness.run();
    }

    /// キーの選択 (閉じた状態) に描かれた文字 `name` が、省略されていないか。 描かれていなければ `None`。
    /// 省略されると、文字の列は同じでも、描いた行に省略の印が付く。
    fn key_name_painted(&self, name: &str) -> Option<bool> {
        let combo = self.toolbar_key_node()?.rect();
        let mut found = None;
        for shape in self.shapes() {
            if let egui::Shape::Text(text) = shape
                && text.galley.text() == name
                && combo.contains_rect(text.visual_bounding_rect())
            {
                found = Some(text.galley.elided);
            }
        }
        found
    }

    /// ボタンの文字の太さと大きさで測った、文言の幅 (px)。
    fn text_width(&self, text: &str) -> f32 {
        let ctx = self.harness.ctx.clone();
        let font_id = egui::TextStyle::Button.resolve(&ctx.global_style());
        ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.to_string(), font_id, Color32::WHITE)
                .size()
                .x
        })
    }
}

// ---- KA5: 表示と一覧 ----

#[test]
fn k1_key_select_is_enabled_and_shows_no_key() {
    let mut fixture = Fixture::new("ks-k1");
    fixture.harness.run_steps(3);
    assert!(fixture.key_enabled(), "起動時: キーの選択が有効");
    assert_eq!(fixture.key_text().as_deref(), Some(NO_KEY), "起動時");

    fixture.load_a();
    fixture.choose_key("A minor");
    assert_eq!(
        fixture.key_text().as_deref(),
        Some("A minor"),
        "キーを選んだ後"
    );
    assert_eq!(fixture.track_count(), 1, "新規プロジェクトの前");

    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存しない");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規プロジェクトになった");
    assert!(fixture.key_enabled(), "新規プロジェクトの後: 有効");
    assert_eq!(
        fixture.key_text().as_deref(),
        Some(NO_KEY),
        "新規プロジェクトの後"
    );
}

#[test]
fn k2_list_has_25_items_in_order() {
    let mut fixture = Fixture::new("ks-k2");
    fixture.harness.run_steps(3);
    let items = fixture.open_key_list();
    // 一覧の高さが足りないときは、項目はスクロールの中にある。 25 個すべてが一覧の項目として並んでいる
    assert_eq!(items, NAMES.map(String::from).to_vec());
    assert_eq!(items[0], "キーなし");
    assert_eq!(items[12], "B major");
    assert_eq!(items[13], "C minor");
    assert_eq!(items[24], "B minor");
}

// ---- KA6: 選ぶと変わる ----

#[test]
fn k3_choosing_a_minor_sets_the_key_and_undo_restores() {
    let mut fixture = Fixture::new("ks-k3");
    fixture.harness.run_steps(3);
    let history = fixture.history();

    fixture.choose_key("A minor");
    assert_eq!(fixture.key_text().as_deref(), Some("A minor"));
    let chosen = fixture.session().document().key();
    assert_eq!(chosen, Some(key(9, KeyMode::Minor)));
    assert_eq!(chosen.map(MusicalKey::tonic), Some(9));
    assert_eq!(chosen.map(MusicalKey::mode), Some(KeyMode::Minor));
    assert_eq!(fixture.history(), history + 1);

    fixture.press("元に戻す");
    assert_eq!(fixture.key_text().as_deref(), Some(NO_KEY), "Undo");
    assert_eq!(fixture.session().document().key(), None);

    fixture.press("やり直す");
    assert_eq!(fixture.key_text().as_deref(), Some("A minor"), "Redo");
    assert_eq!(
        fixture.session().document().key(),
        Some(key(9, KeyMode::Minor))
    );

    fixture.choose_key(NO_KEY);
    assert_eq!(fixture.key_text().as_deref(), Some(NO_KEY));
    assert_eq!(fixture.session().document().key(), None);
}

#[test]
fn k4_opening_a_project_shows_its_key() {
    let mut fixture = Fixture::new("ks-k4");
    fixture.load_a();
    fixture.set_key(Some(key(10, KeyMode::Minor)));
    assert_eq!(fixture.key_text().as_deref(), Some("Bb minor"));
    let song = fixture.save_as("song");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規プロジェクトになった");
    assert_eq!(fixture.key_text().as_deref(), Some(NO_KEY), "新規の後");

    fixture.open_dir(&song);
    assert_eq!(fixture.track_count(), 1, "開けた");
    assert!(!fixture.has_label(LOST_HISTORY), "編集履歴は読み込めた");
    assert_eq!(fixture.key_text().as_deref(), Some("Bb minor"), "開いた後");
}

#[test]
fn k5_longest_name_is_not_truncated() {
    let mut fixture = Fixture::new("ks-k5");
    fixture.harness.run_steps(3);
    // 選択の幅の下限 = 文字 + 矢印 (`icon_width`) + 矢印との間 (`icon_spacing`) + 左右の余白 (`button_padding.x` の 2 倍)
    let spacing = fixture.harness.ctx.global_style().spacing.clone();
    let chrome = spacing.icon_width + spacing.icon_spacing + 2.0 * spacing.button_padding.x;

    // 25 個をフォントで測り、最も幅の広い名前を選ぶ
    let widest = NAMES
        .iter()
        .copied()
        .max_by(|a, b| fixture.text_width(a).total_cmp(&fixture.text_width(b)))
        .expect("名前は 25 個ある");
    let widths: Vec<(&str, f32)> = NAMES
        .iter()
        .map(|name| (*name, fixture.text_width(name)))
        .collect();
    assert!(
        widths
            .iter()
            .all(|(_, width)| *width <= fixture.text_width(widest)),
        "{widest} が最も幅が広い: {widths:?}"
    );

    fixture.choose_key(widest);
    assert_eq!(fixture.key_text().as_deref(), Some(widest));
    let combo = fixture.toolbar_key_node().map(|node| node.rect().width());
    assert!(combo.is_some(), "キーの選択がある");
    let wide_width = combo.unwrap_or_default();
    assert!(
        wide_width >= fixture.text_width(widest) + chrome,
        "{widest} が切れない: 幅 {wide_width}、文字 {}、矢印と余白 {chrome}",
        fixture.text_width(widest)
    );
    assert_eq!(
        fixture.key_name_painted(widest),
        Some(false),
        "{widest} の全文が描かれ、省略されない"
    );

    // 「キーなし」でも同じ (選んでいる名前が短くても、最も幅の広い名前が切れない幅のまま)。 選ぶ名前が変わっても、選択の幅は変わらず、後ろの部品が動かない
    fixture.choose_key(NO_KEY);
    assert_eq!(fixture.key_text().as_deref(), Some(NO_KEY));
    let none_width = fixture
        .toolbar_key_node()
        .map(|node| node.rect().width())
        .unwrap_or_default();
    assert!(
        none_width >= fixture.text_width(widest) + chrome,
        "{NO_KEY} を選んでも、最も幅の広い {widest} が切れない幅: 幅 {none_width}、矢印と余白 {chrome}"
    );
    assert_eq!(
        fixture.key_name_painted(NO_KEY),
        Some(false),
        "{NO_KEY} の全文が描かれ、省略されない"
    );
    assert_close(
        f64::from(none_width),
        f64::from(wide_width),
        "名前が変わっても選択の幅は同じ",
    );
}

// ---- KA7: 読み込みと解析の完了ではキーが変わらない ----

#[test]
fn k6_loading_and_analysis_keep_the_key() {
    for chosen in [None, Some(key(0, KeyMode::Major))] {
        let (mut fixture, gate) = Fixture::with_gate("ks-k6", true);
        gate.release();
        fixture.set_key(chosen);
        let expected = chosen.map_or(NO_KEY, MusicalKey::name);
        assert_eq!(fixture.key_text().as_deref(), Some(expected));

        let karaoke = fixture.tmp.write("karaoke.wav", &l1_wav());
        fixture.start_load("カラオケ音源", &karaoke);
        fixture.wait_jobs_and_reopen();
        fixture.load_voice("vocal.wav");
        fixture.wait_jobs();

        assert_eq!(fixture.track_count(), 2, "2 つのトラックを読み込んだ");
        assert!(
            fixture.analysis_of(TrackId(2)).is_some(),
            "歌ってみたボーカルの解析が完了した"
        );
        assert_eq!(fixture.session().document().key(), chosen);
        assert_eq!(fixture.key_text().as_deref(), Some(expected));
    }
}

// ---- Review Focus 2: 入力中の欄 ----

#[test]
fn k7_pending_input_is_committed_before_the_key() {
    let mut fixture = Fixture::new("ks-k7");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    // 再生位置を 0 以外にしておく (キーを選んでも動かないことを確かめるため)
    fixture.session_mut().seek(Seconds(0.001));
    let playhead = fixture.session().playhead_frames();
    assert!(playhead > 0, "再生位置が先頭にない: {playhead}");
    let selected = fixture.app().selected_track();
    assert_eq!(selected, Some(fixture.track_id(0)), "トラックを選んでいる");
    let history = fixture.history();

    fixture.replace_text("名前", "bc");
    assert_eq!(fixture.track_at(0).name, "sine", "確定前");
    fixture.choose_key("A minor");

    // キーを選んでも、トラックの選択と再生位置は変わらない
    assert_eq!(fixture.app().selected_track(), selected, "トラックの選択");
    assert_eq!(fixture.session().playhead_frames(), playhead, "再生位置");
    assert_eq!(fixture.track_at(0).name, "bc", "欄の値が反映される");
    assert_eq!(
        fixture.session().document().key(),
        Some(key(9, KeyMode::Minor))
    );
    assert_eq!(fixture.history(), history + 2);

    fixture.press("元に戻す");
    assert_eq!(fixture.session().document().key(), None, "1 回目はキー");
    assert_eq!(fixture.track_at(0).name, "bc");

    fixture.press("元に戻す");
    assert_eq!(fixture.track_at(0).name, "sine", "2 回目は欄の値");
    assert_eq!(fixture.history(), history);
}

/// 欄の値の確定とキーの変更が同じ描画の中で起きても、欄の値が先に確定する (欄のフォーカスが外れる前に
/// ツールバーのコマンドが届いた場合)。 コマンドを直接実行して確かめる。
#[test]
fn k7b_set_key_command_commits_the_typed_text_first() {
    let mut fixture = Fixture::new("ks-k7b");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();

    fixture.replace_text("名前", "bc");
    assert_eq!(fixture.track_at(0).name, "sine", "確定前");
    fixture
        .harness
        .state_mut()
        .run_toolbar_command(ToolbarCommand::SetKey(Some(key(9, KeyMode::Minor))));

    assert_eq!(fixture.track_at(0).name, "bc", "欄の値が先に確定する");
    assert_eq!(
        fixture.session().document().key(),
        Some(key(9, KeyMode::Minor))
    );
    assert_eq!(fixture.history(), history + 2);

    fixture.press("元に戻す");
    assert_eq!(fixture.session().document().key(), None, "1 回目はキー");
    assert_eq!(fixture.track_at(0).name, "bc");
    fixture.press("元に戻す");
    assert_eq!(fixture.track_at(0).name, "sine", "2 回目は欄の値");
}

// ---- Review Focus 5: 一覧の最後 ----

#[test]
fn k8_last_item_is_reachable() {
    let mut fixture = Fixture::new("ks-k8");
    fixture.harness.run_steps(3);
    fixture.open_key_list();
    // 見える範囲を測る clip_rect は画面との積なので、一覧が画面からはみ出しても、この方法では検出できない。
    // 最後の項目まで届くことは、`choose_key` の見える範囲の assert で確かめる。
    let viewport = fixture.key_list_viewport();
    // 先頭の項目は見え、最後の項目は一覧の外にある (スクロールが要る)
    assert!(viewport.contains_rect(fixture.key_item_rect(NO_KEY)));
    assert!(!viewport.contains_rect(fixture.key_item_rect("B minor")));
    // 開いたままの一覧を、いったん閉じてから選び直す (`choose_key` は一覧を開く)
    fixture.harness.key_press(egui::Key::Escape);
    fixture.harness.run_steps(3);
    fixture.choose_key("B minor");
    assert_eq!(fixture.key_text().as_deref(), Some("B minor"));
    assert_eq!(
        fixture.session().document().key(),
        Some(key(11, KeyMode::Minor))
    );
}
