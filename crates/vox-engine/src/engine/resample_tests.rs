//! リサンプルのテスト (feature doc の RS1〜RS6、RT9、T17 と、リサンプラーの受け渡しの不変条件)。

use vox_model::TrackId;
use vox_testkit::sine;

use crate::queues::EngineMessage;
use crate::resample::{Resampler, ResamplerDelivery, ResamplerReuse};
use crate::snapshot::{StreamLayer, TrackPlayback};
use crate::test_support::{
    Rig, argmax_abs, impulses, left, mono_track, numbered_samples, numbered_track, right,
    shifted_frames, shifted_track, track, track_v,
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
fn l11_a_loop_range_wrap_swaps_in_the_spare_resampler() {
    // ループ範囲の折り返しも、今のループの折り返しと同じ経路を通り、予備のリサンプラーに入れ替わる。
    let mut rig = Rig::new(48000, vec![track(1, vec![0.5; 44100], 1, 44100)]);
    let first = rig.active_serial(1).unwrap();
    assert_eq!(rig.handle.spare_count(), 1);
    rig.send(TransportCommand::SetLoop(true));
    rig.send(TransportCommand::SetLoopRange(Some((24000, 24512))));
    rig.play(24000);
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
fn l11_a_range_set_while_playing_plays_a_resampled_track_exactly_like_a_range_set_before() {
    let tracks = || vec![track(1, sine(44100, 440.0, 0.5, 44100), 1, 44100)];
    // 範囲を先に決めて再生する (再生中に決めた場合と、同じ音になることの基準)。
    let mut reference = Rig::new(48000, tracks());
    reference.send(TransportCommand::SetLoop(true));
    reference.send(TransportCommand::SetLoopRange(Some((24000, 24512))));
    reference.play(24000);
    let expected = reference.read(2048);
    // 再生を始めてから範囲を決める。 続きの位置なので、リサンプラーは入れ替わらない。
    let mut rig = Rig::new(48000, tracks());
    rig.send(TransportCommand::SetLoop(true));
    rig.play(24000);
    let mut actual = rig.read(256);
    let first = rig.active_serial(1).unwrap();
    rig.send(TransportCommand::SetLoopRange(Some((24000, 24512))));
    assert_eq!(rig.active_serial(1), Some(first));
    actual.extend(rig.read(2048 - 256));
    assert_eq!(rig.handle.try_recv_error(), None);
    assert!(rig.is_playing());
    assert_eq!(bits(&actual), bits(&expected));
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

// ---- UI の指示によるリサンプラーの使い回し (`EngineMessage::ReuseResamplers`) ----

/// `track` の流れ `layer` の入力の版番号への使い回しの指示。
fn reuse_for(track: &TrackPlayback, layer: StreamLayer, output_rate: u32) -> ResamplerReuse {
    ResamplerReuse {
        track: track.track,
        layer,
        input_version: track.input_version,
        track_rate: track.sample_rate(),
        output_rate,
    }
}

/// 使い回しの指示を UI→エンジンのキューで送り、エンジンに受け取らせる。
fn send_reuse(rig: &mut Rig, reuse: ResamplerReuse) {
    rig.handle
        .send_message(EngineMessage::ReuseResamplers(reuse))
        .expect("the queue is not full");
    rig.apply_pending();
}

/// エンジンが採用済みのスナップショットの、トラック `id` の入力の版番号。
fn adopted_version(rig: &Rig, id: u64) -> Option<u64> {
    rig.engine
        .current
        .tracks
        .iter()
        .find(|track| track.track == TrackId(id))
        .map(|track| track.input_version)
}

/// 44100 Hz のモノラルのトラック (識別子 1)。 周波数と入力の版番号だけが違う。
fn offset_track(frequency: f64, input_version: u64) -> TrackPlayback {
    track_v(
        1,
        sine(44100, frequency, 0.5, 44100),
        1,
        44100,
        input_version,
    )
}

#[test]
fn a_reuse_lets_a_new_input_version_adopt_without_a_new_resampler() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(523.0, 2);
    let mut rig = Rig::new(48000, vec![v1]);
    rig.play(0);
    rig.read(256);
    let serial = rig.active_serial(1).unwrap();
    assert_eq!(adopted_version(&rig, 1), Some(1));
    assert_eq!(rig.handle.spare_count(), 1);
    let retired_before = rig.engine.bank.retired_total();

    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 48000));
    rig.swap_without_resamplers(vec![v2]);

    assert_eq!(adopted_version(&rig, 1), Some(2));
    assert_eq!(rig.active_serial(1), Some(serial));
    assert_eq!(rig.handle.resampler_count(), 1);
    assert_eq!(rig.handle.spare_count(), 1);
    assert_eq!(rig.engine.bank.retired_total(), retired_before);
    assert_eq!(rig.engine.bank.reuse_count(), 0);
}

