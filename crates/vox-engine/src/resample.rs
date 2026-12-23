//! トラックごとのリサンプラー。
//!
//! `Resampler` は vox-dsp の `StreamResampler` (rubato を包む本体) を 1 つ持ち、再生位置との対応
//! (読み始めのソースのフレーム、次に出す出力のフレーム)、トラックの入力の読み出し、左右の係数を掛けて
//! 出力に足す処理を受け持つ。
//! `ResamplerBank` はエンジンがトラックごとに持つリサンプラー (使っているものと予備) の置き場で、
//! スナップショットの差し替えをまたいだ引き継ぎ、作り直し、予備への入れ替えを扱う。
//!
//! オーディオコールバックの中で呼ぶ関数 (`ResamplerBank` のメソッドと `Resampler::render_add`・`start`) は、
//! メモリの確保・解放をしない。 リサンプラーの生成は UI 側 (またはワーカー) が行い、使い終えたものは
//! `ResamplerBank` が一時置き場 (`retired`) に集めて、エンジンが回収スレッドへ送る (`reclaim.rs`)。

// `Vec<Box<Resampler>>` は意図したもの: `Box` を外すと、取り出すときに箱の解放が起きてしまう
// (使い終えたリサンプラーはコールバックの外で、箱ごと解放する)。
#![allow(clippy::vec_box)]

use vox_dsp::{INPUT_BUFFER_FRAMES, ResampleError, StreamResampler};
use vox_model::TrackId;

use crate::mixer::{LayerRoute, Side, SwitchView, add_route_switched, gains_at, paired_previous};
use crate::snapshot::{
    StreamLayer, TrackInput, TrackMix, TrackPlayback, crossfade_frames, scale_rounded,
    uncorrected_is_silent,
};

/// 1 つのエンジンが持つリサンプラーの置き場 (リサンプルするトラックの流れ) の数の上限。 超える分は鳴らさない。
pub const MAX_RESAMPLER_TRACKS: usize = 256;

/// まだスナップショットに使われていないリサンプラーを置いておく数の上限。 満杯のときは、エンジンは
/// 新しい `ResamplerDelivery` を受け取らず、UI からのキューに残す (`ResamplerBank::can_receive`)。
const INBOX_CAPACITY: usize = 512;

/// 使い終えたリサンプラーの一時置き場の大きさ。 手放す場所 (回収スレッドへのキュー) が空かないと送りきれず、
/// 複数のコールバックにまたがって残ることがある。 上限は、`bank` 全体が持つリサンプラーの数で決まる:
/// `slots`・`fading` (各最大 256 トラックの流れ) と `inbox` (最大 512 件) の各 2 個 (使うものと予備) の 2048 個と、
/// 届いた 1 件の 2 個を合わせた 2050 個を、すべて一度に手放す場合でも超えない (使い終えたものは
/// 手放した分だけ `bank` から出るので、置き場の中の数がこれを超えて増えることはない)。
const RETIRED_CAPACITY: usize = 2560;

/// トラックのレートから出力のレートへの、1 トラック分のリサンプラー。
///
/// rubato を包む本体 (方式の選択、遅延、入力のバッファ、出力のブロック、ブロックの処理、遅延の破棄) は
/// vox-dsp の `StreamResampler` が持つ。 ここは、再生位置との対応 (次に入力するソースのフレーム、次に出す
/// 出力のフレーム)、トラックの入力の読み出し (開始位置補正とフェード)、左右の係数を掛けて出力に足す処理を持つ。
pub struct Resampler {
    core: StreamResampler,
    /// 次にリサンプラーへ入力するソースのフレーム番号。
    next_source: u64,
    /// 次に出す出力のフレーム番号 (トラックの出力時刻)。
    next_out: u64,
    started: bool,
    /// 再生中の切り替えの入力の窓の始まりのソースのフレーム (窓は `crossfade_frames(トラックのレート)` フレーム)。
    /// 切り替えの間に最初にこのトラックを混ぜるとき、その時点の `next_source` を入れる。 `start` と切り替えの終わりで消す。
    crossfade_from: Option<u64>,
    #[cfg(test)]
    serial: u64,
}

/// リサンプラーの出力の段で、新旧の係数を切り替える間の係数の変え方。
#[derive(Clone, Copy)]
struct GainRamp {
    /// 古いスナップショットのトラックの係数。
    old: TrackMix,
    /// 切り替えの始まりから、この呼び出しの最初の出力のフレームまでの出力のフレーム数。
    elapsed: u64,
    /// 切り替えの長さ (出力のフレーム数)。
    length: u64,
}

