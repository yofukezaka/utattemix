# 下段のタブ、右ペインの「ガイド / 詳細」、ガイドの枠 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 中央の領域を上段 (トラック一覧とタイムライン)・下段 (「ボーカル編集」「ミキサー」のタブ)・右ペイン (「ガイド」「詳細」) に組み直し、インスペクターを「詳細」へ移し、「ガイド」に 4 段階の枠を無効の表示で出す。

**Architecture:** `VoxApp::show_central` が求める矩形を、左の列 (上段 + 下段) と右ペインに分ける。 下段の高さは新しいモジュール `lower_pane.rs` の `LowerPaneHeight` が px で持ち、境界のドラッグは `EditTool` の `LowerBorderTool` で扱う。 右ペインの切り替えは `side_pane.rs`、ガイドの枠は `guide.rs` に置く。 タブ・右ペインの表示・開いている段階・下段の高さは `VoxApp` のフィールドで、保存しない。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest 0.38.0

**Spec:** `docs/superpowers/specs/2026-12-11-f022-tabs-side-pane.md` (design doc: `docs/superpowers/specs/2026-12-11-gui-concept-design.md`)

## Global Constraints

- 上段・下段はそれぞれ 120 px 以上。 下段の既定は左の列の高さの半分。 左の列が 240 px 未満なら上段・下段を半分ずつ。 ウィンドウの大きさが変わったら下段の高さ (px) を保ち、制限をかけ直す
- 上段と下段の境界のドラッグは、垂直の距離 4 px でクリックとドラッグを分ける (3 px で離すと変わらない)。 フォーカスを失ったらその時点の高さのまま終える。 履歴に積まない
- 縦スクロール量の制限の「表示の高さ」= 上段のタイムラインの高さ − 時間ルーラー 24 px − 横スクロールバー 16 px
- 下段のタブの見出しは `ボーカル編集`・`ミキサー`、起動時は `ボーカル編集`。 選んでいる見出しに強調の色 (`theme::ACCENT`) の下線
- 「ボーカル編集」の右の領域の x の範囲 = タイムラインの x の範囲 (トラック一覧を隠したら左の列の幅 0)。 時刻と x の変換はタイムラインと同じ `TimeAxis`
- 下段の中身は背景だけ (文字と部品なし)。 下段の上のホイールと押す操作は何もしない (タブの見出しと境界を除く)
- 右ペインの切り替えは `ガイド`・`詳細`、起動時は `ガイド`。 インスペクターは「詳細」のときだけ、中身・文言・操作は Phase 1 のまま。 「詳細」→「ガイド」で入力中の欄を確定する
- 「表示」メニューの `インスペクター` を `右ペイン` に改める (位置は変えない)。 幅は既定 280 px、200〜480 px。 保存形式の `view.panels.inspector`・`view.inspector_width` を使う
- ガイドの見出しは `① 基本補正`・`② もっと補正`・`③ MIX`・`④ 書き出し`、② に `任意`、開いている段階に `▾`、閉じている段階に `▸`。 常に 1 つだけ開き、起動時は ①
- 手順の題 (literal): ① `歌ってみたボーカルを読み込む`・`カラオケ音源を読み込む`・`ボーカルを自動補正`・`気になるところを手で直す` / ② `オリジナル音源を読み込む`・`オリジナル基準で補正` / ③ `声の大きさをそろえる`・`気になるところの音量を手で直す`・`エフェクトをかける`・`バランスと音圧を整える` / ④ `MIX 音源を書き出す`
- 手順はすべて無効の表示 (番号と題だけ)。 説明文・ボタン・スライダー・選択・結果の表示は置かない
- 下段のタブ、右ペインの表示、開いている段階、下段の高さは保存せず、新規作成・開く・復旧で変えない
- 既存テスト (f003〜f007・f017) の期待値を変えてよいのは feature doc の `### Phase 1 からの意図した変更` の表のもの (f005 の U1、f003 の U10 とその再実行) だけ。 手順の書き換えは同節の対応表のとおり
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 下段のタブの見出しの高さと見た目、右ペインの切り替えの見た目 | どちらも高さ 28 px の行 (`TAB_ROW_HEIGHT = 28.0`、下段と右ペインで共有)。 部品は文字のボタン (`egui::Button::selectable`、読み上げに selected が出る)。 文字の色は選んでいるもの `theme::TEXT`、ほかは `theme::WEAK_TEXT`。 選んでいるものの下端に `theme::ACCENT` の 2 px の線。 行の背景は `theme::PANEL_BACKGROUND`、下端に `theme::BORDER` の 1 px の線 |
| 上段と下段の境界をつかむ場所の太さ | 6 px (`panels::HANDLE_WIDTH` と同じ)。 下段の上端の内側 (タブの見出しの行の上の 6 px) に置く |
| ガイドの見出し・手順の番号の見た目 | 見出しは高さ 32 px の行の文字のボタンで、文字は `▾ ① 基本補正` の形 (印、空白 1 つ、見出しの文字)。 ② は同じ行の右に、別のラベル `任意` を `theme::WEAK_TEXT` で置く。 手順は高さ 28 px の行で、左に半径 9 px の丸 (線 1 px、`theme::WEAK_TEXT`) の中に番号の数字を描き (描画だけ。 部品にしない)、右に題を無効のラベル (`ui.add_enabled(false, egui::Label::new(題))`) で置く |
| 右ペインの高さが足りないときのガイドの縦スクロール | 切り替えの行の下を `egui::ScrollArea::vertical().id_salt("guide_scroll").auto_shrink([false, false])` で囲む |
| 下段の高さ (px) を持つ場所 | `VoxApp` のフィールド `lower_height: LowerPaneHeight` (`lower_pane.rs`)。 最初の描画までは値を持たず (`None`)、最初に左の列の高さを知ったときに半分で決める |
| 各検証項目を確かめる手段 | すべて `cargo test` (egui_kittest)。 P1〜P4 は `app_tests/panes.rs`、P5・P6・P9・P10 も同じファイル、P7・P8 は `app_tests/guide.rs`。 `LowerPaneHeight` の規則は `lower_pane.rs` の単体テスト。 P11 は既存テストの書き換えと `cargo test --workspace` の全件成功 |

