//! 時間と音高の型。 値の意味を型で区別し、秒とフレームの変換と、開始位置補正の足し引きを
//! `TrackTimebase` に集める。
//!
//! `SourceFrame` と `TrackFrame` の間、および素の整数・浮動小数点数と各型の間には、
//! `From`・`Into` を実装しない。 時間の編集がないトラックでは、元音源時刻と出力時刻の変換は `TrackTimebase` が
//! 開始位置補正を足し引きして行う。 時間の編集があるトラックでは、開始位置補正の足し引きとは別に、時間マップで
//! 写す (`TimeMap::output_at`・`source_at`)。
//!
//! 安定版の rustdoc は `compile_fail` のエラー番号を検査しないので、パスの確かめは最後の対照の件が担う。
//!
//! ```compile_fail,E0277
//! let _: vox_model::TrackFrame = vox_model::SourceFrame(1).into();
//! ```
//!
//! ```compile_fail,E0277
//! let _: vox_model::SourceFrame = vox_model::TrackFrame(1).into();
//! ```
//!
//! ```compile_fail,E0308
//! let _ = vox_model::TrackFrame::from(vox_model::SourceFrame(1));
//! ```
//!
//! ```compile_fail,E0308
//! let _ = vox_model::SourceFrame::from(vox_model::TrackFrame(1));
//! ```
//!
//! 対照。 同じパスと構築子で、`TrackTimebase` を通せばコンパイルできる。
//!
//! ```
//! let tb = vox_model::TrackTimebase::new(48000, vox_model::FrameOffset(0));
//! let converted: Option<vox_model::TrackFrame> = tb.track_frame(vox_model::SourceFrame(1));
//! assert_eq!(converted, Some(vox_model::TrackFrame(1)));
//! ```

use crate::track::OFFSET_LIMIT_SECONDS;

/// 元音源時刻。 音源の先頭からのフレーム番号 (音源のサンプルレートで数える)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SourceFrame(pub u64);

/// 出力時刻を、そのトラックの音源のサンプルレートで数えたフレーム番号。
/// タイムラインの 0 秒が 0 で、開始位置補正で負になりうる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TrackFrame(pub i64);

/// 音源のサンプルレートで数えた長さ (フレーム数)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FrameCount(pub u64);

/// 元音源時刻と出力時刻の差。 `TrackFrame` = `SourceFrame` + `FrameOffset`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FrameOffset(pub i64);

/// 音源上の範囲 `[start, end)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceRange {
    pub start: SourceFrame,
    pub end: SourceFrame,
}

/// トラックをまたぐ時刻 (位置と長さ) を表す秒。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Seconds(pub f64);

/// 音高。 MIDI ノート番号 × 100。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Cents(pub f64);

/// トラックの時間の基準。 音源のサンプルレートと開始位置補正を持ち、
/// トラックの中の時刻と秒の変換を 1 か所に集める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackTimebase {
    sample_rate: u32,
    offset: FrameOffset,
}

impl FrameOffset {
    #[must_use]
    pub fn saturating_add(self, other: FrameOffset) -> FrameOffset {
        FrameOffset(self.0.saturating_add(other.0))
    }

    /// 開始位置補正の限度 (`OFFSET_LIMIT_SECONDS * i64::from(sample_rate)`)。
    #[must_use]
    pub fn limit(sample_rate: u32) -> FrameOffset {
        FrameOffset(OFFSET_LIMIT_SECONDS * i64::from(sample_rate))
    }
}

impl SourceRange {
    /// `end - start` (`start` が `end` より後なら 0)。
    #[must_use]
    pub fn len(self) -> FrameCount {
        FrameCount(self.end.0.saturating_sub(self.start.0))
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == FrameCount(0)
    }
}

impl Seconds {
    /// `f64::max` と同じ (どちらかが NaN なら、もう一方を返す)。
    #[must_use]
    pub fn max(self, other: Seconds) -> Seconds {
        Seconds(self.0.max(other.0))
    }

    /// `f64::min` と同じ (どちらかが NaN なら、もう一方を返す)。
    #[must_use]
    pub fn min(self, other: Seconds) -> Seconds {
        Seconds(self.0.min(other.0))
    }

    /// `f64::clamp` と同じ。
    #[must_use]
    pub fn clamp(self, min: Seconds, max: Seconds) -> Seconds {
        Seconds(self.0.clamp(min.0, max.0))
    }
}

impl TrackTimebase {
    pub fn new(sample_rate: u32, offset: FrameOffset) -> TrackTimebase {
        TrackTimebase {
            sample_rate,
            offset,
        }
    }

    pub fn sample_rate(self) -> u32 {
        self.sample_rate
    }

    pub fn offset(self) -> FrameOffset {
        self.offset
    }