/// リサンプラーの出力の段の、再生中の切り替えの間の足し方。
#[derive(Clone, Copy)]
enum OutputSwitch {
    /// 足し方が同じ。 係数だけを旧から新へ線形に変えて、新しい足し方で足す。
    Gains(GainRamp),
    /// 足し方か、流れの有無が変わる。 古い側を古い足し方と古い係数で `1 − r` 倍、新しい側を新しい足し方と新しい係数で
    /// `r` 倍して足す (`add_route_switched`)。 流れが現れる (消える) ときは、古い (新しい) 側がない。
    Routes {
        old: Option<Side>,
        new: Option<Side>,
        /// 切り替えの始まりから、この呼び出しの最初の出力のフレームまでの出力のフレーム数。
        elapsed: u64,
        /// 切り替えの長さ (出力のフレーム数)。
        length: u64,
    },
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
        Resampler {
            core: StreamResampler::new(track_rate, output_rate, channels, input_frames),
            next_source: 0,
            next_out: 0,
            started: false,
            crossfade_from: None,
            #[cfg(test)]
            serial: next_serial(),
        }
    }

    /// リサンプラーの出力の遅延 (出力のフレーム数)。 使い始めるとき、この分だけ先頭の出力を捨てる。
    pub fn latency_frames(&self) -> usize {
        self.core.latency_frames()
    }

    /// `Fft` を使っているか (`false` なら `Async`)。
    #[cfg(test)]
    pub(crate) fn uses_fft(&self) -> bool {
        self.core.uses_fft()
    }

    /// 入力のバッファの大きさ (1 チャンネルあたりのフレーム数)。
    pub fn input_capacity_frames(&self) -> usize {
        self.core.input_capacity_frames()
    }

    fn channels(&self) -> usize {
        self.core.channels()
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
        self.core.reset();
        self.next_source = source_frame;
        self.next_out = out_frame;
        self.started = true;
        self.crossfade_from = None;
    }

    /// 入力の窓 (長さ `window_frames`) がなければ、または、窓の最後まで入力し終えていれば `true`。
    fn window_is_done(&self, window_frames: u64) -> bool {
        self.crossfade_from
            .is_none_or(|start| self.next_source >= start.saturating_add(window_frames))
    }

    /// 続きから使えない状態にする (次は `start` が要る)。
    fn invalidate(&mut self) {
        self.started = false;
    }

    /// 作った直後と同じ「まだ使い始めていない」状態に戻す (使い回すとき)。 次の `mix_track` は、予備と入れ替えずに
    /// `start` (内部で `StreamResampler::reset`) で使い始める。 切り替えの入力の窓も消す。 メモリの確保・解放をしない。
    fn make_unstarted(&mut self) {
        self.started = false;
        self.crossfade_from = None;
    }

    /// リサンプルした出力を `frames` フレーム、`out` (2 チャンネルのインターリーブ) に足す。
    ///
    /// `input` はトラックの入力で、開始位置補正とフェードを当てた値をリサンプラーへ入れる (補正の前と
    /// トラックの終端より後ろは 0 を入力として与えて flush する)。 出力には `input` の左右の係数
    /// (音量・パン・ミュート・ソロ) を掛けて足す。 入力はこの呼び出しの中で、入力のバッファの先頭から
    /// ブロックごとに並べる。 必要な入力が入力のバッファに収まらなければ `Err` を返す (そのとき内部の状態は
    /// 続きから使えない。 呼び出し側が `invalidate` する)。 メモリの確保・解放をしない。
    #[cfg(test)]
    fn render_add(
        &mut self,
        input_source: &TrackInput<'_>,
        frames: usize,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        self.render_add_switching(input_source, frames, out, None, None, LayerRoute::Stereo)
    }

    /// `render_add` と同じで、再生中の切り替えの間は、入力の窓 (長さは `old` の 2 つ目) の中を旧の入力 `old` の 1 つ目から新しい入力へ混ぜ
    /// (窓の始まりは旧そのもの。 同じ中身のフレームは新しい入力そのもの)、出力の段で係数を `ramp` のとおりに
    /// 旧から新へ変える。 `old` がなければ、窓があっても混ぜない。 リサンプルした左右の値は、`route` の足し方で `out` に足す
    /// (トラックのチャンネル数のままリサンプルしてから、左右に振る)。 `ramp` が `OutputSwitch::Routes` のときは、
    /// 係数と足し方も `ramp` のとおりに古い側と新しい側へ分けて足す。
    fn render_add_switching(
        &mut self,
        input_source: &TrackInput<'_>,
        frames: usize,
        out: &mut [f32],
        old: Option<(&TrackInput<'_>, u64)>,
        ramp: Option<OutputSwitch>,
        route: LayerRoute,
    ) -> Result<(), ResampleError> {
        let mix = input_source.mix;
        let channels = self.channels();
        let window = self
            .crossfade_from
            .zip(old)
            .map(|(start, (old_input, window_frames))| (start, window_frames, old_input));
        let next_source = &mut self.next_source;
        self.core.render(
            frames,
            |dst, needed| {
                // 必要な入力を並べる。 開始位置補正の前と、ソースの終端より後ろは 0。
                input_source.fill(dst, *next_source, needed);
                if let Some((start, window_frames, old)) = window {
                    blend_window(
                        dst,
                        channels,
                        (input_source, old),
                        (*next_source, needed),
                        (start, window_frames),
                    );
                }
                *next_source += needed as u64;
            },
            |produced, samples| {
                for (index, frame) in samples.chunks_exact(channels).enumerate() {
                    let left = frame[0];
                    let right = if channels == 2 { frame[1] } else { left };
                    let target = (produced + index) * 2;
                    let Some(frame) = out[target..].first_chunk_mut::<2>() else {
                        debug_assert!(false, "the resampler produced more than `frames`");
                        continue;
                    };
                    let values = (left, right);
                    let gains = match ramp {
                        Some(OutputSwitch::Routes {
                            old,
                            new,
                            elapsed,
                            length,
                        }) => {
                            add_route_switched(
                                frame,
                                old.map(|side| (side, values)),
                                new.map(|side| (side, values)),
                                elapsed + (produced + index) as u64,
                                length,
                            );
                            continue;
                        }
                        Some(OutputSwitch::Gains(ramp)) => gains_at(
                            ramp.old,
                            mix,
                            ramp.elapsed + (produced + index) as u64,
                            ramp.length,
                        ),
                        None => (mix.left_gain, mix.right_gain),
                    };
                    route.add(frame, values, gains);
                }
            },
        )?;
        self.next_out += frames as u64;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }
}

