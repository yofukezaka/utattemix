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
    /// 再生の終点 (範囲なしはプロジェクトの終端、範囲ありは b)。 ここで切り詰める。
    pub limit: u64,
    /// ループの折り返し先。
    pub wrap_to: u64,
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
/// 起点から 2 秒分を終点で切り詰める。 ループありで終点を越える分は、折り返し先から続ける (折り返しは 1 回まで)。
fn output_ranges(trigger: &PrefetchTrigger) -> [Option<Range<u64>>; 2] {
    let length = LOOKAHEAD_SECONDS * u64::from(trigger.output_rate);
    let end = trigger.start.saturating_add(length);
    let first = trigger.start..end.min(trigger.limit);
    let consumed = first.end.saturating_sub(first.start);
    let remaining = length - consumed;
    let second = if trigger.looping && remaining > 0 {
        trigger.wrap_to..trigger.wrap_to.saturating_add(remaining).min(trigger.limit)
    } else {
        0..0
    };
    [
        (!first.is_empty()).then_some(first),
        (!second.is_empty()).then_some(second),
    ]
}

/// セグメントの `range` (トラックのフレーム番号) のページを、1 ページにつき 1 回読む。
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
    /// を、すべてのトラックについて先読みして、読んだ範囲 (トラックのフレーム番号。 トラックの順に、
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
                        let part = converted.start.max(segment.output_start())
                            ..converted.end.min(segment.output_end());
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
