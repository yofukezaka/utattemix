//! テスト用の FLAC のバイト列を作る補助関数。 サブフレームは VERBATIM だけで、サンプルレートは 44100 Hz、16 bit 固定。

/// 合成する FLAC の指定。
pub(crate) struct FlacSpec {
    /// チャンネル数 (1〜8。 チャンネル割り当ては独立)。
    pub channels: u8,
    /// 1 フレームのサンプル数 (16〜256。 最小・最大ブロック長に同じ値を書く)。
    pub block_size: u16,
    /// フレームの数 (128 未満。 フレーム番号を 1 バイトで符号化する)。
    pub frames: usize,
    /// STREAMINFO に書く総サンプル数 (36 bit)。 0 は不明。
    pub total_samples_in_header: u64,
}

/// `frame` 番目のフレームの `index_in_frame` 番目のサンプルの、`channel` チャンネルの値。 値は全サンプルで一意。
///
/// 値は 1 チャンネルあたりの通し番号 n に対して `(n - 32) * 512 + channel * 64`。
/// i16 に収まる範囲は n < 96 (1 チャンネルあたりの総サンプル数が 96 未満) に限る。
pub(crate) fn flac_sample(
    spec: &FlacSpec,
    frame: usize,
    index_in_frame: usize,
    channel: usize,
) -> i16 {
    let n = frame * usize::from(spec.block_size) + index_in_frame;
    assert!(n < 96, "通し番号 {n} は i16 に収まらない (96 未満に限る)");
    assert!(channel < 8, "チャンネルは 0〜7");
    ((n as i16) - 32) * 512 + channel as i16 * 64
}

/// 組み立てた FLAC のバイト列と、各フレームの始まりの位置。
pub(crate) struct BuiltFlac {
    pub bytes: Vec<u8>,
    pub frame_offsets: Vec<usize>,
}

const SAMPLE_RATE: u32 = 44100;

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn stream_info(spec: &FlacSpec, is_last: bool) -> Vec<u8> {
    let mut block = vec![if is_last { 0x80 } else { 0x00 }, 0, 0, 34];
    block.extend_from_slice(&spec.block_size.to_be_bytes()); // 最小ブロック長
    block.extend_from_slice(&spec.block_size.to_be_bytes()); // 最大ブロック長
    block.extend_from_slice(&[0, 0, 0]); // 最小フレーム長 (不明)
    block.extend_from_slice(&[0, 0, 0]); // 最大フレーム長 (不明)
    // サンプルレート 20 bit、チャンネル数 - 1 が 3 bit、ビット数 - 1 が 5 bit、総サンプル数 36 bit
    let packed: u64 = (u64::from(SAMPLE_RATE) << 44)
        | (u64::from(spec.channels - 1) << 41)
        | (15u64 << 36)
        | (spec.total_samples_in_header & 0xF_FFFF_FFFF);
    block.extend_from_slice(&packed.to_be_bytes());
    block.extend_from_slice(&[0u8; 16]); // MD5 (なし)
    block
}

fn frame(spec: &FlacSpec, frame_index: usize) -> Vec<u8> {
    assert!(frame_index < 128, "フレーム番号は 1 バイトで符号化する");
    let mut bytes = vec![
        0xFF,
        0xF8,                                      // 同期、固定ブロック長
        0x69, // ブロック長コード 0b0110 (末尾の 8 bit)、サンプルレート 44.1 kHz
        ((spec.channels - 1) << 4) | (0b100 << 1), // チャンネル割り当て (独立)、16 bit
        frame_index as u8, // フレーム番号
        (spec.block_size - 1) as u8, // ブロック長 - 1
    ];
    bytes.push(crc8(&bytes));
    for channel in 0..usize::from(spec.channels) {
        bytes.push(0b0000_0010); // VERBATIM (種類 000001)、wasted bits なし
        for index in 0..usize::from(spec.block_size) {
            bytes.extend_from_slice(&flac_sample(spec, frame_index, index, channel).to_be_bytes());
        }
    }
    let crc = crc16(&bytes);
    bytes.extend_from_slice(&crc.to_be_bytes());
    bytes
}

/// `fLaC`、STREAMINFO、`padding` が空でなければ PADDING ブロック、フレーム列の順に組み立てる。
pub(crate) fn build_flac(spec: &FlacSpec, padding: &[u8]) -> BuiltFlac {
    let mut bytes = b"fLaC".to_vec();
    let has_padding = !padding.is_empty();
    bytes.extend_from_slice(&stream_info(spec, !has_padding));
    if has_padding {
        let len = padding.len() as u32;
        bytes.push(0x80 | 0x01); // 最後の metadata、PADDING
        bytes.extend_from_slice(&len.to_be_bytes()[1..]);
        bytes.extend_from_slice(padding);
    }
    let mut frame_offsets = Vec::new();
    for frame_index in 0..spec.frames {
        frame_offsets.push(bytes.len());
        bytes.extend_from_slice(&frame(spec, frame_index));
    }
    BuiltFlac {
        bytes,
        frame_offsets,
    }
}

/// `frame` 番目のフレームの最初のチャンネルのサンプルの 1 バイトを XOR 0x01 で変える。 CRC-16 が合わなくなる。
pub(crate) fn corrupt_frame(bytes: &mut [u8], built: &BuiltFlac, frame: usize) {
    // ヘッダー 6 バイト + CRC-8 の 1 バイト + サブフレームのヘッダー 1 バイト + 4
    bytes[built.frame_offsets[frame] + 7 + 1 + 4] ^= 0x01;
}
