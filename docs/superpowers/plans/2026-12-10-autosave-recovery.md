# 自動保存と異常終了後の復旧 実装計画 (Issue #9 / f007)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 変更があれば 60 秒ごとにドキュメントと編集履歴をアプリ全体の自動保存のフォルダに書き、異常終了の後の起動時に、残った自動保存の復旧を提案する。

**Architecture:** vox-io に自動保存のファイル操作 (排他の `session.lock`、一時ファイルとリネームによる 3 つのファイルの書き込み、決めた順序での削除) を置き、f006 の直列化の関数を共用する。 vox-core に自動保存のセッション (`AutosaveSession`: セッションのフォルダ、時刻の判定、変更の判定、ワーカー、失敗と準備の失敗の状態、正常な終了) と復旧 (残ったセッションの検出・検査・並べ替え、f006 の開くジョブを使う復旧、強制の自動保存、破棄、失敗の扱い) を置く。 時刻 (単調・壁時計) と時差はトレイトの裏に置き、テストから与える。 vox-app は起動処理 (ウィンドウを出す前)、`App::logic` での判定、提案のダイアログ、ステータス表示とエラーの文、閉じる流れを持つ。

**Tech Stack:** Rust 1.100.1、eframe/egui/egui_kittest 0.38、serde_json (既存)。 OS の時差の取得は、Windows の API を直接呼ぶクレート (`windows-sys` など。 既に Cargo.lock にあるものを優先) を Task 3 で選び、ADR を書く

**Spec:** [docs/superpowers/specs/2026-12-09-f007-autosave-recovery.md](../specs/2026-12-09-f007-autosave-recovery.md) (以下 feature doc)。 Issue: https://github.com/yofukezaka/utattemix/issues/9

## Global Constraints

- 期待値の literal な値・入力は feature doc の `## テスト` の各 ID の行が正本。 テスト関数名は ID を小文字にした接頭辞で始める (`a1_`、`a8b_`、`u2_`)。 期待値を本番コードの関数で計算しない。 境界は両側で確かめる。 時刻はテストから整数のナノ秒で与え、「N 秒」は単調な時刻、壁時計は別に書かない限り同じ値。 「残ったセッション」「自動保存の回数」と、書き込みの完了を偽のファイル操作の通知で待つ規則は feature doc の `## テスト` の前文のとおり。 ステータス表示と「エラー」ウィンドウの文を読むテストは vox-app (egui_kittest)
- ワークスペース内の依存は f004 のとおり (vox-io → vox-model、vox-core → すべて、vox-app → vox-core だけ)
- 自動保存のフォルダの既定は `%LOCALAPPDATA%\Utattemix\autosave\` (値を引数で受け取る関数)。 セッションのフォルダ名 `<起動時刻の Unix ミリ秒>-<プロセス ID>` と衝突時の `-2`、`-3`…、調べる対象の正規表現 `^[0-9]+-[0-9]+(-[0-9]+)?$`、`session.json` の形と検査の規則 (`saved_at` は 0 以上 253402300799 以下の整数の形、`project_path` は null か絶対パスの文字列)、書く順序 `history.bin` → `session.json` → `project.json`、消す順序 (`project.json` → 残り → `session.lock` を閉じて消す) は feature doc のとおり
- 間隔 60 秒、判定は 1 秒以内、描画の要求は 100 ms より長く 1000 ms 以下 (再生中・ジョブの実行中・保存の最中を除く)
- UI スレッドでのファイル操作は起動処理と終了処理だけ。 書き込み・試み直し・復旧と破棄の削除はワーカー
- UI の文言・ステータス表示とエラーの文・提案のダイアログの 3 行とボタンは feature doc のとおり (文は vox-app が持つ)
- 依存を足したら ADR。 自動保存の置き場所の ADR は `docs/adr/NNNN-autosave-location.md` (`- 対象クレート: なし`、理由に「一度も保存していない」を含む)。 ADR に個人の絶対パスを書かない。 音声ファイルとプロジェクトのフォルダを追加しない
- 待ちは上限付き、正しさのために sleep しない。 コミットメッセージは `<種別>: <要約>` (要約は日本語)

## Review Focus

1. 自動保存の書き込みの最中に、終了・復旧・2 つ目の判定が重なる (A18、A19、A31、A38) — Task 1・Task 2
2. 残ったセッションのフォルダの中身が壊れている・欠けている・ほかのアプリが使っている (A7 の各場合、A20、A41) — Task 2
3. 復旧の開くジョブの最中の編集・キャンセル・失敗と、残りの提案を出すかどうか (A16、A23、A17) — Task 2・Task 3
4. 自動保存のフォルダやセッションのフォルダが作れない・書けない (A11、A14、A30、A42、A47) — Task 1・Task 3
5. 壁時計が戻る・時差・遠い未来の日時の表示 (A13、A33、A34) — Task 1・Task 3

## 実装計画で決めること

feature doc の `### 自動保存の間隔` が実装計画に委ねたもの (最小化中の判定) と、本計画で決めたもの。

