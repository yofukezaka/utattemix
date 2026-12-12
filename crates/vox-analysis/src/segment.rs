//! 音符の HMM (ビタビ) と、境界の規則。

use vox_model::Cents;

use crate::stats::median;

/// 半音ごとの音高の数 (3300 + `tuning_offset` + 100 p セント、p = 0..=60。 `tuning_offset` は `viterbi_states` を参照)。
pub(crate) const PITCH_COUNT: usize = 61;
/// 状態の数: 音符の外 1、音高ごとの「始まり」と「続き」。
pub(crate) const STATE_COUNT: usize = 1 + 2 * PITCH_COUNT;
/// 音符の外の状態の番号。
pub(crate) const OUTSIDE: usize = 0;

/// 音高 `pitch` の「音符の始まり」の状態の番号。
pub(crate) fn begin_state(pitch: usize) -> usize {
    1 + pitch
}

/// 音高 `pitch` の「音符の続き」の状態の番号。
pub(crate) fn continue_state(pitch: usize) -> usize {
    1 + PITCH_COUNT + pitch
}

/// 音高の状態の観測の幅 (セント)。
const OBS_SIGMA_CENTS: f64 = 50.0;
/// 観測の費用の上限を決める距離 (セント)。
const OBS_CAP_CENTS: f64 = 200.0;
/// 有声のフレームが音符の外になる費用。
const VOICED_OUTSIDE_COST: f64 = 12.0;
/// 違う音高の音符に続ける費用。
const PITCH_CHANGE_COST: f64 = 8.0;
/// 同じ音高で音符を区切る費用。
const SAME_PITCH_NEW_NOTE_COST: f64 = 6.0;
/// 発音位置の候補で音符を続ける費用の係数。
const ONSET_STAY_GAIN: f64 = 20.0;
/// しゃくり・フォールとして結合する音符自身が、最初から最後までに動く音高 (セント) の下限。 平らな短い音符
/// (速い上行・下行の途中の音符) を結合しないため。
const MIN_SLIDE_CENTS: f64 = 30.0;
/// 結合してよい境界の音量の上昇 (dB)。 これ未満なら結合する。
const MERGE_MAX_RISE_DB: f64 = 6.0;

/// 音符のフレームの範囲 (両端を含む)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameRange {
    pub first: usize,
    pub last: usize,
}

impl FrameRange {
    /// フレームの数。
    pub(crate) fn len(&self) -> usize {
        self.last + 1 - self.first
    }
}

/// 値の小さい 2 つ (値と番号)。 同じ値なら番号の小さい方を先にする。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Smallest {
    pub first: (f64, usize),
    pub second: (f64, usize),
}

impl Smallest {
    /// 番号 `excluded` を除いた最小 (同じ値なら番号の小さい方)。
    pub(crate) fn best_other_than(&self, excluded: usize) -> (f64, usize) {
        if self.first.1 == excluded {
            self.second
        } else {
            self.first
        }
    }
}

/// `values` の最小と 2 番目の最小 (番号の小さい順に見て、同じ値なら番号の小さい方を先にする)。
///
/// `values` は 2 個以上。 無限大の値も扱える (番号は小さい方が先)。
pub(crate) fn two_smallest(values: &[f64]) -> Smallest {
    let mut first = (f64::INFINITY, usize::MAX);
    let mut second = (f64::INFINITY, usize::MAX);
    for (index, value) in values.iter().enumerate() {
        // 番号の小さい順に見るので、真に小さいときだけ置き換えれば、同じ値では番号の小さい方が先に残る。
        if first.1 == usize::MAX || *value < first.0 {
            second = first;
            first = (*value, index);
        } else if second.1 == usize::MAX || *value < second.0 {
            second = (*value, index);
        }
    }
    Smallest { first, second }
}

/// 前のフレームの費用から、音高 `pitch` の「始まり」に入る最良の前の状態 (状態の番号) とその費用。
///
/// 前の状態は、音符の外 (費用 0 で入る)、同じ音高の「続き」(`SAME_PITCH_NEW_NOTE_COST`)、
/// 違う音高の「続き」(`PITCH_CHANGE_COST`)。 同じ費用なら番号の小さい状態を選ぶ。
/// 違う音高の「続き」の最良は、`smallest` (「続き」の費用の最小と 2 番目の最小) から求める。
pub(crate) fn best_into_begin(
    previous_outside: f64,
    previous_continue: &[f64],
    smallest: &Smallest,
    pitch: usize,
) -> (f64, usize) {
    let mut best = (previous_outside, OUTSIDE);
    let same = (
        previous_continue[pitch] + SAME_PITCH_NEW_NOTE_COST,
        continue_state(pitch),
    );
    let (other_cost, other_pitch) = smallest.best_other_than(pitch);
    let other = (other_cost + PITCH_CHANGE_COST, continue_state(other_pitch));
    // 状態の番号の小さい順 (外、続き (音高の小さい順)) に見て、真に小さいときだけ置き換える。
    let (earlier, later) = if same.1 < other.1 {
        (same, other)
    } else {
        (other, same)
    };
    for candidate in [earlier, later] {
        if candidate.0 < best.0 {
            best = candidate;
        }
    }
    best
}

/// 有声のフレームの観測の費用: 音高の状態 `pitch` (3300 + `tuning_offset` + 100 × pitch セント) から `f0`
/// までの距離の 2 乗を幅で割った値 (距離は `OBS_CAP_CENTS` で頭打ち)。
fn observation_cost(f0: f64, pitch: usize, tuning_offset: f64) -> f64 {
    let distance = f0 - (3300.0 + tuning_offset + 100.0 * pitch as f64);
    (distance * distance).min(OBS_CAP_CENTS * OBS_CAP_CENTS)
        / (2.0 * OBS_SIGMA_CENTS * OBS_SIGMA_CENTS)
}

/// ビタビをキャンセルの確認で区切るフレームの数。
const CHUNK_FRAMES: usize = 4096;

