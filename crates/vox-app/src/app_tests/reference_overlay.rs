//! お手本の音符の重ね表示の画面のテスト (feature doc `docs/superpowers/specs/2026-12-29-f235-reference-overlay.md` の
//! 検証項目 T1〜T10)。
//!
//! 期待値は feature doc と実装計画の literal。 場面は `app_tests/other_vocal_overlay.rs` と同じ (48000 Hz、拡大率
//! 100 px/秒、19 px/半音、縦の表示位置 880 px)。 位置は右の領域の左上から測った px で書く。 中心 6000 セントの本体は
//! y 33.5〜49.5 で、1 半音は 19 px。 お手本の音符の基本は 3.0〜4.0 秒、5900 セント (x 300〜400、y 52.5〜68.5)。

use std::collections::BTreeSet;

use egui::accesskit::Toggled;
use egui::epaint::RectShape;
use egui::{CornerRadius, PointerButton, Rect, Stroke, StrokeKind};
use vox_core::{
    AnalysisFrames, Cents, Command, FrameOffset, GroupPlacement, Note, NoteId, OriginalsPlacement,
    OutputSpan, Seconds, SongMap, SongMapPoint, SourceHash, TrackFrame, TrackId, TrackRole,
    TransposeSemitones,
};

use super::key_difference_guide::{melody, shifted};
use super::note_selection::ids;
use super::playback_paging::button_event;
use super::reference_analysis::make_reference_project;
use super::vocal_editor::{
    RATE, SCROLL_NOTCHES, frames_with_loudness, note, note_a, note_fill, rect_near,
};
use super::vocal_separation::{Scene, Setup};
use super::*;

/// お手本の色 (`#727EF4`)。
const REFERENCE: Color32 = Color32::from_rgb(0x72, 0x7E, 0xF4);
const ITEM: &str = "お手本のピッチ";

/// お手本の帯の塗り (`#727EF4` の不透明度 158)。
fn reference_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0x72, 0x7E, 0xF4, 158)
}

/// お手本の帯の枠 (1 px、不透明)。
fn reference_outline() -> Stroke {
    Stroke::new(1.0, REFERENCE)
}

/// お手本の音符。 `start` と `len` は元音源のフレーム。
fn reference_note(id: u64, start: i64, len: u64, center: f64) -> Note {
    note(id, start, len, center, 1.0)
}

/// 3.0〜4.0 秒、5900 セントのお手本の音符。
fn basic_note() -> Note {
    reference_note(21, 144_000, 48_000, 5900.0)
}

const BASIC_BOX: [f32; 4] = [300.0, 52.5, 400.0, 68.5];

impl Fixture {
    /// お手本の帯の塗りの四角を、描いた順に返す。
    fn reference_fills(&self) -> Vec<RectShape> {
        self.rect_shapes()
            .into_iter()
            .filter(|shape| shape.fill == reference_fill())
            .collect()
    }

    /// お手本の帯の枠 (塗りのない四角) を、描いた順に返す。
    fn reference_outlines(&self) -> Vec<RectShape> {
        self.rect_shapes()
            .into_iter()
            .filter(|shape| {
                shape.fill == Color32::TRANSPARENT && shape.stroke == reference_outline()
            })
            .collect()
    }

    /// お手本の帯の塗りが、右の領域の左上から測った `[left, top, right, bottom]` の `expected` と同じか。
    #[track_caller]
    pub(super) fn assert_reference(&self, expected: &[[f32; 4]], what: &str) {
        let origin = self.vocal_area().min;
        let drawn = self.reference_fills();
        assert_eq!(
            drawn.len(),
            expected.len(),
            "{what}: お手本の帯の数 {:?}",
            drawn.iter().map(|shape| shape.rect).collect::<Vec<_>>()
        );
        for (shape, [left, top, right, bottom]) in drawn.iter().zip(expected) {
            let rect = Rect::from_min_max(
                Pos2::new(origin.x + left, origin.y + top),
                Pos2::new(origin.x + right, origin.y + bottom),
            );
            assert!(
                rect_near(shape.rect, rect),
                "{what}: {:?} は {rect:?} のはず",
                shape.rect
            );
        }
        assert_eq!(
            self.reference_outlines().len(),
            expected.len(),
            "{what}: お手本の帯の枠の数"
        );
    }

    /// 歌ってみたボーカルを `covers` 本と、オリジナルボーカルを `originals` 本読み込み、表示幅 1000 px、縦の表示位置
    /// 880 px にそろえる。 解析結果はなし。 ドキュメントの順は、歌ってみたボーカル、オリジナルボーカル。
    fn reference_scene(label: &str, covers: usize, originals: usize) -> Fixture {
        let mut fixture = Fixture::new(label);
        for index in 0..covers {
            fixture.load_wav(&format!("cover{index}.wav"), RATE, RATE as usize * 10);
        }
        for index in 0..originals {
            let samples = vec![900 + index as i16; RATE as usize * 10];
            let path = fixture.tmp.write(
                &format!("original{index}.wav"),
                &wav_pcm16(1, RATE, &samples),
            );
            fixture.start_load("オリジナルボーカル", &path);
            fixture.wait_jobs_and_reopen();
        }
        fixture.calibrate_default(Some(1000.0));
        fixture.scroll_vocal_to(SCROLL_NOTCHES);
        fixture
    }

    /// 歌ってみたボーカル (音符 A) と、解析済みのオリジナルボーカル (`reference`) を 1 本ずつ持つ場面。
    fn overlay_scene(label: &str, reference: Vec<Note>) -> Fixture {
        let mut fixture = Fixture::reference_scene(label, 1, 1);
        fixture.install_analysis_on(0, vec![note_a()], None);
        fixture.install_analysis_on(1, reference, None);
        fixture.scroll_vocal_to(SCROLL_NOTCHES);
        fixture
    }

    /// 開始位置補正を `samples` にする。
    #[track_caller]
    fn place(&mut self, index: usize, samples: i64) {
        let track = self.track_id(index);
        assert!(self.session_mut().apply(Command::SetOffset {
            track,
            samples: FrameOffset(samples),
        }));
        self.harness.run();
    }

    /// 「表示」>「お手本のピッチ」を押す。
    #[track_caller]
    fn toggle_reference(&mut self) {
        self.open_menu(&["表示"]);
        let node = self
            .menu_check(ITEM)
            .filter(|node| !node.accesskit_node().is_disabled());
        assert!(node.is_some(), "「{ITEM}」は押せる");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 「表示」>「お手本のピッチ」の (有効か, チェック)。 メニューは閉じる。
    fn reference_item(&mut self) -> (bool, Option<Toggled>) {
        self.open_menu(&["表示"]);
        let checked = self.menu_checked(ITEM);
        let enabled = self
            .menu_check(ITEM)
            .is_some_and(|node| !node.accesskit_node().is_disabled());
        self.click_menu("表示");
        (enabled, checked)
    }

    /// 右の領域の図形 (右の領域で切ったもの)。
    fn area_shapes(&self) -> Vec<Shape> {
        let area = self.vocal_area();
        self.clipped_shapes()
            .into_iter()
            .filter(|(clip, _)| *clip == area)
            .map(|(_, shape)| shape)
            .collect()
    }

    /// 描いたホバーの文 (お手本と、自分の音符)。
    fn note_texts(&self) -> Vec<String> {
        self.painted_texts()
            .into_iter()
            .filter(|text| text.starts_with("お手本 ") || text.starts_with("元の高さ"))
            .collect()
    }

    /// 右の領域の左上から測った (x, y) へポインターを置いたあとのホバーの文。
    fn note_texts_at(&mut self, x: f32, y: f32) -> Vec<String> {
        let pos = self.vocal_pos(x, y);
        self.hover(pos);
        self.note_texts()
    }

    fn set_transpose(&mut self, semitones: i32) {
        assert!(TransposeSemitones::new(semitones).is_some(), "範囲の中");
        assert!(
            self.session_mut()
                .apply(Command::SetTransposeSemitones { semitones })
        );
        self.harness.run();
    }
}

// ---- T1: 役割の色 ----

#[test]
fn t1_the_original_vocal_role_color_is_the_new_blue_violet_in_the_list_the_waveform_and_the_band() {
    let mut fixture = Fixture::new("f235-t1-color");
    for (index, item) in [
        "歌ってみたボーカル",
        "オリジナル音源",
        "オリジナルボーカル",
        "カラオケ音源",
    ]
    .iter()
    .enumerate()
    {
        let level = 1000 + index as i16 * 100;
        let path = fixture.tmp.write(
            &format!("role{index}.wav"),
            &wav_pcm16(1, RATE, &vec![level; RATE as usize * 10]),
        );
        fixture.start_load(item, &path);
        fixture.wait_jobs_and_reopen();
    }
    let strips = fixture.app().layout().track_strips.clone();
    let color_of = |id: u64| {
        strips
            .iter()
            .find(|(track, _)| *track == TrackId(id))
            .map(|(_, color)| *color)
    };
    assert_eq!(color_of(3), Some(REFERENCE), "オリジナルボーカルの帯");
    assert_eq!(color_of(1), Some(Color32::from_rgb(0xFF, 0x9F, 0x45)));
    assert_eq!(color_of(2), Some(Color32::from_rgb(0xB7, 0x9C, 0xFF)));
    assert_eq!(color_of(4), Some(Color32::from_rgb(0x4F, 0xD1, 0xC5)));
    assert!(
        !fixture.vertical_lines(REFERENCE).is_empty(),
        "オリジナルボーカルの波形の縦線も同じ色"
    );
}

#[test]
fn t1_the_band_has_the_role_color_and_the_selected_stroke_stays_blue() {
    let mut fixture = Fixture::overlay_scene("f235-t1-band", vec![basic_note()]);
    let outlines = fixture.reference_outlines();
    assert_eq!(outlines.len(), 1);
    assert_eq!(outlines[0].stroke.color, REFERENCE);

    let pos = fixture.vocal_pos(150.0, 41.5);
    fixture.click_at(pos);
    let selected = Stroke::new(2.0, Color32::from_rgb(0x5B, 0xB8, 0xFF));
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .any(|shape| shape.stroke == selected),
        "選んだ音符の枠は #5BB8FF"
    );
}

