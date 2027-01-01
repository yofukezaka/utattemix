//! 移調量の有効な値とコマンド (#495、feature doc f231) の T1〜T8・T11 と、推定の使い回し。 期待値は literal。

use std::sync::Arc;

use vox_io::PcmPins;
use vox_model::Source;

use crate::autosave_tests::{AutosaveRig, s};
use crate::project_tests::Rig as ProjectRig;
use crate::recovery_tests::{App, Writer};
use crate::render_playback_tests::{Rig as EditRig, phrases_with, raise};
use crate::test_support::{
    TempDir, base_note, config, l1_wav, mark_source, silent_source, wait_idle,
};
use crate::timed_playback_tests::{marked, show_and_wait};
use crate::{
    AnalysisHash, Cents, Command, Document, EffectiveRival, EffectiveTranspose, ExistingDest,
    ExportChannels, ExportFormat, ExportSettings, FrameCount, FrameOffset, MissingKind, Note,
    NoteId, Phrase, RateChoice, ReportOutcome, Session, SourceHash, TrackId, TrackRole,
    TransposeSemitones, VocalAnalysis,
};

// ---- 治具 ----

const OWN: TrackRole = TrackRole::CoverVocal;
const REFERENCE: TrackRole = TrackRole::OriginalVocal;

const T1: TrackId = TrackId(1);
const T2: TrackId = TrackId(2);
const T3: TrackId = TrackId(3);

/// `vox-analysis` の推定のテストの旋律と同じ高さ (6000 セントからの差)。
const STEPS: [f64; 24] = [
    0.0, 200.0, 400.0, 400.0, 200.0, 0.0, 700.0, 700.0, 900.0, 700.0, 400.0, 200.0, 0.0, 0.0,
    200.0, 400.0, 500.0, 400.0, 200.0, 0.0, -500.0, -300.0, 0.0, 0.0,
];

/// 旋律の音符 1 つの長さ (48000 Hz で 0.5 秒)。
const HALF_SECOND: u64 = 24_000;

/// `count` 個の音符を持つ解析結果。 長さは `len` フレーム、高さは旋律の繰り返しに `cents` を足したもの。
fn song(count: usize, len: u64, cents: f64) -> VocalAnalysis {
    let notes = (0..count)
        .map(|index| {
            let start = index as u64 * len;
            let mut note = base_note(index as u64 + 1, start, start + len);
            note.center.base = Cents(6000.0 + STEPS[index % STEPS.len()] + cents);
            note
        })
        .collect();
    analysis_of(notes)
}

fn analysis_of(notes: Vec<Note>) -> VocalAnalysis {
    let next_note_id = NoteId(notes.len() as u64 + 1);
    VocalAnalysis {
        frames: AnalysisHash([0xcd; 32]),
        phrases: vec![Arc::new(Phrase::new(notes).expect("順に並んだ音符"))],
        next_note_id,
    }
}

/// 24 個の旋律 (0.5 秒ずつ) の高さを `cents` 動かしたもの。
fn shifted(cents: f64) -> VocalAnalysis {
    song(24, HALF_SECOND, cents)
}

fn melody() -> VocalAnalysis {
    shifted(0.0)
}

/// すべての音符を `edit` (添字と音符) で書き換えた解析結果。
fn edited(analysis: VocalAnalysis, edit: impl Fn(usize, &mut Note)) -> VocalAnalysis {
    let mut notes: Vec<Note> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().to_vec())
        .collect();
    for (index, note) in notes.iter_mut().enumerate() {
        edit(index, note);
    }
    analysis_of(notes)
}

/// 先頭の `count` 個の音符を無音にする。
fn muted(analysis: VocalAnalysis, count: usize) -> VocalAnalysis {
    edited(analysis, |index, note| note.muted = index < count)
}

/// `(役割, 音源の番号, 解析結果)` のトラックを順に持つ版。 識別子は 1 から。
fn document(tracks: &[(TrackRole, u8, Option<VocalAnalysis>)]) -> Document {
    let mut doc = Document::new();
    for (role, byte, analysis) in tracks {
        let id = doc.next_track_id();
        doc = doc
            .with_track_added(*role, SourceHash([*byte; 32]), format!("t{}", id.0))
            .with_track_analysis(id, analysis.clone())
            .expect("加えたトラックがある");
    }
    doc
}

