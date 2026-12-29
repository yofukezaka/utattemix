//! ボーカル編集の縦位置を合わせるきっかけの画面のテスト (feature doc f194 の `## 検証項目` の K1〜K10)。
//!
//! 「動かない」は、縦の表示位置と縦の拡大率の両方が変わらないことを確かめる。 先に `move_view` で拡大して縦に
//! スクロールし、合わせた位置からも音域の端の制限からも離しておく。 「合う」は、音符の音高が音符の領域の中央に
//! あることを確かめる。
//!
//! 一番上の「歌ってみたボーカル」は表示対象の決まりで調べ、行とレーンの番号は表示順から調べる (トラックの並びの順に
//! 頼らない)。

use eframe::egui::Key;
use vox_core::{BufferChoice, Command, Document, FakeOutput, Note, TrackId};
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use super::audio::{read_left, speakers};
use super::other_vocal_overlay::two_covers_with_first_selected;
use super::pitch_centering::saved_song;
use super::project::CONFIRM;
use super::vocal_editor::{RATE, note};
use super::*;
use crate::lower_pane::LowerTab;
use crate::track_list::display_order;
use crate::vocal_editor::vocal_editor_target;

/// 音符がないときに中央に来る音高 (C4)。
const C4: f64 = 6000.0;
/// 一番上のボーカルの音符の音高。
const LOW: f64 = 6400.0;
/// もう一方のボーカル (か、後で読み込むボーカル) の音符の音高。
const HIGH: f64 = 7200.0;

/// 中心 `cents` の音符 1 個。
fn one_note(cents: f64) -> Vec<Note> {
    vec![note(1, 48000, 48000, cents, 1.0)]
}

impl Fixture {
    /// 縦軸の (縦の表示位置, 拡大率)。
    fn view(&self) -> (f64, f64) {
        let axis = self.app().vocal_editor().axis;
        (axis.scroll_px(), axis.px_per_semitone())
    }

    /// 拡大してから縦にスクロールして、合わせた位置から離す。 返すのは離した後の縦軸。
    #[track_caller]
    fn move_view(&mut self) -> (f64, f64) {
        let axis = &mut self.harness.state_mut().vocal_editor_mut().axis;
        if axis.px_per_semitone() == 19.0 {
            axis.zoom_by_notches_at(50.0, -1);
        }
        self.scroll_away();
        self.harness.run();
        let (scroll, px_per_semitone) = self.view();
        assert_eq!(px_per_semitone, 23.75, "拡大率を変えた");
        if let Some(area) = self.app().layout().vocal_editor_area {
            let bottom = 88.0 * px_per_semitone - f64::from(area.height());
            assert!(
                scroll > 0.0 && scroll < bottom,
                "音域の端の制限にかからない位置: {scroll} (下端 {bottom})"
            );
        }
        (scroll, px_per_semitone)
    }

    /// 縦の表示位置と拡大率が `expected` から変わらない。
    #[track_caller]
    fn assert_view(&self, expected: (f64, f64), what: &str) {
        assert_eq!(self.view(), expected, "{what}: 縦軸が動いた");
    }

    fn document(&self) -> Arc<Document> {
        Arc::clone(self.session().document())
    }

    /// 今の表示対象。
    fn target(&self) -> Option<TrackId> {
        vocal_editor_target(self.app().selected_track(), self.session().document())
    }

    /// 一番上の歌ってみたボーカル。
    #[track_caller]
    fn top_vocal(&self) -> TrackId {
        let top = vocal_editor_target(None, self.session().document());
        assert!(top.is_some(), "歌ってみたボーカルがある");
        top.unwrap_or(TrackId(0))
    }

    /// 役割が `role` のトラック (`except` を除く) の 1 つ。
    #[track_caller]
    fn track_of(&self, role: TrackRole, except: Option<TrackId>) -> TrackId {
        let found = self
            .session()
            .document()
            .tracks()
            .iter()
            .find(|track| track.role == role && Some(track.id) != except)
            .map(|track| track.id);
        assert!(found.is_some(), "{role:?} のトラックがある");
        found.unwrap_or(TrackId(0))
    }

