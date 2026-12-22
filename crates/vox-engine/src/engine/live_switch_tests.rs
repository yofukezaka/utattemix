//! 再生中の切り替え (クロスフェード) のテスト (feature doc f049 の X1〜X10。 X8 とリサンプルするトラックの X3・X9 を含む)。
//!
//! 出力は 48000 Hz なので、切り替えは 480 フレーム。 `Rig::read` のコールバックは 256 フレームで、
//! 切り替えは 2 つのコールバックにまたがる。 期待値は literal で書く。

// feature doc の表の値 (例: 0.013763427734375) をそのまま書く
#![allow(clippy::excessive_precision)]

use std::sync::{Arc, Mutex};

use vox_model::{FrameCount, FrameOffset, OutputSpan, TrackFrame, TrackId};

use crate::engine::EngineConfig;
use crate::snapshot::{
    CompareRoute, PlaybackSegment, SegmentContent, SegmentSamples, TrackMix, TrackPlayback,
};
use crate::test_support::{
    Element, Rig, left, list_track, mono_track, probe_segment, right, shifted_frames,
    shifted_track, snapshot, track_v, wait_until, with_mix,
};
use crate::transport::TransportCommand;

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

/// 左右の係数が `left_gain`、`right_gain` の係数 (フェードと開始位置補正なし)。
fn gains(left_gain: f32, right_gain: f32) -> TrackMix {
    TrackMix {
        left_gain,
        right_gain,
        ..TrackMix::UNITY
    }
}

/// 音量 `volume_db`、パン `pan`、`audible` から求めた係数。
fn mix_of(volume_db: f64, pan: f64, audible: bool) -> TrackMix {
    TrackMix::new(
        volume_db,
        pan,
        audible,
        FrameCount(0),
        FrameCount(0),
        FrameOffset(0),
    )
}

/// 48000 Hz、モノラル、`frames` フレームで、すべてのフレームが `value` の `Source` のトラックと、係数 `mix`。
fn constant(id: u64, value: f32, frames: usize, mix: TrackMix) -> TrackPlayback {
    with_mix(mono_track(id, vec![value; frames]), mix)
}

/// `[0, frames)` の全体が、`value` のレンダリング結果 1 つの要素のトラック。 要素の置き場は呼び出しごとに違う
/// (呼び出しごとに中身が違う要素になる)。
fn rendered(id: u64, value: f32, frames: usize, mix: TrackMix) -> TrackPlayback {
    with_mix(
        list_track(
            id,
            vec![(0, frames as u64, Element::Rendered(vec![value; frames]))],
            1,
            48000,
        ),
        mix,
    )
}

/// 隣り合う出力のフレームの差の上限 (一定の値 `x` の入力の、係数 `g_old` から `g_new` への 480 フレームの
/// 線形な切り替え)。 丸めの誤差は `4.0 * f32::EPSILON * x * max(|g_old|, |g_new|)`。
fn step_limit(x: f32, g_old: f32, g_new: f32) -> f32 {
    x.abs() * (g_new - g_old).abs() / 480.0
        + 4.0 * f32::EPSILON * x.abs() * g_old.abs().max(g_new.abs())
}

/// 切り替えの 480 フレームの間、隣り合うフレームの差が `limit` 以下であること。
fn assert_smooth(values: &[f32], limit: f32) {
    for k in 0..480 {
        let step = (values[k + 1] - values[k]).abs();
        assert!(step <= limit, "step {k}: {step} > {limit}");
    }
}

/// `before` で 0 から再生し、`after` に差し替えてから 512 フレーム読む。 戻り値は (左, 右)。
fn switch_and_read(before: Vec<TrackPlayback>, after: Vec<TrackPlayback>) -> (Vec<f32>, Vec<f32>) {
    let mut rig = Rig::new(48000, before);
    rig.play(0);
    rig.swap(after);
    let out = rig.read(512);
    (left(&out), right(&out))
}

// ---- X1: 変わっていない要素 ----

/// `[0,1000) Source`、`[1000,2000) Rendered (rendered)`、`[2000,3000) Source` のトラック。 `Source` のサンプルは
/// 番号付きの信号 (フレーム i が (i + 1) ÷ 65536。 線形の式を通すと丸めでずれる値)。
fn x1_version(rendered: f32) -> TrackPlayback {
    let source = || (0..3000_u32).map(|i| (i + 1) as f32 / 65536.0).collect();
    list_track(
        1,
        vec![
            (0, 1000, Element::Source(source())),
            (1000, 2000, Element::Rendered(vec![rendered; 1000])),
            (2000, 3000, Element::Source(source())),
        ],
        1,
        48000,
    )
}

#[test]
fn x1_unchanged_elements_are_bit_identical_during_the_switch() {
    let mut rig = Rig::new(48000, vec![x1_version(0.5)]);
    rig.play(900);
    rig.read(1);
    rig.swap(vec![x1_version(0.75)]);
    let out = left(&rig.read(100));

    let mut reference = Rig::new(48000, vec![x1_version(0.75)]);
    reference.play(900);
    reference.read(1);
    let expected = left(&reference.read(100));

    // フレーム 901〜999 (出力の 0〜98 番目) は `Source` で、新しい版だけで鳴らした出力とビット単位で同じ。
    assert_eq!(bits(&out[..99]), bits(&expected[..99]));
    assert_eq!(out[0], 0.013763427734375);
    assert_eq!(out[98], 0.0152587890625);
    // フレーム 1000 (99 番目) は `Rendered` が変わったので、新しい版だけの出力 (0.75) とは違う。
    assert_eq!(expected[99], 0.75);
    assert!(out[99] > 0.5 && out[99] < 0.75, "{}", out[99]);
}

// ---- X2: 変わった要素は旧から新へ線形に切り替わる ----

