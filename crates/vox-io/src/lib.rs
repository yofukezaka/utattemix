//! vox-io: 音声のデコード・書き出し、ソース管理、プロジェクトの保存・読み込み。

mod analysis_file;
mod app_data;
pub mod autosave_files;
mod byte_reader;
mod cache;
mod cache_cleanup;
#[cfg(test)]
mod cache_cleanup_tests;
mod decode;
#[cfg(test)]
mod decode_tests;
mod error;
#[cfg(test)]
mod flac_ogg_tests;
mod fs_ops;
mod instance_lock;
mod load;
#[cfg(test)]
mod load_tests;
mod model_files;
#[cfg(test)]
mod model_files_tests;
#[cfg(test)]
mod mp3_corrupt_tests;
mod mp3_header;
#[cfg(test)]
mod mp3_header_tests;
#[cfg(test)]
mod mp3_trim_tests;
mod ogg_scan;
#[cfg(test)]
mod ogg_scan_cancel_tests;
#[cfg(test)]
mod ogg_scan_tests;
mod pins;
mod pitch_marks_file;
mod progress;
pub mod project;
mod project_format;
#[cfg(test)]
mod project_tests;
pub mod source_files;
#[cfg(test)]
mod source_files_tests;
mod symphonia_decoder;
#[cfg(test)]
mod test_flac;
#[cfg(test)]
mod test_mp3;
#[cfg(test)]
mod test_ogg;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod test_wav;
mod wav;
mod wav_export;
#[cfg(test)]
mod wav_export_tests;
mod wav_write;
#[cfg(test)]
mod wav_write_tests;

pub use analysis_file::{
    ANALYSIS_DIR, analysis_file_name, analysis_hash, decode_analysis_frames, encode_analysis_frames,
};
pub use app_data::{app_data_base, app_data_base_from};
pub use cache::PcmMap;
pub use cache_cleanup::{CleanupReport, clean_cache, measure_cache};
pub use decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, ReadSeek, check_format};
pub use error::{DecodeError, LoadError, SinkError};
pub use fs_ops::{EntryInfo, EntryKind, FileOps, FileStamp, LockProbe, RealFileOps};
pub use instance_lock::{INSTANCES_DIR, InstanceLock, OtherInstances, check_other_instances};
pub use load::{
    LoadEnv, LoadOutcome, LoadRequest, default_cache_dir, hash_file, load_source,
    load_source_expecting,
};
pub use model_files::{FileState, IncomingFile, ModelCheck, ModelFiles, ReceiveError};
pub use pins::{PcmPin, PcmPins, Removal};
pub use pitch_marks_file::{
    decode_pitch_marks, encode_pitch_marks, pitch_marks_file_name, pitch_marks_hash,
};
pub use progress::{Flow, LoadObserver, Stage, percent, percent_of};
pub use wav_export::{
    WavBodyError, WavExportError, export_wav, export_wav_with_remover, write_wav,
};
pub use wav_write::{
    WAV_MAX_FILE_SIZE, WavChunk, WavFormat, WavSamples, WavSpec, WavWriteStopped, WavWriter,
};
