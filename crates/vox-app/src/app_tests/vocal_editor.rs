//! ボーカル編集の描画の画面のテスト (feature doc f031 の `### 描くもの`、検証項目 E1〜E6、E13)。
//!
//! 期待値は feature doc の表の literal。 解析結果は、テストが `Session::insert_analysis_frames` と
//! `Document::with_track_analysis`、`Session::push_version_for_test` で直接入れる (解析のジョブは f032)。
//!
//! 共通の場面: 48000 Hz、10 秒の歌ってみたボーカルを 1 つ読み込み、表示幅 1000 px (拡大率 100 px/秒) にそろえる。
//! 縦軸は拡大率 19 px で、縦の表示位置を 880 px (22 段) にする。 すると MIDI 60 (C4) の段の上端が y = 32、
//! 下端が y = 51 になる (y は右の領域の上端から。 段の上端 y = (108 − MIDI) × 19 − 880)。
//!
//! 解析のフレーム (ホップ 240 = 200 フレーム/秒。 フレーム i の x = i × 0.5 px):
//! 0〜99 は Silence、100〜199 は Voiced (F0 = 6000 + (i − 100) セント)、200〜299 は Unvoiced、
//! 300〜399 は Voiced (F0 = 6100 セント)、400〜499 は Silence、500〜559 は Unvoiced、560 以降は Silence。
//! 音符は 2 つ: A は 1.0〜2.0 秒 (x 100〜200)、中心 6000 セント、信頼度 0.5。
//! B は 3.0〜3.5 秒 (x 300〜350)、中心 6100 セント、信頼度 0.49。

use std::collections::BTreeSet;

use egui::epaint::{ColorMode, PathShape, RectShape};
use egui::{Rect, Stroke, StrokeKind};
use vox_core::{
    AnalysisFrames, AnalysisHash, Cents, Command, FrameClass, FrameCount, FrameOffset, Layered,
    Note, NoteId, OutputSpan, Phrase, SourceFrame, SourceRange, TimingLayers, TrackFrame,
    VocalAnalysis,
};

use super::audio::{read_left, speakers};
use super::*;

const RATE: u32 = 48000;
const HOP: u32 = 240;
/// 縦の表示位置 (40 px × 22 段)。
const SCROLL_NOTCHES: i32 = 22;

const KEY_WHITE: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const KEY_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const KEY_LINE_C: Color32 = Color32::from_rgb(0x5A, 0x62, 0x74);
const KEY_LINE: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
const KEY_TEXT: Color32 = Color32::from_rgb(0xD5, 0xD9, 0xE3);
const ROW_WHITE: Color32 = Color32::from_rgb(0x19, 0x1C, 0x22);
const ROW_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const ROW_LINE_C: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const ROW_LINE: Color32 = Color32::from_rgb(0x1E, 0x21, 0x29);
const NOTE_OUTLINE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const CURVE: Color32 = Color32::from_rgb(0xFF, 0xE2, 0xC2);
const HATCH: Color32 = Color32::from_rgb(0x6B, 0x72, 0x85);
const BAND_OUTLINE: Color32 = Color32::from_rgb(0x4A, 0x50, 0x62);
const WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);

/// 通常の音符の塗り (`#FF9F45` の不透明度 0.62。 255 × 0.62 = 158.1 → 158)。
fn note_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 158)
}

/// 信頼度の低い音符の塗り (`#FF9F45` の不透明度 0.2。 255 × 0.2 = 51)。
fn weak_note_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 51)
}

/// 2 つの値が 1e-3 以内か。
fn near(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 1e-3
}

fn rect_near(actual: Rect, expected: Rect) -> bool {
    near(actual.min.x, expected.min.x)
        && near(actual.min.y, expected.min.y)
        && near(actual.max.x, expected.max.x)
        && near(actual.max.y, expected.max.y)
}

/// 音符。 `start` と `len` は出力のフレーム (48000 Hz)。 `src` は開始位置補正 0 のときの元音源の範囲。
fn note(id: u64, start: i64, len: u64, center: f64, confidence: f64) -> Note {
    let src_start = start.max(0) as u64;
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(src_start),
            end: SourceFrame(src_start + len),
        },
        center: Layered {
            base: Cents(center),
            manual: None,
        },
        modulation_scale: Layered {
            base: 1.0,
            manual: None,
        },
        drift_scale: Layered {
            base: 1.0,
            manual: None,
        },
        gain_db: Layered {
            base: 0.0,
            manual: None,
        },
        confidence,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            },
            manual: None,
        },
        muted: false,
    }
}

fn note_a() -> Note {
    note(1, 48000, 48000, 6000.0, 0.5)
}

fn note_b() -> Note {
    note(2, 144_000, 24000, 6100.0, 0.49)
}

/// 共通の場面の解析のフレーム (1000 フレーム = 5 秒)。
fn frames() -> AnalysisFrames {
    let mut f0 = Vec::new();
    let mut class = Vec::new();
    for i in 0..1000usize {
        let (c, value) = match i {
            100..=199 => (FrameClass::Voiced, Some(Cents(6000.0 + (i - 100) as f64))),
            200..=299 | 500..=559 => (FrameClass::Unvoiced, None),
            300..=399 => (FrameClass::Voiced, Some(Cents(6100.0))),
            _ => (FrameClass::Silence, None),
        };
        class.push(c);
        f0.push(value);
    }
    frames_from(f0, class)
}

