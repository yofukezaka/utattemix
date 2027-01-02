//! 補正の結果の表示 (f072) の判定。 ホバーの文と、目標の高さに合った音符のチェックを決める、egui の型を持たない純粋な関数。
//! チェックの目標の高さは、補正のコマンドと同じ `pitch_target_centers` で求める (f168)。
//!
//! 有効な中心音高は `effective_center` だけを通して読む (`Note::effective_center` を呼ぶ)。

use std::collections::HashSet;

use vox_core::{
    Cents, Document, MusicalKey, Note, NoteId, TrackId, VocalAnalysis, correction_target,
    has_pitch_correction, pitch_target_centers,
};

/// 音符が持つ有効な中心音高。 この関数だけが `Note` から読む。
fn effective_center(note: &Note) -> Cents {
    note.effective_center()
}

/// シャープの音名 (音名の番号 0 = C 〜 11 = B)。
const PITCH_CLASS_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// `cents` に最も近い半音の番号 (MIDI ノート番号)。 規則は `correction_target(cents, None)` と同じ (ちょうど中間は高い方)。
fn nearest_semitone(cents: Cents) -> i64 {
    (correction_target(cents, None).0 / 100.0).round() as i64
}

/// 半音の番号 (MIDI ノート番号。 60 が `C4`) の音名。 シャープの英字とオクターブ番号で、フラットは使わない。
/// 負のオクターブも `div_euclid` で番号を振る (`0` は `C-1`、`-1` は `B-2`)。
pub fn pitch_name(semitone: i64) -> String {
    let name = PITCH_CLASS_NAMES[semitone.rem_euclid(12) as usize];
    let octave = semitone.div_euclid(12) - 1;
    format!("{name}{octave}")
}

/// `cents` の、最も近い半音 `semitone` からのずれ。 `(cents − 100 × semitone) ÷ 100` を小数 1 桁に四捨五入した値
/// (ちょうど中間は 0 から遠い方)。 0.0 になるなら `None` (`+0.0`・`-0.0` は書かない)。
fn deviation_text(cents: Cents, semitone: i64) -> Option<String> {
    let tenths = ((cents.0 - 100.0 * semitone as f64) / 10.0).round() as i64;
    if tenths == 0 {
        return None;
    }
    let sign = if tenths > 0 { '+' } else { '-' };
    let magnitude = tenths.abs();
    Some(format!("{sign}{}.{}", magnitude / 10, magnitude % 10))
}

/// `cents` に最も近い半音の音名と、ずれがあればその値 (`C4 -0.3`)。 ホバーの文の `→` の前と後ろで使う。
fn pitch_text(cents: Cents) -> String {
    let semitone = nearest_semitone(cents);
    let name = pitch_name(semitone);
    match deviation_text(cents, semitone) {
        Some(deviation) => format!("{name} {deviation}"),
        None => name,
    }
}

/// 手で直した音符 (本体の下端に白い線が付く音符) の、ホバーの文の行。
const HAND_EDITED_TEXT: &str = "手で直した音符";

/// 左右と右端のドラッグの文の、伸び縮みの警告の行。
pub(crate) const STRETCH_WARNING_TEXT: &str =
    "伸び縮みが大きいため、不自然に聞こえることがあります。";
/// `stretch_warning` のときの、ホバーの文の最後の行。 `STRETCH_WARNING_TEXT` から最後の句点を外した形。
pub(crate) const STRETCH_WARNING_HINT: &str =
    "伸び縮みが大きいため、不自然に聞こえることがあります";

