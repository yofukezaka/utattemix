# ほかのアプリが動いている間はキャッシュの掃除で .pcm を消さない Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 起動したアプリがキャッシュのフォルダの下に自分だけのロックのファイルを作って OS のファイルロックを持ち続け、掃除は自分以外のロックのファイルを試して、ほかのアプリが動いている間は `.pcm` を消さない。

**Architecture:** vox-io に、ロックのファイルの作成と保持 (`InstanceLock`) と、ほかのアプリの判定 (`check_other_instances`) を置く。 判定のロックの試しは `FileOps` の新しいメソッド `probe_lock` を通し、偽の FS で「調べられない」場合を作れるようにする。 `clean_cache` は一時ファイルの削除の後、`.pcm` の削除の前に 1 回判定する。 vox-core の `Session` が最初の掃除の依頼より前にロックを取って持ち続け、自分のロックのファイルのパスを `CacheCleaner` 経由で `clean_cache` に渡す。

**Tech Stack:** Rust、標準ライブラリの `std::fs::File::{lock, try_lock, unlock}` (1.89 で安定。 rust-toolchain は 1.100.1)。 新しい依存は加えない

**Spec:** docs/superpowers/specs/2026-12-17-f083-cache-cleanup-with-other-instances.md (design doc: docs/superpowers/specs/2026-12-17-code-review-followup-design.md)

## Global Constraints

