//! 手元の曲でタイミングの補正を測るコマンド `measure_timing_correction` の本体 (f140)。
//! `examples/measure_timing_correction.rs` は `run` を呼ぶだけである。
//!
//! 位置の合った歌を正解とし、まとまりごとに乱数でずらした歌を補正して、正解との外れを比べる。 補正は
//! `timing_correction` の部品で、歌全体と、まとまりを減らした抜粋の両方を測り、平均をタブ区切りの表にする。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない。

use std::io::Write;
use std::ops::Range;
use std::sync::Arc;

use rayon::prelude::*;
use vox_model::{BeatResolution, FrameCount, Grid, Note, Phrase, TempoSections};

use super::measure_analysis::{Audio, load};
use super::shift_vocal::analyze_base;
use super::timing_correction::{
    Corrected, Shift, SongData, correct, finite, karaoke_grid, shift_aims, shifted_song,
};
use crate::{BeatEstimate, EstimateSettings, NoteCluster, TimingSettings, note_clusters};

/// 使い方の文。
const USAGE: &str = "使い方: measure_timing_correction <カラオケ> <ボーカル> [数値の引数]...";

/// 抜粋のまとまりの数。
const EXCERPT_SIZES: [usize; 4] = [10, 20, 40, 80];
/// 乱数でずらす条件の、繰り返しの回数。 種は 0 から。
const SEEDS: u64 = 20;

/// 表の見出し。
const HEADER: [&str; 15] = [
    "範囲",
    "抜粋の数",
    "ずらし方",
    "細かさ",
    "強さ",
    "補正前の外れ (ms)",
    "補正後の外れ (ms)",
    "悪化 (%)",
    "改善 (%)",
    "動かした (%)",
    "届かなかった (%)",
    "使われ方",
    "ばらつき (ms)",
    "偏り (ms)",
    "無関係 (%)",
];

/// ずらし方 1 つ。
struct ShiftKind {
    label: &'static str,
    shift: Shift,
    /// 乱数の回数。 ずらさない条件は乱数を使わないので 1 回。
    seeds: u64,
}

const SHIFT_KINDS: [ShiftKind; 4] = [
    ShiftKind {
        label: "0",
        shift: Shift {
            spread: 0.0,
            delay: 0.0,
        },
        seeds: 1,
    },
    ShiftKind {
        label: "30",
        shift: Shift {
            spread: 0.030,
            delay: 0.0,
        },
        seeds: SEEDS,
    },
    ShiftKind {
        label: "50",
        shift: Shift {
            spread: 0.050,
            delay: 0.0,
        },
        seeds: SEEDS,
    },
    ShiftKind {
        label: "40+30",
        shift: Shift {
            spread: 0.040,
            delay: 0.030,
        },
        seeds: SEEDS,
    },
];

/// 比べる細かさと強さの組 1 つ。
struct Condition {
    resolution_label: &'static str,
    resolution: BeatResolution,
    strength_label: &'static str,
    strength: f64,
}

const CONDITIONS: [Condition; 6] = [
    Condition {
        resolution_label: "自動",
        resolution: BeatResolution::Auto,
        strength_label: "30",
        strength: 0.3,
    },
    Condition {
        resolution_label: "自動",
        resolution: BeatResolution::Auto,
        strength_label: "50",
        strength: 0.5,
    },
    Condition {
        resolution_label: "自動",
        resolution: BeatResolution::Auto,
        strength_label: "80",
        strength: 0.8,
    },
    Condition {
        resolution_label: "16分",
        resolution: BeatResolution::Sixteenth,
        strength_label: "30",
        strength: 0.3,
    },
    Condition {
        resolution_label: "16分",
        resolution: BeatResolution::Sixteenth,
        strength_label: "50",
        strength: 0.5,
    },
    Condition {
        resolution_label: "16分",
        resolution: BeatResolution::Sixteenth,
        strength_label: "80",
        strength: 0.8,
    },
];

/// 数値の引数 1 つ。
struct NumericArgument {
    name: &'static str,
    /// 値が受け付けられないときの文。
    requirement: &'static str,
    /// 値を読んで設定に入れる。 受け付けられない値なら `None`。
    set: fn(&mut EstimateSettings, &str) -> Option<()>,
}

const INTEGER: &str = "1 以上の整数を指定してください";
const NOT_NEGATIVE: &str = "0 以上の数を指定してください";

const NUMERIC_ARGUMENTS: [NumericArgument; 11] = [
    NumericArgument {
        name: "--min-clusters",
        requirement: INTEGER,
        set: |settings, value| {
            settings.min_clusters = count(value)?;
            Some(())
        },
    },
    NumericArgument {
        name: "--min-confidence",
        requirement: "0 以上 1 以下の数を指定してください",
        set: |settings, value| {
            settings.min_confidence = finite(value).filter(|x| (0.0..=1.0).contains(x))?;
            Some(())
        },
    },
    NumericArgument {
        name: "--weights",
        requirement: "0 より大きい 4 つの数を、コンマで区切って指定してください",
        set: |settings, value| {
            let weights: [f64; 4] = numbers(value)?;
            let sum: f64 = weights.iter().sum();
            if !sum.is_finite() || weights.iter().any(|&weight| weight <= 0.0) {
                return None;
            }
            settings.weights = weights.map(|weight| weight / sum);
            Some(())
        },
    },
    NumericArgument {
        name: "--spread-ms",
        requirement: "0 より大きい数を指定してください",
        set: |settings, value| {
            settings.spread = finite(value).filter(|&x| x > 0.0)? / 1000.0;
            Some(())
        },
    },
    NumericArgument {
        name: "--bias-ms",
        requirement: "有限の数を指定してください",
        set: |settings, value| {
            settings.bias = finite(value)? / 1000.0;
            Some(())
        },
    },
    NumericArgument {
        name: "--unrelated",
        requirement: "0 より大きく 1 未満の数を指定してください",
        set: |settings, value| {
            settings.unrelated = finite(value).filter(|&x| x > 0.0 && x < 1.0)?;
            Some(())
        },
    },
    NumericArgument {
        name: "--weight-prior",
        requirement: NOT_NEGATIVE,
        set: |settings, value| {
            settings.weight_prior = finite(value).filter(|&x| x >= 0.0)?;
            Some(())
        },
    },
    NumericArgument {
        name: "--bias-limit-ms",
        requirement: NOT_NEGATIVE,
        set: |settings, value| {
            settings.bias_limit = finite(value).filter(|&x| x >= 0.0)? / 1000.0;
            Some(())
        },
    },
    NumericArgument {
        name: "--spread-range-ms",
        requirement: "0 より大きい 下限,上限 を、下限が上限以下になるように指定してください",
        set: |settings, value| {
            let (low, high) = bounds(value)?;
            settings.spread_range = (low / 1000.0, high / 1000.0);
            Some(())
        },
    },
    NumericArgument {
        name: "--unrelated-range",
        requirement: "0 より大きく 1 未満の 下限,上限 を、下限が上限以下になるように指定してください",
        set: |settings, value| {
            settings.unrelated_range = bounds(value).filter(|&(_, high)| high < 1.0)?;
            Some(())
        },
    },
    NumericArgument {
        name: "--iterations",
        requirement: INTEGER,
        set: |settings, value| {
            settings.iterations = count(value)?;
            Some(())
        },
    },
];

