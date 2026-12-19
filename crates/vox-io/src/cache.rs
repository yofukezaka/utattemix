//! デコード済み PCM のキャッシュファイル (`.pcm`) の形式とメモリマップ。
//!
//! 形式 (数値はリトルエンディアン): 位置 0 に版の印 (ASCII の `VOXPCM02`、8 バイト)、8 にサンプルレート (u32)、
//! 12 にチャンネル数 (u16)、14 に 0 (2 バイト)、16 にフレーム数 (u64)、24 に 0 (8 バイト)、
//! 32 からチャンネルを交互に並べた 32-bit float のサンプル。
//!
//! 版の印は、読み込みの結果が変わる変更のたびに上げる。 `VOXPCM01` は古い版で、使わずにデコードし直して
//! 新しい版に置き換える (`is_outdated_version`)。 `PcmMap::open` と `PcmHeader::parse` は現在の印だけを正しいとする。

use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use memmap2::Mmap;
use vox_model::FrameCount;

use crate::decode::{MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};
use crate::pins::PcmPin;

// サンプルはファイルの f32 をそのまま読むため、リトルエンディアンの環境だけを対象にする (Windows x64)。
const _: () = assert!(cfg!(target_endian = "little"));

/// ヘッダーの長さ (バイト)。 サンプルは位置 32 から始まる。
pub(crate) const HEADER_LEN: usize = 32;
/// ヘッダーの中のフレーム数 (u64) の位置。
pub(crate) const FRAMES_OFFSET: u64 = 16;
/// 現在の版の印。
const MAGIC: &[u8; 8] = b"VOXPCM02";
/// 古い版の印。 総フレーム数のヘッダーがない MP3 の末尾を、見積もりで切って保存したものがありうる。
const OUTDATED_MAGIC: &[u8; 8] = b"VOXPCM01";
const BYTES_PER_SAMPLE: u64 = 4;

/// 先頭のバイト列が古い版 (`VOXPCM01`) の印か。 ほかの欄や長さは見ない。
pub(crate) fn is_outdated_version(head: &[u8]) -> bool {
    head.get(..OUTDATED_MAGIC.len()) == Some(OUTDATED_MAGIC.as_slice())
}

/// `.pcm` のヘッダーの内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PcmHeader {
    pub(crate) sample_rate: u32,
    pub(crate) channels: u16,
    pub(crate) frames: u64,
}

impl PcmHeader {
    /// ヘッダーの 32 バイト。
    pub(crate) fn to_bytes(self) -> [u8; HEADER_LEN] {
        let mut bytes = [0u8; HEADER_LEN];
        bytes[0..8].copy_from_slice(MAGIC);
        bytes[8..12].copy_from_slice(&self.sample_rate.to_le_bytes());
        bytes[12..14].copy_from_slice(&self.channels.to_le_bytes());
        // 14..16 と 24..32 は予約領域 (0)
        bytes[16..24].copy_from_slice(&self.frames.to_le_bytes());
        bytes
    }

    /// 先頭のバイト列と、ファイル全体の長さから、ヘッダーを読む。
    /// 形式の条件を 1 つでも満たさなければ `None`。
    pub(crate) fn parse(head: &[u8], file_len: u64) -> Option<PcmHeader> {
        let head = head.get(..HEADER_LEN)?;
        if &head[0..8] != MAGIC {
            return None;
        }
        let sample_rate = u32::from_le_bytes(head[8..12].try_into().ok()?);
        let channels = u16::from_le_bytes(head[12..14].try_into().ok()?);
        let frames = u64::from_le_bytes(head[16..24].try_into().ok()?);
        if !(1..=2).contains(&channels)
            || !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate)
            || frames == 0
        {
            return None;
        }
        if head[14..16].iter().any(|b| *b != 0) || head[24..32].iter().any(|b| *b != 0) {
            return None;
        }
        let data_len = frames
            .checked_mul(u64::from(channels))?
            .checked_mul(BYTES_PER_SAMPLE)?;
        let expected_len = (HEADER_LEN as u64).checked_add(data_len)?;
        (expected_len == file_len).then_some(PcmHeader {
            sample_rate,
            channels,
            frames,
        })
    }
}

