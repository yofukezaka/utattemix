//! 手元の曲でタイミングの補正を聴くためのファイルを書くコマンド `listen_timing_correction` の本体 (f140)。
//! `examples/listen_timing_correction.rs` は `run` を呼ぶだけである。
//!
//! 出力は 2 つの 32-bit float の WAV である。 1 つ目は補正した歌 (入力の歌と同じレート・チャンネル数・フレーム数)、
//! 2 つ目はそれとカラオケを頭をそろえて重ねたもの (レートは歌のもの)。 音高は補正しない。 強さが 0% なら、
//! 1 つ目は入力とビット単位で同じになる。 ずらしのオプションがあるときは、まとまりごとに乱数でずらした音を
//! 製品のレンダラーで作り、それを入力の歌とみなして解析からやり直す。
//!
//! 入力のファイルは変えない。 出力のファイルの安全の規則は `safe_output` に従い、2 つの出力が同じときも書かない。
//! 出力と誤りの文に、ファイル名・パス・渡された引数の文字列を入れない。

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vox_dsp::{INPUT_BUFFER_FRAMES, StreamResampler};
use vox_model::{BeatResolution, FrameCount, Phrase, TempoSections, TimeMapParams};
use vox_render::TimeRenderParams;

use super::measure_analysis::load_interleaved;
use super::safe_output::{check_output, create_wav};
use super::shift_timing::{Analyzed, analyze, render_track};
use super::timing_correction::{
    Corrected, CorrectedNote, Shift, SongData, correct, finite, karaoke_grid, shift_aims,
    shifted_phrases,
};
use crate::analyze_job::to_mono;
use crate::{EstimateSettings, TargetStatus, TimingSettings};

/// 使い方の文。
const USAGE: &str = "使い方: listen_timing_correction <カラオケ> <ボーカル> <強さ> <細かさ> <出力 1> <出力 2> [オプション]...";

/// 細かさの引数に指定できる語。
const RESOLUTIONS: [(&str, BeatResolution); 6] = [
    ("auto", BeatResolution::Auto),
    ("4", BeatResolution::Quarter),
    ("8", BeatResolution::Eighth),
    ("8t", BeatResolution::EighthTriplet),
    ("16", BeatResolution::Sixteenth),
    ("16t", BeatResolution::SixteenthTriplet),
];

/// 1 回の変換で作る出力のフレーム数。
const RESAMPLE_CHUNK_FRAMES: usize = 4096;

/// 表の見出し。
const TABLE_HEADER: &str = "元の開始 (s)\t動いた量 (ms)";

/// インターリーブの PCM。
#[derive(Debug, Clone, PartialEq)]
struct Pcm {
    samples: Vec<f32>,
    channels: u16,
    sample_rate: u32,
}

/// コマンドの引数。
struct Arguments<'a> {
    karaoke: &'a str,
    vocal: &'a str,
    outputs: [&'a str; 2],
    /// `strength` は 0.0 以上 1.0 以下。
    timing: TimingSettings,
    mix_gain_db: Option<f64>,
    /// ずらした歌を作るときの、ずらし方。
    shift: Option<Shift>,
    seed: u64,
}

/// オプションの値。
#[derive(Default)]
struct Options {
    mix_gain_db: Option<f64>,
    shift_ms: Option<f64>,
    delay_ms: Option<f64>,
    seed: u64,
}

/// オプション 1 つ。
struct OptionArgument {
    name: &'static str,
    /// 値が受け付けられないときの文。
    requirement: &'static str,
    /// 値を読んで入れる。 受け付けられない値なら `None`。
    set: fn(&mut Options, &str) -> Option<()>,
}

const OPTION_ARGUMENTS: [OptionArgument; 4] = [
    OptionArgument {
        name: "--mix-gain-db",
        requirement: "0 以下の数を指定してください",
        set: |options, value| {
            options.mix_gain_db = Some(finite(value).filter(|&x| x <= 0.0)?);
            Some(())
        },
    },
    OptionArgument {
        name: "--shift-ms",
        requirement: "0 以上の数を指定してください",
        set: |options, value| {
            options.shift_ms = Some(finite(value).filter(|&x| x >= 0.0)?);
            Some(())
        },
    },
    OptionArgument {
        name: "--delay-ms",
        requirement: "有限の数を指定してください",
        set: |options, value| {
            options.delay_ms = Some(finite(value)?);
            Some(())
        },
    },
    OptionArgument {
        name: "--seed",
        requirement: "0 以上の整数を指定してください",
        set: |options, value| {
            options.seed = value.parse().ok()?;
            Some(())
        },
    },
];

/// 何番目の引数かを添えた誤りの文。
fn fail(position: usize, reason: impl std::fmt::Display) -> String {
    format!("{position} 番目の引数: {reason}")
}

