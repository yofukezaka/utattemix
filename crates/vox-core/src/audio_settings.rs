//! オーディオ設定 (出力デバイス・サンプルレート・バッファサイズ) と、設定から実際に開く出力を決める規則。
//!
//! 画面の文は vox-app が作る。 ここでは種類と値だけを返す。

use vox_engine::{DeviceInfo, OpenError, is_valid_output_rate};
use vox_model::TrackRole;

/// 設定できるサンプルレート (Hz) の固定値。 `settings.json` が受け付ける整数もこの 6 つに限る。
pub const RATE_CHOICES: [u32; 6] = [44100, 48000, 88200, 96000, 176400, 192000];

/// 設定できるバッファサイズ (フレーム数) の固定値。 `settings.json` が受け付ける整数もこの 7 つに限る。
pub const BUFFER_CHOICES: [u32; 7] = [64, 128, 256, 512, 1024, 2048, 4096];

/// 出力デバイスの選択。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeviceChoice {
    /// システムの既定のデバイス。
    #[default]
    SystemDefault,
    /// 名前で選んだデバイス。
    Named(String),
}

/// サンプルレートの選択。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RateChoice {
    /// 歌ってみたボーカルのトラックのソースのサンプルレートに合わせる。
    #[default]
    MatchCoverVocal,
    /// 固定のサンプルレート (Hz)。
    Fixed(u32),
}

/// バッファサイズの選択。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BufferChoice {
    /// デバイスの既定値。
    #[default]
    DeviceDefault,
    /// 固定のバッファサイズ (フレーム数)。
    Fixed(u32),
}

/// オーディオ設定。 `Default` は既定値 (システムの既定のデバイス、ボーカル音源に合わせる、デバイスの既定値)。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioSettings {
    pub device: DeviceChoice,
    pub rate: RateChoice,
    pub buffer: BufferChoice,
}

/// 出力のサンプルレートが既定のレートにフォールバックした理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateFallback {
    /// 「ボーカル音源に合わせる」だが、歌ってみたボーカルのトラックがない。
    NoCoverVocal { default: u32 },
    /// 選んだ (または合わせる) サンプルレートに出力デバイスが対応していない。
    Unsupported { requested: u32, default: u32 },
}

/// 設定と出力デバイスの一覧から決めた、実際に開く出力。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedOutput {
    /// 使うデバイスの名前。
    pub device: String,
    /// 出力のサンプルレート (Hz)。
    pub rate: u32,
    /// 開くバッファサイズ。 `None` はデバイスの既定値。
    pub buffer: Option<u32>,
    pub rate_fallback: Option<RateFallback>,
    /// 選んだバッファサイズにデバイスが対応せず、デバイスの既定値にしたときの、選んだ値。
    pub buffer_fallback: Option<u32>,
}

/// 「出力デバイス」の選択肢の 1 項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceOption {
    pub choice: DeviceChoice,
    /// `false` は、保存された名前のデバイスが一覧になく、`(見つかりません)` と表示する項目。
    pub available: bool,
}

/// 「サンプルレート」の選択肢の 1 項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateOption {
    pub choice: RateChoice,
    /// `false` は、選んだ値に今のデバイスが対応せず、`(対応していません)` と表示する項目。
    pub supported: bool,
}

/// 「バッファサイズ」の選択肢の 1 項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferOption {
    pub choice: BufferChoice,
    /// `false` は、選んだ値に今のデバイスが対応せず、`(対応していません)` と表示する項目。
    pub supported: bool,
}

/// 設定が指すデバイス。 名前で選んでいて見つからない場合と「システムの既定のデバイス」は、既定のデバイス
/// (一覧に既定の印のものがなければ先頭) を返す。 一覧が空なら `None`。
pub fn find_device<'a>(
    settings: &AudioSettings,
    devices: &'a [DeviceInfo],
) -> Option<&'a DeviceInfo> {
    if let DeviceChoice::Named(name) = &settings.device
        && let Some(found) = devices.iter().find(|device| &device.name == name)
    {
        return Some(found);
    }
    devices
        .iter()
        .find(|device| device.is_default)
        .or_else(|| devices.first())
}

/// 名前で選んだデバイスが一覧にないときの、その名前。
pub fn missing_device_name(settings: &AudioSettings, devices: &[DeviceInfo]) -> Option<String> {
    match &settings.device {
        DeviceChoice::Named(name) if !devices.iter().any(|device| &device.name == name) => {
            Some(name.clone())
        }
        _ => None,
    }
}

/// トラックの役割とソースのサンプルレートの並び (トラック一覧の上から) から、「ボーカル音源に合わせる」の
/// レートを決める。 歌ってみたボーカルのトラックが複数あれば、最も上のもの。
pub fn cover_vocal_rate(tracks: impl IntoIterator<Item = (TrackRole, u32)>) -> Option<u32> {
    tracks
        .into_iter()
        .find(|(role, _)| *role == TrackRole::CoverVocal)
        .map(|(_, rate)| rate)
}

