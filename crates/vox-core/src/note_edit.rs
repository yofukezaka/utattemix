//! 音符の分割・結合・始まりの移動・無音化・解析値に戻す編集と、描いたカーブの置き換え。
//! 音符とフレーズを編集する関数だけを置く。
//!
//! 分割・結合・始まりの移動・無音化とカーブの置き換えは、音符とフレーズを組み直して新しい解析結果を返す。
//! 変わらないフレーズは `Arc` を共有し、結果が元と変わらないときは `None`。 `reset_to_analysis` と `clear_manual_edits` は
//! 1 つの音符をその場で変えるだけで、変わったかどうかの判定 (と `Arc` の共有) は呼び出し元の `replace_notes` が行う。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use vox_model::{
    Cents, CurveOverride, CurveSpan, Note, NoteId, OutputSpan, Phrase, SourceFrame, SourceRange,
    VocalAnalysis,
};

use crate::analysis_result::base_timing;
use crate::command::{NOTE_CENTER_RANGE_CENTS, count_note_id_visit};
use crate::pitch_correction::clear_correction;

/// 書く手の値を識別子で引けるようにする。 長さ 0 の値か同じ識別子の重複があれば `None`。
fn timing_map(timings: &[(NoteId, OutputSpan)]) -> Option<HashMap<NoteId, OutputSpan>> {
    let mut values = HashMap::with_capacity(timings.len());
    for &(id, span) in timings {
        if span.len.0 == 0 || values.insert(id, span).is_some() {
            return None;
        }
    }
    Some(values)
}

/// 書く自動の値を識別子で引けるようにする。 長さ 0 の値か同じ識別子の重複があれば `None`。
fn quantize_map(
    quantizes: &[(NoteId, Option<OutputSpan>)],
) -> Option<HashMap<NoteId, Option<OutputSpan>>> {
    let mut values = HashMap::with_capacity(quantizes.len());
    for &(id, span) in quantizes {
        let empty = span.is_some_and(|span| span.len.0 == 0);
        if empty || values.insert(id, span).is_some() {
            return None;
        }
    }
    Some(values)
}

/// 触らない音符の `timing.quantize` を `settled` の値にする (`None` は自動の値なし)。 長さ 0 の値、同じ識別子の
/// 重複、`phrases` にない音符、`touched` の音符、自動の値を持たない音符への値があれば `None`。 値を書かない
/// フレーズは `Arc` を共有したままにする。
fn settle_untouched(
    phrases: &mut [Arc<Phrase>],
    settled: &[(NoteId, Option<OutputSpan>)],
    touched: &HashSet<NoteId>,
) -> Option<()> {
    let mut values = quantize_map(settled)?;
    if values.keys().any(|id| touched.contains(id)) {
        return None;
    }
    for phrase in phrases {
        if !phrase
            .notes()
            .iter()
            .any(|note| values.contains_key(&note.id))
        {
            continue;
        }
        let mut notes = phrase.notes().to_vec();
        for note in &mut notes {
            if let Some(value) = values.remove(&note.id) {
                note.timing.quantize?;
                note.timing.quantize = value;
            }
        }
        *phrase = Arc::new(Phrase::new(notes)?);
    }
    values.is_empty().then_some(())
}

/// 音符 `note` を元音源時刻 `at` で 2 つに分けた解析結果。
///
/// `timings` は、できた 2 つの音符の `timing.manual` に書く値 (前、後ろの順)。
/// `quantizes` は、できた 2 つの音符の `timing.quantize` に書く値 (前、後ろの順。 内側の `None` は自動の値なし)。
/// `settled` は、触らない音符の `timing.quantize` に書く値 (`settle_untouched`。 触る音符は `note` と後ろの音符)。
/// ない音符、`src.start` < `at` < `src.end` でない `at`、長さ 0 の値は `None`。 `timings` を渡さないときは
/// `timing.manual` を持つ音符も、`quantizes` を渡さないときは `timing.quantize` を持つ音符も `None`。
/// 前の音符は元の識別子、後ろの音符は `next_note_id` の識別子 (`next_note_id` は 1 進む)。
pub(crate) fn split_note(
    analysis: &VocalAnalysis,
    note: NoteId,
    at: SourceFrame,
    timings: Option<[OutputSpan; 2]>,
    quantizes: Option<[Option<OutputSpan>; 2]>,
    settled: &[(NoteId, Option<OutputSpan>)],
) -> Option<VocalAnalysis> {
    let (phrase_index, note_index) = find_note(analysis, note)?;
    let phrase = &analysis.phrases[phrase_index];
    let original = &phrase.notes()[note_index];
    if original.src.start >= at || at >= original.src.end {
        return None;
    }
    let refused = match timings {
        Some(spans) => spans.iter().any(|span| span.len.0 == 0),
        None => original.timing.manual.is_some(),
    };
    let refused_quantizes = match quantizes {
        Some(spans) => spans.iter().flatten().any(|span| span.len.0 == 0),
        None => original.timing.quantize.is_some(),
    };
    if refused || refused_quantizes {
        return None;
    }
    let [front_quantize, back_quantize] = quantizes.unwrap_or_default();
    let (front_curve, back_curve) = split_curve(original.curve_override.as_ref(), at);

    let front_src = SourceRange {
        start: original.src.start,
        end: at,
    };
    let back_src = SourceRange {
        start: at,
        end: original.src.end,
    };
    let mut front = original.clone();
    front.src = front_src;
    front.timing.base = base_timing(front_src);
    front.timing.manual = timings.map(|[front, _]| front);
    front.timing.quantize = front_quantize;
    front.curve_override = rebuild_curve(front_curve, front_src)?;
    front.boundaries_edited = true;
    // どちらも元の音符の印を引き継ぐ。 引き継いだ後に不変条件を満たさなければ外れる (カーブを持たない側など)
    front.settle_correction_hold();
    let mut back = original.clone();
    back.id = analysis.next_note_id;
    back.src = back_src;
    back.timing.base = base_timing(back_src);
    back.timing.manual = timings.map(|[_, back]| back);
    back.timing.quantize = back_quantize;
    back.curve_override = rebuild_curve(back_curve, back_src)?;
    back.boundaries_edited = true;
    back.settle_correction_hold();

    let mut notes = phrase.notes().to_vec();
    notes.splice(note_index..=note_index, [front, back]);
    let mut phrases = analysis.phrases.clone();
    phrases[phrase_index] = Arc::new(Phrase::new(notes)?);
    let touched = HashSet::from([note, analysis.next_note_id]);
    settle_untouched(&mut phrases, settled, &touched)?;
    Some(VocalAnalysis {
        phrases,
        next_note_id: NoteId(analysis.next_note_id.0.checked_add(1)?),
        ..analysis.clone()
    })
}

