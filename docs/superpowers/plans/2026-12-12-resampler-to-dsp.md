# リサンプラーの本体を vox-dsp へ移す 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** vox-engine の `Resampler` のうち rubato を包む部分を vox-dsp の `StreamResampler` へ移し、音 (出力のビット列) を変えずにリサンプラーと入力の境界を決める。

**Architecture:** vox-dsp に `StreamResampler` (方式の選択、遅延、入力のバッファ、出力の 1 ブロック、ブロックごとの処理、遅延の分の破棄、初期化) を置く。 入力は呼び出し側のクロージャ `fill` が入力のバッファに書き込み、出力はクロージャ `emit` に出力のブロックの一部を渡す。 vox-engine の `Resampler` は `StreamResampler` を 1 つ持ち、再生位置との対応 (`next_source`・`next_out`・`started`)、トラックの入力の読み出し、左右の係数を掛けて足す処理を受け持つ。 移す前に、移す前の出力のハッシュを literal で固定するテストを入れ (Task 1)、移した後も同じハッシュになることで RS1 を確かめる。

**Tech Stack:** Rust (edition 2024)、rubato 5.1.0、assert_no_alloc

**Spec:** `docs/superpowers/specs/2026-12-12-f045-resampler-to-dsp.md` (Issue #98、design doc `docs/superpowers/specs/2026-12-12-phase2-render-foundation-design.md` の合意要件 12)

## Global Constraints

- 方式の選び方、ブロックの大きさ、遅延の値、sinc 補間のパラメーター、入力のバッファの大きさ (1 チャンネルあたり 790528 フレーム) は変えない。 rubato の API の引数と呼び出しの順も変えない
- vox-engine の公開 API は変えない: `Resampler::new`・`latency_frames`・`input_capacity_frames`、`ResamplerDelivery`、`INPUT_BUFFER_FRAMES` (同じ名前・同じ意味で `vox_engine::` から使える)。 vox-core のコードは変えない
- オーディオコールバックの中で呼ぶ処理 (ブロックの処理、出力の破棄、初期化) はメモリの確保・解放をしない。 確保は `StreamResampler::new` だけ
- vox-dsp の `[dependencies]` は rustfft・realfft・rubato だけ。 vox-engine の `[dependencies]` から rubato を外し、vox-dsp を加える。 新しい ADR は書かない
- 既存のテスト (vox-engine の `engine/resample_tests.rs`・`engine/realtime_tests.rs`・`engine/mix_tests.rs`、vox-core の再生のテスト) の期待値は変えない。 これらのファイルは変更しない
- テストの期待値は literal で書く (本番コードの関数で計算しない)。 境界を持つ振る舞いは境界の両側で確かめる

## 実装計画で決めること への答え

- **部品の名前と分け方:** vox-dsp の `pub struct StreamResampler` (`crates/vox-dsp/src/resample.rs`)。 フィールドの割り振りは次のとおり
  - `StreamResampler` (vox-dsp): `kernel`、`uses_fft`、`channels`、`block_out`、`delay`、`input`、`input_capacity`、`staging`、`staged_start`、`staged_len`、`to_discard`。 `FftPlan`・`gcd`・定数 (`TARGET_INPUT_BLOCK_FRAMES`・`MIN_BLOCK_FRAMES`・`MAX_CALLBACK_FRAMES` (名前は `MAX_OUTPUT_FRAMES_PER_CALL` に改め、値 16384)・`ASYNC_*`) も vox-dsp へ移す
  - `Resampler` (vox-engine): `core: StreamResampler`、`next_source`、`next_out`、`started`、`#[cfg(test)] serial`
  - `INPUT_BUFFER_FRAMES` は vox-dsp に `pub const INPUT_BUFFER_FRAMES: usize = 790_528;` として移し、vox-engine は `pub use vox_dsp::INPUT_BUFFER_FRAMES;` で同じ名前で公開し続ける (方式の選択は今と同じく、渡された容量ではなくこの定数で判定する)
  - `ResampleError` は vox-dsp に移す (`pub struct ResampleError;`、`Debug, Clone, Copy, PartialEq, Eq`)。 vox-engine は `vox_dsp::ResampleError` を内部で使う (今も vox-engine の公開 API ではない)
- **入力の受け取り方:** 入力を書き込む口 (クロージャ)。 `StreamResampler` が入力のバッファのうち次のブロックの範囲を `fill(dst, frames)` に渡し、呼び出し側がそこへ書く。 スライスで受け取る形にしないのは、入力の位置 (`next_source`) と開始位置補正・フェードの読み出しが呼び出し側にあり、コピーを 1 回増やさずに済むため
- **RS1 の移す前の出力:** 移す前のコミットで記録したハッシュと比べる (Task 1)。 移す前の実装をテストの中に残すと、rubato を vox-engine の dev-dependencies に残すことになり、RS4 の趣旨 (vox-engine は rubato に直接触れない) に反するため
- **vox-dsp に移す単体テスト:** 今の `resample.rs` の `tests` のうち、`Resampler` の値だけを見る 7 つ (`latency_is_half_of_the_output_block`、`input_needed_for_the_first_output_includes_the_latency_and_whole_blocks`、`largest_ratio_needs_787968_input_frames_for_16384_output_frames`、`every_common_rate_pair_fits_16384_output_frames_in_the_input_buffer`、`every_common_rate_pair_uses_the_fft_resampler`、`async_resampler_is_used_only_when_the_fft_blocks_exceed_the_input_buffer`、`async_resampler_latency_follows_the_sinc_filter_length`) を、`Resampler::new(a, b, c)` を `StreamResampler::new(a, b, c, INPUT_BUFFER_FRAMES)` に読み替えて移す。 期待値は変えない。 `TrackInput` を使う 3 つ (`input_buffer_holds_790528_frames_per_channel`、`async_resampler_fits_16384_output_frames_at_the_largest_ratio_in_the_input_buffer`、`async_resampler_delay_matches_the_position_of_a_step`) は vox-engine に残す
- **検証の手段:**

| ID | 手段 | 期待値 |
| --- | --- | --- |
| RS1 | `cargo test -p vox-engine resample::golden_tests` (Task 1 で作る) | Task 1 で記録した 189 個のハッシュが Task 2 の後も一致。 シークの後の出力が、作り直したリサンプラーと使い始め直したリサンプラーでビット単位で同じ |
| RS2 | `cargo test -p vox-dsp resample` (移した 7 つ) | 期待値 (literal) を変えずに成功。 境界 263509 Hz → 8000 Hz (固定比) と 263511 Hz → 8000 Hz (sinc 補間) を含む |
| RS3 | `cargo test -p vox-engine rt1_the_callback_never_allocates_or_frees` と `the_engine_runs_on_another_thread_and_takes_a_snapshot_without_allocating`。 Task 2 の Step 1 で、`rt1` の検査がリサンプルするトラック (`rs2_tracks` など) を含むことを確かめる。 含まなければ、Task 2 に、リサンプルするトラックを含む再生で `assert_no_alloc` の違反数が 0 であることを確かめるテストを新しい `crates/vox-engine/src/resample_alloc_tests.rs` に足す (Task 2 の Step 1) | 成功 |
| RS4 | `Get-Content crates/vox-dsp/Cargo.toml, crates/vox-engine/Cargo.toml`、`pwsh scripts/check-adr.ps1`、`cargo deny check licenses` | vox-dsp の `[dependencies]` は `realfft`・`rubato`・`rustfft` の 3 行、vox-engine の `[dependencies]` に `rubato` がなく `vox-dsp` がある。 check-adr の最後の行 `True`、`licenses ok` |
| RS5 | `cargo test --workspace` と `git diff origin/main...HEAD --stat -- crates/vox-engine/src/engine crates/vox-core` | `test result:` に FAILED がなく、diff の出力が空 |
| RS6 | Task 3 の Step 6 のコマンド | Task 3 に書く |

## Review Focus

- 使い始めの出力が出力のブロックより短い呼び出し (1 フレームだけ取り出す) → 出力のブロックの残りが次の呼び出しに持ち越され、移す前と同じ出力になる (Task 1 の手順の 1 フレームの呼び出しで固定)。 遅延が出力のブロックより長く、破棄が複数のブロックにまたがる組 (263511→10900、sinc 補間、遅延 41、ブロック 32) も同じ出力になる (Task 1 の表に含める)
- シークで予備に入れ替えた場合と、予備がなく同じリサンプラーを使い始め直した場合 → どちらも同じ出力 (Task 1 の `fresh` と `restart` の比較)
- 開始位置補正の前とフェードの区間を通る入力 → リサンプルの前に当てた値が移す前と同じ (Task 1 の入力の設定に補正 30 フレームとフェードイン 100 フレームを含める。 出力のレートが高い組でも、ハッシュに入れる区間に 0.0 でない出力が入る長さにする)
- モノラルのトラック → 左右に同じ値を足す処理が移す前と同じ (Task 1 のモノラルの 2 組)
- 入力のバッファに収まらない入力 → `Err(ResampleError)` を返し、vox-engine が `invalidate` する (既存の `extra_input_beyond_the_buffer_reports_a_resampler_input_overflow` で固定。 変更しない)

---

### Task 1: 移す前の出力をハッシュで固定するテスト

**Files:**
- Create: `crates/vox-engine/src/resample_golden_tests.rs`
- Modify: `crates/vox-engine/src/resample.rs` (末尾に `#[cfg(test)] #[path = "resample_golden_tests.rs"] mod golden_tests;` の 1 行を足すだけ。 本番コードは変えない)

**Interfaces:**
- Consumes: 今の `Resampler::new`、`Resampler::start(out_frame, source_frame)`、`Resampler::render_add(&TrackInput, frames, out)` (private。 子のモジュールから `super::` で使う)、`crate::snapshot::{TrackInput, TrackMix, scale_rounded}`、`vox_model::{FrameCount, FrameOffset}`
- Produces: `golden_tests` モジュールと、189 個の literal のハッシュの表 `GOLDEN`。 Task 2 はこのファイルを変えない

- [ ] **Step 1: テストを書く**

テストの組み立て (テストのコードなので本体を示す。 ハッシュの値だけは Step 3 で埋める):

- ハッシュは FNV-1a 64 (`offset basis 0xcbf2_9ce4_8422_2325`、`prime 0x0000_0100_0000_01b3`) を、出力の各サンプルの `f32::to_bits()` の 4 バイト (little-endian) に順に当てる
- 入力: トラックのレート `tr` ごとに 400000 フレームの信号を作る。 左 `n` 番目 = `(0.5 * (2π·440·n/tr).sin()) as f32`、右 = `(0.25 * (2π·660·n/tr).sin() + 0.1 * (2π·97·n/tr).cos()) as f32` (`f64` で計算)。 モノラルは左だけ
- `TrackInput::new(&samples, channels, 400_000, mix)`。 `mix = TrackMix::new(-6.0, 0.25, true, FrameCount(100), FrameCount(5000), FrameOffset(30))` (補正とフェードインは、出力のレートがトラックの 48 倍の組でも、使い始めの 5120 フレームの出力 (トラックの時間で約 107 フレーム) の中に 0.0 でない出力が入る長さ)
- 1 組の手順 (`fn run(tr, or, channels) -> (u64, Vec<f32>, Vec<f32>)`):
  1. `let mut r = Resampler::new(tr, or, channels); r.start(0, 0);`
  2. `render_add` を 1 フレーム、1023 フレーム、4096 フレームの順に呼ぶ。 各呼び出しの `out` は `vec![0.0; frames * 2]` で、3 つの `out` をこの順にハッシュへ入れる
  3. シークの先は、トラックの時間で 2000 フレーム目 (補正とフェードの後ろ) に当たる出力のフレームにする: `let seek = scale_rounded(2000, or, tr); let source = scale_rounded(seek, tr, or); r.start(seek, source);` (予備のない使い始め直し) で 2000 フレーム。 `out` をハッシュへ入れ、`restart` として返す
  4. `let mut fresh = Resampler::new(tr, or, channels); fresh.start(seek, source);` (予備への入れ替えと同じ) で 2000 フレーム。 `out` を `fresh` として返す (ハッシュには入れない)
  5. 手順 2 の 3 つの出力を合わせたものと `restart` のそれぞれに、0.0 でないサンプルが 1 つ以上あることを `assert!` で確かめる (メッセージに組を入れる)
- 組: `COMMON_RATES` (14 個: 8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000, 352800, 384000) の、同じレートを除く 182 組をステレオで。 加えて固定比と sinc 補間の境界の 4 組 (263509→8000、263511→8000、383999→8000、383999→8001) をステレオで。 加えて遅延が出力のブロックより長い sinc 補間の 1 組 (263511→10900) をステレオで。 加えてモノラルの 2 組 (44100→48000、383999→8000)。 計 189 組
- `GOLDEN: [(u32, u32, u16, u64); 189]` は (トラックのレート, 出力のレート, チャンネル数, ハッシュ)

テスト:

```rust
// 189 組の `run` を 1 回ずつで済ませるため、ハッシュとシークの比較を 1 つのテストで行う。
#[test]
fn output_bits_match_the_recorded_hashes_and_a_fresh_resampler_matches_a_restarted_one() {
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    for &(tr, or, channels, expected) in GOLDEN.iter() {
        let (hash, restart, fresh) = run(tr, or, channels);
        assert_eq!(hash, expected, "{tr} -> {or}, {channels} ch");
        assert_eq!(bits(&restart), bits(&fresh), "{tr} -> {or}, {channels} ch");
    }
}

#[test]
fn the_golden_table_covers_189_pairs_with_the_boundary_pairs() {
    assert_eq!(GOLDEN.len(), 189);
    for pair in [(263_509, 8000, 2), (263_511, 8000, 2), (383_999, 8000, 2), (383_999, 8001, 2), (263_511, 10_900, 2), (44100, 48000, 1), (383_999, 8000, 1)] {
        assert!(GOLDEN.iter().any(|&(a, b, c, _)| (a, b, c) == pair), "{pair:?}");
    }
}
```

- [ ] **Step 2: ハッシュを 0 にして失敗を確かめる**

`GOLDEN` の 189 行のハッシュを `0` にして `cargo test -p vox-engine resample::golden_tests` を実行する。 期待: `output_bits_match_the_recorded_hashes_and_a_fresh_resampler_matches_a_restarted_one` がハッシュの assert で FAIL、`the_golden_table_covers_189_pairs_with_the_boundary_pairs` は PASS

- [ ] **Step 3: 移す前の実装で得た値を literal で書き込む**

一時的に `run` の結果を表の形で出力する (`println!` と `--nocapture`) か、assert の失敗のメッセージから読み、189 行の `0` を実際の値に置き換える。 一時的な出力のコードは残さない。 これは移す前の実装の出力を記録するもので、Task 2 の後の実装と比べるための期待値である (Task 2 の前のコミットで記録することが要件)

- [ ] **Step 4: 成功を確かめる**

Run: `cargo test -p vox-engine resample::golden_tests` → 2 passed。 モジュールの説明に、ハッシュは rubato・rustfft の版と CPU の SIMD の経路 (実行時に選ばれる) に依存し、依存を更新したときは取り直しが要ることを書く。 `cargo clippy -p vox-engine --all-targets -- -D warnings` → 警告なし

- [ ] **Step 5: コミット**

```powershell
git add crates/vox-engine/src/resample_golden_tests.rs crates/vox-engine/src/resample.rs
git commit -m "test: リサンプラーを vox-dsp へ移す前の出力をハッシュで固定する"
```

### Task 2: `StreamResampler` を vox-dsp に作り、vox-engine の `Resampler` をそれで組み直す

**Files:**
- Create: `crates/vox-dsp/src/resample.rs`
- Modify: `crates/vox-dsp/src/lib.rs` (モジュールと `pub use resample::{INPUT_BUFFER_FRAMES, ResampleError, StreamResampler};`、冒頭のドキュメントの依存の記述に rubato とリサンプラーを足す)
- Modify: `crates/vox-dsp/Cargo.toml` (`rubato = "5.1.0"` を `[dependencies]` に足す。 `description` にリサンプラーを足す)
- Modify: `crates/vox-engine/Cargo.toml` (`[dependencies]` から `rubato` を外し、`vox-dsp = { path = "../vox-dsp" }` を足す)
- Modify: `crates/vox-engine/src/resample.rs`
- Modify: `crates/vox-engine/src/lib.rs` (`INPUT_BUFFER_FRAMES` の再公開の出どころだけ)
- Modify: `crates/vox-engine/src/mixer.rs` (`ResampleError` の import だけ)
- 変えない: `crates/vox-engine/src/resample_golden_tests.rs`、`crates/vox-engine/src/engine/` の下、`crates/vox-core/`

**Interfaces:**
- Consumes: Task 1 の `golden_tests` (変えずに通す)
- Produces (vox-dsp の公開 API):

```rust
pub const INPUT_BUFFER_FRAMES: usize = 790_528;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResampleError;

pub struct StreamResampler { /* `実装計画で決めること への答え` のフィールド */ }

impl StreamResampler {
    /// 0 のレートとチャンネル数は 1 として扱う。 入力のバッファ (input_capacity_frames × channels) と
    /// 出力の 1 ブロックをここで確保する。 方式の選択は `INPUT_BUFFER_FRAMES` で判定する (容量に依らない)。
    pub fn new(source_rate: u32, target_rate: u32, channels: u16, input_capacity_frames: usize) -> StreamResampler;
    pub fn latency_frames(&self) -> usize;
    pub fn input_capacity_frames(&self) -> usize;
    pub fn channels(&self) -> usize;
    /// 固定比 (`Fft`) なら true、sinc 補間 (`Async`) なら false。
    pub fn uses_fft(&self) -> bool;
    /// 内部の状態を初期化し、遅延の分の出力を捨て直す (rubato の `reset`、持ち越しの破棄、`to_discard = delay`)。
    pub fn reset(&mut self);
    /// `frames` フレームの出力を作る。 入力のブロックが要るたびに `fill(dst, n)` を呼ぶ
    /// (`dst` は入力のバッファの次の `n × channels` サンプル。 呼び出し側が書く)。 出力は、捨てる遅延を除いて、
    /// 連続する区間ごとに `emit(offset, samples)` で渡す (`offset` はこの呼び出しの中の出力のフレーム番号、
    /// `samples` はインターリーブの `taken × channels` サンプル)。 入力がバッファに収まらなければ
    /// `Err(ResampleError)`。 メモリの確保・解放をしない。
    pub fn render<F, E>(&mut self, frames: usize, fill: F, emit: E) -> Result<(), ResampleError>
    where
        F: FnMut(&mut [f32], usize),
        E: FnMut(usize, &[f32]);
}
```

`#[cfg(test)] pub(crate) fn input_frames_for(&self, output_frames: usize) -> usize` を vox-dsp に置く (移すテストが使う)。

- [ ] **Step 1: RS3 の検査の範囲を確かめる**

`crates/vox-engine/src/engine/realtime_tests.rs` の `rt1_the_callback_never_allocates_or_frees` が、出力と違うレートのトラックを再生していることを読んで確かめる。 含まない場合だけ、`resample_golden_tests.rs` ではなく新しい `crates/vox-engine/src/resample_alloc_tests.rs` (`resample.rs` に `#[cfg(test)] #[path = ...] mod alloc_tests;`) に、44100 Hz のトラックを 48000 Hz で `Engine` に再生させ、`assert_no_alloc` の違反数が 0 であるテストを足す (書き方は `rt1` に倣う)

- [ ] **Step 2: vox-dsp に移すテストを書き、失敗を確かめる**

`crates/vox-dsp/src/resample.rs` に、`実装計画で決めること への答え` の 7 つのテストを `StreamResampler::new(a, b, c, INPUT_BUFFER_FRAMES)` に読み替えて書く (期待値はそのまま)。 `COMMON_RATES` もテストの中に移す。 加えて:

```rust
#[test]
fn input_buffer_constant_is_790528_frames_per_channel() {
    assert_eq!(INPUT_BUFFER_FRAMES, 790_528);
    assert_eq!(StreamResampler::new(44100, 48000, 2, INPUT_BUFFER_FRAMES).input_capacity_frames(), 790_528);
}

#[test]
fn render_skips_the_latency_and_hands_over_contiguous_output() {
    // 44100 → 48000 (入力のブロック 294、出力のブロック 320、遅延 160)。 入力はすべて 0.0。
    let mut r = StreamResampler::new(44100, 48000, 1, INPUT_BUFFER_FRAMES);
    let mut requested = Vec::new();
    let mut emitted = Vec::new();
    r.render(200, |dst, n| { requested.push(n); dst.fill(0.0); }, |offset, s| emitted.push((offset, s.len()))).unwrap();
    // 遅延 160 + 200 = 360 フレームには 2 ブロック (入力 294 × 2) が要る。
    assert_eq!(requested, vec![294, 294]);
    // 1 ブロック目の残り 160 フレームと、2 ブロック目の先頭 40 フレーム。
    assert_eq!(emitted, vec![(0, 160), (160, 40)]);
}

#[test]
fn render_fails_when_the_input_does_not_fit_the_buffer() {
    // 入力のバッファ 293 フレームは、1 ブロック (294) に 1 フレーム足りない。 294 なら収まる。
    let mut small = StreamResampler::new(44100, 48000, 1, 293);
    assert_eq!(small.render(1, |d, _| d.fill(0.0), |_, _| {}), Err(ResampleError));
    let mut exact = StreamResampler::new(44100, 48000, 1, 294);
    assert_eq!(exact.render(1, |d, _| d.fill(0.0), |_, _| {}), Ok(()));
}
```

Run: `cargo test -p vox-dsp resample` → コンパイルエラー (`StreamResampler` がない) で失敗

- [ ] **Step 3: `StreamResampler` を実装する**

今の `Resampler::with_input_capacity` の生成の部分と `render_add` のブロックの処理・破棄の部分を移す。 `render` のループは今の `render_add` と同じ順 (入力の要求 → `process_into_buffer` → 破棄 → 取り出し) とし、`render_add` の内側の左右の係数のループの代わりに `emit(produced, &staging[staged_start * channels..(staged_start + taken) * channels])` を呼ぶ。 `reset` は今の `start` の `kernel.reset()`・`staged_start = 0`・`staged_len = 0`・`to_discard = delay` の部分。 `#![allow(clippy::vec_box)]` は vox-engine に残す

- [ ] **Step 4: vox-engine の `Resampler` を組み直す**

- `Resampler` のフィールドを `core: StreamResampler`、`next_source`、`next_out`、`started`、`#[cfg(test)] serial` にする
- `new`・`with_input_capacity` は `StreamResampler::new(track_rate, output_rate, channels, input_frames)` を呼ぶ。 `latency_frames`・`input_capacity_frames`・`channels`・`uses_fft` (`#[cfg(test)]`) は `core` に委ねる。 `input_frames_for` は vox-engine から消す (使うテストは vox-dsp へ移った)
- `start` は `self.core.reset()` と `next_source`・`next_out`・`started` の設定
- `render_add` は `self.core.render(frames, fill, emit)` を呼ぶ。 `fill` は `|dst, n| { input_source.fill(dst, *next_source, n); *next_source += n as u64; }` (`next_source` は `&mut self.next_source` を先に借りておく)。 `emit` は今の左右の係数のループ (`left * left_gain` を `out[(produced + index) * 2]` に足す、モノラルは左を右にも使う) をそのまま `offset` を `produced` として行う。 成功したら `next_out += frames`
- 移したテスト 7 つを vox-engine の `tests` から消す。 残す 3 つは変えない (`resampler.next_source` は残るフィールドなのでそのまま通る)
- `lib.rs` の `pub use resample::{INPUT_BUFFER_FRAMES, Resampler, ResamplerDelivery};` を `pub use resample::{Resampler, ResamplerDelivery};` と `pub use vox_dsp::INPUT_BUFFER_FRAMES;` にする (`resample.rs` の中では `use vox_dsp::{INPUT_BUFFER_FRAMES, ResampleError, StreamResampler};`)
- `mixer.rs` の `use crate::resample::{ResampleError, ResamplerBank};` を `use crate::resample::ResamplerBank;` と `use vox_dsp::ResampleError;` にする
- `Cargo.toml` の変更 (Files のとおり)

- [ ] **Step 5: 成功を確かめる**

Run: `cargo test -p vox-dsp`、`cargo test -p vox-engine`、`cargo test -p vox-core` → すべて `test result: ok`。 `resample::golden_tests` の 2 つが Task 1 のハッシュのまま通る

- [ ] **Step 6: RS3〜RS5 を確かめる**

`実装計画で決めること への答え` の表の RS3・RS4・RS5 のコマンドを実行し、期待値と照らす。 `cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` も通す

- [ ] **Step 7: コミット**

```powershell
git add crates/vox-dsp crates/vox-engine Cargo.lock
git commit -m "refactor: リサンプラーの本体を vox-dsp の StreamResampler へ移す"
```

### Task 3: 文書を合わせる (RS6)

**Files:**
- Modify: `docs/spec.md` (`## トラックと再生`)
- Modify: `docs/adr/0009-resampler-location.md`、`docs/adr/0008-engine-rubato.md` (追記)
- Modify: `docs/tech-spec.md` (`## クレート構成` の表の vox-dsp・vox-engine の行と、「リサンプルは、round 1 では…」の段落)
- Modify: `docs/glossary.md` (`Resampler` の行と、`StreamResampler` の行の追加)

- [ ] **Step 1:** `docs/spec.md` の `## トラックと再生` の末尾に 2 つの箇条を足す
  - 「「ビット単位で同一」(CLAUDE.md の原則 2) は、トラックの音源と出力のサンプルレートが同じ場合の保証である。 サンプルレートが違う場合は、再生時に 1 回だけリサンプルする。」
  - 「Phase 6 でマスター処理を入れるまで、トラックの足し合わせにリミッターを入れない。」
- [ ] **Step 2:** ADR 0009 の末尾に `## 追記 (2026-12-12、f045)` の節を足す: round 2 の f045 で rubato を包む部分 (`StreamResampler`: 方式の選択、遅延、入力のバッファと出力の 1 ブロック、ブロックの処理、遅延の破棄、初期化) を vox-dsp へ移したこと、vox-engine に残したもの (再生位置との対応、トラックの入力の読み出し、左右の係数を掛けて足す処理、`ResamplerDelivery`・`ResamplerBank`・予備・回収スレッドへの手放し)、vox-engine が vox-dsp に依存すること
- [ ] **Step 3:** ADR 0008 の末尾に `## 追記 (2026-12-12、f045)` の節を足す: rubato を直接の依存に持つクレートが vox-engine から vox-dsp に変わったこと (版 5.1.0 と、使う API は変わらない)
- [ ] **Step 4:** `docs/tech-spec.md`
  - `## クレート構成` の表の vox-dsp の「依存してよいもの」を `rustfft、realfft、rubato` に、vox-engine の行を `vox-model、vox-dsp、cpal、arc-swap、rtrb、assert_no_alloc` にする
  - 「リサンプルは、round 1 では vox-engine の内部…」の段落を、「リサンプラーの本体 (`StreamResampler`。 rubato の方式の選択、遅延、入力のバッファと出力のブロック、ブロックの処理) は vox-dsp に置く。 vox-engine の `Resampler` は、再生位置との対応、トラックの入力の読み出し (開始位置補正とフェード)、左右の係数を掛けて出力に足す処理と、受け渡し (`ResamplerDelivery`・`ResamplerBank`) を受け持つ ([ADR 0009](adr/0009-resampler-location.md))。」に改める
- [ ] **Step 5:** `docs/glossary.md` の `Resampler` の行の説明を「トラックのサンプルレートを出力のサンプルレートに変換する、再生位置を持つ処理 (vox-engine)。 本体は `StreamResampler`」にし、その下に `| リサンプラーの本体 | `StreamResampler` | rubato を包み、入力のブロックを出力のブロックに変換する部品 (vox-dsp)。 遅延の分の出力を捨てる |` の行を足す
- [ ] **Step 6: 確かめる**

```powershell
Select-String -Path docs/spec.md -Pattern 'サンプルレートが同じ場合の保証|リミッターを入れない'
Select-String -Path docs/adr/0009-resampler-location.md,docs/adr/0008-engine-rubato.md -Pattern 'f045'
Select-String -Path docs/tech-spec.md -Pattern 'rustfft、realfft、rubato|vox-model、vox-dsp、cpal、arc-swap、rtrb、assert_no_alloc|round 1 では vox-engine の内部'
Select-String -Path docs/glossary.md -Pattern 'StreamResampler'
```

期待: 1 行目は 2 行 (spec.md の `## トラックと再生` の中)。 2 行目は両方の ADR に 1 行以上。 3 行目は表の 2 行だけで、「round 1 では vox-engine の内部」は出力されない。 4 行目は 2 行。 加えて tech-spec の 2 行の依存が、`crates/vox-dsp/Cargo.toml` と `crates/vox-engine/Cargo.toml` の `[dependencies]` のクレート名の集合と一致することを目で確かめる

- [ ] **Step 7: コミット**

```powershell
git add docs/spec.md docs/adr/0009-resampler-location.md docs/adr/0008-engine-rubato.md docs/tech-spec.md docs/glossary.md
git commit -m "docs: リサンプラーを vox-dsp へ移したことを仕様・ADR・用語集に反映する"
```
