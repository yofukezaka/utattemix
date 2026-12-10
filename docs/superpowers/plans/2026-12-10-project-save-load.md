# プロジェクトの保存・読み込みと再リンク 実装計画 (Issue #8 / f006)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** トラック構成・音源の参照・表示設定・編集履歴をフォルダ形式のプロジェクト (`*.voxproj`) に保存し、開き直しても Undo/Redo でき、参照切れの音源を内容のハッシュで確かめて再リンクできるようにする。

**Architecture:** vox-model に表示設定 `ViewSettings` を置く。 vox-io に `project.json` と `history.bin` の形式 (直列化・検査・範囲の端への切り詰め・移行関数の列) と、`.tmp`・`.bak` を使う保存の手順と開くときの `.bak` の復元を置く (ファイル操作は f003 の `FileOps` を使い、テストは偽の実装で失敗と停止を作る)。 vox-core は版ごとに識別子を持つ編集履歴で未保存の変更を判定し、保存のワーカー、開くジョブ (進捗・キャンセル)、同じフォルダの保存と読み取りの排他、ドキュメントの差し替え (再生の停止・全トラックへの新しい入力の版番号・保留の破棄)、参照切れのソースと再リンクのジョブを持つ。 vox-app は「ファイル」メニュー、保存用とフォルダの選択のダイアログ、確認のダイアログ、ステータス表示とエラーの文、参照切れの表示と「再リンク」ボタンを描く。

**Tech Stack:** Rust 1.100.1、serde 1.0.230、serde_json 1.0.157 (f004 で追加済み。 vox-io にも加える場合は ADR 0012 の対象クレートに追記するか新しい ADR)、blake3 (f003 で追加済み)、rfd 0.18.0、eframe/egui/egui_kittest 0.38、proptest (f005 で追加済み)

**Spec:** [docs/superpowers/specs/2026-12-09-f006-project-save-load.md](../specs/2026-12-09-f006-project-save-load.md) (以下 feature doc)。 Issue: https://github.com/yofukezaka/utattemix/issues/8

## Global Constraints

- 期待値の literal な値・入力は feature doc の `## テスト` の各 ID の行が正本。 テスト関数名は ID を小文字にした接頭辞で始める (`s1_`、`s28c_`、`u14_`)。 期待値を本番コードの関数で計算しない。 境界は両側で確かめる。 「P0」と `a.wav`・`b.wav`、止められる偽のファイル操作、待ちの規則は feature doc の `## テスト` の前文と各節の前文のとおり
- ワークスペース内の依存は f004 のとおり (vox-io → vox-model、vox-core → すべて、vox-app → vox-core だけ)。 vox-app が使う型は vox-core から再公開する
- `project.json` と `history.bin` の形式 (キー名、`VOXHIST1` + u32 LE のヘッダー、トラックのハッシュは blake3、`f64` はビット単位で往復する書き方)、判定の順 (1)〜(5)、範囲の端への切り詰め (トラックの設定は f005 の範囲、表示設定は拡大率 0.5〜65536・表示開始時刻 0 以上・トラック一覧の幅 120〜480・インスペクターの幅 200〜480) は feature doc の `### project.json`・`### history.bin`・`### 開く`・`### スキーマバージョンと移行` のとおり
- 保存の手順 1〜4 と失敗時の戻し方、`.bak` の復元の規則は feature doc の `### 保存` のとおり。 元の音源ファイルを書き換えない
- UI の文言・ステータス表示の文・エラーの文・ダイアログの文とボタンは feature doc のとおり (文は vox-app が持ち、下位のクレートは種類と値を返す)
- 依存を足したら ADR。 ADR に個人の絶対パスを書かない。 音声ファイルとプロジェクトのフォルダをリポジトリに追加しない
- 待ちは上限付き、正しさのために sleep しない。 コミットメッセージは `<種別>: <要約>` (要約は日本語)

## Review Focus

1. 保存の途中 (各リネームの前後) で失敗・落ちたときに、前回保存した 2 つのファイルの全バイトが変わらず、次に開ける (S6、S6b、S45、S50、S54) — Task 1
2. 手で書き換えた・壊れた `project.json` と `history.bin` (S8、S8b、S13、S28〜S28d、S48、S53) — Task 1
3. 保存・開く・再リンク・読み込みのジョブが重なる (S19、S23、S27、S40、S43、S46、S47、U15〜U17) — Task 2・Task 3
4. ドキュメントの差し替えで、同じ `TrackId` が別のトラックを指す (再生・選択・リサンプラーを引き継がない。 S29、S31、S41) — Task 2
5. 参照切れのまま保存して開き直す・再リンクの最中に同じハッシュのファイルを読み込む (S38、S51、S52) — Task 3

## 実装計画で決めること

