//! まとめて動かした音符の音と境目のテスト (f119 の P12・P13) と、操作の計画の速さの計測。
//!
//! `Session::plan_timing` → `TimingPlan::step` → `Session::apply` で音符を動かし、再生の列から取り出した音を、
//! 元のサンプルをずらしたものとビット単位で比べる。 音源は、1 つのフォルマントの母音 (220 Hz) を音符の下に置き、
//! ほかは雑音にする。
//!
//! 曲は、選ばない前の音符 P、選ぶ音符 S1・S2・S3、選ばない後ろの音符 N の 5 つ。 S1 と S2 はくっついていて、S2 と
//! S3 の間 (`inner`) と、P と S1 の間 (`Front`)、S3 と N の間 (`Rear`) を場面で変える。

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vox_model::{
    AnalysisFrames, FrameClass, FrameCount, Linear, LinearSpan, Note, NoteId, OutputSpan, Phrase,
    PlacementSolver, TimeMap, TimeMapInput, TimeMapParams, TrackFrame, TrackId, resolve_time_map,
};
use vox_testkit::{formant_voice, noise, wav_f32};

use crate::Cents;
use crate::null_tests::Loaded;
use crate::render_playback_tests::{PITCH, RATE, Rig, note, raise};
use crate::test_support::TempDir;
use crate::timed_playback_tests::count_calls;
use crate::timing_plan::{TimingEdit, plan_timing};

const HOP: usize = 240;
/// S1・S2・S3 の長さ。 最短の長さ (出だし 50 ms + 残す母音 50 ms = 4800) より長い。
const SELECTED_LEN: usize = 6_000;
/// P と N の長さ。
const PREVIOUS_LEN: usize = 9_600;
const NEXT_LEN: usize = 7_200;
/// これ以上の間で、次のフレーズにする (100 ms)。
const PHRASE_GAP: usize = 4_800;
/// 短い間の上限 (10 ms)。 これ以下の間は、母音が続く (有声のまま) ことにする。
const SHORT_GAP: usize = 480;
/// つなぎの長さ (5 ms)。 周期の端数を戻す所の長さ。
const JOINT: usize = 240;
/// 音高を変えた隣の音符から、つなぎが入る長さ (50 ms)。
const PITCH_JOINT: usize = 2_400;
/// 母音の周期 (48000 / 220 = 218.18 フレーム) の半分。 周期の端数はこの範囲に収まる。
const HALF_PERIOD: i64 = 109;
/// 前へと後ろへ、← / → の量 (10 ms) と、それより大きい量。
const DELTAS: [i64; 4] = [-1_200, -480, 480, 1_200];

const P: u64 = 1;
const SELECTED: [u64; 3] = [2, 3, 4];
const N: u64 = 5;

/// P と S1 の間。 f119 の P12 のずれの量の表の行を決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Front {
    /// 同じフレーズの中の、短い間より長い間 (50 ms)。 間で足りない分は P が縮む。
    LongGap,
    /// 短い間 (10 ms)。 P が伸び縮みする。
    ShortGap,
    /// くっついていて、P が伸び縮みする。 周期の端数 r が S1 以降に持ち越される。
    Glued,
    /// S1・S2・S3 だけで 1 つのフレーズ (前後は 200 ms の間)。
    WholePhrase,
}

impl Front {
    const ALL: [Front; 4] = [
        Front::LongGap,
        Front::ShortGap,
        Front::Glued,
        Front::WholePhrase,
    ];

    fn gap(self) -> usize {
        match self {
            Front::LongGap => 2_400,
            Front::ShortGap => SHORT_GAP,
            Front::Glued => 0,
            Front::WholePhrase => 9_600,
        }
    }
}

/// S3 と N の間。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rear {
    /// 200 ms の間。 間で吸収する。
    LongGap,
    /// くっついていて、N が伸び縮みする。
    Glued,
    /// 100 ms の間。 縮められるのは 2040 フレームまでで、それより後ろへ動かすと S3 が縮む。
    Tight,
}

impl Rear {
    fn gap(self) -> usize {
        match self {
            Rear::LongGap => 9_600,
            Rear::Glued => 0,
            Rear::Tight => 4_800,
        }
    }
}

/// 曲の 1 つの場面。 `notes` は (識別子, 始まり, 終わり)。
struct Scene {
    notes: [(u64, usize, usize); 5],
    samples: Vec<f32>,
    marks: Vec<u64>,
    frames: AnalysisFrames,
    rear: Rear,
}

impl Scene {
    fn new(front: Front, inner: usize, rear: Rear) -> Scene {
        Scene::with_breath(front, inner, rear, 0)
    }

