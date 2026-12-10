//! 時刻の口。 自動保存の間隔の判定には単調な時刻を、`session.json` の `saved_at` とセッションのフォルダ名には
//! 壁時計の時刻を使い分ける。 どちらもテストから与えられるようにトレイトの裏に置く。

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// 時刻の取得元。
pub trait Clock: Send + Sync {
    /// 単調な時刻 (ナノ秒)。 起動からの経過で、OS の時刻の変更で戻らない。
    fn monotonic_ns(&self) -> u64;

    /// 壁時計の時刻 (ナノ秒)。 Unix 時刻の 0 秒からの経過で、OS の時刻の変更で戻ることがある。
    fn wall_ns(&self) -> i128;
}

/// OS の時刻を使う `Clock`。
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// 作った時点を単調な時刻の 0 にする。
    pub fn new() -> SystemClock {
        SystemClock {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        SystemClock::new()
    }
}

impl Clock for SystemClock {
    fn monotonic_ns(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    fn wall_ns(&self) -> i128 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(after) => after.as_nanos() as i128,
            Err(before) => -(before.duration().as_nanos() as i128),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_clock_starts_near_zero_and_never_goes_back() {
        let clock = SystemClock::new();
        let first = clock.monotonic_ns();
        let second = clock.monotonic_ns();

        assert!(first < 60_000_000_000, "作った直後は 0 に近い: {first}");
        assert!(second >= first, "戻らない: {first} -> {second}");
    }

    #[test]
    fn the_system_clock_reports_the_unix_time_in_nanoseconds() {
        let clock = SystemClock::new();
        let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let wall = clock.wall_ns();
        let after = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();

        assert!(wall >= before.as_nanos() as i128, "{wall}");
        assert!(wall <= after.as_nanos() as i128, "{wall}");
    }
}