    /// トラック `id` の、トラック一覧の行とレーンの上からの番号 (表示順)。
    #[track_caller]
    fn shown_index(&self, id: TrackId) -> usize {
        let index = display_order(self.session().document().tracks())
            .iter()
            .position(|track| track.id == id);
        assert!(index.is_some(), "トラックがある");
        index.unwrap_or(0)
    }

    /// トラック `id` の、ドキュメントでの番号 (`track_at`、`install_analysis_on` の番号)。
    #[track_caller]
    fn document_index(&self, id: TrackId) -> usize {
        let index = self
            .session()
            .document()
            .tracks()
            .iter()
            .position(|track| track.id == id);
        assert!(index.is_some(), "トラックがある");
        index.unwrap_or(0)
    }

    /// トラック `id` の行をクリックして選ぶ。
    #[track_caller]
    pub(super) fn select_row(&mut self, id: TrackId) {
        let index = self.shown_index(id);
        self.click_row(index);
        assert_eq!(self.app().selected_track(), Some(id));
    }

    /// `select_row` の、ジョブか再生が動いている間の版 (落ち着くのを待たない)。
    #[track_caller]
    fn select_row_stepping(&mut self, id: TrackId) {
        let index = self.shown_index(id);
        let list = must(self.app().layout().track_list, "track_list");
        let top = self.app().layout().track_list_row_tops[index];
        let pos = Pos2::new(list.left() + 100.0, top + 29.0);
        self.harness.hover_at(pos);
        self.harness.drag_at(pos);
        self.harness.drop_at(pos);
        self.harness.run_steps(3);
        assert_eq!(self.app().selected_track(), Some(id));
    }

    /// トラック `id` の解析結果を `notes` にする (解析の完了の代わり)。
    fn set_notes(&mut self, id: TrackId, notes: Vec<Note>) {
        let index = self.document_index(id);
        self.install_analysis_on(index, notes, None);
    }

    /// トラック `id` の音符の中心音高。
    fn note_centers(&self, id: TrackId) -> Vec<f64> {
        let index = self.document_index(id);
        self.track_at(index)
            .analysis
            .iter()
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes())
            .map(|note| note.effective_center().0)
            .collect()
    }

    /// トラック `id` を選んで「トラックを削除」し、出力ストリームの開き直しを待つ。
    fn delete_track(&mut self, id: TrackId) {
        self.select_row(id);
        self.track_menu("トラックを削除");
        self.wait_reopen();
    }

    /// 1 秒のカラオケ音源を読み込む。
    fn load_short_karaoke(&mut self) {
        let path = self.tmp.write(
            "karaoke.wav",
            &wav_pcm16(1, RATE, &vec![1000i16; RATE as usize]),
        );
        self.start_load("カラオケ音源", &path);
        self.wait_jobs_and_reopen();
    }

    fn show_mixer(&mut self) {
        self.click_button("ミキサー");
        assert_eq!(self.app().lower_tab(), LowerTab::MixerTab);
    }

    fn show_vocal_editor_tab(&mut self) {
        self.click_button("ボーカル編集");
        assert_eq!(self.app().lower_tab(), LowerTab::VocalEditor);
    }

    /// 音符 1 個 (7200 セント付近) の歌声の WAV を `name` で書き、歌ってみたボーカルとして読み込む。
    fn load_one_note_voice(&mut self, name: &str) {
        let samples = note_sequence(
            48000,
            1.0,
            &[SynthNote {
                start: 0.1,
                end: 0.9,
                cents: HIGH,
            }],
        );
        let path = self.tmp.write(name, &wav_f32(1, 48000, &samples));
        self.load(&path);
    }
}

/// 歌ってみたボーカル 2 本の画面。 返すのは (画面, 一番上のボーカル, もう一方)。 どちらも解析結果はない。
fn two_vocals(label: &str) -> (Fixture, TrackId, TrackId) {
    let mut fixture = Fixture::new(label);
    fixture.load_wav("a.wav", RATE, RATE as usize * 10);
    fixture.load_wav("b.wav", RATE, RATE as usize * 10);
    let top = fixture.top_vocal();
    let other = fixture.track_of(TrackRole::CoverVocal, Some(top));
    (fixture, top, other)
}