// ---- T2: 見た目と順 ----

#[test]
fn t2_the_band_is_a_filled_and_outlined_rect_of_16_px_with_3_px_corners() {
    let fixture = Fixture::overlay_scene("f235-t2-look", vec![basic_note()]);
    fixture.assert_reference(&[BASIC_BOX], "基本");
    let fill = &fixture.reference_fills()[0];
    assert_eq!(fill.stroke, Stroke::NONE);
    assert_eq!(fill.corner_radius, CornerRadius::same(3));
    let outline = &fixture.reference_outlines()[0];
    assert_eq!(outline.fill, Color32::TRANSPARENT);
    assert_eq!(outline.stroke_kind, StrokeKind::Inside);
    assert_eq!(outline.corner_radius, CornerRadius::same(3));
    assert!(rect_near(outline.rect, fill.rect));
}

#[test]
fn t2_a_low_confidence_hand_decided_note_with_frames_adds_only_the_fill_and_the_outline() {
    let mut fixture = Fixture::reference_scene("f235-t2-plain", 1, 1);
    let mut weak = basic_note();
    weak.confidence = 0.2;
    weak.center.manual = Some(Cents(5900.0));
    let frames: AnalysisFrames = frames_with_loudness(|_| -30.0);
    fixture.install_analysis_on(1, vec![weak], Some(frames));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.assert_reference(&[BASIC_BOX], "信頼度が低く、手で直した音符");
    let shown = fixture.area_shapes();
    fixture.toggle_reference();
    let hidden = fixture.area_shapes();
    assert!(!hidden.is_empty());
    assert_eq!(
        shown.len(),
        hidden.len() + 2,
        "塗りと枠の 2 つだけが増える (白い線、破線、チェック、カーブは増えない)"
    );
}

#[test]
fn t2_a_muted_reference_note_is_not_drawn() {
    let mut muted = basic_note();
    muted.muted = true;
    let fixture = Fixture::overlay_scene("f235-t2-muted", vec![muted]);
    fixture.assert_reference(&[], "使わない音符");
}

#[test]
fn t2_the_reference_is_behind_the_gray_and_the_orange_notes() {
    let mut fixture = Fixture::reference_scene("f235-t2-order", 2, 1);
    let same = |id| note(id, 144_000, 48_000, 5900.0, 1.0);
    let frames = frames_with_loudness(|_| -30.0);
    fixture.install_analysis_on(0, vec![same(1)], Some(frames));
    fixture.install_analysis_on(1, vec![same(11)], None);
    fixture.install_analysis_on(2, vec![same(21)], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let shapes = fixture.area_shapes();
    let indices = |predicate: &dyn Fn(&RectShape) -> bool| -> Vec<usize> {
        shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| matches!(shape, Shape::Rect(rect) if predicate(rect)))
            .map(|(index, _)| index)
            .collect()
    };
    let reference =
        indices(&|rect| rect.fill == reference_fill() || rect.stroke == reference_outline());
    let gray_fill = Color32::from_rgba_unmultiplied(0xB4, 0xBC, 0xCC, 56);
    let gray = indices(&|rect| rect.fill == gray_fill);
    let orange = indices(&|rect| rect.fill == note_fill());
    let band = indices(&|rect| rect.stroke.color == Color32::from_rgb(0x4A, 0x50, 0x62));
    assert_eq!(
        (reference.len(), gray.len(), orange.len()),
        (2, 1, 1),
        "3 種の音符の図形"
    );
    assert!(!band.is_empty(), "前提: 無声区間の帯");
    assert!(
        band.last() < reference.first(),
        "無声区間の帯はお手本より前"
    );
    assert!(reference.last() < gray.first(), "お手本は灰青色より前");
    assert!(gray.last() < orange.first(), "灰青色は橙より前");
}

// ---- T3: 出すのは使うお手本の 1 本 ----

#[test]
fn t3_only_the_used_reference_vocal_is_drawn() {
    // 0 本
    let mut fixture = Fixture::reference_scene("f235-t3-none", 1, 0);
    fixture.install_analysis_on(0, vec![note_a()], None);
    fixture.assert_reference(&[], "オリジナルボーカル 0 本");

    // 1 本で未解析、解析済み
    let mut fixture = Fixture::reference_scene("f235-t3-one", 1, 1);
    fixture.assert_reference(&[], "1 本で未解析");
    fixture.install_analysis_on(1, vec![basic_note()], None);
    fixture.assert_reference(&[BASIC_BOX], "1 本で解析済み");

    // 2 本とも解析済み: 使う 1 本 (先頭) だけ
    let mut fixture = Fixture::reference_scene("f235-t3-two", 1, 2);
    fixture.install_analysis_on(1, vec![basic_note()], None);
    fixture.install_analysis_on(2, vec![reference_note(22, 240_000, 48_000, 5900.0)], None);
    fixture.assert_reference(&[BASIC_BOX], "2 本とも解析済み");

    // 先頭が未解析で 2 本目が解析済み
    let mut fixture = Fixture::reference_scene("f235-t3-second", 1, 2);
    fixture.install_analysis_on(2, vec![basic_note()], None);
    fixture.assert_reference(&[], "使うお手本が未解析");
}

impl Scene {
    /// 名前が `name` のトラックの位置 (ドキュメントの順) と音源。
    #[track_caller]
    fn named_track(&self, name: &str) -> (usize, SourceHash) {
        let document = self.session().document();
        let found = document
            .tracks()
            .iter()
            .position(|track| track.name == name);
        assert!(found.is_some(), "トラック「{name}」がある");
        let index = found.unwrap();
        (index, document.tracks()[index].source)
    }

    /// 音源の実体を読む。
    #[track_caller]
    fn source_bytes(&self, source: &SourceHash) -> Vec<u8> {
        let path = self
            .session()
            .registry()
            .get(source)
            .map(|s| s.path.clone());
        std::fs::read(path.expect("音源がある")).expect("読める")
    }

    /// `bytes` の WAV を `item` の役割で読み込む。
    fn load_bytes(&mut self, item: &str, name: &str, bytes: &[u8]) {
        let path = self.tmp.write(&format!("{name}.wav"), bytes);
        self.start_load(item, &path);
        self.wait_jobs_and_reopen();
    }
}

