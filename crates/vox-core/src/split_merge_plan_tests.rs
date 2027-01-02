//! 分割と結合の計画のテスト (f120 の M1〜M5・M8・M9 と、f138 の U1〜U4・U6〜U8)。
//!
//! 期待値は literal か、テスト側で分けた版 (`Song::split`)・まとめた版 (`Song::joined`) を `resolve_time_map` と
//! `resolve_quantized_time_map` で直接解いて作る。 期待値を作るのに、`split_merge_plan.rs` と `note_edit.rs` の関数は使わない。
//! `note_edit::split_note`・`merge_notes` は、計画が返したコマンドを版に当てる側 (`Song::applied_split`・`applied`)
//! だけで使う。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use vox_model::{
    FrameClass, PlacementSolver, TimeMap, TimeMapInput, TimeMapParams, resolve_quantized_time_map,
    resolve_time_map, settle_quantizes,
};

use crate::note_edit::{merge_notes, split_note};
use crate::project_tests;
use crate::render_playback_tests::{Rig, note, phrases_with};
use crate::split_merge_plan::{MergeDecision, plan_merge, plan_split};
use crate::test_support::{TempDir, WAIT_LIMIT, wait_idle};
use crate::timing_plan::TimingEdit;
use crate::{
    AnalysisFrames, AnalysisHash, Cents, Command, FrameCount, Note, NoteId, OutputSpan, Phrase,
    Session, SourceFrame, TrackFrame, TrackId, TrackRole, ViewSettings, VocalAnalysis,
};

pub(crate) const T1: TrackId = TrackId(1);
/// 曲のレート (1 フレーム = 1 ms。 出だし 50、最短 100、短い間の上限 10)。
pub(crate) const RATE: u32 = 1000;
/// 分けてできる後ろの音符の識別子。
const NEW: u64 = 100;

/// 音符の (元の開始, 元の終わり, `manual` の (開始, 長さ))。
pub(crate) type Spec = (u64, u64, Option<(i64, u64)>);
/// (開始, 長さ)。
pub(crate) type Span = (i64, u64);
/// 分割できるなら `Some`。 中身は前後の 2 つに書く値 (書かなければ `None`)。
type Outcome = Option<Option<[Span; 2]>>;

/// 分割の計画が書く、前後の 2 つの手の値 (書かなければ `None`) と自動の値 (自動の値のないトラックでは `None`。
/// 内側の `None` は自動の値なし) と、触らない音符の直す自動の値。
#[derive(Debug, Clone, PartialEq)]
struct SplitPlan {
    timings: Option<[Span; 2]>,
    quantizes: Option<[Option<Span>; 2]>,
    settled: Vec<(u64, Option<Span>)>,
}

/// 分割できない理由。 端の外の位置か、自動の値の段か、手の値の段。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Range,
    Quantize,
    Manual,
}

/// 聞こえる位置 (開始, 長さ) を自動の値にしたもの。 元の範囲 [`src_start`, `src_end`) と同じなら、自動の値はない。
pub(crate) fn quantize_value((start, len): Span, src_start: u64, src_end: u64) -> Option<Span> {
    (start != src_start as i64 || len != src_end - src_start).then_some((start, len))
}

pub(crate) fn output_span((start, len): Span) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

pub(crate) fn spans_of(map: &TimeMap) -> Vec<Span> {
    map.notes()
        .iter()
        .map(|note| (note.span.start.0, note.span.len.0))
        .collect()
}

/// 音符の中が有声 (`unvoiced` の範囲は無声)、間が無音の曲。 音符の識別子は、順に 1 から。
#[derive(Clone)]
pub(crate) struct Song {
    pub(crate) source_len: u64,
    pub(crate) notes: Vec<Note>,
    /// 新しいフレーズを始める音符の識別子。 空なら、全体が 1 つのフレーズ。
    breaks: Vec<u64>,
    /// 音符の中の、無声の範囲 (元音源時刻)。
    pub(crate) unvoiced: Vec<(u64, u64)>,
    pub(crate) frames: Arc<AnalysisFrames>,
}

/// 解析のフレームの値。 フレームは `hop` サンプルごとで、区別はその始まりの位置のもの。
pub(crate) fn frames_of(
    source_len: u64,
    notes: &[(u64, u64)],
    unvoiced: &[(u64, u64)],
    hop: u32,
) -> Arc<AnalysisFrames> {
    let len = usize::try_from(source_len).expect("曲の長さ");
    let mut samples = vec![FrameClass::Silence; len];
    for &(start, end) in notes {
        // 音源の長さを超える音符は、音源の終わりまで
        samples[start as usize..len.min(end as usize)].fill(FrameClass::Voiced);
    }
    for &(start, end) in unvoiced {
        samples[start as usize..end as usize].fill(FrameClass::Unvoiced);
    }
    let class: Vec<FrameClass> = samples.into_iter().step_by(hop as usize).collect();
    let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
    let frames = AnalysisFrames::new(
        RATE,
        hop,
        1,
        class
            .iter()
            .map(|class| voiced(class).then_some(Cents(6000.0)))
            .collect(),
        vec![None; class.len()],
        class
            .iter()
            .map(|class| if voiced(class) { 1.0 } else { 0.0 })
            .collect(),
        class
            .iter()
            .map(|class| match class {
                FrameClass::Voiced => -10.0,
                FrameClass::Unvoiced => -20.0,
                _ => -60.0,
            })
            .collect(),
        class,
    )
    .expect("解析のフレームの値");
    Arc::new(frames)
}

