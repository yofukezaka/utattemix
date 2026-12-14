# 補正で動いた音符の元の位置の線 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集で、補正で動いた音符の元の位置 (`center.base`) を、細い線で薄く描く。 あわせて、補正だけの音符に「手で直した印」が付かないことを確かめる (Issue #118、f063)。

**Architecture:** `crates/vox-app/src/vocal_editor_view.rs` に、次の 2 つを足す。
- 判定の関数 `moved_by_correction`
- 描く関数 `paint_original_position_lines`

描く関数は、`paint` の中で `paint_notes` の後、`paint_curve` の前に呼ぶ。 当たり判定 (`note_body_rect`・`note_body_rects`) は変えない。

**Tech Stack:** Rust、egui 0.38、egui_kittest

**Spec:**
- feature doc (正本): `docs/superpowers/specs/2026-12-12-f063-correction-display.md`
- design doc: `docs/superpowers/specs/2026-12-12-phase2-auto-pitch-correction-design.md`
- Issue #118 (受け入れ条件 BL1〜BL5)

## Global Constraints

- **線を描く音符:** `center.manual` が `None` で、`center.auto` が `Some(a)` で、`a != center.base` の音符。 比較は `f64` の `!=` で行う。
- **線の高さ:** `center.base` の高さ。 縦の位置は `area.top() + axis.cents_to_y(center.base)` で求める。
- **線の横の範囲:** 音符の有効なタイミングの範囲。 `note_body_rect` と同じ `left`・`right` を使う。
- **当たり判定:** 線は表示だけで、当たり判定に入れない。 `note_body_rect`・`note_body_rects`・`NoteSelectEnv` は変えない。
- **軸:** 今の音符と同じ `TimeAxis`・`PitchAxis` (`view.geometry()`) で描く。
- **手で直した印:** 描き方を変えない (`Note::has_manual_edit` は `center.auto` を見ない)。
- **テストの書き方:**
  - 期待値は literal で書く。 境界は両側を確かめる。
  - 識別子は英語で書く。 コメントとテストのメッセージは日本語で書く。
  - 既存のテストの期待値 (literal) は変えない (BL4。 意図した変更はない)。

## 決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **線の見た目:** `Shape::LineSegment` の実線で描く (`painter.line_segment`)。
   - 色: `ORIGINAL_POSITION_COLOR: Color32 = Color32::from_rgba_unmultiplied_const(0xC8, 0xCC, 0xD6, 0x80)` (淡い灰青、不透明度 50%)。 既存の色 (`NOTE_COLOR`・`CURVE_COLOR`・`MUTED_NOTE_COLOR`・`HATCH_COLOR`・`MANUAL_LINE_COLOR`・`PLAYHEAD_COLOR`・`ROW_LINE*`・`SELECTED_NOTE_STROKE`) のどれとも違う。
   - 太さ: `ORIGINAL_POSITION_WIDTH: f32 = 1.0`
   - y は `painter.round_to_pixel_center(y)` で画素の中心に合わせる。 1 px の線がにじまないようにするためである。
2. **重なりの順:** 段の背景 → 無声区間の帯 → 音符 (塗り → 手で直した印 → 輪郭) → **元の位置の線** → ピッチカーブ → 再生位置 → 範囲ドラッグの四角。
   - 線を音符の上に描くのは、元の位置が音符の本体と重なっても線が見えるようにするためである。
   - 線をカーブの下に描くのは、歌の表現 (カーブ) を隠さないためである。
   - 声の大きさの帯は、別の欄に描くので重ならない。
3. **置き場所:**
   - 判定: `vocal_editor_view.rs` に `pub(crate) fn moved_by_correction(note: &Note) -> bool` を置く。
   - 描画: 同じファイルに `fn paint_original_position_lines(painter: &Painter, view: &VocalEditorView<'_>, analysis: …)` を置く。 引数の型は、`paint_notes` と同じものを使う。 音符の領域の painter (`with_clip_rect(view.area)`) で描くので、領域の外は切れる。
   - 線の縦の位置が領域の外なら描かない (`overlaps_vertically` と同じ考え方)。
   - ファイル冒頭のモジュール doc に書いた描く順も直す。
