//! `History::push` が同じ中身のフレーズの `Arc` を共有するテスト (feature doc f095 の S1〜S3、S7、S8 と、
//! 置き換えの有無でドキュメントを作り直すか)。 期待値は literal で、中身が同じか 1 つだけ違うかの両側を確かめる。

use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use vox_model::{
    AnalysisHash, Cents, Document, FrameCount, FrameOffset, Layered, Note, NoteId, OutputSpan,
    Phrase, SourceFrame, SourceHash, SourceRange, TimingLayers, Track, TrackFrame, TrackId,
    TrackKey, TrackRole, VocalAnalysis,
};

use super::History;

fn layered(base: f64) -> Layered<f64> {
    Layered {
        base,
        auto: None,
        manual: None,
    }
}

/// 元音源の `start` から 100 フレームの音符。 中心音高は `center`。
fn note(id: u64, start: u64, center: f64) -> Note {
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(start + 100),
        },
        center: layered_cents(center),
        modulation_scale: layered(1.0),
        drift_scale: layered(1.0),
        gain_db: layered(0.0),
        confidence: 0.5,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(100),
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

fn layered_cents(value: f64) -> Layered<Cents> {
    Layered {
        base: Cents(value),
        auto: None,
        manual: None,
    }
}

/// 音符 1 つのフレーズ。 同じ引数で作ると中身が同じで、`Arc` は別。
fn phrase(id: u64, center: f64) -> Arc<Phrase> {
    Arc::new(Phrase::new(vec![note(id, id * 1000, center)]).expect("音符は 1 つで順序の問題がない"))
}

fn track_with(id: u64, phrases: Option<Vec<Arc<Phrase>>>) -> Arc<Track> {
    Arc::new(Track {
        id: TrackId(id),
        role: TrackRole::CoverVocal,
        source: SourceHash([1; 32]),
        name: format!("t{id}"),
        volume_db: 0.0,
        pan: 0.0,
        fade_in: FrameCount(0),
        fade_out: FrameCount(0),
        mute: false,
        solo: false,
        visible: true,
        offset: FrameOffset(0),
        offset_by_hand: false,
        key: TrackKey::default(),
        analysis: phrases.map(|phrases| VocalAnalysis {
            frames: AnalysisHash([0xab; 32]),
            phrases,
            next_note_id: NoteId(100),
        }),
    })
}

fn document(tracks: Vec<Arc<Track>>) -> Arc<Document> {
    Arc::new(Document::from_parts(tracks, TrackId(10)))
}

/// トラック 1 つ (識別子 1) の版。
fn one_track_version(phrases: Vec<Arc<Phrase>>) -> Arc<Document> {
    document(vec![track_with(1, Some(phrases))])
}

/// 版 `doc` の、`track_index` 番目のトラックの `phrase_index` 番目のフレーズ。
fn phrase_at(doc: &Document, track_index: usize, phrase_index: usize) -> Arc<Phrase> {
    let track = &doc.tracks()[track_index];
    let analysis = track.analysis.as_ref().expect("解析結果がある");
    Arc::clone(&analysis.phrases[phrase_index])
}

fn index_entry_count(history: &History) -> usize {
    history.index.values().map(Vec::len).sum()
}

#[test]
fn a_new_phrase_equal_to_an_earlier_one_shares_its_arc() {
    // S1: 版 A (p, q) -> 版 B (p を 1 つだけ値の違う p' に) -> 版 C (p と同じ値の新しい p'')
    let p = phrase(1, 6000.0);
    let q = phrase(2, 6200.0);
    let mut history = History::new(one_track_version(vec![Arc::clone(&p), Arc::clone(&q)]));

    let p_changed = phrase(1, 6001.0);
    history.push(one_track_version(vec![
        Arc::clone(&p_changed),
        Arc::clone(&q),
    ]));
    // 境界: 値が 1 つだけ違うフレーズは共有しない
    let after_b = phrase_at(history.current(), 0, 0);
    assert!(Arc::ptr_eq(&after_b, &p_changed));
    assert!(!Arc::ptr_eq(&after_b, &p));

    let p_again = phrase(1, 6000.0);
    assert!(!Arc::ptr_eq(&p_again, &p));
    let pushed = one_track_version(vec![p_again, Arc::clone(&q)]);
    history.push(Arc::clone(&pushed));

    let current = history.current();
    assert!(Arc::ptr_eq(&phrase_at(current, 0, 0), &p));
    assert!(Arc::ptr_eq(&phrase_at(current, 0, 1), &q));
    // 値は共有しない場合と同じ
    assert_eq!(**current, *pushed);
    assert_eq!(history.len(), 2);
}

