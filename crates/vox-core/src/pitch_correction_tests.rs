//! お手本なしのピッチ補正のコマンドと補正の数のテスト (f061 の PC3〜PC10・PC19 と、実装計画の Review Focus 2・4、f129 の
//! 検証項目 A3・A4・A9)。
//! 期待値は literal。 キーは主に C 長調 (`c_major`) かキーなしで、ほかのキーは、キーを変えた後の補正と、トラックごとのキー
//! (f129) の確認に使う。 補正率は 0.5 など厳密に表せる値を中心にする。

use crate::PitchStrength;
use std::collections::BTreeSet;
use std::sync::Arc;

use vox_model::{CurveOverride, CurveSpan};

use crate::test_support::{TempDir, base_note, config, key_of, load_and_wait, registry_with};
use crate::{
    AnalysisHash, AutoPitchRecord, BeatResolution, Cents, Command, Document, FrameCount, KeyChoice,
    KeyMode, Layered, MusicalKey, Note, NoteId, NoteScaleKind, OutputSpan, Phrase,
    PitchCorrectionCounts, Seconds, Session, SongKey, SourceFrame, SourceHash, SourceRange,
    TempoSection, TempoSections, TimingCorrection, TimingRecord, TimingRecordChange,
    TrackCorrection, TrackFrame, TrackId, TrackKey, TrackRole, VocalAnalysis, has_pitch_correction,
    pitch_correction_counts,
};
use vox_testkit::wav_pcm16;

const T1: TrackId = TrackId(1);
const T2: TrackId = TrackId(2);

pub(crate) fn c_major() -> MusicalKey {
    key_of(0, KeyMode::Major)
}

pub(crate) fn record(
    keys: &[(TrackId, Option<MusicalKey>)],
    reanalyzed: bool,
) -> Option<AutoPitchRecord> {
    Some(AutoPitchRecord {
        tracks: keys
            .iter()
            .map(|&(id, key)| (id, TrackCorrection { key, timing: None }))
            .collect(),
        reanalyzed,
    })
}

/// `Option` の中身。 `None` ならテストを失敗させる。
pub(crate) fn some<T>(value: Option<T>, what: &str) -> T {
    assert!(value.is_some(), "{what}");
    value.unwrap()
}

// ---- 音符とドキュメントの組み立て ----

/// 元音源 `start..end` の音符。 解析値の中心音高は `base`。 手の値・補正の値はなし。
pub(crate) fn note_at(id: u64, start: u64, end: u64, base: f64) -> Note {
    let basic = base_note(id, start, end);
    Note {
        center: Layered {
            base: Cents(base),
            ..basic.center
        },
        confidence: 0.75,
        ..basic
    }
}

/// 識別子 `id` から決まる 4800 フレームの音符 (音符どうしは離れる)。
pub(crate) fn note(id: u64, base: f64) -> Note {
    note_at(id, id * 10_000, id * 10_000 + 4800, base)
}

fn with_auto(mut note: Note, auto: Option<f64>) -> Note {
    note.center.auto = auto.map(Cents);
    note
}

pub(crate) fn manual(mut note: Note, value: f64) -> Note {
    note.center.manual = Some(Cents(value));
    note
}

pub(crate) fn muted(mut note: Note) -> Note {
    note.muted = true;
    note
}

/// 補正の保留の印を付けた音符。
pub(crate) fn held(mut note: Note) -> Note {
    note.pitch_correction_held = true;
    note
}

/// 揺れの倍率だけを 50% に手で直した音符。
fn modulated(mut note: Note) -> Note {
    note.modulation_scale.manual = Some(0.5);
    note
}

pub(crate) fn curved(mut note: Note) -> Note {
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

pub(crate) fn analysis_of(phrases: Vec<Vec<Note>>) -> VocalAnalysis {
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
pub(crate) fn build_doc(
    source: SourceHash,
    tracks: Vec<(TrackRole, Option<Vec<Vec<Note>>>)>,
) -> Document {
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

pub(crate) fn hash(byte: u8) -> SourceHash {
    SourceHash([byte; 32])
}

pub(crate) fn cover(phrases: Vec<Vec<Note>>) -> (TrackRole, Option<Vec<Vec<Note>>>) {
    (TrackRole::CoverVocal, Some(phrases))
}

pub(crate) fn track_notes(doc: &Document, track: TrackId) -> Vec<Note> {
    let found = doc.tracks().iter().find(|t| t.id == track);
    let analysis = some(some(found, "トラック").analysis.as_ref(), "解析結果");
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().to_vec())
        .collect()
}

pub(crate) fn note_of(doc: &Document, track: TrackId, id: u64) -> Note {
    some(
        track_notes(doc, track)
            .into_iter()
            .find(|n| n.id == NoteId(id)),
        "音符",
    )
}

pub(crate) fn auto_of(doc: &Document, track: TrackId, id: u64) -> Option<f64> {
    note_of(doc, track, id).center.auto.map(|cents| cents.0)
}

pub(crate) fn phrase_arcs(doc: &Document, track: TrackId) -> Vec<Arc<Phrase>> {
    let found = doc.tracks().iter().find(|t| t.id == track);
    some(some(found, "トラック").analysis.as_ref(), "解析結果")
        .phrases
        .clone()
}

fn registry() -> crate::test_support::TestRegistry {
    registry_with("pc", &[(1, 48000, 48000)])
}

/// 適用した結果 (`None` ならテストを失敗させる)。
pub(crate) fn applied(command: &Command, doc: &Document) -> Document {
    let reg = registry();
    some(command.apply_to(doc, &reg.registry), "ドキュメントが変わる")
}

pub(crate) fn rejected(command: &Command, doc: &Document) {
    let reg = registry();
    assert_eq!(command.apply_to(doc, &reg.registry), None, "{command:?}");
}

pub(crate) fn apply_all(amount: f64) -> Command {
    Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(amount),
        timings: Vec::new(),
    }
}

pub(crate) fn ids(values: &[u64]) -> BTreeSet<NoteId> {
    values.iter().copied().map(NoteId).collect()
}

pub(crate) fn apply_notes(track: TrackId, values: &[u64], amount: f64) -> Command {
    Command::ApplyPitchCorrectionToNotes {
        track,
        notes: ids(values),
        amount,
        timing: None,
    }
}

pub(crate) fn clear_notes(track: TrackId, values: &[u64]) -> Command {
    Command::ClearPitchCorrectionOfNotes {
        track,
        notes: ids(values),
        quantizes: Vec::new(),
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
pub(crate) struct Fixture {
    // セッション (メモリマップを持つ) を、一時フォルダより先に解放する
    pub(crate) session: Session,
    pub(crate) source: SourceHash,
    _tmp: TempDir,
}

impl Fixture {
    pub(crate) fn new(label: &str) -> Fixture {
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
    pub(crate) fn install(&mut self, doc: Document) -> Document {
        self.session.reset_for_test(doc.clone());
        doc
    }

    /// コマンドを 1 回適用して、履歴が 1 段増え、1 回の Undo で元の版に戻ることを確かめる。 適用後の版を返す。
    pub(crate) fn assert_one_step_and_one_undo(
        &mut self,
        command: Command,
        before: &Document,
    ) -> Document {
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
    .with_auto_pitch(record(&[(T1, None), (T2, None)], true))
}

#[test]
fn apply_pitch_correction_writes_every_note() {
    let doc = pc4_doc(hash(1));
    let new = applied(&apply_all(0.5), &doc);

    // すべての音符に、C 長調の目標 (6040 -> 6000、6140 -> 6200) への 0.5 の値が入る。 手で直した音符は、印か `center.manual` で
    // 画面と音を保つ (印と `center.manual` は `five_rows` のテストで確かめる)。 ほかの値は変わらない
    let expect = |track: TrackId, id: u64, edit: &dyn Fn(Note) -> Note| {
        assert_eq!(
            note_of(&new, track, id),
            edit(note_of(&doc, track, id)),
            "トラック {track:?} の音符 {id}"
        );
    };
    let plain = |auto: f64| move |note: Note| with_auto(note, Some(auto));
    expect(T1, 1, &plain(6020.0));
    // 揺れの倍率だけを手で直した音符は、手で直した音符なので印が付く
    expect(T1, 2, &|note| held(with_auto(note, Some(6170.0))));
    // `center.manual` を持つ音符は、値だけを書き換える
    expect(T1, 3, &plain(6020.0));
    // 前の補正の後に手を入れた音符は、直前の有効な中心音高 (前の `center.auto`) を `center.manual` に固定する
    expect(T1, 4, &|note| with_auto(manual(note, 5100.0), Some(6020.0)));
    expect(T1, 5, &|note| with_auto(manual(note, 5200.0), Some(6020.0)));
    expect(T1, 6, &plain(6020.0));
    expect(T1, 7, &plain(6020.0));
    expect(T2, 11, &plain(6020.0));
    expect(T2, 12, &plain(6170.0));
    expect(T2, 13, &plain(6020.0));

    // 解析のないトラック・歌ってみたボーカルでないトラックは `Arc` を共有する。 どのフレーズも音符が変わる
    let old1 = phrase_arcs(&doc, T1);
    let new1 = phrase_arcs(&new, T1);
    for index in 0..3 {
        assert!(!Arc::ptr_eq(&old1[index], &new1[index]), "フレーズ {index}");
    }
    let old2 = phrase_arcs(&doc, T2);
    let new2 = phrase_arcs(&new, T2);
    for index in 0..2 {
        assert!(!Arc::ptr_eq(&old2[index], &new2[index]), "フレーズ {index}");
    }
    assert!(
        Arc::ptr_eq(&doc.tracks()[2], &new.tracks()[2]),
        "解析のないトラック"
    );
    assert!(Arc::ptr_eq(&doc.tracks()[3], &new.tracks()[3]), "カラオケ");

    // 記録は、解析を持つ歌ってみたボーカルのそれぞれに {今のキー}、再解析なし。 キーは変わらない
    let both = [(T1, Some(c_major())), (T2, Some(c_major()))];
    assert_eq!(new.auto_pitch(), record(&both, false).as_ref());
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
    let both = [(T1, Some(c_major())), (T2, Some(c_major()))];
    assert_eq!(after.auto_pitch(), record(&both, false).as_ref());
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
    assert_eq!(after.auto_pitch(), record(&[(T1, None)], false).as_ref());
}

#[test]
fn apply_pitch_correction_without_notes_is_none() {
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
fn the_record_and_the_value_are_written_when_every_note_is_hand_edited() {
    // 手で直した音符だけでも、補正の値と適用した記録を書く
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![manual(note(1, 6040.0), 6050.0)]])],
    );
    let new = applied(&apply_all(0.5), &doc);
    assert_eq!(new.auto_pitch(), record(&[(T1, None)], false).as_ref());
    assert_eq!(auto_of(&new, T1, 1), Some(6020.0));
    assert_eq!(note_of(&new, T1, 1).center.manual, Some(Cents(6050.0)));
    assert!(!Arc::ptr_eq(&doc.tracks()[0], &new.tracks()[0]));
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

/// 描いたカーブを持つ音符だけのフレーズ (補正の値を持つ)。 音符の識別子は `id`。
fn curved_only_phrase(id: u64) -> Vec<Note> {
    vec![with_auto(curved(note(id, 6040.0)), Some(6020.0))]
}

/// 各トラックは、6 種の音符のフレーズと、描いたカーブを持つ音符だけのフレーズ (識別子 7 と 17) を持つ。
fn pc6_doc(source: SourceHash, tracks: usize) -> Document {
    let mut specs = vec![cover(vec![six_kinds(1), curved_only_phrase(7)])];
    if tracks == 2 {
        specs.push(cover(vec![six_kinds(11), curved_only_phrase(17)]));
    }
    build_doc(source, specs).with_auto_pitch(record(&[(T1, Some(c_major()))], false))
}

#[test]
fn clear_pitch_correction_removes_every_value_including_curved_notes() {
    for tracks in [1, 2] {
        let doc = pc6_doc(hash(1), tracks);
        let new = applied(&Command::ClearPitchCorrection, &doc);
        let ids: Vec<(TrackId, u64)> = if tracks == 1 {
            (1..=7).map(|id| (T1, id)).collect()
        } else {
            (1..=7)
                .map(|id| (T1, id))
                .chain((11..=17).map(|id| (T2, id)))
                .collect()
        };
        // 描いたカーブを持つ音符の値も消え、`center.manual` は残る
        for (track, id) in ids {
            let old = note_of(&doc, track, id);
            assert_eq!(
                note_of(&new, track, id),
                with_auto(old, None),
                "トラック {track:?} の音符 {id}"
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
    // 描いたカーブを持つ音符の補正の値は、記録がなくても消せる
    let curved_only = build_doc(
        hash(1),
        vec![cover(vec![vec![with_auto(
            curved(note(1, 6040.0)),
            Some(6020.0),
        )]])],
    );
    let new = applied(&Command::ClearPitchCorrection, &curved_only);
    assert_eq!(auto_of(&new, T1, 1), None);
    rejected(&Command::ClearPitchCorrection, &new);
    // 記録だけがあれば、記録を消す (トラックは変えない)
    let record_only = one_track_doc(None).with_auto_pitch(record(&[(T1, None)], true));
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

    // 手で直した音符も補正の値を持つ
    assert_cents(auto_of(&all, T1, 4), 6008.0, "全体 4");
    assert_cents(auto_of(&all, T1, 5), 6008.0, "全体 5");

    // 3 つ (手で直した音符を含む) を選んで別の補正率にする。 選んだ 3 つだけが変わる
    let some_notes = applied(&apply_notes(T1, &[1, 2, 4], 0.3), &all);
    assert_cents(auto_of(&some_notes, T1, 1), 6028.0, "選んだ 1");
    assert_cents(auto_of(&some_notes, T1, 2), 6158.0, "選んだ 2");
    assert_cents(auto_of(&some_notes, T1, 4), 6028.0, "選んだ 4");
    assert_eq!(
        note_of(&some_notes, T1, 4).center.manual,
        Some(Cents(6050.0)),
        "手で直した音高は変わらない"
    );
    assert_eq!(note_of(&some_notes, T1, 3), note_of(&all, T1, 3));
    assert_eq!(note_of(&some_notes, T1, 5), note_of(&all, T1, 5));
    // 変わらないフレーズは `Arc` を共有する
    assert!(Arc::ptr_eq(
        &phrase_arcs(&all, T1)[1],
        &phrase_arcs(&some_notes, T1)[1]
    ));

    // 全体を同じ補正率でかけ直すと、選んだ音符も元の値に戻る
    let again = applied(&apply_all(0.8), &some_notes);
    assert_eq!(track_notes(&again, T1), track_notes(&all, T1));
}

#[test]
fn notes_variant_writes_the_record_only_when_there_is_none() {
    let doc = one_track_doc(None).with_key(Some(c_major()));
    // 記録がなければ {今のキー、偽}
    let new = applied(&apply_notes(T1, &[1], 1.0), &doc);
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );
    // そのトラックの記録があり、音の高さの補正の値を持つ音符があれば変えない (キーが違っても、再解析の印があっても)
    let recorded = one_track_doc(Some(6020.0))
        .with_key(Some(c_major()))
        .with_auto_pitch(record(&[(T1, None)], true));
    let new = applied(&apply_notes(T1, &[1], 1.0), &recorded);
    assert_eq!(new.auto_pitch(), record(&[(T1, None)], true).as_ref());
    assert_eq!(auto_of(&new, T1, 1), Some(6000.0));
    // 同じ補正率でもう一度は変わらない
    rejected(&apply_notes(T1, &[1], 1.0), &new);
}

/// 解析結果を持つ歌ってみたボーカル 2 つ (各 1 音符) で、曲のキーが C 長調のドキュメント。
fn two_cover_doc(source: SourceHash) -> Document {
    build_doc(
        source,
        vec![
            cover(vec![vec![note(1, 6040.0)]]),
            cover(vec![vec![note(1, 6040.0)]]),
        ],
    )
    .with_key(Some(c_major()))
}

#[test]
fn full_correction_rebuilds_the_records_of_every_target_track() {
    // 前の記録にだけあるトラック (9) は残らず、対象の 2 つのトラックが今のキーになる
    let stale = record(&[(T1, None), (TrackId(9), Some(c_major()))], true);
    let doc = two_cover_doc(hash(1)).with_auto_pitch(stale);
    let new = applied(&apply_all(0.5), &doc);
    let both = [(T1, Some(c_major())), (T2, Some(c_major()))];
    assert_eq!(new.auto_pitch(), record(&both, false).as_ref());
}

/// タイミングの値を渡さない補正は、全体でも選んだ音符だけでも、今のタイミングの記録を残す。 項目を足すときは「なし」にする。
#[test]
fn corrections_without_timing_values_keep_the_timing_record() {
    let section = TempoSection {
        start: None,
        bpm: 120.0,
        bar_start: Seconds(0.0),
        on_detected_beats: false,
    };
    let timing = TimingRecord::new(
        some(TempoSections::new(vec![section]), "区切り"),
        BeatResolution::Eighth,
    );
    let correction = |timing: Option<TimingRecord>| TrackCorrection {
        key: Some(c_major()),
        timing,
    };
    let recorded = |entries: Vec<(TrackId, TrackCorrection)>| {
        Some(AutoPitchRecord {
            tracks: entries.into_iter().collect(),
            reanalyzed: false,
        })
    };
    let doc = two_cover_doc(hash(1))
        .with_auto_pitch(recorded(vec![(T1, correction(Some(timing.clone())))]));

    let selected = applied(&apply_notes(T1, &[1], 1.0), &doc);
    assert_eq!(selected.auto_pitch(), doc.auto_pitch());

    let other = applied(&apply_notes(T2, &[1], 1.0), &doc);
    let both = vec![(T1, correction(Some(timing))), (T2, correction(None))];
    assert_eq!(other.auto_pitch(), recorded(both.clone()).as_ref());

    let full = applied(&apply_all(0.5), &doc);
    assert_eq!(full.auto_pitch(), recorded(both).as_ref());
}

#[test]
fn notes_variant_adds_the_record_of_a_track_that_has_none() {
    let doc = two_cover_doc(hash(1)).with_auto_pitch(record(&[(T1, None)], true));
    let new = applied(&apply_notes(T2, &[1], 1.0), &doc);
    // 足すのは対象のトラックだけ。 ほかのトラックの記録と再解析の印は変えない
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, None), (T2, Some(c_major()))], true).as_ref()
    );
}

#[test]
fn notes_variant_keeps_the_record_of_the_track_after_the_key_changes() {
    let doc = two_cover_doc(hash(1));
    let first = applied(&apply_notes(T1, &[1], 1.0), &doc);
    let a_minor = key_of(9, KeyMode::Minor);
    let changed = first.with_key(Some(a_minor));
    let again = applied(&apply_notes(T1, &[1], 0.5), &changed);
    assert_eq!(
        again.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );
}

#[test]
fn reanalysis_adds_the_record_of_the_reanalyzed_track_when_it_has_none() {
    let with_auto_note = || cover(vec![vec![with_auto(note(1, 6040.0), Some(6020.0))]]);
    let doc = build_doc(hash(1), vec![with_auto_note(), with_auto_note()])
        .with_key(Some(c_major()))
        .with_auto_pitch(record(&[(T2, None)], false));
    let new = applied(&reanalyze(T1, hash(1), vec![analyzed_at(0, 4800)]), &doc);
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major())), (T2, None)], true).as_ref()
    );
    // 記録がまったくなければ、解析し直したトラックの記録だけを作る
    let new = applied(
        &reanalyze(T1, hash(1), vec![analyzed_at(0, 4800)]),
        &doc.with_auto_pitch(None),
    );
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], true).as_ref()
    );
}

