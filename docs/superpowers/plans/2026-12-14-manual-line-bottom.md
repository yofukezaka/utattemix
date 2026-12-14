# 手で直した線を下端へ移す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 手で直した音符の白い半透明の線を、本体の上端の内側から下端の内側へ移す。 線は、枠線の下辺の内側に、すき間なく接して引く (Issue #156、f070)。

**Architecture:** `paint_manual_line` に、その音符を選んでいるかどうかを渡す。 線の位置は、本体の下端から「枠線の太さ」だけ上を線の下端とし、そこから高さ 2 px とする。 線は台形の凸多角形 (`PathShape::convex_polygon`) で描く。 下の 2 つの頂点は、本体の角の弧の内側へ寄せる。

**Tech Stack:** Rust、egui/epaint 0.38、egui_kittest

**Spec:**
- feature doc (正本): `docs/superpowers/specs/2026-12-14-f070-manual-line-bottom.md`
- design doc: `docs/superpowers/specs/2026-12-14-manual-line-bottom-design.md`
- Issue #156

## Global Constraints

- 線の色 `MANUAL_LINE_COLOR` (白 α 153)、高さ `MANUAL_LINE_HEIGHT` 2 px は変えない。 輪郭は付けない (`Stroke::NONE`)。
- 線の位置は、次の 2 通りとする。
  - 選んでいない音符: 本体の下端の 3 px 上から 1 px 上まで (y は `bottom − 3` から `bottom − 1`)。
  - 選んだ音符: 本体の下端の 4 px 上から 2 px 上まで (y は `bottom − 4` から `bottom − 2`)。
  - 線の位置は、選んでいるかどうか (`view.selected.contains(&note.id)`) だけで決める。
- 横は、本体の左端から右端まで。 下の左右の角は、本体の角の弧の内側に寄せる。 輪郭の外へはみ出さない。
- 描く順は、音符ごとに 塗り → 線 → 輪郭 とし、ピッチカーブは最後に描く。 この順は f069 から変えない。
- 線が音符の領域と縦に重ならないとき (接するだけの場合を含む) は、描かない (`overlaps_vertically`)。 位置と幅は、領域で切らない `note_body_rect` から求め、描くときは painter の clip で切る。
- テストの期待値は literal で書く。 境界は、両側の値で確かめる。
- コードの識別子は英語で書く。 コメントとテストのメッセージは日本語で書く。

## 決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **定数:** `MANUAL_LINE_INSET` を消す。 線の下端と本体の下端の距離は、その音符に描く枠線の太さとする。 選んでいない音符は `NOTE_OUTLINE_WIDTH: f32 = 1.0` (新設。 今の `Stroke::new(1.0, …)` の 1.0 をこれに置き換える)、選んだ音符は `SELECTED_NOTE_STROKE_WIDTH` (2.0) を使う。 枠線の太さと線の位置が、1 つの定数から決まる。
2. **選んでいるかどうかの渡し方:** `paint_manual_line(painter, view, analysis, note, selected: bool)`。 呼び出し側の `paint_notes` で `view.selected.contains(&note.id)` を求め、同じ値を輪郭の分岐にも使う。
3. **意図した変更のテスト:** `## 意図した変更のテスト` の表のとおり。
4. **線の角の丸みと図形:** egui は、高さ 2 px の塗りだけの四角を線分として描き、角の丸みを無視する (epaint 0.38.0 `tessellator.rs` 2057〜2070 行)。 そのため、線は 4 頂点の凸多角形 (`PathShape::convex_polygon(points, MANUAL_LINE_COLOR, Stroke::NONE)`) で描く。
   - 角の丸みの実効値は `r = min(NOTE_RADIUS, 本体の幅 / 2, 本体の高さ / 2)` とする。 egui が角の丸みを本体の大きさで止めるのと同じ。
   - 下端から h px 上の y での、左右の寄せ幅は `inset(h) = if h >= r { 0 } else { r − sqrt(r² − (r − h)²) }` とする。
   - 頂点は、左上 `(left + inset(h_top), y_top)`、右上 `(right − inset(h_top), y_top)`、右下 `(right − inset(h_bot), y_bot)`、左下 `(left + inset(h_bot), y_bot)` の順 (時計回り)。 `h_top` は線の上端の下端からの高さ (選んでいない音符 3、選んだ音符 4)、`h_bot` は線の下端の高さ (1、2) である。
   - 円の弧は凸なので、上下の頂点を結ぶ辺は弧の内側にある。 したがって、線は輪郭の外へはみ出さない。
   - 期待値の literal (r = 3 のとき): `inset(3) = 0`、`inset(4) = 0`、`inset(1) = 3 − √5 = 0.763932`、`inset(2) = 3 − √8 = 0.171573`。
