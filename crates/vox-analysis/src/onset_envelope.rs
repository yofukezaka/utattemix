//! カラオケの発音の強さの曲線。 テンポと拍 (f125) と、歌い出し (f127) が使う。
//!
//! 歌声の音符分割に使う発音検出 (`onset`) とは別のもので、打楽器と伴奏の鳴り始めを、
//! 短い間隔で連続した値として持つ。

use rayon::prelude::*;
use vox_dsp::Stft;
use vox_model::Seconds;

use crate::karaoke::{level_gain, resample_karaoke};
use crate::progress::{OverallProgress, StageProgress};
use crate::tempo::tuning::{
    ONSET_AVERAGE_HALF_FRAMES, ONSET_HOP_SAMPLES, ONSET_LOG_GAIN, ONSET_TIME_CORRECTION_SECONDS,
    ONSET_WINDOW_SAMPLES,
};
use crate::{AnalysisProgress, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};

/// `onset_envelope` の進捗の重み: 12 kHz への変換は 0.0 以上 `RESAMPLE_END` 以下。 テンポの解析の全体の重み
/// (変換 0〜0.35、発音の強さ 0.35〜0.80) の比に合わせる。
const RESAMPLE_END: f64 = 0.35 / 0.80;
/// STFT を区切るフレームの数。 区切りごとにキャンセルを確かめ、進捗を報告する。
const CHUNK_FRAMES: usize = 1024;
/// 並列の計算の 1 つの仕事のフレームの数 (STFT の準備と、前のフレームの計算し直しを割り引くため)。
const TASK_FRAMES: usize = 32;

/// カラオケの発音の強さの曲線。 `values` は 0 以上で、フレームは `FRAME_SECONDS` 間隔。
#[derive(Debug, Clone, PartialEq)]
pub struct OnsetEnvelope {
    values: Vec<f64>,
}

impl OnsetEnvelope {
    /// フレームの間隔 (秒)。
    pub const FRAME_SECONDS: f64 = 0.004;

    /// 決めた値の曲線。 テンポの判定のテストで、正解の分かる曲線を作る。
    #[cfg(test)]
    pub(crate) fn from_values(values: Vec<f64>) -> Self {
        Self { values }
    }

    /// フレームごとの発音の強さ。
    #[must_use]
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// フレーム `index` の元音源時刻。 時刻の補正はこの関数だけが行う。
    #[must_use]
    pub fn time_of(&self, index: usize) -> Seconds {
        Seconds(index as f64 * Self::FRAME_SECONDS + ONSET_TIME_CORRECTION_SECONDS)
    }
}