#[test]
fn clear_of_notes_removes_the_selected_notes_including_curved_ones() {
    let mut notes = six_kinds(1);
    notes.push(with_auto(note(7, 6040.0), Some(6020.0)));
    // 選んでいない音符だけのフレーズ (補正の値を持つが、消す対象ではない)
    let unselected_phrase = vec![with_auto(note(8, 6040.0), Some(6020.0))];
    let doc = build_doc(hash(1), vec![cover(vec![notes, unselected_phrase])])
        .with_auto_pitch(record(&[(T1, Some(c_major()))], true));
    let new = applied(&clear_notes(T1, &[1, 2, 3, 4, 5, 6]), &doc);
    assert!(
        Arc::ptr_eq(&phrase_arcs(&doc, T1)[1], &phrase_arcs(&new, T1)[1]),
        "選んでいない音符だけのフレーズは変わらない"
    );
    assert_eq!(auto_of(&new, T1, 8), Some(6020.0));
    // 描いたカーブを持つ音符の値も消え、`center.manual` は残る
    for id in 1..=6 {
        assert_eq!(
            note_of(&new, T1, id),
            with_auto(note_of(&doc, T1, id), None),
            "音符 {id}"
        );
    }
    assert_eq!(
        note_of(&new, T1, 7),
        note_of(&doc, T1, 7),
        "選んでいない音符"
    );
    // 記録は変えない
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], true).as_ref()
    );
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
    let recorded = fixture_doc.auto_pitch().cloned();
    assert_eq!(recorded, record(&[(T1, None), (T2, None)], false));
    let new = applied(
        &Command::SetKey {
            key: Some(key_of(9, KeyMode::Minor)),
        },
        &fixture_doc,
    );
    assert_eq!(new.auto_pitch(), recorded.as_ref());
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
    // 描いたカーブを持つ音符も補正の値を書き換える (前の高さ 6100 は手で動かして `center.manual` の 6050 になった)
    assert_eq!(auto_of(&moved, T1, 2), Some(6020.0));

    // 動かした後のかけ直しは、`auto` を書き換えるが、手で動かした有効値は変えない
    let reapplied = apply(apply_all(1.0), &moved);
    assert_eq!(auto_of(&reapplied, T1, 1), Some(6000.0));
    assert_eq!(effective(&reapplied, 1), Cents(6045.0));
    assert_eq!(effective(&reapplied, 2), Cents(6050.0));

    // 手の値を消すと、有効値は `auto` に戻る
    let reset = Command::ResetNoteCenters {
        track: T1,
        notes: vec![NoteId(1), NoteId(2)],
    };
    let back = apply(reset.clone(), &moved);
    assert_eq!(effective(&back, 1), Cents(6020.0));
    assert_eq!(effective(&back, 2), Cents(6020.0));

    // 動かした後に補正を消してから手の値を消すと、描いたカーブを持つ音符も含めて解析値
    let cleared = apply(Command::ClearPitchCorrection, &moved);
    assert_eq!(auto_of(&cleared, T1, 1), None);
    assert_eq!(effective(&cleared, 1), Cents(6045.0));
    assert_eq!(auto_of(&cleared, T1, 2), None);
    let reset_after_clear = apply(reset, &cleared);
    assert_eq!(effective(&reset_after_clear, 1), Cents(6040.0));
    assert_eq!(effective(&reset_after_clear, 2), Cents(6040.0));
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
            timings: None,
            quantizes: None,
            settled: Vec::new(),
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
            timings: None,
            quantizes: None,
            settled: Vec::new(),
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
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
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
            note(1, 6040.0),                          // 手で直していない・補正の値なし
            with_auto(note(2, 6040.0), Some(6020.0)), // 手で直していない・補正の値あり
            with_auto(manual(note(3, 6040.0), 6050.0), Some(6020.0)), // 手で直した・補正の値あり
            held(with_auto(muted(note(4, 6040.0)), Some(6020.0))), // 無音・補正の値あり・印あり
            with_auto(curved(note(5, 6040.0)), Some(6020.0)), // 描いたカーブ・補正の値あり
            curved(manual(note(6, 6040.0), 6050.0)),  // 手で直し描いたカーブ・補正の値なし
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
            notes: 8,
            hand_edited: 4,
            clearable: 6,
            clearable_kept: 2,
        }
    );
    assert_eq!(
        pitch_correction_counts(&Document::new()),
        PitchCorrectionCounts::default()
    );
    assert_eq!(
        PitchCorrectionCounts::default(),
        PitchCorrectionCounts {
            notes: 0,
            hand_edited: 0,
            clearable: 0,
            clearable_kept: 0,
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
            notes: 5,
            hand_edited: 2,
            clearable: 0,
            clearable_kept: 0,
        }
    );
    // 補正率 0.0 で書いた `center.auto` も、補正の値として数える。 手で直した 2 つは印か `center.manual` で保つ
    let zero = applied(&apply_all(0.0), &doc);
    assert_eq!(
        pitch_correction_counts(&zero),
        PitchCorrectionCounts {
            notes: 5,
            hand_edited: 2,
            clearable: 5,
            clearable_kept: 2,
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

    // 補正の記録は、{解析し直したトラックに今のキー、再解析の印あり}
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], true).as_ref()
    );
    assert_eq!(new.key(), Some(c_major()));
}

#[test]
fn reanalysis_keeps_the_key_of_an_existing_record() {
    let doc = pc11_doc(hash(1))
        .with_key(Some(c_major()))
        .with_auto_pitch(record(&[(T1, None)], false));
    let new = applied(&pc11_reanalysis(hash(1)), &doc);
    assert_eq!(new.auto_pitch(), record(&[(T1, None)], true).as_ref());
    // 記録の印が立っていても、立てたままにする
    let marked = doc.with_auto_pitch(record(&[(T1, None)], true));
    let new = applied(&pc11_reanalysis(hash(1)), &marked);
    assert_eq!(new.auto_pitch(), record(&[(T1, None)], true).as_ref());
}

