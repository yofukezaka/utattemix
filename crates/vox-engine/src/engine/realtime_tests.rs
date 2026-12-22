//! リアルタイム処理のテスト (feature doc の RT1、RT2、RT4〜RT7、RT10 と、キューが満杯のときの受け渡し)。
//!
//! テストの `Rig` は、コールバックを呼ぶたびに、コールバックの中の確保・解放を検出する
//! (`assert_no_alloc`。 検出したらテストを失敗させる)。

// feature doc の表の値 (例: 0.0000152587890625) と、1 つだけの範囲の `vec![0..48000]` をそのまま書く
#![allow(clippy::excessive_precision, clippy::single_range_in_vec_init)]

use std::thread;

use vox_model::TrackId;

use crate::engine::{Engine, EngineConfig, MAX_CALLBACK_FRAMES};
use crate::queues::{EngineError, EngineMessage};
use crate::resample::{Resampler, ResamplerDelivery};
use crate::snapshot::{StreamLayer, TrackPlayback};
use crate::test_support::{
    Rig, left, mono_track, numbered_samples, numbered_track, probe_track, shifted_track, snapshot,
    track, track_v, wait_until,
};
use crate::transport::TransportCommand;

fn all_zero(values: &[f32]) -> bool {
    values.iter().all(|v| *v == 0.0)
}

/// RS2 のスナップショット: 44100 Hz のトラック 1 つ (識別子 1) と、番号付きの信号のトラック (識別子 2)。
fn rs2_tracks() -> Vec<TrackPlayback> {
    vec![
        track(1, vec![0.5; 44100], 1, 44100),
        mono_track(2, numbered_samples()),
    ]
}

/// 48000 Hz、モノラル、48000 フレームで、すべてのフレームが `value` のトラック (識別子 1)。
fn constant_track(value: f32) -> TrackPlayback {
    mono_track(1, vec![value; 48000])
}

fn resamplers(track: &TrackPlayback, output_rate: u32, active: bool, spare: bool) -> EngineMessage {
    let rate = track.sample_rate();
    let make = || Box::new(Resampler::new(rate, output_rate, 1));
    EngineMessage::Resamplers(ResamplerDelivery {
        track: track.track,
        input_version: track.input_version,
        track_rate: rate,
        output_rate,
        active: active.then(make),
        spare: spare.then(make),
        layer: StreamLayer::Corrected,
    })
}

/// 回収スレッドを止めた状態で、`constant_track` のスナップショットを 65 回差し替える。
/// 古いスナップショット (最初の空のものと 1〜64 番目) 65 件のうち、キュー (容量 1) に 1 件、
/// 保留の場所 (64 件分) に 64 件が入って満杯になる。 戻り値は 65 番目のスナップショットで再生中の `Rig`。
fn rig_with_a_full_pending_area() -> Rig {
    let config = EngineConfig {
        reclaim_capacity: 1,
        ..EngineConfig::default()
    };
    let mut rig = Rig::empty(48000, config);
    rig.handle.set_reclaim_paused(true);
    for index in 1..=65 {
        rig.swap(vec![constant_track(index as f32 / 128.0)]);
        if index == 1 {
            rig.play(0);
        }
    }
    assert_eq!(left(&rig.read_one_callback(1)), vec![65.0 / 128.0]);
    rig
}

// ---- 検出の仕組み ----

#[cfg(debug_assertions)]
#[test]
fn the_allocation_checker_is_installed_in_the_test_binary() {
    let before = assert_no_alloc::violation_count();
    assert_no_alloc::assert_no_alloc(|| {
        std::hint::black_box(Box::new(1_u8));
    });
    assert!(assert_no_alloc::violation_count() > before);
}

#[test]
fn default_capacities_are_256_256_and_16() {
    let config = EngineConfig::default();
    assert_eq!(config.command_capacity, 256);
    assert_eq!(config.reclaim_capacity, 256);
    assert_eq!(config.error_capacity, 16);
}

// ---- RT1: コールバックの中で確保・解放をしない ----

