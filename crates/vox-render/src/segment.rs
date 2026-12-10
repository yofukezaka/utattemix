//! レンダリングの単位 (セグメント) と、ソースのサンプルの読み出し口。

use std::sync::Arc;

/// ソースのサンプルを読む口。 vox-core が vox-io の `PcmMap` を包んで実装する。
pub trait SourceSamples: Send + Sync {
    /// インターリーブされた全サンプル。 長さは `frames() × channels()`。 同じオブジェクトに対して、
    /// 呼ぶたびに同じメモリを指す (オブジェクトが生きている間、場所も内容も変わらない)。
    fn interleaved(&self) -> &[f32];
    fn channels(&self) -> u16;
    fn sample_rate(&self) -> u32;
    /// フレーム数 (サンプル数 / チャンネル数)。
    fn frames(&self) -> u64;
}

/// ソース上のフレーム範囲 `[start, end)`。 Phase 1 はソース全体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClipRange {
    pub start: u64,
    pub end: u64,
}

/// レンダリング済みの区間。 サンプルはコピーせず、ソースの範囲を参照する。
pub struct Segment {
    data: Arc<dyn SourceSamples>,
    range: ClipRange,
}

impl Segment {
    /// `range` はソースのフレーム数に収まるよう切り詰める。
    pub(crate) fn new(data: Arc<dyn SourceSamples>, range: ClipRange) -> Segment {
        let end = range.end.min(data.frames());
        let start = range.start.min(end);
        Segment {
            data,
            range: ClipRange { start, end },
        }
    }

    /// セグメントのインターリーブされたサンプル。
    pub fn samples(&self) -> &[f32] {
        let channels = usize::from(self.data.channels());
        let start = self.range.start as usize * channels;
        let end = self.range.end as usize * channels;
        &self.data.interleaved()[start..end]
    }

    pub fn channels(&self) -> u16 {
        self.data.channels()
    }

    pub fn sample_rate(&self) -> u32 {
        self.data.sample_rate()
    }

    pub fn frames(&self) -> u64 {
        self.range.end - self.range.start
    }
}
