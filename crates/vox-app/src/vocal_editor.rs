//! ボーカル編集の表示対象と縦軸 (`vocal_editor_target`、`PitchAxis`、`VocalEditorState`) と、ピッチカーブの間引き。
//!
//! egui の型を持たない純粋なロジック。 描画 (`vocal_editor_view`) とマウスホイール・置き直し (`app`) がこれを使う。

use vox_core::{Cents, Document, SnapUnit, TrackId, TrackRole};

use crate::track_list::display_order;

/// 表示できる音高の範囲の上端 (セント)。 MIDI ノート番号 108 (C8) の段の上端。
pub const PITCH_TOP_CENTS: f64 = 10850.0;
/// 表示できる音高の範囲の下端 (セント)。 MIDI ノート番号 21 (A0) の段の下端。
pub const PITCH_BOTTOM_CENTS: f64 = 2050.0;
/// 縦の拡大率 (1 半音あたりの px) の既定。
pub const DEFAULT_PX_PER_SEMITONE: f64 = 19.0;
/// 縦の拡大率の下限 (px)。
pub const MIN_PX_PER_SEMITONE: f64 = 8.0;
/// 縦の拡大率の上限 (px)。
pub const MAX_PX_PER_SEMITONE: f64 = 48.0;
/// 音符がないときに、合わせる高さの中央に置く音高 (セント)。 C4 (MIDI ノート番号 60)。
pub const DEFAULT_CENTER_CENTS: Cents = Cents(6000.0);
/// 縦の拡大・縮小の 1 段 (1 ノッチ) の倍率。
pub const ZOOM_FACTOR: f64 = 1.25;
/// 縦のスクロールの 1 段 (1 ノッチ) の量 (px)。
pub const SCROLL_STEP_PX: f64 = 40.0;

/// 表示対象の歌ってみたボーカルのトラック。 ボーカル編集、ガイドの ①-2、「解析」の
/// `音符を解析し直す` と `歌い出しの位置を解析し直す` の対象。
///
/// 選んでいるトラック (`selected`) が歌ってみたボーカルならそのトラック。 そうでなければ (カラオケ音源を選んでいる、
/// 選んでいない、ドキュメントにない `TrackId` を選んでいる) トラック一覧の表示順で最も上の歌ってみたボーカル。
/// 歌ってみたボーカルがなければ `None`。
pub fn vocal_editor_target(selected: Option<TrackId>, document: &Document) -> Option<TrackId> {
    let tracks = document.tracks();
    let selected_cover_vocal = selected.filter(|id| {
        tracks
            .iter()
            .any(|track| track.id == *id && track.role == TrackRole::CoverVocal)
    });
    selected_cover_vocal.or_else(|| {
        display_order(tracks)
            .iter()
            .find(|track| track.role == TrackRole::CoverVocal)
            .map(|track| track.id)
    })
}

/// 縦軸。 セント ⇔ y の変換と、縦の表示位置、縦の拡大率。 UI 状態で、保存しない。
///
/// y = (範囲の上端 (10850 セント) − セント) ÷ 100 × `px_per_semitone` − `scroll_px`。 y は、ボーカル編集の
/// 中身の領域の上端からの距離 (px)。 `scroll_px` は、範囲の上端から表示の上端までの距離 (px) で、
/// 0 以上、`max(0, 範囲の高さ − 表示の高さ)` 以下に制限する。 範囲の高さは 88 段 × `px_per_semitone`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchAxis {
    px_per_semitone: f64,
    scroll_px: f64,
    view_height: f64,
}

impl PitchAxis {
    /// 拡大率が既定 (19 px)、縦の表示位置が範囲の上端、表示の高さが 0 の縦軸。
    pub fn new() -> Self {
        Self {
            px_per_semitone: DEFAULT_PX_PER_SEMITONE,
            scroll_px: 0.0,
            view_height: 0.0,
        }
    }

    /// 縦の拡大率 (1 半音あたりの px)。 テストが読む。
    #[cfg(test)]
    pub fn px_per_semitone(&self) -> f64 {
        self.px_per_semitone
    }

    /// 範囲の上端から表示の上端までの距離 (px)。 テストが読む。
    #[cfg(test)]
    pub fn scroll_px(&self) -> f64 {
        self.scroll_px
    }

    /// 表示の高さ (px)。 テストが読む。
    #[cfg(test)]
    pub fn view_height(&self) -> f64 {
        self.view_height
    }

    /// 音高 `cents` の y。 範囲の外の音高は、表示の外の y になる。
    pub fn cents_to_y(&self, cents: Cents) -> f64 {
        (PITCH_TOP_CENTS - cents.0) / 100.0 * self.px_per_semitone - self.scroll_px
    }

    /// y の音高。 `cents_to_y` の逆。
    pub fn y_to_cents(&self, y: f64) -> Cents {
        Cents(PITCH_TOP_CENTS - (y + self.scroll_px) / self.px_per_semitone * 100.0)
    }

    /// 表示の高さを設定し、制限をかけ直す。 負の値と有限でない値は 0 として扱う。
    pub fn set_view_height(&mut self, view_height: f64) {
        self.view_height = valid_height(view_height);
        self.clamp();
    }

    /// `notches` 段 (手前 (下) が正) スクロールする。 手前に回すと、低い音高が見える。 1 段 40 px。
    pub fn scroll_by_notches(&mut self, notches: i32) {
        self.scroll_px += f64::from(notches) * SCROLL_STEP_PX;
        self.clamp();
    }

    /// 縦の拡大・縮小。 `notches` は手前 (下) が正で、`TimeAxis::zoom_by_steps_at` と同じ向き。
    /// 負 (奥) なら拡大、正 (手前) なら縮小を `|notches|` 回行う。 1 段で 1.25 倍 (縮小は 1 ÷ 1.25 倍) し、
    /// 8 px と 48 px で止める。 `y` (領域の上端からの距離) の音高を、同じ y に保つ。 1 段ごとに制限をかける。
    pub fn zoom_by_notches_at(&mut self, y: f64, notches: i32) {
        for _ in 0..notches.unsigned_abs() {
            let cents_at_y = self.y_to_cents(y);
            let factor = if notches < 0 {
                ZOOM_FACTOR
            } else {
                1.0 / ZOOM_FACTOR
            };
            self.px_per_semitone =
                (self.px_per_semitone * factor).clamp(MIN_PX_PER_SEMITONE, MAX_PX_PER_SEMITONE);
            self.scroll_px = (PITCH_TOP_CENTS - cents_at_y.0) / 100.0 * self.px_per_semitone - y;
            self.clamp();
        }
    }

    /// 音高 `cents` を `centering_height` の高さの中央に置き、その高さで制限してから、表示の高さでも制限する。
    /// `centering_height` は合わせるときだけの高さで、表示の高さは変えない。 負の値と有限でない値は 0 として扱う。
    pub fn center_on(&mut self, cents: Cents, centering_height: f64) {
        let centering_height = valid_height(centering_height);
        self.scroll_px =
            (PITCH_TOP_CENTS - cents.0) / 100.0 * self.px_per_semitone - centering_height / 2.0;
        self.clamp_to(centering_height);
        self.clamp();
    }

    /// `scroll_px` の不変条件。 0 以上、`max(0, 範囲の高さ − 表示の高さ)` 以下にする。
    fn clamp(&mut self) {
        self.clamp_to(self.view_height);
    }

    /// `scroll_px` を、表示の高さが `height` のときに音域の外が見えない範囲にする。
    fn clamp_to(&mut self, height: f64) {
        let range_height = (PITCH_TOP_CENTS - PITCH_BOTTOM_CENTS) / 100.0 * self.px_per_semitone;
        let upper = (range_height - height).max(0.0);
        self.scroll_px = self.scroll_px.max(0.0).min(upper);
    }
}

impl Default for PitchAxis {
    fn default() -> Self {
        Self::new()
    }
}

/// 高さとして使える値。 負の値と有限でない値は 0。
fn valid_height(height: f64) -> f64 {
    if height.is_finite() {
        height.max(0.0)
    } else {
        0.0
    }
}