- ロックは標準ライブラリの `std::fs::File` のロックを使う。 新しい依存を加えない
- ロックのファイルは `pcm\` の外に置き、`.pcm`・`.pcm.tmp` の名前の規則に当たらない
- ほかのアプリが動いているときの掃除は `.pcm` を 1 つも消さない。 一時ファイルの削除 (24 時間より長く経ったものだけ) は続ける。 動いていないときの掃除は今と同じ
- ロックのファイルを調べられないときは、ほかのアプリが動いているとする (`.pcm` を消さない側に倒す)
- ほかのアプリのロックのファイルは、試しにロックが取れ、更新から 24 時間より長く経ったものだけを消す。 24 時間ちょうど、今より後の更新時刻、ロックが取れないものは消さない
- 自分のロックを取れなくても、起動と掃除を続け、画面に何も出さない
- 既存のテストの期待値 (literal) を変えない

## 実装計画で決めること への答え

- **置き場所と名前**: キャッシュのフォルダの下のフォルダ `instances\` に、`<プロセス ID>-<起動の時刻の UNIX 時刻のナノ秒>.lock` (例: `12345-1766000000123456789.lock`) を作る。 `create_new` で作り、同じ名前があれば (`AlreadyExists`) 末尾に `-<n>` (n = 1, 2, …、最大 100 回) を付けて作り直す。 判定が見るのは `instances\` の直下の、拡張子 `.lock` のファイルだけ (ほかの名前とフォルダは無視し、消さない)。 `instances\` がない (`NotFound`) ときは、ロックのファイルが 0 個 (動いていない) とする
- **自分のロックを取る形**: ファイルを作ったあと、`File::lock()` (取れるまで待つ) で排他のロックを取る。 ほかのアプリの判定の試しのロックはすぐ外れるので、待つ時間は短い。 試し直しの回数と間隔は持たない
- **判定の関数と型**: vox-io の新しいモジュール `crates/vox-io/src/instance_lock.rs`
  - `pub struct InstanceLock` (自分のロック。 ファイルのハンドルとパスを持つ)。 `pub fn acquire(cache_dir: &Path, now: SystemTime) -> io::Result<InstanceLock>`、`pub fn path(&self) -> &Path`。 `Drop` でロックを外してファイルを消す (失敗しても無視する)
  - `pub fn check_other_instances(cache_dir: &Path, own: Option<&Path>, now: SystemTime, fs: &dyn FileOps) -> OtherInstances`
  - `pub struct OtherInstances { pub running: bool, pub removed: Vec<PathBuf>, pub failed: Vec<PathBuf> }` (`removed`・`failed` は異常終了で残ったロックのファイルを消せたもの・消せなかったもの)
  - `FileOps` に `fn probe_lock(&self, path: &Path) -> io::Result<LockProbe>` を足す (既定は `RealFileOps` に任せる)。 `pub enum LockProbe { Free, Held, Gone }`。 実装は、作らずに開き (`OpenOptions::read(true).write(true)`)、`try_lock()` が成功すればすぐ外して `Free`、`TryLockError::WouldBlock` なら `Held`、開くときの `NotFound` は `Gone` (列挙の後に消えた)、ほかのエラーは `Err`
  - `clean_cache` に引数 `own_lock: Option<&Path>` を足す
- **判定の時機**: 1 回の掃除で 1 回。 一時ファイルの削除の後、`.pcm` の削除のループの前に `check_other_instances` を呼ぶ (使用量が上限以下でも呼ぶ。 異常終了で残ったロックのファイルを消すため)。 ただし、キャッシュのフォルダがフォルダでない・調べられない (今の `scan_cache` が早く返す場合) ときは判定を呼ばず、今と同じ結果を返す (既存のテスト `c8_a_reparse_point_or_a_file_as_the_cache_folder_is_zero` は `list_calls` が空で `CleanupReport::default()` と等しいことを確かめている)。 判定の後に起動したアプリとの競合の窓は、`.pcm` の削除のループの間 (ミリ秒の単位) に限られ、そのアプリの最初の読み込みはロックの後なので、消されても相手はデコードし直して続ける (feature doc のとおり受け入れる)
- **異常終了で残ったファイルを消す手順**: `probe_lock` は試しのロックを外してから返す。 その後、更新から 24 時間より長く経っていれば `fs.remove_file` で消す (`FileOps` を通す)。 外してから消すまでの間に、そのファイルを使い始めるアプリはない (名前はアプリごとに重ならず、すでにあるファイルを開いて使わないため)
- **Windows での書き方**: ロックのファイルは、自動保存の `session.lock` の `share_mode(0)` を真似ず、Rust の既定の共有モード (読み・書き・削除を共有) で開く。 `share_mode(0)` で開くと、ほかのアプリの `probe_lock` が開けずに常にエラー (動いている側) になり、異常終了の跡も消せない。 `probe_lock` は `OpenOptions::new().read(true)` で開けば足りる (`try_lock` は読み取りのハンドルでも排他のロックを試せる。 試せなければ `.write(true)` を足す)。 自分のロックのファイルかどうかは、ファイル名で比べる
- **偽の FS**: `cache_cleanup_tests.rs` の `FakeFs::list_dir` は、ないフォルダ (`cache/instances`) に `NotFound` を返す。 `NotFound` は「ロックのファイルが 0 個」なので、既存のテストは動いていない側のまま通る
- **自分のロックを持ち続ける所**: `Session` のフィールド `instance_lock: Option<InstanceLock>`。 `Session::new` で、`CacheCleaner` を作る前に `InstanceLock::acquire(&config.cache_dir, SystemTime::now())` を呼ぶ (失敗したら `None` で続ける)。 自分のパスを `CacheCleaner::new` に渡す。 `Session::release_instance_lock(&mut self)` (ロックを外してファイルを消し、`None` にする) を足し、アプリの正常な終了の処理 (`crates/vox-app/src/app/project_flow.rs` の `finish_shutdown`、`shutdown_autosave` の後) から明示的に呼ぶ。 eframe が `VoxApp` を drop するかに頼らないためである。 `Session` の drop でも同じく外して消す (二重に呼んでも害がない)。 同じキャッシュのフォルダで `Session` が 2 つ同時に生きると、後の `Session` の掃除が前のロックを「ほかのアプリ」と見て `.pcm` を消さなくなる。 アプリの本番のコードで `Session::new` を呼ぶのは `main.rs` の 1 か所だけである。 テストで同じキャッシュのフォルダを 2 つのセッションが共有していて失敗するものがあれば、期待値を変えずに報告する テストのセッションも一時のキャッシュのフォルダにロックを取る (アプリと同じ経路を通す)
- **ログ**: `CleanupReport` に `pub other_instances_running: bool`、`pub locks_removed: Vec<PathBuf>`、`pub locks_failed: Vec<PathBuf>` を足す (既存の `removed`・`failed` は `.pcm` と一時ファイルのまま混ぜない)。 `log_report` (`crates/vox-core/src/cache_cleaner.rs`) で、`other_instances_running` が真のとき「ほかのアプリが動いているため .pcm を消さなかった」旨を 1 行書き、`locks_removed`・`locks_failed` も書く。 既存のテストが `CleanupReport` を比べる所は `CleanupReport::default()` との比較だけで、足したフィールドは既定値 (`false`・空) なので期待値は変わらない
- **テストの手段**: ほかのプロセスのロックは、同じテストの中で別に開いたハンドルのロックで代える (Windows の `LockFileEx` はハンドルごと、Unix の `flock` は開いたファイルごとに効くので、同じプロセスの別のハンドルとも競合する)。 vox-io の判定と掃除は実際のファイル (`TempDir`) で、「調べられない」場合は偽の FS (`probe_lock`・`list_dir` がエラーを返す) で確かめる

## 検証項目と手段

| ID | 手段 | 置き場所 |
| --- | --- | --- |
| L1・L2・L3・L5 | `cargo test -p vox-io instance` | `crates/vox-io/src/instance_lock.rs` の tests |
| C1・C2・C3 | `cargo test -p vox-io` (`cache_cleanup_tests.rs` に足す。 C2 は既存のテストを期待値を変えずに通す) | `cache_cleanup_tests.rs` |
| L4・C4 | `cargo test -p vox-core instance` | `crates/vox-core/src/session.rs` か `cache_cleaner.rs` の tests |
| D1 | レビュー | docs |

## Review Focus

- `instances\` がないとき (初めての起動の前、テストの偽の FS) を「調べられない」と取り違えず、動いていないとすること (L1 のロックのファイル 0 個の場合を、フォルダがない場合とフォルダが空の場合の両方で確かめる)
- 列挙の後に消えたロックのファイル (`Gone`) を「調べられない」としないこと (ほかのアプリが正常に終了した直後の掃除で、`.pcm` を消せる)
- 自分のロックのファイルを試さないこと (自分のハンドルと同じパスを除く。 `own` が `None` のとき、つまり自分のロックを取れなかったときは全部を試す)
- 判定が試しに取ったロックを必ず外すこと (外し忘れると、動いているアプリの `File::lock` がずっと待つ)。 試しの後に同じファイルを別のハンドルでロックできることを確かめる
- `Session` を drop したあと、`instances\` に自分のファイルが残らないこと、ほかのテストのセッションと同じキャッシュのフォルダを使っても名前が重ならないこと

---

### Task 1: vox-io にロックのファイルと、ほかのアプリの判定を足し、掃除に組み込む

**Files:**
- Create: `crates/vox-io/src/instance_lock.rs`
- Modify: `crates/vox-io/src/fs_ops.rs` (`FileOps::probe_lock`、`RealFileOps` の実装、`LockProbe`)
- Modify: `crates/vox-io/src/cache_cleanup.rs` (`clean_cache` の引数 `own_lock`、`CleanupReport::other_instances_running`)
- Modify: `crates/vox-io/src/lib.rs` (公開: `InstanceLock`、`check_other_instances`、`OtherInstances`、`LockProbe`)
- Modify: `crates/vox-io/src/cache_cleanup_tests.rs` (呼び出しの形を合わせ、C1・C3 を足す)
- Modify: `crates/vox-core/src/cache_cleaner.rs` (`clean_cache` の呼び出しに `None` を渡してコンパイルを保つだけ。 自分のパスを渡すのは Task 2)

**Interfaces:**
- Produces: `InstanceLock::acquire(cache_dir: &Path, now: SystemTime) -> io::Result<InstanceLock>`、`InstanceLock::path(&self) -> &Path`、`check_other_instances(cache_dir: &Path, own: Option<&Path>, now: SystemTime, fs: &dyn FileOps) -> OtherInstances`、`clean_cache(cache_dir, limit_bytes, now, fs, pins, stop, own_lock: Option<&Path>) -> CleanupReport`、`CleanupReport::other_instances_running: bool`、定数 `pub const INSTANCES_DIR: &str = "instances"`

テストの時刻: 実際のファイルの更新時刻は `RealFileOps::set_modified` で決める。 `now` は引数で渡す。 24 時間 = 86_400 秒

- [ ] **Step 1: 失敗するテストを書く** (`instance_lock.rs` の tests。 実際のファイル、`TempDir`)
  - L1: `instances\` がないとき・空のとき `running == false`。 ほかのハンドルでロックしたファイルが 1 つあると `running == true`。 ロックしたファイル 1 つとロックしていないファイル 1 つでも `true`
  - L2: `InstanceLock::acquire` で取った自分のファイルだけがあり、`own = Some(lock.path())` のとき `running == false`。 同じ状態で `own = None` なら `true`
  - L3: ロックしていないファイル (作って閉じた。 異常終了の跡) だけなら `running == false`。 判定の後、同じファイルを別のハンドルで `try_lock` できる (試しのロックが外れている)。 偽の FS で `list_dir` がエラー (`NotFound` 以外) を返すと `true`、`probe_lock` がエラーを返すと `true`、`probe_lock` が `Gone` を返すと `false`
  - L5: ロックしていないファイルの更新時刻を `now − 86_401 秒` にすると判定のあと消え、`removed` に入る。 `now − 86_400 秒` (ちょうど) と `now + 1 秒` (今より後) は消えない。 ロックしたファイルは `now − 86_401 秒` でも消えない。 偽の FS で `remove_file` がエラーを返すと `failed` に入り、`running == false` のまま
  - `acquire`: `instances\` に `<pid>-<数字>.lock` の名前でファイルができ、更新時刻が作った時刻。 同じ名前のファイルがあらかじめあると `-1` を付けた名前で作る。 drop するとファイルが消える。 キャッシュのフォルダを作れない (親がファイル) と `Err`
  - 待つ形: 作ったファイルをほかのハンドルでロックし、100 ms 後に外すスレッドを動かして、ロックを取る関数が外れた後に成功する (`acquire` の中でロックを取る部分を `fn lock_waiting(file: &File) -> io::Result<()>` に分けてテストする)

  (`cache_cleanup_tests.rs`)
  - C1: 実際のファイルで、`instances\` にほかのハンドルでロックしたファイルがあり、使用量が上限を 1 バイト超えるとき、`.pcm` が 1 つも消えず、`bytes_after` が上限 + 1、`other_instances_running == true`。 上限ちょうどのときも何も消えない
  - C2: 既存のテストは `own_lock` に `None` を渡し、偽の FS (`instances\` がない) で期待値を変えずに成功する。 ロックしていないファイルだけがある実際のファイルで、上限を超えると今と同じ順で消える
  - C3: ほかのアプリが動いているとき、`now − 86_401 秒` の一時ファイルは消え、`now − 86_400 秒` と `now + 1 秒` は残る
- [ ] **Step 2: RED を確かめる** — Run: `cargo test -p vox-io instance` と `cargo test -p vox-io c1_` / Expected: コンパイルが失敗 (`InstanceLock`・`check_other_instances` がない)。 スタブ (常に `running == false`) にして L1・C1 が assert で落ちることも確かめる
- [ ] **Step 3: 実装する** — 上の「実装計画で決めること への答え」のとおり。 `clean_cache` は一時ファイルの削除の後に `check_other_instances` を呼び、`running` なら `.pcm` のループを飛ばす。 ロックのファイルの `removed`・`failed` を `CleanupReport` に足す
- [ ] **Step 4: GREEN** — Run: `cargo test -p vox-io`、`cargo test -p vox-core` / Expected: 失敗 0
- [ ] **Step 5: 検査してコミット** — `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` (警告 0)。 `git commit -m "fix: ほかのアプリが動いている間はキャッシュの掃除で .pcm を消さない判定を vox-io に足す"`

### Task 2: Session がロックを持ち、掃除に自分のロックを渡す。 文書を改める

**Files:**
- Modify: `crates/vox-core/src/session.rs` (`instance_lock` のフィールド、`Session::new`)
- Modify: `crates/vox-core/src/cache_cleaner.rs` (`CacheCleaner::new` に `own_lock: Option<PathBuf>`、`log_report`)
- Modify: `crates/vox-app/src/app/project_flow.rs` (`finish_shutdown` から `release_instance_lock` を呼ぶ)
- Modify: `docs/spec.md` (「キャッシュ設定」73〜78 行)、`docs/tech-spec.md` (54・56 行)、`docs/adr/0035-pcm-cache-limit-and-cleanup.md` (`## 影響と扱い` の保護の帰結の行。 既存の文は消さず追記)、`docs/glossary.md` (260 行の後)

