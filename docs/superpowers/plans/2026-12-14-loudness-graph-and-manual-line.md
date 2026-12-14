# 声の大きさのグラフと手で直した線 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集の下端に、声の大きさのグラフの欄 (57 px) を置く。 音符ごとの声の大きさの帯と、手で直した音符の白い三角の印をやめ、手で直した音符は本体の上端の内側の白い半透明の線で示す (Issue #154、f069)。

**Architecture:** `Layout::vocal_editor_area` を「音符の領域」(欄を除いた右の領域) の意味にし、欄の矩形を `Layout::loudness_graph` (右) と `Layout::loudness_graph_keys` (左の列) として足す。 押下・右クリック・S・十字のポインター・当たり判定は、今と同じく `vocal_editor_area` だけを見るので、欄の中では何も起きない。 ホイールだけは欄も中身として扱う。 描画は `VocalEditorView` に欄の矩形を渡し、音符の領域で切った painter と、欄で切った painter に分けて描く。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest (app_tests)

**Spec:**
- feature doc (正本): `docs/superpowers/specs/2026-12-14-f069-loudness-graph-and-manual-line.md`
- design doc: `docs/superpowers/specs/2026-12-14-loudness-graph-and-manual-line-design.md` (`## 合意要件`)
- Issue #154

## Global Constraints

