//! 「解析」>「お手本の音符を解析し直す」と、お手本の解析の画面のテスト (feature doc f228 の T3・T5・T6・T7)。
//!
//! 解析の推定器は `GatedEstimator` で止めて、止めている間の画面を読む。 分離と Windows の版は `vocal_separation` の
//! 偽物を使う。 期待値は feature doc の literal。

use egui::epaint::RectShape;
use vox_core::{NoteId, TrackId, TrackRole, VocalAnalysis};

use super::disabled_reasons_notes::{Shown, blocked, open};
use super::guide::two_note_wav;
use super::project::poll_until;
use super::vocal_editor::{RATE, SCROLL_NOTCHES, note, note_a, note_fill, note_rects, rect_near};
use super::vocal_separation::Setup;
use super::*;
use crate::app::AnalysisAction;

const ITEM: &str = "お手本の音符を解析し直す";
const NO_SEPARATED_VOCAL: &str = "ボーカルを分離すると使えます";
const NO_ORIGINAL_OR_VOCAL: &str = "オリジナル音源かオリジナルボーカルを読み込むと使えます";
const NO_ORIGINAL_VOCAL: &str = "オリジナルボーカルを読み込むと使えます";
const SOURCE_MISSING: &str = "音源が見つからないか、読み込めません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください";
const ANALYZING: &str = "音符に分け終わると使えます";
const NO_VOCAL: &str = "歌ってみたボーカルを読み込むと使えます";
const NOT_ANALYZED: &str = "「解析」→「音符を解析し直す」で音符に分けると使えます";

impl Fixture {
    /// 2 つの音符の歌声を `name` で書き、`item` の役割で読み込む。
    fn load_role(&mut self, item: &str, name: &str) {
        let path = self.tmp.write(name, &two_note_wav());
        self.start_load(item, &path);
        self.wait_jobs_and_reopen();
    }

    /// 「解析」>「お手本の音符を解析し直す」の (有効か, ホバーの行)。
    #[track_caller]
    pub(super) fn reference_shown(&mut self) -> Shown {
        self.open_analysis_menu();
        assert!(self.menu_item(ITEM).is_some(), "「{ITEM}」の項目がある");
        let shown = self.item_shown(ITEM);
        self.click_menu("解析");
        shown
    }

    /// 「解析」>「お手本の音符を解析し直す」を選ぶ。
    #[track_caller]
    fn choose_reference(&mut self) {
        self.open_analysis_menu();
        self.press_open_menu_item(ITEM);
    }

    /// トラック `name` の解析結果 (今の版)。
    #[track_caller]
    fn analysis_named(&self, name: &str) -> Option<VocalAnalysis> {
        let tracks = self.session().committed_document().tracks();
        let found = tracks.iter().find(|track| track.name == name);
        assert!(found.is_some(), "トラック「{name}」がある");
        found.and_then(|track| track.analysis.clone())
    }

    fn running(&self) -> [bool; 3] {
        [1, 2, 3].map(|id| self.session().analysis_running(TrackId(id)))
    }
}

// ---- T5: 対象と実行 ----

#[test]
fn t5_the_target_is_the_selected_original_vocal_or_the_topmost_one() {
    // 行は上から、歌ってみたボーカル (識別子 1)、A (2)、B (3)
    for (row, expected) in [
        (None, [false, true, false]),
        (Some(0), [false, true, false]),
        (Some(2), [false, false, true]),
    ] {
        let (mut fixture, gate) = Fixture::with_gate("f228-t5-target", false);
        fixture.load_voice("cover.wav");
        fixture.load_role("オリジナルボーカル", "a.wav");
        fixture.load_role("オリジナルボーカル", "b.wav");
        if let Some(row) = row {
            fixture.click_row(row);
            assert_eq!(
                fixture.app().selected_track(),
                Some(TrackId(row as u64 + 1)),
                "前提: {row} 行目を選んでいる"
            );
        }

        fixture.choose_reference();
        fixture.wait_started(&gate);
        assert_eq!(fixture.running(), expected, "{row:?}");

        gate.release();
        fixture.wait_jobs();
        let analyzed = ["cover", "a", "b"].map(|name| fixture.analysis_named(name).is_some());
        assert_eq!(analyzed, expected, "{row:?}");
    }
}

