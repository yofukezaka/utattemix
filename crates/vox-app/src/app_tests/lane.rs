//! レーンのドラッグ・表示・非表示・表示範囲の制限の画面のテスト (feature doc f005 の `### 開始位置補正` の
//! O5〜O6・O8〜O9、`### 画面 (egui_kittest)` の U7・U12、`### 再生中の編集の反映` の P2)。
//!
//! 期待値は feature doc の表の literal。 ポインターの操作は届いたイベントを 1 フレームにまとめて処理させる
//! (実機で押す・動かす・離すが 1 フレームにまとまる場合も含め、結果は同じになる)。 待ちは使わない。

// feature doc の表の値 (番号付きの信号の値) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use eframe::egui::{CursorIcon, Key, Pos2, Rect, Shape};
use vox_core::{Command, FakeOutput, FrameOffset, Seconds, TrackId};

use super::audio::{read_left, speakers};
use super::*;

impl Fixture {
    /// `index` 番目のレーンの中ほど (縦スクロールなし) で、タイムラインの左端から `x` の位置。
    pub(super) fn lane_pos(&self, x: f32, index: usize) -> Pos2 {
        self.lanes_pos(x, index as f32 * 96.0 + 48.0)
    }

    /// `from_x` で押し、`to_x` まで `steps` 回に分けて動かして離す (同じ高さ)。
    fn lane_drag(&mut self, index: usize, from_x: f32, to_x: f32, steps: usize) {
        let points: Vec<Pos2> = (0..=steps)
            .map(|step| {
                let x = from_x + (to_x - from_x) * step as f32 / steps as f32;
                self.lane_pos(x, index)
            })
            .collect();
        self.drag_through(&points);
    }

    pub(super) fn offset_of(&self, index: usize) -> i64 {
        self.track_at(index).offset.0
    }

    /// 44100 Hz、1 秒のトラックを 1 つ読み込み、表示幅 1000 px、拡大率 100 にそろえる。
    pub(super) fn lane_fixture(label: &str, rate: u32) -> Fixture {
        let mut fixture = Fixture::new(label);
        fixture.load_wav("lane.wav", rate, rate as usize);
        fixture.calibrate_default(Some(1000.0));
        assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
        fixture
    }

    /// 色が役割の色 5 つのどれかの縦線 (波形) のうち、y が `top` 以上 `bottom` 以下にあるものの個数。
    fn waveform_lines_between(&self, top: f32, bottom: f32) -> usize {
        ROLE_COLORS
            .into_iter()
            .map(|color| self.lines_between(color, top, bottom))
            .sum()
    }

    fn lane_waveform_lines(&self, index: usize) -> usize {
        let top = self.app().layout().lane_tops[index];
        self.waveform_lines_between(top, top + 96.0)
    }

    /// 表示開始時刻を `seconds` (拡大率 100、表示幅 1000 px) まで Shift+ホイールで動かす。
    fn scroll_start_to(&mut self, seconds: f32) {
        let pos = self.lanes_pos(250.0, 10.0);
        self.hover(pos);
        self.lines(seconds, SHIFT);
    }
}

// ---- O5: レーンのドラッグ ----

#[test]
fn o5_a_ten_moves_to_the_right_add_22050_and_one_history() {
    let mut fixture = Fixture::lane_fixture("o5a", 44100);
    let before = fixture.history();
    fixture.lane_drag(0, 100.0, 150.0, 10);
    assert_eq!(fixture.offset_of(0), 22050);
    assert_eq!(fixture.history(), before + 1);
    assert_eq!(
        fixture.app().playhead(),
        Seconds(0.0),
        "ドラッグは再生位置を変えない"
    );
    assert!(!fixture.session().in_transaction());
}

#[test]
fn o5_b_three_pixels_is_a_click_that_seeks() {
    let mut fixture = Fixture::lane_fixture("o5b", 44100);
    let before = fixture.history();
    fixture.lane_drag(0, 100.0, 103.0, 3);
    assert_eq!(fixture.offset_of(0), 0);
    assert_eq!(fixture.history(), before);
    assert_eq!(
        fixture.app().playhead(),
        Seconds(1.0),
        "クリックは再生位置の指定"
    );
}

