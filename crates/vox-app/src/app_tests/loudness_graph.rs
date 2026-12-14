//! f069 (声の大きさのグラフの欄) の画面のテスト (feature doc の `### 縦の分け方`・`### 欄の見た目`・`### 欄の入力`、
//! 検証項目 G2〜G5・G10・G12〜G15 と、実装計画の Review Focus 1〜3・5)。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音)。 この場面の下段の中身 (見出しの行の下から下段の下端まで) は高さ 324.5 px で、欄を出しているときは
//! 上の 267.5 px が音符の領域、下の 57 px が欄 (下端が中身の下端)。 位置は右の領域の左上から測った px で書く。
//! - 音符 A (識別子 1): x 100〜200、本体の y 33.5〜49.5。 信頼度 0.5
//! - 音符 B (識別子 2): x 300〜350、本体の y 14.5〜30.5。 信頼度 0.49
//! - 欄にはみ出す音符 (識別子 1): x 100〜200、中心 4810.526 セント = 音符の領域の下端 (y 267.5)、本体の y 259.5〜275.5

use egui::Key;
use egui::Rect;
use egui::accesskit::Toggled;

use super::note_selection::{at, ids};
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::vocal_editor::{
    near, note, note_a, note_b, note_fill, note_rects, rect_near, weak_note_fill,
};
use super::*;

const LABEL: &str = "声の大きさ";
/// 欄の背景 (`#0E1014`)。
const GRAPH_BACKGROUND: Color32 = Color32::from_rgb(0x0E, 0x10, 0x14);
/// 目盛りの C の段の境の線 (`#5A6274`) と、右の領域の C の段の境の線 (`#3A4050`)、C 以外の段の境の線 (`#1E2129`)。
const KEY_LINE_C: Color32 = Color32::from_rgb(0x5A, 0x62, 0x74);
const ROW_LINE_C: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const ROW_LINE: Color32 = Color32::from_rgb(0x1E, 0x21, 0x29);
const KEY_TEXT: Color32 = Color32::from_rgb(0xD5, 0xD9, 0xE3);
const KEY_WHITE: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const KEY_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const ROW_WHITE: Color32 = Color32::from_rgb(0x19, 0x1C, 0x22);
const ROW_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const CURVE: Color32 = Color32::from_rgb(0xFF, 0xE2, 0xC2);
const HATCH: Color32 = Color32::from_rgb(0x6B, 0x72, 0x85);
const BAND_OUTLINE: Color32 = Color32::from_rgb(0x4A, 0x50, 0x62);
const PLAYHEAD: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 帯 (f056。 Task 2 でなくなる) の色 (`#FF9F45` の不透明度 77)。
fn band_color() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 77)
}

/// 欄にはみ出す音符の中心 (セント)。 縦の表示位置 880 px、19 px/半音で、音符の領域の下端 (y 267.5) になる値
/// ((10850 − 4810.526315789473) ÷ 100 × 19 − 880 = 267.5)。
const STRADDLING_CENTER: f64 = 4810.526315789473;

impl Fixture {
    /// 「表示」>「声の大きさ」を、画面の操作を通さずに隠して、落ち着くまで描く。
    pub(super) fn hide_loudness_graph(&mut self) {
        self.set_show_loudness(false);
    }

    fn set_show_loudness(&mut self, show: bool) {
        self.harness.state_mut().vocal_editor_mut().show_loudness = show;
        self.harness.run();
    }

    /// 下段の中身 (見出しの行の下から下段の下端まで。 左の列と右の領域)。
    fn lower_content(&self) -> Rect {
        let layout = self.app().layout();
        let tabs = must(layout.lower_tabs, "lower_tabs");
        let lower = must(layout.lower, "lower");
        Rect::from_min_max(
            Pos2::new(lower.left(), tabs.bottom()),
            Pos2::new(lower.right(), lower.bottom()),
        )
    }

    fn graph(&self) -> Rect {
        must(self.app().layout().loudness_graph, "loudness_graph")
    }

    fn graph_keys(&self) -> Rect {
        must(
            self.app().layout().loudness_graph_keys,
            "loudness_graph_keys",
        )
    }

    /// 欄の中の位置。 右の領域の左端から `x`、欄の上端から `y`。
    fn graph_pos(&self, x: f32, y: f32) -> Pos2 {
        let graph = self.graph();
        Pos2::new(graph.left() + x, graph.top() + y)
    }