/// 設定から、実際に開く出力を決める。
///
/// - 出力デバイスが 1 つもなければ `OpenError::NoDevice`。
/// - サンプルレートは、選んだ (または合わせる) レートにデバイスが対応していればそのレート。 対応していない、
///   または合わせる先のトラックがなければ、デバイスの既定のサンプルレート (`rate_fallback` に理由を入れる)。
/// - 決めたレートが 8000 Hz 以上 384000 Hz 以下の範囲の外なら `OpenError::Unusable`。
/// - バッファサイズは、選んだ値がデバイスの対応する範囲 (両端を含む) に入っていればその値。 範囲の外、
///   またはデバイスが範囲を報告しないときは、デバイスの既定値 (`buffer` は `None`、`buffer_fallback` に選んだ値)。
pub fn resolve_output(
    settings: &AudioSettings,
    devices: &[DeviceInfo],
    cover_vocal_rate: Option<u32>,
) -> Result<ResolvedOutput, OpenError> {
    let device = find_device(settings, devices).ok_or(OpenError::NoDevice)?;
    let default = device.default_sample_rate;

    let requested = match settings.rate {
        RateChoice::MatchCoverVocal => cover_vocal_rate,
        RateChoice::Fixed(rate) => Some(rate),
    };
    let (rate, rate_fallback) = match requested {
        None => (default, Some(RateFallback::NoCoverVocal { default })),
        Some(rate) if device.sample_rates.contains(&rate) => (rate, None),
        Some(requested) => (
            default,
            Some(RateFallback::Unsupported { requested, default }),
        ),
    };
    if !is_valid_output_rate(rate) {
        return Err(OpenError::Unusable {
            name: device.name.clone(),
        });
    }

    let (buffer, buffer_fallback) = match settings.buffer {
        BufferChoice::DeviceDefault => (None, None),
        BufferChoice::Fixed(size) if buffer_in_range(device, size) => (Some(size), None),
        BufferChoice::Fixed(size) => (None, Some(size)),
    };

    Ok(ResolvedOutput {
        device: device.name.clone(),
        rate,
        buffer,
        rate_fallback,
        buffer_fallback,
    })
}

/// バッファサイズがデバイスの対応する範囲 (両端を含む) に入っているか。 範囲が分からないデバイスでは入らない。
fn buffer_in_range(device: &DeviceInfo, size: u32) -> bool {
    device
        .buffer_range
        .is_some_and(|(min, max)| (min..=max).contains(&size))
}

/// 「出力デバイス」の選択肢。 保存された名前のデバイスが一覧にないときは、その名前の項目を先頭に加える。
pub fn device_options(settings: &AudioSettings, devices: &[DeviceInfo]) -> Vec<DeviceOption> {
    let mut options = Vec::with_capacity(devices.len() + 2);
    if let Some(name) = missing_device_name(settings, devices) {
        options.push(DeviceOption {
            choice: DeviceChoice::Named(name),
            available: false,
        });
    }
    options.push(DeviceOption {
        choice: DeviceChoice::SystemDefault,
        available: true,
    });
    options.extend(devices.iter().map(|device| DeviceOption {
        choice: DeviceChoice::Named(device.name.clone()),
        available: true,
    }));
    options
}

/// 「サンプルレート」の選択肢。 `device` は設定が指すデバイス (`find_device`)。 選んだ固定値にデバイスが
/// 対応していないときは、その値の項目を先頭に加える。
pub fn rate_options(settings: &AudioSettings, device: Option<&DeviceInfo>) -> Vec<RateOption> {
    let supported: Vec<u32> = RATE_CHOICES
        .into_iter()
        .filter(|rate| device.is_some_and(|device| device.sample_rates.contains(rate)))
        .collect();
    let mut options = Vec::with_capacity(supported.len() + 2);
    if let RateChoice::Fixed(rate) = settings.rate
        && !supported.contains(&rate)
    {
        options.push(RateOption {
            choice: RateChoice::Fixed(rate),
            supported: false,
        });
    }
    options.push(RateOption {
        choice: RateChoice::MatchCoverVocal,
        supported: true,
    });
    options.extend(supported.into_iter().map(|rate| RateOption {
        choice: RateChoice::Fixed(rate),
        supported: true,
    }));
    options
}

/// 「バッファサイズ」の選択肢。 `device` は設定が指すデバイス (`find_device`)。 選んだ固定値にデバイスが
/// 対応していないときは、その値の項目を先頭に加える。
pub fn buffer_options(settings: &AudioSettings, device: Option<&DeviceInfo>) -> Vec<BufferOption> {
    let supported: Vec<u32> = BUFFER_CHOICES
        .into_iter()
        .filter(|size| device.is_some_and(|device| buffer_in_range(device, *size)))
        .collect();
    let mut options = Vec::with_capacity(supported.len() + 2);
    if let BufferChoice::Fixed(size) = settings.buffer
        && !supported.contains(&size)
    {
        options.push(BufferOption {
            choice: BufferChoice::Fixed(size),
            supported: false,
        });
    }
    options.push(BufferOption {
        choice: BufferChoice::DeviceDefault,
        supported: true,
    });
    options.extend(supported.into_iter().map(|size| BufferOption {
        choice: BufferChoice::Fixed(size),
        supported: true,
    }));
    options
}
