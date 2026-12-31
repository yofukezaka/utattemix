//! f116 (再生が時間マップを使う) の検証項目 E5〜E10: 開始位置と長さを変えたときの切り替え・待ち・失敗・保存。
//!
//! 治具は `render_playback_tests` の `Rig` と `timed_playback_tests` の `expected_timed`・`moved`。 3 種のレンダラーを
//! 門つきのもの (`Gates`) に差し替えて、ジョブが終わる順と成否をテストが決める。 手法の名前は本物と同じなので、
//! キーと結果は本物のレンダラーのものと同じになる。
//!
//! 主な版の計画 (出力時刻。 B を +960 した版):
//! `[0, 14640)` 音源、`[14640, 17880)` 間、`[17880, 30000)` 音源 (B、元音源 16920 から)、`[30000, 31320)` 間、
//! `[31320, 48000)` 音源。 B の前後の間と B がひと続きで、ジョブは 2 つの間だけ。 B の長さも変える版
//! (`b_stretched`) では、B の元音源 `[18240, 29040)` が時間を変える要素になり、ジョブは 3 種になる。

use std::sync::{Arc, Condvar, Mutex};

use vox_engine::SegmentContent;
use vox_io::{analysis_hash, encode_analysis_frames};
use vox_model::{FrameOffset, Note, NoteId, Phrase, Seconds, SourceRange};
use vox_render::{
    GapRenderInput, PhraseRenderInput, PsolaRenderer, PsolaTimeRenderer, RenderedSegment,
    TimePlannedKind, TimeRenderInput, TimeRenderedSegment, TimeVoiceRenderer, VoiceRenderer,
    render_gap,
};

use crate::null_tests::assert_bit_identical;
use crate::render_playback_tests::{
    RATE, Rig, TOTAL, analysis_frames_with, assert_silent, assert_tiles, assert_whole_source,
    is_source, note, phrases_with, raise,
};
use crate::render_work::Renderers;
use crate::segment_planner::range_of;
use crate::test_support::{TempDir, WAIT_LIMIT};
use crate::timed_playback_tests::{
    column_audio, direct_plan, expected_timed, marked, moved, moved_b, quantized, show_and_wait,
};
use crate::{Command, CompareTarget, ViewSettings};

// ---- 門つきのレンダラー ----

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Phrase,
    Time,
    Gap,
}

/// ジョブの見分け方: (種類, 要素の元音源の始まり)。 同じ範囲のジョブは同時に動かないので、門の前では重ならない。
type Job = (Kind, u64);

/// B の前の間と後ろの間、B の時間を変える要素、A と B のフレーズのジョブ。
const FRONT_GAP: Job = (Kind::Gap, 14_640);
const BACK_GAP: Job = (Kind::Gap, 29_040);
const TIME_B: Job = (Kind::Time, 18_240);
const PHRASE_A: Job = (Kind::Phrase, 3_840);
const PHRASE_B: Job = (Kind::Phrase, 18_240);

#[derive(Clone, Copy)]
enum Verdict {
    Pass,
    /// panic させて、レンダリングの失敗にする。
    Fail,
}

#[derive(Default)]
struct GateState {
    waiting: Vec<Job>,
    released: Vec<(Job, Verdict)>,
    open: bool,
}

/// ジョブごとに、テストが通すまで止める門。
#[derive(Default)]
struct Gates {
    state: Mutex<GateState>,
    changed: Condvar,
}

impl Gates {
    fn enter(&self, job: Job) {
        let mut state = self.state.lock().expect("ロック");
        state.waiting.push(job);
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, WAIT_LIMIT, |state| {
                !state.open && !state.released.iter().any(|(released, _)| *released == job)
            })
            .expect("ロック");
        if let Some(at) = state.waiting.iter().position(|waiting| *waiting == job) {
            state.waiting.remove(at);
        }
        let verdict = state
            .released
            .iter()
            .position(|(released, _)| *released == job)
            .map(|at| state.released.remove(at).1);
        drop(state);
        assert!(
            !matches!(verdict, Some(Verdict::Fail)),
            "レンダリングの失敗 (テスト)"
        );
    }

    /// 門の前で止まっているジョブ (順に並べたもの)。
    fn waiting(&self) -> Vec<Job> {
        let mut waiting = self.state.lock().expect("ロック").waiting.clone();
        waiting.sort_unstable();
        waiting
    }

    fn release(&self, job: Job, verdict: Verdict) {
        self.state
            .lock()
            .expect("ロック")
            .released
            .push((job, verdict));
        self.changed.notify_all();
    }

    /// 止まっているジョブと、この後のジョブを、すべて通す。
    fn open(&self) {
        self.state.lock().expect("ロック").open = true;
        self.changed.notify_all();
    }
}

struct GatedVoice(Arc<Gates>);

impl VoiceRenderer for GatedVoice {
    fn method(&self) -> &'static str {
        PsolaRenderer.method()
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        self.0.enter((Kind::Phrase, input.range.start.0));
        PsolaRenderer.render(input)
    }
}

struct GatedTime(Arc<Gates>);

impl TimeVoiceRenderer for GatedTime {
    fn method(&self) -> &'static str {
        PsolaTimeRenderer.method()
    }

    fn render(&self, input: &TimeRenderInput<'_>) -> TimeRenderedSegment {
        self.0.enter((Kind::Time, input.range.start.0));
        PsolaTimeRenderer.render(input)
    }
}

