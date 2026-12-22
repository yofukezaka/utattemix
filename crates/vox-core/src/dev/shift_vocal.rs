//! 試聴のコマンド `shift_vocal` の本体。 ボーカルのファイルを解析し、すべての音符の中心音高を `移調量` セント
//! だけ動かして、アプリの再生と同じ計画 (`plan_segments`) と同じレンダラー (`PsolaRenderer`) で作った音を、
//! 32-bit float の WAV に書く。 `examples/shift_vocal.rs` は `run` を呼ぶだけで、処理は `prepare` と `render` に
//! 分けてテストする。
//!
//! 入力の音声ファイルは変更しない。 PCM のキャッシュも書かない (デコードした音はメモリに集める)。 出力のファイルは、
//! リポジトリのどの作業ツリーの中にも書かない (手元の音源から作った音を、誤ってコミットしないため)。 作業ツリーの
//! 判定は git を起動せず、`.git` のファイルとフォルダを読んで行う。

use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, ErrorKind, Write};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use vox_analysis::{
    AnalysisProgress, PITCH_MARK_METHOD_VERSION, Pyin, analyze_vocal, estimate_pitch_marks,
};
use vox_io::{AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, SinkError};
use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, FrameCount, FrameOffset, Phrase, PitchMarks, SourceHash,
    SourceRange, TrackTimebase,
};
use vox_render::{
    PhraseRenderInput, PlannedSegment, PsolaRenderer, SourceSamples, VoiceRenderer, plan_segments,
};

use crate::analysis_result::merge_analysis;
use crate::analyze_job::{SAMPLE_RATE_RANGE, to_mono};

/// 使い方の文。
const USAGE: &str = "使い方: shift_vocal <ボーカルのファイル> <移調量 (セント)> <出力のファイル>";

/// 移調量の限度 (セント。 ±1 オクターブ)。
const SHIFT_LIMIT_CENTS: i32 = 1200;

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
struct NoProgress;

impl AnalysisProgress for NoProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// インターリーブの PCM を、解析してすべての音符の中心音高を `shift_cents` だけ動かす。
///
/// 手順: モノラルにする → `analyze_vocal` (`Pyin`) → `estimate_pitch_marks` → 解析のジョブと同じ規則で音符と
/// フレーズを作る (`merge_analysis`) → すべての音符の `center.manual` を `base + shift_cents` にする →
/// `plan_segments`。 `shift_cents` が 0 なら、`manual` は解析値と同じで、計画は音源の全体を参照する 1 つになる。
///
/// # Errors
///
/// チャンネル数が 0、サンプル数がチャンネル数の倍数でない、サンプルがない、サンプルレートが解析の範囲
/// (8000 Hz 以上 384000 Hz 以下) の外のとき。
pub fn prepare(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    shift_cents: i32,
) -> Result<Prepared, String> {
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
    let output = analyze_vocal(&mono, sample_rate, &Pyin::new(), &NoProgress)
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
        TrackTimebase::new(sample_rate, FrameOffset(0)),
    )
    .analysis;
    let shift = f64::from(shift_cents);
    let phrases = analysis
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
    let source_frames = FrameCount((samples.len() / channel_count) as u64);
    let segments = plan_segments(&phrases, source_frames, sample_rate);
    Ok(Prepared {
        sample_rate,
        channels,
        frames: output.frames,
        pitch_marks,
        phrases,
        segments,
    })
}

/// メモリの上のインターリーブの PCM を `SourceSamples` として渡す。
struct MemorySource<'a> {
    samples: &'a [f32],
    channels: u16,
    sample_rate: u32,
}

// SAFETY: `&'a [f32]` を借りていて、借りている間は誰も書き換えられない。 `MemorySource` は `render` だけが
// 作り、`render` は先頭でチャンネル数が 1 以上で `len` がその倍数であることを確かめる (満たさなければ
// panic する)。 そのため `frames()` は `len / channels` で割り切れ、長さは `frames() × channels()` になる。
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
    let source = MemorySource {
        samples,
        channels: prepared.channels,
        sample_rate: prepared.sample_rate,
    };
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

/// 32-bit float の WAV (44 バイトの標準のヘッダー + リトルエンディアンのサンプル)。 `vox_testkit::wav_f32`
/// と同じバイト列 (テストが比べる)。 vox-testkit は `[dependencies]` に入れないので、ここに持つ。
fn wav_f32_bytes(channels: u16, sample_rate: u32, samples: &[f32]) -> Result<Vec<u8>, String> {
    let data_len = u32::try_from(samples.len() * 4)
        .ok()
        .filter(|len| len.checked_add(36).is_some())
        .ok_or_else(|| "出力が WAV の大きさの上限 (4 GiB) を超えます".to_string())?;
    let block_align = channels.saturating_mul(4);
    let mut bytes = Vec::with_capacity(44 + samples.len() * 4);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(
        &sample_rate
            .saturating_mul(u32::from(block_align))
            .to_le_bytes(),
    );
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(bytes)
}

