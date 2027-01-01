//! 右ペインの「ガイド」。 4 段階 (① 基本補正、② もっと補正、③ MIX、④ 書き出し) の見出しと、開いている段階の手順。
//!
//! 常に 1 つの段階だけを開く。 見出しは別ウィンドウの題と同じ大きさで、開いていれば `⏷`、閉じていれば `⏵` の印を
//! 付ける。 手順の題の下の中身は、どれも題の左端から始める。
//! 使える手順は ① の手順 1 「カラオケ音源を読み込む」、手順 2 「歌ってみたボーカルを読み込む」、
//! 手順 3 「ボーカルを自動補正」、手順 4 「気になるところを手で直す」と、② の手順 1 「オリジナル音源を読み込む」
//! (`guide_original_step`)、④ の手順 1 「MIX 音源を書き出す」だけである。 ① の手順 1 は題の下に読み込みのボタンと、
//! テンポとキーの判定の進み具合か結果 (未判定なら `テンポとキーを判定する`。 カラオケ音源がなければ何も出さない) を、手順 2 は題の下に読み込みのボタンと、
//! `音符数` か解析の進み具合 (未解析で解析も動いていなければ `音符に分ける`) と、歌い出しの自動補正の行 (進み具合か直し方か名前、候補、
//! `歌い出しを合わせる`・`もう一度試す`。 出すものがなければ行ごと出さない) を、手順 3 は題の下に補正の強さ・タイミングの強さ・`補正する`・`補正を取り消す` と、結果の短い文・直し方の文・知らせを、手順 4 は
//! 題の下に操作の説明と「半音に合わせる」と「拍に合わせる」と合わせる単位の行と「揺れ」のスライダーを出す。
//! ④ の手順 1 は題の下に `MIX 音源を書き出す…` を、書き出しの途中は進み具合を、終わったら結果と `フォルダを開く` を
//! 出し、番号はいつも番号のままにする。
//! ① の手順 1〜3 は、済みのとき番号の代わりに済みの印を同じ位置に出す (手順 1 は、判定が動いている間は番号。 手順 2 は、歌い出しの探索が動いている間は番号)。 ほかの手順は無効の表示 (番号と題だけ) にし、
//! 説明文・ボタン・スライダー・選択・結果の表示は置かない。 開いている段階は UI 状態で、保存しない。

use eframe::egui::{
    self, Align, Align2, FontId, Id, Layout, Pos2, Rect, RichText, Role, Sense, Stroke, UiBuilder,
    WidgetInfo, vec2,
};

use vox_core::{
    AlignmentOutcome, Document, FrameOffset, KaraokeAnalysisRun, MusicalKey, NoteScaleKind,
    Session, SnapUnit, TrackId, TrackRole, VocalAnalysis, VocalPosition, VocalPositionKind,
};

use crate::auto_correction::{
    CorrectionRequest, CorrectionResult, CorrectionStrength, TimingStrength,
};
use crate::auto_correction_section::TIMING_STRENGTH_HINT;
use crate::availability::{Availability, NOT_YET};
use crate::guide_key_difference::KeyDifferencePress;
use crate::guide_original_step::{OriginalStep, show_original_step};
use crate::messages::shift_text;
use crate::note_section::{SNAP_TO_BEAT_HINT, ScaleView, show_snap_unit_row};
use crate::panels::HANDLE_WIDTH;
use crate::scale_slider::{ScaleSliderLayout, show_scale_slider};
use crate::theme;
use crate::toolbar::{NO_KEY, format_bpm_value};
use crate::vocal_editor::vocal_editor_target;

/// 段階の見出しの行の高さ (px)。
const HEADING_HEIGHT: f32 = 32.0;
/// 手順の行の高さ (px)。
pub(crate) const STEP_HEIGHT: f32 = 28.0;
/// 手順の題の下の、読み込みのボタンを置く行の高さ (px)。 ボタンの高さと同じ。
const BUTTON_ROW_HEIGHT: f32 = 32.0;
/// 手順の番号を囲む丸の半径 (px)。 線の太さは 1 px。
const NUMBER_CIRCLE_RADIUS: f32 = 9.0;
/// 手順の番号の文字の大きさ。
const NUMBER_FONT_SIZE: f32 = 12.0;
/// 行の左右の余白 (px)。 右ペインの境界をつかむ場所 (左端の `HANDLE_WIDTH`) の右に取る。
const SIDE_PADDING: f32 = 8.0;
/// 手順の丸と題の間 (px)。
const CIRCLE_TITLE_GAP: f32 = 8.0;
/// ① の手順 1〜4、② の手順 1、④ の手順 1 の中身の、項目の間 (px)。 「詳細」の「音符」の欄と同じ。
pub(crate) const MANUAL_ITEM_GAP: f32 = 6.0;
/// ① の手順 1〜4、② の手順 1、④ の手順 1 の中身の、下の余白 (px)。
const MANUAL_BOTTOM_PADDING: f32 = 8.0;
/// ① の手順 3 の、補正の強さの欄の名前。
const CORRECTION_STRENGTH_LABEL: &str = "補正の強さ";
/// ① の手順 3 の、タイミングの強さの欄の名前。
const TIMING_STRENGTH_LABEL: &str = "タイミングの強さ";
/// ① の手順 3 の、補正の強さの欄の名前と 4 つの項目のホバー。
const CORRECTION_STRENGTH_HINT: &str = "正しい音階にどれだけ近づけるかを指定します";
/// ① の手順 4 の説明の文と、そのホバー。
const MANUAL_DESCRIPTION: &str = "音符はドラッグか矢印キーで動かせます";
const MANUAL_DESCRIPTION_HINT: &str = "上下にドラッグすると音の高さ、左右にドラッグすると開始位置、右端を左右にドラッグすると長さが変わります。 右クリックで分割・結合・無音にできます";
/// ① の手順 1 の `読み込む…` のホバー。
const KARAOKE_LOAD_HINT: &str = "カラオケ音源がなくても、次の手順へ進めます。 あると、テンポとキーを判定し、歌い出しを自動で合わせます";
/// ① の手順 1 の、テンポに有効な値がないときの文。
const TEMPO_UNDETECTABLE: &str =
    "テンポを判定できませんでした。ツールバーの BPM を押して入力してください";
/// ① の手順 1 の、キーに有効な値がないときの文。
const KEY_UNDETECTABLE: &str =
    "キーを判定できませんでした。ツールバーのキーの一覧から選んでください";
/// ① の手順 2 の歌い出しの行の、候補の左に置く名前。
const ALIGNMENT_NAME: &str = "歌い出し";
/// ① の手順 2 の歌い出しの行の文。
const ALIGNMENT_NOT_FOUND: &str =
    "自動で合わせられませんでした。ボーカルを大まかな位置へ動かしてから、もう一度試してください";
const ALIGNMENT_IN_PLACE: &str = "位置は合っています";
const ALIGNMENT_UNREADABLE: &str = "カラオケ音源を読み込めないため、歌い出しを合わせられません";
/// 位置を手で決めているときの、`歌い出しを合わせる` のホバー。
const ALIGNMENT_KEPT_BY_HAND: &str = "ボーカルの位置を手で決めているため、自動では動かしていません";
/// 開始位置補正の限度を超える候補の理由。
const BEYOND_OFFSET_LIMIT: &str = "動かせる範囲を超えるため、選べません";

/// ガイドの段階。 起動時は ① を開く。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuideStage {
    #[default]
    Basic,
    More,
    Mix,
    Export,
}

impl GuideStage {
    /// 上から並べる順。
    pub const ALL: [GuideStage; 4] = [Self::Basic, Self::More, Self::Mix, Self::Export];

    /// 見出しの文字 (開閉の印を除く)。
    pub fn heading(self) -> &'static str {
        match self {
            Self::Basic => "① 基本補正",
            Self::More => "② もっと補正",
            Self::Mix => "③ MIX",
            Self::Export => "④ 書き出し",
        }
    }
}

/// ガイドの手順の種類。 描き方はこれで決める (番号では決めない)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideStepKind {
    /// カラオケ音源の読み込み。
    LoadKaraoke,
    /// 歌ってみたボーカルの読み込み。
    LoadCoverVocal,
    /// ボーカルの自動補正。
    Correct,
    /// 気になるところを手で直す。
    EditByHand,
    /// MIX 音源の書き出し。
    Export,
    /// オリジナル音源の読み込みと分離。
    LoadOriginal,
    /// まだ使えない手順 (番号と題だけを無効の表示にする)。
    Unavailable,
}

