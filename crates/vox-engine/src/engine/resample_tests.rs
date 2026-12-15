//! リサンプルのテスト (feature doc の RS1〜RS6、RT9、T17 と、リサンプラーの受け渡しの不変条件)。

use vox_model::TrackId;
use vox_testkit::sine;

use crate::resample::{Resampler, ResamplerDelivery};
use crate::snapshot::{StreamLayer, TrackPlayback};
use crate::test_support::{
    Rig, argmax_abs, impulses, left, mono_track, numbered_samples, numbered_track, right, track,
    track_v,
};
use crate::transport::TransportCommand;

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

fn all_zero(values: &[f32]) -> bool {
    values.iter().all(|v| *v == 0.0)
}

/// 上向きのゼロ交差 (前のサンプルが負で、このサンプルが 0 以上) の数。
fn upward_zero_crossings(values: &[f32]) -> usize {
    values
        .windows(2)
        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .count()
}

fn peak(values: &[f32]) -> f32 {
    values.iter().fold(0.0_f32, |max, v| max.max(v.abs()))
}

/// 1 回に読むフレーム数を `sizes` の順にくり返して、合計 `total` フレームを読む。
fn chunked_read(rig: &mut Rig, total: usize, sizes: &[usize]) -> Vec<f32> {
    let mut out = Vec::new();
    let mut index = 0;
    while out.len() / 2 < total {
        let n = sizes[index % sizes.len()].min(total - out.len() / 2);
        out.extend(rig.read_one_callback(n));
        index += 1;
    }
    out
}

fn another_numbered_track(id: u64) -> TrackPlayback {
    mono_track(id, numbered_samples())
}

#[test]
fn rs1_no_resampler_when_every_track_has_the_output_rate() {
    let rig = Rig::new(48000, vec![numbered_track()]);
    assert_eq!(rig.handle.resampler_count(), 0);
}

#[test]
fn rs2_one_resampler_for_the_track_with_another_rate() {
    let rig = Rig::new(
        48000,
        vec![
            track(1, vec![0.5; 44100], 1, 44100),
            another_numbered_track(2),
        ],
    );
    assert_eq!(rig.handle.resampler_count(), 1);
    assert_eq!(rig.handle.spare_count(), 1);
}

#[test]
fn rs3_one_resampler_when_the_output_rate_is_44100() {
    let rig = Rig::new(44100, vec![track(1, vec![0.5; 48000], 1, 48000)]);
    assert_eq!(rig.handle.resampler_count(), 1);
}

#[test]
fn rs4_sine_keeps_its_pitch_and_amplitude_and_stops_at_the_track_end() {
    let mut rig = Rig::new(
        48000,
        vec![track(1, sine(44100, 1000.0, 0.5, 44100), 1, 44100)],
    );
    rig.play(0);
    let out = left(&rig.read(48256));
    let window = &out[1000..47000];
    let frequency = upward_zero_crossings(window) as f64 * 48000.0 / 46000.0;
    assert!(
        (990.0..=1010.0).contains(&frequency),
        "frequency {frequency}"
    );
    let amplitude = peak(window);
    assert!((0.45..=0.55).contains(&amplitude), "amplitude {amplitude}");
    assert!(all_zero(&out[48000..]));
    assert!(!rig.is_playing());
    assert_eq!(rig.position(), 48000);
}

#[test]
fn rs5_resampler_is_replaced_only_by_seek_loop_and_input_changes() {
    let a = track(1, vec![0.5; 44100], 1, 44100);
    let mut rig = Rig::new(48000, vec![a.clone()]);
    rig.play(0);
    rig.read(1024);
    let first = rig.active_serial(1).unwrap();
    assert_eq!(rig.handle.spare_count(), 1);

    // (a) 48000 Hz のトラック B の追加と削除では作り直さない。
    for index in 0..10 {
        let b = track_v(2, vec![0.25; 48000], 1, 48000, 1 + index);
        rig.swap(vec![a.clone(), b]);
        rig.read(256);
        assert_eq!(rig.active_serial(1), Some(first), "added {index}");
        rig.swap(vec![a.clone()]);
        rig.read(256);
        assert_eq!(rig.active_serial(1), Some(first), "removed {index}");
    }

    // (b) シークで予備に入れ替える。
    rig.send(TransportCommand::Seek(24000));
    rig.read(256);
    let second = rig.active_serial(1).unwrap();
    assert_ne!(second, first);
    assert_eq!(rig.handle.spare_count(), 0);

    // (c) 補充を待たない 2 回目のシークは、それまでのリサンプラーを使い続ける。
    rig.send(TransportCommand::Seek(12000));
    rig.read(256);
    assert_eq!(rig.active_serial(1), Some(second));

    // (c2) 補充が届いた後のシークは、補充した予備に入れ替える。
    rig.refill_spare(&a);
    assert_eq!(rig.handle.spare_count(), 1);
    rig.send(TransportCommand::Seek(30000));
    rig.read(256);
    let third = rig.active_serial(1).unwrap();
    assert_ne!(third, second);
    assert_ne!(third, first);

    // (d) 出力のレートが変わって 44100 Hz のトラックと同じになったら、リサンプラーは要らない。
    rig.refill_spare(&a);
    assert_eq!(rig.handle.spare_count(), 1);
    rig.engine.set_output_rate(44100);
    rig.swap(vec![a.clone()]);
    assert_eq!(rig.handle.resampler_count(), 0);
    assert_eq!(rig.handle.spare_count(), 0);
}

