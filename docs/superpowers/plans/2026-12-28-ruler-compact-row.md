# 時間ルーラーを 30 px に詰める (f206、#452) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 時間ルーラーの上の段を 14 px に詰めて時刻を上端に寄せ、全体を 30 px にして、目立ちすぎないようにする。

**Architecture:** 高さの定数 2 つと、`timeline::paint` の時刻の縦の位置を変える。 縦線の下端、小節番号、トラック一覧の見出しは定数から決まるので一緒に変わる。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** `docs/superpowers/specs/2026-12-28-f206-ruler-compact-row.md` (design doc: `docs/superpowers/specs/2026-12-28-ruler-compact-row-design.md`)。 検証項目 Q1〜Q8 は feature doc を正とする。

## Global Constraints

- 上の段 14 px、下の段 16 px、時間ルーラー 30 px。 テンポの値の有無と「小節と拍の線」のオンとオフで変えない
- 時刻の文字は、行の箱の上端を上の段の上端に合わせ (余白 0)、縦線の 3 px 右から始める。 数字の形は上の段に収める。 行の箱は小節番号の行の箱に重ねない (ちょうど接するのはよい)
- 縦線は上の段の上端から下端まで。 太さ 1 px と色 (`TICK_COLOR`) は変えず、下の段に伸ばさない
- 目盛りの間隔、時刻の書式、文字の大きさ (11 px) と色、小節番号の横の位置と省き方と下の段の中での縦の位置 (段の上端から 1 px)、描く順、操作の規則、帯は変えない
- テストの期待値は literal で書き、`RULER_HEIGHT` などの本番コードの定数や関数で計算しない。 境界は両側の値で確かめる
- 依存ライブラリと `.github/workflows/` は変えない。 過去の feature doc、design doc、計画は書き換えない
- 識別子は英語、コメントと文書は日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 直すテストの全一覧と具体値 | Task 1 の表のとおり |
| テストで押す位置の新しい y | `LOWER_ROW` と `bar_lines.rs` の `lower_row` は 22 px (下の段 14〜30 px の中央)。 `UPPER_ROW` の 12 px は上の段の中なので変えない。 段の境の前後は 13 と 15 px、時間ルーラーの下端の前後は 29 と 31 px (と 33 px) |
| f205 の名前が付いたテスト | 期待値を直し、名前と `Fixture` の印を f206 の検証項目に替える (`k2_` → `q2_`、`k5_` → `q5_`、`k6_` → `q6_`)。 同じことを確かめる古い版は残さない |

## Review Focus

- 時間ルーラーの下端のすぐ下 (上端から 31〜34 px) を押したとき、レーンの操作になり、範囲選択が始まらないこと (Task 1 の `q6_`)
- 小節番号の `1` が時刻の `0:00` のすぐ下に来ても重ならないこと (Task 1 の `q2_`)
- メニューの下にある範囲選択の端をつかまないことを、時間ルーラーの上で確かめ続けること (`LOWER_ROW` を直した `u3_an_edge_under_a_menu_is_not_grabbed`)
- 縦線が、小節番号の段へ伸びないこと (Task 1 の `b7_`)

---

### Task 1: 時間ルーラーの高さと時刻の位置、文書

**Files:**
- Modify: `crates/vox-app/src/time_axis.rs` (16・18 行)、`crates/vox-app/src/timeline.rs` (78 行のコメント、`paint` の 1270 行付近)、`docs/spec.md` 234 行、`docs/tech-spec.md` 787 行
- Test: `crates/vox-app/src/timeline.rs` の `mod tests`、`crates/vox-app/src/app_tests.rs`、`crates/vox-app/src/app_tests/` の `bar_lines.rs`、`loop_range.rs`、`fonts_layout.rs`、`panes.rs`、`layout_and_hints.rs`、`border_press.rs`、`autosave.rs`

**Interfaces:**
- `RULER_HEIGHT: f64 = 30.0`、`RULER_TIME_ROW_HEIGHT: f64 = 14.0`。 公開の名前とシグネチャは変えない

- [ ] **Step 1: 期待値と前提を直す**

テストの窓は `calibrate` でレーンの表示の高さが 400 px になるように合わせるので、上段は 450 → 446 px、左の列は 873 → 869 px になる。 下段の 423 px は変わらない。 関係するコメントの数字も直す。 下の表の 400 は上段の高さの 400 だけを指し、表示の高さや幅、動かす量の 400 は変えない。

