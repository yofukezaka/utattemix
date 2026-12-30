//! f054 (揺れ・ふらつきの量の調整) の画面のテスト。 「詳細」の「音符」の欄の 2 つのスライダー (feature doc の
//! `### スライダー`、検証項目 VA3〜VA5) と、実装計画の Review Focus の 1〜3・6 を確かめる。
//!
//! 期待値は feature doc の literal。 共通の場面は `app_tests/pitch_move.rs` と同じ (歌ってみたボーカルと音符 A・B・C。
//! 識別子は 1・2・3 で、元音源時刻の順)。 スライダーの位置は、値が動く範囲を 0〜200% として、% で書く。

use egui::Key;
use egui::accesskit::Role;
use vox_core::{NoteId, NoteScaleKind, TrackId};

use super::fonts_layout::{SCALES, screen_fixture};
use super::note_selection::{at, note_c};
use super::vocal_editor::{note_a, note_b};
use super::*;
use crate::slider::SliderLayout;

const MODULATION: &str = "揺れ";
const DRIFT: &str = "ふらつき";
/// 音符 A の本体の中心 (右の領域の左上から)。
const A_BODY: (f32, f32) = (150.0, 41.5);

impl Fixture {
    /// 3 つの音符 (識別子 1〜3) の場面で、トラックを選んで「詳細」を出す。 `manual` の (識別子, 揺れ, ふらつき) の
    /// 音符は、倍率の手動値を持つ。
    pub(super) fn scale_fixture(
        label: &str,
        manual: &[(u64, Option<f64>, Option<f64>)],
    ) -> Fixture {
        let mut fixture = Fixture::vocal_fixture(label);
        let mut notes = vec![note_a(), note_b(), note_c()];
        for (id, modulation, drift) in manual {
            for note in notes.iter_mut().filter(|note| note.id == NoteId(*id)) {
                note.modulation_scale.manual = *modulation;
                note.drift_scale.manual = *drift;
            }
        }
        fixture.install_analysis(notes, None);
        fixture.click_row(0);
        fixture.show_detail();
        fixture
    }

    /// `ids` の音符を選ぶ。 `anchor` があれば起点にし、なければ起点を置かない。
    pub(super) fn select_notes_for_scale(&mut self, ids: &[u64], anchor: Option<u64>) {
        let track = self.track_id(0);
        let ids: Vec<NoteId> = ids.iter().copied().map(NoteId).collect();
        self.set_note_selection(|notes| {
            notes.clear();
            match anchor {
                Some(anchor) => notes.select_notes(track, ids, NoteId(anchor)),
                None => notes.select_rect(track, ids),
            }
        });
    }

    fn scale_slider(&self, kind: NoteScaleKind) -> SliderLayout {
        let layout = self.app().layout();
        let slider = match kind {
            NoteScaleKind::Modulation => layout.modulation_slider,
            NoteScaleKind::Drift => layout.drift_slider,
        };
        assert!(slider.is_some(), "{kind:?} のスライダーが描かれている");
        slider.unwrap_or(SliderLayout {
            rect: egui::Rect::NOTHING,
            x0: 0.0,
            x1: 0.0,
            id: egui::Id::NULL,
            enabled: false,
        })
    }

    /// スライダーの、値が `percent` % の位置。
    pub(super) fn scale_slider_at(&self, kind: NoteScaleKind, percent: f32) -> Pos2 {
        let slider = self.scale_slider(kind);
        Pos2::new(
            slider.x0 + (slider.x1 - slider.x0) * percent / 200.0,
            slider.rect.center().y,
        )
    }

    /// スライダーの溝の中央に最も近い整数の x に、`offset` px (右が正) 足した位置。 マウスのポインターは整数の位置に来るので、
    /// 小数の x を使う `scale_slider_at` では見つからない、溝の幅が奇数のときの中央の押し方を確かめるのに使う。
    pub(super) fn scale_slider_center_pixel(&self, kind: NoteScaleKind, offset: f32) -> Pos2 {
        let slider = self.scale_slider(kind);
        Pos2::new(
            ((slider.x0 + slider.x1) / 2.0).round() + offset,
            slider.rect.center().y,
        )
    }

    /// 右ペインの境界を 1 px 左へ動かして、幅を 281 px にする (スライダーの溝の幅が奇数になる)。
    fn widen_side_pane_by_one_pixel(&mut self) {
        let from = must(self.app().layout().side_pane_handle, "side_pane_handle").center();
        self.drag(from, from - egui::vec2(1.0, 0.0));
        assert_close(self.app().side_pane_width(), 281.0, "右ペインの幅");
    }

