# f251 開いている途中の編集を、切り替える前に確かめる 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** プロジェクトを開いている途中に加えた変更を、確認なしに失わないようにし、同じ場所に保存したときは保存した内容を読み直してから切り替える。

**Architecture:** 読み直しは vox-core の `Session` が、保存の成功を受け取った `poll` の中で始める。 切り替えの判断は vox-app が持つ。 app はいつも差し替えを保留し、`poll` の後の 1 か所 (`advance_switch`) で「待つものがないか → 確定 → 変更の有無 → 確認か切り替え」を続けて行う。 vox-core だけを使う側の既定 (保留しなければ `poll` が差し替える) は変えない。

**Tech Stack:** Rust、egui / egui_kittest (依存は足さない。 ADR も要らない)

**Spec:** [design doc](../specs/2026-12-30-edit-during-open-design.md) (挙動の正本)、[f251](../specs/2026-12-30-f251-edit-during-open.md)、Issue #521

## Global Constraints

- 切り替えの確認の文 (このまま): `「song.voxproj」に切り替える前に、今のプロジェクトの変更を保存しますか?` (`song.voxproj` はステータス表示の行と同じ名前。 `?` は半角)。 まだ保存したことのない作業の復旧では `無題`
- ボタンとホバーは `変更を保存しますか?` の画面と同じ (`保存する`、`保存しない`、`キャンセル`、`DISCARD_UNSAVED_HINT`)。 Esc は「キャンセル」と同じ。 `変更を保存しますか?` などほかの文とボタンは変えない
- 変更が残っている = 「未保存の変更がある (`is_dirty`)」かつ「開く前の確認で『保存しない』を選んだ時点の状態 (版と再リンクの回数) と違う」
- 変更の有無を決めてから切り替えるまでに、`poll` も編集も挟まない
- 開くのをやめたことは別に知らせない。 出すのは今の文だけ
- 読み直しは、成功したすべての保存が対象。 復旧で開いているときは対象にしない。 同じ場所かは `project_session::same_folder` で比べる
- 「新規プロジェクト」、開くのと関係のない保存、保存形式、書き出しは変えない。 `docs/design-system.md` も変えない
- 期待値を変えてよい既存のテストは、f251 の `### 以前の feature からの意図した変更` に挙げたものだけ。 ほかに要ると分かったら、変えずに報告する
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側で確かめる。 時間では待たず、`ScriptFs`・`StopHandle` と `poll`・`step_until` で待つ
- コードの識別子は英語、コメントと文書は日本語。 既存のコメントの書き方 (句点の後に空白) に合わせる。 コミットメッセージは `<種別>: <日本語の要約> (#521)`
- 並走するセッションがビルドしている。 途中の確認は `cargo test -p <クレート> <名前>` に絞り、クレート全体のテストは Task の終わりに 1 回だけ流す。 cargo と git は 1 コマンドずつ実行する

## Review Focus

- 保存の成功と、古い読み取りの完了が同じ `poll` に届く。 古い内容に切り替わらない (Task 1)
- 読み直しに替わった直後、止まる途中の古いジョブが残っている。 行が 2 つ出たり、「キャンセル」で古いほうだけが止まったりしない (Task 1)
- 「保存しない」で開き始めた後に開くのをやめ、別の変更を残して、また開く。 前の「保存しない」が効いて、黙って捨てることがない (Task 3)
- 切り替えの確認の「保存する」が失敗して開くのをやめた後、ふつうに保存し直す。 後から切り替わらない (Task 3)
- マウスのボタンを押したまま切り替わる。 押したままの操作が、新しいプロジェクトを変えない (Task 2)

## `## 実装計画で決めること` への答え

