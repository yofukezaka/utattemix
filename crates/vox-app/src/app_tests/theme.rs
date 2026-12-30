//! 配色と並びの画面のテスト (feature doc f020 の C1、C3〜C6)。 OS のテーマがライトでもダークでも、ダーク基調で
//! 起動する。 役割の色の帯と波形、カラオケ音源、歌ってみたボーカル、オリジナルの順に並べる表示の順 (f193 の T1、T3、T5、T7)。
//!
//! 期待値は feature doc の `### 配色`・`### 役割の色` の表の literal。

use std::path::{Path, PathBuf};

use eframe::egui::{Rect, Shape};
use vox_core::{Command, FrameOffset, TrackId};

use super::*;

impl Fixture {
    /// `fill` で塗った矩形のうち、`predicate` を満たすものがあるか。
    fn has_rect(&self, fill: Color32, predicate: impl Fn(Rect) -> bool) -> bool {
        self.shapes().into_iter().any(|shape| match shape {
            Shape::Rect(rect) => rect.fill == fill && predicate(rect.rect),
            _ => false,
        })
    }
}

/// 2 フレーム描画した後 (`Fixture` の起動で済んでいる) の、ダーク基調の確認。
fn assert_dark_theme(fixture: &Fixture) {
    let ctx = &fixture.harness.ctx;
    assert_eq!(ctx.theme(), egui::Theme::Dark);
    assert_eq!(
        ctx.global_style().visuals.panel_fill,
        Color32::from_rgb(0x1C, 0x1F, 0x26)
    );
    assert_eq!(
        ctx.global_style().visuals.window_fill,
        Color32::from_rgb(0x1C, 0x1F, 0x26)
    );
    // 中央の領域 (トラック一覧とタイムライン) をウィンドウの背景で塗っている
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let track_list = must(fixture.app().layout().track_list, "track_list");
    assert!(
        fixture.has_rect(Color32::from_rgb(0x14, 0x16, 0x1B), |rect| {
            rect.contains_rect(timeline) && rect.contains_rect(track_list)
        }),
        "中央の領域をウィンドウの背景 #14161B で塗った矩形がない"
    );
    // トラック一覧の背景をパネルの背景で塗っている
    assert!(
        fixture.has_rect(Color32::from_rgb(0x1C, 0x1F, 0x26), |rect| rect
            == track_list),
        "トラック一覧をパネルの背景 #1C1F26 で塗った矩形がない"
    );
}

#[test]
fn c1_light_system_theme_starts_dark() {
    let fixture = Fixture::with_system_theme("c1-light", egui::Theme::Light);
    assert_dark_theme(&fixture);
}

#[test]
fn c1_dark_system_theme_starts_dark() {
    let fixture = Fixture::with_system_theme("c1-dark", egui::Theme::Dark);
    assert_dark_theme(&fixture);
}

// ---- C3〜C6: 役割の色と、役割の段の順に並べる ----

/// 「音声を読み込む」のメニューの項目の名前 (役割の表示名)。
const KARAOKE_ITEM: &str = "カラオケ音源";
const COVER_VOCAL_ITEM: &str = "歌ってみたボーカル";
const ORIGINAL_MIX_ITEM: &str = "オリジナル音源";
const ORIGINAL_VOCAL_ITEM: &str = "オリジナルボーカル";