/// 音符 `note` の始まりを元音源時刻 `at` に動かした解析結果。
///
/// 触る音符は、`note` と、つながった前の音符 (トラックの中で、フレーズをまたいですぐ前にあり、`src.end` が `note` の
/// `src.start` と等しい音符)。 `note` の `src.start` と前の音符の `src.end` を `at` にする。
/// `timings` は、触る音符の `timing.manual` に書く値。 `quantizes` は、触る音符の `timing.quantize` に書く値
/// (`None` は自動の値なし)。 `settled` は、触らない音符の `timing.quantize` に書く値 (`settle_untouched`)。
/// ない音符、今の始まりと同じか `note` の `src.end` 以後の `at`、つながった前の音符の `src.start` 以前の `at`、
/// 間のある前の音符の `src.end` より前の `at`、長さ 0 の値、同じ識別子の重複、触らない音符の値、手の値か
/// 自動の値を持つ触る音符に、その層の値がないときは `None`。
/// 変わらないフレーズは `Arc` を共有し、フレーズは分け直さない。
pub(crate) fn move_note_start(
    analysis: &VocalAnalysis,
    note: NoteId,
    at: SourceFrame,
    timings: &[(NoteId, OutputSpan)],
    quantizes: &[(NoteId, Option<OutputSpan>)],
    settled: &[(NoteId, Option<OutputSpan>)],
) -> Option<VocalAnalysis> {
    let mut values = timing_map(timings)?;
    let mut quantizes = quantize_map(quantizes)?;
    let (phrase_index, note_index) = find_note(analysis, note)?;
    let target = &analysis.phrases[phrase_index].notes()[note_index];
    if at == target.src.start || at >= target.src.end {
        return None;
    }

    // トラックの中ですぐ前の音符。 フレーズの先頭なら、前のフレーズの末尾
    let previous = match note_index.checked_sub(1) {
        Some(index) => Some((phrase_index, index)),
        None => phrase_index
            .checked_sub(1)
            .map(|index| (index, analysis.phrases[index].notes().len() - 1)),
    };
    let mut joined = None;
    if let Some((previous_phrase, previous_note)) = previous {
        let previous = &analysis.phrases[previous_phrase].notes()[previous_note];
        if previous.src.end == target.src.start {
            if at <= previous.src.start {
                return None;
            }
            joined = Some((previous_phrase, previous_note, previous));
        } else if at < previous.src.end {
            return None;
        }
    }

    // 後ろへ動かすと押した音符のカーブの `at` より前が、前へ動かすと前の音符のカーブの `at` 以後が、`src` から外れる。
    // 広がる側には点がないので、切る向きを分けなくてよい
    let src = SourceRange {
        start: at,
        end: target.src.end,
    };
    let curve = split_curve(target.curve_override.as_ref(), at).1;
    // 同じフレーズの 2 つの音符は、重なる途中の状態を作らないように、両方を置き換えてから組み直す
    let mut notes = analysis.phrases[phrase_index].notes().to_vec();
    notes[note_index] = with_new_bounds(
        target,
        src,
        curve,
        values.remove(&target.id),
        quantizes.remove(&target.id),
    )?;
    let mut phrases = analysis.phrases.clone();
    if let Some((previous_phrase, previous_note, previous)) = joined {
        let src = SourceRange {
            start: previous.src.start,
            end: at,
        };
        let curve = split_curve(previous.curve_override.as_ref(), at).0;
        let shortened = with_new_bounds(
            previous,
            src,
            curve,
            values.remove(&previous.id),
            quantizes.remove(&previous.id),
        )?;
        if previous_phrase == phrase_index {
            notes[previous_note] = shortened;
        } else {
            let mut previous_notes = analysis.phrases[previous_phrase].notes().to_vec();
            previous_notes[previous_note] = shortened;
            phrases[previous_phrase] = Arc::new(Phrase::new(previous_notes)?);
        }
    }
    // 値が残るのは、触らない音符に渡したとき
    if !values.is_empty() || !quantizes.is_empty() {
        return None;
    }
    phrases[phrase_index] = Arc::new(Phrase::new(notes)?);
    let touched = std::iter::once(note)
        .chain(joined.map(|(_, _, previous)| previous.id))
        .collect();
    settle_untouched(&mut phrases, settled, &touched)?;
    Some(VocalAnalysis {
        phrases,
        ..analysis.clone()
    })
}

