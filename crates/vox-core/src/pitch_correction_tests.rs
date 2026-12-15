//! お手本なしのピッチ補正のコマンドと補正の数のテスト (f061 の PC3〜PC10・PC19 と、実装計画の Review Focus 2・4)。
//! 期待値は literal。 キーは C 長調 (`C_MAJOR`) かキーなしで、補正率は 0.5 など厳密に表せる値を中心にする。

use std::collections::BTreeSet;
use std::sync::Arc;

use vox_model::{CurveOverride, CurveSpan};

use crate::test_support::{TempDir, config, key_of, load_and_wait, registry_with};
use crate::{
    AnalysisHash, AutoPitchRecord, Cents, Command, Document, FrameCount, KeyMode, Layered,
    MusicalKey, Note, NoteId, OutputSpan, Phrase, PitchCorrectionCounts, Session, SourceFrame,
    SourceHash, SourceRange, TimingLayers, TrackFrame, TrackId, TrackRole, VocalAnalysis,
    pitch_correction_counts,
};
use vox_testkit::wav_pcm16;

const T1: TrackId = TrackId(1);
const T2: TrackId = TrackId(2);

fn c_major() -> MusicalKey {
    key_of(0, KeyMode::Major)
}

fn record(key: Option<MusicalKey>, reanalyzed: bool) -> Option<AutoPitchRecord> {
    Some(AutoPitchRecord { key, reanalyzed })
}

/// `Option` の中身。 `None` ならテストを失敗させる。
fn some<T>(value: Option<T>, what: &str) -> T {
    assert!(value.is_some(), "{what}");
    value.unwrap()
}

// ---- 音符とドキュメントの組み立て ----

fn unit_layer() -> Layered<f64> {
    Layered {
        base: 1.0,
        auto: None,
        manual: None,
    }
}

/// 元音源 `start..end` の音符。 解析値の中心音高は `base`。 手の値・補正の値はなし。
fn note_at(id: u64, start: u64, end: u64, base: f64) -> Note {
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Layered {
            base: Cents(base),
            auto: None,
            manual: None,
        },
        modulation_scale: unit_layer(),
        drift_scale: unit_layer(),
        gain_db: Layered {
            base: 0.0,
            auto: None,
            manual: None,
        },
        confidence: 0.75,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(end - start),
            },
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

/// 識別子 `id` から決まる 4800 フレームの音符 (音符どうしは離れる)。
fn note(id: u64, base: f64) -> Note {
    note_at(id, id * 10_000, id * 10_000 + 4800, base)
}

fn with_auto(mut note: Note, auto: Option<f64>) -> Note {
    note.center.auto = auto.map(Cents);
    note
}

fn manual(mut note: Note, value: f64) -> Note {
    note.center.manual = Some(Cents(value));
    note
}

fn muted(mut note: Note) -> Note {
    note.muted = true;
    note
}

fn curved(mut note: Note) -> Note {
    let start = note.src.start.0;
    let span = some(
        CurveSpan::new(vec![
            (SourceFrame(start + 100), Cents(0.0)),
            (SourceFrame(start + 200), Cents(10.0)),
        ]),
        "区間",
    );
    note.curve_override = Some(some(CurveOverride::new(vec![span], note.src), "カーブ"));
    note
}

fn analysis_of(phrases: Vec<Vec<Note>>) -> VocalAnalysis {
    let next = phrases
        .iter()
        .flatten()
        .map(|note| note.id.0)
        .max()
        .unwrap_or(0)
        + 1;
    VocalAnalysis {
        frames: AnalysisHash([0xab; 32]),
        phrases: phrases
            .into_iter()
            .map(|notes| Arc::new(some(Phrase::new(notes), "フレーズ")))
            .collect(),
        next_note_id: NoteId(next),
    }
}

/// 役割と解析結果 (フレーズの列。 `None` は解析なし) の組から、識別子 1 から順のトラックを持つドキュメントを作る。
fn build_doc(source: SourceHash, tracks: Vec<(TrackRole, Option<Vec<Vec<Note>>>)>) -> Document {
    let mut doc = Document::new();
    for (index, (role, phrases)) in tracks.into_iter().enumerate() {
        doc = doc.with_track_added(role, source, format!("t{}", index + 1));
        if let Some(phrases) = phrases {
            let id = TrackId(index as u64 + 1);
            doc = some(
                doc.with_track_analysis(id, Some(analysis_of(phrases))),
                "解析結果の設定",
            );
        }
    }
    doc
}

fn hash(byte: u8) -> SourceHash {
    SourceHash([byte; 32])
}

fn cover(phrases: Vec<Vec<Note>>) -> (TrackRole, Option<Vec<Vec<Note>>>) {
    (TrackRole::CoverVocal, Some(phrases))
}

fn track_notes(doc: &Document, track: TrackId) -> Vec<Note> {
    let found = doc.tracks().iter().find(|t| t.id == track);
    let analysis = some(some(found, "トラック").analysis.as_ref(), "解析結果");
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().to_vec())
        .collect()
}

fn note_of(doc: &Document, track: TrackId, id: u64) -> Note {
    some(
        track_notes(doc, track)
            .into_iter()
            .find(|n| n.id == NoteId(id)),
        "音符",
    )
}

fn auto_of(doc: &Document, track: TrackId, id: u64) -> Option<f64> {
    note_of(doc, track, id).center.auto.map(|cents| cents.0)
}

fn phrase_arcs(doc: &Document, track: TrackId) -> Vec<Arc<Phrase>> {
    let found = doc.tracks().iter().find(|t| t.id == track);
    some(some(found, "トラック").analysis.as_ref(), "解析結果")
        .phrases
        .clone()
}

fn registry() -> crate::test_support::TestRegistry {
    registry_with("pc", &[(1, 48000, 48000)])
}

/// 適用した結果 (`None` ならテストを失敗させる)。
fn applied(command: &Command, doc: &Document) -> Document {
    let reg = registry();
    some(command.apply_to(doc, &reg.registry), "ドキュメントが変わる")
}

