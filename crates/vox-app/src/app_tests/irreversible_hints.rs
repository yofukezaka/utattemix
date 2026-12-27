//! 元に戻せない操作の確認の画面と、起動の失敗のメッセージのテスト (feature doc
//! `2026-12-27-f200-irreversible-actions-and-startup-failure.md` の検証項目 R1・R3〜R9。 R2 は `rhea_widgets.rs`)。
//!
//! 期待値は feature doc の literal。 本物の OS のメッセージの画面は、`#[ignore]` の 1 件を除いて出さない。

use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;

use egui::accesskit::Role;
use egui::{Key, Shape};
use vox_core::SystemClock;
use vox_core::logging::{self, LogFs, Logging, RealLogFs};

use super::logging::{keep_interest_dispatch, lines_with, start_in};
use super::rhea_widgets::{assert_button_fill, scene};
use super::*;
use crate::confirm_dialog::{self, ManualOverwriteCounts, ManualOverwriteTarget, OverwriteChoice};
use crate::{recovery_dialog, startup};

const DISCARD_UNSAVED_HINT: &str = "保存していない変更は消えて、元に戻せません。";
const DISCARD_RECOVERY_HINT: &str = "自動保存した作業は消えて、元に戻せません。";
const OVERWRITE_PROJECT_HINT: &str = "前のプロジェクトは消えて、元に戻せません。";
const OVERWRITE_EXPORT_HINT: &str = "前のファイルは消えて、元に戻せません。";
/// 表のホバーの文のすべて。
const HINTS: [&str; 4] = [
    DISCARD_UNSAVED_HINT,
    DISCARD_RECOVERY_HINT,
    OVERWRITE_PROJECT_HINT,
    OVERWRITE_EXPORT_HINT,
];

/// 主なボタンでないボタンの、通常の背景 (橙 `#FF9F45` ではない)。
const PLAIN: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);

// ---- 確認の画面 ----

/// プロジェクトの保存先か、書き出し先の、上書きの確認。
#[derive(Debug, Clone, Copy)]
enum Overwritten {
    Project,
    Export,
}

/// 上書きの確認だけの画面と、そこで選ばれたもの。
fn overwrite_scene(kind: Overwritten) -> (Harness<'static, ()>, Rc<RefCell<Vec<OverwriteChoice>>>) {
    let chosen = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&chosen);
    let harness = scene(move |ui| {
        let choice = match kind {
            Overwritten::Project => confirm_dialog::overwrite(ui.ctx(), Path::new("song.voxproj")),
            Overwritten::Export => confirm_dialog::overwrite_export(ui.ctx(), Path::new("mix.wav")),
        };
        sink.borrow_mut().extend(choice);
    });
    (harness, chosen)
}

fn unsaved_scene() -> Harness<'static, ()> {
    scene(|ui| {
        confirm_dialog::unsaved_changes(ui.ctx());
    })
}

fn recovery_scene() -> Harness<'static, ()> {
    let leftover = vox_core::LeftoverSession {
        folder: PathBuf::new(),
        saved_at: 0,
        project_path: None,
    };
    scene(move |ui| {
        recovery_dialog::show(ui.ctx(), &leftover, 0);
    })
}

fn manual_scene() -> Harness<'static, ()> {
    let mut target = ManualOverwriteTarget::AllNotes;
    scene(move |ui| {
        let counts = ManualOverwriteCounts {
            all: 3,
            selected: 1,
        };
        confirm_dialog::manual_overwrite(ui.ctx(), &mut target, counts);
    })
}

/// 描いているすべての文。
fn texts(harness: &Harness<'_, ()>) -> Vec<String> {
    crate::test_shapes::painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// いま描いている 12 px の文 (吹き出しの文字の大きさ)。 確認の画面は、ほかに 12 px の文を持たない。
fn small_texts(harness: &Harness<'_, ()>) -> Vec<String> {
    crate::test_shapes::painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.job.sections[0].format.font_id.size == 12.0 => {
                Some(text.galley.text().to_string())
            }
            _ => None,
        })
        .collect()
}