| 項目 | 答え |
| --- | --- |
| タスクの順 | Task 1: 読み直し (失敗するテストから)。 Task 2: 判定、確定、確認の画面と、直す既存のテスト。 Task 3: 答えの組み合わせ、待つ画面、復旧、終了のテスト。 Task 4: 文書 |
| 間を空けずに切り替える口 | `Session::can_replace_now()` と `Session::replace_now() -> Vec<SessionEvent>`。 `replace_now` は保留の印を見ずに、その場で差し替える。 app は `VoxApp::new` で `hold_replacement(true)` を 1 回呼び、`poll` に差し替えさせない。 `sync_hold` は要らなくなるので消す |
| 「保存しない」の時点の状態 | app の `Flow::discarded: Option<EditState>`。 `EditState` は vox-core の不透明な値 (版の識別子と再リンクの回数)。 入れるのは、開く前の確認の「保存しない」で開くジョブが始まったときと、切り替えの確認の「保存しない」を選んだとき。 忘れるのは `ProjectSaved` と、`after_poll` の初めに `is_opening()` が偽のとき (切り替わった、失敗した、やめた、行の「キャンセル」をまとめて扱う) |
| 切り替えの確認の「保存する」に続く切り替え | `Operation::Switch` を加え、`Flow::confirm`・`SaveRequest::then`・`Flow::after_save` を今の続きの操作と同じに通す。 保存の後は `after_save` から外すだけで、続く `advance_switch` が初めから決め直す |
| 読み直しを始める場所 | `Session::poll_saves` の `Saved` の処理の終わり。 古いジョブはキャンセルを要求し、終わりを待たずに新しいジョブを始める (同じフォルダの読み書きは `lock_folder` が直列にする)。 読み終えて待っている中身は捨てる。 行を 1 つに保つため、読み直しで替えた古いジョブの識別子を `Session` が覚え、`jobs()` から除く |
| 1 フレームの中の順 | `handle_close_request` → `poll` (保存の結果 → 掃除 → ジョブの結果) → 出来事 → `continue_after_save` → `advance_switch` → `show_waiting_export_question` → 描画 (確認の答え)。 保存の結果をジョブの結果より先に受けるので、同時に届いた古い中身はキャンセル済みとして捨てられる。 保存の結果がジョブの結果の後に届いたら、`can_replace_now` が保存の最中として待たせ、次の `poll` で読み直す。 確かめる組み合わせは、保存と読み終わり (Task 1)、開き終わりと書き出し先の確認、開き終わりと終了、確認を閉じるのと開き終わり (Task 3) |
| 開くのが失敗した結果と保存の成功が同じ `poll` に届く | 失敗をまだ知らせていないので、読み直す。 読み直しの結果で知らせる |
| 描き直しの間隔と `has_running_jobs` | どちらも変えない。 待つものは、保存 (`is_saving`)、掃除 (`has_running_jobs` がすでに数える)、確認の画面 (入力で描き直す) だけで、待つものがなければ同じフレームで決まる。 `wait_jobs` は変えない |
| 補助 `replace_by_opening_a_project` | 確認が出ることを `assert!` し、`click_accesskit()` で「保存しない」を選ぶ (ポインターを動かさず、押したままにできる)。 確認が出ない `panes.rs` は、出ないことを `assert!` する `replace_without_asking` を使う |
| 直すテスト | Task 1 と Task 2 の表。 新しいテストの置き場所は、vox-core が `reload_while_opening_tests.rs`、vox-app が `app_tests/switch_confirm.rs` と `app_tests/switch_waits.rs` |

---

### Task 1: vox-core の読み直し

**Files:**
- Modify: `crates/vox-core/src/session.rs`、`crates/vox-core/src/project_session.rs`、`crates/vox-core/src/job.rs`、`crates/vox-core/src/lib.rs` (テストのモジュールの宣言)
- Test: Create `crates/vox-core/src/reload_while_opening_tests.rs`、Modify `crates/vox-core/src/project_tests.rs` (`s46`)

**Interfaces (Produces):**

```rust
impl Session {
    /// 開いている途中のプロジェクトの名前 (ステータス表示の行と同じ)。 差し替えを待っている間も返す。 開いていなければ `None`。
    pub fn opening_name(&self) -> Option<String>;
}
```

内部: `PendingReplacement` に `name: String` を足す。 `fn reload_opening(&mut self, saved: &Path)` を `poll_saves` の `Saved` の終わりで呼ぶ。 対象は、キャンセルを要求していない、復旧でない `OpenJob` か、`recovered` が `None` の `pending_replacement` で、`same_folder(dir, saved)` のもの。 `JobHost` には、型が `D` でキャンセルを要求していないジョブの識別子と、定義から取り出した値を返す口を足してよい。

- [ ] **Step 1: 問題 2 を再現するテストを書く。** `s46_a_save_waits_for_an_open_job_reading_the_same_folder` の終わりを次の期待値に直す。 保存が読み取りの終わりを待つことの確かめ (`count == 1`、`.tmp` がない) は残す。 名前は `s46_a_save_waits_for_an_open_job_reading_the_same_folder_and_is_read_again` にする