/// 使い回したリサンプラーで切り替えたエンジンと、新しいリサンプラーを渡して切り替えたエンジンが、
/// 切り替えの前後で同じ出力 (ビット単位) を出す。 切り替えの時点は、リサンプラーが出力のブロックを読みかけている
/// 位置 (`3 * callback_frames + 遅延` が `block_out` の倍数でない) にする。
fn assert_reuse_sounds_like_a_fresh_resampler(
    track_rate: u32,
    output_rate: u32,
    expect_fft: bool,
    block_out: usize,
    callback_frames: usize,
) {
    let probe = Resampler::new(track_rate, output_rate, 1);
    assert_eq!(probe.uses_fft(), expect_fft);
    assert_ne!(
        (3 * callback_frames + probe.latency_frames()) % block_out,
        0,
        "the switch must happen in the middle of an output block"
    );
    let frames = 800_000;
    let make = |frequency, version| {
        track_v(
            1,
            sine(track_rate, frequency, 0.5, frames),
            1,
            track_rate,
            version,
        )
    };
    let v1 = make(440.0, 1);
    let v2 = make(523.0, 2);
    let mut reused = Rig::new(output_rate, vec![v1.clone()]);
    let mut fresh = Rig::new(output_rate, vec![v1]);
    reused.play(0);
    fresh.play(0);
    for _ in 0..3 {
        let a = reused.read_one_callback(callback_frames);
        let b = fresh.read_one_callback(callback_frames);
        assert_eq!(bits(&a), bits(&b));
    }
    let serial = reused.active_serial(1).unwrap();
    let spare_before = reused.handle.spare_count();
    assert_eq!(spare_before, 1);

    send_reuse(
        &mut reused,
        reuse_for(&v2, StreamLayer::Corrected, output_rate),
    );
    reused.swap_without_resamplers(vec![v2.clone()]);
    fresh.swap(vec![v2]);
    assert_eq!(adopted_version(&reused, 1), Some(2));
    assert_eq!(adopted_version(&fresh, 1), Some(2));
    assert_eq!(reused.active_serial(1), Some(serial));

    let mut heard = false;
    for index in 0..4 {
        let a = reused.read_one_callback(callback_frames);
        let b = fresh.read_one_callback(callback_frames);
        assert_eq!(bits(&a), bits(&b), "callback {index} after the switch");
        heard |= !all_zero(&a);
    }
    assert!(heard);
    assert_eq!(reused.handle.spare_count(), spare_before);
    assert_eq!(reused.active_serial(1), Some(serial));
}

#[test]
fn a_reused_resampler_sounds_bit_identical_to_a_fresh_one_with_fft() {
    // 44100 → 48000: 出力のブロックは 320 フレーム、遅延は 160 フレーム。 1000 × 3 + 160 = 3160 = 9 × 320 + 280。
    assert_reuse_sounds_like_a_fresh_resampler(44100, 48000, true, 320, 1000);
}

#[test]
fn a_reused_resampler_sounds_bit_identical_to_a_fresh_one_with_async() {
    // 383999 → 8000 は `Async` (出力のブロックは 32 フレーム)。
    assert_reuse_sounds_like_a_fresh_resampler(383_999, 8000, false, 32, 101);
}

