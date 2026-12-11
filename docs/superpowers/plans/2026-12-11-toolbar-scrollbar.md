# f021 ツールバー・スクロールバーの拡大縮小・Space と Ctrl+Shift+Z Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ツールバーを「元に戻す・やり直す / 再生コントローラー / 表示 / 比較」に組み直してトランスポートのパネルを統合し、拡大・縮小をスクロールバーの右端に移し、Space (再生 / 一時停止) と Ctrl+Shift+Z (やり直す) を加える。

**Architecture:** ショートカットは `ShortcutTable` に行を足す (Task 1)。 スクロールバーは `TimeAxis` が「スクロールバーの全長 S = 表示幅 W − 拡大・縮小のボタンの領域の幅」を使うようにし、ボタンを `TimelineRects` の新しい領域に置く (Task 2)。 ツールバーは新しいモジュール `toolbar.rs` に、名前 (読み上げ・ツールチップ) 付きのアイコンのボタンを自前の描画で作る (Task 3)。 vox-core の再生の意味と保存形式は変えない。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest 0.38.0

**Spec:** [feature doc f021](../specs/2026-12-11-f021-toolbar-scrollbar.md)、[design doc](../specs/2026-12-11-gui-concept-design.md)、Issue #40 (#33 を含む)

## Global Constraints

- 変更は `crates/vox-app` だけ。 vox-core の再生・一時停止・停止・シーク・ループの意味と、保存形式 (版 1) は変えない
- 部品の名前 (literal): `元に戻す`、`やり直す`、`先頭へ`、`停止`、`再生` (再生中は `一時停止`)、`ループ再生`、`縮小`、`全体を表示`、`拡大`、`比較して聴く`、`比較なし`、`補正前`、`オリジナル`、`左右で比較`
- 表示 (literal): 再生位置 `m:ss.mmm` (Phase 1 の `format_position`)、小節・拍子・キーは `—`、BPM は `— BPM`
- 拡大・縮小のボタンの表示文字 (literal): `−`、`全体`、`＋`
- 色は `crate::theme` の定数を使う (f020)。 再生のボタンは `theme::ACCENT`
- 既存のショートカット (Ctrl+Z、Ctrl+Y、Ctrl+S) の挙動とメニューの表記は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側を確かめる
- 既存テストの期待値 (literal) を変えてよいのは、feature doc の `### Phase 1 からの意図した変更` の表に挙げたテストだけ。 経路だけが変わるテストは、同節の対応表のとおりに手順を書き換え、期待値は変えない
- 文書・コメントは日本語、識別子は英語。 glossary の名前を使う

## Review Focus

- Space が、フォーカスのあるボタン (たとえば `停止`) を押す操作と再生 / 一時停止を両方起こす → B10 のフォーカスありの Space
- 繰り返しの Space が、再生 / 一時停止は起こさないが、フォーカスのあるボタンを押してしまう → Task 1 で繰り返しの押下も消費する (入力欄のフォーカスがあるときを除く)
- スクロールバーの領域を S に狭めたとき、拡大・縮小のボタンの上の押下がスクロールバーのドラッグとして扱われる → Task 2 の `region_at` のテスト
- 保存したプロジェクトの `view.panels.toolbar`・`transport` が `false` のまま書かれる → B9
- `check_accessibility` (egui_kittest の既定) が名前のないアイコンのボタンで panic する → すべてのアイコンのボタンに `widget_info` で名前を与える (B1 が全体を描画して確かめる)

---

### Task 1: Space と Ctrl+Shift+Z

**Files:**
- Modify: `crates/vox-app/src/shortcut_table.rs`
- Modify: `crates/vox-app/src/app/input.rs` (`handle_shortcuts`)
- Modify: `crates/vox-app/src/app.rs` または `crates/vox-app/src/app/menu.rs` (`toggle_play_pause` の置き場所。 実装者が決める)
- Test: `crates/vox-app/src/shortcut_table.rs` の単体テスト、`crates/vox-app/src/app_tests/shortcuts.rs` (新規。 `app_tests.rs` に `mod shortcuts;`)

