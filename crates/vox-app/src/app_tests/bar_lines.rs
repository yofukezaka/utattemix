//! 小節と拍の線と小節番号の画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f131-bar-beat-grid.md` の
//! 検証項目 B4・B6・B7・B10・B11 と、起点のカラオケが参照切れの場面)。
//! 時間ルーラーの上の段・高さ・トラック一覧の見出し・操作 (feature doc f206 の Q1・Q3・Q4・Q6・Q7) もここで確かめる。
//!
//! テンポは 120 BPM 4/4。 拡大率 100 px/秒、表示幅 1000 px では、拍が 50 px、小節が 200 px おき。 期待値の色は
//! literal (拍は白の不透明度 18、小節の頭は 56)。

use egui::accesskit::Toggled;
use egui::epaint::{ColorMode, TextShape};
use egui::{FontId, Rect, Stroke};
use vox_core::{Command, FrameOffset, Seconds};

use super::note_selection::at;
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::vocal_editor::{
    RATE, SCROLL_NOTCHES, curve_paths, frames_with_loudness, near, note, note_a, note_fill,
    note_rects,
};
use super::*;

const LABEL: &str = "小節と拍の線";

fn beat_color() -> Color32 {
    Color32::from_white_alpha(18)
}

fn bar_color() -> Color32 {
    Color32::from_white_alpha(56)
}

/// 拍の線が `first_x` から 50 px おきに 20 本並び、`bars` の位置が小節の頭の列。
fn lines_every_50_px(first_x: f32, bars: &[f32]) -> Vec<(f32, bool)> {
    (0..20u8)
        .map(|index| {
            let x = first_x + 50.0 * f32::from(index);
            (x, bars.contains(&x))
        })
        .collect()
}

/// 小節の頭が 0・200・400… px の線。
fn lines_from_zero() -> Vec<(f32, bool)> {
    lines_every_50_px(0.0, &[0.0, 200.0, 400.0, 600.0, 800.0])
}

#[track_caller]
fn assert_lines(actual: &[(f32, bool)], expected: &[(f32, bool)], what: &str) {
    let same = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, e)| near(a.0, e.0) && a.1 == e.1);
    assert!(same, "{what}\nactual   {actual:?}\nexpected {expected:?}");
}

fn is_grid_line(shape: &Shape) -> bool {
    matches!(shape, Shape::LineSegment { stroke, .. }
        if stroke.color == beat_color() || stroke.color == bar_color())
}

impl Fixture {
    /// 120 BPM の区切りを 1 つ置く (小節の頭は起点)。
    pub(super) fn set_tempo_120(&mut self) {
        assert!(self.session_mut().apply(Command::SetTempoBpm {
            at: Seconds(0.0),
            bpm: 120.0,
            keep_beats: false,
        }));
        self.harness.run();
    }

