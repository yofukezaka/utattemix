//! 組の候補 (1 対 1、1 対 2〜4、2〜4 対 1) と、その得。
//!
//! 数値はすべて初期値で、手元の曲の測定の結果で直す。

use vox_model::{Cents, Seconds};

use super::NoteToMatch;

/// 結んでよい始まりの差の上限 (ns)。 800 ms。 歌の走りと遅れを吸い、隣の音符まで広がりすぎない幅。
const MAX_START_DIFFERENCE_NS: i64 = 800_000_000;
/// 結んでよい高さの差 (オクターブの倍数を除いた残り) の上限 (100 万分の 1 セント)。 250 セント。
/// 音程の外れた歌でも当たり、ハモリ (3 度以上) は結ばない幅。
const MAX_PITCH_DIFFERENCE_MICRO_CENTS: i64 = 250_000_000;
/// 費用のうち、始まりの差が上限のときの分。 高さの差と同じ重さにする。
const START_COST_WEIGHT: f64 = 0.5;
/// 費用のうち、高さの差が上限のときの分。 始まりの差と同じ重さにする。
const PITCH_COST_WEIGHT: f64 = 0.5;
/// オクターブの差があるときに足す費用。 始まりの差が同じなら、同じオクターブのほうを選ぶため。
const OCTAVE_COST: f64 = 0.2;
/// 結ばない音符 1 つの費用。 2 つを結ばない費用 (0.8) より高い組は作らない。
const UNMATCHED_COST: f64 = 0.4;
/// まとめる音符の数の上限。 1 つの音が細切れに解析される数の目安。
const MAX_GROUP_NOTES: usize = 4;
/// まとめる側の、隣り合う音符の間の上限 (ns)。 100 ms。 これより離れた音符は別の音である。
const MAX_GROUP_GAP_NS: i64 = 100_000_000;
/// まとめる側の高さの差 (最大 − 最小) の上限 (100 万分の 1 セント)。 70 セント。
/// 高さの違う 2 つの音 (半音違い) を 1 組にしない。
const MAX_GROUP_SPREAD_MICRO_CENTS: i64 = 70_000_000;
/// まとめる側の 2 個目から 1 個につき足す費用。 同じ高さの連打どうしが 1 対 1 で結ばれるようにする。
const EXTRA_NOTE_COST: f64 = 0.1;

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
    /// 結ばない費用の合計 − 組の費用 (1e-9 単位)。 0 以上。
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

/// 組の得と始まりの差を返す。 結べないときと、得が負のときは `None`。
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
    let start_ratio = start_difference_ns as f64 / MAX_START_DIFFERENCE_NS as f64;
    let cost = match transpose_semitones {
        None => start_ratio,
        Some(semitones) => {
            let transposed = Cents(reference_side.center + 100.0 * f64::from(semitones));
            let (residue, octave) = pitch_difference(Cents(own_side.center), transposed)?;
            if residue > MAX_PITCH_DIFFERENCE_MICRO_CENTS {
                return None;
            }
            let pitch_ratio = residue as f64 / MAX_PITCH_DIFFERENCE_MICRO_CENTS as f64;
            let octave_cost = if octave { OCTAVE_COST } else { 0.0 };
            START_COST_WEIGHT * start_ratio + PITCH_COST_WEIGHT * pitch_ratio + octave_cost
        }
    };
    let notes = own.len() + reference.len();
    let cost = cost + EXTRA_NOTE_COST * (notes - 2) as f64;
    let gain = gain_units(UNMATCHED_COST * notes as f64 - cost);
    (gain >= 0).then_some((gain, start_difference_ns))
}

/// 高さの差の、オクターブの倍数を除いた残りの大きさと、オクターブの差があるか。
fn pitch_difference(own: Cents, reference: Cents) -> Option<(i64, bool)> {
    let difference = own.0 - reference.0;
    // あふれた差は、比べられない。
    if !difference.is_finite() {
        return None;
    }
    let octaves = (difference / 1200.0).round();
    let residue = (difference - 1200.0 * octaves).abs();
    Some((micro_cents(residue), octaves != 0.0))
}

/// 始まりをそろえたときに、まとめる側のどの音符も、自分の長さの半分以上が相手と重なるか。
fn all_overlap(parts: &[Option<NoteToMatch>], single: &[Option<NoteToMatch>]) -> bool {
    let (Some(Some(first)), Some(Some(single))) = (parts.first(), single.first()) else {
        return false;
    };
    let single_length = single.end.0 - single.start.0;
    parts.iter().flatten().all(|part| {
        let from = part.start.0 - first.start.0;
        let to = part.end.0 - first.start.0;
        let overlap = to.min(single_length) - from.max(0.0);
        nanos(overlap).saturating_mul(2) >= nanos(part.end.0 - part.start.0)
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