/// 引数を読む。 ファイルは読まない。
fn parse(args: &[String]) -> Result<Arguments<'_>, String> {
    let [
        karaoke,
        vocal,
        strength,
        resolution,
        first,
        second,
        rest @ ..,
    ] = args
    else {
        return Err(USAGE.to_string());
    };
    let percent = finite(strength)
        .filter(|percent| (0.0..=100.0).contains(percent))
        .ok_or_else(|| fail(3, "0 以上 100 以下の数を指定してください"))?;
    let (_, resolution) = RESOLUTIONS
        .into_iter()
        .find(|(word, _)| word == resolution)
        .ok_or_else(|| {
            fail(
                4,
                "細かさは auto、4、8、8t、16、16t のどれかを指定してください",
            )
        })?;
    let mut options = Options::default();
    let mut seen = Vec::new();
    for (position, pair) in (7..).step_by(2).zip(rest.chunks(2)) {
        let option = OPTION_ARGUMENTS
            .iter()
            .find(|option| option.name == pair[0])
            .ok_or_else(|| fail(position, "オプションの名前ではありません"))?;
        if seen.contains(&option.name) {
            return Err(fail(position, "同じオプションが 2 回指定されています"));
        }
        seen.push(option.name);
        let value = pair
            .get(1)
            .ok_or_else(|| fail(position, "値がありません"))?;
        (option.set)(&mut options, value).ok_or_else(|| fail(position + 1, option.requirement))?;
    }
    let shifts = options.shift_ms.is_some() || options.delay_ms.is_some();
    Ok(Arguments {
        karaoke,
        vocal,
        outputs: [first, second],
        timing: TimingSettings {
            strength: percent / 100.0,
            resolution,
        },
        mix_gain_db: options.mix_gain_db,
        shift: shifts.then(|| Shift {
            spread: options.shift_ms.unwrap_or(0.0) / 1000.0,
            delay: options.delay_ms.unwrap_or(0.0) / 1000.0,
        }),
        seed: options.seed,
    })
}

/// `position` 番目の引数の入力の、実体のパス。
fn resolve_input(position: usize, path: &str) -> Result<PathBuf, String> {
    Path::new(path)
        .canonicalize()
        .map_err(|error| fail(position, format!("入力を読めません: {error}")))
}

/// 2 つの出力 (5・6 番目の引数) を確かめて、実体のパスを返す。
///
/// 前提: `inputs` は `canonicalize` 済みのパス。
fn check_outputs(
    outputs: [&str; 2],
    inputs: &[PathBuf],
    workspace_root: &Path,
) -> Result<[PathBuf; 2], String> {
    let check = |position, output: &str| {
        check_output(Path::new(output), inputs, workspace_root)
            .map_err(|refusal| fail(position, refusal))
    };
    let first = check(5, outputs[0])?;
    let second = check(6, outputs[1])?;
    // まだないファイルは実体のパスで比べられないので、大文字小文字を区別せずに比べる (Windows は区別しない)
    let folded = |path: &Path| path.to_string_lossy().to_lowercase();
    if folded(&first) == folded(&second) {
        return Err(fail(6, "出力のファイルが 5 番目の引数と同じです"));
    }
    Ok([first, second])
}

/// `position` 番目の引数の入力を読む。
fn load_pcm(position: usize, path: &Path) -> Result<Pcm, String> {
    let (samples, format) = load_interleaved(position, path)?;
    Ok(Pcm {
        samples,
        channels: format.channels,
        sample_rate: format.sample_rate,
    })
}

/// 歌 (2 番目の引数) を解析する。 音符がなければ誤り。
fn analyze_input(vocal: &Pcm) -> Result<(Analyzed, SongData), String> {
    let analyzed = analyze(&vocal.samples, vocal.channels, vocal.sample_rate)
        .map_err(|reason| fail(2, reason))?;
    if analyzed.phrases.is_empty() {
        return Err(fail(2, "音符が見つかりません"));
    }
    let song = SongData {
        sample_rate: vocal.sample_rate,
        source_len: FrameCount((vocal.samples.len() / usize::from(vocal.channels)) as u64),
        frames: analyzed.frames.clone(),
        phrases: analyzed.phrases.clone(),
    };
    Ok((analyzed, song))
}

/// `phrases` の時間マップのとおりの歌を、製品のレンダラーで作る。
fn render(vocal: &Pcm, analyzed: &Analyzed, phrases: &[Arc<Phrase>]) -> Result<Pcm, String> {
    let (samples, _) = render_track(
        &vocal.samples,
        analyzed,
        phrases,
        &TimeMapParams::default(),
        &TimeRenderParams::default(),
    )
    .map_err(|reason| fail(2, reason))?;
    Ok(Pcm {
        samples,
        channels: vocal.channels,
        sample_rate: vocal.sample_rate,
    })
}

