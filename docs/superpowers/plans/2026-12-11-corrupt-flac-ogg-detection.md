# 壊れた FLAC・Ogg Vorbis の検出 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** symphonia 0.6.1 が黙って読み飛ばす FLAC・Ogg の壊れた断片を vox-io で検出し、`DecodeError::Corrupt` (読み込みでは `DecodeFailed`) にする。

**Architecture:** FLAC は `symphonia_decoder.rs` のデコードの繰り返しで、パケットの時刻の連続性と総フレーム数を確かめる。 Ogg は新しいモジュール `ogg_scan.rs` がファイル全体のページを走査して判定し、`symphonia_decoder.rs` が probe の結果 (Ogg と判定、または probe の失敗) に応じてその判定を使う。 エラーの種類と文は変えない。

**Tech Stack:** Rust、symphonia 0.6.1 (`symphonia::core::checksum::Crc32`)、`cargo test`。

**Spec:** `docs/superpowers/specs/2026-12-10-f011-corrupt-flac-ogg-detection.md` (feature doc)、`docs/superpowers/specs/2026-12-10-corrupt-flac-ogg-detection-design.md` (design doc)、Issue #21。

## Global Constraints

- 変更してよいのは `crates/vox-io/src/symphonia_decoder.rs`、新しい `crates/vox-io/src/ogg_scan.rs`、`crates/vox-io/src/lib.rs` (モジュールの宣言だけ)、テストのファイル (下の各タスク)。 `wav.rs`、`error.rs`、`load.rs`、vox-core、vox-app は変更しない (feature doc `### 検出の流れ`、N2)
- `DecodeError`・`LoadError` の列挙子とユーザー向けの文を増やさず、変えない (合意要件 5)
- 依存を追加しない。 CRC-32 は symphonia の `symphonia::core::checksum::Crc32` を使う (symphonia-core 0.6.1 `src/checksum/crc32.rs` 543-562)
- テストの音源はテストの中で合成する。 リポジトリに `*.wav`・`*.flac`・`*.mp3`・`*.ogg` を追加しない。 F・O・W の各テストには `#[ignore]` を付けない (合意要件 8、N3)
- テストの期待値は literal で書き、本番コード (`#[cfg(test)]` のモジュールと `tests/` 配下を除く vox-io のコード) の関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- 走査はファイル全体をヒープに持たない。 一度に持つのは 1 ページ (最大 27 + 255 + 255 × 255 = 65307 バイト) と、始まりを探すための固定長のバッファまで
- 走査は進捗に数えず、キャンセルも確かめない (feature doc `### 検出の流れ`)
- コミットメッセージは `<種別>: <日本語の要約>` (CLAUDE.md)

## `## 実装計画で決めること` への答え

| 項目 | 決めたこと |
| --- | --- |
| 検出のコードの置き場所と形 | Ogg の走査は新しいモジュール `ogg_scan.rs` の `scan_ogg_pages` (Task 1)。 FLAC の判定は `symphonia_decoder.rs` の中の小さな型 `FlacCheck` (Task 2)。 走査の判定の使い方は `symphonia_decoder.rs` の `decode_symphonia` (Task 3) |
| CRC-32 | `symphonia::core::checksum::Crc32::new(0)` に CRC 欄を 0 にしたページを与え、`crc()` で得る |
| バッファ | ページごとに読む。 ヘッダー 27 バイト、segment table、本体を、使い回す `Vec<u8>` (最大 65307 バイト) に読む。 ファイル全体は持たない |
| probe が Ogg 以外のファイル | 走査しない。 `decode_symphonia` はまず probe し、(a) コンテナが `FORMAT_ID_OGG` なら、format の reader を捨てて (元の入力の借用を返させて) 走査し、壊れていれば `Corrupt`、壊れていなければ先頭に戻して probe をやり直し、以降は今までどおり進む (b) probe が失敗したら、まず `map_probe_error` で今のエラーを決め、それが `Io` でなければ先頭に戻して走査し、壊れていれば `Corrupt`、壊れていなければ `map_probe_error` の結果を返す (c) それ以外 (FLAC、MP3) は走査しない |
| `OggS` の候補の探し方 | 固定長 (例: 64 KiB) のバッファで読み、`OggS` の位置を探す。 候補の位置で完全なページを読めなければ、候補 + 1 の位置から探し直す。 1 バイトずつ位置を進めた結果と同じになる |
| キャンセル | 走査の途中では確かめない |
| 合成 FLAC | Task 2 の `test_flac.rs` の仕様のとおり |
| 合成 Ogg | Task 1 の `test_ogg.rs` の仕様のとおり |
| 壊す 1 バイトの位置 | フレームのサブフレームのサンプルの部分 (フレームの始まり + ヘッダーの長さ + 1 (サブフレームのヘッダー) + 4) の 1 バイトを XOR 0x01 する。 同期コードとヘッダーを壊さないため、そのフレームは CRC-16 の不一致として捨てられる |
| RED の示し方 | 実装の前から成功しうる項目 (F4・F5・F6 の多い側、F7 (a)(b)(c)(e)(f)、O の壊れていない側、W2、W5) は、実装の前に実行して成功したことを完了報告に貼る。 実装の前に失敗する項目 (F2、F3、F6 の少ない側、F7 (d)、W1、W4 と、Task 1 の全テスト (モジュールがないためコンパイルエラー)) は失敗の出力を貼る |
| 判断記録への追記の文面 | Task 4 のとおり (オーケストレーターが書く) |
| 確かめる手段と置き場所 | すべて `cargo test`。 Task 1 は `crates/vox-io/src/ogg_scan_tests.rs`、Task 2 と Task 3 は `crates/vox-io/src/flac_ogg_tests.rs` と `crates/vox-io/src/load_tests.rs`、N5 は `crates/vox-io/tests/ffmpeg_inputs.rs` (`#[ignore]`)。 N1〜N4 は手順 4 の検査とオーケストレーターの確認で確かめる |

