//! 「キャッシュ設定」ウィンドウの画面のテスト (feature doc f058 の U1・U2・U4〜U6)。
//!
//! 期待値は feature doc の表の literal。 使用量の測定と掃除は `SessionConfig::cache_cleanup_fs` に差し込んだ
//! 偽のファイル操作 (`CountingFs`) で数え、ゲートで止める。 待つときは描画をくり返し、`sleep` しない。
//!
//! 測定と掃除は、1 回の依頼ごとにキャッシュのフォルダ自身を 1 回だけ `list_dir` する (`vox-io` の `scan_cache`)。
//! `vox-app` は `vox-io` に依存しないため、`inspect` の戻り値の型を名指しできない。 数える操作は `list_dir` にする
//! (キャッシュのフォルダは、起動前に作っておく)。

use std::ops::{Deref, DerefMut};
use std::sync::OnceLock;

use egui::Key;
use egui::accesskit::Role;

use super::*;

/// 起動の設定の既定の上限 (GB)。
const DEFAULT_LIMIT_GB: u32 = 10;

// ---- 偽のファイル操作 ----

/// キャッシュのフォルダ自身の `list_dir` を数え、ゲートが閉じている間は止める。 ほかの操作は実際のファイルシステムに任せる。
struct CountingFs {
    cache_dir: OnceLock<PathBuf>,
    scans: AtomicUsize,
    closed: Mutex<bool>,
    changed: Condvar,
}

impl CountingFs {
    fn new() -> Arc<CountingFs> {
        Arc::new(CountingFs {
            cache_dir: OnceLock::new(),
            scans: AtomicUsize::new(0),
            closed: Mutex::new(false),
            changed: Condvar::new(),
        })
    }

    fn scans(&self) -> usize {
        self.scans.load(Ordering::SeqCst)
    }

    fn close_gate(&self) {
        *self.closed.lock().unwrap() = true;
    }

    fn open_gate(&self) {
        *self.closed.lock().unwrap() = false;
        self.changed.notify_all();
    }
}

impl FileOps for CountingFs {
    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        if self.cache_dir.get().is_some_and(|dir| dir == path) {
            self.scans.fetch_add(1, Ordering::SeqCst);
            let guard = self.closed.lock().unwrap();
            // 待ちの上限は、止まったテストを失敗させるためだけに使う
            drop(
                self.changed
                    .wait_timeout_while(guard, WAIT_LIMIT, |closed| *closed)
                    .unwrap(),
            );
        }
        RealFileOps.list_dir(path)
    }
}

// ---- 画面の準備 ----

/// 偽のファイル操作を差し込んだ画面。 閉じるときに、止めている処理を再開させる。
struct CacheFixture {
    fixture: Fixture,
    fs: Arc<CountingFs>,
}

impl Deref for CacheFixture {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        &self.fixture
    }
}

impl DerefMut for CacheFixture {
    fn deref_mut(&mut self) -> &mut Fixture {
        &mut self.fixture
    }
}

impl Drop for CacheFixture {
    fn drop(&mut self) {
        self.fs.open_gate();
    }
}

impl CacheFixture {
    /// キャッシュのフォルダに 3 バイトと 5 バイトのファイルを置いて起動し、起動時の掃除が終わるまで待つ。
    fn new(label: &str) -> CacheFixture {
        let fs = CountingFs::new();
        let shared = Arc::clone(&fs);
        let fixture = Fixture::with_config(label, move |config, _| {
            std::fs::create_dir_all(&config.cache_dir).unwrap();
            std::fs::write(config.cache_dir.join("three.bin"), [0u8; 3]).unwrap();
            std::fs::write(config.cache_dir.join("five.bin"), [0u8; 5]).unwrap();
            shared.cache_dir.set(config.cache_dir.clone()).unwrap();
            config.cache_cleanup_fs = shared;
        });
        let mut fixture = CacheFixture { fixture, fs };
        fixture.wait_usage_settled();
        assert_eq!(fixture.fs.scans(), 1, "起動時の掃除が 1 回");
        fixture
    }

    /// `done` が真になるまで描画する (`poll` が結果を受け取る)。
    fn pump_until(&mut self, what: &str, mut done: impl FnMut(&CacheFixture) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !done(self) {
            self.harness.step();
            assert!(Instant::now() < deadline, "{what} まで進まない");
            std::thread::yield_now();
        }
        self.harness.run();
    }

    /// 測定と掃除の結果をすべて受け取るまで描画する。
    fn wait_usage_settled(&mut self) {
        self.pump_until("使用量の結果を受け取る", |fixture| {
            fixture.session().cache_usage() != vox_core::CacheUsage::Measuring
        });
    }

    /// キャッシュのフォルダの列挙が `count` 回になり、結果を受け取るまで描画する (ゲートが閉じていれば、止まったまま)。
    fn wait_scans(&mut self, count: usize) {
        self.pump_until("列挙の回数", |fixture| fixture.fs.scans() >= count);
    }