**Interfaces:**
- Produces:
  - `ShortcutAction::PlayPause` (`ALL` に加える)
  - `Shortcut` に 2 つのフィールドを加える: `in_menu: bool` (メニューの表記に使う行か)、`repeat: bool` (繰り返しの押下でも効くか)。 既存の 3 行は `in_menu: true, repeat: true` (今の挙動のまま)
  - `ShortcutTable::ROWS` は次の 5 行 (評価の順): 保存 (Ctrl+S)、元に戻す (Ctrl+Z)、やり直す (Ctrl+Y、`in_menu: true`)、やり直す (Ctrl+Shift+Z、`in_menu: false`、`in_text_edit: false`)、再生 / 一時停止 (Space、`Modifiers::NONE`、`in_menu: true`、`in_text_edit: false`、`repeat: false`)
  - `menu_text(action)` は `in_menu` の行から作る。 `menu_text(PlayPause)` は `"Space"`、`menu_text(Redo)` は `"Ctrl+Y"` のまま
  - `consume`: `repeat: false` の行に当たる繰り返しの押下 (`Event::Key { repeat: true, .. }`) は、イベントを消費するが操作を返さない (フォーカスのあるボタンが押されないようにするため)。 「元に戻す」が当たったときに同じフレームの「やり直す」を消費する処理は、やり直すの 2 行 (Ctrl+Y と Ctrl+Shift+Z) の両方に効かせる
  - `VoxApp::toggle_play_pause(&mut self)`: 再生中なら `session.pause()`、そうでなければ `session.play()`。 Task 3 のツールバーの再生のボタンも呼ぶ
- `handle_shortcuts` は `Some(ShortcutAction::PlayPause)` で `toggle_play_pause` を呼ぶ。 モーダルの表示中に何もしない (先に戻る) のは今のまま。 `handle_shortcuts` はウィジェットを描く前に呼ばれるため、消費した Space はフォーカスのある部品に届かない (`egui-0.38.0/src/context.rs` の 1777〜1780 行は `input.key_pressed(Key::Space)` を見る)

- [ ] **Step 1: 失敗するテストを書く**

`shortcut_table.rs` の単体テスト (既存の `g7_consume_matches_modifiers_exactly` は、Ctrl+Shift+Z の行を feature doc の表のとおり `Some(Redo)` に置き換える。 `### Phase 1 からの意図した変更` の G7 の置き換え。 ほかの行は変えない):

```rust
#[test]
fn b11_ctrl_shift_z_redoes_and_ctrl_shift_y_does_nothing() {
    assert_eq!(consume_one(Key::Z, CTRL_SHIFT, false), Some(ShortcutAction::Redo));
    assert_eq!(consume_one(Key::Y, CTRL_SHIFT, false), None);
    assert_eq!(consume_one(Key::Z, CTRL_SHIFT, true), None); // 入力欄のフォーカス
}
#[test]
fn b10_space_plays_or_pauses_only_without_modifiers() {
    assert_eq!(consume_one(Key::Space, Modifiers::NONE, false), Some(ShortcutAction::PlayPause));
    assert_eq!(consume_one(Key::Space, SHIFT, false), None);
    assert_eq!(consume_one(Key::Space, CTRL, false), None);
    assert_eq!(consume_one(Key::Space, Modifiers::NONE, true), None); // 入力欄のフォーカス: 消費もしない (events.len() == 1)
}
#[test]
fn b10_repeated_space_is_consumed_without_an_action() {
    // Event::Key { key: Space, repeat: true, modifiers: NONE, pressed: true } → None、events は空
}
#[test]
fn menu_texts_include_space() {
    // menu_text(PlayPause) == "Space"、menu_text(Redo) == "Ctrl+Y"
}
// 既存の every_action_has_exactly_one_row は「in_menu の行がちょうど 1 つ」に改める
```

