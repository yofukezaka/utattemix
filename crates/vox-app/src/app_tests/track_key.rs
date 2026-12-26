//! 「詳細」のトラックのキーの選択の画面のテスト (feature doc f129 の検証項目 A1・A2・A6 と、実装計画の
//! Review Focus 1・2・4)。
//!
//! 期待値は feature doc と実装計画の literal。 項目は `曲のキーと同じ`、`キーなし`、24 のキーの順。

use egui::accesskit::Role;
use vox_core::{Command, KeyChoice, KeyMode, MusicalKey, TrackKey, TrackRole};

use super::auto_correction::{APPLY, Kind, plain};
use super::key_select::NAMES;
use super::*;
use crate::auto_correction_section::AUTO_CORRECTION_SECTION_HEIGHT;
use crate::note_section::NOTE_SECTION_HEIGHT;

/// 欄の名前。
const KEY: &str = "キー";
const SAME_AS_SONG: &str = "曲のキーと同じ";
const NO_KEY: &str = "キーなし";

fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
    MusicalKey::new(tonic, mode).expect("主音の番号は 0 以上 11 以下")
}

fn own(tonic: u8, mode: KeyMode) -> TrackKey {
    TrackKey::Own(KeyChoice::Key(key(tonic, mode)))
}

impl Fixture {
    /// 「詳細」のキーの選択のノード。 なければ `None`。
    fn track_key_node(&self) -> Option<egui_kittest::Node<'_>> {
        let panel = self.app().layout().inspector?;
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::ComboBox)
            .filter(|node| node.accesskit_node().label().as_deref() == Some(KEY))
            .find(|node| panel.contains(node.rect().center()))
    }

    /// 「詳細」のキーの選択の領域。 選択がなければ失敗する。
    fn track_key_rect(&self) -> egui::Rect {
        let node = self.track_key_node();
        assert!(node.is_some(), "「詳細」に「{KEY}」の選択がある");
        node.map_or(egui::Rect::NOTHING, |node| node.rect())
    }

    /// 「詳細」のキーの選択の、選んでいる文言。 選択がなければ `None`。
    fn track_key_text(&self) -> Option<String> {
        self.track_key_node()
            .and_then(|node| node.accesskit_node().value())
    }

    /// 「詳細」のキーの選択を押して一覧を開く。
    fn open_track_key_list(&mut self) {
        let node = self.track_key_node();
        assert!(node.is_some(), "「詳細」に「{KEY}」の選択がある");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run_steps(3);
    }

    /// 「詳細」のキーの選択で、項目 `name` を選ぶ。
    fn choose_track_key(&mut self, name: &str) {
        self.open_track_key_list();
        let combo = self.track_key_rect();
        self.choose_from_open_key_list(combo, name);
    }

    /// 「詳細」のインスペクターの領域。 右ペインの中身から、下に置いた「音符」の欄と「自動補正」の欄を除く。
    fn inspector_area(&self) -> egui::Rect {
        let content = self.inspector_rect();
        egui::Rect::from_min_max(
            content.min,
            egui::pos2(
                content.right(),
                content.bottom() - NOTE_SECTION_HEIGHT - AUTO_CORRECTION_SECTION_HEIGHT,
            ),
        )
    }

    /// 歌ってみたボーカルを `count` 個読み込み、「詳細」を開いて 1 つ目を選ぶ。
    fn cover_vocals(label: &str, count: usize) -> Fixture {
        let mut fixture = Fixture::new(label);
        fixture.show_detail();
        for index in 0..count {
            fixture.load_wav(&format!("cover{index}.wav"), 44100, 100 + index);
        }
        fixture.click_row(0);
        fixture
    }
}

// ---- A1: 選択と項目 ----

#[test]
fn a1_only_a_cover_vocal_has_the_key_select_with_26_items() {
    let mut fixture = Fixture::cover_vocals("tk-a1", 1);
    assert_eq!(fixture.track_key_text().as_deref(), Some(SAME_AS_SONG));
    assert!(fixture.inspector_has(KEY), "欄の名前");

    fixture.open_track_key_list();
    let items: Vec<String> = fixture
        .popup_choices()
        .iter()
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    let expected: Vec<String> = std::iter::once(SAME_AS_SONG)
        .chain(NAMES)
        .map(String::from)
        .collect();
    assert_eq!(expected.len(), 26);
    assert_eq!(items, expected);
    fixture.harness.key_press(egui::Key::Escape);
    fixture.harness.run_steps(3);

    // `row` は読み込んだ後の行 (カラオケ音源は一番上、オリジナルは歌ってみたボーカルの下)
    for (index, (item, role, row)) in [
        ("カラオケ音源", TrackRole::Karaoke, 0),
        ("オリジナル音源", TrackRole::OriginalMix, 2),
        ("オリジナルボーカル", TrackRole::OriginalVocal, 3),
    ]
    .into_iter()
    .enumerate()
    {
        let path = fixture.tmp.write(&format!("other{index}.wav"), &l1_wav());
        fixture.start_load(item, &path);
        fixture.wait_jobs_and_reopen();
        fixture.click_row(row);
        assert_eq!(fixture.track_at(index + 1).role, role, "{item}");
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.track_id(index + 1)),
            "{item}"
        );
        assert_eq!(fixture.track_key_text(), None, "{item}: 選択がない");
        assert!(!fixture.inspector_has(KEY), "{item}: 欄の名前がない");
    }
}