fn frames_from(f0: Vec<Option<Cents>>, class: Vec<FrameClass>) -> AnalysisFrames {
    let len = class.len();
    AnalysisFrames::new(
        RATE,
        HOP,
        1,
        f0,
        vec![None; len],
        vec![0.5; len],
        vec![-30.0; len],
        class,
    )
    .expect("列の長さがそろっている")
}

impl Fixture {
    /// 48000 Hz、10 秒の歌ってみたボーカルを 1 つ読み込み、表示幅 1000 px にそろえる (解析結果はなし)。
    fn vocal_fixture_without_analysis(label: &str) -> Fixture {
        let mut fixture = Fixture::new(label);
        fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
        fixture.calibrate_default(Some(1000.0));
        fixture
    }

    /// 共通の場面 (音符 A・B と解析のフレームを持つ歌ってみたボーカル、縦の表示位置 880 px)。
    fn vocal_fixture(label: &str) -> Fixture {
        let mut fixture = Fixture::vocal_fixture_without_analysis(label);
        fixture.install_analysis(vec![note_a(), note_b()], Some(frames()));
        fixture.scroll_vocal_to(SCROLL_NOTCHES);
        fixture
    }

    /// 先頭のトラックの解析結果を置き換える。 `frames` が `None` のときは、セッションが持たないハッシュを指す。
    fn install_analysis(&mut self, notes: Vec<Note>, frames: Option<AnalysisFrames>) {
        let id = self.track_id(0);
        let hash = match frames {
            Some(frames) => self.session_mut().insert_analysis_frames(frames),
            None => AnalysisHash([7; 32]),
        };
        let phrases = notes
            .into_iter()
            .map(|note| Arc::new(Phrase::new(vec![note]).expect("音符が 1 つのフレーズ")))
            .collect();
        let next_note_id = NoteId(100);
        let analysis = VocalAnalysis {
            frames: hash,
            phrases,
            next_note_id,
        };
        let document = self
            .session()
            .document()
            .with_track_analysis(id, Some(analysis))
            .expect("トラックがある");
        self.session_mut().push_version_for_test(document);
        self.harness.run();
    }

    /// 縦の表示位置を、範囲の上端から `notches` 段 (1 段 40 px) にする。
    fn scroll_vocal_to(&mut self, notches: i32) {
        let axis = &mut self.harness.state_mut().vocal_editor_mut().axis;
        axis.scroll_by_notches(-1000);
        axis.scroll_by_notches(notches);
        self.harness.run();
    }

    fn vocal_area(&self) -> Rect {
        must(self.app().layout().vocal_editor_area, "vocal_editor_area")
    }

    fn vocal_keys(&self) -> Rect {
        must(self.app().layout().vocal_editor_keys, "vocal_editor_keys")
    }

    fn rect_shapes(&self) -> Vec<RectShape> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect) => Some(rect),
                _ => None,
            })
            .collect()
    }

    /// 下段の中身の領域 (左の列と右の領域。 見出しの行より下) と重なる、塗りが `fill` の四角の数。
    fn content_rect_count(&self, fill: Color32) -> usize {
        let lower = must(self.app().layout().lower, "lower");
        let area = self.vocal_area();
        // 見出しの行の下端の線 (1 px の高さ。 色は目盛りの白鍵と同じ) と重ならないよう、上端から 1 px 内側にする
        let content = Rect::from_min_max(Pos2::new(lower.left(), area.top() + 1.0), area.max);
        self.rect_shapes()
            .iter()
            .filter(|shape| shape.fill == fill && shape.rect.intersects(content))
            .count()
    }

    fn path_shapes(&self) -> Vec<PathShape> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Path(path) => Some(path),
                _ => None,
            })
            .collect()
    }

    fn segments(&self) -> Vec<([Pos2; 2], Stroke)> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke } => Some((points, stroke)),
                _ => None,
            })
            .collect()
    }

    /// 塗りが `fill` で、位置が `rect` の四角があるか。
    fn has_rect_at(&self, fill: Color32, rect: Rect) -> bool {
        self.rect_shapes()
            .iter()
            .any(|shape| shape.fill == fill && rect_near(shape.rect, rect))
    }

    /// 色が `color`、太さが `width` の水平線のうち、y が `y`、x の範囲が `left`〜`right` のものがあるか。
    fn has_horizontal_line(
        &self,
        color: Color32,
        width: f32,
        y: f32,
        left: f32,
        right: f32,
    ) -> bool {
        self.segments().iter().any(|(points, stroke)| {
            stroke.color == color
                && stroke.width == width
                && near(points[0].y, y)
                && near(points[1].y, y)
                && near(points[0].x.min(points[1].x), left)
                && near(points[0].x.max(points[1].x), right)
        })
    }

    /// 領域 `area` の中の、太さ `width`、色 `color` の縦線の x (タイムラインの左端からの距離)。 y が `area` の上端から
    /// 下端までのもの。
    fn vertical_lines_in(&self, area: Rect, color: Color32, width: f32) -> Vec<f32> {
        let origin = must(self.app().layout().timeline, "timeline").left();
        self.segments()
            .into_iter()
            .filter(|(points, stroke)| {
                stroke.color == color
                    && stroke.width == width
                    && points[0].x == points[1].x
                    && near(points[0].y.min(points[1].y), area.top())
                    && near(points[0].y.max(points[1].y), area.bottom())
            })
            .map(|(points, _)| points[0].x - origin)
            .collect()
    }

    /// レーンの領域の中の波形の縦線 (役割の色) の x の最小 (タイムラインの左端からの距離)。
    fn first_waveform_x(&self) -> f32 {
        let origin = must(self.app().layout().timeline, "timeline").left();
        let lanes = must(self.app().layout().lanes, "lanes");
        let xs: Vec<f32> = self
            .segments()
            .into_iter()
            .filter(|(points, stroke)| {
                ROLE_COLORS.contains(&stroke.color)
                    && points[0].x == points[1].x
                    && points[0].y >= lanes.top()
                    && points[1].y <= lanes.bottom()
            })
            .map(|(points, _)| points[0].x - origin)
            .collect();
        assert!(!xs.is_empty(), "レーンに波形が描かれている");
        xs.into_iter().fold(f32::INFINITY, f32::min)
    }
}

