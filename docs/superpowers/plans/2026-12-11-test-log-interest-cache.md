# ログを読むテストの interest のキャッシュ対策 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** スレッドだけの購読者でログを読むテストが、購読者のない別のスレッドが先に同じ出力箇所を通っても行を取りこぼさないようにする (Issue #62)。

**Architecture:** 購読者のない `Dispatch` (`NoSubscriber`) を `OnceLock` に 1 つ作って捨てずに持ち、テストの購読者の `Dispatch` が生きている間、生きている `Dispatch` を 2 つ以上にする。 これで tracing-core の callsite の interest は `Rebuilder::Read` で全 `Dispatch` を合わせて決まり (never と always の `and` は sometimes)、never にキャッシュされない。 ログを読むテストは、`set_default` の直前に補助を呼ぶ。

**Tech Stack:** Rust、tracing 0.1.44、tracing-core 0.1.36 (裏取りは feature doc の `## 外部クレートの裏取り`)

**Spec:** [docs/superpowers/specs/2026-12-11-f026-test-log-interest-cache.md](../specs/2026-12-11-f026-test-log-interest-cache.md)、design doc [2026-12-11-test-log-interest-cache-design.md](../specs/2026-12-11-test-log-interest-cache-design.md)

## Global Constraints

- 変えてよいのは `#[cfg(test)]` の下だけ。 製品のコード、`Cargo.toml`、`Cargo.lock`、vox-testkit は変えない
- 補助は `tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new())` で作る。 `Dispatch::none()` は使わない。 どのスレッドの既定にもしない
- 全体の購読者は設定しない。 ログのテストを直列にしない。 既存のテストの入力と期待値は変えない
- ログのフォルダはテストごとの一時フォルダ (`TempDir`) とし、`%LOCALAPPDATA%` に書かない

## Review Focus

- `set_default` の箇所の取りこぼし: 対象の箇所 (vox-core の `Capture::start` と `logging_tests.rs` の 13 か所、vox-app の `app_tests/logging.rs` の 5 か所) のすべてで、`set_default` の直前に補助を呼んでいること (各 Task の Step 5 の検索)
- 補助の `Dispatch` を一時変数に入れて捨てていないこと (`OnceLock` の中にだけ持つ)
- 仕組みを確かめるテストの出力箇所が、ほかのテストと共有されていないこと (メッセージがそのテストだけの文字列)

## 実装計画で決めること への答え

| 項目 | 決定 |
| --- | --- |
| 補助の名前、置き場所、static の持ち方 | 名前は `keep_interest_dispatch() -> &'static tracing::Dispatch`。 vox-core は `crates/vox-core/src/test_support.rs`、vox-app は `crates/vox-app/src/app_tests/logging.rs` (vox-app で `set_default` を呼ぶのはこのファイルだけ)。 `static KEEP_INTEREST_DISPATCH: OnceLock<tracing::Dispatch>` を `get_or_init` で作る。 作った回数を `static KEEP_INTEREST_CREATED: AtomicUsize` で数える (初期化の閉包の中で 1 足す) |
| 補助を呼ぶ位置 | 各箇所の `tracing::dispatcher::set_default(` の直前の行で `keep_interest_dispatch();` を呼ぶ。 読む行はすべて `set_default` の後に書かれるため、順序 (読む行が書かれる前に生かし続ける Dispatch がある) を満たす |
| 仕組みを確かめるテストの出力箇所、文字列、行数 | テストのファイルに置いた関数 `fn interest_probe(n: u32)` の `tracing::info!(n, "<文字列>")`。 文字列は vox-core が `f026 interest probe core`、vox-app が `f026 interest probe app`。 購読者のない別のスレッドで `interest_probe(0)` を 1 回通した後に、テストのスレッドで `interest_probe(1)`〜`interest_probe(3)` の 3 回を書き、3 行を読む |
| T1〜T4 を確かめる手段 | T1・T2・T3 は `cargo test`。 T4 は下の検証コマンド V1 |
| RED の示し方 | 補助を先に、何も作らない仮の形 (`Dispatch::none()` を返すだけで `OnceLock` に入れない) で置き、仕組みを確かめるテストだけを名前で絞って実行して失敗する (読める行が 0) ことを確かめる。 並列の実行では、ほかのテストの `Dispatch` が生きていて通ることがあるため、単独の実行を RED とする |
| 先頭のコメント | vox-core の `logging_tests.rs` と vox-app の `app_tests/logging.rs` の先頭のコメントの、スレッドだけの購読者の文の後に、次の文を足す: 「購読者を設定する前に `keep_interest_dispatch` を呼び、購読者のない Dispatch を生かし続ける。 購読者のない別のスレッドが先に出力箇所を通ったときに、callsite の interest が never にキャッシュされて行を取りこぼさないためである (f026)。」 vox-core の `Capture` の doc コメントにも同じ理由を 1 文で足す |

