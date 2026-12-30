//! f056 (声の大きさの帯・手で直した印・ガイドの ①-4) のうち、ガイドの ①-4 の画面のテスト (feature doc の
//! `### ガイドの ①-4`、検証項目 DG5〜DG8) と、実装計画の Review Focus の 1・2 を確かめる。
//!
//! 期待値は feature doc の literal。 共通の場面は `app_tests/pitch_move.rs` と同じ (歌ってみたボーカルと音符 A・B・C。
//! 識別子は 1・2・3 で、元音源時刻の順)。 スライダーの位置は、値が動く範囲を 0〜200% として、% で書く。

use std::sync::Mutex;

use egui::accesskit::{Role, Toggled};
use vox_core::{AnalysisFrames, Cents, FrameClass, NoteId, NoteScaleKind, PitchMarks, SourceFrame};
use vox_render::{PhraseRenderInput, PsolaRenderer, RenderedSegment, VoiceRenderer};

use super::note_selection::{at, note_c, three_notes_fixture};
use super::slider_focus::Which;
use super::vocal_editor::{RATE, note_a, note_b};
use super::*;
use crate::slider::SliderLayout;
use crate::theme;

const DESCRIPTION: &str = "音符はドラッグか矢印キーで動かせます";
const STEP_4_TITLE: &str = "気になるところを手で直す";
const SNAP: &str = "半音に合わせる";
const MODULATION: &str = "揺れ";
const DRIFT: &str = "ふらつき";
const ON_BEAT: &str = "拍に合わせる";
const SNAP_UNIT: &str = "合わせる単位";
/// 音符 A の本体の中心 (右の領域の左上から)。
const A_BODY: (f32, f32) = (150.0, 41.5);
/// 右ペインの左端の、境界をつかむ場所の幅 (px)。
const HANDLE_WIDTH: f32 = 6.0;
/// ガイドの項目の左右の余白 (px)。
const SIDE_PADDING: f32 = 8.0;
/// ①-4 の中身の左端の、ガイドの内容の左端 (つかむ場所の右) からの距離 (px)。 手順の題の左端と同じ。
const CONTENT_LEFT: f32 = 34.0;

impl Fixture {
    /// 3 つの音符 (識別子 1〜3) の場面で、トラックを選ぶ。 右ペインは起動直後のとおり、ガイド (① を開いている)。
    fn guide_scale_fixture(label: &str) -> Fixture {
        let mut fixture = three_notes_fixture(label);
        fixture.click_row(0);
        fixture
    }

    /// ガイドの領域の中の、役割が `role` で文言が `label` のノードの位置。 なければ `None`。
    fn guide_rect(&self, role: Role, label: &str) -> Option<egui::Rect> {
        self.guide_nodes()
            .into_iter()
            .find(|(found_role, text, _, _)| *found_role == role && text == label)
            .map(|(_, _, _, rect)| rect)
    }

    fn guide_rect_must(&self, role: Role, label: &str) -> egui::Rect {
        let rect = self.guide_rect(role, label);
        assert!(rect.is_some(), "ガイドに {role:?} 「{label}」がある");
        rect.unwrap_or(egui::Rect::NOTHING)
    }