#[test]
fn x2_a_changed_element_fades_linearly_from_old_to_new() {
    let version = |value| rendered(1, value, 3000, TrackMix::UNITY);
    let mut rig = Rig::new(48000, vec![version(0.5)]);
    rig.play(1000);
    rig.swap(vec![version(0.75)]);
    let out = left(&rig.read(736));

    assert_eq!(out[0], 0.5);
    assert_eq!(out[120], 0.5625);
    assert_eq!(out[240], 0.625);
    assert_eq!(out[360], 0.6875);
    // 経過 1 は旧からわずかに進み、経過 479 は新にほぼ届く (新そのものではない)。
    assert!(out[1] > 0.5 && out[1] < 0.5 + 0.25 / 480.0 + 4.0 * f32::EPSILON);
    assert!(out[479] > 0.5 && out[479] < 0.75);
    assert!((out[479] - 0.75).abs() <= 0.25 / 480.0 + 4.0 * f32::EPSILON);

    // 経過 480 以降の 256 フレームは、新しい版だけで鳴らした出力とビット単位で同じ。
    let mut reference = Rig::new(48000, vec![version(0.75)]);
    reference.play(1000);
    let expected = left(&reference.read(736));
    assert_eq!(bits(&out[480..736]), bits(&expected[480..736]));
    assert_eq!(out[480], 0.75);
}

// ---- X3: 音量の変更は 10 ms で切り替わる ----

#[test]
fn x3_a_volume_change_ramps_over_10_ms() {
    let version = |gain| constant(1, 0.5, 4000, gains(gain, gain));
    let mut rig = Rig::new(48000, vec![version(1.0)]);
    rig.play(0);
    rig.swap(vec![version(0.5)]);
    let out = left(&rig.read(736));

    assert_eq!(out[0], 0.5);
    assert_eq!(out[240], 0.375);
    assert_eq!(out[480], 0.25);
    assert_smooth(&out, 0.5 * 0.5 / 480.0 + 4.0 * f32::EPSILON * 0.5);

    // 480 から後の 256 フレームは、係数 0.5 で最初から鳴らした出力 (同じ再生位置) とビット単位で同じ。
    let mut reference = Rig::new(48000, vec![version(0.5)]);
    reference.play(0);
    let expected = left(&reference.read(736));
    assert_eq!(bits(&out[480..736]), bits(&expected[480..736]));
}

// ---- X4: パン・ミュート・ソロも音量と同じ ----

#[test]
fn x4_pan_ramps_like_the_volume() {
    let track = |mix| constant(1, 0.5, 4000, mix);
    // パン 0 → -1: 右が 1.0 → 0.0。 左は変わらない。
    let (l, r) = switch_and_read(
        vec![track(mix_of(0.0, 0.0, true))],
        vec![track(mix_of(0.0, -1.0, true))],
    );
    assert_eq!((r[0], r[240], r[480]), (0.5, 0.25, 0.0));
    assert_smooth(&r, step_limit(0.5, 1.0, 0.0));
    assert!(l.iter().all(|v| *v == 0.5));
}

#[test]
fn x4_mute_and_unmute_ramp_like_the_volume() {
    let track = |mix| constant(1, 0.5, 4000, mix);
    // ミュート: 左右とも 1.0 → 0.0。
    let (l, r) = switch_and_read(
        vec![track(mix_of(0.0, 0.0, true))],
        vec![track(mix_of(0.0, 0.0, false))],
    );
    assert_eq!((l[0], l[240], l[480]), (0.5, 0.25, 0.0));
    assert_eq!((r[0], r[240], r[480]), (0.5, 0.25, 0.0));
    assert_smooth(&l, step_limit(0.5, 1.0, 0.0));
    assert_smooth(&r, step_limit(0.5, 1.0, 0.0));
    // ミュートの解除: 0.0 → 1.0。
    let (l, r) = switch_and_read(
        vec![track(mix_of(0.0, 0.0, false))],
        vec![track(mix_of(0.0, 0.0, true))],
    );
    assert_eq!((l[0], l[240], l[480]), (0.0, 0.25, 0.5));
    assert_eq!((r[0], r[240], r[480]), (0.0, 0.25, 0.5));
    assert_smooth(&l, step_limit(0.5, 0.0, 1.0));
    assert_smooth(&r, step_limit(0.5, 0.0, 1.0));
}

#[test]
fn x4_solo_and_its_release_ramp_like_the_volume() {
    // トラック A (0.5) とトラック B (0.25)。 B をソロにすると A の係数が 1.0 → 0.0 になる。
    let tracks = |a_audible| {
        vec![
            constant(1, 0.5, 4000, mix_of(0.0, 0.0, a_audible)),
            constant(2, 0.25, 4000, mix_of(0.0, 0.0, true)),
        ]
    };
    let (l, r) = switch_and_read(tracks(true), tracks(false));
    assert_eq!((l[0], l[240], l[480]), (0.75, 0.5, 0.25));
    assert_eq!((r[0], r[240], r[480]), (0.75, 0.5, 0.25));
    assert_smooth(&l, step_limit(0.5, 1.0, 0.0));
    // ソロの解除: A の係数が 0.0 → 1.0。
    let (l, r) = switch_and_read(tracks(false), tracks(true));
    assert_eq!((l[0], l[240], l[480]), (0.25, 0.5, 0.75));
    assert_eq!((r[0], r[240], r[480]), (0.25, 0.5, 0.75));
    assert_smooth(&r, step_limit(0.5, 0.0, 1.0));
}

// ---- X5: 変わっていないトラックはビット単位で同じ ----

