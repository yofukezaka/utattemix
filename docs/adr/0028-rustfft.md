# 0028: FFT の実装に rustfft を使う

- 日付: 2026-12-12
- 対象クレート: rustfft
- 状態: 採用

## 確認した項目

rustfft は、`Cargo.lock` が固定する版 (6.4.1) のソースと `Cargo.toml` を読んで確かめた。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 vox-dsp (f027 で新しく作るクレート。 窓関数 `hann`、STFT `Stft`、YIN の差分関数 `YinDifference` を置く) の `[dependencies]` に、版の指定 `6.4.1` で加える。 vox-dsp のコードは、複素数の型 `rustfft::num_complex::Complex` だけを直接使う。 FFT の計画と実行は、realfft ([ADR 0029](0029-realfft.md)) が rustfft の上で行う。 `docs/tech-stack.md` の「FFT」の行 (rustfft + realfft) の第一候補である。

### Windows 対応状況と Rust との互換性

- rustfft 6.4.1 (`Cargo.toml`: `rust-version` 1.61)。 プロジェクトの 1.100 より低い。 純粋な Rust のクレートで、Windows (x64) で動く。 vox-dsp の単体テスト (`cargo test -p vox-dsp`) を Windows 11 で実行して確かめた。
- feature は既定のまま (`default = ["avx", "sse", "neon"]`) とする。 x86_64 では、実行時に `is_x86_feature_detected!("avx")` と `is_x86_feature_detected!("fma")` で CPU を調べて AVX の実装を選ぶ (`src\avx\avx32_butterflies.rs`、`src\avx\avx64_butterflies.rs`)。 対応しない CPU では SSE か通常の実装に切り替わる。 ビルド時の `target-cpu` の指定は要らない。 `neon` は ARM 用で、x86_64 ではビルドされない。
- 使う API は realfft 経由で使うものが中心である。 vox-dsp が直接使うのは `rustfft::num_complex::Complex` (`num-complex` の再公開) だけである。
- 依存するクレートは、num-complex 0.4.6、num-integer 0.1.47、num-traits 0.2.19、primal-check 0.3.4、strength_reduce 0.2.4、transpose 0.2.3 の 6 個である (`cargo tree -p vox-dsp -e normal`)。 rustfft と 6 個すべてが、rubato 5.1.0 ([ADR 0008](0008-engine-rubato.md)) の推移依存としてすでに `Cargo.lock` にある。 本 ADR の変更で `Cargo.lock` に加わるのは、`vox-dsp` のパッケージの項目だけである (`git diff Cargo.lock` で確かめた)。

### メンテナンス状況

- rustfft 6.4.1 は 2025-09-18 に公開 (crates.io の API で 2026-12-12 に確かめた。 yanked でない)。 前の版は 6.4.0 (2025-06-12)、6.3.0 (2025-04-18)、6.2.0 (2024-01-22) で、どれも yanked でない。 累計のダウンロード数は 4195 万である。
- リポジトリは `github.com/ejmahler/RustFFT` (`Cargo.toml` の `repository`) で、アーカイブされていない。 最後の push は 2026-11-30 で、未解決は 19 件 (issue とプルリクエストの合計。 GitHub の API で 2026-12-12 に確かめた)。 issue への対応の速さは確かめていない。 Rust の FFT の事実上の標準で、realfft と rubato が内部で使う。

### ライセンス

- rustfft 6.4.1 は `MIT OR Apache-2.0`。 依存の 6 個もすべて `MIT OR Apache-2.0` である (`cargo metadata` の `license`)。 `docs/tech-stack.md` の「使ってよい」区分に当たる。 `cargo deny check licenses` を実行し、`licenses ok` を得た。 `deny.toml` の `allow` に加える識別子はない。

### 処理速度と音質

- 音質には関係しない。 vox-dsp の STFT と YIN の差分関数は、読み込んだ音声の解析 (ピッチ・発音位置) にだけ使い、再生・書き出しの音の経路に入らない。 計算は f64 で行う。
- 速度は、実行時に選ぶ AVX・SSE の実装により、2 のべきの長さの FFT も、それ以外の長さの FFT も速い。 本 feature の最大の FFT は、サンプルレート 384000 Hz の YIN の差分関数で 32768 点 (フレームの長さ + 積分の長さ以上の 2 のべき) である。 解析のジョブで使い、オーディオのコールバックでは使わない。 rubato 5.1.0 の FFT のリサンプラーも、同じ rustfft を使う。

### 既存ライブラリとの競合

- 競合するクレートはない。 rubato 5.1.0 が同じ rustfft 6.4.1 を使うため、依存の版が 1 つにそろう。 ほかの FFT の候補 (FFTW の C のバインディングなど) は、C のライブラリのビルドと GPL の混入を避けるため採らない。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。
- 撤退する場合は、vox-dsp の `Stft` と `YinDifference` (どちらも FFT をこの 2 つの型の内側に閉じ込めている) の中身を、別の FFT のクレートか素朴な実装に置き換える。 公開の型・関数の形は変わらず、vox-analysis と呼び出し側の変更は要らない。

## 決定

- vox-dsp の `[dependencies]` に rustfft 6.4.1 (feature は既定のまま) を加える。 `Cargo.lock` が版を固定する。
- 窓関数・STFT・YIN の差分関数の FFT は、rustfft (と realfft) で行う。
- `deny.toml` の `allow` に加えるライセンスはない。
