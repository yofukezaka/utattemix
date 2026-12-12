//! リサンプラーの出力を、ビット単位で記録したハッシュと比べるテスト。
//!
//! リサンプラーの本体を vox-dsp へ移す前 (f045 の Task 1) の実装で得たハッシュを literal で持ち、移した
//! 後の実装が同じ出力 (ビット単位) を作ることを確かめる。 ハッシュは FNV-1a 64 を、出力の各サンプルの
//! `f32::to_bits()` (little-endian の 4 バイト) に順に当てた値。

use vox_model::{FrameCount, FrameOffset};

use super::*;
use crate::snapshot::{TrackInput, TrackMix, scale_rounded};

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// 入力の信号のフレーム数 (トラックのレートごと)。 最大のレートの比 48 でも、手順の出力 (7120 フレーム) に
/// 要る入力が収まる大きさ。
const SIGNAL_FRAMES: usize = 400_000;

/// 記録したハッシュの表: (トラックのレート, 出力のレート, チャンネル数, ハッシュ)。
/// よく使われる 14 レートの同じレートを除く 182 組 (ステレオ)、固定比と sinc 補間の境界の 4 組 (ステレオ)、
/// モノラルの 2 組。
const GOLDEN: [(u32, u32, u16, u64); 188] = [
    (8000, 11025, 2, 0x149f566cf1c9f6cc),
    (8000, 16000, 2, 0xbca62c733e1f8878),
    (8000, 22050, 2, 0xe5c746edbe5b6bde),
    (8000, 24000, 2, 0x2f6f6e5e0a2d6a9d),
    (8000, 32000, 2, 0x1eee9b0e6c6cdc24),
    (8000, 44100, 2, 0x7456961870b62c29),
    (8000, 48000, 2, 0x55a6ee97965a9507),
    (8000, 88200, 2, 0x8b40c0985ea9fa56),
    (8000, 96000, 2, 0x71d3c23624a83dd8),
    (8000, 176400, 2, 0xe837caed52908d2a),
    (8000, 192000, 2, 0x2e606212f19469b1),
    (8000, 352800, 2, 0x5461f4e0e6eb4525),
    (8000, 384000, 2, 0x5461f4e0e6eb4525),
    (11025, 8000, 2, 0x7e2936e2d8824643),
    (11025, 16000, 2, 0x63dd70804b2063dc),
    (11025, 22050, 2, 0x481c1a9bd6a476be),
    (11025, 24000, 2, 0x391d92495c24b645),
    (11025, 32000, 2, 0x2ddb921d0d98e151),
    (11025, 44100, 2, 0xbe0afb86ef13114b),
    (11025, 48000, 2, 0xfd91ef903b00da9e),
    (11025, 88200, 2, 0x80669406eb3a7dac),
    (11025, 96000, 2, 0xd4ab6f86f1a0a35b),
    (11025, 176400, 2, 0x053e467859b4e9e7),
    (11025, 192000, 2, 0x647e893a65be03bf),
    (11025, 352800, 2, 0xf9a3e3acd5e3c5a5),
    (11025, 384000, 2, 0x5461f4e0e6eb4525),
    (16000, 8000, 2, 0xbb8550ad10fccb5b),
    (16000, 11025, 2, 0x97e007eef55e1cd1),
    (16000, 22050, 2, 0x87f1434563ad24ba),
    (16000, 24000, 2, 0xd5dc60964298f03c),
    (16000, 32000, 2, 0x331f8fa4f18594e5),
    (16000, 44100, 2, 0x9090afddc0415856),
    (16000, 48000, 2, 0xadef7d0774bd3a47),
    (16000, 88200, 2, 0x198fa6a1f5e9592f),
    (16000, 96000, 2, 0xfb3bf2a0f05b0d1d),
    (16000, 176400, 2, 0x4a518bc3ab0c3731),
    (16000, 192000, 2, 0xf4d8db6048735964),
    (16000, 352800, 2, 0xc37865dfe3f81de0),
    (16000, 384000, 2, 0x03259979a13e03f3),
    (22050, 8000, 2, 0x83790462a69a1fb2),
    (22050, 11025, 2, 0xc190313820e6b3ba),
    (22050, 16000, 2, 0x44a9099db9e8f1cd),
    (22050, 24000, 2, 0x2286fbcb40a0b5ff),
    (22050, 32000, 2, 0xcec0587efd2dc071),
    (22050, 44100, 2, 0xa147f1964e56462f),
    (22050, 48000, 2, 0xc2517170b83bf6c8),
    (22050, 88200, 2, 0x2d12489d44d9cbf5),
    (22050, 96000, 2, 0x78b943cc8d5126fb),
    (22050, 176400, 2, 0xca283a3fb7ac328d),
    (22050, 192000, 2, 0xb7829a3c0764dbdd),
    (22050, 352800, 2, 0x631af88e9d8a196f),
    (22050, 384000, 2, 0xab58fe54fd039fa2),
    (24000, 8000, 2, 0xad0754598b8e925b),
    (24000, 11025, 2, 0xc39fd1b0806d9d01),
    (24000, 16000, 2, 0x8787a2cf9c729d01),
    (24000, 22050, 2, 0xb4e1981f38103cd1),
    (24000, 32000, 2, 0x1fac94f3f9799693),
    (24000, 44100, 2, 0xb5d00a124d71f7f9),
    (24000, 48000, 2, 0xe8804dc4b1b063e0),
    (24000, 88200, 2, 0x0465f7da3d3e19fd),
    (24000, 96000, 2, 0xfb203c7b1100b67b),
    (24000, 176400, 2, 0xd4271337bcc69851),
    (24000, 192000, 2, 0xd5a3ea3e482d4ad5),
    (24000, 352800, 2, 0xa7616cb63a4c38f3),
    (24000, 384000, 2, 0xe5c67e0f8a9f2f25),
    (32000, 8000, 2, 0x43c18cb59a59cbc1),
    (32000, 11025, 2, 0xe9300261bbf315c4),
    (32000, 16000, 2, 0x90df9a6c7a4e3a71),
    (32000, 22050, 2, 0xcaa83cadd4baf1f1),
    (32000, 24000, 2, 0xd2ff34116ec2889b),
    (32000, 44100, 2, 0xeaad49fa878d28f6),
    (32000, 48000, 2, 0x16b16afc3df62074),
    (32000, 88200, 2, 0x445dd283ede2412f),
    (32000, 96000, 2, 0xe07878492a1ad10f),
    (32000, 176400, 2, 0x96037029a38f8fdd),
    (32000, 192000, 2, 0x0ee27fb275bdf0bf),
    (32000, 352800, 2, 0x25505d4b2f2dd386),
    (32000, 384000, 2, 0xc2a556312e1a3719),
    (44100, 8000, 2, 0x151d3549ec71a7e6),
    (44100, 11025, 2, 0xe030cb356b889f64),
    (44100, 16000, 2, 0xf522052659e5eff1),
    (44100, 22050, 2, 0x61e34f41b0d96c05),
    (44100, 24000, 2, 0x67c69e8d0b12fb5c),
    (44100, 32000, 2, 0xe4d3cce65a7a4bba),
    (44100, 48000, 2, 0xcc12529b1413a9c0),
    (44100, 88200, 2, 0x21412c68207127f1),
    (44100, 96000, 2, 0x7961edf3b5419984),
    (44100, 176400, 2, 0x7bb824711655b173),
    (44100, 192000, 2, 0xe188c8dd7f9246c3),
    (44100, 352800, 2, 0xe65b7257b2518dec),
    (44100, 384000, 2, 0x2f63cebbbf3eebdb),
    (48000, 8000, 2, 0x64f55b59ea5ade52),
    (48000, 11025, 2, 0x126d17702cb73f6e),
    (48000, 16000, 2, 0x818f16a75b6089fe),
    (48000, 22050, 2, 0x8b9e32fc69644c42),
    (48000, 24000, 2, 0x89a29e053cbb980b),
    (48000, 32000, 2, 0xe922b916b31672be),
    (48000, 44100, 2, 0xa77364d8f7ead250),
    (48000, 88200, 2, 0xdafb19565bb538b2),
    (48000, 96000, 2, 0x589d9e95ef14959b),
    (48000, 176400, 2, 0x27e1735fb8340eb3),
    (48000, 192000, 2, 0x114be0e528ca40ff),
    (48000, 352800, 2, 0x6f9e2cc65d152be5),
    (48000, 384000, 2, 0xebb5ceb65c14be82),
    (88200, 8000, 2, 0xe98e7b7351e3a8b8),
    (88200, 11025, 2, 0xd83d4724064e0afe),
    (88200, 16000, 2, 0x0c99652e4f8f9e39),
    (88200, 22050, 2, 0x70c2b52cbbe2da10),
    (88200, 24000, 2, 0x00d566204e9d69b0),
    (88200, 32000, 2, 0xad9309747ad9571e),
    (88200, 44100, 2, 0x16d40ca169470c63),
    (88200, 48000, 2, 0xaa3cd21d7527dc06),
    (88200, 96000, 2, 0x559f40824cf6ff93),
    (88200, 176400, 2, 0x5a60cdfae52a6b5c),
    (88200, 192000, 2, 0x6dbdbec3ccc11771),
    (88200, 352800, 2, 0xd8c79f335789cf08),
    (88200, 384000, 2, 0xccf628e7ef45885e),
    (96000, 8000, 2, 0x202e54323f492bf0),
    (96000, 11025, 2, 0x0c9d3761dabda908),
    (96000, 16000, 2, 0x826bf0b3f2bc62ce),
    (96000, 22050, 2, 0xba8dce6d544a94f5),
    (96000, 24000, 2, 0x842878cf41ab6aea),
    (96000, 32000, 2, 0xd8893bfd7822bdc8),
    (96000, 44100, 2, 0xd353c4fffa5a4358),
    (96000, 48000, 2, 0x7b1cd8b7e4a343fd),
    (96000, 88200, 2, 0xb3e28cb245100a10),
    (96000, 176400, 2, 0x6a2084a089fbb169),
    (96000, 192000, 2, 0x958cef70cf9dcfac),
    (96000, 352800, 2, 0x5fb03d2bec15f5f5),
    (96000, 384000, 2, 0xc53858d11b1ce070),
    (176400, 8000, 2, 0x98c89c6e738e1461),
    (176400, 11025, 2, 0x1a581aad6b4d7d62),
    (176400, 16000, 2, 0x01c0186b7705ab5b),
    (176400, 22050, 2, 0xa5198a7dc54101dd),
    (176400, 24000, 2, 0xea93c1b66e8c4f70),
    (176400, 32000, 2, 0x72c4d51e00f6712d),
    (176400, 44100, 2, 0xbf4ded8740890a35),
    (176400, 48000, 2, 0x76770c403047c00f),
    (176400, 88200, 2, 0xcd593510700cdb4a),
    (176400, 96000, 2, 0x653d4b9c1531c75c),
    (176400, 192000, 2, 0x29671c242aea00cb),
    (176400, 352800, 2, 0x517bd51d7960ab7a),
    (176400, 384000, 2, 0x8657b0af3208a9c3),
    (192000, 8000, 2, 0xefd96a091acc8e37),
    (192000, 11025, 2, 0x686ad336572ec4e1),
    (192000, 16000, 2, 0xb52a4e480e2f1871),
    (192000, 22050, 2, 0x4d6e094b41e9ed94),
    (192000, 24000, 2, 0x43a689ae0a203a2f),
    (192000, 32000, 2, 0xd9391a9fb0bd0259),
    (192000, 44100, 2, 0x29b35e4225239289),
    (192000, 48000, 2, 0x18971c2536af7ea1),
    (192000, 88200, 2, 0x53f36a4c5a5052d8),
    (192000, 96000, 2, 0xe941f4e35c11ecb1),
    (192000, 176400, 2, 0x5ccbe938ef06bffd),
    (192000, 352800, 2, 0xa869c8e4d3a21e5b),
    (192000, 384000, 2, 0x9cbee9f9c27d294e),
    (352800, 8000, 2, 0xf53254413d461db7),
    (352800, 11025, 2, 0xd1fae592c2cf4733),
    (352800, 16000, 2, 0x2826ec42f28d006a),
    (352800, 22050, 2, 0x640c36e86e16bab4),
    (352800, 24000, 2, 0x21377de0da18515d),
    (352800, 32000, 2, 0xda433173b66f8490),
    (352800, 44100, 2, 0xf07796acbbd8bace),
    (352800, 48000, 2, 0x39c6466dda16e2b9),
    (352800, 88200, 2, 0x2370ae19cde75b1d),
    (352800, 96000, 2, 0x9779c0f582b84353),
    (352800, 176400, 2, 0xca7d47ef603f4f1c),
    (352800, 192000, 2, 0x725c84b74dd84e8c),
    (352800, 384000, 2, 0x576fee8333c0e673),
    (384000, 8000, 2, 0x5426f0cd8e2a3197),
    (384000, 11025, 2, 0x3a35752857a2d6a1),
    (384000, 16000, 2, 0x38ba02ccb28e6db8),
    (384000, 22050, 2, 0xd111352c6261a24e),
    (384000, 24000, 2, 0x957bd845a4444a46),
    (384000, 32000, 2, 0xc6f7f6401091aab7),
    (384000, 44100, 2, 0x2f84a07c8cdb4d43),
    (384000, 48000, 2, 0xbf419cbf4337f221),
    (384000, 88200, 2, 0x14682139cedb5288),
    (384000, 96000, 2, 0x61fa067fb6cf4e23),
    (384000, 176400, 2, 0xe134dffb83d6ffe3),
    (384000, 192000, 2, 0xfeb4d56006219c27),
    (384000, 352800, 2, 0xc0c960a77f1edc1b),
    (263_509, 8000, 2, 0xe17416f7ab429e63),
    (263_511, 8000, 2, 0x67b61200a088a1f3),
    (383_999, 8000, 2, 0x61f494b16ae2e717),
    (383_999, 8001, 2, 0x23feec8bcdde894b),
    (44100, 48000, 1, 0x41e18643a1e15fe1),
    (383_999, 8000, 1, 0xd2a3449ba071b567),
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
        FrameCount(1000),
        FrameCount(5000),
        FrameOffset(300),
    );
    let input = TrackInput::new(&samples, usize::from(channels), SIGNAL_FRAMES as u64, mix);
    let mut hash = FNV_OFFSET_BASIS;

    let mut resampler = Resampler::new(track_rate, output_rate, channels);
    resampler.start(0, 0);
    for frames in [1, 1023, 4096] {
        let out = render(&mut resampler, &input, frames);
        fnv_update(&mut hash, &out);
    }

    // シークの後: 予備のない使い始め直しと、作り直したリサンプラー (予備への入れ替えと同じ) を比べる。
    let source = scale_rounded(100, track_rate, output_rate);
    resampler.start(100, source);
    let restart = render(&mut resampler, &input, 2000);
    fnv_update(&mut hash, &restart);

    let mut fresh_resampler = Resampler::new(track_rate, output_rate, channels);
    fresh_resampler.start(100, source);
    let fresh = render(&mut fresh_resampler, &input, 2000);

    (hash, restart, fresh)
}

#[test]
fn output_bits_match_the_recorded_hashes_for_every_rate_pair() {
    for &(tr, or, channels, expected) in GOLDEN.iter() {
        let (hash, _, _) = run(tr, or, channels);
        assert_eq!(hash, expected, "{tr} -> {or}, {channels} ch");
    }
}

#[test]
fn a_fresh_resampler_and_a_restarted_one_give_the_same_bits_after_a_seek() {
    for &(tr, or, channels, _) in GOLDEN.iter() {
        let (_, restart, fresh) = run(tr, or, channels);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&restart), bits(&fresh), "{tr} -> {or}, {channels} ch");
    }
}

#[test]
fn the_golden_table_covers_188_pairs_with_the_boundary_pairs() {
    assert_eq!(GOLDEN.len(), 188);
    for pair in [
        (263_509, 8000, 2),
        (263_511, 8000, 2),
        (383_999, 8000, 2),
        (383_999, 8001, 2),
        (44100, 48000, 1),
        (383_999, 8000, 1),
    ] {
        assert!(
            GOLDEN.iter().any(|&(a, b, c, _)| (a, b, c) == pair),
            "{pair:?}"
        );
    }
}
