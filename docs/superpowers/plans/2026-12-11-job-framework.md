# ジョブの共通の部品 (f016) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** vox-core のジョブの進捗・キャンセル・panic の捕捉・結果の受け渡しを共通の部品 (`JobDefinition`・`JobContext`) にし、既存の 3 種 (読み込み、プロジェクトを開く、再リンク) を載せ替える。 ユーザーから見える挙動は変えない。

**Architecture:** `crates/vox-core/src/job.rs` に、種類ごとの定義のトレイト `JobDefinition` (結果の型を関連型で持つ)、本体に渡す口 `JobContext`、ジョブの一覧と 1 本のチャンネルを持つ `JobHost` を置く。 `Session` は `JobHost` を 1 つ持ち、`poll` は届いた結果を種類を見ずに「その定義の反映の処理」に渡す。 3 種の定義は `load_job.rs`・`relink.rs`・`project_session.rs` に置く。 1 ジョブ 1 スレッドのままとする。

**Tech Stack:** Rust 1.100.1、crossbeam-channel、tracing (依存は増やさない)。

**Spec:** [docs/superpowers/specs/2026-12-11-f016-job-framework.md](../specs/2026-12-11-f016-job-framework.md) (Issue #27)。 design doc は [2026-12-11-phase2-preparation-design.md](../specs/2026-12-11-phase2-preparation-design.md) (合意要件 1・2・15)。

## Global Constraints

- ユーザーから見える挙動を変えない。 既存のテストの期待値 (literal) を変えない (型や関数の名前・引数の変更に合わせた書き換えだけを許す)
- 公開の API を変えない: `JobId`・`JobKind`・`JobStatus`・`ObserverHook`・`SessionConfig`・`SessionEvent`、`Session` の `start_load`・`open_project`・`recover`・`start_relink`・`relink_running`・`poll`・`jobs`・`has_running_jobs`・`cancel_job`・`cancel_all_and_wait`・`is_opening`。 vox-app のコードは変えない
- `Session::poll` の出来事の順番を変えない: 前回までに積んだ出来事 → 保存の結果 → 自動保存 → ジョブの結果 (届いた順) → 開いたプロジェクトの差し替え → 復旧の進行 → 再生の出来事
- 進捗の整数は今と同じ値にする。 整数の更新は、`ObserverHook` の受け手 (`extra`) を呼ぶ前に行う (更新 → キャンセルの旗 → `extra` → 旗、の順)
- ログの内容 (重要度、`kind`・`job`・`path`・`error`・`task`・`panic_message` の値、行の数) を変えない。 ワーカーは `logging::inherit` で購読者を引き継ぐ
- `JobId` の採番は今の `static NEXT_JOB_ID` のまま (セッションをまたいで一意)。 `ObserverHook` は、ジョブを始めたスレッドで、採番の直後・スレッドを作る前に、始めた順に 1 回ずつ呼ぶ
- `Session` を捨てるとき (`Drop`) は、旗を立てるだけで待たない。 `cancel_all_and_wait` は今と同じ (旗 → 1 つずつ待つ → 1 つにつき「job cancelled」1 行 → 届いていた結果を捨てる → 保留の差し替えを捨てる → 保存を待つ)
- 保存・自動保存・設定の書き込み・出力のワーカー・ログのスレッドは載せ替えない
- 依存を増やさない。 rayon を入れない。 ジョブの種類を増やさない (`JobKind` に変種を足さない)
- 新しいテストの期待値は literal で書く。 境界を持つ振る舞いは境界の両側で確かめる
- コミットは実装者が行い、プッシュしない。 コミットメッセージは `<種別>: <要約>` (要約は日本語)

## 実装計画で決めること (feature doc) への答え

| 項目 | 決めたこと |
| --- | --- |
| `JobDefinition`・`JobContext` の形 | トレイト `JobDefinition` (関連型 `Output`) と構造体 `JobContext`。 Task 2 の Interfaces |
| 段階と重みの宣言、開くジョブの整数 | 定義が始めの段階の重みの列を返し、本体が `JobContext::add_stages` で足す。 整数は定義の `percent` が段階の列から求める。 既定の実装は `floor(Σ(重み × 割合) × 100 ÷ Σ重み)` で、全段階が 1.0 以上のときだけ 100、それ以外は 99 以下。 読み込みと再リンク (重み 1 が 3 つ) では、今の式 `(f0 + f1 + f2) × 100 ÷ 3` と同じ演算の順になる。 開くジョブは `percent` を上書きし、今の式 `floor((F + Σ((h + d + p) ÷ 3)) ÷ (N + 1) × 100 + 1e-9)` を 0〜99 に収めた値を同じ演算の順で求め、100 は本体の最後の `JobContext::finish` だけが出す (`docs/thoughts/` に記録する) |
| vox-io の `LoadObserver`・`Stage` とのつなぎ方 | `JobContext::observer(base)` が `LoadObserver` を返す。 `Stage::Hash`・`Decode`・`Peaks` を段階 `base`・`base + 1`・`base + 2` に写し、更新 → 旗 → `extra` → 旗の順で動く。 `extra` (`ObserverHook` の受け手) は `JobContext` が持つ |
| テスト専用のジョブ定義 (J1) | `job_tests.rs` の中の定義。 `kind()` は `JobKind::Load` を返し、`Session` の `pub(crate) fn start_job` で動かす。 `#[cfg(test)]` の中だけにあり、本番のステータス表示には現れない |
| スレッドを作れなかった場合 | `JobHost` に `#[cfg(test)]` の口 (次の 1 回だけスレッドの作成を失敗させる) を持たせ、`Session` の `#[cfg(test)]` の関数から使う |
| ワーカースレッドの名前 | 今のまま (`load-job-{id}`・`open-job-{id}`・`relink-job-{id}`)。 定義が接頭辞を返す |
| 検証の手段 | `## 検証コマンド` と各 Task のテスト |

## 検証コマンド

対象は `crates/vox-core/src` の、名前が `_tests.rs`・`test_support.rs` で終わらないファイル (`job.rs` の `#[cfg(test)]` の部分を除く)。

| ID | 確かめること | 期待 | 検証項目 |
| --- | --- | --- | --- |
| V1 | `JobResult`・`JobMessage`・`JobObserver`・`OpenProgress`・`SourceObserver`・`EntryKind` を探す | 0 件 | J7 |
| V2 | `"job started"`・`"job completed"`・`"job failed"`・`"job cancelled"` を探す | `job.rs` だけ | J11 |
| V3 | `catch_unwind` と `thread::Builder` を探す | `job.rs` と、保存 (`session.rs` に各 1 件)・`autosave.rs`・`settings_store.rs`・`playback.rs`・`logging.rs` だけ。 `log_panic("load"`・`log_panic("open_project"`・`log_panic("relink"` は 0 件 | J7、J11 |
| V4 | `AtomicU8` を探す | `job.rs` だけ | J7 |
| V5 | `session.rs` の `fn poll` の本体から `JobKind::` と、種類ごとの結果の型の名前を探す | 0 件 | J8 |
| V6 | `git diff --name-only origin/main...HEAD -- crates/vox-app Cargo.toml Cargo.lock "crates/*/Cargo.toml"` | 出力なし | 公開の API、依存 |
| V7 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` | すべて成功。 既存のテストの件数が減らない | J5、J9、J10 |

## Review Focus

1. 進捗の整数が境界で 1 ずれる (演算の順、`+ 1e-9`、99 で止める、100 を出す時点) → Task 1 の特性のテストと、Task 2 の新旧の式の突き合わせ
2. `poll` の出来事の順番、終わった順の反映、トランザクションの最中の読み込みの保留 → 既存のテスト (J5) を変えずに通す
3. 旗を立てたジョブの結果を、失敗でも反映しない。 復旧のジョブは、旗を立てたキャンセルのときだけ復旧のキャンセルの扱いになる (本体が自分でキャンセルを返したときは呼ばない) → 既存の復旧のテストと Task 3 のテスト
4. panic とスレッドを作れなかった場合の結果とログ (スレッドを作れなかった場合は「panic caught」を書かない) → Task 1・Task 3 のテスト
5. `cancel_all_and_wait` が待つこと、`Drop` が待たないこと → 既存のテストと Task 2 のテスト

---

### Task 1: 今の挙動を確かめるテストを足す (載せ替えの前)

本番のコードは変えない。 どれも今のコードで成功する (成功しない場合は、本番のコードを直さずに止まって報告する)。

**Files:** `crates/vox-core/src/relink_tests.rs`、`project_tests.rs`、`session_tests.rs`、`logging_events_tests.rs`、`recovery_tests.rs`、`test_support.rs` (既存の補助を使う。 panic させる `ObserverHook` は `logging_events_tests.rs` と `recovery_tests.rs` にあるので、`test_support.rs` に移して共有してよい)

- [ ] **Step 1: テストを書く**

| テスト | 確かめること (期待値は literal) | 検証項目 |
| --- | --- | --- |
| `j2_relink_progress_*` (4 件) | 再リンクのジョブを、`session_tests.rs` の `l28_a`〜`l28_d` と同じ止め方で止めて `jobs()` の `percent` を読む: ハッシュが半分で 16、デコードの前で 33、ピークが半分で 83、同じ内容のキャッシュがあるときのピークの前で 66。 `kind` は `JobKind::Relink` | J2 |
| `j2_relink_progress_never_decreases_and_ends_at_100` | 通知ごとに止めて読むと、減らず、最後の通知 (ピーク 1.0) より前は 99 以下、最後の通知で 100 | J2 |
| `j3_open_progress_with_no_source_*` | ソース 0 個のプロジェクトを開く: 読み取りの前は 0、完了して差し替わるまでに `jobs()` で読める値は 99 以下、差し替えの後はジョブがない | J3 |
| `j3_open_progress_with_one_source_*` | ソース 1 個: 読み取りの後で 50、ハッシュが半分で 58、ピークが半分で 91、最後の通知 (ピーク 1.0) で止めたとき 99 | J3 |
| `j4_a_panicking_load_reports_decode_failed_with_the_file_name` | 読み込みの本体が panic すると、出来事が `LoadFailed(LoadError::DecodeFailed { file_name })` (ファイル名は読んだファイルの名前) の 1 件だけで、トラックが増えず、ジョブがなくなる | J4 |
| `j4_a_panicking_open_reports_cannot_open` | 開く (復旧でない) の本体が panic すると、`ProjectOpenFailed { path, failure: CannotOpen }` の 1 件で、ドキュメントが変わらない | J4 |
| `j4_a_panicking_relink_reports_unreadable` | 再リンクの本体が panic すると、`RelinkUnreadable { hash, path }` の 1 件で、参照切れのまま | J4 |
| `dropping_the_session_requests_cancel_and_does_not_wait` | 止めたジョブがあるセッションを捨てると、すぐ戻り (止めたままでも戻る)、その後に再開させたジョブの受け手が `Flow::Cancel` を受け取る | Review Focus 5 |

復旧のジョブの panic (`a_panic_in_the_open_job_keeps_the_original_and_is_not_reported_as_broken`) は既存のテストがある。

- [ ] **Step 2: `cargo test -p vox-core` が成功する。 各テストが見ている値を一時的に変えて (例: 本番の panic の結果を別の値にする)、失敗することを確かめて元に戻す**
- [ ] **Step 3: コミット** — `test: ジョブの進捗と panic の今の挙動を確かめるテストを加える`

### Task 2: 共通の部品 (J1・J6)

**Files:**
- Modify: `crates/vox-core/src/job.rs` (共通の部品を足す。 古い `JobResult` などはこの Task では残す)、`session.rs` (`JobHost` を持ち、`poll` の「ジョブの結果」の位置で、古いチャンネルの結果の後に新しい経路の結果を処理する。 `jobs`・`has_running_jobs`・`cancel_job`・`cancel_all_and_wait`・`Drop` が両方を扱う)
- Create: `crates/vox-core/src/job_tests.rs`

**Interfaces (Produces。 名前と意味は変えない。 引数の細部と内部の持ち方は実装者が決めてよい):**

```rust
pub(crate) trait JobDefinition: Send + Sync + 'static {
    type Output: Send + 'static;
    fn kind(&self) -> JobKind;
    fn row_name(&self) -> String;              // JobStatus::file_name
    fn log_path(&self) -> &Path;               // ログの path
    fn thread_prefix(&self) -> &'static str;   // "load-job" など。 名前は "{prefix}-{id}"
    fn stages(&self) -> Vec<f64>;              // 始めの段階の重み
    fn percent(&self, stages: &[StageProgress]) -> u8 { /* 既定の式 */ }
    fn run(&self, ctx: &JobContext) -> Self::Output;          // ワーカースレッド
    fn on_panic(&self) -> Self::Output;
    fn on_spawn_failed(&self) -> Self::Output;
    fn outcome(&self, output: &Self::Output) -> JobOutcome;    // ログ用
    fn apply(&self, id: JobId, output: Self::Output, session: &mut Session, events: &mut Vec<SessionEvent>); // UI スレッド
    fn discarded(&self, _id: JobId, _session: &mut Session) {} // 旗を立てたジョブの結果を捨てたとき
}
pub(crate) struct StageProgress { pub weight: f64, pub fraction: f64 }
pub(crate) enum JobOutcome { Completed, Failed(String), Cancelled }

