//! 編集履歴とトランザクションのテスト (feature doc の `### Undo/Redo (vox-core)` の H1、H2、H3、H7、H12、H13)。
//! 期待値は feature doc の表の literal。 H3 は proptest で、そのほかは表の入力をそのまま与える。

use crate::PitchStrength;
use std::cell::RefCell;
use std::sync::Arc;

use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use vox_io::Stage;

use crate::test_doubles::stop::StopHandle;
use crate::test_support::{
    CountingDecoder, TempDir, WAIT_LIMIT, config, example_analysis, key_of, l1_wav, load_and_wait,
    stopping_hook, wait_idle,
};
use crate::{
    Cents, Command, Document, FrameOffset, KeyChoice, KeyMode, NoteId, Seconds, Session,
    SessionEvent, SourceHash, TempoSection, TempoSections, TimeSignature, Track, TrackId, TrackKey,
    TrackRole,
};
use vox_testkit::wav_pcm16;

const T1: TrackId = TrackId(1);
const T2: TrackId = TrackId(2);

/// 48000 Hz、1000 フレームのソースを登録したセッション。 `reset` で、そのソースを参照するトラックを
/// 持つ・履歴が空のドキュメントに差し替える。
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

    /// 既定の設定のトラック (名前 `t1`、`t2`、…) を `count` 個持つ、履歴が空のドキュメントにする。
    fn reset(&mut self, count: usize) {
        let names: Vec<String> = (1..=count).map(|n| format!("t{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.reset_named(&names);
    }

    fn reset_named(&mut self, names: &[&str]) {
        let mut doc = Document::new();
        for name in names {
            doc = doc.with_track_added(TrackRole::CoverVocal, self.source, (*name).to_string());
        }
        self.session.reset_for_test(doc);
    }

    /// `reset` と同じく `count` 個のトラックを持つが、1 つ目はカラオケにする (テンポの起点と判定の反映に使う)。
    fn reset_with_karaoke(&mut self, count: usize) {
        let mut doc = Document::new();
        for n in 1..=count {
            let role = if n == 1 {
                TrackRole::Karaoke
            } else {
                TrackRole::CoverVocal
            };
            doc = doc.with_track_added(role, self.source, format!("t{n}"));
        }
        self.session.reset_for_test(doc);
    }
}

fn snapshot(session: &Session) -> Document {
    (**session.document()).clone()
}

fn track(session: &Session, id: TrackId) -> Track {
    let found = session.document().tracks().iter().find(|t| t.id == id);
    (**found.expect("トラックがある")).clone()
}

fn track_names(session: &Session) -> Vec<String> {
    let tracks = session.document().tracks();
    tracks.iter().map(|track| track.name.clone()).collect()
}

fn track_ids(session: &Session) -> Vec<u64> {
    let tracks = session.document().tracks();
    tracks.iter().map(|track| track.id.0).collect()
}

fn set_volume(track: TrackId, db: f64) -> Command {
    Command::SetVolume { track, db }
}

fn stop_handle(handles: &std::sync::Mutex<Vec<Arc<StopHandle>>>, index: usize) -> Arc<StopHandle> {
    let guard = handles.lock().unwrap();
    assert!(guard.len() > index, "止まる偽の処理が {index} 番目まである");
    Arc::clone(&guard[index])
}

/// 実行中のジョブが `remaining` 件になるまで `poll` を繰り返し、その間の出来事を集める。
fn poll_until_jobs(session: &mut Session, remaining: usize) -> Vec<SessionEvent> {
    let deadline = std::time::Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while session.jobs().len() > remaining {
        events.extend(session.poll());
        assert!(std::time::Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    events
}

#[test]
fn loading_an_original_track_is_one_step_that_adds_it_muted() {
    let tmp = TempDir::new("original-mute-history");
    let path = tmp.write("mix.wav", &l1_wav());
    let mut session = Session::new(config(tmp.cache_dir()));

    load_and_wait(&mut session, TrackRole::OriginalMix, &path);
    assert_eq!(session.document().tracks().len(), 1);
    assert!(track(&session, T1).mute);

    assert!(session.undo());
    assert!(session.document().tracks().is_empty());

    assert!(session.redo());
    assert_eq!(session.document().tracks().len(), 1);
    assert!(track(&session, T1).mute);
}

// ---- H1 ----

#[test]
fn h1_each_of_the_11_commands_undoes_and_redoes_with_a_history_length_of_1() {
    let mut fixture = Fixture::new("h1");
    let source = fixture.source;
    // (最初のドキュメントのトラック数, コマンド)
    let cases: [(usize, Command); 11] = [
        (
            0,
            Command::AddTrack {
                role: TrackRole::CoverVocal,
                source,
                name: "b".to_string(),
            },
        ),
        (1, Command::RemoveTrack { track: T1 }),
        (
            1,
            Command::SetName {
                track: T1,
                name: "b".to_string(),
            },
        ),
        (1, set_volume(T1, -6.0)),
        (
            1,
            Command::SetPan {
                track: T1,
                pan: 0.5,
            },
        ),
        (
            1,
            Command::SetFadeIn {
                track: T1,
                samples: 100,
            },
        ),
        (
            1,
            Command::SetFadeOut {
                track: T1,
                samples: 100,
            },
        ),
        (
            1,
            Command::SetMute {
                track: T1,
                on: true,
            },
        ),
        (
            1,
            Command::SetSolo {
                track: T1,
                on: true,
            },
        ),
        (
            1,
            Command::SetVisible {
                track: T1,
                visible: false,
            },
        ),
        (
            1,
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(441),
            },
        ),
    ];

    for (tracks, command) in cases {
        fixture.reset(tracks);
        let session = &mut fixture.session;
        let before = snapshot(session);
        assert_eq!(session.history_len(), 0, "{command:?}");
        assert!(!session.can_undo(), "{command:?}");

        assert!(session.apply(command.clone()), "{command:?}");
        let after = snapshot(session);
        assert_ne!(after, before, "{command:?}");
        assert_eq!(session.history_len(), 1, "{command:?}");
        assert!(session.can_undo(), "{command:?}");
        assert!(!session.can_redo(), "{command:?}");

        assert!(session.undo(), "{command:?}");
        assert_eq!(snapshot(session), before, "{command:?}");
        assert_eq!(session.history_len(), 0, "{command:?}");
        assert!(!session.can_undo(), "{command:?}");
        assert!(session.can_redo(), "{command:?}");

        assert!(session.redo(), "{command:?}");
        assert_eq!(snapshot(session), after, "{command:?}");
        assert_eq!(session.history_len(), 1, "{command:?}");
        assert!(session.can_undo(), "{command:?}");
        assert!(!session.can_redo(), "{command:?}");
    }
}

#[test]
fn h1_undo_and_redo_with_nothing_to_do_return_false() {
    let mut fixture = Fixture::new("h1-none");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(!session.undo());
    assert!(!session.redo());
    assert!(session.apply(set_volume(T1, -6.0)));
    assert!(!session.redo());
    assert!(session.undo());
    assert!(!session.undo());
    assert_eq!(session.history_len(), 0);
}

#[test]
fn a_command_that_does_not_change_the_document_is_not_pushed() {
    let mut fixture = Fixture::new("nochange");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(session.apply(set_volume(T1, -6.0)));
    assert!(!session.apply(set_volume(T1, -6.0)));
    assert!(!session.apply(Command::RemoveTrack { track: T2 }));
    assert_eq!(session.history_len(), 1);
}

// ---- H2 ----

#[test]
fn h2_a_new_command_after_undo_discards_the_redo_history() {
    let mut fixture = Fixture::new("h2");
    fixture.reset(1);
    let session = &mut fixture.session;

    assert!(session.apply(set_volume(T1, 1.0)));
    assert!(session.apply(set_volume(T1, 2.0)));
    assert!(session.undo());
    assert_eq!(track(session, T1).volume_db, 1.0);
    assert!(session.can_redo());
    assert!(session.apply(Command::SetPan {
        track: T1,
        pan: 0.5
    }));

    assert!(!session.can_redo());
    assert!(!session.redo());
    assert_eq!(session.history_len(), 2);
    assert_eq!(track(session, T1).volume_db, 1.0);
    assert_eq!(track(session, T1).pan, 0.5);
    assert!(session.undo());
    assert_eq!(track(session, T1).volume_db, 1.0);
    assert_eq!(track(session, T1).pan, 0.0);
}

#[test]
fn a_committed_transaction_after_undo_also_discards_the_redo_history() {
    let mut fixture = Fixture::new("redo-tx");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(session.apply(set_volume(T1, 1.0)));
    assert!(session.undo());
    assert!(session.can_redo());

    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));
    assert!(session.commit_transaction());

    assert!(!session.can_redo());
    assert_eq!(session.history_len(), 1);
}

