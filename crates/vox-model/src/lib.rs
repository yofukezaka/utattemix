//! vox-model: ドキュメントのデータ型と不変条件。

mod document;
mod source;
mod track;

pub use document::Document;
pub use source::{Source, SourceHash};
pub use track::{
    OFFSET_LIMIT_SECONDS, PAN_MAX, PAN_MIN, Track, TrackId, TrackRole, VOLUME_DB_MAX,
    VOLUME_DB_MIN, track_name_from_file_name,
};