fn rejected(command: &Command, doc: &Document) {
    let reg = registry();
    assert_eq!(command.apply_to(doc, &reg.registry), None, "{command:?}");
}

fn apply_all(amount: f64) -> Command {
    Command::ApplyPitchCorrection { amount }
}

fn ids(values: &[u64]) -> BTreeSet<NoteId> {
    values.iter().copied().map(NoteId).collect()
}

fn apply_notes(track: TrackId, values: &[u64], amount: f64) -> Command {
    Command::ApplyPitchCorrectionToNotes {
        track,
        notes: ids(values),
        amount,
    }
}

fn clear_notes(track: TrackId, values: &[u64]) -> Command {
    Command::ClearPitchCorrectionOfNotes {
        track,
        notes: ids(values),
    }
}

/// 小数の補正率の結果の比較 (許す差 1e-9 セント)。
fn assert_cents(actual: Option<f64>, expected: f64, what: &str) {
    assert!(actual.is_some(), "{what}: 補正の値がある");
    let actual = actual.unwrap();
    assert!(
        (actual - expected).abs() < 1e-9,
        "{what}: {actual} と {expected}"
    );
}

// ---- セッション ----

/// 48000 Hz のソースを登録したセッション。 `install` でドキュメントを差し替える。
struct Fixture {
    // セッション (メモリマップを持つ) を、一時フォルダより先に解放する
    session: Session,
    source: SourceHash,
    _tmp: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Fixture {
        let tmp = TempDir::new(label);
        let path = tmp.write("source.wav", &wav_pcm16(1, 48000, &[0i16; 1000]));
        let mut session = Session::new(config(tmp.cache_dir()));
        load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        Fixture {
            session,
            source,
            _tmp: tmp,
        }
    }

    /// 履歴が空のドキュメントに差し替え、その版を返す。
    fn install(&mut self, doc: Document) -> Document {
        self.session.reset_for_test(doc.clone());
        doc
    }

    /// コマンドを 1 回適用して、履歴が 1 段増え、1 回の Undo で元の版に戻ることを確かめる。 適用後の版を返す。
    fn assert_one_step_and_one_undo(&mut self, command: Command, before: &Document) -> Document {
        assert!(self.session.apply(command.clone()), "{command:?}");
        assert_eq!(self.session.history_len(), 1, "履歴が 1 段増える");
        let after = (**self.session.document()).clone();
        assert_ne!(&after, before);
        assert!(self.session.undo());
        assert_eq!(**self.session.document(), *before, "1 回の Undo で戻る");
        assert!(!self.session.undo(), "戻せるのは 1 段だけ");
        after
    }
}

// ---- PC3: 補正率 ----

fn one_track_doc(auto: Option<f64>) -> Document {
    let notes = vec![with_auto(note(1, 6040.0), auto)];
    build_doc(hash(1), vec![cover(vec![notes])])
}

#[test]
fn amount_is_clamped_to_zero_and_one() {
    let doc = one_track_doc(None);
    let below = applied(&apply_all(-0.01), &doc);
    let zero = applied(&apply_all(0.0), &doc);
    assert_eq!(below, zero, "-0.01 は 0.0 と同じ");
    let above = applied(&apply_all(1.01), &doc);
    let one = applied(&apply_all(1.0), &doc);
    assert_eq!(above, one, "1.01 は 1.0 と同じ");

    // 補正率 0.0 は base と同じ値を書く (None ではない)。 1.0 は目標の音
    assert_eq!(note_of(&zero, T1, 1).center.auto, Some(Cents(6040.0)));
    assert_eq!(note_of(&one, T1, 1).center.auto, Some(Cents(6000.0)));
    // 範囲の内側は式のとおり
    let half = applied(&apply_all(0.5), &doc);
    assert_eq!(note_of(&half, T1, 1).center.auto, Some(Cents(6020.0)));

    // 選んだ音符のコマンドも同じ
    let below = applied(&apply_notes(T1, &[1], -0.01), &doc);
    assert_eq!(below.tracks()[0].analysis, zero.tracks()[0].analysis);
    let above = applied(&apply_notes(T1, &[1], 1.01), &doc);
    assert_eq!(above.tracks()[0].analysis, one.tracks()[0].analysis);
}

#[test]
fn a_non_finite_amount_is_none() {
    let doc = one_track_doc(None);
    for amount in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        rejected(&apply_all(amount), &doc);
        rejected(&apply_notes(T1, &[1], amount), &doc);
    }
}

// ---- PC4: 全体に補正をかける ----

/// PC4 の入力。 トラック 1 と 2 は解析を持つ歌ってみたボーカル、3 は解析なし、4 はカラオケ (解析を持つ)。
fn pc4_doc(source: SourceHash) -> Document {
    let track1 = vec![
        // フレーズ 1: 対象 (揺れの倍率だけを手で直した音符を含む)
        vec![note(1, 6040.0), {
            let mut n = note(2, 6140.0);
            n.modulation_scale.manual = Some(0.5);
            n
        }],
        // フレーズ 2: どれも対象でない。 補正の値を持つものを含む
        vec![
            with_auto(manual(note(3, 6040.0), 6050.0), Some(5000.0)),
            with_auto(curved(note(4, 6040.0)), Some(5100.0)),
            with_auto(muted(note(5, 6040.0)), Some(5200.0)),
            manual(note(6, 6040.0), 6030.0),
        ],
        // フレーズ 3: 境界の印だけが真の音符は対象
        vec![{
            let mut n = note(7, 6040.0);
            n.boundaries_edited = true;
            n
        }],
    ];
    let track2 = vec![
        vec![note(11, 6040.0), note(12, 6140.0)],
        vec![with_auto(manual(note(13, 6040.0), 6050.0), Some(5000.0))],
    ];
    build_doc(
        source,
        vec![
            cover(track1),
            cover(track2),
            (TrackRole::CoverVocal, None),
            (TrackRole::Karaoke, Some(vec![vec![note(21, 6040.0)]])),
        ],
    )
    .with_key(Some(c_major()))
    .with_auto_pitch(record(None, true))
}

