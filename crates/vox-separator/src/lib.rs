//! ボーカル分離の別プロセス `vox-separator`。
//!
//! 引数を受けて終了コードを返す流れは `run`、引数の読み取りは `cli`、失敗の種類と標準出力の行は
//! `protocol`。 GPU の一覧と推論は `backend` の口の裏に置き、使う GPU の選び方は `adapter`。
//! モデルの前後の音の計算は、レートとチャンネル数の変換と 2 つの出力が `convert`、区間に分けて
//! モデルに通すのが `pipeline`、モデルごとの入出力の形が `layout`。
//! 本物の口は `windows_backend` にまとめ、GPU の一覧は `dxgi`、DLL の読み込みは `runtime_files`、
//! モデルのファイルの確かめは `model_files`、ONNX Runtime の推論は `onnx`。

pub mod adapter;
pub mod backend;
mod cli;
pub mod convert;
mod dxgi;
pub mod layout;
mod model_files;
mod onnx;
pub mod pipeline;
pub mod protocol;
mod run;
mod runtime_files;
mod windows_backend;

pub use run::run;
pub use windows_backend::WindowsBackend;