/// 次に出すジョブから、3 種を門つきのレンダラーにする。
fn install_gates(rig: &mut Rig) -> Arc<Gates> {
    let gates = Arc::new(Gates::default());
    let gap = Arc::clone(&gates);
    rig.loaded.session.set_renderers_for_test(Renderers {
        voice: Arc::new(GatedVoice(Arc::clone(&gates))),
        time: Arc::new(GatedTime(Arc::clone(&gates))),
        gap: Arc::new(move |input: &GapRenderInput<'_>| {
            gap.enter((Kind::Gap, input.region.start.0));
            render_gap(input)
        }),
    });
    gates
}

/// ピッチマークがあり、門で止まるジョブがほかのジョブを待たせないだけのワーカーがある `Rig`。
fn switching_rig(tmp: &TempDir) -> Rig {
    let mut rig = Rig::new(tmp);
    rig.loaded.session.set_worker_threads_for_test(8);
    rig.insert_marks();
    rig
}

impl Rig {
    /// 動いているジョブがすべて門の前に来るまで待ち、止まっているジョブを返す。
    #[track_caller]
    fn wait_waiting(&mut self, gates: &Gates) -> Vec<Job> {
        self.wait_until("ジョブが門の前に来る", |session| {
            gates.waiting().len() as u64
                == session.render_jobs_started_for_test()
                    - session.render_results_received_for_test()
        });
        gates.waiting()
    }

    /// ジョブ `job` を通すか失敗させて、結果を受けて列を作り直すまで待つ。
    #[track_caller]
    fn release(&mut self, gates: &Gates, job: Job, verdict: Verdict) {
        self.wait_until("通すジョブが門の前に来る", |_| {
            gates.waiting().contains(&job)
        });
        let received = self.loaded.session.render_results_received_for_test();
        gates.release(job, verdict);
        self.wait_until("通したジョブの結果を受ける", |session| {
            session.render_results_received_for_test() > received
        });
    }

    /// 鳴らしている列を順に並べたサンプル。
    fn heard_column(&self) -> Vec<f32> {
        column_audio(&self.column())
    }
}

// ---- 列の境 ----

