//! セグメントの列のテスト (f048 の S1・S2・S9・S10・S11)。
//!
//! トラックは音源の全体を覆う要素の列を持つ。 要素の境でも、出力は 1 つの連続した信号と同じになる。

use std::thread;

use vox_model::{FrameCount, FrameOffset, OutputSpan, TrackFrame, TrackId};
use vox_testkit::sine;

use crate::snapshot::{CompareRoute, PlaybackSegment, SegmentContent, TrackMix, TrackPlayback};
use crate::test_support::{
    Element, Rig, left, list_track, mono_track, numbered_track, probe_segment, right,
    shifted_frames, shifted_track, wait_until, whole_segments, with_mix, with_uncorrected,
};
use crate::transport::TransportCommand;

/// 音源 `[1.0 ..= 8.0]` (8 フレーム、モノラル)。
fn eight() -> Vec<f32> {
    vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
}

/// 音源 `[1.0 ..= 8.0]` を `[0,3) Source`、`[3,5) Rendered [30.0, 40.0]`、`[5,8) Source` の列にした
/// トラック (識別子 1、モノラル、48000 Hz)。
fn mixed_track() -> TrackPlayback {
    list_track(
        1,
        vec![
            (0, 3, Element::Source(eight())),
            (3, 5, Element::Rendered(vec![30.0, 40.0])),
            (5, 8, Element::Source(eight())),
        ],
        1,
        48000,
    )
}

/// `mixed_track` と同じ形で、中身を全部 `Source` にした 3 要素の列。
fn all_source_three_elements() -> TrackPlayback {
    list_track(
        1,
        vec![
            (0, 3, Element::Source(eight())),
            (3, 5, Element::Source(eight())),
            (5, 8, Element::Source(eight())),
        ],
        1,
        48000,
    )
}

/// 全体を 1 つの `Source` で覆う列のトラック。
fn single_element_track() -> TrackPlayback {
    list_track(1, vec![(0, 8, Element::Source(eight()))], 1, 48000)
}

/// 1 回に読むフレーム数を `size` にして、合計 `total` フレームを読む (最後の 1 回だけ残りのフレーム数)。
fn read_in_callbacks_of(rig: &mut Rig, total: usize, size: usize) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() / 2 < total {
        let frames = size.min(total - out.len() / 2);
        out.extend(rig.read_one_callback(frames));
    }
    out
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// 値のビット列。 ただし 0.0 と -0.0 は同じ (補正の前の無音は、足し算の初期値のため -0.0 になる。 値のビットを見たいのは
/// 音のあるフレーム)。
fn bits_ignoring_the_sign_of_zero(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| (value + 0.0).to_bits()).collect()
}

fn mix_with(fade_in: u64, fade_out: u64, offset: i64) -> TrackMix {
    TrackMix {
        fade_in: FrameCount(fade_in),
        fade_out: FrameCount(fade_out),
        offset: FrameOffset(offset),
        ..TrackMix::UNITY
    }
}

// ---- S1: 1 要素の列は今と同じ ----

#[test]
fn single_source_element_matches_the_previous_output() {
    let samples = vec![0.1_f32, 0.2, 0.3, 0.4, 0.5];
    let track = list_track(1, vec![(0, 5, Element::Source(samples))], 1, 48000);
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(0);
    let out = rig.read(4096);
    let mut expected = vec![0.0_f32; 4096];
    expected[..5].copy_from_slice(&[0.1, 0.2, 0.3, 0.4, 0.5]);
    assert_eq!(left(&out), expected);
    assert_eq!(right(&out), expected);
}

// ---- S2: 要素の境をまたぐ ----

const MIXED_LEFT: [f32; 12] = [1.0, 2.0, 3.0, 30.0, 40.0, 6.0, 7.0, 8.0, 0.0, 0.0, 0.0, 0.0];

