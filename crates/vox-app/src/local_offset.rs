//! OS のローカル時刻の UTC からの時差 (f007)。 復旧の提案の `自動保存した日時` を、提案を出す時点の時差で
//! 書式にするために使う。 トレイトの裏に置き、テストから時差を与えられる。

use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

/// ローカル時刻の UTC からの時差 (秒。 UTC より進んでいれば正) の取得元。
pub trait LocalOffset: Send + Sync {
    /// いまの時差 (秒)。 取得できなければ 0。
    fn offset_seconds(&self) -> i32;
}

/// Windows の API から時差を得る `LocalOffset`。
pub struct SystemLocalOffset;

/// `GetTimeZoneInformation` の戻り値の、夏時間のない (または切り替えが定義されていない) タイムゾーン。
const TIME_ZONE_ID_UNKNOWN: u32 = 0;
/// 標準時の期間。
const TIME_ZONE_ID_STANDARD: u32 = 1;
/// 夏時間の期間。
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

/// `GetTimeZoneInformation` の戻り値 `id` と、`Bias`・`StandardBias`・`DaylightBias` (分。 UTC = ローカル + 合計)
/// から、UTC からの時差 (秒) を求める。 戻り値が失敗 (`TIME_ZONE_ID_INVALID`) などなら 0。
pub(crate) fn offset_from_time_zone(
    id: u32,
    bias: i32,
    standard_bias: i32,
    daylight_bias: i32,
) -> i32 {
    let total_bias_minutes = match id {
        TIME_ZONE_ID_UNKNOWN => bias,
        TIME_ZONE_ID_STANDARD => bias.saturating_add(standard_bias),
        TIME_ZONE_ID_DAYLIGHT => bias.saturating_add(daylight_bias),
        _ => return 0,
    };
    total_bias_minutes.saturating_mul(-60)
}

impl LocalOffset for SystemLocalOffset {
    fn offset_seconds(&self) -> i32 {
        let mut info = TIME_ZONE_INFORMATION::default();
        // SAFETY: `info` は `GetTimeZoneInformation` が書き込む、有効な `TIME_ZONE_INFORMATION` の領域である。
        let id = unsafe { GetTimeZoneInformation(&mut info) };
        offset_from_time_zone(id, info.Bias, info.StandardBias, info.DaylightBias)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a25_a_zone_without_daylight_time_uses_only_the_bias() {
        // 日本標準時: Bias = -540 分、夏時間なし (戻り値は 0)
        assert_eq!(offset_from_time_zone(0, -540, 0, -60), 32400);
        // UTC: Bias = 0
        assert_eq!(offset_from_time_zone(0, 0, 0, 0), 0);
    }

    #[test]
    fn a25_the_standard_and_daylight_periods_add_their_own_bias() {
        // 米国太平洋時間: Bias = 480 分、標準時は 0、夏時間は -60
        assert_eq!(offset_from_time_zone(1, 480, 0, -60), -28800);
        assert_eq!(offset_from_time_zone(2, 480, 0, -60), -25200);
    }

    #[test]
    fn a25_an_unknown_return_value_gives_no_offset() {
        // 失敗 (`TIME_ZONE_ID_INVALID`) と、定義にない値は 0
        assert_eq!(offset_from_time_zone(u32::MAX, -540, 0, -60), 0);
        assert_eq!(offset_from_time_zone(3, -540, 0, -60), 0);
    }

    #[test]
    fn the_system_offset_is_a_whole_number_of_minutes_within_a_day() {
        let offset = SystemLocalOffset.offset_seconds();
        assert_eq!(offset % 60, 0, "{offset}");
        assert!((-14 * 3600..=14 * 3600).contains(&offset), "{offset}");
    }
}
