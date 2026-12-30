//! WAV の書き込みの形式と大きさ。 見出しと、サンプルをバイト列にして出力に渡すところまでを持つ。
//! ファイルの作り方 (一時ファイルと置き換え、直接の書き込み) は `wav_export` が持つ。

use std::io::{self, Write};

/// ファイル全体の大きさの上限 (2^32 − 1 バイト)。 見出し、`fact`、詰め物を含めて数える。
/// 見出しの 32 bit の欄に必ず収まり、FAT32 の 1 ファイルの上限とも一致する。
pub const WAV_MAX_FILE_SIZE: u64 = 4_294_967_295;

/// まとめて出力に渡すバイト数。
const BUFFER_BYTES: usize = 64 * 1024;

/// 一度にバイト列にするサンプル数 (まとめる領域が、渡された列の長さに比例して増えないようにする)。
const SAMPLES_PER_PIECE: usize = 8 * 1024;

const FORMAT_TAG_PCM: u16 = 1;
const FORMAT_TAG_FLOAT: u16 = 3;

/// 書き込む WAV のサンプルの形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavFormat {
    Int16,
    Int24,
    Float32,
}

impl WavFormat {
    fn bytes_per_sample(self) -> u16 {
        match self {
            WavFormat::Int16 => 2,
            WavFormat::Int24 => 3,
            WavFormat::Float32 => 4,
        }
    }

    /// `data` の本体より前のバイト数。 浮動小数点は、拡張の大きさの欄と `fact` の分だけ長い。
    fn header_len(self) -> u64 {
        match self {
            WavFormat::Int16 | WavFormat::Int24 => 44,
            WavFormat::Float32 => 58,
        }
    }
}

/// 書き込む WAV の内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavSpec {
    pub sample_rate: u32,
    pub channels: u16,
    pub format: WavFormat,
    pub frames: u64,
}

impl WavSpec {
    /// ファイル全体の大きさ。 上限を超えるときは None。
    pub fn file_size(&self) -> Option<u64> {
        self.file_size_with(None)
    }

    /// 独自のチャンクを足したファイル全体の大きさ。 上限を超えるときは None。
    pub(crate) fn file_size_with(&self, chunk: Option<&WavChunk<'_>>) -> Option<u64> {
        let data = self.data_size()?;
        // データの大きさが奇数なら、詰め物の 1 バイトが要る
        let size = data
            .checked_add(data % 2)?
            .checked_add(self.format.header_len())?
            .checked_add(chunk.map_or(0, WavChunk::file_len))?;
        (size <= WAV_MAX_FILE_SIZE).then_some(size)
    }

    /// 1 フレームのバイト数。
    fn block_align(&self) -> u64 {
        u64::from(self.channels) * u64::from(self.format.bytes_per_sample())
    }

    /// `data` の本体のバイト数 (詰め物を含まない)。
    fn data_size(&self) -> Option<u64> {
        self.frames.checked_mul(self.block_align())
    }

    /// `data` の本体より前のバイト列。 `file_size` は `WavSpec::file_size_with` の値。
    fn header(&self, file_size: u64, chunk: Option<&WavChunk<'_>>) -> Vec<u8> {
        // 大きさの欄は、`file_size` が上限以下なので 32 bit に収まる
        let size_field = |size: u64| (size as u32).to_le_bytes();
        let block_align =
            u16::try_from(self.block_align()).expect("1 フレームのバイト数が見出しの欄に収まる");
        let byte_rate = self
            .sample_rate
            .checked_mul(u32::from(block_align))
            .expect("1 秒のバイト数が見出しの欄に収まる");
        let float = self.format == WavFormat::Float32;
        let tag = if float {
            FORMAT_TAG_FLOAT
        } else {
            FORMAT_TAG_PCM
        };
        // 浮動小数点の `fmt ` は、拡張の大きさ (0) の欄を持つ
        let fmt_len: u32 = if float { 18 } else { 16 };

        let mut header = Vec::with_capacity(self.format.header_len() as usize);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&size_field(file_size - 8));
        header.extend_from_slice(b"WAVE");
        header.extend_from_slice(b"fmt ");
        header.extend_from_slice(&fmt_len.to_le_bytes());
        header.extend_from_slice(&tag.to_le_bytes());
        header.extend_from_slice(&self.channels.to_le_bytes());
        header.extend_from_slice(&self.sample_rate.to_le_bytes());
        header.extend_from_slice(&byte_rate.to_le_bytes());
        header.extend_from_slice(&block_align.to_le_bytes());
        header.extend_from_slice(&(self.format.bytes_per_sample() * 8).to_le_bytes());
        if float {
            header.extend_from_slice(&0u16.to_le_bytes());
            header.extend_from_slice(b"fact");
            header.extend_from_slice(&4u32.to_le_bytes());
            header.extend_from_slice(&size_field(self.frames));
        }
        if let Some(chunk) = chunk {
            header.extend_from_slice(&chunk.id);
            header.extend_from_slice(&size_field(chunk.body.len() as u64));
            header.extend_from_slice(chunk.body);
            if !chunk.body.len().is_multiple_of(2) {
                header.push(0);
            }
        }
        header.extend_from_slice(b"data");
        header.extend_from_slice(&size_field(self.frames * self.block_align()));
        header
    }
}

