//! 起動処理 (f007、f013)。 ウィンドウを出す前に、UI スレッドで 1 回だけ行う。 ログを始め、自動保存のセッションの
//! フォルダと `session.lock` を作り、異常終了で残った自分以外のセッションを調べて、セッションに組み込む。

use std::path::PathBuf;
use std::sync::Arc;

use vox_core::logging::{self, Logging, RealLogFs};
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

/// ログを始める (f013)。 `dir` はログのフォルダ。 失敗しない。 フォルダを作れないなどの失敗は、ログの行を捨てるだけで、
/// どこにも表示しない。 全体の購読者に設定するのは `main` の仕事で、ここでは設定しない。
pub fn start_logging(dir: PathBuf, clock: &dyn Clock, pid: u32) -> Logging {
    logging::start(dir, clock, pid, Arc::new(RealLogFs))
}

/// アプリの起動を書く。 購読者の設定の直後に呼ぶ。
pub fn log_started(pid: u32) {
    tracing::info!(version = %env!("CARGO_PKG_VERSION"), pid, "app started");
}

/// ウィンドウを閉じた後のアプリの終了を書く。
pub fn log_exited(pid: u32) {
    tracing::info!(version = %env!("CARGO_PKG_VERSION"), pid, "app exited");
}
