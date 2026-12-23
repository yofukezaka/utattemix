# 0008: vox-engine のトラックごとのリサンプルに rubato を使う

- 日付: 2026-12-10
- 対象クレート: rubato
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性

- rubato 5.1.0。 純粋な Rust のクレートで、OS に依存せず Windows (x64) で動く。 `edition` は 2021、`rust-version` は 1.87 で、`rust-toolchain.toml` の 1.100.1 とワークスペースの edition 2024 から使える (確認したファイル: rubato 5.1.0 の `Cargo.toml`。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 `%CARGO_HOME%\registry\src\index.crates.io-<hash>\rubato-5.1.0\Cargo.toml`)。 `Cargo.lock` が 5.1.0 に固定する (`cargo add` が解決した最新の版)。
- 使う feature は既定の `fft_resampler` (`realfft`、`num-complex` を有効にする) だけである。 `Async` は feature の指定なしで使える。
- 使った API (すべて rubato 5.1.0 の `src` 以下を読んで確かめた):
  - `src\synchro.rs`: `Fft<T>` (FFT による固定比の同期リサンプラー)、`FixedSync::{Input, Output, Both}`、`Fft::new_custom(sample_rate_input, sample_rate_output, chunk_size, sub_chunks, nbr_channels, window, fixed) -> Result<Fft<T>, ResamplerConstructionError>`。 `FixedSync::Both` では、入力と出力が 1 回の処理でどちらも FFT のブロック 1 つ分 (`fft_size_in`、`fft_size_out`) に決まる (`calc_chunk_sizes`)。 `fft_size_in = fft_chunks × (入力のレート ÷ gcd)`、`fft_size_out = fft_chunks × (出力のレート ÷ gcd)` で、`fft_chunks` は `chunk_size` を最小のブロック (`入力のレート ÷ gcd`) で割って切り上げた値 (`new_custom`)。
  - `src\synchro.rs`: `Resampler::output_delay` は `fft_size_out / 2` (出力のフレーム数)、`Resampler::reset` は内部の状態を 0 に戻す (確保しない)。 `process_into_buffer` の経路 (`resample_unit` を含む) に確保はなく、入力と出力のスクラッチは `new_custom` で確保済みである。 コールバックの中で確保がないことは、確保と解放を数えるアロケーターを入れた一時的なテストでも確かめた (確保と解放の回数 0。 本実装の `process` 全体で、シーク・折り返し・スナップショットの採用を含む)。
  - `src\asynchro.rs`: `Async<T>` (補間による非同期のリサンプラー)、`FixedAsync::{Input, Output}`、`Async::new_sinc(resample_ratio, max_resample_ratio_relative, &SincInterpolationParameters, chunk_size, nbr_channels, fixed) -> Result<Async<T>, ResamplerConstructionError>`。 `FixedAsync::Output` では 1 回の処理の出力が `chunk_size` に固定され、入力は `input_frames_next()` (`calculate_input_size`: `last_index + chunk_size × 入力の歩幅 + sinc の長さ` の切り上げ) のフレームで、呼び出しごとに変わる。 `reset` は内部のバッファを 0 に戻して `last_index` を初期値に戻すだけで確保しない。 `process_into_buffer` の経路 (`update_mask`、`copy_from_channel_to_slice`、`InnerResampler::process`) に確保はない。 コンストラクターが入力のスクラッチ (`calculate_max_input_size + 2 × sinc の長さ`) を確保する。
  - `src\asynchro_sinc.rs`: `SincInterpolationParameters::new(sinc_len, window).oversampling_factor(..)` (`sinc_len` は 8 の倍数に切り上げられる)、`resolve_cutoff` (遮断周波数を自動で決め、ダウンサンプルのときは比を掛けて出力のナイキスト周波数の下にする)、`init_last_index` は `-(sinc の長さ - 1)`。
  - `src\lib.rs`: `Resampler` トレイト (`process_into_buffer(buffer_in, buffer_out, indexing)`、`input_frames_next`、`output_frames_next`、`output_delay`、`reset`)、`Indexing { input_offset, output_offset, partial_len, active_channels_mask }` (`active_channels_mask` を `None` にすれば確保しない)、`validate_buffers` (入力・出力のバッファのチャンネル数とフレーム数の検査)。
  - `audioadapter-buffers` 5.2.0 の `src\direct.rs`: `InterleavedSlice::new` / `new_mut` (`rubato::audioadapter_buffers` として再公開されている)。 スライスを包むだけで確保しない。