#[test]
fn only_new_phrases_are_hashed_on_push() {
    // S2: 開いた直後は 0
    let phrases: Vec<Arc<Phrase>> = (1..=5).map(|id| phrase(id, 6000.0)).collect();
    let history = History::from_parts(vec![one_track_version(phrases)], 0);
    assert_eq!(history.commit_hashes_for_test(), 0);

    let a = phrase(1, 6000.0);
    let b = phrase(2, 6100.0);
    let c = phrase(3, 6200.0);
    let mut history = History::new(one_track_version(vec![
        Arc::clone(&a),
        Arc::clone(&b),
        Arc::clone(&c),
    ]));
    assert_eq!(history.commit_hashes_for_test(), 0);

    // 引き継いだフレーズだけの版はハッシュを求めない
    history.push(document(vec![track_with(
        1,
        Some(vec![Arc::clone(&a), Arc::clone(&b), Arc::clone(&c)]),
    )]));
    assert_eq!(history.commit_hashes_for_test(), 0);

    // 1 つだけ新しくした版は 1 回
    history.push(one_track_version(vec![
        Arc::clone(&a),
        Arc::clone(&b),
        phrase(3, 6201.0),
    ]));
    assert_eq!(history.commit_hashes_for_test(), 1);

    // 新しいフレーズが 2 つなら、さらに 2 回
    history.push(one_track_version(vec![
        phrase(1, 6002.0),
        Arc::clone(&b),
        phrase(3, 6003.0),
    ]));
    assert_eq!(history.commit_hashes_for_test(), 3);
}

#[test]
fn a_hash_collision_with_different_content_does_not_share() {
    // S3: どのフレーズも同じハッシュにする
    let p = phrase(1, 6000.0);
    let mut history = History::new(one_track_version(vec![Arc::clone(&p)]));
    history.set_hash_for_test(|_| 7);

    let different = phrase(1, 6001.0);
    history.push(one_track_version(vec![Arc::clone(&different)]));
    let current = phrase_at(history.current(), 0, 0);
    assert!(Arc::ptr_eq(&current, &different));
    assert!(!Arc::ptr_eq(&current, &p));

    // 同じ中身なら、衝突していても共有する
    history.push(one_track_version(vec![phrase(1, 6000.0)]));
    assert!(Arc::ptr_eq(&phrase_at(history.current(), 0, 0), &p));
}

#[test]
fn negative_zero_is_not_shared() {
    let p = phrase(1, 6000.0);
    let mut negative = p.notes().to_vec();
    negative[0].gain_db.base = -0.0;
    let negative = Arc::new(Phrase::new(negative).expect("音符は 1 つ"));
    // 値としては等しい (0.0 == -0.0) が、ビット列は違う
    assert_eq!(*negative, *p);

    let mut history = History::new(one_track_version(vec![Arc::clone(&p)]));
    history.push(one_track_version(vec![Arc::clone(&negative)]));
    let current = phrase_at(history.current(), 0, 0);
    assert!(Arc::ptr_eq(&current, &negative));
    assert!(!Arc::ptr_eq(&current, &p));
}

#[test]
fn discarded_redo_versions_are_not_kept_alive_by_the_index() {
    // S7: 版 A -> X -> B (新しいフレーズ r) -> Undo 2 回 (位置 0) -> 別の版 C
    let mut history = History::new(one_track_version(vec![phrase(1, 6000.0)]));
    history.push(one_track_version(vec![phrase(1, 6001.0)]));
    let r = phrase(1, 6002.0);
    let weak_r: Weak<Phrase> = Arc::downgrade(&r);
    history.push(one_track_version(vec![r]));
    assert!(weak_r.upgrade().is_some());
    let entries_with_r = index_entry_count(&history);

    assert!(history.undo());
    assert!(history.undo());
    assert_eq!(history.position(), 0);
    // Redo の側を捨てる確定の直前は、版 B がまだ Redo で戻れるので r は生きている
    assert!(weak_r.upgrade().is_some());
    history.push(one_track_version(vec![phrase(1, 6003.0)]));

    assert!(weak_r.upgrade().is_none());
    // 捨てた版だけが持っていたフレーズ (X と B のフレーズ) の項目は索引から消え、C のフレーズが加わる
    assert_eq!(entries_with_r, 3);
    assert_eq!(index_entry_count(&history), 2);
    assert!(history.index.values().all(|entries| !entries.is_empty()));
}

