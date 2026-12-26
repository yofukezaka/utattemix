# 「解析」と「補正」のメニュー、「テンポと拍子…」 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「補正」メニューを「解析」と「補正」に分け、「解析」の「テンポと拍子…」から「テンポと拍子」の画面を開けるようにする (Issue #421、f191)。

**Architecture:** `app/menu.rs` に「解析」の組み立て (`analysis_menu`) と操作の型 (`AnalysisAction`) を加え、「補正」からサブメニューと、まだない機能の項目を消す。 `TempoWindow` に、開くだけの `open` を加える。 案内の文と文書を、新しいメニューの場所に合わせる。

**Tech Stack:** Rust、egui / eframe、egui_kittest (どれも今の版のまま)

**Spec:** `docs/superpowers/specs/2026-12-26-f191-analysis-correction-menus.md` (feature doc。 検証項目 A1〜A14 と、直す箇所の表)、`docs/superpowers/specs/2026-12-26-analysis-correction-menus-design.md` (design doc。 項目・条件・文面の正本)

## Global Constraints

- メニューバーは `ファイル` `編集` `トラック` `解析` `補正` `再生` `表示` `設定` `ヘルプ` の順。
- 「解析」は `テンポと拍子…` / 区切り線 / `テンポとキーを解析し直す` / `歌い出しの位置を解析し直す` / `音符を解析し直す`。 「補正」は `ボーカルを自動補正` / `手で直した音符も補正する…` / 区切り線 / `補正を取り消す`。 どちらもサブメニューを持たない。
- 各項目の動作と選べる条件は、今の子の項目と同じにする。 条件を満たさない項目は、消さずに無効で出す。 `テンポと拍子…` はいつでも選べる。
- 閉じる途中 (`closing`) は、解析し直す 3 つと「補正」の 3 つを実行しない。 `テンポと拍子…` には当てない。
- 案内の文は、案内の部分だけを `「解析」→「音符を解析し直す」`、`「解析」→「テンポとキーを解析し直す」`、`「解析」→「歌い出しの位置を解析し直す」` に替える。 ほかの部分は空白も含めて変えない (書き出しの失敗の文の、句点の後の半角の空白を残す)。
- ツールバーの BPM と拍子のボタン、`ToolbarCommand::ToggleTempoWindow`、「テンポと拍子」の画面の中身と開く位置の決まり、ガイド、「詳細」、ほかのメニューの項目を変えない。
- 過去の design doc / feature doc / `docs/thoughts/`、ADR、`CHANGELOG.md`、`packaging/readme.txt`、`Cargo.toml`、`Cargo.lock` を変えない。
- テストの期待値は literal で書き、本番コードの定数や関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる。
- 既存のテストは、feature doc の `### 以前の検証項目の読み替え` のほかは確かめる内容を変えない。 アサーションの削除、`#[ignore]` で通さない (なくなった項目だけを確かめるアサーションは、読み替えの表のとおり「項目がないこと」に替える)。
- 識別子は英語、コメントと文書は日本語。 コミットは `<種別>: <要約> (#421)`。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 「解析」の操作の型 | `CorrectionAction` から分け、`AnalysisAction { ReanalyzeTempoAndKey, ReanalyzeVocalPosition(TrackId), ReanalyzeNotes(TrackId) }` を置く。 `CorrectionAction` は `ApplyAll`・`ClearAll`・`OverwriteManual` だけになる。 `MenuOutcome` に `analysis_action: Option<AnalysisAction>` と `open_tempo_window: bool` を加える (後者は `open_audio_settings` などと同じ持ち方で、`closing` を見ない) |
| `TempoWindow` を開く関数 | `pub fn open(&mut self, ctx: &egui::Context)`。 `ExportWindow::open` と同じ形にする。 識別子は非公開の `fn window_id() -> egui::Id` (`egui::Id::unique("tempo_window")`) で、`show` の `Window` にも `.id(window_id())` で渡す |
| `menu_items::submenu` | 消す。 `rhea_menus.rs` の `menu_screen` は `submenu_entries(ui, "More", &[SubmenuEntry::Item("Child", true)])` に替える |
| テストの補助関数 | `open_reanalyze` → `open_analysis_menu` (開いているメニューを閉じてから「解析」を開く)、`reanalyze_children` → `analysis_items`。 `open_correction_submenu`・`submenu_child`・`APPLY_PARENT`・`CLEAR_PARENT`・`APPLY_ALL` をなくし、`correction_child_enabled(parent, child)` → `correction_item_enabled(item)`、`choose_correction_child(parent, child)` → `choose_correction_item(item)` にする。 項目の名前の定数は `APPLY_ITEM = "ボーカルを自動補正"` と、今ある `CLEAR` を使う |
| `補正を取り消す` の探し方 | メニューの項目は、ポップアップの中だけを探す `Fixture::menu_item` で、①-3 のボタンは今の `press_step`・`step_button_enabled` で探す |
| サブメニューの親の見た目のテスト | `r7_a_submenu_item_stays_pressed_while_the_pointer_is_on_it` から「補正」の場面だけを外す。 残る 3 つの場面が `submenu_entries` と、`app/menu.rs` の 2 か所を通る |
| コメント | 旧い名前 (`解析し直す → 音符`、`全体を補正` など) を指すコメントを新しい項目名に直す。 `rg "解析し直す|全体を補正|もっと補正|8 つのメニュー" crates` で探す。 「解析し直した」結果を説明する一般の文と、ガイドの ② `もっと補正` は変えない |
| `docs/spec.md` の節 | 43 行の下に、「解析」と「補正」の並び・動作・条件を子の箇条で書く。 535〜540 行は、解析し直す 3 項目の対象と結果の説明を残し、並びは画面構成の箇条を指す |
| `docs/design-system.md` 183 行 | `選べない項目は、消さずに無効で出す。「解析」と「補正」のメニューには、まだない機能の項目を置かない。` |
| 具体値と置き場所 | Step 1〜6 のとおり |

