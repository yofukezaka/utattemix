//! vox-io のエラー型。 ユーザー向けの文は持たず、種類と埋め込む値だけを持つ (文は vox-app が組み立てる)。

use std::io;
use std::path::PathBuf;

/// 音声の読み込みのエラー。 種類と、文に埋め込む値を持つ。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    /// ファイルがない。
    #[error("file not found: {path:?}")]
    NotFound { path: PathBuf },
    /// デコードできない (壊れている、対応しない形式、フレーム数 0、チャンネル数 0 など)。
    #[error("failed to decode: {file_name}")]
    DecodeFailed { file_name: String },
    /// チャンネル数が 3 以上。
    #[error("unsupported channel count {channels}: {file_name}")]
    UnsupportedChannels { file_name: String, channels: u16 },
    /// サンプルレートが範囲外。
    #[error("unsupported sample rate {sample_rate} Hz: {file_name}")]
    UnsupportedSampleRate { file_name: String, sample_rate: u32 },
    /// ファイルを読み取れない (NotFound 以外の、開く・読む操作のエラー)。
    #[error("failed to read: {path:?}")]
    ReadFailed { path: PathBuf },
    /// キャッシュファイルを書けない。 `pcm_dir` は末尾に `\` を付けた絶対パス。
    #[error("failed to write cache file for {file_name} in {pcm_dir:?}")]
    CacheWriteFailed { file_name: String, pcm_dir: PathBuf },
}

/// `DecodeSink` が処理を止めるときの理由。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SinkError {
    /// 読み込みのエラーとして終わる (形式の検査の失敗、キャッシュファイルの書き込みの失敗など)。
    #[error(transparent)]
    Load(#[from] LoadError),
    /// キャンセルが要求された。
    #[error("cancelled")]
    Cancelled,
}

/// `Decoder` のエラー。
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// 対応しない形式。 サンプルをデコードしていない。
    #[error("unsupported format")]
    Unsupported,
    /// ファイルの内容が壊れている。
    #[error("corrupt data")]
    Corrupt,
    /// 元ファイルの読み取りのエラー。
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    /// `DecodeSink` が処理を止めた。
    #[error("stopped by sink: {0}")]
    Sink(#[from] SinkError),
}
