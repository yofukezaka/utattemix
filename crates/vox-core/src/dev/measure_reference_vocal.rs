//! 手元の曲でお手本の解析を測るコマンド `measure_reference_vocal` の本体 (f227)。
//! `examples/measure_reference_vocal.rs` は `run` を呼ぶだけである。
//!
//! 分離する前のきれいな声を今の解析にかけたものを正解とし、分離した声の、今の解析、まとめる前の音符、
//! お手本の解析を、音符の数と F 値で比べる。 あわせて、余分に切れた境目の内訳と、中央を残す処理を出す。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない。

use std::io::Write;
use std::path::Path;

use vox_analysis::{
    AnalyzedNote, CenterFocus, Pyin, ReferenceSettings, analyze_reference_vocal_with, analyze_vocal,
};
use vox_io::AudioFormat;

use super::measure_analysis::{Audio, load, load_interleaved, unfinished, write_lines};
use super::shift_vocal::NoProgress;
use super::timing_correction::finite;
use crate::analyze_job::to_mono;

/// 使い方の文。
const USAGE: &str = "使い方: measure_reference_vocal <きれいな声> <分離した声> [オプション]...";

/// 合う組とみなす、開始の差の上限 (ms。 ちょうどを含む)。
const MATCH_START_MS: i128 = 50;
/// 合う組とみなす、中心音高の差の上限 (セント。 ちょうどを含む)。
const MATCH_CENTS: f64 = 50.0;
/// 内訳で、ほぼ同じ高さとみなす差の上限 (セント。 ちょうどを含む)。
const SAME_PITCH_CENTS: f64 = 50.0;
/// 内訳で、短いとみなす音符と隙間の長さの上限 (ms。 ちょうどを含む)。 まとめの規則より広くとり、規則の上限で
/// 漏れたものも種類が分かるようにする。
const SHORT_MS: u64 = 100;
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

/// 測定の結果。
#[derive(Debug, Clone, Copy)]
struct Measurement {
    truth: usize,
    current: Score,
    unmerged: Score,
    reference: Score,
    center: CenterFocus,
    unmerged_breakdown: Breakdown,
    reference_breakdown: Breakdown,
}