#[test]
fn x5_a_track_without_changes_is_bit_identical_during_the_switch() {
    let numbered: Vec<f32> = (0..4000_u32).map(|i| (i + 1) as f32 / 65536.0).collect();
    // トラック 1 (パン -1: 左だけ) は変えず、トラック 2 (パン +1: 右だけ) の音量を変える。
    let tracks = |volume_db| {
        vec![
            with_mix(mono_track(1, numbered.clone()), mix_of(0.0, -1.0, true)),
            constant(2, 0.5, 4000, mix_of(volume_db, 1.0, true)),
        ]
    };
    let mut reference = Rig::new(48000, tracks(0.0));
    reference.play(0);
    let expected = reference.read(512);

    let mut rig = Rig::new(48000, tracks(0.0));
    rig.play(0);
    rig.swap(tracks(-6.0));
    let out = rig.read(512);

    assert_eq!(bits(&left(&out)), bits(&left(&expected)));
    // 対照: 変えたトラックの側 (右) は変わっている。
    assert_ne!(right(&out)[240], right(&expected)[240]);
}

// ---- X6: 停止中と一時停止中の変更は最初のフレームから ----

#[test]
fn x6_changes_while_stopped_or_paused_apply_from_the_first_frame() {
    let old = || rendered(1, 0.5, 4000, gains(1.0, 1.0));
    let new = || rendered(1, 0.75, 4000, gains(0.5, 0.5));

    // 停止中に差し替えてから再生する。
    let mut stopped = Rig::new(48000, vec![old()]);
    stopped.swap(vec![new()]);
    stopped.play(0);
    assert_eq!(left(&stopped.read(1)), vec![0.375]);

    // 一時停止中に差し替えてから再生する。
    let mut paused = Rig::new(48000, vec![old()]);
    paused.play(0);
    paused.read(100);
    paused.send(TransportCommand::Pause);
    paused.swap(vec![new()]);
    paused.play(100);
    assert_eq!(left(&paused.read(1)), vec![0.375]);

    // 境界の反対側: 再生中の同じ変更は、経過 0 が旧の値。
    let mut playing = Rig::new(48000, vec![old()]);
    playing.play(0);
    playing.swap(vec![new()]);
    assert_eq!(left(&playing.read(1)), vec![0.5]);
}

#[test]
fn x6_a_snapshot_adopted_in_the_callback_that_starts_playback_does_not_switch() {
    let old = || rendered(1, 0.5, 4000, gains(1.0, 1.0));
    let new = || rendered(1, 0.75, 4000, gains(0.5, 0.5));

    // 停止中にスナップショットを公開し、コールバックを挟まずに再生を送る。 採用と再生の開始が同じコールバックなので、
    // 最初のフレームから新しい版だけが鳴る。
    let mut rig = Rig::new(48000, vec![old()]);
    rig.handle.swap_snapshot(snapshot(vec![new()]));
    rig.handle
        .send(TransportCommand::Play {
            range: None,
            start: 0,
        })
        .unwrap();
    assert_eq!(left(&rig.read(1)), vec![0.375]);
    assert!(rig.engine.switch.is_none());

    // 一時停止中でも同じ。
    let mut paused = Rig::new(48000, vec![old()]);
    paused.play(0);
    paused.read(100);
    paused.send(TransportCommand::Pause);
    paused.handle.swap_snapshot(snapshot(vec![new()]));
    paused
        .handle
        .send(TransportCommand::Play {
            range: None,
            start: 100,
        })
        .unwrap();
    assert_eq!(left(&paused.read(1)), vec![0.375]);
    assert!(paused.engine.switch.is_none());
}

// ---- X7: 切り替えの途中に届いたスナップショットは、切り替えが終わるまで待つ ----

#[test]
fn x7_a_snapshot_arriving_during_the_switch_waits_for_it_to_end() {
    let version = |gain| constant(1, 0.5, 4000, gains(gain, gain));
    let mut rig = Rig::new(48000, vec![version(1.0)]);
    rig.play(0);
    rig.swap(vec![version(0.5)]);
    let mut out = left(&rig.read(100));
    // 経過 100 で C (係数 0.25) が届く。 A・B の切り替えが終わるまで採用しない。
    rig.swap(vec![version(0.25)]);
    for _ in 0..4 {
        out.extend(left(&rig.read_one_callback(256)));
    }

    // A・B の切り替え。
    assert_eq!(out[240], 0.375);
    assert!(out[479] > 0.25 && out[479] < 0.2506, "{}", out[479]);
    assert_eq!(out[480], 0.25);
    // 経過が 480 以上になったコールバック (356〜611 番目) の次のコールバックの最初のフレーム (612 番目) から、
    // B からの C への切り替えが始まる。
    assert_eq!(out[611], 0.25);
    assert_eq!(out[612], 0.25);
    assert_eq!(out[612 + 240], 0.1875);
    assert_eq!(out[612 + 480], 0.125);
    assert_eq!(out[612 + 481], 0.125);
}

#[test]
fn x7_seek_stop_and_pause_end_the_switch() {
    let old = || rendered(1, 0.5, 4000, TrackMix::UNITY);
    let new = || rendered(1, 0.75, 4000, TrackMix::UNITY);
    // 切り替えの経過 100 まで再生した状態。
    let at_100 = || {
        let mut rig = Rig::new(48000, vec![old()]);
        rig.play(0);
        rig.swap(vec![new()]);
        rig.read(100);
        rig
    };

    // 対照: 何もしなければ、続きは混ぜ合わせ。
    let mut rig = at_100();
    let value = left(&rig.read(1))[0];
    assert!(value > 0.5 && value < 0.75, "{value}");

    // シーク: 直後のフレームが新しい版だけ。
    let mut rig = at_100();
    rig.send(TransportCommand::Seek(2000));
    assert_eq!(left(&rig.read(1)), vec![0.75]);

    // 停止: 次の再生の最初のフレームが新しい版だけ。
    let mut rig = at_100();
    rig.send(TransportCommand::Stop);
    rig.play(0);
    assert_eq!(left(&rig.read(1)), vec![0.75]);

    // 一時停止: 再開の最初のフレームが新しい版だけ。
    let mut rig = at_100();
    rig.send(TransportCommand::Pause);
    rig.play(100);
    assert_eq!(left(&rig.read(1)), vec![0.75]);
}

