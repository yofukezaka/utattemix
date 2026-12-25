//! ウィンドウへのファイルのドロップで読み込むテスト。 f079 の検証項目 P1〜P4
//! (feature doc `docs/superpowers/specs/2026-12-15-f079-drop-to-load.md`)。
//!
//! 期待値は「トラックの「歌ってみたボーカルを読み込む…」で同じファイルを同じ順に 1 つずつ読み込んだときと同じ」。
//! 比べる相手は、別の `Fixture` でメニューから読み込んだ結果 (`LoadSnapshot`)。 テストの音源は、テストの中で作る
//! (`docs/test-audio.md`)。 ドロップは `RawInput::dropped_files` に積む。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::project::CONFIRM;
use egui::{DroppedFile, Pos2};
use vox_core::{SourceHash, TrackRole};

use vox_testkit::wav_pcm16;

use super::*;

/// `RawInput::dropped_files` に積むファイル (パスだけを持つ)。
#[derive(Debug)]
struct FakeDropped {
    path: PathBuf,
}

impl DroppedFile for FakeDropped {
    fn path(&self) -> &Path {
        &self.path
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.path).map_err(|error| error.to_string())
    }
}

/// 読み込みの結果として比べる値。
#[derive(Debug, PartialEq)]
struct LoadSnapshot {
    /// (名前, 役割, ソース) を、トラックの並びの順に。
    tracks: Vec<(String, TrackRole, SourceHash)>,
    history: usize,
    errors: Vec<String>,
}

impl Fixture {
    /// `paths` を、並びの順にウィンドウへドロップする (1 フレーム進める)。 `pointer` があれば、そこにポインターを置いておく。
    pub(super) fn drop_files(&mut self, paths: &[&Path], pointer: Option<Pos2>) {
        if let Some(pos) = pointer {
            self.harness.hover_at(pos);
        }
        for path in paths {
            self.harness
                .input_mut()
                .dropped_files
                .push(Arc::new(FakeDropped {
                    path: path.to_path_buf(),
                }));
        }
        self.harness.step();
    }

    fn load_snapshot(&self) -> LoadSnapshot {
        let tracks = self.session().document().tracks().to_vec();
        LoadSnapshot {
            tracks: tracks
                .iter()
                .map(|track| (track.name.clone(), track.role, track.source))
                .collect(),
            history: self.session().history_len(),
            errors: self.error_messages(),
        }
    }

    /// 開いたファイル選択の答えが使われずに残っている数。
    fn unused_dialog_answers(&self) -> usize {
        self.dialog.answers.lock().unwrap().len()
    }

    /// ジョブを始めた回数が `count` 以上になるまで描画する。
    pub(super) fn wait_jobs_started(&mut self, count: usize) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.stops.lock().unwrap().len() < count {
            self.harness.step();
            assert!(Instant::now() < deadline, "ジョブが {count} 回始まらない");
            std::thread::yield_now();
        }
    }

    /// 偽のファイルを `name` で書く (止まる偽のデコーダーは内容を読まないため、ファイルごとに内容を変えるだけでよい)。
    pub(super) fn write_dummy(&self, name: &str) -> PathBuf {
        self.tmp.write(name, name.as_bytes())
    }
}

/// `files` (名前, 内容) を一時フォルダに書き、メニューから 1 つずつ読み込んだ結果。
fn loaded_by_menu(label: &str, files: &[(&str, Vec<u8>)]) -> LoadSnapshot {
    let mut fixture = Fixture::new(label);
    for (name, bytes) in files {
        let path = fixture.tmp.write(name, bytes);
        fixture.start_load("歌ってみたボーカル", &path);
        fixture.wait_jobs_and_reopen();
    }
    fixture.load_snapshot()
}

/// `files` を一時フォルダに書き、1 度にドロップした結果。
fn loaded_by_drop(label: &str, files: &[(&str, Vec<u8>)]) -> LoadSnapshot {
    let mut fixture = Fixture::new(label);
    let paths: Vec<PathBuf> = files
        .iter()
        .map(|(name, bytes)| fixture.tmp.write(name, bytes))
        .collect();
    let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    fixture.drop_files(&refs, None);
    fixture.wait_jobs_and_reopen();
    fixture.load_snapshot()
}

/// 長さの違う WAV。 `seconds` 秒の無音 (8000 Hz)。
fn silent(seconds: u32) -> Vec<u8> {
    silent_wav(seconds, &[])
}

// ---- P1: 1 つのファイルのドロップ ----

