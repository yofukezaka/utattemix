//! 分割の計画のテスト (f120 の M1〜M4・M8・M9)。
//!
//! 期待値は literal か、テスト側で分けた版 (`Song::split`) を `resolve_time_map` で直接解いて作る。
//! `split_merge_plan.rs` と `note_edit.rs` の関数は使わない。

use std::sync::Arc;

use vox_model::{FrameClass, TimeMap, TimeMapInput, TimeMapParams, resolve_time_map};

use crate::render_playback_tests::{Rig, note, phrases_with};
use crate::split_merge_plan::plan_split;
use crate::test_support::TempDir;
use crate::timing_plan::TimingEdit;
use crate::{
    AnalysisFrames, AnalysisHash, Cents, Command, FrameCount, Note, NoteId, OutputSpan, Phrase,
    Session, SourceFrame, TrackFrame, TrackId, TrackRole, VocalAnalysis,
};

const T1: TrackId = TrackId(1);
/// 曲のレート (1 フレーム = 1 ms。 出だし 50、最短 100、短い間の上限 10)。
const RATE: u32 = 1000;
/// 分けてできる後ろの音符の識別子。
const NEW: u64 = 100;

/// 音符の (元の開始, 元の終わり, `manual` の (開始, 長さ))。
type Spec = (u64, u64, Option<(i64, u64)>);
/// (開始, 長さ)。
type Span = (i64, u64);
/// 分割できるなら `Some`。 中身は前後の 2 つに書く値 (書かなければ `None`)。
type Outcome = Option<Option<[Span; 2]>>;

fn output_span((start, len): Span) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

fn spans_of(map: &TimeMap) -> Vec<Span> {
    map.notes()
        .iter()
        .map(|note| (note.span.start.0, note.span.len.0))
        .collect()
}

/// 音符の中が有声、間が無音の曲。 音符の識別子は、順に 1 から。
#[derive(Clone)]
struct Song {
    source_len: u64,
    notes: Vec<Note>,
    frames: Arc<AnalysisFrames>,
}