/// ホバーの文の、タイミングの自動の値で開始が動いた量の行 (`タイミング +35 ms`)。 動く量 (自動の値の開始 − `src` の
/// 開始) を整数のミリ秒に四捨五入し (ちょうど中間は 0 から遠い方)、後ろは `+`、前は `-` を付ける。 自動の値がない、
/// 手で決めた (`timing.manual`)、丸めて 0 になる音符は `None`。
pub fn timing_shift_text(note: &Note, sample_rate: u32) -> Option<String> {
    if note.timing.manual.is_some() {
        return None;
    }
    let frames = i128::from(note.timing.quantize?.start.0) - i128::from(note.src.start.0);
    let millis = (frames as f64 * 1000.0 / f64::from(sample_rate)).round() as i64;
    (millis != 0).then(|| format!("タイミング {millis:+} ms"))
}

/// ホバーの文。 1 行目は `元の高さ <音名> <ずれ>` で、`applied` (補正の済み) が真か、手で決めた高さ (`center.manual`)
/// があれば、今の高さを `→` でつなぐ。 次の行は、順に、手で直した音符 (`Note::has_manual_edit`) なら
/// `HAND_EDITED_TEXT`、タイミングが動いていれば `timing_shift_text`、`stretch_warning` (伸縮比が判定の範囲を外れた)
/// が真なら `STRETCH_WARNING_HINT`。 `sample_rate` はその音符のトラックの値。
pub fn hover_text(note: &Note, applied: bool, sample_rate: u32, stretch_warning: bool) -> String {
    let mut text = format!("元の高さ {}", pitch_text(note.center.base));
    if applied || note.center.manual.is_some() {
        text.push_str(" → ");
        text.push_str(&pitch_text(effective_center(note)));
    }
    if note.has_manual_edit() {
        text.push('\n');
        text.push_str(HAND_EDITED_TEXT);
    }
    if let Some(shift) = timing_shift_text(note, sample_rate) {
        text.push('\n');
        text.push_str(&shift);
    }
    if stretch_warning {
        text.push('\n');
        text.push_str(STRETCH_WARNING_HINT);
    }
    text
}

/// お手本の音符のホバーの文。 `お手本 <音名> <ずれ>` の 1 行で、手で直した高さ (`center.manual`) があれば、解析した高さと
/// 今の高さを `→` でつなぐ。 高さは `shift` (移調) をかけてから書く。
pub fn reference_hover_text(note: &Note, shift: impl Fn(Cents) -> Cents) -> String {
    let mut text = format!("お手本 {}", pitch_text(shift(note.center.base)));
    if note.center.manual.is_some() {
        text.push_str(" → ");
        text.push_str(&pitch_text(shift(effective_center(note))));
    }
    text
}

/// 目標の高さに合った音符として、左端にチェックを描くか。 `target` はその音符の目標の高さ (`pitch_target_centers`)。
/// 手で直した音符は偽。 補正の済みの確認は呼ぶ側が行う (`correction_applied`)。
pub fn shows_check(note: &Note, target: Cents) -> bool {
    !note.is_hand_edited() && (effective_center(note).0 - target.0).abs() <= CHECK_TOLERANCE_CENTS
}

/// チェックを出す、目標の高さとの差の許容 (セント)。 この値ちょうどは出す。
const CHECK_TOLERANCE_CENTS: f64 = 5.0;

/// `analysis` (1 つのトラックの解析結果) の音符のうち、チェックを付ける音符の識別子。 目標の高さは、補正のコマンドと
/// 同じく、全音符から 1 回だけ求める。 `sample_rate` はそのトラックの音源の値、`key` はそのトラックの有効なキー。
pub fn checked_notes(
    analysis: &VocalAnalysis,
    sample_rate: u32,
    key: Option<MusicalKey>,
) -> HashSet<NoteId> {
    let notes = || analysis.phrases.iter().flat_map(|phrase| phrase.notes());
    let targets = pitch_target_centers(notes(), sample_rate, key);
    notes()
        .zip(targets)
        .filter(|(note, target)| shows_check(note, *target))
        .map(|(note, _)| note.id)
        .collect()
}