/// 歌ってみたボーカル 1 本 (音符は `LOW`。 合わせた後) の画面。 `karaoke` ならカラオケ音源も読み込む。
fn fitted_vocal(label: &str, karaoke: bool) -> (Fixture, TrackId) {
    let mut fixture = Fixture::new(label);
    if karaoke {
        fixture.load_short_karaoke();
    }
    fixture.load_wav("a.wav", RATE, RATE as usize * 10);
    let vocal = fixture.top_vocal();
    fixture.set_notes(vocal, one_note(LOW));
    fixture.assert_centered(LOW, "最初の音符");
    (fixture, vocal)
}

// ---- K1: 切り替え ----

#[test]
fn k1_switching_tracks_keeps_the_position() {
    for (what, notes) in [("音符 0 個", Vec::new()), ("音符 1 個", one_note(HIGH))] {
        let (mut fixture, top, other) = two_vocals("pp-k1");
        fixture.load_short_karaoke();
        let karaoke = fixture.track_of(TrackRole::Karaoke, None);
        fixture.set_notes(other, notes);
        fixture.set_notes(top, one_note(LOW));
        fixture.assert_centered(LOW, what);
        let moved = fixture.move_view();

        fixture.select_row(other);
        assert_eq!(fixture.target(), Some(other));
        fixture.assert_view(moved, &format!("{what}: 一覧の行"));

        fixture.select_row(top);
        fixture.assert_view(moved, &format!("{what}: 一覧の行で戻る"));

        let lane = fixture.lane_pos(300.0, fixture.shown_index(other));
        fixture.click_at(lane);
        assert_eq!(fixture.app().selected_track(), Some(other));
        fixture.assert_view(moved, &format!("{what}: レーンのクリック"));

        fixture.select_row(karaoke);
        assert_eq!(fixture.target(), Some(top));
        fixture.assert_view(moved, &format!("{what}: カラオケ音源の行"));
    }
}

// ---- K2: 削除と元に戻す・やり直す ----

#[test]
fn k2_removing_and_restoring_one_of_two_vocals_keeps_the_position() {
    for (remove_top, shown) in [(true, true), (true, false), (false, true), (false, false)] {
        let what = format!("一番上を消す {remove_top}、表示中 {shown}");
        let (mut fixture, top, other) = two_vocals("pp-k2");
        fixture.set_notes(other, one_note(HIGH));
        fixture.set_notes(top, one_note(LOW));
        let (victim, survivor) = if remove_top {
            (top, other)
        } else {
            (other, top)
        };
        fixture.select_row(if shown { victim } else { survivor });
        let moved = fixture.move_view();

        if shown {
            fixture.track_menu("トラックを削除");
        } else {
            // 表示中でないボーカルを消す画面の操作はないので、削除のコマンドを直接適用する
            assert!(
                fixture
                    .session_mut()
                    .apply(Command::RemoveTrack { track: victim })
            );
            fixture.harness.run();
        }
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 1, "{what}");
        assert_eq!(fixture.target(), Some(survivor), "{what}");
        fixture.assert_view(moved, &format!("{what}: 削除"));

        fixture.edit_menu("元に戻す");
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 2, "{what}");
        fixture.assert_view(moved, &format!("{what}: 元に戻す"));

        fixture.edit_menu("やり直す");
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 1, "{what}");
        fixture.assert_view(moved, &format!("{what}: やり直す"));
    }
}

// ---- K3: 新規・開く ----

#[test]
fn k3_after_a_new_project_the_first_vocal_is_fitted_again() {
    let (mut fixture, _project, _) = saved_song("pp-k3-new", one_note(HIGH));
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    // ボーカルのない間に縦にスクロールしてから読み込む
    fixture.move_view();
    fixture.load_wav("next.wav", RATE, RATE as usize * 10);
    fixture.assert_centered(C4, "音符がなければ C4");
    fixture.move_view();
    let vocal = fixture.top_vocal();
    fixture.set_notes(vocal, one_note(HIGH));
    fixture.assert_centered(HIGH, "その後の最初の音符");
}