#[test]
fn apply_pitch_correction_writes_targets_only() {
    let doc = pc4_doc(hash(1));
    let new = applied(&apply_all(0.5), &doc);

    // 対象の音符だけに、C 長調の目標 (6040 -> 6000、6140 -> 6200) への 0.5 の値が入る。 ほかの値は変わらない
    let expect = |doc: &Document, track: TrackId, id: u64, auto: Option<f64>| {
        assert_eq!(
            note_of(&new, track, id),
            with_auto(note_of(doc, track, id), auto),
            "トラック {track:?} の音符 {id}"
        );
    };
    expect(&doc, T1, 1, Some(6020.0));
    expect(&doc, T1, 2, Some(6170.0));
    expect(&doc, T1, 3, Some(5000.0));
    expect(&doc, T1, 4, Some(5100.0));
    expect(&doc, T1, 5, Some(5200.0));
    expect(&doc, T1, 6, None);
    expect(&doc, T1, 7, Some(6020.0));
    expect(&doc, T2, 11, Some(6020.0));
    expect(&doc, T2, 12, Some(6170.0));
    expect(&doc, T2, 13, Some(5000.0));

    // 変わらないフレーズ・解析のないトラック・歌ってみたボーカルでないトラックは `Arc` を共有する
    let old1 = phrase_arcs(&doc, T1);
    let new1 = phrase_arcs(&new, T1);
    assert!(!Arc::ptr_eq(&old1[0], &new1[0]));
    assert!(Arc::ptr_eq(&old1[1], &new1[1]));
    assert!(!Arc::ptr_eq(&old1[2], &new1[2]));
    let old2 = phrase_arcs(&doc, T2);
    let new2 = phrase_arcs(&new, T2);
    assert!(!Arc::ptr_eq(&old2[0], &new2[0]));
    assert!(Arc::ptr_eq(&old2[1], &new2[1]));
    assert!(
        Arc::ptr_eq(&doc.tracks()[2], &new.tracks()[2]),
        "解析のないトラック"
    );
    assert!(Arc::ptr_eq(&doc.tracks()[3], &new.tracks()[3]), "カラオケ");

    // 記録は {今のキー、再解析なし}。 キーは変わらない
    assert_eq!(new.auto_pitch(), record(Some(c_major()), false));
    assert_eq!(new.key(), Some(c_major()));

    // 同じ補正率でもう一度適用しても変わらない
    rejected(&apply_all(0.5), &new);
}

#[test]
fn apply_pitch_correction_is_one_history_step_and_one_undo_for_two_tracks() {
    let mut fixture = Fixture::new("pc4-session");
    let doc = fixture.install(pc4_doc(fixture.source));
    let after = fixture.assert_one_step_and_one_undo(apply_all(0.5), &doc);
    // 2 つのトラックの補正と記録が、1 回の適用に入っている
    assert_eq!(auto_of(&after, T1, 1), Some(6020.0));
    assert_eq!(auto_of(&after, T2, 11), Some(6020.0));
    assert_eq!(after.auto_pitch(), record(Some(c_major()), false));
}

#[test]
fn apply_pitch_correction_with_one_track_is_one_history_step_and_one_undo() {
    let mut fixture = Fixture::new("pc4-one-track");
    let doc = fixture.install(build_doc(
        fixture.source,
        vec![cover(vec![vec![note(1, 6040.0)]])],
    ));
    let after = fixture.assert_one_step_and_one_undo(apply_all(1.0), &doc);
    assert_eq!(auto_of(&after, T1, 1), Some(6000.0));
    assert_eq!(after.auto_pitch(), record(None, false));
}

#[test]
fn apply_pitch_correction_without_targets_is_none() {
    // 歌ってみたボーカルのトラックがない
    rejected(&apply_all(0.5), &Document::new());
    let karaoke_only = build_doc(
        hash(1),
        vec![(TrackRole::Karaoke, Some(vec![vec![note(1, 6040.0)]]))],
    );
    rejected(&apply_all(0.5), &karaoke_only);
    // 解析がない
    let no_analysis = build_doc(hash(1), vec![(TrackRole::CoverVocal, None)]);
    rejected(&apply_all(0.5), &no_analysis);
    // 音符が 0
    let no_notes = build_doc(hash(1), vec![cover(Vec::new())]);
    rejected(&apply_all(0.5), &no_notes);
    // 解析を持つ歌ってみたボーカルが 1 つでもあれば適用できる (対照)
    let mixed = build_doc(
        hash(1),
        vec![
            (TrackRole::CoverVocal, None),
            cover(vec![vec![note(1, 6040.0)]]),
        ],
    );
    assert!(applied(&apply_all(0.5), &mixed).auto_pitch().is_some());
}

#[test]
fn the_record_is_written_even_when_no_note_is_a_target() {
    // 対象の音符がなくても、解析と音符があれば適用した記録を残す (記録が変わるので、ドキュメントが変わる)
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![manual(note(1, 6040.0), 6050.0)]])],
    );
    let new = applied(&apply_all(0.5), &doc);
    assert_eq!(new.auto_pitch(), record(None, false));
    assert!(Arc::ptr_eq(&doc.tracks()[0], &new.tracks()[0]));
    rejected(&apply_all(0.5), &new);
}

// ---- PC5: かけ直しは置き換わる ----

#[test]
fn reapplying_replaces_instead_of_stacking() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![note(1, 6040.0), note(2, 6160.0)]])],
    );
    let half = applied(&apply_all(0.5), &doc);
    assert_eq!(auto_of(&half, T1, 1), Some(6020.0));
    assert_eq!(auto_of(&half, T1, 2), Some(6180.0));
    let full = applied(&apply_all(1.0), &half);
    assert_eq!(auto_of(&full, T1, 1), Some(6000.0));
    assert_eq!(auto_of(&full, T1, 2), Some(6200.0));
    // 補正率を下げても、base からの値で置き換わる
    let zero = applied(&apply_all(0.0), &full);
    assert_eq!(auto_of(&zero, T1, 1), Some(6040.0));
    assert_eq!(auto_of(&zero, T1, 2), Some(6160.0));
}

// ---- PC6: 補正を消す ----