## Review Focus

- ウィンドウを左の列が 240 px 未満になるまで縮めたとき: 上段・下段が半分ずつになり、どちらも負の高さにならない (Task 1 の単体テスト `small_column_splits_in_half`)
- 下段を大きくした後にウィンドウを縮めたとき: 下段の px を保ちつつ上段 120 px を残すよう切り詰める (Task 1 の単体テスト `resize_keeps_px_and_reclamps`)
- 境界のドラッグ中にウィンドウのフォーカスを失ったとき: その時点の高さで終わり、その後の動きで高さが変わらない (Task 1 の `p3_focus_lost_ends_the_drag`)
- 下段の上でのホイール・クリック: タイムラインの表示開始時刻・縦スクロール量・再生位置が変わらない (Task 1 の `lower_pane_ignores_wheel_and_press`)
- 「詳細」でスライダーや入力欄を触っている途中に「ガイド」へ切り替えたとき: 入力欄は確定し履歴が 1 増える (Task 2 の P6)

---

### Task 1: 領域の配置と下段のタブ

**Files:**
- Create: `crates/vox-app/src/lower_pane.rs` (`LowerTab`、`LowerPaneHeight`、`LowerBorderTool`、タブの描画)
- Modify: `crates/vox-app/src/app.rs` (`show_central` の領域の分割、`Layout` の追加、フィールド `lower_tab`・`lower_height`・`lower_border`)
- Modify: `crates/vox-app/src/app/input.rs` (境界の押す・動かす・離す・取り消し、カーソル)
- Modify: `crates/vox-app/src/main.rs` (mod の追加)
- Test: `crates/vox-app/src/app_tests/panes.rs` (新規。 `app_tests.rs` に mod を足す)

