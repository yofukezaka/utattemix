//! 合成の伴奏。 決まったテンポ・拍子・和音の進行の打楽器と和音を作り、正しい拍と小節の頭の時刻も返す。
//!
//! 音を鳴らす時刻と返す時刻は、`arrange_beats` が作る同じ拍の列から取る。 時刻を変える指定は、減速
//! (拍を並べる段階)、位相の飛び、揺れの順にかける。 音はすべて減衰する正弦の和で作り (雑音を除く)、
//! ナイキスト周波数以上の成分は入れない。 音は時刻 `t` のサンプル `round(t × sample_rate)` から始まる。

use crate::noise;
use std::f64::consts::PI;

/// 打楽器の 1 つの音。 `partials` (Hz) の正弦をすべて同じ振幅で足し、時定数 `time_constant` 秒で減衰させる。
struct Drum {
    partials: &'static [f64],
    amplitude: f64,
    time_constant: f64,
}

// 振幅は、重なりが最も大きい 1 拍目 (キック 0.48 + ハイハット 0.14 + 和音 0.083) でも 0.71 で、
// 0.9 を超えない (雑音を除く。 和音が `AccompanimentSpec::new` の値のとき)。 和音の指定を大きくした
// ときの目安は `AccompanimentSpec::chord_gain`。
const KICK: Drum = Drum {
    partials: &[60.0, 120.0],
    amplitude: 0.16,
    time_constant: 0.060,
};
const SNARE: Drum = Drum {
    partials: &[180.0, 330.0, 1200.0, 2100.0, 3300.0],
    amplitude: 0.06,
    time_constant: 0.050,
};
const HI_HAT: Drum = Drum {
    partials: &[3100.0, 3700.0, 4300.0, 5200.0],
    amplitude: 0.035,
    time_constant: 0.015,
};
/// 1 拍目のキックの、ほかのキックに対する振幅の比。
const DOWNBEAT_GAIN: f64 = 1.5;
/// 打楽器の音を打ち切る振幅の比 (始まりに対して)。
const DRUM_FLOOR: f64 = 1e-5;
/// `chord_gain` が 1 のときの、和音の基音の振幅の合計 (構成音で等分する)。 k 倍音はその 1/k。
const CHORD_AMPLITUDE: f64 = 0.045;
/// 和音の始まりと終わりのフェードの長さ (秒)。
const CHORD_FADE_SECONDS: f64 = 0.005;
/// 「その時刻以降」の比較で、浮動小数の誤差とみなす差 (秒)。
const TIME_TOLERANCE: f64 = 1e-9;

/// 途中の時刻 `at` (秒) から後のテンポ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoSpan {
    pub at: f64,
    pub bpm: f64,
}

/// ハイハットの刻み。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HatDivision {
    /// 拍の位置だけ (4 分音符)。
    Quarters,
    /// 拍の位置と、拍の真ん中 (8 分音符)。
    Eighths,
}

/// `accompaniment` の指定。
#[derive(Debug, Clone, PartialEq)]
pub struct AccompanimentSpec {
    pub sample_rate: u32,
    pub seconds: f64,
    /// 最初の要素の `at` は使わない (曲の始まりから)。 2 つ目以降の `at` は、その時刻以降で最初の小節の頭から効く。
    /// 弱起の拍は最初のテンポで並べ、変化は `first_bar` 以降で効く。
    pub tempo: Vec<TempoSpan>,
    /// 最初の小節の頭の時刻 (秒)。 `lead_in` が偽なら、それより前は無音。
    pub first_bar: f64,
    /// 真なら、最初の小節の頭より前にも、0 秒まで逆向きに拍を並べる (弱起)。
    pub lead_in: bool,
    pub beats_per_bar: usize,
    /// 小節ごとに順に繰り返す和音 (MIDI ノート番号の列)。 空なら和音を鳴らさない。
    pub chords: Vec<Vec<f64>>,
    /// 和音の倍音の数 (基音を含む。 1 以上)。 k 倍音の振幅は基音の 1/k。
    pub chord_harmonics: u32,
    /// 和音の振幅の倍率。 倍音が 3 以下なら、打楽器があれば 3.0 以下、なければ 6.0 以下を目安とする
    /// (雑音を除く最大の絶対値が 0.9 を超えない)。 倍音を増やすと和音の振幅の合計も増える。
    pub chord_gain: f64,
    pub drums: bool,
    pub hats: HatDivision,
    /// 打楽器を鳴らさない範囲 (秒)。
    pub drumless: Option<(f64, f64)>,
    /// 拍の揺れ。 振れ幅 (最大と最小の差。 秒) と周期 (秒) の正弦。
    pub sway: Option<(f64, f64)>,
    /// 打楽器の音を抜く割合 (0 以上 1 以下) と種。
    pub dropout: Option<(f64, u64)>,
    /// 雑音の振幅と種。 和音が `new` の値 (倍音 3、倍率 1.0) なら、雑音を除く最大の絶対値が 0.71 以下なので、
    /// 振幅 0.19 以下の雑音を足しても 0.9 を超えない。 和音の指定を大きくするときは、その分だけ小さくする。
    pub noise: Option<(f64, u64)>,
    /// (始まりの時刻, 曲の終わりでの速さの倍率)。 始まりから終わりまで直線で変える。
    /// 弱起の拍は最初のテンポで並べ、変化は `first_bar` 以降で効く。
    pub slowdown: Option<(f64, f64)>,
    /// 音を 0 にする範囲 (秒)。 拍は裏で進み続ける。
    pub mute: Option<(f64, f64)>,
    /// (時刻, ずらす秒)。 その時刻以降で最初の小節の頭から、後ろの拍をすべてずらす。 ずらす秒の大きさは、
    /// 飛ぶ所の拍の間隔より小さくする。
    pub phase_jump: Option<(f64, f64)>,
}