// ---- SetKey (f060 KA4) ----

#[test]
fn set_key_is_one_undo_step() {
    let mut fixture = Fixture::new("setkey-undo");
    fixture.reset(1);
    let session = &mut fixture.session;
    let a_minor = Some(key_of(9, KeyMode::Minor));
    let before_track = Arc::clone(&session.document().tracks()[0]);

    assert!(session.apply(Command::SetKey { key: a_minor }));
    assert_eq!(session.history_len(), 1);
    assert_eq!(session.document().key(), a_minor);
    assert!(Arc::ptr_eq(&before_track, &session.document().tracks()[0]));

    // 同じキーは版を増やさず、false
    assert!(!session.apply(Command::SetKey { key: a_minor }));
    assert_eq!(session.history_len(), 1);

    assert!(session.undo());
    assert_eq!(session.document().key(), None);
    assert!(session.redo());
    assert_eq!(session.document().key(), a_minor);
    assert_eq!(session.history_len(), 1);
}

#[test]
fn set_key_during_a_transaction_is_applied_after_commit() {
    let mut fixture = Fixture::new("setkey-tx");
    fixture.reset(1);
    let session = &mut fixture.session;
    let c_major = Some(key_of(0, KeyMode::Major));

    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));
    // トランザクションの最中は保留され、false。 キーはまだ変わらない
    assert!(!session.apply(Command::SetKey { key: c_major }));
    assert_eq!(session.document().key(), None);
    // トランザクションの update では受けない
    session.update_transaction(Command::SetKey { key: c_major });
    assert_eq!(session.document().key(), None);

    assert!(session.commit_transaction());
    assert_eq!(session.document().key(), c_major);
    assert_eq!(track(session, T1).volume_db, -6.0);
    // 履歴は、ドラッグ → キーの 2 段
    assert_eq!(session.history_len(), 2);

    // Undo ではキーだけが戻り、音量は残る
    assert!(session.undo());
    assert_eq!(session.document().key(), None);
    assert_eq!(track(session, T1).volume_db, -6.0);
    assert!(session.undo());
    assert_eq!(track(session, T1).volume_db, 0.0);
}

// ---- H3 ----