    /// スライダーの行に出ている値の文字。
    fn shown_percent(&self, kind: NoteScaleKind) -> String {
        let slider = self.scale_slider(kind);
        let found: Vec<String> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().bounding_box().is_some())
            .filter(|node| {
                let center = node.rect().center();
                center.x > slider.rect.right()
                    && center.y >= slider.rect.top()
                    && center.y <= slider.rect.bottom()
            })
            .filter_map(|node| node_text(&node))
            .collect();
        assert_eq!(
            found.len(),
            1,
            "{kind:?} の行に値が 1 つ出ている: {found:?}"
        );
        found.into_iter().next().unwrap_or_default()
    }

    /// 「揺れ」「ふらつき」のスライダーが無効か。
    fn scale_slider_disabled(&self, label: &str) -> bool {
        self.harness
            .get_by_role_and_label(Role::Slider, label)
            .accesskit_node()
            .is_disabled()
    }

    pub(super) fn scale_note(&self, id: u64) -> vox_core::Note {
        let track = &self.session().document().tracks()[0];
        let found = track.analysis.as_ref().and_then(|analysis| {
            analysis
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .find(|note| note.id == NoteId(id))
                .cloned()
        });
        assert!(found.is_some(), "音符 {id} がある");
        found.unwrap_or_else(note_a)
    }

    /// 音符 `id` の揺れの手動値 (今の版。 ドラッグの間は仮の版)。
    pub(super) fn modulation_of(&self, id: u64) -> Option<f64> {
        self.scale_note(id).modulation_scale.manual
    }

    /// 音符 `id` のふらつきの手動値。
    pub(super) fn drift_of(&self, id: u64) -> Option<f64> {
        self.scale_note(id).drift_scale.manual
    }

    /// 3 つの音符の揺れの手動値。
    fn modulations(&self) -> [Option<f64>; 3] {
        [1, 2, 3].map(|id| self.modulation_of(id))
    }

    /// 3 つの音符のふらつきの手動値。
    fn drifts(&self) -> [Option<f64>; 3] {
        [1, 2, 3].map(|id| self.drift_of(id))
    }

    /// スライダーを `from` % で押し、`to` % まで動かして離す。
    fn drag_scale(&mut self, kind: NoteScaleKind, from: f32, to: f32) {
        let start = self.scale_slider_at(kind, from);
        let end = self.scale_slider_at(kind, to);
        self.press_with(start, NONE);
        self.move_to(end);
        self.release_with(end, NONE);
        self.harness.run();
    }

    /// 右ペインの中身から、下に置いた「自動補正」の欄 (f062) を除いた四角。 「音符」の欄とインスペクターが入る範囲。
    fn side_content_above_auto_section(&self) -> egui::Rect {
        let content = self.inspector_rect();
        let section = must(
            self.app().layout().auto_correction_section,
            "auto_correction_section",
        );
        egui::Rect::from_min_max(content.min, egui::pos2(content.right(), section.top()))
    }

    /// 右ペインの中身から「自動補正」の欄 (f062) を除いた高さが `target` (px) になるように、ウィンドウの高さを
    /// 合わせる。 「自動補正」の欄を足す前の、「音符」の欄とインスペクターだけの右ペインの中身の高さと同じ。
    pub(super) fn fit_side_content_height(&mut self, target: f32) {
        for _ in 0..3 {
            let height = self.side_content_above_auto_section().height();
            self.size.y += target - height;
            let size = self.size;
            self.harness.set_size(size);
            self.harness.run();
        }
        assert_close(
            f64::from(self.side_content_above_auto_section().height()),
            f64::from(target),
            "右ペインの中身の高さ (「自動補正」の欄を除く)",
        );
    }
}

// ---- VA3: 表示 ----