#[test]
fn rt1_the_callback_never_allocates_or_frees() {
    let mut rig = Rig::new(48000, rs2_tracks());
    let track_a = track(1, vec![0.5; 44100], 1, 44100);
    rig.play(0);
    rig.read(100 * 256);
    // シーク (予備のリサンプラーへの入れ替え)。
    rig.send(TransportCommand::Seek(24000));
    rig.read(10 * 256);
    // 予備の補充を渡さずにもう 1 回シーク (それまでのリサンプラーを使い続ける)。
    rig.send(TransportCommand::Seek(12000));
    rig.read(10 * 256);
    // 予備の補充を渡して、シーク (補充した予備に入れ替える)。
    rig.refill_spare(&track_a);
    rig.read(10 * 256);
    rig.send(TransportCommand::Seek(6000));
    rig.read(10 * 256);
    // ループの切替と、終端での折り返し。
    rig.send(TransportCommand::SetLoop(true));
    rig.read(41000);
    assert!(rig.is_playing());
    // 新しいスナップショットへの差し替え。
    rig.swap(rs2_tracks());
    rig.read(10 * 256);
    // 44100 Hz のトラックの新しいリサンプラーを添えた差し替え。
    let track_a1 = track_v(1, vec![0.5; 44100], 1, 44100, 1);
    rig.swap(vec![track_a1.clone(), mono_track(2, numbered_samples())]);
    rig.read(10 * 256);
    // 再生中に 44100 Hz のトラックをもう 1 つ加えたスナップショットへの差し替え。
    rig.swap(vec![
        track_a1,
        mono_track(2, numbered_samples()),
        track(3, vec![0.25; 44100], 1, 44100),
    ]);
    rig.read(10 * 256);
    // 一時停止と再生。
    rig.send(TransportCommand::Pause);
    let position = rig.position();
    rig.play(position);
    rig.read(256);
    // 異常のコールバック (1 チャンネルの出力のバッファと、16385 フレーム)。
    rig.callback(&mut [0.0; 512], 1);
    rig.read_one_callback(MAX_CALLBACK_FRAMES + 1);
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::WrongChannels)
    );
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::TooManyFrames)
    );
    assert_eq!(rig.handle.try_recv_error(), None);
}

// ---- 別のスレッドで動かす ----

#[test]
fn the_engine_runs_on_another_thread_and_takes_a_snapshot_without_allocating() {
    let (mut engine, handle) = Engine::new(48000, EngineConfig::default());
    handle.swap_snapshot(snapshot(vec![numbered_track()]));
    handle
        .send(TransportCommand::Play {
            range: None,
            start: 0,
        })
        .unwrap();
    // オーディオスレッドの最初のコールバックで、スナップショットを取り込む (arc-swap のスレッドごとの
    // 管理用の領域の確保は、一度きりのものとして許している)。 それ以外の確保・解放はない。
    let audio = thread::spawn(move || {
        let mut buffer = vec![0.0_f32; 512];
        #[cfg(debug_assertions)]
        let before = assert_no_alloc::violation_count();
        engine.process(&mut buffer, 2);
        engine.process(&mut buffer, 2);
        #[cfg(debug_assertions)]
        assert_eq!(assert_no_alloc::violation_count(), before);
        (engine, buffer)
    });
    let (_engine, buffer) = audio.join().unwrap();
    assert_eq!(
        left(&buffer)[255],
        numbered_samples()[511],
        "the second callback plays frames 256 to 511"
    );
    assert_eq!(handle.position(), 512);
}

// ---- RT2・RT7: 解放は回収スレッドで行う ----

#[test]
fn rt2_old_snapshots_are_freed_on_another_thread() {
    let (probe, dropped_on) = probe_track(1, vec![0.5; 480]);
    let mut rig = Rig::new(48000, vec![probe]);
    // まだ使っているスナップショットは解放されない。
    assert!(dropped_on.lock().unwrap().is_none());
    rig.swap(vec![numbered_track()]);
    assert!(wait_until(|| dropped_on.lock().unwrap().is_some()));
    let freed_on = dropped_on.lock().unwrap().unwrap();
    assert_ne!(freed_on, thread::current().id());
}