- 最小化中の判定: eframe 0.38.0 のソース (`%CARGO_HOME%\registry\src\index.crates.io-<hash>\eframe-0.38.0\src\epi.rs` の `App::logic` の doc、`src\native\run.rs` の `INVISIBLE_WINDOW_REPAINT_INTERVAL` (100 ms) と、最小化・非表示のウィンドウに `RepaintAt` を間引いて設定する処理) を確かめた。 最小化中は `App::ui` は呼ばれないが、`request_repaint`・`request_repaint_after` で予約した時刻に `App::logic` が呼ばれる (非表示の間は 100 ms 以上の間隔に間引く)。 よって、自動保存の判定 (と `Session::poll`) は `App::logic` で行い、`App::logic` の中で毎回 1000 ms 以下の次の描画を要求する。 UI スレッドの外のタイマーは作らない。 この判断と根拠のファイルは Task 3 で ADR か `docs/thoughts/` に残す
- 時刻のトレイト: `trait Clock: Send + Sync { fn monotonic_ns(&self) -> u64; fn wall_ns(&self) -> i128; }`、時差は `trait LocalOffset { fn offset_seconds(&self) -> i32; }`。 本番は `Instant` (起動からの経過) と `SystemTime`、時差は OS から
- `saved_at` の書式は `format_saved_at(saved_at: i64, offset_seconds: i32) -> String` を依存なしの日付の計算 (グレゴリオ暦の日数から年月日) で書く。 年が 10000 以上でも桁を増やす
- `session.lock` の排他は Windows の共有モード 0 で開く (`std::os::windows::fs::OpenOptionsExt::share_mode`)。 作るときは `create_new`、調べるときは既存のファイルだけを開く
- 自動保存の変更の判定は、f006 の版の識別子と再リンクの回数を使い、「最後に成功した自動保存で書いた版の識別子」と「その自動保存を始めた時点の再リンクの回数」を持つ

---

### Task 1: 自動保存のセッション (vox-io、vox-core)