#[test]
fn k3_opening_a_project_fits_its_first_vocal() {
    for (what, notes, cents) in [
        ("音符 0 個", Vec::new(), C4),
        ("音符 1 個", one_note(HIGH), HIGH),
    ] {
        let (mut fixture, project, _) = saved_song("pp-k3-open", notes);
        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();
        fixture.load_wav("current.wav", RATE, RATE as usize * 10);
        let vocal = fixture.top_vocal();
        fixture.set_notes(vocal, one_note(LOW));
        fixture.save_as("current");

        fixture.move_view();
        fixture.open_dir(&project);
        fixture.assert_centered(cents, &format!("合わせた後の画面から開く: {what}"));

        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();
        fixture.move_view();
        fixture.open_dir(&project);
        fixture.assert_centered(cents, &format!("ボーカルのない画面から開く: {what}"));
    }
}

#[test]
fn k3_a_project_without_a_vocal_waits_for_the_first_vocal() {
    let mut fixture = Fixture::new("pp-k3-empty");
    fixture.load_short_karaoke();
    let karaoke_only = fixture.save_as("karaoke-only");
    fixture.load_wav("current.wav", RATE, RATE as usize * 10);
    let vocal = fixture.top_vocal();
    fixture.set_notes(vocal, one_note(HIGH));
    fixture.save_as("current");

    fixture.open_dir(&karaoke_only);
    assert_eq!(fixture.track_count(), 1);
    fixture.move_view();
    fixture.load_wav("next.wav", RATE, RATE as usize * 10);
    fixture.assert_centered(C4, "ボーカルが 0 本のプロジェクトを開いてから読み込む");
}

#[test]
fn k3_a_cancelled_or_failed_replacement_changes_nothing() {
    for fitted in [true, false] {
        let what = format!("合わせた後 {fitted}");
        let mut fixture = Fixture::new("pp-k3-cancel");
        fixture.load_wav("a.wav", RATE, RATE as usize * 10);
        let vocal = fixture.top_vocal();
        if fitted {
            fixture.set_notes(vocal, one_note(LOW));
        }
        let moved = fixture.move_view();

        for item in ["新規プロジェクト", "開く…"] {
            fixture.file_item(item);
            assert!(fixture.has_label(CONFIRM), "{what}: {item} の確認");
            fixture.click_button("キャンセル");
            assert!(!fixture.has_label(CONFIRM));
            fixture.assert_view(moved, &format!("{what}: {item} をキャンセル"));
        }

        fixture.save_as("current");
        fixture.assert_view(moved, &format!("{what}: 保存"));
        fixture.dialog.push_folder(None);
        fixture.file_item("開く…");
        fixture.assert_view(moved, &format!("{what}: フォルダの選択をやめる"));

        let empty = fixture.tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        fixture.open_dir(&empty);
        assert_eq!(fixture.error_messages().len(), 1, "{what}: 開くのに失敗");
        assert_eq!(fixture.track_count(), 1);
        fixture.assert_view(moved, &format!("{what}: 開くのに失敗"));

        // 次の音符での動きも変わらない
        if fitted {
            fixture.set_notes(vocal, Vec::new());
        }
        fixture.set_notes(vocal, one_note(HIGH));
        if fitted {
            fixture.assert_view(moved, &format!("{what}: 次の音符"));
        } else {
            fixture.assert_centered(HIGH, &format!("{what}: 次の音符"));
        }
    }
}

// ---- K4: 起動 ----

#[test]
fn k4_the_first_load_after_startup_centers_c4() {
    let mut fixture = Fixture::new("pp-k4");
    assert_eq!(fixture.view(), (0.0, 19.0), "読み込みの前");
    fixture.load_wav("a.wav", RATE, RATE as usize * 10);
    fixture.assert_centered(C4, "読み込みの後");
}

// ---- K5: まだ合わせていない間の、最初の音符 ----