// ---- A2: 選ぶと変わる ----

#[test]
fn a2_choosing_changes_only_the_selected_track_as_one_history() {
    let mut fixture = Fixture::cover_vocals("tk-a2", 2);
    let history = fixture.history();

    fixture.choose_track_key("Db major");
    assert_eq!(fixture.track_at(0).key, own(1, KeyMode::Major));
    assert_eq!(fixture.track_at(1).key, TrackKey::SameAsSong);
    assert_eq!(fixture.session().document().key(), None, "曲のキー");
    assert_eq!(fixture.track_key_text().as_deref(), Some("Db major"));
    assert_eq!(fixture.history(), history + 1);

    fixture.choose_track_key("Db major");
    assert_eq!(fixture.history(), history + 1, "同じ項目");

    fixture.press("元に戻す");
    assert_eq!(fixture.track_at(0).key, TrackKey::SameAsSong);
    assert_eq!(fixture.track_key_text().as_deref(), Some(SAME_AS_SONG));
    assert_eq!(fixture.history(), history);

    fixture.choose_track_key(NO_KEY);
    assert_eq!(fixture.track_at(0).key, TrackKey::Own(KeyChoice::NoKey));
    assert_eq!(fixture.track_key_text().as_deref(), Some(NO_KEY));

    fixture.choose_track_key(SAME_AS_SONG);
    assert_eq!(fixture.track_at(0).key, TrackKey::SameAsSong);
    assert_eq!(fixture.track_key_text().as_deref(), Some(SAME_AS_SONG));
}

#[test]
fn a2_each_track_shows_its_key_after_reopening() {
    let mut fixture = Fixture::cover_vocals("tk-a2-save", 2);
    fixture.choose_track_key("A minor");
    fixture.click_row(1);
    assert_eq!(
        fixture.track_key_text().as_deref(),
        Some(SAME_AS_SONG),
        "2 つ目に切り替えると、2 つ目のキーを出す"
    );
    fixture.choose_track_key(NO_KEY);
    let song = fixture.save_as("song");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規プロジェクトになった");
    fixture.open_dir(&song);
    assert_eq!(fixture.track_count(), 2, "開けた");

    fixture.click_row(0);
    assert_eq!(fixture.track_key_text().as_deref(), Some("A minor"));
    fixture.click_row(1);
    assert_eq!(fixture.track_key_text().as_deref(), Some(NO_KEY));
}

// ---- A6: ツールバーとガイドは曲のキーだけを変える ----

#[test]
fn a6_the_toolbar_and_the_guide_change_only_the_song_key() {
    let mut fixture =
        Fixture::correction_fixture("tk-a6", &[plain(&[Kind::Plain]), plain(&[Kind::Plain])]);
    fixture.show_detail();
    fixture.click_row(1);
    fixture.choose_track_key("Db major");
    let keys = |fixture: &Fixture| [fixture.track_at(0).key, fixture.track_at(1).key];
    let expected = [TrackKey::SameAsSong, own(1, KeyMode::Major)];
    assert_eq!(keys(&fixture), expected);

    fixture.choose_key("C major");
    assert_eq!(
        fixture.session().document().key(),
        Some(key(0, KeyMode::Major)),
        "ツールバー"
    );
    assert_eq!(keys(&fixture), expected, "ツールバー");

    fixture.click_button("ガイド");
    fixture.choose_key_in_guide("D major");
    assert_eq!(
        fixture.session().document().key(),
        Some(key(2, KeyMode::Major)),
        "ガイド"
    );
    assert_eq!(keys(&fixture), expected, "ガイド");

    // 全体の補正の記録のキーが、それぞれのトラックの有効なキー
    fixture.press_step(APPLY);
    let record = fixture.session().document().auto_pitch().map(|record| {
        record
            .tracks
            .iter()
            .map(|(&track, correction)| (track, correction.key))
            .collect::<std::collections::BTreeMap<_, _>>()
    });
    let recorded = [
        (fixture.track_id(0), Some(key(2, KeyMode::Major))),
        (fixture.track_id(1), Some(key(1, KeyMode::Major))),
    ];
    assert_eq!(record, Some(recorded.into_iter().collect()));
}

// ---- Review Focus 1: トランザクションの最中 ----

