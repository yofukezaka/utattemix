# 0025: ベンチマークに criterion を使い、テスト専用のクレート vox-testkit を加える

- 日付: 2026-12-11
- 対象クレート: criterion
- 状態: 採用

## 確認した項目

criterion は、`Cargo.lock` が固定する版 (0.8.2) のソースを読んで確かめた。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 下のパスは、`%CARGO_HOME%\registry\src\index.crates.io-<hash>\criterion-0.8.2\` からの相対パスで書く。 `Cargo.toml` の版の指定は 0.8.2 とした。 vox-core の開発用の依存 (`[dev-dependencies]`) だけに加える。 製品のバイナリには入らない。 ベンチマークは `crates/vox-core/benches/baseline.rs` に置く。

### Windows 対応状況と Rust との互換性

- criterion 0.8.2 (`Cargo.toml`: `rust-version` 1.86)。 プロジェクトの 1.100 より低い。 OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 `cargo bench -p vox-core --bench baseline` を Windows 11 で最後まで実行して確かめた。
- feature は `cargo_bench_support` だけを有効にし、既定の `rayon`・`plotters` は外す (`default-features = false, features = ["cargo_bench_support"]`)。 `rayon` は解析の並列化、`plotters` は SVG のグラフの描画のための feature で、どちらも時間の測定には要らない。 外すと `rayon`・`plotters` とその推移依存を `Cargo.lock` に加えずに済む。 `plotters` を外すと、グラフは gnuplot が入っていれば gnuplot で作り、なければ作らない (`src\lib.rs` の `default_plotting_backend`、`PlottingBackend::None`)。 時間と変化の統計は標準出力に出る。
- `cargo_bench_support` は `Cargo.toml` の `[features]` で `cargo_bench_support = []` と空の feature であり、`src\` のどこからも参照されない (`src\` を検索して確かめた)。 つまり 0.8.2 では何も切り替えない。 `default` にも含まれる。 実装計画の指定のまま残す。
- 使う API:
  - `criterion::{Criterion, criterion_group, criterion_main}` (`src\lib.rs`、`src\macros.rs`)。 `criterion_group!(benches, ...)` は `Criterion::default().configure_from_args()` を作り、`criterion_main!` が `main` を作る。 `harness = false` の `[[bench]]` が必要 (`src\macros.rs` の説明)。
  - `Criterion::benchmark_group(name) -> BenchmarkGroup`、`BenchmarkGroup::sample_size(n)` (n は 10 以上)、`BenchmarkGroup::bench_function(id, f)`、`BenchmarkGroup::finish()` (`src\lib.rs`、`src\benchmark_group.rs`)。 ID は `Into<String>` を実装する型 (`String`・`&str`) で書く。
  - `Bencher::iter(routine)` (測る範囲だけを繰り返す)、`Bencher::iter_batched(setup, routine, BatchSize)` (`src\bencher.rs`)。 `setup` は測る範囲の外で、`routine` だけを測る。 `BatchSize::PerIteration` は 1 回ごとに `setup`、`routine`、結果の drop の順で進み、結果の drop は測る範囲の外である。 M1 の結果の中のメモリマップを、次の `setup` が消すキャッシュより先に捨てるために使う。
  - 測る値を最適化で消されないように、`criterion::black_box` ではなく標準ライブラリの `std::hint::black_box` を使う (`src\lib.rs` で `criterion::black_box` は `#[deprecated]`)。
