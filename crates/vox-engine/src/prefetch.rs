//! 先読み。 再生位置の先 2 秒分のセグメントのページを、ワーカーが先に読んで触っておく。
//!
//! セグメントはメモリマップしたソースのキャッシュを参照するため、まだ物理メモリに載っていないページを
//! オーディオコールバックが読むとページフォルトで待つ。 エンジンは先読みのきっかけ (再生を始めたとき、
//! シークの直後、ループの折り返しの直後、前回の先読みの開始から 1 秒分進むたび) を原子変数
//! (`PrefetchState`) に置き、ワーカーがそれを読んで先読みする。 範囲の起点は、きっかけが起きた時点の
//! 再生位置で、ワーカーが動いた時点の再生位置ではない。

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::engine::Shared;
use crate::snapshot::{SegmentContent, SegmentSamples, StreamLayer, scale_rounded};

/// 先読みする長さ (秒)。
const LOOKAHEAD_SECONDS: u64 = 2;

/// メモリのページの大きさ (バイト)。 先読みはこの間隔で 1 回ずつ読む。
const PAGE_BYTES: usize = 4096;

/// ワーカーが、きっかけを見に来る間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// 先読みのきっかけが起きた時点の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PrefetchTrigger {
    /// 先読みの起点 (出力のフレーム番号)。
    pub start: u64,
    /// 再生の終点 (範囲選択は b、ループ範囲の終わりより前は範囲の終わり、それ以外はプロジェクトの終端)。 ここで切り詰める。
    pub limit: u64,
    /// ループの折り返し先。
    pub wrap_to: u64,
    /// 折り返した後の再生の終点。 折り返し先から続ける分は、`limit` ではなくこれで切り詰める。
    pub wrap_limit: u64,
    pub looping: bool,
    pub output_rate: u32,
}

/// エンジン (書き手 1 つ) とワーカー (読み手) の間の、先読みのきっかけの受け渡し。 シーケンスロックで、
/// 書き手は待たない。
pub(crate) struct PrefetchState {
    /// 偶数のときだけ読める。 書き込みのたびに 2 増える (書き込み中は奇数)。 `/ 2` がきっかけの通し番号。
    seq: AtomicU64,
    start: AtomicU64,
    limit: AtomicU64,
    wrap_to: AtomicU64,
    wrap_limit: AtomicU64,
    looping: AtomicBool,
    output_rate: AtomicU32,
}

impl PrefetchState {
    pub(crate) fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            start: AtomicU64::new(0),
            limit: AtomicU64::new(0),
            wrap_to: AtomicU64::new(0),
            wrap_limit: AtomicU64::new(0),
            looping: AtomicBool::new(false),
            output_rate: AtomicU32::new(0),
        }
    }

    /// きっかけを置く (エンジンだけが呼ぶ)。 メモリの確保も待ちもない。
    pub(crate) fn publish(&self, trigger: PrefetchTrigger) {
        let seq = self.seq.load(Ordering::Relaxed);
        self.seq.store(seq + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.start.store(trigger.start, Ordering::Relaxed);
        self.limit.store(trigger.limit, Ordering::Relaxed);
        self.wrap_to.store(trigger.wrap_to, Ordering::Relaxed);
        self.wrap_limit.store(trigger.wrap_limit, Ordering::Relaxed);
        self.looping.store(trigger.looping, Ordering::Relaxed);
        self.output_rate
            .store(trigger.output_rate, Ordering::Relaxed);
        self.seq.store(seq + 2, Ordering::Release);
    }

    /// 最新のきっかけと通し番号 (1 から) を読む。 まだなければ `None`。
    fn read(&self) -> Option<(u64, PrefetchTrigger)> {
        loop {
            let before = self.seq.load(Ordering::Acquire);
            if before == 0 {
                return None;
            }
            if before % 2 == 1 {
                thread::yield_now();
                continue;
            }
            let trigger = PrefetchTrigger {
                start: self.start.load(Ordering::Relaxed),
                limit: self.limit.load(Ordering::Relaxed),
                wrap_to: self.wrap_to.load(Ordering::Relaxed),
                wrap_limit: self.wrap_limit.load(Ordering::Relaxed),
                looping: self.looping.load(Ordering::Relaxed),
                output_rate: self.output_rate.load(Ordering::Relaxed),
            };
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == before {
                return Some((before / 2, trigger));
            }
        }
    }
}

