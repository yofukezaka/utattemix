//! GPU の一覧の 1 つと、分離で使う GPU の選び方。

use std::cmp::Reverse;

/// GPU を指す OS の識別子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Luid {
    pub high: i32,
    pub low: u32,
}

/// GPU の一覧の 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub luid: Luid,
    pub dedicated_bytes: u64,
    pub software_flag: bool,
}

/// Microsoft Basic Render Driver の (vendor, device)。 ソフトウェアの旗が立たないことがある。
const BASIC_RENDER_DRIVER: (u32, u32) = (0x1414, 0x008c);

/// ソフトウェアで動くものを除き、専用メモリが最も大きい GPU。 同じ大きさなら一覧で先のもの。
pub fn select_adapter(adapters: &[Adapter]) -> Option<&Adapter> {
    adapters
        .iter()
        .filter(|adapter| {
            !adapter.software_flag && (adapter.vendor_id, adapter.device_id) != BASIC_RENDER_DRIVER
        })
        .min_by_key(|adapter| Reverse(adapter.dedicated_bytes))
}
