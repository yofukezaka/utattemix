//! f056 (声の大きさの帯) の画面のテスト (feature doc の `### 声の大きさの帯`、検証項目 DG1〜DG3 と、実装計画の
//! Review Focus 3・5)。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 解析のフレームのホップ 240 = 1 フレーム 0.5 px、縦軸 19 px/半音)。 位置は右の領域の左上から測った px で書く。
//! - 音符 A (識別子 1): x 100〜200 (フレーム 200〜399)、本体の y 33.5〜49.5。 信頼度 0.5
//! - 音符 B (識別子 2): x 300〜350 (フレーム 600〜699)、本体の y 14.5〜30.5。 信頼度 0.49
//!
//! 帯は音符ごとの `Shape::Mesh` (x の整数部が同じ 1 px の列ごとに、頂点 4 つの矩形 1 つ。 太さはその列のフレームの太さの最大)。
//! 本番のホップは 1 フレーム 0.5 px (100 px/秒) で、1 つの列に 2 フレーム入る。 色は `#FF9F45` の不透明度 77 (無音の音符は `#8A8A8A`
//! の不透明度 77)。 太さは、−60 dBFS 以下で 0、−10 dBFS 以上で 6 px、その間は線形。 上端は本体の下端の 2 px 下。

use egui::accesskit::Toggled;
use egui::{Rect, Shape};
use vox_core::{Command, FrameOffset};

use super::note_selection::{at, ids};
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::vocal_editor::{
    curve_paths, frames_with_loudness, near, note, note_a, note_b, note_fill, note_rects,
    weak_note_fill,
};
use super::*;

const LABEL: &str = "声の大きさ";

/// 通常の音符の帯の色 (`#FF9F45` の不透明度 77)。
fn band_color() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 77)
}

/// 無音の音符の帯の色 (`#8A8A8A` の不透明度 77)。
fn muted_band_color() -> Color32 {
    Color32::from_rgba_unmultiplied(0x8A, 0x8A, 0x8A, 77)
}

impl Fixture {
    /// すべての頂点の色が `color` の `Mesh` ごとの、矩形 (頂点 4 つずつ) の並び。 描いた順。
    fn band_meshes(&self, color: Color32) -> Vec<Vec<Rect>> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Mesh(mesh)
                    if !mesh.vertices.is_empty()
                        && mesh.vertices.iter().all(|vertex| vertex.color == color) =>
                {
                    Some(
                        mesh.vertices
                            .chunks(4)
                            .map(|quad| {
                                let mut rect = Rect::NOTHING;
                                for vertex in quad {
                                    rect.extend_with(vertex.pos);
                                }
                                rect
                            })
                            .collect(),
                    )
                }
                _ => None,
            })
            .collect()
    }

    /// 描いた図形の列のうち、すべての頂点の色が `color` の `Mesh` の位置 (描いた順)。
    fn band_indices(&self, color: Color32) -> Vec<usize> {
        self.shapes()
            .iter()
            .enumerate()
            .filter_map(|(index, shape)| match shape {
                Shape::Mesh(mesh)
                    if !mesh.vertices.is_empty()
                        && mesh.vertices.iter().all(|vertex| vertex.color == color) =>
                {
                    Some(index)
                }
                _ => None,
            })
            .collect()
    }

    /// 起動時の場面 (音符 A・B) で、解析のフレームの声の大きさだけ `loudness` にする。
    fn loudness_fixture(label: &str, loudness: impl Fn(usize) -> f32) -> Fixture {
        let mut fixture = Fixture::vocal_fixture(label);
        fixture.install_analysis(
            vec![note_a(), note_b()],
            Some(frames_with_loudness(loudness)),
        );
        fixture
    }

    /// 「表示」>「声の大きさ」のチェックの状態。 見た後にメニューを閉じる。
    fn loudness_item_checked(&mut self) -> Option<Toggled> {
        self.open_menu(&["表示"]);
        let checked = self.menu_checked(LABEL);
        self.click_menu("表示");
        assert_eq!(self.menu_count(), 1, "メニューを閉じた (メニューバーだけ)");
        checked
    }

    fn show_loudness(&self) -> bool {
        self.app().vocal_editor().show_loudness
    }
}

/// 矩形のうち、中心の x (右の領域の左端から) が `from` より大きく `to` より小さいもの。
fn quads_between(quads: &[Rect], area: Rect, from: f32, to: f32) -> Vec<Rect> {
    quads
        .iter()
        .copied()
        .filter(|quad| {
            let center = quad.center().x - area.left();
            center > from && center < to
        })
        .collect()
}

