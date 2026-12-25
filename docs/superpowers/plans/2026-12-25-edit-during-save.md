# 保存に続く操作の前に、残った変更を確かめる (f187) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 保存の最中の編集が、保存に続く新規・開く・終了で確認なしに消えないようにする。

**Architecture:** 保存の後に続ける操作を `Flow::after_save` の 1 つにまとめ、`after_poll` から呼ぶ `continue_after_save` だけが進める。 進める前に、入力とドラッグを確定し、未保存の変更があれば確認を出し直す。 終了の確認を出し直すときは、vox-core の新しい `Session::abandon_opening` で開くのをやめる。

**Tech Stack:** Rust、egui/eframe、vox-core。 依存は増やさない。

**Spec:** [f187](../specs/2026-12-25-f187-edit-during-save.md)、[design doc](../specs/2026-12-25-edit-during-save-design.md)、[開くのをやめる時点の記録](../../thoughts/2026-12-25-f187-close-while-opening.md)、Issue #409

## Global Constraints

- 続きの操作は 1 つだけ。 決まりの順は「終了を優先 → 新規・開くは 2 つの画面が閉じるまで待つ → 入力とドラッグを確定 → 未保存の変更があれば確認、なければ進む」
- `Session::is_dirty` の判定、確認の画面の文言・ボタン・Esc の働き、保存する内容と形式は変えない。 新しい文言は加えない
- 続きの操作がないふつうの保存では、確認を出さず、入力もドラッグも確定しない
- 期待値を変えてよい既存のテストは `f4_a_replaced_project_closes_the_dialog` だけ。 ほかのテストが落ちたら、期待値を変えずに報告する
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側で確かめる
- 識別子は英語、コメントとテストのメッセージは日本語。 以前の feature doc は変えない
- コミットメッセージは `<種別>: <要約> (#409)` の形で、要約は日本語

## Review Focus

- 出し直した確認の「保存する」の保存が失敗する → 元の操作をやめ、編集が残る (Task 2)
- ウィンドウが最小化されていて描画がない間に保存が終わる → 進まず、描画が戻ると確認が出る (Task 2)
- 終了を選んだふつうの保存が失敗し、入力の途中の値がある → 値が確定し、確認が出る (Task 3)
- 保存が終わったのと同じフレームで閉じる要求が届き、開き終えた差し替えも待っている → 差し替えずに確認が出る (Task 4)
- 開くのをやめた後、同じプロジェクトをもう一度開く → 開ける (Task 1)

## 「実装計画で決めること」への答え

| 項目 | 決定 |
| --- | --- |
| 確定をまとめる関数 | `VoxApp::commit_work_in_progress(&mut self)`。 中身は `commit_pending_input`、`cancel_tools(CancelKind::Commit)`、`edit_tool::commit_open_transaction` の順。 `process_close_request`、`begin_export`、`continue_after_save` の 3 か所が使う。 確認は、今の `request_operation` を使う |
| 続きの操作と待ちの持ち方 | `SaveRequest::then` (「保存する」を選んだ元の操作。 失敗・取りやめで消える) と `Flow::close_waiting` (保存の最中に選んだ終了。 失敗・取りやめでも残る) は今のまま。 `Flow::after_export_question` は `Flow::after_save: Option<Operation>` に替える (保存に成功し、進むのを待っている操作) |
| 同じフレームの順 | 閉じる要求 → `poll` (保存の完了、ジョブの結果、差し替え) → 出来事の処理 → `after_poll` (`continue_after_save`) → 描画 (画面を閉じる操作)。 描画で閉じた画面は、次のフレームの `after_poll` で進む。 続きの操作が残っている間に届いた閉じる要求は、`process_close_request` では決めず、`close_waiting` を立てて同じフレームの `after_poll` に任せる。 このため、そのフレームで届いた解析の結果も数え、確認も 1 回だけになる |
| 開くのをやめる処理 | `Session::abandon_opening(&mut self)`。 動いている `OpenJob` はキャンセルを要求する (復旧のジョブは、結果を捨てたときに今の `recovery_cancelled` が走る)。 待っている差し替えは捨て、それが復旧なら `recovery_cancelled` を呼ぶ。 `WaitingForForcedAutosave` 以降の復旧には触らない |
| `sync_hold` の条件 | 今の条件に、`close_waiting` と、`after_save` があることを加える。 `process_close_request` で `close_waiting` を立てた直後にも `sync_hold` を呼ぶ (同じフレームの `poll` で差し替えないため) |
| 具体値と置き場所 | 各 Task。 音量は、保存済み -3 dB、保存の最中の編集 -6 dB、2 回目の保存の最中の編集 -9 dB |
| `f4_*` の改名 | `f4_a_new_project_waits_until_the_dialog_is_closed` |
| `reset_for_replacement` の `manual_overwrite = None` | 保険として残す。 差し替えは画面が閉じるまで起きないので、ふつうは通らないことをコメントに書く |

