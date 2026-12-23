//! 手元の歌声で、下げた声の音量の差を測るコマンド `measure_downshift` の本体。 ボーカルのファイルを解析し、すべての音符の
//! 中心音高を移調量ごとに動かして、`shift_vocal` と同じ計画 (`plan_segments`) と同じレンダラー (`PsolaRenderer`) で
//! 作った音の RMS を、元の声の同じ範囲の RMS と比べる (f159 の `### 音量の差の測り方`、P15)。
//!
//! 結果は標準出力の表だけで、ファイルには何も書かない。 ファイル名とパスも出力しない (測った数値を記録に写すときに、
//! 曲名が漏れないため)。 入力の音声ファイルは変更しない。
//!
//! 測る範囲は、すべての音符のうち、長さが 100 ms 以上のものの元の範囲から、両端の 5 ms (元の音へつなぐ部分) を除いた
//! 部分。 範囲をすべてまとめて 1 つの RMS にして、音符ごとの差は出さない。

use std::path::Path;

use vox_model::SourceRange;

use super::safe_output::read_input;
use super::shift_vocal::{parse_shift, prepare, render};

/// 使い方の文。
const USAGE: &str = "使い方: measure_downshift <ボーカルのファイル> <移調量 (セント)>...";

/// 測る音符の長さの下限 (ミリ秒)。 これ未満の音符は除く。
pub const MIN_NOTE_MS: u64 = 100;

/// 音符の両端の、元の音へつなぐ部分の長さ (ミリ秒)。 測る範囲から除く。
pub const EDGE_MS: u64 = 5;

/// 1 つの移調量の測定の結果。
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    /// 出力の RMS を、元の声の同じ範囲の RMS と比べた dB。 負なら出力のほうが小さい。 測る音符がない、または元の声の
    /// 範囲が無音なら `None`。
    pub difference_db: Option<f64>,
    /// 測った音符の数。
    pub measured_notes: usize,
    /// 除いた音符の数 (100 ms 未満のもの、または端を除くと範囲が残らないもの)。
    pub skipped_notes: usize,
}

/// `ranges` の音符の元の範囲について、`rendered` の RMS を `source` の同じ範囲の RMS と比べる。
///
/// 長さが 100 ms 未満の音符は除く (ちょうど 100 ms は測る)。 測る音符は、両端の 5 ms を除いた範囲を使う。 範囲は
/// すべてまとめて 1 つの RMS にする (チャンネルも区別しない)。 `source` と `rendered` はインターリーブで、同じ長さ。
/// 範囲がサンプルの外にはみ出すときは、サンプルの中だけを使う。 端を除いた範囲がサンプルの中に残らない音符は除く。
pub fn measure_ranges(
    source: &[f32],
    rendered: &[f32],
    channels: u16,
    sample_rate: u32,
    ranges: &[SourceRange],
) -> Measurement {
    let channel_count = usize::from(channels).max(1);
    let total_frames = source.len().min(rendered.len()) / channel_count;
    let min_frames = u64::from(sample_rate) * MIN_NOTE_MS / 1000;
    let edge_frames = u64::from(sample_rate) * EDGE_MS / 1000;
    let mut source_energy = 0.0_f64;
    let mut rendered_energy = 0.0_f64;
    let mut measured_notes = 0;
    let mut skipped_notes = 0;
    for range in ranges {
        let length = range.end.0.saturating_sub(range.start.0);
        let start = range.start.0.saturating_add(edge_frames);
        let end = range.end.0.saturating_sub(edge_frames);
        let start = usize::try_from(start)
            .unwrap_or(usize::MAX)
            .min(total_frames);
        let end = usize::try_from(end).unwrap_or(usize::MAX).min(total_frames);
        if length < min_frames || start >= end {
            skipped_notes += 1;
            continue;
        }
        measured_notes += 1;
        source_energy += energy(&source[start * channel_count..end * channel_count]);
        rendered_energy += energy(&rendered[start * channel_count..end * channel_count]);
    }
    let difference_db =
        (source_energy > 0.0).then(|| 10.0 * (rendered_energy / source_energy).log10());
    Measurement {
        difference_db,
        measured_notes,
        skipped_notes,
    }
}