    /// 線の色の図形の (2 点, 太さ, 小節の頭か)。 描いた順。
    pub(super) fn grid_segments(&self) -> Vec<([Pos2; 2], f32, bool)> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == beat_color() || stroke.color == bar_color() =>
                {
                    Some((points, stroke.width, stroke.color == bar_color()))
                }
                _ => None,
            })
            .collect()
    }

    /// `area` の上端から下端まで引いた線の (`area` の左端からの x, 小節の頭か)。 左から順。
    fn grid_lines_in(&self, area: Rect) -> Vec<(f32, bool)> {
        let mut lines: Vec<(f32, bool)> = self
            .grid_segments()
            .into_iter()
            .filter(|(points, _, _)| {
                points[0].x == points[1].x
                    && near(points[0].y, area.top())
                    && near(points[1].y, area.bottom())
            })
            .map(|(points, _, bar)| (points[0].x - area.left(), bar))
            .collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        lines
    }

    fn lanes(&self) -> Rect {
        must(self.app().layout().lanes, "lanes")
    }

    fn ruler(&self) -> Rect {
        must(self.app().layout().ruler, "ruler")
    }

    fn text_shapes(&self) -> Vec<TextShape> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) => Some(text),
                _ => None,
            })
            .collect()
    }

    /// 時間ルーラーの上端から `dy` の位置を左上にする文字の (ルーラーの左端からの x, 文字)。 左から順。
    fn ruler_texts_at(&self, dy: f32) -> Vec<(f32, String)> {
        let ruler = self.ruler();
        let mut texts: Vec<(f32, String)> = self
            .text_shapes()
            .into_iter()
            .filter(|text| {
                (text.pos.y - (ruler.top() + dy)).abs() < 0.5 && ruler.contains(text.pos)
            })
            .map(|text| (text.pos.x - ruler.left(), text.galley.text().to_string()))
            .collect();
        texts.sort_by(|a, b| a.0.total_cmp(&b.0));
        texts
    }

    /// 下の段 (上端から 15 px) の小節番号。
    pub(super) fn bar_numbers(&self) -> Vec<(f32, String)> {
        self.ruler_texts_at(15.0)
    }

    /// 「表示」>「小節と拍の線」のチェックの状態。 見た後にメニューを閉じる。
    #[track_caller]
    fn grid_item_checked(&mut self) -> Option<Toggled> {
        self.open_menu(&["表示"]);
        let checked = self.menu_checked(LABEL);
        self.click_menu("表示");
        checked
    }

    /// 長さ 20 秒のカラオケ音源を読み込む。
    fn load_karaoke(&mut self, name: &str) {
        let path = self.tmp.write(name, &silent_wav(20, &[]));
        self.start_load("カラオケ音源", &path);
        self.wait_jobs_and_reopen();
    }

    /// レーン `lane` を右へ 50 px ドラッグして、押したままにする。 離す位置を返す。
    fn drag_lane_50_px_without_release(&mut self, lane: u8) -> Pos2 {
        let from = self.lanes_pos(500.0, 48.0 + 96.0 * f32::from(lane));
        let to = from + vec2(50.0, 0.0);
        self.press_with(from, NONE);
        self.move_to(to);
        to
    }

    fn release_lane(&mut self, pos: Pos2) {
        self.release_with(pos, NONE);
        self.harness.run();
        assert!(!self.session().in_transaction(), "ドラッグが終わった");
    }
}

fn number_texts(expected: &[(f32, &str)]) -> Vec<(f32, String)> {
    expected
        .iter()
        .map(|&(x, text)| (x, text.to_string()))
        .collect()
}

#[track_caller]
fn assert_numbers(actual: &[(f32, String)], expected: &[(f32, &str)]) {
    let same = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (a.0 - e.0).abs() < 0.5 && a.1 == e.1);
    assert!(
        same,
        "actual   {actual:?}\nexpected {:?}",
        number_texts(expected)
    );
}

// ---- B4: 2 か所の線と、描く順 ----

/// 歌ってみたボーカル 2 本 (表示対象は先頭。 2 本目は半透明の音符) の場面に、テンポを置いたもの。
fn two_lane_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    for name in ["cover0.wav", "cover1.wav"] {
        fixture.load_wav(name, RATE, RATE as usize * 10);
    }
    fixture.calibrate_default(Some(1000.0));
    fixture.install_analysis_on(0, vec![note_a()], Some(frames_with_loudness(|_| -30.0)));
    fixture.install_analysis_on(1, vec![note(11, 144_000, 24000, 6000.0, 1.0)], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.set_tempo_120();
    fixture
}

#[test]
fn b4_the_timeline_and_the_vocal_editor_draw_the_lines_at_the_same_x() {
    let fixture = two_lane_scene("grid-b4");
    let lanes = fixture.lanes();
    let area = fixture.vocal_area();
    assert!(near(lanes.left(), area.left()), "横軸の左端が同じ");
    // レーンの表示領域は、レーン 2 本より高い (レーンのない下の部分にも線がある)
    assert!(lanes.height() > 192.0);
    assert_lines(
        &fixture.grid_lines_in(lanes),
        &lines_from_zero(),
        "タイムライン",
    );
    assert_lines(
        &fixture.grid_lines_in(area),
        &lines_from_zero(),
        "ボーカル編集",
    );
    let segments = fixture.grid_segments();
    assert_eq!(
        segments.len(),
        40,
        "ほかの場所 (声の大きさの欄など) には引かない"
    );
    assert!(segments.iter().all(|&(_, width, _)| width == 1.0));
}

