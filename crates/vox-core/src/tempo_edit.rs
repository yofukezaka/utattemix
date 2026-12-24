//! テンポ・拍子・キーの手の操作と、判定の反映の書き換えの規則。
//!
//! テンポの操作は、有効な区切りの列を写して変え、手の値に書く。 どの関数も、ドキュメントが変わらなければ `None`。

use vox_model::{
    Document, Grid, MusicalKey, SAME_TIME_SECONDS, Seconds, SongKey, SourceHash, TempoOrigin,
    TempoSection, TempoSections, TimeSignature, Track, TrackId, TrackTimebase,
};

use crate::registry::SourceRegistry;

/// 手で入力できる BPM の下限。 判定値と、保存された値には当てはめない。
pub const TEMPO_BPM_MIN: f64 = 20.0;
/// 手で入力できる BPM の上限。
pub const TEMPO_BPM_MAX: f64 = 400.0;

/// 起点の出力時刻の秒。 起点のトラックかソースがなければ `None`。
pub fn tempo_origin_seconds(doc: &Document, registry: &SourceRegistry) -> Option<Seconds> {
    match doc.tempo().origin {
        TempoOrigin::Fixed(seconds) => Some(seconds),
        TempoOrigin::Track(id) => {
            let track = doc.tracks().iter().find(|track| track.id == id)?;
            track_offset_seconds(track, registry)
        }
    }
}

/// `doc` の小節と拍の格子。 テンポがないか、起点の秒が求められなければ `None`。
pub(crate) fn grid_of(doc: &Document, registry: &SourceRegistry) -> Option<Grid> {
    let tempo = doc.tempo();
    let sections = tempo.layers.effective()?;
    let origin = tempo_origin_seconds(doc, registry)?;
    Some(Grid::new(sections, origin, tempo.time_signature))
}

/// トラックの開始位置補正の秒。 ソースが登録簿になければ `None`。
pub(crate) fn track_offset_seconds(track: &Track, registry: &SourceRegistry) -> Option<Seconds> {
    let sample_rate = registry.get(&track.source)?.sample_rate;
    Some(TrackTimebase::new(sample_rate, track.offset).offset_seconds())
}

/// 有効な区切りの列の中の、操作の位置。
struct Position {
    sections: Vec<TempoSection>,
    /// 操作の時刻を含む区切りの番号。
    index: usize,
    /// 起点からの秒。 区切りの始まりより前にはならない。
    time: f64,
}

/// 出力時刻 `at` の位置。 `at` が有限でない、テンポがない、起点の秒が求められなければ `None`。
fn locate(doc: &Document, registry: &SourceRegistry, at: Seconds) -> Option<Position> {
    if !at.0.is_finite() {
        return None;
    }
    let effective = doc.tempo().layers.effective()?;
    let time = at.0 - tempo_origin_seconds(doc, registry)?.0;
    let index = effective.index_at(Seconds(time));
    let sections = effective.as_slice().to_vec();
    let time = sections[index]
        .start
        .map_or(time, |start| time.max(start.0));
    Some(Position {
        sections,
        index,
        time,
    })
}

/// 小節の頭を置く位置。 `locate` の時刻を、吸い付きを使う区切りでは 8 分音符の位置にする。
fn locate_beat(doc: &Document, registry: &SourceRegistry, at: Seconds) -> Option<Position> {
    let mut position = locate(doc, registry, at)?;
    // 拍の位置が判定のままでも、使うカラオケが未判定の間は、前の曲の拍に吸い付かせない
    let analyzed = doc
        .used_karaoke()
        .is_none_or(|karaoke| doc.analyzed_karaoke() == Some(karaoke.id));
    if position.sections[position.index].on_detected_beats && analyzed {
        position.time = snapped(&position);
    }
    Some(position)
}

/// 区切りの範囲の中で、操作の時刻に最も近い 8 分音符の位置。 範囲の中に 1 つもなければ、操作の時刻のまま。
fn snapped(position: &Position) -> f64 {
    let section = &position.sections[position.index];
    let eighth = 30.0 / section.bpm;
    let lower = section
        .start
        .map_or(f64::NEG_INFINITY, |start| start.0 - SAME_TIME_SECONDS);
    let upper = position
        .sections
        .get(position.index + 1)
        .and_then(|next| next.start)
        .map_or(f64::INFINITY, |start| start.0 - SAME_TIME_SECONDS);
    let at_step = |step: f64| section.bar_start.0 + step * eighth;
    let steps_to = |time: f64| (time - section.bar_start.0) / eighth;

    // ちょうど中間は後ろの位置にする
    let mut nearest = at_step((steps_to(position.time) + 0.5).floor());
    if nearest < lower {
        nearest = at_step(steps_to(lower).ceil());
    } else if nearest >= upper {
        nearest = at_step(steps_to(upper).ceil() - 1.0);
    }
    if !(lower..upper).contains(&nearest) {
        return position.time;
    }
    section.start.map_or(nearest, |start| nearest.max(start.0))
}

/// `new` が `old` と同じ内容なら `None`。
fn changed(old: &Document, new: Document) -> Option<Document> {
    (!new.same_content(old)).then_some(new)
}