#[test]
fn k5_finishing_the_first_analysis_fits_once() {
    let (mut fixture, gate) = Fixture::with_gate("pp-k5-analyze", false);
    fixture.load_one_note_voice("voice.wav");
    let vocal = fixture.top_vocal();
    fixture.assert_centered(C4, "解析の前");
    fixture.move_view();
    fixture.choose_notes();
    fixture.wait_started(&gate);
    gate.release();
    fixture.wait_jobs_and_reopen();
    let centers = fixture.note_centers(vocal);
    assert_eq!(centers.len(), 1);
    fixture.assert_centered(centers[0], "最初の解析の完了");

    let moved = fixture.move_view();
    fixture.choose_notes();
    fixture.wait_jobs_and_reopen();
    fixture.assert_view(moved, "2 回目の解析の完了");
}

#[test]
fn k5_an_analysis_without_notes_waits_for_the_next_notes() {
    let (mut fixture, gate) = Fixture::with_gate("pp-k5-silent", false);
    let path = fixture
        .tmp
        .write("silent.wav", &wav_f32(1, 48000, &[0.0; 48000]));
    fixture.load(&path);
    let vocal = fixture.top_vocal();
    let moved = fixture.move_view();
    fixture.choose_notes();
    fixture.wait_started(&gate);
    gate.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.note_centers(vocal), Vec::<f64>::new());
    fixture.assert_view(moved, "解析の結果が 0 個");
    fixture.set_notes(vocal, one_note(HIGH));
    fixture.assert_centered(HIGH, "次の音符");
}

#[test]
fn k5_switching_to_an_analyzed_track_fits_once() {
    let (mut fixture, top, other) = two_vocals("pp-k5-switch");
    fixture.set_notes(other, one_note(HIGH));
    let moved = fixture.move_view();
    fixture.assert_view(moved, "表示対象でないトラックの解析");
    fixture.select_row(other);
    fixture.assert_centered(HIGH, "解析済みのトラックへの切り替え");

    let moved = fixture.move_view();
    fixture.select_row(top);
    fixture.assert_view(moved, "2 回目: 音符のないトラックへ");
    fixture.select_row(other);
    fixture.assert_view(moved, "2 回目: 解析済みのトラックへ");
}

#[test]
fn k5_switching_to_a_track_without_notes_waits_for_the_next_notes() {
    let (mut fixture, top, other) = two_vocals("pp-k5-empty");
    let moved = fixture.move_view();
    fixture.select_row(other);
    fixture.assert_view(moved, "切り替え先に音符がない");
    fixture.select_row(top);
    fixture.assert_view(moved, "戻る");
    fixture.set_notes(top, one_note(HIGH));
    fixture.assert_centered(HIGH, "次に音符が表示されたとき");
}

// ---- K6: 合わせた後の解析 ----

#[test]
fn k6_analyses_after_the_first_fit_keep_the_position() {
    let (mut fixture, gate) = Fixture::with_gate("pp-k6", false);
    fixture.load_wav("a.wav", RATE, RATE as usize * 10);
    let first = fixture.top_vocal();
    fixture.load_one_note_voice("b.wav");
    let second = fixture.track_of(TrackRole::CoverVocal, Some(first));
    fixture.load_one_note_voice("c.wav");
    let third = fixture
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.id)
        .find(|id| *id != first && *id != second)
        .expect("3 本目がある");
    fixture.set_notes(first, one_note(LOW));
    fixture.assert_centered(LOW, "最初の音符");

    // 別のトラックを表示している間に解析が終わり、後で切り替える
    fixture.select_row(third);
    let moved = fixture.move_view();
    fixture.choose_notes();
    fixture.wait_started(&gate);
    fixture.select_row_stepping(first);
    gate.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.note_centers(third).len(), 1);
    fixture.assert_view(moved, "別のトラックを表示中の解析の完了");
    fixture.select_row(third);
    fixture.assert_view(moved, "解析の終わったトラックへの切り替え");

    // 解析中のトラックを表示している間に終わる
    fixture.select_row(second);
    fixture.choose_notes();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.note_centers(second).len(), 1);
    fixture.assert_view(moved, "表示中の解析の完了");

    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.note_centers(second).len(), 0);
    fixture.assert_view(moved, "解析を元に戻す");
    fixture.edit_menu("やり直す");
    assert_eq!(fixture.note_centers(second).len(), 1);
    fixture.assert_view(moved, "解析をやり直す (Redo)");
    fixture.choose_notes();
    fixture.wait_jobs_and_reopen();
    fixture.assert_view(moved, "解析のやり直し");
}

