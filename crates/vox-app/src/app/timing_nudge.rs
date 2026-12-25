//! ← / → (Shift つきは細かい刻み) で選んだ音符の開始位置を動かす操作と、ステータス表示の操作の文 (操作が望んだ量だけ
//! できなかった理由と、選んだ音符の補正の結果) の持ち方。 動かせる量と理由は、ドラッグと同じ操作の計画
//! (`Session::plan_timing`) だけから得る。 操作の文は、出したときの版・
//! 表示対象・選んだ音符といっしょに持ち、描く前に今の値と比べて、どれかが違えば捨てる (隠すだけにすると、Undo して
//! Redo で同じ版に戻ったときに出直すため)。

use std::collections::BTreeSet;
use std::sync::Arc;

use vox_core::{Document, NoteId, TimingEdit, TrackId};

use super::VoxApp;
use crate::messages::timing_stop_message;
use crate::shortcut_table::ShortcutAction;
use crate::vocal_editor::vocal_editor_target;

/// ステータス表示に出している操作の文と、出したときの状態。
pub(super) struct OperationNotice {
    /// 複数の文は、改行でつなぐ。
    pub(super) text: String,
    /// 版。 `Arc::ptr_eq` で比べる (持っている間は、同じ番地に別の版が作られない)。
    document: Arc<Document>,
    /// 表示対象のトラック。
    target: Option<TrackId>,
    /// 選んでいる音符。 起点は持たない (起点だけの変化では消さない)。
    notes: BTreeSet<NoteId>,
}

/// `milliseconds` を、サンプルレート `sample_rate` の音源で最も近いフレーム数にする (ちょうど中間は切り上げ)。
fn nudge_frames(milliseconds: u32, sample_rate: u32) -> i64 {
    (i64::from(milliseconds) * i64::from(sample_rate) + 500) / 1000
}

impl VoxApp {
    /// 選んだ音符の開始位置を、矢印キー 1 回分だけ動かす (1 回が 1 つの `SetNoteTimings` で、履歴を 1 段積む)。
    /// 限界に届くときは動ける所まで動かし、望んだ量だけ動けなかった理由の文を出す (動けたら消す)。
    /// トランザクションの最中、選んだ音符がないとき、計画が作れない (解析のフレームの値がないなど) ときは、何も変えない。
    pub(super) fn nudge_selected_notes(&mut self, action: ShortcutAction) {
        if self.session.in_transaction() {
            return;
        }
        let (milliseconds, direction) = match action {
            ShortcutAction::MoveNotesEarlier => (10, -1),
            ShortcutAction::MoveNotesLater => (10, 1),
            ShortcutAction::MoveNotesEarlierFine => (1, -1),
            ShortcutAction::MoveNotesLaterFine => (1, 1),
            _ => return,
        };
        let Some((track, notes)) = self.selected_notes_of_target() else {
            return;
        };
        let Some(sample_rate) = self.sample_rate_of(track) else {
            return;
        };
        let notes: Vec<NoteId> = notes.into_iter().collect();
        let Some(plan) = self.session.plan_timing(track, &notes, TimingEdit::Move) else {
            return;
        };
        let step = plan.step(direction * nudge_frames(milliseconds, sample_rate));
        if let Some(command) = step.command {
            self.session.apply(command);
        }
        // 適用した後の版といっしょに持つ (この操作自身の版の変化では消えない)
        self.set_operation_notice(step.stop.map(|stop| timing_stop_message(stop).to_string()));
    }

    /// トラック `track` の音源のサンプルレート。 トラックか音源の登録がなければ `None`。
    pub(super) fn sample_rate_of(&self, track: TrackId) -> Option<u32> {
        let source = self
            .session
            .document()
            .tracks()
            .iter()
            .find(|found| found.id == track)?
            .source;
        Some(self.session.registry().get(&source)?.sample_rate)
    }

    /// ステータス表示の操作の文を `text` にする (`None` は消す)。 今の版・表示対象・選んだ音符といっしょに持つ。
    pub(super) fn set_operation_notice(&mut self, text: Option<String>) {
        self.operation_notice = text.map(|text| OperationNotice {
            text,
            document: Arc::clone(self.session.document()),
            target: vocal_editor_target(self.selection.track, self.session.document()),
            notes: self.selection.notes.ids().clone(),
        });
    }

    /// 操作の文を出した後に、版・表示対象・選んだ音符のどれかが変わっていたら、文を捨てる。
    pub(super) fn drop_stale_operation_notice(&mut self) {
        let document = self.session.document();
        let target = vocal_editor_target(self.selection.track, document);
        let stale = self.operation_notice.as_ref().is_some_and(|notice| {
            !Arc::ptr_eq(&notice.document, document)
                || notice.target != target
                || notice.notes != *self.selection.notes.ids()
        });
        if stale {
            self.operation_notice = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::nudge_frames;

    #[test]
    fn k1_milliseconds_round_to_the_nearest_frame() {
        for (milliseconds, sample_rate, expected) in [
            (10, 48_000, 480),
            (1, 48_000, 48),
            (10, 44_100, 441),
            (1, 44_100, 44),
            // 220.5 は切り上げ、22.05 は切り捨て
            (10, 22_050, 221),
            (1, 22_050, 22),
            (10, 11_025, 110),
        ] {
            assert_eq!(
                nudge_frames(milliseconds, sample_rate),
                expected,
                "{milliseconds} ms {sample_rate} Hz"
            );
        }
    }
}
