//! 書き出しの開始で画面を止めないこと (f221) の、画面の流れのテスト (feature doc
//! `docs/superpowers/specs/2026-12-29-f221-export-start-no-freeze.md` の検証項目 S1〜S3、S5〜S12 と、実装計画の
//! Review Focus の 1〜3、5)。
//!
//! 「問い合わせを止める」は、偽のファイル操作が、テストが再開させるまで応答を返さないこと。 止まる時点と再開する
//! 時点は合図で決める。 期待値は literal で書く。

use std::thread::ThreadId;

use egui::accesskit::Role;
use egui::{Key, LayerId, Order};
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::{Command, ExistingDest, ExportFailure, JobKind, SessionEvent};

use super::autosave::{proposal_scene, stopped_write_scene};
use super::export::{
    CANCEL, DEPTH, ExportFs, OFFSET_SAMPLES, OVERWRITE, TITLE, export_stage_fixture, read_wav,
    source_in_use, top_files, written_summary,
};
use super::overwrite_manual::scripted_fixture;
use super::project::{CONFIRM, accepts_close, make_project};
use super::*;
use crate::export_window::ExportChoices;

const ERROR_TITLE: &str = "エラー";
/// 「手で直した音符も補正する…」の画面の問い。
const MANUAL_QUESTION: &str = "手で直した音符も補正しますか？";
/// 「それ以外」の失敗の文。
const OTHER_FAILURE: &str = "書き出しの途中で問題が起きたため、中止しました。 ほかのアプリを閉じてから、もう一度書き出してください。";

fn progress_zero() -> (Vec<String>, Vec<String>) {
    (
        vec!["書き出しています… 0%".to_string()],
        vec!["書き出しています: mix.wav 0%".to_string()],
    )
}

fn write_failure(path: &str) -> String {
    format!(
        "「{path}」に書き出せませんでした。 保存先に書き込めるか、ディスクの空き容量を確かめてください。"
    )
}

/// 止める問い合わせ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Query {
    /// `.wav` を足した名前の有無。
    Name,
    /// 書き出し先の場所。
    Dest,
    /// 音源の場所。
    Source,
}

impl Query {
    /// この問い合わせを起こす、書き出し先として選ぶ名前。 名前の有無は、`.wav` を足したときだけ調べる。
    fn picked(self) -> &'static str {
        match self {
            Query::Name => "mix",
            Query::Dest | Query::Source => "mix.wav",
        }
    }
}

/// 止める時点の確認。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    First,
    Last,
}

/// 名前の有無は最初にだけ調べるので、最後の確認で止めるのは書き出し先と音源。
const STOPPED: [(Check, Query); 5] = [
    (Check::First, Query::Name),
    (Check::First, Query::Dest),
    (Check::First, Query::Source),
    (Check::Last, Query::Dest),
    (Check::Last, Query::Source),
];

/// 次の問い合わせ `query` を止める。
fn stop_query(fixture: &Fixture, fs: &ExportFs, query: Query) -> Arc<StopHandle> {
    let (signal, handle) = StopSignal::new();
    let canonicalize = |name: &str| {
        *fs.stop_canonicalize.lock().unwrap() = Some((name.to_string(), Arc::clone(&signal)));
    };
    match query {
        Query::Name => *fs.stop_try_exists.lock().unwrap() = Some(Arc::clone(&signal)),
        Query::Dest => canonicalize("mix.wav"),
        Query::Source => canonicalize("v.wav"),
    }
    fixture.guard(handle)
}

/// 一時ファイルの作成の前で止める (始めの確認が済み、最後の確認の前)。
fn stop_before_writing(fixture: &Fixture, fs: &ExportFs) -> Arc<StopHandle> {
    let (signal, handle) = StopSignal::new();
    *fs.stop_create.lock().unwrap() = Some(signal);
    fixture.guard(handle)
}

/// `query` を選んで書き出し始め、`check` の確認の問い合わせで止める。
#[track_caller]
fn start_stopped(
    fixture: &mut Fixture,
    fs: &ExportFs,
    check: Check,
    query: Query,
) -> Arc<StopHandle> {
    let picked = fixture.tmp.path().join(query.picked());
    match check {
        Check::First => {
            let stop = stop_query(fixture, fs, query);
            fixture.open_export();
            fixture.export_to(Some(picked));
            stop.wait_arrived();
            stop
        }
        Check::Last => {
            let create = stop_before_writing(fixture, fs);
            fixture.open_export();
            fixture.export_to(Some(picked));
            create.wait_arrived();
            let stop = stop_query(fixture, fs, query);
            create.release();
            stop.wait_arrived();
            stop
        }
    }
}

/// `mklink /J` でジャンクション `link` を作って `target` を指す。
#[track_caller]
fn junction(link: &Path, target: &Path) {
    let output = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("mklink を実行できる");
    assert!(output.status.success(), "ジャンクションを作れる");
}

/// `audio\v.wav` (長さ 100 フレーム) を歌ってみたボーカルとして読み込み、`alias` を `audio` を指すジャンクションに
/// した画面。 返すのは、(画面, 偽のファイル操作, 音源, 同じ音源の別の書き方の場所)。
#[track_caller]
fn aliased_scene(label: &str) -> (Fixture, Arc<ExportFs>, PathBuf, PathBuf) {
    let fs = Arc::new(ExportFs::default());
    let files = Arc::clone(&fs);
    let mut fixture = Fixture::with_config(label, move |config, _| config.fs = files);
    let audio = fixture.tmp.path().join("audio");
    std::fs::create_dir(&audio).unwrap();
    let source = fixture
        .tmp
        .write("audio/v.wav", &wav_pcm16(1, 8000, &[1000; 100]));
    fixture.load(&source);
    let alias = fixture.tmp.path().join("alias");
    junction(&alias, &audio);
    (fixture, fs, source, alias.join("v.wav"))
}