/// `note` の元音源の範囲を `src` にした音符。 `curve` は `src` の中に残る描いたカーブの区間、`manual` は
/// `timing.manual` に書く値、`quantize` は `timing.quantize` に書く値 (外側の `None` は決めていない、内側の `None`
/// は自動の値なし)。 手の値か自動の値を持つ音符に、その層の値がなければ `None`。
fn with_new_bounds(
    note: &Note,
    src: SourceRange,
    curve: Vec<CurvePoints>,
    manual: Option<OutputSpan>,
    quantize: Option<Option<OutputSpan>>,
) -> Option<Note> {
    if manual.is_none() && note.timing.manual.is_some() {
        return None;
    }
    if quantize.is_none() && note.timing.quantize.is_some() {
        return None;
    }
    let mut note = note.clone();
    note.src = src;
    note.timing.base = base_timing(src);
    note.timing.manual = manual;
    note.timing.quantize = quantize.flatten();
    note.curve_override = rebuild_curve(curve, src)?;
    note.boundaries_edited = true;
    // カーブがすべて消えて手で直した値がなくなったら、補正の保留の印を外す
    note.settle_correction_hold();
    Some(note)
}

/// 描いたカーブの両端のつなぎの幅 (ミリ秒)。
const CURVE_BLEND_MILLIS: u64 = 30;

/// 音符 `note` の描いたカーブの一部を、`points` (元音源時刻と音高の絶対値 (セント)) で置き換えた解析結果。
///
/// `src` の外の点を捨て、元音源時刻の順に並べる (同じ時刻は後の点を残す)。 各点の音高は音符の解析値から上下
/// `NOTE_CENTER_RANGE_CENTS` に寄せ、有効な中心音高からの相対値にする。 新しい区間の前後 30 ms を取り除く範囲とし、
/// 音符と、接する前後の音符の描いたカーブから、その範囲の点を取り除く (範囲をまたぐ区間は切る)。
///
/// ない音符、有限でない値を含む列、`src` の中の点が 2 つ未満、結果が元と変わらないときは `None`。
/// 変わらないフレーズは `Arc` を共有する。 `sample_rate` は音源のサンプルレート (Hz)。
pub(crate) fn draw_note_curve(
    analysis: &VocalAnalysis,
    note: NoteId,
    points: &[(SourceFrame, Cents)],
    sample_rate: u32,
) -> Option<VocalAnalysis> {
    if points.iter().any(|(_, cents)| !cents.0.is_finite()) {
        return None;
    }
    let (phrase_index, note_index) = find_note(analysis, note)?;
    let target = &analysis.phrases[phrase_index].notes()[note_index];

    // `src` の中の点を、元音源時刻の順に、同じ時刻は後の点で
    let mut by_frame = BTreeMap::new();
    for &(frame, cents) in points {
        if target.src.start <= frame && frame < target.src.end {
            by_frame.insert(frame, cents);
        }
    }
    let center = target.effective_center().0;
    let base = target.center.base.0;
    let new_span: CurvePoints = by_frame
        .into_iter()
        .map(|(frame, cents)| {
            let clamped = cents.0.clamp(
                base - NOTE_CENTER_RANGE_CENTS,
                base + NOTE_CENTER_RANGE_CENTS,
            );
            (frame, Cents(clamped - center))
        })
        .collect();
    let first = new_span.first()?.0;
    let last = new_span.last()?.0;
    let new_span = CurveSpan::new(new_span)?;

    // 取り除く範囲 [first − 30 ms, last + 30 ms]
    let blend = u64::from(sample_rate) * CURVE_BLEND_MILLIS / 1000;
    let removed_start = SourceFrame(first.0.saturating_sub(blend));
    let removed_end = SourceFrame(last.0.saturating_add(blend));
    let after_removed = SourceFrame(removed_end.0.checked_add(1)?);

    // 音符と、接する前後の音符 (フレーズをまたいで平らに並べた列の前後)
    let flat: Vec<(usize, usize)> = analysis
        .phrases
        .iter()
        .enumerate()
        .flat_map(|(phrase_index, phrase)| {
            (0..phrase.notes().len()).map(move |note_index| (phrase_index, note_index))
        })
        .collect();
    let note_at = |&(phrase_index, note_index): &(usize, usize)| -> &Note {
        &analysis.phrases[phrase_index].notes()[note_index]
    };
    let flat_index = flat
        .iter()
        .position(|&at| at == (phrase_index, note_index))?;
    let previous = flat_index
        .checked_sub(1)
        .filter(|&index| note_at(&flat[index]).src.end == target.src.start);
    let next = Some(flat_index + 1)
        .filter(|&index| index < flat.len() && note_at(&flat[index]).src.start == target.src.end);

    let mut edited: Vec<(usize, usize, Option<CurveOverride>)> = Vec::new();
    for index in [previous, Some(flat_index), next].into_iter().flatten() {
        let (phrase_index, note_index) = flat[index];
        let current = &analysis.phrases[phrase_index].notes()[note_index];
        let mut spans = split_curve(current.curve_override.as_ref(), removed_start).0;
        let mut back = split_curve(current.curve_override.as_ref(), after_removed).1;
        if index == flat_index {
            spans.push(new_span.points().to_vec());
        }
        spans.append(&mut back);
        edited.push((phrase_index, note_index, rebuild_curve(spans, current.src)?));
    }

    // 描いたカーブが変わる音符だけ残し、その音符を含むフレーズだけ作り直す (ほかは `Arc` を共有する)
    edited.retain(|(phrase_index, note_index, curve)| {
        analysis.phrases[*phrase_index].notes()[*note_index].curve_override != *curve
    });
    let mut phrases = analysis.phrases.clone();
    let changed = !edited.is_empty();
    let touched: BTreeSet<usize> = edited
        .iter()
        .map(|(phrase_index, _, _)| *phrase_index)
        .collect();
    for phrase_index in touched {
        let mut notes = phrases[phrase_index].notes().to_vec();
        for (_, note_index, curve) in edited.iter().filter(|(index, _, _)| *index == phrase_index) {
            notes[*note_index].curve_override = curve.clone();
            // 接する音符のカーブが切られて手で直した値がなくなったら、補正の保留の印を外す
            notes[*note_index].settle_correction_hold();
        }
        phrases[phrase_index] = Arc::new(Phrase::new(notes)?);
    }
    changed.then(|| VocalAnalysis {
        phrases,
        ..analysis.clone()
    })
}