feature doc と Issue に `## 実装計画で決めること` はない。 次は本計画で決めた。

- 版の識別子は vox-core の `History` が版ごとに振る `VersionId(u64)` (セッションに 1 つのカウンター)。 未保存の変更は「最後に保存した版の識別子 ≠ 現在の版の識別子」または「最後に成功した保存を始めた時点より後に再リンクが完了した」
- 移行関数の列は `vox_io::project::Migrations { project: Vec<fn(Value) -> Value>, history: Vec<fn(Value) -> Value> }` とし、テストから与える。 本番は空の列
- 保存と開くジョブの排他は vox-core のフォルダごとのロック (絶対パスを小文字にした文字列をキーにした `Mutex` の表)。 待つのはワーカー

---

### Task 1: プロジェクトの形式と保存・開くのファイル操作 (vox-model、vox-io)

**Files:**
- Create: `crates/vox-model/src/view.rs`、`crates/vox-io/src/project.rs`、`crates/vox-io/src/project_tests.rs`
- Modify: `crates/vox-model/src/lib.rs`、`crates/vox-io/src/lib.rs`、`crates/vox-io/src/fs_ops.rs` (リネーム・削除・一覧が足りなければ足す)、`crates/vox-io/Cargo.toml` (serde、serde_json。 ADR は Global Constraints のとおり)

**Interfaces:**
- Produces:
  - `vox_model::ViewSettings { pixels_per_second: f64, view_start: f64, panels: PanelVisibility { toolbar, track_list, inspector, transport, status: bool }, track_list_width: f64, inspector_width: f64 }` と `Default` (f003・f005 の既定値)
  - `vox_io::project::ProjectData { sources: Vec<Source>, document: Document, view: ViewSettings }`、`HistoryData { versions: Vec<Document>, current: usize }`
  - `fn write_project(dir: &Path, data: &ProjectData, history: &HistoryData, fs: &dyn FileOps) -> Result<(), SaveError>` — feature doc の手順 1〜4 と失敗時の戻し方。 保存先の確認 (`project.json` を持たない空でないフォルダは `SaveError::NotAProjectFolder`) を含む
  - `fn read_project(dir: &Path, fs: &dyn FileOps, migrations: &Migrations) -> Result<OpenedProject, OpenError>` — `.bak` の復元、判定の順 (1)〜(5)、範囲の端への切り詰め。 `OpenedProject { project: ProjectData, history: Option<HistoryData> }` (`None` は「編集履歴を読み込めなかった」)。 `OpenError::{CannotOpen, NewerVersion}`
  - `fn ensure_voxproj_suffix(path: &Path) -> PathBuf`、`fn has_voxproj_suffix(path: &Path) -> bool` (大文字・小文字を区別しない)
- [ ] **Step 1: テストを書く** — S1・S2 の形式の部分、S6、S6b、S7、S8、S8b、S9、S10 の名前の部分、S11、S11b、S13、S28、S28b、S28c、S28d、S44、S45、S48、S50、S53、S54 (vox-io の関数で書けるものはここで。 `Session` が要るものは Task 2)。 `f64` のビット単位の往復 (`-0.0` 以外の端の値を含む) の単体テスト
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace`、clippy、deny、check-adr)
- [ ] **Step 5: Commit** — `feat: プロジェクトの形式と保存・開くファイル操作を追加する`

### Task 2: 保存・開く・新規・ドキュメントの差し替え・未保存の変更 (vox-core)

**Files:**
- Create: `crates/vox-core/src/project_session.rs` (保存のワーカー・開くジョブ・フォルダのロック)、`crates/vox-core/src/project_tests.rs`
- Modify: `crates/vox-core/src/history.rs` (`VersionId`)、`crates/vox-core/src/session.rs`、`crates/vox-core/src/playback.rs` (差し替えでの全トラックへの新しい入力の版番号と再生の停止。 Task 4 of f005 の申し送り: `document_changed` が引き継ぐときはソースも一致を確かめる)、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 の `write_project`・`read_project`
- Produces (`Session` の公開 API):
  - `save_project(&mut self, dir: PathBuf, view: ViewSettings, base_dir: PathBuf, confirm_overwrite: bool)`、`is_saving() -> bool`、`project_path() -> Option<&Path>`、`is_dirty() -> bool`
  - `open_project(&mut self, dir: PathBuf) -> JobId` (開くジョブ。 進捗・キャンセルは f003 の `jobs()`・`cancel_job` の仕組み)、`new_project(&mut self)`
  - `SessionEvent` に保存の完了・失敗 (`SaveError` の種類とパス)、上書きの確認が要る、開くジョブの完了 (`ViewSettings` を返す)・失敗、編集履歴なしで開いた、を足す。 vox-app の文は Task 4
  - 保存の最中の制約 (保存・新規・開くは何もしない)、開くジョブの最中の制約、保存中に開くジョブが完了したときの差し替えの保留 (`### 開く`)。 確認のダイアログの表示中の保留は vox-app が `Session::hold_replacement(bool)` で知らせる
  - 差し替え (`### ドキュメントの差し替え`): 再生の停止、再生位置 0、トランザクションと保留の破棄、読み込みと再リンクのジョブのキャンセル、全トラックへの新しい入力の版番号、レートの見直し
  - `sources` には編集履歴のどれかの版が参照するすべてのソースを書く。 相対パスは保存を始めた時点の基準のフォルダで絶対パスにする