/// きっかけから、先読みする出力のフレーム番号の範囲を求める (最大 2 つ)。
///
/// 起点から 2 秒分を終点 (`limit`) で切り詰める。 ループありで終点を越える分は、折り返し先から続け (折り返しは 1 回まで)、
/// 折り返した後の終点 (`wrap_limit`) で切り詰める。
fn output_ranges(trigger: &PrefetchTrigger) -> [Option<Range<u64>>; 2] {
    let length = LOOKAHEAD_SECONDS * u64::from(trigger.output_rate);
    let end = trigger.start.saturating_add(length);
    let first = trigger.start..end.min(trigger.limit);
    let consumed = first.end.saturating_sub(first.start);
    let remaining = length - consumed;
    let second = if trigger.looping && remaining > 0 {
        trigger.wrap_to
            ..trigger
                .wrap_to
                .saturating_add(remaining)
                .min(trigger.wrap_limit)
    } else {
        0..0
    };
    [
        (!first.is_empty()).then_some(first),
        (!second.is_empty()).then_some(second),
    ]
}

/// セグメントの `range` (セグメントのフレーム番号) のページを、1 ページにつき 1 回読む。
fn touch(segment: &dyn SegmentSamples, range: &Range<u64>) {
    let channels = usize::from(segment.channels()).max(1);
    let samples = segment.interleaved();
    let to_index = |frame: u64| {
        usize::try_from(frame)
            .unwrap_or(usize::MAX)
            .saturating_mul(channels)
            .min(samples.len())
    };
    let (start, end) = (to_index(range.start), to_index(range.end));
    let stride = PAGE_BYTES / size_of::<f32>();
    let mut index = start;
    while index < end {
        std::hint::black_box(samples[index]);
        index += stride;
    }
    if end > start {
        std::hint::black_box(samples[end - 1]);
    }
}

/// 先読みのワーカーの 1 回分の処理。
pub struct Prefetcher {
    shared: Arc<Shared>,
    /// 最後に処理したきっかけの通し番号。
    handled: Arc<AtomicU64>,
}