#[test]
fn fill_across_elements_matches_for_every_split() {
    for size in [1, 2, 3, 7, 100] {
        let mut rig = Rig::new(48000, vec![mixed_track()]);
        rig.play(0);
        let out = read_in_callbacks_of(&mut rig, 12, size);
        assert_eq!(left(&out), MIXED_LEFT, "callback of {size} frames");
        assert_eq!(right(&out), MIXED_LEFT, "callback of {size} frames");
    }
}

#[test]
fn fill_across_elements_matches_when_playback_starts_next_to_a_boundary() {
    // 要素の境は 3 と 5。 境の 1 フレーム前から 1・2・3 フレーム読む。 すべての開始位置でも同じ。
    for start in 0..8_usize {
        for count in [1_usize, 2, 3] {
            let mut rig = Rig::new(48000, vec![mixed_track()]);
            rig.play(start as u64);
            let out = rig.read_one_callback(count);
            assert_eq!(
                left(&out),
                MIXED_LEFT[start..start + count],
                "start {start}, {count} frames"
            );
        }
    }
}

#[test]
fn stereo_rendered_element_is_read_interleaved() {
    // 左は 1..=8、右は -1..=-8 のステレオの音源。 `[3,5)` は左 [30, 40]、右 [-30, -40]。
    let source: Vec<f32> = (1..=8)
        .flat_map(|index| [index as f32, -(index as f32)])
        .collect();
    let track = list_track(
        1,
        vec![
            (0, 3, Element::Source(source.clone())),
            (3, 5, Element::Rendered(vec![30.0, -30.0, 40.0, -40.0])),
            (5, 8, Element::Source(source)),
        ],
        2,
        48000,
    );
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(0);
    let out = rig.read(8);
    assert_eq!(
        left(&out),
        [1.0, 2.0, 3.0, 30.0, 40.0, 6.0, 7.0, 8.0],
        "left"
    );
    assert_eq!(
        right(&out),
        [-1.0, -2.0, -3.0, -30.0, -40.0, -6.0, -7.0, -8.0],
        "right"
    );
}

// ---- S11: 開始位置補正とフェードは列の全体に当たる ----

/// フェードインの係数 (2 ÷ 3 と 1 ÷ 3 を `f32` にした値)。
const TWO_THIRDS: f32 = 0.666_666_7;
const ONE_THIRD: f32 = 0.333_333_34;

/// フェードイン 3・フェードアウト 3 を掛けた `mixed_track` のサンプル (補正なし)。 フェードの境 3 と 5 は
/// 要素の境と重なり、`Rendered` の 2 フレーム (30、40) には当たらない。
fn faded() -> [f32; 8] {
    [
        0.0, // 1.0 × 0 ÷ 3
        2.0 * ONE_THIRD,
        3.0 * TWO_THIRDS,
        30.0,
        40.0,
        6.0 * TWO_THIRDS,
        7.0 * ONE_THIRD,
        0.0, // 8.0 × 0 ÷ 3
    ]
}

#[test]
fn s11_offset_and_fade_apply_over_the_whole_track() {
    let faded = faded();
    // 補正 +2: 出力の 0・1 フレームは補正の前で 0.0、2 フレームからトラックの先頭。
    let mut expected_forward = vec![0.0_f32, 0.0];
    expected_forward.extend_from_slice(&faded);
    expected_forward.extend_from_slice(&[0.0, 0.0]);
    // 補正 -2: 最初の要素の途中 (トラックのサンプル 2) から鳴り始める。
    let mut expected_backward = faded[2..].to_vec();
    expected_backward.extend_from_slice(&[0.0; 6]);
    for (offset, expected) in [(2, expected_forward), (-2, expected_backward)] {
        let mix = mix_with(3, 3, offset);
        let mut rig = Rig::new(48000, vec![with_mix(mixed_track(), mix)]);
        rig.play(0);
        let out = rig.read(12);
        assert_eq!(left(&out), expected, "offset {offset}");
        assert_eq!(right(&out), expected, "offset {offset}");

        // 中身を全部 `Source` にした 3 要素の列と、1 要素の列は、出力がビット単位で同じ。
        let mut three = Rig::new(48000, vec![with_mix(all_source_three_elements(), mix)]);
        three.play(0);
        let mut one = Rig::new(48000, vec![with_mix(single_element_track(), mix)]);
        one.play(0);
        assert_eq!(
            bits(&three.read(12)),
            bits(&one.read(12)),
            "offset {offset}"
        );
    }
}

