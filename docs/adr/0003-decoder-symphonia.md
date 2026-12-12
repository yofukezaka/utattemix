# 0003: FLAC・MP3・OGG Vorbis のデコードに symphonia を使う

- 日付: 2026-12-10
- 改訂: 2026-12-12 (「個別に判断」区分のライセンスを例外で許可する形に改めた。 #106)
- 対象クレート: symphonia
- 状態: 採用
- 例外で許可するライセンス: MPL-2.0 (symphonia, symphonia-core, symphonia-common, symphonia-metadata, symphonia-bundle-flac, symphonia-bundle-mp3, symphonia-codec-vorbis, symphonia-format-ogg)

## 確認した項目

### Windows 対応状況と Rust との互換性

- symphonia 0.6.1 は純粋な Rust のデコードライブラリで、OS に依存しない。 Windows (x64) で動く。 `rust-version` は 1.85、`edition` は 2024 で、`rust-toolchain.toml` の 1.100.1 とワークスペースの edition 2024 から使える (確認したファイル: symphonia 0.6.1 の `Cargo.toml`。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 `%CARGO_HOME%\registry\src\index.crates.io-<hash>\symphonia-0.6.1\Cargo.toml`)。
- 使う feature は `flac`、`mp3`、`vorbis`、`ogg` と、タグの読み飛ばしのための `id3v1`、`id3v2` に限る (`default-features = false`)。 `mp3` と `flac` と `vorbis` はデコーダー、`ogg` と `mp3` と `flac` はコンテナの読み取りを入れる。 `id3v2` は、ffmpeg などが MP3 の先頭に書く ID3v2 タグを、音声のデータと取り違えずに読み飛ばすために必要である。 `id3v1` は末尾の 128 バイトのタグのためである。 WAV は自前のパーサー (`crates/vox-io/src/wav.rs`) で読むため、`wav` と `pcm` は有効にしない。 `opt-simd` も有効にしない (追加の依存を避ける)。
- 使った API を、`Cargo.lock` が固定する 0.6.1 のソースで確かめた (symphonia-core 0.6.1 のパスは `...\symphonia-core-0.6.1\` からの相対)。
  - 形式の判定: `src/formats/probe.rs` の `Probe::probe(&Hint, MediaSourceStream, FormatOptions, MetadataOptions) -> Result<Box<dyn FormatReader>>`。 `symphonia::default::get_probe()` (`symphonia-0.6.1/src/lib.rs`) が、有効にした feature のフォーマットだけを登録する。 `Hint::new()` に何も与えず、内容だけで判定する (X4: 拡張子が `wav` の MP3 を MP3 として読む)。 対応しない内容では `Error::Unsupported` などを返す。
  - 入力: `src/io/mod.rs` の `trait MediaSource: Read + Seek + Send + Sync` (`is_seekable`、`byte_len`)。 `src/io/media_source_stream.rs` の `MediaSourceStream::new(Box<dyn MediaSource + 's>, MediaSourceStreamOptions)` は `'static` でない借用の入力を受け取れる。 vox-io の `ReadSeek` に `Send + Sync` を足し、`&mut dyn ReadSeek` を包む小さな型 (`MediaSource` の実装) で渡す。 包んだ型が読み取り位置を数え、進捗の `bytes_read` に使う。
  - パケットの読み取り: `src/formats/mod.rs` の `FormatReader::default_track(TrackType::Audio)`、`next_packet() -> Result<Option<Packet>>` (`Ok(None)` が終端)、`Track::codec_params` (`CodecParameters::audio()` の `sample_rate`、`channels`)。
  - コンテナとコーデックの組の検査: `FormatReader::format_info().format` (`src/formats/mod.rs` の `well_known::FORMAT_ID_OGG`、`FORMAT_ID_MP3`、`FORMAT_ID_FLAC`) と `AudioCodecParameters::codec` (`src/codecs/audio.rs` の `well_known::CODEC_ID_VORBIS`、`CODEC_ID_MP3`、`CODEC_ID_FLAC`)。 vox-io は OGG + Vorbis、MP3 + MP3、FLAC + FLAC の 3 つの組だけを受け付け、それ以外 (Ogg コンテナの FLAC や Opus など) は `sink.format` を呼ぶ前に `Unsupported` にする (feature doc は「OGG Vorbis」をコンテナとコーデックの組で定めるため。 `x5_ogg_flac_is_unsupported_before_format` で確かめる)。
  - デコード: `src/codecs/registry.rs` の `CodecRegistry::make_audio_decoder(&AudioCodecParameters, &AudioDecoderOptions)`、`src/codecs/audio.rs` の `AudioDecoder::decode(&Packet) -> Result<GenericAudioBufferRef>`。 `src/audio/generic.rs` の `GenericAudioBufferRef::samples_interleaved()` と `copy_to_slice_interleaved` が、整数・浮動小数点どちらのサンプルも 32-bit float のインターリーブに変換する (16 bit の整数は 2^15 で割る)。
  - MP3 の遅延とパディング: `src/codecs/audio.rs` の `AudioDecoderOptions::gapless` (既定 `true`。 "the decoder will trim any delay or padding frames")。 `symphonia-bundle-mp3-0.6.1/src/demuxer.rs` が LAME/Xing タグから `Track::delay` と `Track::padding` を読み (433〜436 行付近)、`Packet::trim_start` と `trim_end` に反映し、`symphonia-bundle-mp3-0.6.1/src/decoder.rs` の `MpaDecoder::decode_inner` が `gapless` のとき `buf.trim(trim_start, trim_end)` で捨てる。 vox-io は明示的に `.gapless(true)` を渡す。 `.gapless(false)` にすると X2 のフレーム数が 44100 でなく 46080 になることを確かめた。
- 確認した範囲の外: 対応する形式の拡張として symphonia が持つ AAC、ALAC、MKV、MP4 などは、feature を有効にしないためコンパイルにも入らない。

### メンテナンス状況

- 作者は Philip Deljanov で、リポジトリは pdeljanov/Symphonia。 crates.io の記録では、0.6.1 は 2026-08-13、0.6.0 は 2026-05-15、0.5.5 は 2025-10-11 に公開された。 クレートは 2020-09-01 に作られ、ダウンロード数は 2500 万を超える。
- 0.x のため、0.5 から 0.6 で API が変わった (`Packet` と `Track` の構造、`FormatOptions` と `AudioDecoderOptions` の分離など)。 更新は Cargo.toml の版指定と Cargo.lock で止める。

### ライセンス

- symphonia 0.6.1 と、本アプリが使う feature で入る symphonia-core、symphonia-common、symphonia-metadata、symphonia-bundle-flac、symphonia-bundle-mp3、symphonia-codec-vorbis、symphonia-format-ogg の 8 クレートは、いずれも `MPL-2.0` である (各 `Cargo.toml` の `license`。 `cargo metadata` で確認した)。 `docs/tech-stack.md` の「個別に判断」区分に当たり、「使わない」区分 (GPL、AGPL、非商用限定、ライセンス不明) には当たらない。
- 推移的な依存 (lazy_static、log、smallvec、bytemuck、num-complex、num-traits、regex-lite など) は `MIT OR Apache-2.0` 系で、`deny.toml` の既存の `allow` で足りる。 `cargo deny check licenses` が報告した、許可済みのライセンスにないものは、symphonia の上の 8 クレートの `MPL-2.0` だけだった。 そのため `MPL-2.0` を、`deny.toml` の例外 (`[[licenses.exceptions]]`) で上の 8 クレートにだけ許可する。
- 許可を `allow` 全体ではなく例外のクレートに限るのは、あとから推移的に入るクレートが、ADR なしにこのライセンスで `cargo deny check licenses` を通らないようにするためである ([「個別に判断」区分のライセンスをクレートごとに許可する](../superpowers/specs/2026-12-12-license-exceptions-design.md))。
- 配布形態: アプリは MIT のオープンソースとして、ソースを公開リポジトリで、ビルドしたバイナリをインストーラー (MSI) とポータブル ZIP で配布する (`docs/tech-stack.md` の `## 配布`)。 symphonia は静的リンクで実行ファイルに入る。
- MPL-2.0 が課す義務と、その果たし方。 MPL-2.0 はファイル単位のコピーレフトで、MPL-2.0 のファイルを変更して配布するときにそのファイルのソースの開示を求める。 アプリ全体には及ばない (MIT のまま配布できる)。
  - symphonia を改変せず、crates.io の配布物のまま使う (`Cargo.lock` が 0.6.1 に固定する)。 改変したファイルがないため、ソースの開示の義務は「入手先を示す」ことで果たせる。
  - インストーラーと配布 ZIP の THIRD-PARTY-NOTICES に、symphonia の 8 クレートについて、ソースの入手先 (https://github.com/pdeljanov/Symphonia と crates.io の 0.6.1 の配布物) と、MPL-2.0 のライセンス文書 (https://www.mozilla.org/MPL/2.0/ の全文) を含める。 バイナリの配布に MPL-2.0 の通知 (3.2 項: ソースの入手方法を知らせる) を満たすためである。
  - symphonia のソースを改変する必要が生じた場合は、その改変したファイルを MPL-2.0 のまま公開し、本 ADR を更新する。
- THIRD-PARTY-NOTICES の作成は別の作業 (配布の準備) で行う。 本 ADR は、その内容に上の項目が必要なことを記録する。

### 処理速度と音質

- デコードの出力は 32-bit float で、整数 PCM は 2^(n-1) で割る (FLAC の 16 bit は 2^15 で割り、X1 で 0.999969482421875 がビット単位で一致することを確かめた)。 リサンプルや丸めを加えない。 ロスレス (FLAC) は元と同じ値になり、非可逆 (MP3、Vorbis) は元の符号化の結果をそのままデコードする。
- 処理速度は、1 秒の音源を使う X1〜X4 の 4 件が、ffmpeg の変換を含めてデバッグビルドで合計 0.4 秒で終わる程度である。 10 分程度の音源での計測は後の feature で行う。 読み込みはバックグラウンドのジョブで行い、UI スレッドを止めない。

### 既存ライブラリとの競合

- 競合する音声デコードのライブラリはない。 WAV は自前のパーサーで読み、symphonia の WAV (`wav` feature) は使わない (WAV の受け付ける形式を `docs/superpowers/specs/2026-12-09-f003-audio-load-timeline.md` が詳しく定めているため)。 `Cargo.lock` に追加されるのは、symphonia の 8 クレートと、lazy_static、log、smallvec、bytemuck、num-complex、num-traits、regex-lite などの小さなクレートである。
- 将来の再生側 (cpal) とは独立で、サンプルレートの変換は別のライブラリ (rubato) が担う。

### 未成熟・実験的な場合のリスクと撤退方法

- 0.6 は 2026 年の公開で、0.x の間は API が変わる。 vox-io の中の 1 ファイル (`crates/vox-io/src/symphonia_decoder.rs`) だけが symphonia に触れ、公開する型 (`Decoder`、`DecodeSink`、`DecodeError`) には symphonia の型が出ない。 撤退する場合は、このファイルを別のデコーダー (フォーマットごとの個別のクレートなど) に置き換える。
- 既知の挙動: FLAC、Ogg、MP3 のコンテナの読み取りは、壊れたデータの区間を内部で読み飛ばして先へ進むことがある (デコーダーまでエラーが届かない)。 その場合、`DecodeError::Corrupt` にならず、フレーム数が少ないまま読み込みが成功する。 `Track::num_frames` と読み取ったフレーム数の照合による検出は、LAME/Xing タグのない MP3 で推定値になり誤検出するため、本 feature では採らない。

## 決定

- FLAC・MP3・OGG Vorbis のデコードに symphonia 0.6.1 を使う。 版の指定は `0.6.1`、feature は `flac`、`mp3`、`vorbis`、`ogg`、`id3v1`、`id3v2` とし、`default-features = false` にする。
- 形式は内容で判定し (`Hint` に拡張子を与えない)、`AudioDecoderOptions` の `gapless` を有効にして MP3 の遅延とパディングを除く。
- `MPL-2.0` を、`deny.toml` の例外で symphonia の 8 クレートにだけ許可する。 symphonia は改変せずに使い、THIRD-PARTY-NOTICES にソースの入手先と MPL-2.0 の文書を含める。