4. **確かめる手段:** すべて `cargo test` で確かめる。
   - 判定の単体テスト: `vocal_editor_view.rs` の `#[cfg(test)]` に置く。
   - 画面のテスト: `crates/vox-app/src/app_tests/correction_line.rs` (新設) に置く。 `app_tests.rs` の `mod` に加える。
   - 補助は `app_tests/vocal_editor.rs` のものを使う: `vocal_fixture`、`note(..)`、`install_analysis`、`segments()`、`has_horizontal_line(color, width, y, left, right)`、`vocal_pos`。
   - 手で直した印は、`app_tests/manual_line.rs` の `line_polygons()` などで調べる (`pub(super)` にしてよい)。
   - 縦の拡大・縮小は `zoom_vocal_to` (`loudness_graph.rs`) で操作する。 横の拡大・縮小とスクロールは、`e3_the_note_x_matches_the_timeline_after_zooming_and_scrolling` と同じ操作で行う。

## Review Focus

1. **線が音符の本体と重なるとき:** 補正量が小さいと、元の位置が本体の縦の範囲に入る。 そのときも、線が本体の塗りの上に見える (描く順で確かめる)。
2. **領域の端:** 線の縦の位置が領域の外のときは描かない。 横は領域で切る (clip)。
3. **線の上を押す:** 線の上で、本体の外を押すと、空いた場所の操作になる。 選択は空になり、ドキュメントは変わらない (`Arc::ptr_eq`)。
4. **補正の後に手で動かした音符:** `center.manual` と `center.auto` の両方を持つ音符には、線を描かない (合意要件 35)。
5. **無音の音符:** 無音の音符でも、`center.auto != base` なら線を描く。 灰色の塗りと手で直した印と同時に出る。

---

