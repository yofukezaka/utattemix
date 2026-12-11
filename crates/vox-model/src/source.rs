//! 読み込んだ音源の識別子とメタデータ。

use std::fmt;
use std::path::PathBuf;

use crate::time::FrameCount;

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

impl SourceHash {
    /// 64 桁の小文字 16 進数から作る。 桁数が違う、大文字を含む、16 進数でない文字を含む場合は `None`。
    pub fn from_hex(text: &str) -> Option<SourceHash> {
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = (hex_digit(bytes[2 * index])? << 4) | hex_digit(bytes[2 * index + 1])?;
        }
        Some(SourceHash(out))
    }
}

/// 小文字の 16 進数 1 桁の値。
pub(crate) fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// 読み込んだ音源 (ソース) の情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub hash: SourceHash,
    pub path: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: FrameCount,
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

    const HEX_01_AND_F0: &str = "01000000000000000000000000000000000000000000000000000000000000f0";

    #[test]
    fn from_hex_reads_64_lowercase_hex_digits() {
        let mut bytes = [0u8; 32];
        bytes[0] = 0x01;
        bytes[31] = 0xf0;
        assert_eq!(SourceHash::from_hex(HEX_01_AND_F0), Some(SourceHash(bytes)));
        assert_eq!(
            SourceHash::from_hex(&"ab".repeat(32)),
            Some(SourceHash([0xab; 32]))
        );
    }

    #[test]
    fn from_hex_rejects_uppercase_wrong_length_and_non_hex() {
        assert_eq!(SourceHash::from_hex(&"AB".repeat(32)), None);
        assert_eq!(SourceHash::from_hex(&"ab".repeat(31)), None);
        assert_eq!(SourceHash::from_hex(&format!("{}a", "ab".repeat(31))), None);
        assert_eq!(SourceHash::from_hex(&format!("{}a", "ab".repeat(32))), None);
        assert_eq!(SourceHash::from_hex(&format!("{}g", "a".repeat(63))), None);
        assert_eq!(SourceHash::from_hex(""), None);
        // 全角など、バイト数は 64 でも 16 進数でない文字
        assert_eq!(SourceHash::from_hex(&format!("{}é", "a".repeat(62))), None);
    }

    #[test]
    fn from_hex_is_the_inverse_of_display() {
        let hash = SourceHash([0x5a; 32]);
        assert_eq!(SourceHash::from_hex(&hash.to_string()), Some(hash));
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