/// お手本 (トラック 1、音源 2) と自分の歌 (トラック 2、音源 1) の版。
fn pair(reference: VocalAnalysis, own: VocalAnalysis) -> Document {
    document(&[(REFERENCE, 2, Some(reference)), (OWN, 1, Some(own))])
}

fn with_analysis(doc: &Document, id: TrackId, analysis: Option<VocalAnalysis>) -> Document {
    doc.with_track_analysis(id, analysis)
        .expect("トラックがある")
}

/// 音源 1〜3 (48000 Hz) と 4 (44100 Hz) を登録したセッション。 版は `reset` と `push` で直に置く。
struct Fixture {
    // セッション (メモリマップを持つ) を、一時フォルダより先に解放する
    session: Session,
    tmp: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Fixture {
        let tmp = TempDir::new(label);
        let mut session = Session::new(config(tmp.cache_dir()));
        for (byte, rate) in [(1, 48000), (2, 48000), (3, 48000), (4, 44100)] {
            let (source, pcm, peaks) = silent_source(&tmp, byte, rate, 576_000);
            session.registry_mut_for_test().register(source, pcm, peaks);
        }
        Fixture { session, tmp }
    }

    /// 音源 8 を、印のない参照切れ (48000 Hz) として登録する。
    fn register_missing_source(&mut self) {
        let path = self.tmp.path().join("gone.wav");
        self.session.registry_mut_for_test().register_missing(
            Source {
                hash: SourceHash([8; 32]),
                path: path.clone(),
                sample_rate: 48000,
                channels: 1,
                frames: FrameCount(576_000),
                generated: None,
            },
            MissingKind::NotFound { path },
            Arc::new(PcmPins::new()).pin(&self.tmp.cache_dir(), SourceHash([8; 32])),
        );
    }

    /// 音源 `byte` に分離の印を付ける (版は変えない)。
    fn mark_source(&mut self, byte: u8) {
        mark_source(self.session.registry_mut_for_test(), byte);
    }

    /// 履歴が空の `doc` にする。
    fn reset(&mut self, doc: Document) {
        self.session.reset_for_test(doc);
    }

    /// `doc` を履歴に積む。
    fn push(&mut self, doc: Document) {
        self.session.push_version_for_test(doc);
    }

    fn current(&self) -> Document {
        (**self.session.committed_document()).clone()
    }

    fn value(&self) -> Option<EffectiveTranspose> {
        self.session.effective_transpose()
    }

    /// `doc` を置いたときの有効な値。
    fn value_of(&mut self, doc: Document) -> Option<EffectiveTranspose> {
        self.reset(doc);
        self.value()
    }

    fn estimations(&self) -> usize {
        self.session.transpose_estimations_for_test()
    }

    fn collections(&self) -> usize {
        self.session.transpose_collections_for_test()
    }

    #[track_caller]
    fn apply(&mut self, command: Command) {
        assert!(
            self.session.apply(command.clone()),
            "適用できる: {command:?}"
        );
    }
}

fn semitones(value: i32) -> TransposeSemitones {
    TransposeSemitones::new(value).expect("範囲の中")
}

/// 自信のある推定値。
fn estimated(value: i32) -> Option<EffectiveTranspose> {
    Some(EffectiveTranspose::Estimated {
        semitones: semitones(value),
        confident: true,
        rival: None,
    })
}

/// 自信がなく、迷う相手がある推定値。
fn unsure(value: i32, other: i32, percent: i32) -> Option<EffectiveTranspose> {
    Some(EffectiveTranspose::Estimated {
        semitones: semitones(value),
        confident: false,
        rival: Some(EffectiveRival {
            semitones: semitones(other),
            percent,
        }),
    })
}

fn manual(value: i32) -> Option<EffectiveTranspose> {
    Some(EffectiveTranspose::Manual(semitones(value)))
}

fn set(semitones: i32) -> Command {
    Command::SetTransposeSemitones { semitones }
}

#[test]
fn the_semitones_of_both_kinds_are_returned() {
    let manual_value = EffectiveTranspose::Manual(semitones(-3));
    assert_eq!(manual_value.semitones().get(), -3);
    let estimated_value = EffectiveTranspose::Estimated {
        semitones: semitones(7),
        confident: false,
        rival: None,
    };
    assert_eq!(estimated_value.semitones().get(), 7);
}

// ---- T1 向きと使う高さ ----

