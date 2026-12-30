//! ストリーム向けのリサンプラー。
//!
//! `StreamResampler` は rubato の `Fft` (固定比の同期リサンプラー。 入力のブロックが入力のバッファに収まらない
//! レートの組だけ `Async` の sinc 補間) を包み、方式の選択、遅延、入力のバッファ、出力の 1 ブロック、
//! ブロックごとの処理、遅延の分の出力の破棄、初期化を受け持つ。 入力は呼び出し側のクロージャが入力の
//! バッファへ書き、出力は呼び出し側のクロージャへ連続する区間ごとに渡す。 再生位置との対応や、
//! 出力へ足す処理は呼び出し側が持つ。
//!
//! 生成 (`StreamResampler::new`) 以外の関数は、メモリの確保・解放をしない (オーディオコールバックの中で呼べる)。

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, Fft, FixedAsync, FixedSync, Indexing, Resampler as RubatoResampler,
    SincInterpolationParameters, WindowFunction,
};

/// 入力のバッファの大きさ (1 チャンネルあたりのフレーム数)。
///
/// 1 回のコールバックの最大のフレーム数 16384 に、レートの比の最大 48 (384000 Hz ÷ 8000 Hz) を掛けた
/// 786432 フレームに、遅延のために余分に要る入力の余裕 4096 フレームを足したもの。
pub const INPUT_BUFFER_FRAMES: usize = 790_528;

/// 変換の入力のサンプルの大きさの上限。 有限でも極端に大きい値 (1e38 など) を渡すと、rubato 5.1.0 の `Fft` が
/// 逆変換の結果の `unwrap` (`src/synchro.rs` 179〜185 行) で panic する。 和が `f32` の範囲を超えるためと
/// 考えられる (詳しくは ADR 0008 の追記)。 `Async` も、`f32::MAX` では有限でない値を出す。 rubato の側は
/// 直らないので、そういう値を渡さない。
///
/// 2^16 は、±1 を少し超える音も、16 bit 整数の尺度 (±32768) のまま書かれた音も変えない。 `Fft` の 1 ブロックの
/// 入力は `INPUT_BUFFER_FRAMES` フレーム以下なので、絶対値の和は約 5.2e10 以下で、フィルターは和が 1 になる
/// ように正規化され、変換の長さで割ってから使われるため、`f32` の最大 (約 3.4e38) まで 20 桁以上の差がある。
/// `Async` は最大 2048 フレームの積の和なので、さらに小さい。
pub const RESAMPLER_INPUT_LIMIT: f32 = 65_536.0;

/// 入力のブロック (最小の単位の整数倍) の大きさの目安。 rubato の既定の「サブチャンクの大きさ 256 フレーム
/// 前後」に合わせる。 小さいほど遅延と、使い始めに捨てる分の処理が小さい。
const TARGET_INPUT_BLOCK_FRAMES: usize = 256;

/// 出力のブロックの大きさの下限の目安。 rubato の遮断周波数の近似式 (`calculate_cutoff`) は、窓の長さ
/// 32 以上で使うことを前提にしている (rubato 5.1.0 の `src/windows.rs`)。 レートの比が大きいときは、
/// 小さい側のブロックをこの値以上にする。
const MIN_BLOCK_FRAMES: usize = 32;

/// 1 回の `render` で作る出力の最大のフレーム数。 `Fft` で足りるかどうかの判定に使う。
const MAX_OUTPUT_FRAMES_PER_CALL: usize = 16_384;

/// `Async` (sinc 補間) を使うときの、出力のブロックの大きさ。 ブロックの切り上げで余分に要る入力
/// (最大でブロック 1 つ分の入力) を小さくするために小さくする。
const ASYNC_OUTPUT_BLOCK_FRAMES: usize = 32;

/// `Async` を使うときの sinc フィルターの長さ (入力のフレーム数) の基準。 入力のレートが出力より高い
/// ときは、比に比例して長くする (遷移帯域を出力のナイキスト周波数に対して一定に保つため)。
const ASYNC_SINC_LEN: usize = 128;

/// sinc フィルターを長くする比の上限 (フィルターの長さの上限は `ASYNC_SINC_LEN × 16 = 2048`)。
/// 使い始めの区間でフィルターの長さの分だけ余分に入力が要るため、長くすると、レートの比が 48 のときに
/// 16384 フレームの出力に要る入力が `INPUT_BUFFER_FRAMES` に収まらなくなる。
const ASYNC_MAX_SINC_RATIO: f64 = 16.0;

/// `Async` の sinc フィルターの、1 サンプルあたりの中間点の数。
const ASYNC_OVERSAMPLING: usize = 128;

/// リサンプルの処理が失敗した。 リサンプラーに必要な入力が入力のバッファに収まらない場合と、
/// rubato が処理を断った場合 (起こらない) がある。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResampleError;

