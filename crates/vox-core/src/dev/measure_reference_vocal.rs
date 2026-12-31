//! 手元の曲でお手本の解析を測るコマンド `measure_reference_vocal` の本体 (f227)。
//! `examples/measure_reference_vocal.rs` は `run` を呼ぶだけである。
//!
//! 分離する前のきれいな声をモノラルにして、今の解析にかけてお手本用のまとめをかけたものを正解とし、分離した声の、
//! 今の解析、まとめる前の音符、お手本の解析を、音符の数と F 値で比べる。 あわせて、余分に切れた境目の内訳、
//! 中央を残す処理、まとめで消えた境目を出す。 合否は、2 つの声の頭を 0〜4 ms 切り落として測った 5 回で決める
//! (f227 の `### 合否`)。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない。

use std::io::Write;
use std::path::Path;

use vox_analysis::{
    AnalyzedNote, CenterFocus, Pyin, ReferenceDetails, ReferenceSettings,
    analyze_reference_vocal_with, analyze_vocal,
};
use vox_io::AudioFormat;

use super::measure_analysis::{load_interleaved, unfinished, write_lines};
use super::shift_vocal::NoProgress;
use super::timing_correction::finite;
use crate::analyze_job::to_mono;

/// 使い方の文。
const USAGE: &str = "使い方: measure_reference_vocal <きれいな声> <分離した声> [オプション]...";

/// 合う組とみなすときと、消えた境目を正解の音符の開始と突き合わせるときの、開始の差の上限 (ms。 ちょうどを含む)。
const MATCH_START_MS: i128 = 50;
/// 合う組とみなす、中心音高の差の上限 (セント。 ちょうどを含む)。
const MATCH_CENTS: f64 = 50.0;
/// 内訳で、ほぼ同じ高さとみなす差の上限 (セント。 ちょうどを含む)。
const SAME_PITCH_CENTS: f64 = 50.0;
/// 内訳で、短いとみなす音符と隙間の長さの上限 (ms。 ちょうどを含む)。 まとめの規則より広くとり、規則の上限で
/// 漏れたものも種類が分かるようにする。
const SHORT_MS: u64 = 100;
/// 頭を切り落とす長さ (ms)。 この順に測る。 最初の 0 が、切り落とさない回である。
const CUT_MS: [u64; 5] = [0, 1, 2, 3, 4];
/// F 値の差の平均の下限 (ちょうどを含む)。
const MIN_MEAN_F_DIFFERENCE: f64 = -0.01;
/// F 値の差の平均を下限と比べるときの、丸めの分の余裕。
const MEAN_ROUNDING: f64 = 1e-12;
/// 消えた境目を 1 か所と数える、すぐ前の境目との差の上限 (ms。 ちょうどを含む)。
const SAME_PLACE_MS: u64 = 100;
/// `--short-ms` と `--gap-ms` の上限 (ms)。 極端な値は、フレーム数に直す掛け算があふれる。
const MAX_RULE_MS: u64 = 1000;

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

/// 境目の数と、そのうち発音位置の候補がある数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Tally {
    count: usize,
    with_onset: usize,
}

/// 余分な境目の内訳。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Breakdown {
    same_touching: Tally,
    different_touching: Tally,
    short_gap: Tally,
    other: Tally,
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
    /// きれいな声をモノラルにして、お手本の解析にかけたもの。 `output` の音符が正解。
    clean: ReferenceDetails,
    /// 分離した声の、今の解析の音符。
    current: Vec<AnalyzedNote>,
    /// 分離した声の、お手本の解析。
    reference: ReferenceDetails,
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
    /// まとめる前の音符の結果 (切り落とさない回)。
    unmerged: Score,
    center: CenterFocus,
    unmerged_breakdown: Breakdown,
    reference_breakdown: Breakdown,
    /// まとめで消えた境目のか所の時刻 (秒。 切り落とさない回)。
    lost: Vec<f64>,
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

/// まとめで消えた境目の時刻 (分離した声のフレーム番号)。 `unmerged` の境目 (2 つ目以降の音符の開始) のうち、
/// `merged` のどの音符の開始でもなく、正解のまとめる前の音符 `truth` のどれかの開始から 50 ms 以内のもの。
fn lost_boundaries(truth: Voice, unmerged: Voice, merged: &[AnalyzedNote]) -> Vec<u64> {
    unmerged
        .notes
        .iter()
        .skip(1)
        .map(|note| note.src.start)
        .filter(|&start| !merged.iter().any(|note| note.src.start == start))
        .filter(|&start| {
            truth.notes.iter().any(|note| {
                starts_within(
                    note.src.start.0,
                    truth.sample_rate,
                    start.0,
                    unmerged.sample_rate,
                )
            })
        })
        .map(|start| start.0)
        .collect()
}

