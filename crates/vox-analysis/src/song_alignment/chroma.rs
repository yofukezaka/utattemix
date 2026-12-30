//! 音高クラス (12 の音名ごとの強さ) の、0.1 秒ごとの列。

use rayon::prelude::*;
use vox_dsp::Stft;

use crate::AnalysisProgress;
use crate::karaoke::KARAOKE_SAMPLE_RATE;
use crate::key::{band_bins_in, note_peaks_in};

use super::tuning::{
    CHROMA_BAND_FLOOR_RATIO, CHROMA_HIGHEST_NOTE, CHROMA_HOP_SAMPLES, CHROMA_LEVEL_GATE_RATIO,
    CHROMA_LOWEST_NOTE, CHROMA_WINDOW_SAMPLES,
};

/// STFT を区切るフレームの数。 区切りごとにキャンセルを確かめ、進捗を報告する。
const CHUNK_FRAMES: usize = 64;
/// 数える半音の数。
const SEMITONES: usize = (CHROMA_HIGHEST_NOTE - CHROMA_LOWEST_NOTE) as usize + 1;
/// STFT のホップ。 フレーム `i` の窓の中央を `i × CHROMA_HOP_SAMPLES + CHROMA_HOP_SAMPLES / 2` に
/// 置くため、半分のホップの STFT の奇数番目のフレームを読む。
const STFT_HOP_SAMPLES: usize = CHROMA_HOP_SAMPLES / 2;

/// 音高クラスの列。 有音のフレームは、平均 0、長さ 1。 無音のフレームはすべて 0。
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Chroma {
    pub(crate) frames: Vec<[f32; 12]>,
    pub(crate) active: Vec<bool>,
}

/// 1 フレームのスペクトルから取った値。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RawFrame {
    /// 数える音域のビンの二乗和の平方根。
    level: f64,
    /// 全ビンの二乗和の平方根。
    full_level: f64,
    /// 音名 (0 = C) ごとの、半音の山の振幅の和。
    classes: [f64; 12],
}

/// 12 kHz の PCM の音高クラスの列を求める。 キャンセルなら `None`。
///
/// フレームの数は `pcm_12k.len() / CHROMA_HOP_SAMPLES` (切り捨て)。 フレーム `i` の窓の中央は
/// `1200i + 600` サンプルで、信号の外は 0。 進捗は 0.0 から 1.0 を報告する。
pub(crate) fn chroma_of(pcm_12k: &[f32], progress: &dyn AnalysisProgress) -> Option<Chroma> {
    let count = pcm_12k.len() / CHROMA_HOP_SAMPLES;
    let raw = map_in_chunks(
        count,
        CHUNK_FRAMES,
        progress,
        || {
            let stft = Stft::new(CHROMA_WINDOW_SAMPLES, STFT_HOP_SAMPLES);
            let magnitudes = vec![0.0_f64; stft.bin_count()];
            (stft, magnitudes)
        },
        |(stft, magnitudes), index| {
            stft.magnitudes(pcm_12k, 2 * index + 1, magnitudes);
            raw_frame(magnitudes)
        },
    )?;
    Some(normalize(&raw))
}

/// 添字ごとの写像を、`chunk` 個ずつ並列に行う。 区切りごとにキャンセルを確かめ、進捗を報告する。
/// 結果は添字の順なので、スレッドの数によらない。 キャンセルなら `None`。
pub(super) fn map_in_chunks<S, T: Send>(
    count: usize,
    chunk: usize,
    progress: &dyn AnalysisProgress,
    init: impl Fn() -> S + Sync + Send,
    map: impl Fn(&mut S, usize) -> T + Sync + Send,
) -> Option<Vec<T>> {
    let mut results = Vec::with_capacity(count);
    for first in (0..count).step_by(chunk) {
        if progress.is_cancelled() {
            return None;
        }
        let end = (first + chunk).min(count);
        results.par_extend((first..end).into_par_iter().map_init(&init, &map));
        progress.report(end as f64 / count as f64);
    }
    // 最後の区切りの計算の間の要求も受ける
    if progress.is_cancelled() {
        return None;
    }
    progress.report(1.0);
    Some(results)
}

/// 1 フレームの振幅スペクトルから、フレームの値を求める。
fn raw_frame(magnitudes: &[f64]) -> RawFrame {
    let bin_hertz = f64::from(KARAOKE_SAMPLE_RATE) / CHROMA_WINDOW_SAMPLES as f64;
    let root_sum_square = |values: &[f64]| values.iter().map(|x| x * x).sum::<f64>().sqrt();
    let band = band_bins_in(bin_hertz, CHROMA_LOWEST_NOTE, CHROMA_HIGHEST_NOTE);
    let peaks: [f64; SEMITONES] = note_peaks_in(magnitudes, bin_hertz, CHROMA_LOWEST_NOTE);
    let mut classes = [0.0; 12];
    // MIDI ノート番号を 12 で割った余りが音名
    for (note, peak) in (usize::from(CHROMA_LOWEST_NOTE)..).zip(peaks) {
        classes[note % 12] += peak;
    }
    RawFrame {
        level: root_sum_square(&magnitudes[band]),
        full_level: root_sum_square(magnitudes),
        classes,
    }
}