/// RS6 の 2 つのトラック (A は 48000 Hz の無音、B は 44100 Hz でフレーム 22050 と 44099 だけが 1.0)。
fn rs6_rig() -> Rig {
    Rig::new(
        48000,
        vec![
            mono_track(1, vec![0.0; 48000]),
            track(2, impulses(44100, &[22050, 44099]), 1, 44100),
        ],
    )
}

/// 出力の時刻 `start` から始まる `out` のうち、出力の時刻 [20000, 28000) で絶対値が最大のフレームの出力の時刻。
fn peak_time_in_the_middle(out: &[f32], start: usize) -> usize {
    20000 + argmax_abs(&out[20000 - start..28000 - start])
}

#[test]
fn rs6_delay_is_compensated_and_the_tail_is_flushed() {
    let mut rig = rs6_rig();
    rig.play(0);
    let out = left(&rig.read(48000));
    let time = peak_time_in_the_middle(&out, 0);
    assert!((23999..=24001).contains(&time), "peak at {time}");
    let tail = &out[47900..48000];
    let tail_time = 47900 + argmax_abs(tail);
    assert!(peak(tail) >= 0.5, "tail peak {}", peak(tail));
    assert!(
        (47998..=47999).contains(&tail_time),
        "tail peak at {tail_time}"
    );
}

#[test]
fn rs6_delay_is_compensated_after_a_seek_to_the_spare() {
    let mut rig = rs6_rig();
    rig.play(0);
    rig.read(1024);
    let before = rig.active_serial(2).unwrap();
    rig.send(TransportCommand::Seek(12000));
    let out = left(&rig.read(36000));
    assert_ne!(rig.active_serial(2), Some(before));
    let time = peak_time_in_the_middle(&out, 12000);
    assert!((23999..=24001).contains(&time), "peak at {time}");
}

#[test]
fn rs6_delay_is_compensated_when_the_old_resampler_is_kept_after_a_seek() {
    let mut rig = rs6_rig();
    rig.play(0);
    rig.read(1024);
    let initial = rig.active_serial(2).unwrap();
    rig.send(TransportCommand::Seek(36000));
    rig.read(256);
    let swapped = rig.active_serial(2).unwrap();
    assert_ne!(swapped, initial);
    rig.send(TransportCommand::Seek(12000));
    // 2 回目のシークの時点で予備はなく、今のリサンプラーを使い始め直す。
    assert_eq!(rig.handle.spare_count(), 0);
    let out = left(&rig.read(36000));
    assert_eq!(rig.active_serial(2), Some(swapped));
    let time = peak_time_in_the_middle(&out, 12000);
    assert!((23999..=24001).contains(&time), "peak at {time}");
}

#[test]
fn source_start_frame_is_rounded_half_away_from_zero() {
    // 再生位置 × 44100 ÷ 48000: 80 → 73.5 (74)、117 → 107.49375 (107)、43 → 39.50625 (40)、
    // 79 → 72.58125 (73)。 そのソースのフレームだけが 1.0 のトラックは、再生位置の最初のフレームが最大になる。
    for (position, impulse) in [(80, 74), (117, 107), (43, 40), (79, 73)] {
        let mut rig = Rig::new(48000, vec![track(1, impulses(200, &[impulse]), 1, 44100)]);
        rig.play(position);
        let out = left(&rig.read(8));
        assert_eq!(argmax_abs(&out), 0, "position {position}: {out:?}");
        assert!(out[0] >= 0.5, "position {position}: {out:?}");
    }
}