/// 時刻の順の境目を、すぐ前の境目との差が 0.1 秒以内なら同じか所にまとめて、か所ごとの時刻 (入れた境目の平均。
/// 秒) を返す。
fn places(boundaries: &[u64], sample_rate: u32) -> Vec<f64> {
    boundaries
        .chunk_by(|&previous, &next| {
            u128::from(next - previous) * 1000
                <= u128::from(SAME_PLACE_MS) * u128::from(sample_rate)
        })
        .map(|place| {
            let sum: f64 = place.iter().map(|&frame| frame as f64).sum();
            sum / (place.len() as f64 * f64::from(sample_rate))
        })
        .collect()
}

/// `note` との重なりが最も長い正解の音符の位置 (同じ長さなら前のもの)。 重なるものがなければ `None`。
fn assigned(truth: Voice, note: &AnalyzedNote, sample_rate: u32) -> Option<usize> {
    let (truth_rate, rate) = (i128::from(truth.sample_rate), i128::from(sample_rate));
    // 長さの単位は 1 ÷ (2 つのレートの積) 秒
    let start = i128::from(note.src.start.0) * truth_rate;
    let end = i128::from(note.src.end.0) * truth_rate;
    let mut best = None;
    let mut longest = 0;
    for (index, other) in truth.notes.iter().enumerate() {
        let overlap = end.min(i128::from(other.src.end.0) * rate)
            - start.max(i128::from(other.src.start.0) * rate);
        if overlap > longest {
            (best, longest) = (Some(index), overlap);
        }
    }
    best
}

/// `frames` が 100 ms 以下か。
fn is_short(frames: u64, sample_rate: u32) -> bool {
    u128::from(frames) * 1000 <= u128::from(SHORT_MS) * u128::from(sample_rate)
}

fn is_same_pitch(a: &AnalyzedNote, b: &AnalyzedNote) -> bool {
    (a.center.0 - b.center.0).abs() <= SAME_PITCH_CENTS
}

fn touches(previous: &AnalyzedNote, next: &AnalyzedNote) -> bool {
    previous.src.end == next.src.start
}

/// `notes[middle]` が短く、両側の音符と接していて、両側の音符どうしがほぼ同じ高さか。
fn is_sandwiched(notes: &[AnalyzedNote], middle: usize, sample_rate: u32) -> bool {
    let Some([before, note, after]) = middle
        .checked_sub(1)
        .and_then(|first| notes.get(first..first + 3))
    else {
        return false;
    };
    touches(before, note)
        && touches(note, after)
        && is_short(note.src.end.0 - note.src.start.0, sample_rate)
        && is_same_pitch(before, after)
}