/// 縦の表示位置の合わせ具合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PitchFit {
    /// ドキュメントを差し替えて、まだボーカル編集を描いていない。
    Replaced,
    /// 起動か差し替えの後、歌ってみたボーカルがまだ表示されていない (起動時の値)。
    AwaitingVocal,
    /// まだ自分の歌の音符に合わせていない (C4 かお手本に合わせただけか、歌ってみたボーカルが 0 本になった)。
    AwaitingNotes,
    /// 自分の歌の音符に合わせた後 (半透明の音符のクリックを含む)。
    Fitted,
}

/// 縦の表示位置を合わせる相手の音符。 `centers` は合わせるときだけ呼ぶ。
pub struct NotesToFit<F: FnOnce() -> Vec<Cents>> {
    pub count: usize,
    pub centers: F,
}

/// ボーカル編集の UI 状態。 保存しない。
#[derive(Debug, Clone, PartialEq)]
pub struct VocalEditorState {
    pub axis: PitchAxis,
    /// 「表示」>「ピッチカーブ」。
    pub show_curve: bool,
    /// 「表示」>「お手本のピッチ」。 起動時は ON。 保存しない。 ドキュメントの差し替えでは変えない。
    pub show_reference: bool,
    /// 「表示」>「声の大きさ」。 ボーカル編集の下端の声の大きさのグラフの欄。 保存しない。 ドキュメントの差し替えでは変えない。
    pub show_loudness: bool,
    /// 「半音に合わせる」(右ペインの「詳細」の「音符」の欄)。 アプリを起動するたびに ON。 ドキュメントの差し替えでは変えない。
    pub snap_to_semitone: bool,
    /// 「拍に合わせる」(右ペインの「詳細」の「音符」の欄とガイドの ①-4)。 アプリを起動するたびに ON。 保存しない。 ドキュメントの
    /// 差し替えでは変えない。
    pub snap_to_beat: bool,
    /// 吸い付く線の合わせる単位 (右ペインの「詳細」の「音符」の欄とガイドの ①-4)。 起動時は `16分`。 保存しない。
    pub snap_unit: SnapUnit,
    /// 「カーブを描く」(右ペインの「詳細」の「音符」の欄)。 起動時は OFF。 保存しない。 右ペインを「ガイド」にすると OFF に戻る。
    /// ドキュメントの差し替えでは変えない。
    pub draw_curve: bool,
    /// 「発音位置を直す」(右ペインの「詳細」の「音符」の欄)。 扱いは `draw_curve` と同じで、2 つは同時に ON にならない。
    pub edit_onsets: bool,
    fit: PitchFit,
    /// お手本に合わせたとみなす。 真の間は、お手本には合わせない。
    reference_fitted: bool,
    /// 歌ってみたボーカルがあって、まだ `note_no_vocal` で 0 本になったことを知らされていない。
    had_cover: bool,
}

impl VocalEditorState {
    pub fn new() -> Self {
        Self {
            axis: PitchAxis::new(),
            show_curve: true,
            show_reference: true,
            show_loudness: true,
            snap_to_semitone: true,
            snap_to_beat: true,
            snap_unit: SnapUnit::default(),
            draw_curve: false,
            edit_onsets: false,
            fit: PitchFit::AwaitingVocal,
            reference_fitted: false,
            had_cover: false,
        }
    }

    /// 毎フレームの描く前に呼ぶ。 表示の高さを設定して制限をかけ、縦の表示位置を合わせるか判定する。
    /// 合わせるのは、次の 3 つの場面だけ。 表示対象 `target` が切り替わっただけでは合わせない。
    /// - ドキュメントの差し替え (`request_recenter`) か起動の後、歌ってみたボーカルが初めて表示されたとき。 差し替えの後は、
    ///   表示対象がなくても 1 回合わせる。
    /// - その後、まだ自分の歌の音符に合わせていない間に、表示対象の音符が 1 個以上になったとき。
    /// - 表示対象がない間に、お手本の音符 (`reference`) が初めて出たとき。 合わせた後に歌ってみたボーカルが表示されても、
    ///   その音符が出るまでは動かさない (C4 にも合わせない)。
    ///
    /// 合わせるときは、相手の `centers` (音符の高さ。 `count` 個) の中央値を `centering_height` の中央に置く
    /// (`PitchAxis::center_on`)。 表示対象に音符がなければ 6000 セント。 `centers` は、中央値に合わせるときだけ呼ぶ。
    /// `centering_height` は、ステータス表示がプロジェクトの名前の行だけのときの音符の領域の高さで、合わせるときだけ使う。
    pub fn prepare(
        &mut self,
        target: Option<TrackId>,
        view_height: f64,
        centering_height: f64,
        own: NotesToFit<impl FnOnce() -> Vec<Cents>>,
        reference: NotesToFit<impl FnOnce() -> Vec<Cents>>,
    ) {
        self.axis.set_view_height(view_height);
        if target.is_some() {
            self.had_cover = true;
        } else if reference.count > 0 && !self.reference_fitted && self.fit != PitchFit::Fitted {
            self.center_on_median((reference.centers)(), centering_height);
            self.reference_fitted = true;
            self.fit = PitchFit::AwaitingNotes;
            return;
        }
        let has_notes = own.count > 0;
        let next = match (self.fit, target) {
            (PitchFit::Replaced, None) => PitchFit::AwaitingVocal,
            (PitchFit::Replaced | PitchFit::AwaitingVocal, Some(_)) if !has_notes => {
                PitchFit::AwaitingNotes
            }
            (PitchFit::Replaced | PitchFit::AwaitingVocal | PitchFit::AwaitingNotes, Some(_))
                if has_notes =>
            {
                PitchFit::Fitted
            }
            _ => return,
        };
        let centers = if has_notes {
            (own.centers)()
        } else {
            Vec::new()
        };
        self.center_on_median(centers, centering_height);
        self.fit = next;
    }

    /// `centers` の中央値 (空なら 6000 セント) を、`centering_height` の中央に置く。
    fn center_on_median(&mut self, centers: Vec<Cents>, centering_height: f64) {
        let center = median_cents(centers).unwrap_or(DEFAULT_CENTER_CENTS);
        self.axis.center_on(center, centering_height);
    }

    /// まだ音符に合わせていなくても、以後は合わせた後とみなす。 半透明の音符のクリックで表示対象を切り替えるときに呼ぶ
    /// (クリックした音符が同じ位置に見え続ける)。 起動か差し替えの後で、歌ってみたボーカルがまだ表示されていなければ、
    /// 何もしない (差し替えが先に決まる)。
    pub fn keep_position(&mut self) {
        if self.fit == PitchFit::AwaitingNotes {
            self.fit = PitchFit::Fitted;
        }
    }

    /// 歌ってみたボーカルが 1 本もない間、毎回呼んでよい。 次に自分の歌の音符が表示されたときに改めて合わせる。 この時点
    /// では縦の表示位置を動かさない。
    ///
    /// 歌ってみたボーカルがなくなった後の最初の 1 回は、お手本についても合わせ直す状態にする。 ただし、その時点で
    /// お手本の音符が出ていれば (`reference_shown`)、お手本には合わせたとみなす (今の位置のまま見続ける)。
    pub fn note_no_vocal(&mut self, reference_shown: bool) {
        if self.had_cover {
            self.reference_fitted = reference_shown;
            self.had_cover = false;
        }
        if self.fit == PitchFit::Fitted {
            self.fit = PitchFit::AwaitingNotes;
        }
    }

    /// 歌ってみたボーカルがある間、呼ぶ。 `prepare` が呼ばれない (「ミキサー」のタブを出している) 間に読み込んで消しても、
    /// `note_no_vocal` で「消した」と分かるようにする。 起動か差し替えの後で、歌ってみたボーカルがまだ表示されていなければ、
    /// 数えない (次のお手本への位置合わせを妨げない)。
    pub fn note_vocal(&mut self) {
        if matches!(self.fit, PitchFit::AwaitingNotes | PitchFit::Fitted) {
            self.had_cover = true;
        }
    }