```rust
assert_eq!(project_events(&all_events), vec![saved(&p0), opened(&p0)]);
assert_eq!(rig.volume(), 5.0);
assert!(!rig.session.is_dirty());
```

- [ ] **Step 2: 今開いているプロジェクトを開き直すテストを、新しいファイルに書く** (T16)。 保存が終わる位置は 3 つとし、それぞれ別のテストにする

| テスト | 保存の終わり | 作り方 |
| --- | --- | --- |
| `a_save_after_project_json_was_read_is_read_again` | `project.json` を読んだ後、読み終わる前 | 音源の `OpenRead` で止めて保存を終える |
| `a_save_while_the_result_waits_is_read_again` | 読み終えて待っている間 | `hold_replacement(true)` で待たせて保存し、保留をやめる |
| `a_save_and_the_old_result_arriving_together_reads_again` | 読み終わりと同時 | `poll` を止め、ジョブの結果と保存の結果が両方届いてから 1 回だけ `poll` する |

  どれも、開く前の音量 0.0、途中の編集 5.0。 期待値は、切り替わった後の `volume() == 5.0`、`ProjectOpened` が 1 回、`is_dirty() == false`。 1 つ目では、続けてもう一度保存して開き直しても 5.0 であること
- [ ] **Step 3: 失敗を確かめる。** Run: `cargo test -p vox-core reads_again` などで名前を絞る。 Expected: `left: 0.0, right: 5.0` の形のアサーションで FAIL。 **1 つも失敗しなければ、実装せずに `DONE_WITH_CONCERNS` ではなく `BLOCKED` で報告する** (Issue の決まり)
- [ ] **Step 4: `reload_opening` と `opening_name`、`jobs()` の除外を実装する。** `jobs()` は、読み直しで替えた古いジョブを除く。 覚えた識別子は、そのジョブの結果を受け取ったら消す。 `is_opening` と `has_running_jobs` は変えない
- [ ] **Step 5: 残りのテストを書いて通す** (T17、T18、T19 の vox-core の分)。 すでに動くものは変異で確かめる

| テスト | 確かめること (期待値) |
| --- | --- |
| `saving_as_the_opening_project_reads_it_again` | 別のプロジェクト (音量 3.0) を開いている途中に、上書きつきの名前を付けて保存 (音量 5.0) → 切り替わった後 5.0 |
| `a_path_that_differs_only_in_case_is_the_same_place` | 開くのは `p0.voxproj`、保存は `P0.VOXPROJ` → 読み直す |
| `a_save_to_another_place_does_not_read_again` | 開くジョブを始めた回数 (`started_job_count_for_test(JobKind::OpenProject)`) が 1 のまま、切り替わった後 3.0 |
| `the_row_stays_single_and_restarts_from_zero` | 古いジョブを止めたまま保存を終える → `jobs()` の `OpenProject` は 1 行、名前は `p0.voxproj`、新しい読み取りを `project.json` の前で止めた `percent` は 0 (直前は 50)。 その後は減らない |
| `the_row_of_the_new_reading_can_be_cancelled` | 読み直しの行の `id` で `cancel_job` → `ProjectOpened` は出ず、編集 5.0 が残り、もう一度開ける |
| `a_second_save_during_the_reading_reads_once_more` | 読み直しの途中に 7.0 にして保存 → 7.0 |
| `a_failed_reading_reports_the_same_error` | 読み直しの `project.json` を壊す → `ProjectOpenFailed { CannotOpen }` が 1 回、編集が残る。 フォルダを消す → `FolderNotFound` |
| `a_failed_save_does_not_read_again` | 保存を失敗させる → 開くジョブは 1 回、前に読んだ 0.0 に切り替わる |
| `saving_after_the_opening_ended_does_not_read_again` | 失敗の後、キャンセルを要求した後 (ジョブがまだ止まる途中) の 2 とおり → 開くジョブは 1 回 |
| `a_recovery_is_not_read_again` (`recovery_tests.rs` の補助を使う) | 復旧の途中で元のプロジェクトの場所に保存 → 開くジョブは 1 回、復旧した内容になる |
| `opening_name_*` | 走っている間と待っている間は `s4.voxproj`、保存したことのない作業の復旧は `無題`、開いていなければ `None` |

