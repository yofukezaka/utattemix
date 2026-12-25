//! 歌い出しの探索のジョブ、移動、候補 (f135) のテスト。 境の値は差し込んだ計算で、音からの確かめは本物の計算で行う。
//! 期待値は literal。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use vox_analysis::AnalyzedNote;
use vox_model::{
    AnalysisFrames, Cents, FrameClass, FrameCount, FrameOffset, NoteId, OutputSpan, SourceFrame,
    SourceRange, TrackFrame,
};

use vox_testkit::{
    AccompanimentSpec, HatDivision, SynthNote, accompaniment, note_sequence, wav_f32, wav_pcm16,
};

use crate::test_estimator::{AlignerCall, GatedVocalAligner};
use crate::test_support::{TempDir, WAIT_LIMIT, config, key_of, wait_idle};
use crate::vocal_alignment::{AlignmentInput, AlignmentStart};
use crate::vocal_alignment_job::{BuiltinVocalAligner, VocalAligner, VocalAlignmentJob};
use crate::{
    AlignmentOutcome, AlignmentPeak, AlignmentSearch, AnalysisFailure, AnalysisProgress, Command,
    JobKind, KeyChoice, KeyMode, NoAlignment, ReportOutcome, Seconds, Session, SessionConfig,
    SessionEvent, ShiftRange, SourceHash, TrackId, TrackKey, TrackRole, VocalAlignment,
    VocalPosition, VocalPositionKind,
};

// ---- 決めた結果 ----

fn peak(shift: f64) -> AlignmentPeak {
    AlignmentPeak {
        shift: Seconds(shift),
        fit: 10.0,
    }
}

fn found(best: f64, others: &[f64]) -> AlignmentSearch {
    AlignmentSearch::Found {
        best: peak(best),
        others: others.iter().map(|&shift| peak(shift)).collect(),
    }
}

fn not_found() -> AlignmentSearch {
    AlignmentSearch::NotFound(NoAlignment::NoPeak)
}

fn moved(shift: f64) -> ReportOutcome {
    ReportOutcome::Moved {
        shift: Seconds(shift),
    }
}

// ---- 治具 ----

/// 既定の解析の音符 (秒)。 有声の区間も同じ。
const NOTES: [(f64, f64); 3] = [(1.0, 1.5), (2.0, 2.5), (3.0, 3.5)];

/// 解析を自動で始めず、歌い出しの探索を止める計算を差し込んだセッション。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
struct Fixture {
    session: Session,
    gate: Arc<GatedVocalAligner>,
    tmp: TempDir,
}

impl Fixture {
    /// 0.12 秒後ろを最良の位置として返す探索。
    fn new() -> Fixture {
        Fixture::with(|_| {})
    }

    fn with(edit: impl FnOnce(&mut SessionConfig)) -> Fixture {
        let tmp = TempDir::new("vocal-alignment");
        let gate = GatedVocalAligner::new(found(0.12, &[]));
        let mut session_config = config(tmp.cache_dir());
        session_config.vocal_aligner = Some(gate.clone());
        edit(&mut session_config);
        let mut session = Session::new(session_config);
        session.wait_audio_idle();
        Fixture { session, gate, tmp }
    }

    /// `bytes` を `name` で書いて読み込み、`TrackAdded` を返すまで `poll` する。 ほかのジョブ (止めた探索) は待たない。
    fn load(&mut self, role: TrackRole, name: &str, bytes: &[u8]) -> TrackId {
        let path = self.tmp.write(name, bytes);
        self.session.start_load(role, path);
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            for event in self.session.poll() {
                if let SessionEvent::TrackAdded(id) = event {
                    return id;
                }
            }
            assert!(Instant::now() < deadline, "読み込みが終わらない");
            std::thread::yield_now();
        }
    }

    /// 48000 Hz のカラオケ `karaoke` (0.1 秒)。 `value` が違えば、音源が違う。
    fn karaoke(&mut self, value: i16) -> TrackId {
        let name = format!("karaoke{value}.wav");
        self.load(
            TrackRole::Karaoke,
            &name,
            &wav_pcm16(1, 48000, &[value; 4800]),
        )
    }

    /// 5 秒のボーカルを読み込むだけ (解析しない)。
    fn unanalyzed_vocal(&mut self, name: &str, value: i16, sample_rate: u32) -> TrackId {
        let samples = vec![value; sample_rate as usize * 5];
        let file = format!("{name}.wav");
        self.load(
            TrackRole::CoverVocal,
            &file,
            &wav_pcm16(1, sample_rate, &samples),
        )
    }

    /// 5 秒のボーカル `name` を読み込み、音符と有声の区間が `NOTES` の解析結果を入れる。
    fn vocal(&mut self, name: &str, value: i16) -> TrackId {
        let id = self.unanalyzed_vocal(name, value, 48000);
        self.analyze(id, &NOTES, &NOTES);
        id
    }

    /// トラック `id` に、音符 `notes` (秒)、有声の区間 `runs` (秒) の解析結果を入れる。
    fn analyze(&mut self, id: TrackId, notes: &[(f64, f64)], runs: &[(f64, f64)]) {
        let source = self.source_of(id);
        let sample_rate = self.session.registry().get(&source).unwrap().sample_rate;
        let frames = self
            .session
            .insert_analysis_frames(frames_of(sample_rate, runs));
        let at = |seconds: f64| SourceFrame((seconds * f64::from(sample_rate)).round() as u64);
        let notes = notes
            .iter()
            .map(|&(start, end)| AnalyzedNote {
                src: SourceRange {
                    start: at(start),
                    end: at(end),
                },
                center: Cents(6000.0),
                confidence: 1.0,
                tags: BTreeSet::new(),
            })
            .collect();
        self.apply(Command::ApplyAnalysis {
            track: id,
            source,
            frames,
            notes,
        });
    }

    fn apply(&mut self, cmd: Command) {
        assert!(self.session.apply(cmd.clone()), "適用できる: {cmd:?}");
    }

    fn set_offset(&mut self, track: TrackId, samples: i64) {
        self.apply(Command::SetOffset {
            track,
            samples: FrameOffset(samples),
        });
    }

    fn source_of(&self, id: TrackId) -> SourceHash {
        self.track(id).source
    }

    fn track(&self, id: TrackId) -> vox_model::Track {
        let document = self.session.committed_document();
        let found = document.tracks().iter().find(|track| track.id == id);
        (**found.expect("トラックがある")).clone()
    }

    fn offset(&self, id: TrackId) -> i64 {
        self.track(id).offset.0
    }

    /// ユーザーの探索を始める。
    fn start(&mut self, id: TrackId) {
        assert!(
            self.session.start_vocal_alignment(id).is_some(),
            "探索を始められる"
        );
    }

    /// 探索を始め、放して、終わるまで待つ。
    fn search(&mut self, id: TrackId) -> Vec<SessionEvent> {
        self.start(id);
        self.release_and_wait()
    }

    fn release_and_wait(&mut self) -> Vec<SessionEvent> {
        self.gate.release();
        wait_idle(&mut self.session)
    }

    /// 結果の行の (トラック、中身)。
    fn reports(&self) -> Vec<(TrackId, ReportOutcome)> {
        self.session
            .alignment_reports()
            .iter()
            .map(|report| (report.track, report.outcome))
            .collect()
    }

    /// 保持している結果 (今の使うカラオケと違うものも)。
    fn stored(&self, id: TrackId, source: SourceHash) -> Option<VocalAlignment> {
        self.session.stored_vocal_alignment(id, source).cloned()
    }

    fn positions(&self, id: TrackId) -> Vec<VocalPosition> {
        self.session.vocal_positions(id)
    }

    /// 編集を保存し、新しいキャッシュのセッションで開き直す。 その間に `edit` でファイルを変えられる。
    fn reopened(mut self, edit: impl FnOnce(&Path)) -> Fixture {
        let dir = self.tmp.path().join("song.voxproj");
        let base = self.tmp.path().to_path_buf();
        assert!(self.session.save_project(
            dir.clone(),
            crate::ViewSettings::default(),
            base,
            false
        ));
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session.is_saving() {
            self.session.poll();
            assert!(Instant::now() < deadline, "保存が終わらない");
            std::thread::yield_now();
        }
        edit(self.tmp.path());
        let gate = GatedVocalAligner::new(found(0.12, &[]));
        let mut session_config = config(self.tmp.path().join("cache2"));
        session_config.vocal_aligner = Some(gate.clone());
        let mut session = Session::new(session_config);
        session.wait_audio_idle();
        assert!(session.open_project(dir).is_some());
        while session.is_opening() {
            session.poll();
            assert!(Instant::now() < deadline, "開けない");
            std::thread::yield_now();
        }
        Fixture {
            session,
            gate,
            tmp: self.tmp,
        }
    }
}