#[test]
fn reanalysis_marks_the_record_when_only_a_replaced_phrase_had_auto() {
    // 手で直した値がなく、フレーズごと置き換わる音符の補正の値も、消えた数に入る
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![with_auto(note(1, 6040.0), Some(6020.0))]])],
    )
    .with_auto_pitch(record(&[(T1, None)], false));
    let new = applied(&reanalyze(T1, hash(1), vec![analyzed_at(0, 4800)]), &doc);
    assert_eq!(new.auto_pitch(), record(&[(T1, None)], true).as_ref());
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
    .with_auto_pitch(record(&[(T1, None)], false));
    let new = applied(
        &reanalyze(T1, hash(1), vec![analyzed_at(300_000, 304_800)]),
        &doc,
    );
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, None)], false).as_ref(),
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
    .with_auto_pitch(record(&[(T1, None)], false));
    let new = applied(&reanalyze(T1, hash(1), Vec::new()), &with_one);
    assert_eq!(new.auto_pitch(), record(&[(T1, None)], true).as_ref());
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
    assert_eq!(auto_of(&reanalyzed, T1, 2), Some(6020.0));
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
    assert_eq!(effective(&reset, 2), Cents(6020.0));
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
    assert_eq!(
        corrected.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );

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
    assert_eq!(
        with_notes.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );

    // 次の補正で、新しいトラックも補正される
    let again = applied(&apply_all(1.0), &with_notes);
    assert_eq!(auto_of(&again, T2, 1), Some(6000.0));
    assert_eq!(auto_of(&again, T2, 2), Some(6200.0));
}

// ---- Review Focus 5: 再解析の Undo ----

#[test]
fn undo_after_reanalysis_restores_auto_and_record() {
    let mut fixture = Fixture::new("reanalysis-undo");
    let doc = fixture
        .install(pc11_doc(fixture.source).with_auto_pitch(record(&[(T1, Some(c_major()))], false)));
    let after = fixture.assert_one_step_and_one_undo(pc11_reanalysis(fixture.source), &doc);
    assert_eq!(auto_of(&after, T1, 1), None);
    assert_eq!(
        after.auto_pitch(),
        record(&[(T1, Some(c_major()))], true).as_ref()
    );
    // Undo の後は、補正の値と記録が両方とも元のまま
    let undone = fixture.session.document();
    assert_eq!(auto_of(undone, T1, 1), Some(6020.0));
    assert_eq!(
        undone.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );
    assert_eq!(**undone, doc);
}

// ---- f080: すべての音符に補正の値を書く ----

/// 表の 5 つの行の音符を 1 つずつ持つ (識別子は `first_id` から)。 すべて解析値 6040、キーは C 長調で補正率 0.5 なら新しい値は 6020。
/// 1 行目: 手で直していない。 2 行目: `center.manual` を持つ。 3 行目: 印がある。
/// 4 行目: 無音で `center.auto` がない。 5 行目: 補正の後に揺れを手で直した (前の `center.auto` は端数を持つ)。
fn five_rows(first_id: u64) -> Vec<Note> {
    vec![
        note(first_id, 6040.0),
        with_auto(manual(note(first_id + 1, 6040.0), 6055.0), Some(6010.0)),
        held(with_auto(muted(note(first_id + 2, 6040.0)), Some(5000.0))),
        muted(note(first_id + 3, 6040.0)),
        with_auto(modulated(note(first_id + 4, 6040.0)), Some(6100.123)),
    ]
}

fn five_rows_doc(source: SourceHash) -> Document {
    build_doc(source, vec![cover(vec![five_rows(1)])]).with_key(Some(c_major()))
}

/// `five_rows` の音符を補正率 0.5 でかけた後の状態を、`before` と比べて確かめる。 `first_id` は音符の識別子の先頭。
/// 表の「画面と音」(有効な中心音高) も確かめる。
fn assert_five_rows_after_half_correction(before: &Document, after: &Document, first_id: u64) {
    let get = |doc: &Document, offset: u64| note_of(doc, T1, first_id + offset);
    // 1 行目: 補正後の高さに動く
    let (old, new) = (get(before, 0), get(after, 0));
    assert_eq!(new, with_auto(old, Some(6020.0)), "1 行目");
    assert_eq!(new.effective_center(), Cents(6020.0), "1 行目の有効値");
    // 2 行目: `center.manual` が優先
    let (old, new) = (get(before, 1), get(after, 1));
    assert_eq!(new, with_auto(old.clone(), Some(6020.0)), "2 行目");
    assert_eq!(
        new.effective_center(),
        old.effective_center(),
        "2 行目の有効値"
    );
    // 3 行目: 印は付けたまま。 解析値のまま
    let (old, new) = (get(before, 2), get(after, 2));
    assert_eq!(new, with_auto(old.clone(), Some(6020.0)), "3 行目");
    assert!(new.pitch_correction_held, "3 行目の印");
    assert_eq!(new.effective_center(), Cents(6040.0), "3 行目の有効値");
    // 4 行目: 印を付ける。 解析値のまま
    let (old, new) = (get(before, 3), get(after, 3));
    assert_eq!(new, with_auto(held(old), Some(6020.0)), "4 行目");
    assert_eq!(new.effective_center(), Cents(6040.0), "4 行目の有効値");
    // 5 行目: 直前の有効な中心音高を `center.manual` に固定する (ビット単位で同じ)。 印はなし
    let (old, new) = (get(before, 4), get(after, 4));
    let previous = old.effective_center();
    assert_eq!(previous, Cents(6100.123));
    assert_eq!(
        new,
        with_auto(manual(old, previous.0), Some(6020.0)),
        "5 行目"
    );
    assert!(!new.pitch_correction_held, "5 行目の印");
    assert_eq!(
        new.center.manual.map(|cents| cents.0.to_bits()),
        Some(previous.0.to_bits()),
        "5 行目の固定はビット単位で同じ"
    );
    assert_eq!(
        new.effective_center().0.to_bits(),
        previous.0.to_bits(),
        "5 行目の有効値はビット単位で同じ"
    );
}

#[test]
fn apply_to_all_writes_auto_to_every_note_and_sets_the_hold_by_the_five_rows() {
    let doc = five_rows_doc(hash(1));
    let new = applied(&apply_all(0.5), &doc);
    assert_five_rows_after_half_correction(&doc, &new, 1);
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );
}

#[test]
fn apply_to_notes_writes_auto_to_the_selected_notes_by_the_five_rows() {
    // 選んでいない音符 (識別子 6、手で直した音符) は変わらない
    let mut notes = five_rows(1);
    notes.push(muted(note(6, 6040.0)));
    let doc = build_doc(hash(1), vec![cover(vec![notes])]).with_key(Some(c_major()));
    let new = applied(&apply_notes(T1, &[1, 2, 3, 4, 5], 0.5), &doc);
    assert_five_rows_after_half_correction(&doc, &new, 1);
    assert_eq!(
        note_of(&new, T1, 6),
        note_of(&doc, T1, 6),
        "選んでいない音符"
    );
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );
}

#[test]
fn only_the_hand_edited_definition_decides_the_hold() {
    // J1: 開始位置・長さ・境界の印・音量だけを手で直した音符と、倍率が 100% ちょうどの音符は、手で直した音符ではない (1 行目)
    let mut timing = note(1, 6040.0);
    timing.timing.manual = Some(timing.timing.base);
    let mut boundaries = note(2, 6040.0);
    boundaries.boundaries_edited = true;
    let mut gain = note(3, 6040.0);
    gain.gain_db.manual = Some(3.0);
    let mut unit_modulation = note(4, 6040.0);
    unit_modulation.modulation_scale.manual = Some(1.0);
    let mut unit_drift = note(5, 6040.0);
    unit_drift.drift_scale.manual = Some(1.0);
    // 100% 以外の倍率は手で直した音符 (印が付く)
    let half_modulation = modulated(note(6, 6040.0));
    let mut half_drift = note(7, 6040.0);
    half_drift.drift_scale.manual = Some(0.5);
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![
            timing,
            boundaries,
            gain,
            unit_modulation,
            unit_drift,
            half_modulation,
            half_drift,
        ]])],
    )
    .with_key(Some(c_major()));
    let new = applied(&apply_all(0.5), &doc);
    for id in 1..=5 {
        let after = note_of(&new, T1, id);
        assert_eq!(
            after,
            with_auto(note_of(&doc, T1, id), Some(6020.0)),
            "音符 {id}"
        );
        assert!(!after.pitch_correction_held, "音符 {id} の印");
        assert_eq!(after.effective_center(), Cents(6020.0), "音符 {id}");
    }
    for id in 6..=7 {
        let after = note_of(&new, T1, id);
        assert!(after.pitch_correction_held, "音符 {id} の印");
        assert_eq!(after.center.auto, Some(Cents(6020.0)), "音符 {id}");
        assert_eq!(after.effective_center(), Cents(6040.0), "音符 {id}");
    }
}

#[test]
fn applying_does_not_change_hand_edited_values_except_the_fixed_center() {
    // W2: 補正の前後で、すべての音符の `has_manual_edit` が同じ。 手で直した値は 5 行目の `center.manual` を除いて同じ
    let doc = five_rows_doc(hash(1));
    for command in [apply_all(0.5), apply_notes(T1, &[1, 2, 3, 4, 5], 0.5)] {
        let new = applied(&command, &doc);
        for id in 1..=5 {
            let before = note_of(&doc, T1, id);
            let after = note_of(&new, T1, id);
            assert_eq!(
                after.has_manual_edit(),
                before.has_manual_edit(),
                "音符 {id}"
            );
            assert_eq!(after.is_hand_edited(), before.is_hand_edited(), "音符 {id}");
            let mut normalized = after.clone();
            normalized.center.auto = before.center.auto;
            normalized.pitch_correction_held = before.pitch_correction_held;
            if id == 5 {
                normalized.center.manual = before.center.manual;
            }
            assert_eq!(normalized, before, "音符 {id}");
        }
    }
    // 1 回の Undo で前の版 (`Document` の比較) に戻る
    for command in [apply_all(0.5), apply_notes(T1, &[1, 2, 3, 4, 5], 0.5)] {
        let mut fixture = Fixture::new("f080-w2-undo");
        let doc = fixture.install(five_rows_doc(fixture.source));
        let after = fixture.assert_one_step_and_one_undo(command, &doc);
        assert_five_rows_after_half_correction(&doc, &after, 1);
    }
}

#[test]
fn reapplying_follows_the_five_rows_again() {
    // RA: かけ直しの 1 回目と 2 回目
    let mut notes = five_rows(1);
    // 6: `center.manual` と揺れを持つ (補正の値なし)。 印は付かない
    notes.push(modulated(manual(note(6, 6040.0), 6030.0)));
    // 7: 前の補正の後に手で直した状態をすべて解除した音符 (補正の値あり、印なし)。 手で直していないので 1 行目
    notes.push(with_auto(note(7, 6040.0), Some(6100.0)));
    let doc = build_doc(hash(1), vec![cover(vec![notes])]).with_key(Some(c_major()));
    let first = applied(&apply_all(0.5), &doc);
    assert_five_rows_after_half_correction(&doc, &first, 1);
    let six = note_of(&first, T1, 6);
    assert!(!six.pitch_correction_held, "center.manual と揺れを持つ音符");
    assert_eq!(six.center.manual, Some(Cents(6030.0)));
    assert_eq!(six.center.auto, Some(Cents(6020.0)));
    let seven = note_of(&first, T1, 7);
    assert!(!seven.pitch_correction_held);
    assert_eq!(seven.center.manual, None);
    assert_eq!(seven.center.auto, Some(Cents(6020.0)));

    // 2 回目 (補正率 1.0)。 1 回目で固定した 5 行目は 2 行目に当たり、印は付かず `center.manual` のまま
    let second = applied(&apply_all(1.0), &first);
    for id in 1..=7 {
        let before = note_of(&first, T1, id);
        let after = note_of(&second, T1, id);
        assert_eq!(after, with_auto(before.clone(), Some(6000.0)), "音符 {id}");
        assert_eq!(
            after.pitch_correction_held, before.pitch_correction_held,
            "音符 {id} の印"
        );
    }
    let fixed = note_of(&second, T1, 5);
    assert_eq!(fixed.center.manual, Some(Cents(6100.123)));
    assert!(!fixed.pitch_correction_held);
    assert_eq!(fixed.effective_center(), Cents(6100.123));
    assert!(note_of(&second, T1, 4).pitch_correction_held);
    assert_eq!(note_of(&second, T1, 4).effective_center(), Cents(6040.0));
    assert_eq!(note_of(&second, T1, 1).effective_center(), Cents(6000.0));
}