impl Fixture {
    /// 画面の操作を通さずに、書き出しの失敗の出来事を渡して描く。
    fn inject_failure(&mut self, path: &str, failure: ExportFailure) {
        let ctx = self.harness.ctx.clone();
        let path = PathBuf::from(path);
        self.harness
            .state_mut()
            .handle_event_for_test(&ctx, SessionEvent::ExportFailed { path, failure });
        self.harness.run_steps(3);
    }

    /// 「エラー」ウィンドウが、設定画面に重なって、前にあること。
    #[track_caller]
    fn assert_error_in_front_of_export(&self, what: &str) {
        let rect = |title: &str| {
            self.harness
                .query_by_role_and_label(Role::Window, title)
                .map(|node| node.rect())
        };
        let (Some(error), Some(export)) = (rect(ERROR_TITLE), rect(TITLE)) else {
            panic!("{what}: 「エラー」と設定画面がある");
        };
        let point = error.center();
        assert!(export.contains(point), "{what}: 前提: 重なる");
        let error_layer = LayerId::new(Order::Middle, egui::Id::unique(Some(ERROR_TITLE)));
        assert_eq!(
            self.harness.ctx.layer_id_at(point),
            Some(error_layer),
            "{what}: エラーが前"
        );
    }

    /// 画面の操作を通さず、描かないで、ジョブが終わるまで出来事を処理する (最小化中の扱い)。
    #[track_caller]
    fn finish_jobs_without_drawing(&mut self) {
        let ctx = self.harness.ctx.clone();
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session().has_running_jobs() {
            self.harness.state_mut().logic_pass(&ctx, None);
            assert!(Instant::now() < deadline, "ジョブが終わらない");
            std::thread::yield_now();
        }
        for _ in 0..3 {
            self.harness.state_mut().logic_pass(&ctx, None);
        }
    }

    /// 今の設定と内容を決めて、画面の操作を通さずに `dest` への書き出しを始める (`.wav` を足したときと同じく、
    /// 名前の有無を調べる)。
    #[track_caller]
    fn start_export_from_session(&mut self, dest: PathBuf) {
        let prepared = self
            .session_mut()
            .prepare_export(&ExportChoices::default().settings(), None);
        let Ok(prepared) = prepared else {
            panic!("書き出しの内容を決められる");
        };
        let started = self
            .session_mut()
            .start_export(prepared, dest, ExistingDest::Ask);
        assert!(started.is_ok(), "書き出しを始められる");
    }
}

// ---- S1: 問い合わせを止めたまま、画面が動く ----

#[test]
fn s1_a_stopped_query_leaves_the_screen_working() {
    for query in [Query::Name, Query::Dest, Query::Source] {
        let (mut fixture, fs) = export_stage_fixture("ex-s1");
        let stop = stop_query(&fixture, &fs, query);
        let mix = fixture.tmp.path().join("mix.wav");
        fixture.open_export();
        fixture.export_to(Some(fixture.tmp.path().join(query.picked())));
        stop.wait_arrived();
        fixture.harness.run_steps(5);

        assert_eq!(fixture.export_window_count(), 0, "{query:?}: 設定画面");
        assert_eq!(fixture.progress_rows(), progress_zero(), "{query:?}");
        // 再生と編集ができる
        fixture.harness.key_press(Key::Space);
        fixture.harness.run_steps(3);
        assert!(fixture.session().is_playing(), "{query:?}: 再生");
        let track = fixture.track_id(0);
        assert!(
            fixture
                .session_mut()
                .apply(Command::SetVolume { track, db: -6.0 })
        );
        fixture.harness.run_steps(3);
        assert_eq!(fixture.track_at(0).volume_db, -6.0, "{query:?}: 編集");
        fixture.harness.key_press(Key::Space);
        fixture.harness.run_steps(3);
        assert!(!mix.exists(), "{query:?}: まだ書いていない");

        stop.release();
        fixture.wait_jobs();

        assert_eq!(read_wav(&mix).frames(), 100, "{query:?}");
        assert_eq!(fixture.error_messages(), Vec::<String>::new(), "{query:?}");
    }
}

// ---- S2・S3: キャンセルと終了は、応答を待たない ----

#[test]
fn s2_cancel_ends_the_job_without_waiting_for_the_query() {
    for (check, query) in STOPPED {
        let what = format!("{check:?} {query:?}");
        let (mut fixture, fs) = export_stage_fixture("ex-s2");
        let mix = fixture.tmp.write("mix.wav", b"old");
        let stop = start_stopped(&mut fixture, &fs, check, query);
        fixture.harness.run_steps(3);
        let assert_quiet = |fixture: &Fixture, when: &str| {
            assert_eq!(fixture.export_window_count(), 0, "{what}: {when}");
            assert!(!fixture.asks_to_overwrite("mix.wav"), "{what}: {when}");
            assert_eq!(
                fixture.error_messages(),
                Vec::<String>::new(),
                "{what}: {when}"
            );
            assert_eq!(std::fs::read(&mix).unwrap(), b"old", "{what}: {when}");
        };

        let started = Instant::now();
        fixture.click_button(CANCEL);
        fixture.wait_jobs();

        assert!(started.elapsed() < WAIT_LIMIT, "{what}: 応答を待たない");
        assert_quiet(&fixture, "キャンセルの後");
        // 応答しない問い合わせが残ったまま、次の書き出しと音源の読み込みができる
        let next = fixture.tmp.path().join("next.wav");
        fixture.open_export();
        fixture.export_to(Some(next.clone()));
        fixture.wait_jobs();
        assert_eq!(read_wav(&next).frames(), 100, "{what}");
        fixture.load_short("歌ってみたボーカル", "w.wav");
        assert_eq!(fixture.track_count(), 2, "{what}");

        // 後から応答が返っても、変わらない
        stop.release();
        fixture.harness.run_steps(5);
        assert_quiet(&fixture, "応答の後");
        assert!(!fixture.session().has_running_jobs(), "{what}");
    }
}

