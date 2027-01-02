//! 試聴のコマンド `shift_vocal` の本体。 ボーカルのファイルを解析し、すべての音符の中心音高を `移調量` セント
//! だけ動かして、アプリの再生と同じ計画 (`plan_segments`) と同じレンダラー (`PsolaRenderer`) で作った音を、
//! 32-bit float の WAV に書く。 `examples/shift_vocal.rs` は `run` を呼ぶだけで、処理は `prepare_with` と `render` に
//! 分けてテストする。
//!
//! 解析は、歌ってみたボーカルの解析とお手本の解析を `--analysis` で選べる (`AnalysisChoice`)。
//!
//! 入力の音声ファイルは変更しない。 PCM のキャッシュも書かない (デコードした音はメモリに集める)。 出力のファイルの
//! 安全の規則 (作業ツリーの中・入力と同じ・すでにあるファイルには書かない、など) は `safe_output` に従う。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use vox_analysis::{
    AnalysisProgress, PITCH_MARK_METHOD_VERSION, Pyin, analyze_reference_vocal, analyze_vocal,
    estimate_pitch_marks,
};
use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, FrameCount, Phrase, PitchMarks, SAMPLE_RATE_RANGE,
    SourceHash, SourceRange,
};
use vox_render::{
    PhraseRenderInput, PlannedSegment, PsolaRenderer, SourceSamples, VoiceRenderer, plan_segments,
};

use crate::analysis_result::merge_analysis;
use crate::analyze_job::to_mono;

use super::safe_output::{check_paths, read_input, write_new_wav};

/// 使い方の文。
const USAGE: &str = "使い方: shift_vocal <ボーカルのファイル> <移調量 (セント)> <出力のファイル> [--analysis <vocal|reference>]";

/// 移調量の限度 (セント。 ±1 オクターブ)。
const SHIFT_LIMIT_CENTS: i32 = 1200;

/// 試聴のコマンドで使う解析の選び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisChoice {
    /// 歌ってみたボーカルの解析 (`analyze_vocal`)。
    Vocal,
    /// お手本の解析 (`analyze_reference_vocal`)。
    Reference,
}

/// 解析して移調量を入れた、レンダリングの手前の結果。
pub struct Prepared {
    pub sample_rate: u32,
    pub channels: u16,
    /// 解析のフレームごとの値。
    pub frames: AnalysisFrames,
    /// ピッチマーク。
    pub pitch_marks: PitchMarks,
    /// 移調量を入れたフレーズ (すべての音符の `center.manual` が、解析値 + 移調量)。
    pub phrases: Vec<Arc<Phrase>>,
    /// `plan_segments` が作った計画。
    pub segments: Vec<PlannedSegment>,
}

/// 進捗を受け取らず、キャンセルもしない `AnalysisProgress`。
pub(super) struct NoProgress;

impl AnalysisProgress for NoProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// 解析の結果 (音符は変えていない)。 `prepare` と `shift_timing::analyze` が共有する。
pub(crate) struct BaseAnalysis {
    /// 解析のフレームごとの値。
    pub(crate) frames: AnalysisFrames,
    /// ピッチマーク。
    pub(crate) pitch_marks: PitchMarks,
    /// 解析の音符から作ったフレーズ (元音源時刻の順)。
    pub(crate) phrases: Vec<Arc<Phrase>>,
}

/// インターリーブの PCM を歌ってみたボーカルの解析にかけて、フレーズとピッチマークを作る。 音符は変えない。
///
/// `analyze_base_with` に `AnalysisChoice::Vocal` を渡す。
///
/// # Errors
///
/// チャンネル数が 0、サンプル数がチャンネル数の倍数でない、サンプルがない、サンプルレートが解析の範囲
/// (8000 Hz 以上 384000 Hz 以下) の外のとき。
pub(crate) fn analyze_base(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
) -> Result<BaseAnalysis, String> {
    analyze_base_with(samples, channels, sample_rate, AnalysisChoice::Vocal)
}