#[test]
fn reapplying_after_an_edit_fixes_the_previous_height_and_reset_goes_to_the_new_auto() {
    // RF: 補正 -> 手を入れる (カーブ・揺れ・ふらつき・無音) -> かけ直し
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![
            note(1, 6040.0),
            note(2, 6040.0),
            note(3, 6040.0),
            note(4, 6040.0),
        ]])],
    )
    .with_key(Some(c_major()));
    let reg = registry();
    let apply = |command: Command, doc: &Document| {
        some(command.apply_to(doc, &reg.registry), "ドキュメントが変わる")
    };
    let corrected = apply(apply_all(0.5), &doc);
    let effective = |doc: &Document, id: u64| note_of(doc, T1, id).effective_center();
    let all: Vec<NoteId> = (1..=4).map(NoteId).collect();

    let mut edited = apply(
        Command::DrawNoteCurve {
            track: T1,
            note: NoteId(1),
            points: vec![
                (SourceFrame(10_100), Cents(6040.0)),
                (SourceFrame(10_200), Cents(6060.0)),
            ],
        },
        &corrected,
    );
    edited = apply(
        Command::SetNoteScale {
            track: T1,
            kind: NoteScaleKind::Modulation,
            notes: vec![NoteId(2)],
            scale: 0.5,
        },
        &edited,
    );
    edited = apply(
        Command::SetNoteScale {
            track: T1,
            kind: NoteScaleKind::Drift,
            notes: vec![NoteId(3)],
            scale: 0.5,
        },
        &edited,
    );
    edited = apply(
        Command::SetNotesMuted {
            track: T1,
            notes: vec![NoteId(4)],
            muted: true,
        },
        &edited,
    );
    for id in 1..=4 {
        assert_eq!(
            effective(&edited, id),
            Cents(6020.0),
            "手を入れた後の音符 {id}"
        );
        assert!(!note_of(&edited, T1, id).pitch_correction_held);
    }

    // かけ直し: 有効な中心音高はビット単位で同じ。 印はなし、`center.manual` は直前の値
    let reapplied = apply(apply_all(1.0), &edited);
    for id in 1..=4 {
        let after = note_of(&reapplied, T1, id);
        assert_eq!(
            after.effective_center().0.to_bits(),
            effective(&edited, id).0.to_bits(),
            "音符 {id}"
        );
        assert!(!after.pitch_correction_held, "音符 {id} の印");
        assert_eq!(after.center.manual, Some(Cents(6020.0)), "音符 {id}");
        assert_eq!(after.center.auto, Some(Cents(6000.0)), "音符 {id}");
    }

    // 「音高を元に戻す」で新しい auto に
    let reset = apply(
        Command::ResetNoteCenters {
            track: T1,
            notes: all.clone(),
        },
        &reapplied,
    );
    for id in 1..=4 {
        assert_eq!(effective(&reset, id), Cents(6000.0), "音符 {id}");
    }

    // 2 回目のかけ直しでも `center.manual` が残る
    let again = apply(apply_all(0.5), &reapplied);
    for id in 1..=4 {
        let after = note_of(&again, T1, id);
        assert_eq!(after.center.manual, Some(Cents(6020.0)), "音符 {id}");
        assert_eq!(after.center.auto, Some(Cents(6020.0)), "音符 {id}");
        assert!(!after.pitch_correction_held);
    }

    // 取り消しでも固定した高さのまま。 そのあと「音高を元に戻す」で解析値になる
    let cleared = apply(Command::ClearPitchCorrection, &again);
    for id in 1..=4 {
        let after = note_of(&cleared, T1, id);
        assert_eq!(after.center.auto, None, "音符 {id}");
        assert_eq!(after.effective_center(), Cents(6020.0), "音符 {id}");
    }
    let back = apply(
        Command::ResetNoteCenters {
            track: T1,
            notes: all,
        },
        &cleared,
    );
    for id in 1..=4 {
        assert_eq!(effective(&back, id), Cents(6040.0), "音符 {id}");
    }
}

#[test]
fn clear_all_removes_auto_and_hold_from_every_note_and_keeps_manual() {
    // C1: カーブの音符と印の音符を含む
    let mut notes = five_rows(1);
    // 6: 補正の値だけを持つ描いたカーブの音符 (印も manual もない手直しの音符)
    notes.push(with_auto(curved(note(6, 6040.0)), Some(6020.0)));
    // 7: 印を持つ描いたカーブの音符
    notes.push(held(with_auto(curved(note(7, 6040.0)), Some(6020.0))));
    let mut fixture = Fixture::new("f080-c1");
    let doc = fixture.install(
        build_doc(fixture.source, vec![cover(vec![notes])])
            .with_key(Some(c_major()))
            .with_auto_pitch(record(&[(T1, Some(c_major()))], false)),
    );
    let after = fixture.assert_one_step_and_one_undo(Command::ClearPitchCorrection, &doc);
    for id in 1..=7 {
        let before = note_of(&doc, T1, id);
        let cleared = note_of(&after, T1, id);
        let mut expected = before.clone();
        expected.center.auto = None;
        expected.pitch_correction_held = false;
        assert_eq!(cleared, expected, "音符 {id}: manual は残る");
        assert_eq!(cleared.center.manual, before.center.manual, "音符 {id}");
    }
    // 印も manual もない手直しの音符は解析値に戻る。 印のある音符と manual の音符は画面と音が変わらない
    assert_eq!(note_of(&after, T1, 5).effective_center(), Cents(6040.0));
    assert_eq!(note_of(&after, T1, 6).effective_center(), Cents(6040.0));
    for id in [2, 3, 7] {
        assert_eq!(
            note_of(&after, T1, id).effective_center(),
            note_of(&doc, T1, id).effective_center(),
            "音符 {id}"
        );
    }
    // 補正の済みが偽 (消せる補正の値も記録もない)
    assert_eq!(pitch_correction_counts(&after).clearable, 0);
    assert_eq!(after.auto_pitch(), None);
}

#[test]
fn clear_notes_removes_auto_and_hold_of_the_selected_notes_only() {
    // C2
    let mut notes = five_rows(1);
    notes.push(held(with_auto(curved(note(6, 6040.0)), Some(6020.0))));
    let doc = build_doc(hash(1), vec![cover(vec![notes])])
        .with_key(Some(c_major()))
        .with_auto_pitch(record(&[(T1, Some(c_major()))], true));
    // 2・3・5・6 を選ぶ (1・4 は選ばない。 1 は補正の値なし、4 は印も補正の値もない)
    let new = applied(&clear_notes(T1, &[2, 3, 5, 6]), &doc);
    for id in [2, 3, 5, 6] {
        let before = note_of(&doc, T1, id);
        let mut expected = before.clone();
        expected.center.auto = None;
        expected.pitch_correction_held = false;
        assert_eq!(note_of(&new, T1, id), expected, "音符 {id}");
    }
    assert_eq!(note_of(&new, T1, 2).center.manual, Some(Cents(6055.0)));
    for id in [1, 4] {
        assert_eq!(note_of(&new, T1, id), note_of(&doc, T1, id), "音符 {id}");
    }
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], true).as_ref(),
        "記録は変えない"
    );

    // 選んだ音符が補正の値を持たなければ何も変えない
    rejected(&clear_notes(T1, &[1, 4]), &doc);
}

#[test]
fn counts_of_the_five_rows_before_and_after_correction() {
    // 補正の前: N (clearable) と M (clearable_kept) は取り消しの数
    let doc = five_rows_doc(hash(1));
    assert_eq!(
        pitch_correction_counts(&doc),
        PitchCorrectionCounts {
            notes: 5,
            hand_edited: 4,
            clearable: 3,
            clearable_kept: 2,
        }
    );
    // 補正の後: 5 つともすべて補正の値を持ち、2〜5 行目は印か `center.manual` を持つ
    let new = applied(&apply_all(0.5), &doc);
    assert_eq!(
        pitch_correction_counts(&new),
        PitchCorrectionCounts {
            notes: 5,
            hand_edited: 4,
            clearable: 5,
            clearable_kept: 4,
        }
    );
    // 1 行目だけ
    let first_only = build_doc(hash(1), vec![cover(vec![vec![note(1, 6040.0)]])]);
    assert_eq!(
        pitch_correction_counts(&first_only),
        PitchCorrectionCounts {
            notes: 1,
            hand_edited: 0,
            clearable: 0,
            clearable_kept: 0,
        }
    );
}

#[test]
fn first_correction_of_a_track_with_only_hand_edited_notes_writes_auto_to_all_of_them() {
    // S1 (core)
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![
            manual(note(1, 6040.0), 6055.0),
            muted(note(2, 6040.0)),
            curved(note(3, 6040.0)),
            modulated(note(4, 6040.0)),
        ]])],
    )
    .with_key(Some(c_major()));
    assert_eq!(pitch_correction_counts(&doc).clearable, 0);
    let new = applied(&apply_all(0.5), &doc);
    for id in 1..=4 {
        assert_eq!(auto_of(&new, T1, id), Some(6020.0), "音符 {id}");
    }
    let counts = pitch_correction_counts(&new);
    assert_eq!((counts.notes, counts.clearable), (4, 4));
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );
}

// ---- f080 Task 3: 編集コマンドでの印の外れ方 (H2・U1・U2・U3・A1・分割・結合・解析し直し) ----

/// 解析値 6040、補正の値 6020 で、印を持つ音符。 `edit` で手で直した値を 1 つ以上足す。
fn held_note(id: u64, edit: impl FnOnce(Note) -> Note) -> Note {
    held(with_auto(edit(note(id, 6040.0)), Some(6020.0)))
}

fn doc_of(notes: Vec<Note>) -> Document {
    build_doc(hash(1), vec![cover(vec![notes])]).with_key(Some(c_major()))
}

fn set_center(note: u64, value: f64) -> Command {
    Command::SetNoteCenters {
        track: T1,
        centers: vec![(NoteId(note), Cents(value))],
    }
}

fn reset_center(note: u64) -> Command {
    Command::ResetNoteCenters {
        track: T1,
        notes: vec![NoteId(note)],
    }
}

fn scale_to_one(kind: NoteScaleKind, note: u64) -> Command {
    Command::SetNoteScale {
        track: T1,
        kind,
        notes: vec![NoteId(note)],
        scale: 1.0,
    }
}

fn unmute(note: u64) -> Command {
    Command::SetNotesMuted {
        track: T1,
        notes: vec![NoteId(note)],
        muted: false,
    }
}

fn clear_curve(note: u64) -> Command {
    Command::ClearNoteCurves {
        track: T1,
        notes: vec![NoteId(note)],
    }
}

fn drifted(mut note: Note) -> Note {
    note.drift_scale.manual = Some(0.5);
    note
}

#[test]
fn h2_setting_a_center_on_a_held_note_drops_the_hold_and_reset_goes_to_auto() {
    let doc = doc_of(vec![held_note(1, muted)]);
    assert_eq!(note_of(&doc, T1, 1).effective_center(), Cents(6040.0));

    let set = applied(&set_center(1, 6100.0), &doc);
    let after = note_of(&set, T1, 1);
    assert!(!after.pitch_correction_held, "手で音高を直した印の外れ");
    assert_eq!(after.center.manual, Some(Cents(6100.0)));
    assert_eq!(after.effective_center(), Cents(6100.0));
    assert_eq!(after.center.auto, Some(Cents(6020.0)), "auto は残る");

    // 「音高を元に戻す」は補正後の高さ (印は外れたまま)
    let reset = applied(&reset_center(1), &set);
    let back = note_of(&reset, T1, 1);
    assert!(!back.pitch_correction_held);
    assert_eq!(back.center.manual, None);
    assert_eq!(back.effective_center(), Cents(6020.0));

    // 同じコマンドの Undo で印と高さが戻る
    let mut fixture = Fixture::new("f080-h2");
    let installed = fixture.install(doc.clone());
    fixture.assert_one_step_and_one_undo(set_center(1, 6100.0), &installed);
    assert!(note_of(&installed, T1, 1).pitch_correction_held);
}

