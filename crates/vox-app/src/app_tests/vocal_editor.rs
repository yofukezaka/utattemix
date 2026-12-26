//! ボーカル編集の画面のテスト (feature doc f031 の `### 描くもの`、検証項目 E1〜E11、E13)。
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

use egui::accesskit::Toggled;
use egui::epaint::{ColorMode, PathShape, RectShape};
use egui::{Rect, Stroke, StrokeKind};
use vox_core::{
    AnalysisFrames, AnalysisHash, Cents, Command, FrameClass, FrameCount, FrameOffset, Layered,
    Note, NoteId, OutputSpan, Phrase, SourceFrame, SourceRange, TimingLayers, TrackFrame, TrackId,
    VocalAnalysis,
};

use super::audio::{read_left, speakers};
use super::note_selection::at;
use super::*;
use crate::lower_pane::LowerTab;

pub(super) const RATE: u32 = 48000;
const HOP: u32 = 240;
/// 縦の表示位置 (40 px × 22 段)。
pub(super) const SCROLL_NOTCHES: i32 = 22;

const KEY_WHITE: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const KEY_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const KEY_LINE_C: Color32 = Color32::from_rgb(0x5A, 0x62, 0x74);
const KEY_LINE: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
const KEY_TEXT: Color32 = Color32::from_rgb(0xD5, 0xD9, 0xE3);
const ROW_WHITE: Color32 = Color32::from_rgb(0x19, 0x1C, 0x22);
const ROW_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const ROW_LINE_C: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const ROW_LINE: Color32 = Color32::from_rgb(0x1E, 0x21, 0x29);
pub(super) const NOTE_OUTLINE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const CURVE: Color32 = Color32::from_rgb(0xFF, 0xE2, 0xC2);
const HATCH: Color32 = Color32::from_rgb(0x6B, 0x72, 0x85);
const BAND_OUTLINE: Color32 = Color32::from_rgb(0x4A, 0x50, 0x62);
const WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);

/// 通常の音符の塗り (`#FF9F45` の不透明度 0.62。 255 × 0.62 = 158.1 → 158)。
pub(super) fn note_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 158)
}

/// 信頼度の低い音符の塗り (`#FF9F45` の不透明度 0.2。 255 × 0.2 = 51)。
pub(super) fn weak_note_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 51)
}

/// 2 つの値が 1e-3 以内か。
pub(super) fn near(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 1e-3
}

pub(super) fn rect_near(actual: Rect, expected: Rect) -> bool {
    near(actual.min.x, expected.min.x)
        && near(actual.min.y, expected.min.y)
        && near(actual.max.x, expected.max.x)
        && near(actual.max.y, expected.max.y)
}

/// 音符。 `start` と `len` は出力のフレーム (48000 Hz)。 `src` は開始位置補正 0 のときの元音源の範囲。
pub(super) fn note(id: u64, start: i64, len: u64, center: f64, confidence: f64) -> Note {
    let src_start = start.max(0) as u64;
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(src_start),
            end: SourceFrame(src_start + len),
        },
        center: Layered {
            base: Cents(center),
            auto: None,
            manual: None,
        },
        modulation_scale: Layered {
            base: 1.0,
            auto: None,
            manual: None,
        },
        drift_scale: Layered {
            base: 1.0,
            auto: None,
            manual: None,
        },
        gain_db: Layered {
            base: 0.0,
            auto: None,
            manual: None,
        },
        confidence,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            },
            quantize: None,
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

pub(super) fn note_a() -> Note {
    note(1, 48000, 48000, 6000.0, 0.5)
}

pub(super) fn note_b() -> Note {
    note(2, 144_000, 24000, 6100.0, 0.49)
}

/// 共通の場面の解析のフレーム (1000 フレーム = 5 秒。 声の大きさはすべて −30 dBFS)。
fn frames() -> AnalysisFrames {
    frames_with_loudness(|_| -30.0)
}

