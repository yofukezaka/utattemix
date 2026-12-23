//! 書き出しの設定、書き出さない場合の判定、書き出す内容の決定 (f146)。 どの口も、最後に確定した版を見る。

use std::ops::Range;
use std::path::PathBuf;

use vox_dsp::IntDepth;
use vox_engine::{MAX_RESAMPLER_TRACKS, track_end_frame};
use vox_io::{WavFormat, WavSpec};
use vox_model::{Seconds, Track, TrackId};

use crate::audible::audible_in;
use crate::audio_settings::{RateChoice, cover_vocal_rate};
use crate::export_audio::{ExportContent, MissingExportSources, frames_in};
use crate::session::Session;

/// 書き出すファイルのサンプルの形式。 32 bit float ではディザを使わないので、持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Int16 { dither: bool },
    Int24 { dither: bool },
    Float32,
}

impl ExportFormat {
    fn wav_format(self) -> WavFormat {
        match self {
            ExportFormat::Int16 { .. } => WavFormat::Int16,
            ExportFormat::Int24 { .. } => WavFormat::Int24,
            ExportFormat::Float32 => WavFormat::Float32,
        }
    }

    /// 整数の形式なら、ビット深度と、ディザを使うか。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "書き出しのジョブ (Task 4) が整数化に使う")
    )]
    pub(crate) fn int_depth(self) -> Option<(IntDepth, bool)> {
        match self {
            ExportFormat::Int16 { dither } => Some((IntDepth::Bits16, dither)),
            ExportFormat::Int24 { dither } => Some((IntDepth::Bits24, dither)),
            ExportFormat::Float32 => None,
        }
    }

    fn bytes_per_sample(self) -> u32 {
        match self {
            ExportFormat::Int16 { .. } => 2,
            ExportFormat::Int24 { .. } => 3,
            ExportFormat::Float32 => 4,
        }
    }
}

/// 書き出すファイルのチャンネル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportChannels {
    Mono,
    Stereo,
}

impl ExportChannels {
    fn count(self) -> u16 {
        match self {
            ExportChannels::Mono => 1,
            ExportChannels::Stereo => 2,
        }
    }
}

/// 書き出しの設定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportSettings {
    pub rate: RateChoice,
    pub format: ExportFormat,
    pub channels: ExportChannels,
}

/// 書き出さない理由。 調べる順に並べる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportRefusal {
    AlreadyRunning,
    NoAudibleTrack,
    MissingSources(Vec<TrackId>),
    TooManyTracks,
    EmptyRange,
    TooLarge,
}

/// 「ボーカル音源に合わせる」のレートを、何に合わせたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportRateSource {
    CoverVocal,
    FirstAudible,
}

/// 「ボーカル音源に合わせる」のレート。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportMatchRate {
    pub rate: u32,
    pub source: ExportRateSource,
}

/// 決めた内容。 `Clone` にしない。
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "書き出しのジョブ (Task 4) が中身を読む")
)]
pub struct PreparedExport {
    pub(crate) content: ExportContent,
    /// 書き出すファイルの内容。 レートと、フレームの数を持つ。
    pub(crate) spec: WavSpec,
    /// 書き出す範囲の始まり (`spec.sample_rate` のフレーム番号)。
    pub(crate) start: u64,
    pub(crate) format: ExportFormat,
    /// 内容を決めた時点で登録されていた、すべての音源の場所 (参照切れを含む)。
    pub(crate) sources: Vec<PathBuf>,
}

impl PreparedExport {
    /// `ExportAudio::mix` に渡す、レートと、そのレートでのフレームの範囲。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "書き出しのジョブ (Task 4) が混ぜる口を作る")
    )]
    pub(crate) fn span(&self) -> (u32, Range<u64>) {
        (
            self.spec.sample_rate,
            self.start..self.start + self.spec.frames,
        )
    }
}

impl Session {
    /// 「ボーカル音源に合わせる」のレートと、何に合わせたか。 並びの最初の歌ってみたボーカルの音源のレートで
    /// (ミュートも参照切れも見ない)、なければ、音が出るトラックのうち並びの最初の音源のレート。 どちらもなければ `None`。
    pub fn export_match_rate(&self) -> Option<ExportMatchRate> {
        let tracks = self.committed_document().tracks();
        let rate_of = |track: &Track| {
            self.registry()
                .get(&track.source)
                .map(|source| source.sample_rate)
        };
        let cover = cover_vocal_rate(
            tracks
                .iter()
                .filter_map(|track| Some((track.role, rate_of(track)?))),
        );
        if let Some(rate) = cover {
            return Some(ExportMatchRate {
                rate,
                source: ExportRateSource::CoverVocal,
            });
        }
        let audible = audible_in(tracks);
        tracks
            .iter()
            .filter(|track| audible(track))
            .find_map(|track| rate_of(track))
            .map(|rate| ExportMatchRate {
                rate,
                source: ExportRateSource::FirstAudible,
            })
    }

