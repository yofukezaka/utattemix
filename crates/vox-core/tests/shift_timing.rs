//! タイミングの試聴のコマンド `shift_timing` (f114): 合成信号の WAV (一時フォルダ) を `run` に渡し、出力の文を
//! テストの中で `analyze_vocal` から求めた値と比べる。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vox_analysis::{
    AnalysisProgress, PITCH_MARK_METHOD_VERSION, Pyin, analyze_vocal, estimate_pitch_marks,
};
use vox_core::dev::shift_timing::{NoteEdit, analyze, apply_edits, parse_edit, render_track, run};
use vox_core::dev::shift_vocal::prepare;
use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, FrameCount, OutputSpan, Phrase, PitchMarks, SourceHash,
    TimeMapInput, TimeMapParams, TrackFrame, resolve_time_map,
};
use vox_render::{
    GapRenderInput, PhraseRenderInput, PsolaRenderer, PsolaTimeRenderer, SourceSamples,
    TimePlanInput, TimePlannedKind, TimeRenderInput, TimeRenderParams, TimeVoiceRenderer,
    VoiceRenderer, plan_time_segments, render_gap,
};
use vox_testkit::{SynthNote, TempDir, note_sequence, wav_f32};

use common::sung::MemorySource;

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

// ---- 書き出し (L2・L3・L5) ----

/// 1 ミリ秒のフレーム数 (48000 Hz)。
const FRAMES_PER_MS: i64 = 48;

/// 出力の WAV (44 バイトの標準のヘッダー + サンプル)。
struct OutputWav {
    format_tag: u16,
    channels: u16,
    rate: u32,
    bits: u16,
    samples: Vec<f32>,
}

