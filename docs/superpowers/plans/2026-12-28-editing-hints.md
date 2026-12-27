# 編集画面の手がかり (f201、#438) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符がどれだけ直ったかと手で直したかをホバーで分かるようにし、休んだページ送りをボタンで戻せるようにし、動かせるものと動かした量を見せる。

**Architecture:** ホバーの文は `correction_result.rs` の純粋な関数だけで決める。 `再生位置へ戻る` は、`PlaybackPaging` に休みを読む関数と解く関数を足し、ボタンの四角を `TimelineRects::region_at` が除く。 ポインターの形は `app/input.rs` の 1 か所で、弱い順に設定する。 レーンの量は、下段の描画とは別に、画面の描画の最後で描く。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** `docs/superpowers/specs/2026-12-27-f201-editing-hints.md` (design doc: `docs/superpowers/specs/2026-12-27-operation-hints-design.md`)

## Global Constraints

- 文言と書式は feature doc の字のとおり。 テストの期待値は literal で書く
- `再生位置へ戻る` とレーンの量は、決めた条件の間だけ出す。 常に出る文は足さず、ほかの部品の配置は動かさない
- 変えないもの: ページ送りの休む条件と自動で再開する条件、つかめる範囲とドラッグの動き、チェック・白い線・保留の印の条件、音符のドラッグの `ms` の文、ホバーの文を出す条件と位置
- 依存ライブラリは変えない。 過去の feature doc は書き換えない
- 識別子は英語、コメントと文書は日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 休みを解いて表示を動かす入り口 | `PlaybackPaging::is_resting(&self) -> bool` と `PlaybackPaging::return_to_playhead(&mut self, viewport, playhead, project_len)`。 後者は `resting`・`jumped`・`moved_by_hand` を消し、`move_to` を呼ぶ。 `move_view_by_hand` は通さない (通すと、また休む) |
| ボタンの上の押しをレーンから外す方法 | `TimelineRects` に `return_button: Option<Rect>` を足し、`region_at` がその中では `None` を返す。 左、中、右のどのボタンも、ポインターの形も、これで外れる。 ホイールは今のまま届く |
| レーンの量の文を描く場所 | `show_drag_text` とは別の `show_lane_drag_text(ctx)` を、画面の描画の最後 (`show_note_menu` の近く) で毎回呼ぶ。 下段のタブに依らない。 描くのは `paint_wrapped_hover_text` |
| 量の求め方 | `TimelineTools::lane_drag()` が、ドラッグ中だけ、トラック、始めたときの開始位置、サンプルレート、ポインターの位置を返す。 量は (今の仮の版の開始位置 − 始めたときの開始位置) ÷ サンプルレート。 仮の版を読むので、限度に収めた後の値になる |
| ポインターの形の優先を決める場所 | 今と同じ `app/input.rs` の、入力を処理した後。 後に設定したものが勝つので、つかめる形、左右の矢印、十字、パネルの境界、ドラッグ中の形の順に設定する |
| ボタンの下端からの間隔 | 8 px。 ボタンの四角 (上下左右に 8 px を足したもの) がレーンの領域に入らなければ出さない |
| 期待値が変わる既存のテスト | `correction_result.rs` の `hover_text_before_correction_ignores_auto_and_manual`、`hover_text_after_correction_adds_the_corrected_name`、`app_tests/correction_result.rs` の補正後と手で直した音符の文、ポインターが既定の形であることを音符の本体かレーンの上で確かめるテスト (`app_tests` の `curve_draw`、`onset_edit`、`timing_drag`、`selection_band`、`loop_range`、`border_press`、`panes`、`loudness_graph` を調べる)。 これ以外の期待値を変えるときは、理由を報告に書く |

## Review Focus

- ボタンを押して離すまでの間に再生位置が見えるようになり、ボタンが消えたとき、その押しがレーンのクリックにならないこと
- ループ再生中に押すと、今の再生位置へ動き、その後のループの戻りでも追うこと
- レーンのドラッグ中に、そのトラックが消えるか解析が終わっても、量の文が落ちず、間違った値を出さないこと
- 重なった音符では、前に描いた音符ではなく、押したときに動く音符の上でつかめる形になること
- 音符を押したまま、別のウィンドウへ切り替えて戻ったとき、つかんでいる形が残らないこと

---

### Task 1: ホバーの文

**Files:**
- Modify: `crates/vox-app/src/correction_result.rs`、`crates/vox-app/src/app.rs` (コメントの行数)、`crates/vox-app/src/app_tests/correction_result.rs`、`test_shapes`、`app_tests/hover_hints.rs`、`app_tests/irreversible_hints.rs`
- Modify: `docs/spec.md` (240・252〜258・261 行)、`docs/glossary.md`

**Interfaces:** `hover_text(note, applied, sample_rate, stretch_warning) -> String` の形は変えない。 行の文は定数 `HAND_EDITED_TEXT` = `手で直した音符`。

**ふるまい:** `→` の後ろは、`applied` が真か、`note.center.manual` があるときに出す。 値は `effective_center` で、ずれは前と同じ `deviation_text`。 `手で直した音符` の行は `Note::has_manual_edit` が真のとき、1 行目の次に出す。

