//! DXGI の GPU の一覧と、WebGPU の `adapterIndex`。

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D12::{D3D12CreateDevice, ID3D12Device};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
    DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
};

use crate::adapter::{Adapter, Luid};

/// GPU の一覧。 OS が列挙する順。
pub(crate) fn adapters() -> Result<Vec<Adapter>, String> {
    enum_order().map_err(|error| error.to_string())
}

/// `luid` の GPU を指す `adapterIndex`。 番号は、推論するのと同じプロセスで求める。
pub(crate) fn adapter_index(luid: Luid) -> Result<Option<u32>, String> {
    let order = preference_order().map_err(|error| error.to_string())?;
    index_among(
        &order,
        can_make_device,
        |adapter| describe(adapter).map(|found| found.luid),
        luid,
    )
    .map_err(|error| error.to_string())
}

/// 0 番から、ないと言われるまで集める。
fn collect_all<T>(
    mut get: impl FnMut(u32) -> windows::core::Result<T>,
) -> windows::core::Result<Vec<T>> {
    let mut found = Vec::new();
    for index in 0.. {
        match get(index) {
            Ok(item) => found.push(item),
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(error),
        }
    }
    Ok(found)
}

fn luid_of(luid: LUID) -> Luid {
    Luid {
        high: luid.HighPart,
        low: luid.LowPart,
    }
}

fn describe(adapter: &IDXGIAdapter1) -> windows::core::Result<Adapter> {
    // SAFETY: 列挙で得た生きているアダプターを読むだけ
    let desc = unsafe { adapter.GetDesc1() }?;
    let end = desc
        .Description
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(desc.Description.len());
    Ok(Adapter {
        name: String::from_utf16_lossy(&desc.Description[..end]),
        vendor_id: desc.VendorId,
        device_id: desc.DeviceId,
        luid: luid_of(desc.AdapterLuid),
        dedicated_bytes: desc.DedicatedVideoMemory as u64,
        software_flag: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
    })
}

fn enum_order() -> windows::core::Result<Vec<Adapter>> {
    // SAFETY: 引数のない作成の呼び出し
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
    // SAFETY: 生きているファクトリーに、番号を渡して尋ねる
    collect_all(|index| unsafe { factory.EnumAdapters1(index) })?
        .iter()
        .map(describe)
        .collect()
}

/// Dawn が `adapterIndex` で数えるときの順 (性能の高い順)。
fn preference_order() -> windows::core::Result<Vec<IDXGIAdapter1>> {
    // SAFETY: 引数のない作成の呼び出し
    let factory: IDXGIFactory6 = unsafe { CreateDXGIFactory1() }?;
    collect_all(|index| {
        // SAFETY: 生きているファクトリーに、番号を渡して尋ねる
        unsafe { factory.EnumAdapterByGpuPreference(index, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) }
    })
}

fn can_make_device(adapter: &IDXGIAdapter1) -> bool {
    // SAFETY: 出力先に null を渡すと、デバイスを作らずに作れるかだけを答える
    unsafe {
        D3D12CreateDevice(
            adapter,
            D3D_FEATURE_LEVEL_11_0,
            std::ptr::null_mut::<Option<ID3D12Device>>(),
        )
    }
    .is_ok()
}

/// `order` のうち `capable` のものだけを 0 から数えて、`luid` が `target` のものの番号を求める。
/// 作れないものの `luid` は読まない。 読めないだけで一覧全体の失敗にしないため。
fn index_among<T, E>(
    order: &[T],
    capable: impl Fn(&T) -> bool,
    luid: impl Fn(&T) -> Result<Luid, E>,
    target: Luid,
) -> Result<Option<u32>, E> {
    let counted = order.iter().filter(|adapter| capable(adapter));
    for (index, adapter) in (0..).zip(counted) {
        if luid(adapter)? == target {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::select_adapter;

    const A: Luid = Luid { high: 0, low: 1 };
    const B: Luid = Luid { high: 0, low: 2 };
    const C: Luid = Luid { high: 1, low: 2 };

    #[test]
    fn only_gpus_that_can_make_a_device_are_read_and_counted() {
        let order = [(A, false), (B, true), (C, true)];
        let index = |target| {
            index_among(
                &order,
                |&(_, capable)| capable,
                // 作れない GPU は、読もうとすると失敗する
                |&(luid, capable)| if capable { Ok(luid) } else { Err("unreadable") },
                target,
            )
        };
        assert_eq!(index(B), Ok(Some(0)));
        assert_eq!(index(C), Ok(Some(1)));
        assert_eq!(index(A), Ok(None));
    }

    #[test]
    fn a_capable_gpu_that_cannot_be_read_is_a_failure() {
        let failed = index_among(&[()], |()| true, |()| Err("unreadable"), A);
        assert_eq!(failed, Err("unreadable"));
    }

    #[test]
    fn the_index_of_the_chosen_gpu_points_at_it() {
        let adapters = adapters().expect("list the GPUs");
        let unknown = Luid {
            high: -1,
            low: u32::MAX,
        };
        assert_eq!(adapter_index(unknown), Ok(None));

        let Some(selected) = select_adapter(&adapters) else {
            return;
        };
        let capable: Vec<Luid> = preference_order()
            .expect("list the GPUs by performance")
            .iter()
            .filter(|adapter| can_make_device(adapter))
            .map(|adapter| describe(adapter).expect("describe the GPU").luid)
            .collect();
        match adapter_index(selected.luid).expect("list the GPUs by performance") {
            Some(index) => assert_eq!(capable.get(index as usize), Some(&selected.luid)),
            // D3D12 のデバイスを作れない GPU には番号がない
            None => assert!(!capable.contains(&selected.luid), "{selected:?}"),
        }
    }
}