/// 開始が 50 ms 以内で、中心音高が 50 セント以内か。 時刻は整数のまま比べる。
fn matches(truth: &AnalyzedNote, truth_rate: u32, result: &AnalyzedNote, result_rate: u32) -> bool {
    let (truth_rate, result_rate) = (i128::from(truth_rate), i128::from(result_rate));
    let difference = (i128::from(truth.src.start.0) * result_rate
        - i128::from(result.src.start.0) * truth_rate)
        .abs();
    difference * 1000 <= MATCH_START_MS * truth_rate * result_rate
        && (truth.center.0 - result.center.0).abs() <= MATCH_CENTS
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

/// F 値の文。 正解と結果の両方が 0 個なら `—`。
fn f_value_text(truth: usize, score: Score) -> String {
    let total = truth + score.notes;
    if total == 0 {
        return "—".to_string();
    }
    format!("{:.3}", 2.0 * score.matched as f64 / total as f64)
}

/// 音符の数が正解の 1.2 倍以下か。 正解と結果の両方が 0 個なら判定できない。
fn count_verdict(truth: usize, reference: usize) -> Verdict {
    if truth == 0 && reference == 0 {
        return Verdict::Unknown;
    }
    Verdict::of(reference * 10 <= truth * 12)
}

/// お手本の解析の F 値が、今の解析より下がらないか。 どちらかの F 値がなければ判定できない。
fn f_verdict(truth: usize, current: Score, reference: Score) -> Verdict {
    let current_total = (truth + current.notes) as u128;
    let reference_total = (truth + reference.notes) as u128;
    if current_total == 0 || reference_total == 0 {
        return Verdict::Unknown;
    }
    // 2 × 組の数 ÷ 和 の比較を、たすき掛けにする
    Verdict::of(
        reference.matched as u128 * current_total >= current.matched as u128 * reference_total,
    )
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
    let ratio = if truth == 0 {
        "—".to_string()
    } else {
        format!("{:.3}", notes as f64 / truth as f64)
    };
    format!("{label}の音符: {notes} 個 (比 {ratio})")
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

/// 測定の結果の行。
fn report_lines(measurement: &Measurement) -> Vec<String> {
    let truth = measurement.truth;
    let mut lines = vec![format!("正解の音符: {truth} 個")];
    for (label, score) in [
        ("今の解析", measurement.current),
        ("まとめる前", measurement.unmerged),
        ("お手本の解析", measurement.reference),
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
    lines.push(format!(
        "音符の数が正解の 1.2 倍以下: {}",
        count_verdict(truth, measurement.reference.notes).text()
    ));
    lines.push(format!(
        "F 値が今の解析より下がらない: {}",
        f_verdict(truth, measurement.current, measurement.reference).text()
    ));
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

/// きれいな声と分離した声を解析して、比べる。
fn measure(
    clean: &Audio,
    separated: &[f32],
    format: AudioFormat,
    settings: &ReferenceSettings,
) -> Result<Measurement, String> {
    let analyze = |mono: &[f32], sample_rate: u32| {
        analyze_vocal(mono, sample_rate, &Pyin::new(), &NoProgress).ok_or_else(unfinished)
    };
    let truth = analyze(&clean.mono, clean.sample_rate)?.notes;
    let rate = format.sample_rate;
    let current = analyze(&to_mono(separated, format.channels), rate)?.notes;
    let details = analyze_reference_vocal_with(
        separated,
        format.channels,
        rate,
        &Pyin::new(),
        settings,
        &NoProgress,
    )
    .ok_or_else(unfinished)?;

    let truth = Voice {
        notes: &truth,
        sample_rate: clean.sample_rate,
    };
    let score = |notes: &[AnalyzedNote]| Score {
        notes: notes.len(),
        matched: matched_count(
            truth,
            Voice {
                notes,
                sample_rate: rate,
            },
        ),
    };
    let breakdown_of = |notes: &[AnalyzedNote]| {
        let result = Voice {
            notes,
            sample_rate: rate,
        };
        breakdown(truth, result, &|previous, next| {
            details.has_onset_between(previous, next)
        })
    };
    Ok(Measurement {
        truth: truth.notes.len(),
        current: score(&current),
        unmerged: score(&details.unmerged),
        reference: score(&details.output.notes),
        center: details.center,
        unmerged_breakdown: breakdown_of(&details.unmerged),
        reference_breakdown: breakdown_of(&details.output.notes),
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
    let clean = load(1, clean_path)?;
    let (separated, format) = load_interleaved(2, Path::new(separated_path))?;
    let measurement = measure(&clean, &separated, format, &settings)?;
    write_lines(out, &report_lines(&measurement))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    use vox_analysis::MergeRules;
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

    #[test]
    fn the_count_passes_up_to_one_point_two_times_the_truth() {
        assert_eq!(count_verdict(10, 12), Verdict::Met);
        assert_eq!(count_verdict(10, 13), Verdict::NotMet);
        assert_eq!(count_verdict(0, 1), Verdict::NotMet);
        assert_eq!(count_verdict(0, 0), Verdict::Unknown);
    }

    #[test]
    fn the_f_value_passes_unless_it_falls() {
        // どちらも 0.500
        assert_eq!(f_verdict(10, score(5, 10), score(6, 14)), Verdict::Met);
        assert_eq!(f_verdict(10, score(5, 10), score(5, 14)), Verdict::NotMet);
        assert_eq!(f_verdict(10, score(5, 10), score(6, 13)), Verdict::Met);
        assert_eq!(f_verdict(0, score(0, 0), score(0, 1)), Verdict::Unknown);
        assert_eq!(f_verdict(0, score(0, 1), score(0, 0)), Verdict::Unknown);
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
            truth: 100,
            current: score(78, 140),
            unmerged: score(78, 138),
            reference: score(78, 115),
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
                "音符の数が正解の 1.2 倍以下: 満たす",
                "F 値が今の解析より下がらない: 満たす",
            ]
        );
    }

    #[test]
    fn the_lines_show_missing_values_and_failures() {
        let measurement = |truth, reference, center| Measurement {
            truth,
            current: score(0, 0),
            unmerged: score(0, 0),
            reference,
            center,
            unmerged_breakdown: Breakdown::default(),
            reference_breakdown: Breakdown::default(),
        };
        let off = |drop_db| CenterFocus {
            applied: false,
            drop_db,
        };
        let empty = report_lines(&measurement(0, score(0, 0), off(None)));
        for line in [
            "今の解析の音符: 0 個 (比 —)",
            "今の解析の F 値: —",
            "中央を残す処理: かけない",
            "音量の差: —",
            "音符の数が正解の 1.2 倍以下: 判定できない",
            "F 値が今の解析より下がらない: 判定できない",
        ] {
            assert!(empty.iter().any(|found| found == line), "{line}: {empty:?}");
        }
        let worse = Measurement {
            current: score(5, 10),
            ..measurement(10, score(5, 13), off(Some(f64::INFINITY)))
        };
        let lines = report_lines(&worse);
        for line in [
            "音量の差: 無限大",
            "音符の数が正解の 1.2 倍以下: 満たさない",
            "F 値が今の解析より下がらない: 満たさない",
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
                "音符の数が正解の 1.2 倍以下: 満たす",
                "F 値が今の解析より下がらない: 満たす",
            ]
        );
        assert_eq!(contents(inputs.dir.path()), before);

        // 引数なし (製品の値) では、隙間の境目に候補があり、まとまらない
        let (result, lines) = run_lines(&[&inputs.clean, &inputs.separated]);
        assert_eq!(result, Ok(()));
        for line in [
            "お手本の解析の音符: 3 個 (比 1.500)",
            "  短い無声の隙間: 1 個 (候補あり 1 個)",
            "音符の数が正解の 1.2 倍以下: 満たさない",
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
