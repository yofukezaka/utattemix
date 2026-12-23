//! 再生用スナップショット。エンジンが再生に使う、トラックとセグメントの一覧。

use std::sync::Arc;

use vox_model::{FrameCount, FrameOffset, OutputSpan, SourceFrame, TrackFrame, TrackId};

/// エンジンが読むレンダリング済みのサンプル (セグメント)。
///
/// vox-core が vox-render の `Segment` を包んで実装する。
pub trait SegmentSamples: Send + Sync {
    /// インターリーブされたサンプル。長さは `frames() × channels()` 以上とする。
    fn interleaved(&self) -> &[f32];
    /// チャンネル数 (1 か 2)。
    fn channels(&self) -> u16;
    /// サンプルレート (Hz)。
    fn sample_rate(&self) -> u32;
    /// フレーム数。
    fn frames(&self) -> FrameCount;
}

/// トラックの設定から UI 側で求めた、ミキサーが使う係数。 オーディオコールバックは計算せずに読むだけ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackMix {
    /// 左の係数 (音量とパンとミュート・ソロ (`audible`) を掛けた値)。 リサンプルの後に掛ける。
    pub left_gain: f32,
    /// 右の係数。
    pub right_gain: f32,
    /// フェードインの長さ (トラックのサンプル数)。
    pub fade_in: FrameCount,
    /// フェードアウトの長さ (トラックのサンプル数)。
    pub fade_out: FrameCount,
    /// 開始位置補正 (トラックのサンプルレートのサンプル数。 正なら後ろへずらす)。
    pub offset: FrameOffset,
}

impl TrackMix {
    /// 既定の設定 (係数 1.0、フェードと開始位置補正なし)。 出力は設定を持たないときと同じ。
    pub const UNITY: TrackMix = TrackMix {
        left_gain: 1.0,
        right_gain: 1.0,
        fade_in: FrameCount(0),
        fade_out: FrameCount(0),
        offset: FrameOffset(0),
    };

    /// 左右の係数がどちらも 0.0 か (ミュートか、ほかのトラックのソロ)。 足しても音にならない。
    pub(crate) fn is_silent(&self) -> bool {
        self.left_gain == 0.0 && self.right_gain == 0.0
    }

    /// 設定から係数を求める。 係数は `f64` で求めて `f32` にする。
    ///
    /// 音量は 10^(`volume_db` ÷ 20)、パンの左は min(1.0, 1.0 − `pan`)、右は min(1.0, 1.0 + `pan`)。
    /// `audible` が偽 (ミュートか、ほかのトラックのソロ) なら左右とも 0.0。
    ///
    /// 前提: `pan` は -1.0 以上 1.0 以下、`volume_db` は有限 (どちらもドキュメントのトラックの設定の範囲で、
    /// vox-core のコマンドが範囲の端にして適用する)。 範囲の外や NaN を渡すと、係数が負や NaN になる。
    pub fn new(
        volume_db: f64,
        pan: f64,
        audible: bool,
        fade_in: FrameCount,
        fade_out: FrameCount,
        offset: FrameOffset,
    ) -> TrackMix {
        let (left_gain, right_gain) = if audible {
            let volume = 10.0_f64.powf(volume_db / 20.0);
            let left = (1.0_f64 - pan).min(1.0);
            let right = (1.0_f64 + pan).min(1.0);
            ((volume * left) as f32, (volume * right) as f32)
        } else {
            (0.0, 0.0)
        };
        TrackMix {
            left_gain,
            right_gain,
            fade_in,
            fade_out,
            offset,
        }
    }
}

/// トラックの出力の形 (比較して聴くときの、補正前の音の足し方)。 比較の設定と、トラックの役割から vox-core が決める。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CompareRoute {
    /// 比較しない。 補正後の音だけを、今までどおりに足す。 `uncorrected` は `None`。
    #[default]
    Off,
    /// 補正前の音を、補正後の音と重ねて足す (同じ係数)。
    Overlay,
    /// 補正前の音を左のチャンネルだけに、補正後の音を右のチャンネルだけに足す。
    Split,
}

/// トラックが出す音の流れ。 補正後の列 (`TrackPlayback::segments`) と、補正前の列 (`TrackPlayback::uncorrected`) は、
/// それぞれ別の流れで、リサンプルするトラックでは別のリサンプラーの状態を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamLayer {
    /// 補正後 (編集と補正を当てた音。 `TrackPlayback::segments`)。
    Corrected,
    /// 補正前 (読み込んだ音源のまま。 `TrackPlayback::uncorrected`)。
    Uncorrected,
}

/// 再生用スナップショットのトラックを、開始位置補正を足す前の出力時刻で区切った 1 つの要素。
#[derive(Clone)]
pub struct PlaybackSegment {
    /// この要素が受け持つ、出力時刻の範囲 (開始位置補正を足す前。 `start` は 0 以上)。 長さは、空の音源の
    /// 列の要素だけ 0。
    pub span: OutputSpan,
    pub content: SegmentContent,
}

/// 要素のサンプルの置き場。
#[derive(Clone)]
pub enum SegmentContent {
    /// 音源の全体 (フレーム番号は元音源時刻)。 `source_start` は要素の出力の始まりに当たる元音源時刻で、
    /// 出力時刻 `t` の音源のフレームは `t - 要素の出力の始まり + source_start`。
    Source {
        samples: Arc<dyn SegmentSamples>,
        source_start: SourceFrame,
    },
    /// レンダリングした結果。 `span` の長さだけのサンプルを持ち、`出力時刻 - 要素の出力の始まり` で読む。
    Rendered(Arc<dyn SegmentSamples>),
}

impl SegmentContent {
    /// 置き場のサンプル。
    pub(crate) fn samples(&self) -> &dyn SegmentSamples {
        match self {
            SegmentContent::Source { samples, .. } | SegmentContent::Rendered(samples) => {
                &**samples
            }
        }
    }
}

impl PlaybackSegment {
    /// 要素の出力時刻の始まり (負は 0)。
    pub fn output_start(&self) -> u64 {
        u64::try_from(self.span.start.0).unwrap_or(0)
    }

    /// 要素の出力時刻の終わり (含まない)。 飽和加算。
    pub fn output_end(&self) -> u64 {
        self.output_start().saturating_add(self.span.len.0)
    }

    /// `Source` の要素で、出力時刻 `output` の音源のフレーム (元音源時刻)。
    /// `output - 出力の始まり + source_start` を符号つきで求める。 `Rendered` と、負や `u64` の外は `None`。
    pub fn source_frame(&self, output: u64) -> Option<u64> {
        let SegmentContent::Source { source_start, .. } = &self.content else {
            return None;
        };
        let frame =
            i128::from(output) - i128::from(self.output_start()) + i128::from(source_start.0);
        u64::try_from(frame).ok()
    }

    /// 出力時刻 `output` を、要素のサンプルの置き場のフレーム番号にする。 `Source` は音源のフレーム
    /// (`source_frame`)、`Rendered` は `output - 出力の始まり`。 要素の外の負や `u64` の外は `None`。
    fn sample_frame(&self, output: u64) -> Option<u64> {
        match self.content {
            SegmentContent::Source { .. } => self.source_frame(output),
            SegmentContent::Rendered(_) => output.checked_sub(self.output_start()),
        }
    }

    /// 同じ中身か (同じ出力時刻で同じ音を読むか)。 両方 `Source` なら、`出力の始まり - source_start` (音源の参照の
    /// ずれ。 符号つき) が等しいときだけ真 (音源は同じトラックの同じものを指す)。 両方 `Rendered` なら、サンプルの
    /// 置き場が同じもの (`Arc` のデータのポインタが等しい) で、かつ出力の始まりが等しいときだけ真。 種類が違えば偽。
    pub fn same_content(&self, other: &PlaybackSegment) -> bool {
        match (&self.content, &other.content) {
            (
                SegmentContent::Source {
                    source_start: left, ..
                },
                SegmentContent::Source {
                    source_start: right,
                    ..
                },
            ) => {
                i128::from(self.output_start()) - i128::from(left.0)
                    == i128::from(other.output_start()) - i128::from(right.0)
            }
            (SegmentContent::Rendered(left), SegmentContent::Rendered(right)) => {
                std::ptr::addr_eq(Arc::as_ptr(left), Arc::as_ptr(right))
                    && self.output_start() == other.output_start()
            }
            _ => false,
        }
    }
}

