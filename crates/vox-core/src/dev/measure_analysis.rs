//! 手元の曲で解析を測るコマンド `measure_analysis` の本体 (f128)。 カラオケのテンポとキーの判定と、ボーカルの
//! 歌い出しの合う位置の探索を、アプリと同じ読み込み (`read_input`) と vox-analysis の公開の関数で行い、結果と
//! かかった時間を `項目: 値` の行にする。 `examples/measure_analysis.rs` は `run` を呼ぶだけである。
//!
//! 抜粋の指定 (`excerpts`) を付けると、カラオケの 40 秒の抜粋を 10 秒おきに取り、始まりの列を前後 300 ms の
//! 範囲で 20 ms 刻みにずらして探し、元の位置に戻る割合と合い具合の分布を出す。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない (測った数値を記録に写すときに、曲名が漏れないため)。

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use vox_analysis::{
    AlignmentPeak, AlignmentSearch, AnalysisProgress, AnalyzedNote, KeyAnalysis, NoAlignment, Pyin,
    ShiftRange, TempoAnalysis, analyze_key, analyze_tempo, analyze_vocal, is_worth_moving,
    onset_envelope, search_alignment,
};
use vox_io::AudioFormat;
use vox_model::{Cents, SAMPLE_RATE_RANGE, Seconds};

use super::safe_output::read_input;
use crate::analyze_job::to_mono;
use crate::vocal_alignment::voiced_run_starts;

/// 使い方の文。
const USAGE: &str = "使い方: measure_analysis <カラオケ> [<ボーカル> [excerpts]]";
/// 3 番目の引数に指定できる、ただ 1 つの語。
const EXCERPTS_WORD: &str = "excerpts";

/// 抜粋の長さ (秒)。
const EXCERPT_SECONDS: u32 = 40;
/// 抜粋の始まりの間隔 (秒)。
const EXCERPT_HOP_SECONDS: u32 = 10;
/// 数える抜粋の、音符の始まりの数の下限。
const MIN_EXCERPT_NOTES: usize = 20;
/// 始まりの列をずらす間隔 (秒)。
const OFFSET_STEP_SECONDS: f64 = 0.020;
/// ずらす間隔の数の、片側の上限 (前後 300 ms。 31 通り)。
const OFFSET_STEPS: i32 = 15;
/// 元の位置に戻ったとみなす、ずれの大きさの上限 (秒。 ちょうどを含む)。
const RETURN_TOLERANCE_SECONDS: f64 = 0.030;
/// 浮動小数点の誤差とみなす秒 (1 ns)。
const TIME_EPSILON_SECONDS: f64 = 1e-9;

/// 進捗を受け取らず、キャンセルもしない `AnalysisProgress`。 `measure_song_alignment` も使う。
pub(super) struct NoProgress;

impl AnalysisProgress for NoProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// OS から受け取った引数 (プログラム名を除く) を文字列にする。
///
/// # Errors
///
/// Unicode の文字列にできない引数があるとき。 文は何番目の引数かだけを示し、中身を入れない。
pub fn unicode_args(args: impl IntoIterator<Item = OsString>) -> Result<Vec<String>, String> {
    (1..)
        .zip(args)
        .map(|(position, arg)| {
            arg.into_string()
                .map_err(|_| format!("{position} 番目の引数: Unicode の文字列にできません"))
        })
        .collect()
}

/// 解析できることを確かめた、モノラルの音声。 `measure_timing_correction` と `measure_song_alignment` も使う。
pub(super) struct Audio {
    pub(super) mono: Vec<f32>,
    pub(super) sample_rate: u32,
}

/// `position` 番目の引数のファイルを読み、モノラルにする。
pub(super) fn load(position: usize, path: &str) -> Result<Audio, String> {
    let (samples, format) = load_interleaved(position, Path::new(path))?;
    Ok(Audio {
        mono: to_mono(&samples, format.channels).into_owned(),
        sample_rate: format.sample_rate,
    })
}

/// `position` 番目の引数のファイルを読み、解析できることを確かめて、インターリーブの PCM と形式を返す。
/// `listen_timing_correction` も使う。
pub(super) fn load_interleaved(
    position: usize,
    path: &Path,
) -> Result<(Vec<f32>, AudioFormat), String> {
    let fail = |reason: String| format!("{position} 番目の引数: {reason}");
    let (samples, format) = read_input(path).map_err(fail)?;
    if format.channels == 0 {
        return Err(fail("チャンネル数が 0 です".to_string()));
    }
    if samples.is_empty() {
        return Err(fail("音声が空です".to_string()));
    }
    // 範囲の外だと、解析の関数は panic する
    if !SAMPLE_RATE_RANGE.contains(&format.sample_rate) {
        return Err(fail(format!(
            "サンプルレートが対応の範囲の外です: {} Hz",
            format.sample_rate
        )));
    }
    Ok((samples, format))
}

/// 解析の関数が `None` を返したときの文。 キャンセルしないので、起きない。 `measure_reference_vocal` と `measure_song_alignment` も使う。
pub(super) fn unfinished() -> String {
    "解析を完了できませんでした".to_string()
}

/// 処理を実行して、結果とかかった時間を返す。 `measure_song_alignment` も使う。
pub(super) fn timed<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let started = Instant::now();
    let result = work();
    (result, started.elapsed())
}

/// 秒の小数第 3 位の文。 `measure_song_alignment` も使う。
pub(super) fn seconds_text(seconds: f64) -> String {
    format!("{seconds:.3} 秒")
}

/// 符号つきのミリ秒の、小数第 1 位の文。
fn shift_text(shift: Seconds) -> String {
    format!("{:+.1} ms", shift.0 * 1000.0)
}

/// カラオケのテンポの結果の行。
fn tempo_lines(tempo: &TempoAnalysis) -> Vec<String> {
    let TempoAnalysis::Detected(sections) = tempo else {
        return vec!["テンポ: 判定できない".to_string()];
    };
    let sections = sections.as_slice();
    let mut lines = vec![format!("区切りの数: {}", sections.len())];
    for (number, section) in (1..).zip(sections) {
        let start = section
            .start
            .map_or("曲の先頭".to_string(), |start| seconds_text(start.0));
        lines.push(format!("区切り {number} の始まり: {start}"));
        lines.push(format!("区切り {number} の BPM: {:.3}", section.bpm));
        lines.push(format!(
            "区切り {number} の小節の頭: {}",
            seconds_text(section.bar_start.0)
        ));
    }
    lines
}

/// カラオケのキーの結果の行。
fn key_lines(key: &KeyAnalysis) -> Vec<String> {
    let KeyAnalysis::Detected(candidates) = key else {
        return vec!["キー: 判定できない".to_string()];
    };
    (1..)
        .zip(candidates)
        .map(|(number, candidate)| {
            format!(
                "キー {number}: {} (相関 {:.3})",
                candidate.key.name(),
                candidate.correlation
            )
        })
        .collect()
}