## 検証コマンド

| ID | コマンド (リポジトリのルートで実行) | 期待値 | 検証項目 |
| --- | --- | --- | --- |
| V1 | `git -c core.quotePath=false diff --name-only origin/main...HEAD` | 出力の行が `crates/vox-core/src/test_support.rs`、`crates/vox-core/src/logging_tests.rs`、`crates/vox-app/src/app_tests/logging.rs`、`docs/superpowers/plans/2026-12-11-test-log-interest-cache.md` と、`docs/thoughts/` の下のファイルだけである。 3 つの Rust のファイルは、いずれも親のモジュールが `#[cfg(test)]` で宣言されている (`crates/vox-core/src/lib.rs` の `mod test_support;`・`mod logging_tests;`、`crates/vox-app/src/main.rs` の `mod app_tests;`) | T4 |
| V2 | `(Select-String -Path crates/vox-core/src/test_support.rs, crates/vox-core/src/logging_tests.rs -Pattern 'dispatcher::set_default\(' -Context 1,0 \| Where-Object { $_.Context.PreContext[0] -notmatch 'keep_interest_dispatch\(\);' }).Count` | `0` | T3 (vox-core の全箇所) |
| V3 | `(Select-String -Path crates/vox-app/src/app_tests/logging.rs -Pattern 'dispatcher::set_default\(' -Context 1,0 \| Where-Object { $_.Context.PreContext[0] -notmatch 'keep_interest_dispatch\(\);' }).Count` | `0` | T3 (vox-app の全箇所) |
| V4 | `(Select-String -Path crates/vox-core/src/*.rs, crates/vox-app/src/*.rs, crates/vox-app/src/app_tests/*.rs -Pattern 'set_default\|with_default' \| Where-Object { $_.Line -notmatch '^\s*//' }).Path \| Sort-Object -Unique` | `crates/vox-core/src/logging.rs` (製品の `inherit` の `with_default`)、`crates/vox-core/src/logging_tests.rs`、`crates/vox-core/src/test_support.rs`、`crates/vox-app/src/app_tests/logging.rs` の 4 つ (の絶対パス) だけ。 スレッドだけの購読者を設定する箇所がほかに増えていないこと | T3 |

---

### Task 1: vox-core の補助と仕組みを確かめるテスト

**Files:**
- Modify: `crates/vox-core/src/test_support.rs` (補助を足し、`Capture::start` で呼ぶ)
- Modify: `crates/vox-core/src/logging_tests.rs` (13 か所で呼ぶ、テストを 2 つ足す、先頭のコメント)

**Interfaces:**
- Produces: `crate::test_support::keep_interest_dispatch() -> &'static tracing::Dispatch`、`crate::test_support::keep_interest_created() -> usize` (作った回数。 テスト用)

- [ ] **Step 1: 仮の補助と、失敗するテストを書く**

`test_support.rs` に、仮の `pub(crate) fn keep_interest_dispatch() -> &'static tracing::Dispatch` (`static NONE: OnceLock<Dispatch>` に `Dispatch::none()` を入れて返す。 購読者のない `Dispatch` を登録しない形) と `keep_interest_created() -> usize` (仮は常に 0) を置く。 `logging_tests.rs` に次の 2 つを足す。

```rust
fn interest_probe(n: u32) {
    tracing::info!(n, "f026 interest probe core");
}

#[test]
fn f026_a_line_first_passed_by_a_thread_without_a_subscriber_is_still_read() {
    let temp = TempDir::new("log-f026");
    let dir = temp.path().join("logs");
    let logging = start_real(&dir, 1_700_000_000_000_000_000, 4242);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());

    // 購読者のない別のスレッドが、出力箇所を先に通って終わる
    std::thread::spawn(|| interest_probe(0)).join().unwrap();
    for n in 1..=3 {
        interest_probe(n);
    }
    let flushed = logging.flush(FLUSH_LIMIT);
    drop(guard);

    assert!(flushed);
    let text = text_of(&dir, logging.file_name());
    let lines: Vec<&str> = text.lines().filter(|line| line.contains("f026 interest probe core")).collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].contains("n=1"), "{}", lines[0]);
    assert!(lines[2].contains("n=3"), "{}", lines[2]);
}

#[test]
fn f026_keep_interest_dispatch_creates_one_dispatch_however_many_times_it_is_called() {
    let first = keep_interest_dispatch();
    let second = keep_interest_dispatch();

    assert!(std::ptr::eq(first, second));
    assert_eq!(keep_interest_created(), 1);
}
```

