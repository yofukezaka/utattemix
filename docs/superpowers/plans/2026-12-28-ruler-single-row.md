# 時間ルーラーの時刻と縦線を 1 行にまとめる (f205、#450) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 時間ルーラーの上の段で、時刻と目盛りの縦線を 1 行で読めるようにし、空いた 6 px をトラックの表示に回す。

**Architecture:** 高さの定数 2 つを変え、`timeline::paint` の上の段の縦線と文字の位置を変える。 トラック一覧の見出しと領域の分け方は、同じ定数を使っているので一緒に変わる。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** `docs/superpowers/specs/2026-12-28-f205-ruler-single-row.md` (design doc: `docs/superpowers/specs/2026-12-28-ruler-single-row-design.md`)。 検証項目 K1〜K8 は feature doc を正とする。

## Global Constraints

- 上の段 18 px、下の段 16 px、時間ルーラー 34 px。 テンポの値の有無と「小節と拍の線」のオンとオフで変えない
- 縦線は上の段の上端から下端まで。 太さ 1 px と色 (`TICK_COLOR`) は変えず、下の段に伸ばさない
- 時刻の文字は縦線の 3 px 右から始め、文字の行の箱の中央を上の段の上下中央に合わせる (許すずれは 1 px 以内)
- 目盛りの間隔、時刻の書式、文字の大きさ (11 px) と色、小節番号の横の位置と省き方と下の段の中での縦の位置 (段の上端から 1 px)、描く順、操作の規則、帯は変えない
- テストの期待値は literal で書き、`RULER_HEIGHT` などの本番コードの定数や関数で計算しない。 境界は両側の値で確かめる
- 依存ライブラリと `.github/workflows/` は変えない。 過去の feature doc、design doc、計画は書き換えない
- 識別子は英語、コメントと文書は日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| `TICK_LENGTH` を残すか | 消す。 縦線の長さは上の段の高さそのもので、別の定数を持つと食い違う |
| 直すテストの全一覧と具体値 | Task 1 の表のとおり |
| 新しいテストの置き場所 | 上の段の描画と操作は `app_tests/bar_lines.rs` (f131 のルーラーのテストの隣)、表示倍率ごとのはみ出しは `app_tests/fonts_layout.rs`、レーンの高さは `app_tests/panes.rs`、領域の境は `timeline.rs` の単体テスト |

feature doc の表にない `app_tests/autosave.rs` 1842 行も直す。 `resize_panes` の後の高さと同じ値を直接与えており、`assert_resized_panes` の期待値と対になっているためである。

## Review Focus

- 時間ルーラーの下端の近く (上端から 34〜40 px) を押したとき、レーンの操作になり、範囲選択が始まらないこと (Task 1 の `k6_`)
- 表示倍率 125% で、時刻の文字の下端が下の段にはみ出さないこと (Task 1 の `k2_`)
- 縦線が、小節番号の段へ 1 px も伸びないこと (Task 1 の `b7_`)
- トラックが多くスクロールが要るとき、最後のレーンの下端まで届くこと (既存の `p3_upper_height_change_reclamps_vertical_scroll` が、高さ 400 px と 500 px の最大値で確かめる)

---

### Task 1: 時間ルーラーの高さと上の段の描画、文書

**Files:**
- Modify: `crates/vox-app/src/time_axis.rs` (15〜18 行)、`crates/vox-app/src/timeline.rs` (`TICK_LENGTH`、`TimelineRects::new` のコメント、`paint`)、`docs/spec.md` 222 行、`docs/tech-spec.md` 783 行
- Test: `crates/vox-app/src/timeline.rs` の `mod tests`、`crates/vox-app/src/app_tests.rs`、`crates/vox-app/src/app_tests/` の `bar_lines.rs`、`fonts_layout.rs`、`panes.rs`、`layout_and_hints.rs`、`border_press.rs`、`autosave.rs`

**Interfaces:**
- `RULER_HEIGHT: f64 = 34.0`、`RULER_TIME_ROW_HEIGHT: f64 = 18.0`。 `TICK_LENGTH` は消す。 ほかの公開の名前とシグネチャは変えない