/// `pcm` を `sample_rate` にしたサンプル。 長さは `ceil(フレーム数 × sample_rate ÷ 元のレート)` フレームで、
/// リサンプラーの遅延は捨てて頭をそろえる。 同じレートなら変えない。
///
/// 前提: 2 つのレートは解析の範囲 (8000 Hz 以上 384000 Hz 以下)。
fn resample(pcm: &Pcm, sample_rate: u32) -> Cow<'_, [f32]> {
    if pcm.sample_rate == sample_rate {
        return Cow::Borrowed(&pcm.samples);
    }
    let channels = usize::from(pcm.channels);
    let length = ((pcm.samples.len() / channels) as u64 * u64::from(sample_rate))
        .div_ceil(u64::from(pcm.sample_rate)) as usize;
    let mut resampler = StreamResampler::new(
        pcm.sample_rate,
        sample_rate,
        pcm.channels,
        INPUT_BUFFER_FRAMES,
    );
    // 入力が尽きた後は 0 を足す (リサンプラーの遅れの分の出力を作るため)
    let mut input = pcm.samples.iter();
    let mut output = vec![0.0_f32; length * channels];
    for slots in output.chunks_mut(RESAMPLE_CHUNK_FRAMES * channels) {
        resampler
            .render(
                slots.len() / channels,
                |buffer, _| {
                    for slot in buffer {
                        *slot = input.next().copied().unwrap_or(0.0);
                    }
                },
                |offset, samples| {
                    let start = offset * channels;
                    slots[start..start + samples.len()].copy_from_slice(samples);
                },
            )
            .expect("4096 フレームの出力に要る入力は、入力のバッファに収まる");
    }
    Cow::Owned(output)
}

/// 重ねた結果。
struct Mixed {
    pcm: Pcm,
    /// 掛けた音量 (dB)。
    gain_db: f64,
}

/// 歌とカラオケを、頭をそろえて足す。 レートは歌のもので、カラオケをそろえる。 チャンネル数は多い方で、
/// モノラルは全チャンネルに同じ値を置き、それ以外で足りないチャンネルは 0。 長さは長い方で、短い方の後ろは 0。
///
/// `gain_db` があれば、その音量を掛ける。 なければ、和の絶対値の最大が 1.0 を超えるときだけ、最大が 1.0 になる
/// ように全体を下げる。
fn mix(vocal: &Pcm, karaoke: &Pcm, gain_db: Option<f64>) -> Mixed {
    let resampled = resample(karaoke, vocal.sample_rate);
    let channels = vocal.channels.max(karaoke.channels);
    let width = usize::from(channels);
    let sides = [
        (&vocal.samples[..], usize::from(vocal.channels)),
        (&resampled[..], usize::from(karaoke.channels)),
    ];
    let frames = sides
        .iter()
        .map(|(samples, own)| samples.len() / own)
        .max()
        .unwrap_or(0);
    let value = |samples: &[f32], own: usize, frame: usize, channel: usize| {
        let channel = if own == 1 { 0 } else { channel };
        let found = (channel < own)
            .then(|| samples.get(frame * own + channel))
            .flatten();
        found.map_or(0.0, |&sample| f64::from(sample))
    };
    let sum: Vec<f64> = (0..frames * width)
        .map(|at| {
            sides
                .iter()
                .map(|&(samples, own)| value(samples, own, at / width, at % width))
                .sum()
        })
        .collect();
    let (gain_db, factor) = match gain_db {
        Some(db) => (db, 10.0_f64.powf(db / 20.0)),
        None => {
            let peak = sum.iter().fold(0.0, |peak, x| f64::max(peak, x.abs()));
            if peak > 1.0 {
                (-20.0 * peak.log10(), peak.recip())
            } else {
                (0.0, 1.0)
            }
        }
    };
    Mixed {
        pcm: Pcm {
            samples: sum.into_iter().map(|x| (x * factor) as f32).collect(),
            channels,
            sample_rate: vocal.sample_rate,
        },
        gain_db,
    }
}

/// 2 つの出力 (5・6 番目の引数) を順に書く。 2 つ目を書けなければ、1 つ目も残さない。
fn write_outputs(outputs: [(&Path, &Pcm); 2]) -> Result<(), String> {
    let write = |position, (path, pcm): (&Path, &Pcm)| {
        create_wav(path, pcm.channels, pcm.sample_rate, &pcm.samples)
            .map_err(|refusal| fail(position, refusal))
    };
    let [first, second] = outputs;
    write(5, first)?;
    write(6, second).inspect_err(|_| {
        let _ = fs::remove_file(first.0);
    })
}

