//! 書き出しの設定、書き出さない場合の判定、書き出す内容の決定 (f146)。 どの口も、最後に確定した版を見る。

use std::ops::Range;
use std::path::PathBuf;

use vox_dsp::IntDepth;
use vox_engine::MAX_RESAMPLER_TRACKS;
use vox_io::{WavFormat, WavSpec};
use vox_model::{Seconds, Track, TrackId};

use crate::audible::{audible_in, export_tracks};
use crate::audio_settings::{RateChoice, cover_vocal_rate};
use crate::export_audio::{ExportContent, MissingExportSources, frames_in, song_end};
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
    /// トラックはあるが、すべてオリジナルのトラック。 `NoAudibleTrack` と同じ所で調べる。
    OnlyOriginalTracks,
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

/// 合わせるレートが決まらないとき、範囲が空かを判定するレート。
const FALLBACK_RANGE_RATE: u32 = 48000;

/// 決めた内容。 `Clone` にしない。
pub struct PreparedExport {
    pub(crate) content: ExportContent,
    /// 書き出すファイルの内容。 レートと、フレームの数を持つ。
    pub(crate) spec: WavSpec,
    /// 書き出す範囲の始まり (`spec.sample_rate` のフレーム番号)。
    pub(crate) start: u64,
    pub(crate) format: ExportFormat,
    /// 内容を決めた時点で使用中だった音源の場所 (登録していたすべての音源と、読み込み・再リンクしたファイル)。
    pub(crate) sources: Vec<PathBuf>,
}

impl PreparedExport {
    /// `ExportAudio::mix` に渡す、レートと、そのレートでのフレームの範囲。
    pub(crate) fn span(&self) -> (u32, Range<u64>) {
        (
            self.spec.sample_rate,
            self.start..self.start + self.spec.frames,
        )
    }
}

impl Session {
    /// 「ボーカル音源に合わせる」のレートと、何に合わせたか。 並びの最初の歌ってみたボーカルの音源のレートで
    /// (ミュートも参照切れも見ない)、なければ、書き出しの対象 (`export_tracks`) で音が出るトラックのうち並びの
    /// 最初の音源のレート。 どちらもなければ `None`。
    pub fn export_match_rate(&self) -> Option<ExportMatchRate> {
        let tracks = export_tracks(self.committed_document());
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
        let audible = audible_in(&tracks);
        tracks
            .iter()
            .filter(|track| audible(track))
            .find_map(|track| rate_of(track))
            .map(|rate| ExportMatchRate {
                rate,
                source: ExportRateSource::FirstAudible,
            })
    }

    /// 聴こえているオリジナルのトラックが 1 本以上あるか。 すべてのトラックに再生のミュートとソロの規則を当てて、
    /// 鳴る側に残るかで決める。 参照切れは鳴らないので数えない。 音量と比較の設定は見ない。
    pub fn has_audible_original(&self) -> bool {
        let tracks = self.committed_document().tracks();
        let audible = audible_in(tracks);
        tracks.iter().any(|track| {
            track.role.is_original()
                && audible(track)
                && self.registry().pcm(&track.source).is_some()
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
        let sources = self.source_places();
        Ok(PreparedExport {
            content,
            spec,
            start,
            format: settings.format,
            sources,
        })
    }

    /// 書き出しの対象で音が出るトラックのうち、音符の解析・テンポとキーの判定・歌い出しの探索のどれかが動いているもの
    /// (並びの順。 重複なし)。 条件が揃うのを待っているだけのものは含めない。 書き出しは断らない。
    pub fn analyzing_export_tracks(&self) -> Vec<TrackId> {
        let document = self.committed_document();
        let tracks = export_tracks(document);
        let audible = audible_in(&tracks);
        // テンポとキーを判定するのは、使うカラオケだけ
        let judged = self
            .karaoke_analysis_percent()
            .and(document.used_karaoke())
            .map(|track| track.id);
        tracks
            .iter()
            .filter(|track| audible(track))
            .map(|track| track.id)
            .filter(|&id| {
                judged == Some(id)
                    || self.analysis_running(id)
                    || self.vocal_alignment_percent(id).is_some()
            })
            .collect()
    }

    /// `range` を曲の終わりで切った秒。 書き出しのレートのフレームで空なら `None`。 ほかの断る条件は見ない。
    /// 合わせるレートが決まらないときは 48000 Hz で判定する。 ファイルは調べないので、画面が描くたびに呼べる。
    pub fn clip_export_range(
        &self,
        rate: RateChoice,
        range: (Seconds, Seconds),
    ) -> Option<(Seconds, Seconds)> {
        let rate = match rate {
            RateChoice::Fixed(rate) => rate,
            RateChoice::MatchCoverVocal => self
                .export_match_rate()
                .map_or(FALLBACK_RANGE_RATE, |matched| matched.rate),
        };
        let tracks = export_tracks(self.committed_document());
        let end = song_end(&tracks, self.registry(), rate);
        frames_in(Some(range), end, rate)?;
        let (from, to) = range;
        Some((from, Seconds(to.0.min(end as f64 / f64::from(rate)))))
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
        let document = self.committed_document();
        let tracks = export_tracks(document);
        let registry = self.registry();
        let audible = audible_in(&tracks);
        let mut count = 0;
        let mut missing = Vec::new();
        for track in tracks.iter().filter(|track| audible(track)) {
            count += 1;
            if registry.pcm(&track.source).is_none() {
                missing.push(track.id);
            }
        }
        if count == 0 {
            return Err(if tracks.is_empty() && !document.tracks().is_empty() {
                ExportRefusal::OnlyOriginalTracks
            } else {
                ExportRefusal::NoAudibleTrack
            });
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
        let end = song_end(&tracks, registry, rate);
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