#[test]
fn s3_closing_does_not_wait_for_the_query() {
    for (check, query) in STOPPED {
        let what = format!("{check:?} {query:?}");
        let (mut fixture, fs) = export_stage_fixture("ex-s3");
        fixture.save_as("p0");
        let mix = fixture.tmp.write("mix.wav", b"old");
        let _stop = start_stopped(&mut fixture, &fs, check, query);

        let started = Instant::now();
        fixture.request_close();

        assert!(started.elapsed() < WAIT_LIMIT, "{what}: 応答を待たない");
        assert!(fixture.app().shutting_down_for_test(), "{what}: 終了");
        assert!(!fixture.session().has_running_jobs(), "{what}");
        assert_eq!(std::fs::read(&mix).unwrap(), b"old", "{what}");
    }
}

// ---- S5: 同じパスは、その場で断る ----

#[test]
fn s5_the_same_path_is_refused_without_asking_the_file_system() {
    // `.wav` を自分で付けたときと、アプリが足したとき
    for picked in ["v.wav", "v"] {
        let (mut fixture, fs) = export_stage_fixture("ex-s5");
        let source = fixture.tmp.path().join("v.wav");
        let bytes = std::fs::read(&source).unwrap();
        let before = fs.queries().len();
        fixture.open_export();

        fixture.export_to(Some(fixture.tmp.path().join(picked)));

        assert_eq!(
            fixture.error_messages(),
            [source_in_use(&source)],
            "{picked}"
        );
        assert_eq!(fixture.export_window_count(), 1, "{picked}");
        assert!(!fixture.asks_to_overwrite("v.wav"), "{picked}");
        assert!(!fixture.session().has_running_jobs(), "{picked}");
        assert_eq!(std::fs::read(&source).unwrap(), bytes, "{picked}");
        assert_eq!(fs.queries().len(), before, "{picked}: 問い合わせない");
    }
}

// ---- S6・S7: ジョブが断る ----

/// ジョブが断る前の、「エラー」ウィンドウ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrorBefore {
    NeverShown,
    ShownAndClosed,
    Open,
}

#[test]
fn s6_another_spelling_is_refused_by_the_job_with_the_error_in_front() {
    for before in [
        ErrorBefore::NeverShown,
        ErrorBefore::ShownAndClosed,
        ErrorBefore::Open,
    ] {
        let what = format!("{before:?}");
        let (mut fixture, _fs, source, other) = aliased_scene("ex-s6");
        let bytes = std::fs::read(&source).unwrap();
        let mut expected = Vec::new();
        if before != ErrorBefore::NeverShown {
            fixture.inject_failure(r"C:\a\mix.wav", ExportFailure::Write);
        }
        match before {
            ErrorBefore::NeverShown => {}
            ErrorBefore::ShownAndClosed => fixture.click_button("閉じる"),
            ErrorBefore::Open => expected.push(write_failure(r"C:\a\mix.wav")),
        }
        fixture.open_export();

        fixture.export_to(Some(other.clone()));
        fixture.wait_jobs();
        fixture.harness.run_steps(3);

        expected.push(source_in_use(&other));
        assert_eq!(fixture.error_messages(), expected, "{what}");
        assert_eq!(fixture.export_window_count(), 1, "{what}");
        fixture.assert_error_in_front_of_export(&what);
        assert!(!fixture.asks_to_overwrite("v.wav"), "{what}");
        assert_eq!(std::fs::read(&source).unwrap(), bytes, "{what}");
    }
}

#[test]
fn s7_a_destination_taken_after_the_start_is_refused_at_the_last_check() {
    // 書き出し先の読み込みが、最後の確認の前に済んだときと、途中のとき
    for loading in [false, true] {
        let fs = ScriptFs::new();
        let mut fixture = Fixture::with_fs("ex-s7", Arc::clone(&fs));
        fixture.load_short("歌ってみたボーカル", "v.wav");
        let bytes = wav_pcm16(1, 8000, &[2000; 200]);
        let mix = fixture.tmp.write("mix.wav", &bytes);
        let create = fixture.guard(fs.stop(Op::CreateNew, "utattemix-export-*.tmp"));
        fixture.open_export();
        fixture.export_to(Some(mix.clone()));
        create.wait_arrived();
        let reading = loading.then(|| fixture.guard(fs.stop(Op::OpenRead, "mix.wav")));

        fixture.start_load("歌ってみたボーカル", &mix);
        match &reading {
            Some(stop) => stop.wait_arrived(),
            None => fixture.step_until("読み込みが終わらない", |fixture| {
                fixture.track_count() == 2
            }),
        }
        create.release();
        fixture.step_until("書き出しが終わらない", |fixture| {
            let jobs = fixture.session().jobs();
            !jobs.iter().any(|job| job.kind == JobKind::Export)
        });
        fixture.harness.run_steps(3);

        assert_eq!(fixture.error_messages(), [source_in_use(&mix)], "{loading}");
        assert_eq!(fixture.export_window_count(), 1, "{loading}");
        fixture.assert_error_in_front_of_export(&format!("{loading}"));
        assert_eq!(std::fs::read(&mix).unwrap(), bytes, "{loading}");
        let left: Vec<String> = top_files(fixture.tmp.path())
            .into_iter()
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert_eq!(left, Vec::<String>::new(), "{loading}: 一時ファイル");
    }
}

