//! vox-core: 編集セッション・コマンド処理・Undo/Redo・ジョブ管理・GUI 向け API。

mod command;
mod job;
mod peaks;
#[cfg(test)]
mod peaks_tests;
mod registry;
mod session;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod test_support;

pub use command::Command;
pub use job::{JobId, JobStatus};
pub use peaks::{PeakSource, WaveformPeaks, select_level, visible_range};
pub use registry::SourceRegistry;
pub use session::{ObserverHook, Session, SessionConfig, SessionEvent};
pub use vox_io::LoadError;
// `SessionConfig` に差し込む部品の型。 vox-app は vox-io に依存せず、テストの偽の部品を vox-core 経由で作る。
pub use vox_io::{
    AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, FileOps, FileStamp, Flow,
    LoadObserver, PcmMap, ReadSeek, RealFileOps, Stage,
};
pub use vox_model::{
    Document, Source, SourceHash, Track, TrackId, TrackRole, track_name_from_file_name,
};