`app_tests/shortcuts.rs` (トラックを 1 つ読み込んだ状態。 再生の状態は `session().is_playing()` で読む):
- `b10_space_toggles_play_and_pause`: 停止中に Space → 再生中。 もう一度 Space → 再生中でない (一時停止)
- `b10_space_is_ignored_in_text_edit_and_modal`: インスペクターの名前の欄にフォーカスがあるとき Space → 再生が始まらない。 確認のダイアログ (たとえば「新規プロジェクト」で未保存の確認) の表示中の Space → 再生が始まらない
- `b10_space_with_a_focused_button_only_plays`: ツールバー (Task 3 まではトランスポートのパネル) の `停止` のボタンにフォーカスを与え (`ctx.memory_mut(|m| m.request_focus(id))`、id は kittest のノードから得るか `Response` を記録する)、停止中に Space → 再生中になる (停止のボタンが押されれば再生は始まらない)
- `b11_ctrl_shift_z_redoes_like_ctrl_y`: 名前を変える編集 → Ctrl+Z → Ctrl+Shift+Z で名前が編集後に戻る。 入力欄のフォーカスがあるとき・モーダルの表示中は変わらない

- [ ] **Step 2: RED を確かめる** — Run: `cargo test -p vox-app b10_ b11_ menu_texts` / Expected: コンパイルエラーまたは FAIL

- [ ] **Step 3: 実装する**

- [ ] **Step 4: テストを通す** — Run: `cargo test -p vox-app` / Expected: すべて PASS

- [ ] **Step 5: Commit** — `git commit -m "feat: Space で再生・一時停止し Ctrl+Shift+Z でやり直す"`

---

### Task 2: スクロールバーの右端の拡大・縮小

**Files:**
- Modify: `crates/vox-app/src/time_axis.rs` (S を使う)
- Modify: `crates/vox-app/src/timeline.rs` (`TimelineRects` に `zoom_buttons`、`scrollbar` を S の幅に)
- Modify: `crates/vox-app/src/app.rs` (ツールバーの「拡大」「縮小」「全体を表示」を消し、拡大・縮小のボタンを `zoom_buttons` に置く。 `Layout` に `zoom_buttons: Option<Rect>`)
- Create: `crates/vox-app/src/named_button.rs` (Task 3 も使う。 下の Interfaces)
- Test: `time_axis.rs` の単体テスト、`app_tests` の既存テスト (経路の書き換え)、`app_tests/scrollbar.rs` (新規)

**Interfaces:**
- Produces:
  - `pub const time_axis::ZOOM_BUTTONS_WIDTH: f64 = 72.0` (拡大・縮小のボタン 3 つ × 24 px)
  - `TimeAxis::scrollbar_px(&self) -> f64` = `(width_px - ZOOM_BUTTONS_WIDTH).max(0.0)`。 `thumb_length`・`thumb`・`drag_thumb` の「スクロールバーの全長としての W」をこれに置き換える。 `view_sec` (V = W ÷ 拡大率) と表示開始時刻の上限 M は `width_px` のまま。 プロジェクトの長さ 0 のつまみの長さは S
  - `TimelineRects::scrollbar` は左端からの幅 S、`TimelineRects::zoom_buttons: Rect` はその右の幅 72 px (高さはスクロールバーの行 16 px)。 `region_at` は `zoom_buttons` の上で `None` を返す (スクロールバーのドラッグにしない)
  - `pub fn named_button::show(ui: &mut egui::Ui, rect: Rect, name: &str, enabled: bool, selected: bool, paint: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response`: `ui.allocate_rect` 相当で `Sense::click()` (無効なら `Sense::hover()` と `ui.add_enabled_ui(false, ..)` の見た目) の領域を作り、背景を `ui.style().interact_selectable(&response, selected)` の色で塗り、`paint` で中身を描き、`response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name))` で読み上げの名前を与え、`on_hover_text(name)` でツールチップを出す。 名前の文字は画面に描かない
  - 拡大・縮小のボタン: 左から `−` (名前 `縮小`)、`全体` (名前 `全体を表示`)、`＋` (名前 `拡大`)。 中身は `painter.text` で中央に描く。 押すと `TimelineState::apply_toolbar(ToolbarAction::ZoomOut / FitAll / ZoomIn, project_len)`
