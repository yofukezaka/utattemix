# ログを読むテストが callsite の interest のキャッシュで行を取りこぼさないようにする (design doc)

- 日付: 2026-12-11
- 対象クレート: vox-core、vox-app (どちらもテストのコードだけ)
- Phase: 1 (f013 のログのテストの修正)
- 起点の Issue: #62

## 背景

- vox-app の `crates/vox-app/src/app_tests/logging.rs` の `l6_one_session_writes_the_core_events_into_the_same_file` が、CI (windows-latest、PR #57 の run 48739071338 の最初の試行) で `job completed` の行が 0 件になって落ち、再実行で通った
- ログのテストは、全体の購読者を設定せず、テストのスレッドだけの購読者 (`tracing::dispatcher::set_default`) を使う (各テストファイルの先頭のコメント。 f013: [2026-12-11-f013-logging.md](2026-12-11-f013-logging.md))
- 原因は tracing-core 0.1.36 の callsite の interest のキャッシュである。 仕組みは `### 取りこぼしの仕組み` に書く
- 製品 (`crates/vox-app/src/main.rs`) は `set_global_default` で全体の購読者を設定するため、この取りこぼしは起きない

### 取りこぼしの仕組み

出典は tracing-core 0.1.36 (`Cargo.lock` が固定する版) のソースである。 パスは `%CARGO_HOME%\registry\src\index.crates.io-<hash>\tracing-core-0.1.36\` からの相対パスで書く。

- ログの出力箇所 (callsite) は、最初に通ったときに `DefaultCallsite::register` で登録され、interest (never・sometimes・always) がキャッシュされる。 never の callsite は、以後どのスレッドでも出来事を作らない (`src\callsite.rs` の `DefaultCallsite::register`・`DefaultCallsite::interest`)
- interest は `rebuild_callsite_interest` が決める。 `Dispatchers::rebuilder` は、最後に `Dispatch` を登録した時点で生きていた `Dispatch` が 1 つ以下なら `Rebuilder::JustOne` を返し、そのときは登録したスレッドの既定の購読者 (`dispatcher::get_default`) だけで interest を決める (`src\callsite.rs` の `mod dispatchers`)。 生きている数は `Dispatchers::register_dispatch` が死んだ `Dispatch` を `retain` で除いて数え、`Dispatch::new` のときにだけ数え直す
- テストのプロセスには全体の購読者がない。 購読者のないスレッドでは既定が `NoSubscriber` で、その `register_callsite` は `Interest::never()` を返す (`src\subscriber.rs` の `NoSubscriber`、`src\dispatcher.rs` の `get_default`)
- そのため、ログを読むテストの `Dispatch` が 1 つだけ生きている間に、購読者のない別のテストのスレッドが同じ callsite (`crates/vox-core/src/job.rs` の `job completed` など) を先に通ると、never にキャッシュされ、ログを読むテストのスレッドでもその行が書かれない
- `Dispatch` が 2 つ以上生きていれば `Rebuilder::Read` で、生きている全 `Dispatch` の interest を `Interest::and` で合わせる。 異なれば sometimes になり、出来事ごとにスレッドの既定の購読者に問い合わせるため、取りこぼさない (`src\callsite.rs` の `rebuild_callsite_interest`、`src\subscriber.rs` の `Interest::and`)
- 新しい `Dispatch` を作ると `register_dispatch` → `Callsites::rebuild_interest` で、登録済みの全 callsite の interest が作り直される (`src\dispatcher.rs` の `Dispatch::new`、`src\callsite.rs` の `register_dispatch`)
- 最小のプログラムで、生きている `Dispatch` が 1 つなら行が 0 件 (取りこぼす)、2 つなら 1 件、購読者のない `Dispatch` を生かし続ければ 1 件になることを確かめた

## 合意要件

1. スレッドだけの購読者でログを読むテストは、ほかのテストのスレッドが同じログの出力箇所を先に通っても、自分のスレッドで書いた行をすべて読める。
2. 直し方は、購読者のない Dispatch をテストのプロセスで 1 つ生かし続けることとする。
3. 対象は、テストのコードでスレッドだけの購読者を設定するすべての箇所とする。 vox-core は `test_support.rs` の `Capture` と `logging_tests.rs` の 13 か所、vox-app は `app_tests/logging.rs` の 5 か所。
4. 補助は、vox-core と vox-app のそれぞれのテスト用のコードに置く。 vox-core のテスト用の部品は vox-app から使えないため。 vox-testkit は依存を持たない方針なので、そこにも置かない。
5. 製品のコード (`#[cfg(test)]` と `tests/` の外) は変えない。
6. 仕組みを確かめるテストを vox-core と vox-app のそれぞれに置く。 購読者のない別のスレッドが先に出力箇所を通っても行が読めることを確かめ、並列に走るほかのテストの順序によらず通るものとする。
7. Issue は新しく作らず、#62 の本文を feature doc に合わせて書き直す。

## 設計

### 直し方 (合意要件 1、2)

- テストのプロセスごとに、購読者のない `Dispatch` を 1 つ作り、プロセスの終わりまで捨てずに持つ (static に置く)。 これを「生かし続ける Dispatch」と呼ぶ。 テストごとに作って捨てる形にはしない。 捨てた `Dispatch` は、次に `Dispatch` を作るときに数から除かれるためである
- 作り方は `tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new())` とする。 `Dispatch::none()` は `register_dispatch` を呼ばず、生きている `Dispatch` の数に入らないため使わない (tracing-core 0.1.36 の `src\dispatcher.rs` の `Dispatch::none` と `Dispatch::new`)
- 生かし続ける Dispatch がある間は、テストの購読者の `Dispatch` を作ると、生きている `Dispatch` が 2 つ以上になり、以後の callsite の登録は `Rebuilder::Read` を通る。 生かし続ける Dispatch の interest は never なので、`Interest::and` で合わせた結果は、テストの購読者の interest が never でない callsite で never にならない。 購読者のないスレッドが先に通っても never にキャッシュされない
- 生かし続ける Dispatch を作る時点か、テストの購読者の `Dispatch` を作る時点で、全 callsite の interest が作り直される。 そのため、生かし続ける Dispatch を作る前に never にキャッシュされた callsite も戻る。 テストの `Dispatch` は `Logging` を始めたとき (`logging::start` の `Dispatch::new`。 `Logging::dispatch` はその clone を返す) に作られ、`set_default` より前にある。 生かし続ける Dispatch とテストの `Dispatch` のどちらを先に作っても結果は同じであり、守る順序は「読む行が (`logging::inherit` で包んだワーカーのスレッドで書かれるものを含め) 書かれる前に、生かし続ける Dispatch がある」ことだけである
- 生かし続ける Dispatch は購読者を持たないため、どのスレッドの既定にもしない。 出来事の書き先は変わらない

### 対象 (合意要件 3)

- テストのコードでスレッドだけの購読者を設定するすべての箇所で、読む行が (`logging::inherit` で包んだワーカーのスレッドで書かれるものを含め) 書かれる前に、生かし続ける Dispatch があるようにする。 箇所の一覧は f026 の `### 対象の箇所` で定める
- `Capture` を使うテスト (`logging_events_tests.rs` など) は、`Capture` を通して対象に入る

### 補助の置き場所 (合意要件 4)

- vox-core のテスト (`vox-core` のライブラリのテスト) と vox-app のテスト (`vox-app` のバイナリのテスト。 `main.rs` の `#[cfg(test)] mod app_tests`) は別のプロセスで動く。 static はプロセスごとにあるため、補助はそれぞれのクレートのテスト用のコードに置く
- vox-core のテスト用の部品 (`test_support.rs`、`#[cfg(test)]`) は vox-app から使えない。 vox-testkit は依存を持たない方針 ([docs/tech-spec.md](../../tech-spec.md) の `## クレート構成`) のため、tracing に依存する補助を置かない

### 変えないもの (合意要件 5)

- 製品のコード (`#[cfg(test)]` と `tests/` の外) は変えない。 `logging::start`・`startup::start_logging`・`main.rs` の `set_global_default` は今のままとする
- 依存 (`Cargo.toml`・`Cargo.lock`) は変えない。 vox-core と vox-app は tracing 0.1 にすでに直接依存している ([ADR 0024](../../adr/0024-core-tracing.md))

### 仕組みを確かめるテスト (合意要件 6)

- vox-core と vox-app のそれぞれに、購読者のない別のスレッドが先に出力箇所を通っても、テストのスレッドで書いた行をすべて読めることを確かめるテストを置く。 検証項目は f026 で定める
- ほかのテストが通らない、そのテストだけの出力箇所を使う。 ほかのテストがどの順序で走っても、その出力箇所を最初に登録するのは、そのテストのスレッドか、そのテストが作る購読者のないスレッドに限られる

### Issue (合意要件 7)

- Issue は新しく作らない。 オーケストレーターが #62 の本文を f026 に合わせて書き直す

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| vox-core の `logging::start` (製品のコード) の中で、生かし続ける Dispatch を作る | 1 か所で済むが、製品でも生きている `Dispatch` が 2 つになり、interest が sometimes になる。 出来事ごとに `enabled` を呼ぶようになり、製品の振る舞いが変わる |
| テストのプロセスに全体の購読者 (`set_global_default`) を置き、スレッドごとに振り分ける | 「全体の購読者は設定しない」という今のテストの方針 (各テストファイルの先頭のコメント) を変え、変更も大きい |
| ログのテストを直列に動かす | ほかのテストのスレッドが先に callsite を登録するのは防げず、直らない |

## feature doc

| feature-id | feature doc | 内容 |
| --- | --- | --- |
| f026 | [2026-12-11-f026-test-log-interest-cache.md](2026-12-11-f026-test-log-interest-cache.md) | vox-core と vox-app のテストのコードで、購読者のない Dispatch を生かし続け、スレッドだけの購読者を設定する全箇所で使う。 仕組みを確かめるテストを置く |

vox-core と vox-app の変更は互いに依存しないが、同じ不具合を同じ方法で直すため、feature doc は 1 件とする。

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. スレッドだけの購読者でログを読むテストは、ほかのスレッドが先に出力箇所を通っても自分の行をすべて読める | f026 | `### 直し方` | 対象 |
| 2. 直し方は購読者のない Dispatch を 1 つ生かし続けること | f026 | `### 直し方` | 対象 |
| 3. 対象はテストのコードでスレッドだけの購読者を設定するすべての箇所 | f026 | `### 対象` | 対象 |
| 4. 補助は vox-core と vox-app のそれぞれのテスト用のコードに置き、vox-testkit に置かない | f026 | `### 補助の置き場所` | 対象外 (構成) |
| 5. 製品のコードは変えない | f026 | `### 変えないもの` | 対象 |
| 6. 仕組みを確かめるテストを vox-core と vox-app のそれぞれに置く | f026 | `### 仕組みを確かめるテスト` | 対象 |
| 7. Issue は新しく作らず #62 を書き直す | オーケストレーター | `### Issue` | 対象外 (記録) |

## 登録 Issue

| feature-id | Issue |
| --- | --- |
| f026 | #62 |