// ---- DG1: 帯は音符の下に描かれ、声の大きいフレームほど太い ----

#[test]
fn dg1_the_band_is_drawn_under_each_note_and_grows_with_loudness() {
    // 音符 A のフレーム (200〜399) を、20 フレーム (10 px) ごとに声の大きさを変える
    let fixture = Fixture::loudness_fixture("dg1a", |frame| match frame {
        200..=219 => -60.0,
        220..=239 => -59.0,
        240..=259 => -35.0,
        260..=279 => -11.0,
        280..=299 => -10.0,
        300..=319 => 0.0,
        320..=339 => -100.0,
        340..=359 => 6.0,
        _ => -30.0,
    });
    let area = fixture.vocal_area();
    let meshes = fixture.band_meshes(band_color());
    assert_eq!(meshes.len(), 2, "音符 A・B にそれぞれ帯が 1 つ");
    // 音符 A の帯 (描いた順で最初。 x 100〜200)
    let (a_quads, b_quads) = (&meshes[0], &meshes[1]);
    assert!(
        a_quads
            .iter()
            .all(|quad| quad.left() - area.left() >= 100.0 - 1e-3)
    );
    assert!(
        a_quads
            .iter()
            .all(|quad| quad.right() - area.left() <= 200.0 + 1e-3)
    );
    // 本体の下端 (y 49.5) の 2 px 下が上端 (51.5)
    for quad in a_quads.iter().chain(b_quads.iter()) {
        let top = quad.top() - area.top();
        assert!(
            near(top, 51.5) || near(top, 32.5),
            "上端が本体の下端の 2 px 下: {top}"
        );
    }

    // 声の大きさごとの太さ (px)。 ここの境の両側: −60 → 0、−59 → 0.12、−11 → 5.88、−10 → 6.0
    let expected: [(f32, f32, Option<f32>); 8] = [
        (100.0, 110.0, None),
        (110.0, 120.0, Some(0.12)),
        (120.0, 130.0, Some(3.0)),
        (130.0, 140.0, Some(5.88)),
        (140.0, 150.0, Some(6.0)),
        (150.0, 160.0, Some(6.0)),
        (160.0, 170.0, None),
        (170.0, 180.0, Some(6.0)),
    ];
    for (from, to, height) in expected {
        let quads = quads_between(a_quads, area, from, to);
        match height {
            None => assert!(quads.is_empty(), "x {from}〜{to} に矩形がない: {quads:?}"),
            Some(height) => {
                assert_eq!(quads.len(), 10, "x {from}〜{to} は 10 列 (1 列 2 フレーム)");
                for quad in quads {
                    assert!(
                        near(quad.width(), 1.0),
                        "x {from}〜{to} の矩形の幅 {} は 1 px のはず",
                        quad.width()
                    );
                    assert!(
                        near(quad.height(), height),
                        "x {from}〜{to} の太さ {} は {height} のはず",
                        quad.height()
                    );
                }
            }
        }
    }
    // −30 dBFS の区間は 3.6 px
    let quads = quads_between(a_quads, area, 180.0, 200.0);
    assert_eq!(quads.len(), 20);
    assert!(quads.iter().all(|quad| near(quad.height(), 3.6)));
    // 各列の矩形は、列の最初のフレームの時刻から最後のフレームの次の時刻まで (1 px)
    assert!(
        a_quads
            .iter()
            .any(|quad| near(quad.left() - area.left(), 110.0) && near(quad.width(), 1.0))
    );
    // 音符 B (x 300〜350。 −30 dBFS) の帯は、本体の下端 (y 30.5) の 2 px 下で、本体の横の範囲に収まる
    assert_eq!(b_quads.len(), 50);
    for quad in b_quads {
        assert!(near(quad.top() - area.top(), 32.5));
        assert!(near(quad.height(), 3.6));
        assert!(quad.left() - area.left() >= 300.0 - 1e-3);
        assert!(quad.right() - area.left() <= 350.0 + 1e-3);
    }
}

