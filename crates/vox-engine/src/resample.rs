//! トラックごとのリサンプラー。
//!
//! `Resampler` は rubato の `Fft` (固定比の同期リサンプラー。 入力のブロックが入力のバッファに収まらない
//! レートの組だけ `Async` の sinc 補間) を包み、遅延の補償に必要な状態
//! (読み始めのソースのフレーム、捨てる遅延の残り、出力のブロックの持ち越し) を持つ。
//! `ResamplerBank` はエンジンがトラックごとに持つリサンプラー (使っているものと予備) の置き場で、
//! スナップショットの差し替えをまたいだ引き継ぎ、作り直し、予備への入れ替えを扱う。
//!
//! オーディオコールバックの中で呼ぶ関数 (`ResamplerBank` のメソッドと `Resampler::render_add`・`start`) は、
//! メモリの確保・解放をしない。 リサンプラーの生成は UI 側 (またはワーカー) が行い、使い終えたものは
//! `ResamplerBank` が一時置き場 (`retired`) に集めて、エンジンが回収スレッドへ送る (`reclaim.rs`)。

// `Vec<Box<Resampler>>` は意図したもの: `Box` を外すと、取り出すときに箱の解放が起きてしまう
// (使い終えたリサンプラーはコールバックの外で、箱ごと解放する)。
#![allow(clippy::vec_box)]

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, Fft, FixedAsync, FixedSync, Indexing, Resampler as RubatoResampler,
    SincInterpolationParameters, WindowFunction,
};
use vox_model::TrackId;

use crate::snapshot::{TrackInput, TrackPlayback, scale_rounded};

/// 入力のバッファの大きさ (1 チャンネルあたりのフレーム数)。
///
/// 1 回のコールバックの最大のフレーム数 16384 に、レートの比の最大 48 (384000 Hz ÷ 8000 Hz) を掛けた
/// 786432 フレームに、遅延のために余分に要る入力の余裕 4096 フレームを足したもの。
pub const INPUT_BUFFER_FRAMES: usize = 790_528;

/// 入力のブロック (最小の単位の整数倍) の大きさの目安。 rubato の既定の「サブチャンクの大きさ 256 フレーム
/// 前後」に合わせる。 小さいほど遅延と、使い始めに捨てる分の処理が小さい。
const TARGET_INPUT_BLOCK_FRAMES: usize = 256;

/// 出力のブロックの大きさの下限の目安。 rubato の遮断周波数の近似式 (`calculate_cutoff`) は、窓の長さ
/// 32 以上で使うことを前提にしている (rubato 5.1.0 の `src/windows.rs`)。 レートの比が大きいときは、
/// 小さい側のブロックをこの値以上にする。
const MIN_BLOCK_FRAMES: usize = 32;

/// 1 回のコールバックの最大のフレーム数 (出力側)。 `Fft` で足りるかどうかの判定に使う。
const MAX_CALLBACK_FRAMES: usize = 16_384;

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

/// 1 つのエンジンが持つリサンプルするトラックの数の上限。 超える分のトラックは鳴らさない。
const MAX_RESAMPLER_TRACKS: usize = 256;

/// まだスナップショットに使われていないリサンプラーを置いておく数の上限。 満杯のときは、エンジンは
/// 新しい `ResamplerDelivery` を受け取らず、UI からのキューに残す (`ResamplerBank::can_receive`)。
const INBOX_CAPACITY: usize = 512;

/// 使い終えたリサンプラーの一時置き場の大きさ。 手放す場所 (回収スレッドへのキュー) が空かないと送りきれず、
/// 複数のコールバックにまたがって残ることがある。 上限は、`bank` 全体が持つリサンプラーの数で決まる:
/// `slots` (最大 256 トラック) と `inbox` (最大 512 件) の各 2 個 (使うものと予備) の 1536 個と、
/// 届いた 1 件の 2 個を合わせた 1538 個を、すべて一度に手放す場合でも超えない (使い終えたものは
/// 手放した分だけ `bank` から出るので、置き場の中の数がこれを超えて増えることはない)。
const RETIRED_CAPACITY: usize = 2048;

/// リサンプルの処理が失敗した。 リサンプラーに必要な入力が入力のバッファに収まらない場合と、
/// rubato が処理を断った場合 (起こらない) で、コールバックの異常として扱う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResampleError;

