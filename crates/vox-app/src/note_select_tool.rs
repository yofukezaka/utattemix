//! ボーカル編集の右の領域で音符を選ぶ操作 (`NoteSelectTool`)。 クリックとドラッグを `ToolMachine` が分け、
//! 閾値は `DRAG_THRESHOLD_PX` (押した位置からの距離。 どこを押しても縦横の両方で測る)。
//!
//! - クリック: 音符の本体の上なら、Ctrl は加える・外す、Shift は起点からの範囲、修飾キーなしはその音符だけを選ぶ。
//!   空いた場所では、修飾キーなしのクリックだけが選択を解除する (Ctrl・Shift などつきでは何も変えない)。
//! - 空いた場所からのドラッグ: 押した点と今の点を対角にする四角を描き、離したときに、本体が四角にかかった音符
//!   (辺が接するだけも含む) を選ぶ。 Ctrl を含む修飾キーなら今の選択に加え、そうでなければ置き換える。
//! - 音符の本体からのドラッグ: ドラッグになった最初の動きで、横の差が縦の差より大きければ横、そうでなければ縦に決め、
//!   離すまで変えない。 押した時点の選択は仮の変更で、ドラッグにならずに離したら押す前の選択に戻して f051 のクリックの
//!   規則を当てる。 どちらの向きも、動かす間はトランザクションの仮の版を作り、離すと確定する。
//!   - 縦: 選んだ音符の中心音高を上下に動かす (f052)。 `SetNoteCenters` を使う。
//!   - 横: 選んだ音符の開始位置を動かす。 右端 (`right_edge_at`) を押したときは長さを変える。 限界と書く値は、最初の
//!     動きで 1 回だけ作る `TimingPlan` から得て、動きのたびに押した時点の版に当て直す (`update_transaction_from_base`)。
//!     解析のフレームの値がないトラックでは、何も変えない。 動かす間の量、止まった理由、ポインターの位置は `TimingDrag` に
//!     覚え、画面が `timing_drag` で読んでポインターの近くに出す。
//!     「拍に合わせる」が ON (Alt を押している間は逆) で、つかんだ端が押した時点の格子の線の近くにあれば、その線に合わせた
//!     量を書く (f142。 線の選び方は `beat_snap`)。 止まった理由は、吸い付く前の量で決める。
//!
//! - 「カーブを描く」が ON のとき (f055): 押した点の時刻がどれかの音符の解決した後の範囲 (`[start, end)`) にあれば、
//!   縦の位置を問わず、その音符のカーブを描く操作になる。 距離は縦横の距離で測り、`DRAG_THRESHOLD_PX` 以上でドラッグ
//!   (未満で離したら、f051 のクリック)。 ドラッグが始まったら、その音符だけを選んで起点にし、押した点と動かすたびの点
//!   (時刻は音符の範囲に収めてホップの倍数に丸め、音高は縦軸から求める) を、トランザクションの `DrawNoteCurve` で適用し直す。
//!   本体のドラッグで音高も開始位置も長さも変えない (右端も働かない)。 範囲の外の点を押したときは、今のとおり範囲の
//!   選択になる。
//!
//! - 「発音位置を直す」が効いているとき (`NoteSelectEnv::edit_onsets`。 f123): 押した時点の値を覚え、離すまで変えない。
//!   右端は探さず、押した時点の仮の選択もしない。 縦線 (`onset_line_at`) を押してドラッグにすると、その音符の始まりを
//!   動かす。 距離は横だけで測る。 計画 (`OnsetPlan`) はドラッグになった最初の動きで 1 回だけ作り、動きのたびに押した
//!   時点の版に当て直す。 選択は変えない。 ドラッグにならずに離したら、その位置の今のクリックの規則を当てる。
//!   線でない音符の本体からのドラッグは何もしない。 空いた場所と半透明の音符からは、範囲の選択になる。
//!
//! - 半透明の音符 (`NoteSelectEnv::overlays`。 f075): 表示対象の音符の本体 (と、「カーブを描く」の範囲の外の右端) に当たらない
//!   押下が半透明の音符の上なら、ドラッグにならずに離したとき、選択を変えずにそのトラックを `take_clicked_track` で渡す
//!   (修飾キーに依らない)。 重なるときは前面 (描く順で後) のトラック。 ドラッグになったときは、空いた場所からのドラッグと同じ。
//!
//! 選択の規則に使う修飾キー (Ctrl・Shift) は押した時点の状態で見る (`on_press` で `NoteSelectEnv::modifiers` を覚える)。
//! 音高を動かすときのスナップの反転と、横のドラッグの吸い付きの反転 (どちらも Alt) は押した時点でなく、動きのたびに今の状態を
//! 見る (`NoteSelectEnv::alt_held`)。
//! 選ぶだけの操作はドキュメントを変えず、履歴を積まない。 音符を動かす操作、始まりの線を動かす操作、カーブを描く操作が
//! トランザクションを使う。

use std::collections::BTreeMap;

use eframe::egui::{Modifiers, Pos2, Rect};
use vox_core::{
    BeatResolution, Cents, Command, Document, Grid, NoteId, Session, SourceFrame, SourceRange,
    TimingEdit, TrackFrame, TrackId, TrackTimebase,
};