/// 標準出力に出す文。 各行は改行で終わる。
fn summary(
    sections: &TempoSections,
    corrected: &Corrected,
    sample_rate: u32,
    gain_db: f64,
) -> String {
    let rate = f64::from(sample_rate);
    let mut lines: Vec<String> = sections
        .as_slice()
        .iter()
        .map(|section| format!("BPM: {:.3}", section.bpm))
        .collect();
    if corrected.status == TargetStatus::CannotEstimate {
        lines.push("推定: できない (音符が足りない)".to_string());
    }
    let moved: Vec<&CorrectedNote> = corrected
        .notes
        .iter()
        .filter(|note| note.after != note.before)
        .collect();
    let unreached = corrected
        .notes
        .iter()
        .filter(|note| note.misses_aim(sample_rate))
        .count();
    lines.push(format!(
        "動かした音符: {} / {}",
        moved.len(),
        corrected.notes.len()
    ));
    lines.push(format!("狙いに届かなかった音符: {unreached}"));
    // 0.0 を足して、-0.0 を 0.0 にする
    lines.push(format!("重ねた音量: {:.3} dB", gain_db + 0.0));
    lines.push(String::new());
    lines.push(TABLE_HEADER.to_string());
    lines.extend(moved.iter().map(|note| {
        format!(
            "{:.3}\t{:.1}",
            note.before as f64 / rate,
            (note.after - note.before) as f64 * 1000.0 / rate
        )
    }));
    lines.push(String::new());
    lines.join("\n")
}