impl Song {
    fn new(source_len: u64, specs: &[Spec]) -> Song {
        let len = usize::try_from(source_len).expect("曲の長さ");
        let mut class = vec![FrameClass::Silence; len];
        for &(start, end, _) in specs {
            class[start as usize..end as usize].fill(FrameClass::Voiced);
        }
        let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
        let frames = AnalysisFrames::new(
            RATE,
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
            .map(|(index, &(start, end, manual))| {
                let mut note = note(index as u64 + 1, start, end);
                note.timing.manual = manual.map(output_span);
                note
            })
            .collect();
        Song {
            source_len,
            notes,
            frames: Arc::new(frames),
        }
    }

    fn analysis(&self) -> VocalAnalysis {
        let phrase = Phrase::new(self.notes.clone()).expect("順に並んだ音符");
        VocalAnalysis {
            frames: AnalysisHash([0; 32]),
            phrases: vec![Arc::new(phrase)],
            next_note_id: NoteId(NEW),
        }
    }

    fn with_input<T>(&self, read: impl FnOnce(&TimeMapInput) -> T) -> T {
        let analysis = self.analysis();
        let params = TimeMapParams::default();
        read(&TimeMapInput {
            phrases: &analysis.phrases,
            frames: Some(&self.frames),
            source_len: FrameCount(self.source_len),
            sample_rate: RATE,
            params: &params,
        })
    }

    fn time_map(&self) -> TimeMap {
        self.with_input(resolve_time_map)
    }

    fn spans(&self) -> Vec<Span> {
        spans_of(&self.time_map())
    }

    fn index(&self, id: u64) -> usize {
        let index = self.notes.iter().position(|note| note.id.0 == id);
        index.expect("知っている音符")
    }

    /// テスト側の分割。 音符 `id` を `at` で分け、前後の `manual` を `values` にした曲。
    fn split(&self, id: u64, at: u64, values: Option<[Span; 2]>) -> Song {
        let index = self.index(id);
        let original = &self.notes[index];
        let (start, end) = (original.src.start.0, original.src.end.0);
        let piece = |id: u64, start: u64, end: u64, value: Option<Span>| {
            let mut piece = note(id, start, end);
            piece.timing.manual = value.map(output_span);
            piece
        };
        let front = piece(id, start, at, values.map(|[front, _]| front));
        let back = piece(NEW, at, end, values.map(|[_, back]| back));
        let mut song = self.clone();
        song.notes.splice(index..=index, [front, back]);
        song
    }

    /// 音符 `id` を `at` で分ける計画。 `m0` はこの曲の時間マップ。
    #[track_caller]
    fn plan_from(&self, m0: &TimeMap, id: u64, at: u64) -> Outcome {
        let analysis = self.analysis();
        let command = self.with_input(|input| {
            plan_split(
                T1,
                &analysis,
                Some((input, m0)),
                NoteId(id),
                SourceFrame(at),
            )
        })?;
        match command {
            Command::SplitNote {
                track,
                note,
                at: planned,
                timings,
            } => {
                assert_eq!((track, note, planned), (T1, NoteId(id), SourceFrame(at)));
                Some(timings.map(|spans| spans.map(|span| (span.start.0, span.len.0))))
            }
            other => panic!("違うコマンド: {other:?}"),
        }
    }

    #[track_caller]
    fn plan(&self, id: u64, at: u64) -> Outcome {
        self.plan_from(&self.time_map(), id, at)
    }

    /// 音符 `id` を分割できる位置の、続きの (最初, 最後) の列。
    fn splittable(&self, id: u64) -> Vec<(u64, u64)> {
        let m0 = self.time_map();
        let src = self.notes[self.index(id)].src;
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        for at in src.start.0..=src.end.0 {
            if self.plan_from(&m0, id, at).is_none() {
                continue;
            }
            match ranges.last_mut() {
                Some((_, last)) if *last + 1 == at => *last = at,
                _ => ranges.push((at, at)),
            }
        }
        ranges
    }
}

/// design doc の規則 1〜4 を分割に当て、テスト側で分けた版を直接解いて調べる。
fn direct(song: &Song, m0: &TimeMap, id: u64, at: u64) -> Outcome {
    let index = song.index(id);
    let src = song.notes[index].src;
    if at <= src.start.0 || src.end.0 <= at {
        return None;
    }
    if song.notes.iter().all(|note| note.timing.manual.is_none()) {
        return Some(None);
    }
    let mut expected = spans_of(m0);
    let (start, len) = expected[index];
    let end = start + len as i64;
    let boundary = m0.output_at(at as f64).round() as i64;
    if boundary <= start || end <= boundary {
        return None;
    }
    let ends = [
        (start, (boundary - start) as u64),
        (boundary, (end - boundary) as u64),
    ];
    expected.splice(index..=index, ends);
    let original = &song.notes[index];
    if original.timing.manual.is_none() && song.split(id, at, None).spans() == expected {
        return Some(None);
    }
    (song.split(id, at, Some(ends)).spans() == expected).then_some(Some(ends))
}

/// 間が 100 の A・B・C の B に `manual` を持たせた曲。
fn with_b(manual: Span) -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, None),
            (1400, 1700, Some(manual)),
            (1800, 2100, None),
        ],
    )
}

/// `with_b` の B を `at` で分け、書く値と、適用した版のすべての音符の端を確かめる。
#[track_caller]
fn assert_split_of_b(song: &Song, at: u64, values: [Span; 2]) {
    assert_eq!(song.plan(2, at), Some(Some(values)), "位置 {at}");
    assert_eq!(
        song.split(2, at, Some(values)).spans(),
        vec![(1000, 300), values[0], values[1], (1800, 300)],
        "位置 {at}"
    );
}

// ---- M1 ----

#[test]
fn m1_split_a_moved_note_keeps_every_end() {
    let song = with_b((1450, 300));
    assert_eq!(song.splittable(2), vec![(1401, 1699)]);
    assert_split_of_b(&song, 1401, [(1450, 1), (1451, 299)]);
    assert_split_of_b(&song, 1699, [(1450, 299), (1749, 1)]);
}

#[test]
fn m1_split_a_lengthened_note_keeps_every_end() {
    // 母音の伸ばし部分 250 が 330 になる。 後ろの端が 50 以下 (伸ばせない) の 1650 以降は、伸びた分を持てない。
    // 1699 は、伸びても丸めると 1 フレームのまま。
    let song = with_b((1400, 380));
    assert_eq!(song.splittable(2), vec![(1401, 1649), (1699, 1699)]);
    assert_split_of_b(&song, 1401, [(1400, 1), (1401, 379)]);
    assert_split_of_b(&song, 1649, [(1400, 313), (1713, 67)]);
    assert_split_of_b(&song, 1699, [(1400, 379), (1779, 1)]);
}

