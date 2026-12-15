//! 横ホイールのスクロールと、Ctrl+ホイールの無段階の横の拡大・縮小の画面のテスト (feature doc f074 の
//! `### 横ホイール`、`### 横の拡大・縮小`、検証項目 W1・W2・Z1〜Z3)。
//!
//! 期待値は手で計算した literal。 長さ 20 秒のトラックを表示幅 1000 px、拡大率 100 px/秒で見ると、
//! 表示している時間は 10 秒で、横の 1 段は 1 秒 (表示している時間の 10%)。 表示開始時刻の上限は 10 秒。

use egui::accesskit::Role;

use super::*;

/// 拡大率の許容差。 `2^(1/4)` などの無理数の倍率の期待値は、倍精度の最後の桁を丸めた値。
const SCALE_EPSILON: f64 = 1e-9;

#[track_caller]
fn assert_near(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < SCALE_EPSILON,
        "{what}: {actual} は {expected} のはず"
    );
}

impl Fixture {
    /// 20 秒のトラックを `count` 個読み込み、表示幅 1000 px にそろえる。
    fn long_scene(label: &str, count: usize) -> Fixture {
        let mut fixture = Fixture::new(label);
        fixture.load_long_tracks(count);
        fixture.calibrate_default(Some(1000.0));
        fixture
    }

    fn view_start(&self) -> f64 {
        self.app().viewport().start_sec.0
    }

    fn scale(&self) -> f64 {
        self.app().viewport().pixels_per_second
    }

    /// 横ホイールのイベント (ピクセル単位。 `horizontal` は egui の水平成分で、負が後ろの時刻へ)。 縦の成分は 0。
    fn horizontal_pixels(&mut self, horizontal: f32, mods: Modifiers) {
        self.wheel(MouseWheelUnit::Point, 0.0, horizontal, mods);
    }

    /// 浮いたウィンドウ (「設定」>「キャッシュ設定」) を開き、その中心の位置を返す。
    fn open_cache_window_center(&mut self) -> Pos2 {
        self.click_label("設定");
        self.press("キャッシュ設定…");
        let window = self
            .harness
            .root()
            .children_recursive()
            .find(|node| {
                let access = node.accesskit_node();
                access.role() == Role::Window
                    && access.parent().is_some()
                    && access.label().as_deref() == Some("キャッシュ設定")
            })
            .map(|node| node.rect());
        must(window, "キャッシュ設定ウィンドウ").center()
    }
}

/// 横ホイールを受ける領域の位置。 `(名前, 位置)`。
fn horizontal_targets(fixture: &Fixture) -> Vec<(&'static str, Pos2)> {
    let layout = fixture.app().layout();
    let area = must(layout.vocal_editor_area, "vocal_editor_area");
    vec![
        ("レーン", fixture.lanes_pos(250.0, 10.0)),
        ("時間ルーラー", fixture.ruler_pos(250.0)),
        (
            "トラック一覧",
            must(layout.track_list, "track_list").center(),
        ),
        ("音符の領域", area.center()),
        (
            "ボーカル編集の左の列",
            must(layout.vocal_editor_keys, "vocal_editor_keys").center(),
        ),
        (
            "声の大きさの欄",
            must(layout.loudness_graph, "loudness_graph").center(),
        ),
        (
            "声の大きさの左の列",
            must(layout.loudness_graph_keys, "loudness_graph_keys").center(),
        ),
    ]
}

