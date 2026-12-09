//! 読み込みのジョブの進捗の通知と、進捗の整数の計算。

/// 読み込みのジョブの段階。 3 つを等しく 1/3 ずつに重み付けして進捗にする。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// ハッシュの計算。
    Hash,
    /// デコードとキャッシュファイルの書き込み。
    Decode,
    /// 波形ピークの作成 (vox-core が駆動する。 `load_source` は通知しない)。
    Peaks,
}

/// 進捗の通知の戻り値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// 続ける。
    Continue,
    /// 止める。
    Cancel,
}

/// 処理の区切りごとに呼ばれる進捗の受け手。 `Cancel` を返すと処理は止まる。
pub trait LoadObserver: Send + Sync {
    /// `fraction` は段階の処理済みの割合 (0.0 以上 1.0 以下)。
    fn progress(&self, stage: Stage, fraction: f64) -> Flow;
}

/// ジョブ全体の進捗 (0 以上 100 以下の整数)。 (ハッシュ + デコード + ピーク) ÷ 3 × 100 の小数部を切り捨てる。
///
/// 各段階の割合は 0 以上 1 以下に収める (NaN は 0)。 100 は 3 つの段階がすべて 1 のときだけで、
/// 浮動小数点の丸めでそれ以外が 100 にならないよう 99 で止める。
pub fn percent(hash: f64, decode: f64, peaks: f64) -> u8 {
    let fractions = [hash, decode, peaks].map(clamp_fraction);
    if fractions.iter().all(|f| *f >= 1.0) {
        return 100;
    }
    let sum: f64 = fractions.iter().sum();
    ((sum * 100.0 / 3.0).floor() as u8).min(99)
}

fn clamp_fraction(fraction: f64) -> f64 {
    if fraction.is_nan() {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    }
}

/// 全体 `total` のうち `done` を処理したときの進捗 (0 以上 100 以下の整数。 小数部を切り捨てる)。
/// `total` が 0 のときは 0 で割らずに 0。 `done` が `total` を超えるときは 100。
pub fn percent_of(done: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    let percent = u128::from(done) * 100 / u128::from(total);
    percent.min(100) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l22_percent_of_truncates_toward_zero() {
        let cases: [(u64, u8); 6] = [(0, 0), (1, 0), (9, 0), (10, 1), (999, 99), (1000, 100)];
        for (done, expected) in cases {
            assert_eq!(percent_of(done, 1000), expected, "done = {done}");
        }
    }

    #[test]
    fn l22_percent_of_zero_total_is_zero_and_does_not_divide() {
        assert_eq!(percent_of(0, 0), 0);
        assert_eq!(percent_of(5, 0), 0);
    }

    #[test]
    fn l22_percent_of_done_beyond_total_is_capped_at_100() {
        assert_eq!(percent_of(1001, 1000), 100);
        assert_eq!(percent_of(u64::MAX, 1), 100);
    }

    #[test]
    fn l22_percent_of_does_not_overflow_for_huge_values() {
        assert_eq!(percent_of(u64::MAX - 1, u64::MAX), 99);
        assert_eq!(percent_of(u64::MAX, u64::MAX), 100);
    }

    #[test]
    fn l28_percent_weights_three_stages_equally() {
        // (a) ハッシュ 0.5: 0.5 ÷ 3 × 100 = 16.6…
        assert_eq!(percent(0.5, 0.0, 0.0), 16);
        // (b) ハッシュ 1、デコード 0: 33.3…
        assert_eq!(percent(1.0, 0.0, 0.0), 33);
        // 1.5 ÷ 3 × 100 = 50 ちょうど
        assert_eq!(percent(1.0, 0.5, 0.0), 50);
        // (c) ハッシュ 1、デコード 1、ピーク 0.5: 83.3…
        assert_eq!(percent(1.0, 1.0, 0.5), 83);
        // (d) デコードを処理済みとしたピーク 0: 66.6…
        assert_eq!(percent(1.0, 1.0, 0.0), 66);
    }

    #[test]
    fn l28_percent_is_0_when_nothing_is_done_and_100_only_when_all_are_done() {
        assert_eq!(percent(0.0, 0.0, 0.0), 0);
        assert_eq!(percent(1.0, 1.0, 1.0), 100);
        // 100 はジョブの最後の処理が終わったときだけ。 ピークが 1 に届かなければ 99 以下
        assert_eq!(percent(1.0, 1.0, 0.999999), 99);
        assert_eq!(percent(1.0, 1.0, 1.0 - f64::EPSILON), 99);
    }

    #[test]
    fn l28_percent_clamps_out_of_range_fractions() {
        assert_eq!(percent(-1.0, 0.0, 0.0), 0);
        assert_eq!(percent(2.0, 1.0, 0.0), 66);
        assert_eq!(percent(f64::NAN, 0.0, 0.0), 0);
    }
}