/// 補正の値を持つ 6 種の音符 (識別子 1〜6)。 手の値なし、手で音高を直した、無音、描いたカーブ、
/// 手で音高を直し描いたカーブも持つ、無音で描いたカーブも持つ。
fn six_kinds(first_id: u64) -> Vec<Note> {
    let base = |offset: u64| note(first_id + offset, 6040.0);
    vec![
        with_auto(base(0), Some(6020.0)),
        with_auto(manual(base(1), 6050.0), Some(6020.0)),
        with_auto(muted(base(2)), Some(6020.0)),
        with_auto(curved(base(3)), Some(6020.0)),
        with_auto(curved(manual(base(4), 6050.0)), Some(6020.0)),
        with_auto(curved(muted(base(5))), Some(6020.0)),
    ]
}

/// 描いたカーブを持つ音符だけのフレーズ (補正を消しても変わらない)。 音符の識別子は `id`。
fn curved_only_phrase(id: u64) -> Vec<Note> {
    vec![with_auto(curved(note(id, 6040.0)), Some(6020.0))]
}

/// 各トラックは、6 種の音符のフレーズと、変わらないフレーズ (識別子 7 と 17) を持つ。
fn pc6_doc(source: SourceHash, tracks: usize) -> Document {
    let mut specs = vec![cover(vec![six_kinds(1), curved_only_phrase(7)])];
    if tracks == 2 {
        specs.push(cover(vec![six_kinds(11), curved_only_phrase(17)]));
    }
    build_doc(source, specs).with_auto_pitch(record(Some(c_major()), false))
}

#[test]
fn clear_pitch_correction_keeps_only_curved_notes() {
    for tracks in [1, 2] {
        let doc = pc6_doc(hash(1), tracks);
        let new = applied(&Command::ClearPitchCorrection, &doc);
        let ids: Vec<(TrackId, u64)> = if tracks == 1 {
            (1..=6).map(|id| (T1, id)).collect()
        } else {
            (1..=6)
                .map(|id| (T1, id))
                .chain((11..=16).map(|id| (T2, id)))
                .collect()
        };
        for (track, id) in ids {
            let old = note_of(&doc, track, id);
            let expected_auto = if old.curve_override.is_some() {
                Some(6020.0)
            } else {
                None
            };
            assert_eq!(
                note_of(&new, track, id),
                with_auto(old, expected_auto),
                "トラック {track:?} の音符 {id}"
            );
        }
        // 描いたカーブを持つ音符だけのフレーズは変わらず、`Arc` を共有する
        let unchanged = if tracks == 1 {
            vec![(T1, 1)]
        } else {
            vec![(T1, 1), (T2, 1)]
        };
        for (track, phrase_index) in unchanged {
            assert!(
                Arc::ptr_eq(
                    &phrase_arcs(&doc, track)[phrase_index],
                    &phrase_arcs(&new, track)[phrase_index]
                ),
                "トラック {track:?} の変わらないフレーズ"
            );
        }
        assert_eq!(new.auto_pitch(), None);
    }
}

#[test]
fn clear_pitch_correction_is_one_history_step_and_one_undo() {
    for tracks in [1, 2] {
        let mut fixture = Fixture::new("pc6-session");
        let doc = fixture.install(pc6_doc(fixture.source, tracks));
        let after = fixture.assert_one_step_and_one_undo(Command::ClearPitchCorrection, &doc);
        assert_eq!(auto_of(&after, T1, 1), None);
        assert_eq!(after.auto_pitch(), None);
    }
}

#[test]
fn clear_pitch_correction_without_clearable_values_or_record_is_none() {
    // 補正の値がない
    rejected(&Command::ClearPitchCorrection, &one_track_doc(None));
    rejected(&Command::ClearPitchCorrection, &Document::new());
    // 描いたカーブを持つ音符の補正の値だけで、記録がない
    let curved_only = build_doc(
        hash(1),
        vec![cover(vec![vec![with_auto(
            curved(note(1, 6040.0)),
            Some(6020.0),
        )]])],
    );
    rejected(&Command::ClearPitchCorrection, &curved_only);
    // 記録だけがあれば、記録を消す (トラックは変えない)
    let record_only = one_track_doc(None).with_auto_pitch(record(None, true));
    let new = applied(&Command::ClearPitchCorrection, &record_only);
    assert_eq!(new.auto_pitch(), None);
    assert!(Arc::ptr_eq(&record_only.tracks()[0], &new.tracks()[0]));
}

// ---- PC7: 選んだ音符だけ ----

#[test]
fn notes_variant_changes_only_the_selection() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![
            vec![
                note(1, 6040.0),
                note(2, 6140.0),
                note(3, 6040.0),
                manual(note(4, 6040.0), 6050.0),
            ],
            vec![curved(note(5, 6040.0))],
        ])],
    )
    .with_key(Some(c_major()));
    let all = applied(&apply_all(0.8), &doc);
    assert_cents(auto_of(&all, T1, 1), 6008.0, "全体 1");
    assert_cents(auto_of(&all, T1, 2), 6188.0, "全体 2");

    // 2 つ (と、対象でない音符 2 つ) を選んで別の補正率にする。 選んだ対象の 2 つだけが変わる
    let some_notes = applied(&apply_notes(T1, &[1, 2, 4, 5], 0.3), &all);
    assert_cents(auto_of(&some_notes, T1, 1), 6028.0, "選んだ 1");
    assert_cents(auto_of(&some_notes, T1, 2), 6158.0, "選んだ 2");
    assert_eq!(note_of(&some_notes, T1, 3), note_of(&all, T1, 3));
    assert_eq!(note_of(&some_notes, T1, 4), note_of(&all, T1, 4));
    assert_eq!(note_of(&some_notes, T1, 5), note_of(&all, T1, 5));
    assert_eq!(auto_of(&some_notes, T1, 4), None);
    assert_eq!(auto_of(&some_notes, T1, 5), None);
    // 変わらないフレーズは `Arc` を共有する
    assert!(Arc::ptr_eq(
        &phrase_arcs(&all, T1)[1],
        &phrase_arcs(&some_notes, T1)[1]
    ));

    // 全体を同じ補正率でかけ直すと、2 つも元の値に戻る
    let again = applied(&apply_all(0.8), &some_notes);
    assert_eq!(track_notes(&again, T1), track_notes(&all, T1));
}