    /// 元音源時刻 → 出力時刻。 結果と途中の計算のどちらかが `i64` に収まらなければ `None`。
    #[must_use]
    pub fn track_frame(self, frame: SourceFrame) -> Option<TrackFrame> {
        i64::try_from(frame.0)
            .ok()?
            .checked_add(self.offset.0)
            .map(TrackFrame)
    }

    /// 出力時刻 → 元音源時刻。 0 より前 (音源の外) と、途中の計算が `i64` に収まらない場合は `None`。
    #[must_use]
    pub fn source_frame(self, frame: TrackFrame) -> Option<SourceFrame> {
        let source = frame.0.checked_sub(self.offset.0)?;
        u64::try_from(source).ok().map(SourceFrame)
    }

    /// 秒 → 出力時刻のフレーム。 最も近い整数に丸め、ちょうど半分は 0 から遠い方に丸める。
    /// NaN は 0 に、`i64` の範囲の外の値は `i64` の端になる。
    #[must_use]
    pub fn frame_at(self, seconds: Seconds) -> TrackFrame {
        TrackFrame((seconds.0 * f64::from(self.sample_rate)).round() as i64)
    }

    /// 出力時刻のフレーム → 秒。
    #[must_use]
    pub fn seconds_at(self, frame: TrackFrame) -> Seconds {
        Seconds(frame.0 as f64 / f64::from(self.sample_rate))
    }

    /// 元音源時刻の出力上の秒。
    #[must_use]
    pub fn seconds_at_source(self, frame: SourceFrame) -> Seconds {
        let frames = i128::from(frame.0) + i128::from(self.offset.0);
        Seconds(frames as f64 / f64::from(self.sample_rate))
    }

    /// 開始位置補正の秒。
    #[must_use]
    pub fn offset_seconds(self) -> Seconds {
        Seconds(self.offset.0 as f64 / f64::from(self.sample_rate))
    }