#[test]
fn rt7_snapshots_retired_while_the_reclaimer_is_stopped_are_freed_later_on_the_reclaimer() {
    let config = EngineConfig {
        reclaim_capacity: 1,
        ..EngineConfig::default()
    };
    let mut rig = Rig::empty(48000, config);
    rig.handle.set_reclaim_paused(true);
    let mut probes = Vec::new();
    for _ in 0..4 {
        let (probe, dropped_on) = probe_track(2, numbered_samples());
        probes.push(dropped_on);
        rig.swap(vec![track(1, vec![0.5; 44100], 1, 44100), probe]);
        if probes.len() == 1 {
            rig.play(0);
        }
        rig.read_one_callback(256);
    }
    // 回収スレッドが止まっている間は、解放されない (コールバックでも解放されない)。
    assert!(probes.iter().all(|p| p.lock().unwrap().is_none()));
    rig.handle.set_reclaim_paused(false);
    // 保留の場所の分を送り直させながら、回収が終わるのを待つ。
    assert!(wait_until(|| {
        rig.read_one_callback(1);
        probes[..3].iter().all(|p| p.lock().unwrap().is_some())
    }));
    for probe in &probes[..3] {
        assert_ne!(probe.lock().unwrap().unwrap(), thread::current().id());
    }
    // 使っているスナップショットは解放されない。
    assert!(probes[3].lock().unwrap().is_none());
}

#[test]
fn retired_resamplers_and_snapshots_are_all_reclaimed() {
    let mut rig = Rig::empty(48000, EngineConfig::default());
    rig.swap(vec![track(1, vec![0.5; 44100], 1, 44100)]);
    rig.swap(vec![numbered_track()]);
    // 最初の空のスナップショット、44100 Hz のトラックのスナップショット、使っていたリサンプラーと予備。
    assert!(wait_until(|| rig.handle.reclaimed_count() >= 4));
    assert_eq!(rig.handle.reclaimed_count(), 4);
}

// ---- 満杯のとき ----

#[test]
fn a_full_pending_area_stops_the_engine_from_adopting_new_snapshots() {
    let mut rig = rig_with_a_full_pending_area();
    // 古いスナップショットを手放す場所がないので、66 番目は採用しない。 今のもので鳴らし続ける。
    rig.swap(vec![constant_track(66.0 / 128.0)]);
    assert_eq!(left(&rig.read_one_callback(1)), vec![65.0 / 128.0]);
    assert_eq!(left(&rig.read_one_callback(1)), vec![65.0 / 128.0]);
    assert!(rig.is_playing());
    // 回収スレッドが追いつけば、保留の分が送られて、66 番目を採用する。
    rig.handle.set_reclaim_paused(false);
    assert!(wait_until(|| {
        left(&rig.read_one_callback(1)) == vec![66.0 / 128.0]
    }));
}

#[test]
fn a_full_pending_area_stops_the_engine_from_receiving_messages_behind_a_delivery() {
    let mut rig = rig_with_a_full_pending_area();
    let a = track(9, vec![0.5; 44100], 1, 44100);
    rig.handle
        .send_message(EngineMessage::Transport(TransportCommand::Seek(100)))
        .unwrap();
    rig.handle
        .send_message(resamplers(&a, 48000, true, true))
        .unwrap();
    rig.handle
        .send_message(EngineMessage::Transport(TransportCommand::Seek(200)))
        .unwrap();
    rig.apply_pending();
    // 先頭の操作は受け取る。 リサンプラーを受け取れないので、その後ろの操作も受け取らない。
    assert_eq!(rig.position(), 100);
    rig.apply_pending();
    assert_eq!(rig.position(), 100);
    rig.handle.set_reclaim_paused(false);
    assert!(wait_until(|| {
        rig.apply_pending();
        rig.position() == 200
    }));
}

/// 入力のバッファを小さくした (1024 フレーム) 44100 Hz → 48000 Hz のリサンプラーと予備の受け渡し
/// (多数を作るテストでメモリを使いすぎないため。 256 フレームの出力には足りる)。
fn small_delivery(track: &TrackPlayback) -> EngineMessage {
    let small = || {
        Some(Box::new(Resampler::with_input_capacity(
            44100, 48000, 1, 1024,
        )))
    };
    EngineMessage::Resamplers(ResamplerDelivery {
        track: track.track,
        input_version: track.input_version,
        track_rate: 44100,
        output_rate: 48000,
        active: small(),
        spare: small(),
        layer: StreamLayer::Corrected,
    })
}

