# 分離モデルの管理 (#467、f225) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 分離に使うモデルを、使う人が選んでダウンロードし、切り替えたり消したりできるようにする。

**Architecture:** vox-io がモデルのファイル (置き場所、受け取り、検証、削除) を扱う。 vox-core が通信の口 `ModelTransport`、ダウンロードと GPU の調べのジョブ、選択の決め方、f226 との契約を持つ。 vox-app がウィンドウ、メニュー、文を持つ。

**Tech Stack:** Rust、egui 0.38、WinHTTP (windows-sys 0.61)、sha2 0.11

**Spec:** [f225](../specs/2026-12-28-f225-separation-models.md)、[design doc](../specs/2026-12-28-vocal-separation-design.md)、Issue #467。 画面の文と条件の正本は f225。 本計画と食い違えば f225 を優先し、報告する。

## Global Constraints

- 画面の文は f225 の literal のまま使う (句点の後の半角の空白も含む)。 テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- モデルの一覧は vox-model の `SEPARATION_MODELS` だけ。 別の一覧も、識別子による分岐も作らない (T12)
- 通信するのは `ダウンロード` を押したときだけ。 テストと CI は通信せず、本物のモデルを使わない。 本物に触れるテストは `#[ignore]` にする
- 新しいコードのコメントは、周りと同じ日本語で、必要な所だけに短く書く
- 識別子は英語。 コミットは `<種別>: <要約> (#467)` の形で、帰属行は自分のセッションの指定に従う
- #521 が vox-core・vox-app の開く・保存・確認画面の流れを並行して変えている。 `session.rs`、`project_flow.rs`、`dialogs.rs`、`app.rs` の変更は小さくし、本体は新しいファイルに置く。 無関係な整形や移動をしない
- worktree の中で作業する。 ほかの worktree、ブランチ、プロセスに触れない。 プッシュしない
- 使ってよいライセンスは `deny.toml` の `allow` だけ。 依存を足したら ADR とライセンス表記を同じタスクで更新する

## 実装計画で決めること (Issue と f225) への答え

| 項目 | 決定 |
| --- | --- |
| HTTP | WinHTTP を windows-sys で直接呼ぶ。 TLS、証明書、プロキシの設定を Windows に任せられ、新しいクレートも、証明書の束のライセンス (webpki-roots の CDLA-Permissive-2.0) も入らない |
| SHA-256 | sha2 0.11 (`default-features = false`)。 `MIT OR Apache-2.0`、安全な Rust、SHA-NI を使う |
| 待ち時間の上限 | 名前の解決、接続、送信は 30 秒、受信は 60 秒 (1 回の読み込みごと) |
| 読み込みの単位 | 受け取り 64 KiB、検証 1 MiB |
| 応答しない通信のキャンセル | 通信は切り離した補助スレッドで行い、容量 16 のチャンネルで渡す。 ジョブのスレッドは 50 ms ごとにキャンセルを見るので、応答を待たずに終わる |
| 証明書の確かめが効いていること | `#[ignore]` のテストで `https://expired.badssl.com/`、`https://wrong.host.badssl.com/`、`https://self-signed.badssl.com/`、`https://untrusted-root.badssl.com/` が `Connection` で失敗し、`https://huggingface.co/` の本物の URL の先頭が読めることを手元で確かめる |
| 受け取りかけの名前 | `<正式な名前>.<プロセス ID>.<連番>.part`。 正式な名前と同じフォルダに置く |
| 前の異常終了の残り | そのモデルのダウンロードを始めるときと、削除するときに消す。 書いている間は共有なし (`share_mode(0)`) で開くので、別のアプリが受け取り中のものは消えない |
| 消させない印 | `ModelUse` (捨てると外れる `Arc<()>`)。 セッションがモデルごとに `Weak<()>` を持つ |
| ジョブの種類 | `JobKind::DownloadModel` と `JobKind::ProbeGpu` を足す。 `ProbeGpu` は `PitchMarks` と同じく行を出さない。 どちらも `install` でキャンセルしない |
| ホバーの説明 | `SeparationModel` の列から作る。 `runs_on_cpu` なら `GPU がない PC でも使えます`、そうでなければ `専用メモリが <n> GB 以上の GPU が要ります`。 列は必ずあるので、説明がないモデルはない |
| 大きさの数 `<n>` | `min_gpu_bytes` を 10 億で割る。 割り切れれば整数、割り切れなければ小数 1 桁に切り上げる |
| ウィンドウの幅 | 中身の幅 560 px。 まとまりの間 12 px、名前より下の行の字下げ 24 px (印 16 + 間 8) |
| 応答の番号 | 200 は成功。 401、404、410 は「ファイルがない」(Hugging Face は、ないリポジトリに 401 を返す。 2026-12-30 に確認)。 ほかは「ほかの応答」。 HTTPS から HTTP への転送は WinHTTP がたどらず 3xx のまま返るので「ほかの応答」になる |
| 契約の型と関数 | Task 1〜4 の Interfaces |