/// 共通の場面と同じ F0・分類で、フレーム `index` の声の大きさ (dBFS) が `loudness(index)` の解析のフレーム。
pub(super) fn frames_with_loudness(loudness: impl Fn(usize) -> f32) -> AnalysisFrames {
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
    let len = class.len();
    AnalysisFrames::new(
        RATE,
        HOP,
        1,
        f0,
        vec![None; len],
        vec![0.5; len],
        (0..len).map(loudness).collect(),
        class,
    )
    .expect("列の長さがそろっている")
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
    pub(super) fn vocal_fixture_without_analysis(label: &str) -> Fixture {
        Fixture::vocal_fixture_of_seconds(label, 10)
    }

    /// `vocal_fixture_without_analysis` の、音源の長さを `seconds` 秒にしたもの。 10 秒より後ろに音符を置く場面が使う。
    pub(super) fn vocal_fixture_of_seconds(label: &str, seconds: usize) -> Fixture {
        Fixture::new(label).into_vocal_scene(seconds)
    }

    /// 起動した画面を `vocal_fixture_of_seconds` の場面にする。 偽の部品を差して起動した画面にも使う。
    pub(super) fn into_vocal_scene(self, seconds: usize) -> Fixture {
        let mut fixture = self;
        fixture.load_wav("cover.wav", RATE, RATE as usize * seconds);
        // 読み込むとステータス表示の行が変わり、下段の高さも変わるので、読み込みの後に合わせる
        fixture.set_lower_height_for_scene();
        fixture.calibrate_default(Some(1000.0));
        // 読み込みの置き直しは、起動時の下段の高さで行われる。 位置の literal のため、共通の場面の下段の高さで合わせ直す。
        // この場面を使うテストが最初に見る縦の表示位置は、読み込みではなく、ここの置き直しの結果である
        fixture
            .harness
            .state_mut()
            .vocal_editor_mut()
            .request_recenter();
        fixture.harness.run();
        fixture
    }

    /// 共通の場面の下段の高さ (px。 タブの見出しを含む)。 下段の中身は 324.5 px になる。 起動時の既定 (423 px) ではなく、
    /// この場面の位置の literal を保つために、境界のドラッグで合わせる。
    const SCENE_LOWER_HEIGHT: f64 = 358.5;

    /// 下段の高さを `SCENE_LOWER_HEIGHT` に合わせる (境界を下へドラッグする。 今の高さから動かす)。
    pub(super) fn set_lower_height_for_scene(&mut self) {
        let handle = must(self.app().layout().lower_handle, "lower_handle").center();
        let lower = must(self.app().layout().lower, "lower");
        let down = f64::from(lower.height()) - Self::SCENE_LOWER_HEIGHT;
        self.drag(handle, handle + vec2(0.0, down as f32));
        assert_close(
            f64::from(must(self.app().layout().lower, "lower").height()),
            Self::SCENE_LOWER_HEIGHT,
            "共通の場面の下段の高さ",
        );
    }

    /// 共通の場面 (音符 A・B と解析のフレームを持つ歌ってみたボーカル、縦の表示位置 880 px)。
    pub(super) fn vocal_fixture(label: &str) -> Fixture {
        let mut fixture = Fixture::vocal_fixture_without_analysis(label);
        fixture.install_analysis(vec![note_a(), note_b()], Some(frames()));
        fixture.scroll_vocal_to(SCROLL_NOTCHES);
        fixture
    }

    /// 先頭のトラックの解析結果を置き換える。 `frames` が `None` のときは、セッションが持たないハッシュを指す。
    pub(super) fn install_analysis(&mut self, notes: Vec<Note>, frames: Option<AnalysisFrames>) {
        self.install_analysis_on(0, notes, frames);
    }

    /// `index` 番目のトラックの解析結果を置き換える。
    pub(super) fn install_analysis_on(
        &mut self,
        index: usize,
        notes: Vec<Note>,
        frames: Option<AnalysisFrames>,
    ) {
        let hash = match frames {
            Some(frames) => self.session_mut().insert_analysis_frames(frames),
            None => AnalysisHash([7; 32]),
        };
        let phrases = notes.into_iter().map(|note| vec![note]).collect();
        self.install_phrases_on(index, phrases, hash);
    }

    /// 先頭のトラックの解析結果を、フレーズごとの音符の列で置き換える (接する音符を同じフレーズに置ける)。
    /// 解析のフレームは、今の解析結果のものを引き継ぐ。
    pub(super) fn install_phrases(&mut self, phrases: Vec<Vec<Note>>) {
        let hash = self
            .track_at(0)
            .analysis
            .as_ref()
            .map(|analysis| analysis.frames)
            .expect("解析結果がある");
        self.install_phrases_on(0, phrases, hash);
    }

    fn install_phrases_on(&mut self, index: usize, phrases: Vec<Vec<Note>>, hash: AnalysisHash) {
        let id = self.track_id(index);
        let phrases = phrases
            .into_iter()
            .map(|notes| Arc::new(Phrase::new(notes).expect("順に並ぶ音符のフレーズ")))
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
    pub(super) fn scroll_vocal_to(&mut self, notches: i32) {
        let axis = &mut self.harness.state_mut().vocal_editor_mut().axis;
        axis.scroll_by_notches(-1000);
        axis.scroll_by_notches(notches);
        self.harness.run();
    }

    pub(super) fn vocal_area(&self) -> Rect {
        must(self.app().layout().vocal_editor_area, "vocal_editor_area")
    }

    fn vocal_keys(&self) -> Rect {
        must(self.app().layout().vocal_editor_keys, "vocal_editor_keys")
    }

    pub(super) fn rect_shapes(&self) -> Vec<RectShape> {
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

    pub(super) fn path_shapes(&self) -> Vec<PathShape> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Path(path) => Some(path),
                _ => None,
            })
            .collect()
    }

    pub(super) fn segments(&self) -> Vec<([Pos2; 2], Stroke)> {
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
    pub(super) fn has_horizontal_line(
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
    fixture.wait_jobs_and_reopen();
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
    let mut fixture = Fixture::vocal_fixture("vocal-e2-names");
    // 声の大きさのグラフの欄は、下の音符の領域を狭める。 この試験は、欄がないときの表示範囲 (高さ 324.5 px) で調べる
    fixture.hide_loudness_graph();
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
pub(super) fn note_rects(fixture: &Fixture, fill: Color32) -> Vec<RectShape> {
    fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.fill == fill)
        .collect()
}

/// 塗りの図形 `body` と同じ四角の、輪郭の図形 (塗りのない `RectShape`)。 音符は、塗り (輪郭なし) と輪郭を別の図形で描くので、
/// 実線の輪郭 (1 px の実線・無音の灰色・選択の青い枠) はこちらにある。 ちょうど 1 つあることを確かめて返す。
pub(super) fn outline_of(fixture: &Fixture, body: &RectShape) -> RectShape {
    let outlines: Vec<RectShape> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.fill == Color32::TRANSPARENT && rect_near(shape.rect, body.rect))
        .collect();
    assert_eq!(
        outlines.len(),
        1,
        "{:?} の輪郭は 1 つ: {outlines:?}",
        body.rect
    );
    outlines.into_iter().next().expect("輪郭が 1 つ")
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
    assert_eq!(shape.corner_radius, egui::CornerRadius::same(3));
    let outline = outline_of(&fixture, shape);
    assert_eq!(outline.stroke, Stroke::new(1.0, NOTE_OUTLINE));
    assert_eq!(outline.stroke_kind, StrokeKind::Inside);
    assert_eq!(outline.corner_radius, egui::CornerRadius::same(3));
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

    // 横の拡大 (Ctrl+ホイールの奥へ 4 段 = 2 倍。 x = 100 の時刻 1.0 秒を固定点): 200 px/秒、表示開始時刻 0.5 秒
    let pos = fixture.lanes_pos(100.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-4.0, CTRL);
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

/// 音符の四角の、領域の左端からの x (左端、右端)。
fn note_x_range(fixture: &Fixture) -> (f32, f32) {
    let area = fixture.vocal_area();
    let rects = note_rects(fixture, note_fill());
    assert_eq!(rects.len(), 1);
    (
        rects[0].rect.left() - area.left(),
        rects[0].rect.right() - area.left(),
    )
}

#[test]
fn t7_an_offset_input_and_a_drag_are_one_undo_each_and_the_note_follows_the_offset() {
    let mut fixture = Fixture::vocal_fixture("vocal-t7-offset");
    let id = fixture.track_id(0);
    let history = fixture.session_mut().history_len();
    assert_eq!(note_x_range(&fixture), (100.0, 200.0));

    // 数値の入力 1 回 (+48000 サンプル = 1 秒 = 100 px)
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(48000),
    }));
    fixture.harness.run();
    assert_eq!(fixture.session_mut().history_len(), history + 1);
    assert_eq!(note_x_range(&fixture), (200.0, 300.0));

    // ドラッグ 1 回 (更新を重ねて -24000 サンプル = -0.5 秒 = -50 px で確定)
    assert!(fixture.session_mut().begin_transaction());
    for samples in [-4800, -12000, -24000] {
        fixture
            .session_mut()
            .update_transaction_from_base(Command::SetOffset {
                track: id,
                samples: FrameOffset(samples),
            });
    }
    fixture.harness.run();
    assert_eq!(note_x_range(&fixture), (50.0, 150.0));
    assert!(fixture.session_mut().commit_transaction());
    assert_eq!(fixture.session_mut().history_len(), history + 2);

    // ドラッグの Undo で入力の後に戻り、入力の Undo で元に戻る。 Redo で順に進む
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(note_x_range(&fixture), (200.0, 300.0));
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(note_x_range(&fixture), (100.0, 200.0));
    assert!(fixture.session_mut().redo());
    fixture.harness.run();
    assert_eq!(note_x_range(&fixture), (200.0, 300.0));
    assert!(fixture.session_mut().redo());
    fixture.harness.run();
    assert_eq!(note_x_range(&fixture), (50.0, 150.0));
}

#[test]
fn t7_the_same_value_and_a_drag_back_to_zero_push_no_version() {
    let mut fixture = Fixture::vocal_fixture("vocal-t7-same");
    let id = fixture.track_id(0);
    let history = fixture.session_mut().history_len();
    // 補正 0 のトラックへの同じ値
    assert!(!fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(0),
    }));
    assert_eq!(fixture.session_mut().history_len(), history);
    // 動かして 0 に戻したドラッグは、確定しても版を積まない
    assert!(fixture.session_mut().begin_transaction());
    fixture
        .session_mut()
        .update_transaction_from_base(Command::SetOffset {
            track: id,
            samples: FrameOffset(4800),
        });
    fixture.harness.run();
    assert_eq!(note_x_range(&fixture), (110.0, 210.0));
    fixture
        .session_mut()
        .update_transaction_from_base(Command::SetOffset {
            track: id,
            samples: FrameOffset(0),
        });
    fixture.harness.run();
    assert_eq!(note_x_range(&fixture), (100.0, 200.0));
    assert!(!fixture.session_mut().commit_transaction());
    assert_eq!(fixture.session_mut().history_len(), history);
}

// ---- E4: 信頼度の低い音符 ----

