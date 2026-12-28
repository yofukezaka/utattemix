//! タイミングの補正の計画。 design doc (Phase 3 の 4 回目) の `### 補正の計画`・`### 補正の記録と知らせ`・
//! `### 補正の実行`。
//!
//! 版は変えず、4 つの補正のコマンドに渡す値と、結果の数を返す。 音高の値はコマンドが求めるので、ここでは扱わない。
//! `doc` を受け取るのは、手の値を消した版からも計画を求められるようにするためである。 手で直した値の上書きの計画
//! (`plan_overwrite`・`plan_overwrite_of_notes`) は、その版で同じ計画を求めて、上書きの 2 つのコマンドにする。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use vox_model::{
    AnalysisFrames, BeatResolution, Document, Grid, Note, NoteId, OutputSpan, Phrase,
    QuantizeCluster, Seconds, Source, TimeMapInput, TimeMapParams, Track, TrackId, TrackRole,
    TrackTimebase, VocalAnalysis, plan_quantizes, settle_quantizes,
};

use crate::analysis_store::AnalysisStore;
use crate::beat_estimate::EstimateSettings;
use crate::beat_target::{BeatTarget, TargetStatus, beat_targets, note_clusters};
use crate::command::{
    Command, NoteTargets, TimingCorrection, TimingRecordChange, cover_vocal_analysis,
    replace_notes, track_sample_rate,
};
use crate::note_edit::{clear_manual_edits, without_quantizes};
use crate::pitch_correction::{PitchStrength, selected_analysis};
use crate::registry::SourceRegistry;
use crate::tempo_edit::grid_of;
use crate::timing_record::{current_record, moved_by_auto, record_after_selected};

/// タイミングの補正のかけ方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimingSettings {
    /// 0.0 以上 1.0 以下に寄せる。 0.0 は `しない`。
    pub strength: f64,
    pub resolution: BeatResolution,
}

/// トラックのタイミングの補正の結果の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingStatus {
    Corrected,
    ZeroStrength,
    NoTempo,
    CannotEstimate,
    NoFrames,
    NoPlan,
}

/// トラックごとの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackTimingResult {
    pub track: TrackId,
    pub status: TimingStatus,
    /// 動かした音符の数 (K)。
    pub moved: usize,
    /// 対象のうち手で決めた音符の数 (T)。 `NoFrames` と `NoPlan` では 0。
    pub hand_placed: usize,
}

/// 補正の計画。
#[derive(Debug, Clone, PartialEq)]
pub struct CorrectionPlan {
    pub command: Command,
    pub tracks: Vec<TrackTimingResult>,
}

/// 手で直した値の上書きの計画。
#[derive(Debug, Clone, PartialEq)]
pub struct OverwritePlan {
    /// `command` は `OverwriteManualEdits` か `OverwriteManualEditsOfNotes`。
    pub correction: CorrectionPlan,
    /// 対象の手の値を消した後の版。 結果の数と文はこの版から作る。
    pub cleared: Document,
}

/// 全体の補正の計画。 `pitch` は音の高さの扱いで、タイミングの計画には影響しない。 補正率か強さが有限でないとき、
/// 解析結果のある歌ってみたボーカルのどれにも音符がないときは `None`。 音源が登録簿にないトラックは、`timings` にも `tracks` にも入れない。
pub(crate) fn plan_correction(
    doc: &Document,
    registry: &SourceRegistry,
    frames: &AnalysisStore,
    pitch: PitchStrength,
    timing: TimingSettings,
) -> Option<CorrectionPlan> {
    let timing = normalized(pitch, timing)?;
    let analyzed: Vec<(&Track, &VocalAnalysis)> = doc
        .tracks()
        .iter()
        .filter(|track| track.role == TrackRole::CoverVocal)
        .filter_map(|track| Some((&**track, track.analysis.as_ref()?)))
        .collect();
    if analyzed
        .iter()
        .all(|(_, analysis)| analysis.phrases.is_empty())
    {
        return None;
    }
    let grid = grid_of(doc, registry);
    let mut timings = Vec::new();
    let mut tracks = Vec::new();
    for (track, analysis) in analyzed {
        let Some(source) = registry.get(&track.source) else {
            continue;
        };
        let target = TrackInput::new(frames, track, analysis, source);
        let planned = target.plan(grid.as_ref(), timing, None);
        let record = match planned.status {
            TimingStatus::Corrected => {
                TimingRecordChange::Set(current_record(doc, registry, track, timing.resolution))
            }
            TimingStatus::ZeroStrength | TimingStatus::NoTempo | TimingStatus::CannotEstimate => {
                TimingRecordChange::Set(None)
            }
            TimingStatus::NoFrames | TimingStatus::NoPlan => TimingRecordChange::Keep,
        };
        tracks.push(planned.result(track.id));
        let correction = TimingCorrection {
            quantizes: planned.quantizes,
            record,
        };
        timings.push((track.id, correction));
    }
    Some(CorrectionPlan {
        command: Command::ApplyPitchCorrection { pitch, timings },
        tracks,
    })
}