/// 上書き (手で直した値を消して補正し直す操作) で消す値を `note` から消す。 中心音高の手動値と補正の値・保留の印、
/// 揺れ・ふらつきの倍率、描いたカーブ、開始位置と長さの手の値を消す。 無音、開始位置と長さの自動の値、元音源の範囲、
/// 境界の印、音量は変えない。
pub(crate) fn clear_manual_edits(note: &mut Note) {
    clear_correction(note);
    note.center.manual = None;
    note.modulation_scale.manual = None;
    note.drift_scale.manual = None;
    note.curve_override = None;
    note.timing.manual = None;
}

/// `note` を解析した値に戻す。 `clear_manual_edits` が消す値に加えて、無音と、開始位置と長さの自動の値を消す。
/// 元音源の範囲、境界の印、音量は変えない。
pub(crate) fn reset_to_analysis(note: &mut Note) {
    clear_manual_edits(note);
    note.muted = false;
    note.timing.quantize = None;
}

/// `notes` の音符の自動の値 (`timing.quantize`) を消したフレーズの列。 消す値のないフレーズは `Arc` を共有する。
pub(crate) fn without_quantizes(
    phrases: &[Arc<Phrase>],
    notes: &HashSet<NoteId>,
) -> Vec<Arc<Phrase>> {
    phrases
        .iter()
        .map(|phrase| {
            let clears = |note: &Note| notes.contains(&note.id) && note.timing.quantize.is_some();
            if !phrase.notes().iter().any(clears) {
                return Arc::clone(phrase);
            }
            let mut edited = phrase.notes().to_vec();
            for note in edited.iter_mut().filter(|note| notes.contains(&note.id)) {
                note.timing.quantize = None;
            }
            let rebuilt = Phrase::new(edited)
                .expect("音符の元音源の範囲は変えないので、フレーズの条件を満たす");
            Arc::new(rebuilt)
        })
        .collect()
}

/// `note` を含むフレーズの番号と、フレーズの中での音符の番号。
fn find_note(analysis: &VocalAnalysis, note: NoteId) -> Option<(usize, usize)> {
    analysis
        .phrases
        .iter()
        .enumerate()
        .find_map(|(phrase_index, phrase)| {
            phrase
                .notes()
                .iter()
                .position(|candidate| candidate.id == note)
                .map(|note_index| (phrase_index, note_index))
        })
}

/// 描いたカーブの区間 (点は (元音源時刻, 相対値))。
type CurvePoints = Vec<(SourceFrame, Cents)>;

