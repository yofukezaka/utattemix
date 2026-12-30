//! 「最近使ったプロジェクト」の画面のテスト (feature doc f150 の `## テスト` の P4〜P7 と、実装計画の Review Focus 2・4)。
//!
//! 期待値は feature doc と design doc の `### 文言` の literal。 一覧は、起動の前に設定フォルダへ書いて用意する。
//! 開くジョブや保存を止める偽の処理は、画面を捨てるときに再開する (`Fixture::guard`)。

use eframe::egui::Key;
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::{RECENT_PROJECTS_FILE, RecentProjects, encode_recent_projects};

use super::menu::PopupItem;
use super::panes::set_switch_view;
use super::project::{CONFIRM, cannot_open_message, make_project};
use super::*;
use crate::recent_menu::{elide_location, recent_labels};

const SUBMENU: &str = "最近使ったプロジェクト";
const EMPTY_ITEM: &str = "最近使ったプロジェクトはありません";
const CLEAR_ITEM: &str = "一覧をすべて消す";

fn paths(texts: &[&str]) -> Vec<PathBuf> {
    texts.iter().map(PathBuf::from).collect()
}

fn strings(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| text.to_string()).collect()
}

/// design doc `### 文言` の、一覧から開いたフォルダが見つからないときの確認の文。
fn missing_question(path: &Path) -> String {
    format!(
        "「{}」が見つかりません。 移動したか、外付けのドライブを外していないか確かめてください。 一覧から消しますか？",
        path.display()
    )
}

// ---- 項目の名前 (P4) と場所の省き方 ----

#[test]
fn p4_a_label_is_the_folder_name_when_the_names_differ() {
    assert_eq!(
        recent_labels(&paths(&[r"C:\a\Song.voxproj"])),
        strings(&["Song.voxproj"])
    );
}

#[test]
fn p4_a_name_shared_by_two_or_more_gets_its_place_for_all_of_them_ignoring_case() {
    assert_eq!(
        recent_labels(&paths(&[
            r"C:\a\Song.voxproj",
            r"D:\b\song.voxproj",
            r"C:\c\other.voxproj",
        ])),
        strings(&[
            "Song.voxproj（C:\\a）",
            "song.voxproj（D:\\b）",
            "other.voxproj"
        ])
    );
}

#[test]
fn p4_a_long_place_in_a_label_is_elided_to_sixty_characters() {
    let place = format!(r"C:\{}\{}", "x".repeat(50), "y".repeat(30));
    let labels = recent_labels(&[
        PathBuf::from(format!(r"{place}\Song.voxproj")),
        PathBuf::from(r"D:\b\Song.voxproj"),
    ]);
    assert_eq!(
        labels[0],
        format!("Song.voxproj（{}）", elide_location(Path::new(&place), 60))
    );
    assert!(labels[0].contains('…'), "{}", labels[0]);
}

#[test]
fn elide_location_keeps_a_place_of_sixty_characters_or_fewer() {
    assert_eq!(elide_location(Path::new(r"C:\a\b"), 60), r"C:\a\b");
    let exact = format!(r"C:\{}", "z".repeat(57));
    assert_eq!(exact.chars().count(), 60);
    assert_eq!(elide_location(Path::new(&exact), 60), exact);
}