- [ ] **Step 1: テストを書く**: E1〜E7。 E2 は差 4.9 セントと 5 セントと、ちょうど 50 セント (`→` の後ろで高い方の音名と `-0.5`)。 E5 はカーブ、揺れ、無音、位置だけを直した音符を、補正の前と取り消しの後で。 E6 は `has_manual_edit` の 8 つの値を 1 つずつと、消した後。 E7 は 4 行の全文。 画面のテストで、E4 と取り消しの後を 1 つずつ
- [ ] **Step 2: RED** `cargo test -p vox-app correction_result`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンド
- [ ] **Step 5: テストの補助をまとめる** #437 のレビューの申し送り。 吹き出しの 12 px の文を集める `app_tests/hover_hints.rs` の `tooltip_lines` と `app_tests/irreversible_hints.rs` の `small_texts` の重なる部分を、`test_shapes` の 1 つの関数にする。 期待値は変えない
- [ ] **Step 6: 文書、検査、コミット** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、種別は `feat`

### Task 2: 再生位置へ戻る

**Files:**
- Create: `crates/vox-app/src/app_tests/return_to_playhead.rs`
- Modify: `crates/vox-app/src/playback_paging.rs`、`timeline.rs`、`app.rs`、`app/input.rs`、`app_tests.rs`
- Modify: `docs/spec.md` (209〜217 行)、`docs/glossary.md`

**ふるまい:** feature doc の `### 再生位置へ戻る` のとおり。 出すかどうかは、その描画のページ送りの判定の後の `is_resting` で決める。 ボタンはふつうのボタン (橙でない) で、今あるレーンの描画の上に同じ層で置き、ウィンドウとメニューより手前に出さない。 終了の待ちの間は無効にする。 押しは、前のフレームに描いたボタンの四角で判定する。

- [ ] **Step 1: スタブを置き、テストを書く**
  - `playback_paging.rs` の単体テスト: 手で動かして休むと `is_resting` が真、`return_to_playhead` の後は偽で表示の始まりが再生位置、その後に右端を越えるとページが送られる。 曲の終わりの近く (60 秒の曲、1 画面 10 秒) で再生位置 50 秒なら 50、55 秒なら 50
  - 画面のテスト: E8 (停止、一時停止、手で再生位置が見えるように戻したとき。 ほかの部品の四角が変わらない)、E9、E10 (ボタンの端の 1 px 内側と外側。 内側から始めたドラッグでレーンの開始位置が変わらない。 中クリックで再生位置が変わらない)、E11 (上段の最小の高さで収まる。 幅を狭めて、入る幅と 1 px 足りない幅)、E12
  - Review Focus の 1 つ目と 2 つ目
- [ ] **Step 2: RED** `cargo test -p vox-app playback_paging`、`cargo test -p vox-app return_to_playhead`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンドと `cargo test -p vox-app`
- [ ] **Step 5: 文書、検査、コミット** Task 1 の Step 6 と同じ

### Task 3: ポインターの形とレーンの量

**Files:**
- Create: `crates/vox-app/src/app_tests/grab_cursor.rs`、`crates/vox-app/src/app_tests/lane_drag_text.rs`
- Modify: `crates/vox-app/src/app/input.rs`、`timeline.rs`、`edit_tool.rs` (押している状態を読む関数が要るとき)、`note_select_tool.rs`、`app.rs`、`app_tests.rs`、上の表の既存のテスト
- Modify: `docs/spec.md` (レーンのドラッグの項、346・374〜376・409 行)、`docs/design-system.md` (230〜236 行)

**Interfaces:**

```rust
// timeline.rs
pub struct LaneDrag { pub track: TrackId, pub base_offset: FrameOffset, pub sample_rate: u32, pub pointer: Pos2 }
impl TimelineTools {
    /// 開始位置を動かしているドラッグ (4 px 動いた後だけ)。 `pointer` は画面上の位置。
    pub fn lane_drag(&self) -> Option<LaneDrag>;
    /// 動かせるレーンを押しているか (ドラッグになる前も含む)。
    pub fn holds_lane(&self) -> bool;
}
/// 動いた量の文。 `+0.120 秒` の形。
pub fn lane_offset_text(samples: i64, sample_rate: u32) -> String;
```

**ふるまい:** feature doc の `### ポインターの形` と `### レーンの動いた量` のとおり。
- つかめる形は、ボタンを押していないときだけ設定する。 音符は `note_body_rects` で、「カーブを描く」と「発音位置を直す」が効いていないとき。 レーンは `region_at` が `Lanes` で、`track_at` がトラックを返すとき。 どちらも、ほかの層の下とパネルの境界の上では出さない
- つかんでいる形は、音符の本体を押している間と、`holds_lane` の間。 右端と発音位置の線のドラッグは、今の左右の矢印のまま

- [ ] **Step 1: スタブを置き、テストを書く**
  - `lane_offset_text` の単体テスト (48000 Hz): 5760 → `+0.120 秒`、-5760 → `-0.120 秒`、0 と 23 と -23 → `0.000 秒`、24 → `+0.001 秒`、-24 → `-0.001 秒`
  - E13 (表の出す所と出さない所のすべて。 本体の端とレーンの端の両側)、E14 (押した時点、3 px、4 px、パネルの境界の上、離した後)、E15 (5 つの優先を 1 つずつ。 右端の範囲の内側と外側)
  - E16 (限度まで動かしたとき、限度に収めた後の差になる)、E17 (3 px と 4 px、離す、フォーカスを失う、取りやめ)、E18 (「ミキサー」、ボーカルなし、音符のドラッグの文が今と同じ)
  - Review Focus の 3〜5 つ目
- [ ] **Step 2: RED** `cargo test -p vox-app grab_cursor`、`cargo test -p vox-app lane_`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンドと `cargo test -p vox-app`
- [ ] **Step 5: 文書、検査、コミット** Task 1 の Step 6 と同じ
