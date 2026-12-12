//! 解析のフレームの値 (`AnalysisFrames`) のファイル (`analysis\<ハッシュ>.bin`) の形式。
//!
//! 独自の単純なバイナリ形式で、すべてリトルエンディアン。 並びは次のとおり。
//! マジック `VOXANLS1` (8 バイト)、形式の版 (u32 = 1)、サンプルレート・ホップ・解析の手法の版
//! (u32 ×3)、フレームの数 N (u64)、F0 (f64 ×N、値なしは NaN)、ドリフト (f64 ×N、値なしは NaN)、
//! 有声確率 (f32 ×N)、音量 (f32 ×N)、区別 (u8 ×N。 0: `Silence`、1: `Unvoiced`、2: `Voiced`)。

use vox_model::{AnalysisFrames, AnalysisHash, Cents, FrameClass};

/// プロジェクトのフォルダの中の、解析結果のファイルを置くフォルダの名前。
pub const ANALYSIS_DIR: &str = "analysis";

/// ファイルの先頭のマジック。
const MAGIC: &[u8; 8] = b"VOXANLS1";
/// 形式の版。
const FORMAT_VERSION: u32 = 1;
/// ヘッダーの長さ (マジック 8 + 版 4 + サンプルレート・ホップ・手法の版 12 + フレーム数 8)。
const HEADER_LEN: usize = 32;
/// 1 フレームあたりのバイト数 (F0 8 + ドリフト 8 + 有声確率 4 + 音量 4 + 区別 1)。
const BYTES_PER_FRAME: usize = 25;
/// 受け付けるサンプルレートの下限。
const MIN_SAMPLE_RATE: u32 = 8000;
/// 受け付けるサンプルレートの上限。
const MAX_SAMPLE_RATE: u32 = 384_000;

/// `AnalysisFrames` を解析結果のファイルのバイト列にする。 同じ値からはいつも同じバイト列になる。
pub fn encode_analysis_frames(frames: &AnalysisFrames) -> Vec<u8> {
    let count = frames.len();
    let mut bytes = Vec::with_capacity(HEADER_LEN + BYTES_PER_FRAME * count);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&frames.sample_rate().to_le_bytes());
    bytes.extend_from_slice(&frames.hop().to_le_bytes());
    bytes.extend_from_slice(&frames.method_version().to_le_bytes());
    bytes.extend_from_slice(&(count as u64).to_le_bytes());
    for column in [frames.f0(), frames.drift()] {
        for value in column {
            let cents = value.map_or(f64::NAN, |cents| cents.0);
            bytes.extend_from_slice(&cents.to_le_bytes());
        }
    }
    for probability in frames.voiced_probability() {
        bytes.extend_from_slice(&probability.to_le_bytes());
    }
    for loudness in frames.loudness_db() {
        bytes.extend_from_slice(&loudness.to_le_bytes());
    }
    bytes.extend(frames.class().iter().map(|class| class_to_byte(*class)));
    bytes
}

/// 解析結果のファイルのバイト列を読む。 壊れたファイルは `None`。 ファイルの名前との一致は見ない。
///
/// 壊れたファイルは、マジックが違う、形式の版が 1 でない、長さがヘッダーから決まる長さと違う、
/// サンプルレートが 8000 以上 384000 以下でない、区別の値が 0〜2 でない、のほか、
/// `AnalysisFrames::new` が受け付けない値 (ホップ 0、F0 と区別の不一致、F0 とドリフトの ±∞、
/// 有声確率の範囲外と NaN、音量の NaN と ±∞) を持つもの。 F0 とドリフトの `f64::NAN` のビット列は値なしになる。
/// `f64::NAN` と違うビット列の NaN は壊れたファイルとする (書き直すとバイト列とハッシュが変わるため)。
pub fn decode_analysis_frames(bytes: &[u8]) -> Option<AnalysisFrames> {
    let mut reader = Reader { bytes, position: 0 };
    if reader.take(MAGIC.len())? != MAGIC {
        return None;
    }
    if reader.read_u32()? != FORMAT_VERSION {
        return None;
    }
    let sample_rate = reader.read_u32()?;
    let hop = reader.read_u32()?;
    let method_version = reader.read_u32()?;
    let count = usize::try_from(reader.read_u64()?).ok()?;
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return None;
    }
    let expected_len = count
        .checked_mul(BYTES_PER_FRAME)?
        .checked_add(HEADER_LEN)?;
    if bytes.len() != expected_len {
        return None;
    }
    let f0 = reader.read_cents_column(count)?;
    let drift = reader.read_cents_column(count)?;
    let voiced_probability = reader.read_f32_column(count)?;
    let loudness_db = reader.read_f32_column(count)?;
    let class = reader
        .take(count)?
        .iter()
        .map(|byte| byte_to_class(*byte))
        .collect::<Option<Vec<FrameClass>>>()?;
    AnalysisFrames::new(
        sample_rate,
        hop,
        method_version,
        f0,
        drift,
        voiced_probability,
        loudness_db,
        class,
    )
}

