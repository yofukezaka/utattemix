//! 解析のジョブの画面のテスト (feature doc f032 の J5・J10)。
//!
//! 解析の推定器は `GatedEstimator` で止めて、止めている間の画面を読む。 期待値は feature doc の literal。
//! 共通の場面: 1 秒・48000 Hz の歌声の合成信号 (2 つの音符) を、歌ってみたボーカルとして読み込む。

use vox_core::test_estimator::GatedEstimator;
use vox_core::{NoteId, Pyin, TrackId, VocalAnalysis};
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use super::project::make_project;
use super::*;

/// 「解析し直す」のサブメニューの子 (上から)。
const CHILDREN: [&str; 4] = ["音符", "テンポとキー", "歌い出しの位置", "お手本の歌声"];

/// 1 秒・48000 Hz の歌声の合成信号の WAV。
fn voice_wav() -> Vec<u8> {
    let samples = note_sequence(
        48000,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    );
    wav_f32(1, 48000, &samples)
}

impl Fixture {
    /// 解析を止める推定器を差したセッションで起動する。 `auto_analyze` は自動の解析をするか。
    pub(super) fn with_gate(label: &str, auto_analyze: bool) -> (Fixture, Arc<GatedEstimator>) {
        let gate = GatedEstimator::new(Pyin::new());
        let estimator = Arc::clone(&gate);
        let fixture = Fixture::with_config(label, move |config, _| {
            config.analysis_estimator = Some(estimator);
            config.auto_analyze = auto_analyze;
        });
        (fixture, gate)
    }

    /// 歌声の WAV を `name` で書き、歌ってみたボーカルとして読み込む。
    pub(super) fn load_voice(&mut self, name: &str) {
        let path = self.tmp.write(name, &voice_wav());
        self.load(&path);
    }

    /// 開いているメニューをすべて閉じてから、「補正」>「解析し直す」を開く。
    pub(super) fn open_reanalyze(&mut self) {
        if self.menu_count() > 1 {
            self.click_menu("補正");
        }
        self.open_menu(&["補正", "解析し直す"]);
    }

    /// 開いている「解析し直す」のサブメニューの子 (上から) の、(名前, 有効か)。 子が上から `CHILDREN` の順に
    /// 並んでいなければ失敗する。
    fn reanalyze_children(&self) -> Vec<(String, bool)> {
        let mut tops = Vec::new();
        let mut children = Vec::new();
        for label in CHILDREN {
            let node = self.menu_item(label);
            assert!(node.is_some(), "「{label}」の項目が表示されている");
            if let Some(node) = node {
                tops.push(node.rect().top());
                children.push((label.to_string(), !node.accesskit_node().is_disabled()));
            }
        }
        assert!(
            tops.windows(2).all(|pair| pair[0] < pair[1]),
            "子の項目が上から順に並んでいる: {tops:?}"
        );
        children
    }

    /// 「補正」>「解析し直す」>「音符」を選ぶ。
    pub(super) fn choose_notes(&mut self) {
        self.open_reanalyze();
        let node = self.menu_item("音符");
        assert!(node.is_some(), "「音符」の項目が表示されている");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 推定器が止まる (解析が動き出す) まで描画する。
    pub(super) fn wait_started(&mut self, gate: &GatedEstimator) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !gate.started() {
            self.harness.step();
            assert!(Instant::now() < deadline, "推定器に入らない");
            std::thread::yield_now();
        }
    }

    /// 識別子 `track` のトラックの解析結果 (今の版)。
    pub(super) fn analysis_of(&self, track: TrackId) -> Option<VocalAnalysis> {
        self.session()
            .committed_document()
            .tracks()
            .iter()
            .find(|candidate| candidate.id == track)
            .and_then(|candidate| candidate.analysis.clone())
    }

    /// 識別子 `track` のトラックが解析結果を持つか。
    fn has_analysis(&self, track: TrackId) -> bool {
        self.session()
            .committed_document()
            .tracks()
            .iter()
            .any(|candidate| candidate.id == track && candidate.analysis.is_some())
    }
}