/// 1 トラック分の入力の読み出し。 開始位置補正とフェードを、トラックのサンプルレートのサンプルに当てる。
///
/// 「出力時刻のフレーム」は、トラックのサンプルレートで数えた出力時刻 (トラックのサンプル + 開始位置補正)。
/// 補正とフェードはリサンプルの前に当てるため、リサンプラーにはこの値を入れる。 トラックのサンプルの番号は、
/// 要素の列の全体で数えた出力時刻 (開始位置補正を足す前) のフレーム番号で、要素の境で補正とフェードがずれることはない。
/// メモリの確保はしない。
pub(crate) struct TrackInput<'a> {
    segments: &'a [PlaybackSegment],
    channels: usize,
    /// トラックのフレーム数 (最後の要素の終わり)。 読む範囲の終わりで、フェードアウトの基準になる。 要素のサンプルが
    /// 範囲より短くても、この値で切る (読めないフレームも、`index_at` は `Some` を返し、`frame_at`・`fill` は 0.0 にする)。
    length: u64,
    pub(crate) mix: TrackMix,
}

impl<'a> TrackInput<'a> {
    /// `segments` (出力時刻の順に、隙間も重なりもなく覆う列。 `channels` は 1 か 2) を読む。
    pub(crate) fn new(segments: &'a [PlaybackSegment], channels: usize, mix: TrackMix) -> Self {
        Self {
            segments,
            channels: channels.max(1),
            length: segments.last().map_or(0, PlaybackSegment::output_end),
            mix,
        }
    }

    /// トラック `track` の入力。 チャンネル数が 1 か 2 でなければ `None`。
    pub(crate) fn of(track: &'a TrackPlayback) -> Option<Self> {
        let channels = usize::from(track.channels());
        (1..=2)
            .contains(&channels)
            .then(|| Self::new(&track.segments, channels, track.mix))
    }

    /// 出力時刻のフレーム `frame` (開始位置補正を足す前) を含む (または、その後ろで最初の) 要素の番号。
    fn element_index(&self, frame: u64) -> usize {
        self.segments
            .partition_point(|segment| segment.output_end() <= frame)
    }

    /// 出力時刻のフレーム `index` (開始位置補正を足す前) が、新旧で同じ中身か。 フレームを覆う要素を新旧それぞれ二分探索で探し、
    /// 両方とも覆う要素がなければ真、片方だけなら偽、両方にあれば `PlaybackSegment::same_content`。
    ///
    /// 再生中の切り替えの間だけ、フレームごとに呼ぶ (メモリの確保はしない)。
    pub(crate) fn same_content_at(&self, previous: &TrackInput<'_>, index: u64) -> bool {
        match (self.covering(index), previous.covering(index)) {
            (None, None) => true,
            (Some(new), Some(old)) => new.same_content(old),
            _ => false,
        }
    }

    /// 出力時刻のフレーム `index` を覆う要素。 どの要素にも覆われていなければ `None`。
    fn covering(&self, index: u64) -> Option<&'a PlaybackSegment> {
        self.segments
            .get(self.element_index(index))
            .filter(|segment| segment.output_start() <= index)
    }

    /// トラックのサンプル `index` のフェードの係数 (どちらのフェードにも当たらなければ 1.0)。
    fn fade_factor(&self, index: u64) -> f32 {
        let mut factor = 1.0_f32;
        if index < self.mix.fade_in.0 {
            factor *= (index as f64 / self.mix.fade_in.0 as f64) as f32;
        }
        if self.mix.fade_out.0 > 0 && index >= self.length.saturating_sub(self.mix.fade_out.0) {
            let remaining = self.length.saturating_sub(1).saturating_sub(index);
            factor *= (remaining as f64 / self.mix.fade_out.0 as f64) as f32;
        }
        factor
    }

    fn has_fade(&self) -> bool {
        self.mix.fade_in.0 > 0 || self.mix.fade_out.0 > 0
    }

    /// トラックのサンプル `index` (読める範囲の中) の (左, 右)。 フェードを掛け、音量・パンは掛けない。
    /// モノラルは左右に同じ値を返す。 どの要素にも覆われていない (または、要素のサンプルが足りない) フレームは
    /// 0.0。
    pub(crate) fn frame_at(&self, index: u64) -> (f32, f32) {
        let Some(segment) = self.segments.get(self.element_index(index)) else {
            return (0.0, 0.0);
        };
        if index < segment.output_start() {
            return (0.0, 0.0);
        }
        let samples = segment.content.samples().interleaved();
        let Some(sample_frame) = segment.sample_frame(index) else {
            return (0.0, 0.0);
        };
        let base_at = usize::try_from(sample_frame)
            .unwrap_or(usize::MAX)
            .saturating_mul(self.channels);
        let Some(&left) = samples.get(base_at) else {
            return (0.0, 0.0);
        };
        let right = if self.channels == 2 {
            samples.get(base_at + 1).copied().unwrap_or(0.0)
        } else {
            left
        };
        if self.has_fade() {
            let factor = self.fade_factor(index);
            (left * factor, right * factor)
        } else {
            (left, right)
        }
    }

    /// 出力時刻のフレーム `time` がトラックのサンプルに当たるなら、その番号。
    /// 開始位置補正の前 (番号が負) と、読める範囲の後ろは `None`。
    pub(crate) fn index_at(&self, time: u64) -> Option<u64> {
        let index = i64::try_from(time).ok()?.checked_sub(self.mix.offset.0)?;
        u64::try_from(index)
            .ok()
            .filter(|index| *index < self.length)
    }

    /// 出力時刻のフレーム `first` から `count` フレームを `dst` (インターリーブ、`count × チャンネル数`
    /// サンプル) に書く。 開始位置補正の前と、トラックの終端の後ろは 0.0。 列の要素をまたぐときは、要素ごとの
    /// 区間に分けて書く (要素が 1 つなら、区間は 1 つ)。
    pub(crate) fn fill(&self, dst: &mut [f32], first: u64, count: usize) {
        let channels = self.channels;
        dst[..count * channels].fill(0.0);
        let Ok(first) = i64::try_from(first) else {
            return;
        };
        let first_index = first.saturating_sub(self.mix.offset.0);
        // 出力時刻のフレーム `first` から、トラックの先頭までのフレーム数 (補正の前の無音)。
        let skipped = usize::try_from(first_index.saturating_neg().max(0))
            .unwrap_or(usize::MAX)
            .min(count);
        let start = u64::try_from(first_index).unwrap_or(0);
        if skipped >= count || start >= self.length {
            return;
        }
        let copied = ((count - skipped) as u64).min(self.length - start);
        let stop = start + copied;
        let mut position = start;
        let mut element = self.element_index(position);
        while position < stop {
            let Some(segment) = self.segments.get(element) else {
                break;
            };
            let segment_start = segment.output_start();
            if position < segment_start {
                // どの要素にも覆われていない区間は無音のまま。
                position = segment_start.min(stop);
                continue;
            }
            let samples = segment.content.samples().interleaved();
            // 要素の終わりと、サンプルのある範囲の終わりの小さい方まで。 読めないフレーム (音源の外) は無音のまま。
            let sample_frame = segment.sample_frame(position);
            let readable = sample_frame.map_or(0, |frame| {
                ((samples.len() / channels) as u64).saturating_sub(frame)
            });
            let end = segment
                .output_end()
                .min(stop)
                .min(position.saturating_add(readable));
            if let Some(sample_frame) = sample_frame
                && position < end
            {
                let frames = (end - position) as usize;
                let source = sample_frame as usize * channels;
                let target = (skipped + (position - start) as usize) * channels;
                if self.has_fade() {
                    for k in 0..frames {
                        let factor = self.fade_factor(position + k as u64);
                        for channel in 0..channels {
                            dst[target + k * channels + channel] =
                                samples[source + k * channels + channel] * factor;
                        }
                    }
                } else {
                    dst[target..target + frames * channels]
                        .copy_from_slice(&samples[source..source + frames * channels]);
                }
            }
            position = position.max(segment.output_end().min(stop));
            element += 1;
        }
    }
}

