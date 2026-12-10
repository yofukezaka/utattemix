//! オーディオ出力の抽象 (`AudioOutput`)。
//!
//! 実デバイス (`CpalOutput`) と、テストがコールバックを直接呼ぶ偽のデバイス (`FakeOutput`) が、
//! このトレイトを実装する。 デバイスの一覧の取得とストリームを開く・閉じる操作は、UI スレッドでなく
//! オーディオ出力の制御用のワーカースレッドで行う (呼び出し側の責務)。
//!
//! 出力は 2 チャンネル、32-bit float で開く。 開けないデバイスは `OpenError::Unusable` とする。

use std::fmt;
use std::sync::Arc;

use crate::engine::Engine;

/// 出力のサンプルレートの下限 (Hz)。
pub const MIN_OUTPUT_RATE: u32 = 8000;

/// 出力のサンプルレートの上限 (Hz)。
pub const MAX_OUTPUT_RATE: u32 = 384_000;

/// 出力のサンプルレートとして使える範囲 (8000 Hz 以上 384000 Hz 以下) に入っているか。
pub fn is_valid_output_rate(rate: u32) -> bool {
    (MIN_OUTPUT_RATE..=MAX_OUTPUT_RATE).contains(&rate)
}

/// 出力デバイス 1 台の情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// デバイスの名前。
    pub name: String,
    /// システムの既定のデバイスか。
    pub is_default: bool,
    /// 対応するサンプルレート (Hz。昇順、重複なし)。
    pub sample_rates: Vec<u32>,
    /// 対応するバッファサイズ (フレーム数) の範囲 (最小, 最大)。 範囲が分からないときは `None`。
    /// 実デバイスでは、ソフトウェアのスタックのとき各サンプルレートでのデバイスの周期のフレーム数の最小から最大まで
    /// (デバイスが受け付ける範囲そのものではなく、選択肢の目安。 `cpal_output.rs` の `buffer_range_of`)。
    pub buffer_range: Option<(u32, u32)>,
    /// デバイスの既定のサンプルレート (Hz)。 取得できなかったときは 0。
    pub default_sample_rate: u32,
    /// デバイスの既定のバッファサイズ (フレーム数)。 取得できなかったときは 0。
    pub default_buffer: u32,
}

/// ストリームを開けない理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// 出力デバイスが 1 つもない。
    NoDevice,
    /// デバイス `name` で、2 チャンネル・32-bit float のストリームを開けない (サンプルレートが範囲の外の場合を含む)。
    Unusable { name: String },
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::NoDevice => write!(f, "no output device"),
            OpenError::Unusable { name } => write!(f, "output device \"{name}\" is unusable"),
        }
    }
}

impl std::error::Error for OpenError {}

/// 開けなかったときの結果。 渡したエンジンを返す (開き直しに使い回すため)。
pub struct OpenFailure {
    pub error: OpenError,
    pub engine: Engine,
}

impl fmt::Debug for OpenFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenFailure")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

/// ストリームを開いている間にデバイスがエラーを報告したときに呼ぶ通知。
///
/// 実デバイス (cpal の WASAPI) では、データのコールバックと同じスレッドから、そのコールバックの呼び出しの
/// 外で呼ばれる (`cpal-0.18.2\src\host\wasapi\stream.rs` の `run_output` が `emit_error` を呼ぶ)。
/// 1 回のストリームにつき高々 1 回。 次のコールバックを遅らせないよう、待たない処理 (原子変数の更新、
/// チャンネルへの送信など) に限る。
pub type ErrorNotifier = Arc<dyn Fn() + Send + Sync>;

/// 出力デバイスの抽象。
pub trait AudioOutput: Send + Sync {
    /// 出力デバイスの一覧。 出力デバイスが 1 つもなければ空。
    fn devices(&self) -> Vec<DeviceInfo>;

    /// ストリームを開き、`engine` をコールバックにして鳴らし始める。
    ///
    /// - `device`: 名前で選んだデバイス。 `None` か、その名前のデバイスが見つからないときは、システムの
    ///   既定のデバイスを使う。 デバイスが 1 つもなければ `OpenError::NoDevice`。
    /// - `rate`: 出力のサンプルレート。 `engine` の出力のサンプルレート (`Engine::new` /
    ///   `Engine::set_output_rate`) と同じにしておくのは、呼び出し側の責務。 範囲の外なら
    ///   `OpenError::Unusable`。
    /// - `buffer`: バッファサイズ (フレーム数)。 `None` ならデバイスの既定値。
    /// - `on_error`: ストリームを開いている間のデバイスのエラーの通知。
    ///
    /// 開けなければ `engine` をそのまま返す。
    fn open(
        &self,
        device: Option<&str>,
        rate: u32,
        buffer: Option<u32>,
        engine: Engine,
        on_error: ErrorNotifier,
    ) -> Result<Box<dyn OutputStream>, Box<OpenFailure>>;
}

/// 開いているストリーム。 捨てると閉じる (エンジンも捨てる)。
pub trait OutputStream: Send {
    /// 実際に開いたデバイスの名前 (名前が見つからず既定のデバイスにした場合は、既定のデバイスの名前)。
    fn device_name(&self) -> &str;

    /// 開いたサンプルレート (Hz)。
    fn sample_rate(&self) -> u32;

    /// ストリームを閉じ、コールバックだった `engine` を返す。 戻った時点で、コールバックはもう呼ばれない。
    fn close(self: Box<Self>) -> Engine;
}