/// 1 以上の整数。
fn count(value: &str) -> Option<usize> {
    value.parse().ok().filter(|&count| count >= 1)
}

/// コンマで区切った `N` 個の有限の数。
fn numbers<const N: usize>(value: &str) -> Option<[f64; N]> {
    let numbers: Option<Vec<f64>> = value.split(',').map(finite).collect();
    numbers?.try_into().ok()
}

/// `下限,上限` (0 < 下限 <= 上限)。
fn bounds(value: &str) -> Option<(f64, f64)> {
    let [low, high] = numbers(value)?;
    (low > 0.0 && low <= high).then_some((low, high))
}

/// 数値の引数 (`--名前 値` の列) を、初期値に反映する。
///
/// 前提: `options` は、コマンドの 3 番目以降の引数。
fn parse_settings(options: &[String]) -> Result<EstimateSettings, String> {
    let fail = |position: usize, reason: &str| format!("{position} 番目の引数: {reason}");
    let mut settings = EstimateSettings::default();
    let mut seen = Vec::new();
    for (position, pair) in (3..).step_by(2).zip(options.chunks(2)) {
        let argument = NUMERIC_ARGUMENTS
            .iter()
            .find(|argument| argument.name == pair[0])
            .ok_or_else(|| fail(position, "数値の引数の名前ではありません"))?;
        if seen.contains(&argument.name) {
            return Err(fail(position, "同じ数値の引数が 2 回指定されています"));
        }
        seen.push(argument.name);
        let value = pair
            .get(1)
            .ok_or_else(|| fail(position, "値がありません"))?;
        (argument.set)(&mut settings, value)
            .ok_or_else(|| fail(position + 1, argument.requirement))?;
    }
    Ok(settings)
}

/// 音符の列の補正 1 回の指標。 割合は %。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Trial {
    /// 補正前と補正後の、正解との差の絶対値の平均 (ms)。
    before_ms: f64,
    after_ms: f64,
    /// 外れが 20 ms 以上増えた音符と、減った音符の割合。
    worse: f64,
    better: f64,
    /// 開始が動いた音符の割合。
    moved: f64,
    /// 狙いが 0 でない音符のうち、狙いに 1 ms 以上届かなかった割合。 そういう音符がなければ `None`。
    unreached: Option<f64>,
    estimate: Option<BeatEstimate>,
}

/// `truth` (正解の開始) と同じ順の音符の補正の結果から、指標を求める。
fn trial(truth: &[i64], corrected: &Corrected, sample_rate: u32) -> Trial {
    let rate = i64::from(sample_rate);
    let (mut before_sum, mut after_sum) = (0, 0);
    let (mut worse, mut better, mut moved, mut aimed, mut unreached) = (0, 0, 0, 0, 0);
    for (note, &at) in corrected.notes.iter().zip(truth) {
        let before = (note.before - at).abs();
        let after = (note.after - at).abs();
        before_sum += before;
        after_sum += after;
        // 20 ms は 1/50 秒
        worse += usize::from((after - before) * 50 >= rate);
        better += usize::from((before - after) * 50 >= rate);
        moved += usize::from(note.after != note.before);
        aimed += usize::from(note.aim != 0);
        unreached += usize::from(note.misses_aim(sample_rate));
    }
    let notes = truth.len();
    let mean_ms = |frames: i64| frames as f64 * 1000.0 / (notes as f64 * rate as f64);
    let percent = |part: usize, whole: usize| part as f64 * 100.0 / whole as f64;
    Trial {
        before_ms: mean_ms(before_sum),
        after_ms: mean_ms(after_sum),
        worse: percent(worse, notes),
        better: percent(better, notes),
        moved: percent(moved, notes),
        unreached: (aimed > 0).then(|| percent(unreached, aimed)),
        estimate: corrected.estimate,
    }
}

/// 値の平均。 値がなければ `None`。
fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0_usize), |(sum, count), value| {
        (sum + value, count + 1)
    });
    (count > 0).then(|| sum / count as f64)
}

/// 指標を等しい重みで平均する。 値のないもの (`unreached`・`estimate`) は、ある回だけで平均する。
///
/// 前提: `trials` は空でない。
fn average(trials: &[Trial]) -> Trial {
    let of = |value: fn(&Trial) -> f64| mean(trials.iter().map(value)).unwrap_or_default();
    let estimates: Vec<BeatEstimate> = trials.iter().filter_map(|trial| trial.estimate).collect();
    let of_estimates = |value: &dyn Fn(&BeatEstimate) -> f64| mean(estimates.iter().map(value));
    let estimate = || {
        let mut weights = [0.0; 4];
        for (position, weight) in weights.iter_mut().enumerate() {
            *weight = of_estimates(&|estimate| estimate.weights[position])?;
        }
        Some(BeatEstimate {
            weights,
            spread: of_estimates(&|estimate| estimate.spread)?,
            bias: of_estimates(&|estimate| estimate.bias)?,
            unrelated: of_estimates(&|estimate| estimate.unrelated)?,
        })
    };
    Trial {
        before_ms: of(|trial| trial.before_ms),
        after_ms: of(|trial| trial.after_ms),
        worse: of(|trial| trial.worse),
        better: of(|trial| trial.better),
        moved: of(|trial| trial.moved),
        unreached: mean(trials.iter().filter_map(|trial| trial.unreached)),
        estimate: estimate(),
    }
}

/// まとまりが `size` 個の抜粋の、先頭のまとまりの位置。 先頭から `size / 2` 個おきに、収まるだけ全部。
///
/// 前提: `size` は 2 以上。
fn excerpt_starts(clusters: usize, size: usize) -> Vec<usize> {
    (0..)
        .step_by(size / 2)
        .take_while(|start| start + size <= clusters)
        .collect()
}

/// まとまりが `size` 個の抜粋ごとの、音符の範囲。
fn excerpt_note_ranges(clusters: &[NoteCluster], size: usize) -> Vec<Range<usize>> {
    excerpt_starts(clusters.len(), size)
        .into_iter()
        .map(|start| clusters[start].notes.start..clusters[start + size - 1].notes.end)
        .collect()
}