5. **L7 の境界の確かめ方:** 論理座標の図形 (多角形の頂点の y) で確かめる。 画素への丸め後の見え方では確かめない。 場面は、既存の `center_with_body_top_above_area_bottom` と同じように、中心音高から逆算して作る。 欄の上端の側と、音符の領域の上端の側について、それぞれ下のずらし方で作る。
6. **確かめる手段:** L1〜L8・R1 は `cargo test` で確かめる (`app_tests/manual_line.rs`)。 D1 は、Task 1 の Step 6 の grep で確かめる。

## 意図した変更のテスト

| テスト (`app_tests/manual_line.rs`) | 改め方 |
| --- | --- |
| 補助の `line_shapes` / `line_rects` / `line_at` | 線を `RectShape` ではなく `PathShape` (`MANUAL_LINE_COLOR` の塗り・`Stroke::NONE`・closed・4 点) から探す形に改める。 頂点の外接矩形を返す補助と、頂点の列を返す補助を分ける |
| `m1_only_manually_edited_notes_have_the_line`、`m1_resetting_pitch_removes_the_line`、`m1_scale_back_to_100_removes_the_line`、`m2_the_line_spans_the_whole_body`、`m4_the_line_coexists_with_the_dashed_outline_only_below_confidence_0_5`、`m4_the_line_coexists_with_the_muted_gray_fill_and_outline`、`m6_the_line_is_clipped_to_the_note_area_at_the_left_and_right_edges` | 線の y の期待値を、新しい位置 (選んでいない音符は `bottom − 3`〜`bottom − 1`) の literal に改める。 付く条件・色・幅・切る範囲・描く順・破線の有無を確かめる部分は変えない |
| `m4_the_line_coexists_with_the_selection_frame` と `m4_…dashed…` の「上辺に重ならない」部分 | 外し、L1・L2 のテストに置き換える |
| `m6_a_body_across_the_top_of_the_graph_has_the_line_only_inside_the_note_area` | 外し、L7 のテストに置き換える |
| `m1_the_line_is_white_with_opacity_0_6_and_has_no_outline`、`m3_draw_order_is_fill_line_outline_curve`、`m5_no_triangle_anywhere` | 期待値は変えない。 `m1_the_line_is_white…` は、補助が `PathShape` を返すのに合わせ、塗りの色と `Stroke::NONE` を `PathShape` で確かめる。 `m5` の三角形の探し方 (3 点の閉じた `PathShape`) は、4 点の線を拾わないことを確かめる |
| ファイルの先頭の説明 | 新しい位置に改める |

## Review Focus

1. **幅の狭い音符:** 本体の幅が 1 px の音符では、角の丸みの実効値 r = 0.5 になる。 頂点が左右で交差せず、4 点とも本体の左右の端に乗ること (L5 のテスト)。
2. **選択の切り替え:** 同じ音符を選ぶと、線が 1 px 上に動く。 選択を外すと戻る (L3)。
3. **範囲のドラッグの途中:** ドラッグの途中で選択が変わる (範囲に入った音符が選ばれる) と、そのフレームで線の位置が変わる。 パニックせず、選んだ位置になること (L3 の補足のテスト)。
4. **欄にかかる音符と、領域の上端にかかる音符:** 線が領域にちょうど接する位置では描かない。 わずかにかかる位置では描く (L7)。
5. **ピッチカーブとの重なり:** 線は、ピッチカーブより先に描かれる (L6)。

---

### Task 1: 線を下端へ移し、角を丸める (コード・テスト・文書)

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (定数、`paint_notes`、`paint_manual_line`、`manual_line_points` の新設、モジュールと定数の doc)
- Modify: `crates/vox-app/src/app_tests/manual_line.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md` (feature doc の `### 文書` のとおり)

**Interfaces:**
- Produces: `fn manual_line_points(body: Rect, selected: bool) -> [Pos2; 4]` (vocal_editor_view.rs の自由関数。 単体テストの対象)。 `const NOTE_OUTLINE_WIDTH: f32 = 1.0`

