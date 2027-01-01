//! 組の候補 (1 対 1、1 対 2〜4、2〜4 対 1) と、その得。
//!
//! 数値は手元の曲の測定で選んだもので (2027-01-02)、この後の測定の結果でも直す。

use vox_model::{Cents, Seconds};

use super::NoteToMatch;

/// 結んでよい始まりの差の上限 (ns)。 400 ms。 歌の走りと遅れを吸いつつ、隣の音符まで広がりすぎない幅。
const MAX_START_DIFFERENCE_NS: i64 = 400_000_000;
/// 結んでよい高さの差の上限 (100 万分の 1 セント)。 200 セント。 オクターブの倍数は除かないので、
/// 1 オクターブ違う音符も、3 度以上のハモリも結ばない。
const MAX_PITCH_DIFFERENCE_MICRO_CENTS: i64 = 200_000_000;
/// 結んでよい重なりの割合 (重なる長さ ÷ 短いほうの長さ) の下限は、この数の逆数 (0.2)。 始まりが近くても、
/// ほとんど重ならない音符は結ばない。 整数で比べて、ちょうど 0.2 を含める。
const OVERLAP_FLOOR_DIVISOR: i64 = 5;
/// 始まりの差が `START_COST_UNIT_NS` のときの費用。 人の歌では始まりがずれるので、重みは小さい。
const START_COST_WEIGHT: f64 = 0.1;
/// 始まりの差の費用の割る数 (ns)。 300 ms。 上限とは別に決める。
const START_COST_UNIT_NS: i64 = 300_000_000;
/// 高さの差が `PITCH_COST_UNIT_MICRO_CENTS` のときの費用。
const PITCH_COST_WEIGHT: f64 = 0.2;
/// 高さの差の費用の割る数 (100 万分の 1 セント)。 250 セント。 上限とは別に決める。
const PITCH_COST_UNIT_MICRO_CENTS: i64 = 250_000_000;
/// 重なりがまったくないときの費用。 同じ時刻に鳴っている音符を優先するので、重みは最も大きい。
const OVERLAP_COST_WEIGHT: f64 = 0.3;
/// 結ばない音符 1 つの費用。 条件を満たす組は、必ず結ばないより安くなる大きさにする (下の assert)。
const UNMATCHED_COST: f64 = 0.3;
/// まとめる音符の数の上限。 1 つの音が細切れに解析される数の目安。
const MAX_GROUP_NOTES: usize = 4;
/// まとめる側の、隣り合う音符の間の上限 (ns)。 100 ms。 これより離れた音符は別の音である。
const MAX_GROUP_GAP_NS: i64 = 100_000_000;
/// まとめる側の高さの差 (最大 − 最小) の上限 (100 万分の 1 セント)。 70 セント。
/// 高さの違う 2 つの音 (半音違い) を 1 組にしない。
const MAX_GROUP_SPREAD_MICRO_CENTS: i64 = 70_000_000;
/// まとめる側の 2 個目から 1 個につき足す費用。 同じ高さの連打どうしが 1 対 1 で結ばれるようにする。
const EXTRA_NOTE_COST: f64 = 0.1;

/// 組の費用。 notes は組に入る両方の音符の数の合計。 移調量が「なし」なら、高さの差に 0 を渡す。
const fn cost(
    start_difference_ns: i64,
    pitch_difference_micro_cents: i64,
    overlap_share: f64,
    notes: usize,
) -> f64 {
    START_COST_WEIGHT * (start_difference_ns as f64 / START_COST_UNIT_NS as f64)
        + PITCH_COST_WEIGHT
            * (pitch_difference_micro_cents as f64 / PITCH_COST_UNIT_MICRO_CENTS as f64)
        + OVERLAP_COST_WEIGHT * (1.0 - overlap_share)
        + EXTRA_NOTE_COST * (notes - 2) as f64
}

/// 条件の上限いっぱいの組でも、その音符をどれも結ばないより安いか。
const fn cheaper_than_unmatched(notes: usize) -> bool {
    cost(
        MAX_START_DIFFERENCE_NS,
        MAX_PITCH_DIFFERENCE_MICRO_CENTS,
        1.0 / OVERLAP_FLOOR_DIVISOR as f64,
        notes,
    ) < UNMATCHED_COST * notes as f64
}

// 候補の得は必ず正で、結ばない相手は条件だけで決まる。 数値を変えて崩れたら、コンパイルで気付く
// (1 対 1 と、1 対 4)。
const _: () = assert!(cheaper_than_unmatched(2) && cheaper_than_unmatched(1 + MAX_GROUP_NOTES));