impl Fixture {
    /// `items` の順に、メニューの項目で役割を選んで 1 つずつ読み込む。 ファイルは `role<n>.wav` (8000 Hz、
    /// モノラル、1 秒。 振幅が互いに違い、内容のハッシュも違う)。 読み込んだファイルのパスを返す。
    fn load_roles(&mut self, items: &[&str]) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let level = 1000 + index as i16 * 100;
            let path = self.tmp.write(
                &format!("role{index}.wav"),
                &wav_pcm16(1, 8000, &vec![level; 8000]),
            );
            self.start_load(item, &path);
            self.wait_jobs_and_reopen();
            paths.push(path);
        }
        assert_eq!(self.track_count(), items.len());
        paths
    }

    /// 歌ってみたボーカル、オリジナル音源、カラオケ音源、歌ってみたボーカルの順に読み込む (C4 の状態)。
    /// 表示の順は 3、1、4、2 で、どの行も読み込んだ順と違う。
    fn c4_fixture(label: &str) -> Fixture {
        let mut fixture = Fixture::new(label);
        fixture.load_roles(&[
            COVER_VOCAL_ITEM,
            ORIGINAL_MIX_ITEM,
            KARAOKE_ITEM,
            COVER_VOCAL_ITEM,
        ]);
        fixture
    }

    /// 表示の `index` 段目のレーンにある、色が `color` の縦線の個数。
    fn lane_lines(&self, color: Color32, index: usize) -> usize {
        let top = self.app().layout().lane_tops[index];
        self.lines_between(color, top, top + 96.0)
    }

    /// 表示の `index` 段目のレーンにある、色が `color` の縦線の x (タイムラインの左端から) の最小値。
    fn lane_first_line_x(&self, color: Color32, index: usize) -> Option<f32> {
        let left = must(self.app().layout().timeline, "timeline").left();
        let top = self.app().layout().lane_tops[index];
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == color
                        && points[0].x == points[1].x
                        && points
                            .iter()
                            .all(|point| point.y >= top && point.y <= top + 96.0) =>
                {
                    Some(points[0].x - left)
                }
                _ => None,
            })
            .min_by(f32::total_cmp)
    }

    /// 上端が `row_top` の行に、色 `color`、幅 4 px、高さ 96 px の帯 (行の左端) を塗っているか。
    fn has_strip(&self, color: Color32, row_top: f32) -> bool {
        let left = must(self.app().layout().track_list, "track_list").left();
        self.has_rect(color, |rect| {
            rect.left() == left
                && rect.width() == 4.0
                && rect.top() == row_top
                && rect.height() == 96.0
        })
    }
}

#[test]
fn c3_strips_and_waveforms_use_the_role_colors() {
    let mut fixture = Fixture::new("c3");
    // 読み込み順 (ドキュメントの順): CoverVocal(1)、OriginalMix(2)、OriginalVocal(3)、Karaoke(4)
    fixture.load_roles(&[
        COVER_VOCAL_ITEM,
        ORIGINAL_MIX_ITEM,
        ORIGINAL_VOCAL_ITEM,
        KARAOKE_ITEM,
    ]);
    // 表示の順: Karaoke(4)、CoverVocal(1)、OriginalMix(2)、OriginalVocal(3)
    let expected = [
        (TrackId(4), KARAOKE_COLOR),
        (TrackId(1), COVER_VOCAL_COLOR),
        (TrackId(2), ORIGINAL_MIX_COLOR),
        (TrackId(3), ORIGINAL_VOCAL_COLOR),
    ];
    assert_eq!(fixture.app().layout().track_strips, expected);
    let tops = fixture.app().layout().track_list_row_tops.clone();
    for (index, (_, color)) in expected.iter().enumerate() {
        assert!(fixture.has_strip(*color, tops[index]), "{index} 行目の帯");
        assert!(
            fixture.lane_lines(*color, index) >= 1,
            "{index} 段目のレーンの波形は役割の色"
        );
        for other in ROLE_COLORS.iter().filter(|other| *other != color) {
            assert_eq!(
                fixture.lane_lines(*other, index),
                0,
                "{index} 段目のレーンにほかの役割の色の波形はない"
            );
        }
    }

    // カラオケ音源 (表示の 1 段目) を非表示にする: 帯は変わらず、波形は描かない
    fixture.session_mut().apply(Command::SetVisible {
        track: TrackId(4),
        visible: false,
    });
    fixture.harness.run();
    assert_eq!(fixture.app().layout().track_strips, expected);
    let tops = fixture.app().layout().track_list_row_tops.clone();
    assert!(
        fixture.has_strip(KARAOKE_COLOR, tops[0]),
        "非表示でも帯は描く"
    );
    for color in ROLE_COLORS {
        assert_eq!(
            fixture.lane_lines(color, 0),
            0,
            "非表示のレーンに波形はない"
        );
    }
    // 表示しているレーンの波形は残る
    assert!(fixture.lane_lines(COVER_VOCAL_COLOR, 1) >= 1);
    assert!(fixture.lane_lines(ORIGINAL_MIX_COLOR, 2) >= 1);
    assert!(fixture.lane_lines(ORIGINAL_VOCAL_COLOR, 3) >= 1);
}

#[test]
fn c4_tracks_are_listed_by_tier() {
    let fixture = Fixture::c4_fixture("c4");
    let layout = fixture.app().layout();
    let ids: Vec<TrackId> = layout.track_rows.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [TrackId(3), TrackId(1), TrackId(4), TrackId(2)]);
    assert_eq!(layout.lane_tops.len(), 4);
    assert_eq!(layout.track_list_row_tops, layout.lane_tops);
}