// ---- S8: 足した名前の上書きの確認 ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Cancel,
    Escape,
    Overwrite,
}

#[test]
fn s8_the_question_comes_over_the_reopened_window() {
    let here: ThreadId = std::thread::current().id();
    // ファイルがあるときと、あるかを調べられないとき
    for unknown in [false, true] {
        for answer in [Answer::Cancel, Answer::Escape, Answer::Overwrite] {
            let what = format!("{unknown} {answer:?}");
            let (mut fixture, fs) = export_stage_fixture("ex-s8");
            let mix = fixture.tmp.path().join("mix.wav");
            if unknown {
                fs.fail_try_exists.store(true, Ordering::SeqCst);
            } else {
                fixture.tmp.write("mix.wav", b"old");
            }
            let before = std::fs::read(&mix).ok();
            fixture.open_export();

            fixture.export_to(Some(fixture.tmp.path().join("mix")));
            fixture.wait_for_overwrite_question("mix.wav");

            assert_eq!(fixture.export_window_count(), 1, "{what}");
            assert!(!fixture.session().has_running_jobs(), "{what}");
            assert_eq!(std::fs::read(&mix).ok(), before, "{what}: 書かない");
            match answer {
                Answer::Cancel => fixture.click_button(CANCEL),
                Answer::Escape => {
                    fixture.harness.key_press(Key::Escape);
                    fixture.harness.run();
                }
                Answer::Overwrite => {
                    fixture.click_button(OVERWRITE);
                    fixture.wait_jobs();
                    fixture.harness.run_steps(3);
                }
            }
            assert!(!fixture.asks_to_overwrite("mix.wav"), "{what}");
            if answer == Answer::Overwrite {
                assert_eq!(read_wav(&mix).frames(), 100, "{what}");
                assert_eq!(fixture.export_window_count(), 0, "{what}");
            } else {
                assert_eq!(std::fs::read(&mix).ok(), before, "{what}");
                assert_eq!(fixture.export_window_count(), 1, "{what}");
            }
            let queried: Vec<ThreadId> = fs
                .queries()
                .into_iter()
                .filter(|(path, _)| *path == mix)
                .map(|(_, thread)| thread)
                .collect();
            assert!(!queried.is_empty(), "{what}: 名前の有無を調べる");
            assert!(!queried.contains(&here), "{what}: UI スレッドでない");
        }
    }
}

#[test]
fn s8_a_typed_extension_is_not_asked_about() {
    let (mut fixture, fs) = export_stage_fixture("ex-s8-typed");
    fs.fail_try_exists.store(true, Ordering::SeqCst);
    let mix = fixture.tmp.write("mix.wav", b"old");
    fixture.open_export();

    fixture.export_to(Some(mix.clone()));
    fixture.wait_jobs();
    fixture.harness.run_steps(3);

    assert!(!fixture.asks_to_overwrite("mix.wav"));
    assert_eq!(read_wav(&mix).frames(), 100);
}

// ---- S9: 確認は音源を待たず、使用中なら上書きしない ----

#[test]
fn s9_the_question_does_not_wait_for_the_sources_and_the_sources_still_win() {
    // 確認の間に書き出し先を読み込む。 同じパスと、別の書き方のパス
    for other_spelling in [false, true] {
        let what = format!("{other_spelling}");
        let (mut fixture, fs, _source, other) = aliased_scene("ex-s9");
        let bytes = wav_pcm16(1, 8000, &[2000; 200]);
        let dest = fixture.tmp.write("audio/mix.wav", &bytes);
        let stop = stop_query(&fixture, &fs, Query::Source);
        fixture.open_export();
        fixture.export_to(Some(dest.with_extension("")));
        fixture.wait_for_overwrite_question("mix.wav");

        let load = if other_spelling {
            other.with_file_name("mix.wav")
        } else {
            dest.clone()
        };
        fixture
            .session_mut()
            .start_load(TrackRole::CoverVocal, load);
        fixture.wait_jobs();
        assert_eq!(fixture.track_count(), 2, "{what}: 前提: 読み込んだ");
        fixture.click_button(OVERWRITE);
        if other_spelling {
            stop.wait_arrived();
            assert_eq!(fixture.error_messages(), Vec::<String>::new(), "{what}");
            stop.release();
            fixture.wait_jobs();
            fixture.harness.run_steps(3);
        }

        assert_eq!(fixture.error_messages(), [source_in_use(&dest)], "{what}");
        assert_eq!(fixture.export_window_count(), 1, "{what}");
        fixture.assert_error_in_front_of_export(&what);
        assert!(!fixture.asks_to_overwrite("mix.wav"), "{what}");
        assert_eq!(std::fs::read(&dest).unwrap(), bytes, "{what}");
    }
}

// ---- S10: 問い合わせの失敗と、ほかの失敗 ----