## Review Focus

1. probe が Ogg と判定した後に probe をやり直す経路: 通常のテストで probe が成功する Ogg を作れないと、この経路は ffmpeg のテスト (`#[ignore]`) でしか通らない。 Task 3 に、合成の Ogg FLAC (symphonia の Ogg の FLAC mapper が認識するもの) の正常なものが `Unsupported`、sequence を飛ばしたものが `Corrupt` になるテストを置く
2. segment の数が 0 のページ (本体 0 バイト) と、255 の segment を持つ大きなページ: 正常なページとして扱う。 Task 1 のテスト `o1_zero_segments_and_large_pages_are_intact`
3. ページの本体の中に `OggS` のバイト列がある: 走査の始まりより後はページの長さで次へ進むため、壊れていない。 Task 1 のテスト `o1_oggs_inside_a_body_is_intact`
4. 先頭に `OggS` で始まるが CRC の合わない断片が複数ある: 1 バイトずつ進めて最初の完全なページを見つける。 Task 1 の O12 のテストで、壊れた候補を 2 つ置く
5. 大きなファイルでヒープを使い切らない: 走査が 1 ページずつ読むこと。 テストでは確かめず、コードレビューで確かめる

---

### Task 1: Ogg のページの走査 (`ogg_scan.rs`)

**Files:**
- Create: `crates/vox-io/src/ogg_scan.rs`
- Create: `crates/vox-io/src/test_ogg.rs` (`#[cfg(test)]`。 合成ページの組み立て)
- Create: `crates/vox-io/src/ogg_scan_tests.rs` (`#[cfg(test)]`)
- Modify: `crates/vox-io/src/lib.rs` (3 つのモジュールの宣言。 テストのモジュールは `#[cfg(test)]`)

**Interfaces:**
- Produces:
  - `pub(crate) enum OggVerdict { Intact, Corrupt }` (`Debug, Clone, Copy, PartialEq, Eq`)
  - `pub(crate) fn scan_ogg_pages(src: &mut dyn ReadSeek) -> std::io::Result<OggVerdict>`: 入力の先頭 (位置 0) から走査する。 読み位置は戻さない (呼び出し側が戻す)。 `Interrupted` は読み直し、それ以外の読み取りのエラーは `Err` で返す。 読み取りが 0 バイトを返したらファイルの終わりとする。 完全なページが 1 つもなければ `Intact`
  - `test_ogg.rs`: `pub(crate) fn ogg_page(header_type: u8, serial: u32, sequence: u32, granule: u64, segments: &[u8], body: &[u8]) -> Vec<u8>` (CRC 欄を正しく埋める。 CRC は symphonia の `Crc32` で計算する)、`pub(crate) fn ogg_page_with_body(header_type: u8, serial: u32, sequence: u32, body: &[u8]) -> Vec<u8>` (本体の長さから segment table を作る。 255 ごとに区切り、最後は 255 未満。 granule は 0)、`pub(crate) const BOS: u8 = 0x02`、`EOS: u8 = 0x04`、`pub(crate) fn stream(serial: u32, pages: usize) -> Vec<Vec<u8>>` (最初が BOS、最後が EOS、sequence は 0 から 1 ずつ、本体は `b"vox-test"` + ページ番号の 1 バイト)