---

### Task 1: 開くのをやめる (vox-core)

**Files:**
- Modify: `crates/vox-core/src/session.rs` (`discard_pending_replacement` の近く)
- Test: `crates/vox-core/src/project_tests.rs`、`crates/vox-core/src/recovery_tests.rs`

**Interfaces:**
- Produces: `pub fn abandon_opening(&mut self)`。 開くジョブが動いても待ってもいなければ何もしない。 出来事 (`ProjectOpened`、`ProjectOpenFailed` など) は出さない

- [ ] **Step 1: 失敗するテストを書く** (先に中身が空のスタブを置く)

| テスト | 確かめること |
| --- | --- |
| `abandon_opening_cancels_the_running_open_job` | 開くジョブを読み込みの途中で止めて呼び、再開して終わるまで `poll` する。 ドキュメントと `project_path` は前のまま、`is_opening()` は偽、出来事は空。 その後に同じフォルダを `open_project` すると開ける |
| `abandon_opening_discards_the_waiting_replacement` | `hold_replacement(true)` の間に開き終えて (`has_pending_replacement()` が真) から呼ぶ。 `hold_replacement(false)` の後に `poll` しても差し替わらず、出来事は空 |
| `abandon_opening_ignores_a_failure_of_the_open_job` | `project.json` が壊れたフォルダを開くジョブを止めて呼び、再開する。 `ProjectOpenFailed` が出ない |
| `abandon_opening_keeps_the_folder_of_a_running_recovery` | 復旧のジョブを止めて呼び、再開する。 元のフォルダの中身が同じまま残り、`session.lock` が開放され、`recovery_in_progress()` は偽、`pending_leftover()` は `None` |
| `abandon_opening_keeps_the_folder_of_a_recovery_waiting_to_replace` | 復旧を開き終えて差し替えを待つ間に呼ぶ。 確かめることは上と同じ |
| `abandon_opening_does_nothing_when_nothing_is_opening` | 動いている読み込みのジョブがキャンセルされず、トラックが加わる |

- [ ] **Step 2: RED を確かめる** `cargo test -p vox-core abandon_opening`。 最後の 1 つは、読み込みもキャンセルする変異で確かめる
- [ ] **Step 3: `abandon_opening` を実装する** 上の表の「開くのをやめる処理」のとおり
- [ ] **Step 4: `cargo test -p vox-core` が通ることを確かめる**
- [ ] **Step 5: コミット** `feat: 開くのをやめる処理を加える (#409)`

### Task 2: 残った変更を確かめてから進む (vox-app)

**Files:**
- Modify: `crates/vox-app/src/app/project_flow.rs`、`crates/vox-app/src/app/dialogs.rs` (コメントだけ)、`crates/vox-app/src/app_tests.rs` (`mod`)
- Create: `crates/vox-app/src/app_tests/edit_during_save.rs`
- Test: 上と `crates/vox-app/src/app_tests/overwrite_manual.rs`

**Interfaces:**
- Produces: `Flow::after_save: Option<Operation>`、`fn continue_after_save(&mut self, env: Env<'_>)`

`continue_after_save` の決まり (`after_poll` が、`sync_hold` の前に毎回呼ぶ):

1. 保存の最中か、別のプロジェクトへの上書きの確認 (`flow.overwrite`) の間は、何もしない
2. `close_waiting` なら下ろし、`after_save` を `Close` に替える
3. `after_save` がなければ何もしない。 `Close` 以外で `modal_open()` なら、残したまま待つ
4. `after_save` を取り出し、`request_operation` に渡す

`ProjectSaved` の処理は、`then` を `after_save` に移すだけにし、`perform` を呼ばない。 `process_close_request` は、保存の最中か、`close_waiting` か `after_save` が残っていれば、閉じる要求を取り消し、`close_waiting` を立てて `sync_hold` を呼ぶ (`confirm_open` の判定より後)。 `sync_hold` の条件は上の表のとおり。