/// 再生用スナップショットの 1 トラック分。
#[derive(Clone)]
pub struct TrackPlayback {
    pub track: TrackId,
    /// 音源の全体を出力時刻 (開始位置補正を足す前) の順に覆うセグメントの列。 列の中身が変わっても `input_version` は変えない。
    pub segments: Arc<[PlaybackSegment]>,
    /// トラックの入力が不連続になったことをエンジンに知らせる番号 (リサンプラーの作り直しの判定に使う)。
    pub input_version: u64,
    /// 音量・パン・フェード・開始位置補正の係数。
    pub mix: TrackMix,
    /// 補正前の音 (読み込んだ音源のまま) の列。 補正後の列と同じサンプルレート・チャンネル数・フレーム数で、
    /// `compare` が `Off` のときだけ `None`。 `Some` のときは、`mix` の開始位置補正とフェードを補正後と同じに当てて読む。
    pub uncorrected: Option<Arc<[PlaybackSegment]>>,
    /// 出力の形。 `Off` なら、補正後の音だけを今までと同じ経路で足す。
    pub compare: CompareRoute,
}

impl TrackPlayback {
    /// トラックのサンプルレート (Hz)。 先頭の要素から。 列が空なら 0。
    pub fn sample_rate(&self) -> u32 {
        self.segments
            .first()
            .map_or(0, |segment| segment.content.samples().sample_rate())
    }

    /// トラックのチャンネル数。 先頭の要素から。 列が空なら 0。
    pub fn channels(&self) -> u16 {
        self.segments
            .first()
            .map_or(0, |segment| segment.content.samples().channels())
    }

    /// トラックのフレーム数。 最後の要素の出力の終わり。 列が空なら 0。
    pub fn frames(&self) -> FrameCount {
        FrameCount(self.segments.last().map_or(0, PlaybackSegment::output_end))
    }

    /// 流れ `layer` の入力。 補正前の流れは、`has_layer` が真のときだけ。 チャンネル数が 1 か 2 でなければ `None`。
    /// 係数は `mix` (どちらの流れも同じ)。
    pub(crate) fn layer_input(&self, layer: StreamLayer) -> Option<TrackInput<'_>> {
        match layer {
            StreamLayer::Corrected => TrackInput::of(self),
            StreamLayer::Uncorrected => {
                let channels = usize::from(self.channels());
                if !self.has_layer(layer) || !(1..=2).contains(&channels) {
                    return None;
                }
                Some(TrackInput::new(
                    self.uncorrected.as_deref()?,
                    channels,
                    self.mix,
                ))
            }
        }
    }

    /// 流れ `layer` を鳴らすか。 補正後は常に。 補正前は、出力の形が `Off` でなく、`uncorrected` が `Some` のとき。
    pub fn has_layer(&self, layer: StreamLayer) -> bool {
        match layer {
            StreamLayer::Corrected => true,
            StreamLayer::Uncorrected => {
                self.compare != CompareRoute::Off && self.uncorrected.is_some()
            }
        }
    }

    /// 音源の全体を、ずれなしで `Source` の 1 要素 (出力時刻 `[0, segment.frames())`、元音源時刻 0 から) で覆う列。
    /// 編集値を持つフレーズも時間の編集もないトラックの列。 音源のフレーム数が 0 なら、長さ 0 の要素を 1 つ作る
    /// (サンプルレートとチャンネル数を先頭の要素から得るため)。
    pub fn whole_source(segment: Arc<dyn SegmentSamples>) -> Arc<[PlaybackSegment]> {
        Arc::from([PlaybackSegment {
            span: OutputSpan {
                start: TrackFrame(0),
                len: segment.frames(),
            },
            content: SegmentContent::Source {
                samples: segment,
                source_start: SourceFrame(0),
            },
        }])
    }

    /// 再生中の切り替えで、古いスナップショットのトラック `previous` と組にして混ぜられるか。 識別子・入力の
    /// 版番号・サンプルレート・チャンネル数がすべて同じなら真。 違えば偽 (新しい方だけを鳴らす)。
    pub(crate) fn pairs_with(&self, previous: &TrackPlayback) -> bool {
        self.track == previous.track
            && self.input_version == previous.input_version
            && self.sample_rate() == previous.sample_rate()
            && self.channels() == previous.channels()
    }

    /// 新しいスナップショットのこのトラックを、古いもの `previous` と混ぜる切り替えが要るか。
    ///
    /// `pairs_with` が偽なら偽 (組にならない。 新しい方だけを鳴らす)。
    /// 組になるなら、出力の形が違うか、補正前の流れを鳴らすかどうかが違うか、左右の係数がビット単位で違うか、
    /// 要素の列に中身の違う重なり (または片方だけが覆う区間) があれば真。 メモリの確保はしない。
    pub fn needs_crossfade(&self, previous: &TrackPlayback) -> bool {
        if !self.pairs_with(previous) {
            return false;
        }
        if self.compare != previous.compare
            || self.has_layer(StreamLayer::Uncorrected)
                != previous.has_layer(StreamLayer::Uncorrected)
        {
            return true;
        }
        if self.mix.left_gain.to_bits() != previous.mix.left_gain.to_bits()
            || self.mix.right_gain.to_bits() != previous.mix.right_gain.to_bits()
        {
            return true;
        }
        !Arc::ptr_eq(&self.segments, &previous.segments)
            && segments_differ(&self.segments, &previous.segments)
    }

    /// トラックの終端の出力のフレーム番号 (`track_end_frame`)。
    pub fn end_frame(&self, output_rate: u32) -> u64 {
        track_end_frame(
            self.frames(),
            self.mix.offset,
            self.sample_rate(),
            output_rate,
        )
    }
}

/// トラックの終端の出力のフレーム番号 (`TrackPlayback::end_frame` の計算)。
///
/// (トラックのフレーム数 `frames` + 開始位置補正 `offset`) を 0 で下に切り、出力のサンプルレートを掛けて整数で求め、
/// トラックのサンプルレートで割った商を四捨五入する (小数部がちょうど 0.5 のときは 0 から遠い方に丸める)。
/// `track_rate` が 0 なら 0。
pub fn track_end_frame(
    frames: FrameCount,
    offset: FrameOffset,
    track_rate: u32,
    output_rate: u32,
) -> u64 {
    let end = i128::from(frames.0) + i128::from(offset.0);
    let end = u64::try_from(end.max(0)).unwrap_or(u64::MAX);
    scale_rounded(end, output_rate, track_rate)
}

/// 補正前の流れが聞こえないか。 新しいトラック `track` (補正前の流れを持つなら `Some`) の係数が 0 (ミュートか、
/// ほかのトラックのソロ) か、持たないかで、切り替えの間に混ぜる古いトラック `previous` (補正前の流れを持つもの) の
/// 係数も 0 か、なければ真。 聞こえない流れは足さない。
pub(crate) fn uncorrected_is_silent(
    track: Option<&TrackPlayback>,
    previous: Option<&TrackPlayback>,
) -> bool {
    track.is_none_or(|new| new.mix.is_silent()) && previous.is_none_or(|old| old.mix.is_silent())
}

/// 再生中の切り替え (クロスフェード) の長さ (出力のフレーム数)。 サンプルレートの 100 分の 1 (10 ms) の切り捨て。
pub(crate) fn crossfade_frames(sample_rate: u32) -> u64 {
    u64::from(sample_rate / 100)
}