#[test]
fn a_reuse_rekeys_an_unadopted_delivery_in_the_inbox() {
    let mut rig = Rig::numbered();
    let b1 = track_v(2, vec![0.5; 44100], 1, 44100, 1);
    let b2 = track_v(2, vec![0.25; 44100], 1, 44100, 2);
    let resampler = Box::new(Resampler::new(44100, 48000, 1));
    let serial = resampler.serial();
    // v1 の本物の受け渡しが、まだ採用されていない (v1 のスナップショットを公開していない)。
    rig.send_delivery(ResamplerDelivery {
        track: b1.track,
        layer: StreamLayer::Corrected,
        input_version: 1,
        track_rate: 44100,
        output_rate: 48000,
        active: Some(resampler),
        spare: None,
    });
    assert_eq!(rig.engine.bank.inbox_count(), 1);

    send_reuse(&mut rig, reuse_for(&b2, StreamLayer::Corrected, 48000));
    assert_eq!(rig.engine.bank.inbox_count(), 1);
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    assert!(rig.handle.take_reuse_failures().is_empty());

    rig.swap_without_resamplers(vec![numbered_track(), b2]);
    assert_eq!(adopted_version(&rig, 2), Some(2));
    assert_eq!(rig.handle.resampler_count(), 1);
    assert_eq!(rig.active_serial(2), Some(serial));
    assert_eq!(rig.engine.bank.inbox_count(), 0);
}

#[test]
fn a_reuse_for_a_skipped_version_does_not_linger() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(500.0, 2);
    let v3 = offset_track(523.0, 3);
    let mut rig = Rig::new(48000, vec![v1]);
    rig.play(0);
    rig.read(256);
    let serial = rig.active_serial(1).unwrap();

    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 48000));
    send_reuse(&mut rig, reuse_for(&v3, StreamLayer::Corrected, 48000));
    assert_eq!(rig.engine.bank.reuse_count(), 1);
    rig.swap_without_resamplers(vec![v3]);
    assert_eq!(adopted_version(&rig, 1), Some(3));
    assert_eq!(rig.active_serial(1), Some(serial));
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    assert!(rig.handle.take_reuse_failures().is_empty());

    // その後の本物の受け渡しは、今と同じく採用される。
    let v4 = offset_track(600.0, 4);
    rig.swap(vec![v4]);
    assert_eq!(adopted_version(&rig, 1), Some(4));
    assert_ne!(rig.active_serial(1), Some(serial));
    assert_eq!(rig.engine.bank.reuse_count(), 0);
}

#[test]
fn a_reuse_is_removed_when_a_real_delivery_adopts_a_newer_version() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(500.0, 2);
    let v3 = offset_track(523.0, 3);
    let mut rig = Rig::new(48000, vec![v1]);
    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 48000));
    assert_eq!(rig.engine.bank.reuse_count(), 1);
    rig.swap(vec![v3]);
    assert_eq!(adopted_version(&rig, 1), Some(3));
    assert_eq!(rig.engine.bank.reuse_count(), 0);
}

#[test]
fn a_reuse_needs_the_same_rates_and_channels() {
    // (a) トラックのレートが違う: 元 (44100 Hz) がないので、使い回さず、失敗として知らせる。
    let v1 = offset_track(440.0, 1);
    let mut rig = Rig::new(48000, vec![v1]);
    let other_rate = track_v(1, vec![0.5; 22050], 1, 22050, 2);
    send_reuse(
        &mut rig,
        reuse_for(&other_rate, StreamLayer::Corrected, 48000),
    );
    assert_eq!(
        rig.handle.take_reuse_failures(),
        vec![(TrackId(1), StreamLayer::Corrected)]
    );
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    rig.swap(vec![other_rate]);
    assert_eq!(adopted_version(&rig, 1), Some(2));
    assert_eq!(rig.handle.resampler_count(), 1);

    // (b) チャンネル数が違う: 元はモノラル、スナップショットのトラックはステレオ。
    let v1 = offset_track(440.0, 1);
    let mut rig = Rig::new(48000, vec![v1]);
    let stereo = track_v(1, vec![0.5; 88200], 2, 44100, 2);
    send_reuse(&mut rig, reuse_for(&stereo, StreamLayer::Corrected, 48000));
    assert_eq!(rig.engine.bank.reuse_count(), 1);
    rig.swap_without_resamplers(vec![stereo.clone()]);
    assert_eq!(adopted_version(&rig, 1), Some(1));
    assert_eq!(
        rig.handle.take_reuse_failures(),
        vec![(TrackId(1), StreamLayer::Corrected)]
    );
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    rig.deliver(&stereo, true, true);
    rig.apply_pending();
    assert_eq!(adopted_version(&rig, 1), Some(2));
    assert_eq!(rig.handle.resampler_count(), 1);
}