- 判定の規則は feature doc の `### Ogg のページの形式` と `### Ogg の判定` のとおり

- [ ] **Step 1: 失敗するテストを書く** (`ogg_scan_tests.rs`。 入力は `Cursor<Vec<u8>>`。 期待値は `OggVerdict::Intact` / `OggVerdict::Corrupt` の literal)
  - `o1_single_stream_is_intact`: `stream(1, 3)` を連結 → `Intact`。 BOS のページの sequence を 5 にして以降を 6、7 にしたもの → `Intact`
  - `o1_zero_segments_and_large_pages_are_intact`: 途中に segment 数 0 のページ、本体 255 × 255 バイト (segment 255 個がすべて 255) のページを含む 1 つの serial → `Intact`
  - `o1_oggs_inside_a_body_is_intact`: 途中のページの本体が `b"xxOggS\0\0yy"` → `Intact`
  - `o2_crc`: 1 つのページの本体の 1 バイトを XOR 0x01 (CRC 欄はそのまま) → `Corrupt`。 CRC 欄の 1 バイトだけ XOR 0x01 → `Corrupt`。 本体を変えて `ogg_page` で組み立て直したもの → `Intact`
  - `o3_sequence`: 2 つ目のページの次の sequence が n + 2、n、n − 1 → それぞれ `Corrupt`。 n + 1 → `Intact`
  - `o4_bos`: serial の最初のページの header type を 0 にしたもの → `Corrupt`。 2 つ目のページ (EOS より前) に BOS を立てたもの → `Corrupt`
  - `o5_truncated`: `stream(1, 3)` の最後のページの (a) ヘッダーの途中 (ページの始まり + 10 バイト) (b) segment table の途中 (始まり + 27 バイト、segment が 1 個以上あるページで table を 0 バイトだけ残す) (c) 本体の途中 (ページの終わり − 1 バイト) で切ったもの → `Corrupt`。 切らないもの → `Intact`
  - `o6_eos`: 最後のページの EOS を外したもの、EOS のページを丸ごと除いたもの、EOS のページの後に同じ serial の sequence + 1 のページを足したもの → `Corrupt`
  - `o7_bytes_between_pages`: 1 つ目と 2 つ目のページの間に `0x00` を 1 バイト → `Corrupt`。 2 つ目のページの version を 1 にしたもの (CRC は組み立て直す)、header type に `0x08` を立てたもの (CRC は組み立て直す) → `Corrupt`。 間のバイト 0 → `Intact`
  - `o8_chain_and_multiplex`: `stream(1, 2)` の後に `stream(2, 2)` → `Intact`。 serial 1 と 2 のページを交互に並べたもの (1 BOS、2 BOS、1、2、1 EOS、2 EOS) → `Intact`
  - `o9_one_bad_serial`: O8 の多重化で serial 2 の 2 つ目の sequence を飛ばしたもの → `Corrupt`。 serial 2 の EOS を外したもの → `Corrupt`
  - `o10_leading_bytes`: `stream(1, 3)` の前に任意のバイト 5 バイト (`[0x00, 0x11, 0x22, 0x33, 0x44]`) → `Intact`。 ID3v2 の形 (`b"ID3"`, `[0x04, 0x00, 0x00]`, サイズ `[0, 0, 0, 10]`, 0 が 10 バイト) → `Intact`
  - `o11_leading_bytes_and_missing_page`: O10 の 5 バイトの後に、`stream(1, 4)` から 2 つ目のページを除いたもの → `Corrupt`
  - `o12_broken_candidates_before_the_start`: 5 バイトの後に CRC 欄を壊したページを 2 つ置き、その次に BOS でないページ (sequence 1) から始まる列 → `Corrupt`。 同じく壊したページ 2 つの後に `stream(1, 3)` → `Intact`
  - `o13_trailing_bytes`: `stream(1, 3)` の後に ID3v1 の形 (`b"TAG"` + 0 が 125 バイト) → `Intact`。 APEv2 の形 (`b"APETAGEX"` + 0 が 24 バイト) → `Intact`。 1 バイト `0x00` → `Intact`。 `Og` の 2 バイト → `Intact`。 EOS を外した `stream(1, 3)` の後に同じ ID3v1 の形 → `Corrupt`。 `stream(1, 3)` の後に `OggS` で始まる不完全なページ (完全なページの先頭 20 バイト) → `Corrupt`
  - `w3_read_error_during_scan`: 50 バイト読んだ後に `ErrorKind::Other` を返す読み手で `stream(1, 3)` を走査 → `Err` で、`kind()` が `Other`
