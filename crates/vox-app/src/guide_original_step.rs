//! ガイドの ②-1 「オリジナル音源を読み込む」の状態と描画 (f226 の `### ガイドの ②-1`)。

use eframe::egui::{self, RichText, Sense, vec2};

use vox_core::{Session, Track, TrackRole, has_prepared_original_vocal, separated_tracks};

use crate::availability::Availability;
use crate::guide::{
    GuideStep, MANUAL_ITEM_GAP, STEP_HEIGHT, add_small_sentence, allocate_status_body,
    button_row_ui, paint_step_marker, status_body_ui, step_center, title_ui,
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
    /// 対象の前の結果が 1 本でもある。
    Separated,
    /// 上のどれでもない。 `ボーカルを分離する` を出す。
    NotSeparated,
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
}

/// オリジナル音源がないときの値。
impl Default for OriginalStep {
    fn default() -> Self {
        Self {
            state: OriginalStepState::NoOriginal,
            done: false,
            load_hint: LOAD_HINT,
            separate: Availability::ENABLED,
        }
    }
}

/// `target` (分離の対象) の ②-1 の値を、最後に commit した版で決める。 `waiting` は、対象の分離がモデルか GPU の調べを
/// 待っているか、`supported` は、動いている Windows が分離に対応するか。
pub fn original_step(
    session: &Session,
    target: Option<&Track>,
    waiting: bool,
    supported: bool,
    separate: Availability,
) -> OriginalStep {
    let step = OriginalStep {
        load_hint: if supported {
            LOAD_HINT
        } else {
            LOAD_HINT_UNSUPPORTED
        },
        separate,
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
    let separated = [TrackRole::OriginalVocal, TrackRole::OriginalKaraoke]
        .into_iter()
        .any(|role| !separated_tracks(document, registry, &target.source, role).is_empty());
    let done = status.is_none()
        && !waiting
        && (separated || has_prepared_original_vocal(document, registry));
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
}

/// ② の手順 1 の行と、その下の中身を描く。 部品は ① の手順 1 と同じで、題の下に `読み込む…` の行を置き、その下に
/// `original.state` の文かボタンを出す。 文は小さい文字で、ボタンは上に間 `MANUAL_ITEM_GAP` を空ける。 オリジナル
/// 音源がなければ、何も置かず、余白も空けない。 `load_enabled` が `false` なら、`読み込む…` は無効。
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
    let mut separate = false;
    if sentence.is_some() || offers_button {
        if offers_button {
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
        allocate_status_body(ui, row, top, &body);
    }
    OriginalStepPressed { load, separate }
}