- Consumes: なし

- [ ] **Step 1: 失敗するテストを書く**

`time_axis.rs`: f003 の U13・U17 の単体テストを S で計算し直した literal に改める (feature doc の `### Phase 1 からの意図した変更`)。 たとえば `viewport(start, pps, 1100.0)` なら S = 1028。 期待値は手で計算した値を literal で書き、計算をコメントに残す。 加えて:
- `b8_thumb_length_is_clamped_between_16_and_s`: 下限 16 px と上限 S の両側
- `b8_thumb_right_edge_reaches_s_at_the_upper_limit`: 表示開始時刻が上限 M のとき、つまみの左端 + 長さ == S
- `b7_zero_length_project_thumb_is_s`: プロジェクトの長さ 0 で `thumb` == `(0.0, S)`

`app_tests/scrollbar.rs`:
- `b7_zoom_buttons_sit_at_the_right_end_of_the_scrollbar`: `layout().zoom_buttons` の右端がタイムラインの右端、幅 72、`layout().scrollbar` の右端と `zoom_buttons` の左端が一致。 `縮小`・`全体を表示`・`拡大` の名前のボタンがある。 トラックがない状態でも `scrollbar` があり、つまみの長さが S
- 既存の f003 の V14〜V16・V19・V7 のテストは、ツールバーの「拡大」「縮小」「全体を表示」の操作をスクロールバーの右端のボタンの操作に書き換え、期待値は変えない (B7)
- `b7_press_on_zoom_buttons_is_not_a_thumb_drag`: `zoom_buttons` の上での押下で表示開始時刻が変わらず、ボタンの操作だけが起きる

- [ ] **Step 2: RED を確かめる** — Run: `cargo test -p vox-app u13 u17 b7_ b8_` / Expected: FAIL

- [ ] **Step 3: 実装する** (ツールバーの「拡大」「縮小」「全体を表示」のボタンを消し、ツールバーのパネルは Task 3 まで空のまま残してよい)

- [ ] **Step 4: テストを通す** — Run: `cargo test -p vox-app` / Expected: すべて PASS

- [ ] **Step 5: Commit** — `git commit -m "feat: 拡大・縮小をスクロールバーの右端に移す"`

---

### Task 3: ツールバー (トランスポートの統合、表示、比較の置き場所)

**Files:**
- Create: `crates/vox-app/src/toolbar.rs`
- Delete: `crates/vox-app/src/transport_panel.rs` (`format_position` とその単体テストは `toolbar.rs` に移す)
- Modify: `crates/vox-app/src/main.rs`、`crates/vox-app/src/app.rs` (ツールバーを常に表示、トランスポートのパネルを消す、`toolbar_toggle`・`transport_toggle` を消す)、`crates/vox-app/src/app/menu.rs` (「表示」の「ツールバー」「トランスポート」をなくす)、`crates/vox-app/src/app/project_flow.rs` (保存は `toolbar`・`transport` に `true` を書き、開くとき・復旧のときは読まない)
- Test: `crates/vox-app/src/app_tests/toolbar.rs` (新規)、既存テストの書き換え