/// 秒を ns の整数に丸める。 丸めて同じ値なら、同じとみなす。
fn nanos(seconds: f64) -> i64 {
    (seconds * 1e9).round() as i64
}

/// セントを 100 万分の 1 の整数に丸める。
fn micro_cents(cents: f64) -> i64 {
    (cents * 1e6).round() as i64
}

/// 得と費用を比べる単位 (1e-9) の整数に丸める。 整数の和は、足す順で変わらない。
fn gain_units(gain: f64) -> i64 {
    (gain * 1e9).round() as i64
}

/// 列の中で続く番号の並び。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub start: usize,
    pub len: usize,
}

impl Span {
    pub fn end(self) -> usize {
        self.start + self.len
    }

    pub fn indices(self) -> std::ops::Range<usize> {
        self.start..self.end()
    }
}

/// 組の候補 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Candidate {
    pub own: Span,
    pub reference: Span,
    /// 結ばない費用の合計 − 組の費用 (1e-9 単位)。 正。
    pub gain: i64,
    pub start_difference_ns: i64,
}

/// 組の片側を、1 つの音とみなしたもの。
struct Side {
    start: f64,
    center: f64,
}

/// 候補を、自分の音符の最初の番号の順に並べて返す。
///
/// `None` の音符は、結ばず、その前後をまとめもしない。 ここでの `None` は、自動で結ばない音符か、値が
/// 使えない音符である。 `match_notes` に渡された使えない音符 (お手本の `None`) は、詰めて渡さない。
pub(super) fn candidates(
    own: &[Option<NoteToMatch>],
    reference: &[Option<NoteToMatch>],
    transpose_semitones: Option<i32>,
) -> Vec<Candidate> {
    let mut by_start: Vec<(f64, usize)> = reference
        .iter()
        .enumerate()
        .filter_map(|(index, note)| note.map(|note| (note.start.0, index)))
        .collect();
    by_start.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let reference_runs: Vec<usize> = (0..reference.len())
        .map(|first| run_len(reference, first))
        .collect();
    // 二分探索の範囲は、丸めの分だけ広く取る。 上限の内かどうかは、組ごとに丸めてから確かめる。
    let reach = MAX_START_DIFFERENCE_NS as f64 * 1e-9 + 1e-6;

    let mut found = Vec::new();
    for (first, note) in own.iter().enumerate() {
        let Some(Seconds(start)) = note.map(|note| note.start) else {
            continue;
        };
        let own_run = run_len(own, first);
        let from = by_start.partition_point(|&(other, _)| other < start - reach);
        let near = by_start[from..]
            .iter()
            .take_while(|&&(other, _)| other <= start + reach);
        for &(_, reference_first) in near {
            let one_to_many = (1..=reference_runs[reference_first]).map(|len| (1, len));
            let many_to_one = (2..=own_run).map(|len| (len, 1));
            for (own_len, reference_len) in one_to_many.chain(many_to_one) {
                let own_span = Span {
                    start: first,
                    len: own_len,
                };
                let reference_span = Span {
                    start: reference_first,
                    len: reference_len,
                };
                let evaluated = evaluate(
                    &own[own_span.indices()],
                    &reference[reference_span.indices()],
                    transpose_semitones,
                );
                if let Some((gain, start_difference_ns)) = evaluated {
                    found.push(Candidate {
                        own: own_span,
                        reference: reference_span,
                        gain,
                        start_difference_ns,
                    });
                }
            }
        }
    }
    found
}

/// `first` から続けてまとめられる音符の数 (間と高さの差だけを見る)。 `first` が `None` なら 0。
fn run_len(notes: &[Option<NoteToMatch>], first: usize) -> usize {
    let mut previous: Option<NoteToMatch> = None;
    let mut lowest = f64::INFINITY;
    let mut highest = f64::NEG_INFINITY;
    notes[first..]
        .iter()
        .take(MAX_GROUP_NOTES)
        .map_while(|&note| {
            let note = note?;
            // 時刻の順が番号の順と違っても、離れていれば間が正になる。
            let apart = previous.is_some_and(|previous| {
                let gap = (note.start.0 - previous.end.0).max(previous.start.0 - note.end.0);
                nanos(gap) > MAX_GROUP_GAP_NS
            });
            lowest = lowest.min(note.center.0);
            highest = highest.max(note.center.0);
            previous = Some(note);
            (!apart && micro_cents(highest - lowest) <= MAX_GROUP_SPREAD_MICRO_CENTS).then_some(())
        })
        .count()
}

