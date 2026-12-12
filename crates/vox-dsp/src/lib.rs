//! 信号処理の部品。 窓関数 (`hann`)、STFT (`Stft`)、FFT による YIN の差分関数 (`YinDifference`)、
//! ストリーム向けのリサンプラー (`StreamResampler`)。
//!
//! 依存は rustfft・realfft・rubato だけ。 ワークスペースのほかのクレートには依存しない。
//! vox-analysis の F0 推定 (pYIN) と、発音検出のスペクトルフラックスと、vox-engine のリサンプラーが使う。

mod resample;
mod stft;
mod window;
mod yin;

pub use resample::{INPUT_BUFFER_FRAMES, ResampleError, StreamResampler};
pub use stft::Stft;
pub use window::hann;
pub use yin::YinDifference;
