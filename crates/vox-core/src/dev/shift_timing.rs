//! タイミングの試聴のコマンド `shift_timing` の本体。 ボーカルのファイルを解析し、音符の一覧を出す。 音符を動かした
//! 音を書き出して、解決した位置と間の伸び縮みの表を出す。 `examples/shift_timing.rs` は `run` を呼ぶだけで、処理は
//! `analyze`・`list_table`・`result_table`・`parse_params` などに分けてテストする。
//!
//! 入力の音声ファイルは変更しない。 出力のファイルを書くときの安全の規則は `safe_output` に従う。

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use vox_model::{
    AnalysisFrames, Cents, FrameCount, Note, OutputSpan, Phrase, PitchMarks, SegmentKind, TimeMap,
    TimeMapInput, TimeMapParams, TrackFrame, resolve_time_map,
};
use vox_render::{
    GapRenderInput, PhraseRenderInput, PsolaRenderer, PsolaTimeRenderer, SourceSamples,
    TimePlanInput, TimePlannedKind, TimePlannedSegment, TimeRenderInput, TimeRenderParams,
    TimeVoiceRenderer, VoiceRenderer, plan_time_segments, render_gap,
};

use super::safe_output::{check_paths, read_input, write_new_wav};
use super::shift_vocal::{MemorySource, analyze_base, parse_shift};

/// 使い方の文。
const USAGE: &str = "使い方: shift_timing list <ボーカルのファイル>\n        shift_timing render <ボーカルのファイル> <出力のファイル> <変更>... [数値の引数]...\n変更: <番号>:<移動量 ms>:<長さの変化量 ms>[:<移調量 セント>]\n数値の引数: --consonant-max-ms <正の整数> / --quiet-range-db <正の実数> / --repeat-ms <MIN-MAX> / --stretch-range <MIN-MAX> / --short-gap-max-ms <0 以上の整数>";

/// 一覧の見出しの行 (タブ区切り)。
const LIST_HEADER: &str = "番号\t開始 (s)\t長さ (ms)\t前の間 (ms)\t後ろの間 (ms)";

/// 結果の音符の表の見出しの行 (タブ区切り)。
const NOTE_HEADER: &str =
    "番号\t開始 (s)\t長さ (ms)\t伸縮比\t開始が値と違う\t長さが値と違う\t範囲の外";

/// 結果の間の表の見出しの行 (タブ区切り)。
const GAP_HEADER: &str = "元の開始 (s)\t元の長さ (ms)\t出力の開始 (s)\t変わった長さ (ms)";

