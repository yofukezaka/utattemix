//! ガイドの ②-1 のお手本の行と、参照切れの理由の画面のテスト (feature doc f229 の T5〜T8)。
//!
//! 分離と Windows の版は `vocal_separation` の偽物を使い、解析は短い合成の音を `GatedEstimator` で止める。 同期は
//! 止める口と `poll` (描画) で取り、時間では待たない。 期待値は feature doc の literal。

use std::collections::VecDeque;

use egui::accesskit::Role;
use vox_core::test_doubles::autosave_fs::ScriptAutosaveFs;
use vox_core::test_doubles::stop::StopPoint;
use vox_core::test_estimator::GatedEstimator;
use vox_core::{
    AnalysisProgress, AutosaveFs, F0Estimator, F0Track, Phrase, Pyin, TrackId, TrackRole,
    VocalAnalysis,
};
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use super::disabled_reasons_notes::blocked;
use super::guide::must_part;
use super::vocal_separation::{
    DONE_SENTENCE, MISSING, Part, SEPARATE, SEPARATED_MISSING, Scene, Setup, load_button, row,
    sentence, separate_button,
};
use super::*;

const ANALYZE: &str = "音符に分ける";
const ITEM: &str = "お手本の音符を解析し直す";
const LOAD: &str = "読み込む…";
/// 部品の位置の丸めの許容差 (px)。
const PIXEL_ROUNDING: f32 = 0.5;
const PROGRESS: &str = "お手本を音符に分けています… ";

fn analyzing(percent: u8) -> Part {
    sentence(&format!("{PROGRESS}{percent}%"))
}

fn count(notes: usize) -> Part {
    sentence(&format!("お手本の音符数 {notes}"))
}

fn analyze_button(disabled: bool) -> Part {
    (Role::Button, ANALYZE.to_string(), disabled)
}

/// `rate` Hz の合成の歌声。 `notes` は (始まりの秒, 終わりの秒, セント)。
fn voice(rate: u32, seconds: f64, notes: &[(f64, f64, f64)]) -> Vec<f32> {
    let notes: Vec<SynthNote> = notes
        .iter()
        .map(|&(start, end, cents)| SynthNote { start, end, cents })
        .collect();
    note_sequence(rate, seconds, &notes)
}

/// 偽物の分離が出すボーカル。 音符は 2 つ。
fn two_notes() -> Vec<f32> {
    voice(44100, 1.3, &[(0.1, 0.5, 6000.0), (0.8, 1.2, 6400.0)])
}

/// 別に用意する、音符が 2 つの歌声の WAV。
fn two_note_file() -> Vec<u8> {
    wav_f32(1, 44100, &two_notes())
}

/// 別に用意する、音符が 3 つの歌声の WAV。
fn three_note_file() -> Vec<u8> {
    let notes = [(0.1, 0.5, 6000.0), (0.8, 1.2, 6400.0), (1.5, 1.9, 6700.0)];
    wav_f32(1, 44100, &voice(44100, 2.0, &notes))
}

/// 部品の間 `gap` が `expected` px である。
#[track_caller]
fn assert_gap(gap: f32, expected: f32) {
    assert!(
        (gap - expected).abs() <= PIXEL_ROUNDING,
        "間は {expected} px のはずが {gap} px"
    );
}

impl Scene {
    /// 中身が `bytes` の `name` を、オリジナルボーカルとして読み込み、ジョブが終わるのを待つ。
    fn load_prepared(&mut self, name: &str, bytes: &[u8]) {
        let path = self.tmp.write(&format!("{name}.wav"), bytes);
        self.start_load("オリジナルボーカル", &path);
        self.wait_jobs_and_reopen();
    }

    /// ガイドの部品か文の位置。
    #[track_caller]
    fn guide_rect(&self, role: Role, label: &str) -> egui::Rect {
        must_part(self.guide_part(role, label)).0
    }

    /// トラック `name` (今の版)。
    #[track_caller]
    fn track_named(&self, name: &str) -> (TrackId, Option<VocalAnalysis>) {
        let tracks = self.session().committed_document().tracks();
        let found = tracks.iter().find(|track| track.name == name);
        assert!(found.is_some(), "トラック「{name}」がある");
        found
            .map(|track| (track.id, track.analysis.clone()))
            .unwrap()
    }

    fn analysis_running(&self, name: &str) -> bool {
        self.session().analysis_running(self.track_named(name).0)
    }

