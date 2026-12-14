//! 音符の分割・結合・無音化 (f053) の操作。 S・J・Delete、「編集」メニュー、音符のメニューが呼ぶ。
//!
//! 操作が有効かどうかは、規則をここに書き直さず、コマンドを今の版に試しに適用できるか (`Command::apply_to`) で決める。
//! 3 つの操作は、トランザクションの最中 (ドラッグ中など) は何もしない (`Session::apply` に溜めると、離した後に
//! 予期しない段が積まれる)。 操作を適用したら、そのまま選択を決める (消えた識別子は、あとの `refresh_note_selection` が外す)。

use std::collections::BTreeSet;
use std::sync::Arc;

use eframe::egui::{Pos2, Rect};
use vox_core::{Command, Document, Note, NoteId, SourceFrame, TrackId, TrackTimebase};

use super::VoxApp;
use crate::note_select_tool::DrawableNote;
use crate::split_point::round_to_hop;
use crate::vocal_editor::vocal_editor_target;

/// 選んだ音符に適用する操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectedOperation {
    /// 結合 (`Command::MergeNotes`)。
    Merge,
    /// 無音にする (`true`)・無音を解除する (`false`) (`Command::SetNotesMuted`)。
    SetMuted(bool),
    /// 描いたカーブを消す (`Command::ClearNoteCurves`)。
    ClearCurves,
}

