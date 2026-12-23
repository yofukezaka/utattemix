//! vox-render: ドキュメントから音声を作るレンダリングとキャッシュ。

mod cache;
mod drawn;
mod gap_render;
mod plan;
#[cfg(test)]
mod reference_curve;
mod renderer;
mod segment;
mod target;
#[cfg(test)]
mod test_fixture;
mod time_key;
mod time_plan;
mod time_render;

pub use cache::{DEFAULT_RENDER_CACHE_BYTES, RenderCache, RenderKey, SourceKeyed};
pub use gap_render::{GAP_METHOD, GapRenderInput, render_gap};
pub use plan::{PlannedSegment, phrase_render_range, phrase_render_ranges, plan_segments};
pub use renderer::{PhraseRenderInput, PsolaRenderer, RenderedSegment, VoiceRenderer};
pub use segment::{Segment, SourceSamples};
pub use target::{
    FrameWindow, pitch_shift_curve, pitch_shift_curve_in, target_pitch_curve,
    target_pitch_curve_in, target_pitch_curve_window,
};
pub use time_key::{GapKey, TimeRenderKey};
pub use time_plan::{
    TimePlanInput, TimePlannedKind, TimePlannedSegment, TimeRenderParams, plan_time_segments,
};
pub use time_render::{PsolaTimeRenderer, TimeRenderInput, TimeRenderedSegment, TimeVoiceRenderer};