ジョブの内部の失敗 (スレッドを作れない、panic) は f225 の表にない。 `BadResponse` として扱う (`時間をおいて、もう一度` の案内がいちばん近い)。

## Review Focus

1. 応答しない通信の間のキャンセルとアプリの終了: すぐ終わる (Task 3 で、読み込みが止まったままの偽物で確かめる)
2. `ダウンロード済み` の後で、別のアプリやエクスプローラーでファイルが消えた: ウィンドウを開き直すと `ダウンロード` を押せる (Task 2 で確かめる)
3. 正式な名前に、大きさは合うが中身が違うファイルがある状態でのダウンロード: 残りが足りなくて始めたとき、壊れたファイルも受け取り直す (Task 1、3)
4. ダウンロードが終わる直前のキャンセル: 正式な名前になった後なら成功として知らせ、画面と実際が食い違わない (Task 3)
5. 終了の処理の途中 (保存待ち) の `ダウンロード`: 始まらない (Task 4)

## ファイルの構成

| ファイル | 役割 |
| --- | --- |
| `crates/vox-io/src/model_files.rs` (+ `model_files_tests.rs`) | モデルのファイルの置き場所、受け取り、検証、削除 |
| `crates/vox-io/src/fs_ops.rs` | `create_exclusive` を足す |
| `crates/vox-core/src/separation_choice.rs` (+ `_tests.rs`) | 保存した選択と GPU から、使うモデルを決める純粋な関数 |
| `crates/vox-core/src/separation_models.rs` (+ `_tests.rs`) | `Session` の側の状態と契約、GPU の調べのジョブ |
| `crates/vox-core/src/model_transport.rs` | 通信の口と失敗の種類 |
| `crates/vox-core/src/winhttp_transport.rs` | WinHTTP の実装。 `unsafe` はここだけ |
| `crates/vox-core/src/model_download_job.rs` (+ `_tests.rs`) | ダウンロードのジョブ |
| `crates/vox-core/src/test_doubles/model_transport.rs` | 両クレートのテストが使う通信の偽物と小さなモデル |
| `crates/vox-app/src/separation_models_window.rs` | ウィンドウ |
| `crates/vox-app/src/app_tests/separation_models.rs` | 画面のテスト |

---

### Task 1: モデルのファイルの置き場所、受け取り、検証、削除 (vox-io)

**Files:**
- Create: `crates/vox-io/src/model_files.rs`、`crates/vox-io/src/model_files_tests.rs`、`docs/adr/0062-model-download-winhttp-sha2.md`
- Modify: `crates/vox-io/src/fs_ops.rs`、`crates/vox-io/src/lib.rs`、`crates/vox-io/Cargo.toml`、`Cargo.lock`、`docs/adr/0016-app-windows-sys.md`、`THIRD-PARTY-NOTICES.txt` (スクリプトで作る)、必要なら `licenses/`

**Interfaces:**
- Consumes: `vox_model::{SeparationModel, SeparationModelFile}`、`FileOps`、`Flow`
- Produces:

```rust
/// FileOps に足す。 新しいファイルを、閉じるまでほかから開けず消せない形で作る (Windows の share_mode(0))。
fn create_exclusive(&self, path: &Path) -> io::Result<Box<dyn Write + Send>>;

#[derive(Clone)]
pub struct ModelFiles { /* root: PathBuf, fs: Arc<dyn FileOps> */ }

pub enum FileState { Valid, Invalid, Cancelled }   // Invalid: ない、大きさか SHA-256 が違う

pub enum ReceiveError {
    Cancelled,
    /// 作れない、書けない、読み直せない、名前を変えられない。
    Write(io::Error),
    /// 大きさか SHA-256 が合わない。
    Corrupted,
}

pub enum ModelCheck {
    Valid,
    Cancelled,
    /// ファイルがないか、大きさか SHA-256 が合わなかったので、そのモデルのファイルを消した。
    Removed,
    /// 同じく合わなかったが、消せなかった。
    RemoveFailed,
    /// 読めなかった。 何も消していない。
    Unreadable,
}

impl ModelFiles {
    pub fn new(root: PathBuf, fs: Arc<dyn FileOps>) -> ModelFiles;
    /// `<root>\<モデルの識別子>`
    pub fn model_dir(&self, model: &SeparationModel) -> PathBuf;
    /// すべてのファイルがあり、大きさが合うか。 中身は読まない。
    pub fn is_complete(&self, model: &SeparationModel) -> bool;
    /// 1 つのファイルの大きさと SHA-256 を確かめる。 `flow` を 1 MiB ごとに呼ぶ。
    pub fn check_file(&self, model: &SeparationModel, file: &SeparationModelFile,
        flow: &mut dyn FnMut() -> Flow) -> io::Result<FileState>;
    /// 使う直前の検証。 `flow` には、確かめ終えたバイト数の合計を渡す。
    pub fn check_before_use(&self, model: &SeparationModel, flow: &mut dyn FnMut(u64) -> Flow) -> ModelCheck;
    /// 受け取りを始める。 フォルダを作り、`.part` のファイルを作る。
    pub fn begin_file(&self, model: &SeparationModel, file: &'static SeparationModelFile) -> Result<IncomingFile, ReceiveError>;
    /// 使われていない `.part` を消す。 消せないものは残す。
    pub fn remove_leftovers(&self, model: &SeparationModel);
    /// 一覧にあるファイルと `.part` を消し、空になったフォルダも消す。 一覧のファイルが 1 つでも残れば Err。
    /// 途中で失敗しても、残りのファイルを消す。
    pub fn remove(&self, model: &SeparationModel) -> io::Result<()>;
}

/// 受け取り中のファイル。 `finish` が成功する前に捨てると、`.part` を消す。
pub struct IncomingFile { .. }
impl IncomingFile {
    /// 決まった大きさを超えたら Corrupted。
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), ReceiveError>;
    /// 閉じて、大きさと、読み直した SHA-256 を確かめ、正式な名前にする。 `flow` を検証の 1 MiB ごとと、名前を変える直前に呼ぶ。
    pub fn finish(self, flow: &mut dyn FnMut() -> Flow) -> Result<(), ReceiveError>;
}
```