### Task 1: 元の位置の線と、補正だけの音符の印の確認

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs`
- Create: `crates/vox-app/src/app_tests/correction_line.rs` (+ `app_tests.rs` の `mod`)
- Modify: `docs/spec.md`、`docs/glossary.md`、`docs/tech-spec.md`

**Interfaces:**
- Consumes: `Note`・`Layered<Cents>` (vox-core から再エクスポートされたもの)、`note_body_rect`、`NoteGeometry`
- Produces:
  - `moved_by_correction(note: &Note) -> bool`
  - `ORIGINAL_POSITION_COLOR`・`ORIGINAL_POSITION_WIDTH`。 テストから読めるよう `pub(crate)` にする。

- [ ] **Step 1: 判定の、失敗する単体テストを書く** (`moved_by_correction_requires_auto_differing_from_base_without_manual`)。 次の組で確かめる (`base` 6000)。

  | `auto` | `manual` | 結果 |
  | --- | --- | --- |
  | `None` | `None` | 偽 |
  | `Some(6000.0)` | `None` | 偽 |
  | `Some(6020.0)` | `None` | 真 |
  | `Some(5980.0)` | `None` | 真 |
  | `Some(6020.0)` | `Some(6100.0)` | 偽 |
  | `None` | `Some(6100.0)` | 偽 |

  無音の音符で `auto` が `Some(6020.0)`、`manual` が `None` のときは真。
- [ ] **Step 2: 画面の、失敗するテストを書く** (`app_tests/correction_line.rs`)。
  - **`bl1_only_notes_moved_by_correction_have_the_line`:** 4 つの音符を並べる。
    1. `auto` なし
    2. `auto == base`
    3. `auto = base + 100` (6000 → 6100)
    4. `auto = base + 100` で `manual` も持つ
    - 3 だけに、色 `ORIGINAL_POSITION_COLOR`・太さ 1.0 の水平線がある。 線の y は `center.base` (6000) の位置で、`vocal_fixture` の場面では literal の y になる。 x の範囲は 3 の本体の左右と同じ literal。
    - ほかの 3 つの音符の高さと範囲には、その線がない。
  - **`bl2_line_is_drawn_above_the_body_and_below_the_curve`:** 補正量が小さく (例: `auto = base + 20`)、線が本体と重なる音符で、描く順を確かめる。 `clipped_shapes` の位置で比べ、本体の塗り < 線 < ピッチカーブ になる。 `manual_line.rs` の `m3_draw_order_is_fill_line_outline_curve` を手本にする。
  - **`bl2_line_coexists_with_muted_selected_weak_and_manual_mark`:** 次の 4 つの音符で、線と、それぞれの表示 (灰色の塗り、青の 2 px の輪郭、破線、手で直した印の台形) が同時に出る。 4 つとも `auto != base`、`manual` なし。
    - 無音の音符
    - 選んだ音符
    - 信頼度 0.49 の音符
    - 揺れの倍率だけを手で直した音符
  - 線の色は、音符の本体・ピッチカーブ・声の大きさの帯の色と違う。 これは literal の色の不一致で確かめる。
  - **`bl2_pressing_the_line_outside_the_body_is_an_empty_click`:** 線の上で、本体の外を押す。
    - 横は本体の範囲の中で、縦は線の y にする。 本体の縦の範囲の外になるよう、補正量を 2 半音以上にする。
    - 押した後、選択が空で、ドキュメントが `Arc::ptr_eq` で同じ。
    - 同じ x で本体の中を押すと、その音符が選ばれる (線と本体の境の両側)。
  - **`bl2_line_follows_zoom_and_scroll`:** 次のそれぞれの後に、線の y が `center.base` の位置、x が本体の範囲にある。
    - 縦の拡大率を下限 8 と上限 48 にしたとき
    - 横に拡大したとき
    - 横と縦にスクロールしたとき
    - 期待値は、拡大率から計算した literal で書く。
  - **`bl3_auto_only_note_has_no_manual_mark_until_manual_is_added`:**
    - `auto` だけを持つ音符 (`auto != base`) には、手で直した印の台形がなく、線がある。
    - 同じ音符に `center.manual` を加えた版をセッションに入れると、印が出て、線が消える。
- [ ] **Step 3: テストを走らせ、失敗することを確かめる。** `cargo test -p vox-app correction_line` と、判定の単体テストを走らせる。
- [ ] **Step 4: `moved_by_correction`、定数、`paint_original_position_lines` を実装する。** 決めたこと 1〜3 のとおりに実装し、`paint` から呼ぶ。 モジュール doc と `paint_notes` の doc にある描く順の記述も直す。
- [ ] **Step 5: テストが通ることを確かめ、変異を入れて落ちることを確かめる。** 変異を入れて試すのは、次の 4 つ。 試した後は、変異を元に戻す。
  - `manual` の条件を外す
  - `base` の代わりに `effective()` を使う
  - 描く順を `paint_notes` の前に移す
  - 線を当たり判定に入れる
- [ ] **Step 6: 文書を直す。**
  - `docs/spec.md` の `## ボーカル編集`
    - 77 行の「表示内容」に、補正で動いた音符は元の位置 (解析値) を細い線で薄く残すことを書く。
    - 81 行の手で直した線の説明の後に、補正だけの音符には印が付かないことを書く。
  - `docs/glossary.md`: 91 行の「手で直した印」の後に、「元の位置の線」の行 (`ORIGINAL_POSITION_COLOR`・`moved_by_correction`・`paint_original_position_lines`) を足す。 89 行の「ボーカル編集の描画」の描く順の記述も直す。
  - `docs/tech-spec.md`: 317 行付近の「声の大きさのグラフと手で直した線 (f069)」の後に、元の位置の線の項目を足す。 書くことは次の 4 つ。
    - 条件
    - 描く順
    - 当たり判定に入れないこと
    - 見た目の定数
- [ ] **Step 7: 確かめる。** 次のすべてが通ることを確かめる。
  - `cargo test --workspace` の FAILED が 0
  - `cargo clippy --workspace --all-targets -- -D warnings` が警告なし
  - `cargo fmt --all`
- [ ] **Step 8: コミットする。** メッセージは 2 つ。
  - `feat: 補正で動いた音符の元の位置を線で描く (f063)`
  - `docs: 元の位置の線の仕様と用語を書く (f063)`
