//! 目標のピッチカーブ: 音符の編集値から、解析のフレームごとの音高の変化量を求める。

use std::ops::Range;

use vox_model::{AnalysisFrames, Cents, FrameClass, Note, Phrase, SourceFrame, SourceRange};

use crate::drawn;

/// 境界のつなぎの長さの上限 (ミリ秒)。
pub(crate) const RAMP_MS: u64 = 50;

/// 解析のフレームごとの音高の変化量 (セント)。 有声でないフレームと、音符の外のフレームは 0。
///
/// 音符の中の有声のフレームは、目標の音高と F0 の差とする。 目標は、中心音高の有効値、
/// ドリフトにドリフトの倍率の有効値を掛けた値、モジュレーションに揺れの倍率の有効値を掛けた値の和。
/// 同じ有声の区間の中で変化量が変わる境界の前後 50 ms 以内 (短い音符では音符の長さの半分以内) は、
/// 線形につなぐ。 接して並び、目標の式に使う値が同じ音符の列は 1 つの塊として扱い、
/// 塊の中の音符の境界ではつながない (つなぎの幅は塊の長さで決める)。
pub fn pitch_shift_curve(phrase: &Phrase, frames: &AnalysisFrames) -> Vec<f64> {
    pitch_shift_curve_in(phrase, frames, whole_range(frames))
}

/// `pitch_shift_curve` に、レンダリングの範囲 `range` を渡す版。
pub fn pitch_shift_curve_in(
    phrase: &Phrase,
    frames: &AnalysisFrames,
    range: SourceRange,
) -> Vec<f64> {
    pitch_shift_curve_window(phrase, frames, range, 0..frames.len())
}

/// 解析のフレーム `first..first + values.len()` の値。
#[derive(Debug, Clone, PartialEq)]
pub struct FrameWindow<T> {
    /// `values[0]` のフレーム番号。
    pub first: usize,
    /// `first` から並ぶフレームごとの値。
    pub values: Vec<T>,
}

/// `range` の中のフレーム (`range.start.div_ceil(hop)..range.end.div_ceil(hop)`) を、解析のフレームの中に収めた範囲。
fn range_window(frames: &AnalysisFrames, range: SourceRange) -> Range<usize> {
    let hop = u64::from(frames.hop());
    let len = frames.len();
    let start = frame_index(range.start.0.div_ceil(hop)).min(len);
    let end = frame_index(range.end.0.div_ceil(hop)).clamp(start, len);
    start..end
}

/// `target_pitch_curve_in` の、`range` のフレームだけの版。 値は `target_pitch_curve_in` の同じフレームと同じ。
pub fn target_pitch_curve_window(
    phrase: &Phrase,
    frames: &AnalysisFrames,
    range: SourceRange,
) -> FrameWindow<Option<Cents>> {
    let window = range_window(frames, range);
    let shifts = pitch_shift_curve_window(phrase, frames, range, window.clone());
    let values = shifts
        .into_iter()
        .zip(&frames.f0()[window.clone()])
        .map(|(shift, f0)| f0.map(|f0| Cents(f0.0 + shift)))
        .collect();
    FrameWindow {
        first: window.start,
        values,
    }
}

/// `pitch_shift_curve_in` の、フレーム `window` だけの版。 長さは、`window` を解析のフレームの中に収めた範囲の長さ。
pub(crate) fn pitch_shift_curve_window(
    phrase: &Phrase,
    frames: &AnalysisFrames,
    range: SourceRange,
    window: Range<usize>,
) -> Vec<f64> {
    let len = frames.len();
    let start = window.start.min(len);
    let window = start..window.end.clamp(start, len);
    let mut curve = outside_curve(phrase, frames, window.clone());
    drawn::apply(&mut curve, phrase, frames, range, window);
    curve
}

#[cfg(test)]
thread_local! {
    /// テストのとき、確保した作業用の配列の長さの最大。
    pub(crate) static MAX_WORK_LEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// テストのとき、作業用の配列の長さを `MAX_WORK_LEN` に記録する。
#[cfg(test)]
pub(crate) fn record_work_len(len: usize) {
    MAX_WORK_LEN.with(|max| max.set(max.get().max(len)));
}

/// 解析のフレーム全体を覆う範囲。
fn whole_range(frames: &AnalysisFrames) -> SourceRange {
    SourceRange {
        start: SourceFrame(0),
        end: SourceFrame(frames.len() as u64 * u64::from(frames.hop())),
    }
}

/// f047 の式による、描いた区間の外の変化量。 フレーム `window` の分だけを求める (長さは `window.len()`)。
fn outside_curve(phrase: &Phrase, frames: &AnalysisFrames, window: Range<usize>) -> Vec<f64> {
    let mut curve = vec![0.0; window.len()];
    #[cfg(test)]
    record_work_len(curve.len());
    let hop = u64::from(frames.hop());
    let ramp_max = (u64::from(frames.sample_rate()) * RAMP_MS / 1000) as f64;
    let blocks = blocks(phrase.notes());
    for (index, block) in blocks.iter().enumerate() {
        let note = block.note;
        let (start, end) = (block.start, block.end);
        let first = frame_index(start.div_ceil(hop));
        let last = frame_index(end.div_ceil(hop)).min(frames.len());
        let previous = index
            .checked_sub(1)
            .map(|previous| &blocks[previous])
            .filter(|previous| previous.end == start);
        let next = blocks.get(index + 1).filter(|next| next.start == end);
        // 音符と音符の外の有声のフレームの境界にだけ、音符の内側につなぎを置く
        let voiced_before = first > 0 && frames.class().get(first - 1) == Some(&FrameClass::Voiced);
        let voiced_after = frames.class().get(last) == Some(&FrameClass::Voiced);
        let half_length = block.span() / 2.0;
        let start_width = previous.map_or(ramp_max.min(half_length), |previous| {
            ramp_max.min(half_length).min(previous.span() / 2.0)
        });
        let end_width = next.map_or(ramp_max.min(half_length), |next| {
            ramp_max.min(half_length).min(next.span() / 2.0)
        });
        let (start_time, end_time) = (start as f64, end as f64);
        for frame in first.max(window.start)..last.min(window.end) {
            if frames.class()[frame] != FrameClass::Voiced {
                continue;
            }
            let slot = &mut curve[frame - window.start];
            let time = (frame as u64 * hop) as f64;
            let own = shift(note, frames, frame);
            *slot = if start_width > 0.0 && time <= start_time + start_width {
                match previous {
                    Some(previous) => lerp(
                        shift(previous.note, frames, frame),
                        own,
                        (time - start_time + start_width) / (2.0 * start_width),
                    ),
                    None if voiced_before => own * ((time - start_time) / start_width),
                    None => own,
                }
            } else if end_width > 0.0 && time >= end_time - end_width {
                match next {
                    Some(next) => lerp(
                        own,
                        shift(next.note, frames, frame),
                        (time - end_time + end_width) / (2.0 * end_width),
                    ),
                    None if voiced_after => own * ((end_time - time) / end_width),
                    None => own,
                }
            } else {
                own
            };
        }
    }
    curve
}

/// 接して並び、目標の式に使う値が同じ音符の列 (塊)。
struct Block<'a> {
    /// 塊の始まり (音源のフレーム)。
    start: u64,
    /// 塊の終わり (音源のフレーム)。
    end: u64,
    /// 塊の目標の式に使う音符。 塊の中の音符はどれも同じ値を返すので、先頭の音符とする。
    note: &'a Note,
}

impl Block<'_> {
    fn span(&self) -> f64 {
        (self.end - self.start) as f64
    }
}

/// `notes` を塊に分ける。 前の `src.end` が次の `src.start` に等しく、`same_target_values` が
/// 真の音符は、同じ塊に入れる。
fn blocks(notes: &[Note]) -> Vec<Block<'_>> {
    let mut blocks: Vec<Block<'_>> = Vec::new();
    let mut previous: Option<&Note> = None;
    for note in notes {
        match (blocks.last_mut(), previous) {
            (Some(block), Some(previous))
                if previous.src.end == note.src.start && same_target_values(previous, note) =>
            {
                block.end = note.src.end.0;
            }
            _ => blocks.push(Block {
                start: note.src.start.0,
                end: note.src.end.0,
                note,
            }),
        }
        previous = Some(note);
    }
    blocks
}

/// 目標の式に使う 4 つの値 (中心音高の解析値と有効値、揺れの倍率とドリフトの倍率の有効値) がすべて等しいか。
fn same_target_values(left: &Note, right: &Note) -> bool {
    left.center.base == right.center.base
        && left.effective_center() == right.effective_center()
        && left.modulation_scale.effective() == right.modulation_scale.effective()
        && left.drift_scale.effective() == right.drift_scale.effective()
}

/// 解析のフレームごとの目標の音高。 有声のフレームは `f0 + 変化量`、ほかは `None`。
pub fn target_pitch_curve(phrase: &Phrase, frames: &AnalysisFrames) -> Vec<Option<Cents>> {
    target_pitch_curve_in(phrase, frames, whole_range(frames))
}

