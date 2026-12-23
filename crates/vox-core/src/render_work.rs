//! レンダリングのジョブとキャッシュが扱う 3 種の要素 (フレーズ、時間を変えるフレーズ、間) の、キーと作り方。

use std::sync::Arc;

use vox_model::{Phrase, SourceHash, SourceRange, TimeMap};
use vox_render::{
    GapKey, GapRenderInput, PsolaRenderer, PsolaTimeRenderer, RenderKey, SourceKeyed,
    TimeRenderKey, TimeVoiceRenderer, VoiceRenderer, render_gap,
};

/// 要素 1 つの結果のキー。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ElementKey {
    Phrase(RenderKey),
    // 時間を変えた計画を鳴らす処理 (#242 の Task 3) で使う
    #[allow(dead_code)]
    Time(TimeRenderKey),
    // 同上
    #[allow(dead_code)]
    Gap(GapKey),
}

impl SourceKeyed for ElementKey {
    fn source(&self) -> SourceHash {
        match self {
            ElementKey::Phrase(key) => key.source(),
            ElementKey::Time(key) => key.source(),
            ElementKey::Gap(key) => key.source(),
        }
    }
}

/// 1 つの要素を作るのに要る値。 解析のフレームの値とピッチマークは `RenderRequest` が持つ。
#[derive(Clone)]
pub(crate) enum ElementWork {
    /// フレーズ。 `target` は目標のピッチカーブを求める範囲。
    Phrase {
        phrase: Arc<Phrase>,
        target: SourceRange,
    },
    /// 時間を変えるフレーズ。 `targets` はフレーズごとの目標の範囲。
    // 時間を変えた計画を鳴らす処理 (#242 の Task 3) で使う
    #[allow(dead_code)]
    Time {
        phrases: Vec<Arc<Phrase>>,
        targets: Vec<SourceRange>,
        time_map: Arc<TimeMap>,
    },
    /// 間。 間の元音源の範囲 (`GapRenderInput::region`) は、要素の元音源の範囲。
    // 同上
    #[allow(dead_code)]
    Gap { material: Option<SourceRange> },
}

/// 間の音を作る関数 (`render_gap` と同じ形)。
pub(crate) type GapRenderer = dyn Fn(&GapRenderInput<'_>) -> Vec<f32> + Send + Sync;

/// 3 種の要素のレンダラー。
#[derive(Clone)]
pub(crate) struct Renderers {
    pub voice: Arc<dyn VoiceRenderer>,
    pub time: Arc<dyn TimeVoiceRenderer>,
    pub gap: Arc<GapRenderer>,
}

impl Default for Renderers {
    fn default() -> Renderers {
        Renderers {
            voice: Arc::new(PsolaRenderer),
            time: Arc::new(PsolaTimeRenderer),
            gap: Arc::new(render_gap),
        }
    }
}
