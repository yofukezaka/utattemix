# f026: ログを読むテストが callsite の interest のキャッシュで行を取りこぼさないようにする (feature doc)

- 日付: 2026-12-11
- design doc: [2026-12-11-test-log-interest-cache-design.md](2026-12-11-test-log-interest-cache-design.md)
- 対象クレート: vox-core、vox-app (どちらもテストのコードだけ)
- 依存: なし

## 目的

テストのスレッドだけの購読者でログを読むテストは、購読者のない別のテストのスレッドが同じ出力箇所を先に通ると、tracing-core の callsite の interest が never にキャッシュされ、行を取りこぼすことがある (design doc の `### 取りこぼしの仕組み`)。 購読者のない `Dispatch` をテストのプロセスで 1 つ生かし続け、取りこぼさないようにする。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。 合意要件 7 (Issue #62 の書き直し) はオーケストレーターに割り当て、本 feature には含めない。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. スレッドだけの購読者でログを読むテストは、ほかのスレッドが先に出力箇所を通っても自分の行をすべて読める | `### 生かし続ける Dispatch` | 対象 | T1、T2、T3 |
| 2. 直し方は購読者のない Dispatch を 1 つ生かし続けること | `### 生かし続ける Dispatch` | 対象 | T1、T2、T3 |
| 3. 対象はテストのコードでスレッドだけの購読者を設定するすべての箇所 | `### 対象の箇所` | 対象 | T3 |
| 4. 補助は vox-core と vox-app のそれぞれのテスト用のコードに置き、vox-testkit に置かない | `### 補助の置き場所` | 対象外 (構成) | — |
| 5. 製品のコードは変えない | `### 変えないもの` | 対象 | T4 |
| 6. 仕組みを確かめるテストを vox-core と vox-app のそれぞれに置く | `### 仕組みを確かめるテスト` | 対象 | T1、T2 |

## 実装範囲

### 生かし続ける Dispatch

- テストのプロセスごとに、購読者のない `Dispatch` を 1 つ作り、プロセスの終わりまで捨てずに static に持つ。 テストごとに作って捨てる形にはしない
- 作り方は `tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new())` とする。 `tracing::Dispatch::none()` は使わない (生きている `Dispatch` の数に入らない。 `## 外部クレートの裏取り`)
- 最初に必要になったときに 1 回だけ作り、以後は同じものを使う。 何度呼ばれても 2 つ目を作らない
- どのスレッドの既定の購読者にもしない
- 守る順序は「読む行が (`logging::inherit` で包んだワーカーのスレッドで書かれるものを含め) 書かれる前に、生かし続ける Dispatch がある」ことだけとする。 テストの購読者の `Dispatch` (`logging::start` が作る) と生かし続ける Dispatch のどちらを先に作ってもよい。 どちらを作る時点でも全 callsite の interest が作り直されるため、それ以前に never にキャッシュされた callsite も戻る (design doc の `### 直し方`)

### 対象の箇所

次のすべてで、読む行が (`logging::inherit` で包んだワーカーのスレッドで書かれるものを含め) 書かれる前に、生かし続ける Dispatch があるようにする。

| クレート | ファイル | 箇所 |
| --- | --- | --- |
| vox-core | `crates/vox-core/src/test_support.rs` | `Capture::start`。 `Capture` を使うテスト (`logging_events_tests.rs` など) はこれを通して対象に入る |
| vox-core | `crates/vox-core/src/logging_tests.rs` | `tracing::dispatcher::set_default` を呼ぶすべての箇所 |
| vox-app | `crates/vox-app/src/app_tests/logging.rs` | `tracing::dispatcher::set_default` を呼ぶすべての箇所 (`e1_…`、`e6_…`、`l9_…` の 2 つ、`l6_…` のテストの中) |

- 実装の時点でテストのコードにスレッドだけの購読者を設定する箇所 (`set_default`・`with_default`・`tracing::subscriber::set_default` など) がほかに増えていれば、それも対象に含める
- 既存のテストの入力と期待値は変えない

### 補助の置き場所

- 生かし続ける Dispatch を用意する補助は、vox-core のテスト用のコード (`#[cfg(test)]` のモジュール) と、vox-app のテスト用のコード (`main.rs` の `#[cfg(test)] mod app_tests` の下) に 1 つずつ置く
- vox-testkit には置かない。 vox-core の補助を vox-app から使わない (vox-core の `#[cfg(test)]` の部品は vox-app から見えない)

### 変えないもの

- 製品のコード (`#[cfg(test)]` と `tests/` の外) は変えない。 `vox_core::logging::start`・`vox_app::startup::start_logging`・`main.rs` の `set_global_default` を含む
- `Cargo.toml` と `Cargo.lock` は変えない。 vox-core と vox-app は tracing 0.1 にすでに直接依存している ([ADR 0024](../../adr/0024-core-tracing.md))
- テストの方針「全体の購読者は設定せず、テストのスレッドだけの購読者を使う」(各テストファイルの先頭のコメント) は変えない

### 仕組みを確かめるテスト

- vox-core と vox-app のそれぞれに 1 つ以上置く
- そのテストだけが通る出力箇所を使う。 ほかのテストが通る出力箇所 (`job completed` など) は使わない。 出力箇所は、テストの購読者が書く対象 (vox-core は `vox_core`、vox-app は `vox_app` のターゲットの INFO 以上) に入るものとする
- 流れは、テストのスレッドで生かし続ける Dispatch を用意し、ログを始めてスレッドだけの購読者に設定した後に、購読者を設定しない別のスレッド (`logging::inherit` で包まない `std::thread::spawn` など) でその出力箇所を先に通して終わるのを待ち、その後にテストのスレッドで同じ出力箇所を通して書いた行を読む。 CI で落ちた L6 と同じ「テストの `Dispatch` が生きている間に、購読者のないスレッドが先に通る」順序である

## 外部クレートの裏取り

`Cargo.lock` が固定する tracing 0.1.44 と tracing-core 0.1.36 のソースを読んで確かめた。 パスは `%CARGO_HOME%\registry\src\index.crates.io-<hash>\` の下の、各クレートのルートからの相対パスで書く。

| 使うもの | 確かめた内容 | ファイル |
| --- | --- | --- |
| `tracing::Dispatch`、`tracing::dispatcher::set_default` | tracing-core の `Dispatch`・`set_default` の再公開 | tracing-0.1.44 `src\dispatcher.rs`、`src\lib.rs` |
| `tracing::subscriber::NoSubscriber` | tracing-core の `subscriber` の全項目の再公開 (`pub use tracing_core::subscriber::*`) | tracing-0.1.44 `src\subscriber.rs` |
| `NoSubscriber::new()` | `pub const fn new() -> Self`。 `register_callsite` は常に `Interest::never()` を返し、`enabled` は常に `false` | tracing-core-0.1.36 `src\subscriber.rs` |
| `Interest::and` | 2 つの interest が等しければその値、異なれば `Interest::sometimes()` | tracing-core-0.1.36 `src\subscriber.rs` |
| `Dispatch::new` と `Dispatch::none` | `new` は `callsite::register_dispatch` を呼んで登録する。 `none` は `NO_SUBSCRIBER` を指すだけで登録しない | tracing-core-0.1.36 `src\dispatcher.rs` |
| `set_default`・`get_default` | `set_default` はスレッドの既定を設定し、ガードを捨てると戻す。 `get_default` はスレッドの既定がなければ全体の既定 (なければ `NONE`) を使う | tracing-core-0.1.36 `src\dispatcher.rs` |
| callsite の登録と interest | `DefaultCallsite::register` が初回に `rebuild_callsite_interest` で interest を決めてキャッシュする。 `mod dispatchers` の `register_dispatch` は死んだ `Dispatch` を `retain` で除いて数え、1 つ以下なら `Rebuilder::JustOne` (登録したスレッドの `get_default` だけで決める)、2 つ以上なら `Rebuilder::Read` (生きている全 `Dispatch` を `Interest::and` で合わせる) にする。 `register_dispatch` は `Callsites::rebuild_interest` で全 callsite を作り直す | tracing-core-0.1.36 `src\callsite.rs` |

## 検証項目

入力のログはテストの中で書く。 ログのフォルダはテストごとの一時フォルダとし、`%LOCALAPPDATA%` に書かない。

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| T1 | vox-core の仕組みを確かめるテスト。 `### 仕組みを確かめるテスト` の流れで、購読者のない別のスレッドがそのテストだけの出力箇所を先に通って終わった後に、テストのスレッドで同じ出力箇所を通して書いた行を、書いた数だけすべて読める。 単独で実行しても、`cargo test` でほかのテストと並列に実行しても通る | 購読者のないスレッドが出力箇所を先に通るか。 T1 は先に通る側を確かめ、生きている `Dispatch` がテストの購読者の 1 つだけになる、単独の実行 (補助がなければ取りこぼす側) を含む。 先に通らない側 (テストのスレッドが先に通る) は T3 (既存のログのテストが期待値を変えずに通る) で確かめる | 1、2、6 |
| T2 | vox-app の仕組みを確かめるテスト。 T1 と同じことを vox-app のテストのプロセスで確かめる | T1 と同じ | 1、2、6 |
| T3 | `### 対象の箇所` のすべての箇所が、読む行が (`logging::inherit` で包んだワーカーのスレッドで書かれるものを含め) 書かれる前に補助を呼んで生かし続ける Dispatch を用意している。 補助を何度呼んでも、作る `Dispatch` は 1 つだけである。 既存のログのテスト (`l6_one_session_writes_the_core_events_into_the_same_file` を含む) が、入力と期待値を変えずに通る | なし | 1、2、3 |
| T4 | 実装の差分が変える項目が、すべて `#[cfg(test)]` の下か `tests/` の下にある。 `#[cfg(test)]` を付けたモジュールの宣言 (`mod …;`) を足すことは許す。 製品のコード、`Cargo.toml`、`Cargo.lock`、vox-testkit を変えていない | なし | 5 |

## 受け入れ条件

1. `## 検証項目` の T1〜T4 をすべて満たす

## 実装計画で決めること

- 補助の名前、置くモジュール (vox-core の `test_support.rs` か別の `#[cfg(test)]` モジュールか、vox-app の `app_tests.rs` か `app_tests/logging.rs` か)、static の持ち方 (`OnceLock`・`LazyLock` など)
- 各箇所で補助を呼ぶ位置 (`logging::start` の前か後か。 `### 生かし続ける Dispatch` の順序の中で)
- 仕組みを確かめるテストの出力箇所の作り方 (テストの中の関数に置いた `tracing::info!` など)、メッセージの文字列、書く行の数
- T1〜T4 を確かめる手段 (`cargo test` か検証コマンドか)、そのコマンドと期待値、テストの置き場所
- RED の示し方。 補助がなくても、並列の実行でほかのテストの `Dispatch` がたまたま生きていれば T1・T2 は通りうる。 並列の順序に依存しない RED が作れない場合は、仕組みを確かめるテストだけを実行して (生きている `Dispatch` がテストの購読者の 1 つだけになる状態で) 補助なしで失敗することを確かめる
- 各テストファイルの先頭のコメントに、生かし続ける Dispatch の理由を書き足すかどうかと、その文面

## 範囲外

- 製品のコードの変更 (design doc の `## 検討した代替案` の `logging::start` の中で作る案)
- テストのプロセスに全体の購読者を置くこと、ログのテストを直列に動かすこと (design doc の `## 検討した代替案`)
- Issue #62 の本文の書き直し (合意要件 7。 オーケストレーターが行う)