- [ ] **Step 2: 失敗を確かめる**: `cargo test -p vox-io ogg_scan` → コンパイルエラー (`scan_ogg_pages` がない)
- [ ] **Step 3: `scan_ogg_pages` を実装する**: 始まりは `OggS` の候補ごとに完全なページを読めるかを試し、読めなければ候補 + 1 から探す。 始まりからは serial ごとの状態 (直前の sequence、EOS を見たか) を `HashMap<u32, …>` で持ち、feature doc の 1〜5 の判定と走査の終わりの規則をかける
- [ ] **Step 4: 成功を確かめる**: `cargo test -p vox-io ogg_scan` → すべて ok
- [ ] **Step 5: コミット**: `feat: Ogg のページを走査して壊れたファイルを判定する`

### Task 2: FLAC の時刻の連続性と総フレーム数

**Files:**
- Create: `crates/vox-io/src/test_flac.rs` (`#[cfg(test)]`。 合成 FLAC の組み立て)
- Create: `crates/vox-io/src/flac_ogg_tests.rs` (`#[cfg(test)]`。 `DefaultDecoder` を通すテスト)
- Modify: `crates/vox-io/src/symphonia_decoder.rs`
- Modify: `crates/vox-io/src/load_tests.rs` (F2 の読み込みのテストを 1 つ足す)
- Modify: `crates/vox-io/src/lib.rs` (2 つのテストのモジュールの宣言)

**Interfaces:**
- Produces (`test_flac.rs`):
  - `pub(crate) struct FlacSpec { pub channels: u8, pub block_size: u16, pub frames: usize, pub total_samples_in_header: u64 }`。 サンプルレート 44100 Hz、16 bit 固定
  - `pub(crate) fn flac_sample(frame: usize, index_in_frame: usize, channel: usize) -> i16`: `((frame * block_size + index_in_frame) as i16 - 32) * 512 + channel as i16 * 64` の形で一意の値 (式は test_flac の中に置き、期待値はテストで literal に書く)
  - `pub(crate) struct BuiltFlac { pub bytes: Vec<u8>, pub frame_offsets: Vec<usize> }` (各フレームの始まりの位置)
  - `pub(crate) fn build_flac(spec: &FlacSpec, padding: &[u8]) -> BuiltFlac`: `fLaC`、STREAMINFO (最後の metadata でない限り last フラグを立てない)、`padding` が空でなければ PADDING ブロック (中身は `padding`)、フレーム列。 STREAMINFO: 最小・最大ブロック長 = `block_size`、最小・最大フレーム長 = 0 (不明)、サンプルレート 44100、チャンネル数 − 1、ビット数 − 1 = 15、総サンプル数 = `total_samples_in_header` (36 bit)、MD5 = 0。 フレーム: 同期 `0xFFF8` (固定ブロック長)、ブロック長コード `0b0110` (ヘッダーの末尾に 8 bit のブロック長 − 1)、サンプルレートコード `0b1001` (44.1 kHz)、チャンネル割り当て = チャンネル数 − 1 (独立)、ビット数コード `0b100` (16 bit)、予約 0、フレーム番号 (UTF-8 の符号化。 128 未満なので 1 バイト)、ブロック長 − 1 の 1 バイト、CRC-8 (多項式 0x07、初期値 0)。 各チャンネルのサブフレーム: ヘッダー 1 バイト `0b0_000001_0` (VERBATIM、wasted bits なし)、サンプルをビッグエンディアン 16 bit で。 フレームの終わりに CRC-16 (多項式 0x8005、初期値 0) をビッグエンディアンで。 symphonia のフレームヘッダーの確かめ (symphonia-bundle-flac 0.6.1 `src/parser.rs` 586-628) を通ること
  - `pub(crate) fn corrupt_frame(bytes: &mut [u8], built: &BuiltFlac, frame: usize)`: そのフレームの始まり + 7 (ヘッダーは 6 バイト + CRC-8 1 バイト) + 1 (サブフレームのヘッダー) + 4 の位置を XOR 0x01