#[test]
fn va3_sliders_are_disabled_and_show_100_without_a_selection() {
    let mut fixture = Fixture::scale_fixture("va3-none", &[(1, Some(0.5), Some(1.5))]);
    assert!(fixture.scale_slider_disabled(MODULATION));
    assert!(fixture.scale_slider_disabled(DRIFT));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "100%");
    assert_eq!(fixture.shown_percent(NoteScaleKind::Drift), "100%");
    // 名前の長さによらず、2 つのスライダーは同じ位置から始まり、同じ長さになる
    let (modulation, drift) = (
        fixture.scale_slider(NoteScaleKind::Modulation),
        fixture.scale_slider(NoteScaleKind::Drift),
    );
    assert_eq!((modulation.x0, modulation.x1), (drift.x0, drift.x1));
    assert!(
        modulation.rect.bottom() < drift.rect.top(),
        "揺れが上、ふらつきが下"
    );

    // 無効のスライダーを押しても、何も変わらない
    let history = fixture.history();
    let before = (fixture.modulations(), fixture.drifts());
    fixture.click_with(
        fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0),
        NONE,
    );
    fixture.drag_scale(NoteScaleKind::Drift, 100.0, 50.0);
    assert_eq!((fixture.modulations(), fixture.drifts()), before);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());

    // 音符を 1 つ選ぶと有効になる (0 個と 1 個の境界)
    fixture.select_notes_for_scale(&[1], Some(1));
    assert!(!fixture.scale_slider_disabled(MODULATION));
    assert!(!fixture.scale_slider_disabled(DRIFT));
}

#[test]
fn va3_sliders_show_the_anchor_note_value() {
    // A (元音源時刻が早い) は揺れ 180%・ふらつき 140%、B は揺れ 50%・ふらつき 30%
    let mut fixture = Fixture::scale_fixture(
        "va3-anchor",
        &[(1, Some(1.8), Some(1.4)), (2, Some(0.5), Some(0.3))],
    );

    // 起点 (B) が選ばれていれば、最も早い A ではなく起点の値
    fixture.select_notes_for_scale(&[1, 2], Some(2));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "50%");
    assert_eq!(fixture.shown_percent(NoteScaleKind::Drift), "30%");

    // 起点がなければ、最も早い音符 (A) の値
    fixture.select_notes_for_scale(&[1, 2], None);
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "180%");
    assert_eq!(fixture.shown_percent(NoteScaleKind::Drift), "140%");

    // 起点が選んだ音符の中にないときも、最も早い音符 (B と C のうち B)
    fixture.select_notes_for_scale(&[2, 3], Some(1));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "50%");

    // 選んだ音符が 1 つのとき
    fixture.select_notes_for_scale(&[2], Some(2));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "50%");
    fixture.select_notes_for_scale(&[1], Some(1));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "180%");
    assert_eq!(fixture.shown_percent(NoteScaleKind::Drift), "140%");

    // 手動値を持たない音符 (C) は 100%
    fixture.select_notes_for_scale(&[3], Some(3));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "100%");
    assert_eq!(fixture.shown_percent(NoteScaleKind::Drift), "100%");
}

#[test]
fn va3_value_is_rounded_to_a_whole_percent() {
    // 1.234 は 123.4% で 123%、1.235 は 123.5% で 124% (丸めの両側)。 値は手動値に直接入れる
    let mut fixture = Fixture::scale_fixture(
        "va3-round",
        &[(1, Some(1.234), Some(0.994)), (2, Some(1.235), Some(0.995))],
    );
    fixture.select_notes_for_scale(&[1], Some(1));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "123%");
    assert_eq!(fixture.shown_percent(NoteScaleKind::Drift), "99%");
    fixture.select_notes_for_scale(&[2], Some(2));
    assert_eq!(fixture.shown_percent(NoteScaleKind::Modulation), "124%");
    assert_eq!(fixture.shown_percent(NoteScaleKind::Drift), "100%");
}

// ---- VA4: ドラッグとクリック ----

#[test]
fn va4_dragging_sets_all_selected_notes_and_pushes_one_history_step() {
    let mut fixture =
        Fixture::scale_fixture("va4-drag", &[(1, Some(0.5), None), (3, Some(1.8), None)]);
    fixture.select_notes_for_scale(&[1, 2, 3], Some(1));
    assert_eq!(fixture.modulations(), [Some(0.5), None, Some(1.8)]);
    let history = fixture.history();

    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    // ドラッグの間 (離す前) の仮の版で、3 つとも 150% になり、履歴は増えていない
    assert!(fixture.session().in_transaction());
    assert_eq!(fixture.modulations(), [Some(1.5), Some(1.5), Some(1.5)]);
    assert_eq!(fixture.history(), history);

    fixture.release_with(moved, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulations(), [Some(1.5), Some(1.5), Some(1.5)]);
    assert_eq!(fixture.history(), history + 1, "履歴が 1 段だけ増える");

    // 1 回の Undo で、3 つとも元の値に戻る
    fixture.ctrl_z();
    assert_eq!(fixture.modulations(), [Some(0.5), None, Some(1.8)]);
    assert_eq!(fixture.history(), history);
}