#[test]
fn e4_a_note_with_confidence_one_half_has_a_solid_outline_and_one_below_is_weak_and_dashed() {
    let fixture = Fixture::vocal_fixture("vocal-e4");
    let area = fixture.vocal_area();
    // 信頼度 0.5: 通常の塗りと実線の輪郭 (四角の stroke)。 破線の線分はない
    let normal = note_rects(&fixture, note_fill());
    assert_eq!(normal.len(), 1);
    assert_eq!(
        outline_of(&fixture, &normal[0]).stroke,
        Stroke::new(1.0, NOTE_OUTLINE)
    );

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

pub(super) fn curve_paths(fixture: &Fixture) -> Vec<PathShape> {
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
    // 手前へ 8 段 = 1/4 倍 (1 段は 2^(-1/4) 倍)
    fixture.lines(8.0, CTRL);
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

// ---- PM10: 編集値を持つフレーズのピッチカーブ (f052) ----
//
// 共通の場面のフレームに、音符 B の区間 (フレーム 600〜699、x 300〜349.5) の有声のフレーム (F0 6100 セント) を足す。
// カーブは 3 本: 1 本目 (フレーム 100〜199) はどの音符の外、2 本目 (300〜399、x 150〜199.5) は音符 A の中、
// 3 本目 (600〜699、x 300〜349.5) は音符 B の中。 F0 6100 セントの y は 22.5、6200 セントは 3.5 (19 px/半音)。

fn frames_with_b_voiced() -> AnalysisFrames {
    let mut f0 = Vec::new();
    let mut class = Vec::new();
    for i in 0..1000usize {
        let (c, value) = match i {
            100..=199 => (FrameClass::Voiced, Some(Cents(6000.0 + (i - 100) as f64))),
            200..=299 | 500..=559 => (FrameClass::Unvoiced, None),
            300..=399 | 600..=699 => (FrameClass::Voiced, Some(Cents(6100.0))),
            _ => (FrameClass::Silence, None),
        };
        class.push(c);
        f0.push(value);
    }
    frames_from(f0, class)
}

/// 音符 A の `center.manual` を `manual` にした、PM10 の場面。
fn pm10_fixture(label: &str, manual: Option<f64>) -> Fixture {
    let mut fixture = Fixture::vocal_fixture_without_analysis(label);
    let mut a = note_a();
    a.center.manual = manual.map(Cents);
    fixture.install_analysis(vec![a, note_b()], Some(frames_with_b_voiced()));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

/// `path` のすべての点の y (右の領域の上端から) が `expected` か。
fn all_y_near(path: &PathShape, area: Rect, expected: f32) -> bool {
    path.points
        .iter()
        .all(|point| near(point.y - area.top(), expected))
}

#[test]
fn pm10_an_unedited_phrase_draws_the_f0_as_before() {
    let fixture = pm10_fixture("pm10-unedited", None);
    let area = fixture.vocal_area();
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 3);
    // 1 本目: F0 6000 + k セント (y = 41.5 − 0.19 × k)
    assert_eq!(paths[0].points.len(), 100);
    for (k, point) in paths[0].points.iter().enumerate() {
        assert!(near(point.y - area.top(), 41.5 - 0.19 * k as f32), "{k}");
    }
    // 2 本目と 3 本目: F0 6100 セント (y = 22.5)
    assert_eq!(paths[1].points.len(), 100);
    assert!(all_y_near(&paths[1], area, 22.5));
    assert_eq!(paths[2].points.len(), 100);
    assert!(all_y_near(&paths[2], area, 22.5));
}

#[test]
fn pm10_an_edited_phrase_draws_the_target_curve() {
    // A の手動値 = 解析値 (6000) + 100 セント。 A のフレーズの有声のフレーム (300〜399) は 6200 セント = y 3.5 で、
    // 19 px 上になる。 A の外のフレーム (100〜199) と、編集値のない B のフレーズ (600〜699) は F0 のまま
    let fixture = pm10_fixture("pm10-edited", Some(6100.0));
    let area = fixture.vocal_area();
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 3, "切れ目と点の数は変わらない");
    assert_eq!(paths[0].points.len(), 100);
    assert_eq!(paths[1].points.len(), 100);
    assert!(all_y_near(&paths[1], area, 3.5), "{:?}", paths[1].points);
    assert!(near(paths[1].points[0].x - area.left(), 150.0));
    assert!(near(paths[1].points[99].x - area.left(), 199.5));
    for (k, point) in paths[0].points.iter().enumerate() {
        assert!(near(point.y - area.top(), 41.5 - 0.19 * k as f32), "{k}");
    }
    assert_eq!(paths[2].points.len(), 100);
    assert!(all_y_near(&paths[2], area, 22.5));
}

#[test]
fn pm10_the_curve_follows_during_a_drag() {
    // 音符 A の本体 (150, 41.5) を上へ 19 px (= 100 セント) ドラッグした間 (離す前) に、A のフレーズのカーブが
    // 6200 セントの y 3.5 になる。 元の位置へ戻すと 22.5 に戻る。 ほかのフレーズは動かない
    let mut fixture = pm10_fixture("pm10-drag", None);
    let area = fixture.vocal_area();
    let press = at(&fixture, 150.0, 41.5);
    fixture.press_with(press, NONE);
    fixture.move_to(at(&fixture, 150.0, 41.5 - 19.0));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 3);
    assert!(all_y_near(&paths[1], area, 3.5), "{:?}", paths[1].points);
    assert!(all_y_near(&paths[2], area, 22.5));

    fixture.move_to(at(&fixture, 150.0, 41.5));
    assert!(fixture.session().in_transaction());
    let paths = curve_paths(&fixture);
    assert!(all_y_near(&paths[1], area, 22.5), "{:?}", paths[1].points);

    fixture.release_with(at(&fixture, 150.0, 41.5), NONE);
    fixture.harness.run();
}

// ---- SM9: 無音の音符の表示 (f053) ----
//
// 無音の音符は、灰色 `#8A8A8A` の不透明度 0.35 (255 × 0.35 = 89.25 → 89) の塗りと、1 px の灰色の実線の輪郭で描く。
// 選ぶと、輪郭はほかの音符と同じ 2 px の選択色の実線になる。 ピッチカーブは、無音の音符の範囲の区間を
// `#FFE2C2` の alpha 77 (255 × 0.3 = 76.5 → 77) で描く。

const MUTED_GRAY: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
const SELECTED_BLUE: Color32 = Color32::from_rgb(0x5B, 0xB8, 0xFF);

fn muted_note_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0x8A, 0x8A, 0x8A, 89)
}

fn faint_curve() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0xE2, 0xC2, 77)
}

/// 共通の場面で、音符 A (識別子 1) を `Command::SetNotesMuted` で無音にしたもの。
fn sm9_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    let track = fixture.track_id(0);
    let applied = fixture.session_mut().apply(Command::SetNotesMuted {
        track,
        notes: vec![NoteId(1)],
        muted: true,
    });
    assert!(applied);
    fixture.harness.run();
    fixture
}

fn paths_colored(fixture: &Fixture, color: Color32) -> Vec<PathShape> {
    fixture
        .path_shapes()
        .into_iter()
        .filter(|path| path.stroke.color == ColorMode::Solid(color))
        .collect()
}

#[test]
fn sm9_a_muted_note_is_drawn_gray() {
    let fixture = sm9_fixture("vocal-sm9-gray");
    let area = fixture.vocal_area();
    // 無音の音符 A: 灰色の塗りと、1 px の灰色の実線の輪郭。 位置と大きさは無音でないときと同じ
    let muted = note_rects(&fixture, muted_note_fill());
    assert_eq!(muted.len(), 1);
    let expected = Rect::from_min_max(
        Pos2::new(area.left() + 100.0, area.top() + 33.5),
        Pos2::new(area.left() + 200.0, area.top() + 49.5),
    );
    assert!(rect_near(muted[0].rect, expected), "{:?}", muted[0].rect);
    let outline = outline_of(&fixture, &muted[0]);
    assert_eq!(outline.stroke, Stroke::new(1.0, MUTED_GRAY));
    assert_eq!(outline.stroke_kind, StrokeKind::Inside);
    assert_eq!(outline.corner_radius, egui::CornerRadius::same(3));
    assert_eq!(muted[0].corner_radius, egui::CornerRadius::same(3));
    // A は通常の塗りでは描かれない
    assert!(note_rects(&fixture, note_fill()).is_empty());
    // 信頼度 0.49 の音符 B は、無音でないので薄い橙の塗りのまま
    let weak = note_rects(&fixture, weak_note_fill());
    assert_eq!(weak.len(), 1);
    assert_eq!(weak[0].stroke, Stroke::NONE);
}

#[test]
fn sm9_a_selected_muted_note_has_the_selected_stroke() {
    let mut fixture = sm9_fixture("vocal-sm9-selected");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    // 塗りは灰色のまま、輪郭は 2 px の選択色の実線
    let muted = note_rects(&fixture, muted_note_fill());
    assert_eq!(muted.len(), 1);
    let outline = outline_of(&fixture, &muted[0]);
    assert_eq!(outline.stroke, Stroke::new(2.0, SELECTED_BLUE));
    assert_eq!(outline.stroke_kind, StrokeKind::Inside);
    // 選びを外すと、灰色の輪郭に戻る
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    let muted = note_rects(&fixture, muted_note_fill());
    assert_eq!(
        outline_of(&fixture, &muted[0]).stroke,
        Stroke::new(1.0, MUTED_GRAY)
    );
}