/// カラオケのテンポとキーを判定して、行にする。
fn measure_karaoke(karaoke: &Audio) -> Result<Vec<String>, String> {
    let (tempo, tempo_time) =
        timed(|| analyze_tempo(&karaoke.mono, karaoke.sample_rate, &NoProgress));
    let (key, key_time) = timed(|| analyze_key(&karaoke.mono, karaoke.sample_rate, &NoProgress));
    let mut lines = tempo_lines(&tempo.ok_or_else(unfinished)?);
    lines.push(format!(
        "テンポの判定の時間: {}",
        seconds_text(tempo_time.as_secs_f64())
    ));
    lines.extend(key_lines(&key.ok_or_else(unfinished)?));
    lines.push(format!(
        "キーの判定の時間: {}",
        seconds_text(key_time.as_secs_f64())
    ));
    Ok(lines)
}

/// 音符の始まりの時刻 (元音源の秒)。
fn note_starts(notes: &[AnalyzedNote], sample_rate: u32) -> Vec<Seconds> {
    notes
        .iter()
        .map(|note| Seconds(note.src.start.0 as f64 / f64::from(sample_rate)))
        .collect()
}

/// 有声の区間 (F0 を持つフレームの続き) の、最初のフレームの時刻 (元音源の秒)。
fn voiced_starts(f0: &[Option<Cents>], hop: u32, sample_rate: u32) -> Vec<Seconds> {
    voiced_run_starts(f0)
        .map(|frame| Seconds(frame as f64 * f64::from(hop) / f64::from(sample_rate)))
        .collect()
}

/// 合う位置の探索の結果の行。
fn alignment_lines(result: &AlignmentSearch) -> Vec<String> {
    match result {
        AlignmentSearch::Found { best, others } => found_lines(*best, others),
        AlignmentSearch::NotFound(reason) => {
            let text = match reason {
                NoAlignment::TooFewNotes => "音符の始まりが足りない",
                NoAlignment::NoVoicedStart => "有声の区間の始まりがない",
                NoAlignment::FlatEnvelope => "カラオケの発音の強さに変化がない",
                NoAlignment::NoPeak => "範囲の中に山がない",
                NoAlignment::LowFit(_) => "合い具合が基準に満たない",
            };
            let mut lines = vec![format!("合う位置: なし ({text})")];
            if let NoAlignment::LowFit(peak) = reason {
                lines.push(format!("最も高い山の位置: {}", shift_text(peak.shift)));
                lines.push(format!("最も高い山の合い具合: {:.3}", peak.fit));
            }
            lines
        }
    }
}

/// 合う位置があったときの行。
fn found_lines(best: AlignmentPeak, others: &[AlignmentPeak]) -> Vec<String> {
    let mut lines = vec![
        format!("最良の位置: {}", shift_text(best.shift)),
        format!("最良の位置の合い具合: {:.3}", best.fit),
    ];
    if others.is_empty() {
        lines.push("ほかの候補: なし".to_string());
    }
    for (number, other) in (1..).zip(others) {
        lines.push(format!(
            "ほかの候補 {number}: {} (合い具合 {:.3})",
            shift_text(other.shift),
            other.fit
        ));
    }
    let verdict = if is_worth_moving(best.shift) {
        "動かす"
    } else {
        "動かさない"
    };
    lines.push(format!("判定: {verdict}"));
    lines
}

/// ボーカルの測定の結果。
struct VocalMeasurement {
    /// 曲全体の結果の行。
    lines: Vec<String>,
    /// 抜粋の測定に使う、音符の始まりと有声の区間の始まり。
    note_starts: Vec<Seconds>,
    voiced_starts: Vec<Seconds>,
}

/// ボーカルを解析し、曲全体で合う位置を探す。
fn measure_vocal(karaoke: &Audio, vocal: &Audio) -> Result<VocalMeasurement, String> {
    let (output, analysis_time) =
        timed(|| analyze_vocal(&vocal.mono, vocal.sample_rate, &Pyin::new(), &NoProgress));
    let output = output.ok_or_else(unfinished)?;
    let notes = note_starts(&output.notes, vocal.sample_rate);
    let voiced = voiced_starts(output.frames.f0(), output.frames.hop(), vocal.sample_rate);
    let (search, search_time) = timed(|| {
        onset_envelope(&karaoke.mono, karaoke.sample_rate, &NoProgress)
            .map(|envelope| search_alignment(&envelope, &notes, &voiced, ShiftRange::FULL))
    });
    let search = search.ok_or_else(unfinished)?;

    let mut lines = vec![
        format!("音符の始まり: {} 個", notes.len()),
        format!("有声の区間の始まり: {} 個", voiced.len()),
    ];
    lines.extend(alignment_lines(&search));
    lines.push(format!(
        "ボーカルの解析の時間: {}",
        seconds_text(analysis_time.as_secs_f64())
    ));
    lines.push(format!(
        "歌い出しの探索の時間: {}",
        seconds_text(search_time.as_secs_f64())
    ));
    Ok(VocalMeasurement {
        lines,
        note_starts: notes,
        voiced_starts: voiced,
    })
}

/// 抜粋の探索の集計。
#[derive(Debug, Clone, Default, PartialEq)]
struct ExcerptSummary {
    /// 数えた抜粋の個数。
    excerpts: usize,
    /// 探した回数。
    searches: usize,
    /// 元の位置から 30 ms 以内に戻った回数。
    returned: usize,
    /// 合い具合が基準以上の回数。
    fit_enough: usize,
    /// 山がなかった回数。
    no_peak: usize,
    /// 最も高い山の合い具合 (`measure_excerpts` が小さい順に並べて返す)。
    fits: Vec<f64>,
}

impl ExcerptSummary {
    /// 始まりの列を `offset` 秒ずらして探した 1 回の結果を数える。 戻ったかは、最も高い山の位置で決める
    /// (合い具合が基準に満たないものも、山の位置で数える)。
    fn record(&mut self, result: &AlignmentSearch, offset: f64) {
        self.searches += 1;
        let (peak, enough) = match result {
            AlignmentSearch::Found { best, .. } => (*best, true),
            AlignmentSearch::NotFound(NoAlignment::LowFit(peak)) => (*peak, false),
            AlignmentSearch::NotFound(_) => {
                self.no_peak += 1;
                return;
            }
        };
        if (peak.shift.0 + offset).abs() <= RETURN_TOLERANCE_SECONDS + TIME_EPSILON_SECONDS {
            self.returned += 1;
        }
        if enough {
            self.fit_enough += 1;
        }
        self.fits.push(peak.fit);
    }
}

