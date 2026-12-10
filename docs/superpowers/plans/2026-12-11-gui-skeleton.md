# GUI の骨組み (f017) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Phase 2 のピッチ編集エリアを足せるように、vox-app の入力処理と座標変換の骨組みを作り直す。 キーの割り当てと、ユーザーから見える操作の結果は変えない。

**Architecture:** (1) vox-core のトランザクションから対象のトラックを外す (2) `app.rs` をメニュー・入力処理・ダイアログの子モジュールに分ける (移動だけ) (3) `Viewport` を `TimeAxis` に改名し、縦の位置の計算を `LaneAxis` に集める (4) ショートカットを表 `ShortcutTable` にする (5) 押す・動かす・離すの共通の状態機械 `EditTool` を作る (6) 5 つの操作を `EditTool` に載せ替える。 どのタスクの終わりでも全テストが成功する。

**Tech Stack:** Rust 1.100.1、egui/eframe 0.38、egui_kittest。 依存は増やさない。

**Spec:** [docs/superpowers/specs/2026-12-11-f017-gui-skeleton.md](../specs/2026-12-11-f017-gui-skeleton.md) (G1〜G12)、design doc [2026-12-11-phase2-preparation-design.md](../specs/2026-12-11-phase2-preparation-design.md) の `### GUI の骨組み (合意要件 16)`

## Global Constraints

- 既存のテストの期待値 (literal) を変えない。 変えてよいのは、feature doc の `### トランザクション` が「意図した変更」に挙げる 2 つのテスト (`a_transaction_accepts_only_setting_commands_for_its_track` と `h13_a_to_g_commands_that_cannot_apply_leave_the_document_and_history_alone` の (f)) と、`begin_transaction` の引数を消す式の形だけ
- キーの割り当て、メニューの表記の文字列 (`Ctrl+Z`・`Ctrl+Y`・`Ctrl+S`)、画面の見た目・文言・配置を変えない。 新しいキーを足さない
- クリックとドラッグの閾値: 時間ルーラー・レーン・スクロールバーのつまみと溝・インスペクターのスライダーは水平 4 px (`DRAG_THRESHOLD_PX`)。 パネルの境界は閾値 0 (少しでも動けばドラッグ)
- 4 px の比較に使う x の作り方を変えない (タイムラインは `f64::from(pos.x - timeline.left())`、スライダーは `f64::from(pos.x)`)。 `offset_delta_samples` の式を変えない
- 1 フレームに届いた出来事を、届いた順に 1 つずつ処理する。 egui の `Response::drag_started` などに寄せない
- 押したときの当たり判定は、前のフレームで置いた部品の位置 (`Layout`) を使う。 メニュー・ダイアログの上の押下とホイールだけを無視する (`is_base_layer_at`)。 動かす・離す・取り消しには掛けない
- `VoxApp` の公開の関数と `#[cfg(test)]` のアクセサ (`viewport()`、`vertical_scroll()`、`scrollbar_thumb()` など) の名前と意味を変えない
- `Cargo.toml`・`Cargo.lock`・`crates/vox-app/src/messages.rs` を変えない
- 新しいテストの期待値は literal で書き、境界は両側の値で確かめる
- 各タスクの終わりに `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を成功させてからコミットする。 コミットメッセージは `<種別>: <要約>` (要約は日本語)
- 行番号は目安である。 名前で探すこと

## 実装計画で決めること (feature doc の 6 項目への答え)

1. **`EditTool` の形**: トレイト `EditTool` (各操作の定義) と、汎用の状態機械 `ToolMachine<T: EditTool>` にする (`## Interfaces`)。 置き場所は `crates/vox-app/src/edit_tool.rs`。 各操作の実装は、その状態を持つファイルに置く (ルーラー・レーン・スクロールバーは `timeline.rs`、境界は `panels.rs`、スライダーは `inspector.rs`)。 取り消しは `ToolEvent::Cancel(CancelKind)` で知らせ、`CancelKind::Commit` (フォーカスを失った、次の押下、閉じる要求。 その時点の値で確定) と `CancelKind::Discard` (ドキュメントの差し替え。 確定せずに捨てる) を分ける
2. **`ShortcutTable` の形**: `crates/vox-app/src/shortcut_table.rs` の定数の表。 メニューの表記は `egui::KeyboardShortcut::format(&egui::ModifierNames::NAMES, false)` で作る (OS で記号に変わる `Context::format_shortcut` は使わない)。 キーの一致は今の `consume_exact` (修飾キーの完全一致) を使う
3. **`TimeAxis`・`LaneAxis` と `Viewport` の名前**: `Viewport` を `TimeAxis` に改名し、`Viewport` の名前は残さない (ADR 0023、glossary)。 ファイルは `viewport.rs` → `time_axis.rs`。 フィールドとメソッドの名前は変えない。 `LaneAxis` は `crates/vox-app/src/lane_axis.rs` に作る。 `VoxApp::viewport()` のアクセサの名前は残す (戻り値の型が `TimeAxis` になる)
4. **分けたモジュール**: `crates/vox-app/src/app/menu.rs`、`app/input.rs`、`app/dialogs.rs` (既存の `app/project_flow.rs` と同じ、`impl VoxApp` を書く子モジュール)
5. **溝のクリックの確かめ方**: f003 の U17 (b)(e) の既存のテスト (`u17_b_clicking_the_groove_moves_one_view_each_way`、`u17_e_a_drag_started_in_the_groove_does_nothing`) を期待値を変えずに通し、3 px (クリック) と 4 px (ドラッグ) の境のテストを足す
6. **検証の手段**: すべて `cargo test`。 G8 の後半と G11 は `## 検証コマンド`