    /// ②-1 の進み具合の行の割合。 行がなければ `None`。
    fn guide_percent(&self) -> Option<u8> {
        self.original_step().iter().find_map(|(_, text, _)| {
            let percent = text.strip_prefix(PROGRESS)?.strip_suffix('%')?;
            percent.parse().ok()
        })
    }

    /// ステータス表示の、解析の行の割合。 行がなければ `None`。
    fn status_percent(&self) -> Option<u8> {
        let lines = self.labels_starting_with("解析しています: ");
        let (_, percent) = lines.first()?.rsplit_once(' ')?;
        percent.strip_suffix('%')?.parse().ok()
    }
}

/// 呼ばれると、決めた割合を順に報告して、そのたびに止まる推定器。 すべて放すと、`Pyin` で推定する。
struct SteppedEstimator {
    stops: Mutex<VecDeque<(f64, StopPoint)>>,
}

impl F0Estimator for SteppedEstimator {
    fn estimate(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track> {
        let stops = std::mem::take(&mut *self.stops.lock().unwrap_or_else(|e| e.into_inner()));
        for (fraction, point) in stops {
            progress.report(fraction);
            point.stop_unless(|| progress.is_cancelled());
        }
        Pyin::new().estimate(pcm, sample_rate, progress)
    }
}

// ---- T5: 状態の表のとおりに切り替わる ----

#[test]
fn t5_the_reference_line_follows_the_state() {
    let gate = GatedEstimator::new(Pyin::new());
    let mut scene = Setup::new()
        .vocals(two_notes())
        .estimator(gate.clone())
        .launch("f229-t5-state");
    scene.open_more();
    let stop = scene.load_original_held("song");
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence("ボーカルを分離しています… 48%")],
        "分離の途中は分離の行だけ"
    );

    stop.release();
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), analyzing(10)]
    );
    assert!(scene.has_label("解析しています: song（ボーカル） 10%"));

    gate.release();
    scene.wait_jobs();
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), count(2)]
    );

    // 外した音符も数える。 お手本の音符を外す操作はないので、外した版を積む
    let (track, analysis) = scene.track_named("song（ボーカル）");
    let mut analysis = analysis.expect("解析結果");
    let mut notes = analysis.phrases[0].notes().to_vec();
    notes[0].muted = true;
    analysis.phrases[0] = Arc::new(Phrase::new(notes).expect("順に並ぶ音符のフレーズ"));
    let document = scene
        .session()
        .document()
        .with_track_analysis(track, Some(analysis))
        .expect("トラックがある");
    scene.session_mut().push_version_for_test(document);
    scene.harness.run_steps(3);
    let (_, analysis) = scene.track_named("song（ボーカル）");
    assert!(
        analysis.expect("解析結果").phrases[0].notes()[0].muted,
        "前提: 1 つ外した"
    );
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), count(2)]
    );

    // 外したのを戻してから、解析を戻す
    scene.undo();
    scene.undo();
    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            sentence(DONE_SENTENCE),
            analyze_button(false)
        ]
    );
}

#[test]
fn t5_the_percent_never_goes_down_and_matches_the_status() {
    // 解析の途中の 3 か所で止める。 進み具合が動いている間は、同じ描画でも、先に読むステータス表示が後で読む ②-1 より
    // 小さいことがあるので、等しさは止めた所で確かめる
    let (points, handles): (Vec<_>, Vec<_>) = [0.0, 0.5, 1.0]
        .into_iter()
        .map(|fraction| {
            let (point, handle) = StopPoint::new();
            ((fraction, point), Arc::new(handle))
        })
        .unzip();
    let estimator = Arc::new(SteppedEstimator {
        stops: Mutex::new(points.into()),
    });
    let mut scene = Setup::new().estimator(estimator).launch("f229-t5-percent");
    let handles: Vec<_> = handles
        .into_iter()
        .map(|handle| scene.guard(handle))
        .collect();
    scene.open_more();
    let path = scene.tmp.write("a.wav", &two_note_file());
    scene.start_load("オリジナルボーカル", &path);

    let mut shown = Vec::new();
    for handle in &handles {
        scene.step_until("トラックが加わらない", |f| f.track_count() == 1);
        handle.wait_arrived();
        scene.harness.run_steps(3);
        let guide = scene.guide_percent();
        assert!(guide.is_some(), "進み具合の行がある");
        assert_eq!(guide, scene.status_percent(), "{shown:?}");
        shown.extend(guide);
        handle.release();
    }
    assert_eq!(shown[0], 10);
    assert!(shown[0] < shown[1] && shown[1] < shown[2], "{shown:?}");

    // 放した後の各描画。 解析の行がある間は、減らず、先に読んだステータス表示の値を下回らない
    let mut last = shown[2];
    let deadline = Instant::now() + WAIT_LIMIT;
    while scene.session().has_running_jobs() {
        scene.harness.step();
        if let Some(guide) = scene.guide_percent() {
            assert!(guide >= last, "{last} から {guide} に減った");
            if let Some(status) = scene.status_percent() {
                assert!(status <= guide, "ステータス表示 {status}、②-1 {guide}");
            }
            last = guide;
        }
        assert!(Instant::now() < deadline, "解析が終わらない");
    }
    scene.harness.run_steps(3);
    assert_eq!(scene.original_step(), [load_button(), count(2)]);
}