/// 2 つの要素の列に、中身の違う重なりか、片方だけが覆う区間があるか。 2 本の指で、出力時刻の昇順に
/// 要素の境から境へ進めて比べる。 メモリの確保はしない。
fn segments_differ(new: &[PlaybackSegment], old: &[PlaybackSegment]) -> bool {
    let (mut new_at, mut old_at) = (0, 0);
    let mut position = 0_u64;
    loop {
        // 終わった要素と、空の要素を飛ばす。
        let finished = |segment: &PlaybackSegment| {
            segment.output_end() <= position || segment.output_end() <= segment.output_start()
        };
        while new.get(new_at).is_some_and(finished) {
            new_at += 1;
        }
        while old.get(old_at).is_some_and(finished) {
            old_at += 1;
        }
        match (new.get(new_at), old.get(old_at)) {
            (None, None) => return false,
            (Some(new_segment), Some(old_segment)) => {
                let new_covers = new_segment.output_start() <= position;
                let old_covers = old_segment.output_start() <= position;
                if new_covers && old_covers {
                    if !new_segment.same_content(old_segment) {
                        return true;
                    }
                    position = new_segment.output_end().min(old_segment.output_end());
                } else if new_covers || old_covers {
                    return true;
                } else {
                    // どちらも覆わない隙間。 次の要素の始まりまで進める。
                    position = new_segment.output_start().min(old_segment.output_start());
                }
            }
            // 片方にだけ残る (空でない) 要素は、もう片方が覆わない区間。
            (Some(_), None) | (None, Some(_)) => return true,
        }
    }
}

/// `value × numerator ÷ denominator` を整数 (128 bit) で求め、商を四捨五入する (小数部がちょうど 0.5 の
/// ときは 0 から遠い方に丸める)。 `denominator` が 0 なら 0。 浮動小数点数で求めない。
pub(crate) fn scale_rounded(value: u64, numerator: u32, denominator: u32) -> u64 {
    let denominator = u128::from(denominator);
    if denominator == 0 {
        return 0;
    }
    let scaled = u128::from(value) * u128::from(numerator);
    let quotient = scaled / denominator;
    let remainder = scaled % denominator;
    let rounded = if remainder * 2 >= denominator {
        quotient + 1
    } else {
        quotient
    };
    u64::try_from(rounded).unwrap_or(u64::MAX)
}

/// エンジンが再生に使う、トラックとセグメントの一覧。不変の値として扱う。
#[derive(Clone, Default)]
pub struct PlaybackSnapshot {
    pub tracks: Vec<TrackPlayback>,
}

impl PlaybackSnapshot {
    /// プロジェクトの終端の出力のフレーム番号。全トラックの終端の最大値で、トラックがなければ 0。
    pub fn project_end(&self, output_rate: u32) -> u64 {
        self.tracks
            .iter()
            .map(|track| track.end_frame(output_rate))
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        Element, list_track, shifted_frames, shifted_track, track, track_v, whole_segments,
        with_mix,
    };

    fn end_of(frames: usize, track_rate: u32, output_rate: u32) -> u64 {
        track(1, vec![0.5; frames], 1, track_rate).end_frame(output_rate)
    }

    #[test]
    fn end_frame_is_the_frame_count_when_the_rates_match() {
        assert_eq!(end_of(48000, 48000, 48000), 48000);
        assert_eq!(end_of(0, 48000, 48000), 0);
    }

    #[test]
    fn end_frame_rounds_half_away_from_zero() {
        // 80 × 44100 ÷ 48000 = 73.5 は 74 に丸める。
        assert_eq!(end_of(80, 48000, 44100), 74);
        // 117 × 44100 ÷ 48000 = 107.49375 は切り下がり、43 × 44100 ÷ 48000 = 39.50625 は切り上がる。
        assert_eq!(end_of(117, 48000, 44100), 107);
        assert_eq!(end_of(43, 48000, 44100), 40);
    }

    #[test]
    fn end_frame_of_a_slower_track_is_extended() {
        // 44101 フレーム、44100 Hz のトラックを 48000 Hz で出力すると 48001。
        assert_eq!(end_of(44101, 44100, 48000), 48001);
    }

    #[test]
    fn end_frame_of_a_long_track_at_the_highest_output_rate() {
        // 10 分 (28800000 フレーム、48000 Hz) を 384000 Hz で出力すると 8 倍の 230400000。
        assert_eq!(end_of(28_800_000, 48000, 384_000), 230_400_000);
    }

    #[test]
    fn project_end_is_the_largest_track_end() {
        let snapshot = PlaybackSnapshot {
            tracks: vec![
                track(1, vec![0.5; 48000], 1, 48000),
                track(2, vec![0.5; 96000], 1, 48000),
                track(3, vec![0.5; 100], 1, 48000),
            ],
        };
        assert_eq!(snapshot.project_end(48000), 96000);
    }

    fn shifted(offset: i64) -> TrackMix {
        TrackMix {
            offset: FrameOffset(offset),
            ..TrackMix::UNITY
        }
    }

    fn fill_mono(offset: i64, first: u64, count: usize) -> Vec<f32> {
        let segments = whole_segments(vec![1.0_f32, 2.0, 3.0, 4.0], 1, 48000);
        let input = TrackInput::new(&segments, 1, shifted(offset));
        let mut dst = vec![9.0_f32; count];
        input.fill(&mut dst, first, count);
        dst
    }

    #[test]
    fn fill_puts_silence_before_a_positive_offset_and_after_the_end() {
        assert_eq!(fill_mono(2, 0, 8), [0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 0.0, 0.0]);
        // 補正の手前ちょうど (出力時刻 1) までは無音、2 から 1 つ目。
        assert_eq!(fill_mono(2, 1, 2), [0.0, 1.0]);
        assert_eq!(fill_mono(2, 6, 2), [0.0, 0.0]);
        assert_eq!(fill_mono(2, 5, 2), [4.0, 0.0]);
    }

    #[test]
    fn fill_skips_the_head_for_a_negative_offset() {
        assert_eq!(fill_mono(-1, 0, 5), [2.0, 3.0, 4.0, 0.0, 0.0]);
        assert_eq!(fill_mono(-3, 0, 2), [4.0, 0.0]);
        assert_eq!(fill_mono(-4, 0, 2), [0.0, 0.0]);
        // 開始位置を途中から読む。
        assert_eq!(fill_mono(2, 3, 3), [2.0, 3.0, 4.0]);
    }

    #[test]
    fn fill_does_not_panic_for_extreme_positions() {
        assert_eq!(fill_mono(i64::MAX, 0, 2), [0.0, 0.0]);
        assert_eq!(fill_mono(i64::MIN, 0, 2), [0.0, 0.0]);
        assert_eq!(fill_mono(0, u64::MAX, 2), [0.0, 0.0]);
        assert_eq!(fill_mono(0, 0, 0), Vec::<f32>::new());
    }

    #[test]
    fn fill_keeps_the_stereo_channels_apart_and_fades_by_track_sample() {
        let segments = whole_segments(vec![1.0_f32, -1.0, 1.0, -1.0, 1.0, -1.0], 2, 48000);
        let mix = TrackMix {
            fade_in: FrameCount(2),
            offset: FrameOffset(1),
            ..TrackMix::UNITY
        };
        let input = TrackInput::new(&segments, 2, mix);
        let mut dst = vec![9.0_f32; 8];
        input.fill(&mut dst, 0, 4);
        assert_eq!(dst, [0.0, 0.0, 0.0, -0.0, 0.5, -0.5, 1.0, -1.0]);
    }

