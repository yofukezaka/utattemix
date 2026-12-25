//! タイミングの記録と、記録の線が今の線からずれたかの判定。 design doc (Phase 3 の 4 回目) の
//! `### 補正の記録と知らせ`。

use vox_model::{
    BeatResolution, Document, Grid, Note, OutputSpan, ResolutionLine, SAME_TIME_SECONDS, Seconds,
    TimeSignature, TimingRecord, Track,
};

use crate::command::TimingRecordChange;
use crate::registry::SourceRegistry;
use crate::tempo_edit::{tempo_origin_seconds, track_offset_seconds};

/// 線の差がこれ (秒) 以上ならずれている。 ボーカルの端からこれ以内の線は、出入りを数えない。
const OFF_SECONDS: f64 = 0.001;
/// 線を比べる長さの上限 (秒)。
const COMPARED_SECONDS_LIMIT: f64 = 86_400.0;
/// 比べる長さに収める線のおよその本数の上限。 秒の上限とあわせて、壊れたファイルの長さと BPM で、線の列が確保できない
/// 大きさにならないようにする。
const COMPARED_LINES_LIMIT: f64 = 1_000_000.0;

/// 今の有効なテンポの区切りを、ボーカル `track` の元音源時刻の秒に直した記録。 テンポ、起点の秒、音源の登録の
/// どれかがないか、直した区切りが `TempoSections` の条件を満たさなければ `None`。
pub(crate) fn current_record(
    doc: &Document,
    registry: &SourceRegistry,
    track: &Track,
    resolution: BeatResolution,
) -> Option<TimingRecord> {
    let sections = doc.tempo().layers.effective()?;
    let origin = tempo_origin_seconds(doc, registry)?;
    let offset = track_offset_seconds(track, registry)?;
    let sections = sections.shifted(Seconds(origin.0 - offset.0))?;
    Some(TimingRecord::new(sections, resolution))
}

/// 記録の線と今の線が、記録の細かさで、ボーカルの長さの範囲でずれているか。 今の記録を作れなければ真。
/// 音源が登録簿にないボーカルは、長さが分からないので偽。
pub(crate) fn record_is_off(
    doc: &Document,
    registry: &SourceRegistry,
    track: &Track,
    record: &TimingRecord,
) -> bool {
    let Some(source) = registry.get(&track.source) else {
        return false;
    };
    let Some(current) = current_record(doc, registry, track, record.resolution()) else {
        return true;
    };
    let length = source.frames.0 as f64 / f64::from(source.sample_rate);
    let length = compared_seconds(record, &current, length);
    let recorded = lines_of(record, length);
    let current = lines_of(&current, length);
    !(all_matched(&recorded, &current, length) && all_matched(&current, &recorded, length))
}

/// 記録の線と今の線を比べる長さ (秒)。 ボーカルの長さ `length` を、秒の上限と、線の間隔が狭い方でも本数の上限に
/// 収まる長さで抑える。
pub(crate) fn compared_seconds(
    recorded: &TimingRecord,
    current: &TimingRecord,
    length: f64,
) -> f64 {
    let shortest = shortest_line_seconds(recorded).min(shortest_line_seconds(current));
    length
        .min(COMPARED_SECONDS_LIMIT)
        .min(shortest * COMPARED_LINES_LIMIT)
}

/// 記録の区切りの中で、最も短い線の間隔 (秒)。
fn shortest_line_seconds(record: &TimingRecord) -> f64 {
    let grid = record_grid(record);
    let per_quarter = f64::from(record.resolution().lines_per_quarter());
    // 4/4 の 1 拍は 4 分音符で、長さは格子が 1 ms 以上の有限の値に収める
    (0..grid.section_count())
        .map(|section| grid.beat_seconds(section) / per_quarter)
        .fold(f64::INFINITY, f64::min)
}

/// 記録の区切りの、起点 0 の格子。 細かさの線は拍子によらないので、4/4 にする。
fn record_grid(record: &TimingRecord) -> Grid {
    Grid::new(record.sections(), Seconds(0.0), TimeSignature::FourFour)
}

/// 記録の線のうち、ボーカル (長さ `length` 秒) の範囲と、その外側 1 ms にあるもの。 早い順。
fn lines_of(record: &TimingRecord, length: f64) -> Vec<ResolutionLine> {
    let range = Seconds(-OFF_SECONDS)..Seconds(length + OFF_SECONDS);
    record_grid(record).lines_in(range, record.resolution())
}