#[track_caller]
fn button_rect(harness: &Harness<'_, ()>, label: &str) -> egui::Rect {
    harness.get_by_role_and_label(Role::Button, label).rect()
}

/// 名前が `label` のボタンにポインターを重ねて待つ。
#[track_caller]
fn hover_button(harness: &mut Harness<'_, ()>, label: &str) {
    let pos = button_rect(harness, label).center();
    harness.hover_at(pos);
    harness.run_steps(30);
}

/// 名前が `label` のボタンに重ねたときに出る吹き出しの文。 重ねる前に、吹き出しがないことを確かめる。
#[track_caller]
fn tooltip_of(mut harness: Harness<'static, ()>, label: &str) -> Vec<String> {
    harness.run_steps(30);
    assert!(small_texts(&harness).is_empty(), "重ねる前の「{label}」");
    hover_button(&mut harness, label);
    small_texts(&harness)
}

// ---- R1: 上書きする の見た目 ----

#[test]
fn r1_neither_button_of_the_overwrite_dialogs_is_orange() {
    for kind in [Overwritten::Project, Overwritten::Export] {
        let (harness, _) = overwrite_scene(kind);
        assert_button_fill(&harness, "上書きする", PLAIN);
        assert_button_fill(&harness, "キャンセル", PLAIN);
    }
}

#[test]
fn r1_the_overwrite_dialogs_keep_the_order_and_escape_cancels() {
    for kind in [Overwritten::Project, Overwritten::Export] {
        let (mut harness, chosen) = overwrite_scene(kind);
        assert!(
            button_rect(&harness, "上書きする").right()
                < button_rect(&harness, "キャンセル").left(),
            "{kind:?}: 左から 上書きする、キャンセル"
        );

        harness
            .get_by_role_and_label(Role::Button, "キャンセル")
            .click();
        harness.run();
        assert_eq!(*chosen.borrow(), [OverwriteChoice::Cancel], "{kind:?}");

        chosen.borrow_mut().clear();
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(*chosen.borrow(), [OverwriteChoice::Cancel], "{kind:?}");

        // `上書きする` に重ねて吹き出しが出ていても、Esc は取りやめになる
        chosen.borrow_mut().clear();
        hover_button(&mut harness, "上書きする");
        harness.key_press(Key::Escape);
        harness.run_steps(3);
        assert_eq!(*chosen.borrow(), [OverwriteChoice::Cancel], "{kind:?}");
    }
}

// ---- R3: 確認の画面のホバー ----

#[test]
fn r3_the_four_buttons_that_cannot_be_undone_show_their_hint() {
    assert_eq!(
        tooltip_of(unsaved_scene(), "保存しない"),
        [DISCARD_UNSAVED_HINT]
    );
    assert_eq!(
        tooltip_of(recovery_scene(), "破棄する"),
        [DISCARD_RECOVERY_HINT]
    );
    assert_eq!(
        tooltip_of(overwrite_scene(Overwritten::Project).0, "上書きする"),
        [OVERWRITE_PROJECT_HINT]
    );
    assert_eq!(
        tooltip_of(overwrite_scene(Overwritten::Export).0, "上書きする"),
        [OVERWRITE_EXPORT_HINT]
    );
}

#[test]
fn r3_cancel_and_the_manual_overwrite_button_show_no_hint() {
    let none: Vec<String> = Vec::new();
    assert_eq!(tooltip_of(unsaved_scene(), "キャンセル"), none);
    assert_eq!(
        tooltip_of(overwrite_scene(Overwritten::Project).0, "キャンセル"),
        none
    );
    assert_eq!(
        tooltip_of(overwrite_scene(Overwritten::Export).0, "キャンセル"),
        none
    );
    assert_eq!(tooltip_of(manual_scene(), "キャンセル"), none);
    assert_eq!(tooltip_of(manual_scene(), "消して補正する"), none);
}