#[test]
fn o5_c_four_pixels_is_a_drag_that_adds_1764() {
    let mut fixture = Fixture::lane_fixture("o5c", 44100);
    let before = fixture.history();
    fixture.lane_drag(0, 100.0, 104.0, 1);
    assert_eq!(fixture.offset_of(0), 1764);
    assert_eq!(fixture.history(), before + 1);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn o5_d_returning_to_the_press_position_is_still_a_drag_and_changes_nothing() {
    let mut fixture = Fixture::lane_fixture("o5d", 44100);
    let before = fixture.history();
    let points = [
        fixture.lane_pos(100.0, 0),
        fixture.lane_pos(150.0, 0),
        fixture.lane_pos(100.0, 0),
    ];
    fixture.drag_through(&points);
    assert_eq!(fixture.offset_of(0), 0);
    assert_eq!(
        fixture.history(),
        before,
        "変わらないドラッグは履歴に積まない"
    );
    assert_eq!(
        fixture.app().playhead(),
        Seconds(0.0),
        "一度 4 px 以上動いたのでドラッグ。 再生位置は変わらない"
    );
    assert!(!fixture.session().in_transaction());
}

/// 100 から「拡大」を 8 回押して拡大率 25600 にする。
fn zoom_to_25600(fixture: &mut Fixture) {
    for _ in 0..8 {
        fixture.click_button("拡大");
    }
    assert_eq!(fixture.app().viewport().pixels_per_second, 25600.0);
}

#[test]
fn o5_e_four_pixels_to_the_right_at_25600_add_8() {
    let mut fixture = Fixture::lane_fixture("o5e", 48000);
    zoom_to_25600(&mut fixture);
    fixture.lane_drag(0, 100.0, 104.0, 1);
    assert_eq!(
        fixture.offset_of(0),
        8,
        "4 ÷ 25600 × 48000 = 7.5 を 0 から遠い方へ"
    );
}

#[test]
fn o5_f_four_pixels_to_the_left_at_25600_add_minus_8() {
    let mut fixture = Fixture::lane_fixture("o5f", 48000);
    zoom_to_25600(&mut fixture);
    fixture.lane_drag(0, 104.0, 100.0, 1);
    assert_eq!(fixture.offset_of(0), -8, "-7.5 を 0 から遠い方へ");
}

#[test]
fn o5_g_a_drag_outside_the_timeline_uses_the_whole_movement() {
    let mut fixture = Fixture::lane_fixture("o5g", 44100);
    let before = fixture.history();
    // x = 900 で押し、タイムラインの右の外 (x = 1200) で離す
    fixture.lane_drag(0, 900.0, 1200.0, 1);
    assert_eq!(
        fixture.offset_of(0),
        132300,
        "Δx = 300 px を切り詰めずに使う"
    );
    assert_eq!(fixture.history(), before + 1);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn o5_a_drag_in_the_second_lane_changes_only_that_track() {
    let mut fixture = Fixture::new("o5-second");
    fixture.load_wav("a.wav", 44100, 44100);
    fixture.load_wav("b.wav", 44100, 44100);
    fixture.calibrate_default(Some(1000.0));
    fixture.lane_drag(1, 100.0, 150.0, 5);
    assert_eq!(fixture.offset_of(0), 0);
    assert_eq!(fixture.offset_of(1), 22050);
}

/// 2 つのトラック (a、b) を読み込み、a を選んで「トラックを削除」で消す (b だけが先頭のレーンになる)。
fn fixture_with_the_first_track_deleted(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_wav("a.wav", 44100, 44100);
    fixture.load_wav("b.wav", 44100, 44100);
    fixture.calibrate_default(Some(1000.0));
    fixture.click_row(0);
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.track_at(0).name, "b");
    fixture
}

#[test]
fn o5_the_drag_moves_the_track_pressed_even_if_the_order_changes_before_the_first_move() {
    let mut fixture = fixture_with_the_first_track_deleted("o5-order");
    // b のレーン (先頭) を押したまま、Ctrl+Z で a が先頭に戻る (b は 2 番目になる)
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(fixture.track_at(0).name, "a");

    let to = fixture.lane_pos(150.0, 0);
    fixture.harness.hover_at(to);
    fixture.harness.drop_at(to);
    fixture.harness.run();
    assert_eq!(fixture.offset_of(0), 0, "a は動かない");
    assert_eq!(fixture.offset_of(1), 22050, "押した b が 0.5 秒動く");
    assert!(!fixture.session().in_transaction());
}

#[test]
fn o5_the_drag_does_nothing_if_the_pressed_track_is_gone_before_the_first_move() {
    let mut fixture = Fixture::new("o5-gone");
    fixture.load_wav("a.wav", 44100, 44100);
    fixture.load_wav("b.wav", 44100, 44100);
    fixture.calibrate_default(Some(1000.0));
    let history = fixture.history();
    // b のレーン (2 番目) を押したまま、Ctrl+Z で b の読み込みが取り消される
    let press = fixture.lane_pos(100.0, 1);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 1);

    let to = fixture.lane_pos(150.0, 0);
    fixture.harness.hover_at(to);
    fixture.harness.drop_at(to);
    fixture.harness.run();
    assert_eq!(fixture.offset_of(0), 0, "残った a は動かない");
    assert_eq!(fixture.history(), history - 1);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn losing_the_window_focus_commits_a_lane_drag() {
    let mut fixture = Fixture::lane_fixture("o5-focus", 44100);
    let before = fixture.history();
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    let moved = fixture.lane_pos(150.0, 0);
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    // 離すイベントが来ないまま、ウィンドウがフォーカスを失う
    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 22050);
    assert_eq!(fixture.history(), before + 1);

    // そのあとに届く離すイベントは、何も変えない
    fixture.harness.drop_at(moved);
    fixture.harness.run();
    assert_eq!(fixture.offset_of(0), 22050);
    assert_eq!(fixture.history(), before + 1);
}