#[test]
fn sm9_the_curve_over_a_muted_note_is_faint() {
    // 音符 A (元音源 48000〜96000 = フレーム 200〜399) が無音。 カーブの 1 本目 (フレーム 100〜199) は A の外、
    // 2 本目 (フレーム 300〜399) は A の中
    let fixture = sm9_fixture("vocal-sm9-curve");
    let area = fixture.vocal_area();
    let normal = paths_colored(&fixture, CURVE);
    let faint = paths_colored(&fixture, faint_curve());
    assert_eq!(normal.len(), 1, "無音の音符の外の 1 本");
    assert_eq!(normal[0].points.len(), 100);
    assert!(near(normal[0].points[0].x - area.left(), 50.0));
    assert_eq!(faint.len(), 1, "無音の音符の中の 1 本");
    assert_eq!(faint[0].stroke.width, 1.25);
    assert_eq!(faint[0].points.len(), 100);
    assert!(near(faint[0].points[0].x - area.left(), 150.0));
    assert!(near(faint[0].points[99].x - area.left(), 199.5));
    assert!(all_y_near(&faint[0], area, 22.5));
}

/// 音符 (識別子 1) の元音源の範囲を `start`〜`end` にして無音にした、カーブの境目の場面。
fn sm9_edge_fixture(label: &str, start: u64, end: u64) -> Fixture {
    let mut fixture = Fixture::vocal_fixture_without_analysis(label);
    let mut muted = note(1, start as i64, end - start, 6000.0, 1.0);
    muted.muted = true;
    fixture.install_analysis(vec![muted], Some(frames()));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

#[test]
fn sm9_the_curve_changes_color_at_the_start_of_a_muted_note() {
    // 音符は元音源 30000〜48000 = フレーム 125〜199 (x 62.5〜99.5)。 カーブの 1 本目 (フレーム 100〜199) は、
    // 音符の外の 100〜124 が通常の色、中の 125〜199 が薄い色。 色が変わる所の線分 (フレーム 124〜125) は、
    // 手前のフレーム (音符の外) の色で、薄い色の線は境のフレーム 125 の点から始まる
    let fixture = sm9_edge_fixture("vocal-sm9-edge-start", 30000, 48000);
    let area = fixture.vocal_area();
    let normal = paths_colored(&fixture, CURVE);
    let faint = paths_colored(&fixture, faint_curve());
    // 通常の色: フレーム 100〜125 の 26 点と、音符の外の 2 本目 (フレーム 300〜399) の 100 点
    assert_eq!(normal.len(), 2);
    assert_eq!(normal[0].points.len(), 26);
    assert!(near(normal[0].points[25].x - area.left(), 62.5));
    assert_eq!(normal[1].points.len(), 100);
    // 薄い色: フレーム 125〜199 の 75 点
    assert_eq!(faint.len(), 1);
    assert_eq!(faint[0].points.len(), 75);
    assert!(near(faint[0].points[0].x - area.left(), 62.5));
    assert!(near(faint[0].points[0].y - area.top(), 41.5 - 0.19 * 25.0));
    assert!(near(faint[0].points[74].x - area.left(), 99.5));
}

#[test]
fn sm9_the_curve_changes_color_at_the_end_of_a_muted_note() {
    // 音符は元音源 30000〜42000 = フレーム 125〜174 (x 62.5〜87)。 有声の区間 (フレーム 100〜199) の中で、
    // 100〜125 が通常の色、125〜175 が薄い色、175〜199 が通常の色。 終わりの境の線分 (フレーム 174〜175) は、
    // 手前のフレーム (音符の中) の色の薄い色で、通常の色の線は境のフレーム 175 の点から始まる
    let fixture = sm9_edge_fixture("vocal-sm9-edge-end", 30000, 42000);
    let area = fixture.vocal_area();
    let normal = paths_colored(&fixture, CURVE);
    let faint = paths_colored(&fixture, faint_curve());
    assert_eq!(normal.len(), 3);
    assert_eq!(normal[0].points.len(), 26);
    assert_eq!(normal[1].points.len(), 25);
    assert!(near(normal[1].points[0].x - area.left(), 87.5));
    assert!(near(normal[1].points[0].y - area.top(), 41.5 - 0.19 * 75.0));
    assert!(near(normal[1].points[24].x - area.left(), 99.5));
    assert_eq!(normal[2].points.len(), 100);
    assert_eq!(faint.len(), 1);
    assert_eq!(faint[0].points.len(), 51);
    assert!(near(faint[0].points[0].x - area.left(), 62.5));
    assert!(near(faint[0].points[50].x - area.left(), 87.5));
}

#[test]
fn sm9_a_muted_weak_note_is_drawn_gray_with_a_solid_outline() {
    // 信頼度 0.49 の音符 B (識別子 2) を無音にする。 薄い橙の塗りと破線ではなく、灰色の塗りと灰色の実線の輪郭になる
    let mut fixture = Fixture::vocal_fixture("vocal-sm9-weak");
    let track = fixture.track_id(0);
    let applied = fixture.session_mut().apply(Command::SetNotesMuted {
        track,
        notes: vec![NoteId(2)],
        muted: true,
    });
    assert!(applied);
    fixture.harness.run();
    let area = fixture.vocal_area();
    let muted = note_rects(&fixture, muted_note_fill());
    assert_eq!(muted.len(), 1);
    let expected = Rect::from_min_max(
        Pos2::new(area.left() + 300.0, area.top() + 14.5),
        Pos2::new(area.left() + 350.0, area.top() + 30.5),
    );
    assert!(rect_near(muted[0].rect, expected), "{:?}", muted[0].rect);
    assert_eq!(
        outline_of(&fixture, &muted[0]).stroke,
        Stroke::new(1.0, MUTED_GRAY)
    );
    assert!(note_rects(&fixture, weak_note_fill()).is_empty());
    // 破線の線分 (音符の橙の 1 px) が右の領域にない
    let outline = Stroke::new(1.0, NOTE_OUTLINE);
    let dashes = fixture
        .segments()
        .into_iter()
        .filter(|(points, stroke)| *stroke == outline && points[0].y >= area.top())
        .count();
    assert_eq!(dashes, 0);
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
    // 斜線: 2 px の線、135 度 (右上がり)。 幅 50 px、高さ 12 px の最初の帯に 8 本
    // (線の中心の x + y が √2 × (1 + 5k) の 9 本のうち、左上の角の k = 0 の 1 本は、角の丸みの外に出るため描かない)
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
    assert_eq!(in_first.len(), 8, "{hatch:?}");
    // 斜線はすべて、いずれかの帯の四角の中にあり、傾きは 45 度 (右上がり)
    for points in &hatch {
        let in_band = sorted.iter().any(|shape| {
            let rect = shape.rect.expand(1e-3);
            rect.contains(points[0]) && rect.contains(points[1])
        });
        assert!(in_band, "{points:?}");
        assert!(near(points[1].x - points[0].x, points[0].y - points[1].y));
    }
    // 2 本目の中心線 (k = 1: 帯の左上の角から x + y = √2 × 6): 帯の左の辺の 1 px 内側から上の辺の 1 px 内側まで
    let band = sorted[0].rect;
    let sqrt2 = std::f32::consts::SQRT_2;
    let first = in_first
        .iter()
        .find(|points| near(points[0].x, band.left() + 1.0))
        .copied();
    assert!(first.is_some(), "帯の左端の 1 px 内側に始まる斜線がある");
    if let Some(first) = first {
        assert!(
            near(first[0].y, band.top() + 6.0 * sqrt2 - 1.0),
            "{first:?}"
        );
        assert!(
            near(first[1].x, band.left() + 6.0 * sqrt2 - 1.0),
            "{first:?}"
        );
        assert!(near(first[1].y, band.top() + 1.0), "{first:?}");
    }
    // 4 本目の中心線 (k = 3。 間隔は 5 px の √2 倍): 上の辺の 1 px 内側の x = 帯の左端 + √2 × 16 − 1
    let fourth_top = band.left() + sqrt2 * 16.0 - 1.0;
    assert!(
        in_first
            .iter()
            .any(|points| near(points[1].y, band.top() + 1.0) && near(points[1].x, fourth_top)),
        "上の辺に 4 本目がある"
    );
}

/// `point` が、`rect` を角の丸み `radius` の角丸四角にした図形の中にあるか (境界を含む。 1e-3 の余裕)。
fn inside_rounded_rect(rect: Rect, radius: f32, point: Pos2) -> bool {
    let eps = 1e-3;
    if point.x < rect.left() - eps
        || point.x > rect.right() + eps
        || point.y < rect.top() - eps
        || point.y > rect.bottom() + eps
    {
        return false;
    }
    // 角の正方形の中にあるときは、円弧の中心からの距離が radius 以下
    let center = Pos2::new(
        point.x.clamp(rect.left() + radius, rect.right() - radius),
        point.y.clamp(rect.top() + radius, rect.bottom() - radius),
    );
    (point - center).length() <= radius + eps
}

#[test]
fn e6_the_hatch_stays_inside_the_rounded_band_including_its_2_px_stroke() {
    let fixture = Fixture::vocal_fixture("vocal-e6-hatch");
    let bands: Vec<Rect> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.stroke.color == BAND_OUTLINE)
        .map(|shape| shape.rect)
        .collect();
    assert_eq!(bands.len(), 2);
    let hatch: Vec<[Pos2; 2]> = fixture
        .segments()
        .into_iter()
        .filter(|(_, stroke)| *stroke == Stroke::new(2.0, HATCH))
        .map(|(points, _)| points)
        .collect();
    // 幅 50 px の帯に 8 本 (k = 1〜8)、幅 30 px の帯に 5 本 (k = 1〜5。 k = 0 は左上の角、k = 6 の x + y = √2 × 31 = 43.8 は
    // 右下の角の外)
    assert_eq!(hatch.len(), 13);
    // 線の太さ 2 px の四角の 4 つの角 (端点を、線に垂直に ±1 px 動かした点) が、角の丸みの内側にある
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for points in &hatch {
        let band = bands
            .iter()
            .find(|band| band.expand(1e-3).contains(points[0]))
            .copied();
        assert!(band.is_some(), "{points:?} は帯の中");
        let Some(band) = band else { continue };
        for end in points {
            for sign in [-1.0f32, 1.0] {
                let corner = Pos2::new(end.x + sign * half, end.y + sign * half);
                assert!(
                    inside_rounded_rect(band, 3.0, corner),
                    "{points:?} の角 {corner:?} は帯 {band:?} の外"
                );
            }
        }
    }
    // 検査の関数自体が、角の外 (角丸の外) を外と判定する
    let band = bands[0];
    assert!(!inside_rounded_rect(
        band,
        3.0,
        band.left_top() + vec2(0.3, 0.3)
    ));
    assert!(inside_rounded_rect(
        band,
        3.0,
        band.left_top() + vec2(3.0, 0.0)
    ));
    assert!(inside_rounded_rect(
        band,
        3.0,
        band.left_top() + vec2(1.0, 2.0)
    ));
    assert!(!inside_rounded_rect(
        band,
        3.0,
        band.left_top() - vec2(0.1, 0.0)
    ));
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
    let height_before = f64::from(fixture.vocal_area().height());
    fixture
        .session_mut()
        .apply(Command::RemoveTrack { track: id });
    fixture.harness.run();
    assert_background_only(&fixture, "トラックを削除した直後");
    // 表示対象がなくなると、縦の表示位置は C4 (6000 セント) を表示の高さの中央に置き直す: 921.5 − 高さ ÷ 2。
    // 高さはステータス表示が 1 行のときのもの (削除の前と同じ) で、その後ステータス表示の知らせの行が増えて下段が低くなる
    let scroll = fixture.app().vocal_editor().axis.scroll_px();
    let expected = 921.5 - height_before / 2.0;
    assert!(
        (scroll - expected).abs() <= 0.0625,
        "削除の後: {scroll} と {expected}"
    );
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    // 表示対象が戻り、音符 A が描かれる。 縦の表示位置は、音符の中心音高の中央値 6050 セントの置き直し: 912 − 高さ ÷ 2。
    // 知らせの行がある描画で合わせても、高さは 1 行のときのもの
    assert_eq!(note_rects(&fixture, note_fill()).len(), 1);
    let scroll = fixture.app().vocal_editor().axis.scroll_px();
    let expected = 912.0 - height_before / 2.0;
    assert!(
        (scroll - expected).abs() <= 0.0625,
        "元に戻した後: {scroll} と {expected}"
    );
}

