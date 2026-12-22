//! 整数化 (vox-dsp) → WAV の書き込み (vox-io) → 読み込み (vox-io) の往復 (f145 の検証項目 W4)。
//!
//! vox-dsp と vox-io は互いに依存しないので、両方に依存する vox-core でつないで確かめる。
//! 整数 PCM を読んだ値 (整数 ÷ 2^(N−1)) は、ディザのオンとオフのどちらでも、書き出して読み直すと
//! ビット単位で同じ値になる。

use std::convert::Infallible;
use std::fs::File;
use std::path::Path;

use vox_dsp::{IntDepth, Quantizer};
use vox_io::{
    AudioFormat, DecodeSink, Decoder, DefaultDecoder, RealFileOps, SinkError, WavFormat,
    WavSamples, WavSpec, export_wav,
};
use vox_testkit::TempDir;

const SAMPLE_RATE: u32 = 48_000;

/// 読み込んだサンプルをすべて集める受け手。
#[derive(Default)]
struct Collect {
    samples: Vec<f32>,
}

impl DecodeSink for Collect {
    fn format(&mut self, _: AudioFormat) -> Result<(), SinkError> {
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// モノラルの整数のサンプルを `dest` に書く。
fn write_mono(dest: &Path, format: WavFormat, integers: &[i32]) {
    let spec = WavSpec {
        sample_rate: SAMPLE_RATE,
        channels: 1,
        format,
        frames: integers.len() as u64,
    };
    let result = export_wav::<Infallible>(
        &RealFileOps,
        dest,
        &spec,
        |writer| {
            writer.write(WavSamples::Int(integers))?;
            Ok(())
        },
        || Ok(()),
        &|_, _| {},
    );
    assert!(result.is_ok(), "書き出せる: {result:?}");
}

fn read_wav(path: &Path) -> (AudioFormat, Vec<f32>) {
    let mut file = File::open(path).expect("書いたファイルを開ける");
    let len = file.metadata().expect("大きさを調べられる").len();
    let mut sink = Collect::default();
    let format = DefaultDecoder
        .decode(&mut file, len, &mut sink)
        .expect("書いたファイルを読める");
    (format, sink.samples)
}

/// `samples` を整数にして書き出し、読み直した値が `samples` とビット単位で同じことを確かめる。
fn assert_round_trip(depth: IntDepth, format: WavFormat, samples: &[f32]) {
    let dir = TempDir::new("wav-export-roundtrip");
    let dest = dir.path().join("out.wav");
    for dither in [false, true] {
        let mut integers = Vec::new();
        Quantizer::new(depth, 1, dither).quantize(0, samples, &mut integers);
        write_mono(&dest, format, &integers);

        let (read_format, decoded) = read_wav(&dest);
        assert_eq!(
            read_format,
            AudioFormat {
                sample_rate: SAMPLE_RATE,
                channels: 1
            }
        );
        assert_eq!(decoded.len(), samples.len(), "dither {dither}");
        // 全部の値を並べて表示しないように、初めに違う所だけを取り出す (番号, 元の値, 読んだ値)
        let first_difference = samples
            .iter()
            .zip(&decoded)
            .enumerate()
            .find(|(_, (before, after))| before.to_bits() != after.to_bits())
            .map(|(index, (&before, &after))| (index, before, after));
        assert_eq!(first_difference, None, "dither {dither}");
    }
}

#[test]
fn w4_every_16_bit_value_survives_the_round_trip() {
    let samples: Vec<f32> = (-32_768..=32_767)
        .map(|k: i32| k as f32 / 32_768.0)
        .collect();
    assert_eq!(samples.len(), 65_536);
    assert_round_trip(IntDepth::Bits16, WavFormat::Int16, &samples);
}

#[test]
fn w4_24_bit_values_survive_the_round_trip() {
    // 両端、0、それぞれの隣と、全体を 4,099 おきに取った値
    let ends_and_zero = [-8_388_608, -8_388_607, -1, 0, 1, 8_388_606, 8_388_607_i32];
    let samples: Vec<f32> = ends_and_zero
        .into_iter()
        .chain((-8_388_608..=8_388_607).step_by(4_099))
        .map(|k| k as f32 / 8_388_608.0)
        .collect();
    assert_round_trip(IntDepth::Bits24, WavFormat::Int24, &samples);
}