#[test]
fn w1_horizontal_wheel_scrolls_on_list_timeline_and_vocal_editor() {
    let names: Vec<&str> = {
        let fixture = Fixture::long_scene("pz-w1-names", 1);
        horizontal_targets(&fixture)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    for (index, name) in names.into_iter().enumerate() {
        let mut fixture = Fixture::long_scene("pz-w1", 1);
        let pos = horizontal_targets(&fixture)[index].1;
        fixture.hover(pos);
        // 右へ傾ける (egui の水平成分が負) と、後ろの時刻が見える。 1 段は表示している時間の 10% = 1 秒
        fixture.horizontal_pixels(-40.0, NONE);
        assert_eq!(fixture.view_start(), 1.0, "{name}: 後ろへ 1 段");
        assert_eq!(fixture.scale(), 100.0, "{name}: 拡大率は変わらない");
        assert_eq!(fixture.app().vertical_scroll(), 0.0, "{name}: 縦は動かない");
        // 左へ傾ける (正) と前へ
        fixture.horizontal_pixels(40.0, NONE);
        assert_eq!(fixture.view_start(), 0.0, "{name}: 前へ 1 段");
        // 1 段に満たない動きは端数として持ち越し、足して 1 段になると動く (39 px では動かない)
        fixture.horizontal_pixels(-39.0, NONE);
        assert_eq!(fixture.view_start(), 0.0, "{name}: 39 px では動かない");
        fixture.horizontal_pixels(-1.0, NONE);
        assert_eq!(fixture.view_start(), 1.0, "{name}: 合わせて 40 px で 1 段");
    }
}

#[test]
fn w1_horizontal_wheel_in_lines_moves_by_the_same_step() {
    let mut fixture = Fixture::long_scene("pz-w1-lines", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.wheel(MouseWheelUnit::Line, 0.0, -2.0, NONE);
    assert_eq!(fixture.view_start(), 2.0);
    // 行単位の端数 (0.5 行) は持ち越す
    fixture.wheel(MouseWheelUnit::Line, 0.0, 0.5, NONE);
    assert_eq!(fixture.view_start(), 2.0);
    fixture.wheel(MouseWheelUnit::Line, 0.0, 0.5, NONE);
    assert_eq!(fixture.view_start(), 1.0);
    // ページ単位は 1 段 (行単位と同じ)
    fixture.wheel(MouseWheelUnit::Page, 0.0, -1.0, NONE);
    assert_eq!(fixture.view_start(), 2.0);
}

#[test]
fn w1_horizontal_wheel_ignores_the_modifier_keys() {
    let mut fixture = Fixture::long_scene("pz-w1-mods", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    let mut expected = 0.0;
    for mods in [SHIFT, CTRL, ALT, CTRL_SHIFT] {
        fixture.horizontal_pixels(-40.0, mods);
        expected += 1.0;
        assert_eq!(fixture.view_start(), expected, "{mods:?}");
        assert_eq!(fixture.scale(), 100.0, "{mods:?}: 拡大率は変わらない");
        assert_eq!(fixture.app().vertical_scroll(), 0.0, "{mods:?}");
    }
}

#[test]
fn w1_horizontal_wheel_stops_at_both_ends_without_storing_the_overshoot() {
    let mut fixture = Fixture::long_scene("pz-w1-ends", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    // 表示開始時刻 0 で前へ: 0 のまま
    fixture.horizontal_pixels(40.0, NONE);
    assert_eq!(fixture.view_start(), 0.0);
    // 続けて後ろへ 1 段: 前へ回した分は溜まらず、1 段だけ動く
    fixture.horizontal_pixels(-40.0, NONE);
    assert_eq!(fixture.view_start(), 1.0);

    // 上限 (20 − 10 = 10 秒) まで行き、さらに後ろへ: 上限のまま
    fixture.horizontal_pixels(-360.0, NONE);
    assert_eq!(fixture.view_start(), 10.0);
    fixture.horizontal_pixels(-40.0, NONE);
    assert_eq!(fixture.view_start(), 10.0);
    // 上限で止まった後に逆へ 1 段回すと、1 段分だけ戻る
    fixture.horizontal_pixels(40.0, NONE);
    assert_eq!(fixture.view_start(), 9.0);
}

#[test]
fn w2_horizontal_wheel_is_ignored_over_toolbar_menu_status_and_windows() {
    let mut fixture = Fixture::long_scene("pz-w2", 1);
    let layout = fixture.app().layout();
    let toolbar = must(layout.toolbar, "toolbar");
    let status = must(layout.status, "status");
    let menu = Pos2::new(toolbar.center().x, toolbar.top() - 4.0);
    for pos in [toolbar.center(), status.center(), menu] {
        fixture.hover(pos);
        fixture.horizontal_pixels(-40.0, NONE);
        fixture.horizontal_pixels(40.0, SHIFT);
        assert_eq!(fixture.view_start(), 0.0, "{pos:?}");
        assert_eq!(fixture.app().vertical_scroll(), 0.0, "{pos:?}");
    }

    // 浮いたウィンドウの上
    let center = fixture.open_cache_window_center();
    fixture.hover(center);
    fixture.horizontal_pixels(-40.0, NONE);
    assert_eq!(fixture.view_start(), 0.0, "浮いたウィンドウの上");
    assert_eq!(fixture.scale(), 100.0);
}

#[test]
fn w2_an_event_with_both_components_scrolls_both_axes_one_step() {
    let mut fixture = Fixture::long_scene("pz-w2-both", 10);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    // 手前 40 px の縦と、後ろへ 40 px の横
    fixture.wheel(MouseWheelUnit::Point, 40.0, -40.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 40.0);
    assert_eq!(fixture.view_start(), 1.0);
    assert_eq!(fixture.scale(), 100.0);
}

#[test]
fn z1_ctrl_wheel_zooms_by_a_quarter_octave_per_notch() {
    // 奥へ 1 段: 2^(1/4) 倍。 ポインターの x (250 px) の時刻 2.5 秒が同じ x に残る
    let mut a = Fixture::long_scene("pz-z1a", 1);
    let pos = a.lanes_pos(250.0, 10.0);
    a.hover(pos);
    a.lines(-1.0, CTRL);
    assert_near(a.scale(), 118.9207115002721, "1 段の拡大率");
    assert_near(a.view_start(), 0.3977589618657138, "1 段の表示開始時刻");

    // 奥へ 4 段: ちょうど 2 倍
    let mut b = Fixture::long_scene("pz-z1b", 1);
    let pos = b.lanes_pos(250.0, 10.0);
    b.hover(pos);
    b.lines(-4.0, CTRL);
    assert_near(b.scale(), 200.0, "4 段の拡大率");
    assert_near(b.view_start(), 1.25, "4 段の表示開始時刻");

    // 奥へ 20 px (半段): 2^(1/8) 倍。 端数を持ち越さず、その場で拡大する
    let mut c = Fixture::long_scene("pz-z1c", 1);
    let pos = c.lanes_pos(250.0, 10.0);
    c.hover(pos);
    c.pixels(-20.0, CTRL);
    assert_near(c.scale(), 109.05077326652577, "半段の拡大率");
    assert_near(c.view_start(), 0.20748989198832213, "半段の表示開始時刻");
    // 縦の成分が 0 のイベントは何もしない
    c.wheel(MouseWheelUnit::Point, 0.0, 0.0, CTRL);
    assert_near(c.scale(), 109.05077326652577, "縦 0 の拡大率");
    assert_near(c.view_start(), 0.20748989198832213, "縦 0 の表示開始時刻");

    // 手前へ 1 段: 2^(-1/4) 倍に縮小
    let mut d = Fixture::long_scene("pz-z1d", 1);
    let pos = d.lanes_pos(250.0, 10.0);
    d.hover(pos);
    d.lines(1.0, CTRL);
    assert_near(d.scale(), 84.08964152537145, "縮小の拡大率");
    assert_near(d.view_start(), 0.0, "縮小の表示開始時刻");
}

#[test]
fn z1_ctrl_wheel_carries_no_fraction_between_events() {
    let mut fixture = Fixture::long_scene("pz-z1-frac", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    // 10 px を 2 回: 1 回ごとに 2^(1/16) 倍。 端数を溜めて 20 px 分を一度に使うことはしない
    fixture.pixels(-10.0, CTRL);
    assert_near(fixture.scale(), 100.0 * 2f64.powf(0.0625), "1 回目");
    fixture.pixels(-10.0, CTRL);
    assert_near(fixture.scale(), 109.05077326652577, "2 回目 (2^(1/8) 倍)");
}

#[test]
fn z2_ctrl_wheel_stops_at_the_limits() {
    // 上限: 100 → 51200 (拡大 9 回) の後、奥へ 2 段 (2^(1/2) 倍) で 65536 に止まる
    let mut upper = Fixture::long_scene("pz-z2-upper", 1);
    for _ in 0..9 {
        upper.click_button("拡大");
    }
    assert_eq!(upper.scale(), 51200.0);
    let pos = upper.lanes_pos(250.0, 10.0);
    upper.hover(pos);
    upper.lines(-2.0, CTRL);
    assert_eq!(upper.scale(), 65536.0);
    // ちょうど上限のときに、さらに回しても、拡大率も表示開始時刻も変わらない
    let start = upper.view_start();
    upper.lines(-1.0, CTRL);
    assert_eq!(upper.scale(), 65536.0);
    assert_eq!(upper.view_start(), start);
    // 手前へ 1 段 (縮小) は止まらずに動く
    upper.lines(1.0, CTRL);
    assert_near(upper.scale(), 55108.98747006743, "上限からの縮小");

    // 下限: 100 → 0.5 (縮小 8 回) の後、手前へ 1 段でも 0.5 のまま
    let mut lower = Fixture::long_scene("pz-z2-lower", 1);
    for _ in 0..8 {
        lower.click_button("縮小");
    }
    assert_eq!(lower.scale(), 0.5);
    let pos = lower.lanes_pos(250.0, 10.0);
    lower.hover(pos);
    let start = lower.view_start();
    lower.lines(1.0, CTRL);
    assert_eq!(lower.scale(), 0.5);
    assert_eq!(lower.view_start(), start);
    // 奥へ 1 段 (拡大) は止まらずに動く
    lower.lines(-1.0, CTRL);
    assert_near(lower.scale(), 0.5946035575013605, "下限からの拡大");
}

#[test]
fn z2_ctrl_wheel_zooms_the_same_way_on_the_vocal_editor() {
    // 音符の領域の上: ポインターの x (250 px) を固定点にする
    let mut area = Fixture::long_scene("pz-z2-area", 1);
    let rect = must(area.app().layout().vocal_editor_area, "vocal_editor_area");
    area.hover(Pos2::new(rect.left() + 250.0, rect.center().y));
    area.lines(-1.0, CTRL);
    assert_near(area.scale(), 118.9207115002721, "音符の領域の拡大率");
    assert_near(
        area.view_start(),
        0.3977589618657138,
        "音符の領域の表示開始時刻",
    );
    assert_eq!(area.app().vertical_scroll(), 0.0);

    // 左の列の上: 表示幅の中央 (500 px) を固定点にする
    let mut keys = Fixture::long_scene("pz-z2-keys", 1);
    let rect = must(keys.app().layout().vocal_editor_keys, "vocal_editor_keys");
    keys.hover(rect.center());
    keys.lines(-1.0, CTRL);
    assert_near(keys.scale(), 118.9207115002721, "左の列の拡大率");
    assert_near(
        keys.view_start(),
        0.7955179237314276,
        "左の列の表示開始時刻",
    );
}

#[test]
fn z3_buttons_and_menu_keep_doubling_and_non_power_of_two_is_saved() {
    let mut fixture = Fixture::long_scene("pz-z3", 1);
    // ボタン: 1 回で 2 倍・1/2 倍
    fixture.click_button("拡大");
    assert_eq!(fixture.scale(), 200.0);
    fixture.click_button("縮小");
    assert_eq!(fixture.scale(), 100.0);
    // 「表示」メニューの「拡大」「縮小」も同じ
    fixture.open_menu(&["表示", "拡大"]);
    assert_eq!(fixture.scale(), 200.0);
    fixture.open_menu(&["表示", "縮小"]);
    assert_eq!(fixture.scale(), 100.0);

    // Ctrl+ホイールで 2 の累乗でない拡大率にしてから保存・開き直すと、同じ拡大率 (f64 の `==`) になる
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-1.0, CTRL);
    let scale = fixture.scale();
    assert_near(scale, 118.9207115002721, "保存前の拡大率");
    let song = fixture.save_as("zoom");
    fixture.file_item("新規プロジェクト");
    assert_eq!(fixture.scale(), 100.0);
    fixture.open_dir(&song);
    assert!(
        fixture.scale() == scale,
        "{} は {scale} のはず",
        fixture.scale()
    );
    // ボタンの 2 倍刻みは、2 の累乗でない拡大率からも 2 倍
    fixture.click_button("拡大");
    assert_near(fixture.scale(), scale * 2.0, "開き直した後の拡大");
}