/// サンプルの 2 乗の和。
fn energy(samples: &[f32]) -> f64 {
    samples
        .iter()
        .map(|&sample| f64::from(sample) * f64::from(sample))
        .sum()
}

/// インターリーブの PCM を、移調量ごとに解析して移調し、`(移調量, 測定の結果)` を `shifts` の順に返す。 解析と計画は
/// `shift_vocal::prepare` と同じ経路を使う。 すべての音符に同じ移調量を与える。
///
/// # Errors
///
/// `prepare` が失敗したとき (チャンネル数が 0、サンプルがない、サンプルレートが解析の範囲の外など)。
pub fn measure(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    shifts: &[i32],
) -> Result<Vec<(i32, Measurement)>, String> {
    let mut results = Vec::with_capacity(shifts.len());
    for &shift in shifts {
        let prepared = prepare(samples, channels, sample_rate, shift)?;
        let rendered = render(samples, &prepared);
        if rendered.len() != samples.len() {
            return Err("出力の長さが入力と違います".to_string());
        }
        let ranges: Vec<SourceRange> = prepared
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().iter().map(|note| note.src))
            .collect();
        results.push((
            shift,
            measure_ranges(samples, &rendered, channels, sample_rate, &ranges),
        ));
    }
    Ok(results)
}

/// 表の 1 行 (改行を含まない)。
pub fn format_row(shift_cents: i32, measurement: &Measurement) -> String {
    let difference = measurement
        .difference_db
        .map_or_else(|| "測れません".to_string(), |db| format!("{db:+.2} dB"));
    format!(
        "移調量 {shift_cents:+} セント: 音量の差 {difference} (測った音符 {} 個、除いた音符 {} 個)",
        measurement.measured_notes, measurement.skipped_notes
    )
}

