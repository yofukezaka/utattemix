//! ピッチマーク (声の 1 周期ごとの基準点) のデータ型。
//!
//! ドキュメントの版 (`VocalAnalysis`) には入れない。 (音源のハッシュ、解析のフレームの値のハッシュ) の組で引く。

use std::fmt;

use crate::source::hex_digit;
use crate::{AnalysisHash, SourceFrame, SourceHash};

/// ピッチマークのファイルの内容のハッシュ (blake3 の 32 バイト)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PitchMarksHash(pub [u8; 32]);

impl fmt::Display for PitchMarksHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl PitchMarksHash {
    /// 64 桁の小文字 16 進数から作る。 桁数が違う、大文字を含む、16 進数でない文字を含む場合は `None`。
    pub fn from_hex(text: &str) -> Option<PitchMarksHash> {
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = (hex_digit(bytes[2 * index])? << 4) | hex_digit(bytes[2 * index + 1])?;
        }
        Some(PitchMarksHash(out))
    }
}

/// ピッチマークと、その作り元。
///
/// マークは元音源時刻 (`SourceFrame`) の狭義に増える列で、そうでない値は作れない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PitchMarks {
    source: SourceHash,
    analysis: AnalysisHash,
    sample_rate: u32,
    method_version: u32,
    marks: Vec<SourceFrame>,
}

impl PitchMarks {
    /// `marks` が狭義に増えない (等しい値、または逆行を含む) 列なら `None`。 空の列は作れる。
    pub fn new(
        source: SourceHash,
        analysis: AnalysisHash,
        sample_rate: u32,
        method_version: u32,
        marks: Vec<SourceFrame>,
    ) -> Option<PitchMarks> {
        let increasing = marks.windows(2).all(|pair| pair[0] < pair[1]);
        increasing.then_some(PitchMarks {
            source,
            analysis,
            sample_rate,
            method_version,
            marks,
        })
    }

    /// 求めた音源のハッシュ。
    pub fn source(&self) -> &SourceHash {
        &self.source
    }

    /// 求めるのに使った解析のフレームの値のハッシュ。
    pub fn analysis(&self) -> &AnalysisHash {
        &self.analysis
    }

    /// 音源のサンプルレート。
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// 求め方の版。
    pub fn method_version(&self) -> u32 {
        self.method_version
    }

    /// マーク (元音源時刻。 狭義に増える)。
    pub fn marks(&self) -> &[SourceFrame] {
        &self.marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(marks: Vec<u64>) -> Option<PitchMarks> {
        PitchMarks::new(
            SourceHash([1; 32]),
            AnalysisHash([2; 32]),
            48000,
            1,
            marks.into_iter().map(SourceFrame).collect(),
        )
    }

    #[test]
    fn new_accepts_strictly_increasing_marks_and_an_empty_list() {
        let marks = make(vec![10, 11]);
        assert_eq!(marks.as_ref().map(|m| m.marks().len()), Some(2));
        assert!(make(Vec::new()).is_some());
        assert!(make(vec![5]).is_some());
    }

    #[test]
    fn new_rejects_equal_and_decreasing_neighbours() {
        assert_eq!(make(vec![10, 10]), None);
        assert_eq!(make(vec![11, 10]), None);
        assert_eq!(make(vec![1, 5, 5, 9]), None);
        assert_eq!(make(vec![1, 5, 4, 9]), None);
    }

    #[test]
    fn accessors_return_what_was_given() {
        let marks = make(vec![100, 209, 318]);
        assert!(marks.is_some());
        let marks = marks.expect("狭義に増える列");
        assert_eq!(marks.source(), &SourceHash([1; 32]));
        assert_eq!(marks.analysis(), &AnalysisHash([2; 32]));
        assert_eq!(marks.sample_rate(), 48000);
        assert_eq!(marks.method_version(), 1);
        assert_eq!(
            marks.marks(),
            &[SourceFrame(100), SourceFrame(209), SourceFrame(318)]
        );
    }

    #[test]
    fn pitch_marks_hash_round_trips_lowercase_hex() {
        let text = "ab".repeat(32);
        let hash = PitchMarksHash::from_hex(&text);
        assert_eq!(hash, Some(PitchMarksHash([0xab; 32])));
        assert_eq!(PitchMarksHash([0xab; 32]).to_string(), text);
        let mut bytes = [0u8; 32];
        bytes[0] = 0x01;
        bytes[31] = 0xf0;
        assert_eq!(
            PitchMarksHash(bytes).to_string(),
            "01000000000000000000000000000000000000000000000000000000000000f0"
        );
        assert_eq!(
            PitchMarksHash::from_hex(
                "01000000000000000000000000000000000000000000000000000000000000f0"
            ),
            Some(PitchMarksHash(bytes))
        );
    }

    #[test]
    fn pitch_marks_hash_from_hex_rejects_wrong_length_uppercase_and_non_hex() {
        assert_eq!(PitchMarksHash::from_hex(&"a".repeat(63)), None);
        assert_eq!(PitchMarksHash::from_hex(&"a".repeat(65)), None);
        assert!(PitchMarksHash::from_hex(&"a".repeat(64)).is_some());
        assert_eq!(PitchMarksHash::from_hex(&"AB".repeat(32)), None);
        assert_eq!(
            PitchMarksHash::from_hex(&format!("{}A", "a".repeat(63))),
            None
        );
        assert_eq!(
            PitchMarksHash::from_hex(&format!("{}g", "a".repeat(63))),
            None
        );
        assert_eq!(PitchMarksHash::from_hex(""), None);
    }

    #[test]
    fn pitch_marks_hash_orders_by_bytes() {
        assert!(PitchMarksHash([0x01; 32]) < PitchMarksHash([0x02; 32]));
    }
}