#[test]
fn t1_the_value_is_own_minus_reference() {
    let mut fx = Fixture::new("transpose-t1-sign");
    assert_eq!(fx.value_of(pair(melody(), shifted(-300.0))), estimated(-3));
    assert_eq!(fx.value_of(pair(melody(), shifted(200.0))), estimated(2));
    // 半音の間の歌は、自信がない
    assert_eq!(fx.value_of(pair(melody(), shifted(45.0))), unsure(0, 1, 45));
}

#[test]
fn t13_the_rival_is_passed_on_with_the_estimate() {
    let mut fx = Fixture::new("transpose-t13-rival");
    assert_eq!(
        fx.value_of(pair(melody(), shifted(-255.0))),
        unsure(-3, -2, 45)
    );
    assert_eq!(
        fx.value_of(pair(melody(), shifted(245.0))),
        unsure(2, 3, 45)
    );
    // 使い回した値にも、相手が付く
    assert_eq!(fx.value(), unsure(2, 3, 45));
}

#[test]
fn t1_the_reference_is_read_with_its_hand_set_pitches() {
    let mut fx = Fixture::new("transpose-t1-reference-manual");
    let raised = edited(melody(), |_, note| {
        note.center.manual = Some(Cents(note.center.base.0 + 100.0));
    });
    assert_eq!(fx.value_of(pair(raised, shifted(-300.0))), estimated(-4));
}

#[test]
fn t1_muted_reference_notes_are_not_used() {
    let mut fx = Fixture::new("transpose-t1-reference-muted");
    assert_eq!(fx.value_of(pair(muted(melody(), 5), shifted(-300.0))), None);
    assert_eq!(
        fx.value_of(pair(muted(melody(), 4), shifted(-300.0))),
        estimated(-3)
    );
}

#[test]
fn t1_own_notes_are_read_with_the_analyzed_pitch() {
    let mut fx = Fixture::new("transpose-t1-own-base");
    let corrected = edited(shifted(-300.0), |index, note| {
        if index % 2 == 0 {
            note.center.manual = Some(Cents(note.center.base.0 + 700.0));
        }
        note.center.auto = Some(Cents(note.center.base.0 + 500.0));
    });
    assert_eq!(fx.value_of(pair(melody(), corrected)), estimated(-3));
}

#[test]
fn t1_muted_own_notes_are_not_used() {
    let mut fx = Fixture::new("transpose-t1-own-muted");
    assert_eq!(fx.value_of(pair(melody(), muted(shifted(-300.0), 5))), None);
    assert_eq!(
        fx.value_of(pair(melody(), muted(shifted(-300.0), 4))),
        estimated(-3)
    );
}

// ---- T2 自分の歌の選び方 ----

/// 合計 10.0 秒 (48000 Hz、480000 フレーム) の歌。 お手本より 3 半音低い。
fn ten_seconds_at_48000() -> VocalAnalysis {
    song(20, 24_000, -300.0)
}

/// 合計 10.5 秒 (44100 Hz、463050 フレーム) の歌。 お手本より 2 半音高い。
fn ten_and_a_half_seconds_at_44100() -> VocalAnalysis {
    song(21, 22_050, 200.0)
}

/// お手本と、自分の歌の 2 本 (`(音源の番号, 解析結果)`) の版。
fn two_owns(first: (u8, VocalAnalysis), second: (u8, VocalAnalysis)) -> Document {
    document(&[
        (REFERENCE, 2, Some(melody())),
        (OWN, first.0, Some(first.1)),
        (OWN, second.0, Some(second.1)),
    ])
}

#[test]
fn t2_the_own_track_that_is_longest_in_seconds_is_used() {
    let mut fx = Fixture::new("transpose-t2-seconds");
    let short = (1, ten_seconds_at_48000());
    let long = (4, ten_and_a_half_seconds_at_44100());
    assert_eq!(
        fx.value_of(two_owns(short.clone(), long.clone())),
        estimated(2)
    );
    assert_eq!(fx.value_of(two_owns(long, short)), estimated(2));
}

#[test]
fn t2_equal_lengths_take_the_first_track() {
    let mut fx = Fixture::new("transpose-t2-equal");
    // どちらも 10.0 秒
    let low = (1, ten_seconds_at_48000());
    let high = (4, song(20, 22_050, 200.0));
    assert_eq!(
        fx.value_of(two_owns(low.clone(), high.clone())),
        estimated(-3)
    );
    assert_eq!(fx.value_of(two_owns(high, low)), estimated(2));
}