- [ ] **Step 1: 失敗するテストを書く** 手本は `export.rs` の `asking_to_overwrite_while_saving` と `project.rs` の `p0_with_stopping_save`。 保存は `ScriptFs` の `stop(Op::CreateNew, "project.json.tmp")` で止める。 5 つの入口 (新規プロジェクト、開く…、最近使ったプロジェクト、メニューの終了、×) を表にして回すヘルパーを置く

| テスト | 確かめること |
| --- | --- |
| `d1_an_edit_during_the_save_asks_again_before_going_on` | 5 つの入口。 保存の最中に -6 dB にすると、保存の後に確認が出る。 数フレーム進めても、フォルダの選択の回数、トラック数、音量、終了の途中かが変わらない |
| `d7_no_change_during_the_save_goes_on_without_asking` | 5 つの入口。 確認なしに、それぞれの操作が進む |
| `d2_saving_again_writes_the_edit_and_goes_on` | 一度も保存していない場合と、保存したことのある場合。 保存先の選択の回数が増えず、進んだ後に保存先を開き直すと -6 dB |
| `d2_discarding_goes_on_and_keeps_the_first_save` | 同じ 2 つの場合。 開き直すと -3 dB (D11 を兼ねる: 1 回目の保存は始めた時点の内容) |
| `d2_cancel_and_escape_stay_and_nothing_runs_later` | 「キャンセル」と Esc、新規・開く・終了。 -6 dB と履歴の数が残り、`Ctrl+S` で保存し直した後も操作が走らない |
| `d3_an_edit_during_the_second_save_asks_again` | 2 回目の保存の最中に -9 dB にした場合は 3 回目の確認が出て、しない場合は進む |
| `a_failed_second_save_drops_the_operation` | 2 回目の保存を失敗させる。 進まず、-6 dB が残り、確認は出ない |
| `d6_new_and_open_wait_for_the_dialogs` | 新規と開く…、2 つの画面。 画面が開いている間は進まず、閉じない。 未保存の変更なしで取りやめると進み、画面を開く前に -6 dB にしていれば閉じた後に確認が出る |
| `d6_overwriting_manual_edits_asks_after_the_dialog` | 「消して補正する」を実行すると確認が出る |
| `d6_closing_asks_before_the_dialogs_and_cancel_returns` | 2 つの画面。 変更があれば終了の確認が先に出て、「キャンセル」で元の画面に戻る。 なければ終了する |
| `d7_a_result_during_the_save_asks_and_an_unfinished_one_does_not` | 保存の最中に音符の解析の結果が入ると確認が出る。 終わっていない読み込みか解析では、確認なしに新規へ進み、結果は入らない |
| `d7_undoing_to_the_saved_version_does_not_ask` | 保存の最中に -6 dB にして「元に戻す」と、確認なしに進む |
| `d8_closing_during_a_plain_save_checks_the_edits` | × とメニューの終了。 終了を選ぶ前の編集と後の編集は確認が出る。 編集なしは終了する |
| `d9_closing_drops_the_new_or_open_operation` | 新規・開く…の保存の最中に終了を選ぶ。 編集なしは終了だけが進む。 編集ありは確認が 1 回出て、「キャンセル」の後も差し替えもフォルダの選択も起きない |
| `d9_a_close_just_after_the_dialog_closes_drops_the_waiting_operation` | 画面を閉じた次のフレームで閉じる要求。 編集ありで、確認が 1 回出て、「キャンセル」の後も新規にならない (編集なしは `export.rs` の既存のテスト) |
| `d9_closing_twice_asks_once` | 終了のための保存の最中にもう一度 ×。 「キャンセル」の後に確認がまた出ない |
| `d10_failure_and_cancel_drop_the_operation_but_not_a_later_close` | 保存の失敗と、別のプロジェクトへの上書きの取りやめ。 元の操作は走らない。 保存の最中に選んだ終了は残り、確認が出る (上書きの確認の画面が出る前に終了を選ぶ)。 上書きの確認の間は進まない |
| `a_save_finishing_without_drawing_still_asks` | 描画なしの処理だけで保存が終わっても進まず、次の描画で確認が出る |

- [ ] **Step 2: RED を確かめる** `cargo test -p vox-app edit_during_save`。 今も通るテスト (変更なしの場合など) は、変異で確かめる
- [ ] **Step 3: 上の決まりを実装する** `sync_hold` の `after_save`・`close_waiting` の条件も入れる。 古くなったコメント (`Flow` のフィールド、`handle_close_request`、`after_poll`、`dialogs.rs`) を合わせる
- [ ] **Step 4: `f4_a_replaced_project_closes_the_dialog` を `f4_a_new_project_waits_until_the_dialog_is_closed` に改名して直す** 保存の後もトラックは残って画面が開いたまま、「キャンセル」の後にトラック数が 0 になる
- [ ] **Step 5: `cargo test -p vox-app` が通ることを確かめる**
- [ ] **Step 6: コミット** `fix: 保存の後に残った変更を確かめてから進む (#409)`