- [ ] **Step 2: RED を確かめる**

Run: `cargo test -p vox-core --lib f026_a_line_first_passed`
Expected: FAIL。 `assert_eq!(lines.len(), 3)` で left が 0 (購読者のない別のスレッドが先に通り、interest が never にキャッシュされる)。
Run: `cargo test -p vox-core --lib f026_keep_interest`
Expected: FAIL (`keep_interest_created()` が 0)。

- [ ] **Step 3: 補助を実装する**

`static KEEP_INTEREST_DISPATCH: OnceLock<tracing::Dispatch>` を `get_or_init(|| { KEEP_INTEREST_CREATED.fetch_add(1, SeqCst); Dispatch::new(NoSubscriber::new()) })` で作って返す。 `keep_interest_created` は `KEEP_INTEREST_CREATED` を読む。 doc コメントに、生かし続ける理由 (Architecture の 2 文目) を書く。 `Capture::start` の `set_default` の直前で呼び、`Capture` の doc コメントに理由を 1 文足す。 `logging_tests.rs` の `set_default` の直前の 13 か所すべてで `keep_interest_dispatch();` を呼び、先頭のコメントに上表の文を足す。

- [ ] **Step 4: GREEN を確かめる**

Run: `cargo test -p vox-core --lib f026_` → 2 passed。 単独 (`cargo test -p vox-core --lib f026_a_line_first_passed`) でも 1 passed。
Run: `cargo test -p vox-core` → `FAILED` なし (既存のログのテストを含む)。

- [ ] **Step 5: 全箇所を確かめる**

V2 が `0`。

- [ ] **Step 6: Commit**

```powershell
git add crates/vox-core/src/test_support.rs crates/vox-core/src/logging_tests.rs
git commit -m "test: vox-core のログを読むテストで購読者のない Dispatch を生かし続ける"
```

### Task 2: vox-app の補助と仕組みを確かめるテスト

**Files:**
- Modify: `crates/vox-app/src/app_tests/logging.rs` (補助を足す、5 か所で呼ぶ、テストを 2 つ足す、先頭のコメント)

**Interfaces:**
- Consumes: なし (vox-core の `#[cfg(test)]` の補助は vox-app から見えないため、同じ形の補助を置く)
- Produces: `app_tests::logging::keep_interest_dispatch() -> &'static tracing::Dispatch`、`keep_interest_created() -> usize` (このファイルの中だけで使う。 `fn` は private でよい)

- [ ] **Step 1: 仮の補助と、失敗するテストを書く**

Task 1 の Step 1 と同じ形で、仮の補助と 2 つのテストを `app_tests/logging.rs` に足す。 違いは次のとおり。
- メッセージは `f026 interest probe app`
- ログは `start_in(dir.path(), 4242)` で始め、ファイルは `written(&logging, dir.path())` で読む (このファイルの既存の補助)
- テストの名前は `f026_a_line_first_passed_by_a_thread_without_a_subscriber_is_still_read_in_the_app`、`f026_keep_interest_dispatch_creates_one_dispatch_in_the_app`

- [ ] **Step 2: RED を確かめる**

Run: `cargo test -p vox-app f026_a_line_first_passed`
Expected: FAIL (`lines.len()` の left が 0)。
Run: `cargo test -p vox-app f026_keep_interest`
Expected: FAIL (`keep_interest_created()` が 0)。

- [ ] **Step 3: 補助を実装する**

Task 1 の Step 3 と同じ実装を、このファイルに置く。 `set_default` の直前の 5 か所すべてで呼び、先頭のコメントに上表の文を足す。

- [ ] **Step 4: GREEN を確かめる**

Run: `cargo test -p vox-app f026_` → 2 passed。 単独 (`cargo test -p vox-app f026_a_line_first_passed`) でも 1 passed。
Run: `cargo test -p vox-app` → `FAILED` なし (`l6_one_session_writes_the_core_events_into_the_same_file` を含む)。

- [ ] **Step 5: 全箇所を確かめる**

V3 が `0`、V4 が上表の 4 ファイルだけ。

- [ ] **Step 6: Commit**

```powershell
git add crates/vox-app/src/app_tests/logging.rs
git commit -m "test: vox-app のログを読むテストで購読者のない Dispatch を生かし続ける"
```