- 名前を変えられなかったとき (別のアプリが先に置いて使っている場合) は、正式な名前のファイルを `check_file` で確かめ、`Valid` なら `.part` を消して成功とする。
- `check_before_use` でファイルがないとき (`NotFound`) は `Removed` と同じ扱いにする。

- [ ] **Step 1: 失敗するテストを書く** (`model_files_tests.rs`)。 テスト用のモデルは `const` で、`a.onnx` = `b"abc"` (3 バイト、SHA-256 `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`) と `a.onnx.data` = `b""` でない 2 つ目 `b"hello world"` (11 バイト、`b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9`) の 2 ファイルとする。 1 テスト 1 項目で、次を確かめる。
  - `model_dir` は `<root>\<id>`。 `is_complete` は、なし・1 つ目だけ・2 つ目だけ・2 バイト (1 バイト小さい)・4 バイト (1 バイト大きい) で `false`、そろって `true`
  - `begin_file` → `write(b"ab")` → `write(b"c")` → `finish` で、`a.onnx` が `abc` になり、フォルダにほかのファイルがない
  - `finish` の前はフォルダに `a.onnx.<pid>.<n>.part` だけがあり、`a.onnx` がない
  - `b"ab"` で `finish` すると `Corrupted`。 `b"abcd"` は `write` か `finish` で `Corrupted`。 `b"abd"` は `finish` で `Corrupted`。 どれも `.part` と `a.onnx` が残らない
  - `flow` が検証の途中で `Cancel` を返すと `Cancelled`、名前を変える直前だけ `Cancel` でも `Cancelled`。 どちらも何も残らない
  - `finish` せずに捨てると `.part` が残らない
  - 書き込みの失敗 (`create_exclusive` の `Err`、`write` の `Err`、`rename` の `Err`) は `Write`。 `rename` だけ失敗し、正式な名前に正しいファイルがあれば `Ok`、壊れたファイルなら `Write`
  - 同じモデルの `IncomingFile` を 2 つ同時に書いて両方 `finish` すると、どちらも `Ok` で中身が `abc`
  - `remove_leftovers` は、閉じた `.part` を消し、書いている途中の `IncomingFile` のものと、`a.onnx` と、関係のない `memo.txt` を残す
  - `check_before_use`: 正しければ `Valid`。 2 つ目の 1 バイトを変えると `Removed` で、両方のファイルが消える。 ファイルがないと `Removed`。 消すのに失敗すると `RemoveFailed`。 `open_read` の `NotFound` 以外の失敗で `Unreadable` になり、何も消えない。 `flow` が `Cancel` で `Cancelled` になり、何も消えない
  - `remove`: 2 つのファイルと `.part` とフォルダが消え、隣のモデルのフォルダは残る。 1 つ目を消せなくても 2 つ目は消え、`Err`。 もともとないときは `Ok`
- [ ] **Step 2: スタブを置いて RED を確かめる** — `cargo test -p vox-io model_files`。 アサーションで落ちること
- [ ] **Step 3: 実装する**。 SHA-256 は `sha2::Sha256`、期待値は 16 進の文字列で比べる (大文字と小文字は区別しない)。 `.part` の連番はプロセスで一意の `AtomicU64`
- [ ] **Step 4: GREEN を確かめる** — `cargo test -p vox-io`
- [ ] **Step 5: ADR 0062 を書く**。 題は「モデルのダウンロードに WinHTTP、検証に sha2 を使う」、`- 対象クレート: sha2, windows-sys`。 `docs/adr/README.md` のテンプレートに従い、次の案を比べる。 WinHTTP (採用)、ureq 3 + rustls (webpki-roots は CDLA-Permissive-2.0 で `deny.toml` にない)、ureq 3 + native-tls (SChannel。 クレートが増える)、reqwest (tokio が入る)、SHA-256 の Windows CNG (BCrypt。 `unsafe` が増える)。 事実は `Cargo.toml` とソース、crates.io で確かめて出典と日付を書く。 WinHTTP の設定 (待ち時間、クッキーなし、既定の資格情報を送らない、HTTPS から HTTP への転送をたどらない) も書く。 ADR 0016 に改訂の行と vox-core の `Win32_Networking_WinHttp` を足す
- [ ] **Step 6: 検査** — `pwsh scripts/update-license-notices.ps1`、`pwsh scripts/check-adr.ps1` (`True`)、`cargo deny check licenses`、`cargo test -p vox-app --test license_notices`
- [ ] **Step 7: コミット** — `feat: 分離モデルのファイルを受け取り、検証し、消せるようにする (#467)`

