//! テストの基本の音符。

use std::collections::BTreeSet;

use vox_core::{
    Cents, FrameCount, Layered, Note, NoteId, OutputSpan, SourceFrame, SourceRange, TimingLayers,
    TrackFrame,
};

/// 基本の音符。 テストの音符は、これとの差分で書く。 中心 6000 セント、信頼度 1.0、タグなし。
/// `src` と `timing.base` は `start` から `len` フレーム。 手で直した値、自動の値、描いたカーブはなく、無音でもない。
pub(crate) fn base_note(id: u64, start: u64, len: u64) -> Note {
    let layered = |base: f64| Layered {
        base,
        auto: None,
        manual: None,
    };
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(start + len),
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
                start: TrackFrame(start as i64),
                len: FrameCount(len),
            },
            quantize: None,
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}