/// 入力の窓 `[start, start + window_frames)` のうち、`dst` (出力時刻のフレーム `first` から `count` フレームの入力。
/// 新しい入力を並べたもの) の範囲にあるフレームを、旧の入力から新しい入力へ混ぜる。 窓の始まりは旧のサンプルそのもの、
/// それ以外は、同じ中身のサンプルは新しいサンプルそのもの、違う中身のサンプルは線形に切り替える
/// (端の値を線形の式に任せない)。 窓の外と、窓の最後より後ろは新しい入力のまま。 メモリの確保はしない。
fn blend_window(
    dst: &mut [f32],
    channels: usize,
    inputs: (&TrackInput<'_>, &TrackInput<'_>),
    chunk: (u64, usize),
    window: (u64, u64),
) {
    let (input, old_input) = inputs;
    let (first, count) = chunk;
    let (start, window_frames) = window;
    let low = first.max(start);
    let high = (first + count as u64).min(start.saturating_add(window_frames));
    for time in low..high {
        let index = input.index_at(time);
        let old_index = old_input.index_at(time);
        // 新旧のどちらにもサンプルがないフレームは 0 のまま。
        let Some(covered) = index.or(old_index) else {
            continue;
        };
        if input.same_content_at(old_input, covered) {
            continue;
        }
        let at = (time - first) as usize * channels;
        let (old_left, old_right) = old_index.map_or((0.0, 0.0), |old| old_input.frame_at(old));
        let ratio = (time - start) as f32 / window_frames as f32;
        let keep = 1.0 - ratio;
        let blend = |old: f32, new: f32| {
            if time == start {
                old
            } else {
                old * keep + new * ratio
            }
        };
        dst[at] = blend(old_left, dst[at]);
        if channels == 2 {
            dst[at + 1] = blend(old_right, dst[at + 1]);
        }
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
pub(crate) fn needs_resampler(track: &TrackPlayback, output_rate: u32) -> bool {
    let rate = track.sample_rate();
    rate != 0 && rate != output_rate && (1..=2).contains(&track.channels())
}

/// トラックの、リサンプラーが要る流れ (補正後と、あれば補正前)。 リサンプラーが要らないトラックは空。
fn resampled_layers(
    track: &TrackPlayback,
    output_rate: u32,
) -> impl Iterator<Item = StreamLayer> + '_ {
    [StreamLayer::Corrected, StreamLayer::Uncorrected]
        .into_iter()
        .filter(move |layer| needs_resampler(track, output_rate) && track.has_layer(*layer))
}

/// 流れを、`spare_wanted` の 1 つの値にする (下位 1 ビットが流れ、上が識別子 + 1)。 トラックの識別子は
/// セッションの連番なので 2^63 未満とみなす (超えると上位 1 ビットが落ち、別のトラックの値と重なる)。
fn encode_spare_wanted(track: TrackId, layer: StreamLayer) -> u64 {
    let layer_bit = match layer {
        StreamLayer::Corrected => 0,
        StreamLayer::Uncorrected => 1,
    };
    track.0.wrapping_add(1).wrapping_shl(1) | layer_bit
}

/// `encode_spare_wanted` の逆。 0 (予備が要らない) は `None`。
pub(crate) fn decode_spare_wanted(value: u64) -> Option<(TrackId, StreamLayer)> {
    let track = (value >> 1).checked_sub(1)?;
    let layer = if value & 1 == 0 {
        StreamLayer::Corrected
    } else {
        StreamLayer::Uncorrected
    };
    Some((TrackId(track), layer))
}

/// 1 トラック分のリサンプラーと予備。 UI 側からエンジンへの受け渡しの単位で、エンジンの中でも
/// トラックごとの置き場として使う。
///
/// 5 つの値 (`track`、`layer`、`input_version`、`track_rate`、`output_rate`) が、リサンプラーを使うトラックの
/// 流れのスナップショットでの値と一致するときだけ、そのトラックの流れのリサンプラーとして使う。
/// 補正後の流れと補正前の流れ (`StreamLayer`) は、別のリサンプラーの状態を持つ。
pub struct ResamplerDelivery {
    pub track: TrackId,
    /// どの流れのリサンプラーか。
    pub layer: StreamLayer,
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
            && self.layer == other.layer
            && self.input_version == other.input_version
            && self.track_rate == other.track_rate
            && self.output_rate == other.output_rate
    }

    fn matches(&self, track: &TrackPlayback, layer: StreamLayer, output_rate: u32) -> bool {
        self.track == track.track
            && self.layer == layer
            && self.input_version == track.input_version
            && self.track_rate == track.sample_rate()
            && self.output_rate == output_rate
    }

    /// `reuse` の使い回しの元になるか。 入力の版番号以外 (トラック・流れ・トラックのレート・出力のレート) が
    /// 同じで、使うリサンプラーを持つとき。
    fn is_source_for(&self, reuse: &ResamplerReuse) -> bool {
        self.active.is_some()
            && self.track == reuse.track
            && self.layer == reuse.layer
            && self.track_rate == reuse.track_rate
            && self.output_rate == reuse.output_rate
    }
}