#[test]
fn t5_without_a_selection_the_prepared_vocal_comes_before_the_separated_one() {
    let mut scene = Setup::new().manual_only().launch("f228-t5-prepared");
    scene.load_original("song");
    scene.press_separate();
    scene.wait_jobs();
    scene.load_as("オリジナルボーカル", "prepared");
    // 分離で作ったボーカルのほうが、ドキュメントでも一覧でも上にある
    let vocals: Vec<String> = scene
        .session()
        .committed_document()
        .tracks()
        .iter()
        .filter(|track| track.role == TrackRole::OriginalVocal)
        .map(|track| track.name.clone())
        .collect();
    assert_eq!(vocals, ["song（ボーカル）", "prepared"]);
    assert_eq!(scene.app().selected_track(), None, "前提: 何も選んでいない");

    scene.choose_reference();
    scene.wait_jobs();

    assert!(scene.analysis_named("prepared").is_some());
    assert_eq!(scene.analysis_named("song（ボーカル）"), None);
}

#[test]
fn t5_the_item_is_open_before_and_after_the_analysis_and_a_redo_adds_one_history() {
    let (mut fixture, gate) = Fixture::with_gate("f228-t5-again", false);
    gate.release();
    fixture.load_role("オリジナルボーカル", "a.wav");
    assert_eq!(fixture.history(), 1);

    assert_eq!(fixture.reference_shown(), open(), "未解析");
    fixture.choose_reference();
    fixture.wait_jobs();
    assert_eq!(fixture.history(), 2);
    let first = fixture.analysis_named("a").expect("1 回目の解析結果");

    assert_eq!(fixture.reference_shown(), open(), "解析済み");
    fixture.choose_reference();
    fixture.wait_jobs();
    assert_eq!(fixture.history(), 3);
    let second = fixture.analysis_named("a").expect("2 回目の解析結果");
    assert!(second.next_note_id > first.next_note_id, "音符を作り直した");
}

#[test]
fn t5_the_action_does_not_run_while_closing() {
    let (mut fixture, gate) = Fixture::with_gate("f228-t5-closing", false);
    fixture.load_role("オリジナルボーカル", "a.wav");
    let ctx = fixture.harness.ctx.clone();
    let action = AnalysisAction::ReanalyzeReference(TrackId(1));

    fixture
        .harness
        .state_mut()
        .run_menu_analysis_for_test(&ctx, action, true);
    assert!(!fixture.session().analysis_running(TrackId(1)));
    assert!(!fixture.session().has_running_jobs());

    fixture
        .harness
        .state_mut()
        .run_menu_analysis_for_test(&ctx, action, false);
    assert!(fixture.session().analysis_running(TrackId(1)));

    gate.release();
    fixture.wait_jobs();
}

// ---- T6: 押せない理由と失敗の文 ----

#[test]
fn t6_without_an_original_vocal_the_reason_depends_on_the_original_mix_and_windows() {
    for (build, without_mix, with_mix) in [
        (19044, NO_ORIGINAL_VOCAL, NO_ORIGINAL_VOCAL),
        (19045, NO_ORIGINAL_OR_VOCAL, NO_SEPARATED_VOCAL),
    ] {
        let mut scene = Setup::new()
            .manual_only()
            .windows_10(build)
            .launch("f228-t6-none");
        assert_eq!(scene.reference_shown(), blocked(without_mix), "{build}");

        scene.load_original("song");
        assert_eq!(scene.reference_shown(), blocked(with_mix), "{build}");

        // オリジナルボーカルがあれば、分離に対応しない Windows でも選べる
        scene.load_as("オリジナルボーカル", "prepared");
        assert_eq!(scene.reference_shown(), open(), "{build}");
    }
}

/// `sources` をオリジナルボーカルとして順に読み込んだ (解析していない) プロジェクトを保存する。
pub(super) fn make_reference_project(tmp: &TempDir, sources: &[&Path]) -> PathBuf {
    let mut session = Session::new(SessionConfig {
        cache_dir: tmp.path().join("helper-cache"),
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir: tmp.path().join("helper-settings"),
        models_dir: tmp.path().join("helper-models"),
        model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
        auto_analyze: false,
        ..SessionConfig::default()
    });
    for source in sources {
        session.start_load(TrackRole::OriginalVocal, source.to_path_buf());
        poll_until(&mut session, |session| !session.has_running_jobs());
    }
    assert!(session.save_project(
        tmp.path().join("reference"),
        vox_core::ViewSettings::default(),
        tmp.path().to_path_buf(),
        false
    ));
    poll_until(&mut session, |session| !session.is_saving());
    session.cancel_all_and_wait();
    tmp.path().join("reference.voxproj")
}