/// デコードした PCM をメモリに集める受け手 (キャッシュのファイルは書かない)。
struct Collector {
    samples: Vec<f32>,
}

impl DecodeSink for Collector {
    fn format(&mut self, _format: AudioFormat) -> Result<(), SinkError> {
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// 入力のファイルをデコードして、インターリーブの PCM と形式を返す。
pub(crate) fn read_input(path: &Path) -> Result<(Vec<f32>, AudioFormat), String> {
    let file = File::open(path).map_err(|error| format!("入力を読めません: {error}"))?;
    let len = file
        .metadata()
        .map_err(|error| format!("入力を読めません: {error}"))?
        .len();
    let mut reader = BufReader::new(file);
    let mut collector = Collector {
        samples: Vec::new(),
    };
    let format = DefaultDecoder
        .decode(&mut reader, len, &mut collector)
        .map_err(|error| {
            let reason = match error {
                DecodeError::Unsupported => "対応していない形式です".to_string(),
                DecodeError::Corrupt => "ファイルが壊れています".to_string(),
                DecodeError::Io(error) => error.to_string(),
                DecodeError::Sink(error) => error.to_string(),
            };
            format!("入力を読めません: {reason}")
        })?;
    Ok((collector.samples, format))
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

/// 出力のファイルが入る可能性のあるリポジトリのフォルダ (`canonicalize` 済み)。
///
/// - `workspace_root` 自身
/// - main のチェックアウト: `workspace_root/.git` がフォルダなら `workspace_root` 自身。 ファイルなら、その
///   `gitdir:` の先の `commondir` を辿った共通の `.git` の親
/// - 共通の `.git` の `worktrees/*/gitdir` に書かれた、各 worktree の `.git` の親
///
/// 作業ツリーが消えていて `canonicalize` できないフォルダは除く。 git は起動しない。
///
/// 前提: 共通の `.git` フォルダの親が main のチェックアウトである。 `git init --separate-git-dir` で `.git` を
/// 別の場所に置いた場合と、ベアリポジトリを共通の `.git` にした場合は、この前提が外れる (親のフォルダが
/// main のチェックアウトでない)。 そのときも `workspace_root` と `worktrees/*/gitdir` が指す worktree は
/// 禁止するが、main のチェックアウトは禁止しきれない。 本リポジトリの普通の `.git` フォルダの構成では外れない。
fn repository_folders(workspace_root: &Path) -> Result<Vec<PathBuf>, String> {
    let root = workspace_root.canonicalize().map_err(|error| {
        format!(
            "リポジトリの作業ツリーを調べられません: {}: {error}",
            workspace_root.display()
        )
    })?;
    let mut folders = vec![root.clone()];
    if let Some(common_git) = common_git_dir(&root) {
        if let Some(main_checkout) = common_git.parent() {
            folders.push(main_checkout.to_path_buf());
        }
        if let Ok(entries) = fs::read_dir(common_git.join("worktrees")) {
            for entry in entries.flatten() {
                let Ok(text) = fs::read_to_string(entry.path().join("gitdir")) else {
                    continue;
                };
                if let Some(worktree) = Path::new(text.trim()).parent() {
                    folders.push(worktree.to_path_buf());
                }
            }
        }
    }
    Ok(folders
        .into_iter()
        .filter_map(|folder| folder.canonicalize().ok())
        .collect())
}

/// `root` の共通の `.git` フォルダ。 `root/.git` がフォルダならそれ自身、ファイルなら `gitdir:` の先の
/// `commondir` を辿った先 (`commondir` がなければ `<共通の .git>/worktrees/<名前>` の 2 つ上)。
fn common_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let text = fs::read_to_string(&dot_git).ok()?;
    let target = text.lines().find_map(|line| line.strip_prefix("gitdir:"))?;
    let git_dir = root.join(target.trim());
    let common = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(text) => git_dir.join(text.trim()),
        Err(_) => git_dir.parent()?.parent()?.to_path_buf(),
    };
    common.canonicalize().ok()
}

/// `path` の接頭辞が UNC (`\\server\share\...` と `\\?\UNC\server\share\...`) か。 Windows 以外の
/// パスに接頭辞はなく、常に偽。
fn is_network_path(path: &Path) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
    )
}

/// `output` の置き場所を確かめて、`canonicalize` した親のフォルダにファイル名を足したパスを返す。 親のフォルダは
/// 作らない (なければエラー)。
fn resolve_output(output: &Path) -> Result<PathBuf, String> {
    let unresolved = |reason: String| {
        format!(
            "出力のフォルダを確認できません: {}: {reason}",
            output.display()
        )
    };
    let Some(file_name) = output.file_name() else {
        return Err(unresolved("ファイル名がありません".to_string()));
    };
    let parent = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let parent = parent
        .canonicalize()
        .map_err(|error| unresolved(error.to_string()))?;
    if !parent.is_dir() {
        return Err(unresolved("フォルダではありません".to_string()));
    }
    Ok(parent.join(file_name))
}

