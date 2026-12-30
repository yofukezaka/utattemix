//! カラオケのキーの判定。
//!
//! 12 kHz にした音のフレームごとに、半音ごとのスペクトルの山の最大を 12 の音名に畳み、曲全体で
//! 平均した値と 24 のキーの型との相関を比べる。

use std::ops::Range;

use rayon::prelude::*;
use vox_dsp::Stft;
use vox_model::{KeyMode, MusicalKey, SAMPLE_RATE_RANGE};

use crate::AnalysisProgress;
use crate::karaoke::{KARAOKE_SAMPLE_RATE, resample_karaoke};
use crate::karaoke_tuning::{
    KEY_BAND_FLOOR_RATIO, KEY_CONTRAST_MIN, KEY_HIGHEST_NOTE, KEY_HOP_SAMPLES,
    KEY_LEVEL_GATE_RATIO, KEY_LOWEST_NOTE, KEY_MAJOR_PROFILE, KEY_MINOR_PROFILE,
    KEY_WINDOW_SAMPLES, MIN_SECONDS,
};
use crate::progress::{OverallProgress, StageProgress};

/// `analyze_key` の進捗の重み: 12 kHz への変換は 0.0 以上 `RESAMPLE_END` 以下、スペクトルは 1.0 まで。
const RESAMPLE_END: f64 = 0.6;
/// STFT を区切るフレームの数。 区切りごとにキャンセルを確かめ、進捗を報告する。
const CHUNK_FRAMES: usize = 64;
/// 並列の計算の 1 つの仕事のフレームの数 (STFT の準備を割り引くため)。
const TASK_FRAMES: usize = 8;
/// 数える半音の数。
const SEMITONES: usize = (KEY_HIGHEST_NOTE - KEY_LOWEST_NOTE) as usize + 1;

/// キーの候補。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyCandidate {
    pub key: MusicalKey,
    /// 型との相関 (−1 以上 1 以下)。
    pub correlation: f64,
}

/// キーの判定の結果。
#[derive(Debug, Clone, PartialEq)]
pub enum KeyAnalysis {
    /// 判定できた。 相関の高い順の、違う 3 つのキー。
    Detected([KeyCandidate; 3]),
    /// 判定できない (短すぎる、無音、音名の偏りがない)。 誤りではない。
    Undetectable,
}