/// 時間の順で `notes` の範囲の音符だけを残した歌。 解析のフレームの値と音源の長さは全体のまま。
fn excerpt_song(song: &SongData, notes: &Range<usize>) -> Result<SongData, String> {
    let mut phrases = Vec::new();
    let mut first = 0;
    for phrase in &song.phrases {
        let kept: Vec<Note> = (first..)
            .zip(phrase.notes())
            .filter(|(index, _)| notes.contains(index))
            .map(|(_, note)| note.clone())
            .collect();
        first += phrase.notes().len();
        if kept.len() == phrase.notes().len() {
            phrases.push(Arc::clone(phrase));
        } else if !kept.is_empty() {
            let cut = Phrase::new(kept).ok_or_else(|| "音符が重なります".to_string())?;
            phrases.push(Arc::new(cut));
        }
    }
    Ok(SongData {
        phrases,
        ..song.clone()
    })
}

/// 表の 1 行。
fn row_line(
    scope: &str,
    excerpts: usize,
    shift: &str,
    condition: &Condition,
    value: &Trial,
) -> String {
    let unreached = value
        .unreached
        .map_or_else(|| "-".to_string(), |share| format!("{share:.1}"));
    let estimate = match (condition.resolution, value.estimate) {
        (BeatResolution::Auto, Some(estimate)) => [
            estimate
                .weights
                .map(|weight| format!("{weight:.2}"))
                .join("/"),
            format!("{:.1}", estimate.spread * 1000.0),
            format!("{:.1}", estimate.bias * 1000.0),
            format!("{:.1}", estimate.unrelated * 100.0),
        ],
        (BeatResolution::Auto, None) => std::array::from_fn(|_| "推定できない".to_string()),
        _ => std::array::from_fn(|_| "-".to_string()),
    };
    let mut fields = vec![
        scope.to_string(),
        excerpts.to_string(),
        shift.to_string(),
        condition.resolution_label.to_string(),
        condition.strength_label.to_string(),
        format!("{:.1}", value.before_ms),
        format!("{:.1}", value.after_ms),
        format!("{:.1}", value.worse),
        format!("{:.1}", value.better),
        format!("{:.1}", value.moved),
        unreached,
    ];
    fields.extend(estimate);
    fields.join("\t")
}

/// 測る範囲 1 つ (全体か、ある個数の抜粋の全部)。
struct Scope {
    label: String,
    /// 抜粋ごとの音符の範囲。 取れなければ空。
    excerpts: Vec<Range<usize>>,
    settings: EstimateSettings,
}

/// 全体と、個数ごとの抜粋。 抜粋には、推定に要るまとまりの数の決まりを当てない。
fn scopes(clusters: &[NoteCluster], notes: usize, settings: &EstimateSettings) -> Vec<Scope> {
    let whole = Scope {
        label: "全体".to_string(),
        excerpts: std::iter::once(0..notes).collect(),
        settings: settings.clone(),
    };
    let excerpts = EXCERPT_SIZES.iter().map(|&size| Scope {
        label: size.to_string(),
        excerpts: excerpt_note_ranges(clusters, size),
        settings: EstimateSettings {
            min_clusters: 1,
            ..settings.clone()
        },
    });
    std::iter::once(whole).chain(excerpts).collect()
}

/// ずらした歌 1 つ分の指標。 範囲、抜粋、`CONDITIONS` の順。
type RunTrials = Vec<Vec<Vec<Trial>>>;

/// 歌全体を 1 回ずらし、すべての範囲の抜粋を、すべての細かさと強さの組で補正する。
fn measure_run(
    song: &SongData,
    truth: &[i64],
    grid: &Grid,
    scopes: &[Scope],
    shift: &Shift,
    seed: u64,
) -> Result<RunTrials, String> {
    let shifted = shifted_song(song, &shift_aims(song, shift, seed))?;
    let measure = |scope: &Scope, notes: &Range<usize>| {
        let excerpt = excerpt_song(&shifted, notes)?;
        CONDITIONS
            .iter()
            .map(|condition| {
                let timing = TimingSettings {
                    strength: condition.strength,
                    resolution: condition.resolution,
                };
                let corrected = correct(&excerpt, grid, timing, &scope.settings)?;
                Ok(trial(
                    &truth[notes.clone()],
                    &corrected,
                    excerpt.sample_rate,
                ))
            })
            .collect::<Result<Vec<Trial>, String>>()
    };
    scopes
        .iter()
        .map(|scope| {
            scope
                .excerpts
                .iter()
                .map(|notes| measure(scope, notes))
                .collect()
        })
        .collect()
}

/// 歌を測って、出力する行にする。
fn report(
    song: &SongData,
    grid: &Grid,
    sections: &TempoSections,
    settings: &EstimateSettings,
) -> Result<Vec<String>, String> {
    let notes: Vec<&Note> = song
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .collect();
    let clusters = note_clusters(&notes, song.sample_rate);
    let truth: Vec<i64> = notes
        .iter()
        .map(|note| i64::try_from(note.src.start.0).unwrap_or(i64::MAX))
        .collect();
    let scopes = scopes(&clusters, notes.len(), settings);
    // ずらし方の番号と種の組。 回ごとの計算は独立なので並べて実行する (結果の順は変わらない)
    let runs: Vec<(usize, u64)> = (0..)
        .zip(&SHIFT_KINDS)
        .flat_map(|(kind, shift)| (0..shift.seeds).map(move |seed| (kind, seed)))
        .collect();
    let measured: Vec<Result<RunTrials, String>> = runs
        .par_iter()
        .map(|&(kind, seed)| {
            let shift = &SHIFT_KINDS[kind].shift;
            measure_run(song, &truth, grid, &scopes, shift, seed)
        })
        .collect();
    let measured: Vec<RunTrials> = measured.into_iter().collect::<Result<_, _>>()?;

    let mut lines: Vec<String> = sections
        .as_slice()
        .iter()
        .map(|section| format!("BPM: {:.3}", section.bpm))
        .collect();
    lines.push(format!("音符: {}", notes.len()));
    lines.push(format!("まとまり: {}", clusters.len()));
    lines.push(HEADER.join("\t"));
    for (index, scope) in scopes.iter().enumerate() {
        if scope.excerpts.is_empty() {
            lines.push(format!("抜粋 {}: 取れない", scope.label));
            continue;
        }
        for (kind, shift) in SHIFT_KINDS.iter().enumerate() {
            for (column, condition) in CONDITIONS.iter().enumerate() {
                let trials: Vec<Trial> = runs
                    .iter()
                    .zip(&measured)
                    .filter(|((run_kind, _), _)| *run_kind == kind)
                    .flat_map(|(_, trials)| trials[index].iter().map(|excerpt| excerpt[column]))
                    .collect();
                lines.push(row_line(
                    &scope.label,
                    scope.excerpts.len(),
                    shift.label,
                    condition,
                    &average(&trials),
                ));
            }
        }
    }
    Ok(lines)
}

