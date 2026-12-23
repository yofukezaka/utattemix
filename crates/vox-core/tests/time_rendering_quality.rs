//! 時間を変えるレンダリング (f113 の検証項目 V1・V3・V5・V6、f164 の S8、f169 の C6・C7) の品質テスト。
//!
//! 合成した歌声 (`common::sung`。 母音・無声子音・静かな間・無音を並べたもの) を `vox_core::dev::shift_vocal::prepare` と
//! 同じ手順で解析し、音符の `timing.manual` と `center.manual` を変えて、時間マップ (`resolve_time_map`) → 計画
//! (`plan_time_segments`) → レンダリング (`PsolaRenderer`・`PsolaTimeRenderer`・`render_gap`・音源の参照) を通した、
//! 計画の要素をつないだ音を測る。 測定器は `common::quality` (f112 と共通)。
//!
//! - 位置: 音符の出だしの前後 (直前の子音を含む) の出力と元のサンプルの正規化相互相関が最大になるずれ (整数サンプル)。
//!   時間マップが決めた位置との差を、音符の音高の半周期と比べる。
//! - 音高: `Pyin` の F0 と、合成の定義の音高 (+ 移調量) の、伸縮した部分の端 50 ms を除いた範囲の誤差の中央値。
//! - 声色: 倍音の振幅とスペクトル包絡の差。 理想の復元の差を引いた上乗せで判定する。
//! - 継ぎ目: 2 階差の絶対値の最大を、元の信号の同じ測定と比べる。
//! - 各周期の端数: 出力の波形の正規化自己相関で測った周期のずれ (10 セント未満)。

mod common;

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use rayon::prelude::*;
use vox_testkit::formant_voice;

use common::quality::{
    F0_LIMIT, RATE, Report, SEAM_LIMIT, cents_of, envelope_excess_limit, envelope_rms,
    f0_error_median, hz_of, ideal_envelope_rms, judged_frames, largest_second_difference,
    lowering_gain, measured_period, median,
};
use common::sung::{Analyzed, FADE_MS, MemorySource, SungPart, SungVoice, analyze, sung_voice};
use vox_model::{
    Cents, FrameClass, FrameCount, Note, OutputSpan, Phrase, SegmentKind, SourceRange, TimeMap,
    TimeMapInput, TimeMapParams, resolve_time_map,
};
use vox_render::{
    GapRenderInput, PhraseRenderInput, PsolaRenderer, PsolaTimeRenderer, SourceSamples,
    TimePlanInput, TimePlannedKind, TimePlannedSegment, TimeRenderInput, TimeRenderParams,
    TimeVoiceRenderer, VoiceRenderer, plan_time_segments, render_gap,
};

/// 周期が合う条件と端数が残る条件を分ける、200 Hz の周期 (サンプル)。
const PERIOD_200: f64 = 240.0;
/// 端数の独立の確認に使う窓の長さの下限 (40 ms)。
const MEASURE_WINDOW: f64 = 1_920.0;
/// 周期ごとのずれの基準 (セント。 未満)。
const CYCLE_LIMIT_CENTS: f64 = 10.0;

/// 解析を通した合成の歌声。
struct Scene {
    voice: SungVoice,
    analyzed: Analyzed,
}

fn scene(spec: &[SungPart]) -> Scene {
    let voice = sung_voice(spec, RATE);
    let analyzed = analyze(&voice.left, RATE);
    Scene { voice, analyzed }
}

/// 音符 1 つへの編集。
#[derive(Clone, Copy, Default)]
struct Edit {
    /// `timing.manual` の開始位置を `timing.base` から動かす量。
    start: i64,
    /// `timing.manual` の長さ。 `None` なら `timing.base` の長さ。
    len: Option<u64>,
    /// `center.manual` を `center.base` から動かす量 (セント)。
    shift: f64,
}

/// 全フレーズの音符を元音源時刻の順に数えた番号 `index` の音符に編集をかけたフレーズの列。
fn edited(phrases: &[Arc<Phrase>], edits: &[(usize, Edit)]) -> Vec<Arc<Phrase>> {
    let mut index = 0;
    phrases
        .iter()
        .map(|phrase| {
            let notes = phrase
                .notes()
                .iter()
                .cloned()
                .map(|mut note: Note| {
                    if let Some((_, edit)) = edits.iter().find(|(target, _)| *target == index) {
                        if edit.start != 0 || edit.len.is_some() {
                            note.timing.manual = Some(OutputSpan {
                                start: vox_model::TrackFrame(note.timing.base.start.0 + edit.start),
                                len: edit.len.map_or(note.timing.base.len, FrameCount),
                            });
                        }
                        if edit.shift != 0.0 {
                            note.center.manual = Some(Cents(note.center.base.0 + edit.shift));
                        }
                    }
                    index += 1;
                    note
                })
                .collect();
            Arc::new(Phrase::new(notes).expect("編集しても音符の順は変わらない"))
        })
        .collect()
}

fn note_src(phrases: &[Arc<Phrase>], index: usize) -> SourceRange {
    phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .nth(index)
        .expect("音符がある")
        .src
}

/// 計画の要素をつないだ音。
struct Rendered {
    /// インターリーブ。 長さは音源と同じ。
    samples: Vec<f32>,
    channels: usize,
    time_map: TimeMap,
    plan: Vec<TimePlannedSegment>,
}

impl Rendered {
    fn channel(&self, channel: usize) -> Vec<f32> {
        self.samples
            .iter()
            .skip(channel)
            .step_by(self.channels)
            .copied()
            .collect()
    }

    /// 音符 `index` の、時間マップが決めたずれ (出力の開始 − 元音源の開始)。
    fn note_shift(&self, phrases: &[Arc<Phrase>], index: usize) -> i64 {
        let id = phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .nth(index)
            .expect("音符がある")
            .id;
        let resolved = self.time_map.note(id).expect("時間マップに音符がある");
        resolved.span.start.0 - i64::try_from(note_src(phrases, index).start.0).expect("収まる")
    }

    /// 出力の位置 `position` を覆う計画の要素。
    fn element_at(&self, position: usize) -> &TimePlannedSegment {
        self.plan
            .iter()
            .find(|element| {
                let start = element.output.start.0 as usize;
                (start..start + element.output.len.0 as usize).contains(&position)
            })
            .expect("計画が覆う")
    }

    /// 時間マップの母音の伸縮の区分の出力の範囲 (最初の 1 つ)。
    fn stretch_span(&self) -> (usize, usize) {
        let segment = self
            .time_map
            .segments()
            .iter()
            .find(|segment| segment.kind == SegmentKind::VowelStretch)
            .expect("母音を伸縮した区分がある");
        let start = usize::try_from(segment.output.start.0).expect("負でない");
        (start, start + segment.output.len.0 as usize)
    }
}

/// 時間マップ → 計画 → レンダリングを通して、計画の要素を出力時刻の順につなぐ。
fn render(scene: &Scene, stereo: bool, phrases: &[Arc<Phrase>]) -> Rendered {
    render_with(scene, stereo, phrases, &TimeMapParams::default())
}

/// `render` と同じで、時間マップの数値の組を指定する。
fn render_with(
    scene: &Scene,
    stereo: bool,
    phrases: &[Arc<Phrase>],
    map_params: &TimeMapParams,
) -> Rendered {
    let (samples, channels) = if stereo {
        (scene.voice.stereo(), 2_u16)
    } else {
        (scene.voice.left.clone(), 1_u16)
    };
    let source = MemorySource {
        samples,
        channels,
        sample_rate: RATE,
    };
    let analyzed = &scene.analyzed;
    let total = source.frames();
    let time_map = resolve_time_map(&TimeMapInput {
        phrases,
        frames: Some(&analyzed.frames),
        source_len: total,
        sample_rate: RATE,
        params: map_params,
    });
    let params = TimeRenderParams::default();
    let plan = plan_time_segments(&TimePlanInput {
        phrases,
        time_map: &time_map,
        frames: Some(&analyzed.frames),
        source_frames: total,
        sample_rate: RATE,
        params: &params,
    });
    let width = usize::from(channels);
    let mut out = vec![f32::NAN; total.0 as usize * width];
    let mut next = 0_usize;
    for element in &plan {
        let start = usize::try_from(element.output.start.0).expect("負でない");
        let len = element.output.len.0 as usize;
        assert_eq!(start, next, "計画が出力時刻を隙間なく覆う");
        next = start + len;
        let rendered: Vec<f32> = match &element.kind {
            TimePlannedKind::Source => {
                let from = element.source.start.0 as usize;
                source.interleaved()[from * width..(from + len) * width].to_vec()
            }
            TimePlannedKind::Render { phrase, target } => {
                // のりしろを止めた要素 (`target` が書き出す範囲より広い) は、`target` の範囲で作って書き出す範囲だけ切り出す。
                // `render_psola` が非公開なので、のりしろのクロスフェードだけが本番と違う (音符の中のサンプルは同じ)
                let made = PsolaRenderer.render(&PhraseRenderInput {
                    source: &source,
                    phrase,
                    range: *target,
                    frames: &analyzed.frames,
                    pitch_marks: &analyzed.pitch_marks,
                });
                let skip = (element.source.start.0 - target.start.0) as usize * width;
                made.samples[skip..skip + len * width].to_vec()
            }
            TimePlannedKind::TimeRender { phrases, targets } => {
                PsolaTimeRenderer
                    .render(&TimeRenderInput {
                        source: &source,
                        phrases,
                        targets,
                        time_map: &time_map,
                        output: element.output,
                        range: element.source,
                        frames: &analyzed.frames,
                        pitch_marks: &analyzed.pitch_marks,
                        params: &params,
                    })
                    .samples
            }
            TimePlannedKind::Gap { region, material } => render_gap(&GapRenderInput {
                source: &source,
                region: *region,
                material: *material,
                output_len: len as u64,
                params: &params,
            }),
        };
        assert_eq!(rendered.len(), len * width, "要素の出力の長さ");
        out[start * width..(start + len) * width].copy_from_slice(&rendered);
    }
    assert_eq!(next as u64, total.0, "計画が [0, N) を覆う");
    assert!(
        out.iter().all(|sample| sample.is_finite()),
        "出力は有限の値"
    );
    Rendered {
        samples: out,
        channels: width,
        time_map,
        plan,
    }
}

/// 半周期 (サンプル。 切り捨て)。 220 Hz は 109。
fn half_period(hz: f64) -> i64 {
    (f64::from(RATE) / hz / 2.0).floor() as i64
}

/// `source[from..from + len]` が、`out` の `from + lag` から始まる位置に写っているずれ `lag` (整数サンプル)。
/// `expected ± radius` の範囲で、正規化相互相関が最大になるものを返す。 もう 1 つ、最大から 1 周期以上離れた
/// 候補の最大との差を見るために、最大の値も返す。
fn measured_shift(
    out: &[f32],
    source: &[f32],
    from: usize,
    len: usize,
    expected: i64,
    radius: i64,
) -> (i64, f64) {
    let reference = &source[from..from + len];
    let energy: f64 = reference.iter().map(|x| f64::from(*x).powi(2)).sum();
    let mut best = (expected, f64::MIN);
    for lag in expected - radius..=expected + radius {
        let start = usize::try_from(from as i64 + lag).expect("範囲の中");
        let candidate = &out[start..start + len];
        let (mut cross, mut power) = (0.0_f64, 0.0_f64);
        for (a, b) in candidate.iter().zip(reference) {
            cross += f64::from(*a) * f64::from(*b);
            power += f64::from(*a).powi(2);
        }
        let score = cross / (power * energy).sqrt().max(1e-12);
        if score > best.1 {
            best = (lag, score);
        }
    }
    best
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// V1 の歌声: 無音 200 ms・子音 40 ms・母音 400 ms 220 Hz・間 120 ms・子音 40 ms・母音 300 ms 247 Hz・
/// 間 60 ms・母音 300 ms 196 Hz・無音 300 ms。 解析の音符は、母音ごとの 3 つ。
fn three_notes() -> Vec<SungPart> {
    vec![
        SungPart::Silence(200),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 400, hz: 220.0 },
        SungPart::QuietGap(120),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 300, hz: 247.0 },
        SungPart::QuietGap(60),
        SungPart::Vowel { ms: 300, hz: 196.0 },
        SungPart::Silence(300),
    ]
}

/// 出だしの位置を測る窓: 音符の始まりの前 20 ms (直前の子音を含む。 周期に依らない特徴で相関を 1 つに決める) から
/// 出だしの 50 ms まで。
const ONSET_LEAD: usize = 960;
const ONSET_LEN: usize = 2_400;

/// V1: 音符 2 を前へ 60 ms と後ろへ 80 ms 動かしたとき、動かした音符と次の音符の出だしが、時間マップの位置から
/// 半周期以内にある。 離れた音符 1 の位置は 0 のまま、ビット単位で元のサンプルと同じ。
#[test]
fn moved_notes_start_within_half_a_period_of_the_map() {
    let scene = scene(&three_notes());
    let hzs = [220.0, 247.0, 196.0];
    let mut report = Report::default();
    for (label, delta, len) in [
        ("前へ 60 ms", -2880_i64, None),
        ("後ろへ 80 ms", 3840, None),
        ("後ろへ 80 ms と長さ 1.3 倍", 3840, Some(19_032)),
        ("前へ 60 ms と長さ 0.8 倍", -2880, Some(11_712)),
    ] {
        let phrases = edited(
            &scene.analyzed.phrases,
            &[(
                1,
                Edit {
                    start: delta,
                    len,
                    ..Edit::default()
                },
            )],
        );
        let rendered = render(&scene, false, &phrases);
        assert_eq!(
            rendered.note_shift(&phrases, 1),
            delta,
            "[{label}] 時間マップが動かした音符を指定の位置に置く"
        );
        let first = note_src(&phrases, 0);
        assert_eq!(
            bits(&rendered.samples[..first.end.0 as usize]),
            bits(&scene.voice.left[..first.end.0 as usize]),
            "[{label}] 離れた音符 1 はビット単位で元のサンプルと同じ"
        );
        for (index, hz) in hzs.iter().enumerate().skip(1) {
            let expected = rendered.note_shift(&phrases, index);
            let src = note_src(&phrases, index);
            let from = src.start.0 as usize - ONSET_LEAD;
            let (measured, score) = measured_shift(
                &rendered.samples,
                &scene.voice.left,
                from,
                ONSET_LEAD + ONSET_LEN,
                expected,
                400,
            );
            println!(
                "[{label} 音符 {index}] 時間マップ {expected}, 測定 {measured}, 相関 {score:.4}"
            );
            assert!(score > 0.9, "[{label} 音符 {index}] 相関 {score}");
            report.check(
                &format!("[V1 {label} 音符 {index}] 出だしの位置と時間マップの差の絶対値"),
                (measured - expected).abs() as f64,
                half_period(*hz) as f64,
                "サンプル",
            );
        }
    }
    report.finish();
}