// ---- S10: オーディオコールバックの中で確保・解放をしない ----

/// 1000 フレームの音源 (48000 Hz か 44100 Hz) を、`[0,300) Source`、`[300,700) Rendered`、`[700,1000) Source`
/// にしたトラック。
fn three_element_track(id: u64, rate: u32) -> TrackPlayback {
    let source = sine(rate, 440.0, 0.5, 1000);
    list_track(
        id,
        vec![
            (0, 300, Element::Source(source.clone())),
            (300, 700, Element::Rendered(vec![0.25; 400])),
            (700, 1000, Element::Source(source)),
        ],
        1,
        rate,
    )
}

#[test]
fn s10_no_allocation_with_multiple_elements() {
    // `Rig::callback` が、コールバックの中の確保・解放を検出するとテストを失敗させる。
    let mut rig = Rig::new(
        48000,
        vec![three_element_track(1, 48000), three_element_track(2, 44100)],
    );
    rig.play(0);
    rig.read(600);
    // シークは要素の境の手前と、要素の中。
    rig.send(TransportCommand::Seek(299));
    rig.read(10);
    rig.send(TransportCommand::Seek(500));
    rig.read(10);
    // ループの折り返し (終端は出力時刻 1088。 44100 Hz のトラックの終端 1000 × 48000 ÷ 44100 を丸めた値) を
    // 2 回またぐ。
    rig.send(TransportCommand::SetLoop(true));
    rig.send(TransportCommand::Seek(900));
    rig.read(2200);
    assert!(rig.is_playing());
    // 新しいスナップショットへの差し替えと、再生の続き。
    rig.swap(vec![
        three_element_track(1, 48000),
        three_element_track(2, 44100),
    ]);
    rig.read(1000);
}

#[test]
fn s10_a_rendered_element_is_freed_on_the_reclaim_thread() {
    let (probe, dropped_on, dropped_name) = probe_segment(vec![0.5; 400]);
    let source = vec![0.25_f32; 1000];
    let mut track = list_track(
        1,
        vec![
            (0, 300, Element::Source(source.clone())),
            (700, 1000, Element::Source(source)),
        ],
        1,
        48000,
    );
    let mut segments = track.segments.to_vec();
    segments.insert(
        1,
        PlaybackSegment {
            span: OutputSpan {
                start: TrackFrame(300),
                len: FrameCount(400),
            },
            content: SegmentContent::Rendered(probe),
        },
    );
    track.segments = segments.into();
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(0);
    rig.read(500);
    // まだ使っているスナップショットは解放されない。
    assert!(dropped_on.lock().unwrap().is_none());
    rig.swap(vec![numbered_track()]);
    // 古い版は、切り替えの 10 ms (480 フレーム) が終わるまで持つ。 切り替えの後に解放を待つ。
    rig.read(480);
    assert!(wait_until(|| dropped_on.lock().unwrap().is_some()));
    assert_ne!(dropped_on.lock().unwrap().unwrap(), thread::current().id());
    assert_eq!(
        dropped_name.lock().unwrap().as_deref(),
        Some("vox-engine-reclaim")
    );
}

// ---- S9: 列だけが変わってもリサンプラーは続き、遠い出力は変わらない ----