    /// ガイドの「半音に合わせる」のチェックボックスの状態。 なければ `None`。
    fn guide_snap_checkbox(&self) -> Option<Toggled> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, SNAP)
            .and_then(|node| node.accesskit_node().toggled())
    }

    fn guide_snap_on(&self) -> bool {
        self.app().vocal_editor().snap_to_semitone
    }

    /// 「ガイド」に切り替える。
    pub(super) fn show_guide(&mut self) {
        self.click_button("ガイド");
    }

    /// 描いた文字 `content` の右端が、ガイドの右の余白 8 px の内側にある。
    #[track_caller]
    fn assert_painted_inside_the_right_padding(&self, content: &str) {
        let right = self.guide_area().right() - SIDE_PADDING;
        let painted: Vec<f32> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == content => {
                    Some(text.pos.x + text.galley.size().x)
                }
                _ => None,
            })
            .collect();
        assert_eq!(painted.len(), 1, "「{content}」を描いた文字が 1 つ");
        assert!(
            painted[0] <= right + 1e-3,
            "「{content}」の右端 {} は右の余白の内側の端 {right} より左",
            painted[0]
        );
    }

    /// 揺れのスライダーの当たり判定。
    fn guide_slider(&self) -> SliderLayout {
        let slider = self.app().layout().modulation_slider;
        assert!(slider.is_some(), "揺れのスライダーが描かれている");
        slider.unwrap_or(SliderLayout {
            rect: egui::Rect::NOTHING,
            x0: 0.0,
            x1: 0.0,
            id: egui::Id::NULL,
            enabled: false,
        })
    }

    /// 揺れのスライダーの、値が `percent` % の位置。
    fn guide_slider_at(&self, percent: f32) -> Pos2 {
        let slider = self.guide_slider();
        Pos2::new(
            slider.x0 + (slider.x1 - slider.x0) * percent / 200.0,
            slider.rect.center().y,
        )
    }

    /// 揺れのスライダーの行に出ている値の文字 (スライダーの右に 1 つ)。
    fn guide_shown_percent(&self) -> String {
        let slider = self.guide_slider();
        let found: Vec<String> = self
            .guide_nodes()
            .into_iter()
            .filter(|(_, _, _, rect)| {
                rect.center().x > slider.rect.right()
                    && rect.center().y >= slider.rect.top()
                    && rect.center().y <= slider.rect.bottom()
            })
            .map(|(_, text, _, _)| text)
            .collect();
        assert_eq!(found.len(), 1, "値が 1 つ出ている: {found:?}");
        found.into_iter().next().unwrap_or_default()
    }

    fn guide_slider_disabled(&self) -> bool {
        let node = self
            .harness
            .query_by_role_and_label(Role::Slider, MODULATION);
        assert!(node.is_some(), "揺れのスライダーが表示されている");
        node.is_some_and(|node| node.accesskit_node().is_disabled())
    }

    /// 揺れのスライダーを `from` % で押し、`to` % まで動かして離す。
    fn drag_guide_slider(&mut self, from: f32, to: f32) {
        let start = self.guide_slider_at(from);
        let end = self.guide_slider_at(to);
        self.press_with(start, NONE);
        self.move_to(end);
        self.release_with(end, NONE);
        self.harness.run();
    }

    fn manual_pitch_of(&self, id: u64) -> Option<Cents> {
        let track = &self.session().document().tracks()[0];
        track
            .analysis
            .as_ref()
            .into_iter()
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes())
            .find(|note| note.id == NoteId(id))
            .and_then(|note| note.center.manual)
    }

    /// 音符 A の本体を押し、上へ `up_px` 動かして離す。
    fn drag_note_a_up(&mut self, up_px: f32) {
        let press = at(self, A_BODY.0, A_BODY.1);
        self.press_with(press, NONE);
        let to = at(self, A_BODY.0, A_BODY.1 - up_px);
        self.move_to(to);
        self.release_with(to, NONE);
        self.harness.run();
    }

    /// ガイドの領域の高さが `target` (px) になるように、ウィンドウの高さを合わせる。
    pub(super) fn fit_guide_height(&mut self, target: f32) {
        for _ in 0..3 {
            let height = self.guide_area().height();
            self.size.y += target - height;
            let size = self.size;
            self.harness.set_size(size);
            self.harness.run();
        }
        assert_close(
            f64::from(self.guide_area().height()),
            f64::from(target),
            "ガイドの領域の高さ",
        );
    }
}

// ---- DG5: ①-4 の並び ----

#[test]
fn dg5_opening_basic_shows_step_4_contents_in_order() {
    let fixture = Fixture::new("dg5");
    let area = fixture.guide_area();

    // 手順 4 の題は有効で、丸は有効の色
    assert_eq!(
        fixture
            .guide_step_titles()
            .into_iter()
            .find(|(text, _)| text == STEP_4_TITLE),
        Some((STEP_4_TITLE.to_string(), false)),
        "手順 4 の題は有効"
    );
    let circles = fixture.guide_circles();
    assert_eq!(circles.len(), 4);
    assert_eq!(circles[3].1, theme::TEXT, "手順 4 の丸の線の色");
    // 手順 1 と手順 3 も有効 (f062)
    assert_eq!(circles[0].1, theme::TEXT);
    assert_eq!(circles[2].1, theme::TEXT);
    let titles = fixture.guide_step_titles();
    assert_eq!(titles[0], ("カラオケ音源を読み込む".to_string(), false));
    assert_eq!(titles[2], ("ボーカルを自動補正".to_string(), false));

    // 題の下に、説明の文・チェックボックス・合わせる単位の行・スライダーが、この順に上から並ぶ
    let title = fixture.guide_rect_must(Role::Label, STEP_4_TITLE);
    let description = fixture.guide_rect_must(Role::Label, DESCRIPTION);
    let checkbox = fixture.guide_rect_must(Role::CheckBox, SNAP);
    let beat = fixture.guide_rect_must(Role::CheckBox, ON_BEAT);
    let unit = fixture.guide_rect_must(Role::ComboBox, SNAP_UNIT);
    let slider = fixture.guide_rect_must(Role::Slider, MODULATION);
    assert!(
        title.bottom() <= description.top(),
        "{title:?} {description:?}"
    );
    assert!(
        description.bottom() <= checkbox.top(),
        "{description:?} {checkbox:?}"
    );
    assert!(checkbox.bottom() <= beat.top(), "{checkbox:?} {beat:?}");
    assert!(beat.bottom() <= unit.top(), "{beat:?} {unit:?}");
    assert!(unit.bottom() <= slider.top(), "{unit:?} {slider:?}");

    // 行の高さと間: 説明の文は題の行の下から、項目の間は 6 px、スライダーの下の余白は 8 px
    assert_close(
        f64::from(description.top() - circles[3].0.y),
        14.0,
        "説明の文は題の行 (高さ 28) の下から",
    );
    assert_close(
        f64::from(checkbox.top() - description.bottom()),
        6.0,
        "説明の文とチェックボックスの間",
    );
    assert_close(
        f64::from(beat.top() - checkbox.bottom()),
        6.0,
        "2 つのチェックボックスの間",
    );
    assert_close(
        f64::from(unit.top() - beat.bottom()),
        6.0,
        "チェックボックスと合わせる単位の行の間",
    );
    assert_close(
        f64::from(slider.top() - unit.bottom()),
        6.0,
        "合わせる単位の行とスライダーの間",
    );
    let next_heading = fixture.button_rect("⏵ ② もっと補正");
    assert_close(
        f64::from(next_heading.top() - slider.bottom()),
        8.0,
        "スライダーの下の余白",
    );

    // 左端はガイドの内容の左端 (境界をつかむ場所を除く) から 34 px (題の左端)。 右は 8 px 内側に収まる
    let left = area.left() + HANDLE_WIDTH + CONTENT_LEFT;
    assert_close(f64::from(title.left()), f64::from(left), "題の左端");
    assert_close(f64::from(description.left()), f64::from(left), "説明の左端");
    assert_close(
        f64::from(checkbox.left()),
        f64::from(left),
        "チェックの左端",
    );
    let row = fixture.guide_slider().rect;
    assert!(
        row.left() >= left - 1e-3 && row.right() <= area.right() - SIDE_PADDING + 1e-3,
        "スライダー {row:?} は左右の余白の内側 (ガイド {area:?})"
    );
    assert!(
        description.right() <= area.right() - SIDE_PADDING + 1e-3,
        "説明の右端は右の余白の内側"
    );

    // 説明の文の色
    let color = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == DESCRIPTION => {
            text.galley.job.sections.first().map(|s| s.format.color)
        }
        _ => None,
    });
    assert_eq!(
        color,
        Some(egui::Color32::from_rgb(0x9A, 0xA1, 0xB2)),
        "説明の文の色"
    );

    // 「ふらつき」は置かない
    assert!(!fixture.has_label(DRIFT));
    assert!(fixture.guide_rect(Role::Slider, DRIFT).is_none());
    assert!(fixture.app().layout().drift_slider.is_none());
    // 押せる部品は、見出しと `読み込む…` (手順 1 と手順 2)、手順 3 の部品 (f062) のほかに、チェックボックス 2 つと
    // スライダーの 3 つだけ
    assert_eq!(
        fixture.guide_pressables(),
        vec![
            "⏷ ① 基本補正".to_string(),
            "読み込む…".to_string(),
            "読み込む…".to_string(),
            "補正の強さ: しない".to_string(),
            "補正の強さ: 弱".to_string(),
            "補正の強さ: 中".to_string(),
            "補正の強さ: 強".to_string(),
            "タイミングの強さ: しない".to_string(),
            "タイミングの強さ: 弱".to_string(),
            "タイミングの強さ: 中".to_string(),
            "タイミングの強さ: 強".to_string(),
            "補正する".to_string(),
            "補正を取り消す".to_string(),
            SNAP.to_string(),
            ON_BEAT.to_string(),
            SNAP_UNIT.to_string(),
            MODULATION.to_string(),
            "⏵ ② もっと補正".to_string(),
            "⏵ ③ MIX".to_string(),
            "⏵ ④ 書き出し".to_string(),
        ]
    );
}