#[test]
fn deliveries_for_skipped_snapshot_versions_do_not_stop_receiving_or_adopting() {
    let mut rig = Rig::new(
        48000,
        vec![
            track(1, vec![0.5; 4410], 1, 44100),
            numbered_track_with_id(2),
        ],
    );
    rig.play(0);
    let mut version = 0;
    // 1 回のコールバックの間に UI が 200 回差し替える (途中の版は読み飛ばされ、その受け渡しだけが届く)。
    // 合わせて 800 件 (リサンプラーを置いておく上限 512 件より多い)。
    for _ in 0..4 {
        for _ in 0..200 {
            version += 1;
            let a = track_v(1, vec![0.5; 4410], 1, 44100, version);
            rig.handle.send_message(small_delivery(&a)).unwrap();
            rig.handle
                .swap_snapshot(snapshot(vec![a, numbered_track_with_id(2)]));
        }
        let serial = rig.active_serial(1);
        // 最新の版を採用し、新しいリサンプラーを使い始める (使い終えた分を回収スレッドが受け取って
        // 手放す場所が空くまで待つことがある)。
        assert!(
            wait_until(|| {
                rig.apply_pending();
                rig.active_serial(1) != serial
            }),
            "version {version}"
        );
        assert_eq!(rig.handle.resampler_count(), 1);
        // その後ろのトランスポートの操作も受け取る。
        rig.send(TransportCommand::Seek(1000));
        assert_eq!(rig.position(), 1000, "version {version}");
    }
}

/// UI が、どのスナップショットにもないトラック (識別子 1000 + `version`) 宛てに、版番号 `version` の
/// 受け渡しを送る (使われないものの代表)。
fn send_unused_delivery(rig: &mut Rig, version: u64) {
    let unused = track_v(1000 + version, vec![0.0; 1], 1, 44100, version);
    let sent = rig.handle.send_message(small_delivery(&unused));
    assert!(sent.is_ok(), "the queue is full at version {version}");
}

#[test]
fn a_full_inbox_is_purged_while_a_candidate_that_cannot_be_adopted_is_kept() {
    let mut rig = Rig::new(48000, vec![numbered_track_with_id(2)]);
    rig.play(0);
    // 届かない受け渡しを待つ、採用できないスナップショット (版番号は、送る受け渡しのどれより新しい)。
    let waiting = track_v(1, vec![0.5; 4410], 1, 44100, 100_000);
    rig.swap_without_resamplers(vec![waiting, numbered_track_with_id(2)]);
    // 512 件 (リサンプラーを置いておく上限) を超える受け渡しを、200 件ずつ送る。
    let mut version = 0;
    for batch in 1..=4 {
        for _ in 0..200 {
            version += 1;
            send_unused_delivery(&mut rig, version);
        }
        // 後ろのトランスポートの操作まで受け取る (受け取りが止まらない)。
        rig.handle.send(TransportCommand::Seek(batch)).unwrap();
        assert!(
            wait_until(|| {
                rig.apply_pending();
                rig.position() == batch
            }),
            "batch {batch}"
        );
    }
    // 採用できないスナップショットは、そのまま待っている (現在のスナップショットのトラックが鳴る)。
    assert_eq!(rig.active_serial(1), None);
}