/// UI からエンジンへの、リサンプラーの使い回しの指示。 トラックの流れ `track`・`layer` の入力の版番号
/// `input_version` (トラックのレート `track_rate`、出力のレート `output_rate`) には、エンジンが今持っている同じトラック・
/// 流れ・トラックのレートのリサンプラーを使い回せ、という明示の指示。 使い回したリサンプラーは、作った直後と
/// 同じ状態から使い始める。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResamplerReuse {
    pub track: TrackId,
    pub layer: StreamLayer,
    pub input_version: u64,
    pub track_rate: u32,
    pub output_rate: u32,
}

impl ResamplerReuse {
    fn matches(&self, track: &TrackPlayback, layer: StreamLayer, output_rate: u32) -> bool {
        self.track == track.track
            && self.layer == layer
            && self.input_version == track.input_version
            && self.track_rate == track.sample_rate()
            && self.output_rate == output_rate
    }
}

/// 受け渡しの使うリサンプラーのチャンネル数が、トラックと同じか (使うリサンプラーがなければ偽)。
fn entry_has_channels(entry: &ResamplerDelivery, track: &TrackPlayback) -> bool {
    entry
        .active
        .as_ref()
        .is_some_and(|active| active.channels() == usize::from(track.channels()))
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
    /// 再生中の切り替えの間だけ、消えていく補正前の流れのために残すもの。 `slots` と別に持つので、`deliver`・
    /// `adopt_arrived`・`can_adopt`・`publish_spare_wanted` からは見えず、同じ鍵で届いた新しいリサンプラーを取り込まない。
    /// 使うのは `mix_track` の消えていく流れだけ。 切り替えを終えるとき (または切り替えないとき) に `release_fading` で手放す。
    fading: Vec<ResamplerDelivery>,
    /// 届いたが、まだ採用済みのスナップショットで使っていないもの。
    inbox: Vec<ResamplerDelivery>,
    /// 使い終えて、エンジンが回収スレッドへ送るのを待つもの。
    retired: Vec<Box<Resampler>>,
    /// UI の使い回しの指示のうち、元が `slots` にあり、指示に合う入力の版番号のスナップショットがまだ採用されて
    /// いないもの (トラックと流れごとに 1 件)。 採用のときに `slots` の元を引き継ぐ。
    reuses: Vec<ResamplerReuse>,
    /// 使い回しの指示を満たせなかった流れ。 `publish_reuse_failures` が UI から読める場所へ移す。
    failed: Vec<(TrackId, StreamLayer)>,
    /// 1 回のコールバックの中で、リサンプラーの入れ替えで手放してよい個数の上限 (回収スレッドへ送れる
    /// 空きから、すでに置いたものを引いた分)。 足りなければ予備に入れ替えず、今のものを使い続ける。
    retire_budget: usize,
    /// テスト用: 回収スレッドへ送るために取り出した (`pop_retired`) リサンプラーの累計。
    #[cfg(test)]
    retired_total: usize,
}

impl ResamplerBank {
    pub fn new(output_rate: u32) -> Self {
        Self {
            output_rate,
            slots: Vec::with_capacity(MAX_RESAMPLER_TRACKS),
            scratch: Vec::with_capacity(MAX_RESAMPLER_TRACKS),
            fading: Vec::with_capacity(MAX_RESAMPLER_TRACKS),
            inbox: Vec::with_capacity(INBOX_CAPACITY),
            retired: Vec::with_capacity(RETIRED_CAPACITY),
            reuses: Vec::with_capacity(MAX_RESAMPLER_TRACKS),
            failed: Vec::with_capacity(MAX_RESAMPLER_TRACKS),
            retire_budget: 0,
            #[cfg(test)]
            retired_total: 0,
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
        let popped = self.retired.pop();
        #[cfg(test)]
        if popped.is_some() {
            self.retired_total += 1;
        }
        popped
    }

    /// 使い回しの指示 `reuse` を `deliver_reuse` で受け取れるか。 指示の置き場が満杯で、同じトラックと流れの
    /// 指示を置き換えられないときは受け取れない (エンジンは UI からのキューに残す)。 同じトラックと流れは
    /// 置き換えるので、`slots` の流れの数を超えず、実際には起きない。
    pub fn can_receive_reuse(&self, reuse: &ResamplerReuse) -> bool {
        let can = reuse.output_rate != self.output_rate
            || self.reuses.len() < MAX_RESAMPLER_TRACKS
            || self
                .reuses
                .iter()
                .any(|held| held.track == reuse.track && held.layer == reuse.layer);
        debug_assert!(can, "the reuse slots hold at most one per stream");
        can
    }

    /// 使い回しの指示を受け取る。 `can_receive_reuse` が `true` のときに呼ぶ。 手放すのは、重なった受け渡しの
    /// 使うものと予備の最大 `RETIRE_ON_DELIVER` 個。
    ///
    /// UI が指示を送るのは、開始位置の更新 (同じソースのトラックの入力の版番号だけが変わる) に限る。
    /// 同じトラックのチャンネル数は変わらない前提で、`inbox` の受け渡しの書き換えは元のチャンネル数を確かめない
    /// (`slots` の元は採用のときに確かめる)。
    ///
    /// 1. 出力のレートが今と違えば捨てる。
    /// 2. まだ採用されていない受け渡し (`inbox`) に、同じトラック・流れ・トラックのレートで使うリサンプラーを持つ
    ///    ものがあれば、版番号が最も大きいものの鍵を指示の入力の版番号に書き換える (指示は置かない)。
    /// 3. なければ、採用済みの置き場 (`slots`) に同じものがあれば、指示を置く (同じトラックと流れの指示は置き換える)。
    /// 4. どちらにもなければ (元がない)、失敗として知らせる。 指示は置かない。
    pub fn deliver_reuse(&mut self, reuse: ResamplerReuse) {
        if reuse.output_rate != self.output_rate {
            return;
        }
        let newest_in_inbox = self
            .inbox
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.is_source_for(&reuse))
            .max_by_key(|(_, entry)| entry.input_version)
            .map(|(index, _)| index);
        if let Some(index) = newest_in_inbox {
            let mut entry = self.inbox.remove(index);
            entry.input_version = reuse.input_version;
            while let Some(other) = self.inbox.iter().position(|other| other.same_key(&entry)) {
                let other = self.inbox.remove(other);
                merge(&mut entry, other, &mut self.retired);
            }
            // 1 件取り除いたので、空きがある。
            self.inbox.push(entry);
            return;
        }
        if !self.slots.iter().any(|slot| slot.is_source_for(&reuse)) {
            self.report_reuse_failure(reuse.track, reuse.layer);
            return;
        }
        if let Some(held) = self
            .reuses
            .iter_mut()
            .find(|held| held.track == reuse.track && held.layer == reuse.layer)
        {
            *held = reuse;
        } else if self.reuses.len() < MAX_RESAMPLER_TRACKS {
            self.reuses.push(reuse);
        } else {
            // 呼び出し側が `can_receive_reuse` で確かめるので起こらない。
            self.report_reuse_failure(reuse.track, reuse.layer);
        }
    }

