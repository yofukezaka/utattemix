//! お手本なしのピッチ補正の、目標の高さの計算。 トラックの全音符の解析した中心音高と元音源上の範囲、サンプルレート、
//! 有効なキーだけから、音符ごとの目標の高さを求める純粋な関数。 今の補正の値・手で直した値・開始位置と長さの変更は見ない。
//!
//! 単独で決める音符の目標は、歌全体のずれを引いた高さに最も近いキーの音。 短い音符は、隣の音符と同じ量だけ動く。
//! 歌全体のずれは、解析の「音程のずれの推定」とは別のもので、目標の音を選ぶためだけに使う。

use std::cmp::Ordering;
use std::f64::consts::TAU;
use std::ops::Range;

use crate::{Cents, MusicalKey, Note, correction_target};

/// この長さ以上の音符を、歌全体のずれの推定と、キーにない音の規則に使う。
const LONG_NOTE_MIN_MILLIS: u64 = 150;

/// この長さ以下の音符は、隣の音符に従う。
const SHORT_NOTE_MAX_MILLIS: u64 = 100;

/// 隣の音符に従える間の上限。
const FOLLOW_GAP_MAX_MILLIS: u64 = 50;

/// 歌全体のずれを使うのに要る、150 ms 以上の音符の数。
const OFFSET_NOTES_MIN: usize = 40;

/// 4 等分のそれぞれの推定と全体の推定の差の上限。
const QUARTER_TOLERANCE_CENTS: f64 = 20.0;

/// ずれの絶対値がこれ以上なら、上下どちらのずれかをキーに合う音の長さで選ぶ。
const DIRECTION_CHOICE_MIN_CENTS: f64 = 40.0;

/// キーにない半音に寄せる差の上限。
const OUT_OF_KEY_RANGE_CENTS: f64 = 25.0;

/// 重みを付けた和の大きさが「重みの合計 × この値」以下なら、平均の向きは決まらない。
const UNDETERMINED_RATIO: f64 = 1.0e-9;

/// 推定が -50 にこの幅まで近ければ 50 にそろえる。
const SEAM_TOLERANCE_CENTS: f64 = 1.0e-9;

/// 曲の順の音符ごとの、目標の高さ (補正率 100% でかけたときの中心音高)。 戻り値は入力と同じ長さ・同じ順。
///
/// `notes` は 1 つのトラックの全音符を曲の順に並べたもの。 フレーズの境は区別しない。 `center.base` は有限で、
/// `|center.base|` が 1e14 未満であることを前提とする (`correction_target` と同じ)。
pub fn pitch_target_centers<'a>(
    notes: impl IntoIterator<Item = &'a Note>,
    sample_rate: u32,
    key: Option<MusicalKey>,
) -> Vec<Cents> {
    let notes: Vec<&Note> = notes.into_iter().collect();
    let long_notes: Vec<&Note> = notes
        .iter()
        .copied()
        .filter(|note| is_long(note, sample_rate))
        .collect();
    let offset = song_offset(&long_notes, key);
    let alone = |note: &Note| own_target(note.center.base, offset, key, is_long(note, sample_rate));
    notes
        .iter()
        .enumerate()
        .map(|(index, &note)| match partner(&notes, index, sample_rate) {
            None => alone(note),
            Some(other) => follow_target(note.center.base, other.center.base, alone(other)),
        })
        .collect()
}

/// `frames` の長さと `millis` ミリ秒の比較。 整数で比べる。
fn compare_duration(frames: u64, sample_rate: u32, millis: u64) -> Ordering {
    (u128::from(frames) * 1000).cmp(&(u128::from(sample_rate) * u128::from(millis)))
}

fn is_long(note: &Note, sample_rate: u32) -> bool {
    compare_duration(note.src.len().0, sample_rate, LONG_NOTE_MIN_MILLIS) != Ordering::Less
}

fn is_short(note: &Note, sample_rate: u32) -> bool {
    compare_duration(note.src.len().0, sample_rate, SHORT_NOTE_MAX_MILLIS) != Ordering::Greater
}

/// `index` の音符が従う相手。 100 ms 以下の音符だけが、直前か直後の、100 ms を超えて間が 50 ms 以下の音符に従う。
/// 両方あれば長いほう、同じ長さなら直前。
fn partner<'a>(notes: &[&'a Note], index: usize, sample_rate: u32) -> Option<&'a Note> {
    let note = notes[index];
    if !is_short(note, sample_rate) {
        return None;
    }
    let is_partner = |other: &Note, earlier: &Note, later: &Note| {
        // 重なった範囲と逆の順の範囲の間は 0 とする
        let gap = later.src.start.0.saturating_sub(earlier.src.end.0);
        !is_short(other, sample_rate)
            && compare_duration(gap, sample_rate, FOLLOW_GAP_MAX_MILLIS) != Ordering::Greater
    };
    let previous = index
        .checked_sub(1)
        .map(|i| notes[i])
        .filter(|previous| is_partner(previous, previous, note));
    let next = notes
        .get(index + 1)
        .copied()
        .filter(|next| is_partner(next, note, next));
    match (previous, next) {
        (Some(previous), Some(next)) if next.src.len() > previous.src.len() => Some(next),
        (previous, next) => previous.or(next),
    }
}

