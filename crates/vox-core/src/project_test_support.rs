//! プロジェクトの保存・開くのテストの補助。 指定した順番のジョブだけを止める偽の処理 (`stop_job_hook`)。
//! 止められる・失敗させられる偽のファイル操作は `test_doubles::project_fs`。

use std::sync::Arc;

use vox_io::{Flow, LoadObserver, Stage};

use crate::test_doubles::stop::{StopHandle, StopSignal};
use crate::test_support::only_for_job;
use crate::{JobId, ObserverHook};

/// ジョブを始めた順に数え、`index` 番目 (0 始まり) のジョブだけ、`stage` の最初の通知で、テストが再開させるまで
/// 止まる偽の処理を差し込む口。
pub(crate) fn stop_job_hook(index: usize, stage: Stage) -> (ObserverHook, Arc<StopHandle>) {
    struct StopAt {
        stage: Stage,
        signal: Arc<StopSignal>,
    }
    impl LoadObserver for StopAt {
        fn progress(&self, stage: Stage, _fraction: f64) -> Flow {
            if stage == self.stage {
                self.signal.fire();
            }
            Flow::Continue
        }
    }
    let (signal, handle) = StopSignal::new();
    let inner: ObserverHook = Arc::new(move |_id: JobId| {
        Arc::new(StopAt {
            stage,
            signal: Arc::clone(&signal),
        }) as Arc<dyn LoadObserver>
    });
    (only_for_job(index, inner), handle)
}
