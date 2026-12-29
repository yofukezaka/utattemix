//! 「再リンク」のボタンが消えても出ても、「詳細」の音量とパンのスライダーの枠を残す (feature doc
//! `docs/superpowers/specs/2026-12-29-f216-relink-keeps-slider-frame.md` の検証項目 R1〜R3)。
//!
//! ボタンは参照切れのトラックだけに出て、音量とパンの前に置かれる。 再リンクのジョブは `ScriptFs` で読み取りの前に止め、
//! 止まっている間にスライダーを押して枠を付ける。 期待値は literal で書く。

use std::sync::Arc;

use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_testkit::wav_f32;

use super::note_selection::ids;
use super::project::make_project;
use super::slider_focus::{LEFT, NONE, RIGHT, Which, key_event};
use super::timing_drag::{span, timed, timing_of, voiced};
use super::*;

/// 再リンクに使うボタンの名前。
const RELINK: &str = "再リンク";

/// 対象のスライダーと、0 から → を 1 回押した値と、続けて ← を 2 回押した値。
const STEPS: [(Which, f64, f64); 2] = [(Which::Volume, 0.5, -0.5), (Which::Pan, 0.05, -0.05)];

/// 48000 Hz、モノラル、10 秒の無音の WAV。
fn silent_10s_wav() -> Vec<u8> {
    wav_f32(1, 48_000, &vec![0.0; 480_000])
}

/// 10 秒の無音の歌ってみたボーカル 1 本のプロジェクトを作って、音源を消してから開き、「詳細」を出して行を選ぶ。
fn missing_scene(label: &str, fs: &Arc<ScriptFs>) -> Fixture {
    let mut fixture = Fixture::with_fs(label, Arc::clone(fs));
    let source = fixture.tmp.write("cover.wav", &silent_10s_wav());
    let project = make_project(fixture.tmp.path(), "one", &[&source], &[]);
    std::fs::remove_file(&source).unwrap();
    fixture.open_dir(&project);
    fixture.show_detail_with_room();
    fixture.click_row(0);
    fixture
}

impl Fixture {
    /// `bytes` を `copy.wav` に書いて「再リンク」で選び、その読み取りの前でジョブを止める。
    fn start_relink_stopped(&mut self, fs: &ScriptFs, bytes: &[u8]) -> Arc<StopHandle> {
        let copy = self.tmp.write("copy.wav", bytes);
        let stop = self.guard(fs.stop(Op::OpenRead, "copy.wav"));
        self.dialog.push(Some(copy));
        self.click_button(RELINK);
        stop.wait_arrived();
        self.harness.run();
        stop
    }

    /// つまみを押して枠を付ける。 押す位置で値が 0 から動かないこと (0 への吸い付き) も確かめる。
    #[track_caller]
    fn frame_at_zero(&mut self, which: Which) {
        self.click_knob(which);
        assert_eq!(
            self.slider_value(which),
            0.0,
            "{which:?}: 前提: 押しても 0 のまま"
        );
        self.assert_frame_on(which, "押した後");
    }

    /// ポインターを使わずに、「詳細」に出すトラックを替える。
    fn show_track(&mut self, index: usize) {
        let id = self.track_id(index);
        self.harness.state_mut().select_track_for_test(id);
        self.harness.run();
    }
}

// ---- R1: 再リンクが成功した後 ----

#[test]
fn r1_the_frame_stays_after_a_relink_succeeds() {
    for (which, right, left_twice) in STEPS {
        let fs = ScriptFs::new();
        let mut fixture = missing_scene("f216-r1", &fs);
        fixture.install_analysis(vec![timed(1, 1000, 1300)], Some(voiced(&[(1000, 1300)])));
        fixture.select_notes_of(0, &[1]);
        let stop = fixture.start_relink_stopped(&fs, &silent_10s_wav());
        assert!(fixture.has_button(RELINK), "{which:?}: 前提: ボタンがある");
        fixture.frame_at_zero(which);
        assert_eq!(
            fixture.selected_note_ids(),
            ids(&[1]),
            "{which:?}: 前提: 音符を選んでいる"
        );
        assert_eq!(timing_of(&fixture, 1), None, "{which:?}: 前提: 音符の位置");

        stop.release();
        fixture.wait_jobs();
        assert!(!fixture.has_button(RELINK), "{which:?}: ボタンが消える");
        fixture.assert_frame_on(which, "再リンクの後");

        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.slider_value(which), right, "{which:?}: →");
        fixture.send_key(NONE, LEFT);
        fixture.send_key(NONE, LEFT);
        assert_eq!(fixture.slider_value(which), left_twice, "{which:?}: ← 2 回");
        assert_eq!(timing_of(&fixture, 1), None, "{which:?}: 音符は動かない");

        // 対照: 枠を外すと、この場面の → は音符を動かす
        fixture.click_at(fixture.blank_pos());
        fixture.assert_no_frame("枠を外した後");
        fixture.send_key(NONE, RIGHT);
        assert_eq!(
            timing_of(&fixture, 1),
            span(1010, 300),
            "{which:?}: 対照: 音符が動く"
        );
    }
}