use crate::beat_snap::{SnapEdge, snap};
use crate::edit_tool::{CancelKind, EditTool, ToolState};
use crate::interaction::{DRAG_THRESHOLD_PX, offset_delta_samples};
use crate::onset_line::{OnsetDrag, onset_line_at};
use crate::pitch_move::{MoveRange, free_amount, move_range, snapped_drag_amount};
use crate::selection::NoteSelection;
use crate::split_point::round_to_hop;
use crate::timing_drag::{TimingDrag, right_edge_at};
use crate::vocal_editor::PitchAxis;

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
    /// 半透明の音符 (表示対象でない歌ってみたボーカルの音符) の本体の四角 (画面の座標) を、トラックごとに、描く順で。
    /// 後ろのトラックが前に描かれる。 押す出来事を届けるときだけ読まれる。
    pub overlays: &'a [(TrackId, Rect)],
    /// 押したときの修飾キー。 押す出来事を届けるときだけ読まれる (それ以外の出来事では何でもよい)。
    pub modifiers: Modifiers,
    /// 「半音に合わせる」の設定 (`VocalEditorState::snap_to_semitone`)。
    pub snap_to_semitone: bool,
    /// 今 Alt を押しているか。 動く・離す出来事のたびに、その時点の状態を入れる。 Alt を押している間は、半音のスナップと
    /// 拍への吸い付きが逆になる。
    pub alt_held: bool,
    /// 「拍に合わせる」の設定 (`VocalEditorState::snap_to_beat`)。
    pub snap_to_beat: bool,
    /// 拍に合わせる線の細かさ (`VocalEditorState::beat_resolution`)。
    pub beat_resolution: BeatResolution,
    /// 縦軸の換算 (1 px あたりのセント。 上へ動かす向きが正)。
    pub cents_per_px: f64,
    /// 「カーブを描く」が ON か (`VocalEditorState::draw_curve`)。 押す出来事を届けるときだけ読まれる。
    pub draw_curve: bool,
    /// カーブを描くための換算。 ON のときだけ作る。 ON でも作れなければ (解析のフレームがないなど) `None` で、
    /// 音符の本体のドラッグは何もしない (何も動かさない)。
    pub draw: Option<CurveDrawEnv<'a>>,
    /// 「発音位置を直す」が効いているか (`VoxApp::onset_edit_active`)。 押す出来事を届けるときだけ読まれる。
    pub edit_onsets: bool,
    /// 左右と右端のドラッグ、始まりの線のドラッグのための換算。 表示対象のトラックに解析のフレームの値があるときだけ
    /// `Some`。
    pub timing: Option<TimingDragEnv>,
}

/// 左右のドラッグの、画面の x の差からフレーム数への換算。
#[derive(Debug, Clone, Copy)]
pub struct TimingDragEnv {
    /// 横の拡大率 (px/秒)。
    pub pixels_per_second: f64,
    /// 表示対象のトラックの音源のサンプルレート。
    pub sample_rate: u32,
}

/// カーブを描く対象になる音符。 画面の x の範囲は解決した後の範囲 (`[left, right)`)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawableNote {
    pub id: NoteId,
    /// 解決した後の範囲の左端の x (画面の座標)。 範囲に含む。
    pub left: f32,
    /// 解決した後の範囲の右端の x (画面の座標)。 範囲に含まない。
    pub right: f32,
    /// 音符の元音源の範囲。 点の時刻は `[src.start, src.end − 1]` に収める。
    pub src: SourceRange,
}

/// カーブを描く操作が使う、画面の位置から点への換算。
pub struct CurveDrawEnv<'a> {
    /// 表示対象のトラックの音符。
    pub notes: &'a [DrawableNote],
    /// 縦軸 (`y_to_cents` で音高にする)。
    pub axis: &'a PitchAxis,
    /// 右の領域の上端の y (画面の座標)。
    pub area_top: f32,
    /// 解析のフレームのホップ (サンプル)。
    pub hop: u32,
    /// 画面の x から元音源時刻への換算。 音源より前なら `None`。
    pub source_frame_at: &'a dyn Fn(f32) -> Option<SourceFrame>,
}

impl CurveDrawEnv<'_> {
    /// 位置 `pos` を、音符 `note` に描く点にする。 時刻は、x を音符の解決した後の範囲に収めて元音源時刻にし、
    /// ホップの倍数に丸めて、`[src.start, src.end − 1]` に収める。 音高は縦軸の音高で、半音には合わせない。
    fn point_at(&self, note: &DrawableNote, pos: Pos2) -> (SourceFrame, Cents) {
        let x = pos.x.max(note.left).min(note.right);
        let frame = (self.source_frame_at)(x).unwrap_or(note.src.start);
        let rounded = round_to_hop(frame, self.hop).0;
        let first = note.src.start.0;
        let last = note.src.end.0.saturating_sub(1).max(first);
        let cents = self.axis.y_to_cents(f64::from(pos.y - self.area_top));
        (SourceFrame(rounded.max(first).min(last)), cents)
    }
}