/// V3 の歌声: 無音 200 ms・子音 40 ms・母音 800 ms 200 Hz (周期 240 サンプル)・静かな間 300 ms・無音 100 ms。
/// 解析の音符は 1 つ (出だし 2400 サンプルの後ろから音符の終わりまでの 36000 サンプルが伸縮の対象)。
fn one_long_note() -> Vec<SungPart> {
    vec![
        SungPart::Silence(200),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 800, hz: 200.0 },
        SungPart::QuietGap(300),
        SungPart::Silence(100),
    ]
}

/// 母音の始まり。 前の無音 200 ms と子音 40 ms の後。
const VOWEL_START: usize = 11_520;
/// 母音の終わり。
const VOWEL_END: usize = 49_920;
/// 出だし (1:1 で写る 50 ms)。
const ONSET: u64 = 2_400;
/// 母音の始まりと終わりの上げ下げ (`FADE_MS`)。
const FADE: usize = 1_440;
const _: () = assert!(FADE == (FADE_MS as usize) * (RATE as usize) / 1000);

/// V3 の 1 条件。
struct Stretch {
    label: String,
    /// 伸縮する部分 (音符の出だしより後ろ) の出力の長さ。
    out_len: u64,
    /// 移調量 (セント)。
    shift: f64,
    /// 周期の数が整数になる長さか (真なら F0 の誤差の中央値を当てる。 偽なら周期ごとのずれを当てる)。
    fits: bool,
}

/// 伸縮した音符 1 つ (200 Hz の母音) を作って測る。 `phrases` は 1 つの音符を `stretch` で編集したもの。
fn stretched(scene: &Scene, stretch: &Stretch, stereo: bool) -> (Vec<Arc<Phrase>>, Rendered) {
    let phrases = edited(
        &scene.analyzed.phrases,
        &[(
            0,
            Edit {
                len: Some(ONSET + stretch.out_len),
                shift: stretch.shift,
                ..Edit::default()
            },
        )],
    );
    let rendered = render(scene, stereo, &phrases);
    (phrases, rendered)
}

/// 伸縮した部分の周期のずれ (セント) の最大。 比が一定の部分 (両端 50 ms を除く) のすべての周期を、40 ms 以上の窓を
/// 1 周期ずつ進めて自己相関で測る (f112 の `check_fraction` と同じ)。
fn largest_cycle_deviation(samples: &[f32], start: usize, end: usize, out_period: f64) -> f64 {
    largest_cycle_deviation_over(samples, start, end, out_period, 10)
}

/// `largest_cycle_deviation` と同じ測定を、測る窓が `min_windows` 個より多ければ行う (出力の周期が長く、伸縮した部分が短いと、
/// 窓が少ししか取れない)。
fn largest_cycle_deviation_over(
    samples: &[f32],
    start: usize,
    end: usize,
    out_period: f64,
    min_windows: usize,
) -> f64 {
    let step = out_period.round() as usize;
    let high = (out_period * 1.2).ceil() as usize;
    let window = ((MEASURE_WINDOW / out_period).ceil() * out_period).round() as usize;
    let mut largest = 0.0_f64;
    let mut count = 0;
    let mut at = start + 2400;
    while at + window + high <= end - 2400 {
        let measured = measured_period(samples, at, out_period, window);
        largest = largest.max((1200.0 * (measured / out_period).log2()).abs());
        count += 1;
        at += step;
    }
    assert!(count > min_windows, "自己相関で測った窓が少ない: {count}");
    largest
}

/// V3: 伸縮比 0.8・1.25・1.5 と、それに +200 セントを合わせた条件が、f112 の基準を満たす。 周期が合う条件は F0
/// の誤差の中央値 (5 セント以下)・声色の上乗せ・継ぎ目 (1.1 倍以下)、端数が残る条件 (端数 0.37 周期と、移調して
/// 周期が整数にならない条件) は周期ごとのずれ (10 セント未満)・声色・継ぎ目。
#[test]
fn stretched_notes_meet_the_f112_limits() {
    let scene = scene(&one_long_note());
    // 母音の中 (端の 30 ms (FADE) を除く) の、元の信号の 2 階差の最大
    let original =
        largest_second_difference(&scene.voice.left[VOWEL_START + FADE..VOWEL_END - FADE]);
    let case = |label: &str, out_len, shift, fits| Stretch {
        label: label.to_string(),
        out_len,
        shift,
        fits,
    };
    let cases = [
        // 比 0.8・1.25・1.5。 周期が合う条件 (周期 240 の整数倍)
        case("比 0.8 周期が合う", 28_800, 0.0, true),
        case("比 1.25 周期が合う", 45_120, 0.0, true),
        case("比 1.5 周期が合う", 54_000, 0.0, true),
        // 端数 0.37 周期 (88.8 サンプル)
        case("比 0.8 端数 0.37", 28_889, 0.0, false),
        case("比 1.25 端数 0.37", 44_969, 0.0, false),
        case("比 1.5 端数 0.37", 54_089, 0.0, false),
        // +200 セント。 出力の周期は 240 / 2^(1/6) で整数にならない
        case("比 0.8 +200", 28_800, 200.0, false),
        case("比 1.25 +200", 45_000, 200.0, false),
        case("比 1.5 +200", 54_000, 200.0, false),
    ];
    let mut report = Report::default();
    for stretch in &cases {
        let label = &stretch.label;
        let (_, rendered) = stretched(&scene, stretch, false);
        let (start, end) = rendered.stretch_span();
        assert_eq!(
            end - start,
            stretch.out_len as usize,
            "[{label}] 伸縮した部分の長さ"
        );
        let out = &rendered.samples;
        let target_cents = cents_of(200.0) + stretch.shift;
        let pitch = move |_: f64| target_cents;
        if stretch.fits || stretch.shift != 0.0 {
            let frames = judged_frames(out.len(), start, end);
            assert!(
                frames.len() >= 10,
                "[{label}] 判定のフレーム {}",
                frames.len()
            );
            report.check(
                &format!("[V3 {label}] F0 の誤差の中央値"),
                f0_error_median(out, &pitch, &frames),
                F0_LIMIT,
                "セント",
            );
        }
        if !stretch.fits {
            let out_period = PERIOD_200 / (stretch.shift / 1200.0).exp2();
            report.check_below(
                &format!("[V3 {label}] 自己相関で測った周期のずれの最大"),
                largest_cycle_deviation(out, start, end, out_period),
                CYCLE_LIMIT_CENTS,
                "セント",
            );
        }
        report.check_excess(
            &format!("[V3 {label}] 包絡"),
            envelope_rms(out, &pitch, start, end),
            ideal_envelope_rms(200.0, stretch.shift),
            envelope_excess_limit(hz_of(target_cents)),
        );
        // 継ぎ目: 母音の中 (始まりの上げの後から、伸縮した部分の終わりの 2 周期前まで) の 2 階差の最大。 移調した信号は
        // パルスの形が元と違うので、移調後の音高の合成した母音の 2 階差の最大を基準にする
        let reference = if stretch.shift == 0.0 {
            original
        } else {
            let shifted = formant_voice(RATE, 38_400, |_| target_cents, |_| 1.0);
            largest_second_difference(&shifted.samples[FADE..38_400 - FADE])
        };
        report.check(
            &format!("[V3 {label}] 母音の中の 2 階差の最大 (同じ音高の合成の倍率)"),
            f64::from(largest_second_difference(
                &out[VOWEL_START + FADE..end - 480],
            )) / f64::from(reference),
            SEAM_LIMIT,
            "倍",
        );
    }
    report.finish();
}

/// 継ぎ目の基準にする、同じ音高の合成した母音の 2 階差の最大。 移調していなければ元の信号の母音の中の値。 移調した信号は
/// パルスの形が元と違うので、移調後の音高の合成した母音の値を使う。 下げる移調 (`shift` < 0) の出力は、波形全体が倍率
/// (`lowering_gain`) の分だけ大きくなるので、基準にも同じ倍率を掛ける。
fn seam_reference(original: f32, shift: f64) -> f32 {
    if shift == 0.0 {
        return original;
    }
    let target_cents = cents_of(200.0) + shift;
    let shifted = formant_voice(RATE, 38_400, |_| target_cents, |_| 1.0);
    let reference = largest_second_difference(&shifted.samples[FADE..38_400 - FADE]);
    (f64::from(reference) * lowering_gain(shift)) as f32
}

/// 位置 `at` の前後 480 サンプルの 2 階差の最大の、`reference` に対する倍率。
fn seam_ratio_around(samples: &[f32], at: usize, reference: f32) -> f64 {
    f64::from(largest_second_difference(&samples[at - 480..at + 480])) / f64::from(reference)
}

/// V3 (継ぎ目): 出だし (1:1 で写る 50 ms) の後ろから伸縮する部分の、始まりと終わりの継ぎ目 (前後 480 サンプル) が、
/// 同じ音高の合成の 2 階差の最大の 1.1 倍以下。 伸縮した部分の出力の長さを 28000 から 55000 まで 661 サンプルずつ変え
/// (周期の端数が長さごとに違う)、移調量は 0・+200・下へ移調する −700・−1100・−1200 セントで確かめる。
#[test]
fn the_edges_of_a_stretch_have_no_seam() {
    let scene = scene(&one_long_note());
    let original =
        largest_second_difference(&scene.voice.left[VOWEL_START + FADE..VOWEL_END - FADE]);
    let mut failures = Vec::new();
    let mut count = 0;
    for shift in [0.0, 200.0, -700.0, -1_100.0, -1_200.0] {
        let reference = seam_reference(original, shift);
        let mut largest = 0.0_f64;
        for out_len in (28_000_u64..55_000).step_by(661) {
            let stretch = Stretch {
                label: format!("移調 {shift} セント 出力 {out_len}"),
                out_len,
                shift,
                fits: false,
            };
            let (_, rendered) = stretched(&scene, &stretch, false);
            let (start, end) = rendered.stretch_span();
            for (edge, at) in [("始まり", start), ("終わり", end)] {
                let ratio = seam_ratio_around(&rendered.samples, at, reference);
                largest = largest.max(ratio);
                count += 1;
                if ratio > SEAM_LIMIT {
                    failures.push(format!("[{}] {edge}: {ratio:.3} 倍", stretch.label));
                }
            }
        }
        println!("[移調 {shift} セント] 継ぎ目の比の最大 {largest:.4} 倍");
    }
    assert!(
        failures.is_empty(),
        "継ぎ目が基準 {SEAM_LIMIT} 倍を超えた ({} / {count} 条件): {failures:?}",
        failures.len()
    );
}

/// 長い音符 (`one_long_note` の 1 つ) を、元音源の位置 `at` で、同じフレーズの 2 つのくっついた音符に分けたフレーズの列。
fn split_note(phrases: &[Arc<Phrase>], at: u64) -> Vec<Arc<Phrase>> {
    let note = phrases[0].notes()[0].clone();
    let cut = i64::try_from(at - note.src.start.0).expect("収まる");
    let mut first = note.clone();
    first.src.end = vox_model::SourceFrame(at);
    first.timing.base.len = FrameCount(cut as u64);
    let mut second = note;
    second.id = vox_model::NoteId(first.id.0 + 1000);
    second.src.start = vox_model::SourceFrame(at);
    second.timing.base.start = vox_model::TrackFrame(first.timing.base.start.0 + cut);
    second.timing.base.len = FrameCount(second.timing.base.len.0 - cut as u64);
    vec![Arc::new(
        Phrase::new(vec![first, second]).expect("順に並ぶ音符"),
    )]
}

/// V3 (継ぎ目): 声が次の音符へ続くとき。 長い音符を 2 つのくっついた音符に分け、前の音符を周期の端数が残る長さに伸縮 (と
/// 移調) して、次の音符を同じ量だけ後ろへ動かす。 作り直した声の終わりから次の音符の出だしへの継ぎ目 (前後 480 サンプル) が、
/// 同じ音高の合成の 2 階差の最大の 1.1 倍以下。
#[test]
fn a_stretch_continues_into_the_attached_note_without_a_seam() {
    let scene = scene(&one_long_note());
    let original =
        largest_second_difference(&scene.voice.left[VOWEL_START + FADE..VOWEL_END - FADE]);
    let cut = 30_000_u64;
    let split = split_note(&scene.analyzed.phrases, cut);
    let first_len = split[0].notes()[0].timing.base.len.0;
    let mut failures = Vec::new();
    let mut count = 0;
    // (前の音符の移調, 次の音符の移調)。 次の音符も同じだけ移調するとき、2 つの音符は 1 つながりの作り直した声になる
    for (shift, next_shift) in [(0.0, 0.0), (-700.0, -700.0), (-1_200.0, -1_200.0)] {
        let reference = seam_reference(original, shift);
        let mut largest = 0.0_f64;
        for extra in (89_u64..12_000).step_by(331) {
            let phrases = edited(
                &split,
                &[
                    (
                        0,
                        Edit {
                            len: Some(first_len + extra),
                            shift,
                            ..Edit::default()
                        },
                    ),
                    (
                        1,
                        Edit {
                            start: extra as i64,
                            shift: next_shift,
                            ..Edit::default()
                        },
                    ),
                ],
            );
            let rendered = render(&scene, false, &phrases);
            let id = phrases[0].notes()[1].id;
            let at = usize::try_from(rendered.time_map.note(id).expect("音符がある").span.start.0)
                .expect("負でない");
            let ratio = seam_ratio_around(&rendered.samples, at, reference);
            largest = largest.max(ratio);
            count += 1;
            if ratio > SEAM_LIMIT {
                failures.push(format!("[移調 {shift} セント 延長 {extra}] {ratio:.3} 倍"));
            }
        }
        println!("[移調 {shift} セント] 継ぎ目の比の最大 {largest:.4} 倍");
    }
    assert!(
        failures.is_empty(),
        "音符の境の継ぎ目が基準 {SEAM_LIMIT} 倍を超えた ({} / {count} 条件): {failures:?}",
        failures.len()
    );
}