/// 組の得と始まりの差を返す。 結べないときは `None`。
///
/// own と reference の少なくとも片方は 1 個で、もう片方は `run_len` の範囲内。
fn evaluate(
    own: &[Option<NoteToMatch>],
    reference: &[Option<NoteToMatch>],
    transpose_semitones: Option<i32>,
) -> Option<(i64, i64)> {
    if own.len() > 1 && !all_overlap(own, reference) {
        return None;
    }
    if reference.len() > 1 && !all_overlap(reference, own) {
        return None;
    }
    let own_side = side(own)?;
    let reference_side = side(reference)?;

    let start_difference_ns = nanos((own_side.start - reference_side.start).abs());
    if start_difference_ns > MAX_START_DIFFERENCE_NS {
        return None;
    }
    let pitch = match transpose_semitones {
        None => 0,
        Some(semitones) => {
            let transposed = Cents(reference_side.center + 100.0 * f64::from(semitones));
            let difference = pitch_difference(Cents(own_side.center), transposed)?;
            if difference > MAX_PITCH_DIFFERENCE_MICRO_CENTS {
                return None;
            }
            difference
        }
    };
    let share = overlap_share(own, reference)?;
    let notes = own.len() + reference.len();
    let cost = cost(start_difference_ns, pitch, share, notes);
    let gain = gain_units(UNMATCHED_COST * notes as f64 - cost);
    Some((gain, start_difference_ns))
}

/// 高さの差の大きさ (100 万分の 1 セント)。 オクターブの倍数は除かない。
fn pitch_difference(own: Cents, reference: Cents) -> Option<i64> {
    let difference = (own.0 - reference.0).abs();
    // あふれた差は、比べられない。
    difference.is_finite().then(|| micro_cents(difference))
}

/// 2 つの音符が、実際の時刻で重なる長さ (秒)。 重ならなければ 0。
fn overlap_seconds(a: &NoteToMatch, b: &NoteToMatch) -> f64 {
    (a.end.0.min(b.end.0) - a.start.0.max(b.start.0)).max(0.0)
}

/// 重なりの割合。 両側の音符のすべての組み合わせで重なる長さを足し、短いほうの側の長さ (音符の長さの
/// 合計で、間の空きは入れない) で割る。 同じ側の音符どうしが重なっていても 1 を超えない。 下限に
/// 届かないときと、重なりがないとき (長さが ns に丸めて 0 の音符) は `None`。
fn overlap_share(own: &[Option<NoteToMatch>], reference: &[Option<NoteToMatch>]) -> Option<f64> {
    let overlap: f64 = own
        .iter()
        .flatten()
        .flat_map(|own| {
            reference
                .iter()
                .flatten()
                .map(move |reference| overlap_seconds(own, reference))
        })
        .sum();
    let length = |side: &[Option<NoteToMatch>]| -> f64 {
        side.iter()
            .flatten()
            .map(|note| note.end.0 - note.start.0)
            .sum()
    };
    let overlap = nanos(overlap);
    let shorter = nanos(length(own).min(length(reference)));
    (overlap > 0 && overlap.saturating_mul(OVERLAP_FLOOR_DIVISOR) >= shorter)
        .then(|| (overlap as f64 / shorter as f64).min(1.0))
}

/// まとめる側のどの音符も、自分の長さの半分以上が、相手と実際の時刻で重なるか。
fn all_overlap(parts: &[Option<NoteToMatch>], single: &[Option<NoteToMatch>]) -> bool {
    let Some(Some(single)) = single.first() else {
        return false;
    };
    parts.iter().flatten().all(|part| {
        nanos(overlap_seconds(part, single)).saturating_mul(2) >= nanos(part.end.0 - part.start.0)
    })
}

/// 始まりは最初の音符、高さは長さで重みを付けた平均。
fn side(notes: &[Option<NoteToMatch>]) -> Option<Side> {
    let first = (*notes.first()?)?;
    let center = if notes.len() == 1 {
        first.center.0
    } else {
        let (sum, length) = notes
            .iter()
            .flatten()
            .fold((0.0, 0.0), |(sum, length), note| {
                let seconds = note.end.0 - note.start.0;
                (sum + note.center.0 * seconds, length + seconds)
            });
        sum / length
    };
    Some(Side {
        start: first.start.0,
        center,
    })
}
