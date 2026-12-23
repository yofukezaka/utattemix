# 再生用の変換の入力の上限 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `StreamResampler` が、どのサンプル (NaN と ±∞ を含む) を渡されても panic せず、有限でない値を出さないようにする (#316)。

**Architecture:** `StreamResampler::render` の中で、`fill` が入力のブロックを書いた直後、rubato に渡す前に、そのブロックの全サンプルを `bound_sample` で直す。 `Fft` と `Async` はこの後で分かれるので、1 か所で両方に効く。

**Tech Stack:** Rust、rubato 5.1.0 (版は変えない)

**Spec:** [f165](../specs/2026-12-23-f165-resampler-input-limit.md)、[design doc](../specs/2026-12-23-resampler-limit-and-crate-diagram-design.md)

## Global Constraints

- 値の扱い: 有限で ±65536 以内 (ちょうどを含む) はビット単位でそのまま。 有限で 65536 より大きい / −65536 より小さい値は 65536 / −65536。 NaN、+∞、−∞ は 0
- 全チャンネルと、`Fft`・`Async` の両方の経路に当てる
- `render` の中でメモリの確保と解放、ログの出力をしない。 `StreamResampler` の公開の関数の形は変えない
- 読み込み (vox-io)、`resample_karaoke` の処理と結果、変換を通らないトラックの音は変えない
- 既存のテストの期待値を変えない。 依存を変えない
- 次には触らない (別のセッションが作業中): `crates/vox-model/src/time_map/`、`crates/vox-render` の `time_plan.rs`・`time_render.rs`・`time_key.rs`、`crates/vox-core/tests/time_rendering_quality.rs`
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない

## Review Focus

- 1 回の `render` で 2 つ目以降のブロックに大きい値がある: 直されて panic しない (R1 のテストが 4096 フレームを 8 回取り出すので通る)
- ステレオの右だけに大きい値がある: 左の出力が変わらない (R2 のテスト)
- 大きい値の後に続くふつうの音: 履歴に残った値で panic せず、出力が有限のまま続く (R1 の `loud_samples_do_not_poison_the_following_audio`)
- −0.0 と非正規化数: 符号と値が残る (`bound_sample` のテスト)

## 実装計画で決めること

| 項目 | 決定 |
| --- | --- |
| 処理と定数の置き場所 | `crates/vox-dsp/src/resample.rs` に、公開の定数 `RESAMPLER_INPUT_LIMIT` と、非公開の関数 `bound_sample` を置く。 `karaoke.rs` は自前の `SAMPLE_LIMIT` をやめて `RESAMPLER_INPUT_LIMIT` を参照する。 同じ根拠の値を 2 か所に持たないためである。 `karaoke.rs` の処理は残す (12 kHz の入力は変換を通らない)。 コメントは、その理由に直す |
| R3 の比べ方 | 直す前の実装で得た出力の FNV-1a 64 のハッシュを literal で持つ (`resample_golden_tests.rs` と同じやり方)。 入力は ±上限ちょうどまでの値、−0.0、非正規化数を含める |
| 実機のアプリでの確認 | しない。 エンジンを通した再生のテスト (R4) が、コールバックと同じ `Engine::process` を通る。 振幅 65536 の音を実機で鳴らすと、耳と機器を傷めるおそれがある |
| 具体値とテストの置き場所 | Task 1 のとおり。 R1〜R3 は `crates/vox-dsp/src/resample.rs` の `tests`、R4 は `crates/vox-engine/src/engine/resample_tests.rs`、R5 は既存のテスト |

---

### Task 1: 変換の入力の値を収める

**Files:**
- Modify: `crates/vox-dsp/src/resample.rs`、`crates/vox-dsp/src/lib.rs` (再公開)
- Modify: `crates/vox-analysis/src/karaoke.rs` (定数の参照とコメントだけ)
- Test: `crates/vox-dsp/src/resample.rs` の `tests`、`crates/vox-engine/src/engine/resample_tests.rs`
- Modify: `docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/0008-engine-rubato.md`

**Interfaces:**
- Produces: `pub const RESAMPLER_INPUT_LIMIT: f32 = 65_536.0;` (vox-dsp から再公開)、`fn bound_sample(sample: f32) -> f32` (非公開)

- [ ] **Step 1: 直す前の出力を記録する (R3)**

vox-dsp の `tests` に `audio_within_the_limit_is_bit_identical_to_the_recorded_output` を書く。 直す前の実装で実行してハッシュを literal にし、本番コードを変えないまま成功することを確かめる。

- 組: `(44100, 48000)`、`(48000, 44100)`、`(44101, 48000)`、`(383_999, 8000)`。 ステレオ
- 入力 (フレーム `n`): 左は、周期 8 で `[0.25, -1.0, 1.5, -32768.0, 65536.0, -65536.0, -0.0, f32::from_bits(1)]`、右は `1000.0 * sin(2π·440·n/入力のレート)` を `f32` にしたもの
- 4096 フレームの `render` を 2 回。 出力の `to_bits()` の little-endian のバイトに FNV-1a 64 (`0xcbf2_9ce4_8422_2325`、`0x0000_0100_0000_01b3`) を順に当てる
- 出力に 0.0 でない値があることも確かめる

- [ ] **Step 2: 失敗するテストを書く (R1、R2、R4)**

`bound_sample` は、まず `sample` をそのまま返すスタブとし、`render` からは呼ばない。

vox-dsp の `tests`:

