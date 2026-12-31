# 高さを変えたオリジナルの試聴 (f250) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 試聴のコマンド `shift_vocal` を、お手本の解析の結果でも音を作れるようにし、その音をユーザーが聴いて、比較に使えるかを決められるようにする。

**Architecture:** 解析の選び方を列挙型 `AnalysisChoice` で表し、`analyze_base_with` と `prepare_with` が受け取る。 今の `analyze_base` と `prepare` は、署名も結果も変えず、`AnalysisChoice::Vocal` を渡すだけの入口にする。 コマンドは、末尾の `--analysis <vocal|reference>` で選ぶ。

**Tech Stack:** Rust、vox-analysis (`analyze_vocal`、`analyze_reference_vocal`、`estimate_pitch_marks`)、vox-render (`plan_segments`、`PsolaRenderer`)

**Spec:** [f250](../specs/2026-12-30-f250-key-shift-listening.md)、Issue #514

## Global Constraints

- 歌ってみたボーカルの解析での出力は、変更の前とビット単位で同じ (T3)
- `analyze_base` と `prepare` の署名を変えない。 呼ぶ側 (`shift_timing.rs`、`measure_timing_correction.rs`、`measure_downshift.rs`、`crates/vox-core/tests/`) は変更しない
- お手本の解析の値は「弱」をかけた後の音から、ピッチマークは減らす前の全チャンネルの平均 (`to_mono`) から求める。 アプリの `pitch_mark_job.rs` と同じにする
- 外部クレートを足さない。 曲名、ファイル名、個人のパス、音源を、コミット、Issue、PR に入れない
- テストの期待値は、対象のクレート (vox-core) の関数で計算しない。 vox-analysis を直接呼んだ値か、literal と比べる

## 「実装計画で決めること」への答え

| 項目 | 答え |
| --- | --- |
| 解析を選ぶ引数の形 | 今の 3 つの引数の後ろに、省略できる `--analysis <値>` を足す。 値は `vocal` (省略したときと同じ) と `reference`。 1 回だけ指定できる。 ほかの開発用のコマンドの `--名前 値` にそろえる |
| 切り替えを入れる場所 | `analyze_base` の本体を `analyze_base_with(…, AnalysisChoice)` に移し、その中の解析の呼び出しだけを分ける。 検査、ピッチマーク、フレーズ作りは共通のまま。 `analyze_base` と `prepare` は `Vocal` を渡す入口として残す |
| 分離モデル | 蒸留版 (既定のモデル)。 所見に書く |
| 素材 | #491 の曲 1、曲 2 と、曲 3 のコーラス入りの声。 それぞれカラオケと混ぜて分離した声を使う |
| 合わせる量 (半音) | 曲 1: +3、−2、−4、+6。 曲 2: −3、+2、+4、−6。 曲 3: +2、−3、+4、−5。 ±3 と ±4 の両側、上げと下げの両方が入る |
| T1 の具体値 | 上の 12 通りについての答えと、全体の合否が、ユーザーから届いている |
| T2 の具体値 | 所見のファイルは `docs/thoughts/2026-12-31-f250-key-shift-listening.md` (日付は書いた日にする) |
| T3 の具体値 | Task 1 のテストと、変更の前後のコマンドで作った 3 曲の WAV の SHA-256 の一致 |

## Review Focus

- お手本の解析は、サンプルレートの範囲の外で panic する。 `reference` でも、今と同じ文の `Err` で返り、panic しないこと
- モノラルの入力に `reference` を指定しても、音を作れること
- `--analysis` の値がない、知らない値、2 回の指定、知らないオプションは、何も書かずに断ること
- 出力のファイルの安全の規則 (作業ツリーの中には書かない) が、`reference` でも効くこと
- 左右に広がった音があるとき、`reference` でもピッチマークの元が「弱」の後の音に変わっていないこと

---

### Task 1: `shift_vocal` でお手本の解析を選べるようにする

**Files:**
- Modify: `crates/vox-core/src/dev/shift_vocal.rs`
- Modify: `crates/vox-core/examples/shift_vocal.rs` (先頭の使い方の説明)
- Modify: `docs/test-audio.md` (`### お手本の解析の測定のコマンド` の後に節を足す)
- Modify: `docs/glossary.md` (`shift_timing` の行の前に 1 行足す)
- Test: `crates/vox-core/tests/shift_vocal.rs`

**Interfaces (Produces):**

```rust
/// 試聴のコマンドで使う解析の選び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisChoice {
    /// 歌ってみたボーカルの解析 (`analyze_vocal`)。
    Vocal,
    /// お手本の解析 (`analyze_reference_vocal`)。
    Reference,
}

pub(crate) fn analyze_base_with(samples: &[f32], channels: u16, sample_rate: u32, choice: AnalysisChoice) -> Result<BaseAnalysis, String>;
pub fn prepare_with(samples: &[f32], channels: u16, sample_rate: u32, shift_cents: i32, choice: AnalysisChoice) -> Result<Prepared, String>;
// analyze_base と prepare は署名を変えず、Vocal を渡して上を呼ぶ
```

