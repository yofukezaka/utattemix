//! 開始位置と長さを変える操作の計画のテスト (f119 の P1〜P8)。
//!
//! 総当たりの素朴な計算 (`naive`) は、design doc の `### 操作の共通の決まり: 書く値` と
//! `### 操作の共通の決まり: 動かせる範囲` だけから書く。 `timing_plan.rs` の関数は使わず、δ ごとに
//! `resolve_time_map` を呼ぶ。

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use vox_model::{
    AnalysisFrames, FrameClass, GapLimits, PlacementSolver, TimeMap, TimeMapInput, TimeMapParams,
    resolve_time_map,
};

use crate::render_playback_tests::{Rig, phrases_with};
use crate::test_support::TempDir;
use crate::timing_plan::{TimingEdit, TimingPlan, TimingStep, plan_timing};
use crate::{
    AnalysisHash, Cents, Command, FrameCount, Layered, Note, NoteId, OutputSpan, Phrase,
    SourceFrame, SourceRange, TimingLayers, TrackFrame, TrackId, TrackRole,
};

const T1: TrackId = TrackId(1);

/// 音符の (元の開始, 元の終わり, `manual` の (開始, 長さ))。
type Spec = (u64, u64, Option<(i64, u64)>);

/// 解決した後の (開始, 長さ)。
type Spans = Vec<(i64, u64)>;

fn note(id: u64, start: u64, end: u64, manual: Option<(i64, u64)>) -> Note {
    let unit = Layered {
        base: 1.0,
        auto: None,
        manual: None,
    };
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Layered {
            base: Cents(6000.0),
            auto: None,
            manual: None,
        },
        modulation_scale: unit.clone(),
        drift_scale: unit.clone(),
        gain_db: unit,
        confidence: 1.0,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(end - start),
            },
            manual: manual.map(|(start, len)| OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            }),
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

/// 音符の中が有声、間が無音の曲。 音符の識別子は、順に 1 から。
#[derive(Clone)]
struct Song {
    rate: u32,
    source_len: u64,
    notes: Vec<Note>,
    frames: Arc<AnalysisFrames>,
}

impl Song {
    fn new(rate: u32, source_len: u64, specs: &[Spec]) -> Song {
        let len = usize::try_from(source_len).expect("曲の長さ");
        let mut class = vec![FrameClass::Silence; len];
        for &(start, end, _) in specs {
            class[start as usize..end as usize].fill(FrameClass::Voiced);
        }
        let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
        let frames = AnalysisFrames::new(
            rate,
            1,
            1,
            class
                .iter()
                .map(|class| voiced(class).then_some(Cents(6000.0)))
                .collect(),
            vec![None; len],
            class
                .iter()
                .map(|class| if voiced(class) { 1.0 } else { 0.0 })
                .collect(),
            class
                .iter()
                .map(|class| if voiced(class) { -10.0 } else { -60.0 })
                .collect(),
            class,
        )
        .expect("解析のフレームの値");
        let notes = specs
            .iter()
            .enumerate()
            .map(|(index, &(start, end, manual))| note(index as u64 + 1, start, end, manual))
            .collect();
        Song {
            rate,
            source_len,
            notes,
            frames: Arc::new(frames),
        }
    }

    fn phrases(&self) -> Vec<Arc<Phrase>> {
        Phrase::new(self.notes.clone())
            .map(Arc::new)
            .into_iter()
            .collect()
    }

    /// `notes` の時間マップを求めて `read` に渡す。
    fn with_input<T>(&self, read: impl FnOnce(&TimeMapInput) -> T) -> T {
        let phrases = self.phrases();
        let params = TimeMapParams::default();
        read(&TimeMapInput {
            phrases: &phrases,
            frames: Some(&self.frames),
            source_len: FrameCount(self.source_len),
            sample_rate: self.rate,
            params: &params,
        })
    }

    fn time_map(&self) -> TimeMap {
        self.with_input(resolve_time_map)
    }

    fn spans(&self) -> Spans {
        self.time_map()
            .notes()
            .iter()
            .map(|note| (note.span.start.0, note.span.len.0))
            .collect()
    }

    fn try_plan(&self, ids: &[u64], edit: TimingEdit) -> Option<TimingPlan> {
        self.try_plan_from(&self.time_map(), ids, edit)
    }

    /// `try_plan` と同じで、求めてある M0 を渡す。
    fn try_plan_from(&self, m0: &TimeMap, ids: &[u64], edit: TimingEdit) -> Option<TimingPlan> {
        let ids: Vec<NoteId> = ids.iter().map(|&id| NoteId(id)).collect();
        self.with_input(|input| plan_timing(T1, input, m0, &ids, edit))
    }

    #[track_caller]
    fn plan(&self, ids: &[u64], edit: TimingEdit) -> TimingPlan {
        let plan = self.try_plan(ids, edit);
        assert!(plan.is_some(), "計画が作れない");
        plan.expect("計画")
    }

    #[track_caller]
    fn range(&self, ids: &[u64], edit: TimingEdit) -> (i64, i64) {
        let range = self.plan(ids, edit).range();
        (*range.start(), *range.end())
    }