#[test]
fn t2_rounding_does_not_change_the_order_of_equal_lengths() {
    let mut fx = Fixture::new("transpose-t2-rounding");
    // どちらも 10.0 秒。 音符ごとに秒にして足すと、0.1 秒 100 個は 10.0 より小さくなる
    let many = (1, song(100, 4_800, -300.0));
    let few = (4, song(20, 22_050, 200.0));
    assert_eq!(fx.value_of(two_owns(many, few)), estimated(-3));
}

#[test]
fn t2_mute_visibility_solo_and_a_missing_source_do_not_change_the_choice() {
    let mut fx = Fixture::new("transpose-t2-flags");
    fx.register_missing_source();
    let short = (1, ten_seconds_at_48000());
    // 長いほうは参照切れの音源 (48000 Hz で 10.5 秒)
    let long = (8, song(21, 24_000, 200.0));
    fx.reset(two_owns(short, long));
    assert_eq!(fx.value(), estimated(2));

    fx.apply(Command::SetMute {
        track: T3,
        on: true,
    });
    assert_eq!(fx.value(), estimated(2), "ミュート");
    fx.apply(Command::SetVisible {
        track: T3,
        visible: false,
    });
    assert_eq!(fx.value(), estimated(2), "非表示");
    fx.apply(Command::SetSolo {
        track: T2,
        on: true,
    });
    assert_eq!(fx.value(), estimated(2), "ソロ");
}

#[test]
fn t2_muting_notes_shortens_the_track() {
    let mut fx = Fixture::new("transpose-t2-muted");
    let short = (1, ten_seconds_at_48000());
    let long = |count| (4, muted(ten_and_a_half_seconds_at_44100(), count));
    // 短いほうが先: 1 個無音にすると同じ 10.0 秒になり、先のトラックに替わる
    assert_eq!(fx.value_of(two_owns(short.clone(), long(0))), estimated(2));
    assert_eq!(fx.value_of(two_owns(short.clone(), long(1))), estimated(-3));
    // 長いほうが先: 1 個では同じ長さで替わらず、2 個で替わる
    assert_eq!(fx.value_of(two_owns(long(1), short.clone())), estimated(2));
    assert_eq!(fx.value_of(two_owns(long(2), short)), estimated(-3));
}

#[test]
fn t2_only_analyzed_cover_vocals_with_a_registered_source_are_own() {
    let mut fx = Fixture::new("transpose-t2-candidates");
    // 未解析の歌ってみたボーカルが先にあっても、解析済みのほうを使う
    let doc = document(&[
        (REFERENCE, 2, Some(melody())),
        (OWN, 3, None),
        (OWN, 1, Some(shifted(-300.0))),
    ]);
    assert_eq!(fx.value_of(doc), estimated(-3), "未解析");

    // 登録のない音源 (番号 77) のトラックは、長くても使わない
    let unregistered = (77, song(48, HALF_SECOND, 200.0));
    let doc = two_owns(unregistered.clone(), (1, shifted(-300.0)));
    assert_eq!(fx.value_of(doc), estimated(-3), "登録なし");
    let doc = document(&[
        (REFERENCE, 2, Some(melody())),
        (OWN, unregistered.0, Some(unregistered.1)),
    ]);
    assert_eq!(fx.value_of(doc), None, "登録なしだけ");

    // 歌ってみたボーカルでないトラックは、長くても自分の歌にしない
    let doc = document(&[
        (REFERENCE, 2, Some(melody())),
        (REFERENCE, 3, Some(song(48, HALF_SECOND, 200.0))),
        (TrackRole::Karaoke, 3, Some(song(48, HALF_SECOND, 200.0))),
        (OWN, 1, Some(shifted(-300.0))),
    ]);
    assert_eq!(fx.value_of(doc), estimated(-3), "役割");
}

#[test]
fn t2_a_reference_with_an_unregistered_source_gives_no_value() {
    let mut fx = Fixture::new("transpose-t2-reference-unregistered");
    let doc = document(&[(REFERENCE, 77, Some(melody())), (OWN, 1, Some(melody()))]);
    assert_eq!(fx.value_of(doc), None);
}

// ---- T3 計算し直し ----