#[test]
fn u1_the_last_release_drops_the_hold_and_the_height_becomes_auto() {
    let cases: Vec<(&str, Note, Command)> = vec![
        ("カーブを消す", held_note(1, curved), clear_curve(1)),
        (
            "揺れを 100%",
            held_note(1, modulated),
            scale_to_one(NoteScaleKind::Modulation, 1),
        ),
        (
            "ふらつきを 100%",
            held_note(1, drifted),
            scale_to_one(NoteScaleKind::Drift, 1),
        ),
        ("無音の解除", held_note(1, muted), unmute(1)),
    ];
    for (label, held_note, command) in cases {
        let doc = doc_of(vec![held_note]);
        assert_eq!(
            note_of(&doc, T1, 1).effective_center(),
            Cents(6040.0),
            "{label}: 解除の前は解析値"
        );
        let new = applied(&command, &doc);
        let after = note_of(&new, T1, 1);
        assert!(!after.pitch_correction_held, "{label}: 印が外れる");
        assert!(!after.is_hand_edited(), "{label}");
        assert_eq!(after.effective_center(), Cents(6020.0), "{label}");

        let mut fixture = Fixture::new("f080-u1");
        let installed = fixture.install(doc);
        fixture.assert_one_step_and_one_undo(command, &installed);
    }
}

#[test]
fn u2_a_release_that_leaves_another_hand_edit_keeps_the_hold() {
    let cases: Vec<(&str, Note, Command)> = vec![
        (
            "無音だけを解除",
            held_note(1, |n| modulated(muted(n))),
            unmute(1),
        ),
        (
            "カーブだけを消す",
            held_note(1, |n| muted(curved(n))),
            clear_curve(1),
        ),
        (
            "揺れだけを 100%",
            held_note(1, |n| drifted(modulated(n))),
            scale_to_one(NoteScaleKind::Modulation, 1),
        ),
    ];
    for (label, held_note, command) in cases {
        let doc = doc_of(vec![held_note]);
        let new = applied(&command, &doc);
        let after = note_of(&new, T1, 1);
        assert!(after.pitch_correction_held, "{label}: 印が残る");
        assert_eq!(after.effective_center(), Cents(6040.0), "{label}");
    }
}

#[test]
fn u3_reset_goes_to_auto_or_base_whatever_else_remains() {
    let keep_others = |note: Note| curved(modulated(drifted(muted(note))));
    let doc = doc_of(vec![
        // 1: auto あり、manual のほかにカーブ・揺れ・ふらつき・無音も持つ
        with_auto(keep_others(manual(note(1, 6040.0), 6100.0)), Some(6020.0)),
        // 2: auto なし
        keep_others(manual(note(2, 6040.0), 6100.0)),
        // 3: auto あり、manual だけ
        with_auto(manual(note(3, 6040.0), 6100.0), Some(6020.0)),
    ]);
    let all = Command::ResetNoteCenters {
        track: T1,
        notes: vec![NoteId(1), NoteId(2), NoteId(3)],
    };
    let new = applied(&all, &doc);
    assert_eq!(note_of(&new, T1, 1).effective_center(), Cents(6020.0));
    assert_eq!(note_of(&new, T1, 2).effective_center(), Cents(6040.0));
    assert_eq!(note_of(&new, T1, 3).effective_center(), Cents(6020.0));
    for id in [1, 2, 3] {
        assert!(!note_of(&new, T1, id).pitch_correction_held, "音符 {id}");
    }
    assert!(note_of(&new, T1, 1).muted, "ほかの手で直した値は残る");
}

#[test]
fn a1_hand_edits_after_a_correction_do_not_set_the_hold() {
    let doc = doc_of(vec![
        with_auto(note(1, 6040.0), Some(6020.0)),
        with_auto(note(2, 6040.0), Some(6020.0)),
        with_auto(note(3, 6040.0), Some(6020.0)),
    ]);
    let edits = [
        (
            1,
            Command::DrawNoteCurve {
                track: T1,
                note: NoteId(1),
                points: vec![
                    (SourceFrame(10_100), Cents(6040.0)),
                    (SourceFrame(10_200), Cents(6060.0)),
                ],
            },
        ),
        (
            2,
            Command::SetNoteScale {
                track: T1,
                kind: NoteScaleKind::Modulation,
                notes: vec![NoteId(2)],
                scale: 0.5,
            },
        ),
        (
            3,
            Command::SetNotesMuted {
                track: T1,
                notes: vec![NoteId(3)],
                muted: true,
            },
        ),
    ];
    for (id, command) in edits {
        let new = applied(&command, &doc);
        let after = note_of(&new, T1, id);
        assert!(!after.pitch_correction_held, "音符 {id}: 印は付かない");
        assert_eq!(after.effective_center(), Cents(6020.0), "音符 {id}");
    }
}

#[test]
fn split_gives_both_notes_the_hold() {
    let doc = doc_of(vec![held_note(1, muted)]);
    let new = applied(
        &Command::SplitNote {
            track: T1,
            note: NoteId(1),
            at: SourceFrame(12_400),
            timings: None,
            quantizes: None,
            settled: Vec::new(),
        },
        &doc,
    );
    for id in [1, 2] {
        let after = note_of(&new, T1, id);
        assert!(after.pitch_correction_held, "音符 {id}");
        assert_eq!(after.effective_center(), Cents(6040.0), "音符 {id}");
    }
}

#[test]
fn split_drops_the_hold_of_a_side_that_is_no_longer_hand_edited() {
    // カーブだけで手で直した音符を、カーブのある側とない側に分ける
    let doc = doc_of(vec![held_note(1, curved)]);
    let new = applied(
        &Command::SplitNote {
            track: T1,
            note: NoteId(1),
            at: SourceFrame(12_400),
            timings: None,
            quantizes: None,
            settled: Vec::new(),
        },
        &doc,
    );
    let front = note_of(&new, T1, 1);
    let back = note_of(&new, T1, 2);
    assert!(front.curve_override.is_some());
    assert!(front.pitch_correction_held, "カーブを持つ側は残る");
    assert!(back.curve_override.is_none());
    assert!(
        !back.pitch_correction_held,
        "手で直した値がなくなった側は外れる"
    );
    assert_eq!(back.effective_center(), Cents(6020.0));
}

#[test]
fn merge_takes_the_hold_of_the_head_note() {
    let head_held = held(with_auto(
        muted(note_at(1, 10_000, 14_800, 6040.0)),
        Some(6020.0),
    ));
    let tail = with_auto(note_at(2, 14_800, 19_600, 6140.0), Some(6120.0));
    let merged = applied(
        &Command::MergeNotes {
            track: T1,
            notes: vec![NoteId(1), NoteId(2)],
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        },
        &doc_of(vec![head_held.clone(), tail.clone()]),
    );
    assert!(
        note_of(&merged, T1, 1).pitch_correction_held,
        "先頭の印を引き継ぐ"
    );

    // 先頭が印を持たなければ、後ろの印は引き継がない
    let tail_held = held(with_auto(
        muted(note_at(2, 14_800, 19_600, 6140.0)),
        Some(6120.0),
    ));
    let head = with_auto(note_at(1, 10_000, 14_800, 6040.0), Some(6020.0));
    let merged = applied(
        &Command::MergeNotes {
            track: T1,
            notes: vec![NoteId(1), NoteId(2)],
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        },
        &doc_of(vec![head, tail_held]),
    );
    assert!(!note_of(&merged, T1, 1).pitch_correction_held);
}

#[test]
fn drawing_next_to_a_held_note_that_loses_its_only_curve_drops_its_hold() {
    // 音符 1 (印、カーブだけ) の終わり近くのカーブが、隣の音符 2 の描き直しの範囲に入り、すべて切られる
    let mut first = held(with_auto(note_at(1, 10_000, 14_800, 6040.0), Some(6020.0)));
    let span = some(
        CurveSpan::new(vec![
            (SourceFrame(14_000), Cents(0.0)),
            (SourceFrame(14_700), Cents(10.0)),
        ]),
        "区間",
    );
    first.curve_override = Some(some(CurveOverride::new(vec![span], first.src), "カーブ"));
    let second = with_auto(note_at(2, 14_800, 19_600, 6040.0), Some(6020.0));
    let doc = doc_of(vec![first, second]);
    let new = applied(
        &Command::DrawNoteCurve {
            track: T1,
            note: NoteId(2),
            points: vec![
                (SourceFrame(14_900), Cents(6040.0)),
                (SourceFrame(15_000), Cents(6060.0)),
            ],
        },
        &doc,
    );
    let after = note_of(&new, T1, 1);
    assert!(after.curve_override.is_none(), "カーブが切られた");
    assert!(!after.pitch_correction_held);
    assert_eq!(after.effective_center(), Cents(6020.0));
}

#[test]
fn reanalysis_drops_the_hold_of_the_notes_that_lose_auto_and_keeps_curved_ones() {
    // 1: 印 + 揺れ (auto が消える)、2: 印 + カーブ (auto が残る)
    let doc = build_doc(
        hash(1),
        vec![cover(vec![
            vec![held_note(1, modulated), held_note(2, curved)],
            vec![with_auto(note(11, 6040.0), Some(6020.0))],
        ])],
    );
    let new = applied(
        &reanalyze(T1, hash(1), vec![analyzed_at(110_000, 114_800)]),
        &doc,
    );
    let first = note_of(&new, T1, 1);
    assert_eq!(first.center.auto, None);
    assert!(!first.pitch_correction_held, "auto が消えれば印も外れる");
    let second = note_of(&new, T1, 2);
    assert_eq!(second.center.auto, Some(Cents(6020.0)));
    assert!(second.pitch_correction_held, "auto が残れば印も残る");
}

#[test]
fn applying_drops_a_stale_hold_on_a_note_that_is_not_hand_edited() {
    // 不変条件が崩れた音符 (印が真で手で直した音符でない) が、補正で印を持ち越さない
    let doc = doc_of(vec![held(note(1, 6040.0))]);
    let new = applied(&apply_all(0.5), &doc);
    let after = note_of(&new, T1, 1);
    assert!(!after.pitch_correction_held);
    assert_eq!(after.effective_center(), Cents(6020.0));
}

// ---- 実装計画 Task 4: 印の変化の Undo・Redo が、保存して開いた後の編集履歴でも同じになる ----

/// `(音符の識別子, 印)` を、トラック 1 の音符の並びの順に返す。
fn marks_of(doc: &Document) -> Vec<(u64, bool)> {
    track_notes(doc, T1)
        .iter()
        .map(|note| (note.id.0, note.pitch_correction_held))
        .collect()
}

/// 音符 1 (印、無音)、音符 2 (印、隣の音符 3 と接する端にだけカーブを持つ)、音符 3 (補正の値だけ)、
/// 音符 4 (印、無音)、音符 5 (補正の値だけ。 音符 4 に接する) の 3 つのフレーズ。 解析結果のファイルは F。
fn marks_history_doc(source: SourceHash) -> Document {
    let held_muted = |id: u64, start: u64, end: u64| {
        held(muted(with_auto(
            note_at(id, start, end, 6040.0),
            Some(6020.0),
        )))
    };
    let first = held_muted(1, 10_000, 14_800);
    let mut second = held(with_auto(note_at(2, 20_000, 24_800, 6040.0), Some(6020.0)));
    let span = some(
        CurveSpan::new(vec![
            (SourceFrame(24_000), Cents(0.0)),
            (SourceFrame(24_700), Cents(10.0)),
        ]),
        "区間",
    );
    second.curve_override = Some(some(CurveOverride::new(vec![span], second.src), "カーブ"));
    let third = with_auto(note_at(3, 24_800, 29_600, 6040.0), Some(6020.0));
    let fourth = held_muted(4, 30_000, 34_800);
    let fifth = with_auto(note_at(5, 34_800, 39_600, 6040.0), Some(6020.0));
    let doc = build_doc(
        source,
        vec![cover(vec![
            vec![first],
            vec![second, third],
            vec![fourth, fifth],
        ])],
    );
    let analysis = some(doc.tracks()[0].analysis.clone(), "解析結果");
    some(
        doc.with_track_analysis(
            T1,
            Some(VocalAnalysis {
                frames: crate::project_tests::f030::hash_of(crate::project_tests::f030::F),
                ..analysis
            }),
        ),
        "トラック",
    )
}