#[test]
fn elide_location_keeps_the_drive_and_as_many_trailing_elements_as_fit() {
    let elements: Vec<String> = (1..=10).map(|n| format!("folder_{n:02}")).collect();
    let long = format!(r"C:\{}", elements.join(r"\"));
    assert_eq!(long.chars().count(), 102);
    assert_eq!(
        elide_location(Path::new(&long), 60),
        r"C:\…\folder_06\folder_07\folder_08\folder_09\folder_10"
    );
}

#[test]
fn elide_location_cuts_a_single_trailing_element_longer_than_the_limit() {
    let name = "0123456789".repeat(7);
    let path = format!(r"C:\{name}");
    assert_eq!(
        elide_location(Path::new(&path), 60),
        format!("…{}", &name[11..])
    );
}

#[test]
fn elide_location_drops_the_drive_but_keeps_the_mark_when_it_does_not_fit_with_the_last_element() {
    // 末尾の要素だけなら収まるが、`C:\…\` を付けると超える。 省いた印 `…\` は残す
    let name = "a".repeat(58);
    let path = format!(r"C:\x\{name}");
    let elided = elide_location(Path::new(&path), 60);
    assert_eq!(elided, format!(r"…\{name}"));
    assert_eq!(elided.chars().count(), 60);
}

#[test]
fn elide_location_cuts_a_last_element_of_fifty_nine_characters_after_the_mark() {
    // 末尾の要素が 59 文字だと `…\` を付けると 61 文字になるので、`…` + 末尾 59 文字にする
    let name = "b".repeat(59);
    let path = format!(r"C:\x\{name}");
    let elided = elide_location(Path::new(&path), 60);
    assert_eq!(elided, format!("…{name}"));
    assert_eq!(elided.chars().count(), 60);
}

// ---- 画面の準備 ----

/// 設定フォルダに、`projects` を新しい順の一覧として書く。
fn seed_recent(settings_dir: &Path, projects: &[PathBuf]) {
    let mut list = RecentProjects::default();
    for path in projects.iter().rev() {
        list.add(path);
    }
    std::fs::create_dir_all(settings_dir).unwrap();
    std::fs::write(
        settings_dir.join(RECENT_PROJECTS_FILE),
        encode_recent_projects(&list),
    )
    .unwrap();
}

/// `make` が作ったフォルダ (新しい順) を一覧に書いてから起動する。 `make` には一時フォルダと `a.wav` を渡す。
/// ファイル操作は、規則のない `ScriptFs` を通す (止める規則はテストが後から足す)。
fn fixture_seeded_by(
    label: &str,
    make: impl FnOnce(&TempDir, &Path) -> Vec<PathBuf>,
) -> (Fixture, Vec<PathBuf>, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut projects = Vec::new();
    let fixture = Fixture::with_config(label, |config, tmp| {
        config.fs = fs.clone();
        let a = tmp.write("a.wav", &l1_wav());
        projects = make(tmp, &a);
        seed_recent(&config.settings_dir, &projects);
    });
    (fixture, projects, fs)
}

/// `specs` (名前, 音量) の順 (新しい順) のプロジェクトを持つ一覧で起動する。 プロジェクトの音量で、どれを開いたかが分かる。
fn fixture_with_recent(
    label: &str,
    specs: &[(&str, f64)],
) -> (Fixture, Vec<PathBuf>, Arc<ScriptFs>) {
    fixture_seeded_by(label, |tmp, a| {
        specs
            .iter()
            .map(|(name, db)| make_project(tmp.path(), name, &[a], &[*db]))
            .collect()
    })
}

impl Fixture {
    /// 「ファイル」>「最近使ったプロジェクト」を開く。
    #[track_caller]
    pub(super) fn open_recent_menu(&mut self) {
        self.open_menu(&["ファイル", SUBMENU]);
    }

    /// 開いているサブメニューの項目 (上から)。 親のメニューの項目は含めない。
    fn submenu_items(&self) -> Vec<PopupItem> {
        let items = self.popup_items();
        let parent = items.iter().find(|item| item.label == SUBMENU);
        let Some(parent) = parent else {
            return Vec::new();
        };
        let boundary = parent.rect.center().x;
        items
            .into_iter()
            .filter(|item| item.rect.left() >= boundary)
            .collect()
    }

    fn submenu_labels(&self) -> Vec<String> {
        self.submenu_items()
            .into_iter()
            .map(|item| item.label)
            .collect()
    }

    pub(super) fn submenu_disabled(&self) -> Vec<String> {
        self.submenu_items()
            .into_iter()
            .filter(|item| item.disabled)
            .map(|item| item.label)
            .collect()
    }

    /// サブメニューの区切り線を、(線の上の項目, 線の下の項目) の名前で返す (上から)。
    fn submenu_separators(&self) -> Vec<(String, String)> {
        let items = self.submenu_items();
        assert!(!items.is_empty(), "サブメニューが開いている");
        let (left, right) = (items[0].rect.left(), items[0].rect.right());
        let mut lines: Vec<f32> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, .. }
                    if points[0].y == points[1].y
                        && (points[0].x - (left - 4.0)).abs() < 0.5
                        && (points[1].x - (right + 4.0)).abs() < 0.5 =>
                {
                    Some(points[0].y)
                }
                _ => None,
            })
            .collect();
        lines.sort_by(f32::total_cmp);
        lines
            .into_iter()
            .filter_map(|y| {
                items
                    .windows(2)
                    .find(|pair| pair[0].rect.bottom() <= y && y <= pair[1].rect.top())
                    .map(|pair| (pair[0].label.clone(), pair[1].label.clone()))
            })
            .collect()
    }

    /// サブメニューの項目 `label` を選ぶ。
    #[track_caller]
    pub(super) fn choose_recent(&mut self, label: &str) {
        self.open_recent_menu();
        self.press_open_menu_item(label);
    }

    /// 見つからないときの確認の文が出るまで描画する。
    fn wait_missing_question(&mut self, path: &Path) {
        let question = missing_question(path);
        self.step_until("見つからないときの確認が出ない", |fixture| {
            fixture.has_label(&question)
        });
    }

    fn recent_list(&self) -> Vec<PathBuf> {
        self.session().recent_projects().to_vec()
    }
}

