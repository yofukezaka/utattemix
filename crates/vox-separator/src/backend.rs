//! GPU の一覧と推論の口。 本物とテストの偽物を差し替える。

use std::path::Path;

use vox_model::SeparationModel;

use crate::adapter::{Adapter, Luid};
use crate::layout::ModelLayout;
use crate::protocol::Failure;

/// モデルを動かす先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Cpu,
    Gpu(Luid),
}

/// GPU の一覧と推論。
pub trait Backend {
    /// 推論に要るものがそろっているか。
    fn check_runtime(&self) -> Result<(), String>;

    /// GPU の一覧。 OS が列挙する順。
    fn adapters(&self) -> Result<Vec<Adapter>, String>;

    /// `model_dir` のモデルを `device` で読み込む。
    fn open(
        &self,
        model: &'static SeparationModel,
        layout: &'static ModelLayout,
        model_dir: &Path,
        device: Device,
    ) -> Result<Box<dyn ModelRunner>, Failure>;
}

/// 読み込んだモデル。
pub trait ModelRunner {
    /// 1 区間の入力のテンソルから、出力のテンソルを作る。
    fn run(&mut self, input: Vec<f32>) -> Result<Vec<f32>, Failure>;
}
