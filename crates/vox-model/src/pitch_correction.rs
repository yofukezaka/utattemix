//! お手本なしのピッチ補正の計算。 キーと補正率から、音符の中心音高の補正した値を求める純粋な関数。
//!
//! 値はすべて `f64` のセント (MIDI ノート番号 × 100)。 目標の音の候補は、整数 `m` についての `100 × m` のうち、
//! 音名の番号 `m.rem_euclid(12)` がキーの音階に入るもの。

use crate::{Cents, KeyMode, MusicalKey};

/// 長調の主音からの音程 (半音の数)。
const MAJOR_INTERVALS: [i64; 7] = [0, 2, 4, 5, 7, 9, 11];

/// 短調 (自然短音階) の主音からの音程 (半音の数)。
const MINOR_INTERVALS: [i64; 7] = [0, 2, 3, 5, 7, 8, 10];

/// 整数 `m` の音 (`100 × m` セント) を、キーが許すか。 `key` が `None` なら 12 の音名すべてを許す。
fn is_allowed(m: i64, key: Option<MusicalKey>) -> bool {
    let Some(key) = key else {
        return true;
    };
    let intervals = match key.mode() {
        KeyMode::Major => &MAJOR_INTERVALS,
        KeyMode::Minor => &MINOR_INTERVALS,
    };
    let pitch_class = m.rem_euclid(12);
    intervals
        .iter()
        .any(|interval| (i64::from(key.tonic()) + interval).rem_euclid(12) == pitch_class)
}

/// 目標の音。 候補のうち `base` との差の絶対値が最も小さいもの。 ちょうど中間で 2 つあるときは高い方。
/// `key` が `None` なら 12 の音名すべてが候補になる。
///
/// `base` は有限で、`|base|` が 1e14 未満であることを前提とする (`Note` の不変条件)。
pub fn correction_target(base: Cents, key: Option<MusicalKey>) -> Cents {
    // 音階の隣り合う音は 2 半音以内なので、`base` を挟む半音から 12 半音ずつ探せば必ず見つかる。
    // 極端に大きい値でも整数がはみ出さないよう、探し始めの位置を寄せる。
    let center = (base.0 / 100.0).floor().clamp(-1.0e12, 1.0e12) as i64;
    let mut best: Option<(i64, f64)> = None;
    // 低い方から順に見て、差が同じか小さければ入れ替える (ちょうど中間では高い方が残る)
    for m in (center - 12)..=(center + 13) {
        if !is_allowed(m, key) {
            continue;
        }
        let distance = (100.0 * m as f64 - base.0).abs();
        if best.is_none_or(|(_, best_distance)| distance <= best_distance) {
            best = Some((m, distance));
        }
    }
    match best {
        Some((m, _)) => Cents(100.0 * m as f64),
        // 届かない防御の処理。 探す範囲 (26 半音) は、どのキーでも音階の音を必ず含む
        None => base,
    }
}

