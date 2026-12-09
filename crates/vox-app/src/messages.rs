//! エラーの文。 下位のクレートは種類と値だけを返し、ユーザー向けの文はここで組み立てる。

use vox_core::LoadError;

/// 読み込みのエラーのユーザー向けの文。
///
/// `CacheWriteFailed` の `pcm_dir` は、vox-io が末尾に `\` を付けた絶対パスで渡す (ここでは `\` を足さない)。
pub fn load_error_message(err: &LoadError) -> String {
    match err {
        LoadError::NotFound { path } => format!(
            "「{}」が見つかりません。ファイルが移動または削除されていないか確かめてください。",
            path.display()
        ),
        LoadError::DecodeFailed { file_name } => format!(
            "「{file_name}」を読み込めませんでした。ファイルが壊れているか、対応していない形式です。WAV、FLAC、MP3、OGG Vorbis のファイルを選んでください。"
        ),
        LoadError::UnsupportedChannels {
            file_name,
            channels,
        } => format!(
            "「{file_name}」はチャンネル数が {channels} のため読み込めません。モノラルかステレオのファイルを選んでください。"
        ),
        LoadError::UnsupportedSampleRate {
            file_name,
            sample_rate,
        } => format!(
            "「{file_name}」はサンプルレートが {sample_rate} Hz のため読み込めません。8000 Hz 以上 384000 Hz 以下のファイルを選んでください。"
        ),
        LoadError::ReadFailed { path } => format!(
            "「{}」を読み取れませんでした。ほかのアプリがファイルを使っていないか、読み取りの権限があるかを確かめてください。",
            path.display()
        ),
        LoadError::CacheWriteFailed { file_name, pcm_dir } => format!(
            "「{file_name}」の一時データを書き込めませんでした。ディスクの空き容量と、フォルダ「{}」に書き込めるかを確かめてください。",
            pcm_dir.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const FILE_NAME: &str = "a.wav";
    const PATH: &str = r"C:\t\a.wav";
    const PCM_DIR: &str = r"C:\c\pcm\";

    fn message_for(err: LoadError) -> String {
        load_error_message(&err)
    }

    #[test]
    fn et1_a_not_found() {
        assert_eq!(
            message_for(LoadError::NotFound {
                path: PathBuf::from(PATH)
            }),
            "「C:\\t\\a.wav」が見つかりません。ファイルが移動または削除されていないか確かめてください。"
        );
    }

    #[test]
    fn et1_b_decode_failed() {
        assert_eq!(
            message_for(LoadError::DecodeFailed {
                file_name: FILE_NAME.to_string()
            }),
            "「a.wav」を読み込めませんでした。ファイルが壊れているか、対応していない形式です。WAV、FLAC、MP3、OGG Vorbis のファイルを選んでください。"
        );
    }

    #[test]
    fn et1_c_unsupported_channels() {
        assert_eq!(
            message_for(LoadError::UnsupportedChannels {
                file_name: FILE_NAME.to_string(),
                channels: 3
            }),
            "「a.wav」はチャンネル数が 3 のため読み込めません。モノラルかステレオのファイルを選んでください。"
        );
    }

    #[test]
    fn et1_d_unsupported_sample_rate() {
        assert_eq!(
            message_for(LoadError::UnsupportedSampleRate {
                file_name: FILE_NAME.to_string(),
                sample_rate: 7999
            }),
            "「a.wav」はサンプルレートが 7999 Hz のため読み込めません。8000 Hz 以上 384000 Hz 以下のファイルを選んでください。"
        );
    }

    #[test]
    fn et1_e_read_failed() {
        assert_eq!(
            message_for(LoadError::ReadFailed {
                path: PathBuf::from(PATH)
            }),
            "「C:\\t\\a.wav」を読み取れませんでした。ほかのアプリがファイルを使っていないか、読み取りの権限があるかを確かめてください。"
        );
    }

    #[test]
    fn et1_f_cache_write_failed() {
        assert_eq!(
            message_for(LoadError::CacheWriteFailed {
                file_name: FILE_NAME.to_string(),
                pcm_dir: PathBuf::from(PCM_DIR)
            }),
            "「a.wav」の一時データを書き込めませんでした。ディスクの空き容量と、フォルダ「C:\\c\\pcm\\」に書き込めるかを確かめてください。"
        );
    }
}