- [ ] **Step 6:** `cargo test -p vox-core`、`cargo clippy -p vox-core --all-targets -- -D warnings`、`cargo fmt --all` を通す
- [ ] **Step 7: Commit** `fix: 開いている途中のプロジェクトに保存したら読み直す (#521)`

---

### Task 2: 切り替えの判断と確認の画面

**Files:**
- Modify: `crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/project_flow.rs`、`crates/vox-app/src/app/dialogs.rs`、`crates/vox-app/src/app/export_flow.rs`、`crates/vox-app/src/confirm_dialog.rs`、`crates/vox-app/src/messages.rs`
- Test: `crates/vox-core/src/project_tests.rs`、Create `crates/vox-app/src/app_tests/switch_confirm.rs`、下の表の既存のテスト

**Interfaces:**
- Consumes: `Session::opening_name() -> Option<String>` (Task 1)、`abandon_opening`、`commit_work_in_progress`
- Produces:

```rust
// vox-core
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditState { /* 最後に commit した版の識別子と、完了した再リンクの回数 */ }
impl Session {
    pub fn edit_state(&self) -> EditState;
    /// 開き終えた中身があり、保存の最中でも、保存先の掃除の最中でもないか。 保留の印は見ない。
    pub fn can_replace_now(&self) -> bool;
    /// `can_replace_now` なら、保留していてもその場で差し替えて出来事を返す。 そうでなければ何もせず空。
    #[must_use] pub fn replace_now(&mut self) -> Vec<SessionEvent>;
}
// vox-app
pub fn switch_question(name: &str) -> String;                                 // messages.rs
pub fn unsaved_changes(ctx: &egui::Context, question: &str) -> Option<UnsavedChoice>; // confirm_dialog.rs
Operation::Switch                                                             // project_flow.rs
fn advance_switch(&mut self, env: Env<'_>);                                   // project_flow.rs
```

`replace_now` は、`poll` の差し替えの後と同じ後始末 (`settle_waiting`、`advance_recovery`) も行う。

`advance_switch` (本文はこの決まりで 1 つに決まる):

1. `can_replace_now()` が偽、`confirm_open()`、`shutting_down()`、`close_waiting`、`after_save` がある、のどれかなら何もしない
2. `commit_work_in_progress()`
3. `is_dirty() && discarded != Some(edit_state())` なら `confirm = Some(Operation::Switch)`。 そうでなければ `replace_now()` の出来事をすべて `on_project_event` に渡す

答えの扱い:

- 「保存しない」: `discarded = Some(edit_state())` にして、その場で `advance_switch` を呼ぶ (掃除が始まっていて切り替えられなければ、終わった後の `after_poll` が決める)
- 「キャンセル」: `abandon_opening`
- 「保存する」: `then: Some(Operation::Switch)` で今の「保存する」と同じに保存する。 保存に失敗した、保存先を選ばない、上書きを取りやめる、`ProjectSourceNotSaved` のときは、`then` か `after_save` が `Switch` なら `abandon_opening`。 終了を待たせていても (`close_waiting`)、開くのはやめる

そのほか:

- `show_waiting_export_question` は `has_pending_replacement()` の間は出さない
- `sync_hold` とその呼び出しを消し、`VoxApp::new` で `hold_replacement(true)` を呼ぶ
- 開き終わるとすぐ差し替わる、途中の編集を破棄する、と書いたコードのコメントを直す

- [ ] **Step 1:** vox-core に `can_replace_now`・`replace_now`・`edit_state` のテストを書く。 保留中でも `replace_now` で切り替わる。 保存の最中は `can_replace_now() == false` で、`replace_now()` は空を返して中身を残す。 `edit_state` は、編集と再リンクで変わり、Undo で元の版に戻ると等しい。 スタブで RED を確かめて実装する
- [ ] **Step 2:** `switch_confirm.rs` に T1〜T5 の失敗するテストを書く。 場面は、保存済みの `p0` (音量 0.0)、途中の編集 -6.0、開く `other` (音量 2.0)。 開くジョブは音源の `OpenRead` で止める