| ファイル | 今 → 直した後 |
| --- | --- |
| `bar_lines.rs` | 高さ 34 → 30 (b6、b7、b10 と文、関数名 `b7_the_ruler_is_34_px_…` → `b7_the_ruler_is_30_px_…`)。 `ruler_texts_at(19.0)` → `15.0`。 縦線の下端 18 → 14。 `lower_row` の 32 → 22。 「行の中央」の確かめは Step 2 に替える。 先頭の説明を f206 の Q1・Q3・Q4・Q6・Q7 にする |
| `loop_range.rs` | `LOWER_ROW` 32 → 22 |
| `fonts_layout.rs` | `RULER` 34 → 30 |
| `app_tests.rs` u19 | `ruler_top + 34.0` → `30.0` |
| `panes.rs` | `DEFAULT_UPPER_HEIGHT` 450 → 446、`DEFAULT_COLUMN_HEIGHT` 873 → 869、上段の literal 450 → 446、400 → 396 (268、1208、1231、1261、1289 行) |
| `panes.rs` p3_upper_stops_at_120 | 上へ動かす量 329・330・331・390 → 325・326・327・386 (期待値は変えない) |
| `panes.rs` h4 | 縮めた上段 449 → 445 |
| `panes.rs` h5 (2 つ) | 列 213 → 209 px、半分 106.5 → 104.5 |
| `panes.rs` h6、h7 | 353 → 349、303 → 299、349 → 345。 下段の値は変わらない |
| `layout_and_hints.rs` | `STARTUP_UPPER_HEIGHT` 450 → 446、上段の 400 → 396 |
| `border_press.rs` | `set_preferred_upper_height(450.0)` → `446.0`、先頭のコメント。 b7 の縮める量 634・633 → 630・629 (列 239・240 のまま)、列 873 → 869 |
| `autosave.rs` 1842 行 | 上段の 400 → 396 |
| `timeline.rs` の単体テスト | `sized` の `34.0 +` → `30.0 +`。 `the_ruler_ends_34px_…` → `the_ruler_ends_30px_…` で y 79.5 は Ruler、80.5 は Lanes、レーンは 80〜434。 コメントの y 84 → 80 |

表にないテストが落ちたら、レーンの表示領域が 4 px 上がり 4 px 高くなったことから期待値を導けるときだけ直し、報告に書く。 導けないときは直さず報告する。

- [ ] **Step 2: 確かめることが変わるテスト**

`bar_lines.rs` の b7 (Q1): 時刻の文字ごとに、行の箱の上端が段の上端にあること。

```rust
assert!(near(text.pos.y, ruler.top()), "…");
```

`bar_lines.rs` の `k6_` の 3 つを `q6_` にする (Q6): 段の境は dy 13.0 と 15.0。 `q6_a_drag_just_below_the_ruler_moves_the_lane_instead_of_selecting` は、29 px で範囲選択、31 px と 33 px でレーンの移動 (96_000 フレーム)。

`fonts_layout.rs` の `k2_` を、次の名前と内容にする (Q2。 小節番号のはみ出しは既存の `s10_the_bar_numbers_stay_inside_the_ruler` が確かめる):

```rust
#[test]
fn q2_the_time_labels_fit_the_upper_row_and_do_not_overlap_the_bar_numbers() {
    // SCALES のそれぞれで、テンポ 120 を置いた loaded_fixture について:
    // - 時間ルーラーの中の `:` を含む文と、小節番号の文が、どちらも 1 つ以上ある
    // - 時刻の数字の形 (glyph_rects) が、ruler.top() 以上、ruler.top() + 14.0 以下 (OVERFLOW_TOLERANCE まで許す)
    // - 時刻の行の箱 (pos.y + galley.size().y) の下端の最大が、小節番号の行の箱の上端 (pos.y) の最小以下
    //   (OVERFLOW_TOLERANCE まで許す)
}
```

`panes.rs` の `k5_` を、次にする (Q5):

```rust
#[test]
fn q5_the_lanes_are_4_px_taller_for_the_same_window_and_upper_height() {
    // 窓を 4 px 高くし、境界を 4 px 下へドラッグする: 上段 450、下段 423 (詰める前の既定) で、レーンの表示の高さは 404 px
}
```

- [ ] **Step 3: RED** `cargo test -p vox-app b7_the_ruler`、`q5_`、`q6_`、`the_ruler_ends` が、高さか位置のアサーションで落ちること。 実装の前から通るテスト (`q2_` と `q6_both_sides_…` の 2 つ) は、実装の後に変異で確かめる (例: 時刻の y を 3 px 下げる、`region_at` のルーラーの判定を上の段だけにする)

- [ ] **Step 4: 実装する**

定数を変え、`paint` の時刻を `Align2::LEFT_TOP` で (縦線の x + 3、`rects.ruler.top()`) に描く。 コメントの「上の段の上下中央」と 34 px を直す。 縦線と小節番号の式、描く順は変えない。

- [ ] **Step 5: 文書 (Q8)**

- `docs/spec.md` 234 行: 高さ 30 px。 時刻を「そのすぐ右に、段の上端に寄せて出す」形にする
- `docs/tech-spec.md` 787 行: 高さ 30 px、上の段 14 px。 時刻は、行の箱の上端を段の上端に合わせる。 11 px の文字の行の箱は 15 px までで、段の下端を最大 1 px 超えるが、数字の形は段に収まり、小節番号の行の箱 (段の上端から 1 px 下) に重ならないことを足す
- feature doc が直さない見込みとした行を読み、食い違いがなければ変えない

- [ ] **Step 6: GREEN** `cargo test -p vox-app` がすべて通る。 `cargo fmt --all -- --check` と `cargo clippy --workspace --all-targets -- -D warnings` が通る

- [ ] **Step 7: コミット** `feat: 時間ルーラーを 30 px に詰めて時刻を上に寄せる (f206)`

### Task 2: 完了検証 (ファイルは変えない)

- [ ] オーケストレーターが、規約の手順 4 の 4 つの検査をすべて実行し、出力を確かめる