#[test]
fn t3_the_band_switches_without_a_new_version_when_the_separation_mark_is_attached() {
    // 同じ原曲を分離して、分離したボーカルとカラオケの WAV を写しておく
    let (vocals, instrumental) = {
        let mut source = Setup::new().launch("f235-t3-mark-source");
        source.load_original("song");
        source.wait_jobs_and_reopen();
        let vocals = source.track_at(1).source;
        let instrumental = source.track_at(2).source;
        (
            source.source_bytes(&vocals),
            source.source_bytes(&instrumental),
        )
    };
    let mut scene = Setup::new().manual_only().launch("f235-t3-mark");
    scene.load_wav("cover.wav", RATE, RATE as usize * 10);
    scene.load_bytes("オリジナルボーカル", "copy", &vocals);
    scene.load_as("オリジナルボーカル", "prepared");
    scene.load_bytes("カラオケ音源", "instrumental", &instrumental);
    scene.load_original("song");
    // 「オリジナルカラオケ」は読み込めないので、役割を替えた版を積む。 分離の結果と同じ音源のトラックが先にあると、
    // 分離の反映は版を変えない
    let (index, _) = scene.named_track("instrumental");
    let mut track = (*scene.track_at(index)).clone();
    track.role = TrackRole::OriginalKaraoke;
    let document = scene
        .session()
        .committed_document()
        .with_track_replaced(track)
        .expect("トラックがある");
    scene.session_mut().push_version_for_test(document);
    scene.harness.run();
    scene.calibrate_default(Some(1000.0));
    assert_eq!(scene.app().viewport().pixels_per_second, 100.0, "前提");
    let (copy, _) = scene.named_track("copy");
    let (prepared, _) = scene.named_track("prepared");
    // どちらも 44100 Hz。 3.0〜4.0 秒と、5.0〜6.0 秒
    scene.install_analysis_on(
        copy,
        vec![reference_note(21, 132_300, 44_100, 5900.0)],
        None,
    );
    scene.install_analysis_on(
        prepared,
        vec![reference_note(22, 220_500, 44_100, 5900.0)],
        None,
    );
    scene.scroll_vocal_to(SCROLL_NOTCHES);
    scene.assert_reference(&[BASIC_BOX], "分離の前は、先頭の別に用意したボーカル");
    let history = scene.history();

    scene.press_separate();
    scene.wait_jobs_and_reopen();

    assert_eq!(scene.history(), history, "前提: 版は変わらない");
    scene.assert_reference(
        &[[500.0, 52.5, 600.0, 68.5]],
        "分離の印が付いて、使うお手本が替わった",
    );
}

