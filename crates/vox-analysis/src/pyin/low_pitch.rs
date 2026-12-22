//! 120 Hz より低い音の F0 の時刻の補正。
//!
//! pYIN の周期 T の候補は、切り出す区間の始まりから W + T サンプルを使うので、低い音ほど遅れた側の
//! 信号まで使い、推定が真値より進む。 ビタビの後の F0 の列に、低い音だけ少し前の時刻を読ませて戻す。

use crate::F0Frame;
use vox_model::Cents;

/// この周波数 (Hz) より低い音に補正を掛ける。 読む時刻のずれはこの周波数で 0 なので、境目で値が跳ばない。
const CORRECTION_LIMIT_HZ: f64 = 120.0;

/// `frames` (ビタビの後の F0 の列。 フレームの間隔は `hop` サンプル) のうち、120 Hz より低いフレームの F0 を、
/// フレームの時刻より (T − 1/120 秒) ÷ 2 だけ前の時刻の F0 に置き換えた列を返す。 T はそのフレームの周期。
///
/// 値はすべて引数の列 (補正前) から読む。 有声・無声と有声確率は変えない。
pub(super) fn correct_low_pitch_timing(
    frames: &[F0Frame],
    sample_rate: u32,
    hop: usize,
) -> Vec<F0Frame> {
    let hop_seconds = hop as f64 / f64::from(sample_rate);
    frames
        .iter()
        .enumerate()
        .map(|(i, &frame)| F0Frame {
            f0: frame
                .f0
                .map(|f0| earlier_pitch(frames, i, f0, hop_seconds).unwrap_or(f0)),
            ..frame
        })
        .collect()
}