#[test]
fn choosing_during_a_transaction_is_applied_after_the_commit() {
    let mut fixture = Fixture::cover_vocals("tk-transaction", 1);
    let track = fixture.track_id(0);
    let history = fixture.history();
    assert!(fixture.session_mut().begin_transaction());
    fixture
        .session_mut()
        .update_transaction(Command::SetVolume { track, db: -6.0 });
    fixture.harness.run();

    fixture.choose_track_key("Db major");
    assert_eq!(fixture.track_at(0).key, TrackKey::SameAsSong, "確定前");
    assert_eq!(fixture.history(), history, "確定前");

    fixture.session_mut().commit_transaction();
    fixture.harness.run();
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    assert_eq!(fixture.track_at(0).key, own(1, KeyMode::Major));
    assert_eq!(fixture.history(), history + 2);

    fixture.press("元に戻す");
    assert_eq!(
        fixture.track_at(0).key,
        TrackKey::SameAsSong,
        "1 回目はキー"
    );
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    fixture.press("元に戻す");
    assert_eq!(fixture.track_at(0).volume_db, 0.0, "2 回目は音量");
}

// ---- Review Focus 2: 入力中の欄 ----

#[test]
fn choosing_while_typing_keeps_both_the_text_and_the_key() {
    let mut fixture = Fixture::cover_vocals("tk-typing", 1);
    let history = fixture.history();
    fixture.replace_text("名前", "bc");
    assert_eq!(fixture.track_at(0).name, "cover0", "確定前");

    fixture.choose_track_key("A minor");
    assert_eq!(fixture.track_at(0).name, "bc");
    assert_eq!(fixture.track_at(0).key, own(9, KeyMode::Minor));
    assert_eq!(fixture.history(), history + 2);

    fixture.press("元に戻す");
    assert_eq!(
        fixture.track_at(0).key,
        TrackKey::SameAsSong,
        "1 回目はキー"
    );
    assert_eq!(fixture.track_at(0).name, "bc");
}

// ---- Review Focus 4: 幅と高さ ----

#[test]
fn the_key_select_fits_at_the_default_and_the_narrowest_side_pane_width() {
    let mut fixture = Fixture::cover_vocals("tk-size", 1);
    // 組み立ての処理はウィンドウを高くするため、既定の幅の、決めた高さに戻して確かめる。 高さは、「自動補正」の欄に
    // 細かさとタイミングの強さの行 (f141) が加わった 52 px 分だけ、テストの組み立ての大きさ (1400 × 800) より高くする。
    // 800 px では、選択の下端がインスペクターの見える範囲から外れ、スクロールが要る。 アプリの起動時の大きさ
    // (1280 × 720) では、欄が伸びる前から、選択は見える範囲の下にある。 スライダーの行が高くなった (f189) 分の
    // 16 px (下の 2 つの欄が 12 px、音量とパンの行が 2 px ずつ) も足す。 ツールバーが高くなった (#417) 分の 8 px も足す。
    // 2 つの欄とインスペクターの部品が高くなった (#417) 分の 104 px も足す
    let size = INITIAL_SIZE + vec2(0.0, 180.0);
    fixture.size = size;
    fixture.harness.set_size(size);
    fixture.harness.run();
    let area = fixture.inspector_area();
    let combo = fixture.track_key_rect();
    assert!(
        area.contains_rect(combo),
        "インスペクターの中に全部見える: {combo:?} {area:?}"
    );

    fixture.narrow_side_pane();
    // 幅 200 px では、チェックボックスが高く広くなって「表示」が次の行に折り返すので、その 1 行 (行の高さ 24 px と
    // 行の間 6 px) の分だけ、ウィンドウをさらに高くする
    let size = size + vec2(0.0, 30.0);
    fixture.size = size;
    fixture.harness.set_size(size);
    fixture.harness.run();
    let area = fixture.inspector_area();
    let combo = fixture.track_key_rect();
    assert!(
        area.contains_rect(combo),
        "幅 200 px で領域の中にある: {combo:?} {area:?}"
    );
}

/// 低いウィンドウで「音符」の欄の下に隠れた選択は、押しても一覧を開かない。
#[test]
fn the_key_select_hidden_by_a_low_window_does_not_react() {
    let mut fixture = Fixture::cover_vocals("tk-low", 1);
    let top = fixture.inspector_rect().top();
    let offset = fixture.track_key_rect().top() - top;
    // インスペクターの高さを、選択の上端より 40 px 低くする (選択は「音符」の欄の範囲に入る)
    fixture.fit_side_content_height(offset - 40.0 + NOTE_SECTION_HEIGHT);
    let area = fixture.inspector_area();
    let combo = fixture.track_key_rect();
    assert!(
        combo.top() >= area.bottom(),
        "選択はインスペクターの下に切れている: {combo:?} {area:?}"
    );

    fixture.click_at(combo.center());
    fixture.harness.run_steps(3);
    assert!(fixture.popup_choices().is_empty(), "一覧が開かない");
}
