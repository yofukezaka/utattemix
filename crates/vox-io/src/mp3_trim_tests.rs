//! 総フレーム数のヘッダーがない MP3 を、symphonia の見積もりで末尾を切らずに読み込むテスト。 `DefaultDecoder` を通す。
//! 検証項目は `docs/superpowers/specs/2026-12-19-f093-mp3-without-header-length.md` の D1〜D7、D9、D10 と、
//! 末尾のトリムを外すかを決める関数 (`drops_trim_end`) の単体テスト。 期待値は feature doc と、入力から数えた literal。
//!
//! 入力はテストのコードで組み立てた MP3 のバイト列 (`test_mp3`)。 symphonia の見積もりは、読んだフレームが 17 個になるか
//! 累計の長さが 16 KiB を超えるか (どちらか先) の平均のフレームの長さで、ファイルの残りの長さを割ったもの
//! (`demuxer.rs` の `estimate_num_mpeg_frames`)。
//! 先頭に長いフレームを置き、残りを短いフレームにすると、見積もりは実際より短くなる。

use crate::mp3_header::{FrameCountHeader, HeaderFrames, HeaderKind, drops_trim_end};
use crate::test_mp3::{
    FrameKind, Id3v2Spec, LameSpec, Mp3Spec, TagSpec, XingId, build_mp3, length_of,
    symphonia_num_frames,
};

/// タグなしで、先頭の 17 フレームが `head` の種類、続く 43 フレームが `tail` の種類 (計 60 フレーム) の MP3。
fn untagged_head_and_tail(head: FrameKind, tail: FrameKind) -> Mp3Spec {
    Mp3Spec {
        frame: head,
        tag: TagSpec::None,
        audio_runs: vec![(head, 17), (tail, 43)],
        ..Mp3Spec::default()
    }
}

/// MPEG-1 44100 Hz モノラル、先頭 17 フレームが 320 kbps・続く 43 フレームが 32 kbps のタグなし。
fn d1_spec() -> Mp3Spec {
    untagged_head_and_tail(
        FrameKind::Mpeg1Mono44100Kbps320,
        FrameKind::Mpeg1Mono44100Kbps32,
    )
}

/// 音声のフレーム 20 個に `tag` を付けた MPEG-1 44100 Hz 128 kbps の MP3。
fn tagged_20(tag: TagSpec) -> Mp3Spec {
    Mp3Spec {
        frame: FrameKind::Mpeg1Mono44100Kbps128,
        tag,
        audio_frames: 20,
        ..Mp3Spec::default()
    }
}

/// 組み立てた MP3 の、symphonia を直接開いたときの `Track::num_frames` (見積もりを含む)。
fn num_frames_of(label: &str, spec: &Mp3Spec) -> u64 {
    let num_frames = symphonia_num_frames(&build_mp3(spec).bytes);
    assert!(num_frames.is_some(), "{label}: num_frames がある");
    num_frames.unwrap_or_default()
}

#[test]
fn d1_untagged_mp3_with_a_short_estimate_reads_every_frame() {
    let spec = d1_spec();
    let built = build_mp3(&spec);

    // 前提: symphonia の見積もりは実際の 60 × 1152 = 69120 より短い (21 フレーム × 1152)
    assert_eq!(num_frames_of("d1", &spec), 24192);
    assert_eq!(length_of("d1", &built.bytes), 69120);
}

#[test]
fn d2_a_leading_id3v2_tag_does_not_change_d1() {
    let spec = Mp3Spec {
        id3v2: vec![Id3v2Spec {
            body_len: 100,
            footer: false,
        }],
        ..d1_spec()
    };
    let built = build_mp3(&spec);

    // 前提: 見積もりは実際の 69120 より短い (D1 と同じ 21 フレーム × 1152)
    assert_eq!(num_frames_of("d2", &spec), 24192);
    assert_eq!(length_of("d2", &built.bytes), 69120);
}

#[test]
fn d3_untagged_mp3_with_an_estimate_not_below_actual_is_unchanged() {
    let spec = Mp3Spec {
        frame: FrameKind::Mpeg1Mono44100Kbps128,
        tag: TagSpec::None,
        audio_frames: 20,
        ..Mp3Spec::default()
    };
    let built = build_mp3(&spec);

    // 前提: 見積もりは実際の 23040 以上 (ちょうど 20 フレーム × 1152)
    assert_eq!(num_frames_of("d3", &spec), 23040);
    assert_eq!(length_of("d3", &built.bytes), 23040);
}

#[test]
fn d4_info_without_a_frame_count_keeps_trimming_the_start() {
    let tag = TagSpec::Xing {
        id: XingId::Info,
        flags: 0,
        frames: 0,
        lame: Some(LameSpec::for_delay_and_padding(529, 300)),
    };
    let built = build_mp3(&tagged_20(tag));

    // 遅延 529 を先頭から除く。 総フレーム数がないのでパディングは除かない
    assert_eq!(length_of("d4", &built.bytes), 20 * 1152 - 529);
}

