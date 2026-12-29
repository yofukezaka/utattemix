# 書き出しの開始で画面を止めない Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音源や書き出し先が応答しない場所にあっても、書き出しの開始、キャンセル、終了で画面を止めない。 使っている音源を守る確認は減らさない。

**Architecture:** UI スレッドは絶対パスの比較だけを行い、すぐジョブを始める。 ジョブは、場所の問い合わせを別のスレッドに出し、結果とキャンセルの早い方で進む。 上書きの確認が要るときは、決めた内容を `Session` に戻し、出来事で知らせる。

**Tech Stack:** Rust、crossbeam-channel、egui/eframe 0.38.0、egui_kittest

**Spec:** [f221](../specs/2026-12-29-f221-export-start-no-freeze.md)、[design doc](../specs/2026-12-29-export-start-no-freeze-design.md) の `## 設計`、[Issue #482](https://github.com/yofukezaka/utattemix/issues/482) の `## 受け入れ条件` (S1〜S14)

## Global Constraints

- UI スレッドから、書き出し先と音源の場所をファイルシステムに問い合わせない。 `std::path::absolute` による絶対パスの比較だけを行う
- 応答がないことを、使用中でないとみなさない。 時間切れは設けない。 確認は始めと最後の 2 回で、どちらも省かない
- 置き去りにした問い合わせは、一覧のロックを持たず、続きの場所を調べず、後から返っても何も変えない。 レンダリングのワーカープールは使わない
- 置き換えの間は、今と同じく一覧のロックを持つ
- 画面、エラー、ジョブの行の文は変えず、増やさない。 書き出す音を変えない。 依存ライブラリは変えない
- 期待値は literal で書き、本番コードの関数や定数で計算しない。 境界の両側を確かめる。 止まる時点は合図で決め、時間待ちだけに頼らない
- 既存のテストは、Issue の表にあるものだけを、表のとおりに直す。 期待する結果は変えない
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 出来事: `SessionEvent::ExportOverwriteConfirmNeeded { path: PathBuf }`
- 内容の返し方: `Session` が `returned_export: Option<PreparedExport>` に持ち、アプリが `take_returned_export(&mut self) -> Option<PreparedExport>` で受け取る。 次の `start_export` と `cancel_all_and_wait` で捨てる。 プロジェクトの差し替えでは捨てない
- 名前の有無を調べるか: `pub enum ExistingDest { Ask, Overwrite }`。 `start_export(prepared, dest, existing: ExistingDest)`。 `Ask` は、ファイルがあるか調べられなければ知らせて終わる。 `Overwrite` は調べない。 アプリは、`.wav` を足したときだけ `Ask` を渡す
- `FileOps` に足すもの: `fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>` と `fn try_exists(&self, path: &Path) -> io::Result<bool>`。 既定は `RealFileOps`。 `ScriptFs` は `Op::Canonicalize`・`Op::TryExists` を足し、失敗・停止・panic の規則と、呼んだスレッドの記録を持つ。 `ExportFs` は、両方を止める・失敗させる口を持つ
- 問い合わせのスレッド: 新しい `crates/vox-core/src/place_query.rs`。 確認 1 回につきスレッド 1 つ (名前は `export-place-query`)。 `logging::inherit` を通し、panic は捕まえてログに書く。 キャンセルは 20 ms ごとに見る。 やめたら、スレッドと共有する旗を立て、スレッドは場所を 1 つ問い合わせるごとに (鍵を作る途中も) 旗を見てやめる
- 一時ファイルの削除を待つ上限: 500 ms。 過ぎたら置き去りにしてログに書く。 削除のスレッドを作れなければ、消さずにログに書く
- 一覧のロックを取った後にやめたとき: 削除を待つ前にロックを手放す
- 順番を待つ上書きの確認: `ExportFlow::waiting` に置き、`after_poll` の中で、`continue_after_save` の後、`sync_hold` の前に、ほかの確認も復旧の提案もなく、終了の途中でもなければ `pending` に移す。 `after_poll` は描画の前なので、メニューと設定画面のボタンより先に確認が出る。 `waiting` は `confirm_open` に数えない
- 始めの確認の間に一覧が変わったとき: 調べ直さない。 最後の確認が調べ直す
- ジョブのログ: `JobOutcome::Stopped(String)` を足し、`info` で `job stopped` と理由 `overwrite confirmation needed` を書く。 `apply` は呼ぶ
- 「エラー」を前に出す方法: `ErrorWindow` に、設定画面を描いた後の描画で自分の層を `move_to_top` する予約を置き、すぐ次の描画を要求する
- S14: 応答しない場所の問い合わせを置き去りにして `main` から戻る最小のプログラムでは、プロセスはすぐ終わった (応答待ちは 21 秒、終了までは 0.1 秒未満)。 アプリの画面での確認は実機で行い、済んでいなければ PR に書く
- 直すテストと置き場所: 各 Task のとおり

## Review Focus

1. 置き去りの問い合わせが残ったまま、次の書き出しを同じ書き出し先に始める: 前の結果が次に混ざらない
2. 上書きの確認が順番を待つ間に、アプリを閉じる: 確認が出ず、閉じられる
3. 上書きの確認で `上書きする` を押したとき、書き出し先が同じパスで使用中になっていた: エラーが出て、設定画面は開いたまま
4. 最後の確認が止まっている間の、新しい音源の読み込み: 待たされない
5. 最小化中 (描画なし) に結果が届く: 戻したときに確認かエラーが見える

---

### Task 1: ファイル操作の口と、一時ファイルを消す口

**Files:**
- Modify: `crates/vox-io/src/fs_ops.rs`、`crates/vox-io/src/wav_export.rs`、`crates/vox-io/src/lib.rs`
- Modify: `crates/vox-core/src/test_doubles/project_fs.rs`
- Test: `fs_ops.rs`、`wav_export_tests.rs`、`project_fs.rs` のテスト

**Interfaces:**
- Produces: 上の `FileOps::canonicalize`・`try_exists`、`ScriptFs` の規則と `called_from(op, pattern) -> Vec<ThreadId>`、
  `pub fn export_wav_with_remover<E>(fs, dest, spec, body, before_replace, remove_tmp: &dyn Fn(&Path)) -> Result<(), WavExportError<E>>`。 `export_wav` の引数と動きは変えず、中でこれを呼ぶ

- [ ] **Step 1: 失敗するテストを書く**
  - `canonicalize` と `try_exists` の既定が実ファイルの結果を返す (ある、ない)
  - `export_wav_with_remover`: 置き換えの前にやめると、`remove_tmp` が一時ファイルのパスで 1 回だけ呼ばれ、この関数自身は消さない。 成功すると呼ばれない。 本体の失敗でも 1 回呼ばれる
  - `ScriptFs`: 新しい 2 つの操作で、失敗、停止、panic の規則が効き、回数とスレッドを記録する
- [ ] **Step 2: 落ちることを確かめ、実装し、通す**

Run: `cargo test -p vox-io --lib`、`cargo test -p vox-core --lib project_fs`

- [ ] **Step 3: コミットする**

`feat: 場所の問い合わせと一時ファイルの削除を、呼び出し側で差し替えられるようにする (f221)`

### Task 2: 確認をジョブの中に移し、応答を待たずにやめられるようにする

**Files:**
- Create: `crates/vox-core/src/place_query.rs`
- Modify: `crates/vox-core/src/files_in_use.rs`、`export_job.rs`、`job.rs`、`session.rs`、`lib.rs`
- Modify: `crates/vox-app/src/app/export_flow.rs`、`app/project_flow.rs` (コンパイルを通す分だけ。 今の動きを保つ)
- Test: `place_query.rs`、`files_in_use.rs`、`export_job_tests.rs`

**Interfaces:**
- Consumes: Task 1 の口
- Produces: `start_export(&mut self, PreparedExport, PathBuf, ExistingDest) -> Result<JobId, StartExportError>`、`take_returned_export`、`SessionEvent::ExportOverwriteConfirmNeeded`、`ExistingDest`
- 内部: `FilesInUse::is_same_place(&self, dest, also) -> bool` (絶対パスだけ)、`check_unused(...) -> Result<(), LockRefusal>` (1 回だけ比べる)、`lock_unless_used(...)` (比べて、一覧が変わっていれば調べ直す)。 `LockRefusal` に `Failed` (スレッドを作れない、panic) を足し、ジョブは `ExportFailure::Other` にする。 問い合わせの種類 `QueryKind { Existing, FirstCheck, LastCheck, RemoveTmp }` ごとに、テストがスレッドの作成を失敗させられる

ジョブの順は design doc の `### 流れ` の 3〜6 のとおり。 決めた内容は、名前の有無を調べた後に取り出す。 最後の確認かその直後のキャンセルのときだけ、一時ファイルを `QueryKind::RemoveTmp` のスレッドで消す。 それ以外は今と同じくその場で消す。

- [ ] **Step 1: 失敗するテストを書く** (名前に検証項目の番号を付ける)
  - S1: 名前の有無、書き出し先、音源の問い合わせのそれぞれを止める。 `start_export` が戻り、進み具合が 0 のまま、編集と読み込みができ、放すと書き出しが終わる
  - S2・S3: 3 種類 × 始めの確認と最後の確認で止めたまま、`cancel_job` と `cancel_all_and_wait` が、合図を放す前に終わる。 出来事なし、書き出し先は元のまま、次の書き出しと読み込みができる。 後から放しても何も変わらず、続きの音源を問い合わせない (回数で確かめる)。 結果が届いて `poll` の前にキャンセルした場合も、出来事なし
  - S4: 応答する書き出し先では、ジョブの終わりに一時ファイルがない。 削除を止めると、上限で終わり、書き出し先は元のまま。 キャンセルと `cancel_all_and_wait` の両方。 一覧のロックを取った直後のやめ方でも同じで、削除を待つ間に `hold_source_file` が待たされない
  - S5: Issue の音源の種類と書き方の違いのそれぞれで断られ、`canonicalize` と `try_exists` の回数が 0。 `Ask` でも `Overwrite` でも同じ
  - S6・S7: ジャンクションを通る場所は、始めの確認で `SourceInUse`。 音を作る段に進まない。 途中で使用中になると最後の確認で `SourceInUse` になり、一時ファイルが残らない
  - S8: `Ask` で、ある・エラー・スレッドを作れないとき、出来事が 1 つ出て、`take_returned_export` が内容を返し、ファイルは変わらない。 ないときは書き出される。 返った内容を `Overwrite` で始めると書き出される
  - S9: 音源の問い合わせを止めても、`Ask` の出来事が出る。 返った内容を始める前に、その場所が同じパスか別の書き方で使用中になると、上書きしない
  - S10: 始めと最後の確認で、スレッドを作れない・panic のそれぞれが `Other` になる。 エラーで返ったときは、残った鍵が同じなら断り、違えば書き出す
  - 問い合わせを呼んだスレッドが、テストのスレッド (UI) でもジョブのスレッドでもない
  - ログに `job stopped` が出る
- [ ] **Step 2: 落ちることを確かめ、実装し、通す**

Run: `cargo test -p vox-core --lib place_query`、`files_in_use`、`export_job`、`cargo test -p vox-app --bins export`
`files_in_use.rs` の処理を差し込むテストと `x8_the_sources_of_the_content_stay_protected` の後半は、Issue の表のとおりに直す

- [ ] **Step 3: コミットする**

`fix: 書き出し先の確認をジョブの中で行い、応答を待たずにやめられるようにする (f221)`

### Task 3: 画面の流れ

**Files:**
- Modify: `crates/vox-app/src/app/export_flow.rs`、`app/project_flow.rs`、`app/dialogs.rs`、`error_window.rs`、`export_window.rs` (要る分だけ)
- Test: `crates/vox-app/src/app_tests/export.rs`、`edit_during_save.rs`、新しい `app_tests/export_no_freeze.rs`

**Interfaces:**
- Consumes: Task 2 の `start_export`、`take_returned_export`、`ExportOverwriteConfirmNeeded`、`ExistingDest`

- `begin_export` は `try_exists` を呼ばず、足したかどうかを `ExistingDest` で渡す
- 上書きの確認が要る出来事: 終了の途中でなければ、設定画面を開き、`waiting` に置く
- `ExportFailed` の `SourceInUse`: 終了の途中でなければ、設定画面を開き、今と同じ文を出し、「エラー」を前に出す。 ほかの失敗では開かない
- `close_or_wait` と `finish_shutdown` は、`waiting` と `pending` を捨てる

- [ ] **Step 1: 失敗するテストを書く**
  - S1・S2・S3: 問い合わせを止めたまま、設定画面が閉じ、ジョブの行と ④-1 が 0% で、描画と再生と編集が進む。 キャンセルと終了が、合図を放す前に済む
  - S5: 同じパスでは、設定画面が開いたままエラーが出て、確認が出ない。 `.wav` を自分で付けたときと、足したとき
  - S6・S7: エラーが 1 回だけ出て、設定画面が開き、エラーの層が設定画面より前にある。 どちらも閉じていた、前に開いたことがある、エラーが開いていた、の 3 通り
  - S8: 確認が設定画面の上に出る。 `キャンセル` と Esc で設定画面に戻る。 `上書きする` で、確認が繰り返さずに書き出される。 `.wav` で終わる名前では確認が出ない
  - S9: 確認の間に、書き出し先を読み込むと上書きしない (同じパスと、別の書き方)
  - S10: `Other` では設定画面が開かず、今の「それ以外」の文が出る
  - S11: ほかの確認と復旧の提案が開いていれば、閉じた次の描画で出る。 閉じるまでの間は `上書きする` が画面にない。 設定画面で選んでいる値が変わらない。 差し替えの後でも出て、始めた時点の内容を書く。 前の結果の文は始めた時点で消える。 ドラッグと入力の途中は、保存先の上書きの確認と同じ結果になることを、同じ操作で比べる
  - S12: 確かめる間と順番を待つ間は、差し替えも保存に続く新規・開くも進む。 確認が出ている間は待つ。 閉じると決めた後は何も出ない。 確認が出ている間の閉じる操作は受け付けない
  - Review Focus の 2・3・5
- [ ] **Step 2: 落ちることを確かめ、実装し、通す。 Issue の表の既存のテストは、確認が出るのを待つ形に直す**

Run: `cargo test -p vox-app --bins export`、`edit_during_save`。 画面の配置に関わるので、Yu Gothic でも通す

- [ ] **Step 3: コミットする**

`fix: 書き出しの開始で画面を止めず、上書きの確認とエラーを裏の確認の後に出す (f221)`

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、Issue の `### 文書` が挙げるコードのコメント

- [ ] **Step 1: Issue の `### 文書` の表の全行を直す。** 行番号は 9d7f48c の時点なので、内容で探す。 `tech-spec.md` には判断の記録へのリンクを足す。 新しい名前 (`ExistingDest`、`ExportOverwriteConfirmNeeded`、`place_query`) を `glossary.md` に足す
- [ ] **Step 2: 表の各行と、直した場所の対応を報告に書く。 リンク先があることを確かめる**
- [ ] **Step 3: コミットする**

`docs: 書き出しの場所の確認を裏で行うことを、仕様と内部仕様に反映する (f221)`
