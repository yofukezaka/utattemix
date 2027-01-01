//! 曲の位置合わせを試した結果。 ドキュメントの版には入れず、曲ごとに 1 つ持つ。

use crate::{Seconds, SourceHash};

/// 曲の位置合わせを試した結果。 位置は「組の開始位置 − カラオケの開始位置」の秒。
#[derive(Debug, Clone, PartialEq)]
pub struct SongAlignmentRecord {
    pub song: SourceHash,
    pub karaoke: SourceHash,
    /// 反映する直前の相対の位置。
    pub original: Seconds,
    /// 合わなければ `None`。
    pub found: Option<SongAlignmentFound>,
}

/// 合った位置と、合い方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongAlignmentFound {
    /// 「組の開始位置 − カラオケの開始位置」の秒。
    pub position: Seconds,
    /// 一部だけが合った。
    pub partial: bool,
    /// テンポが違う。
    pub tempo_differs: bool,
}