// ---- 範囲の外・フレームの値がないとき ----

#[test]
fn notes_outside_the_view_are_not_painted_and_the_edges_are_cut_at_the_area() {
    // 開始位置補正を −0.5 秒 (−24000) にして、音符はその分だけ後ろに置く。 音符を置くため、音源は 20 秒にする
    let mut fixture = Fixture::vocal_fixture_of_seconds("vocal-clip", 20);
    // D: 時刻 −0.5〜0.5 秒 (x −50〜50)。 C: 中心 9000 セントで表示の上の外 (y < 0)。
    // E: 12〜13 秒 (x 1200〜1300) で右の外。 F: 9.5〜10.5 秒 (x 950〜1050) で右の端をまたぐ
    let notes = vec![
        note(1, 0, 48000, 6000.0, 1.0),
        note(2, 72000, 48000, 9000.0, 1.0),
        note(4, 480_000, 48000, 6000.0, 1.0),
        note(3, 600_000, 48000, 6000.0, 1.0),
    ];
    // 開始位置補正のコマンドは再生の計画を作るので、フレーズは元音源時刻の順に並べる (1 音符ずつ)
    fixture.install_analysis(notes, Some(frames()));
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track,
        samples: FrameOffset(-24000),
    }));
    fixture.harness.run();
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
        // ホイールもパニックせず、縦軸の制限を保つ (左の列の幅は 0 なので、右の領域の上で回す)
        fixture.hover(area.center());
        for mods in [NONE, ALT, CTRL] {
            fixture.lines(3.0, mods);
            fixture.lines(-30.0, mods);
            fixture.lines(30.0, mods);
        }
        let axis = fixture.app().vocal_editor().axis;
        assert!(
            (8.0..=48.0).contains(&axis.px_per_semitone()),
            "{height}: 拡大率 {}",
            axis.px_per_semitone()
        );
        assert!(
            (0.0..=88.0 * axis.px_per_semitone()).contains(&axis.scroll_px()),
            "{height}: ホイールの後のスクロール量 {}",
            axis.scroll_px()
        );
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

// ---- E7〜E9: マウスホイール ----

/// 縦軸 (`PitchAxis`) の範囲の高さ。 88 段 × 拡大率 19 px。
const RANGE_HEIGHT_19: f64 = 1672.0;

impl Fixture {
    fn scroll_px(&self) -> f64 {
        self.app().vocal_editor().axis.scroll_px()
    }

    fn px_per_semitone(&self) -> f64 {
        self.app().vocal_editor().axis.px_per_semitone()
    }

    /// 右の領域の、左端から `x`、上端から `y` の位置。
    pub(super) fn vocal_pos(&self, x: f32, y: f32) -> Pos2 {
        let area = self.vocal_area();
        Pos2::new(area.left() + x, area.top() + y)
    }

    /// 左の列の、左端から `x`、上端から `y` の位置。
    fn keys_pos(&self, x: f32, y: f32) -> Pos2 {
        let keys = self.vocal_keys();
        Pos2::new(keys.left() + x, keys.top() + y)
    }