#[test]
fn c5_clicks_and_drags_follow_the_display_order() {
    let mut fixture = Fixture::c4_fixture("c5");
    // 表示の 1 行目 = 3 番目に読み込んだトラック (カラオケ音源)
    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(3)));
    assert!(fixture.app().track_row_highlighted(TrackId(3)));
    assert!(!fixture.app().track_row_highlighted(TrackId(1)));
    // 表示の 3 行目 = 4 番目に読み込んだトラック (2 つ目の歌ってみたボーカル)
    fixture.click_row(2);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(4)));
    assert!(fixture.app().track_row_highlighted(TrackId(4)));
    assert!(!fixture.app().track_row_highlighted(TrackId(3)));

    // 表示の 1 段目のレーンを横にドラッグ (拡大率 100: 100 px = 1 秒 = 8000 フレーム)
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    // レーンのクリックも、見えている段のトラックを選ぶ (直前の選択は TrackId(4))
    let first_lane = fixture.lanes_pos(100.0, 48.0);
    fixture.click_at(first_lane);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(3)));
    let second_lane = fixture.lanes_pos(100.0, 96.0 + 48.0);
    fixture.click_at(second_lane);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(1)));
    let from = fixture.lanes_pos(100.0, 48.0);
    let to = fixture.lanes_pos(200.0, 48.0);
    fixture.drag(from, to);
    assert_eq!(
        fixture_offsets(&fixture),
        [
            (TrackId(1), FrameOffset(0)),
            (TrackId(2), FrameOffset(0)),
            (TrackId(3), FrameOffset(8000)),
            (TrackId(4), FrameOffset(0)),
        ]
    );

    // 表示の 3 段目 (2 つ目の歌ってみたボーカル = TrackId(4)) を 0.5 秒 (4000 フレーム) ドラッグ: そのトラックだけ変わる
    let from = fixture.lanes_pos(100.0, 2.0 * 96.0 + 48.0);
    let to = fixture.lanes_pos(150.0, 2.0 * 96.0 + 48.0);
    fixture.drag(from, to);
    assert_eq!(
        fixture_offsets(&fixture),
        [
            (TrackId(1), FrameOffset(0)),
            (TrackId(2), FrameOffset(0)),
            (TrackId(3), FrameOffset(8000)),
            (TrackId(4), FrameOffset(4000)),
        ]
    );

    // 表示の 2 段目 (1 つ目の歌ってみたボーカル = TrackId(1)) を 0.25 秒 (2000 フレーム) ドラッグ: そのトラックだけ変わる
    let from = fixture.lanes_pos(100.0, 96.0 + 48.0);
    let to = fixture.lanes_pos(125.0, 96.0 + 48.0);
    fixture.drag(from, to);
    assert_eq!(
        fixture_offsets(&fixture),
        [
            (TrackId(1), FrameOffset(2000)),
            (TrackId(2), FrameOffset(0)),
            (TrackId(3), FrameOffset(8000)),
            (TrackId(4), FrameOffset(4000)),
        ]
    );

    // レーンの描画も同じ順: 表示の 2 段目 (TrackId(1)、+25 px) と 3 段目 (TrackId(4)、+50 px) の波形の左端
    assert_eq!(fixture.lane_first_line_x(COVER_VOCAL_COLOR, 1), Some(25.0));
    assert_eq!(fixture.lane_first_line_x(COVER_VOCAL_COLOR, 2), Some(50.0));
}

impl Fixture {
    /// 描いたトラック一覧の行のトラック (上から)。
    fn row_ids(&self) -> Vec<TrackId> {
        self.app()
            .layout()
            .track_rows
            .iter()
            .map(|(id, _)| *id)
            .collect()
    }

    /// ドキュメントの順のトラックの識別子。
    fn document_ids(&self) -> Vec<TrackId> {
        self.session()
            .document()
            .tracks()
            .iter()
            .map(|track| track.id)
            .collect()
    }
}

/// ドキュメントの順の各トラックの `(識別子, 開始位置補正)`。
fn fixture_offsets(fixture: &Fixture) -> Vec<(TrackId, FrameOffset)> {
    fixture
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| (track.id, track.offset))
        .collect()
}