**Interfaces:**
- Consumes: Task 1 の `InstanceLock`・`clean_cache(.., own_lock)`・`CleanupReport::other_instances_running`
- Produces: `CacheCleaner::new(cache_dir: PathBuf, fs: Arc<dyn FileOps>, pins: Arc<PcmPins>, own_lock: Option<PathBuf>) -> CacheCleaner`

- [ ] **Step 1: 失敗するテストを書く** (vox-core。 `test_support::config(TempDir)`)
  - L4: `Session::new` のあと、`<cache>\instances\` に `.lock` のファイルがちょうど 1 つあり、別のハンドルで `try_lock` できない (持ち続けている)。 最初の掃除の依頼 (`clean_requests()` などの既存のフック) の時点でファイルがある (順序)。 `Session` を drop すると、ファイルが消え、`instances\` の `.lock` は 0 個。 `release_instance_lock` を呼んだ後もファイルが消え、そのあと drop しても panic しない。 キャッシュのフォルダを作れない設定 (`cache_dir` の親がファイル) でも `Session::new` が成功し、最初の掃除の依頼が出る
  - C4: ほかのハンドルでロックした `.lock` を `instances\` に置き、使用量が上限を超える `.pcm` を置いた状態で、起動 (`Session::new`)、読み込みでキャッシュが増えたとき、上限を変えたとき (`set_cache_limit_gb`) の 3 つの契機の掃除のあと、どの `.pcm` も残り、ロックした `.lock` も残る。 キャッシュの使用量 (`measure`) は `.pcm` の合計と同じ (ロックのファイルは 0 バイト)
- [ ] **Step 2: RED** — Run: `cargo test -p vox-core instance` / Expected: FAIL (ロックのファイルができない、C4 で `.pcm` が消える)
- [ ] **Step 3: 実装する** — `Session::new` で `CacheCleaner` を作る前に `InstanceLock::acquire` を呼び、`Ok` ならフィールドに持ってパスを `CacheCleaner::new` に渡す。 `Err` なら `None` (画面に出さない。 ログに 1 行書いてよい)。 `CacheCleaner` はパスを持ち、`clean_cache` に `Some(&path)` を渡す。 `log_report` で `other_instances_running` を書く
- [ ] **Step 4: 文書を改める** — feature doc の `### 文書` のとおり。 spec.md の自動で消す規則に「ほかのウィンドウが開いている間は消さないため、使用量が上限を超えることがある」の行を加え、78 行の一時ファイルの規則がほかのウィンドウが開いていても続くことが分かる書き方にする。 tech-spec.md の 54・56 行、ADR 0035 の追記、glossary.md に `InstanceLock` (自分のロック)・`check_other_instances` (ほかのアプリの判定)・`instances\` (ロックのファイルのフォルダ) の行
- [ ] **Step 5: GREEN と検査** — Run: `cargo test --workspace` (失敗 0)、`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` (警告 0)
- [ ] **Step 6: コミット** — `git commit -m "fix: 起動したアプリがロックを持ち、ほかのアプリが動いている間は掃除で .pcm を消さない"`