/// 鳴らしている列が出力時刻を隙間なく覆い、隣り合う要素の境の対応 (出力時刻、前の要素の元音源の終わり、後ろの要素の
/// 元音源の始まり) が、`versions` のどれかの版の計画の境の対応と同じであること。
#[track_caller]
fn assert_column_boundaries(rig: &Rig, versions: &[&[Arc<Phrase>]]) {
    let end = |span: vox_model::OutputSpan| span.start.0 + span.len.0 as i64;
    let allowed: Vec<(i64, u64, u64)> = versions
        .iter()
        .flat_map(|phrases| {
            direct_plan(rig, phrases)
                .1
                .windows(2)
                .map(|pair| {
                    (
                        end(pair[0].output),
                        pair[0].source.end.0,
                        pair[1].source.start.0,
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_tiles(&rig.column());
    let parts = rig
        .loaded
        .session
        .playback()
        .playing_sources(rig.loaded.track);
    assert_eq!(parts.first().map(|(span, _)| span.start.0), Some(0));
    assert_eq!(parts.last().map(|(span, _)| end(*span)), Some(TOTAL as i64));
    for pair in parts.windows(2) {
        let [(before, Some(before_source)), (after, Some(after_source))] = pair else {
            panic!("元音源の範囲が分からない要素がある");
        };
        assert_eq!(end(*before), after.start.0, "出力時刻の隙間か重なり");
        let boundary = (end(*before), before_source.end.0, after_source.start.0);
        assert!(
            allowed.contains(&boundary),
            "どの版の計画にもない境 {boundary:?}: {allowed:?}"
        );
    }
}

// ---- 再生しながらの切り替え ----

/// エンジンの今の切り替えの重なりの長さ (サンプルレートの 100 分の 1 = 10 ms)。
const CROSSFADE: usize = RATE as usize / 100;

const BUFFER: usize = 100;

impl Rig {
    /// 先頭から再生を始め、出力を集める入れ物を返す。
    fn start_listening(&mut self) -> Vec<f32> {
        self.loaded.pump();
        self.loaded.session.seek(Seconds(0.0));
        self.loaded
            .fake
            .callback(0)
            .expect("ストリームを開いている");
        self.loaded.session.play();
        Vec::new()
    }

    /// 集めた出力が `frames` フレームになるまで、小さなバッファで再生する (左右は同じ)。
    #[track_caller]
    fn listen_until(&mut self, heard: &mut Vec<f32>, frames: usize) {
        while heard.len() < frames {
            let out = self
                .loaded
                .fake
                .callback(BUFFER)
                .expect("ストリームを開いている");
            for &[left, right] in out.as_chunks::<2>().0 {
                assert_eq!(left.to_bits(), right.to_bits(), "左右が違う");
                heard.push(left);
            }
        }
    }
}

/// `heard` が、切り替えの重なりの外で、鳴っていた版の同じ位置とビット単位で同じであること。 `versions` は
/// (その版に切り替えた出力のフレーム, その版の出力) で、始めの版は 0。 重なりの後ろでは、前の版と違う音が鳴ること
/// (切り替わったことを見分けられること) も確かめる。
#[track_caller]
fn assert_heard(heard: &[f32], versions: &[(usize, &[f32])]) {
    for (index, &(at, expected)) in versions.iter().enumerate() {
        let from = if index == 0 { 0 } else { at + CROSSFADE };
        let to = versions
            .get(index + 1)
            .map_or(heard.len(), |&(next, _)| next);
        assert_bit_identical(
            &heard[from..to],
            &expected[from..to],
            &format!("出力 [{from}, {to})"),
        );
        if let Some(previous) = index.checked_sub(1) {
            assert!(
                versions[previous].1[from..to] != expected[from..to],
                "前提: [{from}, {to}) で前の版と音が違う"
            );
        }
    }
}

// ---- E5 ----

#[test]
fn e5_the_previous_sound_plays_until_the_run_is_complete() {
    for (first, second) in [(FRONT_GAP, BACK_GAP), (BACK_GAP, FRONT_GAP)] {
        let tmp = TempDir::new("timed-switch");
        let mut rig = switching_rig(&tmp);
        let previous = phrases_with(moved_b(240));
        let next = phrases_with(moved_b(960));
        let (old, new) = (expected_timed(&rig, &previous), expected_timed(&rig, &next));
        show_and_wait(&mut rig, previous.clone());
        let versions = [previous.as_slice(), next.as_slice()];
        let gates = install_gates(&mut rig);
        let column = rig.column();
        let mut heard = rig.start_listening();
        rig.listen_until(&mut heard, 15_000);

        rig.show(next.clone());
        assert_eq!(rig.wait_waiting(&gates), vec![FRONT_GAP, BACK_GAP]);
        rig.release(&gates, first, Verdict::Pass);
        assert!(
            Arc::ptr_eq(&column, &rig.column()),
            "{first:?} だけができた時点では前の列のまま"
        );
        assert_column_boundaries(&rig, &versions);
        rig.listen_until(&mut heard, 17_000);
        rig.release(&gates, second, Verdict::Pass);

        assert_bit_identical(&rig.heard_column(), &new, "そろった後の列");
        assert_column_boundaries(&rig, &versions);
        rig.listen_until(&mut heard, TOTAL);
        assert_heard(&heard, &[(0, &old), (17_000, &new)]);
    }
}

/// `versions` の 0 番目を鳴らして再生を始め、版を順に変える。 版が変わるたびに、止まっているジョブのうち `pick`
/// (版の番号, 門の前で止まっているジョブ) が選ぶ 1 つだけを通し、鳴らしている列がどれかの版の並びで、列の境がどれかの
/// 版の計画の境であることを確かめる。 版ごとの鳴らしている版の番号は `expected_playing` と同じになる。 最後にすべての
/// ジョブを通し、列が最後の版の並びになることと、再生の出力が版の切り替わりのとおりであることを確かめる。
#[track_caller]
fn assert_keeps_switching(
    rig: &mut Rig,
    versions: &[Vec<Arc<Phrase>>],
    pick: impl Fn(usize, &[Job]) -> Job,
    expected_playing: &[usize],
) {
    let expected: Vec<Vec<f32>> = versions
        .iter()
        .map(|phrases| expected_timed(rig, phrases))
        .collect();
    let all: Vec<&[Arc<Phrase>]> = versions.iter().map(Vec::as_slice).collect();
    let last = versions.len() - 1;
    show_and_wait(rig, versions[0].clone());
    let gates = install_gates(rig);
    let mut heard = rig.start_listening();
    rig.listen_until(&mut heard, 14_000);
    let mut switches = vec![(0, 0)];
    let mut playing = Vec::new();

    for (k, phrases) in versions.iter().enumerate().skip(1) {
        rig.show(phrases.clone());
        let waiting = rig.wait_waiting(&gates);
        rig.release(&gates, pick(k, &waiting), Verdict::Pass);

        let column = rig.heard_column();
        let version = (0..=k)
            .find(|&version| column == expected[version])
            .unwrap_or_else(|| panic!("版 {k}: 列がどの版の並びとも違う"));
        playing.push(version);
        if version != switches[switches.len() - 1].1 {
            switches.push((heard.len(), version));
        }
        assert_column_boundaries(rig, &all);
        rig.listen_until(&mut heard, 14_000 + 2_000 * k);
    }

    assert_eq!(playing, expected_playing);
    let at = heard.len();
    gates.open();
    rig.wait_jobs_finished();
    assert_bit_identical(&rig.heard_column(), &expected[last], "最後の版の列");
    assert_column_boundaries(rig, &all);
    switches.push((at, last));
    rig.listen_until(&mut heard, TOTAL);
    let switched: Vec<(usize, &[f32])> = switches
        .iter()
        .map(|&(at, version)| (at, expected[version].as_slice()))
        .collect();
    assert_heard(&heard, &switched);
}

#[test]
fn e5_continuous_changes_keep_switching() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    // 版 0 は編集なし、版 k は B を +240 × k
    let mut versions = vec![phrases_with(|note| note)];
    versions.extend((1..=8).map(|k| phrases_with(moved_b(240 * k))));

    // 版が変わるたびに、止まっているジョブのうち前の方の 1 つだけを通す。 ひと続きのジョブはまとめて出るので、出した版は
    // 2 回の後にそろう。 版が続けて変わる間も、替わり続ける
    assert_keeps_switching(
        &mut rig,
        &versions,
        |_, waiting| waiting[0],
        &[0, 1, 1, 2, 2, 4, 4, 6],
    );
}

/// B の始まりの解析値を 19440 にして、1560 フレーム前へ動かした版。 出力時刻 17880 が B の前の間の終わりになるのは
/// B を +960 した版と同じだが、そこの元音源時刻は 16920 ではなく 19440 になる。
fn b_from_19440() -> Vec<Arc<Phrase>> {
    phrases_with(|before: Note| {
        let before = match before.id {
            NoteId(3) => note(3, 19_440, 24_000),
            _ => before,
        };
        moved(&[(3, -1_560, 0), (4, -1_560, 0)])(before)
    })
}

#[test]
fn e5_a_boundary_with_equal_output_but_other_source_is_not_split() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    let previous = phrases_with(moved_b(960));
    let next = b_from_19440();
    let (old, new) = (expected_timed(&rig, &previous), expected_timed(&rig, &next));
    let front_of = |rig: &Rig, phrases: &[Arc<Phrase>]| {
        let plan = direct_plan(rig, phrases).1;
        (
            plan[1].output.start.0 + plan[1].output.len.0 as i64,
            plan[1].source,
        )
    };
    let (old_front, new_front) = (front_of(&rig, &previous), front_of(&rig, &next));
    assert_eq!(old_front.0, new_front.0, "前提: 出力時刻の境は同じ");
    assert_eq!(
        (old_front.1.end.0, new_front.1.end.0),
        (16_920, 19_440),
        "前提: 境の元音源時刻は違う"
    );
    show_and_wait(&mut rig, previous.clone());
    let versions = [previous.as_slice(), next.as_slice()];
    let gates = install_gates(&mut rig);
    let column = rig.column();
    let mut heard = rig.start_listening();
    rig.listen_until(&mut heard, 15_000);

    rig.show(next.clone());
    assert_eq!(rig.wait_waiting(&gates), vec![FRONT_GAP, BACK_GAP]);
    rig.release(&gates, FRONT_GAP, Verdict::Pass);

    assert!(
        Arc::ptr_eq(&column, &rig.column()),
        "前の間だけでは替えない"
    );
    assert_column_boundaries(&rig, &versions);
    rig.listen_until(&mut heard, 17_000);
    rig.release(&gates, BACK_GAP, Verdict::Pass);
    assert_bit_identical(&rig.heard_column(), &new, "そろった後の列");
    assert_column_boundaries(&rig, &versions);
    rig.listen_until(&mut heard, TOTAL);
    assert_heard(&heard, &[(0, &old), (17_000, &new)]);
}

#[test]
fn e5_finished_runs_switch_first() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    // A と C を動かす。 間に動かない B があるので、A の側と C の側は別のひと続き
    let identity = phrases_with(|note| note);
    let next = phrases_with(moved(&[(1, 480, 0), (2, 480, 0), (5, 960, 0), (6, 960, 0)]));
    let (old, new) = (rig.samples.clone(), expected_timed(&rig, &next));
    let c_only: Vec<f32> = [&old[..29_040], &new[29_040..]].concat();
    show_and_wait(&mut rig, identity.clone());
    let versions = [identity.as_slice(), next.as_slice()];
    let gates = install_gates(&mut rig);
    let column = rig.column();
    let mut heard = rig.start_listening();
    rig.listen_until(&mut heard, 30_000);
    let (c_front, c_back) = ((Kind::Gap, 29_040), (Kind::Gap, 43_440));
    let (a_front, a_back) = ((Kind::Gap, 0), FRONT_GAP);

    rig.show(next.clone());
    assert_eq!(
        rig.wait_waiting(&gates),
        vec![a_front, a_back, c_front, c_back]
    );
    rig.release(&gates, c_front, Verdict::Pass);
    assert!(
        Arc::ptr_eq(&column, &rig.column()),
        "C の片側だけでは替えない"
    );
    rig.release(&gates, c_back, Verdict::Pass);

    assert_bit_identical(&rig.heard_column(), &c_only, "C の側だけが新しい");
    assert_column_boundaries(&rig, &versions);
    rig.listen_until(&mut heard, TOTAL);
    assert_heard(&heard, &[(0, &old), (30_000, &c_only)]);

    rig.release(&gates, a_front, Verdict::Pass);
    rig.release(&gates, a_back, Verdict::Pass);
    assert_column_boundaries(&rig, &versions);
    rig.assert_plays(BUFFER, &new, "すべてできた後");
}

/// キャッシュに結果が 1 つも入らない状態で、版 1 (B を +240) の後に版 2 (B を +960) を出す。 版 1 の前後の間のジョブを
/// `order` の順に通し、そのうち初めの `before_next` 個は版 2 を出す前に通す。 版 1 の 2 つの間がそろったら版 1 に
/// 替わり、続けて版 2 のジョブが出て版 2 に替わる。
#[track_caller]
fn assert_older_run_completes(order: [Job; 2], before_next: usize) {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    // 間の結果 1 つ (数千フレーム) より小さい
    rig.loaded.session.set_render_cache_capacity_for_test(1_000);
    let identity = phrases_with(|note| note);
    let first = phrases_with(moved_b(240));
    let second = phrases_with(moved_b(960));
    let (first_audio, second_audio) = (expected_timed(&rig, &first), expected_timed(&rig, &second));
    show_and_wait(&mut rig, identity);
    let gates = install_gates(&mut rig);

    rig.show(first);
    assert_eq!(rig.wait_waiting(&gates), vec![FRONT_GAP, BACK_GAP]);
    for &job in &order[..before_next] {
        rig.release(&gates, job, Verdict::Pass);
    }
    rig.show(second);
    for &job in &order[before_next..] {
        rig.release(&gates, job, Verdict::Pass);
    }

    assert!(
        rig.heard_column() == first_audio,
        "{order:?} のうち {before_next} 個を版 2 の前に通す: 版 1 がそろったら版 1 に替わる"
    );
    assert_eq!(rig.wait_waiting(&gates), vec![FRONT_GAP, BACK_GAP]);
    gates.open();
    rig.wait_jobs_finished();
    assert_bit_identical(&rig.heard_column(), &second_audio, "版 2 の列");
}

#[test]
fn e5_results_that_arrive_after_the_next_version_are_kept_until_the_run_is_complete() {
    // 後ろの間が先にできる順 (前の間を待っている間も、後ろの間の結果を持ち続ける) と、その逆
    assert_older_run_completes([BACK_GAP, FRONT_GAP], 0);
    assert_older_run_completes([FRONT_GAP, BACK_GAP], 0);
}

#[test]
fn e5_a_result_that_arrived_before_the_next_version_is_kept_until_the_run_is_complete() {
    assert_older_run_completes([FRONT_GAP, BACK_GAP], 1);
    assert_older_run_completes([BACK_GAP, FRONT_GAP], 1);
}

/// B の 2 つの音符の開始を `frames` 後ろへ動かし、後ろの音符を `frames` 延ばす。
fn b_stretched(frames: i64) -> impl Fn(Note) -> Note {
    moved(&[(3, frames, 0), (4, frames, frames)])
}

/// `phrases` の計画がレンダリングする要素を、ジョブの見分け方にしたもの (順に並べる)。
fn jobs_of(rig: &Rig, phrases: &[Arc<Phrase>]) -> Vec<Job> {
    let mut jobs: Vec<Job> = direct_plan(rig, phrases)
        .1
        .iter()
        .filter_map(|segment| {
            let kind = match segment.kind {
                TimePlannedKind::Source => return None,
                TimePlannedKind::Render { .. } => Kind::Phrase,
                TimePlannedKind::TimeRender { .. } => Kind::Time,
                TimePlannedKind::Gap { .. } => Kind::Gap,
            };
            Some((kind, segment.source.start.0))
        })
        .collect();
    jobs.sort_unstable();
    jobs
}

#[test]
fn e5_continuous_changes_of_start_and_length_keep_switching() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    // 版 0 は編集なし、版 k は B の開始を +120 × k して、後ろの音符を 120 × k 延ばす
    let mut versions = vec![phrases_with(|note| note)];
    versions.extend((1..=8).map(|k| phrases_with(b_stretched(120 * k))));
    let run_jobs = vec![TIME_B, FRONT_GAP, BACK_GAP];
    for phrases in &versions[1..] {
        assert_eq!(
            jobs_of(&rig, phrases),
            run_jobs,
            "前提: 時間を変える要素と前後の間の 3 つ"
        );
    }

    // ひと続きの 3 つのジョブはまとめて出るので、出した版は 3 回の後にそろう
    assert_keeps_switching(
        &mut rig,
        &versions,
        |k, waiting| {
            if k == 1 {
                assert_eq!(waiting, run_jobs);
            }
            // 後ろの方から通すと、時間を変える要素が版の中で最後になる (間だけがそろった状態ができる)
            waiting[waiting.len() - 1]
        },
        &[0, 0, 1, 1, 1, 3, 3, 3],
    );
}

// ---- E6 ----

#[test]
fn e6_undo_returns_at_once_from_the_cache() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = marked(&tmp);
    let first = phrases_with(moved_b(960));
    let second = phrases_with(moved_b(1_920));
    let (old, new) = (expected_timed(&rig, &first), expected_timed(&rig, &second));
    show_and_wait(&mut rig, first);
    show_and_wait(&mut rig, second);
    assert_bit_identical(&rig.heard_column(), &new, "前提: 2 つ目の版");
    let started = rig.started();

    // `poll` を呼ばずに、列が替わっている
    assert!(rig.loaded.session.undo());
    assert_bit_identical(&rig.heard_column(), &old, "Undo");
    assert_eq!(rig.started(), started, "Undo はジョブを出さない");
    rig.assert_plays(BUFFER, &old, "Undo の後の再生");

    assert!(rig.loaded.session.redo());
    assert_bit_identical(&rig.heard_column(), &new, "Redo");
    assert_eq!(rig.started(), started, "Redo はジョブを出さない");
    rig.assert_plays(BUFFER, &new, "Redo の後の再生");
}