    /// 描いた図形と、それを描いた painter の切る範囲。 描いた順。
    fn clipped_shapes(&self) -> Vec<(Rect, Shape)> {
        fn collect(shape: &Shape, clip: Rect, out: &mut Vec<(Rect, Shape)>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|inner| collect(inner, clip, out)),
                other => out.push((clip, other.clone())),
            }
        }
        let mut out = Vec::new();
        for clipped in &self.harness.output().shapes {
            collect(&clipped.shape, clipped.clip_rect, &mut out);
        }
        out
    }

    /// 修飾キーなしの S を押して離す。 続けて押しても、前の押下が残らない (egui は、離されていないキーの押下を無視する)。
    fn tap_s(&mut self) {
        self.press_key_in_one_frame(NONE, Key::S);
        self.frame_with(vec![Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: NONE,
        }]);
        self.harness.run();
    }

    /// 修飾キーなしの右クリック (押して離す)。 落ち着くまで描く。
    fn secondary_click(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
        self.harness.run();
    }

    /// 白い 1 px の縦線 (再生位置) の `(x, 上端 y, 下端 y)`。 描いた順。
    fn playhead_segments(&self) -> Vec<(f32, f32, f32)> {
        self.segments()
            .into_iter()
            .filter(|(points, stroke)| {
                stroke.color == PLAYHEAD && stroke.width == 1.0 && points[0].x == points[1].x
            })
            .map(|(points, _)| {
                (
                    points[0].x,
                    points[0].y.min(points[1].y),
                    points[0].y.max(points[1].y),
                )
            })
            .collect()
    }

    /// 色 `color`、太さ 1 px の水平線のうち、y が `y`、x の範囲が `left`〜`right` のものがあるか。
    fn has_line_at(&self, color: Color32, y: f32, left: f32, right: f32) -> bool {
        self.segments().iter().any(|(points, stroke)| {
            stroke.color == color
                && stroke.width == 1.0
                && near(points[0].y, y)
                && near(points[1].y, y)
                && near(points[0].x.min(points[1].x), left)
                && near(points[0].x.max(points[1].x), right)
        })
    }

    /// 塗りが `fill` で、位置が `rect` の四角があるか。
    fn has_filled_rect(&self, fill: Color32, rect: Rect) -> bool {
        self.rect_shapes()
            .iter()
            .any(|shape| shape.fill == fill && rect_near(shape.rect, rect))
    }

    /// 「表示」>「声の大きさ」のチェックの状態。 見た後にメニューを閉じる。
    fn loudness_item_checked(&mut self) -> Option<Toggled> {
        self.open_menu(&["表示"]);
        let checked = self.menu_checked(LABEL);
        self.click_menu("表示");
        assert_eq!(self.menu_count(), 1, "メニューを閉じた (メニューバーだけ)");
        checked
    }

    fn show_loudness(&self) -> bool {
        self.app().vocal_editor().show_loudness
    }

    /// ウィンドウの高さを変えて、下段の中身の高さを `target` にする。 列が 240 px 未満のときは、上段と下段が半分ずつになる
    /// (下段の高さ = 列の高さ ÷ 2。 中身は下段から見出しの行の 28 px を引いたもの) ので、窓の高さの変化の 2 倍だけ動かす。
    #[track_caller]
    fn resize_lower_content_to(&mut self, target: f32) {
        // 列が 240 px 未満の半分ずつの状態にしてから、残りの差を詰める
        self.size.y = 300.0;
        self.harness.set_size(self.size);
        self.harness.run();
        for _ in 0..4 {
            let height = self.lower_content().height();
            if (height - target).abs() < 1e-3 {
                break;
            }
            self.size.y += (target - height) * 2.0;
            self.harness.set_size(self.size);
            self.harness.run();
        }
        assert_close(
            f64::from(self.lower_content().height()),
            f64::from(target),
            "下段の中身の高さ",
        );
    }

    /// 縦の拡大率 (px/半音) を、拡大・縮小で `target` にする (下限・上限で止まる)。 今の値と同じなら何もしない。
    #[track_caller]
    fn zoom_vocal_to(&mut self, target: f64) {
        let current = self.app().vocal_editor().axis.px_per_semitone();
        if (current - target).abs() > 1e-9 {
            let notches = if target < current { 12 } else { -12 };
            self.harness
                .state_mut()
                .vocal_editor_mut()
                .axis
                .zoom_by_notches_at(0.0, notches);
            self.harness.run();
        }
        assert_close(
            self.app().vocal_editor().axis.px_per_semitone(),
            target,
            "縦の拡大率",
        );
    }

    /// 縦の表示位置・縦の拡大率・横の表示位置・横の拡大率。
    fn views(&self) -> (f64, f64, f64, f64) {
        let axis = &self.app().vocal_editor().axis;
        let viewport = self.app().viewport();
        (
            axis.scroll_px(),
            axis.px_per_semitone(),
            viewport.start_sec.0,
            viewport.pixels_per_second,
        )
    }

    /// 欄にはみ出す音符 (識別子 1) と音符 B を解析結果にする。
    fn straddling_fixture(label: &str) -> Fixture {
        let mut fixture = Fixture::vocal_fixture(label);
        fixture.install_analysis(
            vec![note(1, 48000, 48000, STRADDLING_CENTER, 1.0), note_b()],
            Some(vocal_frames()),
        );
        fixture
    }
}

#[track_caller]
fn assert_views_near(actual: (f64, f64, f64, f64), expected: (f64, f64, f64, f64), what: &str) {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    assert!(
        close(actual.0, expected.0)
            && close(actual.1, expected.1)
            && close(actual.2, expected.2)
            && close(actual.3, expected.3),
        "{what}: {actual:?} は {expected:?} のはず"
    );
}

/// 共通の場面の解析のフレーム。
fn vocal_frames() -> vox_core::AnalysisFrames {
    super::vocal_editor::frames_with_loudness(|_| -30.0)
}

// ---- G2: 欄の位置と高さ ----

#[test]
fn g2_the_graph_sits_at_the_bottom_and_is_57px_tall() {
    let mut fixture = Fixture::vocal_fixture("g2");
    let content = fixture.lower_content();
    assert_close(f64::from(content.height()), 324.5, "中身の高さ");
    let area = fixture.vocal_area();
    let expected = Rect::from_min_max(
        Pos2::new(area.left(), content.bottom() - 57.0),
        Pos2::new(area.right(), content.bottom()),
    );
    // 縦の拡大率の下限・既定・上限でも、欄の矩形が同じ
    for per_semitone in [19.0, 8.0, 48.0] {
        fixture.zoom_vocal_to(per_semitone);
        let graph = fixture.graph();
        assert!(
            rect_near(graph, expected),
            "{per_semitone} px/半音: {graph:?} は {expected:?} のはず"
        );
        assert!(near(graph.height(), 57.0), "高さ {}", graph.height());
        assert!(near(graph.bottom(), content.bottom()), "下端が中身の下端");
        // 左の列の部分は、同じ高さ・位置で、右の領域の左へつながる
        let keys = fixture.graph_keys();
        assert!(near(keys.top(), graph.top()) && near(keys.bottom(), graph.bottom()));
        assert!(near(keys.left(), content.left()) && near(keys.right(), area.left()));
    }
}

// ---- G3: 音符の領域の高さ ----

