//! 編集履歴 (版のスタック、上限なし) が長い作業でどう増えるかを測る (Issue #185、f084)。
//!
//! 計測のテストは `#[ignore]` で、release で手で実行する。
//! `cargo test -p vox-core --release history_growth -- --ignored --nocapture --test-threads=1`
//! CI で走るのは、数え方・筋書きの単体のテストだけである。

use crate::PitchStrength;
use std::collections::{BTreeSet, HashSet};
use std::mem::{size_of, size_of_val};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vox_io::project::serialize_history;
use vox_model::{
    AnalysisFrames, AnalysisHash, BeatResolution, Cents, ExpressionTag, FrameCount, FrameOffset,
    Layered, Note, NoteId, NoteMatch, OutputSpan, Phrase, PitchMarks, PitchMarksHash, Source,
    SourceFrame, SourceHash, TempoSection, TempoSections, TimingRecord, Track, TrackFrame, TrackId,
    TrackRole, ViewSettings, VocalAnalysis,
};

use crate::analysis_store::AnalysisStore;
use crate::history::History;
use crate::pitch_mark_store::PitchMarkStore;
use crate::project_session::build_project_data;
use crate::registry::SourceRegistry;
use crate::song_alignment_store::SongAlignmentStore;
use crate::test_support::{TestRegistry, base_note, key_of, registry_with};
use crate::vocal_alignment_store::VocalAlignmentStore;
use crate::{
    AlignmentOutcome, Command, Document, KeyMode, Migrations, NoteScaleKind, Seconds,
    SongAlignmentRecord, TimingCorrection, TimingRecordChange, VocalAlignment,
};

// ---- 筋書きの文書 ----

/// 計測の文書のトラックの識別子 (`growth_document` が `Document::with_track_added` で振る順。 識別子 1 はカラオケ)。
pub(crate) const MAIN_TRACK: TrackId = TrackId(2);
pub(crate) const HARMONY_TRACK: TrackId = TrackId(3);

const MAIN_NOTES: usize = 600;
const MAIN_PHRASES: usize = 80;
const HARMONY_NOTES: usize = 300;
const HARMONY_PHRASES: usize = 40;
/// 1 つの音符の長さ (48000 Hz で 0.4 秒)。
const NOTE_LEN_FRAMES: u64 = 19_200;
/// 同じフレーズの音符の間 (50 ms。 接しないので、描いたカーブが隣の音符に及ばない)。
const NOTE_GAP_FRAMES: u64 = 2_400;
/// フレーズの間 (500 ms)。
const PHRASE_GAP_FRAMES: u64 = 24_000;
/// 筋書き (t) の、自動の値で開始を動かす量の下限と上限 (48000 Hz で 1 ms と 20 ms)。
const SHIFT_MIN_FRAMES: u64 = 48;
const SHIFT_MAX_FRAMES: u64 = 960;

/// 音符 `id` の解析値の中心音高。 どの音も C 長調の音階の上に乗らない (補正の値が必ず解析値と違う)。
pub(crate) fn growth_base_center(id: u64) -> f64 {
    5500.0 + ((id * 37) % 1100) as f64 + 0.5
}

/// 元音源の `start` から始まる音符。 手で直した値も補正の値もない。
fn growth_note(id: u64, start: u64) -> Note {
    let basic = base_note(id, start, start + NOTE_LEN_FRAMES);
    Note {
        center: Layered {
            base: Cents(growth_base_center(id)),
            ..basic.center
        },
        confidence: 0.9,
        tags: if id.is_multiple_of(3) {
            BTreeSet::from([ExpressionTag::Vibrato])
        } else {
            BTreeSet::new()
        },
        ..basic
    }
}

/// `note_count` 個の音符を `phrase_count` 個のフレーズに (先頭のフレーズから 1 つずつ多く) 配った解析結果。
fn growth_analysis(note_count: usize, phrase_count: usize, frames_byte: u8) -> VocalAnalysis {
    let mut phrases = Vec::with_capacity(phrase_count);
    let mut next_id = 1u64;
    let mut cursor = 0u64;
    for phrase_index in 0..phrase_count {
        let in_phrase =
            note_count / phrase_count + usize::from(phrase_index < note_count % phrase_count);
        let mut notes = Vec::with_capacity(in_phrase);
        for _ in 0..in_phrase {
            notes.push(growth_note(next_id, cursor));
            next_id += 1;
            cursor += NOTE_LEN_FRAMES + NOTE_GAP_FRAMES;
        }
        cursor += PHRASE_GAP_FRAMES;
        phrases.push(Arc::new(
            Phrase::new(notes).expect("音符は元音源時刻の順で重ならない"),
        ));
    }
    VocalAnalysis {
        frames: AnalysisHash([frames_byte; 32]),
        phrases,
        next_note_id: NoteId(next_id),
    }
}

/// 筋書きの最初の文書。 4〜5 分の歌ってみたの規模で、3 本のトラック (カラオケ 1 本 (解析なし)、メインのボーカル
/// (音符 600・フレーズ 80)、ハモリのボーカル (音符 300・フレーズ 40)) と、C 長調のキーを持つ。 解析の結果は合成する。
pub(crate) fn growth_document() -> Document {
    let doc = Document::new()
        .with_track_added(
            TrackRole::Karaoke,
            SourceHash([1; 32]),
            "karaoke".to_string(),
        )
        .with_track_added(
            TrackRole::CoverVocal,
            SourceHash([2; 32]),
            "main".to_string(),
        )
        .with_track_added(
            TrackRole::CoverVocal,
            SourceHash([3; 32]),
            "harmony".to_string(),
        );
    doc.with_track_analysis(
        MAIN_TRACK,
        Some(growth_analysis(MAIN_NOTES, MAIN_PHRASES, 0xa2)),
    )
    .and_then(|doc| {
        doc.with_track_analysis(
            HARMONY_TRACK,
            Some(growth_analysis(HARMONY_NOTES, HARMONY_PHRASES, 0xa3)),
        )
    })
    .expect("トラックはある")
    .with_key(Some(key_of(0, KeyMode::Major)))
}

// ---- 編集履歴のメモリの数え方 ----

/// 編集履歴のメモリの見積もり。 `Arc` で共有される単位 (版の `Document`・`Track`・`Phrase`) を、`Arc` のポインターで
/// 重複を除いて数える。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MemoryTally {
    /// 数えた `Arc` の数。
    pub(crate) arcs: usize,
    /// 数えた `Arc` が持つバイト数の見積もり。
    pub(crate) bytes: usize,
}

