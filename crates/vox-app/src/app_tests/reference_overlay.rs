//! お手本の音符の重ね表示の画面のテスト (feature doc `docs/superpowers/specs/2026-12-29-f235-reference-overlay.md` の
//! 検証項目 T1〜T7)。
//!
//! 期待値は feature doc と実装計画の literal。 場面は `app_tests/other_vocal_overlay.rs` と同じ (48000 Hz、拡大率
//! 100 px/秒、19 px/半音、縦の表示位置 880 px)。 位置は右の領域の左上から測った px で書く。 中心 6000 セントの本体は
//! y 33.5〜49.5 で、1 半音は 19 px。 お手本の音符の基本は 3.0〜4.0 秒、5900 セント (x 300〜400、y 52.5〜68.5)。

use egui::accesskit::Toggled;
use egui::epaint::RectShape;
use egui::{CornerRadius, PointerButton, Rect, Stroke, StrokeKind};
use vox_core::{
    AnalysisFrames, Cents, Command, FrameOffset, GroupPlacement, Note, OriginalsPlacement,
    OutputSpan, Seconds, SongMap, SongMapPoint, SourceHash, TrackFrame, TrackId, TrackRole,
    TransposeSemitones,
};

use super::key_difference_guide::{melody, shifted};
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
    fixture.ctrl_z();
    fixture.assert_reference(&[BASIC_BOX], "元に戻す");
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
