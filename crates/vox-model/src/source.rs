//! 読み込んだ音源の識別子とメタデータ。

use std::fmt;
use std::path::PathBuf;

/// 音源の内容のハッシュ (blake3 の 32 バイト)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceHash(pub [u8; 32]);

impl fmt::Display for SourceHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// 読み込んだ音源 (ソース) の情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub hash: SourceHash,
    pub path: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_repeated_ab_is_64_lowercase_hex_digits() {
        let hash = SourceHash([0xab; 32]);
        assert_eq!(
            hash.to_string(),
            "abababababababababababababababababababababababababababababababab"
        );
    }

    #[test]
    fn display_pads_small_bytes_with_leading_zero() {
        let mut bytes = [0u8; 32];
        bytes[0] = 0x01;
        bytes[31] = 0xf0;
        assert_eq!(
            SourceHash(bytes).to_string(),
            "01000000000000000000000000000000000000000000000000000000000000f0"
        );
    }
}