/// `Arc` の確保の先頭にある 2 つのカウンター (強い参照・弱い参照)。
const ARC_HEADER_BYTES: usize = 2 * size_of::<usize>();
/// 要素のある `BTreeSet<ExpressionTag>` の葉のノードの見積もり (親のポインター 8 + 位置 2 + 長さ 2 + 鍵 11 を 8 バイトに切り上げ)。
const TAGS_NODE_BYTES: usize = 24;

/// `versions` の版が (共有を含めて) 届く `Document`・`Track`・`Phrase` と手の対応の表を、`Arc` のポインターで重複を
/// 除いて数える。 手の対応の表は行の列のポインターで重複を除き、空の表は数えない。
/// それぞれ `size_of` と、持つ `Vec` などの要素の分を足す。 `Vec` の `capacity` は、公開の取り出し口が長さだけを返す
/// もの (`Document::tracks`・`Phrase::notes`・`CurveOverride::spans`・`CurveSpan::points`) では長さで代える。
/// 計測の筋書きで使う経路では、`Document::tracks`・`Phrase::notes`・`CurveSpan::points` の列の容量は長さと等しい
/// (`Vec::clone`・`to_vec`・`Vec::with_capacity`・長さの分かる `collect` で作る)。 例外は `CurveOverride::spans` の列で、
/// `rebuild_curve` の `collect::<Option<Vec<_>>>` は容量が長さより大きくなりうる (描いたカーブを持つ音符 1 つにつき数十バイトの
/// 過小。 音符 1 つの `size_of::<Note>()` に比べて小さい)。 ほかの経路で作った列には当てはまらない。
/// 内容ではなくポインターで比べるので、共有しない複製は別々に数え、共有する `Arc` は 1 回だけ数える。
/// 版の列そのもの (版 1 つにつき 16 バイト) と、アロケーターの端数は含めない。
pub(crate) fn history_memory(versions: &[Arc<Document>]) -> MemoryTally {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut tally = MemoryTally::default();
    for version in versions {
        if !seen.insert(Arc::as_ptr(version) as usize) {
            continue;
        }
        tally.arcs += 1;
        tally.bytes += ARC_HEADER_BYTES + size_of::<Document>() + size_of_val(version.tracks());
        for track in version.tracks() {
            if !seen.insert(Arc::as_ptr(track) as usize) {
                continue;
            }
            tally.arcs += 1;
            tally.bytes += ARC_HEADER_BYTES + size_of::<Track>() + track.name.capacity();
            let rows = track.note_matches.rows();
            if !rows.is_empty() && seen.insert(rows.as_ptr() as usize) {
                tally.arcs += 1;
                tally.bytes += ARC_HEADER_BYTES + match_table_heap_bytes(rows);
            }
            let Some(analysis) = &track.analysis else {
                continue;
            };
            tally.bytes += analysis.phrases.capacity() * size_of::<Arc<Phrase>>();
            for phrase in &analysis.phrases {
                if !seen.insert(Arc::as_ptr(phrase) as usize) {
                    continue;
                }
                tally.arcs += 1;
                tally.bytes += ARC_HEADER_BYTES + size_of::<Phrase>() + phrase_heap_bytes(phrase);
            }
        }
    }
    tally
}

/// 手の対応の表の、行の列と行ごとの相手の列のヒープのバイト数。
fn match_table_heap_bytes(rows: &[NoteMatch]) -> usize {
    let partners: usize = rows
        .iter()
        .map(|row| size_of_val(row.partners.as_slice()))
        .sum();
    size_of::<Vec<NoteMatch>>() + size_of_val(rows) + partners
}

/// フレーズの音符の列と、音符が持つタグ・描いたカーブのヒープのバイト数。
fn phrase_heap_bytes(phrase: &Phrase) -> usize {
    let mut bytes = size_of_val(phrase.notes());
    for note in phrase.notes() {
        if !note.tags.is_empty() {
            bytes += TAGS_NODE_BYTES;
        }
        if let Some(curve) = &note.curve_override {
            bytes += size_of_val(curve.spans());
            for span in curve.spans() {
                bytes += size_of_val(span.points());
            }
        }
    }
    bytes
}

// ---- 時間とプロセスのメモリ ----

/// 測った時間の中央値・最小・最大。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TimeSummary {
    pub(crate) median: Duration,
    pub(crate) min: Duration,
    pub(crate) max: Duration,
}

/// 測った時間の列の中央値 (偶数個なら大きい側)・最小・最大。 空なら 0。
pub(crate) fn summarize(mut samples: Vec<Duration>) -> TimeSummary {
    samples.sort();
    match (
        samples.first(),
        samples.get(samples.len() / 2),
        samples.last(),
    ) {
        (Some(min), Some(median), Some(max)) => TimeSummary {
            median: *median,
            min: *min,
            max: *max,
        },
        _ => TimeSummary::default(),
    }
}

/// プロセスのメモリ (バイト)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcessMemory {
    pub(crate) private_bytes: u64,
    pub(crate) working_set_bytes: u64,
}

/// `Get-Process` の出力 (1 行目が `PrivateMemorySize64`、2 行目が `WorkingSet64`) を読む。 読めなければ `None`。
pub(crate) fn parse_process_memory(text: &str) -> Option<ProcessMemory> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let private_bytes = lines.next()?.parse().ok()?;
    let working_set_bytes = lines.next()?.parse().ok()?;
    Some(ProcessMemory {
        private_bytes,
        working_set_bytes,
    })
}

// ---- 筋書き ----

/// 乱数の種 (筋書きごとに同じ操作の列を作る)。
const SEED: u64 = 0x5EED_F084_0185_0001;
/// 測る点 (積んだ版の数。 0 は最初の版だけ)。
pub(crate) const MEASURE_POINTS: [usize; 6] = [0, 500, 1_000, 2_000, 5_000, 10_000];
/// 測る点ごとの時間の測定の回数。
const TIMING_RUNS: usize = 11;

/// 計測の筋書き。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GrowthScenario {
    /// (a) 1 つの音符の操作 (音高のドラッグ・揺れの量・カーブを描く) を順に回す。 対象の音符は擬似乱数で選ぶ。
    SingleNote,
    /// (b) 最初にキーを 1 回だけ決め、お手本なしのピッチ補正 (補正率 100%) とその取り消しを交互に。
    PitchCorrection,
    /// (c) メインのボーカルの開始位置補正を、値を 1 ずつ変えて。
    Offset,
    /// (m) (a) 90%・(b) 5%・(c) 5% の割合の混ぜた筋書き。
    Mixed,
    /// (t) 拍に合わせる補正を書き続ける。 メインとハモリのすべての音符に、版ごとに違う自動の値と記録を書く。
    TimingCorrection,
}

