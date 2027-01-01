//! 手元の曲で歌どうしの対応を測るコマンド `measure_note_matching` の本体 (f237)。
//! `examples/measure_note_matching.rs` は `run` を呼ぶだけである。
//!
//! お手本にする歌声はお手本の解析 (`analyze_reference_vocal`)、自分の歌はモノラルにして `analyze_vocal` で
//! 音符に分け、解析したままの音符で対応 (`match_notes`) を求める。 お手本の時刻は、点の列があればそれで直してから、
//! ずらす秒を足す。 正しい相手の下書きを計算の結果を見ずに作るため、`--notes` では対応を求めず、音符の一覧だけを
//! 出す。 合否は f237 の `### 合否`。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない。

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use vox_analysis::{
    AnalyzedNote, MatchRule, MatchedGroup, NoteMatching, NoteToMatch, OwnNoteToMatch, Pyin,
    TransposeEstimate, TransposeNote, analyze_reference_vocal, analyze_vocal,
    estimate_transpose_semitones, match_notes,
};
use vox_model::Seconds;

use super::measure_analysis::{load_interleaved, timed, unfinished, write_lines};
use super::measure_transpose::{signed, transpose_notes, without_zero_sign};
use super::shift_vocal::NoProgress;
use crate::analyze_job::to_mono;

/// 使い方の文。
const USAGE: &str = "使い方: measure_note_matching <お手本にする歌声> <自分の歌> <ずらす秒> <移調量> [--points <点の列>] [--notes]";

/// 移調量の指定の範囲 (半音)。
const TRANSPOSE_RANGE: std::ops::RangeInclusive<i32> = -24..=24;

/// お手本の時刻を直す対応。 点の列で直してから、ずらす秒を足す。
struct TimeMap {
    shift: f64,
    /// (原曲の秒, 対応した後の秒)。 空か 2 点以上で、両方が点ごとに増える。
    points: Vec<(f64, f64)>,
}

impl TimeMap {
    /// 直した後の時刻。 点の間は直線、外は端の区間の傾きで直す。
    fn apply(&self, time: f64) -> f64 {
        let mut segments = self.points.windows(2);
        let last = segments.clone().next_back();
        let mapped = match segments
            .find(|pair| pair.last().is_some_and(|&(end, _)| time <= end))
            .or(last)
        {
            Some(&[(from, to), (next_from, next_to)]) => {
                to + (time - from) * (next_to - to) / (next_from - from)
            }
            _ => time,
        };
        mapped + self.shift
    }
}

/// 移調量の指定。
#[derive(Debug, Clone, Copy)]
enum TransposeRequest {
    Estimate,
    /// `None` は「なし」。
    Given(Option<i32>),
}

/// 使う移調量と、その決め方。
#[derive(Debug, Clone, Copy)]
enum Transpose {
    Estimated { semitones: i32, confident: bool },
    Unestimable,
    Given(Option<i32>),
}

impl Transpose {
    fn semitones(self) -> Option<i32> {
        match self {
            Transpose::Estimated { semitones, .. } => Some(semitones),
            Transpose::Unestimable => None,
            Transpose::Given(semitones) => semitones,
        }
    }
}

/// 読み取った引数。
struct Arguments<'a> {
    reference: &'a str,
    own: &'a str,
    reference_time: TimeMap,
    transpose: TransposeRequest,
    notes_only: bool,
}

/// 引数を読み取る。 文には、引数の文字列を入れない。
fn parse_arguments(args: &[String]) -> Result<Arguments<'_>, String> {
    let [reference, own, shift, transpose, options @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let shift = finite(shift).ok_or("3 番目の引数: 有限の数にしてください")?;
    let transpose = parse_transpose(transpose)
        .ok_or("4 番目の引数: auto、none、-24〜24 の整数のどれかにしてください")?;

    let mut points = None;
    let mut notes_only = false;
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match option.as_str() {
            "--points" if points.is_none() => {
                points = Some(options.next().and_then(|text| parse_points(text)).ok_or(
                    "点の列は、2 点以上の <原曲の秒>:<対応した後の秒> を , で区切り、両方が点ごとに増える有限の数にしてください",
                )?);
            }
            "--notes" if !notes_only => notes_only = true,
            "--points" | "--notes" => {
                return Err("同じオプションは 1 回だけ指定できます".to_string());
            }
            _ => return Err(USAGE.to_string()),
        }
    }

    Ok(Arguments {
        reference,
        own,
        reference_time: TimeMap {
            shift,
            points: points.unwrap_or_default(),
        },
        transpose,
        notes_only,
    })
}

