//! `audio_settings` のテスト。 ID は feature doc f004 の `## テスト` の `### オーディオ設定 (vox-core)`。
//! 期待値は literal で書く。

use vox_engine::{DeviceInfo, OpenError};
use vox_model::TrackRole;

use crate::audio_settings::*;

/// デバイス 1 台の情報。 範囲 `None` はバッファサイズの範囲が分からないデバイス。
fn device(
    name: &str,
    is_default: bool,
    rates: &[u32],
    range: Option<(u32, u32)>,
    default_rate: u32,
) -> DeviceInfo {
    DeviceInfo {
        name: name.to_string(),
        is_default,
        sample_rates: rates.to_vec(),
        buffer_range: range,
        default_sample_rate: default_rate,
        default_buffer: 480,
    }
}

/// 既定のデバイス 1 台 (`Speakers (Test)`、既定のレート 48000、バッファサイズの範囲 64〜2048)。
fn speakers(rates: &[u32]) -> Vec<DeviceInfo> {
    vec![device(
        "Speakers (Test)",
        true,
        rates,
        Some((64, 2048)),
        48000,
    )]
}

fn rate_settings(rate: RateChoice) -> AudioSettings {
    AudioSettings {
        rate,
        ..AudioSettings::default()
    }
}

fn buffer_settings(buffer: BufferChoice) -> AudioSettings {
    AudioSettings {
        buffer,
        ..AudioSettings::default()
    }
}

// ---- 既定値 ----

#[test]
fn default_settings_are_system_default_match_cover_vocal_and_device_default() {
    assert_eq!(
        AudioSettings::default(),
        AudioSettings {
            device: DeviceChoice::SystemDefault,
            rate: RateChoice::MatchCoverVocal,
            buffer: BufferChoice::DeviceDefault,
        }
    );
}

// ---- D1〜D5: サンプルレートの決定 ----

#[test]
fn d1_match_cover_vocal_uses_the_cover_vocal_rate_when_supported() {
    let resolved = resolve_output(
        &AudioSettings::default(),
        &speakers(&[44100, 48000]),
        Some(44100),
    )
    .unwrap();
    assert_eq!(resolved.rate, 44100);
    assert_eq!(resolved.rate_fallback, None);
    assert_eq!(resolved.device, "Speakers (Test)");
}

#[test]
fn d2_match_cover_vocal_falls_back_to_the_default_rate_when_unsupported() {
    let resolved =
        resolve_output(&AudioSettings::default(), &speakers(&[48000]), Some(44100)).unwrap();
    assert_eq!(resolved.rate, 48000);
    assert_eq!(
        resolved.rate_fallback,
        Some(RateFallback::Unsupported {
            requested: 44100,
            default: 48000
        })
    );
}

#[test]
fn d3_match_cover_vocal_without_a_cover_vocal_track_uses_the_default_rate() {
    let resolved =
        resolve_output(&AudioSettings::default(), &speakers(&[44100, 48000]), None).unwrap();
    assert_eq!(resolved.rate, 48000);
    assert_eq!(
        resolved.rate_fallback,
        Some(RateFallback::NoCoverVocal { default: 48000 })
    );
}

#[test]
fn d4_cover_vocal_rate_is_the_topmost_cover_vocal_track() {
    let tracks = [
        (TrackRole::Karaoke, 96000),
        (TrackRole::CoverVocal, 44100),
        (TrackRole::CoverVocal, 48000),
    ];
    assert_eq!(cover_vocal_rate(tracks), Some(44100));

    let reversed = [
        (TrackRole::CoverVocal, 48000),
        (TrackRole::CoverVocal, 44100),
    ];
    assert_eq!(cover_vocal_rate(reversed), Some(48000));
}

#[test]
fn d4_cover_vocal_rate_is_none_without_a_cover_vocal_track() {
    let tracks = [
        (TrackRole::Karaoke, 44100),
        (TrackRole::OriginalMix, 48000),
        (TrackRole::OriginalVocal, 48000),
    ];
    assert_eq!(cover_vocal_rate(tracks), None);
    assert_eq!(cover_vocal_rate(Vec::new()), None);
}