/// ガイドの手順 1 つ。 `number` は段階の中の番号 (1 から)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuideStep {
    pub number: u8,
    pub title: &'static str,
    pub kind: GuideStepKind,
}

const BASIC_STEPS: [GuideStep; 4] = [
    GuideStep {
        number: 1,
        title: "カラオケ音源を読み込む",
        kind: GuideStepKind::LoadKaraoke,
    },
    GuideStep {
        number: 2,
        title: "歌ってみたボーカルを読み込む",
        kind: GuideStepKind::LoadCoverVocal,
    },
    GuideStep {
        number: 3,
        title: "ボーカルを自動補正",
        kind: GuideStepKind::Correct,
    },
    GuideStep {
        number: 4,
        title: "気になるところを手で直す",
        kind: GuideStepKind::EditByHand,
    },
];

const MORE_STEPS: [GuideStep; 2] = [
    GuideStep {
        number: 1,
        title: "オリジナル音源を読み込む",
        kind: GuideStepKind::LoadOriginal,
    },
    GuideStep {
        number: 2,
        title: "オリジナル基準で補正",
        kind: GuideStepKind::Unavailable,
    },
];

const MIX_STEPS: [GuideStep; 4] = [
    GuideStep {
        number: 1,
        title: "声の大きさをそろえる",
        kind: GuideStepKind::Unavailable,
    },
    GuideStep {
        number: 2,
        title: "気になるところの音量を手で直す",
        kind: GuideStepKind::Unavailable,
    },
    GuideStep {
        number: 3,
        title: "エフェクトをかける",
        kind: GuideStepKind::Unavailable,
    },
    GuideStep {
        number: 4,
        title: "バランスと音圧を整える",
        kind: GuideStepKind::Unavailable,
    },
];

const EXPORT_STEPS: [GuideStep; 1] = [GuideStep {
    number: 1,
    title: "MIX 音源を書き出す",
    kind: GuideStepKind::Export,
}];

/// `stage` の手順 (上から順)。
pub fn steps(stage: GuideStage) -> &'static [GuideStep] {
    match stage {
        GuideStage::Basic => &BASIC_STEPS,
        GuideStage::More => &MORE_STEPS,
        GuideStage::Mix => &MIX_STEPS,
        GuideStage::Export => &EXPORT_STEPS,
    }
}

/// ① の手順 2 「歌ってみたボーカルを読み込む」の状態。 表示対象 (`vocal_editor_target` が求めるトラック) から決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverVocalStep {
    /// 歌ってみたボーカルのトラックがない。
    NoVocal,
    /// 表示対象の解析のジョブが動いている (解析結果を持っていても、こちらを使う)。 `percent` はそのジョブの進捗
    /// (0〜100。 ステータス表示の行と同じ `entry.percent`)。 ただし、同じフレームでも 1 段ずれることがある。 ステータス表示の行は
    /// `jobs()` のスナップショットを読み、①-2 は描くときに読み直す (`cover_vocal_step`) ため。
    Analyzing { percent: u8 },
    /// 表示対象が解析結果を持つ。 `notes` は表示対象の音符の数。
    Analyzed { notes: usize },
    /// 表示対象が解析結果を持たず、ジョブも動いていない。
    NotAnalyzed,
}

/// 手順 2 の状態を、最後に commit した版のドキュメントとジョブの一覧から決める。 上の行から順に判定し、最初に
/// 当てはまるものを返す。
pub fn cover_vocal_step(session: &Session, selected: Option<TrackId>) -> CoverVocalStep {
    let document = session.committed_document();
    let Some(target) = vocal_editor_target(selected, document) else {
        return CoverVocalStep::NoVocal;
    };
    if let Some(percent) = session.analysis_percent(target) {
        return CoverVocalStep::Analyzing { percent };
    }
    let analysis = document
        .tracks()
        .iter()
        .find(|track| track.id == target)
        .and_then(|track| track.analysis.as_ref());
    match analysis {
        Some(analysis) => CoverVocalStep::Analyzed {
            notes: note_count(analysis),
        },
        None => CoverVocalStep::NotAnalyzed,
    }
}

/// `音符数` に出す数。 外した音符も数える。
pub(crate) fn note_count(analysis: &VocalAnalysis) -> usize {
    analysis
        .phrases
        .iter()
        .map(|phrase| phrase.notes().len())
        .sum()
}

/// ① の手順 1 「カラオケ音源を読み込む」の読み込みが済んでいるか。 役割がカラオケ音源のトラックが 1 つ以上あれば真。
/// ドキュメントのトラックだけを見る (参照切れ・非表示・ミュートは見ない。 読み込みの途中で、まだトラックがないときは偽)。
/// 済みの印は、これが真で、かつ判定が動いていないときに出す (`KaraokeStep::Analyzing` の間は番号)。
pub fn karaoke_step_done(document: &Document) -> bool {
    document
        .tracks()
        .iter()
        .any(|track| track.role == TrackRole::Karaoke)
}

/// ① の手順 3 「ボーカルを自動補正」が済みか。 補正の記録があり、かつ、解析結果を持つ歌ってみたボーカルのどれかに、音の高さか
/// タイミングの補正の値 (`center.auto` か `timing.quantize`) を持つ音符が 1 つ以上あれば真。 手で直した音符も数え、表示対象には
/// 依らない。 補正を取り消すと偽に戻る。
pub fn correction_step_done(document: &Document) -> bool {
    document.auto_pitch().is_some()
        && document
            .tracks()
            .iter()
            .filter(|track| track.role == TrackRole::CoverVocal)
            .filter_map(|track| track.analysis.as_ref())
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes())
            .any(|note| note.center.auto.is_some() || note.timing.quantize.is_some())
}

/// ① の手順 1 の状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KaraokeStep {
    /// カラオケ音源のトラックがない。
    NoKaraoke,
    /// 使うカラオケの判定が動いている。 `percent` はそのジョブの進捗 (0〜100)。
    Analyzing { percent: u8 },
    /// 使うカラオケが未判定。 `テンポとキーを判定する` だけを出す。
    NotAnalyzed,
    /// 判定の結果。 文を上から並べる (テンポとキーの両方に有効な値があれば 1 行、なければ 2 行)。
    Result { lines: Vec<String> },
}

/// 手順 1 の状態を、最後に commit した版のドキュメントと判定のジョブから、上の行から順に決める (design doc
/// `2026-12-22-phase3-tempo-key-offset-design.md` の `### 文言` の ①-1 の表)。
///
/// 使うカラオケが未判定とは、判定に使ったカラオケが使うカラオケでないことをいう。 ただし、この起動で両方とも判定できず、
/// 判定値がどちらもないときは、結果の行にする (ドキュメントに残る印がないため)。
pub fn karaoke_step(session: &Session) -> KaraokeStep {
    let document = session.committed_document();
    if !karaoke_step_done(document) {
        return KaraokeStep::NoKaraoke;
    }
    if let Some(percent) = session.karaoke_analysis_percent() {
        return KaraokeStep::Analyzing { percent };
    }
    let analyzed = document.used_karaoke().map(|track| track.id) == document.analyzed_karaoke();
    let nothing_detected = session.karaoke_analysis_run() == Some(KaraokeAnalysisRun::Undetectable)
        && document.tempo().layers.detected.is_none()
        && document.song_key().detected.is_none();
    if !analyzed && !nothing_detected {
        return KaraokeStep::NotAnalyzed;
    }
    KaraokeStep::Result {
        lines: result_lines(document),
    }
}

/// 判定の結果の文。 テンポとキーの両方に有効な値があれば 1 行、なければテンポの行とキーの行。 有効な値がない方の行は、
/// 直し方の文にする。
fn result_lines(document: &Document) -> Vec<String> {
    match (tempo_value(document), key_value(document)) {
        (Some(tempo), Some(key)) => vec![format!("{tempo}、{key}")],
        (tempo, key) => vec![
            tempo.unwrap_or_else(|| TEMPO_UNDETECTABLE.to_string()),
            key.unwrap_or_else(|| KEY_UNDETECTABLE.to_string()),
        ],
    }
}

/// 有効なテンポの表示 `テンポ 114 BPM`。 区切りの BPM の表示が 1 通りでなければ、最小と最大を `〜` でつなぐ。
/// 有効な値がなければ `None`。
fn tempo_value(document: &Document) -> Option<String> {
    let layers = &document.tempo().layers;
    let bpms = layers
        .effective()?
        .as_slice()
        .iter()
        .map(|section| section.bpm);
    let lowest = format_bpm_value(bpms.clone().fold(f64::INFINITY, f64::min));
    let highest = format_bpm_value(bpms.fold(f64::NEG_INFINITY, f64::max));
    let range = if lowest == highest {
        lowest
    } else {
        format!("{lowest}〜{highest}")
    };
    Some(format!("テンポ {range} BPM"))
}