/// `starts` のうち `[from, from + 40 秒)` に入るものを、`from` からの秒にする。
fn starts_in_excerpt(starts: &[Seconds], from: f64) -> Vec<f64> {
    let until = from + f64::from(EXCERPT_SECONDS);
    starts
        .iter()
        .filter(|start| (from..until).contains(&start.0))
        .map(|start| start.0 - from)
        .collect()
}

/// `times` を `offset` 秒ずらした始まりの列。
fn offset_starts(times: &[f64], offset: f64) -> Vec<Seconds> {
    times.iter().map(|time| Seconds(time + offset)).collect()
}

/// カラオケの抜粋ごとに、始まりの列をずらしながら合う位置を探す。 抜粋の PCM を切り出して発音の強さを
/// 求め直す (短い曲を読み込んだときの条件に近づける)。
///
/// `mono` はカラオケのモノラルの PCM で、始まりの時刻はカラオケの先頭を 0 とする秒。
fn measure_excerpts(
    mono: &[f32],
    sample_rate: u32,
    note_starts: &[Seconds],
    voiced_starts: &[Seconds],
) -> Result<ExcerptSummary, String> {
    let rate = sample_rate as usize;
    let length = EXCERPT_SECONDS as usize * rate;
    let hop = EXCERPT_HOP_SECONDS as usize * rate;
    let mut summary = ExcerptSummary::default();
    for first in (0..)
        .step_by(hop)
        .take_while(|first| first + length <= mono.len())
    {
        let from = first as f64 / f64::from(sample_rate);
        let notes = starts_in_excerpt(note_starts, from);
        if notes.len() < MIN_EXCERPT_NOTES {
            continue;
        }
        let voiced = starts_in_excerpt(voiced_starts, from);
        let envelope = onset_envelope(&mono[first..first + length], sample_rate, &NoProgress)
            .ok_or_else(unfinished)?;
        summary.excerpts += 1;
        for step in -OFFSET_STEPS..=OFFSET_STEPS {
            let offset = f64::from(step) * OFFSET_STEP_SECONDS;
            let result = search_alignment(
                &envelope,
                &offset_starts(&notes, offset),
                &offset_starts(&voiced, offset),
                ShiftRange::FULL,
            );
            summary.record(&result, offset);
        }
    }
    summary.fits.sort_by(f64::total_cmp);
    Ok(summary)
}

/// `個数/回数` を添えた割合の文。 回数が 0 なら `—`。
fn ratio_text(count: usize, total: usize) -> String {
    if total == 0 {
        return "—".to_string();
    }
    let percent = count as f64 / total as f64 * 100.0;
    format!("{percent:.1}% ({count}/{total})")
}

/// 抜粋の集計の行。 分布は、小さい順の合い具合の `(個数 − 1) × 割合` を四捨五入した添字の値。
fn excerpt_lines(summary: &ExcerptSummary) -> Vec<String> {
    let mut lines = vec![
        format!("数えた抜粋: {} 個", summary.excerpts),
        format!("探した回数: {} 回", summary.searches),
        format!(
            "元の位置から 30 ms 以内に戻った割合: {}",
            ratio_text(summary.returned, summary.searches)
        ),
        format!(
            "合い具合が基準以上の割合: {}",
            ratio_text(summary.fit_enough, summary.searches)
        ),
        format!("山がなかった回数: {} 回", summary.no_peak),
    ];
    for (name, ratio) in [
        ("最小", 0.0),
        (" 10%", 0.1),
        ("中央", 0.5),
        (" 90%", 0.9),
        ("最大", 1.0),
    ] {
        let index = (summary.fits.len().saturating_sub(1) as f64 * ratio).round() as usize;
        let value = summary
            .fits
            .get(index)
            .map_or("—".to_string(), |fit| format!("{fit:.3}"));
        lines.push(format!("合い具合の{name}: {value}"));
    }
    lines
}

/// 行を出力に書く。 `measure_reference_vocal` と `measure_song_alignment` も使う。
pub(super) fn write_lines(out: &mut dyn Write, lines: &[String]) -> Result<(), String> {
    lines
        .iter()
        .try_for_each(|line| writeln!(out, "{line}"))
        .and_then(|()| out.flush())
        .map_err(|error| format!("結果を出力できません: {error}"))
}