#[test]
fn the_arrows_keep_moving_the_volume_in_the_frames_around_a_relink_end() {
    let fs = ScriptFs::new();
    let mut fixture = missing_scene("f216-around", &fs);
    let stop = fixture.start_relink_stopped(&fs, &silent_10s_wav());
    fixture.frame_at_zero(Which::Volume);
    stop.release();

    // 終わりを反映する描画がどれになっても、その描画と次の描画に押下が届くように、毎回の描画に押下を入れる
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut finished = false;
    loop {
        fixture.frame_with(vec![key_event(NONE, RIGHT)]);
        assert_eq!(fixture.slider_value(Which::Volume), 0.5, "→ の描画");
        fixture.frame_with(vec![key_event(NONE, LEFT)]);
        assert_eq!(fixture.slider_value(Which::Volume), 0.0, "← の描画");
        if finished {
            break;
        }
        finished = !fixture.session().has_running_jobs();
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    fixture.harness.run();
    assert!(!fixture.has_button(RELINK), "ボタンが消える");
    fixture.assert_frame_on(Which::Volume, "再リンクの後");
}

// ---- R2: ボタンが出るとき、再リンクの失敗と取りやめ ----

#[test]
fn r2_the_frame_stays_when_the_source_goes_missing() {
    for (which, right, _) in STEPS {
        // 同じプロジェクトを、音源があるうちに開いた画面と、音源を消してから開いた画面
        let mut present = Fixture::new("f216-r2-present");
        let source = present.tmp.write("cover.wav", &silent_10s_wav());
        let project = make_project(present.tmp.path(), "one", &[&source], &[]);
        present.open_dir(&project);
        present.show_detail_with_room();
        present.click_row(0);
        std::fs::remove_file(&source).unwrap();
        let mut missing = Fixture::new("f216-r2-missing");
        missing.open_dir(&project);
        assert_eq!(missing.missing_rows(), [0], "前提: 開き直すと参照切れ");

        assert!(!present.has_button(RELINK), "{which:?}: 前提: ボタンがない");
        present.frame_at_zero(which);
        std::mem::swap(
            present.harness.state_mut().session_mut(),
            missing.harness.state_mut().session_mut(),
        );
        present.harness.run();
        assert!(present.has_button(RELINK), "{which:?}: ボタンが出る");
        present.assert_frame_on(which, "参照切れになった後");
        present.send_key(NONE, RIGHT);
        assert_eq!(present.slider_value(which), right, "{which:?}: →");

        // 片付けは、それぞれの一時フォルダのセッションに戻してから
        std::mem::swap(
            present.harness.state_mut().session_mut(),
            missing.harness.state_mut().session_mut(),
        );
    }
}

/// 失敗させる方法。
#[derive(Debug, Clone, Copy)]
enum RelinkFailure {
    /// 内容の違うファイルを選ぶ。
    OtherContent,
    /// 読み取りが I/O エラーになる。
    Unreadable,
}

#[test]
fn r2_the_frame_stays_when_a_relink_fails() {
    for failure in [RelinkFailure::OtherContent, RelinkFailure::Unreadable] {
        for (which, right, _) in STEPS {
            let what = format!("{which:?} {failure:?}");
            let fs = ScriptFs::new();
            let mut fixture = missing_scene("f216-r2-fail", &fs);
            fixture.frame_at_zero(which);
            let mut bytes = silent_10s_wav();
            let message = match failure {
                RelinkFailure::OtherContent => {
                    let last = bytes.len() - 4;
                    bytes[last..].copy_from_slice(&0.5f32.to_le_bytes());
                    "選んだファイルは元の音源と内容が異なるため、再リンクできません。元の音源と同じファイルを選んでください。"
                        .to_string()
                }
                RelinkFailure::Unreadable => {
                    fs.fail(
                        Op::OpenRead,
                        "copy.wav",
                        io::ErrorKind::PermissionDenied,
                        u64::MAX,
                    );
                    format!(
                        "「{}」を読み込めなかったため、再リンクできません。ファイルを読み取れるかを確かめてください。",
                        fixture.tmp.path().join("copy.wav").display()
                    )
                }
            };
            let copy = fixture.tmp.write("copy.wav", &bytes);
            fixture.dialog.push(Some(copy));
            // ポインターで押すと、その押しで枠が外れるので、ポインターを使わずに押す
            fixture.press_button_without_pointer(RELINK);
            fixture.wait_jobs();

            assert_eq!(fixture.error_messages(), [message], "{what}: エラーの文");
            assert!(fixture.has_button(RELINK), "{what}: ボタンが残る");
            fixture.assert_frame_on(which, &what);
            fixture.send_key(NONE, RIGHT);
            assert_eq!(fixture.slider_value(which), right, "{what}: →");
        }
    }
}

#[test]
fn r2_the_frame_stays_when_a_canceled_relink_ends() {
    for (which, right, _) in STEPS {
        let fs = ScriptFs::new();
        let mut fixture = missing_scene("f216-r2-cancel", &fs);
        let stop = fixture.start_relink_stopped(&fs, &silent_10s_wav());

        // 「キャンセル」をマウスで押すと、枠は外れる (今の決まり)
        fixture.frame_at_zero(which);
        fixture.click_button("キャンセル");
        fixture.assert_no_frame("「キャンセル」を押した後");

        fixture.frame_at_zero(which);
        assert!(
            fixture.session().has_running_jobs(),
            "{which:?}: 前提: 取りやめたジョブは終わっていない"
        );
        stop.release();
        fixture.wait_jobs();
        assert_eq!(fixture.missing_rows(), [0], "{which:?}: 取りやめた");
        assert!(fixture.has_button(RELINK), "{which:?}: ボタンが残る");
        fixture.assert_frame_on(which, "取りやめたジョブが終わった後");
        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.slider_value(which), right, "{which:?}: →");
    }
}

