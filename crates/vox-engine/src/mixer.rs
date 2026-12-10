//! ミキサー。全トラックのセグメントを足し合わせる。

use crate::resample::{ResampleError, ResamplerBank};
use crate::snapshot::TrackPlayback;

/// 全トラックを等倍で足し合わせる。出力は 2 チャンネルのインターリーブ。
///
/// トラックのサンプルレートが出力と同じトラックは、セグメントのサンプルをそのまま足す。レートが違う
/// トラックは、`ResamplerBank` のリサンプラーを通した値を足す。
pub struct Mixer {
    output_rate: u32,
}

impl Mixer {
    pub fn new(output_rate: u32) -> Self {
        Self { output_rate }
    }

    /// 出力のフレーム番号 `from` から `out.len() / 2` フレームを `out` に書く。
    /// リサンプラーに必要な入力が入力のバッファに収まらなければ `Err` (`out` の内容は使えない)。
    pub(crate) fn mix(
        &mut self,
        bank: &mut ResamplerBank,
        tracks: &[TrackPlayback],
        from: u64,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        // 足し合わせの初期値は -0.0。-0.0 + x は x とビット単位で一致する。
        out.fill(-0.0);
        for track in tracks {
            self.add_track(bank, track, from, out)?;
        }
        Ok(())
    }

    /// 1 トラック分を足す。切り詰めない。
    fn add_track(
        &mut self,
        bank: &mut ResamplerBank,
        track: &TrackPlayback,
        from: u64,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        let segment = &*track.segment;
        // リサンプルが要るトラック (レートが違うトラック) は、リサンプラーを通す。
        if segment.sample_rate() != self.output_rate {
            return bank.mix_track(track, from, out);
        }
        let channels = usize::from(segment.channels());
        if channels == 0 || channels > 2 {
            return Ok(());
        }
        let samples = segment.interleaved();
        let readable_frames = (samples.len() / channels) as u64;
        let end = track.end_frame(self.output_rate).min(readable_frames);
        if from >= end {
            return Ok(());
        }
        let frames = ((out.len() / 2) as u64).min(end - from) as usize;
        let first = from as usize;
        for (index, frame) in out
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .take(frames)
            .enumerate()
        {
            let base = (first + index) * channels;
            let left = samples[base];
            let right = if channels == 2 {
                samples[base + 1]
            } else {
                left
            };
            frame[0] += left;
            frame[1] += right;
        }
        Ok(())
    }
}
