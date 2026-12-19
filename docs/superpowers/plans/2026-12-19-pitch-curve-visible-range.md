# f088 ピッチカーブの表示の計算を見えているフレーズの範囲に比例させる Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカルエディタのピッチカーブの表示 (`curve_cents`) が、レンダリングの範囲を 1 回の描画で 1 回だけまとめて求め、見えているフレーズだけ、そのフレーズのレンダリングの範囲の長さの配列で目標のカーブを計算するようにする。 表示の値とレンダリングの出力はビット単位で今と同じ。

**Architecture:** vox-render の `plan.rs` で、`plan_segments` と範囲の規則のコード (`candidate_range` と `cursor` の引き継ぎ) を共有する `phrase_render_ranges` を足す。 `target.rs`・`drawn.rs` の計算を「フレームの窓」(配列に持つフレームの範囲) で行う核に作り直し、今の公開の関数は窓を全体にして核を呼ぶ。 窓の外のフレームの状態 (`owner`・`joined`) は配列に持たず、区間の列から関数で求める。 vox-app の `curve_cents` は、範囲をまとめて求め、見えるフレーズだけ窓を範囲にした核で目標を計算する。 変更の前の実装は、テストのときだけの参照の実装として残し、ビット単位で比べる。

**Tech Stack:** Rust、vox-render・vox-core・vox-app。 新しい依存は加えない。

