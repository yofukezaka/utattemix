//! 自動ピッチ補正の記録。

use std::collections::BTreeMap;

use crate::{MusicalKey, TrackId};

/// 自動ピッチ補正を最後に行ったときの記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoPitchRecord {
    /// 補正したトラックごとの、補正したときの有効なキー。 キーなしで補正したなら `None`。
    pub keys: BTreeMap<TrackId, Option<MusicalKey>>,
    /// 再解析で自動の値 (`center.auto` か `timing.quantize`) を 1 つ以上消したなら真。
    pub reanalyzed: bool,
}