#[test]
fn x7_a_seek_stop_or_pause_in_the_same_callback_as_the_resume_ends_the_switch() {
    let old = || rendered(1, 0.5, 4000, TrackMix::UNITY);
    let new = || rendered(1, 0.75, 4000, TrackMix::UNITY);
    // 切り替えの経過 100 (再生位置 100) の後、操作を送るだけで (コールバックを呼ばずに) 次の読み出しを待つ。
    let at_100 = || {
        let mut rig = Rig::new(48000, vec![old()]);
        rig.play(0);
        rig.swap(vec![new()]);
        rig.read(100);
        rig
    };
    let play_at_100 = TransportCommand::Play {
        range: None,
        start: 100,
    };

    // 再生位置が変わらない一時停止と再開でも、切り替えは続かない。
    let mut rig = at_100();
    rig.handle.send(TransportCommand::Pause).unwrap();
    rig.handle.send(play_at_100).unwrap();
    assert_eq!(left(&rig.read(1)), vec![0.75]);

    // 停止 (再生の開始位置 0 に戻る) と、同じ位置 100 からの再生。
    let mut rig = at_100();
    rig.handle.send(TransportCommand::Stop).unwrap();
    rig.handle.send(play_at_100).unwrap();
    assert_eq!(left(&rig.read(1)), vec![0.75]);

    // 今の再生位置へのシーク。
    let mut rig = at_100();
    rig.handle.send(TransportCommand::Seek(100)).unwrap();
    assert_eq!(left(&rig.read(1)), vec![0.75]);
}

#[test]
fn x7_the_loop_wrap_ends_the_switch() {
    let old = || rendered(1, 0.5, 1000, TrackMix::UNITY);
    let new = || rendered(1, 0.75, 1000, TrackMix::UNITY);
    let mut rig = Rig::new(48000, vec![old()]);
    rig.send(TransportCommand::SetLoop(true));
    rig.play(800);
    rig.swap(vec![new()]);
    // 経過 100 (再生位置 900)。 次のコールバックの 100 フレーム目 (番号 99) が終端の 1 つ前で、折り返す。
    rig.read(100);
    let out = left(&rig.read_one_callback(256));
    assert!(out[98] > 0.5 && out[98] < 0.75, "{}", out[98]);
    assert!(out[99] > 0.5 && out[99] < 0.75, "{}", out[99]);
    // 折り返しの後の最初のフレームから、新しい版だけ。
    assert_eq!(out[100], 0.75);
    assert!(out[100..].iter().all(|v| *v == 0.75));
}

// ---- X9: 確保・解放をしない。 古いスナップショットは回収スレッドで解放する ----

/// `[0, frames)` の全体が、`value` の解放を記録するレンダリング結果 1 つの要素のトラックと、解放されたスレッドの名前の置き場。
fn probe_rendered(
    id: u64,
    value: f32,
    frames: usize,
) -> (TrackPlayback, Arc<Mutex<Option<String>>>) {
    let (samples, _dropped_on, dropped_name) = probe_segment(vec![value; frames]);
    let segment = PlaybackSegment {
        span: OutputSpan {
            start: TrackFrame(0),
            len: FrameCount(frames as u64),
        },
        content: SegmentContent::Rendered(samples),
    };
    let track = TrackPlayback {
        track: TrackId(id),
        segments: Arc::from(vec![segment]),
        input_version: 0,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    };
    (track, dropped_name)
}

#[test]
fn x9_the_switch_never_allocates_and_the_old_snapshot_is_freed_on_the_reclaimer() {
    let (old, dropped_name) = probe_rendered(1, 0.5, 4000);
    let mut rig = Rig::new(48000, vec![old]);
    rig.play(0);
    rig.swap(vec![rendered(1, 0.75, 4000, TrackMix::UNITY)]);
    // 切り替えの途中 (経過 100) では、古いスナップショットを手放さない。 (`Rig::callback` が確保・解放を検出する)
    rig.read(100);
    assert!(rig.engine.switch.is_some());
    assert!(dropped_name.lock().unwrap().is_none());
    // 経過 479 でもまだ。
    rig.read(379);
    assert!(rig.engine.switch.is_some());
    assert!(dropped_name.lock().unwrap().is_none());
    // 経過 480 以上になったコールバックで切り替えを終えて、回収スレッドへ送る。
    rig.read(256);
    assert!(rig.engine.switch.is_none());
    assert!(wait_until(|| {
        rig.apply_pending();
        dropped_name.lock().unwrap().as_deref() == Some("vox-engine-reclaim")
    }));
}