#[test]
fn p1_a_dropped_wav_loads_like_the_menu_and_opens_no_dialog() {
    let expected = loaded_by_menu("drop-p1-menu", &[("a.wav", l1_wav())]);
    assert_eq!(expected.tracks.len(), 1);
    assert_eq!(expected.tracks[0].1, TrackRole::CoverVocal);

    let mut fixture = Fixture::new("drop-p1");
    let path = fixture.tmp.write("a.wav", &l1_wav());
    // ドロップがファイル選択を開くなら、この答えが使われる
    fixture
        .dialog
        .push(Some(fixture.tmp.write("other.wav", &l1_wav())));
    fixture.drop_files(&[&path], None);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.load_snapshot(), expected);
    assert_eq!(fixture.unused_dialog_answers(), 1);
}

#[test]
fn p1_the_pointer_position_does_not_matter() {
    let expected = loaded_by_menu("drop-p1-pos-menu", &[("a.wav", l1_wav())]);
    for place in ["track_list", "vocal_editor", "side_pane"] {
        let mut fixture = Fixture::new(&format!("drop-p1-pos-{place}"));
        let path = fixture.tmp.write("a.wav", &l1_wav());
        let layout = fixture.app().layout();
        let rect = match place {
            "track_list" => layout.track_list,
            "vocal_editor" => layout.vocal_editor_area,
            _ => layout.side_pane,
        };
        let pointer = must(rect, place).center();
        fixture.drop_files(&[&path], Some(pointer));
        fixture.wait_jobs_and_reopen();
        assert_eq!(fixture.load_snapshot(), expected, "{place}");
    }
}

// ---- P2: 複数のファイル ----

/// 長さの違う 2 つのファイルをドロップした結果が、メニューから 1 つずつ読み込んだ結果と等しい。 並びの順が守られることの
/// 保証は、先頭のジョブを止めて次が始まらないことを見る `p2_the_next_file_starts_only_after_the_previous_job_finished` が担う
/// (このテストの順は、実際の読み込みの速さに依る)。
#[test]
fn p2_two_files_of_different_lengths_load_like_the_menu() {
    let files = [("long.wav", silent(20)), ("short.wav", l1_wav())];
    let expected = loaded_by_menu("drop-p2-menu", &files);
    assert_eq!(expected.tracks.len(), 2);
    assert_eq!(expected.tracks[0].0, "long");

    assert_eq!(loaded_by_drop("drop-p2", &files), expected);
}

#[test]
fn p2_the_next_file_starts_only_after_the_previous_job_finished() {
    let mut fixture = Fixture::stopping("drop-p2-serial");
    let a = fixture.write_dummy("a.wav");
    let b = fixture.write_dummy("b.wav");
    fixture.drop_files(&[&a, &b], None);
    fixture.wait_jobs_started(1);
    fixture.stop(0).wait_arrived();
    // a が止まっている間、b は始まらない
    fixture.harness.run();
    assert_eq!(fixture.stops.lock().unwrap().len(), 1);
    assert_eq!(fixture.session().jobs().len(), 1);

    fixture.stop(0).release();
    fixture.wait_jobs_started(2);
    fixture.stop(1).wait_arrived();
    fixture.stop(1).release();
    fixture.wait_jobs_and_reopen();
    let names: Vec<String> = fixture
        .load_snapshot()
        .tracks
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(names, ["a", "b"]);
}

#[test]
fn p2_a_file_that_cannot_be_read_in_the_middle_does_not_stop_the_rest() {
    let files = [
        ("a.wav", l1_wav()),
        ("broken.wav", b"not audio".to_vec()),
        ("c.wav", wav_pcm16(1, 44100, &[0, 100, -100, 0])),
    ];
    let expected = loaded_by_menu("drop-p2-broken-menu", &files);
    assert_eq!(expected.tracks.len(), 2);
    assert_eq!(expected.errors, [E1_MESSAGE]);
    assert_eq!(expected.tracks[0].0, "a");
    assert_eq!(expected.tracks[1].0, "c");

    assert_eq!(loaded_by_drop("drop-p2-broken", &files), expected);
}