- [ ] **Step 1: 既存のテストの期待値と前提を直す**

テストの窓は `calibrate` でレーンの表示の高さが 400 px になるように合わせるので、上段は 456 → 450 px、左の列は 879 → 873 px になる。 下段の 423 px は変わらない。 関係するコメントの数字も直す。

| ファイル | 今 → 直した後 |
| --- | --- |
| `bar_lines.rs` | 高さ 40 → 34 (b6、b7、b10 と文)。 `bar_numbers` の `ruler_texts_at(25.0)` → `19.0`。 縦線の両端は上端から 16・24 → 0・18。 関数名 `b7_the_ruler_is_40_px_with_bar_numbers_in_the_lower_row` → `b7_the_ruler_is_34_px_with_bar_numbers_in_the_lower_row`。 上の段の時刻は Step 2 の確かめに替える。 `lower_row` の `32.0` はそのまま |
| `fonts_layout.rs` | `RULER` 40 → 34 |
| `app_tests.rs` u19 | `ruler_top + 40.0` → `34.0` |
| `panes.rs` | `DEFAULT_UPPER_HEIGHT` 456 → 450、`DEFAULT_COLUMN_HEIGHT` 879 → 873、上段の literal 456 → 450、406 → 400 |
| `panes.rs` p3_upper_stops_at_120 | 上へ動かす量 335・336・337・396 → 329・330・331・390 (期待値は 121・120・120・120 のまま) |
| `panes.rs` h4 | 縮めた上段 455 → 449 |
| `panes.rs` h5 (2 つ) | 列 219 → 213 px、半分 109.5 → 106.5 |
| `panes.rs` h6、h7 | 359 → 353、309 → 303、355 → 349。 下段の値 (120、170、570、524) は変わらない |
| `layout_and_hints.rs` | `STARTUP_UPPER_HEIGHT` 456 → 450、406 → 400。 275.6 と 397.4 は変えない |
| `border_press.rs` | `set_preferred_upper_height(456.0)` → `450.0`、先頭のコメント。 b7 の縮める量 640・639 → 634・633 (列 239・240 のまま) |
| `autosave.rs` 1842 行 | 406 → 400 |
| `timeline.rs` の単体テスト | `sized` の `40.0 +` → `34.0 +`、`the_return_button_sits_…` のコメントの y 90 → 84 |

表にないテストが落ちたら、レーンの表示領域が 6 px 上がり 6 px 高くなったことから期待値を導けるときだけ直し、報告に書く。 導けないときは直さず報告する。 `rhea_unchanged.rs`、`tempo_window.rs`、`loop_range.rs`、`selection_band.rs` は変えない。

- [ ] **Step 2: 新しいテストを足す**

`bar_lines.rs` の b7 (K1、K7)。 時刻の文字を、`ruler.contains(text.pos)` で `:` を含む文から集め、次を確かめる。

```rust
// 時刻の行の箱の中央が、上の段の中央 (上端から 9 px) から 1 px 以内
let center = text.pos.y + text.galley.size().y / 2.0;
assert!((center - (ruler.top() + 9.0)).abs() <= 1.0);
// x は縦線の 3 px 右: 今の表 (3.0, "0:00")、(103.0, "0:01") … (903.0, "0:09") をそのまま使う
// 縦線は 10 本。 x は 0、100 … 900、太さ 1.0、色は #9AA1B2 (Color32::from_rgb(0x9A, 0xA1, 0xB2))
// 時刻と小節番号の font_id は FontId::proportional(11.0)、色は同じ #9AA1B2
```

`bar_lines.rs` (K6):

