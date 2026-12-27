//! 扱えるサンプルレートの範囲。

use std::ops::RangeInclusive;

/// 扱えるサンプルレートの下限 (Hz)。
pub const MIN_SAMPLE_RATE: u32 = 8000;
/// 扱えるサンプルレートの上限 (Hz)。
pub const MAX_SAMPLE_RATE: u32 = 384_000;
/// 扱えるサンプルレートの範囲 (Hz)。 下限と上限を含む。
pub const SAMPLE_RATE_RANGE: RangeInclusive<u32> = MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_includes_both_ends() {
        assert!(!SAMPLE_RATE_RANGE.contains(&7999));
        assert!(SAMPLE_RATE_RANGE.contains(&8000));
        assert!(SAMPLE_RATE_RANGE.contains(&384_000));
        assert!(!SAMPLE_RATE_RANGE.contains(&384_001));
    }
}
