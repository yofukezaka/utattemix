//! セグメントのレンダリングキャッシュ。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use vox_model::SourceHash;

use crate::segment::{ClipRange, Segment, SourceSamples};

/// レンダリング処理のバージョン。 変えるとキャッシュのキーが変わる。
pub const ALGORITHM_VERSION: &str = "identity-1";

/// セグメントのキャッシュキー。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SegmentKey {
    pub source: SourceHash,
    pub range: ClipRange,
    pub algorithm: &'static str,
}

/// セグメントのキャッシュ。 同じキーは 2 回目以降レンダリングしない。
#[derive(Default)]
pub struct RenderCache {
    segments: HashMap<SegmentKey, Arc<Segment>>,
    render_count: u64,
}

impl RenderCache {
    pub fn new() -> RenderCache {
        RenderCache::default()
    }

    pub fn render(
        &mut self,
        source: SourceHash,
        data: Arc<dyn SourceSamples>,
        range: ClipRange,
    ) -> Arc<Segment> {
        let key = SegmentKey {
            source,
            range,
            algorithm: ALGORITHM_VERSION,
        };
        if let Some(segment) = self.segments.get(&key) {
            return Arc::clone(segment);
        }
        let segment = Arc::new(Segment::new(data, range));
        self.segments.insert(key, Arc::clone(&segment));
        self.render_count += 1;
        segment
    }

    /// レンダリングした回数 (キャッシュに当たった呼び出しは数えない)。
    pub fn render_count(&self) -> u64 {
        self.render_count
    }

    /// `keep` に含まれないソースのセグメントをすべて取り除く。
    /// ドキュメントの差し替えで、新しいドキュメントが参照しないソースのセグメントを
    /// 手放すために使う。 `render_count` は累計なので減らさない。
    pub fn retain_sources(&mut self, keep: &HashSet<SourceHash>) {
        self.segments.retain(|key, _| keep.contains(&key.source));
    }