/// 出力の RMS を、元の声の RMS と比べた dB。
fn rms_difference_db(output: &[f32], source: &[f32]) -> f64 {
    let rms = |samples: &[f32]| {
        (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    };
    20.0 * (rms(output) / rms(source)).log10()
}

/// P5 (a) の `(移調量 (セント), 伸縮比, 出力の長さ)`。 レンダラーを通した、端数の吸収の補正が 1 セント未満になる長さ (探し方は
/// `downshift_with_stretch_through_the_renderer_keeps_volume_and_timbre` の doc)。
const FIT_OUT_LENS: [(f64, f64, u64); 6] = [
    (-100.0, 0.8, 28_936),
    (-100.0, 1.25, 45_141),
    (-700.0, 0.8, 28_992),
    (-700.0, 1.25, 45_041),
    (-1_200.0, 0.8, 28_984),
    (-1_200.0, 1.25, 45_096),
];

/// P5 (a)・(b) (時間を変えるレンダラーを通した出力): 下げた声を縮める・伸ばす (伸縮比 0.8・1.25) と、倍率が音量を保ち、音色が
/// 基準に収まる。 移調量は −100・−700・−1200 セント。
///
/// - (a) 周期が合う条件: 端数の吸収の補正 (出力の自己相関で独立に測る周期のずれの最大) が 1 セント未満になる出力の長さ
///   (`FIT_OUT_LENS`)。 出力の周期が整数でない移調量 (−100・−700 セント) では、出力の長さを周期の整数倍に丸めただけでは、
///   元の周期との比が整数にならず補正が 7 セントほど残る (たとえば −700 セント・比 0.8・長さ 28767 は 6.888 セント)。 そのため、
///   長さは、`approx..approx + 出力の周期` を 8 サンプルずつ、続いて最小の前後 8 サンプルを 1 サンプルずつ、レンダラーを通して測り、
///   補正が最小の長さを選んだ (`least_absorbed_out_len` と同じ考え方)。 P1 (F0 の誤差の中央値 5 セント以下)・P3 (包絡の差の
///   上乗せ。 元の音高 200 Hz の段で 1.5 dB 以内)・P4 (音量の差。 伸縮した部分の出力全体と、元の同じ部分を、両端 2400 サンプルを
///   除いて比べる。 1.5 dB 以内) をすべて当てる。 補正が 1 セント未満であることも assert する。
/// - (b) 端数が残る条件: 出力の長さは、移調後の周期の整数倍 + 0.37 周期。 P3・P4 と、周期ごとのずれ (10 セント未満) を当てる。
///   F0 の基準は当てない (f112 の `### 品質テスト` と同じ分け方)。
///
/// 補正が 1 セント未満の (a) の F0 の誤差の中央値は 0.000〜0.436 セント。 (a) の長さを、周期の整数倍に丸めただけの長さ (28733・
/// 45006・28767・44949・28800・45120) にすると、−700 セント・比 0.8 の 6.058 セントなど、補正が 7 セントほど残る条件で 5 セントを
/// 超える。 この値は変更の前 (e5570a4) の出力と同じで、本 feature の変更によるものではない (記録:
/// `docs/thoughts/2026-12-23-f159-task5-measures.md`)。
#[test]
fn downshift_with_stretch_through_the_renderer_keeps_volume_and_timbre() {
    let scene = scene(&one_long_note());
    let note = &scene.analyzed.phrases[0].notes()[0];
    let src_range =
        note.src.start.0 as usize + ONSET as usize + 2_400..note.src.end.0 as usize - 2_400;
    let stretch_len = (note.src.end.0 - note.src.start.0 - ONSET) as f64;
    let mut report = Report::default();
    for (shift, ratio, fit_len) in FIT_OUT_LENS {
        let out_period = PERIOD_200 / (shift / 1200.0).exp2();
        let cycles = (stretch_len * ratio / out_period).round();
        let fraction_len = ((cycles + 0.37) * out_period).round() as u64;
        for (kind, out_len, fits) in [
            ("周期が合う", fit_len, true),
            ("端数 0.37", fraction_len, false),
        ] {
            let label = format!("P5 {shift:+} 比 {ratio} {kind}");
            let stretch = Stretch {
                label: label.clone(),
                out_len,
                shift,
                fits,
            };
            let (_, rendered) = stretched(&scene, &stretch, false);
            let (start, end) = rendered.stretch_span();
            let out = &rendered.samples;
            let target_cents = cents_of(200.0) + shift;
            let pitch = move |_: f64| target_cents;
            let deviation = largest_cycle_deviation(out, start, end, out_period);
            report.check_below(
                &format!("[{label}] 自己相関で測った周期のずれの最大"),
                deviation,
                if fits { 1.0 } else { CYCLE_LIMIT_CENTS },
                "セント",
            );
            if fits {
                let frames = judged_frames(out.len(), start, end);
                report.check(
                    &format!("[{label}] F0 の誤差の中央値"),
                    f0_error_median(out, &pitch, &frames),
                    F0_LIMIT,
                    "セント",
                );
            }
            report.check_excess(
                &format!("[{label}] 包絡"),
                envelope_rms(out, &pitch, start, end),
                ideal_envelope_rms(200.0, shift),
                envelope_excess_limit(200.0),
            );
            report.check(
                &format!("[{label}] 音量の差の大きさ"),
                rms_difference_db(
                    &out[start + 2_400..end - 2_400],
                    &scene.voice.left[src_range.clone()],
                )
                .abs(),
                1.5,
                "dB",
            );
        }
    }
    report.finish();
}

/// P5 (c) で測る下げる移調量 (セント)。
const SEAM_SHIFTS: [f64; 3] = [-700.0, -1_100.0, -1_200.0];

/// P5 (c) の伸縮した部分の出力の長さ 44 通り: 縮める (約 0.5 倍)・ほぼ同じ長さで端数が残る・伸ばす (約 1.53 倍) の 3 つと、
/// 28000 から 55000 まで 661 サンプルずつ (周期の端数が長さごとに違う) の 41 個。
fn seam_out_lens() -> Vec<u64> {
    [18_000, 36_089, 55_000]
        .into_iter()
        .chain((28_000_u64..55_000).step_by(661))
        .collect()
}

/// P5 (c) の、前の音符の延長 (次の音符を後ろへ動かす量) 36 通り。 前の音符の長さは周期の端数が残る長さになる。
fn seam_extras() -> Vec<u64> {
    (89_u64..12_000).step_by(331).collect()
}

/// 継ぎ目の周期ごとの比 (f159 の P5 (c))。 継ぎ目 `seam` の前後 1 周期ずつ (2 周期) の 2 階差の最大を、同じ出力の定常部
/// `steady` (継ぎ目から十分離れた所) の、1 周期ごとの 2 階差の最大の中央値で割る。 分子と分母は同じ出力から取るので、
/// 下げた声の倍率で波形全体が大きくなる分は、割り算で消える。 `period` は出力の周期 (サンプル。 丸めた値)。
fn period_seam_ratio(
    samples: &[f32],
    seam: usize,
    period: usize,
    steady: std::ops::Range<usize>,
) -> f64 {
    let around = largest_second_difference(&samples[seam - period..seam + period]);
    let peaks: Vec<f64> = (steady.start..steady.end - period)
        .step_by(period)
        .map(|from| f64::from(largest_second_difference(&samples[from..from + period])))
        .collect();
    assert!(peaks.len() >= 8, "定常部の周期の数 {}", peaks.len());
    f64::from(around) / median(peaks)
}

/// 変更の前 (main の `e5570a4`。 割る数が窓の和で、倍率がなく、声の区間の終わりの信号も延ばさない) の、P5 (c) の周期ごとの比
/// (`period_seam_ratio`) の最大。 移調量ごとに `(始まり (44 通り), 終わり (44 通り), 声が次の音符へ続く (36 通り))`。 始まりと
/// 続く継ぎ目は、どの条件も 1.0 (継ぎ目を含む 2 周期の 2 階差の最大が、定常部の周期ごとの中央値と同じ) で、終わりは
/// 条件ごとに違う (伸縮した部分の終わりは静かな間へ入る範囲を含み、1 より小さい)。 記録:
/// `docs/thoughts/2026-12-23-f159-task5-measures.md`
const BEFORE_PERIOD_RATIOS: [(f64, f64, f64); 3] = [
    (1.0, 0.555_703_794_559_682, 1.0),
    (1.0, 0.599_453_716_929_573_9, 1.0),
    (1.0, 0.599_453_716_929_573_9, 1.0),
];

/// 変更の前の、前後 480 サンプルの継ぎ目の比 (`seam_reference` に倍率を掛けない基準で測った値。 変更の後は、基準に倍率を掛けた
/// 比べ方が、倍率で割った比と同じ)。 移調量ごとに `(始まり (44 通りすべて同じ), 終わり (出力の長さ 55000 だけ), 終わり (ほか 43 通り), 声が次の
/// 音符へ続く (36 通りすべて同じ))`。 測ったコミットと条件: `docs/thoughts/2026-12-23-f159-before-values.md` の §1
const BEFORE_SEAM_RATIOS: [(f64, f64, f64, f64); 3] = [
    (
        1.045_828_656_939_768_1,
        0.581_168_065_687_741_6,
        0.626_922_760_916_781,
        1.045_828_656_939_768_1,
    ),
    (
        1.052_079_712_512_251,
        0.584_641_783_730_883_7,
        0.630_669_960_797_125_1,
        1.052_079_712_512_251,
    ),
    (
        1.051_400_990_409_327_3,
        0.584_264_617_156_653_5,
        0.630_263_100_331_181_2,
        1.051_400_990_409_327_3,
    ),
];

/// P5 (c): 下げた移調と時間を変えた音符を、時間を変えるレンダラーを通した出力の継ぎ目が、変更の前より悪くならない。
/// 伸縮した部分の始まりと終わり (出力の長さ 44 通り)、声が次の音符へ続く継ぎ目 (前の音符の延長 36 通り。 端数が残る) を、
/// 移調量 −700・−1100・−1200 セントで測る。 周期ごとの比 (`period_seam_ratio`) が変更の前の値の 1.05 倍以下、前後 480
/// サンプルの継ぎ目の比 (基準に倍率を掛けたもの) が、変更の前の値の 1.05 倍と `SEAM_LIMIT` 以下。
#[test]
fn downshift_seams_through_the_time_renderer_are_no_worse_than_before() {
    const TOLERANCE: f64 = 1.05;
    let scene = scene(&one_long_note());
    let original =
        largest_second_difference(&scene.voice.left[VOWEL_START + FADE..VOWEL_END - FADE]);
    let split = split_note(&scene.analyzed.phrases, 30_000);
    let first_len = split[0].notes()[0].timing.base.len.0;
    let mut report = Report::default();
    for (index, &shift) in SEAM_SHIFTS.iter().enumerate() {
        let (before_start, before_end, before_next) = BEFORE_PERIOD_RATIOS[index];
        let before_seam = BEFORE_SEAM_RATIOS[index];
        let reference = seam_reference(original, shift);
        let period = (PERIOD_200 / (shift / 1200.0).exp2()).round() as usize;
        let mut check = |label: String, ratio: f64, before: f64, seam: f64, before_seam: f64| {
            println!("P5C {label} 周期ごとの比 {ratio:?} 前後 480 {seam:?}");
            report.check(
                &format!(
                    "[P5 (c) {label}] 周期ごとの比 (変更の前 {before:.3} の {TOLERANCE} 倍以下)"
                ),
                ratio,
                before * TOLERANCE,
                "倍",
            );
            report.check(
                &format!("[P5 (c) {label}] 前後 480 サンプルの比 (変更の前 {before_seam:.3} の {TOLERANCE} 倍以下)"),
                seam,
                (before_seam * TOLERANCE).min(SEAM_LIMIT),
                "倍",
            );
        };
        for out_len in seam_out_lens() {
            let stretch = Stretch {
                label: format!("移調 {shift} 出力 {out_len}"),
                out_len,
                shift,
                fits: false,
            };
            let (_, rendered) = stretched(&scene, &stretch, false);
            let (start, end) = rendered.stretch_span();
            let out = &rendered.samples;
            check(
                format!("{} 始まり", stretch.label),
                period_seam_ratio(out, start, period, start + 3_000..start + 9_000),
                before_start,
                seam_ratio_around(out, start, reference),
                before_seam.0,
            );
            check(
                format!("{} 終わり", stretch.label),
                period_seam_ratio(out, end, period, end - 9_000..end - 3_000),
                before_end,
                seam_ratio_around(out, end, reference),
                if out_len == 55_000 {
                    before_seam.1
                } else {
                    before_seam.2
                },
            );
        }
        for extra in seam_extras() {
            let phrases = edited(
                &split,
                &[
                    (
                        0,
                        Edit {
                            len: Some(first_len + extra),
                            shift,
                            ..Edit::default()
                        },
                    ),
                    (
                        1,
                        Edit {
                            start: extra as i64,
                            shift,
                            ..Edit::default()
                        },
                    ),
                ],
            );
            let rendered = render(&scene, false, &phrases);
            let id = phrases[0].notes()[1].id;
            let at = usize::try_from(rendered.time_map.note(id).expect("音符がある").span.start.0)
                .expect("負でない");
            let out = &rendered.samples;
            check(
                format!("移調 {shift} 延長 {extra} 続く"),
                period_seam_ratio(out, at, period, at + 3_000..at + 9_000),
                before_next,
                seam_ratio_around(out, at, reference),
                before_seam.3,
            );
        }
    }
    report.finish();
}

/// V5 の歌声: 3 つのフレーズ (A・B・C)。 間は 150 ms (100 ms 以上なので別のフレーズ)。
fn three_phrases() -> Vec<SungPart> {
    vec![
        SungPart::Silence(200),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 400, hz: 220.0 },
        SungPart::QuietGap(150),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 300, hz: 247.0 },
        SungPart::QuietGap(150),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 300, hz: 196.0 },
        SungPart::Silence(300),
    ]
}