- 欄の高さ `LOUDNESS_GRAPH_HEIGHT = 57.0` px。 縦の拡大率 (8〜48 px/半音) に依らない。
- 縦の範囲: −60 dB (`LOUDNESS_MIN_DB = -60.0`) を欄の下端、0 dB (`LOUDNESS_MAX_DB = 0.0`) を欄の上端の線のすぐ下 (欄の上端 + 1 px) とする。 グラフの高さの最大は 56 px で、dB に線形とする。 −60 dB 以下と、−∞・NaN は高さ 0 (描かない)。 0 dB 以上は 56 px で止める。
- グラフの色: 橙 `#FF9F45`、α 158 (不透明度 0.62)。 無音の音符の範囲は灰色 `#8A8A8A`、α 158。
- 欄の上端の 1 px の線の色は、右が `ROW_LINE_C` (#3A4050)、左の列が `KEY_LINE_C` (#5A6274)。
- 欄の背景は `LOUDNESS_GRAPH_BACKGROUND = #0E1014` で、左の列と右の領域の両方に塗る。
- 「音量」は、左の列の音名と同じ字 (`KEY_TEXT_SIZE` 10、`KEY_TEXT` 色、右寄せ、右端から `KEY_TEXT_PADDING_RIGHT` 6 px)。 上端は、欄の上端 + 1 + `KEY_TEXT_PADDING_TOP` (2) px。
- 手で直した線: 白、α 153 (不透明度 0.6)、高さ 2 px。 上端は本体の上端 + 2 px、横は本体の左端から右端まで。
- 描く順: 段の背景 → 無声区間 → (音符ごとに) 塗り → 手で直した線 → 輪郭 → ピッチカーブ → 再生位置 → 範囲の四角。 欄は、背景 → グラフ → 上端の線 → 再生位置の順。
- 「表示」>「声の大きさ」(`VocalEditorState::show_loudness`) は、保存せず、起動時は true。
- コードの識別子は英語、コメントとテストのメッセージは日本語。
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。
- main にあった既存テストの期待値は、`## 意図した変更のテスト` に挙げたもの以外は変えない。

## 決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **0 dB の位置と上端の線:** 線は欄の上端の 1 px (`[top, top+1)`) に描く。 0 dB はそのすぐ下 (`top + 1`) とする。 グラフの縦の範囲は `[top+1, bottom]` の 56 px で、グラフが線を覆わない。
2. **欄の背景と「音量」の文字:** Global Constraints のとおり。 背景は `#0E1014` とする。 これは、段の背景 (#191C22 / #141621) と、右の領域の背景 (#111318) のどちらよりも暗く、見分けられる。 文字は、左の列の音名と同じ大きさ・色・寄せ方にする。
3. **1 つの列に無音とそれ以外が混ざるとき:** 列の色は、その列で最大の値を持つフレームの色とする。 同じ値なら橙にする。
4. **グラフの図形:** f056 の §8 と同じ列の決め方で、列ごとに矩形を 1 つ作る (`x の整数部` は右の領域の左端から測る)。 矩形は、上端が高さで決まる y、下端が欄の下端で、左右は列の最初のフレームの左端から最後のフレームの右端まで。 橙の矩形の `Mesh` を 1 つ、灰色の矩形の `Mesh` を 1 つ作る (空なら作らない)。 走査するフレームは、既存の `visible_frames` で表示範囲のフレームに限る。 欄の矩形で切った painter に描く。
5. **矩形の持ち方:**
   - `Layout::vocal_editor_area` は音符の領域とし、欄を出しているときは中身から欄を除く。 欄の矩形は `Layout::loudness_graph: Option<Rect>` と `Layout::loudness_graph_keys: Option<Rect>` に入れる。
   - 欄を隠しているとき、ミキサーのタブのとき、左の列の幅が 0 のときは `None` とする (`loudness_graph_keys` は左の列の幅が 0 のときも `None`)。
   - 中身の高さが 57 px 未満なら、欄を中身全体とし、音符の領域の高さを 0 にする (top = bottom = 中身の上端)。
   - `vocal_editor.prepare` には音符の領域の高さを渡す。
   - 押下 (`input.rs` の Press の選ぶ操作)、右クリック (`on_secondary_press`)、S (`split_target_at`)、十字のポインター、`note_body_rects` は、引き続き `vocal_editor_area` を使う。 egui の `Rect::contains` は下端を含むので、`Layout::over_note_area(pos: Pos2) -> bool` を足して、この 4 か所で使う。 これは `vocal_editor_area.contains(pos)` で、欄があるときは `pos.y < area.bottom()` も要る。 欄の上端ちょうど (y = 欄の上端) は欄に属する。
   - ホイールは、`vocal_editor_area`・`vocal_editor_keys`・`loudness_graph`・`loudness_graph_keys` のどれかの上なら、`on_vocal_editor_wheel` に渡す。 `over_area` (ポインターの x を拡大の基準にするか) は、`vocal_editor_area` か `loudness_graph` の上で真とする。
6. **定数と関数:**
   - `vocal_editor_view.rs` から消すもの: `paint_loudness_bands`、`paint_manual_marks`、`LOUDNESS_BAND_*`、`MANUAL_MARK_*`、`MANUAL_MARK_MIN_SIZE`。
   - 足すもの: `pub(crate) const LOUDNESS_GRAPH_HEIGHT: f32 = 57.0;`、`LOUDNESS_MAX_DB` を `0.0` に改める、`LOUDNESS_GRAPH_BACKGROUND`、`pub(crate) fn loudness_graph_height(db: f32) -> f32` (0〜56)、`paint_loudness_graph`、`MANUAL_LINE_COLOR` (白 α 153)、`MANUAL_LINE_HEIGHT = 2.0`、`MANUAL_LINE_INSET = 2.0`。
   - 無声区間の帯の定数 (`BAND_BOTTOM_MARGIN` 4、`BAND_HEIGHT` 12) は変えない。 音符の領域の下端から測るので、欄のすぐ上になる。
7. **意図した変更のテスト:** `## 意図した変更のテスト` の表のとおり。
8. **確かめる手段:** G1〜G15・M1〜M6・R1 は `cargo test` (`crates/vox-app/src/app_tests/loudness_graph.rs`、`manual_line.rs` と、`vocal_editor_view.rs` の単体テスト)。 D1 は Task 4 の検証コマンド (grep)。

## 意図した変更のテスト

| テスト | 改め方 |
| --- | --- |
| `app_tests/loudness_band.rs` 全体 | Task 2 でファイルを消す。 DG2 の 3 つのテスト (`dg2_view_menu_toggles_the_band`、`dg2_new_and_open_keep_the_setting_and_it_is_not_saved` と、起動し直すテスト) は、Task 1 で `loudness_graph.rs` に G15 として移す。 確かめる対象は欄にする |
| `app_tests/manual_mark.rs` 全体 | Task 3 でファイルを消し、`manual_line.rs` に置き換える。 印が付く条件・「音高を元に戻す」・100% に戻すのテストは、対象を線に替えて M1 として残す |
| Task 1 で欄を出したことで落ちる既存のテスト | 実装者が、落ちたテストの名前をすべて報告に挙げる。 テストが確かめているものによって、次のどちらかにする。 (a) 縦の配置 (領域の高さ、縦軸の表示の高さ、置き直した音符の y、無声区間の帯の y、再生位置の線の下端) を確かめているテストは、期待値を、欄を除いた値の literal に改める。 (b) 縦の配置と関係のない操作 (クリックした音符、選択、ドキュメントの変化) を確かめていて、欄の分だけ y がずれて落ちたテストは、そのテストの準備で `show_loudness` を false にする (fixture のヘルパーを 1 つ足して使う)。 期待値を変えずに準備だけを足す |

## Review Focus

1. **欄の上端ちょうどの押下:** `Rect::contains` は下端を含む。 y = 欄の上端の押下が、選ぶ・S・右クリック・カーブを描くのどれにも届かないこと。 1 px 上 (音符の領域の中) の押下は届くこと (G13 のテスト)。
2. **中身が 57 px 未満:** 下段を最小にしたとき、音符の領域の高さ 0 で `PitchAxis` に 0 を渡しても、パニックや NaN にならず、欄が中身の外に出ないこと (G5)。
3. **ドラッグ中に欄を出し入れ:** 範囲のドラッグや音符のドラッグの途中で「表示」>「声の大きさ」を切り替えても、パニックせず、ドラッグが続いて離せること。
4. **縮小した長い曲:** 最小の拡大率でも、グラフの矩形の数が欄の幅 (px) + 1 以下であること (G8 の縮小のテスト)。
5. **ミキサーのタブ:** 下段をミキサーにすると、`loudness_graph` が `None` で、欄の上のホイールや押下がボーカル編集に届かないこと。

---

### Task 1: 欄の矩形、縦の分け方、欄の見た目と入力

**Files:**
- Modify: `crates/vox-app/src/app.rs` (`Layout`、`show_lower_pane`、`show_vocal_editor`)
- Modify: `crates/vox-app/src/app/input.rs` (ホイール、押下、十字のポインター、`on_secondary_press`)
- Modify: `crates/vox-app/src/app/note_ops.rs` (`split_target_at`)
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`VocalEditorView` に `graph: Option<Rect>` と `graph_keys: Option<Rect>`、欄の背景・線・文字、再生位置を欄の下端まで延ばす)
- Create: `crates/vox-app/src/app_tests/loudness_graph.rs` (mod の登録も)
- Modify: Task 1 で落ちる既存のテスト (`## 意図した変更のテスト` の 3 行目の方針で)

**Interfaces:**
- Produces:
  - `pub(crate) const LOUDNESS_GRAPH_HEIGHT: f32 = 57.0;` (vocal_editor_view.rs)
  - `Layout::loudness_graph: Option<Rect>`、`Layout::loudness_graph_keys: Option<Rect>`
  - `Layout::over_note_area(&self, pos: Pos2) -> bool`
  - `VocalEditorView::graph: Option<Rect>`、`VocalEditorView::graph_keys: Option<Rect>`
  - `pub(crate) const LOUDNESS_GRAPH_BACKGROUND: Color32 = Color32::from_rgb(0x0E, 0x10, 0x14);`
  - テスト用のヘルパー `Fixture::hide_loudness_graph(&mut self)` (`show_loudness` を false にして 1 フレーム進める)

- [ ] **Step 1: 失敗するテストを書く** (`loudness_graph.rs`。 既存の fixture の作り方は `loudness_band.rs` を参照する。 期待値は、fixture の中身の矩形から手で計算した literal にする)
  - `g2_the_graph_sits_at_the_bottom_and_is_57px_tall`: `layout.loudness_graph` の bottom が中身の bottom と等しく、高さが `57.0`。 縦の拡大率を 8・19・48 px/半音にしても、矩形が同じ。
  - `g3_showing_the_graph_takes_57px_from_the_note_area`: 欄を出しているとき、`vocal_editor_area.height()` と `vocal_editor().axis` の表示の高さが「中身 − 57」の literal。 隠すと中身の高さの literal。 出し直すと戻る。 出し入れの前後で、音符の領域の上端の音高 (`axis.y_to_cents(0)`) が同じ。
  - `g3_recentering_puts_the_median_at_the_middle_of_the_note_area`: 表示対象を替えて置き直したとき、中央値の音符の中心の y が、音符の領域の中央の literal。
  - `g4_nothing_of_the_note_area_is_drawn_in_the_graph`: 欄の矩形に重なる図形が、欄の背景・グラフ・欄の線・欄の文字・再生位置だけ。 目盛り・段の背景・音符・カーブは、clip rect が音符の領域。 無声区間の帯の下端が、出しているときは `欄の上端 − 4`、隠しているときは `中身の下端 − 4`。
  - `g5_a_short_content_gives_the_whole_height_to_the_graph`: 中身の高さ 56・57・58 px (下段の高さを変えて作る) で、音符の領域の高さが 0・0・1、欄が中身の中に収まる。
  - `g10_the_graph_has_its_label_line_and_background`: 左の列の欄の部分に「音量」の text がある。 線の色が、右が `#3A4050`、左が `#5A6274` で、`#1E2129` ではない。 背景 `#0E1014` が左右に塗られる。 トラック一覧を隠して左の列の幅を 0 にすると、「音量」がない。
  - `g12_the_playhead_runs_down_to_the_bottom_of_the_graph`: 再生位置の線の下端が欄の下端。 隠すと中身の下端。
  - `g13_presses_in_the_graph_do_nothing`: 欄の上端ちょうど (y = 欄の上端) と欄の中で、次の操作をする。 クリック、Ctrl/Shift クリック、ドラッグ、右クリック、S、「カーブを描く」ON の押下とドラッグ、「音量」の上のクリック。 どの後も、選択・ドキュメント (`Arc::ptr_eq`)・Undo の段の数が同じで、音符のメニューが開かず、十字のポインターでない。 本体が欄にはみ出した音符で、欄の中の部分を押しても選ばれない。 y = 欄の上端 − 1 の同じ x の押下は、その音符を選ぶ。
  - `g14_the_wheel_over_the_graph_scrolls_like_the_content`: 欄の上で、修飾なし・Shift・Ctrl・Alt のホイールをかけた後の縦の表示位置・横の表示位置・横の拡大率・縦の拡大率が、音符の領域の上で同じホイールをかけた後と同じ。 縦のスクロールの前後で、欄の矩形が同じ。
  - `g15_view_menu_toggles_the_graph` / `g15_new_and_open_keep_the_setting_and_it_is_not_saved` / 起動し直すテスト: `loudness_band.rs` の DG2 のテストを移し、確かめる対象を `layout.loudness_graph` の有無に替える。 解析のフレームがないときも欄が出て、音符の領域の高さが同じであることも確かめる。
  - Review Focus 3: `focus_toggling_the_graph_during_a_range_drag_keeps_the_drag`。 Review Focus 5: `focus_the_mixer_tab_has_no_graph`。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app loudness_graph`。 Expected: コンパイルエラーか assertion で FAIL。
- [ ] **Step 3: 実装する** — 決めたこと 1・2・5 のとおり。 `show_lower_pane` で中身を分け、`show_vocal_editor` に欄の矩形を渡す。 `paint` は、欄の背景・線・文字・再生位置を、欄で切った painter に描く。 表示対象がないときは何も描かない (今の `show_vocal_editor` の早い return のまま)。
- [ ] **Step 4: ワークスペース全体のテストを実行する** — `cargo test --workspace`。 落ちた既存のテストは、`## 意図した変更のテスト` の 3 行目の方針で直す。 直したテストと、(a)・(b) のどちらにしたかを、報告に表で書く。
- [ ] **Step 5: 通ることを確かめる** — `cargo test --workspace` で FAILED が 0。
- [ ] **Step 6: コミットする** — `feat: ボーカル編集の下端に声の大きさの欄を置く (f069)`

### Task 2: 声の大きさのグラフ (音符ごとの帯をやめる)

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`paint_loudness_bands` を消し、`paint_loudness_graph` と `loudness_graph_height` を足す)
- Modify: `crates/vox-app/src/app_tests/loudness_graph.rs`
- Delete: `crates/vox-app/src/app_tests/loudness_band.rs` (mod の登録も)