#[test]
fn undo_and_redo_of_the_mark_changes_are_the_same_after_saving_and_opening() {
    use crate::project_tests::Rig;
    use crate::project_tests::f030::{F, frames_of, hash_of};

    let mut writer = Rig::new();
    let (_, id) = writer.add_file("marks.wav", &wav_pcm16(1, 48000, &[0i16; 60_000]));
    assert_eq!(id, T1);
    let source = writer.session.document().tracks()[0].source;
    writer.session.insert_analysis_frames(frames_of(F));
    writer.session.reset_for_test(marks_history_doc(source));

    // 版 0 の後に、分割・カーブを描く (隣の音符のカーブが切られる)・結合・解析し直しを 1 つずつ適用する
    let commands = [
        Command::SplitNote {
            track: T1,
            note: NoteId(1),
            at: SourceFrame(12_400),
            timings: None,
            quantizes: None,
            settled: Vec::new(),
        },
        Command::DrawNoteCurve {
            track: T1,
            note: NoteId(3),
            points: vec![
                (SourceFrame(24_900), Cents(6040.0)),
                (SourceFrame(25_000), Cents(6060.0)),
            ],
        },
        Command::MergeNotes {
            track: T1,
            notes: vec![NoteId(4), NoteId(5)],
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        },
        Command::ApplyAnalysis {
            track: T1,
            source,
            frames: hash_of(F),
            notes: vec![analyzed_at(45_000, 49_800)],
        },
    ];
    let expected_marks: [Vec<(u64, bool)>; 5] = [
        vec![(1, true), (2, true), (3, false), (4, true), (5, false)],
        // 分割: どちらの音符にも印が付く (新しい音符の識別子は 6)
        vec![
            (1, true),
            (6, true),
            (2, true),
            (3, false),
            (4, true),
            (5, false),
        ],
        // カーブを描く: 音符 2 の唯一のカーブが切られ、印が外れる
        vec![
            (1, true),
            (6, true),
            (2, false),
            (3, false),
            (4, true),
            (5, false),
        ],
        // 結合: 先頭の音符の印が残る
        vec![(1, true), (6, true), (2, false), (3, false), (4, true)],
        // 解析し直し: 補正の値が消える音符の印が外れる (解析した音符の識別子は 7)
        vec![
            (1, false),
            (6, false),
            (2, false),
            (3, false),
            (4, false),
            (7, false),
        ],
    ];
    let mut versions = vec![(**writer.session.document()).clone()];
    assert_eq!(marks_of(&versions[0]), expected_marks[0]);
    for (index, command) in commands.into_iter().enumerate() {
        assert!(writer.session.apply(command), "コマンド {index}");
        let document = (**writer.session.document()).clone();
        assert_eq!(
            marks_of(&document),
            expected_marks[index + 1],
            "版 {}",
            index + 1
        );
        versions.push(document);
    }

    let dir = writer.dir("marks.voxproj");
    assert_eq!(
        writer.save(&dir),
        vec![crate::project_tests::saved(&dir)],
        "保存できる"
    );
    let mut reader = Rig::new();
    let events = reader.open(&dir);
    assert!(
        events.contains(&crate::project_tests::opened(&dir)),
        "開ける: {events:?}"
    );
    assert!(!reader.session.opened_without_history());

    // 開いた直後は最後の版。 Undo で 1 つずつ戻り、印がすべての版で書いたときと同じ
    assert_eq!(**reader.session.document(), versions[4]);
    for index in (0..4).rev() {
        assert!(reader.session.undo(), "Undo で版 {index} へ");
        assert_eq!(**reader.session.document(), versions[index], "版 {index}");
        assert_eq!(marks_of(reader.session.document()), expected_marks[index]);
    }
    assert!(!reader.session.undo());
    // Redo で 1 つずつ進む
    for index in 1..5 {
        assert!(reader.session.redo(), "Redo で版 {index} へ");
        assert_eq!(**reader.session.document(), versions[index], "版 {index}");
        assert_eq!(marks_of(reader.session.document()), expected_marks[index]);
    }
    assert!(!reader.session.redo());
}

// ---- f129: トラックごとのキー ----

const T3: TrackId = TrackId(3);
const T4: TrackId = TrackId(4);

fn db_major() -> MusicalKey {
    key_of(1, KeyMode::Major)
}

fn g_major() -> MusicalKey {
    key_of(7, KeyMode::Major)
}

fn own(key: MusicalKey) -> TrackKey {
    TrackKey::Own(KeyChoice::Key(key))
}

const OWN_NO_KEY: TrackKey = TrackKey::Own(KeyChoice::NoKey);

/// `track` のキーを `key` にしたドキュメント。
fn with_track_key(doc: &Document, track: TrackId, key: TrackKey) -> Document {
    applied(&Command::SetTrackKey { track, key }, doc)
}

/// 解析値 6140・6240・6540 の音符 (識別子 1〜3) を持つ歌ってみたボーカル。
fn three_note_cover() -> (TrackRole, Option<Vec<Vec<Note>>>) {
    cover(vec![vec![
        note(1, 6140.0),
        note(2, 6240.0),
        note(3, 6540.0),
    ]])
}

/// 曲のキーが G 長調で、歌ってみたボーカル 4 つ (順に C 長調、Db 長調、キーなし、曲のキーと同じ) を持つドキュメント。
/// どのトラックの音符も `three_note_cover`。
fn four_key_doc(source: SourceHash) -> Document {
    let tracks = (0..4).map(|_| three_note_cover()).collect();
    let doc = build_doc(source, tracks).with_key(Some(g_major()));
    let doc = with_track_key(&doc, T1, own(c_major()));
    let doc = with_track_key(&doc, T2, own(db_major()));
    with_track_key(&doc, T3, OWN_NO_KEY)
}

#[test]
fn apply_to_all_pulls_each_track_to_its_effective_key() {
    let mut fixture = Fixture::new("f129-all");
    let doc = fixture.install(four_key_doc(fixture.source));
    let after = fixture.assert_one_step_and_one_undo(apply_all(1.0), &doc);
    let expected: [(TrackId, [f64; 3]); 4] = [
        (T1, [6200.0, 6200.0, 6500.0]),
        (T2, [6100.0, 6300.0, 6500.0]),
        (T3, [6100.0, 6200.0, 6500.0]),
        (T4, [6200.0, 6200.0, 6600.0]),
    ];
    for (track, autos) in expected {
        for (id, auto) in (1..).zip(autos) {
            assert_eq!(
                auto_of(&after, track, id),
                Some(auto),
                "トラック {track:?} の音符 {id}"
            );
        }
    }
    let keys = [
        (T1, Some(c_major())),
        (T2, Some(db_major())),
        (T3, None),
        (T4, Some(g_major())),
    ];
    assert_eq!(after.auto_pitch(), record(&keys, false).as_ref());
}

#[test]
fn a_track_without_key_is_corrected_like_a_document_without_key() {
    let plain = build_doc(hash(1), vec![three_note_cover()]);
    let no_key_document = applied(&apply_all(1.0), &plain);
    let keyed = with_track_key(&plain.with_key(Some(g_major())), T1, OWN_NO_KEY);
    let no_key_track = applied(&apply_all(1.0), &keyed);
    assert_eq!(
        track_notes(&no_key_track, T1),
        track_notes(&no_key_document, T1)
    );
}

#[test]
fn notes_variant_pulls_the_selected_note_to_the_track_key() {
    let doc = four_key_doc(hash(1));
    let new = applied(&apply_notes(T2, &[2], 1.0), &doc);
    assert_eq!(auto_of(&new, T2, 2), Some(6300.0));
    // 選んでいない音符とほかのトラックは変わらない
    for track in [T1, T2, T3, T4] {
        for id in 1..=3 {
            if (track, id) == (T2, 2) {
                continue;
            }
            assert_eq!(
                note_of(&new, track, id),
                note_of(&doc, track, id),
                "トラック {track:?} の音符 {id}"
            );
        }
    }
}

#[test]
fn notes_variant_records_the_effective_key_only_for_a_track_without_record() {
    // Db 長調のトラックに記録がなければ、Db 長調の記録を足す
    let doc = four_key_doc(hash(1)).with_auto_pitch(record(&[(T1, Some(c_major()))], false));
    let new = applied(&apply_notes(T2, &[1], 1.0), &doc);
    let keys = [(T1, Some(c_major())), (T2, Some(db_major()))];
    assert_eq!(new.auto_pitch(), record(&keys, false).as_ref());

    // 記録があり、音の高さの補正の値を持つ音符があれば、キーが違っても値を変えない
    let keys = [(T1, None), (T2, Some(c_major()))];
    let doc = applied(&apply_notes(T2, &[3], 1.0), &four_key_doc(hash(1)))
        .with_auto_pitch(record(&keys, false));
    let new = applied(&apply_notes(T2, &[1], 1.0), &doc);
    assert_eq!(auto_of(&new, T2, 1), Some(6100.0));
    assert_eq!(new.auto_pitch(), record(&keys, false).as_ref());
}

#[test]
fn reanalysis_records_the_effective_key_of_the_track() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![with_auto(note(1, 6040.0), Some(6020.0))]])],
    )
    .with_key(Some(g_major()));
    let doc = with_track_key(&doc, T1, own(db_major()));
    let new = applied(&reanalyze(T1, hash(1), vec![analyzed_at(0, 4800)]), &doc);
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(db_major()))], true).as_ref()
    );
}

#[test]
fn a_track_following_the_song_uses_the_first_detected_key() {
    let doc = build_doc(hash(1), vec![cover(vec![vec![note(1, 6140.0)]])]).with_song_key(SongKey {
        detected: Some([c_major(), db_major(), g_major()]),
        manual: None,
    });
    let new = applied(&apply_all(1.0), &doc);
    assert_eq!(auto_of(&new, T1, 1), Some(6200.0));
    assert_eq!(
        new.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );
}

// ---- f168: 目標の高さ (歌全体のずれ・キーにない音・隣の音符) ----

/// 200 ms (48000 Hz で 9600 フレーム) の音符を 40 個。 識別子 `id` (1〜40) の音符は `id * 10_000` から始まり、解析値は
/// どれも `base`。 歌全体のずれを使う下限 (40 個) を満たし、4 等分の推定もそろう。
fn forty_long_notes(base: f64) -> Vec<Note> {
    (1..=40)
        .map(|id| note_at(id, id * 10_000, id * 10_000 + 9_600, base))
        .collect()
}

/// 全体が +30 セントずれた歌。 1〜40 は 200 ms の音符 (解析値 6030)、41 は 120 ms の音符 (解析値 6310)、42 は 41 に
/// 0 フレームの間で続く 100 ms の音符 (解析値 6050)。
fn offset_song() -> Vec<Vec<Note>> {
    vec![
        forty_long_notes(6030.0),
        vec![
            note_at(41, 410_000, 415_760, 6310.0),
            note_at(42, 415_760, 420_560, 6050.0),
        ],
    ]
}

/// 補正で大きく動く音符を持つ歌。 1〜40 は 200 ms の音符 (解析値 6142。 C 長調では、歌全体のずれは -58)、41 は 120 ms
/// の音符 (解析値 6043)、42 は 41 に 0 フレームの間で続く 100 ms の音符 (解析値 6050)、43 は離れた 120 ms の音符
/// (解析値 6290)。
fn large_move_song() -> Vec<Vec<Note>> {
    vec![
        forty_long_notes(6142.0),
        vec![
            note_at(41, 410_000, 415_760, 6043.0),
            note_at(42, 415_760, 420_560, 6050.0),
        ],
        vec![note_at(43, 440_000, 445_760, 6290.0)],
    ]
}

/// トラックの全音符の補正の値のビット列を、音符の順に並べたもの。
fn auto_bits(doc: &Document, track: TrackId) -> Vec<Option<u64>> {
    track_notes(doc, track)
        .iter()
        .map(|note| note.center.auto.map(|cents| cents.0.to_bits()))
        .collect()
}

#[track_caller]
fn assert_autos(doc: &Document, track: TrackId, expected: &[(u64, f64)]) {
    for &(id, auto) in expected {
        assert_eq!(
            auto_of(doc, track, id),
            Some(auto),
            "トラック {track:?} の音符 {id}"
        );
    }
}

#[test]
fn p6_following_crosses_phrase_boundaries() {
    // 音符 1〜3 は別のフレーズ。 100 ms の音符 1 と 3 は、50 ms ちょうどの間で隣り合う 200 ms の音符 2 に従う
    let doc = build_doc(
        hash(1),
        vec![cover(vec![
            vec![note_at(1, 0, 4_800, 6010.0)],
            vec![note_at(2, 7_200, 16_800, 6140.0)],
            vec![note_at(3, 19_200, 24_000, 5900.0)],
        ])],
    )
    .with_key(Some(c_major()));
    let new = applied(&apply_all(1.0), &doc);
    // 音符 2 は 6200 へ +60 動き、1 と 3 も +60 動く
    assert_autos(&new, T1, &[(1, 6070.0), (2, 6200.0), (3, 5960.0)]);
}