/// 解析した結果 (音符は変えていない)。
pub struct Analyzed {
    /// 入力のサンプルレート (Hz)。
    pub sample_rate: u32,
    /// 入力のチャンネル数。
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
///
/// 前提: フレーズと音符が時刻の順に並び、重ならない (`analyze` が返す `Analyzed` は満たす)。 重なっていると、
/// 間が負の値で出る。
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
/// (`list <ボーカルのファイル>` または `render <ボーカルのファイル> <出力のファイル> <変更>...`)、
/// `workspace_root` はコマンドを実行したワークスペースのルート。
///
/// `render` は変更を反映した 32-bit float の WAV を書き (入力と同じレート・チャンネル数・フレーム数)、解決した
/// 位置と間の伸び縮みの表 (`result_table`) を返す。 `--` で始まる引数は数値の引数 (`parse_params`)。 次の
/// ときは何も書かずに `Err` を返す: 引数が誤っている (入力を読む前に返す)、入力を読めない、出力がリポジトリの
/// 作業ツリーの中・入力と同じ・すでにある・ネットワークのパス・親のフォルダがない、ない音符の番号を指定した。
/// 入力のファイルは変更しない。
///
/// # Errors
///
/// 上のとき、または入力を解析できない・出力を書けないとき。
pub fn run(args: &[String], workspace_root: &Path) -> Result<String, String> {
    match args {
        [command, input_arg] if command == "list" => list(input_arg),
        [command, input_arg, output_arg, rest @ ..] if command == "render" && !rest.is_empty() => {
            render(input_arg, output_arg, rest, workspace_root)
        }
        _ => Err(USAGE.to_string()),
    }
}

/// `render` の引数を、変更と数値の引数に分ける。 `--` で始まる引数は数値の引数で、次の引数 (あれば) を値として
/// 一緒に取る。 それ以外は変更。
fn split_render_args(rest: &[String]) -> (Vec<&str>, Vec<String>) {
    let mut edits = Vec::new();
    let mut params = Vec::new();
    let mut remaining = rest.iter();
    while let Some(arg) = remaining.next() {
        if arg.starts_with("--") {
            params.push(arg.clone());
            if let Some(value) = remaining.next() {
                params.push(value.clone());
            }
        } else {
            edits.push(arg.as_str());
        }
    }
    (edits, params)
}

/// `list` の本体。
fn list(input_arg: &str) -> Result<String, String> {
    let input = Path::new(input_arg)
        .canonicalize()
        .map_err(|error| format!("入力を読めません: {error}"))?;
    let (samples, format) = read_input(&input)?;
    let analyzed = analyze(&samples, format.channels, format.sample_rate)
        .map_err(|reason| format!("入力を読めません: {reason}"))?;
    Ok(list_table(&analyzed))
}

/// `render` の本体。 手順: 変更と数値の引数を解く → `check_paths` → `read_input` → `analyze` → `apply_edits` →
/// `render_track` → `write_new_wav` → `result_table`。
fn render(
    input_arg: &str,
    output_arg: &str,
    rest: &[String],
    workspace_root: &Path,
) -> Result<String, String> {
    let (edit_args, param_args) = split_render_args(rest);
    if edit_args.is_empty() {
        return Err(USAGE.to_string());
    }
    let edits = edit_args
        .iter()
        .map(|text| parse_edit(text))
        .collect::<Result<Vec<NoteEdit>, String>>()?;
    check_unique_numbers(&edits)?;
    let (map_params, render_params) = parse_params(&param_args)?;
    let output = Path::new(output_arg);
    let (input_resolved, output_resolved) =
        check_paths(Path::new(input_arg), output, workspace_root)?;
    let (samples, format) = read_input(&input_resolved)?;
    let analyzed = analyze(&samples, format.channels, format.sample_rate)
        .map_err(|reason| format!("入力を読めません: {reason}"))?;
    let phrases = apply_edits(&analyzed, &edits)?;
    let (rendered, time_map) =
        render_track(&samples, &analyzed, &phrases, &map_params, &render_params)?;
    write_new_wav(
        &output_resolved,
        output,
        format.channels,
        format.sample_rate,
        &rendered,
    )?;
    Ok(result_table(
        &analyzed,
        &phrases,
        &edits,
        &time_map,
        format.sample_rate,
    ))
}

/// 音符 1 つへの変更。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteEdit {
    /// 一覧の番号 (1 から始まる)。
    pub number: usize,
    /// 開始の移動量 (ミリ秒。 負は前へ)。
    pub shift_ms: i32,
    /// 長さの変化量 (ミリ秒。 負は縮める)。
    pub len_delta_ms: i32,
    /// 中心音高の移調量 (セント)。 `None` なら音高を変えない。
    pub cents: Option<i32>,
}

/// 変更の引数 `<番号>:<移動量 ms>:<長さの変化量 ms>[:<移調量 セント>]` を解く。
///
/// # Errors
///
/// 書き方が違う、数でない、移調量が -1200 以上 1200 以下の整数でないとき。
pub fn parse_edit(text: &str) -> Result<NoteEdit, String> {
    let invalid = || format!("変更の書き方が誤っています: {text}");
    let fields: Vec<&str> = text.split(':').collect();
    let (number, shift, delta, cents) = match fields.as_slice() {
        [number, shift, delta] => (number, shift, delta, None),
        [number, shift, delta, cents] => (number, shift, delta, Some(cents)),
        _ => return Err(invalid()),
    };
    let number: usize = number.parse().map_err(|_| invalid())?;
    let shift_ms: i32 = shift.parse().map_err(|_| invalid())?;
    let len_delta_ms: i32 = delta.parse().map_err(|_| invalid())?;
    let cents = cents.map(|cents| parse_shift(cents)).transpose()?;
    Ok(NoteEdit {
        number,
        shift_ms,
        len_delta_ms,
        cents,
    })
}

/// ミリ秒を、符号付きのフレーム数にする。 大きさを `(|ms| × rate + 500) / 1000` (四捨五入) で換算し、符号を付ける
/// (`time_map::params::lengths` と同じ丸めで、負でも正と同じ大きさになる)。
fn ms_to_frames(ms: i32, sample_rate: u32) -> i64 {
    let magnitude = (i64::from(ms.unsigned_abs()) * i64::from(sample_rate) + 500) / 1000;
    if ms < 0 { -magnitude } else { magnitude }
}

/// 同じ番号の変更が 2 つないことを確かめる。 `render` が入力を読む前に呼び、`apply_edits` も守りとして呼ぶ。
fn check_unique_numbers(edits: &[NoteEdit]) -> Result<(), String> {
    for (position, edit) in edits.iter().enumerate() {
        if edits[..position]
            .iter()
            .any(|earlier| earlier.number == edit.number)
        {
            return Err(format!(
                "同じ音符の番号を 2 回指定しています: {}",
                edit.number
            ));
        }
    }
    Ok(())
}

