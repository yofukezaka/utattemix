//! Space と Ctrl+Shift+Z の画面のテスト (feature doc f021 の `### Space と Ctrl+Shift+Z`、検証項目 B10・B11)。
//!
//! 期待値は feature doc の表の literal。 再生の状態は `Session::is_playing` で読む。 ストリームの開き直しは
//! ワーカースレッドで動くため、操作の後に `settle` で完了を待ってから確かめる (時間に頼らない)。

use eframe::egui::Key;

use super::*;

impl Fixture {
    /// トラックを 1 つ読み込み、再生の準備ができるまで待つ。
    fn load_for_playback(&mut self) {
        self.load_wav("sine.wav", 44100, 44100);
        self.settle();
    }

    /// 修飾キー `modifiers` つきで `key` を押して離し、描画を進める。 再生中は次の描画が間隔 0 で要求され続けるため、
    /// 描画の回数を決めて進める。
    fn press_key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.harness.run_steps(3);
        self.settle();
    }

    /// 名前の欄に `text` を入れて Enter を押し、確定する (履歴が 1 つ積まれる)。
    pub(super) fn rename_selected(&mut self, text: &str) {
        self.click_row(0);
        self.replace_text("名前", text);
        self.press_enter();
    }
}

#[test]
fn b10_space_toggles_play_and_pause() {
    let mut fixture = Fixture::new("sc-b10a");
    fixture.load_for_playback();
    assert!(!fixture.session().is_playing());

    fixture.press_key(NONE, Key::Space);
    assert!(fixture.session().is_playing(), "停止中の Space で再生する");

    fixture.press_key(NONE, Key::Space);
    assert!(
        !fixture.session().is_playing(),
        "再生中の Space で一時停止する"
    );
}

#[test]
fn b10_space_with_a_modifier_does_nothing() {
    let mut fixture = Fixture::new("sc-b10b");
    fixture.load_for_playback();

    fixture.press_key(SHIFT, Key::Space);
    assert!(
        !fixture.session().is_playing(),
        "Shift+Space では再生しない"
    );
    fixture.press_key(CTRL, Key::Space);
    assert!(!fixture.session().is_playing(), "Ctrl+Space では再生しない");
}

#[test]
fn b10_space_is_ignored_in_text_edit_and_modal() {
    let mut fixture = Fixture::new("sc-b10c");
    fixture.show_detail();
    fixture.load_for_playback();

    // 名前の欄にフォーカスがあるとき
    fixture.click_row(0);
    fixture.focus_field("名前");
    fixture.press_key(NONE, Key::Space);
    assert!(
        !fixture.session().is_playing(),
        "入力欄にフォーカスがあるとき、Space では再生しない"
    );

    // 確認のダイアログの表示中 (未保存の変更がある状態で「新規プロジェクト」を選ぶ)
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(super::project::CONFIRM));
    fixture.press_key(NONE, Key::Space);
    assert!(
        !fixture.session().is_playing(),
        "モーダルの表示中、Space では再生しない"
    );
}

#[test]
fn b10_space_with_a_focused_button_only_plays() {
    let mut fixture = Fixture::new("sc-b10d");
    fixture.load_for_playback();
    // フォーカスのある「停止」のボタンは Space で押されない。 押されれば再生は始まらない
    fixture
        .harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "停止")
        .focus();
    fixture.harness.run();
    assert!(
        fixture
            .harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "停止")
            .is_focused(),
        "「停止」のボタンにフォーカスが付いている"
    );

    fixture.press_key(NONE, Key::Space);
    assert!(
        fixture.session().is_playing(),
        "フォーカスのあるボタンを押さず、再生する"
    );
}

#[test]
fn b11_ctrl_shift_z_redoes_like_ctrl_y() {
    let mut fixture = Fixture::new("sc-b11a");
    fixture.show_detail();
    fixture.load_for_playback();
    fixture.rename_selected("renamed");
    assert_eq!(fixture.track_at(0).name, "renamed");

    fixture.ctrl_z();
    assert_eq!(fixture.track_at(0).name, "sine");
    fixture.press_key(CTRL_SHIFT, Key::Z);
    assert_eq!(
        fixture.track_at(0).name,
        "renamed",
        "Ctrl+Shift+Z でやり直す"
    );

    // Ctrl+Shift+Y では何も起きない
    fixture.ctrl_z();
    assert_eq!(fixture.track_at(0).name, "sine");
    fixture.press_key(CTRL_SHIFT, Key::Y);
    assert_eq!(
        fixture.track_at(0).name,
        "sine",
        "Ctrl+Shift+Y では何もしない"
    );
}

#[test]
fn b11_ctrl_shift_z_is_ignored_in_text_edit_and_modal() {
    let mut fixture = Fixture::new("sc-b11b");
    fixture.show_detail();
    fixture.load_for_playback();
    fixture.rename_selected("renamed");
    fixture.ctrl_z();
    assert_eq!(fixture.track_at(0).name, "sine");

    // 名前の欄にフォーカスがあるとき
    fixture.focus_field("名前");
    fixture.press_key(CTRL_SHIFT, Key::Z);
    assert_eq!(
        fixture.track_at(0).name,
        "sine",
        "入力欄にフォーカスがあるとき、Ctrl+Shift+Z ではやり直さない"
    );

    // 確認のダイアログの表示中
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(super::project::CONFIRM));
    fixture.press_key(CTRL_SHIFT, Key::Z);
    assert_eq!(
        fixture.track_at(0).name,
        "sine",
        "モーダルの表示中、Ctrl+Shift+Z ではやり直さない"
    );
}
