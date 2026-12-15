//! 上段と下段の初期の高さ・ボタンの余白・揺れの説明のテスト (feature doc f076 の L1・L2・B1・B2・T1・T2)。
//!
//! 期待値は feature doc の literal。 ウィンドウの大きさは `Fixture` の既定 (表示の高さ 400 px になる大きさ)。

use super::*;

/// 起動直後に決まる、下段の高さ (px。 タブの見出しを含む)。 最初の描画の左の列の高さ (705 px。 800 px の
/// ウィンドウからメニュー・ツールバー・ステータス表示の行を除いたもの) の 0.6 倍。
const STARTUP_LOWER_HEIGHT: f64 = 423.0;
/// 表示の高さ 400 px の上段の高さ (px)。 時間ルーラー 24 px + 表示の高さ 400 px + 横スクロールバー 16 px。
const STARTUP_UPPER_HEIGHT: f64 = 440.0;

// ---- L1: 起動時の高さ ----

#[test]
fn l1_the_lower_pane_starts_at_six_tenths_of_the_column() {
    let fixture = Fixture::new("f076-l1");
    let lower = must(fixture.app().layout().lower, "lower");
    let upper = must(fixture.app().layout().upper, "upper");
    let area = must(
        fixture.app().layout().vocal_editor_area,
        "vocal_editor_area",
    );
    assert_close(
        f64::from(lower.height()),
        STARTUP_LOWER_HEIGHT,
        "下段の高さ",
    );
    assert_close(
        f64::from(upper.height()),
        STARTUP_UPPER_HEIGHT,
        "上段の高さ",
    );
    // 音符の領域は、下段 423 px から見出しの行 (28 px) と声の大きさのグラフの欄 (57 px) を除いた 338 px
    assert_close(f64::from(area.height()), 338.0, "音符の領域の高さ");
}

// ---- L2: 決めた高さは保つ ----

#[test]
fn l2_a_dragged_height_survives_new_and_open_and_is_not_saved() {
    let mut fixture = Fixture::new("f076-l2");
    fixture.load_wav("a.wav", 44100, 100);
    let handle = must(fixture.app().layout().lower_handle, "lower_handle").center();
    fixture.drag(handle, handle - vec2(0.0, 50.0));
    // 起動時の 423 px から、上へ 50 px
    let lower_height =
        |fixture: &Fixture| f64::from(must(fixture.app().layout().lower, "lower").height());
    assert_close(lower_height(&fixture), 473.0, "ドラッグのあと");
    let song = fixture.save_as("f076-l2");
    let json = std::fs::read_to_string(song.join("project.json")).unwrap();
    assert!(!json.contains("lower_height"), "高さは保存しない");
    fixture.file_item("新規プロジェクト");
    assert_close(lower_height(&fixture), 473.0, "新規のあと");
    fixture.open_dir(&song);
    assert_close(lower_height(&fixture), 473.0, "開いたあと");
}