// ---- R3: 別のトラックでは枠が外れる ----

/// 参照切れのトラック 2 本 (0 と 1) と、そうでないトラック 2 本 (2 と 3) のプロジェクトで、「詳細」に出すトラックを
/// `from` から `to` に変えると、音量とパンの枠が外れる。
#[track_caller]
fn assert_showing_another_track_removes_the_frame(from: usize, to: usize) {
    let is_missing = |index: usize| index < 2;
    for (which, ..) in STEPS {
        let what = format!("{which:?} {from} → {to}");
        let mut fixture = Fixture::new("f216-r3");
        let sources: Vec<PathBuf> = [("a", 0.25), ("b", 0.5), ("c", 0.75), ("d", 0.125)]
            .into_iter()
            .map(|(name, sample)| {
                let bytes = wav_f32(1, 48_000, &[sample]);
                fixture.tmp.write(&format!("{name}.wav"), &bytes)
            })
            .collect();
        let paths: Vec<&Path> = sources.iter().map(PathBuf::as_path).collect();
        let project = make_project(fixture.tmp.path(), "four", &paths, &[]);
        std::fs::remove_file(&sources[0]).unwrap();
        std::fs::remove_file(&sources[1]).unwrap();
        fixture.open_dir(&project);
        assert_eq!(fixture.missing_rows(), [0, 1], "{what}: 前提: 参照切れ");
        fixture.show_detail_with_room();

        fixture.show_track(from);
        fixture.frame_at_zero(which);
        assert_eq!(
            fixture.has_button(RELINK),
            is_missing(from),
            "{what}: 前提: 切り替え前のボタン"
        );
        fixture.show_track(to);
        assert_eq!(
            fixture.has_button(RELINK),
            is_missing(to),
            "{what}: 切り替え後のボタン"
        );
        fixture.assert_no_frame(&what);
        fixture.send_key(NONE, RIGHT);
        for index in 0..4 {
            let track = fixture.track_at(index);
            assert_eq!(track.volume_db, 0.0, "{what}: トラック {index} の音量");
            assert_eq!(track.pan, 0.0, "{what}: トラック {index} のパン");
        }
    }
}