#[test]
fn dg1_the_band_is_drawn_before_the_note_bodies() {
    // 音符 A・B の帯 (どちらも橙) と本体 (A は通常の塗り、B は信頼度の低い薄い塗り)。 すべての帯が、すべての本体より先
    let fixture = Fixture::vocal_fixture("dg1-order");
    let bands = fixture.band_indices(band_color());
    let bodies: Vec<usize> = fixture
        .shapes()
        .iter()
        .enumerate()
        .filter_map(|(index, shape)| match shape {
            Shape::Rect(rect) if rect.fill == note_fill() || rect.fill == weak_note_fill() => {
                Some(index)
            }
            _ => None,
        })
        .collect();
    assert_eq!(bands.len(), 2, "音符 A・B の帯: {bands:?}");
    assert_eq!(bodies.len(), 2, "音符 A・B の本体: {bodies:?}");
    let last_band = bands.iter().max();
    let first_body = bodies.iter().min();
    assert!(
        last_band < first_body,
        "最後の帯 {last_band:?} は最初の本体 {first_body:?} より先に描かれる"
    );
}

#[test]
fn dg1_a_muted_note_has_a_gray_band() {
    let mut fixture = Fixture::vocal_fixture("dg1b");
    let mut muted = note_a();
    muted.muted = true;
    fixture.install_analysis(vec![muted, note_b()], Some(frames_with_loudness(|_| -30.0)));
    let area = fixture.vocal_area();
    let gray = fixture.band_meshes(muted_band_color());
    assert_eq!(gray.len(), 1, "無音の音符 A の帯は灰色");
    assert!(
        gray[0]
            .iter()
            .all(|quad| quad.left() - area.left() >= 100.0 - 1e-3
                && quad.right() - area.left() <= 200.0 + 1e-3)
    );
    // 信頼度の低い音符 B は、ほかの音符と同じ橙の帯
    let orange = fixture.band_meshes(band_color());
    assert_eq!(orange.len(), 1, "音符 B の帯は橙");
    assert!(
        orange[0]
            .iter()
            .all(|quad| quad.left() - area.left() >= 300.0 - 1e-3)
    );
}

#[test]
fn dg1_no_band_without_analysis_frames() {
    let mut fixture = Fixture::vocal_fixture("dg1c");
    assert_eq!(
        fixture.band_meshes(band_color()).len(),
        2,
        "フレームがあれば帯がある"
    );
    // セッションが持たないハッシュを指す解析結果 (音符は表示され、フレームはない)
    fixture.install_analysis(vec![note_a(), note_b()], None);
    assert_eq!(
        note_rects(&fixture, note_fill()).len(),
        1,
        "音符は描かれている"
    );
    assert!(fixture.band_meshes(band_color()).is_empty());
    assert!(fixture.band_meshes(muted_band_color()).is_empty());
}

#[test]
fn dg1_a_zoomed_out_view_has_at_most_one_rect_per_pixel_of_the_body() {
    // 25 px/秒 (100 から縮小を 2 回): 1 フレーム 0.125 px、1 px に 8 フレーム
    let mut fixture = Fixture::vocal_fixture("dg1-zoom-out");
    fixture.click_button("縮小");
    fixture.click_button("縮小");
    assert_eq!(fixture.app().viewport().pixels_per_second, 25.0);
    let area = fixture.vocal_area();
    let meshes = fixture.band_meshes(band_color());
    assert_eq!(meshes.len(), 2, "音符 A・B にそれぞれ帯が 1 つ");
    // 音符 A: 1.0〜2.0 秒 = x 25〜50 (本体の幅 25 px)。 矩形は 25 個で、1 px ごとに幅 1 px
    let (a_quads, b_quads) = (&meshes[0], &meshes[1]);
    assert_eq!(a_quads.len(), 25, "本体の幅 25 px 以下");
    for (index, quad) in a_quads.iter().enumerate() {
        assert!(
            near(quad.left() - area.left(), 25.0 + index as f32),
            "{index} 番目の左端 {}",
            quad.left() - area.left()
        );
        assert!(near(quad.width(), 1.0), "{index} 番目の幅 {}", quad.width());
        assert!(near(quad.height(), 3.6));
    }
    // 音符 B: 3.0〜3.5 秒 = x 75〜87.5。 列 75〜87 の 13 個で、最後の矩形は本体の右端で切れて幅 0.5 px
    assert_eq!(b_quads.len(), 13);
    assert!(near(b_quads[0].left() - area.left(), 75.0));
    assert!(near(b_quads[12].left() - area.left(), 87.0));
    assert!(near(b_quads[12].right() - area.left(), 87.5));
}

