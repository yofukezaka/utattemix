//! vox-io: 音声のデコード・書き出し、ソース管理、プロジェクトの保存・読み込み。

mod cache;
mod decode;
#[cfg(test)]
mod decode_tests;
mod error;
mod fs_ops;
mod load;
#[cfg(test)]
mod load_tests;
mod progress;
mod symphonia_decoder;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod test_wav;
mod wav;

pub use cache::PcmMap;
pub use decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, ReadSeek, check_format};
pub use error::{DecodeError, LoadError, SinkError};
pub use fs_ops::{FileOps, FileStamp, RealFileOps};
pub use load::{LoadEnv, LoadOutcome, LoadRequest, default_cache_dir, load_source};
pub use progress::{Flow, LoadObserver, Stage, percent, percent_of};
