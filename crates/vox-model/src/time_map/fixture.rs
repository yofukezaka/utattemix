//! 時間マップのテストの共通の組み立て。 サンプルレート 1000 (1 フレーム = 1 ms) を前提にする。

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::analysis::fixtures::{layered, note1};
use crate::{
    AnalysisFrames, Cents, FrameClass, FrameCount, Layered, Note, NoteId, OutputSpan, Phrase,
    SourceFrame, SourceRange, TimingLayers, TrackFrame,
};

/// テストのサンプルレート。 1 フレーム = 1 ms なので、ミリ秒の値がそのままフレーム数になる。
pub(crate) const SAMPLE_RATE: u32 = 1000;

/// (長さ (フレーム数), 区別, 音量 dB) の続きを並べた解析のフレーム。 `Voiced` には F0 `Cents(6000.0)` を入れる。
pub(crate) fn frames(runs: &[(u64, FrameClass, f32)], hop: u32) -> AnalysisFrames {
    let mut f0 = Vec::new();
    let mut probability = Vec::new();
    let mut loudness = Vec::new();
    let mut class = Vec::new();
    for &(len, kind, db) in runs {
        for _ in 0..len {
            f0.push((kind == FrameClass::Voiced).then_some(Cents(6000.0)));
            probability.push(if kind == FrameClass::Voiced { 1.0 } else { 0.0 });
            loudness.push(db);
            class.push(kind);
        }
    }
    let drift = vec![None; class.len()];
    let built = AnalysisFrames::new(SAMPLE_RATE, hop, 1, f0, drift, probability, loudness, class);
    assert!(built.is_some(), "fixture の解析のフレームが不正");
    built.unwrap()
}

/// 元音源時刻 `[start, end)` の音符。 `manual` はなし。
pub(crate) fn note(id: u64, start: u64, end: u64) -> Note {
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
        modulation_scale: layered(1.0),
        drift_scale: layered(1.0),
        gain_db: layered(0.0),
        confidence: 1.0,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(i64::try_from(start).unwrap_or(i64::MAX)),
                len: FrameCount(end.saturating_sub(start)),
            },
            manual: None,
        },
        ..note1()
    }
}

/// `timing.manual` を (`start`, `len`) にした音符。
pub(crate) fn with_manual(mut note: Note, start: i64, len: u64) -> Note {
    note.timing.manual = Some(OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    });
    note
}

/// 音符の中を `Voiced`・-10 dB、間を `Silence`・-60 dB にした、長さ `n` のフレーム (ホップ 1)。
pub(crate) fn standard_frames(notes: &[(u64, u64)], n: u64) -> AnalysisFrames {
    let mut runs = Vec::new();
    let mut cursor = 0;
    for &(start, end) in notes {
        if start > cursor {
            runs.push((start - cursor, FrameClass::Silence, -60.0));
        }
        runs.push((end - start, FrameClass::Voiced, -10.0));
        cursor = end;
    }
    if n > cursor {
        runs.push((n - cursor, FrameClass::Silence, -60.0));
    }
    frames(&runs, 1)
}

/// 音符の列を 1 つのフレーズにして、`TimeMapInput::phrases` に渡せる形にする。 音符が空なら空の列。
pub(crate) fn phrases(notes: Vec<Note>) -> Vec<Arc<Phrase>> {
    match Phrase::new(notes) {
        Some(phrase) => vec![Arc::new(phrase)],
        None => Vec::new(),
    }
}

/// 既定の数値の組とテストのサンプルレートで、`notes` を 1 つのフレーズにして時間マップを求める。
pub(crate) fn resolve_default(
    notes: Vec<Note>,
    frames: Option<&AnalysisFrames>,
    source_len: u64,
) -> super::TimeMap {
    resolve_in_phrases(vec![notes], frames, source_len)
}

/// `resolve_default` と同じで、音符の列を複数のフレーズに分けて渡す。 空のフレーズは作らない。
pub(crate) fn resolve_in_phrases(
    groups: Vec<Vec<Note>>,
    frames: Option<&AnalysisFrames>,
    source_len: u64,
) -> super::TimeMap {
    let phrases: Vec<Arc<Phrase>> = groups.into_iter().flat_map(phrases).collect();
    let params = super::TimeMapParams::default();
    super::resolve_time_map(&super::TimeMapInput {
        phrases: &phrases,
        frames,
        source_len: FrameCount(source_len),
        sample_rate: SAMPLE_RATE,
        params: &params,
    })
}