#[test]
fn s10_a_query_that_breaks_down_shows_the_other_failure() {
    for check in [Check::First, Check::Last] {
        let (mut fixture, fs) = export_stage_fixture("ex-s10");
        let mix = fixture.tmp.write("mix.wav", b"old");
        let create = (check == Check::Last).then(|| stop_before_writing(&fixture, &fs));
        if create.is_none() {
            fs.panic_canonicalize.store(true, Ordering::SeqCst);
        }
        fixture.open_export();
        fixture.export_to(Some(mix.clone()));
        if let Some(create) = create {
            create.wait_arrived();
            fs.panic_canonicalize.store(true, Ordering::SeqCst);
            create.release();
        }
        fixture.wait_jobs();
        fixture.harness.run_steps(3);

        assert_eq!(fixture.error_messages(), [OTHER_FAILURE], "{check:?}");
        assert_eq!(fixture.export_window_count(), 0, "{check:?}");
        assert_eq!(std::fs::read(&mix).unwrap(), b"old", "{check:?}");
    }
}

#[test]
fn s10_a_failing_query_still_compares_the_paths() {
    // 違うパスは書き出し、最後の確認の前に同じパスが使用中になれば断る
    for taken in [false, true] {
        let (mut fixture, fs) = export_stage_fixture("ex-s10-fail");
        fs.fail_canonicalize.store(true, Ordering::SeqCst);
        let mix = fixture.tmp.write("mix.wav", b"old");
        let create = stop_before_writing(&fixture, &fs);
        fixture.open_export();
        fixture.export_to(Some(mix.clone()));
        create.wait_arrived();
        let _hold = taken.then(|| fixture.session().hold_source_file(&mix));

        create.release();
        fixture.wait_jobs();
        fixture.harness.run_steps(3);

        if taken {
            assert_eq!(fixture.error_messages(), [source_in_use(&mix)]);
            assert_eq!(std::fs::read(&mix).unwrap(), b"old");
        } else {
            assert_eq!(fixture.error_messages(), Vec::<String>::new());
            assert_eq!(read_wav(&mix).frames(), 100);
        }
    }
}

#[test]
fn other_failures_do_not_open_the_window() {
    let failures = [
        ExportFailure::MissingAnalysis {
            track_name: "歌".to_string(),
        },
        ExportFailure::RenderFailed {
            track_name: "歌".to_string(),
            at: Seconds(1.0),
        },
        ExportFailure::Write,
        ExportFailure::Replace,
        ExportFailure::Other,
    ];
    for failure in failures {
        let what = format!("{failure:?}");
        let (mut fixture, _fs) = export_stage_fixture("ex-other");
        fixture.inject_failure(r"C:\a\mix.wav", failure);

        assert_eq!(fixture.error_messages().len(), 1, "{what}");
        assert_eq!(fixture.export_window_count(), 0, "{what}");
    }
}

// ---- S11: ほかの画面や操作と重なったとき ----

#[test]
fn s11_the_question_waits_until_the_other_dialog_is_closed() {
    let (mut fixture, fs) = export_stage_fixture("ex-s11-dialog");
    fixture.tmp.write("mix.wav", b"old");
    let stop = stop_query(&fixture, &fs, Query::Name);
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    stop.wait_arrived();
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM), "前提: ほかの確認");

    stop.release();
    fixture.wait_jobs();
    fixture.harness.run_steps(3);

    assert!(fixture.has_label(CONFIRM));
    assert!(!fixture.asks_to_overwrite("mix.wav"), "閉じるまで出ない");
    assert!(!fixture.has_button(OVERWRITE), "閉じるまで押せない");
    assert_eq!(
        fixture.export_window_count(),
        1,
        "設定画面は、出来事を受けた時点で開く"
    );

    let cancel = fixture.query_part(Role::Button, CANCEL);
    assert!(cancel.is_some(), "確認の「{CANCEL}」がある");
    if let Some(cancel) = cancel {
        cancel.click_accesskit();
    }
    // 押した描画では、確認を閉じるだけ
    fixture.harness.step();
    assert!(!fixture.asks_to_overwrite("mix.wav"), "閉じる描画");
    fixture.harness.step();
    assert!(!fixture.has_label(CONFIRM), "前提: 閉じた");
    // 閉じた次の描画から、設定画面のボタンは押せない (確認の最初の描画は大きさを測るだけで、文はその次に出る)
    assert!(
        fixture.export_button_disabled("書き出す…"),
        "閉じた次の描画で出る"
    );
    fixture.harness.step();
    assert!(fixture.asks_to_overwrite("mix.wav"), "確認の文");
}

/// 手で直した音符を持つボーカルの画面で、名前の有無の問い合わせを止めて `mix` に書き出し始め、「手で直した音符も
/// 補正する…」の画面を開く。 この画面は、上書きの確認より後に描く。 返すのは、(画面, 問い合わせを再開する手)。
#[track_caller]
fn manual_dialog_while_checking(
    label: &str,
    prepare: impl FnOnce(&mut Fixture, &ScriptFs),
) -> (Fixture, Arc<ScriptFs>, Arc<StopHandle>) {
    let (mut fixture, fs) = scripted_fixture(label, |_| {});
    prepare(&mut fixture, &fs);
    fixture.tmp.write("mix.wav", b"old");
    let checking = fixture.guard(fs.stop(Op::TryExists, "mix.wav"));
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    checking.wait_arrived();
    fixture.open_overwrite();
    (fixture, fs, checking)
}