#[test]
fn t3_a_reference_with_a_missing_source_is_still_drawn() {
    let mut fixture = Fixture::new("f235-t3-missing");
    let original = fixture.tmp.write(
        "original.wav",
        &wav_pcm16(1, RATE, &vec![900i16; RATE as usize * 10]),
    );
    let project = make_reference_project(&fixture.tmp, &[&original]);
    std::fs::remove_file(&original).unwrap();
    fixture.open_dir(&project);
    fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
    fixture.calibrate_default(Some(1000.0));
    let source = fixture.track_at(0).source;
    assert_eq!(fixture.track_at(0).role, TrackRole::OriginalVocal);
    assert!(
        fixture.session().registry().missing(&source).is_some(),
        "前提: 参照切れ"
    );
    fixture.install_analysis_on(0, vec![basic_note()], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.assert_reference(&[BASIC_BOX], "参照切れ");
}

// ---- T4: 位置 ----

#[test]
fn t4_without_a_map_the_band_follows_the_reference_offset_only() {
    let mut fixture = Fixture::overlay_scene("f235-t4-offset", vec![basic_note()]);
    fixture.assert_reference(&[BASIC_BOX], "開始位置 0");
    fixture.place(1, 24000);
    fixture.assert_reference(&[[350.0, 52.5, 450.0, 68.5]], "開始位置 24000");

    // 自分の歌の開始位置と、自分の音符の手で決めたタイミングを変えても動かない
    fixture.place(0, 48000);
    let mut moved = note_a();
    moved.timing.manual = Some(OutputSpan {
        start: TrackFrame(96_000),
        len: vox_core::FrameCount(24_000),
    });
    fixture.install_analysis_on(0, vec![moved], None);
    fixture.assert_reference(&[[350.0, 52.5, 450.0, 68.5]], "自分の歌を動かした");
}

/// カラオケ音源、オリジナル音源、別に用意したオリジナルボーカル、歌ってみたボーカルの場面。 お手本の音符は
/// `reference`。 ドキュメントの順に 0〜3。
fn group_scene(label: &str, reference: Vec<Note>) -> Fixture {
    let mut fixture = Fixture::new(label);
    for (index, item) in [
        "カラオケ音源",
        "オリジナル音源",
        "オリジナルボーカル",
        "歌ってみたボーカル",
    ]
    .iter()
    .enumerate()
    {
        let level = 1000 + index as i16 * 100;
        let path = fixture.tmp.write(
            &format!("group{index}.wav"),
            &wav_pcm16(1, RATE, &vec![level; RATE as usize * 10]),
        );
        fixture.start_load(item, &path);
        fixture.wait_jobs_and_reopen();
    }
    fixture.calibrate_default(Some(1000.0));
    fixture.install_analysis_on(2, reference, None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

impl Fixture {
    /// 組の開始位置を `start` 秒にして、曲の時間の対応 (0, 0)(10, 20) を入れる。
    #[track_caller]
    fn align_originals(&mut self, start: f64) {
        let song = self.track_at(1).source;
        let karaoke = self.track_at(0).source;
        let points = [(0.0, 0.0), (10.0, 20.0)]
            .map(|(source, mapped)| SongMapPoint {
                source: Seconds(source),
                mapped: Seconds(mapped),
            })
            .to_vec();
        let map = SongMap::new(song, karaoke, points).expect("対応");
        assert!(self.session_mut().apply(Command::AlignOriginals {
            placement: OriginalsPlacement {
                song,
                group: Some(GroupPlacement {
                    start: Seconds(start),
                    song_map: Some(map),
                }),
                vocals: Vec::new(),
            },
        }));
        self.harness.run();
    }
}

#[test]
fn t4_with_a_map_the_start_and_the_length_follow_the_song_time() {
    let mut fixture = group_scene(
        "f235-t4-map",
        vec![reference_note(21, 48_000, 48_000, 5900.0)],
    );
    fixture.assert_reference(&[[100.0, 52.5, 200.0, 68.5]], "対応の前");
    fixture.align_originals(0.0);
    fixture.assert_reference(&[[200.0, 52.5, 400.0, 68.5]], "対応 (0,0)(10,20)");
}

#[test]
fn t4_the_band_follows_a_group_drag_and_returns_on_undo() {
    let mut fixture = group_scene("f235-t4-drag", vec![basic_note()]);
    fixture.assert_reference(&[BASIC_BOX], "ドラッグの前");
    // 表示の順は、カラオケ音源、歌ってみたボーカル、オリジナル音源、オリジナルボーカル。 オリジナル音源のレーンを
    // 0.5 秒動かす
    let from = fixture.lane_pos(100.0, 2);
    let to = fixture.lane_pos(150.0, 2);
    fixture.press_with(from, NONE);
    fixture.pointer_to(to);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "前提: ドラッグ中");
    fixture.assert_reference(&[[350.0, 52.5, 450.0, 68.5]], "ドラッグ中の仮の版");
    fixture.button_up(to, PointerButton::Primary);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction(), "前提: 確定した");
    fixture.assert_reference(&[[350.0, 52.5, 450.0, 68.5]], "離した直後");
    fixture.ctrl_z();
    fixture.assert_reference(&[BASIC_BOX], "元に戻す");

    // ドラッグの途中で取り消すと、元の位置に戻る。 離しても動かない
    fixture.press_with(from, NONE);
    fixture.pointer_to(to);
    fixture.harness.run();
    fixture.assert_reference(&[[350.0, 52.5, 450.0, 68.5]], "もう一度のドラッグ中");
    fixture.session_mut().discard_transaction();
    fixture.harness.run();
    fixture.assert_reference(&[BASIC_BOX], "途中で取り消した");
    fixture.button_up(to, PointerButton::Primary);
    fixture.harness.run();
    fixture.assert_reference(&[BASIC_BOX], "取り消した後に離した");
}

/// 右の領域の左端からの x の範囲が `expected` の帯が 1 つ (`None` はなし)。
#[track_caller]
fn assert_edge(fixture: &Fixture, expected: Option<(f32, f32)>, what: &str) {
    match expected {
        Some((left, right)) => {
            // 帯は領域の外の 8 px で切る
            let clipped = [left.max(-8.0), 52.5, right.min(1008.0), 68.5];
            fixture.assert_reference(&[clipped], what);
        }
        None => fixture.assert_reference(&[], what),
    }
}

#[test]
fn t4_edges_without_a_map() {
    // お手本は 1.0〜2.0 秒。 開始位置補正で端に置く
    let mut fixture = Fixture::overlay_scene(
        "f235-t4-edges",
        vec![reference_note(21, 48_000, 48_000, 5900.0)],
    );
    assert!((fixture.vocal_area().width() - 1000.0).abs() < 1e-3);
    for (samples, expected, what) in [
        (-72_000, Some((-50.0, 50.0)), "左端をまたぐ"),
        (-96_000, None, "終わりがちょうど左端"),
        (-95_520, Some((-99.0, 1.0)), "1 px 内側に入る (左)"),
        (408_000, Some((950.0, 1050.0)), "右端をまたぐ"),
        (432_000, None, "始まりがちょうど右端"),
        (431_520, Some((999.0, 1099.0)), "1 px 内側に入る (右)"),
    ] {
        fixture.place(1, samples);
        assert_edge(&fixture, expected, what);
    }
}

#[test]
fn t4_edges_with_a_map() {
    // 対応で 1.0〜2.0 秒の音符は、組の開始位置の 2.0〜4.0 秒後に出る
    let mut fixture = group_scene(
        "f235-t4-map-edges",
        vec![reference_note(21, 48_000, 48_000, 5900.0)],
    );
    for (start, expected, what) in [
        (-3.0, Some((-100.0, 100.0)), "左端をまたぐ"),
        (-4.0, None, "終わりがちょうど左端"),
        (-3.99, Some((-199.0, 1.0)), "1 px 内側に入る (左)"),
        (7.0, Some((900.0, 1100.0)), "右端をまたぐ"),
        (8.0, None, "始まりがちょうど右端"),
        (7.99, Some((999.0, 1199.0)), "1 px 内側に入る (右)"),
    ] {
        fixture.align_originals(start);
        assert_edge(&fixture, expected, what);
    }
}

#[test]
fn t4_a_reference_of_another_sample_rate_is_placed_by_seconds() {
    let mut fixture = Fixture::reference_scene("f235-t4-rate", 1, 0);
    fixture.install_analysis_on(0, vec![note_a()], None);
    let path = fixture
        .tmp
        .write("original.wav", &wav_pcm16(1, 44100, &vec![900i16; 441_000]));
    fixture.start_load("オリジナルボーカル", &path);
    fixture.wait_jobs_and_reopen();
    fixture.calibrate_default(Some(1000.0));
    fixture.install_analysis_on(1, vec![reference_note(21, 132_300, 44_100, 5900.0)], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.assert_reference(&[BASIC_BOX], "44100 Hz のお手本");
}

// ---- T5: 高さ ----

#[test]
fn t5_the_manual_transpose_is_added_and_none_is_zero() {
    let mut fixture = Fixture::overlay_scene("f235-t5-manual", vec![basic_note()]);
    assert!(fixture.session().effective_transpose().is_none(), "前提");
    fixture.assert_reference(&[BASIC_BOX], "移調量なし");
    for (semitones, top) in [(-1, 71.5), (0, 52.5), (1, 33.5)] {
        fixture.set_transpose(semitones);
        fixture.assert_reference(
            &[[300.0, top, 400.0, top + 16.0]],
            &format!("移調量 {semitones}"),
        );
    }
}

#[test]
fn t5_the_transpose_is_added_to_a_hand_decided_pitch() {
    let mut decided = basic_note();
    decided.center.manual = Some(Cents(6000.0));
    let mut fixture = Fixture::overlay_scene("f235-t5-hand", vec![decided]);
    fixture.set_transpose(1);
    fixture.assert_reference(&[[300.0, 14.5, 400.0, 30.5]], "手で直した高さに足す");
}

#[test]
fn t5_the_estimated_transpose_is_added() {
    let mut fixture = Fixture::reference_scene("f235-t5-estimate", 1, 0);
    let path = fixture
        .tmp
        .write("original.wav", &wav_pcm16(1, 44100, &vec![900i16; 441_000]));
    fixture.start_load("オリジナルボーカル", &path);
    fixture.wait_jobs_and_reopen();
    fixture.calibrate_default(Some(1000.0));
    // 自分の歌はお手本より 1 半音高い
    for (index, analysis) in [(0, shifted(100.0)), (1, melody())] {
        let id = fixture.track_id(index);
        let document = fixture
            .session()
            .committed_document()
            .with_track_analysis(id, Some(analysis))
            .expect("トラックがある");
        fixture.session_mut().push_version_for_test(document);
    }
    fixture.harness.run();
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let semitones = fixture
        .session()
        .effective_transpose()
        .map(|value| value.semitones().get());
    assert_eq!(semitones, Some(1), "前提: 推定値は ＋1");
    let first = fixture.reference_fills().first().map(|shape| shape.rect);
    let origin = fixture.vocal_area().min;
    // 最初の音符は 0〜0.5 秒の 6000 セント。 ＋1 で 6100 セント (y 14.5〜30.5)
    let expected = Rect::from_min_max(
        Pos2::new(origin.x, origin.y + 14.5),
        Pos2::new(origin.x + 50.0, origin.y + 30.5),
    );
    assert!(
        first.is_some_and(|rect| rect_near(rect, expected)),
        "{first:?} は {expected:?} のはず"
    );
}

#[test]
fn t5_a_note_transposed_out_of_the_view_is_not_drawn() {
    // C8 (10800 セント) は、上端まで送ると y 1.5〜17.5
    let mut fixture = Fixture::overlay_scene(
        "f235-t5-out",
        vec![reference_note(21, 144_000, 48_000, 10_800.0)],
    );
    fixture.scroll_vocal_to(0);
    fixture.assert_reference(&[[300.0, 1.5, 400.0, 17.5]], "範囲の中");
    fixture.set_transpose(1);
    fixture.assert_reference(&[], "範囲の外");
    fixture.set_transpose(24);
    fixture.assert_reference(&[], "範囲の外 (＋24)");
}

// ---- T6: オンとオフ、非表示、ミュート ----

#[test]
fn t6_the_item_starts_checked_and_toggles_the_band() {
    let mut fixture = Fixture::overlay_scene("f235-t6-toggle", vec![basic_note()]);
    assert_eq!(fixture.reference_item(), (true, Some(Toggled::True)));
    fixture.assert_reference(&[BASIC_BOX], "起動時");
    fixture.toggle_reference();
    assert_eq!(fixture.reference_item(), (true, Some(Toggled::False)));
    fixture.assert_reference(&[], "オフ");
    fixture.toggle_reference();
    assert_eq!(fixture.reference_item(), (true, Some(Toggled::True)));
    fixture.assert_reference(&[BASIC_BOX], "もう一度でオン");
}

#[test]
fn t6_the_item_can_be_switched_without_a_reference() {
    let mut fixture = Fixture::new("f235-t6-empty");
    assert_eq!(fixture.reference_item(), (true, Some(Toggled::True)));
    fixture.toggle_reference();
    assert_eq!(fixture.reference_item(), (true, Some(Toggled::False)));
}

#[test]
fn t6_the_value_is_not_saved_and_survives_new_and_open_without_a_change() {
    let mut fixture = Fixture::overlay_scene("f235-t6-save", vec![basic_note()]);
    let project = fixture.save_as("shown");
    let shown = std::fs::read_to_string(project.join("project.json")).expect("project.json");
    let history = fixture.history();

    fixture.toggle_reference();
    assert!(!fixture.session().is_dirty(), "未保存の変更にならない");
    assert_eq!(fixture.history(), history);
    let hidden = fixture.save_as("hidden");
    let hidden = std::fs::read_to_string(hidden.join("project.json")).expect("project.json");
    assert_eq!(shown, hidden, "オンとオフで、保存する中身は変わらない");

    fixture.file_item("新規プロジェクト");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 0, "前提: 新規");
    assert_eq!(
        fixture.reference_item(),
        (true, Some(Toggled::False)),
        "新規"
    );
    fixture.open_dir(&project);
    assert_eq!(fixture.track_count(), 2, "前提: 開いた");
    assert_eq!(
        fixture.reference_item(),
        (true, Some(Toggled::False)),
        "開く"
    );
}

#[test]
fn t6_hiding_the_reference_track_removes_the_band_but_mute_and_solo_do_not() {
    let mut fixture = Fixture::overlay_scene("f235-t6-track", vec![basic_note()]);
    let cover = fixture.track_id(0);
    let reference = fixture.track_id(1);
    let apply = |fixture: &mut Fixture, command| {
        assert!(fixture.session_mut().apply(command));
        fixture.harness.run();
    };
    apply(
        &mut fixture,
        Command::SetVisible {
            track: reference,
            visible: false,
        },
    );
    fixture.assert_reference(&[], "非表示");
    apply(
        &mut fixture,
        Command::SetVisible {
            track: reference,
            visible: true,
        },
    );
    // オリジナルボーカルは、読み込んだときからミュートである
    assert!(fixture.track_at(1).mute);
    fixture.assert_reference(&[BASIC_BOX], "ミュート");
    apply(
        &mut fixture,
        Command::SetMute {
            track: reference,
            on: false,
        },
    );
    fixture.assert_reference(&[BASIC_BOX], "ミュートなし");
    apply(
        &mut fixture,
        Command::SetSolo {
            track: cover,
            on: true,
        },
    );
    fixture.assert_reference(&[BASIC_BOX], "ほかのトラックのソロ");
}

// ---- T7: ホバーの音名 ----

#[test]
fn t7_the_text_names_the_pitch_with_the_transpose() {
    let mut fixture = Fixture::overlay_scene("f235-t7-name", vec![basic_note()]);
    assert_eq!(fixture.note_texts_at(350.0, 60.0), ["お手本 B3"]);
    fixture.set_transpose(1);
    assert_eq!(fixture.note_texts_at(350.0, 41.5), ["お手本 C4"]);
}

#[test]
fn t7_a_hand_decided_pitch_shows_the_analyzed_and_the_current_name() {
    let mut decided = basic_note();
    decided.center.manual = Some(Cents(6100.0));
    let mut fixture = Fixture::overlay_scene("f235-t7-hand", vec![decided]);
    assert_eq!(fixture.note_texts_at(350.0, 22.0), ["お手本 B3 → C#4"]);
}

#[test]
fn t7_the_deviation_is_written_from_5_cents() {
    for (center, expected) in [(5904.0, "お手本 B3"), (5905.0, "お手本 B3 +0.1")] {
        let mut fixture = Fixture::overlay_scene(
            "f235-t7-deviation",
            vec![reference_note(21, 144_000, 48_000, center)],
        );
        assert_eq!(fixture.note_texts_at(350.0, 60.0), [expected], "{center}");
    }
}

#[test]
fn t7_the_own_note_wins_and_the_gray_note_does_not_hide_the_reference() {
    // 自分の音符がお手本と重なる
    let mut fixture = Fixture::overlay_scene("f235-t7-own", vec![basic_note()]);
    fixture.install_analysis_on(0, vec![note(1, 144_000, 48_000, 5900.0, 1.0)], None);
    assert_eq!(fixture.note_texts_at(350.0, 60.0), ["元の高さ B3"]);

    // 灰青色の半透明の音符がお手本と重なる
    let mut fixture = Fixture::reference_scene("f235-t7-gray", 2, 1);
    fixture.install_analysis_on(0, vec![note_a()], None);
    fixture.install_analysis_on(1, vec![note(11, 144_000, 48_000, 5900.0, 1.0)], None);
    fixture.install_analysis_on(2, vec![basic_note()], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(fixture.note_texts_at(350.0, 60.0), ["お手本 B3"]);
}

#[test]
fn t7_no_text_for_an_unused_note_or_when_off_or_hidden() {
    let mut muted = basic_note();
    muted.muted = true;
    let mut fixture = Fixture::overlay_scene("f235-t7-muted", vec![muted]);
    assert_eq!(fixture.note_texts_at(350.0, 60.0), Vec::<String>::new());

    let mut fixture = Fixture::overlay_scene("f235-t7-off", vec![basic_note()]);
    assert_eq!(fixture.note_texts_at(350.0, 60.0), ["お手本 B3"]);
    fixture.toggle_reference();
    assert_eq!(fixture.note_texts_at(350.0, 60.0), Vec::<String>::new());
    fixture.toggle_reference();
    let track = fixture.track_id(1);
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: false,
    }));
    fixture.harness.run();
    assert_eq!(fixture.note_texts_at(350.0, 60.0), Vec::<String>::new());
}