/// トラックのレートから出力のレートへの、1 トラック分のリサンプラー。
pub struct Resampler {
    kernel: Box<dyn RubatoResampler<f32> + Send>,
    /// `Fft` (固定比。 整数の比で正確) なら `true`。 `Fft` では入力のブロックが収まらない組だけ `Async`。
    #[cfg_attr(not(test), allow(dead_code))]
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
    /// 使い始めてからまだ捨てていない遅延のフレーム数。
    to_discard: usize,
    /// 次にリサンプラーへ入力するソースのフレーム番号。
    next_source: u64,
    /// 次に出す出力のフレーム番号 (トラックの出力時刻)。
    next_out: u64,
    started: bool,
    #[cfg(test)]
    serial: u64,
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
    fn new(track_rate: u32, output_rate: u32) -> Self {
        let divisor = gcd(track_rate, output_rate);
        let min_in = (track_rate / divisor) as usize;
        let min_out = (output_rate / divisor) as usize;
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
        let blocks = (self.block_out / 2 + MAX_CALLBACK_FRAMES).div_ceil(self.block_out);
        blocks
            .checked_mul(self.block_in)
            .is_some_and(|needed| needed <= INPUT_BUFFER_FRAMES)
    }
}

impl Resampler {
    /// トラックのサンプルレート `track_rate` から出力のサンプルレート `output_rate` への、`channels`
    /// チャンネル (1 か 2) のリサンプラーを作る。 UI かワーカーで作る (コールバックの中で作らない)。
    /// 790528 フレーム × チャンネル数の入力のバッファをここで確保する。
    ///
    /// 0 のレートとチャンネル数は 1 として扱う。
    pub fn new(track_rate: u32, output_rate: u32, channels: u16) -> Resampler {
        Self::with_input_capacity(track_rate, output_rate, channels, INPUT_BUFFER_FRAMES)
    }