- 依存するクレート (推移): audioadapter 5.0.0、audioadapter-buffers 5.2.0、audioadapter-sample 5.2.0 (`audio-codec-algorithms` 0.8.1 を使う)、realfft 3.5.1、rustfft 6.4.1 (`num-complex`、`num-integer`、`num-traits`、`primal-check`、`strength_reduce`、`transpose`)、`visibility` 0.1.1、`windowfunctions` 0.1.1。 いずれも `Cargo.lock` に固定される。

### メンテナンス状況

- 作者は HEnquist (リポジトリは `Cargo.toml` の `repository` の `github.com/HEnquist/rubato`)。 `cargo add` が解決した最新の版が 5.1.0 である。 crates.io の公開日と issue への対応の様子は、オフラインの調査では確かめていない。
- `docs/tech-stack.md` の主要ライブラリの表で、サンプルレート変換の第一候補としている。

### ライセンス

- `MIT OR Apache-2.0` (rubato 5.1.0 の `Cargo.toml` の `license`)。 MIT のままアプリを配布できる。 `docs/tech-stack.md` の「使ってよい」区分に当たり、`deny.toml` の `allow` に加える識別子はない。
- 推移した依存のライセンスは `cargo metadata` で確かめた。 audioadapter、audioadapter-buffers、audioadapter-sample、num-complex、num-integer、num-traits、primal-check、rustfft、strength_reduce、transpose は `MIT OR Apache-2.0`、realfft と windowfunctions は `MIT`、visibility は `Zlib OR MIT OR Apache-2.0`、audio-codec-algorithms は `0BSD OR Apache-2.0`。 `cargo deny check licenses` が通る。

### 処理速度と音質