実装タスクは 1 件とする。 メニュー、案内の文、文書は同じ項目名を指し、別々には正しいと判断できないためである。

## Review Focus

- `テンポと拍子…` を、BPM の欄に打ちかけたまま選ぶ。 期待: 入力が確定し、画面は開いたまま (Step 2)。
- 画面を動かした後や、ほかのウィンドウの後ろに隠れた後に選ぶ。 期待: 位置は変わらず、前に出る (Step 2)。
- トラックもテンポもない起動直後や、再生中に選ぶ。 期待: いつもの位置に開く (Step 2)。
- 「解析」の項目を選んだフレームに終了の処理が始まっている。 期待: ジョブを始めない (Step 3)。
- 「補正」の `補正を取り消す` が、①-3 と違う条件で有効になる。 期待: 値も記録もなければどちらも無効 (Step 4)。

---

### Task 1: 「解析」と「補正」のメニュー、案内の文、文書

**Files:**
- Modify: `crates/vox-app/src/app/menu.rs`、`crates/vox-app/src/tempo_window.rs`、`crates/vox-app/src/menu_items.rs`、`crates/vox-app/src/messages.rs`、`crates/vox-app/src/export_messages.rs`、コメントだけ: `app.rs`・`auto_correction.rs`・`vocal_editor.rs`
- Test: `crates/vox-app/src/app_tests/` の `menu.rs`・`tempo_window.rs`・`analysis.rs`・`karaoke_analysis.rs`・`vocal_alignment.rs`・`auto_correction.rs`・`timing_correction.rs`・`guide.rs`・`export.rs`・`fonts_layout.rs`・`rhea_menus.rs`、`messages.rs` と `export_messages.rs` の中のテスト
- Docs: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/design-system.md`、`README.md`

**Interfaces:**
- Produces: `TempoWindow::open(&mut self, ctx: &egui::Context)`、`AnalysisAction`、`VoxApp::analysis_menu(&self, ui: &mut egui::Ui, outcome: &mut MenuOutcome)`、`VoxApp::run_menu_analysis_for_test(&mut self, ctx: &egui::Context, action: AnalysisAction, closing: bool)` (`#[cfg(test)]`。 `run_menu_correction_for_test` と同じ形。 テストから型を使えるように可見性を合わせる)

- [ ] **Step 1: メニューの並びのテスト (A1〜A3)**

`app_tests/menu.rs` を変える。