// ---- K7: ボーカルが 0 本になる ----

#[derive(Debug, Clone, Copy, PartialEq)]
enum Removal {
    Delete,
    RedoDelete,
    UndoLoad,
}

#[test]
fn k7_removing_the_last_vocal_waits_for_the_next_notes() {
    for removal in [Removal::Delete, Removal::RedoDelete, Removal::UndoLoad] {
        for karaoke in [true, false] {
            let what = format!("{removal:?}、カラオケ音源 {karaoke}");
            let (mut fixture, vocal) = fitted_vocal("pp-k7", karaoke);
            let moved = match removal {
                Removal::Delete => {
                    fixture.select_row(vocal);
                    let moved = fixture.move_view();
                    fixture.track_menu("トラックを削除");
                    moved
                }
                Removal::RedoDelete => {
                    fixture.delete_track(vocal);
                    fixture.edit_menu("元に戻す");
                    fixture.wait_reopen();
                    let moved = fixture.move_view();
                    fixture.edit_menu("やり直す");
                    moved
                }
                Removal::UndoLoad => {
                    let moved = fixture.move_view();
                    fixture.ctrl_z();
                    fixture.assert_view(moved, &format!("{what}: 解析を取り消す"));
                    fixture.ctrl_z();
                    moved
                }
            };
            fixture.wait_reopen();
            assert_eq!(fixture.track_count(), usize::from(karaoke), "{what}");
            fixture.assert_view(moved, &format!("{what}: 0 本になった時点"));

            if removal == Removal::UndoLoad {
                fixture.ctrl_y();
                fixture.wait_reopen();
                fixture.assert_view(moved, &format!("{what}: 読み込みをやり直す"));
                fixture.ctrl_y();
            } else {
                fixture.edit_menu("元に戻す");
            }
            fixture.wait_reopen();
            fixture.assert_centered(LOW, &format!("{what}: 音符が戻る"));
        }
    }
}

#[test]
fn k7_loading_another_vocal_after_the_last_was_removed_fits_its_first_notes() {
    for karaoke in [true, false] {
        let what = format!("カラオケ音源 {karaoke}");
        let (mut fixture, vocal) = fitted_vocal("pp-k7-load", karaoke);
        fixture.select_row(vocal);
        let moved = fixture.move_view();
        fixture.track_menu("トラックを削除");
        fixture.wait_reopen();
        fixture.load_wav("next.wav", RATE, RATE as usize * 10);
        fixture.assert_view(moved, &format!("{what}: 読み込みでは C4 にも合わせない"));
        let next = fixture.top_vocal();
        fixture.set_notes(next, one_note(HIGH));
        fixture.assert_centered(HIGH, &format!("{what}: 音符が出る"));
    }
}

#[test]
fn k7_while_a_vocal_remains_the_next_notes_do_not_refit() {
    let (mut fixture, top, other) = two_vocals("pp-k7-remain");
    fixture.set_notes(top, one_note(LOW));
    fixture.select_row(top);
    let moved = fixture.move_view();
    fixture.track_menu("トラックを削除");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 1);
    fixture.assert_view(moved, "1 本残る");
    fixture.set_notes(other, one_note(HIGH));
    fixture.assert_view(moved, "残った 1 本の音符");
}

#[test]
fn k7_undoing_and_redoing_the_last_load_in_one_frame_counts_as_no_vocal() {
    let (mut fixture, vocal) = fitted_vocal("pp-k7-frame", false);
    // 解析を取り消して、ツールバーの「やり直す」を押せる状態にする。 履歴の最後は読み込みになる
    fixture.ctrl_z();
    assert_eq!(fixture.note_centers(vocal), Vec::<f64>::new());
    let moved = fixture.move_view();
    let redo = fixture.button_rect("やり直す").center();
    // 1 回の描画で、Ctrl+Z (読み込みを取り消す) と「やり直す」(読み込みをやり直す) を行う。 キーの「元に戻す」は
    // 入力の処理の中で行い、ツールバーの「やり直す」は、その描画の入力を処理し終えた後に行う
    fixture.frame_with(vec![
        Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        },
        pointer_moved(redo),
        primary_button(redo, true),
        primary_button(redo, false),
    ]);
    fixture.harness.run();
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.note_centers(vocal), Vec::<f64>::new());
    fixture.assert_view(moved, "その時点では動かない");
    // 解析をやり直して音符が出ると合う
    fixture.ctrl_y();
    fixture.wait_reopen();
    fixture.assert_centered(LOW, "音符が出る");
}