#[test]
fn x9_a_full_reclaim_queue_keeps_the_old_snapshot_until_there_is_room() {
    let config = EngineConfig {
        reclaim_capacity: 1,
        ..EngineConfig::default()
    };
    let mut rig = Rig::empty(48000, config);
    rig.handle.set_reclaim_paused(true);
    // 停止中の差し替えで、古いスナップショットを手放していく。 送り口 (キュー 1 + 保留の場所 64) の 65 のうち、
    // 62 件と、A を採用するときの 1 件を使う (空きは 2 件になる)。
    for index in 1..=62 {
        rig.swap(vec![constant(
            1,
            index as f32 / 128.0,
            4000,
            TrackMix::UNITY,
        )]);
    }
    let (a, a_dropped) = probe_rendered(1, 0.5, 4000);
    rig.swap(vec![a]);
    assert_eq!(rig.engine.reclaim.free_room(), 2);
    rig.play(0);
    // B (0.75): 切り替えが始まる (手放すのは切り替えが終わるとき)。
    rig.swap(vec![rendered(1, 0.75, 4000, TrackMix::UNITY)]);
    assert!(rig.engine.switch.is_some());
    assert_eq!(rig.engine.reclaim.free_room(), 2);
    // C、D、E: 待っているスナップショットを置き換えるたびに、置き換えられた方を手放す (空きが 0 になる)。
    for value in [0.1, 0.2] {
        rig.swap(vec![rendered(1, value, 4000, TrackMix::UNITY)]);
    }
    rig.swap(vec![rendered(1, 0.25, 4000, TrackMix::UNITY)]);
    assert_eq!(rig.engine.reclaim.free_room(), 0);

    // 切り替えが終わる経過 480 の後も、手放す場所がないので A を持ったまま。 出力は B だけで、E を採用しない。
    let out = left(&rig.read(1024));
    assert_eq!(out[0], 0.5);
    assert!(out[480..].iter().all(|v| *v == 0.75));
    assert!(rig.engine.switch.is_some());
    assert!(rig.engine.candidate.is_some());
    assert!(a_dropped.lock().unwrap().is_none());
    assert_eq!(left(&rig.read(256))[255], 0.75);

    // 回収スレッドが追いつけば、A を送って E を採用する (B から E への切り替えが終わると出力は 0.25)。
    rig.handle.set_reclaim_paused(false);
    assert!(wait_until(|| {
        rig.apply_pending();
        rig.engine.candidate.is_none()
    }));
    assert_eq!(left(&rig.read(512))[511], 0.25);
    assert!(wait_until(|| {
        rig.apply_pending();
        a_dropped.lock().unwrap().as_deref() == Some("vox-engine-reclaim")
    }));
}

// ---- X10: 組にならないトラックはクロスフェードしない ----

#[test]
fn x10_an_input_version_change_switches_without_a_crossfade() {
    let version = |value, input_version| TrackPlayback {
        input_version,
        ..rendered(1, value, 4000, TrackMix::UNITY)
    };
    // 入力の版番号を変えた (開始位置補正を変えたときの形) 版は、経過 0 から新しい版だけ。
    let mut changed = Rig::new(48000, vec![version(0.5, 0)]);
    changed.play(0);
    changed.swap(vec![version(0.75, 1)]);
    assert_eq!(left(&changed.read(2)), vec![0.75, 0.75]);
    assert!(changed.engine.switch.is_none());

    // 境界の反対側: 版番号が同じで中身だけ変わると、経過 0 は旧の値。
    let mut same = Rig::new(48000, vec![version(0.5, 0)]);
    same.play(0);
    same.swap(vec![version(0.75, 0)]);
    assert_eq!(left(&same.read(1)), vec![0.5]);
    assert!(same.engine.switch.is_some());

    // 版番号が違えば、中身が同じ種類 (`Source`) で係数だけ違っても、新しい係数がすぐに鳴る。
    let mut gain = Rig::new(48000, vec![track_v(1, vec![0.5; 4000], 1, 48000, 0)]);
    gain.play(0);
    gain.swap(vec![with_mix(
        track_v(1, vec![0.5; 4000], 1, 48000, 1),
        gains(0.5, 0.5),
    )]);
    assert_eq!(left(&gain.read(1)), vec![0.25]);
}

#[test]
fn x10_added_and_removed_tracks_switch_without_a_crossfade() {
    // トラック 3 の係数が変わるので切り替えは始まっている。 追加・削除したトラックは、経過 0 から新しい版だけ。
    let one = || constant(1, 0.25, 4000, TrackMix::UNITY);
    let two = || constant(2, 0.125, 4000, TrackMix::UNITY);
    let three = |gain| constant(3, 0.5, 4000, gains(gain, gain));

    // 追加: 経過 0 でトラック 2 (0.125) が全部鳴る。 トラック 3 は旧 (0.5 × 1.0)。
    let mut added = Rig::new(48000, vec![one(), three(1.0)]);
    added.play(0);
    added.swap(vec![one(), three(0.5), two()]);
    assert!(added.engine.switch.is_some());
    let out = left(&added.read(481));
    assert_eq!(out[0], 0.875);
    assert_eq!(out[240], 0.75);
    assert_eq!(out[480], 0.625);

    // 削除: 経過 0 でトラック 2 がない。
    let mut removed = Rig::new(48000, vec![one(), two(), three(1.0)]);
    removed.play(0);
    removed.swap(vec![one(), three(0.5)]);
    assert!(removed.engine.switch.is_some());
    let out = left(&removed.read(481));
    assert_eq!(out[0], 0.75);
    assert_eq!(out[240], 0.625);
    assert_eq!(out[480], 0.5);
}

// ---- X8: リサンプルするトラックは、リサンプラーの入力の段で混ぜる ----

/// 44100 Hz、モノラルの 1000 Hz の正弦波 (振幅 0.5、位相 `phase` ラジアン) の 44100 フレーム。
fn sine_44100(phase: f64) -> Vec<f32> {
    (0..44100_u32)
        .map(|i| {
            (0.5 * (std::f64::consts::TAU * 1000.0 * f64::from(i) / 44100.0 + phase).sin()) as f32
        })
        .collect()
}

/// 44100 Hz の `Source` 1 要素の正弦波のトラック (識別子 1)。
fn resampled_source() -> TrackPlayback {
    mono_44100(sine_44100(0.0))
}

/// 44100 Hz の `Source` 1 要素のトラック (識別子 1)。
fn mono_44100(samples: Vec<f32>) -> TrackPlayback {
    crate::test_support::track(1, samples, 1, 44100)
}

/// 44100 Hz の `Rendered` 1 要素の、位相を 90 度ずらした正弦波のトラック (識別子 1)。 呼び出しごとに違う要素になる。
fn resampled_rendered() -> TrackPlayback {
    list_track(
        1,
        vec![(
            0,
            44100,
            Element::Rendered(sine_44100(std::f64::consts::FRAC_PI_2)),
        )],
        1,
        44100,
    )
}

