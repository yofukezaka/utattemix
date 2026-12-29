//! タイミングの補正の計画のテスト (f139 の V1〜V3、V7、V9〜V11、V14、V15 と、f182 の R1〜R5 の、曲とテンポを通した確認)。
//!
//! 基本は 8192 Hz、120 BPM、起点はカラオケのトラックで、開始位置補正はどちらも 0。 16 分の線は 1024 フレーム、8 分の線は
//! 2048 フレームごとに 0 から並び、どちらも 2 進で正確に表せる。 10 ms は 81.92 フレーム、20 ms は 163.84 フレーム、
//! 100 ms は 819.2 フレーム。 解析のフレームは 1 フレームごとで、音符の中は有声、間は無音。 期待値は literal で書く。

use crate::PitchStrength;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use vox_model::{FrameClass, TimeMapInput, TimeMapParams, VocalAnalysis};
use vox_testkit::wav_pcm16;

use crate::analysis_store::AnalysisStore;
use crate::correction_plan::{
    can_clear_correction_of_notes, plan_clear_correction_of_notes, plan_correction,
    plan_correction_of_notes,
};
use crate::history_growth::summarize;
use crate::pitch_correction_tests::{
    analysis_of, c_major, curved, hash, ids, manual, muted, note_at, note_of, some, track_notes,
};
use crate::test_support::{TempDir, TestRegistry, config, load_and_wait, registry_with};
use crate::timing_record::has_timing_off_the_lines;
use crate::{
    AnalysisFrames, AnalysisHash, AutoPitchRecord, BeatResolution, Cents, Command, CorrectionPlan,
    Document, Estimated, FrameCount, FrameOffset, Note, NoteId, OutputSpan, Seconds, Session,
    SongTempo, SourceHash, TempoOrigin, TempoSection, TempoSections, TimeSignature, TimingRecord,
    TimingSettings, TimingStatus, TrackCorrection, TrackFrame, TrackId, TrackRole,
    TrackTimingResult,
};

use BeatResolution::{Auto, Eighth, Sixteenth};
use TimingStatus::{CannotEstimate, Corrected, NoFrames, NoPlan, NoTempo, ZeroStrength};

pub(crate) const KARAOKE: TrackId = TrackId(1);
pub(crate) const VOCAL: TrackId = TrackId(2);
pub(crate) const OTHER: TrackId = TrackId(3);
const RATE: u32 = 8192;
const LEN: u64 = 163_840;

// ---- 組み立て ----

pub(crate) fn span(start: i64, len: u64) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

/// 元音源 `start..end` の、解析値の中心音高が 6040 セント (C 長調の目標は 6000) の音符。
pub(crate) fn note(id: u64, start: u64, end: u64) -> Note {
    note_at(id, start, end, 6040.0)
}

fn quantized(mut note: Note, value: OutputSpan) -> Note {
    note.timing.quantize = Some(value);
    note
}

pub(crate) fn timed_by_hand(mut note: Note, value: OutputSpan) -> Note {
    note.timing.manual = Some(value);
    note
}

/// 長さ `len` の音源の解析のフレームの値。 `notes` の中は有声、ほかは無音。
fn frames_of(rate: u32, len: u64, notes: &[Note]) -> AnalysisFrames {
    let len = usize::try_from(len).expect("音源の長さ");
    let mut class = vec![FrameClass::Silence; len];
    for note in notes {
        let end = len.min(note.src.end.0 as usize);
        class[note.src.start.0 as usize..end].fill(FrameClass::Voiced);
    }
    let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
    let frames = AnalysisFrames::new(
        rate,
        1,
        1,
        class
            .iter()
            .map(|class| voiced(class).then_some(Cents(6000.0)))
            .collect(),
        vec![None; class.len()],
        class
            .iter()
            .map(|class| if voiced(class) { 1.0 } else { 0.0 })
            .collect(),
        class
            .iter()
            .map(|class| if voiced(class) { -10.0 } else { -60.0 })
            .collect(),
        class,
    );
    some(frames, "解析のフレームの値")
}

fn section(bar_start: f64) -> TempoSection {
    TempoSection {
        start: None,
        bpm: 120.0,
        bar_start: Seconds(bar_start),
        on_detected_beats: false,
    }
}

fn sections(bar_start: f64) -> TempoSections {
    some(TempoSections::new(vec![section(bar_start)]), "区切り")
}

/// 120 BPM で小節の頭が `bar_start` のテンポ。 `None` はテンポなし。
fn with_tempo(doc: &Document, bar_start: Option<f64>) -> Document {
    doc.with_tempo(SongTempo {
        origin: TempoOrigin::Track(KARAOKE),
        layers: Estimated {
            detected: None,
            manual: bar_start.map(sections),
        },
        time_signature: TimeSignature::FourFour,
    })
}

pub(crate) fn timing_record(bar_start: f64, resolution: BeatResolution) -> TimingRecord {
    TimingRecord::new(sections(bar_start), resolution)
}

/// カラオケと、歌ってみたボーカル (識別子 2 から順) を持つ曲。
pub(crate) struct Song {
    pub(crate) reg: TestRegistry,
    pub(crate) store: AnalysisStore,
    pub(crate) doc: Document,
    rate: u32,
}

impl Song {
    pub(crate) fn new(label: &str, vocals: Vec<Vec<Note>>) -> Song {
        Song::at_rate(label, RATE, vocals)
    }

    fn at_rate(label: &str, rate: u32, vocals: Vec<Vec<Note>>) -> Song {
        let reg = registry_with(label, &[(1, rate, LEN)]);
        let mut store = AnalysisStore::default();
        let mut doc =
            Document::new().with_track_added(TrackRole::Karaoke, hash(1), "k".to_string());
        for (index, notes) in vocals.into_iter().enumerate() {
            doc = doc.with_track_added(TrackRole::CoverVocal, hash(1), "v".to_string());
            let frames = store.insert(frames_of(rate, LEN, &notes));
            let mut analysis = analysis_of(vec![notes]);
            analysis.frames = frames;
            let id = TrackId(index as u64 + 2);
            doc = some(doc.with_track_analysis(id, Some(analysis)), "解析結果");
        }
        let doc = with_tempo(&doc, Some(0.0)).with_key(Some(c_major()));
        Song {
            reg,
            store,
            doc,
            rate,
        }
    }

    pub(crate) fn plan_with(
        &self,
        amount: f64,
        strength: f64,
        resolution: BeatResolution,
    ) -> Option<CorrectionPlan> {
        self.plan_pitch(PitchStrength::Amount(amount), strength, resolution)
    }

    fn plan_pitch(
        &self,
        pitch: PitchStrength,
        strength: f64,
        resolution: BeatResolution,
    ) -> Option<CorrectionPlan> {
        let timing = TimingSettings {
            strength,
            resolution,
        };
        plan_correction(&self.doc, &self.reg.registry, &self.store, pitch, timing)
    }

    /// 音の高さを補正しない全体の補正をかける。
    fn correct_off(&mut self, strength: f64, resolution: BeatResolution) -> CorrectionPlan {
        let plan = some(
            self.plan_pitch(PitchStrength::Off, strength, resolution),
            "全体の計画",
        );
        self.apply(&plan.command);
        plan
    }

    /// 全体の計画。 音高の補正率は 1.0。
    pub(crate) fn plan(&self, strength: f64, resolution: BeatResolution) -> CorrectionPlan {
        some(self.plan_with(1.0, strength, resolution), "全体の計画")
    }

    fn plan_notes_with(
        &self,
        track: TrackId,
        notes: &[u64],
        amount: f64,
        strength: f64,
        resolution: BeatResolution,
    ) -> Option<CorrectionPlan> {
        let timing = TimingSettings {
            strength,
            resolution,
        };
        plan_correction_of_notes(
            &self.doc,
            &self.reg.registry,
            &self.store,
            track,
            &ids(notes),
            amount,
            timing,
        )
    }

    /// 選んだ音符の計画。 音高の補正率は 0.5 (6040 -> 6020)。
    fn plan_notes(
        &self,
        track: TrackId,
        notes: &[u64],
        strength: f64,
        resolution: BeatResolution,
    ) -> CorrectionPlan {
        some(
            self.plan_notes_with(track, notes, 0.5, strength, resolution),
            "選んだ音符の計画",
        )
    }

    fn clear_notes(&self, track: TrackId, notes: &[u64]) -> Command {
        let command = plan_clear_correction_of_notes(
            &self.doc,
            &self.reg.registry,
            &self.store,
            track,
            &ids(notes),
        );
        some(command, "補正を消すコマンド")
    }

    pub(crate) fn apply(&mut self, command: &Command) {
        let next = command.apply_to(&self.doc, &self.reg.registry);
        self.doc = some(next, "ドキュメントが変わる");
    }

    /// 全体の補正をかける。 音高の補正率は 1.0。
    pub(crate) fn correct(&mut self, strength: f64, resolution: BeatResolution) -> CorrectionPlan {
        let plan = self.plan(strength, resolution);
        self.apply(&plan.command);
        plan
    }

    pub(crate) fn correct_notes(
        &mut self,
        track: TrackId,
        notes: &[u64],
        strength: f64,
        resolution: BeatResolution,
    ) -> CorrectionPlan {
        let plan = self.plan_notes(track, notes, strength, resolution);
        self.apply(&plan.command);
        plan
    }

    fn clear(&mut self, track: TrackId, notes: &[u64]) {
        let command = self.clear_notes(track, notes);
        self.apply(&command);
    }

    /// トラック `track` の音符を `edit` で変える。 解析のフレームの値はそのまま。
    pub(crate) fn edit(&mut self, track: TrackId, edit: impl Fn(&mut Note)) {
        let mut analysis = some(analysis_in(&self.doc, track), "解析結果").clone();
        let mut notes = track_notes(&self.doc, track);
        notes.iter_mut().for_each(edit);
        analysis.phrases = analysis_of(vec![notes]).phrases;
        self.doc = some(
            self.doc.with_track_analysis(track, Some(analysis)),
            "解析結果",
        );
    }

