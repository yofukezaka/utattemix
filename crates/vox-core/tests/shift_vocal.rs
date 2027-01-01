//! 試聴のコマンド `shift_vocal` (R12、R13、f250 の T3): 合成信号の WAV (一時フォルダ) を `run` に渡し、出力の WAV を
//! `plan_segments` と `PsolaRenderer` で直接作った結果と比べる。 リポジトリは、一時フォルダに作った疑似のもの
//! (`.git` フォルダを持つ main と、`.git` ファイルを持つ worktree) を `workspace_root` に渡す。

use std::fs;
use std::path::{Path, PathBuf};

use vox_analysis::{
    AnalysisProgress, METHOD_VERSION, PITCH_MARK_METHOD_VERSION, Pyin, ReferenceSettings,
    analyze_reference_vocal, analyze_reference_vocal_with, analyze_vocal, estimate_pitch_marks,
};
use vox_core::dev::shift_vocal::{AnalysisChoice, Prepared, prepare, prepare_with, render, run};
use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, FrameCount, Note, PitchMarks, SourceHash, SourceRange,
};
use vox_render::{
    PhraseRenderInput, PlannedSegment, PsolaRenderer, SourceSamples, VoiceRenderer, plan_segments,
};
use vox_testkit::{SynthNote, TempDir, note_sequence, wav_f32};

const RATE: u32 = 48000;
const USAGE: &str = "使い方: shift_vocal <ボーカルのファイル> <移調量 (セント)> <出力のファイル> [--analysis <vocal|reference>]";

/// 8 倍音の 2 つの音符 (220 Hz 付近と 262 Hz 付近) を持つ 1.4 秒の信号。
fn mono_signal() -> Vec<f32> {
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

/// 左は `mono_signal`、右はその 0.5 倍のインターリーブ。
fn stereo_signal() -> Vec<f32> {
    mono_signal()
        .into_iter()
        .flat_map(|sample| [sample, sample * 0.5])
        .collect()
}

fn signal(channels: u16) -> Vec<f32> {
    if channels == 1 {
        mono_signal()
    } else {
        stereo_signal()
    }
}

/// テストのためのインメモリの音源。
struct TestSource {
    samples: Vec<f32>,
    channels: u16,
}

// SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す。
// `frames()` は `len / channels` で、`samples` は `signal(channels)` か `wide_signal()` の写し。 前者はモノラル
// (1 チャンネル) か、モノラルの各サンプルを 2 つに並べたステレオ (2 チャンネル)、後者は 2 つずつ並べた
// ステレオなので割り切れ、長さは `frames() × channels()` になる。
unsafe impl SourceSamples for TestSource {
    fn interleaved(&self) -> &[f32] {
        &self.samples
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn frames(&self) -> FrameCount {
        FrameCount((self.samples.len() / usize::from(self.channels)) as u64)
    }
}

/// `plan_segments` の計画を、`PsolaRenderer` を直接呼んで並べた出力。 `run` の実装を通らない。
fn direct_output(samples: &[f32], channels: u16, prepared: &Prepared) -> Vec<f32> {
    let source = TestSource {
        samples: samples.to_vec(),
        channels,
    };
    let channel_count = usize::from(channels);
    let mut output = Vec::new();
    for segment in &prepared.segments {
        match segment {
            PlannedSegment::Source(range) => {
                let start = range.start.0 as usize * channel_count;
                let end = range.end.0 as usize * channel_count;
                output.extend_from_slice(&samples[start..end]);
            }
            PlannedSegment::Render { phrase, range } => {
                let rendered = PsolaRenderer.render(&PhraseRenderInput {
                    source: &source,
                    phrase,
                    range: *range,
                    target: *range,
                    frames: &prepared.frames,
                    pitch_marks: &prepared.pitch_marks,
                });
                assert_eq!(rendered.range, *range);
                output.extend_from_slice(&rendered.samples);
            }
        }
    }
    output
}

/// 出力の WAV から 32-bit float のサンプルを取り出す。 ヘッダーも確かめる。
fn read_float_wav(path: &Path, channels: u16, sample_rate: u32) -> Vec<f32> {
    let bytes = fs::read(path).unwrap_or_default();
    assert!(bytes.len() >= 44, "出力の WAV がない: {}", path.display());
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    assert_eq!(
        u16::from_le_bytes([bytes[20], bytes[21]]),
        3,
        "float の形式"
    );
    assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), channels);
    assert_eq!(
        u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
        sample_rate
    );
    assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 32);
    let (chunks, rest) = bytes[44..].as_chunks::<4>();
    assert!(rest.is_empty(), "サンプルの端数のバイトがない");
    let samples: Vec<f32> = chunks
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect();
    // ヘッダーまで含めて、vox-testkit の `wav_f32` と同じバイト列
    assert_eq!(bytes, wav_f32(channels, sample_rate, &samples));
    samples
}