#[test]
fn t3_the_value_appears_when_both_songs_are_analyzed() {
    let mut fx = Fixture::new("transpose-t3-order");
    let empty = document(&[(REFERENCE, 2, None), (OWN, 1, None)]);
    let reference = (T1, melody());
    let own = (T2, shifted(-300.0));
    for (first, second) in [
        (reference.clone(), own.clone()),
        (own.clone(), reference.clone()),
    ] {
        fx.reset(empty.clone());
        assert_eq!(fx.value(), None);
        let one = with_analysis(&empty, first.0, Some(first.1));
        fx.push(one.clone());
        assert_eq!(fx.value(), None, "1 本目の解析の後 ({:?} が先)", first.0);
        fx.push(with_analysis(&one, second.0, Some(second.1)));
        assert_eq!(
            fx.value(),
            estimated(-3),
            "2 本目の解析の後 ({:?} が先)",
            first.0
        );
    }
}

#[test]
fn t3_the_value_follows_reanalysis_track_changes_undo_and_redo() {
    let mut fx = Fixture::new("transpose-t3-changes");
    fx.reset(pair(melody(), shifted(-300.0)));
    assert_eq!(fx.value(), estimated(-3));

    // 解析し直し
    let reanalyzed = with_analysis(&fx.current(), T2, Some(shifted(200.0)));
    fx.push(reanalyzed);
    assert_eq!(fx.value(), estimated(2), "解析し直し");

    // より長いトラックの追加
    let longer = fx
        .current()
        .with_track_added(OWN, SourceHash([3; 32]), "long".to_string());
    let longer = with_analysis(&longer, T3, Some(song(25, HALF_SECOND, 500.0)));
    fx.push(longer);
    assert_eq!(fx.value(), estimated(5), "追加");

    fx.apply(Command::RemoveTrack { track: T3 });
    assert_eq!(fx.value(), estimated(2), "削除");

    assert!(fx.session.undo());
    assert_eq!(fx.value(), estimated(5), "元に戻す");
    assert!(fx.session.redo());
    assert_eq!(fx.value(), estimated(2), "やり直す");
}

#[test]
fn t3_a_mark_on_the_source_switches_the_reference() {
    let mut fx = Fixture::new("transpose-t3-mark");
    fx.reset(document(&[
        (REFERENCE, 2, Some(melody())),
        (REFERENCE, 3, Some(shifted(100.0))),
        (OWN, 1, Some(shifted(-300.0))),
    ]));
    assert_eq!(fx.value(), estimated(-3));

    // 版は同じまま、先のお手本の音源が分離で作ったものになる
    fx.mark_source(2);
    assert_eq!(fx.value(), estimated(-4));
}

#[test]
fn t3_an_unanalyzed_reference_is_not_replaced_by_another() {
    let mut fx = Fixture::new("transpose-t3-unanalyzed-reference");
    let doc = document(&[
        (REFERENCE, 2, None),
        (REFERENCE, 3, Some(melody())),
        (OWN, 1, Some(shifted(-300.0))),
    ]);
    assert_eq!(fx.value_of(doc), None);
}

#[test]
fn t3_the_value_waits_for_the_commit_of_a_drag() {
    let mut fx = Fixture::new("transpose-t3-drag");
    fx.reset(pair(melody(), shifted(-300.0)));
    assert_eq!(fx.value(), estimated(-3));

    assert!(fx.session.begin_transaction());
    let raised = edited(melody(), |_, note| {
        note.center.manual = Some(Cents(note.center.base.0 + 100.0));
    });
    let draft = with_analysis(&fx.current(), T1, Some(raised));
    fx.session.set_transaction_draft_for_test(draft);
    assert_eq!(fx.value(), estimated(-3), "確定の前");

    assert!(fx.session.commit_transaction());
    assert_eq!(fx.value(), estimated(-4), "確定の後");
}

// ---- T4 手の値が残る ----