    /// トラック `track` の解析のフレームの値を、保持していないハッシュにする。
    pub(crate) fn lose_frames(&mut self, track: TrackId) {
        let mut analysis = some(analysis_in(&self.doc, track), "解析結果").clone();
        analysis.frames = AnalysisHash([0xcd; 32]);
        self.doc = some(
            self.doc.with_track_analysis(track, Some(analysis)),
            "解析結果",
        );
    }

    pub(crate) fn set_tempo(&mut self, bar_start: Option<f64>) {
        self.doc = with_tempo(&self.doc, bar_start);
    }

    /// 自動の値の (開始, 長さ)。 音符の順。
    pub(crate) fn values(&self, track: TrackId) -> Vec<Option<(i64, u64)>> {
        track_notes(&self.doc, track)
            .iter()
            .map(|note| note.timing.quantize.map(|v| (v.start.0, v.len.0)))
            .collect()
    }

    /// 補正の音高の値。 音符の順。
    pub(crate) fn pitches(&self, track: TrackId) -> Vec<Option<f64>> {
        track_notes(&self.doc, track)
            .iter()
            .map(|note| note.center.auto.map(|cents| cents.0))
            .collect()
    }

    pub(crate) fn record(&self, track: TrackId) -> Option<TimingRecord> {
        let record = some(self.doc.auto_pitch(), "補正の記録");
        some(record.tracks.get(&track), "トラックの記録")
            .timing
            .clone()
    }

    /// 自動の値を持つ音符の値の開始が、補正だけの配置の開始と一致する。
    fn assert_values_match_p1(&self, track: TrackId) {
        let analysis = some(analysis_in(&self.doc, track), "解析結果");
        let frames = some(self.store.get(&analysis.frames), "解析のフレームの値");
        let params = TimeMapParams::default();
        let map = vox_model::resolve_quantized_time_map(&TimeMapInput {
            phrases: &analysis.phrases,
            frames: Some(&frames),
            source_len: FrameCount(LEN),
            sample_rate: self.rate,
            params: &params,
        });
        for note in track_notes(&self.doc, track) {
            if let Some(value) = note.timing.quantize {
                let placed = some(map.note(note.id), "配置").span.start;
                assert_eq!(value.start, placed, "音符 {}", note.id.0);
            }
        }
    }

    /// 聞こえる開始。
    pub(crate) fn heard_start(&self, track: TrackId, id: u64) -> i64 {
        let analysis = some(analysis_in(&self.doc, track), "解析結果");
        let frames = some(self.store.get(&analysis.frames), "解析のフレームの値");
        let params = TimeMapParams::default();
        let map = vox_model::resolve_time_map(&TimeMapInput {
            phrases: &analysis.phrases,
            frames: Some(&frames),
            source_len: FrameCount(LEN),
            sample_rate: self.rate,
            params: &params,
        });
        some(map.note(NoteId(id)), "配置").span.start.0
    }
}

fn analysis_in(doc: &Document, track: TrackId) -> Option<&VocalAnalysis> {
    let found = doc.tracks().iter().find(|t| t.id == track)?;
    found.analysis.as_ref()
}

pub(crate) fn result(
    track: TrackId,
    status: TimingStatus,
    moved: usize,
    hand_placed: usize,
) -> TrackTimingResult {
    TrackTimingResult {
        track,
        status,
        moved,
        hand_placed,
    }
}

// ---- V1: 式の位置とフレームへの丸め ----

/// 16 分の線からの差が +217、-217、+480、-480 フレームの、離れた 1600 フレームの音符 4 つ。
fn apart_notes() -> Vec<Note> {
    vec![
        note(1, 7975, 9575),
        note(2, 16601, 18201),
        note(3, 24096, 25696),
        note(4, 33248, 34848),
    ]
}

#[test]
fn v1_a_note_within_limits_starts_at_the_formula_position() {
    let none = [None; 4];
    let at = |a, b, c, d| [Some(a), Some(b), Some(c), Some(d)];
    let percent = at(7977, 16599, 24101, 33243);
    // (ボーカルの開始位置補正, 強さ, 値の開始)
    let cases = [
        (0, 0.0, none),
        (0, 0.01, percent),
        // 217 の半分は 108.5。 ちょうど半分は 0 から遠い方に丸める
        (0, 0.5, at(8084, 16492, 24336, 33008)),
        (0, 1.0, at(8192, 16384, 24576, 32768)),
        (16, 0.0, none),
        (16, 0.01, percent),
        (16, 0.5, at(8076, 16484, 24328, 33000)),
        (16, 1.0, at(8176, 16368, 24560, 32752)),
        (-24, 0.0, none),
        (-24, 0.01, percent),
        (-24, 0.5, at(8096, 16504, 24348, 33020)),
        (-24, 1.0, at(8216, 16408, 24600, 32792)),
    ];
    for (offset, strength, starts) in cases {
        let what = format!("開始位置補正 {offset}、強さ {strength}");
        let mut song = Song::new("cp-v1", vec![apart_notes()]);
        if offset != 0 {
            song.apply(&Command::SetOffset {
                track: VOCAL,
                samples: FrameOffset(offset),
            });
        }
        let plan = song.correct(strength, Sixteenth);
        let expected: Vec<_> = starts.iter().map(|s| s.map(|s| (s, 1600))).collect();
        assert_eq!(song.values(VOCAL), expected, "{what}");
        let (status, moved) = if strength == 0.0 {
            (ZeroStrength, 0)
        } else {
            (Corrected, 4)
        };
        assert_eq!(plan.tracks, [result(VOCAL, status, moved, 0)], "{what}");
        for (index, start) in starts.iter().enumerate() {
            if let Some(start) = start {
                let id = index as u64 + 1;
                assert_eq!(song.heard_start(VOCAL, id), *start, "{what}");
            }
        }
    }
}

#[test]
fn v1_strength_is_clamped_to_zero_and_one() {
    let song = Song::new("cp-v1-clamp", vec![apart_notes()]);
    let over = song.plan(1.5, Sixteenth);
    assert_eq!(over, song.plan(1.0, Sixteenth));
    assert_eq!(over.tracks, [result(VOCAL, Corrected, 4, 0)]);
    let under = song.plan(-0.5, Sixteenth);
    assert_eq!(under, song.plan(0.0, Sixteenth));
    assert_eq!(under.tracks, [result(VOCAL, ZeroStrength, 0, 0)]);
}

#[test]
fn a_non_finite_amount_or_strength_has_no_plan() {
    let song = Song::new("cp-non-finite", vec![apart_notes()]);
    assert!(song.plan_with(1.0, 1.0, Sixteenth).is_some(), "対照");
    assert!(
        song.plan_notes_with(VOCAL, &[1], 1.0, 1.0, Sixteenth)
            .is_some(),
        "対照"
    );
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for (amount, strength) in [(bad, 1.0), (1.0, bad)] {
            assert_eq!(song.plan_with(amount, strength, Sixteenth), None);
            assert_eq!(
                song.plan_notes_with(VOCAL, &[1], amount, strength, Sixteenth),
                None
            );
        }
    }
}

/// f220 の T2: `しない` でも、有限でないタイミングの強さでは計画を作らない。 選んだ音符の計画には `しない` がないので、
/// 補正率を渡して強さだけを変える。
#[test]
fn t2_a_non_finite_timing_strength_with_off_has_no_plan() {
    let song = Song::new("cp-t2-off", vec![apart_notes()]);
    let off = |strength| song.plan_pitch(PitchStrength::Off, strength, Sixteenth);
    let notes = |strength| song.plan_notes_with(VOCAL, &[1], 1.0, strength, Sixteenth);
    assert!(off(1.0).is_some(), "対照");
    assert!(notes(1.0).is_some(), "対照");
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(off(bad), None, "{bad}");
        assert_eq!(notes(bad), None, "{bad}");
    }
}

// ---- V2: かけ直し ----

#[test]
fn v2_a_rerun_gives_the_same_result_as_a_first_run() {
    let notes = vec![
        note(1, 8000, 9600),
        // つながる 640 フレームの短い音符は、前の音符と一緒
        note(2, 9600, 10240),
        note(3, 12288, 14400),
        note(4, 16800, 18400),
    ];
    let mut rerun = Song::new("cp-v2-rerun", vec![notes.clone()]);
    rerun.correct(0.8, Sixteenth);
    assert_eq!(
        rerun.values(VOCAL),
        [
            Some((8154, 1600)),
            Some((9754, 640)),
            None,
            Some((16467, 1600))
        ],
    );
    rerun.correct(0.5, Eighth);
    let mut first = Song::new("cp-v2-first", vec![notes]);
    first.correct(0.5, Eighth);
    assert_eq!(
        first.values(VOCAL),
        [
            Some((8096, 1600)),
            Some((9696, 640)),
            None,
            Some((16592, 1600))
        ],
    );
    assert_eq!(
        track_notes(&rerun.doc, VOCAL),
        track_notes(&first.doc, VOCAL)
    );
}

// ---- V3: まとまり ----

#[test]
fn v3_a_short_note_moves_with_the_note_before_it_only_under_100ms() {
    // 8000 Hz。 16 分の線は 1000 フレームごとで、100 ms は 800 フレーム
    let head = Some((8000, 2160));
    let cases = [
        // 799 フレームは前の音符のまとまり。 先頭の -240 で動く
        ((8240, 10400), (10400, 11199), [head, Some((10160, 799))]),
        // 800 フレームは自分のまとまり。 自分の狙いの -400 で動く
        ((8240, 10400), (10400, 11200), [head, Some((10000, 800))]),
        // 短い間 (40 フレーム) の後ろの短い音符は、前の音符のまとまりに入らず、-440 で動く
        ((8240, 10400), (10440, 11120), [head, Some((10000, 680))]),
        // 先頭が 10 ms 未満で動かなければ、後ろの短い音符も動かない
        ((8079, 10400), (10400, 11199), [None, None]),
        // ちょうど 10 ms は動き、後ろの短い音符も同じ量だけ動く
        (
            (8080, 10400),
            (10400, 11199),
            [Some((8000, 2320)), Some((10320, 799))],
        ),
    ];
    for (head, tail, expected) in cases {
        let notes = vec![note(1, head.0, head.1), note(2, tail.0, tail.1)];
        let mut song = Song::at_rate("cp-v3", 8000, vec![notes]);
        let plan = song.correct(1.0, Sixteenth);
        assert_eq!(song.values(VOCAL), expected, "{tail:?}");
        let moved = expected.iter().flatten().count();
        assert_eq!(
            plan.tracks,
            [result(VOCAL, Corrected, moved, 0)],
            "{tail:?}"
        );
    }
}

