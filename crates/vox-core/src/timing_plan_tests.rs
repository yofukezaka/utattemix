//! 開始位置と長さを変える操作の計画のテスト (f119 の P1〜P9)。
//!
//! 総当たりの素朴な計算 (`naive`) は、design doc の `### 操作の共通の決まり: 書く値` と
//! `### 操作の共通の決まり: 動かせる範囲` だけから書く。 `timing_plan.rs` の関数は使わず、δ ごとに
//! `resolve_time_map` を呼ぶ。

use std::collections::BTreeSet;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use vox_model::{
    AnalysisFrames, FrameClass, GapLimits, NoteLimits, PlacementSolver, TimeMap, TimeMapInput,
    TimeMapParams, resolve_time_map,
};

use crate::render_playback_tests::{Rig, phrases_with};
use crate::test_support::TempDir;
use crate::timing_plan::{
    NoteSide, TimingEdit, TimingPlan, TimingStep, TimingStop, jumps, plan_timing,
};
use crate::{
    AnalysisHash, Cents, Command, FrameCount, Layered, Note, NoteId, OutputSpan, Phrase,
    SourceFrame, SourceRange, TimingLayers, TrackFrame, TrackId, TrackRole,
};

const T1: TrackId = TrackId(1);

/// 音符の (元の開始, 元の終わり, `manual` の (開始, 長さ))。
type Spec = (u64, u64, Option<(i64, u64)>);

/// 解決した後の (開始, 長さ)。
type Spans = Vec<(i64, u64)>;

/// (動かせる範囲, 下の端の先の原因, 上の端の先の原因)。
type Stops = ((i64, i64), Option<TimingStop>, Option<TimingStop>);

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

    /// 範囲と、下の端と上の端の 1 フレーム先の原因。 範囲の端では原因がないことも確かめる。
    #[track_caller]
    fn stops(&self, ids: &[u64], edit: TimingEdit) -> Stops {
        let plan = self.plan(ids, edit);
        let (lo, hi) = (*plan.range().start(), *plan.range().end());
        assert_eq!(plan.step(lo).stop, None);
        assert_eq!(plan.step(hi).stop, None);
        ((lo, hi), plan.step(lo - 1).stop, plan.step(hi + 1).stop)
    }

    /// 挙げた (識別子, (開始, 長さ)) を `manual` にした曲。
    fn with_values(&self, values: &[(u64, (i64, u64))]) -> Song {
        let mut song = self.clone();
        for &(id, (start, len)) in values {
            let note = song.notes.iter_mut().find(|note| note.id.0 == id);
            note.expect("知っている音符").timing.manual = Some(OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            });
        }
        song
    }

    /// `step` のコマンドを当てた曲。
    fn applied(&self, step: &TimingStep) -> Song {
        self.with_values(&timings(&step.command))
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
fn p4_the_range_does_not_jump_over_a_break_right_next_to_zero() {
    // 乱数の曲で見つかった、条件が破れた先でまた満たされる配置。 -1〜-5 は破れ、-6〜-40 はまた満たす。
    let song = Song::new(
        SMALL_RATE,
        138,
        &[
            (12, 32, None),
            (32, 92, Some((32, 72))),
            (92, 106, Some((92, 72))),
            (108, 138, Some((79, 35))),
        ],
    );
    assert_eq!(song.range(&[2], TimingEdit::RightEdge), (0, 0));
    let m0 = song.spans();
    let naive = Naive {
        song: &song,
        m0: &m0,
        selected: &[false, true, false, false],
        edit: TimingEdit::RightEdge,
    };
    let holds = |delta: i64| naive.holds(delta, &naive.song_at(delta).spans());
    assert!((-5..=-1).all(|delta| !holds(delta)));
    assert!((-40..=-6).all(holds));
    assert_eq!(
        naive.song_at(-20).spans(),
        vec![(12, 20), (32, 40), (72, 34), (108, 30)]
    );
}

#[test]
fn p4_the_range_ends_at_the_first_break_even_if_a_far_delta_holds() {
    // B の右端を延ばすと、手で決めた C の終わりが 135 で離れ、200 でだけまた戻る。
    let song = Song::new(
        1000,
        585,
        &[
            (60, 160, Some((60, 375))),
            (160, 460, Some((125, 300))),
            (475, 585, Some((290, 180))),
        ],
    );
    assert_eq!(song.spans(), vec![(60, 100), (160, 300), (475, 110)]);
    assert_eq!(song.range(&[1], TimingEdit::RightEdge), (0, 134));
    // δ で書く値を当てた配置。
    let at = |delta: u64| {
        let shifted = 160 + delta as i64;
        song.with_values(&[(1, (60, 100 + delta)), (2, (shifted, 300 - delta))])
            .spans()
    };
    // 135 では C の終わりが M0 (460) から離れる。
    assert_eq!(at(135), vec![(60, 235), (295, 100), (405, 180)]);
    // 200 では跳ばないことのほかの条件をまた満たす。 B の右端は +200 (360)、B の開始と C の終わりは M0 のまま (60 と 460)、
    // 書かない手で決めた D の開始は、M0 (475) と値 (290) の間の 470。
    assert_eq!(at(200), vec![(60, 300), (360, 100), (470, 115)]);
}

#[test]
fn p4_the_range_ends_before_a_break_that_doubling_steps_would_skip() {
    // B の右端は、+18〜+31 で手で決めた C の終わりが離れ、+32 でだけまた戻る。 δ を倍々に進めて端を探すと
    // 32 を返す。
    let song = Song::new(
        SMALL_RATE,
        169,
        &[
            (16, 84, None),
            (85, 119, Some((67, 6))),
            (121, 169, Some((94, 62))),
        ],
    );
    assert_eq!(song.spans(), vec![(16, 50), (67, 52), (121, 48)]);
    assert_eq!(song.range(&[1], TimingEdit::RightEdge), (-30, 17));
    let at = |delta: u64| {
        let shifted = 67 + delta as i64;
        song.with_values(&[(1, (16, 50 + delta)), (2, (shifted, 52 - delta))])
            .spans()
    };
    // 18 では C の終わりが M0 (119) から離れる。
    assert_eq!(at(18), vec![(16, 68), (85, 20), (107, 62)]);
    // 32 では跳ばないことのほかの条件をまた満たす。 B の右端は +32 (98)、C の終わりは M0 のまま (119)、書かない手で決めた
    // 3 番目は M0 のまま。
    assert_eq!(at(32), vec![(16, 82), (99, 20), (121, 48)]);
}

#[test]
fn p4_a_pulled_hand_placed_note_stops_at_its_value() {
    // 3 番目を前へ動かすと、値の位置に置けずにいた 4 番目が値の方へ戻り、短い間を挟んで続く 5 番目が引かれる。
    // 5 番目は M0 で 204、値は 192。 -12 で値の位置に着き、その先は通り越すので動かせない。
    let song = Song::new(
        SMALL_RATE,
        318,
        &[
            (20, 94, Some((20, 74))),
            (108, 179, None),
            (181, 197, None),
            (198, 203, Some((146, 1))),
            (204, 256, Some((192, 22))),
            (262, 312, None),
        ],
    );
    assert_eq!(song.range(&[3], TimingEdit::Move).0, -12);
    let m0 = song.spans();
    let naive = Naive {
        song: &song,
        m0: &m0,
        selected: &[false, false, true, false, false, false],
        edit: TimingEdit::Move,
    };
    let start_of_fifth = |delta: i64| naive.song_at(delta).spans()[4].0;
    assert_eq!(
        [start_of_fifth(0), start_of_fifth(-12), start_of_fifth(-13)],
        [204, 192, 191]
    );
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

// ---- 止まった理由 ----

/// 下と上の端の先が、挙げた原因で止まる。
fn stopped(range: (i64, i64), lower: TimingStop, upper: TimingStop) -> Stops {
    (range, Some(lower), Some(upper))
}

/// 間が 0 フレーム (つながる) と 10 (短い間の上限) の、後ろの音符のずれ。
const CONTINUING_GAPS: [u64; 2] = [0, 10];

#[test]
fn p9_next_not_stretchable() {
    for gap in CONTINUING_GAPS {
        let song = song(&[(1300, 1600, None), (1600 + gap, 1640 + gap, None)]);
        for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
            let expected = stopped(
                (0, 0),
                TimingStop::NextNotStretchable,
                TimingStop::NextNotStretchable,
            );
            assert_eq!(song.stops(&[1], edit), expected, "間 {gap} {edit:?}");
        }
    }
}

#[test]
fn p9_previous_not_stretchable() {
    for gap in CONTINUING_GAPS {
        let song = song(&[(1000, 1040, None), (1040 + gap, 1340 + gap, None)]);
        let expected = stopped(
            (0, 0),
            TimingStop::PreviousNotStretchable,
            TimingStop::PreviousNotStretchable,
        );
        assert_eq!(song.stops(&[2], TimingEdit::Move), expected, "間 {gap}");
    }
}

#[test]
fn p9_next_fixed_by_hand_and_previous_at_minimum() {
    for gap in CONTINUING_GAPS {
        let third = 1600 + 2 * gap;
        let song = song(&[
            (1000, 1300, None),
            (1300 + gap, 1600 + gap, None),
            (third, third + 300, Some((third as i64, 300))),
        ]);
        let expected = stopped(
            (-200, 200),
            TimingStop::PreviousAtMinimum,
            TimingStop::NextFixedByHand,
        );
        assert_eq!(song.stops(&[2], TimingEdit::Move), expected, "間 {gap}");
    }
}

#[test]
fn p9_a_hand_placed_next_at_its_min_len_reports_its_position_first() {
    let song = song(&[(1300, 1600, None), (1600, 1700, Some((1600, 100)))]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped(
            (-1295, 200),
            TimingStop::HeadGap,
            TimingStop::NextFixedByHand
        )
    );
}

#[test]
fn p9_next_at_minimum() {
    for gap in CONTINUING_GAPS {
        let auto = song(&[(1300, 1600, None), (1600 + gap, 1900 + gap, None)]);
        assert_eq!(
            auto.stops(&[1], TimingEdit::Move),
            stopped((-1295, 200), TimingStop::HeadGap, TimingStop::NextAtMinimum),
            "間 {gap}"
        );
        // 右端では、手で決めた伸ばせない音符も含む。
        let start = 1600 + gap;
        let hand = song(&[
            (1300, 1600, None),
            (start, start + 40, Some((start as i64, 40))),
        ]);
        assert_eq!(
            hand.stops(&[1], TimingEdit::RightEdge),
            stopped((0, 0), TimingStop::NextAtMinimum, TimingStop::NextAtMinimum),
            "間 {gap}"
        );
        // 右端で、手で決めた C が最短になった所。
        let written = song(&[
            (1000, 1300, None),
            (1300, 1600, None),
            (start, start + 300, Some((start as i64, 300))),
        ]);
        assert_eq!(
            written.stops(&[2], TimingEdit::RightEdge),
            stopped(
                (-200, 200),
                TimingStop::SelectedAtMinimum,
                TimingStop::NextAtMinimum
            ),
            "間 {gap}"
        );
    }
}

#[test]
fn p9_next_at_minimum_behind_a_lengthened_note() {
    // B は 400 に延ばしてある。 後ろの、手で決めていない音符が最短になった所で止まる。
    let song = song(&[
        (1000, 1300, Some((1000, 400))),
        (1300, 1600, None),
        (1600, 1900, Some((1600, 300))),
    ]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped((-995, 100), TimingStop::HeadGap, TimingStop::NextAtMinimum)
    );
}

#[test]
fn p9_shrinking_the_right_edge_does_not_blame_a_stretchable_next_at_minimum() {
    let song = song(&[(1300, 1600, None), (1600, 1700, None)]);
    assert_eq!(
        song.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (-200, 0),
            TimingStop::SelectedAtMinimum,
            TimingStop::NextAtMinimum
        )
    );
}

