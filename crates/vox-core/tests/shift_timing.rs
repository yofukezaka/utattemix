//! タイミングの試聴のコマンド `shift_timing` (f114): 合成信号の WAV (一時フォルダ) を `run` に渡し、出力の文を
//! テストの中で `analyze_vocal` から求めた値と比べる。

use std::fs;
use std::path::{Path, PathBuf};

use vox_analysis::{AnalysisProgress, Pyin, analyze_vocal};
use vox_core::dev::shift_timing::{analyze, run};
use vox_testkit::{SynthNote, TempDir, note_sequence, wav_f32};

const RATE: u32 = 48000;
const HEADER: &str = "番号\t開始 (s)\t長さ (ms)\t前の間 (ms)\t後ろの間 (ms)";

/// 3 つの音符を持つ 1.95 秒の信号。 前後に 300 ms の無音を置く。
///
/// | 音符 | 区間 (s) | 長さ | 前の間 | 音 |
/// | --- | --- | --- | --- | --- |
/// | 1 | 0.30-0.70 | 400 ms | - | 220 Hz (5700 セント) |
/// | 2 | 0.70-1.10 | 400 ms | 0 (くっつく) | 247 Hz (5900 セント) |
/// | 3 | 1.25-1.65 | 400 ms | 150 ms | 262 Hz (6000 セント) |
fn mono_signal() -> Vec<f32> {
    note_sequence(
        RATE,
        1.95,
        &[
            SynthNote {
                start: 0.30,
                end: 0.70,
                cents: 5700.0,
            },
            SynthNote {
                start: 0.70,
                end: 1.10,
                cents: 5900.0,
            },
            SynthNote {
                start: 1.25,
                end: 1.65,
                cents: 6000.0,
            },
        ],
    )
}

/// 左は `mono_signal`、右はその 0.5 倍のインターリーブ。
fn stereo_signal() -> Vec<f32> {
    mono_signal()
        .into_iter()
        .flat_map(|sample| [sample, sample * 0.5])
        .collect()
}

struct NoProgress;

impl AnalysisProgress for NoProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

fn workspace_root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn write_input(dir: &Path, name: &str, channels: u16, samples: &[f32]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, wav_f32(channels, RATE, samples)).unwrap();
    path
}

fn list_args(input: &Path) -> Vec<String> {
    vec!["list".to_string(), input.display().to_string()]
}

/// `analyze_vocal` が返した音符 (開始のフレーム、長さのフレーム) を、`mono` から直接求める。
fn direct_notes(mono: &[f32]) -> Vec<(u64, u64)> {
    let output = analyze_vocal(mono, RATE, &Pyin::new(), &NoProgress).expect("解析の結果");
    output
        .notes
        .iter()
        .map(|note| (note.src.start.0, note.src.end.0 - note.src.start.0))
        .collect()
}

fn ms(frames: u64) -> String {
    format!("{:.1}", frames as f64 * 1000.0 / f64::from(RATE))
}

/// 一覧の行を、`direct_notes` の音符から出力と同じ丸めで作る。
fn expected_table(notes: &[(u64, u64)]) -> String {
    let mut text = format!("{HEADER}\n");
    for (index, &(start, len)) in notes.iter().enumerate() {
        let previous = index.checked_sub(1).map_or("-".to_string(), |before| {
            ms(start - (notes[before].0 + notes[before].1))
        });
        let next = notes
            .get(index + 1)
            .map_or("-".to_string(), |after| ms(after.0 - (start + len)));
        text.push_str(&format!(
            "{}\t{:.3}\t{}\t{previous}\t{next}\n",
            index + 1,
            start as f64 / f64::from(RATE),
            ms(len),
        ));
    }
    text
}

// ---- L1 ----

#[test]
fn l1_mono_list_matches_the_direct_analysis() {
    let dir = TempDir::new("shift-timing-l1-mono");
    let samples = mono_signal();
    let input = write_input(dir.path(), "in.wav", 1, &samples);

    let notes = direct_notes(&samples);
    assert_eq!(notes.len(), 3, "合成の歌声が 3 つの音符に解析される");
    let text = run(&list_args(&input), workspace_root());
    assert_eq!(text, Ok(expected_table(&notes)));
}