// ---- V7: 音高などだけを直した音符と、無音の音符 ----

#[test]
fn v7_hand_edits_other_than_timing_move_and_keep_their_values() {
    // どれも 16 分の線の 208 フレーム後ろ
    let at = |i: u64| note(i, 8192 * i + 208, 8192 * i + 1808);
    let mut modulation = at(3);
    modulation.modulation_scale.manual = Some(0.5);
    let mut drift = at(4);
    drift.drift_scale.manual = Some(0.25);
    let mut edited = at(5);
    edited.boundaries_edited = true;
    let notes = vec![
        manual(at(1), 6100.0),
        curved(at(2)),
        modulation,
        drift,
        edited,
        muted(at(6)),
    ];
    let mut song = Song::new("cp-v7", vec![notes.clone()]);
    let plan = song.correct(1.0, Sixteenth);
    assert_eq!(
        song.values(VOCAL),
        [
            Some((8192, 1600)),
            Some((16384, 1600)),
            Some((24576, 1600)),
            Some((32768, 1600)),
            Some((40960, 1600)),
            None,
        ],
    );
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 5, 0)]);
    for (before, after) in notes.iter().zip(track_notes(&song.doc, VOCAL)) {
        // 音高の補正と自動の値のほかは変わらない
        let mut expected = before.clone();
        expected.center.auto = after.center.auto;
        expected.timing.quantize = after.timing.quantize;
        expected.pitch_correction_held = after.pitch_correction_held;
        assert_eq!(after, expected);
    }
}

// ---- V9: 強さ 0%、テンポなし、推定できない ----

/// 手で決めた音符を含む 3 つの音符。 100% で補正した後の曲。
fn corrected_song(label: &str) -> Song {
    let notes = vec![
        note(1, 7975, 9575),
        timed_by_hand(note(2, 16600, 18200), span(16600, 1600)),
        note(3, 24096, 25696),
    ];
    let mut song = Song::new(label, vec![notes]);
    song.correct(1.0, Sixteenth);
    assert_eq!(
        song.values(VOCAL),
        [Some((8192, 1600)), Some((16384, 1600)), Some((24576, 1600))],
    );
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
    song
}

#[test]
fn v9_zero_strength_no_tempo_and_cannot_estimate_clear_the_values_and_the_record() {
    let cases = [
        ("0%", 0.0, Sixteenth, Some(0.0), ZeroStrength),
        ("テンポなし", 1.0, Sixteenth, None, NoTempo),
        ("推定できない", 1.0, Auto, Some(0.0), CannotEstimate),
        // 状態は、強さ 0%、テンポなし、推定できないの順に当てる
        ("0% とテンポなし", 0.0, Auto, None, ZeroStrength),
        ("テンポなしと自動", 1.0, Auto, None, NoTempo),
    ];
    for (name, strength, resolution, bar_start, status) in cases {
        let mut song = corrected_song("cp-v9");
        song.set_tempo(bar_start);
        let plan = song.plan(strength, resolution);
        assert_eq!(plan.tracks, [result(VOCAL, status, 0, 1)], "{name}");
        song.doc = some(
            plan.command
                .apply_to(&with_pitch_removed(&song.doc), &song.reg.registry),
            "適用",
        );
        assert_eq!(song.values(VOCAL), [None, None, None], "{name}");
        assert_eq!(song.pitches(VOCAL), [Some(6000.0); 3], "{name}");
        assert_eq!(song.record(VOCAL), None, "{name}");
    }
}

/// 音高の補正の値を消した版。 音高が書かれることを確かめるのに使う。
fn with_pitch_removed(doc: &Document) -> Document {
    let mut analysis = some(analysis_in(doc, VOCAL), "解析結果").clone();
    let mut notes = track_notes(doc, VOCAL);
    notes.iter_mut().for_each(|note| note.center.auto = None);
    analysis.phrases = analysis_of(vec![notes]).phrases;
    some(doc.with_track_analysis(VOCAL, Some(analysis)), "解析結果")
}

#[test]
fn v9_one_percent_is_corrected() {
    let mut song = corrected_song("cp-v9-one");
    let plan = song.correct(0.01, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 2, 1)]);
    assert_eq!(
        song.values(VOCAL),
        [Some((7977, 1600)), Some((16598, 1600)), Some((24101, 1600))],
    );
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
}

#[test]
fn v9_values_are_cleared_without_the_analysis_frames() {
    let mut song = corrected_song("cp-v9-no-frames");
    song.lose_frames(VOCAL);
    let plan = song.correct(0.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, ZeroStrength, 0, 1)]);
    assert_eq!(song.values(VOCAL), [None, None, None]);
    assert_eq!(song.record(VOCAL), None);
}

#[test]
fn a_karaoke_without_a_source_is_treated_as_no_tempo() {
    let mut song = corrected_song("cp-v9-karaoke");
    let found = song.doc.tracks().iter().find(|t| t.id == KARAOKE);
    let mut track = (**some(found, "カラオケ")).clone();
    track.source = hash(9);
    song.doc = some(song.doc.with_track_replaced(track), "置き換え");
    let plan = song.plan(1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, NoTempo, 0, 1)]);
}

// ---- V10: 選んだ音符だけの補正 ----

/// まとまり {1, 2} (2 は 640 フレームの短い音符) と、離れた音符 3。 どちらの先頭も 16 分の線の 480 フレーム後ろ。
pub(crate) fn cluster_notes() -> Vec<Note> {
    vec![
        note(1, 8672, 10272),
        note(2, 10272, 10912),
        note(3, 16864, 18464),
    ]
}

#[derive(Debug, Clone, Copy)]
enum Operation {
    Strength(f64),
    Clear,
}

#[test]
fn v10_the_head_moves_the_cluster_and_a_short_note_alone_does_not() {
    let kept = [Some((8192, 1600)), Some((9792, 640)), Some((16384, 1600))];
    let percent = [Some((8667, 1600)), Some((10267, 640)), Some((16384, 1600))];
    let without = [None, None, Some((16384, 1600))];
    let tail_cleared = [Some((8192, 1600)), None, Some((16384, 1600))];
    // (選ぶ音符, 操作, 値, 状態と K)
    let cases = [
        (1, Operation::Strength(0.01), percent, Some((Corrected, 2))),
        (
            1,
            Operation::Strength(0.0),
            without,
            Some((ZeroStrength, 0)),
        ),
        (1, Operation::Clear, without, None),
        (2, Operation::Strength(0.01), kept, Some((Corrected, 0))),
        (2, Operation::Strength(0.0), kept, Some((ZeroStrength, 0))),
        (2, Operation::Clear, tail_cleared, None),
    ];
    for (selected, operation, expected, status) in cases {
        let what = format!("音符 {selected}、{operation:?}");
        let mut song = Song::new("cp-v10", vec![cluster_notes()]);
        song.correct(1.0, Sixteenth);
        assert_eq!(song.values(VOCAL), kept, "{what}");
        let mut pitches = [Some(6000.0); 3];
        match operation {
            Operation::Strength(strength) => {
                let plan = song.correct_notes(VOCAL, &[selected], strength, Sixteenth);
                let (status, moved) = some(status, "状態");
                assert_eq!(plan.tracks, [result(VOCAL, status, moved, 0)], "{what}");
                pitches[selected as usize - 1] = Some(6020.0);
            }
            Operation::Clear => {
                song.clear(VOCAL, &[selected]);
                pitches[selected as usize - 1] = None;
            }
        }
        assert_eq!(song.values(VOCAL), expected, "{what}");
        assert_eq!(song.pitches(VOCAL), pitches, "{what}");
        song.assert_values_match_p1(VOCAL);
    }
}

// ---- f141: 選んだ音符の補正を消すと値が消えるか ----

/// 音符 1 つに持たせる値。
#[derive(Debug, Clone, Copy)]
enum Value {
    /// 音の高さの自動の値 (`center.auto`)。
    Pitch(u64),
    /// タイミングの自動の値 (`timing.quantize`)。
    Timing(u64),
}

/// `cluster_notes` に `values` を持たせた曲。
fn valued_song(label: &str, values: &[Value]) -> Song {
    let mut song = Song::new(label, vec![cluster_notes()]);
    for &value in values {
        song.edit(VOCAL, |note| match value {
            Value::Pitch(id) if note.id == NoteId(id) => note.center.auto = Some(Cents(6000.0)),
            Value::Timing(id) if note.id == NoteId(id) => {
                note.timing.quantize = Some(span(80, 640));
            }
            _ => {}
        });
    }
    song
}

fn can_clear(song: &Song, track: TrackId, notes: &[u64]) -> bool {
    can_clear_correction_of_notes(&song.doc, &song.reg.registry, track, &ids(notes))
}