#[test]
fn e6_an_old_job_does_not_replace_a_newer_version() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    let first = phrases_with(moved_b(240));
    let third = phrases_with(moved_b(1_920));
    let (old, new) = (expected_timed(&rig, &first), expected_timed(&rig, &third));
    show_and_wait(&mut rig, first);
    let gates = install_gates(&mut rig);

    rig.show(phrases_with(moved_b(960)));
    assert_eq!(rig.wait_waiting(&gates), vec![FRONT_GAP, BACK_GAP]);
    assert!(rig.loaded.session.undo());
    let column = rig.column();
    assert_bit_identical(&column_audio(&column), &old, "Undo の後の列");
    // 結果のない版を続ける。 最新の版がそろわない間も、戻した版の列を、戻す前の版の結果で置き換えない
    rig.show(third);
    let started = rig.started();
    rig.release(&gates, FRONT_GAP, Verdict::Pass);
    rig.release(&gates, BACK_GAP, Verdict::Pass);

    assert!(
        Arc::ptr_eq(&column, &rig.column()),
        "古い版の結果で、新しい版の列を置き換えない"
    );
    rig.assert_plays(BUFFER, &old, "古い版のジョブが終わった後");
    assert_eq!(rig.wait_waiting(&gates), vec![FRONT_GAP, BACK_GAP]);
    assert_eq!(rig.started(), started + 2, "続けて最新の版のジョブを出す");
    rig.release(&gates, FRONT_GAP, Verdict::Pass);
    rig.release(&gates, BACK_GAP, Verdict::Pass);
    rig.assert_plays(BUFFER, &new, "最新の版のジョブが終わった後");
}