    /// `step` のコマンドを当てた曲。
    fn applied(&self, step: &TimingStep) -> Song {
        let mut song = self.clone();
        for (id, span) in timings(&step.command) {
            let note = song.notes.iter_mut().find(|note| note.id.0 == id);
            note.expect("知っている音符").timing.manual = Some(OutputSpan {
                start: TrackFrame(span.0),
                len: FrameCount(span.1),
            });
        }
        song
    }
}

/// コマンドが書く (識別子, (開始, 長さ))。 コマンドがなければ空。
#[track_caller]
fn timings(command: &Option<Command>) -> Vec<(u64, (i64, u64))> {
    match command {
        None => Vec::new(),
        Some(Command::SetNoteTimings { track, timings }) => {
            assert_eq!(*track, T1);
            timings
                .iter()
                .map(|(id, span)| (id.0, (span.start.0, span.len.0)))
                .collect()
        }
        Some(other) => panic!("違うコマンド: {other:?}"),
    }
}

/// 1000 Hz の曲 (1 フレーム = 1 ms。 出だし 50、最短 100、短い間の上限 10)。
fn song(specs: &[Spec]) -> Song {
    Song::new(1000, 3000, specs)
}

/// 間が 100 の手で決めていない音符 A・B・C。
fn three_apart() -> Song {
    song(&[(1000, 1300, None), (1400, 1700, None), (1800, 2100, None)])
}

// ---- 代表の配置 (literal) ----

#[test]
fn p1_move_shrinks_only_after_the_long_gap_is_used_up() {
    let song = three_apart();
    let plan = song.plan(&[2], TimingEdit::Move);
    assert_eq!(plan.range(), -290..=290);
    let step = plan.step(50);
    assert_eq!(step.delta, 50);
    assert_eq!(timings(&step.command), vec![(2, (1450, 300))]);
    // 後ろの間が G (10) ちょうどまでは長さが変わらず、その 1 フレーム先から縮む。 書く長さは変わらない。
    let at_limit = plan.step(90);
    assert_eq!(song.applied(&at_limit).spans()[1], (1490, 300));
    let beyond = plan.step(91);
    assert_eq!(timings(&beyond.command), vec![(2, (1491, 300))]);
    assert_eq!(song.applied(&beyond).spans()[1], (1491, 299));
}

#[test]
fn p1_move_stops_where_the_next_note_of_a_lengthened_note_is_at_its_min() {
    // B は 400 に延ばしてあり、手で決めていない X (最短 100) を挟んで、手で決めた D が続く。
    let song = song(&[
        (1000, 1300, Some((1000, 400))),
        (1300, 1600, None),
        (1600, 1900, Some((1600, 300))),
    ]);
    assert_eq!(song.spans(), vec![(1000, 400), (1400, 200), (1600, 300)]);
    // +100 で X が最短。 +101 では B が縮むことになるので許さない。
    assert_eq!(song.range(&[1], TimingEdit::Move), (-995, 100));
}

#[test]
fn p1_a_note_resolved_shorter_than_its_manual_len_can_grow_back() {
    let song = song(&[
        (1000, 1300, Some((1000, 600))),
        (1300, 1600, None),
        (1600, 1900, Some((1600, 300))),
    ]);
    assert_eq!(song.spans(), vec![(1000, 500), (1500, 100), (1600, 300)]);
    let plan = song.plan(&[1], TimingEdit::Move);
    assert_eq!(plan.range(), -995..=0);
    let step = plan.step(-300);
    assert_eq!(timings(&step.command), vec![(1, (700, 600))]);
    assert_eq!(song.applied(&step).spans()[0], (700, 600));
}

#[test]
fn p2_a_base_that_moves_a_displaced_note_allows_only_zero() {
    // A は 1300 に置きたいが、B が最短でも 1200 までしか置けない。 B に値を書くと A が動く。
    let song = song(&[
        (1000, 1300, Some((1300, 300))),
        (1300, 1600, None),
        (1600, 1900, None),
    ]);
    assert_eq!(song.spans(), vec![(1200, 300), (1500, 100), (1600, 300)]);
    for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
        let plan = song.plan(&[2], edit);
        assert_eq!(plan.range(), 0..=0);
        for desired in [-1, 0, 1] {
            let step = plan.step(desired);
            assert_eq!((step.delta, step.command), (0, None));
        }
    }
    // A も一緒に選ぶと、基準の版が M0 と同じになって動かせる。
    assert_eq!(song.range(&[1, 2], TimingEdit::Move), (-1195, 200));
}

#[test]
fn p3_right_edge_changes_the_head_of_each_column_and_shifts_the_rest() {
    // B と C は短い間 (10) を挟んで 1 つの列、D は長い間の後ろの別の列。
    let song = song(&[
        (1000, 1300, None),
        (1400, 1700, None),
        (1710, 2010, None),
        (2110, 2410, None),
    ]);
    let plan = song.plan(&[2, 3, 4], TimingEdit::RightEdge);
    // 左は B と D が最短になる所。 右は C と D の間が G になる所。
    assert_eq!(plan.range(), -200..=90);
    let step = plan.step(50);
    assert_eq!(
        timings(&step.command),
        vec![(2, (1400, 350)), (3, (1760, 300)), (4, (2110, 350))]
    );
    assert_eq!(
        song.applied(&step).spans(),
        vec![(1000, 300), (1400, 350), (1760, 300), (2110, 350)]
    );
}