/// 各フレームの最良の状態の列を、ビタビで求める。
///
/// 状態は、音符の外 `O`、音高ごとの「始まり」`B_p` と「続き」`N_p` (計 123)。 費用は負の対数 (小さいほど良い)。
/// 有声でないフレームは `O` だけが可能 (費用 0)。 有声のフレームは `O` が `VOICED_OUTSIDE_COST`、`B_p`・`N_p` が
/// 観測の費用。 遷移は `O→O`・`O→B_q`・`B_p→N_p`・`N_p→O` が 0、`N_p→N_p` が `ONSET_STAY_GAIN × onset[n]`、
/// `N_p→B_p` が `SAME_PITCH_NEW_NOTE_COST`、`N_p→B_q` (q ≠ p) が `PITCH_CHANGE_COST`。
/// 同じ費用なら番号の小さい状態を選ぶ (後ろ向きの手がかりは `u8`)。
///
/// `f0[n]` は有声なら F0。 `onset[n]` は発音位置の候補の強さ (候補でなければ 0.0)。 `f0` と `onset` は同じ長さ。
/// `tuning_offset` (セント) は、音高の状態をずらす量で、状態 p の音高は 3300 + `tuning_offset` + 100 p になる。
/// 範囲の端も含めて 61 の状態をすべてずらし、端の外の F0 は観測の費用の上限で頭打ちになる。 状態の数・間隔と、
/// 遷移・観測の費用の形は、`tuning_offset` によらない (0.0 なら半音ちょうどの状態)。
/// `stop` は先頭のフレームの前と、4096 フレームごとの前に、済んだ割合 (0.0 以上 1.0 未満) を渡して呼ぶ
/// (フレームがなければ呼ばない)。 `true` を返すと `None` を返す。
///
/// # Panics
///
/// `f0` と `onset` の長さが違うとき。
pub(crate) fn viterbi_states(
    f0: &[Option<Cents>],
    onset: &[f64],
    tuning_offset: f64,
    stop: &mut dyn FnMut(f64) -> bool,
) -> Option<Vec<u8>> {
    assert_eq!(
        f0.len(),
        onset.len(),
        "f0 と onset は同じ長さにしてください"
    );
    let frame_count = f0.len();
    if frame_count == 0 {
        return Some(Vec::new());
    }
    let mut back = vec![0_u8; frame_count * STATE_COUNT];
    let mut previous = vec![f64::INFINITY; STATE_COUNT];
    let mut current = vec![f64::INFINITY; STATE_COUNT];
    if stop(0.0) {
        return None;
    }
    // 先頭のフレーム: 音符の外か、音符の始まりから始める。
    fill_first_frame(f0[0], tuning_offset, &mut current);
    for n in 1..frame_count {
        if n % CHUNK_FRAMES == 0 && stop(n as f64 / frame_count as f64) {
            return None;
        }
        std::mem::swap(&mut previous, &mut current);
        let previous_continue = &previous[continue_state(0)..];
        let smallest = two_smallest(previous_continue);
        let frame_back = &mut back[n * STATE_COUNT..(n + 1) * STATE_COUNT];
        // 音符の外へ入る最良の前の状態: 外か、いずれかの「続き」 (費用 0。 同じ費用なら番号の小さい外)。
        let (from_continue, from_pitch) = smallest.first;
        let (into_outside, outside_from) = if previous[OUTSIDE] <= from_continue {
            (previous[OUTSIDE], OUTSIDE)
        } else {
            (from_continue, continue_state(from_pitch))
        };
        frame_back[OUTSIDE] = outside_from as u8;
        match f0[n] {
            None => {
                // 有声でないフレームは音符の外だけが可能。
                current.fill(f64::INFINITY);
                current[OUTSIDE] = into_outside;
            }
            Some(cents) => {
                current[OUTSIDE] = VOICED_OUTSIDE_COST + into_outside;
                let stay = ONSET_STAY_GAIN * onset[n];
                for pitch in 0..PITCH_COUNT {
                    let observation = observation_cost(cents.0, pitch, tuning_offset);
                    let (begin_cost, begin_from) =
                        best_into_begin(previous[OUTSIDE], previous_continue, &smallest, pitch);
                    current[begin_state(pitch)] = observation + begin_cost;
                    frame_back[begin_state(pitch)] = begin_from as u8;

                    let after_begin = previous[begin_state(pitch)];
                    let after_stay = previous_continue[pitch] + stay;
                    let (continue_cost, continue_from) = if after_begin <= after_stay {
                        (after_begin, begin_state(pitch))
                    } else {
                        (after_stay, continue_state(pitch))
                    };
                    current[continue_state(pitch)] = observation + continue_cost;
                    frame_back[continue_state(pitch)] = continue_from as u8;
                }
            }
        }
    }
    // 最後のフレームの最良の状態 (同じ費用なら番号の小さい状態) から、後ろ向きにたどる。
    let mut state = 0;
    for (index, cost) in current.iter().enumerate() {
        if *cost < current[state] {
            state = index;
        }
    }
    let mut states = vec![0_u8; frame_count];
    for n in (0..frame_count).rev() {
        states[n] = state as u8;
        if n > 0 {
            state = usize::from(back[n * STATE_COUNT + state]);
        }
    }
    Some(states)
}

/// 先頭のフレームの費用を `costs` に書く (有声でなければ音符の外だけ、有声なら外と各音高の「始まり」)。
fn fill_first_frame(f0: Option<Cents>, tuning_offset: f64, costs: &mut [f64]) {
    costs.fill(f64::INFINITY);
    match f0 {
        None => costs[OUTSIDE] = 0.0,
        Some(cents) => {
            costs[OUTSIDE] = VOICED_OUTSIDE_COST;
            for pitch in 0..PITCH_COUNT {
                costs[begin_state(pitch)] = observation_cost(cents.0, pitch, tuning_offset);
            }
        }
    }
}

