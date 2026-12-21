# 冗長な .max(1) と重複したチェックを消す 実装計画 (Issue #208 / f098)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dev::shift_vocal` の冗長な `.max(1)` 2 か所、`select_zoomed_source` と `select_level` で重複した確認、`fill_empty_columns` の doc コメントの食い違いを直す。 どの入力でも結果は変えない。

**Architecture:** `peaks.rs` に private の補助の関数を 2 つ出し、確認を 1 か所にまとめる。 1 タスクで行う。

**Tech Stack:** Rust

**Spec:** [docs/superpowers/specs/2026-12-20-f098-redundant-code-removal.md](../specs/2026-12-20-f098-redundant-code-removal.md) (design doc: [2026-12-20-deferred-review-minors-design.md](../specs/2026-12-20-deferred-review-minors-design.md))

## Global Constraints

- どの入力でも、`render`・`MemorySource::frames`・`select_level`・`select_zoomed_source`・`fill_empty_columns` の結果と panic の条件を変えない
- `select_level` と `select_zoomed_source` の名前・引数・戻り値の意味を変えない (公開の関数)
- 既存のテスト (`crates/vox-core/src/dev/shift_vocal.rs` のテスト、`crates/vox-core/tests/shift_vocal.rs`、`crates/vox-core/src/peaks_tests.rs`、`crates/vox-app/src/timeline_tests.rs`、`crates/vox-app/src/timeline.rs` のテスト) の期待値 (literal) を変えない
- `fill_empty_columns` の処理は変えない (コメントだけ)。 波形の描画で読む量 (f099) には手を入れない

## 実装計画で決めること への答え (行番号は de8e268 の時点)

- **重複をなくす形:** `crates/vox-core/src/peaks.rs` に private の関数を 2 つ足す
  - `fn samples_per_pixel(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> Option<f64>`: 拡大率が正の有限値で、`max_level >= MIN_LEVEL` のときだけ `Some(sample_rate as f64 / pixels_per_second)` を返す。 「確認」はここだけに書く
  - `fn level_for(samples_per_pixel: f64, max_level: u32) -> PeakSource`: 今の `select_level` の 178 行以降 (s が 256 未満なら `Samples`、そうでなければ段を数えて `Level(k)`) をそのまま移す
  - `select_level` は `samples_per_pixel(..)` が `None` なら `Samples`、`Some(s)` なら `level_for(s, max_level)`。 `select_zoomed_source` は `samples_per_pixel(..)` を 1 回だけ呼び、`None` なら `Samples`、s が 32 以上 256 未満なら `Level(ZOOMED_LEVEL)`、それ以外は `level_for(s, max_level)` (`select_level` を呼ばない)。 これで確認は 1 回の呼び出しで 1 回だけ走り、`max_level` が 8 未満で s が 32 以上 256 未満のときも今と同じ `Samples` になる
  - 割り算の式 (`f64::from(sample_rate) / pixels_per_second`) は今と同じ式にし、浮動小数点数の結果を変えない
- **D2 の確かめ方:** `crates/vox-core/src/peaks_tests.rs` に、変更前の `select_level` と `select_zoomed_source` の本体を写した比べる相手 (`reference_select_level`、`reference_select_zoomed_source`。 doc コメントに「f098 の前の実装を凍結した比べる相手」と書く) を置き、テスト `d2_selection_matches_the_previous_implementation_for_every_input` で、次の組のすべてで戻り値が一致することを確かめる
  - `sample_rate`: 44100、48000、1
  - `pixels_per_second`: 0.0、-1.0、`f64::NAN`、`f64::INFINITY`、`f64::NEG_INFINITY`、`f64::MIN_POSITIVE`、`f64::MAX`、および各 `sample_rate` で s が 31・32 の直下 (`next_down` 相当。 s を 32 にする拡大率の 1 ulp 上の値)・32・33・255・256 の直下・256・257・512・1024・2^20 になる拡大率
  - `max_level`: 0、7、8、9、12、`u32::MAX`
  - 既存の `peaks_tests.rs` (603 行など) はそのまま成功させる
