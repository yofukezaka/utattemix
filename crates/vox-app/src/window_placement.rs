//! 初回のウィンドウの大きさ・位置・最大化

use eframe::egui;
use egui_winit::WindowGeometry;
use egui_winit::winit::dpi::{PhysicalPosition, PhysicalSize};
use egui_winit::winit::window::Window;

/// 初回のウィンドウの内側の大きさ (px)
pub const INITIAL_INNER_SIZE: egui::Vec2 = egui::vec2(1280.0, 720.0);

// 以下の 3 つは px (ピクセル数を表示倍率で割った値)
/// 最大化の判定に使う、左右の枠の幅の合計
const FRAME_WIDTH: f64 = 16.0;
/// 最大化の判定に使う、タイトルバーと枠の高さの合計
const FRAME_HEIGHT: f64 = 40.0;
/// モニターの下端にあると見込むタスクバーの高さ
const TASKBAR_HEIGHT: f64 = 48.0;

/// ウィンドウが開いたモニター。 左上と大きさはピクセル
#[derive(Clone, Copy)]
struct Monitor {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    scale: f64,
}

/// 初回のウィンドウの左上 (ピクセル) と、最大化するかどうか
#[derive(Debug, PartialEq)]
struct Placement {
    left: i32,
    top: i32,
    maximize: bool,
}

/// OS が報告した値からモニターを作る。 大きさが 0 なら、大きさが分からないので `None`
fn known_monitor(
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    scale: f64,
) -> Option<Monitor> {
    (size.width > 0 && size.height > 0).then_some(Monitor {
        left: position.x,
        top: position.y,
        width: size.width,
        height: size.height,
        scale,
    })
}

/// モニターと、枠を含むウィンドウの大きさ (ピクセル) から、左上と最大化するかどうかを決める
fn first_placement(monitor: Monitor, outer: (u32, u32)) -> Placement {
    let needed_width = f64::from(INITIAL_INNER_SIZE.x) + FRAME_WIDTH;
    let needed_height = f64::from(INITIAL_INNER_SIZE.y) + FRAME_HEIGHT + TASKBAR_HEIGHT;
    let maximize = f64::from(monitor.width) / monitor.scale < needed_width
        || f64::from(monitor.height) / monitor.scale < needed_height;
    // 余りの半分。 余りがないときは、モニターの左上に合わせる
    let half = |room: f64| (room / 2.0).max(0.0).floor() as i32;
    let room_x = f64::from(monitor.width) - f64::from(outer.0);
    let room_y = f64::from(monitor.height) - TASKBAR_HEIGHT * monitor.scale - f64::from(outer.1);
    Placement {
        left: monitor.left + half(room_x),
        top: monitor.top + half(room_y),
        maximize,
    }
}