impl JobContext {
    pub(crate) fn id(&self) -> JobId;
    pub(crate) fn is_cancelled(&self) -> bool;
    pub(crate) fn report(&self, stage: usize, fraction: f64);  // 更新だけ (extra を呼ばない)
    pub(crate) fn report_many(&self, updates: &[(usize, f64)]); // 複数の段階を 1 回で更新し、整数を 1 回だけ更新する
    pub(crate) fn add_stages(&self, weights: &[f64]) -> usize; // 足した最初の段階の番号
    pub(crate) fn finish(&self);                                // 整数を 100 にする
    pub(crate) fn observer(&self, base: usize) -> impl LoadObserver + '_;
}
impl Session { pub(crate) fn start_job<D: JobDefinition>(&mut self, definition: D) -> JobId; }
```

**共通の部品の動き:**
- 定義は採番の前に作るので、`apply` と `discarded` は `JobId` を受け取る (開くジョブが復旧のジョブかを判定するのに使う。 レビューを受けて計画から足した)
- `start_job`: 採番 → 「job started」(`kind`・`job`・`path`) → `ObserverHook` があれば呼んで受け手を得る → スレッドを作る (`logging::inherit`) → 一覧に加える。 スレッドの中: `catch_unwind` で `run` を呼び、panic なら `logging::log_panic(kind の名前, payload)` を書いて `on_panic()` を結果にし、結果を 1 本のチャンネルで送る。 スレッドを作れなかったら、`on_spawn_failed()` を同じチャンネルで送る (「panic caught」は書かない)。 `kind` の名前は今のとおり `"load"`・`"open_project"`・`"relink"`
- 結果の受け取り (`poll` の中): 届いた順に、一覧から外してスレッドを待つ。 一覧にないジョブの結果は捨てる。 旗が立っていれば、結果によらず「job cancelled」を書いて `discarded` を呼ぶ。 立っていなければ `outcome` を見て、`Completed` は「job completed」、`Failed(e)` は「job failed」(`error` は `e`)、`Cancelled` は「job cancelled」を書き、`Cancelled` 以外は `apply` を呼ぶ
- `report`: 割合を 0〜1 に収め、有限でない値は無視し、その段階の割合を減らさない。 そのあと `percent` で整数を求め、減らさない (`fetch_max`)。 `finish` は 100 を入れる
- 既定の `percent`: `Σ(weight × fraction)` を段階の順に足し、`× 100.0 ÷ Σweight` の小数部を切り捨てる。 全段階の `fraction` が 1.0 以上なら 100、そうでなければ 99 以下に収める。 段階がなければ 0
- `observer(base)`: `progress(stage, fraction)` で、`report(base + 段階の番号, fraction)` → 旗が立っていれば `Flow::Cancel` → `extra` があれば呼び、`Cancel` なら `Cancel` → もう一度旗を見る → `Flow::Continue`

- [ ] **Step 1: テストを書く (RED)** — `job_tests.rs`。 テスト専用の定義 (段階の重み 1 と 3、`kind()` は `JobKind::Load`、本体はテストが門で 1 歩ずつ進める) を `Session::start_job` で動かす

| テスト | 確かめること | 検証項目 |
| --- | --- | --- |
| `j1_progress_follows_the_weights` | 割合 (0, 0) で 0、(1, 0) で 25、(0, 1) で 75 (別のジョブ)、(0.5, 0.5) で 50、(1, 0.99) で 99、(1, 1) で 100 | J1 |
| `j1_progress_never_decreases_and_ignores_bad_values` | (1, 0) の後に段階 0 へ 0.5 を報告しても 25 のまま。 NaN・無限大は無視。 -1 は 0、2 は 1 として扱う | J1 |
| `j1_added_stages_change_the_total` | 重み 1 の段階 1 つで始め、割合 1 の前に重み 1 の段階を 1 つ足すと、(1, 0) で 50。 `finish` で 100 | J1 |
| `j1_cancel_stops_the_job_and_nothing_is_applied` | `cancel_job` の後、本体の `is_cancelled()` が真になり、`apply` が呼ばれず、`discarded` が 1 回呼ばれ、出来事がなく、ジョブがなくなる。 本体が完了の結果を返しても反映しない | J1 |
| `j1_a_panic_delivers_the_defined_result` | 本体が panic すると、`on_panic()` の結果が `apply` に届き、アプリは落ちず、「panic caught」が 1 行 (`task=load`) | J1 |
| `j1_a_spawn_failure_delivers_the_defined_result` | スレッドの作成を失敗させると、`on_spawn_failed()` の結果が `apply` に届き、「job started」が 1 行、「panic caught」が 0 行 | J1 |
| `j6_a_stopped_job_does_not_block_another` | 2 つ始め、1 つ目の本体を止めたまま、2 つ目が完了して `apply` が呼ばれる。 そのあと 1 つ目を進めると完了する | J6 |
| `the_observer_updates_before_calling_the_hook` | `ObserverHook` の受け手が呼ばれた時点で、`jobs()` の `percent` がその通知を反映している。 受け手が `Flow::Cancel` を返すと `observer` が `Cancel` を返す | Global Constraints |
| `default_percent_matches_the_load_formula` | 既定の `percent` (重み 1 が 3 つ) と `vox_io::percent(f0, f1, f2)` が、`f` を 0・1/1000 刻み・1 の組み合わせ (各 0〜1 の 101 点 × 3) で一致する。 literal の点: (0.57, 0, 0) で 18、(1, 1, 0.999) で 99、(1, 1, 1) で 100 | J2 |

- [ ] **Step 2: 失敗を確かめる → 実装する → `cargo test -p vox-core` が成功する**
- [ ] **Step 3: `cargo fmt`・`cargo clippy`・`cargo test --workspace` が成功する**
- [ ] **Step 4: コミット** — `refactor: ジョブの共通の部品 (JobDefinition・JobContext) を加える`

### Task 3: 3 種の載せ替えと古い部品の削除 (J2〜J5、J7〜J11)

**Files:**
- Create: `crates/vox-core/src/load_job.rs` (読み込みの定義)
- Modify: `crates/vox-core/src/relink.rs` (再リンクの定義)、`project_session.rs` (開くジョブの定義)、`session.rs` (`start_load`・`start_open_named`・`start_relink` が `start_job` を呼ぶ。 `poll` から種類ごとの分岐を消す)、`job.rs` (古い `JobResult`・`JobMessage`・`JobObserver`・`EntryKind`・`run_job` と、古いチャンネルを消す)、`lib.rs`
- Modify: `docs/glossary.md` (`## プロジェクト` の「ジョブ」の行の後に `JobDefinition`・`JobContext` の行)、`docs/tech-spec.md` (`## スレッド設計` のジョブの箇条書きに、進捗・キャンセル・panic の捕捉・結果の受け渡しを共通の部品が行うことを 1 文足す)
- Test: `crates/vox-core/src/job_tests.rs`、`project_tests.rs`、`recovery_tests.rs`