#[test]
fn va4_click_at_a_different_value_pushes_one_step_and_same_value_pushes_none() {
    let mut fixture = Fixture::scale_fixture("va4-click", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    let pos = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);

    fixture.click_with(pos, NONE);
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(
        fixture.history(),
        history + 1,
        "現在値と異なる値のクリックは 1 段積む"
    );
    assert!(!fixture.session().in_transaction());

    fixture.click_with(pos, NONE);
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history + 1, "同じ値のクリックは積まない");

    // 100% に戻す。 手動値は持たない (`None`)
    fixture.click_with(
        fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0),
        NONE,
    );
    assert_eq!(fixture.modulation_of(1), None);
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn va4_a_drag_that_ends_at_the_same_value_pushes_no_step() {
    let mut fixture = Fixture::scale_fixture("va4-same", &[(1, Some(1.5), None)]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    // 100% の位置で押して 150% へ動かして離す。 150% は今の値と同じなので、値は変わらない
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let end = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(end);
    fixture.release_with(end, NONE);
    fixture.harness.run();
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history, "値が変わらなければ積まない");
    assert!(!fixture.session().in_transaction());
}

/// 音符 A (base 6000) を、補正の値 (auto) 5900 を持つ補正の保留の印のある音符にし、揺れの手動値を 50% にした場面。
/// 手で直した値は揺れだけなので、揺れを 100% にすると印が外れる。
fn held_modulated_a_fixture(label: &str) -> Fixture {
    let mut held = note_a();
    held.modulation_scale.manual = Some(0.5);
    held.center.auto = Some(vox_core::Cents(5900.0));
    held.pitch_correction_held = true;
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(vec![held, note_b(), note_c()], None);
    fixture.click_row(0);
    fixture.show_detail();
    fixture.select_notes_for_scale(&[1], Some(1));
    fixture
}

#[test]
fn h1_dragging_the_slider_through_100_keeps_the_hold_of_a_held_note() {
    let mut fixture = held_modulated_a_fixture("h1-through-100");
    let history = fixture.history();

    // 1 回のドラッグで 50% → 100% → 150%。 途中の 100% で手動値がなくなっても、最後の 150% で手で直した音符に戻る
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 50.0);
    let middle = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let end = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(middle);
    fixture.move_to(end);
    fixture.release_with(end, NONE);
    fixture.harness.run();

    let note = fixture.scale_note(1);
    assert_eq!(note.modulation_scale.manual, Some(1.5));
    assert!(note.pitch_correction_held, "100% を通っても印が残る");
    assert_eq!(
        note.effective_center(),
        vox_core::Cents(6000.0),
        "音高は解析した高さのまま"
    );
    assert_eq!(fixture.history(), history + 1, "履歴は 1 段");
}

#[test]
fn h1_the_drag_result_does_not_depend_on_the_path() {
    // 100% の位置を通らずに 50% → 150% へ動かした結果と同じ
    let mut skipped = held_modulated_a_fixture("h1-skip-100");
    skipped.drag_scale(NoteScaleKind::Modulation, 50.0, 150.0);
    let mut through = held_modulated_a_fixture("h1-via-100");
    let start = through.scale_slider_at(NoteScaleKind::Modulation, 50.0);
    let middle = through.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let end = through.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    through.press_with(start, NONE);
    through.move_to(middle);
    through.move_to(end);
    through.release_with(end, NONE);
    through.harness.run();

    assert_eq!(skipped.scale_note(1), through.scale_note(1));
    assert!(skipped.scale_note(1).pitch_correction_held);
}

#[test]
fn h1_dragging_back_to_the_start_value_pushes_no_step_for_a_held_note() {
    let mut fixture = held_modulated_a_fixture("h1-back");
    let history = fixture.history();
    let before = fixture.scale_note(1);

    // 50% で押して、100% を通って 150% まで動かし、50% に戻して離す
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 50.0);
    let middle = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let far = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(middle);
    fixture.move_to(far);
    fixture.move_to(start);
    fixture.release_with(start, NONE);
    fixture.harness.run();

    assert_eq!(fixture.scale_note(1), before);
    assert_eq!(fixture.history(), history, "値が戻れば履歴を積まない");
}

// ---- VA5: 範囲と刻み ----

