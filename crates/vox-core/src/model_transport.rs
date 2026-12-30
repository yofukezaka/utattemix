//! 分離のモデルを受け取る通信の口 (f225)。 本番は `WinHttpTransport`、テストは偽物。

use std::io::Read;

/// 通信の失敗の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    /// つながらない (証明書の確かめに落ちたときを含む)、途中で切れた。
    Connection,
    /// ダウンロード元にファイルがない。
    NotFound,
    /// ほかの応答。
    BadResponse,
}

/// 成功した応答。
pub struct TransportResponse {
    /// 応答が名乗る本文の大きさ。
    pub content_length: Option<u64>,
    /// 本文。 読み込みの `Err` は、途中で切れたことを表す。
    pub body: Box<dyn Read + Send>,
}

/// 終わるまで戻らないので、裏のスレッドで呼ぶ。 `https://` で始まらない URL は通信せずに `BadResponse`。
pub trait ModelTransport: Send + Sync {
    fn get(&self, url: &str) -> Result<TransportResponse, TransportError>;
}
