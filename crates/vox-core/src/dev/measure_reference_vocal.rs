//! 手元の曲でお手本の解析を測るコマンド `measure_reference_vocal` の本体 (f227)。
//! `examples/measure_reference_vocal.rs` は `run` を呼ぶだけである。
//!
//! 分離する前のきれいな声をモノラルにして今の解析にかけたものを正解とし、分離した声の、今の解析とお手本の解析を、
//! 音符の数と F 値で比べる。 あわせて、中央を残す処理をかけたかどうかを出す。 合否は、2 つの声の頭を 0〜4 ms
//! 切り落として測った 5 回で決める (f227 の `### 合否`)。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない。

use std::io::Write;
use std::path::Path;

use vox_analysis::{
    AnalyzedNote, CenterFocus, Pyin, ReferenceSettings, analyze_reference_vocal_with, analyze_vocal,
};
use vox_io::AudioFormat;

use super::measure_analysis::{load_interleaved, unfinished, write_lines};
use super::shift_vocal::NoProgress;
use super::timing_correction::finite;
use crate::analyze_job::to_mono;

/// 使い方の文。
const USAGE: &str = "使い方: measure_reference_vocal <きれいな声> <分離した声> [オプション]...";

/// 合う組とみなす、開始の差の上限 (ms。 ちょうどを含む)。
const MATCH_START_MS: i128 = 50;
/// 合う組とみなす、中心音高の差の上限 (セント。 ちょうどを含む)。
const MATCH_CENTS: f64 = 50.0;
/// 頭を切り落とす長さ (ms)。 この順に測る。 最初の 0 が、切り落とさない回である。
const CUT_MS: [u64; 5] = [0, 1, 2, 3, 4];
/// F 値の差の平均の下限 (ちょうどを含む)。
const MIN_MEAN_F_DIFFERENCE: f64 = -0.01;
/// F 値の差の平均を下限と比べるときの、丸めの分の余裕。
const MEAN_ROUNDING: f64 = 1e-12;
/// 音符の列と、その時刻を数えるサンプルレート。
#[derive(Debug, Clone, Copy)]
struct Voice<'a> {
    notes: &'a [AnalyzedNote],
    sample_rate: u32,
}

/// 音符の数と、正解と合った組の数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Score {
    notes: usize,
    matched: usize,
}

/// 合否。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Met,
    NotMet,
    Unknown,
}

impl Verdict {
    fn of(met: bool) -> Self {
        if met { Self::Met } else { Self::NotMet }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Met => "満たす",
            Self::NotMet => "満たさない",
            Self::Unknown => "判定できない",
        }
    }
}

/// 読んだ音声。 インターリーブの PCM と形式。
#[derive(Debug, Clone, Copy)]
struct Input<'a> {
    samples: &'a [f32],
    format: AudioFormat,
}

impl Input<'_> {
    /// 頭の `ms` ミリ秒を切り落とした残り。 フレーム数は四捨五入する。 切り落とす長さより短ければ空。
    fn without_head(self, ms: u64) -> Self {
        let frames = (ms * u64::from(self.format.sample_rate) + 500) / 1000;
        let skip = frames as usize * usize::from(self.format.channels);
        Input {
            samples: self.samples.get(skip..).unwrap_or_default(),
            ..self
        }
    }
}

/// 1 回分の解析の結果。 時刻は、切り落とした後の先頭からのフレーム番号。
struct Analyses {
    /// きれいな声をモノラルにして、今の解析にかけた音符。 これが正解。
    truth: Vec<AnalyzedNote>,
    /// 分離した声の、今の解析の音符。
    current: Vec<AnalyzedNote>,
    /// 分離した声の、お手本の解析の音符。
    reference: Vec<AnalyzedNote>,
    /// 分離した声に、中央を残す処理をかけたかどうか。
    center: CenterFocus,
}

/// 切り落とす長さ 1 回分の、正解の音符の数と、分離した声の結果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Trial {
    truth: usize,
    current: Score,
    reference: Score,
}

/// 測定の結果。
#[derive(Debug, Clone)]
struct Measurement {
    /// 切り落とす長さごとの結果 (`CUT_MS` の順)。
    trials: Vec<Trial>,
    /// 中央を残す処理 (切り落とさない回)。
    center: CenterFocus,
}

/// 開始が 50 ms 以内で、中心音高が 50 セント以内か。 時刻は整数のまま比べる。
fn matches(truth: &AnalyzedNote, truth_rate: u32, result: &AnalyzedNote, result_rate: u32) -> bool {
    starts_within(
        truth.src.start.0,
        truth_rate,
        result.src.start.0,
        result_rate,
    ) && (truth.center.0 - result.center.0).abs() <= MATCH_CENTS
}