#[test]
fn d5_headers_with_a_frame_count_keep_the_end_trim() {
    let info_lame =
        tagged_20(TagSpec::info(20).with_lame(LameSpec::for_delay_and_padding(529, 300)));
    let xing = tagged_20(TagSpec::xing(20));
    let vbri = tagged_20(TagSpec::vbri(20));
    // タグのフレーム数 18 は実際 (20 フレーム) より少ない。 タグの値で末尾を切る今の挙動のまま
    let info_short = tagged_20(TagSpec::info(18));

    assert_eq!(num_frames_of("info+lame", &info_lame), 22211);
    assert_eq!(num_frames_of("xing", &xing), 23040);
    assert_eq!(num_frames_of("vbri", &vbri), 23040);
    assert_eq!(num_frames_of("info18", &info_short), 20736);
    for (label, spec, expected) in [
        ("info+lame", &info_lame, 22211),
        ("xing", &xing, 23040),
        ("vbri", &vbri, 23040),
        ("info18", &info_short, 20736),
    ] {
        assert_eq!(
            length_of(label, &build_mp3(spec).bytes),
            expected,
            "{label}"
        );
    }
}

#[test]
fn d6_mpeg2_follows_the_same_rule() {
    let untagged = untagged_head_and_tail(
        FrameKind::Mpeg2Mono22050Kbps160,
        FrameKind::Mpeg2Mono22050Kbps8,
    );
    let tagged = Mp3Spec {
        frame: FrameKind::Mpeg2Mono22050Kbps64,
        tag: TagSpec::info(20),
        audio_frames: 20,
        ..Mp3Spec::default()
    };

    // タグなし: 見積もりは実際の 60 × 576 = 34560 より短い (19 フレーム × 576)
    assert_eq!(num_frames_of("d6-untagged", &untagged), 10944);
    assert_eq!(length_of("d6-untagged", &build_mp3(&untagged).bytes), 34560);
    // 印のある Info (20): タグの値の 20 × 576 のまま
    assert_eq!(num_frames_of("d6-tagged", &tagged), 11520);
    assert_eq!(length_of("d6-tagged", &build_mp3(&tagged).bytes), 11520);
}

/// MPEG-1 48000 Hz モノラル。 最初のフレームが 32 kbps (96 バイト) で `tag` を置き、続く 16 フレームが 320 kbps (960 バイト)、
/// その後 43 フレームが 32 kbps。
fn d9_spec(tag: TagSpec) -> Mp3Spec {
    Mp3Spec {
        frame: FrameKind::Mpeg1Mono48000Kbps32,
        tag,
        audio_runs: vec![
            (FrameKind::Mpeg1Mono48000Kbps320, 16),
            (FrameKind::Mpeg1Mono48000Kbps32, 43),
        ],
        ..Mp3Spec::default()
    }
}

#[test]
fn d9_a_tag_whose_fields_do_not_fit_reads_the_tag_frame_too() {
    // 総フレーム数・バイト数・TOC の印があるが、欄の終わり (137 バイト) がフレーム (96 バイト) に収まらない
    let unfit = d9_spec(TagSpec::Xing {
        id: XingId::Xing,
        flags: 0x7,
        frames: 59,
        lame: None,
    });
    // 総フレーム数の印だけ (欄の終わり 33 バイトがフレームに収まる)。 フレーム数 59
    let fit = d9_spec(TagSpec::xing(59));

    // 前提: 見積もりは 60 × 1152 = 69120 より短い (21 フレーム × 1152)
    assert_eq!(num_frames_of("d9-unfit", &unfit), 24192);
    // タグのフレームも音声としてデコードされる (タグのフレームを含む 60 フレーム)
    assert_eq!(length_of("d9-unfit", &build_mp3(&unfit).bytes), 60 * 1152);
    // 収まるタグは、タグの値 (59 フレーム) のまま
    assert_eq!(num_frames_of("d9-fit", &fit), 59 * 1152);
    assert_eq!(length_of("d9-fit", &build_mp3(&fit).bytes), 59 * 1152);
}

fn present(kind: HeaderKind, frames: u32) -> FrameCountHeader {
    FrameCountHeader::Present(HeaderFrames {
        kind,
        frames,
        samples_per_frame: 1152,
    })
}

#[test]
fn drops_trim_end_follows_the_header_and_the_track() {
    let info = present(HeaderKind::Info, 20);
    let vbri = present(HeaderKind::Vbri, 20);

    // D7: ヘッダーがない → 外す。 判定できない → 外さない
    assert!(drops_trim_end(
        &FrameCountHeader::Absent,
        Some(23040),
        None,
        None
    ));
    assert!(!drops_trim_end(
        &FrameCountHeader::Undeterminable,
        Some(23040),
        None,
        None
    ));
    // ヘッダーがあり、`Track::num_frames` と食い違わない → 外さない
    assert!(!drops_trim_end(
        &info,
        Some(23040 - 529 - 300),
        Some(529),
        Some(300)
    ));
    // ヘッダーがあり、食い違う → 外す (`num_frames` が `None` も食い違い)
    assert!(drops_trim_end(&info, Some(24 * 1152), Some(529), Some(300)));
    assert!(drops_trim_end(&info, None, Some(529), Some(300)));
    // D10: VBRI は遅延とパディングを引かない
    assert!(!drops_trim_end(&vbri, Some(23040), Some(529), None));
}
