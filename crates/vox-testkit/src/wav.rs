//! WAV のバイト列の組み立て。 44 バイトの標準のヘッダーのあとにリトルエンディアンのサンプルが続く。

/// 44 バイトのヘッダーとデータ本体からなる WAV。 `format` は整数が 1、float が 3。
fn wav(format: u16, channels: u16, sample_rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    let block_align = channels * (bits / 8);
    let data_len = data.len() as u32;
    let mut bytes = Vec::with_capacity(44 + data.len());
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&format.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * u32::from(block_align)).to_le_bytes());
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&bits.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.extend_from_slice(data);
    bytes
}

/// 16 bit 整数の WAV。
pub fn wav_pcm16(channels: u16, sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    wav(1, channels, sample_rate, 16, &data)
}

/// 24 bit 整数の WAV。 1 サンプルは下位 3 バイト。
///
/// # Panics
///
/// サンプルが `-8388608..=8388607` の外のとき。
pub fn wav_pcm24(channels: u16, sample_rate: u32, samples: &[i32]) -> Vec<u8> {
    let mut data = Vec::with_capacity(samples.len() * 3);
    for sample in samples {
        assert!(
            (-8_388_608..=8_388_607).contains(sample),
            "24 bit の範囲の外のサンプル: {sample}"
        );
        data.extend_from_slice(&sample.to_le_bytes()[..3]);
    }
    wav(1, channels, sample_rate, 24, &data)
}

/// 32-bit float の WAV。
pub fn wav_f32(channels: u16, sample_rate: u32, samples: &[f32]) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    wav(3, channels, sample_rate, 32, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    #[test]
    fn wav_pcm16_bytes() {
        let b = wav_pcm16(1, 44100, &[0, 16384, -32768, 32767]);
        assert_eq!(b.len(), 52);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(u32_at(&b, 4), 44);
        assert_eq!(&b[8..12], b"WAVE");
        assert_eq!(&b[12..16], b"fmt ");
        assert_eq!(u32_at(&b, 16), 16);
        assert_eq!(u16_at(&b, 20), 1);
        assert_eq!(u16_at(&b, 22), 1);
        assert_eq!(u32_at(&b, 24), 44100);
        assert_eq!(u32_at(&b, 28), 88200);
        assert_eq!(u16_at(&b, 32), 2);
        assert_eq!(u16_at(&b, 34), 16);
        assert_eq!(&b[36..40], b"data");
        assert_eq!(u32_at(&b, 40), 8);
        assert_eq!(
            &b[44..52],
            &[0x00, 0x00, 0x00, 0x40, 0x00, 0x80, 0xFF, 0x7F]
        );
        let s = wav_pcm16(2, 48000, &[1, -1]);
        assert_eq!(u16_at(&s, 32), 4);
        assert_eq!(u32_at(&s, 28), 192000);
    }

    #[test]
    fn wav_pcm24_bytes() {
        let b = wav_pcm24(1, 48000, &[-8388608, 8388607, 1, -1]);
        assert_eq!(b.len(), 56);
        assert_eq!(u16_at(&b, 20), 1);
        assert_eq!(u16_at(&b, 34), 24);
        assert_eq!(u16_at(&b, 32), 3);
        assert_eq!(u32_at(&b, 28), 144000);
        assert_eq!(u32_at(&b, 40), 12);
        assert_eq!(
            &b[44..56],
            &[
                0x00, 0x00, 0x80, 0xFF, 0xFF, 0x7F, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0xFF
            ]
        );
    }

    #[test]
    #[should_panic(expected = "24 bit の範囲の外のサンプル: 8388608")]
    fn wav_pcm24_rejects_above_the_maximum() {
        let _ = wav_pcm24(1, 48000, &[8388608]);
    }

    #[test]
    #[should_panic(expected = "24 bit の範囲の外のサンプル: -8388609")]
    fn wav_pcm24_rejects_below_the_minimum() {
        let _ = wav_pcm24(1, 48000, &[-8388609]);
    }

    #[test]
    fn wav_f32_bytes() {
        let b = wav_f32(2, 48000, &[1.0, -0.0]);
        assert_eq!(b.len(), 52);
        assert_eq!(u16_at(&b, 20), 3);
        assert_eq!(u16_at(&b, 34), 32);
        assert_eq!(u16_at(&b, 32), 8);
        assert_eq!(u32_at(&b, 28), 384000);
        assert_eq!(
            &b[44..52],
            &[0x00, 0x00, 0x80, 0x3F, 0x00, 0x00, 0x00, 0x80]
        );
    }
}