/// モノラルの PCM (カラオケ) から、可能性の高い順に 3 つのキーを求める。 キャンセルなら `None`。
///
/// 有限でないサンプルは 0、大きさが 65536 を超えるサンプルは ±65536 として扱う。
/// 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 進捗は 0.0 から 1.0 を報告する。
///
/// # Panics
///
/// `sample_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき。
pub fn analyze_key(
    pcm: &[f32],
    sample_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<KeyAnalysis> {
    assert!(
        SAMPLE_RATE_RANGE.contains(&sample_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
    let overall = OverallProgress::new(progress);
    overall.report(0.0);
    if overall.is_cancelled() {
        return None;
    }
    // 長さは、変換する前の元のサンプルで比べる
    if (pcm.len() as u64) < MIN_SECONDS * u64::from(sample_rate) {
        overall.report(1.0);
        return Some(KeyAnalysis::Undetectable);
    }
    let resample_stage = StageProgress {
        overall: &overall,
        start: 0.0,
        end: RESAMPLE_END,
    };
    let pcm_12k = resample_karaoke(pcm, sample_rate, &resample_stage)?;
    let spectrum_stage = StageProgress {
        overall: &overall,
        start: RESAMPLE_END,
        end: 1.0,
    };
    let frames = spectrum_frames(&pcm_12k, &spectrum_stage)?;
    let result =
        mean_classes(&frames).map_or(KeyAnalysis::Undetectable, |classes| classify(&classes));
    overall.report(1.0);
    Some(result)
}

/// 1 フレームのスペクトルから取った値。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Frame {
    /// フレームの大きさ。 数える音域のビンの二乗和の平方根。
    pub(crate) level: f64,
    /// 全ビンの二乗和の平方根。
    pub(crate) full_level: f64,
    /// 音名 (0 = C) ごとの、半音の山の振幅の和。 数える範囲に山がなければ、すべて 0。
    pub(crate) classes: [f64; 12],
}

/// 長さ `length` の信号で、窓が信号に収まるフレームの番号。 はみ出すフレームは、0 で埋めた境目の段差
/// (直流のずれがある音) が山になるので、数えない。
fn whole_window_frames(length: usize) -> Range<usize> {
    // フレーム `f` の窓は、中央の `f × KEY_HOP_SAMPLES` から前後 `half` サンプル
    let half = KEY_WINDOW_SAMPLES / 2;
    let first = half.div_ceil(KEY_HOP_SAMPLES);
    let end = length
        .checked_sub(half)
        .map_or(0, |last_center| last_center / KEY_HOP_SAMPLES + 1);
    first..end.max(first)
}

/// 12 kHz の PCM の、窓が信号に収まる全フレームの値を求める。 キャンセルなら `None`。 進捗は 0.0 から
/// 1.0 を報告する。
fn spectrum_frames(pcm_12k: &[f32], progress: &dyn AnalysisProgress) -> Option<Vec<Frame>> {
    let numbers = whole_window_frames(pcm_12k.len());
    let count = numbers.len();
    let mut frames = vec![Frame::default(); count];
    // フレームごとの写像だけを並列にする。
    for (chunk, slots) in frames.chunks_mut(CHUNK_FRAMES).enumerate() {
        if progress.is_cancelled() {
            return None;
        }
        let start = chunk * CHUNK_FRAMES;
        slots
            .par_chunks_mut(TASK_FRAMES)
            .enumerate()
            .for_each(|(task, out)| {
                frame_block(pcm_12k, numbers.start + start + task * TASK_FRAMES, out);
            });
        progress.report((start + slots.len()) as f64 / count as f64);
    }
    // 最後の区切りの計算の間の要求も受ける
    if progress.is_cancelled() {
        return None;
    }
    Some(frames)
}

/// フレーム `first` から `out.len()` 個の値を `out` に書く。
fn frame_block(pcm_12k: &[f32], first: usize, out: &mut [Frame]) {
    let mut stft = Stft::new(KEY_WINDOW_SAMPLES, KEY_HOP_SAMPLES);
    let mut magnitudes = vec![0.0_f64; stft.bin_count()];
    for (offset, slot) in out.iter_mut().enumerate() {
        stft.magnitudes(pcm_12k, first + offset, &mut magnitudes);
        *slot = frame_from_spectrum(&magnitudes);
    }
}

/// 1 フレームの振幅スペクトルから、フレームの値を求める。
fn frame_from_spectrum(magnitudes: &[f64]) -> Frame {
    frame_in::<SEMITONES>(magnitudes, bin_hertz(), KEY_LOWEST_NOTE, KEY_HIGHEST_NOTE)
}

/// ビンの間隔が `bin_hertz` の振幅スペクトルから、ノート番号 `lowest_note` から `highest_note` までの
/// `N` 半音を数えた、フレームの値を求める。
pub(crate) fn frame_in<const N: usize>(
    magnitudes: &[f64],
    bin_hertz: f64,
    lowest_note: u8,
    highest_note: u8,
) -> Frame {
    let root_sum_square = |values: &[f64]| values.iter().map(|x| x * x).sum::<f64>().sqrt();
    let level = root_sum_square(&magnitudes[band_bins_in(bin_hertz, lowest_note, highest_note)]);
    let full_level = root_sum_square(magnitudes);
    let peaks: [f64; N] = note_peaks_in(magnitudes, bin_hertz, lowest_note);
    let mut classes = [0.0; 12];
    // オクターブの和。 MIDI ノート番号を 12 で割った余りが音名
    for (note, peak) in (usize::from(lowest_note)..).zip(peaks) {
        classes[note % 12] += peak;
    }
    Frame {
        level,
        full_level,
        classes,
    }
}

/// ビンの間隔が `bin_hertz` のとき、ノート番号 `lowest` の半音下の境から、`highest` の半音上の境の
/// 手前までの周波数を持つビン。
fn band_bins_in(bin_hertz: f64, lowest: u8, highest: u8) -> Range<usize> {
    // MIDI ノート番号 `note` (69 = 440 Hz) の周波数以上の、最初のビン
    let first_bin_from =
        |note: f64| (440.0 * 2f64.powf((note - 69.0) / 12.0) / bin_hertz).ceil() as usize;
    first_bin_from(f64::from(lowest) - 0.5)..first_bin_from(f64::from(highest) + 0.5)
}

/// ビンの間隔 (Hz)。
fn bin_hertz() -> f64 {
    f64::from(KARAOKE_SAMPLE_RATE) / KEY_WINDOW_SAMPLES as f64
}

/// ビンの間隔が `bin_hertz` の振幅スペクトルの山を、最も近い半音に入れ、ノート番号 `lowest_note` から
/// `N` 半音の、半音ごとの山の振幅の最大を返す。 添字 0 が `lowest_note`。 山のない半音は 0。
fn note_peaks_in<const N: usize>(magnitudes: &[f64], bin_hertz: f64, lowest_note: u8) -> [f64; N] {
    let mut peaks = [0.0_f64; N];
    for (index, near) in magnitudes.windows(3).enumerate() {
        let (before, center, after) = (near[0], near[1], near[2]);
        if !(center > before && center >= after) {
            continue;
        }
        let frequency = ((index + 1) as f64 + peak_offset(before, center, after)) * bin_hertz;
        // MIDI ノート番号 (69 = 440 Hz)
        let note = (69.0 + 12.0 * (frequency / 440.0).log2()).round();
        let slot = note - f64::from(lowest_note);
        if (0.0..N as f64).contains(&slot) {
            let peak = &mut peaks[slot as usize];
            *peak = peak.max(center);
        }
    }
    peaks
}

/// 山の 3 点の振幅の対数に放物線を当てはめた頂点の、中央のビンからのずれ (−0.5 以上 0.5 以下)。
/// 対数が取れない (隣が 0) か、放物線にならない (対数が同じ値に丸まる) ときは 0。
fn peak_offset(before: f64, center: f64, after: f64) -> f64 {
    if before == 0.0 || after == 0.0 {
        return 0.0;
    }
    let (a, b, c) = (before.ln(), center.ln(), after.ln());
    let curvature = a - 2.0 * b + c;
    if curvature < 0.0 {
        0.5 * (a - c) / curvature
    } else {
        0.0
    }
}

/// 無音の時間を除いたフレームの音名の値を、それぞれ合計 1 にそろえて平均する。 残るフレームが
/// なければ `None`。
fn mean_classes(frames: &[Frame]) -> Option<[f64; 12]> {
    let loudest = frames.iter().map(|frame| frame.level).fold(0.0, f64::max);
    let mut total = [0.0_f64; 12];
    let mut count = 0_usize;
    // 番号の順に 1 スレッドで足す
    for frame in frames {
        let sum: f64 = frame.classes.iter().sum();
        if frame.level < KEY_LEVEL_GATE_RATIO * loudest
            || frame.level < KEY_BAND_FLOOR_RATIO * frame.full_level
            || sum == 0.0
        {
            continue;
        }
        for (slot, value) in total.iter_mut().zip(frame.classes) {
            *slot += value / sum;
        }
        count += 1;
    }
    (count > 0).then(|| total.map(|value| value / count as f64))
}

/// 平均した音名の値から、キーを判定する。 値の合計は正であること。
fn classify(classes: &[f64; 12]) -> KeyAnalysis {
    let (mean, deviation) = mean_and_deviation(classes);
    if deviation / mean < KEY_CONTRAST_MIN {
        return KeyAnalysis::Undetectable;
    }
    let mut candidates = MusicalKey::ALL.map(|key| KeyCandidate {
        key,
        correlation: correlation(classes, key),
    });
    // 安定な並べ替えなので、同じ相関なら `ALL` の順になる
    candidates.sort_by(|a, b| b.correlation.total_cmp(&a.correlation));
    KeyAnalysis::Detected([candidates[0], candidates[1], candidates[2]])
}

/// 平均と標準偏差 (12 で割る)。
fn mean_and_deviation(values: &[f64; 12]) -> (f64, f64) {
    let mean = values.iter().sum::<f64>() / 12.0;
    let variance = values.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / 12.0;
    (mean, variance.sqrt())
}

/// 音名の値と、`key` の主音の分だけ回した型との、ピアソンの相関。
fn correlation(classes: &[f64; 12], key: MusicalKey) -> f64 {
    let profile = match key.mode() {
        KeyMode::Major => &KEY_MAJOR_PROFILE,
        KeyMode::Minor => &KEY_MINOR_PROFILE,
    };
    let (_, class_deviation) = mean_and_deviation(classes);
    // 型の値は整数なので、和と二乗和は丸めなしで求まり、長調と短調で同じ平均と偏差になる
    let sum: f64 = profile.iter().sum();
    let squares: f64 = profile.iter().map(|x| x * x).sum();
    let mean = sum / 12.0;
    let deviation = ((squares - sum * mean) / 12.0).sqrt();
    // 主音からの順に足す。 同じ相関になるはずのキーが、足す順の丸めで前後しないようにする
    let covariance = profile
        .iter()
        .enumerate()
        .map(|(degree, value)| classes[(usize::from(key.tonic()) + degree) % 12] * (value - mean))
        .sum::<f64>()
        / 12.0;
    (covariance / (class_deviation * deviation)).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use vox_dsp::Stft;
    use vox_model::KeyMode;

    use super::*;
    use crate::karaoke_tuning::{KEY_HOP_SAMPLES, KEY_WINDOW_SAMPLES};
    use crate::progress::test_support::NoProgress;

    /// キーの判定のビンの間隔と下端で拾った、半音ごとの山。
    fn note_peaks(magnitudes: &[f64]) -> [f64; SEMITONES] {
        note_peaks_in(magnitudes, bin_hertz(), KEY_LOWEST_NOTE)
    }

    /// 12 kHz の `frequency` の正弦の、途中のフレーム (窓が信号に収まる) の振幅スペクトル。
    fn spectrum(frequency: f64) -> Vec<f64> {
        let pcm = vox_testkit::sine(12_000, frequency, 0.5, 24_000);
        let mut stft = Stft::new(KEY_WINDOW_SAMPLES, KEY_HOP_SAMPLES);
        let mut magnitudes = vec![0.0; stft.bin_count()];
        stft.magnitudes(&pcm, 5, &mut magnitudes);
        magnitudes
    }

    fn largest(values: &[f64]) -> f64 {
        values.iter().copied().fold(0.0, f64::max)
    }

    /// `frequency` の正弦の山が、ノート番号 `note` の半音に入る。
    fn assert_peak_in_note(frequency: f64, note: usize) {
        let magnitudes = spectrum(frequency);
        let peaks = note_peaks(&magnitudes);
        let top = largest(&magnitudes);
        assert!(top > 100.0, "正弦の山がある: {top}");
        assert_eq!(
            peaks[note - 40],
            top,
            "{frequency} Hz の山がノート {note} に入る: {peaks:?}"
        );
    }

    #[test]
    fn sines_within_half_a_semitone_of_a_note_are_in_the_note() {
        // 440 Hz と、その −49 セントと +49 セント
        assert_peak_in_note(440.0, 69);
        assert_peak_in_note(427.72, 69);
        assert_peak_in_note(452.63, 69);
    }

    #[test]
    fn the_peak_frequency_is_interpolated_between_the_bins() {
        // 84.6 Hz はノート 40.45。 最も近いビン (84.96 Hz) の周波数のままだと、ノート 41 になる
        assert_peak_in_note(84.6, 40);
    }

    #[test]
    fn the_lowest_and_highest_notes_are_counted() {
        assert_peak_in_note(82.4069, 40);
        assert_peak_in_note(1244.508, 87);
    }

    #[test]
    fn notes_outside_the_range_are_not_counted() {
        // ノート 39 と 88。 範囲の中に入りうるのは、窓の小さい副次の山だけ
        for frequency in [77.7817, 1318.510] {
            let magnitudes = spectrum(frequency);
            let top = largest(&magnitudes);
            let counted = largest(&note_peaks(&magnitudes));
            assert!(top > 100.0, "正弦の山がある: {top}");
            assert!(counted < top * 0.05, "{frequency} Hz: {counted} / {top}");
        }
    }

    #[test]
    fn a_peak_next_to_an_empty_bin_stays_at_its_bin() {
        // ビン 300 は 439.45 Hz (ノート 69)。 隣のビンが 0 なので、対数の補間はできない
        let mut magnitudes = vec![0.0; 4097];
        magnitudes[300] = 1.0;
        assert_eq!(note_peaks(&magnitudes)[29], 1.0);
        magnitudes[299] = 0.5;
        assert_eq!(note_peaks(&magnitudes)[29], 1.0);
    }

    #[test]
    fn a_peak_whose_logarithms_are_level_stays_at_its_bin() {
        // 対数が同じ値に丸まる 3 点 (放物線の分母が 0)
        let mut magnitudes = vec![0.0; 4097];
        magnitudes[299] = f64::from_bits(1000.0_f64.to_bits() - 1);
        magnitudes[300] = 1000.0;
        magnitudes[301] = 1000.0;
        assert_eq!(note_peaks(&magnitudes)[29], 1000.0);
    }

    /// 音名 `class` だけに `value` があるフレーム。
    fn frame(level: f64, class: usize, value: f64) -> Frame {
        let mut classes = [0.0; 12];
        classes[class] = value;
        Frame {
            level,
            full_level: level,
            classes,
        }
    }

    #[test]
    fn each_frame_is_weighted_equally_after_its_sum_is_made_one() {
        let frames = [frame(100.0, 0, 2.0), frame(100.0, 4, 6.0)];
        let mut expected = [0.0; 12];
        expected[0] = 0.5;
        expected[4] = 0.5;
        assert_eq!(mean_classes(&frames), Some(expected));
    }

    #[test]
    fn frames_below_one_percent_of_the_loudest_frame_are_not_counted() {
        let mut both = [0.0; 12];
        both[0] = 0.5;
        both[4] = 0.5;
        let mut only_loud = [0.0; 12];
        only_loud[0] = 1.0;
        // 音量の尺度によらない
        for scale in [1.0, 1e-20] {
            let quiet = |level: f64| {
                mean_classes(&[frame(100.0 * scale, 0, 1.0), frame(level * scale, 4, 1.0)])
            };
            assert_eq!(quiet(1.01), Some(both), "尺度 {scale}");
            assert_eq!(quiet(0.99), Some(only_loud), "尺度 {scale}");
        }
    }

    #[test]
    fn the_level_of_a_frame_is_measured_only_in_the_counted_range() {
        // ノート 39.5 以上 87.5 未満は、ビン 55 (80.6 Hz) 以上 874 (1280.3 Hz) 以下
        let mut magnitudes = vec![0.0; 4097];
        magnitudes[0] = 1000.0;
        magnitudes[54] = 100.0;
        magnitudes[55] = 3.0;
        magnitudes[874] = 4.0;
        magnitudes[875] = 100.0;
        let found = frame_from_spectrum(&magnitudes);
        assert_eq!(found.level, 5.0);
        // 全ビンの二乗和は 1000² + 100² + 3² + 4² + 100²
        assert!(
            (found.full_level - 1_020_025.0_f64.sqrt()).abs() < 1e-9,
            "{}",
            found.full_level
        );
    }

    #[test]
    fn components_outside_the_range_do_not_raise_the_one_percent_gate() {
        // 音域の中が 100 の C のフレーム (直流と 80 Hz より低い音が大きい) と、2 の E のフレーム
        let mut loud = vec![0.0; 4097];
        loud[0] = 100_000.0;
        loud[30] = 100_000.0;
        loud[357] = 100.0;
        let mut quiet = vec![0.0; 4097];
        quiet[450] = 2.0;
        let frames = [frame_from_spectrum(&loud), frame_from_spectrum(&quiet)];
        let mut expected = [0.0; 12];
        expected[0] = 0.5;
        expected[4] = 0.5;
        assert_eq!(mean_classes(&frames), Some(expected));
    }

    #[test]
    fn frames_whose_range_is_only_rounding_noise_are_not_counted() {
        let mut both = [0.0; 12];
        both[0] = 0.5;
        both[4] = 0.5;
        let mut only_clean = [0.0; 12];
        only_clean[0] = 1.0;
        for scale in [1.0, 1e-20] {
            // 音域の中の大きさは同じで、全ビンの大きさに対する比だけが違う
            let with_ratio = |ratio: f64| {
                let level = 2.0 * scale;
                let clean = frame(level, 0, 1.0);
                let noisy = Frame {
                    full_level: level / ratio,
                    ..frame(level, 4, 1.0)
                };
                mean_classes(&[clean, noisy])
            };
            assert_eq!(with_ratio(1.01e-5), Some(both), "尺度 {scale}");
            assert_eq!(with_ratio(0.99e-5), Some(only_clean), "尺度 {scale}");
        }
    }

    #[test]
    fn frames_without_a_peak_are_not_counted() {
        let empty = Frame {
            level: 100.0,
            full_level: 100.0,
            classes: [0.0; 12],
        };
        let mut expected = [0.0; 12];
        expected[7] = 1.0;
        assert_eq!(
            mean_classes(&[empty, frame(100.0, 7, 3.0), empty]),
            Some(expected)
        );
        assert_eq!(mean_classes(&[empty, empty]), None);
        assert_eq!(mean_classes(&[Frame::default()]), None);
        assert_eq!(mean_classes(&[]), None);
    }

    /// 長さ `length` の 12 kHz の無音の、`sounding` の範囲だけに 440 Hz の正弦がある音の、数える
    /// フレームの大きさ。
    fn counted_levels(length: usize, sounding: std::ops::Range<usize>) -> Vec<f64> {
        let mut pcm = vec![0.0_f32; length];
        let tone = vox_testkit::sine(12_000, 440.0, 0.5, sounding.len());
        pcm[sounding].copy_from_slice(&tone);
        let frames = spectrum_frames(&pcm, &NoProgress).unwrap_or_default();
        frames.iter().map(|frame| frame.level).collect()
    }

    #[test]
    fn frames_whose_window_starts_before_the_signal_are_not_counted() {
        // 先頭の 2048 サンプルは、中央が 0・2048・4096 のフレームの窓に入る。 窓が信号に収まるのは
        // 中央が 4096 のフレームから
        let levels = counted_levels(120_832, 0..2048);
        assert_eq!(levels.len(), 56);
        assert!(levels[0] > 1.0, "{}", levels[0]);
        assert_eq!(levels[1], 0.0);
    }

    #[test]
    fn frames_whose_window_ends_after_the_signal_are_not_counted() {
        // 120832 = 2048 × 57 + 4096。 中央が 2048 × 57 のフレームは、窓が末尾ちょうどまでで数える
        let levels = counted_levels(120_832, 118_784..120_832);
        assert_eq!(levels.len(), 56);
        assert!(levels[55] > 1.0, "{}", levels[55]);
        assert_eq!(levels[54], 0.0);
        // 1 サンプル短いと、そのフレームは窓がはみ出すので数えない
        let shorter = counted_levels(120_831, 118_784..120_831);
        assert_eq!(shorter.len(), 55);
        assert_eq!(shorter[54], 0.0);
    }

    #[test]
    fn a_signal_shorter_than_the_window_has_no_frame() {
        assert_eq!(counted_levels(8192, 0..8192).len(), 1);
        assert!(counted_levels(8191, 0..8191).is_empty());
        assert!(counted_levels(0, 0..0).is_empty());
    }

    /// 1 つおきに `high` と `low` の 12 の値。 平均は 2 つの中点、標準偏差は差の半分。
    fn alternating(high: f64, low: f64) -> [f64; 12] {
        std::array::from_fn(|i| if i % 2 == 0 { high } else { low })
    }

    #[test]
    fn a_spread_below_the_threshold_is_undetectable() {
        // 標準偏差 ÷ 平均は 0.1701 と 0.1699
        let above = classify(&alternating(1.1701, 0.8299));
        assert!(matches!(above, KeyAnalysis::Detected(_)), "{above:?}");
        let below = classify(&alternating(1.1699, 0.8301));
        assert_eq!(below, KeyAnalysis::Undetectable);
    }

    fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
        let key = MusicalKey::new(tonic, mode);
        assert!(key.is_some(), "主音は 11 以下");
        key.expect("主音は 11 以下")
    }

    /// 音名 `class` だけが大きい値で判定した、3 つのキー。
    fn ranked_for_one_class(class: usize) -> Vec<MusicalKey> {
        let mut classes = [0.0; 12];
        classes[class] = 1.0;
        match classify(&classes) {
            KeyAnalysis::Detected(candidates) => candidates.map(|c| c.key).to_vec(),
            KeyAnalysis::Undetectable => Vec::new(),
        }
    }

    #[test]
    fn the_correlation_is_pearsons_correlation_with_the_rotated_profile() {
        // G だけ: G 長調は型の主音の 3、C 長調は型の 7 半音上の 2
        let mut classes = [0.0; 12];
        classes[7] = 1.0;
        let of = |tonic| correlation(&classes, key(tonic, KeyMode::Major));
        assert!((of(7) - 0.658_579).abs() < 1e-6, "{}", of(7));
        assert!((of(0) - 0.342_461).abs() < 1e-6, "{}", of(0));
    }

    #[test]
    fn keys_with_the_same_correlation_are_in_the_order_of_all_the_keys() {
        // C だけ: 主音が C の 2 つが同じ相関。 3 位は、C が型の 2 の音になる F・Ab 長調と F・A 短調のうち、
        // 順が最も前の F 長調
        let expected_c = [
            key(0, KeyMode::Major),
            key(0, KeyMode::Minor),
            key(5, KeyMode::Major),
        ];
        // E だけ: E 長調・E 短調。 3 位は、C・A 長調と C#・A 短調のうち C 長調
        let expected_e = [
            key(4, KeyMode::Major),
            key(4, KeyMode::Minor),
            key(0, KeyMode::Major),
        ];
        for _ in 0..2 {
            assert_eq!(ranked_for_one_class(0), expected_c);
            assert_eq!(ranked_for_one_class(4), expected_e);
        }
    }
}
