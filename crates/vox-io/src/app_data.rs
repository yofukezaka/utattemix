//! アプリのデータを置くフォルダの、基準フォルダの決め方。

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// `local_app_data` (`%LOCALAPPDATA%` の値) があり空でなければその値、それ以外は `temp_dir`。
pub fn app_data_base_from(local_app_data: Option<OsString>, temp_dir: &Path) -> PathBuf {
    match local_app_data {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => temp_dir.to_path_buf(),
    }
}

/// 今の環境の `%LOCALAPPDATA%` と一時フォルダから決める。
pub fn app_data_base() -> PathBuf {
    app_data_base_from(std::env::var_os("LOCALAPPDATA"), &std::env::temp_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_is_the_value_or_the_temp_folder() {
        let temp_dir = Path::new("C:\\tmp");
        for (local_app_data, expected) in [
            (None, "C:\\tmp"),
            (Some(""), "C:\\tmp"),
            (Some("D"), "D"),
            (
                Some("C:\\Users\\a\\AppData\\Local"),
                "C:\\Users\\a\\AppData\\Local",
            ),
        ] {
            assert_eq!(
                app_data_base_from(local_app_data.map(OsString::from), temp_dir),
                PathBuf::from(expected),
                "{local_app_data:?}"
            );
        }
    }

    #[test]
    fn the_base_of_this_environment_reads_local_app_data() {
        let expected = match std::env::var_os("LOCALAPPDATA") {
            Some(value) if !value.is_empty() => PathBuf::from(value),
            _ => std::env::temp_dir(),
        };
        assert_eq!(app_data_base(), expected);
    }
}