#[test]
fn clearing_is_possible_only_when_a_value_would_be_removed() {
    use Value::{Pitch, Timing};
    // まとまりは {1, 2} (先頭が 1) と {3}
    let cases: [(&str, &[Value], &[u64], bool); 13] = [
        ("値がない", &[], &[1, 2, 3], false),
        ("選んだ音符の音の高さ", &[Pitch(1)], &[1], true),
        ("選んだ音符のタイミング", &[Timing(1)], &[1], true),
        (
            "先頭を選んだまとまりの残りのタイミング",
            &[Timing(2)],
            &[1],
            true,
        ),
        ("まとまりの残りの音の高さだけ", &[Pitch(2)], &[1], false),
        (
            "後ろの短い音符だけを選び、先頭だけがタイミングを持つ",
            &[Timing(1)],
            &[2],
            false,
        ),
        (
            "後ろの短い音符だけを選び、先頭だけが音の高さを持つ",
            &[Pitch(1)],
            &[2],
            false,
        ),
        (
            "後ろの短い音符を選び、その音符がタイミングを持つ",
            &[Timing(2)],
            &[2],
            true,
        ),
        (
            "後ろの短い音符を選び、その音符が音の高さを持つ",
            &[Pitch(2)],
            &[2],
            true,
        ),
        ("別のまとまりのタイミング", &[Timing(3)], &[1], false),
        ("別の音符の音の高さ", &[Pitch(3)], &[1], false),
        ("空の選択", &[Pitch(1), Timing(1)], &[], false),
        (
            "知らない音符を含む",
            &[Pitch(1), Timing(1)],
            &[1, 99],
            false,
        ),
    ];
    for (name, values, selected, expected) in cases {
        let song = valued_song("cp-can-clear", values);
        assert_eq!(can_clear(&song, VOCAL, selected), expected, "{name}");
    }
    let song = valued_song("cp-can-clear-track", &[Pitch(1), Timing(1)]);
    assert!(!can_clear(&song, KARAOKE, &[1]), "カラオケ");
    assert!(!can_clear(&song, OTHER, &[1]), "ないトラック");
}

#[test]
fn without_the_source_only_the_selected_notes_are_looked_at() {
    use Value::{Pitch, Timing};
    let cases: [(&str, Value, bool); 4] = [
        ("まとまりの残りのタイミング", Timing(2), false),
        ("選んだ音符のタイミング", Timing(1), true),
        ("選んだ音符の音の高さ", Pitch(1), true),
        ("まとまりの残りの音の高さ", Pitch(2), false),
    ];
    for (name, value, expected) in cases {
        let mut song = valued_song("cp-can-clear-source", &[value]);
        let found = song.doc.tracks().iter().find(|t| t.id == VOCAL);
        let mut track = (**some(found, "トラック")).clone();
        track.source = hash(9);
        song.doc = some(song.doc.with_track_replaced(track), "置き換え");
        assert_eq!(can_clear(&song, VOCAL, &[1]), expected, "{name}");
    }
}

#[test]
fn the_session_looks_at_the_current_version_to_decide_about_clearing() {
    let mut fixture = Fixture::new("cp-can-clear-session");
    fixture.install(fixture.source);
    let session = &mut fixture.session;
    assert!(!session.can_clear_correction_of_notes(VOCAL, &ids(&[1])));
    let plan = some(
        session.plan_correction(PitchStrength::Amount(1.0), TEMPO),
        "全体の計画",
    );
    assert!(session.apply(plan.command));
    assert!(session.can_clear_correction_of_notes(VOCAL, &ids(&[1])));
    assert!(session.undo());
    assert!(!session.can_clear_correction_of_notes(VOCAL, &ids(&[1])));
}

/// 4 分の線 (4096 フレームごと) の `offset` フレーム後ろに始まる音符 24 個。 1 つ目の後ろには短い音符がつながる。
fn estimable_notes(offset: i64) -> Vec<Note> {
    let first = (4096 + offset) as u64;
    let mut notes = vec![
        note(1, first, first + 1600),
        note(2, first + 1600, first + 2240),
    ];
    for i in 1..24 {
        let start = 4096 * i + first;
        notes.push(note(i + 2, start, start + 1600));
    }
    notes
}

#[test]
fn v10_the_auto_lines_of_a_selection_are_the_same_as_of_the_whole_track() {
    // 409 フレーム (約 50 ms) ずれた列で、まとまり {1, 2} だけは 500 フレーム後ろ。 狙う位置は線の 163.84
    // フレーム後ろ
    let notes = || {
        let mut notes = estimable_notes(409);
        notes[..2].clone_from_slice(&[note(1, 4596, 6196), note(2, 6196, 6836)]);
        notes
    };
    let mut full = Song::new("cp-v10-full", vec![notes()]);
    let plan = full.correct(1.0, Auto);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 25, 0)]);
    let full_values = full.values(VOCAL);
    assert_eq!(
        full_values[..3],
        [Some((4260, 1600)), Some((5860, 640)), Some((8356, 1600))]
    );
    let mut selected = Song::new("cp-v10-selected", vec![notes()]);
    let plan = selected.correct_notes(VOCAL, &[1], 1.0, Auto);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 2, 0)]);
    let values = selected.values(VOCAL);
    assert_eq!(values[..2], full_values[..2]);
    assert_eq!(values[2..], [None; 23]);
}

#[test]
fn v10_clearing_writes_the_values_of_the_unselected_notes_that_move_off() {
    // 2 つ目の値 (8400) は、1 つ目が 7200 に動いた後ろにだけ置ける。 1 つ目の長さは 820 (最短) まで縮む
    let notes = vec![
        quantized(note(1, 8000, 11200), span(7200, 3200)),
        quantized(note(2, 11200, 14400), span(8400, 3200)),
    ];
    for operation in [Operation::Clear, Operation::Strength(0.0)] {
        let mut song = Song::new("cp-v10-settle", vec![notes.clone()]);
        song.assert_values_match_p1(VOCAL);
        match operation {
            Operation::Clear => song.clear(VOCAL, &[1]),
            Operation::Strength(strength) => {
                song.correct_notes(VOCAL, &[1], strength, Sixteenth);
            }
        }
        assert_eq!(
            song.values(VOCAL),
            [None, Some((8820, 3200))],
            "{operation:?}"
        );
        song.assert_values_match_p1(VOCAL);
    }
}

#[test]
fn v10_a_selection_without_a_correction_keeps_the_record() {
    let cases = [
        ("0%", 0.0, Sixteenth, Some(0.03125), ZeroStrength),
        ("テンポなし", 1.0, Sixteenth, None, NoTempo),
        ("推定できない", 1.0, Auto, Some(0.03125), CannotEstimate),
    ];
    for (name, strength, resolution, bar_start, status) in cases {
        let mut song = corrected_song("cp-v10-keep");
        song.set_tempo(bar_start);
        let plan = song.correct_notes(VOCAL, &[1], strength, resolution);
        assert_eq!(plan.tracks, [result(VOCAL, status, 0, 0)], "{name}");
        assert_eq!(
            song.values(VOCAL),
            [None, Some((16384, 1600)), Some((24576, 1600))],
            "{name}"
        );
        assert_eq!(
            song.record(VOCAL),
            Some(timing_record(0.0, Sixteenth)),
            "{name}"
        );
    }
}

// ---- f140 の Y10: `自動` の補正後の開始 ----

#[test]
fn y10_auto_starts_at_the_formula_position_toward_the_line_plus_the_kept_bias() {
    for sign in [1, -1] {
        // 409 フレーム (約 50 ms) ずれた列。 b は ±40 ms の端で、残る偏りは ±20 ms (163.84 フレーム)。
        // (強さ, 補正後の開始の、線からのずれ)
        for (strength, shift) in [(1.0, 164), (0.5, 286)] {
            let mut song = Song::new("cp-y10-end", vec![estimable_notes(sign * 409)]);
            song.correct(strength, Auto);
            let head = 4096 + sign * shift;
            let mut expected = vec![Some((head, 1600)), Some((head + 1600, 640))];
            expected.extend((2..=24).map(|i| Some((4096 * i + sign * shift, 1600))));
            assert_eq!(song.values(VOCAL), expected, "{sign} {strength}");
        }
        // 128 フレーム (15.625 ms) ずれた列は、b が ±20 ms の内側。 30 番と 32 番の線の、狙う位置から
        // 前後に 246 フレーム (約 30 ms) の音符を調べる。 (強さ, 1 つ目のずれ, 2 つ目のずれ)
        for (strength, first, second) in [(1.0, 128, 128), (0.5, 251, 5)] {
            let mut notes = estimable_notes(sign * 128);
            for (id, beat, offset) in [(26, 30, 374), (27, 32, -118)] {
                let start = (4096 * beat + sign * offset) as u64;
                notes.push(note(id, start, start + 1600));
            }
            let mut song = Song::new("cp-y10-inside", vec![notes]);
            song.correct(strength, Auto);
            let mut expected = vec![None; 25];
            expected.push(Some((4096 * 30 + sign * first, 1600)));
            expected.push(Some((4096 * 32 + sign * second, 1600)));
            assert_eq!(song.values(VOCAL), expected, "{sign} {strength}");
        }
    }
}

// ---- V11: K と T ----

#[test]
fn v11_moved_and_hand_placed_notes_are_counted() {
    let on_line = |id, start| note(id, start, start + 1600);
    let hand = timed_by_hand(on_line(2, 16600), span(16600, 1600));
    // (音符, K, T)
    let cases = [
        (vec![on_line(1, 8192), on_line(2, 16384)], 0, 0),
        (vec![on_line(1, 8192), on_line(2, 16600)], 1, 0),
        (vec![on_line(1, 8192), hand.clone()], 0, 1),
        (vec![on_line(1, 7975), hand.clone()], 1, 1),
    ];
    for (notes, moved, hand_placed) in cases {
        let song = Song::new("cp-v11", vec![notes]);
        let plan = song.plan(1.0, Sixteenth);
        assert_eq!(plan.tracks, [result(VOCAL, Corrected, moved, hand_placed)]);
    }
    // 選んだ音符だけの補正の T は、対象の中の手で決めた音符の数
    let song = Song::new("cp-v11-selected", vec![vec![on_line(1, 7975), hand]]);
    let plan = song.plan_notes(VOCAL, &[1], 1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 1, 0)]);
    let plan = song.plan_notes(VOCAL, &[2], 1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 0, 1)]);
}

