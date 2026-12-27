# テストの音符を基本の音符との差分で書く Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** クレートごとに基本の音符を 1 つにし、テストの補助は差分だけを書く。 作られる音符の値は変えない (Issue #431、f197)。

**Architecture:** 識別子と範囲を引数に取り、`Note` の全項目を並べる関数を、vox-render、vox-core、vox-app に 1 つずつ置く。 vox-model と vox-io は、今ある `note1` を基本の音符とする。 各ファイルの補助は、名前と引数を残して、中身を構造体の更新記法 (`..base`) の差分にする。

**Tech Stack:** Rust 1.100.1 (依存ライブラリは増やさない)

**Spec:** `docs/superpowers/specs/2026-12-27-duplicate-code-cleanup-design.md` (design doc)、`docs/superpowers/specs/2026-12-27-f197-base-note-in-tests.md` (feature doc。 検証項目 N1〜N6)

## Global Constraints

- 変えるのはテストのコードだけ (`#[cfg(test)]` のモジュールと、その宣言)。 本番コード、`Cargo.toml`、`.github/workflows/` を変えない。 本番の `Note` に `Default` などを足さない。
- 既存のテストを消さず、名前、期待値、確かめる内容を変えない。 各ファイルの補助の名前と引数を残し、呼び出し側を変えない。 例外は、`note_targets_tests.rs` の `note` を `pitch_correction_tests.rs` の `note` にまとめることだけ。
- 補助が作る音符は、全項目が置き換えの前と同じ値にする。 基本の音符と違う値は、必ず差分に書く。
- 基本の音符は全項目を値で書き、本番の組み立ての関数を使わない。 手で直した値、自動の値、描いたカーブを持たず、無音でもない。
- feature doc の `### 置き換えない箇所` と `## 範囲外` に触らない。
- 差分にして使われなくなった小さな補助 (`layered`、`unit_layer`、`layer`、`layered_cents` など) と `use` は消す。 まだ使われているものは残す。
- 識別子は英語、コメントは日本語。 コミットは `test: <要約> (#431)`。 コミットの前に `cargo fmt --all` と `cargo clippy --workspace --all-targets -- -D warnings` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 基本の音符の名前、ファイル、値 | 次の表 |
| 差分の書き方の小さな補助 | 基本の音符が識別子と範囲を引数に取るので、別の補助は置かない。 差分は `Note { center: Layered { base: Cents(x), ..base.center }, ..base }` の形で書く |
| N2 の確かめ方 | 置き換えの間だけ、前の補助を `old_` の名前で残し、前と後の音符を比べるテストを置く (Step 2)。 コミットの前に消し、結果を報告と PR に書く |
| まとめた `note` を置く場所 | `pitch_correction_tests.rs` の今の `note` を使う (すでにほかの 4 つのテストのファイルが、このモジュールの補助を使っている) |
| カバレッジのコマンドと、テストのコードを除く方法 | f195、f196 と同じ。 オーケストレーターが行う |

| クレート | 基本の音符 | 値 |
| --- | --- | --- |
| vox-model | `analysis.rs` の `fixtures::note1` (今のまま) | 今のまま |
| vox-io | `project_tests.rs` の `note1` (今のまま) | 今のまま |
| vox-render | `test_fixture.rs` の `note(start, end)` (今のまま) | 識別子 1、中心 6000、信頼度 1.0、タグなし。 `src` と `timing.base` は `start..end` |
| vox-core | `test_support.rs` に新しく置く `pub(crate) fn base_note(id: u64, start: u64, end: u64) -> Note` | 識別子 `id`、中心 6000、信頼度 1.0、タグなし。 `src` と `timing.base` は `start..end` |
| vox-app | 新しい `test_notes.rs` (`main.rs` に `#[cfg(test)] mod test_notes;`) の `pub(crate) fn base_note(id: u64, start: u64, len: u64) -> Note` | 識別子 `id`、中心 6000、信頼度 1.0、タグなし。 `src` と `timing.base` は `start` から `len` フレーム |

検証項目の確かめ方: N1・N5・N6 は差分と `pitch_correction_held:` の検索、N2 は Step 2、N3 と N4 はオーケストレーターの全体の実行 (`#[ignore]` のうち、置き換えた補助を使う vox-core と vox-app の計測のテストを、release で実行する)。

着手時の洗い直しで、feature doc の `### 置き換える箇所` の表にない写しは見つからなかった。

## Review Focus

- 中心音高、信頼度、タグの差分を書き忘れる。 テストは成功しても、確かめる内容が弱くなる。 期待: 前の補助との比較で見つかる。
- 出力の開始位置が負の音符 (vox-app の `vocal_editor.rs` の `note` に負の `start` を渡す)。 期待: `src` の始まりは 0、`timing.base` の始まりは負のまま。
- 識別子で変わる補助 (`growth_note` のタグ、`beat_target_tests.rs` の `start + 1`、`short_note` の `index + 1`)。 期待: 変わる前と後の両方で同じ値。

