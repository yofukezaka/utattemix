# 有限でないサンプルを 0 にして .pcm に書く Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 読み込みのジョブが `.pcm` に書くサンプルのうち、有限でない値 (NaN、+∞、−∞) を正の 0 にし、有限の値はビット単位で変えない。

**Architecture:** WAV と symphonia の両方が通る `CacheSink::samples` (`crates/vox-io/src/load.rs`) で、バイト列にする前に 1 サンプルずつ置き換える。 デコーダーには手を入れない。

**Tech Stack:** Rust、vox-io (`load.rs`・`load_tests.rs`)、vox-app のアプリのテスト (`app_tests/audio.rs`、偽の出力デバイス `FakeOutput`)

**Spec:** docs/superpowers/specs/2026-12-17-f081-zero-non-finite-samples.md (design doc: docs/superpowers/specs/2026-12-17-code-review-followup-design.md)

## Global Constraints

- 有限でない値 (NaN は符号とペイロードによらず、+∞、−∞) は正の 0 (`0.0`、ビット列が全部 0) にする。 有限の値 (−0.0、非正規化数、絶対値の最大の値を含む) はビット単位でそのまま書く
- 置き換える場所は `CacheSink` が `.pcm` に書く所の 1 か所。 デコーダーごとに置き換えない
- 置き換えを画面に出さない。 元ファイルの内容のハッシュ、元ファイル、`.pcm` の形式 (`VOXPCM01` と並び) は変えない
- 開発用の `Collector` (`crates/vox-core/src/dev/shift_vocal.rs`)、ミキサー、出力のコールバック、解析の側は変えない
- 既存のテストの期待値 (literal) を変えない

## 実装計画で決めること への答え

- 置き換えの書き方: `CacheSink::samples` の、`self.bytes` に `to_le_bytes` を積むループの中で、`if sample.is_finite() { sample } else { 0.0 }` にしてから積む。 別の補助の関数 `fn finite_or_zero(sample: f32) -> f32` を `load.rs` に置いてよい
- ログ: 書かない。 vox-io にログの仕組みがなく、置き換えは画面にも出さないため、数を数える状態を足さない (判断記録 `docs/thoughts/2026-12-19-f081-no-replacement-log.md`)
- Z2 の手段: `load_tests.rs` の差し替えのデコーダー `FnDecoder` で、`sink.format(..)` のあと有限でない値を含むサンプルを `sink.samples(..)` に渡す。 symphonia のデコーダーも同じ `DecodeSink` (`CacheSink`) にサンプルを渡すので、同じ置き換えの所を通る。 symphonia の形式 (FLAC・MP3・Ogg) で有限でない値を出す入力は作らない (整数の形式では出ず、作る手段が不確か)
- Z5 の手段: vox-app のアプリのテストで、有限でない値を含む float の WAV をカラオケ音源として読み込んで再生し、偽の出力デバイスのコールバックの出力 (両チャンネル) をすべて確かめる
- Z6 の比べ方: 変更は有限でない値だけを変える。 「変更の前」との比較は、整数の WAV と有限の値の float の WAV の既存のテスト (`l14_loaded_file_is_written_to_pcm_dir_with_the_documented_bytes`、`l3_float_wav_values_are_written_to_the_cache_unchanged`、アプリの番号付きの信号の再生のテストなど) を期待値を変えずに通すことと、Z3 のビット単位の比較で確かめる

## 検証項目と手段

| ID | 手段 | 期待値 | 置き場所 |
| --- | --- | --- | --- |
| Z1 | `cargo test -p vox-io z1_` | 有限でない位置が `0x0000_0000`、ほかはビット単位で元のまま | `load_tests.rs` |
| Z2 | `cargo test -p vox-io z2_` | 同上 (差し替えのデコーダー経由) | `load_tests.rs` |
| Z3 | `cargo test -p vox-io z3_` | 有限の特別な値がビット単位で元のまま (WAV と差し替えのデコーダーの両方) | `load_tests.rs` |
| Z5 | `cargo test -p vox-app z5_` | コールバックの出力がすべて有限。 有限でない値の位置は `0.0`、ほかは元の値 | `app_tests/audio.rs` |
| Z6 | `cargo test --workspace` | 既存のテストが期待値を変えずに成功 | 既存 |

## Review Focus

- ステレオで片方のチャンネルだけが有限でないとき、もう片方の値が変わらないこと (Z1 のステレオの場合で確かめる)
- 1 回の `samples` の呼び出しの最初と最後のサンプルが有限でないとき (ループの端) も置き換わること (Z2 で、列の先頭と末尾に置く)
- 信号の NaN (`0x7F80_0001`) が、読み込みの途中で静かな NaN に変わっても変わらなくても 0 になること (Z1)
- 置き換えたあとの `.pcm` の長さとヘッダーのフレーム数が変わらないこと (Z1 で `.pcm` のバイト数を確かめる)
- 有限でない値を含む `.pcm` を同じハッシュで読み直すとき (2 回目の読み込みはデコードしない) も、0 になった値を読むこと (Z1 で 2 回読み込む)

---

### Task 1: `CacheSink` で有限でないサンプルを 0 にする

**Files:**
- Modify: `crates/vox-io/src/load.rs` (`CacheSink::samples`、532 行付近。 `CacheSink` の doc コメント 427 行「受け取ったサンプルはそのまま書き」も直す)
- Test: `crates/vox-io/src/load_tests.rs`、`crates/vox-app/src/app_tests/audio.rs`
- Modify: `docs/tech-spec.md` 50 行 (`### 音源（Source）` の、読み込みで 32-bit float にデコードしてキャッシュに書く記述)