/// 試聴のコマンドを実行して、標準出力に出す文を返す。 `args` はプログラム名を除いた引数
/// (`<カラオケ> <ボーカル> <強さ> <細かさ> <出力 1> <出力 2> [オプション]...`)、`workspace_root` はコマンドを
/// 実行したワークスペースのルート。
///
/// 強さは 0〜100 の数 (%)、細かさは `auto`・`4`・`8`・`8t`・`16`・`16t`。 オプションは
/// `--mix-gain-db <0 以下の数>` (2 つ目の出力の音量。 書かなければ最大値を超える分だけ下げる)、
/// `--shift-ms <0 以上の数>`・`--delay-ms <数>` (歌をずらすばらつきと全体の遅れ)、`--seed <0 以上の整数>`
/// (ずらしの乱数の種。 既定は 0)。
///
/// 引数、入力のパス、2 つの出力の安全の規則を確かめ、計算をすべて終えてから、出力 1、出力 2 の順に書く。
/// 誤りではどちらのファイルも残さない。
///
/// # Errors
///
/// 引数が足りないか受け付けられない (ファイルを読む前に調べる)、入力を読めない、音声が空、サンプルレートが解析の
/// 範囲 (8000 Hz 以上 384000 Hz 以下) の外、カラオケに有限でないサンプルがある、出力のファイルがリポジトリの
/// 作業ツリーの中・入力と同じ・すでにある・ネットワークのパス・親のフォルダがない・もう一方の出力と同じ、
/// カラオケのテンポを判定できない、ボーカルに音符がない、出力を書けないとき。 文にはファイル名・パス・引数の文字列を入れず、何番目の引数かで示す。
pub fn run(args: &[String], workspace_root: &Path) -> Result<String, String> {
    let arguments = parse(args)?;
    let inputs = [
        resolve_input(1, arguments.karaoke)?,
        resolve_input(2, arguments.vocal)?,
    ];
    let [first, second] = check_outputs(arguments.outputs, &inputs, workspace_root)?;

    let karaoke = load_pcm(1, &inputs[0])?;
    // そのまま重ねると、出力に残る (レートが違えばリサンプラーが 0 にするが、そろえて失敗させる)
    if karaoke.samples.iter().any(|sample| !sample.is_finite()) {
        return Err(fail(1, "有限でないサンプルがあります"));
    }
    let mut vocal = load_pcm(2, &inputs[1])?;
    let mono = to_mono(&karaoke.samples, karaoke.channels);
    let (grid, sections) = karaoke_grid(&mono, karaoke.sample_rate)
        .ok_or_else(|| fail(1, "テンポを判定できません"))?;
    let (mut analyzed, mut song) = analyze_input(&vocal)?;
    if let Some(shift) = &arguments.shift {
        let aims = shift_aims(&song, shift, arguments.seed);
        let phrases = shifted_phrases(&song, &aims).map_err(|reason| fail(2, reason))?;
        // ずらした音を入力の歌とみなして、解析からやり直す
        vocal = render(&vocal, &analyzed, &phrases)?;
        (analyzed, song) = analyze_input(&vocal)?;
    }
    let corrected = correct(&song, &grid, arguments.timing, &EstimateSettings::default())
        .map_err(|reason| fail(2, reason))?;
    let corrected_vocal = render(&vocal, &analyzed, &corrected.phrases)?;
    let mixed = mix(&corrected_vocal, &karaoke, arguments.mix_gain_db);
    write_outputs([(&first, &corrected_vocal), (&second, &mixed.pcm)])?;
    Ok(summary(
        &sections,
        &corrected,
        vocal.sample_rate,
        mixed.gain_db,
    ))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use vox_model::{BeatResolution, FrameCount, Seconds, TempoSection, TempoSections};
    use vox_render::TimeRenderParams;
    use vox_testkit::{
        AccompanimentSpec, SynthNote, TempDir, accompaniment, note_sequence, sine, wav_f32,
    };

    use super::super::safe_output::read_input;
    use super::super::shift_timing::{Analyzed, analyze, render_track};
    use super::super::timing_correction::{
        CorrectedNote, SongData, correct, karaoke_grid, shift_aims, shifted_phrases,
    };
    use super::*;
    use crate::{EstimateSettings, TargetStatus};

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_string()).collect()
    }

    fn pcm(channels: u16, sample_rate: u32, samples: &[f32]) -> Pcm {
        Pcm {
            samples: samples.to_vec(),
            channels,
            sample_rate,
        }
    }

    fn assert_samples(actual: &[f32], expected: &[f32]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (index, (a, b)) in actual.iter().zip(expected).enumerate() {
            assert!((a - b).abs() < 1e-6, "{index}: {actual:?} != {expected:?}");
        }
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    // ---- 引数 ----

    /// `options` を付けた引数の解析。
    fn parsed(
        strength: &str,
        resolution: &str,
        options: &[&str],
    ) -> (TimingSettings, Option<f64>, Option<(f64, f64)>, u64) {
        let mut args = strings(&["k", "v", strength, resolution, "one", "two"]);
        args.extend(strings(options));
        let found = parse(&args);
        assert!(found.is_ok(), "{args:?}: {:?}", found.err());
        let Ok(found) = found else {
            unreachable!("上で確かめた");
        };
        (
            found.timing,
            found.mix_gain_db,
            found.shift.map(|shift| (shift.spread, shift.delay)),
            found.seed,
        )
    }

    #[test]
    fn the_strength_and_the_resolution_are_read() {
        let cases = [
            ("auto", BeatResolution::Auto),
            ("4", BeatResolution::Quarter),
            ("8", BeatResolution::Eighth),
            ("8t", BeatResolution::EighthTriplet),
            ("16", BeatResolution::Sixteenth),
            ("16t", BeatResolution::SixteenthTriplet),
        ];
        for (word, resolution) in cases {
            assert_eq!(parsed("80", word, &[]).0.resolution, resolution, "{word}");
        }
        for (text, strength) in [("0", 0.0), ("50", 0.5), ("80", 0.8), ("100", 1.0)] {
            assert_eq!(parsed(text, "16", &[]).0.strength, strength, "{text}");
        }
    }

    #[test]
    fn the_options_are_read() {
        let (_, gain, shift, seed) = parsed("80", "16", &[]);
        assert_eq!((gain, shift, seed), (None, None, 0));
        assert_eq!(parsed("80", "16", &["--mix-gain-db", "0"]).1, Some(0.0));
        assert_eq!(parsed("80", "16", &["--mix-gain-db", "-6"]).1, Some(-6.0));
        // ずらしの 2 つの値は秒にする。 片方だけでも、ずらした歌を作る
        assert_eq!(
            parsed("80", "16", &["--shift-ms", "40"]).2,
            Some((0.040, 0.0))
        );
        assert_eq!(
            parsed("80", "16", &["--delay-ms", "-30"]).2,
            Some((0.0, -0.030))
        );
        assert_eq!(
            parsed("80", "16", &["--shift-ms", "0", "--delay-ms", "30"]).2,
            Some((0.0, 0.030))
        );
        assert_eq!(parsed("80", "16", &["--seed", "7"]).3, 7);
        // 種だけでは、ずらした歌を作らない
        assert_eq!(parsed("80", "16", &["--seed", "7"]).2, None);
    }

    // ---- 重ねる ----

    #[test]
    fn a_sum_that_reaches_exactly_one_is_not_lowered() {
        let vocal = pcm(1, 48_000, &[0.5, -0.25]);
        let karaoke = pcm(1, 48_000, &[0.5, 0.25]);
        let mixed = mix(&vocal, &karaoke, None);
        assert_eq!(mixed.gain_db, 0.0);
        assert_eq!(mixed.pcm, pcm(1, 48_000, &[1.0, 0.0]));
    }

    #[test]
    fn a_sum_over_one_lowers_every_sample() {
        // 和は -1.25・0.75・0.25。 最大の絶対値 1.25 を 1.0 にするので、全体が 0.8 倍になる
        let vocal = pcm(1, 48_000, &[-0.5, 0.5, 0.25]);
        let karaoke = pcm(1, 48_000, &[-0.75, 0.25, 0.0]);
        let mixed = mix(&vocal, &karaoke, None);
        assert_samples(&mixed.pcm.samples, &[-1.0, 0.6, 0.2]);
        assert!(
            (mixed.gain_db - -1.938_200).abs() < 1e-5,
            "{}",
            mixed.gain_db
        );
    }

    #[test]
    fn a_given_gain_is_applied_without_looking_at_the_peak() {
        // -6 dB は 0.501187 倍。 和は 1.25・0.25・3.0 で、下げた後の 3.0 は 1.0 を超えたまま
        let vocal = pcm(1, 48_000, &[0.5, 0.25, 1.5]);
        let karaoke = pcm(1, 48_000, &[0.75, 0.0, 1.5]);
        let mixed = mix(&vocal, &karaoke, Some(-6.0));
        assert_eq!(mixed.gain_db, -6.0);
        assert_samples(&mixed.pcm.samples, &[0.626_484, 0.125_297, 1.503_562]);
        // 0 dB なら、和が 1.0 を超えてもそのまま
        let unchanged = mix(&vocal, &karaoke, Some(0.0));
        assert_samples(&unchanged.pcm.samples, &[1.25, 0.25, 3.0]);
    }

    #[test]
    fn a_mono_side_goes_to_every_channel() {
        let mono = pcm(1, 48_000, &[0.125, 0.25]);
        let stereo = pcm(2, 48_000, &[0.5, 0.25, -0.5, -0.25]);
        let expected = pcm(2, 48_000, &[0.625, 0.375, -0.25, 0.0]);
        assert_eq!(mix(&mono, &stereo, None).pcm, expected);
        assert_eq!(mix(&stereo, &mono, None).pcm, expected);
    }

    #[test]
    fn a_missing_channel_of_a_multi_channel_side_is_silent() {
        let stereo = pcm(2, 48_000, &[0.125, 0.25]);
        let three = pcm(3, 48_000, &[0.5, 0.25, -0.5]);
        assert_eq!(
            mix(&stereo, &three, None).pcm,
            pcm(3, 48_000, &[0.625, 0.5, -0.5])
        );
    }

    #[test]
    fn the_longer_side_sets_the_length() {
        let long = pcm(1, 48_000, &[0.5, 0.25, -0.25]);
        let short = pcm(1, 48_000, &[0.125]);
        let expected = pcm(1, 48_000, &[0.625, 0.25, -0.25]);
        // 歌の方が長い (カラオケが途中で終わっても、歌の終わりまで入る)
        assert_eq!(mix(&long, &short, None).pcm, expected);
        // カラオケの方が長い
        assert_eq!(mix(&short, &long, None).pcm, expected);
    }

    /// 100 ms の無音の後に 1 kHz の正弦が始まる、24 kHz の 0.5 秒。 左右で振幅が違う。
    fn karaoke_at_24k() -> Pcm {
        let tone = sine(24_000, 1000.0, 0.5, 9600);
        let samples = std::iter::repeat_n(0.0, 2400)
            .chain(tone)
            .flat_map(|sample| [sample, sample * 0.5])
            .collect();
        Pcm {
            samples,
            channels: 2,
            sample_rate: 24_000,
        }
    }

    #[test]
    fn the_karaoke_is_resampled_to_the_rate_of_the_vocal() {
        let vocal = pcm(1, 48_000, &[0.0; 100]);
        let mixed = mix(&vocal, &karaoke_at_24k(), None).pcm;
        assert_eq!((mixed.sample_rate, mixed.channels), (48_000, 2));
        assert_eq!(mixed.samples.len(), 24_000 * 2);
        let left: Vec<f32> = mixed.samples.iter().step_by(2).copied().collect();
        let right: Vec<f32> = mixed.samples.iter().skip(1).step_by(2).copied().collect();
        // 始まりは 4800 サンプル目。 ずれは 1 ms (48 サンプル) 未満
        let onset = left.iter().position(|sample| sample.abs() > 0.05);
        assert!(onset.is_some_and(|at| at.abs_diff(4800) < 48), "{onset:?}");
        // 中ほどは、48 kHz の 1 kHz の正弦 (周期 48 サンプル) と同じ
        let tone = sine(48_000, 1000.0, 0.5, 14_400);
        for (at, expected) in (7200..).zip(&tone[2400..]) {
            assert!((left[at] - expected).abs() < 0.01, "{at}: {}", left[at]);
            assert!(
                (right[at] - expected * 0.5).abs() < 0.01,
                "{at}: {}",
                right[at]
            );
        }
    }

    // ---- 書き込み ----

    #[test]
    fn a_failed_second_output_removes_the_first() {
        let dir = TempDir::new("listen-timing-write");
        let first = dir.path().join("one.wav");
        let existing = dir.path().join("existing.wav");
        fs::write(&existing, b"existing").unwrap();
        let sound = pcm(1, 48_000, &[0.5; 8]);

        let result = write_outputs([(&first, &sound), (&existing, &sound)]);
        assert_eq!(
            result,
            Err("6 番目の引数: 出力のファイルがすでにあります".to_string())
        );
        assert!(!first.exists(), "出力 1 も残さない");
        assert_eq!(fs::read(&existing).unwrap(), b"existing");

        let missing = dir.path().join("no-such-folder").join("two.wav");
        let result = write_outputs([(&first, &sound), (&missing, &sound)]);
        let message = result.err().unwrap_or_default();
        assert!(
            message.starts_with("6 番目の引数: 出力のファイルを作れません: "),
            "{message}"
        );
        assert!(!message.contains("no-such-folder"), "{message}");
        assert!(!first.exists(), "出力 1 も残さない");
    }

    #[test]
    fn a_failed_first_output_writes_nothing() {
        let dir = TempDir::new("listen-timing-write-first");
        let existing = dir.path().join("existing.wav");
        fs::write(&existing, b"existing").unwrap();
        let second = dir.path().join("two.wav");
        let sound = pcm(1, 48_000, &[0.5; 8]);
        assert_eq!(
            write_outputs([(&existing, &sound), (&second, &sound)]),
            Err("5 番目の引数: 出力のファイルがすでにあります".to_string())
        );
        assert!(!second.exists());
        assert_eq!(fs::read(&existing).unwrap(), b"existing");
    }

    #[test]
    fn both_outputs_are_written() {
        let dir = TempDir::new("listen-timing-write-both");
        let (first, second) = (dir.path().join("one.wav"), dir.path().join("two.wav"));
        let mono = pcm(1, 48_000, &[0.5; 8]);
        let stereo = pcm(2, 16_000, &[0.25; 8]);
        assert_eq!(write_outputs([(&first, &mono), (&second, &stereo)]), Ok(()));
        assert_eq!(fs::read(&first).ok(), Some(wav_f32(1, 48_000, &[0.5; 8])));
        assert_eq!(fs::read(&second).ok(), Some(wav_f32(2, 16_000, &[0.25; 8])));
    }

    // ---- 標準出力の文 ----

    /// (狙い, 補正前, 補正後) の組の補正の結果。
    fn corrected(status: TargetStatus, notes: &[(i64, i64, i64)]) -> Corrected {
        Corrected {
            status,
            estimate: None,
            notes: notes
                .iter()
                .map(|&(aim, before, after)| CorrectedNote { aim, before, after })
                .collect(),
            phrases: Vec::new(),
        }
    }

    fn sections(bpms: &[f64]) -> TempoSections {
        let sections = bpms
            .iter()
            .zip(0..)
            .map(|(&bpm, index)| TempoSection {
                start: (index > 0).then(|| Seconds(f64::from(index) * 10.0)),
                bpm,
                bar_start: Seconds(f64::from(index) * 10.0),
                on_detected_beats: false,
            })
            .collect();
        let found = TempoSections::new(sections);
        assert!(found.is_some(), "区切り");
        found.unwrap_or_else(|| unreachable!("上で確かめた"))
    }

    #[test]
    fn the_summary_counts_and_lists_the_moved_notes() {
        // 1 フレームが 1 ms。 2 つ目は狙いに 1 ms 届かず、3 つ目は動かず届かない。 4 つ目は狙いがない
        let result = corrected(
            TargetStatus::Found,
            &[
                (-40, 1040, 1000),
                (30, 2000, 2029),
                (20, 3000, 3000),
                (0, 4000, 4000),
            ],
        );
        assert_eq!(
            summary(&sections(&[120.0, 90.5]), &result, 1000, -1.9382),
            "BPM: 120.000\n\
             BPM: 90.500\n\
             動かした音符: 2 / 4\n\
             狙いに届かなかった音符: 2\n\
             重ねた音量: -1.938 dB\n\
             \n\
             元の開始 (s)\t動いた量 (ms)\n\
             1.040\t-40.0\n\
             2.000\t29.0\n"
        );
    }

    #[test]
    fn the_summary_says_when_the_beat_cannot_be_estimated() {
        let result = corrected(TargetStatus::CannotEstimate, &[(0, 1040, 1040)]);
        assert_eq!(
            summary(&sections(&[120.0]), &result, 1000, -0.0),
            "BPM: 120.000\n\
             推定: できない (音符が足りない)\n\
             動かした音符: 0 / 1\n\
             狙いに届かなかった音符: 0\n\
             重ねた音量: 0.000 dB\n\
             \n\
             元の開始 (s)\t動いた量 (ms)\n"
        );
    }

    // ---- 合成の音: 直接の結果との照合 ----

    const RATE: u32 = 16_000;

    /// 0.5 秒おきの 0.25 秒の音符。 16 分の線 (125 ms ごと) から 50 ms 外れる。
    fn vocal_signal() -> Vec<f32> {
        let notes: Vec<SynthNote> = (0..8)
            .map(|index| {
                let offset = if index % 2 == 0 { 0.175 } else { 0.075 };
                let start = offset + f64::from(index) * 0.5;
                SynthNote {
                    start,
                    end: start + 0.25,
                    cents: if index % 2 == 0 { 6000.0 } else { 6400.0 },
                }
            })
            .collect();
        note_sequence(RATE, 4.5, &notes)
    }

    fn karaoke_signal() -> Vec<f32> {
        accompaniment(&AccompanimentSpec::new(RATE, 13.0, 120.0)).pcm
    }

    fn write_wav(path: &Path, samples: &[f32]) -> String {
        let written = fs::write(path, wav_f32(1, RATE, samples));
        assert!(written.is_ok(), "{written:?}");
        path.display().to_string()
    }

    fn analyzed(samples: &[f32]) -> Analyzed {
        let found = analyze(samples, 1, RATE);
        assert!(found.is_ok(), "{:?}", found.as_ref().err());
        found.unwrap_or_else(|_| unreachable!("上で確かめた"))
    }

    fn song(samples: &[f32], analyzed: &Analyzed) -> SongData {
        SongData {
            sample_rate: RATE,
            source_len: FrameCount(samples.len() as u64),
            frames: analyzed.frames.clone(),
            phrases: analyzed.phrases.clone(),
        }
    }

    fn rendered(
        samples: &[f32],
        analyzed: &Analyzed,
        phrases: &[std::sync::Arc<vox_model::Phrase>],
    ) -> Vec<f32> {
        let found = render_track(
            samples,
            analyzed,
            phrases,
            &vox_model::TimeMapParams::default(),
            &TimeRenderParams::default(),
        );
        assert!(found.is_ok(), "{:?}", found.as_ref().err());
        found.map(|(output, _)| output).unwrap_or_default()
    }

    /// f136・f137・f139 の部品を直接つないだ、強さ 80%・16 分の出力 1。
    fn direct(vocal: &[f32], karaoke: &[f32]) -> Vec<f32> {
        let analyzed = analyzed(vocal);
        let grid = karaoke_grid(karaoke, RATE);
        assert!(grid.is_some(), "テンポ");
        let (grid, _) = grid.unwrap_or_else(|| unreachable!("上で確かめた"));
        let timing = TimingSettings {
            strength: 0.8,
            resolution: BeatResolution::Sixteenth,
        };
        let corrected = correct(
            &song(vocal, &analyzed),
            &grid,
            timing,
            &EstimateSettings::default(),
        );
        assert!(corrected.is_ok(), "{:?}", corrected.as_ref().err());
        let phrases = corrected.map(|found| found.phrases).unwrap_or_default();
        rendered(vocal, &analyzed, &phrases)
    }

    /// `run` を実行して、出力 1 のサンプルを返す。
    fn first_output(dir: &Path, name: &str, inputs: [&str; 2], options: &[&str]) -> Vec<f32> {
        let root: PathBuf = dir.join("repo");
        fs::create_dir_all(root.join(".git")).unwrap();
        let one = dir.join(format!("{name}-1.wav"));
        let two = dir.join(format!("{name}-2.wav"));
        let mut args = strings(&[inputs[0], inputs[1], "80", "16"]);
        args.push(one.display().to_string());
        args.push(two.display().to_string());
        args.extend(strings(options));
        let result = run(&args, &root);
        assert!(result.is_ok(), "{result:?}");
        read_input(&one)
            .map(|(samples, _)| samples)
            .unwrap_or_default()
    }

    #[test]
    fn the_first_output_is_the_direct_correction_rendered() {
        let dir = TempDir::new("listen-timing-direct");
        let (karaoke, vocal) = (karaoke_signal(), vocal_signal());
        let karaoke_path = write_wav(&dir.path().join("k.wav"), &karaoke);
        let vocal_path = write_wav(&dir.path().join("v.wav"), &vocal);
        let inputs = [karaoke_path.as_str(), vocal_path.as_str()];

        let output = first_output(dir.path(), "plain", inputs, &[]);
        let expected = direct(&vocal, &karaoke);
        assert_eq!(bits(&output), bits(&expected));
        assert_ne!(bits(&output), bits(&vocal), "補正が当たっている");

        // ずらした歌: ずらした音を製品のレンダラーで作り、解析からやり直して補正する
        let options = ["--shift-ms", "40", "--delay-ms", "30", "--seed", "5"];
        let output = first_output(dir.path(), "shifted", inputs, &options);
        let original = analyzed(&vocal);
        let shift = Shift {
            spread: 0.040,
            delay: 0.030,
        };
        let aims = shift_aims(&song(&vocal, &original), &shift, 5);
        let moved = shifted_phrases(&song(&vocal, &original), &aims).unwrap_or_default();
        let shifted = rendered(&vocal, &original, &moved);
        assert_ne!(bits(&shifted), bits(&vocal), "ずれている");
        assert_eq!(bits(&output), bits(&direct(&shifted, &karaoke)));
    }
}
