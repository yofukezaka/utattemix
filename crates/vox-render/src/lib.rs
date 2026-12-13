//! vox-render: ドキュメントから音声を作るレンダリングとキャッシュ。

mod cache;
mod plan;
mod renderer;
mod segment;
mod target;

pub use cache::{ALGORITHM_VERSION, RenderCache, SegmentKey};
pub use plan::{PlannedSegment, plan_segments};
pub use renderer::{PhraseRenderInput, PsolaRenderer, RenderedSegment, VoiceRenderer};
pub use segment::{Segment, SourceSamples};
pub use target::{pitch_shift_curve, target_pitch_curve};
