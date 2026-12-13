//! リサンプラーの出力を、ビット単位で記録したハッシュと比べるテスト。
//!
//! リサンプラーの本体を vox-dsp へ移す前 (f045 の Task 1) の実装で得たハッシュを literal で持ち、移した
//! 後の実装が同じ出力 (ビット単位) を作ることを確かめる。 ハッシュは FNV-1a 64 を、出力の各サンプルの
//! `f32::to_bits()` (little-endian の 4 バイト) に順に当てた値。
//!
//! ハッシュは rubato・rustfft の版と、CPU の SIMD の経路 (実行時に選ばれる) に依存する。 依存を更新したとき
//! と、別の CPU で合わないときは、更新前の実装で取り直す (一時的に `run` の結果を表の形で出力して、`GOLDEN`
//! を置き換える)。

use vox_model::{FrameCount, FrameOffset};

use super::*;
use crate::snapshot::{TrackInput, TrackMix, scale_rounded};
use crate::test_support::whole_segments;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// 入力の信号のフレーム数 (トラックのレートごと)。 最大のレートの比 48 でも、手順の出力 (7120 フレーム) に
/// 要る入力が収まる大きさ。
const SIGNAL_FRAMES: usize = 400_000;

/// 記録したハッシュの表: (トラックのレート, 出力のレート, チャンネル数, ハッシュ)。
/// よく使われる 14 レートの同じレートを除く 182 組 (ステレオ)、固定比と sinc 補間の境界の 4 組 (ステレオ)、
/// 遅延が出力のブロックより長い sinc 補間の 1 組 (ステレオ)、モノラルの 2 組。
const GOLDEN: [(u32, u32, u16, u64); 189] = [
    (8000, 11025, 2, 0xd976651bb51f5404),
    (8000, 16000, 2, 0xd1ed2559903c853a),
    (8000, 22050, 2, 0x9fa512609788afff),
    (8000, 24000, 2, 0x9347bc1d499f276f),
    (8000, 32000, 2, 0x84bf3b6846aa6d20),
    (8000, 44100, 2, 0xe895b513d92d8d71),
    (8000, 48000, 2, 0x8837fdb0620ab02b),
    (8000, 88200, 2, 0x366d4b4a321b23ba),
    (8000, 96000, 2, 0xf16baa03a8922917),
    (8000, 176400, 2, 0x5f0e90d434e2021a),
    (8000, 192000, 2, 0x4ceac9e565ab6dab),
    (8000, 352800, 2, 0x3f87a28665443d90),
    (8000, 384000, 2, 0x4d172c9ccd893c9e),
    (11025, 8000, 2, 0xbe6ea65032f05aac),
    (11025, 16000, 2, 0x92bd2be59356b56b),
    (11025, 22050, 2, 0xbac101337f33c148),
    (11025, 24000, 2, 0xb044f287413f3e0e),
    (11025, 32000, 2, 0xbd3ba6d2ab724041),
    (11025, 44100, 2, 0x5d9e4ce4dd4f9b23),
    (11025, 48000, 2, 0xc0aa5e3770095352),
    (11025, 88200, 2, 0xf8e56f07744cfc17),
    (11025, 96000, 2, 0xf54975fee43d0108),
    (11025, 176400, 2, 0x53f6b070beda4e08),
    (11025, 192000, 2, 0x626ca3b3d812897e),
    (11025, 352800, 2, 0x4e30ab24f626c3ba),
    (11025, 384000, 2, 0xfcca7025dc22ac2d),
    (16000, 8000, 2, 0x2ecfa1fe53314173),
    (16000, 11025, 2, 0x9ddc905e3d2ad109),
    (16000, 22050, 2, 0x7dcd69422b670d0f),
    (16000, 24000, 2, 0x4828254ddbd9556c),
    (16000, 32000, 2, 0x34d7a73cf3057293),
    (16000, 44100, 2, 0x3ac764276940011b),
    (16000, 48000, 2, 0xeb3f64cefb01ba0f),
    (16000, 88200, 2, 0xeb305de1af2a88d6),
    (16000, 96000, 2, 0xcf1bda16e5884db7),
    (16000, 176400, 2, 0xc1a14da6dc64e624),
    (16000, 192000, 2, 0x4bbe9a620fe16133),
    (16000, 352800, 2, 0xdbdf7c05d6a628a1),
    (16000, 384000, 2, 0x0184c75516836ed8),
    (22050, 8000, 2, 0x6a3843884aaea263),
    (22050, 11025, 2, 0x123a9ac72ecae549),
    (22050, 16000, 2, 0x4e1f9101a41a3f4e),
    (22050, 24000, 2, 0x7e041c08bc978292),
    (22050, 32000, 2, 0x4c17b25d18c14510),
    (22050, 44100, 2, 0x1c5d672d2ae889c9),
    (22050, 48000, 2, 0x0aa5ce3469b040ae),
    (22050, 88200, 2, 0x83857709db65c767),
    (22050, 96000, 2, 0x319a6f9c9cc04c5b),
    (22050, 176400, 2, 0x27933cdb66d9f109),
    (22050, 192000, 2, 0x88908d5ad0eb85d6),
    (22050, 352800, 2, 0x8393fd141021ebaf),
    (22050, 384000, 2, 0x8fb0de21662985e1),
    (24000, 8000, 2, 0xd41fa243c6ba2027),
    (24000, 11025, 2, 0xedf8490e4f8285ef),
    (24000, 16000, 2, 0x728a507261130528),
    (24000, 22050, 2, 0x2b007dda362c5b30),
    (24000, 32000, 2, 0xd1ed9319c4e3ed92),
    (24000, 44100, 2, 0x4ef86fc5f838b86b),
    (24000, 48000, 2, 0xb1c793851bb020dd),
    (24000, 88200, 2, 0xe1a898fdf03c2afa),
    (24000, 96000, 2, 0x4bf8ba2750a9d30f),
    (24000, 176400, 2, 0x104c86243ca3118d),
    (24000, 192000, 2, 0x4ab3f6fad1e55146),
    (24000, 352800, 2, 0xae7aa7604deac8b3),
    (24000, 384000, 2, 0x3888d65510d2f293),
    (32000, 8000, 2, 0xcb4c5707a7c8a88d),
    (32000, 11025, 2, 0xa6f833786af0b7dd),
    (32000, 16000, 2, 0x499b4c0831377a4f),
    (32000, 22050, 2, 0xcc915e2e3b0fcadb),
    (32000, 24000, 2, 0x13cd79d82c7c83c5),
    (32000, 44100, 2, 0x083b28d3ca29eb5f),
    (32000, 48000, 2, 0xf5d7d35819c740a6),
    (32000, 88200, 2, 0x15cb086842da7849),
    (32000, 96000, 2, 0xaabd1d284b268621),
    (32000, 176400, 2, 0x1c7ed0e7d3264689),
    (32000, 192000, 2, 0x966157e8ea3d3659),
    (32000, 352800, 2, 0xf1f8d821e5020ca5),
    (32000, 384000, 2, 0x613bb439e4c62420),
    (44100, 8000, 2, 0x534349f440ec02ce),
    (44100, 11025, 2, 0xf583eefe56e09d2a),
    (44100, 16000, 2, 0x2bcefad3dbc0453f),
    (44100, 22050, 2, 0x852a349046bbc3e6),
    (44100, 24000, 2, 0x201affa6c5a3c1af),
    (44100, 32000, 2, 0x477f629a6b624fc4),
    (44100, 48000, 2, 0x8803abea0ad1a640),
    (44100, 88200, 2, 0x6f243587d61e1b04),
    (44100, 96000, 2, 0x55ea322c5fa90cf3),
    (44100, 176400, 2, 0xc26223d53b22dbb9),
    (44100, 192000, 2, 0x57795a707d57ba54),
    (44100, 352800, 2, 0x8f69beedaac282b0),
    (44100, 384000, 2, 0x1e5082f88a972408),
    (48000, 8000, 2, 0x132ccf66dea525b5),
    (48000, 11025, 2, 0xc4dc437183b6c205),
    (48000, 16000, 2, 0xe1951f20deba80fb),
    (48000, 22050, 2, 0x952645f8e4f6bccf),
    (48000, 24000, 2, 0x017380d3ed91be45),
    (48000, 32000, 2, 0xe6a5d763e7c81f90),
    (48000, 44100, 2, 0x05bb399337e229d4),
    (48000, 88200, 2, 0xab99d4ac9cb00382),
    (48000, 96000, 2, 0xd012e2ca175e0ebb),
    (48000, 176400, 2, 0x0c486270815490e8),
    (48000, 192000, 2, 0x8f21e95d6a5fd952),
    (48000, 352800, 2, 0x19ee2282206a4fec),
    (48000, 384000, 2, 0x7e4271e485ce998f),
    (88200, 8000, 2, 0xd8f6ce76ad87131b),
    (88200, 11025, 2, 0x584c42817e366f9e),
    (88200, 16000, 2, 0x68141b4283e55188),
    (88200, 22050, 2, 0xc70460ce7a7e4a8c),
    (88200, 24000, 2, 0xe3f64be5863aca3f),
    (88200, 32000, 2, 0x4b2ffb5e79453b5d),
    (88200, 44100, 2, 0xc6555a084ee34764),
    (88200, 48000, 2, 0x170ab8c1f34551be),
    (88200, 96000, 2, 0x4e803088cae957a1),
    (88200, 176400, 2, 0xc2673ea81d715417),
    (88200, 192000, 2, 0x939e1b844d0a3ce5),
    (88200, 352800, 2, 0xab7730961d630468),
    (88200, 384000, 2, 0xc7fd0a9c1e083ade),
    (96000, 8000, 2, 0xf57b28e5e3e451f2),
    (96000, 11025, 2, 0xde927bb2eb45ec30),
    (96000, 16000, 2, 0x4f8d914c474b4684),
    (96000, 22050, 2, 0x50591fd899121b63),
    (96000, 24000, 2, 0x07c5d0cfad861ee3),
    (96000, 32000, 2, 0x88759ac2ebf1c160),
    (96000, 44100, 2, 0x44f38a3998c6f971),
    (96000, 48000, 2, 0x9d99fc0c90d9f79b),
    (96000, 88200, 2, 0x0ddca79d9d655619),
    (96000, 176400, 2, 0x09a81b95ffb6c22d),
    (96000, 192000, 2, 0xf1ac4232100227e4),
    (96000, 352800, 2, 0x71762319d41019b9),
    (96000, 384000, 2, 0xc496e0398cdbc6ca),
    (176400, 8000, 2, 0x6bcfccd17c7d74ee),
    (176400, 11025, 2, 0x618f333d50f852d9),
    (176400, 16000, 2, 0x41f8c786b96c3c57),
    (176400, 22050, 2, 0x1e9d585659a2e071),
    (176400, 24000, 2, 0xde4287801f3c46d1),
    (176400, 32000, 2, 0xb0aa5c3bb0084e68),
    (176400, 44100, 2, 0xe517de6e0b3ec60d),
    (176400, 48000, 2, 0x651a0a40dd497a7a),
    (176400, 88200, 2, 0x938d6fa00f2a9106),
    (176400, 96000, 2, 0xc877269d5ad6f310),
    (176400, 192000, 2, 0xfece2de7ef827471),
    (176400, 352800, 2, 0xb9ee4e4961338408),
    (176400, 384000, 2, 0x1bbcf9187ac2ca47),
    (192000, 8000, 2, 0xd108aafb0580c842),
    (192000, 11025, 2, 0xf5237a09f3d6ef23),
    (192000, 16000, 2, 0x0e80ea91d02cbcfb),
    (192000, 22050, 2, 0x2da43e48bd27c277),
    (192000, 24000, 2, 0xb4a94987383bdeb4),
    (192000, 32000, 2, 0x36bc9669bf3e08b6),
    (192000, 44100, 2, 0xd9b9219f9330ec4e),
    (192000, 48000, 2, 0x9ac56c28db399ce5),
    (192000, 88200, 2, 0x5a935654ed080cfa),
    (192000, 96000, 2, 0x69525dcfa7c69f24),
    (192000, 176400, 2, 0x1f081107f36479b0),
    (192000, 352800, 2, 0x8181df028a283930),
    (192000, 384000, 2, 0x7ac99d06d2b374f7),
    (352800, 8000, 2, 0x0e493a7b7e8c6d89),
    (352800, 11025, 2, 0x9a29dc84f4c82bcb),
    (352800, 16000, 2, 0xff4a2069684373d6),
    (352800, 22050, 2, 0x1378c886190c48d3),
    (352800, 24000, 2, 0x4d03938d98181471),
    (352800, 32000, 2, 0x6d20e2848a57352b),
    (352800, 44100, 2, 0xee312fbc5cfda7e8),
    (352800, 48000, 2, 0x0845b3b2ee69d6dd),
    (352800, 88200, 2, 0x7281832e6ea7917c),
    (352800, 96000, 2, 0xc478f585156f9bdd),
    (352800, 176400, 2, 0x25cf51f4a22683f0),
    (352800, 192000, 2, 0xf47db74a12c9d140),
    (352800, 384000, 2, 0x3976507e1d3a0ba8),
    (384000, 8000, 2, 0x464f087156622432),
    (384000, 11025, 2, 0x8237b7f0307b002a),
    (384000, 16000, 2, 0x442dc8e9db497f32),
    (384000, 22050, 2, 0xe3f7aa1726cac71c),
    (384000, 24000, 2, 0x10744a24e11a3e9b),
    (384000, 32000, 2, 0x7a053516a0a407cf),
    (384000, 44100, 2, 0x158acbdce4c423f5),
    (384000, 48000, 2, 0x0c2b251037b5e58d),
    (384000, 88200, 2, 0x61fb300b6c59f795),
    (384000, 96000, 2, 0x34682e05b38b502a),
    (384000, 176400, 2, 0x24a239352107e2bf),
    (384000, 192000, 2, 0xf3d08b08ff413614),
    (384000, 352800, 2, 0x05f177e8e2727ece),
    (263_509, 8000, 2, 0x953092974be6a5f4),
    (263_511, 8000, 2, 0x17d4e9c28adbf98e),
    (383_999, 8000, 2, 0x515f0fc3ed13950f),
    (383_999, 8001, 2, 0xa547dda22d7039b5),
    (263_511, 10_900, 2, 0x0788e5d00ae3d49e),
    (44100, 48000, 1, 0x27974f0efa31d1a1),
    (383_999, 8000, 1, 0xc9cff81aaaced3f7),
];