impl Song {
    pub(crate) fn new(source_len: u64, specs: &[Spec]) -> Song {
        let ranges: Vec<(u64, u64)> = specs.iter().map(|&(start, end, _)| (start, end)).collect();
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
            breaks: Vec::new(),
            unvoiced: Vec::new(),
            frames: frames_of(source_len, &ranges, &[], 1),
        }
    }

    /// フレーズの切れ目、音符の中の無声の部分、フレームの間隔を乱数で混ぜる。
    fn varied(mut self, random: &mut Random) -> Song {
        let mut ranges = Vec::new();
        for (index, note) in self.notes.iter().enumerate() {
            let (start, end) = (note.src.start.0, note.src.end.0);
            ranges.push((start, end));
            if index > 0 && random.pick(&[false, false, false, true]) {
                self.breaks.push(note.id.0);
            }
            if end - start > 60 {
                let middle = start + (end - start) / 2;
                // なし、中ほど、末尾、出だしより後ろの全部 (伸ばせない)
                let part = random.pick(&[0, 0, 0, 1, 2, 3]);
                self.unvoiced.extend(match part {
                    1 => Some((middle, middle + 10)),
                    2 => Some((end - 20, end)),
                    3 => Some((start + 50, end)),
                    _ => None,
                });
            }
        }
        let hop = random.pick(&[1, 1, 1, 5]);
        self.frames = frames_of(self.source_len, &ranges, &self.unvoiced, hop);
        self
    }

    pub(crate) fn analysis(&self) -> VocalAnalysis {
        let phrases = self
            .notes
            .chunk_by(|_, next| !self.breaks.contains(&next.id.0))
            .map(|notes| Arc::new(Phrase::new(notes.to_vec()).expect("順に並んだ音符")))
            .collect();
        VocalAnalysis {
            frames: AnalysisHash([0; 32]),
            phrases,
            next_note_id: NoteId(NEW),
        }
    }

    pub(crate) fn with_input<T>(&self, read: impl FnOnce(&TimeMapInput) -> T) -> T {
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

    pub(crate) fn time_map(&self) -> TimeMap {
        self.with_input(resolve_time_map)
    }

    pub(crate) fn spans(&self) -> Vec<Span> {
        spans_of(&self.time_map())
    }

    pub(crate) fn index(&self, id: u64) -> usize {
        let index = self.notes.iter().position(|note| note.id.0 == id);
        index.expect("知っている音符")
    }

    /// 音符の自動の値を `values` (識別子, 値) にした曲。
    pub(crate) fn quantized(mut self, values: &[(u64, Option<Span>)]) -> Song {
        for &(id, value) in values {
            let index = self.index(id);
            self.notes[index].timing.quantize = value.map(output_span);
        }
        self
    }

    /// 音符 `index` の元の範囲 (音源の長さで切ったもの)。
    pub(crate) fn src(&self, index: usize) -> (u64, u64) {
        let src = self.notes[index].src;
        (
            src.start.0.min(self.source_len),
            src.end.0.min(self.source_len),
        )
    }

    /// 計画どおりに、`note_edit::split_note` で音符 `id` を `at` で分けた曲。
    #[track_caller]
    fn applied_split(&self, id: u64, at: u64, plan: &SplitPlan) -> Song {
        let settled: Vec<(NoteId, Option<OutputSpan>)> = plan
            .settled
            .iter()
            .map(|&(id, value)| (NoteId(id), value.map(output_span)))
            .collect();
        let edited = split_note(
            &self.analysis(),
            NoteId(id),
            SourceFrame(at),
            plan.timings.map(|spans| spans.map(output_span)),
            plan.quantizes
                .map(|values| values.map(|value| value.map(output_span))),
            &settled,
        );
        self.with_analysis(&edited.expect("適用できるコマンド"))
    }

    /// 解析結果を `edited` にした曲。
    fn with_analysis(&self, edited: &VocalAnalysis) -> Song {
        let mut song = self.clone();
        song.breaks = edited
            .phrases
            .iter()
            .filter_map(|phrase| phrase.notes().first().map(|note| note.id.0))
            .collect();
        song.notes = edited
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().iter().cloned())
            .collect();
        song
    }

    pub(crate) fn has_quantize(&self) -> bool {
        self.notes.iter().any(|note| note.timing.quantize.is_some())
    }

    /// 自動の値だけで決まる配置 (P1)。
    pub(crate) fn quantized_spans(&self) -> Vec<Span> {
        spans_of(&self.with_input(resolve_quantized_time_map))
    }

    /// テスト側の分割。 音符 `id` を `at` で分け、前後の `manual` を `values` にした曲。 分けた 2 つの自動の値は
    /// ないので、`quantized` で足す。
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
    fn split_plan_from(&self, m0: &TimeMap, id: u64, at: u64) -> Option<SplitPlan> {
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
                quantizes,
                settled,
            } => {
                assert_eq!((track, note, planned), (T1, NoteId(id), SourceFrame(at)));
                let span = |span: OutputSpan| (span.start.0, span.len.0);
                Some(SplitPlan {
                    timings: timings.map(|spans| spans.map(span)),
                    quantizes: quantizes.map(|values| values.map(|value| value.map(span))),
                    settled: settled
                        .iter()
                        .map(|&(id, value)| (id.0, value.map(span)))
                        .collect(),
                })
            }
            other => panic!("違うコマンド: {other:?}"),
        }
    }

    #[track_caller]
    fn split_plan(&self, id: u64, at: u64) -> Option<SplitPlan> {
        self.split_plan_from(&self.time_map(), id, at)
    }

    /// 自動の値のない曲の `split_plan_from`。 自動の値を渡さないことも確かめる。
    #[track_caller]
    fn plan_from(&self, m0: &TimeMap, id: u64, at: u64) -> Outcome {
        let plan = self.split_plan_from(m0, id, at)?;
        assert_eq!((plan.quantizes, plan.settled), (None, Vec::new()));
        Some(plan.timings)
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
            if self.split_plan_from(&m0, id, at).is_none() {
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

/// design doc の `### 保存する値` をテスト側で当てる。 触らない (`touched` にない) 音符の自動の値のうち、P1 の
/// 開始とずれたものを、開始を P1 の開始にした値にする。 `src` と同じになれば消す。
pub(crate) fn judge_settled(song: &Song, touched: &[u64]) -> Vec<(u64, Option<Span>)> {
    let p1 = song.quantized_spans();
    let mut settled = Vec::new();
    for (index, note) in song.notes.iter().enumerate() {
        let Some(value) = note.timing.quantize else {
            continue;
        };
        if touched.contains(&note.id.0) {
            continue;
        }
        let (src_start, src_end) = song.src(index);
        let heard = quantize_value((p1[index].0, value.len.0), src_start, src_end);
        if heard != Some((value.start.0, value.len.0)) {
            settled.push((note.id.0, heard));
        }
    }
    settled
}

/// すべての音符で、自動の値の開始が P1 の開始と一致することを確かめる。
#[track_caller]
pub(crate) fn assert_starts_settled(song: &Song) {
    for (note, (start, _)) in song.notes.iter().zip(song.quantized_spans()) {
        if let Some(value) = note.timing.quantize {
            assert_eq!(value.start.0, start, "音符 {}", note.id.0);
        }
    }
}

/// design doc の自動の値の段を分割に当て、テスト側で分けた版の P1 を直接解いて調べる。 返り値は、分けた 2 つに
/// 書く自動の値。
fn direct_quantizes(song: &Song, id: u64, at: u64) -> Result<[(u64, Option<Span>); 2], Stage> {
    let index = song.index(id);
    let (src_start, src_end) = song.src(index);
    let q0 = song.with_input(resolve_quantized_time_map);
    let mut expected = spans_of(&q0);
    let (start, len) = expected[index];
    let end = start + len as i64;
    let boundary = q0.output_at(at as f64).round() as i64;
    if boundary <= start || end <= boundary {
        return Err(Stage::Quantize);
    }
    let ends = [
        (start, (boundary - start) as u64),
        (boundary, (end - boundary) as u64),
    ];
    expected.splice(index..=index, ends);
    let values = [
        (id, quantize_value(ends[0], src_start, at)),
        (NEW, quantize_value(ends[1], at, src_end)),
    ];
    let version = song.split(id, at, None).quantized(&values);
    if version.quantized_spans() != expected {
        return Err(Stage::Quantize);
    }
    Ok(values)
}

/// design doc の自動の値の段と規則 1〜4 を分割に当て、テスト側で分けた版を直接解いて調べる。
fn direct(song: &Song, m0: &TimeMap, id: u64, at: u64) -> Result<SplitPlan, Stage> {
    let index = song.index(id);
    let src = song.notes[index].src;
    if at <= src.start.0 || src.end.0 <= at {
        return Err(Stage::Range);
    }
    let values = if song.has_quantize() {
        Some(direct_quantizes(song, id, at)?)
    } else {
        None
    };
    // 触らない音符の値は、操作の前の版で P1 に合わせる
    let settled = judge_settled(song, &[id]);
    let plan = |timings| SplitPlan {
        timings,
        quantizes: values.map(|values| values.map(|(_, value)| value)),
        settled: settled.clone(),
    };
    if song.notes.iter().all(|note| note.timing.manual.is_none()) {
        return Ok(plan(None));
    }
    let mut expected = spans_of(m0);
    let (start, len) = expected[index];
    let end = start + len as i64;
    let boundary = m0.output_at(at as f64).round() as i64;
    if boundary <= start || end <= boundary {
        return Err(Stage::Manual);
    }
    let ends = [
        (start, (boundary - start) as u64),
        (boundary, (end - boundary) as u64),
    ];
    expected.splice(index..=index, ends);
    let spans = |timings| {
        let split = song.split(id, at, timings);
        split
            .quantized(values.as_ref().map_or(&[], |v| &v[..]))
            .quantized(&settled)
            .spans()
    };
    let original = &song.notes[index];
    if original.timing.manual.is_none() && spans(None) == expected {
        return Ok(plan(None));
    }
    if spans(Some(ends)) == expected {
        Ok(plan(Some(ends)))
    } else {
        Err(Stage::Manual)
    }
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
pub(crate) fn fixed_songs() -> Vec<Song> {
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
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        values[(self.0 % values.len() as u64) as usize]
    }
}

pub(crate) fn random_song(random: &mut Random) -> Song {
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
    Song::new(cursor, &specs).varied(random)
}

#[test]
fn m2_every_boundary_matches_the_direct_check() {
    let mut random = Random(0x0123_4567_89AB_CDEF);
    let mut songs = fixed_songs();
    songs.extend(merge_songs());
    songs.extend((0..60).map(|_| random_song(&mut random)));
    // (分割できない, 値を書かない, 値を書く) の数
    let mut counts = (0, 0, 0);
    for (number, song) in songs.iter().enumerate() {
        let m0 = song.time_map();
        for note in &song.notes {
            // 両端 (分けられない) も含める
            for at in note.src.start.0..=note.src.end.0 {
                let expected = direct(song, &m0, note.id.0, at)
                    .ok()
                    .map(|plan| plan.timings);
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
    // 手で決めた C は、A と B が最短でも値の 600 に置けず 650 にいる。 B を分けると最短の合計が増えて C が動く。
    let song = Song::new(
        1400,
        &[
            (100, 400, Some((450, 300))),
            (400, 700, None),
            (700, 1000, Some((600, 300))),
        ],
    );
    assert_eq!(song.spans(), vec![(450, 100), (550, 100), (650, 300)]);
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
        (301, [(1301, 150), (1451, 149)]),
        (299, [(1299, 150), (1449, 151)]),
    ] {
        let song = Song::new(
            3000,
            &[(1000, 1300, Some((1000, a_len))), (1300, 1600, None)],
        );
        assert_eq!(song.plan(2, 1450), Some(Some(values)), "A の長さ {a_len}");
        assert_eq!(
            song.split(2, 1450, Some(values)).spans(),
            vec![(1000, a_len), values[0], values[1]],
            "A の長さ {a_len}"
        );
    }
}

#[test]
fn m3_split_a_note_only_shifted_by_a_neighbor_writes_both_values() {
    // B は、前の A が長くなり、後ろの D も後ろにあるので、長さを変えずに 50 ずれている。 値を書かずに分けると、
    // 前の音符は最短の 100 になり、境が 1500 から 1450 へずれる。
    let song = Song::new(
        3000,
        &[
            (1000, 1300, Some((1000, 350))),
            (1300, 1600, None),
            (1600, 1900, Some((1650, 300))),
        ],
    );
    assert_eq!(song.spans(), vec![(1000, 350), (1350, 300), (1650, 300)]);
    assert_eq!(
        song.split(2, 1450, None).spans(),
        vec![(1000, 350), (1350, 100), (1450, 200), (1650, 300)]
    );
    let values = [(1350, 150), (1500, 150)];
    assert_eq!(song.plan(2, 1450), Some(Some(values)));
    assert_eq!(
        song.split(2, 1450, Some(values)).spans(),
        vec![(1000, 350), values[0], values[1], (1650, 300)]
    );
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
            quantizes: None,
            settled: Vec::new(),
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
fn m8_split_and_merged_values_survive_saving_and_reopening() {
    let tmp = TempDir::new("split-plan-reopen");
    let mut rig = Rig::new(&tmp);
    rig.show(phrases_with(|note| note));
    let track = rig.loaded.track;
    let session = &mut rig.loaded.session;
    // 音符 4 ([24000, 28800)) を 480 後ろへ動かしてから分け、前の半分をくっついた音符 3 とまとめる
    let plan = session.plan_timing(track, &[NoteId(4)], TimingEdit::Move);
    let step = plan.expect("計画").step(480);
    assert!(session.apply(step.command.expect("コマンド")));
    let moved = snapshot(session, track);
    let command = session.plan_split(track, NoteId(4), SourceFrame(26_400));
    assert!(session.apply(command.expect("分割できる")));
    let split = snapshot(session, track);
    let decision = session.plan_merge(track, &[NoteId(3), NoteId(4)]);
    let Some(MergeDecision::Merge(command)) = decision else {
        panic!("結合できない: {decision:?}");
    };
    assert!(session.apply(command));
    let merged = snapshot(session, track);
    assert_eq!(merged[2], (3, Some((19_200, 7_680)), (19_200, 7_680)));
    assert_eq!(merged[3], (NEW, Some((26_880, 2_400)), (26_880, 2_400)));
    let analysis = session.document().tracks()[0].analysis.clone();

    let mut writer = project_tests::Rig::new();
    let dir = writer.dir("saved");
    let started = session.save_project(
        dir,
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false,
    );
    assert!(started, "保存を始められる");
    wait_idle(session);
    // `wait_idle` はジョブだけを待つので、保存が終わるまで別に待つ
    let deadline = Instant::now() + WAIT_LIMIT;
    while session.is_saving() {
        session.poll();
        assert!(Instant::now() < deadline, "保存が終わらない");
        std::thread::yield_now();
    }
    writer.open(&writer.dir("saved.voxproj"));
    let reopened = &mut writer.session;

    assert_eq!(reopened.document().tracks()[0].analysis, analysis);
    assert_eq!(snapshot(reopened, track), merged);
    assert!(reopened.undo());
    assert_eq!(snapshot(reopened, track), split);
    assert!(reopened.undo());
    assert_eq!(snapshot(reopened, track), moved);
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
        quantizes: None,
        settled: Vec::new(),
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

// ---- 結合 ----

/// 結合の計画の結果。 計画がない (`None`) ことと区別するので、`Option` に包んで使う。
#[derive(Debug, PartialEq)]
enum MergePlan {
    /// 結合できる。 中身は、コマンドの音符と、(列の先頭の識別子, 書く手の値) と、(列の先頭の識別子, 書く自動の値) と、
    /// (触らない音符の識別子, 直す自動の値)。
    Merge(
        Vec<u64>,
        Vec<(u64, Span)>,
        Vec<(u64, Option<Span>)>,
        Vec<(u64, Option<Span>)>,
    ),
    /// 後ろの手で決めた音符が動くため、結合できない。
    MovesHandPlacedNote,
}

/// 後ろの手で決めた音符が動くため、結合できないという計画。
const MOVES_HAND_PLACED_NOTE: Option<MergePlan> = Some(MergePlan::MovesHandPlacedNote);

/// 音符 `notes` を結合でき、`timings` を書くという計画。 自動の値は渡さない。
fn merge_of(notes: &[u64], timings: &[(u64, Span)]) -> Option<MergePlan> {
    merge_of_quantized(notes, timings, &[])
}

/// 音符 `notes` を結合でき、手の値 `timings` と自動の値 `quantizes` を書くという計画。 触らない音符の値は直さない。
fn merge_of_quantized(
    notes: &[u64],
    timings: &[(u64, Span)],
    quantizes: &[(u64, Option<Span>)],
) -> Option<MergePlan> {
    merge_of_settled(notes, timings, quantizes, &[])
}

/// `merge_of_quantized` と同じで、触らない音符の自動の値を `settled` に直す。
fn merge_of_settled(
    notes: &[u64],
    timings: &[(u64, Span)],
    quantizes: &[(u64, Option<Span>)],
    settled: &[(u64, Option<Span>)],
) -> Option<MergePlan> {
    Some(MergePlan::Merge(
        notes.to_vec(),
        timings.to_vec(),
        quantizes.to_vec(),
        settled.to_vec(),
    ))
}

/// 音符の (識別子, 元の開始, 元の終わり, `manual`, 自動の値)。
pub(crate) type Content = (u64, u64, u64, Option<Span>, Option<Span>);

impl Song {
    /// フレーズごとの音符の識別子。
    fn phrase_ids(&self) -> Vec<Vec<u64>> {
        self.analysis()
            .phrases
            .iter()
            .map(|phrase| phrase.notes().iter().map(|note| note.id.0).collect())
            .collect()
    }

    /// (識別子, 解決した端)。
    fn placed(&self) -> Vec<(u64, Span)> {
        let ids = self.notes.iter().map(|note| note.id.0);
        ids.zip(self.spans()).collect()
    }

    pub(crate) fn contents(&self) -> Vec<Content> {
        self.notes
            .iter()
            .map(|note| {
                let span = |span: OutputSpan| (span.start.0, span.len.0);
                let (manual, quantize) = (note.timing.manual, note.timing.quantize);
                let src = note.src;
                (
                    note.id.0,
                    src.start.0,
                    src.end.0,
                    manual.map(span),
                    quantize.map(span),
                )
            })
            .collect()
    }

    /// テスト側の結合。 `index` からの `count` 個を、`manual` が `value` の 1 つの音符にした曲。
    fn joined(&self, index: usize, count: usize, value: Option<Span>) -> Song {
        let head = &self.notes[index];
        let end = self.notes[index + count - 1].src.end.0;
        let mut merged = note(head.id.0, head.src.start.0, end);
        merged.timing.manual = value.map(output_span);
        let mut song = self.clone();
        song.notes.splice(index..index + count, [merged]);
        song
    }

    /// 音符 `selected` を結合する計画。 `m0` はこの曲の時間マップ。
    #[track_caller]
    fn merge_plan_from(&self, m0: &TimeMap, selected: &[u64]) -> Option<MergePlan> {
        let analysis = self.analysis();
        let ids: Vec<NoteId> = selected.iter().map(|&id| NoteId(id)).collect();
        let decision =
            self.with_input(|input| plan_merge(T1, &analysis, Some((input, m0)), &ids))?;
        let command = match decision {
            MergeDecision::Merge(command) => command,
            MergeDecision::MovesHandPlacedNote => return MOVES_HAND_PLACED_NOTE,
        };
        match command {
            Command::MergeNotes {
                track,
                notes,
                timings,
                quantizes,
                settled,
            } => {
                assert_eq!(track, T1);
                let span = |span: OutputSpan| (span.start.0, span.len.0);
                let timings = timings.iter().map(|&(id, value)| (id.0, span(value)));
                let layer = |values: &[(NoteId, Option<OutputSpan>)]| {
                    values
                        .iter()
                        .map(|&(id, value)| (id.0, value.map(span)))
                        .collect()
                };
                Some(MergePlan::Merge(
                    notes.iter().map(|id| id.0).collect(),
                    timings.collect(),
                    layer(&quantizes),
                    layer(&settled),
                ))
            }
            other => panic!("違うコマンド: {other:?}"),
        }
    }

    #[track_caller]
    fn merge_plan(&self, selected: &[u64]) -> Option<MergePlan> {
        self.merge_plan_from(&self.time_map(), selected)
    }

    /// 計画が返したコマンドを、`Command::apply_to` が使う `merge_notes` で当てた曲。
    #[track_caller]
    fn applied(&self, selected: &[u64], timings: &[(u64, Span)]) -> Song {
        self.applied_quantized(selected, timings, &[])
    }

    /// `applied` と同じで、自動の値も渡す。
    #[track_caller]
    fn applied_quantized(
        &self,
        selected: &[u64],
        timings: &[(u64, Span)],
        quantizes: &[(u64, Option<Span>)],
    ) -> Song {
        self.applied_settled(selected, timings, quantizes, &[])
    }

    /// `applied_quantized` と同じで、触らない音符の直す自動の値も渡す。
    #[track_caller]
    fn applied_settled(
        &self,
        selected: &[u64],
        timings: &[(u64, Span)],
        quantizes: &[(u64, Option<Span>)],
        settled: &[(u64, Option<Span>)],
    ) -> Song {
        let selected: HashSet<NoteId> = selected.iter().map(|&id| NoteId(id)).collect();
        let timings: Vec<(NoteId, OutputSpan)> = timings
            .iter()
            .map(|&(id, span)| (NoteId(id), output_span(span)))
            .collect();
        let layer = |values: &[(u64, Option<Span>)]| -> Vec<(NoteId, Option<OutputSpan>)> {
            values
                .iter()
                .map(|&(id, value)| (NoteId(id), value.map(output_span)))
                .collect()
        };
        let edited = merge_notes(
            &self.analysis(),
            &selected,
            &timings,
            &layer(quantizes),
            &layer(settled),
        );
        self.with_analysis(&edited.expect("適用できるコマンド").analysis)
    }
}

/// 結合の前の端、書く値、適用した版の端を literal と比べる。 選んでいない音符の値が変わらないことも確かめる。
#[track_caller]
fn assert_merge(
    song: &Song,
    before: &[(u64, Span)],
    selected: &[u64],
    timings: &[(u64, Span)],
    after: &[(u64, Span)],
) {
    assert_eq!(song.placed(), before, "前の配置");
    assert_eq!(
        song.merge_plan(selected),
        merge_of(selected, timings),
        "計画"
    );
    let applied = song.applied(selected, timings);
    assert_eq!(applied.placed(), after, "適用した版");
    let contents = applied.contents();
    for note in song.contents() {
        if !selected.contains(&note.0) {
            assert!(
                contents.contains(&note),
                "選んでいない音符が変わった: {note:?}"
            );
        }
    }
}

// 結合の曲。 音符の識別子は、順に 1 から。

/// B (手の値)・C・D (手の値) がくっつく (f111 の例 1)。
fn back_glued() -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((1350, 300))),
            (1300, 1600, None),
            (1600, 1900, Some((1500, 300))),
        ],
    )
}

/// `back_glued` の C と D の間が `gap`。 D の値の開始は `start`。
fn back_apart(gap: u64, start: i64) -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((1350, 300))),
            (1300, 1600, None),
            (1600 + gap, 1900 + gap, Some((start, 300))),
        ],
    )
}

/// B (手の値 `head`)・C・E・D (手の値 1650) がくっつく。
fn back_one_between(head: (i64, u64)) -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some(head)),
            (1300, 1600, None),
            (1600, 1900, None),
            (1900, 2200, Some((1650, 300))),
        ],
    )
}

/// `back_glued` の D の後ろに、手の値を持つ F がくっつく。
fn back_two_displaced() -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((1350, 300))),
            (1300, 1600, None),
            (1600, 1900, Some((1500, 300))),
            (1900, 2200, Some((1620, 300))),
        ],
    )
}

