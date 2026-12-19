//! 音源を参照するセグメントの台帳。
//!
//! 音源全体を参照するセグメント (サンプルをコピーしない) を `(SourceHash, SourceRange)` ごとに 1 つ作って
//! 使い回し、ドキュメントの差し替えで参照されなくなった音源のものを捨てる。 レンダリング結果の LRU
//! (`vox_render::RenderCache`) とは別。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use vox_model::{SourceHash, SourceRange};
use vox_render::{Segment, SourceSamples};

/// 音源を参照するセグメントの台帳。
#[derive(Default)]
pub(crate) struct SourceSegments {
    segments: HashMap<(SourceHash, SourceRange), Arc<Segment>>,
    render_count: u64,
}

impl SourceSegments {
    pub(crate) fn new() -> SourceSegments {
        SourceSegments::default()
    }

    /// `(source, range)` のセグメント。 なければ `data` から作って台帳に入れる。
    pub(crate) fn get_or_create(
        &mut self,
        source: SourceHash,
        data: Arc<dyn SourceSamples>,
        range: SourceRange,
    ) -> Arc<Segment> {
        let key = (source, range);
        if let Some(segment) = self.segments.get(&key) {
            return Arc::clone(segment);
        }
        let segment = Arc::new(Segment::new(data, range));
        self.segments.insert(key, Arc::clone(&segment));
        self.render_count += 1;
        segment
    }

    /// セグメントを作った回数の累計 (台帳に当たった呼び出しは数えない)。
    pub(crate) fn render_count(&self) -> u64 {
        self.render_count
    }

    /// `keep` に含まれないソースのセグメントをすべて取り除く。 `render_count` は累計なので減らさない。
    pub(crate) fn retain_sources(&mut self, keep: &HashSet<SourceHash>) {
        self.segments.retain(|(source, _), _| keep.contains(source));
    }

    /// 台帳にセグメントがあるソースの集合 (テスト用)。
    #[cfg(test)]
    pub(crate) fn cached_sources(&self) -> HashSet<SourceHash> {
        self.segments.keys().map(|(source, _)| *source).collect()
    }
}

#[cfg(test)]
mod tests {
    use vox_model::{FrameCount, SourceFrame};

    use super::*;

    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    struct VecSource(Vec<f32>);

    // SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す。
    // チャンネル数が 1 で、`frames()` が `Vec` の長さなので、長さは `frames() × channels()` になる。
    unsafe impl SourceSamples for VecSource {
        fn interleaved(&self) -> &[f32] {
            &self.0
        }
        fn channels(&self) -> u16 {
            1
        }
        fn sample_rate(&self) -> u32 {
            48000
        }
        fn frames(&self) -> FrameCount {
            FrameCount(self.0.len() as u64)
        }
    }

    fn data() -> Arc<dyn SourceSamples> {
        Arc::new(VecSource(vec![0.0, 0.5, -1.0, 1.5]))
    }

    #[test]
    fn the_same_source_and_range_is_created_once() {
        let mut segments = SourceSegments::new();
        let first = segments.get_or_create(hash(1), data(), span(0, 4));
        let second = segments.get_or_create(hash(1), data(), span(0, 4));
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(segments.render_count(), 1);
        assert_eq!(first.samples(), &[0.0, 0.5, -1.0, 1.5]);
    }

    #[test]
    fn a_different_source_or_range_is_created_again() {
        let mut segments = SourceSegments::new();
        segments.get_or_create(hash(1), data(), span(0, 4));
        segments.get_or_create(hash(2), data(), span(0, 4));
        assert_eq!(segments.render_count(), 2);
        let partial = segments.get_or_create(hash(1), data(), span(1, 3));
        assert_eq!(segments.render_count(), 3);
        assert_eq!(partial.samples(), &[0.5, -1.0]);
        segments.get_or_create(hash(1), data(), span(1, 4));
        assert_eq!(segments.render_count(), 4);
    }

    #[test]
    fn retain_drops_the_segments_of_sources_not_kept() {
        let mut segments = SourceSegments::new();
        let kept = segments.get_or_create(hash(1), data(), span(0, 4));
        segments.get_or_create(hash(1), data(), span(1, 3));
        segments.get_or_create(hash(2), data(), span(0, 4));
        assert_eq!(segments.cached_sources(), HashSet::from([hash(1), hash(2)]));

        segments.retain_sources(&HashSet::from([hash(1)]));

        assert_eq!(segments.cached_sources(), HashSet::from([hash(1)]));
        let again = segments.get_or_create(hash(1), data(), span(0, 4));
        assert!(Arc::ptr_eq(&kept, &again));
        assert_eq!(segments.render_count(), 3);
        segments.get_or_create(hash(2), data(), span(0, 4));
        assert_eq!(segments.render_count(), 4);
    }

    #[test]
    fn retain_with_an_empty_set_removes_everything_and_keeps_the_count() {
        let mut segments = SourceSegments::new();
        segments.retain_sources(&HashSet::new()); // 空の台帳でも失敗しない
        assert_eq!(segments.cached_sources(), HashSet::new());
        segments.get_or_create(hash(1), data(), span(0, 4));
        segments.get_or_create(hash(2), data(), span(0, 4));
        segments.retain_sources(&HashSet::new());
        assert_eq!(segments.cached_sources(), HashSet::new());
        assert_eq!(segments.render_count(), 2);
    }
}