#[test]
fn p1_a_note_shrunk_against_the_song_end_does_not_grow_past_its_len() {
    // B は、延ばした Z に押されて、曲の終わりとの間 0 のまま 150 に縮んでいる。 前へ動かすと開始は δ だけ動けるが、
    // 長さが M0 (書く長さと同じ) を超えるので許さない。
    let song = song(&[(2400, 2700, Some((2400, 450))), (2700, 3000, None)]);
    assert_eq!(song.spans(), vec![(2400, 450), (2850, 150)]);
    assert_eq!(song.range(&[2], TimingEdit::Move), (0, 0));
}

#[test]
fn p3_columns_are_split_one_frame_past_the_short_gap_max() {
    // 間が 0、1、短い間の上限 (10) ちょうどなら B は A の列の 2 つ目、11 なら別の列の先頭。
    for (gap, b) in [
        (0, (1301, 300)),
        (1, (1302, 300)),
        (10, (1311, 300)),
        (11, (1311, 301)),
    ] {
        let song = song(&[(1000, 1300, None), (1300 + gap, 1600 + gap, None)]);
        let step = song.plan(&[1, 2], TimingEdit::RightEdge).step(1);
        assert_eq!(
            timings(&step.command),
            vec![(1, (1000, 301)), (2, b)],
            "間 {gap}"
        );
    }
}

#[test]
fn p3_right_edge_does_not_push_the_head_of_a_later_column() {
    // A・B の列を延ばすと、最短の C を挟んで、別の列の先頭 D (伸ばせない) が後ろへ送られる。 D の右端は +δ に
    // なるが、列の先頭の開始が動くので許さない。
    let song = song(&[
        (1000, 1300, None),
        (1300, 1600, Some((1600, 300))),
        (1600, 1900, None),
        (1910, 1950, None),
    ]);
    assert_eq!(
        song.spans(),
        vec![(1000, 500), (1500, 300), (1800, 100), (1910, 40)]
    );
    assert_eq!(song.range(&[1, 2, 4], TimingEdit::RightEdge), (0, 0));
}

#[test]
fn p5_the_whole_selection_stops_when_one_note_reaches_its_limit() {
    let song = three_apart();
    assert_eq!(song.range(&[1], TimingEdit::Move), (-995, 290));
    assert_eq!(song.range(&[3], TimingEdit::Move), (-290, 890));
    let plan = song.plan(&[1, 3], TimingEdit::Move);
    assert_eq!(plan.range(), -290..=290);
    assert_eq!(plan.step(291).delta, 290);
    assert_eq!(plan.step(-291).delta, -290);
    assert_eq!(
        timings(&plan.step(291).command),
        vec![(1, (1290, 300)), (3, (2090, 300))]
    );
}

#[test]
fn p6_pushing_into_a_hand_placed_note_shrinks_and_can_be_undone_by_hand() {
    // C がつながる場合と、短い間を挟む場合。
    for c in [(1600, 1900), (1610, 1910)] {
        let song = song(&[
            (1000, 1300, None),
            (1300, 1600, None),
            (c.0, c.1, Some((c.0 as i64, 300))),
        ]);
        let plan = song.plan(&[2], TimingEdit::Move);
        assert_eq!(plan.range(), -200..=200, "C {c:?}");
        let pushed = song.applied(&plan.step(1000));
        assert_eq!(
            pushed.spans()[1..],
            [(1500, 100), (c.0 as i64, 300)],
            "C {c:?}"
        );
        let back = pushed.plan(&[2], TimingEdit::Move);
        assert_eq!(back.range(), -400..=0, "C {c:?}");
        let step = back.step(-200);
        assert_eq!(timings(&step.command), vec![(2, (1300, 300))]);
        assert_eq!(pushed.applied(&step).spans(), song.spans(), "C {c:?}");
    }
}

#[test]
fn p7_a_hand_placed_note_behind_an_auto_note_is_not_pushed() {
    let song = song(&[
        (1000, 1300, None),
        (1300, 1600, None),
        (1600, 1900, Some((1600, 300))),
    ]);
    // +200 で挟まれた X が最短 (100)。 +201 では D が後ろへ送られる。
    assert_eq!(song.range(&[1], TimingEdit::Move), (-995, 200));
}

#[test]
fn p8_right_edge_keeps_the_end_of_the_hand_placed_next() {
    for c in [(1600, 1900), (1610, 1910)] {
        let song = song(&[
            (1000, 1300, None),
            (1300, 1600, None),
            (c.0, c.1, Some((c.0 as i64, 300))),
        ]);
        let plan = song.plan(&[2], TimingEdit::RightEdge);
        // 左は B が、右は C が最短になる所。
        assert_eq!(plan.range(), -200..=200, "C {c:?}");
        let step = plan.step(50);
        assert_eq!(
            timings(&step.command),
            vec![(2, (1300, 350)), (3, (c.0 as i64 + 50, 250))]
        );
        assert_eq!(
            song.applied(&step).spans(),
            vec![(1000, 300), (1300, 350), (c.0 as i64 + 50, 250)]
        );
    }
}

