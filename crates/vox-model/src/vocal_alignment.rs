//! 歌い出しを試した結果。 ドキュメントの版には入れず、トラックと音源の組ごとに 1 つ持つ (ADR 0045)。

use crate::{Seconds, SourceHash, TrackId};

/// 歌い出しを試した結果。 位置は、カラオケの開始位置に対する相対の秒。
#[derive(Debug, Clone, PartialEq)]
pub struct VocalAlignment {
    /// 試した歌ってみたボーカルのトラックと、その音源。
    pub track: TrackId,
    pub source: SourceHash,
    /// 突き合わせに使ったカラオケのトラックと、その音源。
    pub karaoke: TrackId,
    pub karaoke_source: SourceHash,
    /// 試す前の位置。
    pub original: Seconds,
    pub outcome: AlignmentOutcome,
}

/// 合う位置があったかどうか。
#[derive(Debug, Clone, PartialEq)]
pub enum AlignmentOutcome {
    NotFound,
    /// `best` は最も合う位置、`others` はほかの候補 (2 つまで)。
    Found {
        best: Seconds,
        others: Vec<Seconds>,
    },
}