#[test]
fn closing_the_window_during_a_lane_drag_commits_it_and_ends_the_press() {
    let mut fixture = Fixture::lane_fixture("o5-close", 44100);
    let before = fixture.history();
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    let moved = fixture.lane_pos(150.0, 0);
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    // ボタンを押したまま、ウィンドウを閉じる要求が届く (確認のダイアログが出る)
    fixture
        .harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    fixture.harness.step();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 22050, "その時点の値で確定する");
    assert_eq!(fixture.history(), before + 1);

    // 押したまま動かしても、新しいトランザクションを始めず、開始位置補正を変えない
    let later = fixture.lane_pos(250.0, 0);
    fixture.harness.hover_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 22050);

    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 22050);
    assert_eq!(fixture.history(), before + 1);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn losing_the_window_focus_before_a_lane_drag_applies_nothing() {
    let mut fixture = Fixture::lane_fixture("o5-focus-early", 44100);
    let before = fixture.history();
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    fixture.hover(fixture.lane_pos(102.0, 0));

    // ドラッグになる前 (2 px) に、離すイベントが来ないまま、ウィンドウがフォーカスを失う
    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();

    // そのあとの動きと離すイベントは、開始位置補正も再生位置も変えない
    let later = fixture.lane_pos(250.0, 0);
    fixture.hover(later);
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert_eq!(fixture.offset_of(0), 0);
    assert_eq!(fixture.history(), before);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert!(!fixture.session().in_transaction());
}

#[test]
fn a_press_outside_the_timeline_ends_the_lane_press_without_applying_it() {
    let mut fixture = Fixture::lane_fixture("o5-press-outside", 44100);
    let before = fixture.history();
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();

    // 離さずに、タイムラインの外 (トラック一覧との境界) を押す。 動きを挟まずに押すイベントだけを届けるので、
    // レーンはドラッグにならないまま押下が残っている。 新しい押下で、レーンの押下は終わる
    let border = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.frame_with(vec![primary_button(border, true)]);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());

    // 動かして離しても、開始位置補正を変えず、履歴を積まない
    let later = fixture.lane_pos(250.0, 0);
    fixture.hover(later);
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert_eq!(fixture.offset_of(0), 0);
    assert_eq!(fixture.history(), before);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn a_press_outside_the_timeline_during_a_lane_drag_commits_it_at_the_current_value() {
    let mut fixture = Fixture::lane_fixture("o5-press-outside-drag", 44100);
    let before = fixture.history();
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    let moved = fixture.lane_pos(150.0, 0);
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(fixture.offset_of(0), 22050, "仮の版");

    // 離さずに、タイムラインの外 (トラック一覧との境界) を押す。 ドラッグはその時点の値で確定する
    let border = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.frame_with(vec![primary_button(border, true)]);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 22050);
    assert_eq!(fixture.history(), before + 1);

    // そのあとに動かして離しても、開始位置補正を変えず、履歴を積まない
    let later = fixture.lane_pos(250.0, 0);
    fixture.hover(later);
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 22050);
    assert_eq!(fixture.history(), before + 1);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn replacing_the_document_during_a_lane_drag_asks_and_leaves_the_new_document_alone() {
    let mut fixture = Fixture::lane_fixture("o5-replace-drag", 44100);
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    fixture.hover(fixture.lane_pos(150.0, 0));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(fixture.offset_of(0), 22050, "仮の版");

    fixture.replace_by_opening_a_project("lane.wav");
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 0, "新しいドキュメントの値");
    let history = fixture.history();

    // 押したまま動かしても、離しても、新しいドキュメントを変えない
    let later = fixture.lane_pos(250.0, 0);
    fixture.hover(later);
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 0);
    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.offset_of(0), 0);
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn replacing_the_document_before_a_lane_drag_leaves_the_new_document_alone() {
    let mut fixture = Fixture::lane_fixture("o5-replace-press", 44100);
    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    fixture.hover(fixture.lane_pos(102.0, 0));

    fixture.replace_by_opening_a_project("lane.wav");
    let history = fixture.history();

    // 同じ識別子のトラックが新しいドキュメントにあっても、動かしてドラッグを始めない。 離してもクリックにならない
    let later = fixture.lane_pos(250.0, 0);
    fixture.hover(later);
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert_eq!(fixture.offset_of(0), 0);
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert!(!fixture.session().in_transaction());
}

#[test]
fn o5_a_second_drag_starts_from_the_offset_at_the_press() {
    let mut fixture = Fixture::lane_fixture("o5-twice", 44100);
    fixture.lane_drag(0, 100.0, 150.0, 5);
    fixture.lane_drag(0, 100.0, 120.0, 2);
    assert_eq!(fixture.offset_of(0), 22050 + 8820);
    assert_eq!(fixture.history(), 3);
}