#[test]
fn t5_an_analysis_with_old_notes_shows_the_progress() {
    let gate = GatedEstimator::new(Pyin::new());
    gate.release();
    let mut scene = Setup::new().estimator(gate.clone()).launch("f229-t5-again");
    scene.open_more();
    scene.load_prepared("prepared", &two_note_file());
    assert_eq!(scene.original_step(), [load_button(), count(2)]);

    gate.hold();
    scene.choose_menu_item("解析", ITEM);
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert_eq!(scene.original_step(), [load_button(), analyzing(10)]);

    scene.click_button("キャンセル");
    scene.wait_jobs();
    assert_eq!(scene.original_step(), [load_button(), count(2)]);
}

#[test]
fn t5_zero_notes_are_shown_as_zero() {
    let mut scene = Setup::new().launch("f229-t5-zero");
    scene.open_more();
    scene.load_original("song");

    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), count(0)]
    );
    assert_eq!(scene.done_count(), 1);
}

// ---- T6: 対象は使うお手本 ----

#[test]
fn t6_the_line_is_about_the_used_reference_whatever_is_selected() {
    let mut scene = Setup::new().vocals(two_notes()).launch("f229-t6-used");
    scene.open_more();
    scene.load_original("song");
    let done = sentence(DONE_SENTENCE);
    assert_eq!(
        scene.original_step(),
        [load_button(), done.clone(), count(2)]
    );

    scene.load_prepared("prepared", &three_note_file());
    assert_eq!(
        scene.original_step(),
        [load_button(), done.clone(), count(3)]
    );
    assert_eq!(scene.track_count(), 4);
    for index in 0..4 {
        scene.click_row(index);
        assert_eq!(
            scene.app().selected_track(),
            Some(scene.track_id(index)),
            "前提: {index} 行目を選んでいる"
        );
        assert_eq!(
            scene.original_step(),
            [load_button(), done.clone(), count(3)],
            "{index}"
        );
    }

    scene.delete_row(3);
    assert_eq!(scene.original_step(), [load_button(), done, count(2)]);
}

#[test]
fn t6_the_line_is_shown_without_an_original_mix() {
    let mut scene = Setup::new().launch("f229-t6-no-mix");
    scene.open_more();
    assert_eq!(scene.original_step(), [load_button()]);
    assert_eq!(scene.done_count(), 0);

    scene.load_prepared("prepared", &two_note_file());

    assert_eq!(scene.original_step(), [load_button(), count(2)]);
    assert_eq!(scene.done_count(), 1);
}

// ---- T7: 済みの印とボタン ----