#[test]
fn notes_variant_writes_the_record_only_when_there_is_none() {
    let doc = one_track_doc(None).with_key(Some(c_major()));
    // 記録がなければ {今のキー、偽}
    let new = applied(&apply_notes(T1, &[1], 1.0), &doc);
    assert_eq!(new.auto_pitch(), record(Some(c_major()), false));
    // 記録があれば変えない (キーが違っても、再解析の印があっても)
    let recorded = doc.with_auto_pitch(record(None, true));
    let new = applied(&apply_notes(T1, &[1], 1.0), &recorded);
    assert_eq!(new.auto_pitch(), record(None, true));
    assert_eq!(auto_of(&new, T1, 1), Some(6000.0));
    // 同じ補正率でもう一度は変わらない
    rejected(&apply_notes(T1, &[1], 1.0), &new);
}

#[test]
fn clear_of_notes_removes_only_the_selected_notes_without_a_curve() {
    let mut notes = six_kinds(1);
    notes.push(with_auto(note(7, 6040.0), Some(6020.0)));
    // 選んでいない音符だけのフレーズ (補正の値を持つが、消す対象ではない)
    let unselected_phrase = vec![with_auto(note(8, 6040.0), Some(6020.0))];
    let doc = build_doc(hash(1), vec![cover(vec![notes, unselected_phrase])])
        .with_auto_pitch(record(Some(c_major()), true));
    let new = applied(&clear_notes(T1, &[1, 2, 3, 4, 5, 6]), &doc);
    assert!(
        Arc::ptr_eq(&phrase_arcs(&doc, T1)[1], &phrase_arcs(&new, T1)[1]),
        "選んでいない音符だけのフレーズは変わらない"
    );
    assert_eq!(auto_of(&new, T1, 8), Some(6020.0));
    for id in 1..=3 {
        assert_eq!(
            note_of(&new, T1, id),
            with_auto(note_of(&doc, T1, id), None),
            "音符 {id}"
        );
    }
    for id in 4..=7 {
        assert_eq!(note_of(&new, T1, id), note_of(&doc, T1, id), "音符 {id}");
    }
    // 記録は変えない
    assert_eq!(new.auto_pitch(), record(Some(c_major()), true));
    // もう一度は変わらない
    rejected(&clear_notes(T1, &[1, 2, 3, 4, 5, 6]), &new);
}

// ---- Review Focus 4 ----

#[test]
fn notes_variants_reject_unknown_or_wrong_tracks() {
    let doc = build_doc(
        hash(1),
        vec![
            cover(vec![vec![
                with_auto(note(1, 6040.0), Some(6020.0)),
                note(2, 6040.0),
            ]]),
            (TrackRole::CoverVocal, None),
            (TrackRole::Karaoke, Some(vec![vec![note(21, 6040.0)]])),
        ],
    );
    // 対照: 正しい指定は適用できる
    assert!(
        applied(&apply_notes(T1, &[1, 2], 0.5), &doc)
            .auto_pitch()
            .is_some()
    );
    assert_eq!(auto_of(&applied(&clear_notes(T1, &[1]), &doc), T1, 1), None);

    for track_and_notes in [
        (TrackId(99), vec![1]), // ドキュメントにないトラック
        (T1, vec![1, 99]),      // ドキュメントにない音符を含む
        (T1, vec![21]),         // 別のトラックの音符
        (TrackId(2), vec![1]),  // 解析のないトラック
        (TrackId(3), vec![21]), // 歌ってみたボーカルでないトラック
        (T1, vec![]),           // 空
    ] {
        let (track, values) = track_and_notes;
        rejected(&apply_notes(track, &values, 0.5), &doc);
        rejected(&clear_notes(track, &values), &doc);
    }
}

// ---- PC8: キーの変更 ----

#[test]
fn set_key_keeps_auto_and_record() {
    let mut fixture_doc = pc4_doc(hash(1)).with_key(None);
    fixture_doc = applied(&apply_all(0.5), &fixture_doc);
    let recorded = fixture_doc.auto_pitch();
    assert_eq!(recorded, record(None, false));
    let new = applied(
        &Command::SetKey {
            key: Some(key_of(9, KeyMode::Minor)),
        },
        &fixture_doc,
    );
    assert_eq!(new.auto_pitch(), recorded);
    for track in [T1, T2] {
        assert_eq!(track_notes(&new, track), track_notes(&fixture_doc, track));
    }
}

// ---- PC9: 手の編集との関係 ----

#[test]
fn manual_edit_and_reset_follow_auto() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![
            note(1, 6040.0),
            with_auto(curved(note(2, 6040.0)), Some(6100.0)),
        ]])],
    );
    let reg = registry();
    let apply = |command: Command, doc: &Document| {
        some(command.apply_to(doc, &reg.registry), "ドキュメントが変わる")
    };
    let effective = |doc: &Document, id: u64| note_of(doc, T1, id).effective_center();

    // 補正 -> 手で動かす: 有効値は手の値、`auto` は残る
    let corrected = apply(apply_all(0.5), &doc);
    assert_eq!(effective(&corrected, 1), Cents(6020.0));
    let moved = apply(
        Command::SetNoteCenters {
            track: T1,
            centers: vec![(NoteId(1), Cents(6045.0)), (NoteId(2), Cents(6050.0))],
        },
        &corrected,
    );
    assert_eq!(effective(&moved, 1), Cents(6045.0));
    assert_eq!(auto_of(&moved, T1, 1), Some(6020.0));
    assert_eq!(effective(&moved, 2), Cents(6050.0));
    assert_eq!(auto_of(&moved, T1, 2), Some(6100.0));

    // 動かした後のかけ直しでは、その音符の `auto` は変わらない
    assert_eq!(apply_all(1.0).apply_to(&moved, &reg.registry), None);

    // 手の値を消すと、有効値は `auto` に戻る
    let reset = Command::ResetNoteCenters {
        track: T1,
        notes: vec![NoteId(1), NoteId(2)],
    };
    let back = apply(reset.clone(), &moved);
    assert_eq!(effective(&back, 1), Cents(6020.0));
    assert_eq!(effective(&back, 2), Cents(6100.0));

    // 動かした後に補正を消してから手の値を消すと、描いたカーブを持たない音符は解析値、持つ音符は `auto`
    let cleared = apply(Command::ClearPitchCorrection, &moved);
    assert_eq!(auto_of(&cleared, T1, 1), None);
    assert_eq!(effective(&cleared, 1), Cents(6045.0));
    assert_eq!(auto_of(&cleared, T1, 2), Some(6100.0));
    let reset_after_clear = apply(reset, &cleared);
    assert_eq!(effective(&reset_after_clear, 1), Cents(6040.0));
    assert_eq!(effective(&reset_after_clear, 2), Cents(6100.0));
}