/// 表示対象のトラックが補正の済みか。 自動補正の記録があり、そのトラックに `center.auto` を持つ音符が 1 つ以上ある
/// (手で直した音符も数える)。
pub fn correction_applied(document: &Document, track: TrackId) -> bool {
    if document.auto_pitch().is_none() {
        return false;
    }
    document
        .tracks()
        .iter()
        .find(|candidate| candidate.id == track)
        .is_some_and(|found| has_pitch_correction(found))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vox_core::{
        AnalysisHash, AutoPitchRecord, CurveOverride, CurveSpan, FrameCount, KeyMode, Layered,
        OutputSpan, Phrase, SourceFrame, SourceHash, TimingLayers, TrackCorrection, TrackFrame,
        TrackRole,
    };

    use super::*;
    use crate::test_notes::base_note;

    const RATE: u32 = 48000;

    /// 解析値 `base`、補正値 `auto` を持つ音符 (手で直した値なし)。
    fn note(base: f64, auto: Option<f64>) -> Note {
        let basic = base_note(1, 4800, 4800);
        Note {
            center: Layered {
                base: Cents(base),
                auto: auto.map(Cents),
                ..basic.center
            },
            confidence: 0.75,
            ..basic
        }
    }

    fn with_manual(mut note: Note, manual: f64) -> Note {
        note.center.manual = Some(Cents(manual));
        note
    }

    #[test]
    fn pitch_name_uses_sharps_and_euclidean_octaves() {
        let cases: [(i64, &str); 11] = [
            (60, "C4"),
            (61, "C#4"),
            (59, "B3"),
            (71, "B4"),
            (72, "C5"),
            (63, "D#4"),
            (66, "F#4"),
            (68, "G#4"),
            (70, "A#4"),
            (0, "C-1"),
            (-1, "B-2"),
        ];
        for (semitone, expected) in cases {
            assert_eq!(pitch_name(semitone), expected, "semitone {semitone}");
        }
    }

    #[test]
    fn hover_text_before_correction_shows_original_name_and_deviation() {
        let cases: [(f64, &str); 14] = [
            (5970.0, "元の高さ C4 -0.3"),
            (6000.0, "元の高さ C4"),
            (6004.9, "元の高さ C4"),
            (6005.0, "元の高さ C4 +0.1"),
            (5995.1, "元の高さ C4"),
            (5995.0, "元の高さ C4 -0.1"),
            (6015.0, "元の高さ C4 +0.2"),
            (6014.9, "元の高さ C4 +0.1"),
            (5985.0, "元の高さ C4 -0.2"),
            (6050.0, "元の高さ C#4 -0.5"),
            (6049.9, "元の高さ C4 +0.5"),
            (5900.0, "元の高さ B3"),
            (6100.0, "元の高さ C#4"),
            (5999.9, "元の高さ C4"),
        ];
        for (base, expected) in cases {
            assert_eq!(
                hover_text(&note(base, None), false, RATE, false),
                expected,
                "base {base}"
            );
        }
    }

    #[test]
    fn hover_text_before_correction_ignores_auto() {
        assert_eq!(
            hover_text(&note(5970.0, Some(5900.0)), false, RATE, false),
            "元の高さ C4 -0.3"
        );
    }

    #[test]
    fn hover_text_after_correction_adds_the_corrected_name() {
        assert_eq!(
            hover_text(&note(5970.0, Some(5900.0)), true, RATE, false),
            "元の高さ C4 -0.3 → B3"
        );
        assert_eq!(
            hover_text(&note(6000.0, Some(6000.0)), true, RATE, false),
            "元の高さ C4 → C4"
        );
    }

    /// 補正後の音名にも、元の音名と同じ決まりのずれが付く (f201 の E1)。
    #[test]
    fn hover_text_after_correction_adds_the_deviation_to_the_corrected_name() {
        let cases: [(f64, &str); 3] = [
            (5940.0, "元の高さ C4 -0.3 → B3 +0.4"),
            (6070.0, "元の高さ C4 -0.3 → C#4 -0.3"),
            (6230.0, "元の高さ C4 -0.3 → D4 +0.3"),
        ];
        for (auto, expected) in cases {
            assert_eq!(
                hover_text(&note(5970.0, Some(auto)), true, RATE, false),
                expected,
                "auto {auto}"
            );
        }
    }

    /// `→` の後ろのずれは、5 セント未満なら省き、半音のちょうど中間は高い方の音名と負のずれにする (f201 の E2)。
    #[test]
    fn hover_text_rounds_the_deviation_after_the_arrow_like_before_it() {
        let cases: [(f64, &str); 8] = [
            (6004.9, "元の高さ C4 → C4"),
            (6005.0, "元の高さ C4 → C4 +0.1"),
            (5995.1, "元の高さ C4 → C4"),
            (5995.0, "元の高さ C4 → C4 -0.1"),
            (6050.0, "元の高さ C4 → C#4 -0.5"),
            (6049.9, "元の高さ C4 → C4 +0.5"),
            (6015.0, "元の高さ C4 → C4 +0.2"),
            (6014.9, "元の高さ C4 → C4 +0.1"),
        ];
        for (auto, expected) in cases {
            assert_eq!(
                hover_text(&note(6000.0, Some(auto)), true, RATE, false),
                expected,
                "auto {auto}"
            );
        }
    }

    /// 補正後の、補正の値がない音符は解析した値、保留の印がある音符も解析した値、手で決めた高さがある音符は手の値 (f201 の E3)。
    #[test]
    fn hover_text_after_correction_shows_the_value_in_effect() {
        assert_eq!(
            hover_text(&note(5970.0, None), true, RATE, false),
            "元の高さ C4 -0.3 → C4 -0.3"
        );
        assert_eq!(
            hover_text(&note(6000.0, None), true, RATE, false),
            "元の高さ C4 → C4"
        );
        let held = Note {
            muted: true,
            pitch_correction_held: true,
            ..note(5970.0, Some(5900.0))
        };
        assert_eq!(
            hover_text(&held, true, RATE, false),
            "元の高さ C4 -0.3 → C4 -0.3\n手で直した音符"
        );
        assert_eq!(
            hover_text(
                &with_manual(note(5970.0, Some(5900.0)), 6200.0),
                true,
                RATE,
                false
            ),
            "元の高さ C4 -0.3 → D4\n手で直した音符"
        );
    }

    /// 補正の前でも、手で決めた高さがある音符には `→` の後ろを出す。 解析した値と同じ高さでも出す (f201 の E4)。
    #[test]
    fn hover_text_before_correction_shows_a_hand_decided_pitch() {
        let cases: [(Note, &str); 4] = [
            (
                with_manual(note(5970.0, None), 5970.0),
                "元の高さ C4 -0.3 → C4 -0.3\n手で直した音符",
            ),
            (
                with_manual(note(6000.0, None), 6000.0),
                "元の高さ C4 → C4\n手で直した音符",
            ),
            (
                with_manual(note(5970.0, Some(5900.0)), 6200.0),
                "元の高さ C4 -0.3 → D4\n手で直した音符",
            ),
            (
                with_manual(note(5970.0, None), 6230.0),
                "元の高さ C4 -0.3 → D4 +0.3\n手で直した音符",
            ),
        ];
        for (made, expected) in cases {
            assert_eq!(hover_text(&made, false, RATE, false), expected);
        }
    }

    /// 音符の元の範囲に重なる、描いたカーブ。
    fn curve_over(made: &Note) -> Option<CurveOverride> {
        let span = CurveSpan::new(vec![
            (SourceFrame(5000), Cents(0.0)),
            (SourceFrame(6000), Cents(-40.0)),
        ]);
        CurveOverride::new(span.into_iter().collect(), made.src)
    }

    /// 補正の前と取り消しの後 (どちらも `applied` が偽) は、手で決めた高さのない音符に `→` を出さない。 補正の後は出す
    /// (f201 の E5)。
    #[test]
    fn hover_text_without_correction_has_no_arrow_without_a_hand_decided_pitch() {
        let base = note(5970.0, None);
        let curve = Note {
            curve_override: curve_over(&base),
            ..base.clone()
        };
        assert!(curve.curve_override.is_some());
        let mut modulation = base.clone();
        modulation.modulation_scale.manual = Some(0.5);
        let muted = Note {
            muted: true,
            ..base.clone()
        };
        let mut placed = base.clone();
        placed.timing.manual = Some(OutputSpan {
            start: TrackFrame(4900),
            len: FrameCount(4800),
        });
        for (name, made) in [
            ("カーブ", curve),
            ("揺れ", modulation),
            ("無音", muted),
            ("位置だけ", placed),
        ] {
            assert_eq!(
                hover_text(&made, false, RATE, false),
                "元の高さ C4 -0.3\n手で直した音符",
                "{name}: 補正の前と取り消しの後"
            );
            assert_eq!(
                hover_text(&made, true, RATE, false),
                "元の高さ C4 -0.3 → C4 -0.3\n手で直した音符",
                "{name}: 補正の後"
            );
        }
    }

    /// `手で直した音符` の行は、白い線の付く音符 (`Note::has_manual_edit`) にいつも出て、値を消すと消える (f201 の E6)。
    #[test]
    fn hover_text_has_the_hand_edited_line_exactly_while_a_hand_value_remains() {
        type Edit = fn(&mut Note);
        const PLAIN: &str = "元の高さ C4 -0.3";
        const EDITED: &str = "元の高さ C4 -0.3\n手で直した音符";
        let cases: [(&str, Edit, Edit, &str); 8] = [
            (
                "center.manual",
                |note| note.center.manual = Some(Cents(6000.0)),
                |note| note.center.manual = None,
                "元の高さ C4 -0.3 → C4\n手で直した音符",
            ),
            (
                "modulation_scale.manual",
                |note| note.modulation_scale.manual = Some(0.5),
                |note| note.modulation_scale.manual = None,
                EDITED,
            ),
            (
                "drift_scale.manual",
                |note| note.drift_scale.manual = Some(0.5),
                |note| note.drift_scale.manual = None,
                EDITED,
            ),
            (
                "gain_db.manual",
                |note| note.gain_db.manual = Some(-3.0),
                |note| note.gain_db.manual = None,
                EDITED,
            ),
            (
                "timing.manual",
                |note| {
                    note.timing.manual = Some(OutputSpan {
                        start: TrackFrame(4900),
                        len: FrameCount(4800),
                    });
                },
                |note| note.timing.manual = None,
                EDITED,
            ),
            (
                "muted",
                |note| note.muted = true,
                |note| note.muted = false,
                EDITED,
            ),
            (
                "curve_override",
                |note| note.curve_override = curve_over(note),
                |note| note.curve_override = None,
                EDITED,
            ),
            (
                "boundaries_edited",
                |note| note.boundaries_edited = true,
                |note| note.boundaries_edited = false,
                EDITED,
            ),
        ];
        for (name, set, clear, expected) in cases {
            let mut made = note(5970.0, None);
            set(&mut made);
            assert_eq!(hover_text(&made, false, RATE, false), expected, "{name}");
            clear(&mut made);
            assert_eq!(
                hover_text(&made, false, RATE, false),
                PLAIN,
                "{name}: 消した後"
            );
        }

        // 2 つの値は、片方を消しても行が残り、両方消すと消える
        let mut two = note(5970.0, None);
        two.muted = true;
        two.gain_db.manual = Some(-3.0);
        two.muted = false;
        assert_eq!(hover_text(&two, false, RATE, false), EDITED);
        two.gain_db.manual = None;
        assert_eq!(hover_text(&two, false, RATE, false), PLAIN);

        // 補正だけの音符 (高さの補正の値、タイミングの補正の値) には出ない
        assert_eq!(
            hover_text(&note(5970.0, Some(5900.0)), true, RATE, false),
            "元の高さ C4 -0.3 → B3"
        );
        assert_eq!(
            hover_text(&shifted(1680), false, RATE, false),
            "元の高さ C4 -0.3\nタイミング +35 ms"
        );
    }

    /// 4 行がすべて当てはまる音符の行の順 (f201 の E7)。
    #[test]
    fn hover_text_orders_pitch_hand_edited_timing_and_stretch_warning() {
        let made = with_manual(shifted(1680), 6200.0);
        assert_eq!(
            hover_text(&made, true, RATE, true),
            "元の高さ C4 -0.3 → D4\n手で直した音符\nタイミング +35 ms\n伸び縮みが大きいため、不自然に聞こえることがあります"
        );
    }

    #[test]
    fn hover_text_with_a_stretch_warning_adds_the_second_line() {
        assert_eq!(
            hover_text(&note(5970.0, None), false, RATE, true),
            "元の高さ C4 -0.3\n伸び縮みが大きいため、不自然に聞こえることがあります"
        );
        assert_eq!(
            hover_text(&note(5970.0, Some(5900.0)), true, RATE, true),
            "元の高さ C4 -0.3 → B3\n伸び縮みが大きいため、不自然に聞こえることがあります"
        );
    }

    /// 元の開始 (4800 フレーム) から `shift` フレームずれた開始の、タイミングの自動の値を持つ音符。
    fn shifted(shift: i64) -> Note {
        let mut made = note(5970.0, None);
        made.timing.quantize = Some(OutputSpan {
            start: TrackFrame(4800 + shift),
            len: FrameCount(4800),
        });
        made
    }

    #[test]
    fn timing_shift_text_rounds_the_shift_to_milliseconds_and_adds_its_sign() {
        let cases: [(u32, i64, Option<&str>); 11] = [
            (48000, 0, None),
            (48000, 23, None),
            (48000, 24, Some("タイミング +1 ms")),
            (48000, -23, None),
            (48000, -24, Some("タイミング -1 ms")),
            (48000, 1680, Some("タイミング +35 ms")),
            (48000, -1680, Some("タイミング -35 ms")),
            (44100, 22, None),
            (44100, 23, Some("タイミング +1 ms")),
            (44100, -22, None),
            (44100, -23, Some("タイミング -1 ms")),
        ];
        for (sample_rate, shift, expected) in cases {
            assert_eq!(
                timing_shift_text(&shifted(shift), sample_rate).as_deref(),
                expected,
                "{sample_rate} Hz、{shift} フレーム"
            );
        }
    }

    #[test]
    fn timing_shift_text_is_none_without_an_auto_start_that_moved() {
        // 自動の値がない
        assert_eq!(timing_shift_text(&note(5970.0, None), RATE), None);
        // 開始が同じで、長さだけが違う
        let mut stretched = shifted(0);
        stretched.timing.quantize = Some(OutputSpan {
            start: TrackFrame(4800),
            len: FrameCount(9600),
        });
        assert_eq!(timing_shift_text(&stretched, RATE), None);
        // 手で決めた音符は、自動の値が残っていても出さない
        let mut placed = shifted(1680);
        placed.timing.manual = Some(OutputSpan {
            start: TrackFrame(4800 + 1680),
            len: FrameCount(4800),
        });
        assert_eq!(timing_shift_text(&placed, RATE), None);
    }

    #[test]
    fn the_stretch_warning_of_the_note_hover_drops_only_the_last_period() {
        assert_eq!(
            STRETCH_WARNING_HINT,
            "伸び縮みが大きいため、不自然に聞こえることがあります"
        );
        assert_eq!(
            STRETCH_WARNING_TEXT,
            "伸び縮みが大きいため、不自然に聞こえることがあります。"
        );
    }

    #[test]
    fn hover_text_puts_the_timing_line_before_the_stretch_warning() {
        assert_eq!(
            hover_text(&shifted(1680), false, RATE, false),
            "元の高さ C4 -0.3\nタイミング +35 ms"
        );
        assert_eq!(
            hover_text(&shifted(-1680), true, RATE, true),
            "元の高さ C4 -0.3 → C4 -0.3\nタイミング -35 ms\n伸び縮みが大きいため、不自然に聞こえることがあります"
        );
    }

    #[test]
    fn shows_check_accepts_within_five_cents_of_the_target() {
        // 目標の高さは半音の上 (6200) とは限らない (隣に従う音符の 5545)
        let cases: [(f64, f64, bool); 10] = [
            (6200.0, 6200.0, true),
            (6200.0, 6205.0, true),
            (6200.0, 6205.1, false),
            (6200.0, 6195.0, true),
            (6200.0, 6194.9, false),
            (5545.0, 5545.0, true),
            (5545.0, 5550.0, true),
            (5545.0, 5550.1, false),
            (5545.0, 5540.0, true),
            (5545.0, 5539.9, false),
        ];
        for (target, effective, expected) in cases {
            assert_eq!(
                shows_check(&note(5000.0, Some(effective)), Cents(target)),
                expected,
                "target {target} effective {effective}"
            );
        }
    }

    /// `note` 1 つだけの解析結果 (48000 Hz) で、チェックが付くか。
    fn is_checked(note: Note, key: Option<MusicalKey>) -> bool {
        let id = note.id;
        let phrase = Phrase::new(vec![note]);
        assert!(phrase.is_some());
        let analysis = VocalAnalysis {
            frames: AnalysisHash([0; 32]),
            phrases: phrase.into_iter().map(Arc::new).collect(),
            next_note_id: NoteId(2),
        };
        checked_notes(&analysis, 48000, key).contains(&id)
    }

    #[test]
    fn shows_check_without_key_accepts_within_five_cents_of_a_semitone() {
        let cases: [(f64, bool); 5] = [
            (6005.0, true),
            (6005.1, false),
            (5995.0, true),
            (5994.9, false),
            (6000.0, true),
        ];
        for (effective, expected) in cases {
            assert_eq!(
                is_checked(note(effective, Some(effective)), None),
                expected,
                "effective {effective}"
            );
        }
    }

    #[test]
    fn shows_check_with_key_requires_a_scale_tone() {
        let c_major = MusicalKey::new(0, KeyMode::Major);
        assert!(c_major.is_some());
        // 音符は 100 ms (150 ms 未満) なので、キーにない半音は目標にならない
        let cases: [(f64, bool); 4] = [
            (6200.0, true),
            (6100.0, false),
            (6205.0, true),
            (6205.1, false),
        ];
        for (effective, expected) in cases {
            assert_eq!(
                is_checked(note(effective, Some(effective)), c_major),
                expected,
                "effective {effective}"
            );
        }
    }

    #[test]
    fn shows_check_is_false_for_hand_edited_notes_only() {
        let base = note(6000.0, Some(6000.0));
        let target = Cents(6000.0);
        assert!(shows_check(&base, target), "手で直していない音符は真");
        assert!(
            !shows_check(&with_manual(base.clone(), 6000.0), target),
            "center.manual ありは偽"
        );
        let muted = Note {
            muted: true,
            ..base.clone()
        };
        assert!(!shows_check(&muted, target), "muted は偽");
        let span = CurveSpan::new(vec![
            (SourceFrame(5000), Cents(0.0)),
            (SourceFrame(6000), Cents(-40.0)),
        ]);
        assert!(span.is_some());
        let curve = CurveOverride::new(span.into_iter().collect(), base.src);
        assert!(curve.is_some());
        let with_curve = Note {
            curve_override: curve,
            ..base.clone()
        };
        assert!(!shows_check(&with_curve, target), "curve_override ありは偽");
        let scaled = |manual: f64| {
            let mut note = base.clone();
            note.modulation_scale.manual = Some(manual);
            note
        };
        assert!(!shows_check(&scaled(0.5), target), "揺れ 50% は偽");
        assert!(shows_check(&scaled(1.0), target), "揺れ 100% は真");
        let timing_only = Note {
            timing: TimingLayers {
                base: base.timing.base,
                quantize: None,
                manual: Some(OutputSpan {
                    start: TrackFrame(4900),
                    len: FrameCount(4800),
                }),
            },
            ..base.clone()
        };
        assert!(
            shows_check(&timing_only, target),
            "timing.manual だけなら真"
        );
        let boundaries_only = Note {
            boundaries_edited: true,
            ..base.clone()
        };
        assert!(shows_check(&boundaries_only, target), "境界の印だけなら真");
        let mut gain_only = base.clone();
        gain_only.gain_db.manual = Some(-3.0);
        assert!(shows_check(&gain_only, target), "gain_db.manual だけなら真");
    }

    /// 歌のトラック (識別子 1) と、もう 1 つのトラック (識別子 2) に、それぞれ音符 1 つの解析結果を持たせた版。
    /// `record` が真なら自動補正の記録を付ける。
    fn document(first: Note, second: Note, record: bool) -> Document {
        let mut document = Document::new();
        for (role, note) in [
            (TrackRole::CoverVocal, first),
            (TrackRole::CoverVocal, second),
        ] {
            document = document.with_track_added(role, SourceHash([0; 32]), String::new());
            let id = TrackId(document.next_track_id().0 - 1);
            let phrase = Phrase::new(vec![note]);
            assert!(phrase.is_some());
            let analysis = VocalAnalysis {
                frames: AnalysisHash([0; 32]),
                phrases: phrase.into_iter().map(Arc::new).collect(),
                next_note_id: NoteId(2),
            };
            let replaced = document.with_track_analysis(id, Some(analysis));
            assert!(replaced.is_some());
            document = replaced.unwrap_or(document);
        }
        if record {
            document = document.with_auto_pitch(Some(AutoPitchRecord {
                tracks: [(
                    TrackId(1),
                    TrackCorrection {
                        key: None,
                        timing: None,
                    },
                )]
                .into(),
                reanalyzed: false,
            }));
        }
        document
    }

    #[test]
    fn correction_applied_needs_a_record_and_an_auto_note_on_the_track() {
        let with_auto = note(6000.0, Some(6100.0));
        let without_auto = note(6000.0, None);
        // 記録なし・auto ありの音符 → 偽
        let no_record = document(with_auto.clone(), without_auto.clone(), false);
        assert!(!correction_applied(&no_record, TrackId(1)));
        // 記録あり・表示対象のトラックに auto の音符 → 真
        let recorded = document(with_auto.clone(), without_auto.clone(), true);
        assert!(correction_applied(&recorded, TrackId(1)));
        // 記録あり・表示対象のトラックに auto なし (ほかのトラックだけ auto あり) → 偽
        assert!(!correction_applied(&recorded, TrackId(2)));
        // 記録あり・auto を持つ音符が center.manual も持つだけ → 真
        let manual_too = document(with_manual(with_auto.clone(), 6200.0), without_auto, true);
        assert!(correction_applied(&manual_too, TrackId(1)));
        // 補正率 0% (auto == base) → 真
        let zero_amount = document(note(6000.0, Some(6000.0)), note(6000.0, None), true);
        assert!(correction_applied(&zero_amount, TrackId(1)));
        // 存在しないトラック ID → 偽
        assert!(!correction_applied(&recorded, TrackId(99)));
    }
}