/// カーブを描くドラッグの、始めたときに決まる値と、ここまでの軌跡。
struct CurveStroke {
    track: TrackId,
    note: DrawableNote,
    /// 軌跡の点。 同じ時刻は後の点で上書きする (最後になぞった値)。 空なら、まだ 1 点も作っていない。
    points: BTreeMap<SourceFrame, Cents>,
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

/// 音符の音高を動かすドラッグの、始めたときに決まる値。
struct PitchDrag {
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

/// 音符の本体か始まりの線を押したドラッグ。
enum BodyDrag {
    /// 始めたが、まだ向きを決めていない (ドラッグになった最初の動きで決める)。
    Undecided(PitchDrag),
    /// 縦: 音高を動かす。
    Pitch(PitchDrag),
    /// 横: 開始位置か長さを変える。
    Timing(TimingDrag),
    /// 始まりの線: 発音位置を動かす。 計画がほかより大きいので、箱に入れる。
    Onset(Box<OnsetDrag>),
}

/// 音符を選ぶ操作。
#[derive(Default)]
pub struct NoteSelectTool {
    /// 押した時点の修飾キー。
    modifiers: Modifiers,
    /// 押した位置にあった音符の本体 (重なるときは、後に描いた (前面の) 音符)。
    pressed_on: Option<NoteId>,
    /// 「カーブを描く」が ON で、押した点が本体の上にあるのに、時刻が音符の範囲の外 (本体の右端ちょうど) のとき、その音符。
    /// ドラッグは範囲の選択 (`pressed_on` は `None`) だが、クリックは f051 のとおり、その音符への選択の規則を当てる。
    edge_body: Option<NoteId>,
    /// 押した位置にあった半透明の音符のトラック (重なるときは、後に描いた (前面の) トラック)。 表示対象の音符の本体
    /// (`pressed_on`・`edge_body`) に当たらなかったときだけ持つ。
    pressed_overlay: Option<TrackId>,
    /// 半透明の音符をクリックして離した (ドラッグにならなかった) ときの、押したトラック。 `take_clicked_track` で取り出す。
    clicked_track: Option<TrackId>,
    /// ドラッグの最中の四角 (画面の座標)。
    band: Option<Rect>,
    /// 音符の本体を押す前の選択と起点 (ドラッグにならずに離したとき・取り消したときに戻す)。
    before: Option<NoteSelection>,
    /// 右端を押したか (`pressed_on` の右端)。
    pressed_edge: bool,
    /// 音符を押した時点の小節と拍の格子。 横のドラッグが吸い付く線は、離すまでこれから選ぶ。
    pressed_grid: Option<Grid>,
    /// 押した時点で「発音位置を直す」が効いていたか。
    onset_mode: bool,
    /// 押した位置にあった始まりの線の音符と、押した時点の表示対象 (`onset_mode` のときだけ)。 本体の外の線もあるので、
    /// `pressed_on` と別に持つ。 音符の識別子はトラックごとなので、トラックも覚える。
    pressed_line: Option<(TrackId, NoteId)>,
    /// 音符を動かすドラッグと、始まりの線のドラッグ。 始めたときだけ持つ。 横に決まっても動かせるものがないとき
    /// (解析のフレームの値がない、計画が作れない) は `None` で、離すまで何もしない。
    drag: Option<BodyDrag>,
    /// 押した時点で「カーブを描く」が ON だったか。 ON の間は、音符の本体のドラッグで音符を動かさない。
    draw_mode: bool,
    /// 押した点の時刻を解決した後の範囲に持つ音符 (ON のときだけ。 縦の位置は問わない)。
    draw_target: Option<DrawableNote>,
    /// カーブを描くドラッグ。 始めたときだけ持つ。
    stroke: Option<CurveStroke>,
}

impl NoteSelectTool {
    /// ドラッグの最中の四角。 ドラッグでなければ `None`。
    pub fn band(&self) -> Option<Rect> {
        self.band
    }

    /// 半透明の音符のクリックで押したトラック。 取り出すと空になる。 半透明の音符のドラッグと、そのほかの操作では `None`。
    pub fn take_clicked_track(&mut self) -> Option<TrackId> {
        self.clicked_track.take()
    }

    /// 音符の音高を動かすドラッグの間、掴んだ音符 (押した音符) のトラックと識別子。 ドラッグを始める前 (押しただけ・4 px 未満)、
    /// 左右と右端のドラッグ、始まりの線のドラッグ、範囲のドラッグ、カーブを描くドラッグ、ドラッグを終えた・取り消した
    /// あとは `None`。
    pub fn grabbed_note(&self) -> Option<(TrackId, NoteId)> {
        match &self.drag {
            Some(BodyDrag::Pitch(drag)) => Some((drag.track, drag.grabbed)),
            _ => None,
        }
    }

    /// 左右と右端のドラッグの最中で、計画があるときの、そのドラッグの値。 それ以外は `None`。
    pub fn timing_drag(&self) -> Option<&TimingDrag> {
        match &self.drag {
            Some(BodyDrag::Timing(drag)) => Some(drag),
            _ => None,
        }
    }

    /// 始まりの線のドラッグの最中の、そのドラッグの値。 それ以外は `None`。
    pub fn onset_drag(&self) -> Option<&OnsetDrag> {
        match &self.drag {
            Some(BodyDrag::Onset(drag)) => Some(drag),
            _ => None,
        }
    }

    fn finish(&mut self) {
        self.band = None;
        self.before = None;
        self.drag = None;
        self.draw_target = None;
        self.stroke = None;
    }

    /// 左右のドラッグを始める。 解析のフレームの値がないか、計画が作れなければ `None`。 仮の版を作る前に呼ぶ
    /// (計画は押した時点の版から作る)。
    fn start_timing(
        &self,
        session: &Session,
        env: &NoteSelectEnv<'_>,
        pitch: &PitchDrag,
    ) -> Option<TimingDrag> {
        let sample_rate = env.timing?.sample_rate;
        let edit = if self.pressed_edge {
            TimingEdit::RightEdge
        } else {
            TimingEdit::Move
        };
        let notes: Vec<NoteId> = pitch.items.iter().map(|(id, _)| *id).collect();
        let plan = session.plan_timing(pitch.track, &notes, edit)?;
        let base_map = session.time_map(pitch.track)?;
        let offset = env
            .document
            .tracks()
            .iter()
            .find(|track| track.id == pitch.track)?
            .offset;
        // つかんだ端の、開始位置補正を含む出力時刻。 右端のドラッグでは、選んだどの音符の終わりも量のとおりに動く
        let span = base_map.note(pitch.grabbed)?.span;
        let len = match edit {
            TimingEdit::Move => 0,
            TimingEdit::RightEdge => i64::try_from(span.len.0).unwrap_or(i64::MAX),
        };
        let edge = SnapEdge {
            timebase: TrackTimebase::new(sample_rate, offset),
            at: TrackFrame(span.start.0.saturating_add(len).saturating_add(offset.0)),
        };
        Some(TimingDrag {
            track: pitch.track,
            edit,
            plan,
            base_map,
            selected: notes,
            grid: self.pressed_grid.clone(),
            edge,
            // 続けて呼ぶ `timing_step` が、今の値にする
            pointer: Pos2::ZERO,
            delta: 0,
            stop: None,
            snapping: false,
            snap_line: None,
        })
    }