    /// 1 秒あたり `units_per_second` 個の単位で数えた `value` を、端数つきのフレーム数にする。
    /// 先に掛けてから割る。
    #[must_use]
    pub fn frames_per(self, value: f64, units_per_second: f64) -> f64 {
        value * f64::from(self.sample_rate) / units_per_second
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t3_seconds_round_half_away_from_zero_on_both_sides_of_the_half() {
        let tb = TrackTimebase::new(1, FrameOffset(0));
        assert_eq!(tb.frame_at(Seconds(2.5)), TrackFrame(3));
        assert_eq!(tb.frame_at(Seconds(2.4999999999999996)), TrackFrame(2));
        assert_eq!(tb.frame_at(Seconds(2.5000000000000004)), TrackFrame(3));
        assert_eq!(tb.frame_at(Seconds(-2.5)), TrackFrame(-3));
        assert_eq!(tb.frame_at(Seconds(-2.4999999999999996)), TrackFrame(-2));
        assert_eq!(tb.frame_at(Seconds(-2.5000000000000004)), TrackFrame(-3));
    }

    #[test]
    fn frame_at_maps_nan_to_zero_and_saturates_outside_the_i64_range() {
        let tb = TrackTimebase::new(1, FrameOffset(0));
        assert_eq!(tb.frame_at(Seconds(f64::NAN)), TrackFrame(0));
        assert_eq!(tb.frame_at(Seconds(1e30)), TrackFrame(i64::MAX));
        assert_eq!(tb.frame_at(Seconds(-1e30)), TrackFrame(i64::MIN));
        // 上端の境目。 2^63 より小さい最大の f64 は収まり、2^63 は端になる。
        assert_eq!(
            tb.frame_at(Seconds(9_223_372_036_854_774_784.0)),
            TrackFrame(9_223_372_036_854_774_784)
        );
        assert_eq!(
            tb.frame_at(Seconds(9_223_372_036_854_775_808.0)),
            TrackFrame(i64::MAX)
        );
        // 下端の境目。 -2^63 はちょうど収まり、その隣の小さい f64 は端になる。
        assert_eq!(
            tb.frame_at(Seconds(-9_223_372_036_854_775_808.0)),
            TrackFrame(i64::MIN)
        );
        assert_eq!(
            tb.frame_at(Seconds(-9_223_372_036_854_777_856.0)),
            TrackFrame(i64::MIN)
        );
    }

    #[test]
    fn t3_seconds_scale_by_the_sample_rate() {
        let tb = TrackTimebase::new(48000, FrameOffset(123));
        assert_eq!(tb.frame_at(Seconds(1.5)), TrackFrame(72000));
        assert_eq!(tb.seconds_at(TrackFrame(72000)), Seconds(1.5));
        assert_eq!(tb.seconds_at(TrackFrame(-24000)), Seconds(-0.5));
    }

    #[test]
    fn t4_source_and_track_frames_round_trip_and_frames_before_the_source_are_outside() {
        // (補正, 元音源 0 に当たる出力時刻)
        for (offset, zero_at) in [(5_i64, 5_i64), (0, 0), (-5, -5)] {
            let tb = TrackTimebase::new(48000, FrameOffset(offset));
            assert_eq!(tb.track_frame(SourceFrame(0)), Some(TrackFrame(zero_at)));
            assert_eq!(tb.source_frame(TrackFrame(zero_at)), Some(SourceFrame(0)));
            assert_eq!(tb.source_frame(TrackFrame(zero_at - 1)), None);
            assert_eq!(
                tb.track_frame(SourceFrame(7)),
                Some(TrackFrame(zero_at + 7))
            );
            assert_eq!(
                tb.source_frame(TrackFrame(zero_at + 7)),
                Some(SourceFrame(7))
            );
        }
    }

    #[test]
    fn frames_whose_computation_does_not_fit_in_i64_are_none() {
        let tb = TrackTimebase::new(48000, FrameOffset(1));
        assert_eq!(tb.track_frame(SourceFrame(u64::MAX)), None);
        assert_eq!(
            tb.track_frame(SourceFrame(9_223_372_036_854_775_806)),
            Some(TrackFrame(i64::MAX))
        );
        assert_eq!(tb.track_frame(SourceFrame(9_223_372_036_854_775_807)), None);
        let back = TrackTimebase::new(48000, FrameOffset(i64::MIN));
        assert_eq!(back.source_frame(TrackFrame(i64::MAX)), None);
    }

    #[test]
    fn seconds_at_source_adds_the_offset_before_dividing() {
        assert_eq!(
            TrackTimebase::new(48000, FrameOffset(-48000)).seconds_at_source(SourceFrame(96000)),
            Seconds(1.0)
        );
        assert_eq!(
            TrackTimebase::new(48000, FrameOffset(-96000)).seconds_at_source(SourceFrame(48000)),
            Seconds(-1.0)
        );
        assert_eq!(
            TrackTimebase::new(48000, FrameOffset(24000)).offset_seconds(),
            Seconds(0.5)
        );
    }

    #[test]
    fn frames_per_multiplies_before_dividing() {
        let tb = TrackTimebase::new(48000, FrameOffset(0));
        assert_eq!(tb.frames_per(4.0, 25600.0), 7.5); // 4 px、25600 px/秒
        assert_eq!(tb.frames_per(1.0, 1000.0), 48.0); // 1 ミリ秒
    }

    #[test]
    fn offset_limit_and_saturating_add() {
        assert_eq!(FrameOffset::limit(48000), FrameOffset(172_800_000));
        assert_eq!(FrameOffset::limit(44100), FrameOffset(158_760_000));
        assert_eq!(
            FrameOffset(i64::MAX).saturating_add(FrameOffset(1)),
            FrameOffset(i64::MAX)
        );
        assert_eq!(
            FrameOffset(3).saturating_add(FrameOffset(-5)),
            FrameOffset(-2)
        );
    }

    #[test]
    fn source_range_length() {
        let r = SourceRange {
            start: SourceFrame(2),
            end: SourceFrame(5),
        };
        assert_eq!(r.len(), FrameCount(3));
        assert!(!r.is_empty());
        let e = SourceRange {
            start: SourceFrame(5),
            end: SourceFrame(5),
        };
        assert_eq!(e.len(), FrameCount(0));
        assert!(e.is_empty());
        assert_eq!(
            SourceRange {
                start: SourceFrame(6),
                end: SourceFrame(5)
            }
            .len(),
            FrameCount(0)
        );
    }

    #[test]
    fn seconds_max_min_follow_f64_for_nan() {
        assert_eq!(Seconds(1.0).max(Seconds(f64::NAN)), Seconds(1.0));
        assert_eq!(Seconds(f64::NAN).max(Seconds(1.0)), Seconds(1.0));
        assert_eq!(Seconds(2.0).min(Seconds(1.0)), Seconds(1.0));
        assert_eq!(
            Seconds(-1.0).clamp(Seconds(0.0), Seconds(3.0)),
            Seconds(0.0)
        );
        assert_eq!(Seconds(4.0).clamp(Seconds(0.0), Seconds(3.0)), Seconds(3.0));
        assert!(Seconds(f64::NAN) != Seconds(f64::NAN));
    }

    #[test]
    fn t1_the_inner_types_are_as_specified() {
        let _: u64 = SourceFrame(1).0;
        let _: i64 = TrackFrame(-1).0;
        let _: u64 = FrameCount(1).0;
        let _: i64 = FrameOffset(-1).0;
        let _: f64 = Seconds(0.5).0;
        let _: f64 = Cents(6900.0).0;
        let tb = TrackTimebase::new(44100, FrameOffset(-3));
        let _: u32 = tb.sample_rate();
        assert_eq!(tb.offset(), FrameOffset(-3));
    }
}