/// H3 の生成するコマンド。 識別子は 1〜`tracks`。 値はすべて有限で範囲の中。 トラックは 48000 Hz、1000 フレーム。
pub(crate) fn command_strategy(tracks: u64) -> BoxedStrategy<Command> {
    let id = (1..=tracks).prop_map(TrackId);
    prop_oneof![
        1 => id.clone().prop_map(|track| Command::RemoveTrack { track }).boxed(),
        4 => (id.clone(), "[a-zA-Z0-9]{1,16}")
            .prop_map(|(track, name)| Command::SetName { track, name })
            .boxed(),
        4 => (id.clone(), -60.0f64..=6.0)
            .prop_map(|(track, db)| Command::SetVolume { track, db })
            .boxed(),
        4 => (id.clone(), -1.0f64..=1.0)
            .prop_map(|(track, pan)| Command::SetPan { track, pan })
            .boxed(),
        4 => (id.clone(), 0i64..=1000)
            .prop_map(|(track, samples)| Command::SetFadeIn { track, samples })
            .boxed(),
        4 => (id.clone(), 0i64..=1000)
            .prop_map(|(track, samples)| Command::SetFadeOut { track, samples })
            .boxed(),
        4 => (id.clone(), proptest::bool::ANY)
            .prop_map(|(track, on)| Command::SetMute { track, on })
            .boxed(),
        4 => (id.clone(), proptest::bool::ANY)
            .prop_map(|(track, on)| Command::SetSolo { track, on })
            .boxed(),
        4 => (id.clone(), proptest::bool::ANY)
            .prop_map(|(track, visible)| Command::SetVisible { track, visible })
            .boxed(),
        4 => (id, -172_800_000i64..=172_800_000)
            .prop_map(|(track, samples)| Command::SetOffset {
                track,
                samples: FrameOffset(samples),
            })
            .boxed(),
        // キーの設定 (なし、または 12 の主音と長調・短調)
        4 => proptest::option::of((0u8..=11, proptest::bool::ANY))
            .prop_map(|key| Command::SetKey {
                key: key.map(|(tonic, minor)| {
                    key_of(tonic, if minor { KeyMode::Minor } else { KeyMode::Major })
                }),
            })
            .boxed(),
        // 移調量の手の値 (設定と、消去)
        4 => proptest::option::of(-24i32..=24)
            .prop_map(|semitones| match semitones {
                Some(semitones) => Command::SetTransposeSemitones { semitones },
                None => Command::ResetTransposeSemitones,
            })
            .boxed(),
        // お手本なしのピッチ補正の 4 つのコマンド。 このトラックは解析を持たないので、4 つとも常に `None` を返す
        // (履歴を積まないことの確認)。 解析を持つ場合の Undo は、`pitch_correction_tests.rs` の Session のテストで確かめる
        2 => (0.0f64..=1.0)
            .prop_map(|amount| Command::ApplyPitchCorrection {
                pitch: PitchStrength::Amount(amount),
                timings: Vec::new(),
            })
            .boxed(),
        2 => Just(Command::ClearPitchCorrection).boxed(),
        2 => (
            (1..=tracks).prop_map(TrackId),
            proptest::collection::btree_set((1u64..=5).prop_map(NoteId), 0..=3),
            0.0f64..=1.0,
        )
            .prop_map(|(track, notes, amount)| Command::ApplyPitchCorrectionToNotes {
                track,
                notes,
                amount,
                timing: None,
            })
            .boxed(),
        2 => (
            (1..=tracks).prop_map(TrackId),
            proptest::collection::btree_set((1u64..=5).prop_map(NoteId), 0..=3),
        )
            .prop_map(|(track, notes)| Command::ClearPitchCorrectionOfNotes {
                track,
                notes,
                quantizes: Vec::new(),
            })
            .boxed(),
        // 上書きの 2 つのコマンドも、解析がないので常に `None` を返す
        2 => (0.0f64..=1.0)
            .prop_map(|amount| Command::OverwriteManualEdits {
                pitch: PitchStrength::Amount(amount),
                timings: Vec::new(),
            })
            .boxed(),
        2 => (
            (1..=tracks).prop_map(TrackId),
            proptest::collection::btree_set((1u64..=5).prop_map(NoteId), 0..=3),
            0.0f64..=1.0,
        )
            .prop_map(|(track, notes, amount)| Command::OverwriteManualEditsOfNotes {
                track,
                notes,
                amount,
                timing: crate::TimingCorrection {
                    quantizes: Vec::new(),
                    record: crate::TimingRecordChange::Keep,
                },
            })
            .boxed(),
    ]
    .boxed()
}

/// テンポ・キー・判定の反映のコマンド。 H3 と、保存の往復の性質テスト (`project_tests` の S3) が使う。
/// `source` は判定の反映のコマンドのソース (S3 は適用するときに差し替える)。
pub(crate) fn tempo_command_strategy(tracks: u64, source: SourceHash) -> BoxedStrategy<Command> {
    let id = (1..=tracks).prop_map(TrackId);
    let at = (-1.0f64..=20.0).prop_map(Seconds);
    let key = (0u8..=11, proptest::bool::ANY).prop_map(|(tonic, minor)| {
        key_of(
            tonic,
            if minor {
                KeyMode::Minor
            } else {
                KeyMode::Major
            },
        )
    });
    let sections = (20.0f64..=400.0, 0.0f64..=2.0, proptest::bool::ANY).prop_map(
        |(bpm, bar_start, on_detected_beats)| {
            let section = TempoSection {
                start: None,
                bpm,
                bar_start: Seconds(bar_start),
                on_detected_beats,
            };
            TempoSections::new(vec![section]).expect("区切りの条件を満たす")
        },
    );
    let track_key = prop_oneof![
        Just(TrackKey::SameAsSong),
        proptest::option::of(key.clone()).prop_map(|key| TrackKey::Own(KeyChoice::from(key))),
    ];
    prop_oneof![
        3 => (at.clone(), 10.0f64..=500.0, proptest::bool::ANY)
            .prop_map(|(at, bpm, keep_beats)| Command::SetTempoBpm { at, bpm, keep_beats })
            .boxed(),
        1 => at.clone().prop_map(|at| Command::SetBarStart { at }).boxed(),
        2 => at.clone().prop_map(|at| Command::AddTempoSection { at }).boxed(),
        1 => at.prop_map(|at| Command::RemoveTempoSection { at }).boxed(),
        1 => Just(Command::ResetTempo).boxed(),
        1 => proptest::sample::select(TimeSignature::ALL.to_vec())
            .prop_map(|time_signature| Command::SetTimeSignature { time_signature })
            .boxed(),
        1 => Just(Command::ResetKey).boxed(),
        3 => (
            id.clone(),
            proptest::option::of(sections),
            proptest::option::of([key.clone(), key.clone(), key]),
        )
            .prop_map(move |(track, tempo, key)| Command::ApplyKaraokeAnalysis {
                track,
                source,
                tempo,
                key,
            })
            .boxed(),
        2 => (id, track_key)
            .prop_map(|(track, key)| Command::SetTrackKey { track, key })
            .boxed(),
    ]
    .boxed()
}

