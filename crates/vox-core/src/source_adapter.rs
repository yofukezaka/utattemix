//! vox-io・vox-render・vox-engine をつなぐ包み。
//!
//! vox-render はソースのサンプルを `SourceSamples` で、vox-engine はセグメントのサンプルを `SegmentSamples` で
//! 読む。 どちらも他のクレートの型に依存しないため、vox-core が `PcmMap` と `Segment` を包んで渡す。

use std::sync::Arc;

use vox_engine::SegmentSamples;
use vox_io::PcmMap;
use vox_model::FrameCount;
use vox_render::{RenderedSegment, Segment, SourceSamples};

/// vox-io の `PcmMap` (メモリマップしたソースのキャッシュ) を、vox-render が読む `SourceSamples` に包む。
pub(crate) struct PcmSource(pub(crate) Arc<PcmMap>);

// SAFETY: `Arc<PcmMap>` を持ち、マップは読み取り専用で、`PcmSource` が生きている間はマップも生きていて、
// 位置が変わらない。 内容が変わらないことは、`PcmMap::open` の SAFETY の前提 (ほかのプロセスがファイルを
// 書き換えない) に依る。 `PcmMap::samples` の長さはヘッダーのフレーム数 × チャンネル数で (`PcmMap` が開く
// ときにヘッダーの値とファイルの長さの一致を確かめる)、`frames()` と `channels()` も同じヘッダーの値を返す。
unsafe impl SourceSamples for PcmSource {
    fn interleaved(&self) -> &[f32] {
        self.0.samples()
    }

    fn channels(&self) -> u16 {
        self.0.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.0.sample_rate()
    }

    fn frames(&self) -> FrameCount {
        self.0.frames()
    }
}

/// vox-render の `Segment` を、vox-engine が読む `SegmentSamples` に包む。
///
/// サンプルの場所 (先頭と長さ) は作るときに 1 回だけ求め、読むたびにソースの API (`SourceSamples`) を
/// 呼ばない。 エンジンはセグメントだけを読み、ソースを直接は読まない (feature doc の RD4)。
pub(crate) struct SegmentView {
    // サンプルの置き場 (ソース) を生かしておくために持つ。
    segment: Arc<Segment>,
    samples: *const f32,
    len: usize,
}

// SAFETY: 指す先は `segment` が持つソースのサンプルである。 `SourceSamples` は `unsafe trait` で、実装は
// 「`interleaved` が同じ先頭と長さを返し、生きている間は場所も内容も変わらない」ことを `# Safety` の条件として
// 引き受けているため、`segment` が生きている間、指す先は読み取り専用で変わらない。 `Segment` は `Send + Sync`。
unsafe impl Send for SegmentView {}
unsafe impl Sync for SegmentView {}

impl SegmentView {
    pub(crate) fn new(segment: Arc<Segment>) -> SegmentView {
        let samples = segment.samples();
        let (samples, len) = (samples.as_ptr(), samples.len());
        SegmentView {
            segment,
            samples,
            len,
        }
    }
}

impl SegmentSamples for SegmentView {
    fn interleaved(&self) -> &[f32] {
        // SAFETY: `samples` と `len` は `Segment::samples` が返したスライスの先頭と長さで、`len` は境界を
        // 確かめたスライスの長さである。 その置き場 (`Segment` が持つ `Arc<dyn SourceSamples>`) は `segment`
        // が生かしている。 `SourceSamples` は `unsafe trait` で、実装は `# Safety` の条件として、`interleaved`
        // が同じ先頭と同じ長さのスライスを返し、オブジェクトが生きている間は場所も内容も変わらないことを
        // 引き受けている。 そのため、作るときに覚えた範囲は今も有効で、読み取り専用で変わらない。
        unsafe { std::slice::from_raw_parts(self.samples, self.len) }
    }

    fn channels(&self) -> u16 {
        self.segment.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.segment.sample_rate()
    }

    fn frames(&self) -> FrameCount {
        self.segment.frames()
    }
}

/// レンダリング結果を、vox-engine が読む `SegmentSamples` に包む。 サンプルは `range` の長さだけで、先頭が `range.start`
/// にあたる (`SegmentContent::Rendered`)。 チャンネル数とサンプルレートは音源のもの。
pub(crate) struct RenderedView {
    rendered: Arc<RenderedSegment>,
    channels: u16,
    sample_rate: u32,
}

impl RenderedView {
    pub(crate) fn new(
        rendered: Arc<RenderedSegment>,
        channels: u16,
        sample_rate: u32,
    ) -> RenderedView {
        RenderedView {
            rendered,
            channels,
            sample_rate,
        }
    }

    /// 包んでいるレンダリング結果。
    pub(crate) fn rendered(&self) -> &Arc<RenderedSegment> {
        &self.rendered
    }
}