/// 描いたカーブを `at` で、前 (`at` より前の点) と後ろ (`at` 以後の点) の区間に分ける。
///
/// `at` をまたぐ区間は、`at` − 1 と `at` の位置に、またぐ 2 点の間の線形補間の値の点を加えて切る
/// (その位置にすでに点があれば加えない)。 点が 1 つになる側の区間は捨てる。
fn split_curve(
    curve: Option<&CurveOverride>,
    at: SourceFrame,
) -> (Vec<CurvePoints>, Vec<CurvePoints>) {
    let mut front = Vec::new();
    let mut back = Vec::new();
    let Some(curve) = curve else {
        return (front, back);
    };
    for span in curve.spans() {
        let points = span.points();
        let split = points.partition_point(|(frame, _)| *frame < at);
        let mut front_points: CurvePoints = points[..split].to_vec();
        let mut back_points: CurvePoints = points[split..].to_vec();
        if let (Some(&(before_frame, before_value)), Some(&(after_frame, after_value))) =
            (front_points.last(), back_points.first())
        {
            // `at` をまたぐ区間。 またぐ 2 点の間を線形補間した値の点を、切った位置に加える
            let interpolate = |frame: SourceFrame| {
                let ratio =
                    (frame.0 - before_frame.0) as f64 / (after_frame.0 - before_frame.0) as f64;
                Cents(before_value.0 + (after_value.0 - before_value.0) * ratio)
            };
            let last_before_at = SourceFrame(at.0 - 1);
            if before_frame < last_before_at {
                front_points.push((last_before_at, interpolate(last_before_at)));
            }
            if at < after_frame {
                back_points.insert(0, (at, interpolate(at)));
            }
        }
        // 点が 1 つの側は区間にならず、`None` で捨てる
        if CurveSpan::new(front_points.clone()).is_some() {
            front.push(front_points);
        }
        if CurveSpan::new(back_points.clone()).is_some() {
            back.push(back_points);
        }
    }
    (front, back)
}

/// 区間の点の列から、音符 (`src`) に載せる描いたカーブを作る。 区間がなければ `Some(None)`。
/// 区間があるのにカーブを作れなければ (起きない) `None`。
fn rebuild_curve(spans: Vec<CurvePoints>, src: SourceRange) -> Option<Option<CurveOverride>> {
    if spans.is_empty() {
        return Some(None);
    }
    let spans = spans
        .into_iter()
        .map(CurveSpan::new)
        .collect::<Option<Vec<_>>>()?;
    CurveOverride::new(spans, src).map(Some)
}

/// `notes` の中の、接して並ぶ音符の列を 1 つずつにまとめた解析結果。
///
/// 列は `merge_runs` のもの。 `timings` は (列の先頭の音符の識別子、まとめた音符の `timing.manual` に書く値)。
/// 先頭の識別子が `timings` にある列は丸ごとまとめ、ない列は `timing.manual` を持つ音符で切って、残りの 2 つ以上の
/// 列をまとめる。
/// `quantizes` は (まとめる範囲の先頭の音符の識別子、まとめた音符の `timing.quantize` に書く値)。 `None` は自動の値
/// なし。 範囲のどれかの音符が自動の値を持つのに値がなければ、全体が `None`。
/// まとめる列がない、長さ 0 の値、同じ識別子の重複、`timings` に列の先頭でない識別子の値があるとき、`quantizes` に
/// まとめる範囲の先頭でない識別子の値があるときは `None`。
/// `settled` は、触らない音符の `timing.quantize` に書く値 (`settle_untouched`。 触る音符はまとめる範囲の音符)。
/// まとめた音符は先頭の音符の識別子と値を持つ (`confidence` は `src` の長さの重みの平均、`tags` は和集合)。
/// 列が複数のフレーズにまたがるとき、またがったフレーズは 1 つになる。
pub(crate) fn merge_notes(
    analysis: &VocalAnalysis,
    notes: &HashSet<NoteId>,
    timings: &[(NoteId, OutputSpan)],
    quantizes: &[(NoteId, Option<OutputSpan>)],
    settled: &[(NoteId, Option<OutputSpan>)],
) -> Option<VocalAnalysis> {
    let mut values = timing_map(timings)?;
    let mut quantizes = quantize_map(quantizes)?;
    let flat = flat_notes(analysis);

    // まとめる範囲 (`flat` の範囲) と、書く値
    let mut groups: Vec<(Range<usize>, Option<OutputSpan>)> = Vec::new();
    let runs = merge_runs(analysis, notes);
    let mut next_run = runs.iter().peekable();
    for (index, (_, note)) in flat.iter().enumerate() {
        let head = next_run.next_if(|run| {
            count_note_id_visit();
            run[0] == note.id
        });
        let Some(run) = head else {
            continue;
        };
        let range = index..index + run.len();
        count_note_id_visit();
        if let Some(value) = values.remove(&note.id) {
            groups.push((range, Some(value)));
            continue;
        }
        let mut start = index;
        for piece in flat[range].split(|(_, member)| member.timing.manual.is_some()) {
            if piece.len() >= 2 {
                groups.push((start..start + piece.len(), None));
            }
            start += piece.len() + 1;
        }
    }
    // 値が残るのは、列の先頭でない識別子に渡したとき
    if !values.is_empty() || groups.is_empty() {
        return None;
    }
    // まとめる範囲ごとの、まとめた音符の自動の値
    let mut group_quantizes = Vec::with_capacity(groups.len());
    for (range, _) in &groups {
        let members = &flat[range.clone()];
        let quantize = quantizes.remove(&members[0].1.id);
        if quantize.is_none()
            && members
                .iter()
                .any(|(_, note)| note.timing.quantize.is_some())
        {
            return None;
        }
        group_quantizes.push(quantize.flatten());
    }
    if !quantizes.is_empty() {
        return None;
    }

    // フレーズごとの新しい音符の列。 まとめた音符は列の先頭の音符の位置に置く
    let mut new_notes: Vec<Vec<Note>> = vec![Vec::new(); analysis.phrases.len()];
    let mut changed = vec![false; analysis.phrases.len()];
    // 列が次のフレーズへまたがるフレーズは、次のフレーズと 1 つにする
    let mut joined_with_next = vec![false; analysis.phrases.len()];
    let mut next_group = groups.iter().zip(group_quantizes).peekable();
    let mut index = 0;
    while index < flat.len() {
        let (phrase_index, note) = flat[index];
        let group = next_group.next_if(|((range, _), _)| range.start == index);
        if let Some(((range, value), quantize)) = group {
            let members: Vec<&Note> = flat[range.clone()].iter().map(|(_, n)| *n).collect();
            let mut merged = merged_note(&members);
            // 値を渡さない範囲の音符は、どれも手の値を持たない
            merged.timing.manual = *value;
            merged.timing.quantize = quantize;
            new_notes[phrase_index].push(merged);
            let last_phrase = flat[range.end - 1].0;
            for phrase in phrase_index..=last_phrase {
                changed[phrase] = true;
                if phrase < last_phrase {
                    joined_with_next[phrase] = true;
                }
            }
            index = range.end;
            continue;
        }
        new_notes[phrase_index].push(note.clone());
        index += 1;
    }

    let mut phrases = Vec::new();
    let mut phrase_index = 0;
    while phrase_index < analysis.phrases.len() {
        let first = phrase_index;
        let mut group_notes = std::mem::take(&mut new_notes[first]);
        let mut group_changed = changed[first];
        while joined_with_next[phrase_index] {
            phrase_index += 1;
            group_notes.append(&mut new_notes[phrase_index]);
            group_changed |= changed[phrase_index];
        }
        phrase_index += 1;
        if group_changed {
            phrases.push(Arc::new(Phrase::new(group_notes)?));
        } else {
            phrases.push(Arc::clone(&analysis.phrases[first]));
        }
    }
    let touched = groups
        .iter()
        .flat_map(|(range, _)| &flat[range.clone()])
        .map(|(_, note)| note.id)
        .collect();
    settle_untouched(&mut phrases, settled, &touched)?;
    Some(VocalAnalysis {
        phrases,
        ..analysis.clone()
    })
}

