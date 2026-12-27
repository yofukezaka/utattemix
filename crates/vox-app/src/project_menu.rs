//! 「ファイル」メニューの操作の種類と、項目を無効にする条件。 項目の並べ方は `app/menu.rs` の `file_menu` にある。

use std::path::PathBuf;

use crate::availability::{Availability, OPENING, SAVING};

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

impl MenuState {
    /// 「新規プロジェクト」「開く…」と、「最近使ったプロジェクト」の一覧の項目。
    pub fn replace(self) -> Availability {
        Availability::when(!self.saving && !self.opening, || {
            Some(if self.saving { SAVING } else { OPENING })
        })
    }

    /// 「保存」と「名前を付けて保存…」。
    pub fn save(self) -> Availability {
        Availability::when(!self.saving, || Some(SAVING))
    }
}