#[test]
fn g3_showing_the_graph_takes_57px_from_the_note_area() {
    let mut fixture = Fixture::vocal_fixture("g3");
    let top_cents = |fixture: &Fixture| fixture.app().vocal_editor().axis.y_to_cents(0.0).0;
    // 縦の表示位置 880 px の上端の音高 = 10850 − 880 ÷ 19 × 100
    let expected_top = 6218.421052631579;
    assert!((top_cents(&fixture) - expected_top).abs() < 1e-6);
    let content = fixture.lower_content();
    assert!(near(fixture.vocal_area().height(), 267.5), "出している");
    assert_close(
        fixture.app().vocal_editor().axis.view_height(),
        267.5,
        "縦軸の表示の高さ",
    );
    assert!(near(fixture.vocal_area().top(), content.top()));

    fixture.hide_loudness_graph();
    assert!(near(fixture.vocal_area().height(), 324.5), "隠す");
    assert_close(
        fixture.app().vocal_editor().axis.view_height(),
        324.5,
        "隠したときの縦軸の表示の高さ",
    );
    assert!(fixture.app().layout().loudness_graph.is_none());
    assert!(fixture.app().layout().loudness_graph_keys.is_none());
    assert!(
        (top_cents(&fixture) - expected_top).abs() < 1e-6,
        "隠しても上端の音高は同じ"
    );

    fixture.set_show_loudness(true);
    assert!(near(fixture.vocal_area().height(), 267.5), "出し直す");
    assert_close(
        fixture.app().vocal_editor().axis.view_height(),
        267.5,
        "出し直したときの縦軸の表示の高さ",
    );
    assert!(
        (top_cents(&fixture) - expected_top).abs() < 1e-6,
        "出し直しても上端の音高は同じ"
    );
}

#[test]
fn g3_recentering_puts_the_median_at_the_middle_of_the_note_area() {
    let mut fixture = Fixture::vocal_fixture("g3-center");
    // 中央値 6050 セント (音符 A 6000 と B 6100 の平均) を、音符の領域 (高さ 267.5) の中央 133.75 に置く。
    // A (6000) は 133.75 + 9.5 = 143.25、B (6100) は 133.75 − 9.5 = 124.25
    fixture
        .harness
        .state_mut()
        .vocal_editor_mut()
        .request_recenter();
    fixture.harness.run();
    let area = fixture.vocal_area();
    let a = note_rects(&fixture, note_fill());
    let b = note_rects(&fixture, weak_note_fill());
    assert_eq!((a.len(), b.len()), (1, 1));
    assert!(
        near(a[0].rect.center().y - area.top(), 143.25),
        "A の中心 y {}",
        a[0].rect.center().y - area.top()
    );
    assert!(
        near(b[0].rect.center().y - area.top(), 124.25),
        "B の中心 y {}",
        b[0].rect.center().y - area.top()
    );
}

// ---- G4: 音符の領域のものを欄に描かない ----

#[test]
fn g4_nothing_of_the_note_area_is_drawn_in_the_graph() {
    let fixture = Fixture::straddling_fixture("g4");
    let area = fixture.vocal_area();
    let keys = fixture
        .app()
        .layout()
        .vocal_editor_keys
        .unwrap_or(Rect::NOTHING);
    let graph = fixture.graph();
    let graph_keys = fixture.graph_keys();
    let shapes = fixture.clipped_shapes();

    // 音符の領域の図形 (段の背景・目盛り・音符・カーブ・無声区間の帯・帯) は、切る範囲が音符の領域か左の列 (欄を除く)
    let in_note_area = |clip: Rect, region: Rect| {
        clip.top() >= region.top() - 1e-3
            && clip.bottom() <= region.bottom() + 1e-3
            && clip.left() >= region.left() - 1e-3
            && clip.right() <= region.right() + 1e-3
    };
    let mut checked = 0;
    for (clip, shape) in &shapes {
        let (region, belongs) = match shape {
            // 段の背景 (黒鍵の段の色は、ウィンドウの背景の色と同じなので、x の範囲で区別する)
            Shape::Rect(rect) => (
                area,
                ([ROW_WHITE, ROW_BLACK].contains(&rect.fill)
                    && near(rect.rect.left(), area.left())
                    && near(rect.rect.right(), area.right()))
                    || [note_fill(), weak_note_fill()].contains(&rect.fill)
                    || rect.stroke.color == BAND_OUTLINE,
            ),
            Shape::Path(path) => (
                area,
                path.stroke.color == egui::epaint::ColorMode::Solid(CURVE),
            ),
            Shape::LineSegment { stroke, .. } => (area, stroke.color == HATCH),
            Shape::Mesh(mesh) => (
                area,
                mesh.vertices
                    .iter()
                    .all(|vertex| vertex.color == band_color()),
            ),
            _ => (area, false),
        };
        if belongs {
            checked += 1;
            assert!(
                in_note_area(*clip, region),
                "{shape:?} の切る範囲 {clip:?} は音符の領域 {area:?} の中"
            );
        }
    }
    assert!(checked > 20, "音符の領域の図形を確かめた: {checked}");
    // 左の列の目盛り (段の塗り・音名) の切る範囲は、左の列の上の部分
    for (clip, shape) in &shapes {
        let belongs = match shape {
            Shape::Rect(rect) => {
                [KEY_WHITE, KEY_BLACK].contains(&rect.fill)
                    && near(rect.rect.left(), keys.left())
                    && near(rect.rect.right(), keys.right())
            }
            Shape::Text(text) => {
                text.galley.text().starts_with('C') && text.galley.text().len() == 2
            }
            _ => false,
        };
        if belongs {
            assert!(
                in_note_area(*clip, keys),
                "{shape:?} の切る範囲 {clip:?} は左の列の上の部分 {keys:?} の中"
            );
        }
    }

    // 欄の矩形と重なる図形は、背景・欄の背景・欄の線・「音量」・再生位置だけ
    for (clip, shape) in &shapes {
        let bounds = match shape {
            Shape::Rect(rect) => rect.rect,
            Shape::Text(text) => text.visual_bounding_rect(),
            Shape::LineSegment { points, .. } => Rect::from_two_pos(points[0], points[1]),
            Shape::Path(path) => Rect::from_points(&path.points),
            Shape::Mesh(mesh) => mesh.calc_bounds(),
            _ => continue,
        };
        let visible = bounds.intersect(*clip);
        let touches = |region: Rect| {
            let overlap = visible.intersect(region);
            overlap.width() > 1e-3 && overlap.height() > 1e-3
        };
        if !touches(graph) && !touches(graph_keys) {
            continue;
        }
        let allowed = match shape {
            // 欄を覆う背景 (中身の背景と欄の背景)
            Shape::Rect(rect) => {
                rect.fill == GRAPH_BACKGROUND
                    || rect.rect.contains_rect(graph)
                    || rect.rect.contains_rect(graph_keys)
            }
            Shape::Text(text) => text.galley.text() == "音量",
            Shape::LineSegment { points, stroke } => {
                // 欄の上端の線 (1 px) と再生位置
                (stroke.width == 1.0 && stroke.color == PLAYHEAD && points[0].x == points[1].x)
                    || (stroke.width == 1.0
                        && [ROW_LINE_C, KEY_LINE_C].contains(&stroke.color)
                        && near(points[0].y, graph.top() + 0.5))
            }
            _ => false,
        };
        assert!(allowed, "欄に重なる図形 {shape:?} (切る範囲 {clip:?})");
    }

    // 本体の一部が欄に入る音符 (本体は y 259.5〜275.5) は、音符の領域の下端で切れる
    let bodies = note_rects(&fixture, note_fill());
    assert_eq!(bodies.len(), 1);
    assert!(
        near(bodies[0].rect.bottom(), area.top() + 275.5),
        "本体は欄に入る"
    );
    let body_clip = shapes
        .iter()
        .find_map(|(clip, shape)| match shape {
            Shape::Rect(rect) if rect.fill == note_fill() => Some(*clip),
            _ => None,
        })
        .unwrap_or(Rect::NOTHING);
    assert!(
        near(body_clip.bottom(), area.bottom()),
        "本体の切る範囲の下端 {}",
        body_clip.bottom()
    );
}

