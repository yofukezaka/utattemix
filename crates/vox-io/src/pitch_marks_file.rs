//! ピッチマーク (`PitchMarks`) のファイル (`analysis\<ハッシュ>.bin`) の形式。
//!
//! 独自の単純なバイナリ形式で、すべてリトルエンディアン。 並びは次のとおり。
//! マジック `VOXPMRK1` (8 バイト)、形式の版 (u32 = 1)、サンプルレート・求め方の版 (u32 ×2)、
//! 音源のハッシュ (32 バイト)、解析のフレームの値のハッシュ (32 バイト)、マークの数 N (u64)、
//! マーク (u64 ×N。 元音源時刻で狭義に増える)。

use vox_model::{AnalysisHash, PitchMarks, PitchMarksHash, SourceFrame, SourceHash};

/// ファイルの先頭のマジック。
const MAGIC: &[u8; 8] = b"VOXPMRK1";
/// 形式の版。
const FORMAT_VERSION: u32 = 1;
/// ヘッダーの長さ (マジック 8 + 版 4 + サンプルレート・求め方の版 8 + ハッシュ 64 + マークの数 8)。
const HEADER_LEN: usize = 92;
/// 1 マークあたりのバイト数。
const BYTES_PER_MARK: usize = 8;
/// 受け付けるサンプルレートの下限。
const MIN_SAMPLE_RATE: u32 = 8000;
/// 受け付けるサンプルレートの上限。
const MAX_SAMPLE_RATE: u32 = 384_000;

/// `PitchMarks` をピッチマークのファイルのバイト列にする。 同じ値からはいつも同じバイト列になる。
pub fn encode_pitch_marks(marks: &PitchMarks) -> Vec<u8> {
    let count = marks.marks().len();
    let mut bytes = Vec::with_capacity(HEADER_LEN + BYTES_PER_MARK * count);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&marks.sample_rate().to_le_bytes());
    bytes.extend_from_slice(&marks.method_version().to_le_bytes());
    bytes.extend_from_slice(&marks.source().0);
    bytes.extend_from_slice(&marks.analysis().0);
    bytes.extend_from_slice(&(count as u64).to_le_bytes());
    for mark in marks.marks() {
        bytes.extend_from_slice(&mark.0.to_le_bytes());
    }
    bytes
}

/// ピッチマークのファイルのバイト列を読む。 壊れたファイルは `None`。 ファイルの名前との一致は見ない。
///
/// 壊れたファイルは、マジックが違う、形式の版が 1 でない、長さがヘッダーから決まる長さ
/// (92 + 8 × N バイト) と違う、サンプルレートが 8000 以上 384000 以下でない、マークが狭義に増えない
/// ものである。
pub fn decode_pitch_marks(bytes: &[u8]) -> Option<PitchMarks> {
    let mut reader = Reader { bytes, position: 0 };
    if reader.take(MAGIC.len())? != MAGIC {
        return None;
    }
    if reader.read_u32()? != FORMAT_VERSION {
        return None;
    }
    let sample_rate = reader.read_u32()?;
    let method_version = reader.read_u32()?;
    let source = SourceHash(reader.read_hash()?);
    let analysis = AnalysisHash(reader.read_hash()?);
    let count = usize::try_from(reader.read_u64()?).ok()?;
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return None;
    }
    let expected_len = count.checked_mul(BYTES_PER_MARK)?.checked_add(HEADER_LEN)?;
    if bytes.len() != expected_len {
        return None;
    }
    let (chunks, _) = reader
        .take(count.checked_mul(BYTES_PER_MARK)?)?
        .as_chunks::<8>();
    let marks = chunks
        .iter()
        .map(|chunk| SourceFrame(u64::from_le_bytes(*chunk)))
        .collect();
    PitchMarks::new(source, analysis, sample_rate, method_version, marks)
}

/// バイト列の blake3 を `PitchMarksHash` にする。
pub fn pitch_marks_hash(bytes: &[u8]) -> PitchMarksHash {
    PitchMarksHash(*blake3::hash(bytes).as_bytes())
}

/// ハッシュからピッチマークのファイルの名前 (`<64 桁の小文字の 16 進>.bin`) を作る。
pub fn pitch_marks_file_name(hash: &PitchMarksHash) -> String {
    format!("{hash}.bin")
}