**Interfaces:**
- Produces:
  - `pub enum LowerTab { VocalEditor, MixerTab }` (既定 `VocalEditor`)
  - `pub struct LowerPaneHeight` と `pub const MIN_PANE_HEIGHT: f32 = 120.0`、`pub fn resolve(&mut self, column_height: f32) -> f32` (未決定なら半分で決め、決まっていれば規則で切り詰めて返す)、`pub fn set_dragged(&mut self, height: f32, column_height: f32)`
  - `pub struct LowerBorderTool` (`EditTool`。 `threshold` 4.0、`distance` は垂直の距離、`uses_transaction` false)
  - `Layout` に `upper: Option<Rect>`、`lower: Option<Rect>`、`lower_handle: Option<Rect>`、`lower_tabs: Option<Rect>` (見出しの行)、`vocal_editor_area: Option<Rect>` (「ボーカル編集」の右の領域。 「ミキサー」のときは `None`)、`side_pane: Option<Rect>` (右ペイン全体。 隠したら `None`)
  - `VoxApp::lower_tab(&self) -> LowerTab`、`VoxApp::lower_height(&self) -> f32` (テスト用)

- [ ] **Step 1: `LowerPaneHeight` の単体テストを書く** (`lower_pane.rs` の `#[cfg(test)]`)
  - `default_is_half_of_the_column`: 列 600 → 300
  - `small_column_splits_in_half`: 列 239 → 119.5、列 240 → 120 (この境界の両側)。 列 100 → 50
  - `drag_is_clamped_to_120_on_both_sides`: 列 600 で 121 → 121、120 → 120、119 → 120、479 → 479、480 → 480、481 → 480
  - `resize_keeps_px_and_reclamps`: 列 600 で 300 に決めた後、列 800 → 300 (px を保つ)、列 400 → 280 (上段 120 を残す)、その後列 800 → 280 (切り詰めた値を保つ)
- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-app lower_pane` が未定義で失敗
- [ ] **Step 3: `LowerPaneHeight` と `LowerTab` を実装する**
- [ ] **Step 4: 画面のテストを書く** (`app_tests/panes.rs`。 起動直後のウィンドウは Fixture の既定)
  - `p1_upper_lower_and_side_pane_are_arranged`: 上段の下端 = 下段の上端、上段の上端 = ツールバーの下端、下段の下端 = ステータス表示の上端。 右ペインの上端 = 上段の上端、下端 = 下段の下端、左端 = 上段・下段の右端。 「表示」>「インスペクター」(Task 2 で「右ペイン」) で隠すと、上段・下段の右端 = 隠す前の右ペインの右端
  - `p2_vocal_editor_area_matches_the_timeline_x`: `vocal_editor_area` の左端・右端 = `timeline` の左端・右端。 トラック一覧の境界を 100 px 右へドラッグした後も一致、トラック一覧を隠した後も一致 (左端 = 上段の左端)
  - `p3_border_drag_changes_the_lower_height`: 境界を上へ 50 px ドラッグすると下段の高さ +50。 上段が 120 未満になる位置まで上へドラッグすると上段 = 120、下段が 120 未満になる位置まで下へドラッグすると下段 = 120
  - `p3_three_pixels_is_a_click_four_is_a_drag`: 垂直に 3 px で離すと高さは変わらない、4 px で離すと 4 変わる
  - `p3_focus_lost_ends_the_drag`: 押して 30 px 動かしてフォーカスを失わせ、さらに 30 px 動かしても +30 のまま
  - `p3_upper_height_change_reclamps_vertical_scroll`: トラックを複数読み込み縦スクロール量を最大にした後、境界を下へドラッグして上段を高くすると、縦スクロール量が新しい最大に切り詰められる (期待値は literal の px)
  - `p4_tabs_switch_and_have_no_content`: 起動直後 `ボーカル編集` が selected、`ミキサー` を押すと `ミキサー` が selected。 どちらのときも `lower` の内側の見出しの行より下に、ラベル・ボタンの読み上げのノードがない
  - `lower_pane_ignores_wheel_and_press`: 下段の中身の上でホイールを回し、押して離しても、表示開始時刻・縦スクロール量・再生位置が変わらない
- [ ] **Step 5: 失敗を確かめる** — `cargo test -p vox-app panes` が失敗
- [ ] **Step 6: 実装する** — `show_central` で、右ペインの幅を除いた左の列を上段と下段に分け、上段に今のトラック一覧とタイムラインを置き、下段に見出しの行と中身を描く。 `set_geometry` の表示の高さは上段から求まる (既存の `TimelineRects::view_height`)。 境界の操作は `press_borders`・`send_to_borders`・`cancel_tools` に `LowerBorderTool` を加え、カーソルは上下に動かせる形 (`ResizeVertical`) にする。 右ペインは今のインスペクターの位置 (上段の上端から下段の下端) に置く
- [ ] **Step 7: 既存テストを通す** — `cargo test -p vox-app` がすべて成功する。 期待値を変える必要が出たら変えずに報告する (Fixture の `calibrate` は表示の高さに合わせてウィンドウを大きくするので、表示の高さを与えるテストは期待値を変えずに通るはず)
- [ ] **Step 8: コミット** — `feat: 中央の領域を上段・下段・右ペインに分け下段にタブを置く`

### Task 2: 右ペインの「ガイド / 詳細」とインスペクターの移動

**Files:**
- Create: `crates/vox-app/src/side_pane.rs` (`SidePaneMode`、切り替えの行の描画)
- Modify: `crates/vox-app/src/app.rs` (フィールド `side_pane_mode`、`inspector_toggle` を `side_pane_toggle` に改名し文言 `右ペイン`、「詳細」のときだけ `inspector::show`、切り替えで確定)
- Modify: `crates/vox-app/src/app/menu.rs`、`crates/vox-app/src/app/project_flow.rs`、`crates/vox-app/src/panels.rs` (モジュール doc の文言)
- Modify: 既存テスト (`app_tests.rs`、`app_tests/inspector.rs`、`app_tests/project.rs`、`app_tests/audio.rs` など、インスペクターを操作するもの)
- Test: `crates/vox-app/src/app_tests/panes.rs`

**Interfaces:**
- Consumes: Task 1 の `Layout::side_pane`、`TAB_ROW_HEIGHT`
- Produces: `pub enum SidePaneMode { Guide, Detail }` (既定 `Guide`)、`VoxApp::side_pane_mode(&self) -> SidePaneMode`、`Layout::side_pane_handle: Option<Rect>` (今の `inspector_handle` を改名)。 `Layout::inspector` は「詳細」のときの切り替えの行より下の領域、「ガイド」のときは `None`。 Task 3 が描くガイドの領域 `Layout::guide: Option<Rect>` (「ガイド」のときの切り替えの行より下)。 テスト用の `Fixture::show_detail(&mut self)` (「詳細」を押して 1 回描く)

- [ ] **Step 1: テストを書く** (`app_tests/panes.rs`)
  - `p5_guide_is_default_and_detail_shows_the_inspector`: 起動直後 `ガイド` が selected、`トラックを選んでください` がない。 `詳細` を押すと `トラックを選んでください` がある。 トラックを読み込んで選んだ状態で、「ガイド」では `名前`・`音量` のラベルがなく、「詳細」ではある
  - `p6_switching_to_guide_commits_the_pending_name`: 「詳細」で名前の欄に文字を入れ (確定しない)、`ガイド` を押すと名前が変わり履歴が 1 増える
  - `p6_selection_in_guide_is_shown_in_detail`: 2 トラックを読み込み、「ガイド」のまま 2 行目を押し、`詳細` を押すと 2 行目のトラックの名前が名前の欄にある
  - `p9_view_menu_toggles_the_side_pane_and_width_is_saved`: 「表示」>`右ペイン` で隠し・出せる。 右ペインの境界をドラッグして幅 300 にし、隠して保存し開き直すと隠れたまま、出すと `side_pane` の幅 300
  - `p10_ui_states_survive_new_and_open`: 「ミキサー」「詳細」(と Task 3 の後は「③ を開く」) の状態で新規プロジェクト、保存したプロジェクトを開くの後も `lower_tab` = `MixerTab`、`side_pane_mode` = `Detail`。 保存した `project.json` の文字列に `lower_tab`・`side_pane`・`guide`・`lower_height` が含まれない
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 既存テストの手順を書き換える** — feature doc の対応表のとおり。 インスペクターを操作・読み取るテストは操作の前に `fixture.show_detail()` を呼ぶ。 「表示」>`インスペクター` は `右ペイン`、`layout().inspector_handle` は `side_pane_handle`、表示設定のインスペクターの表示・幅は右ペインの表示・幅として読む。 期待値を変えるのは f005 の U1 だけ (起動直後に `トラックを選んでください` がない。 「詳細」に切り替えるとある、に改める)
- [ ] **Step 5: `cargo test -p vox-app` がすべて成功することを確かめる**
- [ ] **Step 6: コミット** — `feat: 右ペインにガイドと詳細の切り替えを置きインスペクターを詳細に移す`

### Task 3: ガイドの枠

**Files:**
- Create: `crates/vox-app/src/guide.rs` (`GuideStage`、`GuideStep`、段階と手順の表、描画)
- Modify: `crates/vox-app/src/app.rs` (フィールド `guide_stage`、「ガイド」のとき `Layout::guide` に描く)
- Modify: `crates/vox-app/src/app_tests.rs` (U10 の禁止語を探す範囲から右ペインと下段を除く)、`app_tests/inspector.rs`・`app_tests/project.rs` の U10 の再実行
- Test: `crates/vox-app/src/app_tests/guide.rs` (新規)

**Interfaces:**
- Consumes: Task 2 の `Layout::guide`、`SidePaneMode`
- Produces: `pub enum GuideStage { Basic, More, Mix, Export }` (既定 `Basic`)、`pub struct GuideStep { pub number: u8, pub title: &'static str }`、`pub fn steps(stage: GuideStage) -> &'static [GuideStep]`、`pub fn show(ui: &mut egui::Ui, rect: Rect, open: &mut GuideStage)`、`VoxApp::guide_stage(&self) -> GuideStage`

- [ ] **Step 1: テストを書く** (`app_tests/guide.rs`)
  - `p7_headings_in_order_and_first_open`: 見出しのボタンが上から `▾ ① 基本補正`・`▸ ② もっと補正`・`▸ ③ MIX`・`▸ ④ 書き出し` の順 (y の昇順)。 ラベル `任意` があり、その y が ② の見出しの行の中
  - `p7_clicking_a_heading_opens_only_that_stage`: `▸ ③ MIX` を押すと `▾ ③ MIX` と `▸ ① 基本補正` になる。 開いている `▾ ③ MIX` を押しても変わらない
  - `p8_only_the_open_stage_steps_are_shown_disabled`: ①〜④ を順に開き、そのたびに開いた段階の手順の題が Global Constraints の表のとおりにすべてあり、ほかの段階の題が 1 つもない。 題のノードはすべて無効 (`is_disabled`)。 ガイドの領域の中の押せる部品 (ボタン・スライダー・チェック・選択) は 4 つの見出しだけ
  - Task 2 の `p10_ui_states_survive_new_and_open` に「③ を開く」を足す
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: U10 を書き換える** — 禁止語を集める範囲から `Layout::side_pane` と `Layout::lower` の内側のノードを除く (期待値の禁止語の一覧は変えない)。 再実行する f004・f005・f006 のテストも同じ
- [ ] **Step 5: `cargo test -p vox-app` がすべて成功することを確かめる**
- [ ] **Step 6: コミット** — `feat: 右ペインのガイドに 4 段階の見出しと無効の手順を出す`