#[test]
fn o5_the_offset_is_limited_to_3600_seconds_at_the_edge() {
    let mut fixture = Fixture::lane_fixture("o5-limit", 44100);
    zoom_to_25600(&mut fixture);
    // 3600 秒 = 158760000 サンプル。 Δx = 25600 × 3601 px ≈ 9.2e7 px を一度に動かす
    fixture.lane_drag(0, 100.0, 100.0 + 25600.0 * 3601.0, 1);
    assert_eq!(fixture.offset_of(0), 158_760_000);
}

// ---- M10 (f124): ドラッグと手の印 ----

/// 48000 Hz のトラック 1 つ (歌ってみたボーカル) を、拡大率 51200 で表示する。 1 px は 48000 ÷ 51200 = 0.9375 サンプルで、
/// 丸めて 1 サンプルになる。
fn fixture_where_one_pixel_is_one_frame(label: &str) -> Fixture {
    let mut fixture = Fixture::lane_fixture(label, 48000);
    zoom_to_25600(&mut fixture);
    fixture.click_button("拡大");
    assert_eq!(fixture.app().viewport().pixels_per_second, 51200.0);
    assert_eq!(fixture.track_at(0).role, vox_core::TrackRole::CoverVocal);
    fixture
}

#[test]
fn m10_a_drag_released_at_the_original_position_leaves_no_mark_and_no_history() {
    let mut fixture = fixture_where_one_pixel_is_one_frame("m10-back");
    let before = fixture.history();
    let points = [
        fixture.lane_pos(100.0, 0),
        fixture.lane_pos(150.0, 0),
        fixture.lane_pos(100.0, 0),
    ];
    fixture.drag_through(&points);
    assert_eq!(fixture.offset_of(0), 0);
    assert!(!fixture.track_at(0).offset_by_hand);
    assert_eq!(fixture.history(), before);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn m10_a_drag_released_one_frame_away_marks_the_vocal_and_adds_one_history() {
    let mut fixture = fixture_where_one_pixel_is_one_frame("m10-one");
    let before = fixture.history();
    let points = [
        fixture.lane_pos(100.0, 0),
        fixture.lane_pos(150.0, 0),
        fixture.lane_pos(101.0, 0),
    ];
    fixture.drag_through(&points);
    assert_eq!(fixture.offset_of(0), 1);
    assert!(fixture.track_at(0).offset_by_hand);
    assert_eq!(fixture.history(), before + 1);
}

// ---- O6: 波形の位置とプロジェクトの長さ ----

#[test]
fn o6_the_waveform_starts_at_x_100_for_an_offset_of_one_second() {
    let mut fixture = Fixture::lane_fixture("o6", 48000);
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(48000),
    });
    fixture.harness.run();
    let xs: Vec<f32> = fixture
        .waveform_lines()
        .into_iter()
        .map(|(x, _)| x)
        .collect();
    assert!(!xs.is_empty(), "波形が描かれている");
    let first = xs.iter().copied().fold(f32::INFINITY, f32::min);
    assert_eq!(first, 100.0, "トラックのサンプル 0 は x = 100.0");
    assert_eq!(fixture.session().project_seconds(), Seconds(2.0));

    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(-96000),
    });
    fixture.harness.run();
    assert_eq!(fixture.session().project_seconds(), Seconds(0.0));
}

#[test]
fn o6_a_negative_offset_moves_the_waveform_to_the_left() {
    let mut fixture = Fixture::lane_fixture("o6-neg", 48000);
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(-24000),
    });
    fixture.harness.run();
    let xs: Vec<f32> = fixture
        .waveform_lines()
        .into_iter()
        .map(|(x, _)| x)
        .collect();
    // トラックの終端 (サンプル 48000) は出力時刻 0.5 秒 = x = 50
    let last = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!((49.0..=50.0).contains(&last), "{last}");
}

// ---- O8: 表示開始時刻の制限 ----

#[test]
fn o8_the_view_start_follows_the_project_length_after_delete_undo_and_offset() {
    let mut fixture = Fixture::new("o8");
    fixture.load_wav("a.wav", 48000, 960000);
    fixture.load_wav("b.wav", 48000, 720000);
    fixture.calibrate_default(Some(1000.0));
    fixture.scroll_start_to(10.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(10.0));
    assert_eq!(fixture.session().project_seconds(), Seconds(20.0));

    // (a) A を削除する
    fixture.click_row(0);
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.session().project_seconds(), Seconds(15.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));

    // (b) 続けて Undo する
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.session().project_seconds(), Seconds(20.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));

    // (c) 続けて B の開始位置補正を +240000 (5 秒) にする
    let b = fixture.track_id(1);
    fixture.session_mut().apply(Command::SetOffset {
        track: b,
        samples: FrameOffset(240000),
    });
    fixture.harness.run();
    assert_eq!(fixture.session().project_seconds(), Seconds(20.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));
}

#[test]
fn o8_a_shorter_project_after_an_offset_change_limits_the_view_start() {
    let mut fixture = Fixture::new("o8-offset");
    fixture.load_wav("a.wav", 48000, 960000);
    fixture.calibrate_default(Some(1000.0));
    fixture.scroll_start_to(10.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(10.0));
    let a = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetOffset {
        track: a,
        samples: FrameOffset(-240000),
    });
    fixture.harness.run();
    assert_eq!(fixture.session().project_seconds(), Seconds(15.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));
}

