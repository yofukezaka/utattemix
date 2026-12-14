//! 自動ピッチ補正の記録。

use crate::MusicalKey;

/// 自動ピッチ補正を最後に行ったときの記録。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoPitchRecord {
    /// 補正に使ったキー。 キーなしで補正したなら `None`。
    pub key: Option<MusicalKey>,
    /// 補正のあとに解析し直したなら真。
    pub reanalyzed: bool,
}
