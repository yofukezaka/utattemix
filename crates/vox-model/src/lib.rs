//! vox-model: ドキュメントのデータ型と不変条件。

mod document;
mod source;
mod track;

pub use document::Document;
pub use source::{Source, SourceHash};
pub use track::{Track, TrackId, TrackRole, track_name_from_file_name};