// ---- PC10: 分割と結合 ----

#[test]
fn split_and_merge_carry_auto() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![
            // 分割する音符 (補正の値あり)
            vec![with_auto(note_at(1, 0, 9600, 6040.0), Some(6020.0))],
            // 結合する 2 つ (先頭が補正の値あり)
            vec![
                with_auto(note_at(2, 10_000, 14_800, 6040.0), Some(6020.0)),
                with_auto(note_at(3, 14_800, 19_600, 6140.0), Some(6170.0)),
            ],
            // 結合する 2 つ (先頭が補正の値なし)
            vec![
                note_at(4, 20_000, 24_800, 6040.0),
                with_auto(note_at(5, 24_800, 29_600, 6140.0), Some(6170.0)),
            ],
            // 分割する音符 (補正の値なし)
            vec![note_at(6, 30_000, 39_600, 6040.0)],
        ])],
    );

    // 分割: 2 つとも同じ `auto`
    let split = applied(
        &Command::SplitNote {
            track: T1,
            note: NoteId(1),
            at: SourceFrame(4800),
        },
        &doc,
    );
    assert_eq!(auto_of(&split, T1, 1), Some(6020.0));
    assert_eq!(auto_of(&split, T1, 7), Some(6020.0));
    assert_eq!(note_of(&split, T1, 7).src.start, SourceFrame(4800));

    // 分割: `auto` を持たない音符は、2 つとも `None` のまま
    let split_without_auto = applied(
        &Command::SplitNote {
            track: T1,
            note: NoteId(6),
            at: SourceFrame(34_800),
        },
        &split,
    );
    assert_eq!(auto_of(&split_without_auto, T1, 6), None);
    assert_eq!(auto_of(&split_without_auto, T1, 8), None);
    assert_eq!(
        note_of(&split_without_auto, T1, 8).src.start,
        SourceFrame(34_800)
    );

    // 結合: 先頭の音符の `auto`。 先頭が持たなければ `None`
    let merged = applied(
        &Command::MergeNotes {
            track: T1,
            notes: vec![NoteId(2), NoteId(3), NoteId(4), NoteId(5)],
        },
        &split_without_auto,
    );
    assert_eq!(auto_of(&merged, T1, 2), Some(6020.0));
    assert_eq!(auto_of(&merged, T1, 4), None);
    assert!(
        track_notes(&merged, T1)
            .iter()
            .all(|n| n.id != NoteId(3) && n.id != NoteId(5))
    );

    // その後の補正は、それぞれの `center.base` から求めた値で置き換わる
    let corrected = applied(&apply_all(1.0), &merged);
    for id in [1, 7, 2, 4, 6, 8] {
        assert_eq!(auto_of(&corrected, T1, id), Some(6000.0), "音符 {id}");
    }
}

// ---- PC19: 補正の数 ----

#[test]
fn counts_of_a_hand_built_document() {
    let track1 = vec![
        vec![
            note(1, 6040.0),                                          // 対象・補正の値なし
            with_auto(note(2, 6040.0), Some(6020.0)),                 // 対象・補正の値あり
            with_auto(manual(note(3, 6040.0), 6050.0), Some(6020.0)), // 手で直した・補正の値あり
            with_auto(muted(note(4, 6040.0)), Some(6020.0)),          // 無音・補正の値あり
            with_auto(curved(note(5, 6040.0)), Some(6020.0)),         // 描いたカーブ・補正の値あり
            curved(manual(note(6, 6040.0), 6050.0)), // 手で直し描いたカーブ・補正の値なし
        ],
        vec![{
            let mut n = with_auto(note(7, 6040.0), Some(6020.0));
            n.boundaries_edited = true;
            n
        }],
    ];
    let doc = build_doc(
        hash(1),
        vec![
            cover(track1),
            cover(vec![vec![with_auto(note(11, 6040.0), Some(6020.0))]]),
            // 歌ってみたボーカルでないトラックと、解析のないトラックは数えない
            (TrackRole::Karaoke, Some(vec![vec![note(21, 6040.0)]])),
            (TrackRole::CoverVocal, None),
        ],
    );
    assert_eq!(
        pitch_correction_counts(&doc),
        PitchCorrectionCounts {
            targets: 4,
            non_targets: 4,
            targets_with_auto: 3,
            clearable: 5,
        }
    );
    assert_eq!(
        pitch_correction_counts(&Document::new()),
        PitchCorrectionCounts::default()
    );
    assert_eq!(
        PitchCorrectionCounts::default(),
        PitchCorrectionCounts {
            targets: 0,
            non_targets: 0,
            targets_with_auto: 0,
            clearable: 0,
        }
    );
}