### Task 3: 入力とドラッグの途中を確定する (vox-app)

**Files:**
- Modify: `crates/vox-app/src/app.rs` (`commit_pending_input` の近く)、`crates/vox-app/src/app/project_flow.rs`、`crates/vox-app/src/app/export_flow.rs`
- Create: `crates/vox-app/src/app_tests/commit_after_save.rs` (`app_tests.rs` に `mod`)

**Interfaces:**
- Consumes: Task 2 の `continue_after_save`
- Produces: `VoxApp::commit_work_in_progress(&mut self)`。 `continue_after_save` は、待たないと決めた後、`request_operation` の前に呼ぶ

- [ ] **Step 1: 失敗するテストを書く** 保存を止めて操作の途中にし、保存を終わらせる。 ドラッグは押したままにする。 操作の作り方は、それぞれの既存のテスト (`inspector.rs`、`tempo_window.rs`、`lane.rs`、`timing_drag.rs`、`pitch_move.rs`、`onset_edit.rs`、`curve_draw.rs`、`selection_band.rs`、`loop_range.rs`、`note_selection.rs`) にならう

| テスト | 確かめること |
| --- | --- |
| `d4_a_typed_value_is_committed_and_asked` | トラックの名前、「詳細」の数値、BPM。 確認が出る。 「キャンセル」の後も値が残り、「元に戻す」1 回で前の値に戻る |
| `d4_an_unchanged_or_unreadable_input_is_not_a_change` | 変えていない入力と、読めない数値と BPM。 確認なしに新規へ進む |
| `d5_a_drag_is_committed_and_does_not_continue` | 音量のスライダー、レーン、音符、始まりの線、カーブ。 確認が出て、Esc で閉じた後に押したまま動かしても値が変わらず、離しても履歴が増えない。 「元に戻す」1 回で前の値に戻る |
| `d5_a_press_or_a_returned_drag_is_not_a_change` | 押しただけのスライダーと、元の値に戻したドラッグ。 確認なしに進む |
| `d5_range_drags_are_dropped` | 範囲選択、ループ範囲の端、音符を囲む四角。 確認は増えない。 取りやめて元のままになることは、別の編集 (-6 dB) を加えて確認を出し、「キャンセル」の後に、範囲・ループ範囲・選んでいる音符が押す前と同じことで確かめる |
| `d7_a_result_held_by_a_drag_is_counted` | 元の値に戻したドラッグの間に届いた結果 (解析か読み込み)。 確認が出て、「キャンセル」の後に結果が入っている |
| `d8_closing_during_a_plain_save_commits_later_work` | × を選んだ後に打った名前と、始めたスライダーのドラッグ。 保存の後に確認が出る |
| `d10_a_plain_save_leaves_the_work_in_progress` | 続きの操作なし。 名前の入力は続けて打て、ドラッグは続けて動かせる。 確認は出ない |
| `d10_a_failed_save_leaves_the_work_in_progress` | 新規のための保存の失敗と、別のプロジェクトへの上書きの取りやめ。 確認は出ない。 失敗では入力もドラッグも確定しない。 取りやめでは、押したままのドラッグは確定せず、打っていた値は画面が出た時点で確定して残る (feature doc の `### 保存の失敗と取りやめ`) |
| `d10_a_close_after_a_failed_save_commits_the_input` | ふつうの保存の最中に × を選び、名前を打ち、保存を失敗させる。 名前が確定し、確認が出る |

- [ ] **Step 2: RED を確かめる** `cargo test -p vox-app commit_after_save`。 今も通るもの (`d10_*` の 1・2 番目など) は、いつも確定する変異で確かめる
- [ ] **Step 3: `commit_work_in_progress` を作り、3 か所で使う**
- [ ] **Step 4: `cargo test -p vox-app` が通ることを確かめる**
- [ ] **Step 5: コミット** `fix: 保存に続く操作の前に入力とドラッグを確定する (#409)`

### Task 4: 開くジョブの最中の終了 (vox-app)

**Files:**
- Modify: `crates/vox-app/src/app/project_flow.rs`
- Create: `crates/vox-app/src/app_tests/close_while_opening.rs` (`app_tests.rs` に `mod`)