    fn choose_cache_settings(&mut self) {
        self.click_label("設定");
        self.press("キャッシュ設定…");
    }

    /// 開いている「キャッシュ設定」ウィンドウの数。
    fn cache_windows(&self) -> usize {
        self.harness
            .root()
            .children_recursive()
            .filter(|node| {
                let access = node.accesskit_node();
                access.role() == Role::Window
                    && access.parent().is_some()
                    && access.label().as_deref() == Some("キャッシュ設定")
            })
            .count()
    }

    /// ウィンドウの入力欄。
    fn limit_field(&self) -> egui_kittest::Node<'_> {
        let mut fields = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::TextInput && in_window(node));
        let field = fields.next();
        assert!(field.is_some(), "ウィンドウに入力欄がある");
        assert!(fields.next().is_none(), "入力欄は 1 つ");
        field.unwrap()
    }

    fn limit_text(&self) -> String {
        self.limit_field()
            .accesskit_node()
            .value()
            .unwrap_or_default()
    }

    /// 入力欄を押してフォーカスを置き、全部を選んで `text` に書き換える (確定はしない)。
    fn type_limit(&mut self, text: &str) {
        self.limit_field().click();
        self.harness.run();
        self.harness.key_press_modifiers(CTRL, Key::A);
        self.harness.run();
        if text.is_empty() {
            self.harness.key_press(Key::Backspace);
        } else {
            self.limit_field().type_text(text);
        }
        self.harness.run();
    }

    fn press_key(&mut self, key: Key) {
        self.harness.key_press(key);
        self.harness.run();
    }

    fn close_window(&mut self) {
        self.click_button("Close window");
    }

    fn limit_gb(&self) -> u32 {
        self.session().cache_limit_gb()
    }

    /// `settings.json` の `cache_limit_gb`。 書き込みが終わるのを待って読む。
    fn saved_limit(&mut self) -> Option<u32> {
        self.session_mut().wait_audio_idle();
        let text = std::fs::read_to_string(self.tmp.path().join("settings").join("settings.json"))
            .unwrap_or_default();
        let (_, rest) = text.split_once("\"cache_limit_gb\"")?;
        let digits: String = rest
            .trim_start_matches([':', ' ', '\n', '\r', '\t'])
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    }
}

// ---- U1: メニューとウィンドウ ----

#[test]
fn u1_the_settings_menu_has_three_enabled_items_without_a_separator() {
    let mut fixture = Fixture::new("cs-u1-menu");
    fixture.open_menu(&["設定"]);
    assert_eq!(
        fixture.popup_labels(),
        [
            "オーディオ設定…",
            "キャッシュ設定…",
            "ボーカル分離のモデル…"
        ]
    );
    assert!(fixture.popup_separators().is_empty());
    assert!(fixture.popup_disabled_labels().is_empty());
}

#[test]
fn u1_choosing_the_item_opens_one_window_with_the_two_rows_and_measures_once() {
    let mut fixture = CacheFixture::new("cs-u1-open");
    assert_eq!(fixture.cache_windows(), 0);
    assert_eq!(fixture.label_count("使用量"), 0);

    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();
    assert_eq!(fixture.cache_windows(), 1);
    for label in ["使用量", "上限", "GB"] {
        assert_eq!(fixture.label_count(label), 1, "「{label}」が 1 つ");
    }
    assert_eq!(fixture.fs.scans(), 2);

    // 開いているときにもう一度選んでも、ウィンドウは 1 つで、測り直さない
    fixture.choose_cache_settings();
    fixture.wait_usage_settled();
    fixture.harness.run_steps(5);
    assert_eq!(fixture.cache_windows(), 1);
    assert_eq!(fixture.fs.scans(), 2);
}

#[test]
fn u1_closing_and_choosing_again_measures_again() {
    let mut fixture = CacheFixture::new("cs-u1-reopen");
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();
    fixture.close_window();
    assert_eq!(fixture.cache_windows(), 0);
    assert_eq!(fixture.fs.scans(), 2);

    fixture.choose_cache_settings();
    fixture.wait_scans(3);
    fixture.wait_usage_settled();
    assert_eq!(fixture.cache_windows(), 1);
    assert_eq!(fixture.fs.scans(), 3);
}

#[test]
fn u1_the_audio_settings_window_has_no_limit_row() {
    let mut fixture = Fixture::new("cs-u1-audio");
    fixture.click_label("設定");
    fixture.press("オーディオ設定…");
    assert!(fixture.has_label("出力デバイス"));
    for label in ["使用量", "上限", "GB"] {
        assert_eq!(fixture.label_count(label), 0, "「{label}」がない");
    }
}

// ---- U2: 使用量の表示 ----