#[test]
fn a_reuse_without_a_source_is_reported() {
    let mut rig = Rig::numbered();
    let b = track_v(2, vec![0.5; 44100], 1, 44100, 7);
    send_reuse(&mut rig, reuse_for(&b, StreamLayer::Corrected, 48000));
    assert_eq!(
        rig.handle.take_reuse_failures(),
        vec![(TrackId(2), StreamLayer::Corrected)]
    );
    // 取り出すと消える。 指示は置かれず、受け渡しの置き場にも何も作らない。
    assert!(rig.handle.take_reuse_failures().is_empty());
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    assert_eq!(rig.engine.bank.inbox_count(), 0);

    // 補正前の流れも、流れごとに知らせる。 2 件が重なっても両方残る。
    let c = track_v(3, vec![0.5; 44100], 1, 44100, 8);
    send_reuse(&mut rig, reuse_for(&c, StreamLayer::Uncorrected, 48000));
    send_reuse(&mut rig, reuse_for(&c, StreamLayer::Corrected, 48000));
    let mut failures = rig.handle.take_reuse_failures();
    failures.sort_by_key(|(track, layer)| (track.0, *layer == StreamLayer::Uncorrected));
    assert_eq!(
        failures,
        vec![
            (TrackId(3), StreamLayer::Corrected),
            (TrackId(3), StreamLayer::Uncorrected)
        ]
    );

    // 元がないので、そのスナップショットは採用されない。 同じ鍵の本物の受け渡しが届けば採用される。
    rig.swap_without_resamplers(vec![numbered_track(), b.clone()]);
    assert_eq!(adopted_version(&rig, 2), None);
    rig.deliver(&b, true, false);
    rig.apply_pending();
    assert_eq!(adopted_version(&rig, 2), Some(7));
    assert_eq!(rig.handle.resampler_count(), 1);
}

#[test]
fn a_reuse_whose_source_is_retired_by_another_adoption_is_reported() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(523.0, 2);
    let mut rig = Rig::new(48000, vec![v1]);
    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 48000));
    assert_eq!(rig.engine.bank.reuse_count(), 1);
    // 元のリサンプラーを使うトラックがなくなるスナップショットが採用され、元が手放される。
    rig.swap(vec![numbered_track()]);
    assert_eq!(rig.handle.resampler_count(), 0);
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    assert_eq!(
        rig.handle.take_reuse_failures(),
        vec![(TrackId(1), StreamLayer::Corrected)]
    );
}

#[test]
fn a_reuse_for_another_output_rate_is_ignored() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(523.0, 2);
    let mut rig = Rig::new(48000, vec![v1]);
    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 96000));
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    assert!(rig.handle.take_reuse_failures().is_empty());
}

#[test]
fn a_reuse_adoption_merges_a_spare_only_delivery() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(523.0, 2);
    let mut rig = Rig::new(48000, vec![v1]);
    let serial = rig.active_serial(1).unwrap();
    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 48000));
    // 新しい鍵の予備だけの受け渡し (置き場の鍵は v1 なので、まだ採用されていない受け渡しの置き場に入る)。
    rig.send_delivery(ResamplerDelivery {
        track: v2.track,
        layer: StreamLayer::Corrected,
        input_version: 2,
        track_rate: 44100,
        output_rate: 48000,
        active: None,
        spare: Some(Box::new(Resampler::new(44100, 48000, 1))),
    });
    assert_eq!(rig.engine.bank.inbox_count(), 1);
    let retired_before = rig.engine.bank.retired_total();

    rig.swap_without_resamplers(vec![v2]);
    assert_eq!(adopted_version(&rig, 1), Some(2));
    assert_eq!(rig.active_serial(1), Some(serial));
    assert_eq!(rig.engine.bank.inbox_count(), 0);
    // 元の予備がすでにあるので、重なった予備 1 個が手放される。
    assert_eq!(rig.handle.spare_count(), 1);
    assert_eq!(rig.engine.bank.retired_total(), retired_before + 1);
}

