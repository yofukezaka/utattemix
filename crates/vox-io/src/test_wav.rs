//! テスト用の WAV のバイト列を作る補助関数。

/// チャンク (識別子、本体) を並べて RIFF/WAVE のバイト列にする。 本体が奇数バイトなら 1 バイトのパディングを足す。
pub(crate) fn riff(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut body = b"WAVE".to_vec();
    for (id, data) in chunks {
        body.extend_from_slice(*id);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// `fmt ` チャンクの本体 (16 バイト)。 `tag` は 1 (PCM)、3 (IEEE float) など。
pub(crate) fn fmt_plain(tag: u16, channels: u16, sample_rate: u32, bits: u16) -> Vec<u8> {
    let block_align = channels * (bits / 8);
    let mut out = Vec::new();
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * u32::from(block_align)).to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out
}

/// `WAVE_FORMAT_EXTENSIBLE` の `fmt ` チャンクの本体 (40 バイト)。 `sub_tag` はサブフォーマット (1 = PCM、3 = IEEE float)。
pub(crate) fn fmt_extensible(
    sub_tag: u16,
    channels: u16,
    sample_rate: u32,
    container_bits: u16,
    valid_bits: u16,
) -> Vec<u8> {
    let mut out = fmt_plain(0xFFFE, channels, sample_rate, container_bits);
    out.extend_from_slice(&22u16.to_le_bytes()); // cbSize
    out.extend_from_slice(&valid_bits.to_le_bytes()); // wValidBitsPerSample
    out.extend_from_slice(&0u32.to_le_bytes()); // dwChannelMask
    out.extend_from_slice(&sub_tag.to_le_bytes()); // SubFormat GUID の先頭 2 バイト
    out.extend_from_slice(&[
        0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
    ]);
    out
}

/// `fmt ` と `data` だけの WAV。
pub(crate) fn wav(fmt: Vec<u8>, data: Vec<u8>) -> Vec<u8> {
    riff(&[(b"fmt ", fmt), (b"data", data)])
}

pub(crate) fn le_i16(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// 24 bit のリトルエンディアン (値の下位 3 バイト)。
pub(crate) fn le_i24(values: &[i32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| v.to_le_bytes()[..3].to_vec())
        .collect()
}

pub(crate) fn le_i32(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub(crate) fn le_f32(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