/// V5: 真ん中のフレーズ B を動かす・伸縮する・音高を変えても、時間の編集がないフレーズ A と C の音符の範囲は、元の
/// サンプルを時間マップのずれで写したものとビット単位で同じ。
#[test]
fn unedited_notes_keep_their_samples_when_a_neighbour_moves() {
    let scene = scene(&three_phrases());
    assert_eq!(
        scene.analyzed.phrases.len(),
        3,
        "解析がフレーズを 3 つに分ける"
    );
    let conditions = [
        (
            "B を後ろへ 80 ms",
            Edit {
                start: 3840,
                ..Edit::default()
            },
        ),
        (
            "B を前へ 60 ms",
            Edit {
                start: -2880,
                ..Edit::default()
            },
        ),
        (
            "B を長さ 1.3 倍",
            Edit {
                len: Some(18_720),
                ..Edit::default()
            },
        ),
        (
            "B を長さ 0.7 倍",
            Edit {
                len: Some(10_080),
                ..Edit::default()
            },
        ),
        (
            "B を後ろへ 80 ms と +200 セント",
            Edit {
                start: 3840,
                shift: 200.0,
                ..Edit::default()
            },
        ),
        (
            "B を +200 セント",
            Edit {
                shift: 200.0,
                ..Edit::default()
            },
        ),
    ];
    for (label, edit) in conditions {
        let phrases = edited(&scene.analyzed.phrases, &[(1, edit)]);
        let rendered = render(&scene, false, &phrases);
        for index in [0, 2] {
            let shift = rendered.note_shift(&phrases, index);
            let src = note_src(&phrases, index);
            let (from, to) = (src.start.0 as usize, src.end.0 as usize);
            let out_from = usize::try_from(from as i64 + shift).expect("範囲の中");
            for position in [out_from, out_from + (to - from) - 1] {
                assert_eq!(
                    rendered.element_at(position).kind,
                    TimePlannedKind::Source,
                    "[{label}] 時間の編集がない音符 {index} は音源の参照"
                );
            }
            assert_eq!(
                bits(&rendered.samples[out_from..out_from + (to - from)]),
                bits(&scene.voice.left[from..to]),
                "[{label}] 時間の編集がない音符 {index} の範囲はずれ {shift} の元のサンプルと同じ"
            );
        }
        // 音高か長さを変えた音符 B は、元のサンプルを写しただけではない (編集が効いている)
        if edit.shift != 0.0 || edit.len.is_some() {
            let b = note_src(&phrases, 1);
            let shift = rendered.note_shift(&phrases, 1);
            let (from, to) = (b.start.0 as usize + 4800, b.start.0 as usize + 9600);
            let out_from = usize::try_from(from as i64 + shift).expect("範囲の中");
            assert_ne!(
                bits(&rendered.samples[out_from..out_from + (to - from)]),
                bits(&scene.voice.left[from..to]),
                "[{label}] 編集した音符 B は変わる"
            );
        }
    }
}

/// V6 の歌声: 母音 A (200 Hz、150 ms) の後ろに、`between` を挟んで母音 B (240 Hz、400 ms) が続く。 A と B は 100 ms 未満
/// の間なので同じフレーズ (くっついた音符)。
fn broken_voice(between: &[SungPart]) -> Vec<SungPart> {
    let mut spec = vec![
        SungPart::Silence(200),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 150, hz: 200.0 },
    ];
    spec.extend_from_slice(between);
    spec.push(SungPart::Vowel { ms: 400, hz: 240.0 });
    spec.push(SungPart::Silence(300));
    spec
}

/// V6: 端数が残る伸縮 (A を周期の端数だけ長くし、B を同じ量だけ後ろへ動かす) の後、声が途切れた後と、間 (つなぎ以下の間を含む) の後の
/// 音符 B は、時間マップの位置に戻る。 B の直前の子音と B の範囲が、元のサンプルを時間マップのずれで写したものとビット単位で
/// 同じ (戻すつなぎが直前の子音の中にない)。 A の終わりの継ぎ目が基準 (1.1 倍) を満たす。
#[test]
fn the_carry_returns_to_the_map_after_a_break() {
    let breaks: [(&str, Vec<SungPart>, usize, bool); 4] = [
        (
            "間 60 ms と子音 40 ms",
            vec![SungPart::QuietGap(60), SungPart::Consonant(40)],
            1_920,
            true,
        ),
        (
            "子音 40 ms だけ",
            vec![SungPart::Consonant(40)],
            1_920,
            false,
        ),
        ("間 60 ms だけ", vec![SungPart::QuietGap(60)], 0, true),
        // 1 ホップ (5 ms) の間
        ("1 ホップの間", vec![SungPart::QuietGap(5)], 0, true),
    ];
    let mut report = Report::default();
    for (label, between, consonant, quiet_after) in &breaks {
        let scene = scene(&broken_voice(between));
        assert_eq!(
            scene.analyzed.phrases.len(),
            1,
            "[{label}] A と B はくっついた音符"
        );
        let notes: usize = scene
            .analyzed
            .phrases
            .iter()
            .map(|phrase| phrase.notes().len())
            .sum();
        assert_eq!(notes, 2, "[{label}] 音符は A と B の 2 つ");
        let original =
            largest_second_difference(&scene.voice.left[11_520 + FADE..11_520 + 7_200 - FADE]);
        for extra in [89_i64, 120, 1_000] {
            let a_len = scene.analyzed.phrases[0].notes()[0].timing.base.len.0;
            let phrases = edited(
                &scene.analyzed.phrases,
                &[
                    (
                        0,
                        Edit {
                            len: Some((a_len as i64 + extra) as u64),
                            ..Edit::default()
                        },
                    ),
                    (
                        1,
                        Edit {
                            start: extra,
                            ..Edit::default()
                        },
                    ),
                ],
            );
            let rendered = render(&scene, false, &phrases);
            let case = format!("{label} 端数 {extra}");
            let shift = rendered.note_shift(&phrases, 1);
            assert_eq!(shift, extra, "[{case}] B のずれ");
            // B の直前の子音 (子音が A の終わりの直後の部分 (つなぎの長さ 240) に掛かるときは、その後ろ) から B の終わりまで、
            // 元のサンプルをずれ `shift` で写したもの
            let (a, b) = (note_src(&phrases, 0), note_src(&phrases, 1));
            let from = (b.start.0 as usize - consonant).max(a.end.0 as usize + 240);
            let to = b.end.0 as usize;
            let out_from = usize::try_from(from as i64 + shift).expect("範囲の中");
            assert_eq!(
                bits(&rendered.samples[out_from..out_from + (to - from)]),
                bits(&scene.voice.left[from..to]),
                "[{case}] B の直前の子音と B は時間マップの位置の元のサンプルと同じ"
            );
            // A の終わりの継ぎ目。 母音の中 (A の終わりの前 1200 サンプルから 300 サンプル前まで) と、静かな間が続くときは、
            // 端数を戻すつなぎの前後 (A の終わりの前 300 サンプルから後ろ 720 サンプルまで)
            let (_, end) = rendered.stretch_span();
            let windows = [(end - 1_200, end - 300, "母音の中")]
                .into_iter()
                .chain(quiet_after.then_some((end - 300, end + 720, "戻すつなぎの前後")));
            for (from, to, name) in windows {
                report.check(
                    &format!("[V6 {case}] A の終わり {name} の 2 階差の最大 (元の信号の倍率)"),
                    f64::from(largest_second_difference(&rendered.samples[from..to]))
                        / f64::from(original),
                    SEAM_LIMIT,
                    "倍",
                );
            }
        }
    }
    report.finish();
}

/// ステレオ: 右は左と波形が違う信号 (母音の各倍音の位相を 90 度ずらしたもの)。 左右に同じ処理 (同じピッチマーク・同じ時間マップ・
/// 同じ比と端数) をかけるので、(1) 出だしの位置が左右とも時間マップの位置から半周期以内、(2) F0 の誤差の中央値が左右とも基準以下、
/// (3) ステレオの左は、モノラルで作った結果とビット単位で同じ。
#[test]
fn both_stereo_channels_meet_the_limits() {
    let mut report = Report::default();
    // (1) 音符 2 を前へ 60 ms 動かす
    let moved = scene(&three_notes());
    assert_ne!(moved.voice.left, moved.voice.right, "左右は違う波形");
    let phrases = edited(
        &moved.analyzed.phrases,
        &[(
            1,
            Edit {
                start: -2880,
                ..Edit::default()
            },
        )],
    );
    let rendered = render(&moved, true, &phrases);
    let sources = [&moved.voice.left, &moved.voice.right];
    for (channel, name) in [(0, "左"), (1, "右")] {
        let out = rendered.channel(channel);
        for (index, hz) in [(1, 247.0), (2, 196.0)] {
            let expected = rendered.note_shift(&phrases, index);
            let src = note_src(&phrases, index);
            let (measured, score) = measured_shift(
                &out,
                sources[channel],
                src.start.0 as usize - ONSET_LEAD,
                ONSET_LEAD + ONSET_LEN,
                expected,
                400,
            );
            assert!(score > 0.9, "[{name} 音符 {index}] 相関 {score}");
            report.check(
                &format!("[ステレオ {name} 音符 {index}] 出だしの位置と時間マップの差の絶対値"),
                (measured - expected).abs() as f64,
                half_period(hz) as f64,
                "サンプル",
            );
        }
    }
    // (2)(3) 伸縮と +200 セント
    let long = scene(&one_long_note());
    for (label, out_len, shift) in [
        ("比 0.8 周期が合う", 28_800, 0.0),
        ("比 1.25 +200", 45_000, 200.0),
    ] {
        let stretch = Stretch {
            label: label.to_string(),
            out_len,
            shift,
            fits: shift == 0.0,
        };
        let (_, mono) = stretched(&long, &stretch, false);
        let (_, stereo) = stretched(&long, &stretch, true);
        let (start, end) = stereo.stretch_span();
        let target = cents_of(200.0) + shift;
        let pitch = move |_: f64| target;
        let frames = judged_frames(long.voice.len(), start, end);
        assert_eq!(
            bits(&stereo.channel(0)),
            bits(&mono.samples),
            "[{label}] ステレオの左はモノラルの結果とビット単位で同じ"
        );
        for (channel, name) in [(0, "左"), (1, "右")] {
            report.check(
                &format!("[ステレオ {label} {name}] F0 の誤差の中央値"),
                f0_error_median(&stereo.channel(channel), &pitch, &frames),
                F0_LIMIT,
                "セント",
            );
        }
    }
    report.finish();
}

/// P17 の合成の歌声: 無音 200 ms・子音 40 ms・母音 `ms` ミリ秒 `hz`・静かな間 300 ms・無音 100 ms。 解析の音符は母音の 1 つで、
/// 音符の終わりが有声の区間の終わり。
fn run_end_voice(ms: u32, hz: f64) -> Vec<SungPart> {
    vec![
        SungPart::Silence(200),
        SungPart::Consonant(40),
        SungPart::Vowel { ms, hz },
        SungPart::QuietGap(300),
        SungPart::Silence(100),
    ]
}

/// 解析の最後の有声の区間の終わり (元音源のサンプル。 最後の `Voiced` のフレームの次のフレームの時刻)。
fn voiced_run_end(analyzed: &Analyzed) -> usize {
    let after_last = analyzed
        .frames
        .class()
        .iter()
        .rposition(|&class| class == FrameClass::Voiced)
        .expect("有声のフレームがある")
        + 1;
    after_last * analyzed.frames.hop() as usize
}

/// 声の区間の終わり (出力) の 2 階差の比。 音符 0 の、出だし (`ONSET`) より後ろを `out_len` サンプルに伸縮 (と `shift` セント移調)
/// して、終わり `end` の前後 20 ms (960 サンプル) の出力の 2 階差の最大を、次の 2 つの大きいほうで割る (f159 の `## 検証項目`)。
/// - `far` (終わりからの距離 `(遠い, 近い)`) の範囲の、作り直した声の 2 階差の最大
/// - 終わりの前後の元の声の 2 階差の最大 (終わりでは倍率を掛けない)
fn run_end_ratio(scene: &Scene, out_len: u64, shift: f64, far: (usize, usize)) -> f64 {
    let phrases = edited(
        &scene.analyzed.phrases,
        &[(
            0,
            Edit {
                len: Some(ONSET + out_len),
                shift,
                ..Edit::default()
            },
        )],
    );
    let rendered = render(scene, false, &phrases);
    let note = &phrases[0].notes()[0];
    let source_end = note.src.end.0 as usize;
    // 有声の区間の終わりは音符の終わりと一致する。 比べる窓の前後 20 ms に収まらないと、区間の終わりを測れない
    let run_end = voiced_run_end(&scene.analyzed);
    assert!(
        run_end.abs_diff(source_end) < 960,
        "有声の区間の終わり {run_end} が音符の終わり {source_end} から 20 ms 以上離れている"
    );
    let end = {
        let span = rendered
            .time_map
            .note(note.id)
            .expect("時間マップに音符がある")
            .span;
        (span.start.0 + i64::try_from(span.len.0).expect("収まる")) as usize
    };
    let out = &rendered.samples;
    let around = f64::from(largest_second_difference(&out[end - 960..end + 960]));
    let rebuilt = f64::from(largest_second_difference(&out[end - far.0..end - far.1]));
    let original = f64::from(largest_second_difference(
        &scene.voice.left[source_end - 960..source_end + 960],
    ));
    around / rebuilt.max(original)
}

