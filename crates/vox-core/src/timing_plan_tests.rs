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
            quantize: None,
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
    /// 自動の値だけで決まる配置 (P1) の開始と長さ。 自動の値がなければ `src` のもの。 素朴な計算の「もとの位置」
    /// 「もとの長さ」に使う。
    home: Spans,
}

impl Song {
    fn new(rate: u32, source_len: u64, specs: &[Spec]) -> Song {
        Song::with_unvoiced(rate, source_len, specs, &[])
    }

    /// `new` と同じで、`unvoiced` の範囲 (開始, 終わり) を無声にする。 出だしより後ろがすべて無声の音符は、
    /// 伸ばせない音符になる。
    fn with_unvoiced(rate: u32, source_len: u64, specs: &[Spec], unvoiced: &[(u64, u64)]) -> Song {
        let len = usize::try_from(source_len).expect("曲の長さ");
        let mut class = vec![FrameClass::Silence; len];
        for &(start, end, _) in specs {
            class[start as usize..end as usize].fill(FrameClass::Voiced);
        }
        for &(start, end) in unvoiced {
            class[start as usize..end as usize].fill(FrameClass::Unvoiced);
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
        let home = specs
            .iter()
            .map(|&(start, end, _)| (start as i64, end - start))
            .collect();
        Song {
            rate,
            source_len,
            notes,
            frames: Arc::new(frames),
            home,
        }
    }

    /// 挙げた (識別子, (開始, 長さ)) を自動の値にした曲。
    fn with_quantizes(&self, values: &[(u64, (i64, u64))]) -> Song {
        let mut song = self.clone();
        for &(id, (start, len)) in values {
            let note = song.notes.iter_mut().find(|note| note.id.0 == id);
            note.expect("知っている音符").timing.quantize = Some(OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            });
        }
        // 手の値を除いた版の配置が P1。
        let mut without_manuals = song.clone();
        for note in &mut without_manuals.notes {
            note.timing.manual = None;
        }
        song.home = without_manuals.spans();
        song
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
fn p1_move_shrinks_a_lengthened_note_after_the_next_one_is_at_its_min() {
    // B は 400 に延ばしてあり、手で決めていない X (最短 100) を挟んで、手で決めた D が続く。
    let song = song(&[
        (1000, 1300, Some((1000, 400))),
        (1300, 1600, None),
        (1600, 1900, Some((1600, 300))),
    ]);
    assert_eq!(song.spans(), vec![(1000, 400), (1400, 200), (1600, 300)]);
    // +100 で X が最短。 その先は B が縮みながら動き、+400 で B も最短になる。 +401 では D が後ろへ送られる。
    let plan = song.plan(&[1], TimingEdit::Move);
    assert_eq!(plan.range(), -995..=400);
    let spans = song.applied(&plan.step(400)).spans();
    assert_eq!(spans, vec![(1400, 100), (1500, 100), (1600, 300)]);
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
    assert_eq!(plan.range(), -995..=400);
    let step = plan.step(-300);
    assert_eq!(timings(&step.command), vec![(1, (700, 600))]);
    assert_eq!(song.applied(&step).spans()[0], (700, 600));
}

#[test]
fn p2_a_base_that_moves_a_displaced_note_allows_only_zero() {
    // A は 1300 に置きたいが、B が最短でも、別の列の C の手前の 1290 までしか置けない。 B に値を書くと A が動く。
    let song = song(&[
        (1000, 1300, Some((1300, 300))),
        (1300, 1600, None),
        (1700, 2000, None),
    ]);
    assert_eq!(song.spans(), vec![(1290, 300), (1590, 100), (1700, 300)]);
    for edit in [TimingEdit::Move, TimingEdit::RightEdge] {
        let plan = song.plan(&[2], edit);
        assert_eq!(plan.range(), 0..=0);
        for desired in [-1, 0, 1] {
            let step = plan.step(desired);
            assert_eq!((step.delta, step.command), (0, None));
        }
    }
    // A も一緒に選ぶと、基準の版が M0 と同じになって動かせる。
    assert_eq!(song.range(&[1, 2], TimingEdit::Move), (-1285, 0));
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
    // A・B の列を延ばすと、最短の C を挟んで、別の列の先頭 D が後ろへ送られる。 列の先頭の開始が動くので
    // 許さない。
    let song = song(&[
        (1000, 1300, None),
        (1300, 1600, Some((1600, 300))),
        (1600, 1900, None),
        (1910, 2210, None),
    ]);
    assert_eq!(
        song.spans(),
        vec![(1000, 600), (1600, 300), (1900, 100), (2010, 200)]
    );
    assert_eq!(
        song.stops(&[1, 2, 4], TimingEdit::RightEdge),
        stopped(
            (-100, 0),
            TimingStop::SelectedAtMinimum,
            TimingStop::NextAtMinimum
        )
    );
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
    let scene = Scene::new(song.clone());
    let naive = Naive {
        song: &song,
        limits: &scene.notes,
        m0: &scene.m0,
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
    // 1 番目を前へ動かすと、値の位置に置けずにいた 2 番目が値の方へ戻り、短い間を挟んで続く 3 番目が引かれる。
    // 3 番目は M0 で 31、値は 25。 -6 で値の位置に着き、その先は通り越すので動かせない。
    let song = pulled_past_its_value();
    assert_eq!(song.spans(), vec![(11, 8), (21, 8), (31, 8)]);
    assert_eq!(song.range(&[1], TimingEdit::Move), (-6, 0));
    let scene = Scene::new(song.clone());
    let naive = Naive {
        song: &song,
        limits: &scene.notes,
        m0: &scene.m0,
        selected: &[true, false, false],
        edit: TimingEdit::Move,
    };
    let start_of_third = |delta: i64| naive.song_at(delta).spans()[2].0;
    assert_eq!(
        [start_of_third(0), start_of_third(-6), start_of_third(-7)],
        [31, 25, 24]
    );
}

/// 2 番目は値が曲の頭より前だが、別の列の 1 番目の後ろの 21 にしか置けない。 3 番目は値が 25 だが、2 番目に
/// 続くので 31 にある。
fn pulled_past_its_value() -> Song {
    Song::new(
        SMALL_RATE,
        44,
        &[
            (11, 19, None),
            (25, 33, Some((-9, 45))),
            (35, 43, Some((25, 1))),
        ],
    )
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
        // 前へは、最短になった A を一緒にずらして、曲の頭との間が 5 になる所まで。
        assert_eq!(plan.range(), -1195..=200, "C {c:?}");
        let pushed = song.applied(&plan.step(1000));
        assert_eq!(
            pushed.spans()[1..],
            [(1500, 100), (c.0 as i64, 300)],
            "C {c:?}"
        );
        let back = pushed.plan(&[2], TimingEdit::Move);
        assert_eq!(back.range(), -1395..=0, "C {c:?}");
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
    // +200 で挟まれた X が最短 (100)。 その先は A が縮み、+400 で最短。 +401 では D が後ろへ送られる。
    assert_eq!(song.range(&[1], TimingEdit::Move), (-995, 400));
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
fn p4_an_unstretchable_auto_next_moves_along_and_a_fixed_song_end_allows_only_zero() {
    // 伸ばせない C は同じ長さのまま一緒に動き、曲の終わりとの間が 10 になる所まで動かせる。
    for (c, hi) in [((1600, 1640), 1350), ((1610, 1650), 1340)] {
        let song = song(&[(1300, 1600, None), (c.0, c.1, None)]);
        assert_eq!(song.range(&[1], TimingEdit::Move), (-1295, hi), "C {c:?}");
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
        // 本体では、伸ばせない後ろの音符は一緒に動く。
        let song = song(&[(1300, 1600, None), (1600 + gap, 1640 + gap, None)]);
        assert_eq!(
            song.stops(&[1], TimingEdit::Move),
            stopped(
                (-1295, 1350 - gap as i64),
                TimingStop::HeadGap,
                TimingStop::TailGap
            ),
            "間 {gap}"
        );
        // 右端では、選んだ次の列の先頭の開始が動かないので、挟まれた伸ばせない音符が行き場を失う。
        let between = self::song(&[
            (1300, 1600, None),
            (1600 + gap, 1640 + gap, None),
            (1640 + 2 * gap, 1940 + 2 * gap, None),
        ]);
        assert_eq!(
            between.stops(&[1, 3], TimingEdit::RightEdge),
            stopped(
                (0, 0),
                TimingStop::NextNotStretchable,
                TimingStop::NextNotStretchable
            ),
            "間 {gap}"
        );
    }
}

#[test]
fn p9_previous_not_stretchable() {
    for gap in CONTINUING_GAPS {
        // 前の伸ばせない A は手で決めた音符で、開始は動かない。
        let song = song(&[
            (1000, 1040, Some((1000, 40))),
            (1040 + gap, 1340 + gap, None),
        ]);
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
        // 前の A も手で決めた音符で、開始は動かない。
        let song = song(&[
            (1000, 1300, Some((1000, 300))),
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
        // 本体では、最短になった後ろの音符は同じ長さのまま一緒に動くので、曲の終わりとの間が原因になる。
        assert_eq!(
            auto.stops(&[1], TimingEdit::Move),
            stopped(
                (-1295, 1290 - gap as i64),
                TimingStop::HeadGap,
                TimingStop::TailGap
            ),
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
fn p9_next_fixed_by_hand_behind_a_lengthened_note() {
    // B は 400 に延ばしてある。 後ろの、手で決めていない音符が最短になった後は B が縮み、手で決めた D の位置で
    // 止まる。
    let song = song(&[
        (1000, 1300, Some((1000, 400))),
        (1300, 1600, None),
        (1600, 1900, Some((1600, 300))),
    ]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped(
            (-995, 400),
            TimingStop::HeadGap,
            TimingStop::NextFixedByHand
        )
    );
}

#[test]
fn p9_shrinking_the_right_edge_does_not_blame_a_stretchable_next_at_minimum() {
    let song = song(&[(1300, 1600, None), (1600, 1700, None)]);
    assert_eq!(
        song.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (-200, 1290),
            TimingStop::SelectedAtMinimum,
            TimingStop::TailGap
        )
    );
}

#[test]
fn p9_previous_at_minimum_comes_before_the_song_end() {
    for gap in CONTINUING_GAPS {
        // 前の A は手で決めた最短の音符で、開始は動かない。
        let start = 2600 - gap;
        let song = song(&[
            (start, start + 100, Some((start as i64, 100))),
            (2700, 3000, None),
        ]);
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
    // 伸ばせない後ろの音符は一緒に動くので、止めているのは曲の頭との間。
    let both = song(&[(0, 300, None), (300, 340, None)]);
    assert_eq!(
        both.stops(&[1], TimingEdit::Move),
        stopped((0, 0), TimingStop::HeadGap, TimingStop::HeadGap)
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
        (1000, 1300, Some((1600, 300))),
        (1300, 1600, None),
        (1600, 1900, None),
        (2000, 2300, None),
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
    // 2 番目に値を書くと、2 番目を後ろへ送れるようになり、前の 1 番目と後ろの 3 番目の開始がどちらも変わる。
    let song = Song::new(
        SMALL_RATE,
        33,
        &[
            (2, 10, Some((26, 60))),
            (13, 21, None),
            (24, 32, Some((22, 20))),
        ],
    );
    assert_eq!(song.spans(), vec![(3, 8), (13, 8), (23, 8)]);
    assert_eq!(
        song.with_values(&[(2, (13, 8))]).spans(),
        vec![(4, 8), (14, 8), (24, 8)]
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
        (1000, 1300, Some((1600, 300))),
        (1300, 1600, None),
        (1600, 1900, None),
        (2000, 2300, None),
    ]);
    assert_eq!(
        song.spans(),
        vec![
            (700, 790),
            (1490, 300),
            (1790, 100),
            (1890, 100),
            (2000, 300)
        ]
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
        (1700, 2000, None),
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
    // -6 で 3 番目が値の位置に着く。 選んだ 1 番目との間に音符があるので、13。
    assert_eq!(
        pulled_past_its_value().stops(&[1], TimingEdit::Move).1,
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
    // 選んだ音符は、後ろの別の列の音符のために書いた長さより短く置かれていて、後ろが伸ばせない音符でも、長さが
    // 戻る向きには動ける。
    let at_head = song(&[
        (50, 350, Some((50, 500))),
        (350, 390, None),
        (410, 710, None),
    ]);
    let (range, lower, _) = at_head.stops(&[1], TimingEdit::Move);
    assert_eq!((range, lower), ((-45, 0), Some(TimingStop::HeadGap)));
    let behind_a_note = song(&[
        (900, 1000, Some((900, 100))),
        (1000, 1300, Some((1000, 500))),
        (1300, 1340, None),
        (1360, 1660, None),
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
    // 前の伸ばせない手で決めた音符の値は後ろにあるので、付いて行ける。 後ろへ動かす向きで止めたのは、
    // 後ろの手で決めた音符の位置。 優先の数は前の 2 のほうが小さいが、後回しにする。
    let later = Song::new(
        SMALL_RATE,
        46,
        &[
            (3, 8, Some((30, 5))),
            (8, 16, None),
            (16, 46, Some((40, 30))),
        ],
    );
    assert_eq!(
        later.stops(&[2], TimingEdit::Move),
        stopped(
            (0, 0),
            TimingStop::PreviousNotStretchable,
            TimingStop::NextFixedByHand
        )
    );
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
        ((0, 0), Some(TimingStop::PreviousAtMinimum))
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

// ---- 短い隣を一緒にずらす (f177 の C9〜C12) ----

/// 長い音符 A、伸ばせない短い音符 c (長さ 40)、長い音符 B がつながる曲。
const A_C_B: [Spec; 3] = [(1000, 1400, None), (1400, 1440, None), (1440, 1840, None)];

#[test]
fn c9_short_neighbors_do_not_stop_the_edit() {
    use TimingEdit::{Move, RightEdge};
    use TimingStop::{
        GapToNextMove, GapToNextRightEdge, HeadGap, NextFixedByHand, SelectedAtMinimum, TailGap,
    };
    // P1〜P3: 伸ばせない短い音符を挟んで、曲の頭か終わりまで動かせる。
    let song_1 = song(&A_C_B);
    assert_eq!(
        song_1.stops(&[1], Move),
        stopped((-995, 1450), HeadGap, TailGap),
        "P1"
    );
    assert_eq!(
        song_1.stops(&[1], RightEdge),
        stopped((-300, 1450), SelectedAtMinimum, TailGap),
        "P2"
    );
    assert_eq!(
        song_1.stops(&[3], Move),
        stopped((-1295, 1150), HeadGap, TailGap),
        "P3"
    );
    // P4: 後ろにも短い音符が続く。
    let song_4 = song(&[
        (1000, 1400, None),
        (1400, 1440, None),
        (1440, 1840, None),
        (1840, 1880, None),
        (1880, 2280, None),
    ]);
    assert_eq!(
        song_4.stops(&[3], Move),
        stopped((-1295, 1010), HeadGap, TailGap),
        "P4"
    );
    // P5・P6: 短い音符の先が手で決めた音符。 右端では値を書かないので動かせない。
    let song_5 = song(&[
        (1000, 1400, None),
        (1400, 1440, None),
        (1440, 1840, Some((1440, 400))),
    ]);
    assert_eq!(
        song_5.stops(&[1], Move),
        stopped((-995, 300), HeadGap, NextFixedByHand),
        "P5"
    );
    assert_eq!(
        song_5.stops(&[1], RightEdge),
        stopped((0, 0), NextFixedByHand, NextFixedByHand),
        "P6"
    );
    // P7・P8: 短い音符の先が長い間。
    let song_7 = song(&[(1000, 1400, None), (1400, 1440, None), (1600, 2000, None)]);
    assert_eq!(
        song_7.stops(&[1], Move),
        stopped((-995, 150), HeadGap, GapToNextMove),
        "P7"
    );
    assert_eq!(
        song_7.stops(&[1], RightEdge),
        stopped((-300, 150), SelectedAtMinimum, GapToNextRightEdge),
        "P8"
    );
    // P9: 前の短い音符が曲の頭との間に寄る。
    let song_9 = song(&[(100, 140, None), (140, 540, None)]);
    assert_eq!(
        song_9.stops(&[2], Move),
        stopped((-95, 2450), HeadGap, TailGap),
        "P9"
    );
    // P10: 後ろの短い音符が曲の終わりとの間に寄る。
    let song_10 = Song::new(1000, 2540, &[(2000, 2400, None), (2400, 2440, None)]);
    assert_eq!(
        song_10.stops(&[1], Move),
        stopped((-1995, 90), HeadGap, TailGap),
        "P10"
    );
}

#[test]
fn c10_a_gap_is_used_up_before_the_far_column_moves() {
    // P7: A を後ろへ。 短い c が長い間を G (10) まで詰め、間の向こうの B は押さない。
    let song_7 = song(&[(1000, 1400, None), (1400, 1440, None), (1600, 2000, None)]);
    let plan = song_7.plan(&[1], TimingEdit::Move);
    assert_eq!(*plan.range().end(), 150);
    assert_eq!(
        song_7.applied(&plan.step(150)).spans(),
        vec![(1150, 400), (1550, 40), (1600, 400)]
    );
    // その 1 フレーム先の値を書いても、B は動かない。
    let beyond = song_7.with_values(&[(1, (1151, 400))]);
    assert_eq!(beyond.spans()[2], (1600, 400));
    // P11: 短い音符を挟んだ前の、手で決めた Z が最短になる所まで、B を前へ動かせる。
    let song_11 = song(&[
        (1000, 1400, Some((1000, 400))),
        (1500, 1540, None),
        (1540, 1940, None),
    ]);
    let plan = song_11.plan(&[3], TimingEdit::Move);
    assert_eq!(*plan.range().start(), -390);
    assert_eq!(plan.step(-391).stop, Some(TimingStop::GapToPrevious));
    assert_eq!(
        song_11.applied(&plan.step(-390)).spans(),
        vec![(1000, 100), (1110, 40), (1150, 400)]
    );
}

#[test]
fn c10_an_unstretchable_note_right_behind_a_hand_placed_note_is_not_pushed() {
    // P12: 延ばした #0 に押されている #1 (長さ 100)、長い間、#2。 #2 を前へ動かすと、#0 が値の長さから
    // 縮んで #1 が前へ動くことになる。
    let specs: [Spec; 3] = [
        (100, 400, Some((100, 450))),
        (400, 500, None),
        (700, 1000, None),
    ];
    // #1 は出だし (50) より後ろが無声で、伸ばせない。 #1 が動く手前で止まる。
    let rigid = Song::with_unvoiced(1000, 3000, &specs, &[(450, 500)]);
    assert_eq!(rigid.spans(), vec![(100, 450), (550, 100), (700, 300)]);
    let plan = rigid.plan(&[3], TimingEdit::Move);
    assert_eq!(*plan.range().start(), -40);
    assert_eq!(plan.step(-41).stop, Some(TimingStop::GapToPrevious));
    // #1 が伸ばせる音符なら、#0 がもとの長さになる所まで、#1 が前へ動く。
    let soft = song(&specs);
    assert_eq!(soft.spans(), vec![(100, 450), (550, 100), (700, 300)]);
    let plan = soft.plan(&[3], TimingEdit::Move);
    assert_eq!(*plan.range().start(), -190);
    assert_eq!(
        soft.applied(&plan.step(-190)).spans(),
        vec![(100, 300), (400, 100), (510, 300)]
    );
}

#[test]
fn c12_two_selected_columns_around_a_short_note_stop_the_right_edge() {
    // P13: A と D の間の c を選ばないと、A の列と D の列は別で、D の開始は動かせない。
    let song = song(&A_C_B);
    assert_eq!(
        song.stops(&[1, 3], TimingEdit::RightEdge),
        stopped(
            (0, 0),
            TimingStop::NextNotStretchable,
            TimingStop::NextNotStretchable
        )
    );
}

#[test]
fn c11_a_hand_placed_note_behind_short_notes_keeps_its_value() {
    // 長い音符 A の後ろに、伸ばせない短い音符を 0・1・2 個挟んで、手で決めた B が続く。
    for shorts in 0..=2u64 {
        let b = 1400 + 40 * shorts;
        let mut specs: Vec<Spec> = vec![(1000, 1400, None)];
        specs.extend((0..shorts).map(|k| (1400 + 40 * k, 1440 + 40 * k, None)));
        specs.push((b, b + 400, Some((b as i64, 400))));
        let song = song(&specs);
        let plan = song.plan(&[1], TimingEdit::Move);
        assert_eq!(plan.range(), -995..=300, "短い音符 {shorts} 個");
        for delta in [-995, 300] {
            let spans = song.applied(&plan.step(delta)).spans();
            assert_eq!(
                spans.last(),
                Some(&(b as i64, 400)),
                "短い音符 {shorts} 個、δ {delta}"
            );
        }
    }
}

#[test]
fn c12_a_note_that_cannot_move_before_a_fixed_song_end_reports_the_song_end() {
    // B の後ろは、0 フレームの曲の終わりまで伸ばせない c だけ。 B の終わりは 72 で動かず、前の A はもとの開始 12 より
    // 前へ動かないので、B の開始は A の最短の終わり 32 より前へ行けない。 曲の頭との間は 12 フレーム残っている。
    let song = Song::new(
        SMALL_RATE,
        80,
        &[(12, 42, None), (42, 72, Some((42, 45))), (72, 80, None)],
    );
    assert_eq!(
        song.stops(&[2], TimingEdit::Move),
        stopped((-10, 0), TimingStop::TailGap, TimingStop::TailGap)
    );
}

#[test]
fn c12_the_fixed_song_end_is_reported_before_a_displaced_note() {
    // A と D を選んで前へ動かす。 D は、前の c が最短の 20 まで縮み、c の開始はもとの 21 より前へ動かないので、41 より
    // 前へ行けない。 D の長さ 12 は値の 13 に届いていないが、後ろは 0 フレームの曲の終わりである。 B の値の開始 9 は
    // M0 の 11 と違い、A を前へ動かすと値の位置の方へ動く (13 の原因の音符) が、曲の終わりを先に理由にする。
    // 後ろへは、D が M0 の 11 より短くなれず、A に押される B は 11 より後ろへ行けない。
    let song = Song::new(
        SMALL_RATE,
        53,
        &[
            (1, 9, Some((3, 8))),
            (9, 17, Some((9, 8))),
            (21, 42, None),
            (42, 53, Some((42, 13))),
        ],
    );
    assert_eq!(song.spans(), [(3, 8), (11, 8), (21, 21), (42, 11)]);
    assert_eq!(
        song.stops(&[1, 4], TimingEdit::Move),
        stopped((-1, 0), TimingStop::TailGap, TimingStop::NextFixedByHand)
    );
}

#[test]
fn c12_a_base_that_the_written_value_of_the_selected_note_changes_reports_no_reason() {
    // B の M0 は [10, 78)。 M0 の開始と値の長さを書くと、後ろの音符の動く量の限りが変わり、基準の版が M0 と違う。
    // 値を書かない手で決めた音符がないので、13 の原因の音符もない。
    let song = Song::new(
        SMALL_RATE,
        167,
        &[
            (0, 10, None),
            (10, 88, Some((58, 14))),
            (89, 94, None),
            (94, 144, None),
        ],
    );
    assert_eq!(song.spans(), [(0, 10), (10, 68), (79, 5), (84, 60)]);
    assert_eq!(song.stops(&[2], TimingEdit::Move), ((0, 0), None, None));
}

#[test]
fn c12_following_the_message_can_reach_a_selection_without_a_reason() {
    // #1 と #3 は伸ばせない。 #1 の本体は、後ろの手で決めた #2 が値の開始 48 と M0 の開始 28 の間から出ないので、
    // 0 から +20 までで、両方向とも理由 3 になる。
    let song = Song::new(
        SMALL_RATE,
        180,
        &[
            (4, 5, Some((25, 8))),
            (7, 58, Some((48, 9))),
            (58, 65, None),
            (67, 156, None),
        ],
    );
    assert_eq!(song.spans(), [(25, 1), (28, 30), (58, 7), (67, 89)]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped(
            (0, 20),
            TimingStop::NextFixedByHand,
            TimingStop::NextFixedByHand
        )
    );
    // 文に従って #2 も選ぶと、#2 の値の開始が 28 になり、#3 の終わりが 55 まで前へ動けるので、基準の版で #2 が
    // 短くなって #3 と #4 が前へ動く。 値を書かない手で決めた音符はない。
    assert_eq!(song.stops(&[1, 2], TimingEdit::Move), ((0, 0), None, None));
    // #3 も選ぶと広がる。 前は #1 の開始が 1、後ろは #4 の終わりが 178 まで。
    assert_eq!(
        song.stops(&[1, 2, 3], TimingEdit::Move),
        stopped((-24, 91), TimingStop::HeadGap, TimingStop::TailGap)
    );
    // 照合は、#1 の両方向の行き止まりを理由の出ない配置として除く。
    let excused = Exceptions {
        silent: 2,
        ..Exceptions::default()
    };
    assert_eq!(check_move_advice(&song, 0b0001), excused);
}

#[test]
fn c12_following_the_gap_message_can_end_at_the_song_end() {
    // #3 は値の開始 157 に置けず、曲の終わりの 157 で終わる。 #1 の長さは M0 の 81 より縮まず、#3 は後ろへ
    // 押されないので、#1 の本体は、#2 が 20 まで縮んで #3 との間が 2 になる +9 まで。
    let song = Song::new(
        SMALL_RATE,
        157,
        &[
            (5, 17, Some((-4, 81))),
            (18, 104, None),
            (114, 157, Some((157, 37))),
        ],
    );
    assert_eq!(song.spans(), [(1, 81), (83, 21), (114, 43)]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped((0, 9), TimingStop::HeadGap, TimingStop::GapToNextMove)
    );
    // 文に従って #2 と #3 も選ぶと、#3 の終わりが動かないので、後ろへは動かせない。
    assert_eq!(
        song.stops(&[1, 2, 3], TimingEdit::Move),
        stopped((0, 0), TimingStop::HeadGap, TimingStop::TailGap)
    );
    // #2 だけを足すと、#2 が #3 を値の開始の方へ押せるので、#3 が 37 になる +15 まで広がる。
    assert_eq!(
        song.stops(&[1, 2], TimingEdit::Move),
        stopped((0, 15), TimingStop::HeadGap, TimingStop::GapToNextMove)
    );
    let excused = Exceptions {
        tail_after_gap: 1,
        ..Exceptions::default()
    };
    assert_eq!(check_move_advice(&song, 0b001), excused);
}

#[test]
fn c12_following_the_gap_message_on_the_way_can_end_at_the_song_end() {
    // #2 の値の長さ 80 は、#4 を 141 に置くために 65 まで。 #4 は値の開始 200 に置けず、曲の終わりの 207 で終わる。
    let song = Song::new(
        SMALL_RATE,
        207,
        &[
            (4, 7, None),
            (7, 61, Some((52, 80))),
            (63, 122, None),
            (141, 207, Some((200, 21))),
        ],
    );
    assert_eq!(song.spans(), [(49, 3), (52, 65), (119, 20), (141, 66)]);
    // 後ろの #2 は値の開始 52 にあり、動かない。
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped(
            (0, 0),
            TimingStop::NextFixedByHand,
            TimingStop::NextFixedByHand
        )
    );
    // 後ろへは #2 が 65 より縮むので動かず、前へは #1 の開始が 1 になる -48 まで。
    assert_eq!(
        song.stops(&[1, 2], TimingEdit::Move),
        stopped((-48, 0), TimingStop::HeadGap, TimingStop::GapToNextMove)
    );
    // #3 も選ぶと、#4 を押して、#4 が値の長さ 21 になる +45 まで動く。
    assert_eq!(
        song.stops(&[1, 2, 3], TimingEdit::Move),
        stopped((-48, 45), TimingStop::HeadGap, TimingStop::GapToNextMove)
    );
    // #4 も選ぶと、長さ 66 の #4 は、どちらへも動かせない。
    assert_eq!(
        song.stops(&[1, 2, 3, 4], TimingEdit::Move),
        stopped((0, 0), TimingStop::TailGap, TimingStop::TailGap)
    );
    // #1 の文は 3、#2 を足した先が 6 で、6 の文は #3 と #4 を指すので、4 つを選んで 10 になる。
    let excused = Exceptions {
        tail_after_gap: 1,
        ..Exceptions::default()
    };
    assert_eq!(check_move_advice(&song, 0b0001), excused);
}

#[test]
fn c12_a_right_edge_at_minimum_length_reports_a_reason_only_toward_shorter() {
    // #4 に値を書くと、#1 が短くなって #2 と #3 が前へ動く。 値を書かない手で決めた音符に原因はない。 #4 は 15 が
    // 最短なので、縮める向きには 12 が出て、伸ばす向きには理由が出ない。
    let song = Song::new(
        SMALL_RATE,
        236,
        &[
            (0, 37, Some((2, 36))),
            (38, 40, None),
            (42, 126, None),
            (127, 142, None),
            (155, 160, None),
            (163, 196, Some((163, 33))),
            (196, 205, None),
            (212, 231, None),
        ],
    );
    assert_eq!(
        song.spans(),
        [
            (0, 37),
            (38, 2),
            (42, 84),
            (127, 15),
            (155, 5),
            (163, 33),
            (196, 9),
            (212, 19)
        ]
    );
    assert_eq!(
        song.stops(&[4], TimingEdit::RightEdge),
        ((0, 0), Some(TimingStop::SelectedAtMinimum), None)
    );
    // 照合も、理由のない向きを受け入れる。
    check_case(
        &Scene::new(song),
        0b1000,
        TimingEdit::RightEdge,
        &mut HashMap::new(),
        &Tally::default(),
    );
}

#[test]
fn c12_a_selected_auto_note_behind_a_displaced_note_can_report_no_reason() {
    // #2 は値の開始 29 に置けず 18 にある。 #5 に値を書くと、#3 と #4 の「動く量の限り」がなくなって #2 が短く
    // なる。 #2 の開始は変わらないので、13 の原因の音符もない。
    let song = Song::new(
        SMALL_RATE,
        138,
        &[
            (12, 18, Some((12, 6))),
            (18, 104, Some((29, 24))),
            (106, 114, None),
            (116, 128, None),
            (129, 132, None),
        ],
    );
    assert_eq!(
        song.spans(),
        [(12, 6), (18, 35), (55, 8), (65, 63), (129, 3)]
    );
    assert_eq!(song.stops(&[5], TimingEdit::Move), ((0, 0), None, None));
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
        61,
        &[(12, 32, None), (32, 52, Some((-9, 30))), (53, 61, None)],
    )
}

/// 例 C: 0 から 1 フレームで跳ぶ。
fn jump_right_next_to_zero() -> Song {
    Song::new(
        SMALL_RATE,
        70,
        &[(8, 16, None), (17, 47, None), (50, 70, Some((32, 30)))],
    )
}

/// 例 D: 右端。
fn jump_at_the_right_edge() -> Song {
    Song::new(
        SMALL_RATE,
        83,
        &[
            (7, 27, None),
            (27, 57, Some((-6, 30))),
            (63, 83, Some((29, 30))),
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
        b.stops(&[1], TimingEdit::Move),
        stopped((-10, 0), after, TimingStop::NextFixedByHand)
    );
    // 端の隣で、2 番目が M0 の 32 へ戻る。
    let at = |delta: i64| b.with_values(&[(1, (12 + delta, 20))]).spans();
    assert_eq!(at(-10), vec![(2, 20), (22, 30), (53, 8)]);
    assert_eq!(at(-11), vec![(1, 31), (32, 20), (53, 8)]);

    let c = jump_right_next_to_zero();
    assert_eq!(
        c.stops(&[2], TimingEdit::Move),
        stopped((-7, 0), TimingStop::HeadGap, after)
    );
    // 0 の隣で、3 番目が値の側へ跳ぶ。
    let at = |delta: i64| c.with_values(&[(2, (17 + delta, 30))]).spans();
    assert_eq!(at(0), vec![(8, 8), (17, 30), (50, 20)]);
    assert_eq!(at(1), vec![(9, 8), (18, 20), (40, 30)]);

    let d = jump_at_the_right_edge();
    assert_eq!(
        d.stops(&[1], TimingEdit::RightEdge),
        stopped(
            (0, 9),
            TimingStop::SelectedAtMinimum,
            TimingStop::DisplacedNoteRightEdge(NoteSide::After)
        )
    );
    // 端の隣で、3 番目が値の側へ跳ぶ。
    let at = |delta: u64| {
        let start = 21 + delta as i64;
        d.with_values(&[(1, (1, 20 + delta)), (2, (start, 30 - delta))])
            .spans()
    };
    assert_eq!(at(9), vec![(1, 29), (30, 21), (63, 20)]);
    assert_eq!(at(10), vec![(1, 30), (31, 20), (53, 30)]);

    // 代表の例も、素朴な計算と比べる。
    for (song, mask, edit) in [
        (a, 0b10, TimingEdit::Move),
        (b, 0b1, TimingEdit::Move),
        (c, 0b10, TimingEdit::Move),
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
    let stopped_b = b.applied(&b.plan(&[1], TimingEdit::Move).step(-10));
    assert_eq!(
        stopped_b.stops(&[1], TimingEdit::Move),
        stopped(
            (0, 0),
            TimingStop::NextFixedByHand,
            TimingStop::NextFixedByHand
        )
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
            &[(1000, 1040, None), (1040, 1080, None), (1080, 1480, None)],
            &[1, 3],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "11 と 4",
            3000,
            &[(1000, 1040, None), (1040, 1140, None), (1140, 1540, None)],
            &[1, 3],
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
                (1000, 1300, Some((1600, 300))),
                (1300, 1340, None),
                (1340, 1640, None),
                (1700, 2000, None),
            ],
            &[2],
            SelectedNotStretchable,
            SelectedNotStretchable,
        ),
        (
            "12 と 1",
            3000,
            &[(1000, 1100, None), (1100, 1140, None), (1140, 1540, None)],
            &[1, 3],
            SelectedAtMinimum,
            NextNotStretchable,
        ),
        (
            "最短の 1 フレーム上 (1)",
            3000,
            &[(1000, 1101, None), (1101, 1141, None), (1141, 1541, None)],
            &[1, 3],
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
                (1000, 1300, Some((1600, 300))),
                (1300, 1600, None),
                (1600, 1900, None),
                (2000, 2300, None),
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
            &[(1000, 1300, None), (1300, 1340, None), (1340, 1440, None)],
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

/// 例 E: 跳ぶことだけで止まり、理由が前の音符を指す。 跳ぶのは後ろの 4 番目で、原因の音符には、選んだ 1 番目と
/// 3 番目の間で動く 2 番目も当たる。 どちらも選んだ音符の隣なので、「前の」になる。
fn jump_blamed_on_a_note_before() -> Song {
    Song::new(
        SMALL_RATE,
        136,
        &[
            (26, 46, None),
            (49, 69, Some((28, 60))),
            (71, 116, None),
            (116, 136, Some((93, 30))),
        ],
    )
}

#[test]
fn j3_a_jump_stop_can_blame_a_note_before_the_selection() {
    let before = TimingStop::DisplacedNoteMove(NoteSide::Before);
    let e = jump_blamed_on_a_note_before();
    let ids = [1, 3];
    assert_eq!(
        e.stops(&ids, TimingEdit::Move),
        stopped((-10, 0), before, TimingStop::NextFixedByHand)
    );
    // 端の隣で、4 番目が M0 の 116 へ跳んで戻り、2 番目は 1 フレームだけ動く。
    let at = |delta: i64| {
        e.with_values(&[(1, (26 + delta, 20)), (3, (96 + delta, 20))])
            .spans()
    };
    assert_eq!(at(-10), vec![(16, 20), (38, 46), (86, 20), (106, 30)]);
    assert_eq!(at(-11), vec![(15, 20), (37, 46), (85, 31), (116, 20)]);

    // 止まった所で離し、同じ向きにもう一度動かしても進まず、理由が返る (J4)。 4 番目は値の側へ寄っていて、
    // 戻ると値から遠ざかるので、この版では後ろの手で決めた音符が原因になる。
    let stopped_e = e.applied(&e.plan(&ids, TimingEdit::Move).step(-10));
    assert_eq!(
        stopped_e.stops(&ids, TimingEdit::Move),
        stopped(
            (0, 0),
            TimingStop::NextFixedByHand,
            TimingStop::NextFixedByHand
        )
    );

    // 素朴な計算と比べる。
    check_case(
        &Scene::new(e),
        0b101,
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
const FAMILIES: [Family; 5] = [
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
    // 短い音符 (50 ms = 10 フレーム以下) が 1〜2 個続く列の、両側に長い音符や手で決めた音符がある配置。
    Family {
        notes: 5,
        variants: &[AUTO, SHORT, AT_PLACE],
        heads: &[12],
        gaps: &[0, 2, 12],
        tails: &[12],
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
    /// 音符の配置の材料 (最短の長さ、伸ばせるか)。
    limits: &'a [NoteLimits],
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

    /// 同じ続く列の、音符の番号の範囲。
    fn column(&self, i: usize) -> std::ops::Range<usize> {
        let mut head = i;
        while self.continues(head) {
            head -= 1;
        }
        let mut end = i + 1;
        while end < self.song.notes.len() && self.continues(end) {
            end += 1;
        }
        head..end
    }

    /// 選んだ音符を含まない続く列の条件。 手で決めていない音符の開始は M0 から動かない。 次の 2 つは除く: 手で決めた
    /// 音符の直後の伸ばせる音符と、同じ列の、M0 で開始か長さが値と違う手で決めた音符が、値の側へ動くか変わるとき。
    fn other_columns_hold(&self, spans: &Spans) -> bool {
        // `now` が `m0` から `value` の側にある。
        let toward = |now: i128, m0: i128, value: i128| {
            now != m0 && value != m0 && (now > m0) == (value > m0)
        };
        (0..self.song.notes.len()).all(|i| {
            let column = self.column(i);
            if self.hand(i)
                || column.clone().any(|j| self.selected[j])
                || spans[i].0 == self.m0[i].0
            {
                return true;
            }
            let behind_hand_note = i > column.start && self.hand(i - 1);
            if behind_hand_note && self.limits[i].stretchable {
                return true;
            }
            column.into_iter().any(|j| {
                self.song.notes[j].timing.manual.is_some_and(|manual| {
                    let (start, len) = spans[j];
                    let (start0, len0) = self.m0[j];
                    toward(start.into(), start0.into(), manual.start.0.into())
                        || toward(len.into(), len0.into(), manual.len.0.into())
                })
            })
        })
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
    fn column_head_reason(&self, spans: &Spans, direction: i64) -> Option<TimingStop> {
        if self.edit != TimingEdit::RightEdge {
            return None;
        }
        let heads: Vec<usize> = (0..self.song.notes.len())
            .filter(|&i| self.is_column_head(i))
            .collect();
        if heads.iter().any(|&h| !self.limits[h].stretchable) {
            Some(TimingStop::SelectedNotStretchable)
        } else if direction < 0 && heads.iter().any(|&h| spans[h].1 == self.limits[h].min_len) {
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
                    let held_behind =
                        (i + 1..self.column(i).end).any(|j| self.selected[j] || self.hand(j));
                    if (next_auto || fixed_tail) && !held_behind {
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
        self.other_columns_hold(spans)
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
    /// 別の列の長さが値の方へ戻ったために戻れず、往復の確認から除いた数。
    round_trips_blocked: AtomicU64,
    /// 手順 4 による 10 で、文に従う照合から除いた行き止まりの数。
    excused: AtomicU64,
    /// 文に従った先が理由の出ない配置で、文に従う照合から除いた行き止まりの数。
    excused_silent: AtomicU64,
    /// 途中で理由 6 を通る案内の先が 10 で、文に従う照合から除いた行き止まりの数。
    excused_tail_after_gap: AtomicU64,
    /// 原因の音符を足した先が理由の出ない配置だった数。
    mismatch_silent: AtomicU64,
    /// 範囲の端の 1 フレーム先で返った原因の数。 添字は優先の数 - 1。
    stops: [AtomicU64; 14],
    /// 跳ぶことだけで止まった向きの数。
    jumped: AtomicU64,
    /// 基準の版が M0 と違うのに原因の音符がなく、理由が出ない、曲と選び方と操作の数。
    silent: AtomicU64,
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
    /// M0 で、手で決めた音符がすべて値の開始と長さのとおりに置けている。 こういう曲では、理由が出ない配置も、
    /// 文に従った行き止まりも受け入れない。
    every_value_placed: bool,
}

impl Scene {
    fn new(song: Song) -> Scene {
        let map = song.time_map();
        let m0 = song.spans();
        let (notes, gaps) = song.with_input(|input| {
            let solver = PlacementSolver::new(input).expect("順に並んだ音符");
            (solver.notes().to_vec(), solver.gaps().to_vec())
        });
        let every_value_placed = song.notes.iter().zip(&m0).all(|(note, &span)| {
            note.timing
                .manual
                .is_none_or(|value| span == (value.start.0, value.len.0))
        });
        Scene {
            song,
            map,
            m0,
            notes,
            gaps,
            every_value_placed,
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
        every_value_placed,
    } = scene;
    let count = song.notes.len();
    let selected: Vec<bool> = (0..count).map(|i| mask & (1 << i) != 0).collect();
    let ids: Vec<u64> = (0..count as u64)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| i + 1)
        .collect();
    let naive = Naive {
        song,
        limits: notes,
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
    check_stops(&naive, &plan, &expected, &ids, scene, tally, &context);
    let excused = check_advice(scene, mask, edit, &plan, plans, &context);
    tally
        .excused
        .fetch_add(excused.fixed_end, Ordering::Relaxed);
    tally
        .excused_silent
        .fetch_add(excused.silent, Ordering::Relaxed);
    tally
        .excused_tail_after_gap
        .fetch_add(excused.tail_after_gap, Ordering::Relaxed);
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
        if check_mismatch(&naive, &expected.base, *every_value_placed, &context) {
            tally.mismatch_silent.fetch_add(1, Ordering::Relaxed);
        }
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
    scene: &Scene,
    tally: &Tally,
    context: &dyn Fn() -> String,
) {
    for delta in [expected.lo, 0, expected.hi] {
        assert_eq!(plan.step(delta).stop, None, "δ {delta}: {}", context());
    }
    // 基準の版が M0 と違うのに、値を書かない手で決めた音符が原因でないことがある。 選んだ音符の値を書くだけで、後ろの
    // 音符の動く量の限りが変わるときで、13・14 の指す音符がないので、列の先頭の理由がない向きには理由を出さない。
    let silent = [-1, 1].map(|direction| naive.is_silent(&expected.base, direction));
    assert!(
        !scene.every_value_placed || silent == [false, false],
        "値がすべて置けている曲で理由が出ない: {}",
        context()
    );
    if silent == [true, true] {
        tally.silent.fetch_add(1, Ordering::Relaxed);
    }
    for (edge, direction) in [(expected.lo, -1), (expected.hi, 1)] {
        if silent[side_of(direction)] {
            assert_eq!((expected.lo, expected.hi), (0, 0), "{}", context());
            let far = if direction > 0 { i64::MAX } else { i64::MIN };
            for desired in [direction, far] {
                assert_eq!(plan.step(desired).stop, None, "{}", context());
            }
            continue;
        }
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
        if let Some(head) = naive.column_head_reason(&at_edge, direction) {
            assert_eq!(stop, head, "({direction}): {}", context());
        } else {
            assert!(
                !matches!(row(stop), 11 | 12),
                "列の先頭は伸び縮みできる {stop:?} ({direction}): {}",
                context()
            );
            let holds = if same_base {
                let beyond = naive.song_at(edge + direction).spans();
                // 曲の終わりの 10 (手順 4 によるものも) は、13 より先。
                if naive.edit == TimingEdit::Move && direction < 0 {
                    assert!(
                        !matches!(stop, TimingStop::DisplacedNoteMove(_))
                            || naive.held_at_fixed_end(&at_edge, &beyond).is_empty(),
                        "曲の終わりより 13 が先: {}",
                        context()
                    );
                }
                cause_fact(naive, &scene.gaps, (&at_edge, &beyond), direction, stop)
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

/// 文に従うと行き止まるのを受け入れて除いた数。
#[derive(Debug, Default, PartialEq)]
struct Exceptions {
    /// 手順 4 による 10。
    fixed_end: u64,
    /// 理由の出ない配置。
    silent: u64,
    /// 途中で理由 6 を通る案内の先の 10。
    tail_after_gap: u64,
}

/// `song` の `mask` の音符の本体の操作を `check_advice` で調べる。
fn check_move_advice(song: &Song, mask: u32) -> Exceptions {
    let scene = Scene::new(song.clone());
    let ids: Vec<u64> = (0..song.notes.len() as u64)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| i + 1)
        .collect();
    let plan = scene.song.plan(&ids, TimingEdit::Move);
    let context = || format!("選択 {ids:?}");
    check_advice(
        &scene,
        mask,
        TimingEdit::Move,
        &plan,
        &mut HashMap::new(),
        &context,
    )
}

/// P9・J6: 「一緒に選ぶと動かせます」の行 (1〜6・8・13) では、文の指す音符を選択に足すことを繰り返して確かめる。
/// 文の指す音符が 1 つもないことはない。
///
/// 本体の操作では、止まった向きの範囲が広がる。 選んだまとまりが複数あると文は複数の音符を指せるので、1 つずつ
/// 足して、どれかの足し方で広がればよい。 どの足し方でも広がらないのは、どの音符を足しても広がらない場合だけである。
/// ただし、値の位置に置けずにいる手で決めた音符がある曲では、次の配置は行き止まってよい。 返すのは、そうして
/// 除いた数。
///
/// - 前へ動かして、文に従った先の理由が手順 4 による 10 になる
/// - 文に従った先が、理由の出ない配置 (`Naive::is_silent`) になる
/// - 曲の終わりとの間が 0 フレームで、後ろへ動かして、始まりか文に従う途中の理由が 6 になり、文に従った先の理由が
///   10 になる
///
/// 値がすべて置けている曲では、どれも受け入れない。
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
) -> Exceptions {
    let count = scene.song.notes.len();
    let ends_at_the_song_end = scene
        .song
        .notes
        .last()
        .is_some_and(|note| note.src.end.0 == scene.song.source_len);
    let mut excused = Exceptions::default();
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
        // 前へ動かすとき、文に従った先が手順 4 による 10 になった。
        let mut reached_fixed_end = false;
        // 文に従った先が、理由の出ない配置になった。
        let mut reached_silent = false;
        // 後ろへ動かすとき、始まりか文に従う途中の理由が 6 になった。
        let mut reached_gap = false;
        // 後ろへ動かすとき、文に従った先の理由が 10 になった。
        let mut reached_tail = false;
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
            if edit == TimingEdit::Move
                && direction < 0
                && stop_of(&current) == Some(TimingStop::TailGap)
            {
                let selected: Vec<bool> = (0..count).map(|i| chosen & (1 << i) != 0).collect();
                let naive = Naive {
                    song: &scene.song,
                    limits: &scene.notes,
                    m0: &scene.m0,
                    selected: &selected,
                    edit,
                };
                let edge = -limit(&current);
                let at_edge = naive.song_at(edge).spans();
                let beyond = naive.song_at(edge - 1).spans();
                reached_fixed_end |= naive.is_held_only_by_the_fixed_end(&at_edge, &beyond);
            }
            if edit == TimingEdit::Move && stop_of(&current).is_none() {
                let selected: Vec<bool> = (0..count).map(|i| chosen & (1 << i) != 0).collect();
                let naive = Naive {
                    song: &scene.song,
                    limits: &scene.notes,
                    m0: &scene.m0,
                    selected: &selected,
                    edit,
                };
                reached_silent |= naive.is_silent(&naive.song_at(0).spans(), direction);
            }
            reached_gap |= direction > 0 && stop_of(&current) == Some(TimingStop::GapToNextMove);
            reached_tail |= direction > 0 && stop_of(&current) == Some(TimingStop::TailGap);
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
            for notes in named {
                let more = notes.iter().fold(chosen, |more, &i| more | (1 << i));
                assert!(
                    more != chosen,
                    "文の指す音符がない {advice:?}: {}",
                    context()
                );
                if visited.insert(more) {
                    open.push((more, plan_for(more)));
                }
            }
        }
        if !widened && edit == TimingEdit::Move {
            // 行き止まり。 どう足しても広がらないのでなければ、受け入れる配置に限る。
            let widening = (0..(1u32 << count))
                .filter(|&more| more & mask == mask)
                .find(|&more| limit(&plan_for(more)) > limit(plan));
            if widening.is_some() && !scene.every_value_placed {
                if reached_fixed_end {
                    excused.fixed_end += 1;
                    continue;
                }
                if reached_silent {
                    excused.silent += 1;
                    continue;
                }
                if ends_at_the_song_end && reached_gap && reached_tail {
                    excused.tail_after_gap += 1;
                    continue;
                }
            }
            assert!(
                widening.is_none(),
                "文に従うと行き止まる {first:?} ({direction})、広がる選択 {widening:?}: {}",
                context()
            );
        }
    }
    excused
}

/// 止まった原因 `stop` の文に従って、1 回で足す音符の候補。 `limit` は止まった向きの範囲の大きさ。
///
/// 「その音符まで」の文 (2・3・5) は鎖の先の音符まで、「その間の向こうの音符まで」の文 (6・8) は間の向こうの音符まで
/// の、途中の音符をすべて足す。 「後ろの音符も」の文 (1・4) は、選んだ音符のすぐ後ろの音符を足す。 右端の 1・4 では、
/// つながるか短い間を挟んで続く音符だけである (長い間の後ろの音符は別の列の先頭になるので、足すことは文に従うことで
/// はない)。 本体の 4 を絞らないのは、本体の照合が「どれかの足し方で範囲が広がればよい」もので、広く足しても誤って落ちない
/// ためである。
fn named_notes(
    scene: &Scene,
    selected: &[bool],
    edit: TimingEdit,
    stop: TimingStop,
    direction: i64,
    limit: i64,
) -> Vec<Vec<usize>> {
    let count = selected.len();
    let naive = Naive {
        song: &scene.song,
        limits: &scene.notes,
        m0: &scene.m0,
        selected,
        edit,
    };
    let base = naive.song_at(0).spans();
    // 鎖を調べる版 (範囲の端の版)。
    let at_edge = naive.song_at(direction * limit).spans();
    let unselected =
        |notes: std::ops::Range<usize>| -> Vec<usize> { notes.filter(|&i| !selected[i]).collect() };
    let options: Vec<Vec<usize>> = match row(stop) {
        1 | 4 => (0..count)
            .filter(|&i| {
                !selected[i]
                    && i > 0
                    && selected[i - 1]
                    && (edit == TimingEdit::Move || naive.continues(i))
            })
            .map(|i| vec![i])
            .collect(),
        // 3 は鎖の先の続いている手で決めた音符まで、6 は間の向こうの音符まで。
        3 | 6 => naive
            .unit_ends()
            .into_iter()
            .filter_map(|b| {
                let tip = naive.tip_after(&at_edge, b, direction);
                let named = tip < count
                    && if row(stop) == 3 {
                        naive.continues(tip) && naive.hand(tip)
                    } else {
                        !naive.continues(tip)
                    };
                named.then(|| unselected(b + 1..tip + 1))
            })
            .collect(),
        // 2・5 は鎖の先の続いている手で決めた音符まで、8 は間の向こうの音符まで。
        2 | 5 | 8 => naive
            .unit_starts()
            .into_iter()
            .filter_map(|a| {
                let head = naive.head_before(&at_edge, a, direction);
                let named = head > 0
                    && if row(stop) == 8 {
                        !naive.continues(head)
                    } else {
                        naive.continues(head) && naive.hand(head - 1)
                    };
                named.then(|| unselected(head - 1..a))
            })
            .collect(),
        _ => {
            // 13: 動かした位置に置けていない、手で動かした音符。
            // 判定する版と、基準の版が M0 と同じときは範囲の端の版 (違うときは M0)。
            let (version, edge) = if base == scene.m0 {
                (naive.song_at(direction * (limit + 1)).spans(), at_edge)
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
                .map(|i| vec![i])
                .collect()
        }
    };
    options
        .into_iter()
        .filter(|notes| !notes.is_empty())
        .collect()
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

impl Naive<'_> {
    /// 音符 `i` が、前の音符と同じまとまりか。 本体では続けて選んだ音符、右端では列。
    fn joins(&self, i: usize) -> bool {
        i > 0
            && i < self.song.notes.len()
            && self.selected[i]
            && self.selected[i - 1]
            && (self.edit == TimingEdit::Move || self.continues(i))
    }

    /// 選んだ音符のまとまりの最後の音符。
    fn unit_ends(&self) -> Vec<usize> {
        (0..self.song.notes.len())
            .filter(|&i| self.selected[i] && !self.joins(i + 1))
            .collect()
    }

    /// まとまりの最初の音符。
    fn unit_starts(&self) -> Vec<usize> {
        (0..self.song.notes.len())
            .filter(|&i| self.selected[i] && !self.joins(i))
            .collect()
    }

    /// 本体を前へ動かすとき、1 フレーム先の版で δ のとおりに動けず、後ろが 0 フレームの曲の終わりまで、手で決めて
    /// おらず値も書かない伸ばせない音符だけ (0 個を含む) のまとまりの、最後の音符。
    fn held_at_fixed_end(&self, at_edge: &Spans, beyond: &Spans) -> Vec<usize> {
        let count = self.song.notes.len();
        if self.song.notes[count - 1].src.end.0 != self.song.source_len {
            return Vec::new();
        }
        self.unit_ends()
            .into_iter()
            .filter(|&b| {
                let mut a = b;
                while self.joins(a) {
                    a -= 1;
                }
                let only_rigid_autos_follow = (b + 1..count).all(|i| {
                    self.continues(i)
                        && !self.selected[i]
                        && !self.hand(i)
                        && !self.limits[i].stretchable
                });
                only_rigid_autos_follow && (a..=b).any(|i| beyond[i].0 != at_edge[i].0 - 1)
            })
            .collect()
    }

    /// 本体を前へ動かすとき、選んだ音符 `b` の長さが M0 と書く長さの長い方に届いていて、もう後ろへ伸びられない
    /// (伸ばせない音符を含む)。
    fn is_fully_grown(&self, at_edge: &Spans, b: usize) -> bool {
        let written = self.song.notes[b]
            .timing
            .manual
            .map_or(self.m0[b].1, |manual| manual.len.0);
        !self.limits[b].stretchable || at_edge[b].1 >= self.m0[b].1.max(written)
    }

    /// 前へ動かして止まった理由の 10 が、通常の 10 ではなく、手順 4 による 10 の条件に当たる。
    fn is_held_only_by_the_fixed_end(&self, at_edge: &Spans, beyond: &Spans) -> bool {
        let held = self.held_at_fixed_end(at_edge, beyond);
        !held.is_empty() && !held.iter().any(|&b| self.is_fully_grown(at_edge, b))
    }

    /// 基準の版 `base` が M0 と違うのに、値を書かない手で決めた音符にも、`direction` の向きの列の先頭にも原因がない。
    /// 範囲は 0 だけで、その向きには理由が出ない。
    fn is_silent(&self, base: &Spans, direction: i64) -> bool {
        base != self.m0
            && self.column_head_reason(self.m0, direction).is_none()
            && displaced_and_moved(self, base).is_empty()
    }

    /// 鎖に入る音符か。 選んでおらず、手で決めておらず、伸ばせないか、押されて (`pressed`) 最短になっているもの。
    /// `spans` は範囲の端の版。
    fn in_chain(&self, spans: &Spans, i: usize, pressed: bool) -> bool {
        !self.selected[i]
            && !self.hand(i)
            && (!self.limits[i].stretchable || (pressed && spans[i].1 == self.limits[i].min_len))
    }

    /// まとまりの最後の音符 `b` の後ろの鎖の先の番号。 曲の終わりなら音符の数。 後ろの側は、後ろへ動かすときに
    /// 押される。
    fn tip_after(&self, spans: &Spans, b: usize, direction: i64) -> usize {
        let mut tip = b + 1;
        while tip < self.song.notes.len()
            && self.continues(tip)
            && self.in_chain(spans, tip, direction > 0)
        {
            tip += 1;
        }
        tip
    }

    /// まとまりの最初の音符 `a` の前の鎖の、最初の番号。 鎖がなければ `a`。 鎖の先は、その前の間か音符。
    fn head_before(&self, spans: &Spans, a: usize, direction: i64) -> usize {
        let mut head = a;
        while head > 0 && self.continues(head) && self.in_chain(spans, head - 1, direction < 0) {
            head -= 1;
        }
        head
    }
}

/// 基準の版が M0 と同じときの原因の事実。 `at_edge` は範囲の端の版、`beyond` はその 1 フレーム先の版。
fn cause_fact(
    naive: &Naive,
    gaps: &[GapLimits],
    (at_edge, beyond): (&Spans, &Spans),
    direction: i64,
    stop: TimingStop,
) -> bool {
    let notes = naive.limits;
    let count = naive.song.notes.len();
    let source_len = naive.song.source_len as i64;
    let end = |i: usize| at_edge[i].0 + at_edge[i].1 as i64;
    let at_min = |i: usize| at_edge[i].1 == notes[i].min_len;
    let rigid = |i: usize| !notes[i].stretchable;
    let moving = naive.edit == TimingEdit::Move;
    let (earlier, later) = (direction < 0, direction > 0);
    let grown = |b: usize| !(moving && earlier) || naive.is_fully_grown(at_edge, b);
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
                    // 手で決めた最後の音符は、もとの長さ (P1) と値の長さの短い方まで縮む。
                    let shortest = naive.song.home[i].1.min(manual.len.0).max(notes[i].min_len);
                    i + 1 == count
                        && end(i) >= naive.song.source_len as i64 - floor(count)
                        && (rigid(i) || at_edge[i].1 <= shortest)
                };
                !pinned
                    && (value - at_edge[i].0).signum() == direction
                    && range.contains(&beyond[i].0)
            })
    };
    // 付いて来られる `neighbor` を原因にするのは、選んだ音符 `b` のまとまりの反対側の鎖の先に、はっきりした妨げ
    // (付いて来られず、最短の長さの、手で決めた音符) がないときだけ。
    let fair = |b: usize, neighbor: usize| {
        if !may_follow(neighbor) {
            return true;
        }
        if neighbor > b {
            let first = naive.unit_starts().into_iter().rfind(|&a| a <= b);
            let head = naive.head_before(at_edge, first.expect("まとまりの最初の音符"), direction);
            !(earlier
                && head > 0
                && naive.continues(head)
                && !naive.selected[head - 1]
                && naive.hand(head - 1)
                && !may_follow(head - 1)
                && at_min(head - 1))
        } else {
            let last = naive.unit_ends().into_iter().find(|&e| e >= b);
            let last = last.expect("まとまりの最後の音符");
            let tip = naive.tip_after(at_edge, last, direction);
            // 後ろの手で決めた音符は、まとまりの最後がもう縮まないときだけ妨げる。
            !(later
                && tip < count
                && naive.continues(tip)
                && !naive.selected[tip]
                && naive.hand(tip)
                && !may_follow(tip)
                && at_min(tip)
                && (at_min(last) || rigid(last)))
        }
    };
    // まとまりの最後の音符 `b` と、その後ろの鎖の先 `tip` で `test` が成り立つ。
    let after = |test: &dyn Fn(usize, usize) -> bool| {
        naive
            .unit_ends()
            .into_iter()
            .any(|b| test(b, naive.tip_after(at_edge, b, direction)))
    };
    // まとまりの最初の音符 `a` と、その前の鎖の最初の番号 `head` で `test` が成り立つ。
    let before = |test: &dyn Fn(usize, usize) -> bool| {
        naive
            .unit_starts()
            .into_iter()
            .any(|a| test(a, naive.head_before(at_edge, a, direction)))
    };
    // 後ろの鎖の先が、続いている、選んでいない、手で決めた音符。
    let hand_tip =
        |tip: usize| tip < count && naive.continues(tip) && !naive.selected[tip] && naive.hand(tip);
    // 前の鎖の先が、続いている、選んでいない、手で決めた音符。
    let hand_tip_before = |head: usize| {
        head > 0 && naive.continues(head) && !naive.selected[head - 1] && naive.hand(head - 1)
    };
    match stop {
        // 鎖の先が選んだ次の列の先頭で、鎖に伸ばせない音符がある (右端)。
        TimingStop::NextNotStretchable => {
            !moving
                && after(&|b, tip| {
                    tip < count
                        && naive.continues(tip)
                        && naive.selected[tip]
                        && (b + 1..tip).any(rigid)
                })
        }
        TimingStop::PreviousNotStretchable => {
            moving
                && before(&|a, head| hand_tip_before(head) && rigid(head - 1) && fair(a, head - 1))
        }
        TimingStop::NextFixedByHand => after(&|b, tip| {
            if !hand_tip(tip) || !fair(b, tip) {
                return false;
            }
            if !moving {
                return tip > b + 1;
            }
            // その位置で止まった: 1 フレーム先で動かないか、M0 と値の間から出る。
            naive.song.notes[tip].timing.manual.is_some_and(|manual| {
                let value = manual.start.0;
                let span = naive.m0[tip].0.min(value)..=naive.m0[tip].0.max(value);
                beyond[tip].0 == at_edge[tip].0 || !span.contains(&beyond[tip].0)
            })
        }),
        TimingStop::NextAtMinimum => after(&|b, tip| {
            if moving {
                later && hand_tip(tip) && at_min(tip) && fair(b, tip)
            } else if tip == b + 1 {
                hand_tip(tip) && ((later && at_min(tip)) || rigid(tip))
            } else {
                tip < count
                    && naive.continues(tip)
                    && naive.selected[tip]
                    && (b + 1..tip).all(at_min)
            }
        }),
        TimingStop::PreviousAtMinimum => {
            moving
                && earlier
                && before(&|a, head| hand_tip_before(head) && at_min(head - 1) && fair(a, head - 1))
        }
        TimingStop::GapToNextMove => {
            moving
                && later
                && after(&|b, tip| {
                    tip < count
                        && !naive.continues(tip)
                        && at_edge[tip].0 - end(tip - 1) == gaps[tip].limit_len as i64
                        && (tip > b + 1
                            || at_min(b)
                            || rigid(b)
                            || naive.column(tip).any(|j| beyond[j].0 != naive.m0[j].0))
                        && fair(b, tip)
                })
        }
        TimingStop::GapToNextRightEdge => {
            !moving
                && later
                && after(&|_, tip| {
                    tip < count
                        && !naive.continues(tip)
                        && at_edge[tip].0 - end(tip - 1) == gaps[tip].limit_len as i64
                })
        }
        TimingStop::GapToPrevious => {
            moving
                && earlier
                && before(&|a, head| {
                    head > 0
                        && !naive.continues(head)
                        && at_edge[head].0 - end(head - 1) == gaps[head].limit_len as i64
                        && (at_min(head - 1) || rigid(head - 1))
                        && fair(a, head - 1)
                })
        }
        TimingStop::HeadGap => {
            moving
                && before(&|_, head| {
                    head == 0
                        && (gaps[0].len == 0
                            || (earlier && at_edge[0].0 == gaps[0].limit_len as i64))
                })
        }
        TimingStop::TailGap => {
            after(&|b, tip| {
                tip == count
                    && ((gaps[count].len == 0 && grown(b))
                        || (later && source_len - end(count - 1) == gaps[count].limit_len as i64))
            }) || (moving && earlier && !naive.held_at_fixed_end(at_edge, beyond).is_empty())
        }
        // 11・12 は、先に `Naive::column_head_reason` で調べる。
        TimingStop::SelectedNotStretchable | TimingStop::SelectedAtMinimum => false,
        TimingStop::DisplacedNoteMove(_) | TimingStop::DisplacedNoteRightEdge(_) => {
            displaced_fact(naive, beyond, at_edge, stop)
        }
    }
}

/// 値の位置に置けずにいて、基準の版 `base` で開始が M0 から動く、値を書かない手で決めた音符。
fn displaced_and_moved(naive: &Naive, base: &Spans) -> Vec<usize> {
    let written: Vec<usize> = naive.written(0).iter().map(|entry| entry.0).collect();
    (0..naive.song.notes.len())
        .filter(|&i| {
            !written.contains(&i)
                && naive.song.notes[i].timing.manual.is_some_and(|manual| {
                    manual.start.0 != naive.m0[i].0 && base[i].0 != naive.m0[i].0
                })
        })
        .collect()
}

/// P2: 基準の版が M0 と違う配置には、値の位置に置けずにいて、基準の版で開始が動く、値を書かない手で決めた
/// 音符がある。 本体の操作では、それを選択に加えていくと、基準の版が M0 と同じになるか、`Naive::is_silent` の
/// 配置になる。 後者は、値がすべて置けている曲 (`every_value_placed`) では受け入れない。 後者なら true を返す。
fn check_mismatch(
    naive: &Naive,
    base: &Spans,
    every_value_placed: bool,
    context: &dyn Fn() -> String,
) -> bool {
    // 選んだ音符の値を書くだけで基準の版が変わるとき (`check_stops` で調べる) は、足す音符がない。
    if displaced_and_moved(naive, base).is_empty() {
        return false;
    }
    let mut selected = naive.selected.to_vec();
    let mut base = base.clone();
    while base != *naive.m0 {
        let current = Naive {
            selected: &selected,
            song: naive.song,
            limits: naive.limits,
            m0: naive.m0,
            edit: naive.edit,
        };
        let causes = displaced_and_moved(&current, &base);
        if !every_value_placed && current.is_silent(&base, -1) && current.is_silent(&base, 1) {
            return true;
        }
        assert!(!causes.is_empty(), "原因の音符がない: {}", context());
        if naive.edit != TimingEdit::Move {
            return false;
        }
        for i in causes {
            selected[i] = true;
        }
        base = Naive {
            selected: &selected,
            song: naive.song,
            limits: naive.limits,
            m0: naive.m0,
            edit: naive.edit,
        }
        .song_at(0)
        .spans();
    }
    false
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
                    // 縮むのは、直後の長い間が G になった後と、続く列の先に選んだ音符か手で決めた音符があるときだけ。
                    let end = start as u64 + len;
                    let next_start = if i + 1 < count {
                        spans[i + 1].0 as u64
                    } else {
                        song.source_len
                    };
                    let long_gap_used_up =
                        !limits[i + 1].keeps_len() && next_start - end == limits[i + 1].limit_len;
                    let held_behind =
                        (i + 1..naive.column(i).end).any(|j| naive.selected[j] || naive.hand(j));
                    assert!(
                        long_gap_used_up || held_behind,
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
        // 選んだ音符のすぐ隣でない音符は、鎖の音符と鎖の先で吸収する音符、長い間のすぐ向こうの音符 (終わりだけが
        // 縮む)、ほかの続く列の音符 (終わりだけ)、手で決めていない音符がもとの位置の方へ戻る動き、手で決めた音符の
        // 2 つの変化 (値の長さや位置の方へ戻る) と、その隣でなければ動かない。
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
            // 延ばした音符は、B が近づけばもとの長さの方へ、離れれば手の値の長さの方へ戻る。
            let returns = |j: usize| {
                song.notes[j].timing.manual.is_some_and(|manual| {
                    let home_len = song.home[j].1;
                    manual.len.0 > home_len
                        || naive.m0[j].1 > home_len
                        || naive.m0[j].1 != manual.len.0
                        || naive.m0[j].0 != manual.start.0
                })
            };
            let column = naive.column(i);
            // 選んだ音符か、値の方へ戻る手で決めた音符との間の音符が、どれも吸収できず、同じ長さのまま運んでいる。
            // もとの位置の方へ戻るときは、M0 で吸収できなかった音符を通して運ぶ。
            let carried = column
                .clone()
                .filter(|&s| naive.selected[s] || (s != i && returns(s)))
                .any(|s| {
                    (s.min(i) + 1..s.max(i)).all(|k| {
                        naive.selected[k]
                            || naive.in_chain(spans, k, true)
                            || naive.in_chain(naive.m0, k, true)
                    })
                });
            let other_column = !column.clone().any(|j| naive.selected[j])
                && (spans[i].0 == naive.m0[i].0 || column.into_iter().any(returns));
            let cut_at_gap = i + 1 == naive.column(i).end
                && spans[i].0 == naive.m0[i].0
                && spans[i].1 < naive.m0[i].1;
            // 押されていた手で決めていない音符は、場所が空くと、開始も終わりももとの位置の方へ戻る。
            let (home_start, home_len) = song.home[i];
            let moves_toward_home = !naive.hand(i) && {
                let distance = |spans: &Spans| {
                    let (start, len) = spans[i];
                    (
                        start.abs_diff(home_start),
                        (start + len as i64).abs_diff(home_start + home_len as i64),
                    )
                };
                let (now, before) = (distance(spans), distance(naive.m0));
                now.0 <= before.0 && now.1 <= before.1
            };
            let explained = moves_toward_home
                || carried
                || cut_at_gap
                || other_column
                || (i.saturating_sub(1)..=(i + 1).min(count - 1)).any(returns);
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
/// 決めた音符が続く場合。 1 回目で書かない手で決めた音符の開始が値の位置の方へ戻った場合と、別の列の長さが値の方へ
/// 戻って、その列の音符が戻れない場合は除く)。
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
    // 書かない手で決めた音符の開始が動くと、戻しても同じ値にならない。
    let others = || (0..count).filter(|&j| j != i && naive.hand(j));
    if others().any(|j| pushed_spans[j].0 != naive.m0[j].0) {
        return;
    }
    let back = pushed.plan(ids, TimingEdit::Move);
    let returned = back.step(-range.hi);
    if returned.delta != -range.hi {
        // 戻れないのは、選んだ音符のない続く列の手で決めた音符が値の長さの方へ戻った場合だけ。 戻す向きではその変化が
        // 値から遠ざかるので、除外に当たらない手で決めていない音符が、M0 の位置へ戻れない。
        let blocked = others().any(|j| {
            let len0 = naive.m0[j].1;
            let len_returned = naive.song.notes[j].timing.manual.is_some_and(|value| {
                pushed_spans[j].1.abs_diff(value.len.0) < len0.abs_diff(value.len.0)
            });
            let column = naive.column(j);
            len_returned
                && !column.contains(&i)
                && column.clone().any(|k| {
                    let behind_hand_note = k > column.start && naive.hand(k - 1);
                    !naive.hand(k)
                        && !(behind_hand_note && naive.limits[k].stretchable)
                        && pushed_spans[k].0 != naive.m0[k].0
                })
        });
        assert!(blocked, "戻せない: {}", context());
        tally.round_trips_blocked.fetch_add(1, Ordering::Relaxed);
        return;
    }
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
         戻れずに除いた往復 {}、手順 4 の 10 で除いた行き止まり {}、\
         理由の出ない配置で除いた行き止まり {}、理由 6 の先の 10 で除いた行き止まり {}、原因の音符を足して理由の出ない配置 {}、原因 (優先 1〜14) {:?}、跳びで止まった {}、\
         理由なし {}、{threads} スレッド、{:?}",
        tally.cases.load(Ordering::Relaxed),
        tally.movable.load(Ordering::Relaxed),
        tally.mismatched.load(Ordering::Relaxed),
        tally.resolved.load(Ordering::Relaxed),
        tally.round_trips.load(Ordering::Relaxed),
        tally.round_trips_blocked.load(Ordering::Relaxed),
        tally.excused.load(Ordering::Relaxed),
        tally.excused_silent.load(Ordering::Relaxed),
        tally.excused_tail_after_gap.load(Ordering::Relaxed),
        tally.mismatch_silent.load(Ordering::Relaxed),
        tally.stop_counts(),
        tally.jumped.load(Ordering::Relaxed),
        tally.silent.load(Ordering::Relaxed),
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

/// `index` 番目の乱数の曲と選び方。 音符は 2〜8 個、間は 0〜25 (半分は短い間の前後の 0〜3)、長さは 1〜90
/// (3 分の 1 は 50 ms = 10 フレーム以下の短い音符)。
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
        let len = match rng.below(3) {
            0 => 1 + rng.below(10),
            _ => 1 + rng.below(90),
        };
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

/// `random_case` の曲の半分の音符に、自動の値 (開始のずれ ±60、長さ 1〜90) を足した曲と選び方。
fn quantized_random_case(index: usize) -> (Song, Vec<u32>) {
    let (song, masks) = random_case(index);
    let mut rng = Rng((index as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));
    let values: Vec<(u64, (i64, u64))> = song
        .notes
        .iter()
        .filter_map(|note| {
            let value = (rng.below(2) == 0).then(|| {
                let start = note.src.start.0 as i64 + rng.below(121) as i64 - 60;
                (start, 1 + rng.below(90))
            });
            value.map(|value| (note.id.0, value))
        })
        .collect();
    (song.with_quantizes(&values), masks)
}

/// 値がすべて置けている曲の数。
const PLACED_RANDOM_SONGS: usize = 3_000;

/// `random_case` の曲の手で決めた値を、置ける開始と長さ (M0) に書き直した曲と選び方。 偶数番目は、曲の終わりとの
/// 間も 0 フレームにする。
fn placed_random_case(index: usize) -> (Song, Vec<u32>) {
    let (song, masks) = random_case(index);
    let last_end = song.notes.last().expect("音符").src.end.0;
    let source_len = if index.is_multiple_of(2) {
        last_end
    } else {
        song.source_len
    };
    let mut specs: Vec<Spec> = song
        .notes
        .iter()
        .map(|note| {
            let value = note.timing.manual.map(|value| (value.start.0, value.len.0));
            (note.src.start.0, note.src.end.0, value)
        })
        .collect();
    // 書き直すと M0 が変わることがあるので、変わらなくなるまで繰り返す。
    for _ in 0..8 {
        let song = Song::new(SMALL_RATE, source_len, &specs);
        let mut rewritten = false;
        for (spec, span) in specs.iter_mut().zip(song.spans()) {
            if spec.2.is_some_and(|value| value != span) {
                spec.2 = Some(span);
                rewritten = true;
            }
        }
        if !rewritten {
            return (song, masks);
        }
    }
    panic!("値の書き直しが終わらない: {index}");
}

#[test]
fn p9_songs_with_every_value_placed_need_no_exception() {
    let tally = check_scenes(
        "値がすべて置けている乱数",
        PLACED_RANDOM_SONGS,
        placed_random_case,
    );
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
    let exceptions = [
        &tally.excused,
        &tally.excused_silent,
        &tally.excused_tail_after_gap,
        &tally.mismatch_silent,
        &tally.silent,
    ]
    .map(|count| count.load(Ordering::Relaxed));
    assert_eq!(exceptions, [0; 5]);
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
fn p4_ranges_match_the_naive_search_around_runs_of_short_notes() {
    let tally = check_family(&FAMILIES[4]);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
}

#[test]
fn p4_ranges_match_the_naive_search_for_random_songs() {
    let tally = check_scenes("乱数", RANDOM_SONGS, random_case);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
    assert!(tally.jumped.load(Ordering::Relaxed) > 0);
    assert!(tally.mismatched.load(Ordering::Relaxed) > 0);
    assert!(tally.round_trips.load(Ordering::Relaxed) > 0);
}

// ---- 自動の値 (f137 の N6) ----

/// A [1000, 1300) と B [1300, 1600) がつながる曲で、B だけが自動の値 (開始 +50) を持つ。 P1 は A (1000, 350)、B (1350, 300)。
fn glued_with_a_quantize() -> Song {
    song(&[(1000, 1300, None), (1300, 1600, None)]).with_quantizes(&[(2, (1350, 300))])
}

#[test]
fn n6_the_plan_starts_from_the_quantized_position() {
    let song = glued_with_a_quantize();
    assert_eq!(song.spans(), vec![(1000, 350), (1350, 300)]);
    // 自動の値を持たない A を動かす。 B は P1 の終わり (1650) を保って伸び縮みし、最短 (100) になった後は
    // 曲の終わりとの間が G (10) になる所まで押される。 前へは曲の頭との間が限界 (5) になる所まで。
    let plan = song.plan(&[1], TimingEdit::Move);
    assert_eq!(plan.range(), -995..=1540);
    let step = plan.step(50);
    assert_eq!(timings(&step.command), vec![(1, (1050, 350))]);
    assert_eq!(song.applied(&step).spans(), vec![(1050, 350), (1400, 250)]);
}

#[test]
fn n6_the_neighbor_returns_to_p1_when_moved_back() {
    let song = glued_with_a_quantize();
    let moved = song.applied(&song.plan(&[1], TimingEdit::Move).step(200));
    assert_eq!(moved.spans(), vec![(1200, 350), (1550, 100)]);
    let back = moved.plan(&[1], TimingEdit::Move).step(-200);
    assert_eq!(moved.applied(&back).spans(), vec![(1000, 350), (1350, 300)]);
}

#[test]
fn n6_the_floor_before_the_song_end_is_the_longer_p1_len() {
    // 解析した長さは 300、P1 の長さは 400。 曲の終わりとの間が G になる所 (+90) で、長さは 400 のまま縮まない。
    let song = song(&[(2500, 2800, None)]).with_quantizes(&[(1, (2500, 400))]);
    assert_eq!(song.spans(), vec![(2500, 400)]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped((-2495, 90), TimingStop::HeadGap, TimingStop::TailGap)
    );
}

#[test]
fn n6_the_floor_before_the_song_end_is_the_shorter_p1_len() {
    // 解析した長さは 300、P1 の長さは 200。 曲の終わりとの間が G になる所 (+290) まで、長さ 200 のまま進む。
    let song = song(&[(2500, 2800, None)]).with_quantizes(&[(1, (2500, 200))]);
    assert_eq!(song.spans(), vec![(2500, 200)]);
    assert_eq!(
        song.stops(&[1], TimingEdit::Move),
        stopped((-2495, 290), TimingStop::HeadGap, TimingStop::TailGap)
    );
}

/// N6: 自動の値のある曲でも、範囲と書く値が素朴な計算と一致し、理由の事実が成り立つ。
#[test]
fn n6_ranges_match_the_naive_search_for_random_songs_with_quantizes() {
    let tally = check_scenes("自動の値のある乱数", RANDOM_SONGS, quantized_random_case);
    assert!(tally.movable.load(Ordering::Relaxed) > 0);
    assert!(tally.mismatched.load(Ordering::Relaxed) > 0);
    assert!(tally.round_trips.load(Ordering::Relaxed) > 0);
}