/// 状態の列を音符のフレームの範囲にする (「始まり」から、次の「始まり」か「外」の前まで)。
pub(crate) fn notes_from_states(states: &[u8]) -> Vec<FrameRange> {
    let mut notes: Vec<FrameRange> = Vec::new();
    let mut open: Option<usize> = None;
    for (n, state) in states.iter().enumerate() {
        let state = usize::from(*state);
        let is_begin = (begin_state(0)..=begin_state(PITCH_COUNT - 1)).contains(&state);
        let is_continue = state >= continue_state(0);
        if (is_begin || !is_continue)
            && let Some(first) = open.take()
        {
            notes.push(FrameRange { first, last: n - 1 });
        }
        if is_begin {
            open = Some(n);
        }
    }
    if let Some(first) = open {
        notes.push(FrameRange {
            first,
            last: states.len() - 1,
        });
    }
    notes
}

/// 最短の音符のフレームの数 `ceil(0.030 × sample_rate / hop)`。
pub(crate) fn min_note_frames(hop: usize, sample_rate: u32) -> usize {
    (30 * sample_rate as usize).div_ceil(1000 * hop)
}

/// 音符の F0 (有声のフレームだけからなる範囲)。
fn note_f0s(f0: &[Option<Cents>], note: FrameRange) -> Vec<f64> {
    f0[note.first..=note.last]
        .iter()
        .map(|frame| frame.expect("音符のフレームは有声").0)
        .collect()
}

fn frame_f0(f0: &[Option<Cents>], frame: usize) -> f64 {
    f0[frame].expect("音符のフレームは有声").0
}

/// 音符の長さが `limit_ms` ミリ秒以下か (整数で比べる)。
fn is_at_most_ms(note: FrameRange, hop: usize, sample_rate: u32, limit_ms: u64) -> bool {
    (note.len() as u64) * (hop as u64) * 1000 <= limit_ms * u64::from(sample_rate)
}

/// 音符の境界 (後ろの音符の最初のフレーム `boundary`) の前後 2 フレームの音量の上昇 (dB)。
fn boundary_rise_db(loudness_db: &[f32], boundary: usize) -> f64 {
    let after = (boundary + 2).min(loudness_db.len() - 1);
    let before = boundary.saturating_sub(2);
    f64::from(loudness_db[after]) - f64::from(loudness_db[before])
}

/// しゃくりの結合: 音符 A の直後に隙間なく音符 B が続き、A が 250 ms 以下で、A の最初の F0 が B の F0 の
/// 中央値より 50 セント以上低く、A 自身が最初から最後までに 30 セント以上上がり、A のすべての F0 が
/// B の F0 の中央値 + 20 セント未満で、境界の音量の上昇が
/// `MERGE_MAX_RISE_DB` 未満なら、A を B に含める。
fn merge_scoops(
    notes: &mut Vec<FrameRange>,
    f0: &[Option<Cents>],
    loudness_db: &[f32],
    hop: usize,
    sample_rate: u32,
) {
    let mut index = 0;
    while index + 1 < notes.len() {
        let (a, b) = (notes[index], notes[index + 1]);
        let touching = a.last + 1 == b.first;
        let merge = touching && is_at_most_ms(a, hop, sample_rate, 250) && {
            let median_b = median(&note_f0s(f0, b));
            frame_f0(f0, a.first) <= median_b - 50.0
                && frame_f0(f0, a.last) - frame_f0(f0, a.first) >= MIN_SLIDE_CENTS
                && note_f0s(f0, a).iter().all(|value| *value < median_b + 20.0)
                && boundary_rise_db(loudness_db, b.first) < MERGE_MAX_RISE_DB
        };
        if merge {
            notes[index + 1].first = a.first;
            notes.remove(index);
        } else {
            index += 1;
        }
    }
}

/// 上から下がって入る音符の結合 (しゃくりの結合と対称): 音符 A の直後に隙間なく音符 B が続き、A が 250 ms 以下で、
/// A の最初の F0 が B の F0 の中央値より 50 セント以上高く、A 自身が最初から最後までに 30 セント以上下がり、
/// A のすべての F0 が B の F0 の中央値 − 20 セントより高く、境界の音量の上昇が `MERGE_MAX_RISE_DB` 未満なら、
/// A を B に含める。 しゃくりと違い、タグは付けない (しゃくりのタグは上がる表現だけ)。
fn merge_descents(
    notes: &mut Vec<FrameRange>,
    f0: &[Option<Cents>],
    loudness_db: &[f32],
    hop: usize,
    sample_rate: u32,
) {
    let mut index = 0;
    while index + 1 < notes.len() {
        let (a, b) = (notes[index], notes[index + 1]);
        let touching = a.last + 1 == b.first;
        let merge = touching && is_at_most_ms(a, hop, sample_rate, 250) && {
            let median_b = median(&note_f0s(f0, b));
            frame_f0(f0, a.first) >= median_b + 50.0
                && frame_f0(f0, a.first) - frame_f0(f0, a.last) >= MIN_SLIDE_CENTS
                && note_f0s(f0, a).iter().all(|value| *value > median_b - 20.0)
                && boundary_rise_db(loudness_db, b.first) < MERGE_MAX_RISE_DB
        };
        if merge {
            notes[index + 1].first = a.first;
            notes.remove(index);
        } else {
            index += 1;
        }
    }
}

