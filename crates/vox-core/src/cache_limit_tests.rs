//! `cache_limit` のテスト。 期待値は literal で書く。

use crate::cache_limit::*;

#[test]
fn the_constants_have_the_documented_values() {
    assert_eq!(CACHE_LIMIT_DEFAULT_GB, 10);
    assert_eq!(CACHE_LIMIT_MIN_GB, 1);
    assert_eq!(CACHE_LIMIT_MAX_GB, 1000);
    assert_eq!(BYTES_PER_GB, 1_073_741_824);
}

#[test]
fn clamp_keeps_values_in_range_and_moves_the_others_to_the_nearest_end() {
    for (given, expected) in [
        (0, 1),
        (1, 1),
        (2, 2),
        (10, 10),
        (999, 999),
        (1000, 1000),
        (1001, 1000),
        (u32::MAX, 1000),
    ] {
        assert_eq!(clamp_cache_limit_gb(given), expected, "{given}");
    }
}