/// `data` の前に置く、独自のチャンク。
#[derive(Debug, Clone, Copy)]
pub struct WavChunk<'a> {
    pub id: [u8; 4],
    pub body: &'a [u8],
}

impl WavChunk<'_> {
    /// ファイルの中で占めるバイト数 (識別子、大きさの欄、本体、詰め物)。
    fn file_len(&self) -> u64 {
        let body = self.body.len() as u64;
        8 + body + body % 2
    }
}

/// 交互に並べた (インターリーブの) サンプル。 `Int` の値は、形式の範囲の整数。
#[derive(Debug, Clone, Copy)]
pub enum WavSamples<'a> {
    Int(&'a [i32]),
    Float(&'a [f32]),
}

/// 書き込みが失敗したので、続けられない。 失敗の中身は書き込み口が覚えていて、呼んだ書き込みの関数が返す。
#[derive(Debug)]
pub struct WavWriteStopped {
    _private: (),
}

/// WAV のサンプルの書き込み口。 `export_wav` と `write_wav` の `body` に渡す。
///
/// 見出しとサンプルは、まとめてから出力に渡す。 出力の失敗は最初のものを覚え、その後は何も書かない。
pub struct WavWriter<'a> {
    out: &'a mut (dyn Write + Send),
    format: WavFormat,
    channels: u16,
    /// まだ出力に渡していないバイト列。
    buffer: Vec<u8>,
    /// 受け取ったフレームの数。
    frames: u64,
    /// 最初に起きた出力の失敗。
    failure: Option<io::Error>,
}

impl<'a> WavWriter<'a> {
    /// `file_size` は `spec.file_size_with(chunk)` の値。 `spec.channels` は 1 以上。
    pub(crate) fn new(
        out: &'a mut (dyn Write + Send),
        spec: &WavSpec,
        file_size: u64,
        chunk: Option<&WavChunk<'_>>,
    ) -> WavWriter<'a> {
        WavWriter {
            out,
            format: spec.format,
            channels: spec.channels,
            buffer: spec.header(file_size, chunk),
            frames: 0,
            failure: None,
        }
    }

    /// サンプルを続けて書く。 区切りの大きさはフレームの整数倍なら自由で、結果は変わらない。
    ///
    /// # Errors
    ///
    /// 出力への書き込みに失敗した (この呼び出しか、前の呼び出しで)。
    ///
    /// # Panics
    ///
    /// 呼ぶ側の誤りのとき。 形式と合わない `WavSamples`、フレームの途中で切れた長さ、形式の範囲の外の整数。
    pub fn write(&mut self, samples: WavSamples<'_>) -> Result<(), WavWriteStopped> {
        let count = match samples {
            WavSamples::Int(values) => {
                let range = match self.format {
                    WavFormat::Int16 => -32_768..=32_767,
                    WavFormat::Int24 => -8_388_608..=8_388_607,
                    WavFormat::Float32 => panic!("形式と合わないサンプル: float の形式に整数"),
                };
                assert!(
                    values.iter().all(|value| range.contains(value)),
                    "整数が形式の範囲の外"
                );
                values.len()
            }
            WavSamples::Float(values) => {
                assert!(
                    self.format == WavFormat::Float32,
                    "形式と合わないサンプル: 整数の形式に float"
                );
                values.len()
            }
        };
        let channels = usize::from(self.channels);
        assert!(
            count.is_multiple_of(channels),
            "サンプルの長さがフレームの途中で切れている"
        );
        if self.failure.is_some() {
            return Err(WavWriteStopped { _private: () });
        }
        self.frames += (count / channels) as u64;

        match samples {
            WavSamples::Int(values) => {
                let width = usize::from(self.format.bytes_per_sample());
                for piece in values.chunks(SAMPLES_PER_PIECE) {
                    for value in piece {
                        // 範囲を確かめてあるので、下の `width` バイトが値のすべてになる
                        self.buffer.extend_from_slice(&value.to_le_bytes()[..width]);
                    }
                    self.drain_if_full()?;
                }
            }
            WavSamples::Float(values) => {
                for piece in values.chunks(SAMPLES_PER_PIECE) {
                    for value in piece {
                        self.buffer.extend_from_slice(&value.to_le_bytes());
                    }
                    self.drain_if_full()?;
                }
            }
        }
        Ok(())
    }

    fn drain_if_full(&mut self) -> Result<(), WavWriteStopped> {
        if self.buffer.len() < BUFFER_BYTES {
            return Ok(());
        }
        if let Err(error) = self.out.write_all(&self.buffer) {
            self.failure = Some(error);
            return Err(WavWriteStopped { _private: () });
        }
        self.buffer.clear();
        Ok(())
    }

    /// 覚えている失敗を取り出す。
    pub(crate) fn take_failure(&mut self) -> Option<io::Error> {
        self.failure.take()
    }

    /// 受け取ったフレームの数。
    pub(crate) fn frames(&self) -> u64 {
        self.frames
    }

    /// 詰め物を足し、残りを出力に渡して flush する。 覚えた失敗がないときに呼ぶ。
    pub(crate) fn finish(mut self) -> io::Result<()> {
        let data =
            self.frames * u64::from(self.channels) * u64::from(self.format.bytes_per_sample());
        if !data.is_multiple_of(2) {
            self.buffer.push(0);
        }
        self.out.write_all(&self.buffer)?;
        self.out.flush()
    }
}