/// 有限の数。
fn finite(text: &str) -> Option<f64> {
    text.parse().ok().filter(|value: &f64| value.is_finite())
}

fn parse_transpose(text: &str) -> Option<TransposeRequest> {
    match text {
        "auto" => Some(TransposeRequest::Estimate),
        "none" => Some(TransposeRequest::Given(None)),
        _ => text
            .parse()
            .ok()
            .filter(|semitones| TRANSPOSE_RANGE.contains(semitones))
            .map(|semitones| TransposeRequest::Given(Some(semitones))),
    }
}

fn parse_points(text: &str) -> Option<Vec<(f64, f64)>> {
    let points = text
        .split(',')
        .map(|pair| {
            let (source, mapped) = pair.split_once(':')?;
            Some((finite(source)?, finite(mapped)?))
        })
        .collect::<Option<Vec<_>>>()?;
    let increasing = points
        .windows(2)
        .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1);
    (points.len() >= 2 && increasing).then_some(points)
}

/// 解析の音符を、時刻を `time` で直した、対応を求める音符にする。 `sample_rate` は、その音声のサンプルレート。
fn notes_to_match(notes: &[AnalyzedNote], sample_rate: u32, time: &TimeMap) -> Vec<NoteToMatch> {
    let seconds = |frame: u64| Seconds(time.apply(frame as f64 / f64::from(sample_rate)));
    notes
        .iter()
        .map(|note| NoteToMatch {
            start: seconds(note.src.start.0),
            end: seconds(note.src.end.0),
            center: note.center,
        })
        .collect()
}

/// 秒の小数第 3 位の文。 丸めて 0 になる負の時刻には、符号を付けない。
fn time_text(seconds: f64) -> String {
    without_zero_sign(format!("{seconds:.3}"))
}

/// 音符の数と、使う移調量の行。
fn head_lines(reference_count: usize, own_count: usize, transpose: Transpose) -> Vec<String> {
    let used = match transpose {
        Transpose::Estimated {
            semitones,
            confident,
        } => {
            let confidence = if confident {
                "自信あり"
            } else {
                "自信なし"
            };
            format!("{} 半音 (推定、{confidence})", signed(semitones))
        }
        Transpose::Unestimable => "なし (推定できない)".to_string(),
        Transpose::Given(Some(semitones)) => format!("{} 半音 (指定)", signed(semitones)),
        Transpose::Given(None) => "なし (指定)".to_string(),
    };
    vec![
        format!("お手本の音符: {reference_count} 個"),
        format!("自分の歌の音符: {own_count} 個"),
        format!("使った移調量: {used}"),
    ]
}

/// `--notes` の行。 お手本の時刻は直した後で、高さは移調する前。
fn note_lines(reference: &[NoteToMatch], own: &[NoteToMatch], transpose: Transpose) -> Vec<String> {
    let line = |name: &str, (number, note): (usize, &NoteToMatch)| {
        format!(
            "{name} {number}: {} 〜 {} 秒、{:.1} セント",
            time_text(note.start.0),
            time_text(note.end.0),
            note.center.0
        )
    };
    let mut lines = head_lines(reference.len(), own.len(), transpose);
    lines.extend((1..).zip(reference).map(|note| line("お手本", note)));
    lines.extend((1..).zip(own).map(|note| line("自分", note)));
    lines
}