---

### Task 2: 選択の保存、GPU の調べ、使うモデルの決定 (vox-core)

**Files:**
- Create: `crates/vox-core/src/separation_choice.rs`、`separation_choice_tests.rs`、`separation_models.rs`、`separation_models_tests.rs`、`test_doubles/separation.rs` (GPU の答えを決め、止められる `VocalSeparator` の偽物と、小さなモデルの一覧)
- Modify: `settings_store.rs`、`settings_store_tests.rs`、`playback.rs`、`playback_tests.rs` (JSON の期待値)、`session.rs`、`job.rs`、`lib.rs`、`test_doubles.rs`、`crates/vox-app/src/status.rs`・`messages.rs`・`app/project_flow.rs` (網羅の腕)、`crates/vox-app/src/app_tests/audio.rs` (JSON の期待値)

**Interfaces:**
- Consumes: Task 1 の `ModelFiles`、`ModelCheck`
- Produces:

```rust
// separation_choice.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuState { Probing, Known(Option<GpuAdapter>) }   // 調べる前も Probing。 調べの失敗は Known(None)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveModel { pub model: &'static SeparationModel, pub device: SeparationDevice }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelUsability { Usable, Probing, NoUsableGpu }

/// CPU でも動くモデルはいつも Usable。
pub fn model_usability(model: &SeparationModel, gpu: &GpuState) -> ModelUsability;
/// ラジオボタンの印が付くモデル。 保存した選択が NoUsableGpu なら、一覧で最初の、CPU で動くモデル。
pub fn shown_model(models: &'static [SeparationModel], saved: &str, gpu: &GpuState) -> &'static SeparationModel;
/// 今使うモデル。 調べ終わるまで None。
pub fn active_model(models: &'static [SeparationModel], saved: &str, gpu: &GpuState) -> Option<ActiveModel>;

// settings_store.rs
pub struct StoredSettings { pub audio: AudioSettings, pub cache_limit_gb: u32, pub separation_model: String }
pub struct SettingsRead { pub audio: SettingsLoad, pub cache_limit_gb: u32, /* 文字列のときだけ */ pub separation_model: Option<String> }
pub fn read_stored_settings(dir: &Path, fs: &dyn SettingsFs) -> SettingsRead;   // 今の (SettingsLoad, u32) を替える
SettingsWriteKind::SeparationModel
Notice::SeparationModelNotSaved

// SessionConfig
pub separation_models: &'static [SeparationModel],   // 既定 SEPARATION_MODELS
pub models_dir: PathBuf,                             // 既定 %LOCALAPPDATA%\Utattemix\models
pub models_fs: Arc<dyn FileOps>,

// Session (separation_models.rs の impl Session)
pub fn separation_models(&self) -> &'static [SeparationModel];
pub fn start_gpu_probe(&mut self);                   // 始めていなければ始める。 2 回目からは何もしない
pub fn gpu_state(&self) -> &GpuState;
pub fn shown_separation_model(&self) -> &'static SeparationModel;
pub fn active_separation_model(&self) -> Option<ActiveModel>;
pub fn select_separation_model(&mut self, model: &'static SeparationModel);  // Usable でなければ何もしない
pub fn separation_model_files(&self) -> ModelFiles;  // f226 のジョブが model_dir と check_before_use に使う
pub fn separation_model_is_downloaded(&self, model: &SeparationModel) -> bool;  // 覚えている値
pub fn refresh_separation_models(&mut self);         // ディスクを見て覚え直す
pub fn hold_separation_model(&mut self, model: &SeparationModel) -> ModelUse;   // 捨てるまで消させない
pub fn separation_model_is_in_use(&self, model: &SeparationModel) -> bool;
pub fn remove_separation_model(&mut self, model: &'static SeparationModel) -> Result<(), RemoveModelError>; // InUse / Failed
/// f226 が、使う直前の検証で Removed か RemoveFailed になったときに呼ぶ。 覚え直し、出来事を出す。
pub fn report_unusable_model(&mut self, model: &'static SeparationModel, check: ModelCheck);

// SessionEvent
GpuProbeFinished,
SeparationModelBroken { model: &'static SeparationModel, removed: bool },
```