- [ ] **Step 1: 失敗するテストを書く**
  - 単体テスト (vocal_editor_view.rs の tests): `manual_line_points`
    - `body = Rect::from_min_max((100,40),(200,56))`、選んでいない音符 → `[(100,53),(200,53),(199.236068,55),(100.763932,55)]` (誤差 1e-4)。
    - 同じ本体で、選んだ音符 → `[(100,52),(200,52),(199.828427,54),(100.171573,54)]`。
    - 幅 1 px の本体 `(100,40)-(101,56)` で、選んでいない音符 → `[(100,53),(101,53),(101,55),(100,55)]`。
  - `l1_unselected_line_sits_on_the_1px_outline`: 信頼度 1.0・0.5・0.49 (破線)・無音の、選んでいない手で直した音符で、線の頂点の y が `bottom − 3` と `bottom − 1` (literal)。 線の下端 `bottom − 1` は、1 px の枠線の下辺の上端 (`bottom − 1`) と同じ値である。
  - `l2_selected_line_sits_on_the_2px_frame`: 選んだ、信頼度 1.0・0.49・無音の、手で直した音符で、線の y が `bottom − 4` と `bottom − 2`。 0.49 と無音の音符に、破線・灰色の輪郭がなく、青い枠がある。
  - `l3_selecting_moves_the_line_up_by_1px`: 選ぶ前と後、選択を外す前と後で、線の y が `bottom − 3 → bottom − 4 → bottom − 3`。 高さは常に 2。 範囲のドラッグの途中で音符が範囲に入ったフレームで、線の y が `bottom − 4` になる (Review Focus 3)。
  - `l4_no_line_in_the_upper_half`: どの表示でも、線は音符 1 つにつき 1 本で、頂点の y がすべて本体の縦の中央より下にある。
  - `l5_white_0_6_no_outline_full_width`: 色・`Stroke::NONE`・上の 2 頂点の x が本体の左右の端に等しい。 幅 1 px の音符と、既定の拡大率で 100 px 以上の音符で確かめる。
  - `l6_order_fill_line_outline_curve_selected_and_not`: 選んでいない音符 (1 px の輪郭・破線・無音の灰色) と、選んだ音符 (青い枠) で、shapes の添字が 塗り < 線 < 輪郭 < カーブ の順である。
  - `l7_line_hidden_exactly_at_the_note_area_edges`: 次の 4 つの組で、ずらし方を 2 通りずつ試す。 組は、欄の上端の側・音符の領域の上端の側と、選んでいない・選んだの組み合わせである。
    - 線がちょうど領域に接する位置 → 線が描かれない。
    - そこから 0.5 px だけ領域にかかる位置 → 線が描かれる。
    - 音符の領域の上端の側で線が描かれない場面でも、本体の塗りは描かれる。
    - 左右の端の切り方は、既存の m6 の左右のテストで確かめる (y の期待値だけを改める)。
  - `l8_line_stays_inside_the_rounded_corners`: 選んでいない音符と選んだ音符で、線の下の 2 頂点が、本体の角の円の内側にある (中心からの距離 ≤ r + 1e-4)。 角の円は、左下が中心 `(left + 3, bottom − 3)`、右下が中心 `(right − 3, bottom − 3)`、半径 r = 3。 下の頂点の x が本体の端より内側にあり (`left < x`)、上の頂点の x は本体の端に等しい。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app manual_line` と `cargo test -p vox-app vocal_editor_view`。 Expected: FAIL (またはコンパイルエラー)。
- [ ] **Step 3: 実装する** — 決めたこと 1・2・4 のとおり。 `overlaps_vertically` には、多角形の y の範囲 (`y_top`、`y_bot`) を渡す。
- [ ] **Step 4: `## 意図した変更のテスト` の表のとおりに、既存のテストを直す。** 直したテストの名前と直し方を、報告に表で書く。 表にないテストが落ちたら、直さずに報告する。
- [ ] **Step 5: 文書を直す** — feature doc の `### 文書` のとおりに直す。 tech-spec には、`NOTE_OUTLINE_WIDTH`・`SELECTED_NOTE_STROKE_WIDTH` で位置が決まること、凸多角形で描いて角を丸めることを書く。 判断の記録として、`docs/thoughts/2026-12-14-f070-design-decisions.md` と `docs/thoughts/2026-12-14-f070-implementation-decisions.md` への参照も書く。 後者はオーケストレーターが作る。
- [ ] **Step 6: 確かめる**
  - `cargo fmt --all -- --check` と `cargo clippy --workspace --all-targets -- -D warnings` が通る。
  - `cargo test --workspace` で FAILED が 0。
  - `grep -n "上端の内側\|上辺に重ならない\|上辺にも重ならない" docs/spec.md docs/tech-spec.md docs/glossary.md` の出力に、手で直した線についての記述がない。
  - `git diff origin/main -- docs/superpowers/specs/2026-12-14-f069-loudness-graph-and-manual-line.md docs/superpowers/specs/2026-12-14-loudness-graph-and-manual-line-design.md docs/thoughts/2026-12-14-f069-design-decisions.md docs/thoughts/2026-12-14-f069-implementation-decisions.md` の出力が空。
- [ ] **Step 7: コミットする** — コードは `feat: 手で直した線を音符の下端の内側へ移す (f070)`、文書は `docs: …` で、別々にコミットしてよい。