#[test]
fn dg5_the_contents_are_only_shown_while_the_basic_stage_is_open() {
    let mut fixture = Fixture::new("dg5-other");
    assert!(fixture.app().layout().modulation_slider.is_some());
    // ② を開くと (① は閉じる)、これらがない
    fixture.click_button("⏵ ② もっと補正");
    assert!(fixture.guide_rect(Role::Label, DESCRIPTION).is_none());
    assert!(fixture.guide_rect(Role::CheckBox, SNAP).is_none());
    assert!(fixture.guide_rect(Role::Slider, MODULATION).is_none());
    assert!(fixture.app().layout().modulation_slider.is_none());
    // ① に戻すと、また出る
    fixture.click_button("⏵ ① 基本補正");
    assert!(fixture.guide_rect(Role::Label, DESCRIPTION).is_some());
    assert!(fixture.app().layout().modulation_slider.is_some());
}

// ---- DG6: 「半音に合わせる」 ----

#[test]
fn dg6_the_guide_checkbox_and_the_detail_checkbox_share_the_setting() {
    let mut fixture = Fixture::guide_scale_fixture("dg6");
    assert!(fixture.guide_snap_on(), "起動直後は ON");
    assert_eq!(fixture.guide_snap_checkbox(), Some(Toggled::True));

    // ガイドで切り替えると、設定が変わり、「詳細」のチェックボックスも同じ値
    fixture.click_checkbox(SNAP);
    assert!(!fixture.guide_snap_on());
    assert_eq!(fixture.guide_snap_checkbox(), Some(Toggled::False));
    fixture.show_detail();
    assert_eq!(
        fixture.guide_snap_checkbox(),
        Some(Toggled::False),
        "「詳細」"
    );

    // 「詳細」で変えて、ガイドに戻ると同じ値
    fixture.click_checkbox(SNAP);
    assert!(fixture.guide_snap_on());
    assert_eq!(
        fixture.guide_snap_checkbox(),
        Some(Toggled::True),
        "「詳細」"
    );
    fixture.show_guide();
    assert_eq!(fixture.guide_snap_checkbox(), Some(Toggled::True), "ガイド");
    assert!(fixture.guide_snap_on());
}

