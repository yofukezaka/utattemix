//! 起動処理 (f007、f013)。 ウィンドウを出す前に、UI スレッドで 1 回だけ行う。 ログを始め、自動保存のセッションの
//! フォルダと `session.lock` を作り、異常終了で残った自分以外のセッションを調べて、セッションに組み込む。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vox_core::logging::{self, LogGuard, Logging, RealLogFs};
use vox_core::{AutosaveFs, AutosaveSession, Clock, Session, app_data_base, default_autosave_dir};

use crate::messages::startup_failure_message;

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
    default_autosave_dir(&app_data_base())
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

/// 起動の失敗 (`run_native` がエラーを返した) を ERROR で書く。
pub fn log_startup_failed(error: &dyn std::fmt::Display) {
    tracing::error!(error = %error, "app failed to start");
}

/// `run_native` が終わったときに分かっていること。
pub struct FinishedRun {
    pub result: eframe::Result,
    /// アプリ (`VoxApp`) を作り終えたか。 偽なら、失敗は画面が出る前のものである。
    pub app_created: bool,
}

/// 起動の失敗を知らせる、本物の OS のメッセージの画面 (エラー、`OK` のボタン 1 つ) を出す。 閉じるまで戻らない。
/// 親のウィンドウはない。
pub fn show_startup_message(title: &str, text: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(title)
        .set_description(text)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// `run_native` が終わった後の処理。 失敗なら理由を書き、終了を書き、渡した行を書き終えるのを待つ (最大 2 秒)。
/// 画面が出る前の失敗なら、そのあとで `show_message` に題と文を渡す。 文には `log_file` (今回のログのファイル) が
/// あればその場所を入れる。 `run.result` はそのまま返す (終了コードは変わらない)。
pub fn finish(
    run: FinishedRun,
    pid: u32,
    guard: LogGuard,
    log_file: &Path,
    show_message: impl FnOnce(&str, &str),
) -> eframe::Result {
    let FinishedRun {
        result,
        app_created,
    } = run;
    if let Err(error) = &result {
        log_startup_failed(error);
    }
    log_exited(pid);
    // 渡したログの行を書き終えるのを待ってから終わる (最大 2 秒)
    drop(guard);
    // 起動した後の描画の失敗でも `run_native` は `Err` を返すので、アプリを作り終えたかで分ける
    if result.is_err() && !app_created {
        let log_file = log_file.is_file().then_some(log_file);
        show_message(crate::APP_TITLE, &startup_failure_message(log_file));
    }
    result
}