**3 種の定義 (feature doc の `### 3 種のジョブの載せ替え` の表のとおり):**

| | 読み込み | 開く | 再リンク |
| --- | --- | --- | --- |
| `stages` | `[1, 1, 1]` | `[1]` (読み取り)。 `project.json` を読んだ後に `add_stages` でソースごとに `[1/3, 1/3, 1/3]` | `[1, 1, 1]` |
| `percent` | 既定 | 上書き (今の `OpenProgress::publish` の式と同じ演算の順、0〜99)。 100 は `finish` | 既定 |
| `on_panic`・`on_spawn_failed` | `DecodeFailed { file_name }` の失敗 | 今の `ProjectAborted` に当たる結果 | `RelinkUnreadable` に当たる結果 |
| `outcome` の `Failed` の文字列 | `LoadError` の `Debug` | `ProjectOpenFailure` の `Debug`。 panic・スレッド不可は `ProjectAborted` | `RelinkHashMismatch`・`RelinkUnreadable` |
| `apply` | 今の `poll` の `Loaded`・`Failed` の分岐の中身 (トランザクションの最中の保留を含む) | 今の `ProjectOpened`・`ProjectFailed`・`ProjectAborted` の分岐の中身 (復旧のジョブの扱いを含む) | 今の `Relinked`・不一致・読めないの分岐の中身 (解消済みなら知らせない) |
| `discarded` | 何もしない | 復旧のジョブなら今の `recovery_cancelled` | 何もしない |

