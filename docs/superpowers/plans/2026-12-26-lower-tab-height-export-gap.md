# 下段のタブの行を高くし、書き出しの画面のボタンの上を空ける Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 下段のタブの見出しを右ペインと同じ 28 px にし、書き出しの画面のボタンの上を 24 px 空ける (Issue #419、f190)。

**Architecture:** 見出しの高さ (28 px) を下段と右ペインで共有し、下段の行の高さは「つかむ場所 + 見出し」で決める。 書き出しの画面は、ボタンの行の直前に、文の有無によらず 20 px を足す。

**Tech Stack:** Rust、egui / eframe 0.38.0、egui_kittest 0.38.0 (どれも今の版のまま)

**Spec:** `docs/superpowers/specs/2026-12-26-f190-lower-tab-height-export-gap.md` (feature doc)、`docs/superpowers/specs/2026-12-26-lower-tab-height-export-gap-design.md` (design doc。 寸法の正本)

## Global Constraints

- 下段の行 34 px = つかむ場所 6 px + 見出し 28 px (重ねずに縦に並べる)。 右ペインの行と見出しは 28 px のまま。
- 書き出しの画面のボタンの行の上は、文の有無と量によらず 24 px (部品の間の 4 px + 足す 20 px)。 ディザの説明と欄の間は 4 px のまま。
- `HANDLE_HEIGHT`、`MIN_PANE_HEIGHT` (120 px)、上段と下段の比、`theme::DIALOG_BUTTON_GAP`、右ペイン、ほかの別ウィンドウ、文言、部品の並び順、下線・余白・角・色・文字の大きさを変えない。
- `docs/spec.md`、`docs/glossary.md`、過去の design doc / feature doc、`Cargo.toml`、`Cargo.lock` を変えない。
- 画面の条件は、ウィンドウ 1280x720 (論理ピクセル)、表示倍率 1.0・1.25・1.5。
- テストの期待値は literal で書き、本番コードの定数や関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる。
- 既存のテストは、feature doc の `### 以前の検証項目の読み替え` のほかは確かめる内容を変えない。 アサーションの削除、`#[ignore]`、許す誤差の拡大で通さない。
- 識別子は英語、コメントと文書は日本語。 コミットは `<種別>: <要約> (#419)`。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 行の高さの定数 | `lower_pane.rs` の `TAB_ROW_HEIGHT` をなくし、`pub const TAB_HEADING_HEIGHT: f32 = 28.0` (見出しの高さ。 右ペインでは行の高さでもある) と `const LOWER_TAB_ROW_HEIGHT: f32 = HANDLE_HEIGHT + TAB_HEADING_HEIGHT` に分ける。 `side_pane.rs` は `TAB_HEADING_HEIGHT` を使う |
| 自動合わせ | `app.rs` は実際の配置と同じ `LowerRects::new` を使っているので、コードは変えない。 `pitch_centering.rs` の P3・P5・P7・P8 が T5 を確かめる |
| 書き出しの間の場所 | `show_rows` の `notices(ui, view);` と `ui.horizontal` の間に `ui.add_space(BUTTON_ROW_GAP)`。 `BUTTON_ROW_GAP` は `export_window.rs` の非公開の定数 (20.0) |
| ウィンドウの高さの実測 | 3 つの表示倍率で、欄が最も高いときのウィンドウの矩形を測って報告する。 `r13_the_export_window_with_the_tallest_notices_fits_the_screen` が落ちるときだけ、`NOTICES_MAX_HEIGHT` を収まる最大の整数まで下げる |
| 高さの literal のテスト | 全体の高さを確かめるもの (行の高さ、音符の領域) は新しい値にする。 場面の高さは 6 px 高くして、中身の高さと位置の literal を保つ (`SCENE_LOWER_HEIGHT` 352.5 → 358.5、`manual_line.rs` 231.25 → 237.25) |
| 名前とコメント | `p4_tab_row_is_28_px_high_at_the_top_of_the_lower_pane` → `p4_tab_row_is_34_px_high_at_the_top_of_the_lower_pane`、`r3_the_tabs_and_the_underline_are_unchanged` → `r3_the_tab_headings_are_28_px_high_and_keep_their_look`。 28 px を下段の行の高さとして書いたコメントを直す。 テストを落とさないコメントも `rg "28 px|352\.5"` で探す |

実装タスクは 1 件とする。 2 つの変更はどちらも小さく、同じレビューで見られるためである。 コミットは変更ごとに分ける。

## Review Focus

- 下段が行の高さに満たない小さなウィンドウ。 期待: 行を下段の下端で切り、中身の高さは 0 で、落ちない (Step 1)。
- つかむ場所のすぐ下 (見出しの上端) を押す。 期待: タブが切り替わり、高さは変わらない (Step 2)。
- 書き出しの画面を開いている間に解析が終わり、勧めの文が消える。 期待: ボタンの上の間は 24 px のまま、ウィンドウの高さだけが変わる (Step 5)。
- 理由が多く、欄がスクロールする。 期待: 間は欄の下端から 24 px で、ボタンは画面の中 (Step 5・6)。

---

### Task 1: 下段の見出しと、書き出しの画面の間

**Files:**
- Modify: `crates/vox-app/src/lower_pane.rs`、`crates/vox-app/src/side_pane.rs`、`crates/vox-app/src/export_window.rs`、`docs/design-system.md`、`docs/tech-spec.md`
- Test: `lower_pane.rs` と `side_pane.rs` の単体テスト、`app_tests/{panes,fonts_layout,rhea_unchanged,layout_and_hints,vocal_editor,manual_line,loudness_graph,pitch_centering,export,rhea_layout}.rs`

