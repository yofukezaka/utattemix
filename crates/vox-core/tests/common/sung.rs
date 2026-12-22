//! 時間を変えるレンダリングの品質テストが使う、合成した歌声。
//!
//! 母音 (`formant_voice`)・無声子音 (雑音)・静かな間・無音を並べて作る。 解析は `vox_core::dev::shift_vocal::prepare`
//! と同じ手順 (`analyze_vocal` → `estimate_pitch_marks` → `merge_analysis`) で通すので、フレーズ・音符・ピッチマークは
//! 製品と同じ解析が決める。 音声ファイルはリポジトリに足さず、テストの中で合成する (docs/test-audio.md)。

use std::f64::consts::PI;
use std::ops::Range;
use std::sync::Arc;

use vox_core::dev::shift_vocal::prepare;
use vox_model::{AnalysisFrames, FrameCount, Phrase, PitchMarks};
use vox_render::SourceSamples;
use vox_testkit::{formant_voice, noise};

use super::quality::{cents_of, hz_of};

/// 母音の始まりと終わりの上げ下げの長さ (30 ms)。 5 ms (1 周期) では、周期単位で切り出す PSOLA が上げ下げの形を表せず、
/// 実際の歌声の終わりより不自然に急になる。
pub const FADE_MS: u32 = 30;
/// 無声子音の雑音の振幅。
const CONSONANT_AMPLITUDE: f64 = 0.05;
/// 静かな間の雑音の振幅 (−60 dBFS)。
const QUIET_AMPLITUDE: f64 = 0.001;
/// 続けて並べた母音の境目で、音高が移る長さ (20 ms)。
const GLIDE_MS: u32 = 20;
/// 母音の最大の絶対値 (`formant_voice` と同じ)。
const VOWEL_PEAK: f64 = 0.3;

/// 歌声の部品。 長さはミリ秒。
#[derive(Debug, Clone, Copy)]
pub enum SungPart {
    /// 完全な無音。
    Silence(u32),
    /// 無声子音 (雑音)。
    Consonant(u32),
    /// 一定の音高 `hz` の母音。
    Vowel { ms: u32, hz: f64 },
    /// 静かな間 (−60 dBFS の雑音)。
    QuietGap(u32),
}

/// 合成した歌声。 ステレオの右は、母音の各倍音の位相を 90 度ずらして振幅を 1/k にした信号 (左と違う波形)。
pub struct SungVoice {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// 部品ごとのサンプルの範囲。
    pub parts: Vec<Range<usize>>,
}

impl SungVoice {
    pub fn len(&self) -> usize {
        self.left.len()
    }

    /// 左右を交互に並べたステレオ。
    pub fn stereo(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .flat_map(|(&left, &right)| [left, right])
            .collect()
    }
}

fn frames_of(ms: u32, rate: u32) -> usize {
    (u64::from(ms) * u64::from(rate) / 1000) as usize
}

fn fade(length: usize, rate: u32) -> impl Fn(usize) -> f64 {
    let ramp = frames_of(FADE_MS, rate) as f64;
    move |index| (index.min(length - index) as f64 / ramp).min(1.0)
}

/// 左と同じ音高の列 `cents` (サンプル → セント) の母音を、各倍音の位相を 90 度ずらして振幅を 1/k にした信号
/// (最大の絶対値は `VOWEL_PEAK`)。
fn quadrature_vowel(length: usize, cents: &dyn Fn(usize) -> f64, rate: u32) -> Vec<f32> {
    let limit = 0.9 * f64::from(rate) / 2.0;
    let envelope = fade(length, rate);
    let mut phase = 0.0_f64;
    let mut raw = vec![0.0_f64; length];
    for (index, slot) in raw.iter_mut().enumerate() {
        let hz = hz_of(cents(index));
        let mut sum = 0.0;
        let mut k = 1.0_f64;
        while k * hz <= limit {
            sum += (k * phase + PI / 2.0).sin() / k;
            k += 1.0;
        }
        *slot = sum * envelope(index);
        phase += 2.0 * PI * hz / f64::from(rate);
    }
    let largest = raw.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    raw.iter()
        .map(|x| {
            if largest > 0.0 {
                (x * VOWEL_PEAK / largest) as f32
            } else {
                0.0
            }
        })
        .collect()
}