#[test]
fn p7_following_a_neighbor_ignores_its_state() {
    // 音符 1 (200 ms、解析値 6140、目標 6200) に、100 ms の音符 2 (解析値 6010) が 0 フレームの間で続く。 音符 2 は
    // +60 の半分だけ動く
    let neighbor = || note_at(1, 0, 9_600, 6140.0);
    let neighbors = [
        ("選ばれていない", neighbor()),
        ("手で直した", manual(neighbor(), 6300.0)),
        ("無音", muted(neighbor())),
        ("別の補正率で補正済み", with_auto(neighbor(), Some(6155.0))),
    ];
    for (state, neighbor) in neighbors {
        let notes = vec![neighbor, note_at(2, 9_600, 14_400, 6010.0)];
        let doc = build_doc(hash(1), vec![cover(vec![notes])]).with_key(Some(c_major()));
        let new = applied(&apply_notes(T1, &[2], 0.5), &doc);
        assert_eq!(auto_of(&new, T1, 2), Some(6040.0), "{state}");
        assert_eq!(
            note_of(&new, T1, 1),
            note_of(&doc, T1, 1),
            "{state}: 相手の音符は変わらない"
        );
    }
}

#[test]
fn p8_whole_and_selected_corrections_write_the_same_bits() {
    let doc = build_doc(hash(1), vec![cover(offset_song())]).with_key(Some(c_major()));
    let whole = applied(&apply_all(0.5), &doc);
    assert_autos(&whole, T1, &[(1, 6015.0), (41, 6255.0), (42, 5995.0)]);

    // 1 つだけ選ぶ (ずれの推定に入る音符、相手の側、従う側)
    for id in [1, 41, 42] {
        let one = applied(&apply_notes(T1, &[id], 0.5), &doc);
        assert_eq!(
            auto_of(&one, T1, id).map(f64::to_bits),
            auto_of(&whole, T1, id).map(f64::to_bits),
            "音符 {id} だけを選ぶ"
        );
    }
    let every_id: Vec<u64> = (1..=42).collect();
    let every = applied(&apply_notes(T1, &every_id, 0.5), &doc);
    assert_eq!(auto_bits(&every, T1), auto_bits(&whole, T1), "すべて選ぶ");

    // 2 回目: 同じ補正率では変わらず、ほかの補正率を挟んでかけ直しても同じ値になる
    rejected(&apply_all(0.5), &whole);
    let full = applied(&apply_all(1.0), &whole);
    let again = applied(&apply_all(0.5), &full);
    assert_eq!(auto_bits(&again, T1), auto_bits(&whole, T1), "かけ直し");
}

#[test]
fn p8_tracks_use_their_own_key_and_offset() {
    // トラック 1 は +30 セントで C 長調、トラック 2 は -30 セントで D 長調。 120 ms の音符 41・42 の解析値は同じ
    let track = |long_base: f64| {
        let mut notes = forty_long_notes(long_base);
        notes.push(note_at(41, 410_000, 415_760, 6300.0));
        notes.push(note_at(42, 430_000, 435_760, 6500.0));
        cover(vec![notes])
    };
    let doc = build_doc(hash(1), vec![track(6030.0), track(6170.0)]).with_key(Some(g_major()));
    let doc = with_track_key(&doc, T1, own(c_major()));
    let doc = with_track_key(&doc, T2, own(key_of(2, KeyMode::Major)));
    let new = applied(&apply_all(1.0), &doc);
    assert_autos(&new, T1, &[(1, 6000.0), (41, 6200.0), (42, 6500.0)]);
    assert_autos(&new, T2, &[(1, 6200.0), (41, 6400.0), (42, 6600.0)]);
}

#[test]
fn p6_note_lengths_use_the_sample_rate_of_each_source() {
    // 4800 フレームは、48000 Hz では 100 ms ちょうど (隣に従う)、44100 Hz では約 108.8 ms (単独で決まる)。 2 つの
    // トラックの音符はフレーム数も解析値も同じで、音源のサンプルレートだけが違う
    let notes = || {
        vec![vec![
            note_at(1, 0, 9_600, 6140.0),
            note_at(2, 9_600, 14_400, 6010.0),
        ]]
    };
    let doc = build_doc(hash(1), vec![cover(notes())])
        .with_track_added(TrackRole::CoverVocal, hash(2), "t2".to_string())
        .with_key(Some(c_major()));
    let doc = some(
        doc.with_track_analysis(T2, Some(analysis_of(notes()))),
        "解析結果の設定",
    );
    let reg = registry_with("pc-rates", &[(1, 48000, 48000), (2, 44100, 44100)]);
    let run = |command: Command| some(command.apply_to(&doc, &reg.registry), "変わる");

    let whole = run(apply_all(1.0));
    assert_autos(&whole, T1, &[(1, 6200.0), (2, 6070.0)]);
    assert_autos(&whole, T2, &[(1, 6200.0), (2, 6000.0)]);

    assert_autos(&run(apply_notes(T1, &[2], 1.0)), T1, &[(2, 6070.0)]);
    assert_autos(&run(apply_notes(T2, &[2], 1.0)), T2, &[(2, 6000.0)]);
}

/// 48000 Hz の音源を持つ `Rig` に、`notes` を持つ C 長調のドキュメントを入れたもの。 保存できるように、解析のフレームの
/// 値も入れる。
fn saving_rig(phrases: Vec<Vec<Note>>) -> crate::project_tests::Rig {
    use crate::project_tests::f030::{F, frames_of, hash_of};

    let mut rig = crate::project_tests::Rig::new();
    let (_, id) = rig.add_file("song.wav", &wav_pcm16(1, 48000, &[0i16; 450_000]));
    assert_eq!(id, T1);
    let source = rig.session.document().tracks()[0].source;
    rig.session.insert_analysis_frames(frames_of(F));
    let doc = build_doc(source, vec![cover(phrases)]).with_key(Some(c_major()));
    let analysis = VocalAnalysis {
        frames: hash_of(F),
        ..some(doc.tracks()[0].analysis.clone(), "解析結果")
    };
    rig.session.reset_for_test(some(
        doc.with_track_analysis(T1, Some(analysis)),
        "トラック",
    ));
    rig
}

/// `rig` のドキュメントを保存し、新しいセッションで開いたもの。
fn saved_and_opened(rig: &mut crate::project_tests::Rig) -> crate::project_tests::Rig {
    let dir = rig.dir("song.voxproj");
    assert_eq!(
        rig.save(&dir),
        vec![crate::project_tests::saved(&dir)],
        "保存できる"
    );
    let mut reader = crate::project_tests::Rig::new();
    let events = reader.open(&dir);
    assert!(
        events.contains(&crate::project_tests::opened(&dir)),
        "開ける: {events:?}"
    );
    reader
}

#[test]
fn p10_large_moves_are_saved_and_opened() {
    let mut writer = saving_rig(large_move_song());
    assert!(writer.session.apply(apply_all(1.0)));
    let corrected = (**writer.session.document()).clone();
    // 音符 41 は 157 セント、42 は同じだけ、43 は 110 セント動く
    assert_autos(
        &corrected,
        T1,
        &[(1, 6200.0), (41, 6200.0), (42, 6207.0), (43, 6400.0)],
    );

    let reader = saved_and_opened(&mut writer);
    assert_eq!(
        auto_bits(reader.session.document(), T1),
        auto_bits(&corrected, T1)
    );
    assert_eq!(**reader.session.document(), corrected);
}

#[test]
fn p12_changing_the_key_keeps_the_values() {
    let doc = build_doc(hash(1), vec![cover(large_move_song())]).with_key(Some(c_major()));
    let corrected = applied(&apply_all(1.0), &doc);
    let changed = applied(
        &Command::SetKey {
            key: Some(db_major()),
        },
        &corrected,
    );
    assert_eq!(auto_bits(&changed, T1), auto_bits(&corrected, T1));
    assert_eq!(changed.auto_pitch(), corrected.auto_pitch());

    // 前提: Db 長調では歌全体のずれの向きが変わり、かけ直すと値が変わる
    let again = applied(&apply_all(1.0), &changed);
    assert_autos(&again, T1, &[(1, 6100.0)]);
}

#[test]
fn p14_reapplying_replaces_old_values_and_undo_restores_them() {
    // 前の規則 (音符ごとに、解析値に最も近いキーの音) の値と、補正の記録を持つ文書。 G 長調で補正した後にキーを C 長調に
    // 変えてある (どの値も G 長調の音でもある)。 音符 43 は手でも直してある
    let mut phrases = large_move_song();
    for note in phrases.iter_mut().flatten() {
        let old = match note.id.0 {
            41 | 42 => 6000.0,
            _ => 6200.0,
        };
        note.center.auto = Some(Cents(old));
        if note.id.0 == 43 {
            note.center.manual = Some(Cents(6250.0));
        }
    }
    let mut writer = saving_rig(phrases);
    let old_record = record(&[(T1, Some(g_major()))], false);
    let old_doc = writer
        .session
        .document()
        .with_auto_pitch(old_record.clone());
    writer.session.reset_for_test(old_doc.clone());

    let mut reader = saved_and_opened(&mut writer);
    assert_eq!(**reader.session.document(), old_doc, "開いても値が同じ");
    assert_eq!(reader.session.document().auto_pitch(), old_record.as_ref());

    assert!(reader.session.apply(apply_all(1.0)));
    assert_autos(
        reader.session.document(),
        T1,
        &[(1, 6200.0), (41, 6200.0), (42, 6207.0), (43, 6400.0)],
    );
    assert_eq!(
        note_of(reader.session.document(), T1, 43).center.manual,
        Some(Cents(6250.0))
    );
    assert_eq!(
        reader.session.document().auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );

    assert!(reader.session.undo());
    assert_eq!(**reader.session.document(), old_doc, "Undo で前の値");
    assert_eq!(reader.session.document().auto_pitch(), old_record.as_ref());
}

#[test]
fn a_track_without_a_registered_source_is_left_unchanged() {
    // 音源の登録簿にあるのは `hash(1)` だけ。 トラック 2 の音源は登録簿になく、長さを測れない
    let doc = build_doc(hash(1), vec![cover(vec![vec![note(1, 6040.0)]])]).with_track_added(
        TrackRole::CoverVocal,
        hash(9),
        "t2".to_string(),
    );
    let doc = some(
        doc.with_track_analysis(T2, Some(analysis_of(vec![vec![note(1, 6040.0)]]))),
        "解析結果の設定",
    );
    let new = applied(&apply_all(1.0), &doc);
    assert_eq!(auto_of(&new, T1, 1), Some(6000.0));
    assert!(Arc::ptr_eq(&doc.tracks()[1], &new.tracks()[1]));
    // 音符を変えないトラックも、補正の記録には入る
    let keys = [(T1, None), (T2, None)];
    assert_eq!(new.auto_pitch(), record(&keys, false).as_ref());
    rejected(&apply_notes(T2, &[1], 1.0), &doc);
}

// ---- f211: 音の高さを補正しない (`PitchStrength::Off`) ----

fn apply_off() -> Command {
    Command::ApplyPitchCorrection {
        pitch: PitchStrength::Off,
        timings: Vec::new(),
    }
}

fn a_minor() -> MusicalKey {
    key_of(9, KeyMode::Minor)
}

fn quantized(mut note: Note) -> Note {
    note.timing.quantize = Some(OutputSpan {
        start: TrackFrame(10_100),
        len: FrameCount(4800),
    });
    note
}

#[test]
fn off_keeps_manual_center_and_never_adds_one() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![vec![
            manual(note(1, 6040.0), 6050.0),
            note(2, 6040.0),
        ]])],
    )
    .with_key(Some(c_major()));
    let corrected = applied(&apply_all(0.5), &doc);
    // 補正の後にカーブを描く。 `center.manual` はなく、前の補正の後に手を入れた音符になる
    let draw = Command::DrawNoteCurve {
        track: T1,
        note: NoteId(2),
        points: vec![
            (SourceFrame(20_100), Cents(6100.0)),
            (SourceFrame(20_200), Cents(6110.0)),
        ],
    };
    let drawn = applied(&draw, &corrected);
    assert_eq!(note_of(&drawn, T1, 2).center.manual, None);
    assert_eq!(note_of(&drawn, T1, 2).effective_center(), Cents(6020.0));

    let off = applied(&apply_off(), &drawn);
    let first = note_of(&off, T1, 1);
    assert_eq!(first.center.manual, Some(Cents(6050.0)));
    assert_eq!(first.center.auto, None);
    assert_eq!(first.effective_center(), Cents(6050.0));
    let second = note_of(&off, T1, 2);
    assert_eq!(second.center.manual, None, "固定しない");
    assert_eq!(second.center.auto, None);
    assert!(!second.pitch_correction_held);
    assert_eq!(second.effective_center(), Cents(6040.0));
    assert_eq!(second.curve_override, note_of(&drawn, T1, 2).curve_override);
}

#[test]
fn off_differs_from_zero_amount() {
    let doc = one_track_doc(None);
    let zero = applied(&apply_all(0.0), &doc);
    assert_eq!(auto_of(&zero, T1, 1), Some(6040.0));
    assert_eq!(zero.auto_pitch(), record(&[(T1, None)], false).as_ref());

    let off = applied(&apply_off(), &zero);
    assert_eq!(auto_of(&off, T1, 1), None);
    // 値も記録もないドキュメントは、`Off` では変わらない
    rejected(&apply_off(), &doc);
}