fn read_wav(path: &Path) -> OutputWav {
    assert!(path.exists(), "出力のファイルがある: {}", path.display());
    let bytes = fs::read(path).expect("出力のファイルを読める");
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let u32_at =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[36..40], b"data");
    let data_len = u32_at(40) as usize;
    assert_eq!(bytes.len(), 44 + data_len, "ヘッダーの長さとファイルの長さ");
    OutputWav {
        format_tag: u16_at(20),
        channels: u16_at(22),
        rate: u32_at(24),
        bits: u16_at(34),
        samples: bytes[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect(),
    }
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// ビット単位で同じことを確かめる (落ちたときに、長い列を出さない)。
fn assert_same_bits(actual: &[f32], expected: &[f32], message: &str) {
    assert_eq!(actual.len(), expected.len(), "{message}: 長さ");
    let first_difference = bits(actual)
        .iter()
        .zip(bits(expected))
        .position(|(left, right)| *left != right);
    assert_eq!(first_difference, None, "{message}: 最初に違うサンプル");
}

fn signal(channels: u16) -> Vec<f32> {
    if channels == 1 {
        mono_signal()
    } else {
        stereo_signal()
    }
}

fn render_args(input: &Path, output: &Path, edits: &[&str]) -> Vec<String> {
    let mut args = vec![
        "render".to_string(),
        input.display().to_string(),
        output.display().to_string(),
    ];
    args.extend(edits.iter().map(|edit| (*edit).to_string()));
    args
}

/// 比べる相手の解析。 コマンドの `analyze` を通さず、`analyze_vocal` から組み立てる (L1 と同じ)。
struct ReferenceAnalysis {
    frames: AnalysisFrames,
    pitch_marks: PitchMarks,
    /// 音符は解析のまま (`center.manual` は `None`)。
    phrases: Vec<Arc<Phrase>>,
}

/// 解析のジョブと同じに、2 チャンネルの平均 `(l + r) / 2` をモノラルにして解析する。
///
/// 解析のフレームの値は `analyze_vocal`、ピッチマークは `estimate_pitch_marks` で求める。 フレーズは、
/// `merge_analysis` が `vox-core` の外から呼べないので、同じ手順で作る `shift_vocal::prepare` の結果から、
/// `center.manual` (移調量 0 を入れたもの) を外して使う。
fn reference_analysis(samples: &[f32], channels: u16) -> ReferenceAnalysis {
    let mono: Vec<f32> = if channels == 1 {
        samples.to_vec()
    } else {
        let (frames, rest) = samples.as_chunks::<2>();
        assert!(rest.is_empty());
        frames
            .iter()
            .map(|frame| (frame[0] + frame[1]) / 2.0)
            .collect()
    };
    let output = analyze_vocal(&mono, RATE, &Pyin::new(), &NoProgress).expect("解析の結果");
    let marks =
        estimate_pitch_marks(&mono, RATE, &output.frames, &NoProgress).expect("ピッチマーク");
    let pitch_marks = PitchMarks::new(
        SourceHash([0; 32]),
        AnalysisHash([0; 32]),
        RATE,
        PITCH_MARK_METHOD_VERSION,
        marks,
    )
    .expect("ピッチマークが狭義に増える");
    let phrases = prepare(&mono, 1, RATE, 0)
        .expect("解析")
        .phrases
        .iter()
        .map(|phrase| {
            let notes = phrase
                .notes()
                .iter()
                .cloned()
                .map(|mut note| {
                    note.center.manual = None;
                    note
                })
                .collect();
            Arc::new(Phrase::new(notes).expect("音符の順は変わらない"))
        })
        .collect();
    ReferenceAnalysis {
        frames: output.frames,
        pitch_marks,
        phrases,
    }
}

/// `time_rendering_quality.rs` の `render` と同じ手順で、変更 `2:+30:0`・`3:0:+80:-300` を直接組み立てた出力。
/// コマンドのコード (`analyze`・`apply_edits`・`render_track`) は通さない。
fn direct_render(samples: &[f32], channels: u16) -> Vec<f32> {
    let analyzed = reference_analysis(samples, channels);
    let mut number = 0;
    let phrases: Vec<Arc<Phrase>> = analyzed
        .phrases
        .iter()
        .map(|phrase| {
            let notes = phrase
                .notes()
                .iter()
                .cloned()
                .map(|mut note| {
                    number += 1;
                    let base = note.timing.base;
                    match number {
                        2 => {
                            note.timing.manual = Some(OutputSpan {
                                start: TrackFrame(base.start.0 + 30 * FRAMES_PER_MS),
                                len: base.len,
                            });
                        }
                        3 => {
                            note.timing.manual = Some(OutputSpan {
                                start: base.start,
                                len: FrameCount(base.len.0 + 80 * FRAMES_PER_MS as u64),
                            });
                            note.center.manual = Some(Cents(note.center.base.0 - 300.0));
                        }
                        _ => {}
                    }
                    note
                })
                .collect();
            Arc::new(Phrase::new(notes).expect("編集しても音符の順は変わらない"))
        })
        .collect();
    let source = MemorySource {
        samples: samples.to_vec(),
        channels,
        sample_rate: RATE,
    };
    let total = source.frames();
    let time_map = resolve_time_map(&TimeMapInput {
        phrases: &phrases,
        frames: Some(&analyzed.frames),
        source_len: total,
        sample_rate: RATE,
        params: &TimeMapParams::default(),
    });
    let params = TimeRenderParams::default();
    let plan = plan_time_segments(&TimePlanInput {
        phrases: &phrases,
        time_map: &time_map,
        frames: Some(&analyzed.frames),
        source_frames: total,
        sample_rate: RATE,
        params: &params,
    });
    let width = usize::from(channels);
    let mut out = vec![f32::NAN; total.0 as usize * width];
    let mut next = 0_usize;
    for element in &plan {
        let start = usize::try_from(element.output.start.0).expect("負でない");
        let len = element.output.len.0 as usize;
        assert_eq!(start, next, "計画が出力時刻を隙間なく覆う");
        next = start + len;
        let rendered: Vec<f32> = match &element.kind {
            TimePlannedKind::Source => {
                let from = element.source.start.0 as usize;
                source.interleaved()[from * width..(from + len) * width].to_vec()
            }
            TimePlannedKind::Render { phrase, target } => {
                let made = PsolaRenderer.render(&PhraseRenderInput {
                    source: &source,
                    phrase,
                    range: *target,
                    frames: &analyzed.frames,
                    pitch_marks: &analyzed.pitch_marks,
                });
                let skip = (element.source.start.0 - target.start.0) as usize * width;
                made.samples[skip..skip + len * width].to_vec()
            }
            TimePlannedKind::TimeRender { phrases, targets } => {
                PsolaTimeRenderer
                    .render(&TimeRenderInput {
                        source: &source,
                        phrases,
                        targets,
                        time_map: &time_map,
                        output: element.output,
                        range: element.source,
                        frames: &analyzed.frames,
                        pitch_marks: &analyzed.pitch_marks,
                        params: &params,
                    })
                    .samples
            }
            TimePlannedKind::Gap { region, material } => render_gap(&GapRenderInput {
                source: &source,
                region: *region,
                material: *material,
                output_len: len as u64,
                params: &params,
            }),
        };
        out[start * width..(start + len) * width].copy_from_slice(&rendered);
    }
    assert_eq!(next as u64, total.0, "計画が [0, N) を覆う");
    out
}

fn l2_check(channels: u16, label: &str) {
    let dir = TempDir::new(label);
    let samples = signal(channels);
    let input = write_input(dir.path(), "in.wav", channels, &samples);
    let output = dir.path().join("out.wav");

    let result = run(
        &render_args(&input, &output, &["2:+30:0", "3:0:+80:-300"]),
        workspace_root(),
    );
    assert!(result.is_ok(), "{result:?}");

    let wav = read_wav(&output);
    assert_eq!(wav.format_tag, 3, "32-bit float");
    assert_eq!(wav.bits, 32);
    assert_eq!(wav.rate, RATE);
    assert_eq!(wav.channels, channels);
    assert_eq!(wav.samples.len(), samples.len(), "入力と同じフレーム数");

    let expected = direct_render(&samples, channels);
    assert!(bits(&expected) != bits(&samples), "変更で音が変わる");
    assert_eq!(
        bits(&wav.samples),
        bits(&expected),
        "直接組み立てた音とビット単位で同じ"
    );
}

#[test]
fn l2_mono_render_matches_the_direct_assembly() {
    l2_check(1, "shift-timing-l2-mono");
}

#[test]
fn l2_stereo_render_matches_the_direct_assembly() {
    l2_check(2, "shift-timing-l2-stereo");
}

fn l3_check(channels: u16, label: &str) {
    let dir = TempDir::new(label);
    let samples = signal(channels);
    let input = write_input(dir.path(), "in.wav", channels, &samples);
    let output = dir.path().join("out.wav");

    let result = run(
        &render_args(&input, &output, &["1:0:0", "2:0:0"]),
        workspace_root(),
    );
    assert!(result.is_ok(), "{result:?}");
    let wav = read_wav(&output);
    assert_eq!(wav.channels, channels);
    assert_eq!(
        bits(&wav.samples),
        bits(&samples),
        "動かさない変更は入力とビット単位で同じ"
    );
}

#[test]
fn l3_mono_zero_edits_keep_the_input_bit_for_bit() {
    l3_check(1, "shift-timing-l3-mono");
}

#[test]
fn l3_stereo_zero_edits_keep_the_input_bit_for_bit() {
    l3_check(2, "shift-timing-l3-stereo");
}

// ---- apply_edits (Review Focus 1・2・3) ----

fn edit(number: usize, shift_ms: i32, len_delta_ms: i32, cents: Option<i32>) -> NoteEdit {
    NoteEdit {
        number,
        shift_ms,
        len_delta_ms,
        cents,
    }
}

/// 全フレーズの音符を時刻の順に並べる。 合成の歌声の音符は 3 つ。
fn flat_notes(phrases: &[Arc<Phrase>]) -> Vec<vox_model::Note> {
    let notes: Vec<vox_model::Note> = phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter().cloned())
        .collect();
    assert_eq!(notes.len(), 3, "音符は 3 つ");
    notes
}