- 参照切れのソース (今の `OpenProgress::missing`) は、そのソースの 3 段階を `report_many` で 1 回で 1.0 にする (今と同じく、途中の値を出さない)。 開くジョブの本体が旗を直接読んでいる 4 か所は `ctx.is_cancelled()` にする
- `install` (差し替え) が読み込みと再リンクのジョブにだけ旗を立てること、`is_opening`・`relink_running`・復旧のジョブの判定は、`JobHost` の一覧から種類 (と再リンクのハッシュ) を読んで今のとおりに保つ
- 載せ替えの途中でコミットを分けてよい (再リンク → 読み込み → 開く、の順を勧める)。 どのコミットでも `cargo test --workspace` が成功すること

- [ ] **Step 1: テストを足す**

| テスト | 確かめること | 検証項目 |
| --- | --- | --- |
| `open_percent_matches_the_old_formula` | 開くジョブの `percent` が、テストの中に写した今の式 (`floor((F + Σ((h + d + p) / 3)) / (N + 1) * 100 + 1e-9)` を 0〜99 に収める) と、N = 0〜3、割合が 0・1/4 刻み・1/100 刻みの組み合わせで一致する。 literal の点: N = 2 で F = 1 だけ → 33、N = 2 で F = 1・1 つ目が全部 1・2 つ目のハッシュ 0.5 → 72、N = 0 で F = 1 → 99、N = 1 で全部 1 → 99 | J3 |
| `j4_a_spawn_failure_of_load_reports_decode_failed` ほか 3 件 | スレッドを作れないと、読み込みは `LoadFailed(DecodeFailed { file_name })`、開くは `ProjectOpenFailed { CannotOpen }`、再リンクは `RelinkUnreadable`。 復旧のジョブは元のセッションのフォルダが残る。 「panic caught」は 0 行、「job failed」は 1 行 | J4 |
| `a_job_that_returns_cancelled_by_itself_during_recovery_*` | (書ける場合) 復旧のジョブで、受け手が `Flow::Cancel` を返して本体がキャンセルを返したとき、今と同じ結果になる (今のコードで先に成功させてから載せ替える) | Review Focus 3 |

- [ ] **Step 2: 載せ替える。 Task 1・Task 2 と既存のテストが、期待値を変えずに成功する**
- [ ] **Step 3: 古い部品を消し、V1〜V7 が期待どおり**
- [ ] **Step 4: 文書を直す**
- [ ] **Step 5: コミット** — `refactor: 3 種のジョブを共通の部品に載せ替える`