#[test]
fn t7_no_text_while_a_button_is_down_or_under_the_note_menu() {
    let mut fixture = Fixture::overlay_scene(
        "f235-t7-pressed",
        vec![reference_note(21, 72_000, 48_000, 5900.0)],
    );
    assert_eq!(fixture.note_texts_at(175.0, 60.0), ["お手本 B3"]);
    let pos = fixture.vocal_pos(175.0, 60.0);
    fixture.button_down(pos, PointerButton::Primary);
    assert_eq!(fixture.note_texts(), Vec::<String>::new(), "押している間");
    fixture.button_up(pos, PointerButton::Primary);
    fixture.harness.run();

    // 自分の音符を右クリックしてメニューを開き、メニューの下になるお手本に重ねる
    let own = fixture.vocal_pos(125.0, 41.5);
    fixture.pointer_to(own);
    fixture.frame_with(vec![button_event(own, PointerButton::Secondary, true)]);
    fixture.frame_with(vec![button_event(own, PointerButton::Secondary, false)]);
    fixture.harness.run();
    assert!(
        egui::Popup::is_any_open(&fixture.harness.ctx),
        "前提: メニューが開いた"
    );
    assert_eq!(
        fixture.note_texts_at(175.0, 60.0),
        Vec::<String>::new(),
        "メニューの下"
    );
}

#[test]
fn t7_the_text_is_shown_while_the_target_has_no_analysis() {
    let mut fixture = Fixture::reference_scene("f235-t7-no-analysis", 1, 1);
    fixture.install_analysis_on(1, vec![basic_note()], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert!(fixture.track_at(0).analysis.is_none(), "前提: 未解析");
    fixture.assert_reference(&[BASIC_BOX], "表示対象が未解析でも出る");
    assert_eq!(fixture.note_texts_at(350.0, 60.0), ["お手本 B3"]);
}

// ---- T8: 歌ってみたボーカルがないとき ----

const ROW_WHITE: Color32 = Color32::from_rgb(0x19, 0x1C, 0x22);
const KEY_WHITE: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const LOUDNESS_BACKGROUND: Color32 = Color32::from_rgb(0x0E, 0x10, 0x14);

/// 歌ってみたボーカルがなく、解析済みのオリジナルボーカル (`reference`) が 1 本の場面。 縦の表示位置は 880 px。
fn reference_only_scene(label: &str, reference: Vec<Note>) -> Fixture {
    let mut fixture = Fixture::reference_scene(label, 0, 1);
    fixture.install_analysis_on(0, reference, Some(frames_with_loudness(|_| -30.0)));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

impl Fixture {
    /// `rect` で切って描いた図形。 `rect` がなければ空。
    fn shapes_clipped_to(&self, rect: Option<Rect>) -> Vec<Shape> {
        self.clipped_shapes()
            .into_iter()
            .filter(|(clip, _)| Some(*clip) == rect)
            .map(|(_, shape)| shape)
            .collect()
    }

    /// ボーカル編集の中身 (右の領域、左の列、声の大きさの欄) の図形の数。
    fn editor_shape_counts(&self) -> [usize; 4] {
        let layout = self.app().layout();
        [
            layout.vocal_editor_area,
            layout.vocal_editor_keys,
            layout.loudness_graph,
            layout.loudness_graph_keys,
        ]
        .map(|rect| self.shapes_clipped_to(rect).len())
    }

    /// 右の領域の C4 の段 (y 32〜51) の塗りの数と、左の列の C4 の鍵の数。
    fn c4_row_and_key(&self) -> (usize, usize) {
        let count = |rect: Option<Rect>, color: Color32| {
            let area = self.vocal_area();
            self.shapes_clipped_to(rect)
                .into_iter()
                .filter(|shape| {
                    matches!(shape, Shape::Rect(shape) if shape.fill == color
                        && (shape.rect.top() - area.top() - 32.0).abs() < 1e-3
                        && (shape.rect.bottom() - area.top() - 51.0).abs() < 1e-3)
                })
                .count()
        };
        (
            count(self.app().layout().vocal_editor_area, ROW_WHITE),
            count(self.app().layout().vocal_editor_keys, KEY_WHITE),
        )
    }

    /// 右の領域の上端から下端まで引いた、小節と拍の線の数。
    fn editor_grid_lines(&self) -> usize {
        let area = self.vocal_area();
        self.grid_segments()
            .into_iter()
            .filter(|(points, _, _)| {
                (points[0].y - area.top()).abs() < 1e-3
                    && (points[1].y - area.bottom()).abs() < 1e-3
            })
            .count()
    }

    /// 右の領域の再生位置の線の、右の領域の左端からの x。
    fn editor_playhead(&self) -> Vec<f32> {
        let area = self.vocal_area();
        self.shapes_clipped_to(Some(area))
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == crate::timeline::PLAYHEAD_COLOR =>
                {
                    Some(points[0].x - area.left())
                }
                _ => None,
            })
            .collect()
    }
}