- `m1_eight_menus_in_order` → `m1_nine_menus_in_order`。 Global Constraints の 9 つを期待する。 ほかの、メニューを全部開く一覧 (`menu.rs` の M8、`fonts_layout.rs`、`rhea_menus.rs` の見出しの高さ) にも `"解析"` を加える
- 新しい `m2_analysis_menu_items`: `popup_labels()` が `["テンポと拍子…", "テンポとキーを解析し直す", "歌い出しの位置を解析し直す", "音符を解析し直す"]`、`popup_separators()` が `[("テンポと拍子…", "テンポとキーを解析し直す")]`、トラックがないとき `popup_disabled_labels()` が後ろの 3 つ。 どの項目にポインターを重ねても `menu_count()` が増えない
- `m2_correction_menu_items`: `popup_labels()` が `["ボーカルを自動補正", "手で直した音符も補正する…", "補正を取り消す"]`、`popup_separators()` が `[("手で直した音符も補正する…", "補正を取り消す")]`、トラックがないとき 3 つとも無効。 同じく、重ねてもサブメニューが開かない
- `DISABLED_ITEMS` から「補正」の 3 つを外し、件数を 5 にする

- [ ] **Step 2: 「テンポと拍子…」のテスト (A4〜A6)**

`app_tests/tempo_window.rs` に `// ---- f191: メニューから開く ----` の節を作る。

- `a4_the_menu_opens_the_same_window_at_the_same_place`: 場面ごとに、同じ場面を 2 つ作り、片方は BPM のボタン、片方はメニューで開いて、`tempo_window_rect()` が等しいこと。 場面は、起動直後 (トラックもテンポもない)、カラオケだけ (テンポなし)、カラオケと 120 BPM、の 3 つ。 メニューで開いた後、BPM と拍子のボタンの `toggled()` が `Some(Toggled::True)`
- `a4_the_menu_opens_the_window_while_playing`: 再生中 (`choose_menu_item_stepping` を使う) に開き、再生が続く
- `a5_the_menu_keeps_an_open_window_and_brings_it_to_the_front`: 開いた画面を題のドラッグで動かしてから、`ヘルプ` > `ライセンス表記` を開いて `top_layer_id()` が変わったことを確かめ、メニューで選ぶと、`Role::Window` で題が `テンポと拍子` のノードが 1 つ、矩形が動かした後と同じ、`top_layer_id()` が元に戻る (先例は `export.rs` の `v1_the_menu_opens_one_window_and_brings_it_to_the_front`)。 すでに前にあるときに選んでも、開いたままで矩形が変わらない
- `a5_the_menu_commits_a_typed_bpm`: 120 BPM で開き、欄に `90` を打って確定せずにメニューで選ぶと、画面は開いたままで `bpms()` が `[90.0]`
- `a6_a_window_opened_from_the_menu_closes_from_each_control`: メニューで開き、`120 BPM`、`4/4`、`Close window` のそれぞれで閉じる。 閉じた後に `120 BPM` で開き、もう一度押すと閉じる

- [ ] **Step 3: 解析し直す 3 つのテスト (A7、A11)**

- `analysis.rs`・`karaoke_analysis.rs`・`vocal_alignment.rs` の経路を「解析」の 1 段にし、名前を新しい項目名にする。 `analysis_items` は 3 つの項目の (名前, 有効か) を `["テンポとキーを解析し直す", "歌い出しの位置を解析し直す", "音符を解析し直す"]` の順で返す。 確かめる条件は変えない
- A7 の境界 (対象の有無、参照切れ、ジョブの動作中と終わった後、ボーカルの解析済みと未解析) のうち、今のテストにないものがあれば足す。 どのテストがどの境界を確かめるかを報告に書く
- 新しい `a11_closing_does_not_start_a_reanalysis`: 3 つの操作がどれも始められる場面 (解析済みのボーカルと、判定済みのカラオケ) で、`run_menu_analysis_for_test(.., true)` では `session().jobs()` が空のまま、`false` ではその操作のジョブが動く。 3 つの操作それぞれで確かめる

- [ ] **Step 4: 「補正」の 3 つのテスト (A8〜A11)**