    /// キャッシュにセグメントがあるソースの集合。
    pub fn cached_sources(&self) -> HashSet<SourceHash> {
        self.segments.keys().map(|key| key.source).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct VecSource {
        samples: Vec<f32>,
        channels: u16,
        sample_rate: u32,
    }

    impl VecSource {
        fn mono(samples: Vec<f32>) -> Arc<dyn SourceSamples> {
            Arc::new(VecSource {
                samples,
                channels: 1,
                sample_rate: 48000,
            })
        }
    }

    impl SourceSamples for VecSource {
        fn interleaved(&self) -> &[f32] {
            &self.samples
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn sample_rate(&self) -> u32 {
            self.sample_rate
        }
        fn frames(&self) -> u64 {
            (self.samples.len() / self.channels as usize) as u64
        }
    }

    fn rd1_source() -> Arc<dyn SourceSamples> {
        VecSource::mono(vec![0.0, -0.0, 0.5, -1.0, 1.5, 1.0e-40])
    }

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    #[test]
    fn rd1_identity_render_is_bit_exact() {
        let mut cache = RenderCache::new();
        let segment = cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
        assert_eq!(
            bits(segment.samples()),
            vec![
                0x0000_0000,
                0x8000_0000,
                0x3F00_0000,
                0xBF80_0000,
                0x3FC0_0000,
                0x0001_16C2
            ]
        );
        assert_eq!(segment.frames(), 6);
        assert_eq!(segment.channels(), 1);
        assert_eq!(segment.sample_rate(), 48000);
    }

    #[test]
    fn rd1_segment_references_source_without_copy() {
        let source = rd1_source();
        let source_ptr = source.interleaved().as_ptr();
        let mut cache = RenderCache::new();
        let segment = cache.render(hash(1), source, ClipRange { start: 0, end: 6 });
        assert_eq!(segment.samples().as_ptr(), source_ptr);
    }

    #[test]
    fn rd1_partial_range_is_a_slice_of_the_source() {
        let source = rd1_source();
        let source_ptr = source.interleaved().as_ptr();
        let mut cache = RenderCache::new();
        let segment = cache.render(hash(1), source, ClipRange { start: 2, end: 4 });
        assert_eq!(bits(segment.samples()), vec![0x3F00_0000, 0xBF80_0000]);
        assert_eq!(segment.frames(), 2);
        assert_eq!(segment.samples().as_ptr(), source_ptr.wrapping_add(2));
    }

    #[test]
    fn rd1_stereo_range_is_in_frames() {
        let source: Arc<dyn SourceSamples> = Arc::new(VecSource {
            samples: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            channels: 2,
            sample_rate: 44100,
        });
        let mut cache = RenderCache::new();
        let segment = cache.render(hash(1), source, ClipRange { start: 1, end: 3 });
        assert_eq!(segment.samples(), &[3.0, 4.0, 5.0, 6.0]);
        assert_eq!(segment.frames(), 2);
        assert_eq!(segment.channels(), 2);
    }

    #[test]
    fn rd1_range_end_beyond_source_is_clamped() {
        let mut cache = RenderCache::new();
        let segment = cache.render(hash(1), rd1_source(), ClipRange { start: 4, end: 7 });
        assert_eq!(segment.frames(), 2);
        assert_eq!(bits(segment.samples()), vec![0x3FC0_0000, 0x0001_16C2]);
        let empty = cache.render(hash(1), rd1_source(), ClipRange { start: 6, end: 6 });
        assert_eq!(empty.frames(), 0);
        assert!(empty.samples().is_empty());
    }

    #[test]
    fn rd2_same_key_renders_once() {
        let mut cache = RenderCache::new();
        let range = ClipRange { start: 0, end: 6 };
        let first = cache.render(hash(1), rd1_source(), range);
        let second = cache.render(hash(1), rd1_source(), range);
        assert_eq!(cache.render_count(), 1);
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn rd3_different_source_renders_again() {
        let mut cache = RenderCache::new();
        let range = ClipRange { start: 0, end: 6 };
        cache.render(hash(1), rd1_source(), range);
        let other = cache.render(
            hash(2),
            VecSource::mono(vec![0.25]),
            ClipRange { start: 0, end: 1 },
        );
        assert_eq!(cache.render_count(), 2);
        assert_eq!(bits(other.samples()), vec![0x3E80_0000]);
    }

    #[test]
    fn rd3_range_differing_by_one_frame_renders_again() {
        let mut cache = RenderCache::new();
        cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
        cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 5 });
        assert_eq!(cache.render_count(), 2);
        cache.render(hash(1), rd1_source(), ClipRange { start: 1, end: 6 });
        assert_eq!(cache.render_count(), 3);
    }

    #[test]
    fn rd3_key_carries_algorithm_version() {
        assert_eq!(ALGORITHM_VERSION, "identity-1");
    }

    #[test]
    fn t1_t2_kept_source_stays_and_dropped_source_goes() {
        let mut cache = RenderCache::new();
        let range = ClipRange { start: 0, end: 6 };
        let kept = cache.render(hash(1), rd1_source(), range);
        cache.render(hash(2), rd1_source(), range);
        assert_eq!(cache.render_count(), 2);

        cache.retain_sources(&HashSet::from([hash(1)]));

        assert_eq!(cache.cached_sources(), HashSet::from([hash(1)]));
        let again = cache.render(hash(1), rd1_source(), range);
        assert!(Arc::ptr_eq(&kept, &again));
        assert_eq!(cache.render_count(), 2);
        cache.render(hash(2), rd1_source(), range);
        assert_eq!(cache.render_count(), 3);
    }

    #[test]
    fn t3_all_ranges_of_a_source_follow_the_source() {
        let mut cache = RenderCache::new();
        for source in [hash(1), hash(2)] {
            cache.render(source, rd1_source(), ClipRange { start: 0, end: 6 });
            cache.render(source, rd1_source(), ClipRange { start: 2, end: 4 });
        }
        assert_eq!(cache.render_count(), 4);
        cache.retain_sources(&HashSet::from([hash(2)]));
        assert_eq!(cache.cached_sources(), HashSet::from([hash(2)]));
        cache.render(hash(2), rd1_source(), ClipRange { start: 0, end: 6 });
        cache.render(hash(2), rd1_source(), ClipRange { start: 2, end: 4 });
        assert_eq!(cache.render_count(), 4);
        cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
        cache.render(hash(1), rd1_source(), ClipRange { start: 2, end: 4 });
        assert_eq!(cache.render_count(), 6);
    }

    #[test]
    fn t4_empty_set_removes_everything() {
        let mut cache = RenderCache::new();
        cache.retain_sources(&HashSet::new()); // 空のキャッシュでも失敗しない
        assert_eq!(cache.cached_sources(), HashSet::new());
        cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
        cache.render(hash(2), rd1_source(), ClipRange { start: 0, end: 6 });
        assert_eq!(cache.cached_sources(), HashSet::from([hash(1), hash(2)]));
        cache.retain_sources(&HashSet::new());
        assert_eq!(cache.cached_sources(), HashSet::new());
    }

    #[test]
    fn t5_retain_does_not_decrease_render_count() {
        let mut cache = RenderCache::new();
        cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
        cache.render(hash(2), rd1_source(), ClipRange { start: 0, end: 6 });
        assert_eq!(cache.render_count(), 2);
        cache.retain_sources(&HashSet::new());
        assert_eq!(cache.render_count(), 2);
    }
}