---

### Task 1: 基本の音符と、差分への置き換え

**Files:**
- Create: `crates/vox-app/src/test_notes.rs`
- Modify: `crates/vox-app/src/main.rs` (`#[cfg(test)] mod test_notes;`)、`crates/vox-core/src/test_support.rs` (`base_note`)
- Modify: feature doc の `### 置き換える箇所` の表の全ファイル

**Interfaces (Produces):** 上の表の `base_note` 2 つ。 基本の音符と違う値は次のとおり (書いていない項目は基本の音符と同じ)。

| 箇所 | 違う値 |
| --- | --- |
| vox-model `pitch_target.rs` の `note` | 基本は `note1`。 `src`、`timing.base`、中心 `base`、信頼度 1.0、タグなし |
| vox-render `cache.rs`・`target.rs` の `note` | なし (`test_fixture::note` を呼ぶ) |
| vox-render `plan.rs` の `note` | 中心 6900 |
| vox-core `test_support.rs` の `example_note1` | 中心 6900、信頼度 0.75、タグ `Vibrato` |
| `analysis_result.rs` の `plain_note` | 信頼度 0.75 |
| `beat_target_tests.rs` の `note` | 識別子 `start + 1`、中心 6900、信頼度 0.75 |
| `command.rs` の `pm_note` | 中心 `base`、信頼度 0.75 |
| `dev/shift_timing.rs` の `hand_note` | なし |
| `history_growth.rs` の `growth_note` | 中心 `growth_base_center(id)`、信頼度 0.9、3 の倍数の識別子だけタグ `Vibrato` |
| `history_index_tests.rs` の `note` | 中心 `center`、信頼度 0.5 |
| `note_edit.rs` のテストの `note` | 信頼度 0.5 |
| `pitch_correction_tests.rs` の `note_at` | 中心 `base`、信頼度 0.75 |
| `note_targets_tests.rs` の `note` | 消して、`pitch_correction_tests::note` を使う |
| `render_jobs.rs` のテストの `note` | 識別子 1、中心 5700 |
| `render_playback_tests.rs` の `note` | 中心 `PITCH` |
| `segment_planner.rs` の `timed_phrase` の中 | 中心 5700、`timing.manual` |
| `timing_plan_tests.rs` の `note` | `gain_db.base` が 1.0 (ほかの補助は 0.0)、`timing.manual` |
| vox-app `app_tests/vocal_editor.rs` の `note` | 中心 `center`、信頼度、`timing.base.start` (負もある。 `src` の始まりは `start.max(0)`) |
| `auto_correction.rs` の `short_note` | 識別子 `index + 1` |
| `correction_result.rs`・`guide.rs` の `note` | 中心 `base` と `auto`、信頼度 0.75 |
| `selection.rs` の `note` | なし |
| `timeline_tests.rs` の `timed_note`、`track_time.rs` の `note` | `timing.manual` |
| `vocal_editor_view.rs` の `note_at` | 中心 `center` |

- [ ] **Step 1: 基本の音符を置き、表の補助を差分にする**。 前の補助は、テストのモジュールの中に `old_<名前>` として残す (`note_targets_tests.rs` の `note` も)
- [ ] **Step 2: 前と後を比べる一時のテストを、置き換えた補助ごとに置く**

```rust
// どの組も、assert_eq!(new, old) と assert_eq!(format!("{new:?}"), format!("{old:?}")) の両方で比べる (0.0 と -0.0 も区別する)
// 引数は、その補助の実際の呼び出しで使う範囲から 3 組以上。 次を必ず含める
//   Option の引数: None と Some の両方 (correction_result・guide の auto、timing_plan_tests・timeline_tests・track_time の manual)
//   growth_note: 識別子 2・3・4 (タグなし・あり・なし)
//   vocal_editor の note: start が -4800・0・4800
//   timed_phrase: shift が負・0・正
```

- [ ] **Step 3: 一時のテストが通ることを確かめ、比べる仕組みが働くことも確かめる**。 3 つのクレートの基本の音符の信頼度を 1 つずつ変えて、差分に信頼度を書いていない補助の比較が落ちることを見て戻す。 両方の出力を報告に貼る
- [ ] **Step 4: `old_` の補助と一時のテストをすべて消す**。 `git grep -n 'old_' -- crates` で、この作業で足したものが残っていないことを確かめる
- [ ] **Step 5: 使われなくなった小さな補助と `use` を消し、`git grep -n 'pitch_correction_held:' -- crates` で、全項目を並べるテストのコードが、基本の音符と `### 置き換えない箇所` だけになったことを確かめる** (N6)
- [ ] **Step 6: `cargo test --workspace` を通してコミットする** (`test: テストの音符を基本の音符との差分で書く (#431)`)
