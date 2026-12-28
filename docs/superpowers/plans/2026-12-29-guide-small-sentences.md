# ガイドの直し方の文と知らせを小さい文字にする Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ガイドの直し方の文と知らせ 10 種を、`音符数` の文と同じ見た目 (12 px・`WEAK_TEXT`) にそろえる。

**Architecture:** 見た目の差がなくなるので `StatusLine` をなくし、文は `String` で持つ。 文を描く関数は `add_small_sentence` の 1 つにする。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f210](../specs/2026-12-29-f210-guide-small-sentences.md)、[design doc](../specs/2026-12-29-guide-slider-dialog-polish-design.md) の `### ガイドの文の見た目`、[Issue #460](https://github.com/yofukezaka/utattemix/issues/460)

## Global Constraints

- 対象の文は、①-1 の 2 つ、①-2 の 2 つ、①-3 の直し方の文 3 つと知らせ 3 つ。 すべて 12 px (`theme::SMALL_TEXT_SIZE`)・`#9AA1B2` (`theme::WEAK_TEXT`) にする
- 文言、右ペインの幅で折り返して全文を出すこと、文の間の余白、文を出す条件と順、選択できないことは変えない
- `歌い出し` の名前 (14 px・`#E6E8EE`)、ボタン、題、ガイドの ④ とステータス表示の文は変えない。 ①-1 のキーの文の文言は f211 が変えるので、ここでは変えない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- `StatusLine` は残さない。 `KaraokeStep::Result { lines: Vec<String> }`、`AlignmentHead::Status(String)` にする
- `add_wrapped_sentence` と `add_status_line` は消し、`add_small_sentence` に一本化する。 そのコメントに「折り返して全文を出す、選択できない文」であることを移す
- 直すテストと具体値は Task 1 の Step 1 と 2 のとおり

## Review Focus

1. 右ペインが最小の幅のとき、折り返しの行数が変わって下の部品と重なる: G5 のテスト
2. テストの集め方が「14 px の文」で対象の文を選んでいて、空のまま通る: Step 1 で、どのテストも文が 1 つ以上見つかることを確かめる

---

### Task 1: 文の見た目、型の整理、文書

**Files:**
- Modify: `crates/vox-app/src/guide.rs`、`docs/spec.md` (537、550、552、587、591 行)、`docs/design-system.md` (97 行)、`docs/tech-spec.md` (888、889、895 行)、`docs/glossary.md` (320 行)
- Test: `crates/vox-app/src/app_tests/` の `karaoke_analysis.rs`、`vocal_alignment.rs`、`guide_correction_text.rs`、`rhea_layout.rs` と、失敗したほかのテスト

**Interfaces:**
- Produces: `KaraokeStep::Result { lines: Vec<String> }`、`AlignmentHead::Status(String)`、`fn add_small_sentence(ui: &mut egui::Ui, sentence: &str) -> egui::Response` (変えない)

- [ ] **Step 1: 見た目のテストを直して失敗を確かめる** (型は変えずに、期待値だけを先に直す)
  - G1 `karaoke_analysis.rs` 135〜155 行: 直し方の文も含め、すべての文が `(12.0, #9AA1B2)`。 テンポとキーの両方がある・片方だけある (2 通り)・どちらもない、の 4 通りが既存のテストで通ることを確かめ、なければ足す
  - G2 `vocal_alignment.rs` 319〜375 行: `ALIGNMENT_UNREADABLE` と `ALIGNMENT_NOT_FOUND` も `(12.0, #9AA1B2)`。 `歌い出し` の名前は `(14.0, #E6E8EE)` のまま
  - G3 `guide_correction_text.rs`: 直し方の文 3 つを `[SMALL_WEAK]` にし、使わなくなる `BODY` を消す。 知らせ 3 つ (`キーが変わりました。かけ直してください`、`テンポか開始位置が変わりました。かけ直してください`、`解析し直しました。かけ直してください`) も `[SMALL_WEAK]` であることを確かめるテストを足す (すでにあれば直す)
  - G4 は、各テストが文言を literal で探していることで確かめる
- [ ] **Step 2: G5 のテスト** — 右ペインが最小の幅のとき、対象の文が 2 行以上に折り返し、切り詰められず (`galley.elided` が偽)、文の下端が次の部品 (次の文、ボタン、次の手順の題) の上端を超えない。 広い幅で 1 行に入る文 (知らせ `解析し直しました。かけ直してください`) が 1 行になる側も確かめる。 既存の配置のテスト (`rhea_layout.rs`、`auto_correction_layout.rs`、`guide_status.rs`、`fonts_layout.rs`) が同じことを確かめていれば、足りない分だけを足す
- [ ] **Step 3: `guide.rs` を直す** — `StatusLine`、`add_status_line`、`add_wrapped_sentence` を消し、10 種の文をすべて `add_small_sentence` で描く。 関数と型のコメントの「直し方の文の大きさ」の記述も合わせる
- [ ] **Step 4: `StatusLine` を使うテストを直し、`cargo test -p vox-app` で失敗したテストを直す** — 直してよいのは、対象の文が 14 px か `TEXT` の色であることが前提のものだけ。 ほかの理由で落ちたら実装を疑う
- [ ] **Step 5: 文書を直す**
  - `docs/spec.md` 537、550、552、587、591 行: 対象の文の「本文の大きさ」を「小さい文字」にする (556 行の `歌い出し` は変えない)
  - `docs/design-system.md` 97 行: ガイドの小さい文字の文の括弧に、直し方の文と知らせを加える
  - `docs/tech-spec.md` 888、889、895 行と `docs/glossary.md` 320 行: `StatusLine` の記述をなくし、文がどれも小さい文字であることに合わせる
- [ ] **Step 6: 検査とコミット** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る。 `rg -n "StatusLine" crates docs/tech-spec.md docs/glossary.md` が 0 件。 `style: ガイドの直し方の文と知らせを小さい文字にする (f210)`
