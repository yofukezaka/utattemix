//! 帯域別の強さの移り変わり (包絡) と、声の区間ごとに原曲の包絡と一番よく重なるずれ。

use vox_dsp::Stft;

use crate::AnalysisProgress;
use crate::karaoke::KARAOKE_SAMPLE_RATE;
use crate::parallel::map_in_chunks;

/// 包絡の窓 (12 kHz で 20 ms) と FFT の長さ。 1 ビンは 50 Hz。 f252 の初期値。
const FRAME_SAMPLES: usize = 240;
/// フレームの間隔 (12 kHz で 2 ms)。 f252 の初期値。
pub(super) const HOP_SAMPLES: usize = 24;
/// 帯域の数。 f252 の初期値。
const BAND_COUNT: usize = 20;
/// 帯域を分ける範囲。 f252 の初期値。
const BAND_LOW_HERTZ: f64 = 200.0;
const BAND_HIGH_HERTZ: f64 = 5600.0;
/// 対数を取る前の強さに足す値。
const LOG_FLOOR: f64 = 1e-3;
/// 引く平均の前後の幅 (フレーム。 0.5 秒)。 f252 の初期値。
const MEAN_HALF_FRAMES: usize = 250;
/// 声の区間の長さ (フレーム。 2 秒) と、間隔 (1 秒)。 f252 の初期値。
const SECTION_FRAMES: usize = 1000;
const SECTION_HOP_FRAMES: usize = 500;
/// 中心の前後に探す幅 (フレーム。 150 ms)。 f252 の初期値。
const SEARCH_HALF_FRAMES: i64 = 75;
/// 声の区間の包絡の二乗平均が、全体のこの割合に満たなければ使わない。 f252 の初期値。
const MIN_POWER_RATIO: f64 = 0.5;
/// 一番よく重なるずれでの相関がこの値以下の区間は使わない。 f252 の初期値。
const MAX_UNUSABLE_CORRELATION: f64 = 0.15;
/// 区切るフレームの数と区間の数。 区切りごとにキャンセルを確かめ、進捗を報告する。
const CHUNK_FRAMES: usize = 4096;
const CHUNK_SECTIONS: usize = 64;

/// 包絡。 フレームは 2 ms おきで、帯域ごとに前後 0.5 秒の平均を引いてある。
#[derive(Debug, Clone, Default)]
pub(super) struct BandEnvelope {
    /// [帯域][フレーム]
    bands: Vec<Vec<f32>>,
}

impl BandEnvelope {
    fn frame_count(&self) -> usize {
        self.bands.first().map_or(0, Vec::len)
    }

    /// `[f]` は、フレーム `0..f` のすべての帯域の二乗和。
    fn cumulative_power(&self) -> Vec<f64> {
        let mut total = 0.0;
        std::iter::once(0.0)
            .chain((0..self.frame_count()).map(|frame| {
                total += self
                    .bands
                    .iter()
                    .map(|band| f64::from(band[frame]).powi(2))
                    .sum::<f64>();
                total
            }))
            .collect()
    }
}

/// 帯域の端の FFT のビン。 メルの尺度 `ln(1 + f / 700)` で等しい幅に分け、ビンに四捨五入する。
fn band_edges() -> [usize; BAND_COUNT + 1] {
    let mel = |hertz: f64| (hertz / 700.0).ln_1p();
    let (low, high) = (mel(BAND_LOW_HERTZ), mel(BAND_HIGH_HERTZ));
    let bin_hertz = f64::from(KARAOKE_SAMPLE_RATE) / FRAME_SAMPLES as f64;
    std::array::from_fn(|edge| {
        let mel = low + (high - low) * edge as f64 / BAND_COUNT as f64;
        (700.0 * mel.exp_m1() / bin_hertz).round() as usize
    })
}