#[test]
fn d5_fixed_rate_is_used_when_supported_and_falls_back_when_not() {
    let settings = rate_settings(RateChoice::Fixed(96000));

    let supported = resolve_output(&settings, &speakers(&[48000, 96000]), Some(44100)).unwrap();
    assert_eq!(supported.rate, 96000);
    assert_eq!(supported.rate_fallback, None);

    let unsupported = resolve_output(&settings, &speakers(&[48000]), Some(44100)).unwrap();
    assert_eq!(unsupported.rate, 48000);
    assert_eq!(
        unsupported.rate_fallback,
        Some(RateFallback::Unsupported {
            requested: 96000,
            default: 48000
        })
    );
}

#[test]
fn fixed_rate_ignores_the_cover_vocal_rate() {
    let settings = rate_settings(RateChoice::Fixed(48000));
    let resolved = resolve_output(&settings, &speakers(&[44100, 48000]), Some(44100)).unwrap();
    assert_eq!(resolved.rate, 48000);
    assert_eq!(resolved.rate_fallback, None);
}

// ---- D22: 出力のサンプルレートの範囲 ----

#[test]
fn d22_default_rate_at_the_lower_limit_is_usable_and_one_below_is_not() {
    let settings = rate_settings(RateChoice::Fixed(96000));
    let at_limit = vec![device("Speakers (Test)", true, &[44100], None, 8000)];
    let resolved = resolve_output(&settings, &at_limit, None).unwrap();
    assert_eq!(resolved.rate, 8000);
    assert_eq!(
        resolved.rate_fallback,
        Some(RateFallback::Unsupported {
            requested: 96000,
            default: 8000
        })
    );

    let below = vec![device("Speakers (Test)", true, &[44100], None, 7999)];
    assert_eq!(
        resolve_output(&settings, &below, None),
        Err(OpenError::Unusable {
            name: "Speakers (Test)".to_string()
        })
    );
}

#[test]
fn d22_default_rate_at_the_upper_limit_is_usable_and_one_above_is_not() {
    let settings = rate_settings(RateChoice::Fixed(96000));
    let at_limit = vec![device("Speakers (Test)", true, &[44100], None, 384000)];
    assert_eq!(
        resolve_output(&settings, &at_limit, None).unwrap().rate,
        384000
    );

    let above = vec![device("Speakers (Test)", true, &[44100], None, 384001)];
    assert_eq!(
        resolve_output(&settings, &above, None),
        Err(OpenError::Unusable {
            name: "Speakers (Test)".to_string()
        })
    );
}

#[test]
fn d22_default_rate_that_could_not_be_read_is_unusable() {
    let devices = vec![device("Speakers (Test)", true, &[44100], None, 0)];
    assert_eq!(
        resolve_output(&AudioSettings::default(), &devices, None),
        Err(OpenError::Unusable {
            name: "Speakers (Test)".to_string()
        })
    );
}

#[test]
fn a_supported_rate_outside_the_output_range_is_unusable() {
    // 固定値の選択肢にない値 (400000) を直接組み立てる。 対応していても、範囲の外なら開かない
    let settings = rate_settings(RateChoice::Fixed(400_000));
    let devices = vec![device("Odd", true, &[400_000], None, 48000)];
    assert_eq!(
        resolve_output(&settings, &devices, None),
        Err(OpenError::Unusable {
            name: "Odd".to_string()
        })
    );
}

// ---- D8、D17、D23: バッファサイズの決定 ----

fn range_device(range: Option<(u32, u32)>) -> Vec<DeviceInfo> {
    vec![device("Speakers (Test)", true, &[48000], range, 48000)]
}

#[test]
fn d8_buffer_inside_the_device_range_is_used() {
    let devices = range_device(Some((128, 2048)));
    for (size, expected) in [(2048, 2048), (128, 128)] {
        let resolved =
            resolve_output(&buffer_settings(BufferChoice::Fixed(size)), &devices, None).unwrap();
        assert_eq!(resolved.buffer, Some(expected), "バッファサイズ {size}");
        assert_eq!(resolved.buffer_fallback, None, "バッファサイズ {size}");
    }
}

