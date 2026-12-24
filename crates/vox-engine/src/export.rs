//! 書き出し用のミックスの口。 再生と同じ `Mixer::mix` (切り替えなし) と `ResamplerBank` を、オーディオコールバックの
//! 外で動かす。 混ぜる式とリサンプルは、ここに別に書かない。 メモリの確保をし、再生中のエンジンの状態には触れない。

use std::ops::Range;
use std::sync::Arc;

use crate::mixer::Mixer;
use crate::resample::{
    MAX_RESAMPLER_TRACKS, Resampler, ResamplerBank, ResamplerDelivery, needs_resampler,
};
use crate::snapshot::{CompareRoute, StreamLayer, TrackPlayback};

/// 1 回に混ぜるフレーム数の上限。
pub(crate) const EXPORT_BLOCK_FRAMES: usize = 4096;

/// 書き出しのミックスを作れない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMixError {
    /// リサンプルするトラックが `MAX_RESAMPLER_TRACKS` (256) 本を超える。
    TooManyTracks,
    /// リサンプルの処理が失敗した。
    Resample,
}

/// 1 区切りの結果。
#[derive(Debug, PartialEq)]
pub enum ExportBlock<'a> {
    /// 範囲の前を作って捨てた (リサンプラーの状態を曲の頭からそろえるため)。
    Skipped,
    /// 範囲の中の音。 2 チャンネルのインターリーブで、1 フレーム以上 `EXPORT_BLOCK_FRAMES` フレーム以下。
    Audio(&'a [f32]),
}

/// トラックの列を混ぜて、範囲の音を区切りごとに作る。
pub struct ExportMixer {
    tracks: Arc<[TrackPlayback]>,
    mixer: Mixer,
    bank: ResamplerBank,
    /// 1 区切り分の出力 (2 チャンネルのインターリーブ)。
    buffer: Vec<f32>,
    /// 書き出す範囲 (出力のフレーム番号)。 空の範囲は `0..0` にする。
    range: Range<u64>,
    /// 次に混ぜる出力のフレーム番号。
    position: u64,
    /// 混ぜ始める出力のフレーム番号。
    start: u64,
    /// 0 にした、有限でないサンプルの数 (範囲の中だけ)。
    non_finite: u64,
    /// リサンプルの処理が失敗した。
    failed: bool,
}

impl ExportMixer {
    /// `tracks` をすべて混ぜる口を作る (音が出るトラックの判定は呼び出し側が行う)。 `range` は、書き出しのレート
    /// `output_rate` の出力のフレーム番号で、曲の終わりで切るのは呼び出し側 (終わりの後ろは無音になる)。
    ///
    /// 比較の音は混ぜないので、どのトラックも `compare` は `Off`、`uncorrected` は `None` を前提にする。
    ///
    /// レートが `output_rate` と違うトラックが 1 本でもあれば、位置 0 から混ぜて範囲の前を捨てる。
    /// リサンプラーの状態を曲の頭からそろえ、全体を作ったときの同じ部分とビット単位で同じにするためである。
    pub fn new(
        tracks: Arc<[TrackPlayback]>,
        output_rate: u32,
        range: Range<u64>,
    ) -> Result<ExportMixer, ExportMixError> {
        debug_assert!(
            tracks
                .iter()
                .all(|track| track.compare == CompareRoute::Off && track.uncorrected.is_none()),
            "the export does not mix the comparison sound"
        );
        let resampled = tracks
            .iter()
            .filter(|track| needs_resampler(track, output_rate))
            .count();
        check_resampled_count(resampled)?;
        let mut bank = ResamplerBank::new(output_rate);
        // 予備は渡さない。 頭から続きの位置を混ぜるだけで、位置が飛ばない。
        for track in tracks
            .iter()
            .filter(|track| needs_resampler(track, output_rate))
        {
            bank.deliver(ResamplerDelivery {
                track: track.track,
                layer: StreamLayer::Corrected,
                input_version: track.input_version,
                track_rate: track.sample_rate(),
                output_rate,
                active: Some(Box::new(Resampler::new(
                    track.sample_rate(),
                    output_rate,
                    track.channels(),
                ))),
                spare: None,
            });
        }
        bank.adopt(&tracks, &[]);
        let range = if range.is_empty() { 0..0 } else { range };
        let start = if resampled > 0 { 0 } else { range.start };
        Ok(ExportMixer {
            tracks,
            mixer: Mixer::new(output_rate),
            bank,
            buffer: vec![0.0; EXPORT_BLOCK_FRAMES * 2],
            range,
            position: start,
            start,
            non_finite: 0,
            failed: false,
        })
    }