impl Prefetcher {
    pub(crate) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            handled: Arc::new(AtomicU64::new(0)),
        }
    }

    /// 前回から新しいきっかけがあれば、そのときの再生位置の先 2 秒分 (ループありなら折り返しの先を含む)
    /// を、すべてのトラックについて先読みして、読んだ範囲 (音源のフレーム番号 = 元音源時刻。 トラックの順に、
    /// トラックごとに起点から並べる) を返す。 新しいきっかけがなければ `None`。
    pub fn run_once(&self) -> Option<Vec<Range<u64>>> {
        let (generation, trigger) = self.shared.prefetch.read()?;
        if self.handled.load(Ordering::Acquire) == generation {
            return None;
        }
        let snapshot = self.shared.latest.load_full();
        let mut ranges = Vec::new();
        for track in &snapshot.tracks {
            let track_rate = track.sample_rate();
            for range in output_ranges(&trigger).into_iter().flatten() {
                // 出力時刻のフレームをトラックのサンプル番号にする (開始位置補正を引く)。
                let convert = |frame: u64| {
                    let time = i128::from(scale_rounded(frame, track_rate, trigger.output_rate));
                    u64::try_from((time - i128::from(track.mix.offset.0)).max(0))
                        .unwrap_or(u64::MAX)
                };
                let converted = convert(range.start)..convert(range.end).min(track.frames().0);
                // 範囲を要素ごとに切り分け、音源を指す要素 (`Source`) の分だけ先読みする。 レンダリング結果
                // (`Rendered`) はヒープ上にあり、先読みは要らない。 補正前の流れ (比較して聴くとき) も、音源を直接読むので、
                // 同じ範囲を先読みする。
                let lists = std::iter::once(&track.segments).chain(
                    track
                        .has_layer(StreamLayer::Uncorrected)
                        .then_some(track.uncorrected.as_ref())
                        .flatten(),
                );
                for list in lists {
                    for segment in list.iter() {
                        let SegmentContent::Source { samples, .. } = &segment.content else {
                            continue;
                        };
                        // 出力時刻の読む範囲と要素の範囲の重なりを、元音源時刻に写す。 音源のフレーム数で切り、
                        // 音源の外 (ずれで指す先が音源の終わりを越える分) は読まない。
                        let overlap = converted.start.max(segment.output_start())
                            ..converted.end.min(segment.output_end());
                        if overlap.start >= overlap.end {
                            continue;
                        }
                        let Some(source_start) = segment.source_frame(overlap.start) else {
                            continue;
                        };
                        let part = source_start
                            ..source_start
                                .saturating_add(overlap.end - overlap.start)
                                .min(samples.frames().0);
                        if part.start < part.end {
                            touch(&**samples, &part);
                            ranges.push(part);
                        }
                    }
                }
            }
        }
        self.handled.store(generation, Ordering::Release);
        Some(ranges)
    }

    /// ワーカーのスレッドを作り、一定の間隔で `run_once` を呼ばせる。 返した値を捨てるとスレッドは終わる。
    pub fn spawn_worker(self) -> PrefetchWorker {
        let stop = Arc::new(AtomicBool::new(false));
        let handled = Arc::clone(&self.handled);
        let thread_stop = Arc::clone(&stop);
        // 起動に失敗したら、先読みされないだけで再生はできる。
        let join = thread::Builder::new()
            .name("vox-engine-prefetch".into())
            .spawn(move || {
                while !thread_stop.load(Ordering::Acquire) {
                    if self.run_once().is_none() {
                        thread::sleep(POLL_INTERVAL);
                    }
                }
            })
            .ok();
        PrefetchWorker {
            stop,
            handled,
            join,
        }
    }
}

/// 先読みのワーカースレッド。 捨てると止める。
pub struct PrefetchWorker {
    stop: Arc<AtomicBool>,
    handled: Arc<AtomicU64>,
    join: Option<JoinHandle<()>>,
}

impl PrefetchWorker {
    /// 最後に処理したきっかけの通し番号 (1 から。 まだなければ 0)。
    pub fn handled_generation(&self) -> u64 {
        self.handled.load(Ordering::Acquire)
    }
}