#[test]
fn receiving_and_adopting_a_reuse_does_not_allocate() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(523.0, 2);
    let mut rig = Rig::new(48000, vec![v1]);
    rig.play(0);
    rig.read(256);
    #[cfg(debug_assertions)]
    let before = assert_no_alloc::violation_count();
    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 48000));
    rig.swap_without_resamplers(vec![v2]);
    rig.read(256);
    #[cfg(debug_assertions)]
    assert_eq!(assert_no_alloc::violation_count(), before);
    // 受け取りと採用が実際に起きている。
    assert_eq!(adopted_version(&rig, 1), Some(2));

    // 失敗の経路 (元がない指示の受け取りと、失敗の知らせの公開) でも確保しない。
    let missing = track_v(9, vec![0.5; 44100], 1, 44100, 3);
    #[cfg(debug_assertions)]
    let before = assert_no_alloc::violation_count();
    send_reuse(&mut rig, reuse_for(&missing, StreamLayer::Corrected, 48000));
    rig.read(256);
    #[cfg(debug_assertions)]
    assert_eq!(assert_no_alloc::violation_count(), before);
    // 失敗の知らせが実際に出ている。
    assert_eq!(
        rig.handle.take_reuse_failures(),
        vec![(TrackId(9), StreamLayer::Corrected)]
    );
}

#[test]
fn a_pending_reuse_survives_the_adoption_of_a_snapshot_that_keeps_the_old_version() {
    let v1 = offset_track(440.0, 1);
    let v3 = offset_track(523.0, 3);
    let other = mono_track(2, numbered_samples());
    let mut rig = Rig::new(48000, vec![v1.clone()]);
    rig.play(0);
    rig.read(256);
    let serial = rig.active_serial(1).unwrap();
    send_reuse(&mut rig, reuse_for(&v3, StreamLayer::Corrected, 48000));
    // トラック 1 は v1 のまま、ほかのトラックだけが増えるスナップショットを採用する。
    rig.swap(vec![v1, other.clone()]);
    assert_eq!(adopted_version(&rig, 1), Some(1));
    assert_eq!(adopted_version(&rig, 2), Some(0));
    assert_eq!(rig.engine.bank.reuse_count(), 1);
    assert!(rig.handle.take_reuse_failures().is_empty());

    rig.swap_without_resamplers(vec![v3, other]);
    assert_eq!(adopted_version(&rig, 1), Some(3));
    assert_eq!(rig.active_serial(1), Some(serial));
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    assert!(rig.handle.take_reuse_failures().is_empty());
}

#[test]
fn a_stale_reuse_of_a_removed_track_is_dropped_without_a_failure() {
    let v1 = offset_track(440.0, 1);
    let v2 = offset_track(523.0, 2);
    // 公開済みの最大の入力の版番号 (5) が、指示の版番号 (2) より大きい。
    let newer = track_v(2, numbered_samples(), 1, 48000, 5);
    let mut rig = Rig::new(48000, vec![v1, newer.clone()]);
    send_reuse(&mut rig, reuse_for(&v2, StreamLayer::Corrected, 48000));
    assert_eq!(rig.engine.bank.reuse_count(), 1);
    // トラック 1 が消えるスナップショット。 元は手放されるが、指示はもう使われないので知らせない。
    rig.swap(vec![newer]);
    assert_eq!(rig.handle.resampler_count(), 0);
    assert_eq!(rig.engine.bank.reuse_count(), 0);
    assert!(rig.handle.take_reuse_failures().is_empty());
}

// ---- f115 P7: ずれのある音源の参照は、リサンプルとステレオでも 1 つの音源と同じ音になる ----

/// (出力の始まり, 長さ, 元音源の始まり) の列。
const SHIFTED_LISTS: [&[(u64, u64, u64)]; 4] = [
    &[(0, 300, 0), (300, 400, 200), (700, 300, 700)],
    &[(0, 300, 0), (300, 400, 400), (700, 300, 700)],
    &[(0, 500, 0), (500, 500, 600)],
    &[(0, 500, 0), (500, 500, 250)],
];

/// 48 kHz のステレオ 1000 フレーム (フレーム i の左は i ÷ 1000、右はその符号を変えた値) の、インターリーブのサンプル。
fn stereo_ramp() -> Vec<f32> {
    (0..1000)
        .flat_map(|i| [i as f32 / 1000.0, -(i as f32 / 1000.0)])
        .collect()
}