// ---- E7 ----

/// B を +960 し、A の音高を +100 セントした版。
fn b_moved_a_raised() -> Vec<Arc<Phrase>> {
    phrases_with(|note| raise(1, 100.0)(moved_b(960)(note)))
}

#[test]
fn e7_missing_frames_or_marks_play_the_original_run() {
    // ピッチマークがない。 届くと、版が変わらなくても新しい音になる
    let tmp = TempDir::new("timed-switch");
    let mut rig = Rig::new(&tmp);
    let phrases = b_moved_a_raised();
    let (source, expected) = (rig.samples.clone(), expected_timed(&rig, &phrases));
    rig.show(phrases.clone());
    rig.settle();
    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays(BUFFER, &source, "ピッチマークがない");
    rig.complete_marks();
    rig.wait_jobs_finished();
    assert_bit_identical(&rig.heard_column(), &expected, "ピッチマークの後の列");
    rig.assert_plays(BUFFER, &expected, "ピッチマークの後");

    // 解析のフレームの値がない。 後から入って列を作り直すと、新しい音になる
    let tmp = TempDir::new("timed-switch");
    let mut rig = Rig::new(&tmp);
    let frames = analysis_frames_with(0.7);
    let hash = analysis_hash(&encode_analysis_frames(&frames));
    rig.analysis = hash;
    rig.frames = frames.clone();
    rig.insert_marks();
    let (source, expected) = (rig.samples.clone(), expected_timed(&rig, &phrases));
    rig.show_analysis(hash, phrases.clone());
    rig.settle();
    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays(BUFFER, &source, "解析のフレームの値がない");
    assert_eq!(rig.loaded.session.insert_analysis_frames(frames), hash);
    let relinked = rig.source;
    rig.loaded.session.source_relinked_for_test(relinked);
    rig.wait_jobs_finished();
    assert_bit_identical(&rig.heard_column(), &expected, "値が入った後の列");
    rig.assert_plays(BUFFER, &expected, "解析のフレームの値が入った後");
}

