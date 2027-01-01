//! ガイドの ②-1 「オリジナル音源を読み込む」の状態と描画 (f226 と f229 の `### ガイドの ②-1`)。

use eframe::egui::{self, RichText, Sense, vec2};

use vox_core::{Session, Track, TrackRole, separated_tracks, used_reference_vocal};

use crate::availability::Availability;
use crate::guide::{
    GuideStep, MANUAL_ITEM_GAP, STEP_HEIGHT, add_small_sentence, allocate_status_body,
    button_row_ui, note_count, notes_button, paint_step_marker, status_body_ui, step_center,
    title_ui,
};
use crate::guide_key_difference::{
    KeyDifferencePress, KeyDifferenceStep, key_difference_step, show_key_difference,
};
use crate::theme;

/// 対応する Windows の、`読み込む…` のホバー。
pub const LOAD_HINT: &str = "読み込むと、歌声と伴奏に分けます";
/// 分離に対応しない Windows の、`読み込む…` のホバー。
pub const LOAD_HINT_UNSUPPORTED: &str =
    "読み込んで聴けます。 歌声と伴奏に分けられるのは、Windows 11 か Windows 10（22H2）です";

/// ②-1 の、`読み込む…` の下に出すもの。 上から当てはめて最初のもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginalStepState {
    /// オリジナル音源がない。 何も出さない。
    NoOriginal,
    /// 対象を、GPU で失敗した後の CPU でやり直している。
    RetryingOnCpu { percent: u8 },
    /// 対象を分離している。
    Separating { percent: u8 },
    /// 対象がダウンロードを待っていて、ダウンロード中。
    Downloading { percent: u8 },
    /// 対象の前の結果のオリジナルボーカルがある。
    Separated,
    /// 上のどれでもない。 `ボーカルを分離する` を出す。
    NotSeparated,
}

/// ②-1 のお手本の行。 対象は使うお手本。 上から当てはめて最初のもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceStep {
    /// オリジナルボーカルがない。 何も出さない。
    NoVocal,
    /// 使うお手本を解析している (前の音符があっても)。
    Analyzing { percent: u8 },
    /// 使うお手本が解析済み。 `notes` は音符の数。
    Analyzed { notes: usize },
    /// 上のどれでもない。 `音符に分ける` を出す。
    NotAnalyzed,
}

/// お手本の行の状態を、最後に commit した版の使うお手本とジョブから決める。
pub fn reference_step(session: &Session) -> ReferenceStep {
    let document = session.committed_document();
    let Some(track) = used_reference_vocal(document, session.registry()) else {
        return ReferenceStep::NoVocal;
    };
    if let Some(percent) = session.analysis_percent(track.id) {
        return ReferenceStep::Analyzing { percent };
    }
    match &track.analysis {
        Some(analysis) => ReferenceStep::Analyzed {
            notes: note_count(analysis),
        },
        None => ReferenceStep::NotAnalyzed,
    }
}

/// ②-1 に出す値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OriginalStep {
    pub state: OriginalStepState,
    /// 番号の代わりに済みの印を出す。
    pub done: bool,
    /// `読み込む…` のホバー。
    pub load_hint: &'static str,
    /// `ボーカルを分離する` を押せるかと、押せない理由。
    pub separate: Availability,
    /// お手本の行。
    pub reference: ReferenceStep,
    /// `音符に分ける` を押せるかと、押せない理由。
    pub analyze: Availability,
    /// お手本の行の下の、原曲とのキーの差の行。
    pub key_difference: KeyDifferenceStep,
}

/// オリジナル音源がないときの値。
impl Default for OriginalStep {
    fn default() -> Self {
        Self {
            state: OriginalStepState::NoOriginal,
            done: false,
            load_hint: LOAD_HINT,
            separate: Availability::ENABLED,
            reference: ReferenceStep::NoVocal,
            analyze: Availability::ENABLED,
            key_difference: KeyDifferenceStep::Hidden,
        }
    }
}

