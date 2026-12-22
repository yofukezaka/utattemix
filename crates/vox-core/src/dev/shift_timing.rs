//! タイミングの試聴のコマンド `shift_timing` の本体。 ボーカルのファイルを解析し、音符の一覧を出す。
//! `examples/shift_timing.rs` は `run` を呼ぶだけで、処理は `analyze` と `list_table` に分けてテストする。
//!
//! 入力の音声ファイルは変更しない。 出力のファイルを書くときの安全の規則は `safe_output` に従う。

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use vox_model::{AnalysisFrames, Note, Phrase, PitchMarks};

use super::safe_output::read_input;
use super::shift_vocal::analyze_base;

/// 使い方の文。
const USAGE: &str = "使い方: shift_timing list <ボーカルのファイル>";

/// 一覧の見出しの行 (タブ区切り)。
const LIST_HEADER: &str = "番号\t開始 (s)\t長さ (ms)\t前の間 (ms)\t後ろの間 (ms)";

/// 解析した結果 (音符は変えていない)。
pub struct Analyzed {
    pub sample_rate: u32,
    pub channels: u16,
    /// 解析のフレームごとの値。
    pub frames: AnalysisFrames,
    /// ピッチマーク。
    pub pitch_marks: PitchMarks,
    /// フレーズ (元音源時刻の順)。
    pub phrases: Vec<Arc<Phrase>>,
}

/// インターリーブの PCM を解析する。 `shift_vocal::prepare` と同じ手順で、音符は変えない。
///
/// # Errors
///
/// チャンネル数が 0、サンプル数がチャンネル数の倍数でない、サンプルがない、サンプルレートが解析の範囲
/// (8000 Hz 以上 384000 Hz 以下) の外のとき。
pub fn analyze(samples: &[f32], channels: u16, sample_rate: u32) -> Result<Analyzed, String> {
    let base = analyze_base(samples, channels, sample_rate)?;
    Ok(Analyzed {
        sample_rate,
        channels,
        frames: base.frames,
        pitch_marks: base.pitch_marks,
        phrases: base.phrases,
    })
}

/// フレーム数 (符号付き) をミリ秒にして、小数 1 桁の文字列にする。
fn frames_to_ms(frames: i64, sample_rate: u32) -> String {
    format!("{:.1}", frames as f64 * 1000.0 / f64::from(sample_rate))
}

/// 音符の一覧の表 (タブ区切りの見出しの行と、音符 1 つにつき 1 行。 各行は改行で終わる)。
///
/// 番号は 1 から始まり、全フレーズを時刻の順に通して数える。 時刻はすべて有効値 (`timing.effective()`) で数える。
/// 前の間は前の音符の終わりから、後ろの間は次の音符の始まりまでで、相手のない側は `-`。
pub fn list_table(analyzed: &Analyzed) -> String {
    let rate = analyzed.sample_rate;
    let notes: Vec<&Note> = analyzed
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .collect();
    let spans: Vec<(i64, i64)> = notes
        .iter()
        .map(|note| {
            let span = note.timing.effective();
            let start = span.start.0;
            (start, start.saturating_add_unsigned(span.len.0))
        })
        .collect();
    let mut text = format!("{LIST_HEADER}\n");
    for (index, &(start, end)) in spans.iter().enumerate() {
        let previous = index.checked_sub(1).map_or("-".to_string(), |before| {
            frames_to_ms(start - spans[before].1, rate)
        });
        let next = spans
            .get(index + 1)
            .map_or("-".to_string(), |after| frames_to_ms(after.0 - end, rate));
        // `write!` は `String` への書き込みなので失敗しない
        let _ = writeln!(
            text,
            "{}\t{:.3}\t{}\t{previous}\t{next}",
            index + 1,
            start as f64 / f64::from(rate),
            frames_to_ms(end - start, rate),
        );
    }
    text
}

/// タイミングの試聴のコマンドを実行して、標準出力に出す文を返す。 `args` はプログラム名を除いた引数
/// (`list <ボーカルのファイル>`)、`workspace_root` はコマンドを実行したワークスペースのルート。
///
/// 入力のファイルは変更しない。
///
/// # Errors
///
/// 引数が使い方と違う、入力を読めない・解析できないとき。
pub fn run(args: &[String], _workspace_root: &Path) -> Result<String, String> {
    let [command, input_arg] = args else {
        return Err(USAGE.to_string());
    };
    if command != "list" {
        return Err(USAGE.to_string());
    }
    let input = Path::new(input_arg)
        .canonicalize()
        .map_err(|error| format!("入力を読めません: {error}"))?;
    let (samples, format) = read_input(&input)?;
    let analyzed = analyze(&samples, format.channels, format.sample_rate)
        .map_err(|reason| format!("入力を読めません: {reason}"))?;
    Ok(list_table(&analyzed))
}