// ---- P7: サブメニューの中身 ----

#[test]
fn p7_an_empty_list_shows_the_disabled_placeholder_a_separator_and_a_disabled_clear() {
    let mut fixture = Fixture::new("rc-empty");
    fixture.open_recent_menu();
    assert_eq!(fixture.submenu_labels(), strings(&[EMPTY_ITEM, CLEAR_ITEM]));
    assert_eq!(
        fixture.submenu_disabled(),
        strings(&[EMPTY_ITEM, CLEAR_ITEM])
    );
    assert_eq!(
        fixture.submenu_separators(),
        vec![(EMPTY_ITEM.to_string(), CLEAR_ITEM.to_string())]
    );
}

#[test]
fn p7_an_item_is_enabled_and_the_clear_item_follows_a_separator() {
    let (mut fixture, _projects, _fs) = fixture_with_recent("rc-one", &[("song", 0.0)]);
    fixture.open_recent_menu();
    assert_eq!(
        fixture.submenu_labels(),
        strings(&["song.voxproj", CLEAR_ITEM])
    );
    assert_eq!(fixture.submenu_disabled(), Vec::<String>::new());
    assert_eq!(
        fixture.submenu_separators(),
        vec![("song.voxproj".to_string(), CLEAR_ITEM.to_string())]
    );
}

#[test]
fn p7_the_items_follow_the_list_order_and_add_places_to_the_same_names() {
    let (mut fixture, projects, _fs) = fixture_seeded_by("rc-names", |tmp, a| {
        let first = tmp.path().join("one");
        let second = tmp.path().join("two");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        vec![
            make_project(&first, "Song", &[a], &[]),
            make_project(&second, "song", &[a], &[]),
            make_project(tmp.path(), "other", &[a], &[]),
        ]
    });
    fixture.open_recent_menu();
    // 一時フォルダの場所は長いことがあるため、省き方 (別のテストで確かめる) を通した場所を期待する
    let place = |index: usize| elide_location(projects[index].parent().unwrap(), 60);
    assert_eq!(
        fixture.submenu_labels(),
        vec![
            format!("Song.voxproj（{}）", place(0)),
            format!("song.voxproj（{}）", place(1)),
            "other.voxproj".to_string(),
            CLEAR_ITEM.to_string(),
        ]
    );
}

