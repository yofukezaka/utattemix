# 時間ルーラーの時刻の位置 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 時間ルーラーの時刻の文字だけを、上に 1 px、右に 1 px 動かす。

**Architecture:** `timeline.rs` の `paint` が時刻の文字を置く位置だけを変える。 切り抜き、縦線、小節番号は変えない。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f208](../specs/2026-12-28-f208-ruler-time-position.md)、[design doc](../specs/2026-12-28-track-row-and-slider-snap-design.md) の `### 時間ルーラー`、[Issue #455](https://github.com/yofukezaka/utattemix/issues/455)

## Global Constraints

- 時刻の文字は縦線の 4 px 右から始め、行の箱の上端は時間ルーラーの上端の 1 px 上
- 縦線の位置と長さ、小節番号の位置 (縦線の 3 px 右、上の段の下端の 1 px 下) と省き方、目盛りの間隔、文字の大きさ (11 px) と色、時間ルーラーの高さ (30 px)、上の段 (14 px)、2 つの段のクリックとドラッグの範囲は変えない
- 表示倍率 100・125・150% で、時刻の数字の形は上の段に収まり、切れない。 時刻の行の箱は小節番号の行の箱に重ならない (接するのはよい)
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## Review Focus

1. 直さなくても通るテストが、時刻を見なくなる (`loop_range.rs`、`selection_band.rs`): 時刻と小節番号を別々に集め、どちらも空でないことを確かめる
2. 0 秒の時刻が、レーンの左端やほかの部品と重ならず、左端で切れない: 既存の配置の確認 (`fonts_layout.rs`) で見る

---

### Task 1: 時刻の位置と文書

**Files:**
- Modify: `crates/vox-app/src/timeline.rs` (1270〜1290 行。 位置とコメント)、`docs/tech-spec.md` 787 行
- Test: `crates/vox-app/src/app_tests/` の `bar_lines.rs` (385〜430 行)、`fonts_layout.rs` (`q2_…`)、`loop_range.rs` (276〜280 行)、`selection_band.rs` (902〜905 行)

**Interfaces:** 変えない。

- [ ] **Step 1: テストを直して失敗を確かめる**
  - `bar_lines.rs`: 時刻の x は 4、104、204、…、904 px。 行の箱の上端は `ruler.top() - 1.0`。 時刻を集める `times` と `format_of` は、文を置く位置が時間ルーラーの矩形の中という条件をやめ、時間ルーラーを上へ 1 px 広げた矩形 (literal) で絞る。 小節番号の期待値 (3、203、403、603、803 px、下の段の上端から 1 px 下) と縦線の期待値は変えない
  - `fonts_layout.rs` の `q2_…`: 行の箱の集め方を同じ矩形にする。 数字の形の確認 (`glyph_rects`) と、重ならない確認は変えない。 時刻の文字の切り抜きで数字の形が切れていないことが今の確認に含まれるかを確かめ、含まれなければ、切り抜きの矩形の上端より数字の形の上端が下にあることを足す
  - `loop_range.rs` と `selection_band.rs`: 時刻 (`:` を含む文) と小節番号 (数字だけの文) を別々に集め、それぞれが帯より後、再生位置の線より前に描かれることを確かめる。 今の描画の順で通るので、変異 (時刻を帯の前か再生位置の後に描く) で落ちることを確かめて戻す
- [ ] **Step 2: `paint` の時刻の位置を `Pos2::new(x + 4.0, rects.ruler.top() - 1.0)` にし、コメントを直す**
- [ ] **Step 3: `docs/tech-spec.md` 787 行を直す** — 時刻は縦線の 4 px 右から、行の箱の上端を段の上端の 1 px 上に合わせる。 「段の下端を最大 1 px 超える」は、1 px 上げた後の事実 (11 px の文字の行の箱は 15 px までなので、段の下端を超えない) に合わせる。 小節番号は縦線の 3 px 右のままなので、同じ x の時刻と 1 px ずれることを書く。 `docs/spec.md` 234 行の付近は、食い違いがなければ直さない
- [ ] **Step 4: 検査とコミット** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る。 `feat: 時間ルーラーの時刻を上に 1 px、右に 1 px 動かす (f208)`

R1 は `bar_lines.rs`、R2 は `fonts_layout.rs`、R3 は `bar_lines.rs` の変えない期待値と既存の全テスト、R4 は Step 3 が確かめる。
