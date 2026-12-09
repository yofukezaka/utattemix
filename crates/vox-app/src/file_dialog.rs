//! ファイル選択ダイアログ。 トレイトの裏に置き、テストではパスを直接返す偽の実装を使う。

use std::path::PathBuf;

/// 音声ファイルを選ばせるダイアログ。
pub trait FileDialog {
    /// ダイアログを開いて、選んだファイルのパスを返す。 キャンセルした (閉じた) ときは `None`。
    fn pick_audio(&mut self) -> Option<PathBuf>;

    /// `parent` のウィンドウを親にしたモーダルのダイアログを開く。 表示中は親のウィンドウの操作を受け付けない。
    /// 既定は親なしの `pick_audio`。
    fn pick_audio_modal(&mut self, parent: &eframe::Frame) -> Option<PathBuf> {
        let _ = parent;
        self.pick_audio()
    }
}

/// OS のファイル選択ダイアログ (rfd)。
pub struct RfdFileDialog;

impl RfdFileDialog {
    fn dialog() -> rfd::FileDialog {
        rfd::FileDialog::new()
            .set_title("音声ファイルを選ぶ")
            .add_filter("音声ファイル", &["wav", "flac", "mp3", "ogg"])
    }
}

impl FileDialog for RfdFileDialog {
    fn pick_audio(&mut self) -> Option<PathBuf> {
        Self::dialog().pick_file()
    }

    fn pick_audio_modal(&mut self, parent: &eframe::Frame) -> Option<PathBuf> {
        Self::dialog().set_parent(parent).pick_file()
    }
}