#[test]
fn va5_slider_stops_at_0_and_200_and_moves_by_one_percent() {
    let mut fixture = Fixture::scale_fixture("va5", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let slider = fixture.scale_slider(NoteScaleKind::Modulation);

    // 範囲の左端より左へドラッグすると 0%、右端より右では 200%
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let left = Pos2::new(slider.x0 - 40.0, start.y);
    let right = Pos2::new(slider.x1 + 40.0, start.y);
    fixture.press_with(start, NONE);
    fixture.move_to(left);
    fixture.release_with(left, NONE);
    fixture.harness.run();
    assert_eq!(fixture.modulation_of(1), Some(0.0));
    fixture.press_with(start, NONE);
    fixture.move_to(right);
    fixture.release_with(right, NONE);
    fixture.harness.run();
    assert_eq!(fixture.modulation_of(1), Some(2.0));

    // 1% 刻み: 端と、100% の両側。 99% と 101% の位置は 100% の吸い付く範囲の中なので、Alt を押して確かめる
    fixture.hold(ALT);
    for (percent, expected) in [
        (0.0, Some(0.0)),
        (1.0, Some(0.01)),
        (99.0, Some(0.99)),
        (100.0, None),
        (101.0, Some(1.01)),
        (199.0, Some(1.99)),
        (200.0, Some(2.0)),
    ] {
        let pos = fixture.scale_slider_at(NoteScaleKind::Modulation, percent);
        fixture.click_with(pos, ALT);
        assert_eq!(fixture.modulation_of(1), expected, "{percent}% の位置");
    }
}

#[test]
fn va5_an_odd_wide_rail_can_still_select_100_at_a_whole_pixel() {
    // 右ペインの境界を 1 px 動かして、溝の幅を奇数にする。 整数の x のどこを押しても 100% にならなかった幅
    for kind in [NoteScaleKind::Modulation, NoteScaleKind::Drift] {
        let mut fixture = Fixture::scale_fixture("va5-odd", &[(1, Some(1.5), Some(1.5))]);
        fixture.widen_side_pane_by_one_pixel();
        fixture.select_notes_for_scale(&[1], Some(1));
        let slider = fixture.scale_slider(kind);
        assert_close(f64::from(slider.x1 - slider.x0), 125.0, "溝の幅は奇数");
        let history = fixture.history();

        // 中央の画素を押すと 100% になり、手動値は持たない
        fixture.click_with(fixture.scale_slider_center_pixel(kind, 0.0), NONE);
        let manual = match kind {
            NoteScaleKind::Modulation => fixture.modulation_of(1),
            NoteScaleKind::Drift => fixture.drift_of(1),
        };
        assert_eq!(manual, None, "{kind:?}: 中央の画素は 100%");
        assert_eq!(fixture.shown_percent(kind), "100%");
        assert_eq!(fixture.history(), history + 1);

        // Alt を押している間は、1 画素ずれると 100% でなくなる (溝の幅は 125 px で、1 画素は 1.6%)
        fixture.hold(ALT);
        fixture.click_with(fixture.scale_slider_center_pixel(kind, -1.0), ALT);
        assert_eq!(fixture.shown_percent(kind), "98%", "{kind:?}");
        fixture.click_with(fixture.scale_slider_center_pixel(kind, 1.0), ALT);
        assert_eq!(fixture.shown_percent(kind), "102%", "{kind:?}");
        fixture.hold(NONE);
    }
}

#[test]
fn s2_the_scale_snap_is_centered_on_the_100_percent_pixel_at_every_scale() {
    // (表示倍率, 100% になる端の物理画素の数, そのすぐ外の数)。 どれも 4 px
    for (pixels_per_point, inside, outside) in [(1.0, 4.0, 5.0), (1.25, 5.0, 6.0), (1.5, 6.0, 7.0)]
    {
        assert!(SCALES.contains(&pixels_per_point));
        for kind in [NoteScaleKind::Modulation, NoteScaleKind::Drift] {
            let mut fixture = screen_fixture("s2-center", pixels_per_point);
            fixture.load_and_select("cover.wav", 48000, 480_000);
            let mut note = note_a();
            note.modulation_scale.manual = Some(1.5);
            note.drift_scale.manual = Some(1.5);
            fixture.install_analysis(vec![note], None);
            fixture.show_detail();
            // 値が動く範囲の幅を奇数にする (中央が画素の境に来る)
            fixture.widen_side_pane_by_one_pixel();
            fixture.select_notes_for_scale(&[1], Some(1));
            let slider = fixture.scale_slider(kind);
            let center =
                ((slider.x0 + slider.x1) / 2.0 * pixels_per_point).round() / pixels_per_point;
            let at =
                |offset: f32| Pos2::new(center + offset / pixels_per_point, slider.rect.center().y);
            let what = format!("{kind:?}、表示倍率 {pixels_per_point}");
            for (offset, is_100) in [
                (inside, true),
                (-inside, true),
                (outside, false),
                (-outside, false),
            ] {
                // 150% にしてから押す
                fixture.click_with(fixture.scale_slider_at(kind, 150.0), NONE);
                fixture.click_with(at(offset), NONE);
                let shown = fixture.shown_percent(kind);
                assert_eq!(
                    shown == "100%",
                    is_100,
                    "{what}: 中央から {offset} 画素 ({shown})"
                );
                // 範囲の外は、押した位置の値になる (右は 100% より大きく、押す前の 150% でもない。 左は 100% より小さい)
                if !is_100 {
                    let percent = shown.trim_end_matches('%').parse::<u32>();
                    assert!(
                        percent.is_ok_and(|percent| if offset > 0.0 {
                            percent > 100 && percent != 150
                        } else {
                            percent < 100
                        }),
                        "{what}: 中央から {offset} 画素 ({shown})"
                    );
                }
            }
            // Alt を押している間は、中央の画素だけが 100%
            fixture.hold(ALT);
            for (offset, is_100) in [(0.0, true), (-1.0, false), (1.0, false)] {
                fixture.click_with(at(offset), ALT);
                assert_eq!(
                    fixture.shown_percent(kind) == "100%",
                    is_100,
                    "{what}: Alt、中央から {offset} 画素 ({})",
                    fixture.shown_percent(kind)
                );
            }
            fixture.hold(NONE);
        }
    }
}

#[test]
fn va4_dragging_back_to_100_before_releasing_pushes_no_step() {
    let mut fixture = Fixture::scale_fixture("va4-back", &[]);
    fixture.widen_side_pane_by_one_pixel();
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    let center = fixture.scale_slider_center_pixel(NoteScaleKind::Modulation, 0.0);
    let far = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);

    // 100% で押し、150% まで動かし、100% へ戻して離す
    fixture.press_with(center, NONE);
    fixture.move_to(far);
    assert!(fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.5), "ドラッグの間は 150%");
    fixture.move_to(center);
    fixture.release_with(center, NONE);
    fixture.harness.run();

    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), None);
    assert_eq!(fixture.history(), history, "履歴を積まない");
}