#[test]
fn h3_undo_all_returns_to_the_first_version_and_redo_all_to_the_last() {
    let fixture = RefCell::new(Fixture::new("h3"));
    let source = fixture.borrow().source;
    // トラックは 2 つ以上 (1 つ目はカラオケなので、1 つだと歌ってみたボーカルがない)
    let strategy = (2u64..=4).prop_flat_map(move |tracks| {
        let command = prop_oneof![
            2 => command_strategy(tracks),
            1 => tempo_command_strategy(tracks, source),
        ];
        (Just(tracks), proptest::collection::vec(command, 0..=50))
    });
    let mut runner = TestRunner::new(Config {
        // 失敗の記録のファイル (proptest-regressions) をリポジトリに作らない
        failure_persistence: None,
        ..Config::default()
    });

    let result = runner.run(&strategy, |(tracks, commands)| {
        let mut fixture = fixture.borrow_mut();
        fixture.reset_with_karaoke(tracks as usize);
        let session = &mut fixture.session;
        let first = snapshot(session);

        // ドキュメントを変えた回数は、各コマンドの適用の前後のドキュメントを比べて数え、`apply` の戻り値とも照らす
        let mut changed = 0usize;
        for command in commands {
            let before = snapshot(session);
            let reported = session.apply(command);
            let did_change = snapshot(session) != before;
            prop_assert_eq!(reported, did_change);
            if did_change {
                changed += 1;
            }
        }
        let last = snapshot(session);

        // (性質 1) 履歴の件数は、ドキュメントを変えたコマンドの数と等しい
        prop_assert_eq!(session.history_len(), changed);
        // (性質 2) すべて Undo すると最初のドキュメントと等しい
        for _ in 0..changed {
            prop_assert!(session.undo());
        }
        prop_assert!(!session.undo());
        prop_assert_eq!(snapshot(session), first);
        prop_assert_eq!(session.history_len(), 0);
        // (性質 3) 続けてすべて Redo すると、すべて適用した後のドキュメントと等しい
        for _ in 0..changed {
            prop_assert!(session.redo());
        }
        prop_assert!(!session.redo());
        prop_assert_eq!(snapshot(session), last);
        prop_assert_eq!(session.history_len(), changed);
        Ok(())
    });

    assert!(result.is_ok(), "{result:?}");
}

// ---- H7 ----

#[test]
fn h7_undoing_a_removal_puts_the_track_back_in_its_place() {
    let mut fixture = Fixture::new("h7");
    fixture.reset_named(&["x", "y", "z"]);
    let session = &mut fixture.session;

    assert!(session.apply(Command::RemoveTrack { track: T2 }));
    assert_eq!(track_names(session), ["x", "z"]);
    assert!(session.undo());

    assert_eq!(track_names(session), ["x", "y", "z"]);
    assert_eq!(track_ids(session), [1, 2, 3]);
}

// ---- H13 (d)〜(g) ----

#[test]
fn h13_a_to_g_commands_that_cannot_apply_leave_the_document_and_history_alone() {
    let mut fixture = Fixture::new("h13");
    fixture.reset(1);
    let session = &mut fixture.session;
    let first = snapshot(session);

    // (a) (b) (c)
    assert!(!session.apply(set_volume(T2, -6.0)));
    assert!(!session.apply(Command::RemoveTrack { track: T2 }));
    assert!(!session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source: SourceHash([0; 32]),
        name: "ghost".to_string(),
    }));
    // (d) (e)
    assert!(!session.undo());
    assert!(!session.redo());
    // (f) 識別子 2 のトラックはない。 ないトラックへのコマンドは、仮の版を変えない
    assert!(session.begin_transaction());
    session.update_transaction(Command::SetOffset {
        track: T2,
        samples: FrameOffset(441),
    });
    assert_eq!(snapshot(session), first);
    assert!(!session.commit_transaction());
    assert!(!session.in_transaction());
    // (g) begin をしていない
    session.update_transaction(Command::SetOffset {
        track: T1,
        samples: FrameOffset(441),
    });
    assert!(!session.commit_transaction());
    assert!(!session.in_transaction());

    assert_eq!(session.document().tracks().len(), 1);
    assert_eq!(track(session, T1).volume_db, 0.0);
    assert_eq!(track(session, T1).offset, FrameOffset(0));
    assert_eq!(snapshot(session), first);
    assert_eq!(session.history_len(), 0);
    assert!(!session.can_undo());
    assert!(!session.can_redo());
}

// ---- トランザクション ----

#[test]
fn a_drag_with_many_updates_is_one_history_entry_and_the_draft_is_shown() {
    let mut fixture = Fixture::new("drag");
    fixture.reset(1);
    let session = &mut fixture.session;

    assert!(session.begin_transaction());
    assert!(session.in_transaction());
    for (db, expected_len) in [(-3.0, 0), (-6.0, 0), (-9.0, 0)] {
        session.update_transaction(set_volume(T1, db));
        assert_eq!(track(session, T1).volume_db, db);
        assert_eq!(session.history_len(), expected_len);
    }
    assert!(session.commit_transaction());

    assert!(!session.in_transaction());
    assert_eq!(track(session, T1).volume_db, -9.0);
    assert_eq!(session.history_len(), 1);
    assert!(session.undo());
    assert_eq!(track(session, T1).volume_db, 0.0);
}

