//! 「ファイル」メニューの操作の種類と、項目を無効にする条件。 項目の並べ方は `app/menu.rs` の `file_menu` にある。

use std::path::PathBuf;

/// 「ファイル」メニューで選ばれる操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileAction {
    New,
    Open,
    Save,
    SaveAs,
    /// 「MIX 音源を書き出す…」。 書き出しの設定画面を開く。
    Export,
    /// 「最近使ったプロジェクト」の項目。 そのフォルダを開く。
    OpenRecent(PathBuf),
    /// 「最近使ったプロジェクト」の「一覧をすべて消す」。
    ClearRecent,
    /// 「終了」。 ウィンドウの閉じる要求と同じに扱う。
    Quit,
}

/// どの項目を無効にするか。 保存の最中は 4 つとも、開くジョブの最中は「新規プロジェクト」と「開く…」を無効にする。
/// 「最近使ったプロジェクト」の項目は、「開く…」と同じ条件で無効にする (「一覧をすべて消す」は無効にしない)。
#[derive(Debug, Clone, Copy)]
pub struct MenuState {
    pub saving: bool,
    pub opening: bool,
}