    /// S2 の頭の `breath` フレーム (ホップの倍数) で声が途切れる場面。 そこは雑音・無声で、ピッチマークを置かない。
    fn with_breath(front: Front, inner: usize, rear: Rear, breath: usize) -> Scene {
        let mut notes = [(0, 0, 0); 5];
        let mut at = 4_800;
        let specs = [
            (P, 0, PREVIOUS_LEN),
            (SELECTED[0], front.gap(), SELECTED_LEN),
            (SELECTED[1], 0, SELECTED_LEN),
            (SELECTED[2], inner, SELECTED_LEN),
            (N, rear.gap(), NEXT_LEN),
        ];
        for (slot, (id, gap, len)) in notes.iter_mut().zip(specs) {
            *slot = (id, at + gap, at + gap + len);
            at += gap + len;
        }
        let total = (at + 9_600).next_multiple_of(HOP);

        // 母音は、短い間以下でつながる音符の続きごとに 1 つ。
        let mut runs: Vec<Range<usize>> = Vec::new();
        for &(_, start, end) in &notes {
            match runs.last_mut() {
                Some(run) if start - run.end <= SHORT_GAP => run.end = end,
                _ => runs.push(start..end),
            }
        }
        let mut samples = noise(1, 0.2, total);
        let mut marks = Vec::new();
        for run in &runs {
            let vowel = formant_voice(RATE, run.len(), |_| PITCH, |_| 1.0);
            samples[run.clone()].copy_from_slice(&vowel.samples);
            marks.extend(
                vowel
                    .cycle_starts
                    .iter()
                    .map(|cycle| (cycle + run.start) as u64),
            );
        }
        let second_start = notes[2].1;
        let silent = second_start..second_start + breath;
        samples[silent.clone()].copy_from_slice(&noise(2, 0.2, breath));
        marks.retain(|&mark| !silent.contains(&(mark as usize)));
        let class: Vec<FrameClass> = (0..total / HOP)
            .map(|frame| {
                let at = frame * HOP;
                if !silent.contains(&at) && runs.iter().any(|run| run.contains(&at)) {
                    FrameClass::Voiced
                } else {
                    FrameClass::Unvoiced
                }
            })
            .collect();
        let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
        let len = class.len();
        let frames = AnalysisFrames::new(
            RATE,
            HOP as u32,
            1,
            class
                .iter()
                .map(|class| voiced(class).then_some(Cents(PITCH)))
                .collect(),
            class
                .iter()
                .map(|class| voiced(class).then_some(Cents(0.0)))
                .collect(),
            vec![0.5; len],
            vec![-20.0; len],
            class,
        )
        .expect("解析のフレームの値");
        Scene {
            notes,
            samples,
            marks,
            frames,
            rear,
        }
    }

    fn src(&self, id: u64) -> Range<usize> {
        let found = self.notes.iter().find(|note| note.0 == id);
        let &(_, start, end) = found.expect("知っている音符");
        start..end
    }

    /// 音符を、100 ms 以上の間で分けたフレーズ。 すべての音符に `modify` を当てる。
    fn phrases(&self, modify: &dyn Fn(Note) -> Note) -> Vec<Arc<Phrase>> {
        let mut groups: Vec<Vec<Note>> = Vec::new();
        let mut previous_end = None;
        for &(id, start, end) in &self.notes {
            if previous_end.is_none_or(|previous| start - previous >= PHRASE_GAP) {
                groups.push(Vec::new());
            }
            previous_end = Some(end);
            if let Some(group) = groups.last_mut() {
                group.push(modify(note(id, start as u64, end as u64)));
            }
        }
        groups
            .into_iter()
            .map(|notes| Arc::new(Phrase::new(notes).expect("順に並んだ音符")))
            .collect()
    }

    /// この場面の曲を読み込み、`modify` を当てた版を見せた `Rig`。
    fn rig(&self, tmp: &TempDir, modify: &dyn Fn(Note) -> Note) -> Rig {
        let path = tmp.write("voice.wav", &wav_f32(1, RATE, &self.samples));
        let mut loaded = Loaded::load_with(tmp, &path, self.samples.len(), None, false);
        let source = loaded.session.document().tracks()[0].source;
        let analysis = loaded.session.insert_analysis_frames(self.frames.clone());
        let mut rig = Rig {
            loaded,
            source,
            analysis,
            samples: self.samples.clone(),
            marks: self.marks.clone(),
            frames: self.frames.clone(),
            events: Vec::new(),
        };
        rig.insert_marks();
        rig.show(self.phrases(modify));
        rig.wait_jobs_finished();
        rig
    }
}