/// インターリーブの PCM を `choice` で選んだ解析にかけて、フレーズとピッチマークを作る。 音符は変えない。
///
/// 手順: 解析 (`Pyin`) → `estimate_pitch_marks` → 解析のジョブと同じ規則で音符とフレーズを作る
/// (`merge_analysis`)。 解析は、`Vocal` ならモノラルにした PCM に `analyze_vocal`、`Reference` ならチャンネル
/// 交互の PCM に `analyze_reference_vocal`。 ピッチマークは、どちらもモノラルにした PCM (全チャンネルの平均) と
/// 解析のフレームの値から求める (アプリの `pitch_mark_job` と同じ)。
///
/// # Errors
///
/// `analyze_base` と同じ。
pub(crate) fn analyze_base_with(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    choice: AnalysisChoice,
) -> Result<BaseAnalysis, String> {
    let channel_count = usize::from(channels);
    if channel_count == 0 {
        return Err("チャンネル数が 0 です".to_string());
    }
    if samples.is_empty() {
        return Err("音声が空です".to_string());
    }
    if !samples.len().is_multiple_of(channel_count) {
        return Err("サンプル数がチャンネル数の倍数ではありません".to_string());
    }
    if !SAMPLE_RATE_RANGE.contains(&sample_rate) {
        return Err(format!(
            "サンプルレートが対応の範囲の外です: {sample_rate} Hz"
        ));
    }
    let mono = to_mono(samples, channels);
    let output = match choice {
        AnalysisChoice::Vocal => analyze_vocal(&mono, sample_rate, &Pyin::new(), &NoProgress),
        AnalysisChoice::Reference => {
            analyze_reference_vocal(samples, channels, sample_rate, &Pyin::new(), &NoProgress)
        }
    }
    .ok_or_else(|| "解析を完了できませんでした".to_string())?;
    let marks = estimate_pitch_marks(&mono, sample_rate, &output.frames, &NoProgress)
        .ok_or_else(|| "ピッチマークを求められませんでした".to_string())?;
    // 試聴のコマンドは音源もプロジェクトも持たないので、ハッシュは 0 で埋める (レンダリングは使わない)
    let pitch_marks = PitchMarks::new(
        SourceHash([0; 32]),
        AnalysisHash([0; 32]),
        sample_rate,
        PITCH_MARK_METHOD_VERSION,
        marks,
    )
    .ok_or_else(|| "ピッチマークが狭義に増えていません".to_string())?;
    let analysis = merge_analysis(
        None,
        &output.notes,
        AnalysisHash([0; 32]),
        sample_rate,
        &HashSet::new(),
    )
    .analysis;
    Ok(BaseAnalysis {
        frames: output.frames,
        pitch_marks,
        phrases: analysis.phrases,
    })
}

/// インターリーブの PCM を、解析してすべての音符の中心音高を `shift_cents` だけ動かす。
///
/// `prepare_with` に `AnalysisChoice::Vocal` を渡す。
///
/// # Errors
///
/// `analyze_base` が返すとき。
pub fn prepare(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    shift_cents: i32,
) -> Result<Prepared, String> {
    prepare_with(
        samples,
        channels,
        sample_rate,
        shift_cents,
        AnalysisChoice::Vocal,
    )
}

/// インターリーブの PCM を `choice` で選んだ解析にかけて、すべての音符の中心音高を `shift_cents` だけ動かす。
///
/// 手順: `analyze_base_with` → すべての音符の `center.manual` を `base + shift_cents` にする → `plan_segments`。
/// `shift_cents` が 0 なら、`manual` は解析値と同じで、計画は音源の全体を参照する 1 つになる。
///
/// # Errors
///
/// `analyze_base_with` が返すとき。
pub fn prepare_with(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    shift_cents: i32,
    choice: AnalysisChoice,
) -> Result<Prepared, String> {
    let base = analyze_base_with(samples, channels, sample_rate, choice)?;
    let shift = f64::from(shift_cents);
    let phrases = base
        .phrases
        .iter()
        .map(|phrase| {
            let notes = phrase
                .notes()
                .iter()
                .cloned()
                .map(|mut note| {
                    note.center.manual = Some(Cents(note.center.base.0 + shift));
                    note
                })
                .collect();
            Phrase::new(notes).map(Arc::new)
        })
        .collect::<Option<Vec<Arc<Phrase>>>>()
        .ok_or_else(|| "フレーズを作れませんでした".to_string())?;
    let source_frames = FrameCount((samples.len() / usize::from(channels)) as u64);
    let segments = plan_segments(&phrases, source_frames, sample_rate);
    Ok(Prepared {
        sample_rate,
        channels,
        frames: base.frames,
        pitch_marks: base.pitch_marks,
        phrases,
        segments,
    })
}