impl GrowthScenario {
    fn label(self) -> &'static str {
        match self {
            GrowthScenario::SingleNote => "a",
            GrowthScenario::PitchCorrection => "b",
            GrowthScenario::Offset => "c",
            GrowthScenario::Mixed => "m",
            GrowthScenario::TimingCorrection => "t",
        }
    }
}

/// 筋書きで積んだ操作の数 (キーを決める最初の操作は含めない)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OperationCounts {
    pub(crate) single_note: usize,
    pub(crate) correction: usize,
    pub(crate) offset: usize,
    pub(crate) timing: usize,
}

/// 筋書きを回して履歴を積む。 操作は `Command::apply_to` を本番と同じに使い、新しい版を作らない操作は panic で知らせる。
pub(crate) struct GrowthRun {
    scenario: GrowthScenario,
    history: History,
    registry: TestRegistry,
    pitch_marks: PitchMarkStore,
    vocal_alignments: VocalAlignmentStore,
    song_alignments: SongAlignmentStore,
    rng: u64,
    pushed: usize,
    counts: OperationCounts,
}

impl GrowthRun {
    pub(crate) fn new(scenario: GrowthScenario) -> GrowthRun {
        let registry = registry_with(
            "history-growth",
            &[
                (1, 48_000, 48_000),
                (2, 48_000, 48_000),
                (3, 48_000, 48_000),
            ],
        );
        let document = growth_document();
        GrowthRun {
            scenario,
            pitch_marks: growth_pitch_mark_store(&document),
            vocal_alignments: growth_vocal_alignment_store(&document),
            song_alignments: growth_song_alignment_store(&document),
            history: History::new(Arc::new(document)),
            registry,
            rng: SEED,
            pushed: 0,
            counts: OperationCounts::default(),
        }
    }

    /// 積んだ版の数が `versions` になるまで、筋書きの操作を積む。
    pub(crate) fn grow_to(&mut self, versions: usize) {
        while self.pushed < versions {
            self.step();
        }
    }

    pub(crate) fn pushed(&self) -> usize {
        self.pushed
    }

    pub(crate) fn counts(&self) -> OperationCounts {
        self.counts
    }

    pub(crate) fn history(&self) -> &History {
        &self.history
    }

    /// xorshift64 の次の値。
    fn next_random(&mut self) -> u64 {
        let mut value = self.rng;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.rng = value;
        value
    }

    /// `command` を現在の版に適用して新しい版として積む。 版が変わらなければ panic する (数えた操作と積んだ版をそろえる)。
    fn push(&mut self, command: Command) {
        let next = command
            .apply_to(self.history.current(), &self.registry.registry)
            .unwrap_or_else(|| panic!("{command:?} は新しい版を作らない"));
        self.history.push(Arc::new(next));
        self.pushed += 1;
    }

    fn step(&mut self) {
        match self.scenario {
            GrowthScenario::SingleNote => self.single_note_step(),
            GrowthScenario::PitchCorrection => {
                if self.pushed == 0 {
                    self.push(Command::SetKey {
                        key: Some(key_of(2, KeyMode::Major)),
                    });
                } else {
                    self.correction_step();
                }
            }
            GrowthScenario::Offset => self.offset_step(),
            GrowthScenario::TimingCorrection => self.timing_step(),
            GrowthScenario::Mixed => match self.next_random() % 100 {
                0..=89 => self.single_note_step(),
                90..=94 => self.correction_step(),
                _ => self.offset_step(),
            },
        }
    }

    /// 音符 `id` (メインのボーカル) の今の値。
    fn main_note(&self, id: u64) -> Note {
        let found = self
            .history
            .current()
            .tracks()
            .iter()
            .find(|track| track.id == MAIN_TRACK)
            .and_then(|track| track.analysis.as_ref())
            .and_then(|analysis| {
                analysis
                    .phrases
                    .iter()
                    .flat_map(|phrase| phrase.notes())
                    .find(|note| note.id == NoteId(id))
            });
        found.expect("メインのボーカルに音符がある").clone()
    }

    /// 音高のドラッグ (`SetNoteCenters`)・揺れの量 (`SetNoteScale`)・カーブを描く (`DrawNoteCurve`) を順に回す。
    /// 値は操作ごとに違う (同じ値の設定で版が積まれないことを避ける)。
    fn single_note_step(&mut self) {
        let index = self.counts.single_note;
        self.counts.single_note += 1;
        let round = (index / 3) as f64;
        let id = 1 + self.next_random() % MAIN_NOTES as u64;
        let base = growth_base_center(id);
        let command = match index % 3 {
            0 => Command::SetNoteCenters {
                track: MAIN_TRACK,
                centers: vec![(NoteId(id), Cents(base + 10.0 + round * 0.01))],
            },
            1 => Command::SetNoteScale {
                track: MAIN_TRACK,
                kind: if (index / 3).is_multiple_of(2) {
                    NoteScaleKind::Modulation
                } else {
                    NoteScaleKind::Drift
                },
                notes: vec![NoteId(id)],
                scale: 0.05 + round * 0.0001,
            },
            _ => {
                let src = self.main_note(id).src;
                let middle = SourceFrame((src.start.0 + src.end.0) / 2);
                Command::DrawNoteCurve {
                    track: MAIN_TRACK,
                    note: NoteId(id),
                    points: vec![
                        (src.start, Cents(base + 1.0 + round * 0.01)),
                        (middle, Cents(base - 5.0)),
                        (SourceFrame(src.end.0 - 1), Cents(base + 3.0)),
                    ],
                }
            }
        };
        self.push(command);
    }

    /// お手本なしのピッチ補正 (補正率 100%) と、その取り消しを交互に。 最初は補正する。
    fn correction_step(&mut self) {
        let apply = self.counts.correction.is_multiple_of(2);
        self.counts.correction += 1;
        self.push(if apply {
            Command::ApplyPitchCorrection {
                pitch: PitchStrength::Amount(1.0),
                timings: Vec::new(),
            }
        } else {
            Command::ClearPitchCorrection
        });
    }

