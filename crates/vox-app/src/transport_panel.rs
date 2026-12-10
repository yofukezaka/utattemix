//! トランスポートのパネル。 「再生」「一時停止」「停止」のボタン、チェック付きの「ループ」、再生位置の表示を並べる。

use eframe::egui;
use vox_core::Session;

/// パネルの中身を描き、押されたボタンをセッションに伝える。 再生位置は、描画のたびに読み直す。
pub fn show(ui: &mut egui::Ui, session: &mut Session) {
    ui.horizontal(|ui| {
        if ui.button("再生").clicked() {
            session.play();
        }
        if ui.button("一時停止").clicked() {
            session.pause();
        }
        if ui.button("停止").clicked() {
            session.stop();
        }
        let mut looping = session.is_looping();
        if ui.checkbox(&mut looping, "ループ").changed() {
            session.set_loop(looping);
        }
        ui.label(format_position(
            session.playhead_frames(),
            session.output_rate(),
        ));
    });
}

/// 再生位置の表示 `m:ss.mmm`。 フレーム番号 ÷ 出力のサンプルレートの秒を、ミリ秒に四捨五入した整数から作る。
/// 計算は、フレーム番号 × 1000 を整数で求めてから出力のサンプルレートで割り、その商を四捨五入する
/// (小数部がちょうど 0.5 のときは 0 から遠い方)。 分は桁数を固定せず、秒は 2 桁、ミリ秒は 3 桁。
pub fn format_position(frames: u64, rate: u32) -> String {
    let rate = u128::from(rate.max(1));
    // 商の四捨五入 (割り切れない余りが分母の半分以上なら切り上げる。 ちょうど半分は 0 から遠い方)
    let millis = (u128::from(frames) * 1000 * 2 + rate) / (2 * rate);
    format!(
        "{}:{:02}.{:03}",
        millis / 60_000,
        millis / 1000 % 60,
        millis % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_position_is_zero_at_the_start() {
        assert_eq!(format_position(0, 48000), "0:00.000");
    }

    #[test]
    fn example_from_the_feature_doc() {
        // 出力 48000 Hz で 3132000 フレーム = 65.25 秒
        assert_eq!(format_position(3_132_000, 48000), "1:05.250");
    }

    #[test]
    fn u5_a_fraction_below_half_a_millisecond_rounds_down() {
        // 23 フレーム = 0.479… ミリ秒
        assert_eq!(format_position(23, 48000), "0:00.000");
    }

    #[test]
    fn u5_exactly_half_a_millisecond_rounds_away_from_zero() {
        // 24 フレーム = ちょうど 0.5 ミリ秒
        assert_eq!(format_position(24, 48000), "0:00.001");
    }

    #[test]
    fn u5_just_below_a_minute_boundary_keeps_the_minute() {
        // 2879975 フレーム = 59999.479… ミリ秒
        assert_eq!(format_position(2_879_975, 48000), "0:59.999");
    }

    #[test]
    fn u5_exactly_half_a_millisecond_before_a_minute_rounds_up_into_the_next_minute() {
        // 2879976 フレーム = ちょうど 59999.5 ミリ秒
        assert_eq!(format_position(2_879_976, 48000), "1:00.000");
    }

    #[test]
    fn the_minutes_have_no_fixed_width() {
        // 600 秒 = 10 分
        assert_eq!(format_position(600 * 44100, 44100), "10:00.000");
        // 6000 秒 = 100 分
        assert_eq!(format_position(6000 * 44100, 44100), "100:00.000");
    }

    #[test]
    fn the_seconds_have_two_digits_and_the_milliseconds_three() {
        // 5.007 秒
        assert_eq!(format_position(5007 * 8, 8000), "0:05.007");
    }

    #[test]
    fn a_very_large_frame_count_does_not_overflow() {
        // u64 の最大のフレーム番号でも、掛け算であふれない (384000 Hz の出力)
        assert_eq!(format_position(u64::MAX, 384_000), "800639933754:45.291");
    }
}
