//! レンダリングの単位 (セグメント) と、ソースのサンプルの読み出し口。

use std::sync::Arc;

use vox_model::{FrameCount, SourceFrame, SourceRange};

/// ソースのサンプルを読む口。 vox-core が vox-io の `PcmMap` を包んで実装する。
///
/// # Safety
///
/// 実装する側は、次の 3 つを守る。 `SegmentView` (vox-core) は `interleaved` が返したスライスの先頭と長さを
/// 覚えて、あとで生のポインタから読むため、破ると解放済み、または書き換え中のメモリを読む (未定義動作)。
///
/// - 同じオブジェクトに対して `interleaved` を何度呼んでも、同じ先頭のアドレスと同じ長さのスライスを返す。
/// - オブジェクトが生きている間 (drop されるまで)、そのメモリの場所と内容は変わらない (どこからも書き換えない)。
/// - スライスの長さは `frames() × channels()` である。
///
/// # Examples
///
/// `unsafe` を付けない `impl` はコンパイルできない。 次の 2 つの例は、`impl` の `unsafe` の有無以外を同じに
/// 保つこと。 安定版の rustdoc は `compile_fail` のエラーコード (E0200) を確かめないので、`unsafe` 以外の
/// 理由 (書き間違い) で失敗していないことは、2 つ目の `unsafe impl` の例が成功することで確かめる。
///
/// ```compile_fail,E0200
/// use vox_model::FrameCount;
/// use vox_render::SourceSamples;
///
/// struct Mono(Vec<f32>);
///
/// impl SourceSamples for Mono {
///     fn interleaved(&self) -> &[f32] {
///         &self.0
///     }
///     fn channels(&self) -> u16 {
///         1
///     }
///     fn sample_rate(&self) -> u32 {
///         48000
///     }
///     fn frames(&self) -> FrameCount {
///         FrameCount(self.0.len() as u64)
///     }
/// }
/// ```
///
/// `unsafe impl` で実装すると、コンパイルできる。
///
/// ```rust
/// use vox_model::FrameCount;
/// use vox_render::SourceSamples;
///
/// struct Mono(Vec<f32>);
///
/// // SAFETY: `Vec` は `&self` からは変えられず、`interleaved` は毎回同じ `Vec` の中身を返す。
/// // 長さは `frames() × channels()` (チャンネル数 1 で、`frames()` が `Vec` の長さ) である。
/// unsafe impl SourceSamples for Mono {
///     fn interleaved(&self) -> &[f32] {
///         &self.0
///     }
///     fn channels(&self) -> u16 {
///         1
///     }
///     fn sample_rate(&self) -> u32 {
///         48000
///     }
///     fn frames(&self) -> FrameCount {
///         FrameCount(self.0.len() as u64)
///     }
/// }
///
/// let source = Mono(vec![0.25, -0.5]);
/// assert_eq!(source.interleaved().as_ptr(), source.interleaved().as_ptr());
/// assert_eq!(source.interleaved().len(), 2);
/// ```
pub unsafe trait SourceSamples: Send + Sync {
    /// インターリーブされた全サンプル。
    fn interleaved(&self) -> &[f32];
    fn channels(&self) -> u16;
    fn sample_rate(&self) -> u32;
    /// フレーム数 (サンプル数 / チャンネル数)。
    fn frames(&self) -> FrameCount;
}

/// レンダリング済みの区間。 サンプルはコピーせず、ソースの範囲を参照する。
pub struct Segment {
    data: Arc<dyn SourceSamples>,
    range: SourceRange,
}

impl Segment {
    /// `range` はソースのフレーム数に収まるよう切り詰める。
    pub fn new(data: Arc<dyn SourceSamples>, range: SourceRange) -> Segment {
        let end = range.end.min(SourceFrame(data.frames().0));
        let start = range.start.min(end);
        Segment {
            data,
            range: SourceRange { start, end },
        }
    }

    /// セグメントのインターリーブされたサンプル。
    pub fn samples(&self) -> &[f32] {
        let channels = usize::from(self.data.channels());
        let start = self.range.start.0 as usize * channels;
        let end = self.range.end.0 as usize * channels;
        &self.data.interleaved()[start..end]
    }

    pub fn channels(&self) -> u16 {
        self.data.channels()
    }

    pub fn sample_rate(&self) -> u32 {
        self.data.sample_rate()
    }

    pub fn frames(&self) -> FrameCount {
        self.range.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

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

    // SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の
    // 中身を返す。 `frames()` は `len / channels` で、テストが渡すのはモノラル (`mono`) と 2 チャンネルの
    // 6 サンプルだけなので割り切れ、長さは `frames() × channels()` になる。
    unsafe impl SourceSamples for VecSource {
        fn interleaved(&self) -> &[f32] {
            &self.samples
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn sample_rate(&self) -> u32 {
            self.sample_rate
        }
        fn frames(&self) -> FrameCount {
            FrameCount((self.samples.len() / self.channels as usize) as u64)
        }
    }

    fn rd1_source() -> Arc<dyn SourceSamples> {
        VecSource::mono(vec![0.0, -0.0, 0.5, -1.0, 1.5, 1.0e-40])
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    #[test]
    fn rd1_identity_render_is_bit_exact() {
        let segment = Segment::new(rd1_source(), span(0, 6));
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
        assert_eq!(segment.frames(), FrameCount(6));
        assert_eq!(segment.channels(), 1);
        assert_eq!(segment.sample_rate(), 48000);
    }

    #[test]
    fn rd1_segment_references_source_without_copy() {
        let source = rd1_source();
        let source_ptr = source.interleaved().as_ptr();
        let segment = Segment::new(source, span(0, 6));
        assert_eq!(segment.samples().as_ptr(), source_ptr);
    }

    #[test]
    fn rd1_partial_range_is_a_slice_of_the_source() {
        let source = rd1_source();
        let source_ptr = source.interleaved().as_ptr();
        let segment = Segment::new(source, span(2, 4));
        assert_eq!(bits(segment.samples()), vec![0x3F00_0000, 0xBF80_0000]);
        assert_eq!(segment.frames(), FrameCount(2));
        assert_eq!(segment.samples().as_ptr(), source_ptr.wrapping_add(2));
    }

    #[test]
    fn rd1_stereo_range_is_in_frames() {
        let source: Arc<dyn SourceSamples> = Arc::new(VecSource {
            samples: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            channels: 2,
            sample_rate: 44100,
        });
        let segment = Segment::new(source, span(1, 3));
        assert_eq!(segment.samples(), &[3.0, 4.0, 5.0, 6.0]);
        assert_eq!(segment.frames(), FrameCount(2));
        assert_eq!(segment.channels(), 2);
    }

    #[test]
    fn rd1_range_end_beyond_source_is_clamped() {
        let segment = Segment::new(rd1_source(), span(4, 7));
        assert_eq!(segment.frames(), FrameCount(2));
        assert_eq!(bits(segment.samples()), vec![0x3FC0_0000, 0x0001_16C2]);
        let empty = Segment::new(rd1_source(), span(6, 6));
        assert_eq!(empty.frames(), FrameCount(0));
        assert!(empty.samples().is_empty());
    }
}