**Interfaces:**
- Consumes: 既存の `Fixture`・`wav`・`fmt_plain`・`le_f32`・`FnDecoder`・`env_with_decoder`・`real_env`・`expect_loaded`・`blake3_hex`・`read_pcm` (`load_tests.rs`)、`vox_testkit::wav_f32`・`Fixture::with_audio`・`FakeOutput`・`speakers`・`start_load`・`wait_jobs_and_reopen`・`press`・`settle` (`app_tests`)
- Produces: なし (公開の API は変えない)

テストの値 (ビット列で書く):
- `QUIET_NAN = 0x7FC0_0000`、`SIGNALING_NAN = 0x7F80_0001`、`NEGATIVE_NAN_WITH_PAYLOAD = 0xFFC1_2345`、`POS_INF = 0x7F80_0000`、`NEG_INF = 0xFF80_0000`
- 有限の特別な値: `0x0000_0000` (正の 0)、`0x8000_0000` (−0.0)、`0x0000_0001` (最小の非正規化数)、`0x807F_FFFF` (負の最大の非正規化数)、`0x0080_0000` (最小の正規化数)、`0x7F7F_FFFF` (`f32::MAX`)、`0xFF7F_FFFF` (`-f32::MAX`)、`0x3E80_0000` (0.25)

- [ ] **Step 1: 失敗するテストを書く**

`load_tests.rs`:
- `z1_non_finite_float_wav_samples_are_written_as_positive_zero`: モノラル 48000 Hz の float の WAV (`fmt_plain(3, 1, 48000, 32)`) に、`[f32::MAX, QUIET_NAN, SIGNALING_NAN, NEGATIVE_NAN_WITH_PAYLOAD, POS_INF, NEG_INF, -f32::MAX]` (ビット列から `f32::from_bits`) を書く。 読み込んだ `.pcm` (`read_pcm`) の長さが 32 + 7 × 4 バイトで、32 バイト目からの 4 バイトずつのビット列が `[0x7F7F_FFFF, 0, 0, 0, 0, 0, 0xFF7F_FFFF]`。 `loaded.pcm.samples()` のビット列も同じ。 同じファイルをもう一度読み込み (`decoded == false`)、`samples()` のビット列が同じ
- `z1_stereo_keeps_the_other_channel_when_one_channel_is_non_finite`: ステレオ (`fmt_plain(3, 2, 48000, 32)`) で、フレーム `[(POS_INF, 0.25), (0.25, QUIET_NAN), (NEG_INF, SIGNALING_NAN)]`。 `.pcm` のビット列が `[0, 0x3E80_0000, 0x3E80_0000, 0, 0, 0]`
- `z2_non_finite_samples_from_a_decoder_are_written_as_positive_zero`: `FnDecoder` で `format(AudioFormat { sample_rate: 48000, channels: 1 })` のあと、`samples(&[POS_INF, 0.25, QUIET_NAN, f32::MAX], ..)` と `samples(&[NEGATIVE_NAN_WITH_PAYLOAD, -0.0, NEG_INF], ..)` の 2 回を渡す (各呼び出しの先頭と末尾に有限でない値を含む)。 `.pcm` のビット列が `[0, 0x3E80_0000, 0, 0x7F7F_FFFF, 0, 0x8000_0000, 0]`
- `z3_finite_special_values_are_written_bit_for_bit`: 有限の特別な値 8 つを、float の WAV と `FnDecoder` の両方で読み込み、どちらも `.pcm` のビット列が入力のビット列と同じ

`app_tests/audio.rs`:
- `z5_playing_a_source_with_non_finite_samples_outputs_only_finite_values`: 48000 Hz モノラル 48000 フレームの番号付きの信号 (`numbered_signal_wav` と同じ値) のフレーム 0・1・2 を `QUIET_NAN`・`POS_INF`・`NEG_INF` にした float の WAV (`wav_f32`) をカラオケ音源として読み込み、再生して `fake.callback(256)` を 4 回呼ぶ。 出力の全サンプル (両チャンネル) が有限。 左チャンネルのフレーム 0〜2 が `0.0`、フレーム 3 が `4.0 / 65536.0` (= `0.00006103515625`)

- [ ] **Step 2: RED を確かめる**

Run: `cargo test -p vox-io z1_` / Expected: FAIL (NaN・∞ のビット列が残る)。 `cargo test -p vox-io z2_` も FAIL。 `cargo test -p vox-io z3_` は今のコードでも成功する (特性テスト。 成功を確かめる)。 `cargo test -p vox-app z5_` / Expected: FAIL (出力に有限でない値がある)

- [ ] **Step 3: `CacheSink::samples` で置き換える**

バイト列に積む前に、有限でない値を `0.0` にする。 `CacheSink` の doc コメントを、有限でない値を 0 にして書くことに直す

- [ ] **Step 4: GREEN を確かめる**

Run: `cargo test -p vox-io` と `cargo test -p vox-app` / Expected: 失敗 0

- [ ] **Step 5: 文書を直す**

`docs/tech-spec.md` 50 行の記述に「デコードした有限でないサンプル (NaN、±∞) は、キャッシュに書く所 (`CacheSink`) で正の 0 にする。 有限の値はビット単位で変えない」の趣旨を足す

- [ ] **Step 6: 検査してコミットする**

Run: `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` (警告 0)

```bash
git add crates/vox-io/src/load.rs crates/vox-io/src/load_tests.rs crates/vox-app/src/app_tests/audio.rs docs/tech-spec.md
git commit -m "fix: デコードした有限でないサンプルを 0 にして .pcm に書く"
```