/// 変更を音符の `timing.manual` と `center.manual` に入れたフレーズを返す。 変えない音符のフレーズは、元の
/// `Arc` をそのまま返す。
///
/// 変更した音符の `timing.manual` は、有効値に移動量と長さの変化量を足した値にする。 移調量があれば
/// `center.manual` を `base + 移調量` にし、省いたときは `center.manual` に触らない。
///
/// # Errors
///
/// ない音符の番号、同じ番号の 2 回の指定、変えた後の開始が負・長さが 1 フレーム未満のとき、フレーズを作れない
/// とき。
pub fn apply_edits(analyzed: &Analyzed, edits: &[NoteEdit]) -> Result<Vec<Arc<Phrase>>, String> {
    let note_count: usize = analyzed
        .phrases
        .iter()
        .map(|phrase| phrase.notes().len())
        .sum();
    check_unique_numbers(edits)?;
    for edit in edits {
        if edit.number == 0 || edit.number > note_count {
            return Err(format!(
                "ない音符の番号です: {} (音符は {note_count} 個)",
                edit.number
            ));
        }
    }
    let mut number = 0;
    analyzed
        .phrases
        .iter()
        .map(|phrase| {
            let first = number + 1;
            number += phrase.notes().len();
            if !edits
                .iter()
                .any(|edit| (first..=number).contains(&edit.number))
            {
                return Ok(Arc::clone(phrase));
            }
            let notes = phrase
                .notes()
                .iter()
                .enumerate()
                .map(|(offset, note)| {
                    let mut note = note.clone();
                    if let Some(edit) = edits.iter().find(|edit| edit.number == first + offset) {
                        edit_note(&mut note, edit, analyzed.sample_rate)?;
                    }
                    Ok(note)
                })
                .collect::<Result<Vec<Note>, String>>()?;
            Phrase::new(notes)
                .map(Arc::new)
                .ok_or_else(|| "フレーズを作れませんでした".to_string())
        })
        .collect()
}

/// 音符 1 つに変更を入れる。
fn edit_note(note: &mut Note, edit: &NoteEdit, sample_rate: u32) -> Result<(), String> {
    let current = note.timing.effective();
    let start = current
        .start
        .0
        .saturating_add(ms_to_frames(edit.shift_ms, sample_rate));
    let len = i64::try_from(current.len.0)
        .unwrap_or(i64::MAX)
        .saturating_add(ms_to_frames(edit.len_delta_ms, sample_rate));
    if start < 0 {
        return Err(format!(
            "変えた後の開始が音源の前になります: {}",
            edit.number
        ));
    }
    let len = u64::try_from(len)
        .ok()
        .filter(|len| *len >= 1)
        .ok_or_else(|| {
            format!(
                "変えた後の長さが 1 フレームより短くなります: {}",
                edit.number
            )
        })?;
    note.timing.manual = Some(OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    });
    if let Some(cents) = edit.cents {
        note.center.manual = Some(Cents(note.center.base.0 + f64::from(cents)));
    }
    Ok(())
}