#[test]
fn counts_include_amount_0_values() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![
            note(1, 6040.0),
            note(2, 6140.0),
            note(3, 6040.0),
            manual(note(4, 6040.0), 6050.0),
            curved(note(5, 6040.0)),
        ]])],
    );
    let before = pitch_correction_counts(&doc);
    assert_eq!(
        before,
        PitchCorrectionCounts {
            targets: 3,
            non_targets: 2,
            targets_with_auto: 0,
            clearable: 0,
        }
    );
    // 補正率 0.0 で書いた `center.auto` も、補正の値として数える
    let zero = applied(&apply_all(0.0), &doc);
    assert_eq!(
        pitch_correction_counts(&zero),
        PitchCorrectionCounts {
            targets: 3,
            non_targets: 2,
            targets_with_auto: 3,
            clearable: 3,
        }
    );
    // 消すと、数も元に戻る
    let cleared = applied(&Command::ClearPitchCorrection, &zero);
    assert_eq!(pitch_correction_counts(&cleared), before);
}

// ---- トランザクション ----

#[test]
fn pitch_correction_commands_are_not_setting_targets() {
    assert_eq!(apply_all(0.5).setting_target(), None);
    assert_eq!(Command::ClearPitchCorrection.setting_target(), None);
    assert_eq!(apply_notes(T1, &[1], 0.5).setting_target(), None);
    assert_eq!(clear_notes(T2, &[1]).setting_target(), None);
}

// ---- PC11・PC12: 再解析 ----

/// 元音源 `start..end`、中心音高 6000 の解析した音符。
fn analyzed_at(start: u64, end: u64) -> vox_analysis::AnalyzedNote {
    analyzed_with_center(start, end, 6000.0)
}

/// 元音源 `start..end`、中心音高 `center` の解析した音符。
fn analyzed_with_center(start: u64, end: u64, center: f64) -> vox_analysis::AnalyzedNote {
    vox_analysis::AnalyzedNote {
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Cents(center),
        confidence: 0.75,
        tags: BTreeSet::new(),
    }
}

fn reanalyze(
    track: TrackId,
    source: SourceHash,
    notes: Vec<vox_analysis::AnalyzedNote>,
) -> Command {
    Command::ApplyAnalysis {
        track,
        source,
        frames: AnalysisHash([0xcd; 32]),
        notes,
    }
}

/// 識別子 1〜6 は PC6 の 6 種 (1 つ目の揺れの倍率は手で直してある。 1 つのフレーズで、残る)、
/// 識別子 11・12 は補正の値だけを持つフレーズ (手で直した値がないので、分け直す)。
fn pc11_doc(source: SourceHash) -> Document {
    let mut kept = six_kinds(1);
    kept[0].modulation_scale.manual = Some(0.5);
    let dropped = vec![
        with_auto(note(11, 6040.0), Some(6020.0)),
        with_auto(note(12, 6140.0), Some(6170.0)),
    ];
    build_doc(source, vec![cover(vec![kept, dropped])])
}

fn pc11_reanalysis(source: SourceHash) -> Command {
    // 残すフレーズ (10000..64800) と重ならない 2 つの音符
    reanalyze(
        T1,
        source,
        vec![analyzed_at(110_000, 114_800), analyzed_at(200_000, 204_800)],
    )
}

#[test]
fn reanalysis_clears_auto_except_curved_notes() {
    let doc = pc11_doc(hash(1)).with_key(Some(c_major()));
    let new = applied(&pc11_reanalysis(hash(1)), &doc);

    // 残すフレーズの音符: 描いたカーブを持たない 3 つの補正の値だけが消え、ほかの値は変わらない
    let expected_autos: [(u64, Option<f64>); 6] = [
        (1, None),
        (2, None),
        (3, None),
        (4, Some(6020.0)),
        (5, Some(6020.0)),
        (6, Some(6020.0)),
    ];
    for (id, expected_auto) in expected_autos {
        let old = note_of(&doc, T1, id);
        assert_eq!(
            note_of(&new, T1, id),
            with_auto(old, expected_auto),
            "音符 {id}"
        );
    }
    assert_eq!(note_of(&new, T1, 1).modulation_scale.manual, Some(0.5));
    assert_eq!(note_of(&new, T1, 2).center.manual, Some(Cents(6050.0)));
    assert!(note_of(&new, T1, 3).muted);
    assert!(note_of(&new, T1, 4).curve_override.is_some());

    // 分け直したフレーズの音符: 新しい識別子で、補正の値を持たない
    let ids: Vec<u64> = track_notes(&new, T1).iter().map(|n| n.id.0).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5, 6, 13, 14]);
    for id in [13, 14] {
        assert_eq!(auto_of(&new, T1, id), None, "音符 {id}");
    }

    // 補正の記録は、{今のキー、再解析の印あり}
    assert_eq!(new.auto_pitch(), record(Some(c_major()), true));
    assert_eq!(new.key(), Some(c_major()));
}

#[test]
fn reanalysis_keeps_the_key_of_an_existing_record() {
    let doc = pc11_doc(hash(1))
        .with_key(Some(c_major()))
        .with_auto_pitch(record(None, false));
    let new = applied(&pc11_reanalysis(hash(1)), &doc);
    assert_eq!(new.auto_pitch(), record(None, true));
    // 記録の印が立っていても、立てたままにする
    let marked = doc.with_auto_pitch(record(None, true));
    let new = applied(&pc11_reanalysis(hash(1)), &marked);
    assert_eq!(new.auto_pitch(), record(None, true));
}

#[test]
fn reanalysis_marks_the_record_when_only_a_replaced_phrase_had_auto() {
    // 手で直した値がなく、フレーズごと置き換わる音符の補正の値も、消えた数に入る
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![with_auto(note(1, 6040.0), Some(6020.0))]])],
    )
    .with_auto_pitch(record(None, false));
    let new = applied(&reanalyze(T1, hash(1), vec![analyzed_at(0, 4800)]), &doc);
    assert_eq!(new.auto_pitch(), record(None, true));
    assert_eq!(auto_of(&new, T1, 2), None);
}