#[test]
fn m1_split_a_shortened_note_keeps_every_end() {
    // 母音の伸ばし部分 250 が 200 になる。 1453〜1511 は前が、1576〜1697 は後ろが、縮んだ長さを持てない。
    // 1698 と 1699 の後ろ (2 と 1 フレーム) は、縮めて丸めても長さが変わらない。
    let song = with_b((1400, 250));
    assert_eq!(
        song.splittable(2),
        vec![(1401, 1452), (1512, 1575), (1698, 1699)]
    );
    assert_split_of_b(&song, 1401, [(1400, 1), (1401, 249)]);
    assert_split_of_b(&song, 1452, [(1400, 52), (1452, 198)]);
    assert_split_of_b(&song, 1512, [(1400, 100), (1500, 150)]);
    assert_split_of_b(&song, 1575, [(1400, 150), (1550, 100)]);
    assert_split_of_b(&song, 1699, [(1400, 249), (1649, 1)]);
}

// ---- M2 ----

/// 総当たりの、手で組んだ曲。
fn fixed_songs() -> Vec<Song> {
    let song = |len: u64, specs: &[Spec]| Song::new(len, specs);
    let mut songs = vec![
        // 長さが最短ちょうどと、その 1 つ外
        song(600, &[(100, 200, Some((120, 100))), (300, 401, None)]),
        song(600, &[(100, 200, None), (300, 401, Some((310, 101)))]),
        song(800, &[(100, 301, Some((130, 201))), (400, 600, None)]),
        // 隣を 1 フレーム伸び縮みさせる
        song(900, &[(100, 400, Some((100, 301))), (400, 700, None)]),
        song(900, &[(100, 400, Some((100, 299))), (400, 700, None)]),
        // 値の位置に置けずにいる手の音符が、手で決めていない音符を 1 つ挟んで続く
        song(
            1400,
            &[
                (100, 400, Some((250, 300))),
                (400, 700, None),
                (700, 1000, Some((600, 300))),
            ],
        ),
        // 値の位置に置けずにいる手の音符が、直接続く
        song(
            1000,
            &[(100, 400, Some((100, 300))), (400, 700, Some((150, 300)))],
        ),
        // 前の手の音符が値の位置に置けずにいる
        song(
            1200,
            &[
                (100, 400, Some((400, 300))),
                (400, 700, None),
                (700, 1000, None),
            ],
        ),
    ];
    // 間 0・短い間・長い間
    for gap in [0, 10, 11, 100] {
        let b = 400 + gap;
        for value in [(100, 350), (130, 300), (100, 220)] {
            songs.push(song(1100, &[(100, 400, Some(value)), (b, b + 300, None)]));
            songs.push(song(
                1100,
                &[
                    (100, 400, None),
                    (b, b + 300, Some((value.0 + 300, value.1))),
                ],
            ));
        }
    }
    songs
}

/// 固定の種の乱数 (xorshift)。
struct Random(u64);

impl Random {
    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        values[(self.0 % values.len() as u64) as usize]
    }
}

fn random_song(random: &mut Random) -> Song {
    let count = random.pick(&[2, 3, 4]);
    let mut cursor: u64 = random.pick(&[0, 5, 80]);
    let mut specs: Vec<Spec> = Vec::new();
    for _ in 0..count {
        let len: u64 = random.pick(&[40, 60, 100, 101, 130, 200]);
        let manual = random.pick(&[false, true]).then(|| {
            let start = cursor as i64 + random.pick(&[-80, -20, -1, 0, 1, 20, 80]);
            let value = random.pick(&[len - 30, len - 1, len, len + 1, len + 50, 100]);
            (start, value)
        });
        specs.push((cursor, cursor + len, manual));
        cursor += len + random.pick(&[0, 0, 10, 11, 60]);
    }
    Song::new(cursor, &specs)
}

#[test]
fn m2_every_boundary_matches_the_direct_check() {
    let mut random = Random(0x0123_4567_89AB_CDEF);
    let mut songs = fixed_songs();
    songs.extend((0..60).map(|_| random_song(&mut random)));
    // (分割できない, 値を書かない, 値を書く) の数
    let mut counts = (0, 0, 0);
    for (number, song) in songs.iter().enumerate() {
        let m0 = song.time_map();
        for note in &song.notes {
            // 両端 (分けられない) も含める
            for at in note.src.start.0..=note.src.end.0 {
                let expected = direct(song, &m0, note.id.0, at);
                assert_eq!(
                    song.plan_from(&m0, note.id.0, at),
                    expected,
                    "曲 {number}、音符 {}、位置 {at}",
                    note.id.0
                );
                match expected {
                    None => counts.0 += 1,
                    Some(None) => counts.1 += 1,
                    Some(Some(_)) => counts.2 += 1,
                }
            }
        }
    }
    assert!(
        counts.0 > 500 && counts.1 > 500 && counts.2 > 500,
        "総当たりが偏っている: {counts:?}"
    );
}