    /// 使い回しの指示を満たせなかった流れとして知らせる (同じ流れの知らせが残っていれば足さない)。
    fn report_reuse_failure(&mut self, track: TrackId, layer: StreamLayer) {
        if self.failed.len() < MAX_RESAMPLER_TRACKS && !self.failed.contains(&(track, layer)) {
            self.failed.push((track, layer));
        }
    }

    /// 使い回しを満たせなかった流れを、`cells` (UI が読んで 0 に戻す) の空いている要素に書く。 書けなかった
    /// ものは、次の呼び出しまで残す。 値は `encode_spare_wanted` と同じ。 メモリの確保をしない。
    pub fn publish_reuse_failures(&mut self, cells: &[std::sync::atomic::AtomicU64]) {
        use std::sync::atomic::Ordering;
        let mut index = 0;
        while index < self.failed.len() {
            let (track, layer) = self.failed[index];
            let value = encode_spare_wanted(track, layer);
            let placed = cells
                .iter()
                .any(|cell| cell.load(Ordering::Relaxed) == value)
                || cells
                    .iter()
                    .find(|cell| cell.load(Ordering::Relaxed) == 0)
                    .map(|cell| cell.store(value, Ordering::Relaxed))
                    .is_some();
            if placed {
                self.failed.remove(index);
            } else {
                index += 1;
            }
        }
    }

    /// `track` の流れ `layer` の使い回しの元の `slots` の位置。 使い回しの指示があり、元の使うリサンプラーの
    /// チャンネル数がトラックと同じときだけ。
    fn reuse_source(&self, track: &TrackPlayback, layer: StreamLayer) -> Option<usize> {
        let reuse = self
            .reuses
            .iter()
            .find(|reuse| reuse.matches(track, layer, self.output_rate))?;
        self.slots.iter().position(|slot| {
            slot.is_source_for(reuse)
                && slot
                    .active
                    .as_ref()
                    .is_some_and(|active| active.channels() == usize::from(track.channels()))
        })
    }

    /// `tracks` (採用を待つスナップショット) のトラックに合う使い回しの指示のうち、元のチャンネル数がトラックと
    /// 違って使えないものを取り除き、失敗として知らせる (本物の受け渡しがすでにあれば、指示は要らないので触れない)。
    pub fn reject_unusable_reuses(&mut self, tracks: &[TrackPlayback]) {
        let output_rate = self.output_rate;
        let mut index = 0;
        while index < self.reuses.len() {
            let reuse = self.reuses[index];
            let unusable = tracks.iter().any(|track| {
                resampled_layers(track, output_rate)
                    .any(|layer| reuse.matches(track, layer, output_rate))
                    && !self.slots.iter().chain(self.inbox.iter()).any(|entry| {
                        entry.active.is_some() && entry.matches(track, reuse.layer, output_rate)
                    })
                    && self.reuse_source(track, reuse.layer).is_none()
            });
            if unusable {
                self.reuses.remove(index);
                self.report_reuse_failure(reuse.track, reuse.layer);
            } else {
                index += 1;
            }
        }
    }