#[test]
fn u2_measuring_shows_calculating_until_the_result_arrives() {
    let mut fixture = CacheFixture::new("cs-u2");
    fixture.fs.close_gate();
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    assert!(fixture.has_label("計算中…"));
    assert!(!fixture.has_label("0.0 GB"));

    fixture.fs.open_gate();
    fixture.wait_usage_settled();
    assert!(fixture.has_label("0.0 GB"), "3 + 5 バイトは 0.0 GB");
    assert!(!fixture.has_label("計算中…"));

    // 開いている間に上限を変えると、掃除の間は計算中になり、終わると掃除の後の値になる
    fixture.fs.close_gate();
    fixture.type_limit("25");
    fixture.press_key(Key::Enter);
    fixture.wait_scans(3);
    assert!(fixture.has_label("計算中…"));
    fixture.fs.open_gate();
    fixture.wait_usage_settled();
    assert!(fixture.has_label("0.0 GB"));
    assert!(!fixture.has_label("計算中…"));
}

// ---- U4〜U6: 上限の入力 ----

#[test]
fn u4_the_field_shows_the_limit_and_typing_changes_nothing_until_committed() {
    let mut fixture = CacheFixture::new("cs-u4");
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();
    assert_eq!(fixture.limit_text(), "10");
    let saved = fixture.saved_limit();

    fixture.type_limit("25");
    assert_eq!(fixture.limit_text(), "25");
    assert_eq!(fixture.limit_gb(), DEFAULT_LIMIT_GB);
    assert_eq!(fixture.fs.scans(), 2);
    assert_eq!(fixture.saved_limit(), saved);
}

#[test]
fn u5_enter_commits_and_clamps() {
    let mut fixture = CacheFixture::new("cs-u5-enter");
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();

    // どの入力も、直前の上限と違う値になる
    let cases: [(&str, u32); 6] = [
        ("1", 1),
        ("1000", 1000),
        ("0", 1),
        ("1001", 1000),
        ("-3", 1),
        ("99999999999", 1000),
    ];
    let mut scans = 2;
    for (text, expected) in cases {
        fixture.type_limit(text);
        fixture.press_key(Key::Enter);
        scans += 1;
        fixture.wait_scans(scans);
        fixture.wait_usage_settled();
        assert_eq!(fixture.limit_gb(), expected, "入力: {text:?}");
        assert_eq!(fixture.limit_text(), expected.to_string(), "入力: {text:?}");
        assert_eq!(fixture.fs.scans(), scans, "入力: {text:?}");
        assert_eq!(fixture.saved_limit(), Some(expected), "入力: {text:?}");
    }
}

#[test]
fn u5_losing_focus_commits() {
    let mut fixture = CacheFixture::new("cs-u5-focus");
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();

    fixture.type_limit("25");
    assert_eq!(fixture.limit_gb(), DEFAULT_LIMIT_GB);
    // 欄の外 (ウィンドウの中のラベル) を押す
    fixture.harness.get_by_label("使用量").click();
    fixture.harness.run();
    fixture.wait_scans(3);
    fixture.wait_usage_settled();
    assert_eq!(fixture.limit_gb(), 25);
    assert_eq!(fixture.limit_text(), "25");
    assert_eq!(fixture.saved_limit(), Some(25));
}

#[test]
fn u5_closing_the_window_commits() {
    let mut fixture = CacheFixture::new("cs-u5-close");
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();

    fixture.type_limit("25");
    assert_eq!(fixture.limit_gb(), DEFAULT_LIMIT_GB);
    fixture.close_window();
    fixture.wait_scans(3);
    fixture.wait_usage_settled();
    assert_eq!(fixture.cache_windows(), 0);
    assert_eq!(fixture.limit_gb(), 25);
    assert_eq!(fixture.saved_limit(), Some(25));
}

#[test]
fn u6_non_integers_revert_the_field() {
    let mut fixture = CacheFixture::new("cs-u6-revert");
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();

    let saved = fixture.saved_limit();
    for text in ["", "1.5", "abc", "12a", "１２"] {
        fixture.type_limit(text);
        fixture.press_key(Key::Enter);
        fixture.harness.run_steps(5);
        assert_eq!(fixture.limit_text(), "10", "入力: {text:?}");
        assert_eq!(fixture.limit_gb(), DEFAULT_LIMIT_GB, "入力: {text:?}");
        assert_eq!(fixture.saved_limit(), saved, "入力: {text:?}");
    }
    assert_eq!(fixture.fs.scans(), 2);
}

#[test]
fn u6_escape_discards_the_input() {
    let mut fixture = CacheFixture::new("cs-u6-escape");
    fixture.choose_cache_settings();
    fixture.wait_scans(2);
    fixture.wait_usage_settled();

    let saved = fixture.saved_limit();
    fixture.type_limit("25");
    assert_eq!(fixture.limit_text(), "25");
    fixture.press_key(Key::Escape);
    fixture.harness.run_steps(5);
    assert_eq!(fixture.limit_text(), "10");
    assert_eq!(fixture.limit_gb(), DEFAULT_LIMIT_GB);
    assert_eq!(fixture.saved_limit(), saved);
    assert_eq!(fixture.fs.scans(), 2);
}