impl AccompanimentSpec {
    /// 打楽器と C・G・Am・F の和音を持つ、4 拍子の一定のテンポの指定。 曲の始まりが最初の小節の頭。
    pub fn new(sample_rate: u32, seconds: f64, bpm: f64) -> Self {
        Self {
            sample_rate,
            seconds,
            tempo: vec![TempoSpan { at: 0.0, bpm }],
            first_bar: 0.0,
            lead_in: false,
            beats_per_bar: 4,
            chords: vec![
                vec![60.0, 64.0, 67.0],
                vec![55.0, 59.0, 62.0],
                vec![57.0, 60.0, 64.0],
                vec![53.0, 57.0, 60.0],
            ],
            chord_harmonics: 3,
            chord_gain: 1.0,
            drums: true,
            hats: HatDivision::Eighths,
            drumless: None,
            sway: None,
            dropout: None,
            noise: None,
            slowdown: None,
            mute: None,
            phase_jump: None,
        }
    }
}

/// `accompaniment` の結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Accompaniment {
    /// モノラルのサンプル。
    pub pcm: Vec<f32>,
    /// 曲の中の拍の時刻 (秒)。
    pub beats: Vec<f64>,
    /// 曲の中の小節の頭の時刻 (秒)。
    pub bars: Vec<f64>,
}

/// 1 つの拍。 `bar` は最初の小節を 0 とする小節の番号 (弱起は負)、`position` は小節の中の 0 始まりの位置。
struct Beat {
    time: f64,
    bar: i64,
    position: usize,
}

fn frame_of(time: f64, sample_rate: u32) -> i64 {
    (time * f64::from(sample_rate)).round() as i64
}

/// 減速の指定による、時刻 `time` での速さの倍率。
fn speed_at(spec: &AccompanimentSpec, time: f64) -> f64 {
    match spec.slowdown {
        Some((start, end_speed)) if time > start => {
            let progress = ((time - start) / (spec.seconds - start)).clamp(0.0, 1.0);
            1.0 + (end_speed - 1.0) * progress
        }
        _ => 1.0,
    }
}

/// 拍の列。 時刻を変える指定をすべてかけた後の時刻を持つ。
///
/// 曲の外にずれうる拍も並べ、最後は曲より後ろの小節の頭で終わる (曲の中の小節には、次の小節の頭がある)。
fn arrange_beats(spec: &AccompanimentSpec) -> Vec<Beat> {
    // 飛びと揺れで前へ動く分より広く、曲の外まで並べる。
    let margin = 1.0
        + spec.phase_jump.map_or(0.0, |(_, shift)| shift.abs())
        + spec.sway.map_or(0.0, |(range, _)| range.abs());
    let per_bar = spec.beats_per_bar as i64;
    let mut bpm = spec.tempo[0].bpm;
    let mut beats = Vec::new();
    if spec.lead_in {
        let count = ((spec.first_bar + margin) * bpm / 60.0).floor() as i64;
        beats.extend((1..=count).rev().map(|k| Beat {
            time: spec.first_bar - k as f64 * 60.0 / bpm,
            bar: (-k).div_euclid(per_bar),
            position: (-k).rem_euclid(per_bar) as usize,
        }));
    }

    let mut changes = spec.tempo[1..].iter().peekable();
    // 一定の速さの間は `anchor` からの拍の数で時刻を求め、足し算の誤差をためない。
    let (mut anchor, mut steps, mut time) = (spec.first_bar, 0_u32, spec.first_bar);
    for index in 0_i64.. {
        let position = index.rem_euclid(per_bar) as usize;
        if position == 0 {
            while let Some(span) = changes.next_if(|span| span.at <= time + TIME_TOLERANCE) {
                assert!(span.bpm > 0.0, "bpm は正にしてください");
                (bpm, anchor, steps) = (span.bpm, time, 0);
            }
        }
        beats.push(Beat {
            time,
            bar: index.div_euclid(per_bar),
            position,
        });
        if position == 0 && time >= spec.seconds + margin {
            break;
        }
        let speed = speed_at(spec, time);
        if speed == 1.0 {
            steps += 1;
            time = anchor + f64::from(steps) * 60.0 / bpm;
        } else {
            time += 60.0 / (bpm * speed);
            (anchor, steps) = (time, 0);
        }
    }

    if let Some((at, shift)) = spec.phase_jump
        && let Some(from) = beats
            .iter()
            .position(|beat| beat.position == 0 && beat.time >= at - TIME_TOLERANCE)
    {
        // 飛ぶ所の拍の間隔 (直前の拍との差。 最初の拍から飛ぶときは、次の拍との差)
        let interval = beats[from.saturating_sub(1)..]
            .windows(2)
            .next()
            .map(|pair| pair[1].time - pair[0].time);
        assert!(
            interval.is_none_or(|interval| shift.abs() < interval),
            "phase_jump のずらす秒は、拍の間隔より小さくしてください"
        );
        for beat in &mut beats[from..] {
            beat.time += shift;
        }
    }
    if let Some((range, period)) = spec.sway {
        for beat in &mut beats {
            beat.time += range / 2.0 * (2.0 * PI * beat.time / period).sin();
        }
    }
    assert!(
        beats.windows(2).all(|pair| pair[0].time < pair[1].time),
        "拍の時刻が昇順になる指定にしてください"
    );
    beats
}