/// 選んだ音符の補正の計画。 `amount` か強さが有限でないとき、コマンドが何もしないとき (歌ってみたボーカルで解析結果を
/// 持つトラックでない、`notes` が空か知らない音符を含む、音源が登録簿にない) は `None`。
pub(crate) fn plan_correction_of_notes(
    doc: &Document,
    registry: &SourceRegistry,
    frames: &AnalysisStore,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
    amount: f64,
    timing: TimingSettings,
) -> Option<CorrectionPlan> {
    let timing = normalized(PitchStrength::Amount(amount), timing)?;
    let analysis = selected_analysis(doc, track, notes)?;
    let found = doc
        .tracks()
        .iter()
        .find(|candidate| candidate.id == track)?;
    let source = registry.get(&found.source)?;
    let grid = grid_of(doc, registry);
    let target = TrackInput::new(frames, found, analysis, source);
    let planned = target.plan(grid.as_ref(), timing, Some(notes));
    let record = match planned.status {
        TimingStatus::Corrected if planned.rewrites_record() => record_after_selected(
            doc,
            registry,
            found,
            timing.resolution,
            planned.others_moved,
        ),
        _ => TimingRecordChange::Keep,
    };
    let result = planned.result(track);
    let correction = TimingCorrection {
        quantizes: planned.quantizes,
        record,
    };
    Some(CorrectionPlan {
        command: Command::ApplyPitchCorrectionToNotes {
            track,
            notes: notes.clone(),
            amount,
            timing: Some(correction),
        },
        tracks: vec![result],
    })
}

/// 全体の上書きの計画。 対象の手の値を消した版で `plan_correction` を求め、コマンドを上書きのコマンドにする。
/// 計画を作らない条件は `plan_correction` と同じ。
pub(crate) fn plan_overwrite(
    doc: &Document,
    registry: &SourceRegistry,
    frames: &AnalysisStore,
    pitch: PitchStrength,
    timing: TimingSettings,
) -> Option<OverwritePlan> {
    let mut cleared = doc.clone();
    for track in doc.tracks() {
        cleared = without_manual_edits(cleared, registry, track.id, NoteTargets::All);
    }
    let mut correction = plan_correction(&cleared, registry, frames, pitch, timing)?;
    let Command::ApplyPitchCorrection { pitch, timings } = correction.command else {
        return None;
    };
    correction.command = Command::OverwriteManualEdits { pitch, timings };
    Some(OverwritePlan {
        correction,
        cleared,
    })
}

/// 選んだ音符の上書きの計画。 `plan_overwrite` と同じく、手の値を消した版で `plan_correction_of_notes` を求める。
pub(crate) fn plan_overwrite_of_notes(
    doc: &Document,
    registry: &SourceRegistry,
    frames: &AnalysisStore,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
    amount: f64,
    timing: TimingSettings,
) -> Option<OverwritePlan> {
    let selected: HashSet<NoteId> = notes.iter().copied().collect();
    let cleared = without_manual_edits(doc.clone(), registry, track, NoteTargets::Only(&selected));
    let mut correction =
        plan_correction_of_notes(&cleared, registry, frames, track, notes, amount, timing)?;
    let Command::ApplyPitchCorrectionToNotes {
        track,
        notes,
        amount,
        timing: Some(timing),
    } = correction.command
    else {
        return None;
    };
    correction.command = Command::OverwriteManualEditsOfNotes {
        track,
        notes,
        amount,
        timing,
    };
    Some(OverwritePlan {
        correction,
        cleared,
    })
}