/// 対応の結果の行。 `reference_sources` は `reference` と同じ順の、元音源での長さを持つ音符。
fn report_lines(
    own: &[NoteToMatch],
    reference: &[NoteToMatch],
    reference_sources: &[TransposeNote],
    transpose: Transpose,
    matching: &NoteMatching,
    time: Duration,
) -> Vec<String> {
    let groups = &matching.groups;
    // 組の数を、自分の音符とお手本の音符がそれぞれ 2 個以上かで数える
    let count = |own_many: bool, reference_many: bool| {
        groups
            .iter()
            .filter(|group| {
                (group.own.len() > 1) == own_many && (group.reference.len() > 1) == reference_many
            })
            .count()
    };
    let matched_own: usize = groups.iter().map(|group| group.own.len()).sum();
    let matched_reference: usize = groups.iter().map(|group| group.reference.len()).sum();

    let mut lines = head_lines(reference.len(), own.len(), transpose);
    lines.extend([
        format!("1 対 1 の組: {}", count(false, false)),
        format!("1 対多の組: {}", count(false, true)),
        format!("多対 1 の組: {}", count(true, false)),
        format!("対応なしの自分の音符: {} 個", own.len() - matched_own),
        format!(
            "対応なしのお手本の音符: {} 個",
            reference.len() - matched_reference
        ),
        format!("計算の時間: {:.3} ms", time.as_secs_f64() * 1000.0),
    ]);
    for (index, note) in own.iter().enumerate() {
        let partner = groups
            .iter()
            .find(|group| group.own.contains(&index))
            .map_or("対応なし".to_string(), |group| {
                partner_text(
                    group,
                    *note,
                    own,
                    reference,
                    reference_sources,
                    transpose.semitones(),
                )
            });
        lines.push(format!(
            "自分 {} ({} 秒、{:.1} セント): {partner}",
            index + 1,
            time_text(note.start.0),
            note.center.0
        ));
    }
    lines
}

/// 組の相手と、差の文。 時間の差は組の最初の音符どうし、高さの差は `note` と、組のお手本の音符の
/// 元音源での長さで重みを付けた平均の高さで見る (design doc の `### 契約: 差`)。
fn partner_text(
    group: &MatchedGroup,
    note: NoteToMatch,
    own: &[NoteToMatch],
    reference: &[NoteToMatch],
    reference_sources: &[TransposeNote],
    semitones: Option<i32>,
) -> String {
    let numbers: Vec<String> = group
        .reference
        .iter()
        .map(|&index| (index + 1).to_string())
        .collect();
    let own_start = own[group.own[0]].start.0;
    let reference_start = reference[group.reference[0]].start.0;
    let mut text = format!(
        "お手本 {} ({} 秒)、時間の差 {} ms",
        numbers.join(", "),
        time_text(reference_start),
        without_zero_sign(format!("{:+.0}", (own_start - reference_start) * 1000.0))
    );
    if let Some(semitones) = semitones {
        let sources = group
            .reference
            .iter()
            .map(|&index| reference_sources[index]);
        let total: f64 = sources.clone().map(|source| source.seconds).sum();
        let mean = sources
            .map(|source| source.center.0 * source.seconds)
            .sum::<f64>()
            / total;
        let difference = note.center.0 - (mean + f64::from(semitones) * 100.0);
        text.push_str(&format!(
            "、高さの差 {} セント",
            without_zero_sign(format!("{difference:+.1}"))
        ));
    }
    text
}