| テスト | 確かめること |
| --- | --- |
| `t1_an_edit_while_opening_asks_before_switching` | 3 つの入口 (開く…、最近、復旧) で、`「other.voxproj」に切り替える前に、今のプロジェクトの変更を保存しますか?` (復旧は `song.voxproj`、保存したことのない作業は `無題`) が出て、音量は -6.0 のまま。 3 つのボタンと「保存しない」のホバー `保存していない変更は消えて、元に戻せません` |
| `t2_saving_writes_the_edit_and_switches` | 切り替わった後 2.0、`p0` を開き直すと -6.0。 保存先のない場面では、選んだ場所に保存される |
| `t2_discarding_switches_without_saving` | 切り替わった後 2.0、`p0` を開き直すと 0.0 |
| `t3_cancel_and_escape_keep_the_edit` | -6.0 と編集履歴が残り、10 フレーム進めても切り替わらず、もう一度開ける |
| `t4_*` | design doc の表の「保存しない」を選んでいない行を 1 行ずつ。 保存した版の前 (Undo で前の版) と後も確かめる |
| `t5_*` | 同じく「保存しない」を選んだ行を 1 行ずつ |

- [ ] **Step 3:** RED を確かめて実装し、GREEN にする
- [ ] **Step 4: 既存のテストを直す。** 期待値を変えるのは次だけ。 名前は、実際の動きに合わせて直す

| テスト | 直し方 |
| --- | --- |
| `project.rs` `s19_the_open_job_row_and_…` | 切り替えの確認に「保存しない」と答えてから、後半の期待値を確かめる |
| `project.rs` `s30_a_…` | 名前 `zz` が確定して確認が出る。 「保存しない」の後は今の期待値。 新しい名前 `s30_a_replacement_clears_the_selection_and_the_range_after_asking_about_the_input` |
| `autosave.rs` `a31_…`、`a38_…`、`lane.rs` `t13_…` | 確認に「保存しない」と答えてから続ける |
| `tempo_window.rs` `a_replaced_document_drops_the_typed_value` | 打った値が確定して確認が出る。 「保存しない」の後、新しいドキュメントに打った値が入らない。 新しい名前 `a_typed_value_is_committed_and_asked_about_before_switching` |
| `replace_by_opening_a_project` と、f251 に挙げた 11 件 | 補助を上の答えのとおりに直す。 押したままの操作が新しいドキュメントを変えないことの確かめは残す。 `discards`・`does_not_commit` の名前は、`asks_and_leaves_the_new_document_alone` の形に直す |
| `panes.rs` の 1 か所 | `replace_without_asking` に替える |