#[test]
fn edits_count_notes_across_phrases_in_time_order() {
    let analyzed = analyze(&mono_signal(), 1, RATE).expect("解析");
    let before = flat_notes(&analyzed.phrases);
    assert_eq!(before.len(), 3);
    // 音符 3 は 2 つ目のフレーズの音符
    let phrases = apply_edits(&analyzed, &[edit(3, 10, 0, None)]).expect("変更");
    let after = flat_notes(&phrases);
    assert_eq!(phrases.len(), 2, "フレーズの数は変わらない");
    assert!(after[0].timing.manual.is_none());
    assert!(after[1].timing.manual.is_none());
    let manual = after[2].timing.manual.expect("音符 3 を変えた");
    assert_eq!(
        manual.start.0,
        before[2].timing.base.start.0 + 10 * FRAMES_PER_MS
    );
    assert_eq!(manual.len, before[2].timing.base.len);
}

#[test]
fn negative_and_positive_milliseconds_move_by_the_same_number_of_frames() {
    let analyzed = analyze(&mono_signal(), 1, RATE).expect("解析");
    let base = flat_notes(&analyzed.phrases)[1].timing.base;
    let moved = |shift_ms: i32, len_delta_ms: i32| {
        let phrases =
            apply_edits(&analyzed, &[edit(2, shift_ms, len_delta_ms, None)]).expect("変更");
        flat_notes(&phrases)[1].timing.manual.expect("変えた")
    };
    let backward = moved(-30, -30);
    let forward = moved(30, 30);
    assert_eq!(base.start.0 - backward.start.0, 30 * FRAMES_PER_MS);
    assert_eq!(forward.start.0 - base.start.0, 30 * FRAMES_PER_MS);
    assert_eq!(base.len.0 - backward.len.0, 30 * FRAMES_PER_MS as u64);
    assert_eq!(forward.len.0 - base.len.0, 30 * FRAMES_PER_MS as u64);
}