**Interfaces:**
- Consumes: Task 1 の `VocalEditorView::graph`、`LOUDNESS_GRAPH_HEIGHT`
- Produces: `pub(crate) fn loudness_graph_height(db: f32) -> f32`

- [ ] **Step 1: 失敗するテストを書く**
  - 単体テスト (vocal_editor_view.rs の tests): `loudness_graph_height` について、次の値を確かめる。
    - −60.0 → 0.0、−59.0 → 0.93333 (誤差 1e-4)、−30.0 → 28.0
    - 0.0 → 56.0、6.0 → 56.0、−120.0 → 0.0
    - `f32::NEG_INFINITY` → 0.0、`f32::NAN` → 0.0
  - `g1_no_band_under_notes_and_a_graph_in_the_strip`: 解析のフレームを持つ表示対象で、音符の本体の下 (本体の下端から 2〜8 px) に `Mesh` がない。 欄の中に橙の `Mesh` がある。
  - `g6_the_column_height_follows_the_loudness`: 列ごとに −60・−59・−30・0・+6 dB のフレームを並べた fixture を、1 フレームが 1 px 以上になる拡大率で使う。 −60 の列は矩形がない。 −59・−30・0・+6 の列の矩形の上端が、それぞれ `欄の下端 − 0.93333`・`欄の下端 − 28`・`欄の上端 + 1`・`欄の上端 + 1` の literal。
  - `g7_the_graph_is_drawn_outside_notes`: 最初の音符の前、音符と音符の間、無声区間のフレームにも、矩形がある。 本体の端の外のすぐ隣の列にも矩形がある。
  - `g8_a_column_takes_the_loudest_frame` / `g8_the_frame_on_a_column_boundary_belongs_to_the_next_column` / `g8_one_rect_per_frame_when_a_frame_is_wider_than_a_pixel` / `g8_a_zoomed_out_long_track_has_at_most_one_rect_per_pixel`: `loudness_band.rs` の同じ趣旨のテスト (dg1_a_column…、dg1_the_frame_on_a_column_boundary…、dg1_a_zoomed_out…) を、欄の矩形に合わせて書き直す。
  - `g9_muted_range_is_gray_and_unmuting_restores_orange`: 無音の音符の範囲の列は灰色 α 158、外は橙 α 158。 「無音を解除」すると橙になる。 信頼度 0.5 と 0.49 の音符の範囲は、どちらも橙。 無音の範囲の端の列で、最大のフレームが無音の範囲の外にあるときは橙 (決めたこと 3)。
  - `g11_the_graph_follows_horizontal_view_and_offset_but_not_vertical`: 横のスクロールと拡大の後、ある時刻の列の x が、同じ時刻の音符の左端の x と一致する。 開始位置補正を 0 と 4800 サンプルにしたとき、列が同じ量だけ動く。 縦のスクロールと縦の拡大の前後で、グラフの矩形の集合が同じ。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app loudness_graph`。 Expected: FAIL。
- [ ] **Step 3: 実装する** — 決めたこと 1・3・4・6 のとおり。 列の決め方は、今の `paint_loudness_bands` の列の処理を流用する。 `loudness_band.rs` を消す。
- [ ] **Step 4: 通ることを確かめる** — `cargo test --workspace`。
- [ ] **Step 5: コミットする** — `feat: 声の大きさを欄のグラフで描き、音符ごとの帯をやめる (f069)`

### Task 3: 手で直した線 (白い三角の印をやめる)

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`paint_notes` を、音符ごとに塗り → 線 → 輪郭に分ける。 `paint_manual_marks` と `MANUAL_MARK_*` を消す)
- Create: `crates/vox-app/src/app_tests/manual_line.rs`
- Delete: `crates/vox-app/src/app_tests/manual_mark.rs` (mod の登録も)

**Interfaces:**
- Consumes: `Note::has_manual_edit`

- [ ] **Step 1: 失敗するテストを書く** (`manual_line.rs`)
  - `m1_only_manually_edited_notes_have_the_line`: 手で直した値の種類ごとに音符を作る。 種類は、中心音高、倍率、無音化、描いたカーブ、境界の印、開始位置の `manual`、長さの `manual`。 それぞれの音符に、白 α 153 の矩形 `[left, top+2, right, top+4]` がある。 手で直していない音符にはない。
  - `m1_resetting_pitch_removes_the_line`、`m1_scale_back_to_100_removes_the_line` (101% では残る): `manual_mark.rs` の同じ趣旨のテストを、線の対象に替えて移す。
  - `m2_the_line_spans_the_whole_body`: 本体の幅が 1 px の音符と、既定の拡大率で 100 px 以上の音符で、線の左右が本体の左右と等しい。
  - `m3_draw_order_is_fill_line_outline_curve`: 手で直した音符 1 つで、shapes の中の添字が、塗り < 線 < 輪郭 < カーブの順。
  - `m4_the_line_coexists_with_selection_dashes_and_mute`: 次の 3 つの音符で、線が描かれることを確かめる。
    - 選んだ音符: 線と青い 2 px の枠がある。 線の上端 (top+2) が、枠の内側 (top+2 以上) にある。 枠は線より後に描かれる。
    - 選んでいない、信頼度 0.49 の音符: 線と破線がある。 線が、破線の上辺の y (top+0.5〜top+1.5) と重ならない。 信頼度 0.5 の音符には、破線がない。
    - 無音の音符: 線と灰色の塗り・輪郭がある。 無音でない音符では、塗りが橙である。
  - `m5_no_triangle_anywhere`: 3 頂点の closed な `PathShape` が、どの場面にもない。
  - `m6_the_line_is_clipped_to_the_note_area`: 本体が右の領域の左端の外・右端の外にはみ出した音符で、線の clip rect が音符の領域になる。 本体が欄の上端にかかる音符でも、線 (top+2〜top+4) が音符の領域の中にあれば描かれる。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app manual_line`。 Expected: FAIL。