#[test]
fn s9_resampler_is_kept_and_far_output_is_unchanged() {
    // トラック 44100 Hz、出力 48000 Hz。 音源は 1 秒 (44100 フレーム) の正弦波で、`[20000, 21000)` だけを
    // 別の値のレンダリング結果に替える。 出力時刻では、20000 → 21768、21000 → 22857 (× 48000 ÷ 44100)。
    // 変わりうる出力の範囲は `[21768 - W, 22857 + W)`。 W = 480 は、44100 → 48000 の FFT のリサンプラーの
    // 出力のブロック 320 フレーム (入力のブロック 294) と、`StreamResampler::latency_frames()` の 160 フレーム
    // (ブロックの半分) の和。
    const WINDOW: usize = 480;
    const CHANGED_FROM: usize = 21768 - WINDOW;
    const CHANGED_TO: usize = 22857 + WINDOW;
    const TOTAL: usize = 30000;
    let source = sine(44100, 1000.0, 0.5, 44100);
    let plain = || {
        list_track(
            1,
            vec![(0, 44100, Element::Source(source.clone()))],
            1,
            44100,
        )
    };
    let segmented = || {
        list_track(
            1,
            vec![
                (0, 20000, Element::Source(source.clone())),
                (20000, 21000, Element::Rendered(vec![0.9; 1000])),
                (21000, 44100, Element::Source(source.clone())),
            ],
            1,
            44100,
        )
    };

    let mut baseline = Rig::new(48000, vec![plain()]);
    baseline.play(0);
    let expected = left(&baseline.read(TOTAL));

    let mut rig = Rig::new(48000, vec![plain()]);
    rig.play(0);
    let mut actual = left(&rig.read(1000));
    let serial = rig.active_serial(1);
    let (resamplers, spares) = (rig.handle.resampler_count(), rig.handle.spare_count());
    assert!(serial.is_some());
    // 入力の版番号は同じまま、列だけを差し替えたスナップショットに替える。
    rig.swap(vec![segmented()]);
    assert_eq!(rig.active_serial(1), serial, "the resampler is kept");
    assert_eq!(rig.handle.resampler_count(), resamplers);
    assert_eq!(rig.handle.spare_count(), spares);
    actual.extend(left(&rig.read(TOTAL - 1000)));
    assert_eq!(rig.active_serial(1), serial, "the resampler is kept");

    assert_eq!(actual.len(), TOTAL);
    assert_eq!(
        bits(&actual[..CHANGED_FROM]),
        bits(&expected[..CHANGED_FROM])
    );
    assert_eq!(bits(&actual[CHANGED_TO..]), bits(&expected[CHANGED_TO..]));
    // 範囲の中では、レンダリング結果の差が出力に出ている (外の一致が何も確かめていない状態を避ける)。
    assert_ne!(
        bits(&actual[CHANGED_FROM..CHANGED_TO]),
        bits(&expected[CHANGED_FROM..CHANGED_TO])
    );
}

// ---- 先読み ----

#[test]
fn prefetch_touches_only_the_source_elements() {
    // 96000 フレーム (2 秒) の音源の `[30000, 60000)` だけがレンダリング結果。
    let source = vec![0.25_f32; 96000];
    let track = list_track(
        1,
        vec![
            (0, 30000, Element::Source(source.clone())),
            (30000, 60000, Element::Rendered(vec![0.5; 30000])),
            (60000, 96000, Element::Source(source)),
        ],
        1,
        48000,
    );
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(0);
    assert_eq!(
        rig.prefetcher.run_once(),
        Some(vec![0..30000, 60000..96000])
    );
}

#[test]
fn prefetch_also_touches_the_source_elements_of_the_uncorrected_list() {
    // 補正後の列は `[30000, 60000)` がレンダリング結果。 補正前の列は音源の全体 (読み込んだ音源のまま)。
    let source = vec![0.25_f32; 96000];
    let corrected = list_track(
        1,
        vec![
            (0, 30000, Element::Source(source.clone())),
            (30000, 60000, Element::Rendered(vec![0.5; 30000])),
            (60000, 96000, Element::Source(source.clone())),
        ],
        1,
        48000,
    );
    let overlaid = with_uncorrected(corrected.clone(), source.clone(), CompareRoute::Overlay);
    let mut rig = Rig::new(48000, vec![overlaid]);
    rig.play(0);
    assert_eq!(
        rig.prefetcher.run_once(),
        Some(vec![0..30000, 60000..96000, 0..96000])
    );
    // 比較なし (`Off`) のトラックの補正前の列は、足されないので先読みしない。
    let mut off = corrected;
    off.uncorrected = Some(whole_segments(source, 1, 48000));
    let mut rig = Rig::new(48000, vec![off]);
    rig.play(0);
    assert_eq!(
        rig.prefetcher.run_once(),
        Some(vec![0..30000, 60000..96000])
    );
}

