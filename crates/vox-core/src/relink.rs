//! 参照切れのソースの再リンクのジョブ。 選んだファイルの内容のハッシュを計算してソースのハッシュと比べ、
//! 一致すれば f003 の読み込みと同じ仕組みでサンプルと波形ピークを用意する。

use vox_io::{Flow, LoadEnv, LoadObserver, LoadOutcome, LoadRequest, Stage, load_source_expecting};
use vox_model::SourceHash;

use crate::job::{JobObserver, JobResult};
use crate::peaks::WaveformPeaks;

/// 再リンクのジョブの本体 (ワーカースレッドで動く)。 `expected` は再リンクするソースのハッシュ。
///
/// ハッシュの計算の後で一致しなければ、その時点でジョブを終える (デコードもキャッシュファイルの書き込みもしない)。
/// ファイルを読めない (I/O エラー)、サンプルを用意できない場合は `RelinkUnreadable`。
pub(crate) fn run_relink(
    req: &LoadRequest,
    env: &LoadEnv,
    observer: &JobObserver,
    expected: SourceHash,
) -> JobResult {
    match load_source_expecting(req, env, observer, Some(expected)) {
        Err(_) => JobResult::RelinkUnreadable,
        Ok(LoadOutcome::Cancelled) => JobResult::Cancelled,
        Ok(LoadOutcome::HashMismatch { .. }) => JobResult::RelinkHashMismatch,
        Ok(LoadOutcome::Loaded { info, pcm, .. }) => {
            // ピークの段階の開始を通知する (ここで止められる)
            if observer.progress(Stage::Peaks, 0.0) == Flow::Cancel {
                return JobResult::Cancelled;
            }
            match WaveformPeaks::build(pcm.samples(), info.channels, observer) {
                Some(peaks) => JobResult::Relinked {
                    source: info,
                    pcm,
                    peaks,
                },
                None => JobResult::Cancelled,
            }
        }
    }
}