/// 試聴のコマンドを実行する。 `args` はプログラム名を除いた引数 (`<ボーカルのファイル> <移調量 (セント)>
/// <出力のファイル>`)、`workspace_root` はコマンドを実行したワークスペースのルート。
///
/// 次のときは何も書かずに `Err` (標準エラーに出す文) を返す: 引数の数が違う、移調量が -1200 以上 1200 以下の
/// 整数でない、入力を読めない、出力のファイルがリポジトリの作業ツリーの中にある、出力のファイルが入力と同じ、
/// 出力のファイルがすでにある。 入力のファイルは変更しない。
///
/// # Errors
///
/// 上のとき、または出力のフォルダを確認できない・出力を書けないとき。
pub fn run(args: &[String], workspace_root: &Path) -> Result<(), String> {
    let [input_arg, shift_arg, output_arg] = args else {
        return Err(USAGE.to_string());
    };
    let shift = parse_shift(shift_arg)?;
    let input = Path::new(input_arg);
    let output = Path::new(output_arg);

    let input_resolved = input
        .canonicalize()
        .map_err(|error| format!("入力を読めません: {error}"))?;
    let output_resolved = resolve_output(output)?;
    // `\\localhost\E$\...` のような UNC の別名は、`canonicalize` しても `\\?\UNC\...` のままで、ローカルの
    // パス (`\\?\E:\...`) と前方一致しない。 同じフォルダを指していても作業ツリーの中と判定できないので拒む
    if is_network_path(&output_resolved) {
        return Err(format!(
            "出力のファイルがネットワークのパス (UNC) です: {}",
            output.display()
        ));
    }
    let folders = repository_folders(workspace_root)?;
    if folders
        .iter()
        .any(|folder| output_resolved.starts_with(folder))
    {
        return Err(format!(
            "出力のファイルがリポジトリの作業ツリーの中にあります: {}",
            output.display()
        ));
    }
    if fs::symlink_metadata(&output_resolved).is_ok() {
        // 大文字小文字の違いや、シンボリックリンクを通した同じファイルは、実体のパスで比べる
        if output_resolved.canonicalize().ok().as_ref() == Some(&input_resolved) {
            return Err("出力のファイルが入力と同じです".to_string());
        }
        return Err(format!(
            "出力のファイルがすでにあります: {}",
            output.display()
        ));
    }

    let (samples, format) = read_input(&input_resolved)?;
    let prepared = prepare(&samples, format.channels, format.sample_rate, shift)
        .map_err(|reason| format!("入力を読めません: {reason}"))?;
    let rendered = render(&samples, &prepared);
    if rendered.len() != samples.len() {
        return Err("出力の長さが入力と違うため、書きません".to_string());
    }
    let bytes = wav_f32_bytes(format.channels, format.sample_rate, &rendered)?;

    // 作った後に同じ名前のファイルができていても上書きしない (`create_new`)
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output_resolved)
        .map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                format!("出力のファイルがすでにあります: {}", output.display())
            } else {
                format!("出力のファイルを作れません: {}: {error}", output.display())
            }
        })?;
    if let Err(error) = file.write_all(&bytes).and_then(|()| file.flush()) {
        drop(file);
        let _ = fs::remove_file(&output_resolved);
        return Err(format!(
            "出力のファイルを書けません: {}: {error}",
            output.display()
        ));
    }
    Ok(())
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

    #[cfg(windows)]
    #[test]
    fn unc_prefixes_are_network_paths() {
        // 管理共有に届かなくても通る: パスの文字列だけで判定する
        for network in [
            r"\\?\UNC\localhost\E$\workspaces\out.wav",
            r"\\localhost\E$\workspaces\out.wav",
            r"\\server\share\out.wav",
            r"\\?\UNC\server\share",
        ] {
            assert!(is_network_path(Path::new(network)), "{network}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn local_prefixes_are_not_network_paths() {
        for local in [
            r"\\?\E:\workspaces\out.wav",
            r"E:\workspaces\out.wav",
            r"\\.\E:\out.wav",
            r"relative\out.wav",
            r"\rooted\out.wav",
        ] {
            assert!(!is_network_path(Path::new(local)), "{local}");
        }
    }

    #[test]
    fn paths_without_a_prefix_are_not_network_paths() {
        for local in ["out.wav", "sub/out.wav", "/rooted/out.wav", "../out.wav"] {
            assert!(!is_network_path(Path::new(local)), "{local}");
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