#[test]
fn an_edit_without_cents_leaves_every_center_manual_none() {
    let analyzed = analyze(&mono_signal(), 1, RATE).expect("解析");
    let phrases = apply_edits(
        &analyzed,
        &[
            edit(1, 0, 0, None),
            edit(2, 20, 0, None),
            edit(3, 0, 40, None),
        ],
    )
    .expect("変更");
    for note in flat_notes(&phrases) {
        assert!(
            note.center.manual.is_none(),
            "移調量を省いたら音高に触れない"
        );
    }
}

#[test]
fn cents_are_added_to_the_base_pitch_of_only_the_edited_note() {
    let analyzed = analyze(&mono_signal(), 1, RATE).expect("解析");
    let before = flat_notes(&analyzed.phrases);
    let phrases = apply_edits(&analyzed, &[edit(2, 0, 0, Some(-300))]).expect("変更");
    let after = flat_notes(&phrases);
    assert!(after[0].center.manual.is_none());
    assert_eq!(
        after[1].center.manual,
        Some(Cents(before[1].center.base.0 - 300.0))
    );
    assert!(after[2].center.manual.is_none());
}

#[test]
fn edits_are_rejected_when_they_cannot_be_applied() {
    let analyzed = analyze(&mono_signal(), 1, RATE).expect("解析");
    let base = flat_notes(&analyzed.phrases)[0].timing.base;
    let start_ms = i32::try_from(base.start.0 / FRAMES_PER_MS).expect("収まる");
    let len_ms = i32::try_from(base.len.0 / FRAMES_PER_MS as u64).expect("収まる");

    let missing = apply_edits(&analyzed, &[edit(4, 0, 0, None)]);
    assert_eq!(
        missing.err().as_deref(),
        Some("ない音符の番号です: 4 (音符は 3 個)")
    );
    let zero = apply_edits(&analyzed, &[edit(0, 0, 0, None)]);
    assert_eq!(
        zero.err().as_deref(),
        Some("ない音符の番号です: 0 (音符は 3 個)")
    );
    let twice = apply_edits(&analyzed, &[edit(2, 0, 0, None), edit(2, 5, 0, None)]);
    assert_eq!(
        twice.err().as_deref(),
        Some("同じ音符の番号を 2 回指定しています: 2")
    );
    let before_source = apply_edits(&analyzed, &[edit(1, -(start_ms + 10), 0, None)]);
    assert_eq!(
        before_source.err().as_deref(),
        Some("変えた後の開始が音源の前になります: 1")
    );
    let too_short = apply_edits(&analyzed, &[edit(1, 0, -(len_ms + 10), None)]);
    assert_eq!(
        too_short.err().as_deref(),
        Some("変えた後の長さが 1 フレームより短くなります: 1")
    );
}

