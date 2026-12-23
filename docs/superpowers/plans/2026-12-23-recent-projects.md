# 最近使ったプロジェクト Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「ファイル」メニューの「最近使ったプロジェクト」から、保存か開いたプロジェクトを新しい順に 10 件まで開けるようにする (Issue #280、f150)。

**Architecture:** vox-io の `read_project` が「フォルダがない」を `OpenError::FolderNotFound` として返し、vox-core の `ProjectOpenFailure::FolderNotFound` に写す。一覧のモデルとファイルの形と書き込みのワーカーは vox-core の新しいモジュール `recent_projects.rs` が受け持つ。`Session` がそれを持ち、保存と開くの成功で加え、App に一覧と操作の口を出す。vox-app は、メニューのサブメニュー、確認の後に続ける操作、見つからないときの確認を作る。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest、serde_json、crossbeam_channel (どれも導入済み。依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f150-recent-projects.md` (feature doc)、`docs/superpowers/specs/2026-12-22-phase3-export-help-design.md` の `### 最近使ったプロジェクト`・`### 文言`・`### 文書と ADR`

## Global Constraints

- 保存先は設定フォルダ (`SessionConfig.settings_dir`、本番は `%LOCALAPPDATA%\Utattemix\`) の `recent_projects.json`。形は `{"version": 1, "projects": [{"path": "<フォルダの絶対パス>"}, ...]}` (新しい順)
- 件数の上限は 10 (`MAX_RECENT_PROJECTS = 10`)
- 同じプロジェクトかどうかは `folder_key` (`crates/vox-core/src/project_session.rs:56`) の規則で決める。すでにあれば先頭へ移し、パスは新しい方にする
- 加えるのは、保存 (名前を付けて保存を含む) の成功と、開く (編集履歴なしを含む) の成功だけ。自動保存、異常終了からの復旧、失敗、取りやめでは加えない
- 読むときの規則: 知らないキーは無視する。形の違う要素と 10 件を超える分は読み飛ばす。ファイルがない・読めない・JSON が壊れている・`version` か `projects` がないか形が違う (`version` が 1 以上の整数でない場合を含む) ときは空の一覧とし、次に加えるときに書き直す。`version` が 1 より大きいときは空の一覧とし、そのファイルには書かない (`一覧をすべて消す` でも書かない)。そのときの一覧はメモリの中だけで持つ
- 書き込みはワーカーで「ファイルを読み直す → 操作を当てる → 一時ファイル → リネーム」。書き込みの後は、読み直した内容を合わせた一覧を画面に出す。失敗はログだけに残し、書けなくても閉じるまでは画面の一覧に出す
- 一覧の変化で `settings.json` とプロジェクトのファイルを変えない。ネットワークには何も送らない
- 文言 (design doc の `### 文言`。全角の括弧と句点もこのまま):
  - 項目: `<フォルダの名前>`。同じ名前 (大文字と小文字を区別しない) が 2 つ以上あれば、それらのすべてを `<フォルダの名前>（<場所>）`
  - 空: `最近使ったプロジェクトはありません` (選べない)
  - 最後: `一覧をすべて消す`
  - 見つからない (一覧から): `「<パス>」が見つかりません。 移動したか、外付けのドライブを外していないか確かめてください。 一覧から消しますか？`。ボタンは `一覧から消す`・`残す`
  - 見つからない (「開く…」から): `「<パス>」が見つかりません。 移動または削除されていないか確かめてください。`
- 「フォルダが見つからない」は、フォルダそのものがないときだけ。フォルダはあるが `project.json` がない・壊れているときは今の `CannotOpen` のまま。異常終了からの復旧の失敗は、今の種類と文のまま
- 依存は足さない。コミットメッセージは `<種別>: <日本語の要約>` で、末尾に空行と `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`

## 計画で決めたこと (feature doc の `## 実装計画で決めること`)

1. **確認の後に続ける操作のパス:** `Operation` から `Copy` を外して `Clone` にし、`Operation::OpenRecent(PathBuf)` を足す。`request.then == Some(Operation::Close)` のような比較は `matches!` に替える
2. **長いパスの省き方:** 場所 (`<場所>`) はフォルダの親のパスとする。60 文字 (char) を超えるときは、先頭の要素 (ドライブ、例 `C:\`) + `…\` + 末尾の要素から、全体が 60 文字以内に収まるだけを残す。末尾の 1 要素だけで 60 文字を超えるときは、その要素の末尾 59 文字の前に `…` を付ける。関数は `fn elide_location(path: &Path, max_chars: usize) -> String` (vox-app)
3. **書き込みの部品の共有:** `settings_store.rs` の一時ファイルとリネームの部分を、`pub(crate) fn write_file_atomically(fs: &dyn SettingsFs, dir: &Path, file_name: &str, bytes: &[u8]) -> io::Result<()>` に切り出し、`write_settings` と最近使ったプロジェクトの両方が使う。fs の差し替えは今の `SettingsFs` を使う。一時ファイル名は `<file_name>.<pid>.<連番>.tmp` とし、連番はプロセスの中の `AtomicU64` から取る (同じプロセスに 2 つの書き手がいても重ならない。P10 のテストに要る)
4. **終了のときに待つ時間:** `SettingsWriter` と同じく、Drop で依頼の口を閉じてワーカーを join する (上限なし)。書くのは 10 件の小さなファイルで、置き場所はローカルの `%LOCALAPPDATA%` である
5. **P10 の再現:** 同じ設定フォルダに 2 つの `RecentProjectsWriter` (別の `RecentProjects` を持つ 2 つのアプリに見立てる) を作り、順に `Add(A)`、`Add(B)` を当てて、ファイルに B, A の 2 件が残ることを確かめる
6. **具体値と置き場所:** 各タスクのテストに書く

## Review Focus

1. 保存の途中に `一覧をすべて消す` を選んでも、保存が終わった後に一覧が空のまま (保存の成功で加わるのは保存したプロジェクトの 1 件だけ) であること
2. 一覧から開いて見つからず、確認が出ている間に、別のプロジェクトを開いたり保存したりできないこと (確認はモーダルとし、今の `modal_open()` に含める)
3. 名前を付けて保存で新しい場所に保存したとき、前の場所の項目が残り、新しい場所が先頭になること
4. 未保存の変更があるまま一覧から選び、`保存する` → 保存の成功 → 開く、の順で、保存したプロジェクトが先頭に加わった後に、開いたプロジェクトがさらに先頭に来ること
5. 書けないフォルダ (create_dir_all が失敗する) で、起動・保存・開くのどれもエラーのウィンドウを出さず、閉じるまで一覧に出ること

---

### Task 1: 「フォルダが見つからない」を開く失敗の種類に加える

**Files:**
- Modify: `crates/vox-io/src/project.rs` (`OpenError`、`read_project`)
- Modify: `crates/vox-io/src/project_tests.rs` (`s9_a_folder_without_project_json_cannot_be_opened`)
- Modify: `crates/vox-core/src/project_session.rs` (`ProjectOpenFailure`、366-371 行の写し)
- Modify: `crates/vox-app/src/messages.rs` (`open_failure_message`)
- Test: 上の各ファイルのテストと、vox-core の開く・復旧のテスト

**Interfaces:**
- Produces: `vox_io::OpenError::FolderNotFound`、`vox_core::ProjectOpenFailure::FolderNotFound`。Task 4 が使う

- [ ] **Step 1: 失敗するテストを書く**
  - vox-io: `s9_a_folder_without_project_json_cannot_be_opened` の後半 (`missing.voxproj`) の期待を `Some(OpenError::FolderNotFound)` に変える。前半 (`empty.voxproj`) は `CannotOpen` のまま
  - vox-io: 新しいテスト `s9_a_folder_that_exists_with_a_broken_project_json_is_cannot_open` (フォルダはあり、`project.json` が `{` だけ → `CannotOpen`)
  - vox-core: 存在しないフォルダを `Session::open_project` で開くと `SessionEvent::ProjectOpenFailed { failure: ProjectOpenFailure::FolderNotFound, .. }` が出るテスト
  - vox-core: 異常終了からの復旧で、自動保存のセッションフォルダが消えていたときは今までどおり `RecoveryBroken` になるテスト (既存のテストがあればそれを確かめるだけでよい)
  - vox-app: `open_failure_message(Path::new(r"C:\a\b.voxproj"), &ProjectOpenFailure::FolderNotFound)` が `「C:\a\b.voxproj」が見つかりません。 移動または削除されていないか確かめてください。` になるテスト
- [ ] **Step 2: テストが落ちることを確かめる** (`cargo test -p vox-io s9_`、`cargo test -p vox-core`、`cargo test -p vox-app messages`)
- [ ] **Step 3: 実装する**
  - `read_project` で `project.json` を読めなかったときだけ、`fs.metadata(dir)` が `io::ErrorKind::NotFound` を返すなら `FolderNotFound` を返す。そうでなければ `CannotOpen`。読めたときは `metadata` を呼ばない
  - `ProjectOpenFailure` に `FolderNotFound` を足し、`OpenError::FolderNotFound` から写す。復旧の経路 (`recovery_failed`) は `NewerVersion` 以外を `RecoveryBroken` にする今の規則のままとする (`FolderNotFound` も `RecoveryBroken` になる)
  - `open_failure_message` に文を足す
- [ ] **Step 4: テストが通ることを確かめる** (`cargo test -p vox-io`、`cargo test -p vox-core`、`cargo test -p vox-app`)
- [ ] **Step 5: コミット** `feat: 開くときにフォルダが見つからないことを区別する`

### Task 2: 一覧のモデルとファイルの形と書き込みのワーカー (vox-core)

**Files:**
- Create: `crates/vox-core/src/recent_projects.rs`
- Create: `crates/vox-core/src/recent_projects_tests.rs` (既存の `*_tests.rs` の置き方に合わせる)
- Modify: `crates/vox-core/src/settings_store.rs` (`write_file_atomically` の切り出し)
- Modify: `crates/vox-core/src/project_session.rs` (`folder_key` を `pub(crate)` にする)
- Modify: `crates/vox-core/src/lib.rs` (公開)

**Interfaces:**
- Produces (Task 3 が使う):
  - `pub const MAX_RECENT_PROJECTS: usize = 10;`
  - `pub const RECENT_PROJECTS_FILE: &str = "recent_projects.json";`
  - `pub struct RecentProjects` — `fn entries(&self) -> &[PathBuf]`、`fn add(&mut self, path: &Path)`、`fn remove(&mut self, path: &Path)`、`fn clear(&mut self)`、`fn writable(&self) -> bool` (`version` が 1 より大きいファイルを読んだら false)
  - `pub enum RecentOp { Add(PathBuf), Remove(PathBuf), Clear }` — `fn apply(&self, list: &mut RecentProjects)`
  - `pub fn read_recent_projects(dir: &Path, fs: &dyn SettingsFs) -> RecentProjects`
  - `pub fn encode_recent_projects(list: &RecentProjects) -> Vec<u8>`
  - `pub struct RecentProjectsWriter` — `fn new(dir: PathBuf, fs: Arc<dyn SettingsFs>) -> Self`、`fn submit(&self, op: RecentOp)`、`fn try_recv_result(&self) -> Option<RecentWriteResult>`、`#[cfg(test)] fn wait_idle(&self)`。`RecentWriteResult` は、書けたら読み直して操作を当てた一覧 (`Ok(RecentProjects)`)、書けなかったら `Err(..)`
  - `pub(crate) fn write_file_atomically(fs: &dyn SettingsFs, dir: &Path, file_name: &str, bytes: &[u8]) -> io::Result<()>`

- [ ] **Step 1: 失敗するテストを書く** (`recent_projects_tests.rs`)
  - `add_puts_the_newest_first`: A, B, C を加えると `[C, B, A]`
  - `the_eleventh_drops_the_oldest` (P2): 1〜10 を加えると 10 件で `[10..1]`。11 を加えると `[11..2]` (1 が外れる)
  - `adding_again_moves_to_the_front_and_keeps_the_new_path` (P3): `C:\X\Song.voxproj`, `C:\Y\b.voxproj` の後に `c:\x\song.voxproj` を加えると 2 件で、先頭が `c:\x\song.voxproj`
  - `remove_and_clear`: 1 件だけ消える。`clear` で 0 件
  - `read_round_trips` (P8): 書いて読むと同じ一覧。`{"version":1,"projects":[{"path":"C:\\a.voxproj","pinned":true}],"extra":1}` は 1 件として読める
  - `read_falls_back_to_empty` (P9): ファイルなし、`{`、`{"projects":[]}`、`{"version":1}`、`{"version":0,"projects":[]}`、`{"version":1.5,"projects":[]}`、`{"version":"1","projects":[]}`、`{"version":1,"projects":{}}` のどれも空で `writable() == true`
  - `read_skips_bad_elements_and_extra_entries`: `projects` に `{"path":1}`、`"x"`、`{}` が混ざっても有効なものだけを読む。12 件の有効な要素は先頭の 10 件だけを読む
  - `a_newer_version_is_not_read_or_written` (P10): `{"version":2,"projects":[{"path":"C:\\a.voxproj"}]}` は空で `writable() == false`。そのフォルダで `RecentProjectsWriter` に `Add`・`Clear` を出しても、ファイルのバイト列が変わらない。結果の一覧はメモリの中の操作を当てたもの
  - `two_writers_keep_both_entries` (P10): 同じフォルダに 2 つの `RecentProjectsWriter` を作り、1 つ目で `Add(A)` → `wait_idle`、2 つ目で `Add(B)` → `wait_idle`。ファイルを読むと `[B, A]`
  - `a_write_failure_returns_err_and_leaves_no_tmp_file` (P9): `create_dir_all` か `rename` が失敗する `SettingsFs` で `Err` が返り、一時ファイルが残らない
  - `writing_does_not_touch_settings_json` (P11): `settings.json` のバイト列が変わらない
  - settings_store の既存のテストが、切り出し後もそのまま通ること
- [ ] **Step 2: テストが落ちることを確かめる** (`cargo test -p vox-core recent_projects`)
- [ ] **Step 3: 実装する**
  - 同じかどうかは `folder_key` で比べる。ワーカーは `SettingsWriter` (`settings_store.rs:314`) と同じ作り (std スレッド、crossbeam_channel、catch_unwind、Drop で join)
  - ワーカーは操作ごとにファイルを読み直し、`writable()` が false なら書かずにメモリの一覧だけを返す。ワーカーは自分の `RecentProjects` (メモリの一覧) も持ち、読み直しが空でも書けないときはそれに操作を当てる
- [ ] **Step 4: テストが通ることを確かめる** (`cargo test -p vox-core`)
- [ ] **Step 5: コミット** `feat: 最近使ったプロジェクトの一覧と保存の形を作る`

### Task 3: Session が一覧を持ち、保存と開くの成功で加える (vox-core)

**Files:**
- Modify: `crates/vox-core/src/session.rs`
- Create or Modify: `crates/vox-core/src/recent_projects_session_tests.rs` (Session のテスト。既存の `*_tests.rs` の流儀に合わせる)

**Interfaces:**
- Consumes: Task 2 の `RecentProjects`、`RecentProjectsWriter`、`RecentOp`、`read_recent_projects`
- Produces (Task 4 が使う):
  - `Session::recent_projects(&self) -> &[PathBuf]`
  - `Session::remove_recent_project(&mut self, path: &Path)`
  - `Session::clear_recent_projects(&mut self)`

- [ ] **Step 1: 失敗するテストを書く**
  - P1: 保存の成功 (`ProjectSaved`) で先頭に加わる。名前を付けて保存で新しい場所に保存すると `[新, 前]`。開く成功 (`ProjectOpened`) と、編集履歴なしで開けたときに加わる。自動保存、異常終了からの復旧の成功 (`ProjectRecovered`)、保存の失敗、開くの失敗 (`CannotOpen`・`FolderNotFound`・`NewerVersion`)、開くジョブの取り消しでは加わらない。復旧の後に保存すると加わる
  - P8: 一覧を加えて Session を捨て、同じ `settings_dir` で作り直すと同じ一覧
  - P9: `recent_projects.json` が壊れている・書けない `SettingsFs` で、Session の作成・保存・開くが今と同じに動き、`SessionEvent` にエラーが出ない。書けないときも `recent_projects()` に加わったものが出る
  - P11: 一覧の操作 (加える・1 件消す・すべて消す) で `settings.json` とプロジェクトのフォルダのファイルが変わらない
  - Review Focus 1: 保存の途中に `clear_recent_projects` を呼ぶと、保存の成功の後の一覧は保存したプロジェクトの 1 件だけ
- [ ] **Step 2: テストが落ちることを確かめる**
- [ ] **Step 3: 実装する**
  - 作るときに `read_recent_projects(&config.settings_dir, config.settings_fs.as_ref())` を 1 回読み、`RecentProjectsWriter` を持つ
  - `ProjectSaved` と `ProjectOpened` を積む所で、同じパスに `RecentOp::Add` を出し、メモリの一覧にもすぐ当てる。`poll` で書き込みの結果を受け取り、`Ok` なら一覧を置き換え、`Err` ならログに書いて今の一覧のままにする
  - ワーカーから戻る一覧は、その時点までに出した操作をすべて当てたものとなるよう、操作の順を保つ (結果の取り込みで、まだ戻っていない操作を消さない)
- [ ] **Step 4: テストが通ることを確かめる** (`cargo test -p vox-core`)
- [ ] **Step 5: コミット** `feat: 保存と開くの成功で最近使ったプロジェクトに加える`

### Task 4: メニュー、開く流れ、見つからないときの確認 (vox-app)

**Files:**
- Modify: `crates/vox-app/src/project_menu.rs` (`FileAction`)
- Modify: `crates/vox-app/src/app/menu.rs` (`file_menu`)
- Modify: `crates/vox-app/src/menu_items.rs` (動的な子を持つサブメニュー)
- Modify: `crates/vox-app/src/app/project_flow.rs` (`Operation`、`perform`、`on_project_event`)
- Modify: `crates/vox-app/src/confirm_dialog.rs` (`missing_recent_project`)
- Modify: `crates/vox-app/src/app/dialogs.rs`
- Create: `crates/vox-app/src/recent_menu.rs` (項目のラベルと `elide_location`)
- Modify: `crates/vox-app/src/app_tests/menu.rs` (`m2_file_menu_items`、`m7_disabled_items_do_nothing` の `DISABLED_ITEMS`)
- Modify: `crates/vox-app/src/app_tests/project.rs` (1200 行付近の禁止語 "最近")
- Create: `crates/vox-app/src/app_tests/recent.rs`

**Interfaces:**
- Consumes: Task 1 の `ProjectOpenFailure::FolderNotFound`、Task 3 の `Session` の 3 つの口
- Produces: `FileAction::OpenRecent(PathBuf)`、`FileAction::ClearRecent`、`Operation::OpenRecent(PathBuf)`、`fn recent_labels(paths: &[PathBuf]) -> Vec<String>`、`fn elide_location(path: &Path, max_chars: usize) -> String`、`confirm_dialog::missing_recent_project(ctx, path) -> Option<MissingRecentChoice>` (`Remove`・`Keep`、Esc は `Keep`)

- [ ] **Step 1: 失敗するテストを書く**
  - `recent_labels` (P4): `[C:\a\Song.voxproj]` → `["Song.voxproj"]`。`[C:\a\Song.voxproj, D:\b\song.voxproj, C:\c\other.voxproj]` → `["Song.voxproj（C:\a）", "song.voxproj（D:\b）", "other.voxproj"]`
  - `elide_location`: 60 文字以内はそのまま。`C:\` + 要素を重ねた 100 文字のパスは `C:\…\` で始まり 60 文字以内で、末尾の要素を含む。末尾の 1 要素が 70 文字なら `…` + 末尾 59 文字
  - メニュー (P7): 一覧が空なら、サブメニューに `最近使ったプロジェクトはありません` (無効)、区切り線、`一覧をすべて消す` (無効)。1 件なら項目 (有効)、区切り線、`一覧をすべて消す` (有効)
  - `m2_file_menu_items`: 「最近使ったプロジェクト」が無効ラベルから外れ、押すとサブメニューが開く (意図した変更)。`m7` の `DISABLED_ITEMS` から `("ファイル", "最近使ったプロジェクト")` を外す
  - P5: 項目を選ぶと `FakeDialog` のフォルダの選択を呼ばずにそのプロジェクトが開く。未保存の変更があると確認が出て、`保存する` (保存先がなければ「開く…」と同じく保存先を選ぶ) → 保存の後に開く、`保存しない` → 開く、`取りやめる` → 何もしない。今開いているプロジェクトを選んでも開き直す。保存の途中と開いている途中は項目が無効、`一覧をすべて消す` は保存の途中でも有効
  - P6: 一覧のフォルダを消してから選ぶと、design doc の文と `一覧から消す`・`残す` の確認が出る。`一覧から消す` でその 1 件だけ消え、`残す` と Esc では残る。どちらでも今のプロジェクト・未保存の変更・履歴は変わらない。「開く…」から消えたフォルダを選ぶと「エラー」ウィンドウに「開く…」の文が出る。フォルダはあるが `project.json` がないものを一覧から選ぶと今の `CannotOpen` の文が「エラー」ウィンドウに出て、一覧から消えない
  - P7: `一覧をすべて消す` で空になり、同じ `settings_dir` で作り直しても空。プロジェクトのフォルダは残る
  - Review Focus 2: 見つからない確認が出ている間は、メニューの操作とショートカット (Ctrl+S、Ctrl+O) が効かない
  - Review Focus 4: 未保存のまま一覧の別のプロジェクトを選び `保存する` → 保存の後に開くと、一覧の先頭が開いたプロジェクト、2 番目が保存したプロジェクト
- [ ] **Step 2: テストが落ちることを確かめる** (`cargo test -p vox-app`)
- [ ] **Step 3: 実装する**
  - 一覧から開くときは、App が「一覧から開いたパス」を覚え、`ProjectOpenFailed { failure: FolderNotFound, path }` がそのパスなら確認を出し、そうでなければ「エラー」ウィンドウに出す。確認は `modal_open()` に含める
  - project.rs の禁止語の検査は、「最近使ったプロジェクト」の項目そのものを許す形に直す (ほかのラベルに「最近」が出ないことは保つ)
- [ ] **Step 4: テストが通ることを確かめる** (`cargo test -p vox-app`、`cargo clippy --workspace --all-targets -- -D warnings`)
- [ ] **Step 5: コミット** `feat: 最近使ったプロジェクトをメニューから開けるようにする`

### Task 5: 文書

**Files:**
- Create: `docs/adr/0050-recent-projects.md` (題は「最近使ったプロジェクトの保存先と書き込み方」、`docs/adr/README.md` のテンプレートに従う。`対象クレート: なし`)
- Modify: `docs/spec.md` (最近使ったプロジェクトの項目、`## エラー`)
- Modify: `docs/tech-spec.md` (`## 永続化` に `recent_projects.json`、開くジョブの失敗の種類)
- Modify: `docs/glossary.md` (最近使ったプロジェクト。コード上の名前を添える)
- Modify: `README.md` (`> **開発状況**` の行に最近使ったプロジェクトを加える)

- [ ] **Step 1: 実装に合わせて書く** (P12)。`docs/adr/README.md` には ADR の一覧がないので、一覧には加えない (f147 と同じ)
- [ ] **Step 2: 検査する** `pwsh scripts/check-adr.ps1` → `True`
- [ ] **Step 3: コミット** `docs: 最近使ったプロジェクトを ADR と仕様に書く`

## 最後の確かめ

- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`、`pwsh scripts/check-adr.ps1` がすべて通る
