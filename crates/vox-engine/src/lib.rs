//! vox-engine: リアルタイム再生・デバイス管理・ミキサー。
//!
//! エンジンはレンダリング済みのセグメント (`SegmentSamples`) だけを読み、ソースを直接は読まない。
//! vox-render にも vox-io にも依存しない (vox-core がセグメントを `SegmentSamples` に包んで渡す)。

mod cpal_output;
mod engine;
mod export;
mod fake_output;
mod mixer;
mod output;
mod prefetch;
mod queues;
mod reclaim;
mod resample;
mod snapshot;
#[cfg(test)]
mod test_support;
mod transport;

pub use cpal_output::CpalOutput;
pub use engine::{Engine, EngineConfig, EngineHandle, MAX_CALLBACK_FRAMES};
pub use export::{EXPORT_BLOCK_FRAMES, ExportBlock, ExportMixError, ExportMixer};
pub use fake_output::{FakeOutput, OpenRequest, fake_device};
pub use mixer::Mixer;
pub use output::{
    AudioOutput, DeviceInfo, ErrorNotifier, MAX_OUTPUT_RATE, MIN_OUTPUT_RATE, OpenError,
    OpenFailure, OutputStream, is_valid_output_rate,
};
pub use prefetch::{PrefetchWorker, Prefetcher};
pub use queues::{EngineError, EngineMessage};
pub use resample::{MAX_RESAMPLER_TRACKS, Resampler, ResamplerDelivery, ResamplerReuse};
pub use snapshot::{
    CompareRoute, PlaybackSegment, PlaybackSnapshot, SegmentContent, SegmentSamples, StreamLayer,
    TrackMix, TrackPlayback, track_end_frame,
};
pub use transport::{Transport, TransportCommand, TransportState};
pub use vox_dsp::INPUT_BUFFER_FRAMES;

/// テストでは、確保・解放の検出 (`assert_no_alloc`) を有効にする。 コールバックの外の確保は検出しない。
#[cfg(all(test, debug_assertions))]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;
