//! 手元の曲でキーの差の推定を測るコマンド `measure_transpose` の本体 (f230)。
//! `examples/measure_transpose.rs` は `run` を呼ぶだけである。
//!
//! お手本にする歌声はお手本の解析 (`analyze_reference_vocal`)、自分の歌はモノラルにして `analyze_vocal` で
//! 音符に分け、解析したままの音符から移調量 (自分の歌 − お手本) を推定する。 合否は f230 の `### 合否`。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない。

use std::io::Write;
use std::path::Path;

use vox_analysis::{
    AnalyzedNote, Pyin, TransposeDetails, TransposeEstimate, TransposeNote,
    analyze_reference_vocal, analyze_vocal, estimate_transpose_semitones_with_details,
};

use super::measure_analysis::{load_interleaved, unfinished, write_lines};
use super::shift_vocal::NoProgress;
use crate::analyze_job::to_mono;

/// 使い方の文。
const USAGE: &str = "使い方: measure_transpose <お手本にする歌声> <自分の歌>";

/// 点数を出す、上位のずれの数。
const SHOWN_CANDIDATES: usize = 3;

/// 測定のコマンドを実行する。 `args` はプログラム名を除いた引数 (`<お手本にする歌声> <自分の歌>`)。
/// 結果は `out` に 1 行 1 項目で書く。
///
/// 両方の入力を読んで確かめてから測るので、引数と入力の誤りでは何も書かない。
///
/// # Errors
///
/// 引数がちょうど 2 つでない、入力を読めない、音声が空、サンプルレートが解析の範囲
/// (8000 Hz 以上 384000 Hz 以下) の外、結果を書けないとき。 文にはファイル名・パス・引数の文字列を入れず、
/// 何番目の引数かで示す。
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let [reference_path, own_path] = args else {
        return Err(USAGE.to_string());
    };
    let (reference_samples, reference_format) = load_interleaved(1, Path::new(reference_path))?;
    let (own_samples, own_format) = load_interleaved(2, Path::new(own_path))?;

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

    let reference = transpose_notes(&reference.notes, reference_format.sample_rate);
    let own = transpose_notes(&own.notes, own_format.sample_rate);
    let details = estimate_transpose_semitones_with_details(&reference, &own);
    write_lines(out, &report_lines(reference.len(), own.len(), &details))
}

/// 解析の音符を、推定に使う音符にする。 `sample_rate` は、その音声のサンプルレート。
pub(super) fn transpose_notes(notes: &[AnalyzedNote], sample_rate: u32) -> Vec<TransposeNote> {
    notes
        .iter()
        .map(|note| TransposeNote {
            center: note.center,
            seconds: (note.src.end.0 - note.src.start.0) as f64 / f64::from(sample_rate),
        })
        .collect()
}

/// 測定の結果の行。
fn report_lines(
    reference_count: usize,
    own_count: usize,
    details: &TransposeDetails,
) -> Vec<String> {
    let mut lines = vec![
        format!("お手本の音符: {reference_count} 個"),
        format!("自分の歌の音符: {own_count} 個"),
    ];
    let TransposeEstimate::Estimated {
        semitones,
        confident,
        rival: _,
    } = details.estimate
    else {
        lines.push("推定した移調量: 推定できない".to_string());
        return lines;
    };
    lines.push(format!("推定した移調量: {} 半音", signed(semitones)));
    lines.push(format!("自信: {}", if confident { "ある" } else { "ない" }));
    for (rank, candidate) in (1..).zip(details.candidates.iter().take(SHOWN_CANDIDATES)) {
        // 端数は、1 位の点数になったずれだけに出す
        let offset = if rank == 1 {
            format!("、端数 {} セント", signed(candidate.offset_cents))
        } else {
            String::new()
        };
        lines.push(format!(
            "{rank} 位: {} 半音 (点数 {}{offset})",
            signed(candidate.semitones),
            without_zero_sign(format!("{:.3}", candidate.score))
        ));
    }
    if let Some(difference) = details.median_difference {
        lines.push(format!(
            "中央値の差: {} セント",
            without_zero_sign(format!("{:+.1}", difference.0))
        ));
    }
    lines
}

