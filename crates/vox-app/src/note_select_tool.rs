//! ボーカル編集の右の領域で音符を選ぶ操作 (`NoteSelectTool`)。 クリックとドラッグを `ToolMachine` が分け、
//! 閾値は `DRAG_THRESHOLD_PX` (押した位置からの距離。 空いた場所を押したときは縦横の両方で測り、音符の本体を押した
//! ときは垂直だけで測る)。
//!
//! - クリック: 音符の本体の上なら、Ctrl は加える・外す、Shift は起点からの範囲、修飾キーなしはその音符だけを選ぶ。
//!   空いた場所では、修飾キーなしのクリックだけが選択を解除する (Ctrl・Shift などつきでは何も変えない)。
//! - 空いた場所からのドラッグ: 押した点と今の点を対角にする四角を描き、離したときに、本体が四角にかかった音符
//!   (辺が接するだけも含む) を選ぶ。 Ctrl を含む修飾キーなら今の選択に加え、そうでなければ置き換える。
//! - 音符の本体からのドラッグ: 選んだ音符の中心音高を上下に動かす (f052)。 クリックとドラッグの分かれ目は垂直の距離
//!   だけで測り、水平の動きはドラッグにしない。 押した時点の選択は仮の変更で、ドラッグにならずに離したら押す前の選択に
//!   戻して f051 のクリックの規則を当てる。 動かす間は `SetNoteCenters` で仮の版を作り (トランザクション)、離すと確定する。
//!
//! 選択の規則に使う修飾キー (Ctrl・Shift) は押した時点の状態で見る (`on_press` で `NoteSelectEnv::modifiers` を覚える)。
//! 音符を動かすときのスナップの反転 (Alt) は押した時点でなく、動きのたびに今の状態を見る (`NoteSelectEnv::alt_held`)。
//! 選ぶだけの操作はドキュメントを変えず、履歴を積まない。 音符を動かす操作だけがトランザクションを使う。

use eframe::egui::{Modifiers, Pos2, Rect};
use vox_core::{Cents, Command, Document, NoteId, Session, SourceFrame, TrackId};

use crate::edit_tool::{CancelKind, EditTool, ToolState};
use crate::interaction::DRAG_THRESHOLD_PX;
use crate::pitch_move::{MoveRange, free_amount, move_range, snapped_drag_amount};
use crate::selection::NoteSelection;

/// 半音のセント数 (半音の位置は 100 セントの整数倍)。
const SEMITONE_CENTS: f64 = 100.0;

/// 選ぶ操作が触るもの。 出来事を 1 つ届けるたびに、呼ぶ側が作る。
pub struct NoteSelectEnv<'a> {
    pub selection: &'a mut NoteSelection,
    pub document: &'a Document,
    /// ボーカル編集の表示対象のトラック。 なければ `None` (選ぶものがない)。
    pub target: Option<TrackId>,
    /// 表示対象の音符の本体の四角 (画面の座標)。 描く順で、後ろの音符が前に描かれる。
    pub notes: &'a [(NoteId, Rect)],
    /// 押したときの修飾キー。 押す出来事を届けるときだけ読まれる (それ以外の出来事では何でもよい)。
    pub modifiers: Modifiers,
    /// 「半音に合わせる」の設定 (`VocalEditorState::snap_to_semitone`)。
    pub snap_to_semitone: bool,
    /// 今 Alt を押しているか。 動く・離す出来事のたびに、その時点の状態を入れる。 Alt を押している間は、スナップが逆になる。
    pub alt_held: bool,
    /// 縦軸の換算 (1 px あたりのセント。 上へ動かす向きが正)。
    pub cents_per_px: f64,
}

/// 音符の本体を押したとき、選択の規則に使う修飾キー (feature doc の `### ドラッグ`)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PressKind {
    /// 修飾キーなし (Alt だけなどを含む)。
    Plain,
    /// Ctrl を含む (Ctrl+Shift、Ctrl+Alt を含む)。
    Ctrl,
    /// Ctrl を含まず Shift を含む。
    Shift,
}

impl PressKind {
    fn of(modifiers: Modifiers) -> Self {
        if has_ctrl(modifiers) {
            Self::Ctrl
        } else if modifiers.shift {
            Self::Shift
        } else {
            Self::Plain
        }
    }
}