/// 音符 0 の、出だし (`ONSET`) より後ろを `out_len` サンプルに伸縮 (と `shift` セント移調) した出力の、端数の吸収による周期の
/// ずれ (セント) の最大 (出力の自己相関の独立の測定。 `largest_cycle_deviation`)。 `out_period` は移調後の周期。
fn run_end_correction(scene: &Scene, out_len: u64, shift: f64, out_period: f64) -> f64 {
    let stretch = Stretch {
        label: String::new(),
        out_len,
        shift,
        fits: true,
    };
    let (_, rendered) = stretched(scene, &stretch, false);
    let (start, end) = rendered.stretch_span();
    largest_cycle_deviation_over(&rendered.samples, start, end, out_period, 4)
}

/// 声の区間の終わりの 2 階差の比を測る 1 条件 (`run_end_cases` が並べる)。
struct RunEndCase {
    hz: f64,
    /// 伸縮比 (出力 / 入力。 出だしより後ろ)。
    ratio: f64,
    /// 移調量 (セント)。
    shift: f64,
    /// 出力の長さに足す端数 (周期の `k / 8`)。 声の終わりの周期の中の位置を 8 通りに変える。
    k: u32,
    /// 真なら、出力の長さを移調後の周期の整数倍にする。 端数の吸収の補正が 1 セント未満であることを、`run_end_measure` が
    /// 出力の自己相関で確かめる (元の音符が 0.5 秒の条件だけ。 短い音符には測る窓が取れない)。 `k` は 0。
    whole_cycles: bool,
}

/// `hz`・伸縮比 0.8 と 1.2・移調 −100・−700・−1200 セント・端数 8 通りの 96 条件 (f159 の P17 の条件) と、端数が残らない 2 条件
/// (80 Hz・−1200 セント・伸縮比 0.8 と 1.2。 移調後の周期 1200 サンプルの整数倍の長さ)。 移調後の周期が整数になるのは 80 Hz の
/// −1200 セントだけなので、端数が残らない条件はこれだけ。
fn run_end_cases() -> Vec<RunEndCase> {
    let mut cases = Vec::new();
    for hz in [80.0, 220.0] {
        for ratio in [0.8, 1.2] {
            for shift in [-100.0, -700.0, -1_200.0] {
                for k in 0..8 {
                    cases.push(RunEndCase {
                        hz,
                        ratio,
                        shift,
                        k,
                        whole_cycles: false,
                    });
                }
            }
        }
    }
    for ratio in [0.8, 1.2] {
        cases.push(RunEndCase {
            hz: 80.0,
            ratio,
            shift: -1_200.0,
            k: 0,
            whole_cycles: true,
        });
    }
    cases
}

/// 声の終わりの 2 階差の比を測る入力: 母音 `ms` ミリ秒の歌声 (`run_end_voice`) の、音符 0 を伸縮する。 出力の長さは、
/// 出だしより後ろの長さ × 伸縮比に、周期の `k / 8` を足して丸めたもの (`whole_cycles` なら、移調後の周期の整数倍)。
fn run_end_measure(scene: &Scene, case: &RunEndCase, far: (usize, usize)) -> f64 {
    let note = &scene.analyzed.phrases[0].notes()[0];
    let stretch_len = note.src.end.0 - note.src.start.0 - ONSET;
    let period = f64::from(RATE) / case.hz;
    let out_len = if case.whole_cycles {
        // 移調後の周期 (元の周期 / 移調の比) の整数倍。 端数が残らないことは、補正が 1 セント未満で確かめる
        let out_period = period / (case.shift / 1200.0).exp2();
        assert_eq!(out_period, out_period.round(), "移調後の周期が整数");
        let out_len = ((stretch_len as f64 * case.ratio / out_period).round() * out_period) as u64;
        let correction = run_end_correction(scene, out_len, case.shift, out_period);
        assert!(
            correction < 1.0,
            "[端数が残らない 比 {}] 端数の吸収の補正 {correction} セントが 1 セント以上",
            case.ratio
        );
        out_len
    } else {
        (stretch_len as f64 * case.ratio + period * f64::from(case.k) / 8.0).round() as u64
    };
    run_end_ratio(scene, out_len, case.shift, far)
}

/// 延ばす前のレンダラー (main の `fe85ddb`。 信号を有声の区間の中だけ PSOLA に渡す) で測った値。 条件は
/// `(hz, 伸縮比, 移調量, k, 値)`。 ここに挙げた条件は、上限を超えていた。 延ばした後に収まることを、本体のテストが
/// 確かめる。 測ったコミットと条件: `docs/thoughts/2026-12-23-f159-before-values.md` の §2
const BEFORE_EXTENSION_LONG: [(f64, f64, f64, u32, f64); 4] = [
    (80.0, 1.2, -100.0, 1, 1.109),
    (80.0, 0.8, -700.0, 2, 1.340),
    (80.0, 1.2, -700.0, 2, 1.558),
    (80.0, 1.2, -1_200.0, 6, 1.558),
];
const BEFORE_EXTENSION_SHORT: [(f64, f64, f64, u32, f64); 4] = [
    (80.0, 0.8, -1_200.0, 5, 1.516),
    (80.0, 1.2, -100.0, 7, 1.560),
    (80.0, 1.2, -700.0, 6, 1.558),
    (80.0, 1.2, -1_200.0, 2, 1.562),
];

/// 条件が `before` の表に載っているか。
fn is_listed(table: &[(f64, f64, f64, u32, f64)], case: &RunEndCase) -> bool {
    table.iter().any(|&(hz, ratio, shift, k, _)| {
        hz == case.hz
            && ratio == case.ratio
            && shift == case.shift
            && k == case.k
            && !case.whole_cycles
    })
}

/// P17 (a): 長さを変えた、終わりで声が途切れる音符 (元の長さが 0.5 秒) の、声の区間の終わりの 2 階差の比が 1.1 以下。
/// 端から 100〜200 ms 離れた所を、作り直した声の基準にする。 元の音高は 80・220 Hz (80 Hz は周期が 5 ms のつなぎより長い)、
/// 伸縮比は 0.8・1.2、移調量は −100・−700・−1200 セント、声の終わりの位置は周期の中で 8 通り。
/// `BEFORE_EXTENSION_LONG` の条件は、信号を延ばす前は 1.1 を超えていた。
#[test]
fn stretched_run_end_second_difference_is_within_1_1() {
    const LIMIT: f64 = 1.1;
    for &(.., before) in &BEFORE_EXTENSION_LONG {
        assert!(
            before > LIMIT,
            "延ばす前の値 {before} が上限を超える条件だけを挙げる"
        );
    }
    let mut report = Report::default();
    let mut listed = 0;
    for hz in [80.0, 220.0] {
        let scene = scene(&run_end_voice(500, hz));
        for case in run_end_cases().iter().filter(|case| case.hz == hz) {
            listed += usize::from(is_listed(&BEFORE_EXTENSION_LONG, case));
            report.check(
                &format!(
                    "[P17 (a) {hz} Hz 比 {} {:+} セント k {}{}] 終わりの 2 階差の比",
                    case.ratio,
                    case.shift,
                    case.k,
                    if case.whole_cycles {
                        " 端数なし"
                    } else {
                        ""
                    }
                ),
                run_end_measure(&scene, case, (9_600, 4_800)),
                LIMIT,
                "倍",
            );
        }
    }
    assert_eq!(
        listed,
        BEFORE_EXTENSION_LONG.len(),
        "表の条件がすべて測られる"
    );
    report.finish();
}

/// P17 (b): 元の長さが 0.15 秒の短い音符の、声の区間の終わりの 2 階差の比が 1.5 以下 (位相の違う 2 つの声を 5 ms のつなぎで
/// 混ぜるので、(a) と上限を分ける)。 端から 20〜60 ms 離れた所を、作り直した声の基準にする。 条件は (a) から、端数が残らない 2 条件 (出力の長さが出力の周期の整数倍の条件) を除いたもの。
/// `BEFORE_EXTENSION_SHORT` の条件は、信号を延ばす前は 1.5 を超えていた。
#[test]
fn short_stretched_run_end_second_difference_is_within_1_5() {
    const LIMIT: f64 = 1.5;
    for &(.., before) in &BEFORE_EXTENSION_SHORT {
        assert!(
            before > LIMIT,
            "延ばす前の値 {before} が上限を超える条件だけを挙げる"
        );
    }
    let mut report = Report::default();
    let mut listed = 0;
    for hz in [80.0, 220.0] {
        let scene = scene(&run_end_voice(150, hz));
        // 端数が残らない条件は、短い音符では伸縮した部分に測る窓が取れず、補正が 1 セント未満であることを確かめられないので外す
        for case in run_end_cases()
            .iter()
            .filter(|case| case.hz == hz && !case.whole_cycles)
        {
            listed += usize::from(is_listed(&BEFORE_EXTENSION_SHORT, case));
            report.check(
                &format!(
                    "[P17 (b) {hz} Hz 比 {} {:+} セント k {}{}] 終わりの 2 階差の比",
                    case.ratio,
                    case.shift,
                    case.k,
                    if case.whole_cycles {
                        " 端数なし"
                    } else {
                        ""
                    }
                ),
                run_end_measure(&scene, case, (2_880, 960)),
                LIMIT,
                "倍",
            );
        }
    }
    assert_eq!(
        listed,
        BEFORE_EXTENSION_SHORT.len(),
        "表の条件がすべて測られる"
    );
    report.finish();
}

/// P17 (c): 音源がちょうど声の区間の終わりで終わる入力 (解析は元の長さの歌声で行い、音源を音符の終わりで切る) で、長さを変えた
/// 音符が panic せず、有限の値を返す (`render` が、出力が有限で時間を隙間なく覆うことを確かめる)。 音源の終わりより先は 0。
#[test]
fn a_source_that_ends_at_the_run_end_renders_finite_values_when_stretched() {
    for hz in [80.0, 220.0] {
        let mut scene = scene(&run_end_voice(500, hz));
        let note = scene.analyzed.phrases[0].notes()[0].clone();
        let source_end = note.src.end.0 as usize;
        scene.voice.left.truncate(source_end);
        scene.voice.right.truncate(source_end);
        let stretch_len = note.src.end.0 - note.src.start.0 - ONSET;
        for ratio in [0.8, 1.0, 1.2] {
            for shift in [-100.0, -700.0, -1_200.0, 200.0] {
                let out_len = (stretch_len as f64 * ratio).round() as u64;
                let phrases = edited(
                    &scene.analyzed.phrases,
                    &[(
                        0,
                        Edit {
                            len: Some(ONSET + out_len),
                            shift,
                            ..Edit::default()
                        },
                    )],
                );
                for stereo in [false, true] {
                    let rendered = render(&scene, stereo, &phrases);
                    assert_eq!(
                        rendered.samples.len(),
                        source_end * rendered.channels,
                        "{hz} Hz 比 {ratio} {shift:+} セント: 出力の長さ"
                    );
                }
            }
        }
    }
}

/// S8 の短い間の長さ (5 ms。 解析の 1 ホップで、つなぎの長さちょうど)。
const SHORT_GAP: u64 = 240;
/// 短い間の上限 (10 ms)。
const SHORT_GAP_LIMIT: u64 = 480;
/// S8 で音符 B を動かす量 (サンプル)。 どれも周期 240 の整数倍でなく、伸縮した音符の後ろに周期の端数が残る。
const SHORT_GAP_DELTAS: [i64; 4] = [89, 120, 1_000, -1_000];

/// S8 の歌声の母音 (200 Hz、300 ms)。
const SHORT_GAP_VOWEL: SungPart = SungPart::Vowel { ms: 300, hz: 200.0 };

/// 母音 A・B・C を 2 つの間で区切った歌声。
fn three_vowels(first: SungPart, second: SungPart) -> Vec<SungPart> {
    vec![
        SungPart::Silence(200),
        SungPart::Consonant(40),
        SHORT_GAP_VOWEL,
        first,
        SHORT_GAP_VOWEL,
        second,
        SHORT_GAP_VOWEL,
        SungPart::Silence(300),
    ]
}

/// S8 の 1 つの音の範囲。 音符 A・B・C の元音源の範囲と、どの間が短い間か。
struct ShortGapCase {
    label: String,
    scene: &'static Scene,
    notes: [Range<u64>; 3],
    /// 短い間の長さ。
    gap: u64,
    /// 短い間の区別。
    class: FrameClass,
    /// A と B の間が短い (偽なら長い)。
    front: bool,
    /// B と C の間が短い (偽なら長い)。
    back: bool,
}

/// 配置の名前と、A–B・B–C の間が短いか。 「前だけ」は試聴の 17 の形、「後ろだけ」は 15 の形。
const SHORT_GAP_PATTERNS: [(&str, bool, bool); 3] = [
    ("前だけ", true, false),
    ("後ろだけ", false, true),
    ("両方", true, true),
];