#[test]
fn t6_a_missing_source_of_the_target_is_the_reason() {
    let (mut fixture, _gate) = Fixture::with_gate("f228-t6-missing", false);
    let a = fixture.tmp.write("a.wav", &two_note_wav());
    let b = fixture
        .tmp
        .write("b.wav", &wav_pcm16(1, 48000, &[1, 2, 3, 4]));
    let project = make_reference_project(&fixture.tmp, &[&a, &b]);
    std::fs::remove_file(&a).unwrap();
    fixture.open_dir(&project);
    assert_eq!(fixture.track_count(), 2);

    // 何も選んでいない: 使うお手本は、参照切れでも上の行
    assert_eq!(fixture.reference_shown(), blocked(SOURCE_MISSING));
    fixture.click_row(1);
    assert_eq!(fixture.reference_shown(), open());
    fixture.click_row(0);
    assert_eq!(fixture.reference_shown(), blocked(SOURCE_MISSING));
}

#[test]
fn t6_a_running_analysis_of_the_target_is_the_reason() {
    let (mut fixture, gate) = Fixture::with_gate("f228-t6-running", false);
    fixture.load_role("オリジナルボーカル", "a.wav");
    fixture.load_role("オリジナルボーカル", "b.wav");
    fixture.choose_reference();
    fixture.wait_started(&gate);

    assert_eq!(fixture.reference_shown(), blocked(ANALYZING));
    // 解析していないほうを選ぶと、選べる
    fixture.click_row(1);
    assert_eq!(fixture.reference_shown(), open());

    gate.release();
    fixture.wait_jobs();
    fixture.click_row(0);
    assert_eq!(fixture.reference_shown(), open());
}

#[test]
fn t6_a_failed_analysis_names_the_reference_item_and_keeps_the_notes() {
    let (mut fixture, gate) = Fixture::with_gate("f228-t6-failed", false);
    gate.release();
    fixture.load_role("オリジナルボーカル", "guide.wav");
    fixture.choose_reference();
    fixture.wait_jobs();
    let first = fixture.analysis_named("guide").expect("解析結果");
    assert_eq!(first.next_note_id, NoteId(3), "前提: 音符は 2 つ");

    gate.set_panic(true);
    fixture.choose_reference();
    fixture.wait_jobs();

    assert_eq!(
        fixture.error_messages(),
        [
            "「guide」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「お手本の音符を解析し直す」でやり直してください。"
        ]
    );
    assert_eq!(fixture.analysis_named("guide"), Some(first));
    assert_eq!(fixture.history(), 2);
}

// ---- T3: ステータス表示とキャンセル ----

#[test]
fn t3_the_status_row_shows_the_reference_analysis_and_cancel_ends_it_without_an_error() {
    let (mut fixture, gate) = Fixture::with_gate("f228-t3", true);
    let path = fixture.tmp.write("guide.wav", &two_note_wav());
    fixture.start_load("オリジナルボーカル", &path);
    fixture.wait_started(&gate);
    fixture.harness.run_steps(3);
    // お手本は、前処理 (0〜10%) の後で推定器に入る
    assert!(fixture.has_label("解析しています: guide 10%"));

    fixture.click_button("キャンセル");
    fixture.wait_jobs();

    assert_eq!(
        fixture.labels_starting_with("解析しています"),
        Vec::<String>::new()
    );
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    assert_eq!(fixture.analysis_named("guide"), None);
    assert_eq!(fixture.track_count(), 1);
}

// ---- T7: ほかの画面の機能の対象にしない ----

/// 描いている、表示対象の音符の塗りの四角が `expected` (右の領域の左上から測った `[left, top, right, bottom]`) と同じか。
#[track_caller]
fn assert_drawn_notes(fixture: &Fixture, expected: &[[f32; 4]]) {
    let origin = fixture.vocal_area().min;
    let drawn: Vec<RectShape> = note_rects(fixture, note_fill());
    assert_eq!(drawn.len(), expected.len(), "音符の数");
    for (shape, [left, top, right, bottom]) in drawn.iter().zip(expected) {
        let rect = egui::Rect::from_min_max(
            Pos2::new(origin.x + left, origin.y + top),
            Pos2::new(origin.x + right, origin.y + bottom),
        );
        assert!(
            rect_near(shape.rect, rect),
            "{:?} は {rect:?} のはず",
            shape.rect
        );
    }
}