/// 子の項目の期待値。 `notes` は `音符` が有効か。 ほかの 3 つは、このモジュールの場面 (カラオケ音源がない) では無効。
fn expected_children(notes: bool) -> Vec<(String, bool)> {
    vec![
        ("音符".to_string(), notes),
        ("テンポとキー".to_string(), false),
        ("歌い出しの位置".to_string(), false),
        ("お手本の歌声".to_string(), false),
    ]
}

// ---- J5: 失敗の文 ----

#[test]
fn j5_a_failed_analysis_shows_the_error_window() {
    let (mut fixture, gate) = Fixture::with_gate("j5-failed", true);
    gate.set_panic(true);
    fixture.load_voice("vocal.wav");
    fixture.harness.run();

    assert_eq!(
        fixture.error_messages(),
        [
            "「vocal」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「補正」→「解析し直す」→「音符」でやり直してください。"
        ]
    );
    // ドキュメントは変わらず、トラックは残る
    assert_eq!(fixture.track_count(), 1);
    assert!(!fixture.has_analysis(TrackId(1)));
}

#[test]
fn af3_a_failed_analysis_shows_the_internal_sentence() {
    // 推定器の panic は、原因 `Internal` の失敗になる
    let (mut fixture, gate) = Fixture::with_gate("af3-internal", true);
    gate.set_panic(true);
    fixture.load_voice("vocal.wav");
    fixture.harness.run();

    assert_eq!(
        fixture.error_messages(),
        [
            "「vocal」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「補正」→「解析し直す」→「音符」でやり直してください。"
        ]
    );
}

#[test]
fn j5_a_cancelled_analysis_shows_no_message() {
    let (mut fixture, gate) = Fixture::with_gate("j5-cancelled", false);
    fixture.load_voice("vocal.wav");
    fixture.choose_notes();
    fixture.wait_started(&gate);
    fixture.click_button("キャンセル");
    fixture.wait_jobs();

    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    assert!(!fixture.has_analysis(TrackId(1)));
}

// ---- J10: 「解析し直す」のサブメニュー ----

#[test]
fn j10_reanalyze_submenu_enables_only_notes() {
    let (mut fixture, gate) = Fixture::with_gate("j10-submenu", false);

    // トラックがない: 4 つの子が並び、どれも無効
    fixture.open_reanalyze();
    assert_eq!(fixture.reanalyze_children(), expected_children(false));

    // 歌ってみたボーカルがある: 音符だけが有効
    fixture.click_menu("補正");
    fixture.load_voice("vocal.wav");
    fixture.open_reanalyze();
    assert_eq!(fixture.reanalyze_children(), expected_children(true));

    // 解析のジョブが動いている間は、音符も無効 (状態の行も出る)
    fixture.choose_notes();
    fixture.wait_started(&gate);
    assert!(fixture.session().analysis_running(TrackId(1)));
    assert!(fixture.has_label("解析しています: vocal 0%"));
    fixture.open_reanalyze();
    assert_eq!(fixture.reanalyze_children(), expected_children(false));

    // 終わると、また有効
    gate.release();
    fixture.wait_jobs();
    assert!(fixture.has_analysis(TrackId(1)));
    assert!(!fixture.has_label("解析しています: vocal 0%"));
    fixture.open_reanalyze();
    assert_eq!(fixture.reanalyze_children(), expected_children(true));
}