/// 2 つの開始 (それぞれのサンプルレートのフレーム番号) の差が 50 ms 以内か。
fn starts_within(a: u64, a_rate: u32, b: u64, b_rate: u32) -> bool {
    let (a_rate, b_rate) = (i128::from(a_rate), i128::from(b_rate));
    let difference = (i128::from(a) * b_rate - i128::from(b) * a_rate).abs();
    difference * 1000 <= MATCH_START_MS * a_rate * b_rate
}

/// 合う組の、最大の 1 対 1 の対応の数 (増加道で求める)。
fn matched_count(truth: Voice, result: Voice) -> usize {
    let candidates: Vec<Vec<usize>> = result
        .notes
        .iter()
        .map(|note| {
            (0..truth.notes.len())
                .filter(|&index| {
                    matches(
                        &truth.notes[index],
                        truth.sample_rate,
                        note,
                        result.sample_rate,
                    )
                })
                .collect()
        })
        .collect();
    let mut owners = vec![None; truth.notes.len()];
    (0..result.notes.len())
        .filter(|&note| {
            augment(
                note,
                &candidates,
                &mut vec![false; truth.notes.len()],
                &mut owners,
            )
        })
        .count()
}

/// 結果の音符 `note` に正解の音符を割り当てる増加道を探し、あれば対応を組み替える。
fn augment(
    note: usize,
    candidates: &[Vec<usize>],
    visited: &mut [bool],
    owners: &mut [Option<usize>],
) -> bool {
    for &truth in &candidates[note] {
        if std::mem::replace(&mut visited[truth], true) {
            continue;
        }
        if owners[truth].is_none_or(|owner| augment(owner, candidates, visited, owners)) {
            owners[truth] = Some(note);
            return true;
        }
    }
    false
}

/// `result` の音符の数と、`truth` と合った組の数。
fn scored(truth: Voice, result: Voice) -> Score {
    Score {
        notes: result.notes.len(),
        matched: matched_count(truth, result),
    }
}

/// F 値 (2 × 組の数 ÷ 両方の音符の数の和)。 正解と結果の両方が 0 個なら `None`。
fn f_value(truth: usize, score: Score) -> Option<f64> {
    let total = truth + score.notes;
    (total > 0).then(|| 2.0 * score.matched as f64 / total as f64)
}

/// F 値の文。 正解と結果の両方が 0 個なら `—`。
fn f_value_text(truth: usize, score: Score) -> String {
    f_value(truth, score).map_or_else(|| "—".to_string(), |value| format!("{value:.3}"))
}

/// F 値の差 (お手本の解析 − 今の解析)。 どちらかの F 値がなければ `None`。
fn f_difference(trial: &Trial) -> Option<f64> {
    Some(f_value(trial.truth, trial.reference)? - f_value(trial.truth, trial.current)?)
}

/// 符号つきの、小数第 4 位までの文。 `None` は `—`。
fn difference_text(difference: Option<f64>) -> String {
    difference.map_or_else(|| "—".to_string(), |value| format!("{value:+.4}"))
}

/// 5 回のすべてで、お手本の解析の音符の数が正解の 1.2 倍以下か。 正解と結果の両方が 0 個の回があれば、
/// 判定できない。
fn count_verdict(trials: &[Trial]) -> Verdict {
    if trials
        .iter()
        .any(|trial| trial.truth == 0 && trial.reference.notes == 0)
    {
        return Verdict::Unknown;
    }
    Verdict::of(
        trials
            .iter()
            .all(|trial| trial.reference.notes * 10 <= trial.truth * 12),
    )
}

/// 5 回の F 値の差の平均。 差のない回が 1 つでもあれば `None`。
fn mean_f_difference(trials: &[Trial]) -> Option<f64> {
    let sum: Option<f64> = trials.iter().map(f_difference).sum();
    sum.map(|sum| sum / trials.len() as f64)
}

/// F 値の差の平均が下限以上か。
fn f_verdict(mean: Option<f64>) -> Verdict {
    mean.map_or(Verdict::Unknown, |mean| {
        Verdict::of(mean >= MIN_MEAN_F_DIFFERENCE - MEAN_ROUNDING)
    })
}

/// `CUT_MS` の長さを順に、2 つの入力の頭から同じだけ切り落として `analyze` に渡す。
fn for_each_cut<T>(
    clean: Input,
    separated: Input,
    mut analyze: impl FnMut(Input, Input) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    CUT_MS
        .iter()
        .map(|&ms| analyze(clean.without_head(ms), separated.without_head(ms)))
        .collect()
}

/// 音符の数と、正解との比の行。
fn count_line(label: &str, truth: usize, notes: usize) -> String {
    format!(
        "{label}の音符: {notes} 個 (比 {})",
        ratio_text(truth, notes)
    )
}

/// 音符の数と正解との比の文。 正解が 0 個なら `—`。
fn ratio_text(truth: usize, notes: usize) -> String {
    if truth == 0 {
        return "—".to_string();
    }
    format!("{:.3}", notes as f64 / truth as f64)
}