#[test]
fn s11_the_question_does_not_replace_a_dialog_drawn_after_it() {
    let (mut fixture, _fs, checking) = manual_dialog_while_checking("ex-s11-manual", |_, _| {});

    checking.release();
    fixture.wait_jobs();
    fixture.harness.run_steps(3);

    assert!(!fixture.asks_to_overwrite("mix.wav"), "閉じるまで出ない");
    assert!(fixture.has_label(MANUAL_QUESTION), "画面は入れ替わらない");
    fixture.click_button(CANCEL);
    fixture.harness.run_steps(3);
    assert!(fixture.asks_to_overwrite("mix.wav"), "閉じた後に出る");
}

#[test]
fn s11_the_question_waits_until_the_recovery_proposal_is_answered() {
    let mut fixture = proposal_scene("ex-s11-proposal");
    let source = fixture
        .tmp
        .write("v.wav", &wav_pcm16(1, 8000, &[1000; 100]));
    fixture
        .session_mut()
        .start_load(TrackRole::CoverVocal, source);
    fixture.wait_jobs();
    fixture.tmp.write("mix.wav", b"old");
    let dest = fixture.tmp.path().join("mix.wav");

    fixture.start_export_from_session(dest);
    fixture.wait_jobs();
    fixture.harness.run_steps(3);

    assert!(!fixture.asks_to_overwrite("mix.wav"), "提案の間は出ない");
    assert!(fixture.proposal_shown(), "提案が出たまま");
    fixture.click_button("破棄する");
    fixture.harness.run_steps(3);
    assert!(fixture.asks_to_overwrite("mix.wav"), "提案の後に出る");
}

#[test]
fn s11_the_open_window_keeps_its_choices() {
    let (mut fixture, fs) = export_stage_fixture("ex-s11-choices");
    let mix = fixture.tmp.write("mix.wav", b"old");
    let stop = stop_query(&fixture, &fs, Query::Name);
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    stop.wait_arrived();
    fixture.open_export();
    fixture.choose_export(DEPTH, "16 bit");

    stop.release();
    fixture.wait_for_overwrite_question("mix.wav");

    assert_eq!(fixture.selected(DEPTH), "16 bit");
    // 上書きするのは、`書き出す…` を押した時点の設定 (24 bit)
    fixture.click_button(OVERWRITE);
    fixture.wait_jobs();
    assert_eq!(read_wav(&mix).bits, 24);
}

#[test]
fn s11_the_question_and_the_error_come_after_a_replacement() {
    for refused in [false, true] {
        let what = format!("{refused}");
        let (mut fixture, fs, _source, other) = aliased_scene("ex-s11-replaced");
        fixture.save_as("p0");
        let old = fixture.tmp.write("mix.wav", b"old");
        let (query, picked) = if refused {
            (Query::Source, other.clone())
        } else {
            (Query::Name, fixture.tmp.path().join("mix"))
        };
        let stop = stop_query(&fixture, &fs, query);
        fixture.open_export();
        fixture.export_to(Some(picked));
        stop.wait_arrived();
        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 0, "{what}: 前提: 差し替わった");

        stop.release();
        fixture.wait_jobs();
        fixture.harness.run_steps(3);

        if refused {
            assert_eq!(fixture.error_messages(), [source_in_use(&other)]);
            assert_eq!(fixture.export_window_count(), 1);
            fixture.assert_error_in_front_of_export(&what);
        } else {
            assert!(fixture.asks_to_overwrite("mix.wav"), "{what}");
            fixture.click_button(OVERWRITE);
            fixture.wait_jobs();
            assert_eq!(read_wav(&old).frames(), 100, "{what}: 始めた時点の内容");
        }
    }
}

#[test]
fn s11_the_previous_result_goes_at_the_start_and_does_not_come_back() {
    let (mut fixture, fs) = export_stage_fixture("ex-s11-result");
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("first.wav")));
    fixture.wait_jobs();
    fixture.harness.run_steps(3);
    fixture.assert_result(Some(&written_summary("first.wav")), "前の結果");
    fixture.tmp.write("mix.wav", b"old");
    let stop = stop_query(&fixture, &fs, Query::Name);

    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    stop.wait_arrived();
    fixture.harness.run_steps(3);
    fixture.assert_result(None, "始めた時点");
    stop.release();
    fixture.wait_for_overwrite_question("mix.wav");
    fixture.click_button(CANCEL);
    fixture.harness.run_steps(3);

    fixture.assert_result(None, "やめた後");
}

/// 確認が出る前の、途中の操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Midway {
    Drag,
    Typing,
}

/// 途中の操作の状態。
#[derive(Debug, Clone, PartialEq)]
struct Observed {
    in_transaction: bool,
    volume_db: f64,
    committed_volume_db: f64,
    offset: i64,
    committed_offset: i64,
}

fn observe(fixture: &Fixture) -> Observed {
    let committed = &fixture.session().committed_document().tracks()[0];
    Observed {
        in_transaction: fixture.session().in_transaction(),
        volume_db: fixture.track_at(0).volume_db,
        committed_volume_db: committed.volume_db,
        offset: fixture.track_at(0).offset.0,
        committed_offset: committed.offset.0,
    }
}