/// メモリの上のインターリーブの PCM を `SourceSamples` として渡す。 `shift_timing` も使う。 作れるのは
/// `new` だけで、チャンネル数が 1 以上でサンプル数がその倍数であることを確かめる。
pub(crate) struct MemorySource<'a> {
    samples: &'a [f32],
    channels: u16,
    sample_rate: u32,
}

impl<'a> MemorySource<'a> {
    /// チャンネル数が 0、またはサンプル数がチャンネル数の倍数でないときは `None`。
    pub(crate) fn new(samples: &'a [f32], channels: u16, sample_rate: u32) -> Option<Self> {
        (channels > 0 && samples.len().is_multiple_of(usize::from(channels))).then_some(Self {
            samples,
            channels,
            sample_rate,
        })
    }
}

// SAFETY: `&'a [f32]` を借りていて、借りている間は誰も書き換えられない。 `MemorySource` は `new` だけが
// 作り、`new` はチャンネル数が 1 以上で `samples.len()` がその倍数であることを確かめる (満たさなければ
// `None`)。 そのため `frames()` は `len / channels` で割り切れ、長さは `frames() × channels()` になる。
unsafe impl SourceSamples for MemorySource<'_> {
    fn interleaved(&self) -> &[f32] {
        self.samples
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frames(&self) -> FrameCount {
        FrameCount((self.samples.len() / usize::from(self.channels)) as u64)
    }
}

/// `prepared.segments` の順に、音源をそのまま参照する範囲は `samples` の写しを、レンダリングする範囲は
/// `PsolaRenderer` の結果を並べた、インターリーブの出力。 長さは `samples` と同じ。
///
/// # Panics
///
/// `prepared.channels` が 0 のとき、または `samples` の長さがチャンネル数の倍数でないとき (`prepare` が
/// 返した `Prepared` と、それに渡したサンプルなら起きない)。
pub fn render(samples: &[f32], prepared: &Prepared) -> Vec<f32> {
    assert!(prepared.channels > 0, "チャンネル数が 0 です");
    assert!(
        samples.len().is_multiple_of(usize::from(prepared.channels)),
        "サンプル数がチャンネル数の倍数ではありません"
    );
    let channels = usize::from(prepared.channels);
    let total_frames = samples.len() / channels;
    let source = MemorySource::new(samples, prepared.channels, prepared.sample_rate)
        .expect("チャンネル数とサンプル数は上で確かめた");
    let mut output = Vec::with_capacity(samples.len());
    for segment in &prepared.segments {
        match segment {
            PlannedSegment::Source(range) => {
                let (start, end) = clamped(range, total_frames);
                output.extend_from_slice(&samples[start * channels..end * channels]);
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
                output.extend_from_slice(&rendered.samples);
            }
        }
    }
    output
}

/// `range` を `[0, total_frames)` に切り詰めたフレームの添字。
fn clamped(range: &SourceRange, total_frames: usize) -> (usize, usize) {
    let end = usize::try_from(range.end.0)
        .unwrap_or(usize::MAX)
        .min(total_frames);
    let start = usize::try_from(range.start.0)
        .unwrap_or(usize::MAX)
        .min(end);
    (start, end)
}

/// 移調量の引数を解く。 -1200 以上 1200 以下の整数だけを受け付ける。
pub(crate) fn parse_shift(text: &str) -> Result<i32, String> {
    let invalid = || format!("移調量は -1200 以上 1200 以下の整数で指定してください: {text}");
    let value: i32 = text.parse().map_err(|_| invalid())?;
    if (-SHIFT_LIMIT_CENTS..=SHIFT_LIMIT_CENTS).contains(&value) {
        Ok(value)
    } else {
        Err(invalid())
    }
}

/// `--analysis` の値を解く。 `vocal` と `reference` だけを受け付ける。
fn parse_analysis(text: &str) -> Result<AnalysisChoice, String> {
    match text {
        "vocal" => Ok(AnalysisChoice::Vocal),
        "reference" => Ok(AnalysisChoice::Reference),
        _ => Err(format!(
            "--analysis は vocal か reference で指定してください: {text}"
        )),
    }
}