/// 音符を動かすドラッグの、始めたときに決まる値。
struct NoteDrag {
    track: TrackId,
    /// 掴んだ音符 (押した音符)。
    grabbed: NoteId,
    /// 掴んだ音符の、押した時点の有効値 (セント)。
    grabbed_start: f64,
    /// 動かす音符 (掴んだ音符を含む) と、押した時点の有効値。
    items: Vec<(NoteId, f64)>,
    /// 動かせる量の範囲。
    range: MoveRange,
}

/// 音符を選ぶ操作。
#[derive(Default)]
pub struct NoteSelectTool {
    /// 押した時点の修飾キー。
    modifiers: Modifiers,
    /// 押した位置にあった音符の本体 (重なるときは、後に描いた (前面の) 音符)。
    pressed_on: Option<NoteId>,
    /// ドラッグの最中の四角 (画面の座標)。
    band: Option<Rect>,
    /// 音符の本体を押す前の選択と起点 (ドラッグにならずに離したとき・取り消したときに戻す)。
    before: Option<NoteSelection>,
    /// 音符を動かすドラッグ。 始めたときだけ持つ。
    drag: Option<NoteDrag>,
}

impl NoteSelectTool {
    /// ドラッグの最中の四角。 ドラッグでなければ `None`。
    pub fn band(&self) -> Option<Rect> {
        self.band
    }

    fn finish(&mut self) {
        self.band = None;
        self.before = None;
        self.drag = None;
    }
}

/// 押した音符 `id` に、読み替えた修飾キー `kind` の選択の規則を、押した時点の仮の変更として当てる。
fn apply_press(kind: PressKind, env: &mut NoteSelectEnv<'_>, target: TrackId, id: NoteId) {
    let selected = env.selection.target() == Some(target) && env.selection.contains(id);
    match kind {
        PressKind::Plain if !selected => env.selection.select_only(target, id),
        PressKind::Ctrl if !selected => env.selection.toggle(target, id),
        PressKind::Shift => env.selection.select_range(target, env.document, id),
        PressKind::Plain | PressKind::Ctrl => {}
    }
}

/// 選んだ音符の、動かす量の計算に使う値。
pub(crate) struct SelectedNote {
    pub id: NoteId,
    /// 解析した中心音高 (`center.base`)。
    pub base: f64,
    /// 今の有効値 (`center.effective()`)。
    pub effective: f64,
    /// 手動の中心音高 (`center.manual`) を持つか。
    pub has_manual: bool,
    /// 元音源時刻 (`src.start`)。
    pub start: SourceFrame,
    /// 揺れの倍率の有効値 (`modulation_scale.effective()`)。
    pub modulation_scale: f64,
    /// ふらつきの倍率の有効値 (`drift_scale.effective()`)。
    pub drift_scale: f64,
}

/// 基準の音符 (スライダーに値を出すとき、矢印キーで音高を動かすときの基準)。 起点が選ばれていれば起点、
/// なければ選んだ音符のうち元音源時刻が最も早いもの (同じ時刻なら識別子の小さいもの)。 選んだ音符がなければ `None`。
pub(crate) fn reference_note(
    notes: &[SelectedNote],
    anchor: Option<NoteId>,
) -> Option<&SelectedNote> {
    notes
        .iter()
        .find(|note| Some(note.id) == anchor)
        .or_else(|| notes.iter().min_by_key(|note| (note.start, note.id)))
}

/// 選んだ音符 (表示対象 `target` の) を、フレーズの順に返す。
pub(crate) fn selected_notes(
    document: &Document,
    selection: &NoteSelection,
    target: TrackId,
) -> Vec<SelectedNote> {
    if selection.target() != Some(target) {
        return Vec::new();
    }
    let Some(analysis) = document
        .tracks()
        .iter()
        .find(|track| track.id == target)
        .and_then(|track| track.analysis.as_ref())
    else {
        return Vec::new();
    };
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .filter(|note| selection.contains(note.id))
        .map(|note| SelectedNote {
            id: note.id,
            base: note.center.base.0,
            effective: note.center.effective().0,
            has_manual: note.center.manual.is_some(),
            start: note.src.start,
            modulation_scale: note.modulation_scale.effective(),
            drift_scale: note.drift_scale.effective(),
        })
        .collect()
}