```rust
#[test]
fn k6_both_sides_of_the_row_border_seek_and_select() {
    // dy = 17.0 と 19.0 のそれぞれで、b7_the_lower_row_takes_clicks_and_drags_like_the_upper_row と同じ
    // クリック (x 300 → 再生位置 3.0) とドラッグ (100 → 300 → 選択 1.0〜3.0) を確かめる
}

#[test]
fn k6_both_sides_of_the_row_border_grab_the_range_edges() {
    // dy = 17.0 と 19.0 のそれぞれで、ループ範囲 1.0〜3.0 の始めの端を x 100 → 200 へドラッグすると 2.0〜3.0、
    // 範囲選択 1.0〜3.0 の始めの端を同じだけドラッグすると 2.0〜3.0 になる
}

#[test]
fn k6_a_drag_just_below_the_ruler_moves_the_lane_instead_of_selecting() {
    // 上端から 33 px のドラッグ (x 100 → 300): 選択が 1.0〜3.0 になり、トラックの開始位置は変わらない
    // 上端から 35 px と 39 px のドラッグ (別々の Fixture): 選択は None のまま、トラックの開始位置が 2 秒 (100 px/秒) 動く
}
```

`fonts_layout.rs` (K2。 小節番号は既存の `s10_the_bar_numbers_stay_inside_the_ruler` が確かめる):

```rust
#[test]
fn k2_the_time_labels_stay_inside_the_upper_row() {
    // SCALES のそれぞれで、時間ルーラーの中の `:` を含む文が 1 つ以上あり、glyph_rects の矩形も文字の行の箱も、
    // 上端が ruler.top() 以上、下端が ruler.top() + 18.0 以下 (OVERFLOW_TOLERANCE まで許す)
}
```

`panes.rs` (K5):

```rust
#[test]
fn k5_the_lanes_are_6_px_taller_for_the_same_window_and_upper_height() {
    // Fixture の窓を 6 px 高くすると、高さを変える前の Fixture と同じ窓になる。 上段と下段の境界を 6 px 下へ
    // ドラッグして、上段 456 px、下段 423 px にすると、レーンの表示の高さは 406 px (前は 400 px)
}
```

`timeline.rs` の単体テスト (K6。 `rects()` の上端は 50):

```rust
#[test]
fn the_ruler_ends_34px_below_the_top() {
    // y 83.5 は Ruler、84.5 は Lanes。 rects().lanes は y 84〜434
}
```

- [ ] **Step 3: RED** `cargo test -p vox-app b7_the_ruler`、`cargo test -p vox-app k5_`、`cargo test -p vox-app k6_`、`cargo test -p vox-app the_ruler_ends`。 高さか位置のアサーションで落ちること。 実装の前から通るテスト (`k6_` のうち段の境の 2 つ、`k2_` など) は、実装の後に変異で確かめる (例: 文字の y を 4 px 下げる、`region_at` のルーラーの判定を上の段だけにする)

- [ ] **Step 4: 実装する**

定数を変え、`paint` の上の段を、縦線は `rects.ruler.top()` から `time_row_bottom` まで、時刻は `Align2::LEFT_CENTER` で (縦線の x + 3、上の段の上下中央) に描く。 小節番号の描画と描く順は変えない。 `TICK_LENGTH` を消し、`TimelineRects::new` のコメントの 40 px を 34 px にする。

- [ ] **Step 5: 文書 (K8)**

- `docs/spec.md` 222 行: 高さを 34 px にし、上の段では目盛りの縦線を段の上端から下端まで引き、時刻をそのすぐ右の上下中央に出すことを足す
- `docs/tech-spec.md` 783 行: 高さ 34 px、上の段 18 px にし、縦線が上の段の上端から下端まで (下の段には伸ばさない) で、時刻は縦線の 3 px 右から、文字の行の箱の中央を段の中央に合わせることを足す
- `docs/spec.md` 144・146・199・201・224 行、`docs/glossary.md` 186 行、`docs/design-system.md` を読み、食い違いがなければ変えない

- [ ] **Step 6: GREEN** `cargo test -p vox-app` がすべて通る。 `cargo fmt --all -- --check` と `cargo clippy --workspace --all-targets -- -D warnings` が通る

- [ ] **Step 7: コミット** `feat: 時間ルーラーの時刻と縦線を 1 行にまとめる (f205)`

### Task 2: 完了検証 (ファイルは変えない)

- [ ] オーケストレーターが、規約の手順 4 の 4 つの検査をすべて実行し、出力を確かめる