**Interfaces:**
- Consumes: `named_button::show` (Task 2)、`VoxApp::toggle_play_pause` (Task 1)、`theme::ACCENT`・`theme::WEAK_TEXT` (f020)
- Produces:
  - `pub fn toolbar::show(ui: &mut egui::Ui, state: &ToolbarState) -> Option<ToolbarCommand>`。 `ToolbarState { can_undo: bool, can_redo: bool, playing: bool, looping: bool, position: String }`、`enum ToolbarCommand { Undo, Redo, ToStart, Stop, PlayPause, SetLoop(bool) }`。 アプリは `ToolbarCommand` を次のとおりに実行する
    - `Undo`・`Redo`: `run_edit_action(EditAction::Undo / Redo)` (「編集」メニューと同じ。 入力中の欄の確定とトランザクション中の扱いを含む)
    - `ToStart`: 時間ルーラーの時刻 0 のクリック (`timeline.rs` のルーラーの `on_click`) と同じ処理 (範囲選択を消し、`session.seek(Seconds(0.0))`)。 同じ処理を関数にまとめて両方から呼ぶ
    - `Stop`: `session.stop()`。 `PlayPause`: `toggle_play_pause()`。 `SetLoop(v)`: `session.set_loop(v)`
  - 部品の並び (左から): `元に戻す`、`やり直す` | `先頭へ`、`停止`、`再生`/`一時停止`、`ループ再生` | 表示 (再生位置、小節 `—`、`— BPM`、拍子 `—`、キーの選択 `—` (無効)) | 右端に `比較して聴く` の文字、比較対象の選択 (`比較なし` を表示、無効)、チェック `左右で比較` (オフ、無効)
  - アイコンは `named_button::show` の `paint` で図形を描く (フォントの記号に頼らない)。 ボタンの大きさ 28×24 px、区分の間 12 px。 形: 元に戻す = 左向きの曲がった矢印、やり直す = 右向き、先頭へ = 縦線 + 左向きの三角、停止 = 正方形、再生 = 右向きの三角、一時停止 = 縦の 2 本の棒、ループ再生 = 2 つの矢印の輪。 再生のボタンは背景を `theme::ACCENT`、中身を濃い色 (`#14161B`) で描く。 ループ再生はオンの間 `selected: true`
  - 表示の部品は `egui::Frame` (枠線 `theme::BORDER`、角丸 4) の中に文字だけを並べる。 名前の文字 (「小節」「BPM」以外の見出し) は出さない
  - キーの選択と比較対象の選択は `egui::ComboBox` (`id_salt` は `"key_select"`・`"compare_target"`) を `ui.add_enabled_ui(false, ..)` の中に置く。 比較対象の選択肢は `比較なし`・`補正前`・`オリジナル`
  - `Layout::toolbar` はツールバーの領域 (今のまま)
- 保存: `view_settings()` は `panels.toolbar = true`、`panels.transport = true` を書く。 開くとき (`apply_view_settings` 相当) は 2 つの値を読まない
- `PanelToggle` の「ツールバー」「トランスポート」をなくす。 「表示」メニューは「トラック一覧」「インスペクター」「ステータス表示」が残る

- [ ] **Step 1: 失敗するテストを書く** (`app_tests/toolbar.rs`)