- `auto_correction.rs` の GC10、`timing_correction.rs` の Z2・Z8 など、`guide.rs` 1888 行を、`correction_item_enabled`・`choose_correction_item` に替える。 有効・無効、補正の値、履歴、結果の行の期待値は変えない
- `gc10_undo_submenu_auto_correction_clears` は、ほかの 3 つの子が無効であることの代わりに、「補正」の中に `もっと補正`・`声の大きさ`・`バランスと音圧` の項目がないことを確かめる。 `gc10_menu_clear_matches_the_step_3_button` と同じ内容になる部分は 1 つにまとめてよい (無効 → 有効 → 無効の移り変わりは残す)
- `z8_the_three_clear_controls_*` は、取り消しの経路が ①-3 とメニューの 2 つになる。 名前を `z8_the_two_clear_controls_*` にする
- A8 の「補正できる音符が 0 個と 1 個」、A9 の「値が 0 個と 1 個、記録がある場合とない場合」を、メニューの項目と ①-3 のボタンの両方で確かめるテストがなければ足す
- `overwrite_manual.rs` と `gc10_closing_does_not_run_menu_corrections` は変えずに通る

- [ ] **Step 5: 案内の文のテスト (A12)**

`messages.rs`・`export_messages.rs`・`app_tests/` の期待値を、Global Constraints の案内に替える。 サンプルレートの文に `解析し直す` が入らないことを確かめる今のアサーションは残す。

- [ ] **Step 6: RED を確かめる**

先に、コンパイルを通すスタブ (何もしない `TempoWindow::open`、`run_menu_analysis_for_test`、`AnalysisAction`) を置く。
Run: `cargo test -p vox-app m1_ m2_ -- ` のように、テスト名で絞って実行する (`cargo test` の絞り込みは 1 回に 1 つの語なので、語ごとに分ける)。
Expected: 新しい並び、開き方、文のテストがアサーションで FAILED。 A11 の `true` の側はスタブでも通るので、実装後に `closing` の filter を外す変異で落ちることを確かめる。

- [ ] **Step 7: 実装**

- `TempoWindow::open` と `window_id`
- `menu.rs`: `menu_bar` の「トラック」と「補正」の間に「解析」を加える。 `analysis_menu` は、`テンポと拍子…` を `outcome.open_tempo_window` に、ほかを `outcome.analysis_action` に入れる。 `run_menu_outcome` は、`open_license_window` の次で `self.tempo_window.open(env.ctx)` を呼び、補正の直前で `analysis_action.filter(|_| !closing)` を実行する。 `correction_menu` は 3 つの `menu_items::item` と区切り線 1 本にする
- `menu_items::submenu` を消す
- `messages.rs` の 6 つと `export_messages.rs` の 1 つの案内
- コメント (上の表)

- [ ] **Step 8: GREEN と全体の検査**

Run: `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: 警告なし、`FAILED` なし。

- [ ] **Step 9: コードをコミットする**

`feat: 「解析」と「補正」のメニューを分け、「テンポと拍子…」を加える (#421)`

- [ ] **Step 10: 文書 (A13)**

feature doc の `### 文書` の表のとおりに直す。 加えて次を守る。

- `docs/spec.md` 206 行は、開き方に `「解析」メニューの「テンポと拍子…」` を加え、開いているときに選ぶと、閉じずに前に出すことを書く。 閉じ方は変えない
- `docs/tech-spec.md` 817 行は、「解析」メニュー (`AnalysisAction`、`open_tempo_window`、有効の条件、`closing` の filter) と「補正」メニュー (`CorrectionAction` の 3 つ) に分ける。 871 行に `TempoWindow::open` を加える
- `docs/glossary.md` に `AnalysisAction` と `TempoWindow::open` を反映する。 `CorrectionAction::ReanalyzeTempoAndKey` は `AnalysisAction::ReanalyzeTempoAndKey` にする
- `docs/spec.md` の 38・571・620・680 行と、解析し直した結果を説明する一般の文は変えない
- 新しい項目名の書き方は、文中では `「解析」>「音符を解析し直す」`、「エラー」の文と `docs/design-system.md` 244 行では `「解析」→「音符を解析し直す」`

Run: `rg -n "「補正」(→|>)「解析し直す」|解析し直す →|「解析し直す」|全体を補正|「補正を取り消す」>|8つ" docs/spec.md docs/tech-spec.md docs/glossary.md docs/design-system.md README.md`
Expected: 旧いメニューの場所を指す行が 0 件。 残った行があれば、変えない理由を報告に書く。

- [ ] **Step 11: 文書をコミットする**

`docs: 仕様書と README を「解析」と「補正」のメニューに合わせる (#421)`