impl Drop for PrefetchWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    // 先読みの返す範囲を、1 つだけの範囲の `vec![0..1000]` のまま書く
    #![allow(clippy::single_range_in_vec_init)]

    use std::ops::Range;

    use super::{PrefetchTrigger, output_ranges};
    use crate::test_support::{Rig, shifted_track};

    const FORWARD: [(u64, u64, u64); 3] = [(0, 300, 0), (300, 400, 200), (700, 300, 700)];
    const JUMPING: [(u64, u64, u64); 2] = [(0, 500, 0), (500, 500, 600)];

    /// 1000 フレームの音源を `parts` (出力の始まり, 長さ, 元音源の始まり) の列にした 48 kHz のトラックで、出力時刻の
    /// `[from, to)` を範囲として再生を始めたときの、先読みが読んだ範囲 (元音源時刻)。
    fn prefetched(parts: &[(u64, u64, u64)], from: u64, to: u64) -> Vec<Range<u64>> {
        let track = shifted_track(1, vec![0.25; 1000], 1, 48000, parts);
        let mut rig = Rig::new(48000, vec![track]);
        rig.play_range(from, to);
        rig.prefetcher.run_once().expect("a new trigger")
    }

    fn trigger(start: u64, limit: u64, wrap_to: u64, wrap_limit: u64) -> PrefetchTrigger {
        PrefetchTrigger {
            start,
            limit,
            wrap_to,
            wrap_limit,
            looping: true,
            // 先読みする長さは 2 秒分 = 2000 フレーム
            output_rate: 1000,
        }
    }

    #[test]
    fn output_ranges_before_the_loop_range_end_wrap_back_up_to_the_range_end() {
        // 位置が範囲の終わりより前: 終点も折り返した後の終点も範囲の終わり (400)。
        assert_eq!(
            output_ranges(&trigger(300, 400, 200, 400)),
            [Some(300..400), Some(200..400)]
        );
    }

    #[test]
    fn output_ranges_after_the_loop_range_end_cut_the_second_range_at_the_wrap_limit() {
        // 位置が範囲の終わり以降: 終点は曲の終わり (1000)、折り返した後の終点は範囲の終わり (400)。
        assert_eq!(
            output_ranges(&trigger(600, 1000, 200, 400)),
            [Some(600..1000), Some(200..400)]
        );
    }

    #[test]
    fn output_ranges_without_a_loop_range_wrap_up_to_the_project_end() {
        assert_eq!(
            output_ranges(&trigger(600, 1000, 0, 1000)),
            [Some(600..1000), Some(0..1000)]
        );
    }

    #[test]
    fn output_ranges_do_not_wrap_without_looping() {
        let trigger = PrefetchTrigger {
            looping: false,
            ..trigger(600, 1000, 200, 400)
        };
        assert_eq!(output_ranges(&trigger), [Some(600..1000), None]);
    }

    #[test]
    fn prefetch_reads_the_shifted_source_range() {
        // 出力時刻 [250, 350) は、要素 [0, 300) の [250, 300) (元音源 [250, 300)) と、要素 [300, 700) の [300, 350)
        // (元音源 [200, 250))。
        assert_eq!(prefetched(&FORWARD, 250, 350), vec![250..300, 200..250]);
        // 要素の中だけを読む範囲は、元音源の同じ長さ。
        assert_eq!(prefetched(&FORWARD, 400, 450), vec![300..350]);
        // 範囲の端が要素の境と同じなら、隣の要素は読まない。
        assert_eq!(prefetched(&FORWARD, 300, 700), vec![200..600]);
        assert_eq!(prefetched(&FORWARD, 0, 300), vec![0..300]);
    }

    #[test]
    fn prefetch_stops_at_the_source_end() {
        // 飛ぶ列の出力時刻 [900, 1000) は元音源時刻 [1000, 1100) で、音源の外なので読まない。
        assert_eq!(prefetched(&JUMPING, 900, 1000), Vec::<Range<u64>>::new());
        // 音源の端をまたぐ範囲は、音源の中だけ (出力 [880, 1000) は元音源 [980, 1100) → [980, 1000))。
        assert_eq!(prefetched(&JUMPING, 880, 1000), vec![980..1000]);
        // 音源の中を読む要素と外を読む要素の両方にかかる範囲。
        assert_eq!(prefetched(&JUMPING, 450, 950), vec![450..500, 600..1000]);
        // 音源の全体の外 (元音源の始まりが音源の終わりより後ろ) だけの列は、何も読まない。
        assert_eq!(
            prefetched(&[(0, 1000, 5000)], 0, 1000),
            Vec::<Range<u64>>::new()
        );
    }

    #[test]
    fn prefetch_reads_a_backward_jump_to_the_head_of_the_source() {
        // 元音源の始まりが出力の始まりより小さい要素 (出力 100 から元音源 0 から) の、出力 [100, 150) は元音源 [0, 50)。
        assert_eq!(
            prefetched(&[(0, 100, 0), (100, 900, 0)], 100, 150),
            vec![0..50]
        );
        assert_eq!(
            prefetched(&[(0, 100, 0), (100, 900, 0)], 90, 110),
            vec![90..100, 0..10]
        );
    }
}