/// `track` だけで `start` から再生した、出力の左の `frames` フレーム。
fn play_alone_from(start: u64, track: TrackPlayback, frames: usize) -> Vec<f32> {
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(start);
    left(&rig.read(frames))
}

/// 隣り合うフレームの差の絶対値の最大。
fn max_step(values: &[f32]) -> f32 {
    values
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn x8_a_resampled_track_crossfades_before_the_resampler_without_a_new_resampler() {
    // 再生の開始位置を変えて、入力のブロックの境が正弦波のいろいろな位相に当たるようにする
    // (切り替えなければ、境の段差の大きさは位相による)。
    for start in [10000, 10037, 10101, 10159, 10230] {
        let mut rig = Rig::new(48000, vec![resampled_source()]);
        rig.play(start);
        let mut out = left(&rig.read(1000));
        let serial = rig.active_serial(1);
        let (active, spare) = (rig.handle.resampler_count(), rig.handle.spare_count());
        assert!(serial.is_some());
        rig.swap(vec![resampled_rendered()]);
        assert!(rig.engine.switch.is_some());
        out.extend(left(&rig.read(2512)));

        // (a) リサンプラーは作り直さず、新旧で共有する。
        assert_eq!(rig.active_serial(1), serial, "{start}");
        assert_eq!(
            (rig.handle.resampler_count(), rig.handle.spare_count()),
            (active, spare),
            "{start}"
        );

        // (b) 切り替えの始まりの 1 つ前から 2000 フレームの間、隣り合う差が、新旧それぞれの差の最大の大きい方と、
        // 新旧の差の最大の 480 分の 1 の和以下。
        let old_only = play_alone_from(start, resampled_source(), 3512);
        let new_only = play_alone_from(start, resampled_rendered(), 3512);
        let largest_gap = (1000..3000)
            .map(|k| (old_only[k] - new_only[k]).abs())
            .fold(0.0, f32::max);
        let limit = max_step(&old_only[1000..3000]).max(max_step(&new_only[1000..3000]))
            + largest_gap / 480.0;
        for k in 999..3000 {
            let step = (out[k + 1] - out[k]).abs();
            assert!(step <= limit, "start {start}, step {k}: {step} > {limit}");
        }

        // (c) 切り替えの始まりから 2000 フレームの後は、新しい版だけで鳴らした出力とビット単位で同じ。
        assert_eq!(
            bits(&out[3000..3512]),
            bits(&new_only[3000..3512]),
            "{start}"
        );
    }
}

/// 44100 Hz の `Rendered` 1 要素で、解放されたスレッドの名前を記録するトラックと、その記録の置き場。
struct Probe44100 {
    samples: Vec<f32>,
    dropped_name: Arc<Mutex<Option<String>>>,
}

impl SegmentSamples for Probe44100 {
    fn interleaved(&self) -> &[f32] {
        &self.samples
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        44100
    }

    fn frames(&self) -> FrameCount {
        FrameCount(self.samples.len() as u64)
    }
}

impl Drop for Probe44100 {
    fn drop(&mut self) {
        *self.dropped_name.lock().unwrap() = std::thread::current().name().map(str::to_owned);
    }
}

#[test]
fn x8_the_old_snapshot_outlives_the_input_window() {
    let dropped_name = Arc::new(Mutex::new(None));
    let old = TrackPlayback {
        track: TrackId(1),
        segments: Arc::from(vec![PlaybackSegment {
            span: OutputSpan {
                start: TrackFrame(0),
                len: FrameCount(44100),
            },
            content: SegmentContent::Rendered(Arc::new(Probe44100 {
                samples: sine_44100(0.0),
                dropped_name: Arc::clone(&dropped_name),
            })),
        }]),
        input_version: 0,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    };
    let mut rig = Rig::new(48000, vec![old]);
    rig.play(10000);
    // リサンプラーは入力を 294 フレームのブロックで先に読む。 切り替えの始まりがブロックの途中のこの位置だと、
    // 入力の窓 (441 フレーム) が終わるのは、出力の経過 601 (リサンプラーの出力のブロックは 320 フレーム)。
    rig.read(1160);
    rig.swap(vec![resampled_rendered()]);

    // 出力の経過が 480 (切り替えの長さ) に達した後も、リサンプラーの入力の窓が終わるまでは、切り替えを終えず、
    // 古いスナップショットを手放さない。
    rig.read(480);
    assert!(rig.engine.switch.is_some());
    assert_eq!(
        rig.engine.switch.as_ref().map(|switch| switch.elapsed),
        Some(480)
    );
    rig.read(100);
    assert!(rig.engine.switch.is_some());
    assert!(dropped_name.lock().unwrap().is_none());

    // 窓が終われば切り替えを終えて、回収スレッドで解放する。
    rig.read(1000);
    assert!(rig.engine.switch.is_none());
    assert!(wait_until(|| {
        rig.apply_pending();
        dropped_name.lock().unwrap().as_deref() == Some("vox-engine-reclaim")
    }));
}

// ---- X3 (リサンプルするトラック): 音量の変更は 10 ms で切り替わる ----

#[test]
fn x3_a_volume_change_on_a_resampled_track_ramps_over_10_ms() {
    let version = |gain| with_mix(mono_44100(vec![0.5; 44100]), gains(gain, gain));
    let mut rig = Rig::new(48000, vec![version(1.0)]);
    rig.play(10000);
    rig.read(1000);
    rig.swap(vec![version(0.5)]);
    let out = left(&rig.read(736));

    // 切り替えの最初のフレームは旧の係数、経過 480 の後の 256 フレームの最後は新しい係数 (リプルは 1e-3 とみる)。
    assert!((out[0] - 0.5).abs() <= 1e-3, "{}", out[0]);
    assert!((out[240] - 0.375).abs() <= 1e-3, "{}", out[240]);
    assert!((out[735] - 0.25).abs() <= 1e-3, "{}", out[735]);
    for k in 0..735 {
        let step = (out[k + 1] - out[k]).abs();
        assert!(step <= 0.5 * 0.5 / 480.0 + 1e-3, "step {k}: {step}");
    }
}

// ---- X5 (リサンプルするトラック): 変わっていないトラックはビット単位で同じ ----

#[test]
fn x5_an_unchanged_resampled_track_is_bit_identical_during_the_switch() {
    // トラック 1 (44100 Hz、パン -1: 左だけ) は変えず、トラック 2 (48000 Hz、パン +1: 右だけ) の音量を変える。
    let tracks = |volume_db| {
        vec![
            with_mix(resampled_source(), mix_of(0.0, -1.0, true)),
            constant(2, 0.5, 48000, mix_of(volume_db, 1.0, true)),
        ]
    };
    let mut reference = Rig::new(48000, tracks(0.0));
    reference.play(10000);
    let mut expected = left(&reference.read(1000));
    let expected_after = reference.read(2512);
    expected.extend(left(&expected_after));

    let mut rig = Rig::new(48000, tracks(0.0));
    rig.play(10000);
    let mut out = left(&rig.read(1000));
    rig.swap(tracks(-6.0));
    assert!(rig.engine.switch.is_some());
    let switched = rig.read(2512);
    out.extend(left(&switched));

    // 切り替えの始まりから、リサンプラーの入力の窓の終わりまでを含む 2512 フレームが、切り替えない場合と同じ。
    assert_eq!(bits(&out[1000..3512]), bits(&expected[1000..3512]));
    // 対照: 変えたトラックの側 (右) は変わっている。
    assert_ne!(right(&switched)[240], right(&expected_after)[240]);
}

// ---- X9 (リサンプルするトラック): 確保・解放をしない ----

#[test]
fn x9_switching_a_resampled_track_never_allocates() {
    for callback_frames in [1_usize, 256, 4096] {
        let old = with_mix(mono_44100(sine_44100(0.0)), gains(1.0, 1.0));
        let new = with_mix(
            list_track(
                1,
                vec![(0, 44100, Element::Rendered(sine_44100(1.0)))],
                1,
                44100,
            ),
            gains(0.5, 0.5),
        );
        let mut rig = Rig::new(48000, vec![old]);
        rig.play(10000);
        rig.read(1000);
        rig.swap(vec![new]);
        assert!(rig.engine.switch.is_some());
        // `Rig::callback` が、コールバックの中の確保・解放を検出する。
        let mut frames = 0;
        while frames < 2000 {
            rig.read_one_callback(callback_frames);
            frames += callback_frames;
        }
        assert!(rig.engine.switch.is_none(), "{callback_frames}");
    }
}

// ---- f115 P4: ずれのある音源の参照の切り替え ----

/// 48 kHz のモノラル 1000 フレーム (フレーム i の値は i ÷ 1000)。
fn mono_source() -> Vec<f32> {
    (0..1000).map(|i| i as f32 / 1000.0).collect()
}

/// (出力の始まり, 長さ, 元音源の始まり) の列。
type Parts = [(u64, u64, u64)];

const FORWARD: [(u64, u64, u64); 3] = [(0, 300, 0), (300, 400, 200), (700, 300, 700)];
const BACKWARD: [(u64, u64, u64); 3] = [(0, 300, 0), (300, 400, 400), (700, 300, 700)];

/// `mono_source` を `parts` の列にしたトラック (識別子 1)。
fn shifted_mono(parts: &Parts) -> TrackPlayback {
    shifted_track(1, mono_source(), 1, 48000, parts)
}

/// `values` のレンダリング結果の置き場 (要素の外に取り出して、複数の列で共有する)。
fn rendered_samples(values: Vec<f32>) -> Arc<dyn SegmentSamples> {
    let frames = values.len() as u64;
    let track = list_track(1, vec![(0, frames, Element::Rendered(values))], 1, 48000);
    match &track.segments[0].content {
        SegmentContent::Rendered(samples) => Arc::clone(samples),
        SegmentContent::Source { .. } => unreachable!("Rendered で作った"),
    }
}

/// `mono_source` の `[0, at)` と `[at + 200, 1000)` を `Source`、`[at, at + 200)` を共有の `render` にした列のトラック。
fn track_with_render(render: &Arc<dyn SegmentSamples>, at: u64) -> TrackPlayback {
    let base = shifted_mono(&[(0, at, 0), (at + 200, 1000 - at - 200, at + 200)]);
    let mut segments = base.segments.to_vec();
    segments.insert(
        1,
        PlaybackSegment {
            span: OutputSpan {
                start: TrackFrame(at as i64),
                len: FrameCount(200),
            },
            content: SegmentContent::Rendered(Arc::clone(render)),
        },
    );
    TrackPlayback {
        segments: segments.into(),
        ..base
    }
}

/// 切り替えの経過 `k` フレーム (0 から 480 未満) の、旧 `old` から新 `new` への線形な切り替えの値。
fn linear_mix(old: f32, new: f32, k: usize) -> f32 {
    old + (new - old) * (k as f32 / 480.0)
}

#[test]
fn switching_shifts_mixes_only_the_changed_part() {
    // 出力時刻 250 から再生して切り替える。 切り替えは 250 から 730 (480 フレーム) で、ずれが違う区間 [300, 700) は
    // その中に収まる。
    let mut rig = Rig::new(48000, vec![shifted_mono(&FORWARD)]);
    rig.play(250);
    rig.swap(vec![shifted_mono(&BACKWARD)]);
    assert!(rig.engine.switch.is_some());
    let out = left(&rig.read(750));
    let old = shifted_frames(&mono_source(), 1, &FORWARD);
    let new = shifted_frames(&mono_source(), 1, &BACKWARD);
    // 切り替えを始める手前の [250, 300) は、新しい列とビット単位で同じ。
    for t in 250..300 {
        assert_eq!(out[t - 250].to_bits(), new[t].to_bits(), "frame {t}");
    }
    // ずれが違う [300, 700) は、旧から新へ線形に混ざる (どちらの列の値とも違い、2 つの間にある)。
    for t in 300..700 {
        let (old, new, got) = (old[t], new[t], out[t - 250]);
        assert!(
            (got - linear_mix(old, new, t - 250)).abs() <= 1e-6,
            "frame {t}: {got}"
        );
        assert!(got > old.min(new) && got < old.max(new), "frame {t}: {got}");
    }
    // [700, 1000) は、新しい列とビット単位で同じ (旧と同じ中身の [700, 730) を含む)。
    for t in 700..1000 {
        assert_eq!(out[t - 250].to_bits(), new[t].to_bits(), "frame {t}");
    }
    // 手で求めた値: 出力 450 (経過 200) は、旧 0.35 (元音源 350) と新 0.55 (元音源 550) の間の 0.35 + 0.2 × 200 ÷ 480。
    assert!((out[200] - 0.433_333_34).abs() <= 1e-6, "{}", out[200]);
}

#[test]
fn switching_from_the_start_ends_inside_a_part_with_another_shift() {
    // 出力時刻 0 から再生して切り替える。 切り替えは 0 から 480 で、ずれが違う区間 [300, 700) の中で終わる。
    let mut rig = Rig::new(48000, vec![shifted_mono(&FORWARD)]);
    rig.play(0);
    rig.swap(vec![shifted_mono(&BACKWARD)]);
    assert!(rig.engine.switch.is_some());
    let out = left(&rig.read(1000));
    let old = shifted_frames(&mono_source(), 1, &FORWARD);
    let new = shifted_frames(&mono_source(), 1, &BACKWARD);
    // [0, 300) は、新しい列とビット単位で同じ。
    for t in 0..300 {
        assert_eq!(out[t].to_bits(), new[t].to_bits(), "frame {t}");
    }
    // ずれが違う [300, 480) は、旧から新へ線形に混ざる。
    for t in 300..480 {
        let (old, new, got) = (old[t], new[t], out[t]);
        assert!(
            (got - linear_mix(old, new, t)).abs() <= 1e-6,
            "frame {t}: {got}"
        );
        assert!(got > old.min(new) && got < old.max(new), "frame {t}: {got}");
    }
    // 切り替えが終わった [480, 1000) は、ずれが違う [480, 700) を含めて、新しい列とビット単位で同じ。
    for t in 480..1000 {
        assert_eq!(out[t].to_bits(), new[t].to_bits(), "frame {t}");
    }
    // 手で求めた値: 出力 400 (経過 400) は、旧 0.3 (元音源 300) と新 0.5 (元音源 500) の間の 0.3 + 0.2 × 400 ÷ 480。
    assert!((out[400] - 0.466_666_66).abs() <= 1e-6, "{}", out[400]);
}

#[test]
fn same_render_at_another_place_mixes() {
    // 同じレンダリング結果 (0.5 + i ÷ 1000) を、出力時刻 300 と 400 に置いた 2 つの列。
    let render = rendered_samples((0..200).map(|i| 0.5 + i as f32 / 1000.0).collect());
    let (old_track, new_track) = (
        track_with_render(&render, 300),
        track_with_render(&render, 400),
    );
    assert!(new_track.needs_crossfade(&old_track));
    let mut rig = Rig::new(48000, vec![old_track]);
    rig.play(300);
    rig.swap(vec![new_track]);
    assert!(rig.engine.switch.is_some());
    let out = left(&rig.read(700));
    // 重なる [400, 500): 旧は結果の 100 番目から、新は 0 番目から。 経過 k = t - 300 の線形な切り替え。
    for t in 400..500 {
        let old = 0.5 + (t - 300) as f32 / 1000.0;
        let new = 0.5 + (t - 400) as f32 / 1000.0;
        let got = out[t - 300];
        assert!(
            (got - linear_mix(old, new, t - 300)).abs() <= 1e-6,
            "frame {t}: {got}"
        );
        assert!(got > new && got < old, "frame {t}: {got}");
    }
    // 手で求めた値: 出力 450 (経過 150) は、旧 0.65 から新 0.55 へ 0.65 - 0.1 × 150 ÷ 480。
    assert!((out[150] - 0.61875).abs() <= 1e-6, "{}", out[150]);
}

#[test]
fn resplitting_the_same_shift_does_not_switch() {
    let resplit = [
        (0, 300, 0),
        (300, 200, 200),
        (500, 200, 400),
        (700, 300, 700),
    ];
    assert!(!shifted_mono(&resplit).needs_crossfade(&shifted_mono(&FORWARD)));
    assert!(!shifted_mono(&FORWARD).needs_crossfade(&shifted_mono(&resplit)));
    // 切り替えは始まらず、新しい列の音がすぐに鳴る。
    let mut rig = Rig::new(48000, vec![shifted_mono(&FORWARD)]);
    rig.play(250);
    rig.swap(vec![shifted_mono(&resplit)]);
    assert!(rig.engine.switch.is_none());
    let out = left(&rig.read(750));
    let expected = shifted_frames(&mono_source(), 1, &resplit);
    for t in 250..1000 {
        assert_eq!(out[t - 250].to_bits(), expected[t].to_bits(), "frame {t}");
    }
    // 対照: ずれの違う列には切り替えが要る。
    assert!(shifted_mono(&BACKWARD).needs_crossfade(&shifted_mono(&FORWARD)));
}