/// 有声の `i` 番目のフレーム (F0 は `f0`) が読む時刻の F0 を、前後のフレームのセントの直線補間で求める。
///
/// 次のときは補正しないので `None`: 120 Hz 以上の音、読む時刻が最初のフレームより前、
/// 補間に使うフレームから `i` 番目までに無声のフレームがある。
fn earlier_pitch(frames: &[F0Frame], i: usize, f0: Cents, hop_seconds: f64) -> Option<Cents> {
    let period = 1.0 / (440.0 * ((f0.0 - 6900.0) / 1200.0).exp2());
    // 読む時刻が `i` 番目のフレームより何フレーム前か
    let shift = (period - 1.0 / CORRECTION_LIMIT_HZ) / 2.0 / hop_seconds;
    if shift <= 0.0 {
        return None;
    }
    let older = i.checked_sub(shift.ceil() as usize)?;
    // older 番目から i 番目までの F0。 無声のフレームがあれば None
    let span: Vec<Cents> = frames[older..=i]
        .iter()
        .map(|frame| frame.f0)
        .collect::<Option<_>>()?;
    let older_value = span[0].0;
    let newer_value = span[span.len() - 1 - shift.floor() as usize].0;
    Some(Cents(
        newer_value + (older_value - newer_value) * shift.fract(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F0 の列 (セント。 `None` は無声) に補正を掛け、結果の F0 の列を返す。
    ///
    /// フレームの数、有声・無声、有声確率 (フレームごとに違う値にする) が入力と同じことも確かめる。
    fn correct(cents: &[Option<f64>], sample_rate: u32, hop: usize) -> Vec<Option<f64>> {
        let frames: Vec<F0Frame> = cents
            .iter()
            .enumerate()
            .map(|(i, &cents)| F0Frame {
                f0: cents.map(Cents),
                voiced_probability: 1.0 / (i as f64 + 3.0),
            })
            .collect();
        let corrected = correct_low_pitch_timing(&frames, sample_rate, hop);
        assert_eq!(corrected.len(), frames.len(), "フレームの数");
        for (i, (before, after)) in frames.iter().zip(&corrected).enumerate() {
            assert_eq!(
                after.is_voiced(),
                before.is_voiced(),
                "frame {i} の有声・無声"
            );
            assert_eq!(
                after.voiced_probability.to_bits(),
                before.voiced_probability.to_bits(),
                "frame {i} の有声確率"
            );
        }
        corrected
            .iter()
            .map(|frame| frame.f0.map(|cents| cents.0))
            .collect()
    }

    /// すべて有声の列に、48000 Hz (ホップ 240) で補正を掛ける。
    fn correct_voiced(cents: &[f64]) -> Vec<f64> {
        let input: Vec<Option<f64>> = cents.iter().copied().map(Some).collect();
        correct(&input, 48000, 240).into_iter().flatten().collect()
    }

    /// `got` が `want` から 1e-6 セント以内。
    fn assert_cents(got: f64, want: f64) {
        assert!((got - want).abs() <= 1e-6, "{got} != {want}");
    }

    #[test]
    fn a_low_frame_takes_the_uncorrected_pitch_at_the_earlier_time() {
        // 100 Hz: 読む時刻は (10 ms − 8.33 ms) ÷ 2 = 0.833 ms (1/6 フレーム) 前
        let got = correct_voiced(&[4394.995771500078, 4334.995771500078]);
        assert_cents(got[1], 4344.995771500078);

        // 60 Hz: (16.67 ms − 8.33 ms) ÷ 2 = 4.17 ms (5/6 フレーム) 前
        let got = correct_voiced(&[3420.6370585006307, 3450.6370585006307]);
        assert_cents(got[1], 3425.6370585006307);
    }

    #[test]
    fn consecutive_low_frames_use_uncorrected_values() {
        let got = correct_voiced(&[4454.995771500078, 4394.995771500078, 4334.995771500078]);
        assert_cents(got[2], 4344.995771500078);
    }

    #[test]
    fn reading_before_the_previous_frame_uses_two_frames_back() {
        // 8199 Hz、ホップ 40 (約 4.88 ms)。 55 Hz の読む時刻は約 4.92 ms (1.009 フレーム) 前
        let got = correct(&[Some(3400.0), Some(3340.0), Some(3300.0)], 8199, 40);
        assert_cents(got[2].unwrap_or(f64::NAN), 3340.5607954545453);
    }

    #[test]
    fn a_read_span_with_an_unvoiced_or_missing_frame_is_unchanged() {
        // 8199 Hz、ホップ 40。 55 Hz の読む時刻は 1.009 フレーム前なので、最後のフレームは 2 つ前まで使う
        let cases: [(&str, &[Option<f64>]); 3] = [
            (
                "2 つ前のフレームが無声",
                &[None, Some(3340.0), Some(3300.0)],
            ),
            (
                "1 つ前のフレームだけが無声",
                &[Some(3400.0), None, Some(3300.0)],
            ),
            // 読む時刻が最初のフレームより前 (前のフレームはある)
            ("2 つ前のフレームがない", &[Some(3340.0), Some(3300.0)]),
        ];
        for (name, input) in cases {
            let got = correct(input, 8199, 40);
            assert_eq!(
                got[input.len() - 1].map(f64::to_bits),
                Some(3300.0_f64.to_bits()),
                "{name}"
            );
        }
    }

    #[test]
    fn frames_at_and_above_120_hz_are_unchanged() {
        // 前のフレームは 60 セント高い。 119.9 Hz は前のフレームの側へわずかに動く
        let got = correct_voiced(&[4709.193762002642, 4649.193762002642]);
        let moved = got[1] - 4649.193762002642;
        assert!(moved > 0.0 && moved <= 0.1, "119.9 Hz: {moved}");

        // 120 Hz
        let got = correct_voiced(&[4710.637058500631, 4650.637058500631]);
        assert_cents(got[1], 4650.637058500631);

        // 120.1 Hz
        let got = correct_voiced(&[4712.079152752334, 4652.079152752334]);
        assert_eq!(got[1].to_bits(), 4652.079152752334_f64.to_bits());
    }

    #[test]
    fn a_steady_low_pitch_is_unchanged() {
        for cents in [3300.0, 4152.5920593660185, 4334.995771500078] {
            let got = correct_voiced(&[cents; 8]);
            assert_eq!(got.len(), 8);
            for value in got {
                assert_eq!(value.to_bits(), f64::to_bits(cents), "{cents}");
            }
        }
    }

    #[test]
    fn a_glide_across_120_hz_has_no_step() {
        // 4750 セント (約 127 Hz) から 10 セントずつ下がり、4550 セント (約 113 Hz) まで
        let input: Vec<f64> = (0..21).map(|i| 4750.0 - 10.0 * f64::from(i)).collect();
        let got = correct_voiced(&input);
        assert_eq!(got.len(), 21);
        for (i, pair) in got.windows(2).enumerate().skip(1) {
            let step = pair[1] - pair[0];
            assert!((step + 10.0).abs() <= 0.1, "frame {i} からの差: {step}");
        }
    }

    #[test]
    fn frames_without_a_voiced_predecessor_are_unchanged() {
        let input = [Some(3360.0), Some(3330.0), None, Some(3330.0), Some(3300.0)];
        let got = correct(&input, 48000, 240);
        let bits = |cents: Option<f64>| cents.map(f64::to_bits);
        // 列の最初と、有声の区間の最初
        assert_eq!(bits(got[0]), bits(input[0]));
        assert_eq!(bits(got[3]), bits(input[3]));
        // 前に有声のフレームがあれば変わる
        assert_ne!(bits(got[1]), bits(input[1]));
        assert_ne!(bits(got[4]), bits(input[4]));
    }

    #[test]
    fn an_empty_track_stays_empty() {
        assert!(correct(&[], 48000, 240).is_empty());
    }
}