/// カーブを描く操作が使う、表示対象のトラックの音符と換算の値。
pub(super) struct CurveDrawNotes {
    pub notes: Vec<DrawableNote>,
    pub timebase: TrackTimebase,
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
        let source = self.session.registry().get(&track.source)?;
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
            timebase: TrackTimebase::new(source.sample_rate, track.offset),
            hop: frames.hop(),
            area,
        })
    }

    /// 画面の位置 `pos` の下の音符と、そこで分割する位置 (元音源時刻) を返す。 `pos` が音符の領域の中 (欄の上を除く) で、音符の本体の上にあり
    /// (重なるときは後に描いた音符)、位置を元音源時刻にして、最も近い解析のフレームの境 (ホップの整数倍。 ちょうど中間は後ろ) に
    /// 丸めたものが音符の `src` の内側にあり、分割のコマンドが適用できるときだけ `Some`。 解析のフレームを得られないときも `None`。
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
        let source = self.session.registry().get(&track.source)?;
        let frames = self.session.analysis_frames(&analysis.frames)?;
        // 画面の x → 右の領域の左端からの x → 出力秒 → 出力時刻 → 元音源時刻 → ホップの整数倍
        let timebase = TrackTimebase::new(source.sample_rate, track.offset);
        let seconds = self
            .timeline
            .viewport
            .x_to_time(f64::from(pos.x - area.left()));
        let source_frame = timebase.source_frame(timebase.frame_at(seconds))?;
        let at = round_to_hop(source_frame, frames.hop());
        let note = analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .find(|note| note.id == id)?;
        if !(note.src.start < at && at < note.src.end) {
            return None;
        }
        let command = Command::SplitNote {
            track: target,
            note: id,
            at,
        };
        command
            .apply_to(document, self.session.registry())
            .map(|_| (target, id, at))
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

    /// `target` の音符 `note` を元音源時刻 `at` で分割できるか (今の版に、コマンドを試しに適用できるか)。 音符のメニューの
    /// 「ここで分割」が、開いたときに決めた分割の位置を、毎フレーム確かめるのに使う。
    pub(crate) fn can_split_note(&self, target: TrackId, note: NoteId, at: SourceFrame) -> bool {
        Command::SplitNote {
            track: target,
            note,
            at,
        }
        .apply_to(self.session.document(), self.session.registry())
        .is_some()
    }

    /// `target` の音符 `note` を元音源時刻 `at` で分割する。 分けた 2 つの音符を選び、起点を前の音符にする。
    /// 適用して履歴を積んだら真。 トランザクションの最中と、分割できないときは何もせず偽。
    pub(crate) fn split_note(&mut self, target: TrackId, note: NoteId, at: SourceFrame) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        if !self.session.apply(Command::SplitNote {
            track: target,
            note,
            at,
        }) {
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

    /// 選んだ音符のうち、接して並ぶ列を 1 つにまとめる (`Command::MergeNotes`)。 まとめた音符を選んだままにし (消えた識別子は
    /// 外れる)、起点が消えたら、それを含んでいたまとめた音符を起点にする。 適用して履歴を積んだら真。
    /// トランザクションの最中と、まとめられる列がないときは何もせず偽。
    pub(crate) fn merge_selected_notes(&mut self) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let Some((target, command)) = self.selected_notes_command(SelectedOperation::Merge) else {
            return false;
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
        if self.session.in_transaction() {
            return false;
        }
        match self.selected_notes_command(SelectedOperation::SetMuted(muted)) {
            Some((_, command)) => self.session.apply(command),
            None => false,
        }
    }

    /// 選んだ音符を結合できるか (「編集」メニューの「音符を結合」と、音符のメニューの「結合」の有効)。
    pub(crate) fn can_merge_selected_notes(&self) -> bool {
        self.selected_notes_command(SelectedOperation::Merge)
            .is_some()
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
        if self.session.in_transaction() {
            return false;
        }
        match self.selected_notes_command(SelectedOperation::ClearCurves) {
            Some((_, command)) => self.session.apply(command),
            None => false,
        }
    }

    /// 選んだ音符のどれかが描いたカーブを持つか (音符のメニューの「描いたカーブを消す」の有効)。
    pub(crate) fn can_clear_selected_curves(&self) -> bool {
        self.selected_notes_command(SelectedOperation::ClearCurves)
            .is_some()
    }

    /// 選んだ音符を、「詳細」の補正率 (`correction_percent`) で補正する (`Command::ApplyPitchCorrectionToNotes`)。 全体の補正の結果の行は
    /// 変えない。 コマンドを適用して履歴を積んだら真。 トランザクションの最中と、選んだ音符がない (表示対象のトラックの音符でない)
    /// ときは何もせず偽。
    pub(crate) fn apply_correction_to_selected_notes(&mut self) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let Some((track, notes)) = self.selected_notes_of_target() else {
            return false;
        };
        self.commit_pending_input();
        self.session.apply(Command::ApplyPitchCorrectionToNotes {
            track,
            notes,
            amount: f64::from(self.correction_percent) / 100.0,
        })
    }

    /// 選んだ音符の補正の値を消す (`Command::ClearPitchCorrectionOfNotes`)。 全体の補正の結果の行は変えない。 コマンドを適用して
    /// 履歴を積んだら真。 トランザクションの最中と、選んだ音符がない (表示対象のトラックの音符でない) ときは何もせず偽。
    pub(crate) fn clear_correction_of_selected_notes(&mut self) -> bool {
        if self.session.in_transaction() {
            return false;
        }
        let Some((track, notes)) = self.selected_notes_of_target() else {
            return false;
        };
        self.commit_pending_input();
        self.session
            .apply(Command::ClearPitchCorrectionOfNotes { track, notes })
    }

    /// `選択中の音符を補正` の有効。 表示対象のトラックの音符を 1 つ以上選んでいる。
    pub(crate) fn can_apply_correction_to_selected_notes(&self) -> bool {
        self.selected_notes_of_target().is_some()
    }

    /// `選択中の音符の補正を消す` の有効。 選んだ音符のうち、補正の値を持ち、描いたカーブを持たない音符が 1 つ以上ある。
    pub(crate) fn can_clear_correction_of_selected_notes(&self) -> bool {
        let document = self.session.document();
        let Some((track, notes)) = self.selected_notes_of_target() else {
            return false;
        };
        notes_of(document, track).iter().any(|note| {
            notes.contains(&note.id)
                && note.center.auto.is_some()
                && !note.keeps_pitch_correction_on_clear()
        })
    }

    /// 表示対象のトラックと、そのトラックの音符として選んでいる音符の識別子。 選んでいる音符が表示対象のトラックのものでない、
    /// または 1 つもないときは `None`。
    fn selected_notes_of_target(&self) -> Option<(TrackId, BTreeSet<NoteId>)> {
        let track = vocal_editor_target(self.selection.track, self.session.document())?;
        let notes = self.selection.notes.ids();
        (self.selection.notes.target() == Some(track) && !notes.is_empty())
            .then(|| (track, notes.clone()))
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
            SelectedOperation::Merge => Command::MergeNotes { track, notes },
            SelectedOperation::SetMuted(muted) => Command::SetNotesMuted {
                track,
                notes,
                muted,
            },
            SelectedOperation::ClearCurves => Command::ClearNoteCurves { track, notes },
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