/// モノラルの PCM の発音の強さの曲線を求める。 キャンセルなら `None`。
///
/// 12 kHz にしてから、音量をそろえ、フレームごとの対数の振幅の増分の和から移動平均を引く。
/// 有限でないサンプルは 0、大きさが 65536 を超えるサンプルは ±65536 として扱う。 この上限に届かない
/// 範囲で曲の音量を一定の比で変えても、曲線は変わらない。
/// 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 進捗は 0.0 から 1.0 を報告する。
///
/// 先頭のフレーム (8 ms) は、前のフレームがないので 0 になる。 0 秒ちょうどの立ち上がりは、最初の値が
/// 次のフレーム (12 ms) に出る。
///
/// # Panics
///
/// `sample_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき。
pub fn onset_envelope(
    pcm: &[f32],
    sample_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<OnsetEnvelope> {
    assert!(
        (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
    let overall = OverallProgress::new(progress);
    let resample_stage = StageProgress {
        overall: &overall,
        start: 0.0,
        end: RESAMPLE_END,
    };
    let pcm_12k = resample_karaoke(pcm, sample_rate, &resample_stage)?;
    let envelope_stage = StageProgress {
        overall: &overall,
        start: RESAMPLE_END,
        end: 1.0,
    };
    envelope_of(&pcm_12k, &envelope_stage)
}

/// 12 kHz の PCM の発音の強さの曲線を求める。 キャンセルなら `None`。 進捗は 0.0 から 1.0 を報告する。
///
/// フレーム `i` の中央は `i × 48` サンプル。 `flux[i] = Σ_k max(0, L[i][k] − L[i − 1][k])`
/// (`L` は音量をそろえた振幅の対数圧縮。 `flux[0]` は 0) から、移動平均を引いて負を 0 にする。
/// 無音 (倍率が 0) なら、すべて 0 になる。
pub(crate) fn envelope_of(
    pcm_12k: &[f32],
    progress: &dyn AnalysisProgress,
) -> Option<OnsetEnvelope> {
    progress.report(0.0);
    if progress.is_cancelled() {
        return None;
    }
    let gain = level_gain(pcm_12k);
    let frames = Stft::new(ONSET_WINDOW_SAMPLES, ONSET_HOP_SAMPLES).frame_count(pcm_12k.len());
    let mut flux = vec![0.0_f64; frames];
    // フレームごとの写像だけを並列にする (和は各フレームの中で周波数の低い方から足す)。
    for (chunk, slots) in flux.chunks_mut(CHUNK_FRAMES).enumerate() {
        if progress.is_cancelled() {
            return None;
        }
        let start = chunk * CHUNK_FRAMES;
        slots
            .par_chunks_mut(TASK_FRAMES)
            .enumerate()
            .for_each(|(task, out)| flux_block(pcm_12k, gain, start + task * TASK_FRAMES, out));
        progress.report((start + slots.len()) as f64 / frames as f64);
    }
    // 最後の区切りの計算の間の要求も受ける
    if progress.is_cancelled() {
        return None;
    }
    let values = subtract_moving_average(&flux);
    progress.report(1.0);
    Some(OnsetEnvelope { values })
}

/// フレーム `first` から `out.len()` 個の、対数の振幅の増分の和を `out` に書く。 前のフレームの STFT は、
/// この仕事の中で計算し直す。
fn flux_block(pcm_12k: &[f32], gain: f64, first: usize, out: &mut [f64]) {
    let mut stft = Stft::new(ONSET_WINDOW_SAMPLES, ONSET_HOP_SAMPLES);
    let mut magnitudes = vec![0.0_f64; stft.bin_count()];
    let mut previous = vec![0.0_f64; stft.bin_count()];
    if first > 0 {
        stft.magnitudes(pcm_12k, first - 1, &mut magnitudes);
        for (slot, magnitude) in previous.iter_mut().zip(&magnitudes) {
            *slot = compress(*magnitude, gain);
        }
    }
    for (offset, value) in out.iter_mut().enumerate() {
        let frame = first + offset;
        stft.magnitudes(pcm_12k, frame, &mut magnitudes);
        let mut sum = 0.0;
        for (slot, magnitude) in previous.iter_mut().zip(&magnitudes) {
            let level = compress(*magnitude, gain);
            sum += (level - *slot).max(0.0);
            *slot = level;
        }
        *value = if frame == 0 { 0.0 } else { sum };
    }
}

/// 振幅スペクトルの値を、音量の倍率 `gain` を掛けてから対数圧縮する。
fn compress(magnitude: f64, gain: f64) -> f64 {
    let amplitude = magnitude * gain / (ONSET_WINDOW_SAMPLES / 2) as f64;
    (ONSET_LOG_GAIN * amplitude).ln_1p()
}

/// 前後 `ONSET_AVERAGE_HALF_FRAMES` フレームの移動平均を引き、負を 0 にする。
fn subtract_moving_average(flux: &[f64]) -> Vec<f64> {
    (0..flux.len())
        .map(|i| {
            // 端は、ある分だけで平均する。
            let from = i.saturating_sub(ONSET_AVERAGE_HALF_FRAMES);
            let to = (i + ONSET_AVERAGE_HALF_FRAMES + 1).min(flux.len());
            let mean = flux[from..to].iter().sum::<f64>() / (to - from) as f64;
            (flux[i] - mean).max(0.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoProgress;

    impl AnalysisProgress for NoProgress {
        fn report(&self, _fraction: f64) {}

        fn is_cancelled(&self) -> bool {
            false
        }
    }

    #[test]
    fn magnitude_is_divided_by_half_the_window_and_compressed_with_thirty() {
        // 窓 512 の振幅 256 は、振幅 1.0 のサイン波の大きさ: ln(1 + 30 × 1.0)
        assert!((compress(256.0, 1.0) - 31.0_f64.ln()).abs() < 1e-12);
        // 倍率は振幅に掛ける: ln(1 + 30 × 0.5)
        assert!((compress(256.0, 0.5) - 16.0_f64.ln()).abs() < 1e-12);
        assert_eq!(compress(0.0, 4.0), 0.0);
    }

    /// 長さ 300 の、100 番目が 125、`other` 番目が 1000 で、ほかは 0 の列から、移動平均を引いた列。
    fn two_impulses(other: usize) -> Vec<f64> {
        let mut flux = vec![0.0; 300];
        flux[100] = 125.0;
        flux[other] = 1000.0;
        subtract_moving_average(&flux)
    }

    #[test]
    fn the_average_covers_62_frames_on_each_side() {
        // 62 フレーム先は平均に入る: 125 − (125 + 1000) ÷ 125 = 116
        let near = two_impulses(162);
        assert_eq!(near.len(), 300);
        assert!((near[100] - 116.0).abs() < 1e-9, "{}", near[100]);
        // 63 フレーム先は入らない: 125 − 125 ÷ 125 = 124
        let far = two_impulses(163);
        assert!((far[100] - 124.0).abs() < 1e-9, "{}", far[100]);
        // 手前の側も同じ
        let before = two_impulses(38);
        assert!((before[100] - 116.0).abs() < 1e-9, "{}", before[100]);
        let further = two_impulses(37);
        assert!((further[100] - 124.0).abs() < 1e-9, "{}", further[100]);
    }

    #[test]
    fn the_average_at_the_edges_uses_the_frames_that_exist() {
        let mut flux = vec![0.0; 300];
        flux[0] = 63.0;
        flux[299] = 126.0;
        let values = subtract_moving_average(&flux);
        assert_eq!(values.len(), 300);
        // 先頭は 0〜62 の 63 フレーム: 63 − 63 ÷ 63 = 62
        assert!((values[0] - 62.0).abs() < 1e-9, "{}", values[0]);
        // 末尾は 237〜299 の 63 フレーム: 126 − 126 ÷ 63 = 124
        assert!((values[299] - 124.0).abs() < 1e-9, "{}", values[299]);
        // 平均を下回るフレームは 0
        assert_eq!(values[1], 0.0);
    }

    #[test]
    fn a_steady_periodic_sound_has_no_onset_at_the_frames_where_the_work_is_split() {
        // 1000 Hz は 12 サンプルの周期で、フレームの間隔 48 サンプルはその 4 倍。 途中のフレームは
        // すべて同じ窓の中身になるので、増分は厳密に 0 (1500 フレームは、区切りを 2 つ以上またぐ)
        let period = vox_testkit::sine(12_000, 1000.0, 0.5, 12);
        let pcm: Vec<f32> = period.iter().copied().cycle().take(72_000).collect();
        let envelope = envelope_of(&pcm, &NoProgress);
        let values = envelope.map_or_else(Vec::new, |envelope| envelope.values().to_vec());
        assert_eq!(values.len(), 1500);
        for (i, value) in values.iter().enumerate().take(1400).skip(100) {
            assert_eq!(*value, 0.0, "フレーム {i}");
        }
    }

    #[test]
    fn an_envelope_cancelled_after_the_last_chunk_returns_none() {
        // 最後の区切りの進捗 (1.0) の後に、キャンセルを要求する
        #[derive(Default)]
        struct CancelAtTheEnd(std::cell::Cell<bool>);

        impl AnalysisProgress for CancelAtTheEnd {
            fn report(&self, fraction: f64) {
                if fraction >= 1.0 {
                    self.0.set(true);
                }
            }

            fn is_cancelled(&self) -> bool {
                self.0.get()
            }
        }

        let progress = CancelAtTheEnd::default();
        let found = envelope_of(&[0.0; 4800], &progress);
        assert!(progress.0.get(), "最後の区切りまで進んだ");
        assert_eq!(found, None);
    }

    #[test]
    fn a_cancelled_envelope_returns_none() {
        struct Cancelled;

        impl AnalysisProgress for Cancelled {
            fn report(&self, _fraction: f64) {}

            fn is_cancelled(&self) -> bool {
                true
            }
        }

        assert_eq!(envelope_of(&[0.0; 100], &Cancelled), None);
    }
}