#[test]
fn b4_the_lines_are_behind_the_waveform_notes_and_curve() {
    let fixture = two_lane_scene("grid-b4-order");
    let lanes = fixture.lanes();
    let area = fixture.vocal_area();
    let shapes = fixture.shapes();
    // 2 点の y が `rect` の上端と下端の線 (線の色) の、最初と最後の位置
    let grid_range = |rect: Rect| {
        let indices: Vec<usize> = shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| {
                is_grid_line(shape)
                    && matches!(shape, Shape::LineSegment { points, .. }
                        if near(points[0].y, rect.top()) && near(points[1].y, rect.bottom()))
            })
            .map(|(index, _)| index)
            .collect();
        assert_eq!(indices.len(), 20);
        (indices[0], indices[19])
    };
    let last_of = |predicate: &dyn Fn(&Shape) -> bool| {
        let found = shapes.iter().rposition(predicate);
        assert!(found.is_some(), "図形がある");
        found.unwrap_or(usize::MAX)
    };
    let first_of = |predicate: &dyn Fn(&Shape) -> bool| {
        let found = shapes.iter().position(predicate);
        assert!(found.is_some(), "図形がある");
        found.unwrap_or(0)
    };

    let (timeline_first, timeline_last) = grid_range(lanes);
    // 2 本目のレーンの背景と、2 本のレーンの下の区切り線より後
    let alternate = last_of(
        &|shape| matches!(shape, Shape::Rect(rect) if rect.fill == Color32::from_rgb(0x15, 0x17, 0x1D)),
    );
    assert!(alternate < timeline_first, "レーンの背景より後");
    for bottom in [96.0, 192.0] {
        let separator = first_of(&|shape| {
            matches!(shape, Shape::LineSegment { points, .. }
                if near(points[0].y, lanes.top() + bottom) && near(points[1].y, lanes.top() + bottom))
        });
        assert!(separator < timeline_first, "区切り線より後");
    }
    let waveform = first_of(&|shape| {
        matches!(shape, Shape::LineSegment { points, stroke }
            if ROLE_COLORS.contains(&stroke.color) && points[0].x == points[1].x)
    });
    assert!(timeline_last < waveform, "波形より前");

    let (vocal_first, vocal_last) = grid_range(area);
    // 段の背景と、無声区間の帯より後
    let row = last_of(&|shape| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == Color32::from_rgb(0x19, 0x1C, 0x22) && area.intersects(rect.rect))
    });
    let hatch = last_of(&|shape| {
        matches!(shape, Shape::LineSegment { stroke, .. }
            if stroke.color == Color32::from_rgb(0x6B, 0x72, 0x85))
    });
    assert!(row < vocal_first, "段の背景より後");
    assert!(hatch < vocal_first, "無声区間の帯より後");
    // 半透明の音符、音符、ピッチカーブより前
    let overlay = first_of(&|shape| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == Color32::from_rgba_unmultiplied(0xB4, 0xBC, 0xCC, 56))
    });
    let note_body =
        first_of(&|shape| matches!(shape, Shape::Rect(rect) if rect.fill == note_fill()));
    let curve = first_of(&|shape| {
        matches!(shape, Shape::Path(path)
            if path.stroke.color == ColorMode::Solid(Color32::from_rgb(0xFF, 0xE2, 0xC2)))
    });
    assert!(vocal_last < overlay, "半透明の音符より前");
    assert!(vocal_last < note_body, "音符より前");
    assert!(vocal_last < curve, "ピッチカーブより前");
    assert!(!curve_paths(&fixture).is_empty());
}

// ---- B6: テンポがないとき、音符を動かしたとき ----