#[test]
fn t8_without_a_cover_vocal_the_keys_rows_lines_band_and_playhead_are_drawn() {
    let mut fixture = reference_only_scene("f235-t8-draw", vec![basic_note()]);
    fixture.set_tempo_120();
    fixture.session_mut().seek(Seconds(2.0));
    fixture.harness.run();
    assert_eq!(fixture.c4_row_and_key(), (1, 1), "段と鍵盤");
    // 120 BPM、100 px/秒、幅 1000 px: 拍は 50 px ごとに 20 本
    assert_eq!(fixture.editor_grid_lines(), 20, "小節と拍の線");
    fixture.assert_reference(&[BASIC_BOX], "お手本の帯");
    assert_eq!(fixture.editor_playhead(), [200.0], "再生位置");
}

#[test]
fn t8_the_hover_wheels_and_middle_click_work_without_a_cover_vocal() {
    let mut fixture = reference_only_scene("f235-t8-input", vec![basic_note()]);
    assert_eq!(fixture.note_texts_at(350.0, 60.0), ["お手本 B3"]);

    let pos = fixture.vocal_pos(500.0, 100.0);
    fixture.click_stepping(pos, PointerButton::Middle);
    fixture.harness.run();
    assert_eq!(fixture.app().playhead(), Seconds(5.0), "中クリック");

    fixture.hover(pos);
    fixture.lines(1.0, NONE);
    assert_eq!(fixture.app().vocal_editor().axis.scroll_px(), 920.0, "縦");
    fixture.lines(1.0, ALT);
    assert_close(
        fixture.app().vocal_editor().axis.px_per_semitone(),
        15.2,
        "Alt",
    );
    // 奥へ 4 段 = 2 倍
    fixture.lines(-4.0, CTRL);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0, "Ctrl");
    let before = fixture.app().viewport().start_sec;
    fixture.lines(1.0, SHIFT);
    assert!(
        fixture.app().viewport().start_sec.0 > before.0,
        "横: {before:?} から {:?}",
        fixture.app().viewport().start_sec
    );
}

#[test]
fn t8_the_loudness_band_is_empty_and_can_be_hidden() {
    let mut fixture = reference_only_scene("f235-t8-loudness", vec![basic_note()]);
    let graph = fixture.app().layout().loudness_graph;
    let shapes = fixture.shapes_clipped_to(graph);
    assert!(graph.is_some(), "欄がある");
    assert!(
        matches!(shapes.first(), Some(Shape::Rect(rect)) if rect.fill == LOUDNESS_BACKGROUND),
        "背景: {shapes:?}"
    );
    assert!(
        !shapes.iter().any(|shape| matches!(shape, Shape::Mesh(_))),
        "グラフは描かない"
    );
    assert!(fixture.painted_texts().contains(&"音量".to_string()));

    fixture.choose_menu_check("表示", "声の大きさ");
    assert_eq!(fixture.app().layout().loudness_graph, None);
    assert!(!fixture.painted_texts().contains(&"音量".to_string()));
    fixture.assert_reference(&[BASIC_BOX], "欄を隠しても帯は出る");
}

#[test]
fn t8_without_a_condition_the_editor_is_as_without_an_original_vocal() {
    let mut empty = Fixture::new("f235-t8-empty");
    empty.calibrate_default(Some(1000.0));
    assert_eq!(empty.editor_shape_counts(), [0; 4], "前提: 何もない");

    let mut fixture = Fixture::reference_scene("f235-t8-unanalyzed", 0, 1);
    assert_eq!(fixture.editor_shape_counts(), [0; 4], "未解析");
    fixture.install_analysis_on(0, vec![basic_note()], None);
    assert!(
        fixture.editor_shape_counts().iter().all(|count| *count > 0),
        "対照: 条件を満たせば 4 か所に描く"
    );
    fixture.toggle_reference();
    assert_eq!(fixture.editor_shape_counts(), [0; 4], "オフ");
    fixture.toggle_reference();
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: false,
    }));
    fixture.harness.run();
    assert_eq!(fixture.editor_shape_counts(), [0; 4], "非表示");
}

#[test]
fn t8_with_only_unused_reference_notes_the_rows_and_lines_are_drawn() {
    let mut muted = basic_note();
    muted.muted = true;
    let mut fixture = reference_only_scene("f235-t8-muted", vec![muted]);
    fixture.set_tempo_120();
    assert_eq!(fixture.c4_row_and_key(), (1, 1), "段と鍵盤");
    assert_eq!(fixture.editor_grid_lines(), 20, "小節と拍の線");
    fixture.assert_reference(&[], "帯はない");
}

#[test]
fn t8_with_a_cover_vocal_only_the_band_is_added() {
    let mut fixture = Fixture::overlay_scene("f235-t8-one", vec![basic_note()]);
    fixture.install_analysis_on(0, vec![note_a()], Some(frames_with_loudness(|_| -30.0)));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.assert_reference(&[BASIC_BOX], "帯");
    // 左の列、声の大きさの欄、欄の左の列
    let beside_area = |fixture: &Fixture| {
        let layout = fixture.app().layout();
        [
            layout.vocal_editor_keys,
            layout.loudness_graph,
            layout.loudness_graph_keys,
        ]
        .map(|rect| fixture.shapes_clipped_to(rect))
    };
    let shown_beside = beside_area(&fixture);
    assert!(
        shown_beside.iter().all(|shapes| !shapes.is_empty()),
        "前提: 3 か所に描く"
    );
    let shown = fixture.area_shapes();
    let without_band: Vec<Shape> = shown
        .into_iter()
        .filter(|shape| {
            !matches!(shape, Shape::Rect(rect)
                if rect.fill == reference_fill() || rect.stroke == reference_outline())
        })
        .collect();
    fixture.toggle_reference();
    assert_eq!(without_band, fixture.area_shapes());
    assert_eq!(shown_beside, beside_area(&fixture), "右の領域の外は同じ");
}

// ---- T9: 歌ってみたボーカルがない間の縦の位置 ----

/// ステータス表示がプロジェクトの名前の行だけのときの、ステータス表示の高さ。 歌ってみたボーカルのある画面で測る
/// (ない画面には、再生のサンプルレートの行が増える)。
fn name_only_status_height() -> f64 {
    let mut fixture = Fixture::new("f235-t9-status");
    fixture.load_wav("cover.wav", RATE, RATE as usize);
    fixture.status_height()
}

impl Fixture {
    /// 音高 `cents` が、合わせる高さの中央にある。 合わせる高さは、ステータス表示がプロジェクトの名前の行だけのときの
    /// 音符の領域の高さ (`name_only` はそのときのステータス表示の高さ。 f175)。 画面の矩形の丸めの分だけ許す。
    #[track_caller]
    fn assert_fitted_to(&self, cents: f64, name_only: f64, what: &str) {
        let height = f64::from(self.vocal_area().height()) + self.status_height() - name_only;
        let y = self.app().vocal_editor().axis.cents_to_y(Cents(cents));
        assert!(
            (y - height / 2.0).abs() <= 0.0625,
            "{what}: {cents} セントの y {y}、合わせる高さの中央 {}",
            height / 2.0
        );
    }

    /// 縦にスクロールして、合わせた位置から離す。 返すのは離した後の縦の表示位置。
    fn scroll_away_by_two_notches(&mut self) -> f64 {
        let before = self.app().vocal_editor().axis.scroll_px();
        self.harness
            .state_mut()
            .vocal_editor_mut()
            .axis
            .scroll_by_notches(2);
        self.harness.run();
        let after = self.app().vocal_editor().axis.scroll_px();
        assert_eq!(after, before + 80.0, "前提: 離した");
        after
    }

    #[track_caller]
    fn assert_scroll(&self, expected: f64, what: &str) {
        assert_eq!(
            self.app().vocal_editor().axis.scroll_px(),
            expected,
            "{what}: 縦に動いた"
        );
    }

    /// `index` 番目のトラックを、行を選んで「トラックを削除」で消す。
    fn delete_track_at(&mut self, id: TrackId) {
        self.select_row(id);
        self.track_menu("トラックを削除");
        self.harness.run();
    }
}