// ---- E1: 表示対象がないときは背景だけ ----

/// 目盛り・段の背景・音名・再生位置のどれも描かれていないことを確かめる (黒鍵の段の色 `#14161B` は、
/// ウィンドウの背景の色と同じで区別できないため、白鍵の段で確かめる)。
fn assert_background_only(fixture: &Fixture, what: &str) {
    for (name, color) in [("白鍵の目盛り", KEY_WHITE), ("白鍵の段の背景", ROW_WHITE)] {
        assert_eq!(
            fixture.content_rect_count(color),
            0,
            "{what}: {name}の塗りがない"
        );
    }
    let texts = fixture.painted_texts();
    assert!(
        texts.iter().all(|text| !text.starts_with('C')
            || !text[1..].chars().all(|c| c.is_ascii_digit() || c == '-')),
        "{what}: 音名がない {texts:?}"
    );
    let area = fixture.vocal_area();
    assert!(
        fixture.vertical_lines_in(area, WHITE, 1.0).is_empty(),
        "{what}: 再生位置の縦線がない"
    );
}

#[test]
fn e1_without_a_target_only_the_background_is_painted() {
    let mut fixture = Fixture::new("vocal-e1");
    assert_background_only(&fixture, "トラックなし");
    // カラオケ音源だけ (歌ってみたボーカルがない) のときも同じ
    let karaoke = fixture.tmp.write("karaoke.wav", &l1_wav());
    fixture.start_load("カラオケ音源", &karaoke);
    fixture.wait_jobs();
    fixture.calibrate_default(Some(1000.0));
    assert_background_only(&fixture, "カラオケ音源だけ");
    // 歌ってみたボーカルを足すと、表示対象ができて描かれる
    fixture.load_wav("cover.wav", RATE, RATE as usize);
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .any(|shape| shape.fill == ROW_WHITE),
        "歌ってみたボーカルを足すと段の背景が描かれる"
    );
}

#[test]
fn e1_a_target_without_an_analysis_draws_the_scale_the_rows_and_the_playhead_only() {
    let fixture = Fixture::vocal_fixture_without_analysis("vocal-e1-bare");
    let area = fixture.vocal_area();
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .any(|shape| shape.fill == ROW_WHITE),
        "段の背景"
    );
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .any(|shape| shape.fill == KEY_WHITE),
        "目盛り"
    );
    assert_eq!(
        fixture.vertical_lines_in(area, WHITE, 1.0),
        vec![0.0],
        "再生位置の縦線 (時刻 0)"
    );
    assert!(
        curve_paths(&fixture).is_empty(),
        "解析結果がないのでカーブがない"
    );
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .all(|shape| shape.fill != note_fill() && shape.stroke.color != BAND_OUTLINE),
        "音符も無声区間もない"
    );
}

// ---- E2: 目盛りと段の背景 ----

#[test]
fn e2_the_key_rows_and_the_row_backgrounds_have_the_documented_colors() {
    let fixture = Fixture::vocal_fixture("vocal-e2");
    let area = fixture.vocal_area();
    let keys = fixture.vocal_keys();
    let top = area.top();
    // (MIDI、白鍵か、段の上端 y、段の下端 y、C の段か)。 段の上端 y = (108 − MIDI) × 19 − 880。
    let rows: [(u32, bool, f32, f32, bool); 3] = [
        (60, true, 32.0, 51.0, true),
        (61, false, 13.0, 32.0, false),
        (59, true, 51.0, 70.0, false),
    ];
    for (midi, white, row_top, row_bottom, is_c) in rows {
        let key_fill = if white { KEY_WHITE } else { KEY_BLACK };
        let key_line = if is_c { KEY_LINE_C } else { KEY_LINE };
        let row_fill = if white { ROW_WHITE } else { ROW_BLACK };
        let row_line = if is_c { ROW_LINE_C } else { ROW_LINE };
        let key_rect = Rect::from_min_max(
            Pos2::new(keys.left(), top + row_top),
            Pos2::new(keys.right(), top + row_bottom),
        );
        let row_rect = Rect::from_min_max(
            Pos2::new(area.left(), top + row_top),
            Pos2::new(area.right(), top + row_bottom),
        );
        assert!(
            fixture.has_rect_at(key_fill, key_rect),
            "MIDI {midi}: 左の列の段の塗り"
        );
        assert!(
            fixture.has_rect_at(row_fill, row_rect),
            "MIDI {midi}: 右の領域の段の塗り"
        );
        assert!(
            fixture.has_horizontal_line(
                key_line,
                1.0,
                top + row_bottom - 0.5,
                keys.left(),
                keys.right()
            ),
            "MIDI {midi}: 左の列の段の下端の線"
        );
        assert!(
            fixture.has_horizontal_line(
                row_line,
                1.0,
                top + row_bottom - 0.5,
                area.left(),
                area.right()
            ),
            "MIDI {midi}: 右の領域の段の下端の線"
        );
    }
}