#[test]
fn p4_an_unstretchable_auto_next_or_a_fixed_song_end_allows_only_zero() {
    for c in [(1600, 1640), (1610, 1650)] {
        let song = song(&[(1300, 1600, None), (c.0, c.1, None)]);
        assert_eq!(song.range(&[1], TimingEdit::Move), (0, 0), "C {c:?}");
    }
    // 曲の終わりとの間が 0 フレーム。
    let last = song(&[(2700, 3000, None)]);
    assert_eq!(last.range(&[1], TimingEdit::Move), (0, 0));
}

#[test]
fn p4_huge_values_stay_inside_the_range() {
    let song = song(&[
        (1000, 1300, Some((i64::MIN, u64::MAX))),
        (1400, 1700, Some((1400, u64::MAX))),
        (1800, 2100, Some((i64::MAX, 1))),
    ]);
    for ids in [vec![1u64], vec![2], vec![3], vec![1, 2, 3]] {
        for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
            let plan = song.plan(&ids, edit);
            let range = plan.range();
            assert!(range.contains(&0), "{ids:?} {edit:?}");
            assert_eq!(plan.step(i64::MAX).delta, *range.end(), "{ids:?} {edit:?}");
            assert_eq!(
                plan.step(i64::MIN).delta,
                *range.start(),
                "{ids:?} {edit:?}"
            );
        }
    }
    // 本体の操作は、手の値の長さをそのまま書く。
    let plan = song.plan(&[2], TimingEdit::Move);
    assert!(*plan.range().end() > 0);
    let written = timings(&plan.step(1).command);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].1.1, u64::MAX);
}

#[test]
fn p5_order_and_duplicates_of_the_selection_do_not_matter() {
    let song = three_apart();
    for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
        let sorted = song.plan(&[2, 3], edit);
        let shuffled = song.plan(&[3, 2, 2, 3], edit);
        assert_eq!(sorted.range(), shuffled.range(), "{edit:?}");
        assert!(*sorted.range().end() >= 30, "{edit:?}");
        assert_eq!(sorted.step(30), shuffled.step(30), "{edit:?}");
        assert_eq!(timings(&sorted.step(30).command).len(), 2, "{edit:?}");
    }
}

#[test]
fn p4_no_plan_without_a_selection_or_ordered_notes_or_frames() {
    let song = three_apart();
    assert!(song.try_plan(&[1], TimingEdit::Move).is_some());
    assert!(song.try_plan(&[], TimingEdit::Move).is_none());
    assert!(song.try_plan(&[1, 9], TimingEdit::Move).is_none());
    let mut reversed = song.clone();
    reversed.notes.reverse();
    assert!(reversed.try_plan(&[1], TimingEdit::Move).is_none());
    let m0 = song.time_map();
    let without_frames = song.with_input(|input| {
        let input = TimeMapInput {
            frames: None,
            ..input.clone()
        };
        plan_timing(T1, &input, &m0, &[NoteId(1)], TimingEdit::Move)
    });
    assert!(without_frames.is_none());
}

#[test]
fn p4_session_plans_from_the_current_version() {
    let tmp = TempDir::new("timing-plan");
    let mut rig = Rig::new(&tmp);
    rig.show(phrases_with(|note| note));
    let track = rig.loaded.track;
    let session = &mut rig.loaded.session;
    let start_of = |session: &crate::Session| {
        let map = session.time_map(track).expect("時間マップ");
        map.note(NoteId(4)).expect("音符").span.start.0
    };
    assert_eq!(start_of(session), 24_000);
    let plan = session.plan_timing(track, &[NoteId(4)], TimingEdit::Move);
    assert!(plan.is_some(), "計画が作れない");
    let step = plan.expect("計画").step(480);
    assert_eq!(step.delta, 480);
    assert!(session.apply(step.command.expect("コマンド")));
    assert_eq!(start_of(session), 24_480);

    let edit = TimingEdit::Move;
    assert!(session.plan_timing(track, &[], edit).is_none());
    assert!(session.plan_timing(track, &[NoteId(99)], edit).is_none());
    assert!(
        session
            .plan_timing(TrackId(99), &[NoteId(4)], edit)
            .is_none()
    );
    // 歌ってみたボーカルでないトラック
    assert!(session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source: rig.source,
        name: "k".to_string(),
    }));
    let karaoke = session.document().tracks()[1].id;
    assert!(session.plan_timing(karaoke, &[NoteId(4)], edit).is_none());
    // 解析のフレームの値がない
    rig.show_analysis(AnalysisHash([9; 32]), phrases_with(|note| note));
    let session = &rig.loaded.session;
    assert!(session.plan_timing(track, &[NoteId(4)], edit).is_none());
}

// ---- 総当たり ----

/// 総当たりの曲のサンプルレート。 出だし 10、最短 20、残す母音 10、短い間の上限 2 フレーム。
const SMALL_RATE: u32 = 200;
const SHORT_GAP_MAX: u64 = 2;

/// 音符の形。 (元の長さ, `manual` の (元の開始からのずれ, 長さ))。
type Variant = (u64, Option<(i64, u64)>);