    /// 入力のバッファの大きさ (1 チャンネルあたりのフレーム数) を指定して作る。
    pub(crate) fn with_input_capacity(
        track_rate: u32,
        output_rate: u32,
        channels: u16,
        input_frames: usize,
    ) -> Resampler {
        let track_rate = track_rate.max(1);
        let output_rate = output_rate.max(1);
        let channels = usize::from(channels.max(1));
        let plan = FftPlan::new(track_rate, output_rate);
        let (kernel, uses_fft, delay): (Box<dyn RubatoResampler<f32> + Send>, bool, usize) = if plan
            .fits_input_buffer()
        {
            // `FixedSync::Both` では、入力と出力の両方が 1 回の処理で FFT のブロック 1 つ分に決まる。
            let fft = Fft::<f32>::new_custom(
                track_rate as usize,
                output_rate as usize,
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
            let ratio = f64::from(output_rate) / f64::from(track_rate);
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
            // (`async_resampler_delay_matches_the_position_of_a_step`)。 測った値に合わせ、四捨五入する。
            let delay = (sinc_len as f64 * ratio / 2.0 - 1.0).round().max(0.0) as usize;
            (Box::new(async_resampler), false, delay)
        };
        let block_out = kernel.output_frames_next();
        Resampler {
            kernel,
            uses_fft,
            channels,
            block_out,
            delay,
            input: vec![0.0; input_frames * channels],
            input_capacity: input_frames,
            staging: vec![0.0; block_out * channels],
            staged_start: 0,
            staged_len: 0,
            to_discard: 0,
            next_source: 0,
            next_out: 0,
            started: false,
            #[cfg(test)]
            serial: next_serial(),
        }
    }

    /// リサンプラーの出力の遅延 (出力のフレーム数)。 使い始めるとき、この分だけ先頭の出力を捨てる。
    pub fn latency_frames(&self) -> usize {
        self.delay
    }

    /// 使い始めてから `output_frames` フレームを取り出すのに要る入力のフレーム数
    /// (遅延の分も含め、入力のブロックの整数倍)。 `Fft` を使うリサンプラーだけで意味を持つ
    /// (`Async` は入力のブロックの大きさが変わる)。
    #[cfg(test)]
    pub(crate) fn input_frames_for(&self, output_frames: usize) -> usize {
        debug_assert!(self.uses_fft);
        (self.delay + output_frames).div_ceil(self.block_out) * self.kernel.input_frames_next()
    }

    /// `Fft` を使っているか (`false` なら `Async`)。
    #[cfg(test)]
    pub(crate) fn uses_fft(&self) -> bool {
        self.uses_fft
    }

    /// 入力のバッファの大きさ (1 チャンネルあたりのフレーム数)。
    pub fn input_capacity_frames(&self) -> usize {
        self.input_capacity
    }

    fn channels(&self) -> usize {
        self.channels
    }

    /// すでに使い始めていて、次の出力が出力のフレーム `from` から続くなら `true`。
    fn is_continuing_at(&self, from: u64) -> bool {
        self.started && self.next_out == from
    }

    fn has_started(&self) -> bool {
        self.started
    }

    /// 使い始める。 出力のフレーム `out_frame` に当たるソースのフレーム `source_frame` から入力を与え、
    /// 遅延の分の先頭の出力を捨てる。 内部の状態は捨てる。
    fn start(&mut self, out_frame: u64, source_frame: u64) {
        self.kernel.reset();
        self.staged_start = 0;
        self.staged_len = 0;
        self.to_discard = self.delay;
        self.next_source = source_frame;
        self.next_out = out_frame;
        self.started = true;
    }

    /// 続きから使えない状態にする (次は `start` が要る)。
    fn invalidate(&mut self) {
        self.started = false;
    }

    /// リサンプルした出力を `frames` フレーム、`out` (2 チャンネルのインターリーブ) に足す。
    ///
    /// `input` はトラックの入力で、開始位置補正とフェードを当てた値をリサンプラーへ入れる (補正の前と
    /// トラックの終端より後ろは 0 を入力として与えて flush する)。 出力には `input` の左右の係数
    /// (音量・パン・ミュート・ソロ) を掛けて足す。 入力はこの呼び出しの中で、入力のバッファの先頭から
    /// ブロックごとに並べる。 必要な入力が入力のバッファに収まらなければ `Err` を返す (そのとき内部の状態は
    /// 続きから使えない。 呼び出し側が `invalidate` する)。 メモリの確保・解放をしない。
    fn render_add(
        &mut self,
        input_source: &TrackInput<'_>,
        frames: usize,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        if frames == 0 {
            return Ok(());
        }
        let (left_gain, right_gain) = (input_source.mix.left_gain, input_source.mix.right_gain);
        let channels = self.channels;
        let mut produced = 0;
        let mut used = 0;
        while produced < frames {
            if self.staged_len == 0 {
                let needed = self.kernel.input_frames_next();
                if used + needed > self.input_capacity {
                    return Err(ResampleError);
                }
                // 必要な入力を並べる。 開始位置補正の前と、ソースの終端より後ろは 0。
                input_source.fill(
                    &mut self.input[used * channels..(used + needed) * channels],
                    self.next_source,
                    needed,
                );
                self.next_source += needed as u64;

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
            for index in 0..taken {
                let base = (self.staged_start + index) * channels;
                let left = self.staging[base];
                let right = if channels == 2 {
                    self.staging[base + 1]
                } else {
                    left
                };
                let target = (produced + index) * 2;
                out[target] += left * left_gain;
                out[target + 1] += right * right_gain;
            }
            self.staged_start += taken;
            self.staged_len -= taken;
            produced += taken;
        }
        self.next_out += frames as u64;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }
}

/// テストでリサンプラーを見分ける通し番号。
#[cfg(test)]
fn next_serial() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// トラックがリサンプラーを必要とするか。 サンプルレートが出力と違い、チャンネル数が 1 か 2 のとき。
fn needs_resampler(track: &TrackPlayback, output_rate: u32) -> bool {
    let rate = track.segment.sample_rate();
    rate != 0 && rate != output_rate && (1..=2).contains(&track.segment.channels())
}

/// 1 トラック分のリサンプラーと予備。 UI 側からエンジンへの受け渡しの単位で、エンジンの中でも
/// トラックごとの置き場として使う。
///
/// 4 つの値 (`track`、`input_version`、`track_rate`、`output_rate`) が、リサンプラーを使うトラックの
/// スナップショットでの値と一致するときだけ、そのトラックのリサンプラーとして使う。
pub struct ResamplerDelivery {
    pub track: TrackId,
    pub input_version: u64,
    pub track_rate: u32,
    pub output_rate: u32,
    /// 新しく使い始めるリサンプラー。 予備だけを補充するときは `None`。
    pub active: Option<Box<Resampler>>,
    /// シークとループの折り返しのときに入れ替える予備。
    pub spare: Option<Box<Resampler>>,
}

impl ResamplerDelivery {
    fn same_key(&self, other: &ResamplerDelivery) -> bool {
        self.track == other.track
            && self.input_version == other.input_version
            && self.track_rate == other.track_rate
            && self.output_rate == other.output_rate
    }

    fn matches(&self, track: &TrackPlayback, output_rate: u32) -> bool {
        self.track == track.track
            && self.input_version == track.input_version
            && self.track_rate == track.segment.sample_rate()
            && self.output_rate == output_rate
    }
}

/// 使い終えたリサンプラーを、エンジンが回収スレッドへ送るまで置いておく。 コールバックの中で解放しない。
/// 置き場所の大きさ (`RETIRED_CAPACITY`) は一度に手放せる個数の上限より大きいので、確保しなおさない。
fn retire_box(retired: &mut Vec<Box<Resampler>>, resampler: Box<Resampler>) {
    debug_assert!(retired.len() < retired.capacity());
    retired.push(resampler);
}

fn retire_delivery(retired: &mut Vec<Box<Resampler>>, delivery: ResamplerDelivery) {
    if let Some(active) = delivery.active {
        retire_box(retired, active);
    }
    if let Some(spare) = delivery.spare {
        retire_box(retired, spare);
    }
}

/// 同じ 4 つの値の `delivery` を `entry` にまとめる。 すでにあるものと重なる分は使い終えたものとする。
fn merge(
    entry: &mut ResamplerDelivery,
    delivery: ResamplerDelivery,
    retired: &mut Vec<Box<Resampler>>,
) {
    for (slot, incoming) in [
        (&mut entry.active, delivery.active),
        (&mut entry.spare, delivery.spare),
    ] {
        match (slot.is_some(), incoming) {
            (false, incoming) => *slot = incoming,
            (true, Some(duplicate)) => retire_box(retired, duplicate),
            (true, None) => {}
        }
    }
}

/// エンジンがトラックごとに持つリサンプラー (使っているものと予備) の置き場。
pub struct ResamplerBank {
    output_rate: u32,
    /// 採用済みのスナップショットで使っているもの。
    slots: Vec<ResamplerDelivery>,
    /// 採用のときに `slots` を組み替える作業用の置き場 (空)。
    scratch: Vec<ResamplerDelivery>,
    /// 届いたが、まだ採用済みのスナップショットで使っていないもの。
    inbox: Vec<ResamplerDelivery>,
    /// 使い終えて、エンジンが回収スレッドへ送るのを待つもの。
    retired: Vec<Box<Resampler>>,
    /// 1 回のコールバックの中で、リサンプラーの入れ替えで手放してよい個数の上限 (回収スレッドへ送れる
    /// 空きから、すでに置いたものを引いた分)。 足りなければ予備に入れ替えず、今のものを使い続ける。
    retire_budget: usize,
}

impl ResamplerBank {
    pub fn new(output_rate: u32) -> Self {
        Self {
            output_rate,
            slots: Vec::with_capacity(MAX_RESAMPLER_TRACKS),
            scratch: Vec::with_capacity(MAX_RESAMPLER_TRACKS),
            inbox: Vec::with_capacity(INBOX_CAPACITY),
            retired: Vec::with_capacity(RETIRED_CAPACITY),
            retire_budget: 0,
        }
    }

    /// `delivery` を `deliver` で受け取れるか。 `inbox` が満杯で、既存のものにまとめられない新しい組は
    /// 受け取れない (エンジンは UI からのキューに残す)。
    pub fn can_receive(&self, delivery: &ResamplerDelivery) -> bool {
        delivery.output_rate != self.output_rate
            || self.inbox.len() < INBOX_CAPACITY
            || self.slots.iter().any(|slot| slot.same_key(delivery))
            || self.inbox.iter().any(|entry| entry.same_key(delivery))
    }

    /// `deliver` が使い終えたものとして手放す個数の最大 (届いた 1 件の使うものと予備)。
    pub const RETIRE_ON_DELIVER: usize = 2;

    /// 二度と使われない `inbox` の受け渡しを使い終えたものとして手放す。 `current` (採用済み) と `candidate`
    /// (採用待ち) のスナップショットの `tracks` のうち、同じトラックの版番号がそれより新しい受け渡しは、
    /// 版番号が増えるだけなので、二度と合わない。
    ///
    /// `include_removed` が `true` なら、どちらのスナップショットにもないトラック宛ての受け渡しも、
    /// その版番号が両方のスナップショットの全トラックの版番号の最大値より小さいときだけ手放す。 入力の版番号は
    /// セッションに 1 つのカウンターで増えるので、それ以上の版番号は、まだ公開されていない新しいトラックの
    /// 分 (受け渡しがスナップショットの差し替えより先に届いたもの) として残す。 `inbox` が満杯のときだけ使う。
    pub fn purge_stale_inbox(
        &mut self,
        current: &[TrackPlayback],
        candidate: &[TrackPlayback],
        include_removed: bool,
    ) {
        let newest_published = current
            .iter()
            .chain(candidate)
            .map(|track| track.input_version)
            .max();
        let mut index = 0;
        while index < self.inbox.len() {
            let entry = &self.inbox[index];
            let newest = current
                .iter()
                .chain(candidate)
                .filter(|track| track.track == entry.track)
                .map(|track| track.input_version)
                .max();
            let stale = match newest {
                Some(version) => version > entry.input_version,
                None => {
                    include_removed
                        && newest_published.is_some_and(|version| entry.input_version < version)
                }
            };
            if stale {
                let entry = self.inbox.remove(index);
                retire_delivery(&mut self.retired, entry);
            } else {
                index += 1;
            }
        }
    }

    /// このコールバックで、リサンプラーの入れ替えで手放してよい個数の上限を決める。
    pub fn set_retire_budget(&mut self, budget: usize) {
        self.retire_budget = budget;
    }

    /// 使い終えて、まだ回収スレッドへ送っていないものを 1 つ取り出す。
    pub fn pop_retired(&mut self) -> Option<Box<Resampler>> {
        self.retired.pop()
    }

    /// 使い終えたものをすべて、ここで解放する (コールバックの外で呼ぶ)。
    pub fn drop_retired(&mut self) {
        self.retired.clear();
    }

    /// 届いたリサンプラーまたは予備を受け取る。 採用済みのスナップショットのトラックのものならそこに足し、
    /// そうでなければ、それを必要とするスナップショットが採用されるまで置いておく。
    /// 出力のレートが今と違うものは、使えないので手放す。 `can_receive` が `true` のときに呼ぶ。
    pub fn deliver(&mut self, delivery: ResamplerDelivery) {
        if delivery.output_rate != self.output_rate {
            retire_delivery(&mut self.retired, delivery);
            return;
        }
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.same_key(&delivery)) {
            merge(slot, delivery, &mut self.retired);
            return;
        }
        if let Some(entry) = self
            .inbox
            .iter_mut()
            .find(|entry| entry.same_key(&delivery))
        {
            merge(entry, delivery, &mut self.retired);
            return;
        }
        if self.inbox.len() >= INBOX_CAPACITY {
            // 呼び出し側が `can_receive` で確かめるので起こらない。 起きたら届いたものを手放す。
            retire_delivery(&mut self.retired, delivery);
            return;
        }
        self.inbox.push(delivery);
    }

    /// 採用済みのスナップショットの `tracks` のうち、リサンプラーを持たないトラックに合うものが届いて
    /// いれば、それを使い始める (出力のレートを変えた後に届いたリサンプラーを、スナップショットの差し替えを
    /// 待たずに鳴らす)。 すでにリサンプラーを持つトラックには触れない。 `deliver` の後に呼ぶ。
    pub fn adopt_arrived(&mut self, tracks: &[TrackPlayback]) {
        let output_rate = self.output_rate;
        for track in tracks {
            if !needs_resampler(track, output_rate)
                || self.slots.len() >= MAX_RESAMPLER_TRACKS
                || self.slots.iter().any(|slot| slot.track == track.track)
            {
                continue;
            }
            let Some(index) = self
                .inbox
                .iter()
                .position(|entry| entry.active.is_some() && entry.matches(track, output_rate))
            else {
                continue;
            };
            let mut entry = self.inbox.remove(index);
            while let Some(index) = self
                .inbox
                .iter()
                .position(|other| other.matches(track, output_rate))
            {
                let other = self.inbox.remove(index);
                merge(&mut entry, other, &mut self.retired);
            }
            self.slots.push(entry);
        }
    }

    /// `tracks` を使うのに必要なリサンプラーが、すべて手元にあるか。
    pub fn can_adopt(&self, tracks: &[TrackPlayback]) -> bool {
        tracks
            .iter()
            .filter(|track| needs_resampler(track, self.output_rate))
            .all(|track| {
                self.slots
                    .iter()
                    .chain(self.inbox.iter())
                    .any(|entry| entry.active.is_some() && entry.matches(track, self.output_rate))
            })
    }

    /// `tracks` を使い始める。 `can_adopt(tracks)` が `true` のときに呼ぶ。 4 つの値が変わらないトラックは
    /// それまでのリサンプラーを状態ごと引き継ぎ、変わったものと、`tracks` にないものは使い終えたものとする。
    pub fn adopt(&mut self, tracks: &[TrackPlayback]) {
        let output_rate = self.output_rate;
        for track in tracks {
            if !needs_resampler(track, output_rate)
                || self.scratch.len() >= MAX_RESAMPLER_TRACKS
                || self.scratch.iter().any(|entry| entry.track == track.track)
            {
                continue;
            }
            let from_slots = self
                .slots
                .iter()
                .position(|entry| entry.active.is_some() && entry.matches(track, output_rate));
            let mut entry = if let Some(index) = from_slots {
                self.slots.swap_remove(index)
            } else if let Some(index) = self
                .inbox
                .iter()
                .position(|entry| entry.active.is_some() && entry.matches(track, output_rate))
            {
                self.inbox.remove(index)
            } else {
                continue;
            };
            while let Some(index) = self
                .inbox
                .iter()
                .position(|other| other.matches(track, output_rate))
            {
                let other = self.inbox.remove(index);
                merge(&mut entry, other, &mut self.retired);
            }
            self.scratch.push(entry);
        }
        for unused in self.slots.drain(..) {
            retire_delivery(&mut self.retired, unused);
        }
        std::mem::swap(&mut self.slots, &mut self.scratch);
    }

    /// 出力のフレーム `from` から `out.len() / 2` フレームのうち、トラックの終端の手前までを `out` に足す。
    ///
    /// 続きの位置ならそのまま使い、そうでなければ (使い始め、シーク、ループの折り返し) 予備があれば入れ替え、
    /// なければ今のリサンプラーを作り直さずに使い始め直す。 必要な入力が入力のバッファに収まらなければ `Err`。
    pub fn mix_track(
        &mut self,
        track: &TrackPlayback,
        from: u64,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        let output_rate = self.output_rate;
        if !needs_resampler(track, output_rate) {
            return Ok(());
        }
        let end = track.end_frame(output_rate);
        if from >= end {
            return Ok(());
        }
        let Some(index) = self
            .slots
            .iter()
            .position(|slot| slot.matches(track, output_rate))
        else {
            return Ok(());
        };
        let segment = &*track.segment;
        let channels = usize::from(segment.channels());
        let slot = &mut self.slots[index];
        let Some(active) = slot.active.as_ref() else {
            return Ok(());
        };
        if active.channels() != channels {
            return Ok(());
        }
        if !active.is_continuing_at(from) {
            let spare_fits = slot
                .spare
                .as_ref()
                .is_some_and(|spare| spare.channels() == channels);
            // 手放す場所 (回収スレッドへの送り口の空き) がなければ、予備に入れ替えない。
            if active.has_started()
                && spare_fits
                && self.retired.len() < self.retire_budget
                && let Some(old) = std::mem::replace(&mut slot.active, slot.spare.take())
            {
                retire_box(&mut self.retired, old);
            }
            let source = scale_rounded(from, segment.sample_rate(), output_rate);
            if let Some(active) = slot.active.as_mut() {
                active.start(from, source);
            }
        }
        let frames = ((out.len() / 2) as u64).min(end - from) as usize;
        let Some(input) = TrackInput::of(track) else {
            return Ok(());
        };
        let Some(active) = slot.active.as_mut() else {
            return Ok(());
        };
        let result = active.render_add(&input, frames, out);
        if result.is_err() {
            active.invalidate();
        }
        result
    }

    /// 出力のサンプルレートを変える。 持っているリサンプラーはすべて使い終えたものとする。
    pub fn set_output_rate(&mut self, output_rate: u32) {
        self.output_rate = output_rate;
        for slot in self.slots.drain(..) {
            retire_delivery(&mut self.retired, slot);
        }
        for entry in self.inbox.drain(..) {
            retire_delivery(&mut self.retired, entry);
        }
    }

    /// どのリサンプラーも、次は使い始め直す (コールバックの異常で、再生位置を巻き戻したとき)。
    pub fn invalidate_all(&mut self) {
        for slot in &mut self.slots {
            if let Some(active) = slot.active.as_mut() {
                active.invalidate();
            }
        }
    }

    /// 使っているリサンプラーの数 (予備を含まない)。
    pub fn active_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.active.is_some())
            .count()
    }

    /// `cells` の各要素に、スロット i のトラックが予備を必要としているか (使うものがあり、予備がない) を
    /// 書く: 必要なら識別子 + 1、不要なら 0。 スロットの数より多い要素は 0 にする。
    pub fn publish_spare_wanted(&self, cells: &[std::sync::atomic::AtomicU64]) {
        use std::sync::atomic::Ordering;
        for (index, cell) in cells.iter().enumerate() {
            let value = self
                .slots
                .get(index)
                .filter(|slot| slot.active.is_some() && slot.spare.is_none())
                .map_or(0, |slot| slot.track.0.wrapping_add(1));
            cell.store(value, Ordering::Relaxed);
        }
    }

    /// 予備の数。
    pub fn spare_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.spare.is_some())
            .count()
    }

    #[cfg(test)]
    pub(crate) fn active_serial(&self, track: TrackId) -> Option<u64> {
        self.slots
            .iter()
            .find(|slot| slot.track == track)
            .and_then(|slot| slot.active.as_ref())
            .map(|active| active.serial())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::TrackMix;

    /// 8000 Hz 以上 384000 Hz 以下の、よく使われるサンプルレート。
    const COMMON_RATES: [u32; 14] = [
        8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000,
        352800, 384000,
    ];

    /// 800000 フレームのモノラルの入力 (設定は既定)。
    fn plain(samples: &[f32]) -> TrackInput<'_> {
        TrackInput::new(samples, 1, 800_000, TrackMix::UNITY)
    }

    #[test]
    fn input_buffer_holds_790528_frames_per_channel() {
        assert_eq!(INPUT_BUFFER_FRAMES, 790_528);
        assert_eq!(
            Resampler::new(44100, 48000, 2).input_capacity_frames(),
            790_528
        );
    }

    #[test]
    fn latency_is_half_of_the_output_block() {
        // 44100 → 48000 は 147 フレームと 160 フレームの最小のブロックの 2 倍 (入力 294、出力 320)。
        assert_eq!(Resampler::new(44100, 48000, 1).latency_frames(), 160);
        // 48000 → 44100 は 160 と 147 の 2 倍 (入力 320、出力 294)。
        assert_eq!(Resampler::new(48000, 44100, 1).latency_frames(), 147);
        // 384000 → 8000 は出力のブロックを 32 フレームにする (入力 1536)。
        assert_eq!(Resampler::new(384000, 8000, 1).latency_frames(), 16);
        // 8000 → 384000 は入力のブロックを 256 フレームにする (出力 12288)。
        assert_eq!(Resampler::new(8000, 384000, 1).latency_frames(), 6144);
    }

    #[test]
    fn input_needed_for_the_first_output_includes_the_latency_and_whole_blocks() {
        let resampler = Resampler::new(44100, 48000, 1);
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
        let resampler = Resampler::new(384000, 8000, 1);
        assert_eq!(resampler.input_frames_for(16384), 787_968);
    }

    #[test]
    fn every_common_rate_pair_fits_16384_output_frames_in_the_input_buffer() {
        for track_rate in COMMON_RATES {
            for output_rate in COMMON_RATES {
                if track_rate == output_rate {
                    continue;
                }
                let resampler = Resampler::new(track_rate, output_rate, 1);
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
                        Resampler::new(track_rate, output_rate, 1).uses_fft(),
                        "{track_rate} -> {output_rate}"
                    );
                }
            }
        }
    }

    #[test]
    fn async_resampler_is_used_only_when_the_fft_blocks_exceed_the_input_buffer() {
        // 263509 Hz → 8000 Hz は最大公約数が 1 で、出力のブロック 8000、遅延 4000。
        // (4000 + 16384) ÷ 8000 を切り上げた 3 ブロック × 263509 = 790527 は上限 790528 に収まる。
        assert!(Resampler::new(263_509, 8000, 1).uses_fft());
        // 263511 Hz は 3 ブロック × 263511 = 790533 で上限を 5 フレーム超える。
        assert!(!Resampler::new(263_511, 8000, 1).uses_fft());
        assert!(!Resampler::new(383_999, 8000, 1).uses_fft());
        assert!(!Resampler::new(383_999, 8001, 1).uses_fft());
    }

    #[test]
    fn async_resampler_latency_follows_the_sinc_filter_length() {
        // 383999 Hz → 8000 Hz: フィルターの長さは上限の 128 × 16 = 2048 フレーム。
        // 遅延は 2048 × (8000 ÷ 383999) ÷ 2 - 1 = 20.33 → 20 フレーム。
        assert_eq!(Resampler::new(383_999, 8000, 1).latency_frames(), 20);
        // 263511 Hz → 8000 Hz: 同じく 2048 フレーム。 2048 × (8000 ÷ 263511) ÷ 2 - 1 = 30.09 → 30 フレーム。
        assert_eq!(Resampler::new(263_511, 8000, 1).latency_frames(), 30);
    }

    #[test]
    fn async_resampler_fits_16384_output_frames_at_the_largest_ratio_in_the_input_buffer() {
        for (track_rate, output_rate) in [(383_999, 8000), (383_999, 8001), (263_511, 8000)] {
            let mut resampler = Resampler::new(track_rate, output_rate, 1);
            assert!(!resampler.uses_fft());
            let samples = vec![0.0_f32; 800_000];
            let mut out = vec![0.0_f32; 16384 * 2];
            resampler.start(0, 0);
            resampler
                .render_add(&plain(&samples), 16384, &mut out)
                .unwrap_or_else(|_| panic!("{track_rate} -> {output_rate}"));
            // 16384 フレームの出力に使った入力は、レートの比 × 16384 以上で、入力のバッファに収まる。
            let minimum = 16384 * track_rate as u64 / u64::from(output_rate);
            assert!(
                (minimum..=INPUT_BUFFER_FRAMES as u64).contains(&resampler.next_source),
                "{track_rate} -> {output_rate}: {}",
                resampler.next_source
            );
        }
    }

    #[test]
    fn async_resampler_delay_matches_the_position_of_a_step() {
        // ソースのフレーム `step` から 1.0 になる階段が、出力の時刻 (step - 0.5) × 出力のレート ÷ トラックのレート
        // で 0.5 を横切る。 横切る位置を線形補間で求め、0.5 フレーム以内で合うことを確かめる。
        for (track_rate, output_rate, step) in [
            (383_999_u32, 8000_u32, 192_000_usize),
            (263_511, 8000, 131_755),
            (383_999, 8001, 192_000),
            (300_001, 8000, 150_000),
        ] {
            let mut resampler = Resampler::new(track_rate, output_rate, 1);
            assert!(!resampler.uses_fft());
            let mut samples = vec![0.0_f32; 800_000];
            samples[step..].fill(1.0);
            let mut out = vec![0.0_f32; 16384 * 2];
            resampler.start(0, 0);
            resampler
                .render_add(&plain(&samples), 16384, &mut out)
                .unwrap();
            let left: Vec<f64> = out.chunks(2).map(|frame| f64::from(frame[0])).collect();
            let index = left.iter().position(|value| *value >= 0.5).unwrap();
            let fraction = (0.5 - left[index - 1]) / (left[index] - left[index - 1]);
            let crossing = (index - 1) as f64 + fraction;
            let expected = (step as f64 - 0.5) * f64::from(output_rate) / f64::from(track_rate);
            assert!(
                (crossing - expected).abs() <= 0.5,
                "{track_rate} -> {output_rate}: crossing {crossing}, expected {expected}"
            );
        }
    }
}

#[cfg(test)]
#[path = "resample_golden_tests.rs"]
mod golden_tests;