/// 書き出しの後の結果。 音符の表と間の表を、空行で区切って出す (どちらもタブ区切りの見出しの行と値の行で、
/// 各行は改行で終わる)。
///
/// - 音符の表: 変更した音符 (`edits` の番号) と、解決した開始か長さが解析のままの値 (`analyzed` の音符の
///   `timing.effective()`) から変わった音符。 変えていない隣の音符が、解決の結果で動く場合も含む
///   (`start_differs` と `len_differs` は手で決めた音符にしか付かないので、行の選び方には使わない)。 開始 (s) は
///   小数 3 桁、長さ (ms) は小数 1 桁、伸縮比は小数 3 桁 (伸縮がなければ `-`)。 印は `start_differs`・
///   `len_differs`・範囲の外を `yes`/`no` で出す。 `edited` は変更を入れたフレーズ、`map` はそれから求めた時間マップ。
/// - 間の表: 時間マップの区分のうち、間を縮める・延ばす区分。 変わった長さ (ms) は、出力の長さ − 元の長さ。
pub fn result_table(
    analyzed: &Analyzed,
    edited: &[Arc<Phrase>],
    edits: &[NoteEdit],
    map: &TimeMap,
    sample_rate: u32,
) -> String {
    debug_assert_eq!(
        analyzed
            .phrases
            .iter()
            .map(|phrase| phrase.notes().len())
            .sum::<usize>(),
        edited
            .iter()
            .map(|phrase| phrase.notes().len())
            .sum::<usize>(),
        "変更は音符の数を変えない"
    );
    debug_assert_eq!(
        map.notes().len(),
        edited
            .iter()
            .map(|phrase| phrase.notes().len())
            .sum::<usize>(),
        "時間マップの音符は、フレーズの音符と同じ並び"
    );
    // 解析のままの音符の開始と長さ (`analyze` が返す音符は `timing.manual` を持たない)
    let originals: Vec<OutputSpan> = analyzed
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter().map(|note| note.timing.effective()))
        .collect();
    let rate = f64::from(sample_rate);
    let yes_no = |flag: bool| if flag { "yes" } else { "no" };
    let mut text = format!("{NOTE_HEADER}\n");
    for (index, note) in map.notes().iter().enumerate() {
        let moved = originals.get(index).is_none_or(|original| {
            original.start != note.span.start || original.len != note.span.len
        });
        if !(edits.iter().any(|edit| edit.number == index + 1) || moved) {
            continue;
        }
        let ratio = note
            .stretch
            .map_or("-".to_string(), |stretch| format!("{:.3}", stretch.ratio));
        let out_of_range = note.stretch.is_some_and(|stretch| stretch.out_of_range);
        // `write!` は `String` への書き込みなので失敗しない
        let _ = writeln!(
            text,
            "{}\t{:.3}\t{}\t{ratio}\t{}\t{}\t{}",
            index + 1,
            note.span.start.0 as f64 / rate,
            frames_to_ms(
                i64::try_from(note.span.len.0).unwrap_or(i64::MAX),
                sample_rate
            ),
            yes_no(note.start_differs),
            yes_no(note.len_differs),
            yes_no(out_of_range),
        );
    }
    let _ = write!(text, "\n{GAP_HEADER}\n");
    for segment in map.segments() {
        if !matches!(
            segment.kind,
            SegmentKind::GapShrink | SegmentKind::GapExtend { .. }
        ) {
            continue;
        }
        let source_len = segment.source.end.0.saturating_sub(segment.source.start.0);
        let change = i128::from(segment.output.len.0) - i128::from(source_len);
        let _ = writeln!(
            text,
            "{:.3}\t{}\t{:.3}\t{}",
            segment.source.start.0 as f64 / rate,
            frames_to_ms(i64::try_from(source_len).unwrap_or(i64::MAX), sample_rate),
            segment.output.start.0 as f64 / rate,
            frames_to_ms(i64::try_from(change).unwrap_or(i64::MAX), sample_rate),
        );
    }
    text
}

/// 数値の引数を解く。 `args` は `--consonant-max-ms <正の整数>`・`--quiet-range-db <正の実数>`・
/// `--repeat-ms <MIN-MAX>` (正の整数、MIN ≤ MAX)・`--stretch-range <MIN-MAX>` (0 < MIN ≤ 1 ≤ MAX の実数)・
/// `--short-gap-max-ms <0 以上の整数>` (0 は短い間なし) を、名前と値の順に並べたもの。 書かなかった値は
/// `TimeMapParams::default()` と `TimeRenderParams::default()` のまま (つなぎの長さは変えられない)。
///
/// # Errors
///
/// 同じ引数を 2 回書いた、知らない引数、値がない・読めない・範囲の外のとき
/// (`数値の引数が誤っています: <引数>`)。
pub fn parse_params(args: &[String]) -> Result<(TimeMapParams, TimeRenderParams), String> {
    let mut map_params = TimeMapParams::default();
    let mut render_params = TimeRenderParams::default();
    let mut seen: Vec<&str> = Vec::new();
    let mut remaining = args.iter();
    while let Some(name) = remaining.next() {
        let value = remaining.next();
        let invalid = || {
            let shown = value.map_or_else(|| name.clone(), |value| format!("{name} {value}"));
            format!("数値の引数が誤っています: {shown}")
        };
        if seen.contains(&name.as_str()) {
            return Err(format!("数値の引数が誤っています: {name}"));
        }
        let value = value.map(String::as_str);
        match name.as_str() {
            "--consonant-max-ms" => {
                map_params.consonant_max_ms = parse_positive_int(value).ok_or_else(invalid)?;
            }
            "--quiet-range-db" => {
                map_params.quiet_range_db = value
                    .and_then(|text| text.parse::<f32>().ok())
                    .filter(|db| db.is_finite() && *db > 0.0)
                    .ok_or_else(invalid)?;
            }
            "--repeat-ms" => {
                let (min, max) = parse_range(value, parse_positive_int)
                    .filter(|(min, max)| min <= max)
                    .ok_or_else(invalid)?;
                render_params.repeat_min_ms = min;
                render_params.repeat_max_ms = max;
            }
            "--stretch-range" => {
                let (min, max) = parse_range(value, parse_finite_real)
                    .filter(|(min, max)| 0.0 < *min && *min <= 1.0 && 1.0 <= *max)
                    .ok_or_else(invalid)?;
                map_params.stretch_min = min;
                map_params.stretch_max = max;
            }
            "--short-gap-max-ms" => {
                map_params.short_gap_max_ms = value
                    .and_then(|text| text.parse::<u32>().ok())
                    .ok_or_else(invalid)?;
            }
            _ => return Err(format!("数値の引数が誤っています: {name}")),
        }
        seen.push(name);
    }
    Ok((map_params, render_params))
}

