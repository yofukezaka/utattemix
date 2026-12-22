//! pYIN (確率的 YIN) による F0 推定。

mod candidates;
mod low_pitch;
mod viterbi;

use crate::{AnalysisProgress, F0Estimator, F0Frame, F0Track};
use rayon::prelude::*;
use vox_dsp::YinDifference;
use vox_model::{Cents, FrameCount};

pub(crate) use candidates::{Candidate, cumulative_mean_normalized, frame_candidates};

/// 受け付けるサンプルレートの下限 (Hz)。
const MIN_SAMPLE_RATE: u32 = 8000;
/// 受け付けるサンプルレートの上限 (Hz)。
const MAX_SAMPLE_RATE: u32 = 384_000;
/// 推定する音高の下限 (Hz)。 最大の遅れ `tau_max` を決める。
const MIN_FREQUENCY: u32 = 55;
/// 推定する音高の上限 (Hz)。 最小の遅れ `tau_min` を決める。
const MAX_FREQUENCY: u32 = 1760;
/// ホップは `sample_rate / HOPS_PER_SECOND` (約 5 ms)。
const HOPS_PER_SECOND: u32 = 200;
/// 解析のフレームを区切る数。 区切りの前ごとにキャンセルを確かめ、後ごとに進捗を報告する。
const CHUNK_FRAMES: usize = 256;
/// 進捗のうち、候補の計算が占める割合 (0.0〜0.9)。 残り (0.9〜1.0) はビタビが使う。
const CANDIDATE_PROGRESS_SHARE: f64 = 0.9;
/// フレームのエネルギー `Σ x²` がこの値以下なら無音として、候補を作らない。
const SILENCE_ENERGY: f64 = 1e-12;
/// 切り出し位置を決める基準の周期 (秒)。 100 Hz の周期と 1760 Hz (`MAX_FREQUENCY`) の周期の平均 (約 5.28 ms)。
/// 残るずれが 100 Hz で約 −2.36 ms、1760 Hz で約 +2.36 ms になるように選んだ (`window_lead`)。
const WINDOW_REFERENCE_PERIOD_SECONDS: f64 = (1.0 / 100.0 + 1.0 / MAX_FREQUENCY as f64) / 2.0;

/// フレームの間隔 (元音源のサンプル数。 `max(1, sample_rate / 200)`)。
fn hop_of(sample_rate: u32) -> usize {
    ((sample_rate / HOPS_PER_SECOND) as usize).max(1)
}

/// 解析のフレームの時刻から、切り出す区間の始まりまでのサンプル数。 `tau_max` サンプルと基準の周期
/// (`WINDOW_REFERENCE_PERIOD_SECONDS`) の平均を、最も近いサンプルに丸める (ちょうど中間のときは大きいほう)。
///
/// 周期 T の音に残るずれは (基準の周期 − T) ÷ 2 で、100 Hz で約 −2.36 ms、1760 Hz で約 +2.36 ms になる。
/// 最も近いサンプルに丸めるのは、8000 Hz では 1 サンプルが 0.125 ms で、1760 Hz のずれの上限 2.5 ms までの
/// 余裕が約 0.14 ms しかなく、切り捨てや切り上げではその大半を使い切るため。
fn window_lead(sample_rate: u32, tau_max: usize) -> usize {
    let reference = f64::from(sample_rate) * WINDOW_REFERENCE_PERIOD_SECONDS;
    ((tau_max as f64 + reference) / 2.0).round() as usize
}

/// pYIN の 1 フレームぶんの解析器。 フレームの切り出し、無音の扱い、差分関数、F0 の候補までを行う。
///
/// フレームの候補は、そのフレームの値だけで決まる (フレームの間で状態を持たない)。
/// 作業用のバッファは自分で持つので、並列の計算ではスレッドごとに 1 つ作って使い回す。
pub(crate) struct PyinFrameAnalyzer {
    sample_rate: u32,
    hop: usize,
    tau_min: usize,
    tau_max: usize,
    /// フレームの時刻から、切り出す区間の始まりまでのサンプル数 (`window_lead`)。
    lead: usize,
    yin: YinDifference,
    frame: Vec<f32>,
    difference: Vec<f64>,
    normalized: Vec<f64>,
}