/// フレームの間隔が 10 ms で、`runs` (秒) だけが有声の、5 秒の解析のフレームの値。
fn frames_of(sample_rate: u32, runs: &[(f64, f64)]) -> AnalysisFrames {
    let mut f0 = vec![None; 500];
    for &(start, end) in runs {
        let (start, end) = ((start * 100.0).round(), (end * 100.0).round());
        f0[start as usize..end as usize].fill(Some(Cents(6000.0)));
    }
    let class = f0
        .iter()
        .map(|value| match value {
            Some(_) => FrameClass::Voiced,
            None => FrameClass::Silence,
        })
        .collect();
    let probability = f0
        .iter()
        .map(|value| if value.is_some() { 1.0 } else { 0.0 })
        .collect();
    AnalysisFrames::new(
        sample_rate,
        sample_rate / 100,
        1,
        f0,
        vec![None; 500],
        probability,
        vec![-20.0; 500],
        class,
    )
    .expect("フレームの値を作れる")
}

fn assert_seconds(actual: &[Seconds], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual.0 - expected).abs() < 1e-9,
            "{actual:?} != {expected}"
        );
    }
}

/// カラオケと解析の済んだボーカル 1 つ。
fn karaoke_and_vocal() -> (Fixture, TrackId, TrackId) {
    let mut fx = Fixture::new();
    let karaoke = fx.karaoke(100);
    let vocal = fx.vocal("v", 1);
    (fx, karaoke, vocal)
}

// ---- R4: 探索の入力と、変える値 ----

#[test]
fn r4_the_search_gets_the_audible_starts_and_only_the_offset_changes() {
    let mut fx = Fixture::new();
    let karaoke = fx.karaoke(100);
    let vocal = fx.unanalyzed_vocal("v", 1, 48000);
    // 0.2 秒の区間は音符のない有声の区間、3.2 秒は無音にする音符の範囲の中で始まる区間
    fx.analyze(
        vocal,
        &[(1.0, 1.5), (2.0, 2.5), (3.0, 3.5)],
        &[(0.2, 0.3), (1.0, 1.5), (2.0, 2.5), (3.0, 3.1), (3.2, 3.5)],
    );
    // 2 つ目の音符の開始を 2.25 秒に、長さを 0.5 秒にする
    fx.apply(Command::SetNoteTimings {
        track: vocal,
        timings: vec![(
            NoteId(2),
            OutputSpan {
                start: TrackFrame(108_000),
                len: FrameCount(24_000),
            },
        )],
    });
    fx.apply(Command::SetNotesMuted {
        track: vocal,
        notes: vec![NoteId(3)],
        muted: true,
    });
    fx.apply(Command::SetKey {
        key: Some(key_of(0, KeyMode::Major)),
    });
    fx.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new(),
    });
    fx.apply(Command::SetTrackKey {
        track: vocal,
        key: TrackKey::Own(KeyChoice::Key(key_of(2, KeyMode::Minor))),
    });
    // カラオケは 0.2 秒前、ボーカルは 0.1 秒後ろ
    fx.set_offset(karaoke, -9600);
    fx.set_offset(vocal, 4800);
    let before = fx.session.committed_document().clone();
    let history_len = fx.session.history_len();

    let events = fx.search(vocal);

    assert_eq!(events, Vec::<SessionEvent>::new());
    let calls: Vec<AlignerCall> = fx.gate.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].sample_rate, 48000);
    assert_eq!(calls[0].pcm_len, 4800);
    assert_eq!(calls[0].range, ShiftRange::FULL);
    // 出力時刻 + 0.1 (ボーカル) + 0.2 (カラオケ)
    assert_seconds(&calls[0].note_starts, &[1.3, 2.55]);
    assert_seconds(&calls[0].voiced_starts, &[0.5, 1.3, 2.55]);

    // 元の位置は 0.3 秒、最良は 0.42 秒。 開始位置は −0.2 + 0.42 = 0.22 秒
    assert_eq!(fx.offset(vocal), 10_560);
    assert_eq!(fx.session.history_len(), history_len + 1);
    let after = fx.session.committed_document().clone();
    let mut restored = fx.track(vocal);
    restored.offset = FrameOffset(4800);
    let old_vocal = before.tracks().iter().find(|track| track.id == vocal);
    assert_eq!(restored, **old_vocal.unwrap());
    assert!(restored.offset_by_hand);
    assert_eq!(after.auto_pitch(), before.auto_pitch());
    assert!(before.auto_pitch().is_some());
    assert_eq!(after.key(), before.key());
    assert_eq!(fx.offset(karaoke), -9600);
}