#[test]
fn d8_buffer_outside_the_device_range_falls_back_to_the_device_default() {
    let devices = range_device(Some((128, 2048)));
    for size in [4096, 64, 2049, 127] {
        let resolved =
            resolve_output(&buffer_settings(BufferChoice::Fixed(size)), &devices, None).unwrap();
        assert_eq!(resolved.buffer, None, "バッファサイズ {size}");
        assert_eq!(
            resolved.buffer_fallback,
            Some(size),
            "バッファサイズ {size}"
        );
    }
}

#[test]
fn device_default_buffer_opens_with_none_and_no_fallback() {
    let resolved = resolve_output(&AudioSettings::default(), &range_device(None), None).unwrap();
    assert_eq!(resolved.buffer, None);
    assert_eq!(resolved.buffer_fallback, None);
}

#[test]
fn d17_integer_buffer_on_a_device_without_a_range_falls_back() {
    let resolved = resolve_output(
        &buffer_settings(BufferChoice::Fixed(512)),
        &range_device(None),
        None,
    )
    .unwrap();
    assert_eq!(resolved.buffer, None);
    assert_eq!(resolved.buffer_fallback, Some(512));
}

#[test]
fn d23_rate_and_buffer_fallbacks_happen_together() {
    let settings = AudioSettings {
        device: DeviceChoice::SystemDefault,
        rate: RateChoice::Fixed(44100),
        buffer: BufferChoice::Fixed(64),
    };
    let resolved = resolve_output(&settings, &range_device(Some((128, 2048))), None).unwrap();
    assert_eq!(
        resolved,
        ResolvedOutput {
            device: "Speakers (Test)".to_string(),
            rate: 48000,
            buffer: None,
            rate_fallback: Some(RateFallback::Unsupported {
                requested: 44100,
                default: 48000
            }),
            buffer_fallback: Some(64),
        }
    );
}

// ---- デバイスの選択 ----

fn two_devices() -> Vec<DeviceInfo> {
    vec![
        device("Speakers B", false, &[44100], Some((64, 2048)), 44100),
        device("Speakers (Test)", true, &[48000], Some((64, 2048)), 48000),
    ]
}

#[test]
fn system_default_picks_the_device_marked_as_default() {
    let devices = two_devices();
    let found = find_device(&AudioSettings::default(), &devices).unwrap();
    assert_eq!(found.name, "Speakers (Test)");
    let resolved = resolve_output(&AudioSettings::default(), &devices, None).unwrap();
    assert_eq!(resolved.device, "Speakers (Test)");
    assert_eq!(resolved.rate, 48000);
}

#[test]
fn a_named_device_that_exists_is_picked() {
    let devices = two_devices();
    let settings = AudioSettings {
        device: DeviceChoice::Named("Speakers B".to_string()),
        ..AudioSettings::default()
    };
    assert_eq!(find_device(&settings, &devices).unwrap().name, "Speakers B");
    assert_eq!(missing_device_name(&settings, &devices), None);
    let resolved = resolve_output(&settings, &devices, None).unwrap();
    assert_eq!(resolved.device, "Speakers B");
    assert_eq!(resolved.rate, 44100);
}

#[test]
fn a_named_device_that_is_gone_falls_back_to_the_system_default() {
    let devices = two_devices();
    let settings = AudioSettings {
        device: DeviceChoice::Named("USB".to_string()),
        ..AudioSettings::default()
    };
    assert_eq!(
        find_device(&settings, &devices).unwrap().name,
        "Speakers (Test)"
    );
    assert_eq!(
        missing_device_name(&settings, &devices),
        Some("USB".to_string())
    );
    let resolved = resolve_output(&settings, &devices, None).unwrap();
    assert_eq!(resolved.device, "Speakers (Test)");
}