/// S1・S2・S3 を選んで `delta` だけ動かし、ジョブがすべて終わるまで待つ。 返すのは、動かした後の時間マップ。
#[track_caller]
fn move_selected(rig: &mut Rig, delta: i64) -> Arc<TimeMap> {
    let track = rig.loaded.track;
    let ids = SELECTED.map(NoteId);
    let plan = rig
        .loaded
        .session
        .plan_timing(track, &ids, TimingEdit::Move)
        .expect("計画");
    let step = plan.step(delta);
    assert_eq!((step.delta, step.stop), (delta, None), "範囲の中の δ");
    let command = step.command.expect("コマンド");
    assert!(rig.loaded.session.apply(command));
    rig.wait_jobs_finished();
    rig.loaded.session.time_map(track).expect("時間マップ")
}

fn play(rig: &mut Rig) -> Vec<f32> {
    rig.loaded.play_from_the_start(100, 0).left
}

/// 元音源時刻の `range` の各 `s` について、`out[s + delta]` が `samples[s - r]` とビット単位で違う最初の `s`。
/// ずれの量は `delta + r`。
fn first_mismatch(
    out: &[f32],
    samples: &[f32],
    range: Range<usize>,
    delta: i64,
    r: i64,
) -> Option<usize> {
    let at = |s: usize, offset: i64| usize::try_from(s as i64 + offset).expect("曲の中");
    range
        .into_iter()
        .find(|&s| out[at(s, delta)].to_bits() != samples[at(s, -r)].to_bits())
}

#[track_caller]
fn assert_shifted(
    out: &[f32],
    samples: &[f32],
    range: Range<usize>,
    delta: i64,
    r: i64,
    what: &str,
) {
    assert!(!range.is_empty(), "{what}: 比べる範囲がある");
    let mismatch = first_mismatch(out, samples, range.clone(), delta, r);
    assert_eq!(
        mismatch, None,
        "{what}: 元音源の {range:?} を {delta} + {r} だけずらしたものと違う"
    );
}

/// `range` の全体が 1 つの `r` で一致する、半周期の範囲の整数。 ちょうど 1 つであることも確かめる。
#[track_caller]
fn carried(out: &[f32], samples: &[f32], range: Range<usize>, delta: i64, what: &str) -> i64 {
    let found: Vec<i64> = (-HALF_PERIOD..=HALF_PERIOD)
        .filter(|&r| first_mismatch(out, samples, range.clone(), delta, r).is_none())
        .collect();
    assert_eq!(
        found.len(),
        1,
        "{what}: {range:?} が一致する r は {found:?}"
    );
    found[0]
}

/// 動かした後の音の、S1 の始まりから S3 の終わりまでを比べる。 返すのは周期の端数 r。
///
/// 比べる範囲から除くのは、f119 の P12 が挙げる次の 3 つだけ。
/// - 周期の端数を戻すつなぎの所: 端数があるとき (`Front::Glued`)、S2 と S3 の間の頭の min(間, 5 ms)。
///   間がなければ、戻すのは S3 の後ろなので、除く所はない。
/// - 音高を変えた隣の音符から 50 ms のつなぎが入る所: P の音高を変えたら S1 の頭の 50 ms、N の音高を変えたら
///   S3 の終わりの 50 ms。
/// - 後ろの間が足りずに縮んだ最後の音符: S3 が縮んだら、S3 の全体。
#[track_caller]
fn assert_column(
    scene: &Scene,
    front: Front,
    out: &[f32],
    time_map: &TimeMap,
    delta: i64,
    pitched: Option<u64>,
    what: &str,
) -> i64 {
    let (first, second, last) = (
        scene.src(SELECTED[0]),
        scene.src(SELECTED[1]),
        scene.src(SELECTED[2]),
    );
    let inner = last.start - second.end;
    let begin = first.start + if pitched == Some(P) { PITCH_JOINT } else { 0 };
    // S3 が縮むのは、後ろの間が足りない場面だけ。
    let shrunk = scene.rear == Rear::Tight;
    assert_eq!(
        time_map.note(NoteId(SELECTED[2])).expect("S3").span.len.0 < last.len() as u64,
        shrunk,
        "{what}: 前提: S3 が縮むかは、後ろの間で決まる"
    );
    let end = if shrunk {
        last.start
    } else if pitched == Some(N) {
        last.end - PITCH_JOINT
    } else {
        last.end
    };
    if front != Front::Glued {
        assert_shifted(out, &scene.samples, begin..end, delta, 0, what);
        return 0;
    }
    // S2 と S3 の間があれば、端数は間の後で 0 に戻る (間がなければ、列の終わりまで続く)。
    let (carried_end, resumed) = if inner == 0 {
        (end, end)
    } else {
        (second.end, second.end + inner.min(JOINT))
    };
    let r = carried(out, &scene.samples, begin..carried_end, delta, what);
    if resumed < end {
        assert_shifted(out, &scene.samples, resumed..end, delta, 0, what);
    }
    r
}