/// `result` の余分な境目 (続く 2 つの音符が同じ正解の音符に割り当てられた所) を、種類ごとに数える。
fn breakdown(
    truth: Voice,
    result: Voice,
    has_onset: &dyn Fn(&AnalyzedNote, &AnalyzedNote) -> bool,
) -> Breakdown {
    let owners: Vec<Option<usize>> = result
        .notes
        .iter()
        .map(|note| assigned(truth, note, result.sample_rate))
        .collect();
    let mut breakdown = Breakdown::default();
    for (index, pair) in result.notes.windows(2).enumerate() {
        if owners[index].is_none() || owners[index] != owners[index + 1] {
            continue;
        }
        let (previous, next) = (&pair[0], &pair[1]);
        let close = is_same_pitch(previous, next);
        let tally = if !touches(previous, next) {
            let gap = next.src.start.0 - previous.src.end.0;
            if close && is_short(gap, result.sample_rate) {
                &mut breakdown.short_gap
            } else {
                &mut breakdown.other
            }
        } else if close {
            &mut breakdown.same_touching
        } else if is_sandwiched(result.notes, index, result.sample_rate)
            || is_sandwiched(result.notes, index + 1, result.sample_rate)
        {
            &mut breakdown.different_touching
        } else {
            &mut breakdown.other
        };
        tally.count += 1;
        tally.with_onset += usize::from(has_onset(previous, next));
    }
    breakdown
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

/// 余分な境目の内訳の行。
fn breakdown_lines(label: &str, breakdown: &Breakdown) -> Vec<String> {
    let kinds = [
        ("接する同じ高さ", breakdown.same_touching),
        ("接する違う高さ", breakdown.different_touching),
        ("短い無声の隙間", breakdown.short_gap),
        ("その他", breakdown.other),
    ];
    let total: usize = kinds.iter().map(|(_, tally)| tally.count).sum();
    let mut lines = vec![format!("{label}の余分な境目: {total} 個")];
    lines.extend(kinds.iter().map(|(kind, tally)| {
        format!(
            "  {kind}: {} 個 (候補あり {} 個)",
            tally.count, tally.with_onset
        )
    }));
    lines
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

/// まとめで消えた境目の行。
fn lost_lines(lost: &[f64]) -> Vec<String> {
    let mut lines = vec![format!("まとめで消えた境目: {} か所", lost.len())];
    lines.extend(lost.iter().map(|seconds| format!("  {seconds:.2} 秒")));
    lines
}

/// 測定の結果の行。 `trials` の最初が、切り落とさない回である。
fn report_lines(measurement: &Measurement) -> Vec<String> {
    let uncut = measurement.trials.first().copied().unwrap_or_default();
    let truth = uncut.truth;
    let mut lines = vec![format!("正解の音符: {truth} 個")];
    for (label, score) in [
        ("今の解析", uncut.current),
        ("まとめる前", measurement.unmerged),
        ("お手本の解析", uncut.reference),
    ] {
        lines.push(count_line(label, truth, score.notes));
        lines.push(format!("{label}の F 値: {}", f_value_text(truth, score)));
    }
    lines.extend(center_lines(measurement.center));
    lines.extend(breakdown_lines(
        "まとめる前",
        &measurement.unmerged_breakdown,
    ));
    lines.extend(breakdown_lines(
        "お手本の解析",
        &measurement.reference_breakdown,
    ));
    lines.extend(trial_lines(&measurement.trials));
    lines.extend(lost_lines(&measurement.lost));
    lines
}

/// オプション 1 つ。
struct RuleOption {
    name: &'static str,
    /// 値の誤りの文。
    requirement: &'static str,
    /// 値を読んで反映する。 値が誤っていれば `None`。
    set: fn(&mut ReferenceSettings, &str) -> Option<()>,
}

const RULE_MS: &str = "0 以上 1000 以下の整数を指定してください";
const NOT_NEGATIVE: &str = "0 以上の数を指定してください";

const RULE_OPTIONS: [RuleOption; 5] = [
    RuleOption {
        name: "--same-cents",
        requirement: NOT_NEGATIVE,
        set: |settings, value| {
            settings.merge.max_pitch_difference_cents = not_negative(value)?;
            Some(())
        },
    },
    RuleOption {
        name: "--short-ms",
        requirement: RULE_MS,
        set: |settings, value| {
            settings.merge.max_sandwiched_ms = rule_ms(value)?;
            Some(())
        },
    },
    RuleOption {
        name: "--gap-ms",
        requirement: RULE_MS,
        set: |settings, value| {
            settings.merge.max_gap_ms = rule_ms(value)?;
            Some(())
        },
    },
    RuleOption {
        name: "--onset-min",
        requirement: "0 以上 1 以下の数を指定してください",
        set: |settings, value| {
            settings.merge.min_onset_strength = not_negative(value).filter(|&x| x <= 1.0)?;
            Some(())
        },
    },
    RuleOption {
        name: "--max-drop-db",
        requirement: NOT_NEGATIVE,
        set: |settings, value| {
            settings.max_drop_db = not_negative(value)?;
            Some(())
        },
    },
];

/// 0 以上の有限の数。
fn not_negative(value: &str) -> Option<f64> {
    finite(value).filter(|&x| x >= 0.0)
}

/// 0 以上 1000 以下の整数。
fn rule_ms(value: &str) -> Option<u64> {
    value.parse().ok().filter(|&ms| ms <= MAX_RULE_MS)
}

/// オプション (`--名前 値` の列) を、製品の値に反映する。
///
/// 前提: `options` は、コマンドの 3 番目以降の引数。
fn parse_settings(options: &[String]) -> Result<ReferenceSettings, String> {
    let fail = |position: usize, reason: &str| format!("{position} 番目の引数: {reason}");
    let mut settings = ReferenceSettings::default();
    let mut seen = Vec::new();
    for (position, pair) in (3..).step_by(2).zip(options.chunks(2)) {
        let option = RULE_OPTIONS
            .iter()
            .find(|option| option.name == pair[0])
            .ok_or_else(|| fail(position, "オプションの名前ではありません"))?;
        if seen.contains(&option.name) {
            return Err(fail(position, "同じオプションが 2 回指定されています"));
        }
        seen.push(option.name);
        let value = pair
            .get(1)
            .ok_or_else(|| fail(position, "値がありません"))?;
        (option.set)(&mut settings, value).ok_or_else(|| fail(position + 1, option.requirement))?;
    }
    Ok(settings)
}

/// きれいな声 (モノラルにする) と分離した声を解析する。 空の入力でも、音符が 0 個の結果になる。
fn analyze(
    clean: Input,
    separated: Input,
    settings: &ReferenceSettings,
) -> Result<Analyses, String> {
    let reference_of = |samples: &[f32], channels: u16, sample_rate: u32| {
        analyze_reference_vocal_with(
            samples,
            channels,
            sample_rate,
            &Pyin::new(),
            settings,
            &NoProgress,
        )
        .ok_or_else(unfinished)
    };
    let clean_mono = to_mono(clean.samples, clean.format.channels);
    let separated_mono = to_mono(separated.samples, separated.format.channels);
    let rate = separated.format.sample_rate;
    Ok(Analyses {
        clean: reference_of(&clean_mono, 1, clean.format.sample_rate)?,
        current: analyze_vocal(&separated_mono, rate, &Pyin::new(), &NoProgress)
            .ok_or_else(unfinished)?
            .notes,
        reference: reference_of(separated.samples, separated.format.channels, rate)?,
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
    let truth_rate = clean.format.sample_rate;
    let rate = separated.format.sample_rate;
    let voice = |notes, sample_rate| Voice { notes, sample_rate };
    let trials = analyses
        .iter()
        .map(|analyses| {
            let truth = Voice {
                notes: &analyses.clean.output.notes,
                sample_rate: truth_rate,
            };
            Trial {
                truth: truth.notes.len(),
                current: scored(truth, voice(&analyses.current, rate)),
                reference: scored(truth, voice(&analyses.reference.output.notes, rate)),
            }
        })
        .collect();

    // ここから後は、切り落とさない回 (`CUT_MS` の最初) で求める
    let Analyses {
        clean, reference, ..
    } = analyses.first().ok_or_else(unfinished)?;
    let truth = Voice {
        notes: &clean.output.notes,
        sample_rate: truth_rate,
    };
    // 内訳と、消えた境目を選ぶのには、正解のまとめる前の音符を使う
    let truth_unmerged = Voice {
        notes: &clean.unmerged,
        sample_rate: truth_rate,
    };
    let unmerged = Voice {
        notes: &reference.unmerged,
        sample_rate: rate,
    };
    let merged = Voice {
        notes: &reference.output.notes,
        sample_rate: rate,
    };
    let breakdown_of = |result: Voice| {
        breakdown(truth_unmerged, result, &|previous, next| {
            reference.has_onset_between(previous, next)
        })
    };
    Ok(Measurement {
        trials,
        unmerged: scored(truth, unmerged),
        center: reference.center,
        unmerged_breakdown: breakdown_of(unmerged),
        reference_breakdown: breakdown_of(merged),
        lost: places(
            &lost_boundaries(truth_unmerged, unmerged, merged.notes),
            rate,
        ),
    })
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

    use vox_analysis::MergeRules;
    use vox_model::{Cents, SourceFrame, SourceRange};
    use vox_testkit::{SynthNote, TempDir, note_sequence, voice as synth_voice, wav_f32};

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

    fn lost(truth: Voice, unmerged: &[AnalyzedNote], merged: &[AnalyzedNote]) -> Vec<u64> {
        lost_boundaries(truth, voice(unmerged), merged)
    }

    #[test]
    fn a_lost_boundary_is_within_fifty_milliseconds_of_a_truth_start() {
        // 高さは違ってよい
        let truth = [note(48_000, 60_000, 7000.0)];
        for (start, expected) in [
            (50_400, vec![50_400]),
            (50_401, vec![]),
            (45_600, vec![45_600]),
            (45_599, vec![]),
        ] {
            let unmerged = [note(30_000, start, 6000.0), note(start, 70_000, 6000.0)];
            let merged = [note(30_000, 70_000, 6000.0)];
            assert_eq!(
                lost(voice(&truth), &unmerged, &merged),
                expected,
                "開始 {start}"
            );
        }
        // 正解が 96000 Hz でも、時間で比べる。 100800 は 1.05 秒
        let truth = [note(100_800, 120_000, 6000.0)];
        let truth = Voice {
            notes: &truth,
            sample_rate: 96_000,
        };
        let unmerged = [note(30_000, 48_000, 6000.0), note(48_000, 70_000, 6000.0)];
        let merged = [note(30_000, 70_000, 6000.0)];
        assert_eq!(lost(truth, &unmerged, &merged), [48_000]);
    }

    #[test]
    fn a_boundary_kept_by_the_merge_is_not_lost() {
        let truth = [at(1000, 2000, 6000.0), at(2000, 3000, 6000.0)];
        let unmerged = [
            at(1000, 1500, 6000.0),
            at(1500, 2000, 6200.0),
            // 隙間のある境目は、後ろの音符の開始で数える
            at(2010, 3000, 6200.0),
        ];
        assert_eq!(lost(voice(&truth), &unmerged, &unmerged), Vec::<u64>::new());
        let merged = [at(1000, 1500, 6000.0), at(1500, 3000, 6200.0)];
        assert_eq!(lost(voice(&truth), &unmerged, &merged), [2010 * 48]);
    }

    /// 0.1 秒は、48000 Hz の 4800 フレーム。
    #[test]
    fn boundaries_up_to_a_tenth_of_a_second_apart_are_one_place() {
        assert_eq!(places(&[], RATE), Vec::<f64>::new());
        assert_eq!(places(&[48_000, 52_800], RATE), [1.05]);
        assert_eq!(places(&[48_000, 52_801], RATE).len(), 2);
        // 80 ms ずつ離れた 3 つは、端どうしが 160 ms でも 1 か所。 時刻は平均
        assert_eq!(places(&[48_000, 51_840, 55_680], RATE), [1.08]);
        // 44100 Hz では 4410 フレーム
        assert_eq!(places(&[0, 4410], 44_100).len(), 1);
        assert_eq!(places(&[0, 4411], 44_100).len(), 2);
    }

    fn tally(count: usize, with_onset: usize) -> Tally {
        Tally { count, with_onset }
    }

    fn breakdown_of(truth: &[AnalyzedNote], result: &[AnalyzedNote]) -> Breakdown {
        breakdown(voice(truth), voice(result), &|_, _| false)
    }

    /// 4 種を 1 つずつと、正解の音符の境目にある切れ目を含む列。
    #[test]
    fn the_breakdown_counts_each_kind_and_the_ones_with_an_onset() {
        let truth = [
            at(0, 1000, 6000.0),
            at(1000, 1560, 6200.0),
            at(1560, 2000, 6200.0),
            at(2000, 2800, 6000.0),
            at(2800, 3600, 6000.0),
        ];
        let result = [
            // 接する同じ高さ
            at(0, 500, 6000.0),
            at(500, 1000, 6010.0),
            // ここ (1000 ms) は正解の境目
            at(1000, 1500, 6200.0),
            // 接する違う高さ (60 ms の音符が、同じ高さの音符にはさまれる)。 後ろの境目は正解の境目
            at(1500, 1560, 6500.0),
            at(1560, 2000, 6200.0),
            // 短い無声の隙間
            at(2000, 2400, 6000.0),
            at(2450, 2800, 6000.0),
            // その他 (高さが違い、短い音符がはさまらない)
            at(2800, 3200, 6000.0),
            at(3200, 3600, 6700.0),
        ];
        // 後ろの音符の開始が `starts` にある境目に、候補がある
        let with_onset_at = |starts: &'static [u64]| {
            breakdown(voice(&truth), voice(&result), &move |previous, next| {
                previous.src.start < next.src.start && starts.contains(&(next.src.start.0 / 48))
            })
        };
        assert_eq!(
            with_onset_at(&[500, 2450, 1000]),
            Breakdown {
                same_touching: tally(1, 1),
                different_touching: tally(1, 0),
                short_gap: tally(1, 1),
                other: tally(1, 0),
            }
        );
        assert_eq!(
            with_onset_at(&[1500, 3200, 1560]),
            Breakdown {
                same_touching: tally(1, 0),
                different_touching: tally(1, 1),
                short_gap: tally(1, 0),
                other: tally(1, 1),
            }
        );
    }

    #[test]
    fn a_note_belongs_to_the_truth_note_with_the_longest_overlap() {
        let truth = [at(0, 1000, 6000.0), at(1000, 2000, 6000.0)];
        // 2 つ目は、後ろの正解との重なりが長いので、境目は余分でない
        let result = [at(0, 900, 6000.0), at(900, 2000, 6000.0)];
        assert_eq!(breakdown_of(&truth, &result), Breakdown::default());
        // 2 つ目は、前の正解との重なりが長い
        let result = [at(0, 500, 6000.0), at(500, 1400, 6000.0)];
        assert_eq!(breakdown_of(&truth, &result).same_touching, tally(1, 0));
    }

    /// 正解が 96000 Hz でも、時間で重ねる。 フレーム番号のまま重ねると、3 つとも正解の 1 つ目に入る。
    #[test]
    fn the_overlap_is_measured_in_time_across_sample_rates() {
        // 0-1 秒と 1-2 秒
        let truth = [note(0, 96_000, 6000.0), note(96_000, 192_000, 6000.0)];
        let truth = Voice {
            notes: &truth,
            sample_rate: 96_000,
        };
        let result = [
            at(0, 500, 6000.0),
            at(1000, 1500, 6000.0),
            at(1500, 2000, 6000.0),
        ];
        assert_eq!(
            breakdown(truth, voice(&result), &|_, _| false),
            Breakdown {
                same_touching: tally(1, 0),
                ..Breakdown::default()
            }
        );
    }

    #[test]
    fn notes_overlapping_no_truth_note_make_no_extra_boundary() {
        let truth = [at(0, 1000, 6000.0)];
        let result = [at(2000, 2100, 6000.0), at(2100, 2200, 6000.0)];
        assert_eq!(breakdown_of(&truth, &result), Breakdown::default());
    }

    /// 正解の 1 つの音符の中の列の内訳。
    fn inside_one_note(result: &[AnalyzedNote]) -> Breakdown {
        breakdown_of(&[at(0, 3000, 6000.0)], result)
    }

    #[test]
    fn the_same_pitch_is_within_fifty_cents() {
        let touching = |cents| inside_one_note(&[at(0, 500, 6000.0), at(500, 1000, cents)]);
        assert_eq!(touching(6050.0).same_touching, tally(1, 0));
        assert_eq!(touching(6050.1).same_touching, tally(0, 0));
        assert_eq!(touching(6050.1).other, tally(1, 0));

        let apart = |cents| inside_one_note(&[at(0, 500, 6000.0), at(550, 1000, cents)]);
        assert_eq!(apart(5950.0).short_gap, tally(1, 0));
        assert_eq!(apart(5949.9).short_gap, tally(0, 0));
        assert_eq!(apart(5949.9).other, tally(1, 0));
    }

    #[test]
    fn a_short_gap_is_up_to_one_hundred_milliseconds() {
        let apart = |next| inside_one_note(&[at(0, 500, 6000.0), at(next, 1000, 6000.0)]);
        assert_eq!(apart(600).short_gap, tally(1, 0));
        assert_eq!(apart(605).short_gap, tally(0, 0));
        assert_eq!(apart(605).other, tally(1, 0));
    }

    #[test]
    fn a_short_sandwiched_note_is_up_to_one_hundred_milliseconds() {
        let sandwich = |end, after| {
            inside_one_note(&[
                at(0, 500, 6000.0),
                at(500, end, 6500.0),
                at(end, 1000, after),
            ])
        };
        assert_eq!(sandwich(600, 6000.0).different_touching, tally(2, 0));
        assert_eq!(sandwich(605, 6000.0).different_touching, tally(0, 0));
        assert_eq!(sandwich(605, 6000.0).other, tally(2, 0));
        // 両側の音符の高さの差
        assert_eq!(sandwich(600, 6050.0).different_touching, tally(2, 0));
        assert_eq!(sandwich(600, 6050.1).different_touching, tally(0, 0));
    }

    /// 短い音符でも、片側に接していなければ、はさまれていない。
    #[test]
    fn a_sandwiched_note_touches_both_sides() {
        let gap_after = inside_one_note(&[
            at(0, 500, 6000.0),
            at(500, 560, 6500.0),
            at(565, 1000, 6000.0),
        ]);
        assert_eq!(gap_after.different_touching, tally(0, 0));
        assert_eq!(gap_after.other, tally(2, 0));

        let gap_before = inside_one_note(&[
            at(0, 495, 6000.0),
            at(500, 560, 6500.0),
            at(560, 1000, 6000.0),
        ]);
        assert_eq!(gap_before.different_touching, tally(0, 0));
        assert_eq!(gap_before.other, tally(2, 0));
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
            unmerged: score(78, 138),
            center: CenterFocus {
                applied: true,
                drop_db: Some(1.24),
            },
            unmerged_breakdown: Breakdown {
                same_touching: tally(10, 9),
                different_touching: tally(12, 3),
                short_gap: tally(8, 2),
                other: tally(8, 4),
            },
            reference_breakdown: Breakdown {
                same_touching: tally(5, 4),
                different_touching: tally(4, 1),
                short_gap: tally(3, 0),
                other: tally(3, 2),
            },
            lost: vec![1.08, 34.8125],
        };
        assert_eq!(
            report_lines(&measurement),
            [
                "正解の音符: 100 個",
                "今の解析の音符: 140 個 (比 1.400)",
                "今の解析の F 値: 0.650",
                "まとめる前の音符: 138 個 (比 1.380)",
                "まとめる前の F 値: 0.655",
                "お手本の解析の音符: 115 個 (比 1.150)",
                "お手本の解析の F 値: 0.726",
                "中央を残す処理: かけた",
                "音量の差: 1.2 dB",
                "まとめる前の余分な境目: 38 個",
                "  接する同じ高さ: 10 個 (候補あり 9 個)",
                "  接する違う高さ: 12 個 (候補あり 3 個)",
                "  短い無声の隙間: 8 個 (候補あり 2 個)",
                "  その他: 8 個 (候補あり 4 個)",
                "お手本の解析の余分な境目: 15 個",
                "  接する同じ高さ: 5 個 (候補あり 4 個)",
                "  接する違う高さ: 4 個 (候補あり 1 個)",
                "  短い無声の隙間: 3 個 (候補あり 0 個)",
                "  その他: 3 個 (候補あり 2 個)",
                "頭を 0 ms 切り落とす: 数の比 1.150、F 値の差 +0.0756",
                "頭を 1 ms 切り落とす: 数の比 1.000、F 値の差 -0.0100",
                "頭を 2 ms 切り落とす: 数の比 1.000、F 値の差 +0.0200",
                "頭を 3 ms 切り落とす: 数の比 1.000、F 値の差 +0.0000",
                "頭を 4 ms 切り落とす: 数の比 1.100、F 値の差 -0.2000",
                "F 値の差の平均: -0.0229",
                "音符の数が 5 回とも正解の 1.2 倍以下: 満たす",
                "F 値の差の平均が -0.01 以上: 満たさない",
                "まとめで消えた境目: 2 か所",
                "  1.08 秒",
                "  34.81 秒",
            ]
        );
    }

    #[test]
    fn the_lines_show_missing_values_and_failures() {
        let measurement = |trials, center| Measurement {
            trials,
            unmerged: score(0, 0),
            center,
            unmerged_breakdown: Breakdown::default(),
            reference_breakdown: Breakdown::default(),
            lost: Vec::new(),
        };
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
        assert_eq!(
            empty.last().map(String::as_str),
            Some("まとめで消えた境目: 0 か所")
        );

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
    fn the_options_replace_the_values_of_the_product() {
        assert_eq!(settings(&[]), Ok(ReferenceSettings::default()));
        assert_eq!(
            settings(&[
                "--same-cents",
                "70.5",
                "--short-ms",
                "80",
                "--gap-ms",
                "30",
                "--onset-min",
                "0.75",
                "--max-drop-db",
                "12",
            ]),
            Ok(ReferenceSettings {
                merge: MergeRules {
                    max_pitch_difference_cents: 70.5,
                    max_sandwiched_ms: 80,
                    max_gap_ms: 30,
                    min_onset_strength: 0.75,
                },
                max_drop_db: 12.0,
            })
        );
    }

    #[test]
    fn the_options_are_checked_at_their_limits() {
        for (name, accepted, rejected) in [
            ("--same-cents", &["0"][..], &["-0.1", "inf", "NaN", "a"][..]),
            ("--short-ms", &["0", "1000"], &["-1", "1001", "1.5"]),
            ("--gap-ms", &["0", "1000"], &["-1", "1001", "1.5"]),
            ("--onset-min", &["0", "1"], &["-0.1", "1.1", "NaN"]),
            ("--max-drop-db", &["0"], &["-0.1", "inf"]),
        ] {
            for value in accepted {
                let result = settings(&[name, value]);
                assert!(result.is_ok(), "{name} {value}: {result:?}");
            }
            for value in rejected {
                let result = settings(&[name, value]);
                assert!(
                    result
                        .as_ref()
                        .is_err_and(|message| message.starts_with("4 番目の引数")),
                    "{name} {value}: {result:?}"
                );
            }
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

    /// 同じ高さの音を接して 2 回歌う声。 2 音目の頭の 40 ms を 20 dB 下げて、5 ms で立ち上げ直す (0.7 秒)。
    fn reattacked() -> Vec<f32> {
        let rate = f64::from(VOICE_RATE);
        let amplitude = |i: usize| {
            let t = i as f64 / rate;
            if !(0.1..1.3).contains(&t) {
                return 0.0;
            }
            let since = t - 0.7;
            let dip = if (0.0..0.040).contains(&since) {
                0.1
            } else if (0.040..0.045).contains(&since) {
                0.1 + 0.9 * (since - 0.040) / 0.005
            } else {
                1.0
            };
            0.3 * dip
        };
        synth_voice(VOICE_RATE, 22_400, 8, |_| 6900.0, amplitude)
    }

    /// 発音位置の候補のある境目もまとめる数値。
    fn merging_every_onset() -> ReferenceSettings {
        ReferenceSettings {
            merge: MergeRules {
                // 強さは 1.0 以下なので、候補の境目もまとまる
                min_onset_strength: 2.0,
                ..MergeRules::default()
            },
            ..ReferenceSettings::default()
        }
    }

    /// 正解は、きれいな声にまとめをかけた音符で、内訳は、まとめる前の音符と突き合わせる。
    #[test]
    fn the_truth_is_merged_and_the_breakdown_uses_the_unmerged_truth() {
        let clean = reattacked();

        let measured = measure(
            input(&clean, VOICE_RATE, 1),
            input(&clean, VOICE_RATE, 1),
            &merging_every_onset(),
        );
        assert!(measured.is_ok(), "{measured:?}");
        let Ok(measured) = measured else { return };

        assert_eq!(measured.trials.len(), 5);
        for (ms, trial) in measured.trials.iter().enumerate() {
            assert_eq!(
                (trial.truth, trial.current.notes, trial.reference),
                (1, 2, score(1, 1)),
                "{ms} ms"
            );
        }
        assert_eq!(measured.unmerged.notes, 2);
        assert_eq!(measured.unmerged_breakdown, Breakdown::default());
        // まとめで消えた境目は、立ち上げ直した所の 1 か所
        assert!(
            matches!(measured.lost[..], [time] if (0.65..0.80).contains(&time)),
            "{:?}",
            measured.lost
        );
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
        assert_eq!(measured.unmerged, score(1, 2));
        let lines = report_lines(&measured);
        for line in [
            "今の解析の F 値: 0.500",
            "まとめる前の F 値: 0.500",
            "お手本の解析の F 値: 0.500",
        ] {
            assert!(lines.iter().any(|found| found == line), "{line}: {lines:?}");
        }
    }

    /// 消えた境目の時刻は、切り落とさずに別に解析した、まとめる前の 2 つ目の音符の開始と同じになる (頭を 4 ms
    /// 切り落とすと、時刻が変わる入力)。
    #[test]
    fn the_lost_boundaries_come_from_the_uncut_run() {
        let settings = merging_every_onset();
        let clean = reattacked();
        let separated = delayed(&clean, 49);
        let uncut = analyze_reference_vocal_with(
            &separated,
            1,
            VOICE_RATE,
            &Pyin::new(),
            &settings,
            &NoProgress,
        );
        let start = uncut.and_then(|details| details.unmerged.get(1).map(|note| note.src.start.0));
        assert!(start.is_some(), "まとめる前は 2 音");
        let expected: Vec<f64> = start
            .into_iter()
            .map(|frame| frame as f64 / 16_000.0)
            .collect();

        let measured = measure(
            input(&clean, VOICE_RATE, 1),
            input(&separated, VOICE_RATE, 1),
            &settings,
        );

        assert_eq!(measured.map(|measured| measured.lost), Ok(expected));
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

        let (result, lines) = run_lines(&[&inputs.clean, &inputs.separated, "--onset-min", "1"]);

        assert_eq!(result, Ok(()));
        assert_eq!(
            lines,
            [
                "正解の音符: 2 個",
                "今の解析の音符: 4 個 (比 2.000)",
                "今の解析の F 値: 0.667",
                "まとめる前の音符: 3 個 (比 1.500)",
                "まとめる前の F 値: 0.800",
                "お手本の解析の音符: 2 個 (比 1.000)",
                "お手本の解析の F 値: 1.000",
                "中央を残す処理: かけた",
                "音量の差: 0.2 dB",
                "まとめる前の余分な境目: 1 個",
                "  接する同じ高さ: 0 個 (候補あり 0 個)",
                "  接する違う高さ: 0 個 (候補あり 0 個)",
                "  短い無声の隙間: 1 個 (候補あり 0 個)",
                "  その他: 0 個 (候補あり 0 個)",
                "お手本の解析の余分な境目: 0 個",
                "  接する同じ高さ: 0 個 (候補あり 0 個)",
                "  接する違う高さ: 0 個 (候補あり 0 個)",
                "  短い無声の隙間: 0 個 (候補あり 0 個)",
                "  その他: 0 個 (候補あり 0 個)",
                "頭を 0 ms 切り落とす: 数の比 1.000、F 値の差 +0.3333",
                "頭を 1 ms 切り落とす: 数の比 1.000、F 値の差 +0.3333",
                "頭を 2 ms 切り落とす: 数の比 1.000、F 値の差 +0.3333",
                "頭を 3 ms 切り落とす: 数の比 1.000、F 値の差 +0.3333",
                "頭を 4 ms 切り落とす: 数の比 1.000、F 値の差 +0.3333",
                "F 値の差の平均: +0.3333",
                "音符の数が 5 回とも正解の 1.2 倍以下: 満たす",
                "F 値の差の平均が -0.01 以上: 満たす",
                // 消えた隙間の境目の近くに、正解の音符の開始はない
                "まとめで消えた境目: 0 か所",
            ]
        );
        assert_eq!(contents(inputs.dir.path()), before);

        // 引数なし (製品の値) では、隙間の境目に候補があり、まとまらない
        let (result, lines) = run_lines(&[&inputs.clean, &inputs.separated]);
        assert_eq!(result, Ok(()));
        for line in [
            "お手本の解析の音符: 3 個 (比 1.500)",
            "  短い無声の隙間: 1 個 (候補あり 1 個)",
            "音符の数が 5 回とも正解の 1.2 倍以下: 満たさない",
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
                vec![clean, separated, "--gap-ms", "1", "--gap-ms", "1"],
                "5 番目の引数",
            ),
            (vec![clean, separated, "--gap-ms"], "3 番目の引数"),
            (
                vec![clean, separated, "--gap-ms", "himitsu"],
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