/// 減衰する正弦 `amplitude · decay^n · cos(2π · frequency · n / sample_rate)` の列。
/// 複素数の回転の漸化式で作る。
fn oscillate(
    sample_rate: u32,
    frequency: f64,
    amplitude: f64,
    decay: f64,
) -> impl Iterator<Item = f64> {
    let (sin, cos) = (2.0 * PI * frequency / f64::from(sample_rate)).sin_cos();
    let (step_re, step_im) = (cos * decay, sin * decay);
    let (mut re, mut im) = (amplitude, 0.0);
    std::iter::repeat_with(move || {
        let value = re;
        (re, im) = (re * step_re - im * step_im, re * step_im + im * step_re);
        value
    })
}

/// 打楽器を足す。 拍の位置が偶数ならキック、奇数ならスネア。 ハイハットは `hats` の刻み。
fn add_drums(mix: &mut [f64], spec: &AccompanimentSpec, beats: &[Beat]) {
    let mut hits: Vec<(f64, &Drum, f64)> = Vec::new();
    for (i, beat) in beats.iter().enumerate() {
        match beat.position {
            0 => hits.push((beat.time, &KICK, DOWNBEAT_GAIN)),
            p if p % 2 == 0 => hits.push((beat.time, &KICK, 1.0)),
            _ => hits.push((beat.time, &SNARE, 1.0)),
        }
        hits.push((beat.time, &HI_HAT, 1.0));
        if spec.hats == HatDivision::Eighths
            && let Some(next) = beats.get(i + 1)
        {
            hits.push(((beat.time + next.time) / 2.0, &HI_HAT, 1.0));
        }
    }

    // 抜く音を決める乱数は、鳴らさない音にも 1 つずつ割り当てる (`drumless` で抜け方が変わらない)。
    let (rate, draws) = match spec.dropout {
        Some((rate, seed)) => (rate, noise(seed, 1.0, hits.len())),
        None => (0.0, Vec::new()),
    };
    let nyquist = f64::from(spec.sample_rate) / 2.0;
    for (n, (time, drum, gain)) in hits.into_iter().enumerate() {
        let dropped = draws
            .get(n)
            .is_some_and(|x| (f64::from(*x) + 1.0) / 2.0 < rate);
        let silent = spec
            .drumless
            .is_some_and(|(from, to)| (from..to).contains(&time));
        let Ok(start) = usize::try_from(frame_of(time, spec.sample_rate)) else {
            continue;
        };
        if dropped || silent || start >= mix.len() {
            continue;
        }
        let samples = drum.time_constant * f64::from(spec.sample_rate);
        let decay = (-1.0 / samples).exp();
        let length = (-DRUM_FLOOR.ln() * samples).ceil() as usize;
        for frequency in drum.partials.iter().filter(|f| **f < nyquist) {
            let wave = oscillate(spec.sample_rate, *frequency, drum.amplitude * gain, decay);
            for (slot, value) in mix[start..].iter_mut().take(length).zip(wave) {
                *slot += value;
            }
        }
    }
}

/// 和音を足す。 小節の最初の拍から、次の小節の頭まで鳴らす。
fn add_chords(mix: &mut [f64], spec: &AccompanimentSpec, beats: &[Beat]) {
    if spec.chords.is_empty() {
        return;
    }
    let nyquist = f64::from(spec.sample_rate) / 2.0;
    let fade = CHORD_FADE_SECONDS * f64::from(spec.sample_rate);
    let bars: Vec<&[Beat]> = beats.chunk_by(|a, b| a.bar == b.bar).collect();
    for pair in bars.windows(2) {
        let (bar, next) = (pair[0], pair[1]);
        // 0 秒より前から始まる小節 (弱起) は、0 秒以降の最初の拍から鳴らす。
        let Some(start) = bar
            .iter()
            .find_map(|beat| usize::try_from(frame_of(beat.time, spec.sample_rate)).ok())
        else {
            continue;
        };
        let end = usize::try_from(frame_of(next[0].time, spec.sample_rate)).unwrap_or(0);
        if start >= mix.len() || end <= start {
            continue;
        }
        let length = end - start;
        let chord = &spec.chords[bar[0].bar.rem_euclid(spec.chords.len() as i64) as usize];
        for note in chord {
            let fundamental = 440.0 * 2f64.powf((note - 69.0) / 12.0);
            for k in 1..=spec.chord_harmonics {
                let frequency = f64::from(k) * fundamental;
                if frequency >= nyquist {
                    break;
                }
                let amplitude =
                    CHORD_AMPLITUDE * spec.chord_gain / chord.len() as f64 / f64::from(k);
                let wave = oscillate(spec.sample_rate, frequency, amplitude, 1.0);
                for (offset, (slot, value)) in
                    mix[start..].iter_mut().take(length).zip(wave).enumerate()
                {
                    let edge = offset.min(length - 1 - offset) as f64;
                    *slot += value * (edge / fade).min(1.0);
                }
            }
        }
    }
}

