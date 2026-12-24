# ← / → とメニューの項目 Implementation Plan (#249)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 選んだ音符の開始位置を ← / → で動かし、止まった理由と結合できない理由を画面に出し、「後ろのつながった音符も選ぶ」「タイミングを元に戻す」「音符を解析値に戻す」をメニューで使えるようにする。

**Architecture:** 動かせる量と理由は、ドラッグと同じ `Session::plan_timing` の計画だけから得る。 結合の計画は「結合できる」「後ろの手で動かした音符が動くためできない」を区別して返し、画面は J ではステータス表示に、メニューではホバーの文に出す。 ステータス表示の文は、出したときの版・選択・表示対象といっしょに持ち、毎フレーム、描く前に比べて消す。

**Tech Stack:** Rust、egui 0.38、vox-core、vox-app (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f122-timing-keys-and-menu.md`。 規則と文の正本は `docs/superpowers/specs/2026-12-22-phase3-timing-edit-design.md` の `## 合意要件`、`### 操作の共通の決まり: 操作の計画`、`### 理由の文の一覧`

## Global Constraints

- ← / → は 10 ms、Shift+← / Shift+→ は 1 ms。 ミリ秒は、音源のサンプルレートで最も近いフレーム数に丸める
- 効く条件は ↑ / ↓ と同じ (`needs_note_selection`、`yields_to_popup`、`repeat`、`in_text_edit: false`、修飾キーは完全一致)。 トランザクションの最中は何もしない
- 解析のフレームの値がないトラックでは、← / → は何もしない (出ている文も変えない)
- 動かせる範囲と理由は `TimingPlan` だけから得る。 画面専用の限界の計算を作らない
- 理由の文は `messages::timing_stop_message` を使い、書き写さない
- 結合できない理由の文は「後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます。」
- メニューの項目の有効・無効と、J が何もしないことは、f120 のまま変えない
- 既存のテストの期待値は、feature doc の `### 以前の feature からの意図した変更` の表と、Task 1 の返り値の型の変更に当たるものだけを変える。 それ以外の理由で落ちたら、直さずに報告する
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない

## Review Focus

- 文が出た後に Undo し、すぐ Redo して同じ版に戻る: 消えた文は出直さない (Task 2)
- ← を押し続けて限界に当たり続ける: 動ける分だけ履歴が増え、当たった後は増えず、文は 1 行のまま (Task 2)
- 解析のフレームの値をまだ読み込めていないトラック: 「タイミングを元に戻す」「音符を解析値に戻す」は使える (Task 4)
- 解析した位置と同じ値を手の値として持つ音符: 「タイミングを元に戻す」を選べる (Task 4)
- 選んだ音符が列の途中と先頭の両方にある、または全部を選んである: 「後ろのつながった音符も選ぶ」が重ねて数えず、加えるものがなければ選べない (Task 4)

## `## 実装計画で決めること` への答え

- **操作の名前:** `ShortcutAction::{MoveNotesEarlier, MoveNotesLater, MoveNotesEarlierFine, MoveNotesLaterFine}` (←、→、Shift+←、Shift+→)、`NoteMenuAction::{SelectConnected, ResetTiming}`、`EditAction::ResetNotesToAnalysis`
- **処理を置くファイル:** ← / → と文の持ち方は新しい `crates/vox-app/src/app/timing_nudge.rs`。 元に戻す 2 つは `app/note_ops.rs` の `SelectedOperation` に足す。 選択を加える計算は `selection.rs`
- **理由の文の持ち方:** `VoxApp::operation_notice: Option<OperationNotice>`。 文、版 (`Arc<Document>`)、表示対象、選んだ音符の識別子を持つ。 版は `Arc::ptr_eq` で比べる。 起点だけの変化では消さない
- **消す判定の場所:** `draw` の、ステータス表示を描く直前。 違えば `None` にして捨てる (隠すだけにしない)
- **行の位置:** ステータス表示の、プロジェクトの名前の行のすぐ下。 パネルは下端に付いて上へ伸びるので、ここに足すと、ジョブの行の「キャンセル」の画面上の位置が動かない
- **結合できない理由の返し方:** `Session::plan_merge` の返り値を `Option<MergeDecision>` に変える。 別の口を足すと、画面が同じ計画を 2 回作るか、覚え (`PlanMemo`) を 2 つ持つことになるため。 `None` は今までどおり「まとめられる列がない、ほかの原因でできない」とする
- **`None` を期待する f120 のテスト:** 「結合できない配置」のものは `Some(MergeDecision::MovesHandPlacedNote)` に、列がない・フレームの値がない・知らないトラックのものは `None` のままにする
- **具体値とテストの置き場所:** 各 Task

---

### Task 1: 結合の計画が、結合できない理由を返す (vox-core)

**Files:** Modify: `crates/vox-core/src/split_merge_plan.rs`、`session.rs`、`lib.rs`、`split_merge_plan_tests.rs`、`crates/vox-app/src/app/note_ops.rs` (コンパイルを通す分だけ。 画面の動きは変えない)

**Interfaces:**
- Produces (`vox_core` から公開する):
  ```rust
  /// 結合の計画の結果。
  #[derive(Debug, Clone, PartialEq)]
  pub enum MergeDecision {
      /// 結合できる。 適用するコマンド。
      Merge(Command),
      /// まとめられる列はあるが、後ろの手で決めた音符が値の位置から遠ざかるため、結合できない。
      MovesHandPlacedNote,
  }
  pub fn plan_merge(&self, track: TrackId, notes: &[NoteId]) -> Option<MergeDecision> // Session
  ```

決まり: `MovesHandPlacedNote` を返すのは、`merge_run` が規則 1〜4 も「結合の例外」も満たせなかったときだけとする。 `merge_run` の中の `?` (列が見つからない、材料を作れない、長さを表せない) と、最後の `merge_notes` が作れないときは `None` のままにする。 判定の順と、返すコマンドは変えない。 結合できない列が見つかったら、残りの列は調べない。

- [ ] **Step 1:** 型とスタブを置き、テストを直す (K12 の計画の分)
  - 「結合できない配置」の場面 (`before_the_end`、`before_an_unstretchable_note`、`hand_less_run_before_the_end`、`two_hindered_runs`、`hindering_note_heads_another_run`、総当たりの `clear_until_mergeable`) は `MovesHandPlacedNote`
  - 遠ざかる量が 0 の場面は `Merge`、1 フレームの場面は `MovesHandPlacedNote`
  - 列が 0 個 (1 つだけ選ぶ、間が 1 フレーム)、手で決めた音符があってフレームの値がない、知らないトラック、カラオケは `None`
  - 列が 2 つで片方だけがこの配置に当たるとき、当たる列が前でも後ろでも `MovesHandPlacedNote`
  - `two_hindered_runs`: R を 1 つ消しても `MovesHandPlacedNote`、2 つ消すと `Merge`
- [ ] **Step 2:** `cargo test -p vox-core split_merge` で、直したテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する。 `Session::plan_merge` と `plan_merge` の説明も直す
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-core`、`cargo test -p vox-app split_merge` が通る
- [ ] **Step 5:** `feat: 結合の計画が、結合できない理由を返す (#249)` でコミットする

---

### Task 2: ← / → と、止まった理由の行 (vox-app)

**Files:** Create: `crates/vox-app/src/app/timing_nudge.rs`、`crates/vox-app/src/app_tests/timing_nudge.rs`。 Modify: `shortcut_table.rs`、`app/input.rs`、`app.rs`、`status.rs`、`messages.rs` (コメントだけ)、`app_tests.rs`

**Interfaces:**
- Consumes: `Session::plan_timing(track, &[NoteId], TimingEdit::Move) -> Option<TimingPlan>`、`TimingPlan::step(i64) -> TimingStep { delta, command, stop }`、`messages::timing_stop_message(TimingStop) -> &'static str`、`VoxApp::selected_notes_of_target()` (`note_ops.rs`。 `pub(super)` にする)
- Produces:
  - `timing_nudge.rs`: `pub(super) struct OperationNotice`、`fn nudge_frames(milliseconds: u32, sample_rate: u32) -> i64` (最も近い整数。 ちょうど中間は切り上げ)、`VoxApp::nudge_selected_notes(&mut self, action: ShortcutAction)`、`VoxApp::set_operation_notice(&mut self, text: Option<&'static str>)` (今の版・表示対象・選んだ音符といっしょに持つ。 `None` は消す)、`VoxApp::drop_stale_operation_notice(&mut self)`
  - `status::show` の引数に `operation_notice: Option<&str>` を足す

決まり:
1. 表の 4 行は、↑ / ↓ の行と同じ欄の値にし、↑ / ↓ の 6 行のすぐ後に置く
2. `nudge_selected_notes`: トランザクションの最中、選んだ音符がない、計画が `None` のときは、何も変えずに戻る。 そうでなければ、`step(±量)` のコマンドがあれば `Session::apply` で適用し、**適用した後に** `set_operation_notice(step.stop.map(timing_stop_message))` を呼ぶ
3. 伸び縮みの警告は出さない

- [ ] **Step 1: スタブを置き、落ちるテストを書く。** 場面は `app_tests/timing_drag.rs` の `timed`・`hand`・`voiced`・`timing_of`・`resolved`・`touching`・`hand_third` などを `pub(super)` にして使う (48000 Hz、1 ms = 48 フレーム、曲は 10 秒)
  - `nudge_frames`: (10, 48000) → 480、(1, 48000) → 48、(10, 44100) → 441、(1, 44100) → 44、(10, 22050) → 221、(1, 22050) → 22、(10, 11025) → 110
  - K1: 1000〜1300 の音符で → は (1010 ms, 300 ms)、← は (990, 300)、Shift+→ は (1001, 300)、Shift+← は (999, 300)。 44100 Hz の場面で Shift+→ が +44 フレーム、→ が +441 フレーム。 離れた 2 つを選ぶと、どちらも +10 ms
  - K2: 1 回で履歴が 1 増え、Undo で `timing.manual` が `None` に戻る。 繰り返しの押下 (`repeat: true` のイベント) 3 回で履歴が 3 増え、+30 ms
  - K3: `app_tests/pitch_move.rs` の ↑ / ↓ の効かない条件のテストと同じ場面 (選択なし、文字の入力中、下段がミキサー、メニューが開いている、ドラッグの最中) で、版と履歴が変わらない。 Ctrl+→、Alt+→、Ctrl+Shift+→、Alt+Shift+→ でも変わらない。 補正率のスライダーにフォーカスして → を押すと、音符を選んでいれば音符だけが +10 ms 動いて 80 のまま、選んでいなければ 81 になり版は変わらない (Shift+→ も、選んでいるときに 80 のまま)。 解析のフレームが `None` の場面で変わらない
  - K4・K5: [1000–1300、1300–1600、1600–1900 (手: 1600, 300)] で 2 を選ぶ。 範囲の端は開始 1500 ms。 → を 20 回で 1500 ms に着き、文は出ない (残りが量ちょうど)。 21 回目は履歴が増えず、3 の文が出る (残りが 0)。 端までの残りが 479 フレームの場面では、1 回で 1500 ms に着いて履歴が 1 増え、同じ文が出る (1 フレーム小さい)。 前へは 200 ms で 5 の文
  - K5 の 13: `timing_drag.rs` の D12 の 13 の「前の」「後ろの」「途中で跳ぶ手前」の場面を使う。 動かせない場面では、→ と ← で履歴が増えず、前後に合う文が出る。 途中で跳ぶ場面では、Shift+→ か → を繰り返して跳ぶ手前で止まり、13 の文が出る。 原因が 1、2、4、6、8、9、10 の文も、同じ表の場面を使い、キーで 1 回ずつ出す
  - K6: 文が出た後、反対の向きのキーで動くと消える。 別の理由になるキーで置き換わる。 Undo、別の音符のクリック、Esc、別のトラックを選ぶ、のそれぞれで消える。 1 フレーム小さい場面 (動いて、かつ文が出る) で、次のフレームを数回描いても残る。 Undo してすぐ Redo しても出直さない。 起点だけが変わっても残る
  - `status::show` の行がプロジェクトの名前のすぐ下に出て、ジョブの行の「キャンセル」の画面上の位置が変わらない。 ボーカル編集の縦位置が動かない (`extra_rows_height` に数える) ことを、`pitch_centering.rs` の既存の形で確かめる
  - `shortcut_table.rs` の意図した変更の 3 つのテストを、feature doc の表のとおりに直す
- [ ] **Step 2:** `cargo test -p vox-app timing_nudge` と `shortcut` で、アサーションで落ちることを見る
- [ ] **Step 3:** 実装する。 表と `consume_vocal_editor`、`handle_shortcuts` の説明のコメントと、`messages.rs` の「これから加える」も直す
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 5:** `feat: ← / → で音符の開始位置を動かし、止まった理由をステータス表示に出す (#249)` でコミットする

---

### Task 3: 結合できない理由の文 (vox-app)

**Files:** Modify: `app/note_ops.rs`、`app/menu.rs`、`app.rs` (`show_note_menu`)、`note_menu.rs`、`menu_items.rs`、`messages.rs`。 Test: `app_tests/split_merge_mute.rs`、`messages.rs`

**Interfaces:**
- Consumes: Task 1 の `MergeDecision`、Task 2 の `set_operation_notice`
- Produces:
  - `messages.rs`: `pub const MERGE_REFUSED_MESSAGE: &str`
  - `menu_items.rs`: `pub fn item_with_hint(ui, label: &str, enabled: bool, shortcut: Option<String>, disabled_hint: Option<&str>) -> bool`。 無効のときだけ、`disabled_hint` を `on_disabled_hover_text` で出す。 `item` は `None` を渡して呼ぶ
  - `note_ops.rs`: `PlanMemo<R, P>` (`P: Clone` は計画の結果の型)、`VoxApp::merge_refusal(&self) -> Option<&'static str>`
  - `NoteMenuState::merge_refusal: Option<&'static str>`

決まり: J は、計画が `MovesHandPlacedNote` のときだけ `set_operation_notice(Some(..))` を呼ぶ。 `None` のときと、トランザクションの最中は、出ている文を変えない。 結合できたときは版が変わるので、消す処理を足さない。 メニューから結合できない項目は押せないので、メニューの経路ではステータス表示に出さない。 J は `run_edit_action` を通るので、入力中の欄を確定した後の版で文を持つ。

- [ ] **Step 1: 落ちるテストを書く** (K12)。 場面は `unmergeable_scene` (`middle` が 36480、17281、17280) と `apart_scene`
  - J: 36480 と 17281 で文が出て、版と履歴が変わらない。 17280 では結合でき、文は出ない
  - ← / → の文が出ているときに J で置き換わる。 J の文の後に ← / → で置き換わる。 Undo・選択の変更・トラックの変更で消える
  - 「結合」と「音符を結合」は無効のままで、ポインターを重ねると同じ文が出る。 重ねなければ出ない
  - R を選んでいる場合 (`apart_scene` の `attached` の両方) と、列に手で決めた音符がない場合 (`apart_scene`) でも出る
  - 結合できる選択、1 つだけの選択、間が 1 フレームの選択、解析のフレームの値がない (`m9_` の場面) では、J でもホバーでも出ない。 J では、先に出ていた ← / → の文も残る
  - 計画の覚えの既存のテスト (`the_plan_is_kept_while_nothing_changes`) が、できない結果でも作り直さないことを確かめたままである
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 5:** `feat: 結合できない理由を、ステータス表示とホバーの文に出す (#249)` でコミットする

---

### Task 4: 選択を加える項目と、元に戻す 2 つの項目 (vox-app)

**Files:** Modify: `selection.rs`、`note_menu.rs`、`app.rs` (`show_note_menu`)、`app/note_ops.rs`、`app/menu.rs`。 Test: `selection.rs`、`app_tests/split_merge_mute.rs`、`app_tests/menu.rs`、`app_tests/pitch_move.rs` (`NOTE_MENU_LABELS`)、新しい `app_tests/timing_menu.rs`

**Interfaces:**
- Consumes: `Command::ResetNoteTimings { track, notes }`、`Command::ResetNotesToAnalysis { track, notes }` (どの音符も変わらなければ `apply_to` が `None`)、Task 2・3 の文
- Produces:
  - `selection.rs`: `NoteSelection::connected_after(&self, document: &Document) -> Vec<NoteId>` (加える音符だけ。 元音源時刻の順)、`NoteSelection::extend_connected(&mut self, document: &Document)` (起点と `target` は変えない)
  - `NoteMenuAction::{SelectConnected, ResetTiming}`、`NoteMenuState::{can_select_connected, can_reset_timing}`
  - `SelectedOperation::{ResetTimings, ResetToAnalysis}`、`VoxApp::{reset_selected_timings, can_reset_selected_timings, reset_selected_notes_to_analysis, can_reset_selected_notes_to_analysis}` (今の無音化と同じ形)
  - `EditAction::ResetNotesToAnalysis`

決まり:
1. つながりは、元音源時刻の順で続く 2 つの音符の、前の `src.end` と次の `src.start` が等しいこと。 フレーズは見ない。 前から 1 回たどり、前の音符が選ばれているか加えたもので、つながっていれば加える
2. 音符のメニューの並び (「/」は区切り): 「ここで分割」「結合」/「後ろのつながった音符も選ぶ」/「音高を元に戻す」「タイミングを元に戻す」「描いたカーブを消す」/「無音にする」「無音を解除」。 `note_menu.rs` の先頭の説明も直す
3. 「音符を解析値に戻す」は、いつも無効の項目から外す。 キーの表記は出さない

- [ ] **Step 1: 落ちるテストを書く**
  - K7 (`selection.rs`): [10–20、20–30、30–40、間 1、41–51、51–61] で 1 を選ぶと 2・3 が加わり、4 は加わらない。 1 と 4 を選ぶと 2・3・5。 2 だけを選ぶと 3 だけ (前へは加えない)。 フレーズの境が 2 と 3 の間にあっても同じ。 `src` の順とフレーズの並びが違っても同じ。 起点が残る
  - K8 (画面): 3 を選ぶ、全部を選ぶ、で項目が無効。 使った後も版・履歴・起点が変わらず、もう一度開くと無効
  - K9 (画面): [手で (1100 ms, 300 ms) にして音高も手で直した音符、手で動かした別の音符] の前者だけを選んで使うと、前者の `timing.manual` だけが `None` になり、`center.manual` と、後者の値が残る。 履歴が 1 増え、Undo で戻る。 値を持つ音符がない選択では無効、混ざった選択では有効。 解析した位置と同じ手の値でも有効。 解析のフレームの値がない場面でも使える
  - K10 (画面): 音高 (手と補正)・揺れ・ふらつき・カーブ・無音・タイミングをすべて変えた音符が、解析した値に戻る。 履歴が 1 増え、Undo で戻る。 `center.auto` だけを持つ音符でも有効。 何も変えていない音符では無効で、押しても変わらない。 分割した音符と、`boundaries_edited` が真で解析と違う `src` を持つ音符は、`src` と印が残り、白い線 (`manual_line_ranges`) も残る。 解析のフレームの値がない場面でも使える
  - K12 の続き: 結合できない場面で R を選んで「タイミングを元に戻す」を使うと、1・2 を選び直して J で結合できる。 `two_hindered_runs` (vox-core のテストの曲) を 48 倍にした画面の場面で、R を 1 つ戻しても J で同じ文が出て、2 つ目を戻すと結合できる
  - 意図した変更の 3 つ (`DISABLED_ITEMS`、メニューの並び、`NOTE_MENU_LABELS`) を直す
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 5:** `feat: つながった音符の選択と、タイミングと解析値に戻す項目をメニューに加える (#249)` でコミットする

---

### Task 5: 文書

**Files:** Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md` (← / → やメニューを「まだ使えない」と書く所があるときだけ)

- [ ] **Step 1:** feature doc の `### 文書` に挙げた箇所を、1 つずつ実装に合わせて直す (K11)。 文はコードの文字列と 1 字ずつ一致させる。 次も直す
  - `docs/spec.md` の理由の文の表の「操作」の列に ← / → を足す。 ドラッグだけと書いてある、動かせる範囲・手で動かした音符・解析の結果を読み込めていないトラックの箇条を、← / → にも当たるものは合わせる
  - `docs/tech-spec.md` と `docs/glossary.md` の「← / → の f122 も同じ対応を使う」を、使っている事実の書き方にする
  - `docs/glossary.md` に `MergeDecision`、`OperationNotice`、加えた操作の名前を足す
- [ ] **Step 2:** `docs/` とコードのコメントを `f122`、`#249`、「まだ」、「これから」で検索し、古くなった記述が残っていないことを見る (発音位置の修正など、ほかの feature の分は残す)
- [ ] **Step 3:** `cargo fmt --all -- --check` と `cargo test -p vox-app` が通る
- [ ] **Step 4:** `docs: ← / → とメニューの項目を仕様書に書く (#249)` でコミットする