#[test]
fn v11_the_note_after_a_hand_placed_note_is_not_counted() {
    // 2 つ目は手で決めた音符の後ろにつながり、前の補正の値 (+80) を持つ
    let notes = vec![
        timed_by_hand(note(1, 8400, 10000), span(8400, 1600)),
        quantized(note(2, 10000, 11600), span(10080, 1600)),
        note(3, 24792, 26392),
    ];
    let mut song = Song::new("cp-v11-after-hand", vec![notes]);
    let plan = song.correct(1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 1, 1)]);
    assert_eq!(song.values(VOCAL)[1], Some((10080, 1600)));
}

#[test]
fn v11_a_note_displaced_by_a_hand_placed_note_is_not_counted() {
    // 1 つ目は伸ばせない 320 フレームの音符で、つながる 2 つ目と一緒に -80 の値を持つ。 2 つ目を手でさらに前に
    // 置くと、1 つ目は引かれて 23800 にずれる
    let notes = vec![
        quantized(note(1, 24000, 24320), span(23920, 320)),
        timed_by_hand(
            quantized(note(2, 24320, 27520), span(24240, 3200)),
            span(24120, 3200),
        ),
        note(3, 41176, 42776),
    ];
    let mut song = Song::new("cp-v11-displaced", vec![notes]);
    song.assert_values_match_p1(VOCAL);
    assert_eq!(song.heard_start(VOCAL, 1), 23800, "引かれている");
    let plan = song.correct(1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 1, 1)]);
    assert_eq!(song.values(VOCAL)[0], Some((23920, 320)));
}

#[test]
fn v11_each_track_is_estimated_on_its_own() {
    let few = vec![
        quantized(note(1, 7975, 9575), span(8192, 1600)),
        note(2, 16601, 18201),
        note(3, 24096, 25696),
    ];
    // 1 つ目は 409 フレーム (約 50 ms) 遅れた列、2 つ目は同じだけ前のめりの列
    let tracks = vec![estimable_notes(409), estimable_notes(-409), few];
    let mut song = Song::new("cp-v11-mixed", tracks);
    let plan = song.correct(1.0, Auto);
    let few_track = TrackId(4);
    assert_eq!(
        plan.tracks,
        [
            result(VOCAL, Corrected, 25, 0),
            result(OTHER, Corrected, 25, 0),
            result(few_track, CannotEstimate, 0, 0),
        ]
    );
    // それぞれの向きの偏りが 163.84 フレーム残る
    assert_eq!(
        song.values(VOCAL)[..3],
        [Some((4260, 1600)), Some((5860, 640)), Some((8356, 1600))]
    );
    assert_eq!(
        song.values(OTHER)[..3],
        [Some((3932, 1600)), Some((5532, 640)), Some((8028, 1600))]
    );
    assert_eq!(song.values(few_track), [None, None, None]);
    assert_eq!(song.pitches(few_track), [Some(6000.0); 3]);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
    assert_eq!(song.record(OTHER), Some(timing_record(0.0, Sixteenth)));
    assert_eq!(song.record(few_track), None);
}

#[test]
fn v11_a_track_without_frames_gets_only_the_pitch() {
    let mut song = corrected_song("cp-v11-no-frames");
    song.lose_frames(VOCAL);
    song.set_tempo(Some(0.03125));
    song.doc = with_pitch_removed(&song.doc);
    let plan = song.correct(1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, NoFrames, 0, 0)]);
    assert_eq!(
        song.values(VOCAL),
        [Some((8192, 1600)), Some((16384, 1600)), Some((24576, 1600))],
    );
    assert_eq!(song.pitches(VOCAL), [Some(6000.0); 3]);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
    // 選んだ音符も同じ
    let plan = song.correct_notes(VOCAL, &[1], 1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, NoFrames, 0, 0)]);
    assert_eq!(song.values(VOCAL)[0], Some((8192, 1600)));
    assert_eq!(song.pitches(VOCAL)[0], Some(6020.0));
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
}

#[test]
fn v11_a_track_without_a_registered_source_is_left_out() {
    let mut song = Song::new("cp-v11-source", vec![apart_notes(), apart_notes()]);
    let found = song.doc.tracks().iter().find(|t| t.id == OTHER);
    let mut track = (**some(found, "トラック")).clone();
    track.source = hash(9);
    song.doc = some(song.doc.with_track_replaced(track), "置き換え");
    let plan = song.correct(1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 4, 0)]);
    assert!(
        matches!(&plan.command, Command::ApplyPitchCorrection { timings, .. }
            if timings.iter().map(|(id, _)| *id).collect::<Vec<_>>() == [VOCAL])
    );
    assert_eq!(song.values(OTHER), [None; 4]);
    assert_eq!(song.plan_notes_with(OTHER, &[1], 1.0, 1.0, Sixteenth), None);
    // 補正を消すことはできる。 まとまりは分からないので、選んだ音符だけ
    song.edit(OTHER, |note| note.timing.quantize = Some(span(80, 1600)));
    song.clear(OTHER, &[1]);
    assert_eq!(
        song.values(OTHER),
        [None, Some((80, 1600)), Some((80, 1600)), Some((80, 1600))]
    );
}

// ---- 対象がないとき ----

#[test]
fn there_is_no_plan_without_a_target() {
    let song = Song::new("cp-none", vec![apart_notes()]);
    let plan_notes = |track, notes: &[u64]| song.plan_notes_with(track, notes, 1.0, 1.0, Sixteenth);
    let clear = |track, notes: &[u64]| {
        plan_clear_correction_of_notes(
            &song.doc,
            &song.reg.registry,
            &song.store,
            track,
            &ids(notes),
        )
    };
    assert!(plan_notes(VOCAL, &[1]).is_some(), "対照");
    assert!(clear(VOCAL, &[1]).is_some(), "対照");
    for (track, notes) in [
        (VOCAL, &[][..]),
        (VOCAL, &[1, 99][..]),
        (KARAOKE, &[1][..]),
        (OTHER, &[1][..]),
    ] {
        assert_eq!(plan_notes(track, notes), None, "{track:?} {notes:?}");
        assert_eq!(clear(track, notes), None, "{track:?} {notes:?}");
    }
    // 解析結果のある歌ってみたボーカルがないか、どのトラックにも音符がない
    let mut empty = Song::new("cp-none-empty", vec![apart_notes()]);
    let mut analysis = some(analysis_in(&empty.doc, VOCAL), "解析結果").clone();
    analysis.phrases = Vec::new();
    empty.doc = some(
        empty.doc.with_track_analysis(VOCAL, Some(analysis)),
        "解析結果",
    );
    assert_eq!(empty.plan_with(1.0, 1.0, Sixteenth), None);
    empty.doc = some(empty.doc.with_track_analysis(VOCAL, None), "解析結果");
    assert_eq!(empty.plan_with(1.0, 1.0, Sixteenth), None);
}

#[test]
fn a_track_with_no_notes_or_one_note_is_planned() {
    for resolution in [Sixteenth, Auto] {
        let mut song = Song::new("cp-small", vec![vec![note(1, 7975, 9575)], apart_notes()]);
        let mut analysis = some(analysis_in(&song.doc, OTHER), "解析結果").clone();
        analysis.phrases = Vec::new();
        song.doc = some(
            song.doc.with_track_analysis(OTHER, Some(analysis)),
            "解析結果",
        );
        let plan = song.correct(1.0, resolution);
        let (status, moved, value) = match resolution {
            Auto => (CannotEstimate, 0, None),
            _ => (Corrected, 1, Some((8192, 1600))),
        };
        assert_eq!(
            plan.tracks,
            [result(VOCAL, status, moved, 0), result(OTHER, status, 0, 0)],
        );
        assert_eq!(song.values(VOCAL), [value]);
        let record = value.map(|_| timing_record(0.0, Sixteenth));
        assert_eq!(song.record(VOCAL), record);
        assert_eq!(song.record(OTHER), record);
    }
}

// ---- V14: 選んだ音符だけの補正の記録 ----

/// 音符 1 と 2 (16 分の線から +217 と -217) を 100% で補正した後、小節の頭を 256 フレーム後ろに動かした曲。
fn moved_lines_song(label: &str) -> Song {
    let notes = vec![note(1, 7975, 9575), note(2, 16601, 18201)];
    let mut song = Song::new(label, vec![notes]);
    song.correct(1.0, Sixteenth);
    song.set_tempo(Some(0.03125));
    assert!(has_timing_off_the_lines(&song.doc, &song.reg.registry));
    song
}

fn is_off(song: &Song) -> bool {
    has_timing_off_the_lines(&song.doc, &song.reg.registry)
}

#[test]
fn v14_the_old_record_stays_while_a_note_of_the_old_lines_remains() {
    let mut song = moved_lines_song("cp-v14-stays");
    song.correct_notes(VOCAL, &[1], 1.0, Sixteenth);
    // 256 + 1024 × 8 = 8448
    assert_eq!(
        song.values(VOCAL),
        [Some((8448, 1600)), Some((16384, 1600))]
    );
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
    assert!(is_off(&song));
    // 全体をかけ直すと消える
    song.correct(1.0, Sixteenth);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.03125, Sixteenth)));
    assert!(!is_off(&song));
}