// ---- P12 ----

#[test]
fn p12_moved_notes_are_the_source_samples_shifted() {
    let mut carries = Vec::new();
    for front in Front::ALL {
        for inner in [0, SHORT_GAP] {
            for rear in [Rear::LongGap, Rear::Glued] {
                // 丸ごとのフレーズは、後ろも間。
                if front == Front::WholePhrase && rear == Rear::Glued {
                    continue;
                }
                let scene = Scene::new(front, inner, rear);
                for delta in DELTAS {
                    let what = format!("{front:?}・内側の間 {inner}・{rear:?}・δ {delta}");
                    let tmp = TempDir::new("timing-playback");
                    let mut rig = scene.rig(&tmp, &|note| note);
                    let calls = count_calls(&mut rig);

                    let time_map = move_selected(&mut rig, delta);

                    let resized = |id: u64| {
                        let note = time_map.note(NoteId(id)).expect("音符");
                        note.span.len.0 != scene.src(id).len() as u64
                    };
                    if matches!(front, Front::ShortGap | Front::Glued) {
                        assert!(resized(P), "{what}: 前提: P が伸び縮みする");
                    }
                    if rear == Rear::Glued {
                        assert!(resized(N), "{what}: 前提: N が伸び縮みする");
                    }
                    let out = play(&mut rig);
                    assert!(out != scene.samples, "{what}: 前提: 音が変わる");
                    let r = assert_column(&scene, front, &out, &time_map, delta, None, &what);
                    if front == Front::Glued {
                        carries.push(r);
                    }
                    if front == Front::WholePhrase {
                        let (phrase, time, gap) = calls.counts();
                        assert_eq!((phrase, time), (0, 0), "{what}: フレーズのジョブは出ない");
                        assert!(gap > 0, "{what}: 間のジョブを出す");
                    }
                }
            }
        }
    }
    // 端数が 0 だと、r のあるずれを確かめたことにならない。
    assert!(
        carries.iter().all(|&r| r != 0),
        "前提: どの場面にも端数がある: {carries:?}"
    );
}

/// 音高を変えた隣の音符がくっついているときと、後ろの間が足りずに最後の音符が縮むとき。 除いた範囲は、実際に
/// ずらした元のサンプルと違うことも確かめる (場面が、その除外を通っていることの確認)。
#[test]
fn p12_moved_notes_match_outside_the_excluded_ranges() {
    // (場面の名前, 前, 後ろ, 音高を変える音符, δ)
    let cases: [(&str, Front, Rear, Option<u64>, i64); 7] = [
        ("前の音高", Front::Glued, Rear::LongGap, Some(P), -480),
        ("前の音高", Front::Glued, Rear::LongGap, Some(P), 1_200),
        ("後ろの音高", Front::LongGap, Rear::Glued, Some(N), -480),
        ("後ろの音高", Front::LongGap, Rear::Glued, Some(N), 1_200),
        ("後ろの音高と端数", Front::Glued, Rear::Glued, Some(N), 480),
        ("最後の音符が縮む", Front::LongGap, Rear::Tight, None, 2_400),
        ("最後の音符が縮む", Front::Glued, Rear::Tight, None, 2_400),
    ];
    for (name, front, rear, pitched, delta) in cases {
        for inner in [0, SHORT_GAP] {
            let what = format!("{name}・{front:?}・内側の間 {inner}・δ {delta}");
            let scene = Scene::new(front, inner, rear);
            let tmp = TempDir::new("timing-playback");
            let modify = |note: Note| match pitched {
                Some(id) => raise(id, 100.0)(note),
                None => note,
            };
            let mut rig = scene.rig(&tmp, &modify);

            let time_map = move_selected(&mut rig, delta);

            let out = play(&mut rig);
            let r = assert_column(&scene, front, &out, &time_map, delta, pitched, &what);
            let (first, last) = (scene.src(SELECTED[0]), scene.src(SELECTED[2]));
            let (excluded, offset) = match pitched {
                Some(P) => (first.start..first.start + PITCH_JOINT, r),
                Some(_) => (
                    last.end - PITCH_JOINT..last.end,
                    if inner == 0 { r } else { 0 },
                ),
                None => (last.clone(), if inner == 0 { r } else { 0 }),
            };
            assert!(
                first_mismatch(&out, &scene.samples, excluded, delta, offset).is_some(),
                "{what}: 前提: 除いた範囲は違う音"
            );
        }
    }
}