#[test]
fn l1_stereo_list_matches_the_direct_analysis_of_the_channel_average() {
    let dir = TempDir::new("shift-timing-l1-stereo");
    let samples = stereo_signal();
    let input = write_input(dir.path(), "in.wav", 2, &samples);

    // 解析のジョブと同じに、2 チャンネルの平均 `(l + r) / 2` をモノラルにして解析する
    let (frames, rest) = samples.as_chunks::<2>();
    assert!(rest.is_empty());
    let mono: Vec<f32> = frames
        .iter()
        .map(|frame| (frame[0] + frame[1]) / 2.0)
        .collect();
    let notes = direct_notes(&mono);
    assert_eq!(notes.len(), 3, "合成の歌声が 3 つの音符に解析される");
    let text = run(&list_args(&input), workspace_root());
    assert_eq!(text, Ok(expected_table(&notes)));
}

#[test]
fn l1_the_second_note_touches_the_first_and_the_ends_have_no_neighbour() {
    let dir = TempDir::new("shift-timing-l1-gaps");
    let input = write_input(dir.path(), "in.wav", 1, &mono_signal());

    let text = run(&list_args(&input), workspace_root()).expect("一覧");
    let rows: Vec<Vec<&str>> = text
        .lines()
        .map(|line| line.split('\t').collect())
        .collect();
    assert_eq!(rows.len(), 4, "見出しと 3 つの音符: {text}");
    assert_eq!(rows[0].join("\t"), HEADER);
    // 列は `番号`、`開始 (s)`、`長さ (ms)`、`前の間 (ms)`、`後ろの間 (ms)`
    assert_eq!(rows[1][3], "-", "最初の音符に前の間はない");
    assert_eq!(rows[1][4], "0.0", "音符 1 と 2 はくっつく");
    assert_eq!(rows[2][3], "0.0", "音符 2 の前の間");
    assert_eq!(rows[3][4], "-", "最後の音符に後ろの間はない");
    let gap_before_third: f64 = rows[3][3].parse().unwrap();
    assert!(
        (gap_before_third - 150.0).abs() < 30.0,
        "音符 3 の前の間は約 150 ms: {gap_before_third}"
    );
    let numbers: Vec<&str> = rows[1..].iter().map(|row| row[0]).collect();
    assert_eq!(numbers, ["1", "2", "3"], "番号は 1 から全体を通して数える");
}

#[test]
fn l1_analyze_keeps_every_note_and_splits_the_phrases_at_the_long_gap() {
    let samples = mono_signal();
    let analyzed = analyze(&samples, 1, RATE);
    let counts = analyzed.map(|analyzed| {
        analyzed
            .phrases
            .iter()
            .map(|phrase| phrase.notes().len())
            .collect::<Vec<_>>()
    });
    // 音符 3 は 150 ms の間の後ろなので、別のフレーズになる
    assert_eq!(counts, Ok(vec![2, 1]));
}

// ---- 使い方と入力 ----

#[test]
fn usage_errors_are_reported_without_reading_anything() {
    let root = workspace_root();
    for args in [
        vec![],
        vec!["list".to_string()],
        vec!["list".to_string(), "a.wav".to_string(), "b.wav".to_string()],
        vec!["unknown".to_string(), "a.wav".to_string()],
    ] {
        let result = run(&args, root);
        assert!(
            matches!(&result, Err(message) if message.starts_with("使い方: ")),
            "{args:?}: {result:?}"
        );
    }
}

#[test]
fn an_unreadable_input_is_reported() {
    let dir = TempDir::new("shift-timing-missing");
    let missing = dir.path().join("missing.wav");
    let result = run(&list_args(&missing), workspace_root());
    assert!(
        matches!(&result, Err(message) if message.starts_with("入力を読めません: ")),
        "{result:?}"
    );
}

#[test]
fn listing_does_not_change_the_input_file() {
    let dir = TempDir::new("shift-timing-unchanged");
    let input = write_input(dir.path(), "in.wav", 1, &mono_signal());
    let before = fs::read(&input).unwrap();
    let _ = run(&list_args(&input), workspace_root());
    assert_eq!(fs::read(&input).unwrap(), before);
}