#[test]
fn c5b_missing_note_is_on_the_lane_of_its_track() {
    let mut fixture = Fixture::c4_fixture("c5b");
    let project = fixture.save_as("c5b-project");
    // ドキュメントの 3 番目 (カラオケ音源) の音源を消し、別のセッションで開く
    std::fs::remove_file(fixture.tmp.path().join("role2.wav")).unwrap();
    let mut opened = Fixture::new("c5b-open");
    opened.open_dir(&project);
    assert_eq!(opened.track_count(), 4);
    assert_eq!(opened.track_at(2).role, TrackRole::Karaoke);

    let layout = opened.app().layout();
    assert_eq!(
        layout.track_rows[0].0,
        TrackId(3),
        "表示の 1 段目はカラオケ音源"
    );
    let lane_top = layout.lane_tops[0];
    let row_top = layout.track_list_row_tops[0];
    let notes: Vec<f32> = opened
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text().starts_with("音源が見つかりません: ") => {
                Some(text.pos.y)
            }
            _ => None,
        })
        .collect();
    assert_eq!(notes.len(), 1, "参照切れの文は 1 つ");
    assert!(
        notes[0] >= lane_top && notes[0] < lane_top + 96.0,
        "参照切れの文 (y = {}) は表示の 1 段目のレーン (y = {lane_top}) にある",
        notes[0]
    );
    // 一覧の `参照切れ` も同じ 1 行目にある
    let labels: Vec<f32> = opened
        .harness
        .query_all_by_label("参照切れ")
        .map(|node| node.rect().center().y)
        .collect();
    assert_eq!(labels.len(), 1);
    assert!(labels[0] >= row_top && labels[0] < row_top + 96.0);
}

/// `project.json` の `"role": "..."` の並び (トラックの順)。
fn saved_roles(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join("project.json")).expect("project.json を読める");
    let marker = "\"role\": \"";
    text.match_indices(marker)
        .map(|(index, _)| {
            let rest = &text[index + marker.len()..];
            rest[..rest.find('"').expect("文字列の終わり")].to_string()
        })
        .collect()
}

#[test]
fn c6_reorder_is_display_only() {
    let mut fixture = Fixture::c4_fixture("c6");
    let project = fixture.save_as("c6-project");
    assert_eq!(
        saved_roles(&project),
        ["CoverVocal", "OriginalMix", "Karaoke", "CoverVocal"]
    );
    let document_roles: Vec<TrackRole> = fixture
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.role)
        .collect();
    assert_eq!(
        document_roles,
        [
            TrackRole::CoverVocal,
            TrackRole::OriginalMix,
            TrackRole::Karaoke,
            TrackRole::CoverVocal,
        ]
    );

    // 表示の 2 行目 (歌ってみたボーカルの段の 1 つ目 = TrackId(1)) を選んで削除する
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(1)));
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.track_count(), 3);
    assert_eq!(fixture.row_ids(), [TrackId(3), TrackId(4), TrackId(2)]);

    // Undo すると、削除したトラックが表示の元の位置に戻り、ドキュメントの順も元に戻る
    fixture.edit_menu("元に戻す");
    assert_eq!(
        fixture.row_ids(),
        [TrackId(3), TrackId(1), TrackId(4), TrackId(2)]
    );
    assert_eq!(
        fixture.document_ids(),
        [TrackId(1), TrackId(2), TrackId(3), TrackId(4)]
    );

    // やり直すと、削除した後の並びになる
    fixture.edit_menu("やり直す");
    assert_eq!(fixture.row_ids(), [TrackId(3), TrackId(4), TrackId(2)]);
}

// ---- f222: オリジナルカラオケの行 (T1) ----