#[test]
fn the_track_reports_the_rate_channels_and_frames_of_its_list() {
    let track = mixed_track();
    assert_eq!(track.sample_rate(), 48000);
    assert_eq!(track.channels(), 1);
    assert_eq!(track.frames(), FrameCount(8));
    let empty = TrackPlayback {
        track: TrackId(1),
        segments: std::iter::empty::<PlaybackSegment>().collect(),
        input_version: 0,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    };
    assert_eq!(empty.sample_rate(), 0);
    assert_eq!(empty.channels(), 0);
    assert_eq!(empty.frames(), FrameCount(0));
    // 同じ中身の判定: `Source` どうしはずれが同じなら同じ、`Rendered` は置き場が同じときだけ同じ。
    let plain = mono_track(2, vec![0.5; 4]);
    assert!(plain.segments[0].same_content(&single_element_track().segments[0]));
    let first = mixed_track();
    let second = mixed_track();
    assert!(first.segments[1].same_content(&first.segments[1].clone()));
    assert!(!first.segments[1].same_content(&second.segments[1]));
    assert!(!first.segments[0].same_content(&first.segments[1]));
}

// ---- f115: 要素の範囲は出力時刻。 音源の参照は、元の位置からずれた場所を読める ----

/// 48 kHz のモノラル 1000 フレーム (フレーム i の値は i ÷ 1000)。
fn mono_source() -> Vec<f32> {
    (0..1000).map(|i| i as f32 / 1000.0).collect()
}

/// 48 kHz のステレオ 1000 フレーム (フレーム i の左は i ÷ 1000、右はその符号を変えた値)。
fn stereo_source() -> Vec<f32> {
    (0..1000)
        .flat_map(|i| [i as f32 / 1000.0, -(i as f32 / 1000.0)])
        .collect()
}

/// (出力の始まり, 長さ, 元音源の始まり) の列。
type Parts = [(u64, u64, u64)];

const FORWARD: [(u64, u64, u64); 3] = [(0, 300, 0), (300, 400, 200), (700, 300, 700)];
const BACKWARD: [(u64, u64, u64); 3] = [(0, 300, 0), (300, 400, 400), (700, 300, 700)];
const JUMPING: [(u64, u64, u64); 2] = [(0, 500, 0), (500, 500, 600)];
const OVERLAPPING: [(u64, u64, u64); 2] = [(0, 500, 0), (500, 500, 250)];

/// 列 `parts` のトラックを 48 kHz で鳴らした、`frames` フレームのインターリーブの出力 (左右の 2 チャンネル)。
fn play_parts(
    samples: Vec<f32>,
    channels: u16,
    parts: &Parts,
    mix: TrackMix,
    frames: usize,
    callback: usize,
) -> Vec<f32> {
    let track = with_mix(shifted_track(1, samples, channels, 48000, parts), mix);
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(0);
    read_in_callbacks_of(&mut rig, frames, callback)
}