/// 列の中で声が途切れたら、間がなくても、ずれは δ に戻る (f119 の P12 の表の「途切れた後と間の後は 0」)。
#[test]
fn p12_the_shift_returns_to_delta_after_the_voice_stops_inside_the_column() {
    // S2 の頭の 25 ms で声が途切れる。
    let scene = Scene::with_breath(Front::Glued, 0, Rear::LongGap, 5 * HOP);
    let (first, second, last) = (
        scene.src(SELECTED[0]),
        scene.src(SELECTED[1]),
        scene.src(SELECTED[2]),
    );
    for delta in DELTAS {
        let what = format!("δ {delta}");
        let tmp = TempDir::new("timing-playback");
        let mut rig = scene.rig(&tmp, &|note| note);

        move_selected(&mut rig, delta);

        let out = play(&mut rig);
        // 声が途切れるまでは、δ + r。
        let r = carried(
            &out,
            &scene.samples,
            first.start..second.start,
            delta,
            &what,
        );
        assert_ne!(r, 0, "{what}: 前提: 端数がある");
        // 途切れた所からの 5 ms は、端数を戻すつなぎ (除いてよい所)。 その後は列の終わりまで δ ちょうど。
        let returned = second.start + JOINT;
        assert!(
            first_mismatch(&out, &scene.samples, second.start..returned, delta, 0).is_some(),
            "{what}: 前提: つなぎの所は違う音"
        );
        assert_shifted(&out, &scene.samples, returned..last.end, delta, 0, &what);
    }
}

// ---- P13 ----

#[test]
fn p13_moved_notes_keep_the_boundaries_between_them() {
    // 内側の間 0・1 フレーム・短い間の上限ちょうど・その 1 フレーム先。
    for inner in [0, 1, SHORT_GAP, SHORT_GAP + 1] {
        for front in Front::ALL {
            let scene = Scene::new(front, inner, Rear::LongGap);
            for delta in [-1_200, 480] {
                let what = format!("{front:?}・内側の間 {inner}・δ {delta}");
                let tmp = TempDir::new("timing-playback");
                let mut rig = scene.rig(&tmp, &|note| note);

                let time_map = move_selected(&mut rig, delta);

                // 時間マップ: 開始が δ だけ動き、長さと、内側の境目と間の長さが変わらない
                let placed = SELECTED.map(|id| time_map.note(NoteId(id)).expect("音符").span);
                for (id, span) in SELECTED.into_iter().zip(placed) {
                    let src = scene.src(id);
                    assert_eq!(
                        (span.start.0, span.len),
                        (src.start as i64 + delta, FrameCount(src.len() as u64)),
                        "{what}: 音符 {id}"
                    );
                }
                let gaps = [0, 1]
                    .map(|i| placed[i + 1].start.0 - (placed[i].start.0 + placed[i].len.0 as i64));
                assert_eq!(gaps, [0, inner as i64], "{what}: 内側の間");
                // 音: 列の全体 (内側の間を含む) が、ずらした元のサンプル
                let out = play(&mut rig);
                assert_column(&scene, front, &out, &time_map, delta, None, &what);
            }
        }
    }
}

// ---- 速さの計測 ----

/// 計測の曲の音符の数。
const MEASURED_NOTES: usize = 3_000;

/// 種を固定した乱数。
struct Random(u64);

impl Random {
    /// `range` の中の値。
    fn within(&mut self, range: Range<u64>) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        range.start + (self.0 >> 33) % (range.end - range.start)
    }
}

/// 48 kHz、解析のフレームの間隔 5 ms の、音符が `MEASURED_NOTES` 個の曲。
struct LongSong {
    frames: AnalysisFrames,
    phrases: Vec<Arc<Phrase>>,
    source_len: u64,
}