#[test]
fn rt9_input_buffer_is_reused_at_every_wrap_of_a_two_frame_loop() {
    let mut rig = Rig::new(48000, vec![track(1, vec![0.5; 44100], 1, 44100)]);
    rig.send(TransportCommand::SetLoop(true));
    rig.play_range(24000, 24002);
    let out = rig.read_one_callback(16384);
    assert_eq!(rig.handle.try_recv_error(), None);
    assert!(rig.is_playing());
    assert!(out.iter().any(|v| *v != 0.0));
}

#[test]
fn t17_track_end_is_rounded_at_a_fixed_44100_output() {
    for (frames, expected) in [(80, 74), (117, 107), (43, 40)] {
        let mut rig = Rig::new(44100, vec![track(1, vec![0.5; frames], 1, 48000)]);
        rig.play(0);
        rig.read(256);
        assert!(!rig.is_playing(), "frames {frames}");
        assert_eq!(rig.position(), expected, "frames {frames}");
    }
}

#[test]
fn resampled_track_adds_nothing_after_its_own_end() {
    // B (44100 Hz、22050 フレーム) の終端は 24000。 そこから後ろは A だけが鳴り、ビット単位で一致する。
    let mut rig = Rig::new(
        48000,
        vec![numbered_track(), track(2, vec![0.5; 22050], 1, 44100)],
    );
    rig.play(0);
    let out = left(&rig.read(48000));
    let numbered = numbered_samples();
    assert_eq!(bits(&out[24000..]), bits(&numbered[24000..]));
    assert!(out[12000] > numbered[12000] + 0.4);
}

#[test]
fn resampled_output_does_not_depend_on_the_callback_sizes() {
    let tracks = || vec![track(1, sine(44100, 440.0, 0.5, 20000), 1, 44100)];
    let mut reference = Rig::new(48000, tracks());
    reference.play(0);
    let expected = reference.read(21800);
    let mut rig = Rig::new(48000, tracks());
    rig.play(0);
    let actual = chunked_read(&mut rig, 21800, &[1, 255, 1000, 7, 4096]);
    assert_eq!(bits(&actual), bits(&expected));
}

#[test]
fn pause_and_resume_continue_the_same_resampler_without_a_gap() {
    let tracks = || vec![track(1, sine(44100, 440.0, 0.5, 20000), 1, 44100)];
    let mut reference = Rig::new(48000, tracks());
    reference.play(0);
    let expected = reference.read(3000);
    let mut rig = Rig::new(48000, tracks());
    rig.play(0);
    let mut actual = rig.read(1000);
    let serial = rig.active_serial(1).unwrap();
    rig.send(TransportCommand::Pause);
    rig.play(1000);
    actual.extend(rig.read(2000));
    assert_eq!(rig.active_serial(1), Some(serial));
    assert_eq!(bits(&actual), bits(&expected));
}

#[test]
fn stereo_track_keeps_its_sides_and_mono_track_goes_to_both() {
    let mut stereo = Vec::new();
    for _ in 0..20000 {
        stereo.extend([0.5, -0.25]);
    }
    let mut rig = Rig::new(48000, vec![track(1, stereo, 2, 44100)]);
    rig.play(0);
    let out = rig.read(10000);
    assert!((left(&out)[5000] - 0.5).abs() < 0.01);
    assert!((right(&out)[5000] + 0.25).abs() < 0.01);

    let mut rig = Rig::new(48000, vec![track(1, vec![0.5; 20000], 1, 44100)]);
    rig.play(0);
    let out = rig.read(10000);
    assert!((left(&out)[5000] - 0.5).abs() < 0.01);
    assert_eq!(bits(&left(&out)), bits(&right(&out)));
}

#[test]
fn rs6_delay_is_compensated_when_the_fft_blocks_do_not_fit_the_input_buffer() {
    // 383999 Hz → 8000 Hz は最大公約数が 1 で、`Fft` のブロックが 383999 フレームになり、16384 フレームの
    // 出力に要る入力が 790528 フレームを超える。 ソースのフレーム 192000 は出力の時刻 4000.0013。
    let mut rig = Rig::new(
        8000,
        vec![track(1, impulses(800_000, &[192_000]), 1, 383_999)],
    );
    rig.play(0);
    let out = left(&rig.read_one_callback(16384));
    assert_eq!(rig.handle.try_recv_error(), None);
    let time = argmax_abs(&out);
    assert!((3999..=4001).contains(&time), "peak at {time}");
    assert!(peak(&out) > 0.01, "peak {}", peak(&out));
}