/// ボーカル (2 番目の引数) を解析して、歌のデータにする。
fn analyze_song(vocal: &Audio) -> Result<SongData, String> {
    let fail = |reason: String| format!("2 番目の引数: {reason}");
    let analysis = analyze_base(&vocal.mono, 1, vocal.sample_rate).map_err(fail)?;
    if analysis.phrases.is_empty() {
        return Err(fail("音符が見つかりません".to_string()));
    }
    Ok(SongData {
        sample_rate: vocal.sample_rate,
        source_len: FrameCount(vocal.mono.len() as u64),
        frames: analysis.frames,
        phrases: analysis.phrases,
    })
}

/// 測定のコマンドを実行する。 `args` はプログラム名を除いた引数 (`<カラオケ> <ボーカル> [数値の引数]...`)。
///
/// 引数と入力を確かめ、測り終えてから `out` に書くので、誤りでは何も書かない。
///
/// # Errors
///
/// 引数が 2 個未満、数値の引数の名前・値が受け付けられない (ファイルを読む前に調べる)、入力を読めない、音声が空、
/// サンプルレートが解析の範囲 (8000 Hz 以上 384000 Hz 以下) の外、カラオケのテンポを判定できない、ボーカルに
/// 音符がない、結果を書けないとき。 文にはファイル名・パス・引数の文字列を入れず、何番目の引数かで示す。
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let [karaoke_path, vocal_path, options @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let settings = parse_settings(options)?;
    let karaoke = load(1, karaoke_path)?;
    let vocal = load(2, vocal_path)?;
    let (grid, sections) = karaoke_grid(&karaoke.mono, karaoke.sample_rate)
        .ok_or_else(|| "1 番目の引数: テンポを判定できません".to_string())?;
    let song = analyze_song(&vocal)?;
    let mut text = report(&song, &grid, &sections, &settings)?.join("\n");
    text.push('\n');
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| format!("結果を出力できません: {error}"))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;

    use vox_model::{FrameCount, Note, Phrase};
    use vox_testkit::{
        AccompanimentSpec, SynthNote, TempDir, accompaniment, note_sequence, wav_f32,
    };

    use super::super::measure_analysis::load;
    use super::super::timing_correction::{
        CorrectedNote, Shift, correct, karaoke_grid, shift_aims, shifted_song,
    };
    use super::*;
    use crate::dev::shift_vocal::analyze_base;
    use crate::pitch_correction_tests::{analysis_of, note_at, some};
    use crate::{TargetStatus, TimingSettings};

    // ---- 指標 ----

    /// (狙い, 補正前, 補正後) の組の補正の結果。
    fn corrected(notes: &[(i64, i64, i64)]) -> Corrected {
        Corrected {
            status: TargetStatus::Found,
            estimate: None,
            notes: notes
                .iter()
                .map(|&(aim, before, after)| CorrectedNote { aim, before, after })
                .collect(),
            phrases: Vec::new(),
        }
    }

    /// 1 フレームが 1 ms の、音符 1 つの指標。
    fn single(truth: i64, note: (i64, i64, i64)) -> Trial {
        trial(&[truth], &corrected(&[note]), 1000)
    }

    #[test]
    fn a_note_is_worse_from_twenty_milliseconds() {
        assert_eq!(single(1000, (20, 1000, 1020)).worse, 100.0);
        assert_eq!(single(1000, (19, 1000, 1019)).worse, 0.0);
        // 外れは絶対値で比べる
        assert_eq!(single(1000, (-20, 1000, 980)).worse, 100.0);
        assert_eq!(single(1000, (20, 1000, 1020)).better, 0.0);
    }

    #[test]
    fn a_note_is_better_from_twenty_milliseconds() {
        assert_eq!(single(1000, (-20, 1030, 1010)).better, 100.0);
        assert_eq!(single(1000, (-19, 1030, 1011)).better, 0.0);
        assert_eq!(single(1000, (20, 970, 990)).better, 100.0);
        assert_eq!(single(1000, (-20, 1030, 1010)).worse, 0.0);
    }

    #[test]
    fn a_note_misses_its_aim_from_one_millisecond() {
        assert_eq!(single(0, (30, 1000, 1029)).unreached, Some(100.0));
        assert_eq!(single(0, (30, 1000, 1031)).unreached, Some(100.0));
        assert_eq!(single(0, (30, 1000, 1030)).unreached, Some(0.0));
    }

    #[test]
    fn a_trial_counts_the_notes_and_averages_the_errors() {
        // 8 kHz。 正解からの外れは、補正前が 240・320・0・80 フレーム、補正後が 0・80・0・80 フレーム。
        let result = Corrected {
            estimate: Some(estimate(0.5)),
            ..corrected(&[
                (-240, 1240, 1000),
                (240, 1680, 1920),
                (0, 3000, 3000),
                (80, 4080, 4080),
            ])
        };
        let found = trial(&[1000, 2000, 3000, 4000], &result, 8000);
        assert_eq!(
            found,
            Trial {
                before_ms: 20.0,
                after_ms: 5.0,
                worse: 0.0,
                better: 50.0,
                moved: 50.0,
                // 狙いのある 3 個のうち 1 個
                unreached: Some(100.0 / 3.0),
                estimate: Some(estimate(0.5)),
            }
        );
    }

    #[test]
    fn a_trial_without_aims_has_no_unreached_share() {
        let found = trial(&[0, 500], &corrected(&[(0, 0, 0), (0, 500, 500)]), 1000);
        assert_eq!(found.unreached, None);
        assert_eq!(found.moved, 0.0);
    }

    fn estimate(value: f64) -> BeatEstimate {
        BeatEstimate {
            weights: [value; 4],
            spread: value,
            bias: value,
            unrelated: value,
        }
    }

    #[test]
    fn the_average_weighs_the_trials_equally_and_skips_missing_values() {
        let first = Trial {
            before_ms: 10.0,
            after_ms: 4.0,
            worse: 0.0,
            better: 50.0,
            moved: 100.0,
            unreached: Some(30.0),
            estimate: Some(estimate(0.25)),
        };
        let second = Trial {
            before_ms: 30.0,
            after_ms: 8.0,
            worse: 10.0,
            better: 0.0,
            moved: 50.0,
            unreached: None,
            estimate: None,
        };
        let third = Trial {
            unreached: Some(10.0),
            estimate: Some(estimate(0.75)),
            ..second
        };
        assert_eq!(
            average(&[first, second, third]),
            Trial {
                before_ms: 70.0 / 3.0,
                after_ms: 20.0 / 3.0,
                worse: 20.0 / 3.0,
                better: 50.0 / 3.0,
                moved: 200.0 / 3.0,
                unreached: Some(20.0),
                estimate: Some(estimate(0.5)),
            }
        );
        let none = average(&[second, second]);
        assert_eq!(none.unreached, None);
        assert_eq!(none.estimate, None);
    }

    // ---- 抜粋 ----

    #[test]
    fn excerpts_start_every_half_of_their_size() {
        assert_eq!(excerpt_starts(25, 10), [0, 5, 10, 15]);
        assert_eq!(excerpt_starts(24, 10), [0, 5, 10]);
        assert_eq!(excerpt_starts(10, 10), [0]);
        assert!(excerpt_starts(9, 10).is_empty());
        assert_eq!(excerpt_starts(80, 80), [0]);
        assert!(excerpt_starts(79, 80).is_empty());
    }

    #[test]
    fn an_excerpt_takes_the_notes_of_its_clusters() {
        // まとまりの音符の数は 2・1・3・1・1。 2 個の抜粋の先頭は、まとまりの 0・1・2・3。
        let ends = [0, 2, 3, 6, 7, 8];
        let clusters: Vec<NoteCluster> = ends
            .windows(2)
            .map(|pair| NoteCluster {
                notes: pair[0]..pair[1],
                muted: false,
            })
            .collect();
        assert_eq!(excerpt_note_ranges(&clusters, 2), [0..3, 2..6, 3..7, 6..8]);
    }

    fn note(id: u64) -> Note {
        note_at(id, id * 1000, id * 1000 + 300, 6000.0)
    }

    fn ids_of(phrases: &[Arc<Phrase>]) -> Vec<Vec<u64>> {
        phrases
            .iter()
            .map(|phrase| phrase.notes().iter().map(|note| note.id.0).collect())
            .collect()
    }

    fn song_of(rate: u32, len: u64, phrases: Vec<Vec<Note>>, mono: &[f32]) -> SongData {
        let analysis = some(analyze_base(mono, 1, rate).ok(), "解析");
        SongData {
            sample_rate: rate,
            source_len: FrameCount(len),
            frames: analysis.frames,
            phrases: analysis_of(phrases).phrases,
        }
    }

    #[test]
    fn an_excerpt_song_keeps_only_its_notes() {
        let phrases = vec![
            vec![note(1), note(2)],
            vec![note(3)],
            vec![note(4), note(5)],
            vec![note(6)],
        ];
        let song = song_of(8000, 80_000, phrases, &[0.0; 8000]);
        let cut = some(excerpt_song(&song, &(1..4)).ok(), "抜粋");
        assert_eq!(ids_of(&cut.phrases), [vec![2], vec![3], vec![4]]);
        assert_eq!(cut.sample_rate, 8000);
        assert_eq!(cut.source_len, FrameCount(80_000));
        assert_eq!(cut.frames, song.frames);
        // 全部が入るフレーズは、そのまま共有する
        assert!(Arc::ptr_eq(&cut.phrases[1], &song.phrases[1]));
    }

    // ---- 行 ----

    #[test]
    fn a_row_is_tab_separated() {
        let value = Trial {
            before_ms: 24.04,
            after_ms: 19.96,
            worse: 2.24,
            better: 33.333,
            moved: 66.666,
            unreached: Some(12.34),
            estimate: Some(BeatEstimate {
                weights: [0.401, 0.099, 0.404, 0.096],
                spread: 0.02344,
                bias: -0.0041,
                unrelated: 0.1234,
            }),
        };
        assert_eq!(
            row_line("10", 4, "40+30", &CONDITIONS[2], &value),
            "10\t4\t40+30\t自動\t80\t24.0\t20.0\t2.2\t33.3\t66.7\t12.3\t0.40/0.10/0.40/0.10\t23.4\t-4.1\t12.3"
        );
        let missing = Trial {
            unreached: None,
            estimate: None,
            ..value
        };
        assert_eq!(
            row_line("全体", 1, "0", &CONDITIONS[1], &missing),
            "全体\t1\t0\t自動\t50\t24.0\t20.0\t2.2\t33.3\t66.7\t-\t推定できない\t推定できない\t推定できない\t推定できない"
        );
        assert_eq!(
            row_line("全体", 1, "30", &CONDITIONS[4], &value),
            "全体\t1\t30\t16分\t50\t24.0\t20.0\t2.2\t33.3\t66.7\t12.3\t-\t-\t-\t-"
        );
    }

    // ---- 引数 ----

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    /// `run` の結果と、出力した文字列。
    fn run_text(args: &[&str]) -> (Result<(), String>, String) {
        let mut out = Vec::new();
        let result = run(&strings(args), &mut out);
        (result, String::from_utf8_lossy(&out).into_owned())
    }

    fn settings_of(options: &[&str]) -> EstimateSettings {
        let parsed = parse_settings(&strings(options));
        assert!(parsed.is_ok(), "{options:?}: {parsed:?}");
        parsed.unwrap_or_default()
    }

    #[test]
    fn numeric_arguments_take_the_values_at_the_limits() {
        assert_eq!(settings_of(&[]), EstimateSettings::default());
        assert_eq!(settings_of(&["--min-clusters", "1"]).min_clusters, 1);
        assert_eq!(settings_of(&["--min-confidence", "0"]).min_confidence, 0.0);
        assert_eq!(settings_of(&["--min-confidence", "1"]).min_confidence, 1.0);
        assert_eq!(
            settings_of(&["--weights", "4,1,4,1"]).weights,
            [0.4, 0.1, 0.4, 0.1]
        );
        assert_eq!(settings_of(&["--weights", "2,2,2,2"]).weights, [0.25; 4]);
        assert_eq!(settings_of(&["--spread-ms", "25"]).spread, 0.025);
        assert_eq!(settings_of(&["--bias-ms", "-15"]).bias, -0.015);
        assert_eq!(settings_of(&["--unrelated", "0.001"]).unrelated, 0.001);
        assert_eq!(settings_of(&["--unrelated", "0.999"]).unrelated, 0.999);
        assert_eq!(settings_of(&["--weight-prior", "0"]).weight_prior, 0.0);
        assert_eq!(settings_of(&["--bias-limit-ms", "0"]).bias_limit, 0.0);
        assert_eq!(
            settings_of(&["--spread-range-ms", "5,5"]).spread_range,
            (0.005, 0.005)
        );
        assert_eq!(
            settings_of(&["--unrelated-range", "0.01,0.999"]).unrelated_range,
            (0.01, 0.999)
        );
        assert_eq!(settings_of(&["--iterations", "1"]).iterations, 1);
        // 書いた値だけが変わる
        let two = settings_of(&["--iterations", "7", "--min-clusters", "30"]);
        assert_eq!(
            two,
            EstimateSettings {
                iterations: 7,
                min_clusters: 30,
                ..EstimateSettings::default()
            }
        );
    }

    /// ないファイルを渡すので、引数の誤りの文は、ファイルを読む前に出る。
    fn error_of(options: &[&str]) -> String {
        let mut args = vec!["no-such-karaoke", "no-such-vocal"];
        args.extend_from_slice(options);
        let (result, text) = run_text(&args);
        assert_eq!(text, "");
        result.err().unwrap_or_default()
    }

    #[test]
    fn numeric_arguments_outside_the_limits_fail_before_reading() {
        const INTEGER: &str = "1 以上の整数を指定してください";
        const CONFIDENCE: &str = "0 以上 1 以下の数を指定してください";
        const WEIGHTS: &str = "0 より大きい 4 つの数を、コンマで区切って指定してください";
        const POSITIVE: &str = "0 より大きい数を指定してください";
        const FINITE: &str = "有限の数を指定してください";
        const UNRELATED: &str = "0 より大きく 1 未満の数を指定してください";
        const NOT_NEGATIVE: &str = "0 以上の数を指定してください";
        const SPREAD_RANGE: &str =
            "0 より大きい 下限,上限 を、下限が上限以下になるように指定してください";
        const UNRELATED_RANGE: &str =
            "0 より大きく 1 未満の 下限,上限 を、下限が上限以下になるように指定してください";
        let cases: [(&str, &[&str], &str); 12] = [
            ("--min-clusters", &["0", "-1", "1.5", "a"], INTEGER),
            ("--iterations", &["0", "-1", "inf"], INTEGER),
            (
                "--min-confidence",
                &["-0.001", "1.001", "NaN", "inf"],
                CONFIDENCE,
            ),
            (
                "--weights",
                &[
                    "1,1,1",
                    "1,1,1,1,1",
                    "0,1,1,1",
                    "1,1,1,-1",
                    "1,NaN,1,1",
                    "1,1,inf,1",
                    "1e308,1e308,1,1",
                    "1,1,1,a",
                ],
                WEIGHTS,
            ),
            ("--spread-ms", &["0", "-1", "NaN", "inf"], POSITIVE),
            ("--bias-ms", &["NaN", "inf", "-inf", ""], FINITE),
            ("--unrelated", &["0", "1", "NaN", "inf"], UNRELATED),
            ("--weight-prior", &["-0.001", "NaN", "inf"], NOT_NEGATIVE),
            ("--bias-limit-ms", &["-0.001", "NaN", "inf"], NOT_NEGATIVE),
            (
                "--spread-range-ms",
                &["0,5", "6,5", "5", "5,6,7", "NaN,5", "5,inf"],
                SPREAD_RANGE,
            ),
            (
                "--unrelated-range",
                &["0,0.5", "0.5,0.4", "0.1,1", "0.5", "0.1,NaN", "inf,inf"],
                UNRELATED_RANGE,
            ),
            ("--min-clusters", &["--iterations"], INTEGER),
        ];
        for (name, values, reason) in cases {
            for value in values {
                assert_eq!(
                    error_of(&[name, value]),
                    format!("4 番目の引数: {reason}"),
                    "{name} {value}"
                );
            }
        }
    }

    #[test]
    fn unknown_duplicate_and_missing_arguments_are_errors() {
        assert_eq!(
            error_of(&["--secret-name", "1"]),
            "3 番目の引数: 数値の引数の名前ではありません"
        );
        assert_eq!(
            error_of(&["7"]),
            "3 番目の引数: 数値の引数の名前ではありません"
        );
        assert_eq!(
            error_of(&["--iterations", "3", "--iterations", "3"]),
            "5 番目の引数: 同じ数値の引数が 2 回指定されています"
        );
        assert_eq!(error_of(&["--iterations"]), "3 番目の引数: 値がありません");
        assert_eq!(
            error_of(&["--iterations", "3", "--bias-ms"]),
            "5 番目の引数: 値がありません"
        );
    }

    #[test]
    fn fewer_than_two_arguments_show_the_usage() {
        let usage = "使い方: measure_timing_correction <カラオケ> <ボーカル> [数値の引数]...";
        for args in [&[] as &[&str], &["only-one"]] {
            let (result, text) = run_text(args);
            assert_eq!(result, Err(usage.to_string()), "{args:?}");
            assert_eq!(text, "");
        }
    }

    // ---- 合成の音 ----

    const KARAOKE_RATE: u32 = 24_000;
    const VOCAL_RATE: u32 = 16_000;

    /// 120 BPM の伴奏のモノラルの PCM。
    fn karaoke_pcm(sample_rate: u32) -> Vec<f32> {
        accompaniment(&AccompanimentSpec::new(sample_rate, 13.0, 120.0)).pcm
    }

    /// 0.5 秒おきに `count` 個の 0.25 秒の音符を並べた歌声。 拍からの遅れは 5 通りで、21 個目からは 16 分の線の上。
    fn vocal_pcm(count: usize) -> Vec<f32> {
        const OFFSETS: [f64; 5] = [0.10, 0.04, 0.16, 0.09, 0.22];
        let notes: Vec<SynthNote> = (0..count)
            .map(|index| {
                let offset = if index < 20 {
                    OFFSETS[index % 5]
                } else {
                    0.125
                };
                let start = offset + index as f64 * 0.5;
                SynthNote {
                    start,
                    end: start + 0.25,
                    cents: if index % 2 == 0 { 6000.0 } else { 6400.0 },
                }
            })
            .collect();
        note_sequence(VOCAL_RATE, count as f64 * 0.5 + 0.5, &notes)
    }

    fn write_wav(path: &Path, sample_rate: u32, samples: &[f32]) -> String {
        let written = fs::write(path, wav_f32(1, sample_rate, samples));
        assert!(written.is_ok(), "{written:?}");
        path.display().to_string()
    }

    fn entry_count(dir: &Path) -> usize {
        fs::read_dir(dir).map_or(0, Iterator::count)
    }

    #[test]
    fn bad_inputs_are_reported_by_position() {
        let dir = TempDir::new("measure-timing-errors");
        let file = |name: &str| dir.path().join(format!("secret-{name}.wav"));
        let karaoke = write_wav(&file("k"), KARAOKE_RATE, &karaoke_pcm(KARAOKE_RATE));
        let vocal = write_wav(&file("v"), VOCAL_RATE, &vocal_pcm(3));
        let silent = write_wav(&file("silent"), VOCAL_RATE, &[0.0; 64_000]);
        let slow = write_wav(&file("slow"), 7999, &[0.0; 16_000]);
        let text_file = file("text").display().to_string();
        assert!(fs::write(&text_file, b"not audio").is_ok());
        let missing = file("missing").display().to_string();
        let before = entry_count(dir.path());

        let prefixes = [
            (&missing, &vocal, "1 番目の引数: 入力を読めません"),
            (&karaoke, &missing, "2 番目の引数: 入力を読めません"),
            (&text_file, &vocal, "1 番目の引数: 入力を読めません"),
            (&karaoke, &text_file, "2 番目の引数: 入力を読めません"),
            (&slow, &vocal, "1 番目の引数: サンプルレートが"),
            (&karaoke, &slow, "2 番目の引数: サンプルレートが"),
            (&silent, &vocal, "1 番目の引数: テンポを判定できません"),
            (&karaoke, &silent, "2 番目の引数: 音符が見つかりません"),
        ];
        for (first, second, expected) in prefixes {
            let (result, text) = run_text(&[first, second]);
            let message = result.err().unwrap_or_default();
            assert!(message.starts_with(expected), "{expected}: {message}");
            assert!(!message.contains("secret"), "{message}");
            assert!(
                !message.contains(&dir.path().display().to_string()),
                "{message}"
            );
            assert_eq!(text, "", "{expected}");
        }
        assert_eq!(entry_count(dir.path()), before);
    }

    // ---- 表 ----

    const HEADER: &str = "範囲\t抜粋の数\tずらし方\t細かさ\t強さ\t補正前の外れ (ms)\t補正後の外れ (ms)\t悪化 (%)\t改善 (%)\t動かした (%)\t届かなかった (%)\t使われ方\tばらつき (ms)\t偏り (ms)\t無関係 (%)";

    /// 行の先頭の 5 欄が `key` の行の欄。
    fn row<'a>(text: &'a str, key: [&str; 5]) -> Vec<&'a str> {
        let found: Vec<Vec<&str>> = text
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .filter(|fields| fields.starts_with(&key))
            .collect();
        assert_eq!(found.len(), 1, "{key:?}: {text}");
        found.into_iter().next().unwrap_or_default()
    }

    /// 行の先頭の 5 欄。 範囲と抜粋の数の組ごとの 24 行。
    fn keys(ranges: &[(&str, &str)]) -> Vec<String> {
        let mut keys = Vec::new();
        for (range, excerpts) in ranges {
            for shift in ["0", "30", "50", "40+30"] {
                for condition in [
                    "自動\t30",
                    "自動\t50",
                    "自動\t80",
                    "16分\t30",
                    "16分\t50",
                    "16分\t80",
                ] {
                    keys.push(format!("{range}\t{excerpts}\t{shift}\t{condition}"));
                }
            }
        }
        keys
    }

    /// 表の行の先頭の 5 欄 (見出しより後ろで、抜粋を取れない行を除く)。
    fn keys_in(text: &str) -> Vec<String> {
        text.lines()
            .skip_while(|&line| line != HEADER)
            .skip(1)
            .filter(|line| line.contains('\t'))
            .map(|line| line.split('\t').take(5).collect::<Vec<_>>().join("\t"))
            .collect()
    }

    /// 補正の結果の、補正前と補正後の平均の外れ (ms)。
    fn errors(truth: &[i64], result: &Corrected) -> (f64, f64) {
        let mean =
            |frames: i64| frames as f64 / truth.len() as f64 / f64::from(VOCAL_RATE) * 1000.0;
        let pairs = || result.notes.iter().zip(truth);
        (
            mean(pairs().map(|(note, &at)| (note.before - at).abs()).sum()),
            mean(pairs().map(|(note, &at)| (note.after - at).abs()).sum()),
        )
    }

    fn mean_text(values: &[f64]) -> String {
        format!("{:.1}", values.iter().sum::<f64>() / values.len() as f64)
    }

    /// `correct` を直接呼んだ結果から、行の 6 欄目より後ろ (指標の 6 欄と推定の 4 欄) を、回の平均として書く。
    /// 16000 Hz では、20 ms は 320 フレーム、1 ms は 16 フレーム。
    fn direct_fields(truth: &[i64], results: &[Corrected]) -> Vec<String> {
        let share = |result: &Corrected, holds: &dyn Fn(&CorrectedNote, i64) -> bool| {
            let pairs = result.notes.iter().zip(truth);
            let count = pairs.filter(|&(note, &at)| holds(note, at)).count();
            count as f64 * 100.0 / truth.len() as f64
        };
        // 正解との外れが増えた量
        let grown =
            |note: &CorrectedNote, at: i64| (note.after - at).abs() - (note.before - at).abs();
        let shares = |holds: &dyn Fn(&CorrectedNote, i64) -> bool| {
            let values: Vec<f64> = results.iter().map(|result| share(result, holds)).collect();
            mean_text(&values)
        };
        let (befores, afters): (Vec<f64>, Vec<f64>) =
            results.iter().map(|result| errors(truth, result)).unzip();
        // 届かなかった割合は、動かす音符のある回だけの平均
        let unreached: Vec<f64> = results
            .iter()
            .filter_map(|result| {
                let aimed: Vec<&CorrectedNote> =
                    result.notes.iter().filter(|note| note.aim != 0).collect();
                let short = aimed
                    .iter()
                    .filter(|note| (note.aim - (note.after - note.before)).abs() >= 16)
                    .count();
                (!aimed.is_empty()).then(|| short as f64 * 100.0 / aimed.len() as f64)
            })
            .collect();
        // 推定の 4 欄は、推定できた回だけの平均
        let estimates: Vec<BeatEstimate> = results
            .iter()
            .filter_map(|result| result.estimate)
            .collect();
        assert!(!estimates.is_empty() && !unreached.is_empty());
        let average = |value: &dyn Fn(&BeatEstimate) -> f64| {
            estimates.iter().map(value).sum::<f64>() / estimates.len() as f64
        };
        let weights: Vec<String> = (0..4)
            .map(|at| format!("{:.2}", average(&|estimate| estimate.weights[at])))
            .collect();
        vec![
            mean_text(&befores),
            mean_text(&afters),
            shares(&|note, at| grown(note, at) >= 320),
            shares(&|note, at| grown(note, at) <= -320),
            shares(&|note, _| note.after != note.before),
            mean_text(&unreached),
            weights.join("/"),
            format!("{:.1}", average(&|estimate| estimate.spread) * 1000.0),
            format!("{:.1}", average(&|estimate| estimate.bias) * 1000.0),
            format!("{:.1}", average(&|estimate| estimate.unrelated) * 100.0),
        ]
    }

    fn all_notes(song: &SongData) -> Vec<Note> {
        song.phrases
            .iter()
            .flat_map(|phrase| phrase.notes().to_vec())
            .collect()
    }

    #[test]
    fn the_table_matches_the_direct_calls() {
        let dir = TempDir::new("measure-timing");
        let karaoke = write_wav(
            &dir.path().join("secret-k.wav"),
            KARAOKE_RATE,
            &karaoke_pcm(KARAOKE_RATE),
        );
        let vocal = write_wav(&dir.path().join("secret-v.wav"), VOCAL_RATE, &vocal_pcm(25));
        let bytes = (fs::read(&karaoke).ok(), fs::read(&vocal).ok());
        let before = entry_count(dir.path());

        let (result, text) = run_text(&[&karaoke, &vocal]);

        assert_eq!(result, Ok(()));
        assert!(!text.contains("secret"), "{text}");
        assert!(!text.contains(&dir.path().display().to_string()), "{text}");
        assert_eq!((fs::read(&karaoke).ok(), fs::read(&vocal).ok()), bytes);
        assert_eq!(entry_count(dir.path()), before);
        assert_eq!(run_text(&[&karaoke, &vocal]), (Ok(()), text.clone()));

        // 見出しと行
        let lines: Vec<&str> = text.lines().collect();
        let backing = some(load(1, &karaoke).ok(), "カラオケ");
        let (grid, sections) = some(karaoke_grid(&backing.mono, backing.sample_rate), "テンポ");
        assert_eq!(sections.as_slice().len(), 1);
        let head = ["BPM: 119.990", "音符: 25", "まとまり: 25", HEADER];
        assert_eq!(lines.get(..4), Some(&head[..]), "{text}");
        assert_eq!(
            keys_in(&text),
            keys(&[("全体", "1"), ("10", "4"), ("20", "1")])
        );
        let tail = ["抜粋 40: 取れない", "抜粋 80: 取れない"];
        assert_eq!(lines.get(4 + 72..), Some(&tail[..]), "{text}");
        // 抜粋のまとまりは 20 個より少ないが、推定する
        let few = row(&text, ["10", "4", "0", "自動", "50"]);
        assert!(few[12].parse::<f64>().is_ok(), "{few:?}");

        // 直接の呼び出しとの一致
        let sung = some(load(2, &vocal).ok(), "ボーカル");
        let analysis = some(analyze_base(&sung.mono, 1, sung.sample_rate).ok(), "解析");
        let song = SongData {
            sample_rate: VOCAL_RATE,
            source_len: FrameCount(sung.mono.len() as u64),
            frames: analysis.frames,
            phrases: analysis.phrases,
        };
        let truth: Vec<i64> = all_notes(&song)
            .iter()
            .map(|note| note.src.start.0 as i64)
            .collect();
        let apply = |song: &SongData, strength: f64| {
            let timing = TimingSettings {
                strength,
                resolution: BeatResolution::Sixteenth,
            };
            let result = correct(song, &grid, timing, &EstimateSettings::default());
            some(result.ok(), "補正")
        };

        let (_, after) = errors(&truth, &apply(&song, 0.8));
        assert!(after > 1.0, "{after}");
        let whole = row(&text, ["全体", "1", "0", "16分", "80"]);
        assert_eq!(whole[6], format!("{after:.1}"), "{text}");

        let whole = row(&text, ["全体", "1", "0", "16分", "30"]);
        let (_, after) = errors(&truth, &apply(&song, 0.3));
        assert_eq!(whole[6], format!("{after:.1}"), "{text}");

        // ずらした歌は、種 0〜19 の 20 回の平均
        let shifted = |spread: f64, delay: f64, seed: u64| {
            let aims = shift_aims(&song, &Shift { spread, delay }, seed);
            some(shifted_song(&song, &aims).ok(), "ずらした歌")
        };
        let (befores, afters): (Vec<f64>, Vec<f64>) = (0..20)
            .map(|seed| errors(&truth, &apply(&shifted(0.040, 0.030, seed), 0.5)))
            .unzip();
        let delayed = row(&text, ["全体", "1", "40+30", "16分", "50"]);
        assert_eq!(
            delayed[5..7],
            [mean_text(&befores), mean_text(&afters)],
            "{text}"
        );

        // 自動の 30% と 50% の行は、指標と推定の全部の欄が一致する
        for (label, strength) in [("30", 0.3), ("50", 0.5)] {
            let auto = |song: &SongData| {
                let timing = TimingSettings {
                    strength,
                    resolution: BeatResolution::Auto,
                };
                let result = correct(song, &grid, timing, &EstimateSettings::default());
                some(result.ok(), "補正")
            };
            let unshifted = [auto(&song)];
            let runs: Vec<Corrected> = (0..20)
                .map(|seed| auto(&shifted(0.040, 0.030, seed)))
                .collect();
            for (shift, results) in [("0", &unshifted[..]), ("40+30", &runs[..])] {
                let found = row(&text, ["全体", "1", shift, "自動", label]);
                assert_eq!(found[5..], direct_fields(&truth, results), "{text}");
            }
        }

        // 抜粋は、歌全体をずらした後の歌の、まとまり 10 個ずつ
        let mut values = Vec::new();
        for seed in 0..20 {
            let new = shifted(0.050, 0.0, seed);
            for start in [0, 5, 10, 15] {
                let notes = all_notes(&new)[start..start + 10].to_vec();
                let cut = SongData {
                    phrases: analysis_of(vec![notes]).phrases,
                    ..new.clone()
                };
                values.push(errors(&truth[start..start + 10], &apply(&cut, 0.8)));
            }
        }
        let (befores, afters): (Vec<f64>, Vec<f64>) = values.into_iter().unzip();
        let excerpts = row(&text, ["10", "4", "50", "16分", "80"]);
        assert_eq!(
            excerpts[5..7],
            [mean_text(&befores), mean_text(&afters)],
            "{text}"
        );
    }

    #[test]
    fn a_song_with_nine_clusters_has_no_excerpts_and_needs_the_minimum_lowered() {
        let dir = TempDir::new("measure-timing-few");
        let karaoke = write_wav(
            &dir.path().join("k.wav"),
            KARAOKE_RATE,
            &karaoke_pcm(KARAOKE_RATE),
        );
        let vocal = write_wav(&dir.path().join("v.wav"), VOCAL_RATE, &vocal_pcm(9));

        let (result, text) = run_text(&[&karaoke, &vocal, "--min-clusters", "10"]);

        assert_eq!(result, Ok(()));
        assert!(text.contains("\nまとまり: 9\n"), "{text}");
        assert_eq!(keys_in(&text), keys(&[("全体", "1")]));
        assert_eq!(
            text.lines().skip(4 + 24).collect::<Vec<_>>(),
            [
                "抜粋 10: 取れない",
                "抜粋 20: 取れない",
                "抜粋 40: 取れない",
                "抜粋 80: 取れない",
            ],
            "{text}"
        );
        let unknown = row(&text, ["全体", "1", "0", "自動", "80"]);
        assert_eq!(unknown[9..11], ["0.0", "-"], "{text}");
        assert_eq!(unknown[11..], ["推定できない"; 4], "{text}");

        let (result, text) = run_text(&[&karaoke, &vocal, "--min-clusters", "9"]);

        assert_eq!(result, Ok(()));
        let known = row(&text, ["全体", "1", "0", "自動", "80"]);
        assert!(known[12].parse::<f64>().is_ok(), "{text}");
    }
}