## 調査で分かった、挙動を保つための注意

1. `begin_transaction(track)` の「対象のトラックがドキュメントにあるか」の確認が引数ごと消える。 レーンは `update_lane_drag` が事前に確かめているが、スライダーは vox-core の確認だけに頼っている。 「押す → Ctrl+Z でトラックが消える → 動かす」でトランザクションが開いたまま残らないよう、スライダーは始める前に対象のトラックがドキュメントにあることを確かめる (Task 1)
2. 取り消しの経路は 4 つある: フォーカスを失った (`FocusLost`)、次の押下の前 (残っているレーンのドラッグの確定)、閉じる要求 (`handle_close_request`。 確定する)、ドキュメントの差し替え (`reset_for_replacement`。 確定せずに捨てる。 vox-core 側はトランザクションを黙って捨てる)。 載せ替えの後も 4 つとも同じ結果にする
3. `handle_shortcuts` はポインターの出来事より先に動く。 評価の順は「モーダル → Ctrl+S (当たれば、保存の最中でも消費して、そこで終わる) → 入力欄のフォーカス → Ctrl+Z・Ctrl+Y」。 Ctrl+S は `flow.save_shortcut` を立てるだけで、保存は `draw` が行う (2 段)。 この順と 2 段を保つ
4. 離すときは「離した位置まで動かす → 離す」の 2 段である。 タイムラインは `layout.timeline` が未設定の間は離す処理をしないが、境界とスライダーはする。 この差を保つ
5. レーンは、押したトラックを番号ではなく `TrackId` で持つ。 押した後に並びが変わっても同じトラックを動かす
6. `Press` の振り分けの順 (境界 2 つ → 残っているレーンのドラッグの確定 → スライダー (当たればフォーカスを渡し、入力中の欄を確定する) → タイムライン) を保つ

## Interfaces

### vox-core (Task 1)

```rust
impl Session {
    /// 対象を限定しないトランザクションを始める。 すでに最中なら false。
    pub fn begin_transaction(&mut self) -> bool;
    /// 最中なら、設定のコマンド (どのトラックでも) を仮の版に適用する。
    /// AddTrack・RemoveTrack と、適用できないコマンド (ないトラックなど) は何もしない。
    pub fn update_transaction(&mut self, cmd: Command);
    // commit_transaction・discard_transaction・in_transaction は変えない
}
```

### `crates/vox-app/src/shortcut_table.rs` (Task 4)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction { Undo, Redo, SaveProject }

#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub action: ShortcutAction,
    pub modifiers: egui::Modifiers,   // 完全に一致したときだけ効く
    pub key: egui::Key,
    pub in_text_edit: bool,           // 文字の入力欄にフォーカスがあるときも効くか
}

pub struct ShortcutTable;
impl ShortcutTable {
    /// 評価する順に並べた表 (SaveProject、Undo、Redo)。
    pub const ROWS: [Shortcut; 3];
    /// メニューに出す表記 ("Ctrl+Z" など)。
    pub fn menu_text(action: ShortcutAction) -> String;
    /// このフレームの入力から、表の順で最初に当たった操作を 1 つ取り出して消費する。
    /// text_edit_focused が真のときは in_text_edit の行だけを見る。
    pub fn consume(input: &mut egui::InputState, text_edit_focused: bool) -> Option<ShortcutAction>;
}
```

`consume` は、今の `consume_exact` (`Event::Key { pressed: true, .. }` で `modifiers.matches_exact`) を使う。 モーダルの表示中に効かないことは、呼ぶ側 (`handle_shortcuts`) が `modal_open()` で先に戻ることで保つ (3 行とも「効かない」なので、表の列にしない)。

### `crates/vox-app/src/time_axis.rs`・`lane_axis.rs` (Task 3)

```rust
// time_axis.rs: 今の Viewport をそのまま改名する。 フィールド・メソッド・定数は同じ
pub struct TimeAxis { pub start_sec: Seconds, pub pixels_per_second: f64, pub width_px: f64 }

// lane_axis.rs
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaneAxis { pub vertical_scroll: f64, pub view_height: f64 }
impl LaneAxis {
    pub fn new() -> Self;                                   // 0.0、0.0
    /// 縦スクロール量を 0 以上、max(0, lanes × LANE_HEIGHT − view_height) 以下にする
    pub fn clamp(&mut self, lanes: usize);
    pub fn scroll_by_notches(&mut self, notches: i32, lanes: usize);
    /// レーンの領域の上端からの距離 y_from_top (縦スクロールの前) のレーンの番号。
    /// 上端より上は None。 最後のレーンより下の番号も返す (呼ぶ側が track_ids.get で確かめる)
    pub fn lane_index_at(&self, y_from_top: f64) -> Option<usize>;
    /// index 番目のレーンの上端の y (area_top はレーンの領域の上端)
    pub fn lane_top(&self, index: usize, area_top: f32) -> f32;
}
```

`LANE_HEIGHT`・`VERTICAL_SCROLL_STEP_PX` と、今の `vertical_scroll_clamp`・`vertical_scroll_by_notches` の式を `lane_axis.rs` に移す (式は変えない)。 `RULER_HEIGHT`・`SCROLLBAR_HEIGHT` は領域の分割の定数なので `time_axis.rs` に残す。 `lane_top` と `lane_index_at` は、今の `timeline.rs` (レーンの描画、押下の当たり判定) と `track_list.rs` (行の位置) の式をそのまま 1 か所にしたものとし、f32・f64 の型と計算の順を今の式に合わせる。

### `crates/vox-app/src/edit_tool.rs` (Task 5)

```rust
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolState { Idle, Pressed { press: egui::Pos2 }, Dragging { press: egui::Pos2 } }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelKind { Commit, Discard }

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolEvent { Press(egui::Pos2), Move(egui::Pos2), Release(egui::Pos2), Cancel(CancelKind) }