// ---- ふらつき ----

#[test]
fn drift_slider_changes_only_drift() {
    let mut fixture =
        Fixture::scale_fixture("drift", &[(1, Some(0.5), None), (2, None, Some(1.2))]);
    fixture.select_notes_for_scale(&[1, 2], Some(1));
    let history = fixture.history();

    fixture.drag_scale(NoteScaleKind::Drift, 100.0, 50.0);

    assert_eq!(fixture.drifts(), [Some(0.5), Some(0.5), None]);
    assert_eq!(
        fixture.modulations(),
        [Some(0.5), None, None],
        "揺れは変わらない"
    );
    assert_eq!(fixture.history(), history + 1);

    // 揺れのスライダーは、ふらつきを変えない
    fixture.drag_scale(NoteScaleKind::Modulation, 100.0, 150.0);
    assert_eq!(fixture.modulations(), [Some(1.5), Some(1.5), None]);
    assert_eq!(fixture.drifts(), [Some(0.5), Some(0.5), None]);
}

// ---- Review Focus 1: ドラッグの途中で選択が変わる ----

#[test]
fn rf1_changing_the_selection_mid_drag_keeps_the_dragged_notes() {
    let mut fixture = Fixture::scale_fixture("rf1", &[]);
    fixture.select_notes_for_scale(&[1, 2], Some(1));
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert_eq!(fixture.modulations(), [Some(1.5), Some(1.5), None]);

    // ドラッグの途中で、選択を別の音符 (C) に変える
    fixture.set_note_selection(|notes| notes.select_only(TrackId(1), NoteId(3)));
    assert_eq!(
        fixture.selected_note_ids(),
        super::note_selection::ids(&[3])
    );
    assert!(fixture.session().in_transaction());

    let later = fixture.scale_slider_at(NoteScaleKind::Modulation, 120.0);
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();

    // 変わるのは、ドラッグを始めたときの音符 (A・B) だけ
    assert_eq!(fixture.modulations(), [Some(1.2), Some(1.2), None]);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn rf1_the_drag_does_not_panic_when_the_track_is_gone_mid_drag() {
    let mut fixture = Fixture::scale_fixture("rf1-gone", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    // 押したまま、Ctrl+Z でトラックの追加まで取り消す (ドラッグはまだ始まっていない)
    while fixture.track_count() > 0 {
        assert!(fixture.history() > 0, "取り消せる履歴がある");
        fixture.ctrl_z();
    }
    assert_eq!(fixture.track_count(), 0);
    let history = fixture.history();

    fixture.move_to(moved);
    assert!(!fixture.session().in_transaction());
    fixture.release_with(moved, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history);
}

// ---- Review Focus 2: ほかのトランザクションの最中 ----

#[test]
fn rf2_pressing_a_slider_during_a_pitch_drag_does_nothing() {
    let mut fixture = Fixture::scale_fixture("rf2", &[]);
    // 音符 A の本体を押して、上へ動かす (音高のドラッグ。 トランザクションの最中)
    let body = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(body, NONE);
    fixture.move_to(Pos2::new(body.x, body.y - 20.0));
    assert!(fixture.session().in_transaction(), "音高のドラッグの最中");
    assert_eq!(
        fixture.selected_note_ids(),
        super::note_selection::ids(&[1])
    );

    // 離さずに、揺れのスライダーを押して、150% へ動かして離す
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let end = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(end);
    fixture.release_with(end, NONE);
    fixture.harness.run();

    assert_eq!(
        fixture.modulations(),
        [None, None, None],
        "倍率は変わらない"
    );
    assert_eq!(fixture.drifts(), [None, None, None]);
    assert!(!fixture.session().in_transaction());

    // そのあとの押しは、ふつうに効く
    fixture.click_with(
        fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0),
        NONE,
    );
    assert_eq!(fixture.modulations(), [Some(1.5), None, None]);
}

#[test]
fn pressing_the_slider_again_during_its_own_drag_commits_the_drag_and_starts_a_new_press() {
    let mut fixture = Fixture::scale_fixture("rf2-own", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction());

    // 離すイベントなしに、別の位置 (50%) を押す。 前のドラッグはその時点の値で確定する
    let again = fixture.scale_slider_at(NoteScaleKind::Modulation, 50.0);
    fixture.frame_with(vec![primary_button(again, true)]);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history + 1);

    // 動かさずに離すと、新しい押しのクリック (50%)
    fixture.release_with(again, NONE);
    fixture.harness.run();
    assert_eq!(fixture.modulation_of(1), Some(0.5));
    assert_eq!(fixture.history(), history + 2);
}