#[test]
fn a_rebuilt_history_does_not_share_with_the_old_one() {
    // S8
    let p = phrase(1, 6000.0);
    let mut first = History::new(one_track_version(vec![Arc::clone(&p)]));
    first.push(one_track_version(vec![phrase(1, 6001.0)]));

    let mut second = History::new(one_track_version(vec![phrase(1, 5000.0)]));
    second.push(one_track_version(vec![phrase(1, 6000.0)]));
    let current = phrase_at(second.current(), 0, 0);
    assert!(!Arc::ptr_eq(&current, &p));
}

#[test]
fn a_history_from_parts_shares_with_every_stored_version() {
    let p = phrase(1, 6000.0);
    let q = phrase(2, 6100.0);
    let mut history = History::from_parts(
        vec![
            one_track_version(vec![Arc::clone(&p)]),
            one_track_version(vec![Arc::clone(&q)]),
        ],
        1,
    );
    history.push(one_track_version(vec![phrase(1, 6000.0)]));
    assert!(Arc::ptr_eq(&phrase_at(history.current(), 0, 0), &p));
}

#[test]
fn new_phrases_in_one_version_share_with_each_other() {
    let mut history = History::new(one_track_version(vec![phrase(9, 5000.0)]));
    let version = document(vec![
        track_with(1, Some(vec![phrase(1, 6000.0)])),
        track_with(2, Some(vec![phrase(1, 6000.0)])),
    ]);
    history.push(version);
    let current = history.current();
    assert!(Arc::ptr_eq(
        &phrase_at(current, 0, 0),
        &phrase_at(current, 1, 0)
    ));
}

#[test]
fn a_phrase_shared_by_two_tracks_is_replaced_in_both() {
    let p = phrase(1, 6000.0);
    let mut history = History::new(one_track_version(vec![Arc::clone(&p)]));
    let shared_new = phrase(1, 6000.0);
    history.push(document(vec![
        track_with(1, Some(vec![Arc::clone(&shared_new)])),
        track_with(2, Some(vec![Arc::clone(&shared_new)])),
    ]));
    let current = history.current();
    assert!(Arc::ptr_eq(&phrase_at(current, 0, 0), &p));
    assert!(Arc::ptr_eq(&phrase_at(current, 1, 0), &p));
    // 同じ版の中で同じ `Arc` を 2 回調べない
    assert_eq!(history.commit_hashes_for_test(), 1);

    // 相手がないときも、2 つは同じ `Arc` のまま
    let other = phrase(2, 7000.0);
    history.push(document(vec![
        track_with(1, Some(vec![Arc::clone(&other)])),
        track_with(2, Some(vec![Arc::clone(&other)])),
    ]));
    let current = history.current();
    assert!(Arc::ptr_eq(&phrase_at(current, 0, 0), &other));
    assert!(Arc::ptr_eq(&phrase_at(current, 1, 0), &other));
}

#[test]
fn push_keeps_a_version_with_tracks_without_phrases() {
    let mut history = History::new(one_track_version(vec![phrase(1, 6000.0)]));
    let version = document(vec![
        track_with(1, None),
        track_with(2, Some(Vec::new())),
        track_with(3, Some(vec![phrase(1, 6000.0)])),
    ]);
    history.push(Arc::clone(&version));
    let current = history.current();
    assert_eq!(**current, *version);
    assert_eq!(current.tracks().len(), 3);
    assert!(current.tracks()[0].analysis.is_none());
    assert_eq!(
        current.tracks()[1]
            .analysis
            .as_ref()
            .expect("解析結果がある")
            .phrases
            .len(),
        0
    );
}

#[test]
fn sharing_off_pushes_the_version_unchanged() {
    let p = phrase(1, 6000.0);
    let mut history = History::new(one_track_version(vec![Arc::clone(&p)]));
    history.set_sharing(false);
    let version = one_track_version(vec![phrase(1, 6000.0)]);
    history.push(Arc::clone(&version));
    assert!(Arc::ptr_eq(history.current(), &version));
    assert!(!Arc::ptr_eq(&phrase_at(history.current(), 0, 0), &p));
    assert_eq!(history.commit_hashes_for_test(), 0);
}