/// A (手の値 1450)・B・C がくっつく。 A と B の間は `gap`。
fn front_auto_run(gap: u64) -> Song {
    Song::new(
        1900 + gap * 2,
        &[
            (1000, 1300, Some((1450, 300))),
            (1300 + gap, 1600 + gap, None),
            (1600 + gap, 1900 + gap, None),
        ],
    )
}

/// A (手の値 1750)・B (手の値)・C がくっつく。 A と B の間は `gap`。 C の後ろは、長い間を挟んで D。
fn front_hand_run(gap: u64) -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((1750, 300))),
            (1300 + gap, 1600 + gap, Some((1500, 100))),
            (1600 + gap, 1900 + gap, None),
            (2000 + gap, 2300 + gap, None),
        ],
    )
}

/// A (手の値 `start`) と、長い間の後ろの B・C。
fn front_long_auto_run(start: i64) -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((start, 300))),
            (1400, 1700, None),
            (1700, 2000, None),
        ],
    )
}

/// A (手の値 1750) と、長い間の後ろの B (手の値)・C。 C の後ろは、長い間を挟んで D。
fn front_long_hand_run() -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((1750, 300))),
            (1400, 1700, Some((1500, 100))),
            (1700, 2000, None),
            (2050, 2350, None),
        ],
    )
}

/// A (手の値 1650)・E・B・C がくっつく。 曲の終わりの間は 0。
fn front_one_between_auto_run() -> Song {
    Song::new(
        2200,
        &[
            (1000, 1300, Some((1650, 300))),
            (1300, 1600, None),
            (1600, 1900, None),
            (1900, 2200, None),
        ],
    )
}

/// A (手の値 1850)・E・B (手の値)・C がくっつく。 C の後ろは、長い間を挟んで D。
fn front_one_between_hand_run() -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((1850, 300))),
            (1300, 1600, None),
            (1600, 1900, Some((1600, 300))),
            (1900, 2200, None),
            (2300, 2600, None),
        ],
    )
}

/// A・B・C・D がくっつき、A と B と D が手の値を持つ。 A も D も値の位置にいない。
fn both_sides() -> Song {
    Song::new(
        2300,
        &[
            (1000, 1300, Some((1950, 300))),
            (1300, 1600, Some((1300, 300))),
            (1600, 1900, None),
            (1900, 2200, Some((1800, 300))),
        ],
    )
}

/// 手の値を持つ A と D に挟まれた B・C。
fn between_hand_placed(head: (i64, u64), tail: i64) -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some(head)),
            (1300, 1600, None),
            (1600, 1900, None),
            (1900, 2200, Some((tail, 300))),
        ],
    )
}

/// 列が 2 つ (B・C と E・F) で、間の D と F が手の値を持てる曲。
fn two_runs(last: Option<(i64, u64)>) -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, Some((1350, 300))),
            (1300, 1600, None),
            (1600, 1900, Some((1500, 300))),
            (1900, 2200, None),
            (2200, 2500, last),
        ],
    )
}

/// くっつく B・C (手の値)・D。
fn hand_in_the_middle() -> Song {
    Song::new(
        3000,
        &[
            (1000, 1300, None),
            (1300, 1600, Some((1320, 300))),
            (1600, 1900, None),
        ],
    )
}

/// 曲の頭の長さ 40 (伸ばせない) の B と C に、手の値を持つ D がくっつく。
fn unstretchable_before_hand_placed() -> Song {
    Song::new(
        3000,
        &[(0, 40, None), (40, 340, None), (340, 640, Some((100, 300)))],
    )
}

/// 手の値を持つ、長さ 40 の B と C。
fn unstretchable_hand_placed() -> Song {
    Song::new(3000, &[(1000, 1040, Some((1100, 40))), (1040, 1340, None)])
}

/// 1 つ目と 2 つ目 (伸ばせない、手の値の開始は `middle`) を結合する曲。 3 つ目は終わりの間が 0 の最後の音符
/// (`len` が 530 のとき) で、手の値は (480, `last`)。
fn before_the_end(len: u64, middle: i64, last: u64) -> Song {
    Song::new(
        len,
        &[
            (260, 360, None),
            (360, 400, Some((middle, 40))),
            (400, 530, Some((480, last))),
        ],
    )
}

/// `before_the_end` の 3 つ目の後ろに、手の値のない伸ばせない音符がくっつき、曲の終わりに届く。
fn before_an_unstretchable_note() -> Song {
    Song::new(
        570,
        &[
            (260, 360, None),
            (360, 400, Some((760, 40))),
            (400, 530, Some((480, 100))),
            (530, 570, None),
        ],
    )
}

/// 手の値を持たない 2 つ (後ろは伸ばせない) と、長い間の後ろの、終わりの間が 0 の最後の音符 (手の値)。
fn hand_less_run_before_the_end() -> Song {
    Song::new(
        711,
        &[
            (310, 510, None),
            (510, 550, None),
            (610, 711, Some((410, 151))),
        ],
    )
}

/// くっつく 2 つと、長い間の後ろの `hand_less_run_before_the_end`。 R (5 つ目) が当たるのは、後ろの列だけ。
fn two_runs_one_hindered() -> Song {
    Song::new(
        711,
        &[
            (0, 100, None),
            (100, 200, None),
            (310, 510, None),
            (510, 550, None),
            (610, 711, Some((410, 151))),
        ],
    )
}

/// `hand_less_run_before_the_end` の R (3 つ目) に伸ばせない音符がくっつき、2 つ目の列の先頭にもなれる曲。
fn hindering_note_heads_another_run() -> Song {
    Song::new(
        751,
        &[
            (310, 510, None),
            (510, 550, None),
            (610, 711, Some((410, 151))),
            (711, 751, None),
        ],
    )
}

/// A と、手の値を持つ B・C。 B と C をまとめた音符は、終わりの間が 0 の最後の音符になる。
fn merged_note_held_at_song_end() -> Song {
    Song::new(
        340,
        &[
            (100, 200, None),
            (200, 300, Some((50, 100))),
            (300, 340, Some((300, 40))),
        ],
    )
}

/// 上の、結合の曲のすべて。
pub(crate) fn merge_songs() -> Vec<Song> {
    vec![
        back_glued(),
        back_apart(10, 1510),
        back_apart(100, 1550),
        back_one_between((1400, 300)),
        back_one_between((1150, 300)),
        back_two_displaced(),
        front_auto_run(0),
        front_auto_run(10),
        front_hand_run(0),
        front_hand_run(10),
        front_long_auto_run(1350),
        front_long_hand_run(),
        front_one_between_auto_run(),
        front_one_between_hand_run(),
        both_sides(),
        between_hand_placed((1400, 100), 1650),
        between_hand_placed((1400, 300), 1650),
        two_runs(None),
        two_runs(Some((2200, 300))),
        hand_in_the_middle(),
        unstretchable_before_hand_placed(),
        unstretchable_hand_placed(),
        before_the_end(530, 760, 100),
        before_an_unstretchable_note(),
        hand_less_run_before_the_end(),
        two_runs_one_hindered(),
        hindering_note_heads_another_run(),
    ]
}

// ---- M5 ----

#[test]
fn m5_a_run_with_a_hand_placed_note_writes_its_ends() {
    // 手で決めた音符が列の先頭・中ほど・末尾のどこにあっても、列の最初の始まりから最後の終わりまでを書く
    let head = Song::new(3000, &[(1000, 1300, Some((1100, 300))), (1300, 1600, None)]);
    assert_merge(
        &head,
        &[(1, (1100, 300)), (2, (1400, 200))],
        &[1, 2],
        &[(1, (1100, 500))],
        &[(1, (1100, 500))],
    );
    assert_merge(
        &hand_in_the_middle(),
        &[(1, (1000, 320)), (2, (1320, 300)), (3, (1620, 280))],
        &[1, 2, 3],
        &[(1, (1000, 900))],
        &[(1, (1000, 900))],
    );
    let tail = Song::new(3000, &[(1000, 1300, None), (1300, 1600, Some((1320, 300)))]);
    assert_merge(
        &tail,
        &[(1, (1000, 320)), (2, (1320, 300))],
        &[1, 2],
        &[(1, (1000, 620))],
        &[(1, (1000, 620))],
    );
}

#[test]
fn m5_a_run_across_two_phrases_becomes_one_phrase() {
    let mut song = hand_in_the_middle();
    song.breaks = vec![2];
    assert_eq!(song.analysis().phrases.len(), 2);
    assert_merge(
        &song,
        &[(1, (1000, 320)), (2, (1320, 300)), (3, (1620, 280))],
        &[1, 2],
        &[(1, (1000, 620))],
        &[(1, (1000, 620)), (3, (1620, 280))],
    );
    let applied = song.applied(&[1, 2], &[(1, (1000, 620))]);
    assert_eq!(applied.analysis().phrases.len(), 1);
}

#[test]
fn m5_a_run_with_notes_that_cannot_stretch() {
    // 列の最短の長さの合計が 140 から 100 になり、D が値の 1100 へ戻る。 値は書かない
    assert_merge(
        &unstretchable_before_hand_placed(),
        &[(1, (0, 40)), (2, (40, 100)), (3, (140, 300))],
        &[1, 2],
        &[],
        &[(1, (0, 100)), (3, (100, 300))],
    );
    assert_merge(
        &unstretchable_hand_placed(),
        &[(1, (1100, 40)), (2, (1140, 200))],
        &[1, 2],
        &[(1, (1100, 240))],
        &[(1, (1100, 240))],
    );
}

#[test]
fn m5_the_hand_placed_note_behind_returns() {
    // つながる: D が値の 1500 へ戻り、まとめた音符の終わりも一緒に動く
    assert_merge(
        &back_glued(),
        &[(1, (1350, 100)), (2, (1450, 100)), (3, (1550, 300))],
        &[1, 2],
        &[(1, (1350, 200))],
        &[(1, (1350, 150)), (3, (1500, 300))],
    );
    // 短い間: 終わりは D の新しい開始 - 10
    assert_merge(
        &back_apart(10, 1510),
        &[(1, (1350, 100)), (2, (1450, 100)), (3, (1560, 300))],
        &[1, 2],
        &[(1, (1350, 200))],
        &[(1, (1350, 150)), (3, (1510, 300))],
    );
    // 長い間: 間は G (10) のままで、終わりが D と同じ 210 だけ動く
    assert_merge(
        &back_apart(100, 1550),
        &[(1, (1350, 300)), (2, (1650, 100)), (3, (1760, 300))],
        &[1, 2],
        &[(1, (1350, 400))],
        &[(1, (1350, 190)), (3, (1550, 300))],
    );
    // 手で決めていない音符を 1 つ挟む: 挟まれた音符は最短のままで、終わりが D と同じ 50 だけ動く
    assert_merge(
        &back_one_between((1400, 300)),
        &[
            (1, (1400, 100)),
            (2, (1500, 100)),
            (3, (1600, 100)),
            (4, (1700, 300)),
        ],
        &[1, 2],
        &[(1, (1400, 200))],
        &[(1, (1400, 150)), (3, (1550, 100)), (4, (1650, 300))],
    );
    // 同じ形で、D が値の位置にいれば、まとめても D と終わりは動かない
    assert_merge(
        &back_one_between((1150, 300)),
        &[
            (1, (1150, 300)),
            (2, (1450, 100)),
            (3, (1550, 100)),
            (4, (1650, 300)),
        ],
        &[1, 2],
        &[(1, (1150, 400))],
        &[(1, (1150, 400)), (3, (1550, 100)), (4, (1650, 300))],
    );
    // その後ろにも送られた音符がある: 最も前の D と一緒に、F も値の 1620 へ戻る
    assert_merge(
        &back_two_displaced(),
        &[
            (1, (1350, 100)),
            (2, (1450, 100)),
            (3, (1550, 100)),
            (4, (1650, 300)),
        ],
        &[1, 2],
        &[(1, (1350, 200))],
        &[(1, (1350, 150)), (3, (1500, 120)), (4, (1620, 300))],
    );
}

#[test]
fn m5_the_front_note_returns_to_a_run_without_hand_placed_notes() {
    // つながる: B と C が最短で 1400 に止まっていた A が、値の 1450 へ戻る。 値は書かない
    assert_merge(
        &front_auto_run(0),
        &[(1, (1400, 300)), (2, (1700, 100)), (3, (1800, 100))],
        &[2, 3],
        &[],
        &[(1, (1450, 300)), (2, (1750, 150))],
    );
    // 短い間
    assert_merge(
        &front_auto_run(10),
        &[(1, (1400, 300)), (2, (1710, 100)), (3, (1810, 100))],
        &[2, 3],
        &[],
        &[(1, (1450, 300)), (2, (1760, 150))],
    );
    // 長い間: 手で決めていない B の開始は動かないので、結合しても A は戻らない
    assert_merge(
        &front_long_auto_run(1350),
        &[(1, (1290, 100)), (2, (1400, 300)), (3, (1700, 300))],
        &[2, 3],
        &[],
        &[(1, (1290, 100)), (2, (1400, 600))],
    );
    // 手で決めていない音符を 1 つ挟む: 挟まれた E は最短のまま後ろへずれて、A が値の 1650 へ戻る
    assert_merge(
        &front_one_between_auto_run(),
        &[
            (1, (1600, 300)),
            (2, (1900, 100)),
            (3, (2000, 100)),
            (4, (2100, 100)),
        ],
        &[3, 4],
        &[],
        &[(1, (1650, 300)), (2, (1950, 100)), (3, (2050, 150))],
    );
}

#[test]
fn m5_the_front_note_returns_to_a_run_with_a_hand_placed_note() {
    // つながる: A が値の 1750 へ戻り、A が最短でも足りない分、まとめた音符の始まりが後ろへ送られる
    assert_merge(
        &front_hand_run(0),
        &[
            (1, (1690, 100)),
            (2, (1790, 100)),
            (3, (1890, 100)),
            (4, (2000, 300)),
        ],
        &[2, 3],
        &[(2, (1790, 200))],
        &[(1, (1750, 100)), (2, (1850, 140)), (4, (2000, 300))],
    );
    // 短い間
    assert_merge(
        &front_hand_run(10),
        &[
            (1, (1690, 100)),
            (2, (1800, 100)),
            (3, (1900, 100)),
            (4, (2010, 300)),
        ],
        &[2, 3],
        &[(2, (1800, 200))],
        &[(1, (1750, 100)), (2, (1860, 140)), (4, (2010, 300))],
    );
    // 長い間
    assert_merge(
        &front_long_hand_run(),
        &[
            (1, (1730, 100)),
            (2, (1840, 100)),
            (3, (1940, 100)),
            (4, (2050, 300)),
        ],
        &[2, 3],
        &[(2, (1840, 200))],
        &[(1, (1750, 100)), (2, (1860, 180)), (4, (2050, 300))],
    );
    // 手で決めていない音符を 1 つ挟む。 手で決めた B の後ろが手で決めていない C なので、B の長さは 300 のまま
    assert_merge(
        &front_one_between_hand_run(),
        &[
            (1, (1690, 100)),
            (2, (1790, 100)),
            (3, (1890, 300)),
            (4, (2190, 100)),
            (5, (2300, 300)),
        ],
        &[3, 4],
        &[(3, (1890, 400))],
        &[
            (1, (1850, 100)),
            (2, (1950, 100)),
            (3, (2050, 240)),
            (5, (2300, 300)),
        ],
    );
}