- 保存した選択 (`setting_name`) は `Playback` が、`cache_limit_gb` と同じ形で持つ。 一覧にない値と `None` は、一覧の先頭の `setting_name` として持つ。
- 印のモデルと同じものを選んでも、保存した値と違えば保存する (T4 の「使えない間に蒸留版を押す」)。 同じなら書かない。
- 覚える値は、セッションを作ったとき、`refresh_separation_models`、選ぶ、消す、ダウンロードの終わり、`report_unusable_model` で更新する。
- `install` は、`deferred_events` のうちこの feature の出来事 (Task 3 のものを含む) も捨てない。
- GPU の調べは `JobKind::ProbeGpu` の `JobDefinition`。 `probe` の `Err`、panic、スレッドを作れない場合は `Known(None)`。 `cancel_all_and_wait` で止まる。

- [ ] **Step 1: `separation_choice_tests.rs` を書く**。 `SEPARATION_MODELS` で、`{保存: distilled, full, unknown} × {Probing, Known(None), 2_999_999_999, 3_000_000_000, 5_999_999_999, 6_000_000_000}` の全組の `shown_model`・`active_model`・`model_usability` を literal の表で書く。 例: `full` × 5_999_999_999 は印が `蒸留版`、使うのは `蒸留版` と `Gpu`。 `full` × 6_000_000_000 は `本家版` と `Gpu`。 `distilled` × 2_999_999_999 は `Cpu`。 `full` × Probing は印が `本家版`、使うのは `None`
- [ ] **Step 2: 設定のテストを書く**。 鍵の順 (`cache_limit_gb` の直後)、往復、鍵なし・`"other"`・`1`・`null` で既定になりほかの設定は読めること、ほかの設定が壊れていてもこの値は読めること、前からある `settings.json` を開いただけではファイルを書かないこと、書けないと `SeparationModelNotSaved` が出て選んだ値を使い続け、次の成功で消えること
- [ ] **Step 3: `separation_models_tests.rs` を書く**。 起動と `refresh` では `probe` が 0 回、`start_gpu_probe` を 2 回呼んでも 1 回。 行 (`jobs()`) に出ない。 失敗で `Known(None)`。 終わると `GpuProbeFinished` が 1 回。 新規プロジェクトの差し替えをまたいでも続く。 起動し直しても選択が残る。 印を持つ間の `remove` は `InUse` でファイルが残り、捨てると消せる。 消しても選択ともう一方は変わらない。 外からファイルを消して `refresh` すると `is_downloaded` が `false`。 `report_unusable_model` で出来事が出て `is_downloaded` が `false`。 `cache_usage` の合計とプロジェクトの保存先に、モデルのファイルが入らない
- [ ] **Step 4: RED** — `cargo test -p vox-core separation` と `settings`
- [ ] **Step 5: 実装する**。 vox-app の網羅の腕: `status.rs` の `job_head` は `ProbeGpu` に `None`、`project_flow.rs` の `on_project_event` は `GpuProbeFinished` を無視し、`SeparationModelBroken` は「エラー」に、`removed` なら `「<名前>」が壊れていたため、削除しました。 「設定」→「ボーカル分離のモデル…」でダウンロードし直してください。`、そうでなければ Task 4 の消せないときの文を出す。 `notice_message` に `ボーカル分離のモデルの選択を保存できませんでした。 アプリを閉じるまでは、選んだモデルを使います。`
- [ ] **Step 6: GREEN** — `cargo test -p vox-core`、`cargo test -p vox-app audio`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 7: コミット** — `feat: 分離モデルの選択を保存し、GPU から使うモデルを決める (#467)`

---

### Task 3: ダウンロードのジョブと WinHTTP (vox-core)

**Files:**
- Create: `model_transport.rs`、`winhttp_transport.rs`、`model_download_job.rs`、`model_download_job_tests.rs`、`test_doubles/model_transport.rs`
- Modify: `job.rs`、`session.rs`、`separation_models.rs`、`lib.rs`、`test_doubles.rs`、`crates/vox-core/Cargo.toml` (`Win32_Networking_WinHttp`)、`crates/vox-app/src/status.rs`・`messages.rs`・`app/project_flow.rs`、`scripts/check-package.ps1` (`winhttp.dll` の 1 行。 出典の文書を確かめて書く)

**Interfaces:**
- Consumes: Task 1・2
- Produces:

```rust
// model_transport.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError { Connection, NotFound, BadResponse }
pub struct TransportResponse { pub content_length: Option<u64>, pub body: Box<dyn Read + Send> }
/// 終わるまで戻らないので、裏のスレッドで呼ぶ。 `https://` で始まらない URL は通信せずに BadResponse。
pub trait ModelTransport: Send + Sync { fn get(&self, url: &str) -> Result<TransportResponse, TransportError>; }

// winhttp_transport.rs
pub struct WinHttpTransport;
/// 応答の番号の読み方。
fn status_result(status: u32) -> Result<(), TransportError>;

// model_download_job.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelDownloadFailure { Connection, NotFound, BadResponse, Write, Corrupted }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelDownloadResult { Completed, Failed(ModelDownloadFailure), Cancelled }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelDownload { pub job: JobId, pub model: &'static SeparationModel, pub percent: u8 }
fn file_url(model: &SeparationModel, file: &SeparationModelFile) -> String;