/// S8 の音の範囲。 解析は歌声ごとに 1 回で、2 つのテストが使い回す。
fn short_gap_cases() -> Vec<ShortGapCase> {
    static SCENES: OnceLock<Vec<Scene>> = OnceLock::new();
    let scenes = SCENES.get_or_init(|| {
        // 0 番は有声の間 (長い母音の途中を間にする)。 1〜3 番は無音の間、4〜6 番は無声の間 (前だけ・後ろだけ・両方)
        let mut scenes = vec![scene(&one_long_note())];
        // 無音は、音量を求める窓 (4 ホップ) がすべて静かになる 1 ホップが要るので、20 ms の静かな区間の 3 番目の
        // ホップを間にする
        for short in [SungPart::QuietGap(20), SungPart::Consonant(5)] {
            let long = SungPart::QuietGap(120);
            for (_, front, back) in SHORT_GAP_PATTERNS {
                scenes.push(scene(&three_vowels(
                    if front { short } else { long },
                    if back { short } else { long },
                )));
            }
        }
        scenes
    });
    let mut cases = Vec::new();
    // 有声の間: つなぎの長さちょうどと、その 1 フレーム先、短い間の上限ちょうど。 A・B・C の始まりは固定し、短い間は
    // 次の音符の始まりの手前に置く。 長い間は 4800
    for gap in [SHORT_GAP, 241, SHORT_GAP_LIMIT] {
        for (name, front, back) in SHORT_GAP_PATTERNS {
            let a_end = if front { 24_000 - gap } else { 19_200 };
            let b_end = if back { 36_000 - gap } else { 31_200 };
            cases.push(ShortGapCase {
                label: format!("有声 {gap} {name}"),
                scene: &scenes[0],
                notes: [11_520..a_end, 24_000..b_end, 36_000..49_920],
                gap,
                class: FrameClass::Voiced,
                front,
                back,
            });
        }
    }
    // 無音・無声の間: 音符は歌声の母音の部品。 無音の短い間は、静かな区間の中の 1 ホップで、区間の残りは両隣の音符に含める
    let kinds = [
        ("無音", FrameClass::Silence),
        ("無声", FrameClass::Unvoiced),
    ];
    for (kind, (kind_name, class)) in kinds.into_iter().enumerate() {
        for (pattern, (name, front, back)) in SHORT_GAP_PATTERNS.into_iter().enumerate() {
            let scene = &scenes[1 + kind * 3 + pattern];
            let part = |index: usize| {
                let range = &scene.voice.parts[index];
                range.start as u64..range.end as u64
            };
            let mut notes = [part(2), part(4), part(6)];
            if class == FrameClass::Silence {
                for (short, index) in [(front, 3), (back, 5)] {
                    if short {
                        let start = part(index).start + 2 * SHORT_GAP;
                        notes[(index - 3) / 2].end = start;
                        notes[(index - 1) / 2].start = start + SHORT_GAP;
                    }
                }
            }
            cases.push(ShortGapCase {
                label: format!("{kind_name} {SHORT_GAP} {name}"),
                scene,
                notes,
                gap: SHORT_GAP,
                class,
                front,
                back,
            });
        }
    }
    cases
}

/// `phrases` の最初の音符を複製して、元音源の範囲が `ranges` の音符の列を作る (`split_note` と同じく `src` と
/// `timing.base` を書く)。 `phrase_cuts` の番号の音符の手前でフレーズを分ける。
fn with_notes(
    phrases: &[Arc<Phrase>],
    ranges: &[Range<u64>],
    phrase_cuts: &[usize],
) -> Vec<Arc<Phrase>> {
    let template = phrases[0].notes()[0].clone();
    let mut groups: Vec<Vec<Note>> = vec![Vec::new()];
    for (index, range) in ranges.iter().enumerate() {
        if phrase_cuts.contains(&index) {
            groups.push(Vec::new());
        }
        let mut note = template.clone();
        note.id = vox_model::NoteId(template.id.0 + 1000 * index as u64);
        note.src = SourceRange {
            start: vox_model::SourceFrame(range.start),
            end: vox_model::SourceFrame(range.end),
        };
        note.timing.base = OutputSpan {
            start: vox_model::TrackFrame(i64::try_from(range.start).expect("収まる")),
            len: FrameCount(range.end - range.start),
        };
        groups.last_mut().expect("空でない").push(note);
    }
    groups
        .into_iter()
        .map(|notes| Arc::new(Phrase::new(notes).expect("順に並ぶ音符")))
        .collect()
}

/// `out` の `lag` だけ後ろの位置と `source[from..to]` で、ビットが違うサンプルの数。
fn mismatched_samples(out: &[f32], source: &[f32], from: usize, to: usize, lag: i64) -> usize {
    let start = usize::try_from(from as i64 + lag).expect("範囲の中");
    out[start..start + (to - from)]
        .iter()
        .zip(&source[from..to])
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count()
}

/// S8: 短い間を挟んで続く A・B・C の B を動かして、前後の母音を伸び縮みさせた音を確かめる。 `at_phrase_boundary` なら、
/// 短い間でフレーズを分ける。
///
/// 1. B と C の出だしの位置が、時間マップの位置から半周期 (200 Hz の 120 サンプル) 以内
/// 2. 短い間の前後の端と、C の伸縮の始まりの継ぎ目が、母音の中の値 (無声の間では、元の信号の同じ位置の値と大きい方) の
///    `SEAM_LIMIT` 倍以下。 無音・無声の間では、A の母音の終わりの手前も同じ
/// 3. B の全体と C の出だしが、元のサンプルを時間マップのずれで写したものとビット単位で同じ (端数が持ち越されない)
/// 4. 短い間の出力の長さがもとと同じ
/// 5. 短い間の、端数を戻すつなぎの最後のサンプルと、それより後ろが、時間マップの位置の元のサンプルとビット単位で同じ
fn check_short_gaps(at_phrase_boundary: bool) {
    let mut report = Report::default();
    for case in short_gap_cases() {
        let ShortGapCase {
            ref label,
            scene,
            ref notes,
            gap,
            class,
            front,
            back,
        } = case;
        let [a, b, c] = notes;
        // 短い間のフレームの区別が意図どおり
        let hop = u64::from(scene.analyzed.frames.hop());
        for (short, from, to) in [(front, a.end, b.start), (back, b.end, c.start)] {
            if !short {
                continue;
            }
            assert_eq!(to - from, gap, "[{label}] 短い間の長さ");
            for frame in from / hop..to.div_ceil(hop) {
                assert_eq!(
                    scene.analyzed.frames.class()[frame as usize],
                    class,
                    "[{label}] 間のフレーム {frame}"
                );
            }
        }
        let cuts: Vec<usize> = [(front, 1), (back, 2)]
            .into_iter()
            .filter_map(|(short, index)| (short && at_phrase_boundary).then_some(index))
            .collect();
        let split = with_notes(&scene.analyzed.phrases, notes, &cuts);
        assert_eq!(split.len(), cuts.len() + 1, "[{label}] フレーズの数");
        // 継ぎ目の基準にする、母音の中の 2 階差の最大。 母音 A の上げ下げを除いた範囲 (有声の場合は長い母音の中)
        let (vowel_start, vowel_end) = if class == FrameClass::Voiced {
            (VOWEL_START, VOWEL_END)
        } else {
            let part = &scene.voice.parts[2];
            (part.start, part.end)
        };
        let reference =
            largest_second_difference(&scene.voice.left[vowel_start + FADE..vowel_end - FADE]);
        for delta in SHORT_GAP_DELTAS {
            let case = format!("{label} 移動 {delta}");
            let phrases = edited(
                &split,
                &[(
                    1,
                    Edit {
                        start: delta,
                        ..Edit::default()
                    },
                )],
            );
            let rendered = render(scene, false, &phrases);
            // 出力の音符の範囲 (開始, 終わり)
            let spans: Vec<(i64, i64)> = phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .map(|note| {
                    let span = rendered.time_map.note(note.id).expect("音符がある").span;
                    let start = span.start.0;
                    (start, start + i64::try_from(span.len.0).expect("収まる"))
                })
                .collect();
            // 4. 短い間の出力の長さ
            let gap_len = i64::try_from(gap).expect("収まる");
            if front {
                assert_eq!(spans[1].0 - spans[0].1, gap_len, "[{case}] A の後ろの間");
            }
            if back {
                assert_eq!(spans[2].0 - spans[1].1, gap_len, "[{case}] B の後ろの間");
            }
            // 短い間の側の音符が伸び縮みし、長い間の側は間が吸収する
            let at = |position: u64| i64::try_from(position).expect("収まる");
            let a_delta = if front { delta } else { 0 };
            let c_delta = if back { delta } else { 0 };
            assert_eq!(
                spans,
                vec![
                    (at(a.start), at(a.end) + a_delta),
                    (at(b.start) + delta, at(b.end) + delta),
                    (at(c.start) + c_delta, at(c.end)),
                ],
                "[{case}] 時間マップの音符の範囲"
            );
            let out = &rendered.samples;
            let source = &scene.voice.left;
            // 1. 出だしの位置。 測る窓は音符の出だし (1:1 で写る部分) だけにする (直前は、前の音符の作り直した声の末尾と、
            // 端数を戻すつなぎで、別の編集の音。 B の位置そのものは、3 の B 全体のビット単位の一致が保証する)。 母音が続く
            // 場合は周期の整数倍のずれを区別できないので、探す範囲は 1 周期 (240) 未満にする
            for (name, src, shift) in [("B", b, delta), ("C", c, c_delta)] {
                let (measured, score) = measured_shift(
                    out,
                    source,
                    src.start as usize,
                    ONSET_LEN,
                    shift,
                    PERIOD_200 as i64 - 1,
                );
                assert!(score > 0.9, "[{case}] {name} の相関 {score}");
                report.check(
                    &format!("[S8 {case}] {name} の出だしの位置と時間マップの差の絶対値"),
                    (measured - shift).abs() as f64,
                    half_period(200.0) as f64,
                    "サンプル",
                );
            }
            // 2. 継ぎ目。 (名前, 出力の位置, その位置に写る元音源の位置)
            let mut seams = Vec::new();
            if front {
                seams.push(("A の後ろの間の頭", spans[0].1, a.end));
                seams.push(("A の後ろの間の終わり", spans[1].0, b.start));
            }
            if back {
                seams.push(("B の後ろの間の頭", spans[1].1, b.end));
                seams.push(("B の後ろの間の終わり", spans[2].0, c.start));
                let stretch = rendered
                    .time_map
                    .segments()
                    .iter()
                    .find(|segment| {
                        segment.kind == SegmentKind::VowelStretch
                            && segment.source.start.0 >= c.start
                    })
                    .expect("C が伸縮する");
                assert_eq!(
                    stretch.output.start.0,
                    spans[2].0 + ONSET as i64,
                    "[{case}] C の伸縮の始まり"
                );
                seams.push(("C の伸縮の始まり", stretch.output.start.0, c.start + ONSET));
            }
            for (name, position, src) in seams {
                // 間が無声の雑音なら、窓の中の元の信号そのものの 2 階差が母音より大きいので、元の信号の同じ位置の窓の値と
                // 大きい方を基準にする (有声の間では母音の値と同じ)。 無声の間の前後の端では、基準が子音の雑音で決まる
                // (母音の値の約 26 倍) ので、間の前後の母音の側の乱れは、この検査では見えない。 子音の雑音が早く出る性質は
                // docs/thoughts/2026-12-23-early-consonant-noise-at-stretch-end.md に記録している
                let around =
                    largest_second_difference(&source[src as usize - 480..src as usize + 480]);
                report.check(
                    &format!("[S8 {case}] {name} の 2 階差の最大 (元の信号の倍率)"),
                    seam_ratio_around(out, position as usize, reference.max(around)),
                    SEAM_LIMIT,
                    "倍",
                );
            }
            // 無音・無声の間では、作り直した母音の終わり近くの乱れを測る (声が途切れた所のつなぎは `time_render.rs` の
            // 単体テストが確かめる)。 測るのは間の始まりの 1200〜300 サンプル前で、直前の 300 サンプルは含めない
            if front && class != FrameClass::Voiced {
                let gap_start = spans[0].1 as usize;
                report.check(
                    &format!("[S8 {case}] A の母音の終わりの手前の 2 階差の最大 (母音の倍率)"),
                    f64::from(largest_second_difference(
                        &out[gap_start - 1_200..gap_start - 300],
                    )) / f64::from(reference),
                    SEAM_LIMIT,
                    "倍",
                );
            }
            // 短い間の、端数を戻すつなぎの最後のサンプルと、それより後ろは、時間マップの位置の元のサンプル。 つなぎは
            // 240 サンプル。 無声の間は、直前の子音とみなす間の半分を除いた 120 サンプル
            let window = if class == FrameClass::Unvoiced {
                120
            } else {
                240
            };
            for (short, name, gap_start, shift) in [
                (front, "A の後ろの間", a.end, delta),
                (back, "B の後ろの間", b.end, delta),
            ] {
                if !short {
                    continue;
                }
                report.check(
                    &format!("[S8 {case}] {name} のつなぎの後ろの元のサンプルと違うサンプル"),
                    mismatched_samples(
                        out,
                        source,
                        gap_start as usize + window - 1,
                        (gap_start + gap) as usize,
                        shift,
                    ) as f64,
                    0.0,
                    "個",
                );
            }
            // 3. 伸び縮みしない部分は元のサンプルをずらしたもの
            let c_onset = (c.start as usize, c.start as usize + ONSET as usize);
            for (name, (from, to), shift) in [
                ("B の全体", (b.start as usize, b.end as usize), delta),
                ("C の出だし", c_onset, c_delta),
            ] {
                report.check(
                    &format!("[S8 {case}] {name} の元のサンプルと違うサンプル"),
                    mismatched_samples(out, source, from, to, shift) as f64,
                    0.0,
                    "個",
                );
            }
        }
    }
    report.finish();
}