#[test]
fn r4_the_move_is_one_history_entry_and_keeps_the_vocal_unmarked() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    let history_len = fx.session.history_len();

    fx.search(vocal);

    assert_eq!(fx.offset(vocal), 5760);
    assert!(!fx.track(vocal).offset_by_hand);
    assert_eq!(fx.session.history_len(), history_len + 1);
    assert!(fx.session.undo());
    assert_eq!(fx.offset(vocal), 0);
}

#[test]
fn the_command_changes_only_the_offset_within_the_limit_and_checks_the_source() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    let source = fx.source_of(vocal);
    let command = |source, samples| Command::AlignVocalOffset {
        track: vocal,
        source,
        offset: FrameOffset(samples),
    };

    assert!(!fx.session.apply(command(SourceHash([7; 32]), 480)));
    assert!(!fx.session.apply(command(source, 0)));
    assert_eq!(fx.offset(vocal), 0);
    fx.apply(command(source, 480));
    assert_eq!(fx.offset(vocal), 480);
    assert!(!fx.track(vocal).offset_by_hand);
    fx.apply(command(source, 172_900_000));
    assert_eq!(fx.offset(vocal), 172_800_000);
    assert!(!fx.track(vocal).offset_by_hand);
}

// ---- R5・R6: 30 ms の境と丸め ----

#[test]
fn r5_a_shift_of_thirty_milliseconds_or_more_moves() {
    for (shift, samples) in [(0.030, 1440), (-0.030, -1440), (0.12, 5760), (-0.2, -9600)] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.gate.set_result(found(shift, &[]));
        let history_len = fx.session.history_len();

        fx.search(vocal);

        assert_eq!(fx.offset(vocal), samples, "{shift}");
        assert_eq!(fx.session.history_len(), history_len + 1, "{shift}");
        assert_eq!(fx.reports(), vec![(vocal, moved(shift))], "{shift}");
        assert_eq!(fx.session.alignment_reports()[0].track_name, "v");
    }
}

#[test]
fn r5_thirty_milliseconds_still_move_when_the_original_position_is_not_zero() {
    // 0.4 + 0.030 − 0.4 は、f64 では 0.030 より僅かに小さい
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.set_offset(vocal, 19_200);
    fx.gate.set_result(found(0.030, &[]));

    fx.search(vocal);

    assert_eq!(fx.offset(vocal), 20_640);
    assert_eq!(fx.reports(), vec![(vocal, moved(0.030))]);
    let kinds: Vec<_> = fx.positions(vocal).iter().map(|p| p.kind).collect();
    assert_eq!(
        kinds,
        vec![VocalPositionKind::Original, VocalPositionKind::Best]
    );
}

#[test]
fn r6_a_smaller_shift_changes_neither_the_position_nor_the_history() {
    for shift in [0.0299, -0.0299, 0.0] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.gate.set_result(found(shift, &[]));
        let history_len = fx.session.history_len();

        fx.search(vocal);

        assert_eq!(fx.offset(vocal), 0, "{shift}");
        assert_eq!(fx.session.history_len(), history_len, "{shift}");
        assert_eq!(
            fx.reports(),
            vec![(vocal, ReportOutcome::InPlace)],
            "{shift}"
        );
        let result = fx.session.vocal_alignment(vocal).expect("結果が残る");
        assert_eq!(
            result.outcome,
            AlignmentOutcome::Found {
                best: Seconds(shift),
                others: Vec::new()
            },
            "{shift}"
        );
    }
}

#[test]
fn r6_the_new_offset_is_rounded_to_a_frame_of_the_vocal_rate() {
    let mut fx = Fixture::new();
    fx.karaoke(100);
    let vocal = fx.unanalyzed_vocal("v", 1, 44100);
    fx.analyze(vocal, &NOTES, &NOTES);
    fx.gate.set_result(found(0.0301, &[]));

    fx.search(vocal);

    // 0.0301 × 44100 = 1327.41
    assert_eq!(fx.offset(vocal), 1327);
    let result = fx.session.vocal_alignment(vocal).expect("結果が残る");
    assert_eq!(
        result.outcome,
        AlignmentOutcome::Found {
            best: Seconds(0.0301),
            others: Vec::new()
        }
    );
}

#[test]
fn the_result_keeps_the_karaoke_and_the_positions_relative_to_it() {
    let (mut fx, karaoke, vocal) = karaoke_and_vocal();
    fx.set_offset(karaoke, -9600);
    fx.set_offset(vocal, 4800);
    fx.gate.set_result(found(0.1, &[-0.2, 0.25]));

    fx.search(vocal);

    let result = fx.session.vocal_alignment(vocal).cloned();
    let result = result.expect("結果が残る");
    assert_eq!(result.track, vocal);
    assert_eq!(result.source, fx.source_of(vocal));
    assert_eq!(result.karaoke, karaoke);
    assert_eq!(result.karaoke_source, fx.source_of(karaoke));
    assert_seconds(&[result.original], &[0.3]);
    let AlignmentOutcome::Found { best, others } = result.outcome else {
        panic!("合う位置がある");
    };
    assert_seconds(&[best], &[0.4]);
    assert_seconds(&others, &[0.1, 0.55]);
}

#[test]
fn a_44100_hz_vocal_and_a_48000_hz_karaoke_with_an_offset_use_each_rate() {
    let mut fx = Fixture::new();
    let karaoke = fx.karaoke(100);
    let vocal = fx.unanalyzed_vocal("v", 1, 44100);
    fx.analyze(vocal, &NOTES, &NOTES);
    // カラオケは 0.2 秒前 (48000 Hz)、ボーカルは 0.1 秒後ろ (44100 Hz)
    fx.set_offset(karaoke, -9600);
    fx.set_offset(vocal, 4410);
    fx.gate.set_result(found(0.12, &[-0.09]));

    fx.search(vocal);

    let calls = fx.gate.calls();
    assert_eq!(calls[0].sample_rate, 48000);
    // 出力時刻 + 0.1 (ボーカル) + 0.2 (カラオケ)
    assert_seconds(&calls[0].note_starts, &[1.3, 2.3, 3.3]);
    assert_seconds(&calls[0].voiced_starts, &[1.3, 2.3, 3.3]);
    // 元の位置は 0.3 秒、最良は 0.42 秒。 開始位置は (−0.2 + 0.42) × 44100
    assert_eq!(fx.offset(vocal), 9702);
    let offsets: Vec<i64> = fx.positions(vocal).iter().map(|p| p.offset.0).collect();
    assert_eq!(offsets, vec![4410, 9702, 441]);
}

