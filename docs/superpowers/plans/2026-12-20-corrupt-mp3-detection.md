# 総フレーム数のヘッダーがある壊れた MP3 の検出 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 総フレーム数を持つヘッダー (Xing/Info、VBRI) のある MP3 で、symphonia が黙って短く読み込むもの (末尾の切れ、途中のフレームの欠落) を、vox-io のデコーダーで `DecodeError::Corrupt` にする。

**Architecture:** 新しいモジュール `crates/vox-io/src/mp3_header.rs` に、symphonia の MP3 のデマルチプレクサーが最初のフレームとして読むフレームを元ファイルから見つけ、総フレーム数を持つタグがあるかを「ある / ない / 判定できない」の 3 つで返す処理と、食い違いの確かめ (`### 判定の対象` の式) を置く。 この判定は #190 (f093) もそのまま使う (同じ役目の処理を 2 つ作らない)。 `symphonia_decoder.rs` は、probe の結果が MP3 のときだけ、`format` を手放して判定し (Ogg の走査と同じ形)、読み位置を戻して probe をやり直す。 判定が「ある」で食い違いがなければ、デコードした長さ (gapless のトリムの後) を数え、パケットを返し終えた時点で `Track::num_frames − 読み込まれた長さ > 1152` なら `Corrupt` を返す。 合成 MP3 の組み立ては、vox-io のテスト用モジュール `test_mp3.rs` (`test_flac.rs`・`test_ogg.rs` と同じ置き方) に置く。

**Tech Stack:** Rust (vox-io)、symphonia 0.6.1 (既存)。 新しい依存なし。

**Spec:** `docs/superpowers/specs/2026-12-19-f092-corrupt-mp3-detection.md` (feature doc)、`docs/superpowers/specs/2026-12-19-corrupt-mp3-detection-design.md` (design doc)、判定の 3 つの結果の定義は `docs/superpowers/specs/2026-12-19-mp3-without-header-length-design.md` の `### ヘッダーの判定の共有`。 Issue #189。

## Global Constraints

- 変更するのは vox-io の symphonia で読む経路 (`symphonia_decoder.rs` と新しいモジュール) だけ。 `wav.rs`・`error.rs`・`load.rs`・vox-core・vox-app は変更しない。 `LoadError`・`DecodeError` の列挙子と vox-app のエラーの文を変えない (N1)
- コンテナが MP3 (`FORMAT_ID_MP3`) のときだけ判定と比較をする。 FLAC の判定と Ogg の走査 (f011) は変えず、MP3 の判定をほかの形式にかけない
- 判定の条件は symphonia 0.6.1 と同じ (feature doc の `### 判定の対象`・`### symphonia の挙動の確認`)。 `Track::num_frames` が `Some` かどうかでは判定しない
- 判定の結果: ある = タグ全体を最初のフレームの中で読み切れ、総フレーム数がある。 ない = タグがない、総フレーム数の印のない Xing/Info、タグの欄がフレームに収まらない。 判定できない = 最初のフレームそのものを元ファイルから見つけられない・読めない
- 長さを比べるのは「ある」で、食い違いの確かめが通るときだけ。 食い違いの式: Xing/Info は「タグのフレーム数 × 1 フレームのサンプル数 − `Track::delay` (`None` なら 0) − `Track::padding` (`None` なら 0)」(0 で止める) が `Track::num_frames` と一致、VBRI は「タグのフレーム数 × 1 フレームのサンプル数」が一致。 1 フレームのサンプル数は MPEG-1 Layer III で 1152、MPEG-2/2.5 で 576
- 読み込まれた長さ = gapless のトリムの後にデコーダーが出したサンプル数 ÷ チャンネル数 の合計 (パケットの `dur` の合計は使わない)。 差 = `Track::num_frames` − 読み込まれた長さ。 差 > 1152 なら `Corrupt`、差 ≤ 1152 (0 と負を含む) なら壊れていない。 1152 は MPEG のバージョンによらず固定
- 比較はパケットを返し終えた (`next_packet` が `Ok(None)`) 時点で行う
- 判定のための元ファイルの読み取りのエラーは `DecodeError::Io`。 最初のフレームを読み切る前にファイルの終わりに達したら「判定できない」(比べずに読み込む)
- 失敗した場合の後始末と進捗の扱いは変えない (f003 のデコードの途中のエラーと同じ)
- M の各テストは、テストのコードで組み立てた MP3 のバイト列を使い、`#[ignore]` なしで ffmpeg なしの `cargo test` で走る。 X6・X7 は `crates/vox-io/tests/ffmpeg_inputs.rs` に `#[ignore = "ffmpeg が必要"]` で足す
- リポジトリに音声ファイル (`*.wav`、`*.flac`、`*.mp3`、`*.ogg`) を加えない。 依存に MP3 のエンコーダーを加えない (N2)。 新しい依存を加えない
- エラーは種類で確かめる (文は確かめない)