#[test]
fn dg1_a_column_takes_the_thickest_frame_in_it() {
    // 音符 A の x 125 の列 (フレーム 250・251) は、250 が静か (−59 dBFS = 0.12 px)、251 が大きい (−10 dBFS = 6 px)。
    // 隣の x 126 の列 (フレーム 252・253) は静かなフレームだけ (0.12 px)。 そのほかは −60 dBFS (描かない)
    let fixture = Fixture::loudness_fixture("dg1-max", |frame| match frame {
        251 => -10.0,
        250 | 252 | 253 => -59.0,
        _ => -60.0,
    });
    let area = fixture.vocal_area();
    let meshes = fixture.band_meshes(band_color());
    assert_eq!(meshes.len(), 1, "矩形がある音符 A だけに帯がある");
    let quads = &meshes[0];
    assert_eq!(quads.len(), 2, "{quads:?}");
    assert!(near(quads[0].left() - area.left(), 125.0));
    assert!(near(quads[0].right() - area.left(), 126.0));
    assert!(
        near(quads[0].height(), 6.0),
        "列の太さは大きいフレームの太さ: {}",
        quads[0].height()
    );
    assert!(near(quads[1].left() - area.left(), 126.0));
    assert!(near(quads[1].right() - area.left(), 127.0));
    assert!(near(quads[1].height(), 0.12), "{}", quads[1].height());
}

#[test]
fn dg1_the_frame_on_a_column_boundary_belongs_to_the_next_column() {
    // フレーム 200 (x 100.0) から 2 フレームずつが 1 つの列 (フレーム n の x は n ÷ 2)。 境は x 101.0 (フレーム 202)。
    // 201 (列 100 の 2 つ目) は大きい (6 px)、202 (列 101 の 1 つ目) は −35 dBFS (3 px)、203 は描かない。
    // 207 (列 103 の 2 つ目) は −20 dBFS (4.8 px)。 列 102 は描かない
    let fixture = Fixture::loudness_fixture("dg1-boundary", |frame| match frame {
        201 => -10.0,
        202 => -35.0,
        207 => -20.0,
        _ => -60.0,
    });
    let area = fixture.vocal_area();
    let meshes = fixture.band_meshes(band_color());
    assert_eq!(meshes.len(), 1, "矩形がある音符 A だけに帯がある");
    let quads = &meshes[0];
    let expected = [
        (100.0, 101.0, 6.0),
        (101.0, 102.0, 3.0),
        (103.0, 104.0, 4.8),
    ];
    assert_eq!(quads.len(), expected.len(), "{quads:?}");
    for (quad, (left, right, height)) in quads.iter().zip(expected) {
        assert!(
            near(quad.left() - area.left(), left)
                && near(quad.right() - area.left(), right)
                && near(quad.height(), height),
            "x {left}〜{right}、太さ {height} のはず: {quad:?}"
        );
    }
}

#[test]
fn dg1_the_band_ends_match_the_body_when_the_body_edges_are_inside_a_frame() {
    // 本体は x (48100 + 24100) ÷ 480 = 150.4167 から 250.4167 (開始位置補正 24100 サンプル、音符は 48100 から
    // 48000 サンプル)。 フレーム 200 は x 150.2083〜150.7083、フレーム 400 は x 250.2083〜250.7083 で、
    // 本体の左右の端はそれぞれのフレームの途中にある
    let mut fixture = Fixture::vocal_fixture("dg1-mid-frame");
    fixture.install_analysis(
        vec![note(1, 48100, 48000, 6000.0, 1.0), note_b()],
        Some(frames_with_loudness(|_| -30.0)),
    );
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(24100),
    });
    fixture.harness.run();
    let area = fixture.vocal_area();
    let body = note_rects(&fixture, note_fill());
    assert_eq!(body.len(), 1);
    assert!(near(body[0].rect.left() - area.left(), 150.41667));
    assert!(near(body[0].rect.right() - area.left(), 250.41667));
    let meshes = fixture.band_meshes(band_color());
    assert_eq!(meshes.len(), 2);
    let quads = &meshes[0];
    // 列 150〜250 の 101 個
    assert_eq!(quads.len(), 101);
    assert!(
        near(quads[0].left() - area.left(), 150.41667),
        "左端 {}",
        quads[0].left() - area.left()
    );
    assert!(near(quads[0].right() - area.left(), 151.20833));
    assert!(near(quads[100].left() - area.left(), 250.20833));
    assert!(
        near(quads[100].right() - area.left(), 250.41667),
        "右端 {}",
        quads[100].right() - area.left()
    );
}