// ---- R7: 合う位置がない ----

#[test]
fn r7_not_found_changes_nothing_and_keeps_the_result() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.gate.set_result(not_found());
    let history_len = fx.session.history_len();

    let events = fx.search(vocal);

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.offset(vocal), 0);
    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(fx.reports(), vec![(vocal, ReportOutcome::NotFound)]);
    let result = fx.session.vocal_alignment(vocal).expect("結果が残る");
    assert_eq!(result.outcome, AlignmentOutcome::NotFound);
    assert_eq!(result.original, Seconds(0.0));
    assert_eq!(fx.positions(vocal), Vec::new());
}

// ---- R8: 並べる位置 ----

fn position(kind: VocalPositionKind, shift: f64, offset: i64, current: bool) -> VocalPosition {
    VocalPosition {
        kind,
        shift: Seconds(shift),
        offset: FrameOffset(offset),
        selectable: true,
        current,
    }
}

#[test]
fn r8_the_positions_are_the_original_the_best_and_the_others_over_thirty_milliseconds() {
    use VocalPositionKind::{Best, Original, Other};
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.gate.set_result(found(0.12, &[0.02, -0.09]));

    fx.search(vocal);

    assert_eq!(
        fx.positions(vocal),
        vec![
            position(Original, 0.0, 0, false),
            position(Best, 0.12, 5760, true),
            position(Other, -0.09, -4320, false),
        ]
    );
}

#[test]
fn r8_a_best_position_within_thirty_milliseconds_is_not_listed() {
    use VocalPositionKind::{Original, Other};
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.gate.set_result(found(0.02, &[0.1]));

    fx.search(vocal);

    assert_eq!(
        fx.positions(vocal),
        vec![
            position(Original, 0.0, 0, true),
            position(Other, 0.1, 4800, false),
        ]
    );
}

#[test]
fn r8_zero_one_and_two_others_are_listed_after_the_best() {
    for (others, count) in [(&[][..], 2), (&[0.2][..], 3), (&[0.2, -0.1][..], 4)] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.gate.set_result(found(0.12, others));

        fx.search(vocal);

        let shifts: Vec<Seconds> = fx.positions(vocal).iter().map(|p| p.shift).collect();
        assert_eq!(shifts.len(), count, "{others:?}");
        assert_eq!(shifts[0], Seconds(0.0));
        assert_eq!(shifts[1], Seconds(0.12));
        for (shift, other) in shifts[2..].iter().zip(others) {
            assert_eq!(*shift, Seconds(*other));
        }
    }
}

#[test]
fn r8_a_position_is_current_within_one_millisecond() {
    // 43 フレームは 0.896 ms、48 フレームは 1 ms、53 フレームは 1.104 ms
    for (samples, current) in [
        (5760, true),
        (5803, true),
        (5717, true),
        (5813, false),
        (5707, false),
    ] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.search(vocal);
        if samples != 5760 {
            fx.set_offset(vocal, samples);
        }

        let best = fx.positions(vocal)[1];

        assert_eq!(best.current, current, "{samples}");
    }
}

#[test]
fn r8_choosing_a_position_marks_the_vocal_and_one_undo_takes_it_back() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.gate.set_result(found(0.12, &[-0.09]));
    fx.search(vocal);
    let result = fx.session.vocal_alignment(vocal).cloned();
    let history_len = fx.session.history_len();
    let other = fx.positions(vocal)[2];

    fx.apply(Command::SetOffset {
        track: vocal,
        samples: other.offset,
    });

    assert_eq!(fx.offset(vocal), -4320);
    assert!(fx.track(vocal).offset_by_hand);
    assert!(fx.positions(vocal)[2].current);
    assert_eq!(fx.session.history_len(), history_len + 1);
    assert_eq!(fx.session.vocal_alignment(vocal).cloned(), result);
    assert!(fx.session.undo());
    assert_eq!(fx.offset(vocal), 5760);
}

#[test]
fn r8_positions_keep_the_relation_after_the_karaoke_moves() {
    let (mut fx, karaoke, vocal) = karaoke_and_vocal();
    fx.gate.set_result(found(0.12, &[-0.09]));
    fx.search(vocal);

    fx.set_offset(karaoke, 4800);

    let positions = fx.positions(vocal);
    let offsets: Vec<i64> = positions.iter().map(|p| p.offset.0).collect();
    assert_eq!(offsets, vec![4800, 10_560, 480]);
    assert!(positions.iter().all(|p| !p.current), "{positions:?}");
    fx.set_offset(vocal, positions[1].offset.0);
    assert!(fx.positions(vocal)[1].current);
}

#[test]
fn r8_a_position_beyond_the_offset_limit_is_not_selectable() {
    let (mut fx, karaoke, vocal) = karaoke_and_vocal();
    fx.gate.set_result(found(0.12, &[-0.09]));
    fx.search(vocal);

    fx.set_offset(karaoke, 172_800_000);

    let positions = fx.positions(vocal);
    let listed: Vec<(i64, bool)> = positions
        .iter()
        .map(|p| (p.offset.0, p.selectable))
        .collect();
    assert_eq!(
        listed,
        vec![
            (172_800_000, true),
            (172_805_760, false),
            (172_795_680, true),
        ]
    );
}

// ---- 結果を出すカラオケ ----

#[test]
fn a_result_of_another_karaoke_is_not_shown() {
    let (mut fx, karaoke, vocal) = karaoke_and_vocal();
    fx.search(vocal);
    assert!(fx.session.vocal_alignment(vocal).is_some());
    let source = fx.source_of(vocal);

    fx.apply(Command::RemoveTrack { track: karaoke });
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert_eq!(fx.positions(vocal), Vec::new());

    let other = fx.karaoke(200);
    assert_ne!(other, karaoke);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert!(fx.stored(vocal, source).is_some());
}

#[test]
fn a_result_of_another_karaoke_with_the_same_track_id_is_not_shown() {
    let mut fx = Fixture::new();
    let vocal = fx.vocal("v", 1);
    let karaoke = fx.karaoke(100);
    fx.search(vocal);
    assert!(fx.session.undo(), "移動を戻す");
    assert!(fx.session.undo(), "カラオケの読み込みを戻す");

    let other = fx.karaoke(200);

    assert_eq!(other, karaoke);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
}

// ---- R10: ユーザーが始める探索 ----

#[test]
fn r10_the_user_search_moves_a_hand_set_vocal_and_keeps_the_mark() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.set_offset(vocal, 4800);

    fx.search(vocal);

    assert_eq!(fx.offset(vocal), 10_560);
    assert!(fx.track(vocal).offset_by_hand);
    let result = fx.session.vocal_alignment(vocal).expect("結果が残る");
    assert_eq!(result.original, Seconds(0.1));
}

