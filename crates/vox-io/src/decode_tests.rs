//! `DefaultDecoder` (WAV) と `check_format` のテスト。 期待値は feature doc の表の literal。

// feature doc の表の値 (例: 0.99999988079071044921875) をそのまま literal で書き、f32 で正確に表せることを読み手が確かめられるようにする
#![allow(clippy::excessive_precision)]

use std::io::Cursor;

use crate::decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, check_format};
use crate::error::{DecodeError, LoadError, SinkError};
use crate::test_wav::{fmt_extensible, fmt_plain, le_f32, le_i16, le_i24, le_i32, riff, wav};

/// `DefaultDecoder` の結果。
struct Decoded {
    format: AudioFormat,
    samples: Vec<f32>,
    /// `samples` の呼び出しごとの `bytes_read`。
    positions: Vec<u64>,
}

/// `format` で `check_format` を呼ぶ受け手 (Task 4 の読み込みの処理と同じ使い方)。
struct CheckingSink<'a> {
    file_name: &'a str,
    format_calls: usize,
    samples: Vec<f32>,
    positions: Vec<u64>,
}

impl DecodeSink for CheckingSink<'_> {
    fn format(&mut self, f: AudioFormat) -> Result<(), SinkError> {
        self.format_calls += 1;
        check_format(self.file_name, &f)?;
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        self.positions.push(bytes_read);
        Ok(())
    }
}

/// `DefaultDecoder` で読み、エラーは Task 4 と同じ規則で `LoadError` にする。
fn load(file_name: &str, bytes: Vec<u8>) -> Result<Decoded, LoadError> {
    let len = bytes.len() as u64;
    let mut sink = CheckingSink {
        file_name,
        format_calls: 0,
        samples: Vec::new(),
        positions: Vec::new(),
    };
    let result = DefaultDecoder.decode(&mut Cursor::new(bytes), len, &mut sink);
    match result {
        Ok(format) => {
            assert_eq!(sink.format_calls, 1, "format は 1 回だけ呼ぶ");
            Ok(Decoded {
                format,
                samples: sink.samples,
                positions: sink.positions,
            })
        }
        Err(DecodeError::Sink(SinkError::Load(e))) => Err(e),
        Err(DecodeError::Sink(SinkError::Cancelled)) => panic!("キャンセルは要求していない"),
        Err(DecodeError::Unsupported | DecodeError::Corrupt | DecodeError::Io(_)) => {
            Err(LoadError::DecodeFailed {
                file_name: file_name.to_string(),
            })
        }
    }
}

fn decode_failed(file_name: &str) -> LoadError {
    LoadError::DecodeFailed {
        file_name: file_name.to_string(),
    }
}

const L1_SAMPLES: [i16; 4] = [0, 16384, -32768, 32767];
const L1_EXPECTED: [f32; 4] = [0.0, 0.5, -1.0, 0.999969482421875];

fn pcm16(channels: u16, sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    wav(fmt_plain(1, channels, sample_rate, 16), le_i16(samples))
}