#[test]
fn t7_the_done_mark_needs_the_notes_and_nothing_running() {
    let gate = GatedEstimator::new(Pyin::new());
    let mut scene = Setup::new().estimator(gate.clone()).launch("f229-t7-done");
    scene.open_more();

    // 解析中
    let path = scene.tmp.write("prepared.wav", &two_note_file());
    scene.start_load("オリジナルボーカル", &path);
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert_eq!(scene.original_step(), [load_button(), analyzing(10)]);
    assert_eq!(scene.done_count(), 0, "解析中");

    // 未解析
    scene.click_button("キャンセル");
    scene.wait_jobs();
    assert_eq!(
        scene.original_step(),
        [load_button(), analyze_button(false)]
    );
    assert_eq!(scene.done_count(), 0, "未解析");

    // 解析済み
    gate.release();
    scene.click_guide(ANALYZE);
    scene.wait_jobs();
    assert_eq!(scene.original_step(), [load_button(), count(2)]);
    assert_eq!(scene.done_count(), 1, "解析済み");

    // 対象の分離中。 別に用意したものがあるので、読み込みだけでは始まらない
    scene.load_original("song");
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false), count(2)]
    );
    assert_eq!(scene.done_count(), 1);
    let stop = scene.start_held(0.5, |scene| scene.click_separate());
    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            sentence("ボーカルを分離しています… 48%"),
            count(2)
        ]
    );
    assert_eq!(scene.done_count(), 0, "分離中");
    stop.release();
    scene.wait_jobs();
    assert_eq!(scene.done_count(), 1);

    // 使うお手本を解析し直す間
    gate.hold();
    scene.choose_menu_item("解析", ITEM);
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert!(scene.analysis_running("prepared"), "前提");
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), analyzing(10)]
    );
    assert_eq!(scene.done_count(), 0, "使うお手本の解析中");
    gate.release();
    scene.wait_jobs();
    assert_eq!(scene.done_count(), 1);

    // 使わないオリジナルボーカル (分離で作ったほう) を解析する間
    scene.click_row(2);
    gate.hold();
    scene.choose_menu_item("解析", ITEM);
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert!(scene.analysis_running("song（ボーカル）"), "前提");
    assert!(!scene.analysis_running("prepared"), "前提");
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), count(2)]
    );
    assert_eq!(scene.done_count(), 1, "使わないほうの解析中");
    gate.release();
    scene.wait_jobs();
}

#[test]
fn t7_the_done_mark_is_hidden_while_waiting_for_the_download() {
    let mut scene = Setup::new().no_model().launch("f229-t7-waiting");
    scene.open_more();
    scene.load_prepared("prepared", &two_note_file());
    scene.load_original("song");
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false), count(2)]
    );
    assert_eq!(scene.done_count(), 1);

    scene.click_separate();

    assert!(scene.waits(1), "前提: ダウンロードを待っている");
    assert_eq!(scene.done_count(), 0);
}

#[test]
fn t7_the_button_analyzes_the_used_reference_whatever_is_selected() {
    let gate = GatedEstimator::new(Pyin::new());
    let mut scene = Setup::new()
        .manual_only()
        .estimator(gate.clone())
        .launch("f229-t7-button");
    scene.open_more();
    scene.load_prepared("a", &two_note_file());
    scene.load_prepared("b", &three_note_file());
    assert_eq!(
        scene.original_step(),
        [load_button(), analyze_button(false)]
    );
    scene.click_row(1);
    assert_eq!(
        scene.app().selected_track(),
        Some(scene.track_id(1)),
        "前提: 使わないほうを選んでいる"
    );

    scene.click_guide(ANALYZE);
    scene.wait_started(&gate);
    scene.harness.run_steps(3);
    assert_eq!(scene.original_step(), [load_button(), analyzing(10)]);
    assert!(scene.analysis_running("a"));
    assert!(!scene.analysis_running("b"));

    gate.release();
    scene.wait_jobs();
    assert!(scene.track_named("a").1.is_some());
    assert_eq!(scene.track_named("b").1, None);
    assert_eq!(scene.original_step(), [load_button(), count(2)]);
}

#[test]
fn t7_the_button_is_disabled_while_closing() {
    let fs = ScriptAutosaveFs::new();
    let mut scene = Setup::new()
        .manual_only()
        .autosave(Arc::clone(&fs) as Arc<dyn AutosaveFs>)
        .launch("f229-t7-closing");
    scene.open_more();
    scene.load_prepared("a", &two_note_file());
    let stop = scene.stop_the_shutdown(&fs);

    assert_eq!(
        scene.original_step(),
        [(Role::Button, LOAD.to_string(), true), analyze_button(true)]
    );
    assert_eq!(
        scene.guide_shown(Role::Button, ANALYZE),
        (false, Vec::new())
    );
    scene.click_guide(ANALYZE);

    assert!(!scene.session().has_running_jobs());
    assert!(!scene.analysis_running("a"));
    stop.release();
}