#[test]
fn r10_a_second_search_takes_the_current_position_as_the_original() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.search(vocal);
    fx.gate.set_result(found(-0.05, &[]));

    fx.search(vocal);

    let result = fx.session.vocal_alignment(vocal).expect("結果が残る");
    assert_eq!(result.original, Seconds(0.12));
    assert_eq!(fx.offset(vocal), 3360);
}

#[test]
fn r10_the_search_cannot_start_without_a_karaoke_or_an_analysis() {
    let mut fx = Fixture::new();
    let vocal = fx.vocal("v", 1);
    assert!(!fx.session.can_start_vocal_alignment(vocal));
    assert_eq!(fx.session.start_vocal_alignment(vocal), None);

    let karaoke = fx.karaoke(100);
    let raw = fx.unanalyzed_vocal("raw", 2, 48000);

    assert!(fx.session.can_start_vocal_alignment(vocal));
    for track in [karaoke, raw, TrackId(99)] {
        assert!(!fx.session.can_start_vocal_alignment(track), "{track:?}");
        assert_eq!(fx.session.start_vocal_alignment(track), None, "{track:?}");
    }
    assert!(fx.session.jobs().is_empty());
}

#[test]
fn r10_the_search_cannot_start_while_one_is_running_for_the_track() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    let second = fx.vocal("w", 2);
    fx.start(vocal);

    assert!(!fx.session.can_start_vocal_alignment(vocal));
    assert_eq!(fx.session.start_vocal_alignment(vocal), None);
    assert!(fx.session.can_start_vocal_alignment(second));
    fx.release_and_wait();
    assert!(fx.session.can_start_vocal_alignment(vocal));
}

#[test]
fn r10_a_missing_karaoke_cannot_be_searched() {
    let (fx, _, vocal) = karaoke_and_vocal();

    let fx = fx.reopened(|folder| {
        std::fs::remove_file(folder.join("karaoke100.wav")).unwrap();
    });

    assert!(fx.track(vocal).analysis.is_some());
    assert!(!fx.session.can_start_vocal_alignment(vocal));
}

#[test]
fn r10_a_missing_vocal_source_can_still_be_searched() {
    let (fx, _, vocal) = karaoke_and_vocal();

    let mut fx = fx.reopened(|folder| {
        std::fs::remove_file(folder.join("v.wav")).unwrap();
    });
    assert!(fx.session.registry().pcm(&fx.source_of(vocal)).is_none());

    fx.search(vocal);

    assert_eq!(fx.offset(vocal), 5760);
}

#[test]
fn r10_the_range_narrows_near_the_offset_limit() {
    // 3599.9 秒。 後ろへは 0.1 秒だけ動かせる
    for (samples, earliest, latest) in [(172_795_200, -0.3, 0.1), (-172_795_200, -0.1, 0.3)] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.set_offset(vocal, samples);
        fx.gate.set_result(not_found());

        fx.search(vocal);

        let range = fx.gate.calls()[0].range;
        assert_seconds(&[range.earliest, range.latest], &[earliest, latest]);
    }
}

#[test]
fn the_job_row_names_the_vocal_and_shows_its_percent() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    assert_eq!(fx.session.vocal_alignment_percent(vocal), None);
    fx.start(vocal);

    assert_eq!(fx.session.vocal_alignment_percent(vocal), Some(0));
    fx.gate.wait_entered(1);
    fx.gate.report(0.5);

    assert_eq!(fx.session.vocal_alignment_percent(vocal), Some(50));
    let jobs = fx.session.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].kind, JobKind::AlignVocal);
    assert_eq!(jobs[0].file_name, "v");
    assert_eq!(jobs[0].percent, 50);
    fx.release_and_wait();
    assert_eq!(fx.session.vocal_alignment_percent(vocal), None);
}

// ---- R9・R16: 適用の条件 ----

/// 探索の間に `change` を行い、放して終わるまで待つ。 何も動かず、結果も行も残らないことを確かめる。
fn assert_dropped(name: &str, mut fx: Fixture, vocal: TrackId, change: impl FnOnce(&mut Fixture)) {
    let source = fx.source_of(vocal);
    fx.start(vocal);
    fx.gate.wait_entered(1);
    change(&mut fx);
    let document = fx.session.committed_document().clone();
    let history_len = fx.session.history_len();

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new(), "{name}");
    assert!(
        Arc::ptr_eq(&document, fx.session.committed_document()),
        "{name}: 版が変わらない"
    );
    assert_eq!(fx.session.history_len(), history_len, "{name}");
    assert_eq!(fx.stored(vocal, source), None, "{name}");
    assert_eq!(fx.reports(), Vec::new(), "{name}");
}

#[test]
fn r16_the_result_is_dropped_when_the_tracks_changed_during_the_search() {
    let (fx, _, vocal) = karaoke_and_vocal();
    assert_dropped("ボーカルを動かす", fx, vocal, |fx| {
        fx.set_offset(vocal, 480);
    });

    let (fx, karaoke, vocal) = karaoke_and_vocal();
    assert_dropped("カラオケを動かす", fx, vocal, |fx| {
        fx.set_offset(karaoke, 480);
    });

    let (fx, _, vocal) = karaoke_and_vocal();
    assert_dropped("ボーカルを消す", fx, vocal, |fx| {
        fx.apply(Command::RemoveTrack { track: vocal });
    });

    let (fx, karaoke, vocal) = karaoke_and_vocal();
    assert_dropped("カラオケを消す", fx, vocal, |fx| {
        fx.apply(Command::RemoveTrack { track: karaoke });
    });

    let (fx, _, vocal) = karaoke_and_vocal();
    assert_dropped("ボーカルの読み込みを戻す", fx, vocal, |fx| {
        assert!(fx.session.undo(), "解析の反映を戻す");
        assert!(fx.session.undo(), "読み込みを戻す");
    });

    let mut fx = Fixture::new();
    let vocal = fx.vocal("v", 1);
    fx.karaoke(100);
    assert_dropped("カラオケの読み込みを戻す", fx, vocal, |fx| {
        assert!(fx.session.undo());
    });

    let (fx, karaoke, vocal) = karaoke_and_vocal();
    assert_dropped("別のカラオケに替える", fx, vocal, |fx| {
        fx.apply(Command::RemoveTrack { track: karaoke });
        fx.karaoke(200);
    });

    let mut fx = Fixture::new();
    let vocal = fx.vocal("v", 1);
    fx.karaoke(100);
    assert_dropped("同じ識別子の別のカラオケ", fx, vocal, |fx| {
        assert!(fx.session.undo());
        fx.karaoke(200);
    });
}