/// 測定のコマンドを実行する。 `args` はプログラム名を除いた引数 (`<カラオケ> [<ボーカル> [excerpts]]`)。
/// 結果は `out` に 1 行 1 項目で書く。
///
/// 入力をすべて読んで確かめてから測るので、引数と入力の誤りでは何も書かない。
///
/// # Errors
///
/// 引数の数が 0 か 4 以上、3 番目の引数が `excerpts` でない、入力を読めない、音声が空、サンプルレートが解析の
/// 範囲 (8000 Hz 以上 384000 Hz 以下) の外、結果を書けないとき。 文にはファイル名・パス・引数の文字列を
/// 入れず、何番目の引数かで示す。
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (karaoke_path, vocal_path, with_excerpts) = match args {
        [karaoke] => (karaoke, None, false),
        [karaoke, vocal] => (karaoke, Some(vocal), false),
        [karaoke, vocal, word] if word == EXCERPTS_WORD => (karaoke, Some(vocal), true),
        [_, _, _] => {
            return Err(format!(
                "3 番目の引数に指定できるのは {EXCERPTS_WORD} だけです\n{USAGE}"
            ));
        }
        _ => return Err(USAGE.to_string()),
    };
    let karaoke = load(1, karaoke_path)?;
    let vocal = vocal_path.map(|path| load(2, path)).transpose()?;

    write_lines(out, &measure_karaoke(&karaoke)?)?;
    let Some(vocal) = vocal else {
        return Ok(());
    };
    let measured = measure_vocal(&karaoke, &vocal)?;
    write_lines(out, &measured.lines)?;
    if with_excerpts {
        let summary = measure_excerpts(
            &karaoke.mono,
            karaoke.sample_rate,
            &measured.note_starts,
            &measured.voiced_starts,
        )?;
        write_lines(out, &excerpt_lines(&summary))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use vox_analysis::{
        AlignmentPeak, NoAlignment, Pyin, ShiftRange, analyze_key, analyze_tempo, analyze_vocal,
        is_worth_moving, onset_envelope, search_alignment,
    };
    use vox_model::{KeyMode, MusicalKey, TempoSection, TempoSections};
    use vox_testkit::{
        AccompanimentSpec, SynthNote, TempDir, accompaniment, noise, note_sequence, silence, sine,
        wav_f32,
    };

    use super::*;

    const KARAOKE_RATE: u32 = 24_000;
    const VOCAL_RATE: u32 = 16_000;

    /// 120 BPM の伴奏のモノラルの PCM。
    fn karaoke_pcm(sample_rate: u32, seconds: f64) -> Vec<f32> {
        accompaniment(&AccompanimentSpec::new(sample_rate, seconds, 120.0)).pcm
    }

    /// 同じ音を 2 チャンネルに並べる。
    fn stereo(mono: &[f32]) -> Vec<f32> {
        mono.iter().flat_map(|&sample| [sample, sample]).collect()
    }

    /// 拍から 0.1 秒遅れて始まる、0.35 秒の音符を 0.5 秒おきに `count` 個並べた歌声。
    fn vocal_pcm(count: usize) -> Vec<f32> {
        let notes: Vec<SynthNote> = (0..count)
            .map(|index| {
                let start = 0.1 + index as f64 * 0.5;
                SynthNote {
                    start,
                    end: start + 0.35,
                    cents: if index % 2 == 0 { 6000.0 } else { 6400.0 },
                }
            })
            .collect();
        note_sequence(VOCAL_RATE, count as f64 * 0.5, &notes)
    }

    fn write_wav(path: &Path, channels: u16, sample_rate: u32, samples: &[f32]) -> String {
        let written = fs::write(path, wav_f32(channels, sample_rate, samples));
        assert!(written.is_ok(), "{written:?}");
        path.display().to_string()
    }

    /// `run` の結果と、出力した行。
    fn run_lines(args: &[&str]) -> (Result<(), String>, Vec<String>) {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let mut out = Vec::new();
        let result = run(&args, &mut out);
        let text = String::from_utf8_lossy(&out);
        (result, text.lines().map(ToString::to_string).collect())
    }

    /// `項目: 値` の行の値。
    fn value_of<'a>(lines: &'a [String], item: &str) -> Option<&'a str> {
        let prefix = format!("{item}: ");
        lines.iter().find_map(|line| line.strip_prefix(&prefix))
    }

    fn seconds(times: &[f64]) -> Vec<Seconds> {
        times.iter().map(|&time| Seconds(time)).collect()
    }

    fn peak(shift: f64, fit: f64) -> AlignmentPeak {
        AlignmentPeak {
            shift: Seconds(shift),
            fit,
        }
    }

    fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
        let key = MusicalKey::new(tonic, mode);
        assert!(key.is_some());
        key.unwrap_or(MusicalKey::ALL[0])
    }

    #[test]
    fn karaoke_only_output_matches_the_public_analyses() {
        let dir = TempDir::new("measure-karaoke");
        let pcm = karaoke_pcm(KARAOKE_RATE, 12.0);
        let karaoke = write_wav(&dir.path().join("karaoke.wav"), 1, KARAOKE_RATE, &pcm);

        let (result, lines) = run_lines(&[&karaoke]);

        assert_eq!(result, Ok(()));
        let tempo = analyze_tempo(&pcm, KARAOKE_RATE, &NoProgress);
        assert!(
            matches!(tempo, Some(TempoAnalysis::Detected(_))),
            "{tempo:?}"
        );
        let Some(TempoAnalysis::Detected(sections)) = tempo else {
            return;
        };
        let first = sections.as_slice()[0];
        assert_eq!(sections.as_slice().len(), 1);
        assert_eq!(value_of(&lines, "区切りの数"), Some("1"), "{lines:?}");
        assert_eq!(value_of(&lines, "区切り 1 の始まり"), Some("曲の先頭"));
        assert_eq!(
            value_of(&lines, "区切り 1 の BPM"),
            Some(format!("{:.3}", first.bpm).as_str())
        );
        assert_eq!(
            value_of(&lines, "区切り 1 の小節の頭"),
            Some(format!("{:.3} 秒", first.bar_start.0).as_str())
        );
        let detected = analyze_key(&pcm, KARAOKE_RATE, &NoProgress);
        assert!(
            matches!(detected, Some(KeyAnalysis::Detected(_))),
            "{detected:?}"
        );
        let Some(KeyAnalysis::Detected(candidates)) = detected else {
            return;
        };
        for (number, candidate) in (1..).zip(candidates) {
            let expected = format!(
                "{} (相関 {:.3})",
                candidate.key.name(),
                candidate.correlation
            );
            assert_eq!(
                value_of(&lines, &format!("キー {number}")),
                Some(expected.as_str())
            );
        }
        for item in ["テンポの判定の時間", "キーの判定の時間"] {
            let value = value_of(&lines, item);
            assert!(
                value.is_some_and(|value| value.ends_with(" 秒")),
                "{item}: {value:?}"
            );
        }
        assert_eq!(value_of(&lines, "音符の始まり"), None);
        assert_eq!(value_of(&lines, "数えた抜粋"), None);
    }

    /// カラオケは 24 kHz のステレオで 10.5 秒、ボーカルは 16 kHz のモノラルで 12 秒 (最後の音符はカラオケの
    /// 外)。 サンプルレートとチャンネル数が違っても、それぞれの値で秒に直す。
    #[test]
    fn karaoke_and_vocal_output_matches_the_public_search() {
        let dir = TempDir::new("measure-vocal");
        let karaoke_stereo = stereo(&karaoke_pcm(KARAOKE_RATE, 10.5));
        let vocal_samples = vocal_pcm(24);
        let karaoke = write_wav(&dir.path().join("k.wav"), 2, KARAOKE_RATE, &karaoke_stereo);
        let vocal = write_wav(&dir.path().join("v.wav"), 1, VOCAL_RATE, &vocal_samples);

        let (result, lines) = run_lines(&[&karaoke, &vocal]);

        assert_eq!(result, Ok(()));
        let output = analyze_vocal(&vocal_samples, VOCAL_RATE, &Pyin::new(), &NoProgress);
        assert!(output.is_some());
        let Some(output) = output else {
            return;
        };
        let notes: Vec<Seconds> = output
            .notes
            .iter()
            .map(|note| Seconds(note.src.start.0 as f64 / f64::from(VOCAL_RATE)))
            .collect();
        let f0 = output.frames.f0();
        let hop = f64::from(output.frames.hop());
        let voiced: Vec<Seconds> = (0..f0.len())
            .filter(|&i| f0[i].is_some() && (i == 0 || f0[i - 1].is_none()))
            .map(|i| Seconds(i as f64 * hop / f64::from(VOCAL_RATE)))
            .collect();
        let envelope = onset_envelope(&to_mono(&karaoke_stereo, 2), KARAOKE_RATE, &NoProgress);
        assert!(envelope.is_some());
        let Some(envelope) = envelope else {
            return;
        };
        let search = search_alignment(&envelope, &notes, &voiced, ShiftRange::FULL);
        assert!(
            matches!(search, AlignmentSearch::Found { .. }),
            "{search:?}"
        );
        let AlignmentSearch::Found { best, others } = search else {
            return;
        };
        assert_eq!(notes.len(), 24);
        assert!((best.shift.0 + 0.1).abs() < 0.03, "{best:?}");

        assert_eq!(value_of(&lines, "音符の始まり"), Some("24 個"), "{lines:?}");
        assert_eq!(
            value_of(&lines, "有声の区間の始まり"),
            Some(format!("{} 個", voiced.len()).as_str())
        );
        assert_eq!(
            value_of(&lines, "最良の位置"),
            Some(format!("{:+.1} ms", best.shift.0 * 1000.0).as_str())
        );
        assert_eq!(
            value_of(&lines, "最良の位置の合い具合"),
            Some(format!("{:.3}", best.fit).as_str())
        );
        assert!(is_worth_moving(best.shift));
        assert_eq!(value_of(&lines, "判定"), Some("動かす"));
        for (number, other) in (1..).zip(&others) {
            let expected = format!(
                "{:+.1} ms (合い具合 {:.3})",
                other.shift.0 * 1000.0,
                other.fit
            );
            assert_eq!(
                value_of(&lines, &format!("ほかの候補 {number}")),
                Some(expected.as_str())
            );
        }
        for item in ["ボーカルの解析の時間", "歌い出しの探索の時間"] {
            assert!(value_of(&lines, item).is_some(), "{item}: {lines:?}");
        }
        assert!(value_of(&lines, "テンポの判定の時間").is_some());
        assert_eq!(value_of(&lines, "数えた抜粋"), None);
    }

    /// カラオケが 2 秒 (テンポもキーも判定できず、抜粋も取れない) で、ボーカルのほうが長い。
    #[test]
    fn a_short_karaoke_reports_undetectable_and_no_excerpts() {
        let dir = TempDir::new("measure-short");
        let karaoke = write_wav(
            &dir.path().join("k.wav"),
            1,
            KARAOKE_RATE,
            &karaoke_pcm(KARAOKE_RATE, 2.0),
        );
        let vocal = write_wav(&dir.path().join("v.wav"), 1, VOCAL_RATE, &vocal_pcm(6));

        let (result, lines) = run_lines(&[&karaoke, &vocal, "excerpts"]);

        assert_eq!(result, Ok(()));
        assert_eq!(
            value_of(&lines, "テンポ"),
            Some("判定できない"),
            "{lines:?}"
        );
        assert_eq!(value_of(&lines, "キー"), Some("判定できない"));
        assert_eq!(
            value_of(&lines, "合う位置"),
            Some("なし (音符の始まりが足りない)")
        );
        assert_eq!(value_of(&lines, "数えた抜粋"), Some("0 個"));
        assert_eq!(value_of(&lines, "探した回数"), Some("0 回"));
        assert_eq!(
            value_of(&lines, "元の位置から 30 ms 以内に戻った割合"),
            Some("—")
        );
        assert_eq!(value_of(&lines, "合い具合が基準以上の割合"), Some("—"));
        assert_eq!(value_of(&lines, "合い具合の中央"), Some("—"));
    }

    #[test]
    fn the_tempo_lines_list_every_section() {
        let sections = TempoSections::new(vec![
            TempoSection {
                start: None,
                bpm: 120.0,
                bar_start: Seconds(0.5),
                on_detected_beats: true,
            },
            TempoSection {
                start: Some(Seconds(45.25)),
                bpm: 126.1254,
                bar_start: Seconds(45.5),
                on_detected_beats: true,
            },
        ]);
        assert!(sections.is_some());
        let Some(sections) = sections else {
            return;
        };
        assert_eq!(
            tempo_lines(&TempoAnalysis::Detected(sections)),
            [
                "区切りの数: 2",
                "区切り 1 の始まり: 曲の先頭",
                "区切り 1 の BPM: 120.000",
                "区切り 1 の小節の頭: 0.500 秒",
                "区切り 2 の始まり: 45.250 秒",
                "区切り 2 の BPM: 126.125",
                "区切り 2 の小節の頭: 45.500 秒",
            ]
        );
        assert_eq!(
            tempo_lines(&TempoAnalysis::Undetectable),
            ["テンポ: 判定できない"]
        );
    }

    #[test]
    fn the_key_lines_use_the_names_of_the_screen() {
        let candidate = |tonic, mode, correlation| vox_analysis::KeyCandidate {
            key: key(tonic, mode),
            correlation,
        };
        assert_eq!(
            key_lines(&KeyAnalysis::Detected([
                candidate(4, KeyMode::Major, 0.8766),
                candidate(1, KeyMode::Minor, 0.5),
                candidate(11, KeyMode::Major, -0.25),
            ])),
            [
                "キー 1: E major (相関 0.877)",
                "キー 2: C# minor (相関 0.500)",
                "キー 3: B major (相関 -0.250)",
            ]
        );
        assert_eq!(
            key_lines(&KeyAnalysis::Undetectable),
            ["キー: 判定できない"]
        );
    }

    #[test]
    fn a_found_position_reports_the_others_and_whether_to_move() {
        let found = AlignmentSearch::Found {
            best: peak(-0.030, 8.1234),
            others: vec![peak(0.2, 5.0), peak(0.1004, 4.5)],
        };
        assert_eq!(
            alignment_lines(&found),
            [
                "最良の位置: -30.0 ms",
                "最良の位置の合い具合: 8.123",
                "ほかの候補 1: +200.0 ms (合い具合 5.000)",
                "ほかの候補 2: +100.4 ms (合い具合 4.500)",
                "判定: 動かす",
            ]
        );
        let near = AlignmentSearch::Found {
            best: peak(0.029, 6.0),
            others: Vec::new(),
        };
        assert_eq!(
            alignment_lines(&near),
            [
                "最良の位置: +29.0 ms",
                "最良の位置の合い具合: 6.000",
                "ほかの候補: なし",
                "判定: 動かさない",
            ]
        );
    }

    #[test]
    fn a_missing_position_reports_the_reason() {
        assert_eq!(
            alignment_lines(&AlignmentSearch::NotFound(NoAlignment::LowFit(peak(
                -0.0125, 4.4994
            )))),
            [
                "合う位置: なし (合い具合が基準に満たない)",
                "最も高い山の位置: -12.5 ms",
                "最も高い山の合い具合: 4.499",
            ]
        );
        for (reason, text) in [
            (NoAlignment::TooFewNotes, "音符の始まりが足りない"),
            (NoAlignment::NoVoicedStart, "有声の区間の始まりがない"),
            (
                NoAlignment::FlatEnvelope,
                "カラオケの発音の強さに変化がない",
            ),
            (NoAlignment::NoPeak, "範囲の中に山がない"),
        ] {
            assert_eq!(
                alignment_lines(&AlignmentSearch::NotFound(reason)),
                [format!("合う位置: なし ({text})")]
            );
        }
    }

    #[test]
    fn voiced_starts_are_the_first_frames_of_the_runs_of_f0() {
        let voiced = Some(Cents(6000.0));
        let f0 = [voiced, voiced, None, None, voiced, None, voiced];
        // 1 フレームは 240 ÷ 48000 = 5 ms
        assert_eq!(
            voiced_starts(&f0, 240, 48_000),
            seconds(&[0.0, 0.020, 0.030])
        );
        assert_eq!(voiced_starts(&[None, None], 240, 48_000), Vec::new());
    }

    #[test]
    fn note_starts_are_the_source_starts_in_seconds() {
        let note = |start| AnalyzedNote {
            src: vox_model::SourceRange {
                start: vox_model::SourceFrame(start),
                end: vox_model::SourceFrame(start + 10),
            },
            center: Cents(6000.0),
            confidence: 1.0,
            tags: std::collections::BTreeSet::new(),
        };
        assert_eq!(
            note_starts(&[note(8000), note(20_000)], 16_000),
            seconds(&[0.5, 1.25])
        );
    }

    /// 戻ったかは、最も高い山の位置と、始まりをずらした量の和で決める (30 ms ちょうどは戻る)。
    #[test]
    fn a_search_returns_when_the_highest_peak_is_within_thirty_milliseconds() {
        let found = |shift| AlignmentSearch::Found {
            best: peak(shift, 7.0),
            others: Vec::new(),
        };
        let low = |shift| AlignmentSearch::NotFound(NoAlignment::LowFit(peak(shift, 3.0)));
        let mut summary = ExcerptSummary::default();
        // -10 - 20 = -30 ms、+50 - 20 = +30 ms
        summary.record(&found(-0.010), -0.020);
        summary.record(&low(0.050), -0.020);
        // 30 ms を超える
        summary.record(&found(0.031), 0.0);
        summary.record(&low(-0.290), 0.320_1);
        summary.record(&AlignmentSearch::NotFound(NoAlignment::NoPeak), 0.0);
        summary.record(&AlignmentSearch::NotFound(NoAlignment::FlatEnvelope), 0.0);
        summary.record(&AlignmentSearch::NotFound(NoAlignment::NoVoicedStart), 0.0);
        assert_eq!(
            summary,
            ExcerptSummary {
                excerpts: 0,
                searches: 7,
                returned: 2,
                fit_enough: 2,
                no_peak: 3,
                fits: vec![7.0, 3.0, 7.0, 3.0],
            }
        );
    }

    #[test]
    fn the_excerpt_lines_show_the_ratios_and_the_distribution() {
        // 11 個の合い具合。 10% は (11 − 1) × 0.1 = 1 番目、90% は 9 番目
        let summary = ExcerptSummary {
            excerpts: 2,
            searches: 12,
            returned: 9,
            fit_enough: 8,
            no_peak: 1,
            fits: (0..11).map(f64::from).collect(),
        };
        assert_eq!(
            excerpt_lines(&summary),
            [
                "数えた抜粋: 2 個",
                "探した回数: 12 回",
                "元の位置から 30 ms 以内に戻った割合: 75.0% (9/12)",
                "合い具合が基準以上の割合: 66.7% (8/12)",
                "山がなかった回数: 1 回",
                "合い具合の最小: 0.000",
                "合い具合の 10%: 1.000",
                "合い具合の中央: 5.000",
                "合い具合の 90%: 9.000",
                "合い具合の最大: 10.000",
            ]
        );
        // 4 個なら、中央は (4 − 1) × 0.5 = 1.5 を四捨五入した 2 番目
        let four = ExcerptSummary {
            fits: vec![1.0, 2.0, 3.0, 4.0],
            ..summary
        };
        assert_eq!(
            value_of(&excerpt_lines(&four), "合い具合の中央"),
            Some("3.000")
        );
        assert_eq!(
            excerpt_lines(&ExcerptSummary::default()),
            [
                "数えた抜粋: 0 個",
                "探した回数: 0 回",
                "元の位置から 30 ms 以内に戻った割合: —",
                "合い具合が基準以上の割合: —",
                "山がなかった回数: 0 回",
                "合い具合の最小: —",
                "合い具合の 10%: —",
                "合い具合の中央: —",
                "合い具合の 90%: —",
                "合い具合の最大: —",
            ]
        );
    }

    const EXCERPT_RATE: u32 = 12_000;

    /// 120 BPM の伴奏と、その拍と小節の頭の時刻。
    fn excerpt_song(seconds: f64) -> (Vec<f32>, Vec<f64>, Vec<f64>) {
        let made = accompaniment(&AccompanimentSpec::new(EXCERPT_RATE, seconds, 120.0));
        (made.pcm, made.beats, made.bars)
    }

    fn excerpts_of(pcm: &[f32], notes: &[f64], voiced: &[f64]) -> ExcerptSummary {
        let summary = measure_excerpts(pcm, EXCERPT_RATE, &seconds(notes), &seconds(voiced));
        assert!(summary.is_ok(), "{summary:?}");
        summary.unwrap_or_default()
    }

    #[test]
    fn a_sixty_second_karaoke_has_three_excerpts_of_thirty_one_searches() {
        let (pcm, beats, bars) = excerpt_song(60.0);

        let aligned = excerpts_of(&pcm, &beats, &bars);

        assert_eq!(
            (aligned.excerpts, aligned.searches, aligned.no_peak),
            (3, 93, 0)
        );
        // 戻らないのは、抜粋ごとに、始まりを 300 ms 前へずらした 1 回だけである。 この曲の山は拍から
        // 約 0.7 ms 後ろにあるので、戻る位置が +300.7 ms となって探す範囲の外に出て、半拍隣の山が選ばれる
        assert_eq!((aligned.returned, aligned.fit_enough), (90, 93));
        assert_eq!(aligned.fits.len(), 93);
        assert!(aligned.fits.is_sorted(), "{:?}", aligned.fits);

        // 始まりを 0.1 秒遅らせると、最も高い山は元の位置から 100 ms ずれた所 (拍) になる
        let late = |times: &[f64]| times.iter().map(|time| time + 0.1).collect::<Vec<f64>>();
        let shifted = excerpts_of(&pcm, &late(&beats), &late(&bars));
        assert_eq!((shifted.excerpts, shifted.searches), (3, 93));
        assert_eq!(shifted.returned, 0);
    }

    #[test]
    fn only_excerpts_with_twenty_or_more_notes_are_counted() {
        let (pcm, beats, bars) = excerpt_song(40.0);
        let counted = excerpts_of(&pcm, &beats[..20], &bars);
        assert_eq!((counted.excerpts, counted.searches), (1, 31));
        let few = excerpts_of(&pcm, &beats[..19], &bars);
        assert_eq!(few, ExcerptSummary::default());
        // 抜粋の範囲は、始まりを含み、40 秒ちょうどを含まない
        let mut outside = beats[..19].to_vec();
        outside.push(40.0);
        assert_eq!(
            excerpts_of(&pcm, &outside, &bars),
            ExcerptSummary::default()
        );
    }

    #[test]
    fn a_karaoke_shorter_than_forty_seconds_has_no_excerpt() {
        let (pcm, beats, bars) = excerpt_song(40.0);
        assert_eq!(pcm.len(), 480_000);
        assert_eq!(excerpts_of(&pcm, &beats, &bars).excerpts, 1);
        assert_eq!(
            excerpts_of(&pcm[..pcm.len() - 1], &beats, &bars),
            ExcerptSummary::default()
        );
    }

    #[test]
    fn a_silent_karaoke_counts_every_search_as_without_a_peak() {
        let (_, beats, bars) = excerpt_song(40.0);
        let summary = excerpts_of(&silence(480_000), &beats, &bars);
        assert_eq!(
            summary,
            ExcerptSummary {
                excerpts: 1,
                searches: 31,
                returned: 0,
                fit_enough: 0,
                no_peak: 31,
                fits: Vec::new(),
            }
        );
    }

    /// `first` 秒から `end` 秒の前まで、`spacing` ± `jitter` 秒の不規則な間隔で並ぶ時刻。
    fn irregular_times(seed: u64, first: f64, spacing: f64, jitter: f64, end: f64) -> Vec<f64> {
        noise(seed, jitter, 200)
            .into_iter()
            .scan(first, |next, x| {
                let time = *next;
                *next += spacing + f64::from(x);
                Some(time)
            })
            .take_while(|&time| time < end)
            .collect()
    }

    /// `times` の時刻に、減衰する 1 kHz の短い音を鳴らす。
    fn clicks(sample_rate: u32, seconds: f64, times: &[f64]) -> Vec<f32> {
        let rate = f64::from(sample_rate);
        let mut pcm = silence((seconds * rate) as usize);
        let click = sine(sample_rate, 1000.0, 0.5, (0.030 * rate) as usize);
        for time in times {
            let start = (time * rate).round() as usize;
            for (index, (slot, value)) in pcm.iter_mut().skip(start).zip(&click).enumerate() {
                *slot += value * (-(index as f64) / (0.005 * rate)).exp() as f32;
            }
        }
        pcm
    }

    /// 公開の関数で別に求めた、`froms` 秒から始まる 40 秒の抜粋の集計。 1 回の数え方は `record` を使う。
    fn expected_excerpts(
        karaoke: &[f32],
        sample_rate: u32,
        froms: &[u32],
        notes: &[f64],
        voiced: &[f64],
    ) -> ExcerptSummary {
        let mut summary = ExcerptSummary::default();
        for &from in froms {
            let first = (from * sample_rate) as usize;
            let slice = &karaoke[first..first + 40 * sample_rate as usize];
            let envelope = onset_envelope(slice, sample_rate, &NoProgress);
            assert!(envelope.is_some());
            let Some(envelope) = envelope else {
                return summary;
            };
            let from = f64::from(from);
            summary.excerpts += 1;
            for step in -15..=15 {
                let offset = f64::from(step) * 0.020;
                let shifted = |times: &[f64]| -> Vec<Seconds> {
                    times
                        .iter()
                        .filter(|&&time| time >= from && time < from + 40.0)
                        .map(|&time| Seconds(time - from + offset))
                        .collect()
                };
                let result = search_alignment(
                    &envelope,
                    &shifted(notes),
                    &shifted(voiced),
                    ShiftRange::FULL,
                );
                summary.record(&result, offset);
            }
        }
        summary.fits.sort_by(f64::total_cmp);
        summary
    }

    /// 始まりの間隔が不規則なので、抜粋と違う所の音や、ずれた時刻の始まりは合わない。
    #[test]
    fn every_excerpt_is_searched_in_its_own_part_of_the_karaoke() {
        let beats = irregular_times(7, 0.5, 0.6, 0.2, 59.5);
        let bars: Vec<f64> = beats.iter().copied().step_by(4).collect();
        let pcm = clicks(EXCERPT_RATE, 60.0, &beats);

        let summary = excerpts_of(&pcm, &beats, &bars);

        assert_eq!(
            summary,
            expected_excerpts(&pcm, EXCERPT_RATE, &[0, 10, 20], &beats, &bars)
        );
        assert_eq!((summary.excerpts, summary.searches), (3, 93));
        // 抜粋ごとの 1 回は、始まりを 300 ms 前へずらした回で、戻る位置が探す範囲の端の外に出る
        assert_eq!((summary.returned, summary.fit_enough), (90, 90));
    }

    /// 続けて歌う 4 つの音符の組を不規則な間隔で並べるので、40 秒の抜粋の音符は 20 個以上で、有声の区間は
    /// 20 個より少ない。 カラオケは 24 kHz で 50 秒 (抜粋は 2 個)、ボーカルは 8 kHz。
    #[test]
    fn excerpts_of_a_run_match_the_public_functions() {
        const RATE: u32 = 8000;
        let groups = irregular_times(11, 0.3, 2.6, 0.4, 43.0);
        let notes: Vec<SynthNote> = groups
            .iter()
            .flat_map(|&group| {
                (0..4).map(move |index| {
                    let start = group + f64::from(index) * 0.3;
                    SynthNote {
                        start,
                        end: group + f64::from(index + 1) * 0.3,
                        cents: if index % 2 == 0 { 6000.0 } else { 6200.0 },
                    }
                })
            })
            .collect();
        // 次の音符の始まりを、前の音符の終わりとビット単位で同じにする (組の中は続けて歌う)
        let mut notes = notes;
        for index in 1..notes.len() {
            if index % 4 != 0 {
                notes[index].start = notes[index - 1].end;
            }
        }
        let beats: Vec<f64> = notes.iter().map(|note| note.start).collect();
        let vocal_samples = note_sequence(RATE, 45.0, &notes);
        let karaoke_samples = clicks(KARAOKE_RATE, 50.0, &beats);
        let dir = TempDir::new("measure-excerpts");
        let karaoke = write_wav(&dir.path().join("k.wav"), 1, KARAOKE_RATE, &karaoke_samples);
        let vocal = write_wav(&dir.path().join("v.wav"), 1, RATE, &vocal_samples);

        let (result, lines) = run_lines(&[&karaoke, &vocal, "excerpts"]);

        assert_eq!(result, Ok(()));
        let output = analyze_vocal(&vocal_samples, RATE, &Pyin::new(), &NoProgress);
        assert!(output.is_some());
        let Some(output) = output else {
            return;
        };
        let starts: Vec<f64> = note_starts(&output.notes, RATE)
            .iter()
            .map(|start| start.0)
            .collect();
        let voiced: Vec<f64> = voiced_starts(output.frames.f0(), output.frames.hop(), RATE)
            .iter()
            .map(|start| start.0)
            .collect();
        for from in [0.0, 10.0] {
            let within = |times: &[f64]| {
                times
                    .iter()
                    .filter(|&&time| time >= from && time < from + 40.0)
                    .count()
            };
            assert!(within(&starts) >= 20, "{}", within(&starts));
            assert!(within(&voiced) < 20, "{}", within(&voiced));
        }
        let expected =
            expected_excerpts(&karaoke_samples, KARAOKE_RATE, &[0, 10], &starts, &voiced);
        assert_eq!((expected.excerpts, expected.searches), (2, 62));
        // 戻らないのは、抜粋ごとに、探す範囲の端にかかる 1 回である
        assert_eq!((expected.returned, expected.fit_enough), (60, 62));
        let expected = excerpt_lines(&expected);
        assert_eq!(
            lines.get(lines.len().saturating_sub(expected.len())..),
            Some(expected.as_slice()),
            "{lines:?}"
        );
    }

    /// 単独のサロゲート (Windows 以外では UTF-8 でないバイト) を含み、Unicode の文字列にできない引数。
    fn not_unicode() -> OsString {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let units: Vec<u16> = "himitsu".encode_utf16().chain([0xD800]).collect();
            OsString::from_wide(&units)
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(b"himitsu\xff".to_vec())
        }
    }

    #[test]
    fn an_argument_that_is_not_unicode_fails_with_its_position_only() {
        let text = |value: &str| OsString::from(value);
        assert_eq!(
            unicode_args([text("曲 a.wav"), text("b.wav")]),
            Ok(vec!["曲 a.wav".to_string(), "b.wav".to_string()])
        );
        assert_eq!(
            unicode_args([text("a.wav"), not_unicode()]),
            Err("2 番目の引数: Unicode の文字列にできません".to_string())
        );
    }

    /// S2 と S3 で使う、特徴のある名前のファイル。
    struct Inputs {
        dir: TempDir,
        karaoke: String,
        vocal: String,
        text: String,
        empty: String,
        low_rate: String,
        missing: String,
    }

    fn inputs() -> Inputs {
        let dir = TempDir::new("himitsu-folder");
        let path = |name: &str| dir.path().join(name);
        let karaoke = write_wav(
            &path("himitsu-karaoke.wav"),
            1,
            KARAOKE_RATE,
            &karaoke_pcm(KARAOKE_RATE, 2.0),
        );
        let vocal = write_wav(&path("himitsu-vocal.wav"), 1, VOCAL_RATE, &vocal_pcm(4));
        let empty = write_wav(&path("himitsu-empty.wav"), 1, VOCAL_RATE, &[]);
        let low_rate = write_wav(&path("himitsu-low.wav"), 1, 4000, &silence(4000));
        let text = path("himitsu-text.wav");
        let written = fs::write(&text, "音声ではないファイル");
        assert!(written.is_ok(), "{written:?}");
        let text = text.display().to_string();
        let missing = path("himitsu-missing.wav").display().to_string();
        Inputs {
            dir,
            karaoke,
            vocal,
            text,
            empty,
            low_rate,
            missing,
        }
    }

    /// 失敗の引数の組と、誤りの文の始まり。
    fn failures(inputs: &Inputs) -> Vec<(Vec<&str>, &'static str)> {
        let Inputs {
            karaoke,
            vocal,
            text,
            empty,
            low_rate,
            missing,
            ..
        } = inputs;
        let usage = "使い方: measure_analysis ";
        let third = "3 番目の引数";
        vec![
            (vec![], usage),
            (vec![karaoke, vocal, "excerpts", "himitsu-extra"], usage),
            (vec![karaoke, vocal, "himitsu-word"], third),
            (vec![missing], "1 番目の引数"),
            (vec![karaoke, missing], "2 番目の引数"),
            (vec![text], "1 番目の引数"),
            (vec![karaoke, text], "2 番目の引数"),
            (vec![empty], "1 番目の引数"),
            (vec![karaoke, empty], "2 番目の引数"),
            (vec![low_rate], "1 番目の引数"),
            (vec![karaoke, low_rate, "excerpts"], "2 番目の引数"),
        ]
    }

    #[test]
    fn invalid_arguments_and_inputs_fail_with_the_position_of_the_argument() {
        let inputs = inputs();
        for (args, start) in failures(&inputs) {
            let (result, lines) = run_lines(&args);
            assert!(
                result
                    .as_ref()
                    .is_err_and(|message| message.starts_with(start)),
                "{start}: {result:?}"
            );
            assert_eq!(lines, Vec::<String>::new(), "{start}");
        }
    }

    #[test]
    fn neither_the_output_nor_the_errors_contain_the_names_of_the_inputs() {
        let inputs = inputs();
        let folder = inputs.dir.path().display().to_string();
        let mut texts = Vec::new();
        let successes = [
            vec![inputs.karaoke.as_str()],
            vec![&inputs.karaoke, &inputs.vocal],
            vec![&inputs.karaoke, &inputs.vocal, "excerpts"],
        ];
        for args in successes {
            let (result, lines) = run_lines(&args);
            assert_eq!(result, Ok(()));
            assert!(!lines.is_empty());
            texts.extend(lines);
        }
        for (args, _) in failures(&inputs) {
            let (result, _) = run_lines(&args);
            assert!(result.is_err());
            texts.extend(result.err());
        }
        for text in texts {
            assert!(
                !text.contains("himitsu") && !text.contains(&folder),
                "{text}"
            );
        }
    }

    /// フォルダの中のファイルの名前と中身 (名前の順)。
    fn contents(folder: &Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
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

    #[test]
    fn a_sample_rate_is_loaded_up_to_384000() {
        let dir = TempDir::new("measure-analysis-rate");
        let limit = write_wav(&dir.path().join("limit.wav"), 1, 384_000, &[0.0; 16]);
        let above = write_wav(&dir.path().join("above.wav"), 1, 384_001, &[0.0; 16]);

        assert_eq!(load(1, &limit).map(|audio| audio.sample_rate), Ok(384_000));
        assert_eq!(
            load(2, &above).map(|audio| audio.sample_rate),
            Err("2 番目の引数: サンプルレートが対応の範囲の外です: 384001 Hz".to_string())
        );
    }

    #[test]
    fn the_inputs_are_not_changed_and_no_file_is_created() {
        let inputs = inputs();
        let before = contents(inputs.dir.path());
        assert_eq!(before.len(), 5);

        let (result, lines) = run_lines(&[&inputs.karaoke, &inputs.vocal, "excerpts"]);

        assert_eq!(result, Ok(()));
        assert!(value_of(&lines, "数えた抜粋").is_some(), "{lines:?}");
        assert_eq!(contents(inputs.dir.path()), before);
    }
}
