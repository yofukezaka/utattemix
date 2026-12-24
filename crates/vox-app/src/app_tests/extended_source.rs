//! 延びた音源のボーカルエディタのテスト (feature doc f093 の検証項目 P5)。
//!
//! 修正の前に保存したプロジェクトを、修正の後に開くと、音源は前より長く、解析のフレームと音符は前の長さの分だけになる。
//! その状態をセッションに直接置く (音源は 10 秒の WAV、解析のフレームは 5 秒分、最後の音符は解析のフレームが覆う範囲の
//! 終わりまで)。 vox-core の `extended_source_tests` が、保存・開く・解析・レンダリングの流れを確かめる。
//! 期待値は literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (解析のフレームのホップ 240、
//! 縦軸 19 px/半音で、縦の表示位置は 22 段)。
//! 横は、音源全体が表示幅に収まる 100 px/秒では動かせないので、200 px/秒に拡大して 3.5 秒から表示する。 位置は右の領域の左上から測った px で書く。

use vox_core::{AnalysisFrames, Cents, FrameClass, Seconds};

use super::note_selection::at;
use super::vocal_editor::{RATE, SCROLL_NOTCHES, curve_paths, near, note, note_fill, note_rects};
use super::*;

const HOP: u32 = 240;
/// 解析のフレームの数 (1000 フレーム = 5 秒。 音源は 10 秒)。
const ANALYSIS_FRAME_COUNT: usize = 1000;

/// フレーム 800〜994 (4.0〜4.975 秒) が有声 (F0 6100 セント)、995〜999 (4.975〜5.0 秒) が無声で、ほかは無音の解析のフレーム。
/// 無声のフレームの帯が、解析のフレームが覆う範囲の終わりまで続く。
fn frames_covering_the_first_half() -> AnalysisFrames {
    let class: Vec<FrameClass> = (0..ANALYSIS_FRAME_COUNT)
        .map(|i| {
            if i >= 995 {
                FrameClass::Unvoiced
            } else if i >= 800 {
                FrameClass::Voiced
            } else {
                FrameClass::Silence
            }
        })
        .collect();
    let f0: Vec<Option<Cents>> = class
        .iter()
        .map(|class| (*class == FrameClass::Voiced).then_some(Cents(6100.0)))
        .collect();
    AnalysisFrames::new(
        RATE,
        HOP,
        1,
        f0,
        vec![None; ANALYSIS_FRAME_COUNT],
        vec![0.5; ANALYSIS_FRAME_COUNT],
        vec![-30.0; ANALYSIS_FRAME_COUNT],
        class,
    )
    .expect("列の長さがそろっている")
}

impl Fixture {
    /// 音源 (10 秒) を解析のフレーム (5 秒分) より長くし、最後の音符 (識別子 1。 4.0〜5.0 秒、中心音高 6100 セントの解析値を
    /// 補正で 6200 セントにしたもの) を持つ場面。 表示は 200 px/秒で、開始位置は 3.5 秒 (解析のフレームが覆う範囲の終わり 5.0 秒は
    /// x 300、延びた部分は x 300 より右)。
    fn extended_source_fixture(label: &str) -> Fixture {
        let mut fixture = Fixture::vocal_fixture_without_analysis(label);
        let mut last = note(1, 192_000, 48_000, 6100.0, 0.9);
        last.center.auto = Some(Cents(6200.0));
        fixture.install_analysis(vec![last], Some(frames_covering_the_first_half()));
        fixture.scroll_vocal_to(SCROLL_NOTCHES);
        // 奥へ 4 段で拡大率が 2 倍 (200 px/秒) になり、表示の幅は 5 秒分になる。 表示の開始位置を 3.5 秒にする
        let pos = fixture.lanes_pos(250.0, 10.0);
        fixture.hover(pos);
        fixture.lines(-4.0, CTRL);
        fixture.harness.state_mut().set_view_start(Seconds(3.5));
        fixture.harness.run();
        fixture
    }
}

#[test]
fn p5_the_vocal_editor_handles_the_unanalysed_tail() {
    let mut fixture = Fixture::extended_source_fixture("extended-p5");

    // 前提: 解析のフレームの数 × hop + 4 × hop < 音源の長さ (延びた部分がある)
    let track = fixture.track_at(0);
    let source_frames = fixture
        .session()
        .registry()
        .get(&track.source)
        .expect("音源が登録簿にある")
        .frames
        .0;
    let analysis = track.analysis.as_ref().expect("解析結果がある");
    let analysis_frames = fixture
        .session()
        .analysis_frames(&analysis.frames)
        .expect("解析のフレームがある");
    assert_eq!(source_frames, 480_000);
    assert_eq!(analysis_frames.len(), ANALYSIS_FRAME_COUNT);
    assert!(
        ((analysis_frames.len() + 4) * HOP as usize) < source_frames as usize,
        "解析のフレームの数 × hop + 4 × hop < 音源の長さ"
    );
    assert_eq!(fixture.app().viewport().start_sec.0, 3.5);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);

    let area = fixture.vocal_area();
    // 補正した最後の音符は、x 100〜300 (4.0〜5.0 秒) に描かれる
    let bodies = note_rects(&fixture, note_fill());
    assert_eq!(bodies.len(), 1, "音符の本体は 1 つ: {bodies:?}");
    assert!(near(bodies[0].rect.min.x, area.left() + 100.0));
    assert!(near(bodies[0].rect.max.x, area.left() + 300.0));
    // ピッチカーブは、解析のフレームが覆う範囲 (x 100〜300) の中だけに描かれ、延びた部分には描かれない
    let paths = curve_paths(&fixture);
    assert!(!paths.is_empty(), "解析のあるところにカーブがある");
    for path in &paths {
        for point in &path.points {
            let x = point.x - area.left();
            assert!(
                (100.0..=300.0).contains(&x),
                "延びた部分にカーブの点がある: {point:?}"
            );
        }
    }

    // 延びた部分 (x 300 より右。 表示の右端 990 まで) の上でポインターを動かし、押して離す
    for x in [301.0, 320.0, 500.0, 800.0, 990.0] {
        fixture.hover(at(&fixture, x, 3.5));
        fixture.hover(at(&fixture, x, 100.0));
    }
    fixture.click_at(at(&fixture, 600.0, 3.5));
    // 解析のフレームが覆う範囲の内側から外側へ、押したまま動かす (音符の音高のドラッグ。 縦の差が横の差より大きい動き。
    // 横の差が大きいと開始位置のドラッグになり、音符とカーブが一緒に動く)
    fixture.drag(at(&fixture, 200.0, 3.5), at(&fixture, 320.0, 130.0));

    // 「カーブを描く」を ON にして、音符の中から延びた部分へ描く
    fixture.show_detail();
    fixture.harness.state_mut().vocal_editor_mut().draw_curve = true;
    fixture.harness.run();
    fixture.drag_through(&[
        at(&fixture, 280.0, 3.5),
        at(&fixture, 300.0, 10.0),
        at(&fixture, 400.0, 20.0),
        at(&fixture, 900.0, 3.5),
    ]);

    // 描いたあとも、延びた部分に何も描かれず、音源とトラックの長さは変わらない
    for path in curve_paths(&fixture) {
        for point in &path.points {
            let x = point.x - area.left();
            assert!(
                (100.0..=300.0).contains(&x),
                "延びた部分にカーブの点がある: {point:?}"
            );
        }
    }
    assert_eq!(
        fixture
            .session()
            .registry()
            .get(&fixture.track_at(0).source)
            .expect("音源が登録簿にある")
            .frames
            .0,
        480_000
    );
}