/// 有効なキーの表示 `キー E major`。 手で選んだ「キーなし」は有効な値として `キー キーなし`。 判定値も手の値も
/// なければ `None`。
fn key_value(document: &Document) -> Option<String> {
    let key = document.song_key();
    if key.detected.is_none() && key.manual.is_none() {
        return None;
    }
    let name = key.effective().map_or(NO_KEY, MusicalKey::name);
    Some(format!("キー {name}"))
}

/// ①-2 の歌い出しの行のボタンの操作。 どちらも、表示対象のボーカルの歌い出しの探索を始める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignmentAction {
    /// `歌い出しを合わせる`。
    Align,
    /// `もう一度試す`。
    Retry,
}

impl AlignmentAction {
    fn label(self) -> &'static str {
        match self {
            Self::Align => "歌い出しを合わせる",
            Self::Retry => "もう一度試す",
        }
    }
}

/// 歌い出しの行の、候補の前か上に出すもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlignmentHead {
    /// 候補とボタンの上の行に出す文。
    Status(String),
    /// 候補と同じ行の左端に置く `歌い出し`。
    Name,
}

/// ①-2 の歌い出しの行。 並べる順は、`head`、候補、ボタン。
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentRow {
    /// `None` なら、ボタンだけの行。
    pub head: Option<AlignmentHead>,
    /// 候補のボタンに出す位置 (元の位置、最良、ほかの順)。
    pub positions: Vec<VocalPosition>,
    /// 行のボタン。 押せるかどうかは `GuideView::alignment_availability`。
    pub button: Option<AlignmentAction>,
    /// ボタンが `Align` で、位置を手で決めているとき真。 押せるときのホバーになる。
    pub kept_by_hand: bool,
}

impl AlignmentRow {
    /// 候補もボタンもない、文だけの行。
    fn status(line: String) -> Self {
        Self {
            head: Some(AlignmentHead::Status(line)),
            positions: Vec::new(),
            button: None,
            kept_by_hand: false,
        }
    }
}

/// ①-2 の歌い出しの行と、それが操作するトラック。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlignmentStep {
    /// ボタンと候補が操作するトラック (表示対象)。 歌ってみたボーカルがなければ `None`。
    pub target: Option<TrackId>,
    /// 表示対象の歌い出しの探索が動いているか。 行がなくても、動いている間は手順 2 に済みの印を出さない。
    pub searching: bool,
    /// 出す行。 `None` は行を出さない。
    pub row: Option<AlignmentRow>,
}

/// ①-2 の歌い出しの行と、それが操作するトラックを、表示対象 (`vocal_editor_target`) と今の版から決める。
pub fn alignment_step(session: &Session, selected: Option<TrackId>) -> AlignmentStep {
    // 表示対象と行は、候補の位置 (`Session::vocal_positions`) と同じ版で決める (ドラッグの最中は仮の版)
    let target = vocal_editor_target(selected, session.document());
    AlignmentStep {
        target,
        searching: target.is_some_and(|track| session.vocal_alignment_percent(track).is_some()),
        row: target.and_then(|track| alignment_row(session, track)),
    }
}

/// `alignment_step` の行を、上の行から順に決める (feature doc f203 の `### ①-2 歌い出しの行` の表)。 `None` は行を
/// 出さない。 行の中身は、試した結果と今の位置から毎回決め、覚えない。
fn alignment_row(session: &Session, target: TrackId) -> Option<AlignmentRow> {
    let document = session.document();
    let karaoke = document.used_karaoke()?;
    let vocal = document.tracks().iter().find(|track| track.id == target)?;
    let analyzing = session.analysis_running(target);
    if vocal.analysis.is_none() && !analyzing {
        return None;
    }
    if let Some(percent) = session.vocal_alignment_percent(target) {
        let text = format!("歌い出しの位置を探しています… {percent}%");
        return Some(AlignmentRow::status(text));
    }
    if session.vocal_alignment_waiting(target) || analyzing {
        return None;
    }
    let Some(result) = session.vocal_alignment(target) else {
        if session.missing_source(&karaoke.source).is_some() {
            return Some(AlignmentRow::status(ALIGNMENT_UNREADABLE.to_string()));
        }
        return Some(AlignmentRow {
            head: None,
            positions: Vec::new(),
            button: Some(AlignmentAction::Align),
            kept_by_hand: vocal.offset_by_hand,
        });
    };
    if result.outcome == AlignmentOutcome::NotFound {
        return Some(AlignmentRow {
            button: Some(AlignmentAction::Retry),
            ..AlignmentRow::status(ALIGNMENT_NOT_FOUND.to_string())
        });
    }
    let positions = session.vocal_positions(target);
    // 元の位置から 30 ms 未満の最良の位置は、並ばない
    let best_is_listed = positions
        .iter()
        .any(|position| position.kind == VocalPositionKind::Best);
    let (head, button) = match positions.iter().find(|position| position.current) {
        Some(position) if position.kind == VocalPositionKind::Original && !best_is_listed => {
            let line = ALIGNMENT_IN_PLACE.to_string();
            (AlignmentHead::Status(line), None)
        }
        Some(_) => (AlignmentHead::Name, None),
        None => (AlignmentHead::Name, Some(AlignmentAction::Align)),
    };
    Some(AlignmentRow {
        head: Some(head),
        positions,
        button,
        kept_by_hand: button.is_some() && vocal.offset_by_hand,
    })
}

/// ④-1 「MIX 音源を書き出す」に出す値。 進み具合と結果は、同時に出さない。
pub struct ExportStep {
    /// 書き出しのジョブの進捗 (0〜100)。 動いていなければ `None`。
    pub percent: Option<u8>,
    /// 終わった書き出しの結果の文 (最後の句点なし)。 なければ `None`。
    pub result: Option<String>,
    /// ボタンを押せるか。
    pub enabled: bool,
}

/// `show` が返す、描いたガイドの結果。
#[derive(Debug, Default, Clone, Copy)]
pub struct GuideOutput {
    /// ① の手順 2 の `読み込む…` か `＋ 追加` が押された (役割は歌ってみたボーカル)。
    pub load_requested: bool,
    /// ① の手順 1 の `読み込む…` が押された (役割はカラオケ音源)。
    pub karaoke_load_requested: bool,
    /// ① の手順 1 の `テンポとキーを判定する` が押された。
    pub karaoke_analysis_requested: bool,
    /// ① の手順 2 の `音符に分ける` が押された。
    pub notes_analysis_requested: bool,
    /// ① の手順 2 の `歌い出しを合わせる` か `もう一度試す` が押された。
    pub alignment_requested: bool,
    /// ① の手順 2 の候補で押された、今の位置でない位置。
    pub position_choice: Option<FrameOffset>,
    /// ① の手順 4 の「揺れ」スライダー。 当たり判定は見えている部分に切ってあり、① が開いていれば、全部が隠れていても
    /// `Some` (そのときは正の面積を持たない)。
    pub modulation_slider: Option<ScaleSliderLayout>,
    /// ① の手順 3 で押された `補正する` か `補正を取り消す`。
    pub correction: Option<CorrectionRequest>,
    /// ④-1 の `MIX 音源を書き出す…` が押された。
    pub export_requested: bool,
    /// ④-1 の `フォルダを開く` が押された。
    pub open_export_folder: bool,
    /// ② の手順 1 の `読み込む…` が押された (役割はオリジナル音源)。
    pub original_load_requested: bool,
    /// ② の手順 1 の `ボーカルを分離する` が押された。
    pub separation_requested: bool,
    /// ② の手順 1 の `音符に分ける` が押された (対象は使うお手本)。
    pub reference_analysis_requested: bool,
    /// ② の手順 1 の、原曲とのキーの差の行で押されたもの。
    pub key_difference: Option<KeyDifferencePress>,
}

