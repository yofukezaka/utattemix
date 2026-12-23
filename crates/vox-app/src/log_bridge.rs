//! `log` クレートの受け手 (#340)。 eframe は、配置の記憶のファイルの失敗 (書けない、RON として読めない) を `log` で
//! 知らせる。 それだけを tracing の出来事にする。 ターゲットが vox-app のものになるので、vox-core の絞り込み
//! (`logging.rs`) を通ってファイルに残る。 `log` のほかの記録 (winit、wgpu など) はすべて捨てる。

/// eframe がファイルの読み書きの失敗を書くときのターゲット
const EFRAME_STORAGE_TARGET: &str = "eframe::native::file_storage";

/// eframe の保存の失敗だけを tracing に渡す受け手
pub struct EframeStorageLog;

impl log::Log for EframeStorageLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        // `log` のレベルは、重いものほど小さい
        metadata.target() == EFRAME_STORAGE_TARGET && metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        // `log` のマクロは `enabled` を呼ばないので、ここで確かめる
        if !self.enabled(record.metadata()) {
            return;
        }
        if record.level() == log::Level::Error {
            tracing::error!(detail = %record.args(), "eframe storage failed");
        } else {
            tracing::warn!(detail = %record.args(), "eframe storage failed");
        }
    }

    fn flush(&self) {}
}

/// 受け手を設定する。 プロセスで 1 回だけ、tracing の全体の購読者を設定した後、eframe がファイルを読む前に呼ぶ。
/// 設定できなければ WARN を 1 行書いて続ける
pub fn install() {
    static BRIDGE: EframeStorageLog = EframeStorageLog;
    match log::set_logger(&BRIDGE) {
        Ok(()) => log::set_max_level(log::LevelFilter::Warn),
        Err(error) => tracing::warn!(error = %error, "log receiver cannot be set"),
    }
}