#[test]
fn e2_only_the_c_rows_have_a_note_name() {
    let fixture = Fixture::vocal_fixture("vocal-e2-names");
    let keys = fixture.vocal_keys();
    let area = fixture.vocal_area();
    let mut names = fixture.painted_texts_in(keys);
    names.sort();
    // 表示している範囲 (MIDI 62 の段の途中から MIDI 45 の段の途中まで) の C は C4 (60) と C3 (48)
    assert_eq!(names, ["C3", "C4"]);
    // 文字は 10 px、色 `#D5D9E3`、左の列の右端から 6 px 内側に右寄せ、段の上端から 2 px 下に文字の上端
    let text = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == "C4" => Some(text),
        _ => None,
    });
    assert!(text.is_some(), "C4 の文字が描かれている");
    if let Some(text) = text {
        let section = &text.galley.job.sections[0];
        assert_eq!(section.format.font_id.size, 10.0);
        assert_eq!(section.format.color, KEY_TEXT);
        assert!(near(text.pos.x + text.galley.size().x, keys.right() - 6.0));
        assert!(near(text.pos.y, area.top() + 32.0 + 2.0));
    }
}

#[test]
fn e2_hiding_the_track_list_removes_the_scale() {
    let mut fixture = Fixture::vocal_fixture("vocal-e2-hidden");
    assert!(fixture.app().layout().vocal_editor_keys.is_some());
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().layout().vocal_editor_keys, None);
    let texts = fixture.painted_texts();
    assert!(
        texts.iter().all(|text| text != "C4" && text != "C3"),
        "音名がない {texts:?}"
    );
    assert_eq!(
        fixture.content_rect_count(KEY_WHITE),
        0,
        "左の列の段の塗りがない"
    );
    // 右の領域は描かれたまま (左端はタイムラインの左端 = 上段の左端)
    let area = fixture.vocal_area();
    let row_top = area.top() + 32.0;
    assert!(fixture.has_rect_at(
        ROW_WHITE,
        Rect::from_min_max(
            Pos2::new(area.left(), row_top),
            Pos2::new(area.right(), row_top + 19.0)
        )
    ));
    // 表示すると戻る
    fixture.toggle_panel("トラック一覧");
    assert!(fixture.app().layout().vocal_editor_keys.is_some());
    assert!(fixture.painted_texts().iter().any(|text| text == "C4"));
}

// ---- E3: 音符の位置・大きさ・色 ----

/// 音符 A (信頼度 0.5) の通常の塗りの四角。
fn note_rects(fixture: &Fixture, fill: Color32) -> Vec<RectShape> {
    fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.fill == fill)
        .collect()
}

#[test]
fn e3_a_note_has_the_effective_timing_x_range_the_center_y_and_16_px_height() {
    let fixture = Fixture::vocal_fixture("vocal-e3");
    let area = fixture.vocal_area();
    let rects = note_rects(&fixture, note_fill());
    assert_eq!(rects.len(), 1, "信頼度 0.5 の音符 A だけが通常の塗り");
    let shape = &rects[0];
    // x: 1.0〜2.0 秒 = 100〜200 px。 y: 中心 6000 セント = (10850 − 6000) ÷ 100 × 19 − 880 = 41.5、高さ 16
    let expected = Rect::from_min_max(
        Pos2::new(area.left() + 100.0, area.top() + 33.5),
        Pos2::new(area.left() + 200.0, area.top() + 49.5),
    );
    assert!(
        rect_near(shape.rect, expected),
        "{:?} は {expected:?} のはず",
        shape.rect
    );
    assert!(near(shape.rect.height(), 16.0));
    assert_eq!(shape.stroke, Stroke::new(1.0, NOTE_OUTLINE));
    assert_eq!(shape.stroke_kind, StrokeKind::Inside);
    assert_eq!(shape.corner_radius, egui::CornerRadius::same(3));
}

#[test]
fn e3_the_note_x_matches_the_timeline_after_zooming_and_scrolling() {
    let mut fixture = Fixture::vocal_fixture("vocal-e3-zoom");
    let area = fixture.vocal_area();
    let note_x = |fixture: &Fixture| {
        let rects = note_rects(fixture, note_fill());
        assert_eq!(rects.len(), 1);
        (
            rects[0].rect.left() - area.left(),
            rects[0].rect.right() - area.left(),
        )
    };
    assert_eq!(note_x(&fixture), (100.0, 200.0));

    // 横の拡大 (Ctrl+ホイール。 x = 100 の時刻 1.0 秒を固定点): 200 px/秒、表示開始時刻 0.5 秒
    let pos = fixture.lanes_pos(100.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-1.0, CTRL);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.5));
    // 1.0 秒 → (1.0 − 0.5) × 200 = 100、2.0 秒 → 300
    assert_eq!(note_x(&fixture), (100.0, 300.0));

    // 横のスクロール (Shift+ホイール。 表示幅 5 秒の 1 割 = 0.5 秒): 表示開始時刻 1.0 秒
    fixture.lines(1.0, SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.0));
    // 1.0 秒 → 0、2.0 秒 → 200
    assert_eq!(note_x(&fixture), (0.0, 200.0));
    // タイムラインの時間ルーラーの 1.0 秒の目盛りも x = 0 にある
    let ticks = fixture.vertical_lines(TICK_COLOR);
    assert!(
        ticks.iter().any(|&(x, _)| x == 0.0),
        "ルーラーの 1.0 秒の目盛り {ticks:?}"
    );
}