    /// 採用の後、使い回しの指示の置き場を片づける。 採用したスナップショット `tracks` が同じトラックの同じ流れで
    /// すでに使った版番号以下のものは取り除く。 `tracks` にないトラックのものは、`tracks` と入れ替える前の
    /// `previous` を合わせた全トラックの版番号の最大値より小さいものだけ取り除く (`purge_stale_inbox` の
    /// `include_removed` と同じ規則。 それ以上は、まだ公開されていない新しいスナップショットの分)。 残ったもののうち、
    /// 元の `slots` が手放されたものは使い回せないので取り除き、失敗として知らせる。
    fn settle_reuses(&mut self, tracks: &[TrackPlayback], previous: &[TrackPlayback]) {
        let newest_published = tracks
            .iter()
            .chain(previous)
            .map(|track| track.input_version)
            .max();
        let mut index = 0;
        while index < self.reuses.len() {
            let reuse = self.reuses[index];
            let adopted = tracks
                .iter()
                .filter(|track| track.track == reuse.track)
                .map(|track| track.input_version)
                .max();
            let stale = match adopted {
                Some(version) => version >= reuse.input_version,
                None => newest_published.is_some_and(|version| reuse.input_version < version),
            };
            if stale {
                self.reuses.remove(index);
            } else if !self.slots.iter().any(|slot| slot.is_source_for(&reuse)) {
                self.reuses.remove(index);
                self.report_reuse_failure(reuse.track, reuse.layer);
            } else {
                index += 1;
            }
        }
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
            for layer in resampled_layers(track, output_rate) {
                if self.slots.len() >= MAX_RESAMPLER_TRACKS
                    || self
                        .slots
                        .iter()
                        .any(|slot| slot.track == track.track && slot.layer == layer)
                {
                    continue;
                }
                let Some(index) = self.inbox.iter().position(|entry| {
                    entry.active.is_some() && entry.matches(track, layer, output_rate)
                }) else {
                    continue;
                };
                let mut entry = self.inbox.remove(index);
                while let Some(index) = self
                    .inbox
                    .iter()
                    .position(|other| other.matches(track, layer, output_rate))
                {
                    let other = self.inbox.remove(index);
                    merge(&mut entry, other, &mut self.retired);
                }
                self.slots.push(entry);
            }
        }
    }

    /// `tracks` を使うのに必要なリサンプラーが、すべて手元にあるか。
    pub fn can_adopt(&self, tracks: &[TrackPlayback]) -> bool {
        tracks.iter().all(|track| {
            resampled_layers(track, self.output_rate).all(|layer| {
                self.slots.iter().any(|entry| {
                    entry.active.is_some() && entry.matches(track, layer, self.output_rate)
                }) || self.inbox.iter().any(|entry| {
                    let found =
                        entry.active.is_some() && entry.matches(track, layer, self.output_rate);
                    // 使い回しで鍵を書き換えた受け渡しは、元のチャンネル数を確かめていない (UI が指示を送るのは
                    // 同じソースのトラックだけなので、トラックと同じはず)。
                    debug_assert!(
                        !found || entry_has_channels(entry, track),
                        "an inbox resampler has another channel count than its track"
                    );
                    found
                }) || self.reuse_source(track, layer).is_some()
            })
        })
    }

    /// `tracks` を使い始める。 `can_adopt(tracks)` が `true` のときに呼ぶ。 4 つの値が変わらないトラックは
    /// それまでのリサンプラーを状態ごと引き継ぎ、変わったものと、`tracks` にないものは使い終えたものとする。
    ///
    /// ただし、`previous` (入れ替える前に使っていたトラック) の補正前の流れが、組になる新しいトラックでは消える
    /// (比較をやめる) ときは、その流れのリサンプラーを `fading` に移して残す。 再生中の切り替えの間、消えていく音を流すため。
    /// 残した分は、切り替えを終えるとき (または切り替えを始めないとき) に `release_fading` で手放す。
    pub fn adopt(&mut self, tracks: &[TrackPlayback], previous: &[TrackPlayback]) {
        let output_rate = self.output_rate;
        for track in tracks {
            for layer in resampled_layers(track, output_rate) {
                if self.scratch.len() >= MAX_RESAMPLER_TRACKS
                    || self
                        .scratch
                        .iter()
                        .any(|entry| entry.track == track.track && entry.layer == layer)
                {
                    continue;
                }
                let from_slots = self.slots.iter().position(|entry| {
                    entry.active.is_some() && entry.matches(track, layer, output_rate)
                });
                let mut entry = if let Some(index) = from_slots {
                    self.slots.swap_remove(index)
                } else if let Some(index) = self.inbox.iter().position(|entry| {
                    entry.active.is_some() && entry.matches(track, layer, output_rate)
                }) {
                    let entry = self.inbox.remove(index);
                    debug_assert!(
                        entry_has_channels(&entry, track),
                        "an inbox resampler has another channel count than its track"
                    );
                    entry
                } else if let Some(index) = self.reuse_source(track, layer) {
                    // UI の指示で、元を新しい版番号の流れに使い回す。 作った直後と同じ状態から使い始める
                    // (予備はそのまま引き継ぐ)。
                    let mut entry = self.slots.swap_remove(index);
                    entry.input_version = track.input_version;
                    if let Some(active) = entry.active.as_mut() {
                        active.make_unstarted();
                    }
                    entry
                } else {
                    continue;
                };
                while let Some(index) = self
                    .inbox
                    .iter()
                    .position(|other| other.matches(track, layer, output_rate))
                {
                    let other = self.inbox.remove(index);
                    merge(&mut entry, other, &mut self.retired);
                }
                self.scratch.push(entry);
            }
        }
        for track in tracks {
            for old in previous.iter().filter(|old| track.pairs_with(old)) {
                for layer in resampled_layers(old, output_rate) {
                    if track.has_layer(layer)
                        || self.fading.len() >= MAX_RESAMPLER_TRACKS
                        || self
                            .fading
                            .iter()
                            .any(|entry| entry.track == track.track && entry.layer == layer)
                    {
                        continue;
                    }
                    if let Some(index) = self.slots.iter().position(|entry| {
                        entry.active.is_some() && entry.matches(old, layer, output_rate)
                    }) {
                        let kept = self.slots.swap_remove(index);
                        self.fading.push(kept);
                    }
                }
            }
        }
        for unused in self.slots.drain(..) {
            retire_delivery(&mut self.retired, unused);
        }
        std::mem::swap(&mut self.slots, &mut self.scratch);
        self.settle_reuses(tracks, previous);
    }

    /// 消えていく流れのために残していたリサンプラー (`fading`) を、使い終えたものとする。
    pub(crate) fn release_fading(&mut self) {
        for entry in self.fading.drain(..) {
            retire_delivery(&mut self.retired, entry);
        }
    }

    /// トラックの流れ `layer` を、出力のフレーム `from` から `out.len() / 2` フレームのうち、トラックの終端の手前まで
    /// `out` に足す。 補正前の流れは、トラックが聞こえないとき (係数が 0 で、切り替えで混ぜる古い係数も 0) は足さず、
    /// リサンプラーにも触れない (聞こえるようになったときは、続きの位置でなく、使い始め直す)。
    ///
    /// 続きの位置ならそのまま使い、そうでなければ (使い始め、シーク、ループの折り返し) 予備があれば入れ替え、
    /// なければ今のリサンプラーを作り直さずに使い始め直す。 必要な入力が入力のバッファに収まらなければ `Err`。
    ///
    /// 新しいトラックが流れを持たず、古いトラックが持つとき (補正前の流れが消える切り替え) は、古いトラックの流れを
    /// 切り替えの長さの間だけ、古い係数で足す (その間、古い流れのリサンプラーは、`adopt` が `fading` に残している)。
    pub(crate) fn mix_track(
        &mut self,
        track: &TrackPlayback,
        layer: StreamLayer,
        switch: Option<SwitchView<'_>>,
        from: u64,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        let output_rate = self.output_rate;
        if !needs_resampler(track, output_rate) {
            return Ok(());
        }
        // 再生中の切り替えの間で、同じ流れを持つ、組になる古いトラックがあるときだけ、入力の窓の中を新旧で混ぜ、
        // 係数を旧から新へ変える。
        let paired = paired_previous(track, switch);
        let previous = paired.filter(|(_, old)| old.has_layer(layer));
        // 切り替えの長さの途中の、組になる古いトラックと、それが同じ流れを持つとき。
        let in_progress = paired.filter(|(switch, _)| switch.elapsed < switch.length);
        let live = in_progress.filter(|(_, old)| old.has_layer(layer));
        let new_has = track.has_layer(layer);
        if !new_has && live.is_none() {
            return Ok(());
        }
        let end = track.end_frame(output_rate);
        // 新しいトラックが流れを持たないときは、切り替えのために残した `fading` のリサンプラーを使う。
        let slots = if new_has {
            &mut self.slots
        } else {
            &mut self.fading
        };
        let Some(index) = slots
            .iter()
            .position(|slot| slot.matches(track, layer, output_rate))
        else {
            return Ok(());
        };
        if layer == StreamLayer::Uncorrected
            && uncorrected_is_silent(new_has.then_some(track), live.map(|(_, old)| old))
        {
            // 聞こえない間は入力が進まないので、切り替えの入力の窓も消す (開けたままだと切り替えが終わらない)。
            if let Some(active) = slots[index].active.as_mut() {
                active.crossfade_from = None;
            }
            return Ok(());
        }
        if from >= end {
            // トラックの終端に達して入力が進まなくなったので、切り替えの入力の窓を消す。
            if let Some(active) = slots[index].active.as_mut() {
                active.crossfade_from = None;
            }
            return Ok(());
        }
        let channels = usize::from(track.channels());
        let slot = &mut slots[index];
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
            let source = scale_rounded(from, track.sample_rate(), output_rate);
            if let Some(active) = slot.active.as_mut() {
                active.start(from, source);
            }
        }
        let mut frames = ((out.len() / 2) as u64).min(end - from) as usize;
        // 新しいトラックが流れを持たないときは、古いトラックの流れを読む (切り替えの長さの分だけ。 その後ろは足さない)。
        let input = match (new_has, live) {
            (true, _) => track.layer_input(layer),
            (false, Some((switch, old))) => {
                frames = frames.min((switch.length - switch.elapsed) as usize);
                old.layer_input(layer)
            }
            (false, None) => return Ok(()),
        };
        let Some(input) = input else {
            return Ok(());
        };
        let Some(active) = slot.active.as_mut() else {
            return Ok(());
        };
        let old_input = previous
            .filter(|_| new_has)
            .and_then(|(_, old)| old.layer_input(layer));
        let window_frames = crossfade_frames(track.sample_rate());
        // 足し方か流れの有無が変わる切り替えか。 そうなら、古い側と新しい側を別々に足して混ぜる。
        // 足し方の変更と要素の列の変更が同時に起きたときは、古い側と新しい側がリサンプラーの 1 つの出力
        // (入力の窓で新旧を混ぜた値) を共有するので、式は近似になる (比較だけの変更では、中身が同じなので厳密)。
        let route = LayerRoute::of(track, layer);
        let routes_change = in_progress.is_some()
            && (new_has != live.is_some()
                || live.is_some_and(|(_, old)| LayerRoute::of(old, layer) != route));
        let ramp = if routes_change {
            in_progress.map(|(switch, old)| OutputSwitch::Routes {
                old: live.map(|_| Side::of(old, layer)),
                new: new_has.then(|| Side::of(track, layer)),
                elapsed: switch.elapsed,
                length: switch.length,
            })
        } else {
            live.map(|(switch, old)| {
                OutputSwitch::Gains(GainRamp {
                    old: old.mix,
                    elapsed: switch.elapsed,
                    length: switch.length,
                })
            })
        };
        if switch.is_none() || old_input.is_none() {
            active.crossfade_from = None;
        } else if ramp.is_some() && active.crossfade_from.is_none() {
            // 切り替えの間に最初にこのトラックを混ぜるとき、まだ入力していない最初のソースのフレームから窓を始める。
            active.crossfade_from = Some(active.next_source);
        }
        let result = active.render_add_switching(
            &input,
            frames,
            out,
            old_input.as_ref().map(|old| (old, window_frames)),
            ramp,
            route,
        );
        if result.is_err() {
            active.invalidate();
        }
        result
    }

    /// 再生中の切り替えの間に、どのリサンプラーも入力の窓を終えているか (窓を持たないか、窓の最後まで入力し終えているか)。
    pub(crate) fn crossfades_settled(&self) -> bool {
        self.slots.iter().all(|slot| {
            slot.active
                .as_ref()
                .is_none_or(|active| active.window_is_done(crossfade_frames(slot.track_rate)))
        })
    }

    /// 再生中の切り替えを終える (どのリサンプラーも入力の窓を捨てる)。
    pub(crate) fn end_switch(&mut self) {
        for slot in &mut self.slots {
            if let Some(active) = slot.active.as_mut() {
                active.crossfade_from = None;
            }
        }
    }

    /// 出力のサンプルレートを変える。 持っているリサンプラーはすべて使い終えたものとする。
    pub fn set_output_rate(&mut self, output_rate: u32) {
        self.output_rate = output_rate;
        for slot in self.slots.drain(..) {
            retire_delivery(&mut self.retired, slot);
        }
        for entry in self.fading.drain(..) {
            retire_delivery(&mut self.retired, entry);
        }
        for entry in self.inbox.drain(..) {
            retire_delivery(&mut self.retired, entry);
        }
        self.reuses.clear();
        self.failed.clear();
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

    /// `cells` の各要素に、スロット i のトラックの流れが予備を必要としているか (使うものがあり、予備がない) を
    /// 書く: 必要なら (識別子 + 1) × 2 + 流れ (補正後は 0、補正前は 1。 `encode_spare_wanted`)、不要なら 0。
    /// スロットの数より多い要素は 0 にする。
    pub fn publish_spare_wanted(&self, cells: &[std::sync::atomic::AtomicU64]) {
        use std::sync::atomic::Ordering;
        for (index, cell) in cells.iter().enumerate() {
            let value = self
                .slots
                .get(index)
                .filter(|slot| slot.active.is_some() && slot.spare.is_none())
                .map_or(0, |slot| encode_spare_wanted(slot.track, slot.layer));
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

    /// 切り替えの間だけ残している、消えていく流れのリサンプラーの数。
    #[cfg(test)]
    pub(crate) fn fading_count(&self) -> usize {
        self.fading.len()
    }

    /// テスト用: 回収スレッドへ送るために取り出したリサンプラーの累計。
    #[cfg(test)]
    pub(crate) fn retired_total(&self) -> usize {
        self.retired_total
    }

    /// テスト用: 使い回しの指示の置き場にある数。
    #[cfg(test)]
    pub(crate) fn reuse_count(&self) -> usize {
        self.reuses.len()
    }

    /// テスト用: まだ採用済みのスナップショットで使っていない受け渡しの数。
    #[cfg(test)]
    pub(crate) fn inbox_count(&self) -> usize {
        self.inbox.len()
    }

    #[cfg(test)]
    pub(crate) fn active_serial(&self, track: TrackId) -> Option<u64> {
        self.slots
            .iter()
            .find(|slot| slot.track == track && slot.layer == StreamLayer::Corrected)
            .and_then(|slot| slot.active.as_ref())
            .map(|active| active.serial())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::{PlaybackSegment, TrackMix};
    use crate::test_support::whole_segments;

    /// 800000 フレームのモノラルの入力 (設定は既定)。
    fn plain(segments: &[PlaybackSegment]) -> TrackInput<'_> {
        TrackInput::new(segments, 1, TrackMix::UNITY)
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
    fn async_resampler_fits_16384_output_frames_at_the_largest_ratio_in_the_input_buffer() {
        for (track_rate, output_rate) in [(383_999, 8000), (383_999, 8001), (263_511, 8000)] {
            let mut resampler = Resampler::new(track_rate, output_rate, 1);
            assert!(!resampler.uses_fft());
            let segments = whole_segments(vec![0.0_f32; 800_000], 1, track_rate);
            let mut out = vec![0.0_f32; 16384 * 2];
            resampler.start(0, 0);
            resampler
                .render_add(&plain(&segments), 16384, &mut out)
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
            let segments = whole_segments(samples, 1, track_rate);
            resampler
                .render_add(&plain(&segments), 16384, &mut out)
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