- [ ] **Step 1: テストを書く** — S1、S3 (proptest)、S4、S4b、S5、S12 の vox-core の部分、S19、S20、S21、S22、S23、S24、S25、S27、S29、S31、S32、S33、S36、S37、S39、S40、S41、S42 の vox-core の部分、S43、S46、S47、S49
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を 3 回、clippy)
- [ ] **Step 5: Commit** — `feat: プロジェクトの保存・開く・新規と未保存の変更を追加する`

### Task 3: 参照切れと再リンク (vox-core)

**Files:**
- Create: `crates/vox-core/src/relink.rs`、`crates/vox-core/src/relink_tests.rs`
- Modify: `crates/vox-core/src/session.rs`、`crates/vox-core/src/registry.rs` (参照切れの種類: ファイルがない・ハッシュが違う・読み込めない)、`crates/vox-core/src/playback.rs` (参照切れのトラックは無音)

**Interfaces:**
- Consumes: Task 2 の開くジョブ
- Produces:
  - `Session::missing_source(&self, hash: &SourceHash) -> Option<MissingKind>` (`NotFound { path }`、`HashMismatch { path }`、`Unreadable { path }`)
  - `Session::start_relink(&mut self, hash: SourceHash, path: PathBuf) -> JobId`、`relink_running(&self, hash) -> bool`。 `SessionEvent` に再リンクの完了・ハッシュの不一致・読めない、を足す
  - f003 の「音声を読み込む」で参照切れのソースと同じハッシュのファイルを読み込んだら再リンクと同じ扱い (パスの変更は Undo/Redo の対象外、未保存の変更あり)
- [ ] **Step 1: テストを書く** — S14、S15、S16、S17、S26、S35、S38、S51 の vox-core の部分、S52
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN**
- [ ] **Step 5: Commit** — `feat: 参照切れの検出と再リンクを追加する`

### Task 4: 「ファイル」メニュー・ダイアログ・確認・ステータス表示・エラーの文 (vox-app) と用語集

**Files:**
- Create: `crates/vox-app/src/project_menu.rs`、`crates/vox-app/src/confirm_dialog.rs`、`crates/vox-app/src/app_tests/project.rs`
- Modify: `crates/vox-app/src/file_dialog.rs` (保存用のダイアログとフォルダの選択を足す。 rfd の API は Cargo.lock のソースで確かめる)、`crates/vox-app/src/app.rs`、`crates/vox-app/src/status.rs`、`crates/vox-app/src/messages.rs`、`crates/vox-app/src/track_list.rs`、`crates/vox-app/src/timeline.rs`、`crates/vox-app/src/inspector.rs` (「再リンク」ボタン)、`docs/glossary.md` (feature doc の `### 用語` の 5 行)

**Interfaces:**
- Consumes: Task 2・Task 3 の `Session` の公開 API
- Produces: 「ファイル」メニューの 4 項目と Ctrl+S (入力欄の確定を先に)、`プロジェクト: <名前>` と ` (未保存の変更あり)`、保存中・開いている・再リンクしているの行と「キャンセル」、`変更を保存しますか?` と上書きの確認のモーダル (Esc はキャンセル、× なし)、ウィンドウを閉じる操作の確認と保存の待ち、エラーの文、参照切れの表示 (一覧の `参照切れ`、レーンの 3 つの文)、「再リンク」ボタン (実行中は無効)、差し替えで UI 状態を戻す (選択・範囲選択・縦スクロール・表示設定・未確定の入力)。 保存の最中は描画の間隔を 100 ms 以下
- [ ] **Step 1: テストを書く** — U1〜U18、S18、S30、S34、S51 の画面の部分、S12 と S42 の画面の部分、f003 の U10 の再実行、エラーの文と状態表示の文を期待値に含むすべての S の行 (feature doc の `## テスト` の前文のとおり vox-app のテストにする)
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を 3 回、clippy)。 アプリを起動して終了しないことを確かめる
- [ ] **Step 5: Commit** — `feat: プロジェクトのメニュー・確認・ステータス表示と再リンクの画面を追加する`
