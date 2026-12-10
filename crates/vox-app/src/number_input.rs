//! インスペクターの数値入力の、文字列と数値の変換。 egui の型を持たない純粋な関数。

use vox_core::{FrameOffset, TrackTimebase};

/// 数として読む。 前後の半角の空白とタブを除いた文字列が、`^[+-]?[0-9]+(\.[0-9]*)?$` か `^[+-]?\.[0-9]+$` に
/// 一致するものだけを 64 bit 浮動小数点数として読む。 桁の多い文字列は無限大になる。
pub fn parse_number(text: &str) -> Option<f64> {
    let trimmed = text.trim_matches([' ', '\t']);
    let unsigned = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    let (integer, fraction) = match unsigned.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (unsigned, None),
    };
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let matches = match fraction {
        // `[0-9]+` か、`[0-9]+\.[0-9]*`
        Some(fraction) if !integer.is_empty() => all_digits(integer) && all_digits(fraction),
        // `\.[0-9]+`
        Some(fraction) => !fraction.is_empty() && all_digits(fraction),
        None => !integer.is_empty() && all_digits(integer),
    };
    if matches { trimmed.parse().ok() } else { None }
}

/// 四捨五入。 小数部がちょうど 0.5 のときは 0 から遠い方へ丸める。
pub fn round_half_away(x: f64) -> f64 {
    x.round()
}

/// 「パン」の表示。 pan × 100 を四捨五入した整数 n が 0 なら `C`、負なら `L<-n>`、正なら `R<n>`。
pub fn format_pan(pan: f64) -> String {
    let n = round_half_away(pan * 100.0) as i64;
    match n {
        0 => "C".to_string(),
        n if n < 0 => format!("L{}", -n),
        n => format!("R{n}"),
    }
}

/// 「音量」の数値の欄の表示。 小数点以下 1 桁に四捨五入する。 結果が 0 なら符号を付けず `0.0`。
pub fn format_volume(db: f64) -> String {
    let tenths = round_half_away(db * 10.0) as i64;
    let sign = if tenths < 0 { "-" } else { "" };
    let magnitude = tenths.unsigned_abs();
    format!("{sign}{}.{}", magnitude / 10, magnitude % 10)
}

/// ミリ秒の欄の表示。 サンプル数 × 1000 ÷ サンプルレートを小数点以下 3 桁に四捨五入する。
///
/// 浮動小数点数を通さず、整数で求める (ちょうど 0.5 の判定を誤らない)。
pub fn format_millis(samples: i64, rate: u32) -> String {
    let rate = i128::from(rate.max(1));
    // ミリ秒の千分の一 (小数点以下 3 桁を整数にしたもの) = サンプル数 × 1000 × 1000 ÷ サンプルレート。 商の四捨五入
    // (余りが分母の半分以上なら切り上げる。 ちょうど半分は 0 から遠い方) を、符号を除いた値で行う
    let scaled = i128::from(samples).abs() * 1_000_000;
    let thousandths = (scaled * 2 + rate) / (2 * rate);
    let sign = if samples < 0 && thousandths != 0 {
        "-"
    } else {
        ""
    };
    format!("{sign}{}.{:03}", thousandths / 1000, thousandths % 1000)
}

/// `value` を `min` 以上 `max` 以下に切り詰めてから、四捨五入して整数にする (`f64` のまま切り詰めるため桁あふれしない)。
pub fn clamp_to_samples(value: f64, min: i64, max: i64) -> i64 {
    round_half_away(value.clamp(min as f64, max as f64)) as i64
}