/// 有限でないサンプル (NaN と ±∞) は 0 にし、有限のサンプルは大きさを `RESAMPLER_INPUT_LIMIT` 以下にする。
/// 範囲内の値 (上限ちょうどを含む) は、ビット単位でそのまま返す。
fn bound_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-RESAMPLER_INPUT_LIMIT, RESAMPLER_INPUT_LIMIT)
    } else {
        0.0
    }
}

/// 入力のレートから出力のレートへの、ストリーム向けのリサンプラー。
pub struct StreamResampler {
    kernel: Box<dyn RubatoResampler<f32> + Send>,
    /// `Fft` (固定比。 整数の比で正確) なら `true`。 `Fft` では入力のブロックが収まらない組だけ `Async`。
    uses_fft: bool,
    channels: usize,
    block_out: usize,
    delay: usize,
    /// 入力のバッファ (インターリーブ。 `input_capacity × channels` サンプル)。
    input: Vec<f32>,
    input_capacity: usize,
    /// 出力の 1 ブロック (インターリーブ。 `block_out × channels` サンプル)。
    staging: Vec<f32>,
    /// `staging` の読み出し位置と、読み出していないフレーム数。
    staged_start: usize,
    staged_len: usize,
    /// 生成または初期化してからまだ捨てていない遅延のフレーム数。
    to_discard: usize,
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `Fft` (`FixedSync::Both`) のブロックの大きさ。 レートの組の最小の単位 (`レート ÷ gcd`) の整数倍になる。
struct FftPlan {
    block_in: usize,
    block_out: usize,
}

impl FftPlan {
    fn new(source_rate: u32, target_rate: u32) -> Self {
        let divisor = gcd(source_rate, target_rate);
        let min_in = (source_rate / divisor) as usize;
        let min_out = (target_rate / divisor) as usize;
        let blocks = TARGET_INPUT_BLOCK_FRAMES
            .div_ceil(min_in)
            .max(MIN_BLOCK_FRAMES.div_ceil(min_out))
            .max(1);
        Self {
            block_in: blocks * min_in,
            block_out: blocks * min_out,
        }
    }

    /// 使い始めの区間で 16384 フレームを出すのに要る入力 (遅延 `block_out / 2` の分を含め、入力のブロックの
    /// 整数倍) が、入力のバッファ `INPUT_BUFFER_FRAMES` に収まるか。
    fn fits_input_buffer(&self) -> bool {
        let blocks = (self.block_out / 2 + MAX_OUTPUT_FRAMES_PER_CALL).div_ceil(self.block_out);
        blocks
            .checked_mul(self.block_in)
            .is_some_and(|needed| needed <= INPUT_BUFFER_FRAMES)
    }
}

impl StreamResampler {
    /// 入力のレート `source_rate` から出力のレート `target_rate` への、`channels` チャンネルのリサンプラーを
    /// 作る。 0 のレートとチャンネル数は 1 として扱う。 入力のバッファ (`input_capacity_frames` フレーム ×
    /// チャンネル数) と出力の 1 ブロックをここで確保する。 UI かワーカーで作る (コールバックの中で作らない)。
    ///
    /// 方式の選択 (`Fft` か `Async` か) は、渡された容量ではなく `INPUT_BUFFER_FRAMES` で判定する。
    ///
    /// 生成した直後は、`reset` の後と同じく、先頭の遅延の分の出力を捨てる状態にある。
    pub fn new(
        source_rate: u32,
        target_rate: u32,
        channels: u16,
        input_capacity_frames: usize,
    ) -> StreamResampler {
        let source_rate = source_rate.max(1);
        let target_rate = target_rate.max(1);
        let channels = usize::from(channels.max(1));
        let plan = FftPlan::new(source_rate, target_rate);
        let (kernel, uses_fft, delay): (Box<dyn RubatoResampler<f32> + Send>, bool, usize) = if plan
            .fits_input_buffer()
        {
            // `FixedSync::Both` では、入力と出力の両方が 1 回の処理で FFT のブロック 1 つ分に決まる。
            let fft = Fft::<f32>::new_custom(
                source_rate as usize,
                target_rate as usize,
                plan.block_in,
                1,
                channels,
                WindowFunction::BlackmanHarris2,
                FixedSync::Both,
            )
            .expect("the rates and the chunk size are never zero");
            debug_assert_eq!(fft.input_frames_next(), plan.block_in);
            debug_assert_eq!(fft.output_frames_next(), plan.block_out);
            let delay = fft.output_delay();
            (Box::new(fft), true, delay)
        } else {
            // 入力の最小の単位が大きすぎる組 (レートの最大公約数が小さい組)。 比は浮動小数点になる。
            let ratio = f64::from(target_rate) / f64::from(source_rate);
            let sinc_len = (ASYNC_SINC_LEN as f64 * (1.0 / ratio).clamp(1.0, ASYNC_MAX_SINC_RATIO))
                .ceil() as usize;
            let sinc_len = sinc_len.div_ceil(8) * 8;
            let parameters =
                SincInterpolationParameters::new(sinc_len, WindowFunction::BlackmanHarris2)
                    .oversampling_factor(ASYNC_OVERSAMPLING);
            let async_resampler = Async::<f32>::new_sinc(
                ratio,
                1.0,
                &parameters,
                ASYNC_OUTPUT_BLOCK_FRAMES,
                channels,
                FixedAsync::Output,
            )
            .expect("the ratio is finite and positive, and the chunk size is not zero");
            // 先頭の出力に対する遅延 (出力のフレーム数)。 rubato の `output_delay` はフィルターの長さの半分
            // `sinc_len × 比 ÷ 2` だが、階段状の入力で測ると実際の遅延はそれより 1 フレーム前後 (±0.1) 短い
            // (vox-engine の `async_resampler_delay_matches_the_position_of_a_step`)。 測った値に合わせ、四捨五入する。
            let delay = (sinc_len as f64 * ratio / 2.0 - 1.0).round().max(0.0) as usize;
            (Box::new(async_resampler), false, delay)
        };
        let block_out = kernel.output_frames_next();
        StreamResampler {
            kernel,
            uses_fft,
            channels,
            block_out,
            delay,
            input: vec![0.0; input_capacity_frames * channels],
            input_capacity: input_capacity_frames,
            staging: vec![0.0; block_out * channels],
            staged_start: 0,
            staged_len: 0,
            to_discard: delay,
        }
    }