#[test]
fn original_karaoke_row_shows_its_kind_and_takes_the_usual_operations() {
    let mut fixture = Fixture::new("original-karaoke-row");
    fixture.load_roles(&[KARAOKE_ITEM]);
    // このトラックを読み込む項目はないので、読み込んだ音源を指すトラックをコマンドで加える
    let source = fixture.track_at(0).source;
    assert!(fixture.session_mut().apply(Command::AddTrack {
        role: TrackRole::OriginalKaraoke,
        source,
        name: "ok".to_string(),
    }));
    fixture.harness.run();
    assert_eq!(fixture.label_count("ORIGINAL KARAOKE"), 1);
    assert_eq!(
        fixture.app().layout().track_strips,
        [
            (TrackId(1), KARAOKE_COLOR),
            (TrackId(2), ORIGINAL_KARAOKE_COLOR)
        ]
    );

    // オリジナルは、ミュートして加わる
    assert!(fixture.track_at(1).mute);
    fixture.click_button("「ok」をミュート");
    assert!(!fixture.track_at(1).mute);
    assert!(!fixture.track_at(1).solo);
    fixture.click_button("「ok」をソロ");
    assert!(fixture.track_at(1).solo);

    // 音量、名前、開始位置、削除
    let track = TrackId(2);
    for command in [
        Command::SetVolume { track, db: -6.0 },
        Command::SetName {
            track,
            name: "renamed".to_string(),
        },
        Command::SetOffset {
            track,
            samples: FrameOffset(8000),
        },
    ] {
        assert!(fixture.session_mut().apply(command.clone()), "{command:?}");
    }
    fixture.harness.run();
    let changed = fixture.track_at(1);
    assert_eq!(changed.volume_db, -6.0);
    assert_eq!(changed.name, "renamed");
    assert_eq!(changed.offset, FrameOffset(8000));
    assert!(fixture.has_label("renamed"));
    assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.label_count("ORIGINAL KARAOKE"), 0);
}

// ---- f193: 役割の段の順 (T1、T3、T5、T7) ----

#[test]
fn t1_rows_and_lanes_follow_the_tiers_as_tracks_are_loaded() {
    let mut fixture = Fixture::new("t1");
    let steps: [(&str, &[u64]); 5] = [
        (ORIGINAL_VOCAL_ITEM, &[1]),
        (COVER_VOCAL_ITEM, &[2, 1]),
        (ORIGINAL_MIX_ITEM, &[2, 1, 3]),
        (KARAOKE_ITEM, &[4, 2, 1, 3]),
        (KARAOKE_ITEM, &[4, 5, 2, 1, 3]),
    ];
    for (index, (item, expected)) in steps.into_iter().enumerate() {
        let path = fixture.tmp.write(
            &format!("t1-{index}.wav"),
            &wav_pcm16(1, 8000, &vec![1000 + index as i16 * 100; 8000]),
        );
        fixture.start_load(item, &path);
        fixture.wait_jobs_and_reopen();
        let rows: Vec<u64> = fixture.row_ids().iter().map(|id| id.0).collect();
        assert_eq!(rows, expected, "{index} 本目を読み込んだ後の行");
        let layout = fixture.app().layout();
        assert_eq!(layout.lane_tops.len(), expected.len());
        assert_eq!(layout.track_list_row_tops, layout.lane_tops);
    }
}

#[test]
fn t3_an_opened_project_uses_the_display_order_and_stays_unmodified() {
    let mut fixture = Fixture::c4_fixture("t3");
    let project = fixture.save_as("t3-project");
    let mut opened = Fixture::new("t3-open");
    opened.open_dir(&project);
    opened.harness.run_steps(5);
    assert_eq!(
        opened.row_ids(),
        [TrackId(3), TrackId(1), TrackId(4), TrackId(2)]
    );
    assert_eq!(
        opened.document_ids(),
        [TrackId(1), TrackId(2), TrackId(3), TrackId(4)]
    );
    // 保存した編集履歴 (読み込み 4 件) のままで、並べるだけでは増えず、未保存の印も付かない
    assert_eq!(opened.history(), 4);
    assert!(!opened.session().is_dirty());
}

/// 歌ってみたボーカル (1)、カラオケ音源 (2) を読み込み、拡大率 100 にそろえたもの。 表示の順は 2、1。
fn vocal_and_karaoke(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_roles(&[COVER_VOCAL_ITEM, KARAOKE_ITEM]);
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    fixture
}

#[test]
fn t5_a_press_uses_the_lanes_that_were_drawn() {
    // 描いたレーンは歌ってみたボーカルの 1 本。 描かずにやり直して、カラオケ音源が表示の一番上に入る
    let mut fixture = vocal_and_karaoke("t5-redo");
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.row_ids(), [TrackId(1)]);
    let from = fixture.lanes_pos(100.0, 48.0);
    let to = fixture.lanes_pos(200.0, 48.0);
    assert!(fixture.session_mut().redo());
    fixture.press_with(from, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(
        fixture_offsets(&fixture),
        [
            (TrackId(1), FrameOffset(8000)),
            (TrackId(2), FrameOffset(0)),
        ]
    );

    // 描いたレーンは 2 本で、一番上はカラオケ音源。 描かずに元に戻して、見えていたトラックがなくなる
    let mut fixture = vocal_and_karaoke("t5-undo");
    assert_eq!(fixture.row_ids(), [TrackId(2), TrackId(1)]);
    let from = fixture.lanes_pos(100.0, 48.0);
    let to = fixture.lanes_pos(200.0, 48.0);
    assert!(fixture.session_mut().undo());
    let history = fixture.history();
    fixture.press_with(from, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture_offsets(&fixture), [(TrackId(1), FrameOffset(0))]);
    assert_eq!(fixture.history(), history);
}