#[test]
fn p9_previous_at_minimum_comes_before_the_song_end() {
    for gap in CONTINUING_GAPS {
        let song = song(&[(2600 - gap, 2700 - gap, None), (2700, 3000, None)]);
        assert_eq!(
            song.stops(&[2], TimingEdit::Move),
            stopped((0, 0), TimingStop::PreviousAtMinimum, TimingStop::TailGap),
            "間 {gap}"
        );
    }
}

#[test]
fn p9_long_gaps_one_frame_past_the_short_gap_max() {
    // 間 11。 G (10) まで 1 フレームだけ縮み、その先は音符が縮む。
    let song = song(&[(1000, 1300, None), (1311, 1611, None)]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped((-995, 201), TimingStop::HeadGap, TimingStop::GapToNextMove)
    );
    assert_eq!(
        song.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (-200, 1),
            TimingStop::SelectedAtMinimum,
            TimingStop::GapToNextRightEdge
        )
    );
    assert_eq!(
        song.stops(&[2], TimingEdit::Move),
        stopped((-201, 1379), TimingStop::GapToPrevious, TimingStop::TailGap)
    );
}

#[test]
fn p9_a_limit_is_judged_at_the_end_of_the_range() {
    // +10 で、手で決めた C が最短 (20) になる。 +11 では C が元の位置へ跳んで長さが 30 に戻るので、1 フレーム
    // 先の版だけを見ると、最短の音符がない。
    let song = Song::new(
        SMALL_RATE,
        68,
        &[(0, 30, None), (30, 60, Some((30, 30))), (60, 68, None)],
    );
    let plan = song.plan(&[1], TimingEdit::RightEdge);
    assert_eq!(song.applied(&plan.step(10)).spans()[1], (40, 20));
    assert_eq!(
        song.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (-10, 10),
            TimingStop::SelectedAtMinimum,
            TimingStop::NextAtMinimum
        )
    );
}

#[test]
fn p9_a_hand_placed_next_holds_an_unstretchable_note_in_both_directions() {
    // 選んだ音符は伸び縮みできないので、後ろに続く手で決めた音符が動かないと、前へも動けない。
    let song = Song::new(
        SMALL_RATE,
        55,
        &[(13, 19, Some((13, 6))), (21, 55, Some((21, 34)))],
    );
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped(
            (0, 0),
            TimingStop::NextFixedByHand,
            TimingStop::NextFixedByHand
        )
    );
}

#[test]
fn p9_a_column_head_that_would_have_to_move_its_start() {
    // 右端は動かせても、伸び縮みできない先頭は、開始も一緒に動くことになる。
    let rigid = Song::new(
        SMALL_RATE,
        68,
        &[
            (0, 30, None),
            (30, 38, Some((45, 8))),
            (38, 68, Some((38, 5))),
        ],
    );
    assert_eq!(
        rigid.stops(&[2], TimingEdit::RightEdge),
        stopped(
            (0, 0),
            TimingStop::SelectedNotStretchable,
            TimingStop::SelectedNotStretchable
        )
    );
    // 最短 (20) の先頭も、縮めるときは同じ。
    let shortest = Song::new(
        SMALL_RATE,
        102,
        &[(1, 27, Some((27, 12))), (28, 96, Some((-7, 62)))],
    );
    assert_eq!(shortest.spans(), vec![(17, 20), (38, 62)]);
    assert_eq!(
        shortest.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (0, 42),
            TimingStop::SelectedAtMinimum,
            TimingStop::NextAtMinimum
        )
    );
}

#[test]
fn p9_the_gap_to_the_next_selected_column_stops_the_right_edge() {
    // 長い間で隔てられた 2 つを選ぶと、別の列になる。 前の列を延ばすと、後ろの列の先頭との間が G (10) に
    // なって止まる。 間 100 と、短い間の上限の 1 フレーム先 (11)。
    for (second, upper) in [(1400, 90), (1311, 1)] {
        let song = song(&[(1000, 1300, None), (second, second + 300, None)]);
        assert_eq!(
            song.stops(&[1, 2], TimingEdit::RightEdge),
            stopped(
                (-200, upper),
                TimingStop::SelectedAtMinimum,
                TimingStop::GapToNextRightEdge
            ),
            "後ろの開始 {second}"
        );
    }
}

#[test]
fn p9_moving_only_the_later_column_widens_the_gap_between_selected_columns() {
    let song = song(&[(1000, 1300, None), (1400, 1700, None)]);
    let upper = |moved: &[u64]| {
        let step = song.plan(moved, TimingEdit::Move).step(200);
        let after = song.applied(&step);
        after.range(&[1, 2], TimingEdit::RightEdge).1
    };
    assert_eq!(upper(&[2]), 290);
    assert_eq!(upper(&[1, 2]), 90);
}

#[test]
fn p9_the_gap_between_selected_columns_comes_before_the_song_end() {
    // 同じ +90 で、後ろの列も曲の終わりとの間が G になる。
    let song = song(&[(2300, 2600, None), (2700, 2900, None)]);
    assert_eq!(
        song.stops(&[1, 2], TimingEdit::RightEdge),
        stopped(
            (-100, 90),
            TimingStop::SelectedAtMinimum,
            TimingStop::GapToNextRightEdge
        )
    );
}

#[test]
fn p9_gap_to_an_unstretchable_previous_note() {
    let song = song(&[(1000, 1040, None), (1100, 1400, None)]);
    assert_eq!(
        song.stops(&[2], TimingEdit::Move),
        stopped((-50, 1590), TimingStop::GapToPrevious, TimingStop::TailGap)
    );
}

#[test]
fn p9_head_gap() {
    assert_eq!(
        three_apart().stops(&[1], TimingEdit::Move),
        stopped((-995, 290), TimingStop::HeadGap, TimingStop::GapToNextMove)
    );
    // 曲の頭との間が 0 フレーム。
    let pinned = song(&[(0, 300, None), (1400, 1700, None)]);
    assert_eq!(
        pinned.stops(&[1], TimingEdit::Move),
        stopped((0, 0), TimingStop::HeadGap, TimingStop::HeadGap)
    );
    // 伸ばせない後ろの音符のほうが、優先が小さい。
    let both = song(&[(0, 300, None), (300, 340, None)]);
    assert_eq!(
        both.stops(&[1], TimingEdit::Move),
        stopped(
            (0, 0),
            TimingStop::NextNotStretchable,
            TimingStop::NextNotStretchable
        )
    );
}

/// 曲の終わりとの間が 0 フレームの 1 音符の曲。
fn last_note() -> Song {
    song(&[(2700, 3000, None)])
}

#[test]
fn p9_tail_gap() {
    let song = three_apart();
    assert_eq!(
        song.stops(&[3], TimingEdit::Move),
        stopped((-290, 890), TimingStop::GapToPrevious, TimingStop::TailGap)
    );
    assert_eq!(
        song.stops(&[3], TimingEdit::RightEdge),
        stopped(
            (-200, 890),
            TimingStop::SelectedAtMinimum,
            TimingStop::TailGap
        )
    );
    // 曲の終わりとの間が 0 フレーム。
    let pinned = last_note();
    for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
        assert_eq!(
            pinned.stops(&[1], edit),
            stopped((0, 0), TimingStop::TailGap, TimingStop::TailGap),
            "{edit:?}"
        );
    }
}

#[test]
fn p9_selected_note_not_stretchable_or_at_minimum() {
    let short = song(&[(1000, 1040, None)]);
    assert_eq!(
        short.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (0, 0),
            TimingStop::SelectedNotStretchable,
            TimingStop::SelectedNotStretchable
        )
    );
    assert_eq!(
        three_apart().stops(&[2], TimingEdit::RightEdge),
        stopped(
            (-200, 90),
            TimingStop::SelectedAtMinimum,
            TimingStop::GapToNextRightEdge
        )
    );
}