const AUTO: Variant = (30, None);
/// 出だし (10) より短く、伸ばせない。
const SHORT: Variant = (8, None);
const AT_PLACE: Variant = (30, Some((0, 30)));
const EARLIER: Variant = (30, Some((-15, 30)));
const LATER: Variant = (30, Some((15, 30)));
const LENGTHENED: Variant = (30, Some((0, 45)));
const SHORT_LATER: Variant = (8, Some((15, 8)));
/// 最短 (20) より短い値。
const BELOW_MIN: Variant = (30, Some((0, 5)));

/// 音符の形と間の長さを掛け合わせた曲の組。
struct Family {
    notes: usize,
    variants: &'static [Variant],
    /// 曲の頭の間。
    heads: &'static [u64],
    /// 音符どうしの間。
    gaps: &'static [u64],
    /// 曲の終わりの間。
    tails: &'static [u64],
}

/// 間は 0、1、短い間の上限ちょうど (2)、その 1 フレーム先 (3)、長い間 (12)。
const FAMILIES: [Family; 3] = [
    Family {
        notes: 3,
        variants: &[
            AUTO,
            SHORT,
            AT_PLACE,
            EARLIER,
            LATER,
            LENGTHENED,
            SHORT_LATER,
            BELOW_MIN,
        ],
        heads: &[0, 12],
        gaps: &[0, 1, 2, 3, 12],
        tails: &[0, 12],
    },
    Family {
        notes: 4,
        variants: &[AUTO, SHORT, EARLIER, LATER, LENGTHENED],
        heads: &[0, 12],
        gaps: &[0, 2, 12],
        tails: &[0, 12],
    },
    Family {
        notes: 5,
        variants: &[AUTO, SHORT, EARLIER, LATER],
        heads: &[12],
        gaps: &[0, 12],
        tails: &[0, 12],
    },
];

impl Family {
    fn scene_count(&self) -> usize {
        self.variants.len().pow(self.notes as u32)
            * self.gaps.len().pow(self.notes as u32 - 1)
            * self.heads.len()
            * self.tails.len()
    }

    fn scene(&self, mut index: usize) -> Song {
        let mut pick = |count: usize| {
            let picked = index % count;
            index /= count;
            picked
        };
        let mut cursor = self.heads[pick(self.heads.len())];
        let tail = self.tails[pick(self.tails.len())];
        let mut specs = Vec::with_capacity(self.notes);
        for i in 0..self.notes {
            if i > 0 {
                cursor += self.gaps[pick(self.gaps.len())];
            }
            let (len, manual) = self.variants[pick(self.variants.len())];
            let manual = manual.map(|(offset, len)| (cursor as i64 + offset, len));
            specs.push((cursor, cursor + len, manual));
            cursor += len;
        }
        Song::new(SMALL_RATE, cursor + tail, &specs)
    }
}

/// design の文だけから書いた素朴な計算。
struct Naive<'a> {
    song: &'a Song,
    m0: &'a Spans,
    selected: &'a [bool],
    edit: TimingEdit,
}

impl Naive<'_> {
    /// 間の (元の) 長さ。 `i` は後ろの音符の番号。
    fn gap_before(&self, i: usize) -> u64 {
        self.song.notes[i].src.start.0 - self.song.notes[i - 1].src.end.0
    }

    /// つながるか短い間を挟んで、前の音符に続くか。
    fn continues(&self, i: usize) -> bool {
        i > 0 && self.gap_before(i) <= SHORT_GAP_MAX
    }

    fn hand(&self, i: usize) -> bool {
        self.song.notes[i].timing.manual.is_some()
    }

    /// 右端のドラッグの、列の先頭。
    fn is_column_head(&self, i: usize) -> bool {
        self.selected[i] && !(self.continues(i) && self.selected[i - 1])
    }

    /// 右端のドラッグで値を書く C。
    fn is_written_next(&self, i: usize) -> bool {
        self.edit == TimingEdit::RightEdge
            && !self.selected[i]
            && self.hand(i)
            && self.continues(i)
            && self.selected[i - 1]
    }

    /// δ で書く値 (番号, (開始, 長さ))。
    fn written(&self, delta: i64) -> Vec<(usize, (i64, u64))> {
        let len = |value: i128| u64::try_from(value.max(0)).expect("長さ");
        let mut written = Vec::new();
        for i in 0..self.song.notes.len() {
            let (start0, len0) = self.m0[i];
            match self.edit {
                TimingEdit::Move if self.selected[i] => {
                    let kept = self.song.notes[i].timing.manual.map(|manual| manual.len.0);
                    written.push((i, (start0 + delta, kept.unwrap_or(len0))));
                }
                TimingEdit::Move => {}
                TimingEdit::RightEdge if self.is_column_head(i) => {
                    written.push((i, (start0, len(i128::from(len0) + i128::from(delta)))));
                }
                TimingEdit::RightEdge if self.selected[i] => {
                    written.push((i, (start0 + delta, len0)));
                }
                TimingEdit::RightEdge if self.is_written_next(i) => {
                    let shorter = len(i128::from(len0) - i128::from(delta));
                    written.push((i, (start0 + delta, shorter)));
                }
                TimingEdit::RightEdge => {}
            }
        }
        written
    }

    /// δ の値を書いた曲。
    fn song_at(&self, delta: i64) -> Song {
        let mut song = self.song.clone();
        for (i, (start, len)) in self.written(delta) {
            song.notes[i].timing.manual = Some(OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            });
        }
        song
    }

    /// δ の版の配置が、動かせる範囲の条件をすべて満たすか。
    fn holds(&self, delta: i64, spans: &Spans) -> bool {
        let count = self.song.notes.len();
        let delta_wide = i128::from(delta);
        let written = self.written(delta);
        for i in 0..count {
            let (start, len) = spans[i];
            let (start0, len0) = self.m0[i];
            let end = i128::from(start) + i128::from(len);
            let end0 = i128::from(start0) + i128::from(len0);
            match self.edit {
                TimingEdit::Move if self.selected[i] => {
                    if i128::from(start) != i128::from(start0) + delta_wide {
                        return false;
                    }
                    let next_auto = i + 1 < count
                        && !self.selected[i + 1]
                        && !self.hand(i + 1)
                        && self.continues(i + 1);
                    let fixed_tail =
                        i + 1 == count && self.song.notes[i].src.end.0 == self.song.source_len;
                    if next_auto || fixed_tail {
                        let wrote = written.iter().find(|entry| entry.0 == i).expect("書く").1.1;
                        if len < len0 || len > len0.max(wrote) {
                            return false;
                        }
                    }
                }
                TimingEdit::Move => {}
                TimingEdit::RightEdge => {
                    if self.selected[i] && end != end0 + delta_wide {
                        return false;
                    }
                    if self.is_column_head(i) && start != start0 {
                        return false;
                    }
                    if self.is_written_next(i) && end != end0 {
                        return false;
                    }
                }
            }
            // 書き換えない手で決めた音符の開始が、値から遠ざからない。
            if !written.iter().any(|entry| entry.0 == i)
                && let Some(manual) = self.song.notes[i].timing.manual
            {
                let value = i128::from(manual.start.0);
                if (i128::from(start) - value).abs() > (i128::from(start0) - value).abs() {
                    return false;
                }
            }
        }
        true
    }
}