#[test]
fn t7_selecting_an_analyzed_original_vocal_keeps_the_editor_target_and_the_gray_overlay() {
    // 歌ってみたボーカルが 2 本ある (表示対象 A と、半透明の B) か、1 本もないか
    for covers in [2, 0] {
        let mut fixture = Fixture::new("f228-t7-editor");
        for index in 0..covers {
            fixture.load_wav(&format!("cover{index}.wav"), RATE, RATE as usize * 10);
        }
        let samples = vec![900i16; RATE as usize * 10];
        let path = fixture
            .tmp
            .write("original.wav", &wav_pcm16(1, RATE, &samples));
        fixture.start_load("オリジナルボーカル", &path);
        fixture.wait_jobs_and_reopen();
        fixture.calibrate_default(Some(1000.0));
        if covers == 2 {
            // A は 1.0〜2.0 秒の 6000 セント、B は 2.0〜3.0 秒の 5900 セント
            fixture.install_analysis_on(0, vec![note_a()], None);
            fixture.install_analysis_on(1, vec![note(11, 96000, 48000, 5900.0, 1.0)], None);
        }
        fixture.scroll_vocal_to(SCROLL_NOTCHES);
        let expected_notes: &[[f32; 4]] = if covers == 2 {
            &[[100.0, 33.5, 200.0, 49.5]]
        } else {
            &[]
        };
        let expected_overlay: &[(f32, f32)] = if covers == 2 { &[(200.0, 300.0)] } else { &[] };
        assert_drawn_notes(&fixture, expected_notes);
        assert_eq!(fixture.overlay_x_ranges(), expected_overlay);

        // オリジナルボーカルは 3.0〜4.0 秒の 5900 セント
        fixture.install_analysis_on(covers, vec![note(21, 144_000, 48000, 5900.0, 1.0)], None);
        fixture.click_row(covers);
        assert_eq!(
            fixture.app().selected_track(),
            Some(TrackId(covers as u64 + 1)),
            "前提: オリジナルボーカルを選んでいる"
        );

        assert_drawn_notes(&fixture, expected_notes);
        assert_eq!(fixture.overlay_x_ranges(), expected_overlay, "{covers}");
        // お手本の帯は重ねる (f235)。 歌ってみたボーカルがなければ、今は何も描かない
        let expected_reference: &[[f32; 4]] = if covers == 2 {
            &[[300.0, 52.5, 400.0, 68.5]]
        } else {
            &[]
        };
        fixture.assert_reference(expected_reference, "お手本の帯");
    }
}

#[test]
fn t7_the_analysis_of_the_original_vocal_changes_neither_the_guide_nor_the_commands() {
    // (歌ってみたボーカルの状態、①-2 の音符数の行、「ボーカルを自動補正」、「音符を解析し直す」)
    let cases: [(&str, &[&str], Shown, Shown); 3] = [
        ("解析済み", &["音符数 2"], open(), open()),
        ("未解析", &[], blocked(NOT_ANALYZED), open()),
        ("なし", &[], blocked(NO_VOCAL), blocked(NO_VOCAL)),
    ];
    for (cover, count, apply, notes) in cases {
        let mut fixture = Fixture::new("f228-t7-guide");
        if cover != "なし" {
            fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
        }
        let original = fixture.track_count();
        fixture.load_role("オリジナルボーカル", "original.wav");
        if cover == "解析済み" {
            fixture.install_analysis_on(
                0,
                vec![note_a(), note(2, 96000, 48000, 6100.0, 1.0)],
                None,
            );
        }
        fixture.click_row(original);
        let shown = |fixture: &mut Fixture| {
            (
                fixture.labels_starting_with("音符数 "),
                fixture.menu_shown("補正", "ボーカルを自動補正"),
                fixture.menu_shown("解析", "音符を解析し直す"),
            )
        };
        let expected = (
            count
                .iter()
                .map(|text| text.to_string())
                .collect::<Vec<_>>(),
            apply,
            notes,
        );
        assert_eq!(shown(&mut fixture), expected, "{cover}: お手本は未解析");

        fixture.install_analysis_on(original, vec![note_a()], None);

        assert!(fixture.analysis_named("original").is_some(), "前提");
        assert_eq!(shown(&mut fixture), expected, "{cover}: お手本は解析済み");
    }
}