#[test]
fn p2_files_dropped_while_loading_go_behind_the_queue() {
    let mut fixture = Fixture::stopping("drop-p2-more");
    let a = fixture.write_dummy("a.wav");
    let b = fixture.write_dummy("b.wav");
    let c = fixture.write_dummy("c.wav");
    fixture.drop_files(&[&a, &b], None);
    fixture.wait_jobs_started(1);
    fixture.stop(0).wait_arrived();
    fixture.drop_files(&[&c], None);
    fixture.harness.run();
    assert_eq!(fixture.stops.lock().unwrap().len(), 1);

    for index in 0..3 {
        // 先頭のジョブが止まったことは、上で確かめた
        if index > 0 {
            fixture.wait_jobs_started(index + 1);
            fixture.stop(index).wait_arrived();
        }
        fixture.stop(index).release();
        // このジョブの完了を反映してから、次を始める
        let deadline = Instant::now() + WAIT_LIMIT;
        while fixture.session().history_len() <= index {
            fixture.harness.step();
            assert!(Instant::now() < deadline, "ジョブが終わらない");
        }
    }
    fixture.wait_jobs_and_reopen();
    let names: Vec<String> = fixture
        .load_snapshot()
        .tracks
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(names, ["a", "b", "c"]);
}

#[test]
fn p2_a_menu_load_while_dropped_files_load_starts_at_once() {
    let mut fixture = Fixture::stopping("drop-p2-menu-mid");
    let a = fixture.write_dummy("a.wav");
    let b = fixture.write_dummy("b.wav");
    let menu = fixture.write_dummy("menu.wav");
    fixture.drop_files(&[&a, &b], None);
    fixture.wait_jobs_started(1);
    fixture.stop(0).wait_arrived();

    fixture.start_load("歌ってみたボーカル", &menu);
    // メニューの読み込みは、待ち行列の b を待たずにすぐ始まる
    fixture.wait_jobs_started(2);
    fixture.stop(1).wait_arrived();
    assert_eq!(fixture.session().jobs().len(), 2);

    fixture.stop(0).release();
    fixture.stop(1).release();
    fixture.wait_jobs_started(3);
    fixture.stop(2).wait_arrived();
    fixture.stop(2).release();
    fixture.wait_jobs_and_reopen();
    let mut names: Vec<String> = fixture
        .load_snapshot()
        .tracks
        .into_iter()
        .map(|t| t.0)
        .collect();
    names.sort();
    assert_eq!(names, ["a", "b", "menu"]);
}

#[test]
fn p2_an_empty_drop_does_nothing() {
    let mut fixture = Fixture::new("drop-p2-empty");
    fixture.drop_files(&[], None);
    fixture.harness.run();
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.load_snapshot().tracks.len(), 0);
    assert!(fixture.error_messages().is_empty());
}

// ---- P3: 読み込めないファイルと、ほかの形式 ----

#[test]
fn p3_unsupported_and_broken_files_show_the_same_errors_as_the_menu() {
    let files = [
        ("notes.txt", b"hello".to_vec()),
        ("broken.wav", b"not audio".to_vec()),
        ("broken.flac", b"fLaC but not".to_vec()),
    ];
    let expected = loaded_by_menu("drop-p3-menu", &files);
    assert_eq!(expected.tracks.len(), 0);
    assert_eq!(expected.errors.len(), 3, "{:?}", expected.errors);
    assert_eq!(expected.errors[1], E1_MESSAGE);

    assert_eq!(loaded_by_drop("drop-p3", &files), expected);
}

#[test]
fn p3_other_audio_extensions_reach_the_loader_like_wav() {
    // FLAC・MP3・OGG は、テストでは作れない。 どんな拡張子でも読み込みの処理 (ここでは何でも読める偽のデコーダー) に渡ることを確かめる
    let mut fixture = Fixture::with_config("drop-p3-ext", |config, _| {
        config.decoder = Arc::new(HalfwayDecoder);
    });
    let paths: Vec<PathBuf> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| fixture.tmp.write(name, name.as_bytes()))
        .collect();
    let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    fixture.drop_files(&refs, None);
    fixture.wait_jobs_and_reopen();
    let names: Vec<String> = fixture
        .load_snapshot()
        .tracks
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(names, ["a", "b", "c", "d"]);
    assert!(fixture.error_messages().is_empty());
}

// ---- P4: 閉じる処理の最中とモーダルの間 ----

#[test]
fn p4_a_drop_while_the_confirm_dialog_is_open_is_discarded() {
    let mut fixture = Fixture::new("drop-p4-confirm");
    fixture.load(&fixture.tmp.write("a.wav", &l1_wav()));
    let before = fixture.load_snapshot();
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));

    let dropped = fixture.tmp.write("b.wav", &l1_wav());
    fixture.drop_files(&[&dropped], None);
    fixture.harness.run();
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.load_snapshot(), before);

    // 確認のダイアログを閉じても、捨てたファイルは読み込まれない
    fixture.click_button("キャンセル");
    fixture.harness.run();
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.load_snapshot(), before);
}

