//! 起動処理 (f007)。 ウィンドウを出す前に、UI スレッドで 1 回だけ行う。 自動保存のセッションのフォルダと
//! `session.lock` を作り、異常終了で残った自分以外のセッションを調べて、セッションに組み込む。

use std::path::PathBuf;
use std::sync::Arc;

use vox_core::{AutosaveFs, AutosaveSession, Clock, Session, default_autosave_dir};

/// 自動保存のセッションを始めて、`session` に組み込む。 `dir` は自動保存のフォルダ。 自分のセッションのフォルダと
/// `session.lock` を作れなくても続ける (状態に残り、ステータス表示に知らせる)。 残ったセッションは、この中で
/// 調べ、提案の扱いが決まるまで `session.lock` を開いたまま持つ。
pub fn start_autosave(
    session: &mut Session,
    dir: PathBuf,
    clock: Arc<dyn Clock>,
    fs: Arc<dyn AutosaveFs>,
    pid: u32,
) {
    let mut autosave = AutosaveSession::start(dir, clock, fs, pid);
    autosave.scan_leftovers();
    session.attach_autosave(autosave);
}

/// 既定の自動保存のフォルダ `%LOCALAPPDATA%\Utattemix\autosave`。 `%LOCALAPPDATA%` がなければ一時フォルダの下にする。
pub fn default_dir() -> PathBuf {
    let base = match std::env::var_os("LOCALAPPDATA") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => std::env::temp_dir(),
    };
    default_autosave_dir(&base)
}