#[test]
fn a_new_track_delivered_before_its_snapshot_survives_a_full_inbox_purge() {
    let mut rig = Rig::new(48000, vec![track_v(2, vec![0.0; 48000], 1, 48000, 5000)]);
    rig.play(0);
    // 古い受け渡しで inbox を 511 件にする (どのスナップショットにもない、版番号が古いもの)。
    for version in 1..=511 {
        send_unused_delivery(&mut rig, version);
        if version % 100 == 0 {
            rig.apply_pending();
        }
    }
    rig.apply_pending();
    // UI は、新しいトラックの受け渡しを送り (inbox が 512 件で満杯になる)、続けて満杯の判定に当たる
    // 受け渡しを送ってから、そのトラックを含むスナップショットを差し替える。 エンジンは、
    // スナップショットを読み込む前に、これらを同じ受け取りのループで受け取る。
    let new_track = track_v(1, vec![0.5; 44100], 1, 44100, 10_000);
    rig.handle.send_message(small_delivery(&new_track)).unwrap();
    send_unused_delivery(&mut rig, 512);
    rig.handle.swap_snapshot(snapshot(vec![
        new_track,
        track_v(2, vec![0.0; 48000], 1, 48000, 5000),
    ]));
    assert!(
        wait_until(|| {
            rig.apply_pending();
            rig.active_serial(1).is_some()
        }),
        "the snapshot with the new track is adopted"
    );
    let sound = left(&rig.read(4800));
    assert!(
        sound.iter().any(|v| v.abs() > 0.1),
        "the new track is audible"
    );
}

#[test]
fn a_snapshot_with_200_resampled_tracks_is_adopted_and_replaced() {
    let tracks_of = |version: u64| -> Vec<TrackPlayback> {
        (1..=200)
            .map(|id| track_v(id, vec![0.5; 441], 1, 44100, version))
            .collect()
    };
    let mut rig = Rig::empty(48000, EngineConfig::default());
    for version in [0, 1] {
        let tracks = tracks_of(version);
        for chunk in tracks.chunks(100) {
            for track in chunk {
                rig.handle.send_message(small_delivery(track)).unwrap();
            }
            rig.apply_pending();
        }
        rig.handle.swap_snapshot(snapshot(tracks));
        rig.apply_pending();
        // すべてのトラックが新しいスナップショットのリサンプラーに入れ替わる (使い終えた分は 400 件)。
        assert_eq!(rig.handle.resampler_count(), 200, "version {version}");
    }
    // 回収スレッドへ送りきれない分は、コールバックのたびに送り直され、すべて解放される
    // (最初の空のスナップショット 1 + 版 0 のスナップショット 1 + 版 0 のリサンプラー 400)。
    assert!(wait_until(|| {
        rig.read_one_callback(1);
        rig.handle.reclaimed_count() == 402
    }));
}

#[test]
fn a_seek_keeps_the_resampler_when_there_is_no_room_to_hand_over_the_old_one() {
    let config = EngineConfig {
        reclaim_capacity: 1,
        ..EngineConfig::default()
    };
    let mut rig = Rig::empty(48000, config);
    rig.handle.set_reclaim_paused(true);
    let a = track(1, vec![0.5; 44100], 1, 44100);
    rig.swap(vec![a.clone()]);
    rig.play(0);
    rig.read(256);
    // 出力のレートが合わないリサンプラーと予備 (受け取るとすぐ手放す) を 32 件送って、キューと保留の場所
    // (2 件ずつ、合わせて 64 件) を満杯にする。
    for _ in 0..32 {
        let small = || {
            Some(Box::new(Resampler::with_input_capacity(
                44100, 96000, 1, 16,
            )))
        };
        rig.send_delivery(ResamplerDelivery {
            track: a.track,
            input_version: 0,
            track_rate: 44100,
            output_rate: 96000,
            active: small(),
            spare: small(),
            layer: StreamLayer::Corrected,
        });
    }
    let first = rig.active_serial(1).unwrap();
    rig.send(TransportCommand::Seek(24000));
    rig.read(256);
    // 古いリサンプラーを手放す場所がないので、予備に入れ替えず、今のものを使い続ける。
    assert_eq!(rig.active_serial(1), Some(first));
    assert_eq!(rig.handle.spare_count(), 1);
    // 回収スレッドが追いつけば、次のシークで予備に入れ替える。
    rig.handle.set_reclaim_paused(false);
    assert!(wait_until(|| {
        rig.send(TransportCommand::Seek(12000));
        rig.read(256);
        rig.active_serial(1) != Some(first)
    }));
    assert_eq!(rig.handle.spare_count(), 0);
}

