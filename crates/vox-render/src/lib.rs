//! vox-render: ドキュメントから音声を作るレンダリングとキャッシュ。

mod cache;
mod segment;

pub use cache::{ALGORITHM_VERSION, RenderCache, SegmentKey};
pub use segment::{ClipRange, Segment, SourceSamples};