#[test]
fn m5_hand_placed_notes_off_their_values_on_both_sides() {
    // 最も前の A が値の方へ戻る。 後ろの D は値の位置にいないままで、動かない
    assert_merge(
        &both_sides(),
        &[
            (1, (1690, 100)),
            (2, (1790, 100)),
            (3, (1890, 100)),
            (4, (1990, 300)),
        ],
        &[2, 3],
        &[(2, (1790, 200))],
        &[(1, (1790, 100)), (2, (1890, 100)), (4, (1990, 300))],
    );
}

#[test]
fn m5_a_run_between_hand_placed_notes() {
    // 後ろの D だけが値の 1650 へ戻るので、値は書かない
    assert_merge(
        &between_hand_placed((1400, 100), 1650),
        &[
            (1, (1400, 100)),
            (2, (1500, 100)),
            (3, (1600, 100)),
            (4, (1700, 300)),
        ],
        &[2, 3],
        &[],
        &[(1, (1400, 100)), (2, (1500, 150)), (4, (1650, 300))],
    );
    // 値を書かないと、空いた所へ前の A が値の長さの方へ伸びる。 値を書くと A は変わらず、D だけが戻る
    assert_merge(
        &between_hand_placed((1400, 300), 1650),
        &[
            (1, (1400, 100)),
            (2, (1500, 100)),
            (3, (1600, 100)),
            (4, (1700, 300)),
        ],
        &[2, 3],
        &[(2, (1500, 200))],
        &[(1, (1400, 100)), (2, (1500, 150)), (4, (1650, 300))],
    );
}

#[test]
fn m5_two_runs_are_judged_one_after_the_other() {
    // 1 つ目の列をまとめると D が 1550 から 1500 へ戻り、E の始まりが 1850 から 1800 になる。
    // 2 つ目の列の値は、動いた後の位置になる。
    assert_merge(
        &two_runs(Some((2200, 300))),
        &[
            (1, (1350, 100)),
            (2, (1450, 100)),
            (3, (1550, 300)),
            (4, (1850, 350)),
            (5, (2200, 300)),
        ],
        &[1, 2, 4, 5],
        &[(1, (1350, 200)), (4, (1800, 700))],
        &[(1, (1350, 150)), (3, (1500, 300)), (4, (1800, 700))],
    );
    // 2 つ目の列に手で決めた音符がなければ、動いた後の位置と比べて、値を書かない
    assert_merge(
        &two_runs(None),
        &[
            (1, (1350, 100)),
            (2, (1450, 100)),
            (3, (1550, 300)),
            (4, (1850, 350)),
            (5, (2200, 300)),
        ],
        &[1, 2, 4, 5],
        &[(1, (1350, 200))],
        &[(1, (1350, 150)), (3, (1500, 300)), (4, (1800, 700))],
    );
}

#[test]
fn m5_a_partly_selected_run_and_unknown_ids() {
    // くっつく 3 音符の一部だけを選ぶ。 手で決めた音符で列を切らない。 もうない識別子は、コマンドに入れない
    let song = hand_in_the_middle();
    assert_eq!(
        song.merge_plan(&[2, 1, 99]),
        merge_of(&[2, 1], &[(1, (1000, 620))])
    );
    assert_eq!(
        song.applied(&[2, 1], &[(1, (1000, 620))]).placed(),
        vec![(1, (1000, 620)), (3, (1620, 280))]
    );
    assert_eq!(
        song.merge_plan(&[99, 3, 2]),
        merge_of(&[3, 2], &[(2, (1320, 580))])
    );
    assert_eq!(
        song.applied(&[3, 2], &[(2, (1320, 580))]).placed(),
        vec![(1, (1000, 320)), (2, (1320, 580))]
    );
    // 列がない選択
    for selected in [&[2, 99][..], &[99], &[2], &[1, 3], &[]] {
        assert_eq!(song.merge_plan(selected), None, "{selected:?}");
    }
    // 手で決めた音符がないトラックでも、同じ
    let plain = Song::new(3000, &[(1000, 1300, None), (1300, 1600, None)]);
    assert_eq!(plain.merge_plan(&[1, 99, 2]), merge_of(&[1, 2], &[]));
    assert_eq!(plain.merge_plan(&[1, 99]), None);
    // 間が 1 フレームあれば、くっついていないので列がない
    for manual in [None, Some((1100, 300))] {
        let apart = Song::new(3000, &[(1000, 1300, manual), (1301, 1601, None)]);
        assert_eq!(apart.merge_plan(&[1, 2]), None, "{manual:?}");
    }
}

#[test]
fn m5_a_run_is_refused_when_a_note_behind_would_leave_its_value() {
    // 手で決めた 3 つ目は終わりが動けず、値の位置に置けないので、もとの開始 400 に最も近い 430 にいる。
    // 1 つ目と 2 つ目を結合すると 400 まで戻れて、値の 480 から遠ざかる
    let song = before_the_end(530, 760, 100);
    assert_eq!(
        song.placed(),
        vec![(1, (260, 130)), (2, (390, 40)), (3, (430, 100))]
    );
    assert_eq!(
        song.joined(0, 2, Some((260, 170))).placed(),
        vec![(1, (260, 140)), (3, (400, 130))]
    );
    assert_eq!(song.merge_plan(&[1, 2]), MOVES_HAND_PLACED_NOTE);
    let song = before_an_unstretchable_note();
    assert_eq!(
        song.placed(),
        vec![
            (1, (260, 130)),
            (2, (390, 40)),
            (3, (430, 100)),
            (4, (530, 40))
        ]
    );
    assert_eq!(
        song.joined(0, 2, Some((260, 170))).placed(),
        vec![(1, (260, 140)), (3, (400, 130)), (4, (530, 40))]
    );
    assert_eq!(song.merge_plan(&[1, 2]), MOVES_HAND_PLACED_NOTE);

    // 境界: 2 つ目の値の開始が 360 なら 3 つ目は 400 のままで結合でき、361 なら 1 フレーム動くので断る
    assert_merge(
        &before_the_end(530, 360, 100),
        &[(1, (260, 100)), (2, (360, 40)), (3, (400, 130))],
        &[1, 2],
        &[(1, (260, 140))],
        &[(1, (260, 140)), (3, (400, 130))],
    );
    let song = before_the_end(530, 361, 100);
    assert_eq!(
        song.placed(),
        vec![(1, (260, 101)), (2, (361, 40)), (3, (401, 129))]
    );
    assert_eq!(song.merge_plan(&[1, 2]), MOVES_HAND_PLACED_NOTE);
    // 終わりの間が 100 なら、3 つ目は値の位置にいる
    assert_merge(
        &before_the_end(630, 760, 100),
        &[(1, (260, 220)), (2, (480, 40)), (3, (520, 100))],
        &[1, 2],
        &[(1, (260, 260))],
        &[(1, (260, 220)), (3, (480, 100))],
    );
    // 3 つ目の値の長さがもとの長さなら、初めからもとの開始にいて、動かない
    assert_merge(
        &before_the_end(530, 760, 130),
        &[(1, (260, 100)), (2, (360, 40)), (3, (400, 130))],
        &[1, 2],
        &[(1, (260, 140))],
        &[(1, (260, 140)), (3, (400, 130))],
    );
    // 3 つ目の値を消せば結合できる
    let mut song = before_the_end(530, 760, 100);
    song.notes[2].timing.manual = None;
    let plan = song.merge_plan(&[1, 2]);
    assert!(matches!(plan, Some(MergePlan::Merge(..))), "{plan:?}");
}

#[test]
fn m5_a_run_without_hand_placed_notes_can_be_refused_too() {
    // 手で決めた音符につながらず、伸び縮みもしていない 2 つでも、まとめると最短の長さの合計が減り、後ろの
    // 手で決めた音符がもとの開始 610 まで戻れて、値の 410 から遠ざかる
    let song = hand_less_run_before_the_end();
    assert_eq!(
        song.placed(),
        vec![(1, (310, 200)), (2, (510, 40)), (3, (560, 151))]
    );
    for value in [None, Some((310, 240))] {
        assert_eq!(
            song.joined(0, 2, value).placed(),
            vec![(1, (310, 240)), (3, (610, 101))],
            "{value:?}"
        );
    }
    assert_eq!(song.merge_plan(&[1, 2]), MOVES_HAND_PLACED_NOTE);
    let mut song = hand_less_run_before_the_end();
    song.notes[2].timing.manual = None;
    assert_eq!(song.merge_plan(&[1, 2]), merge_of(&[1, 2], &[]));
}

#[test]
fn m5_a_hindered_run_refuses_the_whole_selection() {
    let selected = [1, 2, 3, 4];
    let song = two_runs_one_hindered();
    assert_eq!(
        song.placed(),
        vec![
            (1, (0, 100)),
            (2, (100, 100)),
            (3, (310, 200)),
            (4, (510, 40)),
            (5, (560, 151))
        ]
    );
    let plan = song.merge_plan(&[1, 2]);
    assert!(matches!(plan, Some(MergePlan::Merge(..))), "{plan:?}");
    assert_eq!(song.merge_plan(&[3, 4]), MOVES_HAND_PLACED_NOTE);
    assert_eq!(song.merge_plan(&selected), MOVES_HAND_PLACED_NOTE);
    let mut song = two_runs_one_hindered();
    song.notes[4].timing.manual = None;
    assert_eq!(song.merge_plan(&selected), merge_of(&selected, &[]));
}

#[test]
fn m5_a_selected_note_outside_the_runs_can_hinder_the_merge() {
    // R (3 つ目) は選ばれているが、前と間があるので、どの列にも入らない
    let song = hand_less_run_before_the_end();
    assert_eq!(song.merge_plan(&[1, 2, 3]), MOVES_HAND_PLACED_NOTE);
    let mut song = hand_less_run_before_the_end();
    song.notes[2].timing.manual = None;
    assert_eq!(song.merge_plan(&[1, 2, 3]), merge_of(&[1, 2, 3], &[]));
}

#[test]
fn m5_a_note_in_another_run_can_hinder_the_merge() {
    // R (3 つ目) は、後ろの 4 つ目との列の先頭でもある
    let song = hindering_note_heads_another_run();
    assert_eq!(
        song.placed(),
        vec![
            (1, (310, 200)),
            (2, (510, 40)),
            (3, (560, 151)),
            (4, (711, 40))
        ]
    );
    assert_eq!(song.merge_plan(&[1, 2, 3, 4]), MOVES_HAND_PLACED_NOTE);
    let mut song = hindering_note_heads_another_run();
    song.notes[2].timing.manual = None;
    assert_eq!(song.merge_plan(&[1, 2, 3, 4]), merge_of(&[1, 2, 3, 4], &[]));
}

#[test]
fn m5_a_merged_note_held_behind_at_a_fixed_song_end_is_refused() {
    let song = merged_note_held_at_song_end();
    assert_eq!(
        song.placed(),
        vec![(1, (5, 100)), (2, (105, 195)), (3, (300, 40))]
    );
    // まとめた値の開始は 105 だが、曲の終わりに固定された音符は、前の A のもとの終わり 200 より前に置けない
    assert_eq!(
        song.joined(1, 2, Some((105, 235))).placed(),
        vec![(1, (100, 100)), (2, (200, 140))]
    );
    assert_eq!(song.merge_plan(&[2, 3]), MOVES_HAND_PLACED_NOTE);
}

/// 結合の総当たりの、乱数の曲 (3〜5 音符)。
fn random_merge_song(random: &mut Random) -> Song {
    let count = random.pick(&[3, 4, 5]);
    let mut cursor: u64 = random.pick(&[0, 5, 80, 200]);
    let mut specs: Vec<Spec> = Vec::new();
    for _ in 0..count {
        let len: u64 = random.pick(&[40, 60, 100, 101, 130, 200, 300]);
        let manual = random.pick(&[false, true]).then(|| {
            let shift = random.pick(&[-200, -80, -20, 0, 20, 80, 200, 400]);
            let value = random.pick(&[len - 30, len - 1, len, len + 50, len + 200, 100]);
            (cursor as i64 + shift, value)
        });
        specs.push((cursor, cursor + len, manual));
        cursor += len + random.pick(&[0, 0, 0, 10, 11, 60]);
    }
    Song::new(cursor + random.pick(&[0, 0, 100]), &specs).varied(random)
}

/// テスト側で求める、結合の列の (先頭の識別子, 音符の数)。
fn runs_of(song: &Song, selected: &[u64]) -> Vec<(u64, usize)> {
    let mut runs: Vec<(u64, usize)> = Vec::new();
    let mut previous_end = None;
    for note in &song.notes {
        if !selected.contains(&note.id.0) {
            previous_end = None;
            continue;
        }
        match runs.last_mut() {
            Some((_, count)) if previous_end == Some(note.src.start) => *count += 1,
            _ => runs.push((note.id.0, 1)),
        }
        previous_end = Some(note.src.end);
    }
    runs.retain(|&(_, count)| count >= 2);
    runs
}

/// 「結合の例外」の R が、まとめた音符の前と後ろのどちらにあるか。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Front,
    Back,
}

/// まとめた版 `after` が、規則 4 (`Some(None)`) か「結合の例外」(`Some(Some(R の側))`) を満たすか。 `before` は
/// まとめる前の版、`head` はまとめた音符の識別子、`value` は規則 1 の端。
fn accepted(before: &Song, after: &Song, head: u64, value: Span) -> Option<Option<Side>> {
    let old: HashMap<u64, Span> = before.placed().into_iter().collect();
    let new = after.placed();
    let same = |&(id, span): &(u64, Span)| span == if id == head { value } else { old[&id] };
    if new.iter().all(same) {
        return Some(None);
    }
    let index = after.index(head);
    let (position, from, to, target) = after
        .notes
        .iter()
        .zip(&new)
        .enumerate()
        .filter(|(_, (note, _))| note.id.0 != head)
        .find_map(|(position, (note, &(id, (to, _))))| {
            let target = note.timing.manual?.start.0;
            let from = old[&id].0;
            (from != to).then_some((position, from, to, target))
        })?;
    // 値の位置の側へ動き、越えない
    if (to - from) * (target - to) < 0 {
        return None;
    }
    if position < index {
        return Some(Some(Side::Front));
    }
    (new[index].1.0 == value.0 && new[..index].iter().all(same)).then_some(Some(Side::Back))
}