/// 計測の曲の、音符と間の並び。
#[derive(Clone, Copy)]
enum Layout {
    /// 音符の長さは 150〜500 ms。 間は、くっつく音符が 5 割、短い間が 1.5 割、100 ms 未満の間が 2 割、フレーズの間
    /// (100 ms〜1 秒) が 1.5 割。
    Mixed,
    /// 音符の長さは 250〜750 ms で、どの音符の後ろにも 100〜500 ms の間がある。 離れた音符を選んで動かすと、
    /// 間が限界になる量が音符ごとに違うので、式の変わり目が選んだ音符の数だけできる (範囲を探すのに最も時間が
    /// かかる形)。
    LongGaps,
    /// 音符の長さは 150〜500 ms で、すべての音符がくっついている (値の変化が列の端まで伝わる)。
    Glued,
    /// すべての音符が `len` フレームで、くっついて 1 つの続く列になる。 動かすほど音符が 1 つずつ最短になり、
    /// 式の変わり目が音符の数だけできる。
    Column { len: u64 },
}

impl LongSong {
    /// 頭と終わりの間は 2 秒。
    fn new(layout: Layout, seed: u64) -> LongSong {
        let mut random = Random(seed);
        let mut spans: Vec<(u64, u64)> = Vec::with_capacity(MEASURED_NOTES);
        let mut at = 96_000;
        for _ in 0..MEASURED_NOTES {
            let len = random.within(match layout {
                Layout::Mixed | Layout::Glued => 7_200..24_001,
                Layout::LongGaps => 12_000..36_001,
                Layout::Column { len } => len..len + 1,
            });
            spans.push((at, at + len));
            at += len;
            at += match (layout, random.within(0..100)) {
                (Layout::Mixed, 0..50) => 0,
                (Layout::Mixed, 50..65) => random.within(1..481),
                (Layout::Mixed, 65..85) => random.within(481..4_800),
                (Layout::Mixed, _) => random.within(4_800..48_001),
                (Layout::LongGaps, _) => random.within(4_800..24_001),
                (Layout::Glued | Layout::Column { .. }, _) => 0,
            };
        }
        let source_len = at + 96_000;
        let hop = HOP as u64;
        let mut class = vec![FrameClass::Silence; source_len.div_ceil(hop) as usize];
        for &(start, end) in &spans {
            class[start.div_ceil(hop) as usize..(end / hop) as usize].fill(FrameClass::Voiced);
        }
        let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
        let frames = AnalysisFrames::new(
            RATE,
            HOP as u32,
            1,
            class
                .iter()
                .map(|class| voiced(class).then_some(Cents(PITCH)))
                .collect(),
            class
                .iter()
                .map(|class| voiced(class).then_some(Cents(0.0)))
                .collect(),
            class
                .iter()
                .map(|class| if voiced(class) { 0.9 } else { 0.0 })
                .collect(),
            class
                .iter()
                .map(|class| if voiced(class) { -10.0 } else { -60.0 })
                .collect(),
            class,
        )
        .expect("解析のフレームの値");
        let mut groups: Vec<Vec<Note>> = Vec::new();
        let mut previous_end = None;
        for (index, &(start, end)) in spans.iter().enumerate() {
            if previous_end.is_none_or(|previous| start - previous >= PHRASE_GAP as u64) {
                groups.push(Vec::new());
            }
            previous_end = Some(end);
            if let Some(group) = groups.last_mut() {
                group.push(note(index as u64, start, end));
            }
        }
        let phrases = groups
            .into_iter()
            .map(|notes| Arc::new(Phrase::new(notes).expect("順に並んだ音符")))
            .collect();
        LongSong {
            frames,
            phrases,
            source_len,
        }
    }

    fn input<'a>(&'a self, params: &'a TimeMapParams) -> TimeMapInput<'a> {
        TimeMapInput {
            phrases: &self.phrases,
            frames: Some(&self.frames),
            source_len: FrameCount(self.source_len),
            sample_rate: RATE,
            params,
        }
    }

    fn notes(&self) -> impl Iterator<Item = &Note> {
        self.phrases.iter().flat_map(|phrase| phrase.notes())
    }

    /// すべての音符に、元の位置と長さを ±30 ms ずらした手の値を持たせる。
    fn with_jittered_values(mut self, seed: u64) -> LongSong {
        let mut random = Random(seed);
        let jittered: Vec<OutputSpan> = self
            .notes()
            .map(|note| {
                let base = note.timing.base;
                OutputSpan {
                    start: TrackFrame(base.start.0 + random.within(0..2_881) as i64 - 1_440),
                    len: FrameCount(base.len.0 + random.within(0..2_881) - 1_440),
                }
            })
            .collect();
        self.set_manuals(&jittered);
        self
    }