    /// メインとハモリのすべての音符に、版ごとに違う自動の値 (開始を ±1〜20 ms) と記録を、`ApplyPitchCorrection`
    /// (補正率 100%) で書く。 値は本番の計画を通さず、直接作る (履歴の大きさには、音符の値が変わることだけが効く)。
    fn timing_step(&mut self) {
        let round = self.counts.timing as u64;
        self.counts.timing += 1;
        let record = growth_timing_record(round);
        let timings = [MAIN_TRACK, HARMONY_TRACK]
            .into_iter()
            .map(|track| {
                let correction = TimingCorrection {
                    quantizes: growth_quantizes(self.history.current(), track, round),
                    record: TimingRecordChange::Set(Some(record.clone())),
                };
                (track, correction)
            })
            .collect();
        self.push(Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings,
        });
    }

    /// メインのボーカルの開始位置補正を、前の値より 1 サンプルずつ大きくする。
    fn offset_step(&mut self) {
        self.counts.offset += 1;
        self.push(Command::SetOffset {
            track: MAIN_TRACK,
            samples: FrameOffset(self.counts.offset as i64),
        });
    }
}

/// `round` 回目に `track` のすべての音符に書く自動の値。 開始は `src` の開始から ±1〜20 ms で、長さは `src` と同じ。
/// 次の回の値は、どの音符も向きが違う。 量と向きの組は 1826 回 (量の 913 通りと向きの 2 通り) で一回りするので、
/// 一回りごとに音符ごとに違う量を足して、同じ中身のフレーズができないようにする (履歴は同じ中身を 1 つにまとめる)。
fn growth_quantizes(
    doc: &Document,
    track: TrackId,
    round: u64,
) -> Vec<(NoteId, Option<OutputSpan>)> {
    let found = doc.tracks().iter().find(|candidate| candidate.id == track);
    let analysis = found
        .and_then(|found| found.analysis.as_ref())
        .expect("解析結果のあるトラック");
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| {
            let span = SHIFT_MAX_FRAMES - SHIFT_MIN_FRAMES + 1;
            let cycle = round / (2 * span);
            let step = note.id.0 * 37 + round * 101 + cycle * note.id.0;
            let shift = (SHIFT_MIN_FRAMES + step % span) as i64;
            let sign = if (note.id.0 + round).is_multiple_of(2) {
                1
            } else {
                -1
            };
            let value = OutputSpan {
                start: TrackFrame(note.src.start.0 as i64 + sign * shift),
                len: FrameCount(note.src.len().0),
            };
            (note.id, Some(value))
        })
        .collect()
}

/// `round` 回目の記録。 小節の頭を回ごとに 1 ms ずつ変える (1,000 回で一回り)。
fn growth_timing_record(round: u64) -> TimingRecord {
    let section = TempoSection {
        start: None,
        bpm: 120.0,
        bar_start: Seconds((round % 1000) as f64 * 0.001),
        on_detected_beats: false,
    };
    let sections = TempoSections::new(vec![section]).expect("区切りが 1 つの列");
    TimingRecord::new(sections, BeatResolution::Sixteenth)
}

// ---- 測る ----

/// 測る点の 1 行。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Measurement {
    /// 積んだ版の数 (最初の版を除く。 履歴の版の列の長さは 1 つ多い)。
    pub(crate) versions: usize,
    /// `serialize_history` が返す `history.bin` のバイト数。
    pub(crate) history_bin_bytes: usize,
    pub(crate) memory: MemoryTally,
    /// 測る点の時点のプロセスのメモリ。 測らないとき・測れないときは `None`。
    pub(crate) process: Option<ProcessMemory>,
    /// UI スレッドが保存・自動保存を始めるときの写しの作成 (`ui_snapshot`)。 UI が止まる時間。
    pub(crate) ui_snapshot: TimeSummary,
    /// 保存・自動保存のワーカーが全版を浅く複製する時間 (`build_project_data`)。 UI は止まらない。
    pub(crate) worker_build: TimeSummary,
    /// 保存・自動保存のワーカーの `serialize_history` (`encode_history`)。 UI は止まらない。
    pub(crate) serialize: TimeSummary,
}

/// UI スレッドが保存・自動保存を始めるときに作る写し (`Session::save_project` の `SaveJob` と `autosave_snapshot` の
/// `AutosaveSnapshot` の、版・解析のフレームの値・組のピッチマーク・ソースの部分)。 ここまでが UI スレッドの仕事で、
/// `build_project_data` と `encode_history` はワーカーで動く。
pub(crate) struct UiSnapshot {
    pub(crate) versions: Vec<Arc<Document>>,
    pub(crate) analysis: Vec<Arc<AnalysisFrames>>,
    pub(crate) pitch_marks: Vec<(Arc<PitchMarks>, PitchMarksHash)>,
    pub(crate) sources: Vec<Source>,
    pub(crate) vocal_alignments: Vec<VocalAlignment>,
    pub(crate) song_alignments: Vec<SongAlignmentRecord>,
}

/// 本番と同じ呼び出しで写しを作る (`history.versions().to_vec()`、`AnalysisStore::referenced_by`、
/// `PitchMarkStore::referenced_by`、`VocalAlignmentStore::referenced_by`、`registry.all_sources()`)。
/// `PitchMarkStore::referenced_by` は版 × 解析を持つトラックのたびに `get` (64 バイトの鍵のハッシュ、探索、ヒットしたときの
/// `Arc` の複製) を呼ぶので、組を持つストア (`growth_pitch_mark_store`) を渡して、版ごとのコストを本番と同じにする。
/// `AnalysisStore` は空にする: `referenced_by` の走査 (`referenced_hashes`) は版 × トラックの数で決まり、ストアの中身は
/// 重複を除いた後のハッシュ (筋書きでは 2 つ) の `get` と `Arc` の複製にしか効かないので、版の数に比例する時間は変わらない。
/// `VocalAlignmentStore::referenced_by` は持っている結果ごとに版のトラックを走査するので、結果を持つストア
/// (`growth_vocal_alignment_store`) を渡す。
/// `SongAlignmentStore::referenced_by` は、結果があれば版の全部のトラックの曲を 1 回集めるので、結果を持つストア
/// (`growth_song_alignment_store`) を渡す。
pub(crate) fn ui_snapshot(
    history: &History,
    registry: &SourceRegistry,
    pitch_marks: &PitchMarkStore,
    vocal_alignments: &VocalAlignmentStore,
    song_alignments: &SongAlignmentStore,
) -> UiSnapshot {
    let versions = history.versions();
    UiSnapshot {
        versions: versions.to_vec(),
        analysis: AnalysisStore::default().referenced_by(versions),
        pitch_marks: pitch_marks.referenced_by(versions),
        sources: registry.all_sources(),
        vocal_alignments: vocal_alignments.referenced_by(versions),
        song_alignments: song_alignments.referenced_by(versions, registry),
    }
}