#[test]
fn b6_no_tempo_no_lines_and_moving_a_note_keeps_the_lines() {
    let mut fixture = Fixture::vocal_fixture("grid-b6");
    assert!(
        fixture.grid_segments().is_empty(),
        "テンポがなければ線がない"
    );
    assert!(fixture.bar_numbers().is_empty(), "番号もない");
    assert!(
        near(fixture.ruler().height(), 30.0),
        "テンポがなくても 30 px"
    );

    fixture.set_tempo_120();
    let lanes = fixture.lanes();
    let area = fixture.vocal_area();
    assert_lines(&fixture.grid_lines_in(area), &lines_from_zero(), "動かす前");
    let before = note_rects(&fixture, note_fill())[0].rect.left();
    // 音符 A の本体の中央 (x 150) を 30 px 右へドラッグする
    let from = at(&fixture, 150.0, 41.5);
    fixture.drag(from, from + vec2(30.0, 0.0));
    let after = note_rects(&fixture, note_fill())[0].rect.left();
    assert!(
        after - before > 5.0,
        "音符の開始位置が動いた: {before} → {after}"
    );
    assert_lines(
        &fixture.grid_lines_in(area),
        &lines_from_zero(),
        "ボーカル編集",
    );
    assert_lines(
        &fixture.grid_lines_in(lanes),
        &lines_from_zero(),
        "タイムライン",
    );
}

// ---- B7: 時間ルーラー ----

#[test]
fn b7_the_ruler_is_30_px_with_bar_numbers_in_the_lower_row() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("grid-b7");
    fixture.set_tempo_120();
    let ruler = fixture.ruler();
    assert!(near(ruler.height(), 30.0), "{}", ruler.height());
    // トラック一覧の見出しも 30 px
    let list = must(fixture.app().layout().track_list, "track_list");
    let first_row = fixture.app().layout().track_list_row_tops[0];
    assert!(
        near(first_row - list.top(), 30.0),
        "{}",
        first_row - list.top()
    );
    assert!(near(fixture.lanes().top(), ruler.top() + 30.0));

    assert_numbers(
        &fixture.bar_numbers(),
        &[
            (3.0, "1"),
            (203.0, "2"),
            (403.0, "3"),
            (603.0, "4"),
            (803.0, "5"),
        ],
    );
    // 上の段の時刻の文字は縦線の 4 px 右から始まり、文字の行の箱の上端が上の段の上端の 1 px 上にある。
    // 時刻を置く位置は時間ルーラーの矩形の外なので、上へ 1 px 広げた矩形で集める
    let text_area = Rect::from_min_max(Pos2::new(ruler.left(), ruler.top() - 1.0), ruler.max);
    let mut times: Vec<TextShape> = fixture
        .text_shapes()
        .into_iter()
        .filter(|text| text_area.contains(text.pos) && text.galley.text().contains(':'))
        .collect();
    times.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
    let labels: Vec<(f32, String)> = times
        .iter()
        .map(|text| (text.pos.x - ruler.left(), text.galley.text().to_string()))
        .collect();
    assert_numbers(
        &labels,
        &[
            (4.0, "0:00"),
            (104.0, "0:01"),
            (204.0, "0:02"),
            (304.0, "0:03"),
            (404.0, "0:04"),
            (504.0, "0:05"),
            (604.0, "0:06"),
            (704.0, "0:07"),
            (804.0, "0:08"),
            (904.0, "0:09"),
        ],
    );
    for text in &times {
        assert!(
            near(text.pos.y, ruler.top() - 1.0),
            "{} の行の箱の上端: 段の上端から {} px",
            text.galley.text(),
            text.pos.y - ruler.top()
        );
    }
    // 番号と時刻のラベルは同じ大きさと色
    let format_of = |content: &str| {
        let found = fixture
            .text_shapes()
            .into_iter()
            .find(|text| text_area.contains(text.pos) && text.galley.text() == content);
        let text = found.expect("文字がある");
        let format = text.galley.job.sections[0].format.clone();
        (format.font_id, format.color)
    };
    let tick_color = Color32::from_rgb(0x9A, 0xA1, 0xB2);
    assert_eq!(format_of("0:00"), (FontId::proportional(11.0), tick_color));
    assert_eq!(format_of("2"), (FontId::proportional(11.0), tick_color));
    // 目盛りの縦線は、上の段の上端から下端まで (下の段には伸ばさない)
    let mut ticks: Vec<([Pos2; 2], Stroke)> = fixture
        .segments()
        .into_iter()
        .filter(|(points, stroke)| stroke.color == tick_color && ruler.contains(points[0]))
        .collect();
    ticks.sort_by(|a, b| a.0[0].x.total_cmp(&b.0[0].x));
    assert_eq!(ticks.len(), 10);
    for ((points, stroke), x) in ticks
        .iter()
        .zip((0u8..).map(|index| 100.0 * f32::from(index)))
    {
        assert!(
            near(points[0].x - ruler.left(), x)
                && near(points[1].x - ruler.left(), x)
                && near(points[0].y, ruler.top())
                && near(points[1].y, ruler.top() + 14.0)
                && stroke.width == 1.0,
            "x {x} の縦線: {points:?} {stroke:?}"
        );
    }
}

