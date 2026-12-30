//! 窓関数。

/// 対称のハン窓 `0.5 − 0.5 cos(2πn / (len − 1))`。 `len` が 0 なら空、1 なら `[1.0]`。
pub fn hann(len: usize) -> Vec<f64> {
    match len {
        0 => Vec::new(),
        1 => vec![1.0],
        _ => {
            let last = len - 1;
            // 前半だけ計算し、後半は鏡写しにして左右をちょうど対称にする
            (0..len)
                .map(|n| {
                    let n = n.min(last - n);
                    0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / last as f64).cos()
                })
                .collect()
        }
    }
}

/// 周期のハン窓 `0.5 − 0.5 cos(2πn / len)`。
pub fn hann_periodic(len: usize) -> Vec<f64> {
    (0..len)
        .map(|n| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / len as f64).cos())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hann_is_zero_at_both_ends_and_one_at_center() {
        let window = hann(5);
        assert_eq!(window.len(), 5);
        // 両端は 0、中央は 1 (ちょうど)。 途中の値は三角関数の丸めを許す
        assert_eq!(window[0], 0.0);
        assert_eq!(window[2], 1.0);
        assert_eq!(window[4], 0.0);
        assert!((window[1] - 0.5).abs() < 1e-12, "{}", window[1]);
        assert!((window[3] - 0.5).abs() < 1e-12, "{}", window[3]);
        assert_eq!(hann(1), vec![1.0]);
        assert!(hann(0).is_empty());
    }

    #[test]
    fn periodic_hann_has_known_values() {
        let window = hann_periodic(4);
        assert_eq!(window.len(), 4);
        for (actual, expected) in window.iter().zip([0.0, 0.5, 1.0, 0.5]) {
            assert!((actual - expected).abs() < 1e-12, "{window:?}");
        }
    }

    #[test]
    fn hann_is_exactly_symmetric() {
        // 対称の窓。 丸めで左右の値が 1 ulp ずれてはならない
        for len in [2, 5, 8, 256, 1001] {
            let window = hann(len);
            let reversed: Vec<f64> = window.iter().rev().copied().collect();
            assert_eq!(window, reversed, "len = {len}");
        }
    }
}