#[test]
fn e3_set_offset_moves_the_note_by_the_same_amount_as_the_waveform() {
    let mut fixture = Fixture::vocal_fixture("vocal-e3-offset");
    let area = fixture.vocal_area();
    assert_eq!(fixture.first_waveform_x(), 0.0);
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(48000),
    });
    fixture.harness.run();
    // 波形は 1 秒 = 100 px 右へ動く (o6)。 音符も同じだけ動く
    assert_eq!(fixture.first_waveform_x(), 100.0);
    let rects = note_rects(&fixture, note_fill());
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].rect.left() - area.left(), 200.0);
    assert_eq!(rects[0].rect.right() - area.left(), 300.0);
    // カーブも同じだけ動く。 最初の有声区間のフレーム 100 は 0.5 秒 + 1 秒 → x = 150
    let paths: Vec<PathShape> = fixture
        .path_shapes()
        .into_iter()
        .filter(|path| path.stroke.color == ColorMode::Solid(CURVE))
        .collect();
    assert_eq!(paths.len(), 2);
    assert!(near(paths[0].points[0].x - area.left(), 150.0));
}

// ---- E4: 信頼度の低い音符 ----

#[test]
fn e4_a_note_with_confidence_one_half_has_a_solid_outline_and_one_below_is_weak_and_dashed() {
    let fixture = Fixture::vocal_fixture("vocal-e4");
    let area = fixture.vocal_area();
    // 信頼度 0.5: 通常の塗りと実線の輪郭 (四角の stroke)。 破線の線分はない
    let normal = note_rects(&fixture, note_fill());
    assert_eq!(normal.len(), 1);
    assert_eq!(normal[0].stroke, Stroke::new(1.0, NOTE_OUTLINE));

    // 信頼度 0.49: 薄い塗りだけの四角 (x 300〜350、中心 6100 セント = y 22.5、高さ 16)
    let weak = note_rects(&fixture, weak_note_fill());
    assert_eq!(weak.len(), 1);
    let weak_rect = Rect::from_min_max(
        Pos2::new(area.left() + 300.0, area.top() + 14.5),
        Pos2::new(area.left() + 350.0, area.top() + 30.5),
    );
    assert!(rect_near(weak[0].rect, weak_rect), "{:?}", weak[0].rect);
    assert_eq!(weak[0].stroke, Stroke::NONE);

    // 輪郭は破線: 線 4 px、間 3 px。 上の辺 (四角の 0.5 px 内側の y = 15.0) の線分
    let outline = Stroke::new(1.0, NOTE_OUTLINE);
    let mut top_dashes: Vec<[Pos2; 2]> = fixture
        .segments()
        .into_iter()
        .filter(|(points, stroke)| {
            *stroke == outline
                && near(points[0].y, area.top() + 15.0)
                && near(points[1].y, area.top() + 15.0)
        })
        .map(|(points, _)| points)
        .collect();
    top_dashes.sort_by(|a, b| a[0].x.total_cmp(&b[0].x));
    // 上の辺は 49 px (左端 300.5 から右端 349.5): 線 4 + 間 3 を 7 回、最後の線は 4 px 残らず 0 px で切れる
    assert!(top_dashes.len() >= 7, "{top_dashes:?}");
    let left = area.left() + 300.5;
    for (index, dash) in top_dashes.iter().take(7).enumerate() {
        let start = left + 7.0 * index as f32;
        assert!(near(dash[0].x, start), "{index} 本目の始まり {dash:?}");
        assert!(
            near(dash[1].x, start + 4.0),
            "{index} 本目の終わり {dash:?}"
        );
    }
    // 破線の線分はすべて音符 B の四角の中 (0.5 px 内側) にある
    let inner = weak_rect.shrink(0.5).expand(1e-3);
    let dashes_outside = fixture
        .segments()
        .into_iter()
        // 波形の縦線も同じ色と太さなので、右の領域の中に限る
        .filter(|(points, stroke)| *stroke == outline && points[0].y >= area.top())
        .filter(|(points, _)| !(inner.contains(points[0]) && inner.contains(points[1])))
        .count();
    assert_eq!(dashes_outside, 0, "輪郭の線分はすべて音符 B の四角の周り");
}

// ---- E5: ピッチカーブ ----

fn curve_paths(fixture: &Fixture) -> Vec<PathShape> {
    fixture
        .path_shapes()
        .into_iter()
        .filter(|path| path.stroke.color == ColorMode::Solid(CURVE))
        .collect()
}

