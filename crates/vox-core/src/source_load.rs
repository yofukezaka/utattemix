//! 読み込み・再リンク・プロジェクトを開くジョブが共通で使う、音源を用意して波形ピークを作る手順。

use std::path::Path;

use vox_io::{
    Flow, LoadEnv, LoadError, LoadObserver, LoadOutcome, LoadRequest, PcmMap, Stage,
    load_source_expecting,
};
use vox_model::{Source, SourceHash};

use crate::job::JobContext;
use crate::peaks::WaveformPeaks;

/// 音源を用意して波形ピークまで作った結果。
// `PcmMap` が保護を持つので大きい。 結果は音源 1 つにつき 1 回だけ受け渡すので、箱にはしない
#[allow(clippy::large_enum_variant)]
pub(crate) enum PreparedSource {
    Ready {
        info: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
    },
    HashMismatch,
    Cancelled,
}

/// 読む音源と、ジョブの中での段階の番号の始まり。
pub(crate) struct SourceToPrepare<'a> {
    pub path: &'a Path,
    pub cache_dir: &'a Path,
    /// 期待するハッシュ。 `None` なら確かめない。
    pub expected: Option<SourceHash>,
    /// ハッシュの段階の番号 (続く 2 つがデコードと波形ピーク)。
    pub first_stage: usize,
}

/// ハッシュ、デコード、波形ピークの順に進める。 更新時刻を書けなければ警告を残して続ける。
pub(crate) fn prepare_source(
    ctx: &JobContext,
    env: &LoadEnv,
    source: &SourceToPrepare<'_>,
) -> Result<PreparedSource, LoadError> {
    let request = LoadRequest {
        path: source.path.to_path_buf(),
        cache_dir: source.cache_dir.to_path_buf(),
        job_id: ctx.id().0,
        pcm_created: ctx.cache_grew(),
    };
    let observer = ctx.observer(source.first_stage);
    match load_source_expecting(&request, env, &observer, source.expected)? {
        LoadOutcome::Cancelled => Ok(PreparedSource::Cancelled),
        LoadOutcome::HashMismatch { .. } => Ok(PreparedSource::HashMismatch),
        LoadOutcome::Loaded {
            info,
            pcm,
            touch_failed,
            ..
        } => {
            if touch_failed {
                tracing::warn!(path = %source.path.display(), "cache file time not updated");
            }
            // ピークの段階の開始を通知する (ここで止められる)
            if observer.progress(Stage::Peaks, 0.0) == Flow::Cancel {
                return Ok(PreparedSource::Cancelled);
            }
            match WaveformPeaks::build(pcm.samples(), info.channels, &observer) {
                Some(peaks) => Ok(PreparedSource::Ready { info, pcm, peaks }),
                None => Ok(PreparedSource::Cancelled),
            }
        }
    }
}