#[test]
fn t4_the_manual_value_survives_reanalysis_and_replacing_the_original() {
    let mut fx = Fixture::new("transpose-t4");
    fx.reset(pair(melody(), shifted(-300.0)));
    fx.apply(set(7));
    assert_eq!(fx.value(), manual(7));

    let reanalyzed = with_analysis(&fx.current(), T2, Some(shifted(200.0)));
    fx.push(reanalyzed);
    assert_eq!(fx.value(), manual(7), "解析し直し");

    // オリジナルを別の曲に入れ替える
    fx.apply(Command::RemoveTrack { track: T1 });
    assert_eq!(fx.value(), manual(7), "オリジナルの全削除");
    let replaced =
        fx.current()
            .with_track_added(REFERENCE, SourceHash([3; 32]), "other".to_string());
    let replaced = with_analysis(&replaced, T3, Some(shifted(100.0)));
    fx.push(replaced);
    assert_eq!(fx.value(), manual(7), "入れ替え");

    // 自動に戻すと、今の音符の推定値になる
    fx.apply(Command::ResetTransposeSemitones);
    assert_eq!(fx.value(), estimated(1));

    // 推定できる音符がなければ、値はない
    fx.apply(set(7));
    fx.apply(Command::RemoveTrack { track: T3 });
    assert_eq!(fx.value(), manual(7));
    fx.apply(Command::ResetTransposeSemitones);
    assert_eq!(fx.value(), None);
}

// ---- T5 範囲 ----

#[test]
fn t5_only_values_in_the_range_are_accepted() {
    let mut fx = Fixture::new("transpose-t5");
    fx.reset(Document::new());
    for outside in [-25, 25] {
        assert!(!fx.session.apply(set(outside)), "{outside}");
        assert_eq!(fx.session.history_len(), 0, "{outside}");
        assert_eq!(fx.value(), None, "{outside}");
    }
    for (count, edge) in [(1, -24), (2, 24)] {
        assert!(fx.session.apply(set(edge)), "{edge}");
        assert_eq!(fx.session.history_len(), count, "{edge}");
        assert_eq!(fx.value(), manual(edge), "{edge}");
    }
    // 手の値があるときも、範囲の外は端に寄せない
    for outside in [-25, 25] {
        assert!(!fx.session.apply(set(outside)), "{outside}");
        assert_eq!(fx.session.history_len(), 2, "{outside}");
        assert_eq!(fx.value(), manual(24), "{outside}");
    }
}

// ---- T6 元に戻す ----

#[test]
fn t6_each_command_is_one_undo_step() {
    let mut fx = Fixture::new("transpose-t6-undo");
    fx.reset(pair(melody(), shifted(-300.0)));
    assert_eq!(fx.value(), estimated(-3));

    // 推定値と同じ数でも、手の値になる
    fx.apply(set(-3));
    assert_eq!(fx.session.history_len(), 1);
    assert_eq!(fx.value(), manual(-3));

    fx.apply(set(-2));
    assert_eq!(fx.session.history_len(), 2);
    assert_eq!(fx.value(), manual(-2));

    fx.apply(Command::ResetTransposeSemitones);
    assert_eq!(fx.session.history_len(), 3);
    assert_eq!(fx.value(), estimated(-3));

    assert!(fx.session.undo());
    assert_eq!(fx.value(), manual(-2));
    assert!(fx.session.undo());
    assert_eq!(fx.value(), manual(-3));
    assert!(fx.session.undo());
    assert_eq!(fx.value(), estimated(-3));
    assert!(fx.session.redo());
    assert_eq!(fx.value(), manual(-3));
}

#[test]
fn t6_commands_that_change_nothing_are_not_pushed() {
    let mut fx = Fixture::new("transpose-t6-same");
    fx.reset(Document::new());
    assert!(!fx.session.apply(Command::ResetTransposeSemitones));
    assert_eq!(fx.session.history_len(), 0);

    fx.apply(set(0));
    assert!(!fx.session.apply(set(0)));
    assert_eq!(fx.session.history_len(), 1);
}

#[test]
fn t6_the_commands_clear_the_alignment_reports() {
    let mut fx = Fixture::new("transpose-t6-reports");
    fx.reset(pair(melody(), melody()));
    for command in [set(5), Command::ResetTransposeSemitones] {
        fx.session
            .report_alignment_for_test(T2, ReportOutcome::InPlace);
        assert_eq!(fx.session.alignment_reports().len(), 1, "前提");
        fx.apply(command.clone());
        assert_eq!(fx.session.alignment_reports(), [], "{command:?}");
    }
}