#[test]
fn p7_clear_empties_the_list_and_the_file_and_keeps_the_project_folders() {
    let (mut fixture, projects, _fs) = fixture_with_recent("rc-clear", &[("p1", 0.0), ("p2", 0.0)]);
    fixture.choose_recent(CLEAR_ITEM);
    assert_eq!(fixture.recent_list(), Vec::<PathBuf>::new());
    for project in &projects {
        assert!(project.join("project.json").is_file(), "{project:?}");
    }
    fixture.open_recent_menu();
    assert_eq!(fixture.submenu_labels(), strings(&[EMPTY_ITEM, CLEAR_ITEM]));

    // 書き込みの終わりを待ち、同じ設定フォルダで作り直したセッションでも空であることを確かめる
    let settings_dir = fixture.tmp.path().join("settings");
    let stored = settings_dir.join(RECENT_PROJECTS_FILE);
    fixture.step_until("一覧のファイルが空にならない", |_| {
        std::fs::read_to_string(&stored).is_ok_and(|text| !text.contains("path"))
    });
    let again = Session::new(SessionConfig {
        cache_dir: fixture.tmp.path().join("again-cache"),
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir,
        models_dir: fixture.tmp.path().join("again-models"),
        model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
        auto_analyze: false,
        ..SessionConfig::default()
    });
    assert_eq!(again.recent_projects().to_vec(), Vec::<PathBuf>::new());
}

// ---- f174 の P1: 一覧から開いても配置を変えない ----

#[test]
fn p1_opening_from_the_recent_list_keeps_the_pane_widths_and_the_upper_height() {
    let (mut fixture, _projects, _fs) = fixture_seeded_by("rc-f174-p1", |tmp, a| {
        let dir = make_project(tmp.path(), "p1", &[a], &[1.0]);
        set_switch_view(&dir);
        vec![dir]
    });
    fixture.resize_panes();
    fixture.choose_recent("p1.voxproj");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(
        fixture.app().viewport().pixels_per_second,
        200.0,
        "表示設定は反映する"
    );
    fixture.assert_resized_panes("一覧から開く");
}

// ---- P5: 一覧から開く ----

#[test]
fn p5_choosing_an_item_opens_that_project_without_the_folder_dialog() {
    let (mut fixture, projects, _fs) = fixture_with_recent("rc-open", &[("p1", 1.0), ("p2", 2.0)]);
    fixture.choose_recent("p2.voxproj");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.dialog.folder_calls(), 0);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 2.0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: p2.voxproj")
    );
    assert_eq!(fixture.recent_list()[0], projects[1]);
}

#[test]
fn p5_choosing_the_open_project_opens_it_again() {
    let (mut fixture, _projects, fs) = fixture_with_recent("rc-again", &[("p1", 1.0)]);
    fixture.choose_recent("p1.voxproj");
    fixture.wait_jobs_and_reopen();
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.choose_recent("p1.voxproj");
    stop.wait_arrived();
    assert!(fixture.session().is_opening());
    stop.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.volume(), 1.0);
}

#[test]
fn p5_unsaved_changes_ask_first_and_cancel_does_nothing() {
    let (mut fixture, _projects, _fs) = fixture_with_recent("rc-cancel", &[("p1", 1.0)]);
    fixture.load_a();
    fixture.choose_recent("p1.voxproj");
    assert!(fixture.has_label(CONFIRM));
    assert_eq!(fixture.dialog.folder_calls(), 0);
    fixture.click_button("キャンセル");
    assert!(!fixture.session().is_opening());
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: 無題 (未保存の変更あり)")
    );
}

#[test]
fn p5_discarding_the_changes_opens_the_chosen_project() {
    let (mut fixture, _projects, _fs) = fixture_with_recent("rc-discard", &[("p1", 1.0)]);
    fixture.load_a();
    fixture.choose_recent("p1.voxproj");
    fixture.click_button("保存しない");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.dialog.folder_calls(), 0);
    assert_eq!(fixture.volume(), 1.0);
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: p1.voxproj")
    );
}