- `analyze_reference_vocal` には、`to_mono` を通さない、チャンネル交互の `samples` を渡す
- 使い方の文 (`USAGE`): `使い方: shift_vocal <ボーカルのファイル> <移調量 (セント)> <出力のファイル> [--analysis <vocal|reference>]`
- 引数の誤り: 4 つ目以降があり、`--analysis <値>` のちょうど 1 組でなければ `USAGE`。 値が 2 つのどちらでもなければ `--analysis は vocal か reference で指定してください: <値>`

- [ ] **Step 1: 失敗するテストを書く** (`crates/vox-core/tests/shift_vocal.rs`。 節の見出しは `// ---- f250 T3 ----`)

信号 `wide_signal()`: 左は `mono_signal()` + w、右は `mono_signal()` − 0.5 × w。 w は `note_sequence` で作る別の高さの音 (振幅 0.3 倍) で、左右に広がった成分とする。 「弱」がかかり (`analyze_reference_vocal_with` の `center.applied` で確かめる)、2 つの解析のフレームの値が違うことを、テストの前提として assert する。 満たさなければ、w の高さと大きさを変えてよい。

| テスト名 | 確かめること |
| --- | --- |
| `f250_vocal_choice_matches_analyze_vocal` | `prepare(…, 200)` と `prepare_with(…, 200, Vocal)` の `frames`・`pitch_marks`・`phrases`・`segments` が等しい。 `frames` は、左右の平均に `analyze_vocal` を直接かけた値と等しく、`frames.method_version()` は `vox_analysis::METHOD_VERSION` と等しい |
| `f250_reference_choice_uses_the_reference_analysis` | `prepare_with(…, 200, Reference)` の `frames` が、チャンネル交互の PCM に `analyze_reference_vocal` を直接かけた値と等しく、`method_version()` が literal の `1_000_001`。 `analyze_vocal` の値とは違う。 音符が 1 つ以上あり、`manual` がすべて `base + 200.0` |
| `f250_reference_pitch_marks_come_from_the_plain_average` | `pitch_marks` が、(L+R)/2 と `Reference` の `frames` を `estimate_pitch_marks` に直接渡した値と等しい |
| `f250_run_with_reference_writes_the_reference_render` | `run` に `--analysis reference` を渡した WAV が、`prepare_with(…, Reference)` の `direct_output` とビット単位で同じで、省略したときの WAV と違う |
| `f250_run_without_the_option_equals_vocal` | 省略したときと `--analysis vocal` の WAV が、ビット単位で同じ |
| `f250_reference_accepts_mono` | モノラルの `mono_signal()` で `Reference` が `Ok` で、`Render` の計画が 1 つ以上ある |
| `f250_reference_rejects_a_sample_rate_outside_the_range` | 7999 と 384,001 は、今と同じ文の `Err`。 8000 と 384,000 は `Ok` |
| `f250_invalid_analysis_arguments_are_rejected` | `--analysis` だけ、`--analysis other`、`--analysis vocal --analysis reference`、`--other vocal`、余分な 1 つ。 それぞれ上の文で断り、出力のファイルがない |
| `f250_reference_output_inside_the_worktree_is_rejected` | `--analysis reference` でも、作業ツリーの中の出力は、今と同じ文で断る |

今あるテストの `USAGE` の定数は、新しい使い方の文に直す。 ほかの今あるテストは変えない。

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-core --test shift_vocal`。 スタブ (`Reference` でも `analyze_vocal` を呼ぶなど) を置いて、新しいテストが assert で失敗することを見る
- [ ] **Step 3: 上の署名で実装する**
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core --test shift_vocal` と `cargo test -p vox-core dev::`、`cargo clippy -p vox-core --all-targets -- -D warnings`、`cargo fmt --all -- --check`
- [ ] **Step 5: 文書を書く** — `docs/test-audio.md` に `### 移調の試聴のコマンド` の節: コマンドの形、引数の意味 (移調量は −1200〜1200 セントの整数)、`--analysis` の表、出力の形式 (入力と同じレート・チャンネル数・長さの 32-bit float の WAV。 移調量 0 は入力とビット単位で同じ)、`reference` のときの値とピッチマークの元の違い、出力は作業ツリーの外のまだないファイルにすること、書き出した音はコミットせず所見だけを `docs/thoughts/` に曲の番号で書くこと。 `docs/glossary.md` に「移調の試聴のコマンド」(`shift_vocal`) の行
- [ ] **Step 6: コミットする** — `feat: 移調の試聴でお手本の解析を選べるようにする (#514)`

### Task 2: 試聴の素材とページを作り、結果を記録する (オーケストレーターが行う。 コードは変えない)

- [ ] 変更の前と後のコマンドで、3 曲の分離した声を移調し、WAV の SHA-256 が一致することを確かめる (T3)
- [ ] 上の表の量で、`--analysis reference` の音を作る。 解析とピッチマークの元の違いは、同じ量の `--analysis vocal` の音と、伏せて聴き比べる
- [ ] 作った音とページは、作業ツリーの外に置く。 ページは、鳴らす範囲と長さ、問い、選んだ結果をそのまま貼れる文で出す
- [ ] ユーザーの答えと合否、数値、使ったモデル、測っていない条件を `docs/thoughts/` に書く (T1、T2)