/// 正の整数 (符号なし 32 ビットに収まる) を読む。
fn parse_positive_int(text: Option<&str>) -> Option<u32> {
    text?.parse::<u32>().ok().filter(|value| *value > 0)
}

/// 有限の実数を読む。
fn parse_finite_real(text: Option<&str>) -> Option<f64> {
    text?.parse::<f64>().ok().filter(|value| value.is_finite())
}

/// `MIN-MAX` を読む。 `-` は 1 つだけ。
fn parse_range<T>(text: Option<&str>, parse: impl Fn(Option<&str>) -> Option<T>) -> Option<(T, T)> {
    let (min, max) = text?.split_once('-')?;
    Some((parse(Some(min))?, parse(Some(max))?))
}

/// 時間マップ → 計画 → レンダリングを通して、計画の要素を出力時刻の順につないだ、入力と同じ長さの出力を作る。
/// 手順は `tests/time_rendering_quality.rs` の `render` と同じ。 時間マップも返す。
///
/// # Errors
///
/// チャンネル数が 0、サンプル数がチャンネル数の倍数でない、計画の要素が出力の [0, N) を隙間なく覆わない、要素の
/// 長さが合わない、出力に有限でない値があるとき。
pub fn render_track(
    samples: &[f32],
    analyzed: &Analyzed,
    phrases: &[Arc<Phrase>],
    map_params: &TimeMapParams,
    render_params: &TimeRenderParams,
) -> Result<(Vec<f32>, TimeMap), String> {
    let source =
        MemorySource::new(samples, analyzed.channels, analyzed.sample_rate).ok_or_else(|| {
            "チャンネル数が 0 か、サンプル数がチャンネル数の倍数ではありません".to_string()
        })?;
    let total = source.frames();
    let time_map = resolve_time_map(&TimeMapInput {
        phrases,
        frames: Some(&analyzed.frames),
        source_len: total,
        sample_rate: analyzed.sample_rate,
        params: map_params,
    });
    let plan = plan_time_segments(&TimePlanInput {
        phrases,
        time_map: &time_map,
        frames: Some(&analyzed.frames),
        source_frames: total,
        sample_rate: analyzed.sample_rate,
        params: render_params,
    });
    let output = assemble_plan(&source, analyzed, &time_map, &plan, render_params)?;
    Ok((output, time_map))
}