#[test]
fn dg1_the_band_follows_the_track_offset() {
    let mut fixture = Fixture::vocal_fixture("dg1d");
    let id = fixture.track_id(0);
    // 0.5 秒 = 50 px。 本体は x 150〜250 に動く
    fixture.session_mut().apply(Command::SetOffset {
        track: id,
        samples: FrameOffset(24000),
    });
    fixture.harness.run();
    let area = fixture.vocal_area();
    let body = note_rects(&fixture, note_fill());
    assert_eq!(body.len(), 1);
    assert!(near(body[0].rect.left() - area.left(), 150.0));
    assert!(near(body[0].rect.right() - area.left(), 250.0));
    // 音符 A の帯 (最初の Mesh) の左端・右端が本体の左端・右端と一致する
    let meshes = fixture.band_meshes(band_color());
    assert_eq!(meshes.len(), 2);
    let quads = &meshes[0];
    let left = quads
        .iter()
        .map(|quad| quad.left())
        .fold(f32::MAX, f32::min);
    let right = quads
        .iter()
        .map(|quad| quad.right())
        .fold(f32::MIN, f32::max);
    assert!(near(left, body[0].rect.left()), "左端 {left}");
    assert!(near(right, body[0].rect.right()), "右端 {right}");
}

#[test]
fn dg1_no_mesh_for_notes_outside_the_view() {
    let mut fixture = Fixture::vocal_fixture("dg1e");
    assert_eq!(fixture.band_meshes(band_color()).len(), 2);
    // 縦に一番上までスクロールすると、音符 (6000・6100 セント) は表示の外になる
    fixture
        .harness
        .state_mut()
        .vocal_editor_mut()
        .axis
        .scroll_by_notches(-1000);
    fixture.harness.run();
    assert!(
        note_rects(&fixture, note_fill()).is_empty(),
        "音符は描かれない"
    );
    assert!(
        fixture.band_meshes(band_color()).is_empty(),
        "表示の外の音符の帯の Mesh はない"
    );
}

#[test]
fn dg1_only_the_notes_in_the_horizontal_view_have_a_mesh() {
    let mut fixture = Fixture::vocal_fixture("dg1f");
    // 横に拡大する (Ctrl+ホイール。 x = 100 の時刻 1.0 秒を固定点)。 音符 B (3.0〜3.5 秒) が表示の外になるまで
    let pos = fixture.lanes_pos(100.0, 10.0);
    fixture.hover(pos);
    for _ in 0..3 {
        fixture.lines(-1.0, CTRL);
    }
    let viewport = fixture.app().viewport();
    assert!(
        viewport.start_sec.0 + 1000.0 / viewport.pixels_per_second < 3.0,
        "音符 B の開始 (3.0 秒) が表示の右端より右にある"
    );
    assert!(
        note_rects(&fixture, weak_note_fill()).is_empty(),
        "音符 B は描かれない"
    );
    assert_eq!(
        fixture.band_meshes(band_color()).len(),
        1,
        "表示の中の音符 A の帯だけ"
    );
}

// ---- DG2: 「表示」メニューの「声の大きさ」 ----

#[test]
fn dg2_view_menu_toggles_the_band() {
    let mut fixture = Fixture::vocal_fixture("dg2a");
    assert!(fixture.show_loudness(), "起動直後は表示");
    assert_eq!(fixture.band_meshes(band_color()).len(), 2);
    // 「ピッチカーブ」の次に「声の大きさ」がある (起動直後はチェックあり。 有効)
    fixture.open_menu(&["表示"]);
    let labels = fixture.popup_labels();
    let curve = labels.iter().position(|label| label == "ピッチカーブ");
    let loudness = labels.iter().position(|label| label == LABEL);
    assert!(curve.is_some() && loudness.is_some(), "{labels:?}");
    assert_eq!(loudness, curve.map(|index| index + 1));
    assert_eq!(fixture.menu_checked(LABEL), Some(Toggled::True));
    assert!(
        fixture
            .menu_check(LABEL)
            .is_some_and(|node| !node.accesskit_node().is_disabled()),
        "「声の大きさ」は有効"
    );
    fixture.click_menu("表示");

    // 押すと帯が消えてチェックが外れる。 音符とカーブは残る
    fixture.choose_menu_check("表示", LABEL);
    assert!(!fixture.show_loudness());
    assert!(fixture.band_meshes(band_color()).is_empty(), "帯が消える");
    assert_eq!(note_rects(&fixture, note_fill()).len(), 1);
    assert_eq!(curve_paths(&fixture).len(), 2);
    assert_eq!(fixture.loudness_item_checked(), Some(Toggled::False));
    assert!(
        fixture.app().vocal_editor().show_curve,
        "ピッチカーブは変わらない"
    );

    // もう一度押すと戻る
    fixture.choose_menu_check("表示", LABEL);
    assert!(fixture.show_loudness());
    assert_eq!(fixture.band_meshes(band_color()).len(), 2, "帯が戻る");
    assert_eq!(fixture.loudness_item_checked(), Some(Toggled::True));
}

