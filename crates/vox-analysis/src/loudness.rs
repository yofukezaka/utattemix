//! 解析のフレームごとの音量 (dBFS) と、フレームの区別 (`FrameClass`)。

use rayon::prelude::*;
use vox_model::FrameClass;

/// 音量の下限 (dBFS)。 RMS が 0 のフレームも、これより小さい値もこの値にする。
pub(crate) const LOUDNESS_FLOOR_DB: f64 = -120.0;

/// 無音の閾値 (dBFS)。 これ未満で有声でないフレームを無音とする。
pub(crate) const SILENCE_THRESHOLD_DB: f32 = -50.0;

/// 音量を求める窓の長さ (ホップの何倍か)。 フレーム i の窓は `[i × hop − 2 × hop, i × hop + 2 × hop)`。
const WINDOW_HOPS: usize = 4;

/// 音量の計算を区切るフレームの数。 区切りごとにキャンセルを確かめる。
const CHUNK_FRAMES: usize = 4096;

/// 解析のフレーム `frame_count` 個の音量 (dBFS) を求める。
///
/// フレーム i の音量は、区間 `[i × hop − 2 × hop, i × hop + 2 × hop)` (PCM の外は 0) の RMS の dBFS
/// (`20 log10(RMS)`。 振幅 1.0 の直流が 0 dBFS)。 RMS は区間の長さ `4 × hop` で割る (外の 0 も数える)。
/// RMS が 0 のときと、`LOUDNESS_FLOOR_DB` より小さいときは `LOUDNESS_FLOOR_DB` にする。
/// 有限でないサンプルは 0 として扱う。 返す値はすべて有限。
///
/// 計算は PCM をホップごとのブロックに分け、ブロックごとの二乗和 (f64。 並列の写像で、1 つのブロックの和は
/// 先頭から順に足す) を求め、窓の 4 ブロックの和を固定の順で足す。 スレッドの数で結果は変わらない。
///
/// `stop` は 4096 フレーム分のブロックの区切りごとに、その前に、ここまでに済んだ割合 (0.0 以上 1.0 未満) を
/// 渡して呼ぶ。 `true` を返すと、計算をやめて `None` を返す。
///
/// # Panics
///
/// `hop` が 0 のとき。
pub(crate) fn frame_loudness_db(
    pcm: &[f32],
    hop: usize,
    frame_count: usize,
    stop: &mut dyn FnMut(f64) -> bool,
) -> Option<Vec<f32>> {
    assert!(hop >= 1, "hop は 1 以上にしてください");
    // フレーム i の窓は、ブロック i - 2 .. i + 2 (ブロックは [b × hop, (b + 1) × hop))。 窓に入りうる最後の
    // ブロックはフレーム `frame_count - 1` の `frame_count` 番目。 PCM の外のブロックは 0 なので持たない。
    let block_count = (frame_count + 1).min(pcm.len().div_ceil(hop));
    let mut energies = vec![0.0_f64; block_count];
    for start in (0..block_count).step_by(CHUNK_FRAMES) {
        if stop(start as f64 / block_count as f64) {
            return None;
        }
        let end = (start + CHUNK_FRAMES).min(block_count);
        energies[start..end]
            .par_iter_mut()
            .enumerate()
            .for_each(|(offset, energy)| *energy = block_energy(pcm, hop, start + offset));
    }
    let window_len = (WINDOW_HOPS * hop) as f64;
    let loudness = (0..frame_count)
        .map(|frame| {
            let last = (frame + WINDOW_HOPS / 2).min(block_count);
            let first = frame.saturating_sub(WINDOW_HOPS / 2).min(last);
            let energy: f64 = energies[first..last].iter().sum();
            to_db(energy / window_len)
        })
        .collect();
    Some(loudness)
}

/// ブロック `block` ([block × hop, (block + 1) × hop)) のサンプルの二乗和。 有限でないサンプルは 0。
fn block_energy(pcm: &[f32], hop: usize, block: usize) -> f64 {
    let start = (block * hop).min(pcm.len());
    let end = ((block + 1) * hop).min(pcm.len());
    let mut sum = 0.0_f64;
    for sample in &pcm[start..end] {
        if sample.is_finite() {
            let value = f64::from(*sample);
            sum += value * value;
        }
    }
    sum
}

/// 平均の二乗 (パワー) の dBFS。 0 と下限より小さい値は下限。
fn to_db(mean_square: f64) -> f32 {
    if mean_square <= 0.0 {
        return LOUDNESS_FLOOR_DB as f32;
    }
    (10.0 * mean_square.log10()).max(LOUDNESS_FLOOR_DB) as f32
}

