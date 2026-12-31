//! 区切って行う、並列の写像。

use rayon::prelude::*;

use crate::AnalysisProgress;

/// 添字ごとの写像を、`chunk` 個ずつ並列に行う。 区切りごとにキャンセルを確かめ、進捗を報告する。
/// 結果は添字の順なので、スレッドの数によらない。 キャンセルなら `None`。
pub(super) fn map_in_chunks<S, T: Send>(
    count: usize,
    chunk: usize,
    progress: &dyn AnalysisProgress,
    init: impl Fn() -> S + Sync + Send,
    map: impl Fn(&mut S, usize) -> T + Sync + Send,
) -> Option<Vec<T>> {
    let mut results = Vec::with_capacity(count);
    for first in (0..count).step_by(chunk) {
        if progress.is_cancelled() {
            return None;
        }
        let end = (first + chunk).min(count);
        results.par_extend((first..end).into_par_iter().map_init(&init, &map));
        progress.report(end as f64 / count as f64);
    }
    // 最後の区切りの計算の間の要求も受ける
    if progress.is_cancelled() {
        return None;
    }
    progress.report(1.0);
    Some(results)
}