#[test]
fn p9_the_reason_comes_from_the_selected_note_that_stopped() {
    // 1 番目の後ろの音符はまだ縮める。 止めたのは、3 番目と曲の終わりの間。
    let song = song(&[(500, 800, None), (800, 1100, None), (2600, 2900, None)]);
    assert_eq!(
        song.stops(&[1, 3], TimingEdit::Move),
        stopped((-495, 90), TimingStop::HeadGap, TimingStop::TailGap)
    );
}

#[test]
fn p9_a_displaced_note_before_the_selection() {
    let song = song(&[
        (1000, 1300, Some((1300, 300))),
        (1300, 1600, None),
        (1600, 1900, None),
    ]);
    let moved = TimingStop::DisplacedNoteMove(NoteSide::Before);
    assert_eq!(
        song.stops(&[2], TimingEdit::Move),
        stopped((0, 0), moved, moved)
    );
    // 右端の縮める向きは、列の先頭が最短であることが先に返る。
    let edged = TimingStop::DisplacedNoteRightEdge(NoteSide::Before);
    assert_eq!(
        song.stops(&[2], TimingEdit::RightEdge),
        stopped((0, 0), TimingStop::SelectedAtMinimum, edged)
    );
}

#[test]
fn p9_displaced_notes_at_the_same_distance_on_both_sides_report_the_one_before() {
    // 2 番目に値を書くと、前の 1 番目と後ろの 3 番目がどちらも値の位置の方へ動く。
    let song = Song::new(
        SMALL_RATE,
        49,
        &[
            (12, 20, Some((27, 8))),
            (21, 29, None),
            (29, 37, Some((44, 8))),
        ],
    );
    assert_eq!(song.spans(), vec![(12, 8), (21, 8), (29, 8)]);
    assert_eq!(
        song.with_values(&[(2, (21, 8))]).spans(),
        vec![(22, 8), (31, 8), (39, 8)]
    );
    let moved = TimingStop::DisplacedNoteMove(NoteSide::Before);
    assert_eq!(
        song.stops(&[2], TimingEdit::Move),
        stopped((0, 0), moved, moved)
    );
}

#[test]
fn p9_a_displaced_note_between_the_selected_notes() {
    // 2 番目は、選んだ 1 番目からは後ろ、3 番目からは前で、近さが同じ。 「前の」になる。
    let song = song(&[
        (700, 1000, None),
        (1000, 1300, Some((1300, 300))),
        (1300, 1600, None),
        (1600, 1900, None),
    ]);
    assert_eq!(
        song.spans(),
        vec![(700, 500), (1200, 300), (1500, 100), (1600, 300)]
    );
    let moved = TimingStop::DisplacedNoteMove(NoteSide::Before);
    assert_eq!(
        song.stops(&[1, 3], TimingEdit::Move),
        stopped((0, 0), moved, moved)
    );
}

#[test]
fn p9_shrinking_the_right_edge_beside_a_note_held_short_of_its_value() {
    // 手前で止まった手で決めた音符に、短い間を挟んで隣り合う音符の右端を縮める。 基準の版は M0 と同じ。
    // 止まった音符が前にある場合。
    let previous = Song::new(SMALL_RATE, 121, &[(0, 42, Some((29, 63))), (43, 100, None)]);
    assert_eq!(previous.spans(), vec![(0, 63), (64, 36)]);
    assert_eq!(
        previous.stops(&[2], TimingEdit::RightEdge),
        stopped(
            (-16, 19),
            TimingStop::SelectedAtMinimum,
            TimingStop::TailGap
        )
    );
    // 後ろにある場合。
    let next = Song::new(SMALL_RATE, 49, &[(1, 30, None), (32, 43, Some((51, 81)))]);
    assert_eq!(next.spans(), vec![(1, 33), (36, 11)]);
    assert_eq!(
        next.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (-13, 0),
            TimingStop::SelectedAtMinimum,
            TimingStop::NextAtMinimum
        )
    );
}

#[test]
fn p9_a_base_that_differs_comes_before_every_other_reason_in_a_move() {
    // 後ろの音符は伸ばせないが、基準の版が M0 と違うので 13・14。 本体ではどの理由より先。 右端では、列の
    // 先頭の 11・12 だけが先に返る (この配置では縮める向きの 12)。
    let song = song(&[
        (1000, 1300, Some((1300, 300))),
        (1300, 1600, None),
        (1600, 1640, None),
    ]);
    let moved = TimingStop::DisplacedNoteMove(NoteSide::Before);
    assert_eq!(
        song.stops(&[2], TimingEdit::Move),
        stopped((0, 0), moved, moved)
    );
    let edged = TimingStop::DisplacedNoteRightEdge(NoteSide::Before);
    assert_eq!(
        song.stops(&[2], TimingEdit::RightEdge),
        stopped((0, 0), TimingStop::SelectedAtMinimum, edged)
    );
}

#[test]
fn p9_a_displaced_note_behind_the_selection() {
    let song = Song::new(
        SMALL_RATE,
        138,
        &[
            (12, 32, None),
            (32, 92, Some((32, 72))),
            (92, 106, Some((92, 72))),
            (108, 138, Some((79, 35))),
        ],
    );
    assert_eq!(
        song.stops(&[2], TimingEdit::RightEdge).1,
        Some(TimingStop::DisplacedNoteRightEdge(NoteSide::After))
    );
}

#[test]
fn p9_a_note_that_reaches_its_value_right_behind_the_selection() {
    // -10 で 2 番目が値の位置 20 に着く。 選んだ音符のすぐ後ろに続くので、優先 3。
    let song = Song::new(
        SMALL_RATE,
        80,
        &[
            (12, 20, Some((27, 8))),
            (20, 50, Some((20, 30))),
            (50, 80, None),
        ],
    );
    let (range, lower, _) = song.stops(&[1], TimingEdit::Move);
    assert_eq!((range.0, lower), (-10, Some(TimingStop::NextFixedByHand)));
}

#[test]
fn p9_a_note_that_reaches_its_value_further_away() {
    // -12 で 5 番目が値の位置に着く。 選んだ 3 番目との間に音符があるので、13。
    let song = Song::new(
        SMALL_RATE,
        318,
        &[
            (20, 94, Some((20, 74))),
            (108, 179, None),
            (181, 197, None),
            (198, 203, Some((146, 1))),
            (204, 256, Some((192, 22))),
            (262, 312, None),
        ],
    );
    assert_eq!(
        song.stops(&[3], TimingEdit::Move).1,
        Some(TimingStop::DisplacedNoteMove(NoteSide::After))
    );
}

#[test]
fn p9_an_unstretchable_head_of_a_later_column_stops_both_directions() {
    // 2 番目は伸ばせない、別の列の先頭。 右端を延ばすと開始が押されるが、この列が延ばせないことに変わりはない。
    let song = Song::new(
        SMALL_RATE,
        79,
        &[
            (7, 28, None),
            (49, 59, Some((41, 11))),
            (59, 79, Some((65, 21))),
        ],
    );
    assert_eq!(
        song.stops(&[1, 2], TimingEdit::RightEdge),
        stopped(
            (0, 0),
            TimingStop::SelectedNotStretchable,
            TimingStop::SelectedNotStretchable
        )
    );
}

#[test]
fn p9_a_note_that_can_still_grow_back_is_not_held_by_the_next_one() {
    // 選んだ音符は書いた長さより短く置かれていて、後ろが伸ばせない音符でも、長さが戻る分だけ前へ動ける。
    let at_head = song(&[(50, 350, Some((50, 500))), (350, 390, None)]);
    let (range, lower, _) = at_head.stops(&[1], TimingEdit::Move);
    assert_eq!((range, lower), ((-45, 0), Some(TimingStop::HeadGap)));
    let behind_a_note = song(&[
        (900, 1000, None),
        (1000, 1300, Some((1000, 500))),
        (1300, 1340, None),
    ]);
    let (range, lower, _) = behind_a_note.stops(&[2], TimingEdit::Move);
    assert_eq!(
        (range, lower),
        ((0, 0), Some(TimingStop::PreviousAtMinimum))
    );
}

#[test]
fn p9_the_song_end_does_not_hold_a_note_that_can_still_grow_back() {
    // 曲の終わりとの間は 0 フレームだが、選んだ音符は書いた長さ (21) より短い 11 なので、前へ動くのを止めて
    // いない。 前の伸ばせない音符は、値が前にあるが、その手前が最短でつかえている。
    let song = Song::new(
        SMALL_RATE,
        45,
        &[
            (7, 27, None),
            (27, 32, Some((1, 21))),
            (34, 45, Some((78, 21))),
        ],
    );
    let (range, lower, _) = song.stops(&[3], TimingEdit::Move);
    assert_eq!(
        (range, lower),
        ((0, 0), Some(TimingStop::PreviousNotStretchable))
    );
}

#[test]
fn p9_a_hand_placed_neighbor_that_can_follow_is_not_blamed() {
    // 後ろの手で決めた音符の値は前にあるので、付いて来られる。 止めたのは、前の音符の最短の長さ。
    let earlier = Song::new(
        SMALL_RATE,
        57,
        &[
            (6, 21, Some((14, 10))),
            (21, 26, Some((66, 20))),
            (27, 57, Some((-9, 11))),
        ],
    );
    let (range, lower, _) = earlier.stops(&[2], TimingEdit::Move);
    assert_eq!(
        (range, lower),
        ((-2, 0), Some(TimingStop::PreviousAtMinimum))
    );
    // 前の伸ばせない手で決めた音符の値は後ろにあるので、押されて付いて行ける。 止めたのは、後ろの音符の
    // 最短の長さ。
    let later = Song::new(
        SMALL_RATE,
        40,
        &[
            (3, 8, Some((15, 11))),
            (10, 18, Some((25, 5))),
            (18, 26, None),
            (26, 37, None),
        ],
    );
    let (range, _, upper) = later.stops(&[3], TimingEdit::Move);
    assert_eq!((range, upper), ((0, 0), Some(TimingStop::NextAtMinimum)));
}

