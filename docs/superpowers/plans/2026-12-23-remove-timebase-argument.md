# 音符の時刻を作る関数から時刻の基準の引数をなくす 実装計画 (Issue #293 / f163)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符の時刻を `src` だけから求める形にし、0 でない開始位置補正を渡す誤りを書けなくする。

**Architecture:** `base_timing` を、元音源の位置をそのまま出力時刻にする関数にする。 サンプルレートだけを使う関数は、時刻の基準の代わりにサンプルレートを受け取る。 ユーザーから見える動作は変わらない。

**Tech Stack:** 変更なし

**Spec:** [f163](../specs/2026-12-22-f163-remove-timebase-argument.md)、[ADR 0040](../../adr/0040-note-timing-without-offset-and-schema-v7.md)

## Global Constraints

- `base_timing`・`notes_from_output`・`split_note`・`merge_notes`・`merged_note` から時刻の基準の引数をなくす。 代わりにサンプルレートを受け取らせない
- 音符の開始位置と長さの値を変えない。 元音源の位置が `i64` に収まらないときは、表せる最大の値に飽和させる
- 分割と結合は、トラックの音源が登録簿になければ、今と同じく何もしない
- 既存のテストは、引数の渡し方だけを直し、期待値を変えない。 消すのは仕様が挙げた 2 つだけとする
- `TrackTimebase` そのもの、ADR 0017・ADR 0040 の本文、画面・再生・保存形式を変えない

## Review Focus

1. トラックの音源が登録簿にない: 分割・結合・カーブの描画のどれも、何も変えない (Task 1 のテスト)
2. 元音源の位置が `i64` の最大値の前後: panic せず、最大値までそのまま、超えたら最大値 (Task 1 のテスト)

## 実装計画で決めること への答え

| 項目 | 答え |
| --- | --- |
| `merge_analysis` と `draw_note_curve` が受け取る型 | サンプルレート (`sample_rate: u32`)。 補正を渡せなくなるので、補正の値で結果が変わらないことが型で保証される |
| 補正の値を使わないことの示し方 | 型で保証されるので、コメントもテストも足さない。 `j11_next_note_id_keeps_the_current_value_when_there_are_no_new_notes` は、期待値を変えず、サンプルレート 48000 を渡す形で残す |
| 登録簿を確かめる書き方 | `track_timebase` を `track_sample_rate(doc, registry, id) -> Option<u32>` に置き換える。 `draw_note_curve` は値を使い、分割と結合は `track_sample_rate(...)?;` で有無だけを確かめる。 分割と結合の所に、音源がなければ何もしないためであることをコメントに書く |
| `ApplyAnalysis` のコメント | 補正 0 の時間の基準を作る行とコメントを消し、サンプルレートをそのまま渡す |
| 一部を消すテストの名前 | 変えない (`j14_a_start_that_does_not_fit_in_i64_saturates_to_the_largest_track_frame`)。 残る中身と合っている |
| ほかのテストの名前 | `sm1_split_and_merge_make_the_timing_with_the_offset_zero_timebase` は、時間の基準がなくなるので `sm1_split_and_merge_timing_ignores_the_track_offset` に改める。 中身は変えない |

---

### Task 1: 引数をなくす

**Files:** Modify `crates/vox-core/src/analysis_result.rs`、`crates/vox-core/src/note_edit.rs`、`crates/vox-core/src/command.rs`、`crates/vox-core/src/dev/shift_vocal.rs`、`docs/tech-spec.md`

**Interfaces (変更後):**

- `base_timing(src: SourceRange) -> OutputSpan`
- `notes_from_output(notes: &[AnalyzedNote], first_id: NoteId) -> Vec<Note>`
- `merge_analysis(current: Option<&VocalAnalysis>, new_notes: &[AnalyzedNote], frames: AnalysisHash, sample_rate: u32) -> MergedAnalysis`
- `split_note(analysis: &VocalAnalysis, note: NoteId, at: SourceFrame) -> Option<VocalAnalysis>`
- `merge_notes(analysis: &VocalAnalysis, notes: &HashSet<NoteId>) -> Option<VocalAnalysis>`
- `draw_note_curve(analysis: &VocalAnalysis, note: NoteId, points: &[(SourceFrame, Cents)], sample_rate: u32) -> Option<VocalAnalysis>`

**手順:**

- [ ] **先に足すテスト** (今のコードでも通る。 動作を変えないことの見張りにする)
  - **B4**: 音源が登録簿にないトラックで、`SplitNote`・`MergeNotes`・`DrawNoteCurve` が `None`。 同じドキュメントで、音源が登録簿にあれば `Some`。 登録簿を確かめる行を消すと失敗することを、写しで確かめる
  - **B2**: 解析の反映 (`ApplyAnalysis`) でできる音符の開始位置と長さが、トラックの開始位置補正が 0、1000、−500 のどれでも、`src` の始まりと長さに一致する。 分割と結合は既存の `sm1_...` が確かめている
- [ ] **B3**: `j14_a_start_...` に、`src.start` が `i64::MAX` ちょうどと、その 1 つ先の場合を足す (どちらも `TrackFrame(i64::MAX)`)。 補正を足してあふれる後半を消す
- [ ] `j14_notes_shift_by_a_nonzero_offset` を消し、上のシグネチャに変える。 使わなくなった import と、テストの補助の `timebase()` を消す
- [ ] **B6**: `base_timing` の doc コメントに、`TrackTimebase` を使わない理由を書く。 ADR 0017 は時刻の変換を `TrackTimebase` に集めると定めているが、音符の時刻は ADR 0040 により開始位置補正を含まず、元音源の位置と同じ値だからである。 `notes_from_output`・`merge_analysis` などの説明の「`timebase` で出力時刻にした」も直す
- [ ] **B6**: `docs/tech-spec.md` の、「再解析・分割・結合が作る音符は、開始位置補正を 0 とした時間の基準で時刻を作る」と、「`base_timing` が `src` から、開始位置補正を 0 として求める」の 2 か所を、`src` だけから求める (開始位置は `src` の始まり、長さは `src` の長さ) 形に直す。 ADR へのリンクは残す
- [ ] **B1・B5**: 差分を見て、5 つの関数にどちらの引数もないこと、仕様が挙げた 2 つのほかに、消したテストも期待値の変更もないことを確かめる
- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-core` を通す
- [ ] コミット: `refactor: 音符の時刻を作る関数から時刻の基準の引数をなくす (#293)`
