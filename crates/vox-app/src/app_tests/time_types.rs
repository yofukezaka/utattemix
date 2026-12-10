//! 時間と音高の型が vox-core から使えること (feature doc f015 の T1) と、`Session` の秒を受け渡す 4 つの
//! メソッドが `Seconds` を使うこと (T7)。

use super::Fixture;
use vox_core::{
    Cents, FrameCount, FrameOffset, Seconds, SourceFrame, SourceRange, TrackFrame, TrackTimebase,
};

#[test]
fn t1_the_time_and_pitch_types_are_usable_from_vox_core() {
    assert_eq!(SourceFrame(3).0, 3_u64);
    assert_eq!(TrackFrame(-4).0, -4_i64);
    assert_eq!(FrameCount(5).0, 5_u64);
    assert_eq!(FrameOffset(-6).0, -6_i64);
    assert_eq!(Seconds(0.5).0, 0.5_f64);
    assert_eq!(Cents(6900.0).0, 6900.0_f64);
    let range = SourceRange {
        start: SourceFrame(2),
        end: SourceFrame(5),
    };
    assert_eq!(range.len(), FrameCount(3));
    let timebase = TrackTimebase::new(48000, FrameOffset(-24000));
    assert_eq!(timebase.sample_rate(), 48000_u32);
    assert_eq!(timebase.offset_seconds(), Seconds(-0.5));
}

#[test]
fn t7_the_session_hands_seconds_over_as_seconds() {
    let mut fixture = Fixture::new("t7-seconds");
    let session = fixture.session_mut();
    // 型の確かめ: 4 つのメソッドは `Seconds` を受け渡す。 例外の 2 つは素の整数のまま
    let length: Seconds = session.project_seconds();
    let playhead: Seconds = session.playhead_seconds();
    session.seek(Seconds(0.0));
    session.set_selection(Some((Seconds(0.0), Seconds(1.0))));
    let frames: u64 = session.playhead_frames();
    let rate: u32 = session.output_rate();
    // トラックのない版では、長さも再生位置も 0 秒
    assert_eq!(length, Seconds(0.0));
    assert_eq!(playhead, Seconds(0.0));
    assert_eq!(frames, 0);
    assert!(rate > 0);
}
