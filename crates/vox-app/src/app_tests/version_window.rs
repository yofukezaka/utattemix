//! 「バージョン情報」ウィンドウの画面のテスト (feature doc f152 の H1・H6・H7・H8)。 OS の機能は偽の実装で受ける。

use egui::Key;
use egui::accesskit::Role;

use super::*;

const TITLE: &str = "バージョン情報";
const REPOSITORY: &str = "https://github.com/yofukezaka/utattemix";
const GUIDE: &str = "パソコンにくわしい人に見てもらうときは、次の内容を伝えてください。";
const OPEN_LINK: &str = "GitHub を開く";
const COPY: &str = "コピー";
const COPIED: &str = "コピーしました";
const COPY_FAILED: &str = "コピーできませんでした。 上の内容を書き写してください。";
const LINK_FAILED: &str = "ブラウザーを開けませんでした。 上の場所をブラウザーに入力してください。";

/// ルートの `Cargo.toml` の `[workspace.package]` の版。
fn workspace_version() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let manifest = std::fs::read_to_string(path).unwrap();
    manifest
        .lines()
        .skip_while(|line| *line != "[workspace.package]")
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .unwrap()
        .to_string()
}

/// 偽の OS の機能 (Windows の版は 10.0.26100) で人に伝える 2 行。
fn expected_lines() -> String {
    format!("Utattemix {}\nWindows 11 (10.0.26100)", workspace_version())
}

fn fixture_with_os(label: &str) -> (Fixture, FakeOs) {
    let os = FakeOs::default();
    let features = os.clone();
    let fixture = Fixture::with_parts(
        label,
        |_, _| {},
        |_, _| {},
        move |app| app.with_os_features(Box::new(features)),
    );
    (fixture, os)
}

impl Fixture {
    #[track_caller]
    fn choose_version(&mut self) {
        self.click_menu("ヘルプ");
        self.press(TITLE);
    }

    fn version_window_count(&self) -> usize {
        self.harness
            .query_all_by_role_and_label(Role::Window, TITLE)
            .count()
    }

    /// 開いているウィンドウの中の文と部品の名前と、その領域。
    #[track_caller]
    fn version_window_texts(&self) -> Vec<(String, egui::Rect)> {
        assert_eq!(self.version_window_count(), 1, "ウィンドウが開いている");
        self.harness
            .get_by_role_and_label(Role::Window, TITLE)
            .children_recursive()
            .filter_map(|node| node_text(&node).map(|text| (text, node.rect())))
            .collect()
    }

    #[track_caller]
    fn version_window_shows(&self, expected: &str) -> bool {
        self.version_window_texts()
            .iter()
            .any(|(text, _)| text == expected)
    }

    /// 文か部品の名前が `text` のものの領域。
    #[track_caller]
    fn version_text_rect(&self, text: &str) -> egui::Rect {
        let texts = self.version_window_texts();
        let found = texts.iter().find(|(shown, _)| shown == text);
        assert!(found.is_some(), "「{text}」が出ている: {texts:?}");
        found.map_or(egui::Rect::NOTHING, |(_, rect)| *rect)
    }

    #[track_caller]
    fn version_window_rect(&self) -> egui::Rect {
        assert_eq!(self.version_window_count(), 1, "ウィンドウが開いている");
        self.harness
            .get_by_role_and_label(Role::Window, TITLE)
            .rect()
    }
}

// ---- H6: 出る内容とリンク ----

#[test]
fn h6_the_window_shows_the_contents_in_the_order_of_the_table_and_calls_nothing() {
    let (mut fixture, os) = fixture_with_os("vw-h6-contents");
    assert_eq!(fixture.version_window_count(), 0);

    fixture.choose_version();

    let version = format!("バージョン {}", workspace_version());
    let lines = expected_lines();
    let tops: Vec<f32> = [
        "Utattemix",
        &version,
        "MIT ライセンス",
        REPOSITORY,
        OPEN_LINK,
        GUIDE,
        &lines,
        COPY,
    ]
    .into_iter()
    .map(|text| fixture.version_text_rect(text).top())
    .collect();
    assert!(
        tops.windows(2).all(|pair| pair[0] < pair[1]),
        "上から順に並ぶ: {tops:?}"
    );
    for absent in [COPIED, COPY_FAILED, LINK_FAILED] {
        assert!(!fixture.version_window_shows(absent), "{absent}");
    }
    // 開いただけでは、外部への通信もコピーもしない
    assert_eq!(os.links(), [] as [&str; 0]);
    assert_eq!(os.copied(), [] as [&str; 0]);
}

