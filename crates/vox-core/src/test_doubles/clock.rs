//! テストから与える時刻。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::Clock;

/// テストから与える時刻。 単調な時刻と壁時計の時刻を別々に動かせる。
pub struct FakeClock {
    monotonic: AtomicU64,
    wall: Mutex<i128>,
}

impl FakeClock {
    pub fn new(wall_ns: i128) -> Arc<FakeClock> {
        Arc::new(FakeClock {
            monotonic: AtomicU64::new(0),
            wall: Mutex::new(wall_ns),
        })
    }

    /// 単調な時刻と壁時計の時刻を同じ値にする。
    pub fn set(&self, ns: u64) {
        self.set_both(ns, i128::from(ns));
    }

    pub fn set_both(&self, monotonic_ns: u64, wall_ns: i128) {
        self.monotonic.store(monotonic_ns, Ordering::SeqCst);
        *self.wall.lock().unwrap() = wall_ns;
    }
}

impl Clock for FakeClock {
    fn monotonic_ns(&self) -> u64 {
        self.monotonic.load(Ordering::SeqCst)
    }

    fn wall_ns(&self) -> i128 {
        *self.wall.lock().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_times_move_separately() {
        let clock = FakeClock::new(100);
        clock.set(5);
        assert_eq!((clock.monotonic_ns(), clock.wall_ns()), (5, 5));
        clock.set_both(7, 3);
        assert_eq!((clock.monotonic_ns(), clock.wall_ns()), (7, 3));
    }
}