#[test]
fn b7_the_lower_row_takes_clicks_and_drags_like_the_upper_row() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("grid-b7-input");
    fixture.set_tempo_120();
    let ruler = fixture.ruler();
    let lower_row = |x: f32| Pos2::new(ruler.left() + x, ruler.top() + 22.0);
    fixture.click_at(lower_row(300.0));
    assert_close(fixture.app().playhead().0, 3.0, "再生位置");
    fixture.drag(lower_row(100.0), lower_row(300.0));
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(3.0)))
    );
}

// ---- f206 Q6: 段の境と時間ルーラーの下端の操作 ----

#[test]
fn q6_both_sides_of_the_row_border_seek_and_select() {
    for dy in [13.0, 15.0] {
        let mut fixture = Fixture::vocal_fixture_without_analysis("grid-q6-input");
        fixture.set_tempo_120();
        fixture.click_at(fixture.ruler_at(300.0, dy));
        assert_close(
            fixture.app().playhead().0,
            3.0,
            &format!("dy {dy}: 再生位置"),
        );
        let (from, to) = (fixture.ruler_at(100.0, dy), fixture.ruler_at(300.0, dy));
        fixture.drag(from, to);
        assert_eq!(
            fixture.app().selection(),
            Some((Seconds(1.0), Seconds(3.0))),
            "dy {dy}"
        );
    }
}

#[test]
fn q6_both_sides_of_the_row_border_grab_the_range_edges() {
    for dy in [13.0, 15.0] {
        let mut fixture = Fixture::vocal_fixture_without_analysis("grid-q6-loop");
        fixture.put_loop_range(1.0, 3.0);
        let (from, to) = (fixture.ruler_at(100.0, dy), fixture.ruler_at(200.0, dy));
        fixture.drag(from, to);
        fixture.assert_loop_range(2.0, 3.0);

        // ループ範囲の端は範囲選択の端より先につかむので、範囲選択は別の場面で確かめる
        let mut fixture = Fixture::vocal_fixture_without_analysis("grid-q6-selection");
        fixture.put_selection(1.0, 3.0);
        let (from, to) = (fixture.ruler_at(100.0, dy), fixture.ruler_at(200.0, dy));
        fixture.drag(from, to);
        fixture.assert_selection(Some((2.0, 3.0)));
    }
}

#[test]
fn q6_a_drag_just_below_the_ruler_moves_the_lane_instead_of_selecting() {
    // 上端から 29 px は時間ルーラー: 範囲を選び、トラックは動かない
    let mut fixture = Fixture::vocal_fixture_without_analysis("grid-q6-ruler");
    let (from, to) = (fixture.ruler_at(100.0, 29.0), fixture.ruler_at(300.0, 29.0));
    fixture.drag(from, to);
    fixture.assert_selection(Some((1.0, 3.0)));
    assert_eq!(fixture.track_at(0).offset, FrameOffset(0), "dy 29");

    // 上端から 31 px と 33 px はレーン: 開始位置が 2 秒 (100 px/秒、48 kHz) 動き、範囲は選ばない
    for dy in [31.0, 33.0] {
        let mut fixture = Fixture::vocal_fixture_without_analysis("grid-q6-lane");
        let (from, to) = (fixture.ruler_at(100.0, dy), fixture.ruler_at(300.0, dy));
        fixture.drag(from, to);
        assert_eq!(fixture.app().selection(), None, "dy {dy}");
        assert_eq!(fixture.track_at(0).offset, FrameOffset(96_000), "dy {dy}");
    }
}