/// テスト側の、1 つの列の判定の結果。
struct JudgedRun {
    /// 列に手で決めた音符があるか。
    hand_placed: bool,
    value: Option<Span>,
    side: Option<Side>,
}

/// テスト側の、結合の判定の結果。
struct Judgement {
    timings: Vec<(u64, Span)>,
    quantizes: Vec<(u64, Option<Span>)>,
    settled: Vec<(u64, Option<Span>)>,
    runs: Vec<JudgedRun>,
    song: Song,
}

/// 結合できない列。
struct Refused {
    /// 前の列までをまとめた版。
    before: Song,
    head: u64,
    count: usize,
}

/// テスト側の判定で、結合できない段。
enum Refusal {
    /// 自動の値の段。
    Quantize,
    /// 手の値の段。
    Manual(Box<Refused>),
}

/// まとめる前の版 `before` の、列の端を書いたまとめた音符の版と、その値。
fn joined_with_ends(refused: &Refused) -> (Song, Span) {
    let Refused {
        before,
        head,
        count,
    } = refused;
    let index = before.index(*head);
    let old = before.placed();
    let start = old[index].1.0;
    let (last_start, last_len) = old[index + count - 1].1;
    let value = (start, (last_start + last_len as i64 - start) as u64);
    (before.joined(index, *count, Some(value)), value)
}

/// 音符 `index` の出だしより後ろに、有声のフレームがない (伸ばせない)。
fn has_no_voiced_part(song: &Song, index: usize) -> bool {
    let src = song.notes[index].src;
    let hop = u64::from(song.frames.hop());
    (src.start.0 + 50..src.end.0)
        .all(|at| song.frames.class()[(at / hop) as usize] != FrameClass::Voiced)
}

/// 音符 `index` より前の音符を、もとの位置から左へは動かさず、最短以下の長さで詰めたときの、`index` の開始の
/// 下限。 長い間を 0 とし、長さも短めに見積もるので、design doc の「開始の下限」を超えない。
fn start_floor(song: &Song, index: usize) -> i64 {
    let (mut end, mut previous_src_end, mut hand_before) = (0, 0, false);
    for (position, note) in song.notes[..=index].iter().enumerate() {
        let gap = note.src.start.0 - previous_src_end;
        let continues = position > 0 && gap <= 10;
        hand_before &= continues;
        let floor = end + if continues { gap as i64 } else { 0 };
        if position == index {
            return floor;
        }
        let manual = note.timing.manual.is_some();
        let start = if manual || hand_before {
            floor
        } else {
            floor.max(note.src.start.0 as i64)
        };
        let len = note.src.end.0 - note.src.start.0;
        let shortest = if has_no_voiced_part(song, position) {
            len
        } else {
            len.min(100)
        };
        end = start + shortest as i64;
        previous_src_end = note.src.end.0;
        hand_before |= manual;
    }
    unreachable!("知っている音符")
}

/// 断る配置が 2 つ目の種類かを調べる。 まとめた音符から 0 フレームの曲の終わりまで、手で決めていない伸ばせない
/// 音符だけが続き (0 個を含む)、書く開始位置が開始の下限より前で置けない。
fn merged_note_is_held_behind(refused: &Refused) -> bool {
    let index = refused.before.index(refused.head);
    let (merged, value) = joined_with_ends(refused);
    let ends_at_song_end = merged
        .notes
        .last()
        .is_some_and(|last| last.src.end.0 == merged.source_len);
    let only_rigid_autos_follow = (index + 1..merged.notes.len()).all(|next| {
        merged.notes[next].src.start.0 - merged.notes[next - 1].src.end.0 <= 10
            && merged.notes[next].timing.manual.is_none()
            && has_no_voiced_part(&merged, next)
    });
    ends_at_song_end
        && only_rigid_autos_follow
        && value.0 < start_floor(&merged, index)
        && value.0 < merged.placed()[index].1.0
}

/// まとめる列の音符の手の値を消した版で結合できるか。 計画が返すかは、テスト側の判定と一致する。
#[track_caller]
fn mergeable_without_member_values(song: &Song, selected: &[u64], context: &str) -> bool {
    let mut song = song.clone();
    for (head, count) in runs_of(&song, selected) {
        let index = song.index(head);
        for note in &mut song.notes[index..index + count] {
            note.timing.manual = None;
        }
    }
    let mergeable = judge_merge(&song, selected).is_ok();
    let plan = song.merge_plan(selected);
    assert_eq!(
        matches!(plan, Some(MergePlan::Merge(..))),
        mergeable,
        "{context}"
    );
    mergeable
}

/// 断る配置の「結合の例外」の R (開始が動いた最も前の手で決めた音符) を調べる。 R が、まとめた音符より後ろの、
/// 終わりが動けない音符 (その音符から終わりの間が 0 の曲の終わりまで、つながるか短い間を挟む、手で決めていない
/// 伸ばせない音符だけが続く。 0 個を含む) で、もとの開始位置へ近づき値から遠ざかる、という形でなければ落ちる。 返り値は (R の識別子, 種類)。
#[track_caller]
fn refused_note(refused: &Refused, context: &str) -> (u64, &'static str) {
    let Refused { before, head, .. } = refused;
    let index = before.index(*head);
    let (merged, _) = joined_with_ends(refused);
    let new = merged.placed();
    let old: HashMap<u64, Span> = before.placed().into_iter().collect();
    let position = (0..merged.notes.len())
        .find(|&position| {
            let (id, (start, _)) = new[position];
            id != *head && merged.notes[position].timing.manual.is_some() && old[&id].0 != start
        })
        .unwrap_or_else(|| panic!("R がない: {context}"));
    assert!(position > index, "R がまとめた音符より前: {context}");
    let note = &merged.notes[position];
    let last = merged.notes.last().expect("音符");
    assert_eq!(merged.source_len, last.src.end.0, "終わりの間: {context}");
    let solver = merged.with_input(PlacementSolver::new).expect("解ける曲");
    for next in position + 1..merged.notes.len() {
        let after = &merged.notes[next];
        assert!(
            after.src.start.0 - merged.notes[next - 1].src.end.0 <= 10
                && after.timing.manual.is_none()
                && !solver.notes()[next].stretchable,
            "R の終わりが動ける: {context}"
        );
    }
    let kind = if position + 1 == merged.notes.len() {
        "結合できない (曲の終わり)"
    } else {
        "結合できない (伸ばせない音符の前)"
    };
    let (from, to) = (old[&note.id.0].0, new[position].1.0);
    let original = note.src.start.0 as i64;
    let target = note.timing.manual.expect("手で決めた音符").start.0;
    assert!(
        (original - to).abs() < (original - from).abs(),
        "もとの開始へ近づかない: {context}"
    );
    assert!(
        (target - to).abs() > (target - from).abs(),
        "値から遠ざからない: {context}"
    );
    (note.id.0, kind)
}

/// 断る配置の R の値を、結合できるようになるまで順に消す。 返り値は消した数。 R は手の値を持つ音符なので、
/// 消すたびに手の値を持つ音符が 1 つ減り、必ず終わる。
#[track_caller]
fn clear_until_mergeable(song: &Song, selected: &[u64], context: &str) -> usize {
    let mut song = song.clone();
    let mut cleared = 0;
    while let Err(Refusal::Manual(refused)) = judge_merge(&song, selected) {
        assert_eq!(
            song.merge_plan(selected),
            MOVES_HAND_PLACED_NOTE,
            "{context}、消した数 {cleared}"
        );
        let (id, _) = refused_note(&refused, context);
        let index = song.index(id);
        let value = song.notes[index].timing.manual.take();
        assert!(value.is_some(), "R に値がない: {context}");
        cleared += 1;
    }
    assert!(
        matches!(song.merge_plan(selected), Some(MergePlan::Merge(..))),
        "R の値を消しても結合できない: {context}、消した数 {cleared}"
    );
    cleared
}

/// design doc の自動の値の段を、列を前から 1 つずつ当てる。 返り値は (列の先頭の識別子, 書く自動の値) で、
/// 自動の値がどの音符にもなければ空。 端を保てない列があれば `None`。
fn judge_quantizes(song: &Song, selected: &[u64]) -> Option<Vec<(u64, Option<Span>)>> {
    let mut quantizes = Vec::new();
    if !song.has_quantize() {
        return Some(quantizes);
    }
    let mut current = song.clone();
    for (head, count) in runs_of(song, selected) {
        let index = current.index(head);
        let mut expected = current.quantized_spans();
        let start = expected[index].0;
        let (last_start, last_len) = expected[index + count - 1];
        let union = (start, (last_start + last_len as i64 - start) as u64);
        let value = quantize_value(
            union,
            current.src(index).0,
            current.src(index + count - 1).1,
        );
        let merged = current
            .joined(index, count, None)
            .quantized(&[(head, value)]);
        expected.splice(index..index + count, [union]);
        if merged.quantized_spans() != expected {
            return None;
        }
        quantizes.push((head, value));
        current = merged;
    }
    Some(quantizes)
}

/// design doc の自動の値の段をすべての列に当ててから、規則 1〜4 と「結合の例外」を、列を前から 1 つずつ当てる。
/// 列がなければ `Ok(None)`。 結合できなければ `Err` で返す。
fn judge_merge(song: &Song, selected: &[u64]) -> Result<Option<Judgement>, Refusal> {
    let runs = runs_of(song, selected);
    if runs.is_empty() {
        return Ok(None);
    }
    let quantizes = judge_quantizes(song, selected).ok_or(Refusal::Quantize)?;
    let joined = |current: &Song, head: u64, count: usize, manual: Option<Span>| {
        let quantize = quantizes.iter().find(|&&(id, _)| id == head);
        current
            .joined(current.index(head), count, manual)
            .quantized(&[(head, quantize.and_then(|&(_, value)| value))])
    };
    let hand = |note: &Note| note.timing.manual.is_some();
    let any_hand_placed = song.notes.iter().any(hand);
    // 列の音符のほかの値は、操作の前の版で P1 に合わせる
    let members: Vec<u64> = runs
        .iter()
        .flat_map(|&(head, count)| {
            let index = song.index(head);
            song.notes[index..index + count]
                .iter()
                .map(|note| note.id.0)
        })
        .collect();
    let settled = judge_settled(song, &members);
    let mut judgement = Judgement {
        timings: Vec::new(),
        quantizes: quantizes.clone(),
        runs: Vec::new(),
        song: song.clone().quantized(&settled),
        settled,
    };
    for (head, count) in runs {
        let current = judgement.song.clone();
        let index = current.index(head);
        if !any_hand_placed {
            judgement.song = joined(&current, head, count, None);
            continue;
        }
        let placed = current.placed();
        let start = placed[index].1.0;
        let (last_start, last_len) = placed[index + count - 1].1;
        let value = (start, (last_start + last_len as i64 - start) as u64);
        let hand_placed = current.notes[index..index + count].iter().any(hand);
        let plain = (!hand_placed).then(|| joined(&current, head, count, None));
        let unwritten = plain.and_then(|plain| {
            accepted(&current, &plain, head, value).map(|side| (None, side, plain))
        });
        let (value, side, merged) = match unwritten {
            Some(result) => result,
            None => {
                let merged = joined(&current, head, count, Some(value));
                let Some(side) = accepted(&current, &merged, head, value) else {
                    return Err(Refusal::Manual(Box::new(Refused {
                        before: current,
                        head,
                        count,
                    })));
                };
                (Some(value), side, merged)
            }
        };
        judgement.timings.extend(value.map(|value| (head, value)));
        judgement.runs.push(JudgedRun {
            hand_placed,
            value,
            side,
        });
        judgement.song = merged;
    }
    Ok(Some(judgement))
}

/// 前の手で決めた音符が値の位置にいない配置の種類。 [列に手なし, 列に手あり] × [つながる, 短い間, 長い間, 1 つ挟む]。
const FRONT_KINDS: [[&str; 4]; 2] = [
    [
        "前 (列に手なし): つながる",
        "前 (列に手なし): 短い間",
        "前 (列に手なし): 長い間",
        "前 (列に手なし): 1 つ挟む",
    ],
    [
        "前 (列に手あり): つながる",
        "前 (列に手あり): 短い間",
        "前 (列に手あり): 長い間",
        "前 (列に手あり): 1 つ挟む",
    ],
];

/// 後ろの手で決めた音符が、値の位置から送られている配置の種類。 [つながる, 短い間, 長い間, 1 つ挟む]。
const BACK_KINDS: [&str; 4] = [
    "後ろ: つながる",
    "後ろ: 短い間",
    "後ろ: 長い間",
    "後ろ: 1 つ挟む",
];

/// 曲と選択が当てはまる、M5 の「境界の位置」。
fn boundary_kinds(song: &Song, selected: &[u64]) -> Vec<&'static str> {
    let runs = runs_of(song, selected);
    let placed = song.placed();
    let len = song.notes.len();
    let hand = |index: usize| song.notes[index].timing.manual.is_some();
    let value_start = |index: usize| song.notes[index].timing.manual.map(|span| span.start.0);
    let off = |index: usize| value_start(index).is_some_and(|start| start != placed[index].1.0);
    let sent = |index: usize| value_start(index).is_some_and(|start| start < placed[index].1.0);
    // `left` とその次の音符の間の種類
    let gap = |left: usize| match song.notes[left + 1].src.start.0 - song.notes[left].src.end.0 {
        0 => 0,
        1..=10 => 1,
        _ => 2,
    };
    let solver = song.with_input(PlacementSolver::new).expect("解ける曲");
    let phrases = song.phrase_ids();
    let mut kinds = Vec::new();
    if runs.len() >= 2 {
        kinds.push("列が 2 つ");
    }
    for (head, count) in runs {
        let first = song.index(head);
        let last = first + count - 1;
        let has_hand = (first..=last).any(hand);
        if solver.notes()[first..=last]
            .iter()
            .any(|note| !note.stretchable)
        {
            kinds.push("伸ばせない音符を含む列");
        }
        let head_phrase = phrases.iter().find(|phrase| phrase.contains(&head));
        if !head_phrase.is_some_and(|phrase| phrase.contains(&song.notes[last].id.0)) {
            kinds.push("列がフレーズをまたぐ");
        }
        if song.notes[first..=last].iter().any(|note| {
            let inside =
                |&(start, _): &(u64, u64)| note.src.start.0 <= start && start < note.src.end.0;
            song.unvoiced.iter().any(inside)
        }) {
            kinds.push("列の音符に無声の部分がある");
        }
        let back = (last + 1..len).find(|&index| sent(index));
        if let Some(back) = back {
            if back == last + 1 {
                kinds.push(BACK_KINDS[gap(last)]);
            } else if back == last + 2 && !hand(last + 1) {
                kinds.push(BACK_KINDS[3]);
            }
            if (back + 1..len).any(sent) {
                kinds.push("後ろ: その後ろにも送られた音符");
            }
        }
        let front = (0..first).rev().find(|&index| off(index));
        if let Some(front) = front {
            if front + 1 == first {
                kinds.push(FRONT_KINDS[usize::from(has_hand)][gap(front)]);
            } else if front + 2 == first && !hand(first - 1) {
                kinds.push(FRONT_KINDS[usize::from(has_hand)][3]);
            }
        }
        if front.is_some() && back.is_some() {
            kinds.push("前後の両方");
        }
        if !has_hand && first > 0 && hand(first - 1) && last + 1 < len && hand(last + 1) {
            kinds.push("列に手がなく両隣が手");
        }
    }
    kinds
}