- 音質: `Fft` は入力を FFT で変換し、スペクトルを延ばすか切り詰めて、アンチエイリアスのフィルター (窓は `BlackmanHarris2`) を掛けて逆変換する。 レートの比は整数の比 (gcd で約分したもの) で正確に決まり、浮動小数点の比の誤差が溜まらない。 トラックのレートと出力のレートが同じトラックにはリサンプラーを通さず、サンプルをそのまま足す (feature doc f004 の `### ミキサー`)。
- 設定 (`crates/vox-engine/src/resample.rs`): `FixedSync::Both`、`sub_chunks` は 1。 `chunk_size` は、入力のブロックが 256 フレーム前後 (rubato の `Fft::new` が目指すサブチャンクの大きさ。 遅延と使い始めに捨てる分の処理を小さくする) になる最小の整数倍とし、小さい側のブロックを 32 フレーム以上にする (rubato の遮断周波数の近似式 `calculate_cutoff` が、窓の長さ 32 以上を前提にしているため。 `src\windows.rs`)。 例: 44100 → 48000 は入力 294・出力 320 フレーム (遅延 160)、384000 → 8000 は入力 1536・出力 32 フレーム (遅延 16)。
- 入力のバッファ 790528 フレームとの関係: 1 回のコールバックの最大 16384 フレームを使い始めの区間で出すのに要る入力は、`(遅延 + 16384) ÷ 出力のブロック` を切り上げた数に入力のブロックを掛けた値になる。 上の設定では、レートの比が最大の 384000 → 8000 でも `(16 + 16384) ÷ 32 = 512.5 → 513` ブロック × 1536 = 787968 フレームで、790528 以下に収まる (`resample::tests` の `largest_ratio_needs_787968_input_frames_for_16384_output_frames`)。 8000〜384000 Hz のよく使われる 14 のレートのすべての組 (同じレートを除く) でも、16384 フレームに要る入力が 790528 以下であることをテストで確かめた (`every_common_rate_pair_fits_16384_output_frames_in_the_input_buffer`)。
- 切り替え: `Fft` のブロックはレートの組の最小の単位 (`レート ÷ gcd`) より小さくできない。 gcd が極端に小さい組 (例えば 383999 Hz → 8000 Hz) では、`Fft` のブロックが 383999 フレームになり、16384 フレームの出力に要る入力が 3 ブロック = 1151997 フレームとなって、790528 フレームを超える。 トラックのレートと出力のレートは 8000〜384000 Hz の任意の値を取りうるため、`Resampler::new` は上の式 (`(遅延 + 16384) ÷ 出力のブロック` の切り上げ × 入力のブロック) が 790528 を超える組だけ、`Fft` ではなく `Async` (sinc 補間) を使う (`FftPlan::fits_input_buffer`)。 `Fft` に収まる組は、これまでどおり `Fft` を使う。 境界は 263509 Hz → 8000 Hz (3 × 263509 = 790527 で `Fft`) と 263511 Hz → 8000 Hz (790533 で `Async`) で、テストで確かめた (`async_resampler_is_used_only_when_the_fft_blocks_exceed_the_input_buffer`)。 8000〜384000 Hz のよく使われる 14 のレートのすべての組は `Fft` に収まる (`every_common_rate_pair_uses_the_fft_resampler`)。
- `Async` の設定 (`crates/vox-engine/src/resample.rs`): `FixedAsync::Output`、出力のブロックは 32 フレーム、`max_resample_ratio_relative` は 1.0 (比を変えない)、窓は `BlackmanHarris2`、補間は既定の `Cubic`、`oversampling_factor` は 128。 sinc の長さは `128 × クランプ(入力のレート ÷ 出力のレート, 1, 16)` フレームで、ダウンサンプルのときに遷移帯域を出力のナイキスト周波数に対して保つために比に比例して長くし、上限は 2048 フレームとする。 使い始めの区間で、フィルターの長さ L の分 (先読みの L ÷ 2 と、遅延の分を捨てるための L ÷ 2) だけ余分に入力が要るため、長さを比どおりに伸ばすとレートの比が 48 のときに 790528 フレームの余裕 (786432 + 4096) を超える (6144 フレームでは超えることを試して確かめた)。 2048 フレームなら、383999 Hz → 8000 Hz で 16384 フレームの出力に要る入力は 787967 フレーム (383999 → 8001 は 787869、263511 → 8000 は 540726) で、790528 以下に収まる (`async_resampler_fits_16384_output_frames_at_the_largest_ratio_in_the_input_buffer`)。 出力のブロックを小さくするのは、ブロックの切り上げで余分に要る入力 (最大でブロック 1 つ分) を小さくするためである。
- `Async` の遅延: `Resampler::output_delay` は `sinc の長さ × 出力のレート ÷ 入力のレート ÷ 2` だが、ソースのフレーム S から 1.0 になる階段を入力して出力が 0.5 を横切る位置を測ると、実際の遅延はそれより 1 フレーム弱短かった (383999 → 8000 で `output_delay` の 21 を使うと 0.64 フレーム早く、1 を引いた 20 を使うと 0.36 フレーム遅い)。 本実装は `round(sinc の長さ × 比 ÷ 2 - 1)` を遅延として捨て、測った位置のずれが 0.5 フレーム以内であることをテストで確かめた (`async_resampler_delay_matches_the_position_of_a_step`)。 `Async` の遅延は `Fft` と違い整数のフレームに揃わないため、インパルスの位置の誤差は ±1 フレーム以内を許す (feature doc の RS6)。
- `Async` の音質: ダウンサンプルの比が大きい組 (16 を超える) では、sinc の長さが比に比例して伸びないため `Fft` より遷移帯域が広く、出力のナイキスト周波数に近い帯域のエイリアシングの抑えが弱い。 このような組 (入力 263509 Hz 以上、出力 8000 Hz 前後で最大公約数が小さいもの) は実際の音源ではほとんど起きないため、許容する。 `Async` では、遮断周波数が自動 (`resolve_cutoff`) で、レートの比は浮動小数点 (`出力 ÷ 入力`) になる。 コールバックの大きさに依らず同じ出力になる (出力のブロックごとに処理し、入力の位置は呼び出しをまたいで引き継ぐ)。
- 速度: コールバックの中の処理は、入力のコピーと FFT のブロックごとの処理だけで、確保・解放・ロックをしない。 リサンプラーの生成 (FFT の計画と 790528 フレームの入力のバッファの確保) は UI 側かワーカーで行う。

