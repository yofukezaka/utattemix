# 0011: vox-engine のオーディオ出力に cpal (WASAPI) を使う

- 日付: 2026-12-10
- 対象クレート: cpal
- 状態: 採用

## 確認した項目

cpal は、`Cargo.lock` が固定する 0.18.2 のソースを読んで確かめた。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた (`%CARGO_HOME%\registry\src\index.crates.io-<hash>\cpal-0.18.2\`)。 `Cargo.toml` の版の指定は、`cargo add` が解決した最新の版 (0.18.2) とし、`default-features = false` で依存に加えた。 読んだファイルは `Cargo.toml`、`src\lib.rs`、`src\traits.rs`、`src\device_description.rs`、`src\error.rs`、`src\host\error_emit.rs`、`src\platform\mod.rs`、`src\host\wasapi\device.rs`、`src\host\wasapi\stream.rs` である。

### Windows 対応状況と Rust との互換性

- `Cargo.toml` の `rust-version` は 1.85 で、プロジェクトの 1.100 より低い。 `target.'cfg(target_os = "windows")'.dependencies` に `windows` と `windows-core` (必須) があり、`asio-sys`・`audio_thread_priority`・`jack`・`num-traits` は任意 (feature で有効にしたときだけ) である。 Windows のホストは WASAPI で、`cpal::default_host()` が返す。
- 使った API:
  - `cpal::default_host()`、`HostTrait::{output_devices, default_output_device}` (`src\traits.rs`)。
  - `DeviceTrait::{description, id, supported_output_configs, default_output_config, build_output_stream}`。 デバイス名は `DeviceDescription::name()` (`src\device_description.rs`)、同じデバイスかどうかは `DeviceId` の比較で見分ける。
  - `StreamConfig { channels, sample_rate, buffer_size }` と `BufferSize::{Default, Fixed(frames)}`、`SupportedBufferSize::{Range { min, max }, Unknown}`、`SupportedStreamConfigRange::{min_sample_rate, max_sample_rate, buffer_size, sample_format}` (`src\lib.rs`)。
  - `StreamTrait::play` (`src\traits.rs`)、`cpal::Error::kind()` と `ErrorKind` (`src\error.rs`。 `#[non_exhaustive]`)。
- ストリームの形式: WASAPI の出力は共有モードで、`AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` を付けて初期化する (`src\host\wasapi\device.rs` の `build_output_stream_raw_inner`)。 デバイスのミックス形式のチャンネル数・サンプルレート・形式と違っても、`channels: 2`・f32 で開ける。 `supported_output_configs` が返すチャンネル数はミックス形式のもの (`supported_formats` のコメントに「共有モードで対応するのは既定のチャンネル数だけと仮定する」とある) なので、一覧の作成ではチャンネル数を見ない。
- サンプルレート: 出力の対応レートは 8000 Hz 以上 384000 Hz 以下 (`device.rs` の `OUTPUT_MIN_SAMPLE_RATE`・`OUTPUT_MAX_SAMPLE_RATE`)。 `docs/superpowers/specs/2026-12-09-f004-playback-audio-settings.md` の `### オーディオ出力` の範囲と同じである。 `supported_output_configs` は、各レートと各サンプル形式の組を `min_sample_rate == max_sample_rate` の 1 件ずつで返す。 アプリは f32 のものだけを集める。
- バッファサイズ: 共有モードの `Initialize` は任意の長さを受け付け、コールバックの周期は常に `GetDevicePeriod` の値で、要求した値はリングバッファの長さ (遅延) だけに効く (`build_output_stream_raw_inner` のコメント)。 `supported_output_configs` の `buffer_size` は、ハードウェアのオフロード (`GetBufferSizeLimits` が成功する場合) では実際の上限・下限の `Range`、ソフトウェアのスタックではデバイスの周期のフレーム数の `Range { min: n, max: n }` になる。 本機 (Windows 11) の実測では、デバイスにより `(80, 3840)` のような範囲が得られた。 アプリの `DeviceInfo::buffer_range` は、f32 の各レートの `Range` の最小の最小から最大の最大までをとる (`buffer_range_of`)。 したがって、ソフトウェアのスタックでは「デバイスが受け付ける範囲」ではなく、各レートでのデバイスの周期のフレーム数の最小から最大までで、UI の選択肢の目安である。 共有モードは要求を任意の長さで受け付け、要求の値はリングバッファの長さだけに効くので、この範囲を選択肢の目安に使うことで足り、実装は変えない (判断: 範囲を厳密に報告するための追加の問い合わせは、効果がない)。 `Unknown` は `GetDevicePeriod` も失敗したときで、アプリは範囲なし (`DeviceInfo::buffer_range == None`) として扱う。
- スレッド: WASAPI の `Stream` は `unsafe impl Send + Sync` で、`assert_stream_send!` で確かめられている (`stream.rs`)。 `Stream` を捨てると、コールバックのスレッドに終了を伝えて `join` する (`impl Drop for Stream`)。 したがって、`Stream` を捨てた後はコールバックがもう呼ばれず、コールバックが持っていた値 (エンジンの置き場) を安全に取り出せる。
- エラー: ストリームを開いている間のエラーは、`build_output_stream` に渡したエラーのコールバックに、cpal のスレッドから届く (`emit_error`。 `src\host\error_emit.rs`)。 WASAPI は、デバイスの外れ・無効化を `DeviceNotAvailable`・`StreamInvalidated`、バッファの不足を `Xrun`、そのほかの失敗を `BackendError` などで報告する (`stream.rs`)。 アプリは `Xrun`・`DeviceChanged`・`RealtimeDenied` を一時的な不具合として無視し、ほかをデバイスのエラーとして UI に知らせる (`cpal_output.rs` の `is_fatal_error_kind`)。 `DeviceChanged` を無視する判断の根拠: cpal の doc は、`DeviceChanged` を「経路が切り替わり、ストリームは自動で付け替えられた。 ストリームは動き続け、作り直しは要らない」とし、既定のデバイスのストリームにだけ届くと書く (`src\error.rs` の `ErrorKind::DeviceChanged`)。 既定のデバイスのストリームは、システムの既定のデバイスの変更に Windows の音声エンジンが追従する (`src\host\wasapi\device.rs` の `activate_audio_interface_sync` の doc。 `device.rs` の 346〜351 行)。 一方、WASAPI の実装は、既定のデバイスの変更を `DeviceChanged` ではなく、既定のデバイスがなければ `DeviceNotAvailable`、あれば `StreamInvalidated` で報告するので (`src\host\wasapi\stream.rs` の `default_device_change_error`)、これらは異常に数え、ストリームを閉じる。 `DeviceChanged` が届いたときは、音が鳴り続けるので UI に知らせない。

### メンテナンス状況

- 0.18.2 は 2026-08-16 に公開 (crates.io の API で確かめた。 0.18.1 は 2026-06-07、0.18.0 は 2026-06-06、0.17.3 は 2026-02-18)。 リポジトリは `github.com/RustAudio/cpal` (RustAudio の組織)。 ダウンロード数は約 3300 万で、Rust のオーディオ出力の事実上の標準であり、直近 1 年の間に 5 回以上リリースされている。 yanked の版は 0.17.2 だけで、0.18.2 は yanked でない。

### ライセンス

- 0.18.2 は `Apache-2.0` (`Cargo.toml` の `license`)。 `docs/tech-stack.md` の「使ってよい」区分で、`deny.toml` の `allow` に加える識別子はない。
- Windows の依存の木 (`cargo tree -p vox-engine -e normal --target x86_64-pc-windows-msvc`) は、`dasp_sample`、`windows`、`windows-core` などで、`cargo deny check licenses` は追加の許可なしで通る。 `asio-sys` は feature `asio` を有効にしたときだけの任意の依存で、有効にしないので依存の木に入らない。 Steinberg ASIO SDK のライセンスの確認が要るため、ASIO は `docs/tech-stack.md` のとおり既定のビルドに含めない。
- `Cargo.lock` には、ほかのプラットフォーム (Linux の `alsa`、macOS の `coreaudio-rs` など) の依存も載る。 `deny.toml` の `[graph] targets` が `x86_64-pc-windows-msvc` だけなので、検査の対象にならない (アプリの配布は Windows 向けだけ)。

### 処理速度と音質

- cpal は音声のデータを加工せず、`f32` のバッファをそのまま WASAPI に渡す。 エンジンが 2 チャンネル f32 を書き込み、サンプルレートの変換はエンジンのリサンプラーが行う。 ストリームの形式がデバイスのミックス形式と違うときは、共有モードの音声エンジンが変換する (`AUTOCONVERTPCM`)。 アプリ側では、「ボーカル音源に合わせる」のときにボーカルのトラックの再生にリサンプラーを通さない。
- コールバックのクロージャがエンジンを所有し (`EngineHolder`)、ロックなしで `Engine::process` を呼ぶ。 コールバックは待たず、確保・解放・ログ出力をしない (`docs/adr/0010-engine-realtime.md`)。 エンジンを `close` や `OpenFailure` で返すため、`EngineHolder` を `Drop` するときに、エンジンを共有の置き場 (`Arc<Mutex<Option<Engine>>>`) に戻す。 クロージャが捨てられるのは、cpal のスレッドの終わり (`Stream` の `Drop` の `join` の中。 `src\host\wasapi\stream.rs` の `impl Drop for Stream`) と、`build_output_stream` の失敗のときだけで、どちらもコールバックの外なので、ここでのロックは許される。 `close` は `Stream` を捨てた後に置き場から取り出す。

### 既存ライブラリとの競合

- 競合するクレートはない。 `docs/tech-stack.md` の主要ライブラリの表が、音声出力に cpal (WASAPI) を第一候補として挙げている。 `rtrb`・`arc-swap`・`assert_no_alloc` (ADR 0010) とは役割が分かれる (cpal はデバイスとの入出力だけ)。

### 未成熟・実験的な場合のリスクと撤退方法

- cpal は成熟しているが、0.x のため版が上がるたびに API が変わりうる。 `Cargo.lock` が版を固定し、`CpalOutput` は `AudioOutput` トレイト (vox-engine の `output.rs`) の裏にだけ置くので、cpal の API の変更は `cpal_output.rs` に閉じる。
- 撤退する場合は、`cpal_output.rs` を別の実装 (WASAPI を `windows` クレートで直接呼ぶ、または別のオーディオ出力のクレート) に置き換える。 `AudioOutput` を使う側 (vox-core) とテスト (偽のデバイス `FakeOutput`) は変わらない。

## 決定

- vox-engine のオーディオ出力に cpal 0.18.2 (WASAPI) を使う。 `Cargo.toml` は `cpal = { version = "0.18.2", default-features = false }` とし、`Cargo.lock` が固定する。 feature は何も有効にしない (ASIO・JACK を含めない)。
- `deny.toml` の `allow` に加えるライセンスはない。
