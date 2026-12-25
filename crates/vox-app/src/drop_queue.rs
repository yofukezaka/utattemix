//! ドロップの待ち行列。 ウィンドウにドロップした音声ファイルのパスを、並びの順に 1 つずつ読み込みのジョブに渡す。
//!
//! `Session::poll` は終わったジョブを終わった順に反映するため、複数のジョブを同時に始めると、後のファイルが先に終わったときに
//! トラックの順が入れ替わる。 そこで、始めたジョブが終わる (トラックの追加・失敗・キャンセルのどれでも、実行中のジョブの
//! 一覧から消える) のを待ってから、次のファイルのジョブを始める。
//!
//! 待っているファイルは、書き出し先に選ばれると読み込む前に書き換わるので、1 つずつ使用中の印を持つ。

use std::collections::VecDeque;
use std::path::PathBuf;

use vox_core::{JobId, SourceFileHold};

/// ドロップしたファイルのパスの待ち行列と、いま読み込んでいるジョブ。 `H` はファイルの使用中の印で、捨てると
/// 外れる (単体のテストは、ほかの型を使う)。
pub struct DropQueue<H = SourceFileHold> {
    /// まだ読み込みを始めていないパスと、その印 (並びの順)。
    waiting: VecDeque<(PathBuf, H)>,
    /// この待ち行列が始めて、まだ終わっていないジョブ。
    running: Option<JobId>,
}

impl<H> Default for DropQueue<H> {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            running: None,
        }
    }
}

impl<H> DropQueue<H> {
    /// `paths` を待ち行列の後ろに積む。
    pub fn push(&mut self, paths: impl IntoIterator<Item = (PathBuf, H)>) {
        self.waiting.extend(paths);
    }

    /// 待っているパスをすべて捨てる。 すでに始めたジョブには触れない。
    pub fn clear(&mut self) {
        self.waiting.clear();
    }

    /// 待ち行列を進める。 始めたジョブが `running_jobs` (実行中のジョブの識別子) になければ終わったとみなし、
    /// 待っているパスがあれば先頭を `start` に渡して次のジョブを始める。 `start` は始めたジョブの識別子を返す。
    pub fn advance(&mut self, running_jobs: &[JobId], start: impl FnOnce(PathBuf) -> JobId) {
        if let Some(id) = self.running
            && running_jobs.contains(&id)
        {
            return;
        }
        self.running = None;
        if let Some((path, hold)) = self.waiting.pop_front() {
            self.running = Some(start(path));
            // 読み込みのジョブが自分の印を取った後に捨てる
            drop(hold);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    /// 印を持たないファイル。
    fn item(name: &str) -> (PathBuf, ()) {
        (path(name), ())
    }

    /// `advance` を呼び、始めたパスを返す (始めなければ `None`)。 始めたジョブの識別子は `id`。
    fn advance<H>(queue: &mut DropQueue<H>, running: &[JobId], id: u64) -> Option<PathBuf> {
        let mut started = None;
        queue.advance(running, |path| {
            started = Some(path);
            JobId(id)
        });
        started
    }

    #[test]
    fn an_empty_queue_starts_nothing() {
        let mut queue = DropQueue::<()>::default();
        assert_eq!(advance(&mut queue, &[], 1), None);
    }

    #[test]
    fn the_first_path_is_started_and_the_second_waits_for_the_first_job() {
        let mut queue = DropQueue::default();
        queue.push([item("a.wav"), item("b.wav")]);
        assert_eq!(advance(&mut queue, &[], 1), Some(path("a.wav")));
        // ジョブ 1 が実行中の間は、次を始めない
        assert_eq!(advance(&mut queue, &[JobId(1)], 2), None);
        assert_eq!(advance(&mut queue, &[JobId(1)], 2), None);
    }

    #[test]
    fn the_next_path_starts_once_the_job_has_left_the_running_list() {
        let mut queue = DropQueue::default();
        queue.push([item("a.wav"), item("b.wav"), item("c.wav")]);
        assert_eq!(advance(&mut queue, &[], 1), Some(path("a.wav")));
        assert_eq!(advance(&mut queue, &[], 2), Some(path("b.wav")));
        assert_eq!(advance(&mut queue, &[JobId(2)], 3), None);
        assert_eq!(advance(&mut queue, &[], 3), Some(path("c.wav")));
        assert_eq!(advance(&mut queue, &[], 4), None);
    }

    #[test]
    fn paths_pushed_while_a_job_runs_go_to_the_back() {
        let mut queue = DropQueue::default();
        queue.push([item("a.wav"), item("b.wav")]);
        assert_eq!(advance(&mut queue, &[], 1), Some(path("a.wav")));
        queue.push([item("c.wav")]);
        assert_eq!(advance(&mut queue, &[], 2), Some(path("b.wav")));
        assert_eq!(advance(&mut queue, &[], 3), Some(path("c.wav")));
    }

    #[test]
    fn other_jobs_do_not_hold_the_queue() {
        // メニューから始めたジョブ (識別子 9) の終わりは待たない
        let mut queue = DropQueue::default();
        queue.push([item("a.wav")]);
        assert_eq!(advance(&mut queue, &[JobId(9)], 1), Some(path("a.wav")));
    }

    #[test]
    fn clear_drops_the_waiting_paths_but_not_the_running_job() {
        let mut queue = DropQueue::default();
        queue.push([item("a.wav"), item("b.wav")]);
        assert_eq!(advance(&mut queue, &[], 1), Some(path("a.wav")));
        queue.clear();
        assert_eq!(advance(&mut queue, &[], 2), None);
        // 新しく積んだパスは、前のジョブが終わっていれば始める
        queue.push([item("c.wav")]);
        assert_eq!(advance(&mut queue, &[], 2), Some(path("c.wav")));
    }

    /// 印の生存は、`Arc` の参照の数で調べる。
    #[test]
    fn the_hold_is_kept_until_the_load_has_started() {
        let hold = Arc::new(());
        let mut queue = DropQueue::default();
        queue.push([(path("a.wav"), Arc::clone(&hold))]);
        assert_eq!(Arc::strong_count(&hold), 2, "待っている間は持つ");

        let mut while_starting = 0;
        queue.advance(&[], |_| {
            while_starting = Arc::strong_count(&hold);
            JobId(1)
        });

        assert_eq!(while_starting, 2, "読み込みが始まるまで持つ");
        assert_eq!(Arc::strong_count(&hold), 1, "始めた後は捨てる");
    }

    #[test]
    fn clear_releases_the_holds_of_the_waiting_paths() {
        let hold = Arc::new(());
        let mut queue = DropQueue::default();
        queue.push([(path("a.wav"), Arc::clone(&hold))]);
        assert_eq!(Arc::strong_count(&hold), 2);
        queue.clear();
        assert_eq!(Arc::strong_count(&hold), 1);
    }
}