    /// 「表示」>「ピッチカーブ」の項目を押す。
    fn click_curve_item(&mut self) {
        self.open_menu(&["表示"]);
        let node = self.menu_check("ピッチカーブ");
        assert!(node.is_some(), "「ピッチカーブ」の項目がある");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 「表示」>「ピッチカーブ」のチェックの状態。 見た後にメニューを閉じる。
    fn curve_item_checked(&mut self) -> Option<Toggled> {
        self.open_menu(&["表示"]);
        let checked = self.menu_checked("ピッチカーブ");
        self.click_menu("表示");
        assert_eq!(self.menu_count(), 1, "メニューを閉じた (メニューバーだけ)");
        checked
    }

    /// ウィンドウの高さを `height` にして描き直す。
    fn resize_height(&mut self, height: f32) {
        self.size.y = height;
        let size = self.size;
        self.harness.set_size(size);
        self.harness.run();
    }
}

#[test]
fn e7_the_wheel_scrolls_the_pitch_axis_by_40_px_per_notch_toward_lower_pitches() {
    let mut fixture = Fixture::vocal_fixture("vocal-e7a");
    let area = fixture.vocal_area();
    fixture.hover(area.center());
    assert_eq!(fixture.scroll_px(), 880.0);
    // 手前に 1 段: 40 px。 C4 の段の上端 (6050 セント) は y = 32 から −8 に動き、低い音高が見える
    fixture.lines(1.0, NONE);
    assert_eq!(fixture.scroll_px(), 920.0);
    assert_eq!(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(6050.0)),
        -8.0
    );
    // 奥に 2 段
    fixture.lines(-2.0, NONE);
    assert_eq!(fixture.scroll_px(), 840.0);
    // ピクセル単位は 40 px で 1 段 (端数は持ち越す)
    fixture.pixels(20.0, NONE);
    assert_eq!(fixture.scroll_px(), 840.0);
    fixture.pixels(20.0, NONE);
    assert_eq!(fixture.scroll_px(), 880.0);
    // 横は動かない
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    assert_eq!(fixture.px_per_semitone(), 19.0);
    // 左の列の上でも同じ
    let keys = fixture.vocal_keys();
    fixture.hover(keys.center());
    fixture.lines(1.0, NONE);
    assert_eq!(fixture.scroll_px(), 920.0);
}

#[test]
fn e7_the_scroll_stops_at_the_top_and_the_bottom_of_the_range() {
    // 上端
    let mut fixture = Fixture::vocal_fixture("vocal-e7b");
    let area = fixture.vocal_area();
    fixture.scroll_vocal_to(1);
    assert_eq!(fixture.scroll_px(), 40.0);
    fixture.hover(area.center());
    fixture.lines(-1.0, NONE);
    assert_eq!(fixture.scroll_px(), 0.0);
    fixture.lines(-1.0, NONE);
    assert_eq!(fixture.scroll_px(), 0.0);
    fixture.lines(-5.0, NONE);
    assert_eq!(fixture.scroll_px(), 0.0);
    assert_eq!(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(10850.0)),
        0.0
    );
    // 下端: 範囲の下端 (2050 セント) が表示の下端に来る
    let height = f64::from(area.height());
    fixture.scroll_vocal_to(1000);
    let bottom = RANGE_HEIGHT_19 - height;
    assert_close(fixture.scroll_px(), bottom, "下端");
    fixture.lines(1.0, NONE);
    assert_close(fixture.scroll_px(), bottom, "下端でさらに手前に回す");
    fixture.lines(-1.0, NONE);
    assert_close(fixture.scroll_px(), bottom - 40.0, "奥に 1 段");
    fixture.lines(1.0, NONE);
    assert_close(fixture.scroll_px(), bottom, "手前に 1 段で下端");
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(2050.0)),
        height,
        "範囲の下端の y",
    );
}

#[test]
fn e7_a_taller_lower_pane_never_shows_below_the_range_and_a_short_range_sits_at_the_top() {
    let mut fixture = Fixture::vocal_fixture("vocal-e7c");
    let area = fixture.vocal_area();
    let height = f64::from(area.height());
    fixture.scroll_vocal_to(1000);
    assert_close(fixture.scroll_px(), RANGE_HEIGHT_19 - height, "下端");
    // ウィンドウを高くし、上段と下段の境界を上へ動かして下段を高くすると、範囲の下端が表示の下端のまま (範囲の外が見えない)
    fixture.resize_height(1900.0);
    let handle = must(fixture.app().layout().lower_handle, "lower_handle").center();
    fixture.drag(handle, handle - vec2(0.0, 700.0));
    let taller = f64::from(fixture.vocal_area().height());
    assert!(taller > height && taller > 704.0, "{height} → {taller}");
    assert_eq!(fixture.app().vocal_editor().axis.view_height(), taller);
    assert_close(fixture.scroll_px(), RANGE_HEIGHT_19 - taller, "高くした後");
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(2050.0)),
        taller,
        "範囲の下端の y",
    );
    // 拡大率を 8 px にすると、範囲 (704 px) が表示の高さより小さくなり、範囲の上端が表示の上端に来る
    let center = fixture.vocal_area().center();
    fixture.hover(center);
    fixture.lines(20.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 8.0);
    assert_eq!(fixture.scroll_px(), 0.0);
    assert_eq!(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(10850.0)),
        0.0
    );
    // その状態では縦にスクロールできない
    fixture.lines(3.0, NONE);
    assert_eq!(fixture.scroll_px(), 0.0);
    fixture.lines(-3.0, NONE);
    assert_eq!(fixture.scroll_px(), 0.0);
}

#[test]
fn e8_alt_wheel_zooms_vertically_keeping_the_pitch_under_the_pointer() {
    let mut fixture = Fixture::vocal_fixture("vocal-e8a");
    // y = 32 は C4 の段の上端 (6050 セント)
    let pos = fixture.vocal_pos(500.0, 32.0);
    fixture.hover(pos);
    assert_eq!(fixture.px_per_semitone(), 19.0);
    // 奥に 1 段: 1.25 倍。 6050 セントは y = 32 のまま: 48 半音 × 23.75 − 32 = 1108
    fixture.lines(-1.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 23.75);
    assert_close(fixture.scroll_px(), 1108.0, "ポインターの音高を保つ");
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(6050.0)),
        32.0,
        "6050 セントの y",
    );
    // 手前に 1 段: 1 ÷ 1.25 倍で元に戻る
    fixture.lines(1.0, ALT);
    assert_close(fixture.px_per_semitone(), 19.0, "元の拡大率");
    assert_close(fixture.scroll_px(), 880.0, "元の縦の表示位置");
    // 横は動かない
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn e8_alt_wheel_stops_at_8_px_and_48_px() {
    let mut fixture = Fixture::vocal_fixture("vocal-e8b");
    let pos = fixture.vocal_pos(500.0, 32.0);
    fixture.hover(pos);
    fixture.lines(-20.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 48.0);
    fixture.lines(-1.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 48.0);
    // 上限から 1 段縮小: 48 ÷ 1.25 = 38.4
    fixture.lines(1.0, ALT);
    assert_close(fixture.px_per_semitone(), 38.4, "上限から 1 段");
    fixture.lines(20.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 8.0);
    fixture.lines(1.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 8.0);
    // 下限から 1 段拡大: 8 × 1.25 = 10
    fixture.lines(-1.0, ALT);
    assert_close(fixture.px_per_semitone(), 10.0, "下限から 1 段");
}

#[test]
fn e8_alt_shift_wheel_is_also_a_vertical_zoom_and_the_left_column_zooms_too() {
    let mut fixture = Fixture::vocal_fixture("vocal-e8c");
    let pos = fixture.vocal_pos(500.0, 32.0);
    fixture.hover(pos);
    fixture.lines(-1.0, ALT_SHIFT);
    assert_eq!(fixture.px_per_semitone(), 23.75);
    assert_eq!(
        fixture.app().viewport().start_sec,
        Seconds(0.0),
        "横は動かない"
    );
    // 左の列の上で、ポインターの y の音高を保つ
    let pos = fixture.keys_pos(20.0, 32.0);
    fixture.hover(pos);
    fixture.lines(1.0, ALT);
    assert_close(fixture.px_per_semitone(), 19.0, "左の列で縮小");
    assert_close(
        fixture.scroll_px(),
        880.0,
        "左の列で縮小した後の縦の表示位置",
    );
    // Ctrl を押していれば Alt があっても横の拡大・縮小 (縦は動かない)
    let pos = fixture.vocal_pos(400.0, 32.0);
    fixture.hover(pos);
    // 奥へ 4 段 = 2 倍 (1 段は 2^(1/4) 倍)
    fixture.lines(-4.0, CTRL_ALT);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_close(fixture.px_per_semitone(), 19.0, "縦の拡大率は変わらない");
}

#[test]
fn e8_the_alt_fraction_is_separate_from_the_plain_fraction() {
    let mut fixture = Fixture::vocal_fixture("vocal-e8d");
    let pos = fixture.vocal_pos(500.0, 32.0);
    fixture.hover(pos);
    fixture.pixels(-20.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 19.0, "半段では動かない");
    // 修飾キーなしの −20 px は、Alt の端数と合わさらない (縦のスクロールは 1 段にならない)
    fixture.pixels(-20.0, NONE);
    assert_eq!(fixture.scroll_px(), 880.0);
    assert_eq!(fixture.px_per_semitone(), 19.0);
    // Alt の端数は −0.5 のまま。 もう 1 回足すと 1 段 (拡大)
    fixture.pixels(-20.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 23.75);
}