/// バイト列の blake3 を `AnalysisHash` にする。
pub fn analysis_hash(bytes: &[u8]) -> AnalysisHash {
    AnalysisHash(*blake3::hash(bytes).as_bytes())
}

/// 保存先に既にある、解析結果のファイルと同じ名前のものの確かめの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExistingAnalysisFile {
    /// 同じ名前のものがない。
    Absent,
    /// 全バイトを読めて、`analysis_hash` が名前のハッシュと一致する。
    Matching,
    /// 全バイトを読めたが、`analysis_hash` が名前のハッシュと一致しない (長さが違う場合を含む)。
    Mismatched,
    /// 同じ名前のものがあるが、読めない (権限、ほかのプロセスの使用中、同じ名前のフォルダなど)。
    Unreadable,
}

/// 保存先の、解析結果のファイルやピッチマークのファイルと同じ名前のものを確かめる。
/// `exists` が偽なら `read` は呼ばない。 `expected` は名前のハッシュ (全バイトの blake3 の 32 バイト)。
/// 比べるのはハッシュだけで、形式の検査 (`decode_analysis_frames` など) はしない。
pub(crate) fn check_existing_analysis_file(
    exists: bool,
    read: impl FnOnce() -> std::io::Result<Vec<u8>>,
    expected: &[u8; 32],
) -> ExistingAnalysisFile {
    if !exists {
        return ExistingAnalysisFile::Absent;
    }
    match read() {
        Ok(bytes) if blake3::hash(&bytes).as_bytes() == expected => ExistingAnalysisFile::Matching,
        Ok(_) => ExistingAnalysisFile::Mismatched,
        Err(_) => ExistingAnalysisFile::Unreadable,
    }
}

/// ハッシュから解析結果のファイルの名前 (`<64 桁の小文字の 16 進>.bin`) を作る。
pub fn analysis_file_name(hash: &AnalysisHash) -> String {
    format!("{hash}.bin")
}

/// `<64 桁の小文字の 16 進>.bin` と `<64 桁の小文字の 16 進>.bin.tmp` の名前から、ハッシュを取り出す。
/// 名前の規則に合わなければ `None`。 掃除が消してよいファイルの判定に使う。
pub(crate) fn analysis_hash_in_file_name(name: &str) -> Option<AnalysisHash> {
    name.strip_suffix(".bin.tmp")
        .or_else(|| name.strip_suffix(".bin"))
        .and_then(AnalysisHash::from_hex)
}

fn class_to_byte(class: FrameClass) -> u8 {
    match class {
        FrameClass::Silence => 0,
        FrameClass::Unvoiced => 1,
        FrameClass::Voiced => 2,
    }
}