/// `target_pitch_curve` に、レンダリングの範囲 `range` を渡す版。
pub fn target_pitch_curve_in(
    phrase: &Phrase,
    frames: &AnalysisFrames,
    range: SourceRange,
) -> Vec<Option<Cents>> {
    pitch_shift_curve_in(phrase, frames, range)
        .into_iter()
        .zip(frames.f0())
        .map(|(shift, f0)| f0.map(|f0| Cents(f0.0 + shift)))
        .collect()
}

/// `note` の式による、フレーム `frame` の変化量 (目標 − F0)。 目標は
/// `Note::effective_center() + drift × drift_scale + (f0 − center.base − drift) × modulation_scale`。
/// 倍率 1・中心音高が解析値のままなら、丸め誤差なしに 0 になる形で計算する。
fn shift(note: &Note, frames: &AnalysisFrames, frame: usize) -> f64 {
    let f0 = frames.f0()[frame].map_or(0.0, |cents| cents.0);
    let drift = frames.drift()[frame].map_or(0.0, |cents| cents.0);
    let modulation = f0 - note.center.base.0 - drift;
    (note.effective_center().0 - note.center.base.0)
        + drift * (note.drift_scale.effective() - 1.0)
        + modulation * (note.modulation_scale.effective() - 1.0)
}

pub(crate) fn lerp(from: f64, to: f64, amount: f64) -> f64 {
    from + (to - from) * amount
}