#[test]
fn j10_notes_is_disabled_while_the_display_target_has_a_missing_source() {
    // 1 つ目のトラック (a.wav) のソースを消し、2 つ目 (q.wav) は残して開く。 トラック一覧の 1 行目が参照切れ
    let (mut fixture, _gate) = Fixture::with_gate("j10-missing", false);
    let a = fixture.write_a();
    let q = fixture.tmp.write("q.wav", &wav_f32(1, 48000, &[0.25]));
    let project = make_project(fixture.tmp.path(), "two", &[&a, &q], &[]);
    std::fs::remove_file(&a).unwrap();
    fixture.open_dir(&project);
    assert_eq!(fixture.track_count(), 2);

    // 何も選んでいない: 表示対象は 1 行目 (参照切れ)
    fixture.open_reanalyze();
    assert_eq!(fixture.reanalyze_children(), expected_children(false));

    // 2 行目 (参照切れでない) を選ぶと有効
    fixture.click_menu("補正");
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(2)));
    fixture.open_reanalyze();
    assert_eq!(fixture.reanalyze_children(), expected_children(true));

    // 1 行目を選ぶと、また無効
    fixture.click_menu("補正");
    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(1)));
    fixture.open_reanalyze();
    assert_eq!(fixture.reanalyze_children(), expected_children(false));
}

#[test]
fn j10_notes_targets_the_selected_cover_vocal() {
    let (mut fixture, gate) = Fixture::with_gate("j10-selected", false);
    fixture.load_voice("upper.wav");
    fixture.load_voice("lower.wav");
    assert_eq!(fixture.track_count(), 2);

    // 下の行 (識別子 2) を選んで音符を選ぶと、下のトラックの解析が動く
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(2)));
    fixture.choose_notes();
    fixture.wait_started(&gate);
    assert!(fixture.session().analysis_running(TrackId(2)));
    assert!(!fixture.session().analysis_running(TrackId(1)));
    assert!(fixture.has_label("解析しています: lower 0%"));

    gate.release();
    fixture.wait_jobs();
    assert!(fixture.has_analysis(TrackId(2)));
    assert!(!fixture.has_analysis(TrackId(1)));
}

#[test]
fn j10_notes_targets_the_topmost_cover_vocal_while_a_karaoke_is_selected() {
    let (mut fixture, gate) = Fixture::with_gate("j10-karaoke", false);
    fixture.load_voice("upper.wav");
    fixture.load_voice("lower.wav");
    let karaoke = fixture.tmp.write("karaoke.wav", &voice_wav());
    fixture.start_load("カラオケ音源", &karaoke);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 3);

    // カラオケ音源 (識別子 3、表示順で最も下) を選んでいる
    fixture.click_row(2);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(3)));
    fixture.choose_notes();
    fixture.wait_started(&gate);
    assert!(fixture.session().analysis_running(TrackId(1)));
    assert!(!fixture.session().analysis_running(TrackId(2)));
    assert!(!fixture.session().analysis_running(TrackId(3)));

    gate.release();
    fixture.wait_jobs();
    assert!(fixture.has_analysis(TrackId(1)));
    assert!(!fixture.has_analysis(TrackId(2)));
}

#[test]
fn j10_notes_adds_one_history_and_one_undo_returns_to_the_previous_result() {
    let (mut fixture, gate) = Fixture::with_gate("j10-undo", false);
    gate.release();
    fixture.load_voice("vocal.wav");
    assert_eq!(fixture.history(), 1);

    // 1 回目: 解析結果のないトラックに、解析結果が入る (2 つの音符。 識別子 1・2。 次に振る識別子は 3)
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.history(), 2);
    let first = fixture.analysis_of(TrackId(1)).expect("1 回目の解析結果");
    assert_eq!(first.next_note_id, NoteId(3));

    // 2 回目 (解析し直し): 履歴が 1 つだけ増え、音符の識別子は次の識別子から振り直される (3・4。 次は 5)
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.history(), 3);
    let second = fixture.analysis_of(TrackId(1)).expect("2 回目の解析結果");
    assert_eq!(second.next_note_id, NoteId(5));
    assert_ne!(second, first);

    // Undo 1 回で、1 回目の解析結果に戻る (解析結果のない状態までは戻らない)
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.history(), 2);
    assert_eq!(fixture.analysis_of(TrackId(1)), Some(first));

    // もう 1 回の Undo で、解析結果のない状態に戻る
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.history(), 1);
    assert_eq!(fixture.analysis_of(TrackId(1)), None);
}