#[test]
fn dg6_the_guide_setting_decides_the_snap_of_a_pitch_drag() {
    let mut fixture = Fixture::guide_scale_fixture("dg6-drag");
    // ガイドで OFF にして、10 px (52.6 セント) 上へドラッグすると、半音に合わせずに 6052.6 セント
    fixture.click_checkbox(SNAP);
    assert!(!fixture.guide_snap_on());
    fixture.drag_note_a_up(10.0);
    let manual = fixture.manual_pitch_of(1);
    assert!(
        manual.is_some_and(|cents| (cents.0 - 6_052.631_578_9).abs() < 0.01),
        "OFF のときは半音に合わせない: {manual:?}"
    );
    fixture.ctrl_z();
    assert_eq!(fixture.manual_pitch_of(1), None);

    // ガイドで ON に戻すと、同じドラッグが最も近い半音 (6100 セント) になる
    fixture.click_checkbox(SNAP);
    assert!(fixture.guide_snap_on());
    fixture.drag_note_a_up(10.0);
    assert_eq!(fixture.manual_pitch_of(1), Some(Cents(6100.0)));
}

// ---- DG7: 「揺れ」スライダー ----

#[test]
fn dg7_the_slider_is_disabled_without_a_selection_and_shows_the_anchor_value() {
    let mut fixture = Fixture::guide_scale_fixture("dg7-view");
    // 音符 A に揺れの手動値 (150%)、B に 50%
    for (id, scale) in [(1_u64, 1.5), (2, 0.5)] {
        let track = fixture.track_id(0);
        fixture
            .session_mut()
            .apply(vox_core::Command::SetNoteScale {
                track,
                kind: NoteScaleKind::Modulation,
                notes: vec![NoteId(id)],
                scale,
            });
    }
    fixture.harness.run();

    // 選んだ音符 0 個: 無効で 100%。 押しても何も変わらない
    assert!(fixture.guide_slider_disabled());
    assert_eq!(fixture.guide_shown_percent(), "100%");
    let history = fixture.history();
    fixture.click_with(fixture.guide_slider_at(120.0), NONE);
    fixture.drag_guide_slider(100.0, 50.0);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());

    // 1 個選ぶと有効になり、起点の値 (150%) を出す
    fixture.select_notes_for_scale(&[1], Some(1));
    assert!(!fixture.guide_slider_disabled());
    assert_eq!(fixture.guide_shown_percent(), "150%");
    // 起点が B なら 50%。 起点がなければ、元音源時刻が最も早い音符 (A) の値
    fixture.select_notes_for_scale(&[1, 2], Some(2));
    assert_eq!(fixture.guide_shown_percent(), "50%");
    fixture.select_notes_for_scale(&[1, 2], None);
    assert_eq!(fixture.guide_shown_percent(), "150%");
}

#[test]
fn dg7_dragging_the_guide_slider_sets_the_scale_with_one_history_step() {
    let mut fixture = Fixture::guide_scale_fixture("dg7-drag");
    fixture.select_notes_for_scale(&[1, 2], Some(1));
    let history = fixture.history();

    let start = fixture.guide_slider_at(100.0);
    let moved = fixture.guide_slider_at(150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    // ドラッグの間 (離す前) の仮の版で 150% になり、履歴は増えていない
    assert!(fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.modulation_of(2), Some(1.5));
    assert_eq!(
        fixture.modulation_of(3),
        None,
        "選んでいない音符は変わらない"
    );
    assert_eq!(fixture.history(), history);

    fixture.release_with(moved, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history + 1, "履歴が 1 段だけ増える");
    assert_eq!(fixture.guide_shown_percent(), "150%");

    // 1 回の Undo で戻る
    fixture.ctrl_z();
    assert_eq!(fixture.modulation_of(1), None);
    assert_eq!(fixture.modulation_of(2), None);
    assert_eq!(fixture.history(), history);
}

#[test]
fn dg7_dragging_the_guide_slider_through_100_keeps_the_hold_of_a_held_note() {
    // 音符 A (base 6000) は、補正の値 5900 と補正の保留の印を持ち、手で直した値は揺れの 50% だけ
    let mut held = note_a();
    held.modulation_scale.manual = Some(0.5);
    held.center.auto = Some(Cents(5900.0));
    held.pitch_correction_held = true;
    let mut fixture = Fixture::vocal_fixture("dg7-held");
    fixture.install_analysis(vec![held, note_b(), note_c()], None);
    fixture.click_row(0);
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();

    // 1 回のドラッグで 50% → 100% → 150%
    let start = fixture.guide_slider_at(50.0);
    let middle = fixture.guide_slider_at(100.0);
    let end = fixture.guide_slider_at(150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(middle);
    fixture.move_to(end);
    fixture.release_with(end, NONE);
    fixture.harness.run();

    let note = fixture.scale_note(1);
    assert_eq!(note.modulation_scale.manual, Some(1.5));
    assert!(note.pitch_correction_held, "100% を通っても印が残る");
    assert_eq!(note.effective_center(), Cents(6000.0));
    assert_eq!(fixture.history(), history + 1);
}

/// 渡された音符の (識別子, 揺れの倍率の有効値) を記録して、`PsolaRenderer` に任せるレンダラー。
struct ScaleRecorder {
    seen: Mutex<Vec<(u64, f64)>>,
}

impl ScaleRecorder {
    fn seen(&self) -> Vec<(u64, f64)> {
        self.seen
            .lock()
            .map(|seen| seen.clone())
            .unwrap_or_default()
    }
}

impl VoiceRenderer for ScaleRecorder {
    fn method(&self) -> &'static str {
        "recording-1"
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        if let Ok(mut seen) = self.seen.lock() {
            seen.extend(
                input
                    .phrase
                    .notes()
                    .iter()
                    .map(|note| (note.id.0, note.modulation_scale.effective())),
            );
        }
        PsolaRenderer.render(input)
    }
}

impl Fixture {
    /// 3 つの音符 (識別子 1〜3) の場面で、解析のフレームの値とピッチマークをセッションに入れ、`ScaleRecorder` を
    /// レンダラーにする。 解析のフレームはすべて有声 (6000 セント)。 トラックは選ぶ。
    fn recording_fixture(label: &str) -> (Fixture, std::sync::Arc<ScaleRecorder>) {
        let mut fixture = Fixture::vocal_fixture_without_analysis(label);
        let recorder = std::sync::Arc::new(ScaleRecorder {
            seen: Mutex::new(Vec::new()),
        });
        fixture
            .session_mut()
            .set_voice_renderer_for_test(recorder.clone());
        // 10 秒 (480000 フレーム) の音源に、240 フレームごと (2000 個) のすべて有声の解析のフレームの値
        let len = 2000;
        let frames = AnalysisFrames::new(
            RATE,
            240,
            1,
            vec![Some(Cents(6000.0)); len],
            vec![None; len],
            vec![0.5; len],
            vec![-30.0; len],
            vec![FrameClass::Voiced; len],
        )
        .expect("列の長さがそろっている");
        let analysis = fixture.session_mut().insert_analysis_frames(frames.clone());
        let source = fixture.track_at(0).source;
        // ピッチマークの値は、レンダラーが呼ばれるかどうかには関わらない (100 フレームごと)。 版の番号も同じ
        let marks = PitchMarks::new(
            source,
            analysis,
            RATE,
            2,
            (0..4800).map(|i| SourceFrame(i * 100)).collect(),
        )
        .expect("狭義に増えるマーク");
        fixture.session_mut().insert_pitch_marks(marks);
        fixture.install_analysis(
            vec![
                super::vocal_editor::note_a(),
                super::vocal_editor::note_b(),
                super::note_selection::note_c(),
            ],
            Some(frames),
        );
        fixture.click_row(0);
        (fixture, recorder)
    }

    /// レンダリングのジョブが、出したものすべて結果を返すまで描画する。
    fn wait_render_jobs_settled(&mut self) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session().render_jobs_started_for_test()
            != self.session().render_results_received_for_test()
        {
            self.harness.step();
            assert!(
                Instant::now() < deadline,
                "レンダリングのジョブが終わらない"
            );
            std::thread::yield_now();
        }
        self.harness.run();
    }

    /// 記録に `(id, scale)` が現れるまで描画する。
    fn wait_recorded(&mut self, recorder: &ScaleRecorder, id: u64, scale: f64) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !recorder.seen().contains(&(id, scale)) {
            self.harness.step();
            assert!(
                Instant::now() < deadline,
                "レンダラーに音符 {id} の倍率 {scale} が渡らない: {:?}",
                recorder.seen()
            );
            std::thread::yield_now();
        }
    }
}

