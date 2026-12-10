//! 回収スレッドと、エンジンから回収スレッドへの受け渡し。
//!
//! オーディオコールバックの中ではメモリを解放しない。 使い終えたスナップショットとリサンプラーは、
//! キュー (rtrb) で回収スレッドに送り、そこで解放する。 キューが満杯で送れないものは、事前に確保した
//! 保留の場所 (64 件分) に置き、次のコールバックで先に送り直す。 保留の場所も満杯のときは、
//! コールバックはそれ以上手放せないので、手放す操作 (スナップショットの差し替え、リサンプラーの受け取り)
//! をしない (`ReclaimSender::free_room` で確かめる)。

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use rtrb::{Consumer, Producer, PushError, RingBuffer};

use crate::resample::Resampler;
use crate::snapshot::PlaybackSnapshot;

/// 保留の場所の大きさ。 満杯の判定はこの値で行う。
pub(crate) const PENDING_CAPACITY: usize = 64;

/// 保留の場所の、念のための余裕 (確保しなおさないため)。 手放す操作はどれも `free_room` を確かめてから
/// 行うので、保留の件数は `PENDING_CAPACITY` を超えず、通常は使わない。
const PENDING_SPARE_ROOM: usize = 8;

/// 回収スレッドが、キューを見に来る間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(2);

/// エンジンが手放して、回収スレッドが解放するもの。 保持するだけで読まない (解放されるときの `Drop` が目的)。
#[allow(dead_code)]
pub(crate) enum Reclaimed {
    Snapshot(Arc<PlaybackSnapshot>),
    Resampler(Box<Resampler>),
}

/// UI 側と回収スレッドが共有する状態。
pub(crate) struct ReclaimControl {
    /// `true` の間、回収スレッドはキューから取り出さない (テスト用)。
    paused: AtomicBool,
    /// 回収スレッドが解放した件数。
    reclaimed: AtomicU64,
}

impl ReclaimControl {
    pub(crate) fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            reclaimed: AtomicU64::new(0),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub(crate) fn reclaimed(&self) -> u64 {
        self.reclaimed.load(Ordering::Acquire)
    }
}

/// エンジン (オーディオコールバック) 側の、回収スレッドへの送り口。
pub(crate) struct ReclaimSender {
    producer: Producer<Reclaimed>,
    /// キューが満杯のときに置いておく場所。 古い順。
    pending: VecDeque<Reclaimed>,
}

impl ReclaimSender {
    /// キュー (容量 `capacity`) と回収スレッドを作る。 スレッドは、`ReclaimSender` が捨てられると、
    /// キューに残ったものを解放して終わる。
    pub(crate) fn spawn(capacity: usize, control: Arc<ReclaimControl>) -> ReclaimSender {
        let (producer, consumer) = RingBuffer::new(capacity);
        // 起動に失敗したら、回収されないだけでエンジンは動き続ける (キューと保留の場所が満杯になると、
        // スナップショットの差し替えを止める)。
        let _ = thread::Builder::new()
            .name("vox-engine-reclaim".into())
            .spawn(move || run(consumer, &control));
        ReclaimSender {
            producer,
            pending: VecDeque::with_capacity(PENDING_CAPACITY + PENDING_SPARE_ROOM),
        }
    }

    /// 保留の場所のものを、古い順にキューへ送り直す。 キューが満杯になったら止める。
    pub(crate) fn flush_pending(&mut self) {
        while let Some(item) = self.pending.pop_front() {
            if let Err(PushError::Full(item)) = self.producer.push(item) {
                self.pending.push_front(item);
                break;
            }
        }
    }

    /// 今、手放せる件数 (キューの空きと、保留の場所の空きの合計)。 保留の場所にものがあるときは、
    /// 新しいものはその後ろに並ぶので、キューの空きは数えない。
    pub(crate) fn free_room(&self) -> usize {
        let queue = if self.pending.is_empty() {
            self.producer.slots()
        } else {
            0
        };
        queue + PENDING_CAPACITY.saturating_sub(self.pending.len())
    }

    /// 手放す。 キューに送れなければ保留の場所に置く。 呼ぶ前に `free_room` で空きを確かめる。
    pub(crate) fn send(&mut self, item: Reclaimed) {
        if self.pending.is_empty() {
            match self.producer.push(item) {
                Ok(()) => {}
                Err(PushError::Full(item)) => self.pending.push_back(item),
            }
        } else {
            self.pending.push_back(item);
        }
    }
}

/// 回収スレッドの本体。 キューから取り出して解放する。 送り口が捨てられ、キューが空になったら終わる。
fn run(mut consumer: Consumer<Reclaimed>, control: &ReclaimControl) {
    loop {
        if control.paused.load(Ordering::Acquire) {
            if consumer.is_abandoned() {
                return;
            }
            thread::sleep(POLL_INTERVAL);
            continue;
        }
        match consumer.pop() {
            Ok(item) => {
                drop(item);
                control.reclaimed.fetch_add(1, Ordering::Release);
            }
            Err(_) => {
                if consumer.is_abandoned() {
                    while let Ok(item) = consumer.pop() {
                        drop(item);
                        control.reclaimed.fetch_add(1, Ordering::Release);
                    }
                    return;
                }
                thread::sleep(POLL_INTERVAL);
            }
        }
    }
}