    #[test]
    fn index_at_is_none_outside_the_shifted_track() {
        let segments = whole_segments(vec![1.0_f32; 4], 1, 48000);
        let input = TrackInput::new(&segments, 1, shifted(2));
        assert_eq!(input.index_at(1), None);
        assert_eq!(input.index_at(2), Some(0));
        assert_eq!(input.index_at(5), Some(3));
        assert_eq!(input.index_at(6), None);
        let input = TrackInput::new(&segments, 1, shifted(-2));
        assert_eq!(input.index_at(0), Some(2));
        assert_eq!(input.index_at(1), Some(3));
        assert_eq!(input.index_at(2), None);
    }

    #[test]
    fn project_end_is_zero_without_tracks() {
        assert_eq!(PlaybackSnapshot::default().project_end(48000), 0);
    }

    // ---- 要素をまたぐ `fill` (リサンプラーだけが呼ぶ。 ミキサーは `frame_at` を使う) ----

    fn eight() -> Vec<f32> {
        vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
    }

    /// `[1.0 ..= 8.0]` を `[0,3) Source`、`[3,5) Rendered [30, 40]`、`[5,8) Source` にした、モノラルの列。
    fn mixed_mono() -> TrackPlayback {
        list_track(
            1,
            vec![
                (0, 3, Element::Source(eight())),
                (3, 5, Element::Rendered(vec![30.0, 40.0])),
                (5, 8, Element::Source(eight())),
            ],
            1,
            48000,
        )
    }

    /// 左が `1..=8`、右が `-1..=-8` のステレオで、`[3,5)` の `Rendered` は左 `[30, 40]`、右 `[-30, -40]`。
    fn mixed_stereo() -> TrackPlayback {
        let source: Vec<f32> = (1..=8)
            .flat_map(|index| [index as f32, -(index as f32)])
            .collect();
        list_track(
            1,
            vec![
                (0, 3, Element::Source(source.clone())),
                (3, 5, Element::Rendered(vec![30.0, -30.0, 40.0, -40.0])),
                (5, 8, Element::Source(source)),
            ],
            2,
            48000,
        )
    }

    /// 出力時刻のフレーム 0 から `total` フレームを、`size` フレームずつ区切って `fill` で読む。
    fn fill_in_pieces(input: &TrackInput<'_>, total: usize, size: usize) -> Vec<f32> {
        let channels = input.channels;
        let mut out = Vec::new();
        let mut first = 0;
        while first < total {
            let count = size.min(total - first);
            let mut dst = vec![9.0_f32; count * channels];
            input.fill(&mut dst, first as u64, count);
            out.extend(dst);
            first += count;
        }
        out
    }

    const MIXED: [f32; 12] = [1.0, 2.0, 3.0, 30.0, 40.0, 6.0, 7.0, 8.0, 0.0, 0.0, 0.0, 0.0];

    #[test]
    fn fill_across_elements_is_the_same_for_every_split() {
        let track = mixed_mono();
        let input = TrackInput::new(&track.segments, 1, TrackMix::UNITY);
        for size in [1, 2, 3, 7, 100] {
            assert_eq!(fill_in_pieces(&input, 12, size), MIXED, "pieces of {size}");
        }
        // 要素の境 (3 と 5) をまたぐ 2 フレーム。
        let mut dst = [9.0_f32; 2];
        input.fill(&mut dst, 2, 2);
        assert_eq!(dst, [3.0, 30.0]);
        input.fill(&mut dst, 4, 2);
        assert_eq!(dst, [40.0, 6.0]);
    }

    #[test]
    fn fill_reads_a_stereo_rendered_element_without_swapping_the_channels() {
        let track = mixed_stereo();
        let input = TrackInput::new(&track.segments, 2, TrackMix::UNITY);
        let expected = [
            1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 30.0, -30.0, 40.0, -40.0, 6.0, -6.0, 7.0, -7.0, 8.0,
            -8.0,
        ];
        for size in [1, 2, 3, 7, 100] {
            assert_eq!(
                fill_in_pieces(&input, 8, size),
                expected,
                "pieces of {size}"
            );
        }
    }

    #[test]
    fn fill_fades_a_rendered_element_at_the_head_of_the_track() {
        // 曲の頭の `[0,3)` が `Rendered [10, 20, 30]`、`[3,6)` が `Source` (`4, 5, 6`)。 フェードイン 3・フェードアウト 3。
        // フェードインの係数は 0 ÷ 3 = 0、1 ÷ 3 = 0.33333334、2 ÷ 3 = 0.6666667。 フェードアウトは `Source` の `[3,6)` にだけ当たり、
        // 係数は 2 ÷ 3、1 ÷ 3、0 ÷ 3。
        let track = list_track(
            1,
            vec![
                (0, 3, Element::Rendered(vec![10.0, 20.0, 30.0])),
                (3, 6, Element::Source(eight())),
            ],
            1,
            48000,
        );
        let mix = TrackMix {
            fade_in: FrameCount(3),
            fade_out: FrameCount(3),
            ..TrackMix::UNITY
        };
        let input = TrackInput::new(&track.segments, 1, mix);
        let expected = [
            0.0,
            20.0 * 0.333_333_34_f32,
            30.0 * 0.666_666_7_f32,
            4.0 * 0.666_666_7_f32,
            5.0 * 0.333_333_34_f32,
            0.0,
        ];
        for size in [1, 2, 6, 100] {
            assert_eq!(
                fill_in_pieces(&input, 6, size),
                expected,
                "pieces of {size}"
            );
        }
    }

    #[test]
    fn fill_counts_the_fade_over_the_whole_track_across_elements() {
        // フェードイン 3・フェードアウト 3 (トラックは 8 フレーム)。 係数は 1 ÷ 3 = 0.33333334、2 ÷ 3 = 0.6666667。
        // フェードの境 3 と 5 は要素の境と重なり、`Rendered` の 30、40 には当たらない。
        let faded = [
            0.0,
            2.0 * 0.333_333_34_f32,
            3.0 * 0.666_666_7_f32,
            30.0,
            40.0,
            6.0 * 0.666_666_7_f32,
            7.0 * 0.333_333_34_f32,
            0.0,
        ];
        let track = mixed_mono();
        let mix = |offset| TrackMix {
            fade_in: FrameCount(3),
            fade_out: FrameCount(3),
            offset: FrameOffset(offset),
            ..TrackMix::UNITY
        };
        let mut forward = vec![0.0_f32, 0.0];
        forward.extend_from_slice(&faded);
        forward.extend_from_slice(&[0.0, 0.0]);
        let mut backward = faded[2..].to_vec();
        backward.extend_from_slice(&[0.0; 6]);
        for (offset, expected) in [(2, forward), (-2, backward)] {
            let input = TrackInput::new(&track.segments, 1, mix(offset));
            for size in [1, 3, 100] {
                assert_eq!(
                    fill_in_pieces(&input, 12, size),
                    expected,
                    "offset {offset}, pieces of {size}"
                );
            }
        }
    }

    // ---- 再生中の切り替えの判定 (f049) ----

    #[test]
    fn crossfade_frames_is_a_hundredth_rounded_down() {
        assert_eq!(crossfade_frames(48000), 480);
        assert_eq!(crossfade_frames(44100), 441);
        assert_eq!(crossfade_frames(8001), 80);
        assert_eq!(crossfade_frames(99), 0);
        assert_eq!(crossfade_frames(100), 1);
    }

    /// `[0,3) Source`、`[3,5) Rendered [rendered ...]`、`[5,8) Source` のモノラルのトラック (識別子 1)。
    fn with_rendered(rendered: Vec<f32>) -> TrackPlayback {
        list_track(
            1,
            vec![
                (0, 3, Element::Source(eight())),
                (3, 5, Element::Rendered(rendered)),
                (5, 8, Element::Source(eight())),
            ],
            1,
            48000,
        )
    }

    /// `track` と同じ要素 (同じサンプルの置き場) を、別の `Arc` の列に入れ直したトラック。
    fn recollected(track: &TrackPlayback) -> TrackPlayback {
        TrackPlayback {
            segments: Arc::from(track.segments.to_vec()),
            ..track.clone()
        }
    }