```rust
#[test]
fn bound_sample_keeps_values_within_the_limit_and_bounds_the_rest() {
    let above = f32::from_bits(65_536.0_f32.to_bits() + 1); // 65536 の次の f32
    for (input, expected) in [
        (0.0_f32, 0.0_f32),
        (-0.0, -0.0),
        (f32::from_bits(1), f32::from_bits(1)),
        (1.5, 1.5),
        (-32_768.0, -32_768.0),
        (65_536.0, 65_536.0),
        (-65_536.0, -65_536.0),
        (above, 65_536.0),
        (-above, -65_536.0),
        (f32::MAX, 65_536.0),
        (f32::MIN, -65_536.0),
        (f32::NAN, 0.0),
        (f32::INFINITY, 0.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(bound_sample(input).to_bits(), expected.to_bits(), "{input}");
    }
}
```

- `extreme_samples_never_panic_and_the_output_is_finite` (R1): Step 1 の 4 組、モノラル。 `Fft` の 3 組は `uses_fft()` が `true`、383999→8000 は `false` であることも確かめる。 入力は、50 サンプルごとに符号の変わる振幅 `65536.0`・`1e37`・`1e38`・`f32::MAX` の矩形波と、一定の NaN・+∞・−∞。 4096 フレームを 8 回取り出す。 直す前は rubato が panic するので、取り出す処理を `std::panic::catch_unwind` (`AssertUnwindSafe`) で包み、panic しないことを `assert!` で確かめる。 次に、出力がすべて有限であることを確かめる
- `loud_samples_do_not_poison_the_following_audio` (R1): 44100→48000 と 383999→8000、モノラル。 最初の 4096 フレームの入力は振幅 1e38 の矩形波、その後の入力は 0.5 の一定の値。 panic せず、出力がすべて有限で、最後の 1000 フレームが 0.49 以上 0.51 以下になる
- `out_of_range_samples_sound_like_the_bounded_samples` (R2): 44100→48000 と 383999→8000、ステレオ。 左の入力は周期 8 で `[0.5, above, -above, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e38, -65536.0]`、右は 440 Hz、振幅 0.5 の正弦波。 比べる相手の左は、手で直した `[0.5, 65536.0, -65536.0, 0.0, 0.0, 0.0, 65536.0, -65536.0]`。 4096 フレームの出力がビット単位で同じであることを確かめる。 左右を入れ替えた入力でも確かめる。 右の出力が、左をすべて 0.0 にしたときの右の出力とビット単位で同じことも確かめる (`Fft` と `Async` は、チャンネルごとに独立に計算する)

vox-engine の `resample_tests.rs`:

- `extreme_samples_in_a_resampled_track_never_panic_the_callback` (R4): `Rig::new(48000, ...)` に、44100 Hz・モノラル・44100 フレームの、50 サンプルごとに符号の変わる振幅 1e38 の矩形波のトラックを 1 つ置き、`play(0)` の後に 4096 フレームを 8 回読む。 `catch_unwind` で包み、panic しないことを `assert!` で確かめ、出力がすべて有限で、0.0 でない値があることを確かめる。 コールバックの中の確保と解放は `Rig::callback` が数えて失敗させる

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p vox-dsp resample` と `cargo test -p vox-engine extreme_samples`
Expected: Step 2 のテストがすべてアサーションで失敗し、Step 1 のテストと既存のテストは成功する。

- [ ] **Step 4: 実装する**

`bound_sample` を値の扱いのとおりに実装し、`render` の `fill` の直後に、`fill` に渡したのと同じ範囲の全サンプルに当てる。 `render` の説明のコメントに、入力の値を収めることと規則を書く。 `RESAMPLER_INPUT_LIMIT` のコメントに、rubato が panic する理由と、65536 の根拠 (design doc の `### 65536 で足りる理由`) を書く。 `karaoke.rs` は、`SAMPLE_LIMIT` を消して `RESAMPLER_INPUT_LIMIT` を使い、12 kHz の入力は変換を通らないので自前で収めることをコメントに書く。

- [ ] **Step 5: 成功を確かめる (R1〜R5)**

Run: `cargo test -p vox-dsp`、`cargo test -p vox-engine`、`cargo test -p vox-analysis`、`cargo test -p vox-io`
Expected: すべて成功し、既存の期待値は変わっていない。

- [ ] **Step 6: 文書を直す (R6)**

- `docs/tech-spec.md` の `## クレート構成` の「リサンプラーの本体」の項目: `StreamResampler::render` が rubato に渡す前に入力の値を収めることと、その規則を加える。 `## 全体構成` には触らない
- `docs/glossary.md` の「リサンプラーの本体」の行: 入力の値を ±65536 に収め、有限でない値を 0 にすることを加える
- `docs/adr/0008-engine-rubato.md`: 本文は書き換えず、末尾に `## 追記 (2026-12-23、f165)` を置く。 rubato 5.1.0 が極端に大きい値で panic すること (`src/synchro.rs` 179〜185 行の `unwrap`)、入力の側で避けること、上限の値と理由を書く。 測った範囲 (186 組、3 つの波形、振幅ごとの結果) と、見積もり (ほかの組と波形) を書き分ける。 事実は design doc の `### 変換の panic (#316)` と `### 65536 で足りる理由` から写す

Run: `pwsh scripts/check-adr.ps1`
Expected: 合格する。

- [ ] **Step 7: 全体を確かめてコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
Expected: どちらも指摘なし。

`fix: 極端に大きいサンプルでサンプルレートの変換が panic しないようにする (#316)` でコミットする。