fn frame_index(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ops::Range;

    use vox_model::{
        CurveOverride, CurveSpan, FrameClass, FrameCount, Layered, Note, NoteId, OutputSpan,
        SourceFrame, SourceRange, TimingLayers, TrackFrame,
    };

    use super::*;
    use crate::reference_curve::reference_pitch_shift_curve_in;

    const RATE: u32 = 48_000;
    const HOP: u32 = 240;
    const TOLERANCE: f64 = 1e-9;

    fn layered(base: f64) -> Layered<f64> {
        Layered {
            base,
            auto: None,
            manual: None,
        }
    }

    fn note(start: u64, end: u64) -> Note {
        Note {
            id: NoteId(1),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Layered {
                base: Cents(6000.0),
                auto: None,
                manual: None,
            },
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 1.0,
            tags: BTreeSet::new(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(end - start),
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

    fn with_center(mut note: Note, manual: f64) -> Note {
        note.center.manual = Some(Cents(manual));
        note
    }

    fn phrase(notes: Vec<Note>) -> Phrase {
        Phrase::new(notes).unwrap()
    }

    /// 長さ `len` のフレーム。 `voiced` の範囲 (フレーム番号) が有声で F0 は 6000 セント、
    /// `drift_range` の範囲 (フレーム番号) のドリフトは 0。
    fn frames(len: usize, voiced: Range<usize>, drift_range: Range<usize>) -> AnalysisFrames {
        frames_with(len, voiced, drift_range, |_| (6000.0, 0.0))
    }

    /// `f0_and_drift(i)` が (F0, ドリフト) を返す。
    fn frames_with(
        len: usize,
        voiced: Range<usize>,
        drift_range: Range<usize>,
        f0_and_drift: impl Fn(usize) -> (f64, f64),
    ) -> AnalysisFrames {
        frames_with_unvoiced(len, voiced, 0..0, drift_range, f0_and_drift)
    }

    /// `frames_with` に、`voiced` の中の `unvoiced` の範囲を `Unvoiced` (F0 なし) にする指定を足したもの。
    fn frames_with_unvoiced(
        len: usize,
        voiced: Range<usize>,
        unvoiced: Range<usize>,
        drift_range: Range<usize>,
        f0_and_drift: impl Fn(usize) -> (f64, f64),
    ) -> AnalysisFrames {
        let is_voiced = |i: usize| voiced.contains(&i) && !unvoiced.contains(&i);
        let class: Vec<FrameClass> = (0..len)
            .map(|i| {
                if is_voiced(i) {
                    FrameClass::Voiced
                } else if unvoiced.contains(&i) {
                    FrameClass::Unvoiced
                } else {
                    FrameClass::Silence
                }
            })
            .collect();
        let f0 = (0..len)
            .map(|i| is_voiced(i).then(|| Cents(f0_and_drift(i).0)))
            .collect();
        let drift = (0..len)
            .map(|i| drift_range.contains(&i).then(|| Cents(f0_and_drift(i).1)))
            .collect();
        AnalysisFrames::new(
            RATE,
            HOP,
            1,
            f0,
            drift,
            vec![1.0; len],
            vec![-20.0; len],
            class,
        )
        .unwrap()
    }

    fn assert_close(actual: f64, expected: f64, index: usize) {
        assert!(
            (actual - expected).abs() < TOLERANCE,
            "frame {index}: {actual} != {expected}"
        );
    }

    /// 目標の音高 (セント)。 `None` なら NaN (比較でアサーションが落ちる)。
    fn cents_or_nan(target: &[Option<Cents>], index: usize) -> f64 {
        target[index].map_or(f64::NAN, |cents| cents.0)
    }

    fn assert_curve(curve: &[f64], expected: &[(usize, f64)]) {
        for &(index, value) in expected {
            assert_close(curve[index], value, index);
        }
    }

    #[test]
    fn single_note_shift_ramps_in_at_start_and_out_at_end() {
        // 音符は 2400..9600 (フレーム 10..40)、有声はフレーム 5..45。 W = 50 ms = 2400 = 10 フレーム
        let phrase = phrase(vec![with_center(note(2400, 9600), 6200.0)]);
        let frames = frames(50, 5..45, 10..40);
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_eq!(curve.len(), 50);
        assert_curve(
            &curve,
            &[
                // 無声
                (0, 0.0),
                (4, 0.0),
                // 音符の外の有声
                (5, 0.0),
                (9, 0.0),
                // 始まりのつなぎ
                (10, 0.0),
                (11, 20.0),
                (15, 100.0),
                (19, 180.0),
                // つなぎの終わりと、その先
                (20, 200.0),
                (21, 200.0),
                (29, 200.0),
                (30, 200.0),
                // 終わりのつなぎ
                (31, 180.0),
                (35, 100.0),
                (39, 20.0),
                // 音符の外の有声と、無声
                (40, 0.0),
                (44, 0.0),
                (45, 0.0),
                (49, 0.0),
            ],
        );
    }

    #[test]
    fn note_next_to_unvoiced_frames_has_no_ramp() {
        // 有声がフレーム 10..40 の音符の中だけなら、境界は有声の区間の端で、つなぎは置かない
        let phrase = phrase(vec![with_center(note(2400, 9600), 6200.0)]);
        let frames = frames(50, 10..40, 10..40);
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[(9, 0.0), (10, 200.0), (11, 200.0), (39, 200.0), (40, 0.0)],
        );
    }

    #[test]
    fn modulation_and_drift_scales_follow_the_target_formula() {
        // 全フレームで F0 = 6130、ドリフト = 30、モジュレーション = 6130 - 6000 - 30 = 100。
        // 目標 = 中心音高 + ドリフト × 倍率 + モジュレーション × 倍率、変化量 = 目標 - 6130。
        // 音符の外の有声のフレームを置かないので、つなぎは入らない
        let cases: [(f64, f64, f64); 7] = [
            // (揺れの倍率, ドリフトの倍率, 変化量)
            (1.0, 1.0, 0.0),
            (0.0, 0.0, -130.0),
            (0.5, 0.5, -65.0),
            (2.0, 2.0, 130.0),
            (0.0, 1.0, -100.0),
            (1.0, 0.0, -30.0),
            (2.0, 0.5, 85.0),
        ];
        for (modulation_scale, drift_scale, expected) in cases {
            let mut note = note(2400, 9600);
            note.modulation_scale.manual = Some(modulation_scale);
            note.drift_scale.manual = Some(drift_scale);
            let phrase = phrase(vec![note]);
            let frames = frames_with(50, 10..40, 10..40, |_| (6130.0, 30.0));
            let curve = pitch_shift_curve(&phrase, &frames);
            assert_close(curve[25], expected, 25);
            let target = target_pitch_curve(&phrase, &frames);
            assert_close(cents_or_nan(&target, 25), 6130.0 + expected, 25);
        }
    }

    #[test]
    fn manual_center_and_scales_combine() {
        // 中心音高 6100、揺れの倍率 0、ドリフトの倍率 2: 6100 + 60 + 0 - 6130 = 30
        let mut note = with_center(note(2400, 9600), 6100.0);
        note.modulation_scale.manual = Some(0.0);
        note.drift_scale.manual = Some(2.0);
        let phrase = phrase(vec![note]);
        let frames = frames_with(50, 10..40, 10..40, |_| (6130.0, 30.0));
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_close(curve[25], 30.0, 25);
    }

    #[test]
    fn unedited_note_has_exactly_zero_shift() {
        // 丸めが出る値 (素直な式 `center + drift × 倍率 + modulation × 倍率 − f0` では 0 にならない)
        let mut unedited = note(2400, 9600);
        unedited.center.base = Cents(5700.7);
        let phrase = phrase(vec![unedited]);
        let frames = frames_with(50, 5..45, 10..40, |_| (5411.121, 17.02));
        let curve = pitch_shift_curve(&phrase, &frames);
        assert!(curve.iter().all(|shift| *shift == 0.0), "{curve:?}");
    }

    #[test]
    fn previous_note_shifted_and_next_note_unshifted_blend_downwards() {
        // A は 2400..9600 (+200 セント)、B は 9600..16800 (編集なし)。 つなぎはフレーム 30..50
        let phrase = phrase(vec![
            with_center(note(2400, 9600), 6200.0),
            note(9600, 16800),
        ]);
        let frames = frames(80, 10..70, 10..70);
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[
                (29, 200.0),
                (30, 200.0),
                (31, 190.0),
                (35, 150.0),
                (39, 110.0),
                (40, 100.0),
                (41, 90.0),
                (45, 50.0),
                (49, 10.0),
                (50, 0.0),
                (51, 0.0),
            ],
        );
        for window in curve[30..=50].windows(2) {
            assert!(window[0] > window[1], "{curve:?}");
        }
    }

    #[test]
    fn blend_applies_each_notes_own_formula_to_the_same_frame() {
        // 全フレームで F0 = 6130、ドリフト = 30。
        // A (解析値 6000): 中心音高 6200、揺れの倍率 0.5 → 200 + 0 + 100 × (0.5 - 1) = 150
        // B (解析値 6050): 中心音高 6100、揺れの倍率 2 → 50 + 0 + 50 × (2 - 1) = 100
        let mut note_a = with_center(note(2400, 9600), 6200.0);
        note_a.modulation_scale.manual = Some(0.5);
        let mut note_b = with_center(note(9600, 16800), 6100.0);
        note_b.center.base = Cents(6050.0);
        note_b.modulation_scale.manual = Some(2.0);
        let phrase = phrase(vec![note_a, note_b]);
        let frames = frames_with(80, 10..70, 10..70, |_| (6130.0, 30.0));
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[
                (29, 150.0),
                (30, 150.0),
                (35, 137.5),
                (40, 125.0),
                (45, 112.5),
                (50, 100.0),
                (51, 100.0),
            ],
        );
    }

    #[test]
    fn notes_with_a_gap_ramp_to_zero_at_their_own_ends() {
        // A は 2400..4800 (フレーム 10..20)、B は 7200..12000 (フレーム 30..50)、どちらも +200 セント。
        // 間のフレーム 20..30 も有声。 A の W = 1200 (5 フレーム)、B の W = 2400 (10 フレーム)
        let phrase = phrase(vec![
            with_center(note(2400, 4800), 6200.0),
            with_center(note(7200, 12000), 6200.0),
        ]);
        let frames = frames(60, 5..55, 10..50);
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[
                (9, 0.0),
                (10, 0.0),
                (11, 40.0),
                (15, 200.0),
                (16, 160.0),
                (19, 40.0),
                // 間
                (20, 0.0),
                (25, 0.0),
                (29, 0.0),
                (30, 0.0),
                (31, 20.0),
                (40, 200.0),
                (45, 100.0),
                (49, 20.0),
                (50, 0.0),
            ],
        );
    }

    #[test]
    fn unvoiced_frame_inside_a_note_has_zero_shift() {
        // 音符 2400..9600 (+200 セント) の中のフレーム 25・26 が無声 (雑音)。 有声は音符の中だけ
        let phrase = phrase(vec![with_center(note(2400, 9600), 6200.0)]);
        let frames = frames_with_unvoiced(50, 10..40, 25..27, 10..40, |_| (6000.0, 0.0));
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(&curve, &[(24, 200.0), (25, 0.0), (26, 0.0), (27, 200.0)]);
        let target = target_pitch_curve(&phrase, &frames);
        assert_eq!(target[25], None);
        assert_eq!(target[26], None);
        assert_close(cents_or_nan(&target, 27), 6200.0, 27);
    }

    #[test]
    fn frame_without_drift_inside_a_note_uses_zero_drift() {
        // F0 = 6130。 フレーム 10..30 はドリフト 30、30..40 はドリフトなし (None)。
        // 中心音高 6000、ドリフトの倍率 2、揺れの倍率 0.5。 有声は音符の中だけ
        // ドリフトあり: 30 × (2 - 1) + (6130 - 6000 - 30) × (0.5 - 1) = 30 - 50 = -20
        // ドリフトなし: 0 + (6130 - 6000 - 0) × (0.5 - 1) = -65
        let mut note = note(2400, 9600);
        note.drift_scale.manual = Some(2.0);
        note.modulation_scale.manual = Some(0.5);
        let phrase = phrase(vec![note]);
        let frames = frames_with(50, 10..40, 10..30, |_| (6130.0, 30.0));
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[(25, -20.0), (29, -20.0), (30, -65.0), (35, -65.0)],
        );
    }

    #[test]
    fn adjacent_notes_blend_within_50_ms_of_the_boundary() {
        // 音符 A は 2400..9600、B は 9600..16800 (+200 セント)、有声はフレーム 5..75。
        // 境界 9600 (フレーム 40)。 W = 50 ms = 10 フレーム。 つなぎはフレーム 30..50
        let phrase = phrase(vec![
            note(2400, 9600),
            with_center(note(9600, 16800), 6200.0),
        ]);
        let frames = frames(80, 5..75, 10..70);
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[
                (28, 0.0),
                (29, 0.0),
                (30, 0.0),
                (31, 10.0),
                (35, 50.0),
                (39, 90.0),
                (40, 100.0),
                (41, 110.0),
                (45, 150.0),
                (49, 190.0),
                (50, 200.0),
                (51, 200.0),
                (52, 200.0),
            ],
        );
        for window in curve[30..=50].windows(2) {
            assert!(window[0] < window[1], "{curve:?}");
        }
        // B の終わり (16800 = フレーム 70) へ向かうつなぎ
        assert_curve(
            &curve,
            &[
                (59, 200.0),
                (60, 200.0),
                (61, 180.0),
                (65, 100.0),
                (69, 20.0),
                (70, 0.0),
            ],
        );
    }

    #[test]
    fn short_note_shortens_the_blend_window() {
        // A は 2400..5280 (60 ms)、B は 5280..16800 (+200 セント)。 W = min(50 ms, 30 ms, 120 ms) = 1440
        // つなぎは 3840..6720 (フレーム 16..28)、境界 5280 (フレーム 22) で 100
        let phrase = phrase(vec![
            note(2400, 5280),
            with_center(note(5280, 16800), 6200.0),
        ]);
        let frames = frames(80, 5..75, 10..70);
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[
                (15, 0.0),
                (16, 0.0),
                (17, 200.0 / 12.0),
                (19, 50.0),
                (22, 100.0),
                (25, 150.0),
                (27, 200.0 * 11.0 / 12.0),
                (28, 200.0),
                (29, 200.0),
            ],
        );
    }

    #[test]
    fn short_isolated_note_halves_the_ramp_on_both_sides() {
        // 音符 2400..4800 (10 フレーム)。 W = min(50 ms, 25 ms) = 1200 = 5 フレーム
        let phrase = phrase(vec![with_center(note(2400, 4800), 6200.0)]);
        let frames = frames(30, 5..25, 10..20);
        let curve = pitch_shift_curve(&phrase, &frames);
        assert_curve(
            &curve,
            &[
                (9, 0.0),
                (10, 0.0),
                (11, 40.0),
                (14, 160.0),
                (15, 200.0),
                (16, 160.0),
                (19, 40.0),
                (20, 0.0),
            ],
        );
    }

    /// 2400..5280 (60 ms) を 3840 で 30 ms ずつ 2 つに分けた音符。 値は `first_center` と `second_center`。
    fn split_pair(first_center: f64, second_center: f64) -> Phrase {
        let mut second = with_center(note(3840, 5280), second_center);
        second.id = NoteId(2);
        phrase(vec![with_center(note(2400, 3840), first_center), second])
    }

    #[test]
    fn equal_adjacent_notes_are_one_block() {
        // 60 ms の音符 (+200 セント) を 30 ms ずつに分ける。 前後 (フレーム 5..10、22..30) は有声。
        // 1 つのとき W = min(50 ms, 30 ms) = 1440 (6 フレーム)。 分けた 30 ms の片方だけで測ると W = 720 になり、
        // 外側のつなぎの幅が変わる
        let whole = phrase(vec![with_center(note(2400, 5280), 6200.0)]);
        let split = split_pair(6200.0, 6200.0);
        let frames = frames(40, 5..30, 10..22);
        let expected = pitch_shift_curve(&whole, &frames);
        assert_curve(
            &expected,
            &[
                (9, 0.0),
                (10, 0.0),
                (11, 200.0 / 6.0),
                (13, 100.0),
                (15, 200.0 * 5.0 / 6.0),
                (16, 200.0),
                (17, 200.0 * 5.0 / 6.0),
                (21, 200.0 / 6.0),
                (22, 0.0),
            ],
        );
        let actual = pitch_shift_curve(&split, &frames);
        let expected_bits: Vec<u64> = expected.iter().map(|shift| shift.to_bits()).collect();
        let actual_bits: Vec<u64> = actual.iter().map(|shift| shift.to_bits()).collect();
        assert_eq!(actual_bits, expected_bits);
    }

    #[test]
    fn different_adjacent_notes_still_blend() {
        // 片方の値が 1 セントだけ違うと、境界 (3840 = フレーム 16) でつなぐ。 W = min(50 ms, 15 ms, 15 ms) = 720
        let whole = pitch_shift_curve(
            &phrase(vec![with_center(note(2400, 5280), 6200.0)]),
            &frames(40, 5..30, 10..22),
        );
        let split = pitch_shift_curve(&split_pair(6200.0, 6201.0), &frames(40, 5..30, 10..22));
        assert_curve(
            &split,
            &[
                (15, 200.0 + 1.0 / 3.0),
                (16, 200.5),
                (17, 200.0 + 2.0 / 3.0),
            ],
        );
        assert_ne!(split[16].to_bits(), whole[16].to_bits());
    }

    #[test]
    fn splitting_an_unedited_neighbour_keeps_the_blend_width() {
        // A (2400..9600、+200 セント) の次の B (9600..11520、32 ms、編集なし) を 10560 で分ける。
        // A の終わりのつなぎの幅は、B 全体の長さの半分 (960) で決まる。 有声はフレーム 10..48
        let a = with_center(note(2400, 9600), 6200.0);
        let mut whole_b = note(9600, 11520);
        whole_b.id = NoteId(2);
        let whole = phrase(vec![a.clone(), whole_b]);
        let mut second = note(10560, 11520);
        second.id = NoteId(3);
        let mut first = note(9600, 10560);
        first.id = NoteId(2);
        let split = phrase(vec![a, first, second]);
        let frames = frames(60, 10..48, 10..48);
        let expected = pitch_shift_curve(&whole, &frames);
        // つなぎは 8640..10560 (フレーム 36..44)。 境界 (フレーム 40) で 100
        assert_curve(
            &expected,
            &[(35, 200.0), (36, 200.0), (40, 100.0), (44, 0.0)],
        );
        let expected_bits: Vec<u64> = expected.iter().map(|shift| shift.to_bits()).collect();
        let actual_bits: Vec<u64> = pitch_shift_curve(&split, &frames)
            .iter()
            .map(|shift| shift.to_bits())
            .collect();
        assert_eq!(actual_bits, expected_bits);
    }

    #[test]
    fn target_curve_is_f0_plus_shift_for_voiced_frames_only() {
        let phrase = phrase(vec![with_center(note(2400, 9600), 6200.0)]);
        let frames = frames(50, 5..45, 10..40);
        let target = target_pitch_curve(&phrase, &frames);
        assert_eq!(target.len(), 50);
        assert_eq!(target[4], None);
        assert_eq!(target[45], None);
        assert_close(cents_or_nan(&target, 5), 6000.0, 5);
        assert_close(cents_or_nan(&target, 15), 6100.0, 15);
        assert_close(cents_or_nan(&target, 25), 6200.0, 25);
        assert_close(cents_or_nan(&target, 44), 6000.0, 44);
    }

    // ---- VA7 (f054): 倍率が目標のずらし量に効く ----

    /// 音符 (2400..9600、フレーム 10..40、中心音高 6000) 1 つのフレーズと、フレーム 21..=29 のドリフトと
    /// モジュレーションの成分を持つフレーム。 有声はフレーム 5..45、F0 = 6000 + ドリフト + モジュレーション。
    /// フレーム 21..=29 は、音符の端のつなぎ (10 フレーム) の外側にある。 ほかのフレームは F0 = 6000・ドリフト = 0。
    fn single_note_with_components(
        modulation_scale: f64,
        drift_scale: f64,
    ) -> (Phrase, AnalysisFrames) {
        const DRIFT: [f64; 9] = [10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0];
        const MODULATION: [f64; 9] = [30.0, -20.0, 10.0, 5.0, -40.0, 25.0, 15.0, -15.0, 35.0];
        let mut note = note(2400, 9600);
        note.modulation_scale.manual = Some(modulation_scale);
        note.drift_scale.manual = Some(drift_scale);
        let frames = frames_with(50, 5..45, 10..40, |i| match i.checked_sub(21) {
            Some(index) if index < 9 => (6000.0 + DRIFT[index] + MODULATION[index], DRIFT[index]),
            _ => (6000.0, 0.0),
        });
        (phrase(vec![note]), frames)
    }

    /// フレーム 21..=29 の変化量が `expected` であること。
    fn assert_inner_shift(phrase: &Phrase, frames: &AnalysisFrames, expected: [f64; 9]) {
        let curve = pitch_shift_curve(phrase, frames);
        for (index, value) in expected.into_iter().enumerate() {
            assert_close(curve[21 + index], value, 21 + index);
        }
    }

    #[test]
    fn va7_two_hundred_percent_doubles_the_modulation() {
        // 倍率 2.0: 目標 = 中心音高 + ドリフト + 2 × モジュレーション。 F0 = 中心音高 + ドリフト + モジュレーションなので、
        // 変化量はモジュレーションの成分 (30, -20, 10, 5, -40, 25, 15, -15, 35) と同じ
        let (phrase, frames) = single_note_with_components(2.0, 1.0);
        assert_inner_shift(
            &phrase,
            &frames,
            [30.0, -20.0, 10.0, 5.0, -40.0, 25.0, 15.0, -15.0, 35.0],
        );
        // 倍率 0.0: 変化量は -モジュレーション
        let (phrase, frames) = single_note_with_components(0.0, 1.0);
        assert_inner_shift(
            &phrase,
            &frames,
            [-30.0, 20.0, -10.0, -5.0, 40.0, -25.0, -15.0, 15.0, -35.0],
        );
        // 倍率 1.0: 変化量は 0
        let (phrase, frames) = single_note_with_components(1.0, 1.0);
        assert_inner_shift(&phrase, &frames, [0.0; 9]);
    }

    #[test]
    fn va7_drift_scale_scales_only_the_drift() {
        // 倍率 2.0: 変化量はドリフトの成分 (10, 12, ..., 26) と同じ
        let (phrase, frames) = single_note_with_components(1.0, 2.0);
        assert_inner_shift(
            &phrase,
            &frames,
            [10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0],
        );
        // 倍率 0.0: 変化量は -ドリフト
        let (phrase, frames) = single_note_with_components(1.0, 0.0);
        assert_inner_shift(
            &phrase,
            &frames,
            [
                -10.0, -12.0, -14.0, -16.0, -18.0, -20.0, -22.0, -24.0, -26.0,
            ],
        );
        // 2 つの倍率は独立: 揺れ 2.0 とふらつき 2.0 の変化量は、それぞれの成分の和
        let (phrase, frames) = single_note_with_components(2.0, 2.0);
        assert_inner_shift(
            &phrase,
            &frames,
            [40.0, -8.0, 24.0, 21.0, -22.0, 45.0, 37.0, 9.0, 61.0],
        );
    }

    // ---- RF5 (f054): 倍率の違いで塊が分かれる ----

    /// 2400..5280 (60 ms) を 3840 で 30 ms ずつ 2 つに分けた音符。 揺れの倍率の手動値は `first` と `second`。
    fn split_pair_with_modulation(first: f64, second: f64) -> Phrase {
        let mut first_note = note(2400, 3840);
        first_note.modulation_scale.manual = Some(first);
        let mut second_note = note(3840, 5280);
        second_note.id = NoteId(2);
        second_note.modulation_scale.manual = Some(second);
        phrase(vec![first_note, second_note])
    }

    /// 全フレームで F0 = 6100、ドリフト = 0 (中心音高 6000 に対するモジュレーションは 100)。 有声はフレーム 5..30。
    fn constant_modulation_frames() -> AnalysisFrames {
        frames_with(40, 5..30, 10..22, |_| (6100.0, 0.0))
    }

    #[test]
    fn rf5_different_scales_split_a_block_and_equal_scales_join_it() {
        let frames = constant_modulation_frames();
        // 60 ms の音符 1 つ (揺れ 150%) のとき、つなぎの幅は 30 ms (6 フレーム)。 つなぎの外 (フレーム 16) の
        // 変化量は 50 (= 100 × 0.5)
        let mut whole_note = note(2400, 5280);
        whole_note.modulation_scale.manual = Some(1.5);
        let whole = pitch_shift_curve(&phrase(vec![whole_note]), &frames);
        assert_curve(&whole, &[(13, 25.0), (16, 50.0)]);

        // 前半だけ 150%、後半は 100%: 境界 (3840 = フレーム 16) の前後 15 ms (3 フレーム) で、50 から 0 へつなぐ。 つなぎの幅が 30 ms の音符 1 つのときと違う
        let different = pitch_shift_curve(&split_pair_with_modulation(1.5, 1.0), &frames);
        assert_curve(
            &different,
            &[
                (13, 50.0),
                (14, 125.0 / 3.0),
                (15, 100.0 / 3.0),
                (16, 25.0),
                (17, 50.0 / 3.0),
                (18, 25.0 / 3.0),
                (19, 0.0),
            ],
        );

        // 両方 150%: 分けない 150% の音符とビット単位で同じ
        let equal = pitch_shift_curve(&split_pair_with_modulation(1.5, 1.5), &frames);
        let whole_bits: Vec<u64> = whole.iter().map(|shift| shift.to_bits()).collect();
        let equal_bits: Vec<u64> = equal.iter().map(|shift| shift.to_bits()).collect();
        assert_eq!(equal_bits, whole_bits);
    }

    // ---- f055: 描いた区間とつなぎ。 R = 30 ms = 1440 サンプル = 6 フレーム ----

    /// 点 (元音源時刻, 相対値) の列の組から、描いたカーブを持たせた音符。
    fn drawn(mut note: Note, spans: &[&[(u64, f64)]]) -> Note {
        let spans = spans
            .iter()
            .map(|points| {
                let points = points
                    .iter()
                    .map(|&(frame, cents)| (SourceFrame(frame), Cents(cents)))
                    .collect();
                CurveSpan::new(points).unwrap()
            })
            .collect();
        note.curve_override = Some(CurveOverride::new(spans, note.src).unwrap());
        note
    }

    fn source_range(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// 解析のフレーム全体を覆う範囲。
    fn whole(frames: &AnalysisFrames) -> SourceRange {
        source_range(0, frames.len() as u64 * u64::from(HOP))
    }

    /// 変化量が 0 で、F0 が 6000 の 100 フレーム (すべて有声)。
    fn flat_frames() -> AnalysisFrames {
        frames(100, 0..100, 0..100)
    }

    /// 2400..12000 (フレーム 10..50) の音符に、フレーム 20..30 (4800..7200) を相対値 +200 で描いたフレーズ。
    /// 区間の外の目標は 6000 (変化量 0)。
    fn plateau_phrase() -> Phrase {
        phrase(vec![drawn(
            note(2400, 12000),
            &[&[(4800, 200.0), (7200, 200.0)]],
        )])
    }

    fn assert_target_steps_below(curve: &[f64], from: usize, to: usize, limit: f64) {
        for frame in from..to {
            let step = (curve[frame + 1] - curve[frame]).abs();
            assert!(step < limit, "frame {frame}: step {step}");
        }
    }

    #[test]
    fn cd5_drawn_span_follows_center_and_ignores_scales() {
        // 点: 4800 (フレーム 20) で 0、7200 (30) で +100、9600 (40) で -100
        let points: &[(u64, f64)] = &[(4800, 0.0), (7200, 100.0), (9600, -100.0)];
        // (フレーム, 相対値)。 点の間は線形
        let expected_relative = [
            (20, 0.0),
            (25, 50.0),
            (30, 100.0),
            (31, 80.0),
            (35, 0.0),
            (40, -100.0),
        ];
        // F0 = 6000、ドリフト = 30 (倍率が区間の外の目標に効く)
        let frames = frames_with(100, 0..100, 0..100, |_| (6000.0, 30.0));
        for center_shift in [0.0, 300.0] {
            for scale in [0.0, 1.0, 2.0] {
                let mut note = drawn(note(2400, 12000), &[points]);
                if center_shift != 0.0 {
                    note = with_center(note, 6000.0 + center_shift);
                }
                note.modulation_scale.manual = Some(scale);
                note.drift_scale.manual = Some(scale);
                let phrase = phrase(vec![note]);
                let range = whole(&frames);
                let curve = pitch_shift_curve_in(&phrase, &frames, range);
                let target = target_pitch_curve_in(&phrase, &frames, range);
                for (frame, relative) in expected_relative {
                    assert_close(curve[frame], center_shift + relative, frame);
                    assert_close(
                        cents_or_nan(&target, frame),
                        6000.0 + center_shift + relative,
                        frame,
                    );
                }
            }
        }
    }

    #[test]
    fn cd7_edge_ramp_reaches_outside_target_within_30ms() {
        let curve = pitch_shift_curve_in(&plateau_phrase(), &flat_frames(), whole(&flat_frames()));
        assert_curve(
            &curve,
            &[
                // 区間の外 (始まりの前)
                (13, 0.0),
                (14, 0.0),
                (15, 100.0 / 3.0),
                (16, 200.0 / 3.0),
                (17, 100.0),
                (18, 400.0 / 3.0),
                (19, 500.0 / 3.0),
                // 区間の中は変わらない
                (20, 200.0),
                (25, 200.0),
                (30, 200.0),
                // 区間の外 (終わりの後)。 6 フレームでつなぎ、7 フレーム目から外は f047 の値 (0)
                (31, 500.0 / 3.0),
                (32, 400.0 / 3.0),
                (33, 100.0),
                (34, 200.0 / 3.0),
                (35, 100.0 / 3.0),
                (36, 0.0),
                (37, 0.0),
                (38, 0.0),
            ],
        );
        // 段差がない: 目標の隣り合うフレームの差が 200 より小さい (つなぎの幅は 6 フレーム)
        assert_target_steps_below(&curve, 13, 37, 200.0 / 6.0 + 1e-6);
    }

    #[test]
    fn cd7_ramp_stops_at_the_end_of_the_voiced_run() {
        // 有声がフレーム 33 までで終わる (区間の端のフレーム 30 から 3 フレーム先)。 縮めず、そこで打ち切る
        let frames = frames(100, 0..34, 0..34);
        let curve = pitch_shift_curve_in(&plateau_phrase(), &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                (30, 200.0),
                (31, 500.0 / 3.0),
                (32, 400.0 / 3.0),
                (33, 100.0),
                (34, 0.0),
                (36, 0.0),
            ],
        );
        // 有声でないフレームの先に有声のフレームが続いても、つなぎは続かない (つなげば 100 / 3 になる)
        let hole = frames_with_unvoiced(100, 0..100, 33..35, 0..100, |_| (6000.0, 0.0));
        let curve = pitch_shift_curve_in(&plateau_phrase(), &hole, whole(&hole));
        assert_curve(
            &curve,
            &[
                (32, 400.0 / 3.0),
                (33, 0.0),
                (34, 0.0),
                (35, 0.0),
                (36, 0.0),
            ],
        );
    }

    #[test]
    fn cd7_ramp_stops_at_the_start_of_the_voiced_run() {
        // フレーム 17 と 18 が有声でない。 フレーム 19 のつなぎはあるが、その手前は打ち切る (つなげば 16 は 200 / 3)
        let hole = frames_with_unvoiced(100, 0..100, 17..19, 0..100, |_| (6000.0, 0.0));
        let curve = pitch_shift_curve_in(&plateau_phrase(), &hole, whole(&hole));
        assert_curve(
            &curve,
            &[
                (15, 0.0),
                (16, 0.0),
                (17, 0.0),
                (18, 0.0),
                (19, 500.0 / 3.0),
                (20, 200.0),
            ],
        );
    }

    #[test]
    fn cd7_ramp_moves_inside_when_the_render_range_is_near() {
        // 範囲の最後のサンプルが区間の最後の点 (7200) の 720 サンプル先 (7920 = フレーム 33)
        let frames = flat_frames();
        let curve = pitch_shift_curve_in(&plateau_phrase(), &frames, source_range(0, 7921));
        assert_curve(
            &curve,
            &[
                // 区間の内側の端の 3 フレームにつなぎが入る。 つなぎの区間は 6480..7920
                (26, 200.0),
                (27, 200.0),
                (28, 500.0 / 3.0),
                (29, 400.0 / 3.0),
                (30, 100.0),
                // 区間の外
                (31, 200.0 / 3.0),
                (32, 100.0 / 3.0),
                // 範囲の端のフレームは、f047 の値 (0)
                (33, 0.0),
                (34, 0.0),
            ],
        );
        assert_target_steps_below(&curve, 26, 34, 200.0 / 6.0 + 1e-6);
    }

    #[test]
    fn cd7_inner_ramp_continues_across_an_unvoiced_frame() {
        // 範囲の最後のサンプルは 7920 (フレーム 33)。 つなぎの区間は 6480..7920 で、区間の内側の端にかかる。
        // 区間の中のフレーム 29 が有声でない。 内側のつなぎは有声でないフレームで打ち切らず、重みだけで決める
        // (そのフレームは f047 の値 0 のまま、その先のフレーム 30 のつなぎは続く)
        let hole = frames_with_unvoiced(100, 0..100, 29..30, 0..100, |_| (6000.0, 0.0));
        let curve = pitch_shift_curve_in(&plateau_phrase(), &hole, source_range(0, 7921));
        assert_curve(
            &curve,
            &[
                (27, 200.0),
                (28, 500.0 / 3.0),
                (29, 0.0),
                (30, 100.0),
                (31, 200.0 / 3.0),
                (32, 100.0 / 3.0),
                (33, 0.0),
            ],
        );
    }

    /// 同じ音符に、フレーム 20..30 を +200、`second_start` から 12000 までを -100 で描いたフレーズ。
    fn two_spans_phrase(second_start: u64) -> Phrase {
        phrase(vec![drawn(
            note(2400, 16800),
            &[
                &[(4800, 200.0), (7200, 200.0)],
                &[(second_start, -100.0), (12000, -100.0)],
            ],
        )])
    }

    #[test]
    fn cd7_gap_of_60ms_is_joined_linearly() {
        // 間は 7200..10080 (2880 = 2R)。 間のフレーム 31..41 は 6200 から 5900 へ線形
        let frames = flat_frames();
        let curve = pitch_shift_curve_in(&two_spans_phrase(10080), &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                (30, 200.0),
                (31, 175.0),
                (33, 125.0),
                (36, 50.0),
                (39, -25.0),
                (41, -75.0),
                (42, -100.0),
            ],
        );
        // 間の両端には 30 ms のつなぎが入らない (始まりの前は f047 の値)
        assert_curve(&curve, &[(13, 0.0), (14, 0.0), (43, -100.0), (48, -100.0)]);
    }

    #[test]
    fn cd7_gap_longer_than_60ms_uses_two_ramps() {
        // 間は 7200..10320 (3120 = 2R + 1 フレーム)。 それぞれの端が 30 ms のつなぎで 6000 へつなぐ
        let frames = flat_frames();
        let curve = pitch_shift_curve_in(&two_spans_phrase(10320), &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                (30, 200.0),
                (31, 500.0 / 3.0),
                (33, 100.0),
                (35, 100.0 / 3.0),
                (36, 0.0),
                (37, 0.0),
                // 2 つ目の区間の始まりのつなぎ (つなぎの区間は 8880..10320)
                (38, -50.0 / 3.0),
                (40, -50.0),
                (42, -250.0 / 3.0),
                (43, -100.0),
            ],
        );
    }

    /// 2400..21600 (フレーム 10..90) の 1 つの音符に描いた 1 つの区間。
    fn unsplit_span_phrase() -> Phrase {
        phrase(vec![drawn(
            note(2400, 21600),
            &[&[(4800, 0.0), (9600, 120.0), (16800, -60.0)]],
        )])
    }

    /// 上の区間を 12000 で `SplitNote` と同じ規則 (11999 と 12000 に線形補間の値の点を加える) で切った
    /// 2 つの音符。 後ろの音符の中心音高は `second_center`。
    fn split_span_phrase(second_center: Option<f64>) -> Phrase {
        let first = drawn(
            note(2400, 12000),
            &[&[(4800, 0.0), (9600, 120.0), (11999, 60.025)]],
        );
        let mut second = drawn(note(12000, 21600), &[&[(12000, 60.0), (16800, -60.0)]]);
        second.id = NoteId(2);
        if let Some(center) = second_center {
            second = with_center(second, center);
        }
        phrase(vec![first, second])
    }

    #[test]
    fn cd14_continuous_spans_match_the_unsplit_span() {
        let frames = frames(120, 0..120, 0..120);
        let range = whole(&frames);
        let unsplit = pitch_shift_curve_in(&unsplit_span_phrase(), &frames, range);
        let split = pitch_shift_curve_in(&split_span_phrase(None), &frames, range);
        for (frame, (split, unsplit)) in split.iter().zip(&unsplit).enumerate() {
            assert_close(*split, *unsplit, frame);
        }
        // 切る前の値 (点の間は線形): 6000 を引いた相対値
        assert_curve(
            &split,
            &[
                (39, 114.0),
                (45, 90.0),
                (49, 66.0),
                (50, 60.0),
                (60, 0.0),
                (70, -60.0),
            ],
        );
    }

    #[test]
    fn cd14_moved_continuous_span_blends_center_within_50ms() {
        // 後ろの音符の中心だけ +200。 境は 12000 (フレーム 50)、つなぎの区間は 9600..14400 (フレーム 40..60)
        let frames = frames(120, 0..120, 0..120);
        let curve = pitch_shift_curve_in(&split_span_phrase(Some(6200.0)), &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                // つなぎの区間の外 (前): 前の音符の中心 + 相対値
                (39, 114.0),
                // つなぎの区間の中
                (40, 120.0),
                (45, 140.0),
                (49, 156.0),
                (50, 160.0),
                (55, 180.0),
                (60, 200.0),
                // つなぎの区間の外 (後ろ): 後ろの音符の中心の有効値 + 相対値
                (61, 200.0 - 6.0),
                (65, 170.0),
                (70, 140.0),
            ],
        );
        assert_target_steps_below(&curve, 40, 69, 200.0);
    }

    #[test]
    fn cd15_cross_phrase_edges_return_to_f0_at_the_boundary() {
        // フレーズの最後の音符 2400..9600 を、最後のフレーム (9360) まで描く。 範囲の最後のサンプルが境 (9600 = フレーム 40)
        let phrase = phrase(vec![drawn(
            note(2400, 9600),
            &[&[(4800, 200.0), (9360, 200.0)]],
        )]);
        let frames = flat_frames();
        let curve = pitch_shift_curve_in(&phrase, &frames, source_range(0, 9601));
        assert_curve(
            &curve,
            &[
                // つなぎの区間は 8160..9600。 区間の内側の端の 5 フレームと、区間の外の 1 フレームに入る
                (30, 200.0),
                (34, 200.0),
                (35, 500.0 / 3.0),
                (37, 100.0),
                (39, 100.0 / 3.0),
                // 範囲の端のフレームは元の F0 (変化量 0)
                (40, 0.0),
            ],
        );
    }

    #[test]
    fn cd7_one_hop_span_and_short_note_ramp_without_leaving_bounds() {
        let frames = flat_frames();
        // 区間が 1 ホップ (フレーム 20 と 21 だけ)
        let one_hop = phrase(vec![drawn(
            note(2400, 12000),
            &[&[(4800, 200.0), (5040, 200.0)]],
        )]);
        let curve = pitch_shift_curve_in(&one_hop, &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                (14, 0.0),
                (15, 100.0 / 3.0),
                (19, 500.0 / 3.0),
                (20, 200.0),
                (21, 200.0),
                (22, 500.0 / 3.0),
                (26, 100.0 / 3.0),
                (27, 0.0),
            ],
        );
        // 音符が 30 ms より短い (600 サンプル)。 つなぎは音符の外へ出る
        let short_note = phrase(vec![drawn(
            note(4800, 5400),
            &[&[(4800, 200.0), (5280, 200.0)]],
        )]);
        let curve = pitch_shift_curve_in(&short_note, &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                (19, 500.0 / 3.0),
                (20, 200.0),
                (22, 200.0),
                (23, 500.0 / 3.0),
                (28, 0.0),
                (29, 0.0),
            ],
        );
    }

    #[test]
    fn cd7_ramp_stays_inside_the_frames_array() {
        // 配列の終わりに近い区間 (フレーム 20 と 21。 配列はフレーム 23 まで)
        let frames = frames(24, 0..24, 0..24);
        let near_end = phrase(vec![drawn(
            note(2400, 5400),
            &[&[(4800, 200.0), (5040, 200.0)]],
        )]);
        // 範囲は配列より先まである (つなぎの区間が配列の終わりを越える)
        let curve = pitch_shift_curve_in(&near_end, &frames, source_range(0, 100_000));
        assert_eq!(curve.len(), 24);
        assert_curve(&curve, &[(21, 200.0), (22, 500.0 / 3.0), (23, 400.0 / 3.0)]);
        // 配列の始まりに近い区間 (フレーム 2 と 3)。 始まりのつなぎの区間は範囲の始まりで止まる
        let near_start = phrase(vec![drawn(note(0, 2400), &[&[(480, 200.0), (720, 200.0)]])]);
        let curve = pitch_shift_curve_in(&near_start, &frames, whole(&frames));
        assert_eq!(curve.len(), 24);
        assert_curve(&curve, &[(0, 0.0), (1, 100.0 / 3.0)]);
    }

    #[test]
    fn cd7_short_span_near_the_range_end_weights_the_frames_before_it_by_the_smaller_weight() {
        // 区間はフレーム 20 と 21。 範囲の最後のサンプルは 5760 (フレーム 24)。 終わりのつなぎの区間 (4320..5760) は
        // 区間の始まりより前に出る。 区間の手前のフレームの重みは、始まりのつなぎの重みと終わりのつなぎの重みの小さい方。
        // 始まりのつなぎの区間は 3360..4800。 フレーム 19 (4560) は 2 つの重みがどちらも 5/6 で等しく、フレーム 20 からは終わりの重みが小さい
        let frames = flat_frames();
        let phrase = phrase(vec![drawn(
            note(2400, 12000),
            &[&[(4800, 200.0), (5040, 200.0)]],
        )]);
        let curve = pitch_shift_curve_in(&phrase, &frames, source_range(0, 5761));
        assert_curve(
            &curve,
            &[
                // フレーム 19 は 200 × 5/6 (2 つの重みが等しい)、フレーム 20 からは終わりのつなぎの重み (4/6, 3/6, ...)
                (19, 500.0 / 3.0),
                (20, 400.0 / 3.0),
                (21, 100.0),
                (22, 200.0 / 3.0),
                (23, 100.0 / 3.0),
                (24, 0.0),
                (25, 0.0),
            ],
        );
    }

    #[test]
    fn cd7_short_span_at_the_range_start_uses_the_smaller_of_the_two_weights() {
        // 区間はフレーム 20 と 21 (4800..5040、+200)。 範囲は 4800 から。 始まりのつなぎの区間は 4800..6240、
        // 終わりのつなぎの区間は 5040 の 30 ms 先の 6480 までで、重なる。 重みは 2 つの小さい方
        let frames = flat_frames();
        let phrase = phrase(vec![drawn(
            note(2400, 12000),
            &[&[(4800, 200.0), (5040, 200.0)]],
        )]);
        let curve = pitch_shift_curve_in(&phrase, &frames, source_range(4800, 100_000));
        assert_curve(
            &curve,
            &[
                (19, 0.0),
                (20, 0.0),
                (21, 100.0 / 3.0),
                (22, 200.0 / 3.0),
                (23, 100.0),
                (24, 100.0),
                (25, 200.0 / 3.0),
                (26, 100.0 / 3.0),
                (27, 0.0),
                (28, 0.0),
            ],
        );
        assert_target_steps_below(&curve, 20, 27, 200.0 / 6.0 + 1e-6);
        // 範囲の最後のサンプルが 5040 (フレーム 21) のとき、範囲の両端のフレームが f047 の値 (0) に戻る
        let curve = pitch_shift_curve_in(&phrase, &frames, source_range(4800, 5041));
        assert_curve(&curve, &[(19, 0.0), (20, 0.0), (21, 0.0), (22, 0.0)]);
    }

    #[test]
    fn cd7_ramp_starts_inside_when_the_range_start_is_near() {
        // 音符 9600..16800 を 9600 (フレーム 40) から +200 で描く。 範囲は 9600 から
        let frames = flat_frames();
        let phrase = phrase(vec![drawn(
            note(9600, 16800),
            &[&[(9600, 200.0), (14400, 200.0)]],
        )]);
        let curve = pitch_shift_curve_in(&phrase, &frames, source_range(9600, 17760));
        assert_curve(
            &curve,
            &[
                // 範囲の外は触れない
                (39, 0.0),
                (40, 0.0),
                (41, 100.0 / 3.0),
                (45, 500.0 / 3.0),
                (46, 200.0),
                (50, 200.0),
            ],
        );
        // 範囲の始まりがフレームの時刻に合わない (9500)。 フレーム 40 の重みは 100 / 1440
        let curve = pitch_shift_curve_in(&phrase, &frames, source_range(9500, 17760));
        assert_curve(&curve, &[(39, 0.0), (40, 125.0 / 9.0), (46, 200.0)]);
    }

    #[test]
    fn cd15_a_range_ending_on_a_hop_leaves_a_small_shift_at_the_last_frame() {
        // 実際の範囲の終わりはホップの倍数 (9600) で、最後のサンプルは 9599。 区間の終わりの点も 9599
        let frames = flat_frames();
        let phrase = phrase(vec![drawn(
            note(2400, 9600),
            &[&[(4800, 200.0), (9599, 200.0)]],
        )]);
        let curve = pitch_shift_curve_in(&phrase, &frames, source_range(0, 9600));
        assert_curve(
            &curve,
            &[
                (30, 200.0),
                (33, 200.0),
                (34, 200.0 * 1439.0 / 1440.0),
                (39, 200.0 * 239.0 / 1440.0),
                // 範囲の外 (フレーム 40 は 9600) は f047 の値
                (40, 0.0),
            ],
        );
    }

    #[test]
    fn cd14_blend_width_is_limited_to_half_of_the_shorter_note() {
        // 音符 A は 2400..5280 (2880 サンプル)、B は 5280..21600。 中心は A が 6000、B が 6200。
        // 幅は min(50 ms = 2400, A の半分 = 1440, B の半分) = 1440 で、つなぎの区間は 3840..6720 (フレーム 16..28)
        let first = drawn(note(2400, 5280), &[&[(3600, 0.0), (5279, 0.0)]]);
        let mut second = with_center(
            drawn(note(5280, 21600), &[&[(5280, 0.0), (9600, 0.0)]]),
            6200.0,
        );
        second.id = NoteId(2);
        let phrase = phrase(vec![first, second]);
        let frames = frames(100, 0..100, 0..100);
        let curve = pitch_shift_curve_in(&phrase, &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                (15, 0.0),
                (16, 0.0),
                (19, 50.0),
                (22, 100.0),
                (25, 150.0),
                (28, 200.0),
                (29, 200.0),
            ],
        );
    }

    #[test]
    fn cd14_blend_width_is_limited_to_half_of_a_short_next_note() {
        // 音符 A は 2400..13920 (11520 サンプル)、B は 13920..16800 (2880 サンプル)。 中心は A が 6000、B が 6200。
        // 幅は min(50 ms = 2400, A の半分 = 5760, B の半分 = 1440) = 1440 で、つなぎの区間は 12480..15360 (フレーム 52..64)
        let first = drawn(note(2400, 13920), &[&[(3600, 0.0), (13919, 0.0)]]);
        let mut second = with_center(
            drawn(note(13920, 16800), &[&[(13920, 0.0), (16560, 0.0)]]),
            6200.0,
        );
        second.id = NoteId(2);
        let phrase = phrase(vec![first, second]);
        let frames = frames(100, 0..100, 0..100);
        let curve = pitch_shift_curve_in(&phrase, &frames, whole(&frames));
        assert_curve(
            &curve,
            &[
                (51, 0.0),
                (52, 0.0),
                (55, 50.0),
                (58, 100.0),
                (61, 150.0),
                (64, 200.0),
                (65, 200.0),
            ],
        );
    }

    // ---- f080: 補正の保留の印。 印のある音符は `center.auto` があっても有効な中心音高を `center.base` とする ----

    /// 無音 (手で直した音符) にして `center.auto` を書き、印の有無を `held` にした音符。
    fn corrected_note(mut note: Note, auto: Option<f64>, held: bool) -> Note {
        note.muted = true;
        note.center.auto = auto.map(Cents);
        note.pitch_correction_held = held;
        note
    }

    fn assert_same_bits(left: &[f64], right: &[f64]) {
        assert_eq!(left.len(), right.len());
        for (frame, (left, right)) in left.iter().zip(right).enumerate() {
            assert_eq!(left.to_bits(), right.to_bits(), "frame {frame}");
        }
    }

    /// 隣り合う 2 つの音符 (解析値のまま、片方に描いたカーブ) のフレーズ。 `auto` と `held` を両方の音符に同じに置く。
    fn corrected_pair(auto: Option<f64>, held: bool) -> Phrase {
        let first = corrected_note(
            drawn(note(2400, 7200), &[&[(3600, 50.0), (6000, 80.0)]]),
            auto,
            held,
        );
        let mut second = corrected_note(note(7200, 12000), auto.map(|auto| auto + 100.0), held);
        second.id = NoteId(2);
        phrase(vec![first, second])
    }

    #[test]
    fn e1_held_note_shifts_exactly_like_a_note_without_auto() {
        let frames = frames_with(60, 5..55, 5..55, |frame| (6000.0 + frame as f64, 3.0));
        let range = whole(&frames);
        let plain = corrected_pair(None, false);
        let held = corrected_pair(Some(6200.0), true);
        assert_same_bits(
            &pitch_shift_curve_in(&held, &frames, range),
            &pitch_shift_curve_in(&plain, &frames, range),
        );
        let held_target = target_pitch_curve_in(&held, &frames, range);
        let plain_target = target_pitch_curve_in(&plain, &frames, range);
        assert_eq!(held_target, plain_target);
        // 印がなければ auto が効いて変わる (比較が auto を見ていることの確認)
        let unheld = corrected_pair(Some(6200.0), false);
        assert_ne!(
            pitch_shift_curve_in(&unheld, &frames, range),
            pitch_shift_curve_in(&plain, &frames, range)
        );
    }

    // ---- f088: フレームの窓で計算する。 変更の前の実装 (`reference_curve`) とビット単位で比べる ----

    /// 描いたカーブ (区間 2 つ以上)・音符の境のつなぎ・有声でないフレームを含む、F0 が揺れるフレーム。
    fn wobbling_frames(len: usize) -> AnalysisFrames {
        let wobble = |i: usize| {
            (
                6000.0 + ((i * 7) % 13) as f64 * 2.0,
                ((i * 5) % 9) as f64 - 4.0,
            )
        };
        frames_with_unvoiced(len, 5..len.saturating_sub(5), 38..40, 0..len, wobble)
    }

    /// 2 つの音符 (中心音高の手動値が違う) に描いた 5 つの区間。 音符の境で、前の区間の最後の点 (11760) と
    /// 次の区間の最初の点 (12000) の間にフレームがなく、中心音高のつなぎが入る。
    fn two_note_phrase() -> Phrase {
        let mut first = with_center(
            drawn(
                note(2400, 12000),
                &[
                    &[(4800, 100.0), (7200, -50.0)],
                    &[(8400, 30.0), (11760, 60.0)],
                ],
            ),
            6200.0,
        );
        first.modulation_scale.manual = Some(1.5);
        let mut second = with_center(
            drawn(
                note(12000, 19200),
                &[&[(12000, 20.0), (15000, -20.0), (18600, 40.0)]],
            ),
            6150.0,
        );
        second.id = NoteId(2);
        phrase(vec![first, second])
    }

    /// 1 つの音符に描いた 3 つの区間。 A と B は間のフレームがなく (つなぎなし)、B と C は 60 ms 以内で間のフレームがある (線形のつなぎ)。
    fn three_span_phrase() -> Phrase {
        phrase(vec![drawn(
            note(2400, 19200),
            &[
                &[(3840, 10.0), (4560, 20.0)],
                &[(4800, 30.0), (7200, -40.0)],
                &[(8400, 0.0), (9600, 50.0)],
            ],
        )])
    }

    /// 窓の外のフレームの状態 (`owner`・`joined`) が効く、短い区間を持つ 1 つの音符。
    /// - 区間 X0 (4800..5040、フレーム 20..21) の直後に、間のフレームなしで S0 (5280..6000)。
    /// - 区間 X1 (10081..10200) は間にフレームを持たず、1200 サンプル先の Y1 (11400..11640) との間のフレーム 43..47 が線形のつなぎ。
    fn tiny_span_phrase() -> Phrase {
        phrase(vec![drawn(
            note(2400, 19200),
            &[
                &[(4800, 5.0), (5040, 15.0)],
                &[(5280, 0.0), (6000, 20.0)],
                &[(10081, 5.0), (10200, 15.0)],
                &[(11400, 0.0), (11640, 10.0)],
            ],
        )])
    }

    fn bits(value: Option<Cents>) -> Option<u64> {
        value.map(|cents| cents.0.to_bits())
    }

    /// `target_pitch_curve_window`・核・全体の長さの `pitch_shift_curve_in` の値が、参照の全体の長さの結果の同じフレームとビット単位で同じ。
    fn assert_window_matches_reference(
        phrase: &Phrase,
        frames: &AnalysisFrames,
        range: SourceRange,
    ) {
        let reference = reference_pitch_shift_curve_in(phrase, frames, range);
        let hop = u64::from(HOP);
        let start = (range.start.0.div_ceil(hop) as usize).min(frames.len());
        let end = (range.end.0.div_ceil(hop) as usize).clamp(start, frames.len());
        let window = target_pitch_curve_window(phrase, frames, range);
        assert_eq!(window.first, start, "{range:?}");
        assert_eq!(window.values.len(), end - start, "{range:?}");
        for (offset, value) in window.values.iter().enumerate() {
            let frame = start + offset;
            let expected = frames.f0()[frame].map(|f0| Cents(f0.0 + reference[frame]));
            assert_eq!(bits(*value), bits(expected), "{range:?} frame {frame}");
        }
        // 全体の長さの `pitch_shift_curve_in` (レンダラーが使う。 窓を全体にして核を通る) も参照と同じ
        let whole = pitch_shift_curve_in(phrase, frames, range);
        assert_eq!(whole.len(), reference.len(), "{range:?}");
        for (frame, (actual, expected)) in whole.iter().zip(&reference).enumerate() {
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "{range:?} whole frame {frame}"
            );
        }
        let core = pitch_shift_curve_window(phrase, frames, range, start..end);
        assert_eq!(core.len(), end - start);
        for (offset, shift) in core.iter().enumerate() {
            assert_eq!(
                shift.to_bits(),
                reference[start + offset].to_bits(),
                "{range:?} core frame {}",
                start + offset
            );
        }
    }

    #[test]
    fn window_matches_the_whole_length_curve() {
        let frames = wobbling_frames(100);
        let two_notes = two_note_phrase();
        let three_spans = three_span_phrase();
        // (a) 範囲が音符の全体とのりしろ (20 ms = 960 サンプル)
        // (b) 範囲の最初と最後のフレーム (窓の端の 2 フレームを個別に比べる)
        let range = source_range(1440, 20160);
        assert_window_matches_reference(&two_notes, &frames, range);
        let window = target_pitch_curve_window(&two_notes, &frames, range);
        let reference = reference_pitch_shift_curve_in(&two_notes, &frames, range);
        for (offset, frame) in [(0, 6), (window.values.len() - 1, 83)] {
            assert_eq!(window.first + offset, frame);
            let expected = frames.f0()[frame].map(|f0| Cents(f0.0 + reference[frame]));
            assert_eq!(bits(window.values[offset]), bits(expected), "frame {frame}");
        }
        // (c) 描いた区間の端が範囲の端から 30 ms 以内 (終わりの端 18600 と 19080、始まりの端 4800 と 4320)
        assert_window_matches_reference(&two_notes, &frames, source_range(1440, 19080));
        assert_window_matches_reference(&two_notes, &frames, source_range(4320, 20160));
        // (d) 範囲が音源の終わりで切られる (フレーム 70 = 16800)
        let short = wobbling_frames(70);
        assert_window_matches_reference(&two_notes, &short, source_range(1440, 20160));
        // (e) 範囲が音符より狭い。 区間の両端 (4800 と 7200) が範囲の外
        assert_window_matches_reference(&three_spans, &frames, source_range(5400, 6600));
        // (f) 範囲が区間の手前で終わり、区間の端の外側の有声のフレームが範囲の外に続く。
        // 3840..4560 の区間 A が、窓の外のフレーム 19 を持つ
        assert_window_matches_reference(&three_spans, &frames, source_range(3000, 4500));
        // 範囲が B と C の間の線形のつなぎの途中から始まり、つなぎのフレーム (31..34) が窓の外にある
        assert_window_matches_reference(&three_spans, &frames, source_range(7500, 8200));
        // (f) S0 の手前のフレーム 19..21 (窓の外) のうち 20・21 は区間 X0 に含まれ、S0 のつなぎはそこで止まって窓の中のフレーム 18 へ延びない
        let tiny = tiny_span_phrase();
        assert_window_matches_reference(&tiny, &frames, source_range(3000, 4500));
        // (f) Y1 の手前のフレーム 43..47 (窓の外) は線形のつなぎに入り、Y1 のつなぎはそこで止まって窓の中のフレーム 42 へ延びない
        assert_window_matches_reference(&tiny, &frames, source_range(8000, 10200));
    }

    #[test]
    fn window_matches_the_reference_for_every_range_edge() {
        let times = [2400, 19200, 3840, 4560, 4800, 7200, 8400, 9600];
        sweep_range_edges(&three_span_phrase(), &times);
        let times = [
            2400, 19200, 4800, 5040, 5280, 6000, 10081, 10200, 11400, 11640,
        ];
        sweep_range_edges(&tiny_span_phrase(), &times);
    }

    /// `times` の前後 30 ms + 3 フレームの、hop の倍数とその前後 1 サンプルの組すべてを範囲にして比べる。
    fn sweep_range_edges(phrase: &Phrase, times: &[i64]) {
        let frames = wobbling_frames(100);
        let hop = i64::from(HOP);
        let reach = 30 * i64::from(RATE) / 1000 + 3 * hop;
        let mut edges = BTreeSet::new();
        // 音符の端と、各区間の最初と最後の点の時刻
        for &time in times {
            for frame in (time - reach).div_euclid(hop)..=(time + reach).div_euclid(hop) + 1 {
                for sample in [frame * hop - 1, frame * hop, frame * hop + 1] {
                    if (time - reach..=time + reach).contains(&sample) && sample >= 0 {
                        edges.insert(sample as u64);
                    }
                }
            }
        }
        let edges: Vec<u64> = edges.into_iter().collect();
        let mut checked = 0;
        for (index, &start) in edges.iter().enumerate() {
            for &end in &edges[index + 1..] {
                assert_window_matches_reference(phrase, &frames, source_range(start, end));
                checked += 1;
            }
        }
        assert!(checked > 10_000, "{checked}");
    }

    #[test]
    fn whole_window_matches_the_reference() {
        let frames = wobbling_frames(100);
        for phrase in [two_note_phrase(), three_span_phrase(), tiny_span_phrase()] {
            let ranges = [
                whole(&frames),
                source_range(1440, 20160),
                source_range(5400, 6600),
                source_range(7500, 8200),
                source_range(3000, 4500),
                source_range(8000, 10200),
                source_range(0, 0),
            ];
            for range in ranges {
                assert_same_bits(
                    &pitch_shift_curve_in(&phrase, &frames, range),
                    &reference_pitch_shift_curve_in(&phrase, &frames, range),
                );
            }
            assert_same_bits(
                &pitch_shift_curve(&phrase, &frames),
                &reference_pitch_shift_curve_in(&phrase, &frames, whole(&frames)),
            );
        }
    }

    /// 窓で計算したときの、値の数と、作業用の配列の長さの最大。
    fn window_len_and_work_len(
        phrase: &Phrase,
        frames: &AnalysisFrames,
        range: SourceRange,
    ) -> (usize, usize) {
        MAX_WORK_LEN.with(|max| max.set(0));
        let window = target_pitch_curve_window(phrase, frames, range);
        (window.values.len(), MAX_WORK_LEN.with(std::cell::Cell::get))
    }

    #[test]
    fn window_allocates_in_proportion_to_the_range() {
        // 範囲は 4800 サンプル (0.1 秒) = 20 フレーム。 曲の長さ (40 フレームと 60 秒 = 12000 フレーム) に依らない
        let phrase_in_range = phrase(vec![drawn(
            note(2400, 7200),
            &[&[(3600, 10.0), (6000, -10.0)]],
        )]);
        let narrow = phrase(vec![drawn(
            note(2400, 19200),
            &[&[(5000, 10.0), (9000, -10.0)]],
        )]);
        for len in [40, 12_000] {
            let frames = frames_with(len, 0..len, 0..len, |_| (6000.0, 0.0));
            // 範囲が音符の全体
            let (values, work) =
                window_len_and_work_len(&phrase_in_range, &frames, source_range(2400, 7200));
            assert_eq!(values, 20, "len {len}");
            assert!((1..=20).contains(&work), "len {len}: work {work}");
            // 範囲が音符より狭い (音符は 70 フレーム、範囲は 20..40)
            let (values, work) =
                window_len_and_work_len(&narrow, &frames, source_range(4800, 9600));
            assert_eq!(values, 20, "len {len}");
            assert!((1..=20).contains(&work), "len {len}: work {work}");
        }
    }
}
