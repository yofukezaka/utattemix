//! 編集履歴 (版のスタック、上限なし) が長い作業でどう増えるかを測る (Issue #185、f084)。
//!
//! 計測のテストは `#[ignore]` で、release で手で実行する。
//! `cargo test -p vox-core --release history_growth -- --ignored --nocapture --test-threads=1`
//! CI で走るのは、数え方・筋書きの単体のテストだけである。

use std::collections::{BTreeSet, HashSet};
use std::mem::{size_of, size_of_val};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vox_io::project::serialize_history;
use vox_model::{
    AnalysisHash, Cents, ExpressionTag, FrameCount, FrameOffset, Layered, Note, NoteId, OutputSpan,
    Phrase, SourceFrame, SourceHash, SourceRange, TimingLayers, Track, TrackFrame, TrackId,
    TrackRole, ViewSettings, VocalAnalysis,
};

use crate::history::History;
use crate::project_session::build_project_data;
use crate::test_support::{TestRegistry, key_of, registry_with};
use crate::{Command, Document, KeyMode, Migrations, NoteScaleKind};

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

fn unit_layer() -> Layered<f64> {
    Layered {
        base: 1.0,
        auto: None,
        manual: None,
    }
}

/// 音符 `id` の解析値の中心音高。 どの音も C 長調の音階の上に乗らない (補正の値が必ず解析値と違う)。
pub(crate) fn growth_base_center(id: u64) -> f64 {
    5500.0 + ((id * 37) % 1100) as f64 + 0.5
}

/// 元音源の `start` から始まる音符。 手で直した値も補正の値もない。
fn growth_note(id: u64, start: u64) -> Note {
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(start + NOTE_LEN_FRAMES),
        },
        center: Layered {
            base: Cents(growth_base_center(id)),
            auto: None,
            manual: None,
        },
        modulation_scale: unit_layer(),
        drift_scale: unit_layer(),
        gain_db: Layered {
            base: 0.0,
            auto: None,
            manual: None,
        },
        confidence: 0.9,
        tags: if id.is_multiple_of(3) {
            BTreeSet::from([ExpressionTag::Vibrato])
        } else {
            BTreeSet::new()
        },
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(NOTE_LEN_FRAMES),
            },
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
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

/// `versions` の版が (共有を含めて) 届く `Document`・`Track`・`Phrase` を、`Arc` のポインターで重複を除いて数える。
/// それぞれ `size_of` と、持つ `Vec` などの要素の分を足す。 `Vec` の `capacity` は、公開の取り出し口が長さだけを返す
/// もの (`Document::tracks`・`Phrase::notes`・`CurveOverride::spans`) では長さで代える (作り直した列は長さと容量が等しい)。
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
}

impl GrowthScenario {
    fn label(self) -> &'static str {
        match self {
            GrowthScenario::SingleNote => "a",
            GrowthScenario::PitchCorrection => "b",
            GrowthScenario::Offset => "c",
            GrowthScenario::Mixed => "m",
        }
    }
}

/// 筋書きで積んだ操作の数 (キーを決める最初の操作は含めない)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OperationCounts {
    pub(crate) single_note: usize,
    pub(crate) correction: usize,
    pub(crate) offset: usize,
}

/// 筋書きを回して履歴を積む。 操作は `Command::apply_to` を本番と同じに使い、新しい版を作らない操作は panic で知らせる。
pub(crate) struct GrowthRun {
    scenario: GrowthScenario,
    history: History,
    registry: TestRegistry,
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
        GrowthRun {
            scenario,
            history: History::new(Arc::new(growth_document())),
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
            Command::ApplyPitchCorrection { amount: 1.0 }
        } else {
            Command::ClearPitchCorrection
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
    /// `build_project_data` (UI スレッドが全版を複製する時間)。
    pub(crate) build: TimeSummary,
    /// `serialize_history` (ワーカーの `encode_history`)。
    pub(crate) serialize: TimeSummary,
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
    let memory = history_memory(versions);
    let process = if sample_process {
        process_memory()
    } else {
        None
    };
    let sources = run.registry.registry.all_sources();
    let schema_version = Migrations::default().current_version();
    let mut build_times = Vec::with_capacity(TIMING_RUNS);
    let mut serialize_times = Vec::with_capacity(TIMING_RUNS);
    let mut history_bin_bytes = 0;
    for _ in 0..TIMING_RUNS {
        let start = Instant::now();
        let (data, history_data) = build_project_data(
            versions,
            position,
            &sources,
            &[],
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
        build: summarize(build_times),
        serialize: summarize(serialize_times),
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn print_header() {
    println!(
        "scenario versions history_bin_bytes delta_bytes_per_version arcs memory_bytes \
         private_bytes working_set_bytes \
         build_ms(median/min/max) serialize_ms(median/min/max)"
    );
}

fn print_row(scenario: GrowthScenario, previous: Option<&Measurement>, row: &Measurement) {
    let delta = match previous {
        Some(previous) if row.versions > previous.versions => {
            let grown = row.history_bin_bytes as f64 - previous.history_bin_bytes as f64;
            format!("{:.1}", grown / (row.versions - previous.versions) as f64)
        }
        _ => "-".to_string(),
    };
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
        "{} {} {} {} {} {} {} {} {:.3}/{:.3}/{:.3} {:.3}/{:.3}/{:.3}",
        scenario.label(),
        row.versions,
        row.history_bin_bytes,
        delta,
        row.memory.arcs,
        row.memory.bytes,
        process.0,
        process.1,
        milliseconds(row.build.median),
        milliseconds(row.build.min),
        milliseconds(row.build.max),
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
    use crate::test_support::{key_of, registry_with};
    use crate::{
        Command, Note, NoteId, Phrase, SourceFrame, Track, TrackId, TrackRole, VocalAnalysis,
    };
    use vox_model::Cents;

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
        Document::from_parts(tracks, doc.next_track_id())
            .with_key(doc.key())
            .with_auto_pitch(doc.auto_pitch())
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

    #[test]
    fn history_memory_counts_unshared_copies_twice() {
        let original = growth_document();
        let first = Arc::new(deep_copy(&original));
        let second = Arc::new(deep_copy(&original));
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
        assert_eq!(doc.key(), Some(key_of(0, crate::KeyMode::Major)));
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

    const ALL_SCENARIOS: [GrowthScenario; 4] = [
        GrowthScenario::SingleNote,
        GrowthScenario::PitchCorrection,
        GrowthScenario::Offset,
        GrowthScenario::Mixed,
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
        assert_eq!(versions[0].key(), Some(key_of(0, crate::KeyMode::Major)));
        assert_eq!(versions[1].key(), Some(key_of(2, crate::KeyMode::Major)));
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
}
