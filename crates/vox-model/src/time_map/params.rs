//! 時間マップの数値の組と、ミリ秒からフレームへの換算。

use super::voiced_consonant::NOMINAL_FRAME_MS;

/// 時間マップの数値の組 (design doc `### 数値`)。 既定値は `Default` に 1 か所だけ置く。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeMapParams {
    /// 出だしの長さ (ミリ秒)。
    pub onset_ms: u32,
    /// 残す母音の長さ (ミリ秒)。
    pub vowel_keep_ms: u32,
    /// 直前の子音とみなす部分の上限 (ミリ秒)。
    pub consonant_max_ms: u32,
    /// 最も静かな所を決める、静かさの幅 (dB)。
    pub quiet_range_db: f32,
    /// つなぎの長さ (ミリ秒)。
    pub joint_ms: u32,
    /// 短い間の上限 (ミリ秒。 この値ちょうどは短い間)。 音符どうしのこの長さ以下の間は伸び縮みしない。
    /// 0 なら短い間はない。
    pub short_gap_max_ms: u32,
    /// 有声の子音とみなす部分の上限 (ミリ秒)。 0 と 15 ms 未満では子音は見つからない。
    pub voiced_consonant_max_ms: u32,
    /// 伸縮の判定の下限 (この値ちょうどは範囲の中)。
    pub stretch_min: f64,
    /// 伸縮の判定の上限 (この値ちょうどは範囲の中)。
    pub stretch_max: f64,
}

impl Default for TimeMapParams {
    fn default() -> TimeMapParams {
        TimeMapParams {
            onset_ms: 50,
            vowel_keep_ms: 50,
            consonant_max_ms: 50,
            quiet_range_db: 6.0,
            joint_ms: 5,
            short_gap_max_ms: 50,
            voiced_consonant_max_ms: 80,
            stretch_min: 0.5,
            stretch_max: 2.0,
        }
    }
}

/// `TimeMapParams` のミリ秒の値を、サンプルレートでフレーム数にした値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lengths {
    pub onset: u64,
    pub vowel_keep: u64,
    pub consonant_max: u64,
    pub joint: u64,
    pub short_gap_max: u64,
    pub voiced_consonant_max: u64,
    /// 有声の子音の上限を、解析のフレームの数にした値。
    pub voiced_consonant_max_frames: u64,
    pub quiet_range_db: f32,
}

/// ミリ秒をフレーム数にする (`(ms × sample_rate + 500) / 1000`。 四捨五入)。
pub(crate) fn lengths(params: &TimeMapParams, sample_rate: u32) -> Lengths {
    let to_frames = |ms: u32| (u64::from(ms) * u64::from(sample_rate) + 500) / 1000;
    Lengths {
        onset: to_frames(params.onset_ms),
        vowel_keep: to_frames(params.vowel_keep_ms),
        consonant_max: to_frames(params.consonant_max_ms),
        joint: to_frames(params.joint_ms),
        short_gap_max: to_frames(params.short_gap_max_ms),
        voiced_consonant_max: to_frames(params.voiced_consonant_max_ms),
        voiced_consonant_max_frames: u64::from(params.voiced_consonant_max_ms / NOMINAL_FRAME_MS),
        quiet_range_db: params.quiet_range_db,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_round_ms_to_frames() {
        let params = TimeMapParams::default();
        let at_48k = lengths(&params, 48000);
        assert_eq!(at_48k.onset, 2400);
        assert_eq!(at_48k.vowel_keep, 2400);
        assert_eq!(at_48k.consonant_max, 2400);
        assert_eq!(at_48k.joint, 240);
        assert_eq!(at_48k.quiet_range_db, 6.0);
        let at_44k = lengths(&params, 44100);
        assert_eq!(at_44k.joint, 221);
        assert_eq!(at_44k.onset, 2205);
        // 端数が .5 未満なら切り捨て。 22050 Hz の 5 ms = 110.25 → 110、44100 Hz の 1 ms = 44.1 → 44。
        assert_eq!(lengths(&params, 22050).joint, 110);
        let one_ms = TimeMapParams {
            consonant_max_ms: 1,
            ..params
        };
        assert_eq!(lengths(&one_ms, 44100).consonant_max, 44);
        // ちょうど .5 は切り上げ。 1000 Hz の 0.5 は表せないので、500 Hz の 1 ms = 0.5 → 1。
        assert_eq!(lengths(&one_ms, 500).consonant_max, 1);
    }

    #[test]
    fn short_gap_max_is_rounded_to_frames() {
        let params = TimeMapParams::default();
        assert_eq!(lengths(&params, 1000).short_gap_max, 50);
        assert_eq!(lengths(&params, 44100).short_gap_max, 2205);
        // 22050 Hz の 10 ms = 220.5 は切り上げ。
        let ten_ms = TimeMapParams {
            short_gap_max_ms: 10,
            ..params
        };
        assert_eq!(lengths(&ten_ms, 22050).short_gap_max, 221);
    }

    #[test]
    fn voiced_consonant_max_is_converted_to_frames() {
        let params = TimeMapParams::default();
        let at_48k = lengths(&params, 48000);
        assert_eq!(at_48k.voiced_consonant_max, 3840);
        assert_eq!(at_48k.voiced_consonant_max_frames, 16);
        let at_44k = lengths(&params, 44100);
        assert_eq!(at_44k.voiced_consonant_max, 3528);
        assert_eq!(at_44k.voiced_consonant_max_frames, 16);
        // 解析のフレームの数は 5 ms ごとの切り捨てで、サンプルレートによらない。
        for (ms, frames) in [(14, 2), (15, 3), (0, 0)] {
            let limited = TimeMapParams {
                voiced_consonant_max_ms: ms,
                ..params
            };
            assert_eq!(
                lengths(&limited, 44100).voiced_consonant_max_frames,
                frames,
                "{ms} ms"
            );
        }
        let zero = TimeMapParams {
            voiced_consonant_max_ms: 0,
            ..params
        };
        assert_eq!(lengths(&zero, 48000).voiced_consonant_max, 0);
    }

    #[test]
    fn default_params_follow_the_design_values() {
        let params = TimeMapParams::default();
        assert_eq!(params.onset_ms, 50);
        assert_eq!(params.vowel_keep_ms, 50);
        assert_eq!(params.consonant_max_ms, 50);
        assert_eq!(params.quiet_range_db, 6.0);
        assert_eq!(params.joint_ms, 5);
        assert_eq!(params.short_gap_max_ms, 50);
        assert_eq!(params.voiced_consonant_max_ms, 80);
        assert_eq!(params.stretch_min, 0.5);
        assert_eq!(params.stretch_max, 2.0);
    }
}
