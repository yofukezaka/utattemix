//! レンダリングの単位 (セグメント) と、ソースのサンプルの読み出し口。

use std::sync::Arc;

use vox_model::{FrameCount, SourceFrame, SourceRange};

/// ソースのサンプルを読む口。 vox-core が vox-io の `PcmMap` を包んで実装する。
pub trait SourceSamples: Send + Sync {
    /// インターリーブされた全サンプル。 長さは `frames() × channels()`。 同じオブジェクトに対して、
    /// 呼ぶたびに同じメモリを指す (オブジェクトが生きている間、場所も内容も変わらない)。
    fn interleaved(&self) -> &[f32];
    fn channels(&self) -> u16;
    fn sample_rate(&self) -> u32;
    /// フレーム数 (サンプル数 / チャンネル数)。
    fn frames(&self) -> FrameCount;
}

/// レンダリング済みの区間。 サンプルはコピーせず、ソースの範囲を参照する。
pub struct Segment {
    data: Arc<dyn SourceSamples>,
    range: SourceRange,
}

impl Segment {
    /// `range` はソースのフレーム数に収まるよう切り詰める。
    pub(crate) fn new(data: Arc<dyn SourceSamples>, range: SourceRange) -> Segment {
        let end = range.end.min(SourceFrame(data.frames().0));
        let start = range.start.min(end);
        Segment {
            data,
            range: SourceRange { start, end },
        }
    }

    /// セグメントのインターリーブされたサンプル。
    pub fn samples(&self) -> &[f32] {
        let channels = usize::from(self.data.channels());
        let start = self.range.start.0 as usize * channels;
        let end = self.range.end.0 as usize * channels;
        &self.data.interleaved()[start..end]
    }

    pub fn channels(&self) -> u16 {
        self.data.channels()
    }

    pub fn sample_rate(&self) -> u32 {
        self.data.sample_rate()
    }

    pub fn frames(&self) -> FrameCount {
        self.range.len()
    }
}
