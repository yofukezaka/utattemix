//! 32 バイトのハッシュと 16 進の文字列の変換。

use std::fmt;

/// 32 バイトを 64 桁の小文字 16 進数で書く。
pub(crate) fn write_hex(bytes: &[u8; 32], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for byte in bytes {
        write!(f, "{byte:02x}")?;
    }
    Ok(())
}

/// 64 桁の小文字 16 進数を読む。 桁数が違う、大文字を含む、16 進数でない文字を含む場合は `None`。
pub(crate) fn parse_hex(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = (hex_digit(bytes[2 * index])? << 4) | hex_digit(bytes[2 * index + 1])?;
    }
    Some(out)
}

/// 小文字の 16 進数 1 桁の値。
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `write_hex` で書く値。
    struct Hex([u8; 32]);

    impl fmt::Display for Hex {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write_hex(&self.0, f)
        }
    }

    #[test]
    fn write_hex_is_lowercase() {
        let mut bytes = [0u8; 32];
        bytes[0] = 0x0f;
        bytes[31] = 0xa0;
        let text = Hex(bytes).to_string();
        assert_eq!(
            text,
            "0f000000000000000000000000000000000000000000000000000000000000a0"
        );
        assert_eq!(parse_hex(&text), Some(bytes));
    }

    #[test]
    fn parse_hex_reads_exactly_64_lowercase_digits() {
        assert_eq!(parse_hex(&"0".repeat(63)), None);
        assert_eq!(parse_hex(&"0".repeat(64)), Some([0; 32]));
        assert_eq!(parse_hex(&"0".repeat(65)), None);

        let with_first = |first: &str| parse_hex(&format!("{first}{}", "0".repeat(63)));
        // 16 進の文字の隣の文字と、大文字
        for first in ["/", ":", "`", "g", "A", "F"] {
            assert_eq!(with_first(first), None, "{first}");
        }
        for (first, byte) in [("9", 0x90), ("a", 0xa0), ("f", 0xf0)] {
            assert_eq!(with_first(first).map(|out| out[0]), Some(byte), "{first}");
        }
    }
}
