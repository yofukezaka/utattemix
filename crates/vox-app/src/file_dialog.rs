//! ファイル選択ダイアログ。 トレイトの裏に置き、テストではパスを直接返す偽の実装を使う。

use std::path::PathBuf;

use vox_core::TrackRole;

/// 音声ファイルを選ぶダイアログの題。 `role` は読み込むトラックの役割で、`None` は再リンク。
pub fn audio_title(role: Option<TrackRole>) -> &'static str {
    match role {
        Some(TrackRole::CoverVocal) => "歌ってみたボーカルのファイルを選ぶ",
        Some(TrackRole::Karaoke) => "カラオケ音源のファイルを選ぶ",
        Some(TrackRole::OriginalMix | TrackRole::OriginalVocal | TrackRole::OriginalKaraoke)
        | None => "音声ファイルを選ぶ",
    }
}

/// 音声ファイルを選ばせるダイアログ、プロジェクトの保存先を決めるダイアログ、プロジェクトのフォルダを選ばせるダイアログ、
/// 書き出し先を決めるダイアログ。
pub trait FileDialog {
    /// 題が `title` のダイアログを開いて、選んだファイルのパスを返す。 キャンセルした (閉じた) ときは `None`。
    fn pick_audio(&mut self, title: &str) -> Option<PathBuf>;

    /// `parent` のウィンドウを親にしたモーダルのダイアログを開く。 表示中は親のウィンドウの操作を受け付けない。
    /// 既定は親なしの `pick_audio`。
    fn pick_audio_modal(&mut self, parent: &eframe::Frame, title: &str) -> Option<PathBuf> {
        let _ = parent;
        self.pick_audio(title)
    }

    /// プロジェクトの保存先を決める保存用のダイアログ (まだないフォルダ名を入力できる)。 決めた保存先のパスを返す。
    /// キャンセルした (閉じた) ときは `None`。
    fn pick_save_project(&mut self) -> Option<PathBuf>;

    /// `parent` のウィンドウを親にしたモーダルの保存用のダイアログ。 既定は親なしの `pick_save_project`。
    fn pick_save_project_modal(&mut self, parent: &eframe::Frame) -> Option<PathBuf> {
        let _ = parent;
        self.pick_save_project()
    }

    /// 開くプロジェクトの既存のフォルダを選ばせるダイアログ。 キャンセルした (閉じた) ときは `None`。
    fn pick_project_folder(&mut self) -> Option<PathBuf>;

    /// `parent` のウィンドウを親にしたモーダルのフォルダの選択。 既定は親なしの `pick_project_folder`。
    fn pick_project_folder_modal(&mut self, parent: &eframe::Frame) -> Option<PathBuf> {
        let _ = parent;
        self.pick_project_folder()
    }

    /// 書き出し先を決める保存用のダイアログ。 最初のファイル名は `default_name`。 決めたパスを返す。
    /// キャンセルした (閉じた) ときは `None`。
    fn pick_export_file(&mut self, default_name: &str) -> Option<PathBuf>;

    /// `parent` のウィンドウを親にしたモーダルの書き出し先のダイアログ。 既定は親なしの `pick_export_file`。
    fn pick_export_file_modal(
        &mut self,
        parent: &eframe::Frame,
        default_name: &str,
    ) -> Option<PathBuf> {
        let _ = parent;
        self.pick_export_file(default_name)
    }
}

/// OS のファイル選択ダイアログ (rfd)。
pub struct RfdFileDialog;

impl RfdFileDialog {
    fn audio_dialog(title: &str) -> rfd::FileDialog {
        rfd::FileDialog::new()
            .set_title(title)
            .add_filter("音声ファイル", &["wav", "flac", "mp3", "ogg"])
    }

    fn save_dialog() -> rfd::FileDialog {
        rfd::FileDialog::new().set_title("プロジェクトの保存先を選ぶ")
    }

    fn folder_dialog() -> rfd::FileDialog {
        rfd::FileDialog::new().set_title("開くプロジェクトのフォルダを選ぶ")
    }

    fn export_dialog(default_name: &str) -> rfd::FileDialog {
        rfd::FileDialog::new()
            .set_title("MIX 音源の書き出し先を選ぶ")
            .add_filter("WAV ファイル", &["wav"])
            .set_file_name(default_name)
    }
}

impl FileDialog for RfdFileDialog {
    fn pick_audio(&mut self, title: &str) -> Option<PathBuf> {
        Self::audio_dialog(title).pick_file()
    }

    fn pick_audio_modal(&mut self, parent: &eframe::Frame, title: &str) -> Option<PathBuf> {
        Self::audio_dialog(title).set_parent(parent).pick_file()
    }

    fn pick_save_project(&mut self) -> Option<PathBuf> {
        Self::save_dialog().save_file()
    }

    fn pick_save_project_modal(&mut self, parent: &eframe::Frame) -> Option<PathBuf> {
        Self::save_dialog().set_parent(parent).save_file()
    }

    fn pick_project_folder(&mut self) -> Option<PathBuf> {
        Self::folder_dialog().pick_folder()
    }

    fn pick_project_folder_modal(&mut self, parent: &eframe::Frame) -> Option<PathBuf> {
        Self::folder_dialog().set_parent(parent).pick_folder()
    }

    fn pick_export_file(&mut self, default_name: &str) -> Option<PathBuf> {
        Self::export_dialog(default_name).save_file()
    }

    fn pick_export_file_modal(
        &mut self,
        parent: &eframe::Frame,
        default_name: &str,
    ) -> Option<PathBuf> {
        Self::export_dialog(default_name)
            .set_parent(parent)
            .save_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_title_of_the_original_karaoke_is_the_same_as_the_other_originals() {
        assert_eq!(
            audio_title(Some(TrackRole::OriginalKaraoke)),
            "音声ファイルを選ぶ"
        );
    }
}
