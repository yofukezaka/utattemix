# 0013: vox-core と vox-model の性質テストに proptest を使う

- 日付: 2026-12-10
- 改訂: 2026-12-14 (vox-model の開発用の依存にも加えた。 f061、#116)
- 対象クレート: proptest
- 状態: 採用

## 確認した項目

proptest は、`Cargo.lock` が固定する版 (1.12.0) のソースを読んで確かめた。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた (`%CARGO_HOME%\registry\src\index.crates.io-<hash>\proptest-1.12.0\`)。 `Cargo.toml` の版の指定は、`cargo add` が解決した最新の版 (1.12.0) とした。 vox-core と vox-model の開発用の依存 (`[dev-dependencies]`) だけに加える (vox-model への追加は f061 のお手本なしのピッチ補正の計算の性質テストで、同じ版・同じ feature を指定する)。 製品のバイナリには入らない。

### Windows 対応状況と Rust との互換性

- proptest 1.12.0 (`proptest-1.12.0\Cargo.toml`: `rust-version` 1.88)。 OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 `rust-version` はプロジェクトの 1.100 より低い。
- feature は `std` だけを有効にし、既定の `fork`・`timeout`・`bit-set` は外す (`default-features = false, features = ["std"]`)。 `fork` と `timeout` は、テストを別プロセスで動かすための機能で、`rusty-fork`、`tempfile`、`wait-timeout` などを引き込む。 本プロジェクトのテストは 1 つのプロセスで動かすため要らない。 `fork` を外すと `Config::fork()` (`src\test_runner\config.rs`) は偽になり、`TestRunner::run` は同じプロセスで実行する (`src\test_runner\runner.rs` の `run`)。
- 使った API:
  - `proptest::test_runner::{Config, TestRunner}`、`TestRunner::new(Config)`、`TestRunner::run(&strategy, impl Fn(S::Value) -> TestCaseResult)` (`src\test_runner\runner.rs`、`src\test_runner\config.rs`)。 失敗した入力を縮小した結果を `Err(TestError::Fail(..))` で返す。 `Config::failure_persistence` を `None` にして、失敗の記録のファイル (`proptest-regressions`) をリポジトリに作らない。
  - `prop_oneof!` (重み付き)、`prop_assert!`、`prop_assert_eq!`、`Strategy::prop_map`、`Strategy::prop_flat_map`、`Strategy::boxed`、`Just` (`src\sugar.rs`、`src\strategy\traits.rs`、`src\strategy\just.rs`)。
  - `proptest!` (`#![proptest_config(..)]` を含む。 `src\sugar.rs`)、`ProptestConfig` (`Config` の別名。 `src\prelude.rs`)。
  - 範囲の戦略 (`RangeInclusive<i64>`、`RangeInclusive<f64>`。 `src\num.rs`)、`proptest::bool::ANY` (`src\bool.rs`)、`proptest::collection::vec(strategy, 0..=50)` (`src\collection.rs`)、正規表現の文字列の戦略 (`&str` が `Strategy`。 `src\string.rs`。 `std` feature の `regex-syntax` を使う)。
- 依存で新しく `Cargo.lock` に加わるのは、chacha20 0.10.2、core_detect 1.0.0、rand 0.10.5、rand_core 0.10.1、rand_xorshift 0.5.0、regex-syntax 0.8.12、unarray 0.1.4 である。 どれも OS に依存しない純粋な Rust のクレート (chacha20 は x86 で CPU の機能の検出に `cpufeatures` を使う。 `chacha20-0.10.2\Cargo.toml`) で、Windows (x64) で動く。

### メンテナンス状況

- proptest 1.12.0 は 2026-10-10 に公開 (crates.io の API で確かめた。 yanked でない)。 前の版は 1.11.0 (2026-03-24)、1.10.0 (2026-02-05) で、数か月ごとにリリースされている。 リポジトリは `github.com/proptest-rs/proptest`。 ダウンロード数は約 2.8 億回で、Rust の性質テストの事実上の標準であり、`docs/tech-stack.md` のテストの行と `docs/tech-spec.md` の `## テスト戦略` の性質テストが proptest を挙げている。 issue への対応の様子はオフラインの調査では確かめていない。

### ライセンス

- proptest と、新しく加わる依存 (chacha20、core_detect、rand、rand_core、rand_xorshift、regex-syntax、unarray) は、`MIT OR Apache-2.0` か `MIT/Apache-2.0` (各 `Cargo.toml` の `license`)。 どれも `docs/tech-stack.md` の「使ってよい」区分に当たる。 `cargo deny check licenses` は追加の許可なしで通る (`deny.toml` の `allow` に加える識別子はない)。 開発用の依存で、製品のバイナリには入らないが、リポジトリのライセンスの検査には含まれる。

### 処理速度と音質

- 音質には関係しない。 テストの中だけで動く。 H3 は 1 回のテストで 256 通りの入力 (トラック 1〜4 個、コマンド 0〜50 個) を生成し、1 秒未満で終わる。 vox-model の補正の計算の性質テストは、`proptest!` で既定の件数の入力を生成し、同じく 1 秒未満で終わる。

### 既存ライブラリとの競合

- 競合するクレートはない。 乱数のクレート rand を新しく加えるが、開発用の依存の中だけである。 同じ性質テストを標準ライブラリだけで書く方法 (自前の乱数でコマンドの列を作る) もあるが、失敗した入力を小さく縮小する機能がなく、失敗したときの原因の調査が難しい。 `docs/tech-stack.md` と `docs/tech-spec.md` が proptest を選んでいるため、保存・読み込みの性質テスト (後の feature) と同じクレートに揃える。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。
- 撤退する場合は、vox-core の `history_tests.rs` の H3 と `project_tests.rs` の性質テストを、固定の乱数の種から作ったコマンドの列を使う通常のテストに書き換え、vox-model の `pitch_correction.rs` の性質テストを、固定の入力の列を使う通常のテストに書き換える。 どちらのクレートも、本番のコードは proptest に依存していない。

## 決定

- vox-core と vox-model の開発用の依存に proptest 1.12.0 (`std` feature のみ。 既定の feature は外す) を加え、vox-core では Undo/Redo の性質テスト (feature doc の H3) などに、vox-model ではお手本なしのピッチ補正の計算の性質テスト (f061) に使う。 `Cargo.lock` が版を固定する。
- `deny.toml` の `allow` に加えるライセンスはない。
