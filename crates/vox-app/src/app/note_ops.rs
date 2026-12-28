//! 音符の分割・結合・無音化 (f053) と、値を元に戻す操作。 S・J・Delete、「編集」メニュー、音符のメニューが呼ぶ。
//!
//! 操作が有効かどうかは、規則をここに書き直さず、分割と結合は計画 (`Session::plan_split`・`plan_merge`) がコマンドを返すか、
//! ほかの操作は、コマンドを今の版に試しに適用できるか (`Command::apply_to`) で決める (解析値に戻すコマンドは
//! `Session::plan_reset_to_analysis` で作る)。 分割と結合の計画と、解析値に戻すコマンドは、
//! 最後に作ったものを覚えて使い回す (`PlanMemo`)。
//! どの操作も、トランザクションの最中 (ドラッグ中など) は何もしない (`Session::apply` に溜めると、離した後に
//! 予期しない段が積まれる)。 操作を適用したら、そのまま選択を決める (消えた識別子は、あとの `refresh_note_selection` が外す)。

#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

use eframe::egui::{Pos2, Rect};
use vox_core::{
    Command, Document, FrameCount, MergeDecision, Note, NoteId, Session, SourceFrame,
    TimingSettings, TrackId,
};

use super::VoxApp;
use crate::auto_correction::timing_sentences;
use crate::messages::{MERGE_REFUSED_MESSAGE, MERGE_REFUSED_REASON};
use crate::note_select_tool::DrawableNote;
use crate::split_point::round_to_hop;
use crate::track_time::TrackTime;
use crate::vocal_editor::vocal_editor_target;

/// 選んだ音符に適用する操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectedOperation {
    /// 無音にする (`true`)・無音を解除する (`false`) (`Command::SetNotesMuted`)。
    SetMuted(bool),
    /// 描いたカーブを消す (`Command::ClearNoteCurves`)。
    ClearCurves,
    /// 開始位置と長さの手の値を消す (`Command::ResetNoteTimings`)。
    ResetTimings,
    /// 解析した値に戻す (`Command::ResetNotesToAnalysis`)。
    ResetToAnalysis,
}

/// 分割か結合の計画、または解析値に戻すコマンドのうち、最後に作ったもの 1 つ。 計画は音符が多いと数 ms から 0.1 秒ほど
/// かかるので、メニューを開いている間に毎フレーム求め直さない。 分割できない・結合できない・戻せないという結果も覚える。
/// `R` は、何を分けるか・まとめるか・戻すか。 `P` は計画の結果。
pub(super) struct PlanMemo<R, P> {
    last: RefCell<Option<(PlanBasis<R>, P)>>,
    /// 計画を作った回数。
    #[cfg(test)]
    builds: Cell<usize>,
}

/// 覚えた計画を使い回せる条件。 どれか 1 つでも変われば、作り直す。
struct PlanBasis<R> {
    /// 版。 `Arc::ptr_eq` で比べる (持っている間は、同じ番地に別の版が作られない)。
    document: Arc<Document>,
    /// トラックの音源のフレーム数とサンプルレート。 再リンクは版を変えずにこの値を置き換えうる (`TimeMapStore` も
    /// 比べる)。 音源の登録がなければ `None`。
    source: Option<(FrameCount, u32)>,
    /// 解析のフレームの値があるか。
    has_frames: bool,
    track: TrackId,
    request: R,
}

impl<R, P> Default for PlanMemo<R, P> {
    fn default() -> Self {
        PlanMemo {
            last: RefCell::new(None),
            #[cfg(test)]
            builds: Cell::new(0),
        }
    }
}

impl<R: PartialEq, P: Clone> PlanMemo<R, P> {
    /// `session` の今の版のトラック `track` への `request` の計画 (`get_for`)。
    fn get(&self, session: &Session, track: TrackId, request: R, plan: impl FnOnce(&R) -> P) -> P {
        let document = session.document();
        let found = document.tracks().iter().find(|found| found.id == track);
        let source = found
            .and_then(|found| session.registry().get(&found.source))
            .map(|source| (source.frames, source.sample_rate));
        let has_frames = found
            .and_then(|found| found.analysis.as_ref())
            .is_some_and(|analysis| session.analysis_frames(&analysis.frames).is_some());
        let basis = PlanBasis {
            document: Arc::clone(document),
            source,
            has_frames,
            track,
            request,
        };
        self.get_for(basis, plan)
    }