    /// 次の区切り。 範囲の終わりまで作ったら `None`。
    pub fn next_block(&mut self) -> Result<Option<ExportBlock<'_>>, ExportMixError> {
        if self.failed {
            return Err(ExportMixError::Resample);
        }
        if self.position >= self.range.end {
            return Ok(None);
        }
        // 区切りは範囲の始まりで必ず切る (1 つの区切りは、捨てる分か、範囲の中かのどちらか)。
        let skipping = self.position < self.range.start;
        let boundary = if skipping {
            self.range.start
        } else {
            self.range.end
        };
        let frames = (boundary - self.position).min(EXPORT_BLOCK_FRAMES as u64) as usize;
        let out = &mut self.buffer[..frames * 2];
        if self
            .mixer
            .mix(&mut self.bank, &self.tracks, None, self.position, out)
            .is_err()
        {
            self.failed = true;
            return Err(ExportMixError::Resample);
        }
        self.position += frames as u64;
        if skipping {
            return Ok(Some(ExportBlock::Skipped));
        }
        // 切り詰めない。 有限でない値だけを 0 にする。
        for sample in out.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
                self.non_finite += 1;
            }
        }
        Ok(Some(ExportBlock::Audio(out)))
    }

    /// (済んだフレーム数, 全体のフレーム数)。 捨てる分も数える。
    pub fn progress(&self) -> (u64, u64) {
        (self.position - self.start, self.range.end - self.start)
    }

    /// 0 にした、有限でないサンプルの数 (範囲の中だけ)。
    pub fn non_finite_samples(&self) -> u64 {
        self.non_finite
    }
}