/// 隣に従う音符の目標の高さ。 相手と同じ量だけ動く。 相手と解析値が同じなら、相手の目標の高さをそのまま返す
/// (ビット単位で同じ値にする)。
fn follow_target(base: Cents, partner_base: Cents, partner_target: Cents) -> Cents {
    if base == partner_base {
        return partner_target;
    }
    Cents(base.0 + (partner_target.0 - partner_base.0))
}

/// 単独で決める音符の目標の高さ。 `base - offset` に最も近いキーの音。 `allow_out_of_key` が真で、
/// 最も近い半音がキーになく、その差が 25 セント以内なら、その半音。
fn own_target(base: Cents, offset: f64, key: Option<MusicalKey>, allow_out_of_key: bool) -> Cents {
    let shifted = Cents(base.0 - offset);
    if allow_out_of_key {
        let semitone = correction_target(shifted, None);
        if correction_target(semitone, key) != semitone
            && (shifted.0 - semitone.0).abs() <= OUT_OF_KEY_RANGE_CENTS
        {
            return semitone;
        }
    }
    correction_target(shifted, key)
}

/// 歌全体のずれ。 `long_notes` は 150 ms 以上の音符を曲の順に並べたもの。 使う条件を満たさなければ 0。
fn song_offset(long_notes: &[&Note], key: Option<MusicalKey>) -> f64 {
    let count = long_notes.len();
    if count < OFFSET_NOTES_MIN {
        return 0.0;
    }
    let Some(whole) = mean_offset(long_notes) else {
        return 0.0;
    };
    let quarters_agree = (0..4).all(|k| {
        mean_offset(&long_notes[quarter_range(k, count)])
            .is_some_and(|quarter| offsets_agree(whole, quarter))
    });
    if !quarters_agree {
        return 0.0;
    }
    choose_direction(long_notes, whole, key)
}

/// 中心音高の 100 セントを 1 周とする角度の、長さを重みにした平均の向き。 (-50, 50] セント。
/// 向きが決まらなければ `None`。
fn mean_offset(notes: &[&Note]) -> Option<f64> {
    let (mut x, mut y, mut total) = (0.0, 0.0, 0.0);
    for note in notes {
        let weight = note.src.len().0 as f64;
        let angle = note.center.base.0.rem_euclid(100.0) / 100.0 * TAU;
        x += weight * angle.cos();
        y += weight * angle.sin();
        total += weight;
    }
    if f64::hypot(x, y) <= total * UNDETERMINED_RATIO {
        return None;
    }
    let offset = f64::atan2(y, x) / TAU * 100.0;
    Some(if offset <= -50.0 + SEAM_TOLERANCE_CENTS {
        50.0
    } else {
        offset
    })
}

/// 100 セントを 1 周とした、近いほうの差。
fn circular_distance(a: f64, b: f64) -> f64 {
    let difference = (a - b).abs() % 100.0;
    difference.min(100.0 - difference)
}

fn offsets_agree(whole: f64, quarter: f64) -> bool {
    circular_distance(whole, quarter) <= QUARTER_TOLERANCE_CENTS
}

/// `n` 個を数で 4 等分した `k` 番目 (0〜3)。
fn quarter_range(k: usize, n: usize) -> Range<usize> {
    k * n / 4..(k + 1) * n / 4
}

