//! `separation_choice` のテスト。 期待値は literal で書く。

use vox_model::{SEPARATION_MODELS, SeparationModel};

use crate::separation_choice::*;
use crate::vocal_separator::{GpuAdapter, SeparationDevice};

/// `GpuState` を表の 1 語で書く。 `Bytes` は、その専用メモリの GPU がある。
#[derive(Debug, Clone, Copy)]
enum Gpu {
    Probing,
    Absent,
    Bytes(u64),
}

fn state(gpu: Gpu) -> GpuState {
    match gpu {
        Gpu::Probing => GpuState::Probing,
        Gpu::Absent => GpuState::Known(None),
        Gpu::Bytes(dedicated_bytes) => GpuState::Known(Some(GpuAdapter {
            name: "Test GPU".to_string(),
            dedicated_bytes,
        })),
    }
}

#[test]
fn model_usability_depends_on_the_cpu_and_the_dedicated_memory() {
    use ModelUsability::{NoUsableGpu, Probing, Usable};
    let [distilled, full] = [&SEPARATION_MODELS[0], &SEPARATION_MODELS[1]];
    // (GPU、蒸留版、本家版)
    let table = [
        (Gpu::Probing, Usable, Probing),
        (Gpu::Absent, Usable, NoUsableGpu),
        (Gpu::Bytes(2_999_999_999), Usable, NoUsableGpu),
        (Gpu::Bytes(3_000_000_000), Usable, NoUsableGpu),
        (Gpu::Bytes(5_999_999_999), Usable, NoUsableGpu),
        (Gpu::Bytes(6_000_000_000), Usable, Usable),
    ];
    for (gpu, expected_distilled, expected_full) in table {
        assert_eq!(
            (
                model_usability(distilled, &state(gpu)),
                model_usability(full, &state(gpu))
            ),
            (expected_distilled, expected_full),
            "{gpu:?}"
        );
    }
}

/// 印のモデルの名前と、使うモデルの名前と動かす先。
fn choice(
    models: &'static [SeparationModel],
    saved: &str,
    gpu: Gpu,
) -> (&'static str, Option<(&'static str, SeparationDevice)>) {
    (
        shown_model(models, saved, &state(gpu)).display_name,
        active_model(models, saved, &state(gpu))
            .map(|active| (active.model.display_name, active.device)),
    )
}

#[test]
fn shown_and_active_models_for_every_saved_choice_and_gpu() {
    use SeparationDevice::{Cpu, Gpu as OnGpu};
    const D: &str = "蒸留版";
    const F: &str = "本家版";
    // (保存した値、GPU、印、使うモデル)
    let table = [
        ("distilled", Gpu::Probing, D, None),
        ("distilled", Gpu::Absent, D, Some((D, Cpu))),
        ("distilled", Gpu::Bytes(2_999_999_999), D, Some((D, Cpu))),
        ("distilled", Gpu::Bytes(3_000_000_000), D, Some((D, OnGpu))),
        ("distilled", Gpu::Bytes(5_999_999_999), D, Some((D, OnGpu))),
        ("distilled", Gpu::Bytes(6_000_000_000), D, Some((D, OnGpu))),
        ("full", Gpu::Probing, F, None),
        ("full", Gpu::Absent, D, Some((D, Cpu))),
        ("full", Gpu::Bytes(2_999_999_999), D, Some((D, Cpu))),
        ("full", Gpu::Bytes(3_000_000_000), D, Some((D, OnGpu))),
        ("full", Gpu::Bytes(5_999_999_999), D, Some((D, OnGpu))),
        ("full", Gpu::Bytes(6_000_000_000), F, Some((F, OnGpu))),
        ("unknown", Gpu::Probing, D, None),
        ("unknown", Gpu::Absent, D, Some((D, Cpu))),
        ("unknown", Gpu::Bytes(2_999_999_999), D, Some((D, Cpu))),
        ("unknown", Gpu::Bytes(3_000_000_000), D, Some((D, OnGpu))),
        ("unknown", Gpu::Bytes(5_999_999_999), D, Some((D, OnGpu))),
        ("unknown", Gpu::Bytes(6_000_000_000), D, Some((D, OnGpu))),
    ];
    for (saved, gpu, shown, active) in table {
        assert_eq!(
            choice(SEPARATION_MODELS, saved, gpu),
            (shown, active),
            "{saved} {gpu:?}"
        );
    }
}

#[test]
fn without_a_usable_gpu_the_first_model_that_runs_on_the_cpu_is_used() {
    // CPU で動くモデルが先頭でない一覧
    const REVERSED: &[SeparationModel] = &[SEPARATION_MODELS[1], SEPARATION_MODELS[0]];
    assert_eq!(
        choice(REVERSED, "full", Gpu::Absent),
        ("蒸留版", Some(("蒸留版", SeparationDevice::Cpu)))
    );
    // 知らない値は一覧の先頭 (本家版) で、同じように扱う
    assert_eq!(choice(REVERSED, "unknown", Gpu::Probing), ("本家版", None));
    assert_eq!(
        choice(REVERSED, "unknown", Gpu::Absent),
        ("蒸留版", Some(("蒸留版", SeparationDevice::Cpu)))
    );
}