#[test]
fn m2_a_split_that_would_move_a_displaced_note_is_refused() {
    // 手で決めた C は、B が最短でも値の 600 に置けず 650 にいる。 B を分けると最短の合計が増えて C が動く。
    let song = Song::new(
        1400,
        &[
            (100, 400, Some((250, 300))),
            (400, 700, None),
            (700, 1000, Some((600, 300))),
        ],
    );
    assert_eq!(song.spans(), vec![(250, 300), (550, 100), (650, 300)]);
    assert_eq!(song.splittable(2), Vec::new());
    // 直接続く手の音符 B が値の 150 に置けず 200 にいるときは、A を分けられない。
    let song = Song::new(
        1000,
        &[(100, 400, Some((100, 300))), (400, 700, Some((150, 300)))],
    );
    assert_eq!(song.spans(), vec![(100, 100), (200, 300)]);
    assert_eq!(song.splittable(1), Vec::new());
    // 曲の終わりに張り付いた B は 211 にいる (値は 191)。 A を 100 で分けると、分けた 2 つの端は合うが、B だけが
    // 210 へ動く。
    let song = Song::new(411, &[(0, 200, None), (211, 411, Some((191, 201)))]);
    assert_eq!(song.spans(), vec![(0, 200), (211, 200)]);
    assert_eq!(
        song.split(1, 100, None).spans(),
        vec![(0, 100), (100, 100), (210, 201)]
    );
    assert_eq!(song.plan(1, 100), None);
}

#[test]
fn m2_a_boundary_that_rounds_onto_an_edge_is_refused() {
    // 手で決めた音符を 1000 から 100 に縮める。 位置 1999 は 1099.95 に写り、丸めると終わりと同じになる。
    let song = Song::new(3000, &[(1000, 2000, Some((1000, 100)))]);
    assert_eq!(song.spans(), vec![(1000, 100)]);
    assert_eq!(song.time_map().output_at(1999.0).round(), 1100.0);
    assert_eq!(song.plan(1, 1999), None);
    // 隣に押されて縮んだ、手で決めていない音符でも同じ。
    let song = Song::new(
        1800,
        &[
            (100, 400, Some((100, 1200))),
            (400, 1400, None),
            (1400, 1700, None),
        ],
    );
    assert_eq!(song.spans(), vec![(100, 1200), (1300, 100), (1400, 300)]);
    assert_eq!(song.time_map().output_at(1399.0).round(), 1400.0);
    assert_eq!(song.plan(2, 1399), None);
}

// ---- M3 ----

#[test]
fn m3_split_a_note_stretched_by_a_neighbor_writes_both_values() {
    // (A の長さ, B の分け方)。 A を 1 フレーム伸び縮みさせると、B が逆に 1 フレーム縮み、伸びる。
    for (a_len, values) in [
        (301, [(1301, 100), (1401, 199)]),
        (299, [(1299, 100), (1399, 201)]),
    ] {
        let song = Song::new(
            3000,
            &[(1000, 1300, Some((1000, a_len))), (1300, 1600, None)],
        );
        assert_eq!(song.plan(2, 1400), Some(Some(values)), "A の長さ {a_len}");
        assert_eq!(
            song.split(2, 1400, Some(values)).spans(),
            vec![(1000, a_len), values[0], values[1]],
            "A の長さ {a_len}"
        );
    }
}

#[test]
fn m3_split_a_note_that_is_not_stretched_writes_nothing() {
    let song = Song::new(3000, &[(1000, 1300, Some((1000, 300))), (1300, 1600, None)]);
    assert_eq!(song.plan(2, 1400), Some(None));
    assert_eq!(
        song.split(2, 1400, None).spans(),
        vec![(1000, 300), (1300, 100), (1400, 200)]
    );
}

// ---- M4 ----