/// 計画の要素を、出力時刻の順に [0, N) へ隙間なくつなぐ。 要素が隙間か重なりを残すとき、音源の外を読むとき、
/// 長さが合わないとき、出力に有限でない値があるときは `Err`。
fn assemble_plan(
    source: &MemorySource<'_>,
    analyzed: &Analyzed,
    time_map: &TimeMap,
    plan: &[TimePlannedSegment],
    render_params: &TimeRenderParams,
) -> Result<Vec<f32>, String> {
    let width = usize::from(source.channels());
    let total = usize::try_from(source.frames().0).unwrap_or(usize::MAX);
    let mut output: Vec<f32> = Vec::with_capacity(source.interleaved().len());
    for element in plan {
        let start = usize::try_from(element.output.start.0)
            .map_err(|_| "計画の要素が出力の前から始まっています".to_string())?;
        let len = usize::try_from(element.output.len.0).unwrap_or(usize::MAX);
        if start != output.len() / width {
            return Err(format!(
                "計画の要素が出力を隙間なく覆っていません: 要素の開始 {start}、ここまでの長さ {}",
                output.len() / width
            ));
        }
        if start.saturating_add(len) > total {
            return Err("計画の要素が出力の終わりを超えています".to_string());
        }
        let rendered: Vec<f32> = match &element.kind {
            TimePlannedKind::Source => {
                let from = usize::try_from(element.source.start.0).unwrap_or(usize::MAX);
                if from.saturating_add(len) > total {
                    return Err("計画の要素が音源の外を読んでいます".to_string());
                }
                source.interleaved()[from * width..(from + len) * width].to_vec()
            }
            TimePlannedKind::Render { phrase, target } => {
                // のりしろを止めた要素は、`target` が書き出す範囲より広い (目標のカーブは止める前の範囲で求める)
                PsolaRenderer
                    .render(&PhraseRenderInput {
                        source,
                        phrase,
                        range: element.source,
                        target: *target,
                        frames: &analyzed.frames,
                        pitch_marks: &analyzed.pitch_marks,
                    })
                    .samples
            }
            TimePlannedKind::TimeRender { phrases, targets } => {
                PsolaTimeRenderer
                    .render(&TimeRenderInput {
                        source,
                        phrases,
                        targets,
                        time_map,
                        output: element.output,
                        range: element.source,
                        frames: &analyzed.frames,
                        pitch_marks: &analyzed.pitch_marks,
                        params: render_params,
                    })
                    .samples
            }
            TimePlannedKind::Gap { region, material } => render_gap(&GapRenderInput {
                source,
                region: *region,
                material: *material,
                output_len: len as u64,
                params: render_params,
            }),
        };
        if rendered.len() != len * width {
            return Err("要素の出力の長さが合いません".to_string());
        }
        output.extend_from_slice(&rendered);
    }
    if output.len() != total * width {
        return Err(format!(
            "計画が出力を覆いきっていません: {} フレームのうち {} フレーム",
            total,
            output.len() / width
        ));
    }
    if output.iter().any(|sample| !sample.is_finite()) {
        return Err("出力に有限でない値があります".to_string());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use vox_model::{
        AnalysisHash, FrameClass, FrameCount, Layered, NoteId, OutputSpan, SourceFrame, SourceHash,
        SourceRange, TimingLayers, TrackFrame,
    };
    use vox_render::TimePlannedKind;

    use super::*;

    /// 解析の値が空の `Analyzed`。 音源をそのまま参照する要素しか使わないテストにだけ使う。
    fn empty_analyzed() -> Analyzed {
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
        Analyzed {
            sample_rate: 48_000,
            channels: 1,
            frames,
            pitch_marks,
            phrases: Vec::new(),
        }
    }

    /// 音源の `[start, end)` の、手で組んだ音符。
    fn hand_note(id: u64, start: u64, end: u64) -> Note {
        fn layered<T: Copy>(base: T) -> Layered<T> {
            Layered {
                base,
                auto: None,
                manual: None,
            }
        }
        Note {
            id: NoteId(id),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: layered(Cents(6000.0)),
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 1.0,
            tags: Default::default(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(i64::try_from(start).expect("収まる")),
                    len: FrameCount(end - start),
                },
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    /// 48000 Hz で 1.2 秒の、手で組んだ解析の結果。 400 ms の音符が 2 つで、間は `gap` フレーム。 音符の中は
    /// 有声、ほかは無音。
    fn two_notes_with_a_gap(gap: u64) -> Analyzed {
        let notes = [(4_800, 24_000), (24_000 + gap, 43_200 + gap)];
        let voiced: Vec<bool> = (0..241_u64)
            .map(|index| {
                notes
                    .iter()
                    .any(|&(start, end)| (start..end).contains(&(index * 240)))
            })
            .collect();
        let frames = AnalysisFrames::new(
            48_000,
            240,
            1,
            voiced
                .iter()
                .map(|&voiced| voiced.then_some(Cents(6000.0)))
                .collect(),
            vec![None; voiced.len()],
            voiced
                .iter()
                .map(|&voiced| if voiced { 1.0 } else { 0.0 })
                .collect(),
            voiced
                .iter()
                .map(|&voiced| if voiced { -20.0 } else { -60.0 })
                .collect(),
            voiced
                .iter()
                .map(|&voiced| {
                    if voiced {
                        FrameClass::Voiced
                    } else {
                        FrameClass::Silence
                    }
                })
                .collect(),
        )
        .expect("解析のフレームの値");
        let phrase = Phrase::new(
            notes
                .iter()
                .zip(1..)
                .map(|(&(start, end), id)| hand_note(id, start, end))
                .collect(),
        )
        .expect("音符の順");
        Analyzed {
            frames,
            phrases: vec![Arc::new(phrase)],
            ..empty_analyzed()
        }
    }

    /// 音符 2 を 40 ms 遅らせた結果の表を、`--short-gap-max-ms 10` で作る。 音符の表の行は、番号・開始・長さの列
    /// だけにする。
    fn tables_with_a_limit_of_ten_ms(gap: u64) -> (Vec<String>, Vec<String>) {
        let args = ["--short-gap-max-ms".to_string(), "10".to_string()];
        let parsed = parse_params(&args);
        assert!(parsed.is_ok(), "{parsed:?}");
        let (map_params, _) = parsed.unwrap_or_default();
        let analyzed = two_notes_with_a_gap(gap);
        let edits = [NoteEdit {
            number: 2,
            shift_ms: 40,
            len_delta_ms: 0,
            cents: None,
        }];
        let phrases = apply_edits(&analyzed, &edits).expect("変更");
        let map = resolve_time_map(&TimeMapInput {
            phrases: &phrases,
            frames: Some(&analyzed.frames),
            source_len: FrameCount(57_600),
            sample_rate: 48_000,
            params: &map_params,
        });
        let text = result_table(&analyzed, &phrases, &edits, &map, 48_000);
        let (note_table, gap_table) = text.split_once("\n\n").expect("表が 2 つ");
        let note_rows = note_table
            .lines()
            .skip(1)
            .map(|line| line.split('\t').take(3).collect::<Vec<_>>().join("\t"))
            .collect();
        let gap_rows = gap_table.lines().skip(1).map(str::to_string).collect();
        (note_rows, gap_rows)
    }

    #[test]
    fn a_gap_of_exactly_the_short_gap_limit_keeps_its_length() {
        // 10 ms は 480 フレーム
        let (note_rows, gap_rows) = tables_with_a_limit_of_ten_ms(480);
        // 音符 1 が 40 ms 伸びる。 間の表は曲の終わりの間だけ (曲の終わりの間は短い間にならない)。 間の区分は、
        // 音符の直後のつなぎの長さ (5 ms) の後から始まる
        assert_eq!(note_rows, ["1\t0.100\t440.0", "2\t0.550\t400.0"]);
        assert_eq!(gap_rows, ["0.915\t285.0\t0.955\t-40.0"]);
    }

    #[test]
    fn a_gap_one_frame_longer_than_the_short_gap_limit_is_stretched() {
        let (note_rows, gap_rows) = tables_with_a_limit_of_ten_ms(481);
        // 音符 1 は変わらず、音符の間が 40 ms 延びる
        assert_eq!(note_rows, ["2\t0.550\t400.0"]);
        assert_eq!(
            gap_rows,
            ["0.505\t5.0\t0.505\t40.0", "0.915\t285.0\t0.955\t-40.0"]
        );
    }

    #[test]
    fn milliseconds_convert_to_the_same_size_of_frames_in_both_directions() {
        // 0.5 フレームは、正も負も大きさが 1 に丸まる (符号付きの割り算の切り捨てなら負は 0 になる)
        assert_eq!(ms_to_frames(1, 500), 1);
        assert_eq!(ms_to_frames(-1, 500), -1);
        assert_eq!(ms_to_frames(30, 44_100), 1323);
        assert_eq!(ms_to_frames(-30, 44_100), -1323);
        assert_eq!(ms_to_frames(11, 44_100), 485);
        assert_eq!(ms_to_frames(-11, 44_100), -485);
        assert_eq!(ms_to_frames(0, 48_000), 0);
        assert_eq!(
            ms_to_frames(i32::MIN, 384_000),
            -(i64::from(i32::MIN.unsigned_abs()) * 384)
        );
    }

    /// 出力の `[start, start + len)` に、音源の `[from, from + len)` をそのまま参照する要素。
    fn source_element(start: i64, len: u64, from: u64) -> TimePlannedSegment {
        TimePlannedSegment {
            output: OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            },
            source: SourceRange {
                start: SourceFrame(from),
                end: SourceFrame(from + len),
            },
            kind: TimePlannedKind::Source,
        }
    }

    /// 長さ 10 の音源 (値は添字) に計画をつなぐ。
    fn assemble(plan: &[TimePlannedSegment]) -> Result<Vec<f32>, String> {
        let samples: Vec<f32> = (0..10).map(|index| index as f32).collect();
        let source = MemorySource::new(&samples, 1, 48_000).expect("モノラルの音源");
        let analyzed = empty_analyzed();
        let time_map = resolve_time_map(&TimeMapInput {
            phrases: &[],
            frames: Some(&analyzed.frames),
            source_len: FrameCount(10),
            sample_rate: 48_000,
            params: &TimeMapParams::default(),
        });
        assemble_plan(
            &source,
            &analyzed,
            &time_map,
            plan,
            &TimeRenderParams::default(),
        )
    }

    #[test]
    fn a_stopped_margin_is_rendered_over_the_written_range_like_playback() {
        // 全体が有声の母音。 音符 [2400, 7200) を 200 セント上げる。 目標の範囲ののりしろは 960 フレーム、
        // 書き出す範囲ののりしろは 480 フレームに止めてある
        let vowel = vox_testkit::formant_voice(48_000, 9_600, |_| 5_700.0, |_| 1.0);
        let class = vec![FrameClass::Voiced; 40];
        let frames = AnalysisFrames::new(
            48_000,
            240,
            1,
            vec![Some(Cents(5_700.0)); 40],
            vec![Some(Cents(0.0)); 40],
            vec![1.0; 40],
            vec![-20.0; 40],
            class,
        )
        .expect("解析のフレームの値");
        let marks = vowel
            .cycle_starts
            .iter()
            .map(|start| SourceFrame(*start as u64))
            .collect();
        let pitch_marks =
            PitchMarks::new(SourceHash([1; 32]), AnalysisHash([2; 32]), 48_000, 1, marks)
                .expect("狭義に増えるマーク");
        let analyzed = Analyzed {
            frames,
            pitch_marks,
            ..empty_analyzed()
        };
        let mut raised = hand_note(1, 2_400, 7_200);
        raised.center = Layered {
            base: Cents(5_700.0),
            auto: None,
            manual: Some(Cents(5_900.0)),
        };
        let phrase = Arc::new(Phrase::new(vec![raised]).expect("1 音符"));
        let range = |start, end| SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        };
        let (written, target) = (range(1_920, 7_680), range(1_440, 8_160));
        let plan = [
            source_element(0, 1_920, 0),
            TimePlannedSegment {
                output: OutputSpan {
                    start: TrackFrame(1_920),
                    len: FrameCount(5_760),
                },
                source: written,
                kind: TimePlannedKind::Render {
                    phrase: Arc::clone(&phrase),
                    target,
                },
            },
            source_element(7_680, 1_920, 7_680),
        ];
        let source = MemorySource::new(&vowel.samples, 1, 48_000).expect("モノラルの音源");
        let time_map = resolve_time_map(&TimeMapInput {
            phrases: std::slice::from_ref(&phrase),
            frames: Some(&analyzed.frames),
            source_len: FrameCount(9_600),
            sample_rate: 48_000,
            params: &TimeMapParams::default(),
        });
        let output = assemble_plan(
            &source,
            &analyzed,
            &time_map,
            &plan,
            &TimeRenderParams::default(),
        )
        .expect("つなげる");

        let playback = PsolaRenderer.render(&PhraseRenderInput {
            source: &source,
            phrase: &phrase,
            range: written,
            target,
            frames: &analyzed.frames,
            pitch_marks: &analyzed.pitch_marks,
        });
        let bits = |samples: &[f32]| samples.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(output.len(), 9_600);
        assert!(bits(&output[1_920..7_680]) == bits(&playback.samples));
    }

    #[test]
    fn a_plan_that_covers_the_output_without_a_gap_is_assembled_in_order() {
        let plan = [source_element(0, 4, 0), source_element(4, 6, 4)];
        let expected: Vec<f32> = (0..10).map(|index| index as f32).collect();
        assert_eq!(assemble(&plan), Ok(expected));
    }

    #[test]
    fn a_plan_with_a_gap_is_rejected() {
        let plan = [source_element(0, 4, 0), source_element(5, 5, 5)];
        assert!(assemble(&plan).is_err());
    }

    #[test]
    fn a_plan_with_an_overlap_is_rejected() {
        let plan = [source_element(0, 6, 0), source_element(4, 6, 4)];
        assert!(assemble(&plan).is_err());
    }

    #[test]
    fn a_plan_with_a_gap_and_an_overlap_that_add_up_to_the_length_is_rejected() {
        // 長さの合計は 10 だが、2 つ目が 6 から始まり、3 つ目が 4 から始まる (順番が違う)
        let plan = [
            source_element(0, 4, 0),
            source_element(6, 4, 6),
            source_element(4, 2, 4),
        ];
        assert!(assemble(&plan).is_err());
    }

    #[test]
    fn a_plan_that_stops_short_of_the_end_is_rejected() {
        let plan = [source_element(0, 4, 0), source_element(4, 5, 4)];
        assert!(assemble(&plan).is_err());
    }

    #[test]
    fn a_plan_that_runs_past_the_end_is_rejected() {
        let plan = [source_element(0, 4, 0), source_element(4, 7, 4)];
        assert!(assemble(&plan).is_err());
    }

    #[test]
    fn a_plan_that_starts_before_the_output_is_rejected() {
        let plan = [source_element(-1, 5, 0), source_element(4, 6, 4)];
        assert!(assemble(&plan).is_err());
    }

    #[test]
    fn an_element_that_reads_outside_the_source_is_rejected() {
        let plan = [source_element(0, 4, 0), source_element(4, 6, 8)];
        assert!(assemble(&plan).is_err());
    }
}