#[test]
fn p9_a_neighbor_at_the_song_edge_cannot_follow() {
    // 前の手で決めた音符の値は曲の外にあるが、曲の頭にあるのでもう前へ動けない。 後ろの音符が付いて来られても、
    // 止めたのは前の音符の最短の長さ。
    let at_head = Song::new(
        SMALL_RATE,
        80,
        &[
            (0, 30, Some((-15, 30))),
            (30, 38, None),
            (38, 68, Some((23, 30))),
        ],
    );
    let (range, lower, _) = at_head.stops(&[2], TimingEdit::Move);
    assert_eq!(
        (range, lower),
        ((-10, 0), Some(TimingStop::PreviousAtMinimum))
    );
    // 後ろの手で決めた音符は、値が曲の外にあるが、終わりが曲の終わりにあり、長さも最短なので、後ろへ動けない。
    let at_tail = Song::new(
        SMALL_RATE,
        39,
        &[
            (12, 20, Some((27, 8))),
            (20, 28, Some((35, 8))),
            (31, 39, Some((46, 8))),
        ],
    );
    let (range, _, upper) = at_tail.stops(&[2], TimingEdit::Move);
    assert_eq!((range, upper), ((0, 0), Some(TimingStop::GapToNextMove)));
}

#[test]
fn p9_a_neighbor_at_the_limit_of_the_song_edge_gap_cannot_follow() {
    // 前の手で決めた音符の値は曲の外にあるが、曲の頭の間が縮む限界にあるので、もう前へ動けない。
    let before_an_auto_note =
        Song::new(SMALL_RATE, 53, &[(18, 33, Some((-1, 11))), (33, 53, None)]);
    let (_, lower, _) = before_an_auto_note.stops(&[2], TimingEdit::Move);
    assert_eq!(lower, Some(TimingStop::PreviousAtMinimum));
    let before_a_hand_note = Song::new(
        SMALL_RATE,
        70,
        &[
            (10, 30, Some((0, 30))),
            (30, 35, None),
            (35, 56, Some((11, 11))),
        ],
    );
    let (_, lower, _) = before_a_hand_note.stops(&[2], TimingEdit::Move);
    assert_eq!(lower, Some(TimingStop::PreviousAtMinimum));
}

#[test]
fn p9_moving_earlier_the_following_note_is_blamed_last() {
    // 両側とも付いて来られる形のとき、前へ動かす向きでは、後ろの手で決めた音符は付いて来る側である。
    let song = Song::new(
        SMALL_RATE,
        79,
        &[
            (19, 39, Some((32, 5))),
            (39, 50, Some((39, 21))),
            (50, 58, Some((37, 20))),
            (58, 79, Some((45, 15))),
        ],
    );
    let (_, lower, _) = song.stops(&[3], TimingEdit::Move);
    assert_eq!(lower, Some(TimingStop::PreviousAtMinimum));
}

#[test]
fn p9_following_the_message_widens_the_range_around_the_song_edges() {
    // 曲の端の間と、両側の手で決めた音符で止まる配置。 選び方のすべてで、文に従うと行き止まらない。
    let examples: [(u64, &[Spec]); 4] = [
        (53, &[(18, 33, Some((-1, 11))), (33, 53, None)]),
        (
            70,
            &[
                (10, 30, Some((0, 30))),
                (30, 35, None),
                (35, 56, Some((11, 11))),
            ],
        ),
        (
            79,
            &[
                (19, 39, Some((32, 5))),
                (39, 50, Some((39, 21))),
                (50, 58, Some((37, 20))),
                (58, 79, Some((45, 15))),
            ],
        ),
        // 後ろへ動かす向きで、前の側の原因を後回しにすると行き止まる。
        (
            40,
            &[
                (3, 11, Some((-9, 25))),
                (11, 19, Some((21, 6))),
                (19, 29, Some((-1, 9))),
                (29, 40, Some((44, 25))),
            ],
        ),
    ];
    for (source_len, specs) in examples {
        let scene = Scene::new(Song::new(SMALL_RATE, source_len, specs));
        for mask in 1..(1u32 << specs.len()) {
            let ids: Vec<u64> = (0..specs.len() as u64)
                .filter(|i| mask & (1 << i) != 0)
                .map(|i| i + 1)
                .collect();
            for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
                let plan = scene.song.try_plan_from(&scene.map, &ids, edit);
                assert!(plan.is_some(), "計画が作れない");
                let context = || format!("N {source_len} {specs:?} 選択 {ids:?} {edit:?}");
                let plan = plan.expect("計画");
                check_advice(&scene, mask, edit, &plan, &mut HashMap::new(), &context);
            }
        }
    }
}

#[test]
fn p9_a_last_hand_note_cannot_follow_below_the_shorter_of_its_lengths() {
    // 後ろの手で決めた最後の音符は、最短の長さ (20) より長い 21 だが、もとの長さ (21) と書いた長さ (23) の
    // 短い方なので、もう縮まない。 曲の終わりの間の限界にあるので、後ろへ付いて来られない。 前の音符は付いて
    // 来られるので、妨げているのは後ろの音符である。 終わりの間が 0 フレームの曲と、長い曲。
    for source_len in [48, 50] {
        let song = Song::new(
            SMALL_RATE,
            source_len,
            &[
                (10, 19, Some((30, 9))),
                (19, 27, None),
                (27, 48, Some((41, 23))),
            ],
        );
        let (range, _, upper) = song.stops(&[2], TimingEdit::Move);
        assert_eq!(
            (range, upper),
            ((0, 0), Some(TimingStop::NextFixedByHand)),
            "N {source_len}"
        );
    }
}

// ---- 跳ぶ手前で止める ----

#[test]
fn j1_a_move_of_one_frame_is_not_a_jump() {
    let at = |start: i64, len: u64| OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    };
    let before = [at(100, 50), at(200, 50)];
    // 開始も終わりも 1 フレームまで。
    assert!(!jumps(&before, &[at(101, 50), at(200, 50)]));
    assert!(!jumps(&before, &[at(99, 52), at(200, 50)]));
    // 開始が 2 フレーム (終わりは 1 フレーム)。
    assert!(jumps(&before, &[at(100, 50), at(202, 49)]));
    assert!(jumps(&before, &[at(98, 51), at(200, 50)]));
    // 終わりだけが 2 フレーム。
    assert!(jumps(&before, &[at(100, 52), at(200, 50)]));
    assert!(jumps(&before, &[at(100, 48), at(200, 50)]));
}

/// 例 A: 値の側へ跳ぶ。
fn jump_to_value() -> Song {
    Song::new(
        SMALL_RATE,
        189,
        &[
            (23, 73, Some((23, 50))),
            (74, 117, Some((74, 43))),
            (140, 189, Some((91, 79))),
        ],
    )
}

/// 例 B: M0 の位置へ跳んで戻る。
fn jump_back_to_m0() -> Song {
    Song::new(
        SMALL_RATE,
        242,
        &[
            (4, 89, Some((4, 85))),
            (108, 161, Some((168, 57))),
            (173, 217, Some((169, 47))),
            (219, 225, None),
        ],
    )
}

/// 例 C: 0 から 1 フレームで跳ぶ。
fn jump_right_next_to_zero() -> Song {
    Song::new(
        SMALL_RATE,
        254,
        &[
            (5, 73, None),
            (75, 116, Some((25, 88))),
            (117, 126, None),
            (143, 172, None),
            (174, 244, Some((174, 70))),
        ],
    )
}

/// 例 D: 右端。
fn jump_at_the_right_edge() -> Song {
    Song::new(
        SMALL_RATE,
        260,
        &[
            (24, 103, Some((77, 88))),
            (105, 142, None),
            (142, 184, Some((119, 64))),
            (186, 195, None),
            (201, 253, Some((204, 34))),
        ],
    )
}

#[test]
fn j1_the_range_ends_before_a_note_jumps() {
    let after = TimingStop::DisplacedNoteMove(NoteSide::After);

    let a = jump_to_value();
    assert_eq!(
        a.stops(&[2], TimingEdit::Move),
        stopped((-30, 13), TimingStop::PreviousAtMinimum, after)
    );
    // 端の隣で、選んでいない 3 番目が値の側へ跳ぶ。
    let at = |delta: i64| a.with_values(&[(2, (74 + delta, 43))]).spans();
    assert_eq!(at(13), vec![(23, 63), (87, 43), (140, 49)]);
    assert_eq!(at(14), vec![(23, 64), (88, 20), (110, 79)]);

    let b = jump_back_to_m0();
    assert_eq!(
        b.stops(&[2], TimingEdit::Move),
        stopped((-3, 0), after, TimingStop::GapToNextMove)
    );
    // 端の隣で、3 番目が M0 の 173 へ戻る。
    let at = |delta: i64| b.with_values(&[(2, (151 + delta, 57))]).spans();
    assert_eq!(at(-3), vec![(4, 85), (148, 20), (170, 47), (219, 6)]);
    assert_eq!(at(-4), vec![(4, 85), (147, 24), (173, 44), (219, 6)]);

    let c = jump_right_next_to_zero();
    assert_eq!(
        c.stops(&[1], TimingEdit::Move),
        stopped((-4, 0), TimingStop::HeadGap, after)
    );

    let d = jump_at_the_right_edge();
    assert_eq!(
        d.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (-22, 0),
            TimingStop::DisplacedNoteRightEdge(NoteSide::After),
            TimingStop::NextAtMinimum
        )
    );
    // 端の隣で、3 番目が M0 の 142 へ戻る。
    let at = |delta: u64| {
        let shorter = 79 - delta;
        d.with_values(&[(1, (41, shorter))]).spans()
    };
    assert_eq!(
        at(22),
        vec![(41, 57), (100, 20), (120, 64), (186, 9), (204, 34)]
    );
    assert_eq!(
        at(23),
        vec![(41, 56), (99, 43), (142, 42), (186, 9), (204, 34)]
    );

    // 代表の例も、素朴な計算と比べる。
    for (song, mask, edit) in [
        (a, 0b10, TimingEdit::Move),
        (b, 0b10, TimingEdit::Move),
        (c, 0b1, TimingEdit::Move),
        (d, 0b1, TimingEdit::RightEdge),
    ] {
        check_case(
            &Scene::new(song),
            mask,
            edit,
            &mut HashMap::new(),
            &Tally::default(),
        );
    }
}