// ---- O9: 全体を表示 ----

#[test]
fn o9_a_fit_all_does_nothing_when_the_length_is_zero() {
    let mut fixture = Fixture::lane_fixture("o9a", 48000);
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(-48000),
    });
    fixture.harness.run();
    assert_eq!(fixture.session().project_seconds(), Seconds(0.0));
    fixture.click_button("全体を表示");
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn o9_b_fit_all_for_a_length_of_one_sample_clamps_the_zoom() {
    let mut fixture = Fixture::lane_fixture("o9b", 48000);
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(-47999),
    });
    fixture.harness.run();
    assert_eq!(fixture.session().project_seconds(), Seconds(1.0 / 48000.0));
    fixture.click_button("全体を表示");
    assert_eq!(
        fixture.app().viewport().pixels_per_second,
        65536.0,
        "計算では 48000000 で、上限に切り詰める"
    );
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

// ---- U7: 非表示のトラック ----

#[test]
fn u7_a_hidden_track_keeps_its_lane_and_row_but_draws_no_waveform() {
    let mut fixture = Fixture::new("u7");
    fixture.show_detail();
    for name in ["trackA.wav", "trackB.wav", "trackC.wav"] {
        fixture.load_wav(name, 8000, 8000);
    }
    fixture.calibrate_default(Some(1000.0));
    let lanes_top = must(fixture.app().layout().lanes, "lanes").top();
    for index in 0..3 {
        assert!(
            fixture.lane_waveform_lines(index) > 0,
            "レーン {index} に波形がある"
        );
    }

    fixture.click_row(0);
    fixture.field("表示").click();
    fixture.harness.run();
    assert!(!fixture.track_at(0).visible);

    assert_eq!(fixture.lane_waveform_lines(0), 0, "A の波形は描かれない");
    assert!(fixture.lane_waveform_lines(1) > 0);
    assert!(fixture.lane_waveform_lines(2) > 0);
    assert!(fixture.has_label("trackA"), "トラック一覧に A の名前が残る");
    let tops = &fixture.app().layout().lane_tops;
    assert_eq!(tops[1] - lanes_top, 96.0, "B のレーンの上端");
    assert_eq!(tops[2] - lanes_top, 192.0, "C のレーンの上端");
    let rows = &fixture.app().layout().track_list_row_tops;
    assert_eq!(rows[1] - rows[0], 96.0, "トラック一覧の行も詰めない");
}

#[test]
fn u7_the_name_of_a_hidden_track_is_dimmed_in_the_track_list() {
    let mut fixture = Fixture::new("u7-dim");
    fixture.show_detail();
    for name in ["trackA.wav", "trackB.wav"] {
        fixture.load_wav(name, 8000, 8000);
    }
    fixture.calibrate_default(Some(1000.0));
    let visible_color = fixture.name_color("trackA");
    assert_eq!(fixture.name_color("trackB"), visible_color);

    fixture.click_row(0);
    fixture.field("表示").click();
    fixture.harness.run();
    let dimmed = fixture.name_color("trackA");
    assert_ne!(dimmed, visible_color, "非表示の名前は薄い色");
    assert_eq!(fixture.name_color("trackB"), visible_color);

    // 表示に戻すと元の色
    fixture.field("表示").click();
    fixture.harness.run();
    assert_eq!(fixture.name_color("trackA"), visible_color);
}

impl Fixture {
    /// トラック一覧に描いたトラック名の文字の色。
    fn name_color(&self, name: &str) -> Color32 {
        let list = must(self.app().layout().track_list, "track_list");
        let colors: Vec<Color32> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == name && list.contains(text.pos) => {
                    Some(crate::test_shapes::text_style(&text).1)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            colors.len(),
            1,
            "トラック一覧に「{name}」が 1 つ描かれている"
        );
        colors[0]
    }
}

// ---- U12: 縦スクロール量の制限と、レーンのない領域のドラッグ ----

#[test]
fn u12_the_vertical_scroll_follows_the_track_count_after_delete_and_undo() {
    let mut fixture = Fixture::new("u12");
    fixture.load_long_tracks(10);
    fixture.calibrate_default(Some(1000.0));
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    // 96 × 10 = 960、表示の高さ 400 → 上限 560 (14 段)
    fixture.lines(14.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 560.0);

    // (a) 最後のトラックを選んで削除する
    fixture.click_row(9);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(9)));
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.track_count(), 9);
    assert_eq!(fixture.app().vertical_scroll(), 464.0);

    // (b) 続けて Undo する
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.track_count(), 10);
    assert_eq!(fixture.app().vertical_scroll(), 464.0);
}