#[test]
fn h6_the_window_is_470_px_wide() {
    let (mut fixture, _os) = fixture_with_os("vw-h6-width");
    fixture.choose_version();
    assert_eq!(fixture.version_window_count(), 1);
    // 本文の 420 px の外に、線の 1 px と余白の 24 px を持つ
    let width = fixture
        .harness
        .get_by_role_and_label(Role::Window, TITLE)
        .rect()
        .width();
    assert!((width - 470.0).abs() < 0.1, "ウィンドウの幅: {width}");
}

#[test]
fn h6_the_link_button_hands_the_repository_to_the_os_and_says_when_it_fails() {
    let (mut fixture, os) = fixture_with_os("vw-h6-link");
    fixture.choose_version();

    fixture.press(OPEN_LINK);
    assert_eq!(os.links(), [REPOSITORY]);
    assert!(!fixture.version_window_shows(LINK_FAILED));

    os.fail_link.store(true, Ordering::SeqCst);
    fixture.press(OPEN_LINK);
    assert_eq!(os.links(), [REPOSITORY, REPOSITORY]);
    assert!(fixture.version_window_shows(LINK_FAILED));

    os.fail_link.store(false, Ordering::SeqCst);
    fixture.press(OPEN_LINK);
    assert!(!fixture.version_window_shows(LINK_FAILED));
    assert_eq!(os.copied(), [] as [&str; 0]);
}

// ---- 結果の文の置き場所 ----

#[test]
fn the_result_is_shown_right_of_its_button_without_moving_the_button() {
    // (押すボタン, OS の操作を失敗させるか, 出る文)
    for (button, fails, message) in [
        (COPY, false, COPIED),
        (COPY, true, COPY_FAILED),
        (OPEN_LINK, true, LINK_FAILED),
    ] {
        let (mut fixture, os) = fixture_with_os("vw-result-place");
        os.fail_copy.store(fails, Ordering::SeqCst);
        os.fail_link.store(fails, Ordering::SeqCst);
        fixture.choose_version();
        let width = fixture.version_window_rect().width();
        let before = fixture.version_text_rect(button);

        fixture.press(button);

        let after = fixture.version_text_rect(button);
        let shown = fixture.version_text_rect(message);
        let window = fixture.version_window_rect();
        let moved = after.center().distance(before.center());
        assert!(moved <= 8.0, "{message}: ボタンが {moved} px 動いた");
        assert!(
            shown.left() >= after.right(),
            "{message}: 文はボタンの右 {shown:?} {after:?}"
        );
        assert!(
            (shown.center().y - after.center().y).abs() <= 1.0,
            "{message}: 文は縦の中央 {shown:?} {after:?}"
        );
        assert!(
            (window.width() - width).abs() < 0.1,
            "{message}: ウィンドウの幅が変わらない {}",
            window.width()
        );
        // 文は、省かれも切り抜かれもせず、ウィンドウの右の余白の内側に描かれる
        let painted: Vec<(egui::Rect, egui::Rect, bool)> = fixture
            .clipped_shapes()
            .into_iter()
            .filter_map(|(clip, shape)| match shape {
                Shape::Text(text) if text.galley.text() == message => {
                    Some((clip, text.visual_bounding_rect(), text.galley.elided))
                }
                _ => None,
            })
            .collect();
        assert_eq!(painted.len(), 1, "{message}: 描いた文");
        let (clip, text, elided) = painted[0];
        assert!(!elided, "{message}: 省かない");
        assert!(
            clip.expand(0.5).contains_rect(text),
            "{message}: 切り抜かれない {clip:?} {text:?}"
        );
        assert!(
            text.right() <= window.right() - 25.0 + 0.5,
            "{message}: 右の余白の内側 {text:?} {window:?}"
        );
    }
}

// ---- H7: コピー ----

#[test]
fn h7_the_copy_button_hands_the_two_shown_lines_to_the_os() {
    let (mut fixture, os) = fixture_with_os("vw-h7-copy");
    let lines = expected_lines();
    fixture.choose_version();
    assert!(fixture.version_window_shows(&lines));

    fixture.press(COPY);
    assert_eq!(os.copied(), [lines.as_str()]);
    assert!(fixture.version_window_shows(COPIED));
    assert!(!fixture.version_window_shows(COPY_FAILED));

    os.fail_copy.store(true, Ordering::SeqCst);
    fixture.press(COPY);
    assert!(fixture.version_window_shows(COPY_FAILED));
    assert!(!fixture.version_window_shows(COPIED));

    os.fail_copy.store(false, Ordering::SeqCst);
    fixture.press(COPY);
    assert!(fixture.version_window_shows(COPIED));
    assert!(!fixture.version_window_shows(COPY_FAILED));
    assert_eq!(os.links(), [] as [&str; 0]);
}