#[test]
fn shifted_sources_play_the_shifted_samples() {
    for (name, parts) in [
        ("forward", &FORWARD[..]),
        ("backward", &BACKWARD[..]),
        ("jumping", &JUMPING[..]),
        ("overlapping", &OVERLAPPING[..]),
    ] {
        // モノラル。 列の終わりの後ろ (1000 から 1100) は 0.0。
        let mut expected = shifted_frames(&mono_source(), 1, parts);
        expected.resize(1100, 0.0);
        // ステレオ (左右を取り違えない)。
        let mut expected_stereo = shifted_frames(&stereo_source(), 2, parts);
        expected_stereo.resize(2200, 0.0);
        // 1 回のコールバックの大きさを変えても同じ。 299・300・699・700 などの要素の境を、コールバックの境にもする。
        for callback in [1, 7, 299, 300, 1100] {
            let out = play_parts(mono_source(), 1, parts, TrackMix::UNITY, 1100, callback);
            assert_eq!(bits(&left(&out)), bits(&expected), "{name} mono {callback}");
            assert_eq!(
                bits(&right(&out)),
                bits(&expected),
                "{name} mono {callback}"
            );
            let out = play_parts(stereo_source(), 2, parts, TrackMix::UNITY, 1100, callback);
            let (lefts, rights): (Vec<f32>, Vec<f32>) = expected_stereo
                .chunks(2)
                .map(|frame| (frame[0], frame[1]))
                .unzip();
            assert_eq!(bits(&left(&out)), bits(&lefts), "{name} stereo {callback}");
            assert_eq!(
                bits(&right(&out)),
                bits(&rights),
                "{name} stereo {callback}"
            );
        }
    }
}

#[test]
fn shifted_sources_differ_from_unshifted_ones() {
    // 前へのずれと後ろへのずれは、要素 `[300,700)` の音が違う (元音源時刻の 200 と 400 から)。 対照として、
    // 出力時刻 300 の音が元音源時刻 200 の音 (0.2) と 400 の音 (0.4) になることを、literal で確かめる。
    let forward = play_parts(mono_source(), 1, &FORWARD, TrackMix::UNITY, 1000, 1000);
    let backward = play_parts(mono_source(), 1, &BACKWARD, TrackMix::UNITY, 1000, 1000);
    assert_eq!(left(&forward)[299], 0.299);
    assert_eq!(left(&forward)[300], 0.2);
    assert_eq!(left(&forward)[699], 0.599);
    assert_eq!(left(&forward)[700], 0.7);
    assert_eq!(left(&backward)[299], 0.299);
    assert_eq!(left(&backward)[300], 0.4);
    assert_eq!(left(&backward)[699], 0.799);
    assert_eq!(left(&backward)[700], 0.7);
}

#[test]
fn source_beyond_the_end_reads_silence() {
    // 飛ぶ列の最後の 100 フレーム (出力時刻 900 から 1000) は、元音源時刻 1000 から 1100 で音源の外。
    for callback in [1, 100, 1100] {
        let out = play_parts(mono_source(), 1, &JUMPING, TrackMix::UNITY, 1100, callback);
        let lefts = left(&out);
        // 音源の中を読む部分 (出力時刻 500 から 900。 元音源時刻 600 から 1000)。
        assert_eq!(lefts[500], 0.6, "callback {callback}");
        assert_eq!(lefts[899], 0.999, "callback {callback}");
        // 音源の外を読む部分と、列の終わりの後ろは 0.0。
        assert!(
            lefts[900..]
                .iter()
                .all(|value| value.to_bits() == 0.0_f32.to_bits()),
            "callback {callback}"
        );
    }
    // ステレオでも、音源の外は左右とも 0.0 で、panic しない。
    let out = play_parts(stereo_source(), 2, &JUMPING, TrackMix::UNITY, 1100, 300);
    assert_eq!(left(&out)[899], 0.999);
    assert_eq!(right(&out)[899], -0.999);
    assert!(
        left(&out)[900..]
            .iter()
            .all(|value| value.to_bits() == 0.0_f32.to_bits())
    );
    assert!(
        right(&out)[900..]
            .iter()
            .all(|value| value.to_bits() == 0.0_f32.to_bits())
    );
}

