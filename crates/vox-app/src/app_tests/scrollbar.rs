//! スクロールバーの右端の拡大・縮小の画面のテスト (feature doc f021 の `### スクロールバーと拡大・縮小`、
//! 検証項目 B7・B8)。
//!
//! 期待値は手で計算した literal。 表示幅 W = 1000 px のとき、拡大・縮小のボタンの領域は 72 px (24 px × 3)、
//! スクロールバーの全長は S = 1000 − 72 = 928 px。

use egui::accesskit::Role;

use super::*;

impl Fixture {
    /// 名前が `name` のボタンの、画面上の領域。
    pub(super) fn button_rect(&self, name: &str) -> egui::Rect {
        let node = self.harness.query_by_role_and_label(Role::Button, name);
        assert!(node.is_some(), "「{name}」のボタンが表示されている");
        node.map_or(egui::Rect::NOTHING, |node| node.rect())
    }
}

#[test]
fn b7_zoom_buttons_sit_at_the_right_end_of_the_scrollbar() {
    // トラックがない状態 (プロジェクトの長さ 0)
    let mut fixture = Fixture::new("sb-b7a");
    fixture.calibrate_default(Some(1000.0));
    let layout = fixture.app().layout().clone();
    assert!(layout.zoom_buttons.is_some(), "zoom_buttons が描かれている");
    let zoom = must(layout.zoom_buttons, "zoom_buttons");
    let bar = must(layout.scrollbar, "scrollbar");
    let timeline = must(layout.timeline, "timeline");
    assert_close(f64::from(zoom.right()), f64::from(timeline.right()), "右端");
    assert_close(f64::from(zoom.width()), 72.0, "ボタンの領域の幅");
    assert_close(f64::from(zoom.height()), 16.0, "ボタンの領域の高さ");
    assert_close(f64::from(bar.right()), f64::from(zoom.left()), "つなぎ目");
    assert_close(f64::from(bar.left()), f64::from(timeline.left()), "左端");
    assert_close(f64::from(bar.width()), 928.0, "スクロールバーの幅 S");
    assert_close(f64::from(bar.height()), 16.0, "スクロールバーの高さ");
    assert_close(f64::from(bar.top()), f64::from(zoom.top()), "行の上端");
    // プロジェクトの長さ 0: つまみの長さは S
    assert_eq!(fixture.app().scrollbar_thumb(), (0.0, 928.0));

    // 左から `縮小`、`全体を表示`、`拡大` の 24 px ずつのボタン
    let out = fixture.button_rect("縮小");
    let fit = fixture.button_rect("全体を表示");
    let inn = fixture.button_rect("拡大");
    for (rect, left) in [(out, 0.0), (fit, 24.0), (inn, 48.0)] {
        assert_close(f64::from(rect.left() - zoom.left()), left, "ボタンの左端");
        assert_close(f64::from(rect.width()), 24.0, "ボタンの幅");
    }
    assert_eq!(fixture.label_count("縮小"), 1);
    assert_eq!(fixture.label_count("全体を表示"), 1);
    assert_eq!(fixture.label_count("拡大"), 1);

    // 名前の文字は描かず、記号の文字だけを描く
    let texts = fixture.painted_texts();
    for symbol in ["−", "全体", "＋"] {
        assert!(texts.iter().any(|t| t == symbol), "{symbol}: {texts:?}");
    }
    for name in ["縮小", "全体を表示", "拡大"] {
        assert!(!texts.iter().any(|t| t == name), "{name}: {texts:?}");
    }

    // プロジェクトの長さが 0 より大きいとき: 20 秒、V = 10 秒、T = 928 × 10 ÷ 20 = 464
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().scrollbar_thumb(), (0.0, 464.0));
}

#[test]
fn b7_zoom_buttons_zoom_out_zoom_in_and_fit_all() {
    let mut fixture = Fixture::new("sb-b7b");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);

    // 拡大: 表示幅の中央 (x = 500、時刻 5 秒) を保つ。 start = 5 − 500 ÷ 200 = 2.5
    fixture.click_button("拡大");
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(2.5));
    // 縮小: 中央の時刻 2.5 + 500 ÷ 200 = 5 秒を保つ。 start = 5 − 500 ÷ 100 = 0
    fixture.click_button("縮小");
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    // 全体を表示: 1000 ÷ 20 = 50
    fixture.click_button("拡大");
    fixture.click_button("全体を表示");
    assert_eq!(fixture.app().viewport().pixels_per_second, 50.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn b7_press_on_zoom_buttons_is_not_a_thumb_drag() {
    let mut fixture = Fixture::new("sb-b7c");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    // スクロールバーのつまみの外 (溝) を押すと 1 画面 (10 秒) 動く。 拡大・縮小のボタンの上は溝ではない
    let zoom = must(fixture.app().layout().zoom_buttons, "zoom_buttons");
    let inn = Pos2::new(zoom.left() + 24.0 * 2.0 + 12.0, zoom.center().y);

    // 拡大のボタンのクリック: ボタンの操作 (拡大して start = 2.5) だけが起きる。 溝のクリックなら start は 10 になる
    fixture.click_at(inn);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(2.5));

    // ボタンの上で押して、別の場所で離すと、何も起きない (ボタンを押したことにならず、つまみも動かない)
    let mut fixture = Fixture::new("sb-b7d");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let zoom = must(fixture.app().layout().zoom_buttons, "zoom_buttons");
    let from = Pos2::new(zoom.left() + 36.0, zoom.center().y);
    fixture.drag(from, from - vec2(300.0, 0.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}