/// フォールの結合: 音符 A の直後に隙間なく音符 B が続き、B の後が有声でない (または音源の終わり) で、B が
/// 300 ms 以下で、B の最後の F0 が A の F0 の中央値より 50 セント以上低く (しゃくりの結合と対称。 HMM の
/// 音高の状態は 50 セントで分かれるため)、B 自身が最初から最後までに
/// 30 セント以上下がり、B のすべての F0 が A の F0 の
/// 中央値 + 20 セント未満で、境界の音量の上昇が `MERGE_MAX_RISE_DB` 未満なら、B を A に含める。
fn merge_falls(
    notes: &mut Vec<FrameRange>,
    f0: &[Option<Cents>],
    loudness_db: &[f32],
    hop: usize,
    sample_rate: u32,
) {
    let mut index = 0;
    while index + 1 < notes.len() {
        let (a, b) = (notes[index], notes[index + 1]);
        let touching = a.last + 1 == b.first;
        let ends_voicing = f0.get(b.last + 1).is_none_or(|frame| frame.is_none());
        let merge = touching && ends_voicing && is_at_most_ms(b, hop, sample_rate, 300) && {
            let median_a = median(&note_f0s(f0, a));
            frame_f0(f0, b.last) <= median_a - 50.0
                && frame_f0(f0, b.first) - frame_f0(f0, b.last) >= MIN_SLIDE_CENTS
                && note_f0s(f0, b).iter().all(|value| *value < median_a + 20.0)
                && boundary_rise_db(loudness_db, b.first) < MERGE_MAX_RISE_DB
        };
        if merge {
            notes[index].last = b.last;
            notes.remove(index + 1);
        } else {
            index += 1;
        }
    }
}

/// 短い音符: 長さが `min_frames` 未満の音符は、隙間なく前に音符があれば前に、なければ隙間なく後ろの音符に
/// 含める。 どちらもなければ捨てる。
fn merge_short_notes(notes: &mut Vec<FrameRange>, min_frames: usize) {
    let mut index = 0;
    while index < notes.len() {
        let note = notes[index];
        if note.len() >= min_frames {
            index += 1;
        } else if index > 0 && notes[index - 1].last + 1 == note.first {
            notes[index - 1].last = note.last;
            notes.remove(index);
        } else if index + 1 < notes.len() && note.last + 1 == notes[index + 1].first {
            notes[index + 1].first = note.first;
            notes.remove(index);
        } else {
            notes.remove(index);
        }
    }
}

/// 境界の規則 (しゃくりの結合、上から下がって入る音符の結合、フォールの結合、短い音符) を、この順に適用する。
///
/// `f0` は音符のフレームがすべて有声であること。 `loudness_db` は `f0` と同じ長さ。
pub(crate) fn merge_boundaries(
    mut notes: Vec<FrameRange>,
    f0: &[Option<Cents>],
    loudness_db: &[f32],
    hop: usize,
    sample_rate: u32,
) -> Vec<FrameRange> {
    merge_scoops(&mut notes, f0, loudness_db, hop, sample_rate);
    merge_descents(&mut notes, f0, loudness_db, hop, sample_rate);
    merge_falls(&mut notes, f0, loudness_db, hop, sample_rate);
    merge_short_notes(&mut notes, min_note_frames(hop, sample_rate));
    notes
}