/// `samples` を `parts` の列にしたトラックと、そのずれを適用した 1 つの音源のトラックを、同じ出力 (`output_rate`) で
/// 鳴らし、出力 `frames` フレームがビット単位で同じことを確かめる。 コールバックの大きさを `sizes` の順に変える。
fn assert_shifted_list_sounds_like_one_source(
    samples: &[f32],
    channels: u16,
    track_rate: u32,
    output_rate: u32,
    parts: &[(u64, u64, u64)],
    frames: usize,
    sizes: &[usize],
) {
    let expected_samples = shifted_frames(samples, usize::from(channels), parts);
    let mut whole = Rig::new(
        output_rate,
        vec![track(1, expected_samples, channels, track_rate)],
    );
    whole.play(0);
    let expected = chunked_read(&mut whole, frames, sizes);
    let mut listed = Rig::new(
        output_rate,
        vec![shifted_track(
            1,
            samples.to_vec(),
            channels,
            track_rate,
            parts,
        )],
    );
    listed.play(0);
    let out = chunked_read(&mut listed, frames, sizes);
    assert_eq!(
        bits(&out),
        bits(&expected),
        "{parts:?} at {track_rate} Hz to {output_rate} Hz, callbacks {sizes:?}"
    );
    // 対照: 何も鳴っていない比較ではない。
    assert!(!all_zero(&out), "{parts:?}");
}

#[test]
fn shifted_segments_resample_like_one_source() {
    // 44.1 kHz のトラックを 48 kHz で鳴らす。 トラックの終端は 1000 × 48000 ÷ 44100 = 1088 で、その後ろの出力も同じ。
    let source: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
    for parts in SHIFTED_LISTS {
        for sizes in [&[256][..], &[1], &[7, 300, 64], &[1500]] {
            assert_shifted_list_sounds_like_one_source(
                &source, 1, 44100, 48000, parts, 1500, sizes,
            );
        }
    }
    // 出力のレートが下がる向き (48 kHz のトラックを 44.1 kHz で鳴らす)。
    for parts in SHIFTED_LISTS {
        assert_shifted_list_sounds_like_one_source(&source, 1, 48000, 44100, parts, 1500, &[256]);
    }
}

#[test]
fn shifted_stereo_segments_play_like_one_source() {
    let source = stereo_ramp();
    for parts in SHIFTED_LISTS {
        for sizes in [&[256][..], &[1], &[7, 300, 64]] {
            // 出力と同じレート (列の要素を 1 フレームずつ読む)。
            assert_shifted_list_sounds_like_one_source(
                &source, 2, 48000, 48000, parts, 1200, sizes,
            );
            // リサンプルするステレオのトラック (列の要素を区間ごとに読む)。
            assert_shifted_list_sounds_like_one_source(
                &source, 2, 44100, 48000, parts, 1500, sizes,
            );
        }
    }
    // 左右を取り違えない (出力時刻 300 は、前へのずれの列で元音源 200)。
    let mut rig = Rig::new(
        48000,
        vec![shifted_track(1, source, 2, 48000, SHIFTED_LISTS[0])],
    );
    rig.play(0);
    let out = rig.read(1000);
    assert_eq!(left(&out)[300], 0.2);
    assert_eq!(right(&out)[300], -0.2);
}

#[test]
fn extreme_samples_in_a_resampled_track_never_panic_the_callback() {
    // 50 サンプルごとに符号の変わる、振幅 1e38 の矩形波 (44100 Hz のモノラル)。
    let samples: Vec<f32> = (0..44100)
        .map(|n| if (n / 50) % 2 == 0 { 1e38 } else { -1e38 })
        .collect();
    let mut rig = Rig::new(48000, vec![track(1, samples, 1, 44100)]);
    rig.play(0);
    // 直す前は rubato が panic するので、panic もアサーションの失敗にする。 コールバックの中の確保と解放は
    // `Rig::callback` が数えて失敗させる。
    let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (0..8)
            .flat_map(|_| rig.read_one_callback(4096))
            .collect::<Vec<f32>>()
    }));
    assert!(output.is_ok(), "the callback panicked");
    let output = output.unwrap_or_default();
    assert_eq!(output.len(), 65_536);
    assert!(output.iter().all(|sample| sample.is_finite()));
    assert!(!all_zero(&output));
}