    fn same_at(new: &TrackPlayback, old: &TrackPlayback, index: u64) -> bool {
        let new_input = TrackInput::of(new).unwrap();
        let old_input = TrackInput::of(old).unwrap();
        new_input.same_content_at(&old_input, index)
    }

    #[test]
    fn same_content_at_compares_the_elements_covering_the_frame() {
        let new = with_rendered(vec![30.0, 40.0]);
        let old = with_rendered(vec![31.0, 41.0]);
        // 要素の境 (3 と 5) の両側。 `Source` 同士は同じ中身、別の置き場の `Rendered` は違う中身。
        assert!(same_at(&new, &old, 2));
        assert!(!same_at(&new, &old, 3));
        assert!(!same_at(&new, &old, 4));
        assert!(same_at(&new, &old, 5));
        // 同じ置き場の `Rendered` 同士は同じ中身。
        let shared = recollected(&new);
        assert!(same_at(&new, &shared, 3));
        assert!(same_at(&new, &shared, 4));
    }

    #[test]
    fn same_content_at_is_false_where_only_one_side_covers_the_frame() {
        let new = with_rendered(vec![30.0, 40.0]);
        // 旧は 5 フレーム (`[0,3) Source`、`[3,5) Rendered`)。 フレーム 5 を新だけが覆う。
        let shorter = list_track(
            1,
            vec![
                (0, 3, Element::Source(eight())),
                (3, 5, Element::Rendered(vec![30.0, 40.0])),
            ],
            1,
            48000,
        );
        assert!(!same_at(&new, &shorter, 4));
        assert!(!same_at(&new, &shorter, 5));
        assert!(!same_at(&new, &shorter, 7));
        // どちらも覆わない。
        assert!(same_at(&new, &shorter, 8));
        assert!(same_at(&new, &shorter, 1000));
        // 逆向き (旧だけが覆う)。
        assert!(!same_at(&shorter, &new, 5));
        // 旧が 6 フレーム (`[5,6) Source` まで) なら、フレーム 5 は同じ中身、6 は新だけが覆う。
        let six = list_track(
            1,
            vec![
                (0, 3, Element::Source(eight())),
                (3, 5, Element::Rendered(vec![31.0, 41.0])),
                (5, 6, Element::Source(eight())),
            ],
            1,
            48000,
        );
        assert!(same_at(&new, &six, 5));
        assert!(!same_at(&new, &six, 6));
        assert!(same_at(&new, &six, 8));
    }

    fn mix_of(left_gain: f32, right_gain: f32) -> TrackMix {
        TrackMix {
            left_gain,
            right_gain,
            ..TrackMix::UNITY
        }
    }

    #[test]
    fn needs_crossfade_is_false_for_the_same_contents_and_gains() {
        // 別の `Arc` の列でも、どちらも `Source` の 1 要素なら (サンプルの値が違っても) 同じ中身。
        let new = track(1, vec![0.5; 8], 1, 48000);
        let old = track(1, vec![0.25; 8], 1, 48000);
        assert!(!Arc::ptr_eq(&new.segments, &old.segments));
        assert!(!new.needs_crossfade(&old));
        // 同じ列 (`Arc::ptr_eq`) でも偽。
        assert!(!new.needs_crossfade(&new.clone()));
        // `Source` と同じ置き場の `Rendered` が並ぶ列を別の `Arc` に入れ直しても偽。
        let listed = with_rendered(vec![30.0, 40.0]);
        assert!(!listed.needs_crossfade(&recollected(&listed)));
    }

    #[test]
    fn needs_crossfade_is_true_for_a_changed_rendered_element() {
        let new = with_rendered(vec![30.0, 40.0]);
        let old = with_rendered(vec![31.0, 41.0]);
        assert!(new.needs_crossfade(&old));
        assert!(old.needs_crossfade(&new));
        // 同じ置き場 (同じ `Arc`) の `Rendered` 同士なら偽。
        assert!(!new.needs_crossfade(&recollected(&new)));
        // 片方だけが覆う区間があれば真 (新が長い、旧が長い)。
        let shorter = list_track(
            1,
            vec![
                (0, 3, Element::Source(eight())),
                (3, 5, Element::Rendered(vec![30.0, 40.0])),
            ],
            1,
            48000,
        );
        assert!(new.needs_crossfade(&shorter));
        assert!(shorter.needs_crossfade(&new));
        // 要素の列に覆われない隙間があり、もう片方がそこを覆うときも真。
        let gapped = list_track(
            1,
            vec![
                (0, 3, Element::Source(eight())),
                (4, 8, Element::Source(eight())),
            ],
            1,
            48000,
        );
        let whole = track(1, eight(), 1, 48000);
        assert!(gapped.needs_crossfade(&whole));
        assert!(whole.needs_crossfade(&gapped));
        assert!(!gapped.needs_crossfade(&recollected(&gapped)));
    }

    #[test]
    fn needs_crossfade_is_false_for_the_same_contents_split_differently() {
        // `[0,3) Source` + `[3,8) Source` と `[0,8) Source` は、要素の境が違うだけで同じ中身 (係数も同じ)。
        let split = with_mix(
            list_track(
                1,
                vec![
                    (0, 3, Element::Source(eight())),
                    (3, 8, Element::Source(eight())),
                ],
                1,
                48000,
            ),
            mix_of(0.5, 0.5),
        );
        let whole = with_mix(track(1, eight(), 1, 48000), mix_of(0.5, 0.5));
        assert!(!split.needs_crossfade(&whole));
        assert!(!whole.needs_crossfade(&split));
    }

    #[test]
    fn needs_crossfade_is_true_for_a_changed_gain() {
        let base = with_mix(track(1, eight(), 1, 48000), mix_of(1.0, 1.0));
        let left = TrackPlayback {
            mix: mix_of(0.5, 1.0),
            ..base.clone()
        };
        let right = TrackPlayback {
            mix: mix_of(1.0, 0.5),
            ..base.clone()
        };
        // 列は同じ `Arc`。
        assert!(left.needs_crossfade(&base));
        assert!(base.needs_crossfade(&left));
        assert!(right.needs_crossfade(&base));
        assert!(base.needs_crossfade(&right));
        // 係数が同じなら偽。 ビット単位で見るので、0.0 と -0.0 は違う。
        assert!(!left.needs_crossfade(&left.clone()));
        let zero = TrackPlayback {
            mix: mix_of(0.0, 0.0),
            ..base.clone()
        };
        let negative_zero = TrackPlayback {
            mix: mix_of(-0.0, 0.0),
            ..base.clone()
        };
        assert!(zero.needs_crossfade(&negative_zero));
    }

    /// 補正後の列 (係数と列は `base` と同じ) に、補正前の列と出力の形 `compare` を持たせたトラック。
    fn compared(compare: CompareRoute, with_list: bool) -> TrackPlayback {
        let base = track(1, vec![0.5; 8], 1, 48000);
        TrackPlayback {
            uncorrected: with_list.then(|| whole_segments(vec![0.25; 8], 1, 48000)),
            compare,
            ..base
        }
    }

    #[test]
    fn needs_crossfade_is_true_when_the_compare_route_changes() {
        let off = compared(CompareRoute::Off, false);
        let overlay = compared(CompareRoute::Overlay, true);
        let split = compared(CompareRoute::Split, true);
        for (new, old) in [
            (&overlay, &off),
            (&off, &overlay),
            (&split, &overlay),
            (&overlay, &split),
            (&off, &split),
            (&split, &off),
        ] {
            assert!(new.needs_crossfade(old));
        }
        // 形が同じなら、列が別の `Arc` でも偽 (今までと同じ判定)。
        assert!(!overlay.needs_crossfade(&compared(CompareRoute::Overlay, true)));
        assert!(!split.needs_crossfade(&split.clone()));
        assert!(!off.needs_crossfade(&compared(CompareRoute::Off, false)));
    }