/// 解析結果 (2 つの音符) を持つトラック 1 つのドキュメントにして、履歴を空にする。
fn reset_with_analysis(fixture: &mut Fixture) {
    let doc = Document::new().with_track_added(TrackRole::CoverVocal, fixture.source, "t1".into());
    let doc = doc.with_track_analysis(T1, Some(example_analysis()));
    assert!(doc.is_some());
    fixture.session.reset_for_test(doc.unwrap());
}

/// トラックの音符 1 の `timing.base.start`。
fn first_note_start(session: &Session, id: TrackId) -> i64 {
    let analysis = track(session, id).analysis;
    assert!(analysis.is_some());
    analysis.unwrap().phrases[0].notes()[0].timing.base.start.0
}

fn set_offset(track: TrackId, samples: i64) -> Command {
    Command::SetOffset {
        track,
        samples: FrameOffset(samples),
    }
}

#[test]
fn undo_restores_the_offset_and_keeps_the_notes() {
    let mut fixture = Fixture::new("undonotes");
    reset_with_analysis(&mut fixture);
    let session = &mut fixture.session;
    let before = track(session, T1).analysis;
    assert!(before.is_some());

    assert!(session.apply(set_offset(T1, 1000)));
    assert_eq!(track(session, T1).offset, FrameOffset(1000));
    // 音符の時刻は開始位置補正を足す前の時刻なので、補正を変えても変わらない
    assert_eq!(track(session, T1).analysis, before);
    assert_eq!(first_note_start(session, T1), 4800);
    assert!(session.undo());

    assert_eq!(track(session, T1).offset, FrameOffset(0));
    assert_eq!(track(session, T1).analysis, before);
    assert_eq!(first_note_start(session, T1), 4800);
    // Redo で、補正が 1000 の版に戻る
    assert!(session.redo());
    assert_eq!(track(session, T1).offset, FrameOffset(1000));
    assert_eq!(first_note_start(session, T1), 4800);
}

// 名前は #188 のときのまま。 音符の時刻は開始位置補正を足す前の時刻なので、ずれるのは補正の値だけ
#[test]
fn drag_shifts_notes_by_the_net_change_once() {
    let mut fixture = Fixture::new("dragnotes");
    reset_with_analysis(&mut fixture);
    let session = &mut fixture.session;
    let base_phrases = phrase_arcs(session.document(), T1);

    assert!(session.begin_transaction());
    // 仮の版に積み重ねて適用する。 補正は最後の値になり、音符の時刻は 4800 のまま、フレーズの `Arc` も基の版と同じ
    for offset in [100, 300, 700] {
        session.update_transaction(set_offset(T1, offset));
        assert_eq!(track(session, T1).offset, FrameOffset(offset));
        assert_eq!(first_note_start(session, T1), 4800);
        let draft_phrases = phrase_arcs(session.document(), T1);
        assert_eq!(draft_phrases.len(), base_phrases.len());
        for (draft, original) in draft_phrases.iter().zip(&base_phrases) {
            assert!(Arc::ptr_eq(draft, original));
        }
    }
    assert_eq!(session.history_len(), 0);
    assert!(session.commit_transaction());

    assert_eq!(track(session, T1).offset, FrameOffset(700));
    assert_eq!(first_note_start(session, T1), 4800);
    assert_eq!(session.history_len(), 1);
    assert!(session.undo());
    assert_eq!(track(session, T1).offset, FrameOffset(0));
    assert_eq!(first_note_start(session, T1), 4800);
}

#[test]
fn a_karaoke_offset_drag_back_to_zero_leaves_no_hand_mark_and_no_version() {
    let mut fixture = Fixture::new("karaokedragback");
    // T1 はカラオケ、T2 と T3 は歌ってみたボーカル
    fixture.reset_with_karaoke(3);
    let session = &mut fixture.session;
    let marks =
        |session: &Session| [T1, T2, TrackId(3)].map(|id| track(session, id).offset_by_hand);

    assert!(session.begin_transaction());
    session.update_transaction_from_base(set_offset(T1, 1));
    assert_eq!(marks(session), [false, true, true]);
    session.update_transaction_from_base(set_offset(T1, 0));
    assert!(!session.commit_transaction());

    assert_eq!(track(session, T1).offset, FrameOffset(0));
    assert_eq!(marks(session), [false, false, false]);
    assert_eq!(session.history_len(), 0);
}

/// トラックの解析結果のフレーズの `Arc` の列。
fn phrase_arcs(document: &Document, id: TrackId) -> Vec<Arc<vox_model::Phrase>> {
    let found = document.tracks().iter().find(|t| t.id == id);
    let analysis = found.and_then(|track| track.analysis.as_ref());
    assert!(analysis.is_some());
    analysis.map(|a| a.phrases.clone()).unwrap_or_default()
}

/// 音符 1・2 に中心音高の手動値 (7000.0・7000.0) を持たせた解析結果のトラック 1 つのドキュメントにして、履歴を空にする。
fn reset_with_manual_centers(fixture: &mut Fixture) {
    let mut analysis = example_analysis();
    for phrase in &mut analysis.phrases {
        let mut notes = phrase.notes().to_vec();
        for note in &mut notes {
            note.center.manual = Some(Cents(7000.0));
        }
        let rebuilt = vox_model::Phrase::new(notes);
        assert!(rebuilt.is_some());
        *phrase = Arc::new(rebuilt.unwrap());
    }
    let doc = Document::new().with_track_added(TrackRole::CoverVocal, fixture.source, "t1".into());
    let doc = doc.with_track_analysis(T1, Some(analysis));
    assert!(doc.is_some());
    fixture.session.reset_for_test(doc.unwrap());
}