#[test]
fn u12_c_a_drag_below_the_last_lane_changes_nothing() {
    let mut fixture = Fixture::new("u12c");
    fixture.load_long_tracks(3);
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().selection(), None);
    let before = fixture.history();
    // 最後のレーンの下端は 288 px。 その下の x = 100 から x = 300 まで動かして離す
    let from = fixture.lanes_pos(100.0, 348.0);
    let to = fixture.lanes_pos(300.0, 348.0);
    fixture.drag(from, to);
    for index in 0..3 {
        assert_eq!(fixture.offset_of(index), 0, "トラック {index}");
    }
    assert_eq!(fixture.history(), before);
    assert_eq!(fixture.app().selection(), None);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert!(!fixture.session().in_transaction());
}

// ---- P2: ドラッグの最中の仮の版を再生する ----

#[test]
fn p2_playing_during_an_offset_drag_uses_the_draft_and_adds_no_history() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("p2", &fake, None);
    fixture.load_numbered("歌ってみたボーカル");
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    let history = fixture.history();

    // 押して、左へ 10 px 動かし、離さない
    let from = fixture.lane_pos(300.0, 0);
    let to = fixture.lane_pos(290.0, 0);
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.hover_at(to);
    fixture.harness.run_steps(3);
    assert!(fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).offset.0, -4800, "仮の版の開始位置補正");

    fixture.session_mut().play();
    fixture.settle();
    assert_eq!(read_left(&fake, 256)[0], 0.0732574462890625);
    assert_eq!(fixture.history(), history, "履歴は増えていない");

    // 離すと 1 つの履歴になる
    fixture.harness.drop_at(to);
    fixture.harness.run_steps(3);
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
}

// ---- f209 T10・T11・T13: 行ごとに高さが違うレーン ----

/// 縮小の確かめに使う、選んでいる行の背景の色。
const SELECTED_ROW_COLOR: Color32 = Color32::from_rgb(0x26, 0x2A, 0x34);
/// 偶数番目のレーンの背景の色。
const ALTERNATE_LANE_COLOR: Color32 = Color32::from_rgb(0x15, 0x17, 0x1D);

impl Fixture {
    /// `index` 番目のトラックの縮小と展開を、画面の操作を通さずに切り替える。
    fn toggle_collapsed(&mut self, index: usize) {
        let id = self.track_id(index);
        self.harness.state_mut().toggle_collapsed_for_test(id);
        self.harness.run();
    }

    /// 1 秒のトラックを `count` 本読み込み、表示幅 1000 px、表示の高さ 400 px、拡大率 100 にそろえる。
    fn mixed_lanes(label: &str, count: usize) -> Fixture {
        let mut fixture = Fixture::new(label);
        for index in 0..count {
            fixture.load_wav(&format!("t{index}.wav"), 44100, 44100);
        }
        fixture.calibrate_default(Some(1000.0));
        assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
        fixture
    }

    /// レーンの表示領域の上端から測った、各レーンの上端。 トラック一覧の行の上端と同じことも確かめる。
    pub(super) fn lane_offsets(&self) -> Vec<f32> {
        let layout = self.app().layout();
        assert_eq!(
            layout.track_list_row_tops, layout.lane_tops,
            "行とレーンの上端がそろう"
        );
        let lanes_top = must(layout.lanes, "lanes").top();
        layout.lane_tops.iter().map(|top| top - lanes_top).collect()
    }

    /// 塗った矩形のうち、色が `color` のもの。
    fn filled_rects(&self, color: Color32) -> Vec<Rect> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect) if rect.fill == color => Some(rect.rect),
                _ => None,
            })
            .collect()
    }

    /// トラック一覧の各行の役割の色の帯 (幅 4 px) の高さ。 上の行から順。
    pub(super) fn strip_heights(&self) -> Vec<f32> {
        let mut strips: Vec<Rect> = ROLE_COLORS
            .into_iter()
            .flat_map(|color| self.filled_rects(color))
            .filter(|rect| rect.width() == 4.0)
            .collect();
        strips.sort_by(|a, b| a.top().total_cmp(&b.top()));
        strips.iter().map(|rect| rect.height()).collect()
    }

    /// 再生位置を変えずに、選んでいるトラックを `index` 番目にする。
    fn preselect(&mut self, index: usize) {
        let id = self.track_id(index);
        self.harness.state_mut().select_track_for_test(id);
        self.harness.run();
    }
}

#[test]
fn t10_rows_and_lanes_share_the_tops_and_heights_of_each_track() {
    let mut fixture = Fixture::mixed_lanes("f209-tops", 3);
    fixture.preselect(1);
    assert_eq!(fixture.lane_offsets(), [0.0, 96.0, 192.0]);

    fixture.toggle_collapsed(1);
    assert_eq!(fixture.lane_offsets(), [0.0, 96.0, 140.0]);
    assert_eq!(fixture.strip_heights(), [96.0, 44.0, 96.0]);
    let selected: Vec<f32> = fixture
        .filled_rects(SELECTED_ROW_COLOR)
        .iter()
        .map(Rect::height)
        .collect();
    assert_eq!(selected, [44.0], "選んでいる行の背景");

    fixture.toggle_collapsed(1);
    assert_eq!(fixture.lane_offsets(), [0.0, 96.0, 192.0]);
    assert_eq!(fixture.strip_heights(), [96.0, 96.0, 96.0]);
}