#[test]
fn off_twice_does_not_add_history() {
    let mut fixture = Fixture::new("off-twice");
    let notes = vec![quantized(with_auto(note(1, 6040.0), Some(6020.0)))];
    fixture.install(
        build_doc(fixture.source, vec![cover(vec![notes])])
            .with_key(Some(c_major()))
            .with_auto_pitch(record(&[(T1, Some(c_major()))], false)),
    );
    let session = &mut fixture.session;
    assert!(session.apply(apply_off()));
    assert_eq!(session.history_len(), 1);
    assert_eq!(auto_of(session.document(), T1, 1), None);
    assert!(!session.apply(apply_off()));
    assert_eq!(session.history_len(), 1);
}

#[test]
fn off_after_a_key_change_only_updates_the_key_of_the_record() {
    let mut fixture = Fixture::new("off-key");
    let notes = vec![quantized(note(1, 6040.0))];
    fixture.install(
        build_doc(fixture.source, vec![cover(vec![notes])])
            .with_key(Some(c_major()))
            .with_auto_pitch(record(&[(T1, Some(c_major()))], false)),
    );
    let session = &mut fixture.session;
    // 値が残っていて、キーも記録も同じなら変わらない
    assert!(!session.apply(apply_off()));
    assert!(session.apply(Command::SetKey {
        key: Some(a_minor())
    }));
    let keyed = (**session.document()).clone();
    assert!(session.apply(apply_off()));
    assert_eq!(session.history_len(), 2);
    assert_eq!(
        session.document().auto_pitch(),
        record(&[(T1, Some(a_minor()))], false).as_ref()
    );
    assert_eq!(track_notes(session.document(), T1), track_notes(&keyed, T1));
}

/// 音源が登録簿にあるトラック 1 と、ないトラック 2。 どちらも、手で直した音高を持つ印の付いた音符と、手の値の
/// ない音符を持ち、どちらの音符も補正の値を持つ。
fn mixed_source_doc(registered: SourceHash) -> Document {
    let notes = || {
        vec![
            held(with_auto(modulated(note(1, 6040.0)), Some(6020.0))),
            with_auto(manual(note(2, 6040.0), 6050.0), Some(6020.0)),
        ]
    };
    let doc = build_doc(registered, vec![cover(vec![notes()])]).with_track_added(
        TrackRole::CoverVocal,
        hash(9),
        "t2".to_string(),
    );
    some(
        doc.with_track_analysis(T2, Some(analysis_of(vec![notes()]))),
        "解析結果の設定",
    )
    .with_key(Some(c_major()))
}

#[test]
fn off_clears_a_track_without_its_source() {
    let doc = mixed_source_doc(hash(1)).with_auto_pitch(record(&[(T1, None), (T2, None)], false));
    let off = applied(&apply_off(), &doc);
    for track in [T1, T2] {
        for id in [1, 2] {
            let note = note_of(&off, track, id);
            assert_eq!(note.center.auto, None, "{track:?} {id}");
            assert!(!note.pitch_correction_held, "{track:?} {id}");
        }
        assert_eq!(note_of(&off, track, 1).modulation_scale.manual, Some(0.5));
        assert_eq!(note_of(&off, track, 2).center.manual, Some(Cents(6050.0)));
    }
    assert_eq!(off.auto_pitch(), None);
}

/// f220 の T1: 音源が登録簿にないトラックでも、`Off` は渡されたタイミングの値を書き、記録のキーを今のキーにする。
#[test]
fn t1_off_writes_the_timing_and_the_key_of_a_track_without_its_source() {
    let value = Some(OutputSpan {
        start: TrackFrame(10_200),
        len: FrameCount(4800),
    });
    let timing = || TimingCorrection {
        quantizes: vec![(NoteId(1), value)],
        record: TimingRecordChange::Keep,
    };
    // 記録の前のキー (イ短調) は、曲の今のキー (ハ長調) と違う
    let doc = mixed_source_doc(hash(1)).with_auto_pitch(record(
        &[(T1, Some(a_minor())), (T2, Some(a_minor()))],
        false,
    ));
    let command = Command::ApplyPitchCorrection {
        pitch: PitchStrength::Off,
        timings: vec![(T1, timing()), (T2, timing())],
    };
    let off = applied(&command, &doc);
    for track in [T1, T2] {
        assert_eq!(note_of(&off, track, 1).timing.quantize, value, "{track:?}");
    }
    assert_eq!(
        off.auto_pitch(),
        record(&[(T1, Some(c_major())), (T2, Some(c_major()))], false).as_ref()
    );
}

/// f220 の T2: `Off` は、長さ 0 の値と、同じ音符が 2 回ある値を拒んで、何も変えない。
#[test]
fn t2_off_refuses_bad_timing_values() {
    let span = |len| {
        Some(OutputSpan {
            start: TrackFrame(10_200),
            len: FrameCount(len),
        })
    };
    // 値を持つ音符にする (拒まなければ、`Off` が高さの値を消して曲が変わる)
    let notes = vec![
        with_auto(note(1, 6040.0), Some(6020.0)),
        with_auto(note(2, 6040.0), Some(6020.0)),
    ];
    let doc = build_doc(hash(1), vec![cover(vec![notes])]).with_key(Some(c_major()));
    let off = |quantizes| Command::ApplyPitchCorrection {
        pitch: PitchStrength::Off,
        timings: vec![(
            T1,
            TimingCorrection {
                quantizes,
                record: TimingRecordChange::Keep,
            },
        )],
    };

    rejected(&off(vec![(NoteId(1), span(0))]), &doc);
    rejected(
        &off(vec![(NoteId(1), span(4800)), (NoteId(1), span(4800))]),
        &doc,
    );
    // 正しい値が混ざっていても、正しい分も書かない
    rejected(
        &off(vec![(NoteId(1), span(4800)), (NoteId(2), span(0))]),
        &doc,
    );

    // 対照: 長さ 1 の値と、同じ音符が 1 回だけの値は受ける
    for len in [1, 4800] {
        let new = applied(&off(vec![(NoteId(1), span(len))]), &doc);
        assert_eq!(note_of(&new, T1, 1).timing.quantize, span(len), "{len}");
    }
}

#[test]
fn overwrite_off_leaves_a_track_without_its_source() {
    let timing = TimingRecord::new(
        some(
            TempoSections::new(vec![TempoSection {
                start: None,
                bpm: 120.0,
                bar_start: Seconds(0.0),
                on_detected_beats: false,
            }]),
            "区切り",
        ),
        BeatResolution::Eighth,
    );
    let kept = TrackCorrection {
        key: None,
        timing: Some(timing.clone()),
    };
    let recorded = |entries: &[(TrackId, TrackCorrection)]| {
        Some(AutoPitchRecord {
            tracks: entries.iter().cloned().collect(),
            reanalyzed: false,
        })
    };
    let overwrite_off = |timings| Command::OverwriteManualEdits {
        pitch: PitchStrength::Off,
        timings,
    };
    // 音源のないトラックに渡した値も書かない
    let passed = || TimingCorrection {
        quantizes: vec![(
            NoteId(1),
            Some(OutputSpan {
                start: TrackFrame(10_200),
                len: FrameCount(4800),
            }),
        )],
        record: TimingRecordChange::Set(None),
    };

    let doc = mixed_source_doc(hash(1))
        .with_auto_pitch(recorded(&[(T1, kept.clone()), (T2, kept.clone())]));
    let off = applied(&overwrite_off(vec![(T2, passed())]), &doc);
    assert_eq!(auto_of(&off, T1, 1), None);
    assert_eq!(note_of(&off, T1, 1).modulation_scale.manual, None);
    assert_eq!(note_of(&off, T1, 2).center.manual, None);
    assert!(Arc::ptr_eq(&doc.tracks()[1], &off.tracks()[1]));
    // 音源のないトラックの項目はそのまま。 補正できるトラックは今のキーになる
    let renewed = TrackCorrection {
        key: Some(c_major()),
        timing: Some(timing),
    };
    assert_eq!(
        off.auto_pitch(),
        recorded(&[(T1, renewed), (T2, kept)]).as_ref()
    );

    // 音源のないトラックに項目がなければ、足さない。 値が残るので記録はある
    let doc = mixed_source_doc(hash(1));
    let off = applied(&overwrite_off(Vec::new()), &doc);
    assert_eq!(
        off.auto_pitch(),
        record(&[(T1, Some(c_major()))], false).as_ref()
    );

    // 対象がすべて登録簿になければ、何も変えない (値も記録もなくても、記録を消さない)
    let nowhere = mixed_source_doc(hash(8)).with_auto_pitch(record(&[(T1, None)], true));
    rejected(&overwrite_off(vec![(T1, passed())]), &nowhere);
    let no_values = build_doc(hash(8), vec![cover(vec![vec![note(1, 6040.0)]])])
        .with_auto_pitch(record(&[(T1, None)], true));
    rejected(&overwrite_off(Vec::new()), &no_values);
    let mut fixture = Fixture::new("off-no-source");
    fixture.install(mixed_source_doc(hash(8)));
    assert!(!fixture.session.apply(overwrite_off(Vec::new())));
    assert_eq!(fixture.session.history_len(), 0);
}

#[test]
fn selected_correction_renews_the_key_without_pitch_values() {
    // トラック 2 の補正の値は、トラック 1 の判定に数えない
    let doc = build_doc(
        hash(1),
        vec![
            cover(vec![vec![note(1, 6040.0), note(2, 6040.0)]]),
            cover(vec![vec![with_auto(note(1, 6040.0), Some(6020.0))]]),
        ],
    )
    .with_key(Some(a_minor()))
    .with_auto_pitch(record(
        &[(T1, Some(c_major())), (T2, Some(c_major()))],
        false,
    ));
    let renewed = record(&[(T1, Some(a_minor())), (T2, Some(c_major()))], false);
    let new = applied(&apply_notes(T1, &[1], 0.5), &doc);
    assert_eq!(new.auto_pitch(), renewed.as_ref());

    let overwrite = Command::OverwriteManualEditsOfNotes {
        track: T1,
        notes: ids(&[1]),
        amount: 0.5,
        timing: keep_timing(),
    };
    assert_eq!(applied(&overwrite, &doc).auto_pitch(), renewed.as_ref());
}

#[test]
fn selected_correction_keeps_the_key_with_a_pitch_value() {
    let kept = record(&[(T1, Some(c_major()))], false);
    let doc_of_notes = |notes: Vec<Note>| {
        build_doc(hash(1), vec![cover(vec![notes])])
            .with_key(Some(a_minor()))
            .with_auto_pitch(kept.clone())
    };
    // 値を持つのは、選んでいない音符の 1 つだけ
    let doc = doc_of_notes(vec![
        note(1, 6040.0),
        with_auto(note(2, 6040.0), Some(6020.0)),
    ]);
    let new = applied(&apply_notes(T1, &[1], 0.5), &doc);
    assert_eq!(new.auto_pitch(), kept.as_ref());

    // 上書き: 値を持つのは選んだ音符だけで、書く前に消える
    let doc = doc_of_notes(vec![
        with_auto(manual(note(1, 6040.0), 6050.0), Some(6020.0)),
        note(2, 6040.0),
    ]);
    let overwrite = Command::OverwriteManualEditsOfNotes {
        track: T1,
        notes: ids(&[1]),
        amount: 0.5,
        timing: keep_timing(),
    };
    let new = applied(&overwrite, &doc);
    assert_eq!(new.auto_pitch(), kept.as_ref());
    assert_eq!(note_of(&new, T1, 1).center.manual, None);
}

fn keep_timing() -> TimingCorrection {
    TimingCorrection {
        quantizes: Vec::new(),
        record: TimingRecordChange::Keep,
    }
}

#[test]
fn has_pitch_correction_needs_a_note_with_a_pitch_value() {
    let has = |doc: &Document| has_pitch_correction(&doc.tracks()[0]);
    let no_analysis = build_doc(hash(1), vec![(TrackRole::CoverVocal, None)]);
    assert!(!has(&no_analysis));
    let other_values = vec![quantized(manual(note(1, 6040.0), 6050.0)), note(2, 6040.0)];
    assert!(!has(&build_doc(hash(1), vec![cover(vec![other_values])])));
    // 値を持つ音符が 1 つあれば真 (2 つ目のフレーズでも、印が付いていても)
    let phrases = vec![
        vec![note(1, 6040.0)],
        vec![held(with_auto(modulated(note(2, 6040.0)), Some(6020.0)))],
    ];
    assert!(has(&build_doc(hash(1), vec![cover(phrases)])));
}