/// `pcm` フォルダの中の `.pcm` のパス。
pub(crate) fn pcm_path(pcm_dir: &Path, hash_hex: &str) -> PathBuf {
    pcm_dir.join(format!("{hash_hex}.pcm"))
}

/// `pcm` フォルダの中の一時ファイルのパス。 ジョブごとに別の名前にする。
pub(crate) fn tmp_path(pcm_dir: &Path, hash_hex: &str, process_id: u32, job_id: u64) -> PathBuf {
    pcm_dir.join(format!("{hash_hex}.{process_id}-{job_id}.pcm.tmp"))
}

/// メモリマップした `.pcm`。 サンプルはヒープに複製せず、ファイルのマップから読む。
pub struct PcmMap {
    mmap: Mmap,
    header: PcmHeader,
    /// 掃除から守る保護。 この `PcmMap` が生きている間は `.pcm` を消されない。 `open` は `None`。
    /// 持ち続けるだけで読まない。
    #[allow(dead_code)]
    pin: Option<PcmPin>,
}

impl PcmMap {
    /// `.pcm` をメモリマップして開く。 ヘッダーの形式を確かめ、合わなければ `InvalidData`。
    pub fn open(path: &Path) -> io::Result<PcmMap> {
        let file = File::open(path)?;
        // SAFETY: 読み取り専用のマップ。 キャッシュファイルは書き終えてからリネームしたものだけを開く。
        // ほかのプロセスが開いている間に書き換えるとマップの内容が変わるが、このアプリは書き換えない。
        let mmap = unsafe { Mmap::map(&file)? };
        let header = PcmHeader::parse(&mmap, mmap.len() as u64).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "invalid pcm cache file header")
        })?;
        Ok(PcmMap {
            mmap,
            header,
            pin: None,
        })
    }

    /// 保護を持たせる。 `PcmMap` が drop されるまで保護が続く。
    pub(crate) fn with_pin(mut self, pin: PcmPin) -> PcmMap {
        self.pin = Some(pin);
        self
    }

    /// インターリーブした 32-bit float のサンプル (ファイルの位置 32 から)。
    pub fn samples(&self) -> &[f32] {
        let count = self.header.frames as usize * usize::from(self.header.channels);
        let data = &self.mmap[HEADER_LEN..HEADER_LEN + count * BYTES_PER_SAMPLE as usize];
        // マップの先頭はページ境界に揃い、サンプルの位置 32 は 4 の倍数なので f32 の境界に揃う。
        // `open` がヘッダーの値とファイルの長さの一致を確かめてあるため、範囲は収まる。
        // SAFETY: アラインメントと長さは上のとおり。 どのビット列も有効な f32 になる。
        let (head, floats, tail) = unsafe { data.align_to::<f32>() };
        debug_assert!(head.is_empty() && tail.is_empty());
        floats
    }

    pub fn sample_rate(&self) -> u32 {
        self.header.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.header.channels
    }

    pub fn frames(&self) -> FrameCount {
        FrameCount(self.header.frames)
    }
}