#[test]
fn rs6_delay_is_compensated_at_a_prime_rate_pair_close_to_one() {
    // 44101 Hz → 48000 Hz。 ソースのフレーム 22050 は出力の時刻 23999.46。
    let mut rig = Rig::new(48000, vec![track(1, impulses(44101, &[22_050]), 1, 44_101)]);
    rig.play(0);
    let out = left(&rig.read(26000));
    assert_eq!(rig.handle.try_recv_error(), None);
    let time = argmax_abs(&out);
    assert!((23998..=24000).contains(&time), "peak at {time}");
}

#[test]
fn rs4_sine_keeps_its_pitch_and_amplitude_when_the_fft_blocks_do_not_fit_the_input_buffer() {
    let mut rig = Rig::new(
        8000,
        vec![track(1, sine(383_999, 1000.0, 0.5, 800_000), 1, 383_999)],
    );
    rig.play(0);
    let out = left(&rig.read_one_callback(16384));
    assert_eq!(rig.handle.try_recv_error(), None);
    let window = &out[1000..15000];
    let frequency = upward_zero_crossings(window) as f64 * 8000.0 / 14000.0;
    assert!(
        (990.0..=1010.0).contains(&frequency),
        "frequency {frequency}"
    );
    let amplitude = peak(window);
    assert!((0.45..=0.55).contains(&amplitude), "amplitude {amplitude}");
}

#[test]
fn a_loop_wrap_swaps_in_the_spare_resampler() {
    let mut rig = Rig::new(48000, vec![track(1, vec![0.5; 44100], 1, 44100)]);
    let first = rig.active_serial(1).unwrap();
    assert_eq!(rig.handle.spare_count(), 1);
    rig.send(TransportCommand::SetLoop(true));
    rig.play_range(24000, 24512);
    rig.read(256);
    assert_eq!(rig.active_serial(1), Some(first));
    // 512 フレームで折り返す。 折り返しは続きの位置ではないので、予備に入れ替わる。
    rig.read(512);
    assert_ne!(rig.active_serial(1), Some(first));
    assert_eq!(rig.handle.spare_count(), 0);
    assert_eq!(rig.handle.try_recv_error(), None);
    assert!(rig.is_playing());
}

#[test]
fn a_resampler_delivered_after_a_rate_change_is_used_without_a_new_snapshot() {
    let a = track(1, vec![0.5; 44100], 1, 44100);
    let mut rig = Rig::new(48000, vec![a.clone()]);
    rig.engine.set_output_rate(96000);
    rig.apply_pending();
    assert_eq!(rig.handle.resampler_count(), 0);
    rig.play(0);
    assert!(all_zero(&rig.read(256)));
    rig.send(TransportCommand::Seek(0));
    rig.send_delivery(delivery(&a, 96000, true, true));
    assert_eq!(rig.handle.resampler_count(), 1);
    assert_eq!(rig.handle.spare_count(), 1);
    let out = left(&rig.read(4096));
    assert!((out[3000] - 0.5).abs() < 0.01, "sample {}", out[3000]);
}

// ---- リサンプラーの受け渡し (feature doc `### キューが満杯のとき` の不変条件 1・4) ----

fn delivery(
    track: &TrackPlayback,
    output_rate: u32,
    active: bool,
    spare: bool,
) -> ResamplerDelivery {
    let rate = track.sample_rate();
    let make = || Box::new(Resampler::new(rate, output_rate, 1));
    ResamplerDelivery {
        track: track.track,
        input_version: track.input_version,
        track_rate: rate,
        output_rate,
        active: active.then(make),
        spare: spare.then(make),
        layer: StreamLayer::Corrected,
    }
}

#[test]
fn snapshot_is_not_adopted_until_every_needed_resampler_has_arrived() {
    let mut rig = Rig::numbered();
    let b = track_v(2, vec![0.5; 44100], 1, 44100, 7);
    rig.play(0);
    rig.read(256);
    rig.swap_without_resamplers(vec![numbered_track(), b.clone()]);
    // リサンプラーがそろうまでは、採用済みのスナップショットで鳴らし続ける。
    let during = left(&rig.read(256));
    assert_eq!(bits(&during), bits(&numbered_samples()[256..512]));
    assert_eq!(rig.handle.resampler_count(), 0);

    rig.send_delivery(delivery(&b, 48000, true, false));
    let after = left(&rig.read(4096));
    assert_eq!(rig.handle.resampler_count(), 1);
    assert!(after[4000] > numbered_samples()[512 + 4000] + 0.4);
}