/// 12 kHz の音の包絡を求める。 音の大きさは、全体の RMS で割ってそろえる。 キャンセルなら `None`。
pub(super) fn band_envelope(
    pcm_12k: &[f32],
    progress: &dyn AnalysisProgress,
) -> Option<BandEnvelope> {
    let squares: f64 = pcm_12k.iter().map(|&x| f64::from(x).powi(2)).sum();
    // RMS で割った音の強さは、元の音の強さに、二乗平均の逆数を掛けた値。 無音は 0
    let scale = if squares > 0.0 {
        pcm_12k.len() as f64 / squares
    } else {
        0.0
    };
    let edges = band_edges();
    let count = Stft::new(FRAME_SAMPLES, HOP_SAMPLES).frame_count(pcm_12k.len());
    let frames = map_in_chunks(
        count,
        CHUNK_FRAMES,
        progress,
        || {
            let stft = Stft::new(FRAME_SAMPLES, HOP_SAMPLES);
            let magnitudes = vec![0.0; stft.bin_count()];
            (stft, magnitudes)
        },
        |(stft, magnitudes), frame| {
            stft.magnitudes(pcm_12k, frame, magnitudes);
            std::array::from_fn::<f32, BAND_COUNT, _>(|band| {
                let bins = &magnitudes[edges[band]..edges[band + 1]];
                let power = bins.iter().map(|x| x * x).sum::<f64>() / bins.len() as f64;
                (power * scale / FRAME_SAMPLES as f64 + LOG_FLOOR).ln() as f32
            })
        },
    )?;

    let bands = (0..BAND_COUNT)
        .map(|band| {
            let mut total = 0.0;
            let cumulative: Vec<f64> = std::iter::once(0.0)
                .chain(frames.iter().map(|frame| {
                    total += f64::from(frame[band]);
                    total
                }))
                .collect();
            // 両端では、ある分だけで平均する
            (0..count)
                .map(|frame| {
                    let low = frame.saturating_sub(MEAN_HALF_FRAMES);
                    let high = (frame + MEAN_HALF_FRAMES + 1).min(count);
                    let mean = (cumulative[high] - cumulative[low]) / (high - low) as f64;
                    (f64::from(frames[frame][band]) - mean) as f32
                })
                .collect()
        })
        .collect();
    Some(BandEnvelope { bands })
}

/// 声の区間ごとの、原曲の包絡と一番よく重なるずれ (フレーム)。 使える区間の分だけを、声の区間の順に
/// 返す。 探すのは `center` の前後 150 ms。 キャンセルなら `None`。
pub(super) fn section_lags(
    song: &BandEnvelope,
    vocal: &BandEnvelope,
    center: i64,
    progress: &dyn AnalysisProgress,
) -> Option<Vec<i64>> {
    let song_cumulative = song.cumulative_power();
    let vocal_cumulative = vocal.cumulative_power();
    let mean_power = |power: f64, frames: usize| power / (frames * BAND_COUNT) as f64;
    let vocal_power = mean_power(
        vocal_cumulative[vocal.frame_count()],
        vocal.frame_count().max(1),
    );
    let count = vocal
        .frame_count()
        .checked_sub(SECTION_FRAMES)
        .map_or(0, |rest| rest / SECTION_HOP_FRAMES + 1);
    let lags = map_in_chunks(
        count,
        CHUNK_SECTIONS,
        progress,
        || (),
        |(), section| {
            let start = section * SECTION_HOP_FRAMES;
            // 探す範囲の全体が原曲に収まる区間だけを使う
            let first = start as i64 + center - SEARCH_HALF_FRAMES;
            let end = first + 2 * SEARCH_HALF_FRAMES + SECTION_FRAMES as i64;
            if first < 0 || end > song.frame_count() as i64 {
                return None;
            }
            let power = vocal_cumulative[start + SECTION_FRAMES] - vocal_cumulative[start];
            let correlation_at = |lag: i64| {
                let at = (start as i64 + lag) as usize;
                let product: f64 = song
                    .bands
                    .iter()
                    .zip(&vocal.bands)
                    .map(|(song, vocal)| {
                        song[at..at + SECTION_FRAMES]
                            .iter()
                            .zip(&vocal[start..start + SECTION_FRAMES])
                            .map(|(&s, &v)| f64::from(s) * f64::from(v))
                            .sum::<f64>()
                    })
                    .sum();
                let song_power = song_cumulative[at + SECTION_FRAMES] - song_cumulative[at];
                let scale = (song_power * power).sqrt();
                if scale > 0.0 { product / scale } else { 0.0 }
            };
            // 同じ相関なら、ずれの小さいほう
            let (lag, correlation) = (center - SEARCH_HALF_FRAMES..=center + SEARCH_HALF_FRAMES)
                .map(|lag| (lag, correlation_at(lag)))
                .fold((center, f64::NEG_INFINITY), |top, next| {
                    if next.1 > top.1 { next } else { top }
                });
            is_usable(mean_power(power, SECTION_FRAMES), vocal_power, correlation).then_some(lag)
        },
    )?;
    Some(lags.into_iter().flatten().collect())
}