/// 補正した中心音高。 呼ぶ側が `amount` を 0.0 以上 1.0 以下に寄せてから渡す。
/// `amount` が 0.0 なら `base`、1.0 なら `correction_target` をそのまま返す (ビット単位で同じ値)。
/// それ以外は `base + amount × (target − base)`。 結果が `-0.0` なら `0.0` にする。
pub fn corrected_center(base: Cents, key: Option<MusicalKey>, amount: f64) -> Cents {
    if amount == 0.0 {
        return base;
    }
    let target = correction_target(base, key);
    if amount == 1.0 {
        return target;
    }
    let value = base.0 + amount * (target.0 - base.0);
    // 届かない防御の処理。 `correction_target` は `-0.0` を返さないので、式の結果は `-0.0` にならない。
    // `-0.0` は `0.0` と等しいので、`==` で `-0.0` も `0.0` に置き換わる
    Cents(if value == 0.0 { 0.0 } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KeyMode;
    use proptest::prelude::*;

    fn key(tonic: u8, mode: KeyMode) -> Option<MusicalKey> {
        MusicalKey::new(tonic, mode)
    }

    /// `base` から目標の音 (セント) を求める。
    fn target_of(base: f64, key: Option<MusicalKey>) -> f64 {
        correction_target(Cents(base), key).0
    }

    #[test]
    fn no_key_target_is_the_nearest_semitone_and_ties_go_up() {
        assert_eq!(target_of(6049.0, None), 6000.0);
        // ちょうど中間は高い方。 1 ULP 下は低い方、1 ULP 上は高い方
        assert_eq!(target_of(6050.0, None), 6100.0);
        assert_eq!(target_of(f64::next_down(6050.0), None), 6000.0);
        assert_eq!(target_of(f64::next_up(6050.0), None), 6100.0);
        // 負の側 (MIDI ノート番号 0 より下)
        assert_eq!(target_of(-50.0, None), 0.0);
        assert_eq!(target_of(-51.0, None), -100.0);
        assert_eq!(target_of(-150.0, None), -100.0);
        assert_eq!(target_of(-1250.0, None), -1200.0);
        // 半音の上にちょうどあるときはそのまま
        assert_eq!(target_of(6000.0, None), 6000.0);
        assert_eq!(target_of(0.0, None), 0.0);
    }

    #[test]
    fn key_target_is_on_the_scale() {
        let c_major = key(0, KeyMode::Major);
        // C# と D の中間は D へ、E と F の中間は高い方の F へ
        assert_eq!(target_of(6150.0, c_major), 6200.0);
        // C# (6100) は音階の外で、C と D のちょうど中間。 高い方の D が目標
        assert_eq!(target_of(6100.0, c_major), 6200.0);
        assert_eq!(target_of(f64::next_down(6100.0), c_major), 6000.0);
        assert_eq!(target_of(f64::next_up(6100.0), c_major), 6200.0);
        assert_eq!(target_of(f64::next_up(6450.0), c_major), 6500.0);
        assert_eq!(target_of(6450.0, c_major), 6500.0);
        assert_eq!(target_of(f64::next_down(6450.0), c_major), 6400.0);
        // 音階の中の音はそのまま
        assert_eq!(target_of(6400.0, c_major), 6400.0);
    }

    #[test]
    fn relative_keys_have_the_same_targets() {
        // A minor (自然短音階) は C major と同じ音階
        let c_major = key(0, KeyMode::Major);
        let a_minor = key(9, KeyMode::Minor);
        let mut base = -2400.0;
        while base <= 2400.0 {
            assert_eq!(
                target_of(base, a_minor),
                target_of(base, c_major),
                "base = {base}"
            );
            base += 7.0;
        }
    }

    /// 音階に入る音名 (0 = C 〜 11 = B)。 長調と短調、主音 0〜11 の順に literal で書く。
    const MAJOR_SCALES: [[bool; 12]; 12] = [
        // C major: C D E F G A B
        [
            true, false, true, false, true, true, false, true, false, true, false, true,
        ],
        // Db major: Db Eb F Gb Ab Bb C
        [
            true, true, false, true, false, true, true, false, true, false, true, false,
        ],
        // D major: D E F# G A B C#
        [
            false, true, true, false, true, false, true, true, false, true, false, true,
        ],
        // Eb major: Eb F G Ab Bb C D
        [
            true, false, true, true, false, true, false, true, true, false, true, false,
        ],
        // E major: E F# G# A B C# D#
        [
            false, true, false, true, true, false, true, false, true, true, false, true,
        ],
        // F major: F G A Bb C D E
        [
            true, false, true, false, true, true, false, true, false, true, true, false,
        ],
        // F# major: F# G# A# B C# D# F
        [
            false, true, false, true, false, true, true, false, true, false, true, true,
        ],
        // G major: G A B C D E F#
        [
            true, false, true, false, true, false, true, true, false, true, false, true,
        ],
        // Ab major: Ab Bb C Db Eb F G
        [
            true, true, false, true, false, true, false, true, true, false, true, false,
        ],
        // A major: A B C# D E F# G#
        [
            false, true, true, false, true, false, true, false, true, true, false, true,
        ],
        // Bb major: Bb C D Eb F G A
        [
            true, false, true, true, false, true, false, true, false, true, true, false,
        ],
        // B major: B C# D# E F# G# A#
        [
            false, true, false, true, true, false, true, false, true, false, true, true,
        ],
    ];

    /// 短調 (自然短音階) の音階。 主音 0〜11 の順。
    const MINOR_SCALES: [[bool; 12]; 12] = [
        // C minor: C D Eb F G Ab Bb
        [
            true, false, true, true, false, true, false, true, true, false, true, false,
        ],
        // C# minor: C# D# E F# G# A B
        [
            false, true, false, true, true, false, true, false, true, true, false, true,
        ],
        // D minor: D E F G A Bb C
        [
            true, false, true, false, true, true, false, true, false, true, true, false,
        ],
        // Eb minor: Eb F Gb Ab Bb Cb Db
        [
            false, true, false, true, false, true, true, false, true, false, true, true,
        ],
        // E minor: E F# G A B C D
        [
            true, false, true, false, true, false, true, true, false, true, false, true,
        ],
        // F minor: F G Ab Bb C Db Eb
        [
            true, true, false, true, false, true, false, true, true, false, true, false,
        ],
        // F# minor: F# G# A B C# D E
        [
            false, true, true, false, true, false, true, false, true, true, false, true,
        ],
        // G minor: G A Bb C D Eb F
        [
            true, false, true, true, false, true, false, true, false, true, true, false,
        ],
        // G# minor: G# A# B C# D# E F#
        [
            false, true, false, true, true, false, true, false, true, false, true, true,
        ],
        // A minor: A B C D E F G
        [
            true, false, true, false, true, true, false, true, false, true, false, true,
        ],
        // Bb minor: Bb C Db Eb F Gb Ab
        [
            true, true, false, true, false, true, true, false, true, false, true, false,
        ],
        // B minor: B C# D E F# G A
        [
            false, true, true, false, true, false, true, true, false, true, false, true,
        ],
    ];

    #[test]
    fn target_is_itself_only_for_pitches_in_the_scale() {
        for scale_key in MusicalKey::ALL {
            let table = match scale_key.mode() {
                KeyMode::Major => &MAJOR_SCALES,
                KeyMode::Minor => &MINOR_SCALES,
            };
            let scale = &table[scale_key.tonic() as usize];
            for m in -24i32..=24 {
                let pitch = 100.0 * f64::from(m);
                let in_scale = scale[m.rem_euclid(12) as usize];
                let target = target_of(pitch, Some(scale_key));
                if in_scale {
                    assert_eq!(target, pitch, "{} m = {m} は音階の中", scale_key.name());
                } else {
                    // 音階の外の音は目標にならない。 長調と自然短音階では、音階の外の音名は音階の 2 つの音の
                    // ちょうど中間にあり、高い方が目標になる
                    assert_eq!(
                        target,
                        pitch + 100.0,
                        "{} m = {m} は音階の外",
                        scale_key.name()
                    );
                    let target_name = (m + 1).rem_euclid(12);
                    assert!(scale[target_name as usize], "{} m = {m}", scale_key.name());
                }
            }
        }
    }

    #[test]
    fn amount_0_and_1_are_bit_identical_and_half_is_midway() {
        let keys = [None, key(0, KeyMode::Major), key(11, KeyMode::Minor)];
        let bases = [6049.0, 6150.0, 6450.0, -37.5, -1250.0, 0.1, 12345.678];
        for scale_key in keys {
            for base in bases {
                let target = correction_target(Cents(base), scale_key);
                assert_eq!(
                    corrected_center(Cents(base), scale_key, 0.0).0.to_bits(),
                    base.to_bits()
                );
                assert_eq!(
                    corrected_center(Cents(base), scale_key, 1.0).0.to_bits(),
                    target.0.to_bits()
                );
                let half = base + 0.5 * (target.0 - base);
                assert_eq!(corrected_center(Cents(base), scale_key, 0.5).0, half);
            }
        }
        // C major の 6150 (C# と D の中間) の目標は 6200。 半分は 6175
        assert_eq!(
            corrected_center(Cents(6150.0), key(0, KeyMode::Major), 0.5),
            Cents(6175.0)
        );
        // 式の結果が -0.0 にならないことを確かめる (base = -0.0 でも 0.0 になる)
        let zero = corrected_center(Cents(-0.0), None, 0.5);
        assert_eq!(zero.0.to_bits(), 0);
    }

    fn arbitrary_key() -> impl Strategy<Value = Option<MusicalKey>> {
        (0usize..25).prop_map(|index| MusicalKey::ALL.get(index).copied())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            // 失敗の記録のファイル (proptest-regressions) をリポジトリに作らない
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn auto_stays_within_100_cents(
            base in -12000.0f64..=12000.0,
            scale_key in arbitrary_key(),
            amount in 0.0f64..=1.0,
        ) {
            let auto = corrected_center(Cents(base), scale_key, amount).0;
            let limit = if scale_key.is_some() { 100.0 } else { 50.0 };
            prop_assert!((auto - base).abs() <= limit, "base = {base}, auto = {auto}");
        }
    }
}
