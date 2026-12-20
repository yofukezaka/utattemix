//! `assert_close` と `Fixture::calibrate` の、失敗時の診断の出力のテスト (feature doc f068 の T1・T2)。
//!
//! 時々失敗する `app_tests::lane` のテストの原因を調べるため、失敗した位置 (呼び出し元の行) と、
//! `calibrate` が測った値をメッセージに出す。 期待値は literal。
//! あわせて、`Fixture::load` が出力ストリームの開き直しを待つことのテスト (Issue #141 の原因の修正) も置く。

use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

use super::audio::NO_COVER_VOCAL_NOTICE;
use super::*;

/// パニックした位置のファイル名・行と、メッセージ。
type PanicRecord = (String, u32, String);

thread_local! {
    /// `Some` のスレッドのパニックだけを記録する (出力しない)。 `None` のスレッドは元のフックに渡す。
    static RECORDED: RefCell<Option<Option<PanicRecord>>> = const { RefCell::new(None) };
}

/// 記録するフックを 1 回だけ差し込む。 記録先が有効でないスレッドは、差し込む前のフックに渡す。
fn install_hook() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let recorded = RECORDED
                .try_with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let Some(record) = slot.as_mut() else {
                        return false;
                    };
                    let message = info
                        .payload()
                        .downcast_ref::<&str>()
                        .map(|text| (*text).to_string())
                        .or_else(|| info.payload().downcast_ref::<String>().cloned())
                        .unwrap_or_default();
                    let (file, line) = info.location().map_or((String::new(), 0), |location| {
                        (location.file().to_string(), location.line())
                    });
                    *record = Some((file, line, message));
                    true
                })
                // 記録先に触れないスレッド (終了処理中) は、元のフックに渡す
                .unwrap_or(false);
            if !recorded {
                previous(info);
            }
        }));
    });
}

/// `f` を呼び、パニックしたらその位置のファイル名・行とメッセージを返す。 パニックしなければ `None`。
fn capture_panic(f: impl FnOnce()) -> Option<PanicRecord> {
    install_hook();
    RECORDED.with(|slot| *slot.borrow_mut() = Some(None));
    let _ = panic::catch_unwind(AssertUnwindSafe(f));
    RECORDED
        .with(|slot| slot.borrow_mut().take())
        .and_then(|record| record)
}

#[test]
fn t1_assert_close_reports_the_caller_line_just_above_epsilon() {
    let expected_line = line!() + 1;
    let caught = capture_panic(|| assert_close(1.0011, 1.0, "差が許容誤差を超える"));
    let (file, line, message) = caught.expect("差が 1.1e-3 ならパニックする");
    assert!(
        file.ends_with("calibrate.rs"),
        "位置は呼び出し元のファイル: {file}"
    );
    assert_eq!(line, expected_line);
    assert_eq!(message, "差が許容誤差を超える: 1.0011 は 1 のはず");
}

#[test]
fn t1_assert_close_does_not_panic_just_below_epsilon() {
    assert_eq!(
        capture_panic(|| assert_close(1.0009, 1.0, "差が許容誤差の手前")),
        None
    );
}

#[test]
fn t2_message_lists_every_value_with_a_target_width() {
    let report = CalibrationReport {
        target_width: Some(1000.0),
        target_height: 400.0,
        size_before: egui::vec2(1400.0, 800.0),
        size_after: egui::vec2(1386.0, 812.0),
        measured_before: (1014.0, 388.0),
        measured_after: (1000.5, 400.0),
    };
    assert_eq!(
        calibration_message("表示幅", &report),
        "calibrate の表示幅 [目標: 表示幅=1000.000 表示の高さ=400.000 / ウィンドウ: 前=(1400.000, 800.000) 後=(1386.000, 812.000) / 1 回目の測定: 表示幅=1014.000 表示の高さ=388.000 / 調整後の測定: 表示幅=1000.500 表示の高さ=400.000]"
    );
}

#[test]
fn t2_message_says_the_width_was_not_specified() {
    let report = CalibrationReport {
        target_width: None,
        target_height: 400.0,
        size_before: egui::vec2(1400.0, 800.0),
        size_after: egui::vec2(1400.0, 812.0),
        measured_before: (1014.0, 388.0),
        measured_after: (1014.0, 399.0),
    };
    assert_eq!(
        calibration_message("表示の高さ", &report),
        "calibrate の表示の高さ [目標: 表示幅=指定なし 表示の高さ=400.000 / ウィンドウ: 前=(1400.000, 800.000) 後=(1400.000, 812.000) / 1 回目の測定: 表示幅=1014.000 表示の高さ=388.000 / 調整後の測定: 表示幅=1014.000 表示の高さ=399.000]"
    );
}