    /// ドキュメントの差し替え (新規・開く・復旧) の後に呼ぶ。 次の `prepare` で、縦の表示位置を合わせ直す。
    /// 拡大率と `show_curve` は変えない。
    pub fn request_recenter(&mut self) {
        self.fit = PitchFit::Replaced;
        self.reference_fitted = false;
        self.had_cover = false;
    }
}

/// 音高の中央値。 偶数個なら中央の 2 つの平均。 空なら `None`。
fn median_cents(mut centers: Vec<Cents>) -> Option<Cents> {
    centers.sort_by(|a, b| a.0.total_cmp(&b.0));
    let middle = centers.len() / 2;
    match centers.len() {
        0 => None,
        len if len % 2 == 1 => Some(centers[middle]),
        _ => Some(Cents((centers[middle - 1].0 + centers[middle].0) / 2.0)),
    }
}

impl Default for VocalEditorState {
    fn default() -> Self {
        Self::new()
    }
}

/// 1 区間 (有声の連続) の (x, y) の点を、1 px の列 (x の整数部が同じ連続した点) ごとに間引く。
/// 列ごとに、最初・y が最小 (同じ値なら先の点)・y が最大 (同じ値なら先の点)・最後の点を、時刻の順に残す。
/// 同じ点は 1 回だけ残す。 1 px に 1 点以下の入力は、そのまま返す。 `points` は時刻の順で、x は昇順とする。
pub fn thin_curve(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut thinned = Vec::with_capacity(points.len());
    let mut start = 0;
    while start < points.len() {
        let column = points[start].0.floor();
        let end = start
            + points[start..]
                .iter()
                .take_while(|point| point.0.floor() == column)
                .count()
                .max(1);
        let group = &points[start..end];
        let mut min_index = 0;
        let mut max_index = 0;
        for (index, point) in group.iter().enumerate() {
            if point.1 < group[min_index].1 {
                min_index = index;
            }
            if point.1 > group[max_index].1 {
                max_index = index;
            }
        }
        let mut kept = [0, min_index, max_index, group.len() - 1];
        kept.sort_unstable();
        for (position, &index) in kept.iter().enumerate() {
            if position == 0 || kept[position - 1] != index {
                thinned.push(group[index]);
            }
        }
        start = end;
    }
    thinned
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vox_core::{
        AnalysisFrames, FakeOutput, FrameClass, NoteId, Session, SessionConfig, SourceHash,
        TrackRole, VocalAnalysis, fake_device,
    };
    use vox_testkit::TempDir;

    /// 役割の並びからドキュメントを作る。 トラックの識別子は 1 から順に振られる。
    fn document(roles: &[TrackRole]) -> Document {
        roles.iter().fold(Document::new(), |document, role| {
            document.with_track_added(*role, SourceHash([0; 32]), String::new())
        })
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "actual {actual} expected {expected}"
        );
    }

    /// 拡大率 19 px、表示の高さ 400 px の縦軸 (範囲 1672 px、`scroll_px` の上限は 1272)。
    fn axis_19_400() -> PitchAxis {
        let mut axis = PitchAxis::new();
        axis.set_view_height(400.0);
        axis
    }

    // ---- vocal_editor_target ----

    #[test]
    fn target_is_the_selected_cover_vocal() {
        let doc = document(&[
            TrackRole::Karaoke,
            TrackRole::CoverVocal,
            TrackRole::CoverVocal,
        ]);
        assert_eq!(
            vocal_editor_target(Some(TrackId(3)), &doc),
            Some(TrackId(3))
        );
        assert_eq!(
            vocal_editor_target(Some(TrackId(2)), &doc),
            Some(TrackId(2))
        );
    }

    #[test]
    fn target_falls_back_to_the_top_cover_vocal_in_display_order() {
        // 表示順で最も上の行は Karaoke(1) だが、表示対象は歌ってみたボーカルの段の 1 つ目にする。
        let doc = document(&[
            TrackRole::Karaoke,
            TrackRole::CoverVocal,
            TrackRole::CoverVocal,
        ]);
        // カラオケを選ぶ。
        assert_eq!(
            vocal_editor_target(Some(TrackId(1)), &doc),
            Some(TrackId(2))
        );
        // 選んでいない。
        assert_eq!(vocal_editor_target(None, &doc), Some(TrackId(2)));
        // 存在しない TrackId を選んでいる。
        assert_eq!(
            vocal_editor_target(Some(TrackId(99)), &doc),
            Some(TrackId(2))
        );
    }

    #[test]
    fn target_ignores_other_roles_and_is_none_without_a_cover_vocal() {
        let doc = document(&[
            TrackRole::Karaoke,
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
            TrackRole::OriginalKaraoke,
        ]);
        assert_eq!(vocal_editor_target(Some(TrackId(2)), &doc), None);
        assert_eq!(vocal_editor_target(Some(TrackId(3)), &doc), None);
        assert_eq!(vocal_editor_target(Some(TrackId(4)), &doc), None);
        assert_eq!(vocal_editor_target(None, &doc), None);
        assert_eq!(vocal_editor_target(None, &Document::new()), None);
    }

    #[test]
    fn target_with_a_selected_non_cover_track_picks_the_cover_vocal() {
        let doc = document(&[TrackRole::OriginalMix, TrackRole::CoverVocal]);
        assert_eq!(
            vocal_editor_target(Some(TrackId(1)), &doc),
            Some(TrackId(2))
        );
    }

    // ---- PitchAxis ----

    #[test]
    fn new_axis_has_the_default_zoom_and_no_scroll() {
        let axis = PitchAxis::new();
        assert_eq!(axis.px_per_semitone(), 19.0);
        assert_eq!(axis.scroll_px(), 0.0);
        assert_eq!(axis.view_height(), 0.0);
        assert_eq!(PitchAxis::default(), axis);
    }

    #[test]
    fn cents_to_y_puts_the_top_of_the_range_at_zero() {
        let axis = axis_19_400();
        assert_eq!(axis.cents_to_y(Cents(10850.0)), 0.0);
        assert_eq!(axis.cents_to_y(Cents(10750.0)), 19.0);
        // MIDI 21 の段の下端は範囲の下端: 88 × 19 = 1672 px。
        assert_eq!(axis.cents_to_y(Cents(2050.0)), 1672.0);
    }

    #[test]
    fn cents_to_y_subtracts_the_scroll() {
        let mut axis = axis_19_400();
        axis.scroll_px = 100.0;
        assert_eq!(axis.cents_to_y(Cents(10850.0)), -100.0);
        assert_eq!(axis.cents_to_y(Cents(10750.0)), -81.0);
    }

    #[test]
    fn y_to_cents_is_the_inverse_of_cents_to_y() {
        let mut axis = axis_19_400();
        axis.scroll_px = 160.0;
        // (30 + 160) / 19 = 10 半音 = 1000 セント下。
        assert_eq!(axis.y_to_cents(30.0), Cents(9850.0));
        assert_eq!(axis.cents_to_y(Cents(9850.0)), 30.0);
        axis.scroll_px = 0.0;
        assert_eq!(axis.y_to_cents(0.0), Cents(10850.0));
        assert_eq!(axis.y_to_cents(19.0), Cents(10750.0));
    }

    #[test]
    fn scroll_by_one_notch_moves_40_px_and_stops_at_the_top() {
        let mut axis = axis_19_400();
        axis.scroll_by_notches(1);
        assert_eq!(axis.scroll_px(), 40.0);
        axis.scroll_by_notches(2);
        assert_eq!(axis.scroll_px(), 120.0);
        axis.scroll_by_notches(-1);
        assert_eq!(axis.scroll_px(), 80.0);
        // 上端 (0) の両側。
        axis.scroll_px = 41.0;
        axis.scroll_by_notches(-1);
        assert_eq!(axis.scroll_px(), 1.0);
        axis.scroll_px = 40.0;
        axis.scroll_by_notches(-1);
        assert_eq!(axis.scroll_px(), 0.0);
        axis.scroll_px = 39.0;
        axis.scroll_by_notches(-1);
        assert_eq!(axis.scroll_px(), 0.0);
        axis.scroll_by_notches(-3);
        assert_eq!(axis.scroll_px(), 0.0);
    }

    #[test]
    fn scroll_stops_at_the_bottom_1272() {
        // 88 × 19 − 400 = 1272。 下端の両側。
        let mut axis = axis_19_400();
        axis.scroll_px = 1231.0;
        axis.scroll_by_notches(1);
        assert_eq!(axis.scroll_px(), 1271.0);
        axis.scroll_px = 1232.0;
        axis.scroll_by_notches(1);
        assert_eq!(axis.scroll_px(), 1272.0);
        axis.scroll_px = 1233.0;
        axis.scroll_by_notches(1);
        assert_eq!(axis.scroll_px(), 1272.0);
        axis.scroll_by_notches(5);
        assert_eq!(axis.scroll_px(), 1272.0);
    }

    #[test]
    fn scroll_is_always_zero_when_the_range_is_shorter_than_the_view() {
        // 8 px: 範囲 88 × 8 = 704 px < 表示の高さ 800 px。
        let mut axis = PitchAxis::new();
        axis.px_per_semitone = 8.0;
        axis.set_view_height(800.0);
        axis.scroll_by_notches(3);
        assert_eq!(axis.scroll_px(), 0.0);
        axis.scroll_by_notches(-3);
        assert_eq!(axis.scroll_px(), 0.0);
        axis.center_on(Cents(6000.0), 800.0);
        assert_eq!(axis.scroll_px(), 0.0);
        assert_eq!(axis.cents_to_y(Cents(10850.0)), 0.0);
        // 範囲 704 px より表示の高さが 1 px 小さいとき、動けるのは 1 px 分だけ。
        axis.set_view_height(703.0);
        axis.scroll_by_notches(1);
        assert_eq!(axis.scroll_px(), 1.0);
        // 表示の高さが範囲と同じ 704 px になると、動けない。
        axis.set_view_height(704.0);
        assert_eq!(axis.scroll_px(), 0.0);
    }

    #[test]
    fn set_view_height_reapplies_the_bottom_limit() {
        let mut axis = PitchAxis::new();
        axis.set_view_height(200.0);
        axis.scroll_by_notches(100);
        // 88 × 19 − 200 = 1472。
        assert_eq!(axis.scroll_px(), 1472.0);
        // 表示の高さを大きくすると下端が上がり、スクロールの量が戻る。
        axis.set_view_height(400.0);
        assert_eq!(axis.scroll_px(), 1272.0);
        // 小さくすると下端が下がるが、スクロールの量は増えない。
        axis.set_view_height(200.0);
        assert_eq!(axis.scroll_px(), 1272.0);
    }

    #[test]
    fn set_view_height_treats_negative_and_non_finite_as_zero() {
        let mut axis = PitchAxis::new();
        axis.set_view_height(-5.0);
        assert_eq!(axis.view_height(), 0.0);
        axis.set_view_height(f64::NAN);
        assert_eq!(axis.view_height(), 0.0);
        axis.set_view_height(f64::INFINITY);
        assert_eq!(axis.view_height(), 0.0);
        // 表示の高さ 0 のとき、スクロールの上限は範囲の高さ 1672。
        axis.scroll_by_notches(1000);
        assert_eq!(axis.scroll_px(), 1672.0);
    }

    #[test]
    fn zoom_in_one_notch_multiplies_by_1_25_and_keeps_the_pitch_under_the_pointer() {
        let mut axis = axis_19_400();
        axis.scroll_px = 160.0;
        // y = 30 の音高は 9850 セント。
        assert_eq!(axis.y_to_cents(30.0), Cents(9850.0));
        axis.zoom_by_notches_at(30.0, -1);
        assert_eq!(axis.px_per_semitone(), 23.75);
        // 10 半音 × 23.75 − 30 = 207.5。
        assert_close(axis.scroll_px(), 207.5);
        assert_close(axis.cents_to_y(Cents(9850.0)), 30.0);
    }

    #[test]
    fn zoom_out_one_notch_divides_by_1_25_and_keeps_the_pitch_under_the_pointer() {
        let mut axis = axis_19_400();
        axis.scroll_px = 160.0;
        axis.zoom_by_notches_at(30.0, 1);
        assert_close(axis.px_per_semitone(), 15.2);
        // 10 半音 × 15.2 − 30 = 122。
        assert_close(axis.scroll_px(), 122.0);
        assert_close(axis.cents_to_y(Cents(9850.0)), 30.0);
    }

    #[test]
    fn zoom_by_several_notches_compounds() {
        let mut axis = axis_19_400();
        axis.zoom_by_notches_at(0.0, -2);
        assert_close(axis.px_per_semitone(), 29.6875);
        axis.zoom_by_notches_at(0.0, 2);
        assert_close(axis.px_per_semitone(), 19.0);
    }

    #[test]
    fn zoom_stops_at_the_upper_limit_48() {
        let mut axis = axis_19_400();
        axis.zoom_by_notches_at(0.0, -4);
        assert_close(axis.px_per_semitone(), 46.38671875);
        axis.zoom_by_notches_at(0.0, -1);
        assert_eq!(axis.px_per_semitone(), 48.0);
        axis.zoom_by_notches_at(0.0, -1);
        assert_eq!(axis.px_per_semitone(), 48.0);
        axis.zoom_by_notches_at(0.0, -10);
        assert_eq!(axis.px_per_semitone(), 48.0);
        // 47 × 1.25 = 58.75 は 48 で止まる。
        axis.px_per_semitone = 47.0;
        axis.zoom_by_notches_at(0.0, -1);
        assert_eq!(axis.px_per_semitone(), 48.0);
        // 38.3 × 1.25 = 47.875 は止まらない。
        axis.px_per_semitone = 38.3;
        axis.zoom_by_notches_at(0.0, -1);
        assert_close(axis.px_per_semitone(), 47.875);
    }

    #[test]
    fn zoom_stops_at_the_lower_limit_8() {
        let mut axis = axis_19_400();
        axis.zoom_by_notches_at(0.0, 3);
        assert_close(axis.px_per_semitone(), 9.728);
        axis.zoom_by_notches_at(0.0, 1);
        assert_eq!(axis.px_per_semitone(), 8.0);
        axis.zoom_by_notches_at(0.0, 1);
        assert_eq!(axis.px_per_semitone(), 8.0);
        axis.zoom_by_notches_at(0.0, 10);
        assert_eq!(axis.px_per_semitone(), 8.0);
        // 9 ÷ 1.25 = 7.2 は 8 で止まる (9 ではない)。
        axis.px_per_semitone = 9.0;
        axis.zoom_by_notches_at(0.0, 1);
        assert_eq!(axis.px_per_semitone(), 8.0);
        // 10 ÷ 1.25 = 8 ちょうど。
        axis.px_per_semitone = 10.0;
        axis.zoom_by_notches_at(0.0, 1);
        assert_eq!(axis.px_per_semitone(), 8.0);
    }

    #[test]
    fn zoom_out_to_a_short_range_resets_the_scroll_to_zero() {
        let mut axis = PitchAxis::new();
        axis.set_view_height(800.0);
        axis.scroll_by_notches(100);
        // 88 × 19 − 800 = 872。
        assert_eq!(axis.scroll_px(), 872.0);
        axis.zoom_by_notches_at(400.0, 10);
        assert_eq!(axis.px_per_semitone(), 8.0);
        assert_eq!(axis.scroll_px(), 0.0);
    }

    #[test]
    fn zoom_keeps_the_scroll_within_the_limits() {
        // 下端 (1272) で拡大する。 下端の制限は 88 × 23.75 − 400 = 1690。
        // y = 399 の音高を保つと 1671 × 1.25 − 399 = 1689.75 で、制限の内側。
        let mut axis = axis_19_400();
        axis.scroll_by_notches(100);
        assert_eq!(axis.scroll_px(), 1272.0);
        axis.zoom_by_notches_at(399.0, -1);
        assert_close(axis.scroll_px(), 1689.75);
        // y = 450 (表示の下) の音高を保つと 1702.5 になるが、1690 で止まる。
        let mut axis = axis_19_400();
        axis.scroll_by_notches(100);
        axis.zoom_by_notches_at(450.0, -1);
        assert_eq!(axis.scroll_px(), 1690.0);
        // 上端のポインターで拡大しても、上端 (0) より上は見せない。
        let mut axis = axis_19_400();
        axis.zoom_by_notches_at(0.0, -1);
        assert_eq!(axis.scroll_px(), 0.0);
        axis.zoom_by_notches_at(300.0, 1);
        assert_eq!(axis.scroll_px(), 0.0);
    }

    #[test]
    fn center_on_places_the_pitch_at_the_middle_of_the_view() {
        let mut axis = axis_19_400();
        axis.center_on(Cents(6000.0), 400.0);
        // 48.5 半音 × 19 − 200 = 721.5。
        assert_eq!(axis.scroll_px(), 721.5);
        assert_eq!(axis.cents_to_y(Cents(6000.0)), 200.0);
        assert_eq!(axis.y_to_cents(200.0), Cents(6000.0));
    }

    #[test]
    fn center_on_is_limited_at_both_ends() {
        let mut axis = axis_19_400();
        axis.center_on(Cents(10850.0), 400.0);
        assert_eq!(axis.scroll_px(), 0.0);
        axis.center_on(Cents(2050.0), 400.0);
        assert_eq!(axis.scroll_px(), 1272.0);
        // 上端から表示の中央 (200 px) だけ下の音高は、制限にかからない境界。
        axis.center_on(Cents(10850.0 - 100.0 * 200.0 / 19.0), 400.0);
        assert_close(axis.scroll_px(), 0.0);
        axis.center_on(Cents(10850.0 - 100.0 * 201.0 / 19.0), 400.0);
        assert_close(axis.scroll_px(), 1.0);
    }

    // ---- VocalEditorState ----

    #[test]
    fn new_state_shows_the_curve_and_awaits_the_first_vocal() {
        let state = VocalEditorState::new();
        assert!(state.show_curve);
        assert!(state.snap_to_semitone);
        assert_eq!(state.axis, PitchAxis::new());
        assert_eq!(state.fit, PitchFit::AwaitingVocal);
        assert_eq!(VocalEditorState::default(), state);
    }

    #[test]
    fn new_state_shows_the_loudness_band() {
        let state = VocalEditorState::new();
        assert!(state.show_loudness);
    }

    #[test]
    fn request_recenter_keeps_the_loudness_visibility() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.show_loudness = false;
        state.request_recenter();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        assert!(!state.show_loudness);
    }

    // ---- median_cents ----

    #[test]
    fn median_of_an_odd_count_is_the_middle_value_regardless_of_order() {
        assert_eq!(median_cents(Vec::new()), None);
        assert_eq!(median_cents(vec![Cents(5000.0)]), Some(Cents(5000.0)));
        assert_eq!(
            median_cents(vec![Cents(7000.0), Cents(6000.0), Cents(6500.0)]),
            Some(Cents(6500.0))
        );
        assert_eq!(
            median_cents(vec![Cents(6000.0), Cents(6000.0), Cents(9000.0)]),
            Some(Cents(6000.0))
        );
    }

    #[test]
    fn median_of_an_even_count_is_the_mean_of_the_middle_two() {
        assert_eq!(
            median_cents(vec![Cents(6100.0), Cents(6000.0)]),
            Some(Cents(6050.0))
        );
        assert_eq!(
            median_cents(vec![
                Cents(9000.0),
                Cents(6000.0),
                Cents(7000.0),
                Cents(1000.0)
            ]),
            Some(Cents(6500.0))
        );
    }

    // ---- お手本への位置合わせ (f235 の T9) ----

    /// 対象と自分の音符と、お手本の音符を渡して `prepare` する (高さ 400)。 返すのは (自分の, お手本の) 中心音高の取得が
    /// 呼ばれたか。
    fn prepare_both(
        state: &mut VocalEditorState,
        target: Option<TrackId>,
        own: &[f64],
        reference: &[f64],
    ) -> (bool, bool) {
        let own_called = std::cell::Cell::new(false);
        let reference_called = std::cell::Cell::new(false);
        state.prepare(
            target,
            400.0,
            400.0,
            NotesToFit {
                count: own.len(),
                centers: || {
                    own_called.set(true);
                    own.iter().copied().map(Cents).collect()
                },
            },
            NotesToFit {
                count: reference.len(),
                centers: || {
                    reference_called.set(true);
                    reference.iter().copied().map(Cents).collect()
                },
            },
        );
        (own_called.get(), reference_called.get())
    }

    /// 歌ってみたボーカルがない描画を 1 回 (`note_no_vocal` の後に `prepare`)。
    fn frame_without_cover(state: &mut VocalEditorState, reference: &[f64]) {
        state.note_no_vocal(!reference.is_empty());
        prepare_both(state, None, &[], reference);
    }

    #[test]
    fn the_first_reference_notes_without_a_cover_vocal_are_fitted_once() {
        let mut state = VocalEditorState::new();
        frame_without_cover(&mut state, &[]);
        assert_eq!(state.axis.scroll_px(), 0.0, "お手本が出る前");
        // 中央値 6200 (平均ではない): (10850 − 6200) ÷ 100 × 19 − 200 = 683.5
        frame_without_cover(&mut state, &[6000.0, 6200.0, 7000.0]);
        assert_eq!(state.axis.scroll_px(), 683.5, "初めて出た");
        state.axis.scroll_by_notches(1);
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 723.5, "スクロールした位置を保つ");
        frame_without_cover(&mut state, &[]);
        frame_without_cover(&mut state, &[6000.0]);
        assert_eq!(state.axis.scroll_px(), 723.5, "消えてまた出ても動かない");
    }

    #[test]
    fn the_reference_is_fitted_in_the_centering_height() {
        let mut state = VocalEditorState::new();
        state.prepare(
            None,
            400.0,
            200.0,
            NotesToFit {
                count: 0,
                centers: Vec::new,
            },
            NotesToFit {
                count: 1,
                centers: || vec![Cents(6200.0)],
            },
        );
        // (10850 − 6200) ÷ 100 × 19 − 200 ÷ 2 = 783.5
        assert_eq!(state.axis.scroll_px(), 783.5);
    }

    #[test]
    fn a_cover_vocal_without_notes_keeps_the_reference_fit_until_its_first_notes() {
        let mut state = VocalEditorState::new();
        frame_without_cover(&mut state, &[6200.0]);
        state.axis.scroll_by_notches(1);
        prepare_both(&mut state, Some(TrackId(1)), &[], &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 723.5, "C4 に合わせない");
        prepare_both(&mut state, Some(TrackId(1)), &[6000.0], &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 721.5, "自分の歌に合わせる");
    }

    #[test]
    fn the_reference_is_not_used_while_there_is_a_target() {
        // 自分の音符が 0 個でも、お手本には合わせない
        let mut state = VocalEditorState::new();
        assert_eq!(
            prepare_both(&mut state, Some(TrackId(1)), &[], &[6200.0]),
            (false, false)
        );
        assert_eq!(state.axis.scroll_px(), 721.5);
        // 自分の音符があれば、自分の歌に合わせる
        let mut state = VocalEditorState::new();
        assert_eq!(
            prepare_both(&mut state, Some(TrackId(1)), &[7000.0], &[6200.0]),
            (true, false)
        );
        // (10850 − 7000) ÷ 100 × 19 − 200 = 531.5
        assert_eq!(state.axis.scroll_px(), 531.5);
    }

    #[test]
    fn removing_the_cover_vocals_while_no_reference_is_shown_fits_the_next_one_once() {
        let mut state = VocalEditorState::new();
        prepare_both(&mut state, Some(TrackId(1)), &[6000.0], &[]);
        state.axis.scroll_by_notches(1);
        frame_without_cover(&mut state, &[]);
        frame_without_cover(&mut state, &[]);
        assert_eq!(state.axis.scroll_px(), 761.5, "消した時点では動かさない");
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 683.5, "初めて出た");
        state.axis.scroll_by_notches(1);
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 723.5, "1 回だけ");
    }

    #[test]
    fn removing_the_cover_vocals_while_the_reference_is_shown_keeps_the_position() {
        let mut state = VocalEditorState::new();
        prepare_both(&mut state, Some(TrackId(1)), &[6000.0], &[6200.0]);
        state.axis.scroll_by_notches(1);
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 761.5, "消した時点で出ている");
        frame_without_cover(&mut state, &[]);
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 761.5, "後で出直しても動かない");
        // その後の歌ってみたの音符には合わせる
        prepare_both(&mut state, Some(TrackId(2)), &[7000.0], &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 531.5);
    }

    #[test]
    fn a_replacement_fits_the_reference_of_the_new_project_once() {
        // 前のプロジェクトのボーカルの有無と、差し替えの前後の `note_no_vocal` の順によらない
        for order in ["差し替えの後だけ", "差し替えの前にも"] {
            let mut state = VocalEditorState::new();
            prepare_both(&mut state, Some(TrackId(1)), &[6000.0], &[6000.0]);
            if order == "差し替えの前にも" {
                state.note_no_vocal(true);
            }
            state.request_recenter();
            frame_without_cover(&mut state, &[6200.0]);
            assert_eq!(state.axis.scroll_px(), 683.5, "{order}");
            state.axis.scroll_by_notches(1);
            frame_without_cover(&mut state, &[6200.0]);
            assert_eq!(state.axis.scroll_px(), 723.5, "{order}: 1 回だけ");
        }
        // 前のプロジェクトでお手本に合わせていても、次のプロジェクトでまた合わせる
        let mut state = VocalEditorState::new();
        frame_without_cover(&mut state, &[6000.0]);
        state.request_recenter();
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 683.5, "前もお手本");
    }

    #[test]
    fn a_replacement_without_reference_notes_centers_c4_and_fits_them_when_they_appear() {
        let mut state = VocalEditorState::new();
        prepare_both(&mut state, Some(TrackId(1)), &[6200.0], &[]);
        state.request_recenter();
        frame_without_cover(&mut state, &[]);
        assert_eq!(state.axis.scroll_px(), 721.5, "C4");
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 683.5);
    }

    /// 「ミキサー」の間は `prepare` が呼ばれないので、歌ってみたボーカルがあったことは `note_vocal` で知らせる。
    #[test]
    fn a_cover_vocal_seen_only_by_note_vocal_counts_as_removed() {
        let mut state = VocalEditorState::new();
        frame_without_cover(&mut state, &[6200.0]);
        state.axis.scroll_by_notches(1);
        // お手本をオフにしてから、ボーカル編集を描かずに、読み込んで消す
        state.note_vocal();
        frame_without_cover(&mut state, &[]);
        frame_without_cover(&mut state, &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 683.5, "改めて合わせる");
    }

    /// まだボーカル編集を描いていない (起動か差し替えの後の) ボーカルは、消しても数えない。
    #[test]
    fn a_cover_vocal_before_the_first_drawing_does_not_count() {
        let mut state = VocalEditorState::new();
        state.note_vocal();
        state.note_no_vocal(true);
        prepare_both(&mut state, None, &[], &[6200.0]);
        assert_eq!(state.axis.scroll_px(), 683.5, "起動の後");
        state.request_recenter();
        state.note_vocal();
        state.note_no_vocal(true);
        prepare_both(&mut state, None, &[], &[6000.0]);
        assert_eq!(state.axis.scroll_px(), 721.5, "差し替えの後");
    }

    // ---- VocalEditorState::prepare と request_recenter ----

    /// お手本の音符がないときの、`prepare` の引数。
    fn no_reference() -> NotesToFit<fn() -> Vec<Cents>> {
        NotesToFit {
            count: 0,
            centers: Vec::new,
        }
    }

    /// `prepare` を、音符の中心音高の取得が呼ばれたかを返す形で呼ぶ。
    fn prepare(
        state: &mut VocalEditorState,
        target: Option<TrackId>,
        view_height: f64,
        centers: &[f64],
    ) -> bool {
        let called = std::cell::Cell::new(false);
        let own = NotesToFit {
            count: centers.len(),
            centers: || {
                called.set(true);
                centers.iter().copied().map(Cents).collect()
            },
        };
        state.prepare(target, view_height, view_height, own, no_reference());
        called.get()
    }

    #[test]
    fn prepare_sets_the_view_height_and_keeps_the_scroll_without_a_target() {
        let mut state = VocalEditorState::new();
        assert!(!prepare(&mut state, None, 400.0, &[]));
        assert_eq!(state.axis.view_height(), 400.0);
        assert_eq!(state.axis.scroll_px(), 0.0);
        assert!(!prepare(&mut state, None, 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 0.0);
    }

    #[test]
    fn prepare_centers_c4_when_the_target_appears_without_notes() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, None, 400.0, &[]);
        assert!(!prepare(&mut state, Some(TrackId(1)), 400.0, &[]));
        // 48.5 半音 × 19 − 200 = 721.5。
        assert_eq!(state.axis.scroll_px(), 721.5);
        assert_eq!(state.axis.cents_to_y(Cents(6000.0)), 200.0);
    }

    #[test]
    fn prepare_keeps_the_scroll_while_the_target_and_the_note_presence_stay() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.scroll_by_notches(2);
        assert_eq!(state.axis.scroll_px(), 801.5);
        assert!(!prepare(&mut state, Some(TrackId(1)), 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 801.5);
    }

    #[test]
    fn prepare_recenters_on_the_median_when_notes_go_from_zero_to_some() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.scroll_by_notches(2);
        assert!(prepare(
            &mut state,
            Some(TrackId(1)),
            400.0,
            &[6200.0, 6000.0, 6400.0]
        ));
        // 中央値 6200: (10850 − 6200) ÷ 100 × 19 − 200 = 683.5。
        assert_eq!(state.axis.scroll_px(), 683.5);
        // 音符が 1 個以上のまま変わっても、置き直さない (スクロールの後)。
        state.axis.scroll_by_notches(1);
        assert!(!prepare(
            &mut state,
            Some(TrackId(1)),
            400.0,
            &[5000.0, 5100.0]
        ));
        assert_eq!(state.axis.scroll_px(), 723.5);
    }

    #[test]
    fn prepare_uses_the_mean_of_the_middle_two_for_an_even_note_count() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[6100.0, 6000.0]);
        // 中央値 6050: (10850 − 6050) ÷ 100 × 19 − 200 = 712。
        assert_eq!(state.axis.scroll_px(), 712.0);
    }

    #[test]
    fn prepare_keeps_the_scroll_after_the_notes_disappear_and_return() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[6000.0]);
        assert_eq!(state.axis.scroll_px(), 721.5);
        // 合わせた後に音符が 0 個になって戻っても、置き直さない。
        state.axis.scroll_by_notches(1);
        assert!(!prepare(&mut state, Some(TrackId(1)), 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 761.5);
        assert!(!prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]));
        assert_eq!(state.axis.scroll_px(), 761.5);
    }

    #[test]
    fn prepare_keeps_the_scroll_when_the_target_changes() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]);
        state.axis.scroll_by_notches(3);
        assert_eq!(state.axis.scroll_px(), 803.5);
        // 別の対象の 0 個、別の対象の 1 個、対象なし、元の対象。
        let cases: [(Option<TrackId>, &[f64]); 4] = [
            (Some(TrackId(2)), &[]),
            (Some(TrackId(2)), &[6000.0]),
            (None, &[]),
            (Some(TrackId(1)), &[6200.0]),
        ];
        for (target, centers) in cases {
            assert!(!prepare(&mut state, target, 400.0, centers), "{target:?}");
            assert_eq!(state.axis.scroll_px(), 803.5, "{target:?} {centers:?}");
        }
    }

    #[test]
    fn prepare_centers_c4_first_and_then_the_first_notes_once() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        assert_eq!(state.axis.scroll_px(), 721.5);
        state.axis.scroll_by_notches(2);
        assert_eq!(state.axis.scroll_px(), 801.5);
        // まだ合わせていない間の、音符のない別の対象への切り替えは、C4 にも合わせない。
        assert!(!prepare(&mut state, Some(TrackId(2)), 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 801.5);
        // その対象に音符が出たら合わせる。
        assert!(prepare(&mut state, Some(TrackId(2)), 400.0, &[6200.0]));
        assert_eq!(state.axis.scroll_px(), 683.5);
        // 2 回目は合わせない。
        state.axis.scroll_by_notches(2);
        assert!(!prepare(&mut state, Some(TrackId(2)), 400.0, &[]));
        assert!(!prepare(&mut state, Some(TrackId(2)), 400.0, &[6000.0]));
        assert_eq!(state.axis.scroll_px(), 763.5);
    }

    #[test]
    fn prepare_at_startup_waits_for_the_first_vocal() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, None, 400.0, &[]);
        assert_eq!(state.axis.scroll_px(), 0.0, "起動: 対象なし");
        // ボーカルのない間のホイールの後でも、表示されたときに合わせる。
        state.axis.scroll_by_notches(2);
        assert!(!prepare(&mut state, Some(TrackId(1)), 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 721.5, "対象の 0 個は C4");
        assert!(prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]));
        assert_eq!(state.axis.scroll_px(), 683.5, "1 個になったら合わせる");
        // 最初に表示されたときに音符があれば、C4 を経ずに合わせる。
        let mut state = VocalEditorState::new();
        assert!(prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]));
        assert_eq!(state.axis.scroll_px(), 683.5);
    }

    #[test]
    fn keep_position_before_the_first_fit_stops_the_next_notes() {
        // まだ合わせていない (C4 に合わせただけ) 間に呼ぶと、次の音符で合わせない。
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.scroll_by_notches(3);
        assert_eq!(state.axis.scroll_px(), 841.5);
        state.keep_position();
        assert!(!prepare(&mut state, Some(TrackId(2)), 400.0, &[6000.0]));
        assert_eq!(state.axis.scroll_px(), 841.5);
    }

    #[test]
    fn keep_position_does_nothing_until_a_vocal_is_shown() {
        // 起動の後と、差し替えの後は、呼んでも次の対象で合わせる (差し替えが先に決まる)。
        let mut state = VocalEditorState::new();
        state.keep_position();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        assert_eq!(state.axis.scroll_px(), 721.5, "起動の後");

        state.axis.scroll_by_notches(3);
        state.request_recenter();
        state.keep_position();
        assert!(prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]));
        assert_eq!(state.axis.scroll_px(), 683.5, "差し替えの後");
    }

    #[test]
    fn without_keep_position_the_first_notes_of_another_target_recenter() {
        // 上の対照: `keep_position` を呼ばないと、同じ切り替えで合わせる。
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.scroll_by_notches(3);
        assert!(prepare(&mut state, Some(TrackId(2)), 400.0, &[6000.0]));
        assert_eq!(state.axis.scroll_px(), 721.5);
    }

    #[test]
    fn request_recenter_recenters_once_even_with_the_same_target_and_notes() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]);
        state.axis.scroll_by_notches(3);
        state.request_recenter();
        assert!(prepare(&mut state, Some(TrackId(1)), 400.0, &[6000.0]));
        assert_eq!(state.axis.scroll_px(), 721.5);
        // 1 回だけ。
        state.axis.scroll_by_notches(3);
        assert!(!prepare(&mut state, Some(TrackId(1)), 400.0, &[6000.0]));
        assert_eq!(state.axis.scroll_px(), 841.5);
    }

    #[test]
    fn request_recenter_centers_c4_once_without_a_target() {
        // まだ合わせていない状態からも、差し替えの後は 1 回だけ C4 に合わせる。
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.scroll_by_notches(3);
        state.request_recenter();
        assert!(!prepare(&mut state, None, 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 721.5, "対象なしで C4");
        state.axis.scroll_by_notches(2);
        assert!(!prepare(&mut state, None, 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 801.5, "1 回だけ");
        // その後に対象が現れると合わせ直す。
        assert!(!prepare(&mut state, Some(TrackId(1)), 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 721.5, "対象の 0 個は C4");
        assert!(prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]));
        assert_eq!(state.axis.scroll_px(), 683.5, "1 個になったら合わせる");
    }

    #[test]
    fn note_no_vocal_makes_the_next_notes_recenter() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]);
        state.axis.scroll_by_notches(3);
        state.note_no_vocal(false);
        // その時点では動かさない。 対象なしでも、新しい対象の 0 個でも C4 に合わせない。
        assert!(!prepare(&mut state, None, 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 803.5);
        assert!(!prepare(&mut state, Some(TrackId(2)), 400.0, &[]));
        assert_eq!(state.axis.scroll_px(), 803.5);
        assert!(prepare(&mut state, Some(TrackId(2)), 400.0, &[6000.0]));
        assert_eq!(state.axis.scroll_px(), 721.5);
    }

    #[test]
    fn note_no_vocal_before_a_vocal_is_shown_keeps_c4_pending() {
        // 起動の後。
        let mut state = VocalEditorState::new();
        state.note_no_vocal(false);
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        assert_eq!(state.axis.scroll_px(), 721.5, "起動の後");
        // 差し替えの後。
        state.axis.scroll_by_notches(3);
        state.request_recenter();
        state.note_no_vocal(false);
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        assert_eq!(state.axis.scroll_px(), 721.5, "差し替えの後");
    }

    #[test]
    fn note_no_vocal_after_keep_position_makes_the_next_notes_recenter() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.scroll_by_notches(3);
        state.keep_position();
        state.note_no_vocal(false);
        assert!(prepare(&mut state, Some(TrackId(1)), 400.0, &[6000.0]));
        assert_eq!(state.axis.scroll_px(), 721.5);
    }

    #[test]
    fn the_zoom_is_kept_whether_the_position_is_fitted_or_not() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.zoom_by_notches_at(0.0, -1);
        assert_eq!(state.axis.px_per_semitone(), 23.75);
        // 合わせる (最初の音符)、合わせない (切り替え)、合わせる (差し替え)。
        prepare(&mut state, Some(TrackId(1)), 400.0, &[6200.0]);
        assert_eq!(state.axis.px_per_semitone(), 23.75, "合わせる");
        prepare(&mut state, Some(TrackId(2)), 400.0, &[6000.0]);
        assert_eq!(state.axis.px_per_semitone(), 23.75, "合わせない");
        state.request_recenter();
        prepare(&mut state, Some(TrackId(2)), 400.0, &[6000.0]);
        assert_eq!(state.axis.px_per_semitone(), 23.75, "差し替えの後");
    }

    #[test]
    fn request_recenter_keeps_the_zoom_and_the_curve_visibility() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.zoom_by_notches_at(0.0, -1);
        state.show_curve = false;
        state.request_recenter();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        assert_eq!(state.axis.px_per_semitone(), 23.75);
        assert!(!state.show_curve);
    }

    #[test]
    fn prepare_reapplies_the_limit_for_a_new_view_height() {
        let mut state = VocalEditorState::new();
        prepare(&mut state, Some(TrackId(1)), 400.0, &[]);
        state.axis.scroll_by_notches(100);
        assert_eq!(state.axis.scroll_px(), 1272.0);
        // 88 × 19 − 800 = 872。
        prepare(&mut state, Some(TrackId(1)), 800.0, &[]);
        assert_eq!(state.axis.view_height(), 800.0);
        assert_eq!(state.axis.scroll_px(), 872.0);
    }

    // ---- #347: 合わせるときの高さ ----

    /// `prepare` を、表示の高さと合わせる高さを別にして呼ぶ。
    fn prepare_with_centering_height(
        state: &mut VocalEditorState,
        view_height: f64,
        centering_height: f64,
        centers: &[f64],
    ) {
        state.prepare(
            Some(TrackId(1)),
            view_height,
            centering_height,
            NotesToFit {
                count: centers.len(),
                centers: || centers.iter().copied().map(Cents).collect(),
            },
            no_reference(),
        );
    }

    #[test]
    fn prepare_centers_in_the_centering_height() {
        let mut state = VocalEditorState::new();
        prepare_with_centering_height(&mut state, 380.0, 400.0, &[6000.0]);
        // 48.5 半音 × 19 − 400 ÷ 2 = 721.5 (表示の高さ 380 ではない)
        assert_eq!(state.axis.scroll_px(), 721.5);
        assert_eq!(state.axis.view_height(), 380.0);
        prepare_with_centering_height(&mut state, 400.0, 400.0, &[6000.0]);
        assert_eq!(state.axis.scroll_px(), 721.5);
    }

    #[test]
    fn prepare_limits_with_the_centering_height_first() {
        // 音符 2050 セントは範囲の下端。 合わせる高さ 400 の上限 1672 − 400 = 1272 で止まり、表示の高さが
        // 400 になっても動かない
        let mut state = VocalEditorState::new();
        prepare_with_centering_height(&mut state, 380.0, 400.0, &[2050.0]);
        assert_eq!(state.axis.scroll_px(), 1272.0);
        prepare_with_centering_height(&mut state, 400.0, 400.0, &[2050.0]);
        assert_eq!(state.axis.scroll_px(), 1272.0);
        // 対照: 表示の高さのほうが大きいときは、続く表示の高さの制限 (1672 − 420) がかかる
        let mut state = VocalEditorState::new();
        prepare_with_centering_height(&mut state, 420.0, 400.0, &[2050.0]);
        assert_eq!(state.axis.scroll_px(), 1252.0);
    }

    #[test]
    fn prepare_ignores_the_centering_height_without_a_trigger() {
        let mut state = VocalEditorState::new();
        prepare_with_centering_height(&mut state, 380.0, 400.0, &[6000.0]);
        let scroll = state.axis.scroll_px();
        prepare_with_centering_height(&mut state, 380.0, 300.0, &[6000.0]);
        assert_eq!(state.axis.scroll_px(), scroll);
    }

    #[test]
    fn center_on_treats_an_invalid_height_as_zero() {
        for height in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let mut axis = PitchAxis::new();
            axis.center_on(Cents(6000.0), height);
            // 48.5 半音 × 19 = 921.5
            assert_eq!(axis.scroll_px(), 921.5, "合わせる高さ {height}");
        }
    }

    #[test]
    fn center_on_limits_with_a_range_as_short_as_the_centering_height() {
        // 8 px: 範囲 704 px。 音域の下端を合わせると、上限 704 − 合わせる高さで止まる
        for (centering_height, expected) in [(703.0, 1.0), (704.0, 0.0), (705.0, 0.0)] {
            let mut axis = PitchAxis::new();
            axis.px_per_semitone = 8.0;
            axis.set_view_height(380.0);
            axis.center_on(Cents(2050.0), centering_height);
            assert_eq!(
                axis.scroll_px(),
                expected,
                "合わせる高さ {centering_height}"
            );
        }
    }

    // ---- thin_curve ----

    #[test]
    fn thin_curve_keeps_input_with_at_most_one_point_per_pixel() {
        let points = [(0.0, 5.0), (1.5, 9.0), (2.2, 1.0), (3.9, 4.0), (4.0, 7.0)];
        assert_eq!(thin_curve(&points), points.to_vec());
        assert_eq!(thin_curve(&[]), Vec::<(f64, f64)>::new());
        assert_eq!(thin_curve(&[(3.3, 2.0)]), vec![(3.3, 2.0)]);
    }

    #[test]
    fn thin_curve_keeps_first_min_max_last_of_each_pixel_column_in_time_order() {
        let points = [
            // 列 0: 最初 5、最小 1、最大 9、最後 4 (間の 3 と 7 は落ちる)。
            (0.0, 5.0),
            (0.1, 9.0),
            (0.2, 1.0),
            (0.3, 3.0),
            (0.4, 7.0),
            (0.5, 4.0),
            // 列 1: すべて同じ y。 最初と最後だけ。
            (1.0, 2.0),
            (1.5, 2.0),
            (1.9, 2.0),
            // 列 2: 1 点。
            (2.3, 8.0),
            // 列 3: 最初が最小、最後が最大。 3 点とも残る。
            (3.0, 1.0),
            (3.4, 5.0),
            (3.8, 9.0),
        ];
        assert_eq!(
            thin_curve(&points),
            vec![
                (0.0, 5.0),
                (0.1, 9.0),
                (0.2, 1.0),
                (0.5, 4.0),
                (1.0, 2.0),
                (1.9, 2.0),
                (2.3, 8.0),
                (3.0, 1.0),
                (3.8, 9.0),
            ]
        );
    }

    #[test]
    fn thin_curve_keeps_the_extremes_of_a_dense_curve() {
        // 1 列に 20 点 (x = i / 20)、y は 0〜9 を 2 回繰り返す鋸歯。 10 列。
        let points: Vec<(f64, f64)> = (0..200)
            .map(|i| (f64::from(i) / 20.0, f64::from(i % 10)))
            .collect();
        let thinned = thin_curve(&points);
        // 各列で、最初 (y 0、最小も同じ点)、最初の最大 (y 9)、最後 (y 9) の 3 点が残る。
        assert_eq!(thinned.len(), 30);
        for column in 0..10 {
            let in_column: Vec<(f64, f64)> = thinned
                .iter()
                .copied()
                .filter(|point| point.0.floor() as i64 == column)
                .collect();
            let base = f64::from(column as i32);
            assert_eq!(
                in_column,
                vec![
                    (base, 0.0),
                    (base + 9.0 / 20.0, 9.0),
                    (base + 19.0 / 20.0, 9.0)
                ]
            );
        }
    }

    #[test]
    fn thin_curve_treats_negative_x_columns_by_floor() {
        // floor(-0.2) = -1、floor(0.2) = 0: 別の列。
        let points = [(-0.8, 3.0), (-0.2, 4.0), (0.2, 5.0), (0.7, 6.0)];
        assert_eq!(thin_curve(&points), points.to_vec());
        // 列 -1 の 3 点: 最初 3 (最小)、最大 9、最後 4。 すべて残る。
        let points = [(-0.9, 3.0), (-0.5, 9.0), (-0.1, 4.0)];
        assert_eq!(thin_curve(&points), points.to_vec());
        // 4 点では、最初でも最小でも最大でも最後でもない 5 が落ちる。
        let points = [(-0.9, 3.0), (-0.7, 5.0), (-0.5, 9.0), (-0.1, 4.0)];
        assert_eq!(
            thin_curve(&points),
            vec![(-0.9, 3.0), (-0.5, 9.0), (-0.1, 4.0)]
        );
    }

    // ---- vox-core の再公開と test-hooks ----

    #[test]
    fn analysis_types_and_the_test_hook_are_reachable_from_vox_app() {
        let tmp = TempDir::new("vocal-editor-hooks");
        let mut session = Session::new(SessionConfig {
            cache_dir: tmp.path().join("cache"),
            output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
            settings_dir: tmp.path().join("settings"),
            models_dir: tmp.path().join("models"),
            model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
            auto_analyze: false,
            ..SessionConfig::default()
        });
        let frames = AnalysisFrames::new(
            8000,
            40,
            1,
            vec![Some(Cents(6000.0))],
            vec![Some(Cents(0.0))],
            vec![1.0],
            vec![-20.0],
            vec![FrameClass::Voiced],
        )
        .expect("列の長さがそろっている");
        let hash = session.insert_analysis_frames(frames);
        let base = document(&[TrackRole::CoverVocal]);
        let analysis = VocalAnalysis {
            frames: hash,
            phrases: Vec::new(),
            next_note_id: NoteId(1),
        };
        let with_analysis = base
            .with_track_analysis(TrackId(1), Some(analysis))
            .expect("トラックがある");
        session.push_version_for_test(with_analysis);
        let stored = session.document().tracks()[0].analysis.as_ref();
        assert_eq!(stored.map(|analysis| analysis.frames), Some(hash));
        let held = session.analysis_frames(&hash);
        assert_eq!(
            held.map(|frames| frames.class().to_vec()),
            Some(vec![FrameClass::Voiced])
        );
    }
}
