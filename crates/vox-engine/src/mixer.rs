//! ミキサー。全トラックのセグメントを足し合わせる。

use crate::resample::ResamplerBank;
use crate::snapshot::{TrackInput, TrackPlayback};
use vox_dsp::ResampleError;

/// 全トラックを足し合わせる。出力は 2 チャンネルのインターリーブ。
///
/// 各トラックには、開始位置補正とフェード (リサンプルの前。 トラックのサンプルレートのサンプルに当てる)
/// と、音量・パン・ミュート・ソロの係数 (リサンプルの後。 出力のサンプルレート) を当てる。
/// トラックのサンプルレートが出力と同じトラックは、セグメントのサンプルを足す。レートが違う
/// トラックは、`ResamplerBank` のリサンプラーを通した値を足す。既定の係数 (`TrackMix::UNITY`) では、
/// 設定を持たないときと同じ出力になる。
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
        let Some(input) = TrackInput::of(track) else {
            return Ok(());
        };
        // 出力のレートとトラックのレートが同じなので、出力のフレームがそのまま出力時刻のフレーム。
        let end = track.end_frame(self.output_rate);
        if from >= end {
            return Ok(());
        }
        let frames = ((out.len() / 2) as u64).min(end - from) as usize;
        let (left_gain, right_gain) = (track.mix.left_gain, track.mix.right_gain);
        for (index, frame) in out
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .take(frames)
            .enumerate()
        {
            // 開始位置補正の前と、トラックの終端の後ろは足さない。
            let Some(sample) = input.index_at(from + index as u64) else {
                continue;
            };
            let (left, right) = input.frame_at(sample);
            frame[0] += left * left_gain;
            frame[1] += right * right_gain;
        }
        Ok(())
    }
}