/// トラック `track` の `targets` の音符の手の値を消した版 (`clear_manual_edits`)。 歌ってみたボーカルで解析結果を持つ
/// トラックでないときと、消す値がないときは `doc` のまま。 音源が登録簿にないトラックは補正できないので、消さない。
fn without_manual_edits(
    doc: Document,
    registry: &SourceRegistry,
    track: TrackId,
    targets: NoteTargets<'_>,
) -> Document {
    if track_sample_rate(&doc, registry, track).is_none() {
        return doc;
    }
    let Some(analysis) = cover_vocal_analysis(&doc, track) else {
        return doc;
    };
    let cleared = replace_notes(&doc, track, analysis, targets, |note| {
        let target = match targets {
            NoteTargets::All => true,
            NoteTargets::Only(set) => set.contains(&note.id),
        };
        if target {
            clear_manual_edits(note);
        }
    });
    cleared.unwrap_or(doc)
}

/// 選んだ音符の補正を消すコマンド。 歌ってみたボーカルで解析結果を持つトラックでない、`notes` が空か知らない音符を
/// 含むときは `None`。 音源が登録簿にないトラックは、まとまりが分からないので、自動の値は選んだ音符だけを消す。
pub(crate) fn plan_clear_correction_of_notes(
    doc: &Document,
    registry: &SourceRegistry,
    frames: &AnalysisStore,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
) -> Option<Command> {
    let analysis = selected_analysis(doc, track, notes)?;
    let found = doc
        .tracks()
        .iter()
        .find(|candidate| candidate.id == track)?;
    let quantizes = match registry.get(&found.source) {
        Some(source) => {
            let input = TrackInput::new(frames, found, analysis, source);
            let targets = cleared_timing_targets(&input.notes, Some(source.sample_rate), notes);
            input.cleared_quantizes(&targets)
        }
        None => analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .filter(|note| notes.contains(&note.id) && note.timing.quantize.is_some())
            .map(|note| (note.id, None))
            .collect(),
    };
    Some(Command::ClearPitchCorrectionOfNotes {
        track,
        notes: notes.clone(),
        quantizes,
    })
}

/// 選んだ音符の補正を消すと値が消えるか (`plan_clear_correction_of_notes` のコマンドが消す値があるか)。 消すタイミングの
/// 対象は計画と同じで、時間マップは解かないので、毎フレーム呼べる。
pub(crate) fn can_clear_correction_of_notes(
    doc: &Document,
    registry: &SourceRegistry,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
) -> bool {
    let Some(analysis) = selected_analysis(doc, track, notes) else {
        return false;
    };
    let Some(found) = doc.tracks().iter().find(|candidate| candidate.id == track) else {
        return false;
    };
    let all: Vec<&Note> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .collect();
    let sample_rate = registry.get(&found.source).map(|source| source.sample_rate);
    all.iter()
        .zip(cleared_timing_targets(&all, sample_rate, notes))
        .any(|(note, target)| {
            (notes.contains(&note.id) && note.center.auto.is_some())
                || (target && note.timing.quantize.is_some())
        })
}

/// 音符ごとの、先頭が `selected` にあるまとまりの音符か。
fn cluster_targets(notes: &[&Note], sample_rate: u32, selected: &BTreeSet<NoteId>) -> Vec<bool> {
    let mut targets = vec![false; notes.len()];
    for cluster in note_clusters(notes, sample_rate) {
        if selected.contains(&notes[cluster.notes.start].id) {
            targets[cluster.notes].fill(true);
        }
    }
    targets
}

/// 選んだ音符の補正を消すときに、音符ごとの、タイミングの自動の値を消す対象か。 選んだ音符と、先頭を選んだまとまりの
/// 残りの音符。 音源が登録簿にない (`sample_rate` が `None`) ときは、まとまりが分からないので、選んだ音符だけ。
fn cleared_timing_targets(
    notes: &[&Note],
    sample_rate: Option<u32>,
    selected: &BTreeSet<NoteId>,
) -> Vec<bool> {
    let mut targets = match sample_rate {
        Some(sample_rate) => cluster_targets(notes, sample_rate, selected),
        None => vec![false; notes.len()],
    };
    // 後ろの短い音符だけを選んだときも、その音符の値は消す
    for (target, note) in targets.iter_mut().zip(notes) {
        *target |= selected.contains(&note.id);
    }
    targets
}