// ---- B10: 「表示」>「小節と拍の線」 ----

#[test]
fn b10_the_view_menu_hides_the_lines_and_the_numbers() {
    let mut fixture = Fixture::vocal_fixture("grid-b10");
    fixture.set_tempo_120();
    fixture.save_as("grid-b10");
    assert_eq!(
        fixture.grid_item_checked(),
        Some(Toggled::True),
        "起動時は表示"
    );
    let project_line = fixture.project_line();
    let history = fixture.history();
    assert_eq!(fixture.grid_segments().len(), 40);
    assert_eq!(fixture.bar_numbers().len(), 5);

    fixture.choose_menu_check("表示", LABEL);
    assert!(fixture.grid_segments().is_empty(), "2 か所の線が消える");
    assert!(fixture.bar_numbers().is_empty(), "番号が消える");
    assert!(
        near(fixture.ruler().height(), 30.0),
        "ルーラーは 30 px のまま"
    );
    assert_eq!(fixture.history(), history, "履歴は増えない");
    assert_eq!(
        fixture.project_line(),
        project_line,
        "未保存の印は変わらない"
    );
    assert_eq!(fixture.grid_item_checked(), Some(Toggled::False));

    fixture.choose_menu_check("表示", LABEL);
    assert_eq!(fixture.grid_segments().len(), 40);
    assert_eq!(fixture.bar_numbers().len(), 5);
}

#[test]
fn b10_new_and_open_keep_the_setting_and_it_is_not_saved() {
    let mut fixture = Fixture::vocal_fixture("grid-b10-save");
    fixture.set_tempo_120();
    fixture.choose_menu_check("表示", LABEL);
    let saved = fixture.save_as("grid-b10-save");

    let project_files = files_under(&saved);
    assert!(
        project_files.iter().any(|(name, _)| name == "project.json"),
        "保存で project.json が書かれている"
    );
    let setting_files = files_under(&fixture.tmp.path().join("settings"));
    for (name, bytes) in project_files.iter().chain(&setting_files) {
        for needle in ["grid_lines", LABEL] {
            assert!(
                !contains_ignore_case(bytes, needle),
                "{name} に {needle} がない"
            );
        }
    }
    let mut storage = RecordingStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    for (key, value) in &storage.writes {
        for needle in ["grid_lines", LABEL] {
            assert!(
                !contains_ignore_case(key.as_bytes(), needle)
                    && !contains_ignore_case(value.as_bytes(), needle),
                "永続化の保存先に書いたキー {key} と値に {needle} がない"
            );
        }
    }

    // 新規・開くの後も非表示のまま
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(
        fixture.grid_item_checked(),
        Some(Toggled::False),
        "新規のあと"
    );
    fixture.open_dir(&saved);
    assert_eq!(
        fixture.grid_item_checked(),
        Some(Toggled::False),
        "開いたあと"
    );
    assert!(fixture.grid_segments().is_empty(), "開いたあとも線がない");
    fixture.choose_menu_check("表示", LABEL);
    assert!(!fixture.grid_segments().is_empty(), "表示に戻すと線が出る");

    // 同じ設定のフォルダで起動し直すと表示に戻る
    fixture.choose_menu_check("表示", LABEL);
    let settings_dir = fixture.tmp.path().join("settings");
    let mut restarted = Fixture::with_config("grid-b10-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert_eq!(restarted.grid_item_checked(), Some(Toggled::True));
}

// ---- B11: 線はカラオケと一緒に動く ----

/// 1 つ目のカラオケを右へ 50 px ドラッグしている途中と離した後、線が 50 px 右になり、元に戻すと戻る。
#[track_caller]
fn assert_lines_follow_the_first_karaoke(fixture: &mut Fixture) {
    let lanes = fixture.lanes();
    let moved = lines_every_50_px(0.0, &[50.0, 250.0, 450.0, 650.0, 850.0]);
    assert_lines(
        &fixture.grid_lines_in(lanes),
        &lines_from_zero(),
        "ドラッグの前",
    );
    let release = fixture.drag_lane_50_px_without_release(0);
    assert!(fixture.session().in_transaction(), "ドラッグの途中");
    assert_lines(&fixture.grid_lines_in(fixture.lanes()), &moved, "途中");
    fixture.release_lane(release);
    assert_eq!(fixture.track_at(0).offset, FrameOffset(4000));
    assert_lines(&fixture.grid_lines_in(fixture.lanes()), &moved, "離した後");
    fixture.edit_menu("元に戻す");
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &lines_from_zero(),
        "元に戻した後",
    );
}