#[test]
fn system_default_never_reports_a_missing_device() {
    assert_eq!(
        missing_device_name(&AudioSettings::default(), &two_devices()),
        None
    );
}

#[test]
fn without_a_default_marker_the_first_device_is_the_system_default() {
    let devices = vec![
        device("First", false, &[48000], None, 48000),
        device("Second", false, &[48000], None, 48000),
    ];
    assert_eq!(
        find_device(&AudioSettings::default(), &devices)
            .unwrap()
            .name,
        "First"
    );
}

#[test]
fn no_devices_means_no_device_error() {
    assert_eq!(find_device(&AudioSettings::default(), &[]), None);
    assert_eq!(
        resolve_output(&AudioSettings::default(), &[], Some(44100)),
        Err(OpenError::NoDevice)
    );
}

// ---- 選択肢 (D6、D7、U4、U8、U9 の元になる) ----

fn rate(choice: RateChoice, supported: bool) -> RateOption {
    RateOption { choice, supported }
}

fn buffer(choice: BufferChoice, supported: bool) -> BufferOption {
    BufferOption { choice, supported }
}

#[test]
fn d6_rate_options_are_match_cover_vocal_and_the_supported_fixed_rates() {
    let devices = speakers(&[44100, 48000, 96000]);
    let options = rate_options(&AudioSettings::default(), devices.first());
    assert_eq!(
        options,
        vec![
            rate(RateChoice::MatchCoverVocal, true),
            rate(RateChoice::Fixed(44100), true),
            rate(RateChoice::Fixed(48000), true),
            rate(RateChoice::Fixed(96000), true),
        ]
    );
}

#[test]
fn rate_options_leave_out_device_rates_that_are_not_choices_and_keep_ascending_order() {
    let devices = speakers(&[8000, 22050, 44100, 192000, 384000]);
    let options = rate_options(&AudioSettings::default(), devices.first());
    assert_eq!(
        options,
        vec![
            rate(RateChoice::MatchCoverVocal, true),
            rate(RateChoice::Fixed(44100), true),
            rate(RateChoice::Fixed(192000), true),
        ]
    );
}

#[test]
fn rate_options_put_an_unsupported_selection_first() {
    let devices = speakers(&[48000]);
    let options = rate_options(&rate_settings(RateChoice::Fixed(96000)), devices.first());
    assert_eq!(
        options,
        vec![
            rate(RateChoice::Fixed(96000), false),
            rate(RateChoice::MatchCoverVocal, true),
            rate(RateChoice::Fixed(48000), true),
        ]
    );
}

#[test]
fn rate_options_have_no_unsupported_item_when_the_selection_is_supported() {
    let devices = speakers(&[48000, 96000]);
    let options = rate_options(&rate_settings(RateChoice::Fixed(96000)), devices.first());
    assert_eq!(
        options,
        vec![
            rate(RateChoice::MatchCoverVocal, true),
            rate(RateChoice::Fixed(48000), true),
            rate(RateChoice::Fixed(96000), true),
        ]
    );
}

#[test]
fn rate_options_without_a_device_have_only_match_cover_vocal() {
    assert_eq!(
        rate_options(&AudioSettings::default(), None),
        vec![rate(RateChoice::MatchCoverVocal, true)]
    );
    assert_eq!(
        rate_options(&rate_settings(RateChoice::Fixed(48000)), None),
        vec![
            rate(RateChoice::Fixed(48000), false),
            rate(RateChoice::MatchCoverVocal, true),
        ]
    );
}

#[test]
fn d7_buffer_options_are_the_choices_inside_the_device_range() {
    let devices = speakers(&[48000]);
    let options = buffer_options(&AudioSettings::default(), devices.first());
    assert_eq!(
        options,
        vec![
            buffer(BufferChoice::DeviceDefault, true),
            buffer(BufferChoice::Fixed(64), true),
            buffer(BufferChoice::Fixed(128), true),
            buffer(BufferChoice::Fixed(256), true),
            buffer(BufferChoice::Fixed(512), true),
            buffer(BufferChoice::Fixed(1024), true),
            buffer(BufferChoice::Fixed(2048), true),
        ]
    );
}