/// 歌ってみたボーカルのトラックごとの、歌い出しを試した結果を持つ保持の場所。 値は写しの作成の手間に効かない。
pub(crate) fn growth_vocal_alignment_store(doc: &Document) -> VocalAlignmentStore {
    let mut store = VocalAlignmentStore::default();
    for track in doc.tracks() {
        if track.role != TrackRole::CoverVocal {
            continue;
        }
        store.set(VocalAlignment {
            track: track.id,
            source: track.source,
            karaoke: TrackId(1),
            karaoke_source: track.source,
            original: Seconds(0.0),
            outcome: AlignmentOutcome::NotFound,
        });
    }
    store
}

/// 曲の位置合わせを試した結果を 1 つ持つ保持の場所。 筋書きの版にオリジナルのトラックはないので写しには入らないが、
/// 結果があるので版の走査は本番と同じに行う。
pub(crate) fn growth_song_alignment_store(doc: &Document) -> SongAlignmentStore {
    SongAlignmentStore::from_load(
        doc.tracks()
            .first()
            .map(|track| SongAlignmentRecord {
                song: track.source,
                karaoke: track.source,
                original: Seconds(0.0),
                found: None,
            })
            .into_iter()
            .collect(),
    )
}

/// 解析を持つトラックごとの組 (トラックのソースと解析のフレームの値のハッシュ) のピッチマークを持つ保持の場所。
/// ソース・解析のハッシュは `growth_document` の合成の値と一致させる (本番の Phase 2 で、解析の済んだトラックが組を持つのと同じ)。
/// マークは短い (20 個)。
pub(crate) fn growth_pitch_mark_store(doc: &Document) -> PitchMarkStore {
    let mut store = PitchMarkStore::default();
    for track in doc.tracks() {
        let Some(analysis) = &track.analysis else {
            continue;
        };
        let marks = (0..20).map(|index| SourceFrame(index * 480)).collect();
        let pitch_marks = PitchMarks::new(track.source, analysis.frames, 48_000, 1, marks)
            .expect("マークは狭義に増える");
        store.insert(pitch_marks);
    }
    store
}

/// 前の測る点 (`(積んだ版の数, 値)`) からの、版あたりの増え (小数 1 桁)。 前の点がない・版の数が増えていないときは `-`。
pub(crate) fn growth_per_version(
    previous: Option<(usize, usize)>,
    versions: usize,
    value: usize,
) -> String {
    match previous {
        Some((previous_versions, previous_value)) if versions > previous_versions => {
            let grown = value as f64 - previous_value as f64;
            format!("{:.1}", grown / (versions - previous_versions) as f64)
        }
        _ => "-".to_string(),
    }
}

/// 自分のプロセスの `PrivateMemorySize64`・`WorkingSet64` を、`powershell` を起こして読む。 起こせないときは `None`。
fn process_memory() -> Option<ProcessMemory> {
    let pid = std::process::id();
    let script = format!(
        "(Get-Process -Id {pid}).PrivateMemorySize64, (Get-Process -Id {pid}).WorkingSet64"
    );
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_process_memory(&String::from_utf8_lossy(&output.stdout))
}