#[test]
fn dg7_dragging_hands_the_provisional_scale_to_the_renderer() {
    let (mut fixture, recorder) = Fixture::recording_fixture("dg7-play");
    fixture.select_notes_for_scale(&[1], Some(1));
    // 基準を取る前に、動いているジョブの結果がすべて届くまで待つ
    fixture.wait_render_jobs_settled();
    let history = fixture.history();

    // 150% までドラッグする (離さない)。 トランザクションの最中に、倍率 1.5 のジョブがレンダラーに渡る
    let start = fixture.guide_slider_at(100.0);
    let at_150 = fixture.guide_slider_at(150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(at_150);
    fixture.wait_recorded(&recorder, 1, 1.5);
    assert!(fixture.session().in_transaction(), "まだ離していない");
    fixture.wait_render_jobs_settled();
    assert!(fixture.session().in_transaction(), "まだ離していない");
    assert_eq!(fixture.history(), history, "離すまでは履歴が増えない");

    // 続けて 180% まで動かすと、倍率 1.8 のジョブが渡る
    let at_180 = fixture.guide_slider_at(180.0);
    fixture.move_to(at_180);
    fixture.wait_recorded(&recorder, 1, 1.8);
    assert!(fixture.session().in_transaction(), "まだ離していない");
    fixture.wait_render_jobs_settled();

    // 離すと履歴が 1 段増える
    fixture.release_with(at_180, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.modulation_of(1), Some(1.8));
}

// ---- f207: ①-4 の揺れのスライダーの吸い付き ----

#[test]
fn s1_the_guide_modulation_slider_snaps_to_100_and_alt_turns_it_off() {
    let mut fixture = Fixture::guide_scale_fixture("s1-guide");
    fixture.select_notes_for_scale(&[1], Some(1));
    let slider = fixture.guide_slider();
    let center = ((slider.x0 + slider.x1) / 2.0).round();
    let near = |offset: f32| Pos2::new(center + offset, slider.rect.center().y);
    for (offset, is_100) in [(4.0, true), (-4.0, true), (5.0, false), (-5.0, false)] {
        // 150% にしてから押す。 100% は手動値を持たない
        fixture.click_with(fixture.guide_slider_at(150.0), NONE);
        fixture.click_with(near(offset), NONE);
        let scale = fixture.modulation_of(1);
        assert_eq!(scale.is_none(), is_100, "中央から {offset} px: {scale:?}");
        // 範囲の外は、押した位置の値になる (右は 100% より大きく、押す前の 150% でもない。 左は 100% より小さい)
        if !is_100 {
            assert!(
                scale.is_some_and(|scale| if offset > 0.0 {
                    scale > 1.0 && scale != 1.5
                } else {
                    scale < 1.0
                }),
                "中央から {offset} px: {scale:?}"
            );
        }
    }
    for offset in [4.0, -4.0] {
        fixture.click_with(fixture.guide_slider_at(150.0), NONE);
        fixture.hold(ALT);
        fixture.click_with(near(offset), ALT);
        assert!(
            fixture.modulation_of(1).is_some_and(|scale| scale != 1.5),
            "Alt、中央から {offset} px: {:?}",
            fixture.modulation_of(1)
        );
        fixture.hold(NONE);
    }
}

// ---- DG8: 説明の文の折り返しと、見えている部分だけの当たり判定 ----

#[test]
fn dg8_the_description_wraps_at_the_narrowest_side_pane() {
    let mut fixture = Fixture::guide_scale_fixture("dg8-narrow");
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    // 最小の幅では手順の下の文が何行にも折り返すので、①-4 のスライダーの行まで見える高さのウィンドウにする
    fixture.resize_keeping_lower_height(fixture.size + vec2(0.0, 200.0));
    let area = fixture.guide_area();

    // 読み上げの文言は全文
    let description = fixture.guide_rect_must(Role::Label, DESCRIPTION);
    // 描いた文字に省略記号がなく、全文が 2 行以上に折り返されている
    let painted: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == DESCRIPTION => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(painted.len(), 1, "説明の文を描いた文字が 1 つ");
    let galley = &painted[0].galley;
    assert!(galley.rows.len() >= 2, "2 行以上: {}", galley.rows.len());
    for row in &galley.rows {
        assert!(
            !row.text().contains('…'),
            "省略記号がない: {:?}",
            row.text()
        );
    }
    let one_line = galley.rows[0].rect().height();
    assert!(
        description.height() >= 2.0 * one_line - 1e-3,
        "高さ {} は 1 行 {one_line} の 2 倍以上",
        description.height()
    );
    // 文の矩形も、描いた文字も、ガイドの領域の左右の内側
    assert!(
        description.left() >= area.left() + HANDLE_WIDTH + CONTENT_LEFT - 1e-3
            && description.right() <= area.right() - SIDE_PADDING + 1e-3,
        "{description:?} は {area:?} の左右の内側"
    );
    let visual = painted[0].visual_bounding_rect();
    assert!(
        visual.left() >= area.left() && visual.right() <= area.right(),
        "描いた文字 {visual:?} は {area:?} の内側"
    );

    // 最小の幅 (中身の幅 152 px) でも、チェックボックスとスライダーの行がガイドの領域の内側に収まる。 スライダーの幅は
    // 152 − 名前の列 64 − 値の列 48 − 間 6 × 2 = 28 px が下限に満たないので 40 px で、値が動くレールはつまみの半径 8 px を
    // 両端から引いた 24 px
    let checkbox = fixture.guide_rect_must(Role::CheckBox, SNAP);
    let slider = fixture.guide_slider();
    let value = fixture.guide_rect_must(Role::Label, "100%");
    for (what, rect) in [("チェックボックス", checkbox), ("値", value)] {
        assert!(
            area.contains_rect(rect.shrink(1e-3)),
            "{what} {rect:?} は {area:?} の内側"
        );
    }
    assert_close(f64::from(slider.rect.width()), 40.0, "スライダーの幅");
    assert_close(f64::from(slider.x1 - slider.x0), 24.0, "レールの幅");
    assert_close(
        f64::from(slider.rect.left()),
        f64::from(area.left() + HANDLE_WIDTH + CONTENT_LEFT + 64.0 + 6.0),
        "スライダーの左端は、名前の列と間の右",
    );
    // 行は中身の幅を 12 px 超えるが、値の欄の右の空きなので、描いた文字は右の余白 8 px の内側に収まる
    fixture.assert_painted_inside_the_right_padding("100%");
}

#[test]
fn h7_the_largest_modulation_value_stays_inside_the_right_padding() {
    let mut fixture = Fixture::guide_scale_fixture("h7-200");
    let track = fixture.track_id(0);
    fixture
        .session_mut()
        .apply(vox_core::Command::SetNoteScale {
            track,
            kind: NoteScaleKind::Modulation,
            notes: vec![NoteId(1)],
            scale: 2.0,
        });
    fixture.select_notes_for_scale(&[1], Some(1));
    fixture.narrow_side_pane();
    fixture.resize_keeping_lower_height(fixture.size + vec2(0.0, 200.0));
    fixture.assert_painted_inside_the_right_padding("200%");
}

#[test]
fn h7_the_slider_reaches_its_lower_limit_at_a_side_pane_of_212_px() {
    for (width, expected) in [(213.0_f32, 41.0), (212.0, 40.0), (211.0, 40.0)] {
        let mut fixture = Fixture::guide_scale_fixture("h7-limit");
        let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
        fixture.drag(handle, handle + vec2(280.0 - width, 0.0));
        assert_close(
            fixture.app().side_pane_width(),
            f64::from(width),
            "右ペインの幅",
        );
        assert_close(
            f64::from(fixture.guide_slider().rect.width()),
            expected,
            &format!("幅 {width} のスライダーの長さ"),
        );
    }
}

#[test]
fn h7_the_focus_frame_and_the_knob_are_not_clipped_at_the_narrowest_side_pane() {
    for (percent, scale) in [(0, 0.0), (200, 2.0)] {
        let mut fixture = Fixture::guide_scale_fixture("h7-frame");
        let track = fixture.track_id(0);
        fixture
            .session_mut()
            .apply(vox_core::Command::SetNoteScale {
                track,
                kind: NoteScaleKind::Modulation,
                notes: vec![NoteId(1)],
                scale,
            });
        fixture.select_notes_for_scale(&[1], Some(1));
        fixture.narrow_side_pane();
        fixture.resize_keeping_lower_height(fixture.size + vec2(0.0, 200.0));
        let what = format!("揺れ {percent}%");
        fixture.click_knob(Which::GuideModulation);
        fixture.assert_frame_on(Which::GuideModulation, &what);

        let slider = fixture.slider_rect(Which::GuideModulation);
        let clipped = fixture.clipped_shapes();
        let frame_clips: Vec<egui::Rect> = clipped
            .iter()
            .filter_map(|(clip, shape)| match shape {
                Shape::Rect(shape)
                    if shape.stroke == egui::Stroke::new(1.0, egui::Color32::WHITE)
                        && crate::test_shapes::near(shape.rect, slider) =>
                {
                    Some(*clip)
                }
                _ => None,
            })
            .collect();
        assert_eq!(frame_clips.len(), 1, "{what}: 枠が 1 つ");
        assert!(
            frame_clips[0].contains_rect(slider),
            "{what}: 枠 {slider:?} は切り抜き {:?} の内側",
            frame_clips[0]
        );
        crate::test_shapes::assert_knob_not_clipped(
            &clipped,
            fixture.knob_pos(Which::GuideModulation),
            &what,
        );
    }
}

#[test]
fn dg8_a_partly_scrolled_slider_reacts_only_in_the_visible_part() {
    let mut fixture = Fixture::guide_scale_fixture("dg8-partly");
    fixture.select_notes_for_scale(&[1], Some(1));
    // 前提: 低い窓にして、スクロールのない状態のスライダーが、ガイドの下の端でまたがる高さを求める
    let area_top = fixture.guide_area().top();
    let full = fixture.guide_slider().rect;
    let straddle_height = (full.top() + full.bottom()) / 2.0 - area_top;
    fixture.fit_guide_height(straddle_height);
    let area = fixture.guide_area();
    let node = fixture.guide_rect(Role::Slider, MODULATION);
    // ガイドの領域の外に出た半分は、ノードの位置が領域の中心を外れている (guide_nodes は中心が内側のものだけ返す) ので、
    // 読み上げのノードから直接読む
    let node = node.unwrap_or_else(|| {
        fixture
            .harness
            .get_by_role_and_label(Role::Slider, MODULATION)
            .rect()
    });
    assert!(
        node.top() < area.bottom() && node.bottom() > area.bottom(),
        "スライダーは領域の下の端で切れている: {node:?} {area:?}"
    );
    let visible = fixture.guide_slider();
    assert!(
        area.contains_rect(visible.rect.shrink(1e-3)),
        "当たり判定は見える部分だけ: {:?} {area:?}",
        visible.rect
    );

    let history = fixture.history();
    // 隠れた部分を押しても動かさない
    let x = fixture.guide_slider_at(150.0).x;
    let hidden_y = (area.bottom() + node.bottom()) / 2.0;
    fixture.click_with(Pos2::new(x, hidden_y), NONE);
    assert_eq!(fixture.modulation_of(1), None);
    assert_eq!(fixture.history(), history);
    // 見えている部分は効く
    let visible_y = (node.top() + area.bottom()) / 2.0;
    fixture.click_with(Pos2::new(x, visible_y), NONE);
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();
    assert_eq!(fixture.modulation_of(1), None);

    // 右ペインの外 (タイムラインの上) を押しても、変わらない
    let outside = Pos2::new(area.left() - 40.0, visible_y);
    fixture.click_with(outside, NONE);
    assert_eq!(fixture.modulation_of(1), None);
    // 空いた場所を押すと音符の選択が外れるので、選び直す
    fixture.select_notes_for_scale(&[1], Some(1));

    // 縦にスクロールしても、見えている部分だけが効く
    let target = straddle_height - 30.0;
    fixture.fit_guide_height(target);
    fixture.harness.hover_at(area.center());
    fixture.pixels(30.0, NONE);
    let area = fixture.guide_area();
    let node = fixture
        .harness
        .get_by_role_and_label(Role::Slider, MODULATION)
        .rect();
    assert!(
        node.top() < area.bottom() && node.bottom() > area.bottom(),
        "スクロールの後もスライダーは領域の下の端で切れている: {node:?} {area:?}"
    );
    let x = fixture.guide_slider_at(150.0).x;
    let hidden_y = (area.bottom() + node.bottom()) / 2.0;
    fixture.click_with(Pos2::new(x, hidden_y), NONE);
    assert_eq!(fixture.modulation_of(1), None, "スクロールの後の隠れた部分");
    let visible_y = (node.top() + area.bottom()) / 2.0;
    fixture.click_with(Pos2::new(x, visible_y), NONE);
    assert_eq!(
        fixture.modulation_of(1),
        Some(1.5),
        "スクロールの後の見える部分"
    );
    fixture.ctrl_z();

    // 領域をスライダーより低くして最後までスクロールすると、スライダーは上の端で切れる。 上の隠れた部分は押しても変わらない
    fixture.select_notes_for_scale(&[1], Some(1));
    fixture.fit_guide_height(20.0);
    fixture.harness.hover_at(fixture.guide_area().center());
    fixture.pixels(-1000.0, NONE);
    let node = fixture
        .harness
        .get_by_role_and_label(Role::Slider, MODULATION)
        .rect();
    fixture.pixels(node.top() - fixture.guide_area().top() + 10.0, NONE);
    let area = fixture.guide_area();
    let node = fixture
        .harness
        .get_by_role_and_label(Role::Slider, MODULATION)
        .rect();
    assert!(
        node.top() < area.top() && node.bottom() > area.top() && node.bottom() < area.bottom(),
        "スライダーは領域の上の端で切れている: {node:?} {area:?}"
    );
    let x = fixture.guide_slider_at(150.0).x;
    let history = fixture.history();
    let hidden_y = (node.top() + area.top()) / 2.0;
    fixture.click_with(Pos2::new(x, hidden_y), NONE);
    assert_eq!(fixture.modulation_of(1), None, "上の隠れた部分");
    assert_eq!(fixture.history(), history);
    let visible_y = (area.top() + node.bottom()) / 2.0;
    fixture.click_with(Pos2::new(x, visible_y), NONE);
    assert_eq!(fixture.modulation_of(1), Some(1.5), "上の見える部分");
}

// ---- Review Focus 2: ドラッグの途中で別のことが起きる ----

#[test]
fn dg7_switching_to_detail_mid_drag_leaves_no_transaction() {
    // 「詳細」のボタンを押して切り替える: 押しは、その時点の値でドラッグを確定する。 ポインターが
    // 「詳細」のボタン (レールの左) へ動いた分、値は 0% になる
    let mut fixture = Fixture::guide_scale_fixture("dg7-detail");
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    let start = fixture.guide_slider_at(100.0);
    let moved = fixture.guide_slider_at(150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    // タブの文字が大きくなり (#417) 中央はレールの左端より右になったので、ボタンの左寄りを押す
    let tab = fixture.button_rect("詳細").left_center() + vec2(4.0, 0.0);
    assert!(
        tab.x < fixture.guide_slider().x0,
        "「詳細」はレールの左にある"
    );

    let guide_rect = fixture.guide_slider().rect;
    fixture.click_at(tab);
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(0.0));
    assert_eq!(fixture.history(), history + 1);
    // 「詳細」の矩形に替わっている
    assert!(fixture.app().layout().modulation_slider.is_some());
    assert_ne!(fixture.guide_slider().rect, guide_rect);

    // 動かしても、離しても、値を変えず履歴を積まない
    let later = Pos2::new(moved.x + 20.0, moved.y);
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(0.0));
    assert_eq!(fixture.history(), history + 1);

    // ポインターを使わずに「詳細」へ切り替える (読み上げ・キーボードによる押下): 押しがないので、ドラッグは続き、
    // 離すと、離した位置の値で確定して、トランザクションは残らない
    let mut fixture = Fixture::guide_scale_fixture("dg7-detail-keys");
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    let start = fixture.guide_slider_at(100.0);
    let moved = fixture.guide_slider_at(150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    let pressed = fixture.guide_slider();
    let detail = fixture.query_part(Role::Button, "詳細");
    assert!(detail.is_some(), "「詳細」のボタンが表示されている");
    if let Some(detail) = detail {
        detail.click_accesskit();
    }
    fixture.harness.run();
    assert!(fixture.app().layout().modulation_slider.is_some());
    assert_ne!(fixture.guide_slider().rect, pressed.rect, "「詳細」の矩形");
    // 離すまでの動きは、押したスライダーの位置で値になる (「詳細」のスライダーは別の位置にある)
    let later = Pos2::new(
        pressed.x0 + (pressed.x1 - pressed.x0) * 120.0 / 200.0,
        moved.y,
    );
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.2));
    assert_eq!(fixture.history(), history + 1);

    // ガイドに戻すと、「ふらつき」の当たり判定はない
    fixture.show_guide();
    assert!(fixture.app().layout().modulation_slider.is_some());
    assert!(fixture.app().layout().drift_slider.is_none());
}

#[test]
fn dg7_losing_focus_or_replacing_the_document_mid_drag_leaves_no_transaction() {
    // フォーカスを失う: その時点の値で確定する
    let mut fixture = Fixture::guide_scale_fixture("dg7-focus");
    fixture.select_notes_for_scale(&[1], Some(1));
    let history = fixture.history();
    let start = fixture.guide_slider_at(100.0);
    let moved = fixture.guide_slider_at(150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.modulation_of(1), Some(1.5));
    assert_eq!(fixture.history(), history + 1);

    // ドキュメントの差し替え: 確認の後の新しいドキュメントは変えない
    let mut fixture = Fixture::guide_scale_fixture("dg7-replace");
    fixture.select_notes_for_scale(&[1], Some(1));
    let start = fixture.guide_slider_at(100.0);
    let moved = fixture.guide_slider_at(150.0);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    fixture.replace_by_opening_a_project("cover.wav");
    assert!(!fixture.session().in_transaction());
    let history = fixture.history();
    // 押したまま動かしても、離しても、新しいドキュメントを変えない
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