#[test]
fn p5_saving_then_opening_puts_the_opened_project_first_and_the_saved_one_second() {
    let (mut fixture, projects, _fs) = fixture_with_recent("rc-save-open", &[("p1", 1.0)]);
    fixture.load_a();
    fixture.choose_recent("p1.voxproj");
    assert!(fixture.has_label(CONFIRM));
    // 保存先がないときは、「開く…」と同じく保存先を選ぶ
    let saved_dir = fixture.tmp.path().join("saved");
    fixture.dialog.push_save(Some(saved_dir));
    fixture.click_button("保存する");
    assert_eq!(fixture.dialog.save_calls(), 1);
    assert_eq!(fixture.dialog.folder_calls(), 0);
    let saved = fixture.tmp.path().join("saved.voxproj");
    let expected = [projects[0].clone(), saved];
    fixture.step_until("保存の後に開かれない", |fixture| {
        fixture.recent_list().first() == Some(&expected[0]) && fixture.recent_list().len() == 2
    });
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.recent_list(), expected);
    assert_eq!(fixture.volume(), 1.0);
}

#[test]
fn p5_the_items_are_disabled_while_saving_but_clear_is_not() {
    let (mut fixture, _projects, fs) =
        fixture_with_recent("rc-saving", &[("p1", 1.0), ("p2", 2.0)]);
    fixture.load_a();
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    let saved_dir = fixture.tmp.path().join("saving");
    fixture.dialog.push_save(Some(saved_dir));
    fixture.file_item("名前を付けて保存…");
    stop.wait_arrived();
    fixture.harness.run();
    assert!(fixture.session().is_saving());

    fixture.open_recent_menu();
    assert_eq!(
        fixture.submenu_labels(),
        strings(&["p1.voxproj", "p2.voxproj", CLEAR_ITEM])
    );
    assert_eq!(
        fixture.submenu_disabled(),
        strings(&["p1.voxproj", "p2.voxproj"])
    );
    // 無効の項目を押しても何も起きない
    fixture.menu_item("p1.voxproj").expect("項目がある").click();
    fixture.harness.run();
    assert!(!fixture.session().is_opening());
    assert_eq!(fixture.dialog.folder_calls(), 0);

    // 「一覧をすべて消す」は保存の途中でも使える。 保存が終わったあとは、保存したプロジェクトの 1 件だけが残る
    fixture.choose_recent(CLEAR_ITEM);
    assert_eq!(fixture.recent_list(), Vec::<PathBuf>::new());
    stop.release();
    fixture.wait_saved();
    assert_eq!(
        fixture.recent_list(),
        vec![fixture.tmp.path().join("saving.voxproj")]
    );
}

#[test]
fn p5_the_items_are_disabled_while_opening() {
    let (mut fixture, _projects, fs) =
        fixture_with_recent("rc-opening", &[("p1", 1.0), ("p2", 2.0)]);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.choose_recent("p1.voxproj");
    stop.wait_arrived();
    fixture.harness.run();
    assert!(fixture.session().is_opening());

    fixture.open_recent_menu();
    assert_eq!(
        fixture.submenu_disabled(),
        strings(&["p1.voxproj", "p2.voxproj"])
    );
    stop.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.volume(), 1.0);
}

// ---- P6: 見つからないとき ----

/// 一覧の 2 件目 (`p2`) のフォルダを消してから、それを一覧から選ぶ。 見つからないときの確認が出るまで進める。
fn missing_confirmation(label: &str) -> (Fixture, Vec<PathBuf>) {
    let (mut fixture, projects, _fs) = fixture_with_recent(label, &[("p1", 1.0), ("p2", 2.0)]);
    std::fs::remove_dir_all(&projects[1]).unwrap();
    fixture.choose_recent("p2.voxproj");
    fixture.wait_missing_question(&projects[1]);
    (fixture, projects)
}

#[test]
fn p6_a_missing_folder_asks_whether_to_remove_it_with_two_buttons_and_no_error_window() {
    let (fixture, _projects) = missing_confirmation("rc-missing");
    assert!(fixture.has_button("一覧から消す"));
    assert!(fixture.has_button("残す"));
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    assert_eq!(fixture.dialog.folder_calls(), 0);
}

#[test]
fn p6_remove_takes_only_that_item_off_the_list() {
    let (mut fixture, projects) = missing_confirmation("rc-missing-remove");
    fixture.click_button("一覧から消す");
    assert!(!fixture.has_button("残す"));
    assert_eq!(fixture.recent_list(), vec![projects[0].clone()]);
}