/// 初回の位置を当て、収まらなければ最大化する。 ウィンドウが隠れている間 (アプリを作るとき) に呼ぶ。
/// 返すのは最大化の前の位置と大きさ。 モニターが分からなければ、何も変えずに今の値を返す
pub fn place_first_window(window: &Window) -> WindowGeometry {
    let Some(monitor) = window.current_monitor().and_then(|monitor| {
        known_monitor(monitor.position(), monitor.size(), monitor.scale_factor())
    }) else {
        return WindowGeometry::from_window(1.0, window);
    };
    let outer = window.outer_size();
    let placement = first_placement(monitor, (outer.width, outer.height));
    // 位置を変えると最大化が解けるので、最大化は後に行う
    window.set_outer_position(PhysicalPosition::new(placement.left, placement.top));
    let geometry = WindowGeometry::from_window(1.0, window);
    if placement.maximize {
        egui_winit::set_maximized(window, true);
    }
    geometry
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (左, 上, 幅, 高さ, 倍率) のモニター
    fn monitor(left: i32, top: i32, width: u32, height: u32, scale: f64) -> Monitor {
        Monitor {
            left,
            top,
            width,
            height,
            scale,
        }
    }

    /// 左上が (0, 0) のモニターで、最大化するかどうか
    fn maximizes(width: u32, height: u32, scale: f64, outer: (u32, u32)) -> bool {
        first_placement(monitor(0, 0, width, height, scale), outer).maximize
    }

    fn position(monitor: Monitor, outer: (u32, u32)) -> (i32, i32) {
        let placement = first_placement(monitor, outer);
        (placement.left, placement.top)
    }

    #[test]
    fn w1_width_boundary() {
        assert!(maximizes(1295, 2000, 1.0, (1296, 760)));
        assert!(!maximizes(1296, 2000, 1.0, (1296, 760)));
        // 判定に使うのは実際の窓の幅ではなく定数なので、窓が定数より狭くても変わらない
        assert!(maximizes(1295, 2000, 1.0, (1294, 760)));
    }

    #[test]
    fn w1_height_boundary() {
        // 窓の高さは実測の 759。 判定は定数の 760 を使うので、807 では最大化する
        assert!(maximizes(3000, 807, 1.0, (1296, 759)));
        assert!(!maximizes(3000, 808, 1.0, (1296, 759)));
    }

    #[test]
    fn w1_examples() {
        assert!(maximizes(1366, 768, 1.0, (1296, 759)));
        assert!(maximizes(1280, 800, 1.0, (1296, 759)));
        assert!(maximizes(1920, 1080, 1.5, (1296, 759)));
        assert!(!maximizes(1920, 1080, 1.25, (1296, 759)));
    }

    #[test]
    fn w1_scaled_boundary() {
        assert!(maximizes(1943, 3000, 1.5, (1944, 1140)));
        assert!(!maximizes(1944, 3000, 1.5, (1944, 1140)));
        assert!(maximizes(4000, 1211, 1.5, (1944, 1140)));
        assert!(!maximizes(4000, 1212, 1.5, (1944, 1140)));
    }

    #[test]
    fn w2_centered() {
        assert_eq!(
            position(monitor(0, 0, 1920, 1080, 1.0), (1296, 759)),
            (312, 136)
        );
    }

    #[test]
    fn w2_second_monitor() {
        assert_eq!(
            position(monitor(-1920, 200, 1920, 1080, 1.0), (1296, 759)),
            (-1608, 336)
        );
        assert_eq!(
            position(monitor(3440, -300, 1920, 1080, 1.0), (1296, 759)),
            (3752, -164)
        );
    }

    #[test]
    fn w2_scaled() {
        assert_eq!(
            position(monitor(0, 0, 1920, 1080, 1.25), (1618, 945)),
            (151, 37)
        );
    }

    #[test]
    fn w2_no_vertical_room_left() {
        assert_eq!(
            first_placement(monitor(0, 0, 1296, 808, 1.0), (1296, 760)),
            Placement {
                left: 0,
                top: 0,
                maximize: false
            }
        );
    }

    #[test]
    fn w4_stays_inside_the_monitor() {
        assert_eq!(
            first_placement(monitor(0, 0, 1366, 768, 1.0), (1296, 759)),
            Placement {
                left: 35,
                top: 0,
                maximize: true
            }
        );
        assert_eq!(
            first_placement(monitor(-1920, -1080, 1920, 1080, 1.5), (1944, 1139)),
            Placement {
                left: -1920,
                top: -1080,
                maximize: true
            }
        );
    }

    #[test]
    fn w4_a_monitor_without_a_size_is_unknown() {
        let known = |width, height| {
            known_monitor(
                PhysicalPosition::new(-1920, 200),
                PhysicalSize::new(width, height),
                1.5,
            )
            .map(|monitor| {
                (
                    monitor.left,
                    monitor.top,
                    monitor.width,
                    monitor.height,
                    monitor.scale,
                )
            })
        };
        assert_eq!(known(0, 1080), None);
        assert_eq!(known(1920, 0), None);
        assert_eq!(known(1920, 1080), Some((-1920, 200, 1920, 1080, 1.5)));
    }
}