#[test]
fn t6_commands_during_a_transaction_are_applied_after_commit() {
    for command in [set(5), Command::ResetTransposeSemitones] {
        let mut fx = Fixture::new("transpose-t6-transaction");
        let doc = document(&[(OWN, 1, None)]).with_transpose_semitones(Some(semitones(1)));
        fx.reset(doc);

        assert!(fx.session.begin_transaction());
        fx.session.update_transaction(Command::SetVolume {
            track: T1,
            db: -6.0,
        });
        // 最中は保留され、false。 仮の版の更新でも受けない
        assert!(!fx.session.apply(command.clone()));
        fx.session.update_transaction(command.clone());
        fx.session.update_transaction_from_base(command.clone());
        assert_eq!(
            fx.session.document().transpose_semitones(),
            Some(semitones(1))
        );
        assert_eq!(fx.value(), manual(1), "{command:?}");
        assert!(fx.session.commit_transaction());
        let expected = match command {
            Command::SetTransposeSemitones { .. } => manual(5),
            _ => None,
        };
        assert_eq!(fx.value(), expected, "{command:?}");
        // 履歴は、ドラッグ → コマンドの 2 段
        assert_eq!(fx.session.history_len(), 2, "{command:?}");
        assert!(fx.session.undo());
        assert_eq!(fx.value(), manual(1), "{command:?}");
        assert_eq!(fx.current().tracks()[0].volume_db, -6.0, "{command:?}");
    }
}

// ---- T7 未保存の変更 ----

#[test]
fn t7_only_a_manual_value_makes_the_project_unsaved() {
    let mut fx = Fixture::new("transpose-t7");
    fx.reset(document(&[
        (REFERENCE, 2, Some(melody())),
        (REFERENCE, 3, Some(shifted(100.0))),
        (OWN, 1, Some(shifted(-300.0))),
    ]));
    assert_eq!(fx.value(), estimated(-3));
    assert!(!fx.session.is_dirty(), "前提");

    // 自動の値だけが変わる
    fx.mark_source(2);
    assert_eq!(fx.value(), estimated(-4));
    assert!(!fx.session.is_dirty());
    assert_eq!(fx.session.history_len(), 0);

    fx.apply(set(-4));
    assert!(fx.session.is_dirty());
    assert_eq!(fx.session.history_len(), 1);
}

// ---- T8 保存と復旧 ----

#[test]
fn t8_the_manual_value_is_restored_by_saving_and_opening() {
    let mut rig = ProjectRig::new();
    rig.add_track(&[0.25; 4]);
    assert!(rig.session.apply(set(-3)));
    assert!(rig.session.apply(set(5)));
    rig.save(&rig.dir("p"));

    let project = rig.dir("p.voxproj");
    assert!(rig.session.new_project());
    assert_eq!(rig.session.effective_transpose(), None, "新規プロジェクト");
    assert_eq!(
        rig.session.committed_document().transpose_semitones(),
        None,
        "新規プロジェクト"
    );

    rig.open(&project);
    assert_eq!(rig.session.effective_transpose(), manual(5));
    assert!(rig.session.undo());
    assert_eq!(rig.session.effective_transpose(), manual(-3));
    assert!(rig.session.undo());
    assert_eq!(rig.session.effective_transpose(), None);
}

#[test]
fn t8_the_manual_value_is_restored_by_recovery() {
    let base = TempDir::new("transpose-recovery");
    let mut rig = AutosaveRig::new();
    rig.rig.add_file("sine.wav", &l1_wav());
    assert!(rig.session().apply(set(-3)));
    assert!(rig.session().apply(set(5)));
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer::from_rig(rig);
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);

    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.recover(&leftover);
    app.settle();

    assert_eq!(app.session().effective_transpose(), manual(5));
    assert!(app.session().undo());
    assert_eq!(app.session().effective_transpose(), manual(-3));
}

// ---- T11 音を変えない ----

/// 書き出した WAV のバイト列。
fn exported(session: &mut Session, tmp: &TempDir, name: &str) -> Vec<u8> {
    let settings = ExportSettings {
        rate: RateChoice::MatchCoverVocal,
        format: ExportFormat::Float32,
        channels: ExportChannels::Stereo,
    };
    let prepared = session
        .prepare_export(&settings, None)
        .expect("内容を決められる");
    let dest = tmp.path().join(name);
    assert!(
        session
            .start_export(prepared, dest.clone(), ExistingDest::Overwrite)
            .is_ok(),
        "書き出しを始められる"
    );
    wait_idle(session);
    std::fs::read(dest).expect("書き出したファイルを読める")
}

/// 先頭から再生した左右の出力のビット列。
fn played(rig: &mut EditRig) -> Vec<u32> {
    let out = rig.loaded.play_from_the_start(100, 0);
    out.left
        .iter()
        .chain(&out.right)
        .map(|sample| sample.to_bits())
        .collect()
}