/// 測定のコマンドを実行する。 `args` はプログラム名を除いた引数
/// (`<お手本にする歌声> <自分の歌> <ずらす秒> <移調量> [--points <点の列>] [--notes]`)。
/// 結果は `out` に 1 行 1 項目で書く。
///
/// 引数と両方の入力を確かめてから測るので、引数と入力の誤りでは何も書かない。
///
/// # Errors
///
/// 引数の数や値が違う、入力を読めない、音声が空、サンプルレートが解析の範囲 (8000 Hz 以上 384000 Hz 以下)
/// の外、結果を書けないとき。 文にはファイル名・パス・引数の文字列を入れない。
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let arguments = parse_arguments(args)?;
    let (reference_samples, reference_format) =
        load_interleaved(1, Path::new(arguments.reference))?;
    let (own_samples, own_format) = load_interleaved(2, Path::new(arguments.own))?;

    let reference = analyze_reference_vocal(
        &reference_samples,
        reference_format.channels,
        reference_format.sample_rate,
        &Pyin::new(),
        &NoProgress,
    )
    .ok_or_else(unfinished)?;
    let own = analyze_vocal(
        &to_mono(&own_samples, own_format.channels),
        own_format.sample_rate,
        &Pyin::new(),
        &NoProgress,
    )
    .ok_or_else(unfinished)?;

    // 推定と、差の平均の重みには、元音源での長さを使う
    let reference_sources = transpose_notes(&reference.notes, reference_format.sample_rate);
    let transpose = match arguments.transpose {
        TransposeRequest::Estimate => {
            let own_sources = transpose_notes(&own.notes, own_format.sample_rate);
            match estimate_transpose_semitones(&reference_sources, &own_sources) {
                TransposeEstimate::Estimated {
                    semitones,
                    confident,
                    ..
                } => Transpose::Estimated {
                    semitones,
                    confident,
                },
                TransposeEstimate::TooFewNotes => Transpose::Unestimable,
            }
        }
        TransposeRequest::Given(semitones) => Transpose::Given(semitones),
    };
    let reference = notes_to_match(
        &reference.notes,
        reference_format.sample_rate,
        &arguments.reference_time,
    );
    let unchanged = TimeMap {
        shift: 0.0,
        points: Vec::new(),
    };
    let own = notes_to_match(&own.notes, own_format.sample_rate, &unchanged);

    if arguments.notes_only {
        return write_lines(out, &note_lines(&reference, &own, transpose));
    }
    let entries: Vec<OwnNoteToMatch> = own
        .iter()
        .map(|&note| OwnNoteToMatch {
            note,
            rule: MatchRule::Automatic,
        })
        .collect();
    // 解析したままの音符で測るので、使えない音符はない。
    let marked: Vec<Option<NoteToMatch>> = reference.iter().copied().map(Some).collect();
    let (matching, time) = timed(|| match_notes(&entries, &marked, transpose.semitones()));
    write_lines(
        out,
        &report_lines(
            &own,
            &reference,
            &reference_sources,
            transpose,
            &matching,
            time,
        ),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    use vox_analysis::MatchedGroup;
    use vox_model::{Cents, Seconds, SourceFrame, SourceRange};
    use vox_testkit::{SynthNote, TempDir, note_sequence, wav_f32};

    use super::*;

    const USAGE_LINE: &str = "使い方: measure_note_matching <お手本にする歌声> <自分の歌> <ずらす秒> <移調量> [--points <点の列>] [--notes]";
    /// 旋律の、6000 セントからの高さ。
    const STEPS: [f64; 24] = [
        0.0, 200.0, 400.0, 400.0, 200.0, 0.0, 700.0, 700.0, 900.0, 700.0, 400.0, 200.0, 0.0, 0.0,
        200.0, 400.0, 500.0, 400.0, 200.0, 0.0, -500.0, -300.0, 0.0, 0.0,
    ];
    const NOTE_SECONDS: f64 = 0.25;
    const GAP_SECONDS: f64 = 0.05;
    const REFERENCE_RATE: u32 = 16_000;
    const OWN_RATE: u32 = 22_050;

    /// (始まり, 高さ) の音符。 長さは 0.2 秒。
    fn note(start: f64, cents: f64) -> NoteToMatch {
        NoteToMatch {
            start: Seconds(start),
            end: Seconds(start + 0.2),
            center: Cents(cents),
        }
    }

    fn group(own: &[usize], reference: &[usize]) -> MatchedGroup {
        MatchedGroup {
            own: own.to_vec(),
            reference: reference.to_vec(),
            manual: false,
        }
    }

    #[test]
    fn the_lines_follow_the_given_order_and_words() {
        let reference = [
            note(10.1, 6000.0),
            note(10.6, 6100.0),
            note(10.8, 6300.0),
            note(11.6, 6500.0),
            note(13.0, 6500.0),
            note(14.0, 6000.0),
        ];
        // 元音源での長さ。 2 番目と 3 番目は違い、直した後の長さ (どちらも 0.2 秒) とも違う
        let sources: Vec<TransposeNote> = reference
            .iter()
            .zip([0.4, 0.1, 0.3, 0.4, 0.4, 0.4])
            .map(|(note, seconds)| TransposeNote {
                center: note.center,
                seconds,
            })
            .collect();
        let own = [
            note(10.123, 5712.0),
            note(10.623, 5912.0),
            note(11.58, 6150.0),
            note(11.8, 6199.96),
            note(12.5, 6400.0),
            note(12.999_6, 6200.0),
        ];
        let matching = NoteMatching {
            groups: vec![
                group(&[0], &[0]),
                group(&[1], &[1, 2]),
                group(&[2, 3], &[3]),
                group(&[5], &[4]),
            ],
        };
        let lines = |transpose| {
            report_lines(
                &own,
                &reference,
                &sources,
                transpose,
                &matching,
                Duration::from_micros(123),
            )
        };

        assert_eq!(
            lines(Transpose::Estimated {
                semitones: -3,
                confident: true,
            }),
            [
                "お手本の音符: 6 個",
                "自分の歌の音符: 6 個",
                "使った移調量: -3 半音 (推定、自信あり)",
                "1 対 1 の組: 2",
                "1 対多の組: 1",
                "多対 1 の組: 1",
                "対応なしの自分の音符: 1 個",
                "対応なしのお手本の音符: 1 個",
                "計算の時間: 0.123 ms",
                "自分 1 (10.123 秒、5712.0 セント): お手本 1 (10.100 秒)、時間の差 +23 ms、高さの差 +12.0 セント",
                "自分 2 (10.623 秒、5912.0 セント): お手本 2, 3 (10.600 秒)、時間の差 +23 ms、高さの差 -38.0 セント",
                "自分 3 (11.580 秒、6150.0 セント): お手本 4 (11.600 秒)、時間の差 -20 ms、高さの差 -50.0 セント",
                "自分 4 (11.800 秒、6200.0 セント): お手本 4 (11.600 秒)、時間の差 -20 ms、高さの差 0.0 セント",
                "自分 5 (12.500 秒、6400.0 セント): 対応なし",
                "自分 6 (13.000 秒、6200.0 セント): お手本 5 (13.000 秒)、時間の差 0 ms、高さの差 0.0 セント",
            ]
        );

        for (transpose, expected) in [
            (
                Transpose::Estimated {
                    semitones: 4,
                    confident: false,
                },
                "使った移調量: +4 半音 (推定、自信なし)",
            ),
            (Transpose::Given(Some(0)), "使った移調量: 0 半音 (指定)"),
            (Transpose::Given(None), "使った移調量: なし (指定)"),
            (Transpose::Unestimable, "使った移調量: なし (推定できない)"),
        ] {
            let found = lines(transpose);
            assert_eq!(found.get(2).map(String::as_str), Some(expected));
        }

        // 移調量が「なし」なら、高さの差を出さない
        for transpose in [Transpose::Given(None), Transpose::Unestimable] {
            let found = lines(transpose);
            assert_eq!(
                found.get(10).map(String::as_str),
                Some("自分 2 (10.623 秒、5912.0 セント): お手本 2, 3 (10.600 秒)、時間の差 +23 ms")
            );
            assert!(
                found.iter().all(|line| !line.contains("高さの差")),
                "{found:?}"
            );
        }
    }

    #[test]
    fn points_move_the_reference() {
        let map = TimeMap {
            shift: 0.5,
            points: vec![(10.0, 10.0), (20.0, 22.0), (30.0, 31.0)],
        };
        for (time, expected) in [
            (10.0, 10.5),
            (15.0, 16.5),
            (20.0, 22.5),
            (25.0, 27.0),
            (30.0, 31.5),
            (5.0, 4.5),
            (40.0, 40.5),
        ] {
            let moved = map.apply(time);
            assert!((moved - expected).abs() < 1e-9, "{time}: {moved}");
        }
        let without_points = TimeMap {
            shift: -1.5,
            points: Vec::new(),
        };
        let moved = without_points.apply(10.0);
        assert!((moved - 8.5).abs() < 1e-9, "{moved}");
    }

    /// (始まり, 終わり, 高さ) の音符。
    fn span(start: f64, end: f64, cents: f64) -> NoteToMatch {
        NoteToMatch {
            start: Seconds(start),
            end: Seconds(end),
            center: Cents(cents),
        }
    }

    /// お手本の時刻は直した後の値をそのまま出し、高さは移調量を当てない。
    #[test]
    fn the_note_lines_show_each_note_before_transposing() {
        let reference = [span(10.1, 10.5, 6000.0), span(10.6, 11.25, 6200.0)];
        let own = [span(10.123, 10.52, 5712.0)];

        assert_eq!(
            note_lines(&reference, &own, Transpose::Given(Some(-3))),
            [
                "お手本の音符: 2 個",
                "自分の歌の音符: 1 個",
                "使った移調量: -3 半音 (指定)",
                "お手本 1: 10.100 〜 10.500 秒、6000.0 セント",
                "お手本 2: 10.600 〜 11.250 秒、6200.0 セント",
                "自分 1: 10.123 〜 10.520 秒、5712.0 セント",
            ]
        );
    }

    /// 始まりと終わりの両方を、点の列で直してから、ずらす秒を足す。
    #[test]
    fn both_ends_of_a_note_are_moved() {
        let analyzed = AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(16_000),
                end: SourceFrame(24_000),
            },
            center: Cents(6000.0),
            confidence: 1.0,
            tags: BTreeSet::new(),
        };
        let time = TimeMap {
            shift: 0.5,
            points: vec![(0.0, 0.0), (10.0, 20.0)],
        };

        assert_eq!(
            notes_to_match(&[analyzed], 16_000, &time),
            [span(2.5, 3.5, 6000.0)]
        );
    }

    /// 丸めて 0 になる負の時刻には、符号を付けない。
    #[test]
    fn a_time_that_rounds_to_zero_has_no_sign() {
        let reference = [span(-0.000_4, -0.000_1, 6000.0)];
        let own = [span(-0.000_3, -0.000_2, 6000.0), span(-1.5, -0.25, 6100.0)];

        assert_eq!(
            note_lines(&reference, &own, Transpose::Given(None))
                .iter()
                .skip(3)
                .collect::<Vec<_>>(),
            [
                "お手本 1: 0.000 〜 0.000 秒、6000.0 セント",
                "自分 1: 0.000 〜 0.000 秒、6000.0 セント",
                "自分 2: -1.500 〜 -0.250 秒、6100.0 セント",
            ]
        );

        let sources = [TransposeNote {
            center: Cents(6000.0),
            seconds: 0.3,
        }];
        let matching = NoteMatching {
            groups: vec![group(&[0], &[0])],
        };
        assert_eq!(
            report_lines(
                &own,
                &reference,
                &sources,
                Transpose::Given(None),
                &matching,
                Duration::ZERO,
            )
            .iter()
            .skip(9)
            .collect::<Vec<_>>(),
            [
                "自分 1 (0.000 秒、6000.0 セント): お手本 1 (0.000 秒)、時間の差 0 ms",
                "自分 2 (-1.500 秒、6100.0 セント): 対応なし",
            ]
        );
    }

    /// `STEPS` の旋律に `shift` セントを足し、`delay` 秒遅らせて歌ったモノラルの声。
    fn melody(sample_rate: u32, shift: f64, delay: f64) -> Vec<f32> {
        let period = NOTE_SECONDS + GAP_SECONDS;
        let notes: Vec<SynthNote> = STEPS
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let start = delay + GAP_SECONDS + index as f64 * period;
                SynthNote {
                    start,
                    end: start + NOTE_SECONDS,
                    cents: 6000.0 + step + shift,
                }
            })
            .collect();
        note_sequence(
            sample_rate,
            delay + GAP_SECONDS + STEPS.len() as f64 * period,
            &notes,
        )
    }

    fn write_wav(path: &Path, channels: u16, sample_rate: u32, samples: &[f32]) -> String {
        let written = fs::write(path, wav_f32(channels, sample_rate, samples));
        assert!(written.is_ok(), "WAV を書けない: {written:?}");
        let path = path.to_str();
        assert!(path.is_some(), "パスを文字列にできない");
        path.unwrap_or_default().to_string()
    }

    /// 特徴のある名前のフォルダに置いた、ステレオのお手本とモノラルの自分の歌。
    struct Inputs {
        dir: TempDir,
        reference: String,
        own: String,
    }

    fn inputs(reference: &[f32], own: &[f32]) -> Inputs {
        let dir = TempDir::new("himitsu-folder");
        let stereo: Vec<f32> = reference.iter().flat_map(|&x| [x, x]).collect();
        let reference = write_wav(
            &dir.path().join("himitsu-otehon.wav"),
            2,
            REFERENCE_RATE,
            &stereo,
        );
        let own = write_wav(&dir.path().join("himitsu-jibun.wav"), 1, OWN_RATE, own);
        Inputs {
            dir,
            reference,
            own,
        }
    }

    /// フォルダの中の、ファイルの名前と中身。
    fn contents(folder: &Path) -> Vec<(OsString, Vec<u8>)> {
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

    /// `run` の結果と、書いた行。
    fn run_lines(args: &[&str]) -> (Result<(), String>, Vec<String>) {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let mut out = Vec::new();
        let result = run(&args, &mut out);
        let lines = String::from_utf8_lossy(&out)
            .lines()
            .map(ToString::to_string)
            .collect();
        (result, lines)
    }

    /// 出力に、ファイル名とパスが含まれないことを確かめる。
    fn assert_no_names(lines: &[String]) {
        let output = lines.join("\n");
        for name in ["himitsu", "folder", "otehon", "jibun", ".wav"] {
            assert!(!output.contains(name), "{name}: {output}");
        }
    }

    /// 24 音が順に 1 対 1 で結ばれた出力であることを確かめる。
    fn assert_all_pairs(lines: &[String], transpose_line: &str) {
        assert_eq!(
            lines.iter().take(8).collect::<Vec<_>>(),
            [
                "お手本の音符: 24 個",
                "自分の歌の音符: 24 個",
                transpose_line,
                "1 対 1 の組: 24",
                "1 対多の組: 0",
                "多対 1 の組: 0",
                "対応なしの自分の音符: 0 個",
                "対応なしのお手本の音符: 0 個",
            ],
            "{lines:?}"
        );
        assert!(
            lines
                .get(8)
                .is_some_and(|line| line.starts_with("計算の時間: ") && line.ends_with(" ms")),
            "{lines:?}"
        );
        assert_eq!(lines.len(), 9 + 24, "{lines:?}");
        for (number, line) in (1..).zip(lines.iter().skip(9)) {
            assert!(line.starts_with(&format!("自分 {number} (")), "{line}");
            assert!(line.contains(&format!("): お手本 {number} (")), "{line}");
        }
    }

    #[test]
    fn the_command_matches_two_files() {
        let inputs = inputs(
            &melody(REFERENCE_RATE, 0.0, 0.0),
            &melody(OWN_RATE, -300.0, 0.2),
        );
        let before = contents(inputs.dir.path());
        assert_eq!(before.len(), 2);
        let (reference, own) = (inputs.reference.as_str(), inputs.own.as_str());
        let run_ok = |rest: &[&str]| {
            let args: Vec<&str> = [reference, own].iter().chain(rest).copied().collect();
            let (result, lines) = run_lines(&args);
            assert_eq!(result, Ok(()), "{rest:?}");
            assert_eq!(contents(inputs.dir.path()), before, "{rest:?}");
            assert_no_names(&lines);
            lines
        };

        let estimated = "使った移調量: -3 半音 (推定、自信あり)";
        assert_all_pairs(&run_ok(&["0.2", "auto"]), estimated);
        assert_all_pairs(
            &run_ok(&["0.2", "auto", "--points", "0:0,10:10"]),
            estimated,
        );
        let without = run_ok(&["0.2", "none"]);
        assert_all_pairs(&without, "使った移調量: なし (指定)");

        let notes = run_ok(&["0.2", "auto", "--notes"]);
        assert_eq!(
            notes.iter().take(3).collect::<Vec<_>>(),
            ["お手本の音符: 24 個", "自分の歌の音符: 24 個", estimated,],
            "{notes:?}"
        );
        assert_eq!(notes.len(), 3 + 24 + 24, "{notes:?}");
        for (index, line) in notes.iter().skip(3).enumerate() {
            let name = if index < 24 {
                format!("お手本 {}: ", index + 1)
            } else {
                format!("自分 {}: ", index - 23)
            };
            assert!(line.starts_with(&name), "{name}: {line}");
            assert!(line.contains(" 〜 ") && line.contains(" 秒、"), "{line}");
            assert!(line.ends_with(" セント"), "{line}");
        }
        for word in ["対応", "組", "差"] {
            assert!(
                notes.iter().all(|line| !line.contains(word)),
                "{word}: {notes:?}"
            );
        }

        // 点の列で 0.2 秒ずらしても、ずらす秒と同じ時刻になる (`--notes` と順不同)
        assert_eq!(
            run_ok(&["0", "auto", "--notes", "--points", "0:0.2,10:10.2"]),
            notes
        );
    }

    #[test]
    fn bad_arguments_are_rejected_without_showing_them() {
        let inputs = inputs(&[0.0; 160], &[0.0; 160]);
        let missing = inputs.dir.path().join("himitsu-nai.wav");
        let missing = missing.to_str().unwrap_or_default();
        let (reference, own) = (inputs.reference.as_str(), inputs.own.as_str());
        let before = contents(inputs.dir.path());

        // 断られる引数と、誤りの文に含まれてはいけない、渡した文字列
        let rejected = |args: &[&str], secret: &str| {
            let (result, lines) = run_lines(args);
            assert!(result.is_err(), "{args:?}: {result:?}");
            assert_eq!(lines, Vec::<String>::new(), "{args:?}");
            let message = result.err().unwrap_or_default();
            assert!(!message.contains("himitsu"), "{message}");
            if !secret.is_empty() {
                assert!(!message.contains(secret), "{secret}: {message}");
            }
            message
        };

        for args in [
            vec![],
            vec![reference],
            vec![reference, own],
            vec![reference, own, "0"],
            vec![reference, own, "0", "auto", "himitsu-amari"],
            vec![reference, own, "0", "auto", "--himitsu"],
        ] {
            assert_eq!(rejected(&args, ""), USAGE_LINE);
        }
        for shift in ["nan", "inf", "abc"] {
            let message = rejected(&[reference, own, shift, "auto"], shift);
            assert!(message.starts_with("3 番目の引数: "), "{message}");
        }
        for transpose in ["25", "-25", "abc", "1.5"] {
            let message = rejected(&[reference, own, "0", transpose], transpose);
            assert!(message.starts_with("4 番目の引数: "), "{message}");
        }
        for points in [
            "3:3",
            "1:1,2:1",
            "1:3,2:2",
            "1:1,1:2",
            "3:1,2:2",
            "1:1,2",
            "1:1,2:x",
            "1:1:1,2:2",
            "nan:1,2:2",
            "1:1,2:inf",
            "1:1,2:2,",
        ] {
            rejected(&[reference, own, "0", "auto", "--points", points], points);
        }
        rejected(&[reference, own, "0", "auto", "--points"], "");
        rejected(&[reference, own, "0", "auto", "--notes", "--notes"], "");
        rejected(
            &[
                reference, own, "0", "auto", "--points", "1:1,2:2", "--points", "1:1,2:2",
            ],
            "1:1,2:2",
        );
        for (args, position) in [
            ([missing, own, "0", "auto"], "1 番目の引数: "),
            ([reference, missing, "0", "auto"], "2 番目の引数: "),
        ] {
            let message = rejected(&args, missing);
            assert!(message.starts_with(position), "{position}: {message}");
        }

        // 範囲の端は通る
        for (transpose, line) in [
            ("24", "使った移調量: +24 半音 (指定)"),
            ("-24", "使った移調量: -24 半音 (指定)"),
        ] {
            let (result, lines) = run_lines(&[reference, own, "-1.5", transpose]);
            assert_eq!(result, Ok(()), "{transpose}");
            assert_eq!(lines.get(2).map(String::as_str), Some(line), "{lines:?}");
        }
        assert_eq!(contents(inputs.dir.path()), before);
    }

    #[test]
    fn silent_files_are_reported_without_failing() {
        let inputs = inputs(
            &vec![0.0; REFERENCE_RATE as usize],
            &vec![0.0; OWN_RATE as usize],
        );

        let (result, lines) = run_lines(&[&inputs.reference, &inputs.own, "0", "auto"]);

        assert_eq!(result, Ok(()));
        assert_eq!(
            lines.iter().take(8).collect::<Vec<_>>(),
            [
                "お手本の音符: 0 個",
                "自分の歌の音符: 0 個",
                "使った移調量: なし (推定できない)",
                "1 対 1 の組: 0",
                "1 対多の組: 0",
                "多対 1 の組: 0",
                "対応なしの自分の音符: 0 個",
                "対応なしのお手本の音符: 0 個",
            ],
            "{lines:?}"
        );
        assert_eq!(lines.len(), 9, "{lines:?}");
    }
}