**Files:**
- Create: `crates/vox-io/src/autosave_files.rs` (排他の lock、3 つのファイルの書き込み、削除の順序、偽の実装に差し替えられる操作)、`crates/vox-core/src/autosave.rs`、`crates/vox-core/src/autosave_tests.rs`、`crates/vox-core/src/clock.rs`
- Modify: `crates/vox-io/src/project.rs` (`project.json` と `history.bin` のバイト列を作る関数を公開して共用)、`crates/vox-io/src/fs_ops.rs` (必要なら)、`crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Produces:
  - `vox_core::default_autosave_dir(local_app_data: &Path) -> PathBuf`
  - `vox_core::format_saved_at(saved_at: i64, offset_seconds: i32) -> String`
  - `AutosaveSession::start(dir: PathBuf, clock: Arc<dyn Clock>, fs: Arc<dyn AutosaveFs>, pid: u32) -> AutosaveSession` (セッションのフォルダと `session.lock` を作る。 失敗しても返す)
  - `Session` に自動保存を組み込む: `Session::autosave_tick(&mut self)` (判定。 `poll` から呼ぶ)、`autosave_status() -> AutosaveStatus` (`Ok`・`WriteFailed { dir }`・`PrepareFailed { dir }`)、`autosave_count()` と書き込みの試みの回数 (テスト用)、`shutdown_autosave(&mut self)` (書き込みの完了を待ってから自分のフォルダを消す)
  - 自動保存の書き込みはワーカー。 始めた時点の commit 済みの版・編集履歴・表示設定・登録簿の写し・`project_path` を渡す。 最中の判定は試みに数えない
- [ ] **Step 1: テストを書く** — A1、A2、A3、A4、A5、A11 と A14 の vox-core の部分 (状態と回数)、A13、A15、A18 の vox-core の部分、A20、A26、A27、A29、A30 の vox-core の部分、A33、A35、A42 の vox-core の部分、A45、A6 (正常な終了でフォルダが消える)、A40 の vox-core の部分 (削除の順序と残り方)、A47 の vox-core の部分
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を 3 回、clippy)
- [ ] **Step 5: Commit** — `feat: 自動保存のセッションと自動保存の書き込みを追加する`

### Task 2: 復旧 (vox-core)

**Files:**
- Create: `crates/vox-core/src/recovery.rs`、`crates/vox-core/src/recovery_tests.rs`
- Modify: `crates/vox-core/src/autosave.rs`、`crates/vox-core/src/session.rs`、`crates/vox-core/src/project_session.rs` (復旧の開くジョブ: ジョブの行の名前、失敗の種類、プロジェクトのパスの結び付け、「最後に保存した版」を持たない状態)

**Interfaces:**
- Consumes: Task 1 の `AutosaveSession`、f006 の開くジョブ
- Produces:
  - 起動時の検出: `AutosaveSession::scan_leftovers(&mut self) -> Vec<LeftoverSession>` (正規表現・lock の排他・`project.json` のないものの削除・`session.json` の検査・並べ替え。 開いた lock は扱いが決まるまで持つ)。 `LeftoverSession { folder, saved_at: i64, project_path: Option<PathBuf> }`
  - `Session::recover(&mut self, leftover) -> Option<JobId>`、`Session::discard_leftover(&mut self, leftover)`、`Session::close_leftovers(&mut self)` (残りの lock を閉じる)
  - 復旧の完了で強制の自動保存 (通常の書き込みの完了を待つ)、成功で元のフォルダを消す、失敗で残して lock を閉じる。 開けない (`project.json` を読めない) → 新しい失敗の種類 `RecoveryBroken` (フォルダを消す)、アプリより新しい版 → f006 の種類 (フォルダを残す)。 失敗のときに未保存の変更があれば残りの提案を出さない
  - 終了の途中の扱い (A38、A46): 強制の自動保存を始めない・元のフォルダを残して lock を閉じる
- [ ] **Step 1: テストを書く** — A7 (a)〜(p) の vox-core の部分、A8 と A8b の vox-core の部分、A9、A12 と A17 と A23 の vox-core の部分 (失敗の種類とフォルダの扱い)、A16、A28、A31、A36 の vox-core の部分 (未保存の変更)、A38、A41、A43 の vox-core の部分、A44、A46
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を 3 回、clippy)
- [ ] **Step 5: Commit** — `feat: 異常終了で残った自動保存の検出と復旧を追加する`

### Task 3: 起動・提案のダイアログ・ステータス表示・閉じる流れ (vox-app) と ADR・用語集

**Files:**
- Create: `crates/vox-app/src/recovery_dialog.rs`、`crates/vox-app/src/app_tests/autosave.rs`、`docs/adr/NNNN-autosave-location.md`、(時差の取得に依存を足すならその ADR)
- Modify: `crates/vox-app/src/main.rs` (ウィンドウを出す前に自動保存のセッションを作り、残ったセッションを調べる)、`crates/vox-app/src/app.rs` (`App::logic` で `Session::poll` と判定、描画の要求の間隔)、`crates/vox-app/src/app/project_flow.rs` (閉じる流れ)、`crates/vox-app/src/status.rs`、`crates/vox-app/src/messages.rs`、`crates/vox-app/src/error_window.rs` (提案の表示中も「閉じる」を受け付ける)、`docs/glossary.md` (feature doc の `### 用語` の 3 行)

**Interfaces:**
- Consumes: Task 1・Task 2 の公開 API
- Produces: 提案のダイアログ (3 行、「復旧する」「破棄する」、モーダル、× なし、Esc も受け付けない、ウィンドウを閉じると残りを決めずに終了)、ステータス表示の 2 つの文、「エラー」ウィンドウの復旧の失敗の文、`プロジェクトを開いています: <名前>` の `<名前>` (`project_path` のフォルダ名か `無題`)、`App::logic` での判定と 100 ms より長く 1000 ms 以下の描画の要求、OS の時差の取得 (トレイトの裏)
- [ ] **Step 1: テストを書く** — U1、U2、A10、A11 と A14 の画面の部分、A12・A17・A23 の画面の部分、A16、A18 の画面の部分、A19、A21、A22、A24、A25、A30 の画面の部分、A32、A34、A36、A37、A39、A40 の画面の部分、A42 の画面の部分、A43、A47。 K2 (`1`)
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を 3 回、clippy、deny、check-adr)。 アプリを起動して終了しないこと、最小化中も判定が動くこと (`App::logic`) を確かめる
- [ ] **Step 5: Commit** — `feat: 復旧の提案と自動保存の状態の表示を追加する`