#[test]
fn r3_showing_another_track_removes_the_frame_from_missing_to_present() {
    assert_showing_another_track_removes_the_frame(0, 2);
}

#[test]
fn r3_showing_another_track_removes_the_frame_from_present_to_missing() {
    assert_showing_another_track_removes_the_frame(2, 0);
}

#[test]
fn r3_showing_another_track_removes_the_frame_between_two_missing_tracks() {
    assert_showing_another_track_removes_the_frame(0, 1);
}

#[test]
fn r3_showing_another_track_removes_the_frame_between_two_present_tracks() {
    assert_showing_another_track_removes_the_frame(2, 3);
}

// ---- 入力欄と、スクロールする「詳細」 ----

#[test]
fn the_volume_field_keeps_its_text_when_a_relink_ends() {
    let fs = ScriptFs::new();
    let mut fixture = missing_scene("f216-field", &fs);
    let stop = fixture.start_relink_stopped(&fs, &silent_10s_wav());
    fixture.replace_text("音量", "-3");
    assert_eq!(fixture.field_value("音量"), "-3", "前提: 入力中の文字");
    assert_eq!(fixture.track_at(0).volume_db, 0.0, "前提: 確定前");

    stop.release();
    fixture.wait_jobs();
    assert!(!fixture.has_button(RELINK), "ボタンが消える");
    assert!(
        fixture.field("音量").accesskit_node().is_focused(),
        "入力欄のフォーカスが残る"
    );
    assert_eq!(fixture.field_value("音量"), "-3", "入力中の文字が残る");
    fixture.press_enter();
    assert_eq!(fixture.track_at(0).volume_db, -3.0, "Enter で確定する");
}

#[test]
fn the_frame_stays_when_the_rows_move_up_in_a_scrolled_inspector() {
    // 音量のスライダーの上の端を「詳細」の上の端から `offset` px 下にしてから再リンクする。 ボタンが消えると行が上へ
    // ずれ、30 px なら一部が見えたままで枠が残り、10 px なら全部が隠れて今の決まりで枠が外れる
    for (offset, keeps) in [(30.0, true), (10.0, false)] {
        let what = format!("{offset} px");
        let fs = ScriptFs::new();
        let mut fixture = missing_scene("f216-scroll", &fs);
        // 「詳細」がスクロールする高さにする
        fixture.raise_window(-300.0);
        let stop = fixture.start_relink_stopped(&fs, &silent_10s_wav());
        let top = fixture.inspector_rect().top();
        fixture.scroll_inspector(fixture.slider_rect(Which::Volume).top() - top - offset);
        let before = fixture.slider_rect(Which::Volume);
        assert!(
            (before.top() - top - offset).abs() < 0.6,
            "{what}: 前提: スクロールする: {before:?} の上の端は {top} の {offset} px 下"
        );
        fixture.frame_at_zero(Which::Volume);

        stop.release();
        fixture.wait_jobs();
        assert!(!fixture.has_button(RELINK), "{what}: ボタンが消える");
        let after = fixture.slider_rect(Which::Volume);
        assert!(after.top() < top, "{what}: 前提: 行が上へずれる: {after:?}");
        assert_eq!(
            after.bottom() > top,
            keeps,
            "{what}: 前提: 見えている部分の有無: {after:?} 上の端 {top}"
        );
        if keeps {
            fixture.assert_frame_on(Which::Volume, "一部が見えている");
            fixture.send_key(NONE, RIGHT);
            assert_eq!(fixture.slider_value(Which::Volume), 0.5, "{what}: →");
        } else {
            fixture.assert_no_frame("全部が隠れた");
            fixture.send_key(NONE, RIGHT);
            assert_eq!(fixture.slider_value(Which::Volume), 0.0, "{what}: →");
        }
    }
}
