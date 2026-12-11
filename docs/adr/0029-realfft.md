# 0029: 実数の入力の FFT に realfft を使う

- 日付: 2026-12-12
- 対象クレート: realfft
- 状態: 採用

## 確認した項目

realfft は、`Cargo.lock` が固定する版 (3.5.1) のソースと `Cargo.toml` を読んで確かめた。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 vox-dsp の `[dependencies]` に、版の指定 `3.5.1` で加える。 realfft は、実数の入力の FFT を rustfft ([ADR 0028](0028-rustfft.md)) の上で行う。 同じ長さの複素数の FFT の約半分の計算で済む。 vox-dsp は次の 2 か所で使う。

- `Stft` (`crates/vox-dsp/src/stft.rs`): 窓を掛けた実数のフレームを順方向に変換し、振幅スペクトルを求める。 f027 の pYIN は使わず、f028 の発音検出 (スペクトルフラックス) が使う。
- `YinDifference` (`crates/vox-dsp/src/yin.rs`): YIN の差分関数 `d(τ) = E0 + E(τ) − 2 r(τ)` の相互相関 `r(τ)` を、順方向 2 回と逆方向 1 回の変換で求める。 f027 の pYIN が使う。

### Windows 対応状況と Rust との互換性

- realfft 3.5.1 (`Cargo.toml`: `rust-version` 1.61)。 プロジェクトの 1.100 より低い。 純粋な Rust のクレートで、Windows (x64) で動く。 vox-dsp の単体テスト (`cargo test -p vox-dsp`) を Windows 11 で実行して確かめた。
- feature は既定のまま (`default = ["rustfft/default"]`) とする。 AVX・SSE の選択は rustfft が実行時に行う ([ADR 0028](0028-rustfft.md))。
- 使う API (`src\lib.rs`):
  - `RealFftPlanner::<f64>::new()`、`plan_fft_forward(len)`、`plan_fft_inverse(len)` (`Arc<dyn RealToComplex<f64>>`、`Arc<dyn ComplexToReal<f64>>` を返す)。
  - `make_input_vec()`・`make_output_vec()`・`make_scratch_vec()`・`get_scratch_len()` (確保は作るときの 1 回だけにして、フレームごとの確保を避ける)。
  - `RealToComplex::process_with_scratch(&self, input, output, scratch)`、`ComplexToReal::process_with_scratch(...)`。 どちらも入力のバッファを書き換える。 逆変換は `1 / len` を掛けないので、呼び出し側で掛ける (`YinDifference::compute`)。 バッファの長さが違うと `Err` を返す。 vox-dsp はバッファを計画から作るので長さは常に合い、`expect` で扱う。
- 依存するクレートは rustfft 6.4.1 だけである。 realfft 3.5.1 は、rubato 5.1.0 ([ADR 0008](0008-engine-rubato.md)) の推移依存としてすでに `Cargo.lock` にある。 本 ADR の変更で `Cargo.lock` に加わるのは、`vox-dsp` のパッケージの項目だけである (`git diff Cargo.lock` で確かめた)。

### メンテナンス状況

- realfft 3.5.1 は 2026-10-26 に公開 (crates.io の API で 2026-12-12 に確かめた。 yanked でない)。 前の版は 3.5.0 (2025-06-12)、3.4.0 (2024-09-26)、3.3.0 (2023-05-28) で、どれも yanked でない。 累計のダウンロード数は 2335 万である。
- リポジトリは `github.com/HEnquist/realfft` (`Cargo.toml` の `repository`) で、アーカイブされていない。 最後の push は 2026-10-26 で、未解決は 2 件 (issue とプルリクエストの合計。 GitHub の API で 2026-12-12 に確かめた)。 rubato の作者が保守しており、rubato が内部で使う。

### ライセンス

- realfft 3.5.1 は `MIT`。 依存の rustfft は `MIT OR Apache-2.0` ([ADR 0028](0028-rustfft.md))。 `docs/tech-stack.md` の「使ってよい」区分に当たる (`cargo metadata` の `license`)。 `cargo deny check licenses` を実行し、`licenses ok` を得た。 `deny.toml` の `allow` に加える識別子はない。

### 処理速度と音質

- 音質には関係しない。 STFT と YIN の差分関数は、読み込んだ音声の解析にだけ使い、再生・書き出しの音の経路に入らない。 計算は f64 で行う。
- 速度は、実数の入力に特化した変換で、同じ長さの複素数の FFT より速い。 YIN の差分関数は、FFT を使わない素朴な計算が `O(窓 × 最大の遅れ)` のところを、`O(N log N)` (N は 2 のべきの FFT の長さ) にする。 サンプルレート 44100 Hz では、窓と最大の遅れが各 802 サンプルで、FFT の長さは 4096 点である。 384000 Hz では 32768 点である。

### 既存ライブラリとの競合

- 競合するクレートはない。 rubato 5.1.0 が同じ realfft 3.5.1 を使うため、依存の版が 1 つにそろう。 rustfft の複素数の FFT だけで実数の信号を扱うこともできるが、入力を複素数に詰め直す手間と、約 2 倍の計算が要る。 `docs/tech-stack.md` の「FFT」の行も realfft を挙げる。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。 API は安定している (3.x)。
- 撤退する場合は、vox-dsp の `Stft` と `YinDifference` の中身を、rustfft の複素数の FFT 直接か別のクレートに置き換える。 公開の型・関数の形は変わらず、vox-analysis と呼び出し側の変更は要らない。

## 決定

- vox-dsp の `[dependencies]` に realfft 3.5.1 (feature は既定のまま) を加える。 `Cargo.lock` が版を固定する。
- `Stft` と `YinDifference` の FFT は realfft で行う。
- `deny.toml` の `allow` に加えるライセンスはない。