- Produces (`symphonia_decoder.rs`): `FlacCheck` (非公開)。 コンテナが `FORMAT_ID_FLAC` のときだけ作る。 パケットごとに `packet.pts.get()` (i64) と `packet.dur.get()` (u64) を確かめ、先頭は 0、以降は前の `pts + dur` と一致しなければ `DecodeError::Corrupt`。 デコードしたサンプル数 ÷ チャンネル数を足し、`next_packet` が `None` を返したら `Track::num_frames` (probe の後に読んでおく) が `Some(n)` のとき合計と比べ、違えば `Corrupt`

既定の合成: `F1 = FlacSpec { channels: 1, block_size: 16, frames: 4, total_samples_in_header: 64 }`、`padding` は空。

- [ ] **Step 1: 失敗するテストを書く** (`flac_ogg_tests.rs`。 `decode_tests.rs` と同じく `DefaultDecoder` と `check_format` を呼ぶ受け手で読み、結果を `LoadError` に写す補助を使う。 エラーは種類で確かめる)
  - `f1_valid_flac_reads_all_frames`: F1 → 形式 `AudioFormat { sample_rate: 44100, channels: 1 }`、サンプル数 64、先頭 3 つ `[-0.5, -0.484375, -0.46875]` と最後 `[0.484375]` (16 bit ÷ 32768)
  - `f2_corrupt_middle_frame_is_decode_failed`: F1 のフレーム 1 を `corrupt_frame` → `DecodeFailed`
  - `f3_corrupt_first_frame_is_decode_failed`: フレーム 0 を壊す → `DecodeFailed`
  - `f4_truncated_inside_last_frame_is_decode_failed`: F1 を `frame_offsets[3] + 10` で切る → `DecodeFailed`
  - `f5_truncated_at_last_frame_boundary_is_decode_failed`: `frame_offsets[3]` で切る → `DecodeFailed`
  - `f6_header_total_off_by_one_is_decode_failed`: `total_samples_in_header` 65 と 63 → どちらも `DecodeFailed`。 64 (F1) → 読める
  - `f7_unknown_total_samples`: `total_samples_in_header: 0` で (a) そのまま → サンプル数 64 (b) `frame_offsets[3]` で切る → 48 (c) `frame_offsets[3] + 10` で切る → 48 (e) フレーム 3 を壊す → 48 (f) フレーム 2 と 3 を壊す → 32 (d) フレーム 1 を壊す → `DecodeFailed`
  - `f8_three_channel_corrupt_flac_is_unsupported_channels`: `channels: 3` (`total_samples_in_header: 64`) のフレーム 1 を壊す → `UnsupportedChannels { channels: 3 }`
  - `load_tests.rs` に `f2_corrupt_flac_load_leaves_no_cache_files`: F2 のバイト列を `broken.flac` として既存の `Fixture` と `real_env()` で読み込む → `DecodeFailed { file_name: "broken.flac" }`、`pcm_files()` に `.pcm` と `.pcm.tmp` で終わるものがない
- [ ] **Step 2: 失敗を確かめる**: `cargo test -p vox-io f2_ f3_ f6_ f7_` → F2・F3・F6 の 63・F7 (d) が失敗 (読めてしまう)。 ほかの項目の実装の前の結果も記録する
- [ ] **Step 3: `FlacCheck` を実装し、`decode_symphonia` の繰り返しにつなぐ**
- [ ] **Step 4: 成功を確かめる**: `cargo test -p vox-io` → すべて ok
- [ ] **Step 5: コミット**: `fix: FLAC の欠けたフレームと末尾の切れをデコードの失敗にする`

### Task 3: 走査の判定を symphonia の経路で使う

**Files:**
- Modify: `crates/vox-io/src/symphonia_decoder.rs`
- Modify: `crates/vox-io/src/flac_ogg_tests.rs`
- Modify: `crates/vox-io/src/load_tests.rs`
- Modify: `crates/vox-io/tests/ffmpeg_inputs.rs` (N5)

**Interfaces:**
- Consumes: Task 1 の `scan_ogg_pages`・`OggVerdict`・`test_ogg.rs`、Task 2 の `test_flac.rs`
- 振る舞い: `## 実装計画で決めること` への答えの「probe が Ogg 以外のファイル」の (a)(b)(c)。 (a) で走査の後に probe をやり直すときは、新しい `SharedState` と `Source` を作る。 走査の判定は、コンテナとコーデックの組の確かめと `sink.format` より前に使う。 `DecodeError` を `DefaultDecoder` から直接確かめるテストは `decode_symphonia` の結果を見る