/// フレームの区別。 有声 (F0 を持つ) なら `Voiced`、そうでなく音量が `SILENCE_THRESHOLD_DB` 未満なら
/// `Silence`、それ以外は `Unvoiced`。
pub(crate) fn classify(voiced: bool, loudness_db: f32) -> FrameClass {
    if voiced {
        FrameClass::Voiced
    } else if loudness_db < SILENCE_THRESHOLD_DB {
        FrameClass::Silence
    } else {
        FrameClass::Unvoiced
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudness(pcm: &[f32], hop: usize, frame_count: usize) -> Vec<f32> {
        let result = frame_loudness_db(pcm, hop, frame_count, &mut |_| false);
        assert!(result.is_some(), "止めなければ結果を返す");
        result.expect("結果を返す")
    }

    fn assert_close(actual: f32, expected: f32, what: &str) {
        assert!(
            (actual - expected).abs() <= 1e-4,
            "{what}: {actual} != {expected}"
        );
    }

    #[test]
    fn full_scale_dc_is_0_dbfs_and_the_window_outside_the_pcm_counts_as_zero() {
        // hop 10、PCM は振幅 1.0 の直流が 100 サンプル。 窓は 40 サンプルで、外は 0。
        let result = loudness(&[1.0; 100], 10, 10);
        assert_eq!(result.len(), 10);
        // 窓 [20, 60) は全部中。
        assert_close(result[4], 0.0, "frame 4");
        // 窓 [-20, 20) は半分が外: 20 log10(sqrt(0.5))。
        assert_close(result[0], -3.0103, "frame 0");
        // 窓 [70, 110) は 30 サンプルが中: 20 log10(sqrt(0.75))。
        assert_close(result[9], -1.2494, "frame 9");
    }

    #[test]
    fn frames_beyond_the_pcm_are_computed_from_the_window_overlap() {
        let result = loudness(&[1.0; 100], 10, 14);
        assert_eq!(result.len(), 14);
        // 窓 [90, 130) は 10 サンプルが中: 20 log10(sqrt(0.25))。
        assert_close(result[11], -6.0206, "frame 11");
        // 窓 [100, 140) は PCM の外: 下限。
        assert_eq!(result[12], -120.0);
        assert_eq!(result[13], -120.0);
    }

    #[test]
    fn digital_silence_and_values_below_the_floor_are_the_floor() {
        assert_eq!(loudness(&[0.0; 40], 10, 4), vec![-120.0; 4]);
        // 振幅 1e-7 は -140 dBFS。 下限に丸める。
        assert_eq!(loudness(&[1e-7; 100], 10, 10)[4], -120.0);
        // 振幅 1e-5 は -100 dBFS で、下限より大きいのでそのまま。
        assert_close(loudness(&[1e-5; 100], 10, 10)[4], -100.0, "1e-5");
        // PCM が空でも、フレームの数だけ下限を返す。
        assert_eq!(loudness(&[], 10, 3), vec![-120.0; 3]);
        assert!(loudness(&[1.0; 10], 10, 0).is_empty());
    }

    #[test]
    fn non_finite_samples_count_as_zero() {
        let mut pcm = vec![1.0_f32; 100];
        pcm[40] = f32::NAN;
        pcm[41] = f32::INFINITY;
        pcm[42] = f32::NEG_INFINITY;
        let result = loudness(&pcm, 10, 10);
        // 窓 [20, 60) は 40 サンプル中 3 つが 0: 10 log10(37 / 40)。
        assert_close(result[4], -0.3386, "frame 4");
        assert!(result.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn stop_is_asked_before_every_4096_frames_with_the_fraction_done() {
        let pcm = vec![0.5_f32; 10000];
        let mut asked = Vec::new();
        let result = frame_loudness_db(&pcm, 1, 10000, &mut |done| {
            asked.push(done);
            false
        });
        assert_eq!(result.map(|values| values.len()), Some(10000));
        assert_eq!(asked, vec![0.0, 0.4096, 0.8192]);

        let mut calls = 0;
        let stopped = frame_loudness_db(&pcm, 1, 10000, &mut |_| {
            calls += 1;
            calls == 2
        });
        assert_eq!(stopped, None);
        assert_eq!(calls, 2);
    }

    #[test]
    fn classification_splits_at_minus_50_dbfs() {
        assert_eq!(classify(true, -120.0), FrameClass::Voiced);
        assert_eq!(classify(true, 0.0), FrameClass::Voiced);
        assert_eq!(classify(false, -50.0), FrameClass::Unvoiced);
        assert_eq!(classify(false, -49.9), FrameClass::Unvoiced);
        assert_eq!(classify(false, 0.0), FrameClass::Unvoiced);
        assert_eq!(classify(false, -50.001), FrameClass::Silence);
        assert_eq!(classify(false, -120.0), FrameClass::Silence);
    }
}