### 既存ライブラリとの競合

- 競合するクレートはない。 FFT の実装 (realfft、rustfft) は `docs/tech-stack.md` の「FFT」の第一候補と同じで、後の Phase で vox-dsp や vox-analysis が使うときも同じ版にそろう。
- sinc 補間の `Async` リサンプラーも rubato に含まれる。 任意のレートの比に使える代わりにレートの比が浮動小数点になり、遅延が整数のフレームに揃わない。 本 feature はレートの比が整数の比で決まる `Fft` を使い、`Fft` のブロックが入力のバッファに収まらない組だけ `Async` を使う (上の「切り替え」)。

### 未成熟・実験的な場合のリスクと撤退方法

- 実験的なクレートではない。 5.x で API (audioadapter への移行) が変わっており、メジャー版が上がると呼び出しの変更が要る。 `Cargo.lock` が 5.1.0 に固定する。
- 撤退する場合は、`crates/vox-engine/src/resample.rs` の `Resampler` の内部 (`Fft` と `Async` の生成と `process_into_buffer` の呼び出し) だけを別のリサンプラーに置き換える。 エンジンと vox-core は `Resampler` の `new`・`latency_frames` と、`ResamplerDelivery` だけを使う。

## 決定

- vox-engine のトラックごとのリサンプルに rubato の `Fft` (固定比の同期リサンプラー) を使う。 `Fft` のブロックが 790528 フレームの入力のバッファに収まらないレートの組だけ、rubato の `Async` (sinc 補間) に切り替える。 `Cargo.toml` の版の指定は `5.1.0` とし、`Cargo.lock` が 5.1.0 に固定する。
- リサンプルの置き場所は [0009-resampler-location.md](0009-resampler-location.md) に残す。

## 追記 (2026-12-12、f045)

Phase 2 round 2 の f045 ([feature doc](../superpowers/specs/2026-12-12-f045-resampler-to-dsp.md)) で、rubato を包む部分を vox-dsp の `StreamResampler` (`crates/vox-dsp/src/resample.rs`) へ移した ([ADR 0009](0009-resampler-location.md))。 rubato を直接の依存に持つクレートは、vox-engine から vox-dsp に変わった (vox-engine の `[dependencies]` から rubato を外し、vox-dsp の `[dependencies]` に加えた)。 版は 5.1.0 のまま、使う API (`Fft::new_custom`、`Async::new_sinc`、`Resampler::process_into_buffer`・`input_frames_next`・`output_frames_next`・`output_delay`・`reset`) と呼び出しの順は変えていない。 上の「確認した項目」の `crates/vox-engine/src/resample.rs` の記述は、`crates/vox-dsp/src/resample.rs` と読み替える。 確認した項目のテストは vox-dsp の `resample::tests` へ移ったが、`async_resampler_fits_16384_output_frames_at_the_largest_ratio_in_the_input_buffer` と `async_resampler_delay_matches_the_position_of_a_step` の 2 つは vox-engine に残っている。 `Resampler::new` は vox-dsp の `StreamResampler::new` が受け持つ。 撤退する場合に置き換える範囲も、`StreamResampler` の内部になる。