/// `show` が読む、ガイドに出す値。
pub struct GuideView<'a> {
    /// ① の手順 2 の状態。
    pub cover: CoverVocalStep,
    /// ① の手順 1 の状態。
    pub karaoke: KaraokeStep,
    /// ① の手順 1 の `テンポとキーを判定する` を押せるかと、押せない理由。
    pub karaoke_analysis: Availability,
    /// ① の手順 2 の `音符に分ける` を押せるかと、押せない理由。
    pub notes_analysis: Availability,
    /// ① の手順 2 の歌い出しの行。
    pub alignment: AlignmentStep,
    /// 歌い出しの行のボタンを押せるかと、押せない理由。
    pub alignment_availability: Availability,
    /// ① の手順 3 が済みか (`correction_step_done`)。
    pub correction_done: bool,
    /// 読み込みのボタン (① の手順 1 と手順 2) を押せるか。 `false` なら無効にする。
    pub load_enabled: bool,
    /// ① の手順 4 の「半音に合わせる」。 読み書きする。
    pub snap_to_semitone: &'a mut bool,
    /// ① の手順 4 の「拍に合わせる」。 読み書きする。
    pub snap_to_beat: &'a mut bool,
    /// ① の手順 4 の合わせる単位。 読み書きする。
    pub snap_unit: &'a mut SnapUnit,
    /// ① の手順 4 の「揺れ」のスライダーに出す値。
    pub scale: &'a ScaleView,
    /// ① の手順 3 に出す値。
    pub correction: CorrectionView<'a>,
    /// ④-1 に出す値。
    pub export: ExportStep,
    /// ② の手順 1 に出す値。
    pub original: OriginalStep,
}

/// ① の手順 3 「ボーカルを自動補正」に出す値。
pub struct CorrectionView<'a> {
    /// 補正の強さ。 読み書きする。
    pub strength: &'a mut CorrectionStrength,
    /// タイミングの強さ。 読み書きする。
    pub timing_strength: &'a mut TimingStrength,
    /// `補正する` を押せるかと、押せない理由。
    pub apply: Availability,
    /// `補正を取り消す` を押せるかと、押せない理由。
    pub clear: Availability,
    /// 補正か取り消しの結果。 出していなければ `None`。
    pub result: Option<&'a CorrectionResult>,
    /// 結果の文と直し方の文の下に並べる知らせの文 (上から順)。
    pub notices: Vec<&'static str>,
}