    /// カーブを描くドラッグの 1 歩。 最初の 1 歩では、描く音符だけを選んで起点にし、押した点を軌跡に入れる。
    /// 軌跡のすべての点を持つ `DrawNoteCurve` で、仮の版を作り直す (範囲が広がるだけで、同じ範囲を置き換え直す)。
    fn draw_step(
        &mut self,
        session: &mut Session,
        env: &mut NoteSelectEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        let (Some(stroke), Some(draw)) = (&mut self.stroke, &env.draw) else {
            return;
        };
        if stroke.points.is_empty() {
            let (frame, cents) = draw.point_at(&stroke.note, press);
            stroke.points.insert(frame, cents);
            env.selection.select_only(stroke.track, stroke.note.id);
        }
        let (frame, cents) = draw.point_at(&stroke.note, now);
        stroke.points.insert(frame, cents);
        session.update_transaction(Command::DrawNoteCurve {
            track: stroke.track,
            note: stroke.note.id,
            points: stroke.points.iter().map(|(f, c)| (*f, *c)).collect(),
        });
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

/// 音高のドラッグの 1 歩。 マウスの縦の差を中心音高の差 (上が正) にして、選んだ音符を動かす。
fn pitch_step(
    session: &mut Session,
    env: &NoteSelectEnv<'_>,
    drag: &PitchDrag,
    press: Pos2,
    now: Pos2,
) {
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

/// 左右のドラッグの 1 歩。 押した点と今の点の x の差をフレーム数にし、計画が範囲に収めた値を、押した時点の版に当てる。
/// 吸い付くときは、つかんだ端の近くの線に合わせた量を、代わりに当てる。 量が 0 なら、仮の版を押した時点の版に戻す。
/// 拡大率は、動きのたびに今の値を使う。 文に出すポインターの位置、当てた量、吸い付く前の量の止まった原因、吸い付くか、
/// 吸い付いた線を覚える。
fn timing_step(
    session: &mut Session,
    env: &NoteSelectEnv<'_>,
    drag: &mut TimingDrag,
    press: Pos2,
    now: Pos2,
) {
    drag.pointer = now;
    let Some(timing) = env.timing else {
        return;
    };
    let dx = f64::from(now.x) - f64::from(press.x);
    let desired = offset_delta_samples(dx, timing.pixels_per_second, timing.sample_rate);
    let free = drag.plan.step(desired.0);
    drag.stop = free.stop;
    drag.snapping = env.snap_to_beat != env.alt_held;
    let snapped = drag
        .grid
        .as_ref()
        .filter(|_| drag.snapping)
        .and_then(|grid| {
            snap(
                grid,
                env.beat_resolution,
                drag.edge,
                dx,
                timing.pixels_per_second,
                drag.plan.range(),
            )
        });
    drag.snap_line = snapped.map(|found| found.line);
    let step = snapped.map_or(free, |found| drag.plan.step(found.delta));
    drag.delta = step.delta;
    match step.command {
        Some(command) => session.update_transaction_from_base(command),
        None => session.revert_transaction_draft(),
    }
}

/// 始まりの線のドラッグの 1 歩。 押した点と今の点の x の差をフレーム数にし、計画が許す範囲に収めた位置を、押した
/// 時点の版に当てる。 もとの位置なら、仮の版を押した時点の版に戻す。 選択は変えない。
/// 表示対象が動かしているトラックでない間は、値を変えない (換算は表示対象の音源のもの)。
fn onset_step(
    session: &mut Session,
    env: &NoteSelectEnv<'_>,
    drag: &mut OnsetDrag,
    press: Pos2,
    now: Pos2,
) {
    drag.pointer = now;
    let Some(timing) = env.timing.filter(|_| env.target == Some(drag.track)) else {
        return;
    };
    let desired = offset_delta_samples(
        f64::from(now.x) - f64::from(press.x),
        timing.pixels_per_second,
        timing.sample_rate,
    );
    let step = drag.plan.step(desired.0);
    drag.stop = step.stop;
    match step.command {
        Some(command) => session.update_transaction_from_base(command),
        None => session.revert_transaction_draft(),
    }
}

/// 選んだ音符の、動かす量の計算に使う値。
pub(crate) struct SelectedNote {
    pub id: NoteId,
    /// 解析した中心音高 (`center.base`)。
    pub base: f64,
    /// 今の有効な中心音高 (`Note::effective_center`)。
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
            effective: note.effective_center().0,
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

    /// 押した位置からの距離 (縦横の両方で測る。 始まりの線を押したときは横だけ)。 2 つの差は `f64` にしてから求める。
    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        let dx = f64::from(now.x) - f64::from(press.x);
        if self.pressed_line.is_some() {
            return dx.abs();
        }
        let dy = f64::from(now.y) - f64::from(press.y);
        dx.hypot(dy)
    }

    /// 音符の本体を押したドラッグ、始まりの線のドラッグ、カーブを描くドラッグだけが、トランザクションを使う。
    fn uses_transaction(&self) -> bool {
        self.pressed_on.is_some() || self.pressed_line.is_some() || self.draw_target.is_some()
    }

    fn on_press(&mut self, session: &mut Session, env: &mut NoteSelectEnv<'_>, press: Pos2) {
        self.band = None;
        self.before = None;
        self.drag = None;
        self.stroke = None;
        self.modifiers = env.modifiers;
        // ON のとき、押した点の時刻が音符の解決した後の範囲 `[left, right)` にあれば、その音符を描く対象にする
        self.draw_mode = env.draw_curve;
        self.edge_body = None;
        self.pressed_overlay = None;
        self.clicked_track = None;
        self.draw_target = env
            .draw
            .as_ref()
            .filter(|_| env.draw_curve)
            .and_then(|draw| {
                draw.notes
                    .iter()
                    .find(|note| note.left <= press.x && press.x < note.right)
            })
            .copied();
        self.onset_mode = env.edit_onsets;
        self.pressed_line = self
            .onset_mode
            .then(|| env.target.zip(onset_line_at(env.notes, press)))
            .flatten();
        // 右端が働くのは、「カーブを描く」と「発音位置を直す」が OFF で、解析のフレームの値があるときだけ。 つながった
        // 境目の線の上は、前面の音符でなく前の音符の右端になる
        let edge = (!env.draw_curve && !self.onset_mode && env.timing.is_some())
            .then(|| right_edge_at(env.notes, press))
            .flatten();
        self.pressed_edge = edge.is_some();
        self.pressed_on = edge.or_else(|| {
            env.notes
                .iter()
                .rev()
                .find(|(_, rect)| rect.contains(press))
                .map(|(id, _)| *id)
        });
        // 描ける (換算がある) のに押した点の時刻が音符の範囲の外 (本体の右端ちょうどなど) なら、本体の上でも空いた場所と同じ
        // 扱い (範囲の選択) にする。 描けないとき (換算がない) は、今のまま
        if self.draw_mode && env.draw.is_some() && self.draw_target.is_none() {
            self.edge_body = self.pressed_on.take();
        }
        // 表示対象の音符の本体 (と `edge_body`) に当たらないときだけ、半透明の音符を探す (重なるときは前面のトラック)。
        // ドラッグになったら見ない (空いた場所からのドラッグと同じ)
        if self.pressed_on.is_none() && self.edge_body.is_none() {
            self.pressed_overlay = env
                .overlays
                .iter()
                .rev()
                .find(|(_, rect)| rect.contains(press))
                .map(|(track, _)| *track);
        }
        // 横のドラッグが吸い付く線は、押した時点のテンポで決まる
        self.pressed_grid = self.pressed_on.and_then(|_| session.grid());
        // 「発音位置を直す」の間は、本体も線もドラッグで選択を変えないので、仮の選択をしない
        if !self.onset_mode
            && let (Some(id), Some(target)) = (self.pressed_on, env.target)
        {
            self.before = Some(env.selection.clone());
            apply_press(PressKind::of(self.modifiers), env, target, id);
        }
    }

    /// ドラッグを始める値を取る。
    ///
    /// - 「発音位置を直す」の間: 始まりの線なら計画を作る。 表示対象が押した時点と違うか、換算か計画が作れなければ
    ///   始めない。 線でない音符の本体からは始めない。 空いた場所からは始められる。
    /// - 「カーブを描く」の間: 描く音符があれば軌跡を用意する。 なければ、空いた場所からだけ始められる。
    /// - ほかは、音符の本体なら、動かす音符の押した時点の有効値と動かせる量の範囲を取る (動かす音符が見つからなければ
    ///   始めない)。 空いた場所からのドラッグは、いつでも始められる。
    fn can_begin(&mut self, session: &Session, env: &NoteSelectEnv<'_>) -> bool {
        if self.onset_mode {
            // 線は、仮の版を作る前に計画を作る。 線でない本体からは何もしない。 空いた場所からは範囲の選択
            let Some((track, note)) = self.pressed_line else {
                return self.pressed_on.is_none();
            };
            // 押した後に表示対象が替わっていたら始めない (替えた先の同じ番号の音符を動かさない)
            if env.target != Some(track) || env.timing.is_none() {
                return false;
            }
            let Some(plan) = session.plan_onset(track, note) else {
                return false;
            };
            self.drag = Some(BodyDrag::Onset(Box::new(OnsetDrag {
                track,
                plan,
                // 続けて呼ぶ `onset_step` が、今の値にする
                pointer: Pos2::ZERO,
                stop: None,
            })));
            return true;
        }
        if self.draw_mode {
            // カーブを描くドラッグ。 描く音符を持つなら始める。 持たないときは、空いた場所 (範囲の外。 描けるときは本体の上を含む)
            // の押下だけが範囲の選択になり、音符の本体の押下 (描けないとき) は何もしない (音符を動かさない)
            let Some(note) = self.draw_target else {
                return self.pressed_on.is_none();
            };
            let Some(track) = env.target.filter(|_| env.draw.is_some()) else {
                return false;
            };
            self.stroke = Some(CurveStroke {
                track,
                note,
                points: BTreeMap::new(),
            });
            return true;
        }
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
        self.drag = Some(BodyDrag::Undecided(PitchDrag {
            track: target,
            grabbed,
            grabbed_start,
            items: notes.iter().map(|note| (note.id, note.effective)).collect(),
            range: move_range(&bases_and_starts),
        }));
        true
    }

    /// 空いた場所からのドラッグの間は、押した点と今の点を対角にする四角を覚える。 音符の本体からのドラッグは、最初の
    /// 動きで向きを決め、縦なら中心音高を、横なら開始位置か長さを動かす。
    fn on_drag(
        &mut self,
        session: &mut Session,
        env: &mut NoteSelectEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        if self.stroke.is_some() {
            self.draw_step(session, env, press, now);
            return;
        }
        if let Some(BodyDrag::Onset(drag)) = &mut self.drag {
            onset_step(session, env, drag, press, now);
            return;
        }
        if self.pressed_on.is_none() {
            self.band = Some(Rect::from_two_pos(press, now));
            return;
        }
        let mut drag = match self.drag.take() {
            Some(BodyDrag::Undecided(pitch)) => {
                let dx = f64::from(now.x) - f64::from(press.x);
                let dy = f64::from(now.y) - f64::from(press.y);
                if dx.abs() > dy.abs() {
                    self.start_timing(session, env, &pitch)
                        .map(BodyDrag::Timing)
                } else {
                    Some(BodyDrag::Pitch(pitch))
                }
            }
            decided => decided,
        };
        match &mut drag {
            Some(BodyDrag::Pitch(pitch)) => pitch_step(session, env, pitch, press, now),
            Some(BodyDrag::Timing(timing)) => timing_step(session, env, timing, press, now),
            Some(BodyDrag::Undecided(_) | BodyDrag::Onset(_)) | None => {}
        }
        self.drag = drag;
    }

    /// ドラッグにならずに離した。 音符の本体を押していたら、押す前の選択に戻してから、f051 のクリックの規則を当てる。
    fn on_click(&mut self, _session: &mut Session, env: &mut NoteSelectEnv<'_>, _press: Pos2) {
        if let Some(before) = self.before.take() {
            *env.selection = before;
        }
        self.finish();
        // 半透明の音符のクリック: 選択は変えず (空いた場所のクリックの選択の解除もしない)、押したトラックを依頼する
        if let Some(track) = self.pressed_overlay.take() {
            self.clicked_track = Some(track);
            return;
        }
        let Some(target) = env.target else {
            return;
        };
        match self.pressed_on.or(self.edge_body) {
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
        let was_from_empty =
            self.pressed_on.is_none() && self.pressed_line.is_none() && self.stroke.is_none();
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
                overlays: &[],
                modifiers,
                snap_to_semitone: true,
                alt_held: false,
                snap_to_beat: true,
                beat_resolution: BeatResolution::Auto,
                cents_per_px: 100.0 / 19.0,
                draw_curve: false,
                draw: None,
                edit_onsets: false,
                timing: None,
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

    // ---- 半透明の音符の押下 (f075) ----

    const OVERLAY_B: TrackId = TrackId(2);
    const OVERLAY_C: TrackId = TrackId(3);

    fn body(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom))
    }

    /// 音符 1 (x 100〜200・y 0〜16) と音符 2 (x 300〜400) を表示対象の本体にし、`overlays` を半透明の音符にして、
    /// `events` を順に届ける。 最初の選択は音符 2 だけ。 返すのは、最後の選択と、取り出した押したトラック。
    fn run_overlay_events(
        overlays: &[(TrackId, Rect)],
        modifiers: Modifiers,
        events: &[ToolEvent],
    ) -> (NoteSelection, Option<TrackId>) {
        let tmp = TempDir::new();
        let mut session = empty_session(&tmp);
        let document = Arc::clone(session.document());
        let notes = [
            (NoteId(1), body(100.0, 0.0, 200.0, 16.0)),
            (NoteId(2), body(300.0, 0.0, 400.0, 16.0)),
        ];
        let mut selection = NoteSelection::default();
        select_only(&mut selection, 2);
        let mut machine = ToolMachine::new(NoteSelectTool::default());
        for event in events {
            let mut env = NoteSelectEnv {
                selection: &mut selection,
                document: &document,
                target: Some(TRACK),
                notes: &notes,
                overlays,
                modifiers,
                snap_to_semitone: true,
                alt_held: false,
                snap_to_beat: true,
                beat_resolution: BeatResolution::Auto,
                cents_per_px: 100.0 / 19.0,
                draw_curve: false,
                draw: None,
                edit_onsets: false,
                timing: None,
            };
            machine.handle(&mut session, &mut env, *event);
        }
        let clicked = machine.tool_mut().take_clicked_track();
        (selection, clicked)
    }

    fn click_events(pos: Pos2) -> [ToolEvent; 2] {
        [ToolEvent::Press(pos), ToolEvent::Release(pos)]
    }

    fn selected_ids(selection: &NoteSelection) -> Vec<u64> {
        selection.ids().iter().map(|id| id.0).collect()
    }

    #[test]
    fn a_click_on_an_overlay_outside_the_target_notes_returns_its_track_and_keeps_the_selection() {
        // 半透明の音符 (x 500〜600)。 表示対象の本体には当たらない
        let overlays = [(OVERLAY_B, body(500.0, 0.0, 600.0, 16.0))];
        let (selection, clicked) = run_overlay_events(
            &overlays,
            Modifiers::NONE,
            &click_events(Pos2::new(550.0, 8.0)),
        );
        assert_eq!(clicked, Some(OVERLAY_B));
        // 選択は音符 2 のまま (空いた場所のクリックの選択の解除もしない)
        assert_eq!(selected_ids(&selection), [2]);
        assert_eq!(selection.anchor(), Some(NoteId(2)));
    }

    #[test]
    fn the_overlay_click_does_not_depend_on_the_modifier_keys() {
        let overlays = [(OVERLAY_B, body(500.0, 0.0, 600.0, 16.0))];
        for modifiers in [
            Modifiers::NONE,
            Modifiers::SHIFT,
            Modifiers::CTRL,
            Modifiers::ALT,
            Modifiers::CTRL | Modifiers::SHIFT,
        ] {
            let (selection, clicked) =
                run_overlay_events(&overlays, modifiers, &click_events(Pos2::new(550.0, 8.0)));
            assert_eq!(clicked, Some(OVERLAY_B), "{modifiers:?}");
            assert_eq!(selected_ids(&selection), [2], "{modifiers:?}");
        }
    }

    #[test]
    fn the_overlay_edges_are_inclusive_and_one_pixel_outside_is_an_empty_click() {
        let overlays = [(OVERLAY_B, body(500.0, 0.0, 600.0, 16.0))];
        // 本体の端ちょうど (左上・右下) は当たる
        for pos in [Pos2::new(500.0, 0.0), Pos2::new(600.0, 16.0)] {
            let (_, clicked) = run_overlay_events(&overlays, Modifiers::NONE, &click_events(pos));
            assert_eq!(clicked, Some(OVERLAY_B), "{pos:?}");
        }
        // 1 px 外は、空いた場所のクリック (修飾キーなしは選択の解除)
        for pos in [
            Pos2::new(499.0, 8.0),
            Pos2::new(601.0, 8.0),
            Pos2::new(550.0, -1.0),
            Pos2::new(550.0, 17.0),
        ] {
            let (selection, clicked) =
                run_overlay_events(&overlays, Modifiers::NONE, &click_events(pos));
            assert_eq!(clicked, None, "{pos:?}");
            assert!(selection.ids().is_empty(), "{pos:?}: 選択の解除");
        }
    }

    #[test]
    fn a_press_on_a_target_note_body_wins_over_an_overlay_there() {
        // 半透明の音符 (x 120〜250) は音符 1 の本体 (x 100〜200) の右半分と重なる
        let overlays = [(OVERLAY_B, body(120.0, 0.0, 250.0, 16.0))];
        // 重なる位置 (x 150): 音符 1 の操作 (音符 1 だけが選ばれる)。 トラックは返さない
        let (selection, clicked) = run_overlay_events(
            &overlays,
            Modifiers::NONE,
            &click_events(Pos2::new(150.0, 8.0)),
        );
        assert_eq!(clicked, None);
        assert_eq!(selected_ids(&selection), [1]);
        // 本体の右端ちょうど (x 200) も本体: 音符 1
        let (selection, clicked) = run_overlay_events(
            &overlays,
            Modifiers::NONE,
            &click_events(Pos2::new(200.0, 8.0)),
        );
        assert_eq!(clicked, None);
        assert_eq!(selected_ids(&selection), [1]);
        // 本体の 1 px 外 (x 201) で半透明の音符の中: トラックを返し、選択は変えない
        let (selection, clicked) = run_overlay_events(
            &overlays,
            Modifiers::NONE,
            &click_events(Pos2::new(201.0, 8.0)),
        );
        assert_eq!(clicked, Some(OVERLAY_B));
        assert_eq!(selected_ids(&selection), [2]);
    }

    #[test]
    fn the_front_overlay_wins_where_overlays_overlap() {
        // 描く順は B、C (C が前面)。 x 550〜600 は重なる
        let overlays = [
            (OVERLAY_B, body(500.0, 0.0, 600.0, 16.0)),
            (OVERLAY_C, body(550.0, 0.0, 650.0, 16.0)),
        ];
        let click = |x: f32| {
            run_overlay_events(&overlays, Modifiers::NONE, &click_events(Pos2::new(x, 8.0))).1
        };
        assert_eq!(click(575.0), Some(OVERLAY_C), "重なる位置は前面");
        assert_eq!(click(549.0), Some(OVERLAY_B), "C の 1 px 外 (B だけ)");
        assert_eq!(click(550.0), Some(OVERLAY_C), "C の左端ちょうど");
        assert_eq!(click(601.0), Some(OVERLAY_C), "B の 1 px 外 (C だけ)");
        // 描く順が逆なら、B が前面
        let reversed = [overlays[1], overlays[0]];
        let (_, clicked) = run_overlay_events(
            &reversed,
            Modifiers::NONE,
            &click_events(Pos2::new(575.0, 8.0)),
        );
        assert_eq!(clicked, Some(OVERLAY_B));
    }

    #[test]
    fn dragging_from_an_overlay_is_a_range_drag_and_returns_no_track() {
        // 半透明の音符 (x 120〜250) の外側の x 250 付近から、音符 1 の本体にかかる四角を作る
        let overlays = [(OVERLAY_B, body(120.0, 20.0, 250.0, 36.0))];
        let press = Pos2::new(240.0, 28.0);
        let release = Pos2::new(150.0, 8.0);
        let (selection, clicked) = run_overlay_events(
            &overlays,
            Modifiers::NONE,
            &[
                ToolEvent::Press(press),
                ToolEvent::Move(release),
                ToolEvent::Release(release),
            ],
        );
        assert_eq!(clicked, None);
        // 四角が音符 1 の本体にかかる: 範囲のドラッグの選択 (置き換え) で音符 1 だけ
        assert_eq!(selected_ids(&selection), [1]);
    }

    #[test]
    fn the_overlay_click_threshold_is_under_four_pixels_in_any_direction() {
        let overlays = [(OVERLAY_B, body(500.0, 0.0, 600.0, 16.0))];
        let press = Pos2::new(550.0, 8.0);
        for (dx, dy, is_click) in [
            (3.0_f32, 0.0_f32, true),
            (0.0, 3.0, true),
            (4.0, 0.0, false),
            (0.0, 4.0, false),
            (3.0, 3.0, false),
        ] {
            let to = Pos2::new(press.x + dx, press.y + dy);
            let (_, clicked) = run_overlay_events(
                &overlays,
                Modifiers::NONE,
                &[
                    ToolEvent::Press(press),
                    ToolEvent::Move(to),
                    ToolEvent::Release(to),
                ],
            );
            assert_eq!(clicked.is_some(), is_click, "動き ({dx}, {dy})");
        }
    }

    #[test]
    fn the_clicked_track_is_taken_once_and_a_later_empty_press_does_not_return_it() {
        let overlays = [(OVERLAY_B, body(500.0, 0.0, 600.0, 16.0))];
        let tmp = TempDir::new();
        let mut session = empty_session(&tmp);
        let document = Arc::clone(session.document());
        let mut selection = NoteSelection::default();
        let mut machine = ToolMachine::new(NoteSelectTool::default());
        let mut run = |machine: &mut ToolMachine<NoteSelectTool>, pos: Pos2| {
            for event in click_events(pos) {
                let mut env = NoteSelectEnv {
                    selection: &mut selection,
                    document: &document,
                    target: Some(TRACK),
                    notes: &[],
                    overlays: &overlays,
                    modifiers: Modifiers::NONE,
                    snap_to_semitone: true,
                    alt_held: false,
                    snap_to_beat: true,
                    beat_resolution: BeatResolution::Auto,
                    cents_per_px: 100.0 / 19.0,
                    draw_curve: false,
                    draw: None,
                    edit_onsets: false,
                    timing: None,
                };
                machine.handle(&mut session, &mut env, event);
            }
        };
        // 半透明の音符を押して、取り出す前に、空いた場所を押して離す
        run(&mut machine, Pos2::new(550.0, 8.0));
        run(&mut machine, Pos2::new(50.0, 8.0));
        assert_eq!(machine.tool_mut().take_clicked_track(), None);
        // 半透明の音符のクリックは、取り出すと空になる
        run(&mut machine, Pos2::new(550.0, 8.0));
        assert_eq!(machine.tool_mut().take_clicked_track(), Some(OVERLAY_B));
        assert_eq!(machine.tool_mut().take_clicked_track(), None);
    }

    #[test]
    fn a_cancelled_overlay_press_returns_no_track() {
        let overlays = [(OVERLAY_B, body(500.0, 0.0, 600.0, 16.0))];
        for kind in [CancelKind::Commit, CancelKind::Discard] {
            let (_, clicked) = run_overlay_events(
                &overlays,
                Modifiers::NONE,
                &[
                    ToolEvent::Press(Pos2::new(550.0, 8.0)),
                    ToolEvent::Cancel(kind),
                ],
            );
            assert_eq!(clicked, None, "{kind:?}");
        }
    }

    #[test]
    fn an_edge_body_press_keeps_the_target_rule_even_over_an_overlay() {
        // 「カーブを描く」が ON で、本体 (x 100〜200) の右端ちょうど (x 200) は時刻が範囲の外 (`edge_body`)。
        // そこに半透明の音符があっても、表示対象の音符 1 のクリックとして扱い、トラックは返さない
        let tmp = TempDir::new();
        let mut session = empty_session(&tmp);
        let document = Arc::clone(session.document());
        let notes = [(NoteId(1), body(100.0, 0.0, 200.0, 16.0))];
        let overlays = [(OVERLAY_B, body(150.0, 0.0, 250.0, 16.0))];
        let drawable = [DrawableNote {
            id: NoteId(1),
            left: 100.0,
            right: 200.0,
            src: SourceRange {
                start: SourceFrame(0),
                end: SourceFrame(48000),
            },
        }];
        let axis = PitchAxis::new();
        let source_frame_at = |_: f32| Some(SourceFrame(0));
        let mut selection = NoteSelection::default();
        let mut machine = ToolMachine::new(NoteSelectTool::default());
        for event in click_events(Pos2::new(200.0, 8.0)) {
            let mut env = NoteSelectEnv {
                selection: &mut selection,
                document: &document,
                target: Some(TRACK),
                notes: &notes,
                overlays: &overlays,
                modifiers: Modifiers::NONE,
                snap_to_semitone: true,
                alt_held: false,
                snap_to_beat: true,
                beat_resolution: BeatResolution::Auto,
                cents_per_px: 100.0 / 19.0,
                draw_curve: true,
                draw: Some(CurveDrawEnv {
                    notes: &drawable,
                    axis: &axis,
                    area_top: 0.0,
                    hop: 240,
                    source_frame_at: &source_frame_at,
                }),
                edit_onsets: false,
                timing: None,
            };
            machine.handle(&mut session, &mut env, event);
        }
        assert_eq!(machine.tool_mut().take_clicked_track(), None);
        assert_eq!(selected_ids(&selection), [1]);
        // 右端の 1 px 外 (x 201) は本体の外で半透明の音符の中: トラックを返す
        for event in click_events(Pos2::new(201.0, 8.0)) {
            let mut env = NoteSelectEnv {
                selection: &mut selection,
                document: &document,
                target: Some(TRACK),
                notes: &notes,
                overlays: &overlays,
                modifiers: Modifiers::NONE,
                snap_to_semitone: true,
                alt_held: false,
                snap_to_beat: true,
                beat_resolution: BeatResolution::Auto,
                cents_per_px: 100.0 / 19.0,
                draw_curve: true,
                draw: Some(CurveDrawEnv {
                    notes: &drawable,
                    axis: &axis,
                    area_top: 0.0,
                    hop: 240,
                    source_frame_at: &source_frame_at,
                }),
                edit_onsets: false,
                timing: None,
            };
            machine.handle(&mut session, &mut env, event);
        }
        assert_eq!(machine.tool_mut().take_clicked_track(), Some(OVERLAY_B));
    }
}