#[test]
fn b11_the_lines_move_with_the_only_karaoke() {
    let mut fixture = Fixture::new("grid-b11-one");
    fixture.load_karaoke("karaoke.wav");
    fixture.calibrate_default(Some(1000.0));
    fixture.set_tempo_120();
    // 表示対象 (歌ってみたボーカル) がないボーカル編集には引かない。 線はタイムラインの 20 本だけ
    assert_lines(
        &fixture.grid_lines_in(fixture.vocal_area()),
        &[],
        "表示対象のないボーカル編集",
    );
    assert_eq!(fixture.grid_segments().len(), 20);
    assert_lines_follow_the_first_karaoke(&mut fixture);
}

#[test]
fn b11_the_lines_move_with_the_first_of_two_karaoke_tracks() {
    let mut fixture = Fixture::new("grid-b11-two");
    fixture.load_karaoke("karaoke.wav");
    fixture.load_karaoke("second.wav");
    fixture.calibrate_default(Some(1000.0));
    fixture.set_tempo_120();
    assert_lines_follow_the_first_karaoke(&mut fixture);

    // 2 つ目を動かしても線は同じ
    let release = fixture.drag_lane_50_px_without_release(1);
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &lines_from_zero(),
        "2 つ目のドラッグの途中",
    );
    fixture.release_lane(release);
    assert_eq!(fixture.track_at(1).offset, FrameOffset(4000));
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &lines_from_zero(),
        "2 つ目を離した後",
    );

    // 1 つ目を消した後は線の位置が同じで、2 つ目を動かすと一緒に動く
    fixture.click_row(0);
    fixture.click_menu("トラック");
    fixture.click_button("トラックを削除");
    assert_eq!(fixture.track_count(), 1);
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &lines_from_zero(),
        "1 つ目を消した後",
    );
    let release = fixture.drag_lane_50_px_without_release(0);
    let moved = lines_every_50_px(0.0, &[50.0, 250.0, 450.0, 650.0, 850.0]);
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &moved,
        "残りの途中",
    );
    fixture.release_lane(release);
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &moved,
        "残りを離した後",
    );
}

// ---- 起点のカラオケが参照切れ ----

#[test]
fn a_missing_origin_karaoke_keeps_the_lines_where_they_were() {
    let mut fixture = Fixture::new("grid-missing");
    fixture.load_karaoke("karaoke.wav");
    fixture.calibrate_default(Some(1000.0));
    // 開始位置補正 2000 サンプル (0.25 秒 = 25 px)
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track,
        samples: FrameOffset(2000),
    }));
    fixture.set_tempo_120();
    let expected = lines_every_50_px(25.0, &[25.0, 225.0, 425.0, 625.0, 825.0]);
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &expected,
        "参照切れの前",
    );
    let saved = fixture.save_as("grid-missing");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(fixture.grid_segments().is_empty());
    std::fs::remove_file(fixture.tmp.path().join("karaoke.wav")).expect("音源を消せる");
    fixture.open_dir(&saved);
    let source = fixture.track_at(0).source;
    assert!(
        fixture.session().missing_source(&source).is_some(),
        "参照切れになっている"
    );
    assert_lines(
        &fixture.grid_lines_in(fixture.lanes()),
        &expected,
        "参照切れ",
    );
    assert_numbers(
        &fixture.bar_numbers(),
        &[
            (28.0, "1"),
            (228.0, "2"),
            (428.0, "3"),
            (628.0, "4"),
            (828.0, "5"),
        ],
    );
}