#[test]
fn t11_the_manual_value_changes_neither_playback_nor_export() {
    let tmp = TempDir::new("transpose-t11");
    let mut rig = marked(&tmp);
    show_and_wait(&mut rig, phrases_with(raise(3, 100.0)));
    let playback = played(&mut rig);
    let file = exported(&mut rig.loaded.session, &tmp, "before.wav");
    let started = rig.started();
    assert!(started > 0, "前提: 編集した音をレンダリングした");

    for (command, name) in [
        (set(-3), "set.wav"),
        (Command::ResetTransposeSemitones, "reset.wav"),
    ] {
        assert!(rig.loaded.session.apply(command.clone()), "{command:?}");
        rig.settle();
        assert_eq!(rig.started(), started, "レンダリングしない: {command:?}");
        assert!(played(&mut rig) == playback, "再生の音: {command:?}");
        assert!(
            exported(&mut rig.loaded.session, &tmp, name) == file,
            "書き出し: {command:?}"
        );
    }
}

// ---- オリジナルの組を動かす (#497) ----

#[test]
fn moving_the_group_does_not_change_the_value() {
    let mut fx = Fixture::new("transpose-group-move");
    // お手本は別に用意したボーカルで、原曲 (T3) の組に入る
    fx.reset(document(&[
        (REFERENCE, 2, Some(melody())),
        (OWN, 1, Some(shifted(-300.0))),
        (TrackRole::OriginalMix, 3, None),
    ]));
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.estimations(), 1);

    fx.apply(Command::SetOffset {
        track: T3,
        samples: FrameOffset(48_000),
    });
    let reference = fx.current().tracks()[0].offset;
    assert_eq!(reference, FrameOffset(48_000), "前提: お手本も動く");
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.estimations(), 1);
}

// ---- 使い回し ----

#[test]
fn the_estimate_is_reused_until_the_notes_change() {
    let mut fx = Fixture::new("transpose-memo");
    fx.reset(pair(melody(), shifted(-300.0)));
    assert_eq!(fx.estimations(), 0);
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.estimations(), 1, "同じ状態");

    fx.apply(Command::SetVolume {
        track: T2,
        db: -6.0,
    });
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.estimations(), 1, "音量");
    assert!(fx.session.undo());
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.estimations(), 1, "元に戻す");

    let reference = with_analysis(&fx.current(), T1, Some(shifted(100.0)));
    fx.push(reference);
    assert_eq!(fx.value(), estimated(-4));
    assert_eq!(fx.value(), estimated(-4));
    assert_eq!(fx.estimations(), 2, "お手本の音符");
}

#[test]
fn nothing_is_estimated_while_there_is_a_manual_value() {
    let mut fx = Fixture::new("transpose-memo-manual");
    fx.reset(pair(melody(), shifted(-300.0)).with_transpose_semitones(Some(semitones(4))));
    assert_eq!(fx.value(), manual(4));
    let reference = with_analysis(&fx.current(), T1, Some(shifted(100.0)));
    fx.push(reference);
    assert_eq!(fx.value(), manual(4));
    assert_eq!(fx.estimations(), 0);

    fx.apply(Command::ResetTransposeSemitones);
    assert_eq!(fx.value(), estimated(-4));
    assert_eq!(fx.estimations(), 1);
}

#[test]
fn the_notes_are_not_collected_again_for_the_same_version() {
    let mut fx = Fixture::new("transpose-memo-collect");
    fx.reset(pair(melody(), shifted(-300.0)));
    assert_eq!(fx.collections(), 0);
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.collections(), 1);
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.collections(), 1, "同じ状態");

    // 版が替われば、音符を集め直す
    fx.apply(Command::SetVolume {
        track: T2,
        db: -6.0,
    });
    assert_eq!(fx.value(), estimated(-3));
    assert_eq!(fx.collections(), 2, "音量");
}

#[test]
fn replacing_the_project_forgets_the_reused_value() {
    let mut fx = Fixture::new("transpose-memo-replaced");
    fx.reset(pair(melody(), shifted(-300.0)));
    assert_eq!(fx.value(), estimated(-3));
    let old = Arc::downgrade(fx.session.committed_document());

    assert!(fx.session.new_project(), "差し替えられる");

    assert!(old.upgrade().is_none(), "前の版を持ち続けない");
}