#[test]
fn parse_edit_reads_three_or_four_fields() {
    assert_eq!(parse_edit("12:-30:0"), Ok(edit(12, -30, 0, None)));
    assert_eq!(
        parse_edit("12:0:40:-1200"),
        Ok(edit(12, 0, 40, Some(-1200)))
    );
    assert_eq!(parse_edit("2:+30:0"), Ok(edit(2, 30, 0, None)));
    assert_eq!(parse_edit("3:0:+80:-300"), Ok(edit(3, 0, 80, Some(-300))));
}

#[test]
fn parse_edit_rejects_malformed_text() {
    for text in [
        "",
        "1",
        "1:2",
        "1:2:3:4:5",
        "a:0:0",
        "1:x:0",
        "1:0:y",
        "1:0:0:z",
        "-1:0:0",
        "1.5:0:0",
        "1:0.5:0",
        "::",
    ] {
        let result = parse_edit(text);
        assert!(result.is_err(), "{text:?}: {result:?}");
    }
    assert_eq!(
        parse_edit("1:2"),
        Err("変更の書き方が誤っています: 1:2".to_string())
    );
    assert!(parse_edit("1:0:0:1201").is_err());
    assert!(parse_edit("1:0:0:-1201").is_err());
    assert_eq!(parse_edit("1:0:0:1200"), Ok(edit(1, 0, 0, Some(1200))));
}

// ---- render_track (Review Focus 5) ----

#[test]
fn render_track_rejects_a_sample_count_that_is_not_a_multiple_of_the_channels() {
    let samples = stereo_signal();
    let analyzed = analyze(&samples, 2, RATE).expect("解析");
    let result = render_track(
        &samples[..samples.len() - 1],
        &analyzed,
        &analyzed.phrases,
        &TimeMapParams::default(),
        &TimeRenderParams::default(),
    );
    assert!(result.is_err());
}

#[test]
fn render_track_without_edits_returns_the_input() {
    let samples = mono_signal();
    let analyzed = analyze(&samples, 1, RATE).expect("解析");
    let (out, map) = render_track(
        &samples,
        &analyzed,
        &analyzed.phrases,
        &TimeMapParams::default(),
        &TimeRenderParams::default(),
    )
    .expect("書き出し");
    assert_same_bits(&out, &samples, "変更なしは入力と同じ");
    assert!(!map.has_time_edit());
}

// ---- 安全の規則 (L5) ----

fn assert_no_new_file(path: &Path) {
    assert!(!path.exists(), "出力のファイルがない: {}", path.display());
}

#[test]
fn l5_an_output_inside_the_work_tree_is_rejected() {
    let dir = TempDir::new("shift-timing-l5-tree");
    let input = write_input(dir.path(), "in.wav", 1, &mono_signal());
    let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("shift-timing-l5-output.wav");
    let result = run(&render_args(&input, &output, &["1:0:0"]), workspace_root());
    assert!(
        matches!(&result, Err(message) if message.starts_with("出力のファイルがリポジトリの作業ツリーの中にあります: ")),
        "{result:?}"
    );
    assert_no_new_file(&output);
}

#[test]
fn l5_an_output_equal_to_the_input_is_rejected() {
    let dir = TempDir::new("shift-timing-l5-same");
    let input = write_input(dir.path(), "in.wav", 1, &mono_signal());
    let before = fs::read(&input).unwrap();
    let result = run(&render_args(&input, &input, &["1:0:0"]), workspace_root());
    assert_eq!(result, Err("出力のファイルが入力と同じです".to_string()));
    assert_eq!(fs::read(&input).unwrap(), before, "入力は変わらない");
}