/// ミリ秒をサンプル数にする。 ミリ秒 × サンプルレート ÷ 1000 を `f64` で求め、`min` 以上 `max` 以下に切り詰めてから
/// 四捨五入して整数にする。
pub fn millis_to_samples_clamped(ms: f64, rate: u32, min: i64, max: i64) -> i64 {
    clamp_to_samples(
        TrackTimebase::new(rate, FrameOffset(0)).frames_per(ms, 1000.0),
        min,
        max,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- parse_number: 読める文字列 ----

    #[test]
    fn parse_reads_plain_integers_and_signs() {
        assert_eq!(parse_number("5"), Some(5.0));
        assert_eq!(parse_number("+5"), Some(5.0));
        assert_eq!(parse_number("-6"), Some(-6.0));
        assert_eq!(parse_number("007"), Some(7.0));
    }

    #[test]
    fn parse_reads_decimals_with_either_side_of_the_point_missing() {
        assert_eq!(parse_number("0.010"), Some(0.01));
        assert_eq!(parse_number("5."), Some(5.0));
        assert_eq!(parse_number(".5"), Some(0.5));
        assert_eq!(parse_number("-.5"), Some(-0.5));
        assert_eq!(parse_number("+.25"), Some(0.25));
    }

    #[test]
    fn parse_trims_half_width_spaces_and_tabs_only() {
        assert_eq!(parse_number(" -6 "), Some(-6.0));
        assert_eq!(parse_number("\t1\t"), Some(1.0));
        // 全角の空白と改行は除かない (数として読めない)
        assert_eq!(parse_number("\u{3000}1"), None);
        assert_eq!(parse_number("1\n"), None);
    }

    #[test]
    fn parse_keeps_the_sign_of_negative_zero() {
        let value = parse_number("-0");
        assert!(value.is_some_and(|v| v == 0.0 && v.is_sign_negative()));
    }

    // ---- parse_number: 読めない文字列 ----

    #[test]
    fn parse_rejects_empty_and_blank_strings() {
        assert_eq!(parse_number(""), None);
        assert_eq!(parse_number(" "), None);
        assert_eq!(parse_number("\t \t"), None);
    }

    #[test]
    fn parse_rejects_a_sign_or_a_point_alone() {
        for text in ["+", "-", ".", "+.", "-."] {
            assert_eq!(parse_number(text), None, "{text:?}");
        }
    }

    #[test]
    fn parse_rejects_exponents_words_and_separators() {
        for text in [
            "1e3",
            "1E3",
            "NaN",
            "nan",
            "inf",
            "-inf",
            "infinity",
            "-Infinity",
            "INFINITY",
            "1,000",
            "1 2",
            "--1",
            "+-1",
            "1.2.3",
            "abc",
        ] {
            assert_eq!(parse_number(text), None, "{text:?}");
        }
    }

    #[test]
    fn parse_rejects_full_width_digits_and_signs() {
        assert_eq!(parse_number("１０"), None);
        assert_eq!(parse_number("1０"), None);
        assert_eq!(parse_number("\u{2212}6"), None);
    }

    #[test]
    fn parse_gives_infinity_for_a_very_long_digit_string() {
        let long = format!("1{}", "0".repeat(400));
        assert_eq!(parse_number(&long), Some(f64::INFINITY));
        let negative = format!("-{}", "9".repeat(400));
        assert_eq!(parse_number(&negative), Some(f64::NEG_INFINITY));
    }

    // ---- round_half_away ----

    #[test]
    fn round_half_away_rounds_halves_away_from_zero() {
        assert_eq!(round_half_away(0.5), 1.0);
        assert_eq!(round_half_away(-0.5), -1.0);
        assert_eq!(round_half_away(1.5), 2.0);
        assert_eq!(round_half_away(2.5), 3.0);
        assert_eq!(round_half_away(-2.5), -3.0);
    }

    #[test]
    fn round_half_away_rounds_below_and_above_a_half_to_the_nearer_integer() {
        assert_eq!(round_half_away(0.49), 0.0);
        assert_eq!(round_half_away(-0.49), 0.0);
        assert_eq!(round_half_away(0.51), 1.0);
        assert_eq!(round_half_away(-0.51), -1.0);
    }

    // ---- format_pan (U8) ----

    #[test]
    fn format_pan_examples_from_the_feature_doc() {
        assert_eq!(format_pan(0.0049), "C");
        assert_eq!(format_pan(-0.005), "L1");
        assert_eq!(format_pan(0.125), "R13");
        assert_eq!(format_pan(-0.125), "L13");
        assert_eq!(format_pan(0.0), "C");
        assert_eq!(format_pan(0.005), "R1");
        assert_eq!(format_pan(-0.0049), "C");
    }

    #[test]
    fn format_pan_at_both_ends() {
        assert_eq!(format_pan(-1.0), "L100");
        assert_eq!(format_pan(1.0), "R100");
    }

    // ---- format_volume (U9) ----

    #[test]
    fn format_volume_examples_from_the_feature_doc() {
        assert_eq!(format_volume(2.74), "2.7");
        assert_eq!(format_volume(2.75), "2.8");
        assert_eq!(format_volume(-6.25), "-6.3");
        assert_eq!(format_volume(-0.04), "0.0");
        assert_eq!(format_volume(-0.05), "-0.1");
    }

    #[test]
    fn format_volume_at_the_ends_and_with_a_hidden_second_decimal() {
        assert_eq!(format_volume(0.0), "0.0");
        assert_eq!(format_volume(-6.0), "-6.0");
        assert_eq!(format_volume(-6.04), "-6.0");
        assert_eq!(format_volume(6.0), "6.0");
        assert_eq!(format_volume(-60.0), "-60.0");
    }

    // ---- format_millis (U10、O2) ----

    #[test]
    fn format_millis_examples_from_the_feature_doc() {
        assert_eq!(format_millis(3, 48000), "0.063");
        assert_eq!(format_millis(2, 48000), "0.042");
        assert_eq!(format_millis(-3, 48000), "-0.063");
        assert_eq!(format_millis(0, 48000), "0.000");
        assert_eq!(format_millis(441, 44100), "10.000");
    }

    #[test]
    fn format_millis_rounds_below_and_exactly_half_of_the_last_digit() {
        // 1 サンプル @ 48000 Hz = 0.0208333… ms (半分より下)
        assert_eq!(format_millis(1, 48000), "0.021");
        // 1 サンプル @ 16000 Hz = ちょうど 0.0625 ms (0 から遠い方へ)
        assert_eq!(format_millis(1, 16000), "0.063");
        assert_eq!(format_millis(-1, 16000), "-0.063");
        // 1 サンプル @ 96000 Hz = 0.0104166… ms (半分より下)
        assert_eq!(format_millis(1, 96000), "0.010");
        assert_eq!(format_millis(-1, 96000), "-0.010");
    }

    #[test]
    fn format_millis_of_the_smallest_step_at_the_highest_rate_keeps_its_sign() {
        // 1 サンプル @ 384000 Hz = 0.0026041… ms → 0.003
        assert_eq!(format_millis(-1, 384000), "-0.003");
        assert_eq!(format_millis(1, 384000), "0.003");
    }

    #[test]
    fn format_millis_handles_the_largest_offsets() {
        assert_eq!(format_millis(172_800_000, 48000), "3600000.000");
        assert_eq!(format_millis(-172_800_000, 48000), "-3600000.000");
        // i64::MAX ÷ 8 = 1152921504606846975.875 (掛け算であふれない)
        assert_eq!(format_millis(i64::MAX, 8000), "1152921504606846975.875");
    }

    // ---- clamp_to_samples (H15、O3) ----

    #[test]
    fn clamp_to_samples_rounds_halves_away_from_zero() {
        assert_eq!(clamp_to_samples(441.5, -1000, 1000), 442);
        assert_eq!(clamp_to_samples(441.4, -1000, 1000), 441);
        assert_eq!(clamp_to_samples(-441.5, -1000, 1000), -442);
    }

    #[test]
    fn clamp_to_samples_at_the_upper_bound() {
        assert_eq!(
            clamp_to_samples(172_800_000.0, -172_800_000, 172_800_000),
            172_800_000
        );
        assert_eq!(
            clamp_to_samples(172_800_001.0, -172_800_000, 172_800_000),
            172_800_000
        );
        assert_eq!(
            clamp_to_samples(f64::INFINITY, -172_800_000, 172_800_000),
            172_800_000
        );
        assert_eq!(
            clamp_to_samples(99_999_999_999_999_999_999_999.0, -158_760_000, 158_760_000),
            158_760_000
        );
    }

    #[test]
    fn clamp_to_samples_at_the_lower_bound() {
        assert_eq!(
            clamp_to_samples(-172_800_000.0, -172_800_000, 172_800_000),
            -172_800_000
        );
        assert_eq!(
            clamp_to_samples(-172_800_001.0, -172_800_000, 172_800_000),
            -172_800_000
        );
        assert_eq!(
            clamp_to_samples(f64::NEG_INFINITY, -172_800_000, 172_800_000),
            -172_800_000
        );
    }

    #[test]
    fn clamp_to_samples_clamps_before_rounding() {
        // 上限 10 のとき 10.4 は 10 (切り詰めの後に整数にしても、整数にしてから切り詰めても 10)
        assert_eq!(clamp_to_samples(10.4, 0, 10), 10);
        // -0.4 は下限 0 に切り詰める
        assert_eq!(clamp_to_samples(-0.4, 0, 10), 0);
        // 0.5 は 1 (0 から遠い方)
        assert_eq!(clamp_to_samples(0.5, 0, 10), 1);
    }

    // ---- millis_to_samples_clamped (O1、G6) ----

    #[test]
    fn millis_to_samples_examples_for_the_start_offset() {
        let limit = 3600 * 48000;
        assert_eq!(millis_to_samples_clamped(0.010, 48000, -limit, limit), 0);
        assert_eq!(millis_to_samples_clamped(0.011, 48000, -limit, limit), 1);
        let limit = 3600 * 44100;
        assert_eq!(millis_to_samples_clamped(10.0, 44100, -limit, limit), 441);
        assert_eq!(millis_to_samples_clamped(-10.0, 44100, -limit, limit), -441);
    }

    #[test]
    fn millis_to_samples_examples_for_the_fades_of_ten_samples() {
        // 8000 Hz、10 サンプルのトラック: 範囲は 0 以上 10 以下
        assert_eq!(millis_to_samples_clamped(0.0625, 8000, 0, 10), 1);
        assert_eq!(millis_to_samples_clamped(0.06, 8000, 0, 10), 0);
        assert_eq!(millis_to_samples_clamped(1.25, 8000, 0, 10), 10);
        assert_eq!(millis_to_samples_clamped(1.375, 8000, 0, 10), 10);
        assert_eq!(millis_to_samples_clamped(2.0, 8000, 0, 10), 10);
        assert_eq!(millis_to_samples_clamped(-0.125, 8000, 0, 10), 0);
        assert_eq!(millis_to_samples_clamped(0.0, 8000, 0, 10), 0);
    }

    #[test]
    fn millis_to_samples_clamps_an_infinite_result_of_a_finite_input() {
        let limit = 3600 * 44100;
        // 有限のミリ秒でも、× サンプルレートで無限大になる
        let huge = 1e305_f64;
        assert!((huge * 44100.0).is_infinite());
        assert_eq!(millis_to_samples_clamped(huge, 44100, -limit, limit), limit);
        assert_eq!(
            millis_to_samples_clamped(-huge, 44100, -limit, limit),
            -limit
        );
        assert_eq!(
            millis_to_samples_clamped(f64::INFINITY, 44100, -limit, limit),
            limit
        );
        assert_eq!(
            millis_to_samples_clamped(f64::NEG_INFINITY, 44100, -limit, limit),
            -limit
        );
    }
}