#[test]
fn v14_the_record_is_replaced_when_no_other_note_of_the_old_lines_remains() {
    let replaced = Some(timing_record(0.03125, Sixteenth));
    // 対象の外の音符に値がない
    let mut song = moved_lines_song("cp-v14-cleared");
    song.clear(VOCAL, &[2]);
    song.correct_notes(VOCAL, &[1], 1.0, Sixteenth);
    assert_eq!(song.record(VOCAL), replaced);
    assert!(!is_off(&song));
    // 対象の外の音符は手で決めた音符
    let mut song = moved_lines_song("cp-v14-hand");
    song.edit(VOCAL, |note| {
        if note.id == NoteId(2) {
            note.timing.manual = Some(span(16384, 1600));
        }
    });
    song.correct_notes(VOCAL, &[1], 1.0, Sixteenth);
    assert_eq!(song.record(VOCAL), replaced);
    // 対象の外の音符が、この補正で今の値を置かれた位置に直されて、動いていない音符になる
    let notes = vec![
        quantized(note(1, 0, 1600), span(400, 1600)),
        note(2, 7975, 9575),
    ];
    let mut song = Song::new("cp-v14-settled", vec![notes]);
    let previous = BTreeMap::from([(
        VOCAL,
        TrackCorrection {
            key: Some(c_major()),
            timing: Some(timing_record(0.0, Sixteenth)),
        },
    )]);
    song.doc = song.doc.with_auto_pitch(Some(AutoPitchRecord {
        tracks: previous,
        reanalyzed: false,
    }));
    song.set_tempo(Some(0.03125));
    song.correct_notes(VOCAL, &[2], 1.0, Sixteenth);
    assert_eq!(song.values(VOCAL), [None, Some((8448, 1600))]);
    assert_eq!(song.record(VOCAL), replaced);
}

#[test]
fn v14_a_selection_adds_a_record_and_takes_the_common_resolution() {
    let mut song = moved_lines_song("cp-v14-common");
    song.set_tempo(Some(0.0));
    song.correct_notes(VOCAL, &[1], 1.0, Eighth);
    // 音符 2 が 16 分の線に合ったまま残るので、記録は共通の 8 分
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Eighth)));
    // 8 分の線が動かない変更ではずれない
    song.set_tempo(Some(0.25));
    assert!(!is_off(&song));
    song.set_tempo(Some(0.125));
    assert!(is_off(&song));
    // 記録がなければ、今の線と細かさを足す
    let notes = vec![note(1, 7975, 9575), note(2, 16601, 18201)];
    let mut song = Song::new("cp-v14-first", vec![notes]);
    song.correct_notes(VOCAL, &[1], 1.0, Eighth);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Eighth)));
}

// ---- f182: 選んだ音符が 1 つも動かない補正の記録 ----

/// 小節の頭が 0 秒でも 0.015625 秒でも、最も近い線から 64 フレームで、動かない音符。
fn stay_note() -> Note {
    note(1, 8256, 9856)
}

/// 小節の頭 0 秒では 16384、0.015625 秒では 16512 の線に合う音符。 テストでは手で位置を決める。
fn hand_note() -> Note {
    note(2, 16736, 18336)
}

/// 小節の頭 0 秒では 24576、0.015625 秒では 24704 の線に合う音符。
fn move_note() -> Note {
    note(3, 24928, 26528)
}

fn place_by_hand(song: &mut Song, id: u64, value: OutputSpan) {
    song.edit(VOCAL, |note| {
        if note.id == NoteId(id) {
            note.timing.manual = Some(value);
        }
    });
}

#[test]
fn f182_r1_a_correction_that_moves_nothing_keeps_the_record() {
    let head = || note(1, 8672, 10272);
    let hand = Some(span(16600, 1600));
    // (場合, 音符 2, 音符 2 を手で決める値, T, 音符 2 の聞こえる開始)
    let cases = [
        ("短い音符", note(2, 10272, 10912), None, 0, 9792),
        ("手で決めた音符", hand_note(), hand, 1, 16600),
        ("線に近い音符", note(2, 16448, 18048), None, 0, 16448),
        ("無音の音符", muted(note(2, 16864, 18464)), None, 0, 16864),
    ];
    for (name, second, hand, hand_placed, heard) in cases {
        let mut song = Song::new("cp-f182-r1", vec![vec![head(), second]]);
        song.correct(1.0, Sixteenth);
        if let Some(value) = hand {
            place_by_hand(&mut song, 2, value);
        }
        let values = song.values(VOCAL);
        let plan = song.correct_notes(VOCAL, &[2], 1.0, Eighth);
        assert_eq!(
            song.record(VOCAL),
            Some(timing_record(0.0, Sixteenth)),
            "{name}"
        );
        assert_eq!(
            plan.tracks,
            [result(VOCAL, Corrected, 0, hand_placed)],
            "{name}"
        );
        assert_eq!(song.values(VOCAL), values, "{name}");
        assert_eq!(song.pitches(VOCAL)[1], Some(6020.0), "{name}");
        assert_eq!(song.heard_start(VOCAL, 2), heard, "{name}");
        // 16 分の線 1 本分
        song.set_tempo(Some(0.125));
        assert!(!is_off(&song), "{name}");
    }
}

#[test]
fn f182_r2_nothing_moved_anywhere_keeps_the_record_or_its_absence() {
    let unmoved = vec![stay_note(), note(2, 16448, 18048)];
    // 音符 2 は手で決めた音符の後ろにつながり、前の補正の値 (+80) を持つので「今のまま」になる
    let held = vec![
        timed_by_hand(note(1, 8400, 10000), span(8400, 1600)),
        quantized(note(2, 10000, 11600), span(10080, 1600)),
    ];
    // (場合, 音符, 選んだ後も残る音符 2 の値)
    let cases = [
        ("動かない音符", unmoved, None),
        ("「今のまま」の音符", held, Some((10080, 1600))),
    ];
    for (name, notes, kept_value) in cases {
        for full in [true, false] {
            let what = format!("{name}、全体をかける {full}");
            let mut song = Song::new("cp-f182-r2", vec![notes.clone()]);
            if full {
                song.correct(1.0, Sixteenth);
            }
            song.set_tempo(Some(0.015625));
            let plan = song.correct_notes(VOCAL, &[2], 1.0, Eighth);
            assert_eq!(plan.tracks, [result(VOCAL, Corrected, 0, 0)], "{what}");
            let expected = full.then(|| timing_record(0.0, Sixteenth));
            assert_eq!(song.record(VOCAL), expected, "{what}");
            if let Some(value) = kept_value {
                assert_eq!(song.values(VOCAL)[1], Some(value), "{what}");
            }
        }
    }
}

#[test]
fn f182_r3_a_hand_placed_note_that_would_follow_the_new_lines_sets_the_record() {
    // (変える点, 全体をかける, 動く音符を足す, 手で決めた音符を無音にする, 選ぶ音符, 強さ, 今の記録になる)
    let cases = [
        ("なし", true, false, false, &[2][..], 1.0, true),
        (
            "動かない音符も選ぶ",
            true,
            false,
            false,
            &[1, 2][..],
            1.0,
            true,
        ),
        ("全体をかけない", false, false, false, &[2][..], 1.0, true),
        ("動く音符を足す", true, true, false, &[2][..], 1.0, false),
        ("動く量が -1", true, false, false, &[2][..], 0.004, true),
        ("動く量が 0", true, false, false, &[2][..], 0.002, false),
        ("「今のまま」", true, false, true, &[2][..], 1.0, false),
    ];
    for (name, full, other, mute, selected, strength, replaced) in cases {
        let mut notes = vec![stay_note(), hand_note()];
        if other {
            notes.push(move_note());
        }
        let mut song = Song::new("cp-f182-r3", vec![notes]);
        if full {
            song.correct(1.0, Sixteenth);
        }
        place_by_hand(&mut song, 2, span(16600, 1600));
        song.edit(VOCAL, |note| note.muted = mute && note.id == NoteId(2));
        song.set_tempo(Some(0.015625));
        let plan = song.correct_notes(VOCAL, selected, strength, Eighth);
        assert_eq!(plan.tracks, [result(VOCAL, Corrected, 0, 1)], "{name}");
        let expected = if replaced {
            timing_record(0.015625, Eighth)
        } else {
            timing_record(0.0, Sixteenth)
        };
        assert_eq!(song.record(VOCAL), Some(expected), "{name}");
        if strength == 1.0 && !mute {
            assert_eq!(song.values(VOCAL)[1], Some((16512, 1600)), "{name}");
        }
        if replaced {
            song.edit(VOCAL, |note| note.timing.manual = None);
            assert!(!is_off(&song), "{name}");
        }
    }
}

#[test]
fn f182_r4_the_old_record_reports_after_the_hand_value_is_removed() {
    // 自動の値で開始が動いている音符は、手で決めた音符 3 だけ
    let only_hand = vec![stay_note(), note(2, 9856, 10496), note(3, 16736, 18336)];
    // 音符 2 は前の補正の値で動いていて、手で決めた音符の後ろにつながるので「今のまま」になる
    let after_hand = vec![note(1, 8544, 10144), note(2, 10144, 10784)];
    // (場合, 音符, 手で決める音符, その値, 手の値を消す前にずれている)
    let cases = [
        (
            "動くのは手で決めた音符だけ",
            only_hand,
            3,
            span(16600, 1600),
            false,
        ),
        (
            "手で決めた音符の後ろの短い音符",
            after_hand,
            1,
            span(8192, 1600),
            true,
        ),
    ];
    for (name, notes, hand, value, off_before) in cases {
        let mut song = Song::new("cp-f182-r4", vec![notes]);
        song.correct(1.0, Sixteenth);
        place_by_hand(&mut song, hand, value);
        song.set_tempo(Some(0.015625));
        song.correct_notes(VOCAL, &[2], 1.0, Eighth);
        assert_eq!(
            song.record(VOCAL),
            Some(timing_record(0.0, Sixteenth)),
            "{name}"
        );
        assert_eq!(is_off(&song), off_before, "{name}");
        song.edit(VOCAL, |note| note.timing.manual = None);
        assert!(is_off(&song), "{name}");
    }
}