/// 中央を残す処理の行。
fn center_lines(center: CenterFocus) -> [String; 2] {
    let applied = if center.applied {
        "かけた"
    } else {
        "かけない"
    };
    let drop = match center.drop_db {
        None => "—".to_string(),
        Some(drop) if drop.is_infinite() => "無限大".to_string(),
        Some(drop) => format!("{drop:.1} dB"),
    };
    [
        format!("中央を残す処理: {applied}"),
        format!("音量の差: {drop}"),
    ]
}

/// 切り落とす長さごとの結果と、合否の行。
fn trial_lines(trials: &[Trial]) -> Vec<String> {
    let mut lines: Vec<String> = CUT_MS
        .iter()
        .zip(trials)
        .map(|(ms, trial)| {
            format!(
                "頭を {ms} ms 切り落とす: 数の比 {}、F 値の差 {}",
                ratio_text(trial.truth, trial.reference.notes),
                difference_text(f_difference(trial))
            )
        })
        .collect();
    let mean = mean_f_difference(trials);
    lines.push(format!("F 値の差の平均: {}", difference_text(mean)));
    lines.push(format!(
        "音符の数が 5 回とも正解の 1.2 倍以下: {}",
        count_verdict(trials).text()
    ));
    lines.push(format!(
        "F 値の差の平均が {MIN_MEAN_F_DIFFERENCE} 以上: {}",
        f_verdict(mean).text()
    ));
    lines
}

/// 測定の結果の行。 `trials` の最初が、切り落とさない回である。
fn report_lines(measurement: &Measurement) -> Vec<String> {
    let uncut = measurement.trials.first().copied().unwrap_or_default();
    let truth = uncut.truth;
    let mut lines = vec![format!("正解の音符: {truth} 個")];
    for (label, score) in [
        ("今の解析", uncut.current),
        ("お手本の解析", uncut.reference),
    ] {
        lines.push(count_line(label, truth, score.notes));
        lines.push(format!("{label}の F 値: {}", f_value_text(truth, score)));
    }
    lines.extend(center_lines(measurement.center));
    lines.extend(trial_lines(&measurement.trials));
    lines
}

/// オプション (`--max-drop-db 値`) を、製品の値に反映する。
///
/// 前提: `options` は、コマンドの 3 番目以降の引数。
fn parse_settings(options: &[String]) -> Result<ReferenceSettings, String> {
    let fail = |position: usize, reason: &str| format!("{position} 番目の引数: {reason}");
    let mut settings = ReferenceSettings::default();
    let mut seen = false;
    for (position, pair) in (3..).step_by(2).zip(options.chunks(2)) {
        if pair[0] != "--max-drop-db" {
            return Err(fail(position, "オプションの名前ではありません"));
        }
        if std::mem::replace(&mut seen, true) {
            return Err(fail(position, "同じオプションが 2 回指定されています"));
        }
        let value = pair
            .get(1)
            .ok_or_else(|| fail(position, "値がありません"))?;
        settings.max_drop_db = finite(value)
            .filter(|&db| db >= 0.0)
            .ok_or_else(|| fail(position + 1, "0 以上の数を指定してください"))?;
    }
    Ok(settings)
}

/// きれいな声 (モノラルにする) と分離した声を解析する。 空の入力でも、音符が 0 個の結果になる。
fn analyze(
    clean: Input,
    separated: Input,
    settings: &ReferenceSettings,
) -> Result<Analyses, String> {
    let vocal_notes = |input: Input| {
        let mono = to_mono(input.samples, input.format.channels);
        analyze_vocal(&mono, input.format.sample_rate, &Pyin::new(), &NoProgress)
            .map(|output| output.notes)
            .ok_or_else(unfinished)
    };
    let truth = vocal_notes(clean)?;
    let current = vocal_notes(separated)?;
    let reference = analyze_reference_vocal_with(
        separated.samples,
        separated.format.channels,
        separated.format.sample_rate,
        &Pyin::new(),
        settings,
        &NoProgress,
    )
    .ok_or_else(unfinished)?;
    Ok(Analyses {
        truth,
        current,
        reference: reference.output.notes,
        center: reference.center,
    })
}

/// きれいな声と分離した声を、頭を切り落とす長さごとに解析して、比べる。
fn measure(
    clean: Input,
    separated: Input,
    settings: &ReferenceSettings,
) -> Result<Measurement, String> {
    // 解析の中が並列なので、回は重ねずに順に測る
    let analyses = for_each_cut(clean, separated, |clean, separated| {
        analyze(clean, separated, settings)
    })?;
    let voice = |notes, sample_rate| Voice { notes, sample_rate };
    let rate = separated.format.sample_rate;
    let trials = analyses
        .iter()
        .map(|analyses| {
            let truth = voice(&analyses.truth, clean.format.sample_rate);
            Trial {
                truth: truth.notes.len(),
                current: scored(truth, voice(&analyses.current, rate)),
                reference: scored(truth, voice(&analyses.reference, rate)),
            }
        })
        .collect();
    // 中央を残す処理は、切り落とさない回 (`CUT_MS` の最初) の値を出す
    let center = analyses.first().ok_or_else(unfinished)?.center;
    Ok(Measurement { trials, center })
}

