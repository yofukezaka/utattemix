//! 解析の出力 (音符) を、ドキュメントの音符と解析結果に変える。 純粋な関数だけを置く。

use std::collections::HashSet;
use std::sync::Arc;

use vox_analysis::AnalyzedNote;
use vox_model::{
    AnalysisHash, FrameCount, Layered, Note, NoteId, OutputSpan, Phrase, SourceRange, TimingLayers,
    TrackFrame, VocalAnalysis, group_phrases,
};

/// 元音源上の範囲 `src` から求めた、タイミングの `base`。 開始位置は `src` の始まり、長さは `src` の長さ。
///
/// 時刻の変換は `TrackTimebase` に集める (ADR 0017) が、ここでは使わない。 音符の時刻は開始位置補正を含まず
/// (ADR 0040)、元音源の位置と同じ値になるため。
pub(crate) fn base_timing(src: SourceRange) -> OutputSpan {
    // `i64` に収まらない開始位置は起きない範囲だが、`expect` ではなく端に飽和させる
    OutputSpan {
        start: TrackFrame(i64::try_from(src.start.0).unwrap_or(i64::MAX)),
        len: FrameCount(src.end.0.saturating_sub(src.start.0)),
    }
}

/// 解析した音符を、手で直した値のない `Note` に変える。 識別子は `first_id` から 1 ずつ振る。
///
/// 揺れの倍率とドリフトの倍率の `base` は 1.0、音量の `base` は 0.0。 タイミングの `base` は、
/// 元音源上の範囲の始まりを開始位置にして、長さを範囲の長さにする (`base_timing`)。
pub(crate) fn notes_from_output(notes: &[AnalyzedNote], first_id: NoteId) -> Vec<Note> {
    notes
        .iter()
        .zip(first_id.0..)
        .map(|(note, id)| Note {
            id: NoteId(id),
            src: note.src,
            center: Layered {
                base: note.center,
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
            confidence: note.confidence,
            tags: note.tags.clone(),
            timing: TimingLayers {
                base: base_timing(note.src),
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        })
        .collect()
}

/// `merge_analysis` の結果。
pub(crate) struct MergedAnalysis {
    pub analysis: VocalAnalysis,
    /// 解析し直しで失った自動の値 (音高の `center.auto` とタイミングの `timing.quantize`) の数。
    pub cleared_auto: usize,
}

/// 新しい音符を今の解析結果と合わせた `VocalAnalysis` (解析し直すときの規則)。
///
/// 今の解析結果のフレーズのうち、手で直した値を持つ音符か、`matched` の音符 (手の対応の行にある音符。
/// `matched_notes`) を含むものは残す。 残すフレーズでは、描いたカーブを持たない音符の
/// 補正の値 (`center.auto`) と、すべての音符のタイミングの自動の値 (`timing.quantize`) を消す (1 つも消さなければ `Arc` を
/// 共有してそのまま残す)。 捨てるフレーズの値も含め、消えた 2 つの自動の値の数を `cleared_auto` に入れる。
/// 残すフレーズの元音源上の範囲 (最初の音符の始まりから最後の音符の終わりまで) と重なる新しい音符は捨てる。
/// 残りの新しい音符は、今の解析結果の次の識別子から時刻順に番号を振り、残すフレーズの境界で区切った
/// 区間ごとにフレーズへ分ける。 残すフレーズと新しいフレーズは、元音源時刻の順に並べる。
/// `sample_rate` は音源のサンプルレート (Hz) で、新しいフレーズの区切りに使う。
pub(crate) fn merge_analysis(
    current: Option<&VocalAnalysis>,
    new_notes: &[AnalyzedNote],
    frames: AnalysisHash,
    sample_rate: u32,
    matched: &HashSet<NoteId>,
) -> MergedAnalysis {
    // 残すフレーズでは描いたカーブを持たない音符の補正の値と、すべての音符のタイミングの自動の値を消し、
    // 捨てるフレーズではその 2 つの値の数を数える
    let mut cleared_auto = 0;
    let mut kept: Vec<Arc<Phrase>> = Vec::new();
    for phrase in current.iter().flat_map(|analysis| analysis.phrases.iter()) {
        let keeps = |note: &Note| note.has_manual_edit() || matched.contains(&note.id);
        if phrase.notes().iter().any(keeps) {
            let (kept_phrase, cleared) = without_auto_values(phrase);
            cleared_auto += cleared;
            kept.push(kept_phrase);
        } else {
            cleared_auto += phrase
                .notes()
                .iter()
                .map(|note| {
                    usize::from(note.center.auto.is_some())
                        + usize::from(note.timing.quantize.is_some())
                })
                .sum::<usize>();
        }
    }
    let mut ranges: Vec<(u64, u64)> = kept
        .iter()
        .filter_map(|phrase| source_span(phrase))
        .collect();
    ranges.sort_unstable();

    let first_id = current.map_or(NoteId(1), |analysis| analysis.next_note_id);
    let mut surviving: Vec<AnalyzedNote> = new_notes
        .iter()
        .filter(|note| {
            !ranges
                .iter()
                .any(|&(start, end)| note.src.start.0 < end && note.src.end.0 > start)
        })
        .cloned()
        .collect();
    // 識別子は元音源時刻の順に振る
    surviving.sort_by_key(|note| note.src.start);
    let numbered = notes_from_output(&surviving, first_id);
    // `first_id` は今の解析結果の次の識別子 (なければ 1) なので、これより小さくならない
    let next_note_id = NoteId(first_id.0.saturating_add(numbered.len() as u64));

    // 残すフレーズの境界で、音符を区間に分ける (音符は残すフレーズの範囲と重ならない)
    let mut intervals: Vec<Vec<Note>> = vec![Vec::new(); ranges.len() + 1];
    for note in numbered {
        let index = ranges
            .iter()
            .filter(|&&(_, end)| end <= note.src.start.0)
            .count();
        intervals[index].push(note);
    }

    let mut phrases: Vec<(u64, Arc<Phrase>)> = kept
        .iter()
        .filter_map(|phrase| source_span(phrase).map(|(start, _)| (start, Arc::clone(phrase))))
        .collect();
    for notes in intervals {
        for phrase in group_phrases(notes, sample_rate) {
            let start = phrase.notes()[0].src.start.0;
            phrases.push((start, phrase));
        }
    }
    phrases.sort_by_key(|&(start, _)| start);

    MergedAnalysis {
        analysis: VocalAnalysis {
            frames,
            phrases: phrases.into_iter().map(|(_, phrase)| phrase).collect(),
            next_note_id,
        },
        cleared_auto,
    }
}

/// 残すフレーズの自動の値を消したフレーズと、消した数。 消すのは、描いたカーブを持たない音符の補正の値
/// (`center.auto`) と、すべての音符のタイミングの自動の値 (`timing.quantize`。 カーブは音高の差で持つので、
/// タイミングには関わらない)。 手の値は残す。 1 つも消さなければ、同じ `Arc` を返す。
fn without_auto_values(phrase: &Arc<Phrase>) -> (Arc<Phrase>, usize) {
    let loses_center =
        |note: &Note| note.center.auto.is_some() && !note.keeps_pitch_correction_on_reanalysis();
    let cleared: usize = phrase
        .notes()
        .iter()
        .map(|note| usize::from(loses_center(note)) + usize::from(note.timing.quantize.is_some()))
        .sum();
    if cleared == 0 {
        return (Arc::clone(phrase), 0);
    }
    let notes = phrase
        .notes()
        .iter()
        .cloned()
        .map(|mut note| {
            note.timing.quantize = None;
            if !note.keeps_pitch_correction_on_reanalysis() {
                note.center.auto = None;
                // `center.auto` が消えたので、補正の保留の印も外す (不変条件)
                note.settle_correction_hold();
            }
            note
        })
        .collect();
    let rebuilt =
        Phrase::new(notes).expect("音符の元音源の範囲は変えないので、フレーズの条件を満たす");
    (Arc::new(rebuilt), cleared)
}

/// フレーズの元音源上の範囲 `(最初の音符の始まり, 最後の音符の終わり)`。
fn source_span(phrase: &Phrase) -> Option<(u64, u64)> {
    let first = phrase.notes().first()?;
    let last = phrase.notes().last()?;
    Some((first.src.start.0, last.src.end.0))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};
    use std::sync::Arc;

    use vox_model::{
        Cents, CurveOverride, CurveSpan, ExpressionTag, FrameCount, Layered, OutputSpan, Phrase,
        SourceFrame, SourceRange, TrackFrame,
    };

    use super::*;
    use crate::test_support::base_note;

    const RATE: u32 = 48000;

    fn hash(byte: u8) -> AnalysisHash {
        AnalysisHash([byte; 32])
    }

    /// 信頼度 0.75、タグ `{Vibrato}` の解析した音符。
    fn analyzed(start: u64, end: u64, center: f64) -> AnalyzedNote {
        AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Cents(center),
            confidence: 0.75,
            tags: BTreeSet::from([ExpressionTag::Vibrato]),
        }
    }

    /// 手で直していない音符。 `src` は `start..end`、`timing.base` は同じ値 (開始位置補正 0)。
    fn plain_note(id: u64, start: u64, end: u64) -> Note {
        Note {
            confidence: 0.75,
            ..base_note(id, start, end)
        }
    }

    /// 中心音高を手で 6100 に直した音符。
    fn edited_note(id: u64, start: u64, end: u64) -> Note {
        let mut note = plain_note(id, start, end);
        note.center.manual = Some(Cents(6100.0));
        note
    }

    fn phrase(notes: Vec<Note>) -> Arc<Phrase> {
        let phrase = Phrase::new(notes);
        assert!(phrase.is_some());
        Arc::new(phrase.unwrap())
    }

    fn analysis(phrases: Vec<Arc<Phrase>>, next: u64) -> VocalAnalysis {
        VocalAnalysis {
            frames: hash(0x11),
            phrases,
            next_note_id: NoteId(next),
        }
    }

    fn ids(analysis: &VocalAnalysis) -> Vec<u64> {
        analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().iter().map(|note| note.id.0))
            .collect()
    }

    /// フレーズごとの音符の `src.start` (平らにしない)。
    fn phrase_starts(analysis: &VocalAnalysis) -> Vec<Vec<u64>> {
        analysis
            .phrases
            .iter()
            .map(|phrase| phrase.notes().iter().map(|note| note.src.start.0).collect())
            .collect()
    }

    // ---- notes_from_output (J14) ----

    #[test]
    fn j14_notes_take_base_values_from_the_output() {
        let notes = notes_from_output(&[analyzed(48000, 96000, 6000.0)], NoteId(1));
        assert_eq!(notes.len(), 1);
        let note = &notes[0];
        assert_eq!(note.id, NoteId(1));
        assert_eq!(
            note.src,
            SourceRange {
                start: SourceFrame(48000),
                end: SourceFrame(96000)
            }
        );
        assert_eq!(
            note.timing.base,
            OutputSpan {
                start: TrackFrame(48000),
                len: FrameCount(48000)
            }
        );
        assert_eq!(note.timing.manual, None);
        assert_eq!(
            note.center,
            Layered {
                base: Cents(6000.0),
                auto: None,
                manual: None
            }
        );
        assert_eq!(
            note.modulation_scale,
            Layered {
                base: 1.0,
                auto: None,
                manual: None
            }
        );
        assert_eq!(
            note.drift_scale,
            Layered {
                base: 1.0,
                auto: None,
                manual: None
            }
        );
        assert_eq!(
            note.gain_db,
            Layered {
                base: 0.0,
                auto: None,
                manual: None
            }
        );
        assert_eq!(note.confidence, 0.75);
        assert_eq!(note.tags, BTreeSet::from([ExpressionTag::Vibrato]));
        assert!(!note.muted);
    }

    #[test]
    fn notes_from_output_has_no_curve_and_no_boundary_mark() {
        let notes = notes_from_output(
            &[analyzed(0, 4800, 6000.0), analyzed(9600, 14400, 6200.0)],
            NoteId(1),
        );
        assert_eq!(notes.len(), 2);
        for note in &notes {
            assert_eq!(note.curve_override, None);
            assert!(!note.boundaries_edited);
            assert!(!note.has_manual_edit());
        }
    }

    #[test]
    fn j14_a_start_that_does_not_fit_in_i64_saturates_to_the_largest_track_frame() {
        let notes = notes_from_output(&[analyzed(u64::MAX - 1, u64::MAX, 6000.0)], NoteId(1));
        assert_eq!(notes[0].timing.base.start, TrackFrame(i64::MAX));
        assert_eq!(notes[0].timing.base.len, FrameCount(1));
        // 収まる範囲の端 (i64::MAX - 1) は、そのまま出力時刻になる
        let fits = notes_from_output(
            &[analyzed(9_223_372_036_854_775_806, u64::MAX, 6000.0)],
            NoteId(1),
        );
        assert_eq!(
            fits[0].timing.base.start,
            TrackFrame(9_223_372_036_854_775_806)
        );
        // i64::MAX ちょうどはそのまま、その 1 つ先は i64::MAX に飽和する
        for start in [i64::MAX as u64, i64::MAX as u64 + 1] {
            let edge = notes_from_output(&[analyzed(start, u64::MAX, 6000.0)], NoteId(1));
            assert_eq!(
                edge[0].timing.base.start,
                TrackFrame(i64::MAX),
                "src.start {start}"
            );
        }
    }

    #[test]
    fn j14_note_ids_count_up_from_the_first_id() {
        let input = [
            analyzed(0, 100, 6000.0),
            analyzed(200, 300, 6100.0),
            analyzed(400, 500, 6200.0),
        ];
        let notes = notes_from_output(&input, NoteId(7));
        let got: Vec<u64> = notes.iter().map(|note| note.id.0).collect();
        assert_eq!(got, [7, 8, 9]);
        assert_eq!(notes[2].center.base, Cents(6200.0));
    }

    // ---- merge_analysis: 現在の解析結果なし ----

    #[test]
    fn merge_without_current_numbers_from_one() {
        let merged = merge_analysis(
            None,
            &[analyzed(0, 4800, 6000.0), analyzed(9600, 14400, 6200.0)],
            hash(0x22),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        assert_eq!(merged.next_note_id, NoteId(3));
        assert_eq!(ids(&merged), [1, 2]);
        assert_eq!(merged.frames, hash(0x22));
        // 間が 4800 フレーム (100 ms ちょうど) で別のフレーズ
        assert_eq!(phrase_starts(&merged), [vec![0], vec![9600]]);
    }

    #[test]
    fn merge_groups_notes_4799_frames_apart() {
        let merged = merge_analysis(
            None,
            &[analyzed(0, 4800, 6000.0), analyzed(9599, 14400, 6200.0)],
            hash(0x22),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        assert_eq!(phrase_starts(&merged), [vec![0, 9599]]);
    }

    #[test]
    fn merge_with_zero_new_notes_is_an_empty_analysis() {
        let merged = merge_analysis(None, &[], hash(0x33), RATE, &HashSet::new()).analysis;
        assert!(merged.phrases.is_empty());
        assert_eq!(merged.next_note_id, NoteId(1));
        assert_eq!(merged.frames, hash(0x33));
    }

    // ---- merge_analysis: 解析し直す (J11) ----

    #[test]
    fn j11_merge_without_manual_edits_replaces_everything() {
        let current = analysis(
            vec![
                phrase(vec![plain_note(1, 0, 100), plain_note(2, 200, 300)]),
                phrase(vec![plain_note(3, 96000, 97000)]),
            ],
            4,
        );
        let merged = merge_analysis(
            Some(&current),
            &[analyzed(0, 4800, 6000.0), analyzed(9600, 14400, 6200.0)],
            hash(0x44),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        assert_eq!(ids(&merged), [4, 5]);
        assert_eq!(merged.next_note_id, NoteId(6));
        assert_eq!(merged.frames, hash(0x44));
    }

    #[test]
    fn j11_merge_keeps_a_phrase_with_a_manual_edit_by_arc() {
        let kept = phrase(vec![edited_note(3, 96000, 97000)]);
        let untouched = phrase(vec![
            plain_note(1, 10000, 15000),
            plain_note(2, 16000, 20000),
        ]);
        let current = analysis(vec![Arc::clone(&untouched), Arc::clone(&kept)], 4);
        let merged = merge_analysis(
            Some(&current),
            &[
                analyzed(94000, 96000, 6000.0), // K の始まりにちょうど接する: 残る
                analyzed(96999, 98000, 6000.0), // K の終わりの 1 フレーム手前から: 捨てる
                analyzed(97000, 97400, 6000.0), // K の終わりにちょうど接する: 残る
                analyzed(10000, 20000, 6000.0),
            ],
            hash(0x55),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        assert_eq!(merged.phrases.len(), 4);
        // 手で直したフレーズは同じ Arc で、音符は変わらない
        assert!(Arc::ptr_eq(&merged.phrases[2], &kept));
        assert_eq!(merged.phrases[2].notes(), kept.notes());
        // 残った新しい音符は時刻順に 4、5、6
        assert_eq!(ids(&merged), [4, 5, 3, 6]);
        assert_eq!(merged.next_note_id, NoteId(7));
        assert_eq!(
            phrase_starts(&merged),
            [vec![10000], vec![94000], vec![96000], vec![97000]]
        );
        let flat: Vec<u64> = phrase_starts(&merged).into_iter().flatten().collect();
        assert!(flat.windows(2).all(|pair| pair[0] < pair[1]));
        // 手で直していないフレーズは残らない
        assert!(
            merged
                .phrases
                .iter()
                .all(|phrase| !Arc::ptr_eq(phrase, &untouched))
        );

        // 補正の値 (`center.auto`) を持つ場合: 手で直した音符を含む残すフレーズの補正の値は消えて `Arc` を作り直し、
        // 捨てるフレーズの補正の値は数に足す
        let mut edited_with_auto = edited_note(3, 96000, 97000);
        edited_with_auto.center.auto = Some(Cents(6050.0));
        let mut dropped_with_auto = plain_note(1, 10000, 15000);
        dropped_with_auto.center.auto = Some(Cents(6000.0));
        let kept_with_auto = phrase(vec![edited_with_auto.clone()]);
        let current = analysis(
            vec![phrase(vec![dropped_with_auto]), Arc::clone(&kept_with_auto)],
            4,
        );
        let merged = merge_analysis(
            Some(&current),
            &[analyzed(10000, 15000, 6000.0)],
            hash(0x55),
            RATE,
            &HashSet::new(),
        );
        assert_eq!(merged.cleared_auto, 2);
        assert_eq!(merged.analysis.phrases.len(), 2);
        assert!(!Arc::ptr_eq(&merged.analysis.phrases[1], &kept_with_auto));
        let mut expected = edited_with_auto;
        expected.center.auto = None;
        assert_eq!(merged.analysis.phrases[1].notes(), [expected]);
    }

    /// `src` が `start..end` で、2 点のカーブだけを描いた音符。
    fn curved_note(id: u64, start: u64, end: u64) -> Note {
        let span = CurveSpan::new(vec![
            (SourceFrame(start), Cents(0.0)),
            (SourceFrame(start + 100), Cents(-30.0)),
        ]);
        assert!(span.is_some());
        let curve = CurveOverride::new(
            vec![span.unwrap()],
            SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
        );
        assert!(curve.is_some());
        let mut note = plain_note(id, start, end);
        note.curve_override = curve;
        note
    }

    /// 境界の印だけを持つ音符。
    fn boundary_marked_note(id: u64, start: u64, end: u64) -> Note {
        let mut note = plain_note(id, start, end);
        note.boundaries_edited = true;
        note
    }

    #[test]
    fn ns14_reanalysis_keeps_phrases_with_a_curve_or_a_boundary_mark() {
        let curved = phrase(vec![curved_note(1, 10000, 15000)]);
        let marked = phrase(vec![boundary_marked_note(2, 30000, 31000)]);
        let untouched = phrase(vec![plain_note(3, 50000, 51000)]);
        let current = analysis(
            vec![
                Arc::clone(&curved),
                Arc::clone(&marked),
                Arc::clone(&untouched),
            ],
            4,
        );
        let merged = merge_analysis(
            Some(&current),
            &[
                analyzed(10000, 15000, 6000.0), // 描いたカーブのフレーズと重なる: 捨てる
                analyzed(30000, 31000, 6000.0), // 境界の印のフレーズと重なる: 捨てる
                analyzed(50000, 51000, 6000.0), // 何もないフレーズと同じ範囲: 新しい音符が残る
                analyzed(70000, 71000, 6000.0),
            ],
            hash(0x99),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        // 2 つのフレーズは同じ `Arc`・識別子・値で残る
        assert_eq!(merged.phrases.len(), 4);
        assert!(Arc::ptr_eq(&merged.phrases[0], &curved));
        assert!(Arc::ptr_eq(&merged.phrases[1], &marked));
        assert_eq!(merged.phrases[0].notes(), curved.notes());
        assert_eq!(merged.phrases[1].notes(), marked.notes());
        // 何もないフレーズは置き換わり、新しい音符には続きの識別子が振られる
        assert_eq!(ids(&merged), [1, 2, 4, 5]);
        assert_eq!(merged.next_note_id, NoteId(6));
        assert!(
            merged
                .phrases
                .iter()
                .all(|phrase| !Arc::ptr_eq(phrase, &untouched))
        );
        assert_eq!(
            phrase_starts(&merged),
            [vec![10000], vec![30000], vec![50000], vec![70000]]
        );
    }

    #[test]
    fn ns14_reanalysis_clears_auto_except_on_curved_notes() {
        let with_auto = |mut note: Note| {
            note.center.auto = Some(Cents(6010.0));
            note
        };
        // 描いたカーブを持つ音符の補正の値だけなら、消す数は 0 で、`Arc` を共有したままになる
        let curved = phrase(vec![with_auto(curved_note(1, 10000, 15000))]);
        let only_curved = analysis(vec![Arc::clone(&curved)], 2);
        let merged = merge_analysis(Some(&only_curved), &[], hash(0x99), RATE, &HashSet::new());
        assert_eq!(merged.cleared_auto, 0);
        assert!(Arc::ptr_eq(&merged.analysis.phrases[0], &curved));

        // 境界の印だけを持つ音符の補正の値は消え (1)、何もないフレーズの補正の値は数に足す (2)
        let marked = phrase(vec![with_auto(boundary_marked_note(2, 30000, 31000))]);
        let untouched = phrase(vec![with_auto(plain_note(3, 50000, 51000))]);
        let current = analysis(
            vec![
                Arc::clone(&curved),
                Arc::clone(&marked),
                Arc::clone(&untouched),
            ],
            4,
        );
        let merged = merge_analysis(Some(&current), &[], hash(0x99), RATE, &HashSet::new());
        assert_eq!(merged.cleared_auto, 2);
        assert_eq!(merged.analysis.phrases.len(), 2);
        assert!(Arc::ptr_eq(&merged.analysis.phrases[0], &curved));
        assert!(!Arc::ptr_eq(&merged.analysis.phrases[1], &marked));
        let mut expected = marked.notes()[0].clone();
        expected.center.auto = None;
        assert_eq!(merged.analysis.phrases[1].notes(), [expected]);
    }

    #[test]
    fn n9_reanalysis_clears_every_quantize_even_on_curved_notes() {
        let span = |start: i64| OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(1000),
        };
        let with_quantize = |mut note: Note| {
            note.timing.quantize = Some(span(note.src.start.0 as i64 + 10));
            note
        };

        // 描いたカーブで残る音符: 音高の補正の値は残り、タイミングの自動の値だけが消える
        let mut curved = with_quantize(curved_note(1, 10000, 15000));
        curved.center.auto = Some(Cents(6010.0));
        // 手の値で残るフレーズ: 手の値は残り、自動の値は消える
        let mut placed = with_quantize(plain_note(2, 30000, 31000));
        placed.timing.manual = Some(span(30020));
        let current = analysis(
            vec![phrase(vec![curved.clone()]), phrase(vec![placed.clone()])],
            3,
        );
        let merged = merge_analysis(Some(&current), &[], hash(0x99), RATE, &HashSet::new());

        assert_eq!(merged.cleared_auto, 2);
        let mut expected = curved.clone();
        expected.timing.quantize = None;
        assert_eq!(merged.analysis.phrases[0].notes(), [expected]);
        let mut expected = placed.clone();
        expected.timing.quantize = None;
        assert_eq!(merged.analysis.phrases[1].notes(), [expected]);

        // 消す値が 0 個なら、数えず、`Arc` を共有したままにする
        curved.timing.quantize = None;
        let kept = phrase(vec![curved]);
        let current = analysis(vec![Arc::clone(&kept)], 2);
        let merged = merge_analysis(Some(&current), &[], hash(0x99), RATE, &HashSet::new());
        assert_eq!(merged.cleared_auto, 0);
        assert!(Arc::ptr_eq(&merged.analysis.phrases[0], &kept));

        // 捨てるフレーズの自動の値も、音高の値と同じく消えた数に足す
        let current = analysis(
            vec![phrase(vec![with_quantize(plain_note(3, 50000, 51000))])],
            4,
        );
        let merged = merge_analysis(Some(&current), &[], hash(0x99), RATE, &HashSet::new());
        assert_eq!(merged.cleared_auto, 1);
        assert!(merged.analysis.phrases.is_empty());
    }

    #[test]
    fn reanalysis_clears_auto_values_of_a_phrase_kept_for_a_matched_note() {
        let mut matched = plain_note(1, 10000, 15000);
        matched.center.auto = Some(Cents(6010.0));
        matched.timing.quantize = Some(OutputSpan {
            start: TrackFrame(10010),
            len: FrameCount(5000),
        });
        let current = analysis(
            vec![
                phrase(vec![matched.clone()]),
                phrase(vec![plain_note(2, 30000, 31000)]),
            ],
            3,
        );
        let matched_ids = HashSet::from([NoteId(1)]);

        let merged = merge_analysis(Some(&current), &[], hash(0x99), RATE, &matched_ids);

        assert_eq!(merged.cleared_auto, 2);
        assert_eq!(merged.analysis.phrases.len(), 1);
        let mut expected = matched;
        expected.center.auto = None;
        expected.timing.quantize = None;
        assert_eq!(merged.analysis.phrases[0].notes(), [expected]);
        // 行を持つだけの音符は、手で直した音符にならない
        assert!(!merged.analysis.phrases[0].notes()[0].has_manual_edit());

        // 消す値がなければ、`Arc` を共有する
        let kept = phrase(vec![plain_note(1, 10000, 15000)]);
        let current = analysis(vec![Arc::clone(&kept)], 2);
        let merged = merge_analysis(Some(&current), &[], hash(0x99), RATE, &matched_ids);
        assert_eq!(merged.cleared_auto, 0);
        assert_eq!(merged.analysis.phrases.len(), 1);
        assert!(Arc::ptr_eq(&merged.analysis.phrases[0], &kept));
    }

    #[test]
    fn sm12_split_and_merged_notes_survive_reanalysis() {
        use crate::note_edit::{merge_notes, split_note};

        // 編集の前: 手で直した値のない 3 つのフレーズ (音符 1 は 10000..20000、音符 2 と 3 は接している、音符 4 は別)
        let before = analysis(
            vec![
                phrase(vec![plain_note(1, 10000, 20000)]),
                phrase(vec![
                    plain_note(2, 30000, 31000),
                    plain_note(3, 31000, 32000),
                ]),
                phrase(vec![plain_note(4, 50000, 51000)]),
            ],
            5,
        );
        for phrase in &before.phrases {
            assert!(phrase.notes().iter().all(|note| !note.has_manual_edit()));
        }
        let split = split_note(&before, NoteId(1), SourceFrame(15000), None, None, &[]);
        assert!(split.is_some());
        let split = split.unwrap();
        let current = merge_notes(
            &split,
            &std::collections::HashSet::from([NoteId(2), NoteId(3)]),
            &[],
            &[],
            &[],
        );
        assert!(current.is_some());
        let current = current.unwrap().analysis;
        // 前提: 分割したフレーズは 2 つの音符 (1 と 5)、結合したフレーズは 1 つの音符 (2)。 ほかの編集値はない
        assert_eq!(ids(&current), [1, 5, 2, 4]);
        assert_eq!(
            phrase_starts(&current),
            [vec![10000, 15000], vec![30000], vec![50000]]
        );
        for note in current.phrases[0..2]
            .iter()
            .flat_map(|phrase| phrase.notes().iter())
        {
            assert!(note.boundaries_edited);
            assert_eq!(note.center.manual, None);
            assert_eq!(note.curve_override, None);
            assert!(!note.muted);
        }

        let merged = merge_analysis(
            Some(&current),
            &[
                analyzed(10000, 15000, 6000.0), // 分割したフレーズと重なる: 捨てる
                analyzed(30000, 32000, 6000.0), // 結合したフレーズと重なる: 捨てる
                analyzed(50000, 51000, 6000.0), // 編集していないフレーズと同じ範囲: 新しい音符が残る
            ],
            hash(0x12),
            RATE,
            &HashSet::new(),
        )
        .analysis;

        // 分割したフレーズと結合したフレーズは、同じ `Arc`・識別子・値で残る
        assert_eq!(merged.phrases.len(), 3);
        assert!(Arc::ptr_eq(&merged.phrases[0], &current.phrases[0]));
        assert!(Arc::ptr_eq(&merged.phrases[1], &current.phrases[1]));
        assert_eq!(merged.phrases[0].notes(), current.phrases[0].notes());
        assert_eq!(merged.phrases[1].notes(), current.phrases[1].notes());
        // 編集していないフレーズは置き換わり、新しい音符には続きの識別子が振られる
        assert!(!Arc::ptr_eq(&merged.phrases[2], &current.phrases[2]));
        assert_eq!(ids(&merged), [1, 5, 2, 6]);
        assert_eq!(merged.next_note_id, NoteId(7));
        assert_eq!(
            phrase_starts(&merged),
            [vec![10000, 15000], vec![30000], vec![50000]]
        );
    }

    #[test]
    fn o13_notes_with_a_moved_onset_survive_reanalysis() {
        use crate::note_edit::move_note_start;

        // 接する音符 1・2 が、同じフレーズにある場合と、別のフレーズにある場合
        let layouts = [
            vec![phrase(vec![
                plain_note(1, 10000, 20000),
                plain_note(2, 20000, 30000),
            ])],
            vec![
                phrase(vec![plain_note(1, 10000, 20000)]),
                phrase(vec![plain_note(2, 20000, 30000)]),
            ],
        ];
        for mut phrases in layouts {
            phrases.push(phrase(vec![plain_note(3, 50000, 51000)]));
            let before = analysis(phrases, 4);
            let moved = move_note_start(&before, NoteId(2), SourceFrame(24000), &[], &[], &[]);
            assert!(moved.is_some());
            let current = moved.unwrap();

            let merged = merge_analysis(
                Some(&current),
                &[
                    analyzed(10000, 20000, 6000.0),
                    analyzed(20000, 30000, 6000.0),
                    analyzed(50000, 51000, 6000.0),
                ],
                hash(0x12),
                RATE,
                &HashSet::new(),
            )
            .analysis;

            // 直した 2 つの音符は残り、触っていない音符は置き換わる
            assert_eq!(ids(&merged), [1, 2, 4]);
            let bounds: Vec<(u64, u64, i64, u64)> = merged
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .map(|note| {
                    (
                        note.src.start.0,
                        note.src.end.0,
                        note.timing.base.start.0,
                        note.timing.base.len.0,
                    )
                })
                .collect();
            assert_eq!(
                bounds,
                [
                    (10000, 24000, 10000, 14000),
                    (24000, 30000, 24000, 6000),
                    (50000, 51000, 50000, 1000),
                ]
            );
        }
    }

    #[test]
    fn j11_a_new_note_reaching_one_frame_into_a_kept_phrase_from_before_is_dropped() {
        let kept = phrase(vec![edited_note(1, 96000, 97000)]);
        let current = analysis(vec![Arc::clone(&kept)], 2);
        // K の始まりにちょうど接する (94000..96000) は残る
        let touching = merge_analysis(
            Some(&current),
            &[analyzed(94000, 96000, 6000.0)],
            hash(0x55),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        assert_eq!(phrase_starts(&touching), [vec![94000], vec![96000]]);
        assert_eq!(ids(&touching), [2, 1]);
        // K の中に 1 フレーム入る (94000..96001) は捨てる
        let overlapping = merge_analysis(
            Some(&current),
            &[analyzed(94000, 96001, 6000.0)],
            hash(0x55),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        assert_eq!(phrase_starts(&overlapping), [vec![96000]]);
        assert_eq!(ids(&overlapping), [1]);
        assert_eq!(overlapping.next_note_id, NoteId(2));
    }

    #[test]
    fn j11_short_kept_phrase_splits_neighbours_closer_than_100ms() {
        let kept = phrase(vec![edited_note(1, 96000, 97000)]);
        let current = analysis(vec![Arc::clone(&kept)], 2);
        let merged = merge_analysis(
            Some(&current),
            &[
                analyzed(93000, 95500, 6000.0),
                analyzed(97500, 100000, 6000.0),
            ],
            hash(0x66),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        // m1 と m2 は 2000 フレームしか離れていない (残すフレーズがなければ同じフレーズ) が、別のフレーズ
        assert_eq!(
            phrase_starts(&merged),
            [vec![93000], vec![96000], vec![97500]]
        );
        assert!(Arc::ptr_eq(&merged.phrases[1], &kept));
    }

    #[test]
    fn j11_two_kept_phrases_split_the_notes_between_them() {
        let first = phrase(vec![edited_note(1, 10000, 11000)]);
        let second = phrase(vec![edited_note(2, 30000, 31000)]);
        let current = analysis(vec![Arc::clone(&first), Arc::clone(&second)], 3);
        let merged = merge_analysis(
            Some(&current),
            &[
                analyzed(5000, 6000, 6000.0),
                analyzed(20000, 21000, 6000.0),
                analyzed(21500, 22000, 6000.0),
                analyzed(40000, 41000, 6000.0),
            ],
            hash(0x77),
            RATE,
            &HashSet::new(),
        )
        .analysis;
        assert_eq!(
            phrase_starts(&merged),
            [
                vec![5000],
                vec![10000],
                vec![20000, 21500],
                vec![30000],
                vec![40000]
            ]
        );
        assert_eq!(ids(&merged), [3, 1, 4, 5, 2, 6]);
        assert_eq!(merged.next_note_id, NoteId(7));
    }

    #[test]
    fn j11_next_note_id_keeps_the_current_value_when_there_are_no_new_notes() {
        let kept = phrase(vec![edited_note(9, 96000, 97000)]);
        let current = analysis(vec![Arc::clone(&kept)], 10);
        let merged =
            merge_analysis(Some(&current), &[], hash(0x88), 48000, &HashSet::new()).analysis;
        assert_eq!(ids(&merged), [9]);
        assert_eq!(merged.next_note_id, NoteId(10));
    }

    #[test]
    fn notes_from_output_leaves_every_auto_layer_empty() {
        let notes = notes_from_output(
            &[analyzed(0, 4800, 6000.0), analyzed(9600, 14400, 6200.0)],
            NoteId(1),
        );
        assert_eq!(notes.len(), 2);
        for note in &notes {
            assert_eq!(note.center.auto, None);
            assert_eq!(note.modulation_scale.auto, None);
            assert_eq!(note.drift_scale.auto, None);
            assert_eq!(note.gain_db.auto, None);
        }
    }
}