## Review Focus

1. **symphonia と違うフレームを最初のフレームに選ぶ**: 先頭の ID3v2 の後ろに余分なバイトや偽の同期 (0xFF 0xE?) があるとき、vox-io が symphonia と違うフレームを選ぶと、タグの有無を誤る。 選び方は symphonia の `read_mpeg_frame_strict` (次のフレームのヘッダーが似ていることを確かめる) と同じにし、迷う場合は食い違いの確かめで比べない側に倒れる。 Task 1 の H7 (ID3v2 の後ろの余分なバイトと偽の同期) で確かめる
2. **探す範囲が際限なく広がる**: MP3 と判定されたファイルで最初のフレームが見つからないまま、ファイル全体を読む。 探す範囲は symphonia の probe が MP3 の印を探す範囲と同じ上限にし、超えたら「判定できない」(H8)
3. **キャンセルが効かない** (取り下げ。 f025 の C9 に合わせて呼ばない。 `docs/thoughts/2026-12-20-f092-first-frame-header-check.md` の決めること 4): 判定の読み取りの前ごとに `sink.check_cancel` を呼ぶ (f011 の走査と同じ)。 Task 2 の M11 で確かめる
4. **長いチェインの ID3v2 や footer 付きの ID3v2**: ID3v2 のヘッダーの footer の印 (flags の 0x10) があれば 10 バイト足す。 続けて ID3v2 があれば続けて読み飛ばす (symphonia の probe と同じ) (H6)
5. **判定のための読み取りの後に読み位置を戻し忘れる**: 判定の後は `start` に戻して probe をやり直す (Ogg の経路と同じ)。 ID3v2 のある正常なファイルが今と同じ長さで読めることで確かめる (M6)

---

### Task 1: 合成 MP3 の組み立てと、最初のフレームの総フレーム数のヘッダーの判定

**Files:**
- Create: `crates/vox-io/src/mp3_header.rs` (判定)
- Create: `crates/vox-io/src/test_mp3.rs` (`#[cfg(test)]`。 合成 MP3 の組み立て)
- Create: `crates/vox-io/src/mp3_header_tests.rs` (`#[cfg(test)]`)
- Modify: `crates/vox-io/src/lib.rs` (モジュールの宣言)