// SessionConfig
pub model_transport: Arc<dyn ModelTransport>,        // 既定 WinHttpTransport
// Session
/// 動いているダウンロードがあるか、そのモデルがダウンロード済みなら始めない。
pub fn start_model_download(&mut self, model: &'static SeparationModel) -> Option<JobId>;
pub fn model_download(&self) -> Option<ModelDownload>;
// SessionEvent
ModelDownloadFinished { model: &'static SeparationModel, result: ModelDownloadResult },
// JobKind
DownloadModel   // file_name は display_name、行の頭は「モデルをダウンロードしています」
```

ジョブの流れ: 残りの `.part` を消す → ファイルごとに `check_file` で正しければ飛ばす → 補助スレッドで `get` し、`IncomingFile` に書く → `finish`。

- 進み具合は、段をファイルごと、重みを大きさとし、`percent` は 99 で止める。 すべてそろってから `finish()` で 100。 飛ばしたファイルは済んだものとして数える。
- 読み終わったときの判定: 受け取った量が `content_length` より少なければ `Connection`、そうでなく決まった大きさと違えば `Corrupted`。 読み込みの `Err` は `Connection`。
- `keeps_result_when_cancelled` は `Completed` のときだけ真。 キャンセルは `discarded` から `deferred_events` に `Cancelled` を積む。 アプリの終了では積まなくてよい。
- 補助スレッドは待たずに切り離す。 受け手がなくなれば終わる。

- [ ] **Step 1: ジョブのテストを書く**。 小さな 2 ファイルのモデルと、応答を 1 区切りずつ進められる偽の通信で、次を確かめる
  - 起動、選ぶ、消す、GPU の調べ、`refresh` で通信の回数が 0。 ダウンロードで渡る URL が、literal で `https://huggingface.co/<配布元>/resolve/<版>/<ファイル>` の 2 つだけ (本物の `SEPARATION_MODELS` の 3 つの URL も `file_url` で literal と比べる)
  - 終わると `Completed`、`is_downloaded` が `true`、進み具合が減らない。 1 つ目がそろった時点では `false`
  - 動いている間の 2 つ目の `start_model_download` は `None`。 途中で選択を変えても、始めたモデルが続く
  - 応答を待つ間、本文の途中、検証の途中 (`models_fs` の `open_read` を止める) のキャンセルで、`Cancelled` が 1 回、`.part` がなく、もう一度ダウンロードできる。 **読み込みが止まったままでも、キャンセルと `cancel_all_and_wait` が 5 秒以内に戻る**
  - 正式な名前になった後のキャンセルは `Completed`
  - `get` の 3 つの失敗、本文の途中の `Err`、`content_length` より短い本文、1 バイト短い・1 バイト長い本文 (`content_length` も同じ長さ)、中身の違い、書けない、で、決まった `ModelDownloadFailure`。 どれも `.part` がなく `is_downloaded` が `false`
  - 2 つ目で失敗した後のやり直しは、2 つ目の URL だけを取る。 1 つ目が大きさは同じで中身が違えば、両方を取る
  - 新規プロジェクトの差し替えで続き、終わりの出来事が届く
- [ ] **Step 2: RED** — `cargo test -p vox-core model_download`
- [ ] **Step 3: ジョブを実装し、GREEN にする**
- [ ] **Step 4: `status_result` と `https` でない URL のテストを書き、RED を確かめる**。 200 → `Ok`。 401、404、410 → `NotFound`。 199、201、206、301、302、400、403、429、500、503 → `BadResponse`。 `http://huggingface.co/x` と `ftp://x/y` は通信せずに `BadResponse`
- [ ] **Step 5: `WinHttpTransport` を実装する**。 `WinHttpOpen` (名乗りは `Utattemix`、`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`) → `WinHttpSetTimeouts(30_000, 30_000, 30_000, 60_000)` → `WinHttpConnect` (443) → `WinHttpOpenRequest` (`GET`、`WINHTTP_FLAG_SECURE`) → `WINHTTP_OPTION_REDIRECT_POLICY` = `DISALLOW_HTTPS_TO_HTTP`、`WINHTTP_OPTION_DISABLE_FEATURE` = `WINHTTP_DISABLE_COOKIES`、`WINHTTP_OPTION_AUTOLOGON_POLICY` = `HIGH` → 送信 → 受信 → 番号と `Content-Length` (桁あふれしないように文字列で読む) → 本文は `WinHttpReadData`。 `WINHTTP_OPTION_SECURITY_FLAGS` には触れない。 設定に失敗したら通信せずに `Connection`。 ハンドルは `Drop` で閉じ、`unsafe` ごとに `SAFETY` を書く
- [ ] **Step 6: `#[ignore]` のテストを書き、手元で 1 回動かす** — `cargo test -p vox-core winhttp -- --ignored --nocapture`。 4 つの badssl.com が `Connection`。 蒸留版の `duality_student_core_t1100.onnx` (5,539,495 バイト) を転送をたどって受け取り、大きさと SHA-256 が合う。 出力を報告に貼る。 通信できなければ、確かめていないと報告する
- [ ] **Step 7: vox-app の腕を足す**。 f225 の失敗の 5 つの文を `messages.rs` の `model_download_failure_message(name: &str, failure: ModelDownloadFailure) -> String` に置き、literal のテストを付け、`ModelDownloadFinished` の `Failed` で「エラー」に出す
- [ ] **Step 8: 検査** — `cargo test -p vox-core`、`cargo test -p vox-app messages`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 9: コミット** — `feat: 分離モデルをダウンロードするジョブを加える (#467)`

---

### Task 4: 「ボーカル分離のモデル」のウィンドウ (vox-app)

**Files:**
- Create: `crates/vox-app/src/separation_models_window.rs`、`crates/vox-app/src/app_tests/separation_models.rs`
- Modify: `main.rs`、`app.rs`、`app/menu.rs`、`app/dialogs.rs`、`messages.rs`、`app_tests.rs`、`app_tests/cache_settings.rs` (メニューの項目の一覧) と、項目の数で落ちるほかのテスト

**Interfaces:**
- Consumes: Task 2・3 の `Session` の関数と出来事
- Produces:

```rust
#[derive(Default)]
pub struct SeparationModelsWindow { .. }
/// 分離を待つ形で開いたウィンドウの終わり方。
pub enum ModelWaitOutcome { Ready, ClosedByUser }
impl SeparationModelsWindow {
    pub fn open(&mut self, session: &mut Session);                // メニュー。 覚え直し、GPU を調べる
    pub fn open_for_separation(&mut self, session: &mut Session); // f226。 開いていれば、待つ形に変える
    /// `enabled` は、終了の待ちでないか。 消せなかったときの文を返す。
    pub fn show(&mut self, ctx: &egui::Context, session: &mut Session, enabled: bool) -> Option<String>;
    pub fn take_wait_outcome(&mut self) -> Option<ModelWaitOutcome>;
}
```

- 待つ形では、`active_separation_model()` のモデルがダウンロード済みになったフレームで閉じて `Ready` を返す。 失敗とキャンセルでは開いたまま (f226 には `ModelDownloadFinished` で伝わる)。 本番からまだ呼ばない 2 つの関数には `#[cfg_attr(not(test), expect(dead_code, reason = "f226 (#468) が使う"))]` を付ける。
- 見た目は `theme::show_window`、`theme::radio`、`theme::primary_button`、`theme::hints`、`cache_settings_window.rs` の作法に合わせる。 ラジオボタンの行は `蒸留版（219 MB）`。 `ダウンロード済み` と `削除` は同じ行に置く。
- `削除` は、使用中は押せず `分離が終わると削除できます`。 押せるときのホバーは `もう一度ダウンロードすると、また使えます`。
- `ダウンロード` を押せない理由は、`GPU を調べ終わるとダウンロードできます` → `ダウンロード済みです` の順に見る。 ダウンロードの間は `ダウンロードしています… <n>%` と `キャンセル` に替わる。
- 選べないラジオボタンの理由は `GPU を調べ終わると選べます` と `この PC には、<名前>に使える GPU がありません`。
- 長い文は 560 px で折り返す。

- [ ] **Step 1: 画面のテストを書く**。 Task 2・3 の偽物を `SessionConfig` に渡す。 本物の一覧 (文面) と、小さなモデルの一覧 (動き) を使い分ける
  - T1: メニューが `["オーディオ設定…", "キャッシュ設定…", "ボーカル分離のモデル…"]`。 自己責任の文と、2 つのモデルの全行の literal。 3 つのホバー。 開いたまま再生と編集ができる
  - T2: 初めは蒸留版の印。 `ダウンロード` で選んだモデルだけが入り、`ダウンロード済み` と `削除` が出て、`ダウンロード` が押せず理由が出る。 もう一方も入れられる。 途中で選択を変えても続き、`ダウンロード` は出ない
  - T3・T4: GPU の 5_999_999_999 と 6_000_000_000、調べている間、失敗。 印、押せるか、理由。 本家版を保存 → GPU なしで起動 → 蒸留版の印 → `settings.json` は `full` のまま → GPU ありで起動すると本家版。 GPU なしで蒸留版を押すと `distilled` になり、GPU ありでも蒸留版
  - T5: 書けない `settings_fs` で、決まった文がステータス表示に出て、印は選んだモデルのまま
  - T6・T7: 2 か所の `%` が同じ値で出る。 ウィンドウとステータス表示のどちらの `キャンセル` でも止まり、もう一度押せる。 ウィンドウを閉じても、新規プロジェクトでも続く。 アプリを閉じると確認なしで閉じ、`.part` が残らない。 終了の待ちの間は `ダウンロード` を押せない
  - T8: 5 つの文がそれぞれ「エラー」に出る
  - T9・T10: `check_before_use` に落ちたモデルを `report_unusable_model` で知らせると、決まった文が出て `ダウンロード済み` が消える。 `削除` で消えて、もう一方と選択は変わらない。 `hold_separation_model` の間は押せず理由が出る。 消せないと `「<名前>」を削除できませんでした。 ほかに開いている Utattemix があれば閉じて、もう一度削除してください。`
  - T11: 待つ形の 5 通り (成功、ダウンロード済みへの選び直し、失敗、キャンセル、× で閉じる)
  - T12: 3 つ目のモデル (`min_gpu_bytes: 6_500_000_000`、CPU 不可) を足した一覧で、表示、選択、ダウンロード、検証、削除が動き、ホバーが `専用メモリが 6.5 GB 以上の GPU が要ります`。 本家版の下限を 8_000_000_000 にすると `8 GB`
- [ ] **Step 2: RED** — `cargo test -p vox-app separation_models`
- [ ] **Step 3: 実装し、GREEN にする**
- [ ] **Step 4: 画面を画像にして見る**。 蒸留版だけ入手済み、GPU を調べている間、ダウンロード中の 3 枚を、指示された一時フォルダに出して報告する (リポジトリに入れない)
- [ ] **Step 5: 検査** — `cargo test -p vox-app`、clippy、fmt
- [ ] **Step 6: コミット** — `feat: ボーカル分離のモデルを選ぶウィンドウを加える (#467)`

---

### Task 5: 文書とモデルの採用の ADR

**Files:**
- Create: `docs/adr/0065-separation-models.md`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/tech-stack.md`、`docs/glossary.md`、`docs/design-system.md`、`docs/release.md` (配布物の確認に通信の項目が要る場合だけ)、`packaging/readme.txt`

- ADR の番号は、0063 を #491、0064 を #512 が使うため、0065 にする。

- [ ] **Step 1: ADR 0065** (`- 対象クレート: なし`)。 確認した日は 2026-12-30。 モデルごとに、出典の URL と版、許諾文の引用、学習データの条件の扱いを書く
  - 蒸留版: `musetric/mel-band-roformer-duality-student-onnx` @ `741b477ba585290d0a5ca6310ad44230be544c62` の README。 メタデータ `license: apache-2.0`、本文 `Apache-2.0, as the weights it is exported from.`。 LICENSE のファイルはない。 元の重み `musetric/mel-band-roformer-duality-student` の README に `Apache-2.0, as the teacher's weights it starts from.` と、学習の曲 2,829 曲が公開ライセンスで MUSDB18-HQ は評価だけに使うこと。 教師の `Aname-Tommy/Mel-Band-Roformer_Duality` は `license: apache-2.0`。 教師の学習データは、musetric の教師の ONNX の README が `Training-data provenance of the upstream weights is undocumented.` としている
  - 本家版: `audiojs/mel-roformer` @ `c1aba02c00a0bee852d6754fe6ede8164f90a4b3` の `LICENSE` (MIT、`Copyright (c) Kimberley Jensen`) と README の `MIT (LICENSE), as the checkpoint's repository states.`。 元の重み `KimberleyJSN/melbandroformer` @ `ac9b0614ab3cd7f77219e18ba494dfd93956c348` は `license: mit`。 作者の回答 (KimberleyJensen/Mel-Band-Roformer-Vocal-Model の Issue #18) `you are free to use these models and redistribute them in any way you like`。 学習データは、調査の記録のとおり MUSDB18 と MoisesDB を含む
  - 決定: 同梱せず、使う人がダウンロードする。 重みのライセンスで採用を判断し、学習データの条件は画面の文で知らせる。 版と SHA-256 を固定する。 既定は蒸留版
- [ ] **Step 2: 引用を配布元で確かめ直す**。 上の URL の生のファイルを取り、引用が文字どおりあるか、画面の作者とライセンス (`SEPARATION_MODELS`) と合うかを確かめる
- [ ] **Step 3: ほかの文書**。 f225 の `### 文書` と design doc の `### 文書の更新` の f225 の欄のすべて。 `docs/spec.md` は設定の項目、ウィンドウの動き、`## エラー` のダウンロード・検証・削除の文。 `docs/tech-spec.md` は設定の鍵 (5 つになる)、モデルの置き場所、ジョブの種類、通信、f226 との契約。 `docs/design-system.md` は別ウィンドウの一覧と主なボタンの一覧。 `docs/glossary.md` は分離モデル、蒸留版、本家版、使える GPU。 `packaging/readme.txt` は、通信するのはモデルをダウンロードするときだけであること、置き場所 `%LOCALAPPDATA%\Utattemix\models`、設定のウィンドウで消せること。 この PR だけでは分離はまだ使えないので、分離できるとは書かない
- [ ] **Step 4: 検査** — `pwsh scripts/check-adr.ps1`、`cargo test -p vox-app --test license_notices`、足したリンクの先があること
- [ ] **Step 5: コミット** — `docs: 分離モデルの管理を仕様に書き、モデルの採用を ADR に記録する (#467)`

---

## 仕上げ (オーケストレーター)

- 規約の手順 4 の 4 つの検査と、`pwsh scripts/update-license-notices.ps1 -Check`、`pwsh scripts/check-adr.ps1`
- 本物の通信での通し: 一時フォルダを `models_dir` にして、蒸留版のダウンロード、途中のキャンセル、検証、削除を `#[ignore]` のテストで 1 回動かす
- マージの直前に `git ls-tree` で ADR の番号の重なりを確かめる