#[test]
fn r16_the_result_is_dropped_when_the_project_is_replaced() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.start(vocal);
    fx.gate.wait_entered(1);

    assert!(fx.session.new_project());

    // 放さなくても、差し替えのキャンセルで止まる
    let events = wait_idle(&mut fx.session);
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert!(fx.session.committed_document().tracks().is_empty());
    assert_eq!(fx.session.history_len(), 0);
    assert_eq!(fx.reports(), Vec::new());
}

#[test]
fn r16_cancelling_leaves_nothing() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    let source = fx.source_of(vocal);
    let history_len = fx.session.history_len();
    let job = fx.session.start_vocal_alignment(vocal);
    assert!(job.is_some(), "探索を始められる");
    fx.gate.wait_entered(1);

    fx.session.cancel_job(job.unwrap());

    assert_eq!(fx.session.vocal_alignment_percent(vocal), None);
    assert!(fx.session.can_start_vocal_alignment(vocal));
    let events = wait_idle(&mut fx.session);
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.offset(vocal), 0);
    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(fx.stored(vocal, source), None);
    assert_eq!(fx.reports(), Vec::new());
}

#[test]
fn r9_only_an_automatic_search_is_dropped_by_a_hand_mark() {
    for (automatic, samples) in [(true, 0), (false, 5760)] {
        let (mut fx, karaoke, vocal) = karaoke_and_vocal();
        assert!(
            fx.session
                .start_vocal_alignment_as(vocal, automatic)
                .is_some()
        );
        fx.gate.wait_entered(1);
        // カラオケを動かして戻すと、開始位置はそのままで、ボーカルに手の印が付く
        fx.set_offset(karaoke, 480);
        fx.set_offset(karaoke, 0);
        assert!(fx.track(vocal).offset_by_hand);

        fx.release_and_wait();

        assert_eq!(fx.offset(vocal), samples, "automatic: {automatic}");
        assert_eq!(
            fx.session.vocal_alignment(vocal).is_some(),
            !automatic,
            "automatic: {automatic}"
        );
    }
}

/// 探索を始め、ドラッグの間に終わらせる。
fn finished_during_a_drag() -> (Fixture, TrackId, TrackId) {
    let (mut fx, karaoke, vocal) = karaoke_and_vocal();
    fx.start(vocal);
    fx.gate.wait_entered(1);
    assert!(fx.session.begin_transaction());

    fx.release_and_wait();

    assert_eq!(fx.session.vocal_alignment_percent(vocal), Some(100));
    assert!(!fx.session.can_start_vocal_alignment(vocal));
    assert_eq!(fx.offset(vocal), 0);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert_eq!(fx.reports(), Vec::new());
    (fx, karaoke, vocal)
}

#[test]
fn r16_a_result_during_a_drag_is_applied_after_the_commit() {
    let (mut fx, karaoke, vocal) = finished_during_a_drag();
    let history_len = fx.session.history_len();
    fx.session.update_transaction(Command::SetVolume {
        track: karaoke,
        db: -6.0,
    });

    assert!(fx.session.commit_transaction());

    assert_eq!(fx.offset(vocal), 5760);
    assert_eq!(fx.session.history_len(), history_len + 2);
    assert_eq!(fx.reports(), vec![(vocal, moved(0.12))]);
    assert!(fx.session.vocal_alignment(vocal).is_some());
    assert_eq!(fx.session.vocal_alignment_percent(vocal), None);
}

#[test]
fn r16_a_result_during_a_drag_that_moved_the_vocal_is_dropped() {
    let (mut fx, _, vocal) = finished_during_a_drag();
    fx.session.update_transaction(Command::SetOffset {
        track: vocal,
        samples: FrameOffset(480),
    });

    assert!(fx.session.commit_transaction());

    assert_eq!(fx.offset(vocal), 480);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert_eq!(fx.reports(), Vec::new());
    assert_eq!(fx.session.vocal_alignment_percent(vocal), None);
}

#[test]
fn r16_discarding_the_transaction_drops_the_held_result() {
    let (mut fx, _, vocal) = finished_during_a_drag();

    fx.session.discard_transaction();

    assert_eq!(fx.session.vocal_alignment_percent(vocal), None);
    assert!(fx.session.begin_transaction());
    fx.session.commit_transaction();
    assert_eq!(fx.offset(vocal), 0);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
}

#[test]
fn r16_held_commands_are_applied_before_the_held_result() {
    let (mut fx, _, vocal) = finished_during_a_drag();
    assert!(!fx.session.apply(Command::SetOffset {
        track: vocal,
        samples: FrameOffset(480),
    }));

    fx.session.commit_transaction();

    assert_eq!(fx.offset(vocal), 480);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert_eq!(fx.reports(), Vec::new());
}

// ---- R15: 結果の行 ----

#[test]
fn r15_the_reports_stay_in_the_order_of_finishing() {
    let (mut fx, _, first) = karaoke_and_vocal();
    let second = fx.vocal("w", 2);
    let history_len = fx.session.history_len();
    fx.start(first);
    fx.gate.wait_entered(1);
    fx.start(second);
    fx.gate.wait_entered(2);

    fx.gate.release_call(1);
    let deadline = Instant::now() + WAIT_LIMIT;
    while fx.session.alignment_reports().is_empty() {
        fx.session.poll();
        assert!(Instant::now() < deadline, "探索が終わらない");
        std::thread::yield_now();
    }
    fx.gate.release_call(0);
    wait_idle(&mut fx.session);

    assert_eq!(
        fx.reports(),
        vec![(second, moved(0.12)), (first, moved(0.12))]
    );
    assert_eq!(fx.offset(first), 5760);
    assert_eq!(fx.offset(second), 5760);
    assert_eq!(fx.session.history_len(), history_len + 2);
    assert!(fx.session.undo());
    assert_eq!((fx.offset(first), fx.offset(second)), (0, 5760));

    // 同じトラックの新しい結果は、その行を置き換える。 元に戻すと行が消えるので、もう一度両方を出す
    fx.search(second);
    fx.search(first);
    fx.gate.set_result(not_found());
    fx.search(second);
    assert_eq!(
        fx.reports(),
        vec![(second, ReportOutcome::NotFound), (first, moved(0.12))]
    );
}