impl PyinFrameAnalyzer {
    /// `sample_rate` (8000 Hz 以上 384000 Hz 以下) 用の解析器を作る。
    ///
    /// 最大の遅れ `tau_max = ceil(sample_rate / 55)`、最小の遅れ `tau_min = max(2, floor(sample_rate / 1760))`、
    /// 差分関数の積分の長さ `W = tau_max`、フレームの長さ `W + tau_max + 1`。
    ///
    /// # Panics
    ///
    /// `sample_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき。
    pub(crate) fn new(sample_rate: u32) -> PyinFrameAnalyzer {
        assert!(
            (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate),
            "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
        );
        let tau_max = sample_rate.div_ceil(MIN_FREQUENCY) as usize;
        let tau_min = ((sample_rate / MAX_FREQUENCY) as usize).max(2);
        let yin = YinDifference::new(tau_max, tau_max);
        PyinFrameAnalyzer {
            sample_rate,
            hop: hop_of(sample_rate),
            tau_min,
            tau_max,
            lead: window_lead(sample_rate, tau_max),
            frame: vec![0.0; yin.frame_len()],
            difference: vec![0.0; tau_max + 1],
            normalized: vec![0.0; tau_max + 1],
            yin,
        }
    }

    /// i 番目 (`frame`) の解析のフレームの F0 の候補を、遅れの小さい順に返す。 無音なら空。
    ///
    /// フレームは元音源のサンプル `frame × hop − lead` から始まるフレームの長さの区間で、音源の外は 0 で埋める。
    /// lead は、最大の遅れ `tau_max` と基準の周期 (100 Hz の周期と 1760 Hz の周期の平均) の平均 (`window_lead`)。
    /// 周期 T の候補が使うのは区間の始まりから W + T サンプルなので、T が基準の周期のとき、その中心が元音源時刻
    /// `frame × hop` に来る。 残るずれ (推定が真値より遅れる向きを正とする) は (基準の周期 − T) ÷ 2 になる。
    /// 120 Hz より低い音のずれは、`Pyin` の `estimate` がビタビの後に補正する (`low_pitch`)。
    /// 有限でないサンプルは 0 として扱う。
    pub(crate) fn analyze(&mut self, pcm: &[f32], frame: usize) -> Vec<Candidate> {
        let frame_len = self.frame.len();
        let start = (frame as i64) * (self.hop as i64) - self.lead as i64;
        self.frame.fill(0.0);
        let source_start = start.max(0) as usize;
        let source_end = (start + frame_len as i64).clamp(0, pcm.len() as i64) as usize;
        if source_start < source_end {
            let offset = (source_start as i64 - start) as usize;
            let target = &mut self.frame[offset..offset + (source_end - source_start)];
            for (slot, &sample) in target.iter_mut().zip(&pcm[source_start..source_end]) {
                *slot = if sample.is_finite() { sample } else { 0.0 };
            }
        }

        let energy: f64 = self
            .frame
            .iter()
            .map(|&sample| f64::from(sample) * f64::from(sample))
            .sum();
        if energy <= SILENCE_ENERGY {
            return Vec::new();
        }

        self.yin.compute(&self.frame, &mut self.difference);
        cumulative_mean_normalized(&self.difference, &mut self.normalized);
        frame_candidates(
            &self.normalized,
            &self.difference,
            self.tau_min,
            self.tau_max,
            self.sample_rate,
        )
    }
}

/// pYIN による F0 推定器。
///
/// フレームごとの F0 の候補 (確率つき) を並列に計算し、HMM とビタビで有声・無声と音高の経路を決める。
/// 並列の計算は呼び出し側の rayon のスレッドプールの中で動く (この型はスレッドプールを作らない)。
#[derive(Debug, Clone, Copy, Default)]
pub struct Pyin;