/// タイムラインの上 (x = 400) と、ボーカル編集の右の領域の上 (x = 400) で、同じ `steps` (修飾キーと、手前を正にした
/// 行数) を順に回したあとの拡大率と表示開始時刻 (`(タイムライン, ボーカル編集)`)。
fn viewports_after(label: &str, steps: &[(Modifiers, f32)]) -> ((f64, Seconds), (f64, Seconds)) {
    let mut on_timeline = Fixture::vocal_fixture(&format!("{label}-t"));
    let pos = on_timeline.lanes_pos(400.0, 10.0);
    on_timeline.hover(pos);
    for (mods, toward_user) in steps {
        on_timeline.lines(*toward_user, *mods);
    }
    let viewport = on_timeline.app().viewport();
    let timeline = (viewport.pixels_per_second, viewport.start_sec);

    let mut on_editor = Fixture::vocal_fixture(&format!("{label}-v"));
    let pos = on_editor.vocal_pos(400.0, 100.0);
    on_editor.hover(pos);
    for (mods, toward_user) in steps {
        on_editor.lines(*toward_user, *mods);
    }
    let viewport = on_editor.app().viewport();
    (timeline, (viewport.pixels_per_second, viewport.start_sec))
}

#[test]
fn e9_ctrl_and_shift_wheel_over_the_right_area_match_the_timeline() {
    // Ctrl + 奥に 4 段 (1 段は 2^(1/4) 倍): x = 400 (4 秒) を固定点に 200 px/秒。 表示開始 = 4 − 400 ÷ 200 = 2 秒
    let (timeline, editor) = viewports_after("vocal-e9a", &[(CTRL, -4.0)]);
    assert_eq!(timeline, (200.0, Seconds(2.0)));
    assert_eq!(editor, timeline);
    // Ctrl + 手前に 4 段: 50 px/秒。 表示開始 = 4 − 400 ÷ 50 = −4 を 0 に制限
    let (timeline, editor) = viewports_after("vocal-e9b", &[(CTRL, 4.0)]);
    assert_eq!(timeline, (50.0, Seconds(0.0)));
    assert_eq!(editor, timeline);
    // 拡大した後の Shift + 手前に 1 段: 表示幅 5 秒の 10% = 0.5 秒だけ後ろ
    let (timeline, editor) = viewports_after("vocal-e9c", &[(CTRL, -4.0), (SHIFT, 1.0)]);
    assert_eq!(timeline, (200.0, Seconds(2.5)));
    assert_eq!(editor, timeline);
    // Shift + 奥に 1 段: 0.5 秒だけ前
    let (timeline, editor) = viewports_after("vocal-e9d", &[(CTRL, -4.0), (SHIFT, -1.0)]);
    assert_eq!(timeline, (200.0, Seconds(1.5)));
    assert_eq!(editor, timeline);
}

#[test]
fn e9_ctrl_wheel_over_the_left_column_zooms_about_the_center_of_the_view() {
    let mut fixture = Fixture::vocal_fixture("vocal-e9e");
    let pos = fixture.keys_pos(20.0, 100.0);
    fixture.hover(pos);
    // 表示幅 1000 px の中央 (x = 500) の 5 秒を固定点にする (奥へ 4 段 = 2 倍): 5 − 500 ÷ 200 = 2.5
    fixture.lines(-4.0, CTRL);
    let viewport = fixture.app().viewport();
    assert_eq!(viewport.pixels_per_second, 200.0);
    assert_eq!(viewport.start_sec, Seconds(2.5));
    assert_eq!(viewport.x_to_time(viewport.center_x()), Seconds(5.0));
    // 縦は動かない
    assert_eq!(fixture.scroll_px(), 880.0);
    // Shift は左の列の上でも横のスクロール: 表示幅 5 秒の 10% = 0.5 秒
    fixture.lines(1.0, SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(3.0));
}

#[test]
fn e9_the_wheel_over_the_mixer_tab_does_nothing() {
    let mut fixture = Fixture::vocal_fixture("vocal-e9f");
    fixture.click_button("ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
    let lower = must(fixture.app().layout().lower, "lower");
    let tabs = must(fixture.app().layout().lower_tabs, "lower_tabs");
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let content_y = (tabs.bottom() + lower.bottom()) / 2.0;
    let axis = fixture.app().vocal_editor().axis;
    let viewport = fixture.app().viewport();
    // 右の領域の位置と、左の列の位置
    for x in [timeline.center().x, lower.left() + 10.0] {
        fixture.hover(Pos2::new(x, content_y));
        for mods in [NONE, SHIFT, CTRL, ALT, ALT_SHIFT, CTRL_ALT] {
            fixture.lines(2.0, mods);
            fixture.lines(-2.0, mods);
            fixture.pixels(40.0, mods);
        }
    }
    assert_eq!(fixture.app().vocal_editor().axis, axis);
    assert_eq!(fixture.app().viewport(), viewport);
    assert_eq!(fixture.app().vertical_scroll(), 0.0);
}

#[test]
fn e9_alt_wheel_over_the_timeline_and_the_track_list_is_the_lane_scroll_as_before() {
    let mut fixture = Fixture::new("vocal-e9g");
    fixture.load_long_tracks(10);
    fixture.calibrate_default(Some(1000.0));
    let axis = fixture.app().vocal_editor().axis;
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(1.0, ALT);
    assert_eq!(fixture.app().vertical_scroll(), 40.0);
    // 端数は修飾キーなしと共有する: Alt の 20 px と、なしの 20 px で 1 段
    fixture.pixels(20.0, ALT);
    assert_eq!(fixture.app().vertical_scroll(), 40.0);
    fixture.pixels(20.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 80.0);
    // Alt と Shift は Shift (横のスクロール): 表示幅 10 秒の 10% = 1 秒
    fixture.lines(1.0, ALT_SHIFT);
    assert_eq!(fixture.app().vertical_scroll(), 80.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.0));
    // トラック一覧の上でも同じ
    let list = must(fixture.app().layout().track_list, "track_list");
    fixture.hover(list.center());
    fixture.lines(1.0, ALT);
    assert_eq!(fixture.app().vertical_scroll(), 120.0);
    // 縦軸は動かない
    assert_eq!(fixture.app().vocal_editor().axis, axis);
}

// ---- E10: 「表示」>「ピッチカーブ」 ----

#[test]
fn e10_the_pitch_curve_item_is_enabled_checked_and_toggles_the_curve() {
    let mut fixture = Fixture::vocal_fixture("vocal-e10a");
    assert!(fixture.app().vocal_editor().show_curve);
    assert_eq!(curve_paths(&fixture).len(), 2, "起動直後はカーブが描かれる");
    fixture.open_menu(&["表示"]);
    assert_eq!(fixture.menu_checked("ピッチカーブ"), Some(Toggled::True));
    assert!(
        fixture
            .menu_check("ピッチカーブ")
            .is_some_and(|node| !node.accesskit_node().is_disabled()),
        "「ピッチカーブ」は有効"
    );
    // 「お手本のピッチ」は無効のまま
    assert_eq!(fixture.menu_checked("お手本のピッチ"), Some(Toggled::False));
    assert_eq!(fixture.popup_disabled_labels(), ["お手本のピッチ"]);
    fixture.click_menu("表示");

    // 押すとカーブが消えてチェックが外れる
    fixture.click_curve_item();
    assert!(!fixture.app().vocal_editor().show_curve);
    assert!(curve_paths(&fixture).is_empty(), "カーブの線が消える");
    // 音符・無声区間・目盛りは残る
    assert_eq!(note_rects(&fixture, note_fill()).len(), 1);
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .any(|shape| shape.stroke.color == BAND_OUTLINE)
    );
    assert_eq!(fixture.curve_item_checked(), Some(Toggled::False));

    // もう一度押すと戻る
    fixture.click_curve_item();
    assert!(fixture.app().vocal_editor().show_curve);
    assert_eq!(curve_paths(&fixture).len(), 2, "カーブの線が戻る");
    assert_eq!(fixture.curve_item_checked(), Some(Toggled::True));
}