/// フレームの値の列から、音高クラスの列を作る。 音名の値の平方根を取り、平均を引き、長さ 1 にそろえる。
/// 無音のフレームは、すべて 0。
fn normalize(raw: &[RawFrame]) -> Chroma {
    let loudest = raw.iter().map(|frame| frame.level).fold(0.0, f64::max);
    let (frames, active) = raw
        .iter()
        .map(|frame| {
            let audible = frame.level >= CHROMA_LEVEL_GATE_RATIO * loudest
                && frame.level >= CHROMA_BAND_FLOOR_RATIO * frame.full_level;
            let roots = frame.classes.map(f64::sqrt);
            let mean = roots.iter().sum::<f64>() / 12.0;
            let centered = roots.map(|x| x - mean);
            let length = centered.iter().map(|x| x * x).sum::<f64>().sqrt();
            if audible && length > 0.0 {
                (centered.map(|x| (x / length) as f32), true)
            } else {
                ([0.0; 12], false)
            }
        })
        .unzip();
    Chroma { frames, active }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::progress::test_support::{Cancelled, NoProgress};

    fn chroma(pcm: &[f32]) -> Chroma {
        chroma_of(pcm, &NoProgress).unwrap_or_default()
    }

    /// 窓が信号に収まるフレーム (3 秒の信号の 2 番目から 27 番目)。
    const INNER: std::ops::Range<usize> = 2..28;

    fn sine(frequency: f64, amplitude: f64, frames: usize) -> Vec<f32> {
        vox_testkit::sine(12_000, frequency, amplitude, frames)
    }

    #[test]
    fn a_sine_at_440_hz_is_strongest_in_class_a_and_every_other_class_is_negative() {
        let found = chroma(&sine(440.0, 0.5, 36_000));
        assert_eq!(found.frames.len(), 30);
        for index in INNER {
            let frame = found.frames[index];
            assert!(found.active[index], "{index}");
            assert!(frame[9] > 0.9, "{index}: {frame:?}");
            for (class, value) in frame.iter().enumerate() {
                assert!(class == 9 || *value < 0.0, "{index}: {frame:?}");
            }
        }
    }

    #[test]
    fn every_sounding_frame_has_a_length_of_one() {
        let mut pcm = sine(440.0, 0.5, 36_000);
        pcm.extend(vox_testkit::noise(1, 0.3, 24_000));
        let found = chroma(&pcm);
        assert_eq!(found.active.iter().filter(|active| **active).count(), 50);
        for frame in &found.frames {
            let length: f32 = frame.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((length - 1.0).abs() < 1e-5, "{length}");
        }
    }

    #[test]
    fn the_frames_do_not_change_when_the_volume_is_lowered_to_a_tenth() {
        // 正弦だけの音は、山のない音名の値が f32 の丸めの雑音で決まり、平方根がそれを大きくするので、
        // 雑音を足してすべての音名に音の山を持たせる
        let loud: Vec<f32> = sine(440.0, 0.5, 36_000)
            .iter()
            .zip(vox_testkit::noise(2, 0.05, 36_000))
            .map(|(a, b)| a + b)
            .collect();
        let quiet: Vec<f32> = loud.iter().map(|x| x * 0.1).collect();
        let (loud, quiet) = (chroma(&loud), chroma(&quiet));
        assert_eq!(loud.frames.len(), 30);
        assert_eq!(loud.active, quiet.active);
        for (a, b) in loud.frames.iter().zip(&quiet.frames) {
            for (x, y) in a.iter().zip(b) {
                assert!((x - y).abs() < 1e-4, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn silence_has_no_sounding_frame() {
        let found = chroma(&[0.0; 12_000]);
        assert_eq!(found.active, vec![false; 10]);
        assert_eq!(found.frames, vec![[0.0; 12]; 10]);
    }

    #[test]
    fn a_frame_below_one_percent_of_the_loudest_frame_is_silent() {
        // 前の 1.5 秒は大きく、後ろの 1.5 秒は `ratio` 倍。 フレーム 20 の窓は後ろの中に収まる
        let quiet_part_is_active = |ratio: f64| {
            let mut pcm = sine(440.0, 0.5, 18_000);
            pcm.extend(sine(440.0, 0.5 * ratio, 18_000));
            chroma(&pcm).active.get(20).copied()
        };
        assert_eq!(quiet_part_is_active(0.011), Some(true));
        assert_eq!(quiet_part_is_active(0.009), Some(false));
    }

    #[test]
    fn there_is_one_frame_per_twelve_hundred_samples() {
        let count = |length| chroma(&sine(440.0, 0.5, length)).frames.len();
        assert_eq!(count(12_000), 10);
        assert_eq!(count(11_999), 9);
        assert_eq!(count(0), 0);
    }

    #[test]
    fn the_window_of_a_frame_is_centered_in_the_middle_of_its_tenth_of_a_second() {
        // 6000 サンプル (0.5 秒) で A から C に変わる。 中央が 5400 のフレーム 4 は A が、
        // 6600 のフレーム 5 は C が大きい
        let mut pcm = sine(440.0, 0.5, 6000);
        pcm.extend(sine(523.25, 0.5, 6000));
        let found = chroma(&pcm);
        assert_eq!(found.frames.len(), 10);
        let (before, after) = (found.frames[4], found.frames[5]);
        // 中央が 600 ずれていると、どちらかのフレームは 2 つの音が半分ずつになり、差がなくなる
        assert!(before[9] - before[0] > 0.3, "{before:?}");
        assert!(after[0] - after[9] > 0.3, "{after:?}");
    }

    #[test]
    fn the_notes_from_c3_to_b6_are_counted() {
        // ビンの間隔は 2.93 Hz。 ビン 45 は C3 (130.8 Hz)、674 は B6 (1975.5 Hz)、
        // 42 は B2、713 は C7
        let mut magnitudes = vec![0.0; 2049];
        magnitudes[42] = 100.0;
        magnitudes[45] = 4.0;
        magnitudes[674] = 9.0;
        magnitudes[713] = 100.0;
        let mut expected = [0.0; 12];
        expected[0] = 4.0;
        expected[11] = 9.0;
        assert_eq!(raw_frame(&magnitudes).classes, expected);
    }

    #[test]
    fn the_level_of_a_frame_is_measured_only_in_the_counted_range() {
        // ノート 47.5 以上 95.5 未満は、ビン 44 (128.9 Hz) 以上 694 (2033.2 Hz) 以下
        let mut magnitudes = vec![0.0; 2049];
        magnitudes[43] = 100.0;
        magnitudes[44] = 3.0;
        magnitudes[694] = 4.0;
        magnitudes[695] = 100.0;
        let found = raw_frame(&magnitudes);
        assert_eq!(found.level, 5.0);
        assert!(
            (found.full_level - 20_025.0_f64.sqrt()).abs() < 1e-9,
            "{}",
            found.full_level
        );
    }

    fn raw(level: f64, full_level: f64, classes: [f64; 12]) -> RawFrame {
        RawFrame {
            level,
            full_level,
            classes,
        }
    }

    #[test]
    fn the_classes_are_square_roots_with_the_mean_removed_and_a_length_of_one() {
        let mut classes = [0.0; 12];
        classes[0] = 4.0;
        classes[1] = 1.0;
        let found = normalize(&[raw(1.0, 1.0, classes)]);
        // 平方根は 2 と 1、平均は 0.25、引いた後の長さは √4.25
        let mut expected = [-0.121_267_8_f32; 12];
        expected[0] = 0.848_874_6;
        expected[1] = 0.363_803_4;
        assert_eq!(found.active, vec![true]);
        for (value, expected) in found.frames[0].iter().zip(expected) {
            assert!((value - expected).abs() < 1e-6, "{:?}", found.frames[0]);
        }
    }

    #[test]
    fn a_frame_with_no_peak_or_only_rounding_noise_is_silent() {
        let mut classes = [0.0; 12];
        classes[0] = 1.0;
        let found = normalize(&[
            raw(1.0, 1.0, classes),
            raw(1.0, 1.0, [0.0; 12]),
            raw(1.0, 1.0 / 1.01e-5, classes),
            raw(1.0, 1.0 / 0.99e-5, classes),
        ]);
        assert_eq!(found.active, vec![true, false, true, false]);
        assert_eq!(found.frames.get(1), Some(&[0.0; 12]));
        assert_eq!(found.frames.get(3), Some(&[0.0; 12]));
    }

    /// 報告を記録し、`cancel_after_report` なら、報告の後はキャンセルを要求する。
    struct Recording {
        reports: RefCell<Vec<f64>>,
        cancelled: Cell<bool>,
        cancel_after_report: bool,
    }

    impl AnalysisProgress for Recording {
        fn report(&self, fraction: f64) {
            self.reports.borrow_mut().push(fraction);
            self.cancelled.set(self.cancel_after_report);
        }

        fn is_cancelled(&self) -> bool {
            self.cancelled.get()
        }
    }

    fn recording(cancel_after_report: bool) -> Recording {
        Recording {
            reports: RefCell::new(Vec::new()),
            cancelled: Cell::new(false),
            cancel_after_report,
        }
    }

    #[test]
    fn progress_does_not_decrease_and_ends_at_one() {
        for length in [0, 120_000, 600_000] {
            let progress = recording(false);
            let _ = chroma_of(&vec![0.0; length], &progress);
            let reports = progress.reports.into_inner();
            assert_eq!(reports.last(), Some(&1.0), "{length}: {reports:?}");
            assert!(
                reports.windows(2).all(|pair| pair[0] <= pair[1]),
                "{reports:?}"
            );
        }
    }

    #[test]
    fn a_cancelled_computation_returns_none() {
        assert_eq!(chroma_of(&[0.0; 12_000], &Cancelled), None);
        // 最後の区切りの計算の間の要求も受ける
        assert_eq!(chroma_of(&[0.0; 12_000], &recording(true)), None);
    }
}