/// F0 と発音位置の候補から音符のフレームの範囲を求める。 音符は有声のフレームだけからなる。
///
/// `tuning_offset` (セント) は HMM の音高の状態をずらす量で、観測の費用で状態の音高と F0 を比べるところだけに
/// 使う。 境界の規則は、ずらさない `f0` を使う。
pub(crate) fn segment_notes(
    f0: &[Option<Cents>],
    loudness_db: &[f32],
    onset: &[f64],
    hop: usize,
    sample_rate: u32,
    tuning_offset: f64,
    stop: &mut dyn FnMut(f64) -> bool,
) -> Option<Vec<FrameRange>> {
    let states = viterbi_states(f0, onset, tuning_offset, stop)?;
    let notes = notes_from_states(&states);
    Some(merge_boundaries(notes, f0, loudness_db, hop, sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `value` セントの有声のフレームが `len` 個。
    fn run(value: f64, len: usize) -> Vec<Option<Cents>> {
        vec![Some(Cents(value)); len]
    }

    /// `from` から `to` へ直線で変わる有声のフレームが `len` 個 (最初が `from`、最後が `to`)。
    fn ramp(from: f64, to: f64, len: usize) -> Vec<Option<Cents>> {
        (0..len)
            .map(|i| Some(Cents(from + (to - from) * i as f64 / (len - 1) as f64)))
            .collect()
    }

    fn gap(len: usize) -> Vec<Option<Cents>> {
        vec![None; len]
    }

    fn states_of(f0: &[Option<Cents>], onset: &[f64]) -> Vec<u8> {
        let result = viterbi_states(f0, onset, 0.0, &mut |_| false);
        assert!(result.is_some(), "キャンセルしない");
        result.expect("キャンセルしない")
    }

    fn notes_of(f0: &[Option<Cents>], onset: &[f64]) -> Vec<(usize, usize)> {
        notes_from_states(&states_of(f0, onset))
            .iter()
            .map(|note| (note.first, note.last))
            .collect()
    }

    /// 小さい整数 (同じ値が出やすい) か無限大の費用を作る、決まった種の乱数。
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }

        fn cost(&mut self) -> f64 {
            match self.next() % 10 {
                0 => f64::INFINITY,
                value => value as f64 / 2.0,
            }
        }
    }

    // ----- ビタビ -----

    #[test]
    fn a_tuning_offset_shifts_every_pitch_state() {
        // 6950 セントは、ずれ +50 なら p = 36 の状態 (3300 + 50 + 3600) に、ずれ -50 なら p = 37 の状態
        // (3300 - 50 + 3700) に、ちょうど重なる。
        let f0 = run(6950.0, 30);
        for (offset, pitch) in [(50.0, 36), (-50.0, 37)] {
            let result = viterbi_states(&f0, &vec![0.0; 30], offset, &mut |_| false);
            assert!(result.is_some(), "キャンセルしない");
            let states = result.expect("キャンセルしない");
            assert_eq!(usize::from(states[0]), begin_state(pitch), "ずれ {offset}");
            assert!(
                states[1..]
                    .iter()
                    .all(|s| usize::from(*s) == continue_state(pitch)),
                "ずれ {offset}: {states:?}"
            );
        }
    }

    #[test]
    fn unvoiced_frames_are_outside_and_a_steady_voice_is_one_note() {
        // 無声 5、6900 セントの有声 30、無声 5。 6900 セントは p = 36。
        let mut f0 = gap(5);
        f0.extend(run(6900.0, 30));
        f0.extend(gap(5));
        let states = states_of(&f0, &vec![0.0; 40]);
        assert!(states[..5].iter().all(|s| usize::from(*s) == OUTSIDE));
        assert!(states[35..].iter().all(|s| usize::from(*s) == OUTSIDE));
        assert_eq!(usize::from(states[5]), begin_state(36));
        assert!(
            states[6..35]
                .iter()
                .all(|s| usize::from(*s) == continue_state(36)),
            "{states:?}"
        );
        assert_eq!(notes_from_states(&states).len(), 1);
    }

    #[test]
    fn a_single_voiced_frame_between_unvoiced_frames_is_not_a_note() {
        let mut f0 = gap(5);
        f0.extend(run(6900.0, 1));
        f0.extend(gap(5));
        assert_eq!(notes_of(&f0, &[0.0; 11]), vec![]);
    }

    #[test]
    fn a_voiced_sequence_from_the_first_to_the_last_frame_is_one_note() {
        assert_eq!(notes_of(&run(6900.0, 30), &vec![0.0; 30]), vec![(0, 29)]);
    }

    #[test]
    fn an_onset_candidate_splits_a_same_pitch_note_and_no_candidate_does_not() {
        let f0 = run(6900.0, 40);
        let mut onset = vec![0.0; 40];
        assert_eq!(notes_of(&f0, &onset), vec![(0, 39)]);
        onset[20] = 0.01;
        assert_eq!(notes_of(&f0, &onset), vec![(0, 39)], "弱い候補では分けない");
        onset[20] = 1.0;
        assert_eq!(notes_of(&f0, &onset), vec![(0, 19), (20, 39)]);
    }

    #[test]
    fn a_pitch_change_without_a_gap_keeps_every_voiced_frame() {
        let mut f0 = run(6900.0, 25);
        f0.extend(run(7200.0, 25));
        assert_eq!(notes_of(&f0, &vec![0.0; 50]), vec![(0, 24), (25, 49)]);
    }

    #[test]
    fn a_one_frame_pitch_glitch_does_not_split_a_note() {
        let mut f0 = run(6900.0, 50);
        f0[25] = Some(Cents(9000.0));
        assert_eq!(notes_of(&f0, &vec![0.0; 50]), vec![(0, 49)]);
    }

    #[test]
    fn stop_is_asked_before_every_4096_frames_with_the_fraction_done() {
        let f0 = run(6900.0, 10000);
        let onset = vec![0.0; 10000];
        let mut asked = Vec::new();
        let result = viterbi_states(&f0, &onset, 0.0, &mut |done| {
            asked.push(done);
            false
        });
        assert!(result.is_some());
        assert_eq!(asked, vec![0.0, 4096.0 / 10000.0, 8192.0 / 10000.0]);
        let mut calls = 0;
        let result = viterbi_states(&f0, &onset, 0.0, &mut |_| {
            calls += 1;
            true
        });
        assert_eq!(result, None);
        assert_eq!(calls, 1);
    }

    #[test]
    fn two_smallest_breaks_ties_by_the_smaller_index() {
        let smallest = two_smallest(&[3.0, 1.0, 2.0, 1.0, 2.0]);
        assert_eq!(smallest.first, (1.0, 1));
        assert_eq!(smallest.second, (1.0, 3));
        assert_eq!(smallest.best_other_than(1), (1.0, 3));
        assert_eq!(smallest.best_other_than(3), (1.0, 1));
        assert_eq!(smallest.best_other_than(0), (1.0, 1));
    }

    #[test]
    fn best_into_begin_matches_brute_force_over_all_predecessors() {
        let mut random = Random(7);
        for round in 0..100 {
            let previous_outside = random.cost();
            let previous_continue: Vec<f64> = (0..PITCH_COUNT).map(|_| random.cost()).collect();
            let smallest = two_smallest(&previous_continue);
            for pitch in 0..PITCH_COUNT {
                // 総当たり: 状態の番号の小さい順に見て、真に小さいときだけ置き換える。
                let mut best = (f64::INFINITY, usize::MAX);
                for state in 0..STATE_COUNT {
                    let cost = if state == OUTSIDE {
                        previous_outside
                    } else if state >= continue_state(0) {
                        let from = state - continue_state(0);
                        previous_continue[from]
                            + if from == pitch {
                                SAME_PITCH_NEW_NOTE_COST
                            } else {
                                PITCH_CHANGE_COST
                            }
                    } else {
                        f64::INFINITY
                    };
                    if cost < best.0 {
                        best = (cost, state);
                    }
                }
                let got = best_into_begin(previous_outside, &previous_continue, &smallest, pitch);
                if best.0.is_infinite() {
                    // どこからも入れない: 費用だけが無限大であればよい。
                    assert!(got.0.is_infinite(), "round {round} pitch {pitch}: {got:?}");
                } else {
                    assert_eq!(got, best, "round {round} pitch {pitch}");
                }
            }
        }
    }

    #[test]
    fn notes_from_states_runs_from_begin_to_the_next_begin_or_outside() {
        let b = |p| begin_state(p) as u8;
        let n = |p| continue_state(p) as u8;
        let o = OUTSIDE as u8;
        let states = [o, b(3), n(3), n(3), b(5), n(5), o, o, b(9), n(9)];
        let notes = notes_from_states(&states);
        assert_eq!(
            notes,
            vec![
                FrameRange { first: 1, last: 3 },
                FrameRange { first: 4, last: 5 },
                FrameRange { first: 8, last: 9 },
            ]
        );
    }

    // ----- 境界の規則 -----

    const HOP: usize = 240;
    const RATE: u32 = 48000;

    fn merged(
        notes: &[(usize, usize)],
        f0: &[Option<Cents>],
        loudness: &[f32],
    ) -> Vec<(usize, usize)> {
        let notes = notes
            .iter()
            .map(|(first, last)| FrameRange {
                first: *first,
                last: *last,
            })
            .collect();
        merge_boundaries(notes, f0, loudness, HOP, RATE)
            .iter()
            .map(|note| (note.first, note.last))
            .collect()
    }

    fn flat_loudness(len: usize) -> Vec<f32> {
        vec![-20.0; len]
    }

    /// A (20 フレーム、最初が `first`、残りが 6990) と B (60 フレーム、7000)。
    fn scoop(first: f64, a_len: usize) -> Vec<Option<Cents>> {
        let mut f0 = run(6990.0, a_len);
        f0[0] = Some(Cents(first));
        f0.extend(run(7000.0, 60));
        f0
    }

    #[test]
    fn min_note_frames_is_30_ms_rounded_up() {
        assert_eq!(min_note_frames(240, 48000), 6);
        // 44100 Hz、ホップ 220: 0.030 × 44100 / 220 = 6.01 → 7。
        assert_eq!(min_note_frames(220, 44100), 7);
    }

    #[test]
    fn scoop_note_is_merged_into_the_next_note() {
        // A = 0..=19、B = 20..=79。 A の最初が B の中央値 7000 - 50 = 6950 ちょうど。
        let f0 = scoop(6950.0, 20);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 79)]
        );
        // 6950.5 は 50 セント低い値の外。
        let f0 = scoop(6950.5, 20);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 19), (20, 79)]
        );
    }

    #[test]
    fn scoop_merge_needs_every_f0_below_the_median_plus_20() {
        let mut f0 = scoop(6900.0, 20);
        f0[10] = Some(Cents(7019.5));
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 79)]
        );
        f0[10] = Some(Cents(7020.0));
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 19), (20, 79)]
        );
    }

    #[test]
    fn scoop_merge_needs_a_note_of_at_most_250_ms() {
        // 50 フレーム = 250 ms は結合し、51 フレームは結合しない。
        let f0 = scoop(6900.0, 50);
        assert_eq!(
            merged(&[(0, 49), (50, 109)], &f0, &flat_loudness(110)),
            vec![(0, 109)]
        );
        let f0 = scoop(6900.0, 51);
        assert_eq!(
            merged(&[(0, 50), (51, 110)], &f0, &flat_loudness(111)),
            vec![(0, 50), (51, 110)]
        );
    }

    #[test]
    fn scoop_merge_needs_a_loudness_rise_below_6_db_at_the_boundary() {
        let f0 = scoop(6900.0, 20);
        // 境界はフレーム 20。 上昇は フレーム 22 の音量 - フレーム 18 の音量。
        let mut loudness = flat_loudness(80);
        loudness[22..].fill(-14.1);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &loudness),
            vec![(0, 79)],
            "5.9 dB の上昇は結合する"
        );
        loudness[22..].fill(-14.0);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &loudness),
            vec![(0, 19), (20, 79)],
            "6.0 dB の上昇は結合しない"
        );
    }

    #[test]
    fn scoop_merge_needs_the_notes_to_touch() {
        let f0 = scoop(6900.0, 20);
        // B の前に 1 フレームの隙間があるものとして範囲だけを渡す。
        assert_eq!(
            merged(&[(0, 19), (21, 79)], &f0, &flat_loudness(80)),
            vec![(0, 19), (21, 79)]
        );
    }

    /// A (60 フレーム、7000) と B (`b_len` フレーム。 最後が `last`、残りが 7000)、その後ろに無声が 5 フレーム。
    fn fall(last: f64, b_len: usize) -> Vec<Option<Cents>> {
        let mut f0 = run(7000.0, 60);
        let mut tail = run(7000.0, b_len);
        tail[b_len - 1] = Some(Cents(last));
        f0.extend(tail);
        f0.extend(gap(5));
        f0
    }

    #[test]
    fn fall_note_is_merged_into_the_previous_note() {
        // A の中央値 7000 - 50 = 6950 ちょうどは結合し (50〜99 セントの尾も結合する)、6950.5 は結合しない。
        for last in [6950.0, 6900.0] {
            let f0 = fall(last, 20);
            assert_eq!(
                merged(&[(0, 59), (60, 79)], &f0, &flat_loudness(85)),
                vec![(0, 79)],
                "B の最後 {last}"
            );
        }
        let f0 = fall(6950.5, 20);
        assert_eq!(
            merged(&[(0, 59), (60, 79)], &f0, &flat_loudness(85)),
            vec![(0, 59), (60, 79)]
        );
    }

    #[test]
    fn fall_merge_needs_every_f0_below_the_median_plus_20_and_at_most_300_ms() {
        let mut f0 = fall(6900.0, 20);
        f0[70] = Some(Cents(7020.0));
        assert_eq!(
            merged(&[(0, 59), (60, 79)], &f0, &flat_loudness(85)),
            vec![(0, 59), (60, 79)]
        );
        // 60 フレーム = 300 ms は結合し、61 フレームは結合しない。
        let f0 = fall(6900.0, 60);
        assert_eq!(
            merged(&[(0, 59), (60, 119)], &f0, &flat_loudness(125)),
            vec![(0, 119)]
        );
        let f0 = fall(6900.0, 61);
        assert_eq!(
            merged(&[(0, 59), (60, 120)], &f0, &flat_loudness(126)),
            vec![(0, 59), (60, 120)]
        );
    }

    #[test]
    fn fall_merge_needs_no_voiced_frame_after_it_and_accepts_the_end_of_the_source() {
        // B の直後に 7000 セントの音符 C が続くなら、B は結合しない (C を 6900 にすると、B は C に下がって入る音符として
        // 結合される。 ここはフォールの結合だけを確かめるので、下がって入る結合の対象にならない 7000 にする)。
        let mut f0 = fall(6900.0, 20);
        f0.truncate(80);
        f0.extend(run(7000.0, 30));
        assert_eq!(
            merged(&[(0, 59), (60, 79), (80, 109)], &f0, &flat_loudness(110)),
            vec![(0, 59), (60, 79), (80, 109)]
        );
        // 音源の終わりで終わる B は結合する。
        let mut f0 = fall(6900.0, 20);
        f0.truncate(80);
        assert_eq!(
            merged(&[(0, 59), (60, 79)], &f0, &flat_loudness(80)),
            vec![(0, 79)]
        );
    }

    #[test]
    fn fall_merge_needs_a_loudness_rise_below_6_db_at_the_boundary() {
        let f0 = fall(6900.0, 20);
        // 境界はフレーム 60。 上昇は フレーム 62 の音量 - フレーム 58 の音量。
        let mut loudness = flat_loudness(85);
        loudness[62..].fill(-14.1);
        assert_eq!(merged(&[(0, 59), (60, 79)], &f0, &loudness), vec![(0, 79)]);
        loudness[62..].fill(-14.0);
        assert_eq!(
            merged(&[(0, 59), (60, 79)], &f0, &loudness),
            vec![(0, 59), (60, 79)]
        );
    }

    #[test]
    fn a_flat_short_note_before_a_higher_note_is_not_a_scoop() {
        // 6900 の平らな 200 ms (40 フレーム) の直後に 7200 の 500 ms (100 フレーム): 2 つの音符のまま。
        let mut f0 = run(6900.0, 40);
        f0.extend(run(7200.0, 100));
        assert_eq!(
            merged(&[(0, 39), (40, 139)], &f0, &flat_loudness(140)),
            vec![(0, 39), (40, 139)]
        );
        // 6900 から 7180 へ上がる 200 ms の後に 7200 の 500 ms: 1 つの音符に含める。
        let mut f0 = ramp(6900.0, 7180.0, 40);
        f0.extend(run(7200.0, 100));
        assert_eq!(
            merged(&[(0, 39), (40, 139)], &f0, &flat_loudness(140)),
            vec![(0, 139)]
        );
    }

    #[test]
    fn scoop_merge_needs_the_note_itself_to_rise_by_30_cents() {
        // A の最後 − 最初が 30 セントなら結合し、29.5 セントなら結合しない (A の中は 6900 から 6930 / 6929.5)。
        for (last, want) in [(6930.0, vec![(0, 79)]), (6929.5, vec![(0, 19), (20, 79)])] {
            let mut f0 = run(6900.0, 20);
            f0[19] = Some(Cents(last));
            f0.extend(run(7000.0, 60));
            assert_eq!(
                merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
                want,
                "A の最後 {last}"
            );
        }
    }

    #[test]
    fn a_flat_short_note_after_a_higher_note_is_not_a_fall() {
        // 7200 の 500 ms の直後に 7000 の平らな 200 ms、その後は有声でない: 2 つの音符のまま。
        let mut f0 = run(7200.0, 100);
        f0.extend(run(7000.0, 40));
        f0.extend(gap(5));
        assert_eq!(
            merged(&[(0, 99), (100, 139)], &f0, &flat_loudness(145)),
            vec![(0, 99), (100, 139)]
        );
        // 7180 から 7000 へ下がる 200 ms の後に有声でない: 1 つの音符に含める。
        let mut f0 = run(7200.0, 100);
        f0.extend(ramp(7180.0, 7000.0, 40));
        f0.extend(gap(5));
        assert_eq!(
            merged(&[(0, 99), (100, 139)], &f0, &flat_loudness(145)),
            vec![(0, 139)]
        );
    }

    #[test]
    fn fall_merge_needs_the_note_itself_to_fall_by_30_cents() {
        // B の最初 − 最後が 30 セントなら結合し、29.5 セントなら結合しない (A の中央値 7000、B の最後は 6900)。
        for (first, want) in [(6930.0, vec![(0, 79)]), (6929.5, vec![(0, 59), (60, 79)])] {
            let mut f0 = run(7000.0, 60);
            let mut tail = run(6900.0, 20);
            tail[0] = Some(Cents(first));
            f0.extend(tail);
            f0.extend(gap(5));
            assert_eq!(
                merged(&[(0, 59), (60, 79)], &f0, &flat_loudness(85)),
                want,
                "B の最初 {first}"
            );
        }
    }

    /// A (`a_len` フレーム。 最初が `first`、最後が `last`、その間が 7010) と B (60 フレーム、7000)。
    /// A は 2 フレーム以上。
    fn descent(first: f64, last: f64, a_len: usize) -> Vec<Option<Cents>> {
        let mut f0 = run(7010.0, a_len);
        f0[0] = Some(Cents(first));
        f0[a_len - 1] = Some(Cents(last));
        f0.extend(run(7000.0, 60));
        f0
    }

    #[test]
    fn descent_note_is_merged_into_the_next_note() {
        // A = 0..=19、B = 20..=79。 A の最初が B の中央値 7000 + 50 = 7050 ちょうどは結合し、7049.5 は結合しない。
        let f0 = descent(7050.0, 7010.0, 20);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 79)]
        );
        let f0 = descent(7049.5, 7010.0, 20);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 19), (20, 79)]
        );
    }

    #[test]
    fn descent_merge_needs_every_f0_above_the_median_minus_20() {
        // B の中央値 7000 - 20 = 6980 ちょうどは結合せず、6980.5 は結合する。
        let mut f0 = descent(7100.0, 7010.0, 20);
        f0[10] = Some(Cents(6980.5));
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 79)]
        );
        f0[10] = Some(Cents(6980.0));
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
            vec![(0, 19), (20, 79)]
        );
    }

    #[test]
    fn descent_merge_needs_a_note_of_at_most_250_ms() {
        // 50 フレーム = 250 ms は結合し、51 フレームは結合しない。
        let f0 = descent(7100.0, 7010.0, 50);
        assert_eq!(
            merged(&[(0, 49), (50, 109)], &f0, &flat_loudness(110)),
            vec![(0, 109)]
        );
        let f0 = descent(7100.0, 7010.0, 51);
        assert_eq!(
            merged(&[(0, 50), (51, 110)], &f0, &flat_loudness(111)),
            vec![(0, 50), (51, 110)]
        );
    }

    #[test]
    fn descent_merge_needs_the_note_itself_to_fall_by_30_cents() {
        // A の最初 − 最後が 30 セントなら結合し、29.5 セントなら結合しない (A の最初は 7100)。
        for (last, want) in [(7070.0, vec![(0, 79)]), (7070.5, vec![(0, 19), (20, 79)])] {
            let f0 = descent(7100.0, last, 20);
            assert_eq!(
                merged(&[(0, 19), (20, 79)], &f0, &flat_loudness(80)),
                want,
                "A の最後 {last}"
            );
        }
    }

    #[test]
    fn a_flat_short_note_before_a_lower_note_is_not_a_descent() {
        // 7300 の平らな 200 ms (40 フレーム) の直後に 7000 の 500 ms (100 フレーム): 2 つの音符のまま。
        let mut f0 = run(7300.0, 40);
        f0.extend(run(7000.0, 100));
        assert_eq!(
            merged(&[(0, 39), (40, 139)], &f0, &flat_loudness(140)),
            vec![(0, 39), (40, 139)]
        );
        // 7300 から 7020 へ下がる 200 ms の後に 7000 の 500 ms: 1 つの音符に含める。
        let mut f0 = ramp(7300.0, 7020.0, 40);
        f0.extend(run(7000.0, 100));
        assert_eq!(
            merged(&[(0, 39), (40, 139)], &f0, &flat_loudness(140)),
            vec![(0, 139)]
        );
    }

    #[test]
    fn descent_merge_needs_a_loudness_rise_below_6_db_at_the_boundary() {
        let f0 = descent(7100.0, 7010.0, 20);
        // 境界はフレーム 20。 上昇は フレーム 22 の音量 - フレーム 18 の音量。
        let mut loudness = flat_loudness(80);
        loudness[22..].fill(-14.1);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &loudness),
            vec![(0, 79)],
            "5.9 dB の上昇は結合する"
        );
        loudness[22..].fill(-14.0);
        assert_eq!(
            merged(&[(0, 19), (20, 79)], &f0, &loudness),
            vec![(0, 19), (20, 79)],
            "6.0 dB の上昇は結合しない"
        );
    }

    #[test]
    fn descent_merge_needs_the_notes_to_touch() {
        let f0 = descent(7100.0, 7010.0, 20);
        // B の前に 1 フレームの隙間があるものとして範囲だけを渡す。
        assert_eq!(
            merged(&[(0, 19), (21, 79)], &f0, &flat_loudness(80)),
            vec![(0, 19), (21, 79)]
        );
    }

    #[test]
    fn a_note_shorter_than_30_ms_joins_the_previous_note_when_touching() {
        // 5 フレームは短く、前の音符に含める。 6 フレームは含めない。
        let mut f0 = run(7000.0, 20);
        f0.extend(run(7000.0, 5));
        assert_eq!(
            merged(&[(0, 19), (20, 24)], &f0, &flat_loudness(25)),
            vec![(0, 24)]
        );
        let mut f0 = run(7000.0, 20);
        f0.extend(run(7000.0, 6));
        assert_eq!(
            merged(&[(0, 19), (20, 25)], &f0, &flat_loudness(26)),
            vec![(0, 19), (20, 25)]
        );
    }

    #[test]
    fn a_short_note_without_a_previous_touching_note_joins_the_next_one() {
        // 短い音符 (5 フレーム) の前に隙間があり、後ろに接する音符がある。
        let mut f0 = gap(3);
        f0.extend(run(7000.0, 5));
        f0.extend(run(7000.0, 20));
        assert_eq!(
            merged(&[(3, 7), (8, 27)], &f0, &flat_loudness(28)),
            vec![(3, 27)]
        );
        // 前にも後ろにも接していなければ捨てる。
        let mut f0 = run(7000.0, 20);
        f0.extend(gap(3));
        f0.extend(run(7000.0, 5));
        f0.extend(gap(3));
        f0.extend(run(7000.0, 20));
        assert_eq!(
            merged(&[(0, 19), (23, 27), (31, 50)], &f0, &flat_loudness(51)),
            vec![(0, 19), (31, 50)]
        );
    }

    #[test]
    fn a_short_note_between_two_touching_notes_joins_the_previous_one() {
        let mut f0 = run(7000.0, 20);
        f0.extend(run(7000.0, 5));
        f0.extend(run(7000.0, 20));
        assert_eq!(
            merged(&[(0, 19), (20, 24), (25, 44)], &f0, &flat_loudness(45)),
            vec![(0, 24), (25, 44)]
        );
    }

    #[test]
    fn segment_notes_runs_the_viterbi_and_the_rules() {
        // 隙間なしで 6900 の 60 フレームの後に 7200 の 60 フレーム: 2 つの音符。
        let mut f0 = run(6900.0, 60);
        f0.extend(run(7200.0, 60));
        let result = segment_notes(
            &f0,
            &flat_loudness(120),
            &vec![0.0; 120],
            HOP,
            RATE,
            0.0,
            &mut |_| false,
        );
        assert_eq!(
            result,
            Some(vec![
                FrameRange { first: 0, last: 59 },
                FrameRange {
                    first: 60,
                    last: 119
                }
            ])
        );
        // 前の音符が 30 フレーム (150 ms) で 6900 から 7180 へ上がっていれば、しゃくりの規則で後ろの音符に含める。
        let mut f0 = ramp(6900.0, 7180.0, 30);
        f0.extend(run(7200.0, 60));
        let result = segment_notes(
            &f0,
            &flat_loudness(90),
            &vec![0.0; 90],
            HOP,
            RATE,
            0.0,
            &mut |_| false,
        );
        assert_eq!(result, Some(vec![FrameRange { first: 0, last: 89 }]));
    }
}
