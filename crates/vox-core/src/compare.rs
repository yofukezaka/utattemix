//! 「比較して聴く」の設定の型。 UI の状態で、プロジェクトにもアプリの設定にも保存せず、Undo の履歴にも入れない
//! (ループと同じく、再生の状態 (`Playback`) が持つ)。

/// 比較対象。 補正後の音と聴き比べる音。 起動時は `None`。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CompareTarget {
    /// 比較しない。
    #[default]
    None,
    /// 補正前の音 (読み込んだ音源のまま)。
    Uncorrected,
    /// オリジナルの音 (Phase 4 まで選べない)。
    Original,
}