impl SegmentSamples for RenderedView {
    fn interleaved(&self) -> &[f32] {
        &self.rendered.samples
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frames(&self) -> FrameCount {
        FrameCount((self.rendered.samples.len() / usize::from(self.channels.max(1))) as u64)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use vox_engine::{
        CompareRoute, Engine, EngineConfig, PlaybackSnapshot, TrackMix, TrackPlayback,
        TransportCommand,
    };
    use vox_model::{SourceFrame, SourceHash, SourceRange, TrackId};

    use super::*;
    use crate::source_segments::SourceSegments;

    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// サンプルの読み出し (`interleaved`) の回数を数える偽のソース。
    struct CountingSource {
        samples: Vec<f32>,
        reads: Arc<AtomicUsize>,
    }

    // SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の
    // 中身を返す。 `reads` (`AtomicUsize`) は数を数えるだけで、返すスライスに関わらない。
    // チャンネル数が 1 で、`frames()` が `Vec` の長さなので、長さは `frames() × channels()` になる。
    unsafe impl SourceSamples for CountingSource {
        fn interleaved(&self) -> &[f32] {
            self.reads.fetch_add(1, Ordering::SeqCst);
            &self.samples
        }

        fn channels(&self) -> u16 {
            1
        }

        fn sample_rate(&self) -> u32 {
            48000
        }

        fn frames(&self) -> FrameCount {
            FrameCount(self.samples.len() as u64)
        }
    }

    fn bits(values: &[f32]) -> Vec<u32> {
        values.iter().map(|value| value.to_bits()).collect()
    }

    /// RD1 のサンプル。
    fn rd1_samples() -> Vec<f32> {
        vec![0.0, -0.0, 0.5, -1.0, 1.5, 1.0e-40]
    }

    /// 2 チャンネルの出力の左だけを取り出す。
    fn left(interleaved: &[f32]) -> Vec<f32> {
        interleaved.iter().step_by(2).copied().collect()
    }

    #[test]
    fn segment_view_exposes_the_segment_samples_without_copying() {
        let reads = Arc::new(AtomicUsize::new(0));
        let source: Arc<dyn SourceSamples> = Arc::new(CountingSource {
            samples: rd1_samples(),
            reads,
        });
        let source_ptr = source.interleaved().as_ptr();
        let mut cache = SourceSegments::new();
        let segment = cache.get_or_create(SourceHash([1; 32]), source, span(2, 5));
        let view = SegmentView::new(segment);
        assert_eq!(view.interleaved().as_ptr(), source_ptr.wrapping_add(2));
        assert_eq!(
            bits(view.interleaved()),
            vec![0x3F00_0000, 0xBF80_0000, 0x3FC0_0000]
        );
        assert_eq!(view.frames(), FrameCount(3));
        assert_eq!(view.channels(), 1);
        assert_eq!(view.sample_rate(), 48000);
    }

    #[test]
    fn rendered_view_exposes_the_rendered_samples_without_copying() {
        let rendered = Arc::new(RenderedSegment {
            range: span(10, 12),
            samples: vec![0.5, -0.5, 1.0, -1.0],
        });
        let samples_ptr = rendered.samples.as_ptr();
        let view = RenderedView::new(rendered, 2, 44_100);
        assert_eq!(view.interleaved().as_ptr(), samples_ptr);
        assert_eq!(
            bits(view.interleaved()),
            vec![0x3F00_0000, 0xBF00_0000, 0x3F80_0000, 0xBF80_0000]
        );
        assert_eq!(view.frames(), FrameCount(2));
        assert_eq!(view.channels(), 2);
        assert_eq!(view.sample_rate(), 44_100);

        let mono = RenderedView::new(
            Arc::new(RenderedSegment {
                range: span(0, 3),
                samples: vec![0.0, 0.25, 0.5],
            }),
            1,
            48_000,
        );
        assert_eq!(mono.frames(), FrameCount(3));
    }

    /// 偽のデバイスの代わりに、エンジンのコールバックを直接呼んで 2 チャンネルの出力を返す。
    fn read(engine: &mut Engine, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0_f32; frames * 2];
        engine.process(&mut out, 2);
        out
    }

    #[test]
    fn rd4_the_engine_reads_only_the_segment_and_never_calls_the_source() {
        let reads = Arc::new(AtomicUsize::new(0));
        let source: Arc<dyn SourceSamples> = Arc::new(CountingSource {
            samples: rd1_samples(),
            reads: Arc::clone(&reads),
        });
        let mut cache = SourceSegments::new();
        let segment = cache.get_or_create(SourceHash([1; 32]), source, span(0, 6));
        let (mut engine, handle) = Engine::new(48000, EngineConfig::default());
        handle.swap_snapshot(Arc::new(PlaybackSnapshot {
            tracks: vec![TrackPlayback {
                track: TrackId(1),
                segments: TrackPlayback::whole_source(Arc::new(SegmentView::new(segment))),
                input_version: 1,
                mix: TrackMix::UNITY,
                uncorrected: None,
                compare: CompareRoute::Off,
            }],
        }));
        engine.process(&mut [], 2);
        // ソースを読んだのは、セグメントの場所を求めたとき (`SegmentView::new` の 1 回) だけ
        assert_eq!(reads.load(Ordering::SeqCst), 1);

        let play = TransportCommand::Play {
            range: None,
            start: 0,
        };
        let expected = vec![
            0x0000_0000,
            0x8000_0000,
            0x3F00_0000,
            0xBF80_0000,
            0x3FC0_0000,
            0x0001_16C2,
        ];
        handle.send(play).unwrap();
        let first = read(&mut engine, 6);
        assert_eq!(bits(&left(&first)), expected);
        handle.send(TransportCommand::Stop).unwrap();
        engine.process(&mut [], 2);
        handle.send(play).unwrap();
        let second = read(&mut engine, 6);
        assert_eq!(bits(&left(&second)), expected);

        assert_eq!(cache.render_count(), 1);
        // エンジンが 2 回の再生で読んだのはセグメントだけで、ソースの読み出しは増えない
        assert_eq!(reads.load(Ordering::SeqCst), 1);
    }
}