/// `midway` の途中で、保存先の上書きの確認 (`export` が偽) か書き出し先の上書きの確認 (真) を出し、操作を
/// 続けて、確認を閉じる。 返すのは、各段階の状態。
#[track_caller]
fn midway_states(midway: Midway, export: bool) -> Vec<Observed> {
    let (mut fixture, fs) = export_stage_fixture("ex-s11-midway");
    fixture.show_detail_with_room();
    fixture.click_row(0);
    fixture.tmp.write("mix.wav", b"old");
    let stop = export.then(|| {
        let stop = stop_query(&fixture, &fs, Query::Name);
        fixture.open_export();
        fixture.export_to(Some(fixture.tmp.path().join("mix")));
        stop.wait_arrived();
        stop
    });
    let end = fixture.volume_slider_at(40.0 / 66.0);
    match midway {
        Midway::Drag => {
            let start = fixture.volume_slider_at(60.0 / 66.0);
            let middle = fixture.volume_slider_at(50.0 / 66.0);
            fixture.harness.hover_at(start);
            fixture.harness.drag_at(start);
            fixture.harness.run_steps(2);
            fixture.harness.hover_at(middle);
            fixture.harness.run_steps(2);
        }
        Midway::Typing => fixture.replace_text(OFFSET_SAMPLES, "400"),
    }
    let mut states = vec![observe(&fixture)];

    let question = match &stop {
        Some(stop) => {
            stop.release();
            "「mix.wav」はすでにあります。 上書きしますか？".to_string()
        }
        None => {
            let path = fixture.tmp.path().join("other.voxproj");
            let ctx = fixture.harness.ctx.clone();
            let question = format!(
                "「{}」には別のプロジェクトがあります。上書きしますか?",
                path.display()
            );
            fixture
                .harness
                .state_mut()
                .handle_event_for_test(&ctx, SessionEvent::ProjectOverwriteConfirmNeeded { path });
            question
        }
    };
    fixture.step_until("確認が出ない", |fixture| fixture.has_label(&question));
    states.push(observe(&fixture));
    match midway {
        Midway::Drag => {
            fixture.harness.hover_at(end);
            fixture.harness.run_steps(2);
            states.push(observe(&fixture));
            fixture.harness.drop_at(end);
        }
        Midway::Typing => fixture.harness.key_press(Key::Enter),
    }
    fixture.harness.run_steps(3);
    states.push(observe(&fixture));
    fixture.click_button(CANCEL);
    fixture.harness.run_steps(3);
    states.push(observe(&fixture));
    states
}

#[test]
fn s11_the_question_treats_a_drag_and_typing_like_the_save_question() {
    for midway in [Midway::Drag, Midway::Typing] {
        let states = midway_states(midway, true);
        assert_eq!(states, midway_states(midway, false), "{midway:?}");
        // 2 つの経路が「何も起きない」同士で一致しても通らないように、操作が効いて確定したことも確かめる
        let (first, last) = (&states[0], &states[states.len() - 1]);
        match midway {
            Midway::Drag => {
                assert!(first.in_transaction, "ドラッグの途中: {first:?}");
                assert!((first.volume_db - -10.0).abs() < 0.001, "{first:?}");
                assert!(!last.in_transaction, "{last:?}");
                assert!((last.committed_volume_db - -20.0).abs() < 0.001, "{last:?}");
            }
            // 入力の途中は、取引を始めない
            Midway::Typing => {
                assert_eq!(first.committed_offset, 0, "{first:?}");
                assert_eq!(last.committed_offset, 400, "{last:?}");
            }
        }
    }
}

// ---- S12: 差し替えの保留と終了 ----

#[test]
fn s12_checking_in_the_background_does_not_hold_a_replacement() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("ex-s12-open", Arc::clone(&fs));
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.save_as("p0");
    let other = fixture.tmp.write("s.wav", &silent_wav(1, &[]));
    let project = make_project(fixture.tmp.path(), "p1", &[&other], &[]);
    let open = fixture.guard(fs.stop(Op::OpenRead, "s.wav"));
    fixture.dialog.push_folder(Some(project));
    fixture.file_item("開く…");
    open.wait_arrived();
    fixture.tmp.write("mix.wav", b"old");
    let checking = fixture.guard(fs.stop(Op::TryExists, "mix.wav"));
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    checking.wait_arrived();

    open.release();
    fixture.step_until("差し替わらない", |fixture| {
        fixture.track_at(0).name == "s"
    });

    assert!(!fixture.asks_to_overwrite("mix.wav"), "確認の前");
    checking.release();
    fixture.wait_for_overwrite_question("mix.wav");
}

#[test]
fn s12_checking_in_the_background_does_not_hold_the_operation_after_saving() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("ex-s12-save", Arc::clone(&fs));
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.save_as("p0");
    fixture.set_volume(-3.0);
    let save = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存する");
    save.wait_arrived();
    fixture.tmp.write("mix.wav", b"old");
    let checking = fixture.guard(fs.stop(Op::TryExists, "mix.wav"));
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    checking.wait_arrived();

    save.release();
    fixture.wait_saved();
    fixture.harness.run_steps(3);

    assert_eq!(fixture.track_count(), 0, "確認の前は、新規に進む");
    checking.release();
    fixture.wait_for_overwrite_question("mix.wav");
}

#[test]
fn s12_the_operation_after_saving_goes_before_a_question_that_waits_its_turn() {
    let mut save = None;
    let (mut fixture, _fs, checking) =
        manual_dialog_while_checking("ex-s12-order", |fixture, fs| {
            let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
            let dir = fixture.tmp.path().join("saved");
            fixture.dialog.push_save(Some(dir));
            fixture.file_item("新規プロジェクト");
            fixture.click_button("保存する");
            stop.wait_arrived();
            save = Some(stop);
        });
    let Some(save) = save else {
        panic!("保存を止めた");
    };
    // 保存に続く新規と、確認の両方が、開いている画面を待つ
    save.release();
    fixture.wait_saved();
    checking.release();
    fixture.wait_jobs();
    fixture.harness.run_steps(3);
    assert_eq!(fixture.track_count(), 1, "前提: 画面の間は進まない");

    fixture.click_button(CANCEL);
    fixture.wait_reopen();
    fixture.harness.run_steps(3);

    assert_eq!(fixture.track_count(), 0, "新規が先に進む");
    assert!(fixture.asks_to_overwrite("mix.wav"), "その上に確認が出る");
}