- [ ] **Step 1: 失敗するテストを書く** (`flac_ogg_tests.rs`。 `DefaultDecoder.decode` の `DecodeError` を `matches!` で確かめる)
  - `w1_silently_skipped_ogg_corruption_is_corrupt`: `stream(1, 3)` の 2 つ目と 3 つ目の間で sequence を飛ばしたもの (3 つ目の sequence を 3 にする) と、1 つ目と 2 つ目の間に `0x00` を 1 バイト入れたもの → どちらも `Err(DecodeError::Corrupt)`
  - `w2_unrecognised_ogg_content_is_unsupported`: `stream(1, 3)` → `Err(DecodeError::Unsupported)`
  - `w3_read_error_is_io`: Task 1 の読み手と同じく 50 バイト後にエラーを返す読み手で `stream(1, 3)` → `Err(DecodeError::Io(_))`。 O5 (c) の切ったもの → `Err(DecodeError::Corrupt)`
  - `w4_leading_bytes_and_missing_page_is_corrupt`: O11 のバイト列 → `Err(DecodeError::Corrupt)`。 O10 の 5 バイトの後に `stream(1, 3)` → `Corrupt` でない (`Err(DecodeError::Unsupported)`)
  - `w5_ogg_like_bytes_in_flac_padding_still_read_as_flac`: F1 を `padding` = `ogg_page_with_body(0, 9, 3, b"x")` (BOS も EOS もない完全なページ) で組み立てる → 読めて、サンプル数 64
  - `review_focus_ogg_flac_reprobe_path`: 合成の Ogg FLAC (最初のパケット `[0x7F] b"FLAC" [1, 0] [0, 0] b"fLaC"` + F1 の STREAMINFO の 4 + 34 バイト、続くページにフレームを 1 つずつ) が `Err(DecodeError::Unsupported)`、その sequence を飛ばしたものが `Err(DecodeError::Corrupt)`。 symphonia 0.6.1 がこの合成を Ogg と判定しない場合は、このテストを書かずに完了報告で知らせる
  - `load_tests.rs` に `w1_corrupt_ogg_load_leaves_no_cache_files`: W1 の sequence を飛ばしたものを `broken.ogg` として読み込む → `DecodeFailed { file_name: "broken.ogg" }`、`pcm_files()` に `.pcm` と `.pcm.tmp` で終わるものがない。 同じく O11 のバイト列 (W4) → `DecodeFailed`
  - `ffmpeg_inputs.rs` に `#[ignore]` の `n5_three_channel_vorbis_with_a_corrupt_page`: ffmpeg で 3 チャンネルの WAV を `-c:a libvorbis` で変換し、そのままのものは既存の読み込みの補助で `UnsupportedChannels` (または `DecodeError::Sink(SinkError::Load(LoadError::UnsupportedChannels { .. }))`)、ファイルの中央付近の 2 つ目以降のページの本体の 1 バイトを XOR 0x01 したものは `DecodeError::Corrupt`
- [ ] **Step 2: 失敗を確かめる**: `cargo test -p vox-io w1_ w4_` → W1 は `Unsupported` で失敗。 W2・W5 は実装の前から成功することを記録する
- [ ] **Step 3: `decode_symphonia` に (a)(b)(c) を実装する**
- [ ] **Step 4: 成功を確かめる**: `cargo test -p vox-io` → すべて ok
- [ ] **Step 5: コミット**: `fix: 壊れた Ogg のページをデコードの失敗にする`

### Task 4: 判断記録への追記 (オーケストレーター)

`docs/thoughts/2026-12-10-f003-pcm-cache-write.md` の「9.」の末尾に、既存の記述を残して次を追記し、オーケストレーターがコミットする (`docs: f003 の判断記録に f011 での解消と既知の制限を追記する`)。

- 解消: f011 (Issue #21) で、FLAC はパケットの時刻の連続性と総フレーム数、Ogg はデコードの前のページの走査で検出し、「デコードできない」にした
- 残る既知の制限: ヘッダー (STREAMINFO) の総サンプル数が 0 の FLAC の、末尾の切れと、末尾から続けて壊れたフレームは検出せず、残ったフレームで読み込む