#[test]
fn l5_an_existing_output_is_not_overwritten() {
    let dir = TempDir::new("shift-timing-l5-exists");
    let input = write_input(dir.path(), "in.wav", 1, &mono_signal());
    let output = dir.path().join("out.wav");
    fs::write(&output, b"keep me").unwrap();
    let result = run(&render_args(&input, &output, &["1:0:0"]), workspace_root());
    assert!(
        matches!(&result, Err(message) if message.starts_with("出力のファイルがすでにあります: ")),
        "{result:?}"
    );
    assert_eq!(fs::read(&output).unwrap(), b"keep me");
}

#[test]
fn l5_argument_errors_write_nothing() {
    let dir = TempDir::new("shift-timing-l5-args");
    let input = write_input(dir.path(), "in.wav", 1, &mono_signal());
    let output = dir.path().join("out.wav");
    let before = fs::read(&input).unwrap();
    let i = input.display().to_string();
    let o = output.display().to_string();
    let cases: Vec<(Vec<String>, &str)> = vec![
        (vec!["render".into()], "使い方: "),
        (vec!["render".into(), i.clone()], "使い方: "),
        (vec!["render".into(), i.clone(), o.clone()], "使い方: "),
        (
            vec!["render".into(), i.clone(), o.clone(), "1:x:0".into()],
            "変更の書き方が誤っています: 1:x:0",
        ),
        (
            vec!["render".into(), i.clone(), o.clone(), "1:0".into()],
            "変更の書き方が誤っています: 1:0",
        ),
        (
            vec!["render".into(), i.clone(), o.clone(), "1:0:0:1201".into()],
            "移調量は",
        ),
        (
            vec![
                "render".into(),
                i.clone(),
                o.clone(),
                "2:0:0".into(),
                "2:5:0".into(),
            ],
            "同じ音符の番号を 2 回指定しています: 2",
        ),
    ];
    for (args, expected) in cases {
        let result = run(&args, workspace_root());
        assert!(
            matches!(&result, Err(message) if message.starts_with(expected)),
            "{args:?}: {result:?}"
        );
        assert_no_new_file(&output);
    }
    assert_eq!(fs::read(&input).unwrap(), before, "入力は変わらない");
}

#[test]
fn l5_argument_errors_are_returned_before_the_input_is_read() {
    let dir = TempDir::new("shift-timing-l5-order");
    let missing = dir.path().join("missing.wav");
    let output = dir.path().join("out.wav");
    let result = run(
        &render_args(&missing, &output, &["1:x:0"]),
        workspace_root(),
    );
    assert_eq!(result, Err("変更の書き方が誤っています: 1:x:0".to_string()));
}

#[test]
fn l5_a_duplicated_note_number_is_returned_before_the_input_is_read() {
    let dir = TempDir::new("shift-timing-l5-duplicate-order");
    let missing = dir.path().join("missing.wav");
    let output = dir.path().join("out.wav");
    let result = run(
        &render_args(&missing, &output, &["2:0:0", "2:5:0"]),
        workspace_root(),
    );
    assert_eq!(
        result,
        Err("同じ音符の番号を 2 回指定しています: 2".to_string())
    );
    assert_no_new_file(&output);
}

#[test]
fn l5_an_unreadable_input_is_reported() {
    let dir = TempDir::new("shift-timing-l5-unreadable");
    let missing = dir.path().join("missing.wav");
    let output = dir.path().join("out.wav");
    let result = run(
        &render_args(&missing, &output, &["1:0:0"]),
        workspace_root(),
    );
    assert!(
        matches!(&result, Err(message) if message.starts_with("入力を読めません: ")),
        "{result:?}"
    );
    assert_no_new_file(&output);
}

#[test]
fn l5_a_note_number_that_does_not_exist_is_rejected() {
    let dir = TempDir::new("shift-timing-l5-number");
    let input = write_input(dir.path(), "in.wav", 1, &mono_signal());
    let output = dir.path().join("out.wav");
    let before = fs::read(&input).unwrap();
    let result = run(&render_args(&input, &output, &["4:0:0"]), workspace_root());
    assert_eq!(
        result,
        Err("ない音符の番号です: 4 (音符は 3 個)".to_string())
    );
    assert_no_new_file(&output);
    assert_eq!(fs::read(&input).unwrap(), before, "入力は変わらない");
}
