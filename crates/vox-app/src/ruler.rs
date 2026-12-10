//! 時間ルーラーの目盛りの間隔・ラベル・表示する目盛りの一覧。

use vox_core::Seconds;

use crate::time_axis::TimeAxis;

/// 目盛りの間隔の候補 (秒)。
const TICK_INTERVALS: [f64; 19] = [
    0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0,
    120.0, 300.0, 600.0,
];
/// 隣り合う目盛りの最小の間隔 (px)。
const MIN_TICK_SPACING_PX: f64 = 80.0;

/// 目盛りの間隔 (秒)。 `間隔 × 拡大率` が 80 以上になる最小の候補。
pub fn tick_interval(pixels_per_second: f64) -> f64 {
    TICK_INTERVALS
        .into_iter()
        .find(|interval| interval * pixels_per_second >= MIN_TICK_SPACING_PX)
        .unwrap_or(TICK_INTERVALS[TICK_INTERVALS.len() - 1])
}

/// 目盛りの番号 (0 秒から数えた何番目か) と間隔からラベルを作る。
pub fn tick_label(index: i64, interval: f64) -> String {
    // 目盛りの時刻 (番号 × 間隔) をミリ秒に四捨五入する (0.5 は 0 から遠い方。 `f64::round` と同じ)。
    let total_ms = (index as f64 * interval * 1000.0).round() as i64;
    let minutes = total_ms / 60_000;
    let seconds = total_ms / 1000 % 60;
    let millis = total_ms % 1000;
    if interval >= 1.0 {
        format!("{minutes}:{seconds:02}")
    } else if interval >= 0.1 {
        format!("{minutes}:{seconds:02}.{}", millis / 100)
    } else if interval >= 0.01 {
        format!("{minutes}:{seconds:02}.{:02}", millis / 10)
    } else {
        format!("{minutes}:{seconds:02}.{millis:03}")
    }
}

/// 表示範囲に描く目盛りの `(x, ラベル)`。 x が 0 以上、表示幅未満のものだけ。
pub fn visible_ticks(vp: &TimeAxis) -> Vec<(f64, String)> {
    let interval = tick_interval(vp.pixels_per_second);
    let x_of = |index: i64| vp.time_to_x(Seconds(index as f64 * interval));
    // x が 0 以上になる最初の目盛りの番号。 浮動小数点数の誤差で 1 つずれても直す。
    let mut index = ((vp.start_sec.0 / interval).ceil() as i64).max(0);
    while index > 0 && x_of(index - 1) >= 0.0 {
        index -= 1;
    }
    while x_of(index) < 0.0 {
        index += 1;
    }
    let mut ticks = Vec::new();
    loop {
        let x = x_of(index);
        if x >= vp.width_px {
            break;
        }
        ticks.push((x, tick_label(index, interval)));
        index += 1;
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1_interval_at_100() {
        assert_eq!(tick_interval(100.0), 1.0);
    }

    #[test]
    fn r2_interval_boundary() {
        assert_eq!(tick_interval(160.0), 0.5);
        assert_eq!(tick_interval(159.0), 1.0);
    }

    #[test]
    fn r3_interval_at_low_zoom() {
        assert_eq!(tick_interval(1.0), 120.0);
        assert_eq!(tick_interval(0.5), 300.0);
    }

    #[test]
    fn r4_labels_for_visible_ticks() {
        let vp = TimeAxis {
            start_sec: Seconds(0.0),
            pixels_per_second: 100.0,
            width_px: 500.0,
        };
        let labels: Vec<String> = visible_ticks(&vp).into_iter().map(|t| t.1).collect();
        assert_eq!(labels, ["0:00", "0:01", "0:02", "0:03", "0:04"]);

        let vp = TimeAxis {
            start_sec: Seconds(0.5),
            ..vp
        };
        let ticks = visible_ticks(&vp);
        let labels: Vec<&str> = ticks.iter().map(|t| t.1.as_str()).collect();
        assert_eq!(labels, ["0:01", "0:02", "0:03", "0:04", "0:05"]);
        let xs: Vec<f64> = ticks.iter().map(|t| t.0).collect();
        assert_eq!(xs, [50.0, 150.0, 250.0, 350.0, 450.0]);
    }

    #[test]
    fn r4_tick_at_width_is_not_drawn_and_tick_at_zero_is() {
        let vp = TimeAxis {
            start_sec: Seconds(0.0),
            pixels_per_second: 100.0,
            width_px: 400.0,
        };
        let ticks = visible_ticks(&vp);
        assert_eq!(ticks.first().map(|t| t.0), Some(0.0));
        assert_eq!(ticks.last().map(|t| t.0), Some(300.0));
        assert_eq!(ticks.len(), 4);
    }

    #[test]
    fn v8_tick_x_for_two_seconds() {
        let vp = TimeAxis {
            start_sec: Seconds(1.25),
            pixels_per_second: 200.0,
            width_px: 1000.0,
        };
        let ticks = visible_ticks(&vp);
        assert!(
            ticks.contains(&(150.0, "0:02.0".to_string())),
            "ticks: {ticks:?}"
        );
    }

    #[test]
    fn r6_labels_round_float_error() {
        assert_eq!(tick_label(3, 0.1), "0:00.3");
        assert_eq!(tick_label(7, 0.01), "0:00.07");
    }

    #[test]
    fn r5_label_formats() {
        assert_eq!(tick_label(131, 0.5), "1:05.5");
        assert_eq!(tick_label(1305, 0.05), "1:05.25");
        assert_eq!(tick_label(1, 0.001), "0:00.001");
        assert_eq!(tick_label(10, 60.0), "10:00");
    }

    #[test]
    fn r5_label_format_boundaries() {
        // 間隔 1 秒以上は m:ss、0.1 秒以上 1 秒未満は 1 桁、0.01 秒以上 0.1 秒未満は 2 桁。
        assert_eq!(tick_label(1, 1.0), "0:01");
        assert_eq!(tick_label(1, 0.5), "0:00.5");
        assert_eq!(tick_label(1, 0.1), "0:00.1");
        assert_eq!(tick_label(1, 0.05), "0:00.05");
        assert_eq!(tick_label(1, 0.01), "0:00.01");
        assert_eq!(tick_label(1, 0.005), "0:00.005");
        assert_eq!(tick_label(0, 1.0), "0:00");
        assert_eq!(tick_label(60, 1.0), "1:00");
    }
}