#[test]
fn t7_the_button_has_a_gap_above_only_when_it_comes_first() {
    // オリジナル音源がなく未解析: 題の下の中身はボタンから始まるので、上に間を空ける
    let mut scene = Setup::new().manual_only().launch("f229-t7-gap-first");
    scene.open_more();
    scene.load_prepared("a", &two_note_file());
    assert_eq!(
        scene.original_step(),
        [load_button(), analyze_button(false)]
    );
    let load = scene.guide_rect(Role::Button, LOAD);
    let analyze = scene.guide_rect(Role::Button, ANALYZE);
    assert_gap(analyze.top() - load.bottom(), 6.0);

    // 分離の文の下: 文の上には間を空けず、文とボタンの間だけを空ける
    let mut scene = Setup::new().manual_only().launch("f229-t7-gap-second");
    scene.open_more();
    scene.load_original("song");
    scene.click_separate();
    scene.wait_jobs();
    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            sentence(DONE_SENTENCE),
            analyze_button(false)
        ]
    );
    let load = scene.guide_rect(Role::Button, LOAD);
    let done = scene.guide_rect(Role::Label, DONE_SENTENCE);
    let analyze = scene.guide_rect(Role::Button, ANALYZE);
    assert_gap(done.top() - load.bottom(), 0.0);
    assert_gap(analyze.top() - done.bottom(), 6.0);
}

/// ②-1 の `音符に分ける` とメニューの項目の両方が、理由 `reason` で押せない。
#[track_caller]
fn assert_analysis_blocked(scene: &mut Scene, reason: &str) {
    assert_eq!(
        scene.guide_shown(Role::Button, ANALYZE),
        blocked(reason),
        "②-1"
    );
    assert_eq!(scene.reference_shown(), blocked(reason), "メニュー");
}

/// オリジナル音源 `song` を分離して、解析していないまま保存し、分離した音声を消してから、Windows の版を
/// `build` にして開き直す。
fn reopen_with_missing_results(label: &str, build: u32) -> Scene {
    let mut scene = Setup::new().manual_only().launch(label);
    scene.load_original("song");
    scene.press_separate();
    scene.wait_jobs();
    let saved = scene.save_as("lost-results");
    scene.new_project();
    std::fs::remove_dir_all(saved.join("sources")).unwrap();
    scene.use_windows_10(build);
    scene.open_more();
    scene.open_project_folder(saved);
    scene
}

#[test]
fn t7_a_missing_reference_has_the_reason_of_its_source() {
    // 分離した音声で、分離元があり、対応する Windows
    let mut scene = reopen_with_missing_results("f229-t7-missing", 19045);
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), analyze_button(true)]
    );
    assert_analysis_blocked(&mut scene, SEPARATED_MISSING);

    // 分離元のトラックを消した後
    scene.delete_row(0);
    assert_eq!(scene.original_step(), [load_button(), analyze_button(true)]);
    assert_analysis_blocked(&mut scene, MISSING);

    // 対応しない Windows
    let mut scene = reopen_with_missing_results("f229-t7-unsupported", 19044);
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), analyze_button(true)]
    );
    assert_analysis_blocked(&mut scene, MISSING);

    // 別に用意したもの
    let mut scene = Setup::new().manual_only().launch("f229-t7-prepared");
    scene.load_prepared("prepared", &two_note_file());
    let saved = scene.save_as("lost-prepared");
    scene.new_project();
    std::fs::remove_file(scene.tmp.path().join("prepared.wav")).unwrap();
    scene.open_more();
    scene.open_project_folder(saved);
    assert_eq!(scene.original_step(), [load_button(), analyze_button(true)]);
    assert_analysis_blocked(&mut scene, MISSING);
}

// ---- T8: 分離したオリジナルボーカルだけを消したとき ----

#[test]
fn t8_deleting_only_the_separated_vocal_offers_the_separation_again() {
    let mut scene = Setup::new().launch("f229-t8");
    scene.open_more();
    scene.load_original("song");
    let complete = [load_button(), sentence(DONE_SENTENCE), count(0)];
    assert_eq!(scene.original_step(), complete);
    let karaoke = scene.track_id(2);

    scene.delete_row(1);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false)],
        "{SEPARATE}"
    );
    assert_eq!(scene.done_count(), 0);

    scene.undo();
    assert_eq!(scene.original_step(), complete);

    scene.delete_row(1);
    scene.click_separate();
    scene.wait_jobs();
    assert_eq!(
        scene.rows(),
        [
            row("song", TrackRole::OriginalMix),
            row("song（カラオケ）", TrackRole::OriginalKaraoke),
            row("song（ボーカル）", TrackRole::OriginalVocal),
        ]
    );
    assert_eq!(scene.track_id(1), karaoke, "カラオケは同じトラック");
    assert_eq!(scene.original_step(), complete);

    // オリジナルカラオケだけを消しても、完了の文のまま
    scene.delete_row(1);
    assert_eq!(scene.track_count(), 2);
    assert_eq!(scene.original_step(), complete);
    assert_eq!(scene.done_count(), 1);
}
