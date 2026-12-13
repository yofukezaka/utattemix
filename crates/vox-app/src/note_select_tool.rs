//! ボーカル編集の右の領域で音符を選ぶ操作 (`NoteSelectTool`)。 クリックとドラッグを `ToolMachine` が分け、
//! 閾値は `DRAG_THRESHOLD_PX` (押した位置からの距離。 縦横の両方で測る)。
//!
//! - クリック: 音符の本体の上なら、Ctrl は加える・外す、Shift は起点からの範囲、修飾キーなしはその音符だけを選ぶ。
//!   空いた場所では、修飾キーなしのクリックだけが選択を解除する (Ctrl・Shift などつきでは何も変えない)。
//! - 空いた場所からのドラッグ: 押した点と今の点を対角にする四角を描き、離したときに、本体が四角にかかった音符
//!   (辺が接するだけも含む) を選ぶ。 Ctrl を含む修飾キーなら今の選択に加え、そうでなければ置き換える。
//! - 音符の本体からのドラッグは、この操作では何もしない (音符を動かす操作は別の feature)。
//!
//! 修飾キーは押した時点の状態で見る (`on_press` で `NoteSelectEnv::modifiers` を覚える)。 選ぶ操作はドキュメントを変えず、
//! 履歴を積まない (トランザクションを使わない)。

use eframe::egui::{Modifiers, Pos2, Rect};
use vox_core::{Document, NoteId, Session, TrackId};

use crate::edit_tool::{CancelKind, EditTool, ToolState};
use crate::interaction::DRAG_THRESHOLD_PX;
use crate::selection::NoteSelection;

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
}

/// 音符を選ぶ操作。
#[derive(Default)]
pub struct NoteSelectTool {
    /// 押している最中か (押してから、離す・取り消すまで)。
    active: bool,
    /// 押した時点の修飾キー。
    modifiers: Modifiers,
    /// 押した位置にあった音符の本体 (重なるときは、後に描いた (前面の) 音符)。
    pressed_on: Option<NoteId>,
    /// ドラッグの最中の四角 (画面の座標)。
    band: Option<Rect>,
}

impl NoteSelectTool {
    /// 押している最中か。
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// ドラッグの最中の四角。 ドラッグでなければ `None`。
    pub fn band(&self) -> Option<Rect> {
        self.band
    }

    fn finish(&mut self) {
        self.active = false;
        self.band = None;
    }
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

    /// 押した位置からの距離 (縦横の両方で測る。 2 つの差は `f64` にしてから求める)。
    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        let dx = f64::from(now.x) - f64::from(press.x);
        let dy = f64::from(now.y) - f64::from(press.y);
        dx.hypot(dy)
    }

    fn uses_transaction(&self) -> bool {
        false
    }

    fn on_press(&mut self, _session: &mut Session, env: &mut NoteSelectEnv<'_>, press: Pos2) {
        self.active = true;
        self.band = None;
        self.modifiers = env.modifiers;
        self.pressed_on = env
            .notes
            .iter()
            .rev()
            .find(|(_, rect)| rect.contains(press))
            .map(|(id, _)| *id);
    }

    /// 空いた場所からのドラッグの間、押した点と今の点を対角にする四角を覚える。
    fn on_drag(
        &mut self,
        _session: &mut Session,
        _env: &mut NoteSelectEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        if self.pressed_on.is_none() {
            self.band = Some(Rect::from_two_pos(press, now));
        }
    }

    fn on_click(&mut self, _session: &mut Session, env: &mut NoteSelectEnv<'_>, _press: Pos2) {
        self.finish();
        let Some(target) = env.target else {
            return;
        };
        match self.pressed_on {
            Some(id) if has_ctrl(self.modifiers) => env.selection.toggle(target, id),
            Some(id) if self.modifiers.shift => {
                env.selection.select_range(target, env.document, id);
            }
            Some(id) => env.selection.select_only(target, id),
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

    /// 取り消した。 選択は変えず、四角を消す。
    fn on_cancel(
        &mut self,
        _session: &mut Session,
        _env: &mut NoteSelectEnv<'_>,
        _was: ToolState,
        _kind: CancelKind,
    ) {
        self.finish();
    }
}