// ---- R4: ポインターを重ねていないとき ----

#[test]
fn r4_the_dialogs_show_only_their_own_texts_without_the_pointer() {
    let cases: [(&str, Harness<'static, ()>, &[&str]); 4] = [
        (
            "変更の保存",
            unsaved_scene(),
            &[
                "変更を保存しますか?",
                "保存する",
                "保存しない",
                "キャンセル",
            ],
        ),
        (
            "復旧の提案",
            recovery_scene(),
            &[
                "前回、Utattemix が正常に終了しなかったため、自動保存した作業が残っています。復旧しますか?",
                "自動保存した日時: 1970-01-01 00:00:00",
                "元のプロジェクト: 無題",
                "復旧する",
                "破棄する",
            ],
        ),
        (
            "プロジェクトの上書き",
            overwrite_scene(Overwritten::Project).0,
            &[
                "「song.voxproj」には別のプロジェクトがあります。上書きしますか?",
                "上書きする",
                "キャンセル",
            ],
        ),
        (
            "書き出し先の上書き",
            overwrite_scene(Overwritten::Export).0,
            &[
                "「mix.wav」はすでにあります。 上書きしますか？",
                "上書きする",
                "キャンセル",
            ],
        ),
    ];
    for (what, mut harness, expected) in cases {
        harness.run_steps(30);
        let painted = texts(&harness);
        for hint in HINTS {
            assert!(
                !painted.iter().any(|text| text.contains(hint)),
                "{what}: {hint}"
            );
        }
        assert_eq!(painted, expected, "{what}");
    }
}

// ---- 起動の失敗のメッセージ ----

/// 文の、ログのファイルがあってもなくても出る部分。
const STARTUP_MESSAGE: &str = "Utattemix を起動できませんでした。\n\nパソコンを再起動して、もう一度開いてください。 直らないときは、Windows Update で Windows を新しくしてください。";

/// メッセージを出す口に渡されたものと、渡された時点のログのファイルの中身。
#[derive(Debug)]
struct Shown {
    title: String,
    text: String,
    log: String,
}

/// 作れなかった画面の失敗。
fn failure() -> eframe::Result {
    Err(eframe::Error::AppCreation("no window could be made".into()))
}

/// `logging` を購読者にして `finish` を呼び、口に渡されたものと戻り値を返す。
fn finish_recording(
    logging: Logging,
    log_file: &Path,
    result: eframe::Result,
    app_created: bool,
) -> (Vec<Shown>, eframe::Result) {
    keep_interest_dispatch();
    let _subscriber = tracing::dispatcher::set_default(&logging.dispatch());
    let mut shown = Vec::new();
    let returned = startup::finish(
        startup::FinishedRun {
            result,
            app_created,
        },
        4242,
        logging.into_guard(),
        log_file,
        |title, text| {
            shown.push(Shown {
                title: title.to_string(),
                text: text.to_string(),
                log: std::fs::read_to_string(log_file).unwrap_or_default(),
            });
        },
    );
    (shown, returned)
}

#[test]
fn r5_a_failure_before_the_screen_shows_the_message_once_with_the_log_file() {
    let dir = TempDir::new("ih-r5");
    // 空白と日本語のあるパスも、そのまま文に入る
    let log_dir = dir.path().join("ログ の フォルダ");
    let logging = start_in(&log_dir, 4242);
    let log_file = log_dir.join(logging.file_name());

    let (shown, _) = finish_recording(logging, &log_file, failure(), false);

    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].title, "Utattemix");
    assert_eq!(
        shown[0].text,
        format!(
            "{STARTUP_MESSAGE}\n\nくわしい人に見てもらうときは、次の動作の記録 (ログ) が手がかりになります。\n{}",
            log_file.display()
        )
    );
}