/// 接して並ぶ音符の列 (2 つ以上) を 1 つにまとめた音符。 先頭の音符の識別子と値を持つ。 `timing.manual` と
/// `timing.quantize` は呼び出し元が書く。
fn merged_note(members: &[&Note]) -> Note {
    let head = members[0];
    let src = SourceRange {
        start: head.src.start,
        end: members[members.len() - 1].src.end,
    };
    let total_len: f64 = members.iter().map(|note| note.src.len().0 as f64).sum();
    let weighted: f64 = members
        .iter()
        .map(|note| note.confidence * note.src.len().0 as f64)
        .sum();
    let tags: BTreeSet<_> = members
        .iter()
        .flat_map(|note| note.tags.iter().copied())
        .collect();
    let mut merged = head.clone();
    merged.src = src;
    merged.timing.base = base_timing(src);
    merged.confidence = weighted / total_len;
    merged.tags = tags;
    merged.boundaries_edited = true;
    // `center` を引き継ぐ先頭の音符の印を引き継ぐ。 引き継いだ後に不変条件を満たさなければ外れる
    merged.settle_correction_hold();
    merged
}

/// 結合でまとめる音符の列。 トラックの中で間にほかの音符がなく、前の音符の `src.end` が次の音符の `src.start` と
/// 等しい、すべて `notes` に含まれる 2 つ以上の音符の続き。 `timing.manual` を持つ音符では切らない。
/// 列は前から順で、列の中の識別子も前から順。
pub(crate) fn merge_runs(analysis: &VocalAnalysis, notes: &HashSet<NoteId>) -> Vec<Vec<NoteId>> {
    let flat = flat_notes(analysis);
    let selected = |note: &Note| {
        count_note_id_visit();
        notes.contains(&note.id)
    };

    let mut runs = Vec::new();
    let mut start = 0;
    while start < flat.len() {
        let mut end = start + 1;
        if selected(flat[start].1) {
            while end < flat.len()
                && selected(flat[end].1)
                && flat[end - 1].1.src.end == flat[end].1.src.start
            {
                end += 1;
            }
        }
        if end - start >= 2 {
            runs.push(flat[start..end].iter().map(|(_, note)| note.id).collect());
        }
        start = end;
    }
    runs
}

/// フレーズの番号付きで、全音符を元音源時刻の順に並べる。
fn flat_notes(analysis: &VocalAnalysis) -> Vec<(usize, &Note)> {
    analysis
        .phrases
        .iter()
        .enumerate()
        .flat_map(|(phrase_index, phrase)| {
            phrase.notes().iter().map(move |note| (phrase_index, note))
        })
        .collect()
}