#[test]
fn m5_exhaustive() {
    let mut random = Random(0x0FED_CBA9_8765_4321);
    let mut songs = fixed_songs();
    songs.extend(merge_songs());
    songs.extend((0..250).map(|_| random_merge_song(&mut random)));
    let results = [
        "値を書く (列に手あり)",
        "値を書く (列に手なし)",
        "値を書かない",
        "例外 (R が前)",
        "例外 (R が後ろ)",
        "列がない",
    ];
    let mut counts: BTreeMap<&str, usize> = FRONT_KINDS
        .iter()
        .flatten()
        .chain(&BACK_KINDS)
        .chain(&results)
        .chain(&[
            "後ろ: その後ろにも送られた音符",
            "前後の両方",
            "伸ばせない音符を含む列",
            "列に手がなく両隣が手",
            "列が 2 つ",
            "列がフレーズをまたぐ",
            "列の音符に無声の部分がある",
            "結合できない (曲の終わり)",
            "結合できない (伸ばせない音符の前)",
            "結合できない (まとめた音符が曲の終わりに固定)",
            "結合できない (手で決めた音符がない列)",
        ])
        .map(|&kind| (kind, 0))
        .collect();
    let mut count = |kind: &'static str| *counts.get_mut(kind).expect("知っている種類") += 1;
    // 2 つ目の種類のうち、列の手の値を消すと結合できるもの・できないもの
    let mut cleared_members = (0, 0);

    for (number, song) in songs.iter().enumerate() {
        let m0 = song.time_map();
        let ids: Vec<u64> = song.notes.iter().map(|note| note.id.0).collect();
        // すべての選び方 (続きの選択と、2 列の選択を含む)
        for mask in 1u32..1 << ids.len() {
            let selected: Vec<u64> = (0..ids.len())
                .filter(|bit| mask >> bit & 1 == 1)
                .map(|bit| ids[bit])
                .collect();
            let context = || format!("曲 {number} {:?}、選択 {selected:?}", song.contents());
            let plan = song.merge_plan_from(&m0, &selected);
            let judged = match judge_merge(song, &selected) {
                Ok(judged) => judged,
                Err(Refusal::Quantize) => unreachable!("自動の値のない曲"),
                Err(Refusal::Manual(refused)) => {
                    assert_eq!(plan, MOVES_HAND_PLACED_NOTE, "{}", context());
                    let index = refused.before.index(refused.head);
                    let members = &refused.before.notes[index..index + refused.count];
                    if members.iter().all(|note| note.timing.manual.is_none()) {
                        count("結合できない (手で決めた音符がない列)");
                    }
                    if merged_note_is_held_behind(&refused) {
                        count("結合できない (まとめた音符が曲の終わりに固定)");
                        if mergeable_without_member_values(song, &selected, &context()) {
                            cleared_members.0 += 1;
                        } else {
                            cleared_members.1 += 1;
                        }
                    } else {
                        let (_, kind) = refused_note(&refused, &context());
                        count(kind);
                        // 曲の終わりに届く R は 1 つだけなので、1 つ消せば結合できる
                        assert_eq!(
                            clear_until_mergeable(song, &selected, &context()),
                            1,
                            "{}",
                            context()
                        );
                    }
                    continue;
                }
            };
            let Some(judged) = judged else {
                assert_eq!(plan, None, "{}", context());
                count("列がない");
                continue;
            };
            assert_eq!(plan, merge_of(&selected, &judged.timings), "{}", context());
            let applied = song.applied(&selected, &judged.timings);
            assert_eq!(applied.contents(), judged.song.contents(), "{}", context());
            assert_eq!(applied.placed(), judged.song.placed(), "{}", context());
            assert_eq!(
                applied.phrase_ids(),
                judged.song.phrase_ids(),
                "{}",
                context()
            );
            let contents = applied.contents();
            for note in song.contents() {
                if !selected.contains(&note.0) {
                    assert!(contents.contains(&note), "{}", context());
                }
            }
            for kind in boundary_kinds(song, &selected) {
                count(kind);
            }
            for run in &judged.runs {
                count(match (run.value, run.hand_placed) {
                    (Some(_), true) => "値を書く (列に手あり)",
                    (Some(_), false) => "値を書く (列に手なし)",
                    (None, _) => "値を書かない",
                });
                match run.side {
                    Some(Side::Front) => count("例外 (R が前)"),
                    Some(Side::Back) => count("例外 (R が後ろ)"),
                    None => {}
                }
            }
        }
    }
    eprintln!("曲 {}、内訳 {counts:#?}", songs.len());
    eprintln!("曲の終わりに固定で、列の手の値を消すと (できる, できない) = {cleared_members:?}");
    let refusals = [
        "結合できない (曲の終わり)",
        "結合できない (伸ばせない音符の前)",
        "結合できない (まとめた音符が曲の終わりに固定)",
        "結合できない (手で決めた音符がない列)",
    ]
    .map(|kind| counts[kind]);
    assert!(
        refusals.iter().all(|&count| count > 0),
        "出なかった結合できない種類: {refusals:?}"
    );
    assert_eq!(
        cleared_members.1, 0,
        "まとめた手で決めた音符の値をすべて消しても結合できない"
    );
    let missing: Vec<_> = counts.iter().filter(|(_, count)| **count == 0).collect();
    assert!(missing.is_empty(), "出なかった種類: {missing:?}");
}

// ---- M4 (結合) ----

#[test]
fn m4_merge_without_hand_placed_notes_writes_nothing() {
    let song = Song::new(3000, &[(1000, 1300, None), (1300, 1600, None)]);
    assert_eq!(song.merge_plan(&[1, 2]), merge_of(&[1, 2], &[]));
    // 解析のフレームの値がなくても使える
    let analysis = song.analysis();
    let plain = Command::MergeNotes {
        track: T1,
        notes: vec![NoteId(1), NoteId(2)],
        timings: Vec::new(),
        quantizes: Vec::new(),
        settled: Vec::new(),
    };
    assert_eq!(
        plan_merge(T1, &analysis, None, &[NoteId(1), NoteId(2)]),
        Some(MergeDecision::Merge(plain))
    );
    assert_eq!(plan_merge(T1, &analysis, None, &[NoteId(1)]), None);
}

#[test]
fn m4_merge_away_from_hand_placed_notes_writes_nothing() {
    let song = Song::new(
        3000,
        &[
            (1000, 1300, None),
            (1300, 1600, None),
            (2000, 2300, Some((2100, 300))),
        ],
    );
    assert_merge(
        &song,
        &[(1, (1000, 300)), (2, (1300, 300)), (3, (2100, 300))],
        &[1, 2],
        &[],
        &[(1, (1000, 600)), (3, (2100, 300))],
    );
}

// ---- M8・M9 (結合。 `Session` を通す) ----

#[test]
fn m8_undo_and_redo_restore_a_merge() {
    let tmp = TempDir::new("merge-plan-undo");
    let mut rig = Rig::new(&tmp);
    rig.show(phrases_with(|note| note));
    let track = rig.loaded.track;
    let session = &mut rig.loaded.session;
    // 音符 4 ([24000, 28800)) を 480 後ろへ動かすと、音符 3 が 480 伸びる
    let plan = session.plan_timing(track, &[NoteId(4)], TimingEdit::Move);
    let step = plan.expect("計画").step(480);
    assert!(session.apply(step.command.expect("コマンド")));
    let before = snapshot(session, track);
    assert_eq!(before[2], (3, None, (19_200, 5_280)));
    assert_eq!(before[3], (4, Some((24_480, 4_800)), (24_480, 4_800)));

    let selected = [1, 2, 3, 4].map(NoteId);
    let decision = session.plan_merge(track, &selected);
    let Some(MergeDecision::Merge(command)) = decision else {
        panic!("結合できない: {decision:?}");
    };
    assert!(session.apply(command));
    let after = snapshot(session, track);
    assert_eq!(
        after,
        vec![
            (1, None, (4_800, 9_600)),
            (3, Some((19_200, 10_080)), (19_200, 10_080)),
            before[4],
            before[5],
        ]
    );

    assert!(session.undo());
    assert_eq!(snapshot(session, track), before);
    assert!(session.redo());
    assert_eq!(snapshot(session, track), after);
}

#[test]
fn m9_merge_needs_frames_only_with_hand_placed_notes() {
    let tmp = TempDir::new("merge-plan-frames");
    let mut rig = Rig::new(&tmp);
    let track = rig.loaded.track;
    let notes = [3, 4].map(NoteId);
    let merge = |notes: [u64; 2], timings: &[(u64, Span)]| Command::MergeNotes {
        track,
        notes: notes.map(NoteId).to_vec(),
        timings: timings
            .iter()
            .map(|&(id, span)| (NoteId(id), output_span(span)))
            .collect(),
        quantizes: Vec::new(),
        settled: Vec::new(),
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
    let merged = rig.loaded.session.plan_merge(track, &notes);
    assert_eq!(merged, Some(MergeDecision::Merge(merge([3, 4], &[]))));
    rig.show_analysis(missing, hand_placed());
    assert_eq!(rig.loaded.session.plan_merge(track, &notes), None);
    rig.show(hand_placed());
    let merged = rig.loaded.session.plan_merge(track, &notes);
    assert_eq!(merged, Some(MergeDecision::Merge(merge([3, 4], &[]))));
    let merged = rig.loaded.session.plan_merge(track, &[1, 2].map(NoteId));
    let expected = merge([1, 2], &[(1, (4_800, 9_600))]);
    assert_eq!(merged, Some(MergeDecision::Merge(expected)));

    // 列がない選択、知らないトラック、歌ってみたボーカルでないトラック
    let session = &mut rig.loaded.session;
    assert_eq!(session.plan_merge(track, &[2, 3].map(NoteId)), None);
    assert_eq!(session.plan_merge(TrackId(99), &notes), None);
    assert!(session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source: rig.source,
        name: "k".to_string(),
    }));
    let karaoke = session.document().tracks()[1].id;
    assert_eq!(session.plan_merge(karaoke, &notes), None);
}

// ---- f138: 自動の値を持つ音符の分割と結合 ----

/// 間が 100 の A・B・C の B に、自動の値 (開始 1420、長さ 300) を持たせた曲。
fn quantized_b() -> Song {
    Song::new(
        3000,
        &[(1000, 1300, None), (1400, 1700, None), (1800, 2100, None)],
    )
    .quantized(&[(2, Some((1420, 300)))])
}

/// 手の値のない曲。
#[track_caller]
fn assert_no_manual(song: &Song) {
    let manual = song.notes.iter().find(|note| note.timing.manual.is_some());
    assert!(manual.is_none(), "手の値が付いた: {manual:?}");
}

#[test]
fn u1_splitting_a_quantized_note_keeps_every_end_and_writes_no_manual() {
    let song = quantized_b();
    assert_eq!(
        song.quantized_spans(),
        vec![(1000, 300), (1420, 300), (1800, 300)]
    );
    assert_eq!(song.splittable(2), vec![(1401, 1699)]);
    // (分ける位置, 境)。 中ほどと、分割できる範囲の両端
    for (at, boundary) in [(1550, 1570), (1401, 1421), (1699, 1719)] {
        assert_eq!(
            song.time_map().output_at(at as f64).round(),
            boundary as f64
        );
        let front = (1420, (boundary - 1420) as u64);
        let back = (boundary, (1720 - boundary) as u64);
        assert_eq!(
            song.split_plan(2, at),
            Some(SplitPlan {
                timings: None,
                quantizes: Some([Some(front), Some(back)]),
                settled: Vec::new(),
            }),
            "位置 {at}"
        );
        let split = song
            .split(2, at, None)
            .quantized(&[(2, Some(front)), (NEW, Some(back))]);
        assert_eq!(
            split.spans(),
            vec![(1000, 300), front, back, (1800, 300)],
            "位置 {at}"
        );
    }
}

/// 自動の値だけの曲の音符 1・2 を結合し、書く自動の値と、適用した版の端を確かめる。
#[track_caller]
fn assert_quantized_merge(song: &Song, before: &[(u64, Span)], value: Span, after: &[(u64, Span)]) {
    assert_eq!(song.placed(), before, "前の配置");
    let quantizes = [(1, Some(value))];
    assert_eq!(
        song.merge_plan(&[1, 2]),
        merge_of_quantized(&[1, 2], &[], &quantizes),
        "計画"
    );
    let applied = song.applied_quantized(&[1, 2], &[], &quantizes);
    assert_eq!(applied.placed(), after, "適用した版");
    assert_no_manual(&applied);
}

/// くっつく A・B と、長い間の後ろの C。
fn glued_pair() -> Song {
    Song::new(
        3000,
        &[(1000, 1300, None), (1300, 1600, None), (1800, 2100, None)],
    )
}

#[test]
fn u2_merging_quantized_and_plain_notes_keeps_the_outer_ends() {
    // 先頭だけが自動の値を持つ。 A は後ろへ送られて 250 になる
    assert_quantized_merge(
        &glued_pair().quantized(&[(1, Some((1050, 300)))]),
        &[(1, (1050, 250)), (2, (1300, 300)), (3, (1800, 300))],
        (1050, 550),
        &[(1, (1050, 550)), (3, (1800, 300))],
    );
    // 末尾だけが自動の値を持つ。 A は 340 に伸びる
    let tail = glued_pair().quantized(&[(2, Some((1340, 300)))]);
    let before = [(1, (1000, 340)), (2, (1340, 300)), (3, (1800, 300))];
    let after = [(1, (1000, 640)), (3, (1800, 300))];
    assert_quantized_merge(&tail, &before, (1000, 640), &after);
    // 2 つのフレーズにまたがる列
    let mut across = tail;
    across.breaks = vec![2];
    assert_eq!(across.analysis().phrases.len(), 2);
    assert_quantized_merge(&across, &before, (1000, 640), &after);
    let applied = across.applied_quantized(&[1, 2], &[], &[(1, Some((1000, 640)))]);
    assert_eq!(applied.analysis().phrases.len(), 1);
}