#[test]
fn r15_user_edits_history_moves_and_replacement_clear_the_reports() {
    let (mut fx, karaoke, vocal) = karaoke_and_vocal();
    fx.gate.set_result(not_found());
    let shown = vec![(vocal, ReportOutcome::NotFound)];

    fx.search(vocal);
    // 版が変わらない操作では消えない
    assert!(!fx.session.apply(Command::SetVolume {
        track: karaoke,
        db: 0.0
    }));
    assert!(fx.session.begin_transaction());
    assert!(!fx.session.commit_transaction());
    assert_eq!(fx.reports(), shown);

    fx.apply(Command::SetVolume {
        track: karaoke,
        db: -6.0,
    });
    assert_eq!(fx.reports(), Vec::new(), "編集");

    fx.search(vocal);
    assert!(fx.session.undo());
    assert_eq!(fx.reports(), Vec::new(), "元に戻す");

    fx.search(vocal);
    assert_eq!(fx.reports(), shown);
    assert!(fx.session.redo());
    assert_eq!(fx.reports(), Vec::new(), "やり直す");

    fx.search(vocal);
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction(Command::SetVolume {
        track: karaoke,
        db: -3.0,
    });
    assert!(fx.session.commit_transaction());
    assert_eq!(fx.reports(), Vec::new(), "ドラッグの確定");

    fx.search(vocal);
    assert_eq!(fx.reports(), shown);
    assert!(fx.session.new_project());
    assert_eq!(fx.reports(), Vec::new(), "差し替え");
}

#[test]
fn r15_reflections_and_loads_keep_the_reports() {
    let mut fx = Fixture::new();
    let vocal = fx.vocal("v", 1);
    let karaoke = fx.karaoke(100);
    fx.gate.set_result(not_found());
    fx.search(vocal);
    let shown = vec![(vocal, ReportOutcome::NotFound)];

    fx.analyze(vocal, &[(1.0, 1.5)], &[(1.0, 1.5)]);
    assert_eq!(fx.reports(), shown, "解析の反映");
    let karaoke_source = fx.source_of(karaoke);
    fx.apply(Command::ApplyKaraokeAnalysis {
        track: karaoke,
        source: karaoke_source,
        tempo: None,
        key: Some([
            key_of(0, KeyMode::Major),
            key_of(9, KeyMode::Minor),
            key_of(7, KeyMode::Major),
        ]),
    });
    assert_eq!(fx.reports(), shown, "判定の反映");
    fx.unanalyzed_vocal("raw", 2, 48000);
    assert_eq!(fx.reports(), shown, "読み込み");
    let source = fx.source_of(vocal);
    fx.apply(Command::AlignVocalOffset {
        track: vocal,
        source,
        offset: FrameOffset(480),
    });
    assert_eq!(fx.reports(), shown, "歌い出しの移動");
}

// ---- R17: 失敗 ----

#[test]
fn r17_a_failure_of_a_user_search_is_an_event_and_of_an_automatic_one_a_report() {
    for automatic in [false, true] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.gate.set_panic(true);
        let source = fx.source_of(vocal);
        let history_len = fx.session.history_len();

        assert!(
            fx.session
                .start_vocal_alignment_as(vocal, automatic)
                .is_some()
        );
        let events = wait_idle(&mut fx.session);

        if automatic {
            assert_eq!(events, Vec::<SessionEvent>::new());
            assert_eq!(fx.reports(), vec![(vocal, ReportOutcome::Failed)]);
            assert_eq!(fx.session.alignment_reports()[0].track_name, "v");
        } else {
            assert_eq!(
                events,
                vec![SessionEvent::VocalAlignmentFailed {
                    track_name: "v".to_string(),
                    failure: AnalysisFailure::Internal,
                }]
            );
            assert_eq!(fx.reports(), Vec::new());
        }
        assert_eq!(fx.offset(vocal), 0);
        assert_eq!(fx.session.history_len(), history_len);
        assert_eq!(fx.stored(vocal, source), None);
        assert_eq!(fx.session.vocal_alignment_percent(vocal), None);
    }
}

/// ジョブを、与えた材料で直接動かす。 計算は差し込んだもの (放してある)。
fn run_job(fx: &mut Fixture, with_pcm: bool, sample_rate: u32) -> Vec<SessionEvent> {
    let karaoke = fx.track(TrackId(1));
    let vocal = fx.track(TrackId(2));
    let pcm = with_pcm.then(|| {
        fx.session
            .registry()
            .pcm(&karaoke.source)
            .expect("PCM がある")
    });
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build();
    let job = VocalAlignmentJob::new(
        AlignmentStart {
            track: vocal.id,
            source: vocal.source,
            track_name: "v".to_string(),
            offset: vocal.offset,
            karaoke: karaoke.id,
            karaoke_source: karaoke.source,
            karaoke_offset: karaoke.offset,
            automatic: false,
        },
        PathBuf::from("karaoke.wav"),
        sample_rate,
        1,
        pcm,
        AlignmentInput {
            note_starts: Vec::new(),
            voiced_starts: Vec::new(),
            range: ShiftRange::FULL,
        },
        Some(Arc::new(pool.expect("プールを作れる"))),
        Some(fx.gate.clone() as Arc<dyn VocalAligner + Send + Sync>),
    );
    fx.session.start_job(job);
    wait_idle(&mut fx.session)
}

#[test]
fn r17_unreadable_pcm_and_unsupported_rates_fail() {
    for (with_pcm, sample_rate, failure) in [
        (false, 48_000, Some(AnalysisFailure::SourceUnreadable)),
        (
            true,
            7999,
            Some(AnalysisFailure::UnsupportedSampleRate { sample_rate: 7999 }),
        ),
        (
            true,
            384_001,
            Some(AnalysisFailure::UnsupportedSampleRate {
                sample_rate: 384_001,
            }),
        ),
        (true, 8000, None),
        (true, 384_000, None),
    ] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.gate.release();
        let source = fx.source_of(vocal);

        let events = run_job(&mut fx, with_pcm, sample_rate);

        match failure {
            Some(failure) => {
                assert_eq!(
                    events,
                    vec![SessionEvent::VocalAlignmentFailed {
                        track_name: "v".to_string(),
                        failure,
                    }],
                    "{sample_rate}"
                );
                assert_eq!(fx.offset(vocal), 0, "{sample_rate}");
                assert_eq!(fx.stored(vocal, source), None, "{sample_rate}");
                assert_eq!(fx.reports(), Vec::new(), "{sample_rate}");
            }
            None => {
                assert_eq!(events, Vec::<SessionEvent>::new(), "{sample_rate}");
                assert_eq!(fx.offset(vocal), 5760, "{sample_rate}");
            }
        }
    }
}