/// テンポの手の値を `sections` にした版。
fn with_manual_sections(doc: &Document, sections: Vec<TempoSection>) -> Option<Document> {
    let mut tempo = doc.tempo().clone();
    tempo.layers.manual = Some(TempoSections::new(sections)?);
    changed(doc, doc.with_tempo(tempo))
}

pub(crate) fn set_tempo_bpm(
    doc: &Document,
    registry: &SourceRegistry,
    at: Seconds,
    bpm: f64,
    keep_beats: bool,
) -> Option<Document> {
    if !at.0.is_finite() || !bpm.is_finite() {
        return None;
    }
    if keep_beats && !(TEMPO_BPM_MIN..=TEMPO_BPM_MAX).contains(&bpm) {
        return None;
    }
    let bpm = bpm.clamp(TEMPO_BPM_MIN, TEMPO_BPM_MAX);
    if doc.tempo().layers.effective().is_none() {
        if keep_beats {
            return None;
        }
        let section = TempoSection {
            start: None,
            bpm,
            bar_start: Seconds(0.0),
            on_detected_beats: false,
        };
        return with_manual_sections(doc, vec![section]);
    }
    let mut position = locate(doc, registry, at)?;
    let section = &mut position.sections[position.index];
    // 半分・2 倍は、拍の位置が判定した拍に乗ったままなので、印を残す
    if !keep_beats && section.bpm != bpm {
        section.on_detected_beats = false;
    }
    section.bpm = bpm;
    with_manual_sections(doc, position.sections)
}

pub(crate) fn set_bar_start(
    doc: &Document,
    registry: &SourceRegistry,
    at: Seconds,
) -> Option<Document> {
    let mut position = locate_beat(doc, registry, at)?;
    let section = &mut position.sections[position.index];
    // 起点の秒を引く丸めだけが違う時刻は、今の値を保つ
    if (position.time - section.bar_start.0).abs() > SAME_TIME_SECONDS {
        section.bar_start = Seconds(position.time);
    }
    with_manual_sections(doc, position.sections)
}

pub(crate) fn add_tempo_section(
    doc: &Document,
    registry: &SourceRegistry,
    at: Seconds,
) -> Option<Document> {
    let mut position = locate_beat(doc, registry, at)?;
    let current = position.sections[position.index];
    if current
        .start
        .is_some_and(|start| position.time - start.0 <= SAME_TIME_SECONDS)
    {
        return None;
    }
    let added = TempoSection {
        start: Some(Seconds(position.time)),
        bar_start: Seconds(position.time),
        ..current
    };
    position.sections.insert(position.index + 1, added);
    with_manual_sections(doc, position.sections)
}

pub(crate) fn remove_tempo_section(
    doc: &Document,
    registry: &SourceRegistry,
    at: Seconds,
) -> Option<Document> {
    let mut position = locate(doc, registry, at)?;
    if position.index == 0 {
        return None;
    }
    position.sections.remove(position.index);
    with_manual_sections(doc, position.sections)
}

pub(crate) fn reset_tempo(doc: &Document) -> Option<Document> {
    let mut tempo = doc.tempo().clone();
    tempo.layers.detected.as_ref()?;
    tempo.layers.manual = None;
    changed(doc, doc.with_tempo(tempo))
}

pub(crate) fn set_time_signature(
    doc: &Document,
    time_signature: TimeSignature,
) -> Option<Document> {
    let mut tempo = doc.tempo().clone();
    tempo.time_signature = time_signature;
    changed(doc, doc.with_tempo(tempo))
}

pub(crate) fn reset_key(doc: &Document) -> Option<Document> {
    let song_key = *doc.song_key();
    song_key.detected?;
    changed(
        doc,
        doc.with_song_key(SongKey {
            manual: None,
            ..song_key
        }),
    )
}

pub(crate) fn apply_karaoke_analysis(
    doc: &Document,
    track: TrackId,
    source: SourceHash,
    tempo: Option<&TempoSections>,
    key: Option<[MusicalKey; 3]>,
) -> Option<Document> {
    let karaoke = doc.used_karaoke()?;
    if karaoke.id != track || karaoke.source != source {
        return None;
    }
    let replaced = doc.analyzed_karaoke() != Some(track);
    let mut song_tempo = doc.tempo().clone();
    let mut song_key = *doc.song_key();
    // 判定できなかったほうは、同じカラオケの判定し直しなら前の値を残し、カラオケが替わるなら別の曲の値なので消す
    if tempo.is_some() || replaced {
        song_tempo.layers.detected = tempo.cloned();
    }
    if key.is_some() || replaced {
        song_key.detected = key;
    }
    // 両方とも判定できず、消す判定値もなければ、判定に使ったカラオケも書き換えない
    let nothing_to_erase = song_tempo.layers.detected == doc.tempo().layers.detected
        && song_key.detected == doc.song_key().detected;
    if tempo.is_none() && key.is_none() && nothing_to_erase {
        return None;
    }
    // 前の曲の拍に吸い付かせないため、手の値の区切りの印を消す
    if replaced && let Some(manual) = &song_tempo.layers.manual {
        let unmarked = manual.as_slice().iter().map(|section| TempoSection {
            on_detected_beats: false,
            ..*section
        });
        song_tempo.layers.manual = Some(TempoSections::new(unmarked.collect())?);
    }
    let next = doc
        .with_tempo(song_tempo)
        .with_song_key(song_key)
        .with_analyzed_karaoke(Some(track));
    changed(doc, next)
}