#[test]
fn turning_sharing_on_shares_with_phrases_pushed_while_it_was_off() {
    let p = phrase(1, 6000.0);
    let mut history = History::new(one_track_version(vec![Arc::clone(&p)]));
    history.set_sharing(false);
    let q = phrase(1, 6001.0);
    history.push(one_track_version(vec![Arc::clone(&q)]));
    history.set_sharing(true);

    // 偽の間に積んだフレーズと同じ中身は、共有する
    history.push(one_track_version(vec![phrase(1, 6001.0)]));
    assert!(Arc::ptr_eq(&phrase_at(history.current(), 0, 0), &q));

    // 境界: 値が 1 つだけ違うフレーズは共有しない
    let different = phrase(1, 6002.0);
    history.push(one_track_version(vec![Arc::clone(&different)]));
    let current = phrase_at(history.current(), 0, 0);
    assert!(Arc::ptr_eq(&current, &different));
    assert!(!Arc::ptr_eq(&current, &q));
}

#[test]
fn turning_sharing_off_stops_sharing_for_later_versions() {
    let p = phrase(1, 6000.0);
    let mut history = History::new(one_track_version(vec![Arc::clone(&p)]));
    history.push(one_track_version(vec![phrase(1, 6001.0)]));
    history.push(one_track_version(vec![phrase(1, 6000.0)]));
    // 前提: 切り替える前はまとめる
    assert!(Arc::ptr_eq(&phrase_at(history.current(), 0, 0), &p));

    let hashes_before = history.commit_hashes_for_test();
    history.set_sharing(false);
    let version = one_track_version(vec![phrase(1, 6000.0)]);
    history.push(Arc::clone(&version));

    assert!(Arc::ptr_eq(history.current(), &version));
    assert!(!Arc::ptr_eq(&phrase_at(history.current(), 0, 0), &p));
    assert_eq!(history.commit_hashes_for_test(), hashes_before);
}

thread_local! {
    /// `counting_hash` が呼ばれた回数 (テストのスレッドごと)。
    static HASH_CALLS: Cell<usize> = const { Cell::new(0) };
}

/// 呼ばれた回数を数えるハッシュの関数。
fn counting_hash(phrase: &Phrase) -> u64 {
    HASH_CALLS.set(HASH_CALLS.get() + 1);
    phrase.notes()[0].id.0
}

#[test]
fn setting_sharing_on_again_does_not_rebuild_the_index() {
    let mut history = History::new(one_track_version(vec![
        phrase(1, 6000.0),
        phrase(2, 6100.0),
    ]));
    history.set_hash_for_test(counting_hash);
    HASH_CALLS.set(0);

    // 真のままなら作り直さない
    history.set_sharing(true);
    assert_eq!(HASH_CALLS.get(), 0);

    // 偽から真にすると作り直し、履歴のフレーズ 2 つのハッシュを求める
    history.set_sharing(false);
    history.set_sharing(true);
    assert_eq!(HASH_CALLS.get(), 2);
}

#[test]
fn a_version_without_replacements_is_pushed_as_given() {
    let p = phrase(1, 6000.0);
    let mut history = History::new(one_track_version(vec![Arc::clone(&p)]));
    // 引き継ぎだけ
    let carried = one_track_version(vec![Arc::clone(&p)]);
    history.push(Arc::clone(&carried));
    assert!(Arc::ptr_eq(history.current(), &carried));
    // 新しいが相手のないフレーズ
    let fresh = one_track_version(vec![phrase(1, 6001.0)]);
    history.push(Arc::clone(&fresh));
    assert!(Arc::ptr_eq(history.current(), &fresh));
}

#[test]
fn a_rebuilt_version_keeps_unchanged_tracks_and_the_other_fields() {
    let p = phrase(1, 6000.0);
    let untouched = track_with(2, Some(vec![phrase(2, 6500.0)]));
    let mut history = History::new(document(vec![
        track_with(1, Some(vec![Arc::clone(&p)])),
        Arc::clone(&untouched),
    ]));
    let key = vox_model::MusicalKey::new(2, vox_model::KeyMode::Major).expect("有効なキー");
    let version = Arc::new(
        Document::from_parts(
            vec![
                track_with(1, Some(vec![phrase(1, 6000.0)])),
                Arc::clone(&untouched),
            ],
            TrackId(10),
        )
        .with_key(Some(key)),
    );
    history.push(Arc::clone(&version));

    let current = history.current();
    assert!(!Arc::ptr_eq(current, &version));
    assert_eq!(**current, *version);
    assert_eq!(current.key(), Some(key));
    assert_eq!(current.next_track_id(), TrackId(10));
    // 置き換えのないトラックは同じ `Arc`、あるトラックは作り直す
    assert!(Arc::ptr_eq(&current.tracks()[1], &untouched));
    assert!(!Arc::ptr_eq(&current.tracks()[0], &version.tracks()[0]));
    assert!(Arc::ptr_eq(&phrase_at(current, 0, 0), &p));
}