#[test]
fn dg2_new_and_open_keep_the_setting_and_it_is_not_saved() {
    let mut fixture = Fixture::vocal_fixture("dg2b");
    fixture.choose_menu_check("表示", LABEL);
    assert!(!fixture.show_loudness());
    let saved = fixture.save_as("dg2b");

    // プロジェクトのフォルダにも、アプリの設定のフォルダにも、この状態が書かれない。 解析のフレームのファイルは
    // `loudness_db` の列を持つので、`loudness` では探さない
    let project_files = files_under(&saved);
    assert!(
        project_files.iter().any(|(name, _)| name == "project.json"),
        "保存で project.json が書かれている"
    );
    let setting_files = files_under(&fixture.tmp.path().join("settings"));
    for (name, bytes) in project_files.iter().chain(&setting_files) {
        for needle in ["show_loudness", LABEL] {
            assert!(
                !contains_ignore_case(bytes, needle),
                "{name} に {needle} がない"
            );
        }
    }
    // eframe の永続化の保存先にも書かれない
    let mut storage = RecordingStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    for (key, value) in &storage.writes {
        for needle in ["show_loudness", LABEL] {
            assert!(
                !contains_ignore_case(key.as_bytes(), needle)
                    && !contains_ignore_case(value.as_bytes(), needle),
                "永続化の保存先に書いたキー {key} と値に {needle} がない"
            );
        }
    }

    // 新規・開くの後も非表示のまま
    fixture.file_item("新規プロジェクト");
    assert_eq!(fixture.track_count(), 0);
    assert!(!fixture.show_loudness(), "新規のあと");
    assert_eq!(fixture.loudness_item_checked(), Some(Toggled::False));
    fixture.open_dir(&saved);
    assert_eq!(fixture.track_count(), 1);
    assert!(!fixture.show_loudness(), "開いたあと");
    assert!(
        fixture.band_meshes(band_color()).is_empty(),
        "開いた解析結果の帯は、非表示のままでは描かれない"
    );
    fixture.choose_menu_check("表示", LABEL);
    assert_eq!(
        fixture.band_meshes(band_color()).len(),
        2,
        "表示に戻すと描かれる"
    );

    // 同じ設定のフォルダで起動し直すと表示に戻る
    fixture.choose_menu_check("表示", LABEL);
    assert!(!fixture.show_loudness());
    let settings_dir = fixture.tmp.path().join("settings");
    let mut restarted = Fixture::with_config("dg2b-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert!(restarted.show_loudness(), "起動し直すと表示");
    assert_eq!(restarted.loudness_item_checked(), Some(Toggled::True));
}

// ---- DG3: 帯は当たり判定に入らない ----

#[test]
fn dg3_pressing_the_band_does_not_select_the_note_or_change_the_document() {
    let mut fixture = Fixture::vocal_fixture("dg3");
    // 本体 (A: y 33.5〜49.5) の中を押すと音符 A を選ぶ
    let inside = at(&fixture, 150.0, 41.5);
    fixture.click_with(inside, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    let history = fixture.session().history_len();
    let document = fixture.session().document().clone();

    // 帯の上 (本体の下端 + 3 px = 52.5) の押下は、空いた場所の操作 (選択の解除) になる。 ドキュメントは変わらない
    let area = fixture.vocal_area();
    let band_point = Pos2::new(area.left() + 150.25, area.top() + 52.5);
    let meshes = fixture.band_meshes(band_color());
    assert!(
        meshes
            .iter()
            .flatten()
            .any(|quad| quad.contains(band_point)),
        "押す位置 (y 52.5) は帯の上にある"
    );
    let on_band = at(&fixture, 150.0, 52.5);
    fixture.click_with(on_band, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[]), "選択が解除される");
    assert!(
        Arc::ptr_eq(fixture.session().document(), &document),
        "ドキュメントは変わらない"
    );
    assert_eq!(fixture.session().history_len(), history);

    // 本体の下端の 1 px 内側 (48.5) は音符 A を選ぶ。 境の両側
    let edge = at(&fixture, 150.0, 48.5);
    fixture.click_with(edge, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert!(Arc::ptr_eq(fixture.session().document(), &document));
}