/// 区間を中央値に数えるか。 `section_power` と `vocal_power` は包絡の二乗平均、`correlation` は一番よく
/// 重なるずれでの相関。
fn is_usable(section_power: f64, vocal_power: f64, correlation: f64) -> bool {
    section_power >= MIN_POWER_RATIO * vocal_power && correlation > MAX_UNUSABLE_CORRELATION
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::test_support::{Cancelled, NoProgress};
    use vox_testkit::{noise, sine};

    /// 12 kHz の音の包絡の、[帯域][フレーム]。
    fn envelope(pcm: &[f32]) -> Vec<Vec<f32>> {
        band_envelope(pcm, &NoProgress).unwrap_or_default().bands
    }

    /// `frames` の範囲の値がすべて 0 であることを確かめる。
    fn assert_flat(bands: &[Vec<f32>], frames: std::ops::Range<usize>) {
        assert_eq!(bands.len(), 20);
        for (band, values) in bands.iter().enumerate() {
            for frame in frames.clone() {
                let value = values.get(frame).copied();
                assert!(
                    value.is_some_and(|value| value.abs() <= 1e-6),
                    "帯域 {band}、フレーム {frame}: {value:?}"
                );
            }
        }
    }

    #[test]
    fn silence_and_a_steady_sound_are_flat() {
        assert_flat(&envelope(&vec![0.0; 36_000]), 0..1500);
        // 一定の音は、両端で窓が音の外に出るので、前後 0.5 秒が内側に収まるフレームで比べる
        assert_flat(&envelope(&vec![0.5; 72_000]), 260..2740);
        assert_flat(&envelope(&sine(12_000, 1000.0, 0.5, 72_000)), 260..2740);
    }

    #[test]
    fn there_is_a_frame_every_two_milliseconds() {
        for (samples, frames) in [(0, 0), (24, 1), (24_000, 1000), (24_001, 1001)] {
            let bands = envelope(&noise(1, 0.5, samples));
            assert_eq!(bands.len(), 20, "{samples}");
            assert!(bands.iter().all(|band| band.len() == frames), "{samples}");
        }
    }

    #[test]
    fn the_level_of_a_sound_does_not_change_the_envelope() {
        let mut quiet = noise(1, 0.01, 24_000);
        quiet[12_000..].fill(0.0);
        let loud: Vec<f32> = quiet.iter().map(|&x| 10.0 * x).collect();
        let (quiet, loud) = (envelope(&quiet), envelope(&loud));
        assert!(
            quiet.iter().flatten().any(|value| value.abs() > 1.0),
            "変化のある包絡になる"
        );
        assert_eq!(quiet.len(), loud.len());
        for (a, b) in quiet.iter().flatten().zip(loud.iter().flatten()) {
            assert!((a - b).abs() <= 1e-4, "{a} != {b}");
        }
    }

    #[test]
    fn a_tone_raises_the_band_of_its_frequency() {
        // 1 秒の無音の後に 1000 Hz。 1000 Hz は 6 番目 (0 始まり) の帯域
        let mut pcm = vec![0.0; 12_000];
        pcm.extend(sine(12_000, 1000.0, 0.5, 12_000));
        let mut steepest = None;
        for (band, values) in envelope(&pcm).iter().enumerate() {
            for frame in 1..values.len() {
                let rise = values[frame] - values[frame - 1];
                if steepest.is_none_or(|(_, _, most)| rise > most) {
                    steepest = Some((band, frame, rise));
                }
            }
        }
        assert!(matches!(steepest, Some((6, 495..=505, _))), "{steepest:?}");
    }

    /// 乱数の包絡。
    fn random_envelope(seed: u64, frames: usize) -> BandEnvelope {
        BandEnvelope {
            bands: (0..20)
                .map(|band| noise(seed + band, 1.0, frames))
                .collect(),
        }
    }

    /// `song` の `at` フレーム目から、`vocal` の `part` の範囲を写す。 原曲からはみ出す分は捨てる。
    fn embed(
        song: &mut BandEnvelope,
        at: usize,
        vocal: &BandEnvelope,
        part: std::ops::Range<usize>,
    ) {
        for (song, vocal) in song.bands.iter_mut().zip(&vocal.bands) {
            for (slot, &value) in song.iter_mut().skip(at).zip(&vocal[part.clone()]) {
                *slot = value;
            }
        }
    }

    /// `vocal` を `shift` フレーム後ろに置いた、`frames` フレームの原曲。
    fn song_with(vocal: &BandEnvelope, shift: usize, frames: usize) -> BandEnvelope {
        let mut song = random_envelope(900, frames);
        embed(&mut song, shift, vocal, 0..vocal.bands[0].len());
        song
    }

    fn lags(song: &BandEnvelope, vocal: &BandEnvelope, center: i64) -> Option<Vec<i64>> {
        section_lags(song, vocal, center, &NoProgress)
    }

    #[test]
    fn every_section_finds_the_shift() {
        // 3000 フレームの声の区間は 5 つ。 中心が 75 より小さいと、最初の区間は原曲の頭からはみ出す
        let vocal = random_envelope(1, 3000);
        let song = song_with(&vocal, 7, 3500);
        for center in [0, -20, 60] {
            assert_eq!(lags(&song, &vocal, center), Some(vec![7; 4]), "{center}");
        }
    }

    #[test]
    fn the_search_reaches_seventy_five_frames_either_side() {
        let vocal = random_envelope(1, 3000);
        let song = song_with(&vocal, 7, 3500);
        // 中心との差が ±75 なら見つかる
        assert_eq!(lags(&song, &vocal, 7 - 75), Some(vec![7; 4]));
        assert_eq!(lags(&song, &vocal, 7 + 75), Some(vec![7; 5]));
        // ±76 なら見つからず、重ならないずれは相関が小さいので使わない
        assert_eq!(lags(&song, &vocal, 7 - 76), Some(Vec::new()));
        assert_eq!(lags(&song, &vocal, 7 + 76), Some(Vec::new()));
    }

    #[test]
    fn a_section_that_leaves_the_song_is_not_used() {
        let vocal = random_envelope(1, 1000);
        // 後ろの側。 中心 100 の探す範囲の終わりは、100 + 75 + 1000 フレーム
        for (frames, expected) in [(1175, vec![100]), (1174, vec![])] {
            let song = song_with(&vocal, 100, frames);
            assert_eq!(lags(&song, &vocal, 100), Some(expected), "{frames}");
        }
        // 頭の側。 中心 75 の探す範囲の始まりは 0、74 なら −1
        let song = song_with(&vocal, 75, 2000);
        assert_eq!(lags(&song, &vocal, 75), Some(vec![75]));
        assert_eq!(lags(&song, &vocal, 74), Some(vec![]));
    }

    #[test]
    fn only_sections_that_fit_in_the_vocal_are_used() {
        for (frames, expected) in [(999, vec![]), (1000, vec![100]), (1500, vec![100, 100])] {
            let vocal = random_envelope(1, frames);
            let song = song_with(&vocal, 100, 3000);
            assert_eq!(lags(&song, &vocal, 100), Some(expected), "{frames}");
        }
    }

    #[test]
    fn the_lags_follow_the_order_of_the_sections() {
        let vocal = random_envelope(1, 3000);
        let mut song = random_envelope(900, 3500);
        embed(&mut song, 3, &vocal, 0..1500);
        embed(&mut song, 1509, &vocal, 1500..3000);
        let found = lags(&song, &vocal, 75).unwrap_or_default();
        assert_eq!(found.len(), 5, "{found:?}");
        assert_eq!(found[..2], [3, 3], "{found:?}");
        assert_eq!(found[3..], [9, 9], "{found:?}");
    }

    #[test]
    fn a_section_much_weaker_than_the_whole_vocal_is_not_used() {
        // 後ろの 1000 フレームを 0.1 倍にすると、最後の区間は全体の半分に満たない
        let mut vocal = random_envelope(1, 2000);
        for band in &mut vocal.bands {
            for value in &mut band[1000..] {
                *value *= 0.1;
            }
        }
        let song = song_with(&vocal, 100, 3000);
        assert_eq!(lags(&song, &vocal, 100), Some(vec![100, 100]));
    }

    #[test]
    fn a_usable_section_is_strong_enough_and_matches() {
        // 強さは全体の半分ちょうどから、相関は 0.15 を超えるもの
        assert!(is_usable(0.5, 1.0, 0.9));
        assert!(!is_usable(0.4999, 1.0, 0.9));
        assert!(is_usable(1.0, 1.0, 0.1501));
        assert!(!is_usable(1.0, 1.0, 0.15));
        assert!(!is_usable(0.0, 0.0, 0.0));
    }

    #[test]
    fn a_cancelled_analysis_returns_none() {
        assert!(band_envelope(&noise(1, 0.5, 24_000), &Cancelled).is_none());
        let vocal = random_envelope(1, 1000);
        let song = song_with(&vocal, 100, 2000);
        assert_eq!(section_lags(&song, &vocal, 100, &Cancelled), None);
    }
}