/// リサンプルするトラックの本数 `count` が、リサンプラーの置き場に収まるか。
/// 超える分は `ResamplerBank` が黙って鳴らさないので、リサンプラーを作る前に断る。
fn check_resampled_count(count: usize) -> Result<(), ExportMixError> {
    if count > MAX_RESAMPLER_TRACKS {
        return Err(ExportMixError::TooManyTracks);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use vox_model::{FrameCount, FrameOffset};

    use super::*;
    use crate::snapshot::{TrackMix, track_end_frame};
    use crate::test_support::{argmax_abs, impulses, left, track, with_mix};

    /// `frames` フレーム × `channels` チャンネルの、0.0 でない波。 `step` はサンプルごとの位相の進み。
    fn wave(frames: usize, channels: usize, step: f32) -> Vec<f32> {
        (0..frames * channels)
            .map(|index| 0.4 * (index as f32 * step).sin() + 0.05)
            .collect()
    }

    fn offset_mix(offset: i64) -> TrackMix {
        TrackMix {
            offset: FrameOffset(offset),
            ..TrackMix::UNITY
        }
    }

    fn export_mixer(tracks: &[TrackPlayback], rate: u32, range: Range<u64>) -> ExportMixer {
        ExportMixer::new(tracks.to_vec().into(), rate, range).expect("the tracks can be mixed")
    }

    /// 範囲の終わりまで作り、`Audio` の中身をつないで返す。
    fn collect(mixer: &mut ExportMixer) -> Vec<f32> {
        let mut out = Vec::new();
        while let Some(block) = mixer.next_block().expect("the mix does not fail") {
            if let ExportBlock::Audio(audio) = block {
                out.extend_from_slice(audio);
            }
        }
        out
    }

    fn render(tracks: &[TrackPlayback], rate: u32, range: Range<u64>) -> Vec<f32> {
        collect(&mut export_mixer(tracks, rate, range))
    }

    /// 長さが違えば短い方の長さ、そうでなければ最初にビットが違うサンプルの番号。 同じなら `None`。
    fn first_difference(actual: &[f32], expected: &[f32]) -> Option<usize> {
        actual
            .iter()
            .zip(expected)
            .position(|(a, b)| a.to_bits() != b.to_bits())
            .or_else(|| (actual.len() != expected.len()).then(|| actual.len().min(expected.len())))
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    /// 書き出しの口を通さず、`Mixer` と `ResamplerBank` を 1 回 `chunk` フレームで直接呼んで、先頭の `total`
    /// フレームを作る。
    fn mix_directly(tracks: &[TrackPlayback], rate: u32, total: usize, chunk: usize) -> Vec<f32> {
        let mut mixer = Mixer::new(rate);
        let mut bank = ResamplerBank::new(rate);
        for track in tracks.iter().filter(|track| track.sample_rate() != rate) {
            bank.deliver(ResamplerDelivery {
                track: track.track,
                layer: StreamLayer::Corrected,
                input_version: track.input_version,
                track_rate: track.sample_rate(),
                output_rate: rate,
                active: Some(Box::new(Resampler::new(
                    track.sample_rate(),
                    rate,
                    track.channels(),
                ))),
                spare: None,
            });
        }
        bank.adopt(tracks, &[]);
        let mut out = vec![0.0_f32; total * 2];
        for (index, block) in out.chunks_mut(chunk * 2).enumerate() {
            mixer
                .mix(&mut bank, tracks, None, (index * chunk) as u64, block)
                .expect("the input fits the input buffer");
        }
        out
    }

    /// 44100 Hz (ステレオ) と 48000 Hz (モノラル) の、どちらも 20000 フレームの 2 トラック。
    /// 48000 で作ると、終端は 21769 フレーム。
    fn two_rate_tracks() -> Vec<TrackPlayback> {
        vec![
            track(1, wave(20_000, 2, 0.031), 2, 44_100),
            with_mix(
                track(2, wave(20_000, 1, 0.017), 1, 48_000),
                TrackMix {
                    left_gain: 0.5,
                    right_gain: 0.25,
                    fade_in: FrameCount(100),
                    fade_out: FrameCount(100),
                    offset: FrameOffset(0),
                },
            ),
        ]
    }

    #[test]
    fn same_rate_tracks_are_mixed_without_resampling() {
        let tracks = [track(1, vec![0.1, -0.2, 0.3, 1.5], 1, 48_000)];
        let mut mixer = export_mixer(&tracks, 48_000, 0..4);
        let out = collect(&mut mixer);
        assert_eq!(
            bits(&out),
            bits(&[0.1, 0.1, -0.2, -0.2, 0.3, 0.3, 1.5, 1.5])
        );
        assert_eq!(mixer.bank.active_count(), 0);

        // レートの違うトラックを加えると、そのトラックだけがリサンプラーを持つ。
        let tracks = [tracks[0].clone(), track(2, vec![0.5; 100], 1, 44_100)];
        let mixer = export_mixer(&tracks, 48_000, 0..4);
        assert_eq!(mixer.bank.active_count(), 1);
    }

    #[test]
    fn m1_the_block_width_does_not_change_the_mix() {
        let tracks = two_rate_tracks();
        let actual = render(&tracks, 48_000, 0..21_769);
        assert_eq!(actual.len(), 21_769 * 2);
        for chunk in [1, 319, 320, 321] {
            let expected = mix_directly(&tracks, 48_000, 21_769, chunk);
            assert_eq!(first_difference(&actual, &expected), None, "chunk {chunk}");
        }
    }

    #[test]
    fn m5_the_length_follows_the_output_rate() {
        for (offset, rate, expected) in [
            (0, 48_000, 48_000),
            (0, 96_000, 96_000),
            (0, 22_050, 22_050),
            (4_410, 48_000, 52_800),
            (-44_100, 48_000, 0),
            (-44_101, 48_000, 0),
        ] {
            assert_eq!(
                track_end_frame(FrameCount(44_100), FrameOffset(offset), 44_100, rate),
                expected,
                "offset {offset}, rate {rate}"
            );
        }
    }

    #[test]
    fn m5_tracks_of_different_rates_stay_aligned() {
        // どちらも 0.5 秒の位置に山がある。
        for (rate, peak) in [(44_100, 22_050), (48_000, 24_000)] {
            let tracks = [track(1, impulses(rate as usize, &[peak]), 1, rate)];
            let out = render(&tracks, 96_000, 0..96_000);
            assert_eq!(out.len(), 96_000 * 2, "rate {rate}");
            let at = argmax_abs(&left(&out));
            assert!((47_999..=48_001).contains(&at), "rate {rate}: peak at {at}");
        }
    }

    #[test]
    fn m6_a_range_equals_the_same_part_of_the_whole() {
        let same_rate = vec![
            track(1, wave(20_000, 2, 0.031), 2, 48_000),
            track(2, wave(20_000, 1, 0.017), 1, 48_000),
        ];
        for (tracks, end) in [(two_rate_tracks(), 21_769_u64), (same_rate, 20_000)] {
            let whole = render(&tracks, 48_000, 0..end);
            assert_eq!(whole.len(), end as usize * 2);
            for range in [
                0..1,
                1..2,
                4_095..4_097,
                4_096..8_192,
                5_000..12_345,
                end - 1..end,
            ] {
                let part = render(&tracks, 48_000, range.clone());
                let expected = &whole[range.start as usize * 2..range.end as usize * 2];
                assert_eq!(
                    first_difference(&part, expected),
                    None,
                    "{range:?} of {end}"
                );
            }
        }
    }

    #[test]
    fn m6_an_empty_range_has_no_blocks() {
        for rate in [48_000, 44_100] {
            let tracks = [track(1, vec![0.5; 100], 1, rate)];
            let mut mixer = export_mixer(&tracks, 48_000, 5..5);
            assert_eq!(mixer.progress(), (0, 0), "rate {rate}");
            assert_eq!(mixer.next_block(), Ok(None), "rate {rate}");
            assert_eq!(mixer.progress(), (0, 0), "rate {rate}");
        }
    }

    #[test]
    fn m6_a_silent_range_is_silent() {
        for rate in [48_000, 44_100] {
            let tracks = [with_mix(
                track(1, vec![0.5; 1_000], 1, rate),
                offset_mix(10_000),
            )];
            let out = render(&tracks, 48_000, 0..5_000);
            assert_eq!(out.len(), 5_000 * 2, "rate {rate}");
            assert!(out.iter().all(|sample| *sample == 0.0), "rate {rate}");
        }
    }

    #[test]
    fn blocks_cover_the_range_in_order() {
        let tracks = [track(1, wave(20_000, 1, 0.017), 1, 44_100)];
        let mut mixer = export_mixer(&tracks, 48_000, 5_000..14_000);
        // (`Audio` のフレーム数 (`Skipped` は `None`), その区切りの後の `progress`)
        let mut blocks = Vec::new();
        while let Some(block) = mixer.next_block().expect("the mix does not fail") {
            let frames = match block {
                ExportBlock::Skipped => None,
                ExportBlock::Audio(audio) => Some(audio.len() / 2),
            };
            blocks.push((frames, mixer.progress()));
        }
        assert_eq!(
            blocks,
            [
                (None, (4_096, 14_000)),
                (None, (5_000, 14_000)),
                (Some(4_096), (9_096, 14_000)),
                (Some(4_096), (13_192, 14_000)),
                (Some(808), (14_000, 14_000)),
            ]
        );
        assert_eq!(mixer.next_block(), Ok(None));
        assert_eq!(mixer.progress(), (14_000, 14_000));
    }

    #[test]
    fn same_rate_tracks_start_at_the_range() {
        let tracks = [track(1, wave(20_000, 1, 0.017), 1, 48_000)];
        let mut mixer = export_mixer(&tracks, 48_000, 5_000..14_000);
        assert_eq!(mixer.progress(), (0, 9_000));
        let first = mixer.next_block().expect("the mix does not fail");
        assert!(matches!(first, Some(ExportBlock::Audio(audio)) if audio.len() == 4_096 * 2));
        assert_eq!(mixer.progress(), (4_096, 9_000));
    }

    #[test]
    fn uncovered_frames_stay_negative_zero() {
        let tracks = [track(1, vec![0.5], 1, 48_000)];
        let out = render(&tracks, 48_000, 0..3);
        assert_eq!(bits(&out), bits(&[0.5, 0.5, -0.0, -0.0, -0.0, -0.0]));
    }

    #[test]
    fn m10_non_finite_values_become_zero() {
        let samples = vec![0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2.0];
        let tracks = [track(1, samples, 1, 48_000)];
        let mut mixer = export_mixer(&tracks, 48_000, 0..5);
        let out = collect(&mut mixer);
        assert_eq!(
            bits(&out),
            bits(&[0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 2.0])
        );
        assert_eq!(mixer.non_finite_samples(), 6);
    }

    #[test]
    fn non_finite_values_before_the_range_are_not_counted() {
        // レートの違うトラックがあるので、位置 0 から混ぜて、範囲の前を捨てる。
        let tracks = [
            track(1, vec![f32::NAN, 0.5, f32::NAN], 1, 48_000),
            track(2, vec![0.0; 10], 1, 44_100),
        ];
        let mut mixer = export_mixer(&tracks, 48_000, 1..3);
        let out = collect(&mut mixer);
        assert_eq!(out.len(), 4);
        assert_eq!(mixer.non_finite_samples(), 2);
    }

    #[test]
    fn too_many_resampled_tracks_are_refused() {
        // 256 本ちょうどのリサンプラーは、入力のバッファだけでモノラルでも約 0.8 GB になるので、境界は本数の判定だけで
        // 確かめる。
        assert_eq!(check_resampled_count(256), Ok(()));
        assert_eq!(
            check_resampled_count(257),
            Err(ExportMixError::TooManyTracks)
        );
        let tracks = |rate| -> Arc<[TrackPlayback]> {
            (0..257)
                .map(|id| track(id, vec![0.5; 4], 1, rate))
                .collect()
        };
        assert_eq!(
            ExportMixer::new(tracks(44_100), 48_000, 0..4).err(),
            Some(ExportMixError::TooManyTracks)
        );
        assert_eq!(ExportMixer::new(tracks(48_000), 48_000, 0..4).err(), None);
    }

    #[test]
    fn a_resample_failure_is_reported_again() {
        // 出力の 200 倍のレートでは、4096 フレームを作る入力が入力のバッファに収まらない。
        let tracks = [with_mix(
            track(1, vec![0.5; 100], 1, 1_600_000),
            offset_mix(900_000),
        )];
        let mut mixer = export_mixer(&tracks, 8_000, 0..4_096);
        assert_eq!(mixer.next_block(), Err(ExportMixError::Resample));
        assert_eq!(mixer.next_block(), Err(ExportMixError::Resample));
    }

    #[test]
    fn a_track_that_ends_before_the_song_is_silent() {
        // (残るトラックのレート, 曲の頭より前で終わるトラックのレート, 曲の終わり)
        for (rate, early_rate, end) in [
            (48_000, 48_000, 2_000_u64),
            (48_000, 44_100, 2_000),
            (44_100, 44_100, 2_177),
        ] {
            let other = track(1, wave(2_000, 1, 0.017), 1, rate);
            let early = with_mix(track(2, vec![0.9; 100], 1, early_rate), offset_mix(-200));
            let alone = render(std::slice::from_ref(&other), 48_000, 0..end);
            assert_eq!(alone.len(), end as usize * 2, "{rate} {early_rate}");
            let both = render(&[early, other], 48_000, 0..end);
            assert_eq!(first_difference(&both, &alone), None, "{rate} {early_rate}");
        }
    }
}