#[test]
fn send_message_returns_the_message_when_the_queue_is_full() {
    let config = EngineConfig {
        command_capacity: 2,
        ..EngineConfig::default()
    };
    let mut rig = Rig::empty(48000, config);
    let handle = &rig.handle;
    assert!(
        handle
            .send_message(EngineMessage::Transport(TransportCommand::Pause))
            .is_ok()
    );
    assert!(
        handle
            .send_message(EngineMessage::Transport(TransportCommand::SetLoop(true)))
            .is_ok()
    );
    let rejected = handle
        .send_message(EngineMessage::Transport(TransportCommand::Stop))
        .unwrap_err();
    assert!(matches!(
        rejected,
        EngineMessage::Transport(TransportCommand::Stop)
    ));
    // エンジンが取り出せば、また送れる。
    rig.apply_pending();
    assert!(
        rig.handle
            .send_message(EngineMessage::Transport(TransportCommand::Stop))
            .is_ok()
    );
}

// ---- RT6・RT10: コールバックの異常とエラーのキュー ----

#[test]
fn rt6a_one_channel_callback_while_playing_is_silent_and_reports_an_error() {
    let mut rig = Rig::numbered();
    rig.play(0);
    let mut buffer = vec![1.0_f32; 256];
    rig.callback(&mut buffer, 1);
    assert!(all_zero(&buffer));
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::WrongChannels)
    );
    assert_eq!(rig.handle.try_recv_error(), None);
    assert_eq!(rig.position(), 0);
}

#[test]
fn rt6b_over_the_frame_limit_is_silent_and_reports_an_error() {
    let mut rig = Rig::numbered();
    rig.play(0);
    let out = rig.read_one_callback(16385);
    assert!(all_zero(&out));
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::TooManyFrames)
    );
    assert_eq!(rig.handle.try_recv_error(), None);
    assert_eq!(rig.position(), 0);
}

#[test]
fn rt6c_exactly_the_frame_limit_is_not_an_error() {
    let mut rig = Rig::numbered();
    rig.play(0);
    let out = left(&rig.read_one_callback(16384));
    assert_eq!(out[0], 0.0000152587890625);
    assert_eq!(out[16383], 0.25);
    assert_eq!(rig.handle.try_recv_error(), None);
    assert!(rig.is_playing());
}

#[test]
fn rt6d_one_channel_callback_while_stopped_reports_an_error() {
    let mut rig = Rig::numbered();
    let mut buffer = vec![1.0_f32; 256];
    rig.callback(&mut buffer, 1);
    assert!(all_zero(&buffer));
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::WrongChannels)
    );
    assert_eq!(rig.position(), 0);
}

#[test]
fn rt6e_the_largest_ratio_fits_the_input_buffer() {
    // 出力 8000 Hz で 384000 Hz のトラックから 16384 フレームを出すには 786432 フレームの入力が要り、
    // 入力のバッファ 790528 フレームに収まる (トラックは 800000 フレームで、16384 フレームの間は終端に届かない)。
    let mut rig = Rig::new(
        8000,
        vec![
            mono_track_at(1, 8000, 40000),
            mono_track_at(2, 384000, 800_000),
        ],
    );
    rig.play(0);
    let out = rig.read_one_callback(16384);
    assert_eq!(rig.handle.try_recv_error(), None);
    assert!(!all_zero(&out));
    assert!(rig.is_playing());
}

fn mono_track_at(id: u64, rate: u32, frames: usize) -> TrackPlayback {
    track(id, vec![0.25; frames], 1, rate)
}

#[test]
fn extra_input_beyond_the_buffer_reports_a_resampler_input_overflow() {
    let b = track(2, vec![0.5; 44100], 1, 44100);
    let mut rig = Rig::numbered();
    rig.handle
        .send_message(EngineMessage::Resamplers(ResamplerDelivery {
            track: b.track,
            input_version: 0,
            track_rate: 44100,
            output_rate: 48000,
            active: Some(Box::new(Resampler::with_input_capacity(
                44100, 48000, 1, 587,
            ))),
            spare: None,
            layer: StreamLayer::Corrected,
        }))
        .unwrap();
    rig.swap_without_resamplers(vec![numbered_track(), b]);
    rig.play(0);
    let out = rig.read_one_callback(256);
    assert!(all_zero(&out));
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::ResamplerInputOverflow)
    );
    assert_eq!(rig.handle.try_recv_error(), None);
    assert_eq!(rig.position(), 0);
}