**Spec:** `docs/superpowers/specs/2026-12-19-f088-pitch-curve-visible-range.md` (design doc: `docs/superpowers/specs/2026-12-19-carryover-perf-and-test-design.md`、Issue #152)

## Global Constraints

- 今の公開の関数 (`pitch_shift_curve`・`pitch_shift_curve_in`・`target_pitch_curve`・`target_pitch_curve_in`・`phrase_render_range`・`plan_segments`) の名前、引数、結果は変えない
- 表示は範囲を別の規則で求め直さず、`plan_segments` と同じコードを使う。 範囲の規則のコード (`candidate_range` と `cursor` の引き継ぎ) は 1 つにする
- 画面の外のフレーズでは、目標のカーブを計算せず、そのための配列も確保しない
- ドラッグ中の仮の版を表示する扱い、無音の音符を薄く描く扱い (`muted_frames`) は変えない
- 表示の値とレンダリングの出力は今とビット単位で同じ。 既存のテストの期待値 (literal) を変えない
- 範囲外: レンダラーの計算量の改善、波形の描画、音符の描画、`muted_frames`、範囲の規則の変更

## 実装計画で決めること への答え

### 範囲の長さで計算する関数の名前と引数、今の公開の関数をそれで作り直すか

- `pub fn target_pitch_curve_window(phrase: &Phrase, frames: &AnalysisFrames, range: SourceRange) -> FrameWindow<Option<Cents>>` を `target.rs` に足し、`lib.rs` から公開する。 `FrameWindow<T> { pub first: usize, pub values: Vec<T> }` は、解析のフレーム `first..first + values.len()` の値。 窓は `range` を解析のフレームに写した `range.start.div_ceil(hop)..range.end.div_ceil(hop)` を `frames.len()` に収めたもの (今の `curve_cents` の `to_frame` と同じ写し方)
- 核は `pub(crate) fn pitch_shift_curve_window(phrase, frames, range, window: Range<usize>) -> Vec<f64>` (長さは `window.len()`)。 今の `pitch_shift_curve_in` は `window = 0..frames.len()` で核を呼ぶ形に作り直す (`target_pitch_curve_in`・`pitch_shift_curve`・`target_pitch_curve` はそれを通るので、すべて核を通る)
- `outside_curve` は窓のフレームだけを計算する (塊の分け方、つなぎの幅は今と同じ)。 `drawn::apply` は、`curve`・`outside`・`drawn`・`owner`・`joined` を窓の長さで持ち、窓の外のフレームを書かない

### 範囲が音符より狭いとき (`ramp` が範囲の外のフレームを見る分)

- `ramp` の「区間の外」のループは、窓の外のフレームの `owner` と `joined` を、配列でなく関数で求める: `owner_of(frame)` は時刻が区間の `first()..=last()` に入る区間の位置 (`draw` が付ける値と同じ。 後の区間が上書きするので、入る区間のうち最後のもの)、`joined_at(frame)` は `join` の条件 (隣り合う区間の組で `q - p <= 2 * edge`、間のフレームがあり、`p < time < q`) に当たるか。 有声かどうか (`voiced_f0`) は今も `frames` を直接読むので、窓の外でも配列を持たない
- 窓の中のフレームは、今と同じく配列の値を使う。 書き込み (`fade`) は窓の中で、かつ今と同じ条件 (`time <= window.last` / `time >= window.first`) のフレームだけ
- 作業用の配列はすべて窓の長さ (範囲のフレーム数) で確保し、曲の長さに依らない

### vox-render の関数を vox-app へ届ける方法

- 今と同じく vox-core の `lib.rs` の公開し直し (126 行の `pub use vox_render::{...}`) に、`phrase_render_ranges`・`target_pitch_curve_window`・`FrameWindow` を加える

### `plan_segments` の `debug_assert!` を表示の経路に含めるか

- 含めない。 アサートは `plan_segments` の中に残し、共有の関数 (`render_ranges` の反復) には置かない
- 理由: 表示はドラッグ中の仮の版を毎フレーム読み、表示の経路でデバッグビルドだけ panic させる利点がない。 レンダリングの経路 (`plan_segments`) では今と同じく確かめる

### レンダラーも範囲の長さの計算に替えるか

- 替えない (範囲外)。 レンダラーは今の `pitch_shift_curve_in` を呼び続け、それが核を通るので、V2 は核の全体の窓の結果が変更の前と同じであることで確かめる

### 範囲をまとめて求める方法

- `plan.rs` に `fn render_ranges(phrases, source_frames, sample_rate) -> impl Iterator<Item = (usize, u64, u64)>` (手で直した値を持ち、範囲が空でないフレーズの番号と範囲。 `cursor` を引き継ぐ) を置き、`plan_segments` はこれを使って `Source` と `Render` を作る形に作り直す
- 公開する `pub fn phrase_render_ranges(phrases: &[Arc<Phrase>], source_frames: FrameCount, sample_rate: u32) -> Vec<(usize, SourceRange)>` は `render_ranges` を集める
- `phrase_render_range` (1 つずつ求める今の関数) は名前・結果を変えずに残す。 その中の `cursor` の計算も `candidate_range` を使う今の形のまま (範囲の規則は `candidate_range` に 1 つ)

### V3・V4・V7 を確かめる手段

- V7: vox-render の `plan.rs` のテストで、`phrase_render_ranges` の結果が、同じ入力の `plan_segments` の `Render` の (フレーズの `Arc` のポインター、範囲) の列と同じであることを、表の 5 つの場合で確かめる。 「1 回だけ」は、`curve_cents` が `phrase_render_ranges` をループの外で 1 回呼ぶ作りで満たし、レビューで確かめる (`curve_cents` の中に `phrase_render_range` の呼び出しが残っていないこと)
- V3・V7: `curve_cents` の計算を、範囲の列を求める関数と目標を計算する関数を引数で受ける形 `fn curve_cents_with(analysis, frames, first, last, ranges: impl FnOnce(&[Arc<Phrase>], FrameCount, u32) -> Vec<(usize, SourceRange)>, compute: impl FnMut(&Phrase, SourceRange) -> FrameWindow<Option<Cents>>)` に分け、`curve_cents` は `phrase_render_ranges` と `target_pitch_curve_window` を渡す。 `ranges` を `FnOnce` にすることで、1 回の描画で範囲をまとめて求めるのが 1 回だけであることを型で縛る。 テストは数える閉包を渡して、`ranges` が 1 回呼ばれたことと、`compute` が呼ばれたフレーズの範囲を記録する
- V3 は今のコードでも成り立つ振る舞い (画面の外のフレーズは今も `continue` してから計算する) を固定する特性テストで、Task 3 の RED は V5 (今の計算のまま release で測ると 4 ms を超える) で確かめる
- V4: vox-render の `target.rs` のテストで、`target_pitch_curve_window` の `values.len()` が範囲のフレーム数に等しいことを確かめる。 作業用の配列は、テストのときだけの `thread_local!` の `MAX_WORK_LEN` (確保した作業用の配列の長さの最大) を `drawn::apply` と `outside_curve` で記録し、その値が窓の長さ以下であることを確かめる

### V5 の計測

- vox-app の `vocal_editor_view.rs` の tests に `#[ignore]` のテスト `v5_curve_cents_of_a_10_minute_song_with_120_edited_phrases` を置き、`cargo test -p vox-app --release -- --ignored v5_curve_cents` で実行する
- 入力: 48000 Hz、hop 240、10 分の `AnalysisFrames` (`frames.len() == 120_000`、全フレーム有声、F0 は 6000 セント + 小さな揺れ、drift は 0)。 `source_frames == 28_800_000` (= 120,000 × 240)
- フレーズ k (k = 0〜119) は音符 2 つ: `[5k, 5k + 2)` 秒と `[5k + 2, 5k + 4)` 秒 (サンプルでは `[240000k, 240000k + 96000)` と `[240000k + 96000, 240000k + 192000)`)。 フレーズの間は 1 秒空くので重ならず、のりしろは 20 ms (960 サンプル) がそのまま付く
- すべての音符の中心音高に手動値 (`center.manual = Some(Cents(6100.0))`、`base` は 6000.0) を持たせ、各フレーズの 1 つ目の音符に描いたカーブを持たせる: 区間 1 つ、点は `(240000k + 24000, +50.0)`・`(240000k + 48000, -50.0)`・`(240000k + 72000, +50.0)` (元音源時刻、相対値のセント)
- 表示は全体 (`first = 0`、`last = 119_999`)
- 予熱 1 回のあと 21 回測り、中央値が 4 ms 以下であることを assert する。 中央値・最大・最小と CPU の名前 (手で調べて書く) を PR に書く
- 判定は中央値 (外れ値の影響を受けにくいため)

### V1・V2 の「この変更の前と同じ」と比べる方法

- 変更の前の `outside_curve`・`drawn::apply` とその補助を、Task 2 の最初に `crates/vox-render/src/reference_curve.rs` (`#[cfg(test)] mod reference_curve;`) へそのまま写し、`reference_pitch_shift_curve_in(phrase, frames, range) -> Vec<f64>` として残す (テストのコード。 本番のコードではない)
- 参照の実装は完全に自己完結させる。 `crate::target` と `crate::drawn` の補助を `use` せず、`Block`・`blocks`・`same_target_values`・`shift`・`lerp`・`frame_index`・`frames_between`・`to_i64`・`Layer`・`Span`・`Blend`・`Window`・`collect_spans`・`add_center_blends`・定数 (`RAMP_MS`・`EDGE_RAMP_MS`) をすべて写す (使ってよいのは `vox_model` の型だけ)。 本番のコードの補助を共有すると、Task 2 で書き換えたときに両側が同じだけ変わり、V1・V2 が退行を検出できない
- V1: `target_pitch_curve_window` の値と、参照の実装の全体の長さの結果から作った目標 (`f0 + shift`) の窓のフレームを、`f64::to_bits` で比べる
- V2: `pitch_shift_curve_in` (核を通る) の結果と参照の実装の結果を、全体の長さで `to_bits` で比べる。 レンダラーはこの関数だけを目標に使うので、カーブが同じならレンダリングの出力も同じ。 既存のレンダラーのテストも期待値を変えずに通す

### 各検証項目を確かめる手段

| ID | 手段 | 期待値 | 置き場所 |
| --- | --- | --- | --- |
| V1 | `cargo test -p vox-render window_matches_the_whole_length_curve` (新規) と `window_matches_the_reference_for_every_range_edge` (新規、掃引) | 下の 6 つの場合と掃引のすべての組で、窓のフレームの値が参照とビット単位で同じ | `target.rs` の tests |
| V2 | `cargo test -p vox-render whole_window_matches_the_reference` (新規) と既存のレンダラーのテスト | ビット単位で同じ、既存は成功 | `target.rs` の tests |
| V3 | `cargo test -p vox-app curve_cents_computes_only_visible_phrases` (新規) | 下の V3 の境界で、計算した範囲の列が literal と一致 | `vocal_editor_view.rs` の tests |
| V4 | `cargo test -p vox-render window_allocates_in_proportion_to_the_range` (新規) | 短いフレーズ (範囲 0.1 秒) と長い曲 (60 秒) で `values.len()` が範囲のフレーム数 (20) と等しく、`MAX_WORK_LEN <= 20`。 範囲が音符より狭いときも同じ | `target.rs` の tests |
| V5 | 上の `#[ignore]` のテスト (release) | 中央値 <= 4 ms | `vocal_editor_view.rs` の tests |
| V6 | `cargo test --workspace` | PM10・E5・cd11・`phrase_render_range_matches_plan_segments` を含め失敗 0 | — |
| V7 | `cargo test -p vox-render phrase_render_ranges_match_plan_segments` (新規) | 下の 5 つの場合で `Render` の列と同じ | `plan.rs` の tests |

V1 の 6 つの場合 (どれも描いたカーブ、区間の端のつなぎ、のりしろの中のつなぎ、有声でないフレームを含むフレーズ): (a) 範囲が音符の全体とのりしろ、(b) 範囲の最初と最後のフレーム (窓の端の 2 フレームを個別に比べる)、(c) 描いた区間の端が範囲の端から 30 ms 以内、(d) 範囲が音源の終わりで切られた、(e) 範囲が音符より狭い (描いた区間の端が範囲の外。 `cursor` で作らず、狭い `range` を関数に直接渡す)、(f) (e) で描いた区間の端の外側に有声のフレームが続く (`ramp` の「区間の外」のループが窓の外の `owner`・`joined` を見る)

V1 の掃引: 描いた区間を 2 つ (近い 2 つで `join` が入る組) 持つ固定のフレーズ 1 つで、`range.start` と `range.end` を次の位置の組で総当たりする: 音符の端と、各区間の最初と最後の点の時刻の前後 ±(30 ms + 3 フレーム) の範囲で、hop の倍数とその ±1 サンプル (`start < end` の組だけ)。 各組で、窓のフレームの値を参照の全体の長さの結果 (同じ `range` を渡したもの) の該当フレームと `to_bits` で比べる

V3 の境界 (表示を `first = 1000`、`last = 1999` とする): 範囲の最後のフレーム (`end_frame - 1`) が 999 のフレーズ (計算しない)、1000 のフレーズ (計算する)、範囲の最初のフレームが 2000 のフレーズ (計算しない)、1999 のフレーズ (計算する)、のりしろだけが表示に入るフレーズ (計算する)

V7 の 5 つの場合: 先頭のフレーズ、末尾のフレーズ、範囲が音源の終わりで切られる、範囲が空になるフレーズがある、手で直した値を持たないフレーズが間にある

## Review Focus

- 核の全体の窓の結果が参照とビット単位で同じであること (浮動小数点の計算の順序を変えない。 窓の位置を足し引きする添字の計算で、時刻 `frame * hop` の `frame` を絶対のフレームのまま使う)
- `ramp` の「区間の外」のループが、窓の外のフレームでも今と同じところで止まる (`owner`・`joined`・有声でない・`w0`/`w1`)
- `owner_of` は `draw` と同じく、重なる区間があれば後の区間を返す。 `joined_at` は `join` の `frames_between == 0` の除外と時刻の条件を同じにする
- `curve_cents` の表示の写し方 (`from - first..to - first` と窓の添字) が今と同じフレームを写す
- `plan_segments` の作り直しで、`Source` と `Render` の列が今と同じ (既存の `plan.rs` のテストを期待値を変えずに通す)
- `reference_curve.rs` は、変更の前の実装を凍結した `#[cfg(test)]` の比較対象で、workflow-2 の「本番コード」に当たらない。 本番のコードとのロジックの重複は、退行を検出するための意図した重複である (本番の補助を共有すると両側が同じだけ変わり、比較の意味がなくなる)

---

### Task 1: 範囲をまとめて求める `phrase_render_ranges`

**Files:**
- Modify: `crates/vox-render/src/plan.rs`、`crates/vox-render/src/lib.rs`、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Produces: `pub fn phrase_render_ranges(phrases: &[Arc<Phrase>], source_frames: FrameCount, sample_rate: u32) -> Vec<(usize, SourceRange)>` (vox-render と、vox-core の公開し直し)

- [ ] **Step 1: V7 のテスト `phrase_render_ranges_match_plan_segments` を書く** (5 つの場合。 `plan_segments` の `Render` の `(Arc::as_ptr(phrase) が phrases[index] と同じ, range)` の列と、`phrase_render_ranges` の `(index, range)` の列が同じ。 期待する範囲も literal で書く)
- [ ] **Step 2: RED** — Run: `cargo test -p vox-render phrase_render_ranges` / Expected: コンパイルが失敗 (関数がない)。 空の `Vec` を返すスタブで assert の失敗も確かめる
- [ ] **Step 3: `render_ranges` を足し、`plan_segments` と `phrase_render_ranges` をそれで作る** (`### 範囲をまとめて求める方法` のとおり。 `debug_assert!` は `plan_segments` に残す)
- [ ] **Step 4: GREEN** — Run: `cargo test -p vox-render` / Expected: 失敗 0 (既存の `plan.rs` のテストを含む)
- [ ] **Step 5: Commit** — `perf: plan_segments と範囲の計算を共有する phrase_render_ranges を足す`

### Task 2: 窓で計算する目標のカーブ

**Files:**
- Create: `crates/vox-render/src/reference_curve.rs` (`#[cfg(test)]`)
- Modify: `crates/vox-render/src/target.rs`、`crates/vox-render/src/drawn.rs`、`crates/vox-render/src/lib.rs`、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Produces: `pub struct FrameWindow<T> { pub first: usize, pub values: Vec<T> }`、`pub fn target_pitch_curve_window(phrase: &Phrase, frames: &AnalysisFrames, range: SourceRange) -> FrameWindow<Option<Cents>>` (vox-render と vox-core の公開し直し)

- [ ] **Step 1: 参照の実装を写す** — 変更の前の `outside_curve`・`drawn::apply` とその補助を `reference_curve.rs` に写し、`reference_pitch_shift_curve_in` として `#[cfg(test)]` で置く。 これだけで `cargo test -p vox-render` が通ることを確かめてコミットする (`test: 目標のピッチカーブの変更の前の実装を参照としてテストに残す`)
- [ ] **Step 2: V1・V2・V4 のテストを書く** (`### 各検証項目を確かめる手段` の表と 6 つの場合)
- [ ] **Step 3: RED** — Run: `cargo test -p vox-render window` / Expected: コンパイルが失敗。 全体の長さを計算して切り出すだけのスタブで V4 が FAIL することを確かめる
- [ ] **Step 4: 核 `pitch_shift_curve_window` を作り、今の公開の関数をそれで作り直し、`target_pitch_curve_window` を足す** (`### 範囲の長さで計算する関数…` と `### 範囲が音符より狭いとき…` のとおり。 `MAX_WORK_LEN` は `#[cfg(test)]` だけ)
- [ ] **Step 5: GREEN** — Run: `cargo test -p vox-render` と `cargo test -p vox-core` / Expected: 失敗 0
- [ ] **Step 6: Commit** — `perf: 目標のピッチカーブをレンダリングの範囲の長さの窓で計算できるようにする`

### Task 3: 表示を見えるフレーズの窓の計算にする

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs`

**Interfaces:**
- Consumes: Task 1 の `phrase_render_ranges`、Task 2 の `target_pitch_curve_window`・`FrameWindow` (どちらも `vox_core` から)

- [ ] **Step 1: V3 のテスト `curve_cents_computes_only_visible_phrases` と、V5 の `#[ignore]` のテストを書く** (`### V3・V4・V7 を確かめる手段` と `### V5 の計測` のとおり。 V3 の期待する範囲の列は literal)
- [ ] **Step 2: RED** — Run: `cargo test -p vox-app curve_cents_computes_only_visible_phrases` / Expected: コンパイルが失敗 (`curve_cents_with` がない)。 次に、今の計算のまま `curve_cents` を測る形で V5 のテストを書き、Run: `cargo test -p vox-app --release -- --ignored v5_curve_cents` / Expected: FAIL (中央値が 4 ms を超える)。 測った中央値を完了報告に書く。 V3 は特性テストで、今の計算でも成功する (成功することを確かめる)
- [ ] **Step 3: `curve_cents_with` を作り、`curve_cents` は `phrase_render_ranges` を 1 回呼び、表示に入るフレーズだけ `target_pitch_curve_window` で計算して写す**。 doc コメントを新しい計算に合わせる
- [ ] **Step 4: GREEN** — Run: `cargo test -p vox-app` / Expected: 失敗 0 (PM10・E5・cd11 を含む)。 Run: `cargo test -p vox-app --release -- --ignored v5_curve_cents` / Expected: PASS。 中央値・最大・最小を完了報告に書く
- [ ] **Step 5: Commit** — `perf: ピッチカーブの表示で見えるフレーズだけを範囲の長さで計算する`