#[test]
fn l1_pcm16_mono_is_divided_by_2_pow_15() {
    let d = load("l1.wav", pcm16(1, 44100, &L1_SAMPLES)).unwrap();
    assert_eq!(d.samples, L1_EXPECTED);
    assert_eq!(
        d.format,
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
}

#[test]
fn l2_pcm24_stereo_is_divided_by_2_pow_23() {
    let bytes = wav(fmt_plain(1, 2, 48000, 24), le_i24(&[8388607, -8388608]));
    let d = load("l2.wav", bytes).unwrap();
    assert_eq!(d.samples, [0.99999988079071044921875, -1.0]);
    assert_eq!(
        d.format,
        AudioFormat {
            sample_rate: 48000,
            channels: 2
        }
    );
}

#[test]
fn l3_float32_values_are_unchanged() {
    let bytes = wav(fmt_plain(3, 1, 96000, 32), le_f32(&[0.25, -0.75, 1.5]));
    let d = load("l3.wav", bytes).unwrap();
    assert_eq!(d.samples, [0.25, -0.75, 1.5]);
    assert_eq!(d.format.sample_rate, 96000);
}

#[test]
fn l4_8000_hz_is_accepted() {
    let d = load("l4.wav", pcm16(1, 8000, &[1])).unwrap();
    assert_eq!(d.format.sample_rate, 8000);
}

#[test]
fn l5_7999_hz_is_unsupported_sample_rate() {
    let e = load("l5.wav", pcm16(1, 7999, &[1])).err().unwrap();
    assert_eq!(
        e,
        LoadError::UnsupportedSampleRate {
            file_name: "l5.wav".to_string(),
            sample_rate: 7999
        }
    );
}

#[test]
fn l6_384000_hz_is_accepted() {
    let d = load("l6.wav", pcm16(1, 384000, &[1])).unwrap();
    assert_eq!(d.format.sample_rate, 384000);
}

#[test]
fn l7_384001_hz_is_unsupported_sample_rate() {
    let e = load("l7.wav", pcm16(1, 384001, &[1])).err().unwrap();
    assert_eq!(
        e,
        LoadError::UnsupportedSampleRate {
            file_name: "l7.wav".to_string(),
            sample_rate: 384001
        }
    );
}

#[test]
fn l8_two_channels_are_accepted() {
    let d = load("l8.wav", pcm16(2, 44100, &[1, 2])).unwrap();
    assert_eq!(d.format.channels, 2);
    assert_eq!(d.samples.len(), 2);
}

#[test]
fn l9_three_channels_are_unsupported_channels() {
    let e = load("tri.wav", pcm16(3, 44100, &[1, 2, 3])).err().unwrap();
    assert_eq!(
        e,
        LoadError::UnsupportedChannels {
            file_name: "tri.wav".to_string(),
            channels: 3
        }
    );
}

#[test]
fn l20_8bit_i32_and_f64_are_decode_failed() {
    let u8_wav = wav(fmt_plain(1, 1, 44100, 8), vec![0x80]);
    let i32_wav = wav(fmt_plain(1, 1, 44100, 32), le_i32(&[1]));
    let f64_wav = wav(fmt_plain(3, 1, 44100, 64), 1.0f64.to_le_bytes().to_vec());
    assert_eq!(
        load("u8.wav", u8_wav).err().unwrap(),
        decode_failed("u8.wav")
    );
    assert_eq!(
        load("i32.wav", i32_wav).err().unwrap(),
        decode_failed("i32.wav")
    );
    assert_eq!(
        load("f64.wav", f64_wav).err().unwrap(),
        decode_failed("f64.wav")
    );
}

#[test]
fn l24_a_extensible_pcm16() {
    let bytes = wav(fmt_extensible(1, 1, 44100, 16, 16), le_i16(&L1_SAMPLES));
    let d = load("l24a.wav", bytes).unwrap();
    assert_eq!(d.samples, L1_EXPECTED);
    assert_eq!(d.format.sample_rate, 44100);
}

#[test]
fn l24_b_extensible_float32() {
    let bytes = wav(
        fmt_extensible(3, 1, 96000, 32, 32),
        le_f32(&[0.25, -0.75, 1.5]),
    );
    let d = load("l24b.wav", bytes).unwrap();
    assert_eq!(d.samples, [0.25, -0.75, 1.5]);
    assert_eq!(d.format.sample_rate, 96000);
}

#[test]
fn l24_c_extensible_container32_valid24_shifts_right_by_8() {
    let bytes = wav(
        fmt_extensible(1, 1, 44100, 32, 24),
        le_i32(&[0x7FFFFF00, i32::MIN, 0x40000001]),
    );
    let d = load("l24c.wav", bytes).unwrap();
    assert_eq!(d.samples, [0.99999988079071044921875, -1.0, 0.5]);
}

#[test]
fn l24_d_extensible_container24_valid20_shifts_right_by_4() {
    let bytes = wav(fmt_extensible(1, 1, 48000, 24, 20), le_i24(&[0x400000]));
    let d = load("l24d.wav", bytes).unwrap();
    assert_eq!(d.samples, [0.5]);
    assert_eq!(d.format.sample_rate, 48000);
}

/// C と V と 1 フレーム分のコンテナの値で、`WAVE_FORMAT_EXTENSIBLE` のモノラル・44100 Hz の WAV を作る。
fn l29_wav(container_bits: u16, valid_bits: u16, container_value: i32) -> Vec<u8> {
    let data = match container_bits {
        16 => le_i16(&[container_value as i16]),
        24 => le_i24(&[container_value]),
        32 => le_i32(&[container_value]),
        8 => vec![container_value as u8],
        _ => unreachable!(),
    };
    wav(
        fmt_extensible(1, 1, 44100, container_bits, valid_bits),
        data,
    )
}

#[test]
fn l29_accepted_combinations_decode_to_half() {
    // (C, V, コンテナの値)
    let cases: [(u16, u16, i32); 5] = [
        (32, 8, 0x4000_0000),
        (16, 16, 0x4000),
        (16, 8, 0x4000),
        (24, 24, 0x40_0000),
        (24, 8, 0x40_0000),
    ];
    for (c, v, value) in cases {
        let d = load("ok.wav", l29_wav(c, v, value))
            .unwrap_or_else(|e| panic!("C={c} V={v} が読めない: {e:?}"));
        assert_eq!(d.samples, [0.5], "C={c} V={v}");
    }
}

#[test]
fn l29_rejected_combinations_are_decode_failed() {
    // (C, V)
    let cases: [(u16, u16); 9] = [
        (32, 7),
        (32, 25),
        (32, 32),
        (16, 17),
        (24, 25),
        (24, 0),
        (16, 7),
        (24, 7),
        (8, 8),
    ];
    for (c, v) in cases {
        let e = load("bad.wav", l29_wav(c, v, 0))
            .err()
            .unwrap_or_else(|| panic!("C={c} V={v} が読めてしまった"));
        assert_eq!(e, decode_failed("bad.wav"), "C={c} V={v}");
    }
}

#[test]
fn l30_zero_byte_file_is_decode_failed_without_panic() {
    let e = load("zero.wav", Vec::new()).err().unwrap();
    assert_eq!(e, decode_failed("zero.wav"));
}

#[test]
fn l31_a_zero_channels_is_decode_failed() {
    let e = load("ch0.wav", pcm16(0, 44100, &[])).err().unwrap();
    assert_eq!(e, decode_failed("ch0.wav"));
}

#[test]
fn l31_b_three_channels_and_7999_hz_is_unsupported_channels() {
    let e = load("tri7999.wav", pcm16(3, 7999, &[1, 2, 3]))
        .err()
        .unwrap();
    assert_eq!(
        e,
        LoadError::UnsupportedChannels {
            file_name: "tri7999.wav".to_string(),
            channels: 3
        }
    );
}

#[test]
fn l31_c_three_channels_without_frames_is_unsupported_channels() {
    let e = load("tri0.wav", pcm16(3, 44100, &[])).err().unwrap();
    assert_eq!(
        e,
        LoadError::UnsupportedChannels {
            file_name: "tri0.wav".to_string(),
            channels: 3
        }
    );
}

#[test]
fn l31_d_stereo_7999_hz_is_unsupported_sample_rate() {
    let e = load("st7999.wav", pcm16(2, 7999, &[1, 2])).err().unwrap();
    assert_eq!(
        e,
        LoadError::UnsupportedSampleRate {
            file_name: "st7999.wav".to_string(),
            sample_rate: 7999
        }
    );
}

#[test]
fn l31_e_8bit_three_channels_is_decode_failed_before_channel_check() {
    let bytes = wav(fmt_plain(1, 3, 44100, 8), vec![1, 2, 3]);
    let e = load("u8tri.wav", bytes).err().unwrap();
    assert_eq!(e, decode_failed("u8tri.wav"));
}

#[test]
fn l31_f_stereo_7999_hz_without_frames_is_unsupported_sample_rate() {
    let e = load("st7999e.wav", pcm16(2, 7999, &[])).err().unwrap();
    assert_eq!(
        e,
        LoadError::UnsupportedSampleRate {
            file_name: "st7999e.wav".to_string(),
            sample_rate: 7999
        }
    );
}

#[test]
fn zero_frames_passes_format_check_and_returns_no_samples() {
    let d = load("empty.wav", pcm16(1, 44100, &[])).unwrap();
    assert_eq!(
        d.format,
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
    assert!(d.samples.is_empty());
    assert!(d.positions.is_empty());
}

#[test]
fn samples_are_delivered_in_chunks_with_increasing_byte_positions() {
    // 10000 フレーム。 データは 44 バイト目から 20000 バイト
    let source: Vec<i16> = (0..10000).map(|i| (i % 3000) as i16).collect();
    let d = load("long.wav", pcm16(1, 44100, &source)).unwrap();
    assert_eq!(d.samples.len(), 10000);
    assert_eq!(d.samples[2999], 0.091522216796875);
    assert_eq!(d.samples[3000], 0.0);
    assert!(d.positions.len() >= 2, "複数回に分けて渡す");
    assert!(d.positions.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(*d.positions.last().unwrap(), 20044);
}

#[test]
fn chunks_after_data_are_ignored_and_bytes_read_stops_at_data_end() {
    let bytes = riff(&[
        (b"fmt ", fmt_plain(1, 1, 44100, 16)),
        (b"data", le_i16(&L1_SAMPLES)),
        (b"LIST", vec![1, 2, 3, 4, 5]),
    ]);
    let d = load("tail.wav", bytes).unwrap();
    assert_eq!(d.samples, L1_EXPECTED);
    // RIFF ヘッダー 12 + fmt チャンク 24 + data ヘッダー 8 + データ 8 = 52
    assert_eq!(*d.positions.last().unwrap(), 52);
}

#[test]
fn unknown_chunks_with_odd_size_are_skipped_before_fmt_and_data() {
    let bytes = riff(&[
        (b"JUNK", vec![9; 3]),
        (b"fmt ", fmt_plain(1, 1, 44100, 16)),
        (b"LIST", vec![7; 5]),
        (b"data", le_i16(&L1_SAMPLES)),
    ]);
    let d = load("skip.wav", bytes).unwrap();
    assert_eq!(d.samples, L1_EXPECTED);
}

#[test]
fn data_before_fmt_is_decode_failed() {
    let bytes = riff(&[
        (b"data", le_i16(&L1_SAMPLES)),
        (b"fmt ", fmt_plain(1, 1, 44100, 16)),
    ]);
    assert_eq!(
        load("order.wav", bytes).err().unwrap(),
        decode_failed("order.wav")
    );
}

#[test]
fn missing_data_chunk_is_decode_failed() {
    let bytes = riff(&[(b"fmt ", fmt_plain(1, 1, 44100, 16))]);
    assert_eq!(
        load("nodata.wav", bytes).err().unwrap(),
        decode_failed("nodata.wav")
    );
}

#[test]
fn data_chunk_longer_than_file_is_decode_failed() {
    let mut bytes = pcm16(1, 44100, &L1_SAMPLES);
    bytes.truncate(bytes.len() - 3);
    assert_eq!(
        load("cut.wav", bytes).err().unwrap(),
        decode_failed("cut.wav")
    );
}

#[test]
fn extensible_with_unknown_subformat_guid_is_decode_failed() {
    let mut fmt = fmt_extensible(1, 1, 44100, 16, 16);
    fmt[39] = 0x70; // GUID の末尾を標準の値から変える
    let bytes = wav(fmt, le_i16(&L1_SAMPLES));
    assert_eq!(
        load("guid.wav", bytes).err().unwrap(),
        decode_failed("guid.wav")
    );
}

#[test]
fn extensible_float_with_16bit_container_is_decode_failed() {
    let bytes = wav(fmt_extensible(3, 1, 44100, 16, 16), le_i16(&[0]));
    assert_eq!(
        load("f16.wav", bytes).err().unwrap(),
        decode_failed("f16.wav")
    );
}

#[test]
fn compressed_wav_is_decode_failed() {
    // 形式 2 (MS ADPCM)
    let bytes = wav(fmt_plain(2, 1, 44100, 4), vec![0; 4]);
    assert_eq!(
        load("adpcm.wav", bytes).err().unwrap(),
        decode_failed("adpcm.wav")
    );
}

#[test]
fn non_audio_bytes_are_decode_failed_and_decoder_reports_unsupported() {
    let bytes = b"not audio".to_vec();
    assert_eq!(
        load("na.wav", bytes.clone()).err().unwrap(),
        decode_failed("na.wav")
    );
    let mut sink = CheckingSink {
        file_name: "na.wav",
        format_calls: 0,
        samples: Vec::new(),
        positions: Vec::new(),
    };
    let r = DefaultDecoder.decode(&mut Cursor::new(bytes), 9, &mut sink);
    assert!(matches!(r, Err(DecodeError::Unsupported)), "{r:?}");
}

#[test]
fn check_format_boundaries() {
    let check = |channels, sample_rate| {
        check_format(
            "x.wav",
            &AudioFormat {
                sample_rate,
                channels,
            },
        )
    };
    assert_eq!(check(1, 8000), Ok(()));
    assert_eq!(check(2, 384000), Ok(()));
    assert_eq!(
        check(1, 7999),
        Err(LoadError::UnsupportedSampleRate {
            file_name: "x.wav".to_string(),
            sample_rate: 7999
        })
    );
    assert_eq!(
        check(1, 384001),
        Err(LoadError::UnsupportedSampleRate {
            file_name: "x.wav".to_string(),
            sample_rate: 384001
        })
    );
    assert_eq!(check(0, 44100), Err(decode_failed("x.wav")));
    assert_eq!(check(0, 7999), Err(decode_failed("x.wav")));
    assert_eq!(
        check(3, 7999),
        Err(LoadError::UnsupportedChannels {
            file_name: "x.wav".to_string(),
            channels: 3
        })
    );
}