#[test]
fn t5_a_press_on_a_removed_track_stays_without_a_track() {
    // 押した時点でドキュメントにないトラックは、レーンのない領域と同じに扱う。 動かす前に戻っても動かない
    let mut fixture = vocal_and_karaoke("t5-removed");
    let from = fixture.lanes_pos(100.0, 48.0);
    let to = fixture.lanes_pos(200.0, 48.0);
    assert!(fixture.session_mut().undo());
    fixture.press_with(from, NONE);
    assert!(fixture.session_mut().redo());
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(
        fixture_offsets(&fixture),
        [(TrackId(1), FrameOffset(0)), (TrackId(2), FrameOffset(0))]
    );
}

#[test]
fn t5_a_press_right_after_a_replacement_moves_nothing() {
    // 開き直したドキュメントは同じ識別子を持つので、差し替える前に描いたレーンでは引かない
    let mut fixture = vocal_and_karaoke("t5-replace");
    let project = fixture.save_as("t5-replace-project");
    let from = fixture.lanes_pos(100.0, 48.0);
    let to = fixture.lanes_pos(200.0, 48.0);
    assert!(fixture.session_mut().open_project(project).is_some());
    // 描かずに、開くジョブの完了と差し替えまで進める
    let ctx = fixture.harness.ctx.clone();
    let deadline = Instant::now() + WAIT_LIMIT;
    while fixture.session().has_running_jobs() {
        fixture.harness.state_mut().logic_pass(&ctx, None);
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    let history = fixture.history();
    fixture.press_with(from, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(
        fixture_offsets(&fixture),
        [(TrackId(1), FrameOffset(0)), (TrackId(2), FrameOffset(0))]
    );
    assert_eq!(fixture.history(), history);
}

#[test]
fn t5_lane_drags_work_while_the_track_list_is_hidden() {
    let mut fixture = Fixture::c4_fixture("t5-hidden");
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().layout().track_list, None);
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    let from = fixture.lanes_pos(100.0, 48.0);
    let to = fixture.lanes_pos(200.0, 48.0);
    fixture.drag(from, to);
    assert_eq!(
        fixture_offsets(&fixture),
        [
            (TrackId(1), FrameOffset(0)),
            (TrackId(2), FrameOffset(0)),
            (TrackId(3), FrameOffset(8000)),
            (TrackId(4), FrameOffset(0)),
        ]
    );
}

#[test]
fn t7_loading_a_karaoke_keeps_the_selection_and_the_scroll() {
    let mut fixture = Fixture::new("t7");
    // 表示の高さ (400 px は 5 段に満たない) より多い 7 本の歌ってみたボーカル
    for _ in 0..7 {
        fixture.load_wav("t7-vocal.wav", 8000, 8000);
    }
    fixture.calibrate_default(Some(1000.0));
    fixture.click_row(2);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(3)));
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(2.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 80.0);
    let top_before = fixture.app().layout().track_list_row_tops[2];

    let path = fixture
        .tmp
        .write("t7-karaoke.wav", &wav_pcm16(1, 8000, &[2000; 8000]));
    fixture.start_load(KARAOKE_ITEM, &path);
    fixture.wait_jobs_and_reopen();

    assert_eq!(fixture.app().selected_track(), Some(TrackId(3)));
    assert_eq!(fixture.app().vertical_scroll(), 80.0);
    assert!(fixture.app().track_row_highlighted(TrackId(3)));
    // カラオケ音源 (TrackId(8)) が一番上に入り、選んでいる行は 1 段下がる
    assert_eq!(fixture.row_ids()[0], TrackId(8));
    assert_eq!(fixture.row_ids()[3], TrackId(3));
    assert_eq!(
        fixture.app().layout().track_list_row_tops[3],
        top_before + 96.0
    );
}