// ---- Review Focus 3: 低い窓 ----

#[test]
fn rf3_a_slider_hidden_by_a_low_window_does_not_react() {
    let mut fixture = Fixture::scale_fixture("rf3", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    // 中身の高さ 134 px: 揺れのスライダーは見え、ふらつきのスライダーは欄の下に切れて見えない
    fixture.fit_side_content_height(134.0);
    let content = fixture.side_content_above_auto_section();
    let hidden = fixture
        .harness
        .get_by_role_and_label(Role::Slider, DRIFT)
        .rect();
    assert!(
        hidden.top() >= content.bottom(),
        "ふらつきのスライダーは右ペインの中身の下に切れている: {hidden:?} {content:?}"
    );
    assert!(fixture.app().layout().drift_slider.is_none());
    let visible = fixture.scale_slider(NoteScaleKind::Modulation);
    assert!(
        content.contains_rect(visible.rect),
        "揺れのスライダーは見えている"
    );

    let history = fixture.history();
    let volume = fixture.track_at(0).volume_db;
    let pan = fixture.track_at(0).pan;

    // 隠れたスライダーの位置を押しても、動かさない
    let start = hidden.center();
    let end = Pos2::new(start.x + 30.0, start.y);
    fixture.click_with(start, NONE);
    fixture.press_with(start, NONE);
    fixture.move_to(end);
    fixture.release_with(end, NONE);
    fixture.harness.run();
    assert_eq!(fixture.drifts(), [None, None, None]);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());

    // 見えている揺れのスライダーは効き、インスペクターのスライダーは動かない
    fixture.click_with(
        fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0),
        NONE,
    );
    assert_eq!(fixture.modulations(), [Some(1.5), None, None]);
    assert_eq!(fixture.track_at(0).volume_db, volume);
    assert_eq!(fixture.track_at(0).pan, pan);
}

