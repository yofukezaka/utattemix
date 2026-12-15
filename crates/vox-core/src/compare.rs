//! 「比較して聴く」の設定の型。 UI の状態で、プロジェクトにもアプリの設定にも保存せず、Undo の履歴にも入れない
//! (ループと同じく、再生の状態 (`Playback`) が持つ)。

use vox_engine::CompareRoute;
use vox_model::TrackRole;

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

/// 比較対象 `target` のときの、`role` のトラックの出力の形。 歌ってみたボーカルで、比較対象が補正前のときだけ
/// 補正前の音を重ねる (`Overlay`)。 ほかの役割のトラックと、比較なし・オリジナル (Phase 4 まで選べない) は `Off`。
pub(crate) fn compare_route(role: TrackRole, target: CompareTarget) -> CompareRoute {
    match (role, target) {
        (TrackRole::CoverVocal, CompareTarget::Uncorrected) => CompareRoute::Overlay,
        _ => CompareRoute::Off,
    }
}