// ---- K8: 半透明の音符のクリック ----

#[test]
fn k8_clicking_an_overlay_before_the_first_fit_keeps_the_position() {
    let (mut fixture, gate) = Fixture::with_gate("pp-k8-before", false);
    fixture.load_one_note_voice("a.wav");
    let top = fixture.top_vocal();
    fixture.load_wav("b.wav", RATE, RATE as usize * 10);
    let other = fixture.track_of(TrackRole::CoverVocal, Some(top));
    fixture.calibrate_default(Some(1000.0));
    fixture.set_notes(other, one_note(5900.0));
    let moved = fixture.move_view();

    let overlay = fixture.first_overlay_center();
    fixture.click_at(overlay);
    assert_eq!(fixture.app().selected_track(), Some(other));
    fixture.assert_view(moved, "半透明の音符のクリック");

    fixture.select_row(top);
    fixture.assert_view(moved, "未解析のトラックへ戻る");
    fixture.choose_notes();
    fixture.wait_started(&gate);
    gate.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.note_centers(top).len(), 1);
    fixture.assert_view(moved, "解析の完了");
}

#[test]
fn k8_clicking_an_overlay_after_the_first_fit_keeps_the_position() {
    let mut fixture = two_covers_with_first_selected("pp-k8-after");
    fixture
        .harness
        .state_mut()
        .vocal_editor_mut()
        .axis
        .zoom_by_notches_at(50.0, -1);
    fixture.harness.run();
    let before = fixture.view();
    let overlay = fixture.first_overlay_center();
    fixture.click_at(overlay);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    fixture.assert_view(before, "半透明の音符のクリック");
}

// ---- K9: 「ミキサー」のタブの間 ----

#[test]
fn k9_opening_a_project_on_the_mixer_tab_fits_on_return() {
    let (mut fixture, project, _) = saved_song("pp-k9-open", one_note(HIGH));
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    let moved = fixture.move_view();
    fixture.show_mixer();
    fixture.open_dir(&project);
    fixture.assert_view(moved, "ミキサーの間");
    fixture.show_vocal_editor_tab();
    fixture.assert_centered(HIGH, "戻した後");
}

#[test]
fn k9_the_first_analysis_on_the_mixer_tab_fits_on_return() {
    let (mut fixture, gate) = Fixture::with_gate("pp-k9-analyze", false);
    fixture.load_one_note_voice("voice.wav");
    let vocal = fixture.top_vocal();
    let moved = fixture.move_view();
    fixture.show_mixer();
    fixture.choose_notes();
    fixture.wait_started(&gate);
    gate.release();
    fixture.wait_jobs_and_reopen();
    let centers = fixture.note_centers(vocal);
    assert_eq!(centers.len(), 1);
    fixture.assert_view(moved, "ミキサーの間");
    fixture.show_vocal_editor_tab();
    fixture.assert_centered(centers[0], "戻した後");
}

#[test]
fn k9_no_vocal_on_the_mixer_tab_then_undo_fits_on_return() {
    let (mut fixture, vocal) = fitted_vocal("pp-k9-undo", false);
    fixture.select_row(vocal);
    let moved = fixture.move_view();
    fixture.show_mixer();
    fixture.track_menu("トラックを削除");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    fixture.edit_menu("元に戻す");
    fixture.wait_reopen();
    fixture.assert_view(moved, "ミキサーの間");
    fixture.show_vocal_editor_tab();
    fixture.assert_centered(LOW, "戻した後");
}