    /// リサンプラーの出力の遅延 (出力のフレーム数)。 初期化の後、この分だけ先頭の出力を捨てる。
    pub fn latency_frames(&self) -> usize {
        self.delay
    }

    /// 出力を入力と同じ位置にそろえるための調整の量 `(lead, skip)`。 入力の前に `lead` フレームの無音を足し、
    /// `render` の出力の先頭の `skip` フレームを捨てる。
    ///
    /// `latency_frames` は整数なので、`Fft` のブロックの大きさが奇数の組では、`render` が捨てる量だけだと
    /// 半フレーム前後ずれる。 `Fft` の遅延は入力の `block_in / 2` (切り捨て) フレーム分なので、残りの
    /// `block_in / 2` (切り上げ) フレームを足すと、遅延の合計がちょうど出力の 1 ブロックになる。
    /// `Async` は `(0, 0)` (ずれは ±0.1 フレーム前後)。 ファイル全体を変換するときに使う。
    pub fn alignment_frames(&self) -> (usize, usize) {
        if !self.uses_fft {
            return (0, 0);
        }
        // `FixedSync::Both` の入力のブロックは、いつも同じ大きさ
        let block_in = self.kernel.input_frames_next();
        (block_in.div_ceil(2), self.block_out - self.delay)
    }

    /// 入力のバッファの大きさ (1 チャンネルあたりのフレーム数)。
    pub fn input_capacity_frames(&self) -> usize {
        self.input_capacity
    }

    /// チャンネル数。
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// 固定比 (`Fft`) なら `true`、sinc 補間 (`Async`) なら `false`。
    pub fn uses_fft(&self) -> bool {
        self.uses_fft
    }

    /// 初期化してから `output_frames` フレームを取り出すのに要る入力のフレーム数
    /// (遅延の分も含め、入力のブロックの整数倍)。 `Fft` を使うリサンプラーだけで意味を持つ
    /// (`Async` は入力のブロックの大きさが変わる)。
    #[cfg(test)]
    pub(crate) fn input_frames_for(&self, output_frames: usize) -> usize {
        debug_assert!(self.uses_fft);
        (self.delay + output_frames).div_ceil(self.block_out) * self.kernel.input_frames_next()
    }

    /// 内部の状態を初期化し、次の `render` の先頭で遅延の分の出力を捨てる状態にする。 入力の位置が
    /// 飛ぶとき (シーク、ループの折り返し、`render` の失敗の後) に呼ぶ。 生成した直後も同じ状態なので、
    /// 最初の使い始めには要らない。
    pub fn reset(&mut self) {
        self.kernel.reset();
        self.staged_start = 0;
        self.staged_len = 0;
        self.to_discard = self.delay;
    }