/// 試聴のコマンドを実行する。 `args` はプログラム名を除いた引数 (`<ボーカルのファイル> <移調量 (セント)>
/// <出力のファイル> [--analysis <vocal|reference>]`)、`workspace_root` はコマンドを実行したワークスペースのルート。
/// `--analysis` を省略したときは `vocal`。
///
/// 次のときは何も書かずに `Err` (標準エラーに出す文) を返す: 引数の並びが違う、移調量が -1200 以上 1200 以下の
/// 整数でない、`--analysis` の値が `vocal` でも `reference` でもない、入力を読めない、出力のファイルが
/// リポジトリの作業ツリーの中にある、出力のファイルが入力と同じ、出力のファイルがすでにある。 入力のファイルは
/// 変更しない。
///
/// # Errors
///
/// 上のとき、または出力のフォルダを確認できない・出力を書けないとき。
pub fn run(args: &[String], workspace_root: &Path) -> Result<(), String> {
    let [input_arg, shift_arg, output_arg, options @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let analysis = match options {
        [] => None,
        [name, value] if name == "--analysis" => Some(value),
        _ => return Err(USAGE.to_string()),
    };
    let shift = parse_shift(shift_arg)?;
    let choice = match analysis {
        Some(value) => parse_analysis(value)?,
        None => AnalysisChoice::Vocal,
    };
    let input = Path::new(input_arg);
    let output = Path::new(output_arg);

    let (input_resolved, output_resolved) = check_paths(input, output, workspace_root)?;
    let (samples, format) = read_input(&input_resolved)?;
    let prepared = prepare_with(&samples, format.channels, format.sample_rate, shift, choice)
        .map_err(|reason| format!("入力を読めません: {reason}"))?;
    let rendered = render(&samples, &prepared);
    if rendered.len() != samples.len() {
        return Err("出力の長さが入力と違うため、書きません".to_string());
    }
    write_new_wav(
        &output_resolved,
        output,
        format.channels,
        format.sample_rate,
        &rendered,
    )
}

#[cfg(test)]
mod tests {
    use vox_model::{FrameClass, SourceFrame};

    use super::*;

    /// 計画が空の `Prepared`。 `render` の前提の確認にだけ使う。
    fn empty_prepared(channels: u16) -> Prepared {
        let frames = AnalysisFrames::new(
            48_000,
            240,
            1,
            vec![None],
            vec![None],
            vec![0.0],
            vec![-60.0],
            vec![FrameClass::Silence],
        )
        .expect("解析のフレームの値");
        let pitch_marks = PitchMarks::new(
            SourceHash([1; 32]),
            AnalysisHash([2; 32]),
            48_000,
            1,
            Vec::new(),
        )
        .expect("空のマーク");
        Prepared {
            sample_rate: 48_000,
            channels,
            frames,
            pitch_marks,
            phrases: Vec::new(),
            segments: Vec::new(),
        }
    }

    #[test]
    #[should_panic(expected = "チャンネル数の倍数")]
    fn render_panics_when_the_length_is_not_a_multiple_of_the_channels() {
        let _ = render(&[0.0; 5], &empty_prepared(2));
    }

    #[test]
    #[should_panic(expected = "チャンネル数が 0")]
    fn render_panics_when_the_channel_count_is_zero() {
        let _ = render(&[0.0; 4], &empty_prepared(0));
    }

    #[test]
    fn shift_limits_are_inclusive() {
        assert_eq!(parse_shift("-1200"), Ok(-1200));
        assert_eq!(parse_shift("1200"), Ok(1200));
        assert_eq!(parse_shift("0"), Ok(0));
        for rejected in ["-1201", "1201", "1.5", "abc", ""] {
            assert!(parse_shift(rejected).is_err(), "{rejected}");
        }
    }

    #[test]
    fn clamped_keeps_the_range_inside_the_source() {
        let range = SourceRange {
            start: SourceFrame(5),
            end: SourceFrame(50),
        };
        assert_eq!(clamped(&range, 100), (5, 50));
        assert_eq!(clamped(&range, 20), (5, 20));
        assert_eq!(clamped(&range, 3), (3, 3));
    }
}