/// 自動の値だけを持つ版で、解析のフレームの値がまだないときは元の音が鳴り、値が入ると新しい位置になる (f137)。
#[test]
fn e7_missing_frames_with_a_quantize_play_the_original_then_the_new_position() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = Rig::new(&tmp);
    let frames = analysis_frames_with(0.7);
    let hash = analysis_hash(&encode_analysis_frames(&frames));
    rig.analysis = hash;
    rig.frames = frames.clone();
    rig.insert_marks();
    let phrases = phrases_with(quantized(&[(3, 960, 0), (4, 960, 0)]));
    let (source, expected) = (rig.samples.clone(), expected_timed(&rig, &phrases));
    assert!(expected != source, "前提: 値を入れた版は元の音と違う");

    rig.show_analysis(hash, phrases);
    rig.settle();
    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays(BUFFER, &source, "解析のフレームの値がない");

    assert_eq!(rig.loaded.session.insert_analysis_frames(frames), hash);
    let relinked = rig.source;
    rig.loaded.session.source_relinked_for_test(relinked);
    rig.wait_jobs_finished();
    assert_bit_identical(&rig.heard_column(), &expected, "値が入った後の列");
    rig.assert_plays(BUFFER, &expected, "解析のフレームの値が入った後");
}

/// B を動かす編集 `change` の版で、B のひと続きのジョブ `run_jobs` のうち `failing` を失敗させると、そのひと続きだけが
/// 元の位置の元の音になり、版が変わると `failing` だけを出し直すこと。 直前の版は `previous`。
#[track_caller]
fn assert_only_the_failed_run_falls_back(
    previous: Vec<Arc<Phrase>>,
    change: impl Fn(Note) -> Note,
    run_jobs: &[Job],
    failing: Job,
) {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    assert!(
        expected_timed(&rig, &previous) != rig.samples,
        "前提: 直前の版は元の音と違う"
    );
    show_and_wait(&mut rig, previous);
    // A と C の音高は、B のひと続き `[14640, 31320)` の前と後ろ
    let edits = |note| raise(5, 100.0)(raise(1, 100.0)(note));
    let next = phrases_with(|note| edits(change(note)));
    let fallen = expected_timed(&rig, &phrases_with(edits));
    let full = expected_timed(&rig, &next);
    let phrase_c: Job = (Kind::Phrase, 32_640);
    let mut jobs = vec![PHRASE_A, phrase_c];
    jobs.extend_from_slice(run_jobs);
    jobs.sort_unstable();
    assert_eq!(jobs_of(&rig, &next), jobs, "前提: 出すジョブ");
    let gates = install_gates(&mut rig);

    rig.show(next.clone());
    assert_eq!(rig.wait_waiting(&gates), jobs);
    rig.release(&gates, failing, Verdict::Fail);
    // 同じひと続きのほかのジョブがまだ動いていても、すぐ元の位置の元の音になる
    assert_bit_identical(&rig.heard_column(), &rig.samples.clone(), "失敗の直後");
    for job in jobs.into_iter().filter(|job| *job != failing) {
        rig.release(&gates, job, Verdict::Pass);
    }

    // ひと続きの始まりの直前と終わりの直後を含めて、全体を比べる
    assert_bit_identical(&rig.heard_column(), &fallen, "B のひと続きだけが元の音");
    rig.assert_plays(BUFFER, &fallen, "失敗した後");
    assert_eq!(rig.loaded.session.render_failures_for_test(), 1);
    let started = rig.started();
    rig.settle();
    assert_eq!(rig.started(), started, "同じ版の間は出し直さない");

    // 版が変わると、また試す
    rig.show(next);
    assert_eq!(rig.wait_waiting(&gates), vec![failing]);
    rig.release(&gates, failing, Verdict::Pass);
    rig.assert_plays(BUFFER, &full, "出し直した後");
    assert_eq!(rig.started(), started + 1);
}

