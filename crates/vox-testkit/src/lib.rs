//! テスト専用の部品。 合成信号 (`signal`)、WAV のバイト列の組み立て (`wav`)、一時フォルダ (`temp`)。
//!
//! このクレートはワークスペースのほかのクレートにも外部のクレートにも依存しない。
//! 使うクレートは `[dev-dependencies]` にだけ入れる (`[dependencies]` に入れない)。

mod signal;
mod temp;
mod wav;

pub use signal::{
    glide, glide_cents, harmonic, noise, pulse_train, silence, sine, sine_pcm16, sine_with_phase,
    vibrato, vibrato_cents,
};
pub use temp::TempDir;
pub use wav::{wav_f32, wav_pcm16, wav_pcm24};