#[test]
fn g4_the_unvoiced_band_sits_4px_above_the_graph() {
    let mut fixture = Fixture::vocal_fixture("g4-band");
    let outline_bottoms = |fixture: &Fixture| -> Vec<f32> {
        fixture
            .rect_shapes()
            .iter()
            .filter(|shape| shape.stroke.color == BAND_OUTLINE)
            .map(|shape| shape.rect.bottom())
            .collect()
    };
    // 出しているとき: 欄の上端 (中身の下端 − 57) の 4 px 上。 無声区間は 2 つ
    let content = fixture.lower_content();
    let bottoms = outline_bottoms(&fixture);
    assert_eq!(bottoms.len(), 2, "{bottoms:?}");
    for bottom in &bottoms {
        assert!(
            near(*bottom, content.bottom() - 57.0 - 4.0),
            "出しているときの下端 {bottom}"
        );
    }
    // 隠したとき: 中身の下端の 4 px 上
    fixture.hide_loudness_graph();
    let bottoms = outline_bottoms(&fixture);
    assert_eq!(bottoms.len(), 2, "{bottoms:?}");
    for bottom in &bottoms {
        assert!(
            near(*bottom, content.bottom() - 4.0),
            "隠したときの下端 {bottom}"
        );
    }
}

// ---- G5: 中身が 57 px に満たないとき ----

#[test]
fn g5_a_short_content_gives_the_whole_height_to_the_graph() {
    // (中身の高さ, 音符の領域の高さ, 欄の高さ)
    for (content_height, area_height, graph_height) in
        [(56.0, 0.0, 56.0), (57.0, 0.0, 57.0), (58.0, 1.0, 57.0)]
    {
        let mut fixture = Fixture::vocal_fixture("g5");
        fixture.resize_lower_content_to(content_height);
        let content = fixture.lower_content();
        let area = fixture.vocal_area();
        let graph = fixture.graph();
        assert!(
            near(area.height(), area_height),
            "中身 {content_height}: 音符の領域の高さ {}",
            area.height()
        );
        assert!(
            near(graph.height(), graph_height),
            "中身 {content_height}: 欄の高さ {}",
            graph.height()
        );
        // 欄は中身の中に収まる
        assert!(near(graph.bottom(), content.bottom()));
        assert!(
            graph.top() >= content.top() - 1e-3,
            "欄の上端 {} は中身の上端 {} 以下にならない",
            graph.top(),
            content.top()
        );
        assert!(near(area.top(), content.top()) && near(area.bottom(), graph.top()));
        assert_close(
            fixture.app().vocal_editor().axis.view_height(),
            f64::from(area_height),
            "縦軸の表示の高さ",
        );
        // 描いた図形が、中身の外に出ない
        for (clip, shape) in fixture.clipped_shapes() {
            if matches!(&shape, Shape::Text(text) if text.galley.text() == "音量") {
                assert!(
                    clip.bottom() <= content.bottom() + 1e-3 && clip.top() >= content.top() - 1e-3,
                    "「音量」の切る範囲 {clip:?} は中身 {content:?} の中"
                );
            }
        }
        // 数値が壊れていない (NaN を含む図形がない)
        for (_, shape) in fixture.clipped_shapes() {
            if let Shape::Rect(rect) = &shape {
                assert!(
                    rect.rect.min.is_finite() && rect.rect.max.is_finite(),
                    "{shape:?}"
                );
            }
        }
    }
}

// ---- G10: 欄の見た目 ----

#[test]
fn g10_the_graph_has_its_label_line_and_background() {
    let mut fixture = Fixture::vocal_fixture("g10");
    let graph = fixture.graph();
    let keys = fixture.graph_keys();
    // 背景が、左の列の部分と右の領域の部分の両方に塗られる
    assert!(
        fixture.has_filled_rect(GRAPH_BACKGROUND, graph),
        "右の領域の背景"
    );
    assert!(
        fixture.has_filled_rect(GRAPH_BACKGROUND, keys),
        "左の列の背景"
    );
    // 上端の 1 px の線 (y = 欄の上端 + 0.5)。 右は C の段の境の線の色、左は目盛りの C の段の境の線の色
    assert!(
        fixture.has_line_at(ROW_LINE_C, graph.top() + 0.5, graph.left(), graph.right()),
        "右の領域の線は #3A4050"
    );
    assert!(
        fixture.has_line_at(KEY_LINE_C, keys.top() + 0.5, keys.left(), keys.right()),
        "左の列の線は #5A6274"
    );
    assert!(
        !fixture.has_line_at(ROW_LINE, graph.top() + 0.5, graph.left(), graph.right()),
        "C 以外の段の境の線の色ではない"
    );
    // 「音量」: 10 px、目盛りの音名と同じ色、左の列の右端から 6 px 内側に右寄せ、文字の上端は欄の上端 + 1 + 2 px
    assert_eq!(fixture.painted_texts_in(keys), ["音量"]);
    let text = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == "音量" => Some(text),
        _ => None,
    });
    assert!(text.is_some(), "「音量」が描かれている");
    if let Some(text) = text {
        let section = &text.galley.job.sections[0];
        assert_eq!(section.format.font_id.size, 10.0);
        assert_eq!(section.format.color, KEY_TEXT);
        assert!(near(text.pos.x + text.galley.size().x, keys.right() - 6.0));
        assert!(
            near(text.pos.y, graph.top() + 3.0),
            "文字の上端 {}",
            text.pos.y
        );
    }

    // トラック一覧を隠して左の列の幅を 0 にすると、「音量」がなく、左の列の部分もない
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().layout().loudness_graph_keys, None);
    assert!(
        fixture.painted_texts().iter().all(|text| text != "音量"),
        "{:?}",
        fixture.painted_texts()
    );
    // 右の領域の欄は残る
    let graph = fixture.graph();
    assert!(fixture.has_filled_rect(GRAPH_BACKGROUND, graph));
    assert!(fixture.has_line_at(ROW_LINE_C, graph.top() + 0.5, graph.left(), graph.right()));
}