/// 強さを 0.0 以上 1.0 以下に寄せた設定。 補正率か強さが有限でなければ `None` (補正率はコマンドが寄せる)。
/// 音の高さを補正しないとき (`PitchStrength::Off`) は、補正率がないので強さだけを調べる。
fn normalized(pitch: PitchStrength, timing: TimingSettings) -> Option<TimingSettings> {
    let bad_amount = matches!(pitch, PitchStrength::Amount(amount) if !amount.is_finite());
    if bad_amount || !timing.strength.is_finite() {
        return None;
    }
    Some(TimingSettings {
        strength: timing.strength.clamp(0.0, 1.0),
        ..timing
    })
}

/// まとまりの狙いの、動く量 (フレーム)。 `at` は先頭の補正前の位置。 無音のまとまりは `None`。
pub(crate) fn quantize_aim(
    target: BeatTarget,
    at: Seconds,
    strength: f64,
    timebase: TrackTimebase,
) -> Option<i64> {
    match target {
        BeatTarget::At(goal) => {
            let offset = Seconds(strength * (goal.0 - at.0));
            Some(timebase.frame_at(offset).0)
        }
        BeatTarget::Stay => Some(0),
        BeatTarget::NoAim => None,
    }
}

/// 1 つのトラックの計画の材料。
struct TrackInput<'a> {
    analysis: &'a VocalAnalysis,
    /// 全音符。 元音源時刻の順 (壊れた値では順でないことがある)。
    notes: Vec<&'a Note>,
    frames: &'a AnalysisStore,
    source: &'a Source,
    timebase: TrackTimebase,
}

/// 1 つのトラックの計画。
struct Planned {
    status: TimingStatus,
    /// 書く自動の値 (`None` は消す)。
    quantizes: Vec<(NoteId, Option<OutputSpan>)>,
    moved: usize,
    hand_placed: usize,
    /// 補正の後に、対象でない音符のうち、手で決めた音符を除いて、自動の値で開始が動いているものがある。
    others_moved: bool,
    /// 対象の手で決めた音符のうち、今のままにせず、動く量が 0 でないものがある。 手の値を消すと新しい線の位置に戻る。
    hand_placed_moved: bool,
}

impl Planned {
    /// 値を変えない結果。 K と T には数えない。
    fn untouched(status: TimingStatus) -> Planned {
        Planned {
            status,
            quantizes: Vec::new(),
            moved: 0,
            hand_placed: 0,
            others_moved: false,
            hand_placed_moved: false,
        }
    }

    /// 選んだ音符の補正で、タイミングの記録を書き換えるか。
    /// K が 1 以上、または、`others_moved` が偽で `hand_placed_moved` が真のとき。
    fn rewrites_record(&self) -> bool {
        self.moved > 0 || (!self.others_moved && self.hand_placed_moved)
    }

    fn result(&self, track: TrackId) -> TrackTimingResult {
        TrackTimingResult {
            track,
            status: self.status,
            moved: self.moved,
            hand_placed: self.hand_placed,
        }
    }
}