#[test]
fn p6_keep_leaves_the_list_as_it_is() {
    let (mut fixture, projects) = missing_confirmation("rc-missing-keep");
    fixture.click_button("残す");
    assert!(!fixture.has_button("一覧から消す"));
    assert_eq!(fixture.recent_list(), projects);
}

#[test]
fn p6_escape_is_the_same_as_keep() {
    let (mut fixture, projects) = missing_confirmation("rc-missing-esc");
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    assert!(!fixture.has_button("一覧から消す"));
    assert_eq!(fixture.recent_list(), projects);
}

#[test]
fn p6_either_choice_leaves_the_project_the_changes_and_the_history_alone() {
    for choice in ["一覧から消す", "残す"] {
        let (mut fixture, projects, _fs) =
            fixture_with_recent("rc-missing-state", &[("p1", 1.0), ("p2", 2.0)]);
        std::fs::remove_dir_all(&projects[1]).unwrap();
        fixture.load_a();
        let history = fixture.session().history_len();
        fixture.choose_recent("p2.voxproj");
        assert!(fixture.has_label(CONFIRM));
        fixture.click_button("保存しない");
        fixture.wait_missing_question(&projects[1]);
        fixture.click_button(choice);
        assert!(fixture.session().is_dirty(), "{choice}");
        assert_eq!(fixture.track_count(), 1, "{choice}");
        assert_eq!(fixture.session().history_len(), history, "{choice}");
        assert_eq!(
            fixture.project_line().as_deref(),
            Some("プロジェクト: 無題 (未保存の変更あり)"),
            "{choice}"
        );
    }
}

#[test]
fn p6_the_open_item_of_the_menu_reports_a_missing_folder_in_the_error_window() {
    let (mut fixture, projects, _fs) = fixture_with_recent("rc-open-missing", &[("p1", 1.0)]);
    std::fs::remove_dir_all(&projects[0]).unwrap();
    fixture.open_dir(&projects[0]);
    assert_eq!(
        fixture.error_messages(),
        vec![format!(
            "「{}」が見つかりません。 移動または削除されていないか確かめてください。",
            projects[0].display()
        )]
    );
    assert!(!fixture.has_button("一覧から消す"));
    assert_eq!(fixture.recent_list(), projects);
}

#[test]
fn p6_a_folder_without_project_json_reports_the_open_error_and_stays_in_the_list() {
    let (mut fixture, projects, _fs) = fixture_seeded_by("rc-broken", |tmp, a| {
        let broken = tmp.path().join("broken.voxproj");
        std::fs::create_dir_all(&broken).unwrap();
        vec![broken, make_project(tmp.path(), "p1", &[a], &[1.0])]
    });
    fixture.choose_recent("broken.voxproj");
    fixture.wait_jobs_and_reopen();
    assert_eq!(
        fixture.error_messages(),
        vec![cannot_open_message(&projects[0])]
    );
    assert!(!fixture.has_button("一覧から消す"));
    assert_eq!(fixture.recent_list(), projects);
}

// ---- Review Focus 2: 見つからないときの確認はモーダル ----

#[test]
fn the_missing_confirmation_blocks_the_menu_the_shortcuts_and_closing() {
    let (mut fixture, projects) = missing_confirmation("rc-modal");
    let question = missing_question(&projects[1]);
    let saves = fixture.dialog.save_calls();

    fixture.ctrl_s();
    assert_eq!(fixture.dialog.save_calls(), saves);
    assert!(!fixture.session().is_saving());
    fixture.harness.key_press_modifiers(CTRL, Key::O);
    fixture.harness.run();
    assert_eq!(fixture.dialog.folder_calls(), 0);
    fixture.harness.get_by_label("ファイル").click();
    fixture.harness.run();
    assert!(!fixture.has_button("開く…"));
    let commands = fixture.request_close();
    assert!(!super::project::accepts_close(&commands), "{commands:?}");
    assert_eq!(fixture.label_count(&question), 1);
    assert_eq!(fixture.recent_list(), projects);
}