#[test]
fn p4_a_drop_in_the_frame_the_window_closes_is_discarded() {
    let mut fixture = Fixture::new("drop-p4-closing");
    let dropped = fixture.tmp.write("a.wav", &l1_wav());
    // 未保存の変更がないので、閉じる要求はそのまま通る
    fixture.push_close();
    fixture.drop_files(&[&dropped], None);
    fixture.harness.run();
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.error_messages().is_empty());
}

#[test]
fn p4_a_modal_dialog_pauses_the_queue_and_it_resumes_in_order_when_cancelled() {
    let mut fixture = Fixture::stopping("drop-p4-queue");
    // 未保存の変更を作る (トラックを 1 つ読み込む)
    let first = fixture.write_dummy("first.wav");
    fixture.start_load("歌ってみたボーカル", &first);
    fixture.wait_jobs_started(1);
    fixture.stop(0).wait_arrived();
    fixture.stop(0).release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);

    let a = fixture.write_dummy("a.wav");
    let b = fixture.write_dummy("b.wav");
    let c = fixture.write_dummy("c.wav");
    fixture.drop_files(&[&a, &b], None);
    fixture.wait_jobs_started(2);
    fixture.stop(1).wait_arrived();
    // a が止まっている間に、確認のダイアログが開く。 その間のドロップ (c) は捨てる
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));
    fixture.drop_files(&[&c], None);
    fixture.stop(1).release();
    fixture.wait_jobs_and_reopen();
    // a は終わったが、確認のダイアログの間は、待っている b を始めない
    fixture.harness.run();
    assert_eq!(fixture.stops.lock().unwrap().len(), 2);
    let names: Vec<String> = fixture
        .load_snapshot()
        .tracks
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(names, ["first", "a"]);

    // 「キャンセル」で確認のダイアログを閉じると、b の読み込みが続く (c は読み込まれない)
    fixture.click_button("キャンセル");
    fixture.wait_jobs_started(3);
    fixture.stop(2).wait_arrived();
    fixture.stop(2).release();
    fixture.wait_jobs_and_reopen();
    let names: Vec<String> = fixture
        .load_snapshot()
        .tracks
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(names, ["first", "a", "b"]);
    assert_eq!(fixture.stops.lock().unwrap().len(), 3);
}

// ---- 読み直しと差し替え ----

#[test]
fn p2_logic_only_frames_do_not_read_the_same_drop_again() {
    // 最小化中などで `InputState::raw` が替わらない描画なしの処理 (`logic_pass` だけ) を、ドロップの後に続けて呼ぶ
    let mut fixture = Fixture::with_config("drop-logic-only", |config, _| {
        config.decoder = Arc::new(HalfwayDecoder);
    });
    let a = fixture.write_dummy("a.wav");
    let b = fixture.write_dummy("b.wav");
    fixture.drop_files(&[&a, &b], None);
    let ctx = fixture.harness.ctx.clone();
    for _ in 0..2 {
        fixture.harness.state_mut().logic_pass(&ctx, None);
    }
    fixture.wait_jobs_and_reopen();
    let names: Vec<String> = fixture
        .load_snapshot()
        .tracks
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(names, ["a", "b"]);
}

#[test]
fn p2_replacing_the_document_discards_the_rest_of_the_queue() {
    let mut fixture = Fixture::stopping("drop-replace");
    let a = fixture.write_dummy("a.wav");
    let b = fixture.write_dummy("b.wav");
    let c = fixture.write_dummy("c.wav");
    fixture.drop_files(&[&a, &b, &c], None);
    fixture.wait_jobs_started(1);
    fixture.stop(0).wait_arrived();
    // ドキュメントは変わっていないので、確認なしで新しいプロジェクトになる (a の読み込みはキャンセルされる)
    fixture.file_item("新規プロジェクト");
    assert!(!fixture.has_label(CONFIRM));
    fixture.stop(0).release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while fixture.session().has_running_jobs() && fixture.stops.lock().unwrap().len() < 2 {
        fixture.harness.step();
        assert!(Instant::now() < deadline, "ジョブが終わらない");
    }
    fixture.harness.run();
    // a がなくなった後に、b を始めない
    assert_eq!(fixture.stops.lock().unwrap().len(), 1);
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.track_count(), 0);
}
