//! 曲をボーカルとカラオケに分ける口。 本物は別のプロセスで動かす (`ProcessSeparator`)。 テストは偽物を差し込む。

use std::path::Path;

use vox_analysis::AnalysisProgress;
use vox_model::{SeparationModel, SourceHash};

/// 分離で使う GPU。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuAdapter {
    pub name: String,
    pub dedicated_bytes: u64,
}

/// モデルを動かす先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeparationDevice {
    Gpu,
    Cpu,
}

/// 1 回の分離の内容。
#[derive(Debug, Clone, Copy)]
pub struct SeparationRequest<'a> {
    /// 読み込み済みの原曲。 交互に並べた列。
    pub samples: &'a [f32],
    pub sample_rate: u32,
    pub channels: u16,
    /// 原曲の音源のハッシュ。 出力の WAV に入る。
    pub origin: SourceHash,
    pub model: &'static SeparationModel,
    pub model_dir: &'a Path,
    pub device: SeparationDevice,
    /// `samples` を書き出す一時ファイル。 消すのは呼ぶ側。
    pub input: &'a Path,
    pub vocals: &'a Path,
    pub instrumental: &'a Path,
}

/// 調べと分離の失敗。 `Cancelled` のほかの意味は design doc の `### 契約: vox-separator`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeparationError {
    Cancelled,
    /// 実行ファイルか、実行に要る DLL がない。
    ProgramMissing,
    Usage,
    Model,
    Gpu,
    Input,
    Output,
    Other,
}

/// GPU の調べと分離。 どちらも終わるまで戻らないので、裏のスレッドで呼ぶ。
pub trait VocalSeparator: Send + Sync {
    /// 使う GPU を調べる。 進み具合は報告せず、キャンセルだけを見る。
    fn probe(&self, progress: &dyn AnalysisProgress)
    -> Result<Option<GpuAdapter>, SeparationError>;

    /// 分離して、`vocals` と `instrumental` の WAV を書く。
    fn separate(
        &self,
        request: &SeparationRequest<'_>,
        progress: &dyn AnalysisProgress,
    ) -> Result<(), SeparationError>;
}