/// 音符 1・2 の中心音高の手動値を `value` にするコマンド。
fn set_both_note_centers(value: f64) -> Command {
    Command::SetNoteCenters {
        track: T1,
        centers: vec![(NoteId(1), Cents(value)), (NoteId(2), Cents(value))],
    }
}

#[test]
fn a_draft_with_new_arcs_and_the_same_values_as_the_base_pushes_nothing_on_commit() {
    let mut fixture = Fixture::new("equal-arcs");
    reset_with_manual_centers(&mut fixture);
    let session = &mut fixture.session;
    let base = Arc::clone(session.committed_document());

    // 製品のコマンドで、手動値を別の値にして元の値に戻す。 どちらの音符も値が変わるので、フレーズが作り直される
    assert!(session.begin_transaction());
    session.update_transaction(set_both_note_centers(7100.0));
    session.update_transaction(set_both_note_centers(7000.0));
    // 仮の版のトラックもフレーズも、基の版とは別の `Arc` で、値は同じ
    assert!(!Arc::ptr_eq(session.document(), &base));
    assert!(!Arc::ptr_eq(
        &session.document().tracks()[0],
        &base.tracks()[0]
    ));
    let draft_phrases = phrase_arcs(session.document(), T1);
    let base_phrases = phrase_arcs(&base, T1);
    assert!(!draft_phrases.is_empty());
    for (draft, original) in draft_phrases.iter().zip(&base_phrases) {
        assert!(!Arc::ptr_eq(draft, original));
    }
    assert_eq!(**session.document(), *base);

    assert!(!session.commit_transaction());
    assert_eq!(session.history_len(), 0);
    assert_eq!(first_note_start(session, T1), 4800);
}

#[test]
fn a_draft_with_a_changed_offset_is_pushed_on_commit_and_a_discard_returns_to_the_base() {
    let mut fixture = Fixture::new("changed-notes");
    reset_with_analysis(&mut fixture);
    let session = &mut fixture.session;

    assert!(session.begin_transaction());
    session.update_transaction(set_offset(T1, 100));
    session.update_transaction(set_offset(T1, 300));
    assert_eq!(track(session, T1).offset, FrameOffset(300));
    assert!(session.commit_transaction());
    assert_eq!(session.history_len(), 1);

    // 破棄すると、表示の版は履歴の現在の版に戻る。 ここで確かめるのは戻る版だけで、再生に知らせる条件
    // (仮の版が履歴の現在の版と違うときだけ知らせる) はこのテストでは確かめない
    assert!(session.begin_transaction());
    session.update_transaction(set_offset(T1, 500));
    assert_eq!(track(session, T1).offset, FrameOffset(500));
    session.discard_transaction();
    assert!(!session.in_transaction());
    assert!(Arc::ptr_eq(
        session.document(),
        session.committed_document()
    ));
    assert_eq!(track(session, T1).offset, FrameOffset(300));
}

#[test]
fn committed_document_does_not_include_the_draft() {
    let mut fixture = Fixture::new("committed");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(session.apply(set_volume(T1, -3.0)));
    let committed = Arc::clone(session.committed_document());
    assert!(Arc::ptr_eq(&committed, session.document()));

    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));

    assert_eq!(track(session, T1).volume_db, -6.0);
    assert!(Arc::ptr_eq(session.committed_document(), &committed));
    assert_eq!(session.committed_document().tracks()[0].volume_db, -3.0);
    assert!(session.commit_transaction());
    assert_eq!(session.committed_document().tracks()[0].volume_db, -6.0);
    assert!(Arc::ptr_eq(
        session.committed_document(),
        session.document()
    ));
}

#[test]
fn reverting_the_draft_returns_to_the_base_and_the_commit_pushes_nothing() {
    let mut fixture = Fixture::new("revert-draft");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(session.apply(set_volume(T1, -3.0)));
    let history = session.history_len();

    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -9.0));
    assert_eq!(track(session, T1).volume_db, -9.0);
    assert!(**session.document() != **session.committed_document());

    session.revert_transaction_draft();

    // 仮の版が基の版 (始めたときの版) に戻り、トランザクションは続く
    assert!(session.in_transaction());
    assert!(Arc::ptr_eq(
        session.document(),
        session.committed_document()
    ));
    assert_eq!(track(session, T1).volume_db, -3.0);
    // 戻した後も、続けて更新できる
    session.update_transaction(set_volume(T1, -6.0));
    assert_eq!(track(session, T1).volume_db, -6.0);
    session.revert_transaction_draft();
    assert!(!session.commit_transaction());
    assert_eq!(session.history_len(), history);
    assert_eq!(track(session, T1).volume_db, -3.0);
}

#[test]
fn reverting_the_draft_outside_a_transaction_or_without_a_change_does_nothing() {
    let mut fixture = Fixture::new("revert-draft-none");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(session.apply(set_volume(T1, -3.0)));
    let before = Arc::clone(session.document());

    // トランザクションの最中でない
    session.revert_transaction_draft();
    assert!(Arc::ptr_eq(session.document(), &before));
    assert!(!session.in_transaction());

    // 最中だが、仮の版が基の版と同じ
    assert!(session.begin_transaction());
    session.revert_transaction_draft();
    assert!(session.in_transaction());
    assert!(Arc::ptr_eq(session.document(), &before));
    assert!(!session.commit_transaction());
}

#[test]
fn commit_with_the_value_at_begin_pushes_nothing() {
    let mut fixture = Fixture::new("same-value");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(session.apply(set_volume(T1, -3.0)));

    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -9.0));
    session.update_transaction(set_volume(T1, -3.0));
    assert!(!session.commit_transaction());

    assert!(!session.in_transaction());
    assert_eq!(session.history_len(), 1);
    assert_eq!(track(session, T1).volume_db, -3.0);
    // 何も update しない commit も積まない
    assert!(session.begin_transaction());
    assert!(!session.commit_transaction());
    assert_eq!(session.history_len(), 1);
}