fn byte_to_class(byte: u8) -> Option<FrameClass> {
    match byte {
        0 => Some(FrameClass::Silence),
        1 => Some(FrameClass::Unvoiced),
        2 => Some(FrameClass::Voiced),
        _ => None,
    }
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

    /// セントの列を読む。 `f64::NAN` のビット列は値なしにする。 ほかのビット列の NaN は壊れたファイル (`None`)。
    fn read_cents_column(&mut self, count: usize) -> Option<Vec<Option<Cents>>> {
        let raw = self.take(count.checked_mul(8)?)?;
        let (chunks, _) = raw.as_chunks::<8>();
        chunks
            .iter()
            .map(|chunk| {
                let value = f64::from_le_bytes(*chunk);
                if value.is_nan() {
                    (value.to_bits() == f64::NAN.to_bits()).then_some(None)
                } else {
                    Some(Some(Cents(value)))
                }
            })
            .collect()
    }

    fn read_f32_column(&mut self, count: usize) -> Option<Vec<f32>> {
        let raw = self.take(count.checked_mul(4)?)?;
        let (chunks, _) = raw.as_chunks::<4>();
        Some(
            chunks
                .iter()
                .map(|chunk| f32::from_le_bytes(*chunk))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48000;
    const HOP: u32 = 480;
    const METHOD_VERSION: u32 = 1;

    // 正しいファイルの各部分の位置 (フレーム 4 つ)。
    const F0_START: usize = 32;
    const DRIFT_START: usize = 64;
    const PROBABILITY_START: usize = 96;
    const LOUDNESS_START: usize = 112;
    const CLASS_START: usize = 128;
    const FILE_LEN: usize = 132;

    /// 値ありの F0 とドリフト、値なし、無音 (-80 dB)、小数のある F0 を含む 4 フレーム。
    fn sample_frames() -> AnalysisFrames {
        let frames = AnalysisFrames::new(
            SAMPLE_RATE,
            HOP,
            METHOD_VERSION,
            vec![Some(Cents(6900.0)), None, None, Some(Cents(7000.25))],
            vec![Some(Cents(1.5)), None, None, None],
            vec![0.9, 0.1, 0.0, 1.0],
            vec![-20.0, -30.0, -80.0, -10.5],
            vec![
                FrameClass::Voiced,
                FrameClass::Unvoiced,
                FrameClass::Silence,
                FrameClass::Voiced,
            ],
        );
        assert!(frames.is_some());
        frames.expect("正しい列")
    }

    /// 表の順に literal の値から組み立てた期待のバイト列。
    fn expected_bytes() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXANLS1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&48000u32.to_le_bytes());
        bytes.extend_from_slice(&480u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&4u64.to_le_bytes());
        for f0 in [6900.0, f64::NAN, f64::NAN, 7000.25] {
            bytes.extend_from_slice(&f64::to_le_bytes(f0));
        }
        for drift in [1.5, f64::NAN, f64::NAN, f64::NAN] {
            bytes.extend_from_slice(&f64::to_le_bytes(drift));
        }
        for probability in [0.9f32, 0.1, 0.0, 1.0] {
            bytes.extend_from_slice(&probability.to_le_bytes());
        }
        for loudness in [-20.0f32, -30.0, -80.0, -10.5] {
            bytes.extend_from_slice(&loudness.to_le_bytes());
        }
        bytes.extend_from_slice(&[2u8, 1, 0, 2]);
        bytes
    }

    /// 正しいバイト列を `change` で壊して読む。
    fn decode_changed(change: impl FnOnce(&mut Vec<u8>)) -> Option<AnalysisFrames> {
        let mut bytes = expected_bytes();
        change(&mut bytes);
        decode_analysis_frames(&bytes)
    }

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    fn f64_bits(column: &[Option<Cents>]) -> Vec<u64> {
        column
            .iter()
            .map(|value| value.map_or(f64::NAN.to_bits(), |cents| cents.0.to_bits()))
            .collect()
    }

    fn f32_bits(column: &[f32]) -> Vec<u32> {
        column.iter().map(|value| value.to_bits()).collect()
    }

    #[test]
    fn expected_bytes_has_the_documented_layout_size() {
        let bytes = expected_bytes();
        assert_eq!(bytes.len(), FILE_LEN);
        assert_eq!(CLASS_START + 4, FILE_LEN);
    }

    #[test]
    fn encode_writes_the_documented_layout() {
        assert_eq!(encode_analysis_frames(&sample_frames()), expected_bytes());
    }

    #[test]
    fn encode_is_deterministic() {
        let frames = sample_frames();
        assert_eq!(
            encode_analysis_frames(&frames),
            encode_analysis_frames(&frames)
        );
    }

    #[test]
    fn decode_restores_every_value_bit_for_bit() {
        let original = sample_frames();
        let decoded = decode_analysis_frames(&encode_analysis_frames(&original));
        assert!(decoded.is_some());
        let decoded = decoded.expect("正しいファイル");
        assert_eq!(decoded.sample_rate(), original.sample_rate());
        assert_eq!(decoded.hop(), original.hop());
        assert_eq!(decoded.method_version(), original.method_version());
        assert_eq!(f64_bits(decoded.f0()), f64_bits(original.f0()));
        assert_eq!(f64_bits(decoded.drift()), f64_bits(original.drift()));
        assert_eq!(
            f32_bits(decoded.voiced_probability()),
            f32_bits(original.voiced_probability())
        );
        assert_eq!(
            f32_bits(decoded.loudness_db()),
            f32_bits(original.loudness_db())
        );
        assert_eq!(decoded.class(), original.class());
        assert_eq!(decoded, original);
    }

    #[test]
    fn decode_accepts_the_expected_bytes() {
        assert_eq!(decode_changed(|_| {}), Some(sample_frames()));
    }

    #[test]
    fn decode_accepts_a_file_without_frames() {
        let empty = AnalysisFrames::new(
            SAMPLE_RATE,
            HOP,
            METHOD_VERSION,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        assert!(empty.is_some());
        let empty = empty.expect("フレームが 0 個の列");
        let bytes = encode_analysis_frames(&empty);
        assert_eq!(bytes.len(), HEADER_LEN);
        assert_eq!(decode_analysis_frames(&bytes), Some(empty));
    }

    #[test]
    fn decode_rejects_a_wrong_magic() {
        assert_eq!(decode_changed(|bytes| bytes[0] = b'W'), None);
        assert_eq!(decode_changed(|bytes| bytes[7] = b'2'), None);
    }

    #[test]
    fn decode_rejects_a_wrong_format_version() {
        assert_eq!(
            decode_changed(|bytes| put(bytes, 8, &0u32.to_le_bytes())),
            None
        );
        assert_eq!(
            decode_changed(|bytes| put(bytes, 8, &2u32.to_le_bytes())),
            None
        );
    }

    #[test]
    fn decode_rejects_a_length_that_differs_by_one_byte() {
        assert_eq!(
            decode_changed(|bytes| {
                bytes.pop();
            }),
            None
        );
        assert_eq!(decode_changed(|bytes| bytes.push(0)), None);
    }

    #[test]
    fn decode_rejects_a_truncated_header_and_empty_input() {
        assert_eq!(decode_analysis_frames(&[]), None);
        assert_eq!(decode_analysis_frames(&expected_bytes()[..31]), None);
    }

    #[test]
    fn decode_rejects_a_frame_count_that_does_not_match_the_length() {
        assert_eq!(
            decode_changed(|bytes| put(bytes, 24, &3u64.to_le_bytes())),
            None
        );
        assert_eq!(
            decode_changed(|bytes| put(bytes, 24, &5u64.to_le_bytes())),
            None
        );
        // 長さの計算が溢れる値でも panic せず壊れたファイルになる
        assert_eq!(
            decode_changed(|bytes| put(bytes, 24, &u64::MAX.to_le_bytes())),
            None
        );
    }

    #[test]
    fn decode_checks_the_sample_rate_range_on_both_sides() {
        let with_rate = |rate: u32| decode_changed(|bytes| put(bytes, 12, &rate.to_le_bytes()));
        assert_eq!(with_rate(7999), None);
        assert!(with_rate(8000).is_some());
        assert!(with_rate(384_000).is_some());
        assert_eq!(with_rate(384_001), None);
    }

    #[test]
    fn decode_rejects_a_zero_hop_and_accepts_one() {
        assert_eq!(
            decode_changed(|bytes| put(bytes, 16, &0u32.to_le_bytes())),
            None
        );
        assert!(decode_changed(|bytes| put(bytes, 16, &1u32.to_le_bytes())).is_some());
    }

    #[test]
    fn decode_rejects_a_class_byte_outside_zero_to_two() {
        assert_eq!(decode_changed(|bytes| bytes[CLASS_START] = 3), None);
        assert_eq!(decode_changed(|bytes| bytes[CLASS_START + 1] = 255), None);
    }

    #[test]
    fn decode_rejects_f0_that_does_not_match_the_class() {
        // F0 が値ありなのに区別が Unvoiced
        assert_eq!(decode_changed(|bytes| bytes[CLASS_START] = 1), None);
        // F0 が値ありなのに区別が Silence
        assert_eq!(decode_changed(|bytes| bytes[CLASS_START] = 0), None);
        // F0 が NaN なのに区別が Voiced
        assert_eq!(decode_changed(|bytes| bytes[CLASS_START + 1] = 2), None);
        assert_eq!(decode_changed(|bytes| bytes[CLASS_START + 2] = 2), None);
    }

    #[test]
    fn decode_rejects_infinite_f0_and_drift_and_accepts_nan_as_no_value() {
        for infinity in [f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                decode_changed(|bytes| put(bytes, F0_START, &infinity.to_le_bytes())),
                None,
                "F0 = {infinity}"
            );
            assert_eq!(
                decode_changed(|bytes| put(bytes, DRIFT_START, &infinity.to_le_bytes())),
                None,
                "ドリフト = {infinity}"
            );
        }
        // ドリフトの NaN は値なし。 ドリフトの先頭 (値あり) を NaN にしても正しい
        let decoded = decode_changed(|bytes| put(bytes, DRIFT_START, &f64::NAN.to_le_bytes()));
        assert!(decoded.is_some());
        assert_eq!(decoded.expect("正しいファイル").drift()[0], None);
    }

    #[test]
    fn decode_rejects_a_nan_whose_bits_differ_from_the_standard_nan() {
        let other_nan = f64::from_bits(0x7ff8_0000_0000_0001);
        assert!(other_nan.is_nan());
        assert_ne!(other_nan.to_bits(), f64::NAN.to_bits());
        // F0 の値なし (2 つ目のフレーム) とドリフトの値なし (2 つ目のフレーム)
        assert_eq!(
            decode_changed(|bytes| put(bytes, F0_START + 8, &other_nan.to_le_bytes())),
            None,
            "F0"
        );
        assert_eq!(
            decode_changed(|bytes| put(bytes, DRIFT_START + 8, &other_nan.to_le_bytes())),
            None,
            "ドリフト"
        );
        // 標準の NaN のビット列なら正しい
        let canonical = f64::NAN.to_le_bytes();
        assert_eq!(
            decode_changed(|bytes| {
                put(bytes, F0_START + 8, &canonical);
                put(bytes, DRIFT_START + 8, &canonical);
            }),
            Some(sample_frames())
        );
    }

    #[test]
    fn decode_checks_the_voiced_probability_range_on_both_sides() {
        let with_probability = |value: f32| {
            decode_changed(|bytes| put(bytes, PROBABILITY_START, &value.to_le_bytes()))
        };
        assert_eq!(with_probability(f32::NAN), None);
        assert_eq!(with_probability(-0.0001), None);
        assert_eq!(with_probability(1.0001), None);
        assert!(with_probability(0.0).is_some());
        assert!(with_probability(1.0).is_some());
    }

    #[test]
    fn decode_rejects_a_loudness_that_is_not_finite() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                decode_changed(|bytes| put(bytes, LOUDNESS_START, &bad.to_le_bytes())),
                None,
                "音量 = {bad}"
            );
        }
    }

    #[test]
    fn analysis_hash_is_the_blake3_of_the_bytes() {
        let bytes = expected_bytes();
        assert_eq!(
            analysis_hash(&bytes),
            AnalysisHash(*blake3::hash(&bytes).as_bytes())
        );
        assert_ne!(analysis_hash(&bytes), analysis_hash(&bytes[1..]));
    }

    // ---- check_existing_analysis_file ----

    /// 名前のハッシュ (literal のバイト列の blake3)。
    fn expected_hash() -> AnalysisHash {
        AnalysisHash(*blake3::hash(&expected_bytes()).as_bytes())
    }

    fn check_with(
        exists: bool,
        read: impl FnOnce() -> std::io::Result<Vec<u8>>,
    ) -> ExistingAnalysisFile {
        check_existing_analysis_file(exists, read, &expected_hash().0)
    }

    #[test]
    fn check_existing_reports_absent_without_reading() {
        let result = check_with(false, || panic!("同じ名前のものがなければ読まない"));
        assert_eq!(result, ExistingAnalysisFile::Absent);
    }

    #[test]
    fn check_existing_reports_matching_for_the_bytes_of_the_name() {
        let result = check_with(true, || Ok(expected_bytes()));
        assert_eq!(result, ExistingAnalysisFile::Matching);
    }

    #[test]
    fn check_existing_reports_mismatched_for_changed_shorter_longer_and_empty_bytes() {
        let mut changed = expected_bytes();
        let last = changed.len() - 1;
        changed[last] ^= 0x01;
        let mut shorter = expected_bytes();
        shorter.pop();
        let mut longer = expected_bytes();
        longer.push(0);
        for (label, bytes) in [
            ("1 バイト化けた", changed),
            ("1 バイト短い", shorter),
            ("1 バイト長い", longer),
            ("空", Vec::new()),
        ] {
            assert_eq!(
                check_with(true, || Ok(bytes)),
                ExistingAnalysisFile::Mismatched,
                "{label}"
            );
        }
    }

    #[test]
    fn check_existing_reports_unreadable_when_the_read_fails() {
        let result = check_with(true, || {
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        });
        assert_eq!(result, ExistingAnalysisFile::Unreadable);
    }

    #[test]
    fn analysis_file_name_is_64_lowercase_hex_and_bin() {
        let bytes = expected_bytes();
        let hex = blake3::hash(&bytes).to_hex().to_string();
        assert_eq!(
            analysis_file_name(&analysis_hash(&bytes)),
            format!("{hex}.bin")
        );
        assert_eq!(
            analysis_file_name(&AnalysisHash([0xab; 32])),
            format!("{}.bin", "ab".repeat(32))
        );
        assert_eq!(ANALYSIS_DIR, "analysis");
    }
}
