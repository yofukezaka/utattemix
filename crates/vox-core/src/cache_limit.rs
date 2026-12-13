//! キャッシュの上限 (GB 単位) の定数と、範囲へのそろえ。

/// 上限の既定値 (GB)。
pub const CACHE_LIMIT_DEFAULT_GB: u32 = 10;

/// 上限の最小値 (GB)。
pub const CACHE_LIMIT_MIN_GB: u32 = 1;

/// 上限の最大値 (GB)。
pub const CACHE_LIMIT_MAX_GB: u32 = 1000;

/// 1 GB のバイト数。 上限のバイト数は `gb as u64 * BYTES_PER_GB`。
pub const BYTES_PER_GB: u64 = 1024 * 1024 * 1024;

/// `gb` を `CACHE_LIMIT_MIN_GB` から `CACHE_LIMIT_MAX_GB` の範囲にそろえる。
pub fn clamp_cache_limit_gb(gb: u32) -> u32 {
    gb.clamp(CACHE_LIMIT_MIN_GB, CACHE_LIMIT_MAX_GB)
}