#[test]
fn m4_split_without_hand_placed_notes_writes_nothing() {
    let song = Song::new(3000, &[(1000, 1300, None), (1300, 1600, None)]);
    assert_eq!(song.plan(1, 1150), Some(None));
    assert_eq!(song.plan(1, 1000), None);
    assert_eq!(song.plan(1, 1300), None);
    assert_eq!(song.plan(9, 1150), None);
    // 解析のフレームの値がなくても使える
    let analysis = song.analysis();
    assert_eq!(
        plan_split(T1, &analysis, None, NoteId(1), SourceFrame(1150)),
        Some(Command::SplitNote {
            track: T1,
            note: NoteId(1),
            at: SourceFrame(1150),
            timings: None,
        })
    );
    assert_eq!(
        plan_split(T1, &analysis, None, NoteId(1), SourceFrame(1300)),
        None
    );
}

#[test]
fn m4_split_away_from_hand_placed_notes_writes_nothing() {
    let song = Song::new(
        3000,
        &[
            (1000, 1300, None),
            (1300, 1600, None),
            (2000, 2300, Some((2100, 300))),
        ],
    );
    assert_eq!(song.plan(1, 1150), Some(None));
    assert_eq!(
        song.split(1, 1150, None).spans(),
        vec![(1000, 150), (1150, 150), (1300, 300), (2100, 300)]
    );
}

// ---- M8・M9 (`Session` を通す) ----

/// 音符の (識別子, `manual`, 解決した端)。
fn snapshot(session: &Session, track: TrackId) -> Vec<(u64, Option<Span>, Span)> {
    let map = session.time_map(track).expect("時間マップ");
    let document = session.document();
    let analysis = document.tracks()[0].analysis.as_ref().expect("解析結果");
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .zip(spans_of(&map))
        .map(|(note, span)| {
            let manual = note.timing.manual.map(|span| (span.start.0, span.len.0));
            (note.id.0, manual, span)
        })
        .collect()
}

#[test]
fn m8_undo_and_redo_restore_values_and_positions() {
    let tmp = TempDir::new("split-plan-undo");
    let mut rig = Rig::new(&tmp);
    rig.show(phrases_with(|note| note));
    let track = rig.loaded.track;
    let session = &mut rig.loaded.session;
    // 音符 4 ([24000, 28800)) を 480 後ろへ動かしてから分ける
    let plan = session.plan_timing(track, &[NoteId(4)], TimingEdit::Move);
    let step = plan.expect("計画").step(480);
    assert!(session.apply(step.command.expect("コマンド")));
    let before = snapshot(session, track);
    assert_eq!(before[3], (4, Some((24_480, 4_800)), (24_480, 4_800)));

    let command = session.plan_split(track, NoteId(4), SourceFrame(26_400));
    assert!(command.is_some(), "分割できない");
    assert!(session.apply(command.expect("コマンド")));
    let after = snapshot(session, track);
    let mut expected = before.clone();
    expected.splice(
        3..=3,
        [
            (4, Some((24_480, 2_400)), (24_480, 2_400)),
            (NEW, Some((26_880, 2_400)), (26_880, 2_400)),
        ],
    );
    assert_eq!(after, expected);

    assert!(session.undo());
    assert_eq!(snapshot(session, track), before);
    assert!(session.redo());
    assert_eq!(snapshot(session, track), after);
}

#[test]
fn m9_split_needs_frames_only_with_hand_placed_notes() {
    let tmp = TempDir::new("split-plan-frames");
    let mut rig = Rig::new(&tmp);
    let track = rig.loaded.track;
    let at = SourceFrame(26_400);
    let plain = Command::SplitNote {
        track,
        note: NoteId(4),
        at,
        timings: None,
    };
    // 音符 1 だけ、`src` と同じ値を持つ
    let hand_placed = || {
        phrases_with(|mut note| {
            if note.id == NoteId(1) {
                note.timing.manual = Some(note.timing.base);
            }
            note
        })
    };
    let missing = AnalysisHash([9; 32]);

    rig.show_analysis(missing, phrases_with(|note| note));
    let split = rig.loaded.session.plan_split(track, NoteId(4), at);
    assert_eq!(split, Some(plain.clone()));
    rig.show_analysis(missing, hand_placed());
    assert_eq!(rig.loaded.session.plan_split(track, NoteId(4), at), None);
    rig.show(hand_placed());
    let split = rig.loaded.session.plan_split(track, NoteId(4), at);
    assert_eq!(split, Some(plain));

    // 知らないトラック、歌ってみたボーカルでないトラック
    let session = &mut rig.loaded.session;
    assert_eq!(session.plan_split(TrackId(99), NoteId(4), at), None);
    assert!(session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source: rig.source,
        name: "k".to_string(),
    }));
    let karaoke = session.document().tracks()[1].id;
    assert_eq!(session.plan_split(karaoke, NoteId(4), at), None);
}