/// 符号つきの整数の文。 0 には符号を付けない。
pub(super) fn signed(value: i32) -> String {
    without_zero_sign(format!("{value:+}"))
}

/// 数の文が 0 (丸めて 0 になったものを含む) なら、符号を取る。
pub(super) fn without_zero_sign(text: String) -> String {
    if text.chars().all(|c| matches!(c, '+' | '-' | '0' | '.')) {
        text.trim_start_matches(['+', '-']).to_string()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    use vox_analysis::{TransposeCandidate, TransposeEstimate};
    use vox_model::{Cents, SourceFrame, SourceRange};
    use vox_testkit::{SynthNote, TempDir, note_sequence, wav_f32};

    use super::*;

    const USAGE_LINE: &str = "使い方: measure_transpose <お手本にする歌声> <自分の歌>";
    /// 旋律の、6000 セントからの高さ。
    const STEPS: [f64; 24] = [
        0.0, 200.0, 400.0, 400.0, 200.0, 0.0, 700.0, 700.0, 900.0, 700.0, 400.0, 200.0, 0.0, 0.0,
        200.0, 400.0, 500.0, 400.0, 200.0, 0.0, -500.0, -300.0, 0.0, 0.0,
    ];
    const NOTE_SECONDS: f64 = 0.25;
    const GAP_SECONDS: f64 = 0.05;
    const REFERENCE_RATE: u32 = 16_000;
    const OWN_RATE: u32 = 22_050;

    fn candidate(semitones: i32, score: f64, offset_cents: i32) -> TransposeCandidate {
        TransposeCandidate {
            semitones,
            score,
            offset_cents,
        }
    }

    fn estimated(
        semitones: i32,
        confident: bool,
        candidates: Vec<TransposeCandidate>,
        median_difference: f64,
    ) -> TransposeDetails {
        TransposeDetails {
            estimate: TransposeEstimate::Estimated {
                semitones,
                confident,
                rival: None,
            },
            candidates,
            median_difference: Some(Cents(median_difference)),
        }
    }

    #[test]
    fn the_lines_follow_the_given_order_and_words() {
        let details = estimated(
            -3,
            true,
            vec![
                candidate(-3, 0.912, 12),
                candidate(4, 0.701, -20),
                candidate(-10, 0.655, 0),
                candidate(1, 0.5, 0),
            ],
            -288.0,
        );
        assert_eq!(
            report_lines(123, 130, &details),
            [
                "お手本の音符: 123 個",
                "自分の歌の音符: 130 個",
                "推定した移調量: -3 半音",
                "自信: ある",
                "1 位: -3 半音 (点数 0.912、端数 +12 セント)",
                "2 位: +4 半音 (点数 0.701)",
                "3 位: -10 半音 (点数 0.655)",
                "中央値の差: -288.0 セント",
            ]
        );
    }

    #[test]
    fn zero_has_no_sign() {
        // 丸めて 0 になる負の値にも、符号を付けない。
        for median in [0.0, -0.0, -0.04, 0.04] {
            let details = estimated(
                0,
                false,
                vec![
                    candidate(0, -0.000_1, 0),
                    candidate(1, -0.25, 0),
                    candidate(-1, 0.0, 0),
                ],
                median,
            );
            assert_eq!(
                report_lines(20, 21, &details),
                [
                    "お手本の音符: 20 個",
                    "自分の歌の音符: 21 個",
                    "推定した移調量: 0 半音",
                    "自信: ない",
                    "1 位: 0 半音 (点数 0.000、端数 0 セント)",
                    "2 位: +1 半音 (点数 -0.250)",
                    "3 位: -1 半音 (点数 0.000)",
                    "中央値の差: 0.0 セント",
                ],
                "{median}"
            );
        }
    }

    #[test]
    fn the_counts_are_shown_when_it_cannot_be_estimated() {
        let details = TransposeDetails {
            estimate: TransposeEstimate::TooFewNotes,
            candidates: Vec::new(),
            median_difference: None,
        };
        assert_eq!(
            report_lines(19, 130, &details),
            [
                "お手本の音符: 19 個",
                "自分の歌の音符: 130 個",
                "推定した移調量: 推定できない",
            ]
        );
    }

    #[test]
    fn the_length_of_a_note_is_in_seconds() {
        let note = |start: u64, end: u64, cents: f64| AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Cents(cents),
            confidence: 1.0,
            tags: BTreeSet::new(),
        };
        let expected = |cents: f64| TransposeNote {
            center: Cents(cents),
            seconds: 0.5,
        };
        assert_eq!(
            transpose_notes(&[note(44_100, 66_150, 6000.0)], 44_100),
            [expected(6000.0)]
        );
        assert_eq!(
            transpose_notes(&[note(0, 24_000, 6300.0)], 48_000),
            [expected(6300.0)]
        );
    }

    /// `STEPS` の旋律に `shift` セントを足して歌ったモノラルの声。
    fn melody(sample_rate: u32, shift: f64) -> Vec<f32> {
        let period = NOTE_SECONDS + GAP_SECONDS;
        let notes: Vec<SynthNote> = STEPS
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let start = GAP_SECONDS + index as f64 * period;
                SynthNote {
                    start,
                    end: start + NOTE_SECONDS,
                    cents: 6000.0 + step + shift,
                }
            })
            .collect();
        note_sequence(
            sample_rate,
            GAP_SECONDS + STEPS.len() as f64 * period,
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

    #[test]
    fn the_command_estimates_from_two_files() {
        let inputs = inputs(&melody(REFERENCE_RATE, 0.0), &melody(OWN_RATE, -300.0));
        let before = contents(inputs.dir.path());
        assert_eq!(before.len(), 2);

        let (result, lines) = run_lines(&[&inputs.reference, &inputs.own]);

        assert_eq!(result, Ok(()));
        assert_eq!(
            lines.iter().take(4).collect::<Vec<_>>(),
            [
                "お手本の音符: 24 個",
                "自分の歌の音符: 24 個",
                "推定した移調量: -3 半音",
                "自信: ある",
            ],
            "{lines:?}"
        );
        assert_eq!(lines.len(), 8, "{lines:?}");
        assert_eq!(contents(inputs.dir.path()), before);
        let output = lines.join("\n");
        for name in ["himitsu", "folder", "otehon", "jibun", ".wav"] {
            assert!(!output.contains(name), "{name}: {output}");
        }
    }

    /// 旋律の後に別の声を足すときの、全体の長さと、別の声の始まりと終わり (秒)。 旋律との間は、中央を
    /// 残す処理の窓より十分に長い。
    const EXTENDED_SECONDS: f64 = 8.5;
    const EXTRA_START: f64 = 7.75;
    const EXTRA_END: f64 = 8.25;

    /// `EXTENDED_SECONDS` に延ばした旋律と、旋律の後だけで鳴る別の声。
    fn melody_and_extra(sample_rate: u32, shift: f64) -> (Vec<f32>, Vec<f32>) {
        let extra = note_sequence(
            sample_rate,
            EXTENDED_SECONDS,
            &[SynthNote {
                start: EXTRA_START,
                end: EXTRA_END,
                cents: 6700.0 + shift,
            }],
        );
        let mut voice = melody(sample_rate, shift);
        voice.resize(extra.len(), 0.0);
        (voice, extra)
    }

    /// 左に `voice` と `left_only`、右に `voice` だけがあるステレオ。
    fn with_left_only(voice: &[f32], left_only: &[f32]) -> Vec<f32> {
        voice
            .iter()
            .zip(left_only)
            .flat_map(|(&sample, &side)| [sample + side, sample])
            .collect()
    }

    /// 左右の違うステレオの自分の歌は、全チャンネルの平均のモノラルにしてから解析する。
    #[test]
    fn a_stereo_own_song_is_analyzed_as_its_average() {
        let inputs = inputs(&melody(REFERENCE_RATE, 0.0), &melody(OWN_RATE, -300.0));
        let (voice, left_only) = melody_and_extra(OWN_RATE, -300.0);
        let average: Vec<f32> = voice
            .iter()
            .zip(&left_only)
            .map(|(&sample, &side)| sample + side / 2.0)
            .collect();
        let stereo = write_wav(
            &inputs.dir.path().join("stereo.wav"),
            2,
            OWN_RATE,
            &with_left_only(&voice, &left_only),
        );
        let average = write_wav(
            &inputs.dir.path().join("average.wav"),
            1,
            OWN_RATE,
            &average,
        );

        let (result, stereo_lines) = run_lines(&[&inputs.reference, &stereo]);
        assert_eq!(result, Ok(()));
        let (result, average_lines) = run_lines(&[&inputs.reference, &average]);
        assert_eq!(result, Ok(()));

        assert_eq!(
            stereo_lines.get(1).map(String::as_str),
            Some("自分の歌の音符: 25 個"),
            "{stereo_lines:?}"
        );
        assert_eq!(stereo_lines, average_lines);
    }

    /// お手本の片側だけにある声は、お手本の解析の中央を残す処理で消えるので、数えない。
    #[test]
    fn a_voice_on_one_side_of_the_reference_is_not_counted() {
        let inputs = inputs(&melody(REFERENCE_RATE, 0.0), &melody(OWN_RATE, -300.0));
        let (voice, left_only) = melody_and_extra(REFERENCE_RATE, 0.0);
        let reference = write_wav(
            &inputs.dir.path().join("one-side.wav"),
            2,
            REFERENCE_RATE,
            &with_left_only(&voice, &left_only),
        );

        let (result, lines) = run_lines(&[&reference, &inputs.own]);

        assert_eq!(result, Ok(()));
        assert_eq!(
            lines.first().map(String::as_str),
            Some("お手本の音符: 24 個"),
            "{lines:?}"
        );
    }

    #[test]
    fn silent_files_are_reported_without_failing() {
        let inputs = inputs(
            &vec![0.0; REFERENCE_RATE as usize],
            &vec![0.0; OWN_RATE as usize],
        );

        let (result, lines) = run_lines(&[&inputs.reference, &inputs.own]);

        assert_eq!(result, Ok(()));
        assert_eq!(
            lines,
            [
                "お手本の音符: 0 個",
                "自分の歌の音符: 0 個",
                "推定した移調量: 推定できない",
            ]
        );
    }

    #[test]
    fn errors_do_not_show_the_arguments() {
        let inputs = inputs(&[0.0; 160], &[0.0; 160]);
        let missing = inputs.dir.path().join("himitsu-nai.wav");
        let missing = missing.to_str().unwrap_or_default();
        let (reference, own) = (inputs.reference.as_str(), inputs.own.as_str());

        for args in [vec![], vec![reference], vec![reference, own, own]] {
            let (result, lines) = run_lines(&args);
            assert_eq!(result, Err(USAGE_LINE.to_string()), "{}", args.len());
            assert_eq!(lines, Vec::<String>::new());
        }
        for (args, position) in [
            ([missing, own], "1 番目の引数: "),
            ([reference, missing], "2 番目の引数: "),
        ] {
            let (result, lines) = run_lines(&args);
            let message = result.err().unwrap_or_default();
            assert!(message.starts_with(position), "{position}: {message}");
            assert!(!message.contains("himitsu"), "{message}");
            assert_eq!(lines, Vec::<String>::new());
        }
    }
}
