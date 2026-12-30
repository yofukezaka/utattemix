//! 保存した選択と GPU の調べの結果から、使う分離のモデルと動かす先を決める。

use vox_model::SeparationModel;

use crate::vocal_separator::{GpuAdapter, SeparationDevice};

/// GPU の調べの状態。 調べる前も `Probing`。 調べの失敗は `Known(None)`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum GpuState {
    #[default]
    Probing,
    Known(Option<GpuAdapter>),
}

/// 今使うモデルと、動かす先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveModel {
    pub model: &'static SeparationModel,
    pub device: SeparationDevice,
}

/// モデルを選べるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelUsability {
    Usable,
    Probing,
    NoUsableGpu,
}

/// CPU でも動くモデルはいつも `Usable`。
pub fn model_usability(model: &SeparationModel, gpu: &GpuState) -> ModelUsability {
    if model.runs_on_cpu {
        return ModelUsability::Usable;
    }
    match gpu {
        GpuState::Probing => ModelUsability::Probing,
        GpuState::Known(adapter) if has_sufficient_gpu(model, adapter.as_ref()) => {
            ModelUsability::Usable
        }
        GpuState::Known(_) => ModelUsability::NoUsableGpu,
    }
}

/// `adapter` が `model` に使える GPU か。
fn has_sufficient_gpu(model: &SeparationModel, adapter: Option<&GpuAdapter>) -> bool {
    adapter.is_some_and(|adapter| model.gpu_is_sufficient(adapter.dedicated_bytes))
}

/// 保存した値 `saved` のモデル。 一覧にない値は、一覧の先頭。
pub(crate) fn saved_model(
    models: &'static [SeparationModel],
    saved: &str,
) -> &'static SeparationModel {
    models
        .iter()
        .find(|model| model.setting_name == saved)
        .unwrap_or(&models[0])
}

/// ラジオボタンの印が付くモデル。 保存した選択が `NoUsableGpu` なら、一覧で最初の、CPU で動くモデル。
pub fn shown_model(
    models: &'static [SeparationModel],
    saved: &str,
    gpu: &GpuState,
) -> &'static SeparationModel {
    let selected = saved_model(models, saved);
    if model_usability(selected, gpu) != ModelUsability::NoUsableGpu {
        return selected;
    }
    models
        .iter()
        .find(|model| model.runs_on_cpu)
        .unwrap_or(selected)
}

/// 今使うモデル。 調べ終わるまで `None`。
pub fn active_model(
    models: &'static [SeparationModel],
    saved: &str,
    gpu: &GpuState,
) -> Option<ActiveModel> {
    let GpuState::Known(adapter) = gpu else {
        return None;
    };
    let model = shown_model(models, saved, gpu);
    let device = if has_sufficient_gpu(model, adapter.as_ref()) {
        SeparationDevice::Gpu
    } else {
        SeparationDevice::Cpu
    };
    Some(ActiveModel { model, device })
}