#[test]
fn rt10_a_pending_error_is_sent_later_and_a_third_one_is_dropped() {
    let config = EngineConfig {
        error_capacity: 1,
        ..EngineConfig::default()
    };
    let mut rig = Rig::with_config(48000, vec![numbered_track()], config);
    rig.play(0);
    // 1 回目: 1 チャンネル。 2 回目: 16385 フレーム。 3 回目: 1 チャンネル。 UI は取り出さない。
    rig.callback(&mut [0.0; 256], 1);
    rig.read_one_callback(16385);
    rig.callback(&mut [0.0; 256], 1);
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::WrongChannels)
    );
    rig.read_one_callback(256);
    assert_eq!(
        rig.handle.try_recv_error(),
        Some(EngineError::TooManyFrames)
    );
    rig.read_one_callback(256);
    assert_eq!(rig.handle.try_recv_error(), None);
}

// ---- 予備の補充 ----

#[test]
fn a_used_spare_is_reported_until_it_is_refilled() {
    let a = track(1, vec![0.5; 44100], 1, 44100);
    let mut rig = Rig::new(48000, vec![a.clone(), numbered_track_with_id(2)]);
    assert!(rig.handle.tracks_wanting_spare().is_empty());
    rig.play(0);
    rig.read(256);
    rig.send(TransportCommand::Seek(24000));
    rig.read(256);
    assert_eq!(rig.handle.tracks_wanting_spare(), vec![TrackId(1)]);
    rig.refill_spare(&a);
    assert!(rig.handle.tracks_wanting_spare().is_empty());
}

fn numbered_track_with_id(id: u64) -> TrackPlayback {
    mono_track(id, numbered_samples())
}

// ---- RT4・RT5: 先読み ----

fn long_track() -> TrackPlayback {
    mono_track(1, vec![0.25; 240_000])
}

#[test]
fn rt4_prefetch_covers_the_next_two_seconds_cut_at_the_end() {
    let mut rig = Rig::numbered();
    rig.play(0);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![0..48000]));
    // 同じきっかけでは、もう先読みしない。
    assert_eq!(rig.prefetcher.run_once(), None);
}

#[test]
fn rt4_prefetch_after_a_seek_starts_at_the_seek_target() {
    let mut rig = Rig::numbered();
    rig.play(0);
    rig.read(256);
    rig.send(TransportCommand::Seek(24000));
    assert_eq!(rig.prefetcher.run_once(), Some(vec![24000..48000]));
}

#[test]
fn rt4_prefetch_continues_after_the_loop_wrap_and_restarts_from_the_wrap_target() {
    let mut rig = Rig::new(48000, vec![long_track()]);
    rig.send(TransportCommand::SetLoop(true));
    rig.play(200_000);
    assert_eq!(
        rig.prefetcher.run_once(),
        Some(vec![200_000..240_000, 0..56_000])
    );
    rig.read(40_256);
    assert_eq!(rig.position(), 256);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![0..96_000]));
}

#[test]
fn rt4_prefetch_in_a_range_is_cut_at_the_range_end_and_continues_from_its_start_when_looping() {
    let mut rig = Rig::new(48000, vec![long_track()]);
    rig.send(TransportCommand::SetLoop(true));
    rig.play_range(60_000, 120_000);
    // 先 2 秒分 (96000) のうち、b = 120000 までの 60000 を先読みし、残りの 36000 を a から続ける。
    assert_eq!(
        rig.prefetcher.run_once(),
        Some(vec![60_000..120_000, 60_000..96_000])
    );
}

#[test]
fn rt4_prefetch_without_loop_does_not_wrap() {
    let mut rig = Rig::new(48000, vec![long_track()]);
    rig.play_range(60_000, 120_000);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![60_000..120_000]));
}