**Interfaces:**
- Produces: `lower_pane::TAB_HEADING_HEIGHT: f32`。 ほかの公開の型と関数は変えない。

- [ ] **Step 1: 領域の分け方の単体テストを書く (T1・T2・T4)。** `lower_rects_split_the_content_into_notes_and_graph` の表を次に替え、`tabs` と `tab_buttons` の高さの列を足す。

```rust
// (下段の高さ, 欄の高さ, 行, 見出し, 音符の領域, 欄)。 行は 34 px (つかむ場所 6 px + 見出し 28 px)
(358.5, 57.0, 34.0, 28.0, 267.5, 57.0),
(358.5, 0.0, 34.0, 28.0, 324.5, 0.0),
(120.0, 57.0, 34.0, 28.0, 29.0, 57.0),
(92.0, 57.0, 34.0, 28.0, 1.0, 57.0),
(91.0, 57.0, 34.0, 28.0, 0.0, 57.0),
(90.0, 57.0, 34.0, 28.0, 0.0, 56.0),
(35.0, 57.0, 34.0, 28.0, 0.0, 1.0),
(34.0, 57.0, 34.0, 28.0, 0.0, 0.0),
(33.0, 57.0, 33.0, 27.0, 0.0, 0.0),
(6.0, 57.0, 6.0, 0.0, 0.0, 0.0),
(0.0, 57.0, 0.0, 0.0, 0.0, 0.0),
```

  見出しの上端がつかむ場所の下端 (`handle_rect(lower).bottom()`) と等しいことも、同じテストで確かめる。 `side_pane.rs` には `the_row_and_the_headings_are_28_px_and_the_content_starts_below` を足し、右ペイン (上端 100、高さ 500) で `tabs` 28 px、`tab_buttons` 28 px、`content.top()` 128 を確かめる (すでに動くので変異で確かめる)。
- [ ] **Step 2: 画面のテストを直し、足す (T1〜T4)。**
  - `rhea_unchanged.rs` の下段の見出しの高さを 28.0 にし、名前を替える。 下段の見出しの上端が `lower_handle` の下端と等しいことを足す。 文字の縦の中央、下線、余白、角、色の確認は残す
  - `panes.rs` の行の高さ 2 か所を 34.0、`fonts_layout.rs` の下段を 34.0 (右ペインは 28.0 のまま)、`layout_and_hints.rs` の音符の領域を 332.0 にする
  - つかむ場所の境界: 変更の前に、つかむ場所の下端ちょうど (下段の上端から 6 px) と、そのすぐ外 (6.5 px) を押して 5 px 上へ動かしたときの結果を測る。 `panes.rs` に `p4_the_border_can_be_grabbed_down_to_its_bottom_edge` を足し、変更の前と同じ結果と、すぐ外のクリックでタブが切り替わることを literal で確かめる
  - 下段が最小の 120 px のとき、音符の領域 29 px、声の大きさの欄 57 px。 「ミキサー」の中身の上端が下段の上端から 34 px
- [ ] **Step 3: RED を確かめる。** `cargo test -p vox-app lower_rects` と、Step 2 のテストがアサーションで落ちること。
- [ ] **Step 4: 定数を分けて実装し、場面の高さを直す。** `SCENE_LOWER_HEIGHT` を 358.5、`manual_line.rs` の 2 か所を 237.25 にし、位置の literal は変えない。 上段が最小の 120 px に当たって高さが届かないときは、ウィンドウの高さを増やす (アサーションは緩めない)。 `docs/design-system.md` の `### タブ` を、下段の行 34 px (境界をつかむ 6 px + 見出し 28 px)、右ペインの行 28 px、見出しの部品の高さ 28 px に直す。 全テストを通し、コミット `feat: 下段のタブの見出しを右ペインと同じ高さにする (#419)`。
- [ ] **Step 5: 書き出しの間のテストを書く (T6)。** `rhea_layout.rs` に `t6_the_buttons_of_the_export_window_are_24_px_below_whatever_is_above` を足し、3 つの表示倍率で次を確かめる (許す誤差は同ファイルの `TOLERANCE`。 画素への丸めで足りなければ 1 px まで)。
  - 文なし: ディザの説明の下端からボタンの上端まで 24 px
  - 勧めだけ 1 行、理由だけ 1 行、両方 1 行ずつ: 説明の下端から最初の文の上端まで 4 px、最後の文の下端からボタンの上端まで 24 px
  - 欄の最大の高さの境: 文の行数を変えて、中身の高さが 140 px と等しい (等しくできなければ、すぐ下の) 場合と、超えてスクロールする場合。 スクロールする場合は、説明の下端からボタンの上端まで 168 px (4 + 140 + 24)
  - 開いたまま文を出し、消す: 3 つの状態のどれでも間は 24 px で、消した後のウィンドウの高さは最初と同じ

  `export.rs` の `many_missing_tracks_keep_the_buttons_on_the_screen` の範囲を、168 px の前後 1 px に替える。
- [ ] **Step 6: RED を確かめ、`BUTTON_ROW_GAP` を足して GREEN にする。** 欄が最も高いときのウィンドウの矩形を 3 つの表示倍率で測り、報告に書く (T7)。
- [ ] **Step 7: `docs/tech-spec.md` の「設定画面」の項目に、ボタンの行の上を文の有無によらず 24 px 空けることを足す。** 全検査を通し、コミット `feat: 書き出しの画面のボタンの上を 1 行分空ける (#419)`。
