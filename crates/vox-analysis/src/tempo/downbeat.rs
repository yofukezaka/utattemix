//! 小節の頭の位置。 4/4 とみなし、8 分音符の 8 つの位置から、発音の強さと和音の変化で選ぶ。

use std::ops::Range;

use vox_dsp::Stft;

use super::periodicity::{BeatFit, first_maximum};
use super::tuning::{
    CHORD_CONTEXT_EIGHTHS, CHORD_MAX_HZ, CHORD_MIN_HZ, CHORD_SILENCE_RATIO, CHORD_WINDOW_SAMPLES,
    DOWNBEAT_CHANGE_WEIGHT, DOWNBEAT_MEAN_FLOOR, DOWNBEAT_ONSET_HALF_FRAMES,
};
use crate::OnsetEnvelope;
use crate::karaoke::KARAOKE_SAMPLE_RATE;

/// 1 小節の 8 分音符の数。
const EIGHTHS_PER_BAR: usize = 8;
/// 音名の数。
const PITCH_CLASSES: usize = 12;

/// 小節の頭の時刻の 1 つ (秒)。 `range` (曲線のフレームの範囲。 空でない) の始まりから半拍前以降で最初のもの。
///
/// 決めきれない曲でも、最も高い位置を返す。
pub(crate) fn find_bar_start(
    envelope: &OnsetEnvelope,
    pcm_12k: &[f32],
    range: Range<usize>,
    fit: &BeatFit,
) -> f64 {
    let eighth = 0.5 / fit.frequency;
    let range_start = envelope.time_of(range.start).0;
    let range_end = envelope.time_of(range.end - 1).0;
    // 範囲の近くにある 8 分音符の番号 (`fit.eighth_time` が 0)
    let margin = DOWNBEAT_ONSET_HALF_FRAMES as f64 * OnsetEnvelope::FRAME_SECONDS;
    let first = ((range_start - margin - fit.eighth_time) / eighth).ceil() as i64;
    let last = ((range_end + margin - fit.eighth_time) / eighth).floor() as i64;
    let time_of_eighth = |index: i64| fit.eighth_time + index as f64 * eighth;
    let position_of = |index: i64| index.rem_euclid(EIGHTHS_PER_BAR as i64) as usize;

    let mut onsets = [(0.0, 0_u32); EIGHTHS_PER_BAR];
    for index in first..=last {
        let frame = ((time_of_eighth(index) - envelope.time_of(0).0) / OnsetEnvelope::FRAME_SECONDS)
            .round() as i64;
        let from = (frame - DOWNBEAT_ONSET_HALF_FRAMES).max(range.start as i64);
        let to = (frame + DOWNBEAT_ONSET_HALF_FRAMES + 1).min(range.end as i64);
        if from < to {
            let strongest = envelope.values()[from as usize..to as usize]
                .iter()
                .fold(0.0, |max, &value| f64::max(max, value));
            add(&mut onsets[position_of(index)], strongest);
        }
    }

    let chords = chord_vectors(
        pcm_12k,
        (first..=last).map(|index| {
            // 8 分音符の中央のサンプル
            (time_of_eighth(index) + eighth / 2.0) * f64::from(KARAOKE_SAMPLE_RATE)
        }),
    );
    let mut changes = [(0.0, 0_u32); EIGHTHS_PER_BAR];
    for (offset, around) in chords.windows(2 * CHORD_CONTEXT_EIGHTHS).enumerate() {
        let (before, after) = around.split_at(CHORD_CONTEXT_EIGHTHS);
        if let (Some(before), Some(after)) = (mean_vector(before), mean_vector(after)) {
            let index = first + (offset + CHORD_CONTEXT_EIGHTHS) as i64;
            add(
                &mut changes[position_of(index)],
                1.0 - cosine(&before, &after),
            );
        }
    }

    let position = pick_position(&onsets.map(average), &changes.map(average));
    let bar = EIGHTHS_PER_BAR as f64 * eighth;
    let origin = time_of_eighth(position as i64);
    // 半拍は 8 分音符 1 つ分
    origin + ((range_start - eighth - origin) / bar).ceil() * bar
}

fn add(total: &mut (f64, u32), value: f64) {
    total.0 += value;
    total.1 += 1;
}

fn average((sum, count): (f64, u32)) -> Option<f64> {
    (count > 0).then(|| sum / f64::from(count))
}