    /// `basis` の計画。 版 (`Arc` の同一性)、音源の値、解析のフレームの値の有無、トラック、`request` が前と同じなら、
    /// 覚えた結果を返す。 違えば `plan` で作って覚える。
    fn get_for(&self, basis: PlanBasis<R>, plan: impl FnOnce(&R) -> P) -> P {
        if let Some((last, planned)) = self.last.borrow().as_ref()
            && Arc::ptr_eq(&last.document, &basis.document)
            && last.source == basis.source
            && last.has_frames == basis.has_frames
            && last.track == basis.track
            && last.request == basis.request
        {
            return planned.clone();
        }
        let planned = plan(&basis.request);
        #[cfg(test)]
        self.builds.set(self.builds.get() + 1);
        *self.last.borrow_mut() = Some((basis, planned.clone()));
        planned
    }
}

/// カーブを描く操作が使う、表示対象のトラックの音符と換算の値。
pub(super) struct CurveDrawNotes {
    pub notes: Vec<DrawableNote>,
    /// 画面の位置から元音源時刻への換算。
    pub time: TrackTime,
    /// 解析のフレームのホップ (サンプル)。
    pub hop: u32,
    /// 右の領域 (前のフレームで置いたもの)。
    pub area: Rect,
}

impl VoxApp {
    /// 表示対象のトラックの、カーブを描く対象になる音符 (`rects` は `note_body_rects` の四角で、音符と同じ順)。 右の領域、
    /// 解析結果、音源、解析のフレームのどれかがなければ `None`。
    pub(super) fn curve_draw_notes(
        &self,
        target: Option<TrackId>,
        rects: &[(NoteId, Rect)],
    ) -> Option<CurveDrawNotes> {
        let area = self.layout.vocal_editor_area?;
        let document = self.session.document();
        let track = document
            .tracks()
            .iter()
            .find(|track| Some(track.id) == target)?;
        let analysis = track.analysis.as_ref()?;
        let time = self.track_time(track)?;
        let frames = self.session.analysis_frames(&analysis.frames)?;
        let notes = analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .zip(rects)
            .filter(|(note, (id, _))| note.id == *id)
            .map(|(note, (_, rect))| DrawableNote {
                id: note.id,
                left: rect.left(),
                right: rect.right(),
                src: note.src,
            })
            .collect();
        Some(CurveDrawNotes {
            notes,
            time,
            hop: frames.hop(),
            area,
        })
    }

    /// テストが、分割の計画と結合の計画を作った回数 (分割, 結合) を読む。
    #[cfg(test)]
    pub(crate) fn plan_builds(&self) -> (usize, usize) {
        (self.split_plan.builds.get(), self.merge_plan.builds.get())
    }

    /// テストが、解析値に戻すコマンドを作った回数を読む。
    #[cfg(test)]
    pub(crate) fn reset_plan_builds(&self) -> usize {
        self.reset_plan.builds.get()
    }

    /// `target` の音符 `note` を元音源時刻 `at` で分ける計画 (`Session::plan_split`)。
    fn planned_split(&self, target: TrackId, note: NoteId, at: SourceFrame) -> Option<Command> {
        self.split_plan
            .get(&self.session, target, (note, at), |&(note, at)| {
                self.session.plan_split(target, note, at)
            })
    }

    /// 選んだ音符を結合する計画 (`Session::plan_merge`) と、対象のトラック。 表示対象の音符を選んでいないときと、
    /// まとめる列がないなど、計画が何も返さないときは `None`。
    fn planned_merge(&self) -> Option<(TrackId, MergeDecision)> {
        let (target, notes) = self.selected_notes_of_target()?;
        let decision = self.merge_plan.get(&self.session, target, notes, |notes| {
            let notes: Vec<NoteId> = notes.iter().copied().collect();
            self.session.plan_merge(target, &notes)
        })?;
        Some((target, decision))
    }