#[test]
fn e10_the_curve_visibility_is_not_saved_and_survives_new_and_open() {
    let mut fixture = Fixture::vocal_fixture("vocal-e10b");
    fixture.click_curve_item();
    assert!(!fixture.app().vocal_editor().show_curve);
    let song = fixture.save_as("e10");
    // 保存した project.json に、この状態のキーがない
    let json = std::fs::read_to_string(song.join("project.json")).unwrap();
    for key in [
        "show_curve",
        "pitch_curve",
        "px_per_semitone",
        "scroll_px",
        "ピッチカーブ",
    ] {
        assert!(!json.contains(key), "project.json に「{key}」がある");
    }
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert!(!fixture.app().vocal_editor().show_curve, "新規のあと");
    assert_eq!(fixture.curve_item_checked(), Some(Toggled::False));
    fixture.open_dir(&song);
    assert_eq!(fixture.track_count(), 1);
    assert!(!fixture.app().vocal_editor().show_curve, "開いたあと");
    assert_eq!(fixture.curve_item_checked(), Some(Toggled::False));
    // 開いた解析結果のカーブは、非表示のままでは描かれず、表示に戻すと描かれる
    assert!(curve_paths(&fixture).is_empty());
    fixture.click_curve_item();
    assert_eq!(curve_paths(&fixture).len(), 2);
}

// ---- E11: 縦の表示位置の置き直し ----

/// 解析のフレームを持つ 1 つの音符のリスト。 中心音高が `centers` の音符を、時刻 1 秒から 0.5 秒ずつ並べる。
fn notes_with_centers(centers: &[f64]) -> Vec<Note> {
    centers
        .iter()
        .enumerate()
        .map(|(index, center)| {
            note(
                index as u64 + 1,
                48000 + 24000 * index as i64,
                24000,
                *center,
                1.0,
            )
        })
        .collect()
}

#[test]
fn e11_a_new_target_centers_the_median_pitch_and_no_notes_centers_c4() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("vocal-e11a");
    fixture.load_wav("b.wav", RATE, RATE as usize * 10);
    fixture.load_wav("c.wav", RATE, RATE as usize * 10);
    fixture.install_analysis_on(0, notes_with_centers(&[6000.0, 6100.0]), Some(frames()));
    fixture.install_analysis_on(
        1,
        notes_with_centers(&[7000.0, 7200.0, 7400.0]),
        Some(frames()),
    );
    let height = f64::from(fixture.vocal_area().height());
    // 表示対象は先頭 (6000, 6100 の中央値 6050)。 0 個から 2 個になって置き直した
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(6050.0)),
        height / 2.0,
        "先頭のトラックの中央値 6050",
    );
    // 縦にスクロールした後、表示対象を 2 番目のトラックに変える: 中央値 7200 が中央
    fixture.scroll_vocal_to(5);
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(7200.0)),
        height / 2.0,
        "2 番目のトラックの中央値 7200",
    );
    // (10850 − 7200) ÷ 100 × 19 − 高さ ÷ 2 = 693.5 − 高さ ÷ 2
    assert_close(fixture.scroll_px(), 693.5 - height / 2.0, "縦の表示位置");
    // 音符のないトラックでは C4 (6000 セント) が中央
    fixture.click_row(2);
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(6000.0)),
        height / 2.0,
        "音符がないと C4",
    );
    assert_close(
        fixture.scroll_px(),
        921.5 - height / 2.0,
        "縦の表示位置 (C4)",
    );
}

#[test]
fn e11_notes_going_from_zero_to_some_recenter_but_other_changes_keep_the_scroll() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("vocal-e11b");
    let height = f64::from(fixture.vocal_area().height());
    // 解析結果がない (音符 0 個): C4 が中央
    assert_close(fixture.scroll_px(), 921.5 - height / 2.0, "音符がない");
    // 解析結果だけで音符がない状態にしても、置き直さない (0 個のまま)
    fixture.scroll_vocal_to(3);
    fixture.install_analysis(Vec::new(), Some(frames()));
    assert_eq!(fixture.scroll_px(), 120.0, "0 個のまま");
    // 0 個から 1 個以上になると、中央値が中央に来る: 6400 → 845.5 − 高さ ÷ 2
    fixture.install_analysis(notes_with_centers(&[6400.0]), Some(frames()));
    assert_close(fixture.scroll_px(), 845.5 - height / 2.0, "0 個から 1 個");
    // 縦にスクロールした後、音符が変わっても (1 個以上のまま) 動かない
    fixture.scroll_vocal_to(7);
    fixture.install_analysis(notes_with_centers(&[5000.0, 5200.0]), Some(frames()));
    assert_eq!(fixture.scroll_px(), 280.0, "1 個以上のまま音符が変わった");
    // 音符が 0 個に戻っても動かない。 また 1 個以上になると置き直す
    fixture.install_analysis(Vec::new(), Some(frames()));
    assert_eq!(fixture.scroll_px(), 280.0, "0 個に戻った");
    fixture.install_analysis(notes_with_centers(&[6400.0]), Some(frames()));
    assert_close(
        fixture.scroll_px(),
        845.5 - height / 2.0,
        "もう一度 0 個から 1 個",
    );
}

#[test]
fn e11_opening_a_project_with_the_same_track_id_recenters_and_keeps_the_zoom() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("vocal-e11c");
    // 開く側のプロジェクト: TrackId 1 の歌ってみたボーカルで、音符の中央値は 7200 セント
    fixture.install_analysis(
        notes_with_centers(&[7100.0, 7200.0, 7300.0]),
        Some(frames()),
    );
    let other = fixture.save_as("other");
    // 今のプロジェクト: 同じ TrackId 1 で、音符の中央値は 6050 セント。 保存して未保存の変更をなくす
    fixture.install_analysis(vec![note_a(), note_b()], Some(frames()));
    let current = fixture.save_as("current");
    assert!(current.exists());
    // 縦にスクロールし、拡大率を変え、カーブを隠す
    fixture.scroll_vocal_to(30);
    let pos = fixture.vocal_pos(500.0, 32.0);
    fixture.hover(pos);
    fixture.lines(-2.0, ALT);
    assert_eq!(fixture.px_per_semitone(), 29.6875);
    fixture.click_curve_item();
    assert!(!fixture.app().vocal_editor().show_curve);
    let height = f64::from(fixture.vocal_area().height());
    let target = fixture.app().selected_track();
    assert_eq!(target, None);
    assert_eq!(fixture.track_id(0), TrackId(1));

    fixture.open_dir(&other);
    // 開いたプロジェクトの解析結果が読み込まれている (TrackId は同じ)
    assert_eq!(fixture.track_id(0), TrackId(1));
    let phrases = fixture
        .track_at(0)
        .analysis
        .as_ref()
        .map(|analysis| analysis.phrases.len());
    assert_eq!(phrases, Some(3), "解析結果を開いた");
    // 中央値 7200 セントが表示の高さの中央。 拡大率とカーブの表示は変わらない
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(7200.0)),
        height / 2.0,
        "開いたプロジェクトの中央値",
    );
    assert_eq!(fixture.px_per_semitone(), 29.6875);
    assert!(!fixture.app().vocal_editor().show_curve);
}

#[test]
fn e11_a_new_project_keeps_the_zoom_and_the_curve_visibility() {
    let mut fixture = Fixture::vocal_fixture("vocal-e11d");
    let pos = fixture.vocal_pos(500.0, 32.0);
    fixture.hover(pos);
    fixture.lines(-2.0, ALT);
    fixture.click_curve_item();
    fixture.save_as("e11d");
    let height = f64::from(fixture.vocal_area().height());
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.px_per_semitone(), 29.6875);
    assert!(!fixture.app().vocal_editor().show_curve);
    // 表示対象がなくなったので、C4 が中央に来る。 置き直しはステータス表示が 1 行のときの高さ (新規の前の高さと同じ) で
    // 合わせる。 その後ステータス表示の知らせの行が増えて下段が低くなっても動かない
    assert_close(
        fixture.app().vocal_editor().axis.cents_to_y(Cents(6000.0)),
        height / 2.0,
        "新規のあと",
    );
}
