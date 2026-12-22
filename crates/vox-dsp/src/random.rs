//! 乱数 (SplitMix64)。 同じ入力からはいつも同じ値になる。 間の伸縮 (`gap`) と書き出しのディザ (`export`) が使う。

/// SplitMix64 の状態を 1 歩ごとに進める量。
const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// SplitMix64 の 1 歩。
pub(crate) fn splitmix(state: u64) -> u64 {
    let mut z = state.wrapping_add(GAMMA);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 種が `seed` の SplitMix64 の列の、`index` 番目 (0 始まり) の値。 前の値を作らずに直接引く。
pub(crate) fn splitmix_at(seed: u64, index: u64) -> u64 {
    splitmix(seed.wrapping_add(index.wrapping_mul(GAMMA)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 種 0 の SplitMix64 の列の、広く公開されている最初の 3 つの値。
    const FIRST_VALUES: [u64; 3] = [
        0xE220_A839_7B1D_CDAF,
        0x6E78_9E6A_A1B9_65F4,
        0x06C4_5D18_8009_454F,
    ];

    #[test]
    fn splitmix_step_matches_the_reference() {
        assert_eq!(splitmix(0), FIRST_VALUES[0]);
        assert_eq!(splitmix(0x9E37_79B9_7F4A_7C15), FIRST_VALUES[1]);
    }

    #[test]
    fn splitmix_at_draws_the_stream_by_index() {
        let drawn = [splitmix_at(0, 0), splitmix_at(0, 1), splitmix_at(0, 2)];
        assert_eq!(drawn, FIRST_VALUES);
        // 途中から始めた列は、種を 1 歩分ずらした列と同じ
        assert_eq!(splitmix_at(0x9E37_79B9_7F4A_7C15, 0), FIRST_VALUES[1]);
    }
}