## 追記 (2026-12-23、f165)

rubato 5.1.0 は、極端に大きい値を入力すると panic する (#316)。 依存の版と使う API は変えず、`StreamResampler::render` が rubato に渡す前に入力の値を直して避ける ([feature doc](../superpowers/specs/2026-12-23-f165-resampler-input-limit.md)、[design doc](../superpowers/specs/2026-12-23-resampler-limit-and-crate-diagram-design.md))。 rubato の panic そのものは直らない。

### panic の場所

`src/synchro.rs` 179〜185 行で、`Fft` が逆変換の結果を `unwrap` している。 逆変換 (realfft 3.5.1 の `src/lib.rs` 671〜682 行、752〜754 行) は、先頭か末尾の虚部が 0 でないと `Err` を返し、順変換はこの虚部を 0 にする (同 435〜447 行)。 ここからの推論では、和が `f32` の範囲を超えて ∞ になると、フィルターを掛ける計算 (`src/synchro.rs` 166〜171 行) で ∞ と 0 の積が NaN になり、この検査に当たる。

### 上限

有限で ±65536 以内 (ちょうどを含む) の値はそのまま渡し、65536 より大きい値は 65536、−65536 より小さい値は −65536、NaN と ±∞ は 0 にする。 ±1 を超える音も、±32768 の尺度で書かれた音も変わらない。 定数は vox-dsp の `RESAMPLER_INPUT_LIMIT` で、カラオケの解析の前処理 (vox-analysis の `resample_karaoke`) も同じ定数を使う。

### 測った範囲

2026-12-23 に、値を収める前の `StreamResampler` を、リポジトリの外の使い捨てのプログラムで測った。 モノラルで 4096 フレームを 8 回、レートの組は 186 組 (よく使う 14 のレートの違うものどうし 182 組と、44101→48000、383999→8000、383999→44100、383997→48000) である。 `Async` を使うのは 1 組 (383999→8000)、ほかは `Fft` である。 数は、50 サンプルごとに符号の変わる矩形波 / 1 サンプルごとに符号の変わる波 / 一定の値の順に示す。

| 振幅 | panic した組 | 有限でない値が出た組 |
| --- | --- | --- |
| 65536 | 0 / 0 / 0 | 0 / 0 / 0 (出力の最大は入力の振幅の 2.02 倍) |
| 1e30 | 0 / 0 / 0 | 0 / 0 / 0 |
| 1e37 | 111 / 185 / 185 | 74 / 0 / 0 |
| 1e38 | 185 / 185 / 185 | 0 / 0 / 0 |
| `f32::MAX` | 185 / 185 / 185 | 1 / 0 / 1 (`Async` の組) |

`Async` の組は panic しなかったが、`f32::MAX` では有限でない値が出た。

### 見積もり (測っていない組と波形)

`Fft` の 1 ブロックの入力は `INPUT_BUFFER_FRAMES` (790528) フレーム以下なので、絶対値の和は約 5.2e10 以下である。 フィルターは和が 1 になるように正規化され (`src/sinc.rs` 29〜48 行)、変換の長さで割ってから使われる (`src/synchro.rs` 111〜113 行)。 `f32` の最大 (約 3.4e38) まで 20 桁以上の差がある。 `Async` は、最大 2048 フレーム (`ASYNC_SINC_LEN` × `ASYNC_MAX_SINC_RATIO`) のフィルターと入力の積の和を、近い 4 点の分だけ重みを付けて足すので (`src/asynchro_sinc.rs` 279〜311 行と 390〜457 行、積の和は `src/sinc_interpolator/mod.rs` と、同じフォルダの `sinc_interpolator_avx.rs`・`sinc_interpolator_sse.rs`)、さらに小さい。