#[test]
fn t2_calibrate_fails_on_the_width_check_with_every_value() {
    let mut fixture = Fixture::new("t2w");
    let expected_line = line!() + 1;
    let caught = capture_panic(|| fixture.calibrate(Some(-100000.0), 400.0));
    let (file, line, message) = caught.expect("届かない表示幅ではパニックする");
    assert!(
        file.ends_with("calibrate.rs"),
        "位置は呼び出し元のファイル: {file}"
    );
    assert_eq!(line, expected_line);
    assert!(
        message.starts_with(
            "calibrate の表示幅 [目標: 表示幅=-100000.000 表示の高さ=400.000 / ウィンドウ: 前=("
        ),
        "{message}"
    );
    for part in ["後=(", "1 回目の測定: 表示幅=", "調整後の測定: 表示幅="] {
        assert!(message.contains(part), "{part} がない: {message}");
    }
    // 目標・1 回目・調整後で 3 回ずつ出る
    assert_eq!(message.matches("表示の高さ=").count(), 3, "{message}");
    assert_eq!(message.matches("表示幅=").count(), 3, "{message}");
    // Fixture::new の後の幅は INITIAL_SIZE のまま
    assert!(message.contains("前=(1400.000, "), "{message}");
}

#[test]
fn t2_calibrate_fails_on_the_height_check_without_a_width() {
    let mut fixture = Fixture::new("t2h");
    let expected_line = line!() + 1;
    let caught = capture_panic(|| fixture.calibrate(None, -100000.0));
    let (file, line, message) = caught.expect("届かない表示の高さではパニックする");
    assert!(
        file.ends_with("calibrate.rs"),
        "位置は呼び出し元のファイル: {file}"
    );
    assert_eq!(line, expected_line);
    assert!(
        message.starts_with(
            "calibrate の表示の高さ [目標: 表示幅=指定なし 表示の高さ=-100000.000 / ウィンドウ: 前=("
        ),
        "{message}"
    );
    for part in ["後=(", "1 回目の測定: 表示幅=", "調整後の測定: 表示幅="] {
        assert!(message.contains(part), "{part} がない: {message}");
    }
    // 目標・1 回目・調整後で 3 回ずつ出る
    assert_eq!(message.matches("表示の高さ=").count(), 3, "{message}");
    assert_eq!(message.matches("表示幅=").count(), 3, "{message}");
    // Fixture::new の後の幅は INITIAL_SIZE のまま
    assert!(message.contains("前=(1400.000, "), "{message}");
}

#[test]
fn t2_calibrate_default_reports_the_caller_line() {
    let mut fixture = Fixture::new("t2d");
    let expected_line = line!() + 1;
    let caught = capture_panic(|| fixture.calibrate_default(Some(-100000.0)));
    let (file, line, message) = caught.expect("届かない表示幅ではパニックする");
    assert!(
        file.ends_with("calibrate.rs"),
        "位置は呼び出し元のファイル: {file}"
    );
    assert_eq!(line, expected_line);
    assert!(
        message.starts_with(
            "calibrate の表示幅 [目標: 表示幅=-100000.000 表示の高さ=400.000 / ウィンドウ: 前=("
        ),
        "{message}"
    );
}

// ---- 読み込みの後の出力ストリームの開き直し (Issue #141) ----

#[test]
fn load_waits_for_the_stream_reopen_so_the_no_cover_vocal_notice_is_gone() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let mut fixture = Fixture::with_audio("reopen_wait", &fake, None);
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    // 開き直しを止め、別のスレッドが止まったのを見てから少し置いて放す。 放すまで `load` は戻れない
    fake.block_opens();
    let releaser = {
        let fake = fake.clone();
        std::thread::spawn(move || {
            fake.wait_until_open_blocked();
            std::thread::sleep(Duration::from_secs(1));
            fake.release_opens();
        })
    };
    fixture.load_wav("lane.wav", 44100, 44100);
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "読み込みから戻った時点で知らせが消えている"
    );
    // 知らせが消えたあとの配置が、戻った時点で落ち着いている (続けて描画しても動かない)
    let tabs_top = fixture.app().layout().lower_tabs.map(|rect| rect.top());
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.app().layout().lower_tabs.map(|rect| rect.top()),
        tabs_top,
        "読み込みから戻った時点で下段の位置が落ち着いている"
    );
    // 表示の高さが 400 であることは `calibrate_default` が確かめる
    fixture.calibrate_default(Some(1000.0));
    releaser.join().unwrap();
}

#[test]
fn load_of_a_44100_hz_track_leaves_no_no_cover_vocal_notice() {
    let mut fixture = Fixture::new("reopen_plain");
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    fixture.load_wav("lane.wav", 44100, 44100);
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "読み込みから戻った時点で知らせが消えている"
    );
    // 表示の高さが 400 であることは `calibrate_default` が確かめる
    fixture.calibrate_default(Some(1000.0));
}

// ---- Fixture::load を通らない経路の開き直しの待ち (Issue #144) ----

/// 開き直しを止め、別のスレッドが止まったのを見てから少し置いて放すスレッドを始める。
/// 放すまで、待ちの補助の関数は戻れない。
fn release_opens_after_a_second(fake: &FakeOutput) -> std::thread::JoinHandle<()> {
    fake.block_opens();
    let fake = fake.clone();
    std::thread::spawn(move || {
        fake.wait_until_open_blocked();
        std::thread::sleep(Duration::from_secs(1));
        fake.release_opens();
    })
}