fn assert_bits_equal(actual: &[f32], expected: &[f32], what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}: 長さ");
    let first_difference = actual
        .iter()
        .zip(expected)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(first_difference, None, "{what}: 最初に違うサンプルの位置");
}

/// 一時フォルダに作る疑似のリポジトリ。
///
/// - `main`: `.git` フォルダを持つ main のチェックアウト。 worktree `wt` と `wt2` を `.git/worktrees` に持つ
/// - `wt`・`wt2`: `.git` ファイルを持つ worktree
/// - `outside`: どれの外でもある、入力と出力の置き場所
struct Repo {
    _root: TempDir,
    root_path: PathBuf,
    main: PathBuf,
    worktree: PathBuf,
    other_worktree: PathBuf,
    outside: PathBuf,
}

fn slashed(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

fn link_worktree(main: &Path, worktree: &Path, name: &str) {
    let admin = main.join(".git").join("worktrees").join(name);
    fs::create_dir_all(&admin).unwrap();
    fs::write(
        admin.join("gitdir"),
        format!("{}/.git\n", slashed(worktree)),
    )
    .unwrap();
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    fs::create_dir_all(worktree).unwrap();
    fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", slashed(&admin)),
    )
    .unwrap();
}

fn repo() -> Repo {
    let root = TempDir::new("shift-vocal");
    let root_path = root.path().to_path_buf();
    let main = root_path.join("main");
    let worktree = root_path.join("wt");
    let other_worktree = root_path.join("wt2");
    let outside = root_path.join("outside");
    fs::create_dir_all(main.join(".git")).unwrap();
    fs::create_dir_all(main.join("sub")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    link_worktree(&main, &worktree, "wt");
    link_worktree(&main, &other_worktree, "wt2");
    fs::create_dir_all(worktree.join("sub")).unwrap();
    Repo {
        _root: root,
        root_path,
        main,
        worktree,
        other_worktree,
        outside,
    }
}

fn write_input(path: &Path, channels: u16, samples: &[f32]) {
    fs::write(path, wav_f32(channels, RATE, samples)).unwrap();
}

fn args(input: &Path, shift: &str, output: &Path) -> Vec<String> {
    vec![
        input.display().to_string(),
        shift.to_string(),
        output.display().to_string(),
    ]
}

// ---- R12 ----

#[test]
fn r12_mono_output_has_the_input_format_and_matches_the_direct_render() {
    let repo = repo();
    let samples = signal(1);
    let input = repo.outside.join("in.wav");
    let output = repo.outside.join("out.wav");
    write_input(&input, 1, &samples);

    let result = run(&args(&input, "200", &output), &repo.worktree);
    assert_eq!(result, Ok(()));

    let written = read_float_wav(&output, 1, RATE);
    assert_eq!(written.len(), samples.len(), "フレーム数");
    let prepared = prepare(&samples, 1, RATE, 200);
    assert!(prepared.is_ok(), "{:?}", prepared.as_ref().err());
    let prepared = prepared.unwrap();
    // 計画は、フレーズからアプリの再生と同じ `plan_segments` で作ったもの
    assert_eq!(
        prepared.segments,
        plan_segments(&prepared.phrases, FrameCount(samples.len() as u64), RATE)
    );
    // 検査が空振りしない: 音符があり、レンダリングする範囲がある
    assert!(!prepared.phrases.is_empty(), "解析が音符を見つけた");
    let renders: Vec<SourceRange> = prepared
        .segments
        .iter()
        .filter_map(|segment| match segment {
            PlannedSegment::Render { range, .. } => Some(*range),
            PlannedSegment::Source(_) => None,
        })
        .collect();
    assert!(!renders.is_empty(), "レンダリングする範囲がある");
    assert_bits_equal(
        &written,
        &direct_output(&samples, 1, &prepared),
        "直接のレンダリング",
    );
    // 音源を参照する範囲は入力とビット単位で同じ。 レンダリングする範囲のどこかは入力と違う
    let mut cursor = 0usize;
    let mut rendered_differs = false;
    for segment in &prepared.segments {
        let (range, is_source) = match segment {
            PlannedSegment::Source(range) => (*range, true),
            PlannedSegment::Render { range, .. } => (*range, false),
        };
        assert_eq!(range.start.0 as usize, cursor, "範囲が隙間なく並ぶ");
        cursor = range.end.0 as usize;
        let part = range.start.0 as usize..range.end.0 as usize;
        if is_source {
            assert_bits_equal(&written[part.clone()], &samples[part], "音源を参照する範囲");
        } else if written[part.clone()] != samples[part] {
            rendered_differs = true;
        }
    }
    assert_eq!(cursor, samples.len());
    assert!(rendered_differs, "レンダリングした範囲は入力と違う");
}

#[test]
fn r12_stereo_output_has_the_input_format_and_matches_the_direct_render() {
    let repo = repo();
    let samples = signal(2);
    let input = repo.outside.join("in.wav");
    let output = repo.outside.join("out.wav");
    write_input(&input, 2, &samples);

    let result = run(&args(&input, "-200", &output), &repo.worktree);
    assert_eq!(result, Ok(()));

    let written = read_float_wav(&output, 2, RATE);
    assert_eq!(written.len(), samples.len(), "フレーム数 × チャンネル数");
    let prepared = prepare(&samples, 2, RATE, -200);
    assert!(prepared.is_ok(), "{:?}", prepared.as_ref().err());
    let prepared = prepared.unwrap();
    assert_eq!(
        prepared.segments,
        plan_segments(
            &prepared.phrases,
            FrameCount(samples.len() as u64 / 2),
            RATE
        )
    );
    assert!(
        prepared
            .segments
            .iter()
            .any(|segment| matches!(segment, PlannedSegment::Render { .. })),
        "レンダリングする範囲がある"
    );
    assert_bits_equal(
        &written,
        &direct_output(&samples, 2, &prepared),
        "直接のレンダリング",
    );
    assert!(written != samples, "移調した出力は入力と違う");
}

#[test]
fn r12_prepare_sets_every_center_to_the_analysis_value_plus_the_shift() {
    let samples = signal(1);
    let shifted = prepare(&samples, 1, RATE, 300);
    assert!(shifted.is_ok(), "{:?}", shifted.as_ref().err());
    let shifted = shifted.unwrap();
    let notes: Vec<&Note> = shifted
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .collect();
    assert!(!notes.is_empty());
    for note in notes {
        assert_eq!(note.center.manual, Some(Cents(note.center.base.0 + 300.0)));
        assert_eq!(note.modulation_scale.manual, None);
        assert_eq!(note.drift_scale.manual, None);
        assert!(!note.muted);
    }
    assert_eq!(shifted.sample_rate, RATE);
    assert_eq!(shifted.channels, 1);
}

#[test]
fn r12_zero_shift_references_the_source_and_output_equals_input() {
    let repo = repo();
    for channels in [1u16, 2] {
        let samples = signal(channels);
        let input = repo.outside.join(format!("in{channels}.wav"));
        let output = repo.outside.join(format!("out{channels}.wav"));
        write_input(&input, channels, &samples);

        let result = run(&args(&input, "0", &output), &repo.worktree);
        assert_eq!(result, Ok(()));

        let written = read_float_wav(&output, channels, RATE);
        assert_bits_equal(&written, &samples, "移調量 0 の出力");
        let prepared = prepare(&samples, channels, RATE, 0);
        assert!(prepared.is_ok(), "{:?}", prepared.as_ref().err());
        let prepared = prepared.unwrap();
        // 音符はあり (検査が空振りしない)、manual は解析値と同じで、計画は音源の全体を参照する 1 つ
        assert!(!prepared.phrases.is_empty());
        for note in prepared.phrases.iter().flat_map(|phrase| phrase.notes()) {
            assert_eq!(note.center.manual, Some(note.center.base));
        }
        assert_eq!(
            prepared.segments,
            [PlannedSegment::Source(SourceRange {
                start: vox_model::SourceFrame(0),
                end: vox_model::SourceFrame((samples.len() / usize::from(channels)) as u64),
            })]
        );
        assert_bits_equal(&render(&samples, &prepared), &samples, "render の結果");
    }
}

#[test]
fn r12_shift_limits_are_accepted_and_values_beyond_them_are_rejected() {
    let repo = repo();
    let samples = signal(1);
    let input = repo.outside.join("in.wav");
    write_input(&input, 1, &samples);
    for accepted in ["-1200", "1200"] {
        let output = repo.outside.join(format!("ok{accepted}.wav"));
        let result = run(&args(&input, accepted, &output), &repo.worktree);
        assert_eq!(result, Ok(()), "{accepted}");
        let written = read_float_wav(&output, 1, RATE);
        assert_eq!(written.len(), samples.len(), "{accepted}");
    }
    for rejected in ["-1201", "1201", "1.5", "abc", "", "99999999999"] {
        let output = repo.outside.join("rejected.wav");
        let result = run(&args(&input, rejected, &output), &repo.worktree);
        assert_eq!(
            result,
            Err(format!(
                "移調量は -1200 以上 1200 以下の整数で指定してください: {rejected}"
            ))
        );
        assert!(!output.exists(), "{rejected}: 何も書かない");
    }
}

#[test]
fn r12_prepare_rejects_a_sample_rate_outside_the_analysis_range() {
    let samples = vec![0.0f32; 1000];
    for rate in [7999u32, 384_001] {
        let result = prepare(&samples, 1, rate, 100);
        assert_eq!(
            result.err(),
            Some(format!("サンプルレートが対応の範囲の外です: {rate} Hz"))
        );
    }
}

#[test]
fn r12_prepare_accepts_the_upper_end_of_the_analysis_range() {
    let samples = vec![0.0f32; 1000];
    let result = prepare(&samples, 1, 384_000, 100);
    assert_eq!(result.err(), None);
}

// ---- R13 ----

/// `input` を読んで `output` へ書く `run` が、`accepts` の通る文で `Err` になり、何も書かず (一時フォルダの
/// ファイルとフォルダの一覧と大きさが変わらず)、入力のバイト列も変えていないこと。 `input` がなければ、
/// なかったままであること。
fn assert_run_rejected(
    repo: &Repo,
    workspace_root: &Path,
    input: &Path,
    output: &Path,
    accepts: impl Fn(&str) -> bool,
) {
    let input_bytes = fs::read(input).ok();
    let before = listing(&repo.root_path);

    let result = run(&args(input, "100", output), workspace_root);
    assert!(
        matches!(&result, Err(message) if accepts(message)),
        "{} -> {result:?}",
        output.display()
    );

    assert_eq!(fs::read(input).ok(), input_bytes, "入力のバイト列");
    assert_eq!(listing(&repo.root_path), before, "何も書かない");
}

/// `outside/in.wav` を入力に、`run` が `expected` の文で拒むこと (`assert_run_rejected`)。
fn assert_rejected(repo: &Repo, workspace_root: &Path, output: &Path, expected: &str) {
    let input = repo.outside.join("in.wav");
    write_input(&input, 1, &mono_signal());
    assert_run_rejected(repo, workspace_root, &input, output, |message| {
        message == expected
    });
}

/// フォルダの下のすべてのファイルとフォルダ (パスと、ファイルは大きさ)。
fn listing(root: &Path) -> Vec<(PathBuf, u64)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
        let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
        entries.sort_by_key(|entry| entry.path());
        for entry in entries {
            let path = entry.path();
            let metadata = entry.metadata().unwrap();
            out.push((path.clone(), metadata.len()));
            if metadata.is_dir() {
                walk(&path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

fn inside_message(output: &Path) -> String {
    format!(
        "出力のファイルがリポジトリの作業ツリーの中にあります: {}",
        output.display()
    )
}

#[test]
fn r13_an_output_inside_the_worktree_is_rejected() {
    let repo = repo();
    for output in [
        repo.worktree.join("out.wav"),
        repo.worktree.join("sub").join("out.wav"),
    ] {
        assert_rejected(&repo, &repo.worktree, &output, &inside_message(&output));
    }
}

#[test]
fn r13_an_output_inside_the_main_checkout_is_rejected_when_run_from_a_worktree() {
    let repo = repo();
    for output in [
        repo.main.join("out.wav"),
        repo.main.join("sub").join("out.wav"),
    ] {
        assert_rejected(&repo, &repo.worktree, &output, &inside_message(&output));
    }
}

#[test]
fn r13_an_output_inside_another_worktree_is_rejected_when_run_from_main() {
    let repo = repo();
    let output = repo.other_worktree.join("out.wav");
    assert_rejected(&repo, &repo.main, &output, &inside_message(&output));
    // 実行した main の中も、worktree の中も拒む
    let in_main = repo.main.join("out.wav");
    assert_rejected(&repo, &repo.main, &in_main, &inside_message(&in_main));
    let in_worktree = repo.worktree.join("out.wav");
    assert_rejected(
        &repo,
        &repo.main,
        &in_worktree,
        &inside_message(&in_worktree),
    );
}

#[test]
fn r13_a_path_with_dot_dot_that_leads_into_the_repository_is_rejected() {
    let repo = repo();
    // outside/../wt/out.wav は wt の中
    let into_worktree = repo.outside.join("..").join("wt").join("out.wav");
    assert_rejected(
        &repo,
        &repo.worktree,
        &into_worktree,
        &inside_message(&into_worktree),
    );
    let into_main = repo
        .outside
        .join("..")
        .join("main")
        .join("sub")
        .join("out.wav");
    assert_rejected(
        &repo,
        &repo.worktree,
        &into_main,
        &inside_message(&into_main),
    );
}

#[test]
fn r13_a_path_that_differs_only_in_case_is_not_a_way_around() {
    let repo = repo();
    let input = repo.outside.join("in.wav");
    write_input(&input, 1, &mono_signal());
    let upper = repo.root_path.join("WT").join("out.wav");
    if cfg!(windows) {
        // 大文字小文字を区別しないファイルシステムでは、作業ツリーの中として拒む
        assert_rejected(&repo, &repo.worktree, &upper, &inside_message(&upper));
    } else {
        // 区別するファイルシステムでは、`WT` というフォルダがないので、どのみち書かない
        assert_run_rejected(&repo, &repo.worktree, &input, &upper, |_| true);
    }
    assert!(!repo.worktree.join("out.wav").exists());
    assert!(!upper.exists());
}

#[test]
fn r13_an_output_that_is_the_input_is_rejected() {
    let repo = repo();
    let input = repo.outside.join("in.wav");
    // 同じパス、`..` を含む別の書き方
    assert_rejected(
        &repo,
        &repo.worktree,
        &input,
        "出力のファイルが入力と同じです",
    );
    let alias = repo.outside.join("..").join("outside").join("in.wav");
    assert_rejected(
        &repo,
        &repo.worktree,
        &alias,
        "出力のファイルが入力と同じです",
    );
}

#[test]
fn r13_an_existing_output_is_rejected_and_left_unchanged() {
    let repo = repo();
    let existing = repo.outside.join("existing.wav");
    fs::write(&existing, b"keep me").unwrap();
    assert_rejected(
        &repo,
        &repo.worktree,
        &existing,
        &format!("出力のファイルがすでにあります: {}", existing.display()),
    );
    assert_eq!(fs::read(&existing).unwrap(), b"keep me");
}

#[test]
fn r13_wrong_argument_counts_are_rejected_with_the_usage() {
    let repo = repo();
    let input = repo.outside.join("in.wav");
    write_input(&input, 1, &mono_signal());
    let two = vec![input.display().to_string(), "100".to_string()];
    assert_eq!(run(&two, &repo.worktree), Err(USAGE.to_string()));
    assert_eq!(run(&[], &repo.worktree), Err(USAGE.to_string()));
    let four = vec![
        input.display().to_string(),
        "100".to_string(),
        repo.outside.join("out.wav").display().to_string(),
        "extra".to_string(),
    ];
    assert_eq!(run(&four, &repo.worktree), Err(USAGE.to_string()));
    assert!(!repo.outside.join("out.wav").exists());
}

#[test]
fn r13_an_unreadable_input_is_rejected() {
    let repo = repo();
    let output = repo.outside.join("out.wav");
    let unreadable = |message: &str| message.starts_with("入力を読めません: ");
    // ファイルがない
    let missing = repo.outside.join("missing.wav");
    assert_run_rejected(&repo, &repo.worktree, &missing, &output, unreadable);
    assert!(!missing.exists());
    // 音声でないファイル
    let text = repo.outside.join("text.wav");
    fs::write(&text, b"this is not audio").unwrap();
    assert_run_rejected(&repo, &repo.worktree, &text, &output, unreadable);
    assert_eq!(fs::read(&text).unwrap(), b"this is not audio");
    assert!(!output.exists());
}

#[test]
fn r13_an_output_folder_that_does_not_exist_is_rejected_without_creating_it() {
    let repo = repo();
    let input = repo.outside.join("in.wav");
    write_input(&input, 1, &mono_signal());
    let unresolved = |message: &str| message.starts_with("出力のフォルダを確認できません: ");
    // 親のフォルダがない (作業ツリーの外でも、中でも作らない)
    let missing_outside = repo.outside.join("no-such-folder").join("out.wav");
    assert_run_rejected(&repo, &repo.worktree, &input, &missing_outside, unresolved);
    assert!(!repo.outside.join("no-such-folder").exists());
    let missing_inside = repo.worktree.join("no-such-folder").join("out.wav");
    assert_run_rejected(&repo, &repo.worktree, &input, &missing_inside, unresolved);
    assert!(!repo.worktree.join("no-such-folder").exists());
    // 親がファイル
    let under_a_file = input.join("out.wav");
    assert_run_rejected(&repo, &repo.worktree, &input, &under_a_file, unresolved);
}

/// `mklink /J` でジャンクション `link` を作って `target` を指す。 作れなければ `false` を返す。
/// 呼び出し側は、作れないときにテストを失敗させる。
#[cfg(windows)]
fn make_junction(link: &Path, target: &Path) -> bool {
    std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|result| result.status.success())
        && link.is_dir()
}

#[cfg(windows)]
#[test]
fn r13_an_output_through_a_junction_into_the_repository_is_rejected() {
    let repo = repo();
    let link = repo.outside.join("junction-to-worktree");
    assert!(
        make_junction(&link, &repo.worktree),
        "ジャンクションを作れない: {link:?} -> {:?}",
        repo.worktree
    );
    let output = link.join("out.wav");
    assert_rejected(&repo, &repo.worktree, &output, &inside_message(&output));
    assert!(!repo.worktree.join("out.wav").exists());
    // ジャンクションの先 (main) でも同じ
    let main_link = repo.outside.join("junction-to-main");
    assert!(
        make_junction(&main_link, &repo.main),
        "ジャンクションを作れない: {main_link:?} -> {:?}",
        repo.main
    );
    let output = main_link.join("sub").join("out.wav");
    assert_rejected(&repo, &repo.worktree, &output, &inside_message(&output));
    let _ = fs::remove_dir(&main_link);
    let _ = fs::remove_dir(&link);
}

/// `D:\a\b` を `\\localhost\D$\a\b` にする (管理共有の UNC の別名)。 ドライブ文字がなければ `None`。
#[cfg(windows)]
fn admin_share_alias(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    let mut chars = text.chars();
    let drive = chars.next()?;
    (drive.is_ascii_alphabetic() && chars.next() == Some(':')).then(|| {
        PathBuf::from(format!(
            r"\\localhost\{}$\{}",
            drive.to_ascii_uppercase(),
            text[2..].trim_start_matches('\\')
        ))
    })
}

#[cfg(windows)]
#[test]
fn r13_a_unc_alias_of_the_repository_is_rejected() {
    let repo = repo();
    let Some(main_alias) = admin_share_alias(&repo.main) else {
        eprintln!("ドライブ文字のパスでないので、このテストを飛ばす");
        return;
    };
    // 管理共有に届かない環境 (共有が無効、権限がない) では飛ばす
    if !main_alias.is_dir() {
        eprintln!(
            "管理共有に届かないので、このテストを飛ばす: {}",
            main_alias.display()
        );
        return;
    }
    let output = main_alias.join("out.wav");
    let message = format!(
        "出力のファイルがネットワークのパス (UNC) です: {}",
        output.display()
    );
    assert_rejected(&repo, &repo.worktree, &output, &message);
    assert!(!repo.main.join("out.wav").exists());
}

#[test]
fn r13_an_output_outside_the_repository_is_written() {
    let repo = repo();
    let samples = mono_signal();
    let input = repo.outside.join("in.wav");
    write_input(&input, 1, &samples);
    let input_bytes = fs::read(&input).unwrap();
    // 実行する worktree と main の外 (別のフォルダ。 root の直下も外)
    let nested = repo.outside.join("nested");
    fs::create_dir_all(&nested).unwrap();
    for output in [repo.outside.join("out.wav"), nested.join("out.wav")] {
        let result = run(&args(&input, "100", &output), &repo.worktree);
        assert_eq!(result, Ok(()), "{}", output.display());
        assert_eq!(read_float_wav(&output, 1, RATE).len(), samples.len());
    }
    assert_eq!(fs::read(&input).unwrap(), input_bytes, "入力のバイト列");
}

// ---- f250 T3 ----

/// 進捗を受け取らず、キャンセルもしない `AnalysisProgress`。
struct NoProgress;

impl AnalysisProgress for NoProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// 左右に広がった信号。 左は `mono_signal` + w、右は `mono_signal` − 0.5 × w。 w は別の高さの音
/// (振幅は `note_sequence` の 0.3 倍)。
fn wide_signal() -> Vec<f32> {
    let side = note_sequence(
        RATE,
        1.4,
        &[
            SynthNote {
                start: 0.2,
                end: 0.7,
                cents: 6400.0,
            },
            SynthNote {
                start: 0.8,
                end: 1.3,
                cents: 6700.0,
            },
        ],
    );
    mono_signal()
        .into_iter()
        .zip(side)
        .flat_map(|(center, side)| {
            let w = side * 0.3;
            [center + w, center - w * 0.5]
        })
        .collect()
}

/// ステレオの (L+R)/2。
fn average(samples: &[f32]) -> Vec<f32> {
    let (frames, rest) = samples.as_chunks::<2>();
    assert!(rest.is_empty());
    frames
        .iter()
        .map(|frame| (frame[0] + frame[1]) / 2.0)
        .collect()
}

/// チャンネル交互の PCM に `analyze_reference_vocal` を直接かけたフレームの値。
fn reference_frames(samples: &[f32], channels: u16) -> AnalysisFrames {
    analyze_reference_vocal(samples, channels, RATE, &Pyin::new(), &NoProgress)
        .expect("解析の結果")
        .frames
}

/// モノラルの PCM に `analyze_vocal` を直接かけたフレームの値。
fn vocal_frames(mono: &[f32]) -> AnalysisFrames {
    analyze_vocal(mono, RATE, &Pyin::new(), &NoProgress)
        .expect("解析の結果")
        .frames
}

/// `estimate_pitch_marks` を直接呼んだ値から作った、ハッシュが 0 のピッチマーク。
fn direct_pitch_marks(mono: &[f32], frames: &AnalysisFrames) -> PitchMarks {
    let marks = estimate_pitch_marks(mono, RATE, frames, &NoProgress).expect("ピッチマーク");
    PitchMarks::new(
        SourceHash([0; 32]),
        AnalysisHash([0; 32]),
        RATE,
        PITCH_MARK_METHOD_VERSION,
        marks,
    )
    .expect("ピッチマークが狭義に増える")
}

/// `wide_signal` に「弱」がかかり、2 つの解析のフレームの値が (版の番号のほかにも) 違うことを確かめる。
/// 違わなければ、このあとの検査は解析の取り違えを見つけられない。
fn assert_wide_signal_separates_the_analyses(samples: &[f32]) {
    let details = analyze_reference_vocal_with(
        samples,
        2,
        RATE,
        &Pyin::new(),
        &ReferenceSettings::default(),
        &NoProgress,
    )
    .expect("解析の結果");
    assert!(details.center.applied, "「弱」がかかる");
    let vocal = vocal_frames(&average(samples));
    assert!(
        details.output.frames.f0() != vocal.f0()
            || details.output.frames.loudness_db() != vocal.loudness_db(),
        "2 つの解析のフレームの値が違う"
    );
}

fn analysis_args(input: &Path, shift: &str, output: &Path, extra: &[&str]) -> Vec<String> {
    let mut list = args(input, shift, output);
    list.extend(extra.iter().map(|arg| arg.to_string()));
    list
}

#[test]
fn f250_vocal_choice_matches_analyze_vocal() {
    let samples = wide_signal();
    assert_wide_signal_separates_the_analyses(&samples);
    let plain = prepare(&samples, 2, RATE, 200).expect("解析");
    let chosen = prepare_with(&samples, 2, RATE, 200, AnalysisChoice::Vocal).expect("解析");
    assert_eq!(chosen.frames, plain.frames);
    assert_eq!(chosen.pitch_marks, plain.pitch_marks);
    assert_eq!(chosen.phrases, plain.phrases);
    assert_eq!(chosen.segments, plain.segments);
    assert_eq!(plain.frames, vocal_frames(&average(&samples)));
    assert_eq!(plain.frames.method_version(), METHOD_VERSION);
}

#[test]
fn f250_reference_choice_uses_the_reference_analysis() {
    let samples = wide_signal();
    assert_wide_signal_separates_the_analyses(&samples);
    let prepared = prepare_with(&samples, 2, RATE, 200, AnalysisChoice::Reference).expect("解析");
    assert_eq!(prepared.frames.method_version(), 1_000_001);
    assert_eq!(prepared.frames, reference_frames(&samples, 2));
    assert_ne!(prepared.frames, vocal_frames(&average(&samples)));
    let notes: Vec<&Note> = prepared
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .collect();
    assert!(!notes.is_empty(), "解析が音符を見つけた");
    for note in notes {
        assert_eq!(note.center.manual, Some(Cents(note.center.base.0 + 200.0)));
    }
}

#[test]
fn f250_reference_pitch_marks_come_from_the_plain_average() {
    let samples = wide_signal();
    assert_wide_signal_separates_the_analyses(&samples);
    let frames = reference_frames(&samples, 2);
    let expected = direct_pitch_marks(&average(&samples), &frames);
    // 検査が空振りしない: 中央の音だけや、左だけから求めると、違うマークになる
    assert_ne!(expected, direct_pitch_marks(&mono_signal(), &frames));
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    assert_ne!(expected, direct_pitch_marks(&left, &frames));

    let prepared = prepare_with(&samples, 2, RATE, 200, AnalysisChoice::Reference).expect("解析");
    assert_eq!(prepared.pitch_marks, expected);
}

#[test]
fn f250_run_with_reference_writes_the_reference_render() {
    let repo = repo();
    let samples = wide_signal();
    let input = repo.outside.join("in.wav");
    let output = repo.outside.join("reference.wav");
    let omitted = repo.outside.join("omitted.wav");
    write_input(&input, 2, &samples);

    let result = run(
        &analysis_args(&input, "200", &output, &["--analysis", "reference"]),
        &repo.worktree,
    );
    assert_eq!(result, Ok(()));
    assert_eq!(run(&args(&input, "200", &omitted), &repo.worktree), Ok(()));

    let written = read_float_wav(&output, 2, RATE);
    let prepared = prepare_with(&samples, 2, RATE, 200, AnalysisChoice::Reference).expect("解析");
    assert_bits_equal(
        &written,
        &direct_output(&samples, 2, &prepared),
        "直接のレンダリング",
    );
    assert!(
        written != read_float_wav(&omitted, 2, RATE),
        "省略したときの出力と違う"
    );
}

#[test]
fn f250_run_without_the_option_equals_vocal() {
    let repo = repo();
    let samples = wide_signal();
    let input = repo.outside.join("in.wav");
    let omitted = repo.outside.join("omitted.wav");
    let vocal = repo.outside.join("vocal.wav");
    write_input(&input, 2, &samples);

    assert_eq!(run(&args(&input, "200", &omitted), &repo.worktree), Ok(()));
    let result = run(
        &analysis_args(&input, "200", &vocal, &["--analysis", "vocal"]),
        &repo.worktree,
    );
    assert_eq!(result, Ok(()));

    assert_bits_equal(
        &read_float_wav(&vocal, 2, RATE),
        &read_float_wav(&omitted, 2, RATE),
        "--analysis vocal の出力",
    );
}

#[test]
fn f250_reference_accepts_mono() {
    let samples = mono_signal();
    let result = prepare_with(&samples, 1, RATE, 200, AnalysisChoice::Reference);
    assert!(result.is_ok(), "{:?}", result.as_ref().err());
    let prepared = result.unwrap();
    assert_eq!(prepared.frames, reference_frames(&samples, 1));
    assert!(
        prepared
            .segments
            .iter()
            .any(|segment| matches!(segment, PlannedSegment::Render { .. })),
        "レンダリングする範囲がある"
    );
}

#[test]
fn f250_reference_rejects_a_sample_rate_outside_the_range() {
    for channels in [1u16, 2] {
        let samples = vec![0.0f32; 1000];
        for rate in [7999u32, 384_001] {
            let result = prepare_with(&samples, channels, rate, 100, AnalysisChoice::Reference);
            assert_eq!(
                result.err(),
                Some(format!("サンプルレートが対応の範囲の外です: {rate} Hz"))
            );
        }
        for rate in [8000u32, 384_000] {
            let result = prepare_with(&samples, channels, rate, 100, AnalysisChoice::Reference);
            assert_eq!(result.err(), None, "{rate}");
        }
    }
}

#[test]
fn f250_invalid_analysis_arguments_are_rejected() {
    let repo = repo();
    let input = repo.outside.join("in.wav");
    let output = repo.outside.join("out.wav");
    write_input(&input, 1, &mono_signal());
    let unknown = "--analysis は vocal か reference で指定してください: other";
    let cases: [(&[&str], &str); 5] = [
        (&["--analysis"], USAGE),
        (&["--analysis", "other"], unknown),
        (&["--analysis", "vocal", "--analysis", "reference"], USAGE),
        (&["--other", "vocal"], USAGE),
        (&["extra"], USAGE),
    ];
    for (extra, expected) in cases {
        let before = listing(&repo.root_path);
        let result = run(
            &analysis_args(&input, "100", &output, extra),
            &repo.worktree,
        );
        assert_eq!(result, Err(expected.to_string()), "{extra:?}");
        assert!(!output.exists(), "{extra:?}: 出力がない");
        assert_eq!(listing(&repo.root_path), before, "{extra:?}: 何も書かない");
    }
}

#[test]
fn f250_reference_output_inside_the_worktree_is_rejected() {
    let repo = repo();
    let input = repo.outside.join("in.wav");
    write_input(&input, 1, &mono_signal());
    let output = repo.worktree.join("out.wav");
    let result = run(
        &analysis_args(&input, "100", &output, &["--analysis", "reference"]),
        &repo.worktree,
    );
    assert_eq!(result, Err(inside_message(&output)));
    assert!(!output.exists());
}