#[test]
fn a_resampler_with_any_different_key_value_does_not_satisfy_the_snapshot() {
    let b = track_v(2, vec![0.5; 44100], 1, 44100, 7);
    let mut wrong_track = delivery(&b, 48000, true, false);
    wrong_track.track = TrackId(3);
    let mut wrong_version = delivery(&b, 48000, true, false);
    wrong_version.input_version = 8;
    let mut wrong_track_rate = delivery(&b, 48000, true, false);
    wrong_track_rate.track_rate = 44101;
    let wrong_output_rate = delivery(&b, 44100, true, false);
    let cases = [
        ("track", wrong_track),
        ("input version", wrong_version),
        ("track rate", wrong_track_rate),
        ("output rate", wrong_output_rate),
    ];
    for (name, wrong) in cases {
        let mut rig = Rig::numbered();
        rig.swap_without_resamplers(vec![numbered_track(), b.clone()]);
        rig.send_delivery(wrong);
        rig.apply_pending();
        assert_eq!(rig.handle.resampler_count(), 0, "{name}");
        rig.send_delivery(delivery(&b, 48000, true, false));
        rig.apply_pending();
        assert_eq!(rig.handle.resampler_count(), 1, "{name}");
    }
}

#[test]
fn a_spare_with_another_rate_is_not_used() {
    let a = track(1, vec![0.5; 44100], 1, 44100);
    let mut rig = Rig::new(48000, vec![a.clone()]);
    rig.play(0);
    rig.read(256);
    // 補充された予備を使い切る。
    rig.send(TransportCommand::Seek(24000));
    rig.read(256);
    assert_eq!(rig.handle.spare_count(), 0);
    let used = rig.active_serial(1).unwrap();
    // 出力のサンプルレートが合わない予備は、このトラックの予備にならない。
    rig.send_delivery(delivery(&a, 44100, false, true));
    assert_eq!(rig.handle.spare_count(), 0);
    rig.send(TransportCommand::Seek(12000));
    rig.read(256);
    assert_eq!(rig.active_serial(1), Some(used));
}

#[test]
fn a_new_input_version_replaces_the_resampler_and_a_removed_track_releases_it() {
    let a0 = track(1, vec![0.5; 44100], 1, 44100);
    let mut rig = Rig::new(48000, vec![a0]);
    rig.play(0);
    rig.read(256);
    let first = rig.active_serial(1).unwrap();
    let a1 = track_v(1, vec![0.5; 44100], 1, 44100, 1);
    rig.swap(vec![a1]);
    rig.read(256);
    assert_ne!(rig.active_serial(1), Some(first));
    assert_eq!(rig.handle.resampler_count(), 1);
    rig.swap(vec![numbered_track()]);
    assert_eq!(rig.handle.resampler_count(), 0);
    assert_eq!(rig.handle.spare_count(), 0);
}

#[test]
fn set_output_rate_drops_the_resamplers_of_the_old_rate() {
    let a = track(1, vec![0.5; 44100], 1, 44100);
    let mut rig = Rig::new(48000, vec![a.clone()]);
    assert_eq!(rig.handle.resampler_count(), 1);
    rig.engine.set_output_rate(96000);
    rig.apply_pending();
    assert_eq!(rig.handle.resampler_count(), 0);
    assert_eq!(rig.handle.spare_count(), 0);
}

// ---- 入力のバッファの上限の検査 ----

#[test]
fn needing_more_input_than_the_buffer_holds_is_a_callback_abnormality() {
    // 再生位置 0 から 256 フレームを出すには、遅延の 160 フレームと合わせて 2 ブロック (294 フレームずつ) の
    // 588 フレームの入力が要る。 587 は足りず、588 ならちょうど収まる。
    for (capacity, abnormal) in [(587, 1), (588, 0)] {
        let b = track(2, vec![0.5; 44100], 1, 44100);
        let mut rig = Rig::numbered();
        rig.send_delivery(ResamplerDelivery {
            track: b.track,
            input_version: 0,
            track_rate: 44100,
            output_rate: 48000,
            active: Some(Box::new(Resampler::with_input_capacity(
                44100, 48000, 1, capacity,
            ))),
            spare: None,
            layer: StreamLayer::Corrected,
        });
        rig.swap_without_resamplers(vec![numbered_track(), b]);
        rig.play(0);
        let out = rig.read_one_callback(256);
        let errors = std::iter::from_fn(|| rig.handle.try_recv_error()).count();
        assert_eq!(errors, abnormal, "capacity {capacity}");
        if abnormal == 1 {
            assert!(all_zero(&out), "capacity {capacity}");
            assert_eq!(rig.position(), 0, "capacity {capacity}");
            assert!(rig.is_playing(), "capacity {capacity}");
        } else {
            assert!(!all_zero(&out), "capacity {capacity}");
            assert_eq!(rig.position(), 256, "capacity {capacity}");
        }
    }
}