#[test]
fn k9_no_vocal_on_the_mixer_tab_then_a_new_analysis_fits_on_return() {
    let (mut fixture, vocal) = fitted_vocal("pp-k9-load", false);
    fixture.select_row(vocal);
    let moved = fixture.move_view();
    fixture.show_mixer();
    fixture.track_menu("トラックを削除");
    fixture.wait_reopen();
    fixture.load_wav("next.wav", RATE, RATE as usize * 10);
    let next = fixture.top_vocal();
    fixture.set_notes(next, one_note(HIGH));
    fixture.assert_view(moved, "ミキサーの間");
    fixture.show_vocal_editor_tab();
    fixture.assert_centered(HIGH, "戻した後");
}

#[test]
fn k9_changing_the_target_on_the_mixer_tab_keeps_the_position() {
    let (mut fixture, top, other) = two_vocals("pp-k9-target");
    fixture.set_notes(other, one_note(HIGH));
    fixture.set_notes(top, one_note(LOW));
    let moved = fixture.move_view();
    fixture.show_mixer();
    fixture.select_row(other);
    fixture.assert_view(moved, "ミキサーの間");
    fixture.show_vocal_editor_tab();
    fixture.assert_view(moved, "戻した後");
}

// ---- K10: ほかを変えない ----

#[test]
fn k10_switching_and_fitting_change_nothing_else() {
    let (mut fixture, top, other) = two_vocals("pp-k10");
    fixture.set_notes(other, one_note(HIGH));
    // 横の表示位置が変わったら分かるように、拡大して左端から離す
    let pos = fixture.lanes_pos(500.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-4.0, Modifiers::CTRL);
    let viewport = fixture.app().viewport();
    assert!(viewport.start_sec.0 > 0.0, "左端から離れている");
    let document = fixture.document();
    let history = fixture.history();
    let can_undo = fixture.session().can_undo();
    let can_redo = fixture.session().can_redo();
    let dirty = fixture.session().is_dirty();
    let unchanged = |fixture: &Fixture, what: &str| {
        assert_eq!(fixture.app().viewport(), viewport, "{what}: 横の表示位置");
        assert!(
            Arc::ptr_eq(&fixture.document(), &document),
            "{what}: ドキュメント"
        );
        assert_eq!(fixture.history(), history, "{what}: 履歴");
        assert_eq!(fixture.session().can_undo(), can_undo, "{what}");
        assert_eq!(fixture.session().can_redo(), can_redo, "{what}");
        assert_eq!(fixture.session().is_dirty(), dirty, "{what}: 未保存の印");
    };

    fixture.select_row(other);
    fixture.assert_centered(HIGH, "切り替えで合わせる");
    unchanged(&fixture, "合わせる前後");
    let moved = fixture.move_view();
    fixture.select_row(top);
    fixture.select_row(other);
    fixture.assert_view(moved, "切り替えの前後");
    unchanged(&fixture, "切り替えの前後");
}

/// 歌ってみたボーカル 2 本を再生しながら出力を読む。 `switching` なら、途中でトラックを切り替える。
fn play_two_vocals(switching: bool) -> Vec<f32> {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("pp-k10-sound", &fake, None);
    fixture.load_numbered("歌ってみたボーカル");
    fixture.load_numbered("歌ってみたボーカル");
    let top = fixture.top_vocal();
    let other = fixture.track_of(TrackRole::CoverVocal, Some(top));
    fixture.set_notes(other, one_note(HIGH));
    fixture.set_notes(top, one_note(LOW));
    fixture
        .session_mut()
        .set_buffer_size(BufferChoice::DeviceDefault);
    fixture.wait_reopen();
    fixture.select_row(top);
    fixture.press("再生");
    let mut output = Vec::new();
    for round in 0..10 {
        output.extend(read_left(&fake, 4800));
        if switching && round == 3 {
            fixture.select_row_stepping(other);
        }
        if switching && round == 6 {
            fixture.select_row_stepping(top);
        }
        fixture.harness.step();
    }
    output
}

#[test]
fn k10_switching_tracks_does_not_change_the_sound() {
    let still = play_two_vocals(false);
    let switched = play_two_vocals(true);
    assert_eq!(still.len(), 48000);
    assert!(still.iter().any(|sample| *sample != 0.0), "音が出ている");
    assert_eq!(still, switched);
}