#[test]
fn buffer_options_range_edges_are_inclusive() {
    let devices = [device("Edge", true, &[48000], Some((128, 1024)), 48000)];
    let options = buffer_options(&AudioSettings::default(), devices.first());
    assert_eq!(
        options,
        vec![
            buffer(BufferChoice::DeviceDefault, true),
            buffer(BufferChoice::Fixed(128), true),
            buffer(BufferChoice::Fixed(256), true),
            buffer(BufferChoice::Fixed(512), true),
            buffer(BufferChoice::Fixed(1024), true),
        ]
    );
}

#[test]
fn d17_buffer_options_of_a_device_without_a_range_are_device_default_only() {
    let devices = range_device(None);
    assert_eq!(
        buffer_options(&AudioSettings::default(), devices.first()),
        vec![buffer(BufferChoice::DeviceDefault, true)]
    );
}

#[test]
fn buffer_options_put_an_unsupported_selection_first() {
    let devices = speakers(&[48000]);
    let options = buffer_options(&buffer_settings(BufferChoice::Fixed(4096)), devices.first());
    assert_eq!(
        options,
        vec![
            buffer(BufferChoice::Fixed(4096), false),
            buffer(BufferChoice::DeviceDefault, true),
            buffer(BufferChoice::Fixed(64), true),
            buffer(BufferChoice::Fixed(128), true),
            buffer(BufferChoice::Fixed(256), true),
            buffer(BufferChoice::Fixed(512), true),
            buffer(BufferChoice::Fixed(1024), true),
            buffer(BufferChoice::Fixed(2048), true),
        ]
    );
}

#[test]
fn buffer_options_with_an_integer_on_a_device_without_a_range_put_it_first() {
    let devices = range_device(None);
    let options = buffer_options(&buffer_settings(BufferChoice::Fixed(512)), devices.first());
    assert_eq!(
        options,
        vec![
            buffer(BufferChoice::Fixed(512), false),
            buffer(BufferChoice::DeviceDefault, true),
        ]
    );
}

fn device_option(choice: DeviceChoice, available: bool) -> DeviceOption {
    DeviceOption { choice, available }
}

#[test]
fn device_options_list_the_system_default_then_each_device_in_order() {
    let options = device_options(&AudioSettings::default(), &two_devices());
    assert_eq!(
        options,
        vec![
            device_option(DeviceChoice::SystemDefault, true),
            device_option(DeviceChoice::Named("Speakers B".to_string()), true),
            device_option(DeviceChoice::Named("Speakers (Test)".to_string()), true),
        ]
    );
}

#[test]
fn device_options_put_a_missing_saved_device_first() {
    let settings = AudioSettings {
        device: DeviceChoice::Named("USB".to_string()),
        ..AudioSettings::default()
    };
    let options = device_options(&settings, &two_devices());
    assert_eq!(
        options,
        vec![
            device_option(DeviceChoice::Named("USB".to_string()), false),
            device_option(DeviceChoice::SystemDefault, true),
            device_option(DeviceChoice::Named("Speakers B".to_string()), true),
            device_option(DeviceChoice::Named("Speakers (Test)".to_string()), true),
        ]
    );
}

#[test]
fn device_options_have_no_missing_item_once_the_saved_device_is_listed() {
    let settings = AudioSettings {
        device: DeviceChoice::Named("Speakers B".to_string()),
        ..AudioSettings::default()
    };
    let options = device_options(&settings, &two_devices());
    assert_eq!(options.len(), 3);
    assert!(options.iter().all(|option| option.available));
    assert_eq!(options[0].choice, DeviceChoice::SystemDefault);
}

#[test]
fn device_options_of_an_empty_list_are_the_system_default_only() {
    assert_eq!(
        device_options(&AudioSettings::default(), &[]),
        vec![device_option(DeviceChoice::SystemDefault, true)]
    );
}