#[test]
fn e7_a_failed_gap_brings_back_only_its_run() {
    assert_only_the_failed_run_falls_back(
        phrases_with(moved_b(240)),
        moved_b(960),
        &[FRONT_GAP, BACK_GAP],
        FRONT_GAP,
    );
}

#[test]
fn e7_a_failed_time_element_brings_back_only_its_run() {
    assert_only_the_failed_run_falls_back(
        phrases_with(b_stretched(240)),
        b_stretched(480),
        &[TIME_B, FRONT_GAP, BACK_GAP],
        TIME_B,
    );
}

/// すべての音符を +960 動かした版。 全体が 1 つのひと続きになる。
fn all_moved(note: Note) -> Note {
    moved(&[1, 2, 3, 4, 5, 6].map(|id| (id, 960, 0)))(note)
}

#[test]
fn e7_a_late_failure_brings_back_the_whole_shifted_run() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    let shifted = phrases_with(all_moved);
    let a_only = phrases_with(|note| raise(1, 100.0)(all_moved(note)));
    let both = phrases_with(|note| raise(3, 100.0)(raise(1, 100.0)(all_moved(note))));
    let (source, expected_shifted, expected_a) = (
        rig.samples.clone(),
        expected_timed(&rig, &shifted),
        expected_timed(&rig, &a_only),
    );
    assert!(expected_a != expected_shifted, "前提: A の音高が聴こえる");
    show_and_wait(&mut rig, shifted);
    assert_bit_identical(
        &rig.heard_column(),
        &expected_shifted,
        "前提: 全部を動かした版",
    );
    let gates = install_gates(&mut rig);

    rig.show(both);
    assert_eq!(rig.wait_waiting(&gates), vec![PHRASE_A, PHRASE_B]);
    rig.release(&gates, PHRASE_A, Verdict::Pass);
    assert_bit_identical(&rig.heard_column(), &expected_a, "A が先に替わる");
    rig.release(&gates, PHRASE_B, Verdict::Fail);

    assert_bit_identical(&rig.heard_column(), &source, "ひと続きの全体が元の音");
    let column = rig.column();
    assert_eq!(column.len(), 1);
    assert_eq!(
        range_of(&column[0]),
        SourceRange {
            start: vox_model::SourceFrame(0),
            end: vox_model::SourceFrame(TOTAL as u64),
        }
    );
    assert!(is_source(&column[0]));
    rig.assert_plays(BUFFER, &source, "B が失敗した後");
}