    /// `frames` フレームの出力を作る。 生成した直後と `reset` の後の最初の呼び出しでは、先頭の遅延の分の
    /// 出力を捨てる。
    ///
    /// 入力のブロックが要るたびに、`fill(dst, n)` を呼ぶ。 `dst` は入力のバッファの次の `n × channels`
    /// サンプル (インターリーブ) で、呼び出し側が書く。 出力は、捨てる遅延を除いて、連続する区間ごとに
    /// `emit(offset, samples)` で渡す。 `offset` はこの呼び出しの中の出力のフレーム番号、`samples` は
    /// インターリーブの `taken × channels` サンプルである。
    ///
    /// `fill` が書いた値は、rubato に渡す前に直す。 有限で ±`RESAMPLER_INPUT_LIMIT` 以内 (ちょうどを含む) の
    /// 値はそのまま、それを超える値は ±`RESAMPLER_INPUT_LIMIT` に、NaN と ±∞ は 0 にする。 全チャンネルに当て、
    /// 直したことは通知しない。
    ///
    /// 入力は、この呼び出しの中で、入力のバッファの先頭からブロックごとに並べる。 必要な入力が入力のバッファに
    /// 収まらなければ `Err` を返す (そのとき内部の状態は続きから使えない。 呼び出し側が `reset` するまで使わない)。
    /// メモリの確保・解放をしない。
    pub fn render<F, E>(
        &mut self,
        frames: usize,
        mut fill: F,
        mut emit: E,
    ) -> Result<(), ResampleError>
    where
        F: FnMut(&mut [f32], usize),
        E: FnMut(usize, &[f32]),
    {
        let channels = self.channels;
        let mut produced = 0;
        let mut used = 0;
        while produced < frames {
            if self.staged_len == 0 {
                let needed = self.kernel.input_frames_next();
                if used + needed > self.input_capacity {
                    return Err(ResampleError);
                }
                let block = &mut self.input[used * channels..(used + needed) * channels];
                fill(block, needed);
                for sample in block {
                    *sample = bound_sample(*sample);
                }

                let input = InterleavedSlice::new(&self.input[..], channels, self.input_capacity)
                    .map_err(|_| ResampleError)?;
                let mut output =
                    InterleavedSlice::new_mut(&mut self.staging[..], channels, self.block_out)
                        .map_err(|_| ResampleError)?;
                let indexing = Indexing::new().input_offset(used);
                self.kernel
                    .process_into_buffer(&input, &mut output, Some(&indexing))
                    .map_err(|_| ResampleError)?;
                used += needed;
                self.staged_start = 0;
                self.staged_len = self.block_out;
            }
            if self.to_discard > 0 {
                let discarded = self.to_discard.min(self.staged_len);
                self.staged_start += discarded;
                self.staged_len -= discarded;
                self.to_discard -= discarded;
                continue;
            }
            let taken = (frames - produced).min(self.staged_len);
            emit(
                produced,
                &self.staging[self.staged_start * channels..(self.staged_start + taken) * channels],
            );
            self.staged_start += taken;
            self.staged_len -= taken;
            produced += taken;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8000 Hz 以上 384000 Hz 以下の、よく使われるサンプルレート。
    const COMMON_RATES: [u32; 14] = [
        8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000,
        352800, 384000,
    ];

    /// `resampler` から 4096 フレームを `calls` 回取り出し、出力 (インターリーブ) をつないで返す。
    /// 入力は、先頭からのフレーム番号が `n` のフレームを `input(n, frame)` で書く。
    fn render_chunks(
        resampler: &mut StreamResampler,
        calls: usize,
        mut input: impl FnMut(usize, &mut [f32]),
    ) -> Vec<f32> {
        let channels = resampler.channels();
        let mut next = 0;
        let mut output = Vec::new();
        for _ in 0..calls {
            resampler
                .render(
                    4096,
                    |dst, _| {
                        for frame in dst.chunks_mut(channels) {
                            input(next, frame);
                            next += 1;
                        }
                    },
                    |_, samples| output.extend_from_slice(samples),
                )
                .expect("the input fits the input buffer");
        }
        output
    }

    /// 出力の `to_bits()` の little-endian のバイトに FNV-1a 64 を順に当てる。
    fn fnv1a(samples: &[f32]) -> u64 {
        samples
            .iter()
            .flat_map(|sample| sample.to_bits().to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
    }

    // ハッシュは rubato・rustfft の版と、CPU の SIMD の経路に依存する (vox-engine の
    // `resample_golden_tests.rs` と同じ)。 値は、入力の値を収める処理を入れる前の実装で取った。
    #[test]
    fn audio_within_the_limit_is_bit_identical_to_the_recorded_output() {
        let left = [
            0.25_f32,
            -1.0,
            1.5,
            -32_768.0,
            65_536.0,
            -65_536.0,
            -0.0,
            f32::from_bits(1),
        ];
        let hashes = [
            (44100, 48000),
            (48000, 44100),
            (44101, 48000),
            (383_999, 8000),
        ]
        .map(|(source_rate, target_rate)| {
            let mut resampler =
                StreamResampler::new(source_rate, target_rate, 2, INPUT_BUFFER_FRAMES);
            let output = render_chunks(&mut resampler, 2, |n, frame| {
                let time = n as f64 / f64::from(source_rate);
                frame[0] = left[n % 8];
                frame[1] = (1000.0 * (std::f64::consts::TAU * 440.0 * time).sin()) as f32;
            });
            // 出力がすべて 0.0 だと、ハッシュがリサンプラーの処理を確かめない。
            assert!(
                output.iter().any(|sample| *sample != 0.0),
                "{source_rate} -> {target_rate}"
            );
            fnv1a(&output)
        });
        assert_eq!(
            hashes,
            [
                0x81cd_7df0_bdaa_ef34,
                0xc8da_881a_509a_6343,
                0xf104_cb09_dff2_54db,
                0x131f_ad50_5db9_8394,
            ],
            "{hashes:#018x?}"
        );
    }

    #[test]
    fn padding_by_the_alignment_frames_puts_the_output_on_the_position_of_the_input() {
        let tone = |frame: f64, rate: u32| {
            0.5 * (std::f64::consts::TAU * 1000.0 * frame / f64::from(rate)).sin()
        };
        // 入力と出力のブロックが偶数の組と、どちらかが奇数の組
        for (source_rate, target_rate) in [
            (48000, 44100),
            (44100, 48000),
            (44100, 8000),
            (384_000, 44100),
            (32000, 44100),
            (44101, 44100),
        ] {
            let mut resampler =
                StreamResampler::new(source_rate, target_rate, 1, INPUT_BUFFER_FRAMES);
            let (lead, skip) = resampler.alignment_frames();
            let output = render_chunks(&mut resampler, 8, |n, frame| {
                frame[0] = n
                    .checked_sub(lead)
                    .map_or(0.0, |n| tone(n as f64, source_rate) as f32);
            });
            // 音の始まりの立ち上がりを除く
            let worst = output[skip..]
                .iter()
                .enumerate()
                .skip(2000)
                .map(|(n, sample)| (f64::from(*sample) - tone(n as f64, target_rate)).abs())
                .fold(0.0, f64::max);
            assert!(worst < 1e-3, "{source_rate} -> {target_rate}: {worst}");
        }
    }

    #[test]
    fn the_sinc_resampler_needs_no_alignment_frames() {
        let resampler = StreamResampler::new(383_999, 8000, 1, INPUT_BUFFER_FRAMES);
        assert!(!resampler.uses_fft());
        assert_eq!(resampler.alignment_frames(), (0, 0));
    }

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

    /// 50 サンプルごとに符号の変わる、振幅 `amplitude` の矩形波の `n` 番目のサンプル。
    fn square_sample(n: usize, amplitude: f32) -> f32 {
        if (n / 50).is_multiple_of(2) {
            amplitude
        } else {
            -amplitude
        }
    }

    #[test]
    fn extreme_samples_never_panic_and_the_output_is_finite() {
        for (source_rate, target_rate, uses_fft) in [
            (44100, 48000, true),
            (48000, 44100, true),
            (44101, 48000, true),
            (383_999, 8000, false),
        ] {
            let inputs: [(&str, f32, bool); 7] = [
                ("square 65536", 65_536.0, true),
                ("square 1e37", 1e37, true),
                ("square 1e38", 1e38, true),
                ("square f32::MAX", f32::MAX, true),
                ("constant NaN", f32::NAN, false),
                ("constant +inf", f32::INFINITY, false),
                ("constant -inf", f32::NEG_INFINITY, false),
            ];
            for (name, value, is_square) in inputs {
                let mut resampler =
                    StreamResampler::new(source_rate, target_rate, 1, INPUT_BUFFER_FRAMES);
                assert_eq!(
                    resampler.uses_fft(),
                    uses_fft,
                    "{source_rate} -> {target_rate}"
                );
                // 直す前は rubato が panic するので、panic もアサーションの失敗にする。
                let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    render_chunks(&mut resampler, 8, |n, frame| {
                        frame[0] = if is_square {
                            square_sample(n, value)
                        } else {
                            value
                        };
                    })
                }));
                assert!(
                    output.is_ok(),
                    "panicked: {source_rate} -> {target_rate}, {name}"
                );
                let output = output.unwrap_or_default();
                assert_eq!(
                    output.len(),
                    32_768,
                    "{source_rate} -> {target_rate}, {name}"
                );
                assert!(
                    output.iter().all(|sample| sample.is_finite()),
                    "not finite: {source_rate} -> {target_rate}, {name}"
                );
            }
        }
    }