#[test]
fn f182_r5_a_moved_note_writes_the_record_with_unmoved_and_hand_placed_notes() {
    // (小節の頭, 選ばない動く音符を足す, 記録)
    let cases = [
        (0.015625, false, timing_record(0.015625, Eighth)),
        (0.015625, true, timing_record(0.0, Sixteenth)),
        (0.0, true, timing_record(0.0, Eighth)),
    ];
    for (bar_start, other, record) in cases {
        let what = format!("小節の頭 {bar_start}、足す音符 {other}");
        let mut notes = vec![stay_note(), hand_note(), move_note()];
        if other {
            notes.push(note(4, 33248, 34848));
        }
        let mut song = Song::new("cp-f182-r5", vec![notes]);
        song.correct(1.0, Sixteenth);
        place_by_hand(&mut song, 2, span(16600, 1600));
        song.set_tempo(Some(bar_start));
        let plan = song.correct_notes(VOCAL, &[1, 2, 3], 1.0, Eighth);
        assert_eq!(plan.tracks, [result(VOCAL, Corrected, 1, 1)], "{what}");
        assert_eq!(song.record(VOCAL), Some(record), "{what}");
    }
    // (強さ, K, 記録)。 音符 3 の動く量は 0 と -1
    let amounts = [
        (0.002, 0, timing_record(0.0, Sixteenth)),
        (0.004, 1, timing_record(0.015625, Eighth)),
    ];
    for (strength, moved, record) in amounts {
        let mut song = Song::new("cp-f182-r5-amount", vec![vec![stay_note(), move_note()]]);
        song.correct(1.0, Sixteenth);
        song.set_tempo(Some(0.015625));
        let plan = song.correct_notes(VOCAL, &[1, 3], strength, Eighth);
        assert_eq!(
            plan.tracks,
            [result(VOCAL, Corrected, moved, 0)],
            "{strength}"
        );
        assert_eq!(song.record(VOCAL), Some(record), "{strength}");
    }
}

// ---- V15: 解がないときと、計画を求められないとき ----

#[test]
fn v15_uneven_clusters_are_held_when_there_is_no_solution() {
    // 8000 Hz。 16 分の線は 1000 フレームごと。 1 つ目は曲の頭にあり、2 つ目は伸ばせない 320 フレームの音符
    let first = vec![
        muted(note(1, 0, 2520)),
        note(2, 2520, 2840),
        note(3, 2840, 5240),
        note(4, 9520, 11920),
    ];
    let other = vec![note(1, 9520, 11920)];
    let mut song = Song::at_rate("cp-v15", 8000, vec![first, other]);
    song.correct(1.0, Sixteenth);
    let after_first = [
        None,
        Some((2680, 320)),
        Some((3000, 2400)),
        Some((10000, 2400)),
    ];
    assert_eq!(song.values(VOCAL), after_first);
    // 1 つ目の無音を戻し、3 つ目を無音にしてかけ直す。 {1, 2} の動く量はそろっていない
    song.edit(VOCAL, |note| note.muted = note.id == NoteId(3));
    let plan = song.correct(1.0, Sixteenth);
    assert_eq!(
        plan.tracks,
        [
            result(VOCAL, Corrected, 1, 0),
            result(OTHER, Corrected, 1, 0),
        ]
    );
    assert_eq!(song.values(VOCAL), after_first);
    assert_eq!(song.values(OTHER), [Some((10000, 2400))]);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
}

#[test]
fn v15_notes_out_of_order_have_no_plan() {
    // フレーズが時間の順に並んでいない
    let later = quantized(note(2, 16600, 18200), span(16384, 1600));
    let earlier = timed_by_hand(note(1, 7975, 9575), span(7975, 1600));
    let disordered = |song: &mut Song| {
        let mut analysis = some(analysis_in(&song.doc, VOCAL), "解析結果").clone();
        analysis.phrases = analysis_of(vec![vec![later.clone()], vec![earlier.clone()]]).phrases;
        song.doc = some(
            song.doc.with_track_analysis(VOCAL, Some(analysis)),
            "解析結果",
        );
        song.doc = song.doc.with_auto_pitch(Some(AutoPitchRecord {
            tracks: BTreeMap::from([(
                VOCAL,
                TrackCorrection {
                    key: Some(c_major()),
                    timing: Some(timing_record(0.5, Eighth)),
                },
            )]),
            reanalyzed: false,
        }));
    };
    let mut song = Song::new("cp-v15-order", vec![apart_notes()]);
    disordered(&mut song);
    let plan = song.correct(1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, NoPlan, 0, 0)]);
    assert_eq!(song.values(VOCAL), [Some((16384, 1600)), None]);
    assert_eq!(song.pitches(VOCAL), [Some(6000.0); 2]);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.5, Eighth)));
    let plan = song.correct_notes(VOCAL, &[2], 1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, NoPlan, 0, 0)]);
    assert_eq!(song.values(VOCAL), [Some((16384, 1600)), None]);
    assert_eq!(song.pitches(VOCAL), [Some(6020.0), Some(6000.0)]);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.5, Eighth)));
    // 計画を通さないときは、そちらを先に当てる
    let plan = song.correct(0.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, ZeroStrength, 0, 1)]);
    assert_eq!(song.values(VOCAL), [None, None]);
    assert_eq!(song.record(VOCAL), None);
}

// ---- Session の口 ----

const TEMPO: TimingSettings = TimingSettings {
    strength: 1.0,
    resolution: Sixteenth,
};

/// 8192 Hz の音源を読み込み、カラオケと歌ってみたボーカル (`apart_notes`) の版を置いたセッション。
pub(crate) struct Fixture {
    // セッション (メモリマップを持つ) を、一時フォルダより先に解放する
    pub(crate) session: Session,
    pub(crate) source: SourceHash,
    _tmp: TempDir,
}

impl Fixture {
    pub(crate) fn new(label: &str) -> Fixture {
        let tmp = TempDir::new(label);
        let samples = vec![0i16; LEN as usize];
        let path = tmp.write("source.wav", &wav_pcm16(1, RATE, &samples));
        let mut session = Session::new(config(tmp.cache_dir()));
        load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        Fixture {
            session,
            source,
            _tmp: tmp,
        }
    }

    fn install(&mut self, karaoke: SourceHash) -> Document {
        self.install_notes(karaoke, apart_notes())
    }

    /// `notes` を歌ってみたボーカルに持つ版を置く。
    pub(crate) fn install_notes(&mut self, karaoke: SourceHash, notes: Vec<Note>) -> Document {
        let frames = self
            .session
            .insert_analysis_frames(frames_of(RATE, LEN, &notes));
        let mut analysis = analysis_of(vec![notes]);
        analysis.frames = frames;
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, karaoke, "k".to_string())
            .with_track_added(TrackRole::CoverVocal, self.source, "v".to_string());
        let doc = some(doc.with_track_analysis(VOCAL, Some(analysis)), "解析結果");
        let doc = with_tempo(&doc, Some(0.0)).with_key(Some(c_major()));
        self.session.reset_for_test(doc.clone());
        doc
    }
}

#[test]
fn planning_does_not_change_the_session_and_apply_is_one_undo_step() {
    let mut fixture = Fixture::new("cp-session");
    let before = fixture.install(fixture.source);
    let session = &mut fixture.session;
    let plan = some(
        session.plan_correction(PitchStrength::Amount(1.0), TEMPO),
        "全体の計画",
    );
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 4, 0)]);
    let notes = session.plan_correction_of_notes(VOCAL, &ids(&[1]), 1.0, TEMPO);
    assert_eq!(
        some(notes, "選んだ音符の計画").tracks,
        [result(VOCAL, Corrected, 1, 0)]
    );
    let clear = session.plan_clear_correction_of_notes(VOCAL, &ids(&[1]));
    assert!(clear.is_some());
    assert_eq!(**session.document(), before);
    assert_eq!(session.history_len(), 0);

    assert!(session.apply(plan.command));
    assert_eq!(session.history_len(), 1);
    let after = note_of(session.document(), VOCAL, 1);
    assert_eq!(after.center.auto, Some(Cents(6000.0)));
    assert_eq!(after.timing.quantize, Some(span(8192, 1600)));
    assert!(session.undo());
    assert_eq!(**session.document(), before);
}

#[test]
fn there_is_no_plan_during_a_transaction() {
    let mut fixture = Fixture::new("cp-session-transaction");
    fixture.install(fixture.source);
    let session = &mut fixture.session;
    let selected: BTreeSet<NoteId> = ids(&[1]);
    let plans = |session: &Session| {
        (
            session
                .plan_correction(PitchStrength::Amount(1.0), TEMPO)
                .is_some(),
            session
                .plan_correction_of_notes(VOCAL, &selected, 1.0, TEMPO)
                .is_some(),
            session
                .plan_clear_correction_of_notes(VOCAL, &selected)
                .is_some(),
        )
    };
    assert_eq!(plans(session), (true, true, true), "対照");
    assert!(session.begin_transaction());
    assert_eq!(plans(session), (false, false, false));
}

#[test]
fn the_session_has_no_tempo_without_the_karaoke_source() {
    let mut fixture = Fixture::new("cp-session-karaoke");
    fixture.install(hash(9));
    let plan = some(
        fixture
            .session
            .plan_correction(PitchStrength::Amount(1.0), TEMPO),
        "全体の計画",
    );
    assert_eq!(plan.tracks, [result(VOCAL, NoTempo, 0, 0)]);
}

// ---- V16: 計画の時間 (計測。 release で手で実行する) ----

/// 計測の曲のサンプルレート。 解析のフレームは 40 サンプル (5 ms) ごと。
const MEASURE_RATE: u32 = 8000;
const MEASURE_HOP: u32 = 40;
/// 1 つのフレーズにまとめる音符の数。
const MEASURE_PHRASE: usize = 8;
/// 1 つの設定を測る回数。
const MEASURE_RUNS: usize = 7;