#[test]
fn rt4_prefetch_converts_the_range_to_the_track_frames() {
    // 44100 Hz のトラック。 出力 0..96000 (2 秒) はトラックの 0..88200 (2 秒)。
    let mut rig = Rig::new(48000, vec![track(1, vec![0.25; 441_000], 1, 44100)]);
    rig.play(0);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![0..88_200]));
}

#[test]
fn rt5_prefetch_repeats_every_second_of_progress() {
    let mut rig = Rig::new(48000, vec![long_track()]);
    rig.play(48_000);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![48_000..144_000]));
    // (a) 前回の先読みの開始から 47999 フレームしか進んでいない。
    rig.read(47_999);
    assert_eq!(rig.position(), 95_999);
    assert_eq!(rig.prefetcher.run_once(), None);
    // (b) ちょうど 48000 フレーム (1 秒分) 進んだ。
    rig.read(1);
    assert_eq!(rig.position(), 96_000);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![96_000..192_000]));
}

#[test]
fn prefetch_worker_handles_a_trigger_in_the_background() {
    let mut rig = Rig::numbered();
    let worker = rig.handle.prefetcher().spawn_worker();
    assert_eq!(worker.handled_generation(), 0);
    rig.play(0);
    assert!(wait_until(|| worker.handled_generation() >= 1));
}

// ---- f115 P7: ずれのある音源の参照でも、コールバックの中で確保・解放をしない ----

/// 1000 フレームの音源を、前へのずれの列 (出力の始まり, 長さ, 元音源の始まり) にしたトラック。
fn shifted_list_track(id: u64, rate: u32, channels: u16) -> TrackPlayback {
    let samples: Vec<f32> = (0..1000 * usize::from(channels))
        .map(|i| i as f32 / 1000.0)
        .collect();
    shifted_track(
        id,
        samples,
        channels,
        rate,
        &[(0, 300, 0), (300, 400, 200), (700, 300, 700)],
    )
}

#[test]
fn shifted_segments_do_not_allocate_in_the_callback() {
    // `Rig::callback` が、コールバックの中の確保・解放を検出するとテストを失敗させる。
    let tracks = || {
        vec![
            shifted_list_track(1, 48000, 1),
            shifted_list_track(2, 44100, 1),
            shifted_list_track(3, 48000, 2),
            shifted_list_track(4, 44100, 2),
        ]
    };
    let mut rig = Rig::new(48000, tracks());
    rig.play(0);
    rig.read(600);
    // シークは、ずれのある要素の境の手前と、要素の中。
    rig.send(TransportCommand::Seek(299));
    rig.read(10);
    rig.send(TransportCommand::Seek(500));
    rig.read(10);
    // ループの折り返し (終端は出力時刻 1088) を 2 回またぐ。
    rig.send(TransportCommand::SetLoop(true));
    rig.send(TransportCommand::Seek(900));
    rig.read(2200);
    assert!(rig.is_playing());
    // 先読みも、確保のない経路ではないが、ずれのある列でも終わる。
    assert!(rig.prefetcher.run_once().is_some());
    // 新しいスナップショットへの差し替え (ずれの違う列への切り替えを含む) と、再生の続き。
    // 4 本とも (44.1 kHz のリサンプルするトラックを含めて) 後ろへのずれの列にする。
    let shifted_back: Vec<TrackPlayback> =
        [(1, 48000, 1), (2, 44100, 1), (3, 48000, 2), (4, 44100, 2)]
            .into_iter()
            .map(|(id, rate, channels)| {
                shifted_track(
                    id,
                    (0..1000 * usize::from(channels))
                        .map(|i| i as f32 / 1000.0)
                        .collect(),
                    channels,
                    rate,
                    &[(0, 300, 0), (300, 400, 400), (700, 300, 700)],
                )
            })
            .collect();
    // 切り替えの区間 (10 ms) が要素の境 300 をまたいで、ずれの違う区間 [300, 700) にかかるようにする (どのトラックも混ぜる経路を通る)。
    rig.send(TransportCommand::Seek(250));
    rig.swap(shifted_back);
    assert!(rig.engine.switch.is_some());
    rig.read(1000);
}