#[test]
fn e5_the_curve_follows_the_voiced_f0_and_breaks_at_the_other_frames() {
    let fixture = Fixture::vocal_fixture("vocal-e5");
    let area = fixture.vocal_area();
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 2, "有声のフレームの連続ごとに 1 本");
    for path in &paths {
        assert_eq!(path.stroke.width, 1.25);
        assert!(!path.closed);
    }
    // 1 本目: フレーム 100〜199 (x = 50.0 + 0.5 × k)、F0 = 6000 + k セント (y = 41.5 − 0.19 × k)
    let first = &paths[0].points;
    assert_eq!(first.len(), 100);
    for (k, point) in first.iter().enumerate() {
        let x = area.left() + 50.0 + 0.5 * k as f32;
        let y = area.top() + 41.5 - 0.19 * k as f32;
        assert!(
            near(point.x, x) && near(point.y, y),
            "{k} 点目 {point:?} は ({x}, {y})"
        );
    }
    // 2 本目: フレーム 300〜399 (x = 150.0〜199.5)、F0 6100 セント (y = 22.5)
    let second = &paths[1].points;
    assert_eq!(second.len(), 100);
    assert!(near(second[0].x, area.left() + 150.0) && near(second[0].y, area.top() + 22.5));
    assert!(near(second[99].x, area.left() + 199.5) && near(second[99].y, area.top() + 22.5));
    // 無声 (200〜299) と無音のフレームの x (100〜149.5、200〜) にはカーブの点がない
    for path in &paths {
        for point in &path.points {
            let x = point.x - area.left();
            assert!(
                (50.0..=99.5).contains(&x) || (150.0..=199.5).contains(&x),
                "{point:?}"
            );
        }
    }
}

#[test]
fn e5_a_dense_zoomed_out_curve_keeps_the_peaks_and_valleys_within_one_pixel() {
    // 1000 フレームがすべて有声で、F0 が 6000 ± 300 セントを周期 9 フレームで往復する
    let f0: Vec<Option<Cents>> = (0..1000)
        .map(|i| Some(Cents(6000.0 + 300.0 * (f64::from(i) * 0.7).sin())))
        .collect();
    let raw_y: Vec<f64> = f0
        .iter()
        .map(|c| (10850.0 - c.unwrap_or(Cents(0.0)).0) / 100.0 * 19.0 - 840.0)
        .collect();
    let frames = frames_from(f0, vec![FrameClass::Voiced; 1000]);
    let mut fixture = Fixture::vocal_fixture_without_analysis("vocal-e5-thin");
    fixture.install_analysis(vec![note_a()], Some(frames));
    fixture.scroll_vocal_to(21);
    let area = fixture.vocal_area();
    let expected_max = raw_y.iter().copied().fold(f64::NEG_INFINITY, f64::max) as f32;
    let expected_min = raw_y.iter().copied().fold(f64::INFINITY, f64::min) as f32;

    // 間引かない拡大率 (100 px/秒 = 1 px に 2 フレーム): 点は 1000 個すべて
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].points.len(), 1000);
    let extremes = |path: &PathShape| {
        let ys = path.points.iter().map(|p| p.y - area.top());
        (
            ys.clone().fold(f32::NEG_INFINITY, f32::max),
            ys.fold(f32::INFINITY, f32::min),
        )
    };
    let (max_y, min_y) = extremes(&paths[0]);
    assert!(near(max_y, expected_max) && near(min_y, expected_min));

    // 間引く拡大率 (25 px/秒 = 1 px に 8 フレーム): 点が減り、山と谷の y は 1 px 未満しかずれない
    let pos = fixture.lanes_pos(0.0, 10.0);
    fixture.hover(pos);
    fixture.lines(2.0, CTRL);
    assert_eq!(fixture.app().viewport().pixels_per_second, 25.0);
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 1);
    let count = paths[0].points.len();
    assert!(
        (100..=500).contains(&count),
        "間引いた点の数は幅 125 px の 4 倍以下 {count}"
    );
    let (max_y, min_y) = extremes(&paths[0]);
    assert!(
        (max_y - expected_max).abs() < 1.0,
        "{max_y} と {expected_max}"
    );
    assert!(
        (min_y - expected_min).abs() < 1.0,
        "{min_y} と {expected_min}"
    );
}

// ---- E6: 無声区間 ----