// ---- G12: 再生位置の線 ----

#[test]
fn g12_the_playhead_runs_down_to_the_bottom_of_the_graph() {
    let mut fixture = Fixture::vocal_fixture("g12");
    // 再生位置 0 秒 = 右の領域の左端。 音符の領域の上端から欄の下端 (中身の下端) まで、切れ目なくつながる
    let check = |fixture: &Fixture, what: &str| {
        let content = fixture.lower_content();
        let x = fixture.vocal_area().left();
        let mut segments: Vec<(f32, f32)> = fixture
            .playhead_segments()
            .into_iter()
            .filter(|(segment_x, top, _)| near(*segment_x, x) && *top >= content.top() - 1e-3)
            .map(|(_, top, bottom)| (top, bottom))
            .filter(|(_, bottom)| *bottom <= content.bottom() + 1e-3)
            .collect();
        segments.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(!segments.is_empty(), "{what}: 再生位置の線がある");
        assert!(
            near(segments[0].0, content.top()),
            "{what}: 上端 {segments:?}"
        );
        let bottom = segments
            .iter()
            .map(|segment| segment.1)
            .fold(f32::MIN, f32::max);
        assert!(near(bottom, content.bottom()), "{what}: 下端 {segments:?}");
        for pair in segments.windows(2) {
            assert!(
                pair[1].0 <= pair[0].1 + 1e-3,
                "{what}: 切れ目がある {segments:?}"
            );
        }
    };
    check(&fixture, "出している");
    // 欄を隠すと、中身の上端から下端まで引かれる
    fixture.hide_loudness_graph();
    check(&fixture, "隠した");
    fixture.set_show_loudness(true);
    check(&fixture, "出し直した");
}

// ---- G13: 欄の押下は何も起こさない ----

/// 欄の中の位置の一覧。 欄の上端ちょうど、欄の中、左の列の「音量」の上。
fn presses_in_graph(fixture: &Fixture) -> Vec<(&'static str, Pos2)> {
    vec![
        ("欄の上端ちょうど", fixture.graph_pos(150.0, 0.0)),
        ("欄の中", fixture.graph_pos(150.0, 20.0)),
        ("欄の中 (音符のない x)", fixture.graph_pos(500.0, 30.0)),
        ("「音量」の上", fixture.graph_keys().center()),
    ]
}