    /// 選んだ音符を結合できない理由の文。 まとめる列はあるが、後ろの手で決めた音符が値の位置から遠ざかるか、
    /// まとめた音符の終わりが動けず書く位置に置けないときだけ `Some`。 選べない「結合」「音符を結合」のホバーの理由の
    /// 1 つになる (`merge_availability`)。
    pub(super) fn merge_refusal(&self) -> Option<&'static str> {
        matches!(
            self.planned_merge(),
            Some((_, MergeDecision::MovesHandPlacedNote))
        )
        .then_some(MERGE_REFUSED_REASON)
    }

    /// 画面の位置 `pos` の下の音符と、そこで分割する位置 (元音源時刻) を返す。 `pos` が音符の領域の中 (欄の上を除く) で、音符の本体の上にあり
    /// (重なるときは後に描いた音符)、位置を元音源時刻にして、最も近い解析のフレームの境 (ホップの整数倍。 ちょうど中間は後ろ) に
    /// 丸めたものが音符の `src` の内側にあり、分割の計画がコマンドを返すときだけ `Some`。 解析のフレームを得られないときも `None`。
    /// S と、音符のメニューの「ここで分割」が使う。
    pub(crate) fn split_target_at(&self, pos: Pos2) -> Option<(TrackId, NoteId, SourceFrame)> {
        let area = self
            .layout
            .vocal_editor_area
            .filter(|_| self.layout.over_note_area(pos))?;
        let (target, rects) = self.note_body_rects();
        let target = target?;
        let id = rects
            .iter()
            .rev()
            .find(|(_, rect)| rect.contains(pos))
            .map(|(id, _)| *id)?;
        let document = self.session.document();
        let track = document.tracks().iter().find(|track| track.id == target)?;
        let analysis = track.analysis.as_ref()?;
        let time = self.track_time(track)?;
        let frames = self.session.analysis_frames(&analysis.frames)?;
        // 画面の x → 右の領域の左端からの x → 出力秒 → 出力時刻 → (時間マップ) → 元音源時刻 → ホップの整数倍
        let seconds = self
            .timeline
            .viewport
            .x_to_time(f64::from(pos.x - area.left()));
        let source_frame = time.source_frame_at(seconds)?;
        let at = round_to_hop(source_frame, frames.hop());
        let note = analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .find(|note| note.id == id)?;
        if !(note.src.start < at && at < note.src.end) {
            return None;
        }
        self.planned_split(target, id, at).map(|_| (target, id, at))
    }

    /// 画面の位置 `pos` の下の音符を、`split_target_at` の位置で分割する (S)。 適用して履歴を積んだら真。
    /// トランザクションの最中と、分割できないときは何もせず偽。
    pub(crate) fn split_note_at(&mut self, pos: Pos2) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let Some((target, note, at)) = self.split_target_at(pos) else {
            return false;
        };
        self.split_note(target, note, at)
    }

    /// `target` の音符 `note` を元音源時刻 `at` で分割できるか (分割の計画がコマンドを返すか)。 音符のメニューの
    /// 「ここで分割」が、開いたときに決めた分割の位置を、毎フレーム確かめるのに使う。
    pub(crate) fn can_split_note(&self, target: TrackId, note: NoteId, at: SourceFrame) -> bool {
        self.planned_split(target, note, at).is_some()
    }

    /// `target` の音符 `note` を元音源時刻 `at` で分割する。 分けた 2 つの音符を選び、起点を前の音符にする。
    /// 適用して履歴を積んだら真。 トランザクションの最中と、分割できないときは何もせず偽。
    pub(crate) fn split_note(&mut self, target: TrackId, note: NoteId, at: SourceFrame) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let Some(command) = self.planned_split(target, note, at) else {
            return false;
        };
        if !self.session.apply(command) {
            return false;
        }
        // 後ろの音符は、`at` から始まる音符 (識別子は、コマンドが振った新しいもの)
        let document = Arc::clone(self.session.document());
        let back = notes_of(&document, target)
            .into_iter()
            .find(|candidate| candidate.src.start == at)
            .map(|candidate| candidate.id);
        match back {
            Some(back) => self
                .selection
                .notes
                .select_notes(target, [note, back], note),
            None => self.selection.notes.select_only(target, note),
        }
        true
    }

    /// 選んだ音符のうち、接して並ぶ列を 1 つにまとめる (結合の計画の `Command::MergeNotes`)。 まとめた音符を選んだままにし
    /// (消えた識別子は外れる)、起点が消えたら、それを含んでいたまとめた音符を起点にする。 適用して履歴を積んだら真。
    /// トランザクションの最中と、結合できないときは適用せず偽。 後ろの手で決めた音符が値の位置から遠ざかるために
    /// 結合できないときは、ステータス表示に理由の文を出す。 ほかの原因では、出ている文も変えない。
    pub(crate) fn merge_selected_notes(&mut self) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let (target, command) = match self.planned_merge() {
            Some((target, MergeDecision::Merge(command))) => (target, command),
            // 来るのは J だけ (メニューの結合の項目は、このとき選べない)
            Some((_, MergeDecision::MovesHandPlacedNote)) => {
                self.set_operation_notice(Some(MERGE_REFUSED_MESSAGE.to_string()));
                return false;
            }
            None => return false,
        };
        let before = Arc::clone(self.session.document());
        let selected: Vec<NoteId> = self.selection.notes.ids().iter().copied().collect();
        let anchor = self.selection.notes.anchor();
        if !self.session.apply(command) {
            return false;
        }
        let after = Arc::clone(self.session.document());
        let present: BTreeSet<NoteId> = notes_of(&after, target).iter().map(|n| n.id).collect();
        let kept = selected.into_iter().filter(|id| present.contains(id));
        let new_anchor = anchor.and_then(|anchor| {
            if present.contains(&anchor) {
                return Some(anchor);
            }
            // 消えた起点の音符が (元音源時刻の上で) 入っていた、まとめた音符
            let start = notes_of(&before, target)
                .into_iter()
                .find(|note| note.id == anchor)?
                .src
                .start;
            notes_of(&after, target)
                .into_iter()
                .find(|note| note.src.start <= start && start < note.src.end)
                .map(|note| note.id)
        });
        match new_anchor {
            Some(anchor) => self.selection.notes.select_notes(target, kept, anchor),
            // 元から起点がないので、起点は変えない (`select_rect` は起点を変えない)
            None => self.selection.notes.select_rect(target, kept),
        }
        true
    }

    /// 選んだ音符の無音を `muted` にする (`Command::SetNotesMuted`)。 選択は変えない。 適用して履歴を積んだら真。
    /// トランザクションの最中と、どの音符も変わらないときは何もせず偽。
    pub(crate) fn set_selected_notes_muted(&mut self, muted: bool) -> bool {
        self.apply_to_selected_notes(SelectedOperation::SetMuted(muted))
    }

    /// 選んだ音符を結合できるか (「編集」メニューの「音符を結合」と、音符のメニューの「結合」の有効)。
    pub(crate) fn can_merge_selected_notes(&self) -> bool {
        matches!(self.planned_merge(), Some((_, MergeDecision::Merge(_))))
    }

    /// 選んだ音符の無音を `muted` にできるか。 `true` は「音符を無音化」「無音にする」(どれかが無音でない)、`false` は
    /// 「無音を解除」(どれかが無音) の有効。
    pub(crate) fn can_set_selected_notes_muted(&self, muted: bool) -> bool {
        self.selected_notes_command(SelectedOperation::SetMuted(muted))
            .is_some()
    }

    /// 選んだ音符の描いたカーブを消す (`Command::ClearNoteCurves`)。 選択は変えない。 適用して履歴を積んだら真。
    /// トランザクションの最中と、選んだ音符のどれも描いたカーブを持たないときは何もせず偽。
    pub(crate) fn clear_selected_curves(&mut self) -> bool {
        self.apply_to_selected_notes(SelectedOperation::ClearCurves)
    }

    /// 選んだ音符のどれかが描いたカーブを持つか (音符のメニューの「描いたカーブを消す」の有効)。
    pub(crate) fn can_clear_selected_curves(&self) -> bool {
        self.selected_notes_command(SelectedOperation::ClearCurves)
            .is_some()
    }

    /// 選んだ音符の開始位置と長さの手の値を消す (`Command::ResetNoteTimings`)。 選択は変えない。 適用して履歴を積んだら真。
    /// トランザクションの最中と、選んだ音符のどれも手の値を持たないときは何もせず偽。
    pub(crate) fn reset_selected_timings(&mut self) -> bool {
        self.apply_to_selected_notes(SelectedOperation::ResetTimings)
    }

    /// 選んだ音符のどれかが開始位置と長さの手の値を持つか (音符のメニューの「タイミングを元に戻す」の有効)。
    pub(crate) fn can_reset_selected_timings(&self) -> bool {
        self.selected_notes_command(SelectedOperation::ResetTimings)
            .is_some()
    }

    /// 選んだ音符を解析した値に戻す (`Command::ResetNotesToAnalysis`)。 選択は変えない。 適用して履歴を積んだら真。
    /// トランザクションの最中と、どの音符も変わらないときは何もせず偽。
    pub(crate) fn reset_selected_notes_to_analysis(&mut self) -> bool {
        self.apply_to_selected_notes(SelectedOperation::ResetToAnalysis)
    }

    /// 解析した値に戻すと変わる音符を選んでいるか (「編集」メニューの「音符を解析値に戻す」の有効)。
    pub(crate) fn can_reset_selected_notes_to_analysis(&self) -> bool {
        self.selected_notes_command(SelectedOperation::ResetToAnalysis)
            .is_some()
    }

    /// 選んだ音符を、「詳細」の補正率 (`correction_percent`)・タイミングの強さ (`timing_percent`)・細かさで補正する
    /// (`Session::plan_correction_of_notes` のコマンド)。 全体の補正の結果の行は変えず、タイミングの結果の文
    /// (`timing_sentences`) をステータス表示に出す (文がなければ、出ている文を消す)。 コマンドを適用して履歴を積んだら真。
    /// トランザクションの最中と、選んだ音符がない (表示対象のトラックの音符でない) ときは何もせず偽。
    pub(crate) fn apply_correction_to_selected_notes(&mut self) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let Some((track, notes)) = self.selected_notes_of_target() else {
            return false;
        };
        self.commit_pending_input();
        let (amount, timing) = self.selected_correction_settings();
        let Some(plan) = self
            .session
            .plan_correction_of_notes(track, &notes, amount, timing)
        else {
            return false;
        };
        // 文は、適用する前の版から作る
        let sentences = timing_sentences(self.session.committed_document(), &plan.tracks);
        let applied = self.session.apply(plan.command);
        // 適用した後の版といっしょに持つ (この操作自身の版の変化では消えない)
        self.set_operation_notice((!sentences.is_empty()).then(|| sentences.join("\n")));
        applied
    }

    /// 選んだ音符の補正に使う (音高の補正率, タイミングのかけ方)。 「詳細」の補正率とタイミングの強さと、共通の細かさ。
    pub(super) fn selected_correction_settings(&self) -> (f64, TimingSettings) {
        let timing = TimingSettings {
            strength: f64::from(self.timing_percent) / 100.0,
            resolution: self.correction_resolution,
        };
        (f64::from(self.correction_percent) / 100.0, timing)
    }

    /// 選んだ音符の補正の値を消す (`Session::plan_clear_correction_of_notes` のコマンド)。 全体の補正の結果の行は変えず、
    /// ステータス表示の文は消す。 コマンドを適用して履歴を積んだら真。 トランザクションの最中と、選んだ音符がない
    /// (表示対象のトラックの音符でない) ときは何もせず偽。
    pub(crate) fn clear_correction_of_selected_notes(&mut self) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let Some((track, notes)) = self.selected_notes_of_target() else {
            return false;
        };
        self.commit_pending_input();
        let Some(command) = self.session.plan_clear_correction_of_notes(track, &notes) else {
            return false;
        };
        let applied = self.session.apply(command);
        self.set_operation_notice(None);
        applied
    }

    /// `選択中の音符を補正` の有効。 表示対象のトラックの音符を 1 つ以上選んでいる。
    pub(crate) fn can_apply_correction_to_selected_notes(&self) -> bool {
        self.selected_notes_of_target().is_some()
    }

    /// `選択中の音符の補正を消す` の有効。 消すと値が消える (`Session::can_clear_correction_of_notes`)。
    pub(crate) fn can_clear_correction_of_selected_notes(&self) -> bool {
        self.selected_notes_of_target()
            .is_some_and(|(track, notes)| self.session.can_clear_correction_of_notes(track, &notes))
    }

    /// 表示対象のトラックと、そのトラックの音符として選んでいる音符の識別子。 選んでいる音符が表示対象のトラックのものでない、
    /// または 1 つもないときは `None`。
    pub(super) fn selected_notes_of_target(&self) -> Option<(TrackId, BTreeSet<NoteId>)> {
        let track = vocal_editor_target(self.selection.track, self.session.document())?;
        let notes = self.selection.notes.ids();
        (self.selection.notes.target() == Some(track) && !notes.is_empty())
            .then(|| (track, notes.clone()))
    }

    /// 選んだ音符に `operation` を適用する。 適用して履歴を積んだら真。 トランザクションの最中と、どの音符も変わらない
    /// ときは何もせず偽。
    fn apply_to_selected_notes(&mut self, operation: SelectedOperation) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        match self.selected_notes_command(operation) {
            Some((_, command)) => self.session.apply(command),
            None => false,
        }
    }

    /// 選んだ音符への `operation` のコマンドを、今の版に適用できるときだけ返す (対象のトラックも)。
    fn selected_notes_command(&self, operation: SelectedOperation) -> Option<(TrackId, Command)> {
        let document = self.session.document();
        let track = vocal_editor_target(self.selection.track, document)?;
        if self.selection.notes.target() != Some(track) {
            return None;
        }
        let notes: Vec<NoteId> = self.selection.notes.ids().iter().copied().collect();
        let command = match operation {
            SelectedOperation::SetMuted(muted) => Command::SetNotesMuted {
                track,
                notes,
                muted,
            },
            SelectedOperation::ClearCurves => Command::ClearNoteCurves { track, notes },
            SelectedOperation::ResetTimings => Command::ResetNoteTimings { track, notes },
            // 作るのに収め直しの計算が要るので、今の版に適用できるかの確かめまでを覚える
            SelectedOperation::ResetToAnalysis => {
                let selected = self.selection.notes.ids().clone();
                let command = self.reset_plan.get(&self.session, track, selected, |_| {
                    let command = self.session.plan_reset_to_analysis(track, &notes)?;
                    command
                        .apply_to(document, self.session.registry())
                        .map(|_| command)
                })?;
                return Some((track, command));
            }
        };
        command
            .apply_to(document, self.session.registry())
            .map(|_| (track, command))
    }
}

