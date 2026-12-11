//! 信号処理の部品。 窓関数 (`hann`)、STFT (`Stft`)、FFT による YIN の差分関数 (`YinDifference`)。
//!
//! 依存は rustfft・realfft だけ。 ワークスペースのほかのクレートには依存しない。
//! vox-analysis の F0 推定 (pYIN) と、発音検出のスペクトルフラックスが使う。

mod stft;
mod window;
mod yin;

pub use stft::Stft;
pub use window::hann;
pub use yin::YinDifference;