impl Pyin {
    /// 推定器を作る。
    pub fn new() -> Pyin {
        Pyin
    }
}

impl F0Estimator for Pyin {
    /// pYIN で F0 を推定する。
    ///
    /// フレームの間隔 (ホップ) は `max(1, sample_rate / 200)` (約 5 ms)。 フレームの数は PCM が空なら 0、
    /// そうでなければ `ceil(pcm.len() / hop)`。 解析のフレームは 256 個ずつの区間に分け、区間の前ごとに
    /// キャンセルを確かめ、区間の後ごとに進捗を報告する (候補の計算が 0.0〜0.9、ビタビが 0.9〜1.0)。
    /// 1 つのフレームの計算は 1 つのスレッドの中で閉じ、結果は順番を保って集めるので、
    /// スレッドの数によらずビット単位で同じ結果になる。
    ///
    /// ビタビで有声・無声と音高の経路を決めた後に、120 Hz より低いフレームの F0 を、フレームの時刻より
    /// (T − 1/120 秒) ÷ 2 だけ前の時刻の、補正前の F0 の直線補間に置き換える (T はそのフレームの周期)。
    /// 補間に使うフレームから今のフレームまでに無声のフレームがあるときと、読む時刻が最初のフレームより
    /// 前のときは、元の値を使う。 有声・無声の判定と有声確率は変えない。
    ///
    /// # Panics
    ///
    /// `sample_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき。
    fn estimate(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track> {
        assert!(
            (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate),
            "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
        );
        let hop = hop_of(sample_rate);
        let hop_frames = FrameCount(hop as u64);
        progress.report(0.0);
        if pcm.is_empty() {
            progress.report(1.0);
            return Some(F0Track::new(hop_frames, Vec::new()));
        }

        let frame_count = pcm.len().div_ceil(hop);
        let mut candidates: Vec<Vec<Candidate>> = Vec::with_capacity(frame_count);
        for start in (0..frame_count).step_by(CHUNK_FRAMES) {
            if progress.is_cancelled() {
                return None;
            }
            let end = (start + CHUNK_FRAMES).min(frame_count);
            // 解析器 (FFT の作業領域) は、並列の計算の単位ごとに 1 つ。 フレームの候補はほかのフレームに依存しない
            let chunk: Vec<Vec<Candidate>> = (start..end)
                .into_par_iter()
                .map_init(
                    || PyinFrameAnalyzer::new(sample_rate),
                    |analyzer, frame| analyzer.analyze(pcm, frame),
                )
                .collect();
            candidates.extend(chunk);
            progress.report(CANDIDATE_PROGRESS_SHARE * (end as f64 / frame_count as f64));
        }

        let path = viterbi::decode(&candidates, progress)?;
        let frames: Vec<F0Frame> = candidates
            .iter()
            .zip(&path)
            .map(|(frame_candidates, bin)| output_frame(frame_candidates, *bin))
            .collect();
        let frames = low_pitch::correct_low_pitch_timing(&frames, sample_rate, hop);
        progress.report(1.0);
        Some(F0Track::new(hop_frames, frames))
    }
}

/// 経路が有声のビン `bin` にいるフレームの出力。 F0 は、候補のうち音高がビンの中心に最も近いもの。
/// 有声確率は候補の確率の和を 0.0〜1.0 に収めた値 (無声のフレームも持つ)。
fn output_frame(candidates: &[Candidate], bin: Option<usize>) -> F0Frame {
    let voiced_probability = candidates
        .iter()
        .map(|candidate| candidate.probability)
        .sum::<f64>()
        .clamp(0.0, 1.0);
    let f0 = bin.and_then(|bin| {
        let center = viterbi::bin_center(bin);
        let mut nearest: Option<&Candidate> = None;
        for candidate in candidates {
            let closer = nearest
                .is_none_or(|best| (candidate.cents - center).abs() < (best.cents - center).abs());
            if closer {
                nearest = Some(candidate);
            }
        }
        nearest.map(|candidate| Cents(candidate.cents))
    });
    F0Frame {
        f0,
        voiced_probability,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hop_is_five_milliseconds_rounded_down() {
        for (sample_rate, want) in [(8000, 40), (44100, 220), (48000, 240), (384000, 1920)] {
            assert_eq!(hop_of(sample_rate), want);
        }
    }

    #[test]
    fn window_lead_is_half_of_the_longest_and_reference_periods_to_the_nearest_sample() {
        // 基準の周期は (1/100 + 1/1760) / 2 秒。 丸める前は 94.14、517.51、563.32、4505.55
        for (sample_rate, tau_max, want) in [
            (8000, 146, 94),
            (44100, 802, 518),
            (48000, 873, 563),
            (384_000, 6982, 4506),
        ] {
            assert_eq!(window_lead(sample_rate, tau_max), want, "{sample_rate} Hz");
        }
    }

    #[test]
    fn zero_frame_has_no_candidates() {
        let pcm = vec![0.0_f32; 44100];
        let mut analyzer = PyinFrameAnalyzer::new(44100);
        for frame in [0, 100, 199] {
            assert!(analyzer.analyze(&pcm, frame).is_empty(), "frame {frame}");
        }
    }

    #[test]
    fn sine_frame_has_a_candidate_near_its_pitch() {
        // 440 Hz = 6900 セント
        let pcm = vox_testkit::sine(44100, 440.0, 0.5, 44100);
        let mut analyzer = PyinFrameAnalyzer::new(44100);
        let candidates = analyzer.analyze(&pcm, 100);
        assert!(!candidates.is_empty(), "a sine has candidates");
        let best = candidates
            .iter()
            .max_by(|a, b| a.probability.total_cmp(&b.probability))
            .unwrap();
        assert!((best.cents - 6900.0).abs() <= 5.0, "{}", best.cents);
        let total: f64 = candidates.iter().map(|c| c.probability).sum();
        assert!(total > 0.0 && total <= 1.0, "{total}");
    }

    /// 全体が 0 で、1 サンプルだけ `value` を持つ 44100 サンプルの PCM。
    fn single_impulse(position: usize, value: f32) -> Vec<f32> {
        let mut pcm = vec![0.0_f32; 44100];
        pcm[position] = value;
        pcm
    }

    #[test]
    fn frame_starts_the_lead_before_the_hop_position_and_keeps_its_length() {
        // 1 サンプルだけの音で、フレーム 100 の区間の両端の内と外を確かめる。
        // 44100 Hz: フレームの時刻は 100 × 220 = 22000、長さは 1605。 区間は 22000 − 518 = 21482 以上
        // 21482 + 1605 = 23087 未満。 48000 Hz: フレームの時刻は 100 × 240 = 24000、長さは 1747。 区間は
        // 24000 − 563 = 23437 以上 23437 + 1747 = 25184 未満
        for (sample_rate, edges) in [
            (
                44100,
                [(21481, false), (21482, true), (23086, true), (23087, false)],
            ),
            (
                48000,
                [(23436, false), (23437, true), (25183, true), (25184, false)],
            ),
        ] {
            let mut analyzer = PyinFrameAnalyzer::new(sample_rate);
            for (position, inside) in edges {
                let candidates = analyzer.analyze(&single_impulse(position, 0.5), 100);
                assert_eq!(
                    !candidates.is_empty(),
                    inside,
                    "{sample_rate} Hz position {position}"
                );
            }
        }
    }

    #[test]
    fn silence_threshold_is_energy_of_1e_minus_12() {
        // 1 サンプルの音のエネルギーは value²。 2^-20 の 2 乗 (約 9.09e-13) は 1e-12 以下で無音、
        // 1.1e-6 の 2 乗 (約 1.21e-12) は 1e-12 を超えるので無音ではない
        let mut analyzer = PyinFrameAnalyzer::new(44100);
        assert!(
            analyzer
                .analyze(&single_impulse(22000, 9.536_743e-7), 100)
                .is_empty()
        );
        assert!(
            !analyzer
                .analyze(&single_impulse(22000, 1.1e-6), 100)
                .is_empty()
        );
    }

    #[test]
    fn frames_before_the_start_and_past_the_end_are_padded_with_zeros() {
        let pcm = vox_testkit::sine(44100, 440.0, 0.5, 4410);
        let mut analyzer = PyinFrameAnalyzer::new(44100);
        // フレーム 0 は始めの 518 サンプルが音源の外 (0 で埋める)。 残りに音があるので候補がある
        assert!(!analyzer.analyze(&pcm, 0).is_empty());
        // 最後のフレーム (4410 / 220 を切り上げた 21 個の 20 番目。 20 × 220 − 518 = 3882 から) は、4410 から後が音源の外
        assert!(!analyzer.analyze(&pcm, 20).is_empty());
        // フレームの区間が音源の外にだけある (フレームの始まりが 4410 以上) と無音
        assert!(analyzer.analyze(&pcm, 30).is_empty());
        assert!(analyzer.analyze(&[], 0).is_empty());
    }

    #[test]
    fn non_finite_samples_are_treated_as_silence() {
        let mut pcm = vec![0.0_f32; 44100];
        pcm[22000] = f32::NAN;
        pcm[22001] = f32::INFINITY;
        pcm[22002] = f32::NEG_INFINITY;
        let mut analyzer = PyinFrameAnalyzer::new(44100);
        assert!(analyzer.analyze(&pcm, 100).is_empty());
    }

    #[test]
    fn candidates_do_not_depend_on_earlier_frames() {
        // 並列の計算の結果をスレッドの数によらず同じにするため、フレームの候補はそのフレームの値だけで決まる
        let pcm = vox_testkit::sine(44100, 330.0, 0.5, 44100);
        let mut fresh = PyinFrameAnalyzer::new(44100);
        let want = fresh.analyze(&pcm, 100);
        let mut used = PyinFrameAnalyzer::new(44100);
        let _ = used.analyze(&pcm, 30);
        let _ = used.analyze(&vox_testkit::sine(44100, 1000.0, 0.9, 44100), 100);
        let _ = used.analyze(&[], 5);
        assert_eq!(used.analyze(&pcm, 100), want);
    }

    #[test]
    fn analyzer_can_move_to_another_thread() {
        fn assert_send<T: Send>() {}
        assert_send::<PyinFrameAnalyzer>();
    }

    #[test]
    fn candidates_are_valid_at_both_ends_of_the_sample_rate_range() {
        for (sample_rate, frequency) in [(8000, 220.0), (384000, 440.0)] {
            let pcm = vox_testkit::sine(sample_rate, frequency, 0.5, sample_rate as usize / 2);
            let mut analyzer = PyinFrameAnalyzer::new(sample_rate);
            let candidates = analyzer.analyze(&pcm, 50);
            assert!(!candidates.is_empty(), "sample rate {sample_rate}");
            let total: f64 = candidates.iter().map(|c| c.probability).sum();
            assert!(total > 0.0 && total <= 1.0 + 1e-12, "{total}");
            for candidate in &candidates {
                assert!(candidate.cents.is_finite() && candidate.probability >= 0.0);
            }
        }
    }

    #[test]
    #[should_panic(expected = "sample_rate")]
    fn new_rejects_a_sample_rate_below_the_supported_range() {
        let _ = PyinFrameAnalyzer::new(7999);
    }

    #[test]
    #[should_panic(expected = "sample_rate")]
    fn new_rejects_a_sample_rate_above_the_supported_range() {
        let _ = PyinFrameAnalyzer::new(384001);
    }
}