#[test]
fn e6_each_unvoiced_run_has_one_hatched_band_and_the_other_frames_have_none() {
    let fixture = Fixture::vocal_fixture("vocal-e6");
    let area = fixture.vocal_area();
    let outlines: Vec<RectShape> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.stroke.color == BAND_OUTLINE)
        .collect();
    // Unvoiced のフレーム 200〜299 (x 100〜150) と 500〜559 (x 250〜280) の 2 つだけ
    assert_eq!(outlines.len(), 2, "区間ごとに 1 つ");
    let bottom = area.bottom() - 4.0;
    let expected = [(100.0, 150.0), (250.0, 280.0)];
    let mut sorted = outlines.clone();
    sorted.sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
    for (shape, (left, right)) in sorted.iter().zip(expected) {
        let rect = Rect::from_min_max(
            Pos2::new(area.left() + left, bottom - 12.0),
            Pos2::new(area.left() + right, bottom),
        );
        assert!(rect_near(shape.rect, rect), "{:?} は {rect:?}", shape.rect);
        assert_eq!(shape.stroke, Stroke::new(1.0, BAND_OUTLINE));
        assert_eq!(shape.stroke_kind, StrokeKind::Inside);
        assert_eq!(shape.corner_radius, egui::CornerRadius::same(3));
    }
    // 斜線: 2 px の線、135 度 (右上がり)。 幅 50 px、高さ 12 px の最初の帯に 9 本
    let hatch: Vec<[Pos2; 2]> = fixture
        .segments()
        .into_iter()
        .filter(|(_, stroke)| *stroke == Stroke::new(2.0, HATCH))
        .map(|(points, _)| points)
        .collect();
    let in_first: Vec<&[Pos2; 2]> = hatch
        .iter()
        .filter(|points| points[0].x < area.left() + 150.5)
        .collect();
    assert_eq!(in_first.len(), 9, "{hatch:?}");
    // 斜線はすべて、いずれかの帯の四角の中にあり、傾きは 45 度 (右上がり)
    for points in &hatch {
        let in_band = sorted.iter().any(|shape| {
            let rect = shape.rect.expand(1e-3);
            rect.contains(points[0]) && rect.contains(points[1])
        });
        assert!(in_band, "{points:?}");
        assert!(near(points[1].x - points[0].x, points[0].y - points[1].y));
    }
    // 1 本目: 帯の左上から斜めに √2 px 離れた線 (0, √2) から (√2, 0)
    let band = sorted[0].rect;
    let sqrt2 = std::f32::consts::SQRT_2;
    let first = in_first
        .iter()
        .find(|points| near(points[0].x, band.left()))
        .copied();
    assert!(first.is_some(), "帯の左端に始まる斜線がある");
    if let Some(first) = first {
        assert!(near(first[0].y, band.top() + sqrt2), "{first:?}");
        assert!(near(first[1].x, band.left() + sqrt2), "{first:?}");
        assert!(near(first[1].y, band.top()), "{first:?}");
    }
    // 4 本目 (間隔は 5 px の √2 倍): 上の辺の x = 帯の左端 + √2 × 16、下の辺の x = その 12 px 左
    let fourth_top = band.left() + sqrt2 * 16.0;
    assert!(
        in_first
            .iter()
            .any(|points| near(points[1].y, band.top()) && near(points[1].x, fourth_top)),
        "上の辺に 4 本目がある"
    );
}

// ---- 描く順 ----

#[test]
fn the_painting_order_is_rows_bands_notes_curve_playhead() {
    let fixture = Fixture::vocal_fixture("vocal-order");
    let area = fixture.vocal_area();
    let shapes = fixture.shapes();
    let first_index = |predicate: &dyn Fn(&Shape) -> bool| {
        let index = shapes.iter().position(predicate);
        assert!(index.is_some(), "図形がある");
        index.unwrap_or(0)
    };
    let row = first_index(&|shape| matches!(shape, Shape::Rect(r) if r.fill == ROW_WHITE));
    let band =
        first_index(&|shape| matches!(shape, Shape::Rect(r) if r.stroke.color == BAND_OUTLINE));
    let note = first_index(&|shape| matches!(shape, Shape::Rect(r) if r.fill == note_fill()));
    let curve = first_index(
        &|shape| matches!(shape, Shape::Path(p) if p.stroke.color == ColorMode::Solid(CURVE)),
    );
    let playhead = first_index(&|shape| {
        matches!(shape, Shape::LineSegment { points, stroke }
            if stroke.color == WHITE && stroke.width == 1.0
                && near(points[0].y.min(points[1].y), area.top()))
    });
    assert!(row < band && band < note && note < curve && curve < playhead);
}

// ---- 開始位置補正が負のとき、表示対象を消した直後 ----

#[test]
fn a_negative_offset_cuts_the_curve_and_the_bands_at_the_left_edge_without_painting_outside() {
    let mut fixture = Fixture::vocal_fixture("vocal-negative-offset");
    let area = fixture.vocal_area();
    let id = fixture.track_id(0);
    // −1 秒: 音符 A は 0〜1 秒 (x 0〜100)、フレーム i の x = i × 0.5 − 100
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(-48000),
    });
    fixture.harness.run();
    let rects = note_rects(&fixture, note_fill());
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].rect.left() - area.left(), 0.0);
    assert_eq!(rects[0].rect.right() - area.left(), 100.0);
    // 1 本目の有声区間 (x −50〜−0.5) は、領域の外のフレーム 1 つだけが範囲に入るため、線にならない。
    // 2 本目 (フレーム 300〜399) は x 50〜99.5
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 1);
    assert!(near(paths[0].points[0].x - area.left(), 50.0));
    // 無声区間の帯: フレーム 200〜299 は x 0〜50、500〜559 は x 150〜180
    let mut bands: Vec<(f32, f32)> = fixture
        .rect_shapes()
        .iter()
        .filter(|shape| shape.stroke.color == BAND_OUTLINE)
        .map(|shape| {
            (
                shape.rect.left() - area.left(),
                shape.rect.right() - area.left(),
            )
        })
        .collect();
    bands.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(bands, vec![(0.0, 50.0), (150.0, 180.0)]);
}

#[test]
fn removing_the_target_track_leaves_the_background_only_and_undo_brings_it_back() {
    let mut fixture = Fixture::vocal_fixture("vocal-remove");
    let id = fixture.track_id(0);
    fixture
        .session_mut()
        .apply(Command::RemoveTrack { track: id });
    fixture.harness.run();
    assert_background_only(&fixture, "トラックを削除した直後");
    // 表示対象がなくなると、縦の表示位置は C4 (6000 セント) を表示の高さの中央に置き直す: 921.5 − 高さ ÷ 2
    let height = f64::from(fixture.vocal_area().height());
    assert_eq!(
        fixture.app().vocal_editor().axis.scroll_px(),
        921.5 - height / 2.0
    );
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    // 表示対象が戻り、音符 A が描かれる。 縦の表示位置は、音符の中心音高の中央値 6050 セントの置き直し: 912 − 高さ ÷ 2
    assert_eq!(note_rects(&fixture, note_fill()).len(), 1);
    assert_eq!(
        fixture.app().vocal_editor().axis.scroll_px(),
        912.0 - height / 2.0
    );
}