#[test]
fn r6_a_normal_exit_and_a_failure_after_the_screen_show_no_message() {
    for (what, result, app_created) in [
        ("作り終えた後のふつうの終了", Ok(()), true),
        ("作り終える前のふつうの終了", Ok(()), false),
        ("作り終えた後の失敗", failure(), true),
    ] {
        let dir = TempDir::new("ih-r6");
        let logging = start_in(dir.path(), 4242);
        let log_file = dir.path().join(logging.file_name());

        let (shown, _) = finish_recording(logging, &log_file, result, app_created);

        assert!(shown.is_empty(), "{what}: {shown:?}");
    }
}

#[test]
fn r7_the_message_has_no_log_paragraph_when_there_is_no_log_file() {
    // ログのフォルダと同じ名前のファイルがあり、フォルダを作れない
    let parent = TempDir::new("ih-r7");
    let blocked = parent.write("blocked", b"not a folder");
    let logging = start_in(&blocked, 4242);
    let log_file = blocked.join(logging.file_name());

    let (shown, _) = finish_recording(logging, &log_file, failure(), false);

    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].text, STARTUP_MESSAGE);

    // ログのファイルの場所にフォルダがあるときも、ファイルはない
    let dir = TempDir::new("ih-r7-folder");
    let logging = start_in(dir.path(), 4242);

    let (shown, _) = finish_recording(logging, dir.path(), failure(), false);

    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].text, STARTUP_MESSAGE);
}

/// 書き込みの前に待つ `LogFs`。 書き終えるのを待たずに次へ進むと、ファイルに行がない。
struct SlowLogFs;

struct SlowFile(Box<dyn Write + Send>);

impl Write for SlowFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        std::thread::sleep(Duration::from_millis(100));
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl LogFs for SlowLogFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        RealLogFs.create_dir_all(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<(String, bool)>> {
        RealLogFs.list(dir)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealLogFs.remove_file(path)
    }

    fn file_len(&self, path: &Path) -> io::Result<u64> {
        RealLogFs.file_len(path)
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        Ok(Box::new(SlowFile(RealLogFs.open_append(path)?)))
    }
}

#[test]
fn r8_the_failure_is_already_written_to_the_log_when_the_message_is_shown() {
    let dir = TempDir::new("ih-r8");
    let logging = logging::start(
        dir.path().to_path_buf(),
        &SystemClock::new(),
        4242,
        Arc::new(SlowLogFs),
    );
    let log_file = dir.path().join(logging.file_name());

    let (shown, _) = finish_recording(logging, &log_file, failure(), false);

    assert_eq!(shown.len(), 1, "{shown:?}");
    let log = &shown[0].log;
    assert_eq!(lines_with(log, "app failed to start").len(), 1, "{log}");
    assert_eq!(lines_with(log, "app exited").len(), 1, "{log}");
}

#[test]
fn r9_the_result_is_still_the_same_failure_after_the_message() {
    let dir = TempDir::new("ih-r9");
    let logging = start_in(dir.path(), 4242);
    let log_file = dir.path().join(logging.file_name());

    let (_, returned) = finish_recording(logging, &log_file, failure(), false);

    assert!(
        matches!(&returned, Err(eframe::Error::AppCreation(error)) if error.to_string() == "no window could be made"),
        "{returned:?}"
    );
}

/// 本物のメッセージの見た目を手で確かめる (画面を閉じるまで止まる)。
/// `cargo test -p vox-app shows_the_real_startup_message -- --ignored`
#[cfg(debug_assertions)]
#[test]
#[ignore = "本物の OS のメッセージの画面を出す。 手で `-- --ignored` を付けて実行する"]
fn shows_the_real_startup_message() {
    let log_file = vox_core::logging::default_log_dir().join("0-0.log");
    startup::show_startup_message(
        "Utattemix",
        &crate::messages::startup_failure_message(Some(&log_file)),
    );
}