/// `rect` にガイドを描く。 閉じている段階の見出しを押したら、その段階を `open` にする。
/// 右ペインの高さが足りないときは縦にスクロールする。 右ペインの境界をつかむ場所 (左端の `HANDLE_WIDTH`) には、
/// スクロールの領域も部品も置かない。 ① の手順 1 は、題の下に `読み込む…` を置き、押されたら `karaoke_load_requested` が
/// 真になる (`view.load_enabled` が `false` のときは押せない)。 その下に `view.karaoke` の状態の文を出し、
/// `テンポとキーを判定する` が押されたら `karaoke_analysis_requested` が真になる。 ① の手順 2 は `view.cover` の状態で描く。 `読み込む…` か
/// `＋ 追加` が押されたら `load_requested` が真になる (有効の条件は手順 1 と同じ)。 `view.cover` が未解析なら、その下に
/// `音符に分ける` を置き (`view.notes_analysis` が使えなければ無効)、押されたら `notes_analysis_requested` が
/// 真になる。 その下に `view.alignment` の行 (あれば) を描き、
/// その行のボタンが押されたら `alignment_requested` が真、今の位置でない候補が押されたら `position_choice` がその位置になる。
/// `view.alignment` の `searching` が真の間は、手順 2 に済みの印を出さない。 ① の手順 1・3 は、
/// `view.karaoke` がカラオケ音源があって判定が動いていない状態、`view.correction_done` が真なら、番号の代わりに済みの印を
/// 同じ位置に描く (手順 3 は題の下の部品を変えない)。
/// ① の手順 4 は、
/// 「半音に合わせる」を `view.snap_to_semitone` に、「拍に合わせる」を `view.snap_to_beat` に、合わせる単位を `view.snap_unit` に
/// 読み書きし、「揺れ」のスライダーに `view.scale` の値を出す。 そのスライダーの
/// 当たり判定は、スクロールの領域の見えている部分に切って `modulation_slider` に返す (① を開いていなければ `None`。 開いて
/// いれば、全部が隠れていても `Some`)。 ① の手順 3 は `view.correction` の値を出し、押されたボタンを
/// `correction` に返す (強さは `view.correction.strength` に読み書きする)。 ④ の手順 1 は `view.export` の値を出し、
/// `MIX 音源を書き出す…` が押されたら `export_requested`、`フォルダを開く` が押されたら `open_export_folder` が真になる。
/// ② の手順 1 は `view.original` の値を出し (`show_original_step`)、`読み込む…` が押されたら
/// `original_load_requested`、`ボーカルを分離する` が押されたら `separation_requested`、`音符に分ける` が押されたら
/// `reference_analysis_requested` が真になる。 キーの差の行で押されたものは `key_difference` に返す。
pub fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    open: &mut GuideStage,
    view: GuideView<'_>,
) -> GuideOutput {
    let GuideView {
        cover,
        karaoke,
        karaoke_analysis,
        notes_analysis,
        alignment,
        alignment_availability,
        correction_done,
        load_enabled,
        snap_to_semitone,
        snap_to_beat,
        snap_unit,
        scale,
        correction,
        export,
        original,
    } = view;
    let mut correction = Some(correction);
    let mut correction_request = None;
    let mut karaoke_pressed = false;
    let mut analyze_pressed = false;
    let mut load_pressed = false;
    let mut notes_pressed = false;
    let mut align_pressed = false;
    let mut position_choice = None;
    let mut slider = None;
    let mut export_pressed = false;
    let mut folder_pressed = false;
    let mut original_load_pressed = false;
    let mut separate_pressed = false;
    let mut reference_pressed = false;
    let mut key_difference_press = None;
    ui.painter().rect_filled(rect, 0.0, theme::PANEL_BACKGROUND);
    let scroll_rect = Rect::from_min_max(
        Pos2::new((rect.left() + HANDLE_WIDTH).min(rect.right()), rect.top()),
        rect.max,
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .scope_id(Id::unique("guide"))
            .max_rect(scroll_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(scroll_rect.intersect(ui.clip_rect()));
    let scroll = egui::ScrollArea::vertical()
        .id_salt("guide_scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            // 行どうしに隙間を置かない (行の高さは、見出し 32 px、手順の題 28 px、ボタン 32 px のまま並ぶ)
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for stage in GuideStage::ALL {
                let is_open = stage == *open;
                if show_heading(ui, stage, is_open) && !is_open {
                    *open = stage;
                }
                if is_open {
                    for step in steps(stage) {
                        match step.kind {
                            GuideStepKind::LoadKaraoke => {
                                let (load, analyze) = show_karaoke_step(
                                    ui,
                                    step,
                                    &karaoke,
                                    karaoke_analysis,
                                    load_enabled,
                                );
                                karaoke_pressed |= load;
                                analyze_pressed |= analyze;
                            }
                            GuideStepKind::LoadCoverVocal => {
                                let pressed = show_cover_vocal_step(
                                    ui,
                                    step,
                                    cover,
                                    notes_analysis,
                                    (&alignment, alignment_availability),
                                    load_enabled,
                                );
                                load_pressed |= pressed.load;
                                notes_pressed |= pressed.notes;
                                align_pressed |= pressed.align;
                                position_choice = position_choice.or(pressed.choice);
                            }
                            GuideStepKind::Correct => match correction.take() {
                                Some(view) => {
                                    correction_request =
                                        show_correction_step(ui, step, correction_done, view);
                                }
                                None => show_step(ui, step),
                            },
                            GuideStepKind::EditByHand => {
                                slider = Some(show_manual_step(
                                    ui,
                                    step,
                                    snap_to_semitone,
                                    snap_to_beat,
                                    snap_unit,
                                    scale,
                                ));
                            }
                            GuideStepKind::LoadOriginal => {
                                let pressed = show_original_step(ui, step, &original, load_enabled);
                                original_load_pressed |= pressed.load;
                                separate_pressed |= pressed.separate;
                                reference_pressed |= pressed.analyze;
                                key_difference_press = pressed.key_difference;
                            }
                            GuideStepKind::Export => {
                                let (export, folder) = show_export_step(ui, step, &export);
                                export_pressed |= export;
                                folder_pressed |= folder;
                            }
                            GuideStepKind::Unavailable => show_step(ui, step),
                        }
                    }
                }
            }
        });
    GuideOutput {
        load_requested: load_pressed,
        karaoke_load_requested: karaoke_pressed,
        karaoke_analysis_requested: analyze_pressed,
        notes_analysis_requested: notes_pressed,
        alignment_requested: align_pressed,
        position_choice,
        // 隠れた部分を押しても動かさず、右ペインの外にも出さない
        modulation_slider: slider
            .map(|slider| slider.clipped(scroll.inner_rect.intersect(scroll_rect))),
        correction: correction_request,
        export_requested: export_pressed,
        open_export_folder: folder_pressed,
        original_load_requested: original_load_pressed,
        separation_requested: separate_pressed,
        reference_analysis_requested: reference_pressed,
        key_difference: key_difference_press,
    }
}

/// 段階の見出しの行を描く。 開閉の印と見出しを、別ウィンドウの題と同じ大きさの 1 続きの文字にする。 見出しのボタンを
/// 押したら `true`。 ② の行の右に、小さい文字の `任意` を置く。
fn show_heading(ui: &mut egui::Ui, stage: GuideStage, is_open: bool) -> bool {
    let (row, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEADING_HEIGHT), Sense::hover());
    let mut row_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(row.shrink2(vec2(SIDE_PADDING, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let mark = if is_open { "⏷" } else { "⏵" };
    let color = if is_open {
        theme::TEXT
    } else {
        theme::WEAK_TEXT
    };
    let text = RichText::new(format!("{mark} {}", stage.heading()))
        .text_style(egui::TextStyle::Heading)
        .color(color);
    let button = egui::Button::new(text)
        .frame(false)
        .min_size(vec2(0.0, HEADING_HEIGHT));
    let clicked = row_ui.add(button).clicked();
    if stage == GuideStage::More {
        row_ui.add_space(SIDE_PADDING);
        let optional = RichText::new("任意")
            .size(theme::SMALL_TEXT_SIZE)
            .color(theme::WEAK_TEXT);
        row_ui.add(egui::Label::new(optional).selectable(false));
    }
    clicked
}

/// 手順の行を描く。 左に番号を丸で囲んで描き (描画だけ。 部品にしない)、右に題を無効のラベルで置く。
fn show_step(ui: &mut egui::Ui, step: &GuideStep) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = step_center(row);
    paint_number(ui, center, step.number, theme::WEAK_TEXT);
    let mut title_ui = title_ui(ui, row, center);
    // 右ペインが狭いときは、右端で途中から欠けずに、省略記号で終える (読み上げの文言は全文)
    title_ui.disable();
    let reason = (step.kind == GuideStepKind::Unavailable).then_some(NOT_YET);
    theme::truncated_label_with_reason(&mut title_ui, RichText::new(step.title), reason);
}

/// 手順の行 `row` の、番号の丸の中心。
pub(crate) fn step_center(row: Rect) -> Pos2 {
    Pos2::new(
        row.left() + SIDE_PADDING + NUMBER_CIRCLE_RADIUS,
        row.center().y,
    )
}

/// 番号を `color` の丸で囲んで描く。
fn paint_number(ui: &egui::Ui, center: Pos2, number: u8, color: egui::Color32) {
    let painter = ui.painter();
    painter.circle_stroke(center, NUMBER_CIRCLE_RADIUS, Stroke::new(1.0, color));
    painter.text(
        center,
        Align2::CENTER_CENTER,
        number.to_string(),
        FontId::proportional(NUMBER_FONT_SIZE),
        color,
    );
}

/// 手順の番号の位置に、済みなら済みの印を、でなければ有効の色の番号を描く (① の手順 1〜3 と ② の手順 1 が共有する)。
pub(crate) fn paint_step_marker(ui: &egui::Ui, center: Pos2, number: u8, done: bool) {
    if done {
        paint_done_mark(ui, center);
    } else {
        paint_number(ui, center, number, theme::TEXT);
    }
}

/// 手順の行 `row` の、題を置く領域 (番号の丸の右から行の右端まで) を子の `Ui` にして返す。
pub(crate) fn title_ui(ui: &mut egui::Ui, row: Rect, center: Pos2) -> egui::Ui {
    ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                Pos2::new(title_left(center).min(row.right()), row.top()),
                row.right_bottom(),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    )
}

/// 題の左端の x。 番号の丸 (中心 `center`) の右に間を空ける。
fn title_left(center: Pos2) -> f32 {
    center.x + NUMBER_CIRCLE_RADIUS + CIRCLE_TITLE_GAP
}

/// ① の手順 2 の行と、その下のボタンの行と、音符の状態と、歌い出しの行を描く。 手順 2 の題は有効の表示で、番号は有効の色の
/// 丸で囲む。 解析結果を持つ (`Analyzed`) ときは、番号の代わりに済みの印 (緑の塗りの丸と白の 2 本線のチェック) を同じ中心に
/// 描く。 ただし、歌い出しの探索が動いている (`alignment` の `searching`) 間は番号にする。
/// ボタンの行は高さ 32 px で、題と同じ左端にボタンだけを置く。 `NoVocal` のときは `読み込む…`、それ以外は `＋ 追加`。
/// `load_enabled` が `false` なら、このボタンは無効。 ボタンの行のすぐ下に、解析中の進み具合か `音符数` を小さい文字で出し、
/// 下に `MANUAL_BOTTOM_PADDING` を空ける。 未解析 (`NotAnalyzed`) のときは、文の代わりに `音符に分ける`
/// (`show_notes_button`) を出す。 その下に `alignment` の行 (`show_alignment_row`) を出す。
fn show_cover_vocal_step(
    ui: &mut egui::Ui,
    step: &GuideStep,
    cover: CoverVocalStep,
    notes_analysis: Availability,
    alignment: (&AlignmentStep, Availability),
    load_enabled: bool,
) -> CoverVocalPressed {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = step_center(row);
    let (alignment, availability) = alignment;
    let done = matches!(cover, CoverVocalStep::Analyzed { .. }) && !alignment.searching;
    paint_step_marker(ui, center, step.number, done);
    let mut title_ui = title_ui(ui, row, center);
    theme::truncated_label(&mut title_ui, RichText::new(step.title).color(theme::TEXT));

    let button = match cover {
        CoverVocalStep::NoVocal => "読み込む…",
        _ => "＋ 追加",
    };
    let load = button_row_ui(ui, row, center)
        .add_enabled(load_enabled, egui::Button::new(button))
        .clicked();
    let sentence = match cover {
        CoverVocalStep::Analyzing { percent } => Some(format!("音符に分けています… {percent}%")),
        CoverVocalStep::Analyzed { notes } => Some(format!("音符数 {notes}")),
        CoverVocalStep::NoVocal | CoverVocalStep::NotAnalyzed => None,
    };
    if let Some(sentence) = sentence {
        let top = ui.cursor().top();
        let mut body = status_body_ui(ui, row, center, "guide_cover_status");
        add_small_sentence(&mut body, &sentence);
        allocate_status_body(ui, row, top, &body);
    }
    let notes = match cover {
        CoverVocalStep::NotAnalyzed => show_notes_button(ui, row, center, notes_analysis),
        _ => false,
    };
    let (align, choice) = alignment.row.as_ref().map_or((false, None), |alignment| {
        show_alignment_row(ui, row, center, alignment, availability)
    });
    CoverVocalPressed {
        load,
        notes,
        align,
        choice,
    }
}

/// ① の手順 2 で押されたもの。
struct CoverVocalPressed {
    /// `読み込む…` か `＋ 追加`。
    load: bool,
    /// `音符に分ける`。
    notes: bool,
    /// 歌い出しの行のボタン。
    align: bool,
    /// 歌い出しの行の、今の位置でない候補の位置。
    choice: Option<FrameOffset>,
}

/// ① の手順 2 のボタンの行の下に、間 `MANUAL_ITEM_GAP` を空けて、`音符に分ける` を題の左端に置く。 下に
/// `MANUAL_BOTTOM_PADDING` を空ける。 押されたら `true`。
fn show_notes_button(
    ui: &mut egui::Ui,
    row: Rect,
    center: Pos2,
    availability: Availability,
) -> bool {
    ui.add_space(MANUAL_ITEM_GAP);
    let top = ui.cursor().top();
    let mut body = status_body_ui(ui, row, center, "guide_notes_analysis");
    let pressed = notes_button(&mut body, availability);
    allocate_status_body(ui, row, top, &body);
    pressed
}

/// `音符に分ける` のボタン。 ①-2 と ②-1 で共用する。 押されたら `true`。
pub(crate) fn notes_button(ui: &mut egui::Ui, availability: Availability) -> bool {
    let button = ui.add_enabled(availability.enabled(), egui::Button::new("音符に分ける"));
    theme::hints(button, None, availability.reason()).clicked()
}

/// ① の手順 1 の行と、その下のボタンの行と、判定の状態を描く。 題は有効の表示で、番号は有効の色の丸で囲む。 カラオケ音源が
/// あって判定が動いていないときは、番号の代わりに済みの印を同じ中心に描く。 ボタンの行は高さ 32 px で、題と同じ左端に
/// `読み込む…` を置く (重ねると、カラオケ音源の役割を出す)。 その下に `karaoke` の状態の文かボタン
/// (`show_karaoke_status`) を出す。 押された (`読み込む…`, `テンポとキーを判定する`) の組を返す。 `load_enabled` が
/// `false` なら、`読み込む…` は無効。
fn show_karaoke_step(
    ui: &mut egui::Ui,
    step: &GuideStep,
    karaoke: &KaraokeStep,
    karaoke_analysis: Availability,
    load_enabled: bool,
) -> (bool, bool) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = step_center(row);
    let done = !matches!(
        karaoke,
        KaraokeStep::NoKaraoke | KaraokeStep::Analyzing { .. }
    );
    paint_step_marker(ui, center, step.number, done);
    let mut title_ui = title_ui(ui, row, center);
    theme::truncated_label(&mut title_ui, RichText::new(step.title).color(theme::TEXT));

    let load =
        button_row_ui(ui, row, center).add_enabled(load_enabled, egui::Button::new("読み込む…"));
    let pressed = theme::hints(load, Some(KARAOKE_LOAD_HINT), None).clicked();
    let analyze_pressed = show_karaoke_status(ui, row, center, karaoke, karaoke_analysis);
    (pressed, analyze_pressed)
}