#[test]
fn e7_a_track_without_a_previous_column_plays_the_original_then_switches() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = switching_rig(&tmp);
    // 結果をキャッシュに残さない (トラックを削除した後、結果を使い回せないように)
    rig.loaded.session.set_render_cache_capacity_for_test(1_000);
    let next = b_moved_a_raised();
    let source = rig.samples.clone();
    let a_only = expected_timed(&rig, &phrases_with(raise(1, 100.0)));
    let full = expected_timed(&rig, &next);
    show_and_wait(&mut rig, next);
    let track = rig.loaded.track;
    assert!(rig.loaded.session.apply(Command::RemoveTrack { track }));
    let gates = install_gates(&mut rig);

    assert!(rig.loaded.session.undo());
    assert_eq!(
        rig.wait_waiting(&gates),
        vec![PHRASE_A, FRONT_GAP, BACK_GAP]
    );
    assert_bit_identical(&rig.heard_column(), &source, "戻した直後");
    rig.release(&gates, FRONT_GAP, Verdict::Pass);
    assert_bit_identical(&rig.heard_column(), &source, "B の前の間だけ");
    rig.release(&gates, PHRASE_A, Verdict::Pass);
    assert_bit_identical(&rig.heard_column(), &a_only, "A の側ができた");
    rig.assert_plays(BUFFER, &a_only, "A の側ができた後の再生");
    rig.release(&gates, BACK_GAP, Verdict::Pass);
    rig.assert_plays(BUFFER, &full, "すべてできた後");
}

// ---- E8 ----

#[test]
fn e8_an_offset_change_starts_no_job() {
    for offset in [-1_000_i64, 1_000] {
        let tmp = TempDir::new("timed-switch");
        let mut rig = marked(&tmp);
        let phrases = b_moved_a_raised();
        let expected = expected_timed(&rig, &phrases);
        show_and_wait(&mut rig, phrases);
        let started = rig.started();
        assert!(started > 0, "前提: レンダリングする版");
        let track = rig.loaded.track;

        assert!(rig.loaded.session.apply(Command::SetOffset {
            track,
            samples: FrameOffset(offset),
        }));
        rig.settle();

        assert_eq!(rig.started(), started, "{offset}: ジョブを出さない");
        let out = rig.loaded.play_from_the_start(BUFFER, offset).left;
        // 音源の外に出る所は今の扱い (無音。 符号は問わない)
        let shift = usize::try_from(offset.unsigned_abs()).expect("小さい値");
        if offset >= 0 {
            assert_eq!(out.len(), TOTAL + shift);
            assert_silent(&out[..shift], "前の無音");
            assert_bit_identical(&out[shift..], &expected, "補正 +1000");
        } else {
            assert_eq!(out.len(), TOTAL);
            assert_bit_identical(&out[..TOTAL - shift], &expected[shift..], "補正 -1000");
            assert_silent(&out[TOTAL - shift..], "後ろの無音");
        }
    }
}

// ---- E9 ----

#[test]
fn e9_a_saved_project_plays_the_same() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = marked(&tmp);
    let phrases = b_moved_a_raised();
    let expected = expected_timed(&rig, &phrases);
    show_and_wait(&mut rig, phrases.clone());
    rig.assert_plays(BUFFER, &expected, "保存の前");
    let dir = tmp.path().join("timed.voxproj");
    assert!(rig.loaded.session.save_project(
        dir.clone(),
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false,
    ));
    rig.wait_until("保存", |session| !session.is_saving());
    // 切り替えの仕組みは保存する内容を持たないので、保存する版はアプリの今の版
    let json = std::fs::read(dir.join("project.json")).expect("project.json");
    let json: serde_json::Value = serde_json::from_slice(&json).expect("JSON");
    assert_eq!(json["schema_version"], 11);
    assert_eq!(vox_io::project::Migrations::default().current_version(), 11);

    // 結果のキャッシュを持たない別のセッションで開く
    let other_tmp = TempDir::new("timed-switch");
    let mut other = Rig::new(&other_tmp);
    assert!(other.loaded.session.open_project(dir).is_some());
    other.wait_until("開く", |session| !session.is_opening());
    other.wait_jobs_finished();

    assert!(other.started() > 0, "開いた側がレンダリングする");
    let tracks = other.loaded.session.document().tracks();
    let opened = tracks[0].analysis.as_ref().expect("解析結果");
    let timing = |phrases: &[Arc<Phrase>]| {
        phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .map(|note| (note.id, note.timing))
            .collect::<Vec<_>>()
    };
    assert_eq!(timing(&opened.phrases), timing(&phrases));
    other.assert_plays(BUFFER, &expected, "開いた後");
}

// ---- E10 ----

#[test]
fn e10_the_uncorrected_stream_stays_at_the_original_position() {
    let tmp = TempDir::new("timed-switch");
    let mut rig = marked(&tmp);
    let phrases = b_moved_a_raised();
    let corrected = expected_timed(&rig, &phrases);
    show_and_wait(&mut rig, phrases);

    rig.loaded
        .session
        .set_compare_target(CompareTarget::Uncorrected);

    let snapshot = Arc::clone(rig.loaded.session.playback().snapshot());
    let uncorrected = snapshot.tracks[0].uncorrected.as_ref().expect("補正前の列");
    assert_eq!(uncorrected.len(), 1);
    assert_eq!(uncorrected[0].output_start(), 0);
    assert_eq!(uncorrected[0].output_end(), TOTAL as u64);
    assert!(matches!(
        uncorrected[0].content,
        SegmentContent::Source { source_start, .. } if source_start.0 == 0
    ));
    // 出力は、補正後と、元の位置の音源の和
    let both: Vec<f32> = corrected
        .iter()
        .zip(&rig.samples)
        .map(|(corrected, source)| corrected + source)
        .collect();
    rig.assert_plays(BUFFER, &both, "補正後と補正前の和");
}