// ---- 範囲の外・フレームの値がないとき ----

#[test]
fn notes_outside_the_view_are_not_painted_and_the_edges_are_cut_at_the_area() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("vocal-clip");
    // D: 時刻 −0.5〜0.5 秒 (x −50〜50)。 C: 中心 9000 セントで表示の上の外 (y < 0)。
    // E: 12〜13 秒 (x 1200〜1300) で右の外。 F: 9.5〜10.5 秒 (x 950〜1050) で右の端をまたぐ
    let notes = vec![
        note(1, -24000, 48000, 6000.0, 1.0),
        note(2, 48000, 48000, 9000.0, 1.0),
        note(3, 576_000, 48000, 6000.0, 1.0),
        note(4, 456_000, 48000, 6000.0, 1.0),
    ];
    // 音符が時刻順でなくてもフレーズは 1 音符ずつ
    fixture.install_analysis(notes, Some(frames()));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let area = fixture.vocal_area();
    let rects = note_rects(&fixture, note_fill());
    let mut xs: Vec<(f32, f32)> = rects
        .iter()
        .map(|shape| {
            (
                shape.rect.left() - area.left(),
                shape.rect.right() - area.left(),
            )
        })
        .collect();
    xs.sort_by(|a, b| a.0.total_cmp(&b.0));
    // 左にはみ出す音符は左端の 8 px 外で、右にはみ出す音符は右端の 8 px 外で止まる。 完全に外の音符は描かない
    assert_eq!(xs, vec![(-8.0, 50.0), (950.0, 1008.0)]);
    // 描いた音符は領域の外に出ないよう、描く範囲を領域にしている
    let clipped = fixture
        .harness
        .output()
        .shapes
        .iter()
        .filter(|clipped| matches!(&clipped.shape, Shape::Rect(r) if r.fill == note_fill()))
        .all(|clipped| area.contains_rect(clipped.clip_rect));
    assert!(clipped);
}

#[test]
fn a_target_whose_frames_the_session_does_not_hold_draws_the_notes_only() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("vocal-noframes");
    fixture.install_analysis(vec![note_a(), note_b()], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(note_rects(&fixture, note_fill()).len(), 1, "音符 A");
    assert_eq!(note_rects(&fixture, weak_note_fill()).len(), 1, "音符 B");
    assert!(curve_paths(&fixture).is_empty(), "カーブがない");
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .all(|shape| shape.stroke.color != BAND_OUTLINE),
        "無声区間がない"
    );
}

#[test]
fn a_tiny_lower_pane_with_the_track_list_hidden_does_not_panic_and_keeps_the_limits() {
    let mut fixture = Fixture::vocal_fixture("vocal-tiny");
    fixture.toggle_panel("トラック一覧");
    for height in [150.0, 100.0, 60.0, 20.0] {
        fixture.size = vec2(800.0, height);
        let size = fixture.size;
        fixture.harness.set_size(size);
        fixture.harness.run();
        let axis = fixture.app().vocal_editor().axis;
        assert!(axis.scroll_px() >= 0.0, "{height}: {}", axis.scroll_px());
        assert!(
            axis.scroll_px() <= 1672.0,
            "{height}: スクロール量 {}",
            axis.scroll_px()
        );
        let area = fixture.vocal_area();
        assert_eq!(axis.view_height(), f64::from(area.height()), "{height}");
    }
}

// ---- E13: 再生位置 ----

#[test]
fn e13_the_playhead_matches_the_timeline_playhead_after_a_click_and_while_playing() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("vocal-e13", &fake, None);
    fixture.load_wav("cover.wav", RATE, RATE as usize * 5);
    fixture.calibrate_default(Some(1000.0));
    let area = fixture.vocal_area();
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let timeline_area = Rect::from_min_max(
        Pos2::new(
            timeline.left(),
            must(fixture.app().layout().ruler, "ruler").top(),
        ),
        Pos2::new(
            timeline.right(),
            must(fixture.app().layout().lanes, "lanes").bottom(),
        ),
    );
    let x_of = |fixture: &Fixture| {
        (
            fixture.vertical_lines_in(area, WHITE, 1.0),
            fixture.vertical_lines_in(timeline_area, WHITE, 1.5),
        )
    };
    // 時刻 0
    assert_eq!(x_of(&fixture), (vec![0.0], vec![0.0]));

    // 時間ルーラーのクリックで 2.5 秒 (x = 250)
    fixture.click_ruler(250.0);
    assert_eq!(fixture.app().playhead(), Seconds(2.5));
    assert_eq!(x_of(&fixture), (vec![250.0], vec![250.0]));

    // 再生を進める: 4800 フレーム = 0.1 秒
    fixture.press("再生");
    fixture.settle();
    let _ = read_left(&fake, 4800);
    fixture.harness.run_steps(2);
    let playhead = fixture.app().playhead();
    assert_eq!(playhead, Seconds(2.6));
    let (vocal, timeline_xs) = x_of(&fixture);
    assert_eq!(vocal.len(), 1);
    assert!(near(vocal[0], 260.0), "{vocal:?}");
    assert_eq!(vocal, timeline_xs);
    fixture.press("停止");
}