/// `centers` (サンプル。 端数は四捨五入) の 8 分音符ごとの、長さを 1 にそろえた音名の強さ。
/// 信号の外と無音は `None`。
fn chord_vectors(
    pcm_12k: &[f32],
    centers: impl Iterator<Item = f64>,
) -> Vec<Option<[f64; PITCH_CLASSES]>> {
    let mut stft = Stft::new(CHORD_WINDOW_SAMPLES, 1);
    let found: Vec<[f64; PITCH_CLASSES]> = centers
        .map(|center| {
            let center = center.round();
            if center >= 0.0 && center < pcm_12k.len() as f64 {
                pitch_classes(&mut stft, pcm_12k, center as usize)
            } else {
                [0.0; PITCH_CLASSES]
            }
        })
        .collect();
    let total = |classes: &[f64; PITCH_CLASSES]| classes.iter().sum::<f64>();
    let loudest = found.iter().map(total).fold(0.0, f64::max);
    found
        .into_iter()
        .map(|classes| {
            (total(&classes) > CHORD_SILENCE_RATIO * loudest).then(|| {
                let length = classes.iter().map(|x| x * x).sum::<f64>().sqrt();
                classes.map(|x| x / length)
            })
        })
        .collect()
}

/// `vectors` の平均。 1 つでも `None` があれば `None`。
fn mean_vector(vectors: &[Option<[f64; PITCH_CLASSES]>]) -> Option<[f64; PITCH_CLASSES]> {
    let mut mean = [0.0; PITCH_CLASSES];
    for vector in vectors {
        for (slot, value) in mean.iter_mut().zip((*vector)?) {
            *slot += value / vectors.len() as f64;
        }
    }
    Some(mean)
}

fn cosine(a: &[f64; PITCH_CLASSES], b: &[f64; PITCH_CLASSES]) -> f64 {
    let dot = |x: &[f64; PITCH_CLASSES], y: &[f64; PITCH_CLASSES]| {
        x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>()
    };
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
}

/// `center` (サンプル) を中央にしたフレームの、音名ごとの山の頂点の大きさの和 (C が 0)。
/// `stft` はホップが 1 のもの。
fn pitch_classes(stft: &mut Stft, pcm_12k: &[f32], center: usize) -> [f64; PITCH_CLASSES] {
    let mut magnitudes = vec![0.0; stft.bin_count()];
    stft.magnitudes(pcm_12k, center, &mut magnitudes);
    let bin_hz = f64::from(KARAOKE_SAMPLE_RATE) / stft.frame_len() as f64;
    let mut classes = [0.0; PITCH_CLASSES];
    for (bin, around) in magnitudes.windows(3).enumerate() {
        let frequency = (bin + 1) as f64 * bin_hz;
        let peak = around[1] > around[0] && around[1] >= around[2];
        if peak && (CHORD_MIN_HZ..=CHORD_MAX_HZ).contains(&frequency) {
            // 440 Hz は A (C から 9 半音上)
            let semitone = (12.0 * (frequency / 440.0).log2()).round() as i64 + 9;
            classes[semitone.rem_euclid(PITCH_CLASSES as i64) as usize] += around[1];
        }
    }
    classes
}

/// 8 分音符の位置ごとの、発音の強さと和音の変化の平均から、小節の頭の位置を選ぶ。
///
/// それぞれを `(値 − 平均) / (平均 + DOWNBEAT_MEAN_FLOOR)` にして足し、最大の位置を返す (同じなら前)。
/// 値のない位置の差は 0。
fn pick_position(
    onset: &[Option<f64>; EIGHTHS_PER_BAR],
    change: &[Option<f64>; EIGHTHS_PER_BAR],
) -> usize {
    let relative = |values: &[Option<f64>; EIGHTHS_PER_BAR]| {
        let count = values.iter().flatten().count();
        let mean = values.iter().flatten().sum::<f64>() / count.max(1) as f64;
        values.map(|value| value.map_or(0.0, |value| (value - mean) / (mean + DOWNBEAT_MEAN_FLOOR)))
    };
    let (onset, change) = (relative(onset), relative(change));
    let scores = onset
        .iter()
        .zip(change)
        .map(|(onset, change)| onset + DOWNBEAT_CHANGE_WEIGHT * change);
    first_maximum(scores).map_or(0, |(position, _)| position)
}

#[cfg(test)]
mod tests {
    use vox_testkit::{AccompanimentSpec, accompaniment, silence, sine};

    use super::*;
    use crate::AnalysisProgress;
    use crate::onset_envelope::envelope_of;

    struct NoProgress;

    impl AnalysisProgress for NoProgress {
        fn report(&self, _fraction: f64) {}

        fn is_cancelled(&self) -> bool {
            false
        }
    }

    /// 120 BPM (8 分音符は 0.25 秒) の拍で、0 秒に 8 分音符がある当てはめ。
    const FIT: BeatFit = BeatFit {
        frequency: 2.0,
        eighth_time: 0.0,
        salience: 10.0,
        coherence: 1.0,
    };

    fn envelope(pcm: &[f32]) -> OnsetEnvelope {
        let found = envelope_of(pcm, &NoProgress);
        assert!(found.is_some(), "キャンセルしていないので、結果を返す");
        found.expect("直前で確かめた")
    }