    #[test]
    fn needs_crossfade_is_true_when_the_uncorrected_list_appears_or_disappears() {
        let with_list = compared(CompareRoute::Overlay, true);
        let without_list = compared(CompareRoute::Overlay, false);
        assert!(with_list.needs_crossfade(&without_list));
        assert!(without_list.needs_crossfade(&with_list));
        // `Off` のトラックは補正前の列を鳴らさないので、列が残っていても切り替えない。
        assert!(
            !compared(CompareRoute::Off, true).needs_crossfade(&compared(CompareRoute::Off, false))
        );
    }

    #[test]
    fn needs_crossfade_is_false_when_the_tracks_do_not_pair() {
        // 係数と列が違っても、組にならないトラックは偽 (新しい方だけを鳴らす)。
        let old = with_mix(track_v(1, vec![0.25; 8], 1, 48000, 0), mix_of(1.0, 1.0));
        let changed = |id, version, channels, rate| {
            with_mix(
                track_v(id, vec![0.5; 16], channels, rate, version),
                mix_of(0.5, 0.5),
            )
        };
        // 対照: 組になるなら (係数が違うので) 真。
        assert!(changed(1, 0, 1, 48000).needs_crossfade(&old));
        // 識別子だけが違う。
        assert!(!changed(2, 0, 1, 48000).needs_crossfade(&old));
        // 入力の版番号だけが違う。
        assert!(!changed(1, 1, 1, 48000).needs_crossfade(&old));
        // サンプルレートだけが違う。
        assert!(!changed(1, 0, 1, 44100).needs_crossfade(&old));
        // チャンネル数だけが違う。
        assert!(!changed(1, 0, 2, 48000).needs_crossfade(&old));
    }

    // ---- f115: 要素の範囲は出力時刻。 音源の参照は元の位置からずれた場所を読める ----

