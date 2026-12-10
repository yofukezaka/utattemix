# テスト基盤 (f018) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** テスト専用のクレート vox-testkit (合成信号と WAV の組み立て) を作って重複を置き換え、ファイルから出力までのヌルテストと、criterion のベンチマーク (読み込み・波形ピーク・保存) を加える。

**Architecture:** vox-testkit はワークスペースのほかのクレートにも外部のクレートにも依存しない。 vox-io・vox-engine・vox-core・vox-app が `[dev-dependencies]` で使う。 ヌルテストは vox-core の単体テスト (`crate::test_support` の `TempDir`・`config`・`load_and_wait` を使う)、ベンチマークは vox-core の `benches/` に置く。

**Tech Stack:** Rust 1.100.1、criterion 0.8.2 (`default-features = false`)。

**Spec:** [docs/superpowers/specs/2026-12-11-f018-test-infrastructure.md](../specs/2026-12-11-f018-test-infrastructure.md) (Issue #29)。 design doc は [2026-12-11-phase2-preparation-design.md](../specs/2026-12-11-phase2-preparation-design.md) (合意要件 1・2・17)。

## Global Constraints

- アプリの挙動を変えない。 本番のコード (`#[cfg(test)]` のモジュール、`tests/`、`benches/` を除く) は変えない
- 既存のテストの期待値 (literal) を変えない。 置き換える補助関数は、置き換える前と同じ値・同じバイト列を返す
- vox-testkit は `[dependencies]` を持たない。 どのクレートの `[dependencies]` にも入れず、`[dev-dependencies]` にだけ入れる
- 新しいテストの期待値は literal で書き、テストの対象の関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- `.github/workflows/ci.yml` を変えない。 音声ファイル (`*.wav`、`*.flac`、`*.mp3`、`*.ogg`) をリポジトリに加えない
- 依存に加えるのは criterion (vox-core の `[dev-dependencies]`) だけ。 hound・rand・tempfile などを加えない
- テストとベンチマークは `%LOCALAPPDATA%` に書かない (`std::env::temp_dir()` の下の一時フォルダを使う)
- 残すもの: `crates/vox-io/src/test_wav.rs`、`decode_tests.rs` の `l29_wav`、`ffmpeg_inputs.rs` の `three_channel_wav`、各クレートの `TempDir`、vox-engine の `impulses`・`numbered_samples`
- コミットは実装者が行い、プッシュしない。 コミットメッセージは `<種別>: <要約>` (要約は日本語)

## 実装計画で決めること (feature doc) への答え

| 項目 | 決めたこと |
| --- | --- |
| vox-testkit の関数とモジュール | Task 1 の Interfaces。 `signal.rs`・`wav.rs`・`temp.rs` |
| 乱数の生成 | SplitMix64 (依存なし。 種 0 でも動く) |
| ヌルテストの置き場所と値 | vox-core の単体テスト `crates/vox-core/src/null_tests.rs`。 信号は 4097 フレーム、補正は 0・+1・-1・+100・-100、バッファは 1・64・100・4096・4097・16384 |
| 出力のレートの合わせ方 | 既定の「ボーカル音源に合わせる」(`RateChoice::MatchCoverVocal`) と役割 `TrackRole::CoverVocal`、48000 Hz の WAV。 テストの先頭で `session.output_rate() == 48000` を確かめる |
| N5 の音量 | -0.01 dB (係数は約 0.99885) |
| M3 の大きさと置き場所 | (版の数, トラックの数) = (10, 4)・(100, 4)・(1000, 4)・(100, 16)。 M1〜M3 とも `crates/vox-core/benches/baseline.rs` |
| criterion の版と feature | `0.8.2`、`default-features = false`、`features = ["cargo_bench_support"]` (`rayon`・`plotters` を外す) |
| 検証の手段 | `## 検証コマンド` と各 Task のテスト |

feature doc は合成信号を「サンプルレート、長さ、振幅を与えて」作ると書くが、意味を持たない引数は省く (パルス列と乱数波形はサンプルレートを、無音はサンプルレートと振幅を取らない)。

## 検証コマンド

| ID | コマンド | 期待 | 検証項目 |
| --- | --- | --- | --- |
| V1 | `cargo metadata --format-version 1 --no-deps` を読み、各パッケージの `dependencies` のうち `name == "vox-testkit"` のものの `kind` を集める | すべて `"dev"`。 vox-testkit 自身の `dependencies` は空 | K4 |
| V2 | `crates/` の `*.rs` から `fn (wav_pcm16|wav_f32|sine_44100|sine_wav|mono_wav16|sine)\(` を探す | `crates/vox-testkit/` の中だけ | K5 |
| V3 | `git diff --name-only origin/main...HEAD -- .github` | 出力なし | B1 |
| V4 | `git ls-files "*.wav" "*.flac" "*.mp3" "*.ogg"` | 出力なし | N6 |
| V5 | `crates/vox-core/src/null_tests.rs` から `#[ignore` を探す | 0 件 | N6 |
| V6 | `cargo bench -p vox-core --bench baseline` | M1〜M3 の時間が出て exit 0 | B1 |
| V7 | `pwsh scripts/check-adr.ps1` | `True` | B3 |
| V8 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` | すべて成功。 既存のテストの件数が減らない | B2、R1 |

## Review Focus

1. 置き換えた補助関数の出力が 1 ビットでも変わると、リサンプルの品質のテストやキャッシュのハッシュに響く → 置き換える前に、新旧の出力が等しいことを一時的なテストで確かめてから古い方を消す (Task 2)
2. ヌルテストが「何も比べていない」まま通る (範囲の取り違え、出力が全部 0) → N5 (音量を変えると不一致) と、出力に非零のサンプルがあることの確認 (Task 3)
3. -0.0 と 0.0、非正規化数を `==` で比べると違いを見逃す → `to_bits()` で比べる (Task 3)
4. 16384 フレームを超えるコールバックは無音になる (`MAX_CALLBACK_FRAMES`) → バッファは 16384 以下 (Task 3)
5. criterion の推移依存のライセンスが `deny.toml` の許可にない、ベンチマークのコードが clippy の警告を出す → Task 4 で `cargo deny check licenses` と clippy を回す

---

### Task 1: vox-testkit のクレート (合成信号、WAV、一時フォルダ)

**Files:**
- Create: `crates/vox-testkit/Cargo.toml` (`name = "vox-testkit"`、`version = "0.1.0"`、`edition.workspace = true`、`rust-version.workspace = true`、`license = "MIT"`、`publish = false`。 `[dependencies]` なし)
- Create: `crates/vox-testkit/src/lib.rs`、`signal.rs`、`wav.rs`、`temp.rs` (テストは各ファイルの `#[cfg(test)] mod tests`)

**Interfaces (Produces):**

```rust
// signal.rs (lib.rs から pub use)
pub fn sine(sample_rate: u32, frequency: f64, amplitude: f64, frames: usize) -> Vec<f32>;
pub fn sine_with_phase(sample_rate: u32, frequency: f64, phase: f64, amplitude: f64, frames: usize) -> Vec<f32>;
pub fn sine_pcm16(sample_rate: u32, frequency: f64, amplitude: f64, frames: usize) -> Vec<i16>;
pub fn glide(sample_rate: u32, start_frequency: f64, end_frequency: f64, amplitude: f64, frames: usize) -> Vec<f32>;
pub fn glide_cents(start_frequency: f64, end_frequency: f64, frames: usize, index: usize) -> f64;
pub fn vibrato(sample_rate: u32, center_frequency: f64, depth_cents: f64, rate_hz: f64, amplitude: f64, frames: usize) -> Vec<f32>;
pub fn vibrato_cents(sample_rate: u32, center_frequency: f64, depth_cents: f64, rate_hz: f64, index: usize) -> f64;
pub fn pulse_train(period: usize, amplitude: f64, frames: usize) -> Vec<f32>;
pub fn noise(seed: u64, amplitude: f64, frames: usize) -> Vec<f32>;
pub fn silence(frames: usize) -> Vec<f32>;
// wav.rs
pub fn wav_pcm16(channels: u16, sample_rate: u32, samples: &[i16]) -> Vec<u8>;
pub fn wav_pcm24(channels: u16, sample_rate: u32, samples: &[i32]) -> Vec<u8>;
pub fn wav_f32(channels: u16, sample_rate: u32, samples: &[f32]) -> Vec<u8>;
// temp.rs
pub struct TempDir; // new(label: &str) -> TempDir、path(&self) -> &Path、Drop で消す (失敗は無視)
```

**定義 (この式のとおりに、この演算の順で書く。 `i` はフレームの番号、計算は f64、最後に `as f32`):**

- `sine_with_phase`: `(amplitude * (2.0 * PI * frequency * i as f64 / f64::from(sample_rate) + phase).sin()) as f32`。 `sine` は、今の vox-engine の `sine` と同じ式 `(amplitude * (2.0 * PI * frequency * i as f64 / f64::from(sample_rate)).sin()) as f32` (`+ phase` を挟まない)
- `sine_pcm16`: `(amplitude * 32768.0 * phase.sin()).round() as i16` (`phase` は `sine` と同じ。 `amplitude * 32768.0` を先に掛ける)
- 音高 (セント) は MIDI ノート番号 × 100: `6900.0 + 1200.0 * (frequency / 440.0).log2()`
- `glide`: 瞬時周波数 `f_i = start * (end / start).powf(i as f64 / frames as f64)`。 位相は `phase_0 = 0`、`phase_{i+1} = phase_i + 2.0 * PI * f_i / sample_rate`、サンプルは `(amplitude * phase_i.sin()) as f32`。 `glide_cents` は `f_index` のセント (`index == frames` で終わりの周波数のセント)
- `vibrato`: 瞬時のセントは `center のセント + depth_cents * (2.0 * PI * rate_hz * i / sample_rate).sin()`、瞬時周波数は `center * 2f64.powf(depth_cents * (2.0 * PI * rate_hz * i as f64 / sample_rate).sin() / 1200.0)`。 位相とサンプルは `glide` と同じ足し方。 `vibrato_cents` は瞬時のセント
- `pulse_train`: `i % period == 0` のフレームだけ `amplitude as f32`、ほかは `0.0`。 `period == 0` は panic
- `noise`: SplitMix64。 `state = seed` から、フレームごとに `state = state.wrapping_add(0x9E3779B97F4A7C15)`、`z = state`、`z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9)`、`z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB)`、`z ^= z >> 31`、`u = (z >> 40) as f64 / 16777216.0`、サンプルは `((u * 2.0 - 1.0) * amplitude) as f32` (範囲は `-amplitude` 以上、`amplitude` 未満)
- `silence`: すべて `0.0f32` (+0.0)
- WAV: 44 バイトの標準のヘッダー (`RIFF`・大きさ・`WAVE`・`fmt `・16・形式・チャンネル数・レート・バイトレート・ブロックの大きさ・ビット数・`data`・大きさ) のあとにリトルエンディアンのサンプル。 形式は整数が 1、float が 3。 `wav_pcm16`・`wav_f32` は `crates/vox-core/src/test_support.rs` の同名の関数と同じバイト列を返す (本体を移す)。 `wav_pcm24` は 1 サンプル 3 バイト (下位 3 バイト)、`-8388608..=8388607` の外の値は panic

- [ ] **Step 1: テストを書く (RED)**。 期待値 (float の比較は、断りがなければ差の絶対値 `1e-6` 以下):

| テスト | 確かめること |
| --- | --- |
| `k1_sine_known_samples` | `sine(48000, 1000.0, 0.5, 48)` の `[0]` = 0.0、`[4]` = 0.25、`[12]` = 0.5、`[36]` = -0.5、`[47]` = -0.06526309、長さ 48 |
| `k1_sine_with_phase` | `sine_with_phase(48000, 1000.0, PI / 2.0, 0.5, 48)` の `[0]` = 0.5、`[12]` = 0.0、`[47]` = 0.49572244 |
| `k1_sine_pcm16` | `sine_pcm16(48000, 1000.0, 0.5, 48)` の `[0]` = 0、`[4]` = 8192、`[12]` = 16384、`[36]` = -16384 |
| `k1_glide_pitch_at_the_ends` | `glide_cents(440.0, 880.0, 1200, i)` が `i` = 0 で 6900.0、1 で 6901.0、1199 で 8099.0、1200 で 8100.0 (差 `1e-9` 以下) |
| `k1_glide_known_samples` | `glide(48000, 440.0, 880.0, 0.5, 1200)` の `[0]` = 0.0、`[1]` = 0.028782014、`[600]` = -0.21721217、`[1199]` = -0.41044343、長さ 1200 |
| `k1_vibrato_swing` | `vibrato_cents(48000, 440.0, 50.0, 5.0, i)` が `i` = 0 で 6900.0、2400 で 6950.0、4800 で 6900.0、7200 で 6850.0 (差 `1e-9` 以下) |
| `k1_vibrato_known_samples` | `vibrato(48000, 440.0, 50.0, 5.0, 0.5, 9600)` の `[0]` = 0.0、`[1]` = 0.028782014、`[2400]` = 0.27058792、`[9599]` = 0.028839825 |
| `k1_pulse_train` | `pulse_train(4, 0.5, 10)` が `[0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5, 0.0]` (周期の境の 3・4・5、最初と最後のフレーム)。 `pulse_train(1, 1.0, 3)` が `[1.0, 1.0, 1.0]` |
| `k1_silence` | `silence(5)` が 5 個で、どれも `to_bits() == 0` |
| `k2_noise_is_decided_by_the_seed` | `noise(1, 0.5, 4)` が `[0.06656152, 0.24578172, 0.4710027, -0.055640817]`、`noise(2, 0.5, 4)` の `[0]` が 0.09118968、`noise(0, 0.5, 4)` の `[0]` が 0.3833108。 同じ種の 2 回が `to_bits()` で等しく、種 1 と種 2 の列が異なる |
| `k2_noise_stays_in_range` | `noise(1, 0.5, 100000)` のすべてが `-0.5 <= v && v < 0.5`、最小が -0.49 より小さく、最大が 0.49 より大きい。 `noise(1, 0.0, 8)` がすべて 0.0 |
| `wav_pcm16_bytes` | `wav_pcm16(1, 44100, &[0, 16384, -32768, 32767])` が 52 バイトで、`[0..4]` = `RIFF`、`[4..8]` = 44 (LE)、`[20..22]` = 1、`[22..24]` = 1、`[24..28]` = 44100、`[28..32]` = 88200、`[32..34]` = 2、`[34..36]` = 16、`[40..44]` = 8、`[44..52]` = `00 00 00 40 00 80 FF 7F`。 ステレオ `wav_pcm16(2, 48000, &[1, -1])` のブロックの大きさ 4、バイトレート 192000 |
| `wav_pcm24_bytes` | `wav_pcm24(1, 48000, &[-8388608, 8388607, 1, -1])` が 56 バイト、`[34..36]` = 24、`[32..34]` = 3、`[28..32]` = 144000、`[44..56]` = `00 00 80 FF FF 7F 01 00 00 FF FF FF`。 `wav_pcm24(1, 48000, &[8388608])` と `&[-8388609]` が panic (`#[should_panic]`) |
| `wav_f32_bytes` | `wav_f32(2, 48000, &[1.0, -0.0])` が 52 バイト、`[20..22]` = 3、`[34..36]` = 32、`[32..34]` = 8、`[28..32]` = 384000、`[44..52]` = `00 00 80 3F 00 00 00 80` |
| `temp_dir_is_removed_on_drop` | `TempDir::new("x")` のフォルダが存在し、`std::env::temp_dir()` の下にあり、2 つ作ると別のパスで、drop の後に存在しない |

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-testkit`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test -p vox-testkit`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` が成功する**
- [ ] **Step 5: コミット** — `test: テスト専用のクレート vox-testkit を加える`

### Task 2: 重複の置き換え (K3・K4・K5・R1)

**Files:**
- Modify: `crates/vox-engine/Cargo.toml`、`crates/vox-io/Cargo.toml`、`crates/vox-core/Cargo.toml`、`crates/vox-app/Cargo.toml` (`[dev-dependencies]` に `vox-testkit = { path = "../vox-testkit" }`)
- Modify: `crates/vox-engine/src/test_support.rs` (`sine` を消す)、その使い手 (`engine/resample_tests.rs` など)
- Modify: `crates/vox-core/src/test_support.rs` (`wav_pcm16`・`wav_f32` を消す)、`crates/vox-core/src/playback_tests.rs` (`sine_44100` を消す)、それらの使い手
- Modify: `crates/vox-app/src/app_tests.rs` (`wav_pcm16`)、`crates/vox-app/src/app_tests/audio.rs` (`wav_f32`)、それらの使い手
- Modify: `crates/vox-io/tests/ffmpeg_inputs.rs` (`mono_wav16`・`sine_wav` を消す)
- Create: `crates/vox-io/tests/testkit_wav.rs` (K3)、`crates/vox-testkit/tests/workspace_deps.rs` は作らない (K4 は V1 で確かめる)

**Interfaces:** Consumes: Task 1 の `sine`・`sine_pcm16`・`wav_pcm16`・`wav_pcm24`・`wav_f32`。

- [ ] **Step 1: 新旧が等しいことを確かめる一時的なテストを書いて成功させる** (古い関数を消す前。 このテストはコミットしない)
  - `vox_testkit::sine(383_999, 1000.0, 0.5, 800_000)` と vox-engine の `sine` が `to_bits()` で等しい
  - `vox_testkit::sine(44100, 1000.0, 0.5, 88200)` と `sine_44100()` が `to_bits()` で等しい
  - `vox_testkit::wav_pcm16`・`wav_f32` と、vox-core・vox-app の同名の関数が、モノラルとステレオで同じバイト列
  - `vox_testkit::wav_pcm16(1, 44100, &vox_testkit::sine_pcm16(44100, 1000.0, 0.5, 44100))` と `sine_wav()` が同じバイト列。 `mono_wav16(r, s)` と `vox_testkit::wav_pcm16(1, r, s)` が同じバイト列
- [ ] **Step 2: K3 のテストを書く** (`crates/vox-io/tests/testkit_wav.rs`。 vox-io の公開の読み込みの入口で、一時フォルダに書いた WAV を読む)。 6 つの形 (f32・16 bit・24 bit × モノラル・ステレオ) それぞれで、チャンネル数、サンプルレート 48000、フレーム数、サンプルを確かめる
  - 16 bit: `[-32768, -1, 0, 1, 32767, 16384]` → `[-1.0, -0.000030517578125, 0.0, 0.000030517578125, 0.999969482421875, 0.5]`
  - 24 bit: `[-8388608, -1, 0, 1, 8388607, 4194304]` → `[-1.0, -1.1920928955078125e-7, 0.0, 1.1920928955078125e-7, 0.99999988079071044921875, 0.5]`
  - f32: `[0.25, -0.0, 1.0, -1.0, f32::from_bits(1), 0.5]` がビット単位でそのまま
  - ステレオは同じ 6 個を 3 フレームとして読む。 比較は `to_bits()`
- [ ] **Step 3: 古い関数を消し、呼び出しを `vox_testkit::` に置き換える**。 `sine_44100()` は `vox_testkit::sine(44100, 1000.0, 0.5, 88200)`、`sine_wav()` は Step 1 の式。 `l1_wav` などの薄い包みは、中の呼び出しだけを置き換えて残してよい。 一時的なテストを消す
- [ ] **Step 4: V1・V2・V8 が期待どおり** (`cargo test --workspace` の成功の件数が、作業の前より減っていない)
- [ ] **Step 5: コミット** — `test: 合成信号と WAV の組み立ての重複を vox-testkit に置き換える`

ffmpeg が手元にあれば `cargo test -p vox-io -- --ignored` も実行する。 なければ、その旨を報告する (Step 1 の等しさの確認で代える)。

### Task 3: ヌルテスト (N1〜N6)

**Files:**
- Create: `crates/vox-core/src/null_tests.rs`
- Modify: `crates/vox-core/src/lib.rs` (`#[cfg(test)] mod null_tests;`)

**Interfaces:** Consumes: `vox_testkit::{noise, wav_f32, wav_pcm16, wav_pcm24}`、`crate::test_support::{TempDir, config, load_and_wait, CountingDecoder}`、`Session`・`FakeOutput`・`Command::{SetOffset, SetVolume}`。

**治具 (このファイルの中の私有の関数。 形は実装者が決める):** 一時フォルダに WAV を書き、`config(tmp.cache_dir())` の `output` を手元の `FakeOutput` に差し替えたセッションに `TrackRole::CoverVocal` で読み込み、(補正があれば `Command::SetOffset` を適用して反映を待ち) 先頭へシークして再生し、`fake.callback(n)` を、集めたフレームが `トラックのフレーム数 + max(補正, 0)` に達するまで繰り返して、左右に分けた出力を返す。 既存の `playback_tests.rs` の `Rig` の手順 (`pump`・`seek_and_apply`) に合わせる。 治具は `session.output_rate() == 48000` と、`fake.callback` が `Some` を返すことを確かめる。

**信号:** レートは 48000 Hz。
- f32 のモノラル: `noise(1, 0.5, 4097)` の `[0]`・`[1]`・`[2]`・`[3]`・`[2048]`・`[4095]`・`[4096]` を、`-0.0`、`f32::from_bits(1)`、`-f32::from_bits(1)`、`f32::MIN_POSITIVE / 2.0`、`1.0`、`-1.0`、`-0.0` に置き換えたもの
- f32 のステレオ: 左が上の列、右が `noise(2, 0.5, 4097)` の `[0]` を `1.0`、`[4096]` を `f32::from_bits(1)` に置き換えたもの (インターリーブ)
- 16 bit: フレーム `i` のサンプルが `[-32768, -1, 0, 1, 32767, 16384]` の繰り返しで 4097 フレーム (ステレオの右は 1 つずらす)。 期待値は Task 2 の Step 2 の literal の表の繰り返し
- 24 bit: 同じく `[-8388608, -1, 0, 1, 8388607, 4194304]` の繰り返し

- [ ] **Step 1: テストを書く**。 比較はすべて `to_bits()`。 既定のバッファは 100 フレーム

| テスト | 確かめること |
| --- | --- |
| `n1_f32_mono_is_bit_identical` | 出力のフレーム 0〜4096 で、左も右も書いた値とビット一致。 出力に 0 でないサンプルがある |
| `n1_f32_stereo_is_bit_identical` | 左が書いた左、右が書いた右とビット一致 |
| `n2_pcm16_mono_and_stereo_are_bit_identical`、`n2_pcm24_mono_and_stereo_are_bit_identical` | 変換規則の literal の値とビット一致 (最小値と最大値を含む) |
| `n3_offset_shifts_the_output_by_whole_frames` | 補正 0: 出力 `[i]` = 元 `[i]`。 +1: 出力 `[i + 1]` = 元 `[i]` (i = 0..4097)。 -1: 出力 `[i]` = 元 `[i + 1]` (i = 0..4096)。 +100・-100 も同じ形 |
| `n4_the_buffer_size_does_not_change_the_output` | バッファ 1・64・100・4096・4097・16384 で集めた出力 (フレーム 0〜4096) が、どれもビット単位で同じで、元と一致 |
| `n4_the_second_load_uses_the_cache_and_is_bit_identical` | 同じキャッシュフォルダで 2 つ目のセッションを作って同じファイルを読むと、デコードの回数が増えず (`CountingDecoder`)、出力が N1 と同じ |
| `n5_a_volume_change_is_detected` | 音量 0 dB では一致。 `Command::SetVolume { db: -0.01 }` (`apply` が真) の後は、f32 のモノラルの出力に、元とビットが違うフレームがある (比較の関数が不一致を返す)。 フレーム `[5]` の出力が元の値と違う |

- [ ] **Step 2: 実行する**。 本番のコードは変えないので、テストは書いた時点で成功するはずである。 成功しない場合は、本番のコードを直さずに止まり、原因を報告する (原則 2 の不具合の可能性がある)
- [ ] **Step 3: 変異で確かめる** (本番のコードを一時的に変えて失敗を見て、元に戻す): ミキサーの係数を 1.0 以外にする / 補正を 1 フレームずらす / モノラルの右を 0 にする、のそれぞれで、対応するテストが失敗する
- [ ] **Step 4: V4・V5・V8 が期待どおり**
- [ ] **Step 5: コミット** — `test: ファイルから出力までのヌルテストを加える`

### Task 4: ベンチマーク、ADR、文書 (B1〜B3 の一部、D1)

**Files:**
- Modify: `crates/vox-core/Cargo.toml` (`[dev-dependencies]` に `criterion = { version = "0.8.2", default-features = false, features = ["cargo_bench_support"] }`、`[[bench]] name = "baseline"`、`harness = false`)、`Cargo.lock`
- Create: `crates/vox-core/benches/baseline.rs`
- Create: `docs/adr/00NN-criterion-and-testkit.md` (番号は `docs/adr/` の次の番号。 いまは 0025)
- Modify: `docs/tech-spec.md` (`## クレート構成`、`## テスト戦略`)、`docs/glossary.md` (ヌルテスト `null test`、合成信号 `synthetic signal` の行)

**ベンチマーク (グループと ID):**

| ID | 名前 | 測るもの | 入力 (測る範囲の外で 1 回だけ作る) |
| --- | --- | --- | --- |
| M1 | `load/wav_pcm16_stereo_48k_10min` | `vox_io::load_source` (ハッシュ、デコード、キャッシュの書き込み)。 毎回、空のキャッシュフォルダで始める (`iter_batched` の setup でキャッシュを消す) | 16 bit・ステレオ・48000 Hz・28,800,000 フレームの WAV (`noise` から作って一時フォルダに書く) |
| M2 | `peaks/stereo_48k_10min` | `vox_core::WaveformPeaks::build` | 57,600,000 個の f32 (`noise`) |
| M3 | `save/versions_{10,100,1000}_tracks_4`、`save/versions_100_tracks_16` | `vox_io::project::write_project` (同じフォルダに繰り返し書く) | 版ごとに 1 つのトラックの音量だけが違うドキュメントの列 |

- どのグループも `sample_size(10)`。 一時フォルダは `vox_testkit::TempDir`。 メモリマップ (`LoadOutcome` の中身) は一時フォルダより先に捨てる
- API の名前と引数は、`Cargo.lock` が固定する版の criterion と、vox-io・vox-core のソースで確かめる。 この表と違う形が要る場合は、測るものを変えずに合わせ、報告する

**ADR の内容:** `docs/adr/README.md` のテンプレートに従う (`- 対象クレート: criterion`)。 見本は `docs/adr/0013-*.md`。 確認した版、ソースのパス、使う API、feature を外した理由、推移依存のライセンスの結果を書く。 `## 決定` に、ベンチマークを CI で実行しない判断 (tech-spec の `## テスト戦略` の「CI で記録する」からの変更。 理由: 所要時間と、共有ランナーでは時間が安定しないこと) と、テスト専用のクレート vox-testkit を加えたこと (`## クレート構成` からの変更) を書く。 `deny.toml` の許可を増やす必要があれば、増やさずに止まって報告する。

**tech-spec:** `## クレート構成` の表に vox-testkit (責務: テストとベンチマークが使う合成信号と WAV の組み立て。 依存してよいもの: なし。 開発用の依存としてだけ使う) を加え、箇条書きに「vox-app は vox-core のみ」の例外 (開発用の依存の vox-testkit) を書く。 `## テスト戦略` のヌルテストの行を「ファイルの読み込みからエンジンの出力までを通し、元のサンプルとビット一致するか (書き出しは Phase 3)」に、性能の行を「criterion のベンチマークを手元で実行し、結果を `docs/thoughts/` に記録する (CI では実行しない)」に改め、単体テストの行に、合成信号は vox-testkit の共有部品を使うことを加える。

- [ ] **Step 1: criterion を加え、`cargo deny check licenses` が成功することを確かめる**
- [ ] **Step 2: `baseline.rs` を書き、`cargo bench -p vox-core --bench baseline` が最後まで動くことを確かめる** (時間の出力を報告に貼る)
- [ ] **Step 3: ADR と文書を書く**。 V3・V7・V8 が期待どおり
- [ ] **Step 4: コミット** — `test: criterion のベンチマーク (読み込み・波形ピーク・保存) を加える`

### Task 5 (オーケストレーター): M3 の記録と最終の検証

- [ ] V6 を自分で実行し、M3 の大きさごとの時間と測った環境を `docs/thoughts/2026-12-11-f018-save-benchmark.md` に記録してコミットする (B3)
- [ ] V1〜V8 を実行する