#[test]
fn j4_dragging_again_from_the_stop_goes_no_further() {
    let after = TimingStop::DisplacedNoteMove(NoteSide::After);
    let a = jump_to_value();
    let stopped_a = a.applied(&a.plan(&[2], TimingEdit::Move).step(13));
    assert_eq!(
        stopped_a.stops(&[2], TimingEdit::Move),
        stopped((-43, 0), TimingStop::PreviousAtMinimum, after)
    );
    let b = jump_back_to_m0();
    let stopped_b = b.applied(&b.plan(&[2], TimingEdit::Move).step(-3));
    assert_eq!(
        stopped_b.stops(&[2], TimingEdit::Move),
        stopped((0, 0), after, TimingStop::GapToNextMove)
    );
}

#[test]
fn j5_right_edge_reports_a_column_head_that_cannot_change_first() {
    use TimingStop::{
        DisplacedNoteRightEdge, NextAtMinimum, NextNotStretchable, SelectedAtMinimum,
        SelectedNotStretchable, TailGap,
    };
    let displaced = DisplacedNoteRightEdge(NoteSide::Before);
    // (同時に当たる理由, 曲の長さ, 音符, 選択, 縮める向き, 延ばす向き)
    type Row = (
        &'static str,
        u64,
        &'static [Spec],
        &'static [u64],
        TimingStop,
        TimingStop,
    );
    let rows: [Row; 16] = [
        (
            "11 と 1",
            3000,
            &[(1000, 1040, None), (1040, 1080, None)],
            &[1],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "11 と 4",
            3000,
            &[(1000, 1040, None), (1040, 1140, None)],
            &[1],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "11 と 7",
            3000,
            &[(1000, 1040, None), (1100, 1400, Some((1050, 300)))],
            &[1],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "11 と 10",
            1040,
            &[(1000, 1040, None)],
            &[1],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "11 と 14",
            3000,
            &[
                (1000, 1300, Some((1300, 300))),
                (1300, 1340, None),
                (1340, 1640, None),
            ],
            &[2],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "12 と 1",
            3000,
            &[(1000, 1100, None), (1100, 1140, None)],
            &[1],
            SelectedAtMinimum,
            NextNotStretchable,
        ),
        (
            "最短の 1 フレーム上 (1)",
            3000,
            &[(1000, 1101, None), (1101, 1141, None)],
            &[1],
            NextNotStretchable,
            NextNotStretchable,
        ),
        (
            "12 と 4",
            3000,
            &[(1000, 1100, None), (1100, 1140, Some((1100, 40)))],
            &[1],
            SelectedAtMinimum,
            NextAtMinimum,
        ),
        (
            "最短の 1 フレーム上 (4)",
            3000,
            &[(1000, 1101, None), (1101, 1141, Some((1101, 40)))],
            &[1],
            NextAtMinimum,
            NextAtMinimum,
        ),
        (
            "12 と 10",
            1100,
            &[(1000, 1100, None)],
            &[1],
            SelectedAtMinimum,
            TailGap,
        ),
        (
            "最短の 1 フレーム上 (10)",
            1101,
            &[(1000, 1101, None)],
            &[1],
            TailGap,
            TailGap,
        ),
        (
            "12 と 14",
            3000,
            &[
                (1000, 1300, Some((1300, 300))),
                (1300, 1600, None),
                (1600, 1900, None),
            ],
            &[2],
            SelectedAtMinimum,
            displaced,
        ),
        (
            "後ろの列の先頭だけが伸ばせない",
            3000,
            &[(1000, 1300, None), (1300, 1340, None), (1500, 1540, None)],
            &[1, 3],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "後ろの列の先頭だけが最短",
            3000,
            &[(1000, 1300, None), (1300, 1340, None), (1500, 1600, None)],
            &[1, 3],
            SelectedAtMinimum,
            NextNotStretchable,
        ),
        (
            "11 と 12 が別の列",
            3000,
            &[(1000, 1100, None), (1400, 1440, None)],
            &[1, 2],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "11 と 12 が別の列 (逆の並び)",
            3000,
            &[(1000, 1040, None), (1400, 1500, None)],
            &[1, 2],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
    ];
    for (label, source_len, specs, ids, shrink, extend) in rows {
        let song = Song::new(1000, source_len, specs);
        assert_eq!(
            song.stops(ids, TimingEdit::RightEdge),
            stopped((0, 0), shrink, extend),
            "{label}"
        );
    }
}

/// 例 E: 跳ぶことだけで止まり、理由が前の音符を指す。 跳ぶのは後ろの 7 番目で、原因の音符には、選んだ 2 番目と
/// 4 番目の間で動く 3 番目も当たる。 どちらも選んだ音符の隣なので、「前の」になる。
fn jump_blamed_on_a_note_before() -> Song {
    Song::new(
        SMALL_RATE,
        355,
        &[
            (13, 92, Some((7, 82))),
            (114, 123, None),
            (124, 168, Some((62, 3))),
            (193, 218, Some((147, 76))),
            (218, 284, None),
            (285, 293, Some((293, 1))),
            (302, 355, Some((201, 72))),
        ],
    )
}

#[test]
fn j3_a_jump_stop_can_blame_a_note_before_the_selection() {
    let before = TimingStop::DisplacedNoteMove(NoteSide::Before);
    let e = jump_blamed_on_a_note_before();
    let ids = [2, 4, 5, 6];
    assert_eq!(
        e.stops(&ids, TimingEdit::Move),
        stopped((-19, 0), before, TimingStop::NextFixedByHand)
    );
    // 端の隣で、7 番目が M0 の 302 へ跳んで戻り、3 番目は 1 フレームだけ動く。
    let at = |delta: i64| {
        e.with_values(&[
            (2, (114 + delta, 9)),
            (4, (147 + delta, 76)),
            (5, (223 + delta, 68)),
            (6, (292 + delta, 1)),
        ])
        .spans()
    };
    assert_eq!(
        at(-19),
        vec![
            (7, 82),
            (95, 9),
            (105, 20),
            (128, 76),
            (204, 68),
            (273, 8),
            (283, 72)
        ]
    );
    assert_eq!(
        at(-20),
        vec![
            (7, 82),
            (94, 9),
            (104, 20),
            (127, 76),
            (203, 68),
            (272, 8),
            (302, 53)
        ]
    );

    // 止まった所で離し、同じ向きにもう一度動かしても進まず、同じ理由が返る (J4)。
    let stopped_e = e.applied(&e.plan(&ids, TimingEdit::Move).step(-19));
    assert_eq!(
        stopped_e.stops(&ids, TimingEdit::Move),
        stopped((0, 0), before, TimingStop::NextFixedByHand)
    );

    // 素朴な計算と比べる。
    check_case(
        &Scene::new(e),
        0b11_1010,
        TimingEdit::Move,
        &mut HashMap::new(),
        &Tally::default(),
    );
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
/// 伸ばせない長さを、手で少し前に置いたもの。
const SHORT_HAND: Variant = (10, Some((-8, 11)));
/// 値の位置が少し後ろの音符。
const SLIGHTLY_LATER: Variant = (20, Some((6, 21)));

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
const FAMILIES: [Family; 4] = [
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
        heads: &[12],
        gaps: &[0, 2, 12],
        tails: &[0, 12],
    },
    Family {
        notes: 5,
        variants: &[AUTO, SHORT, LATER],
        heads: &[12],
        gaps: &[0, 12],
        tails: &[0, 12],
    },
    // 伸ばせない列の先頭の前に別の列があり、後ろに値の位置に置けない手の音符が続く配置。
    Family {
        notes: 3,
        variants: &[AUTO, SHORT, SHORT_HAND, EARLIER, LATER, SLIGHTLY_LATER],
        heads: &[12],
        gaps: &[0, 2, 21],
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

    /// 右端の操作で、ほかの理由より先に返る、列の先頭の理由 (11・12)。 `spans` は、12 の長さを見る版。
    fn column_head_reason(
        &self,
        notes: &[NoteLimits],
        spans: &Spans,
        direction: i64,
    ) -> Option<TimingStop> {
        if self.edit != TimingEdit::RightEdge {
            return None;
        }
        let heads: Vec<usize> = (0..self.song.notes.len())
            .filter(|&i| self.is_column_head(i))
            .collect();
        if heads.iter().any(|&h| !notes[h].stretchable) {
            Some(TimingStop::SelectedNotStretchable)
        } else if direction < 0 && heads.iter().any(|&h| spans[h].1 == notes[h].min_len) {
            Some(TimingStop::SelectedAtMinimum)
        } else {
            None
        }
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
            // 書き換えない手で決めた音符の開始が、値から遠ざからず、値の位置を通り越さない (M0 の開始と値の
            // 開始の間、両端を含む)。
            if !written.iter().any(|entry| entry.0 == i)
                && let Some(manual) = self.song.notes[i].timing.manual
            {
                let value = manual.start.0;
                if !(start0.min(value)..=start0.max(value)).contains(&start) {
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
    /// 下 (添字 0) と上 (添字 1) の向きが、跳ぶことだけで止まったか。
    jumped: [bool; 2],
}

/// 下の向きと上の向きの、`NaiveRange::jumped` の添字。
fn side_of(direction: i64) -> usize {
    usize::from(direction > 0)
}

impl Naive<'_> {
    fn range(&self) -> NaiveRange {
        let base = self.song_at(0).spans();
        let mut result = NaiveRange {
            base,
            lo: 0,
            hi: 0,
            inside: Vec::new(),
            jumped: [false; 2],
        };
        if result.base != *self.m0 {
            return result;
        }
        assert!(self.holds(0, &result.base), "δ = 0 は条件を満たす");
        result.inside.push((0, result.base.clone()));
        for direction in [1i64, -1] {
            let mut delta = direction;
            // 1 つ手前の δ の配置。
            let mut previous = result.base.clone();
            loop {
                let spans = self.song_at(delta).spans();
                if !self.holds(delta, &spans) {
                    break;
                }
                // どの音符も跳ばない (隣り合う δ で、開始も終わりも 1 フレームより大きく動かない)。
                let jumps_here =
                    previous
                        .iter()
                        .zip(&spans)
                        .any(|(&(start0, len0), &(start, len))| {
                            let end0 = i128::from(start0) + i128::from(len0);
                            let end = i128::from(start) + i128::from(len);
                            start0.abs_diff(start) > 1 || end0.abs_diff(end) > 1
                        });
                if jumps_here {
                    result.jumped[side_of(direction)] = true;
                    break;
                }
                previous.clone_from(&spans);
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
}

/// 総当たりの数えたもの。
#[derive(Default)]
struct Tally {
    cases: AtomicU64,
    movable: AtomicU64,
    mismatched: AtomicU64,
    resolved: AtomicU64,
    round_trips: AtomicU64,
    /// 範囲の端の 1 フレーム先で返った原因の数。 添字は優先の数 - 1。
    stops: [AtomicU64; 14],
    /// 跳ぶことだけで止まった向きの数。
    jumped: AtomicU64,
}

impl Tally {
    /// 原因ごとの件数。
    fn stop_counts(&self) -> [u64; 14] {
        std::array::from_fn(|row| self.stops[row].load(Ordering::Relaxed))
    }
}

/// 1 つの曲の、選び方と操作によらないもの。
struct Scene {
    song: Song,
    map: TimeMap,
    m0: Spans,
    /// 音符の配置の材料 (最短の長さ、伸ばせるか)。
    notes: Vec<NoteLimits>,
    /// 間の配置の材料 (時間マップの G)。
    gaps: Vec<GapLimits>,
}

impl Scene {
    fn new(song: Song) -> Scene {
        let map = song.time_map();
        let m0 = song.spans();
        let (notes, gaps) = song.with_input(|input| {
            let solver = PlacementSolver::new(input).expect("順に並んだ音符");
            (solver.notes().to_vec(), solver.gaps().to_vec())
        });
        Scene {
            song,
            map,
            m0,
            notes,
            gaps,
        }
    }
}

/// 1 つの曲の 1 つの選び方と操作を、素朴な計算と比べる。
fn check_case(
    scene: &Scene,
    mask: u32,
    edit: TimingEdit,
    plans: &mut HashMap<u32, TimingPlan>,
    tally: &Tally,
) {
    let Scene {
        song,
        map,
        m0,
        notes,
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
    check_stops(
        &naive,
        &plan,
        &expected,
        &ids,
        (notes, gaps),
        tally,
        &context,
    );
    check_advice(scene, mask, edit, &plan, plans, &context);
    plans.insert(mask, plan.clone());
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
    let placements: HashMap<i64, &Spans> = expected
        .inside
        .iter()
        .map(|(delta, spans)| (*delta, spans))
        .collect();
    for (delta, spans) in &expected.inside {
        // 0 の側の隣の δ (δ = 0 では自分)。
        let previous = placements[&(delta - delta.signum())];
        check_inside(&naive, gaps, *delta, previous, spans, &context);
    }
    check_round_trip(&naive, &plan, &expected, &ids, tally, &context);
}

/// P9: 範囲の外の望みにはいつも原因があり、中の望みにはない。 原因は、それが成り立つための最低限の事実を
/// 満たす。 事実は、範囲の端の版とその 1 フレーム先の版を `resolve_time_map` で解いて調べる。
fn check_stops(
    naive: &Naive,
    plan: &TimingPlan,
    expected: &NaiveRange,
    ids: &[u64],
    limits: (&[NoteLimits], &[GapLimits]),
    tally: &Tally,
    context: &dyn Fn() -> String,
) {
    for delta in [expected.lo, 0, expected.hi] {
        assert_eq!(plan.step(delta).stop, None, "δ {delta}: {}", context());
    }
    for (edge, direction) in [(expected.lo, -1), (expected.hi, 1)] {
        let found = plan.step(edge + direction).stop;
        // 端より遠い望みでも同じ原因になる。
        let far = if direction > 0 { i64::MAX } else { i64::MIN };
        assert_eq!(plan.step(far).stop, found, "{}", context());
        assert!(found.is_some(), "原因がない ({direction}): {}", context());
        let stop = found.expect("原因");
        // 12 の長さを見る版。 基準の版が M0 と違えば M0、同じなら範囲の端の版。
        let same_base = expected.base == *naive.m0;
        let at_edge = if same_base {
            naive.song_at(edge).spans()
        } else {
            naive.m0.clone()
        };
        if let Some(head) = naive.column_head_reason(limits.0, &at_edge, direction) {
            assert_eq!(stop, head, "({direction}): {}", context());
        } else {
            assert!(
                !matches!(row(stop), 11 | 12),
                "列の先頭は伸び縮みできる {stop:?} ({direction}): {}",
                context()
            );
            let holds = if same_base {
                let beyond = naive.song_at(edge + direction).spans();
                cause_fact(naive, limits, (&at_edge, &beyond), direction, stop)
            } else {
                displaced_fact(naive, &expected.base, naive.m0, stop)
            };
            assert!(
                holds,
                "原因 {stop:?} ({direction}) の事実がない: {}",
                context()
            );
        }
        tally.stops[row(stop) - 1].fetch_add(1, Ordering::Relaxed);
        if expected.jumped[side_of(direction)] {
            // J3: 跳ぶことだけで止まった向きの原因は、13 か 14。
            let displaced = match naive.edit {
                TimingEdit::Move => 13,
                TimingEdit::RightEdge => 14,
            };
            assert_eq!(row(stop), displaced, "{}", context());
            // J4: 端の値を書いた版からは、同じ向きに動かせず、原因が返る。
            let again = naive.song.applied(&plan.step(edge)).plan(ids, naive.edit);
            let limit = if direction > 0 {
                *again.range().end()
            } else {
                *again.range().start()
            };
            assert_eq!(limit, 0, "同じ向きに進む: {}", context());
            assert!(
                again.step(direction).stop.is_some(),
                "原因がない ({direction}): {}",
                context()
            );
            tally.jumped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// P9・J6: 「一緒に選ぶと動かせます」の行 (1〜6・8・13) では、文の指す音符を選択に足すことを繰り返して確かめる。
/// 文の指す音符が 1 つもないことはない。
///
/// 本体の操作では、止まった向きの範囲が広がる。 選んだまとまりが複数あると文は複数の音符を指せるので、1 つずつ
/// 足して、どれかの足し方で広がればよい。 どの足し方でも広がらないのは、どの音符を足しても広がらない場合だけである。
///
/// 右端の操作では、足していった先のどれも、範囲が広がらないまま 11・12 で終わらない。 11・12 はほかの理由より先に
/// 返るので、1・4 を返すのは列の先頭が伸び縮みできるときだけで、後ろの音符を足しても列の先頭は増えない。 足しても
/// 広がらずに 7・10・14 で終わる配置は残る (design doc の「次の性質は受け入れる」) ので、広がることは求めない。
fn check_advice(
    scene: &Scene,
    mask: u32,
    edit: TimingEdit,
    plan: &TimingPlan,
    plans: &mut HashMap<u32, TimingPlan>,
    context: &dyn Fn() -> String,
) {
    let count = scene.song.notes.len();
    // `plans` は、この曲と操作で作った計画。 同じ選び方の計画は作り直さない。
    let mut plan_for = |chosen: u32| {
        if let Some(cached) = plans.get(&chosen) {
            return cached.clone();
        }
        let ids: Vec<u64> = (0..count as u64)
            .filter(|i| chosen & (1 << i) != 0)
            .map(|i| i + 1)
            .collect();
        let next = scene.song.try_plan_from(&scene.map, &ids, edit);
        assert!(next.is_some(), "計画が作れない");
        let next = next.expect("計画");
        plans.insert(chosen, next.clone());
        next
    };
    for direction in [-1i64, 1] {
        let limit = |plan: &TimingPlan| {
            if direction > 0 {
                *plan.range().end()
            } else {
                -*plan.range().start()
            }
        };
        let stop_of = |plan: &TimingPlan| {
            plan.step(if direction > 0 { i64::MAX } else { i64::MIN })
                .stop
        };
        let advises = |stop: &TimingStop| matches!(row(*stop), 1..=6 | 8 | 13);
        let Some(first) = stop_of(plan).filter(advises) else {
            continue;
        };
        let mut visited = HashSet::from([mask]);
        let mut open = vec![(mask, plan.clone())];
        let mut widened = false;
        while let Some((chosen, current)) = open.pop() {
            if limit(&current) > limit(plan) {
                widened = true;
                // 右端では、ほかの足し方の先も調べる。
                if edit == TimingEdit::Move {
                    break;
                }
                continue;
            }
            if edit == TimingEdit::RightEdge {
                assert!(
                    !matches!(stop_of(&current).map(row), Some(11 | 12)),
                    "文に従うと選んだ音符が短くて終わる {first:?} ({direction})、選択 {chosen:b}: {}",
                    context()
                );
            }
            let Some(advice) = stop_of(&current).filter(advises) else {
                continue;
            };
            let selected: Vec<bool> = (0..count).map(|i| chosen & (1 << i) != 0).collect();
            let named = named_notes(scene, &selected, edit, advice, direction, limit(&current));
            assert!(
                !named.is_empty(),
                "文の指す音符がない {advice:?} ({direction}): {}",
                context()
            );
            for i in named {
                let more = chosen | (1 << i);
                if visited.insert(more) {
                    open.push((more, plan_for(more)));
                }
            }
        }
        if !widened && edit == TimingEdit::Move {
            // 行き止まり。 どう足しても広がらないのでなければ誤り。
            let widening = (0..(1u32 << count))
                .filter(|&more| more & mask == mask)
                .find(|&more| limit(&plan_for(more)) > limit(plan));
            assert!(
                widening.is_none(),
                "文に従うと行き止まる {first:?} ({direction})、広がる選択 {widening:?}: {}",
                context()
            );
        }
    }
}

/// 止まった原因 `stop` の文が指す、選んでいない音符。 `limit` は止まった向きの範囲の大きさ。
///
/// 右端の 1・4 の文が指すのは、選んだ音符のすぐ後ろに、つながるか短い間を挟んで続く音符だけである。 長い間の後ろの
/// 音符は別の列の先頭になるので、足すことは文に従うことではない。
/// 本体の 1・3・4 を絞らないのは、本体の照合が「どれかの足し方で範囲が広がればよい」もので、広く足しても誤って落ちないためである。
fn named_notes(
    scene: &Scene,
    selected: &[bool],
    edit: TimingEdit,
    stop: TimingStop,
    direction: i64,
    limit: i64,
) -> Vec<usize> {
    let count = selected.len();
    let ahead = |i: usize| i > 0 && selected[i - 1];
    let behind = |i: usize| i + 1 < count && selected[i + 1];
    let naive = Naive {
        song: &scene.song,
        m0: &scene.m0,
        selected,
        edit,
    };
    match row(stop) {
        1 | 3 | 4 | 6 => (0..count)
            .filter(|&i| {
                !selected[i] && ahead(i) && (edit == TimingEdit::Move || naive.continues(i))
            })
            .collect(),
        2 | 5 | 8 => (0..count).filter(|&i| !selected[i] && behind(i)).collect(),
        _ => {
            // 13: 動かした位置に置けていない、手で動かした音符。
            let base = naive.song_at(0).spans();
            // 判定する版と、基準の版が M0 と同じときは範囲の端の版 (違うときは M0)。
            let (version, edge) = if base == scene.m0 {
                (
                    naive.song_at(direction * (limit + 1)).spans(),
                    naive.song_at(direction * limit).spans(),
                )
            } else {
                (base, scene.m0.clone())
            };
            (0..count)
                .filter(|&i| {
                    !selected[i]
                        && naive.song.notes[i].timing.manual.is_some_and(|manual| {
                            manual.start.0 != scene.m0[i].0
                                && (version[i].0 != scene.m0[i].0 || version[i].0 != edge[i].0)
                        })
                })
                .collect()
        }
    }
}

/// design の表の優先の数。
fn row(stop: TimingStop) -> usize {
    match stop {
        TimingStop::NextNotStretchable => 1,
        TimingStop::PreviousNotStretchable => 2,
        TimingStop::NextFixedByHand => 3,
        TimingStop::NextAtMinimum => 4,
        TimingStop::PreviousAtMinimum => 5,
        TimingStop::GapToNextMove => 6,
        TimingStop::GapToNextRightEdge => 7,
        TimingStop::GapToPrevious => 8,
        TimingStop::HeadGap => 9,
        TimingStop::TailGap => 10,
        TimingStop::SelectedNotStretchable => 11,
        TimingStop::SelectedAtMinimum => 12,
        TimingStop::DisplacedNoteMove(_) => 13,
        TimingStop::DisplacedNoteRightEdge(_) => 14,
    }
}

/// 13・14 の事実。 値を書かない手で決めた音符で、M0 の開始が値と違い、`version` で開始が M0 か `edge` の
/// どちらかから変わるもののうち、選んだ音符に最も近いもの (同じ近さなら前) が、`stop` の側にある。 `edge` は、
/// 基準の版が M0 と同じときは範囲の端の版、違うときは M0。
fn displaced_fact(naive: &Naive, version: &Spans, edge: &Spans, stop: TimingStop) -> bool {
    let (side, edit) = match stop {
        TimingStop::DisplacedNoteMove(side) => (side, TimingEdit::Move),
        TimingStop::DisplacedNoteRightEdge(side) => (side, TimingEdit::RightEdge),
        _ => return false,
    };
    let written: Vec<usize> = naive.written(0).iter().map(|entry| entry.0).collect();
    let mut nearest: Option<(usize, NoteSide)> = None;
    for (i, note) in naive.song.notes.iter().enumerate() {
        let displaced = note.timing.manual.is_some_and(|manual| {
            manual.start.0 != naive.m0[i].0
                && (version[i].0 != naive.m0[i].0 || version[i].0 != edge[i].0)
        });
        if written.contains(&i) || !displaced {
            continue;
        }
        for (j, _) in naive.selected.iter().enumerate().filter(|entry| *entry.1) {
            let between = i.abs_diff(j) - 1;
            let found = if i < j {
                NoteSide::Before
            } else {
                NoteSide::After
            };
            let closer = nearest.is_none_or(|(distance, side)| {
                between < distance
                    || (between == distance && side == NoteSide::After && found == NoteSide::Before)
            });
            if closer {
                nearest = Some((between, found));
            }
        }
    }
    edit == naive.edit && nearest.is_some_and(|(_, found)| found == side)
}

/// 基準の版が M0 と同じときの原因の事実。 `at_edge` は範囲の端の版、`beyond` はその 1 フレーム先の版。
fn cause_fact(
    naive: &Naive,
    (notes, gaps): (&[NoteLimits], &[GapLimits]),
    (at_edge, beyond): (&Spans, &Spans),
    direction: i64,
    stop: TimingStop,
) -> bool {
    let count = naive.song.notes.len();
    let source_len = naive.song.source_len as i64;
    let selected: Vec<usize> = (0..count).filter(|&i| naive.selected[i]).collect();
    let free = |i: usize| i < count && !naive.selected[i];
    let end = |i: usize| at_edge[i].0 + at_edge[i].1 as i64;
    let at_min = |i: usize| at_edge[i].1 == notes[i].min_len;
    let rigid = |i: usize| !notes[i].stretchable;
    let moving = naive.edit == TimingEdit::Move;
    let (earlier, later) = (direction < 0, direction > 0);
    // 本体を前へ動かすとき、選んだ音符の長さが M0 と書く長さの長い方に届いていないなら、後ろへ伸びられる。
    let grown = |b: usize| {
        let note = &naive.song.notes[b];
        let written = note
            .timing
            .manual
            .map_or(naive.m0[b].1, |manual| manual.len.0);
        !(moving && earlier) || rigid(b) || at_edge[b].1 >= naive.m0[b].1.max(written)
    };
    // 手で決めた音符の値の位置が、止めた向きの先にあり、そこから出てもいないので、付いて来られる。
    let may_follow = |i: usize| {
        moving
            && !naive.selected[i]
            && naive.song.notes[i].timing.manual.is_some_and(|manual| {
                let value = manual.start.0;
                let range = naive.m0[i].0.min(value)..=naive.m0[i].0.max(value);
                // 端の間がこれより短くならない長さ。 本番の `GapLimits::shortest_len` を使わず、条件の側で独立に求める。
                let floor = |g: usize| {
                    let gap = gaps[g];
                    if gap.keeps_len() {
                        gap.len as i64
                    } else {
                        gap.limit_len as i64
                    }
                };
                let pinned = if direction < 0 {
                    i == 0 && at_edge[i].0 <= floor(0)
                } else {
                    // 手で決めた最後の音符は、もとの長さと値の長さの短い方まで縮む。
                    let src = naive.song.notes[i].src;
                    let shortest = (src.end.0 - src.start.0)
                        .min(manual.len.0)
                        .max(notes[i].min_len);
                    i + 1 == count
                        && end(i) >= naive.song.source_len as i64 - floor(count)
                        && (rigid(i) || at_edge[i].1 <= shortest)
                };
                !pinned
                    && (value - at_edge[i].0).signum() == direction
                    && range.contains(&beyond[i].0)
            })
    };
    // 付いて来られる `neighbor` を原因にするのは、選んだ音符 `b` のまとまりの反対側に、はっきりした妨げ
    // (続いていて、付いて来られず、最短の長さの音符) がないときだけ。
    let fair = |b: usize, neighbor: usize| {
        let mut first = b;
        while first > 0 && naive.selected[first - 1] {
            first -= 1;
        }
        let mut last = b;
        while last + 1 < count && naive.selected[last + 1] {
            last += 1;
        }
        let other = if neighbor > b {
            // 反対側は、まとまりの手前の音符。
            first.checked_sub(1).map(|m| (m, m + 1))
        } else {
            (last + 1 < count).then_some((last + 1, last + 1))
        };
        // (音符, その音符との間を表す後ろ側の番号)。
        let other_is_blocking = other.is_some_and(|(m, gap)| {
            // 後ろの手で決めた音符は、まとまりの最後がもう縮まないときだけ妨げる。
            let reached = m < b || !naive.hand(m) || at_min(last) || rigid(last);
            naive.continues(gap)
                && !may_follow(m)
                && at_min(m)
                && reached
                && ((m < b && earlier) || (m > b && later))
        });
        !may_follow(neighbor) || !other_is_blocking
    };
    // 選んだ音符のすぐ後ろに続く、選んでいない音符。
    let next = |test: &dyn Fn(usize) -> bool| {
        selected
            .iter()
            .any(|&b| free(b + 1) && naive.continues(b + 1) && test(b + 1) && fair(b, b + 1))
    };
    // 選んだ音符のすぐ前に続く、選んでいない音符。
    let previous = |test: &dyn Fn(usize) -> bool| {
        selected
            .iter()
            .any(|&a| a > 0 && free(a - 1) && naive.continues(a) && test(a - 1) && fair(a, a - 1))
    };
    // 後ろの長い間が G。 `next_may_be_selected` なら、間の後ろが選んだ音符 (別の列の先頭) でもよい。
    let long_gap_next = |next_may_be_selected: bool| {
        selected.iter().any(|&b| {
            b + 1 < count
                && (next_may_be_selected || free(b + 1))
                && !naive.continues(b + 1)
                && at_edge[b + 1].0 - end(b) == gaps[b + 1].limit_len as i64
                && (naive.selected[b + 1] || fair(b, b + 1))
        })
    };
    match stop {
        TimingStop::NextNotStretchable => selected.iter().any(|&b| {
            free(b + 1) && naive.continues(b + 1) && !naive.hand(b + 1) && rigid(b + 1) && grown(b)
        }),
        TimingStop::PreviousNotStretchable => moving && previous(&rigid),
        TimingStop::NextFixedByHand => {
            moving
                && next(&|n| {
                    let value = naive.song.notes[n]
                        .timing
                        .manual
                        .map(|manual| manual.start.0);
                    value.is_some_and(|value| {
                        let span = naive.m0[n].0.min(value)..=naive.m0[n].0.max(value);
                        beyond[n].0 == at_edge[n].0 || !span.contains(&beyond[n].0)
                    })
                })
        }
        TimingStop::NextAtMinimum => {
            next(&|n| (later && at_min(n)) || (!moving && naive.hand(n) && rigid(n)))
        }
        TimingStop::PreviousAtMinimum => moving && earlier && previous(&at_min),
        TimingStop::GapToNextMove => moving && later && long_gap_next(false),
        TimingStop::GapToNextRightEdge => !moving && later && long_gap_next(true),
        TimingStop::GapToPrevious => {
            moving
                && earlier
                && selected.iter().any(|&a| {
                    a > 0
                        && free(a - 1)
                        && !naive.continues(a)
                        && at_edge[a].0 - end(a - 1) == gaps[a].limit_len as i64
                        && (at_min(a - 1) || rigid(a - 1))
                        && fair(a, a - 1)
                })
        }
        TimingStop::HeadGap => {
            moving
                && naive.selected[0]
                && (gaps[0].len == 0 || (earlier && at_edge[0].0 == gaps[0].limit_len as i64))
        }
        TimingStop::TailGap => {
            let last = count - 1;
            naive.selected[last]
                && ((gaps[count].len == 0 && grown(last))
                    || (later && source_len - end(last) == gaps[count].limit_len as i64))
        }
        // 11・12 は、先に `Naive::column_head_reason` で調べる。
        TimingStop::SelectedNotStretchable | TimingStop::SelectedAtMinimum => false,
        TimingStop::DisplacedNoteMove(_) | TimingStop::DisplacedNoteRightEdge(_) => {
            displaced_fact(naive, beyond, at_edge, stop)
        }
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

/// P1・P3・J2: 範囲の中の δ の配置。 `previous` は 0 の側の隣の δ の配置。
fn check_inside(
    naive: &Naive,
    limits: &[GapLimits],
    delta: i64,
    previous: &Spans,
    spans: &Spans,
    context: &dyn Fn() -> String,
) {
    let song = naive.song;
    let count = song.notes.len();
    for i in 0..count {
        let (start0, len0) = previous[i];
        let (start, len) = spans[i];
        let end0 = i128::from(start0) + i128::from(len0);
        let end = i128::from(start) + i128::from(len);
        assert!(
            start0.abs_diff(start) <= 1 && end0.abs_diff(end) <= 1,
            "δ {delta} で音符 {} が跳ぶ: {}",
            i + 1,
            context()
        );
    }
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
            // 手で決めた音符は、値の開始との差が減るか、開始が同じで長さだけが変わる。
            if let Some(manual) = song.notes[i].timing.manual {
                let value = i128::from(manual.start.0);
                let from_value = i128::from(spans[i].0) - value;
                let m0_from_value = i128::from(naive.m0[i].0) - value;
                assert!(
                    spans[i].0 == naive.m0[i].0 || from_value.abs() < m0_from_value.abs(),
                    "δ {delta} で離れた音符 {} が値に近づかずに動く: {}",
                    i + 1,
                    context()
                );
            }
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

/// `scenes` 個の曲を並行で調べる。 `build` は番号から、曲と調べる選び方 (音符の番号のビット) を作る。 両方の操作を調べる。
fn check_scenes(
    label: &str,
    scenes: usize,
    build: impl Fn(usize) -> (Song, Vec<u32>) + Sync,
) -> Tally {
    let started = Instant::now();
    let tally = Tally::default();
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
                    let (song, masks) = build(index);
                    let scene = Scene::new(song);
                    for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
                        // 大きい選び方から調べると、文に従う照合の使う、音符を足した計画がそろっている。
                        let mut plans = HashMap::new();
                        for &mask in masks.iter().rev() {
                            check_case(&scene, mask, edit, &mut plans, &tally);
                        }
                    }
                }
            });
        }
    });
    eprintln!(
        "{label}: 曲 {scenes}、選び方と操作 {}、動かせる {}、基準の版が M0 と違う {}、範囲の中の δ {}、往復 {}、\
         原因 (優先 1〜14) {:?}、跳びで止まった {}、{threads} スレッド、{:?}",
        tally.cases.load(Ordering::Relaxed),
        tally.movable.load(Ordering::Relaxed),
        tally.mismatched.load(Ordering::Relaxed),
        tally.resolved.load(Ordering::Relaxed),
        tally.round_trips.load(Ordering::Relaxed),
        tally.stop_counts(),
        tally.jumped.load(Ordering::Relaxed),
        started.elapsed()
    );
    tally
}

/// `family` のすべての曲と、すべての空でない選び方を調べる。
fn check_family(family: &Family) -> Tally {
    let label = format!("音符 {}", family.notes);
    check_scenes(&label, family.scene_count(), |index| {
        (family.scene(index), (1..(1u32 << family.notes)).collect())
    })
}

/// 決まった列を返す小さな乱数 (xorshift)。
struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }
}

/// 乱数の曲の数と、1 曲で調べる選び方の数。
const RANDOM_SONGS: usize = 9_000;
const RANDOM_SELECTIONS: usize = 8;

/// `index` 番目の乱数の曲と選び方。 音符は 2〜8 個、間は 0〜25 (半分は短い間の前後の 0〜3)、長さは 1〜90。
/// 手で決めた音符は半分で、そのうち 3 分の 1 は元の位置、残りは開始のずれ ±60 と長さ 1〜90。 選び方の半分は
/// 1 つの音符だけ。
fn random_case(index: usize) -> (Song, Vec<u32>) {
    let mut rng = Rng((index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let count = 2 + rng.below(7);
    let mut cursor = rng.below(26);
    let mut specs = Vec::new();
    for i in 0..count {
        if i > 0 {
            cursor += match rng.below(2) {
                0 => rng.below(4),
                _ => rng.below(26),
            };
        }
        let len = 1 + rng.below(90);
        let manual = match rng.below(6) {
            0..3 => None,
            3 => Some((cursor as i64, len)),
            _ => {
                let start = cursor as i64 + rng.below(121) as i64 - 60;
                Some((start, 1 + rng.below(90)))
            }
        };
        specs.push((cursor, cursor + len, manual));
        cursor += len;
    }
    let tail = rng.below(26);
    let song = Song::new(SMALL_RATE, cursor + tail, &specs);
    let masks = (0..RANDOM_SELECTIONS)
        .map(|selection| {
            let mask = if selection % 2 == 0 {
                1 << rng.below(count)
            } else {
                1 + rng.below((1 << count) - 1)
            };
            mask as u32
        })
        .collect();
    (song, masks)
}

#[test]
fn p4_ranges_match_the_naive_search_for_three_notes() {
    let tally = check_family(&FAMILIES[0]);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
    assert!(tally.mismatched.load(Ordering::Relaxed) > 0);
    assert!(tally.round_trips.load(Ordering::Relaxed) > 0);
}

#[test]
fn p4_ranges_match_the_naive_search_for_four_notes() {
    let tally = check_family(&FAMILIES[1]);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
}

#[test]
fn p4_ranges_match_the_naive_search_for_five_notes() {
    let tally = check_family(&FAMILIES[2]);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
}

#[test]
fn p4_ranges_match_the_naive_search_behind_short_column_heads() {
    let tally = check_family(&FAMILIES[3]);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
    assert!(tally.mismatched.load(Ordering::Relaxed) > 0);
}

#[test]
fn p4_ranges_match_the_naive_search_for_random_songs() {
    let tally = check_scenes("乱数", RANDOM_SONGS, random_case);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
    assert!(tally.jumped.load(Ordering::Relaxed) > 0);
    assert!(tally.mismatched.load(Ordering::Relaxed) > 0);
    assert!(tally.round_trips.load(Ordering::Relaxed) > 0);
}