/// ずれが半音の半分に近いとき、`offset` と反対の向きのうち、キーの音に寄る音符の長さの和が大きいほう。
/// 同じなら `offset` (絶対値が小さいほうか、同じ大きさ)。
fn choose_direction(notes: &[&Note], offset: f64, key: Option<MusicalKey>) -> f64 {
    if key.is_none() || offset.abs() < DIRECTION_CHOICE_MIN_CENTS {
        return offset;
    }
    let opposite = if offset < 0.0 {
        offset + 100.0
    } else {
        offset - 100.0
    };
    let length_in_key = |candidate: f64| -> u128 {
        notes
            .iter()
            .filter(|note| {
                let semitone = correction_target(Cents(note.center.base.0 - candidate), None);
                correction_target(semitone, key) == semitone
            })
            .map(|note| u128::from(note.src.len().0))
            .sum()
    };
    if length_in_key(opposite) > length_in_key(offset) {
        opposite
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CurveOverride, CurveSpan, FrameCount, KeyMode, Layered, NoteId, OutputSpan, SourceFrame,
        SourceRange, TimingLayers, TrackFrame, correction_target,
    };
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    /// テストで使うサンプルレート。 150 ms = 7200、100 ms = 4800、50 ms = 2400 フレーム。
    const RATE: u32 = 48000;

    /// 互いに従わないだけ離す間 (1 秒)。
    const FAR: u64 = 48000;

    fn c_major() -> Option<MusicalKey> {
        MusicalKey::new(0, KeyMode::Major)
    }

    fn note(base: f64, start: u64, len: u64) -> Note {
        let layer = |value: f64| Layered {
            base: value,
            auto: None,
            manual: None,
        };
        Note {
            id: NoteId(1),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(start + len),
            },
            center: Layered {
                base: Cents(base),
                auto: None,
                manual: None,
            },
            modulation_scale: layer(1.0),
            drift_scale: layer(1.0),
            gain_db: layer(0.0),
            confidence: 1.0,
            tags: BTreeSet::new(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(len),
                },
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    /// `(解析した中心音高, 長さ, 前の音符との間)` を順に並べた曲。
    fn song(specs: &[(f64, u64, u64)]) -> Vec<Note> {
        let mut end = 0;
        specs
            .iter()
            .map(|&(base, len, gap)| {
                let start = end + gap;
                end = start + len;
                note(base, start, len)
            })
            .collect()
    }

    /// `(解析した中心音高, 長さ)` の音符を、互いに従わないだけ離して並べた曲。
    fn apart(specs: &[(f64, u64)]) -> Vec<Note> {
        let specs: Vec<_> = specs.iter().map(|&(base, len)| (base, len, FAR)).collect();
        song(&specs)
    }

    fn targets(notes: &[Note], key: Option<MusicalKey>) -> Vec<Cents> {
        pitch_target_centers(notes, RATE, key)
    }

    fn cents(values: &[f64]) -> Vec<Cents> {
        values.iter().map(|&value| Cents(value)).collect()
    }

    fn offset_of(notes: &[Note]) -> Option<f64> {
        let notes: Vec<&Note> = notes.iter().collect();
        mean_offset(&notes)
    }

    fn direction_of(notes: &[Note], offset: f64, key: Option<MusicalKey>) -> f64 {
        let notes: Vec<&Note> = notes.iter().collect();
        choose_direction(&notes, offset, key)
    }

    #[track_caller]
    fn assert_offset(notes: &[Note], expected: f64) {
        let offset = offset_of(notes);
        assert!(
            offset.is_some_and(|value| (value - expected).abs() <= 1e-9),
            "offset = {offset:?}, expected = {expected}"
        );
    }

    // P1

    #[test]
    fn p1_offset_is_the_length_weighted_circular_mean() {
        assert_offset(&apart(&[(6020.0, 7200), (6040.0, 7200)]), 30.0);
        // 3:1。 6020 は角度 72 度、6040 は 144 度。 手計算: 6020 からの角度は
        // atan(sin 72° / (3 + cos 72°))。 それを 360 度 = 100 セントで直して 20 に足す
        assert_offset(
            &apart(&[(6020.0, 21600), (6040.0, 7200)]),
            24.454269793364965,
        );
        assert_offset(&apart(&[(5950.0, 7200)]), 50.0);
        assert_offset(&apart(&[(6050.0, 7200)]), 50.0);
        // 50 の両側。 和の向きは 180 度で、-50 の側に丸まっても 50 にそろう
        assert_offset(&apart(&[(6045.0, 7200), (6055.0, 7200)]), 50.0);
        assert_offset(&apart(&[(6055.0, 7200), (6045.0, 7200)]), 50.0);
    }

    /// 長さ `len` の 6030 の音符 40 個と、推定に数えない長さの 6060 の音符 1 個。 最後の目標は、
    /// ずれ 30 を使えば 6000、使わなければ 6100 (`キーなし`)。
    fn counted_probe(rate: u32, len: u64, probe_len: u64) -> Option<Cents> {
        let mut specs = vec![(6030.0, len); 40];
        specs.push((6060.0, probe_len));
        pitch_target_centers(&apart(&specs), rate, None)
            .last()
            .copied()
    }

    #[test]
    fn p1_only_notes_of_150_ms_or_more_count() {
        assert_eq!(counted_probe(48000, 7200, 5000), Some(Cents(6000.0)));
        assert_eq!(counted_probe(48000, 7199, 5000), Some(Cents(6100.0)));
        // 22050 Hz の 150 ms は 3307.5 フレーム
        assert_eq!(counted_probe(22050, 3308, 2300), Some(Cents(6000.0)));
        assert_eq!(counted_probe(22050, 3307, 2300), Some(Cents(6100.0)));
    }

    // P2

    /// `bases` の順の 150 ms の音符と、最後の 100〜150 ms の 1 個を並べた曲の、最後の目標 (`キーなし`)。
    fn probe_after(bases: &[f64], probe: f64) -> Option<Cents> {
        let mut specs: Vec<_> = bases.iter().map(|&base| (base, 7200)).collect();
        specs.push((probe, 5000));
        targets(&apart(&specs), None).last().copied()
    }

    #[test]
    fn p2_offset_needs_40_notes_and_4_agreeing_quarters() {
        assert_eq!(probe_after(&[6030.0; 39], 6060.0), Some(Cents(6100.0)));
        assert_eq!(probe_after(&[6030.0; 40], 6060.0), Some(Cents(6000.0)));
        // 42 個の 4 等分は 10・11・10・11 個
        assert_eq!(quarter_range(0, 42), 0..10);
        assert_eq!(quarter_range(1, 42), 10..21);
        assert_eq!(quarter_range(2, 42), 21..31);
        assert_eq!(quarter_range(3, 42), 31..42);
        // 3 つが 30、1 つが 0。 全体は約 22.6 で、0 の組との差が 20 を超えるので使わない。 どの組が外れても同じ
        for start in [0, 10, 20, 30] {
            let mut bases = [6030.0; 40];
            bases[start..start + 10].fill(6000.0);
            assert_eq!(probe_after(&bases, 6060.0), Some(Cents(6100.0)), "{start}");
        }
        // 最後の 1 つが 15。 全体は約 26.3 で、差が 20 以内なので使う
        let mut bases = [6030.0; 40];
        bases[30..].fill(6015.0);
        assert_eq!(probe_after(&bases, 6060.0), Some(Cents(6000.0)));
        // 4 等分の 1 つの向きが決まらない (6000 と 6050 が半分ずつ)
        let mut bases = [6030.0; 40];
        for (index, base) in bases[30..].iter_mut().enumerate() {
            *base = if index % 2 == 0 { 6000.0 } else { 6050.0 };
        }
        assert_eq!(probe_after(&bases, 6060.0), Some(Cents(6100.0)));
        // 全体も 4 等分も向きが決まらない
        let mut bases = [6000.0; 40];
        for base in bases.iter_mut().step_by(2) {
            *base = 6050.0;
        }
        assert_eq!(offset_of(&apart(&[(6000.0, 7200), (6050.0, 7200)])), None);
        assert_eq!(probe_after(&bases, 6060.0), Some(Cents(6100.0)));
    }

    #[test]
    fn p2_quarter_difference_is_circular_and_includes_20() {
        assert_eq!(circular_distance(50.0, -49.0), 1.0);
        assert_eq!(circular_distance(49.0, -49.0), 2.0);
        assert!(offsets_agree(0.0, 20.0));
        assert!(!offsets_agree(0.0, f64::next_up(20.0)));
        assert!(offsets_agree(0.0, -20.0));
        assert!(!offsets_agree(0.0, f64::next_down(-20.0)));
        // 50 と -50 の境をまたぐ組
        assert!(offsets_agree(40.0, -40.0));
        // 差が 80 の手前では、next_up 1 回分の差は引き算の丸めで消えるので、2 回進める
        assert!(!offsets_agree(40.0, f64::next_up(f64::next_up(-40.0))));
        // 4 等分が交互に +49 と -49 の曲。 全体は 50 で、差は 1 なので使う (6070 - 50 = 6020)
        let mut bases = [6049.0; 40];
        bases[10..20].fill(6051.0);
        bases[30..].fill(6051.0);
        assert_eq!(probe_after(&bases, 6070.0), Some(Cents(6000.0)));
    }

    // P3

    #[test]
    fn p3_direction_is_chosen_by_total_length_in_key() {
        let key = c_major();
        // 40 と -40 は比べる。 反対の向きだけがキーに入る音符
        assert_eq!(direction_of(&apart(&[(6140.0, 7200)]), 40.0, key), -60.0);
        assert_eq!(direction_of(&apart(&[(6060.0, 7200)]), -40.0, key), 60.0);
        // 40 未満は比べない
        let under = f64::next_down(40.0);
        assert_eq!(direction_of(&apart(&[(6140.0, 7200)]), under, key), under);
        assert_eq!(direction_of(&apart(&[(6060.0, 7200)]), -under, key), -under);
        // `キーなし` は比べない
        assert_eq!(direction_of(&apart(&[(6140.0, 7200)]), 45.0, None), 45.0);
        // 数ではなく長さの和。 6045 は +45 の側、6145 は -55 の側がキーに入る
        let longer = apart(&[
            (6045.0, 7200),
            (6045.0, 7200),
            (6045.0, 7200),
            (6145.0, 30000),
        ]);
        assert_eq!(direction_of(&longer, 45.0, key), -55.0);
        let shorter = apart(&[
            (6045.0, 7200),
            (6045.0, 7200),
            (6045.0, 7200),
            (6145.0, 21599),
        ]);
        assert_eq!(direction_of(&shorter, 45.0, key), 45.0);
        // 和が同じなら、絶対値の小さいほう
        let equal = apart(&[(6045.0, 7200), (6145.0, 7200)]);
        assert_eq!(direction_of(&equal, 45.0, key), 45.0);
        assert_eq!(direction_of(&equal, -45.0, key), -45.0);
        // 50 ちょうどで和が同じなら 50 のまま (6450 は、50 を引いても足してもキーに入る)
        assert_eq!(direction_of(&apart(&[(6450.0, 7200)]), 50.0, key), 50.0);
        // ちょうど中間は高いほう。 6090 - 40 は C# (外)、6090 + 60 は D (中)
        assert_eq!(direction_of(&apart(&[(6090.0, 7200)]), 40.0, key), -60.0);
    }

    #[test]
    fn p3_flipped_direction_moves_the_song_and_ignores_shorter_notes() {
        // 推定は -49。 6251 + 49 = 6300 (外)、6251 - 51 = 6200 (中) なので +51 になる
        let specs = [(6251.0, 7200); 40];
        assert_eq!(targets(&apart(&specs), c_major()), vec![Cents(6200.0); 40]);
        assert_eq!(targets(&apart(&specs), None), vec![Cents(6300.0); 40]);
        // -49 の側がキーに入る 150 ms 未満の音符を長く足しても、向きは変わらない
        let mut specs = specs.to_vec();
        specs.extend([(6151.0, 7199); 80]);
        assert_eq!(
            targets(&apart(&specs), c_major()).first(),
            Some(&Cents(6200.0))
        );
    }

    // P4

    #[test]
    fn p4_a_uniformly_offset_song_moves_to_neighboring_scale_notes() {
        let scale = [
            6000.0, 6200.0, 6400.0, 6500.0, 6700.0, 6900.0, 7100.0, 7200.0,
        ];
        let specs: Vec<_> = (0..40).map(|i| (scale[i % 8] - 30.0, 7200)).collect();
        let expected: Vec<f64> = (0..40).map(|i| scale[i % 8]).collect();
        assert_eq!(targets(&apart(&specs), c_major()), cents(&expected));
        // ずれ 30 の曲に、数えない長さの音符を置く。 6290 - 30 と 6310 - 30 はどちらも D。
        // ずれを引かないと、6310 は E になる
        let mut specs = vec![(6030.0, 7200); 40];
        specs.extend([(6290.0, 5000), (6310.0, 5000)]);
        let mut expected = vec![6000.0; 40];
        expected.extend([6200.0, 6200.0]);
        assert_eq!(targets(&apart(&specs), c_major()), cents(&expected));
        // ちょうど中間は高いほう。 6270 + 30 = 6300 は D と E の中間
        assert_eq!(
            own_target(Cents(6270.0), -30.0, c_major(), false),
            Cents(6400.0)
        );
        assert_eq!(
            own_target(Cents(f64::next_down(6270.0)), -30.0, c_major(), false),
            Cents(6200.0)
        );
    }

    // P5

    #[test]
    fn p5_an_out_of_key_semitone_within_25_cents_is_kept() {
        let key = c_major();
        let alone = |base: f64, len: u64, key| targets(&apart(&[(base, len)]), key);
        assert_eq!(alone(6125.0, 7200, key), cents(&[6100.0]));
        assert_eq!(alone(f64::next_up(6125.0), 7200, key), cents(&[6200.0]));
        assert_eq!(alone(6075.0, 7200, key), cents(&[6100.0]));
        assert_eq!(alone(f64::next_down(6075.0), 7200, key), cents(&[6000.0]));
        assert_eq!(alone(6125.0, 7199, key), cents(&[6200.0]));
        assert_eq!(alone(6125.0, 7200, None), cents(&[6100.0]));
        assert_eq!(alone(6125.0, 7199, None), cents(&[6100.0]));
        // 差は、ずれ 20 を引いた高さで測る
        assert_eq!(own_target(Cents(6145.0), 20.0, key, true), Cents(6100.0));
        assert_eq!(
            own_target(Cents(f64::next_up(6145.0)), 20.0, key, true),
            Cents(6200.0)
        );
        assert_eq!(own_target(Cents(6145.0), 20.0, key, false), Cents(6200.0));
    }

    // P6

    /// 相手は 6030 (単独の目標 6000、動く量 -30)、従う側は 6240 (単独の目標 6200)。 従うと 6210。
    const PARTNER: f64 = 6030.0;
    const FOLLOWER: f64 = 6240.0;

    #[test]
    fn p6_a_note_of_100_ms_follows_and_one_frame_longer_does_not() {
        let follows = song(&[(PARTNER, 9600, 0), (FOLLOWER, 4800, 0)]);
        assert_eq!(targets(&follows, None), cents(&[6000.0, 6210.0]));
        let alone = song(&[(PARTNER, 9600, 0), (FOLLOWER, 4801, 0)]);
        assert_eq!(targets(&alone, None), cents(&[6000.0, 6200.0]));
    }

    #[test]
    fn p6_only_a_note_longer_than_100_ms_can_be_followed() {
        let follows = song(&[(PARTNER, 4801, 0), (FOLLOWER, 4800, 0)]);
        assert_eq!(targets(&follows, None), cents(&[6000.0, 6210.0]));
        let alone = song(&[(PARTNER, 4800, 0), (FOLLOWER, 4800, 0)]);
        assert_eq!(targets(&alone, None), cents(&[6000.0, 6200.0]));
    }

    #[test]
    fn p6_a_gap_of_up_to_50_ms_is_followed() {
        for (gap, expected) in [(0, 6210.0), (2400, 6210.0), (2401, 6200.0)] {
            let after = song(&[(PARTNER, 9600, 0), (FOLLOWER, 4800, gap)]);
            assert_eq!(targets(&after, None), cents(&[6000.0, expected]), "{gap}");
            let before = song(&[(FOLLOWER, 4800, 0), (PARTNER, 9600, gap)]);
            assert_eq!(targets(&before, None), cents(&[expected, 6000.0]), "{gap}");
        }
        // 50 ms が 2205 フレームになる 44100 Hz
        for (gap, expected) in [(2205, 6210.0), (2206, 6200.0)] {
            let notes = song(&[(PARTNER, 9600, 0), (FOLLOWER, 4410, gap)]);
            assert_eq!(
                pitch_target_centers(&notes, 44100, None),
                cents(&[6000.0, expected]),
                "{gap}"
            );
        }
    }

    #[test]
    fn p6_the_longer_neighbor_is_followed() {
        // 直前は -30、直後は +30 動く
        let next_longer = song(&[(6030.0, 9600, 0), (FOLLOWER, 4800, 0), (6470.0, 9601, 0)]);
        assert_eq!(
            targets(&next_longer, None),
            cents(&[6000.0, 6270.0, 6500.0])
        );
        let previous_longer = song(&[(6030.0, 9601, 0), (FOLLOWER, 4800, 0), (6470.0, 9600, 0)]);
        assert_eq!(
            targets(&previous_longer, None),
            cents(&[6000.0, 6210.0, 6500.0])
        );
    }

    #[test]
    fn p6_equal_neighbors_prefer_the_previous_one() {
        let notes = song(&[(6030.0, 9600, 0), (FOLLOWER, 4800, 0), (6470.0, 9600, 0)]);
        assert_eq!(targets(&notes, None), cents(&[6000.0, 6210.0, 6500.0]));
    }

    #[test]
    fn p6_a_longer_neighbor_beyond_50_ms_is_not_followed() {
        // 長いほうの間が 50 ms を超えるので、短いほうに従う
        let next_far = song(&[
            (6030.0, 9600, 0),
            (FOLLOWER, 4800, 0),
            (6470.0, 20000, 2401),
        ]);
        assert_eq!(targets(&next_far, None), cents(&[6000.0, 6210.0, 6500.0]));
        let previous_far = song(&[
            (6030.0, 20000, 0),
            (FOLLOWER, 4800, 2401),
            (6470.0, 9600, 0),
        ]);
        assert_eq!(
            targets(&previous_far, None),
            cents(&[6000.0, 6270.0, 6500.0])
        );
    }

    #[test]
    fn p6_the_partner_target_uses_the_out_of_key_rule_the_key_and_the_offset() {
        let pair = |partner: f64, len: u64| song(&[(partner, len, 0), (FOLLOWER, 4800, 0)]);
        // 相手は 150 ms 以上なので、キーにない C# に残る。 従う側は -10
        assert_eq!(
            targets(&pair(6110.0, 9600), c_major()),
            cents(&[6100.0, 6230.0])
        );
        // 相手は 150 ms 未満なので、キーの D へ寄る。 従う側は +60
        assert_eq!(
            targets(&pair(6140.0, 5000), c_major()),
            cents(&[6200.0, 6300.0])
        );
        // ずれ 30 の曲。 相手は 6120 - 30 = 6090 で C (ずれを引かないと D)。 従う側は -120
        let mut specs = vec![(6030.0, 7200, FAR); 40];
        specs.extend([(6120.0, 5000, FAR), (6140.0, 4800, 0)]);
        let mut expected = vec![6000.0; 40];
        expected.extend([6000.0, 6020.0]);
        assert_eq!(targets(&song(&specs), c_major()), cents(&expected));
    }

    #[test]
    fn p6_does_not_search_beyond_a_short_neighbor() {
        let notes = song(&[(PARTNER, 9600, 0), (6140.0, 4800, 0), (FOLLOWER, 4800, 0)]);
        assert_eq!(targets(&notes, None), cents(&[6000.0, 6110.0, 6200.0]));
        let notes = song(&[(FOLLOWER, 4800, 0), (6140.0, 4800, 0), (PARTNER, 9600, 0)]);
        assert_eq!(targets(&notes, None), cents(&[6200.0, 6110.0, 6000.0]));
    }

    #[test]
    fn p6_first_and_last_notes_follow_their_only_neighbor() {
        let notes = song(&[(FOLLOWER, 4800, 0), (PARTNER, 9600, 0), (FOLLOWER, 4800, 0)]);
        assert_eq!(targets(&notes, None), cents(&[6210.0, 6000.0, 6210.0]));
    }

    #[test]
    fn p6_without_a_partner_the_note_decides_alone_without_the_out_of_key_rule() {
        // 6110 は C# の近くだが、100 ms 以下の音符には当たらない
        assert_eq!(
            targets(&apart(&[(6110.0, 4800)]), c_major()),
            cents(&[6200.0])
        );
        assert_eq!(
            targets(&apart(&[(6110.0, 4801)]), c_major()),
            cents(&[6200.0])
        );
        // ずれは引く。 ずれ 30 の曲の最後の 6120 は 6120 - 30 = 6090 で C (6000)。 引かなければ D
        let mut specs = vec![(6030.0, 7200); 40];
        specs.push((6120.0, 4800));
        assert_eq!(
            targets(&apart(&specs), c_major()).last(),
            Some(&Cents(6000.0))
        );
    }

    #[test]
    fn p6_the_same_base_gives_a_bit_identical_target() {
        // 6000.1 + (6000.0 - 6000.1) のような式を通さず、相手の目標をそのまま返す
        for base in [6000.1, -0.3, 1234.567] {
            let notes = song(&[(base, 9600, 0), (base, 4800, 0)]);
            let result = targets(&notes, None);
            assert_eq!(result.len(), 2, "{base}");
            assert_eq!(result[0].0.to_bits(), result[1].0.to_bits(), "{base}");
        }
    }

    #[test]
    fn p6_following_the_same_base_returns_the_partner_target_without_rounding() {
        // -40.3 + (100.0 - (-40.3)) は、丸めで 100.00000000000001 になる
        let target = follow_target(Cents(-40.3), Cents(-40.3), Cents(100.0));
        assert_eq!(target.0.to_bits(), 100.0f64.to_bits());
        assert_eq!(
            follow_target(Cents(6240.0), Cents(6030.0), Cents(6000.0)),
            Cents(6210.0)
        );
    }

    // P7

    /// 音符の始まりの 2 点に、描いたカーブを足す。
    fn add_curve(note: &mut Note) {
        let start = note.src.start;
        note.curve_override = CurveSpan::new(vec![
            (start, Cents(50.0)),
            (SourceFrame(start.0 + 1), Cents(50.0)),
        ])
        .and_then(|span| CurveOverride::new(vec![span], note.src));
        assert!(note.curve_override.is_some());
    }

    #[test]
    fn p7_state_of_the_neighbor_is_ignored() {
        let plain = song(&[(PARTNER, 9600, 0), (FOLLOWER, 4800, 0)]);
        let changes: [fn(&mut Note); 5] = [
            |note| note.center.auto = Some(Cents(7000.0)),
            |note| note.center.manual = Some(Cents(5000.0)),
            |note| note.muted = true,
            |note| note.confidence = 0.0,
            add_curve,
        ];
        for (index, change) in changes.iter().enumerate() {
            let mut notes = plain.clone();
            change(&mut notes[0]);
            assert_eq!(targets(&notes, None), cents(&[6000.0, 6210.0]), "{index}");
        }
    }

    /// ずれ約 28.4 を使う曲。 150 ms 以上の 44 個、隣に従う音符、キーにない音の規則に当たる音符を含み、
    /// 期待値と組で返す。
    fn song_using_every_rule() -> (Vec<Note>, Vec<Cents>) {
        let mut specs: Vec<(f64, u64, u64)> = (0..20)
            .flat_map(|_| [(6040.0, 9600, FAR), (6010.0, 7200, FAR)])
            .collect();
        let mut expected = vec![6000.0; 40];
        for (spec, target) in [
            // キーにない C# に残る
            ((6128.0, 9600, FAR), 6100.0),
            // 直前に従う (-28)
            ((6028.0, 9600, FAR), 6000.0),
            ((6240.0, 4800, 0), 6212.0),
            // 両側にあるので長い直前に従う (直後なら -70)
            ((6028.0, 12000, FAR), 6000.0),
            ((6240.0, 4800, 0), 6212.0),
            ((6470.0, 9600, 0), 6400.0),
            // 間が 100 ms あるので単独で決める
            ((6240.0, 4800, 4800), 6200.0),
            // 6120 - 28.4 は C。 ずれが約 20 未満なら D
            ((6120.0, 5000, FAR), 6000.0),
        ] {
            specs.push(spec);
            expected.push(target);
        }
        (song(&specs), cents(&expected))
    }

    #[test]
    fn p10_the_timing_edit_does_not_change_the_targets() {
        let (plain, expected) = song_using_every_rule();
        assert_eq!(targets(&plain, c_major()), expected);
        let with_timing = |timing: &dyn Fn(usize, &Note) -> (u64, u64)| {
            let mut notes = plain.clone();
            for (index, note) in notes.iter_mut().enumerate() {
                let (start, len) = timing(index, note);
                note.timing.manual = Some(OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(len),
                });
            }
            targets(&notes, c_major())
        };
        // すべて同じ位置で 1 フレーム
        assert_eq!(with_timing(&|_, _| (0, 1)), expected);
        // 長さはそのままで、互いに遠く離す
        assert_eq!(
            with_timing(&|index, note| (index as u64 * 1_000_000, note.src.len().0)),
            expected
        );
        // 長さの大小を入れ替える (6040 と 6010 の組、両側にある相手の組)
        assert_eq!(
            with_timing(&|index, note| {
                let len = match index {
                    0..40 if index % 2 == 0 => 7200,
                    0..40 => 96000,
                    43 => 4801,
                    45 => 20000,
                    _ => note.src.len().0,
                };
                (note.src.start.0, len)
            }),
            expected
        );
    }

    #[test]
    fn p7_the_correction_state_of_any_note_does_not_change_the_targets() {
        let (plain, expected) = song_using_every_rule();
        let changes: [fn(&mut Note); 5] = [
            |note| note.center.auto = Some(Cents(7055.0)),
            |note| note.center.manual = Some(Cents(5055.0)),
            |note| note.muted = true,
            |note| note.confidence = 0.0,
            add_curve,
        ];
        for (index, change) in changes.iter().enumerate() {
            let mut notes = plain.clone();
            notes.iter_mut().for_each(change);
            assert_eq!(targets(&notes, c_major()), expected, "{index}");
        }
    }

    // P9

    #[test]
    fn p9_amount_0_and_1_are_bit_identical() {
        use crate::corrected_center;
        let bits = |base: f64, target: f64, amount: f64| {
            corrected_center(Cents(base), Cents(target), amount)
                .0
                .to_bits()
        };
        assert_eq!(bits(-0.0, 100.0, 0.0), (-0.0f64).to_bits());
        assert_eq!(bits(-0.0, 100.0, 1.0), 100.0f64.to_bits());
        assert_eq!(bits(100.0, -0.0, 1.0), (-0.0f64).to_bits());
        assert_eq!(bits(-0.0, 100.0, 0.5), 50.0f64.to_bits());
        assert_eq!(bits(-0.0, -0.0, 0.5), 0.0f64.to_bits());
        assert_eq!(bits(6150.0, 6200.0, 0.5), 6175.0f64.to_bits());
        assert_eq!(bits(6240.0, 6210.0, 0.8), 6216.0f64.to_bits());
    }

    // P10

    fn arbitrary_key() -> impl Strategy<Value = Option<MusicalKey>> {
        prop_oneof![
            1 => Just(None),
            3 => (0usize..24).prop_map(|index| Some(MusicalKey::ALL[index])),
        ]
    }

    /// 任意の曲。 半分は中心音高が自由で、半分は全体が同じだけずれた曲 (ずれを使う経路に入る)。
    fn arbitrary_song() -> impl Strategy<Value = Vec<(f64, u64, u64)>> {
        let free = prop::collection::vec((-12000.0f64..=12000.0, 0u64..20000, 0u64..5000), 0..60);
        let offset = (
            -50.0f64..=50.0,
            prop::collection::vec(
                (-119i32..=119, -10.0f64..=10.0, 0u64..20000, 0u64..5000),
                40..80,
            ),
        )
            .prop_map(|(offset, notes)| {
                notes
                    .into_iter()
                    .map(|(m, jitter, len, gap)| (100.0 * f64::from(m) + offset + jitter, len, gap))
                    .collect()
            });
        prop_oneof![free, offset]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            // 失敗の記録のファイル (proptest-regressions) をリポジトリに作らない
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn p10_matches_the_previous_rule_when_no_new_rule_applies(
            // 39 個以下なので、ずれは使われない。 すべて 100 ms 超で、隣には従わない。 150 ms 以上の音符は、
            // 半音から 25 セントより離れた高さにして、キーにない音の規則に当たらないようにする
            specs in prop::collection::vec(
                prop_oneof![
                    (-12000.0f64..=12000.0, 4801u64..7200, 0u64..5000),
                    (-119i32..=119, 26.0f64..=74.0, 7200u64..20000, 0u64..5000)
                        .prop_map(|(m, rest, len, gap)| (100.0 * f64::from(m) + rest, len, gap)),
                ],
                0..40,
            ),
            scale_key in arbitrary_key(),
        ) {
            let mut notes = song(&specs);
            let previous: Vec<u64> = specs
                .iter()
                .map(|&(base, ..)| correction_target(Cents(base), scale_key).0.to_bits())
                .collect();
            let bits = |notes: &[Note]| -> Vec<u64> {
                targets(notes, scale_key).iter().map(|c| c.0.to_bits()).collect()
            };
            prop_assert_eq!(&bits(&notes), &previous);
            for note in &mut notes {
                note.timing.manual = Some(OutputSpan {
                    start: TrackFrame(0),
                    len: FrameCount(1),
                });
            }
            prop_assert_eq!(&bits(&notes), &previous);
        }

        #[test]
        fn p10_moves_stay_within_the_limits(
            specs in arbitrary_song(),
            scale_key in arbitrary_key(),
            amount in 0.0f64..=1.0,
        ) {
            let notes = song(&specs);
            let result = targets(&notes, scale_key);
            prop_assert_eq!(result.len(), notes.len());
            let limit = if scale_key.is_some() { 160.0 } else { 100.0 };
            for (note, target) in notes.iter().zip(result) {
                let base = note.center.base;
                let auto = crate::corrected_center(base, target, amount).0;
                prop_assert!(target.0.is_finite() && auto.is_finite());
                prop_assert!((target.0 - base.0).abs() <= limit + 1e-6, "{base:?} -> {target:?}");
                prop_assert!((auto - base.0).abs() <= limit + 1e-6, "{base:?} -> {auto}");
            }
        }
    }

    // Review Focus

    #[test]
    fn degenerate_inputs_do_not_panic() {
        assert_eq!(targets(&[], c_major()), Vec::new());
        // 1 個は単独で決める
        assert_eq!(targets(&apart(&[(6030.0, 9600)]), None), cents(&[6000.0]));
        assert_eq!(targets(&apart(&[(6030.0, 100)]), None), cents(&[6000.0]));
        assert_eq!(targets(&apart(&[(6030.0, 0)]), None), cents(&[6000.0]));
        // 重なった範囲と逆の順の範囲は、間を 0 とみなす
        let overlapping = [note(PARTNER, 0, 9600), note(FOLLOWER, 4800, 4800)];
        assert_eq!(targets(&overlapping, None), cents(&[6000.0, 6210.0]));
        let reversed = [note(PARTNER, 96000, 9600), note(FOLLOWER, 0, 4800)];
        assert_eq!(targets(&reversed, None), cents(&[6000.0, 6210.0]));
        // 極端に大きい値
        let huge = apart(&[(1.0e13, 7200); 40]);
        let result = targets(&huge, c_major());
        assert_eq!(result.len(), 40);
        assert!(result.iter().all(|target| target.0.is_finite()));
    }
}