/// 下段の位置が、続けて 3 回描画しても動かない (戻った時点で配置が落ち着いている)。
pub(super) fn assert_layout_settled(fixture: &mut Fixture, message: &str) {
    let tabs_top = fixture.app().layout().lower_tabs.map(|rect| rect.top());
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.app().layout().lower_tabs.map(|rect| rect.top()),
        tabs_top,
        "{message}"
    );
}

#[test]
fn wait_jobs_and_reopen_waits_for_the_stream_reopen_after_start_load() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let mut fixture = Fixture::with_audio("reopen_start_load", &fake, None);
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    let releaser = release_opens_after_a_second(&fake);
    let path = fixture
        .tmp
        .write("lane.wav", &wav_pcm16(1, 44100, &vec![1000i16; 44100]));
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "待ちから戻った時点で知らせが消えている"
    );
    assert_layout_settled(
        &mut fixture,
        "待ちから戻った時点で下段の位置が落ち着いている",
    );
    releaser.join().unwrap();
}

#[test]
fn open_dir_waits_for_the_stream_reopen() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let mut fixture = Fixture::with_audio("reopen_open_dir", &fake, None);
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    let path = fixture
        .tmp
        .write("lane.wav", &wav_pcm16(1, 44100, &vec![1000i16; 44100]));
    let dir = super::project::make_project(fixture.tmp.path(), "reopen_project", &[&path], &[]);
    let releaser = release_opens_after_a_second(&fake);
    fixture.open_dir(&dir);
    assert_eq!(fixture.track_count(), 1, "開けた");
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "開いて戻った時点で知らせが消えている"
    );
    assert_layout_settled(&mut fixture, "開いて戻った時点で下段の位置が落ち着いている");
    releaser.join().unwrap();
}

#[test]
fn new_project_wait_reopen_waits_for_the_stream_reopen() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let mut fixture = Fixture::with_audio("reopen_new_project", &fake, None);
    let path = fixture
        .tmp
        .write("lane.wav", &wav_pcm16(1, 44100, &vec![1000i16; 44100]));
    fixture.load(&path);
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "読み込んだ後は知らせが消えている"
    );
    // 変更のない状態にして、確認なしで「新規プロジェクト」になるようにする
    fixture.save_as("reopen_new");
    let releaser = release_opens_after_a_second(&fake);
    fixture.file_item("新規プロジェクト");
    assert!(
        !fixture.has_label(super::project::CONFIRM),
        "確認なしで新規プロジェクトになる"
    );
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規プロジェクトになった");
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "待ちから戻った時点で知らせが出ている"
    );
    assert_layout_settled(
        &mut fixture,
        "待ちから戻った時点で下段の位置が落ち着いている",
    );
    releaser.join().unwrap();
}

#[test]
fn wait_jobs_and_reopen_after_start_load_of_a_44100_hz_track_without_blocking() {
    let mut fixture = Fixture::new("reopen_start_load_plain");
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    let path = fixture
        .tmp
        .write("lane.wav", &wav_pcm16(1, 44100, &vec![1000i16; 44100]));
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "待ちから戻った時点で知らせが消えている"
    );
    assert_layout_settled(
        &mut fixture,
        "待ちから戻った時点で下段の位置が落ち着いている",
    );
}

#[test]
fn open_dir_of_a_project_with_a_44100_hz_cover_vocal_without_blocking() {
    let mut fixture = Fixture::new("reopen_open_dir_plain");
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "起動直後は知らせが出ている"
    );
    let path = fixture
        .tmp
        .write("lane.wav", &wav_pcm16(1, 44100, &vec![1000i16; 44100]));
    let dir = super::project::make_project(fixture.tmp.path(), "reopen_project", &[&path], &[]);
    fixture.open_dir(&dir);
    assert_eq!(fixture.track_count(), 1, "開けた");
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "開いて戻った時点で知らせが消えている"
    );
    assert_layout_settled(&mut fixture, "開いて戻った時点で下段の位置が落ち着いている");
}

#[test]
fn new_project_wait_reopen_after_a_44100_hz_track_without_blocking() {
    let mut fixture = Fixture::new("reopen_new_project_plain");
    let path = fixture
        .tmp
        .write("lane.wav", &wav_pcm16(1, 44100, &vec![1000i16; 44100]));
    fixture.load(&path);
    assert!(
        !fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "読み込んだ後は知らせが消えている"
    );
    // 変更のない状態にして、確認なしで「新規プロジェクト」になるようにする
    fixture.save_as("reopen_new_plain");
    fixture.file_item("新規プロジェクト");
    assert!(
        !fixture.has_label(super::project::CONFIRM),
        "確認なしで新規プロジェクトになる"
    );
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規プロジェクトになった");
    assert!(
        fixture.has_label(NO_COVER_VOCAL_NOTICE),
        "待ちから戻った時点で知らせが出ている"
    );
    assert_layout_settled(
        &mut fixture,
        "待ちから戻った時点で下段の位置が落ち着いている",
    );
}