#[test]
fn a_transaction_accepts_setting_commands_for_any_track_but_not_adding_or_removing() {
    let mut fixture = Fixture::new("target");
    fixture.reset(2);
    let source = fixture.source;
    let session = &mut fixture.session;
    assert!(session.begin_transaction());
    // 2 回目の begin は始めない (最初のトランザクションは続く)
    assert!(!session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));

    // どのトラックの設定でも受ける。 トラックの追加・削除は、仮の版を変えない
    session.update_transaction(set_volume(T2, -12.0));
    session.update_transaction(Command::AddTrack {
        role: TrackRole::Karaoke,
        source,
        name: "added".to_string(),
    });
    session.update_transaction(Command::RemoveTrack { track: T1 });

    assert_eq!(track(session, T1).volume_db, -6.0);
    assert_eq!(track(session, T2).volume_db, -12.0);
    assert_eq!(track_names(session), ["t1", "t2"]);
    assert!(session.commit_transaction());
    assert_eq!(session.history_len(), 1);
    // 無視した AddTrack は、保留にもならない
    assert_eq!(track_names(session), ["t1", "t2"]);
}

#[test]
fn g5_a_transaction_over_two_tracks_is_one_history_entry_and_one_undo_restores_both() {
    let mut fixture = Fixture::new("g5");
    fixture.reset(2);
    let session = &mut fixture.session;

    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));
    session.update_transaction(set_volume(T2, -12.0));
    assert_eq!(track(session, T1).volume_db, -6.0);
    assert_eq!(track(session, T2).volume_db, -12.0);
    assert_eq!(session.history_len(), 0);

    assert!(session.commit_transaction());
    assert_eq!(session.history_len(), 1);
    assert_eq!(track(session, T1).volume_db, -6.0);
    assert_eq!(track(session, T2).volume_db, -12.0);

    assert!(session.undo());
    assert_eq!(track(session, T1).volume_db, 0.0);
    assert_eq!(track(session, T2).volume_db, 0.0);
    assert!(!session.can_undo());
}

#[test]
fn apply_during_a_transaction_defers_every_command_and_applies_them_in_order_after_commit() {
    let mut fixture = Fixture::new("apply-in-tx");
    fixture.reset(1);
    let source = fixture.source;
    let session = &mut fixture.session;
    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));

    // 最中は、保留して false。 受けた順に、トラックの追加、パンの設定、ミュートの設定
    let add = Command::AddTrack {
        role: TrackRole::Karaoke,
        source,
        name: "added".to_string(),
    };
    assert!(!session.apply(add));
    assert!(!session.apply(Command::SetPan {
        track: T1,
        pan: 0.5
    }));
    assert!(!session.apply(Command::SetMute {
        track: T1,
        on: true
    }));
    assert_eq!(track_names(session), ["t1"]);
    assert_eq!(track(session, T1).pan, 0.0);
    assert!(!track(session, T1).mute);
    assert_eq!(session.history_len(), 0);

    // commit の後に、保留した順に適用する。 履歴は、ドラッグの commit → 追加 → パン → ミュートの順
    assert!(session.commit_transaction());
    assert_eq!(track_names(session), ["t1", "added"]);
    assert_eq!(track(session, T1).volume_db, -6.0);
    assert_eq!(track(session, T1).pan, 0.5);
    assert!(track(session, T1).mute);
    assert_eq!(session.history_len(), 4);
    assert!(session.undo());
    assert!(!track(session, T1).mute);
    assert_eq!(track(session, T1).pan, 0.5);
    assert!(session.undo());
    assert_eq!(track(session, T1).pan, 0.0);
    assert_eq!(track_names(session), ["t1", "added"]);
    assert!(session.undo());
    assert_eq!(track_names(session), ["t1"]);
    assert_eq!(track(session, T1).volume_db, -6.0);
    assert!(session.undo());
    assert_eq!(track(session, T1).volume_db, 0.0);
}

#[test]
fn a_command_applied_during_a_transaction_is_applied_after_a_commit_that_pushes_nothing() {
    let mut fixture = Fixture::new("apply-in-tx-nochange");
    fixture.reset(1);
    let session = &mut fixture.session;
    assert!(session.begin_transaction());
    assert!(!session.apply(Command::SetMute {
        track: T1,
        on: true
    }));

    // ドラッグ自体は何も変えない (commit は false) が、保留したコマンドは適用する
    assert!(!session.commit_transaction());
    assert!(track(session, T1).mute);
    assert_eq!(session.history_len(), 1);
}

#[test]
fn discard_transaction_drops_the_draft_and_the_deferred_additions() {
    let mut fixture = Fixture::new("discard");
    fixture.reset(1);
    let source = fixture.source;
    let session = &mut fixture.session;
    let first = snapshot(session);

    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));
    session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source,
        name: "added".to_string(),
    });
    session.apply(Command::SetMute {
        track: T1,
        on: true,
    });
    session.discard_transaction();

    assert!(!session.in_transaction());
    assert_eq!(snapshot(session), first);
    assert_eq!(session.history_len(), 0);
    // 破棄の後は、新しいトランザクションを始められ、捨てた追加は適用されない
    assert!(session.begin_transaction());
    assert!(!session.commit_transaction());
    assert_eq!(track_names(session), ["t1"]);
    assert!(!track(session, T1).mute);
    assert_eq!(session.history_len(), 0);
}