/// 素朴な計算の結果。
struct NaiveRange {
    /// 基準の版の配置。
    base: Spans,
    lo: i64,
    hi: i64,
    /// 範囲の中の δ と配置。
    inside: Vec<(i64, Spans)>,
}

impl Naive<'_> {
    fn range(&self) -> NaiveRange {
        let base = self.song_at(0).spans();
        let mut result = NaiveRange {
            base,
            lo: 0,
            hi: 0,
            inside: Vec::new(),
        };
        if result.base != *self.m0 {
            return result;
        }
        assert!(self.holds(0, &result.base), "δ = 0 は条件を満たす");
        result.inside.push((0, result.base.clone()));
        for direction in [1i64, -1] {
            let mut delta = direction;
            loop {
                let spans = self.song_at(delta).spans();
                if !self.holds(delta, &spans) {
                    break;
                }
                assert!(delta.unsigned_abs() <= self.song.source_len);
                if direction > 0 {
                    result.hi = delta;
                } else {
                    result.lo = delta;
                }
                result.inside.push((delta, spans));
                delta += direction;
            }
        }
        result
    }

    /// 範囲の外の、条件がまた満たされる δ。
    fn holds_again(&self, range: &NaiveRange) -> Option<i64> {
        if range.base != *self.m0 {
            return None;
        }
        let limit = self.song.source_len as i64;
        (range.hi + 2..=limit)
            .chain((-limit..=range.lo - 2).rev())
            .find(|&delta| self.holds(delta, &self.song_at(delta).spans()))
    }
}

/// 総当たりの数えたもの。
#[derive(Default)]
struct Tally {
    cases: AtomicU64,
    movable: AtomicU64,
    mismatched: AtomicU64,
    resolved: AtomicU64,
    round_trips: AtomicU64,
    holds_again: AtomicUsize,
}

/// 1 つの曲の、選び方と操作によらないもの。
struct Scene {
    song: Song,
    map: TimeMap,
    m0: Spans,
    /// 間の配置の材料 (時間マップの G)。
    gaps: Vec<GapLimits>,
}

impl Scene {
    fn new(song: Song) -> Scene {
        let map = song.time_map();
        let m0 = song.spans();
        let gaps = song.with_input(|input| {
            let solver = PlacementSolver::new(input).expect("順に並んだ音符");
            solver.gaps().to_vec()
        });
        Scene {
            song,
            map,
            m0,
            gaps,
        }
    }
}

