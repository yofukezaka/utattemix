//! プロジェクトに保存する表示設定。 Undo/Redo の対象ではない。

use crate::time::Seconds;

/// 拡大率 (1 秒あたりのピクセル数) の下限。
pub const PIXELS_PER_SECOND_MIN: f64 = 0.5;
/// 拡大率の上限。
pub const PIXELS_PER_SECOND_MAX: f64 = 65536.0;
/// トラック一覧の幅の下限。
pub const TRACK_LIST_WIDTH_MIN: f64 = 120.0;
/// トラック一覧の幅の上限。
pub const TRACK_LIST_WIDTH_MAX: f64 = 480.0;
/// インスペクターの幅の下限。
pub const INSPECTOR_WIDTH_MIN: f64 = 200.0;
/// インスペクターの幅の上限。
pub const INSPECTOR_WIDTH_MAX: f64 = 480.0;

/// 各パネルの表示・非表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelVisibility {
    pub toolbar: bool,
    pub track_list: bool,
    pub inspector: bool,
    pub transport: bool,
    pub status: bool,
}

impl Default for PanelVisibility {
    fn default() -> Self {
        Self {
            toolbar: true,
            track_list: true,
            inspector: true,
            transport: true,
            status: true,
        }
    }
}

/// タイムラインの拡大率、表示開始時刻、各パネルの表示・非表示、トラック一覧とインスペクターの幅。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewSettings {
    /// 拡大率 (1 秒あたりのピクセル数)。
    pub pixels_per_second: f64,
    /// 表示開始時刻 (秒)。 0 以上。
    pub view_start: Seconds,
    pub panels: PanelVisibility,
    pub track_list_width: f64,
    pub inspector_width: f64,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            pixels_per_second: 100.0,
            view_start: Seconds(0.0),
            panels: PanelVisibility::default(),
            track_list_width: 200.0,
            inspector_width: 280.0,
        }
    }
}

impl ViewSettings {
    /// 各値を範囲の端にした設定を返す。 範囲の中の値は変えない。
    pub fn clamped(&self) -> ViewSettings {
        ViewSettings {
            pixels_per_second: self
                .pixels_per_second
                .clamp(PIXELS_PER_SECOND_MIN, PIXELS_PER_SECOND_MAX),
            view_start: self.view_start.max(Seconds(0.0)),
            panels: self.panels,
            track_list_width: self
                .track_list_width
                .clamp(TRACK_LIST_WIDTH_MIN, TRACK_LIST_WIDTH_MAX),
            inspector_width: self
                .inspector_width
                .clamp(INSPECTOR_WIDTH_MIN, INSPECTOR_WIDTH_MAX),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_f003_and_f005_defaults() {
        let view = ViewSettings::default();
        assert_eq!(view.pixels_per_second, 100.0);
        assert_eq!(view.view_start, Seconds(0.0));
        assert_eq!(view.track_list_width, 200.0);
        assert_eq!(view.inspector_width, 280.0);
        assert_eq!(
            view.panels,
            PanelVisibility {
                toolbar: true,
                track_list: true,
                inspector: true,
                transport: true,
                status: true,
            }
        );
    }

    fn with(edit: impl FnOnce(&mut ViewSettings)) -> ViewSettings {
        let mut view = ViewSettings::default();
        edit(&mut view);
        view.clamped()
    }

    #[test]
    fn clamped_pixels_per_second_has_both_edges() {
        assert_eq!(with(|v| v.pixels_per_second = 0.49).pixels_per_second, 0.5);
        assert_eq!(with(|v| v.pixels_per_second = 0.5).pixels_per_second, 0.5);
        assert_eq!(
            with(|v| v.pixels_per_second = 65536.0).pixels_per_second,
            65536.0
        );
        assert_eq!(
            with(|v| v.pixels_per_second = 65537.0).pixels_per_second,
            65536.0
        );
    }

    #[test]
    fn clamped_view_start_has_a_lower_edge_only() {
        assert_eq!(
            with(|v| v.view_start = Seconds(-0.5)).view_start,
            Seconds(0.0)
        );
        assert_eq!(
            with(|v| v.view_start = Seconds(0.0)).view_start,
            Seconds(0.0)
        );
        assert_eq!(
            with(|v| v.view_start = Seconds(36000.0)).view_start,
            Seconds(36000.0)
        );
        assert_eq!(
            with(|v| v.view_start = Seconds(1.0e9)).view_start,
            Seconds(1.0e9)
        );
    }

    #[test]
    fn clamped_track_list_width_has_both_edges() {
        assert_eq!(with(|v| v.track_list_width = 119.0).track_list_width, 120.0);
        assert_eq!(with(|v| v.track_list_width = 120.0).track_list_width, 120.0);
        assert_eq!(with(|v| v.track_list_width = 480.0).track_list_width, 480.0);
        assert_eq!(with(|v| v.track_list_width = 481.0).track_list_width, 480.0);
    }

    #[test]
    fn clamped_inspector_width_has_both_edges() {
        assert_eq!(with(|v| v.inspector_width = 199.0).inspector_width, 200.0);
        assert_eq!(with(|v| v.inspector_width = 200.0).inspector_width, 200.0);
        assert_eq!(with(|v| v.inspector_width = 480.0).inspector_width, 480.0);
        assert_eq!(with(|v| v.inspector_width = 481.0).inspector_width, 480.0);
    }

    #[test]
    fn clamped_keeps_the_panel_flags() {
        let view = with(|v| {
            v.panels.toolbar = false;
            v.panels.status = false;
        });
        assert!(!view.panels.toolbar);
        assert!(view.panels.track_list);
        assert!(!view.panels.status);
    }
}
