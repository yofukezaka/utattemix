//! 信号処理の部品。 窓関数 (`hann`)、STFT (`Stft`)、FFT による YIN の差分関数 (`YinDifference`)、
//! ストリーム向けのリサンプラー (`StreamResampler`)、PSOLA の部品 (`psola_shift`)、
//! 音高と長さを 1 回で変える PSOLA (`psola_stretch`)、間を削る・繰り返す部品 (`gap_shrink`・`gap_extend`)、
//! 長い実数列の振幅スペクトル (`real_magnitudes`)、
//! 複素数の STFT と逆変換 (`ComplexStft`・`reflect_pad`・`reflected_sample`)、
//! 書き出しの左右の平均・最大・下げる量・整数化とディザ (`mix_to_mono`・`PeakMeter`・`Attenuation`・`Quantizer`)、
//! 区切った相互相関 (`whitened_cross_correlation`)。
//!
//! 依存は rustfft・realfft・rubato だけ。 ワークスペースのほかのクレートには依存しない。
//! vox-analysis の F0 推定 (pYIN) と、発音検出のスペクトルフラックスと、カラオケのテンポの判定と、
//! vox-engine のリサンプラーが使う。 書き出しの計算は、vox-core の書き出しが使うためのもの。
//! 複素数の STFT は、ボーカル分離の前後の変換に使う。 相互相関は、
//! vox-analysis が別に用意したボーカルの位置を求めるためのもの。

mod complex_stft;
mod correlation;
mod export;
mod gap;
mod psola;
mod random;
mod resample;
mod spectrum;
mod stft;
mod stretch;
mod window;
mod yin;

pub use complex_stft::{Complex32, ComplexStft, reflect_pad, reflected_sample};
pub use correlation::{CorrelationBand, CrossCorrelation, whitened_cross_correlation};
pub use export::{Attenuation, IntDepth, PeakMeter, Quantizer, mix_to_mono};
pub use gap::{gap_extend, gap_shrink};
pub use psola::{psola_shift, psola_shift_with_span};
pub use resample::{INPUT_BUFFER_FRAMES, RESAMPLER_INPUT_LIMIT, ResampleError, StreamResampler};
pub use spectrum::real_magnitudes;
pub use stft::Stft;
pub use stretch::{StretchInput, StretchOutput, psola_stretch};
pub use window::{hann, hann_periodic};
pub use yin::YinDifference;
