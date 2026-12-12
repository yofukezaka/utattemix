//! ピッチマーク (声の 1 周期ごとの基準点) を求める `estimate_pitch_marks`。
//!
//! 特徴は波形の正の極大 (最大値のサンプル。 低域通過はかけない)。 有声の区間ごとに、区間の始まりから
//! 1 周期の範囲の最大値の位置を最初のマークにし、以後は直前のマークから 1 周期先を中心とする
//! ±1/4 周期の範囲の最大値の位置を次のマークにする。

use vox_model::{AnalysisFrames, FrameClass, SourceFrame};

use crate::AnalysisProgress;

/// ピッチマークの求め方の版。 求め方の結果が変わる変更をするたびに 1 増やす。
pub const PITCH_MARK_METHOD_VERSION: u32 = 1;

/// 有声の区間。 フレームの番号 `first` 以上 `last` 以下 (両端を含む)。
#[derive(Debug, Clone, Copy)]
struct Run {
    first: usize,
    last: usize,
}

/// モノラルの PCM (32-bit float) と解析のフレームの値から、ピッチマークを求める。
///
/// ピッチマークは、連続した有声のフレーム (`FrameClass::Voiced`) の区間 (有声の区間) ごとに、その区間の F0
/// から決まる周期ごとに 1 つ置く。 各マークは周期の中の同じ特徴 (波形の正の極大) の位置に置く。
/// 有声の区間 `i..=j` のマークは、元音源時刻 `i × hop` 以上、`(j + 1) × hop` 未満 (PCM の長さ未満) にだけ置く。
/// 結果は元音源時刻の順に狭義に増え、PCM のフレーム数より小さい。
///
/// 探し方: 区間の始まり `a = i × hop` から 1 周期 `T(a)` の範囲の最大値の位置を最初のマークにする。
/// 以後は直前のマーク `p` から、予測 `p + T(p)` を中心とする ±`T(p)/4` の範囲 (`p` より後ろ、区間の終わりより
/// 前に切る) の最大値の位置を次のマークにする。 同じ値は先頭を採る。 予測が区間の終わり以降
/// なら区間を終える。 `T(x)` は `x / hop` 番目のフレームの F0 の周期 (サンプル数) を 1 以上 PCM の長さ以下に収めた値。
///
/// 有声の区間は順に (並列にせず) 処理するので、同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。
/// 進捗は処理したサンプル数の割合 (0.0 以上 1.0 以下、減らない) を `progress` に報告し、有声の区間ごとにキャンセルを
/// 確かめる。 キャンセルが要求されていたら `None` を返す (部分的な結果は返さない)。
///
/// `pcm` はモノラル。 `sample_rate` は `pcm` のサンプルレートで、`frames.sample_rate()` と等しいこと (周期を求める
/// ために使う。 等しくなければ、デバッグビルドでは panic する)。
pub fn estimate_pitch_marks(
    pcm: &[f32],
    sample_rate: u32,
    frames: &AnalysisFrames,
    progress: &dyn AnalysisProgress,
) -> Option<Vec<SourceFrame>> {
    debug_assert_eq!(sample_rate, frames.sample_rate());
    progress.report(0.0);
    if progress.is_cancelled() {
        return None;
    }
    let hop = frames.hop() as usize;
    let runs = voiced_runs(frames, hop, pcm.len());
    let total: usize = runs
        .iter()
        .map(|run| run_end(run, hop, pcm.len()) - run.first * hop)
        .sum();
    let mut processed = 0_usize;
    let mut marks: Vec<SourceFrame> = Vec::new();
    for run in &runs {
        if progress.is_cancelled() {
            return None;
        }
        let start = run.first * hop;
        let end = run_end(run, hop, pcm.len());
        mark_run(pcm, sample_rate, frames, hop, run, &mut marks);
        processed += end - start;
        progress.report(processed as f64 / total as f64);
    }
    if progress.is_cancelled() {
        return None;
    }
    progress.report(1.0);
    Some(marks)
}

/// 有声の区間の終わり (含まない)。 `(last + 1) × hop` と PCM のフレーム数の小さいほう。
fn run_end(run: &Run, hop: usize, pcm_len: usize) -> usize {
    ((run.last + 1) * hop).min(pcm_len)
}

/// 連続した有声のフレームの区間。 始まりが PCM の外 (`first × hop >= pcm_len`) の区間は含めない。
fn voiced_runs(frames: &AnalysisFrames, hop: usize, pcm_len: usize) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut current: Option<Run> = None;
    for (frame, class) in frames.class().iter().enumerate() {
        if *class == FrameClass::Voiced {
            match current.as_mut() {
                Some(run) => run.last = frame,
                None => {
                    current = Some(Run {
                        first: frame,
                        last: frame,
                    })
                }
            }
        } else if let Some(run) = current.take() {
            runs.push(run);
        }
    }
    runs.extend(current);
    runs.retain(|run| run.first * hop < pcm_len);
    runs
}

/// フレームの F0 (セントの絶対値) の周期 (サンプル数。 四捨五入、最小 1、`max` 以下)。
fn period_of(cents: f64, sample_rate: u32, max: usize) -> usize {
    let frequency = 440.0 * 2f64.powf((cents - 6900.0) / 1200.0);
    let period = (f64::from(sample_rate) / frequency).round();
    // 有限でない値 (周波数が 0 や無限大) は、最小か最大に収める。
    if period.is_nan() || period < 1.0 {
        1
    } else if period >= max as f64 {
        max.max(1)
    } else {
        period as usize
    }
}

/// `pcm[start..=end]` (`start <= end`) の最大値の位置。 同じ値は先頭を採る。 有限でないサンプルは最小として扱う。
fn argmax(pcm: &[f32], start: usize, end: usize) -> usize {
    let value = |index: usize| {
        let sample = pcm[index];
        if sample.is_finite() {
            sample
        } else {
            f32::NEG_INFINITY
        }
    };
    let mut best = start;
    for index in start + 1..=end {
        if value(index) > value(best) {
            best = index;
        }
    }
    best
}

/// 有声の区間 1 つのマークを `marks` に足す。
fn mark_run(
    pcm: &[f32],
    sample_rate: u32,
    frames: &AnalysisFrames,
    hop: usize,
    run: &Run,
    marks: &mut Vec<SourceFrame>,
) {
    let start = run.first * hop;
    let end = run_end(run, hop, pcm.len());
    let periods: Vec<usize> = frames.f0()[run.first..=run.last]
        .iter()
        .map(|f0| f0.map_or(1, |cents| period_of(cents.0, sample_rate, pcm.len())))
        .collect();
    let period_at = |position: usize| periods[position / hop - run.first];

    let mut mark = argmax(pcm, start, (start + period_at(start)).min(end) - 1);
    marks.push(SourceFrame(mark as u64));
    loop {
        let period = period_at(mark);
        let predicted = mark + period;
        if predicted >= end {
            break;
        }
        // `low` は直前のマークより後ろ (`period / 4` は `period` 未満)。
        let low = predicted - period / 4;
        let high = (predicted + period / 4).min(end - 1);
        // `predicted < end` なので `low <= predicted <= high`。 範囲は空にならない。
        debug_assert!(low <= high);
        mark = argmax(pcm, low, high);
        marks.push(SourceFrame(mark as u64));
    }
}