/// ① の手順 1 の状態を、ボタンの行の下に描く。 題の左端から、右は `SIDE_PADDING` 内側までの幅で、状態の文か
/// `テンポとキーを判定する` を置き、下に `MANUAL_BOTTOM_PADDING` を空ける。 文は小さい文字で、折り返す (選択できない)。
/// ボタンは上に間 `MANUAL_ITEM_GAP` を空け、1 行に入らなければボタンの中で折り返す。 カラオケ音源がなければ、何も置かず、
/// 余白も空けない。 `テンポとキーを判定する` が押されたら `true`。 `row` と `center` は、手順の行とその番号の丸の中心。
fn show_karaoke_status(
    ui: &mut egui::Ui,
    row: Rect,
    center: Pos2,
    karaoke: &KaraokeStep,
    karaoke_analysis: Availability,
) -> bool {
    match karaoke {
        KaraokeStep::NoKaraoke => return false,
        KaraokeStep::NotAnalyzed => ui.add_space(MANUAL_ITEM_GAP),
        KaraokeStep::Analyzing { .. } | KaraokeStep::Result { .. } => {}
    }
    let top = ui.cursor().top();
    let mut body = status_body_ui(ui, row, center, "guide_karaoke_status");
    let mut pressed = false;
    match karaoke {
        KaraokeStep::NoKaraoke => {}
        KaraokeStep::Analyzing { percent } => {
            let sentence = format!("テンポとキーを判定しています… {percent}%");
            add_small_sentence(&mut body, &sentence);
        }
        KaraokeStep::NotAnalyzed => {
            let button = egui::Button::new("テンポとキーを判定する").wrap();
            let button = body.add_enabled(karaoke_analysis.enabled(), button);
            pressed = theme::hints(button, None, karaoke_analysis.reason()).clicked();
        }
        KaraokeStep::Result { lines } => {
            for line in lines {
                add_small_sentence(&mut body, line);
            }
        }
    }
    allocate_status_body(ui, row, top, &body);
    pressed
}

/// ① の手順 2 の歌い出しの行を、音符の状態の下に描く。 題の左端から、右は `SIDE_PADDING` 内側までの幅で、上から文
/// (あれば。 小さい文字で、折り返す。 選択できない)、候補のボタン (幅に入らなければ折り返す。 名前の行では左端に
/// `歌い出し`)、ボタン (あれば) を並べ、下に `MANUAL_BOTTOM_PADDING` を空ける。 今の位置の候補は選択の見た目にし、開始位置補正の
/// 限度を超える候補は無効にする。 (ボタンが押されたか, 押された今の位置でない候補の位置) を返す。
fn show_alignment_row(
    ui: &mut egui::Ui,
    row: Rect,
    center: Pos2,
    alignment: &AlignmentRow,
    availability: Availability,
) -> (bool, Option<FrameOffset>) {
    let top = ui.cursor().top();
    let mut body = status_body_ui(ui, row, center, "guide_alignment_row");
    let named = alignment.head == Some(AlignmentHead::Name);
    if let Some(AlignmentHead::Status(line)) = &alignment.head {
        add_small_sentence(&mut body, line);
    }
    let mut choice = None;
    if named || !alignment.positions.is_empty() {
        body.horizontal_wrapped(|ui| {
            if named {
                let name = RichText::new(ALIGNMENT_NAME).color(theme::TEXT);
                ui.add(egui::Label::new(name).selectable(false));
            }
            for position in &alignment.positions {
                let label = if position.kind == VocalPositionKind::Original {
                    "元の位置".to_string()
                } else {
                    shift_text(position.shift)
                };
                let button = egui::Button::selectable(position.current, label);
                let response = ui.add_enabled(position.selectable, button);
                let beyond_limit = (!position.selectable).then_some(BEYOND_OFFSET_LIMIT);
                // 今の位置のボタンを押しても何も変えない
                if theme::hints(response, None, beyond_limit).clicked() && !position.current {
                    choice = Some(position.offset);
                }
            }
        });
    }
    let pressed = alignment.button.is_some_and(|action| {
        let response = body.add_enabled(availability.enabled(), egui::Button::new(action.label()));
        let description = alignment.kept_by_hand.then_some(ALIGNMENT_KEPT_BY_HAND);
        theme::hints(response, description, availability.reason()).clicked()
    });
    allocate_status_body(ui, row, top, &body);
    (pressed, choice)
}

/// ④ の手順 1 の行と、その下の中身を描く。 題は有効の表示で、番号は有効の色の丸で囲む (済みの印は出さない)。 中身は題と
/// 同じ左端から、`MIX 音源を書き出す…`、進み具合 (`export.percent`) か結果の文 (`export.result`) と
/// `フォルダを開く` を上から並べる (進み具合があれば結果は出さない)。 文は小さい文字で、折り返す。 `export.enabled` が
/// `false` なら、ボタンは無効。 押された (`MIX 音源を書き出す…`, `フォルダを開く`) の組を返す。
fn show_export_step(ui: &mut egui::Ui, step: &GuideStep, export: &ExportStep) -> (bool, bool) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = step_center(row);
    paint_number(ui, center, step.number, theme::TEXT);
    let mut title_ui = title_ui(ui, row, center);
    theme::truncated_label(&mut title_ui, RichText::new(step.title).color(theme::TEXT));

    let top = ui.cursor().top();
    let mut body = status_body_ui(ui, row, center, "guide_export_step");
    let requested =
        theme::primary_button(&mut body, "MIX 音源を書き出す…", export.enabled).clicked();
    let mut open_folder = false;
    if let Some(percent) = export.percent {
        add_small_sentence(&mut body, &format!("書き出しています… {percent}%"));
    } else if let Some(result) = &export.result {
        add_small_sentence(&mut body, result);
        open_folder = body
            .add_enabled(export.enabled, egui::Button::new("フォルダを開く"))
            .clicked();
    }
    allocate_status_body(ui, row, top, &body);
    (requested, open_folder)
}

/// 手順の行の下の文とボタンを置く子の `Ui`。 題の左端から、右は `SIDE_PADDING` 内側までの幅で、今のカーソルの高さから
/// 上に詰めて並べる。
pub(crate) fn status_body_ui(
    ui: &mut egui::Ui,
    row: Rect,
    center: Pos2,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> egui::Ui {
    let top = ui.cursor().top();
    let left = title_left(center).min(row.right());
    let right = (row.right() - SIDE_PADDING).max(left);
    let mut body = ui.new_child(
        UiBuilder::new()
            .id_salt(salt)
            .max_rect(Rect::from_min_max(
                Pos2::new(left, top),
                Pos2::new(right, f32::INFINITY),
            ))
            .layout(Layout::top_down(Align::Min)),
    );
    body.spacing_mut().item_spacing = vec2(MANUAL_ITEM_GAP, MANUAL_ITEM_GAP);
    body
}

/// 小さい文字の、折り返して全文を出す、選択できない文を置く。
pub(crate) fn add_small_sentence(ui: &mut egui::Ui, sentence: &str) -> egui::Response {
    let text = RichText::new(sentence)
        .size(theme::SMALL_TEXT_SIZE)
        .color(theme::WEAK_TEXT);
    ui.add(egui::Label::new(text).selectable(false).wrap())
}

/// `status_body_ui` の中身の高さと、下の余白を、スクロールの領域の高さに入れる。 `top` は中身の上端。
pub(crate) fn allocate_status_body(ui: &mut egui::Ui, row: Rect, top: f32, body: &egui::Ui) {
    let bottom = body.min_rect().bottom() + MANUAL_BOTTOM_PADDING;
    ui.allocate_rect(
        Rect::from_min_max(Pos2::new(row.left(), top), Pos2::new(row.right(), bottom)),
        Sense::hover(),
    );
}

/// 高さ `BUTTON_ROW_HEIGHT` のボタンの行を確保し、題の左端から右の `SIDE_PADDING` 内側までに左から並べる子の `Ui` を返す。
/// `row` と `center` は、直前の手順の行とその番号の丸の中心。
pub(crate) fn button_row_ui(ui: &mut egui::Ui, row: Rect, center: Pos2) -> egui::Ui {
    let (button_row, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), BUTTON_ROW_HEIGHT),
        Sense::hover(),
    );
    let left = title_left(center).min(row.right());
    let right = (row.right() - SIDE_PADDING).max(left);
    ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                Pos2::new(left, button_row.top()),
                Pos2::new(right, button_row.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    )
}