- [ ] **Step 3: 実装する** — 決めたこと 6 のとおり。 音符ごとに、塗り (輪郭なしの `RectShape`)、手で直した線、輪郭の順に描く。 輪郭は、選択の青い枠、破線、1 px の輪郭のどれか。 `manual_mark.rs` を消す。
- [ ] **Step 4: 通ることを確かめる** — `cargo test --workspace`。
- [ ] **Step 5: コミットする** — `feat: 手で直した音符を本体の上端の線で示す (f069)`

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md` (feature doc の `### 文書` の項目すべて)

- [ ] **Step 1: feature doc の `### 文書` のとおりに改める。** 値 (57 px、−60〜0 dB、α、色、描く順) は、Task 1〜3 のコードの定数と一致させる。 モジュールの doc (`vocal_editor_view.rs` の 1〜4 行) の描く順も合わせる。
- [ ] **Step 2: 検証する** — 次の 3 つを確かめる。
  - `grep -n "声の大きさの帯\|直角三角形\|白い三角" docs/spec.md docs/tech-spec.md docs/glossary.md` の出力が空。
  - `git diff origin/main -- docs/superpowers/specs/2026-12-12-f056-editor-marks-and-guide.md docs/thoughts/2026-12-14-f056-plan-decisions.md` の出力が空。
  - `cargo test --workspace` で FAILED が 0。
- [ ] **Step 3: コミットする** — `docs: 声の大きさのグラフと手で直した線を仕様に反映する (f069)`