#[test]
fn rf3_a_partly_hidden_slider_reacts_only_in_the_visible_part() {
    let mut fixture = Fixture::scale_fixture("rf3-partly", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    // 中身の高さ 173 px: ふらつきのスライダーは下の部分が切れて見えない
    fixture.fit_side_content_height(173.0);
    let content = fixture.side_content_above_auto_section();
    let full = fixture
        .harness
        .get_by_role_and_label(Role::Slider, DRIFT)
        .rect();
    assert!(
        full.top() < content.bottom() && full.bottom() > content.bottom(),
        "ふらつきのスライダーは欄の下で切れている: {full:?} {content:?}"
    );
    let visible = fixture.scale_slider(NoteScaleKind::Drift);
    assert!(
        content.contains_rect(visible.rect),
        "当たり判定は見える部分だけ"
    );

    // 隠れた部分を押しても動かさない
    let hidden_y = (content.bottom() + full.bottom()) / 2.0;
    let x = fixture.scale_slider_at(NoteScaleKind::Drift, 150.0).x;
    fixture.click_with(Pos2::new(x, hidden_y), NONE);
    assert_eq!(fixture.drifts(), [None, None, None]);

    // 見える部分は効く
    let visible_y = (full.top() + content.bottom()) / 2.0;
    fixture.click_with(Pos2::new(x, visible_y), NONE);
    assert_eq!(fixture.drifts(), [Some(1.5), None, None]);
}

// ---- Review Focus 6: ドラッグの取り消し ----

#[test]
fn rf6_losing_the_window_focus_commits_a_drag() {
    let mut fixture = Fixture::scale_fixture("rf6-focus", &[]);
    fixture.select_notes_for_scale(&[1, 2], Some(1));
    let history = fixture.history();
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    // 離すイベントが来ないまま、ウィンドウがフォーカスを失う: その時点の値で確定する
    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulations(), [Some(1.5), Some(1.5), None]);
    assert_eq!(fixture.history(), history + 1);

    // そのあと動かしても、離しても、値を変えず履歴を積まない。 押しは終わっているので、別の操作のトランザクションも確定しない
    assert!(fixture.session_mut().begin_transaction());
    let later = fixture.scale_slider_at(NoteScaleKind::Modulation, 30.0);
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();
    assert!(fixture.session().in_transaction());
    fixture.session_mut().commit_transaction();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulations(), [Some(1.5), Some(1.5), None]);
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn rf6_escape_during_a_drag_clears_the_selection_and_the_release_ends_the_drag() {
    let mut fixture = Fixture::scale_fixture("rf6-esc", &[]);
    fixture.select_notes_for_scale(&[1, 2], Some(1));
    let history = fixture.history();
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    // Esc は音符の選択を解除する。 音量のスライダーと同じく、ドラッグは取り消さない
    fixture.press_key_in_one_frame(NONE, Key::Escape);
    assert_eq!(fixture.selected_note_ids(), super::note_selection::ids(&[]));
    assert!(fixture.session().in_transaction());

    // 離すと、始めたときの音符の、離した位置の値で確定する。 トランザクションは残らない
    let later = fixture.scale_slider_at(NoteScaleKind::Modulation, 120.0);
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulations(), [Some(1.2), Some(1.2), None]);
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn rf6_closing_the_window_commits_a_drag_and_ends_the_press() {
    let mut fixture = Fixture::scale_fixture("rf6-close", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    fixture.request_close();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history + 1);

    // 押したまま動かしても、離しても、値を変えず履歴を積まない
    let later = fixture.scale_slider_at(NoteScaleKind::Modulation, 30.0);
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn rf6_replacing_the_document_during_a_drag_asks_and_leaves_the_new_document_alone() {
    let mut fixture = Fixture::scale_fixture("rf6-replace", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let start = fixture.scale_slider_at(NoteScaleKind::Modulation, 100.0);
    let moved = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    fixture.replace_by_opening_a_project("cover.wav");
    assert!(!fixture.session().in_transaction());
    let history = fixture.history();

    // 押したまま動かしても、離しても、新しいドキュメントを変えない。 押しは終わっているので、別の操作のトランザクションも
    // 確定しない
    assert!(fixture.session_mut().begin_transaction());
    let later = Pos2::new(moved.x + 20.0, moved.y);
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();
    assert!(fixture.session().in_transaction());
    fixture.session_mut().commit_transaction();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history);
}