/// S8: 短い間がフレーズの中にある場合。
#[test]
fn notes_around_a_short_gap_stretch_without_a_seam_or_a_carry() {
    check_short_gaps(false);
}

/// S8: 短い間がフレーズの境にある場合も、同じ基準を満たす (計画の要素が違ってよいので、出力どうしは比べない)。
#[test]
fn a_short_gap_between_phrases_sounds_the_same_as_inside_a_phrase() {
    check_short_gaps(true);
}

/// S8 の掃引: 移動量 (周期 240 と互いに素な刻み) と、A の終わりの周期の中の位置 (30 サンプルおきの 8 通り) を振って、端数が
/// 0 の近くから半周期の近くまでのどの値でも、声の続く短い間の前の音符の終わりの継ぎ目が `SEAM_LIMIT` 以下。 配置は
/// 「前だけ」(B を動かして A を伸び縮みさせる)。
#[test]
fn the_end_of_a_voiced_gap_neighbor_has_no_seam_at_any_carry() {
    let cases = short_gap_cases();
    let scene = cases[0].scene;
    let reference =
        largest_second_difference(&scene.voice.left[VOWEL_START + FADE..VOWEL_END - FADE]);
    // 移動量 0 は A が伸び縮みしないので除く
    let deltas: Vec<i64> = (-2_000_i64..=2_000)
        .step_by(37)
        .filter(|&delta| delta != 0)
        .collect();
    let conditions: Vec<(u64, u64)> = [SHORT_GAP, 241, SHORT_GAP_LIMIT]
        .into_iter()
        .flat_map(|gap| (0..8).map(move |position| (gap, position * 30)))
        .collect();
    // 1 条件の結果。 rayon のスレッドの中で assert すると、落ちたときの文が出ないことがあるので、前提もここに含める
    struct Swept {
        case: String,
        delta: i64,
        b_shift: i64,
        a_end: i64,
        expected_a_end: i64,
        /// A の終わりの継ぎ目の比。
        ratio: f64,
    }
    let results: Vec<Swept> = conditions
        .par_iter()
        .flat_map_iter(|&(gap, offset)| {
            let a_end = 24_000 - gap + offset;
            let b_start = 24_000 + offset;
            let split = with_notes(
                &scene.analyzed.phrases,
                &[11_520..a_end, b_start..31_200, 36_000..49_920],
                &[],
            );
            deltas.iter().map(move |&delta| {
                let phrases = edited(
                    &split,
                    &[(
                        1,
                        Edit {
                            start: delta,
                            ..Edit::default()
                        },
                    )],
                );
                let rendered = render(scene, false, &phrases);
                let a = rendered
                    .time_map
                    .note(phrases[0].notes()[0].id)
                    .expect("音符がある")
                    .span;
                let end = a_end as i64 + delta;
                Swept {
                    case: format!("間 {gap} 位置 +{offset} 移動 {delta}"),
                    delta,
                    b_shift: rendered.note_shift(&phrases, 1),
                    a_end: a.start.0 + a.len.0 as i64,
                    expected_a_end: end,
                    ratio: seam_ratio_around(&rendered.samples, end as usize, reference),
                }
            })
        })
        .collect();
    for result in &results {
        let case = &result.case;
        assert_eq!(result.b_shift, result.delta, "[{case}] B のずれ");
        // A が B と同じだけ伸び縮みして、短い間の長さは変わらない
        assert_eq!(result.a_end, result.expected_a_end, "[{case}] A の終わり");
    }
    let largest = results
        .iter()
        .map(|result| result.ratio)
        .fold(0.0, f64::max);
    println!(
        "[S8 掃引] A の終わりの継ぎ目の比の最大 {largest:.4} 倍 ({} 条件)",
        results.len()
    );
    let failures: Vec<String> = results
        .iter()
        .filter(|result| result.ratio > SEAM_LIMIT || result.ratio.is_nan())
        .map(|result| format!("[{}] {:.3} 倍", result.case, result.ratio))
        .collect();
    assert!(
        failures.is_empty(),
        "A の終わりの継ぎ目が基準 {SEAM_LIMIT} 倍を超えた ({} / {} 条件): {failures:?}",
        failures.len(),
        results.len()
    );
}

/// f169 の歌声: 無音 200 ms・子音 40 ms・母音 400 ms 200 Hz・40 ms 180 Hz (音高の谷)・400 ms 200 Hz・無音 300 ms。
/// 母音は 1 つの息で歌い、11520 から 51840 まで。 谷の部品は [30720, 32640)。
fn dipped_vowel() -> Vec<SungPart> {
    vec![
        SungPart::Silence(200),
        SungPart::Consonant(40),
        SungPart::Vowel { ms: 400, hz: 200.0 },
        SungPart::Vowel { ms: 40, hz: 180.0 },
        SungPart::Vowel { ms: 400, hz: 200.0 },
        SungPart::Silence(300),
    ]
}

/// `dipped_vowel` の解析。 1 回だけ行い、f169 のテストが使い回す。
fn dipped_scene() -> &'static Scene {
    static SCENE: OnceLock<Scene> = OnceLock::new();
    SCENE.get_or_init(|| scene(&dipped_vowel()))
}

/// くっついた境 (谷の部品の終わり)。
const DIP_BOUNDARY: u64 = 32_640;
/// 谷の手前の音符 A と、後ろの音符 B の元音源の範囲。
const DIP_A: Range<u64> = 11_520..DIP_BOUNDARY;
const DIP_B: Range<u64> = DIP_BOUNDARY..51_840;
/// A の伸ばし部分の始まり (A の始まりから出だし 50 ms の後)。
const DIP_STRETCH_START: u64 = 13_920;
/// A の伸ばし部分のもとの長さ。
const DIP_VOWEL_LEN: i64 = 18_720;
/// 残す母音の長さ (50 ms)。
const DIP_VOWEL_KEEP: i64 = 2_400;
/// 音高の変化量のつなぎの長さ (境の前後 50 ms)。
const DIP_BLEND: u64 = 2_400;
/// (A の移調, B の移調)。 A だけ・B だけ・両方を、上げる向きと下げる向きで。
const DIP_SHIFTS: [(f64, f64); 6] = [
    (200.0, 0.0),
    (0.0, 200.0),
    (200.0, 200.0),
    (-700.0, 0.0),
    (0.0, -700.0),
    (-700.0, -700.0),
];

/// 有声の子音を探さない時間マップの数値の組。
fn without_consonant() -> TimeMapParams {
    TimeMapParams {
        voiced_consonant_max_ms: 0,
        ..TimeMapParams::default()
    }
}

/// B を動かす量。 端数が半周期の近く (周期 240 の倍数 + 119・120・121) のものを、`periods` の倍数について、
/// 伸ばす向きと縮める向きで加える。 `step` 刻みの掃引は、伸ばす側が 89 から 12000 まで、縮める側が A の最短の長さ
/// (4800。 移動量 −16320) に達する手前まで。
fn dip_deltas(step: usize, periods: &[i64]) -> Vec<i64> {
    let mut deltas: Vec<i64> = (89_i64..=12_000).step_by(step).collect();
    deltas.extend((89_i64..16_320).step_by(step).map(|delta| -delta));
    for period in periods {
        for rest in [119, 120, 121] {
            let delta = 240 * period + rest;
            deltas.extend([delta, -delta]);
        }
    }
    deltas
}

/// 母音の伸縮の区分 (1 つだけ) の元音源の範囲。
fn stretched_source(rendered: &Rendered) -> Range<u64> {
    let stretches: Vec<Range<u64>> = rendered
        .time_map
        .segments()
        .iter()
        .filter(|segment| segment.kind == SegmentKind::VowelStretch)
        .map(|segment| segment.source.start.0..segment.source.end.0)
        .collect();
    assert_eq!(stretches.len(), 1, "母音の伸縮の区分は A の 1 つ");
    stretches[0].clone()
}

/// 有声の子音とみなす部分の長さを、B を後ろへ動かした時間マップの区分から読む。 子音が見つからないままテストが
/// 通らないように、長さが 720 (15 ms) から 3840 (80 ms) にあり、上限 0 の区分と違うことを確かめる。
fn found_consonant(scene: &Scene, split: &[Arc<Phrase>]) -> u64 {
    let phrases = edited(
        split,
        &[(
            1,
            Edit {
                start: 4_000,
                ..Edit::default()
            },
        )],
    );
    let found = render(scene, false, &phrases);
    let without = render_with(scene, false, &phrases, &without_consonant());
    assert_ne!(
        found.time_map.segments(),
        without.time_map.segments(),
        "上限 0 と区分が違う"
    );
    assert_eq!(
        stretched_source(&without),
        DIP_STRETCH_START..DIP_BOUNDARY,
        "上限 0 では A の伸ばし部分の全体が伸縮する"
    );
    let len = DIP_BOUNDARY - stretched_source(&found).end;
    println!("有声の子音とみなす部分の長さ: {len}");
    assert!((720..=3_840).contains(&len), "子音の長さ {len}");
    len
}

/// B を `delta` 動かしたときに 1:1 で写る長さ。 母音を `DIP_VOWEL_KEEP` 残すことを、子音の全体を 1:1 にすることより
/// 優先する。
fn kept_consonant(consonant: u64, delta: i64) -> u64 {
    let room = DIP_VOWEL_LEN.min(DIP_VOWEL_LEN + delta) - DIP_VOWEL_KEEP;
    consonant.min(u64::try_from(room).unwrap_or(0))
}

/// 元音源の位置 `position` が写る出力の位置。 時間マップの区分の中は直線。
fn output_of(time_map: &TimeMap, position: u64) -> usize {
    let segment = time_map
        .segments()
        .iter()
        .find(|segment| (segment.source.start.0..segment.source.end.0).contains(&position))
        .expect("区分が覆う");
    let into = (position - segment.source.start.0) * segment.output.len.0
        / (segment.source.end.0 - segment.source.start.0);
    usize::try_from(segment.output.start.0).expect("負でない") + into as usize
}

/// 出力の `span` が、元のサンプルを 1 つのずれで写したものとビット単位で同じになるずれ。 `center` に近い順に
/// `center ± radius` を調べる。
fn exact_lag(
    out: &[f32],
    source: &[f32],
    span: Range<usize>,
    center: i64,
    radius: i64,
) -> Option<i64> {
    (0..=radius)
        .flat_map(|distance| [center + distance, center - distance])
        .find(|&lag| {
            let from = usize::try_from(span.start as i64 - lag).expect("範囲の中");
            out[span.clone()]
                .iter()
                .zip(&source[from..from + span.len()])
                .all(|(a, b)| a.to_bits() == b.to_bits())
        })
}