/// 履歴の今の状態を測る。 時間は `TIMING_RUNS` 回測る。
fn measure(run: &GrowthRun, sample_process: bool) -> Measurement {
    let versions = run.history.versions();
    let position = run.history.position();
    // 時間の測定が確保したメモリを含めないよう、プロセスのメモリを最初に読む
    let process = if sample_process {
        process_memory()
    } else {
        None
    };
    let memory = history_memory(versions);
    let sources = run.registry.registry.all_sources();
    let referenced_pitch_marks = run.pitch_marks.referenced_by(versions);
    let referenced_vocal_alignments = run.vocal_alignments.referenced_by(versions);
    let referenced_song_alignments = run
        .song_alignments
        .referenced_by(versions, &run.registry.registry);
    let schema_version = Migrations::default().current_version();
    let mut ui_snapshot_times = Vec::with_capacity(TIMING_RUNS);
    let mut build_times = Vec::with_capacity(TIMING_RUNS);
    let mut serialize_times = Vec::with_capacity(TIMING_RUNS);
    let mut history_bin_bytes = 0;
    for _ in 0..TIMING_RUNS {
        let start = Instant::now();
        let snapshot = ui_snapshot(
            &run.history,
            &run.registry.registry,
            &run.pitch_marks,
            &run.vocal_alignments,
            &run.song_alignments,
        );
        ui_snapshot_times.push(start.elapsed());
        drop(std::hint::black_box(snapshot));
        let start = Instant::now();
        let (data, history_data) = build_project_data(
            versions,
            position,
            &sources,
            &referenced_pitch_marks,
            &referenced_vocal_alignments,
            &referenced_song_alignments,
            ViewSettings::default(),
            Path::new("."),
        );
        build_times.push(start.elapsed());
        drop(std::hint::black_box(data));
        let start = Instant::now();
        let encoded = serialize_history(&history_data, schema_version);
        serialize_times.push(start.elapsed());
        history_bin_bytes = encoded.expect("編集履歴を直列化できる").len();
    }
    Measurement {
        versions: run.pushed,
        history_bin_bytes,
        memory,
        process,
        ui_snapshot: summarize(ui_snapshot_times),
        worker_build: summarize(build_times),
        serialize: summarize(serialize_times),
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn print_header() {
    println!(
        "scenario versions history_bin_bytes delta_bin_bytes_per_version arcs memory_bytes \
         delta_memory_bytes_per_version \
         private_bytes working_set_bytes \
         ui_snapshot_ms(median/min/max) worker_build_ms(median/min/max) \
         worker_serialize_ms(median/min/max)"
    );
}

fn print_row(scenario: GrowthScenario, previous: Option<&Measurement>, row: &Measurement) {
    let previous_point = |value: fn(&Measurement) -> usize| {
        previous.map(|previous| (previous.versions, value(previous)))
    };
    let bin_delta = growth_per_version(
        previous_point(|row| row.history_bin_bytes),
        row.versions,
        row.history_bin_bytes,
    );
    let memory_delta = growth_per_version(
        previous_point(|row| row.memory.bytes),
        row.versions,
        row.memory.bytes,
    );
    let process = row.process.map_or_else(
        || ("n/a".to_string(), "n/a".to_string()),
        |process| {
            (
                process.private_bytes.to_string(),
                process.working_set_bytes.to_string(),
            )
        },
    );
    println!(
        "{} {} {} {} {} {} {} {} {} {:.3}/{:.3}/{:.3} {:.3}/{:.3}/{:.3} {:.3}/{:.3}/{:.3}",
        scenario.label(),
        row.versions,
        row.history_bin_bytes,
        bin_delta,
        row.memory.arcs,
        row.memory.bytes,
        memory_delta,
        process.0,
        process.1,
        milliseconds(row.ui_snapshot.median),
        milliseconds(row.ui_snapshot.min),
        milliseconds(row.ui_snapshot.max),
        milliseconds(row.worker_build.median),
        milliseconds(row.worker_build.min),
        milliseconds(row.worker_build.max),
        milliseconds(row.serialize.median),
        milliseconds(row.serialize.min),
        milliseconds(row.serialize.max),
    );
}

/// 空の履歴から `scenario` の操作を積み、`points` (昇順) の各点で測って 1 行ずつ出力する。
pub(crate) fn run_scenario(
    scenario: GrowthScenario,
    points: &[usize],
    sample_process: bool,
) -> Vec<Measurement> {
    let mut run = GrowthRun::new(scenario);
    let mut rows: Vec<Measurement> = Vec::new();
    println!("# scenario {scenario:?}");
    print_header();
    for &point in points {
        assert!(point >= run.pushed(), "測る点は昇順");
        run.grow_to(point);
        assert_eq!(run.pushed(), point);
        assert_eq!(run.history().versions().len(), point + 1);
        let row = measure(&run, sample_process);
        print_row(scenario, rows.last(), &row);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_model::{NoteMatches, SongMap, SongMapPoint};

    const MAIN: TrackId = TrackId(2);
    const HARMONY: TrackId = TrackId(3);

    /// 共有しない複製。 `Document` を `Arc` ごと作り直す (`Document::clone` は `Track` と `Phrase` の `Arc` を共有する)。
    fn deep_copy(doc: &Document) -> Document {
        let tracks = doc
            .tracks()
            .iter()
            .map(|track| {
                let mut copy: Track = (**track).clone();
                if let Some(analysis) = &track.analysis {
                    let phrases = analysis
                        .phrases
                        .iter()
                        .map(|phrase| {
                            let notes: Vec<Note> = phrase.notes().to_vec();
                            Arc::new(Phrase::new(notes).expect("元のフレーズと同じ音符の列"))
                        })
                        .collect();
                    copy.analysis = Some(VocalAnalysis {
                        phrases,
                        ..analysis.clone()
                    });
                }
                Arc::new(copy)
            })
            .collect();
        let copy = Document::from_parts(tracks, doc.next_track_id())
            .with_song_key(*doc.song_key())
            .with_tempo(doc.tempo().clone())
            .with_analyzed_karaoke(doc.analyzed_karaoke())
            .with_auto_pitch(doc.auto_pitch().cloned())
            .with_transpose_semitones(doc.transpose_semitones());
        doc.song_maps()
            .iter()
            .fold(copy, |copy, map| copy.with_song_map(map.clone()))
    }

    fn counts(doc: &Document, id: TrackId) -> (usize, usize) {
        let track = doc.tracks().iter().find(|track| track.id == id);
        let analysis = track.and_then(|track| track.analysis.as_ref());
        let phrases = analysis.map_or(0, |analysis| analysis.phrases.len());
        let notes = analysis.map_or(0, |analysis| {
            analysis
                .phrases
                .iter()
                .map(|phrase| phrase.notes().len())
                .sum()
        });
        (notes, phrases)
    }

    #[test]
    fn history_memory_counts_a_shared_arc_once() {
        let first = Arc::new(growth_document());
        let one = history_memory(std::slice::from_ref(&first));
        // Document 1 + Track 3 + Phrase 80 + 40
        assert_eq!(one.arcs, 1 + 3 + 120);
        assert!(one.bytes > 0);

        // 1 つの音符だけを変えた版は、Document・変えたトラック・変えたフレーズの 3 つだけを足す
        let registry = registry_with("history-growth-shared", &[(1, 48000, 10), (2, 48000, 10)]);
        let command = Command::SetNoteCenters {
            track: MAIN,
            centers: vec![(NoteId(1), Cents(6000.0))],
        };
        let second = Arc::new(
            command
                .apply_to(&first, &registry.registry)
                .expect("音符の中心音高を変える"),
        );
        let two = history_memory(&[Arc::clone(&first), Arc::clone(&second)]);
        assert_eq!(two.arcs, one.arcs + 3);
        assert!(two.bytes > one.bytes);
        assert!(two.bytes - one.bytes < one.bytes / 10);

        // 同じ Arc を 2 回並べても 1 回だけ数える
        let twice = history_memory(&[Arc::clone(&first), Arc::clone(&first)]);
        assert_eq!(twice, one);
    }

    /// `doc` のメインのボーカルを `edit` で変えて、新しい `Arc` に置いた版。
    fn with_main_edited(doc: &Document, edit: impl FnOnce(&mut Track)) -> Arc<Document> {
        let track = doc.tracks().iter().find(|track| track.id == MAIN_TRACK);
        let mut track = Track::clone(track.expect("メインのボーカルがある"));
        edit(&mut track);
        Arc::new(doc.with_track_replaced(track).expect("置き換える"))
    }

    #[test]
    fn history_memory_counts_a_shared_match_table_once() {
        // 相手が 2 個の行と、0 個の行
        let table = || {
            let row = |note: u64, partners: Vec<NoteId>| NoteMatch {
                note: NoteId(note),
                reference: TrackId(9),
                partners,
            };
            NoteMatches::new(vec![row(1, vec![NoteId(1), NoteId(2)]), row(2, Vec::new())])
                .expect("表を作れる")
        };
        let base = growth_document();
        let empty = with_main_edited(&base, |track| track.note_matches = NoteMatches::default());
        let matched = with_main_edited(&base, |track| track.note_matches = table());
        let without = history_memory(std::slice::from_ref(&empty));
        assert_eq!(without.arcs, 1 + 3 + 120, "空の表は数えない");
        let one = history_memory(std::slice::from_ref(&matched));
        assert_eq!(one.arcs, without.arcs + 1);
        // 表の `Arc` と行の列、行ごとの相手の列
        assert_eq!(
            one.bytes - without.bytes,
            2 * size_of::<usize>()
                + size_of::<Vec<NoteMatch>>()
                + 2 * size_of::<NoteMatch>()
                + 2 * size_of::<NoteId>()
        );

        // 音量だけを変えた版は表を共有するので、Document とトラックの 2 つだけを足す
        let louder = with_main_edited(&matched, |track| track.volume_db = 3.0);
        let shared = history_memory(&[Arc::clone(&matched), louder]);
        assert_eq!(shared.arcs, one.arcs + 2);

        // 値が同じでも、共有していない表は別々に数える
        let rebuilt = with_main_edited(&matched, |track| track.note_matches = table());
        let unshared = history_memory(&[Arc::clone(&matched), rebuilt]);
        assert_eq!(unshared.arcs, one.arcs + 3);
    }

    #[test]
    fn history_memory_counts_unshared_copies_twice() {
        let points = [0.0, 1.0]
            .map(|seconds| SongMapPoint {
                source: Seconds(seconds),
                mapped: Seconds(seconds * 2.0),
            })
            .to_vec();
        let map = SongMap::new(SourceHash([1; 32]), SourceHash([2; 32]), points).expect("対応");
        let original = growth_document().with_song_map(map);
        let first = Arc::new(deep_copy(&original));
        let second = Arc::new(deep_copy(&original));
        assert_eq!(*first, original, "複製は中身が同じ");
        // 内容が等しくても、共有していなければ別々に数える
        assert_eq!(*first, *second);
        let one = history_memory(std::slice::from_ref(&first));
        assert_eq!(one.arcs, 1 + 3 + 120);
        let both = history_memory(&[Arc::clone(&first), Arc::clone(&second)]);
        assert_eq!(both.arcs, 2 * one.arcs);
        assert_eq!(both.bytes, 2 * one.bytes);
    }

    #[test]
    fn growth_document_has_the_scenario_scale() {
        let doc = growth_document();
        assert_eq!(doc.tracks().len(), 3);
        assert_eq!(doc.tracks()[0].role, TrackRole::Karaoke);
        assert!(doc.tracks()[0].analysis.is_none());
        assert_eq!(counts(&doc, MAIN), (600, 80));
        assert_eq!(counts(&doc, HARMONY), (300, 40));
        assert_eq!(doc.key(), Some(key_of(0, KeyMode::Major)));
        let first_note = doc.tracks()[1]
            .analysis
            .as_ref()
            .map(|analysis| analysis.phrases[0].notes()[0].src.start);
        assert_eq!(first_note, Some(SourceFrame(0)));
    }

    #[test]
    fn summarize_takes_median_min_and_max() {
        let samples: Vec<Duration> = [5u64, 1, 9, 3, 7]
            .iter()
            .map(|millis| Duration::from_millis(*millis))
            .collect();
        let summary = summarize(samples);
        assert_eq!(summary.median, Duration::from_millis(5));
        assert_eq!(summary.min, Duration::from_millis(1));
        assert_eq!(summary.max, Duration::from_millis(9));
    }

    #[test]
    fn parse_process_memory_reads_private_then_working_set() {
        assert_eq!(
            parse_process_memory("123456\r\n7890\r\n"),
            Some(ProcessMemory {
                private_bytes: 123_456,
                working_set_bytes: 7_890
            })
        );
        assert_eq!(parse_process_memory(""), None);
        assert_eq!(parse_process_memory("123\r\nabc\r\n"), None);
        assert_eq!(parse_process_memory("123\r\n"), None);
    }

    const ALL_SCENARIOS: [GrowthScenario; 5] = [
        GrowthScenario::SingleNote,
        GrowthScenario::PitchCorrection,
        GrowthScenario::Offset,
        GrowthScenario::Mixed,
        GrowthScenario::TimingCorrection,
    ];

    #[test]
    fn every_scenario_pushes_a_new_version_for_each_operation() {
        for scenario in ALL_SCENARIOS {
            let mut run = GrowthRun::new(scenario);
            run.grow_to(30);
            assert_eq!(run.pushed(), 30, "{scenario:?}");
            let versions = run.history().versions();
            assert_eq!(versions.len(), 31, "{scenario:?}");
            for pair in versions.windows(2) {
                assert!(!Arc::ptr_eq(&pair[0], &pair[1]), "{scenario:?}");
                assert_ne!(*pair[0], *pair[1], "{scenario:?}");
            }
        }
    }

    #[test]
    fn pitch_correction_scenario_sets_the_key_first_then_alternates() {
        let mut run = GrowthRun::new(GrowthScenario::PitchCorrection);
        run.grow_to(4);
        let versions = run.history().versions();
        assert_eq!(versions.len(), 5);
        assert_eq!(versions[0].key(), Some(key_of(0, KeyMode::Major)));
        assert_eq!(versions[1].key(), Some(key_of(2, KeyMode::Major)));
        assert!(versions[1].auto_pitch().is_none());
        assert!(versions[2].auto_pitch().is_some());
        assert!(versions[3].auto_pitch().is_none());
        assert!(versions[4].auto_pitch().is_some());
        assert_eq!(run.counts().correction, 3);
    }

    #[test]
    fn mixed_scenario_uses_the_three_kinds_in_the_planned_ratio() {
        let mut run = GrowthRun::new(GrowthScenario::Mixed);
        run.grow_to(1000);
        let counts = run.counts();
        assert_eq!(counts.single_note + counts.correction + counts.offset, 1000);
        assert!((850..=950).contains(&counts.single_note), "{counts:?}");
        assert!((20..=80).contains(&counts.correction), "{counts:?}");
        assert!((20..=80).contains(&counts.offset), "{counts:?}");
    }

    #[test]
    fn timing_correction_scenario_writes_new_values_to_every_note_in_each_version() {
        let mut run = GrowthRun::new(GrowthScenario::TimingCorrection);
        run.grow_to(3);
        let versions = run.history().versions();
        assert_eq!(versions.len(), 4);
        // 版の、メインとハモリのすべての音符の (自動の値の開始 − src の開始、長さは src と同じか)
        let shifts = |doc: &Document| -> Vec<Option<(i64, bool)>> {
            [MAIN, HARMONY]
                .iter()
                .flat_map(|&id| {
                    let track = doc.tracks().iter().find(|track| track.id == id);
                    let analysis = track.and_then(|track| track.analysis.as_ref());
                    analysis
                        .into_iter()
                        .flat_map(|analysis| &analysis.phrases)
                        .flat_map(|phrase| phrase.notes())
                })
                .map(|note| {
                    note.timing.quantize.map(|value| {
                        let shift = value.start.0 - note.src.start.0 as i64;
                        (shift, value.len.0 == NOTE_LEN_FRAMES)
                    })
                })
                .collect()
        };
        let records = |doc: &Document| {
            [MAIN, HARMONY].map(|id| {
                doc.auto_pitch()
                    .and_then(|record| record.tracks.get(&id))
                    .and_then(|correction| correction.timing.clone())
            })
        };
        for (version, doc) in versions.iter().enumerate().skip(1) {
            let written = shifts(doc);
            assert_eq!(written.len(), 900, "版 {version}");
            for value in &written {
                // ±1〜20 ms (48000 Hz で 48〜960 フレーム)
                assert!(
                    value.is_some_and(|(shift, same_len)| {
                        same_len && (48..=960).contains(&shift.abs())
                    }),
                    "版 {version}: {value:?}"
                );
            }
            assert!(
                written.iter().flatten().any(|(shift, _)| *shift > 0),
                "版 {version}: 後ろへ動く値がある"
            );
            assert!(
                written.iter().flatten().any(|(shift, _)| *shift < 0),
                "版 {version}: 前へ動く値がある"
            );
            assert!(
                records(doc).iter().all(Option::is_some),
                "版 {version}: 記録"
            );
        }
        for pair in versions[1..].windows(2) {
            assert!(
                shifts(&pair[0])
                    .iter()
                    .zip(&shifts(&pair[1]))
                    .all(|(before, after)| before != after),
                "すべての音符の値が前の版と違う"
            );
            assert_ne!(records(&pair[0]), records(&pair[1]), "版ごとに記録が違う");
        }
        assert_eq!(run.counts().timing, 3);
    }

    #[test]
    fn timing_correction_values_of_a_phrase_do_not_repeat_within_the_measured_versions() {
        // 同じ中身のフレーズは履歴が 1 つにまとめる。 値の列が繰り返すと、版あたりの増えを小さく測ってしまう
        let doc = growth_document();
        let phrase_len = doc.tracks()[1]
            .analysis
            .as_ref()
            .map_or(0, |analysis| analysis.phrases[0].notes().len());
        let mut seen = HashSet::new();
        for round in 0..10_000u64 {
            let values: Vec<i64> = growth_quantizes(&doc, MAIN, round)
                .into_iter()
                .take(phrase_len)
                .filter_map(|(_, value)| value.map(|value| value.start.0))
                .collect();
            assert_eq!(values.len(), 8, "回 {round}");
            assert!(seen.insert(values), "回 {round} の値が前の回と同じ");
        }
    }

    #[test]
    fn run_scenario_returns_a_row_for_each_point() {
        let rows = run_scenario(GrowthScenario::Offset, &[0, 3, 6], false);
        let versions: Vec<usize> = rows.iter().map(|row| row.versions).collect();
        assert_eq!(versions, [0, 3, 6]);
        assert!(rows[0].history_bin_bytes > 0);
        assert!(rows[1].history_bin_bytes > rows[0].history_bin_bytes);
        assert!(rows[2].history_bin_bytes > rows[1].history_bin_bytes);
        assert!(rows[1].memory.arcs > rows[0].memory.arcs);
        assert!(rows[0].process.is_none());
    }

    #[test]
    fn ui_snapshot_copies_every_version_and_the_registry_sources() {
        let mut run = GrowthRun::new(GrowthScenario::Offset);
        run.grow_to(5);
        let snapshot = ui_snapshot(
            run.history(),
            &run.registry.registry,
            &run.pitch_marks,
            &run.vocal_alignments,
            &run.song_alignments,
        );
        assert_eq!(snapshot.versions.len(), 6);
        for (copy, original) in snapshot.versions.iter().zip(run.history().versions()) {
            assert!(Arc::ptr_eq(copy, original));
        }
        assert_eq!(snapshot.sources.len(), 3);
        // 解析を持つ 2 つのトラック (メインとハモリ) の組のピッチマークを含む。 解析のフレームの値のストアは空
        assert_eq!(snapshot.pitch_marks.len(), 2);
        assert!(snapshot.analysis.is_empty());
        // 歌ってみたボーカルの 2 つのトラックの、試した結果を含む
        assert_eq!(snapshot.vocal_alignments.len(), 2);
        // 版にオリジナルのトラックはないので、曲の試した結果は含まない
        assert!(snapshot.song_alignments.is_empty());
    }

    #[test]
    fn growth_pitch_mark_store_holds_a_pair_for_each_track_with_an_analysis() {
        let doc = growth_document();
        let store = growth_pitch_mark_store(&doc);
        for id in [MAIN, HARMONY] {
            let track = doc.tracks().iter().find(|track| track.id == id).unwrap();
            let analysis = track.analysis.as_ref().unwrap();
            assert!(store.contains(&track.source, &analysis.frames), "{id:?}");
        }
        // 解析のないカラオケのトラックの組は持たない
        assert_eq!(store.referenced_by(&[Arc::new(doc)]).len(), 2);
    }

    #[test]
    fn growth_per_version_divides_the_difference_by_the_versions_between() {
        assert_eq!(growth_per_version(None, 500, 1000), "-");
        assert_eq!(growth_per_version(Some((0, 1000)), 500, 2000), "2.0");
        assert_eq!(growth_per_version(Some((500, 3000)), 1000, 2000), "-2.0");
        assert_eq!(growth_per_version(Some((500, 1000)), 500, 1000), "-");
    }

    // ---- 計測 (release で手で実行する) ----

    #[test]
    #[ignore = "計測。 release で `--ignored` を付けて手で実行する"]
    fn history_growth_a_single_note() {
        run_scenario(GrowthScenario::SingleNote, &MEASURE_POINTS, true);
    }

    #[test]
    #[ignore = "計測。 release で `--ignored` を付けて手で実行する"]
    fn history_growth_b_pitch_correction() {
        run_scenario(GrowthScenario::PitchCorrection, &MEASURE_POINTS, true);
    }

    #[test]
    #[ignore = "計測。 release で `--ignored` を付けて手で実行する"]
    fn history_growth_c_offset() {
        run_scenario(GrowthScenario::Offset, &MEASURE_POINTS, true);
    }

    #[test]
    #[ignore = "計測。 release で `--ignored` を付けて手で実行する"]
    fn history_growth_m_mixed() {
        run_scenario(GrowthScenario::Mixed, &MEASURE_POINTS, true);
    }

    #[test]
    #[ignore = "計測。 release で `--ignored` を付けて手で実行する"]
    fn history_growth_t_timing_correction() {
        run_scenario(GrowthScenario::TimingCorrection, &MEASURE_POINTS, true);
    }
}