/// 1 つの曲の 1 つの選び方と操作を、素朴な計算と比べる。
fn check_case(scene: &Scene, mask: u32, edit: TimingEdit, scan_beyond: bool, tally: &Tally) {
    let Scene {
        song,
        map,
        m0,
        gaps,
    } = scene;
    let count = song.notes.len();
    let selected: Vec<bool> = (0..count).map(|i| mask & (1 << i) != 0).collect();
    let ids: Vec<u64> = (0..count as u64)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| i + 1)
        .collect();
    let naive = Naive {
        song,
        m0,
        selected: &selected,
        edit,
    };
    let expected = naive.range();
    let plan = song.try_plan_from(map, &ids, edit);
    assert!(plan.is_some(), "計画が作れない");
    let plan = plan.expect("計画");
    let context = || {
        let specs: Vec<Spec> = song
            .notes
            .iter()
            .map(|note| {
                let manual = note.timing.manual.map(|m| (m.start.0, m.len.0));
                (note.src.start.0, note.src.end.0, manual)
            })
            .collect();
        format!("N {} {specs:?} 選択 {ids:?} {edit:?}", song.source_len)
    };
    // P4
    assert_eq!(
        plan.range(),
        expected.lo..=expected.hi,
        "範囲: {}",
        context()
    );
    tally.cases.fetch_add(1, Ordering::Relaxed);
    tally
        .resolved
        .fetch_add(expected.inside.len() as u64, Ordering::Relaxed);
    if expected.lo < expected.hi {
        tally.movable.fetch_add(1, Ordering::Relaxed);
    }
    // P5
    assert_eq!(plan.step(i64::MAX).delta, expected.hi, "{}", context());
    assert_eq!(plan.step(i64::MIN).delta, expected.lo, "{}", context());
    // P2: δ = 0 はコマンドなし。 書く値は、端と 0 の隣で確かめる。
    assert_eq!(plan.step(0).command, None, "{}", context());
    for delta in [expected.lo, expected.hi, -1, 1] {
        let delta = delta.clamp(expected.lo, expected.hi);
        let step = plan.step(delta);
        assert_eq!(step.delta, delta, "{}", context());
        let written: Vec<(u64, (i64, u64))> = if delta == 0 {
            Vec::new()
        } else {
            naive
                .written(delta)
                .into_iter()
                .map(|(i, span)| (i as u64 + 1, span))
                .collect()
        };
        assert_eq!(timings(&step.command), written, "δ {delta}: {}", context());
    }
    if expected.base != *m0 {
        tally.mismatched.fetch_add(1, Ordering::Relaxed);
        check_mismatch(&naive, &expected.base, &context);
    }
    for (delta, spans) in &expected.inside {
        check_inside(&naive, gaps, *delta, spans, &context);
    }
    check_round_trip(&naive, &plan, &expected, &ids, tally, &context);
    if scan_beyond && let Some(delta) = naive.holds_again(&expected) {
        tally.holds_again.fetch_add(1, Ordering::Relaxed);
        eprintln!(
            "条件が途切れた先でまた満たされる: 範囲 {}..={}、δ {delta}: {}",
            expected.lo,
            expected.hi,
            context()
        );
    }
}

/// P2: 基準の版が M0 と違う配置には、値の位置に置けずにいて、基準の版で開始が動く、値を書かない手で決めた
/// 音符がある。 本体の操作では、それを選択に加えていくと、基準の版が M0 と同じになる。
fn check_mismatch(naive: &Naive, base: &Spans, context: &dyn Fn() -> String) {
    let displaced_and_moved = |naive: &Naive, base: &Spans| -> Vec<usize> {
        let written: Vec<usize> = naive.written(0).iter().map(|entry| entry.0).collect();
        (0..naive.song.notes.len())
            .filter(|&i| {
                !written.contains(&i)
                    && naive.song.notes[i].timing.manual.is_some_and(|manual| {
                        manual.start.0 != naive.m0[i].0 && base[i].0 != naive.m0[i].0
                    })
            })
            .collect()
    };
    let mut selected = naive.selected.to_vec();
    let mut base = base.clone();
    while base != *naive.m0 {
        let current = Naive {
            selected: &selected,
            song: naive.song,
            m0: naive.m0,
            edit: naive.edit,
        };
        let causes = displaced_and_moved(&current, &base);
        assert!(!causes.is_empty(), "原因の音符がない: {}", context());
        if naive.edit != TimingEdit::Move {
            return;
        }
        for i in causes {
            selected[i] = true;
        }
        base = Naive {
            selected: &selected,
            song: naive.song,
            m0: naive.m0,
            edit: naive.edit,
        }
        .song_at(0)
        .spans();
    }
}

/// P1・P3: 範囲の中の δ の配置。
fn check_inside(
    naive: &Naive,
    limits: &[GapLimits],
    delta: i64,
    spans: &Spans,
    context: &dyn Fn() -> String,
) {
    let song = naive.song;
    let count = song.notes.len();
    for i in 0..count {
        let (start, len) = spans[i];
        let (start0, len0) = naive.m0[i];
        match naive.edit {
            TimingEdit::Move if naive.selected[i] => {
                assert_eq!(start, start0 + delta, "δ {delta}: {}", context());
                if len < len0 {
                    // 縮むのは、後ろの長い間が G になった後と、続く手で決めた音符に当たるときだけ。
                    let end = start as u64 + len;
                    let next_start = if i + 1 < count {
                        spans[i + 1].0 as u64
                    } else {
                        song.source_len
                    };
                    let long_gap_used_up =
                        !limits[i + 1].keeps_len() && next_start - end == limits[i + 1].limit_len;
                    let next_hand = i + 1 < count
                        && naive.continues(i + 1)
                        && !naive.selected[i + 1]
                        && naive.hand(i + 1);
                    // 続く選んだ音符がある列では、後ろの音符が縮んで、前の音符も一緒に縮むことはない。
                    assert!(
                        long_gap_used_up || next_hand,
                        "δ {delta} で音符 {} が縮む: {}",
                        i + 1,
                        context()
                    );
                }
            }
            TimingEdit::Move => {}
            TimingEdit::RightEdge if naive.is_column_head(i) => {
                let expected = (start0, len0.saturating_add_signed(delta));
                assert_eq!((start, len), expected, "δ {delta}: {}", context());
            }
            TimingEdit::RightEdge if naive.selected[i] => {
                assert_eq!(
                    (start, len),
                    (start0 + delta, len0),
                    "δ {delta}: {}",
                    context()
                );
            }
            TimingEdit::RightEdge => {}
        }
        // 選んだ音符のすぐ隣でない音符は、手で決めた音符の 2 つの変化 (延ばした長さが戻る、値の位置の方へ
        // 戻る) と、その隣でなければ動かない。
        let near_selected =
            (i.saturating_sub(1)..=(i + 1).min(count - 1)).any(|j| naive.selected[j]);
        if !near_selected && spans[i] != naive.m0[i] {
            let explained = (i.saturating_sub(1)..=(i + 1).min(count - 1)).any(|j| {
                song.notes[j].timing.manual.is_some_and(|manual| {
                    let src_len = song.notes[j].src.end.0 - song.notes[j].src.start.0;
                    // 延ばした音符は、B が近づけばもとの長さの方へ、離れれば手の値の長さの方へ戻る。
                    manual.len.0 > src_len
                        || naive.m0[j].1 > src_len
                        || naive.m0[j].0 != manual.start.0
                })
            });
            assert!(
                explained,
                "δ {delta} で離れた音符 {} が動く: {}",
                i + 1,
                context()
            );
        }
    }
}

