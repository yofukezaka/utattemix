//! 再生用スナップショット。エンジンが再生に使う、トラックとセグメントの一覧。

use std::sync::Arc;

use vox_model::TrackId;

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
    fn frames(&self) -> u64;
}

/// 再生用スナップショットの 1 トラック分。
#[derive(Clone)]
pub struct TrackPlayback {
    pub track: TrackId,
    pub segment: Arc<dyn SegmentSamples>,
    /// トラックの入力が不連続になったことをエンジンに知らせる番号 (リサンプラーの作り直しの判定に使う)。
    pub input_version: u64,
}

impl TrackPlayback {
    /// トラックの終端の出力のフレーム番号。
    ///
    /// トラックのフレーム数 × 出力のサンプルレートを整数で求め、トラックのサンプルレートで割った商を
    /// 四捨五入する (小数部がちょうど 0.5 のときは 0 から遠い方に丸める)。
    pub fn end_frame(&self, output_rate: u32) -> u64 {
        scale_rounded(
            self.segment.frames(),
            output_rate,
            self.segment.sample_rate(),
        )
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
    use crate::test_support::track;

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

    #[test]
    fn project_end_is_zero_without_tracks() {
        assert_eq!(PlaybackSnapshot::default().project_end(48000), 0);
    }
}