/// f169 の 1 条件の測定の結果。 rayon のスレッドの中で assert すると、落ちたときの文が出ないことがあるので、
/// 測るだけにして `check_dips` でまとめて判定する。
struct Dip {
    label: String,
    /// 母音の伸縮の区分の元音源の範囲と、期待する範囲。
    stretch: Range<u64>,
    expected_stretch: Range<u64>,
    /// 母音の伸縮の区分の出力の終わり (子音の始まりは、時間マップで `delta` だけ後ろに写る)。
    stretch_end: usize,
    /// 時間マップが B に与えたずれと、指定した移動量。
    b_shift: i64,
    delta: i64,
    /// 継ぎ目の名前と、基準の値に対する 2 階差の最大の倍率。
    seams: Vec<(&'static str, f64)>,
    /// B の始まりの実際の位置と時間マップの位置の差。 測れなければ `None`。
    off: Option<i64>,
    /// 位置の基準 (B の出力の音高の半周期)。
    half: i64,
}

/// 測定の結果をまとめて判定する。 区分と B のずれはすぐに確かめ、継ぎ目と位置は超えた条件をすべて挙げる。
fn check_dips(name: &str, results: &[Dip]) {
    let mut failures = Vec::new();
    let mut largest: Vec<(&str, f64)> = Vec::new();
    for result in results {
        let label = &result.label;
        assert_eq!(result.b_shift, result.delta, "[{label}] B のずれ");
        assert_eq!(
            result.stretch, result.expected_stretch,
            "[{label}] 母音の伸縮の区分"
        );
        assert_eq!(
            result.stretch_end as i64,
            result.expected_stretch.end as i64 + result.delta,
            "[{label}] 母音の伸縮の区分の出力の終わり"
        );
        for &(seam, ratio) in &result.seams {
            match largest.iter_mut().find(|(known, _)| *known == seam) {
                Some(entry) => entry.1 = entry.1.max(ratio),
                None => largest.push((seam, ratio)),
            }
            if ratio > SEAM_LIMIT || ratio.is_nan() {
                failures.push(format!("[{label}] {seam}: {ratio:.3} 倍"));
            }
        }
        match result.off {
            Some(off) if off.abs() <= result.half => {}
            Some(off) => failures.push(format!(
                "[{label}] B の始まりの位置の差 {off} (基準 {})",
                result.half
            )),
            None => failures.push(format!(
                "[{label}] 子音と B の出だしが、どのずれでも元のサンプルと一致しない"
            )),
        }
    }
    let off = results
        .iter()
        .filter_map(|result| result.off.map(i64::abs))
        .max();
    println!(
        "[{name}] {} 条件、継ぎ目の比の最大 {largest:.4?}、B の始まりの位置の差の最大 {off:?}",
        results.len()
    );
    assert!(
        failures.is_empty(),
        "[{name}] 基準を満たさない ({} 件 / {} 条件): {failures:?}",
        failures.len(),
        results.len()
    );
}

/// 移調なしで B を `delta` 動かした条件を測る。 `consonant` は有声の子音とみなす部分の長さ (子音のない終わりは 0)。
/// 継ぎ目は、伸縮の終わり (子音の始まり) と B の始まり。 位置は、子音と B の出だし (50 ms) の全体が、元のサンプルを
/// 1 つのずれで写したものとビット単位で同じになる、そのずれで測る。
fn measure_moved(
    scene: &Scene,
    split: &[Arc<Phrase>],
    consonant: u64,
    delta: i64,
    map_params: &TimeMapParams,
    label: &str,
) -> Dip {
    let phrases = edited(
        split,
        &[(
            1,
            Edit {
                start: delta,
                ..Edit::default()
            },
        )],
    );
    let rendered = render_with(scene, false, &phrases, map_params);
    let consonant_start = DIP_BOUNDARY - kept_consonant(consonant, delta);
    // 元の声の母音の中 (上げ下げを除く。 谷を含む) の 2 階差の最大
    let reference = largest_second_difference(
        &scene.voice.left[DIP_A.start as usize + FADE..DIP_B.end as usize - FADE],
    );
    let out_of = |position: u64| usize::try_from(position as i64 + delta).expect("範囲の中");
    let span = out_of(consonant_start)..out_of(DIP_BOUNDARY + ONSET);
    let lag = exact_lag(
        &rendered.samples,
        &scene.voice.left,
        span,
        delta,
        PERIOD_200 as i64 - 1,
    );
    Dip {
        label: format!("{label} 移動 {delta}"),
        stretch: stretched_source(&rendered),
        expected_stretch: DIP_STRETCH_START..consonant_start,
        stretch_end: rendered.stretch_span().1,
        b_shift: rendered.note_shift(&phrases, 1),
        delta,
        seams: if consonant_start == DIP_BOUNDARY {
            vec![("伸縮の終わり", DIP_BOUNDARY)]
        } else {
            vec![
                ("子音の始まり", consonant_start),
                ("B の始まり", DIP_BOUNDARY),
            ]
        }
        .into_iter()
        .map(|(seam, position)| {
            (
                seam,
                seam_ratio_around(&rendered.samples, out_of(position), reference),
            )
        })
        .collect(),
        off: lag.map(|lag| lag - delta),
        half: half_period(200.0),
    }
}

/// 長さ `period` の窓の RMS を 1 サンプルずつずらして並べた包絡の、`range` の位置の値。 窓の中央が位置に当たる。
fn envelope(samples: &[f32], range: Range<usize>, period: usize) -> Vec<f64> {
    range
        .map(|at| {
            let from = at - period / 2;
            let energy: f64 = samples[from..from + period]
                .iter()
                .map(|x| f64::from(*x).powi(2))
                .sum();
            (energy / period as f64).sqrt()
        })
        .collect()
}

/// `source` の音の終わり `end` の下げ (`FADE`) の包絡に、`out` の包絡が最も合うずれ。 `center` の前後 2 周期を探す。
/// 移調して作り直した声は、波形では周期の整数倍のずれを区別できないので、位置は周期に依らない下げの形で測る。
/// 移調で音量が変わるので、包絡の大きさの違いは除いて (正規化した内積で) 比べる。
fn fade_out_shift(out: &[f32], source: &[f32], end: usize, center: i64, period: usize) -> i64 {
    let range = end - FADE - period..end + period;
    let reference = envelope(source, range.clone(), period);
    let radius = 2 * period;
    let low = usize::try_from(range.start as i64 + center).expect("範囲の中") - radius;
    let found = envelope(out, low..low + range.len() + 2 * radius, period);
    let energy: f64 = reference.iter().map(|x| x * x).sum();
    let similarity = |offset: usize| -> f64 {
        let part = &found[offset..offset + range.len()];
        let cross: f64 = part.iter().zip(&reference).map(|(a, b)| a * b).sum();
        let power: f64 = part.iter().map(|x| x * x).sum();
        cross / (power * energy).sqrt().max(1e-12)
    };
    let best = (0..=2 * radius)
        .max_by(|&a, &b| similarity(a).total_cmp(&similarity(b)))
        .expect("候補がある");
    center - radius as i64 + best as i64
}

/// B を `delta` 動かし、A と B を `(a_shift, b_shift)` 移調した条件を測る。 継ぎ目は、子音の始まり・B の始まり・音高の
/// 変化量のつなぎの両端。 位置は、B の終わりの下げの包絡が元の声の下げと合うずれで測る (B は長さが変わらないので、
/// B 全体が同じだけ動く)。
fn measure_shifted(
    scene: &Scene,
    split: &[Arc<Phrase>],
    consonant: u64,
    delta: i64,
    (a_shift, b_shift): (f64, f64),
    label: &str,
) -> Dip {
    let phrases = edited(
        split,
        &[
            (
                0,
                Edit {
                    shift: a_shift,
                    ..Edit::default()
                },
            ),
            (
                1,
                Edit {
                    start: delta,
                    shift: b_shift,
                    ..Edit::default()
                },
            ),
        ],
    );
    let rendered = render(scene, false, &phrases);
    let consonant_start = DIP_BOUNDARY - kept_consonant(consonant, delta);
    let original = largest_second_difference(
        &scene.voice.left[DIP_A.start as usize + FADE..DIP_B.end as usize - FADE],
    );
    let reference = seam_reference(original, a_shift)
        .max(seam_reference(original, b_shift))
        .max(original);
    let out_hz = 200.0 * (b_shift / 1200.0).exp2();
    let lag = fade_out_shift(
        &rendered.samples,
        &scene.voice.left,
        DIP_B.end as usize,
        delta,
        (f64::from(RATE) / out_hz).round() as usize,
    );
    Dip {
        label: format!("{label} 移調 {a_shift}/{b_shift} 移動 {delta}"),
        stretch: stretched_source(&rendered),
        expected_stretch: DIP_STRETCH_START..consonant_start,
        stretch_end: rendered.stretch_span().1,
        b_shift: rendered.note_shift(&phrases, 1),
        delta,
        seams: [
            ("子音の始まり", consonant_start),
            ("B の始まり", DIP_BOUNDARY),
            ("つなぎの始まり", DIP_BOUNDARY - DIP_BLEND),
            ("つなぎの終わり", DIP_BOUNDARY + DIP_BLEND),
        ]
        .into_iter()
        .map(|(seam, position)| {
            let at = output_of(&rendered.time_map, position);
            (seam, seam_ratio_around(&rendered.samples, at, reference))
        })
        .collect(),
        off: Some(lag - delta),
        half: half_period(out_hz),
    }
}

/// C7: 谷のある境で B を動かして A を伸び縮みさせる。 子音の始まりと B の始まりに継ぎ目がなく、B の始まりが時間
/// マップの位置から半周期以内で、子音と B の出だしが 1 つのずれで写した元のサンプルとビット単位で同じ。
#[test]
fn a_voiced_consonant_moves_with_the_next_note_without_a_seam() {
    let scene = dipped_scene();
    let split = with_notes(&scene.analyzed.phrases, &[DIP_A, DIP_B], &[]);
    let consonant = found_consonant(scene, &split);
    let mut deltas = dip_deltas(331, &[0, 4, 20, 40]);
    // 縮める側は、浅い縮め方の不合格を通り抜けないよう 100 刻みにする。 -5459 と -10779 は 100 刻みで当たらないので
    // 足す。 -16319 は、A の最短の長さ (移動量 -16320) に達する手前
    deltas.extend((89_i64..16_320).step_by(100).map(|delta| -delta));
    deltas.extend([-5_459, -10_779, -16_319]);
    deltas.sort_unstable();
    deltas.dedup();
    let params = TimeMapParams::default();
    let results: Vec<Dip> = deltas
        .par_iter()
        .map(|&delta| measure_moved(scene, &split, consonant, delta, &params, "移調なし"))
        .collect();
    check_dips("C7 移調なし", &results);
}

/// C7: 有声の子音のない終わり (上限 0) でも、母音を大きく縮めた伸縮の終わりに継ぎ目がない。
#[test]
fn the_end_of_a_strongly_shortened_vowel_has_no_seam() {
    let scene = dipped_scene();
    let split = with_notes(&scene.analyzed.phrases, &[DIP_A, DIP_B], &[]);
    let mut deltas: Vec<i64> = (10_000_i64..16_320)
        .step_by(100)
        .map(|delta| -delta)
        .collect();
    deltas.extend([-10_059, -13_449, -16_319]);
    let params = without_consonant();
    let results: Vec<Dip> = deltas
        .par_iter()
        .map(|&delta| measure_moved(scene, &split, 0, delta, &params, "上限 0"))
        .collect();
    check_dips("C7 上限 0 の終わり", &results);
}

/// 移調を合わせる条件の `((A の移調, B の移調), B を動かす量)`。
fn shifted_conditions() -> Vec<((f64, f64), i64)> {
    DIP_SHIFTS
        .into_iter()
        .flat_map(|shifts| {
            // -16319 は、A の最短の長さ (移動量 -16320) になる手前
            dip_deltas(993, &[4, 40])
                .into_iter()
                .chain([-16_319])
                .map(move |delta| (shifts, delta))
        })
        .collect()
}

/// C7: 音高の補正を合わせても、継ぎ目と位置の基準を満たす。
#[test]
fn a_voiced_consonant_with_pitch_correction_has_no_seam() {
    let scene = dipped_scene();
    let split = with_notes(&scene.analyzed.phrases, &[DIP_A, DIP_B], &[]);
    let consonant = found_consonant(scene, &split);
    let results: Vec<Dip> = shifted_conditions()
        .par_iter()
        .map(|&(shifts, delta)| {
            measure_shifted(scene, &split, consonant, delta, shifts, "移調あり")
        })
        .collect();
    check_dips("C7 移調あり", &results);
}

/// C7: 境がフレーズの境でも、同じフレーズの中の音とビット単位で同じか、同じでなければ同じ継ぎ目と位置の基準を満たす。
#[test]
fn a_voiced_consonant_across_a_phrase_boundary_sounds_the_same() {
    let scene = dipped_scene();
    let inside = with_notes(&scene.analyzed.phrases, &[DIP_A, DIP_B], &[]);
    let across = with_notes(&scene.analyzed.phrases, &[DIP_A, DIP_B], &[1]);
    assert_eq!(across.len(), 2, "フレーズの数");
    let consonant = found_consonant(scene, &across);
    let conditions: Vec<((f64, f64), i64)> = dip_deltas(331, &[0, 4, 20, 40])
        .into_iter()
        .map(|delta| ((0.0, 0.0), delta))
        .chain(shifted_conditions())
        .collect();
    let results: Vec<Option<Dip>> = conditions
        .par_iter()
        .map(|&(shifts, delta)| {
            let edit = |phrases: &[Arc<Phrase>]| {
                edited(
                    phrases,
                    &[
                        (
                            0,
                            Edit {
                                shift: shifts.0,
                                ..Edit::default()
                            },
                        ),
                        (
                            1,
                            Edit {
                                start: delta,
                                shift: shifts.1,
                                ..Edit::default()
                            },
                        ),
                    ],
                )
            };
            let one = render(scene, false, &edit(&inside));
            let two = render(scene, false, &edit(&across));
            if bits(&one.samples) == bits(&two.samples) {
                return None;
            }
            Some(if shifts == (0.0, 0.0) {
                measure_moved(
                    scene,
                    &across,
                    consonant,
                    delta,
                    &TimeMapParams::default(),
                    "フレーズの境",
                )
            } else {
                measure_shifted(scene, &across, consonant, delta, shifts, "フレーズの境")
            })
        })
        .collect();
    let different: Vec<Dip> = results.into_iter().flatten().collect();
    println!(
        "[C7 フレーズの境] {} 条件のうち、同じフレーズの音と違うもの {}",
        conditions.len(),
        different.len()
    );
    check_dips("C7 フレーズの境", &different);
}

/// C6: 時間の編集がない、全音符を同じ量だけ動かした、短い間を挟む、のどれでも、区分も音も上限 0 とビット単位で同じ。
#[test]
fn the_limit_does_not_change_unaffected_audio() {
    let scene = dipped_scene();
    let touching = with_notes(&scene.analyzed.phrases, &[DIP_A, DIP_B], &[]);
    // この歌声のくっついた境では子音が見つかる (見つからなければ、下の比較は何も確かめない)
    found_consonant(scene, &touching);
    // 間は 1 ホップ (5 ms)。 谷はくっついた境の場合と同じ所にある
    let gapped = with_notes(
        &scene.analyzed.phrases,
        &[DIP_A.start..DIP_BOUNDARY - SHORT_GAP, DIP_B],
        &[],
    );
    let moved = |start, shift| Edit {
        start,
        shift,
        ..Edit::default()
    };
    let mut conditions: Vec<(String, Vec<Arc<Phrase>>)> = vec![
        ("時間の編集がない".to_string(), touching.clone()),
        (
            "時間の編集がなく移調だけ".to_string(),
            edited(&touching, &[(0, moved(0, 200.0))]),
        ),
    ];
    for delta in [89_i64, 1_000, 4_000, -1_000, -4_000] {
        conditions.push((
            format!("全音符を {delta} 動かす"),
            edited(&touching, &[(0, moved(delta, 0.0)), (1, moved(delta, 0.0))]),
        ));
        conditions.push((
            format!("全音符を {delta} 動かして移調"),
            edited(
                &touching,
                &[(0, moved(delta, 200.0)), (1, moved(delta, 0.0))],
            ),
        ));
        conditions.push((
            format!("短い間を挟んで B を {delta} 動かす"),
            edited(&gapped, &[(1, moved(delta, 0.0))]),
        ));
    }
    for (label, phrases) in &conditions {
        let default = render(scene, false, phrases);
        let without = render_with(scene, false, phrases, &without_consonant());
        if label.starts_with("短い間") {
            assert_eq!(
                stretched_source(&default),
                DIP_STRETCH_START..DIP_BOUNDARY - SHORT_GAP,
                "[{label}] A が伸縮する"
            );
        }
        assert_eq!(
            default.time_map.segments(),
            without.time_map.segments(),
            "[{label}] 区分"
        );
        assert_eq!(
            bits(&default.samples),
            bits(&without.samples),
            "[{label}] 音"
        );
    }
}