/// ① の手順 3 の行と、その下の中身を描く。 題は有効の表示で、番号は有効の色の丸で囲む。 `done` (補正が済み) のときは、番号の
/// 代わりに済みの印を同じ中心に描く (中身は済みでも同じで、説明の文は足さない)。 中身は、題の左端から、右は
/// `SIDE_PADDING` 内側までの子の `Ui` (`status_body_ui`) に、上から次の行を並べ、最後に `MANUAL_BOTTOM_PADDING` を空ける。
/// - `補正の強さ` の欄 (`show_strength_row`)
/// - `タイミングの強さ` の欄 (`show_strength_row`)
/// - ボタン `補正する` と `補正を取り消す` (`apply`・`clear` が使えなければ無効で、重ねると理由を出す)
/// - 結果の短い文 (あれば。 手で直したまま残した値があればホバー)、直し方の文、知らせ。 どれも小さい文字で、折り返して
///   全文を出す
///
/// 押されたボタンを返す。
fn show_correction_step(
    ui: &mut egui::Ui,
    step: &GuideStep,
    done: bool,
    view: CorrectionView<'_>,
) -> Option<CorrectionRequest> {
    let CorrectionView {
        strength,
        timing_strength,
        apply,
        clear,
        result,
        notices,
    } = view;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = step_center(row);
    paint_step_marker(ui, center, step.number, done);
    let mut title_ui = title_ui(ui, row, center);
    theme::truncated_label(&mut title_ui, RichText::new(step.title).color(theme::TEXT));

    let top = ui.cursor().top();
    let mut body = status_body_ui(ui, row, center, "guide_correction_step");

    show_strength_row(
        &mut body,
        CORRECTION_STRENGTH_LABEL,
        CORRECTION_STRENGTH_HINT,
        strength,
        CorrectionStrength::ALL,
        CorrectionStrength::label,
    );
    show_strength_row(
        &mut body,
        TIMING_STRENGTH_LABEL,
        TIMING_STRENGTH_HINT,
        timing_strength,
        TimingStrength::ALL,
        TimingStrength::label,
    );
    let mut request = None;
    body.horizontal_wrapped(|ui| {
        let apply_button = theme::primary_button(ui, "補正する", apply.enabled());
        if theme::hints(apply_button, None, apply.reason()).clicked() {
            request = Some(CorrectionRequest::Apply);
        }
        let clear_button = ui.add_enabled(clear.enabled(), egui::Button::new("補正を取り消す"));
        if theme::hints(clear_button, None, clear.reason()).clicked() {
            request = Some(CorrectionRequest::Clear);
        }
    });
    let mut fixes: &[String] = &[];
    if let Some(result) = result {
        if let Some(text) = result.summary() {
            let summary = add_small_sentence(&mut body, &text);
            if let Some(hint) = result.kept_hint() {
                theme::hover_text(summary, &hint);
            }
        }
        fixes = result.fixes();
    }
    for sentence in fixes.iter().map(String::as_str).chain(notices) {
        add_small_sentence(&mut body, sentence);
    }
    allocate_status_body(ui, row, top, &body);
    request
}

/// ① の手順 3 の強さの欄を描く。 名前 `name` を上の行に、`choices` のトグルのボタンを次の行に置き、1 行に入らなければ
/// 折り返す。 選んでいるもの (`current`) は選択の背景で描き、名前と項目にホバー `hint` を出す。 2 つの欄には同じ文言の
/// 項目があるので、項目の読み上げの名前は `<name>: <label>` の形にする (描く文字は `label` だけ)。
fn show_strength_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    name: &str,
    hint: &str,
    current: &mut T,
    choices: [T; 4],
    label: fn(T) -> &'static str,
) {
    let name_response =
        ui.add(egui::Label::new(RichText::new(name).color(theme::TEXT)).selectable(false));
    theme::hover_text(name_response, hint);
    ui.horizontal_wrapped(|ui| {
        for choice in choices {
            let response = ui.selectable_value(current, choice, label(choice));
            // `selectable_value` の分と合わせて `widget_info` は 2 件出て、後の方がノードの名前になる
            let spoken = format!("{name}: {}", label(choice));
            let enabled = response.enabled();
            response.widget_info(|| {
                WidgetInfo::selected(Role::Button, enabled, *current == choice, &spoken)
            });
            theme::hover_text(response, hint);
        }
    });
}

/// ① の手順 4 の行と、その下の中身を描く。 題は有効の表示で、番号は有効の色の丸で囲む。 中身は、題の左端から、右は
/// `SIDE_PADDING` 内側までの幅に、上から説明の文 (折り返す。 切り詰めない)、チェックボックス「半音に合わせる」、
/// 「拍に合わせる」、合わせる単位の行、「揺れ」のスライダーを、項目の間 6 px で並べ、スライダーの下に 8 px を空ける。
/// 右ペインが狭いと、スライダーは下限の長さになり、行が中身の幅を超える (超えるのは値の列の右の空きで、値の文字は
/// 右の余白の内側に収まる)。 スライダーの位置 (見えている部分に切る前) を返す。
fn show_manual_step(
    ui: &mut egui::Ui,
    step: &GuideStep,
    snap_to_semitone: &mut bool,
    snap_to_beat: &mut bool,
    snap_unit: &mut SnapUnit,
    scale: &ScaleView,
) -> ScaleSliderLayout {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = step_center(row);
    paint_number(ui, center, step.number, theme::TEXT);
    let mut title_ui = title_ui(ui, row, center);
    theme::truncated_label(&mut title_ui, RichText::new(step.title).color(theme::TEXT));

    let left = title_left(center).min(row.right());
    let right = (row.right() - SIDE_PADDING).max(left);
    // スライダーのフォーカスがこの識別子を使うので、`status_body_ui` を使わない
    let mut body = ui.new_child(
        UiBuilder::new()
            .scope_id(Id::unique("guide_manual_step"))
            .max_rect(Rect::from_min_max(
                Pos2::new(left, row.bottom()),
                Pos2::new(right, f32::INFINITY),
            ))
            .layout(Layout::top_down(Align::Min)),
    );
    body.spacing_mut().item_spacing = vec2(MANUAL_ITEM_GAP, MANUAL_ITEM_GAP);
    let description = add_small_sentence(&mut body, MANUAL_DESCRIPTION);
    theme::hover_text(description, MANUAL_DESCRIPTION_HINT);
    theme::checkbox(&mut body, snap_to_semitone, "半音に合わせる", true);
    let beat_response = theme::checkbox(&mut body, snap_to_beat, "拍に合わせる", true);
    theme::hover_text(beat_response, SNAP_TO_BEAT_HINT);
    show_snap_unit_row(&mut body, snap_unit, true);
    let width = body.available_width();
    let slider = show_scale_slider(
        &mut body,
        width,
        NoteScaleKind::Modulation,
        scale.modulation_percent,
        scale.availability,
        false,
    );
    allocate_status_body(ui, row, row.bottom(), &body);
    slider
}

