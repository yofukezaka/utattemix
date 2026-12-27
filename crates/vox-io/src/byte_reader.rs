//! バイト列を前から順に読む。

/// バイト列を先頭から順に読む。 足りなければ `None`。
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    /// `bytes` の先頭から読む。
    pub(crate) fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, position: 0 }
    }

    /// 次の `len` バイトを取り出す。 残りが足りなければ `None` で、位置は進めない。
    pub(crate) fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.position.checked_add(len)?;
        let slice = self.bytes.get(self.position..end)?;
        self.position = end;
        Some(slice)
    }

    /// リトルエンディアンの `u32` を読む。
    pub(crate) fn read_u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// リトルエンディアンの `u64` を読む。
    pub(crate) fn read_u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_returns_the_next_bytes_and_a_failure_does_not_move() {
        let mut reader = Reader::new(&[1, 2, 3]);
        assert_eq!(reader.take(2), Some(&[1, 2][..]));
        assert_eq!(reader.take(2), None);
        assert_eq!(reader.take(1), Some(&[3][..]));
    }

    #[test]
    fn take_does_not_overflow() {
        let mut reader = Reader::new(&[1, 2, 3]);
        assert_eq!(reader.take(1), Some(&[1][..]));
        assert_eq!(reader.take(usize::MAX), None);
    }

    #[test]
    fn read_u32_reads_four_bytes_in_little_endian() {
        assert_eq!(
            Reader::new(&[0x04, 0x03, 0x02, 0x01]).read_u32(),
            Some(0x0102_0304)
        );
        assert_eq!(Reader::new(&[0x04, 0x03, 0x02]).read_u32(), None);
    }

    #[test]
    fn read_u64_reads_eight_bytes_in_little_endian() {
        assert_eq!(
            Reader::new(&[8, 7, 6, 5, 4, 3, 2, 1]).read_u64(),
            Some(0x0102_0304_0506_0708)
        );
        assert_eq!(Reader::new(&[8, 7, 6, 5, 4, 3, 2]).read_u64(), None);
    }
}