/// バイト列を先頭から順に読む。 足りなければ `None`。
struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.position.checked_add(len)?;
        let slice = self.bytes.get(self.position..end)?;
        self.position = end;
        Some(slice)
    }

    fn read_u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn read_u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn read_hash(&mut self) -> Option<[u8; 32]> {
        self.take(32)?.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis_file::{ExistingAnalysisFile, check_existing_analysis_file};

    /// literal の値で組んだ `PitchMarks` (音源 `[1; 32]`、解析 `[2; 32]`、48000 Hz、版 1)。
    fn sample_marks() -> PitchMarks {
        let marks = PitchMarks::new(
            SourceHash([1; 32]),
            AnalysisHash([2; 32]),
            48000,
            1,
            vec![SourceFrame(100), SourceFrame(209), SourceFrame(318)],
        );
        assert!(marks.is_some());
        marks.expect("狭義に増える列")
    }

    /// 表の順と型に従い、literal の値から組み立てた期待のバイト列 (116 バイト)。
    fn expected_bytes() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXPMRK1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&48000u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&[1u8; 32]);
        bytes.extend_from_slice(&[2u8; 32]);
        bytes.extend_from_slice(&3u64.to_le_bytes());
        for mark in [100u64, 209, 318] {
            bytes.extend_from_slice(&mark.to_le_bytes());
        }
        bytes
    }

    // 正しいファイルの各部分の位置。
    const VERSION_AT: usize = 8;
    const SAMPLE_RATE_AT: usize = 12;
    const COUNT_AT: usize = 84;
    const MARKS_AT: usize = 92;

    /// 正しいバイト列を `change` で壊して読む。
    fn decode_changed(change: impl FnOnce(&mut Vec<u8>)) -> Option<PitchMarks> {
        let mut bytes = expected_bytes();
        change(&mut bytes);
        decode_pitch_marks(&bytes)
    }

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    /// blake3 の値は、期待のバイト列 (116 バイト) の外部で求めた literal。
    const EXPECTED_HASH_HEX: &str =
        "f9ba368b40728549edc6baed634201b1dd2fe936e4f9bb73cd952c48ade9c85f";

    #[test]
    fn expected_bytes_has_the_documented_layout_size() {
        let bytes = expected_bytes();
        assert_eq!(bytes.len(), 116);
        assert_eq!(bytes.len(), 92 + 24);
        assert_eq!(MARKS_AT + 24, bytes.len());
    }

    #[test]
    fn encode_writes_the_documented_layout() {
        assert_eq!(encode_pitch_marks(&sample_marks()), expected_bytes());
    }

    #[test]
    fn encode_is_deterministic() {
        let marks = sample_marks();
        assert_eq!(encode_pitch_marks(&marks), encode_pitch_marks(&marks));
    }

    #[test]
    fn decode_restores_every_value() {
        let decoded = decode_pitch_marks(&encode_pitch_marks(&sample_marks()));
        assert_eq!(decoded, Some(sample_marks()));
        assert_eq!(decode_changed(|_| {}), Some(sample_marks()));
    }

    #[test]
    fn decode_accepts_a_file_without_marks() {
        let empty = PitchMarks::new(SourceHash([1; 32]), AnalysisHash([2; 32]), 48000, 1, vec![]);
        assert!(empty.is_some());
        let empty = empty.expect("空の列");
        let bytes = encode_pitch_marks(&empty);
        assert_eq!(bytes.len(), HEADER_LEN);
        assert_eq!(decode_pitch_marks(&bytes), Some(empty));
    }

    #[test]
    fn decode_rejects_a_wrong_magic() {
        assert_eq!(decode_changed(|bytes| bytes[0] = b'W'), None);
        assert_eq!(decode_changed(|bytes| bytes[7] = b'2'), None);
    }

    #[test]
    fn decode_rejects_a_wrong_format_version() {
        assert_eq!(
            decode_changed(|bytes| put(bytes, VERSION_AT, &0u32.to_le_bytes())),
            None
        );
        assert_eq!(
            decode_changed(|bytes| put(bytes, VERSION_AT, &2u32.to_le_bytes())),
            None
        );
    }

    #[test]
    fn decode_rejects_a_length_that_differs_by_one_byte() {
        let shorter = decode_changed(|bytes| {
            bytes.pop();
        });
        assert_eq!(shorter, None);
        assert_eq!(decode_changed(|bytes| bytes.push(0)), None);
    }

    #[test]
    fn decode_rejects_a_truncated_header_and_empty_input() {
        assert_eq!(decode_pitch_marks(&[]), None);
        assert_eq!(decode_pitch_marks(&expected_bytes()[..91]), None);
    }

    #[test]
    fn decode_rejects_a_mark_count_that_does_not_match_the_length() {
        assert_eq!(
            decode_changed(|bytes| put(bytes, COUNT_AT, &2u64.to_le_bytes())),
            None
        );
        assert_eq!(
            decode_changed(|bytes| put(bytes, COUNT_AT, &4u64.to_le_bytes())),
            None
        );
        // 8N + 92 が (wrapping で) 116 に戻る N = 3 + 2^61 も、長さが合うものとして通さない
        let wrapping_count = 3u64 + (1u64 << 61);
        assert_eq!(wrapping_count.wrapping_mul(8).wrapping_add(92), 116);
        assert_eq!(
            decode_changed(|bytes| put(bytes, COUNT_AT, &wrapping_count.to_le_bytes())),
            None
        );
        // 長さの計算が溢れる値でも panic せず壊れたファイルになる
        assert_eq!(
            decode_changed(|bytes| put(bytes, COUNT_AT, &u64::MAX.to_le_bytes())),
            None
        );
    }

    #[test]
    fn decode_checks_the_sample_rate_range_on_both_sides() {
        let with_rate =
            |rate: u32| decode_changed(|bytes| put(bytes, SAMPLE_RATE_AT, &rate.to_le_bytes()));
        assert_eq!(with_rate(7999), None);
        assert!(with_rate(8000).is_some());
        assert!(with_rate(384_000).is_some());
        assert_eq!(with_rate(384_001), None);
    }

    #[test]
    fn decode_rejects_marks_that_do_not_strictly_increase() {
        // 等しい値
        assert_eq!(
            decode_changed(|bytes| put(bytes, MARKS_AT + 8, &100u64.to_le_bytes())),
            None
        );
        // 逆行
        assert_eq!(
            decode_changed(|bytes| put(bytes, MARKS_AT + 8, &99u64.to_le_bytes())),
            None
        );
        // 境界の他方: 1 だけ大きければ正しい
        let decoded = decode_changed(|bytes| put(bytes, MARKS_AT + 8, &101u64.to_le_bytes()));
        assert_eq!(
            decoded.as_ref().map(PitchMarks::marks),
            Some(&[SourceFrame(100), SourceFrame(101), SourceFrame(318)][..])
        );
        // 最後の 2 つの逆行
        assert_eq!(
            decode_changed(|bytes| put(bytes, MARKS_AT + 16, &209u64.to_le_bytes())),
            None
        );
    }

    #[test]
    fn pitch_marks_hash_is_the_blake3_of_the_bytes() {
        let hash = pitch_marks_hash(&expected_bytes());
        assert_eq!(hash.to_string(), EXPECTED_HASH_HEX);
        assert_eq!(
            hash,
            PitchMarksHash::from_hex(EXPECTED_HASH_HEX).expect("64 桁")
        );
        assert_ne!(hash, pitch_marks_hash(&expected_bytes()[1..]));
    }

    #[test]
    fn pitch_marks_file_name_is_64_lowercase_hex_and_bin() {
        assert_eq!(
            pitch_marks_file_name(&pitch_marks_hash(&expected_bytes())),
            format!("{EXPECTED_HASH_HEX}.bin")
        );
        assert_eq!(
            pitch_marks_file_name(&PitchMarksHash([0xab; 32])),
            format!("{}.bin", "ab".repeat(32))
        );
    }

    #[test]
    fn the_shared_existing_file_check_matches_pitch_marks_bytes_by_hash() {
        let hash = pitch_marks_hash(&expected_bytes());
        let matching = check_existing_analysis_file(true, || Ok(expected_bytes()), &hash.0);
        assert_eq!(matching, ExistingAnalysisFile::Matching);
        let mut changed = expected_bytes();
        changed[0] ^= 0x01;
        let mismatched = check_existing_analysis_file(true, || Ok(changed), &hash.0);
        assert_eq!(mismatched, ExistingAnalysisFile::Mismatched);
        let absent = check_existing_analysis_file(false, || panic!("読まない"), &hash.0);
        assert_eq!(absent, ExistingAnalysisFile::Absent);
    }
}
