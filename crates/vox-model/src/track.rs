//! トラックと、その役割。

use crate::SourceHash;

/// トラックの役割。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackRole {
    Karaoke,
    OriginalMix,
    OriginalVocal,
    CoverVocal,
}

/// ドキュメントの中で一意なトラックの識別子。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackId(pub u64);

/// ドキュメントに並ぶトラック。ソースはハッシュで参照する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: TrackId,
    pub role: TrackRole,
    pub source: SourceHash,
    pub name: String,
}

/// ファイル名 (拡張子を含む) からトラックの名前を決める。
///
/// 最後の `.` より前の部分を名前にする。`.` がない場合と、最後の `.` より前が空になる場合
/// (`.wav` など) は、ファイル名全体を名前にする。
pub fn track_name_from_file_name(file_name: &str) -> String {
    match file_name.rfind('.') {
        Some(index) if index > 0 => file_name[..index].to_string(),
        _ => file_name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_strips_single_extension() {
        assert_eq!(track_name_from_file_name("sine.wav"), "sine");
    }

    #[test]
    fn name_strips_only_last_extension() {
        assert_eq!(track_name_from_file_name("a.b.wav"), "a.b");
    }

    #[test]
    fn name_without_dot_is_whole_file_name() {
        assert_eq!(track_name_from_file_name("noext"), "noext");
    }

    #[test]
    fn name_of_dot_only_prefix_keeps_file_name() {
        assert_eq!(track_name_from_file_name(".wav"), ".wav");
    }
}