/// コマンドを実行する。 `args` はプログラム名を除いた引数 (`<ボーカルのファイル> <移調量 (セント)>...`)。 標準出力に出す
/// 表 (移調量ごとに 1 行) を返す。 何も書かない。
///
/// # Errors
///
/// 引数が足りない、移調量が -1200 以上 1200 以下の整数でない、入力を読めない、解析できないとき。
pub fn run(args: &[String]) -> Result<String, String> {
    let [input_arg, shift_args @ ..] = args else {
        return Err(USAGE.to_string());
    };
    if shift_args.is_empty() {
        return Err(USAGE.to_string());
    }
    let shifts = shift_args
        .iter()
        .map(|text| parse_shift(text))
        .collect::<Result<Vec<i32>, String>>()?;
    let (samples, format) = read_input(Path::new(input_arg))?;
    let results = measure(&samples, format.channels, format.sample_rate, &shifts)
        .map_err(|reason| format!("測れません: {reason}"))?;
    let mut table = String::new();
    for (shift, measurement) in &results {
        table.push_str(&format_row(*shift, measurement));
        table.push('\n');
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vox_model::SourceFrame;
    use vox_testkit::{SynthNote, TempDir, note_sequence, wav_f32};

    use super::*;

    const RATE: u32 = 48_000;

    fn range(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// 長さ `len`、値が `value` で一定のモノラルの信号。
    fn constant(len: usize, value: f32) -> Vec<f32> {
        vec![value; len]
    }

    fn assert_close(actual: Option<f64>, expected: f64, tolerance: f64) {
        assert!(
            actual.is_some(),
            "音量の差が求まらない (expected {expected})"
        );
        let actual = actual.unwrap_or(f64::NAN);
        assert!(
            (actual - expected).abs() <= tolerance,
            "actual {actual}, expected {expected}"
        );
    }

    #[test]
    fn half_amplitude_inside_a_note_is_minus_six_db() {
        let source = constant(20_000, 0.4);
        let rendered = constant(20_000, 0.2);
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(1_000, 15_000)]);
        assert_close(measurement.difference_db, -6.020_6, 0.001);
        assert_eq!(measurement.measured_notes, 1);
        assert_eq!(measurement.skipped_notes, 0);
    }

    #[test]
    fn the_five_ms_edges_of_a_note_are_left_out() {
        // 端の 240 サンプル (48 kHz の 5 ms) だけ出力を 0 にしても、差は変わらない。 239 の位置までを端とみなす
        let source = constant(20_000, 0.4);
        let mut rendered = constant(20_000, 0.2);
        rendered[1_000..1_240].fill(0.0);
        rendered[14_760..15_000].fill(0.0);
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(1_000, 15_000)]);
        assert_close(measurement.difference_db, -6.020_6, 0.001);
        // 端の外の 1 サンプルが違えば、差は変わる (端の長さが 240 サンプルより長くない)
        rendered[1_240] = 0.0;
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(1_000, 15_000)]);
        assert!(measurement.difference_db.is_some(), "音量の差が求まらない");
        let changed = measurement.difference_db.unwrap_or(f64::NAN);
        assert!(changed < -6.020_7, "{changed}");
    }

    #[test]
    fn samples_outside_the_notes_are_not_measured() {
        let source = constant(30_000, 0.4);
        let mut rendered = constant(30_000, 0.2);
        rendered[..1_000].fill(0.0);
        rendered[16_000..].fill(0.9);
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(1_000, 15_000)]);
        assert_close(measurement.difference_db, -6.020_6, 0.001);
    }

    #[test]
    fn notes_of_exactly_100_ms_are_measured_and_shorter_ones_are_skipped() {
        // 100 ms は 48 kHz で 4800 サンプル。 4800 は測り、4799 は除き、4801 は測る
        let mut source = constant(40_000, 0.4);
        let mut rendered = constant(40_000, 0.2);
        // 4799 サンプルの音符 (範囲 20_000..24_799) は、出力を大きく違えて、測れば結果が変わるようにする
        source[20_000..24_799].fill(0.4);
        rendered[20_000..24_799].fill(0.0);
        let ranges = [
            range(1_000, 5_800),
            range(20_000, 24_799),
            range(30_000, 34_801),
        ];
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &ranges);
        assert_close(measurement.difference_db, -6.020_6, 0.001);
        assert_eq!(measurement.measured_notes, 2);
        assert_eq!(measurement.skipped_notes, 1);
        // 4800 サンプルだけの音符は 1 つ測る
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(1_000, 5_800)]);
        assert_eq!(measurement.measured_notes, 1);
        assert_eq!(measurement.skipped_notes, 0);
        // 4799 サンプルだけなら測るものがない
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(20_000, 24_799)]);
        assert_eq!(measurement.difference_db, None);
        assert_eq!(measurement.measured_notes, 0);
        assert_eq!(measurement.skipped_notes, 1);
    }

    #[test]
    fn the_minimum_length_follows_the_sample_rate() {
        // 44.1 kHz の 100 ms は 4410 サンプル
        let source = constant(20_000, 0.4);
        let rendered = constant(20_000, 0.2);
        let at_limit = measure_ranges(&source, &rendered, 1, 44_100, &[range(0, 4_410)]);
        assert_eq!(at_limit.measured_notes, 1);
        let below = measure_ranges(&source, &rendered, 1, 44_100, &[range(0, 4_409)]);
        assert_eq!(below.measured_notes, 0);
        assert_eq!(below.skipped_notes, 1);
    }

    #[test]
    fn all_notes_are_pooled_into_one_rms() {
        // 1 つ目は 1.0 を 0.5 に (−6.02 dB)、2 つ目は 0.1 を 0.1 のまま (0 dB)。 音符ごとの差の平均は −3.01 dB だが、
        // まとめた RMS の差は 10 log10((0.25 + 0.01) / (1 + 0.01)) = −5.8935 dB
        let mut source = constant(40_000, 0.0);
        let mut rendered = constant(40_000, 0.0);
        source[1_000..6_000].fill(1.0);
        rendered[1_000..6_000].fill(0.5);
        source[20_000..25_000].fill(0.1);
        rendered[20_000..25_000].fill(0.1);
        let ranges = [range(1_000, 6_000), range(20_000, 25_000)];
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &ranges);
        assert_close(measurement.difference_db, -5.893_5, 0.001);
        assert_eq!(measurement.measured_notes, 2);
    }

    #[test]
    fn both_channels_are_pooled() {
        // 左は 1.0 を 0.5 に、右は 0.1 を 0.1 のままにしたステレオ
        let frames = 8_000;
        let mut source = Vec::new();
        let mut rendered = Vec::new();
        for _ in 0..frames {
            source.extend_from_slice(&[1.0, 0.1]);
            rendered.extend_from_slice(&[0.5, 0.1]);
        }
        let measurement = measure_ranges(&source, &rendered, 2, RATE, &[range(0, frames as u64)]);
        assert_close(measurement.difference_db, -5.893_5, 0.001);
        assert_eq!(measurement.measured_notes, 1);
    }

    #[test]
    fn a_silent_source_has_no_difference() {
        let source = constant(20_000, 0.0);
        let rendered = constant(20_000, 0.2);
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(1_000, 15_000)]);
        assert_eq!(measurement.difference_db, None);
        assert_eq!(measurement.measured_notes, 1);
    }

    #[test]
    fn a_note_outside_the_samples_is_skipped_without_panic() {
        let source = constant(10_000, 0.4);
        let rendered = constant(10_000, 0.2);
        let measurement = measure_ranges(&source, &rendered, 1, RATE, &[range(12_000, 30_000)]);
        assert_eq!(measurement.difference_db, None);
        assert_eq!(measurement.measured_notes, 0);
        assert_eq!(measurement.skipped_notes, 1);
    }

    #[test]
    fn rows_are_written_in_a_fixed_format() {
        let measured = Measurement {
            difference_db: Some(-0.456),
            measured_notes: 12,
            skipped_notes: 3,
        };
        assert_eq!(
            format_row(-300, &measured),
            "移調量 -300 セント: 音量の差 -0.46 dB (測った音符 12 個、除いた音符 3 個)"
        );
        let louder = Measurement {
            difference_db: Some(0.2),
            measured_notes: 1,
            skipped_notes: 0,
        };
        assert_eq!(
            format_row(100, &louder),
            "移調量 +100 セント: 音量の差 +0.20 dB (測った音符 1 個、除いた音符 0 個)"
        );
        let unmeasured = Measurement {
            difference_db: None,
            measured_notes: 0,
            skipped_notes: 2,
        };
        assert_eq!(
            format_row(-1200, &unmeasured),
            "移調量 -1200 セント: 音量の差 測れません (測った音符 0 個、除いた音符 2 個)"
        );
    }

    /// 220 Hz 付近と 262 Hz 付近の 2 つの音符 (0.5 秒ずつ) を持つ 1.4 秒の合成音。
    fn two_notes() -> Vec<f32> {
        note_sequence(
            RATE,
            1.4,
            &[
                SynthNote {
                    start: 0.2,
                    end: 0.7,
                    cents: 5700.0,
                },
                SynthNote {
                    start: 0.8,
                    end: 1.3,
                    cents: 6000.0,
                },
            ],
        )
    }

    #[test]
    fn synthetic_voice_stays_within_one_and_a_half_db_for_every_shift() {
        let samples = two_notes();
        let shifts = [-100, -300, -600, -1200];
        let results = measure(&samples, 1, RATE, &shifts).expect("測れる");
        let echoed: Vec<i32> = results.iter().map(|(shift, _)| *shift).collect();
        assert_eq!(echoed, shifts);
        for (shift, measurement) in &results {
            assert_eq!(measurement.measured_notes, 2, "{shift}: {measurement:?}");
            assert_eq!(measurement.skipped_notes, 0, "{shift}: {measurement:?}");
            assert!(
                measurement.difference_db.is_some(),
                "{shift}: {measurement:?}"
            );
            let difference = measurement.difference_db.unwrap_or(f64::NAN);
            assert!(
                difference.abs() <= 1.5,
                "{shift} セント: {difference} dB, {measurement:?}"
            );
        }
    }

    #[test]
    fn a_shift_of_zero_is_not_rendered_so_the_difference_is_zero() {
        let samples = two_notes();
        let results = measure(&samples, 1, RATE, &[0]).expect("測れる");
        assert_eq!(results.len(), 1);
        let measurement = &results[0].1;
        assert!(measurement.measured_notes >= 1, "{measurement:?}");
        assert_eq!(measurement.difference_db, Some(0.0));
    }

    #[test]
    fn measure_rejects_input_that_cannot_be_analyzed() {
        assert!(measure(&[], 1, RATE, &[-100]).is_err());
        assert!(measure(&[0.0; 100], 0, RATE, &[-100]).is_err());
        assert!(measure(&[0.0; 100], 1, 100, &[-100]).is_err());
    }

    #[test]
    fn run_prints_one_row_per_shift_without_naming_the_file() {
        let dir = TempDir::new("measure-downshift");
        let path = dir.path().join("secret-title.wav");
        let bytes = wav_f32(1, RATE, &two_notes());
        fs::write(&path, &bytes).expect("入力を書く");
        let args = vec![
            path.display().to_string(),
            "-100".to_string(),
            "-1200".to_string(),
        ];
        let table = run(&args).expect("測れる");
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 2, "{table}");
        assert!(
            lines[0].starts_with("移調量 -100 セント: 音量の差 "),
            "{table}"
        );
        assert!(
            lines[1].starts_with("移調量 -1200 セント: 音量の差 "),
            "{table}"
        );
        assert!(!table.contains("secret"), "{table}");
        assert!(!table.contains("wav"), "{table}");
        // 入力は変わらず、フォルダに何も増えない
        assert_eq!(fs::read(&path).expect("入力を読む"), bytes);
        let entries: Vec<_> = fs::read_dir(dir.path()).expect("フォルダを読む").collect();
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn run_rejects_bad_arguments() {
        let strings = |items: &[&str]| -> Vec<String> {
            items.iter().map(|item| (*item).to_string()).collect()
        };
        assert_eq!(run(&[]), Err(USAGE.to_string()));
        assert_eq!(run(&strings(&["a.wav"])), Err(USAGE.to_string()));
        let dir = TempDir::new("measure-downshift-args");
        let path = dir.path().join("input.wav");
        fs::write(&path, wav_f32(1, RATE, &two_notes())).expect("入力を書く");
        let file = path.display().to_string();
        for bad in ["1201", "-1201", "1.5", "abc"] {
            let result = run(&[file.clone(), bad.to_string()]);
            assert!(result.is_err(), "{bad}");
        }
        let missing = dir.path().join("missing.wav").display().to_string();
        assert!(run(&[missing, "-100".to_string()]).is_err());
    }

    #[test]
    fn run_separates_read_failures_from_measure_failures() {
        let dir = TempDir::new("measure-downshift-errors");
        let missing = dir.path().join("missing.wav").display().to_string();
        let read_error = run(&[missing, "-100".to_string()]).expect_err("読めない");
        assert!(read_error.starts_with("入力を読めません: "), "{read_error}");
        // 読めるが、サンプルレートが解析の範囲の外で測れない入力は、読み込みの失敗に見せない
        let path = dir.path().join("low-rate.wav");
        fs::write(&path, wav_f32(1, 4_000, &[0.1; 4_000])).expect("入力を書く");
        let measure_error =
            run(&[path.display().to_string(), "-100".to_string()]).expect_err("測れない");
        assert!(measure_error.starts_with("測れません: "), "{measure_error}");
    }
}