/// 押す・動かす・離すで行う 1 つの操作の定義。
pub trait EditTool {
    /// その操作が触る、Session のほかのもの (TimelineState など)。
    type Env<'a>;
    /// クリックとドラッグを分ける閾値 (px)。 0.0 なら、少しでも動けばドラッグ。
    fn threshold(&self) -> f64;
    /// 押した位置からの距離 (水平・垂直・両方のどれで測るかを決める)。
    fn distance(&self, press: egui::Pos2, now: egui::Pos2) -> f64;
    /// 真なら、ドラッグになった最初の動きで ToolMachine がトランザクションを始め、離す・取り消し(Commit) で確定する。
    fn uses_transaction(&self) -> bool;
    /// ドラッグを始められるか (トランザクションの対象がドキュメントにあるかなど)。 偽なら、ドラッグにせず、次の動きでもう一度尋ねる。
    fn can_begin(&self, session: &Session, env: &Self::Env<'_>) -> bool { true }
    /// ドラッグの最中の動き (ドラッグになった最初の動きと、離す直前の「離した位置まで動かす」を含む)。
    fn on_drag(&mut self, session: &mut Session, env: &mut Self::Env<'_>, press: egui::Pos2, now: egui::Pos2);
    /// ドラッグにならずに離した。
    fn on_click(&mut self, session: &mut Session, env: &mut Self::Env<'_>, press: egui::Pos2);
    /// ドラッグを離した (on_drag とトランザクションの確定の後)。
    fn on_drag_end(&mut self, session: &mut Session, env: &mut Self::Env<'_>, press: egui::Pos2, release: egui::Pos2) {}
    /// 取り消した (トランザクションの確定・破棄の後)。 was は取り消す前の状態。
    fn on_cancel(&mut self, session: &mut Session, env: &mut Self::Env<'_>, was: ToolState, kind: CancelKind) {}
}

pub struct ToolMachine<T: EditTool> { /* tool: T, state: ToolState, began: bool (非公開) */ }
impl<T: EditTool> ToolMachine<T> {
    pub fn new(tool: T) -> Self;
    pub fn state(&self) -> ToolState;
    pub fn tool(&self) -> &T;
    pub fn tool_mut(&mut self) -> &mut T;
    pub fn handle(&mut self, session: &mut Session, env: &mut T::Env<'_>, event: ToolEvent);
}
```

`ToolMachine::handle` の規則:

| 状態 | 出来事 | すること | 次の状態 |
| --- | --- | --- | --- |
| Idle | Press(p) | なし (当たり判定は呼ぶ側が済ませてから渡す) | Pressed{p} |
| Idle | Move・Release・Cancel | なし | Idle |
| Pressed{p} | Move(q) | ドラッグの条件 (閾値が正なら `distance(p, q) >= threshold()`、閾値が 0 なら `distance(p, q) > 0.0`) が真で、かつ `can_begin` が真なら、`uses_transaction` のとき `began = session.begin_transaction()`、`on_drag(p, q)` | Dragging{p}。 条件が偽なら Pressed{p} |
| Pressed{p} | Release(q) | Move(q) と同じ判定をし、ドラッグになったら Dragging の Release と同じ。 ならなければ `on_click(p)` | Idle |
| Pressed{p} | Cancel(kind) | `on_cancel(was, kind)` (クリックのコマンドは適用しない) | Idle |
| Dragging{p} | Move(q) | `on_drag(p, q)` | Dragging{p} |
| Dragging{p} | Release(q) | `on_drag(p, q)`、`began` なら `session.commit_transaction()`、`on_drag_end(p, q)` | Idle |
| Dragging{p} | Cancel(Commit) | `began` なら `session.commit_transaction()`、`on_cancel` | Idle |
| Dragging{p} | Cancel(Discard) | トランザクションには触れない (vox-core がドキュメントの差し替えで捨てる)、`on_cancel` | Idle |
| Pressed・Dragging | Press | なし (2 回目の押下は無視する) | 変わらない |

- Task 5 の実装で、上のシグネチャと表を次のとおり改めた (コード `crates/vox-app/src/edit_tool.rs` が正)
  - `can_begin` は `&mut self` を取る (ドラッグを始める時点の値をツールが取っておけるようにするため)
  - `EditTool` に `on_press(&mut self, session, env, press)` (既定の実装は何もしない) を持たせ、`Idle` で `Press` を受けたときだけ呼ぶ。 押した時点の値 (つまみの表示開始時刻、境界の幅、押したトラックなど) はここで取る。 `Idle` 以外での `Press` は無視し、`on_press` も呼ばない
  - トランザクションを始めたかは `ToolMachine` が覚え (私有の `began`)、確定するかはそれで決める (`uses_transaction` を問い直さない)
  - 「ドラッグを始められない」は、`can_begin` が偽か、`uses_transaction` なのに `begin_transaction()` が偽 (ほかのトランザクションの最中) のこととする。 始められない間は `Pressed` のまま、次の動きでもう一度試す。 `Dragging` にいるなら、トランザクションを使うツールでは必ず `ToolMachine` が始めている。 `on_drag` は始められていない状態では呼ばれない
  - 距離が一度でも条件に届いたことは `ToolMachine` が覚える (私有の `exceeded`)。 届いたあと、始められないまま離した場合は `on_click` も `on_drag` も呼ばず `Idle` に戻る (今のレーン・スライダーと同じく、押したトラックが消えたあとのドラッグは何もしない)
  - 「次の動きでもう一度試す」のは今のレーンと同じだが、今のスライダーは始めるのを 1 回しか試さない (`tried`)。 `SliderTool` は `can_begin` の中で 1 回目かどうかを覚え、2 回目からは偽を返して、今の挙動を保つ (Task 6)
- 閾値 0 のツールは「距離が 0 より大きい」でドラッグになる (動かさずに離せばクリック)。 閾値が正のツールは「距離 >= 閾値」でドラッグになる
- トランザクションを使うツールの `on_drag` は、`session.update_transaction(..)` を呼ぶ。 `began` が偽 (ほかのトランザクションの最中だった) でも呼んでよい (今の `update_transaction` は最中でなければ何もしない) が、今のスライダーと同じく、始められなかったドラッグは何も変えないこと

---

### Task 1: トランザクションから対象のトラックを外す (G5、G6)

**Files:**
- Modify: `crates/vox-core/src/session.rs` (`Transaction`、`begin_transaction`、`update_transaction`、doc コメント)、`crates/vox-core/src/command.rs` (`setting_target` の doc コメント)、`crates/vox-core/src/{history_tests.rs,playback_tests.rs,project_tests.rs}`、`crates/vox-app/src/{app.rs,inspector.rs}`、`crates/vox-app/src/app_tests/inspector.rs`

- [ ] **Step 1: テストを先に直す・足す** (`history_tests.rs`)
  - `a_transaction_accepts_only_setting_commands_for_its_track` を `a_transaction_accepts_setting_commands_for_any_track_but_not_adding_or_removing` に改め、`begin_transaction()` を引数なしにし、2 回目の `begin_transaction()` が `false`、`set_volume(T2, -12.0)` の後の T2 の音量の期待値を `-12.0` にする。 追加・削除を適用しない確かめ (`track_names == ["t1", "t2"]`) と `history_len() == 1` は保つ
  - H13 の (f) を「ないトラックへのコマンドは、仮の版を変えない」に改める: `assert!(session.begin_transaction());` → T2 (ない) への `SetOffset` を `update_transaction` → `snapshot(session) == first` → `assert!(!session.commit_transaction());` → `assert!(!session.in_transaction());`。 (a)〜(e)・(g) と末尾の確かめは変えない
  - G5 を足す: `g5_a_transaction_over_two_tracks_is_one_history_entry_and_one_undo_restores_both` — 2 トラックで `begin_transaction()`、`set_volume(T1, -6.0)` と `set_volume(T2, -12.0)` を `update_transaction`、最中の `document()` で両方が入っていること、`commit_transaction()` が `true`、`history_len() == 1`、`undo()` 1 回で T1・T2 とも `0.0` に戻ること
  - ほかのテストの `begin_transaction(T1)` などは、引数を消すだけにする (期待値は変えない)
- [ ] **Step 2: 失敗を確かめる** (コンパイルエラー、または改めたテストの失敗)
- [ ] **Step 3: 実装する** — `Transaction` から `track` を消す。 `update_transaction` の照合は `cmd.setting_target().is_some()` にする
- [ ] **Step 4: スライダーの事前の確認** — `crates/vox-app/src/inspector.rs` のスライダーのドラッグ (`follow`) は、始める前に対象のトラックが `session.document()` にあることを確かめ、なければ始めない (今は `begin_transaction(track)` が `false` を返して同じ結果になっている)。 先にテストを足す: `app_tests/inspector.rs` に `a_slider_drag_does_nothing_if_the_track_is_gone_before_the_first_move` — トラックを 1 つ読み込んで選び、音量のスライダーを押し、Ctrl+Z でトラックの追加を取り消し、8 px 動かして離す。 `session().in_transaction()` が `false`、`history_len` が変わらないこと、続けて Ctrl+Y が効く (トラック数が 1 に戻る) こと。 レーンの同じ確かめ (`o5_the_drag_does_nothing_if_the_pressed_track_is_gone_before_the_first_move`) を手本にする。 このテストは、事前の確認を足す前 (Step 3 の後) には失敗することを確かめる
- [ ] **Step 5**: `cargo test --workspace` が成功し、期待値を変えたテストが上の 2 つだけであることを `git diff` で確かめる
- [ ] **Step 6: コミット** — `refactor: トランザクションの対象を 1 つのトラックに限らない`

### Task 2: `app.rs` を分ける (G11。 移動だけ)

**Files:**
- Create: `crates/vox-app/src/app/menu.rs`、`app/input.rs`、`app/dialogs.rs`
- Modify: `crates/vox-app/src/app.rs`、`app/project_flow.rs`

- [ ] **Step 1**: 次を移す。 関数の本体は変えず、可視性 (`pub(super)`) と `use` だけを直す
  - `app/menu.rs`: メニューバーの組み立て (`draw` の中の `egui::Panel::top("menu_bar")` の塊を `fn menu_bar(&mut self, ctx/ui, ..) -> MenuOutcome` のような 1 つの関数にする。 選んだ項目を `draw` に返し、実行の順は今のまま)、`edit_menu_items`、`EditAction`、`run_edit_action`
  - `app/input.rs`: `InputEvent`、`input_event`、`consume_exact`、`handle_input`、`handle_shortcuts`、`update_lane_drag`、`finish_lane_drag`、`LaneDragState`、`apply_timeline_edit`、`timeline_rects`
  - `app/dialogs.rs`: `show_modals` (`project_flow.rs` から)、`draw` の中のエラー・オーディオ設定・`show_modals`・音声ファイルの選択・再リンクの呼び出しを 1 つの関数 (`fn show_dialogs(&mut self, ctx, ..)`) にする。 呼ぶ順は今のまま
- [ ] **Step 2**: `app.rs` に残るのは、`Layout`、`VoxApp`、`new`・`with_parts`、`logic_pass`、`schedule_repaint`、`project_len_sec`、`draw` (パネルの並べ方と、上の関数の呼び出し)、`show_central`、`commit_pending_input`、`clear_stale_selection`、テスト用のアクセサ、`eframe::App` の実装
- [ ] **Step 3**: `cargo test --workspace` が成功し、テストのファイルに差分がないことを確かめる。 V2 を確かめる
- [ ] **Step 4: コミット** — `refactor: app.rs からメニュー・入力処理・ダイアログを分ける`

### Task 3: `TimeAxis` と `LaneAxis` (G9)

**Files:**
- Rename: `crates/vox-app/src/viewport.rs` → `time_axis.rs` (`git mv`)
- Create: `crates/vox-app/src/lane_axis.rs`
- Modify: `crates/vox-app/src/{main.rs,timeline.rs,track_list.rs,ruler.rs,interaction.rs,wheel.rs,app.rs}`、`app/{input.rs,project_flow.rs}`

- [ ] **Step 1: `LaneAxis` のテストを先に書く** (`lane_axis.rs` の tests。 期待値は literal、`LANE_HEIGHT` は 80)
  - `lane_index_at`: `-0.5 → None`、`0.0 → Some(0)`、`79.5 → Some(0)`、`80.0 → Some(1)` (縦スクロール 0)。 縦スクロール 40 で `39.5 → Some(0)`、`40.0 → Some(1)`
  - `lane_top`: 縦スクロール 0・`area_top = 24.0` で `index 0 → 24.0`、`index 2 → 184.0`。 縦スクロール 40 で `index 0 → -16.0`
  - `clamp`: レーン 10・高さ 400 で `vertical_scroll = 500.0 → 400.0`、`-1.0 → 0.0`。 レーン 3・高さ 400 (中身が短い) で `50.0 → 0.0`
  - 今の `vertical_scroll_clamp`・`vertical_scroll_by_notches` のテストは、`LaneAxis` のメソッドのテストとして移す (期待値は変えない)
- [ ] **Step 2**: 改名と切り出しを行う。 `TimelineState` は `viewport: TimeAxis` のフィールド名を保ってよい (テスト用のアクセサ `viewport()` を保つため)。 `vertical_scroll`・`view_height` は `LaneAxis` に持たせる。 レーンの描画、押下の当たり判定、トラック一覧の行の位置は `LaneAxis` のメソッドを使う。 式と計算の順は変えない
- [ ] **Step 3**: `cargo test --workspace` が成功し、`app_tests*` のファイルと、`time_axis.rs`・`ruler.rs`・`interaction.rs` のテストの期待値に差分がない (型の名前 `Viewport` → `TimeAxis` の置き換えだけ) ことを確かめる。 V3 を確かめる
- [ ] **Step 4**: `docs/glossary.md` と `docs/tech-spec.md` の `## GUI の実装` を読み、実装と食い違う記述があれば合わせる (なければ変えない)
- [ ] **Step 5: コミット** — `refactor: Viewport を TimeAxis に改め、レーンの縦の位置を LaneAxis に集める`

### Task 4: `ShortcutTable` (G7、G8)

**Files:**
- Create: `crates/vox-app/src/shortcut_table.rs`
- Modify: `crates/vox-app/src/main.rs`、`app/input.rs` (`handle_shortcuts`)、`app/menu.rs` (`edit_menu_items`)、`project_menu.rs`、`docs/glossary.md` (`ShortcutTable` の行)
- Test: `shortcut_table.rs` の tests、`crates/vox-app/src/app_tests/{inspector.rs,project.rs,autosave.rs}`

- [ ] **Step 1: 失敗するテストを書く**
  - `shortcut_table.rs`: `g8_menu_texts` — `menu_text(Undo) == "Ctrl+Z"`、`menu_text(Redo) == "Ctrl+Y"`、`menu_text(SaveProject) == "Ctrl+S"`。 `g7_consume_matches_modifiers_exactly` — `InputState` に `Event::Key` を入れて、Ctrl+Z → `Some(Undo)`、Ctrl+Shift+Z → `None`、Shift+Z → `None`、Z だけ → `None`、Ctrl+Shift+S → `None`、Ctrl+S → `Some(SaveProject)`。 `g7_text_edit_focus_keeps_only_save` — `text_edit_focused = true` で Ctrl+Z → `None`、Ctrl+Y → `None`、Ctrl+S → `Some(SaveProject)`。 `consume_takes_save_first_and_leaves_the_rest` — 同じフレームに Ctrl+S と Ctrl+Z があると `Some(SaveProject)` を返す
  - kittest (今ないもの): Ctrl+Shift+S で保存が始まらない (`app_tests/project.rs`)、Shift+Z で Undo されない・入力欄にフォーカスがあるとき Ctrl+Y で Redo されない (`app_tests/inspector.rs`)、メニューの 3 つの項目に表記 `Ctrl+Z`・`Ctrl+Y`・`Ctrl+S` が出ている。 既存のテスト (`u3_*`、`h10_*`、`u6_*`、`u10_*`、`u13_*`、`u15_*`、`a22_*`) は変えない
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する** — `handle_shortcuts` は「`modal_open()` なら戻る → `ShortcutTable::consume(input, ctx.text_edit_focused())` → `SaveProject` なら保存の最中でなければ `flow.save_shortcut = true`、`Undo`・`Redo` なら `run_edit_action`」にする。 メニューの表記の literal (`"Ctrl+Z"` など) を `ShortcutTable::menu_text` に置き換える。 `widget_info` の名前 (表記を除いた見出し) は変えない
  - 今は Ctrl+S が当たると、同じフレームの Ctrl+Z・Ctrl+Y を消費せずに残す。 `consume` も 1 回に 1 つだけ消費する
  - 今は Ctrl+Z と Ctrl+Y が同じフレームにあると、両方を消費して Undo だけを行う。 この扱いを保つ (`consume` が `Undo` を返したら、同じフレームの Ctrl+Y も消費する)。 これを確かめるテストを `shortcut_table.rs` に足す
- [ ] **Step 4**: `cargo test --workspace` が成功する。 V1 を確かめる
- [ ] **Step 5: コミット** — `refactor: ショートカットを ShortcutTable の表から処理する`

### Task 5: `EditTool` の中核 (G1、G2、G12)

**Files:**
- Create: `crates/vox-app/src/edit_tool.rs`
- Modify: `crates/vox-app/src/main.rs`、`docs/glossary.md` (`EditTool` の行)

- [ ] **Step 1: 失敗するテストを書く** (`edit_tool.rs` の tests。 テスト用のツールを `#[cfg(test)]` で定義する: 水平・閾値 4 の `HorizontalTool`、垂直・閾値 4 の `VerticalTool`、水平・閾値 0 の `ZeroTool`。 それぞれ `on_drag`・`on_click`・`on_drag_end`・`on_cancel` の呼び出しを記録し、`uses_transaction` を切り替えられる。 `Session` はテスト用に作る (vox-app のテストの `Fixture` か、`SessionConfig` から直接))
  - `g1_three_pixels_is_a_click_and_four_is_a_drag`: 押す (100, 50) → 動かす (103, 50) → 離す (103, 50) で `on_click` 1 回・`on_drag` 0 回。 押す → 動かす (104, 50) で `Dragging`。 左向き (97 と 96) も同じ
  - `g1_a_drag_stays_a_drag_after_returning`: 押す (100, 50) → (104, 50) → (100, 50) → 離す (100, 50) で `on_click` 0 回、`on_drag_end` 1 回
  - `g1_release_alone_counts_as_a_move`: 押す (100, 50) → 離す (104, 50) で `on_drag` 1 回・`on_drag_end` 1 回。 離す (103, 50) なら `on_click`
  - `g12_the_vertical_tool_measures_only_the_vertical_distance`: 垂直に 3 px → クリック、4 px → ドラッグ、水平に 200 px だけ動いて離す → クリック
  - `a_zero_threshold_tool_drags_on_any_movement`: 押して動かさずに離す → `on_click`。 1 px 動かす → `Dragging`
  - `g2_a_click_does_not_begin_a_transaction`、`g2_the_first_dragging_move_begins_and_release_commits_one_history_entry` (ドラッグの最中 `in_transaction()` が `true`、離すと `false`、`history_len` が 1 増える)、`g2_a_drag_back_to_the_starting_value_adds_no_history` (`on_drag` で値を変え、最後の `on_drag` で元の値に戻して離す → `history_len` が増えない)
  - `cancel_commit_commits_the_transaction_and_cancel_discard_leaves_it`: ドラッグの最中に `Cancel(Commit)` → `in_transaction()` が `false`、履歴が 1 増える。 `Cancel(Discard)` → `ToolMachine` は `commit_transaction` を呼ばない (`in_transaction()` は `true` のまま。 テストの最後に `discard_transaction()` で片づける)
  - `cancel_while_pressed_applies_nothing`: `Pressed` で `Cancel` → `on_click` 0 回、`Idle`
  - `can_begin_false_keeps_the_tool_pressed_and_asks_again`: `can_begin` が偽の間は 4 px 以上動いても `Pressed` のまま、真になった次の動きで `Dragging`
  - `a_second_press_is_ignored`
- [ ] **Step 2: 失敗を確かめる** → **Step 3: 実装する** (`## Interfaces` の表のとおり)
- [ ] **Step 4**: この時点で本番の使い手がないので、`#[expect(dead_code, reason = "…Task 6 で使う")]` などで clippy を通す (Task 6 で外す)
- [ ] **Step 5: コミット** — `feat: 編集ツールの共通の状態機械 EditTool を加える`

### Task 6: 5 つの操作を `EditTool` に載せ替える (G3、G4)

**Files:**
- Modify: `crates/vox-app/src/{timeline.rs,interaction.rs,panels.rs,inspector.rs,edit_tool.rs}`、`app/{input.rs,project_flow.rs}`、`app.rs`
- Test: `crates/vox-app/src/app_tests.rs`、`app_tests/{lane.rs,inspector.rs}`

載せ替えは操作ごとに行い、操作ごとにコミットしてよい (どのコミットでも全テストが成功すること)。 順は、パネルの境界 → スクロールバー・時間ルーラー → レーン → スライダー。

- [ ] **Step 1: 足りない境界のテストを、載せ替える前に足す** (今のコードで成功することを確かめる。 これが載せ替えの安全網になる)
  - パネルの境界 (トラック一覧とインスペクターの両方): 押して動かさずに離す → 幅が変わらない。 3 px 動かして離す → 幅が 3 px 変わる (インスペクターは向きが逆)。 ドラッグの最中にフォーカスを失う → その時点の幅のまま、その後の動きで幅が変わらない
  - スクロールバーのつまみ: 3 px 動かして離す → 表示開始時刻が変わらない。 4 px → 変わる。 ドラッグの最中にフォーカスを失う → その位置のまま、その後の動きで変わらない
  - スクロールバーの溝: 押して 3 px 動かして離す → 1 画面ぶん動く (`u17_b` と同じ配置で `start_sec == 10.0`)。 4 px → 動かない (`0.0`)
  - 時間ルーラー: 押した後にフォーカスを失い、離す → 再生位置も範囲選択も変わらない
  - スライダー (音量): 3 px 動かして離す → クリックとして 1 つの履歴。 4 px → ドラッグとして 1 つの履歴 (値は離した位置)。 押した後・ドラッグになる前にフォーカスを失う → 何も適用しない
  - 既存: `o5_b`〜`o5_g` (レーン)、`pointer_in_one_frame_*` (ルーラー)、`losing_the_window_focus_commits_a_lane_drag`、`losing_the_window_focus_commits_a_slider_drag`、`closing_the_window_commits_the_typed_text_and_the_transaction`、`u5_*`、`u13_*`、`u17_*` は変えない
- [ ] **Step 2: 載せ替える**。 各操作を `EditTool` の実装にし、`handle_input` は当たり判定のあと `ToolMachine::handle` に出来事を渡す
  - `PanelBorderTool` (`panels.rs`。 閾値 0、水平。 `ResizableWidth` の幅の計算は今の式のまま)
  - `ScrollbarTool` (`timeline.rs`。 つまみ・溝のどちらを押したかを持つ。 4 px、水平)、`RulerTool` (`timeline.rs`。 4 px、水平。 離したときに `resolve_gesture` の結果を適用する)
  - `LaneTool` (`timeline.rs` か `app/input.rs`。 4 px、水平。 `uses_transaction` が真。 `can_begin` で押したトラック (`TrackId`) がドキュメントにあり、ソースが登録簿にあることを確かめる。 `on_drag` で `SetOffset` を `update_transaction`。 クリックは再生位置の指定)。 `LaneDragState` と `update_lane_drag`・`finish_lane_drag` はなくなる
  - `SliderTool` (`inspector.rs`。 4 px、水平 (絶対 x)。 `uses_transaction` が真。 `can_begin` は Task 1 の事前の確認。 クリックは `session.apply`)
  - 取り消しの 4 つの経路を `ToolEvent::Cancel` に対応させる: `FocusLost` → 全ツールに `Cancel(Commit)`。 次の押下の前 → レーンに `Cancel(Commit)` (今の `finish_lane_drag`)。 閉じる要求 (`handle_close_request`) → `Cancel(Commit)`。 ドキュメントの差し替え (`reset_for_replacement`) → `Cancel(Discard)`
  - 次の押下の前の扱いは、今の操作ごとの違いを保つ: タイムライン (ルーラー・レーン・スクロールバー) とスライダーは、残っている押下を新しい押下で置き換える (押下を渡す前に、そのツールへ `Cancel(Commit)` を送る)。 パネルの境界は 2 回目の押下を無視する (`ToolMachine` の既定)
  - ドキュメントの差し替えでは、パネルの境界にも `Cancel(Discard)` を送る (今は `apply_view` の `set_width` が境界のドラッグを終わらせる)
  - 閉じる要求では、すべてのツールに `Cancel(Commit)` を送る。 今は、レーンのトランザクションを確定しても押下が残り、確認のダイアログの表示中に動かすと新しいトランザクションが始まる。 これは意図しない挙動なので、載せ替えでなくす (`docs/thoughts/2026-12-11-f017-close-request-cancels-all-tools.md`)。 これを確かめるテストを足す (レーンをドラッグ中に閉じる要求 → 確定して履歴が 1 つ → そのまま動かしても `in_transaction()` が偽で、開始位置補正が変わらない)
  - 4 px の比較は、今と同じく 2 つの x を f64 にしてから引く。 タイムラインのツールには、左端を引いた x (`pos.x - timeline.left()`) の `Pos2` を渡し、距離は `(f64::from(now.x) - f64::from(press.x)).abs()` で求める。 スライダーは絶対 x の `Pos2` を渡す
  - スライダーが 1 回しか始めるのを試さないことのテストを足す: 音量のスライダーを押す → Ctrl+Z でトラックの追加を取り消す → 8 px 動かす → Ctrl+Y でトラックが戻る → さらに 10 px 動かす → 離す。 音量が変わらず、履歴が増えない (今のコードで成功することを、載せ替える前に確かめる)
  - Task 6 の実装で、閉じる要求では、全ツールへの `Cancel(Commit)` のあとに `edit_tool::commit_open_transaction(session)` も呼ぶ形にした (ツールを通さずに始めたトランザクションも確定する。 既存のテスト `closing_the_window_commits_the_typed_text_and_the_transaction` が、テストの側から始めたトランザクションの確定を確かめているため。 本番でトランザクションを始めるのは `ToolMachine` だけなので、保険である)
  - `begin_transaction`・`commit_transaction` を呼ぶのは `ToolMachine` だけにする (vox-app の本番コードで。 閉じる要求の `session.commit_transaction()` は、ツールへの `Cancel(Commit)` に置き換わる)
  - `DragTracker` は、使い手がなくなれば消してよい。 その場合、`interaction.rs` の `DragTracker` の単体テスト (`v9_*`・`v10_*`・`v13_*` など) は、同じ値の確かめを `edit_tool.rs` か各ツールのテストに移す (期待値は変えない。 何をどこへ移したかを報告する)。 残す場合は理由を報告する
- [ ] **Step 3**: Task 5 の `#[expect(dead_code)]` を外す。 `cargo test --workspace` が成功し、既存のテストの期待値に差分がないことを確かめる。 V4 を確かめる
- [ ] **Step 4: コミット** — `refactor: 押す・動かす・離すの 5 つの操作を EditTool に載せ替える` (操作ごとに分ける場合は、操作の名前を入れる)

## 検証コマンド

PowerShell で、リポジトリのルートから実行する。

| ID | 確かめること | コマンド | 期待値 |
| --- | --- | --- | --- |
| V1 | G8: キーの処理が `handle_shortcuts` (`ShortcutTable`) と確認のダイアログの Escape だけにある | `Get-ChildItem crates/vox-app/src -Recurse -Filter *.rs \| Where-Object { $_.FullName -notmatch 'app_tests' } \| Select-String -Pattern 'consume_key\|consume_shortcut\|key_pressed\|matches_exact' \| ForEach-Object { $_.Path \| Split-Path -Leaf } \| Sort-Object -Unique` | `confirm_dialog.rs` と `shortcut_table.rs` だけ |
| V2 | G11: `app.rs` にメニュー・入力処理・ダイアログの本体がない | `@(Select-String -Path crates/vox-app/src/app.rs -Pattern 'fn (handle_input\|handle_shortcuts\|edit_menu_items\|run_edit_action\|show_modals\|input_event\|apply_timeline_edit)\b\|MenuBar::new').Count` | `0` |
| V3 | G9: `Viewport` の型の名前が残っていない | `@(Get-ChildItem crates/vox-app/src -Recurse -Filter *.rs \| Select-String -Pattern '\bViewport\b' -CaseSensitive \| Where-Object { $_.Line -notmatch 'Viewport(Command\|Id\|Event\|Info\|Builder)' }).Count` | `0` |
| V4 | トランザクションの開始と確定が `EditTool` の形の中にある | `Get-ChildItem crates/vox-app/src -Recurse -Filter *.rs \| Where-Object { $_.FullName -notmatch 'app_tests' } \| Select-String -Pattern '\.(begin_transaction\|commit_transaction)\(' \| ForEach-Object { $_.Path \| Split-Path -Leaf } \| Sort-Object -Unique` | `edit_tool.rs` だけ |
| V5 | 変えないファイル | `git diff --name-only origin/main...HEAD -- crates/vox-app/src/messages.rs Cargo.toml Cargo.lock 'crates/*/Cargo.toml'` | 出力なし |
| V6 | G10: テストが減っていない | `cargo test --workspace` の `test result:` の合計 | 変更前 (単体・結合 1465 件、doc 5 件) より多く、`FAILED` がない |

## Review Focus

1. ドラッグの最中にトラックが消える・ドキュメントが差し替わる・ウィンドウを閉じるなどで、トランザクションが開いたまま残る (以後 Undo/Redo が効かず、読み込みが保留され続ける)。 Task 1 の Step 4、Task 5 の取り消しのテスト、Task 6 の Step 1 と既存の `closing_the_window_commits_*`・`losing_the_window_focus_*` が捕らえる
2. 1 フレームに複数の出来事 (押す・動かす・離す) が届いたときに順が崩れる。 既存の `pointer_in_one_frame_*` が捕らえる
3. パネルの境界に 4 px の閾値が入り、小さなドラッグで幅が変わらなくなる。 Task 6 の Step 1 の 3 px のテストが捕らえる
4. Ctrl+Shift+Z などが Ctrl+Z として効いてしまう (egui の `consume_key` は余分な Shift を無視する)。 Task 4 のテストが捕らえる
5. メニューやダイアログを開いている間の押下がタイムラインに届く、または動かす・離すが届かずドラッグが残る。 既存のモーダルのテスト (`u13_*`、`a22_*`) と Task 6 の Step 1 が捕らえる