#[test]
fn t11_a_click_on_either_side_of_a_lane_boundary_selects_the_track_shown_there() {
    let mut fixture = Fixture::mixed_lanes("f209-click", 3);
    fixture.toggle_collapsed(1);
    // (レーンの上端からの距離, 押す前に選ぶトラック, 押した後に選んでいるトラック)
    for (dy, before, expected) in [
        (95.0, 2, 0),
        (97.0, 0, 1),
        (139.0, 0, 1),
        (141.0, 0, 2),
        (235.0, 0, 2),
        // 最後のレーンより下は、選択を変えない
        (237.0, 0, 0),
    ] {
        fixture.preselect(before);
        let pos = fixture.lanes_pos(500.0, dy);
        fixture.click_at(pos);
        let id: TrackId = fixture.track_id(expected);
        assert_eq!(fixture.app().selected_track(), Some(id), "dy {dy}");
    }
}

#[test]
fn t11_the_offset_drag_moves_the_track_whose_lane_is_pressed() {
    let mut fixture = Fixture::mixed_lanes("f209-drag", 3);
    fixture.toggle_collapsed(1);
    // 右へ 50 px (0.5 秒 = 22050 サンプル) のドラッグを重ねていく
    for (dy, expected) in [
        (95.0, [22050, 0, 0]),
        (97.0, [22050, 22050, 0]),
        (139.0, [22050, 44100, 0]),
        (141.0, [22050, 44100, 22050]),
        (235.0, [22050, 44100, 44100]),
        (237.0, [22050, 44100, 44100]),
    ] {
        let (from, to) = (fixture.lanes_pos(100.0, dy), fixture.lanes_pos(150.0, dy));
        fixture.drag(from, to);
        let offsets = [
            fixture.offset_of(0),
            fixture.offset_of(1),
            fixture.offset_of(2),
        ];
        assert_eq!(offsets, expected, "dy {dy}");
    }
}

#[test]
fn t11_the_grab_cursor_ends_at_the_bottom_of_the_last_lane() {
    let mut fixture = Fixture::mixed_lanes("f209-cursor", 3);
    fixture.toggle_collapsed(1);
    for (dy, expected) in [
        (95.0, CursorIcon::Grab),
        (97.0, CursorIcon::Grab),
        (139.0, CursorIcon::Grab),
        (141.0, CursorIcon::Grab),
        (235.0, CursorIcon::Grab),
        (237.0, CursorIcon::Default),
    ] {
        let pos = fixture.lanes_pos(500.0, dy);
        fixture.hover(pos);
        assert_eq!(fixture.cursor_icon(), expected, "dy {dy}");
    }
}

#[test]
fn t11_the_vertical_scroll_stops_at_the_bottom_of_the_last_row() {
    let mut fixture = Fixture::mixed_lanes("f209-scroll", 8);
    fixture.toggle_collapsed(1);
    fixture.toggle_collapsed(3);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(30.0, NONE);
    // 96 × 6 + 44 × 2 = 664、表示の高さ 400 → 上限 264
    assert_eq!(fixture.app().vertical_scroll(), 264.0);
    let bottom = must(fixture.app().layout().lanes, "lanes").bottom();
    assert_eq!(
        fixture.app().layout().lane_tops[7] + 96.0,
        bottom,
        "最後の行の下端が表示の下端"
    );
    fixture.lines(1.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 264.0);
}

#[test]
fn t11_a_collapsed_lane_draws_its_waveform_and_background_within_44px() {
    let mut fixture = Fixture::new("f209-waveform");
    // 上下いっぱいに振れる信号。 波形の縦線はレーンの高さいっぱいになる
    let samples: Vec<i16> = (0..44100)
        .map(|index| if index % 2 == 0 { i16::MAX } else { i16::MIN })
        .collect();
    let path = fixture
        .tmp
        .write("full.wav", &wav_pcm16(1, 44100, &samples));
    fixture.load(&path);
    fixture.load(&path);
    fixture.calibrate_default(Some(1000.0));
    fixture.toggle_collapsed(1);

    let top = fixture.app().layout().lane_tops[1];
    assert!(
        fixture.lines_between(COVER_VOCAL_COLOR, top, top + 44.0) > 0,
        "縮小したレーンに波形がある"
    );
    let longest = fixture
        .vertical_lines(COVER_VOCAL_COLOR)
        .into_iter()
        .map(|(_, length)| length)
        .fold(0.0, f32::max);
    assert!(
        (90.0..=96.0).contains(&longest),
        "展開したレーンは 96 px: {longest}"
    );
    let collapsed_longest = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::LineSegment { points, stroke }
                if stroke.color == COVER_VOCAL_COLOR
                    && points[0].x == points[1].x
                    && points[0].y.min(points[1].y) >= top =>
            {
                Some((points[0].y - points[1].y).abs())
            }
            _ => None,
        })
        .fold(0.0, f32::max);
    assert!(
        (40.0..=44.0).contains(&collapsed_longest),
        "44 px の高さに合わせて縮む: {collapsed_longest}"
    );
    let backgrounds: Vec<(f32, f32)> = fixture
        .filled_rects(ALTERNATE_LANE_COLOR)
        .iter()
        .map(|rect| (rect.top(), rect.height()))
        .collect();
    assert_eq!(backgrounds, [(top, 44.0)], "偶数番目のレーンの背景");
}