- **D3 の確かめ方:** レビューで確かめる (確認の式が `samples_per_pixel` の 1 か所にしかなく、`select_zoomed_source` が `select_level` を呼ばないこと)。 実装者は完了報告に `git grep -n "is_finite() && pixels_per_second > 0.0" crates/vox-core/src/peaks.rs` の結果 (1 件) を貼る
- **`.max(1)`:** `crates/vox-core/src/dev/shift_vocal.rs` 167 行と 184 行から `.max(1)` を消すだけにする。 179 行の assert と 150〜152 行の SAFETY コメントは残す。 D1 は既存のテスト (`render_panics_when_the_channel_count_is_zero` とチャンネル数 1 のテスト、`crates/vox-core/tests/shift_vocal.rs`) が期待値を変えずに成功することで確かめる。 チャンネル数 1 で `render` を確かめる既存のテストがなければ、1 つ足す
- **`fill_empty_columns` の doc コメントの文面:** `crates/vox-app/src/timeline.rs` 736〜742 行の 2 段落目を、次の趣旨に直す (文の細部は実装者が決める): 「ここでの列 x は、埋める (空いた) 列の番号で、呼び出し側 `waveform_columns_counted` の `x` (縦線の時刻の位置) とは別のもの。 ブロックの 32 サンプルは先頭の列から右へ 1 px 未満しか広がらないので、列 x に写す前の列 (x − 1) の値は、今の描き方の列 (x − 1) と列 x の範囲を合わせた範囲に収まる。 このため埋めても、f085 の ±1 列の包含 (`docs/superpowers/specs/2026-12-17-f085-zoomed-waveform-drawing.md` 45〜46 行) は保たれる。 埋めるのは、次の列のつなぐ値 (列 x の最後のサンプル) を含めるためにも必要」。 「列 x の最後のサンプル」の x が同じ列を指すかを今の処理で確かめ、違えば正しい列の名前に直す
- **D5 の確かめ方:** レビューで、f085 の 45〜46 行の条件と今の処理に照らして文面を確かめる
- **D4:** `cargo test --workspace` 失敗 0

## Review Focus

- `max_level` が 8 未満で s が 32 以上 256 未満: `select_zoomed_source` が `Samples` を返し続ける (D2 の組に含む)
- 拡大率が `f64::MIN_POSITIVE` や `f64::MAX` で s が無限大や 0 に近い: 今と同じ戻り値 (D2 の組に含む)
- 割り算の式を変えたことによる浮動小数点数の差: 境界 (s が 32・256 ちょうどとその隣) で戻り値が変わらない (D2 の組に含む)

---

### Task 1: 冗長なコードを消し、コメントを直す (vox-core、vox-app)

**Files:**
- Modify: `crates/vox-core/src/peaks.rs` (`samples_per_pixel`、`level_for` を足し、`select_level`・`select_zoomed_source` を書き直す)
- Modify: `crates/vox-core/src/peaks_tests.rs` (比べる相手と D2 のテスト)
- Modify: `crates/vox-core/src/dev/shift_vocal.rs` (167・184 行の `.max(1)`)
- Modify: `crates/vox-app/src/timeline.rs` (`fill_empty_columns` の doc コメント)

- [ ] **Step 1: D2 のテストを先に書く** — 比べる相手と `d2_selection_matches_the_previous_implementation_for_every_input` を書き、今の実装で成功することを確かめる (変更の前の基準)
- [ ] **Step 2: 実装する** — 上の「答え」のとおり
- [ ] **Step 3: 成功を確かめる** — `cargo test --workspace` 失敗 0、`cargo clippy --workspace --all-targets -- -D warnings` 警告なし
- [ ] **Step 4: 変異で失敗を確かめて戻す** (コミットしない。 完了報告に出力を貼る) — `select_zoomed_source` から `None` の分岐を外して `max_level` の確認を飛ばす変異 (`max_level` が 8 未満で `Level(5)` を返す) で D2 のテストが失敗すること
- [ ] **Step 5: コミット** — `refactor: 冗長な .max(1) と重複したチェックを消す`
