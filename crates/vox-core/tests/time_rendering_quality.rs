//! 時間を変えるレンダリング (f113 の検証項目 V1・V3・V5・V6) の品質テスト。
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

use std::sync::Arc;

use vox_testkit::formant_voice;

use common::quality::{
    F0_LIMIT, RATE, Report, SEAM_LIMIT, cents_of, envelope_excess_limit, envelope_rms,
    f0_error_median, hz_of, ideal_envelope_rms, judged_frames, largest_second_difference,
    measured_period,
};
use common::sung::{Analyzed, FADE_MS, MemorySource, SungPart, SungVoice, analyze, sung_voice};
use vox_model::{
    Cents, FrameCount, Note, OutputSpan, Phrase, SegmentKind, SourceRange, TimeMap, TimeMapInput,
    TimeMapParams, resolve_time_map,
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
        params: &TimeMapParams::default(),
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
    assert!(count > 10, "自己相関で測った窓が少ない: {count}");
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
/// パルスの形が元と違うので、移調後の音高の合成した母音の値を使う。
fn seam_reference(original: f32, shift: f64) -> f32 {
    if shift == 0.0 {
        return original;
    }
    let target_cents = cents_of(200.0) + shift;
    let shifted = formant_voice(RATE, 38_400, |_| target_cents, |_| 1.0);
    largest_second_difference(&shifted.samples[FADE..38_400 - FADE])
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
                count += 1;
                if ratio > SEAM_LIMIT {
                    failures.push(format!("[{}] {edge}: {ratio:.3} 倍", stretch.label));
                }
            }
        }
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
            count += 1;
            if ratio > SEAM_LIMIT {
                failures.push(format!("[移調 {shift} セント 延長 {extra}] {ratio:.3} 倍"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "音符の境の継ぎ目が基準 {SEAM_LIMIT} 倍を超えた ({} / {count} 条件): {failures:?}",
        failures.len()
    );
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

/// V6: 端数が残る伸縮 (A を周期の端数だけ長くし、B を同じ量だけ後ろへ動かす) の後、声が途切れた後と、間 (短い間を含む) の後の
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