/// `document` の `track` の音符を、フレーズの順に返す。 トラックがない、解析結果がないときは空。
fn notes_of(document: &Document, track: TrackId) -> Vec<Note> {
    document
        .tracks()
        .iter()
        .find(|candidate| candidate.id == track)
        .and_then(|track| track.analysis.as_ref())
        .map(|analysis| {
            analysis
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes().iter().cloned())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 再リンクは、版を変えずに音源のフレーム数とサンプルレートを置き換えうる。 画面の操作では組めないので、条件を
    /// 直接渡して確かめる。
    #[test]
    fn the_plan_is_made_again_when_only_the_source_values_change() {
        let memo = PlanMemo::<u8, Option<Command>>::default();
        let document = Arc::new(Document::default());
        let builds_after = |source| {
            let basis = PlanBasis {
                document: Arc::clone(&document),
                source,
                has_frames: true,
                track: TrackId(1),
                request: 0,
            };
            memo.get_for(basis, |_| None);
            memo.builds.get()
        };
        let first = Some((FrameCount(48_000), 48_000));
        assert_eq!(builds_after(first), 1);
        assert_eq!(builds_after(first), 1, "同じ値");
        assert_eq!(
            builds_after(Some((FrameCount(47_000), 48_000))),
            2,
            "フレーム数"
        );
        assert_eq!(
            builds_after(Some((FrameCount(47_000), 44_100))),
            3,
            "サンプルレート"
        );
        assert_eq!(builds_after(None), 4, "登録がない");
    }
}