/// 中心 `cents` の、3.0〜4.0 秒の音符 1 個。
fn one_at(cents: f64) -> Vec<Note> {
    vec![reference_note(21, 144_000, 48_000, cents)]
}

/// 歌ってみたボーカルを 1 本、後から読み込む。 返すのはその識別子。
fn load_cover(fixture: &mut Fixture) -> TrackId {
    let count = fixture.track_count();
    fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
    assert_eq!(fixture.track_at(count).role, TrackRole::CoverVocal, "前提");
    fixture.track_id(count)
}

#[test]
fn t9_the_first_reference_notes_are_fitted_once_and_then_the_position_is_kept() {
    let name_only = name_only_status_height();
    let mut fixture = Fixture::reference_scene("f235-t9-once", 0, 1);
    fixture.assert_scroll(880.0, "前提: お手本が出る前は、そのまま");
    fixture.install_analysis_on(0, one_at(7200.0), None);
    fixture.assert_fitted_to(7200.0, name_only, "初めて出た");
    let kept = fixture.scroll_away_by_two_notches();
    fixture.toggle_reference();
    fixture.assert_scroll(kept, "オフ");
    fixture.toggle_reference();
    fixture.assert_scroll(kept, "オン");
    fixture.install_analysis_on(0, one_at(5000.0), None);
    fixture.assert_scroll(kept, "お手本が替わっても");
}

#[test]
fn t9_a_cover_vocal_keeps_the_position_until_its_notes_and_removing_it_keeps_it() {
    let name_only = name_only_status_height();
    let mut fixture = Fixture::reference_scene("f235-t9-cover", 0, 1);
    fixture.install_analysis_on(0, one_at(7200.0), None);
    fixture.assert_fitted_to(7200.0, name_only, "初めて出た");
    let kept = fixture.scroll_away_by_two_notches();
    let cover = load_cover(&mut fixture);
    fixture.assert_scroll(kept, "音符のないボーカル (C4 に合わせない)");
    fixture.install_analysis_on(1, one_at(6400.0), None);
    fixture.assert_fitted_to(6400.0, name_only, "自分の歌の音符が出た");

    let kept = fixture.scroll_away_by_two_notches();
    fixture.delete_track_at(cover);
    assert_eq!(fixture.track_count(), 1, "前提: 消した");
    fixture.assert_scroll(kept, "お手本が出ている間に消した");
    fixture.toggle_reference();
    fixture.toggle_reference();
    fixture.assert_scroll(kept, "後で出直しても");

    fixture.ctrl_z();
    assert_eq!(fixture.track_count(), 2, "前提: 元に戻した");
    fixture.assert_fitted_to(6400.0, name_only, "戻った自分の歌に合わせる");
}

#[test]
fn t9_removing_the_cover_vocal_while_the_reference_is_off_fits_it_once_later() {
    let name_only = name_only_status_height();
    for remove in ["削除", "元に戻す"] {
        let mut fixture = Fixture::reference_scene(&format!("f235-t9-off-{remove}"), 0, 1);
        fixture.install_analysis_on(0, one_at(7200.0), None);
        fixture.toggle_reference();
        let cover = load_cover(&mut fixture);
        if remove == "削除" {
            fixture.install_analysis_on(1, one_at(6400.0), None);
            fixture.assert_fitted_to(6400.0, name_only, "自分の歌に合わせた");
        }
        let kept = fixture.scroll_away_by_two_notches();
        if remove == "削除" {
            fixture.delete_track_at(cover);
        } else {
            fixture.ctrl_z();
        }
        assert_eq!(fixture.track_count(), 1, "前提: 0 本 ({remove})");
        fixture.assert_scroll(kept, "消した時点では動かさない");
        fixture.toggle_reference();
        fixture.assert_fitted_to(7200.0, name_only, remove);
        let kept = fixture.scroll_away_by_two_notches();
        fixture.toggle_reference();
        fixture.toggle_reference();
        fixture.assert_scroll(kept, "1 回だけ");
    }
}

#[test]
fn t9_a_cover_vocal_loaded_and_removed_on_the_mixer_tab_counts_as_removed() {
    let name_only = name_only_status_height();
    let mut fixture = Fixture::reference_scene("f235-t9-mixer", 0, 1);
    fixture.install_analysis_on(0, one_at(7200.0), None);
    fixture.toggle_reference();
    let kept = fixture.scroll_away_by_two_notches();
    fixture.choose_menu_check("表示", "ミキサー");
    let cover = load_cover(&mut fixture);
    fixture.delete_track_at(cover);
    assert_eq!(fixture.track_count(), 1, "前提: 消した");
    fixture.choose_menu_check("表示", "ボーカル編集");
    fixture.assert_scroll(kept, "前提: お手本はオフ");
    fixture.toggle_reference();
    fixture.assert_fitted_to(7200.0, name_only, "改めて合わせる");
}

#[test]
fn t9_the_reference_is_not_fitted_while_there_is_a_cover_vocal() {
    let name_only = name_only_status_height();
    let mut fixture = Fixture::reference_scene("f235-t9-with-cover", 1, 1);
    // 音符のないボーカルは C4 に合わせる
    fixture
        .harness
        .state_mut()
        .vocal_editor_mut()
        .request_recenter();
    fixture.harness.run();
    fixture.assert_fitted_to(6000.0, name_only, "前提: C4");
    let kept = fixture.scroll_away_by_two_notches();
    fixture.install_analysis_on(1, one_at(7200.0), None);
    fixture.assert_scroll(kept, "自分の音符がない");
    fixture.install_analysis_on(0, one_at(6400.0), None);
    fixture.assert_fitted_to(6400.0, name_only, "自分の歌");
    let kept = fixture.scroll_away_by_two_notches();
    fixture.toggle_reference();
    fixture.toggle_reference();
    fixture.assert_scroll(kept, "オフとオン");
}

#[test]
fn t9_another_project_without_a_cover_vocal_fits_its_reference_once() {
    let name_only = name_only_status_height();
    let mut fixture = Fixture::reference_scene("f235-t9-project", 0, 1);
    fixture.install_analysis_on(0, one_at(7200.0), Some(frames_with_loudness(|_| -30.0)));
    let reference_only = fixture.save_as("reference_only");

    // 歌ってみたボーカルのあるプロジェクトを開いている状態を作る
    fixture.file_item("新規プロジェクト");
    fixture.wait_jobs_and_reopen();
    load_cover(&mut fixture);
    fixture.install_analysis_on(0, one_at(6400.0), Some(frames_with_loudness(|_| -30.0)));
    fixture.assert_fitted_to(6400.0, name_only, "前提: 自分の歌に合わせた");
    let with_cover = fixture.save_as("with_cover");

    fixture.open_dir(&reference_only);
    assert_eq!(fixture.track_count(), 1, "前提: 開いた");
    fixture.assert_fitted_to(7200.0, name_only, "開いた直後");
    let kept = fixture.scroll_away_by_two_notches();
    fixture.toggle_reference();
    fixture.toggle_reference();
    fixture.assert_scroll(kept, "1 回だけ");

    // お手本のないプロジェクト (新規) を経て、後からお手本が出る場合
    fixture.open_dir(&with_cover);
    fixture.assert_fitted_to(6400.0, name_only, "前提: 自分の歌");
    fixture.file_item("新規プロジェクト");
    fixture.wait_jobs_and_reopen();
    let path = fixture.tmp.write(
        "later.wav",
        &wav_pcm16(1, RATE, &vec![900i16; RATE as usize * 10]),
    );
    fixture.start_load("オリジナルボーカル", &path);
    fixture.wait_jobs_and_reopen();
    fixture.install_analysis_on(0, one_at(5000.0), None);
    fixture.assert_fitted_to(5000.0, name_only, "新規の後に出た");
}

#[test]
fn t9_the_fit_counts_only_used_notes_at_their_hand_decided_and_transposed_pitch() {
    let name_only = name_only_status_height();
    let mut fixture = Fixture::reference_scene("f235-t9-pitch", 0, 1);
    fixture.set_transpose(2);
    let mut muted = reference_note(22, 48_000, 48_000, 5000.0);
    muted.muted = true;
    fixture.install_analysis_on(0, vec![muted.clone()], None);
    fixture.assert_scroll(880.0, "使わない音符だけなら合わせない");
    // 解析した高さは 6000、手で決めた高さは 7200。 移調量 +2 で 7400
    let mut decided = reference_note(21, 144_000, 48_000, 6000.0);
    decided.center.manual = Some(Cents(7200.0));
    fixture.install_analysis_on(0, vec![muted, decided], None);
    fixture.assert_fitted_to(7400.0, name_only, "使う音符の今の高さ");
}

