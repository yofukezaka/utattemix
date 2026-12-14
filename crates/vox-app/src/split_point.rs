//! 音符を分割する位置 (S) の計算。 ポインターの位置を元音源時刻にしたあと、解析のフレームの境 (ホップの整数倍) に丸める。

use vox_core::SourceFrame;

/// `frame` を、`hop` の整数倍のうち最も近いものに丸める。 ちょうど中間のときは後ろ (大きいほう) へ丸める。
/// `hop` が 0 のときは丸めない。
pub(crate) fn round_to_hop(frame: SourceFrame, hop: u32) -> SourceFrame {
    let hop = u64::from(hop);
    if hop == 0 {
        return frame;
    }
    let (quotient, remainder) = (frame.0 / hop, frame.0 % hop);
    // 余りが hop の半分以上なら後ろへ (ちょうど中間も後ろ)
    let hops = if remainder * 2 >= hop {
        quotient.saturating_add(1)
    } else {
        quotient
    };
    SourceFrame(hops.saturating_mul(hop))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_to_hop_rounds_to_the_nearest_hop_and_ties_go_later() {
        for (frame, expected) in [
            (2400 + 119, 2400),
            (2400 + 120, 2640),
            (2400 + 121, 2640),
            (2400, 2400),
            (0, 0),
            (119, 0),
            (120, 240),
        ] {
            assert_eq!(
                round_to_hop(SourceFrame(frame), 240),
                SourceFrame(expected),
                "{frame}"
            );
        }
    }

    #[test]
    fn round_to_hop_with_a_zero_hop_keeps_the_frame() {
        assert_eq!(round_to_hop(SourceFrame(1234), 0), SourceFrame(1234));
    }
}