- `b1_toolbar_has_the_parts_in_order`: 起動直後、名前 `元に戻す`・`やり直す`・`先頭へ`・`停止`・`再生`・`ループ再生` のボタンがこの順に左から並ぶ (x の昇順)。 その右に `— BPM` などの表示、右端に `比較して聴く`。 名前の文字 (`元に戻す` など) のラベルが画面に描かれていない (読み上げのノードの名前はあるが、`Label` としてはない)。 ホバーでツールチップに名前が出る (1 つで確かめる)。 トランスポートのパネル (旧ボタンの `ループ` のチェック) がない
- `b2_undo_redo_buttons_follow_history`: 履歴 0 件で 2 つとも無効、名前を変える編集の後 `元に戻す` が有効。 押すと Undo、`やり直す` で Redo。 名前の欄に未確定の入力がある状態で `元に戻す` を押すと入力を確定してから Undo する (確定した名前の版が履歴に積まれ、それが戻る)
- `b3_play_button_toggles_and_others_match_f004`: 停止中は名前 `再生`、押すと再生中になり名前 `一時停止`。 押すと再生位置が留まって止まる。 `停止` は f004 の「停止」と同じ結果、`ループ再生` で `session().is_looping()` が切り替わる
- `b4_to_start_seeks_to_zero`: (a) 停止中、範囲選択と再生位置が 0 でない状態で `先頭へ` → 再生位置 0、範囲選択なし (b) 再生中に `先頭へ` → 再生中のまま、再生位置が 0 付近から進む
- `b5_readouts_show_placeholders`: 起動直後とトラックを読み込んだ後の両方で、`0:00.000` (起動直後の再生位置)、`—` が 3 つ (小節・拍子・キー)、`— BPM` が 1 つ。 キーの選択が無効
- `b6_compare_parts_are_disabled`: `比較なし` の表示が無効で、押しても `補正前` が現れない。 `左右で比較` が無効でオフ、押してもオフ
- `b9_view_menu_and_saved_panels`: 「表示」メニューに `ツールバー`・`トランスポート` がない。 `view.panels.toolbar` と `transport` が `false` の `project.json` を開いてもツールバーが表示される (`layout().toolbar` が `Some`)。 保存した `project.json` の 2 つの値が `true`
- `b12_only_the_expected_toolbar_parts_are_enabled`: 履歴 0 件と 1 件の両方で、ツールバーの中の有効な部品の名前の集合が、0 件 = {`先頭へ`, `停止`, `再生`, `ループ再生`}、1 件 = それに `元に戻す` を加えたもの
- 既存テストの書き換え (feature doc の表のとおり): f004 の U1・U2・U7 (U7 は「トランスポート」の表示切替を「表示」>「ステータス表示」の切替に替える)、f003 の U4・U10・U6、f006 の S42、f004 の T18 (再生中でないときの一時停止は `session_mut().pause()` を直接呼ぶ)。 ほかは経路の対応表のとおり手順だけを書き換える

- [ ] **Step 2: RED を確かめる** — Run: `cargo test -p vox-app b1_ b2_ b3_ b4_ b5_ b6_ b9_ b12_` / Expected: FAIL

- [ ] **Step 3: 実装する**

- [ ] **Step 4: テストを通す** — Run: `cargo test --workspace` / Expected: すべて PASS。 期待値を変えた既存テストの名前を報告に一覧で書く (feature doc の表にないものは変えない)

- [ ] **Step 5: Commit** — `git commit -m "feat: ツールバーにトランスポートを統合し表示と比較の置き場所を作る"`

## 実装計画で決めることへの回答

| 項目 | 回答 |
| --- | --- |
| アイコンの形と描き方 | `named_button::show` の `paint` で図形を自前で描く (Task 3 の形の一覧)。 フォントの記号は使わない (システムのフォントに記号がない場合に備える) |
| 拡大・縮小のボタンの領域の幅 | 72 px (`ZOOM_BUTTONS_WIDTH`、24 px × 3)。 S = W − 72 |
| 部品の間隔と表示の枠 | ボタン 28×24 px、区分の間 12 px。 表示は `theme::BORDER` の枠線・角丸 4 の `Frame` |
| Space をフォーカスのある部品に渡さない順番 | `handle_shortcuts` (ウィジェットを描く前) で `ShortcutTable::consume` が Space のイベントを `input.events` から消す。 繰り返しの押下も消すが操作はしない。 入力欄にフォーカスがあるときは消さない |
| U7 で替える操作 | 「表示」>「ステータス表示」の切替 |
| 検証の手段・期待値・置き場所 | B1〜B12 は `cargo test` (`app_tests/shortcuts.rs`・`scrollbar.rs`・`toolbar.rs`、`shortcut_table.rs`・`time_axis.rs` の単体テスト)。 B13 は `cargo test --workspace` の全件成功と、期待値を変えたテストの一覧が feature doc の表に収まること |