/// 出力時刻 `t` (開始位置補正の前) のフェードの係数。 フェードイン 50・フェードアウト 50 (トラックは 1000 フレーム)。
fn fade_factor_of(t: usize) -> f32 {
    let mut factor = 1.0_f32;
    if t < 50 {
        factor *= (t as f64 / 50.0) as f32;
    }
    if t >= 950 {
        factor *= ((999 - t) as f64 / 50.0) as f32;
    }
    factor
}

#[test]
fn the_fade_factor_of_the_expectation_matches_literals() {
    // 期待値を作る `fade_factor_of` 自体を、手で計算した値で確かめる (フェード 50)。
    assert_eq!(fade_factor_of(0), 0.0);
    assert_eq!(fade_factor_of(25), 0.5);
    assert_eq!(fade_factor_of(49), 0.98);
    assert_eq!(fade_factor_of(50), 1.0);
    assert_eq!(fade_factor_of(949), 1.0);
    assert_eq!(fade_factor_of(950), 0.98);
    assert_eq!(fade_factor_of(974), 0.5);
    assert_eq!(fade_factor_of(999), 0.0);
}

/// 列 `parts` に、フェード 50/50 と開始位置補正 `offset` を合わせた出力が、「ずらしたサンプル t × 出力時刻 t (補正の前) の
/// フェードの係数」を出力時刻 `offset + t` に置いたものと同じか。
fn assert_offset_and_fades_apply_to_output_time(parts: &Parts, offset: i64) {
    let shifted = shifted_frames(&mono_source(), 1, parts);
    // 補正の前 (出力時刻が負) と、補正の後ろ (t が 1000 以上) は 0.0。
    let expected: Vec<f32> = (0..1200_i64)
        .map(|output| {
            let t = output - offset;
            if (0..1000).contains(&t) {
                shifted[t as usize] * fade_factor_of(t as usize)
            } else {
                0.0
            }
        })
        .collect();
    let mix = mix_with(50, 50, offset);
    for callback in [1, 64, 1200] {
        let out = play_parts(mono_source(), 1, parts, mix, 1200, callback);
        assert_eq!(
            bits_ignoring_the_sign_of_zero(&left(&out)),
            bits_ignoring_the_sign_of_zero(&expected),
            "{parts:?}, offset {offset}, callback {callback}"
        );
    }
}

#[test]
fn offset_and_fades_apply_to_output_time() {
    // t の 0・49・50・949・950・999 はフェードの境で、要素の境 (300、700) と重ならない。
    for offset in [-100_i64, 100] {
        assert_offset_and_fades_apply_to_output_time(&FORWARD, offset);
    }
}

#[test]
fn fades_follow_output_time_for_elements_shifted_at_the_fades() {
    // フェードの区間 [0, 50) と [950, 1000) が、ずれのある要素 (元音源 200 から、元音源 0 から) に掛かる。
    // フェードを元音源時刻で数えると、係数がずれる。
    const SHIFTED_AT_THE_FADES: [(u64, u64, u64); 3] =
        [(0, 100, 200), (100, 800, 100), (900, 100, 0)];
    for offset in [-100_i64, 100] {
        assert_offset_and_fades_apply_to_output_time(&SHIFTED_AT_THE_FADES, offset);
    }
}

#[test]
fn empty_source_keeps_its_format() {
    // フレーム数 0 の音源 (ステレオ、44.1 kHz) の列は、長さ 0 の要素を 1 つ持ち、サンプルレートとチャンネル数を返す。
    let segments = whole_segments(Vec::new(), 2, 44100);
    assert_eq!(segments.len(), 1);
    let track = TrackPlayback {
        track: TrackId(1),
        segments,
        input_version: 0,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    };
    assert_eq!(track.sample_rate(), 44100);
    assert_eq!(track.channels(), 2);
    assert_eq!(track.frames(), FrameCount(0));
    // 何も鳴らさない (確保も panic もしない)。
    let mut rig = Rig::new(44100, vec![track]);
    rig.play(0);
    let out = rig.read(64);
    assert!(out.iter().all(|value| value.to_bits() == 0.0_f32.to_bits()));
}