impl<'a> TrackInput<'a> {
    fn new(
        frames: &'a AnalysisStore,
        track: &Track,
        analysis: &'a VocalAnalysis,
        source: &'a Source,
    ) -> TrackInput<'a> {
        TrackInput {
            analysis,
            notes: analysis
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .collect(),
            frames,
            source,
            timebase: TrackTimebase::new(source.sample_rate, track.offset),
        }
    }

    /// `selected` が `None` なら全体、`Some` なら選んだ音符の計画。
    fn plan(
        &self,
        grid: Option<&Grid>,
        timing: TimingSettings,
        selected: Option<&BTreeSet<NoteId>>,
    ) -> Planned {
        let targets = match selected {
            Some(selected) => cluster_targets(&self.notes, self.timebase.sample_rate(), selected),
            None => vec![true; self.notes.len()],
        };
        if timing.strength == 0.0 {
            return self.cleared(TimingStatus::ZeroStrength, &targets);
        }
        let lines = beat_targets(
            &self.notes,
            self.timebase,
            grid,
            timing.resolution,
            &EstimateSettings::default(),
        );
        match lines.status {
            TargetStatus::NoTempo => return self.cleared(TimingStatus::NoTempo, &targets),
            TargetStatus::CannotEstimate => {
                return self.cleared(TimingStatus::CannotEstimate, &targets);
            }
            TargetStatus::Found => {}
        }
        let Some(frames) = self.frames.get(&self.analysis.frames) else {
            return Planned::untouched(TimingStatus::NoFrames);
        };
        let clusters: Vec<QuantizeCluster> = lines
            .clusters
            .into_iter()
            .map(|found| {
                let notes = found.cluster.notes;
                let at = self
                    .timebase
                    .seconds_at_source(self.notes[notes.start].src.start);
                let aim = targets[notes.start]
                    .then(|| quantize_aim(found.target, at, timing.strength, self.timebase))
                    .flatten();
                QuantizeCluster { notes, aim }
            })
            .collect();
        let params = TimeMapParams::default();
        let input = self.time_map_input(&self.analysis.phrases, Some(&frames), &params);
        let Some(plan) = plan_quantizes(&input, &clusters) else {
            return Planned::untouched(TimingStatus::NoPlan);
        };
        // `plan.notes` は `self.notes` と同じ順。 対象でない音符と無音の音符は、今のままになる
        let moved = plan
            .notes
            .iter()
            .zip(&self.notes)
            .filter(|(planned, note)| {
                !planned.held && planned.offset != 0 && note.timing.manual.is_none()
            })
            .count();
        let written: HashMap<NoteId, Option<OutputSpan>> = plan.quantizes.iter().copied().collect();
        let others_moved = self.notes.iter().zip(&targets).any(|(note, &target)| {
            let value = written
                .get(&note.id)
                .copied()
                .unwrap_or(note.timing.quantize);
            !target && moved_by_auto(note, value)
        });
        let hand_placed_moved =
            plan.notes
                .iter()
                .zip(&self.notes)
                .zip(&targets)
                .any(|((planned, note), &target)| {
                    target && !planned.held && planned.offset != 0 && note.timing.manual.is_some()
                });
        Planned {
            status: TimingStatus::Corrected,
            quantizes: plan.quantizes,
            moved,
            hand_placed: self.hand_placed(&targets),
            others_moved,
            hand_placed_moved,
        }
    }

    /// 計画を通さず、対象の自動の値を消すだけの結果。
    fn cleared(&self, status: TimingStatus, targets: &[bool]) -> Planned {
        Planned {
            status,
            quantizes: self.cleared_quantizes(targets),
            moved: 0,
            hand_placed: self.hand_placed(targets),
            others_moved: false,
            hand_placed_moved: false,
        }
    }

    /// 対象の自動の値を消し、残りの音符は、消した版の P1 に合わせる直し (`settle_quantizes`) を書く値。
    fn cleared_quantizes(&self, targets: &[bool]) -> Vec<(NoteId, Option<OutputSpan>)> {
        let cleared: HashSet<NoteId> = self
            .notes
            .iter()
            .zip(targets)
            .filter(|&(_, &target)| target)
            .map(|(note, _)| note.id)
            .collect();
        let phrases = without_quantizes(&self.analysis.phrases, &cleared);
        let frames = self.frames.get(&self.analysis.frames);
        let params = TimeMapParams::default();
        let settled = settle_quantizes(&self.time_map_input(&phrases, frames.as_deref(), &params));
        self.notes
            .iter()
            .filter(|note| cleared.contains(&note.id) && note.timing.quantize.is_some())
            .map(|note| (note.id, None))
            .chain(settled)
            .collect()
    }

    fn time_map_input<'b>(
        &self,
        phrases: &'b [Arc<Phrase>],
        frames: Option<&'b AnalysisFrames>,
        params: &'b TimeMapParams,
    ) -> TimeMapInput<'b> {
        TimeMapInput {
            phrases,
            frames,
            source_len: self.source.frames,
            sample_rate: self.source.sample_rate,
            params,
        }
    }

    /// 対象の中の、手で決めた音符の数。
    fn hand_placed(&self, targets: &[bool]) -> usize {
        self.notes
            .iter()
            .zip(targets)
            .filter(|&(note, &target)| target && note.timing.manual.is_some())
            .count()
    }
}
