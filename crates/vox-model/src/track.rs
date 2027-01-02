//! トラックと、その役割。

use crate::{FrameCount, FrameOffset, NoteMatches, SourceHash, TrackKey, VocalAnalysis};

/// トラックの役割。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackRole {
    Karaoke,
    OriginalMix,
    OriginalVocal,
    OriginalKaraoke,
    CoverVocal,
}

impl TrackRole {
    /// オリジナルのトラック (原曲の完成音源、ボーカル、伴奏) かどうか。
    pub fn is_original(self) -> bool {
        match self {
            TrackRole::OriginalMix | TrackRole::OriginalVocal | TrackRole::OriginalKaraoke => true,
            TrackRole::Karaoke | TrackRole::CoverVocal => false,
        }
    }

    /// 解析結果を持てる役割 (歌ってみたボーカルとオリジナルボーカル) かどうか。
    pub fn holds_analysis(self) -> bool {
        match self {
            TrackRole::CoverVocal | TrackRole::OriginalVocal => true,
            TrackRole::Karaoke | TrackRole::OriginalMix | TrackRole::OriginalKaraoke => false,
        }
    }
}

/// ドキュメントの中で一意なトラックの識別子。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackId(pub u64);

/// 音量 (dB) の下限。
pub const VOLUME_DB_MIN: f64 = -60.0;
/// 音量 (dB) の上限。
pub const VOLUME_DB_MAX: f64 = 6.0;
/// パンの下限 (左端)。
pub const PAN_MIN: f64 = -1.0;
/// パンの上限 (右端)。
pub const PAN_MAX: f64 = 1.0;
/// 開始位置補正の上限 (秒)。 下限は符号を反転した値。
pub const OFFSET_LIMIT_SECONDS: i64 = 3600;

/// ドキュメントに並ぶトラック。ソースはハッシュで参照する。
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: TrackId,
    pub role: TrackRole,
    pub source: SourceHash,
    pub name: String,
    /// 音量 (dB)。 `VOLUME_DB_MIN` 以上 `VOLUME_DB_MAX` 以下。
    pub volume_db: f64,
    /// パン。 -1.0 (左) 以上 1.0 (右) 以下。
    pub pan: f64,
    /// フェードインの長さ (ソースのサンプルレートでのサンプル数)。 0 以上、トラックのフレーム数以下。
    pub fade_in: FrameCount,
    /// フェードアウトの長さ (同上)。
    pub fade_out: FrameCount,
    pub mute: bool,
    pub solo: bool,
    /// タイムラインに波形を描くか。 非表示でも再生する。
    pub visible: bool,
    /// 開始位置補正 (ソースのサンプルレートでのサンプル数)。 正なら後ろへ、負なら前へずらす。
    pub offset: FrameOffset,
    /// 開始位置を手で決めたか (手の印)。
    pub offset_by_hand: bool,
    /// `オリジナルと一緒に動かす`。 どの役割のトラックも持ち、分離の印のないオリジナルボーカルでだけ使う。
    pub follows_original: bool,
    /// このトラックのキー。
    pub key: TrackKey,
    /// 手で決めた、自分の音符とお手本の音符の対応。 歌ってみたボーカル以外は空。
    pub note_matches: NoteMatches,
    /// ボーカルの解析結果。 解析していないトラックと、解析結果を持てない役割 (`TrackRole::holds_analysis`) の
    /// トラックは `None`。
    pub analysis: Option<VocalAnalysis>,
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
    fn is_original_is_true_only_for_the_three_original_roles() {
        for (role, original) in [
            (TrackRole::Karaoke, false),
            (TrackRole::OriginalMix, true),
            (TrackRole::OriginalVocal, true),
            (TrackRole::OriginalKaraoke, true),
            (TrackRole::CoverVocal, false),
        ] {
            assert_eq!(role.is_original(), original, "{role:?}");
        }
    }

    #[test]
    fn only_vocal_tracks_hold_an_analysis() {
        for (role, holds) in [
            (TrackRole::Karaoke, false),
            (TrackRole::OriginalMix, false),
            (TrackRole::OriginalVocal, true),
            (TrackRole::OriginalKaraoke, false),
            (TrackRole::CoverVocal, true),
        ] {
            assert_eq!(role.holds_analysis(), holds, "{role:?}");
        }
    }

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