**Interfaces:**
- Consumes: Task 1 の `Session::abandon_opening`、Task 2・3 の `continue_after_save`

`continue_after_save` で、操作が `Close` で、確定の後に未保存の変更があれば、確認を出す前に `abandon_opening` を呼び、`flow.recent_open` を `None` にする。 保存を挟まない終了の確認 (`process_close_request` の `confirm`) では呼ばない。

- [ ] **Step 1: 失敗するテストを書く** 手本は `project.rs` の `u17_setup`、`autosave.rs` の `a16_start`。 「開くジョブが動いている場合」はジョブを止めたまま、「待っている場合」は `has_pending_replacement()` が真になってから保存を終わらせる

| テスト | 確かめること |
| --- | --- |
| `d13_an_edit_during_the_closing_save_abandons_the_opening` | 動いている場合と待っている場合。 終了 →「保存する」→ 保存の最中に -6 dB → 確認が出る。 「キャンセル」して開くジョブを再開・終了させても、トラックと -6 dB が残り、エラーがなく、`is_opening()` が偽 |
| `d13_closing_during_a_plain_save_abandons_the_opening` | 開くジョブの最中に始めた Ctrl+S の間に ×。 確かめることは上と同じ |
| `d13_without_edits_the_app_closes_without_replacing` | 上の 2 つの入り方と 2 つの場合。 確認なしに終了の途中になり、トラックは前のまま |
| `d13_a_recovery_keeps_its_folder` | 復旧の開くジョブで、動いている場合と待っている場合。 「キャンセル」の後、元のフォルダが残り、同じ保存場所で起動し直すとまた提案される |
| `d13_a_close_in_the_frame_the_save_ends_does_not_replace` | 差し替えを待っている間に、保存を再開してから、描画せずに保存のスレッドが終わるのを待ち、閉じる要求を送って 1 フレーム進める。 差し替わらず、-6 dB が残り、確認が出る |
| `f006_a_failed_closing_save_still_replaces` | 終了のための保存が失敗すると、開き終えたプロジェクトに差し替わる (変えない決まり) |

- [ ] **Step 2: RED を確かめる** `cargo test -p vox-app close_while_opening`。 今も通るものは、`sync_hold` の条件を外すなどの変異で確かめる
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test --workspace` が通ることを確かめる**
- [ ] **Step 5: コミット** `fix: 終了の確認を出し直すときに開くのをやめる (#409)`

### Task 5: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`

直す箇所と内容は feature doc の `### 文書` を正とする。 ほかの箇所は変えない。

- [ ] **Step 1: `docs/spec.md` を直す** 「プロジェクト」の「自動保存を行い、…」の前に、次の項目を足す

```markdown
  - 保存の最中も編集できる。保存するのは、保存を始めた時点の内容。未保存の変更の確認で「保存する」を選んだ後や、保存の最中に終了を選んだ後は、保存が終わってから次の順に確かめて、元の操作（新規、開く、終了）へ進む。
    - 保存の最中に終了を選んでいれば、終了だけを進め、新規・開くはやめる。
    - 新規・開くは、書き出し先の上書きの確認か「手で直した音符も補正する…」の画面が開いていれば、閉じるまで待つ。終了は待たない。
    - 入力の途中の値とドラッグの途中の操作を、その時点の値で確定する。範囲選択、ループ範囲の端、音符を囲む四角のドラッグは取りやめる。
    - 未保存の変更（保存の最中に入った解析などの結果を含む）が残っていれば、`変更を保存しますか?` をもう一度出す。「キャンセル」では、元の操作をやめて今のプロジェクトに残る。残っていなければ、確認せずに進む。
    - プロジェクトを開いている途中に終了を選び、保存の後にこの確認を出すときは、開くのをやめる。復旧の途中なら、自動保存は残り、次の起動でまた提案する。
    - 保存に失敗したときと取りやめたときは、「保存する」を選んだ元の操作をやめる。保存の最中に選んだ終了は、その後に同じ順で確かめて進む。
```

124・181・215・572・711 行の周りは、feature doc の指示のとおりに今の文へ書き足す。

- [ ] **Step 2: `docs/tech-spec.md` の 531・768・810 行を直す** 531 行には、`Flow::after_save` を `after_poll` の `continue_after_save` だけが進めること、決まりの順、差し替えの保留 (`sync_hold`) の条件、`abandon_opening` を書く
- [ ] **Step 3: 直した文が実装と合うことを、コードと照らして確かめる**
- [ ] **Step 4: コミット** `docs: 保存に続く操作の決まりを仕様に書く (#409)`
