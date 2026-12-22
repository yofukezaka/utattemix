//! 解析の段ごとの進捗を、全体の割合に集める。

use std::cell::Cell;

use crate::AnalysisProgress;

/// 進捗を全体の割合に集める口。 報告は 0.0 以上 1.0 以下に収め、減らさない。
pub(crate) struct OverallProgress<'a> {
    inner: &'a dyn AnalysisProgress,
    last: Cell<f64>,
}

impl<'a> OverallProgress<'a> {
    pub(crate) fn new(inner: &'a dyn AnalysisProgress) -> Self {
        Self {
            inner,
            last: Cell::new(0.0),
        }
    }

    pub(crate) fn report(&self, fraction: f64) {
        // NaN は直前の値の報告になる (`max` は NaN を無視するので、`last` は NaN にならない)。
        let fraction = fraction.clamp(0.0, 1.0).max(self.last.get());
        self.last.set(fraction);
        self.inner.report(fraction);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
}

/// 全体の割合の `start` 以上 `end` 以下に、段の中の割合 (0.0 以上 1.0 以下) を写して報告する口。
pub(crate) struct StageProgress<'a> {
    pub(crate) overall: &'a OverallProgress<'a>,
    pub(crate) start: f64,
    pub(crate) end: f64,
}

impl AnalysisProgress for StageProgress<'_> {
    fn report(&self, fraction: f64) {
        self.overall
            .report(self.start + (self.end - self.start) * fraction.clamp(0.0, 1.0));
    }

    fn is_cancelled(&self) -> bool {
        self.overall.is_cancelled()
    }
}