/// `notes` の音符の `muted` を `muted` にした解析結果。 `notes` にない音符は変えない。
/// 変わる音符がなければ `None`。 変わらないフレーズは `Arc` を共有する。
pub(crate) fn set_notes_muted(
    analysis: &VocalAnalysis,
    notes: &HashSet<NoteId>,
    muted: bool,
) -> Option<VocalAnalysis> {
    let mut changed = false;
    let phrases = analysis
        .phrases
        .iter()
        .map(|phrase| {
            let differs = |note: &Note| {
                count_note_id_visit();
                notes.contains(&note.id) && note.muted != muted
            };
            if !phrase.notes().iter().any(differs) {
                return Some(Arc::clone(phrase));
            }
            changed = true;
            let edited = phrase
                .notes()
                .iter()
                .map(|note| {
                    let mut note = note.clone();
                    if differs(&note) {
                        note.muted = muted;
                        // 無音の解除で手で直した値がなくなったら、補正の保留の印を外す
                        note.settle_correction_hold();
                    }
                    note
                })
                .collect();
            Phrase::new(edited).map(Arc::new)
        })
        .collect::<Option<Vec<_>>>()?;
    changed.then(|| VocalAnalysis {
        phrases,
        ..analysis.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use vox_model::{AnalysisHash, FrameCount, Layered, TimingLayers, TrackFrame};

    fn note(id: u64, start: u64, end: u64) -> Note {
        Note {
            id: NoteId(id),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Layered {
                base: Cents(6000.0),
                auto: None,
                manual: None,
            },
            modulation_scale: Layered {
                base: 1.0,
                auto: None,
                manual: None,
            },
            drift_scale: Layered {
                base: 1.0,
                auto: None,
                manual: None,
            },
            gain_db: Layered {
                base: 0.0,
                auto: None,
                manual: None,
            },
            confidence: 0.5,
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

    fn analysis_of(notes: Vec<Note>, next: u64) -> VocalAnalysis {
        let phrase = Phrase::new(notes);
        assert!(phrase.is_some());
        VocalAnalysis {
            frames: AnalysisHash([1; 32]),
            phrases: vec![Arc::new(phrase.unwrap())],
            next_note_id: NoteId(next),
        }
    }

    #[test]
    fn sm1_split_at_an_existing_curve_point_does_not_duplicate_it() {
        let mut target = note(1, 0, 4800);
        let span = CurveSpan::new(vec![
            (SourceFrame(1000), Cents(0.0)),
            (SourceFrame(2000), Cents(10.0)),
            (SourceFrame(3000), Cents(20.0)),
        ]);
        assert!(span.is_some());
        target.curve_override = CurveOverride::new(vec![span.unwrap()], target.src);
        assert!(target.curve_override.is_some());
        let analysis = analysis_of(vec![target], 2);
        let split = split_note(&analysis, NoteId(1), SourceFrame(2000), None, None, &[]);
        assert!(split.is_some());
        let notes = split.unwrap().phrases[0].notes().to_vec();
        assert_eq!(notes.len(), 2);
        let points = |note: &Note| -> Vec<(u64, f64)> {
            note.curve_override.as_ref().map_or_else(Vec::new, |curve| {
                curve.spans()[0]
                    .points()
                    .iter()
                    .map(|(frame, cents)| (frame.0, cents.0))
                    .collect()
            })
        };
        let front = points(&notes[0]);
        let back = points(&notes[1]);
        assert_eq!(front.len(), 2, "{front:?}");
        assert_eq!(front[0], (1000, 0.0));
        assert_eq!(front[1].0, 1999);
        assert!((front[1].1 - 9.99).abs() <= 1e-9, "{front:?}");
        assert_eq!(back, vec![(2000, 10.0), (3000, 20.0)]);
    }

    #[test]
    fn sm5_merged_confidence_is_weighted_by_the_length() {
        let mut first = note(1, 0, 1000);
        first.confidence = 0.2;
        let mut second = note(2, 1000, 4000);
        second.confidence = 0.6;
        let analysis = analysis_of(vec![first, second], 3);
        let merged = merge_notes(
            &analysis,
            &HashSet::from([NoteId(1), NoteId(2)]),
            &[],
            &[],
            &[],
        );
        assert!(merged.is_some());
        let notes = merged.unwrap().phrases[0].notes().to_vec();
        assert_eq!(notes.len(), 1);
        // (0.2 × 1000 + 0.6 × 3000) / 4000 = 0.5
        assert!(
            (notes[0].confidence - 0.5).abs() <= 1e-12,
            "{}",
            notes[0].confidence
        );
    }

    /// 自動の値を持つ音符。
    fn quantized(id: u64, start: u64, end: u64) -> Note {
        let mut note = note(id, start, end);
        note.timing.quantize = Some(OutputSpan {
            start: TrackFrame(start as i64 + 10),
            len: FrameCount(end - start),
        });
        note
    }

    fn has_quantize(analysis: &VocalAnalysis) -> Vec<bool> {
        analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .map(|note| note.timing.quantize.is_some())
            .collect()
    }

    #[test]
    fn splitting_a_quantized_note_without_quantizes_is_refused() {
        let analysis = analysis_of(vec![quantized(1, 0, 4800), quantized(2, 4800, 9600)], 3);
        let split = split_note(&analysis, NoteId(1), SourceFrame(2400), None, None, &[]);
        assert_eq!(split, None);
        let given = Some([None, None]);
        let split = split_note(&analysis, NoteId(1), SourceFrame(2400), None, given, &[]);
        assert_eq!(
            split.as_ref().map(has_quantize),
            Some(vec![false, false, true])
        );
    }

    #[test]
    fn moving_a_start_of_a_quantized_note_needs_the_quantizes_of_the_touched_notes() {
        // つながった前の音符も触る。
        let analysis = analysis_of(
            vec![
                quantized(1, 0, 4800),
                quantized(2, 4800, 9600),
                quantized(3, 9600, 14400),
            ],
            4,
        );
        let at = SourceFrame(6000);
        assert_eq!(
            move_note_start(&analysis, NoteId(2), at, &[], &[], &[]),
            None
        );
        let given = [(NoteId(1), None), (NoteId(2), None)];
        let moved = move_note_start(&analysis, NoteId(2), at, &[], &given, &[]);
        assert_eq!(
            moved.as_ref().map(has_quantize),
            Some(vec![false, false, true])
        );
        // 間のある前の音符は触らない。
        let analysis = analysis_of(vec![quantized(1, 0, 4800), quantized(2, 9600, 14400)], 3);
        let given = [(NoteId(2), None)];
        let moved = move_note_start(&analysis, NoteId(2), SourceFrame(10000), &[], &given, &[]);
        assert_eq!(moved.as_ref().map(has_quantize), Some(vec![true, false]));
    }

    #[test]
    fn merging_quantized_notes_without_quantizes_is_refused() {
        let analysis = analysis_of(
            vec![
                quantized(1, 0, 4800),
                quantized(2, 4800, 9600),
                quantized(3, 9600, 14400),
            ],
            4,
        );
        let selected = HashSet::from([NoteId(1), NoteId(2)]);
        assert_eq!(merge_notes(&analysis, &selected, &[], &[], &[]), None);
        let merged = merge_notes(&analysis, &selected, &[], &[(NoteId(1), None)], &[]);
        assert_eq!(merged.as_ref().map(has_quantize), Some(vec![false, true]));
    }

    #[test]
    fn m_merge_runs_are_not_cut_by_manual_notes() {
        let mut manual = note(2, 100, 200);
        manual.timing.manual = Some(manual.timing.base);
        // 1〜4 は 2 つのフレーズにまたがって接する。 5・6 は接する。 7 は選ばない。 8 は 1 つだけ
        let mut analysis = analysis_of(vec![note(1, 0, 100), manual, note(3, 200, 300)], 9);
        let other = Phrase::new(vec![
            note(4, 300, 400),
            note(5, 500, 600),
            note(6, 600, 700),
            note(7, 700, 800),
            note(8, 800, 900),
        ]);
        assert!(other.is_some());
        analysis.phrases.push(Arc::new(other.unwrap()));
        let selected = HashSet::from([1, 2, 3, 4, 5, 6, 8, 99].map(NoteId));
        assert_eq!(
            merge_runs(&analysis, &selected),
            vec![
                vec![NoteId(1), NoteId(2), NoteId(3), NoteId(4)],
                vec![NoteId(5), NoteId(6)],
            ]
        );
    }

    #[test]
    fn sm7_set_notes_muted_shares_the_untouched_phrases() {
        let mut analysis = analysis_of(vec![note(1, 0, 100), note(2, 100, 200)], 3);
        let other = Phrase::new(vec![note(3, 100_000, 100_100)]);
        assert!(other.is_some());
        analysis.phrases.push(Arc::new(other.unwrap()));
        let muted = set_notes_muted(&analysis, &HashSet::from([NoteId(1)]), true);
        assert!(muted.is_some());
        let muted = muted.unwrap();
        assert!(!Arc::ptr_eq(&analysis.phrases[0], &muted.phrases[0]));
        assert!(Arc::ptr_eq(&analysis.phrases[1], &muted.phrases[1]));
        assert_eq!(
            set_notes_muted(&muted, &HashSet::from([NoteId(1)]), true),
            None
        );
    }

    #[test]
    fn k1_curve_points_are_relative_to_the_effective_center_of_a_held_note() {
        // 印のある音符 (解析値 6000、補正の値 6200、無音)。 有効な中心音高は解析値 6000
        let mut held = note(1, 0, 4800);
        held.muted = true;
        held.center.auto = Some(Cents(6200.0));
        held.pitch_correction_held = true;
        let analysis = analysis_of(vec![held], 2);
        let points = [
            (SourceFrame(1000), Cents(6050.0)),
            (SourceFrame(2000), Cents(6100.0)),
        ];
        let drawn = draw_note_curve(&analysis, NoteId(1), &points, 48000);
        assert!(drawn.is_some());
        let drawn = drawn.unwrap();
        let note = &drawn.phrases[0].notes()[0];
        assert_eq!(note.effective_center(), Cents(6000.0));
        let spans = note.curve_override.as_ref().unwrap().spans();
        assert_eq!(spans.len(), 1);
        let relative: Vec<f64> = spans[0].points().iter().map(|point| point.1.0).collect();
        assert_eq!(relative, vec![50.0, 100.0]);
    }
}