    /// 30 秒の 120 BPM の伴奏。 小節の頭は `first_bar` から 2 秒ごと (前は弱起)。
    fn song(first_bar: f64, drums: bool, chords: bool) -> Vec<f32> {
        let mut spec = AccompanimentSpec::new(12_000, 30.0, 120.0);
        spec.first_bar = first_bar;
        spec.lead_in = true;
        spec.drums = drums;
        if !chords {
            spec.chords = Vec::new();
        }
        accompaniment(&spec).pcm
    }

    fn assert_bar_start(found: f64, expected: f64) {
        assert!((found - expected).abs() < 1e-9, "{found} != {expected}");
    }

    #[test]
    fn the_first_bar_from_half_a_beat_before_the_range_is_returned() {
        // 小節の頭は 0、2、4、… 秒。 フレーム i の時刻は 0.004 × i + 0.008 秒
        let pcm = song(0.0, true, true);
        let envelope = envelope(&pcm);
        let frames = envelope.values().len();
        let bar_start = |from| find_bar_start(&envelope, &pcm, from..frames, &FIT);
        assert_bar_start(bar_start(0), 0.0);
        // 始まりが 4.248 秒なら、半拍 (0.25 秒) 前は 3.998 秒で、4 秒の小節の頭を含む
        assert_bar_start(bar_start(1060), 4.0);
        // 4.252 秒なら 4.002 秒で、次の小節の頭
        assert_bar_start(bar_start(1061), 6.0);
    }

    #[test]
    fn the_chord_changes_alone_find_the_bar_start() {
        // 発音の強さは一様 (0) にする。 小節の頭は 0.75 秒 (8 分音符の 4 つ目の位置)
        let pcm = song(0.75, false, true);
        let flat = OnsetEnvelope::from_values(vec![0.0; envelope(&pcm).values().len()]);
        let found = find_bar_start(&flat, &pcm, 0..flat.values().len(), &FIT);
        assert_bar_start(found, 0.75);
    }

    #[test]
    fn the_downbeat_accent_alone_finds_the_bar_start() {
        // 音名の強さは、無音の音を渡して除く。 1 拍目のキックが強い
        let pcm = song(0.75, true, false);
        let envelope = envelope(&pcm);
        let quiet = silence(pcm.len());
        let found = find_bar_start(&envelope, &quiet, 0..envelope.values().len(), &FIT);
        assert_bar_start(found, 0.75);
    }

    #[test]
    fn only_the_peaks_between_55_and_2000_hz_are_counted_as_pitch_classes() {
        let low = sine(12_000, 40.0, 0.5, 12_000);
        let middle = sine(12_000, 440.0, 0.5, 12_000);
        let high = sine(12_000, 2100.0, 0.5, 12_000);
        let pcm: Vec<f32> = low
            .iter()
            .zip(&middle)
            .zip(&high)
            .map(|((a, b), c)| a + b + c)
            .collect();
        let mut stft = Stft::new(4096, 1);
        let classes = pitch_classes(&mut stft, &pcm, 6000);
        let total: f64 = classes.iter().map(|x| x * x).sum::<f64>().sqrt();
        // 440 Hz は A (C から数えて 9)
        assert!(classes[9] > 0.999 * total && total > 0.0, "{classes:?}");
    }

    #[test]
    fn the_pitch_classes_of_silence_are_all_zero() {
        let mut stft = Stft::new(4096, 1);
        assert_eq!(pitch_classes(&mut stft, &silence(12_000), 6000), [0.0; 12]);
    }

    fn values(list: [f64; 8]) -> [Option<f64>; 8] {
        list.map(Some)
    }

    #[test]
    fn the_two_clues_are_added_relative_to_their_means() {
        // 変化の位置 4: (0.9 − 0.55) ÷ (0.55 + 0.02) = 0.61。 発音の位置 0: (0.01 − 0.00125) ÷ 0.02125 = 0.41
        let onset = values([0.01, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let change = values([0.5, 0.5, 0.5, 0.5, 0.9, 0.5, 0.5, 0.5]);
        assert_eq!(pick_position(&onset, &change), 4);
        // 発音の差が 0.02 なら 0.0175 ÷ 0.0225 = 0.78 で、変化の 0.61 を超える
        let strong = values([0.02, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(pick_position(&strong, &change), 0);
    }

    #[test]
    fn the_earlier_position_wins_a_tie() {
        let onset = values([1.0, 1.0, 3.0, 1.0, 1.0, 1.0, 3.0, 1.0]);
        assert_eq!(pick_position(&onset, &[None; 8]), 2);
    }

    #[test]
    fn a_position_without_a_value_is_treated_as_the_mean() {
        // 値のない位置は差 0。 ある位置の平均より小さい値は負になるので、値のない位置が勝つ
        let mut change = [None; 8];
        change[0] = Some(0.2);
        change[5] = Some(0.2);
        let mut onset = values([1.0; 8]);
        onset[3] = Some(2.0);
        assert_eq!(pick_position(&onset, &change), 3);
        change[5] = Some(0.9);
        assert_eq!(pick_position(&[None; 8], &change), 5);
    }
}