#[test]
fn u3_a_note_stretched_by_a_quantized_neighbor_gets_a_quantize() {
    // A と B は自動の値を持たず、後ろの C の自動の値の開始が B の長さを決める
    let song = |start: i64| {
        Song::new(
            3000,
            &[(1000, 1300, None), (1300, 1600, None), (1600, 1900, None)],
        )
        .quantized(&[(3, Some((start, 299)))])
    };
    // (C の開始, B を 1450 で分けた後ろの値, A と B をまとめた値)。 伸び縮みが 0 と 1 フレーム
    for (start, back, merged) in [
        (1600, None, None),
        (1601, Some((1450, 151)), Some((1000, 601))),
    ] {
        let song = song(start);
        let len = (start - 1300) as u64;
        assert_eq!(
            song.spans(),
            vec![(1000, 300), (1300, len), (start, 299)],
            "C の開始 {start}"
        );
        let values = [None, back];
        assert_eq!(
            song.split_plan(2, 1450),
            Some(SplitPlan {
                timings: None,
                quantizes: Some(values),
                settled: Vec::new(),
            }),
            "C の開始 {start}"
        );
        let split = song
            .split(2, 1450, None)
            .quantized(&[(2, values[0]), (NEW, values[1])]);
        assert_eq!(
            split.spans(),
            vec![(1000, 300), (1300, 150), (1450, len - 150), (start, 299)],
            "C の開始 {start}"
        );
        let quantizes = [(1, merged)];
        assert_eq!(
            song.merge_plan(&[1, 2]),
            merge_of_quantized(&[1, 2], &[], &quantizes),
            "C の開始 {start}"
        );
        assert_eq!(
            song.applied_quantized(&[1, 2], &[], &quantizes).spans(),
            vec![(1000, (start - 1000) as u64), (start, 299)],
            "C の開始 {start}"
        );
    }
}

impl Song {
    /// すべての音符の手の値を消した曲 (「タイミングを元に戻す」)。
    pub(crate) fn without_manuals(mut self) -> Song {
        for note in &mut self.notes {
            note.timing.manual = None;
        }
        self
    }
}

/// くっつく B・C・D。 B と D は手の値を持ち、D は値の 1500 に置けず 1550 にいる。 B は自動の値も持つ。
pub(crate) fn both_layers() -> Song {
    back_glued().quantized(&[(1, Some((1020, 300)))])
}

#[test]
fn u4_both_layers_are_kept_and_resetting_the_timing_returns_to_p1() {
    let song = both_layers();
    assert_eq!(
        song.quantized_spans(),
        vec![(1020, 280), (1300, 300), (1600, 300)]
    );
    assert_eq!(
        song.placed(),
        vec![(1, (1350, 100)), (2, (1450, 100)), (3, (1550, 300))]
    );

    // 結合: 手の値は f120 の決まり (まとめた音符の端) で、自動の値は P1 の端
    let timings = [(1, (1350, 200))];
    let quantizes = [(1, Some((1020, 580)))];
    assert_eq!(
        song.merge_plan(&[1, 2]),
        merge_of_quantized(&[1, 2], &timings, &quantizes)
    );
    let merged = song.applied_quantized(&[1, 2], &timings, &quantizes);
    assert_eq!(merged.placed(), vec![(1, (1350, 150)), (3, (1500, 300))]);
    assert_eq!(
        merged.without_manuals().spans(),
        vec![(1020, 580), (1600, 300)]
    );

    // 分割: 値の位置に置けずにいる D 自身と、両方の値を持つ A と、A の手の値のために縮んだ B
    let stretched = Song::new(3000, &[(1000, 1300, Some((1050, 300))), (1300, 1600, None)])
        .quantized(&[(1, Some((1020, 300)))]);
    assert_eq!(stretched.quantized_spans(), vec![(1020, 280), (1300, 300)]);
    assert_eq!(stretched.spans(), vec![(1050, 300), (1350, 250)]);
    for (song, id, at) in [
        (&song, 3, 1750),
        (&stretched, 1, 1150),
        (&stretched, 2, 1450),
    ] {
        let m0 = song.time_map();
        let plan = direct(song, &m0, id, at).expect("分けられる位置");
        let values = plan.quantizes.expect("自動の値");
        let timings = plan.timings.expect("手の値を書く");
        assert_eq!(song.split_plan(id, at), Some(plan.clone()), "音符 {id}");

        let split = song
            .split(id, at, Some(timings))
            .quantized(&[(id, values[0]), (NEW, values[1])]);
        let q0 = song.with_input(resolve_quantized_time_map);
        let mut expected = spans_of(&q0);
        let index = song.index(id);
        let (start, len) = expected[index];
        let boundary = q0.output_at(at as f64).round() as i64;
        expected.splice(
            index..=index,
            [
                (start, (boundary - start) as u64),
                (boundary, (start + len as i64 - boundary) as u64),
            ],
        );
        assert_eq!(split.without_manuals().spans(), expected, "音符 {id}");
    }
}

/// 自動の値を、長さも含めて乱数で足した曲。
pub(crate) fn with_random_quantizes(mut song: Song, random: &mut Random) -> Song {
    for note in &mut song.notes {
        if random.pick(&[false, true]) {
            let len = note.src.end.0 - note.src.start.0;
            let shift = random.pick(&[-80, -20, -1, 0, 1, 20, 80]);
            let value = random.pick(&[len, len, len, len - 30, len + 1, len + 50]);
            let start = note.src.start.0 as i64 + shift;
            note.timing.quantize = Some(output_span((start, value)));
        }
    }
    song
}

/// 自動の値を P1 の位置に書き直した曲 (補正が値を書いた版の状態)。
pub(crate) fn settled(mut song: Song) -> Song {
    for (id, value) in song.with_input(settle_quantizes) {
        let index = song.index(id.0);
        song.notes[index].timing.quantize = value;
    }
    song
}

#[test]
fn u6_every_boundary_and_run_matches_the_direct_check_with_quantizes() {
    let mut random = Random(0x1357_9BDF_0246_8ACE);
    // (曲, 分割も調べるか)
    let mut songs = fixed_songs();
    songs.extend(merge_songs());
    songs.extend((0..30).map(|_| random_song(&mut random)));
    songs.extend((0..150).map(|_| random_merge_song(&mut random)));
    let mut songs: Vec<(Song, bool)> = songs.into_iter().map(|song| (song, true)).collect();
    // 手で組んだ結合の曲は手の値の段で失敗する配置が多いので、自動の値を変えて、結合だけをもう何回か調べる
    for _ in 0..5 {
        songs.extend(merge_songs().into_iter().map(|song| (song, false)));
    }
    // 添字は [収め直していない, 収め直した]
    let mut variants = Vec::new();
    for (song, splits_too) in songs {
        let song = with_random_quantizes(song, &mut random);
        if !song.has_quantize() {
            continue;
        }
        variants.push((1, splits_too, settled(song.clone())));
        variants.push((0, splits_too, song));
    }

    // 分割の (できる, 自動の値の段で失敗, 手の値の段で失敗)
    let mut splits = [0, 0, 0];
    // 結合の (できる, 自動の値の段で失敗, 手の値の段で失敗)。 [収め直していない, 収め直した]
    let mut merges = [[0, 0, 0], [0, 0, 0]];
    for (number, (is_settled, splits_too, song)) in variants.iter().enumerate() {
        let m0 = song.time_map();
        for note in song.notes.iter().filter(|_| *splits_too) {
            for at in note.src.start.0..=note.src.end.0 {
                let expected = direct(song, &m0, note.id.0, at);
                assert_eq!(
                    song.split_plan_from(&m0, note.id.0, at),
                    expected.clone().ok(),
                    "版 {number} {:?}、音符 {}、位置 {at}",
                    song.contents(),
                    note.id.0
                );
                match expected {
                    Ok(plan) => {
                        assert_starts_settled(&song.applied_split(note.id.0, at, &plan));
                        splits[0] += 1;
                    }
                    Err(Stage::Quantize) => splits[1] += 1,
                    Err(Stage::Manual) => splits[2] += 1,
                    Err(Stage::Range) => {}
                }
            }
        }

        let ids: Vec<u64> = song.notes.iter().map(|note| note.id.0).collect();
        for mask in 1u32..1 << ids.len() {
            let selected: Vec<u64> = (0..ids.len())
                .filter(|bit| mask >> bit & 1 == 1)
                .map(|bit| ids[bit])
                .collect();
            let context = || format!("版 {number} {:?}、選択 {selected:?}", song.contents());
            let plan = song.merge_plan_from(&m0, &selected);
            match judge_merge(song, &selected) {
                Ok(None) => assert_eq!(plan, None, "{}", context()),
                Ok(Some(judged)) => {
                    let expected = merge_of_settled(
                        &selected,
                        &judged.timings,
                        &judged.quantizes,
                        &judged.settled,
                    );
                    assert_eq!(plan, expected, "{}", context());
                    let applied = song.applied_settled(
                        &selected,
                        &judged.timings,
                        &judged.quantizes,
                        &judged.settled,
                    );
                    assert_starts_settled(&applied);
                    assert_eq!(applied.contents(), judged.song.contents(), "{}", context());
                    assert_eq!(applied.placed(), judged.song.placed(), "{}", context());
                    merges[*is_settled][0] += 1;
                }
                Err(Refusal::Quantize) => {
                    assert_eq!(plan, None, "{}", context());
                    merges[*is_settled][1] += 1;
                }
                Err(Refusal::Manual(_)) => {
                    assert_eq!(plan, MOVES_HAND_PLACED_NOTE, "{}", context());
                    merges[*is_settled][2] += 1;
                }
            }
        }
    }
    eprintln!(
        "版 {}、分割 {splits:?}、結合 (収め直していない, 収め直した) {merges:?}",
        variants.len()
    );
    assert!(
        splits.iter().all(|&count| count > 500),
        "分割の総当たりが偏っている: {splits:?}"
    );
    let total = |kind: usize| merges[0][kind] + merges[1][kind];
    assert!(
        total(0) > 500 && total(1) > 50 && total(2) > 100,
        "結合の総当たりが偏っている: {merges:?}"
    );
}

#[test]
fn u6_merging_into_a_last_note_that_cannot_keep_its_start_is_refused() {
    // くっつく A・B の後ろの B がトラックの最後の音符で、A の自動の値は開始を `shift` 遅らせる。 まとめた音符は
    // 最後の音符になり、長さがもとより `shift` 短い。 最後の音符は後ろへ動かすために縮めないので、曲の終わりとの間が
    // G (10) より `shift` だけ広くないと、P1 の開始を保てない。 間が 0 フレームなら終わりが固定で、保てる
    for (source_len, shift, merged) in [
        (700, 1, true),
        (701, 1, false),
        (710, 1, false),
        (711, 1, true),
        (720, 10, true),
        (720, 11, false),
    ] {
        let start = 100 + shift;
        let len = (600 - shift) as u64;
        let song = Song::new(source_len, &[(100, 400, None), (400, 700, None)])
            .quantized(&[(1, Some((start, 300)))]);
        let context = format!("音源の長さ {source_len}、ずれ {shift}");
        assert_eq!(
            song.quantized_spans(),
            vec![(start, (300 - shift) as u64), (400, 300)],
            "{context}"
        );
        let expected = merged
            .then(|| merge_of_quantized(&[1, 2], &[], &[(1, Some((start, len)))]))
            .flatten();
        assert_eq!(song.merge_plan(&[1, 2]), expected, "{context}");
    }
}

#[test]
fn u6_a_later_run_failing_the_quantize_stage_wins_over_the_hand_placed_refusal() {
    // 列 [1, 2] は手の値の段で、後ろの列 [3, 4] は自動の値の段で断られる。 両方を選ぶと、手の値の理由の文は出さない
    let song = Song::new(
        401,
        &[
            (0, 60, None),
            (60, 100, Some((460, 151))),
            (111, 151, None),
            (151, 191, None),
            (201, 401, Some((601, 151))),
        ],
    )
    .quantized(&[
        (1, Some((80, 60))),
        (3, Some((311, 40))),
        (5, Some((281, 200))),
    ]);
    assert!(judge_quantizes(&song, &[1, 2]).is_some());
    assert!(judge_quantizes(&song, &[1, 2, 3, 4]).is_none());
    assert_eq!(song.merge_plan(&[1, 2]), MOVES_HAND_PLACED_NOTE);
    assert_eq!(song.merge_plan(&[1, 2, 3, 4]), None);
}

#[test]
fn u7_split_and_merge_need_frames_when_any_note_has_a_quantize() {
    let tmp = TempDir::new("quantized-plan-frames");
    let mut rig = Rig::new(&tmp);
    let track = rig.loaded.track;
    let at = SourceFrame(26_400);
    let notes = [3, 4].map(NoteId);
    let split = |quantizes, settled| Command::SplitNote {
        track,
        note: NoteId(4),
        at,
        timings: None,
        quantizes,
        settled,
    };
    let merge = |quantizes: Vec<(NoteId, Option<OutputSpan>)>, settled| {
        Some(MergeDecision::Merge(Command::MergeNotes {
            track,
            notes: notes.to_vec(),
            timings: Vec::new(),
            quantizes,
            settled,
        }))
    };
    // 音符 1 だけ、`src` と同じ自動の値を持つ
    let quantized = || {
        phrases_with(|mut note| {
            if note.id == NoteId(1) {
                note.timing.quantize = Some(note.timing.base);
            }
            note
        })
    };
    let missing = AnalysisHash([9; 32]);

    // 自動の値を持つ音符が 0 個なら、解析のフレームの値がなくても使える
    rig.show_analysis(missing, phrases_with(|note| note));
    let session = &rig.loaded.session;
    assert_eq!(
        session.plan_split(track, NoteId(4), at),
        Some(split(None, Vec::new()))
    );
    assert_eq!(
        session.plan_merge(track, &notes),
        merge(Vec::new(), Vec::new())
    );
    // 1 個あれば、触らない音符でもできない
    rig.show_analysis(missing, quantized());
    let session = &rig.loaded.session;
    assert_eq!(session.plan_split(track, NoteId(4), at), None);
    assert_eq!(session.plan_merge(track, &notes), None);
    // フレームの値があればできる。 触った音符の値がないことも、項目で渡す。 触らない音符 1 の `src` と同じ値は消す
    rig.show(quantized());
    let session = &rig.loaded.session;
    let settled = vec![(NoteId(1), None)];
    assert_eq!(
        session.plan_split(track, NoteId(4), at),
        Some(split(Some([None, None]), settled.clone()))
    );
    assert_eq!(
        session.plan_merge(track, &notes),
        merge(vec![(NoteId(3), None)], settled)
    );
}