fn fnv_update(hash: &mut u64, samples: &[f32]) {
    for sample in samples {
        for byte in sample.to_bits().to_le_bytes() {
            *hash ^= u64::from(byte);
            *hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
}

/// トラックのレート `track_rate` の 400000 フレームの信号 (インターリーブ)。
/// 左は 440 Hz の正弦波、右は 660 Hz の正弦波と 97 Hz の余弦波の和。 モノラルは左だけ。
fn signal(track_rate: u32, channels: u16) -> Vec<f32> {
    let rate = f64::from(track_rate);
    let tau = std::f64::consts::TAU;
    let mut samples = Vec::with_capacity(SIGNAL_FRAMES * usize::from(channels));
    for n in 0..SIGNAL_FRAMES {
        let t = n as f64 / rate;
        samples.push((0.5 * (tau * 440.0 * t).sin()) as f32);
        if channels == 2 {
            samples.push((0.25 * (tau * 660.0 * t).sin() + 0.1 * (tau * 97.0 * t).cos()) as f32);
        }
    }
    samples
}

fn render(resampler: &mut Resampler, input: &TrackInput<'_>, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0_f32; frames * 2];
    resampler
        .render_add(input, frames, &mut out)
        .expect("the input fits the input buffer");
    out
}

/// 1 組の手順を実行して、(ハッシュ, 使い始め直したリサンプラーの出力, 作り直したリサンプラーの出力) を返す。
/// ハッシュには、最初の 3 回の出力と使い始め直した後の出力を入れる (作り直した方は入れない)。
fn run(track_rate: u32, output_rate: u32, channels: u16) -> (u64, Vec<f32>, Vec<f32>) {
    let samples = signal(track_rate, channels);
    let mix = TrackMix::new(
        -6.0,
        0.25,
        true,
        FrameCount(100),
        FrameCount(5000),
        FrameOffset(30),
    );
    let segments = whole_segments(samples, channels, track_rate);
    let input = TrackInput::new(&segments, usize::from(channels), mix);
    let mut hash = FNV_OFFSET_BASIS;

    let mut resampler = Resampler::new(track_rate, output_rate, channels);
    resampler.start(0, 0);
    let mut first_outputs = Vec::new();
    for frames in [1, 1023, 4096] {
        let out = render(&mut resampler, &input, frames);
        fnv_update(&mut hash, &out);
        first_outputs.extend_from_slice(&out);
    }

    // シークの後: 予備のない使い始め直しと、作り直したリサンプラー (予備への入れ替えと同じ) を比べる。
    // シークの先は、トラックの時間で 2000 フレーム目 (開始位置補正とフェードインの後ろ) に当たる出力のフレーム。
    let seek = scale_rounded(2000, output_rate, track_rate);
    let source = scale_rounded(seek, track_rate, output_rate);
    resampler.start(seek, source);
    let restart = render(&mut resampler, &input, 2000);
    fnv_update(&mut hash, &restart);

    let mut fresh_resampler = Resampler::new(track_rate, output_rate, channels);
    fresh_resampler.start(seek, source);
    let fresh = render(&mut fresh_resampler, &input, 2000);

    // 出力がすべて 0.0 だと、ハッシュがリサンプラーの処理を確かめない。
    let has_signal = |samples: &[f32]| samples.iter().any(|sample| *sample != 0.0);
    assert!(
        has_signal(&first_outputs),
        "{track_rate} -> {output_rate}, {channels} ch: the first outputs are all 0.0"
    );
    assert!(
        has_signal(&restart),
        "{track_rate} -> {output_rate}, {channels} ch: the output after the seek is all 0.0"
    );

    (hash, restart, fresh)
}

// 189 組の `run` を 1 回ずつで済ませるため、ハッシュとシークの比較を 1 つのテストで行う。
#[test]
fn output_bits_match_the_recorded_hashes_and_a_fresh_resampler_matches_a_restarted_one() {
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    for &(tr, or, channels, expected) in GOLDEN.iter() {
        let (hash, restart, fresh) = run(tr, or, channels);
        assert_eq!(hash, expected, "{tr} -> {or}, {channels} ch");
        assert_eq!(bits(&restart), bits(&fresh), "{tr} -> {or}, {channels} ch");
    }
}

#[test]
fn the_golden_table_covers_189_pairs_with_the_boundary_pairs() {
    assert_eq!(GOLDEN.len(), 189);
    for pair in [
        (263_509, 8000, 2),
        (263_511, 8000, 2),
        (383_999, 8000, 2),
        (383_999, 8001, 2),
        (263_511, 10_900, 2),
        (44100, 48000, 1),
        (383_999, 8000, 1),
    ] {
        assert!(
            GOLDEN.iter().any(|&(a, b, c, _)| (a, b, c) == pair),
            "{pair:?}"
        );
    }
}