    /// すべての音符に手の値を持たせる。 値は、ずらした値を時間マップで置いた所で、値と置いた所が一致するまで
    /// 繰り返す (一致しないと、動かせる範囲が 0 だけになり、計画の計測にならない)。
    fn with_manual_values(self, seed: u64) -> LongSong {
        let mut song = self.with_jittered_values(seed);
        let params = TimeMapParams::default();
        for _ in 0..10 {
            let placed: Vec<OutputSpan> = resolve_time_map(&song.input(&params))
                .notes()
                .iter()
                .map(|note| note.span)
                .collect();
            let stable = song
                .notes()
                .zip(&placed)
                .all(|(note, &span)| note.timing.manual == Some(span));
            if stable {
                return song;
            }
            song.set_manuals(&placed);
        }
        panic!("手の値と置いた所が一致しない");
    }

    fn set_manuals(&mut self, values: &[OutputSpan]) {
        let mut values = values.iter();
        for phrase in &mut self.phrases {
            let notes = phrase
                .notes()
                .iter()
                .map(|note| {
                    let mut note = note.clone();
                    note.timing.manual = values.next().copied();
                    note
                })
                .collect();
            *phrase = Arc::new(Phrase::new(notes).expect("順に並んだ音符"));
        }
    }
}

/// 繰り返し測った時間。
#[derive(Clone, Copy)]
struct Times {
    min: Duration,
    median: Duration,
}

/// `read` を 7 回実行した時間と、最後の結果。
fn timed<T>(mut read: impl FnMut() -> T) -> (Times, T) {
    let mut times = Vec::new();
    let mut run = || {
        let started = Instant::now();
        let value = std::hint::black_box(read());
        times.push(started.elapsed());
        value
    };
    for _ in 0..6 {
        run();
    }
    let value = run();
    times.sort();
    let times = Times {
        min: times[0],
        median: times[3],
    };
    (times, value)
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1_000.0
}

/// 「最小 / 中央値 ms」。
fn shown(times: Times) -> String {
    format!("{:.2} / {:.2}", millis(times.min), millis(times.median))
}

/// 範囲を `range` の端まで探すのに、`PlacementSolver::solve_linear` を呼ぶ回数 (式が変わらない幅の数) と、
/// その合計の時間。 `plan_timing` が渡すのと同じ、δ に比例する値を渡す。
fn count_solves(
    song: &LongSong,
    m0: &TimeMap,
    selected: &[bool],
    edit: TimingEdit,
    (lo, hi): (i64, i64),
) -> (u64, Duration) {
    let params = TimeMapParams::default();
    let solver = PlacementSolver::new(&song.input(&params)).expect("解ける曲");
    let manuals: Vec<Option<OutputSpan>> = song.notes().map(|note| note.timing.manual).collect();
    let follows: Vec<bool> = (0..selected.len())
        .map(|i| i > 0 && selected[i - 1] && solver.gaps()[i].keeps_len())
        .collect();
    let (mut count, mut time) = (0, Duration::ZERO);
    for (direction, edge) in [(-1, lo), (1, hi)] {
        let mut distance = 0;
        while distance <= edge.abs() {
            let delta = distance * direction;
            let values: Vec<Option<LinearSpan>> = (0..selected.len())
                .map(|i| {
                    let m0 = m0.notes()[i].span;
                    let manual = manuals[i];
                    // (開始、開始の傾き、長さ、長さの傾き)。
                    let rule = match edit {
                        TimingEdit::Move if selected[i] => {
                            Some((m0.start.0, 1, manual.map_or(m0.len, |v| v.len).0, 0))
                        }
                        TimingEdit::RightEdge if selected[i] && follows[i] => {
                            Some((m0.start.0, 1, m0.len.0, 0))
                        }
                        TimingEdit::RightEdge if selected[i] => Some((m0.start.0, 0, m0.len.0, 1)),
                        TimingEdit::RightEdge if follows[i] && manual.is_some() => {
                            Some((m0.start.0, 1, m0.len.0, -1))
                        }
                        _ => manual.map(|v| (v.start.0, 0, v.len.0, 0)),
                    };
                    rule.map(|(start, start_slope, len, len_slope)| LinearSpan {
                        start: Linear {
                            at: start + start_slope * delta,
                            slope: start_slope * direction,
                        },
                        len: Linear {
                            at: len as i64 + len_slope * delta,
                            slope: len_slope * direction,
                        },
                    })
                })
                .collect();
            let started = Instant::now();
            let (_, width) = solver.solve_linear(&values);
            time += started.elapsed();
            count += 1;
            distance = distance.saturating_add_unsigned(width).saturating_add(1);
        }
    }
    (count, time)
}

