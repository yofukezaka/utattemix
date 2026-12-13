# f064: 解析の失敗の文を原因ごとに分け、ステータス表示を常に出す 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 解析の失敗の「エラー」ウィンドウの文を、原因 (`SourceUnreadable`・`UnsupportedSampleRate`・`Internal`) ごとの 3 つにする。 ステータス表示の表示・非表示の切り替えをなくし、常に描く。

**Architecture:** vox-core に原因の型 `AnalysisFailure` を加え、解析のジョブの本体が PCM → サンプルレート → プールの順に確かめて最初に当たった原因で失敗する。 `SessionEvent::AnalysisFailed` が原因を運び、vox-app の `messages.rs` が原因で文を選ぶ。 vox-app からステータス表示の `PanelToggle` をなくし、保存では `view.panels.status` に常に `true` を書く。 vox-io と vox-model は変えない。

**Tech Stack:** Rust (edition 2024)、egui/eframe、egui_kittest

**Spec:** [docs/superpowers/specs/2026-12-12-f064-analysis-failure-message-and-status-always-shown.md](../specs/2026-12-12-f064-analysis-failure-message-and-status-always-shown.md) (Issue #120)

## Global Constraints

- 3 つの文は feature doc の `### 失敗の文` の表のとおり 1 文字も変えない。 `<N>` は桁区切りのない 10 進の整数、括弧は全角の `（` `）`
- 判定の順は PCM の有無 → サンプルレートの範囲 (8000〜384000 Hz、両端を含む) → プールの有無。 本体の panic・スレッドを作れない・ピッチマークの計算の途中の失敗は `Internal`
- 失敗したときにドキュメントを変えない、今の版にそのトラックがないときは知らせない、キャンセルでは知らせない (f032 のまま)
- ステータス表示の行の中身と並びは変えない
- vox-io・vox-model・保存形式の版を変えない。 `PanelVisibility::status` と `ViewSettings::default` を変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる。 `sleep` しない
- `## 以前の feature からの意図した変更` の表にないテストの期待値 (literal) を変えない (AS1)。 表にないテストが失敗したら、書き換えずに作業を止めて報告する
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| `AnalysisFailure` の置き場所とトレイト、`AnalyzeOutput::Failed` の形 | `crates/vox-core/src/analyze_job.rs` に `pub enum AnalysisFailure { SourceUnreadable, UnsupportedSampleRate { sample_rate: u32 }, Internal }` を置き、`#[derive(Debug, Clone, Copy, PartialEq, Eq)]`。 `lib.rs` から `pub use`。 `AnalyzeOutput::Failed(AnalysisFailure)`。 `SessionEvent::AnalysisFailed { track_name: String, failure: AnalysisFailure }`。 `Session::analysis_failed` は原因を受け取る |
| `analysis_failed_message` の引数 | `pub fn analysis_failed_message(track_name: &str, failure: AnalysisFailure) -> String` |
| キャンセルの確認の位置 | 3 つの確認 (PCM → サンプルレート → プール) のすべての後に置く (今の「PCM とプールの確認の後にキャンセルを確かめる」順を保つ)。 始める前に原因で失敗するジョブは、キャンセルされていても今と同じく失敗を返す。 「キャンセルでは知らせない」は、確認を通ったジョブのキャンセルについての今の決まりで、変えない |
| ジョブの失敗のログ | 変えない (`JobOutcome::Failed("AnalysisFailed")` のまま)。 ログの文字列を確かめる既存のテストの literal を変えないため。 原因は `SessionEvent` で運ぶ |
| `status_toggle` をなくした後の扱い | `App` から `status_toggle` のフィールドをなくす。 `PanelToggle` の型と `view_menu_items` は変えない (「パネル」に渡す配列が 2 つになる)。 `Layout::status` は `Option<Rect>` のまま残し、毎フレーム `Some` になる (テストの `layout().status` の参照を変えずに済む) |
| 表のほかに改めるテスト | 次の 2 つを表に加える: (1) vox-core の `pitch_marks_tests.rs:1667` 付近の `matches!(event, SessionEvent::AnalysisFailed { .. })` (パターンの `..` のため期待値は変わらない。 原因が `Internal` であることを確かめる assert を足すのは任意)、(2) `app_tests/menu.rs:994〜1016・1058` の、ステータス表示を隠す・`status_shown` を使う部分 (M6 の一部。 表の M6 と同じ扱い)。 実装者は `toggle_panel("ステータス表示")`・`layout().status.is_none()`・`AnalysisFailed {` を grep し、ほかにあれば止めて報告する |
| 各検証項目の手段と置き場所 | AF1・AF2 は vox-core の `analysis_job_tests.rs`。 AF3 は vox-app の `messages.rs` の `mod tests` と `app_tests/analysis.rs`。 ST1〜ST4 は vox-app の `app_tests/` (ST1・ST2 は `app_tests.rs` か `menu.rs`、ST3・ST4 は `project.rs`)。 AS1 は `cargo test --workspace`。 AS2 は Task 3 の `git diff` |

## 以前の feature からの意図した変更

feature doc の表 (Issue の `### 以前の feature からの意図した変更`) の 7 件に、上の「表のほかに改めるテスト」の 2 件を加える。

| テスト | 変える形 |
| --- | --- |
| vox-app `messages.rs` の j5、`app_tests/analysis.rs` の j5、`app_tests/guide.rs` の J12 の失敗の後 | `Internal` の文に改める |
| vox-core `analysis_job_tests.rs` の J5 の 2 件 | PCM もプールも渡さないテストは `SourceUnreadable`、panic のテストは `Internal` を期待する |
| `app_tests.rs` の `u4_the_status_panel_can_be_hidden` | 削って ST1 に置き換える |
| `app_tests/menu.rs` の `m2_view_menu_items`、`m6_panel_items_toggle_panels` (と同じファイルの 994〜1058 行付近の、ステータス表示を隠す部分と `status_shown`)、`app_tests/toolbar.rs` の `b9_view_menu_has_no_toolbar_or_transport_items`、`menu.rs` の `toggle_panel` の説明 | 「ステータス表示」を除く (Issue の表のとおり) |
| `app_tests/audio.rs` の u7 | 「ステータス表示」の切り替えを「トラック一覧」か「右ペイン」の切り替えに替える |
| `app_tests/project.rs` の s42 | 準備の「ステータス表示を非表示」を削る |
| vox-core `pitch_marks_tests.rs` の 1667 行付近 | パターンは `{ .. }` のまま (変わらない)。 原因を確かめる assert を足すなら `Internal` |

---

### Task 1: vox-core — 原因の型とジョブの判定の順

**Files:**
- Modify: `crates/vox-core/src/analyze_job.rs`、`crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`
- Modify: `crates/vox-core/src/analysis_job_tests.rs` (AF1・AF2、意図した変更)、`crates/vox-core/src/pitch_marks_tests.rs` (必要なら)
- Modify: `crates/vox-app/src/app/project_flow.rs` と `crates/vox-app/src/messages.rs` は、コンパイルを通す最小の変更だけ (`AnalysisFailed { track_name, .. }` で受けて今の文を出す)。 文の変更は Task 2

**テスト:**
- [ ] `af1_failure_causes_follow_the_check_order`: ジョブを直接作り、表の組み合わせで原因を確かめる。 PCM なし × (プールあり/なし) × (サンプルレート 44100 / 7999 / 384001) → `SourceUnreadable`。 PCM あり × (プールあり/なし) × (7999 / 384001) → `UnsupportedSampleRate { sample_rate: 7999 }` / `{ sample_rate: 384001 }`。 PCM あり × 範囲の内 (8000 / 384000) × プールなし → `Internal` (範囲の外の失敗にならない)。 どの失敗でもドキュメントと履歴が変わらない
- [ ] `af1_a_panic_in_the_body_is_internal`
- [ ] `af2_failing_to_spawn_the_job_thread_is_internal` (f016 のスレッドの作成の失敗を差し込む)
- [ ] J5 の 2 件を表のとおり改める

- [ ] RED → 実装 → GREEN → `cargo test --workspace` (表にないテストが失敗しない) → clippy → コミット `feat: 解析の失敗に原因を持たせる (#120)`

---

### Task 2: vox-app — 失敗の文、ステータス表示を常に出す、「パネル」の項目

**Files:**
- Modify: `crates/vox-app/src/messages.rs`、`crates/vox-app/src/app/project_flow.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/menu.rs`
- Modify: テスト (`messages.rs` の `mod tests`、`app_tests.rs`、`app_tests/analysis.rs`、`app_tests/guide.rs`、`app_tests/menu.rs`、`app_tests/toolbar.rs`、`app_tests/audio.rs`、`app_tests/project.rs`)

**作るもの:** `analysis_failed_message(track_name, failure)` が 3 つの文を返す。 `status_toggle` をなくし、ステータス表示を毎フレーム描く。 「パネル」の子を「トラック一覧」「右ペイン」の 2 つにする。 開く・復旧・新規で `panels.status` を画面に使わない。 保存と自動保存で `panels.status` に `true` を書く。

**テスト:**
- [ ] `af3_each_cause_has_its_sentence` (`messages.rs`): トラック名 `vocal` で 3 つの文を literal で。 `UnsupportedSampleRate { sample_rate: 7999 }` → `…サンプルレート（7999 Hz）には…`、`{ sample_rate: 384001 }` → `（384001 Hz）` (桁区切りなし)。 `UnsupportedSampleRate` の文に `解析し直す` が含まれない
- [ ] `af3_a_failed_analysis_shows_the_internal_sentence` (`app_tests/analysis.rs`。 panic を差し込む)
- [ ] `st1_the_status_bar_is_drawn_in_every_state`: 起動直後 (トラックなし)、読み込み後、ジョブ中 (ジョブの行と「キャンセル」があり押せる)、ジョブの後で `layout().status.is_some()`
- [ ] `st2_the_panel_submenu_has_only_track_list_and_side_pane`: 2 項目がこの順、有効でチェック付き、押すと隠す・出す。 「ステータス表示」がない
- [ ] `st3_opening_or_recovering_with_status_false_still_draws_the_status_bar`: `false` を開く、`true` を開く、`false` の自動保存から復旧する、その後「新規プロジェクト」
- [ ] `st4_saving_writes_status_true`: `false` のプロジェクトを開いて保存 → `view.panels.status` が `true`、`track_list`・`inspector` はそのときの表示のとおり。 自動保存で書いた値も `true`
- [ ] 意図した変更の表のテストを改める

- [ ] RED → 実装 → GREEN → `cargo test --workspace` → clippy → コミット `feat: 解析の失敗の文を原因ごとに分け、ステータス表示を常に出す (#120)`

---

### Task 3: 文書 (spec.md、用語集)

**Files:**
- Modify: `docs/spec.md` (`## 画面` の「パネルの表示切替とサイズ変更ができる。」と `## エラー`)
- Modify: `docs/glossary.md` (「解析の失敗の通知」の行と、「解析の失敗の原因」(`AnalysisFailure`) の行)

**書くこと:** feature doc の `### 文書` のとおり。 tech-spec と ADR は変えない。

- [ ] `git diff origin/main --stat -- docs` で、変えたのが spec.md と glossary.md (と、この計画) だけであることを確かめる (AS2)
- [ ] コミット `docs: 解析の失敗の原因とステータス表示を spec と用語集に書く (#120)`

---

### 最後の確認 (オーケストレーター)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`