- `cargo bench` は `--bench` を渡して測定を行う。 `cargo test --benches` と `cargo test --all-targets` は `--bench` なしでベンチマークの実行ファイルを起動し、criterion はテストの動作 (各ベンチマークを 1 回だけ実行して成功を確かめる) になる (`src\lib.rs` の `configure_from_args` の `test_mode`)。 `cargo test --workspace` はベンチマークの対象を既定では実行しない。 `cargo clippy --workspace --all-targets` はベンチマークのコードをビルドするだけで実行しない。
- 依存で新しく `Cargo.lock` に加わるクレートは、aho-corasick 1.1.5、alloca 0.4.0、anes 0.1.6、anstyle 1.0.15、cast 0.3.0、ciborium 0.2.2、ciborium-io 0.2.2、ciborium-ll 0.2.2、clap 4.6.10、clap_builder 4.6.10、clap_lex 1.1.2、criterion 0.8.2、criterion-plot 0.8.2、itertools 0.13.0、oorandom 11.1.5、page_size 0.6.0、regex 1.13.2、regex-automata 0.4.19、tinytemplate 1.2.1、winapi 0.3.9、winapi-i686-pc-windows-gnu 0.4.0、winapi-x86_64-pc-windows-gnu 0.4.0 の 22 個である。 Windows (x64) で動く。 alloca 0.4.0 は純粋な Rust ではなく、`build.rs` が cc クレートで同梱の C のソース (`alloca.c`) をコンパイルするため、ビルドに C コンパイラが要る (alloca 0.4.0 の `build.rs`・`Cargo.toml`)。 blake3 がすでに cc を使っているため、ビルドの要件は増えない。 page_size 0.6.0 は `cfg(windows)` で winapi に依存する (`Cargo.toml` の `[target."cfg(windows)".dependencies.winapi]`) ので、MSVC のターゲットでも winapi 自体はビルドされる。 MSVC のターゲットでビルドされないのは、winapi の 2 つの gnu 用のクレート (winapi-i686-pc-windows-gnu、winapi-x86_64-pc-windows-gnu。 インポートライブラリ) だけである。
- CI への影響: criterion とこれらの依存は、CI の lint (`cargo clippy --workspace --all-targets`) とテストの段でビルドされる。 CI にはビルドのキャッシュがないため、所要時間が延びる。 ベンチマーク自体は CI で実行されない。

### メンテナンス状況

- criterion 0.8.2 は 2026-02-04 に公開 (crates.io の API で 2026-12-11 に確かめた。 yanked でない)。 前の版は 0.8.1 (2025-12-07)、0.8.0 (2025-11-30)、0.7.0 (2025-07-25) で、数か月ごとにリリースされている。 どれも yanked でない。
- リポジトリは `github.com/criterion-rs/criterion.rs` (`Cargo.toml` の `repository`) で、アーカイブされていない。 最後の push は 2026-12-07 で、未解決は 35 件 (issue とプルリクエストの合計。 GitHub の API で 2026-12-11 に確かめた)。 issue への対応の速さは確かめていない。 Rust のベンチマークの事実上の標準であり、`docs/tech-stack.md` のテストの行と `docs/tech-spec.md` の `## テスト戦略` が criterion を挙げている。

### ライセンス

- criterion 0.8.2 は `Apache-2.0 OR MIT`。 新しく加わる依存も、`MIT`、`MIT OR Apache-2.0`、`Apache-2.0 OR MIT`、`MIT/Apache-2.0`、`Apache-2.0` (ciborium・ciborium-io・ciborium-ll)、`Unlicense OR MIT` (aho-corasick) のどれかで、`docs/tech-stack.md` の「使ってよい」区分に当たる (各 `Cargo.toml` の `license`)。 `cargo deny check licenses` は追加の許可なしで通る (`deny.toml` の `allow` に加える識別子はない)。 開発用の依存で、製品のバイナリには入らないが、リポジトリのライセンスの検査には含まれる。

### 処理速度と音質

- 音質には関係しない。 ベンチマークの実行ファイルの中だけで動く。 10 分のステレオ 48 kHz の音源の読み込み (M1) と波形ピークの作成 (M2)、版の数とトラックの数を変えたプロジェクトの保存 (M3) の時間を測る。 数値の目標は定めない (`docs/tech-spec.md` の「数値の目標は未定」のまま)。 M3 の結果は `docs/thoughts/` に記録する。

### 既存ライブラリとの競合