/// `target` (分離の対象) の ②-1 の値を、最後に commit した版で決める。 `waiting` は、対象の分離がモデルか GPU の調べを
/// 待っているか、`supported` は、動いている Windows が分離に対応するか。 お手本の行は、`target` がなくても決める。 `analyze` は
/// 使うお手本の `音符に分ける` の押せるかどうか。
pub fn original_step(
    session: &Session,
    target: Option<&Track>,
    waiting: bool,
    supported: bool,
    separate: Availability,
    analyze: Availability,
) -> OriginalStep {
    let reference = reference_step(session);
    let analyzed = matches!(reference, ReferenceStep::Analyzed { .. });
    let step = OriginalStep {
        load_hint: if supported {
            LOAD_HINT
        } else {
            LOAD_HINT_UNSUPPORTED
        },
        separate,
        reference,
        analyze,
        key_difference: key_difference_step(session, reference),
        done: analyzed,
        ..OriginalStep::default()
    };
    let Some(target) = target else {
        return step;
    };
    let status = session
        .separation_status()
        .filter(|status| (status.track, status.source) == (target.id, target.source));
    let document = session.committed_document();
    let registry = session.registry();
    let separated =
        !separated_tracks(document, registry, &target.source, TrackRole::OriginalVocal).is_empty();
    let done = analyzed && status.is_none() && !waiting;
    let download = session.model_download().filter(|_| waiting);
    let state = match (status, download) {
        (Some(status), _) if status.on_cpu_after_gpu => OriginalStepState::RetryingOnCpu {
            percent: status.percent,
        },
        (Some(status), _) => OriginalStepState::Separating {
            percent: status.percent,
        },
        (None, Some(download)) => OriginalStepState::Downloading {
            percent: download.percent,
        },
        (None, None) if separated => OriginalStepState::Separated,
        (None, None) => OriginalStepState::NotSeparated,
    };
    OriginalStep {
        state,
        done,
        ..step
    }
}

/// ②-1 で押されたもの。
pub struct OriginalStepPressed {
    /// `読み込む…`。
    pub load: bool,
    /// `ボーカルを分離する`。
    pub separate: bool,
    /// `音符に分ける`。
    pub analyze: bool,
    /// キーの差の行で押されたもの。
    pub key_difference: Option<KeyDifferencePress>,
}

/// ② の手順 1 の行と、その下の中身を描く。 部品は ① の手順 1 と同じで、題の下に `読み込む…` の行を置き、その下に
/// `original.state` の文かボタンを出し、続けて `original.reference` の文かボタンと、`original.key_difference` の行を出す。
/// 文は小さい文字で、最初に置くものがボタンのときは上に間 `MANUAL_ITEM_GAP` を空ける。 出すものがなければ、何も置かず、
/// 余白も空けない。 `load_enabled` が `false` (閉じる処理の最中) なら、`読み込む…` とキーの差の行のボタンは無効。
pub fn show_original_step(
    ui: &mut egui::Ui,
    step: &GuideStep,
    original: &OriginalStep,
    load_enabled: bool,
) -> OriginalStepPressed {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = step_center(row);
    paint_step_marker(ui, center, step.number, original.done);
    let mut title_ui = title_ui(ui, row, center);
    theme::truncated_label(&mut title_ui, RichText::new(step.title).color(theme::TEXT));

    let load =
        button_row_ui(ui, row, center).add_enabled(load_enabled, egui::Button::new("読み込む…"));
    let load = theme::hints(load, Some(original.load_hint), None).clicked();

    let sentence = match original.state {
        OriginalStepState::RetryingOnCpu { percent } => Some(format!(
            "GPU で分離できなかったため、CPU で分離しています… {percent}%"
        )),
        OriginalStepState::Separating { percent } => {
            Some(format!("ボーカルを分離しています… {percent}%"))
        }
        OriginalStepState::Downloading { percent } => {
            Some(format!("モデルをダウンロードしています… {percent}%"))
        }
        OriginalStepState::Separated => Some("歌声と伴奏に分けました".to_string()),
        OriginalStepState::NoOriginal | OriginalStepState::NotSeparated => None,
    };
    let offers_button = original.state == OriginalStepState::NotSeparated;
    let reference_sentence = match original.reference {
        ReferenceStep::Analyzing { percent } => {
            Some(format!("お手本を音符に分けています… {percent}%"))
        }
        ReferenceStep::Analyzed { notes } => Some(format!("お手本の音符数 {notes}")),
        ReferenceStep::NoVocal | ReferenceStep::NotAnalyzed => None,
    };
    let offers_analysis = original.reference == ReferenceStep::NotAnalyzed;
    let mut separate = false;
    let mut analyze = false;
    let mut key_difference = None;
    if sentence.is_some() || offers_button || original.reference != ReferenceStep::NoVocal {
        if offers_button || (sentence.is_none() && offers_analysis) {
            ui.add_space(MANUAL_ITEM_GAP);
        }
        let top = ui.cursor().top();
        let mut body = status_body_ui(ui, row, center, "guide_original_step");
        if let Some(sentence) = sentence {
            add_small_sentence(&mut body, &sentence);
        }
        if offers_button {
            let button = egui::Button::new("ボーカルを分離する").wrap();
            let button = body.add_enabled(original.separate.enabled(), button);
            separate = theme::hints(button, None, original.separate.reason()).clicked();
        }
        if let Some(sentence) = reference_sentence {
            add_small_sentence(&mut body, &sentence);
        }
        if offers_analysis {
            analyze = notes_button(&mut body, original.analyze);
        }
        key_difference = show_key_difference(&mut body, original.key_difference, load_enabled);
        allocate_status_body(ui, row, top, &body);
    }
    OriginalStepPressed {
        load,
        separate,
        analyze,
        key_difference,
    }
}