/// 押した時点の Ctrl (Command を含む)。
fn has_ctrl(modifiers: Modifiers) -> bool {
    modifiers.ctrl || modifiers.command
}

/// 2 つの四角が、辺が接するだけでも交差するか (辺を含む閉じた四角で比べる)。
fn rects_touch(a: Rect, b: Rect) -> bool {
    a.left() <= b.right() && b.left() <= a.right() && a.top() <= b.bottom() && b.top() <= a.bottom()
}

impl EditTool for NoteSelectTool {
    type Env<'a> = NoteSelectEnv<'a>;

    fn threshold(&self) -> f64 {
        DRAG_THRESHOLD_PX
    }

    /// 押した位置からの距離。 音符の本体を押したときは垂直の距離だけ (水平の動きはドラッグにしない)、空いた場所を
    /// 押したときは縦横の両方で測る。 2 つの差は `f64` にしてから求める。
    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        let dx = f64::from(now.x) - f64::from(press.x);
        let dy = f64::from(now.y) - f64::from(press.y);
        if self.pressed_on.is_some() {
            dy.abs()
        } else {
            dx.hypot(dy)
        }
    }

    /// 音符の本体を押したドラッグだけが、トランザクションを使う。
    fn uses_transaction(&self) -> bool {
        self.pressed_on.is_some()
    }

    fn on_press(&mut self, _session: &mut Session, env: &mut NoteSelectEnv<'_>, press: Pos2) {
        self.band = None;
        self.before = None;
        self.drag = None;
        self.modifiers = env.modifiers;
        self.pressed_on = env
            .notes
            .iter()
            .rev()
            .find(|(_, rect)| rect.contains(press))
            .map(|(id, _)| *id);
        if let (Some(id), Some(target)) = (self.pressed_on, env.target) {
            self.before = Some(env.selection.clone());
            apply_press(PressKind::of(self.modifiers), env, target, id);
        }
    }

    /// 音符の本体を押したドラッグを始める値 (動かす音符の押した時点の有効値と、動かせる量の範囲) を取る。
    /// 動かす音符が見つからなければ始めない。 空いた場所からのドラッグは、いつでも始められる。
    fn can_begin(&mut self, _session: &Session, env: &NoteSelectEnv<'_>) -> bool {
        let Some(grabbed) = self.pressed_on else {
            return true;
        };
        let Some(target) = env.target else {
            return false;
        };
        let notes = selected_notes(env.document, env.selection, target);
        let Some(grabbed_start) = notes
            .iter()
            .find(|note| note.id == grabbed)
            .map(|note| note.effective)
        else {
            return false;
        };
        let bases_and_starts: Vec<(f64, f64)> = notes
            .iter()
            .map(|note| (note.base, note.effective))
            .collect();
        self.drag = Some(NoteDrag {
            track: target,
            grabbed,
            grabbed_start,
            items: notes.iter().map(|note| (note.id, note.effective)).collect(),
            range: move_range(&bases_and_starts),
        });
        true
    }

    /// 空いた場所からのドラッグの間は、押した点と今の点を対角にする四角を覚える。 音符の本体からのドラッグの間は、
    /// マウスの縦の差を中心音高の差 (上が正) にして、選んだ音符を動かす。
    fn on_drag(
        &mut self,
        session: &mut Session,
        env: &mut NoteSelectEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        if self.pressed_on.is_none() {
            self.band = Some(Rect::from_two_pos(press, now));
            return;
        }
        let Some(drag) = &mut self.drag else {
            return;
        };
        let mouse_diff = (f64::from(press.y) - f64::from(now.y)) * env.cents_per_px;
        let snapped = env.snap_to_semitone != env.alt_held;
        let amount = if snapped {
            // 範囲に入る半音の位置がなければ動かさない
            snapped_drag_amount(drag.grabbed_start, mouse_diff, drag.range).unwrap_or(0.0)
        } else {
            free_amount(mouse_diff, drag.range)
        };
        // 動かさない量 (押した位置に戻った) では、仮の版を押した時点の版に戻す。 手動値を持たなかった音符も、
        // 手動値のない状態に戻り、離しても履歴を積まない
        if amount == 0.0 {
            session.revert_transaction_draft();
            return;
        }
        let centers = drag
            .items
            .iter()
            .map(|(id, start)| {
                let value = if snapped && *id == drag.grabbed {
                    // 半音の位置そのもの (足し引きの誤差を持たせない)
                    ((start + amount) / SEMITONE_CENTS).round() * SEMITONE_CENTS
                } else {
                    start + amount
                };
                (*id, Cents(value))
            })
            .collect();
        session.update_transaction(Command::SetNoteCenters {
            track: drag.track,
            centers,
        });
    }

    /// ドラッグにならずに離した。 音符の本体を押していたら、押す前の選択に戻してから、f051 のクリックの規則を当てる。
    fn on_click(&mut self, _session: &mut Session, env: &mut NoteSelectEnv<'_>, _press: Pos2) {
        if let Some(before) = self.before.take() {
            *env.selection = before;
        }
        self.finish();
        let Some(target) = env.target else {
            return;
        };
        match self.pressed_on {
            Some(id) => match PressKind::of(self.modifiers) {
                PressKind::Ctrl => env.selection.toggle(target, id),
                PressKind::Shift => env.selection.select_range(target, env.document, id),
                PressKind::Plain => env.selection.select_only(target, id),
            },
            None if self.modifiers.is_none() => env.selection.clear(),
            None => {}
        }
    }

    fn on_drag_end(
        &mut self,
        _session: &mut Session,
        env: &mut NoteSelectEnv<'_>,
        press: Pos2,
        release: Pos2,
    ) {
        let was_from_empty = self.pressed_on.is_none();
        self.finish();
        let Some(target) = env.target.filter(|_| was_from_empty) else {
            return;
        };
        let band = Rect::from_two_pos(press, release);
        let touched = env
            .notes
            .iter()
            .filter(|(_, rect)| rects_touch(band, *rect))
            .map(|(id, _)| *id);
        if has_ctrl(self.modifiers) {
            env.selection.add_rect(target, touched);
        } else {
            env.selection.select_rect(target, touched);
        }
    }

    /// 取り消した。 四角を消す。 音符の本体を押しただけでドラッグにならなかった取り消し (`Commit`) は、押す前の選択に
    /// 戻す。 ドラッグの最中の取り消しは、動かした選択のままにする。 ドキュメントの差し替え (`Discard`) では、選択を
    /// 書き戻さない (差し替えの前の選択が復活する)。
    fn on_cancel(
        &mut self,
        _session: &mut Session,
        env: &mut NoteSelectEnv<'_>,
        was: ToolState,
        kind: CancelKind,
    ) {
        if kind == CancelKind::Commit
            && matches!(was, ToolState::Pressed { .. })
            && let Some(before) = self.before.take()
        {
            *env.selection = before;
        }
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use vox_core::{FakeOutput, SessionConfig, fake_device};

    use super::*;
    use crate::edit_tool::{ToolEvent, ToolMachine};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// 一時フォルダ。 捨てるときに消す。
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> TempDir {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "utattemix-note-select-{}-{}",
                std::process::id(),
                n
            ));
            std::fs::create_dir_all(&path).expect("一時フォルダを作れる");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn empty_session(tmp: &TempDir) -> Session {
        Session::new(SessionConfig {
            cache_dir: tmp.path.join("cache"),
            output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
            settings_dir: tmp.path.join("settings"),
            auto_analyze: false,
            ..SessionConfig::default()
        })
    }

    const TRACK: TrackId = TrackId(1);

    fn select_only(selection: &mut NoteSelection, id: u64) {
        selection.select_only(TRACK, NoteId(id));
    }

    /// 音符 1 (x 100〜200) と音符 2 (x 300〜400) の本体の上で、押す・取り消す。 `after_press` は、押した後に呼ぶ。
    fn press_then_cancel(
        modifiers: Modifiers,
        kind: CancelKind,
        after_press: impl FnOnce(&mut NoteSelection),
    ) -> NoteSelection {
        let tmp = TempDir::new();
        let mut session = empty_session(&tmp);
        let document = Arc::clone(session.document());
        let notes = [
            (
                NoteId(1),
                Rect::from_min_max(Pos2::new(100.0, 0.0), Pos2::new(200.0, 16.0)),
            ),
            (
                NoteId(2),
                Rect::from_min_max(Pos2::new(300.0, 0.0), Pos2::new(400.0, 16.0)),
            ),
        ];
        let mut selection = NoteSelection::default();
        select_only(&mut selection, 2);
        let mut machine = ToolMachine::new(NoteSelectTool::default());
        let mut run = |selection: &mut NoteSelection, event: ToolEvent| {
            let mut env = NoteSelectEnv {
                selection,
                document: &document,
                target: Some(TRACK),
                notes: &notes,
                modifiers,
                snap_to_semitone: true,
                alt_held: false,
                cents_per_px: 100.0 / 19.0,
            };
            machine.handle(&mut session, &mut env, event);
        };
        run(&mut selection, ToolEvent::Press(Pos2::new(150.0, 8.0)));
        after_press(&mut selection);
        run(&mut selection, ToolEvent::Cancel(kind));
        selection
    }

    fn selected(id: u64, start: u64, modulation_scale: f64) -> SelectedNote {
        SelectedNote {
            id: NoteId(id),
            base: 6000.0,
            effective: 6000.0,
            has_manual: false,
            start: SourceFrame(start),
            modulation_scale,
            drift_scale: 1.0,
        }
    }

    #[test]
    fn the_reference_note_is_the_anchor_when_it_is_selected() {
        // 起点 (識別子 2) は最も早い音符 (識別子 1) ではない
        let notes = [selected(1, 100, 1.0), selected(2, 300, 1.0)];
        assert_eq!(
            reference_note(&notes, Some(NoteId(2))).map(|note| note.id),
            Some(NoteId(2))
        );
    }

    #[test]
    fn the_reference_note_is_the_earliest_without_an_anchor_or_when_the_anchor_is_not_selected() {
        let notes = [selected(5, 300, 1.0), selected(3, 100, 1.0)];
        assert_eq!(
            reference_note(&notes, None).map(|note| note.id),
            Some(NoteId(3))
        );
        // 選んでいない音符 (識別子 9) が起点のとき
        assert_eq!(
            reference_note(&notes, Some(NoteId(9))).map(|note| note.id),
            Some(NoteId(3))
        );
    }

    #[test]
    fn the_reference_note_breaks_a_tie_by_the_smaller_id_and_is_none_for_no_notes() {
        let notes = [selected(7, 100, 1.0), selected(4, 100, 1.0)];
        assert_eq!(
            reference_note(&notes, None).map(|note| note.id),
            Some(NoteId(4))
        );
        assert!(reference_note(&[], None).is_none());
        assert!(reference_note(&[], Some(NoteId(1))).is_none());
    }

    #[test]
    fn pressing_a_note_selects_it_and_a_commit_cancel_before_the_drag_restores_the_selection() {
        // 押した時点で A だけを選び (仮の変更)、ドラッグにならずに取り消すと、押す前の選択 (B) に戻る
        let mut seen_after_press = None;
        let selection = press_then_cancel(Modifiers::NONE, CancelKind::Commit, |selection| {
            seen_after_press = Some(selection.clone());
        });
        let after_press = seen_after_press.expect("押した後に選択を見た");
        assert_eq!(
            after_press.ids().iter().map(|id| id.0).collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(
            selection.ids().iter().map(|id| id.0).collect::<Vec<_>>(),
            [2]
        );
        assert_eq!(selection.anchor(), Some(NoteId(2)));
    }

    #[test]
    fn a_discard_cancel_does_not_write_the_selection_back() {
        // ドキュメントの差し替えは、押した後に選択を空にしてから Discard で取り消す。 押す前の選択 (B) を書き戻さない
        let selection = press_then_cancel(Modifiers::NONE, CancelKind::Discard, |selection| {
            *selection = NoteSelection::default();
        });
        assert!(selection.ids().is_empty());
        assert_eq!(selection.anchor(), None);
    }
}