/// `lines` のうちボーカル (長さ `length` 秒) の端から 1 ms より内側の線が、どれも `others` のどれかと 1 ms 未満の
/// 差にあるか。 `lines` と `others` は早い順。
fn all_matched(lines: &[ResolutionLine], others: &[ResolutionLine], length: f64) -> bool {
    // 秒の丸めを許して、差が 1 ms ちょうどならずれとし、端から 1 ms ちょうどの線は端の側とする
    let near = OFF_SECONDS - SAME_TIME_SECONDS;
    let edge = OFF_SECONDS + SAME_TIME_SECONDS;
    let mut others = others.iter().map(|line| line.at.0).peekable();
    lines
        .iter()
        .map(|line| line.at.0)
        .filter(|&at| at > edge && at < length - edge)
        .all(|at| {
            while others.next_if(|&other| other <= at - near).is_some() {}
            others.peek().is_some_and(|&other| other < at + near)
        })
}

/// 選んだ音符だけの補正の後の記録の書き換え。 記録を変えない条件 (f182) に当たらないときだけ呼ぶ。
/// `others_moved` は、補正の後に、対象でない音符のうち、手で決めた音符を除いて、自動の値で開始が動いているものがあること。
/// ないときは今の記録に置き換える (記録がなければ足す)。 あるときは、記録がなければ今の記録を足し、記録の線が今の線と
/// ずれていれば変えず、ずれていなければ細かさを 2 つの細かさに共通する最も細かいものにする (同じなら変えない)。
/// 今の記録を作れなければ変えない。
pub(crate) fn record_after_selected(
    doc: &Document,
    registry: &SourceRegistry,
    track: &Track,
    resolution: BeatResolution,
    others_moved: bool,
) -> TimingRecordChange {
    let Some(current) = current_record(doc, registry, track, resolution) else {
        return TimingRecordChange::Keep;
    };
    match recorded_timing(doc, track) {
        // 前の線に合わせた音符が残る
        Some(recorded) if others_moved => {
            if record_is_off(doc, registry, track, recorded) {
                return TimingRecordChange::Keep;
            }
            let common = common_resolution(recorded.resolution(), current.resolution());
            if common == recorded.resolution() {
                return TimingRecordChange::Keep;
            }
            let record = TimingRecord::new(recorded.sections().clone(), common);
            TimingRecordChange::Set(Some(record))
        }
        _ => TimingRecordChange::Set(Some(current)),
    }
}

/// 2 つの細かさの線に共通する線を持つ、最も細かい細かさ。
fn common_resolution(first: BeatResolution, second: BeatResolution) -> BeatResolution {
    // 4 分音符の中の線の数の最大公約数
    let (mut divisor, mut rest) = (first.lines_per_quarter(), second.lines_per_quarter());
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    // `Auto` は 16 分と同じ本数なので除く。 本数の合う細かさがなければ、どの細かさにも線がある 4 分にする
    BeatResolution::ALL
        .into_iter()
        .filter(|&resolution| resolution != BeatResolution::Auto)
        .find(|resolution| resolution.lines_per_quarter() == divisor)
        .unwrap_or(BeatResolution::Quarter)
}

/// `track` のタイミングの記録。
fn recorded_timing<'a>(doc: &'a Document, track: &Track) -> Option<&'a TimingRecord> {
    doc.auto_pitch()?.tracks.get(&track.id)?.timing.as_ref()
}

/// 線とずれたトラックがあるか。 知らせるのは、タイミングの記録があり、手で決めておらず自動の値で開始が動いている
/// 音符を持つトラックだけ。 線を並べて比べるので、描画のたびには呼ばず、結果を版が変わるまで使い回す。
pub fn has_timing_off_the_lines(doc: &Document, registry: &SourceRegistry) -> bool {
    doc.tracks().iter().any(|track| {
        recorded_timing(doc, track).is_some_and(|record| {
            has_note_moved_by_auto(track) && record_is_off(doc, registry, track, record)
        })
    })
}

/// 手で決めていない音符で、自動の値の開始が `src` の開始と違うものがあるか。
fn has_note_moved_by_auto(track: &Track) -> bool {
    track.analysis.as_ref().is_some_and(|analysis| {
        analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .any(|note| moved_by_auto(note, note.timing.quantize))
    })
}

/// 自動の値が `quantize` のときに、音符 `note` が、手で決めておらず、自動の値で開始が `src` から動いているか。
pub(crate) fn moved_by_auto(note: &Note, quantize: Option<OutputSpan>) -> bool {
    note.timing.manual.is_none()
        && quantize.is_some_and(|value| u64::try_from(value.start.0) != Ok(note.src.start.0))
}