/// 音符 A を選んで、そのときの (選択、ドキュメント、Undo の段の数) を返す。
fn select_a(
    fixture: &mut Fixture,
) -> (
    std::collections::BTreeSet<vox_core::NoteId>,
    Arc<vox_core::Document>,
    usize,
) {
    let inside = at(fixture, 150.0, 41.5);
    fixture.click_with(inside, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    (
        fixture.selected_note_ids(),
        Arc::clone(fixture.session().document()),
        fixture.history(),
    )
}

#[track_caller]
fn assert_untouched(
    fixture: &Fixture,
    before: &(
        std::collections::BTreeSet<vox_core::NoteId>,
        Arc<vox_core::Document>,
        usize,
    ),
    what: &str,
) {
    assert_eq!(fixture.selected_note_ids(), before.0, "{what}: 選択");
    assert!(
        Arc::ptr_eq(fixture.session().document(), &before.1),
        "{what}: ドキュメント"
    );
    assert_eq!(fixture.history(), before.2, "{what}: Undo の段の数");
    assert!(
        !egui::Popup::is_any_open(&fixture.harness.ctx),
        "{what}: 音符のメニューが開かない"
    );
    assert_ne!(
        fixture.harness.output().platform_output.cursor_icon,
        egui::CursorIcon::Crosshair,
        "{what}: 十字のポインターでない"
    );
}

#[test]
fn g13_presses_in_the_graph_do_nothing() {
    let mut fixture = Fixture::vocal_fixture("g13");
    let before = select_a(&mut fixture);
    for (name, pos) in presses_in_graph(&fixture) {
        // クリック・Ctrl クリック・Shift クリック
        for modifiers in [NONE, CTRL, SHIFT] {
            fixture.click_with(pos, modifiers);
            assert_untouched(
                &fixture,
                &before,
                &format!("{name} のクリック {modifiers:?}"),
            );
        }
        // ドラッグ (欄の中で動かす。 音符の領域の A の x の上へも動かす)
        let to_note = at(&fixture, 150.0, 41.5);
        for to in [pos + egui::vec2(60.0, 10.0), to_note] {
            fixture.press_with(pos, NONE);
            fixture.move_to(to);
            fixture.release_with(to, NONE);
            fixture.harness.run();
            assert_untouched(&fixture, &before, &format!("{name} のドラッグ"));
        }
        // 右クリック
        fixture.secondary_click(pos);
        assert_untouched(&fixture, &before, &format!("{name} の右クリック"));
        // S
        fixture.hover(pos);
        fixture.tap_s();
        assert_untouched(&fixture, &before, &format!("{name} の S"));
    }
}

#[test]
fn g13_presses_in_the_graph_do_not_draw_a_curve() {
    let mut fixture = Fixture::straddling_fixture("g13-draw");
    fixture.show_detail();
    fixture.harness.state_mut().vocal_editor_mut().draw_curve = true;
    fixture.harness.run();
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    // 本体 (y 259.5〜275.5) の欄にはみ出す部分 (欄の上端 267.5 の下) と、欄の上端ちょうどを、右へなぞる
    for y in [267.5, 270.0] {
        let from = at(&fixture, 160.0, y);
        let to = at(&fixture, 190.0, y);
        fixture.hover(from);
        assert_ne!(
            fixture.harness.output().platform_output.cursor_icon,
            egui::CursorIcon::Crosshair,
            "y {y}: 十字のポインターでない"
        );
        fixture.drag_through(&[from, to]);
        assert_eq!(fixture.history(), history, "y {y}: 描かない");
        assert!(
            Arc::ptr_eq(fixture.session().document(), &document),
            "y {y}"
        );
    }
    // 1 px 上 (音符の領域の中) では十字のポインターで、同じなぞり方が描く (確かめる操作が空振りでないことの確認)
    let from = at(&fixture, 160.0, 266.5);
    let to = at(&fixture, 190.0, 266.5);
    fixture.hover(from);
    assert_eq!(
        fixture.harness.output().platform_output.cursor_icon,
        egui::CursorIcon::Crosshair,
        "1 px 上は十字のポインター"
    );
    fixture.drag_through(&[from, to]);
    assert_eq!(fixture.history(), history + 1, "1 px 上は描く");
}

#[test]
fn g13_a_press_on_the_part_of_a_body_in_the_graph_does_not_select_it() {
    let mut fixture = Fixture::straddling_fixture("g13-body");
    // 本体は y 259.5〜275.5。 欄の上端は y 267.5
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    for y in [267.5, 268.0, 275.0] {
        let pos = at(&fixture, 150.0, y);
        fixture.click_with(pos, NONE);
        assert_eq!(fixture.selected_note_ids(), ids(&[]), "y {y}: 選ばれない");
    }
    // 欄の上端の 1 px 上 (音符の領域) の同じ x の押下は、その音符を選ぶ
    let pos = at(&fixture, 150.0, 266.5);
    fixture.click_with(pos, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "1 px 上は選ぶ");
    // 欄の中の Ctrl クリックと右クリックでは、選択も音符のメニューも変わらない
    let in_graph = at(&fixture, 150.0, 268.0);
    fixture.click_with(in_graph, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    fixture.secondary_click(in_graph);
    assert!(!egui::Popup::is_any_open(&fixture.harness.ctx));
    // 1 px 上の右クリックは、音符のメニューを開く
    let above = at(&fixture, 150.0, 266.5);
    fixture.secondary_click(above);
    assert!(egui::Popup::is_any_open(&fixture.harness.ctx));
}

#[test]
fn g13_s_on_the_part_of_a_body_in_the_graph_does_nothing() {
    let mut fixture = Fixture::straddling_fixture("g13-split");
    let document = Arc::clone(fixture.session().document());
    // x 150 = 1.5 秒 = 72000 = 240 の 300 倍 (分割の境にできる)。 本体の欄の中の部分では何も起きない
    fixture.hover(at(&fixture, 150.0, 268.0));
    fixture.tap_s();
    assert!(Arc::ptr_eq(fixture.session().document(), &document));
    // 1 px 上の同じ x では分割する (確かめる操作が空振りでないことの確認)
    fixture.hover(at(&fixture, 150.0, 266.5));
    fixture.tap_s();
    assert!(
        !Arc::ptr_eq(fixture.session().document(), &document),
        "1 px 上は分割する"
    );
}

// ---- G14: 欄の上のホイール ----

/// 音符の領域の上の Ctrl+ホイールで、横に 2 段拡大する。
fn zoom_horizontally(fixture: &mut Fixture) {
    let pos = at(fixture, 100.0, 100.0);
    fixture.hover(pos);
    fixture.lines(-1.0, CTRL);
    fixture.lines(-1.0, CTRL);
}

#[test]
fn g14_the_wheel_over_the_graph_scrolls_like_the_content() {
    // (修飾キー, ホイールの向き (手前が正), 欄の上の同じ操作が音符の領域の上と同じになるか)
    // Alt の縦の拡大・縮小は、ポインターの y の音高を保つので、y が違えば縦の表示位置は変わる (拡大率は同じ)
    let cases: [(&str, Modifiers, f32); 4] = [
        ("修飾キーなし", NONE, 1.0),
        ("Shift", SHIFT, 1.0),
        ("Ctrl", CTRL, -1.0),
        ("Alt", ALT, -1.0),
    ];
    for (name, modifiers, toward_user) in cases {
        let mut in_note_area = Fixture::vocal_fixture("g14-note");
        // 横のスクロールは、横に拡大して表示の外に余りがあるときだけ動く
        if modifiers == SHIFT {
            zoom_horizontally(&mut in_note_area);
        }
        let before = in_note_area.views();
        let pos = at(&in_note_area, 300.0, 100.0);
        in_note_area.hover(pos);
        in_note_area.lines(toward_user, modifiers);
        let note_views = in_note_area.views();

        let mut in_graph = Fixture::vocal_fixture("g14-graph");
        if modifiers == SHIFT {
            zoom_horizontally(&mut in_graph);
        }
        let graph_before = in_graph.app().layout().loudness_graph;
        assert_eq!(in_graph.views(), before);
        let pos = in_graph.graph_pos(300.0, 28.5);
        in_graph.hover(pos);
        in_graph.lines(toward_user, modifiers);
        let graph_views = in_graph.views();

        assert_ne!(graph_views, before, "{name}: 欄の上でも動く");
        if modifiers == ALT {
            // 縦の表示位置は、ポインターの y による: y 100 (音符の領域) → 1125、y 296 (欄の上) → 1174
            // (拡大後の縦の表示位置 = 880 × 1.25 + y × 0.25)
            assert_views_near(note_views, (1125.0, 23.75, 0.0, 100.0), name);
            assert_views_near(graph_views, (1174.0, 23.75, 0.0, 100.0), name);
        } else {
            assert_eq!(graph_views, note_views, "{name}");
        }
        // 縦のスクロール・拡大・縮小の前後で、欄の矩形は同じ
        assert_eq!(
            in_graph.app().layout().loudness_graph,
            graph_before,
            "{name}"
        );
    }
    // 修飾キーなしの縦のスクロールは 1 段 40 px (手前に 1 段で 880 → 920)
    let mut fixture = Fixture::vocal_fixture("g14-scroll");
    let pos = fixture.graph_pos(300.0, 28.5);
    fixture.hover(pos);
    fixture.lines(1.0, NONE);
    assert_eq!(fixture.views().0, 920.0);
    // 左の列の欄の部分の上でも、ホイールは効く
    let keys_pos = fixture.graph_keys().center();
    fixture.hover(keys_pos);
    fixture.lines(1.0, NONE);
    assert_eq!(fixture.views().0, 960.0);
}

// ---- G15: 「表示」>「声の大きさ」 ----

#[test]
fn g15_view_menu_toggles_the_graph() {
    let mut fixture = Fixture::vocal_fixture("g15a");
    assert!(fixture.show_loudness(), "起動直後は表示");
    assert!(fixture.app().layout().loudness_graph.is_some());
    // 「ピッチカーブ」の次に「声の大きさ」がある (起動直後はチェックあり。 有効)
    fixture.open_menu(&["表示"]);
    let labels = fixture.popup_labels();
    let curve = labels.iter().position(|label| label == "ピッチカーブ");
    let loudness = labels.iter().position(|label| label == LABEL);
    assert!(curve.is_some() && loudness.is_some(), "{labels:?}");
    assert_eq!(loudness, curve.map(|index| index + 1));
    assert_eq!(fixture.menu_checked(LABEL), Some(Toggled::True));
    assert!(
        fixture
            .menu_check(LABEL)
            .is_some_and(|node| !node.accesskit_node().is_disabled()),
        "「声の大きさ」は有効"
    );
    fixture.click_menu("表示");

    // 押すと欄が消えてチェックが外れる。 音符とカーブは残り、音符の領域が広がる
    fixture.choose_menu_check("表示", LABEL);
    assert!(!fixture.show_loudness());
    assert!(
        fixture.app().layout().loudness_graph.is_none(),
        "欄が消える"
    );
    assert!(fixture.app().layout().loudness_graph_keys.is_none());
    assert!(
        fixture.painted_texts().iter().all(|text| text != "音量"),
        "「音量」が消える"
    );
    assert!(near(fixture.vocal_area().height(), 324.5));
    assert_eq!(note_rects(&fixture, note_fill()).len(), 1);
    assert_eq!(super::vocal_editor::curve_paths(&fixture).len(), 2);
    assert_eq!(fixture.loudness_item_checked(), Some(Toggled::False));
    assert!(
        fixture.app().vocal_editor().show_curve,
        "ピッチカーブは変わらない"
    );

    // もう一度押すと戻る
    fixture.choose_menu_check("表示", LABEL);
    assert!(fixture.show_loudness());
    assert!(fixture.app().layout().loudness_graph.is_some(), "欄が戻る");
    assert!(near(fixture.vocal_area().height(), 267.5));
    assert!(fixture.painted_texts().iter().any(|text| text == "音量"));
    assert_eq!(fixture.loudness_item_checked(), Some(Toggled::True));
}

#[test]
fn g15_the_graph_is_there_without_analysis_frames() {
    let mut fixture = Fixture::vocal_fixture("g15-frames");
    // セッションが持たないハッシュを指す解析結果 (音符は表示され、フレームはない)
    fixture.install_analysis(vec![note_a(), note_b()], None);
    assert_eq!(
        note_rects(&fixture, note_fill()).len(),
        1,
        "音符は描かれている"
    );
    let graph = fixture.graph();
    assert!(near(graph.height(), 57.0));
    assert!(
        near(fixture.vocal_area().height(), 267.5),
        "音符の領域の高さが同じ"
    );
    // 欄 (背景・文字・線) は描かれる
    assert!(fixture.has_filled_rect(GRAPH_BACKGROUND, graph));
    assert!(fixture.has_filled_rect(GRAPH_BACKGROUND, fixture.graph_keys()));
    assert!(fixture.painted_texts().iter().any(|text| text == "音量"));
    assert!(fixture.has_line_at(ROW_LINE_C, graph.top() + 0.5, graph.left(), graph.right()));
}

#[test]
fn g15_the_graph_area_is_reserved_without_a_target_but_nothing_is_drawn() {
    // 表示対象がなくても、設定が表示なら欄の分を除く。 欄の文字・線・背景は描かない
    let fixture = Fixture::new("g15-no-target");
    let graph = fixture.graph();
    assert!(near(graph.height(), 57.0));
    assert!(near(fixture.vocal_area().bottom(), graph.top()));
    assert!(fixture.painted_texts().iter().all(|text| text != "音量"));
    assert!(!fixture.has_filled_rect(GRAPH_BACKGROUND, graph));
    // 右の領域の背景 (`#111318`) は、音符の領域と欄の分まで、今のとおり 1 枚で塗る
    assert!(
        fixture.has_filled_rect(
            Color32::from_rgb(0x11, 0x13, 0x18),
            fixture.vocal_area().union(graph)
        ),
        "表示対象がないときの背景"
    );
    assert!(!fixture.has_line_at(ROW_LINE_C, graph.top() + 0.5, graph.left(), graph.right()));
}

#[test]
fn g15_new_and_open_keep_the_setting_and_it_is_not_saved() {
    let mut fixture = Fixture::vocal_fixture("g15b");
    fixture.choose_menu_check("表示", LABEL);
    assert!(!fixture.show_loudness());
    let saved = fixture.save_as("g15b");

    // プロジェクトのフォルダにも、アプリの設定のフォルダにも、この状態が書かれない。 解析のフレームのファイルは
    // `loudness_db` の列を持つので、`loudness` では探さない
    let project_files = files_under(&saved);
    assert!(
        project_files.iter().any(|(name, _)| name == "project.json"),
        "保存で project.json が書かれている"
    );
    let setting_files = files_under(&fixture.tmp.path().join("settings"));
    for (name, bytes) in project_files.iter().chain(&setting_files) {
        for needle in ["show_loudness", LABEL] {
            assert!(
                !contains_ignore_case(bytes, needle),
                "{name} に {needle} がない"
            );
        }
    }
    // eframe の永続化の保存先にも書かれない
    let mut storage = RecordingStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    for (key, value) in &storage.writes {
        for needle in ["show_loudness", LABEL] {
            assert!(
                !contains_ignore_case(key.as_bytes(), needle)
                    && !contains_ignore_case(value.as_bytes(), needle),
                "永続化の保存先に書いたキー {key} と値に {needle} がない"
            );
        }
    }

    // 新規・開くの後も非表示のまま
    fixture.file_item("新規プロジェクト");
    assert_eq!(fixture.track_count(), 0);
    assert!(!fixture.show_loudness(), "新規のあと");
    assert!(
        fixture.app().layout().loudness_graph.is_none(),
        "新規のあと"
    );
    assert_eq!(fixture.loudness_item_checked(), Some(Toggled::False));
    fixture.open_dir(&saved);
    assert_eq!(fixture.track_count(), 1);
    assert!(!fixture.show_loudness(), "開いたあと");
    assert!(
        fixture.app().layout().loudness_graph.is_none(),
        "開いたあとも、非表示のままでは欄がない"
    );
    fixture.choose_menu_check("表示", LABEL);
    assert!(
        fixture.app().layout().loudness_graph.is_some(),
        "表示に戻すと欄が出る"
    );

    // 同じ設定のフォルダで起動し直すと表示に戻る
    fixture.choose_menu_check("表示", LABEL);
    assert!(!fixture.show_loudness());
    let settings_dir = fixture.tmp.path().join("settings");
    let mut restarted = Fixture::with_config("g15b-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert!(restarted.show_loudness(), "起動し直すと表示");
    assert!(restarted.app().layout().loudness_graph.is_some());
    assert_eq!(restarted.loudness_item_checked(), Some(Toggled::True));
}

// ---- 音符の領域で始めたドラッグが欄に入る ----

#[test]
fn g13_a_range_drag_started_in_the_note_area_continues_into_the_graph() {
    let mut fixture = Fixture::vocal_fixture("g13-range");
    // 音符 A (x 100〜200) と B (x 300〜350) を含む範囲を、音符の領域の (50, 5) から、欄の中 (400、欄の上端の 20 px 下) まで
    let from = at(&fixture, 50.0, 5.0);
    let to = fixture.graph_pos(400.0, 20.0);
    fixture.press_with(from, NONE);
    fixture.move_to(to);
    // 範囲の四角は、音符の領域で切って描く (欄に入らない)
    let bands = fixture.band_shapes();
    assert_eq!(bands.len(), 1, "範囲の四角が出ている");
    let area = fixture.vocal_area();
    assert!(
        near(bands[0].0.bottom(), area.bottom()),
        "切る範囲の下端 {} は音符の領域の下端 {}",
        bands[0].0.bottom(),
        area.bottom()
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(
        fixture.selected_note_ids(),
        ids(&[1, 2]),
        "ドラッグが続いて離せた"
    );
    assert!(fixture.band_shapes().is_empty(), "四角が消える");
}

// ---- Review Focus 3: ドラッグ中に欄を出し入れする ----

#[test]
fn focus_toggling_the_graph_during_a_range_drag_keeps_the_drag() {
    for start_shown in [true, false] {
        let mut fixture = Fixture::vocal_fixture("focus-range");
        if !start_shown {
            fixture.hide_loudness_graph();
        }
        // 音符 A (x 100〜200) と B (x 300〜350) を含む範囲 (x 50〜400、y 5〜60) をドラッグする。 途中で欄を出し入れする
        let from = at(&fixture, 50.0, 5.0);
        fixture.press_with(from, NONE);
        fixture.move_to(at(&fixture, 200.0, 40.0));
        assert_eq!(fixture.band_shapes().len(), 1, "範囲の四角が出ている");
        fixture.set_show_loudness(!start_shown);
        assert!(fixture.band_shapes().len() <= 1);
        let to = at(&fixture, 400.0, 60.0);
        fixture.move_to(to);
        fixture.release_with(to, NONE);
        fixture.harness.run();
        assert_eq!(
            fixture.selected_note_ids(),
            ids(&[1, 2]),
            "ドラッグが続いて離せた"
        );
        assert!(fixture.band_shapes().is_empty(), "四角が消える");
        assert!(!fixture.session().in_transaction());
    }
}

#[test]
fn focus_toggling_the_graph_during_a_note_drag_keeps_the_drag() {
    let mut fixture = Fixture::vocal_fixture("focus-note");
    let history = fixture.history();
    // 音符 A の本体の中心 (x 150、y 41.5) を押し、下へ動かす途中で欄を隠す
    let from = at(&fixture, 150.0, 41.5);
    fixture.press_with(from, NONE);
    fixture.move_to(at(&fixture, 150.0, 71.5));
    fixture.hide_loudness_graph();
    let to = at(&fixture, 150.0, 91.5);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction(), "ドラッグが終わった");
    assert_eq!(fixture.history(), history + 1, "音符を動かした 1 段");
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

// ---- Review Focus 5: ミキサーのタブ ----

#[test]
fn focus_the_mixer_tab_has_no_graph() {
    let mut fixture = Fixture::vocal_fixture("focus-mixer");
    let graph_pos = fixture.graph_pos(150.0, 20.0);
    let keys_pos = fixture.graph_keys().center();
    fixture.click_button("ミキサー");
    assert!(fixture.app().layout().loudness_graph.is_none());
    assert!(fixture.app().layout().loudness_graph_keys.is_none());
    assert!(fixture.app().layout().vocal_editor_area.is_none());
    let views = fixture.views();
    let document = Arc::clone(fixture.session().document());
    for pos in [graph_pos, keys_pos] {
        fixture.hover(pos);
        for modifiers in [NONE, SHIFT, CTRL, ALT] {
            fixture.lines(1.0, modifiers);
        }
        fixture.click_with(pos, NONE);
        fixture.secondary_click(pos);
        fixture.tap_s();
    }
    assert_eq!(fixture.views(), views, "ボーカル編集の表示が変わらない");
    assert!(Arc::ptr_eq(fixture.session().document(), &document));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert!(!egui::Popup::is_any_open(&fixture.harness.ctx));
    // 「ボーカル編集」に戻すと欄が戻る
    fixture.click_button("ボーカル編集");
    assert!(fixture.app().layout().loudness_graph.is_some());
}