#[test]
fn h7_the_copied_lines_do_not_include_the_open_project() {
    let (mut fixture, os) = fixture_with_os("vw-h7-project");
    fixture.load_a();
    fixture.save_as("secret-song");

    fixture.choose_version();
    fixture.press(COPY);

    assert_eq!(os.copied(), [expected_lines()]);
}

#[test]
fn the_results_stay_until_the_window_is_closed() {
    let (mut fixture, os) = fixture_with_os("vw-results");
    os.fail_link.store(true, Ordering::SeqCst);
    fixture.choose_version();
    fixture.press(OPEN_LINK);
    fixture.press(COPY);

    fixture.harness.run_steps(60);
    assert!(fixture.version_window_shows(LINK_FAILED));
    assert!(fixture.version_window_shows(COPIED));
    // 開いているときに選び直しても、残る
    fixture.choose_version();
    assert!(fixture.version_window_shows(LINK_FAILED));
    assert!(fixture.version_window_shows(COPIED));

    fixture.click_button("Close window");
    assert_eq!(fixture.version_window_count(), 0);
    fixture.choose_version();
    assert!(!fixture.version_window_shows(LINK_FAILED));
    assert!(!fixture.version_window_shows(COPIED));
}

// ---- H8: 版 ----

#[test]
fn h8_the_windows_version_is_read_when_the_window_opens() {
    let (mut fixture, os) = fixture_with_os("vw-h8");
    let product = format!("Utattemix {}", workspace_version());
    let windows_10 = format!("{product}\nWindows 10 (10.0.21999)");
    *os.version.lock().unwrap() = Some(WindowsVersion {
        major: 10,
        minor: 0,
        build: 21999,
    });
    fixture.choose_version();
    assert!(fixture.version_window_shows(&windows_10));

    // 開いている間は、得直さない
    *os.version.lock().unwrap() = None;
    fixture.choose_version();
    assert!(fixture.version_window_shows(&windows_10));

    fixture.click_button("Close window");
    fixture.choose_version();
    let unknown = format!("{product}\nWindows (版を取得できませんでした)");
    assert!(fixture.version_window_shows(&unknown));
}

// ---- H1: 開き方と、開いたままの動き ----

#[test]
fn h1_the_menu_opens_one_window_and_brings_it_to_the_front() {
    let (mut fixture, _os) = fixture_with_os("vw-h1-front");
    fixture.choose_version();
    assert_eq!(fixture.version_window_count(), 1);
    let front = fixture.harness.ctx.top_layer_id();
    assert!(front.is_some());

    fixture.choose_version();
    assert_eq!(fixture.version_window_count(), 1);

    fixture.click_menu("ヘルプ");
    fixture.press("ライセンス表記");
    assert_ne!(
        fixture.harness.ctx.top_layer_id(),
        front,
        "前提: 後ろになる"
    );
    fixture.choose_version();
    assert_eq!(fixture.version_window_count(), 1);
    assert_eq!(fixture.harness.ctx.top_layer_id(), front, "前に出る");
}

#[test]
fn h1_the_window_stays_after_new_and_open() {
    let (mut fixture, _os) = fixture_with_os("vw-h1-project");
    fixture.load_a();
    let saved = fixture.save_as("vw");
    fixture.choose_version();

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.version_window_count(), 1);

    fixture.dialog.push_folder(Some(saved));
    fixture.file_item("開く…");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.version_window_count(), 1);
}

#[test]
fn h1_space_after_a_button_starts_playback_without_pressing_it_again() {
    for button in [COPY, OPEN_LINK] {
        let (mut fixture, os) = fixture_with_os("vw-h1-space");
        fixture.load_a();
        fixture.choose_version();
        fixture.press(button);
        fixture
            .harness
            .get_by_role_and_label(Role::Button, button)
            .focus();
        fixture.harness.run_steps(2);
        assert!(
            fixture
                .harness
                .get_by_role_and_label(Role::Button, button)
                .accesskit_node()
                .is_focused(),
            "前提: 「{button}」にフォーカスがある"
        );
        assert!(!fixture.session().is_playing());

        fixture.harness.key_press(Key::Space);
        fixture.harness.run_steps(3);

        assert!(fixture.session().is_playing(), "{button}");
        assert_eq!(os.copied().len() + os.links().len(), 1, "{button}");
    }
}