/// 音符の (識別子, 自動の値, `manual`, P1, 解決した端)。
pub(crate) type Layers = (u64, Option<Span>, Option<Span>, Span, Span);

/// 音符ごとの `Layers`。 自動の値が置かれた位置 (P1) と一致することも確かめる。
#[track_caller]
pub(crate) fn layers(session: &Session, track: TrackId) -> Vec<Layers> {
    let document = session.document();
    let track = document.tracks().iter().find(|t| t.id == track);
    let track = track.expect("トラック");
    let analysis = track.analysis.as_ref().expect("解析結果");
    let frames = session.analysis_frames(&analysis.frames);
    let source = session.registry().get(&track.source).expect("音源");
    let params = TimeMapParams::default();
    let p1 = resolve_quantized_time_map(&TimeMapInput {
        phrases: &analysis.phrases,
        frames: frames.as_deref(),
        source_len: source.frames,
        sample_rate: source.sample_rate,
        params: &params,
    });
    let m0 = session.time_map(track.id).expect("時間マップ");
    let span = |span: OutputSpan| (span.start.0, span.len.0);
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .zip(spans_of(&p1).into_iter().zip(spans_of(&m0)))
        .map(|(note, (p1, m0))| {
            let quantize = note.timing.quantize.map(span);
            if let Some(value) = quantize {
                assert_eq!(value, p1, "音符 {}", note.id.0);
            }
            (note.id.0, quantize, note.timing.manual.map(span), p1, m0)
        })
        .collect()
}

#[test]
fn u8_quantizes_match_the_placed_positions_and_undo_restores_both_layers() {
    let tmp = TempDir::new("quantized-plan-undo");
    let mut rig = Rig::new(&tmp);
    // 音符 4 ([24000, 28800)) は、自動の値で 480 後ろにいる
    rig.show(phrases_with(|mut note| {
        if note.id == NoteId(4) {
            note.timing.quantize = Some(output_span((24_480, 4_800)));
        }
        note
    }));
    let track = rig.loaded.track;
    let session = &mut rig.loaded.session;
    // さらに 480 後ろへ手で動かし、両方の値を持たせる
    let plan = session.plan_timing(track, &[NoteId(4)], TimingEdit::Move);
    let step = plan.expect("計画").step(480);
    assert!(session.apply(step.command.expect("コマンド")));
    let moved = layers(session, track);
    let row = |id, quantize, manual, p1, m0| -> Layers { (id, quantize, manual, p1, m0) };
    assert_eq!(
        moved[2..4],
        [
            row(3, None, None, (19_200, 5_280), (19_200, 5_760)),
            row(
                4,
                Some((24_480, 4_800)),
                Some((24_960, 4_800)),
                (24_480, 4_800),
                (24_960, 4_800)
            ),
        ]
    );

    let command = session.plan_split(track, NoteId(4), SourceFrame(26_400));
    assert!(command.is_some(), "分割できない");
    assert!(session.apply(command.expect("コマンド")));
    let split = layers(session, track);
    assert_eq!(
        split[3..5],
        [
            row(
                4,
                Some((24_480, 2_400)),
                Some((24_960, 2_400)),
                (24_480, 2_400),
                (24_960, 2_400)
            ),
            row(
                NEW,
                Some((26_880, 2_400)),
                Some((27_360, 2_400)),
                (26_880, 2_400),
                (27_360, 2_400)
            ),
        ]
    );
    assert_eq!(split[..3], moved[..3]);

    let decision = session.plan_merge(track, &[NoteId(3), NoteId(4)]);
    let Some(MergeDecision::Merge(command)) = decision else {
        panic!("結合できない: {decision:?}");
    };
    assert!(session.apply(command));
    let merged = layers(session, track);
    assert_eq!(
        merged[2],
        row(
            3,
            Some((19_200, 7_680)),
            Some((19_200, 8_160)),
            (19_200, 7_680),
            (19_200, 8_160)
        )
    );
    assert_eq!(merged[3], split[4]);
    let analysis = session.document().tracks()[0].analysis.clone();

    assert!(session.undo());
    assert_eq!(layers(session, track), split);
    assert!(session.undo());
    assert_eq!(layers(session, track), moved);
    assert!(session.redo());
    assert_eq!(layers(session, track), split);
    assert!(session.redo());
    assert_eq!(layers(session, track), merged);

    let mut writer = project_tests::Rig::new();
    let dir = writer.dir("saved");
    let started = session.save_project(
        dir,
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false,
    );
    assert!(started, "保存を始められる");
    wait_idle(session);
    let deadline = Instant::now() + WAIT_LIMIT;
    while session.is_saving() {
        session.poll();
        assert!(Instant::now() < deadline, "保存が終わらない");
        std::thread::yield_now();
    }
    writer.open(&writer.dir("saved.voxproj"));
    let reopened = &mut writer.session;
    assert_eq!(reopened.document().tracks()[0].analysis, analysis);
    assert_eq!(layers(reopened, track), merged);
    assert!(reopened.undo());
    assert_eq!(layers(reopened, track), split);
}

#[test]
fn splitting_and_merging_back_restores_the_quantized_note() {
    let song = quantized_b();
    let values = [Some((1420, 150)), Some((1570, 150))];
    assert_eq!(
        song.split_plan(2, 1550),
        Some(SplitPlan {
            timings: None,
            quantizes: Some(values),
            settled: Vec::new(),
        })
    );
    let split = song
        .split(2, 1550, None)
        .quantized(&[(2, values[0]), (NEW, values[1])]);

    let quantizes = [(2, Some((1420, 300)))];
    assert_eq!(
        split.merge_plan(&[2, NEW]),
        merge_of_quantized(&[2, NEW], &[], &quantizes)
    );
    let merged = split.applied_quantized(&[2, NEW], &[], &quantizes);
    assert_eq!(merged.contents(), song.contents());
    assert_eq!(merged.placed(), song.placed());
}

#[test]
fn an_unsettled_quantize_is_rewritten_to_its_heard_position() {
    // B の値の開始 0 は、A が最短の 100 になっても置けず、1110 にいる
    let song = Song::new(3000, &[(1000, 1300, None), (1400, 1700, None)])
        .quantized(&[(2, Some((0, 300)))]);
    assert_eq!(song.spans(), vec![(1000, 100), (1110, 300)]);
    let values = [Some((1110, 150)), Some((1260, 150))];
    assert_eq!(
        song.split_plan(2, 1550),
        Some(SplitPlan {
            timings: None,
            quantizes: Some(values),
            settled: Vec::new(),
        })
    );
    let split = song
        .split(2, 1550, None)
        .quantized(&[(2, values[0]), (NEW, values[1])]);
    assert_eq!(split.spans(), vec![(1000, 100), (1110, 150), (1260, 150)]);

    // くっつく B の値の開始 0 は、1100 にいる。 まとめた値は、聞こえる端になる
    let song = Song::new(3000, &[(1000, 1300, None), (1300, 1600, None)])
        .quantized(&[(2, Some((0, 300)))]);
    assert_eq!(song.spans(), vec![(1000, 100), (1100, 300)]);
    assert_quantized_merge(
        &song,
        &[(1, (1000, 100)), (2, (1100, 300))],
        (1000, 400),
        &[(1, (1000, 400))],
    );
}

/// 触らない音符の自動の値が P1 の開始とずれた曲。 音符 1 は曲の頭で動けず、値の開始が 50 なのに 0 にいる (直すと
/// `src` と同じになる)。 音符 5 は、4 が最短になっても値の開始 0 に置けず 1110 にいる。 音符 6 の値はずれていない。
pub(crate) fn unsettled_around() -> Song {
    Song::new(
        3000,
        &[
            (0, 300, None),
            (400, 550, None),
            (550, 700, None),
            (1000, 1300, None),
            (1400, 1700, None),
            (2000, 2300, None),
        ],
    )
    .quantized(&[
        (1, Some((50, 300))),
        (5, Some((0, 300))),
        (6, Some((2020, 300))),
    ])
}

/// `unsettled_around` の触らない音符の、直した自動の値。
pub(crate) const SETTLED_AROUND: [(u64, Option<Span>); 2] = [(1, None), (5, Some((1110, 300)))];

/// `unsettled_around` の自動の値を、操作の後に確かめる。
#[track_caller]
pub(crate) fn assert_around_is_settled(song: &Song) {
    let values: Vec<(u64, Option<Span>)> = [1, 5, 6]
        .map(|id| {
            let value = song.notes[song.index(id)].timing.quantize;
            (id, value.map(|span| (span.start.0, span.len.0)))
        })
        .to_vec();
    assert_eq!(
        values,
        vec![(1, None), (5, Some((1110, 300))), (6, Some((2020, 300)))]
    );
    assert_starts_settled(song);
}

#[test]
fn splitting_rewrites_the_unsettled_quantizes_of_untouched_notes() {
    let song = unsettled_around();
    assert_eq!(
        song.quantized_spans(),
        vec![
            (0, 300),
            (400, 150),
            (550, 150),
            (1000, 100),
            (1110, 300),
            (2020, 300)
        ]
    );
    let plan = SplitPlan {
        timings: None,
        quantizes: Some([None, None]),
        settled: SETTLED_AROUND.to_vec(),
    };
    assert_eq!(song.split_plan(2, 475), Some(plan.clone()));
    let split = song.applied_split(2, 475, &plan);
    assert_around_is_settled(&split);
    assert_eq!(
        split.spans(),
        vec![
            (0, 300),
            (400, 75),
            (475, 75),
            (550, 150),
            (1000, 100),
            (1110, 300),
            (2020, 300)
        ]
    );
}

#[test]
fn merging_rewrites_the_unsettled_quantizes_of_untouched_notes() {
    let song = unsettled_around();
    let quantizes = [(2, None)];
    assert_eq!(
        song.merge_plan(&[2, 3]),
        merge_of_settled(&[2, 3], &[], &quantizes, &SETTLED_AROUND)
    );
    let merged = song.applied_settled(&[2, 3], &[], &quantizes, &SETTLED_AROUND);
    assert_around_is_settled(&merged);
    assert_eq!(
        merged.spans(),
        vec![(0, 300), (400, 300), (1000, 100), (1110, 300), (2020, 300)]
    );
}

#[test]
fn m1_two_runs_write_a_quantize_each() {
    let song = two_runs(None).quantized(&[(1, Some((1020, 300))), (4, Some((1930, 300)))]);
    assert_eq!(
        song.quantized_spans(),
        vec![
            (1020, 280),
            (1300, 300),
            (1600, 330),
            (1930, 270),
            (2200, 300)
        ]
    );
    let selected = [1, 2, 4, 5];
    let timings = [(1, (1350, 200))];
    let quantizes = [(1, Some((1020, 580))), (4, Some((1930, 570)))];
    assert_eq!(
        song.merge_plan(&selected),
        merge_of_quantized(&selected, &timings, &quantizes)
    );
    let merged = song.applied_quantized(&selected, &timings, &quantizes);
    assert_eq!(
        merged.placed(),
        vec![(1, (1350, 150)), (3, (1500, 300)), (4, (1800, 700))]
    );
    assert_eq!(
        merged.without_manuals().spans(),
        vec![(1020, 580), (1600, 330), (1930, 570)]
    );
}

#[test]
fn a_note_past_the_source_end_is_compared_with_the_clipped_src() {
    // 最後の C の元の範囲 [700, 1100) は、音源の長さ 1000 を超える。 C の値 (700, 300) は、切った後の範囲と同じ
    let song = Song::new(
        1000,
        &[(100, 400, None), (400, 700, None), (700, 1100, None)],
    )
    .quantized(&[(1, Some((120, 300)))]);
    assert_eq!(
        song.quantized_spans(),
        vec![(120, 280), (400, 300), (700, 300)]
    );

    // C を分けた 2 つは、切った後の範囲のままなので、値を持たない
    let plan = SplitPlan {
        timings: None,
        quantizes: Some([None, None]),
        settled: Vec::new(),
    };
    assert_eq!(song.split_plan(3, 850), Some(plan.clone()));
    assert_eq!(
        song.applied_split(3, 850, &plan).spans(),
        vec![(120, 280), (400, 300), (700, 150), (850, 150)]
    );
    // B と C をまとめた音符も同じ
    let quantizes = [(2, None)];
    assert_eq!(
        song.merge_plan(&[2, 3]),
        merge_of_quantized(&[2, 3], &[], &quantizes)
    );
    assert_eq!(
        song.applied_quantized(&[2, 3], &[], &quantizes).spans(),
        vec![(120, 280), (400, 600)]
    );
    // 触らない C の、切った後の範囲と同じ値は消す
    let song = song.quantized(&[(3, Some((700, 300)))]);
    assert_eq!(
        song.split_plan(2, 550),
        Some(SplitPlan {
            settled: vec![(3, None)],
            ..plan
        })
    );
}

// ---- 計測 ----

#[test]
#[ignore = "速さの計測。 release で `--ignored --nocapture` を付けて手で実行する"]
fn measure_split_and_merge_plans_with_3000_notes() {
    // 300 ms の音符 3000 個がくっつく曲。 中ほどの 1 つだけが手の値を持つ
    let specs: Vec<Spec> = (0..3000_u64)
        .map(|index| {
            let start = 1000 + index * 300;
            let manual = (index == 1505).then_some((start as i64 + 20, 300));
            (start, start + 300, manual)
        })
        .collect();
    let song = Song::new(1000 + 3000 * 300 + 1000, &specs);
    let analysis = song.analysis();
    let m0 = song.time_map();
    let one_run = [NoteId(1601), NoteId(1602)];
    let long_run: Vec<NoteId> = (1501..=1800).map(NoteId).collect();
    let many_runs: Vec<NoteId> = (0..300)
        .flat_map(|run| [NoteId(run * 10 + 1), NoteId(run * 10 + 2)])
        .collect();
    song.with_input(|input| {
        let materials = Some((input, &m0));
        let merges = |notes: &[NoteId]| {
            let decision = plan_merge(T1, &analysis, materials, notes);
            matches!(decision, Some(MergeDecision::Merge(_)))
        };
        let measure = |label: &str, run: &dyn Fn() -> bool| {
            let start = Instant::now();
            let planned = run();
            let elapsed = start.elapsed();
            assert!(planned, "{label}");
            eprintln!("{label}: {elapsed:?}");
        };
        measure("分割 (1 音符)", &|| {
            plan_split(
                T1,
                &analysis,
                materials,
                NoteId(1601),
                SourceFrame(1000 + 1600 * 300 + 150),
            )
            .is_some()
        });
        measure("結合 (1 列・2 音符)", &|| merges(&one_run));
        measure("結合 (1 列・300 音符)", &|| merges(&long_run));
        measure("結合 (300 列・各 2 音符)", &|| merges(&many_runs));
    });
}