#[test]
fn t11_a_collapsed_missing_lane_keeps_the_reason_text_inside() {
    let (mut fixture, _source, _project) = super::project::s14("f209-missing", None);
    assert_eq!(fixture.missing_rows(), [0]);
    fixture.toggle_collapsed(0);
    assert_eq!(fixture.lane_offsets(), [0.0, 44.0]);
    let top = fixture.app().layout().lane_tops[0];
    let notes: Vec<Rect> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text().starts_with("音源が見つかりません: ") => {
                Some(Rect::from_min_size(text.pos, text.galley.size()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].top() >= top && notes[0].bottom() <= top + 44.0,
        "理由の文が縮小したレーンの中にある: {:?} (レーンの上端 {top})",
        notes[0]
    );
}

#[test]
fn t13_toggling_changes_neither_the_history_nor_the_unsaved_mark() {
    let mut fixture = Fixture::mixed_lanes("f209-history", 2);
    fixture.save_as("kept");
    let history = fixture.history();
    let line = fixture.project_line();
    fixture.toggle_collapsed(1);
    assert_eq!(fixture.strip_heights(), [96.0, 44.0]);
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.project_line(), line);
}

#[test]
fn t13_hiding_and_showing_the_track_list_keeps_the_collapsed_lane() {
    let mut fixture = Fixture::mixed_lanes("f209-hide", 3);
    fixture.toggle_collapsed(1);
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().layout().track_list, None);
    let lanes_top = must(fixture.app().layout().lanes, "lanes").top();
    assert_eq!(fixture.app().layout().lane_tops[2] - lanes_top, 140.0);
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.lane_offsets(), [0.0, 96.0, 140.0]);
}

#[test]
fn t13_a_new_project_starts_expanded() {
    let mut fixture = Fixture::mixed_lanes("f209-new", 2);
    fixture.toggle_collapsed(0);
    assert_eq!(fixture.strip_heights(), [44.0, 96.0]);
    fixture.save_as("before-new");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    fixture.load_wav("next.wav", 44100, 44100);
    assert_eq!(fixture.strip_heights(), [96.0]);
}

#[test]
fn t13_an_opened_project_starts_expanded() {
    let mut fixture = Fixture::mixed_lanes("f209-open", 2);
    fixture.toggle_collapsed(0);
    assert_eq!(fixture.strip_heights(), [44.0, 96.0]);
    let id = fixture.track_id(0);
    fixture.save_as("before-open");
    let source = fixture.tmp.path().join("t0.wav");
    let other = super::project::make_project(fixture.tmp.path(), "other", &[&source], &[]);
    fixture.open_dir(&other);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.track_id(0), id, "同じ識別子のトラックを開いた");
    assert_eq!(fixture.strip_heights(), [96.0]);
}

#[test]
fn t13_a_recovered_project_starts_expanded() {
    let mut fixture = super::autosave::recovery_scene("f209-recover", Vec::new());
    assert!(fixture.proposal_shown());
    // 提案の表示中は画面から操作できないため、読み込みはセッションの API で行う
    let path = fixture.write_a();
    fixture
        .session_mut()
        .start_load(vox_core::TrackRole::CoverVocal, path);
    fixture.wait_jobs_and_reopen();
    let id = fixture.track_id(0);
    fixture.toggle_collapsed(0);
    assert_eq!(fixture.strip_heights(), [44.0]);
    fixture.recover();
    // 復旧の前に読み込んだ、保存していない変更があるので、切り替える前に確認が出る
    fixture.answer_the_switch_of_song_by_discarding();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.track_id(0), id, "同じ識別子のトラックを復旧した");
    assert_eq!(fixture.strip_heights(), [96.0]);
}

#[test]
fn t13_a_deleted_track_comes_back_expanded_by_undo() {
    let mut fixture = Fixture::mixed_lanes("f209-delete", 2);
    fixture.toggle_collapsed(0);
    assert_eq!(fixture.strip_heights(), [44.0, 96.0]);
    fixture.preselect(0);
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.track_count(), 1);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(fixture.strip_heights(), [96.0, 96.0]);
}

#[test]
fn t13_a_load_after_undoing_a_load_starts_expanded() {
    let mut fixture = Fixture::mixed_lanes("f209-undo-load", 2);
    fixture.toggle_collapsed(1);
    assert_eq!(fixture.strip_heights(), [96.0, 44.0]);
    let id = fixture.track_id(1);
    fixture.ctrl_z();
    assert_eq!(fixture.track_count(), 1);
    fixture.load_wav("again.wav", 44100, 44100);
    assert_eq!(fixture.track_id(1), id, "同じ識別子が使われる");
    assert_eq!(fixture.strip_heights(), [96.0, 96.0]);
}