// ---- T10: お手本の上の操作 ----

/// お手本の帯の中と、同じ高さの何もない所 (右の領域の左上からの位置)。
const ON_REFERENCE: (f32, f32) = (350.0, 60.0);
const ON_EMPTY: (f32, f32) = (700.0, 60.0);

/// 歌ってみたボーカルが 0 本か 1 本 (音符 A) で、お手本が `basic_note` の場面。
fn operation_scene(label: &str, covers: usize) -> Fixture {
    let mut fixture = Fixture::reference_scene(label, covers, 1);
    if covers == 1 {
        fixture.install_analysis_on(0, vec![note_a()], None);
    }
    fixture.install_analysis_on(covers, vec![basic_note()], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.assert_reference(&[BASIC_BOX], "前提: お手本の帯");
    fixture
}

impl Fixture {
    /// 音符 A (歌ってみたボーカルがあるとき) を選んでから操作するための準備。
    fn select_note_a(&mut self, covers: usize) {
        if covers == 1 {
            let pos = self.vocal_pos(150.0, 41.5);
            self.click_at(pos);
            assert_eq!(self.selected_note_ids(), ids(&[1]), "前提: A を選んだ");
        }
    }

    /// (選んだトラック、選んだ音符、履歴、再生位置、メニューが開いているか、範囲の四角の数)。
    fn operation_state(
        &self,
    ) -> (
        Option<TrackId>,
        BTreeSet<NoteId>,
        usize,
        Seconds,
        bool,
        usize,
    ) {
        (
            self.app().selected_track(),
            self.selected_note_ids(),
            self.history(),
            self.app().playhead(),
            egui::Popup::is_any_open(&self.harness.ctx),
            self.band_shapes().len(),
        )
    }
}

#[test]
fn t10_a_click_on_a_reference_note_is_a_click_on_empty_space() {
    for covers in [0, 1] {
        for (x, y) in [ON_REFERENCE, ON_EMPTY] {
            let mut fixture = operation_scene(&format!("f235-t10-click-{covers}-{x}"), covers);
            fixture.select_note_a(covers);
            let (track, _, history, playhead, _, _) = fixture.operation_state();
            let pos = fixture.vocal_pos(x, y);
            fixture.click_at(pos);
            assert_eq!(
                fixture.operation_state(),
                (track, ids(&[]), history, playhead, false, 0),
                "{covers} 本、x {x}"
            );
        }
    }
}

#[test]
fn t10_a_drag_from_a_reference_note_draws_the_band_and_selects_nothing() {
    for covers in [0, 1] {
        let mut states = Vec::new();
        for (x, y) in [ON_REFERENCE, ON_EMPTY] {
            let mut fixture = operation_scene(&format!("f235-t10-drag-{covers}-{x}"), covers);
            fixture.select_note_a(covers);
            let from = fixture.vocal_pos(x, y);
            let to = fixture.vocal_pos(x + 20.0, y + 20.0);
            fixture.press_with(from, NONE);
            fixture.move_to(to);
            let during = fixture.operation_state();
            let band = fixture
                .band_shapes()
                .first()
                .map(|(_, shape)| shape.rect.translate(-from.to_vec2()));
            fixture.release_with(to, NONE);
            fixture.harness.run();
            let after = fixture.operation_state();
            states.push((during, band, after));
        }
        assert_eq!(states[0], states[1], "{covers} 本");
        let (during, band, after) = &states[0];
        assert_eq!(during.5, 1, "範囲の四角 ({covers} 本)");
        assert!(band.is_some(), "{covers} 本");
        assert_eq!(after.1, ids(&[]), "{covers} 本");
    }
}

#[test]
fn t10_a_right_click_on_a_reference_note_opens_no_menu() {
    for covers in [0, 1] {
        for (x, y) in [ON_REFERENCE, ON_EMPTY] {
            let mut fixture = operation_scene(&format!("f235-t10-right-{covers}-{x}"), covers);
            fixture.select_note_a(covers);
            let before = fixture.operation_state();
            let pos = fixture.vocal_pos(x, y);
            fixture.click_stepping(pos, PointerButton::Secondary);
            fixture.harness.run();
            assert_eq!(fixture.operation_state(), before, "{covers} 本、x {x}");
        }
    }
}

#[test]
fn t10_a_middle_click_on_a_reference_note_moves_the_playhead() {
    for covers in [0, 1] {
        for ((x, y), seconds) in [(ON_REFERENCE, 3.5), (ON_EMPTY, 7.0)] {
            let mut fixture = operation_scene(&format!("f235-t10-middle-{covers}-{x}"), covers);
            fixture.select_note_a(covers);
            let (track, notes, history, _, _, _) = fixture.operation_state();
            let pos = fixture.vocal_pos(x, y);
            fixture.click_stepping(pos, PointerButton::Middle);
            fixture.harness.run();
            assert_eq!(
                fixture.operation_state(),
                (track, notes, history, Seconds(seconds), false, 0),
                "{covers} 本、x {x}"
            );
        }
    }
}

#[test]
fn t10_the_range_and_select_all_do_not_take_reference_notes() {
    for (covers, expected) in [(0, ids(&[])), (1, ids(&[1]))] {
        let mut fixture = operation_scene(&format!("f235-t10-all-{covers}"), covers);
        let from = fixture.vocal_pos(50.0, 10.0);
        let to = fixture.vocal_pos(450.0, 100.0);
        fixture.drag(from, to);
        assert_eq!(fixture.selected_note_ids(), expected, "範囲 ({covers} 本)");
        let empty = fixture.vocal_pos(ON_EMPTY.0, ON_EMPTY.1);
        fixture.click_at(empty);
        assert_eq!(fixture.selected_note_ids(), ids(&[]), "前提: 解除");
        fixture.press_key_in_one_frame(Modifiers::COMMAND, egui::Key::A);
        assert_eq!(
            fixture.selected_note_ids(),
            expected,
            "Ctrl+A ({covers} 本)"
        );
    }
}

#[test]
fn t10_selecting_the_original_vocal_changes_neither_the_menus_nor_the_guide() {
    let items = [
        ("解析", "テンポと拍子…"),
        ("解析", "テンポとキーを解析し直す"),
        ("解析", "歌い出しの位置を解析し直す"),
        ("解析", "音符を解析し直す"),
        ("解析", "ボーカルを分離し直す"),
        ("解析", "お手本の音符を解析し直す"),
        ("補正", "ボーカルを自動補正"),
        ("補正", "手で直した音符も補正する…"),
        ("補正", "補正を取り消す"),
    ];
    for covers in [0, 1] {
        let mut fixture = operation_scene(&format!("f235-t10-menu-{covers}"), covers);
        let state = |fixture: &mut Fixture| {
            let menus: Vec<_> = items
                .iter()
                .map(|(menu, item)| fixture.menu_shown(menu, item))
                .collect();
            let guide: Vec<(egui::accesskit::Role, String, bool)> = fixture
                .guide_nodes()
                .into_iter()
                .map(|(role, label, enabled, _)| (role, label, enabled))
                .collect();
            (menus, guide)
        };
        let before = state(&mut fixture);
        assert!(!before.1.is_empty(), "前提: ガイドがある");
        fixture.click_row(covers);
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.track_id(covers)),
            "前提: オリジナルボーカルを選んだ"
        );
        assert_eq!(state(&mut fixture), before, "{covers} 本");
    }
}

// ---- 小節と拍の線の順 ----

#[test]
fn t2_the_grid_lines_are_behind_the_reference() {
    let mut fixture = Fixture::overlay_scene("f235-t2-lines", vec![basic_note()]);
    fixture.set_tempo_120();
    let area = fixture.vocal_area();
    let shapes = fixture.area_shapes();
    let last_line = shapes.iter().rposition(|shape| {
        matches!(shape, Shape::LineSegment { points, stroke }
            if (stroke.color == crate::grid_lines::BEAT_LINE_COLOR
                || stroke.color == crate::grid_lines::BAR_LINE_COLOR)
                && (points[1].y - area.bottom()).abs() < 1e-3)
    });
    let first_reference = shapes.iter().position(|shape| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == reference_fill() || rect.stroke == reference_outline())
    });
    assert!(
        last_line.is_some() && first_reference.is_some(),
        "図形がある"
    );
    assert!(last_line < first_reference, "線はお手本より前");
}