    #[test]
    fn loud_samples_do_not_poison_the_following_audio() {
        for (source_rate, target_rate) in [(44100, 48000), (383_999, 8000)] {
            let mut resampler =
                StreamResampler::new(source_rate, target_rate, 1, INPUT_BUFFER_FRAMES);
            let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render_chunks(&mut resampler, 8, |n, frame| {
                    frame[0] = if n < 4096 {
                        square_sample(n, 1e38)
                    } else {
                        0.5
                    };
                })
            }));
            assert!(output.is_ok(), "panicked: {source_rate} -> {target_rate}");
            let output = output.unwrap_or_default();
            assert_eq!(output.len(), 32_768, "{source_rate} -> {target_rate}");
            assert!(
                output.iter().all(|sample| sample.is_finite()),
                "not finite: {source_rate} -> {target_rate}"
            );
            let tail = &output[output.len() - 1000..];
            assert!(
                tail.iter().all(|sample| (0.49..=0.51).contains(sample)),
                "{source_rate} -> {target_rate}: {:?}",
                &tail[..8]
            );
        }
    }

    #[test]
    fn out_of_range_samples_sound_like_the_bounded_samples() {
        let above = f32::from_bits(65_536.0_f32.to_bits() + 1); // 65536 の次の f32
        let raw = [
            0.5_f32,
            above,
            -above,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1e38,
            -65_536.0,
        ];
        let bounded = [
            0.5_f32, 65_536.0, -65_536.0, 0.0, 0.0, 0.0, 65_536.0, -65_536.0,
        ];
        let bits = |samples: &[f32]| samples.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        for (source_rate, target_rate) in [(44100, 48000), (383_999, 8000)] {
            // `periodic` を `periodic_channel` に、440 Hz、振幅 0.5 の正弦波をもう一方に置いて、
            // 4096 フレームを変換する。
            let convert = |periodic: [f32; 8], periodic_channel: usize| {
                let mut resampler =
                    StreamResampler::new(source_rate, target_rate, 2, INPUT_BUFFER_FRAMES);
                render_chunks(&mut resampler, 1, |n, frame| {
                    let time = n as f64 / f64::from(source_rate);
                    frame[periodic_channel] = periodic[n % 8];
                    frame[1 - periodic_channel] =
                        (0.5 * (std::f64::consts::TAU * 440.0 * time).sin()) as f32;
                })
            };
            for periodic_channel in [0, 1] {
                let out_of_range = std::panic::catch_unwind(|| convert(raw, periodic_channel));
                assert!(
                    out_of_range.is_ok(),
                    "panicked: {source_rate} -> {target_rate}, channel {periodic_channel}"
                );
                assert_eq!(
                    bits(&out_of_range.unwrap_or_default()),
                    bits(&convert(bounded, periodic_channel)),
                    "{source_rate} -> {target_rate}, channel {periodic_channel}"
                );
            }
            // 左の値は、右の出力に影響しない。
            let right = |samples: Vec<f32>| {
                samples
                    .iter()
                    .skip(1)
                    .step_by(2)
                    .map(|x| x.to_bits())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                right(convert(raw, 0)),
                right(convert([0.0; 8], 0)),
                "{source_rate} -> {target_rate}"
            );
        }
    }

    #[test]
    fn input_buffer_constant_is_790528_frames_per_channel() {
        assert_eq!(INPUT_BUFFER_FRAMES, 790_528);
        assert_eq!(
            StreamResampler::new(44100, 48000, 2, INPUT_BUFFER_FRAMES).input_capacity_frames(),
            790_528
        );
    }

    #[test]
    fn latency_is_half_of_the_output_block() {
        // 44100 → 48000 は 147 フレームと 160 フレームの最小のブロックの 2 倍 (入力 294、出力 320)。
        assert_eq!(
            StreamResampler::new(44100, 48000, 1, INPUT_BUFFER_FRAMES).latency_frames(),
            160
        );
        // 48000 → 44100 は 160 と 147 の 2 倍 (入力 320、出力 294)。
        assert_eq!(
            StreamResampler::new(48000, 44100, 1, INPUT_BUFFER_FRAMES).latency_frames(),
            147
        );
        // 384000 → 8000 は出力のブロックを 32 フレームにする (入力 1536)。
        assert_eq!(
            StreamResampler::new(384000, 8000, 1, INPUT_BUFFER_FRAMES).latency_frames(),
            16
        );
        // 8000 → 384000 は入力のブロックを 256 フレームにする (出力 12288)。
        assert_eq!(
            StreamResampler::new(8000, 384000, 1, INPUT_BUFFER_FRAMES).latency_frames(),
            6144
        );
    }

    #[test]
    fn input_needed_for_the_first_output_includes_the_latency_and_whole_blocks() {
        let resampler = StreamResampler::new(44100, 48000, 1, INPUT_BUFFER_FRAMES);
        // 遅延 160 + 出力 256 = 416 フレームは、320 フレームのブロック 2 つ = 入力 294 × 2。
        assert_eq!(resampler.input_frames_for(256), 588);
        // 遅延 160 + 出力 160 = 320 フレームはちょうど 1 ブロック。 1 フレーム増えると 2 ブロック。
        assert_eq!(resampler.input_frames_for(160), 294);
        assert_eq!(resampler.input_frames_for(161), 588);
    }

    #[test]
    fn largest_ratio_needs_787968_input_frames_for_16384_output_frames() {
        // 384000 → 8000: 出力のブロック 32、入力のブロック 1536、遅延 16。
        // (16384 + 16) ÷ 32 = 512.5 → 513 ブロック × 1536 = 787968 (上限 790528 以下)。
        let resampler = StreamResampler::new(384000, 8000, 1, INPUT_BUFFER_FRAMES);
        assert_eq!(resampler.input_frames_for(16384), 787_968);
    }

    #[test]
    fn every_common_rate_pair_fits_16384_output_frames_in_the_input_buffer() {
        for track_rate in COMMON_RATES {
            for output_rate in COMMON_RATES {
                if track_rate == output_rate {
                    continue;
                }
                let resampler =
                    StreamResampler::new(track_rate, output_rate, 1, INPUT_BUFFER_FRAMES);
                let needed = resampler.input_frames_for(16384);
                // 16384 フレームの出力を作るのに最低限要る入力 (レートの比 × 16384 の切り捨て) 以上で、
                // 入力のバッファに収まる。
                let minimum = 16384 * track_rate as usize / output_rate as usize;
                assert!(
                    (minimum..=INPUT_BUFFER_FRAMES).contains(&needed),
                    "{track_rate} -> {output_rate}: {needed}"
                );
            }
        }
    }

    #[test]
    fn every_common_rate_pair_uses_the_fft_resampler() {
        for track_rate in COMMON_RATES {
            for output_rate in COMMON_RATES {
                if track_rate != output_rate {
                    assert!(
                        StreamResampler::new(track_rate, output_rate, 1, INPUT_BUFFER_FRAMES)
                            .uses_fft(),
                        "{track_rate} -> {output_rate}"
                    );
                }
            }
        }
    }

    #[test]
    fn async_resampler_is_used_only_when_the_fft_blocks_exceed_the_input_buffer() {
        let uses_fft = |track_rate, output_rate| {
            StreamResampler::new(track_rate, output_rate, 1, INPUT_BUFFER_FRAMES).uses_fft()
        };
        // 263509 Hz → 8000 Hz は最大公約数が 1 で、出力のブロック 8000、遅延 4000。
        // (4000 + 16384) ÷ 8000 を切り上げた 3 ブロック × 263509 = 790527 は上限 790528 に収まる。
        assert!(uses_fft(263_509, 8000));
        // 263511 Hz は 3 ブロック × 263511 = 790533 で上限を 5 フレーム超える。
        assert!(!uses_fft(263_511, 8000));
        assert!(!uses_fft(383_999, 8000));
        assert!(!uses_fft(383_999, 8001));
    }

    #[test]
    fn async_resampler_latency_follows_the_sinc_filter_length() {
        let latency = |track_rate, output_rate| {
            StreamResampler::new(track_rate, output_rate, 1, INPUT_BUFFER_FRAMES).latency_frames()
        };
        // 383999 Hz → 8000 Hz: フィルターの長さは上限の 128 × 16 = 2048 フレーム。
        // 遅延は 2048 × (8000 ÷ 383999) ÷ 2 - 1 = 20.33 → 20 フレーム。
        assert_eq!(latency(383_999, 8000), 20);
        // 263511 Hz → 8000 Hz: 同じく 2048 フレーム。 2048 × (8000 ÷ 263511) ÷ 2 - 1 = 30.09 → 30 フレーム。
        assert_eq!(latency(263_511, 8000), 30);
    }

    #[test]
    fn render_skips_the_latency_and_hands_over_contiguous_output() {
        // 44100 → 48000 (入力のブロック 294、出力のブロック 320、遅延 160)。 入力はすべて 0.0。
        let mut r = StreamResampler::new(44100, 48000, 1, INPUT_BUFFER_FRAMES);
        // `reset` の後も、生成直後と同じく遅延の分から破棄する。
        r.reset();
        let mut requested = Vec::new();
        let mut emitted = Vec::new();
        r.render(
            200,
            |dst, n| {
                requested.push(n);
                dst.fill(0.0);
            },
            |offset, s| emitted.push((offset, s.len())),
        )
        .unwrap();
        // 遅延 160 + 200 = 360 フレームには 2 ブロック (入力 294 × 2) が要る。
        assert_eq!(requested, vec![294, 294]);
        // 1 ブロック目の残り 160 フレームと、2 ブロック目の先頭 40 フレーム。
        assert_eq!(emitted, vec![(0, 160), (160, 40)]);
    }

    #[test]
    fn a_new_resampler_discards_the_latency_without_reset() {
        // 生成直後も、`reset` の後と同じく、先頭の遅延の分 (160 フレーム) を捨てる。
        let mut r = StreamResampler::new(44100, 48000, 1, INPUT_BUFFER_FRAMES);
        let mut requested = Vec::new();
        let mut emitted = Vec::new();
        r.render(
            200,
            |dst, n| {
                requested.push(n);
                dst.fill(0.0);
            },
            |offset, s| emitted.push((offset, s.len())),
        )
        .unwrap();
        assert_eq!(requested, vec![294, 294]);
        assert_eq!(emitted, vec![(0, 160), (160, 40)]);
    }

    #[test]
    fn the_latency_boundary_160_and_161_frames_needs_one_and_two_input_blocks() {
        // 44100 → 48000 (入力のブロック 294、出力のブロック 320、遅延 160)。
        // 遅延 160 + 160 = 320 フレームはちょうど 1 ブロック。 161 フレームなら 2 ブロック。
        for (frames, expected) in [(160, vec![294]), (161, vec![294, 294])] {
            let mut r = StreamResampler::new(44100, 48000, 1, INPUT_BUFFER_FRAMES);
            r.reset();
            let mut requested = Vec::new();
            r.render(
                frames,
                |dst, n| {
                    requested.push(n);
                    dst.fill(0.0);
                },
                |_, _| {},
            )
            .unwrap();
            assert_eq!(requested, expected, "{frames} frames");
        }
    }

    #[test]
    fn render_fails_when_the_input_does_not_fit_the_buffer() {
        // 入力のバッファ 293 フレームは、1 ブロック (294) に 1 フレーム足りない。 294 なら収まる。
        let mut small = StreamResampler::new(44100, 48000, 1, 293);
        assert_eq!(
            small.render(1, |d, _| d.fill(0.0), |_, _| {}),
            Err(ResampleError)
        );
        let mut exact = StreamResampler::new(44100, 48000, 1, 294);
        assert_eq!(exact.render(1, |d, _| d.fill(0.0), |_, _| {}), Ok(()));
    }

    /// `total` フレームの出力を、1 回の `render` で作るフレーム数を `sizes` の順に繰り返して作り (最後は端数)、
    /// 出力 (ステレオのインターリーブ) をつないで返す。 入力は、左が 440 Hz (振幅 0.5)、右が 1000 Hz (振幅 0.25) の
    /// 正弦波。
    fn render_in_calls(
        resampler: &mut StreamResampler,
        source_rate: u32,
        total: usize,
        sizes: &[usize],
    ) -> Vec<f32> {
        let mut next = 0;
        let mut output = Vec::with_capacity(total * 2);
        let mut remaining = total;
        for &size in sizes.iter().cycle() {
            if remaining == 0 {
                break;
            }
            let frames = size.min(remaining);
            resampler
                .render(
                    frames,
                    |dst, _| {
                        for frame in dst.chunks_mut(2) {
                            let time = next as f64 / f64::from(source_rate);
                            frame[0] = (0.5 * (std::f64::consts::TAU * 440.0 * time).sin()) as f32;
                            frame[1] =
                                (0.25 * (std::f64::consts::TAU * 1000.0 * time).sin()) as f32;
                            next += 1;
                        }
                    },
                    |offset, samples| {
                        assert_eq!(offset, output.len() / 2 - (total - remaining), "offset");
                        output.extend_from_slice(samples);
                    },
                )
                .expect("the input fits the input buffer");
            remaining -= frames;
        }
        output
    }

    // 書き出しで同じ音を 2 回作ることと、範囲だけの書き出し (曲の頭から作って前を捨てる) は、この性質を前提にする。
    #[test]
    fn the_output_does_not_depend_on_the_frames_per_call() {
        // (入力のレート, 出力のレート, 出力のブロック, 作るフレーム数, `Fft` を使うか)
        for (source_rate, target_rate, block, total, uses_fft) in [
            (44100, 48000, 320, 20_000, true),
            (48000, 44100, 294, 20_000, true),
            (48000, 96000, 512, 20_000, true),
            (96000, 48000, 128, 20_000, true),
            // 最大公約数が 1 で、内部のブロックが大きい。
            (44101, 48000, 48_000, 100_000, true),
            // sinc 補間 (`Async`)。
            (383_999, 8000, 32, 20_000, false),
        ] {
            let new_resampler =
                || StreamResampler::new(source_rate, target_rate, 2, INPUT_BUFFER_FRAMES);
            let resampler = new_resampler();
            assert_eq!(
                (resampler.block_out, resampler.uses_fft()),
                (block, uses_fft),
                "{source_rate} -> {target_rate}"
            );
            let render =
                |sizes: &[usize]| render_in_calls(&mut new_resampler(), source_rate, total, sizes);
            let expected = render(&[4096]);
            assert_eq!(expected.len(), total * 2, "{source_rate} -> {target_rate}");
            // 出力がすべて 0.0 だと、比べても何も確かめられない。
            assert!(
                expected.iter().any(|sample| *sample != 0.0),
                "{source_rate} -> {target_rate}"
            );
            let size_patterns: [&[usize]; 6] = [
                &[1],
                &[block - 1],
                &[block],
                &[block + 1],
                &[16_384],
                &[1, block, 7, block + 1, 4096],
            ];
            for sizes in size_patterns {
                let actual = render(sizes);
                assert_eq!(
                    actual.len(),
                    total * 2,
                    "{source_rate} -> {target_rate}, {sizes:?}"
                );
                let first_different_frame = expected
                    .iter()
                    .zip(&actual)
                    .position(|(a, b)| a.to_bits() != b.to_bits())
                    .map(|sample| sample / 2);
                assert_eq!(
                    first_different_frame, None,
                    "{source_rate} -> {target_rate}, {sizes:?}"
                );
            }
        }
    }
}