#[test]
fn s12_closing_drops_the_question_that_has_not_come_up() {
    let (mut fixture, fs) = export_stage_fixture("ex-s12-close");
    let mix = fixture.tmp.write("mix.wav", b"old");
    let stop = stop_query(&fixture, &fs, Query::Name);
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    stop.wait_arrived();
    // 未保存の変更があるので、終了の確認が出る
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM), "前提: 終了の確認");
    stop.release();
    fixture.wait_jobs();

    fixture.click_button("保存しない");
    fixture.harness.run_steps(5);

    assert!(fixture.app().shutting_down_for_test(), "終了");
    assert!(!fixture.asks_to_overwrite("mix.wav"), "出ない");
    assert_eq!(std::fs::read(&mix).unwrap(), b"old");
}

#[test]
fn s12_nothing_comes_up_after_closing_is_decided() {
    let (mut fixture, stop) = stopped_write_scene("ex-s12-shutdown");
    fixture.push_close();
    fixture.harness.step();
    fixture.harness.run_steps(2);
    assert!(fixture.app().shutting_down_for_test(), "前提: 終了の待ち");

    fixture.inject_failure(r"C:\a\mix.wav", ExportFailure::SourceInUse);

    assert_eq!(fixture.export_window_count(), 0);
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    stop.release();
}

#[test]
fn s12_a_close_is_not_accepted_while_the_question_is_shown() {
    let (mut fixture, _fs) = export_stage_fixture("ex-s12-refused");
    fixture.save_as("p0");
    fixture.tmp.write("mix.wav", b"old");
    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    fixture.wait_for_overwrite_question("mix.wav");

    let commands = fixture.request_close();

    assert!(!accepts_close(&commands), "{commands:?}");
    assert!(!fixture.app().shutting_down_for_test());
    assert!(fixture.asks_to_overwrite("mix.wav"));
}

// ---- Review Focus ----

#[test]
fn an_abandoned_query_does_not_mix_into_the_next_export() {
    let (mut fixture, fs) = export_stage_fixture("ex-rf1");
    let mix = fixture.tmp.write("mix.wav", b"old");
    let stop = start_stopped(&mut fixture, &fs, Check::First, Query::Name);
    fixture.harness.run_steps(3);
    fixture.click_button(CANCEL);
    fixture.wait_jobs();
    std::fs::remove_file(&mix).unwrap();

    fixture.open_export();
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    fixture.wait_jobs();
    stop.release();
    fixture.harness.run_steps(5);

    assert!(!fixture.asks_to_overwrite("mix.wav"));
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    assert_eq!(read_wav(&mix).frames(), 100);
}

#[test]
fn closing_while_the_question_waits_for_its_turn_closes_without_asking() {
    let mut fixture = proposal_scene("ex-rf2");
    let source = fixture
        .tmp
        .write("v.wav", &wav_pcm16(1, 8000, &[1000; 100]));
    fixture
        .session_mut()
        .start_load(TrackRole::CoverVocal, source);
    fixture.wait_jobs();
    // 未保存の変更がないので、閉じる要求はそのまま通る (提案の間はメニューで保存できないので、直接保存する)
    let view = fixture.app().view_settings();
    let dir = fixture.tmp.path().join("p0");
    let base = fixture.tmp.path().to_path_buf();
    assert!(fixture.session_mut().save_project(dir, view, base, false));
    fixture.wait_saved();
    let mix = fixture.tmp.write("mix.wav", b"old");
    fixture.start_export_from_session(mix.clone());
    fixture.wait_jobs();
    fixture.harness.run_steps(3);
    assert!(fixture.proposal_shown(), "前提: 順番を待つ");

    fixture.push_close();
    fixture.harness.step();
    fixture.harness.run_steps(5);

    assert!(fixture.app().shutting_down_for_test(), "閉じられる");
    assert!(!fixture.asks_to_overwrite("mix.wav"), "確認は出ない");
    assert_eq!(std::fs::read(&mix).unwrap(), b"old");
}

#[test]
fn a_result_that_arrives_without_drawing_is_shown_when_drawing_returns() {
    for refused in [false, true] {
        let what = format!("{refused}");
        let (mut fixture, fs, _source, other) = aliased_scene("ex-rf5");
        // 前に出して閉じた「エラー」ウィンドウは、設定画面より後ろの順になる
        fixture.inject_failure(r"C:\a\mix.wav", ExportFailure::Write);
        fixture.click_button("閉じる");
        fixture.tmp.write("audio/mix.wav", b"old");
        let (query, picked) = if refused {
            (Query::Source, other.clone())
        } else {
            (Query::Name, fixture.tmp.path().join("audio").join("mix"))
        };
        let stop = stop_query(&fixture, &fs, query);
        fixture.open_export();
        fixture.export_to(Some(picked));
        stop.wait_arrived();

        stop.release();
        fixture.finish_jobs_without_drawing();
        fixture.harness.run();

        assert_eq!(fixture.export_window_count(), 1, "{what}");
        if refused {
            assert_eq!(fixture.error_messages(), [source_in_use(&other)]);
            fixture.assert_error_in_front_of_export(&what);
        } else {
            assert!(fixture.asks_to_overwrite("mix.wav"), "{what}");
        }
    }
}