- [ ] **Step 5:** `cargo test -p vox-core -p vox-app`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all` を通す。 上の表にない既存のテストが落ちたら、直さずに報告する
- [ ] **Step 6: Commit** `fix: 開き終わったら、切り替える前に残った変更を確かめる (#521)`

---

### Task 3: 答えの組み合わせ、待つ画面、復旧、終了

**Files:**
- Test: `crates/vox-app/src/app_tests/switch_confirm.rs`、Create `crates/vox-app/src/app_tests/switch_waits.rs`
- Modify: テストで誤りが見つかったときだけ、Task 2 のファイル

**Interfaces:** Consumes: Task 1 と Task 2 のすべて。

Task 2 の実装ですでに通るテストは、本番コードの 1 か所を変異させて、落ちることを確かめる。

- [ ] **Step 1: T2 の残り、T6〜T9 のテスト** (`switch_confirm.rs`)

| テスト | 確かめること |
| --- | --- |
| `t2_an_analysis_finishing_under_the_question_does_not_change_the_answer` | 確認が出ている間に解析が終わる → 「保存しない」で確認が増えずに切り替わる。 「保存する」では解析の結果も保存される |
| `t5_an_old_discard_does_not_apply_to_the_next_opening` | 「保存しない」で開き、行の「キャンセル」でやめ、別の編集をして保存せずに復旧でない入口から開き直す → 開く前の確認が出て、途中の編集にも切り替えの確認が出る |
| `t6_*` | 解析の結果が開き終わる前に入る → 確認。 入らない → 確認なしで切り替わる。 再リンク → 確認 |
| `t7_*` | 名前の入力 `zz`、BPM の入力 `150`、音量スライダーのドラッグは、確定して確認が出て、「キャンセル」の後も残る。 値を変えていない入力、範囲選択、ループ範囲の端、囲む四角のドラッグだけなら確認なし。 保存で待っている間は、入力とドラッグが続けられ、最後の値で確定する |
| `t8_*` | 「保存する」の保存中に -9.0 → もう一度確認。 2 回目の保存中に -12.0 → もう一度確認。 掃除の間の編集 → 確認。 編集しなければ増えずに切り替わる |
| `t9_*` | 保存の失敗、保存先を選ばない、上書きの取りやめ、音声を入れられない → `is_opening() == false`、編集が残る、エラーの文は今のものだけ (選ばない・取りやめは 0 件)。 その後に Ctrl+S で保存できても切り替わらない。 途中のふつうの保存の失敗 → 開くのは続き、確認が出る |

- [ ] **Step 2: T10〜T15 のテスト** (`switch_waits.rs`)

| テスト | 確かめること |
| --- | --- |
| `t10_*` | 終了の `変更を保存しますか?`、保存先の上書き、書き出し先の上書き、`手で直した音符も補正しますか？` のそれぞれが出ている間は切り替わらず、閉じた後に確認が出る。 変更がなければ閉じた後に切り替わる。 「エラー」のウィンドウが出ていても切り替えの確認が出る |
| `t11_*` | 書き出し先の確認が順番を待っている (同じフレームに届く場合を含む) → 切り替えの確認が先。 「キャンセル」の後に `「mix.wav」はすでにあります。 上書きしますか？` |
| `t12_*` | 復旧の「キャンセル」と保存の失敗 → 元のフォルダの `project.json` が残り、ロックが外れ、次の起動 (新しい `Fixture`) で提案される。 「保存する」「保存しない」 → 復旧した内容 |
| `t13_*` | 復旧の前からの未保存の変更 → 確認。 途中で元のプロジェクトの場所に保存 → 復旧した内容に切り替わる |
| `t14_*` | 終了の「キャンセル」、終了の保存の失敗、保存先を選ばない → 編集が残っていれば切り替えの確認。 「保存しない」で開き始めて終了をやめただけ → 確認なし |
| `t15_*` | 切り替えの確認の間の終了 (ウィンドウ、メニュー) は受け付けず、確認が残る。 「保存する」の保存中の終了 → 切り替わらずに終了する。 保存中に編集もしたら、終了の `変更を保存しますか?` が出る |

- [ ] **Step 3: T16〜T19 の画面の分** (`switch_waits.rs`)

| テスト | 確かめること |
| --- | --- |
| `t16_reopening_the_current_project_switches_to_the_saved_content` | 最近の一覧から今のプロジェクトを開き直す途中に -6.0 にして Ctrl+S → 切り替わった後 -6.0、続けて保存して開き直しても -6.0 |
| `t17_saving_from_the_question_reads_it_again` | 同じ場面で、切り替えの確認の「保存する」 → -6.0 |
| `t17_a_cancelled_quit_after_the_save_reads_it_again` | 終了の保存は成功し、一部の音声を入れられない → 終了せず、保存した内容に切り替わる |
| `t18_*` | 読み直しの間、`プロジェクトを開いています: ` の行が 1 つで `0%`。 「新規プロジェクト」「開く…」「最近使ったプロジェクト」が選べない。 編集すると確認が出る。 行の「キャンセル」で残る |
| `t19_*` | 読み直しの失敗で今の「エラー」の文。 一覧から開いてフォルダが消えていれば、一覧から消すかの確認。 今のプロジェクトに残る |

- [ ] **Step 4:** `cargo test -p vox-app`、clippy、fmt を通す
- [ ] **Step 5: Commit** `test: 切り替えの確認の答え、待つ画面、復旧、終了を確かめる (#521)`

---

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、古いコードのコメント

- [ ] **Step 1:** f251 の `### 文書` に挙げた箇所を、design doc の `## 設計` と実装に合わせる。 行番号は main (e584d3af) のものなので、内容で探す。 `glossary.md` には「切り替えの確認」(`Operation::Switch`、`switch_question`) と「読み直し」(`Session::reload_opening`) を足す
- [ ] **Step 2:** 古い記述が残っていないことを確かめる。 Run: `grep -rnE "sync_hold|確認せずに破棄|確認なしに破棄" crates docs/spec.md docs/tech-spec.md docs/glossary.md`。 Expected: 開いている途中の編集を捨てると書いた行が 0 件
- [ ] **Step 3: Commit** `docs: 切り替えの確認と読み直しを仕様書に反映する (#521)`

## 完了検証

workflow-2 の手順 4 の 4 つに加え、依存を変えていないことを `git diff --stat origin/main -- Cargo.lock` の出力が空であることで確かめる。