#[test]
fn reanalysis_without_auto_keeps_record_and_arcs() {
    let manual_phrase = |id: u64| vec![manual(note(id, 6040.0), 6050.0)];
    // 消した数 0: 補正の値を持たない手で直したフレーズと、描いたカーブだけが補正の値を持つフレーズ
    let doc = build_doc(
        hash(1),
        vec![cover(vec![
            manual_phrase(1),
            vec![with_auto(curved(note(2, 6040.0)), Some(6020.0))],
            vec![note(3, 6040.0)],
        ])],
    )
    .with_auto_pitch(record(None, false));
    let new = applied(
        &reanalyze(T1, hash(1), vec![analyzed_at(300_000, 304_800)]),
        &doc,
    );
    assert_eq!(
        new.auto_pitch(),
        record(None, false),
        "消した数が 0 なら記録は変わらない"
    );
    let old_arcs = phrase_arcs(&doc, T1);
    let new_arcs = phrase_arcs(&new, T1);
    assert!(Arc::ptr_eq(&old_arcs[0], &new_arcs[0]));
    assert!(Arc::ptr_eq(&old_arcs[1], &new_arcs[1]));
    // 記録がなければ、記録がないまま
    let no_record = doc.with_auto_pitch(None);
    let new = applied(
        &reanalyze(T1, hash(1), vec![analyzed_at(300_000, 304_800)]),
        &no_record,
    );
    assert_eq!(new.auto_pitch(), None);

    // 消した数 1: 補正の値を持つ手で直したフレーズだけが作り直され、記録に印が付く
    let with_one = build_doc(
        hash(1),
        vec![cover(vec![
            manual_phrase(1),
            vec![with_auto(manual(note(2, 6040.0), 6050.0), Some(6020.0))],
        ])],
    )
    .with_auto_pitch(record(None, false));
    let new = applied(&reanalyze(T1, hash(1), Vec::new()), &with_one);
    assert_eq!(new.auto_pitch(), record(None, true));
    let old_arcs = phrase_arcs(&with_one, T1);
    let new_arcs = phrase_arcs(&new, T1);
    assert!(Arc::ptr_eq(&old_arcs[0], &new_arcs[0]));
    assert!(!Arc::ptr_eq(&old_arcs[1], &new_arcs[1]));
    assert_eq!(auto_of(&new, T1, 2), None);
    assert_eq!(note_of(&new, T1, 2).center.manual, Some(Cents(6050.0)));
}

// ---- PC9 の後半: 再解析の後に手の値を消す ----

#[test]
fn reset_after_reanalysis_returns_to_base() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![
            note(1, 6040.0),
            with_auto(curved(note(2, 6040.0)), Some(6100.0)),
        ]])],
    )
    .with_key(Some(c_major()));
    let effective = |doc: &Document, id: u64| note_of(doc, T1, id).effective_center();

    let corrected = applied(&apply_all(0.5), &doc);
    let moved = applied(
        &Command::SetNoteCenters {
            track: T1,
            centers: vec![(NoteId(1), Cents(6045.0)), (NoteId(2), Cents(6050.0))],
        },
        &corrected,
    );
    assert_eq!(auto_of(&moved, T1, 1), Some(6020.0));
    // 手で直した音符を含むフレーズは残り、描いたカーブを持たない音符の補正の値だけが消える
    let reanalyzed = applied(&reanalyze(T1, hash(1), Vec::new()), &moved);
    assert_eq!(auto_of(&reanalyzed, T1, 1), None);
    assert_eq!(auto_of(&reanalyzed, T1, 2), Some(6100.0));
    assert_eq!(effective(&reanalyzed, 1), Cents(6045.0));
    assert_eq!(effective(&reanalyzed, 2), Cents(6050.0));

    // 手の値を消すと、描いたカーブを持たない音符は解析値、持つ音符は補正の値に戻る
    let reset = applied(
        &Command::ResetNoteCenters {
            track: T1,
            notes: vec![NoteId(1), NoteId(2)],
        },
        &reanalyzed,
    );
    assert_eq!(effective(&reset, 1), Cents(6040.0));
    assert_eq!(effective(&reset, 2), Cents(6100.0));
}

// ---- PC12: 新しく読み込んだトラック ----

#[test]
fn newly_loaded_track_has_no_auto_until_reapplied() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![note(1, 6040.0), note(2, 6140.0)]])],
    )
    .with_key(Some(c_major()));
    let corrected = applied(&apply_all(1.0), &doc);
    assert_eq!(corrected.auto_pitch(), record(Some(c_major()), false));

    // 歌ってみたボーカルのトラックを足して、解析を入れる
    let added = applied(
        &Command::AddTrack {
            role: TrackRole::CoverVocal,
            source: hash(1),
            name: "new".to_string(),
        },
        &corrected,
    );
    let with_notes = applied(
        &reanalyze(
            T2,
            hash(1),
            // 中心音高は目標 (6000・6200) と違う値
            vec![
                analyzed_with_center(0, 4800, 6040.0),
                analyzed_with_center(20_000, 24_800, 6140.0),
            ],
        ),
        &added,
    );
    assert_eq!(auto_of(&with_notes, T2, 1), None);
    assert_eq!(auto_of(&with_notes, T2, 2), None);
    // 補正済みのトラックと、記録は変わらない
    assert_eq!(auto_of(&with_notes, T1, 1), Some(6000.0));
    assert_eq!(with_notes.auto_pitch(), record(Some(c_major()), false));

    // 次の補正で、新しいトラックも補正される
    let again = applied(&apply_all(1.0), &with_notes);
    assert_eq!(auto_of(&again, T2, 1), Some(6000.0));
    assert_eq!(auto_of(&again, T2, 2), Some(6200.0));
}

// ---- Review Focus 5: 再解析の Undo ----

#[test]
fn undo_after_reanalysis_restores_auto_and_record() {
    let mut fixture = Fixture::new("reanalysis-undo");
    let doc =
        fixture.install(pc11_doc(fixture.source).with_auto_pitch(record(Some(c_major()), false)));
    let after = fixture.assert_one_step_and_one_undo(pc11_reanalysis(fixture.source), &doc);
    assert_eq!(auto_of(&after, T1, 1), None);
    assert_eq!(after.auto_pitch(), record(Some(c_major()), true));
    // Undo の後は、補正の値と記録が両方とも元のまま
    let undone = fixture.session.document();
    assert_eq!(auto_of(undone, T1, 1), Some(6020.0));
    assert_eq!(undone.auto_pitch(), record(Some(c_major()), false));
    assert_eq!(**undone, doc);
}