#[test]
fn discard_transaction_and_reset_drop_the_events_of_additions_applied_by_commit() {
    let mut fixture = Fixture::new("deferred-events");
    fixture.reset(1);
    let source = fixture.source;
    let add = || Command::AddTrack {
        role: TrackRole::Karaoke,
        source,
        name: "added".to_string(),
    };

    // commit が保留の追加を適用すると、出来事が次の poll を待つ。 破棄はそれを捨てる
    assert!(fixture.session.begin_transaction());
    assert!(!fixture.session.apply(add()));
    assert!(!fixture.session.commit_transaction());
    assert_eq!(track_names(&fixture.session), ["t1", "added"]);
    fixture.session.discard_transaction();
    assert_eq!(fixture.session.poll(), vec![]);

    // ドキュメントの差し替え (テスト用の reset) も同じ
    assert!(fixture.session.begin_transaction());
    assert!(!fixture.session.apply(add()));
    assert!(!fixture.session.commit_transaction());
    fixture.reset(1);
    assert_eq!(fixture.session.poll(), vec![]);

    // 捨てなければ、出来事は次の poll が返す
    assert!(fixture.session.begin_transaction());
    assert!(!fixture.session.apply(add()));
    assert!(!fixture.session.commit_transaction());
    assert_eq!(
        fixture.session.poll(),
        vec![SessionEvent::TrackAdded(TrackId(2))]
    );
}

// ---- H12 の vox-core の部分 ----

#[test]
fn h12_undo_redo_do_nothing_during_a_transaction_and_a_load_is_applied_after_commit() {
    let tmp = TempDir::new("h12");
    let sine = tmp.write("sine.wav", &l1_wav());
    let second = tmp.write("second.wav", &wav_pcm16(1, 44100, &[1, 2, 3, 4]));
    let (hook, handles) = stopping_hook(Stage::Decode, 0.5);
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = CountingDecoder::halfway();
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);

    // トラック `sine` を 1 つ読み込む (履歴 1)
    session.start_load(TrackRole::CoverVocal, sine);
    let first_stop = stop_handle(&handles, 0);
    first_stop.wait_arrived();
    first_stop.release();
    wait_idle(&mut session);
    assert_eq!(track_names(&session), ["sine"]);
    assert_eq!(session.history_len(), 1);
    // 2 つ目の読み込みを始めて止めておく
    session.start_load(TrackRole::Karaoke, second);
    let second_stop = stop_handle(&handles, 1);
    second_stop.wait_arrived();

    // トランザクションの begin と update で `sine` の音量を -6.0 にする (commit しない)
    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));

    // (a) (b) Undo と Redo は何もしない
    assert!(!session.undo());
    assert!(!session.redo());
    assert!(session.in_transaction());
    assert_eq!(session.history_len(), 1);
    assert_eq!(track(&session, T1).volume_db, -6.0);

    // (c) 読み込みを完了させても、追加はまだ適用しない。 ソースは登録する
    second_stop.release();
    let events = wait_idle(&mut session);
    assert_eq!(events, vec![]);
    assert!(!session.has_running_jobs());
    assert!(session.jobs().is_empty());
    assert_eq!(session.document().tracks().len(), 1);
    assert_eq!(session.registry().len(), 2);
    assert_eq!(session.history_len(), 1);

    // (d) commit する。 履歴は、ドラッグの commit → トラックの追加の順
    assert!(session.commit_transaction());
    assert_eq!(track_names(&session), ["sine", "second"]);
    assert_eq!(session.history_len(), 3);
    assert_eq!(session.poll(), vec![SessionEvent::TrackAdded(TrackId(2))]);
    assert_eq!(session.poll(), vec![]);
    assert!(session.undo());
    assert_eq!(track_names(&session), ["sine"]);
    assert_eq!(track(&session, T1).volume_db, -6.0);
    assert!(session.undo());
    assert_eq!(track(&session, T1).volume_db, 0.0);
    assert_eq!(session.history_len(), 1);
}

#[test]
fn loads_completed_during_a_transaction_are_applied_in_completion_order_after_commit() {
    let tmp = TempDir::new("h12-order");
    let base = tmp.write("base.wav", &l1_wav());
    let first = tmp.write("a.wav", &wav_pcm16(1, 44100, &[1, 2, 3, 4]));
    let second = tmp.write("b.wav", &wav_pcm16(1, 44100, &[5, 6, 7, 8]));
    let (hook, handles) = stopping_hook(Stage::Decode, 0.5);
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = CountingDecoder::halfway();
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);
    session.start_load(TrackRole::CoverVocal, base);
    let base_stop = stop_handle(&handles, 0);
    base_stop.wait_arrived();
    base_stop.release();
    wait_idle(&mut session);
    assert_eq!(session.history_len(), 1);

    // a、b の順に始め、b、a の順に完了させる
    session.start_load(TrackRole::Karaoke, first);
    session.start_load(TrackRole::OriginalMix, second);
    let a_stop = stop_handle(&handles, 1);
    let b_stop = stop_handle(&handles, 2);
    a_stop.wait_arrived();
    b_stop.wait_arrived();
    assert!(session.begin_transaction());
    session.update_transaction(set_volume(T1, -6.0));

    b_stop.release();
    let mut events = poll_until_jobs(&mut session, 1);
    a_stop.release();
    events.extend(poll_until_jobs(&mut session, 0));
    assert_eq!(events, vec![]);
    assert_eq!(track_names(&session), ["base"]);

    assert!(session.commit_transaction());
    assert_eq!(track_names(&session), ["base", "b", "a"]);
    assert_eq!(track_ids(&session), [1, 2, 3]);
    assert_eq!(session.history_len(), 4);
    assert_eq!(
        session.poll(),
        vec![
            SessionEvent::TrackAdded(TrackId(2)),
            SessionEvent::TrackAdded(TrackId(3)),
        ]
    );
    // 追加は 1 つずつ履歴になる
    assert!(session.undo());
    assert_eq!(track_names(&session), ["base", "b"]);
    assert!(session.undo());
    assert_eq!(track_names(&session), ["base"]);
    assert_eq!(track(&session, T1).volume_db, -6.0);
}