/// 測定のコマンドを実行する。 `args` はプログラム名を除いた引数
/// (`<きれいな声> <分離した声> [オプション]...`)。 結果は `out` に 1 行 1 項目で書く。
///
/// 入力をすべて確かめてから測るので、引数と入力の誤りでは何も書かない。
///
/// # Errors
///
/// 引数が 2 つより少ない、オプションの誤り、入力を読めない、音声が空、サンプルレートが解析の範囲
/// (8000 Hz 以上 384000 Hz 以下) の外、結果を書けないとき。 文にはファイル名・パス・引数の文字列を入れず、
/// 何番目の引数かで示す。
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let [clean_path, separated_path, options @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let settings = parse_settings(options)?;
    let (clean, clean_format) = load_interleaved(1, Path::new(clean_path))?;
    let (separated, format) = load_interleaved(2, Path::new(separated_path))?;
    let measurement = measure(
        Input {
            samples: &clean,
            format: clean_format,
        },
        Input {
            samples: &separated,
            format,
        },
        &settings,
    )?;
    write_lines(out, &report_lines(&measurement))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    use vox_model::{Cents, SourceFrame, SourceRange};
    use vox_testkit::{SynthNote, TempDir, note_sequence, wav_f32};

    use super::*;

    const RATE: u32 = 48_000;

    /// `start` から `end` まで (音源のフレーム) の音符。
    fn note(start: u64, end: u64, cents: f64) -> AnalyzedNote {
        AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Cents(cents),
            confidence: 1.0,
            tags: BTreeSet::new(),
        }
    }

    /// `start` ms から `end` ms まで (48000 Hz) の音符。
    fn at(start: u64, end: u64, cents: f64) -> AnalyzedNote {
        note(start * 48, end * 48, cents)
    }

    fn voice(notes: &[AnalyzedNote]) -> Voice<'_> {
        Voice {
            notes,
            sample_rate: RATE,
        }
    }

    fn matched(truth: &[AnalyzedNote], result: &[AnalyzedNote]) -> usize {
        matched_count(voice(truth), voice(result))
    }

    #[test]
    fn notes_match_when_the_starts_differ_by_up_to_fifty_milliseconds() {
        let truth = [note(48_000, 60_000, 6000.0)];
        for (start, expected) in [(50_400, 1), (50_401, 0), (45_600, 1), (45_599, 0)] {
            let result = [note(start, 60_000, 6000.0)];
            assert_eq!(matched(&truth, &result), expected, "開始 {start}");
        }
    }

    /// 44100 Hz の 2205 フレームが 50 ms。
    #[test]
    fn starts_are_compared_in_time_across_sample_rates() {
        let truth = [note(48_000, 96_000, 6000.0)];
        for (start, expected) in [(46_305, 1), (46_306, 0), (41_895, 1), (41_894, 0)] {
            let result = [note(start, 88_200, 6000.0)];
            let count = matched_count(
                voice(&truth),
                Voice {
                    notes: &result,
                    sample_rate: 44_100,
                },
            );
            assert_eq!(count, expected, "開始 {start}");
        }
    }

    #[test]
    fn notes_match_when_the_centers_differ_by_up_to_fifty_cents() {
        let truth = [at(100, 300, 6000.0)];
        for (cents, expected) in [(6050.0, 1), (6050.1, 0), (5950.0, 1), (5949.9, 0)] {
            assert_eq!(matched(&truth, &[at(100, 300, cents)]), expected, "{cents}");
        }
    }

    #[test]
    fn a_note_is_matched_only_once() {
        let truth = [at(100, 200, 6000.0)];
        let result = [at(90, 100, 6000.0), at(110, 200, 6000.0)];
        assert_eq!(matched(&truth, &result), 1);
        assert_eq!(matched(&result, &truth), 1);
    }

    /// 前から順に先着で合わせると、結果の 1 つ目が正解の 1 つ目を取り、結果の 2 つ目が余る。
    #[test]
    fn the_matching_is_the_largest_one() {
        let truth = [at(100, 130, 6000.0), at(130, 200, 6080.0)];
        let result = [at(110, 130, 6040.0), at(130, 200, 5960.0)];
        assert_eq!(matched(&truth, &result), 2);
    }

    fn score(matched: usize, notes: usize) -> Score {
        Score { notes, matched }
    }

    #[test]
    fn the_f_value_is_twice_the_pairs_over_the_sum_of_the_notes() {
        assert_eq!(f_value_text(3, score(2, 5)), "0.500");
        assert_eq!(f_value_text(3, score(0, 0)), "0.000");
        assert_eq!(f_value_text(0, score(0, 2)), "0.000");
        assert_eq!(f_value_text(0, score(0, 0)), "—");
    }

    fn trial(truth: usize, current: Score, reference: Score) -> Trial {
        Trial {
            truth,
            current,
            reference,
        }
    }

    /// 正解 10 個で、お手本の解析の音符の数が `notes` の 5 回。
    fn with_reference_counts(notes: [usize; 5]) -> Vec<Trial> {
        notes
            .iter()
            .map(|&notes| trial(10, score(0, 10), score(0, notes)))
            .collect()
    }

    #[test]
    fn the_count_passes_only_when_every_run_is_up_to_one_point_two_times_the_truth() {
        let verdict = |notes| count_verdict(&with_reference_counts(notes));
        assert_eq!(verdict([12, 12, 12, 12, 12]), Verdict::Met);
        assert_eq!(verdict([12, 12, 12, 13, 12]), Verdict::NotMet);
        assert_eq!(verdict([13, 10, 10, 10, 10]), Verdict::NotMet);
        assert_eq!(verdict([10, 10, 10, 10, 13]), Verdict::NotMet);

        let mut empty_truth = with_reference_counts([10; 5]);
        empty_truth[2] = trial(0, score(0, 0), score(0, 1));
        assert_eq!(count_verdict(&empty_truth), Verdict::NotMet);

        // 両方が 0 個の回があれば、ほかの回が超えていても判定できない
        let mut unknown = with_reference_counts([13, 10, 10, 10, 10]);
        unknown[4] = trial(0, score(0, 1), score(0, 0));
        assert_eq!(count_verdict(&unknown), Verdict::Unknown);
    }

    fn mean_verdict(trials: &[Trial]) -> Verdict {
        f_verdict(mean_f_difference(trials))
    }

    #[test]
    fn the_mean_of_the_f_differences_passes_from_minus_one_hundredth() {
        // F 値は、今の解析が 0.8、お手本の解析が 0.79。 差は、浮動小数点では -0.01 をわずかに下回る
        let exact = [trial(100, score(80, 100), score(79, 100)); 5];
        assert_eq!(mean_verdict(&exact), Verdict::Met);
        // 差は -0.0101
        let below = [trial(10_000, score(8000, 10_000), score(7899, 10_000)); 5];
        assert_eq!(mean_verdict(&below), Verdict::NotMet);
        // 4 回が -0.005、1 回が -0.03。 平均は -0.01
        let mut one_low = [trial(200, score(160, 200), score(159, 200)); 5];
        one_low[1] = trial(200, score(160, 200), score(154, 200));
        assert_eq!(mean_verdict(&one_low), Verdict::Met);
    }

    #[test]
    fn a_run_without_any_note_leaves_the_mean_undecided() {
        let good = trial(10, score(5, 10), score(10, 10));
        for undecided in [
            trial(0, score(0, 0), score(0, 1)),
            trial(0, score(0, 1), score(0, 0)),
        ] {
            let trials = [good, good, undecided, good, good];
            assert_eq!(mean_f_difference(&trials), None, "{undecided:?}");
            assert_eq!(mean_verdict(&trials), Verdict::Unknown, "{undecided:?}");
        }
        // 正解があれば、結果が 0 個でも F 値は 0 に決まる
        assert_eq!(
            mean_verdict(&[trial(10, score(0, 0), score(0, 0)); 5]),
            Verdict::Met
        );
    }

    fn input(samples: &[f32], sample_rate: u32, channels: u16) -> Input<'_> {
        Input {
            samples,
            format: AudioFormat {
                sample_rate,
                channels,
            },
        }
    }

    /// サンプルの値が位置の、長さ `len` の列。
    fn ramp(len: u16) -> Vec<f32> {
        (0..len).map(f32::from).collect()
    }

    /// `for_each_cut` が渡した、2 つの入力の (先頭の値, 長さ)。
    #[allow(clippy::type_complexity)]
    fn cuts(clean: Input, separated: Input) -> Vec<(Option<f32>, usize, Option<f32>, usize)> {
        let mut cuts = Vec::new();
        let result = for_each_cut(clean, separated, |clean, separated| {
            cuts.push((
                clean.samples.first().copied(),
                clean.samples.len(),
                separated.samples.first().copied(),
                separated.samples.len(),
            ));
            Ok(())
        });
        assert!(result.is_ok(), "{result:?}");
        cuts
    }

    /// 48000 Hz では 0・48・96・144・192 フレーム、44100 Hz では 0・44・88・132・176 フレーム。 ステレオは
    /// 1 フレームが 2 サンプル。
    #[test]
    fn both_heads_are_cut_by_the_same_time_at_each_rate() {
        let (mono, stereo) = (ramp(1000), ramp(2000));
        assert_eq!(
            cuts(input(&mono, 48_000, 1), input(&stereo, 44_100, 2)),
            [
                (Some(0.0), 1000, Some(0.0), 2000),
                (Some(48.0), 952, Some(88.0), 1912),
                (Some(96.0), 904, Some(176.0), 1824),
                (Some(144.0), 856, Some(264.0), 1736),
                (Some(192.0), 808, Some(352.0), 1648),
            ]
        );
    }

    #[test]
    fn an_input_shorter_than_the_cut_becomes_empty() {
        let short = ramp(100);
        assert_eq!(
            cuts(input(&short, 48_000, 1), input(&short, 48_000, 2)),
            [
                (Some(0.0), 100, Some(0.0), 100),
                (Some(48.0), 52, Some(96.0), 4),
                (Some(96.0), 4, None, 0),
                (None, 0, None, 0),
                (None, 0, None, 0),
            ]
        );
        // 空になった回も、解析は panic せず、音符が 0 個になる
        let measured = measure(
            input(&short, 48_000, 1),
            input(&short, 48_000, 2),
            &ReferenceSettings::default(),
        );
        assert_eq!(
            measured.map(|measurement| measurement.trials),
            Ok(vec![Trial::default(); 5])
        );
    }

    #[test]
    fn the_lines_follow_the_given_order_and_words() {
        let measurement = Measurement {
            trials: vec![
                trial(100, score(78, 140), score(78, 115)),
                trial(100, score(80, 100), score(79, 100)),
                trial(100, score(80, 100), score(82, 100)),
                trial(100, score(80, 100), score(80, 100)),
                trial(100, score(80, 100), score(63, 110)),
            ],
            center: CenterFocus {
                applied: true,
                drop_db: Some(1.24),
            },
        };
        assert_eq!(
            report_lines(&measurement),
            [
                "正解の音符: 100 個",
                "今の解析の音符: 140 個 (比 1.400)",
                "今の解析の F 値: 0.650",
                "お手本の解析の音符: 115 個 (比 1.150)",
                "お手本の解析の F 値: 0.726",
                "中央を残す処理: かけた",
                "音量の差: 1.2 dB",
                "頭を 0 ms 切り落とす: 数の比 1.150、F 値の差 +0.0756",
                "頭を 1 ms 切り落とす: 数の比 1.000、F 値の差 -0.0100",
                "頭を 2 ms 切り落とす: 数の比 1.000、F 値の差 +0.0200",
                "頭を 3 ms 切り落とす: 数の比 1.000、F 値の差 +0.0000",
                "頭を 4 ms 切り落とす: 数の比 1.100、F 値の差 -0.2000",
                "F 値の差の平均: -0.0229",
                "音符の数が 5 回とも正解の 1.2 倍以下: 満たす",
                "F 値の差の平均が -0.01 以上: 満たさない",
            ]
        );
    }

    #[test]
    fn the_lines_show_missing_values_and_failures() {
        let measurement = |trials, center| Measurement { trials, center };
        let off = |drop_db| CenterFocus {
            applied: false,
            drop_db,
        };
        let empty = report_lines(&measurement(vec![Trial::default(); 5], off(None)));
        for line in [
            "今の解析の音符: 0 個 (比 —)",
            "今の解析の F 値: —",
            "中央を残す処理: かけない",
            "音量の差: —",
            "頭を 4 ms 切り落とす: 数の比 —、F 値の差 —",
            "F 値の差の平均: —",
            "音符の数が 5 回とも正解の 1.2 倍以下: 判定できない",
            "F 値の差の平均が -0.01 以上: 判定できない",
        ] {
            assert!(empty.iter().any(|found| found == line), "{line}: {empty:?}");
        }
        let over = vec![trial(10, score(5, 10), score(5, 13)); 5];
        let lines = report_lines(&measurement(over, off(Some(f64::INFINITY))));
        for line in [
            "音量の差: 無限大",
            "音符の数が 5 回とも正解の 1.2 倍以下: 満たさない",
            "F 値の差の平均が -0.01 以上: 満たさない",
        ] {
            assert!(lines.iter().any(|found| found == line), "{line}: {lines:?}");
        }
    }

    fn settings(options: &[&str]) -> Result<ReferenceSettings, String> {
        let options: Vec<String> = options.iter().map(ToString::to_string).collect();
        parse_settings(&options)
    }

    #[test]
    fn the_option_replaces_the_value_of_the_product() {
        assert_eq!(settings(&[]), Ok(ReferenceSettings::default()));
        assert_eq!(
            settings(&["--max-drop-db", "12"]).map(|settings| settings.max_drop_db),
            Ok(12.0)
        );
    }

    #[test]
    fn the_option_is_checked_at_its_limits() {
        assert_eq!(
            settings(&["--max-drop-db", "0"]).map(|settings| settings.max_drop_db),
            Ok(0.0)
        );
        for value in ["-0.1", "inf", "NaN", "a"] {
            let result = settings(&["--max-drop-db", value]);
            assert!(
                result
                    .as_ref()
                    .is_err_and(|message| message.starts_with("4 番目の引数")),
                "{value}: {result:?}"
            );
        }
    }

    /// 音符のまとめの数値は、もう指定できない。
    #[test]
    fn the_options_of_the_merge_are_unknown() {
        for name in ["--same-cents", "--short-ms", "--gap-ms", "--onset-min"] {
            assert_eq!(
                settings(&[name, "1"]),
                Err("3 番目の引数: オプションの名前ではありません".to_string()),
                "{name}"
            );
        }
    }

    const VOICE_RATE: u32 = 16_000;

    fn sung(notes: &[(f64, f64, f64)]) -> Vec<f32> {
        let notes: Vec<SynthNote> = notes
            .iter()
            .map(|&(start, end, cents)| SynthNote { start, end, cents })
            .collect();
        note_sequence(VOICE_RATE, 3.0, &notes)
    }

    fn write_wav(path: &Path, channels: u16, samples: &[f32]) -> String {
        let written = fs::write(path, wav_f32(channels, VOICE_RATE, samples));
        assert!(written.is_ok(), "{written:?}");
        path.display().to_string()
    }

    /// `run` の結果と、出力した行。
    fn run_lines(args: &[&str]) -> (Result<(), String>, Vec<String>) {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let mut out = Vec::new();
        let result = run(&args, &mut out);
        let text = String::from_utf8_lossy(&out);
        (result, text.lines().map(ToString::to_string).collect())
    }

    /// 特徴のある名前の、きれいな声 (2 音) と分離した声。 分離した声はステレオで、1 音目が短い隙間で切れ、
    /// 左にだけ 3 つ目の音がある (中央を残す処理で消える)。
    struct Inputs {
        dir: TempDir,
        clean: String,
        separated: String,
    }

    fn inputs() -> Inputs {
        let dir = TempDir::new("himitsu-folder");
        let clean = sung(&[(0.2, 1.2, 6000.0), (1.5, 2.3, 6400.0)]);
        let both = sung(&[(0.2, 0.69, 6000.0), (0.72, 1.2, 6000.0), (1.5, 2.3, 6400.0)]);
        let left_only = sung(&[(2.55, 2.9, 6700.0)]);
        let separated: Vec<f32> = both
            .iter()
            .zip(&left_only)
            .flat_map(|(&sample, &side)| [sample + side, sample])
            .collect();
        let clean = write_wav(&dir.path().join("himitsu-clean.wav"), 1, &clean);
        let separated = write_wav(&dir.path().join("himitsu-separated.wav"), 2, &separated);
        Inputs {
            dir,
            clean,
            separated,
        }
    }

    /// フォルダの中のファイルの名前と中身 (名前の順)。
    fn contents(folder: &Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                (
                    entry.file_name(),
                    fs::read(entry.path()).unwrap_or_default(),
                )
            })
            .collect();
        files.sort();
        files
    }

    /// `voice` の前に、`ms` ミリ秒の無音 (`VOICE_RATE` の 1 ms は 16 サンプル) を足す。
    fn delayed(voice: &[f32], ms: usize) -> Vec<f32> {
        let mut samples = vec![0.0; ms * 16];
        samples.extend_from_slice(voice);
        samples
    }

    /// 分離した声を 54 ms 遅らせると、開始の差は、解析のフレームの間隔 (5 ms) の単位で 50 ms か 55 ms になる。
    /// どちらになるかは頭を切り落とす長さで変わるので、合う組の数が回ごとに変わる。 今の行は、切り落とさない回の
    /// 値 (4 ms の回なら F 値が 0.000)。
    #[test]
    fn each_run_is_analyzed_after_its_cut_and_the_lines_use_the_uncut_run() {
        let clean = sung(&[(0.2, 1.2, 6000.0), (1.5, 2.3, 6400.0)]);
        let separated = delayed(&clean, 54);

        let measured = measure(
            input(&clean, VOICE_RATE, 1),
            input(&separated, VOICE_RATE, 1),
            &ReferenceSettings::default(),
        );
        assert!(measured.is_ok(), "{measured:?}");
        let Ok(measured) = measured else { return };

        let run = |matched| trial(2, score(matched, 2), score(matched, 2));
        assert_eq!(measured.trials, [run(1), run(1), run(0), run(0), run(0)]);
        let lines = report_lines(&measured);
        for line in ["今の解析の F 値: 0.500", "お手本の解析の F 値: 0.500"] {
            assert!(lines.iter().any(|found| found == line), "{line}: {lines:?}");
        }
    }

    /// 左右の違うステレオのきれいな声は、モノラルにしてから解析し、中央を残す処理をかけない。
    #[test]
    fn a_stereo_clean_voice_is_analyzed_as_its_average() {
        let inputs = inputs();
        let voice = sung(&[(0.2, 1.2, 6000.0), (1.5, 2.3, 6400.0)]);
        let left_only = sung(&[(2.55, 2.9, 6700.0)]);
        let stereo: Vec<f32> = voice
            .iter()
            .zip(&left_only)
            .flat_map(|(&sample, &side)| [sample + side, sample])
            .collect();
        let average: Vec<f32> = voice
            .iter()
            .zip(&left_only)
            .map(|(&sample, &side)| sample + side / 2.0)
            .collect();
        let stereo = write_wav(&inputs.dir.path().join("stereo.wav"), 2, &stereo);
        let average = write_wav(&inputs.dir.path().join("average.wav"), 1, &average);

        let (result, stereo_lines) = run_lines(&[&stereo, &inputs.separated]);
        assert_eq!(result, Ok(()));
        let (result, average_lines) = run_lines(&[&average, &inputs.separated]);
        assert_eq!(result, Ok(()));

        assert_eq!(
            stereo_lines.first().map(String::as_str),
            Some("正解の音符: 3 個")
        );
        assert_eq!(stereo_lines, average_lines);
    }

    #[test]
    fn a_run_writes_every_line_and_changes_no_file() {
        let inputs = inputs();
        let before = contents(inputs.dir.path());

        let (result, lines) = run_lines(&[&inputs.clean, &inputs.separated]);

        assert_eq!(result, Ok(()));
        assert_eq!(
            lines,
            [
                "正解の音符: 2 個",
                "今の解析の音符: 4 個 (比 2.000)",
                "今の解析の F 値: 0.667",
                "お手本の解析の音符: 3 個 (比 1.500)",
                "お手本の解析の F 値: 0.800",
                "中央を残す処理: かけた",
                "音量の差: 0.2 dB",
                "頭を 0 ms 切り落とす: 数の比 1.500、F 値の差 +0.1333",
                "頭を 1 ms 切り落とす: 数の比 1.500、F 値の差 +0.1333",
                "頭を 2 ms 切り落とす: 数の比 1.500、F 値の差 +0.1333",
                "頭を 3 ms 切り落とす: 数の比 1.500、F 値の差 +0.1333",
                "頭を 4 ms 切り落とす: 数の比 1.500、F 値の差 +0.1333",
                "F 値の差の平均: +0.1333",
                "音符の数が 5 回とも正解の 1.2 倍以下: 満たさない",
                "F 値の差の平均が -0.01 以上: 満たす",
            ]
        );
        assert_eq!(contents(inputs.dir.path()), before);

        // かける上限を 0 dB にすると、中央を残す処理をかけず、左だけの音も音符になる
        let (result, lines) = run_lines(&[&inputs.clean, &inputs.separated, "--max-drop-db", "0"]);
        assert_eq!(result, Ok(()));
        for line in [
            "お手本の解析の音符: 4 個 (比 2.000)",
            "中央を残す処理: かけない",
        ] {
            assert!(lines.iter().any(|found| found == line), "{line}: {lines:?}");
        }
    }

    #[test]
    fn invalid_arguments_fail_without_output_or_names() {
        let inputs = inputs();
        let folder = inputs.dir.path().display().to_string();
        let missing = inputs.dir.path().join("himitsu-missing.wav");
        let missing = missing.display().to_string();
        let (clean, separated) = (inputs.clean.as_str(), inputs.separated.as_str());
        let usage = "使い方: measure_reference_vocal ";
        for (args, start) in [
            (vec![], usage),
            (vec![clean], usage),
            (vec![clean, separated, "--himitsu", "1"], "3 番目の引数"),
            (
                vec![clean, separated, "--max-drop-db", "1", "--max-drop-db", "1"],
                "5 番目の引数",
            ),
            (vec![clean, separated, "--max-drop-db"], "3 番目の引数"),
            (
                vec![clean, separated, "--max-drop-db", "himitsu"],
                "4 番目の引数",
            ),
            (vec![missing.as_str(), separated], "1 番目の引数"),
            (vec![clean, missing.as_str()], "2 番目の引数"),
        ] {
            let (result, lines) = run_lines(&args);
            assert!(
                result.as_ref().is_err_and(|message| {
                    message.starts_with(start)
                        && !message.contains("himitsu")
                        && !message.contains(&folder)
                }),
                "{start}: {result:?}"
            );
            assert_eq!(lines, Vec::<String>::new(), "{start}");
        }
    }
}