/// 3000 音符の曲の、操作の計画の時間。 release で実行する
/// (`cargo test -p vox-core --release --lib measure_timing_plan -- --ignored --nocapture`)。
#[test]
#[ignore = "速さの計測"]
fn measure_timing_plan_with_3000_notes() {
    const TRACK: TrackId = TrackId(1);
    let params = TimeMapParams::default();
    let selections: [(&str, Vec<usize>); 6] = [
        ("1", vec![MEASURED_NOTES / 2]),
        ("300 (続き)", (1_350..1_650).collect()),
        ("300 (10 個おき)", (0..MEASURED_NOTES).step_by(10).collect()),
        (
            "300 (中ほどの 1 個おき)",
            (1_200..1_800).step_by(2).collect(),
        ),
        ("1500 (1 個おき)", (0..MEASURED_NOTES).step_by(2).collect()),
        ("3000", (0..MEASURED_NOTES).collect()),
    ];
    // 曲の組は (名前, 曲, 測る選び方の数 (`selections` の前から))。 1 列の曲は計画に時間がかかるので、
    // 1 個を選ぶときだけ測る。
    let all = selections.len();
    let songs = [
        ("混在・手の値なし", LongSong::new(Layout::Mixed, 1), all),
        (
            "混在・すべて手の値",
            LongSong::new(Layout::Mixed, 1).with_manual_values(2),
            all,
        ),
        (
            "間が長い・手の値なし",
            LongSong::new(Layout::LongGaps, 1),
            all,
        ),
        (
            "間が長い・すべて手の値",
            LongSong::new(Layout::LongGaps, 1).with_manual_values(2),
            all,
        ),
        (
            "1 列 200 ms・手の値なし",
            LongSong::new(Layout::Column { len: 9_600 }, 1),
            1,
        ),
        (
            "1 列 110 ms・手の値なし",
            LongSong::new(Layout::Column { len: 5_280 }, 1),
            1,
        ),
    ];
    eprintln!("時間は「最小 / 中央値」(7 回)、単位は ms");
    // 時間マップの最悪の場合: すべての音符が手の値を持ち、値と置いた所が違う音符もある。
    for (name, layout) in [
        ("すべてくっつく", Layout::Glued),
        ("混在", Layout::Mixed),
        ("間が長い", Layout::LongGaps),
        ("1 列 200 ms", Layout::Column { len: 9_600 }),
        ("1 列 110 ms", Layout::Column { len: 5_280 }),
    ] {
        let song = LongSong::new(layout, 1).with_jittered_values(2);
        let input = song.input(&params);
        let (map_time, map) = timed(|| resolve_time_map(&input));
        let moved = map.notes().iter().filter(|note| note.start_differs).count();
        eprintln!(
            "== 時間マップ ({name}・3000 音符すべてに手の値、値の開始と違う音符 {moved}): {}",
            shown(map_time)
        );
    }
    for (values, song, measured) in &songs {
        let input = song.input(&params);
        let (map_time, m0) = timed(|| resolve_time_map(&input));
        let (solver_time, _) = timed(|| PlacementSolver::new(&input));
        eprintln!(
            "== {values}: 曲 {:.0} 秒、フレーズ {}、resolve_time_map {}、材料 (PlacementSolver::new) {}",
            song.source_len as f64 / f64::from(RATE),
            song.phrases.len(),
            shown(map_time),
            shown(solver_time),
        );
        for (name, indices) in &selections[..*measured] {
            let ids: Vec<NoteId> = indices.iter().map(|&i| NoteId(i as u64)).collect();
            let mut selected = vec![false; MEASURED_NOTES];
            for &i in indices {
                selected[i] = true;
            }
            for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
                let (plan_time, plan) = timed(|| plan_timing(TRACK, &input, &m0, &ids, edit));
                let plan = plan.expect("計画");
                let (lo, hi) = plan.range().into_inner();
                let step_time = [lo, -1, 1, hi]
                    .into_iter()
                    .map(|delta| timed(|| plan.step(delta)).0.median)
                    .max()
                    .expect("δ");
                let (solves, solve_time) = count_solves(song, &m0, &selected, edit, (lo, hi));
                eprintln!(
                    "{values} | {name} | {edit:?} | 範囲 {lo}..={hi} | plan_timing {} | うち材料 {:.2}・範囲と理由 {:.2} (最小) | solve_linear {solves} 回 (計 {:.2}) | step {:.3}",
                    shown(plan_time),
                    millis(solver_time.min),
                    millis(plan_time.min.saturating_sub(solver_time.min)),
                    millis(solve_time),
                    millis(step_time),
                );
            }
        }
    }
}