/// 済みの印。 番号の丸と同じ中心・半径の `theme::DONE_GREEN` の塗りの丸に、白の 2 本線のチェック。
fn paint_done_mark(ui: &egui::Ui, center: Pos2) {
    let painter = ui.painter();
    painter.circle_filled(center, NUMBER_CIRCLE_RADIUS, theme::DONE_GREEN);
    let stroke = Stroke::new(1.5, egui::Color32::WHITE);
    let elbow = center + vec2(-1.5, 3.0);
    painter.line_segment([center + vec2(-4.5, 0.0), elbow], stroke);
    painter.line_segment([elbow, center + vec2(4.0, -3.5)], stroke);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vox_core::{
        AnalysisHash, AutoPitchRecord, Cents, CurveOverride, CurveSpan, FrameCount, Layered, Note,
        NoteId, OutputSpan, Phrase, SourceFrame, SourceHash, SourceRange, TrackCorrection,
        TrackFrame, VocalAnalysis,
    };

    use super::*;
    use crate::test_notes::base_note;

    /// 役割が `roles` のトラック (識別子は 1 から。 ソースは登録しない) を持つドキュメント。
    fn document(roles: &[TrackRole]) -> Document {
        let mut document = Document::new();
        for (index, role) in roles.iter().enumerate() {
            document = document.with_track_added(
                *role,
                SourceHash([index as u8; 32]),
                format!("track{index}"),
            );
        }
        document
    }

    /// `base` と `auto` を持つ音符 (識別子 1、手で直した値なし)。
    fn note(base: f64, auto: Option<f64>) -> Note {
        let basic = base_note(1, 4800, 4800);
        Note {
            center: Layered {
                base: Cents(base),
                auto: auto.map(Cents),
                ..basic.center
            },
            confidence: 0.75,
            ..basic
        }
    }

    /// 識別子 `track` のトラックの解析結果を、1 つのフレーズの `notes` にする。
    fn with_notes(document: &Document, track: u64, notes: Vec<Note>) -> Document {
        let analysis = VocalAnalysis {
            frames: AnalysisHash([0; 32]),
            phrases: vec![Arc::new(Phrase::new(notes).expect("フレーズになる音符"))],
            next_note_id: NoteId(100),
        };
        document
            .with_track_analysis(TrackId(track), Some(analysis))
            .expect("トラックがある")
    }

    /// キーなしの補正の記録。
    fn record() -> Option<AutoPitchRecord> {
        Some(AutoPitchRecord {
            tracks: [(
                TrackId(1),
                TrackCorrection {
                    key: None,
                    timing: None,
                },
            )]
            .into(),
            reanalyzed: false,
        })
    }

    /// 音符 1 の範囲の中に収まる、描いたカーブ。
    fn curve() -> CurveOverride {
        let span = CurveSpan::new(vec![
            (SourceFrame(5000), Cents(0.0)),
            (SourceFrame(6000), Cents(-40.0)),
        ]);
        assert!(span.is_some());
        let curve = CurveOverride::new(
            span.into_iter().collect(),
            SourceRange {
                start: SourceFrame(4800),
                end: SourceFrame(9600),
            },
        );
        assert!(curve.is_some());
        curve.expect("カーブを作れる")
    }

    #[test]
    fn karaoke_step_done_follows_the_karaoke_tracks() {
        assert!(!karaoke_step_done(&Document::new()), "トラックなし");
        assert!(
            !karaoke_step_done(&document(&[TrackRole::CoverVocal])),
            "歌ってみたボーカルだけ"
        );
        assert!(
            !karaoke_step_done(&document(&[TrackRole::OriginalMix])),
            "オリジナル音源 (ミックス) だけ"
        );
        assert!(
            !karaoke_step_done(&document(&[TrackRole::OriginalVocal])),
            "オリジナル音源 (ボーカル) だけ"
        );
        assert!(
            !karaoke_step_done(&document(&[TrackRole::OriginalKaraoke])),
            "オリジナルカラオケだけ"
        );
        // ソースを登録せずに作ったトラックでも、ドキュメントにあれば真 (参照切れと同じ)
        assert!(
            karaoke_step_done(&document(&[TrackRole::Karaoke])),
            "カラオケ音源 1 つ"
        );
        assert!(
            karaoke_step_done(&document(&[TrackRole::CoverVocal, TrackRole::Karaoke])),
            "ほかの役割と並ぶカラオケ音源"
        );
        assert!(
            karaoke_step_done(&document(&[TrackRole::Karaoke, TrackRole::Karaoke])),
            "カラオケ音源 2 つ"
        );
    }

    #[test]
    fn karaoke_step_done_ignores_hidden_and_muted_tracks() {
        let base = document(&[TrackRole::Karaoke]);
        let mut track = (*base.tracks()[0]).clone();
        track.visible = false;
        track.mute = true;
        let replaced = base.with_track_replaced(track);
        assert!(replaced.is_some());
        assert!(karaoke_step_done(&replaced.expect("トラックがある")));
    }

    #[test]
    fn correction_step_done_needs_a_record() {
        let analyzed = with_notes(
            &document(&[TrackRole::CoverVocal]),
            1,
            vec![note(6000.0, Some(6005.0))],
        );
        assert!(!correction_step_done(&analyzed), "記録なし・auto 6005");
        assert!(
            correction_step_done(&analyzed.with_auto_pitch(record())),
            "記録あり・auto 6005"
        );
    }

    #[test]
    fn correction_step_done_needs_an_auto_value_on_a_cover_vocal_note() {
        let cover = document(&[TrackRole::CoverVocal]);
        // 記録あり・どのトラックにも auto なし (補正の値を消した解析し直しの後)
        let no_auto = with_notes(&cover, 1, vec![note(6000.0, None)]).with_auto_pitch(record());
        assert!(!correction_step_done(&no_auto), "auto なし");
        // 記録あり・解析結果のない歌ってみたボーカルだけ
        assert!(
            !correction_step_done(&cover.with_auto_pitch(record())),
            "解析結果なし"
        );
        // 記録あり・トラックなし
        assert!(!correction_step_done(
            &Document::new().with_auto_pitch(record())
        ));
        // 歌ってみたボーカル以外のトラックの auto は数えない
        for role in [
            TrackRole::Karaoke,
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
            TrackRole::OriginalKaraoke,
        ] {
            let other = with_notes(&document(&[role]), 1, vec![note(6000.0, Some(6005.0))])
                .with_auto_pitch(record());
            assert!(!correction_step_done(&other), "{role:?} の auto");
        }
        // 歌ってみたボーカルの音符 1 つが auto を持つ
        let one_auto =
            with_notes(&cover, 1, vec![note(6000.0, Some(6005.0))]).with_auto_pitch(record());
        assert!(correction_step_done(&one_auto), "auto が 1 個");
    }

    #[test]
    fn correction_step_done_counts_a_timing_value_alone() {
        let cover = document(&[TrackRole::CoverVocal]);
        let mut timed = note(6000.0, None);
        timed.timing.quantize = Some(OutputSpan {
            start: TrackFrame(4800),
            len: FrameCount(4800),
        });
        let one = with_notes(&cover, 1, vec![timed]);
        assert!(
            correction_step_done(&one.with_auto_pitch(record())),
            "記録あり・quantize だけが 1 個"
        );
        assert!(!correction_step_done(&one), "記録なし・quantize が 1 個");
        let none = with_notes(&cover, 1, vec![note(6000.0, None)]);
        assert!(
            !correction_step_done(&none.with_auto_pitch(record())),
            "記録あり・値を持つ音符が 0 個"
        );
    }

    #[test]
    fn correction_step_done_counts_hand_edited_and_uncorrected_looking_notes() {
        let cover = document(&[TrackRole::CoverVocal]);
        // auto を持つ音符が center.manual も持つだけ
        let mut manual = note(6000.0, Some(6005.0));
        manual.center.manual = Some(Cents(6200.0));
        assert!(correction_step_done(
            &with_notes(&cover, 1, vec![manual]).with_auto_pitch(record())
        ));
        // auto を持つ音符が描いたカーブを持つだけ
        let mut drawn = note(6000.0, Some(6005.0));
        drawn.curve_override = Some(curve());
        assert!(correction_step_done(
            &with_notes(&cover, 1, vec![drawn]).with_auto_pitch(record())
        ));
        // auto == base (補正率 0%)
        assert!(correction_step_done(
            &with_notes(&cover, 1, vec![note(6000.0, Some(6000.0))]).with_auto_pitch(record())
        ));
    }

    #[test]
    fn correction_step_done_looks_at_every_cover_vocal_track() {
        // 歌ってみたボーカルが 2 本で、2 つ目 (表示対象でない) にだけ auto
        let two = document(&[TrackRole::CoverVocal, TrackRole::CoverVocal]);
        let two = with_notes(&two, 1, vec![note(6000.0, None)]);
        assert!(
            !correction_step_done(&two.with_auto_pitch(record())),
            "どちらにも auto なし"
        );
        let two = with_notes(&two, 2, vec![note(6000.0, Some(6005.0))]);
        assert!(
            correction_step_done(&two.with_auto_pitch(record())),
            "2 つ目だけが auto を持つ"
        );
    }
}
