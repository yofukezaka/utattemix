//! タイミングの記録と、記録の線が今の線からずれたかの判定。 design doc (Phase 3 の 4 回目) の
//! `### 補正の記録と知らせ`。

use vox_model::{
    BeatResolution, Document, Grid, Note, ResolutionLine, SAME_TIME_SECONDS, Seconds,
    TimeSignature, TimingRecord, Track,
};

use crate::command::TimingRecordChange;
use crate::registry::SourceRegistry;
use crate::tempo_edit::{tempo_origin_seconds, track_offset_seconds};

/// 線の差がこれ (秒) 以上ならずれている。 ボーカルの端からこれ以内の線は、出入りを数えない。
const OFF_SECONDS: f64 = 0.001;
/// 線を比べる長さの上限 (秒)。 壊れたファイルの長さで、線の列が際限なく大きくならないようにする。
const COMPARED_SECONDS_LIMIT: f64 = 86_400.0;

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
    let length = length.min(COMPARED_SECONDS_LIMIT);
    let recorded = lines_of(record, length);
    let current = lines_of(&current, length);
    !(all_matched(&recorded, &current, length) && all_matched(&current, &recorded, length))
}

/// 記録の線のうち、ボーカル (長さ `length` 秒) の範囲と、その外側 1 ms にあるもの。 早い順。
fn lines_of(record: &TimingRecord, length: f64) -> Vec<ResolutionLine> {
    // 細かさの線は拍子によらない
    let grid = Grid::new(record.sections(), Seconds(0.0), TimeSignature::default());
    let range = Seconds(-OFF_SECONDS)..Seconds(length + OFF_SECONDS);
    grid.lines_in(range, record.resolution())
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

/// 選んだ音符だけの補正の後の記録の書き換え (design doc `**記録の書き方**` の表の 3〜6 行目)。 `others_moved` は、
/// 補正の後に、対象でない音符のうち、手で決めた音符を除いて、自動の値で開始が動いているものがあること。
/// 今の記録を作れなければ変えない。
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "タイミングの補正の計画が使うまで、呼び出し元がない"
    )
)]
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
    match divisor {
        1 => BeatResolution::Quarter,
        2 => BeatResolution::Eighth,
        3 => BeatResolution::EighthTriplet,
        4 => BeatResolution::Sixteenth,
        _ => BeatResolution::SixteenthTriplet,
    }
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
    let moved = |note: &Note| {
        note.timing.manual.is_none()
            && note
                .timing
                .quantize
                .is_some_and(|value| u64::try_from(value.start.0) != Ok(note.src.start.0))
    };
    track.analysis.as_ref().is_some_and(|analysis| {
        analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .any(moved)
    })
}
