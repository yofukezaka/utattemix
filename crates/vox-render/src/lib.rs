//! vox-render: ドキュメントから音声を作るレンダリングとキャッシュ。

mod cache;
mod plan;
mod segment;

pub use cache::{ALGORITHM_VERSION, RenderCache, SegmentKey};
pub use plan::{PlannedSegment, plan_segments};
pub use segment::{Segment, SourceSamples};