    /// 書き出さない理由。 書き出せるなら `None`。 内容を写し取らず、ファイルも調べないので、画面が描くたびに呼べる。
    pub fn export_refusal(
        &self,
        settings: &ExportSettings,
        range: Option<(Seconds, Seconds)>,
    ) -> Option<ExportRefusal> {
        self.check_export(settings, range).err()
    }

    /// 書き出す内容を、設定と範囲 (秒。 `None` は曲全体) から決める。 断る条件に当たれば、その理由。 状態は変えない。
    pub fn prepare_export(
        &self,
        settings: &ExportSettings,
        range: Option<(Seconds, Seconds)>,
    ) -> Result<PreparedExport, ExportRefusal> {
        let (spec, start) = self.check_export(settings, range)?;
        let content = self
            .export_content()
            .map_err(|MissingExportSources(tracks)| ExportRefusal::MissingSources(tracks))?;
        let sources = self
            .registry()
            .all_sources()
            .into_iter()
            .map(|source| source.path)
            .collect();
        Ok(PreparedExport {
            content,
            spec,
            start,
            format: settings.format,
            sources,
        })
    }

    /// 音が出るトラックのうち、解析の途中のもの (並びの順)。 書き出しは断らない。
    pub fn analyzing_export_tracks(&self) -> Vec<TrackId> {
        let tracks = self.committed_document().tracks();
        let audible = audible_in(tracks);
        tracks
            .iter()
            .filter(|track| audible(track) && self.analysis_running(track.id))
            .map(|track| track.id)
            .collect()
    }

    /// 断る条件を順に調べる。 通れば、書き出すファイルの内容と、範囲の始まりのフレーム番号。
    fn check_export(
        &self,
        settings: &ExportSettings,
        range: Option<(Seconds, Seconds)>,
    ) -> Result<(WavSpec, u64), ExportRefusal> {
        if self.export_running() {
            return Err(ExportRefusal::AlreadyRunning);
        }
        let tracks = self.committed_document().tracks();
        let registry = self.registry();
        let audible = audible_in(tracks);
        let mut count = 0;
        let mut missing = Vec::new();
        for track in tracks.iter().filter(|track| audible(track)) {
            count += 1;
            if registry.pcm(&track.source).is_none() {
                missing.push(track.id);
            }
        }
        if count == 0 {
            return Err(ExportRefusal::NoAudibleTrack);
        }
        if !missing.is_empty() {
            return Err(ExportRefusal::MissingSources(missing));
        }
        if count > MAX_RESAMPLER_TRACKS {
            return Err(ExportRefusal::TooManyTracks);
        }
        let rate = match settings.rate {
            RateChoice::Fixed(rate) => rate,
            // 音が出るトラックがあるので、レートは決まる
            RateChoice::MatchCoverVocal => {
                self.export_match_rate()
                    .ok_or(ExportRefusal::NoAudibleTrack)?
                    .rate
            }
        };
        // 曲の終わりは、`ExportContent::song_end` と同じく、参照切れを除くすべてのトラックから求める
        let end = tracks
            .iter()
            .filter_map(|track| {
                let pcm = registry.pcm(&track.source)?;
                Some(track_end_frame(
                    pcm.frames(),
                    track.offset,
                    pcm.sample_rate(),
                    rate,
                ))
            })
            .max()
            .unwrap_or(0);
        let frames = frames_in(range, end, rate).ok_or(ExportRefusal::EmptyRange)?;
        let spec = WavSpec {
            sample_rate: rate,
            channels: settings.channels.count(),
            format: settings.format.wav_format(),
            frames: frames.end - frames.start,
        };
        // 見出しには 1 秒のバイト数も書くので、大きさとは別に、32 bit に収まることを確かめる
        let block = u32::from(spec.channels) * settings.format.bytes_per_sample();
        if rate.checked_mul(block).is_none() || spec.file_size().is_none() {
            return Err(ExportRefusal::TooLarge);
        }
        Ok((spec, frames.start))
    }
}