/// P6: B だけを後ろへ押し当てた後、2 回目の操作で同じ量だけ戻すと、もとの配置に戻る (B のすぐ後ろに手で
/// 決めた音符が続く場合。 1 回目で書かない手で決めた音符が値の位置の方へ戻った場合は除く)。
fn check_round_trip(
    naive: &Naive,
    plan: &TimingPlan,
    range: &NaiveRange,
    ids: &[u64],
    tally: &Tally,
    context: &dyn Fn() -> String,
) {
    let count = naive.song.notes.len();
    if naive.edit != TimingEdit::Move || ids.len() != 1 || range.hi == 0 {
        return;
    }
    let i = ids[0] as usize - 1;
    if !(i + 1 < count && naive.continues(i + 1) && naive.hand(i + 1)) {
        return;
    }
    let step = plan.step(range.hi);
    let pushed = naive.song.applied(&step);
    let pushed_spans = pushed.spans();
    let others_moved =
        (0..count).any(|j| j != i && naive.hand(j) && pushed_spans[j].0 != naive.m0[j].0);
    if others_moved {
        return;
    }
    let back = pushed.plan(ids, TimingEdit::Move);
    let returned = back.step(-range.hi);
    assert_eq!(returned.delta, -range.hi, "戻せない: {}", context());
    assert_eq!(
        pushed.applied(&returned).spans(),
        *naive.m0,
        "戻らない: {}",
        context()
    );
    tally.round_trips.fetch_add(1, Ordering::Relaxed);
}

/// `family` のすべての曲、選び方、操作を調べる。 `scan_beyond` なら、範囲の外の δ も全部調べる。
fn check_family(family: &Family, scan_beyond: bool) -> Tally {
    let started = Instant::now();
    let tally = Tally::default();
    let scenes = family.scene_count();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= scenes {
                        break;
                    }
                    let scene = Scene::new(family.scene(index));
                    for mask in 1..(1u32 << family.notes) {
                        for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
                            check_case(&scene, mask, edit, scan_beyond, &tally);
                        }
                    }
                }
            });
        }
    });
    eprintln!(
        "音符 {}: 曲 {scenes}、選び方と操作 {}、動かせる {}、基準の版が M0 と違う {}、範囲の中の δ {}、往復 {}、\
         また満たされる {}、{threads} スレッド、{:?}",
        family.notes,
        tally.cases.load(Ordering::Relaxed),
        tally.movable.load(Ordering::Relaxed),
        tally.mismatched.load(Ordering::Relaxed),
        tally.resolved.load(Ordering::Relaxed),
        tally.round_trips.load(Ordering::Relaxed),
        tally.holds_again.load(Ordering::Relaxed),
        started.elapsed()
    );
    tally
}

#[test]
fn p4_ranges_match_the_naive_search_for_three_notes() {
    let tally = check_family(&FAMILIES[0], false);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
    assert!(tally.mismatched.load(Ordering::Relaxed) > 0);
    assert!(tally.round_trips.load(Ordering::Relaxed) > 0);
}

#[test]
fn p4_ranges_match_the_naive_search_for_four_notes() {
    let tally = check_family(&FAMILIES[1], false);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
}

#[test]
fn p4_ranges_match_the_naive_search_for_five_notes() {
    let tally = check_family(&FAMILIES[2], false);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
}

/// 総当たりの曲には、条件が途切れた先でまた満たされる配置がない。 時間マップの規則を変えてこれが落ちたら、
/// その配置を代表のテストに加える。
#[test]
#[ignore = "範囲の外の δ も全部解くので、数分かかる"]
fn p4_no_scene_holds_again_beyond_the_range() {
    for family in &FAMILIES {
        let tally = check_family(family, true);
        assert_eq!(tally.holds_again.load(Ordering::Relaxed), 0);
    }
}
