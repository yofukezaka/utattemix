//! テスト専用の部品。 合成信号 (`signal`)、打楽器と和音の伴奏 (`accompaniment`)、フォルマントを持つ母音 (`formant`)、WAV のバイト列の組み立て (`wav`)、一時フォルダ (`temp`)。
//!
//! このクレートはワークスペースのほかのクレートにも外部のクレートにも依存しない。
//! 使うクレートは `[dev-dependencies]` にだけ入れる (`[dependencies]` に入れない)。

mod accompaniment;
mod formant;
mod signal;
mod temp;
mod wav;

pub use accompaniment::{Accompaniment, AccompanimentSpec, HatDivision, TempoSpan, accompaniment};
pub use formant::{FormantVoice, formant_envelope_db, formant_voice};
pub use signal::{
    SynthNote, TwoPeakWave, glide, glide_cents, harmonic, noise, note_sequence, pulse_train,
    silence, sine, sine_pcm16, sine_with_phase, two_peak_wave, vibrato, vibrato_cents, voice,
};
pub use temp::TempDir;
pub use wav::{wav_f32, wav_pcm16, wav_pcm24};
