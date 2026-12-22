# 先送りしたコメントと文書の指摘の修正 実装計画 (Issue #291 / f161)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** コードと食い違うコメントと文書を 3 か所直し、読む人が誤解しないようにする。

**Architecture:** コメントと文書だけを変える。 実行されるコードとテストは変えない。

**Tech Stack:** なし (文書だけ)

**Spec:** [f161](../specs/2026-12-22-f161-comment-and-doc-fixes.md)、[design doc](../specs/2026-12-22-phase3-followups-design.md)

## Global Constraints

- この計画を除いた差分は、下の 3 か所だけとする。 実行されるコードを変えない
- ADR 0040 の決定の中身を変えない
- `zoomed_columns_one_pixel` と `quietest_region` の動作を変えない
- それぞれのファイルの、今の文体 (句点の後の空白、括弧の全角・半角) に合わせる

## Review Focus

動作を変えないので、入力についての項目はない。 確かめるのは、書いた文が、コードのすべての場合で正しいことである。

---

### Task 1: 3 か所の修正

**Files:** Modify `crates/vox-app/src/timeline.rs` (`zoomed_columns_one_pixel` の doc コメント)、`docs/adr/0040-note-timing-without-offset-and-schema-v7.md` (9 行目)、`docs/tech-spec.md` (`params` の説明)

- [ ] **C1**: 「列は 3 つ以内で隣り合うので、`fill_empty_columns` は要らない (列 0 は、見えているサンプルがあれば必ず値を持つ)。」を、次の内容に直す
  - 列 0 は、見えているサンプルがあれば値を持つ。 ただし、`last_x` が負の列に入るときは、列 0 に置く値を列 −1 にまとめるので、値を持たない
  - そのときも `fill_empty_columns` は要らない。 音源が表示の中で終わっていて列 1 がなく、残るのが列 −1 だけになるためである。 この理由が正しいことを、呼び出し元の `samples`・`blocks`・`last_x` の求め方を読んで確かめる。 正しくなければ、書かずに質問する
- [ ] **C2**: 「足した値で持っていた ([docs/tech-spec.md](../tech-spec.md))。」からリンクと括弧を外し、「足した値で持っていた。」とする。 ADR 0017 へのリンクは残す
- [ ] **C3**: `params` の説明の、既定値の文の前に「静かさの幅が負か NaN のときは 0 とみなす」を足す。 `quietest_region` と `invalid_quiet_range_is_treated_as_zero` の動作に合わせる。 幅 0 は、そのまま 0 として使う
- [ ] **C4**: `git diff` で、変わったのが 3 か所のコメントと文書だけであることを確かめる。 `cargo fmt --all -- --check`、`cargo clippy -p vox-app --all-targets -- -D warnings`、`pwsh scripts/check-adr.ps1` を通す
- [ ] コミット: `docs: コードと食い違うコメントと文書を直す (#291)`