/// 打楽器と和音からなる伴奏。
///
/// 返す `beats` と `bars` は、始まりのサンプルが `pcm` の中にある拍の時刻で、抜けや無音の指定では
/// 変わらない。 曲ごとの正規化はしない。 `pcm` の最大の絶対値は、和音の倍音が 3 以下で倍率が
/// `chord_gain` の目安の範囲なら、雑音を除いて 0.9 以下。
///
/// # Panics
///
/// `tempo` が空、`beats_per_bar` が 0、`chord_harmonics` が 0、BPM が正でない、減速の倍率が正でないとき。
/// `phase_jump` のずれが拍の間隔以上のとき、揺れなどで拍の時刻が昇順でなくなるとき。
pub fn accompaniment(spec: &AccompanimentSpec) -> Accompaniment {
    assert!(
        spec.beats_per_bar > 0,
        "beats_per_bar は 1 以上にしてください"
    );
    assert!(
        spec.chord_harmonics > 0,
        "chord_harmonics は 1 以上にしてください"
    );
    assert!(spec.tempo[0].bpm > 0.0, "bpm は正にしてください");
    assert!(
        spec.slowdown.is_none_or(|(_, speed)| speed > 0.0),
        "減速の倍率は正にしてください"
    );
    let frames = usize::try_from(frame_of(spec.seconds, spec.sample_rate)).unwrap_or(0);
    let beats = arrange_beats(spec);

    let mut mix = vec![0.0_f64; frames];
    if spec.drums {
        add_drums(&mut mix, spec, &beats);
    }
    add_chords(&mut mix, spec, &beats);
    if let Some((amplitude, seed)) = spec.noise {
        for (slot, value) in mix.iter_mut().zip(noise(seed, amplitude, frames)) {
            *slot += f64::from(value);
        }
    }
    if let Some((from, to)) = spec.mute {
        let clamp = |time| {
            usize::try_from(frame_of(time, spec.sample_rate))
                .unwrap_or(0)
                .min(frames)
        };
        let (from, to) = (clamp(from), clamp(to));
        mix[from..to.max(from)].fill(0.0);
    }

    let inside: Vec<&Beat> = beats
        .iter()
        .filter(|beat| (0..frames as i64).contains(&frame_of(beat.time, spec.sample_rate)))
        .collect();
    Accompaniment {
        pcm: mix.into_iter().map(|x| x as f32).collect(),
        // 半サンプル未満だけ 0 秒より前の拍は、0 秒とする。
        beats: inside.iter().map(|beat| beat.time.max(0.0)).collect(),
        bars: inside
            .iter()
            .filter(|beat| beat.position == 0)
            .map(|beat| beat.time.max(0.0))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const RATE: u32 = 12_000;

    fn assert_times(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-9, "{actual:?} != {expected:?}");
        }
    }

    fn frame(sample_rate: u32, time: f64) -> usize {
        (time * f64::from(sample_rate)).round() as usize
    }

    /// `start` 秒から `length` 秒の、周波数 `frequency` の成分の大きさ。
    fn magnitude(pcm: &[f32], sample_rate: u32, frequency: f64, start: f64, length: f64) -> f64 {
        let from = frame(sample_rate, start);
        let count = frame(sample_rate, length);
        let (re, im) = pcm[from..from + count].iter().enumerate().fold(
            (0.0_f64, 0.0_f64),
            |(re, im), (i, x)| {
                let angle = 2.0 * PI * frequency * i as f64 / f64::from(sample_rate);
                (
                    re + f64::from(*x) * angle.cos(),
                    im + f64::from(*x) * angle.sin(),
                )
            },
        );
        re.hypot(im) / count as f64
    }

    /// 打楽器だけ (和音なし) の指定。
    fn drums_only(seconds: f64, bpm: f64) -> AccompanimentSpec {
        let mut spec = AccompanimentSpec::new(RATE, seconds, bpm);
        spec.chords = Vec::new();
        spec
    }

    #[test]
    fn new_has_the_default_values() {
        let spec = AccompanimentSpec::new(44_100, 10.0, 90.0);
        assert_eq!(
            spec,
            AccompanimentSpec {
                sample_rate: 44_100,
                seconds: 10.0,
                tempo: vec![TempoSpan { at: 0.0, bpm: 90.0 }],
                first_bar: 0.0,
                lead_in: false,
                beats_per_bar: 4,
                chords: vec![
                    vec![60.0, 64.0, 67.0],
                    vec![55.0, 59.0, 62.0],
                    vec![57.0, 60.0, 64.0],
                    vec![53.0, 57.0, 60.0],
                ],
                chord_harmonics: 3,
                chord_gain: 1.0,
                drums: true,
                hats: HatDivision::Eighths,
                drumless: None,
                sway: None,
                dropout: None,
                noise: None,
                slowdown: None,
                mute: None,
                phase_jump: None,
            }
        );
    }

    #[test]
    fn beats_follow_the_tempo() {
        let result = accompaniment(&AccompanimentSpec::new(RATE, 4.0, 120.0));
        assert_eq!(result.pcm.len(), 48_000);
        assert_times(&result.beats, &[0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5]);
        assert_times(&result.bars, &[0.0, 2.0]);
    }

    #[test]
    fn a_lead_in_fills_beats_before_the_first_bar() {
        let mut spec = AccompanimentSpec::new(RATE, 4.0, 120.0);
        spec.first_bar = 1.25;
        spec.lead_in = true;
        let with = accompaniment(&spec);
        assert_times(
            &with.beats,
            &[0.25, 0.75, 1.25, 1.75, 2.25, 2.75, 3.25, 3.75],
        );
        assert_times(&with.bars, &[1.25, 3.25]);
        assert!(with.pcm[3_000].abs() > 0.1, "弱起の拍が鳴る");

        spec.lead_in = false;
        let without = accompaniment(&spec);
        assert_times(&without.beats, &[1.25, 1.75, 2.25, 2.75, 3.25, 3.75]);
        assert_times(&without.bars, &[1.25, 3.25]);
        assert_eq!(without.pcm.len(), 48_000);
        assert!(without.pcm[..14_880].iter().all(|x| *x == 0.0));
        assert!(without.pcm[15_000].abs() > 0.1);

        // 弱起が 1 小節より長ければ、その中の小節の頭も返す。
        spec.first_bar = 2.5;
        spec.lead_in = true;
        let long = accompaniment(&spec);
        assert_times(&long.beats, &[0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5]);
        assert_times(&long.bars, &[0.5, 2.5]);
    }

    #[test]
    fn a_tempo_change_starts_at_the_next_bar() {
        let mut spec = AccompanimentSpec::new(RATE, 12.0, 120.0);
        spec.tempo.push(TempoSpan { at: 3.0, bpm: 60.0 });
        let result = accompaniment(&spec);
        assert_times(&result.bars, &[0.0, 2.0, 4.0, 8.0]);
        assert_times(
            &result.beats,
            &[
                0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0,
            ],
        );

        // 小節の頭ちょうどの指定は、その小節の頭から効く。 少しでも後なら、次の小節の頭から効く。
        spec.tempo[1].at = 4.0;
        assert_times(&accompaniment(&spec).bars, &[0.0, 2.0, 4.0, 8.0]);
        spec.tempo[1].at = 4.001;
        assert_times(&accompaniment(&spec).bars, &[0.0, 2.0, 4.0, 6.0, 10.0]);
    }

    #[test]
    fn a_phase_jump_shifts_later_beats() {
        let mut spec = AccompanimentSpec::new(RATE, 8.0, 120.0);
        spec.phase_jump = Some((3.0, 0.1));
        let result = accompaniment(&spec);
        assert_times(&result.bars, &[0.0, 2.0, 4.1, 6.1]);
        assert_times(
            &result.beats,
            &[
                0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.1, 4.6, 5.1, 5.6, 6.1, 6.6, 7.1, 7.6,
            ],
        );

        spec.phase_jump = Some((4.0, 0.1));
        assert_times(&accompaniment(&spec).bars, &[0.0, 2.0, 4.1, 6.1]);
        spec.phase_jump = Some((4.001, 0.1));
        assert_times(&accompaniment(&spec).bars, &[0.0, 2.0, 4.0, 6.1]);

        // 前へずらすと、曲の終わりより後ろにあった拍が曲の中に入る。
        spec.phase_jump = Some((3.0, -0.1));
        assert_times(&accompaniment(&spec).bars, &[0.0, 2.0, 3.9, 5.9, 7.9]);
    }

    /// `spec` の伴奏を作ろうとして止まったときの文。 作れたら `None`。
    fn rejection(spec: &AccompanimentSpec) -> Option<String> {
        let payload = std::panic::catch_unwind(|| accompaniment(spec)).err()?;
        Some(match payload.downcast::<String>() {
            Ok(message) => *message,
            Err(payload) => payload
                .downcast_ref::<&str>()
                .map_or_else(String::new, |message| (*message).to_string()),
        })
    }

    #[test]
    fn a_phase_jump_must_be_smaller_than_a_beat() {
        // 120 BPM の拍の間隔は 0.5 秒。 前へも後ろへも、0.5 秒より小さいずれだけを受け付ける
        let mut spec = AccompanimentSpec::new(RATE, 8.0, 120.0);
        for shift in [0.499, -0.499] {
            spec.phase_jump = Some((4.0, shift));
            assert_eq!(rejection(&spec), None, "{shift}");
        }
        for shift in [0.5, -0.5] {
            spec.phase_jump = Some((4.0, shift));
            let found = rejection(&spec);
            assert!(
                found.as_ref().is_some_and(|m| m.contains("拍の間隔")),
                "{shift}: {found:?}"
            );
        }
        // 比べるのは、飛ぶ所の拍の間隔。 60 BPM に変わった後は 1 秒
        spec.tempo.push(TempoSpan { at: 4.0, bpm: 60.0 });
        spec.phase_jump = Some((8.0, 0.9));
        assert_eq!(rejection(&spec), None);
    }

    #[test]
    fn beats_that_are_not_in_ascending_order_are_rejected() {
        // 振れ幅 2 秒、周期 2 秒の揺れは、0.5 秒の拍の順を入れ替える
        let mut spec = AccompanimentSpec::new(RATE, 8.0, 120.0);
        spec.sway = Some((2.0, 2.0));
        let found = rejection(&spec);
        assert!(
            found.as_ref().is_some_and(|m| m.contains("昇順")),
            "{found:?}"
        );
    }

    #[test]
    fn sway_moves_beats_by_half_the_range_at_most() {
        let mut spec = AccompanimentSpec::new(RATE, 8.0, 120.0);
        spec.sway = Some((0.04, 8.0));
        let result = accompaniment(&spec);
        assert_eq!(result.beats.len(), 16);
        assert!((result.beats[4] - 2.02).abs() < 1e-9);
        assert!((result.beats[12] - 5.98).abs() < 1e-9);
        for (i, beat) in result.beats.iter().enumerate() {
            assert!((beat - 0.5 * i as f64).abs() < 0.02 + 1e-9);
        }
    }

    #[test]
    fn sway_is_applied_after_the_phase_jump() {
        let mut spec = AccompanimentSpec::new(RATE, 8.0, 120.0);
        spec.phase_jump = Some((2.0, 0.4));
        spec.sway = Some((0.04, 8.0));
        let result = accompaniment(&spec);
        assert_eq!(result.bars.len(), 4);
        // 飛びで 2.4 秒になった拍に、2.4 秒の揺れ (0.02·sin(0.6π)) がかかる。
        assert!((result.bars[1] - 2.419_021_130_325_903).abs() < 1e-9);
    }

    #[test]
    fn slowdown_stretches_the_last_beats() {
        let mut spec = AccompanimentSpec::new(RATE, 20.0, 120.0);
        spec.slowdown = Some((10.0, 0.5));
        let beats = accompaniment(&spec).beats;
        assert!(beats.len() > 22, "{beats:?}");
        for (i, beat) in beats.iter().take(21).enumerate() {
            assert!((beat - 0.5 * i as f64).abs() < 1e-9, "{beats:?}");
        }
        let last = beats[beats.len() - 1] - beats[beats.len() - 2];
        assert!((0.8..=1.0).contains(&last), "{last}");
    }

    #[test]
    fn mute_silences_the_range() {
        let mut spec = AccompanimentSpec::new(RATE, 4.0, 120.0);
        spec.noise = Some((0.01, 1));
        let plain = accompaniment(&spec);
        spec.mute = Some((1.0, 2.0));
        let muted = accompaniment(&spec);
        assert_eq!(muted.pcm.len(), 48_000);
        assert!(muted.pcm[12_000..24_000].iter().all(|x| *x == 0.0));
        assert!(muted.pcm[11_999] != 0.0);
        assert!(muted.pcm[24_000] != 0.0);
        assert_eq!(muted.beats.len(), 8);
        assert_eq!(muted.beats, plain.beats);
        assert_eq!(muted.bars, plain.bars);
    }

    #[test]
    fn the_same_spec_gives_the_same_pcm() {
        let mut spec = AccompanimentSpec::new(RATE, 4.0, 120.0);
        spec.noise = Some((0.05, 3));
        spec.dropout = Some((0.3, 5));
        let first = accompaniment(&spec);
        assert_eq!(first.pcm.len(), 48_000);
        assert_eq!(first, accompaniment(&spec));
    }

    #[test]
    fn peak_is_at_most_0_9() {
        for (sample_rate, bpm) in [(12_000_u32, 200.0), (44_100, 60.0)] {
            let result = accompaniment(&AccompanimentSpec::new(sample_rate, 8.0, bpm));
            assert_eq!(result.pcm.len(), 8 * sample_rate as usize);
            let peak = result.pcm.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.3 && peak <= 0.9, "{peak}");
        }
    }

    #[test]
    fn drumless_range_has_no_high_frequencies() {
        let mut spec = AccompanimentSpec::new(RATE, 6.0, 120.0);
        spec.drumless = Some((2.0, 4.0));
        let result = accompaniment(&spec);
        assert_eq!(result.pcm.len(), 72_000);
        let difference = |from: usize, to: usize| -> f64 {
            result.pcm[from..to]
                .windows(2)
                .map(|w| f64::from(w[1] - w[0]).powi(2))
                .sum()
        };
        let inside = difference(24_000, 48_000);
        for outside in [difference(0, 24_000), difference(48_000, 72_000)] {
            assert!(inside < 0.1 * outside, "{inside} {outside}");
        }
        assert!(inside > 0.0, "和音は鳴り続ける");
    }

    #[test]
    fn sounds_start_at_the_returned_beats() {
        let mut spec = drums_only(24.0, 120.0);
        spec.first_bar = 1.3;
        spec.lead_in = true;
        spec.tempo.push(TempoSpan {
            at: 6.0,
            bpm: 150.0,
        });
        spec.phase_jump = Some((10.0, 0.13));
        spec.sway = Some((0.04, 7.0));
        spec.slowdown = Some((15.0, 0.6));
        let result = accompaniment(&spec);
        assert!(result.beats.len() > 40, "{:?}", result.beats);
        let starts = |time: f64, loudness: f32| {
            let n = frame(RATE, time);
            assert!(result.pcm[n].abs() > loudness, "{time} 秒に鳴らない");
            if n > 0 {
                assert!(result.pcm[n - 1].abs() < 0.05, "{time} 秒より前から鳴る");
            }
        };
        for beat in &result.beats {
            starts(*beat, 0.3);
        }
        for pair in result.beats.windows(2) {
            starts((pair[0] + pair[1]) / 2.0, 0.1);
        }
    }

    #[test]
    fn the_steps_in_the_sound_are_the_returned_beats_at_384_khz() {
        // 打楽器だけで、刻みは拍の位置だけ。 3 秒以降の小節の頭から、後ろの拍が 0.1 秒早くなる
        let mut spec = AccompanimentSpec::new(384_000, 8.0, 120.0);
        spec.chords = Vec::new();
        spec.hats = HatDivision::Quarters;
        spec.phase_jump = Some((3.0, -0.1));
        let result = accompaniment(&spec);
        // 打楽器の始まりは 0.14 以上の段差で、鳴っている間の隣のサンプルの差は 0.05 に満たない
        let mut previous = 0.0_f32;
        let mut starts = Vec::new();
        for (n, &x) in result.pcm.iter().enumerate() {
            if (x - previous).abs() > 0.1 {
                starts.push(n);
            }
            previous = x;
        }
        let beats: Vec<usize> = result
            .beats
            .iter()
            .map(|&beat| frame(384_000, beat))
            .collect();
        assert!(beats.len() > 14, "{beats:?}");
        assert_eq!(starts, beats);
    }

    #[test]
    fn drums_follow_the_position_in_the_bar() {
        let result = accompaniment(&drums_only(8.0, 60.0));
        assert_eq!(result.pcm.len(), 96_000);
        for position in 0..4 {
            let at = position as f64;
            let kick = magnitude(&result.pcm, RATE, 60.0, at, 0.2);
            let snare = magnitude(&result.pcm, RATE, 2100.0, at, 0.05);
            if position % 2 == 0 {
                assert!(kick > 0.01 && snare < 0.002, "{position}: {kick} {snare}");
            } else {
                assert!(kick < 0.002 && snare > 0.01, "{position}: {kick} {snare}");
            }
        }
        // 1 拍目のキックは 3 拍目の 1.5 倍。 8 分裏はハイハットだけなので、差し引いてキックを取り出す。
        let hat = result.pcm[6_000];
        let ratio = (result.pcm[0] - hat) / (result.pcm[24_000] - hat);
        assert!((ratio - 1.5).abs() < 0.01, "{ratio}");
    }

    #[test]
    fn quarter_hats_leave_out_the_sounds_between_the_beats() {
        let mut spec = drums_only(8.0, 120.0);
        let eighths = accompaniment(&spec);
        spec.hats = HatDivision::Quarters;
        let quarters = accompaniment(&spec);
        assert_eq!(quarters.pcm.len(), 96_000);
        for beat in 0..16 {
            // 拍の位置の音は変わらない (拍の真ん中は 3000 サンプル後)
            let on = 6_000 * beat..6_000 * beat + 3_000;
            assert_eq!(quarters.pcm[on.clone()], eighths.pcm[on], "拍 {beat}");
            let off = 6_000 * beat + 3_000;
            assert!(eighths.pcm[off].abs() > 0.1, "拍 {beat} の真ん中");
            assert!(quarters.pcm[off].abs() < 0.01, "拍 {beat} の真ん中");
        }
        assert_eq!(quarters.beats, eighths.beats);
        assert_eq!(quarters.bars, eighths.bars);
    }

    #[test]
    fn chords_start_at_the_returned_bars() {
        let mut spec = AccompanimentSpec::new(RATE, 7.0, 120.0);
        spec.drums = false;
        spec.chords = vec![vec![69.0], vec![81.0]];
        spec.first_bar = 1.0;
        let result = accompaniment(&spec);
        assert_times(&result.bars, &[1.0, 3.0, 5.0]);
        assert!(result.pcm[..12_000].iter().all(|x| *x == 0.0));
        for (bar, frequency, other) in [
            (1.0, 440.0, 880.0),
            (3.0, 880.0, 440.0),
            (5.0, 440.0, 880.0),
        ] {
            let n = frame(RATE, bar);
            // 始まりと直前の小節の終わりはフェードで 0 になる。
            assert_eq!(result.pcm[n], 0.0);
            assert_eq!(result.pcm[n - 1], 0.0);
            let found = magnitude(&result.pcm, RATE, frequency, bar, 0.5);
            let missing = magnitude(&result.pcm, RATE, other, bar + 1.0, 0.5);
            assert!(found > 0.01, "{bar}: {found}");
            // 2 倍音を持つので、440 Hz の和音には 880 Hz が半分の大きさで入る。
            assert!(missing < 0.6 * found, "{bar}: {missing}");
        }
        assert!(magnitude(&result.pcm, RATE, 440.0, 3.0, 1.9) < 0.001);

        // 弱起の部分は、最初の和音の前の和音 (列の最後) を最初の拍から鳴らす。
        spec.lead_in = true;
        spec.first_bar = 1.25;
        let lead = accompaniment(&spec);
        assert_eq!(lead.pcm.len(), 84_000);
        assert!(lead.pcm[..3_000].iter().all(|x| *x == 0.0));
        assert!(magnitude(&lead.pcm, RATE, 880.0, 0.25, 0.5) > 0.01);
        assert!(magnitude(&lead.pcm, RATE, 440.0, 0.25, 0.5) < 0.001);
    }

    #[test]
    fn chord_harmonics_set_the_number_of_overtones() {
        // 440 Hz の 1 音だけ。 0.5 秒からの 1 秒は、どの倍音も整数の周期になる
        let mut spec = AccompanimentSpec::new(RATE, 2.0, 120.0);
        spec.drums = false;
        spec.chords = vec![vec![69.0]];
        let of = |spec: &AccompanimentSpec, frequency: f64| {
            magnitude(&accompaniment(spec).pcm, RATE, frequency, 0.5, 1.0)
        };
        spec.chord_harmonics = 8;
        let fundamental = of(&spec, 440.0);
        assert!(fundamental > 0.01, "{fundamental}");
        // 8 倍音は基音の 1/8
        let ratio = of(&spec, 3520.0) / fundamental;
        assert!((ratio - 0.125).abs() < 0.125 * 0.01, "{ratio}");
        // 倍音 3 では 4 倍音が入らない
        spec.chord_harmonics = 3;
        let fourth = of(&spec, 1760.0);
        assert!(fourth < 0.001 * of(&spec, 440.0), "{fourth}");
    }

    #[test]
    fn zero_chord_harmonics_are_rejected() {
        let mut spec = AccompanimentSpec::new(RATE, 2.0, 120.0);
        spec.chord_harmonics = 1;
        assert_eq!(rejection(&spec), None);
        spec.chord_harmonics = 0;
        let found = rejection(&spec);
        assert!(
            found
                .as_ref()
                .is_some_and(|m| m.contains("chord_harmonics")),
            "{found:?}"
        );
    }

    #[test]
    fn chord_gain_scales_the_chords() {
        let mut spec = AccompanimentSpec::new(RATE, 4.0, 120.0);
        spec.drums = false;
        spec.chord_gain = 1.0;
        let single = accompaniment(&spec).pcm;
        spec.chord_gain = 2.0;
        let double = accompaniment(&spec).pcm;
        assert_eq!(single.len(), 48_000);
        assert_eq!(double.len(), 48_000);
        assert!(single.iter().any(|x| x.abs() > 0.01), "和音が鳴る");
        for (i, (one, two)) in single.iter().zip(&double).enumerate() {
            assert!((two - 2.0 * one).abs() < 1e-6, "{i}: {two} != 2 × {one}");
        }
    }

    #[test]
    fn peak_with_drums_and_triple_chords_is_at_most_0_9() {
        for (sample_rate, bpm) in [(12_000_u32, 200.0), (44_100, 60.0)] {
            let mut spec = AccompanimentSpec::new(sample_rate, 8.0, bpm);
            spec.chord_gain = 3.0;
            let result = accompaniment(&spec);
            assert_eq!(result.pcm.len(), 8 * sample_rate as usize);
            let peak = result.pcm.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.3 && peak <= 0.9, "{peak}");
        }
    }

    #[test]
    fn peak_without_drums_and_sixfold_chords_is_at_most_0_9() {
        for (sample_rate, bpm) in [(12_000_u32, 200.0), (44_100, 60.0)] {
            let mut spec = AccompanimentSpec::new(sample_rate, 8.0, bpm);
            spec.drums = false;
            spec.chord_gain = 6.0;
            let result = accompaniment(&spec);
            assert_eq!(result.pcm.len(), 8 * sample_rate as usize);
            let peak = result.pcm.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
            // 振幅の和は 0.045 × (1 + 1/2 + 1/3) × 6 ≒ 0.495。 倍率が効かなければ 0.083 以下になる
            assert!(peak > 0.3 && peak <= 0.9, "{peak}");
        }
    }

    #[test]
    fn dropout_removes_some_drum_sounds() {
        let mut spec = drums_only(60.0, 120.0);
        let full = accompaniment(&spec);
        assert_eq!(full.pcm.len(), 720_000);
        // 8 分裏の 120 箇所のうち、ハイハットが鳴っている数。
        let hats = |pcm: &[f32]| {
            (0..120)
                .filter(|i| pcm[3_000 + 6_000 * i].abs() > 0.1)
                .count()
        };
        assert_eq!(hats(&full.pcm), 120);

        spec.dropout = Some((0.25, 11));
        let quarter = accompaniment(&spec);
        assert!(
            (75..=105).contains(&hats(&quarter.pcm)),
            "{}",
            hats(&quarter.pcm)
        );
        assert_eq!(quarter.beats, full.beats);
        spec.dropout = Some((0.25, 12));
        assert!(accompaniment(&spec).pcm != quarter.pcm);

        spec.dropout = Some((0.0, 11));
        assert_eq!(accompaniment(&spec).pcm, full.pcm);
        spec.dropout = Some((1.0, 11));
        assert!(accompaniment(&spec).pcm.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn noise_adds_seeded_random_samples() {
        let mut spec = drums_only(1.0, 120.0);
        spec.drums = false;
        spec.noise = Some((0.05, 1));
        let first = accompaniment(&spec);
        assert_eq!(first.pcm.len(), 12_000);
        let peak = first.pcm.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.04 && peak <= 0.05, "{peak}");
        spec.noise = Some((0.05, 2));
        assert!(accompaniment(&spec).pcm != first.pcm);
    }

    #[test]
    fn partials_at_or_above_nyquist_are_left_out() {
        let mut spec = drums_only(2.0, 60.0);
        spec.sample_rate = 8_000;
        let result = accompaniment(&spec);
        assert_eq!(result.pcm.len(), 16_000);
        // 0.5 秒はハイハットだけ。 5200 Hz を入れると 2800 Hz に折り返す。 4300 Hz を入れると 3700 Hz の
        // 成分に重なって、3700 Hz が 3100 Hz の約 2 倍になる。
        let present = magnitude(&result.pcm, 8_000, 3100.0, 0.5, 0.1);
        assert!(present > 0.001, "{present}");
        let folded = magnitude(&result.pcm, 8_000, 2800.0, 0.5, 0.1);
        assert!(folded < 0.15 * present, "{folded} {present}");
        let kept = magnitude(&result.pcm, 8_000, 3700.0, 0.5, 0.1);
        assert!((0.85..1.15).contains(&(kept / present)), "{kept} {present}");
    }
}