/// 続けて並べた母音 (`(長さ, 音高 Hz)` の列) の、各サンプルの音高 (セント)。 母音の境目は、前後 `GLIDE_MS / 2` で
/// 音高を直線で移す (実際の歌声のように、音高が段差なく続く)。 位相は途切れない。
fn run_pitch(parts: &[(usize, f64)], rate: u32) -> impl Fn(usize) -> f64 + use<> {
    let half = (frames_of(GLIDE_MS, rate) / 2) as f64;
    let mut starts = Vec::new();
    let mut at = 0_usize;
    for &(length, hz) in parts {
        starts.push((at, cents_of(hz)));
        at += length;
    }
    move |index| {
        let position = index as f64;
        let mut cents = starts[0].1;
        for pair in starts.windows(2) {
            let boundary = pair[1].0 as f64;
            let fraction = ((position - (boundary - half)) / (2.0 * half)).clamp(0.0, 1.0);
            cents = pair[0].1 + (pair[1].1 - pair[0].1) * fraction;
            if position < boundary + half {
                return cents;
            }
        }
        cents
    }
}

/// 部品を並べた歌声を作る。 続けて並べた `Vowel` は 1 つの息で歌う (位相も振幅の上げ下げも途切れない。 境目の
/// 音高は `GLIDE_MS` かけて直線で移る)。
pub fn sung_voice(spec: &[SungPart], rate: u32) -> SungVoice {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut parts = Vec::new();
    let mut index = 0;
    while index < spec.len() {
        let seed = index as u64 * 2;
        let mut count = 1;
        let ranges_start = left.len();
        match spec[index] {
            SungPart::Silence(ms) => {
                let length = frames_of(ms, rate);
                left.extend(vec![0.0_f32; length]);
                right.extend(vec![0.0_f32; length]);
            }
            SungPart::Consonant(ms) => {
                let length = frames_of(ms, rate);
                left.extend(noise(seed + 1, CONSONANT_AMPLITUDE, length));
                right.extend(noise(seed + 2, CONSONANT_AMPLITUDE, length));
            }
            SungPart::QuietGap(ms) => {
                let length = frames_of(ms, rate);
                left.extend(noise(seed + 1, QUIET_AMPLITUDE, length));
                right.extend(noise(seed + 2, QUIET_AMPLITUDE, length));
            }
            SungPart::Vowel { .. } => {
                let run: Vec<(usize, f64)> = spec[index..]
                    .iter()
                    .map_while(|part| match *part {
                        SungPart::Vowel { ms, hz } => Some((frames_of(ms, rate), hz)),
                        _ => None,
                    })
                    .collect();
                count = run.len();
                let length: usize = run.iter().map(|(length, _)| length).sum();
                let cents = run_pitch(&run, rate);
                let voice = formant_voice(rate, length, &cents, fade(length, rate));
                left.extend(voice.samples);
                right.extend(quadrature_vowel(length, &cents, rate));
                // 母音ごとの範囲
                let mut at = ranges_start;
                for (part_length, _) in &run {
                    parts.push(at..at + part_length);
                    at += part_length;
                }
            }
        }
        if !matches!(spec[index], SungPart::Vowel { .. }) {
            parts.push(ranges_start..left.len());
        }
        index += count;
    }
    SungVoice {
        sample_rate: rate,
        left,
        right,
        parts,
    }
}

/// 解析を通した結果。
pub struct Analyzed {
    pub frames: AnalysisFrames,
    pub pitch_marks: PitchMarks,
    /// 解析が見つけたフレーズ (中心音高の手で直した値は、解析値と同じ)。
    pub phrases: Vec<Arc<Phrase>>,
}

/// 左のチャンネルを解析する。 ステレオでも、ピッチマークと解析のフレームの値は左から求めた共通のもの。
pub fn analyze(left: &[f32], rate: u32) -> Analyzed {
    let prepared = prepare(left, 1, rate, 0).expect("合成した歌声は解析できる");
    Analyzed {
        frames: prepared.frames,
        pitch_marks: prepared.pitch_marks,
        phrases: prepared.phrases,
    }
}

/// インターリーブの PCM を持つ `SourceSamples`。
pub struct MemorySource {
    pub samples: Vec<f32>,
    pub channels: u16,
    pub sample_rate: u32,
}

// SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す。
// `frames()` は `len / channels` で、テストが渡す `samples` は `SungVoice` の左 (1 チャンネル) か、左右を 1 フレームずつ
// 交互に並べたもの (2 チャンネル) なので割り切れ、長さは `frames() × channels()` になる。
unsafe impl SourceSamples for MemorySource {
    fn interleaved(&self) -> &[f32] {
        &self.samples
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