/// xorshift64 の次の値。
fn next_random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// 計測の曲の音符。 120 BPM の 16 分の線 (1000 サンプルごと) の前後 40 ms に歌い出す 150〜450 ms の音符に、前の
/// 音符にくっついて続く音符 (100 ms 未満の 2 割と、それ以上の 1 割) を混ぜる。 `hand_tenth` なら 10 個に 1 個を、
/// 開始を 10 ms 後ろにした手で決めた音符にする。 種は固定で、同じ数なら同じ曲になる。
fn measured_notes(count: usize, hand_tenth: bool) -> Vec<Note> {
    let mut state = 0x5EED_F139_0268_0001u64;
    let mut end = 0u64;
    (0..count)
        .map(|index| {
            let kind = next_random(&mut state) % 10;
            let (start, len) = match kind {
                0 | 1 if index > 0 => (end, 400 + next_random(&mut state) % 241),
                2 if index > 0 => (end, 1200 + next_random(&mut state) % 2400),
                _ => {
                    let grid = (end + 400).div_ceil(1000) + next_random(&mut state) % 2;
                    let jitter = next_random(&mut state) % 641;
                    (
                        grid * 1000 + jitter - 320,
                        1200 + next_random(&mut state) % 2400,
                    )
                }
            };
            end = start + len;
            let note = note(index as u64 + 1, start, end);
            if hand_tenth && index % 10 == 9 {
                timed_by_hand(note, span(start as i64 + 80, len))
            } else {
                note
            }
        })
        .collect()
}

/// `notes` の中が有声、ほかが無音の、5 ms ごとの解析のフレームの値。
fn measured_frames(len: u64, notes: &[Note]) -> AnalysisFrames {
    let hop = u64::from(MEASURE_HOP);
    let count = usize::try_from(len.div_ceil(hop)).expect("フレームの数");
    let mut class = vec![FrameClass::Silence; count];
    for note in notes {
        let first = note.src.start.0.div_ceil(hop) as usize;
        let last = count.min(note.src.end.0.div_ceil(hop) as usize);
        class[first..last].fill(FrameClass::Voiced);
    }
    let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
    let frames = AnalysisFrames::new(
        MEASURE_RATE,
        MEASURE_HOP,
        1,
        class
            .iter()
            .map(|class| voiced(class).then_some(Cents(6000.0)))
            .collect(),
        vec![None; count],
        class
            .iter()
            .map(|class| if voiced(class) { 1.0 } else { 0.0 })
            .collect(),
        class
            .iter()
            .map(|class| if voiced(class) { -10.0 } else { -60.0 })
            .collect(),
        class,
    );
    some(frames, "解析のフレームの値")
}

/// `plan_correction` (全体の補正の計画) と、全音符を選んだ `plan_correction_of_notes` の時間を測る。 計画を
/// コマンドとして適用する時間は含まない。 出力の `moved` と `hand` は、結果の K と T。
#[test]
#[ignore = "計測。 release で `--ignored` を付けて手で実行する"]
fn measure_correction_plan() {
    println!("kind notes resolution hand_percent min_ms median_ms status moved hand");
    for count in [750usize, 1500, 3000, 6000, 12000] {
        for hand_tenth in [false, true] {
            let notes = measured_notes(count, hand_tenth);
            let len = notes.last().map_or(0, |note| note.src.end.0) + 8000;
            let reg = registry_with("cp-measure", &[(1, MEASURE_RATE, len)]);
            let mut store = AnalysisStore::default();
            let selected: BTreeSet<NoteId> = notes.iter().map(|note| note.id).collect();
            let mut analysis =
                analysis_of(notes.chunks(MEASURE_PHRASE).map(<[Note]>::to_vec).collect());
            analysis.frames = store.insert(measured_frames(len, &notes));
            let doc = Document::new()
                .with_track_added(TrackRole::Karaoke, hash(1), "k".to_string())
                .with_track_added(TrackRole::CoverVocal, hash(1), "v".to_string());
            let doc = some(doc.with_track_analysis(VOCAL, Some(analysis)), "解析結果");
            let doc = with_tempo(&doc, Some(0.0)).with_key(Some(c_major()));
            for (resolution, name) in [(Auto, "auto"), (Sixteenth, "16th")] {
                let timing = TimingSettings {
                    strength: 1.0,
                    resolution,
                };
                for kind in ["all", "selected"] {
                    let mut times = Vec::with_capacity(MEASURE_RUNS);
                    let mut result = None;
                    for _ in 0..MEASURE_RUNS {
                        let start = Instant::now();
                        let plan = if kind == "all" {
                            plan_correction(
                                &doc,
                                &reg.registry,
                                &store,
                                PitchStrength::Amount(1.0),
                                timing,
                            )
                        } else {
                            plan_correction_of_notes(
                                &doc,
                                &reg.registry,
                                &store,
                                VOCAL,
                                &selected,
                                1.0,
                                timing,
                            )
                        };
                        let plan = std::hint::black_box(plan);
                        times.push(start.elapsed());
                        result = plan.map(|plan| plan.tracks[0]);
                    }
                    let time = summarize(times);
                    let result = some(result, "計画");
                    println!(
                        "{kind} {count} {name} {} {:.3} {:.3} {:?} {} {}",
                        if hand_tenth { 10 } else { 0 },
                        time.min.as_secs_f64() * 1000.0,
                        time.median.as_secs_f64() * 1000.0,
                        result.status,
                        result.moved,
                        result.hand_placed,
                    );
                }
            }
        }
    }
}

// ---- f211: 音の高さを補正しない (`PitchStrength::Off`) ----

#[test]
fn off_clears_pitch_values_and_holds_and_writes_timing() {
    // 1 つ目の音符は手で直してあるので、補正すると保留の印が付く
    let notes = |held: usize| {
        let mut notes = apart_notes();
        notes[held].modulation_scale.manual = Some(0.5);
        notes
    };
    let mut fixture = Fixture::new("cp-off-session");
    let doc = fixture.install_notes(fixture.source, notes(0));
    let mut second = some(analysis_in(&doc, VOCAL), "解析結果").clone();
    second.phrases = analysis_of(vec![notes(1)]).phrases;
    let doc = doc.with_track_added(TrackRole::CoverVocal, fixture.source, "v2".to_string());
    let doc = some(doc.with_track_analysis(OTHER, Some(second)), "解析結果");
    fixture.session.reset_for_test(doc.clone());
    let session = &mut fixture.session;
    let timing = TimingSettings {
        strength: 0.5,
        resolution: Sixteenth,
    };
    let quantizes = |doc: &Document, track| -> Vec<Option<OutputSpan>> {
        let notes = track_notes(doc, track);
        notes.iter().map(|note| note.timing.quantize).collect()
    };
    let expected = [8084, 16492, 24336, 33008].map(|start| Some(span(start, 1600)));
    let holds = |doc: &Document, track| -> Vec<bool> {
        let notes = track_notes(doc, track);
        notes
            .iter()
            .map(|note| note.pitch_correction_held)
            .collect()
    };

    // 前の補正がなくても、タイミングの値を書く
    let plan = some(
        session.plan_correction(PitchStrength::Off, timing),
        "全体の計画",
    );
    assert!(session.apply(plan.command));
    for track in [VOCAL, OTHER] {
        assert_eq!(quantizes(session.document(), track), expected);
        for note in track_notes(session.document(), track) {
            assert_eq!(note.center.auto, None);
        }
    }
    assert!(session.undo());

    let plan = some(
        session.plan_correction(PitchStrength::Amount(0.8), timing),
        "全体の計画",
    );
    assert!(session.apply(plan.command));
    let before = (**session.document()).clone();
    assert_eq!(holds(&before, VOCAL), [true, false, false, false]);
    assert_eq!(holds(&before, OTHER), [false, true, false, false]);
    assert_eq!(note_of(&before, VOCAL, 2).center.auto, Some(Cents(6008.0)));

    let plan = some(
        session.plan_correction(PitchStrength::Off, timing),
        "全体の計画",
    );
    assert_eq!(
        plan.tracks,
        [
            result(VOCAL, Corrected, 4, 0),
            result(OTHER, Corrected, 4, 0)
        ]
    );
    assert!(session.apply(plan.command));
    assert_eq!(session.history_len(), 2);
    for track in [VOCAL, OTHER] {
        assert_eq!(holds(session.document(), track), [false; 4]);
        assert_eq!(quantizes(session.document(), track), expected);
        for note in track_notes(session.document(), track) {
            assert_eq!(note.center.auto, None);
        }
    }
    assert!(session.undo());
    assert_eq!(**session.document(), before, "1 回の Undo で補正の前に戻る");
}

#[test]
fn off_drops_the_record_when_no_value_is_left() {
    // 動く音符がない (すべて 16 分の線の上)
    let on_lines = vec![note(1, 8192, 9792), note(2, 16384, 17984)];
    let mut song = Song::new("cp-off-still", vec![on_lines]);
    song.correct(1.0, Sixteenth);
    assert!(song.doc.auto_pitch().is_some());
    let plan = song.correct_off(1.0, Sixteenth);
    assert_eq!(plan.tracks, [result(VOCAL, Corrected, 0, 0)]);
    assert_eq!(song.values(VOCAL), [None; 2]);
    assert_eq!(song.pitches(VOCAL), [None; 2]);
    assert_eq!(song.doc.auto_pitch(), None);

    // タイミングの値を持つ音符が 1 つ残れば、記録はある
    let one_off = vec![note(1, 7975, 9575), note(2, 16384, 17984)];
    let mut song = Song::new("cp-off-one", vec![one_off]);
    song.correct(1.0, Sixteenth);
    song.correct_off(1.0, Sixteenth);
    assert_eq!(song.values(VOCAL), [Some((8192, 1600)), None]);
    assert_eq!(song.pitches(VOCAL), [None; 2]);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));

    // テンポがない、推定できない
    let cases = [
        ("テンポなし", Sixteenth, None, NoTempo),
        ("推定できない", Auto, Some(0.0), CannotEstimate),
    ];
    for (name, resolution, tempo, status) in cases {
        let mut song = corrected_song("cp-off-lost");
        song.set_tempo(tempo);
        let plan = song.correct_off(1.0, resolution);
        assert_eq!(plan.tracks, [result(VOCAL, status, 0, 1)], "{name}");
        assert_eq!(song.values(VOCAL), [None; 3], "{name}");
        assert_eq!(song.pitches(VOCAL), [None; 3], "{name}");
        assert_eq!(song.doc.auto_pitch(), None, "{name}");
    }
}