    fn segment_at(start: i64, len: u64, source_start: u64) -> PlaybackSegment {
        let mut track = shifted_track(1, vec![0.0; 4], 1, 48000, &[(0, 4, 0)]);
        let segments = Arc::get_mut(&mut track.segments).expect("共有していない");
        segments[0].span = OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        };
        if let SegmentContent::Source {
            source_start: from, ..
        } = &mut segments[0].content
        {
            *from = SourceFrame(source_start);
        }
        segments[0].clone()
    }

    #[test]
    fn output_start_and_end_are_unsigned_and_saturating() {
        let segment = segment_at(300, 400, 0);
        assert_eq!((segment.output_start(), segment.output_end()), (300, 700));
        // 負の始まりは 0。
        let negative = segment_at(-5, 3, 0);
        assert_eq!((negative.output_start(), negative.output_end()), (0, 3));
        // 終わりは飽和加算 (桁あふれで panic せず、戻らない)。
        let huge = segment_at(i64::MAX, u64::MAX, 0);
        assert_eq!(huge.output_start(), i64::MAX as u64);
        assert_eq!(huge.output_end(), u64::MAX);
    }

    #[test]
    fn source_frame_is_the_output_time_shifted_by_the_source_start() {
        // 出力 300 から 400 フレームが、元音源 200 から (前へのずれ)。
        let forward = segment_at(300, 400, 200);
        assert_eq!(forward.source_frame(300), Some(200));
        assert_eq!(forward.source_frame(301), Some(201));
        assert_eq!(forward.source_frame(699), Some(599));
        // 出力 300 から 400 フレームが、元音源 400 から (後ろへのずれ)。
        let backward = segment_at(300, 400, 400);
        assert_eq!(backward.source_frame(300), Some(400));
        assert_eq!(backward.source_frame(699), Some(799));
        // ずれなし。
        let plain = segment_at(300, 400, 300);
        assert_eq!(plain.source_frame(300), Some(300));
        assert_eq!(plain.source_frame(699), Some(699));
        // 出力の始まりより前を、符号つきで求める (元音源が先頭より前なら `None`)。
        assert_eq!(forward.source_frame(299), Some(199));
        assert_eq!(forward.source_frame(101), Some(1));
        assert_eq!(forward.source_frame(100), Some(0));
        assert_eq!(forward.source_frame(99), None);
        // 桁あふれしない。
        let edge = segment_at(0, 1, u64::MAX);
        assert_eq!(edge.source_frame(0), Some(u64::MAX));
        assert_eq!(edge.source_frame(1), None);
        assert_eq!(segment_at(i64::MAX, 1, 0).source_frame(0), None);
    }

    #[test]
    fn source_frame_of_a_rendered_element_is_none() {
        let track = with_rendered(vec![30.0, 40.0]);
        assert_eq!(track.segments[1].source_frame(3), None);
        assert_eq!(track.segments[0].source_frame(0), Some(0));
    }

    /// 1000 フレームのモノラル (フレーム i の値は i ÷ 1000) を、`parts` の列にしたトラック。
    fn shifted_mono(parts: &[(u64, u64, u64)]) -> TrackPlayback {
        let samples: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        shifted_track(1, samples, 1, 48000, parts)
    }

    const FORWARD: [(u64, u64, u64); 3] = [(0, 300, 0), (300, 400, 200), (700, 300, 700)];
    const BACKWARD: [(u64, u64, u64); 3] = [(0, 300, 0), (300, 400, 400), (700, 300, 700)];
    const JUMPING: [(u64, u64, u64); 2] = [(0, 500, 0), (500, 500, 600)];
    const OVERLAPPING: [(u64, u64, u64); 2] = [(0, 500, 0), (500, 500, 250)];

    #[test]
    fn fill_reads_the_shifted_sources_for_every_split() {
        for parts in [&FORWARD[..], &BACKWARD[..], &JUMPING[..], &OVERLAPPING[..]] {
            let track = shifted_mono(parts);
            let source: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
            let mut expected = shifted_frames(&source, 1, parts);
            expected.resize(1100, 0.0);
            let input = TrackInput::new(&track.segments, 1, TrackMix::UNITY);
            for size in [1, 2, 7, 299, 300, 301, 1100] {
                assert_eq!(
                    fill_in_pieces(&input, 1100, size),
                    expected,
                    "{parts:?}, pieces of {size}"
                );
            }
        }
    }

    #[test]
    fn fill_across_a_shifted_boundary_reads_both_sides() {
        let track = shifted_mono(&FORWARD);
        let input = TrackInput::new(&track.segments, 1, TrackMix::UNITY);
        // 出力時刻 299 は元音源 299 (0.299)、300 は元音源 200 (0.2)、699 は 599、700 は 700。
        let mut dst = [9.0_f32; 2];
        input.fill(&mut dst, 299, 2);
        assert_eq!(dst, [0.299, 0.2]);
        input.fill(&mut dst, 699, 2);
        assert_eq!(dst, [0.599, 0.7]);
        let track = shifted_mono(&BACKWARD);
        let input = TrackInput::new(&track.segments, 1, TrackMix::UNITY);
        input.fill(&mut dst, 299, 2);
        assert_eq!(dst, [0.299, 0.4]);
        input.fill(&mut dst, 699, 2);
        assert_eq!(dst, [0.799, 0.7]);
    }

    #[test]
    fn fill_and_frame_at_read_silence_beyond_the_end_of_the_source() {
        // 飛ぶ列の出力時刻 [900, 1000) は元音源時刻 [1000, 1100) で、音源の外。
        let track = shifted_mono(&JUMPING);
        let input = TrackInput::new(&track.segments, 1, TrackMix::UNITY);
        let mut dst = [9.0_f32; 4];
        input.fill(&mut dst, 898, 4);
        assert_eq!(dst, [0.998, 0.999, 0.0, 0.0]);
        input.fill(&mut dst, 996, 4);
        assert_eq!(dst, [0.0; 4]);
        assert_eq!(input.frame_at(899), (0.999, 0.999));
        assert_eq!(input.frame_at(900), (0.0, 0.0));
        assert_eq!(input.frame_at(999), (0.0, 0.0));
        // 音源の外を読む要素だけの列でも panic しない。
        let beyond = shifted_mono(&[(0, 10, 5000)]);
        let input = TrackInput::new(&beyond.segments, 1, TrackMix::UNITY);
        let mut dst = [9.0_f32; 10];
        input.fill(&mut dst, 0, 10);
        assert_eq!(dst, [0.0; 10]);
        assert_eq!(input.frame_at(3), (0.0, 0.0));
    }

    #[test]
    fn frame_at_reads_the_shifted_sources() {
        let track = shifted_mono(&FORWARD);
        let input = TrackInput::new(&track.segments, 1, TrackMix::UNITY);
        assert_eq!(input.frame_at(0), (0.0, 0.0));
        assert_eq!(input.frame_at(299), (0.299, 0.299));
        assert_eq!(input.frame_at(300), (0.2, 0.2));
        assert_eq!(input.frame_at(699), (0.599, 0.599));
        assert_eq!(input.frame_at(700), (0.7, 0.7));
        assert_eq!(input.frame_at(999), (0.999, 0.999));
        assert_eq!(input.frame_at(1000), (0.0, 0.0));
    }

    #[test]
    fn an_empty_source_has_one_empty_element_and_keeps_its_format() {
        let segments = whole_segments(Vec::new(), 2, 44100);
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].span.len, FrameCount(0));
        let track = TrackPlayback {
            segments,
            ..track(1, vec![0.0; 2], 2, 44100)
        };
        assert_eq!(track.sample_rate(), 44100);
        assert_eq!(track.channels(), 2);
        assert_eq!(track.frames(), FrameCount(0));
        let input = TrackInput::of(&track).expect("2 チャンネル");
        let mut dst = [9.0_f32; 4];
        input.fill(&mut dst, 0, 2);
        assert_eq!(dst, [0.0; 4]);
        assert_eq!(input.frame_at(0), (0.0, 0.0));
    }

    #[test]
    fn fill_and_frame_at_fade_by_output_time_for_elements_shifted_at_the_fades() {
        // フェード 50/50 の区間 [0, 50) と [950, 1000) が、ずれのある要素 (元音源 200 から、元音源 0 から) に掛かる。
        let parts = [(0, 100, 200), (100, 800, 100), (900, 100, 0)];
        let track = shifted_mono(&parts);
        let source: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        let shifted = shifted_frames(&source, 1, &parts);
        // 出力時刻 t のフェードの係数 (手で計算した式。 フェードイン 50: t ÷ 50、フェードアウト 50: (999 - t) ÷ 50)。
        let factor = |t: usize| {
            let mut factor = 1.0_f32;
            if t < 50 {
                factor *= (t as f64 / 50.0) as f32;
            }
            if t >= 950 {
                factor *= ((999 - t) as f64 / 50.0) as f32;
            }
            factor
        };
        let expected: Vec<f32> = (0..1000).map(|t| shifted[t] * factor(t)).collect();
        let mix = TrackMix {
            fade_in: FrameCount(50),
            fade_out: FrameCount(50),
            ..TrackMix::UNITY
        };
        let input = TrackInput::new(&track.segments, 1, mix);
        for size in [1, 7, 50, 1000] {
            assert_eq!(
                fill_in_pieces(&input, 1000, size),
                expected,
                "pieces of {size}"
            );
        }
        for (t, value) in expected.iter().enumerate() {
            assert_eq!(input.frame_at(t as u64), (*value, *value), "frame {t}");
        }
        // 手で計算した値: t = 49 は元音源 249 (0.249) × 0.98、t = 999 は 0.0。
        assert_eq!(expected[49], 0.249_f32 * 0.98);
        assert_eq!(expected[999], 0.0);
    }

    // ---- f115: 同じ中身の判定は、音源の参照のずれを見る ----

    #[test]
    fn same_content_of_sources_compares_the_shift_between_output_and_source() {
        // 出力 300 から元音源 200 (ずれは 100)。 出力の始まりと元音源の始まりが違っても、ずれが同じなら同じ中身。
        let base = segment_at(300, 400, 200);
        assert!(base.same_content(&base.clone()));
        assert!(base.same_content(&segment_at(400, 10, 300)));
        assert!(base.same_content(&segment_at(100, 10, 0)));
        // ずれが 1 違えば違う中身 (どちらの向きでも)。
        assert!(!base.same_content(&segment_at(300, 400, 201)));
        assert!(!base.same_content(&segment_at(300, 400, 199)));
        assert!(!segment_at(300, 400, 201).same_content(&base));
        assert!(!segment_at(300, 400, 199).same_content(&base));
        // 長さは関係しない。
        assert!(base.same_content(&segment_at(300, 1, 200)));
        // 出力と元音源が同じ位置 (ずれ 0) と、後ろへのずれは別。
        assert!(!segment_at(300, 400, 300).same_content(&segment_at(300, 400, 400)));
    }

    #[test]
    fn same_content_of_rendered_elements_needs_the_same_samples_at_the_same_output_start() {
        let track = with_rendered(vec![30.0, 40.0]);
        let rendered = track.segments[1].clone();
        assert!(rendered.same_content(&rendered.clone()));
        // 同じ置き場でも、出力の始まりが 1 違えば違う中身 (どちらの向きでも)。
        let mut later = rendered.clone();
        later.span.start = TrackFrame(rendered.span.start.0 + 1);
        assert!(!rendered.same_content(&later));
        assert!(!later.same_content(&rendered));
        let mut earlier = rendered.clone();
        earlier.span.start = TrackFrame(rendered.span.start.0 - 1);
        assert!(!rendered.same_content(&earlier));
        // 長さだけが違うのは、同じ置き場で同じ出力の始まりなので同じ中身。
        let mut longer = rendered.clone();
        longer.span.len = FrameCount(rendered.span.len.0 + 1);
        assert!(rendered.same_content(&longer));
        // 出力の始まりが同じでも、置き場が違えば違う中身。
        assert!(!rendered.same_content(&with_rendered(vec![30.0, 40.0]).segments[1]));
        // 種類が違えば違う中身。
        assert!(!rendered.same_content(&segment_at(3, 2, 3)));
        assert!(!segment_at(3, 2, 3).same_content(&rendered));
    }

    #[test]
    fn same_content_at_sees_the_shift_of_the_source_elements() {
        let forward = shifted_mono(&FORWARD);
        let backward = shifted_mono(&BACKWARD);
        // 要素の境の前後。 `[300, 700)` はずれが違い、そのほかは同じ。
        for index in [0_u64, 299] {
            assert!(same_at(&forward, &backward, index), "frame {index}");
        }
        for index in [300_u64, 301, 699] {
            assert!(!same_at(&forward, &backward, index), "frame {index}");
        }
        for index in [700_u64, 999, 1000] {
            assert!(same_at(&forward, &backward, index), "frame {index}");
        }
    }

    #[test]
    fn needs_crossfade_follows_the_shift_of_the_source_elements() {
        let forward = shifted_mono(&FORWARD);
        let backward = shifted_mono(&BACKWARD);
        assert!(forward.needs_crossfade(&backward));
        assert!(backward.needs_crossfade(&forward));
        // 出力と元音源が同じ位置の 1 つの要素と、元音源の始まりが 1 だけずれた要素。
        let plain = shifted_mono(&[(0, 1000, 0)]);
        let one_off = shifted_mono(&[(0, 1000, 1)]);
        assert!(plain.needs_crossfade(&one_off));
        assert!(!plain.needs_crossfade(&shifted_mono(&[(0, 1000, 0)])));
        // 同じずれの分け方だけが違う列は、切り替えない。
        let resplit = shifted_mono(&[
            (0, 300, 0),
            (300, 200, 200),
            (500, 200, 400),
            (700, 300, 700),
        ]);
        assert!(!forward.needs_crossfade(&resplit));
        assert!(!resplit.needs_crossfade(&forward));
    }
}