- 競合するクレートはない。 標準ライブラリの `std::time::Instant` だけで時間を測る方法もあるが、ウォームアップ、複数回の標本、ばらつきの推定、前回との比較を自前で書くことになる。 `docs/tech-stack.md` と `docs/tech-spec.md` が criterion を選んでいるため、それに揃える。 itertools は 0.15.0 が既にあり、criterion が 0.13.0 を加える。 開発用の依存の中だけで、製品のバイナリには入らない。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。
- 撤退する場合は、vox-core の `Cargo.toml` から criterion と `[[bench]]` を消し、`benches/baseline.rs` を `std::time::Instant` による手書きの計測に置き換える。 本番のコードは criterion に依存していない。

## 決定

- vox-core の開発用の依存に criterion 0.8.2 (`cargo_bench_support` feature のみ。 既定の feature は外す) を加え、読み込み (M1)・波形ピークの作成 (M2)・保存 (M3) のベンチマーク (`crates/vox-core/benches/baseline.rs`) に使う。 `Cargo.lock` が版を固定する。
- ベンチマークは CI で実行しない。 手元で `cargo bench -p vox-core --bench baseline` として実行し、結果を `docs/thoughts/` に記録する。 `docs/tech-spec.md` の `## テスト戦略` の「CI で記録する」からの変更である。 理由は、10 分の音源を使うため 1 回の実行に数分かかることと、CI の共有ランナーでは同じ処理でも時間が安定せず、前回との比較に使えないことである。 CI の lint (`cargo clippy --workspace --all-targets`) はベンチマークのコードをビルドするため、コードが壊れていないことは CI で確かめる。 `.github/workflows/ci.yml` は変えない。
- テスト専用のクレート vox-testkit (`crates/vox-testkit`) を加える。 `docs/tech-spec.md` の `## クレート構成` からの変更である。 合成信号 (正弦波、グライド、ビブラート、パルス列、乱数波形、無音)、WAV のバイト列の組み立て、一時フォルダを、vox-io・vox-engine・vox-core・vox-app のテストとベンチマークが同じ実装で使うための共有部品である。 ワークスペースのほかのクレートにも外部のクレートにも依存せず (`[dependencies]` なし)、使うクレートは `[dev-dependencies]` にだけ入れる。 `license = "MIT"`、`publish = false`。 外部のクレートに依存しないため、このクレートの追加では ADR の対象になる依存が増えない (`- 対象クレート` は criterion だけ)。
- `deny.toml` の `allow` に加えるライセンスはない。

## 追記 (2026-12-12)

Phase 2 round 1 の解析 (f028。 `analyze_vocal`) の時間を測るため、vox-analysis の開発用の依存 (`[dev-dependencies]`) にも criterion を加える。 上の決定は変えない。

- 指定は vox-core と同じ (`criterion = { version = "0.8.2", default-features = false, features = ["cargo_bench_support"] }`)。 `[dependencies]` には入れない (rayon・vox-dsp・vox-model のまま)。 `Cargo.lock` に加わるのは `vox-analysis` の依存の行だけで、新しいクレートは増えない (criterion とその推移依存は vox-core がすでに加えている)。 ライセンスの検査の対象も増えない。
- ベンチマークは `crates/vox-analysis/benches/analyze.rs` (`[[bench]] name = "analyze"`、`harness = false`)。 10 分・48000 Hz の合成ボーカルの `analyze_vocal` と `Pyin::estimate` を、1 スレッドと既定のスレッドの数で測る。 手元で `cargo bench -p vox-analysis --bench analyze` として実行し、結果を `docs/thoughts/2026-12-12-analysis-benchmark.md` に記録する。 数値の目標は決めない。 CI では実行しない (lint がコードのビルドだけを確かめる点は上の決定のとおり)。
- 撤退する場合は、vox-core と同じく criterion と `[[bench]]` を消し、`std::time::Instant` による手書きの計測に置き換える。