#[test]
fn r17_a_failure_for_a_removed_vocal_is_dropped_silently() {
    for automatic in [false, true] {
        let (mut fx, _, vocal) = karaoke_and_vocal();
        fx.gate.set_panic(true);
        assert!(fx.session.begin_transaction());
        let job = fx.session.start_vocal_alignment_as(vocal, automatic);
        assert!(job.is_some());
        fx.session.apply(Command::RemoveTrack { track: vocal });
        wait_idle(&mut fx.session);

        fx.session.commit_transaction();

        let events = fx.session.poll();
        assert_eq!(events, Vec::<SessionEvent>::new(), "{automatic}");
        assert_eq!(fx.reports(), Vec::new(), "{automatic}");
    }
}

#[test]
fn r17_a_failure_during_a_drag_is_told_after_the_commit() {
    let (mut fx, _, vocal) = karaoke_and_vocal();
    fx.gate.set_panic(true);
    fx.start(vocal);
    assert!(fx.session.begin_transaction());
    assert_eq!(wait_idle(&mut fx.session), Vec::<SessionEvent>::new());

    fx.session.commit_transaction();

    assert_eq!(
        fx.session.poll(),
        vec![SessionEvent::VocalAlignmentFailed {
            track_name: "v".to_string(),
            failure: AnalysisFailure::Internal,
        }]
    );
}

// ---- 本物の計算 ----

/// 進捗の報告を記録する受け手。
#[derive(Default)]
struct Reports {
    values: Mutex<Vec<f64>>,
    cancelled: bool,
}

impl AnalysisProgress for Reports {
    fn report(&self, fraction: f64) {
        self.values.lock().unwrap().push(fraction);
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }
}

#[test]
fn the_real_search_reports_the_envelope_as_99_percent_and_the_matching_as_the_rest() {
    let made = accompaniment(&AccompanimentSpec::new(12000, 10.0, 120.0));
    let starts: Vec<Seconds> = (1..25)
        .map(|beat| Seconds(f64::from(beat) * 0.375))
        .collect();
    let progress = Reports::default();

    let search = BuiltinVocalAligner.align(
        &made.pcm,
        12000,
        &starts,
        &starts,
        ShiftRange::FULL,
        &progress,
    );

    assert!(search.is_some());
    let values = progress.values.lock().unwrap().clone();
    let (last, before) = values.split_last().expect("報告がある");
    assert_eq!(*last, 1.0);
    assert!(before.contains(&0.99), "{before:?}");
    assert!(before.iter().all(|&value| value <= 0.99), "{before:?}");

    let cancelled = Reports {
        cancelled: true,
        ..Reports::default()
    };
    let search = BuiltinVocalAligner.align(
        &made.pcm,
        12000,
        &starts,
        &starts,
        ShiftRange::FULL,
        &cancelled,
    );
    assert_eq!(search, None);
}

/// ボーカルを歌わせる拍 (0 から)。 抜けを作って、拍をずらすと合わなくする。
const SUNG_BEATS: [u32; 24] = [
    2, 3, 5, 6, 8, 9, 11, 12, 13, 15, 16, 18, 19, 21, 22, 24, 25, 27, 28, 29, 31, 32, 34, 35,
];

/// 4 分の刻みの伴奏 (`bpm`) と、`late` 秒遅れて歌う合成のボーカル (16000 Hz) を読み込み、解析する。
/// ボーカルの音符の長さは拍の半分。
fn real_song(bpm: f64, late: f64) -> (Fixture, TrackId) {
    let beat = 60.0 / bpm;
    let seconds = beat * 38.0;
    let mut spec = AccompanimentSpec::new(12000, seconds, bpm);
    spec.hats = HatDivision::Quarters;
    let karaoke = accompaniment(&spec);
    let notes: Vec<SynthNote> = SUNG_BEATS
        .iter()
        .enumerate()
        .map(|(index, &position)| {
            let start = f64::from(position) * beat + late;
            SynthNote {
                start,
                end: start + beat * 0.5,
                cents: 6000.0 + 200.0 * (index % 3) as f64,
            }
        })
        .collect();
    let vocal = note_sequence(16000, seconds, &notes);
    let mut fx = Fixture::with(|session_config| session_config.vocal_aligner = None);
    fx.load(
        TrackRole::Karaoke,
        "karaoke.wav",
        &wav_f32(1, 12000, &karaoke.pcm),
    );
    let id = fx.load(TrackRole::CoverVocal, "v.wav", &wav_f32(1, 16000, &vocal));
    assert!(fx.session.start_analysis(id).is_some());
    wait_idle(&mut fx.session);
    let analysis = fx.track(id).analysis.expect("解析できる");
    let count: usize = analysis
        .phrases
        .iter()
        .map(|phrase| phrase.notes().len())
        .sum();
    assert!(count >= 20, "音符の数: {count}");
    (fx, id)
}

#[test]
fn r6_the_real_search_puts_a_vocal_120ms_late_back_within_10ms() {
    let (mut fx, vocal) = real_song(120.0, 0.12);
    assert_eq!(
        fx.session.committed_document().tempo().layers.effective(),
        None
    );

    fx.start(vocal);
    let events = wait_idle(&mut fx.session);

    assert_eq!(events, Vec::<SessionEvent>::new());
    let reports = fx.reports();
    let [(track, ReportOutcome::Moved { shift })] = reports[..] else {
        panic!("動かす: {reports:?}");
    };
    assert_eq!(track, vocal);
    assert!((shift.0 + 0.12).abs() <= 0.010, "{shift:?}");
    // 16000 Hz で、−120 ms ± 10 ms
    assert!(
        (fx.offset(vocal) + 1920).abs() <= 160,
        "{}",
        fx.offset(vocal)
    );
}

#[test]
fn r7_the_real_search_finds_a_vocal_beyond_300ms_only_after_moving_it_closer() {
    // 80 BPM の拍の間隔は 750 ms。 375 ms 遅れたボーカルは、前後 300 ms ではどの拍にも合わない
    let (mut fx, vocal) = real_song(80.0, 0.375);
    fx.start(vocal);
    wait_idle(&mut fx.session);
    assert_eq!(fx.reports(), vec![(vocal, ReportOutcome::NotFound)]);
    assert_eq!(fx.offset(vocal), 0);

    fx.set_offset(vocal, -4000);
    fx.start(vocal);
    wait_idle(&mut fx.session);

    let reports = fx.reports();
    let [(_, ReportOutcome::Moved { shift })] = reports[..] else {
        panic!("動かす: {reports:?}");
    };
    assert!((shift.0 + 0.125).abs() <= 0.010, "{shift:?}");
    let result = fx.session.vocal_alignment(vocal).expect("結果が残る");
    assert_eq!(result.original, Seconds(-0.25));
}