impl fmt::Debug for PcmMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PcmMap")
            .field("sample_rate", &self.sample_rate())
            .field("channels", &self.channels())
            .field("frames", &self.header.frames)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    // feature doc の表の値 (例: 0.999969482421875) をそのまま literal で書く
    #![allow(clippy::excessive_precision)]

    use super::*;
    use crate::test_support::{L14_BYTES, TempDir};

    fn l14_with(change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut bytes = L14_BYTES.to_vec();
        change(&mut bytes);
        bytes
    }

    fn parse_whole(bytes: &[u8]) -> Option<PcmHeader> {
        PcmHeader::parse(&bytes[..bytes.len().min(HEADER_LEN)], bytes.len() as u64)
    }

    #[test]
    fn l14_header_to_bytes_matches_the_documented_layout() {
        let header = PcmHeader {
            sample_rate: 44100,
            channels: 1,
            frames: 4,
        };
        assert_eq!(header.to_bytes().as_slice(), &L14_BYTES[..32]);
    }

    #[test]
    fn header_to_bytes_is_little_endian_for_every_field() {
        let header = PcmHeader {
            sample_rate: 0x0102_0304,
            channels: 2,
            frames: 0x0807_0605_0403_0201,
        };
        let bytes = header.to_bytes();
        assert_eq!(&bytes[0..8], b"VOXPCM02");
        assert_eq!(&bytes[8..12], &[0x04, 0x03, 0x02, 0x01]);
        assert_eq!(&bytes[12..14], &[0x02, 0x00]);
        assert_eq!(&bytes[14..16], &[0x00, 0x00]);
        assert_eq!(
            &bytes[16..24],
            &[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]
        );
        assert_eq!(&bytes[24..32], &[0; 8]);
    }

    #[test]
    fn l27_parse_accepts_the_l14_file() {
        assert_eq!(
            parse_whole(&L14_BYTES),
            Some(PcmHeader {
                sample_rate: 44100,
                channels: 1,
                frames: 4
            })
        );
    }

    #[test]
    fn l27_parse_checks_the_magic_on_both_sides_of_each_byte() {
        for index in 0..8 {
            let bytes = l14_with(|b| b[index] ^= 0x01);
            assert_eq!(parse_whole(&bytes), None, "magic byte {index}");
        }
        // 古い版でも新しい版でもない印 (VOXPCM00) は受け付けない
        assert_eq!(parse_whole(&l14_with(|b| b[7] = b'0')), None);
    }

    #[test]
    fn l27_parse_accepts_only_1_or_2_channels() {
        let accepted = |channels: u8| parse_whole(&l14_with(|b| b[12] = channels));
        assert_eq!(accepted(0), None);
        assert!(accepted(1).is_some());
        // 2 チャンネルにするとデータ部の長さが合わなくなるため、フレーム数も 2 にする
        let stereo = l14_with(|b| {
            b[12] = 2;
            b[16] = 2;
        });
        assert!(parse_whole(&stereo).is_some());
        assert_eq!(accepted(3), None);
        // 上位バイトだけが 0 でない
        assert_eq!(parse_whole(&l14_with(|b| b[13] = 1)), None);
    }

    #[test]
    fn l27_parse_accepts_sample_rates_8000_to_384000_inclusive() {
        let with_rate =
            |rate: u32| parse_whole(&l14_with(|b| b[8..12].copy_from_slice(&rate.to_le_bytes())));
        assert_eq!(with_rate(7999), None);
        assert_eq!(with_rate(8000).map(|h| h.sample_rate), Some(8000));
        assert_eq!(with_rate(384000).map(|h| h.sample_rate), Some(384000));
        assert_eq!(with_rate(384001), None);
    }

    #[test]
    fn l27_parse_rejects_zero_frames() {
        let header_only = &L14_BYTES[..32];
        let mut zero_frames = header_only.to_vec();
        zero_frames[16] = 0;
        assert_eq!(parse_whole(&zero_frames), None);
        // フレーム数 1 は受け付ける (データ部の先頭の 4 バイトだけの 36 バイト)
        let one_frame = l14_with(|b| {
            b[16] = 1;
            b.truncate(36);
        });
        assert_eq!(parse_whole(&one_frame).map(|h| h.frames), Some(1));
    }

    #[test]
    fn l27_parse_rejects_any_nonzero_reserved_byte() {
        for index in (14..16).chain(24..32) {
            let bytes = l14_with(|b| b[index] = 1);
            assert_eq!(parse_whole(&bytes), None, "reserved byte {index}");
        }
    }

    #[test]
    fn l27_parse_requires_the_file_length_to_match_exactly() {
        let head = &L14_BYTES[..32];
        assert_eq!(PcmHeader::parse(head, 47), None);
        assert!(PcmHeader::parse(head, 48).is_some());
        assert_eq!(PcmHeader::parse(head, 49), None);
    }

    #[test]
    fn l27_parse_rejects_a_head_shorter_than_32_bytes() {
        assert_eq!(PcmHeader::parse(&L14_BYTES[..31], 48), None);
        assert_eq!(PcmHeader::parse(&[], 0), None);
    }

    #[test]
    fn l27_parse_does_not_overflow_for_huge_frame_counts() {
        let bytes = l14_with(|b| b[16..24].copy_from_slice(&u64::MAX.to_le_bytes()));
        assert_eq!(PcmHeader::parse(&bytes[..32], 48), None);
    }

    #[test]
    fn pcm_path_and_tmp_path_use_the_documented_file_names() {
        let dir = Path::new("cache").join("pcm");
        assert_eq!(pcm_path(&dir, "abc"), dir.join("abc.pcm"));
        assert_eq!(tmp_path(&dir, "abc", 123, 7), dir.join("abc.123-7.pcm.tmp"));
    }

    #[test]
    fn l21_open_reads_samples_from_the_file_and_reflects_later_writes() {
        let tmp = TempDir::new("pcmmap");
        let path = tmp.path().join("x.pcm");
        std::fs::write(&path, L14_BYTES).unwrap();

        let opened = PcmMap::open(&path);
        assert!(opened.is_ok(), "{opened:?}");
        let map = opened.unwrap();
        assert_eq!(map.sample_rate(), 44100);
        assert_eq!(map.channels(), 1);
        assert_eq!(map.frames(), FrameCount(4));
        assert_eq!(map.samples(), [0.0, 0.5, -1.0, 0.999969482421875]);

        // サンプルをヒープに複製せず、ファイルのメモリマップを読んでいる
        {
            use std::io::{Seek, SeekFrom, Write};
            let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.seek(SeekFrom::Start(32)).unwrap();
            file.write_all(&[0x00, 0x00, 0x80, 0x3E]).unwrap();
        }
        assert_eq!(map.samples()[0], 0.25);
    }

    #[test]
    fn open_rejects_an_empty_file_and_a_bad_header() {
        let tmp = TempDir::new("pcmmap-bad");
        let empty = tmp.path().join("empty.pcm");
        std::fs::write(&empty, []).unwrap();
        assert!(PcmMap::open(&empty).is_err());

        let bad = tmp.path().join("bad.pcm");
        std::fs::write(&bad, l14_with(|b| b[7] = b'0')).unwrap();
        let err = PcmMap::open(&bad).err().map(|e| e.kind());
        assert_eq!(err, Some(io::ErrorKind::InvalidData));

        assert!(PcmMap::open(&tmp.path().join("missing.pcm")).is_err());
    }

    #[test]
    fn c1_open_accepts_voxpcm02_and_rejects_voxpcm01() {
        let tmp = TempDir::new("pcmmap-versions");
        assert_eq!(&L14_BYTES[0..8], b"VOXPCM02");
        let current = tmp.path().join("current.pcm");
        std::fs::write(&current, L14_BYTES).unwrap();
        assert!(PcmMap::open(&current).is_ok());

        // ほかの欄が正しくても、古い版の印 (VOXPCM01) は受け付けない
        let outdated_bytes = l14_with(|b| b[7] = b'1');
        assert_eq!(&outdated_bytes[0..8], b"VOXPCM01");
        assert_eq!(parse_whole(&outdated_bytes), None);
        let outdated = tmp.path().join("outdated.pcm");
        std::fs::write(&outdated, outdated_bytes).unwrap();
        assert_eq!(
            PcmMap::open(&outdated).err().map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn open_rejects_a_stereo_file_whose_length_does_not_fit_the_header() {
        let tmp = TempDir::new("pcmmap-len");
        let path = tmp.path().join("short.pcm");
        // チャンネル数 2、フレーム数 4 とヘッダーに書いたが、データ部は 16 バイトしかない
        std::fs::write(&path, l14_with(|b| b[12] = 2)).unwrap();
        assert_eq!(
            PcmMap::open(&path).err().map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn a_pcm_map_keeps_its_pin_alive() {
        use crate::pins::PcmPins;
        use std::sync::Arc;
        use vox_model::SourceHash;

        let tmp = TempDir::new("pcmmap-pin");
        let hash = SourceHash([5; 32]);
        let pcm_dir = tmp.path().join("pcm");
        std::fs::create_dir_all(&pcm_dir).unwrap();
        let path = pcm_path(&pcm_dir, &hash.to_string());
        std::fs::write(&path, L14_BYTES).unwrap();
        let pins = Arc::new(PcmPins::new());

        let map = PcmMap::open(&path)
            .unwrap()
            .with_pin(pins.pin(tmp.path(), hash));
        assert!(pins.is_pinned(&path), "PcmMap を持つ間は保護される");
        drop(map);
        assert!(!pins.is_pinned(&path), "drop すると保護が外れる");
    }
}