**Interfaces:**
- Produces (Task 2 と #190 が使う):
  - `pub(crate) enum FrameCountHeader { Present(HeaderFrames), Absent, Undeterminable }`
  - `pub(crate) struct HeaderFrames { pub kind: HeaderKind, pub frames: u32, pub samples_per_frame: u32 }`、`pub(crate) enum HeaderKind { Xing, Info, Vbri }`
  - `impl HeaderFrames { pub(crate) fn agrees_with(&self, num_frames: Option<u64>, delay: Option<u32>, padding: Option<u32>) -> bool }` (Global Constraints の食い違いの式。 `num_frames` が `None` なら偽)
  - `pub(crate) fn read_frame_count_header(src: &mut dyn ReadSeek, start: u64, check_cancel: &mut dyn FnMut() -> Result<(), SinkError>) -> Result<FrameCountHeader, DecodeError>` (`start` から読む。 読み取りのエラーは `DecodeError::Io`、キャンセルは `DecodeError::Sink`。 読み位置は戻さない (呼び出し側が戻す))
  - `test_mp3.rs`: 合成 MP3 の組み立て (例 `Mp3Spec` と `build_mp3(&Mp3Spec) -> BuiltMp3`。 `BuiltMp3` はバイト列と各フレームのバイトの範囲を持ち、フレームを除いたもの・途中で切ったものを作れる)

- [ ] **Step 1: symphonia のソースを読む**: `~/.cargo/registry/src/*/symphonia-bundle-mp3-0.6.1/src/demuxer.rs` (50-79、414-480、584-640、683-733、761-1046 行)、`header.rs`、`common.rs` と、`symphonia-core-0.6.1/src/formats/probe.rs` (429-467 行。 ID3v2 の読み飛ばしと、MP3 の印を探す範囲の上限) を読み、判定の条件と最初のフレームの選び方を写す。 写した行番号を報告に書く
- [ ] **Step 2: 合成 MP3 の組み立てを書く** (`test_mp3.rs`): フレームはサイド情報と本体をすべて 0 にした無音のフレーム。 既定は MPEG-1 Layer III、44100 Hz、128 kbps、モノラル、CRC なし、パディングなし (フレームの長さ 417 バイト)。 MPEG-2 は 22050 Hz、64 kbps、モノラル (208 バイト、1 フレーム 576 サンプル)。 タグのフレーム (最初のフレーム) は、Info・Xing (サイド情報の直後。 flags と、総フレーム数の印のあるときはフレーム数)、VBRI (ヘッダーの 32 バイト後。 版 1、フレーム数)、LAME 拡張 (エンコーダー名 `LAME3.100`、遅延とパディングの 12 bit ずつの trim の欄、タグの CRC は 0) を選べる。 タグのフレーム数は、タグのフレームを含めない音声のフレームの数。 先頭に ID3v2 の形のバイト列 (`ID3` 3 4 0 0 + syncsafe の大きさ + 0 で埋めた本体) を置ける
- [ ] **Step 3: 失敗するテストを書く** (`mp3_header_tests.rs`。 期待値は literal)
  - H1 `info_tag_with_frame_count_is_present`: Info・フレーム数 10 → `Present { kind: Info, frames: 10, samples_per_frame: 1152 }`
  - H2 `xing_and_vbri_tags_are_present`: Xing (10) → `Present { Xing, 10, 1152 }`、VBRI (10) → `Present { Vbri, 10, 1152 }`
  - H3 `mpeg2_info_tag_has_576_samples_per_frame`: MPEG-2 の Info (10) → `Present { Info, 10, 576 }`
  - H4 `no_tag_or_no_frame_count_flag_is_absent`: タグのフレームのないもの、総フレーム数の印のない Info、版が 1 でない VBRI → `Absent`
  - H5 `tag_fields_overflowing_the_frame_are_absent`: 短いフレーム (MPEG-1 Layer III、48000 Hz、32 kbps、モノラル: 96 バイト) の Xing で、flags に総フレーム数・バイト数・TOC の印を立てたもの (欄の終わりが 4 + 17 + 4 + 4 + 4 + 4 + 100 = 137 バイトでフレームに収まらない) → `Absent`。 同じフレームで総フレーム数の印だけのもの (欄の終わり 33 バイト) → `Present`
  - H6 `id3v2_tags_are_skipped`: ID3v2 (footer の印なし、footer の印あり、2 つ続くもの) の後ろの Info → `Present`
  - H7 `the_first_frame_is_chosen_as_symphonia_does`: ID3v2 の後ろに、有効なヘッダーと別のフレーム数 (99) の Info を持つ偽のフレームを 1 つ置き、その直後には似ている次のヘッダーを置かない (0 のバイトを数バイト挟む)。 その後ろに本物の Info (20) のフレームと音声のフレームが続く → `Present { Info, 20, 1152 }` (次のヘッダーを確かめない実装は 99 を返して落ちる)。 加えて、同じバイト列を symphonia で開いたときの `Track::num_frames` が `agrees_with` を通る (symphonia も本物を選ぶことの確かめ。 通らなければ止めて報告する)
  - H8 `undeterminable_when_the_first_frame_cannot_be_read`: 最初のフレームの途中で終わるもの、同期のないバイト列 (探す範囲の上限を超える 0 の並び) → `Undeterminable`
  - H9 `agrees_with_follows_the_track_values`: Info (10、1152) は `agrees_with(Some(11520 − 529 − 7), Some(529), Some(7))` が真、`Some(11520)` と `None` が偽。 VBRI (10、1152) は `agrees_with(Some(11520), Some(529), Some(7))` が真 (遅延とパディングを引かない)。 0 で止めること (`frames` 0、遅延 529 で `Some(0)` が真)
  - H10 `io_errors_and_cancel_are_reported`: 読み取りのエラーは `DecodeError::Io`、`check_cancel` が `Err` を返すと `DecodeError::Sink(SinkError::Cancelled)`
- [ ] **Step 4: 失敗を確かめる**: `cargo test -p vox-io mp3_header` が、モジュールがないためにコンパイルで失敗する
- [ ] **Step 5: 実装する** (`mp3_header.rs`): `start` から ID3v2 を読み飛ばし、Step 1 で写した symphonia の選び方 (同期の探し方、ヘッダーの有効性、次のフレームのヘッダーの似ている確かめ) で最初のフレームを見つけ、フレーム全体を読み、Xing/Info・VBRI の条件 (feature doc の `### 判定の対象`) で 3 つの結果を返す。 読み取りの前ごとに `check_cancel` を呼ぶ。 探す範囲は Step 1 で確かめた symphonia の probe の上限
- [ ] **Step 6: 通ることを確かめる**: `cargo test -p vox-io mp3_header` が成功、`cargo clippy --workspace --all-targets -- -D warnings` が警告 0
- [ ] **Step 7: コミット**: `feat: MP3 の最初のフレームの総フレーム数のヘッダーを判定する`

---

### Task 2: デコードで長さを比べて壊れた MP3 を断る

**Files:**
- Modify: `crates/vox-io/src/symphonia_decoder.rs`
- Create: `crates/vox-io/src/mp3_corrupt_tests.rs` (`#[cfg(test)]`。 M1〜M8、M10、M11)
- Modify: `crates/vox-io/src/lib.rs` (テストのモジュールの宣言)
- Modify: `crates/vox-io/tests/ffmpeg_inputs.rs` (X6・X7)

**Interfaces:**
- Consumes: Task 1 の `read_frame_count_header`、`FrameCountHeader`、`HeaderFrames::agrees_with`、`test_mp3.rs`

- [ ] **Step 1: 失敗するテストを書く** (`mp3_corrupt_tests.rs`。 `flac_ogg_tests.rs` の `load`・`decode_failed` などの補助と同じ形で、既定のデコーダー (`DefaultDecoder`) と読み込みの入口の両方を使う。 期待値は literal)。 フレームの数は 20 (音声のフレーム。 タグのフレームを含めない) を既定とする
  - M1 `m1_intact_info_mp3_reads_the_header_length`: Info (20) → 読める。 長さ 23040、サンプルレート 44100、チャンネル数 1
  - M2 `m2_missing_frames_beyond_one_frame_are_corrupt`: 末尾の 2 フレームを除いたもの、途中 (5・6 番目) の 2 フレームを除いたもの (どちらも差 2304) → 既定のデコーダーで `DecodeError::Corrupt`、読み込みで `LoadError::DecodeFailed`、`pcm\` に `.pcm` と `.pcm.tmp` で終わるファイルが残らない
  - M3 `m3_the_boundary_is_1152_samples`: 遅延・パディングなしの Info (20) から最後の 1 フレームを除いたもの (差 1152) と、最後のフレームの途中 (200 バイト目) で切ったもの (差 1152) → 読める。 LAME 拡張 (遅延の欄 0 → 遅延 529、パディングの欄 1680 → パディング 1151) の Info (20) から最後の 2 フレームを除いたもの (差 2 × 1152 − 1151 = 1153) → `Corrupt`
  - M4 `m4_lame_delay_and_padding_are_trimmed_before_comparing`: LAME 拡張 (遅延 529、パディングの欄 829 → パディング 300) の Info (20) → 読める。 長さ 20 × 1152 − 529 − 300 = 22211。 最後のフレームを除いたもの (差 1152 − 300 = 852) → 読める
  - M5 `m5_xing_and_vbri_are_checked_too`: Xing (20)、VBRI (20) → 読める。 それぞれ末尾の 2 フレームを除いたもの → `Corrupt`
  - M6 `m6_a_leading_id3v2_tag_does_not_hide_the_header`: M1 の前に ID3v2 の形のバイト列 (本体 100 バイト) → 読める (長さ 23040)。 末尾の 2 フレームを除いたもの → `Corrupt`
  - M7 `m7_files_without_a_frame_count_header_are_not_checked`: タグのフレームのないもの (音声のフレーム 20)、総フレーム数の印のない Info (20) → 読める。 それぞれ末尾の 2 フレームを除いたものも読める。 さらに、symphonia の見積もり (`demuxer.rs` 683-733 行: 最初の 17 フレームの平均の長さでファイルの残りの長さを割る) が実際の長さより 1152 を超えて大きくなる素材として、それぞれの末尾にフレームでない 0 のバイトを 4 × 417 バイト付けたものを作る。 テストの中で前提として、symphonia を直接開いたときの `Track::num_frames` が `Some(24 × 1152)` (タグのないもの。 印のない Info は Step 2 で実際の値を確かめて literal にする) で、読み込まれた長さ 23040 との差が 1152 を超えることを assert し、そのうえで読めることを確かめる (`Track::num_frames` が `Some` なら比べる誤った実装で落ちる)
  - M8 `m8_same_length_damage_is_not_detected`: M1 の 10 番目のフレームのサイド情報より後のバイトを変えたもの → 読める。 長さ 23040
  - M10 `m10_mpeg2_uses_the_same_1152_threshold`: MPEG-2 の Info (20、1 フレーム 576) → 読める (長さ 11520)。 末尾の 2 フレームを除いたもの (差 1152) → 読める。 末尾の 3 フレームを除いたもの (差 1728) → `Corrupt`
  - M11 (取り下げ。 判断記録の決めること 4。 実装では「判定は `check_cancel` を呼ばない」を確かめるテストに替えた) `m11_cancel_during_the_header_check_is_cancelled`: 判定の読み取りでキャンセルが要求されると `DecodeError::Sink(SinkError::Cancelled)` (f011 の走査のキャンセルのテストと同じ形)
  - 上の値 (遅延・パディング・長さ) は、Step 2 の RED の実行で symphonia の実際の値と合うことを確かめる。 合わなければ止めて、合わない値と symphonia のソースの根拠を報告する (期待値を実装の出力に合わせて変えない)
  - E1 `expected_length_compares_only_agreeing_present_headers` (純粋な関数の単体テスト): `expected_length(&FrameCountHeader, num_frames, delay, padding) -> Option<u64>` が、食い違わない `Present` で `Some(num_frames の値)`、食い違う `Present` (Info (20) に `num_frames` `Some(24 × 1152)`) で `None`、`Absent` と `Undeterminable` で `None` を返す
- [ ] **Step 2: RED を確かめる**: `cargo test -p vox-io m` の結果を記録する。 実装の前に失敗するのは M2、M3 の 1153 の側、M5・M6 の壊れた側、M10 の 3 フレームの側 (`Corrupt` にならない) と E1 (関数がない)。 実装の前から成功するもの (M1、M3 の 1152 の側、M4、M5・M6 の正常な側、M7、M8、M10 の正常な側と 2 フレームの側) は、成功したことを記録する。 Step 4 の後に次の変異でそれぞれ落ちることを確かめる: 「差の判定を `> 0` にする」(M3・M4 の正常な側)、「食い違いの確かめを飛ばす」(E1)、「`Absent` でも `Track::num_frames` と比べる」(M7 の 0 を付けた素材)
- [ ] **Step 3: 実装する** (`symphonia_decoder.rs`):
  - probe の結果が MP3 のときは、`format` を手放し、`read_frame_count_header(src, start, &mut || sink.check_cancel())` で判定し、`start` に戻して probe をやり直す (Ogg の経路と同じ形)
  - 比べるかとヘッダーの長さを、純粋な関数 `pub(crate) fn expected_length(header: &FrameCountHeader, num_frames: Option<u64>, delay: Option<u32>, padding: Option<u32>) -> Option<u64>` (`mp3_header.rs`) で決め、`decode_symphonia` からはこれだけを呼ぶ。 `Some` (判定が `Present(h)` で `h.agrees_with(..)` が真) のときだけ、FLAC の `FlacCheck` と同じ数え方 (gapless のトリムの後のサンプル数 ÷ チャンネル数) で読み込まれた長さを数え、パケットを返し終えたら `num_frames − 長さ > 1152` で `Corrupt` を返す。 数え方は `FlacCheck::add_decoded` と共通にしてよい
  - `Absent`・`Undeterminable`・食い違う `Present` は比べない
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-io` がすべて成功する (f003・f011 の既存のテストを含む。 M9)。 Step 2 の変異を確かめる
- [ ] **Step 5: X6・X7 を足す** (`ffmpeg_inputs.rs`、`#[ignore = "ffmpeg が必要"]`): 既存の `ffmpeg_convert` で、2 秒の正弦波の WAV から次を作る
  - CBR: `-c:a libmp3lame -b:a 128k` (Info のタグあり)
  - VBR: `-c:a libmp3lame -q:a 4` (Xing のタグあり)
  - ID3v2 の有無: `-id3v2_version 3` (あり) と `-id3v2_version 0 -write_id3v1 0` (なし)
  - タグなし: `-write_xing 0`
  - X6: これらがすべて読める (`Corrupt` にならない)
  - X7: Xing/Info のタグのあるもの (CBR・VBR) の末尾を、少なくとも 3 フレーム分 (CBR は 3 × 418 バイト、VBR は 1 フレームの長さの最大 1441 バイトの 3 倍 = 4323 バイト) 切ったものの読み込みが `LoadError::DecodeFailed`。 タグなしのものを同じだけ切ったものは読める。 ffmpeg が ID3v1 を末尾に書いていないことを確かめる (書いていれば切る前に除く)
  - ffmpeg を PATH に置いた環境で `cargo test -p vox-io --test ffmpeg_inputs -- --ignored` が成功する。 ffmpeg がない環境では、走らせられなかったと報告する (成功と書かない)
- [ ] **Step 6: 確かめる**: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が成功する。 `git diff` に `error.rs`・`load.rs`・`wav.rs`・vox-app の変更がないこと、`Cargo.toml` の変更がないこと、音声ファイルを加えていないこと (N1・N2)
- [ ] **Step 7: コミット**: `fix: 総フレーム数のヘッダーがある MP3 の欠けを読み込みで検出する`

---

### オーケストレーターが行うこと (N3)

- `docs/thoughts/2026-12-19-issue-32-corrupt-mp3.md` に、feature doc の `### 既知の制限` の 4 つ (検出しない 3 つと、ヘッダーの総フレーム数が実際より多い MP3 が「デコードできない」になること) を追記する。 既存の記述は消さない。 PR を作る前にコミットする
