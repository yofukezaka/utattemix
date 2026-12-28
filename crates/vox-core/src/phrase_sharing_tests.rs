//! `Session` が同じ中身のフレーズをまとめる経路のテスト (feature doc f095 の S1・S2・S4〜S6・S8〜S10)。
//!
//! `render_playback_tests` の `Rig` (3 つのフレーズ A・B・C、各 2 音符の歌ってみたボーカル) を使う子モジュール。 音符の識別子は
//! 1〜6 (A が 1・2、B が 3・4、C が 5・6)、解析値は `CORRECTION_BASES`。 「まとめない場合」は、同じ操作を
//! `set_phrase_sharing_for_test(false)` にした別のセッションで行った結果とする。 期待値は literal で、中身が同じか
//! 1 つだけ違うかの両側を確かめる。

use crate::PitchStrength;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use vox_io::autosave_files::RealAutosaveFs;

use super::{
    Command, Phrase, Rig, SourceHash, TempDir, TrackRole, ViewSettings, VocalAnalysis, WAIT_LIMIT,
    builds_during, correction_frames, phrases_with, with_correction_base,
};
use crate::autosave::AutosaveSession;
use crate::autosave_tests::PID;
use crate::clock::Clock;
use crate::test_doubles::clock::FakeClock;
use crate::{AnalysisHash, Cents, Document, FrameOffset, NoteId, SessionEvent, TrackId};

// ---- 治具 ----

/// ピッチマークを入れない `Rig` (レンダリングのジョブが出ない)。 まとめるかどうかを `sharing` で決め、解析結果のある版にする。
fn plain_rig(tmp: &TempDir, sharing: bool) -> Rig {
    let mut rig = Rig::with_frames(tmp, correction_frames());
    rig.loaded.session.set_phrase_sharing_for_test(sharing);
    rig.show(phrases_with(with_correction_base));
    rig
}

/// ピッチマークを入れた `Rig` (補正した音符のフレーズをレンダリングする)。
fn rendering_rig(tmp: &TempDir, sharing: bool) -> Rig {
    let mut rig = Rig::with_frames(tmp, correction_frames());
    rig.loaded.session.set_phrase_sharing_for_test(sharing);
    rig.insert_marks();
    rig.show(phrases_with(with_correction_base));
    rig
}

fn phrases_of(doc: &Document) -> Vec<Arc<Phrase>> {
    doc.tracks()[0]
        .analysis
        .as_ref()
        .expect("解析結果がある")
        .phrases
        .clone()
}

fn current_phrases(rig: &Rig) -> Vec<Arc<Phrase>> {
    phrases_of(rig.loaded.session.document())
}

fn track(rig: &Rig) -> TrackId {
    rig.loaded.track
}

#[track_caller]
fn assert_shared(left: &[Arc<Phrase>], right: &[Arc<Phrase>], what: &str) {
    assert_eq!(left.len(), right.len(), "{what}: フレーズの数");
    for (index, (left, right)) in left.iter().zip(right).enumerate() {
        assert!(Arc::ptr_eq(left, right), "{what}: フレーズ {index} は共有");
    }
}

/// どのフレーズも `Arc` を共有せず、中身も違う (値が違うことの確認)。
#[track_caller]
fn assert_different(left: &[Arc<Phrase>], right: &[Arc<Phrase>], what: &str) {
    assert_eq!(left.len(), right.len(), "{what}: フレーズの数");
    for (index, (left, right)) in left.iter().zip(right).enumerate() {
        assert!(
            !Arc::ptr_eq(left, right),
            "{what}: フレーズ {index} は共有しない"
        );
        assert!(
            !left.same_bits(right),
            "{what}: フレーズ {index} は中身が違う"
        );
    }
}

/// `Arc` は共有しないが、中身はビット単位で同じ。
#[track_caller]
fn assert_equal_but_not_shared(left: &[Arc<Phrase>], right: &[Arc<Phrase>], what: &str) {
    assert_eq!(left.len(), right.len(), "{what}: フレーズの数");
    for (index, (left, right)) in left.iter().zip(right).enumerate() {
        assert!(
            !Arc::ptr_eq(left, right),
            "{what}: フレーズ {index} は共有しない"
        );
        assert!(
            left.same_bits(right),
            "{what}: フレーズ {index} は中身が同じ"
        );
    }
}

fn apply(rig: &mut Rig, command: Command) {
    assert!(rig.loaded.session.apply(command.clone()), "{command:?}");
}

fn set_center(rig: &mut Rig, note: u64, cents: f64) -> Command {
    Command::SetNoteCenters {
        track: track(rig),
        centers: vec![(NoteId(note), Cents(cents))],
    }
}

/// トランザクションで音符 `note` の中心音高を `values` の順に当てて確定する。
fn drag_centers(rig: &mut Rig, note: u64, values: &[f64]) {
    assert!(rig.loaded.session.begin_transaction());
    for value in values {
        let command = set_center(rig, note, *value);
        rig.loaded.session.update_transaction(command);
    }
    assert!(rig.loaded.session.commit_transaction());
}

fn hashes(rig: &Rig) -> usize {
    rig.loaded.session.phrase_hashes_for_test()
}

/// 保存が終わるまで `poll` を重ね、保存先のフォルダを返す。
fn save(rig: &mut Rig, tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path().join(name);
    let started = rig.loaded.session.save_project(
        dir,
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false,
    );
    assert!(started, "保存を始められる");
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig.loaded.session.is_saving() {
        rig.poll();
        assert!(Instant::now() < deadline, "保存が終わらない");
        std::thread::yield_now();
    }
    rig.poll();
    let saved = tmp.path().join(format!("{name}.voxproj"));
    assert!(
        rig.events
            .iter()
            .any(|event| matches!(event, SessionEvent::ProjectSaved { path } if *path == saved)),
        "保存できた: {:?}",
        rig.events
    );
    rig.events.clear();
    saved
}

/// 保存したプロジェクトの `project.json` (一時フォルダのパスを `<tmp>` に置き換えたもの) と、`history.bin` のバイト列。
/// 一時フォルダのパス (音源のパスとして `project.json` に入る) だけが、セッションごとに違う。
fn saved_files(tmp: &TempDir, saved: &Path) -> (String, Vec<u8>) {
    let quoted = serde_json::to_string(&tmp.path().to_string_lossy()).unwrap();
    let escaped = &quoted[1..quoted.len() - 1];
    let project = String::from_utf8(std::fs::read(saved.join("project.json")).unwrap())
        .unwrap()
        .replace(escaped, "<tmp>");
    assert!(project.contains("<tmp>"), "前提: 音源のパスが入っている");
    (project, std::fs::read(saved.join("history.bin")).unwrap())
}

/// プロジェクトを開いて、差し替えが終わるまで待つ。
fn open(rig: &mut Rig, dir: &Path) {
    assert!(rig.loaded.session.open_project(dir.to_path_buf()).is_some());
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig.loaded.session.is_opening() {
        rig.poll();
        assert!(Instant::now() < deadline, "開くジョブが終わらない");
        std::thread::yield_now();
    }
    rig.poll();
    rig.loaded.session.wait_audio_idle();
    assert!(
        rig.events
            .iter()
            .any(|event| matches!(event, SessionEvent::ProjectOpened { .. })),
        "開けた: {:?}",
        rig.events
    );
    rig.events.clear();
}

/// 保存したプロジェクト `saved` を、残った自動保存のセッションとして復旧する。
fn recover(rig: &mut Rig, tmp: &TempDir, saved: &Path) {
    let root = tmp.path().join("autosave");
    let folder = root.join("1000-42");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["project.json", "history.bin"] {
        std::fs::copy(saved.join(name), folder.join(name)).unwrap();
    }
    if saved.join("analysis").is_dir() {
        std::fs::create_dir_all(folder.join("analysis")).unwrap();
        for entry in std::fs::read_dir(saved.join("analysis")).unwrap() {
            let name = entry.unwrap().file_name();
            std::fs::copy(
                saved.join("analysis").join(&name),
                folder.join("analysis").join(&name),
            )
            .unwrap();
        }
    }
    std::fs::write(folder.join("session.lock"), b"").unwrap();
    let session_json = serde_json::json!({
        "project_path": saved.to_string_lossy(),
        "saved_at": 1000,
    });
    std::fs::write(
        folder.join("session.json"),
        serde_json::to_vec(&session_json).unwrap(),
    )
    .unwrap();

    let clock = FakeClock::new(0);
    let mut autosave = AutosaveSession::start(
        root,
        Arc::clone(&clock) as Arc<dyn Clock>,
        Arc::new(RealAutosaveFs),
        PID,
    );
    let leftovers = autosave.scan_leftovers();
    assert_eq!(leftovers.len(), 1, "残ったセッション: {leftovers:?}");
    rig.loaded.session.attach_autosave(autosave);
    assert!(rig.loaded.session.recover(&leftovers[0]).is_some());
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        rig.poll();
        let session = &rig.loaded.session;
        if !(session.is_opening()
            || session.recovery_in_progress()
            || session.leftover_cleanup_running()
            || session.autosave_in_flight())
        {
            break;
        }
        assert!(Instant::now() < deadline, "復旧が終わらない");
        std::thread::yield_now();
    }
    rig.loaded.session.wait_audio_idle();
    rig.events.clear();
}

/// 履歴を作り直す 3 つの経路 (開く・復旧は、保存したプロジェクトを使う)。
#[derive(Clone, Copy, Debug)]
enum Rebuild {
    Open,
    Recover,
}

fn rebuild(rig: &mut Rig, tmp: &TempDir, how: Rebuild, saved: &Path) {
    match how {
        Rebuild::Open => open(rig, saved),
        Rebuild::Recover => recover(rig, tmp, saved),
    }
}

/// 歌ってみたボーカルのトラック 1 つに `phrases` を持たせた、トラックのない文書から作った版。
fn doc_with_phrases(frames: AnalysisHash, phrases: Vec<Arc<Phrase>>) -> Document {
    Document::new()
        .with_track_added(TrackRole::CoverVocal, SourceHash([1; 32]), "t1".to_string())
        .with_track_analysis(
            TrackId(1),
            Some(VocalAnalysis {
                frames,
                phrases,
                next_note_id: NoteId(100),
            }),
        )
        .expect("トラックがある")
}

/// 今の版のトラックのフレーズを `phrases` に替えた版。
fn doc_replacing_phrases(rig: &Rig, phrases: Vec<Arc<Phrase>>) -> Document {
    rig.loaded
        .session
        .document()
        .with_track_analysis(
            track(rig),
            Some(VocalAnalysis {
                frames: rig.analysis,
                phrases,
                next_note_id: NoteId(100),
            }),
        )
        .expect("トラックがある")
}

// ---- S1: apply_now の経路 ----

#[test]
fn s1_apply_now_shares_the_phrases_of_an_equal_earlier_version() {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, true);
    let base = current_phrases(&rig);

    // 補正をかけてから取り消すと、取り消しの版のフレーズが補正の前の版のフレーズと共有される
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    let corrected = current_phrases(&rig);
    assert_different(&corrected, &base, "補正の版と補正の前の版");
    apply(&mut rig, Command::ClearPitchCorrection);
    let cleared = current_phrases(&rig);
    assert_shared(&cleared, &base, "取り消しの版と補正の前の版");

    // もう一度同じ補正量でかけると、1 回目の補正の版のフレーズと共有される
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    let again = current_phrases(&rig);
    assert_shared(&again, &corrected, "2 回目の補正の版と 1 回目の補正の版");

    // 補正量を変えると値が違うので、どの版とも共有しない
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(0.5),
            timings: Vec::new(),
        },
    );
    let half = current_phrases(&rig);
    assert_different(&half, &corrected, "補正量 0.5 の版と補正量 1.0 の版");
    assert_different(&half, &base, "補正量 0.5 の版と補正の前の版");
}

/// 再生に知らせる版は、まとめた後の版。 `poll` を挟むと再生が履歴の版で計画を作り直して誤りが隠れるので、
/// まとめる版を当ててから次の変更までの間に `poll` を挟まない。
#[test]
fn apply_now_notifies_playback_of_the_shared_version() {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = rendering_rig(&tmp, true);
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    let corrected = current_phrases(&rig);
    rig.wait_jobs_finished();
    apply(&mut rig, Command::ClearPitchCorrection);
    rig.wait_jobs_finished();

    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    assert_shared(
        &current_phrases(&rig),
        &corrected,
        "2 回目の補正の版と 1 回目の補正の版",
    );

    // 再生の計画がまとめた後の版を持っていれば、音量の変更でキーを作らない
    let volume = Command::SetVolume {
        track: track(&rig),
        db: -3.0,
    };
    assert_eq!(builds_during(&mut rig, |rig| apply(rig, volume)), 0);

    // 前提: 使い回さない計画なら、音量の変更でも 3 つのフレーズのキーをすべて作る
    rig.loaded.session.set_key_reuse_for_test(false);
    let volume = Command::SetVolume {
        track: track(&rig),
        db: -6.0,
    };
    assert_eq!(builds_during(&mut rig, |rig| apply(rig, volume)), 3);
}

// ---- S1: commit_transaction の経路 ----

#[test]
fn s1_commit_transaction_shares_the_phrase_of_an_equal_earlier_version() {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, true);
    let command = set_center(&mut rig, 3, 5_800.0);
    apply(&mut rig, command);
    let first = current_phrases(&rig);

    // 音符 3 を別の値にして確定すると、変わったフレーズ B だけが新しくなる
    drag_centers(&mut rig, 3, &[5_900.0]);
    let moved = current_phrases(&rig);
    assert!(Arc::ptr_eq(&moved[0], &first[0]) && Arc::ptr_eq(&moved[2], &first[2]));
    assert!(!moved[1].same_bits(&first[1]), "フレーズ B は値が違う");

    // 元の値に戻して確定すると、最初の版のフレーズと共有される
    drag_centers(&mut rig, 3, &[5_950.0, 5_800.0]);
    let restored = current_phrases(&rig);
    assert_shared(&restored, &first, "元の値に戻した版と最初の版");

    // 1 だけ違う値で確定すると、共有しない
    drag_centers(&mut rig, 3, &[5_801.0]);
    let near = current_phrases(&rig);
    assert!(!Arc::ptr_eq(&near[1], &first[1]));
    assert!(!near[1].same_bits(&first[1]), "値が 1 セント違う");
}

// ---- S2: 確定のときに調べる数 ----

#[test]
fn s2_apply_now_hashes_only_the_phrases_it_created() {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, true);

    // フレーズ B だけが変わる: 1 つ
    let before = hashes(&rig);
    let command = set_center(&mut rig, 3, 5_800.0);
    apply(&mut rig, command);
    assert_eq!(hashes(&rig) - before, 1, "1 フレーズだけ変えた");

    // フレーズがどれも変わらないコマンド (トラックの音量): 0
    let before = hashes(&rig);
    let volume = Command::SetVolume {
        track: track(&rig),
        db: -3.0,
    };
    apply(&mut rig, volume);
    assert_eq!(hashes(&rig) - before, 0, "引き継いだフレーズは求めない");

    // 3 つのフレーズがすべて変わる: 3 つ
    let before = hashes(&rig);
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    assert_eq!(hashes(&rig) - before, 3, "3 フレーズを変えた");
}

// ---- S5: 仮の版の更新ではまとめない ----

#[test]
fn s5_drafts_are_not_shared_until_commit() {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, true);
    let command = set_center(&mut rig, 3, 5_800.0);
    apply(&mut rig, command);
    let target = current_phrases(&rig);
    let command = set_center(&mut rig, 3, 5_900.0);
    apply(&mut rig, command);

    let before = hashes(&rig);
    assert!(rig.loaded.session.begin_transaction());
    // 仮の版が、履歴の版と同じ中身になっても、`Arc` は別
    let command = set_center(&mut rig, 3, 5_800.0);
    rig.loaded.session.update_transaction(command);
    let draft = phrases_of(rig.loaded.session.document());
    assert_equal_but_not_shared(&draft[1..2], &target[1..2], "update_transaction");
    assert_eq!(
        hashes(&rig),
        before,
        "update_transaction はハッシュを求めない"
    );

    let command = set_center(&mut rig, 3, 5_800.0);
    rig.loaded.session.update_transaction_from_base(command);
    rig.loaded.session.revert_transaction_draft();
    let command = set_center(&mut rig, 3, 5_800.0);
    rig.loaded.session.update_transaction_from_base(command);
    let draft = phrases_of(rig.loaded.session.document());
    assert_equal_but_not_shared(
        &draft[1..2],
        &target[1..2],
        "update_transaction_from_base・revert_transaction_draft",
    );
    assert_eq!(hashes(&rig), before, "仮の版の更新はハッシュを求めない");

    // 確定すると共有される。 調べるのは新しいフレーズ B の 1 つだけ
    assert!(rig.loaded.session.commit_transaction());
    assert_shared(&current_phrases(&rig), &target, "確定の後");
    assert_eq!(hashes(&rig) - before, 1, "確定で新しいフレーズだけを調べる");
}

// ---- S6: 保存して開いた履歴を相手にする ----

fn s6_shares_with_the_phrases_of_the_reopened_history(how: Rebuild) {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, true);
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    let corrected_before_saving = current_phrases(&rig);
    apply(&mut rig, Command::ClearPitchCorrection);
    // 履歴の版は、空 (0)・トラックの追加 (1)・解析結果 (2)・補正 (3)・取り消し (4)
    assert_eq!(rig.loaded.session.history_parts().0.len(), 5);
    let saved = save(&mut rig, &tmp, "song");

    rebuild(&mut rig, &tmp, how, &saved);
    let (versions, position) = rig.loaded.session.history_parts();
    assert_eq!((versions.len(), position), (5, 4), "{how:?}");
    let opened_corrected = phrases_of(&versions[3]);
    assert_equal_but_not_shared(
        &opened_corrected,
        &corrected_before_saving,
        "開いた履歴のフレーズは、保存の前のフレーズと別の Arc",
    );

    // 開いた履歴にある中身 (補正量 1.0) に戻す編集は、開いた履歴のフレーズと共有する
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    assert_shared(&current_phrases(&rig), &opened_corrected, "補正量 1.0");
    assert!(!Arc::ptr_eq(
        &current_phrases(&rig)[0],
        &corrected_before_saving[0]
    ));

    // 開いた履歴にない中身 (補正量 0.5) は共有しない
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(0.5),
            timings: Vec::new(),
        },
    );
    assert_different(
        &current_phrases(&rig),
        &opened_corrected,
        "補正量 0.5 の版と開いた履歴の補正の版",
    );
}

#[test]
fn s6_open_shares_with_the_phrases_of_the_reopened_history() {
    s6_shares_with_the_phrases_of_the_reopened_history(Rebuild::Open);
}

#[test]
fn s6_recover_shares_with_the_phrases_of_the_reopened_history() {
    s6_shares_with_the_phrases_of_the_reopened_history(Rebuild::Recover);
}

// ---- S8: 履歴を作り直したら前の履歴を相手にしない ----

/// 前の履歴だけにあるフレーズ `old` と同じ中身の版を、履歴を作り直した後に積んでも、`old` と共有しない。
/// 作り直した後の履歴の中では、共有する。
#[track_caller]
fn assert_old_history_is_not_a_partner(rig: &mut Rig, old: &[Arc<Phrase>], what: &str) {
    let frames = rig.analysis;
    let fresh = phrases_with(with_correction_base);
    rig.loaded
        .session
        .push_version_for_test(doc_with_phrases(frames, fresh.clone()));
    let pushed = current_phrases(rig);
    assert_equal_but_not_shared(&pushed, old, what);
    assert_shared(
        &pushed,
        &fresh,
        &format!("{what}: 積んだ版は積んだフレーズ"),
    );

    // 作り直した後の履歴の中では、同じ中身は共有する
    let again = phrases_with(with_correction_base);
    rig.loaded
        .session
        .push_version_for_test(doc_with_phrases(frames, again));
    assert_shared(
        &current_phrases(rig),
        &fresh,
        &format!("{what}: 作り直した後の履歴の中"),
    );
}

#[test]
fn s8_new_project_does_not_share_with_the_previous_history() {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, true);
    let old = current_phrases(&rig);
    assert!(rig.loaded.session.new_project());
    assert_old_history_is_not_a_partner(&mut rig, &old, "新規");
}

fn s8_rebuilt_history_does_not_share_with_the_previous_history(how: Rebuild) {
    let tmp = TempDir::new("phrase-sharing");
    // 解析結果のない版を保存してから、フレーズのある履歴にする
    let mut rig = Rig::with_frames(&tmp, correction_frames());
    rig.loaded.session.set_phrase_sharing_for_test(true);
    let saved = save(&mut rig, &tmp, "without-phrases");
    rig.show(phrases_with(with_correction_base));
    let old = current_phrases(&rig);
    // フレーズのある履歴のまま、保存したプロジェクトを開く (復旧する)
    rebuild(&mut rig, &tmp, how, &saved);
    assert!(rig.loaded.session.document().tracks()[0].analysis.is_none());
    assert_old_history_is_not_a_partner(&mut rig, &old, &format!("{how:?}"));
}

#[test]
fn s8_open_does_not_share_with_the_previous_history() {
    s8_rebuilt_history_does_not_share_with_the_previous_history(Rebuild::Open);
}

#[test]
fn s8_recover_does_not_share_with_the_previous_history() {
    s8_rebuilt_history_does_not_share_with_the_previous_history(Rebuild::Recover);
}

// ---- 切り替え: まとめない場合 ----

#[test]
fn switching_sharing_off_keeps_every_phrase_apart_even_after_the_history_is_rebuilt() {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, false);
    let base = current_phrases(&rig);
    apply(
        &mut rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    apply(&mut rig, Command::ClearPitchCorrection);
    assert_equal_but_not_shared(&current_phrases(&rig), &base, "切り替えた後の取り消し");
    assert_eq!(hashes(&rig), 0, "まとめない場合はハッシュを求めない");

    // 履歴を作り直しても、まとめない (保存は、作り直す前の履歴でする)
    let saved = save(&mut rig, &tmp, "off");
    let frames = rig.analysis;
    let pushed_pair = |rig: &mut Rig, what: &str| {
        rig.loaded
            .session
            .push_version_for_test(doc_with_phrases(frames, phrases_with(with_correction_base)));
        let first = current_phrases(rig);
        rig.loaded
            .session
            .push_version_for_test(doc_with_phrases(frames, phrases_with(with_correction_base)));
        assert_equal_but_not_shared(&current_phrases(rig), &first, what);
    };
    let document = (**rig.loaded.session.document()).clone();
    rig.loaded.session.reset_for_test(document);
    pushed_pair(&mut rig, "reset_for_test の後");
    assert!(rig.loaded.session.new_project());
    pushed_pair(&mut rig, "新規の後");
    open(&mut rig, &saved);
    pushed_pair(&mut rig, "開いた後");
    recover(&mut rig, &tmp, &saved);
    pushed_pair(&mut rig, "復旧の後");
    assert_eq!(hashes(&rig), 0, "まとめない場合はハッシュを求めない");
}

// ---- S4: -0.0 と 0.0 ----

/// 音符 1 つの項目 (`gain_db.base`) だけが `gain` のフレーズ A に替えた版。
fn with_gain_in_phrase_a(rig: &Rig, gain: f64) -> Document {
    let mut phrases = phrases_with(with_correction_base);
    let mut notes = phrases[0].notes().to_vec();
    notes[0].gain_db.base = gain;
    phrases[0] = Arc::new(Phrase::new(notes).expect("順に並んだ音符"));
    doc_replacing_phrases(rig, phrases)
}

/// `0.0` の版と `-0.0` の版を積んだ履歴のフレーズと、保存したファイル。
struct NegativeZeroRun {
    positive: Vec<Arc<Phrase>>,
    negative: Vec<Arc<Phrase>>,
    project: String,
    history: Vec<u8>,
}

/// 版の列 (`0.0` の版、`-0.0` の版) を積んだ `Rig` を保存する。
fn negative_zero_history(sharing: bool) -> NegativeZeroRun {
    let tmp = TempDir::new("phrase-sharing");
    let mut rig = plain_rig(&tmp, sharing);
    let positive = with_gain_in_phrase_a(&rig, 0.0);
    rig.loaded.session.push_version_for_test(positive);
    let positive = current_phrases(&rig);
    let negative = with_gain_in_phrase_a(&rig, -0.0);
    rig.loaded.session.push_version_for_test(negative);
    let negative = current_phrases(&rig);
    let saved = save(&mut rig, &tmp, "negative-zero");
    let (project, history) = saved_files(&tmp, &saved);
    NegativeZeroRun {
        positive,
        negative,
        project,
        history,
    }
}

#[test]
fn s4_negative_zero_is_not_shared_and_the_saved_bytes_do_not_change() {
    let shared = negative_zero_history(true);
    let (positive, negative) = (&shared.positive, &shared.negative);
    // `==` では同じだが、ビット単位では違うので共有しない。 変わらないフレーズ B・C は共有する
    assert_eq!(positive[0], negative[0], "前提: `==` では同じ");
    assert!(!Arc::ptr_eq(&positive[0], &negative[0]));
    assert!(!positive[0].same_bits(&negative[0]));
    assert!(Arc::ptr_eq(&positive[1], &negative[1]));
    assert!(Arc::ptr_eq(&positive[2], &negative[2]));

    // 保存したバイト列は、まとめない場合と同じ。 `-0.0` は別の文字で書かれて残る
    let unshared = negative_zero_history(false);
    assert_eq!(shared.project, unshared.project, "project.json");
    assert!(shared.history == unshared.history, "history.bin");
    assert!(
        shared.history.windows(4).any(|window| window == b"-0.0"),
        "history.bin に -0.0 が残る"
    );
}

// ---- S9・S10: まとめない場合と、値・再生・保存が同じ ----

/// 操作の列の途中の、表示と再生に使う版と、そのときの再生の出力 (左右のサンプルの `to_bits`)。
struct Step {
    document: Document,
    left: Vec<u32>,
    right: Vec<u32>,
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// 表示と再生に使う版と、先頭から再生した出力を記録する。
fn record(rig: &mut Rig, steps: &mut Vec<Step>) {
    let document = (**rig.loaded.session.document()).clone();
    let output = rig.loaded.play_from_the_start(100, 0);
    steps.push(Step {
        document,
        left: bits(&output.left),
        right: bits(&output.right),
    });
}

/// 補正・取り消し・音符の編集 (`apply_now` とドラッグの確定)・開始位置のドラッグ・Undo/Redo を混ぜた操作の列。
/// 確定の直後 (ジョブが終わっているのを確かめた後、確定してすぐ) と、その次の編集の後の出力も記録する。
fn run_sequence(rig: &mut Rig, sharing: bool) -> Vec<Step> {
    let mut steps = Vec::new();
    let drag_track = track(rig);
    // 補正をかける・取り消す・もう一度かける
    apply(
        rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    rig.wait_jobs_finished();
    record(rig, &mut steps);
    apply(rig, Command::ClearPitchCorrection);
    rig.wait_jobs_finished();
    record(rig, &mut steps);
    apply(
        rig,
        Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
    );
    rig.wait_jobs_finished();
    record(rig, &mut steps);

    // 音符 3 の中心音高のドラッグ。 確定の直後に記録し、次の編集 (音符 1) の後にも記録する
    assert!(rig.loaded.session.begin_transaction());
    for value in [5_900.0, 5_950.0] {
        let command = set_center(rig, 3, value);
        rig.loaded.session.update_transaction(command);
        rig.wait_jobs_finished();
    }
    assert!(rig.loaded.session.commit_transaction());
    record(rig, &mut steps);
    let dragged = current_phrases(rig);

    // 音符 3 を別の値にして確定し、さらに履歴にすでにある値 (5950) に戻して確定する。 まとめる場合は、確定でフレーズ B が
    // 仮の版の `Arc` から履歴の `Arc` に置き換わる。 確定の直後と、その次の編集の後の出力を記録する
    drag_centers(rig, 3, &[6_000.0]);
    rig.wait_jobs_finished();
    assert!(rig.loaded.session.begin_transaction());
    let command = set_center(rig, 3, 5_950.0);
    rig.loaded.session.update_transaction(command);
    rig.wait_jobs_finished();
    let draft = phrases_of(rig.loaded.session.document());
    assert!(
        draft[1].same_bits(&dragged[1]),
        "前提: 仮の版は、履歴にある中身に戻った"
    );
    assert!(
        !Arc::ptr_eq(&draft[1], &dragged[1]),
        "前提: 仮の版は別の Arc"
    );
    assert!(rig.loaded.session.commit_transaction());
    let committed = current_phrases(rig);
    assert_eq!(
        Arc::ptr_eq(&committed[1], &dragged[1]),
        sharing,
        "確定で履歴のフレーズに置き換わるのは、まとめる場合だけ"
    );
    assert_eq!(
        Arc::ptr_eq(&committed[1], &draft[1]),
        !sharing,
        "確定で仮の版のフレーズのままなのは、まとめない場合だけ"
    );
    record(rig, &mut steps);
    let command = set_center(rig, 1, 5_800.0);
    apply(rig, command);
    rig.wait_jobs_finished();
    record(rig, &mut steps);

    // 開始位置のドラッグ
    assert!(rig.loaded.session.begin_transaction());
    for samples in [480, 960] {
        rig.loaded.session.update_transaction(Command::SetOffset {
            track: drag_track,
            samples: FrameOffset(samples),
        });
    }
    rig.wait_jobs_finished();
    assert!(rig.loaded.session.commit_transaction());
    record(rig, &mut steps);

    // Undo を 3 回、Redo を 2 回、Undo を 1 回してから別の編集で Redo の側を捨てる
    for undo in [true, true, true, false, false, true] {
        let moved = if undo {
            rig.loaded.session.undo()
        } else {
            rig.loaded.session.redo()
        };
        assert!(moved);
        rig.wait_jobs_finished();
        record(rig, &mut steps);
    }
    let command = set_center(rig, 5, 5_650.0);
    apply(rig, command);
    rig.wait_jobs_finished();
    record(rig, &mut steps);
    steps
}

/// 2 つの文書のすべてのフレーズが、ビット単位で同じ。
#[track_caller]
fn assert_documents_same_bits(left: &Document, right: &Document, what: &str) {
    assert_eq!(left, right, "{what}: `==`");
    assert_eq!(
        left.tracks().len(),
        right.tracks().len(),
        "{what}: トラックの数"
    );
    for (left, right) in left.tracks().iter().zip(right.tracks()) {
        let (Some(left), Some(right)) = (&left.analysis, &right.analysis) else {
            assert!(left.analysis.is_none() && right.analysis.is_none());
            continue;
        };
        assert_eq!(
            left.phrases.len(),
            right.phrases.len(),
            "{what}: フレーズの数"
        );
        for (index, (left, right)) in left.phrases.iter().zip(&right.phrases).enumerate() {
            assert!(left.same_bits(right), "{what}: フレーズ {index}");
        }
    }
}

#[track_caller]
fn assert_same_history(on: &Rig, off: &Rig) {
    let (on_versions, on_position) = on.loaded.session.history_parts();
    let (off_versions, off_position) = off.loaded.session.history_parts();
    assert_eq!(on_position, off_position, "現在の版の位置");
    assert_eq!(on_versions.len(), off_versions.len(), "版の数");
    for (index, (on, off)) in on_versions.iter().zip(&off_versions).enumerate() {
        assert_documents_same_bits(on, off, &format!("履歴の版 {index}"));
    }
}

/// 同じ操作の列を、まとめる場合とまとめない場合で行った 2 つの `Rig`。 `(まとめる, まとめない)`。
fn run_both(tmp_on: &TempDir, tmp_off: &TempDir) -> ((Rig, Vec<Step>), (Rig, Vec<Step>)) {
    let mut on = rendering_rig(tmp_on, true);
    let on_steps = run_sequence(&mut on, true);
    let mut off = rendering_rig(tmp_off, false);
    let off_steps = run_sequence(&mut off, false);
    ((on, on_steps), (off, off_steps))
}

#[test]
fn s9_versions_and_playback_equal_the_unshared_run() {
    let tmp_on = TempDir::new("phrase-sharing-on");
    let tmp_off = TempDir::new("phrase-sharing-off");
    let ((on, on_steps), (off, off_steps)) = run_both(&tmp_on, &tmp_off);

    assert_eq!(on_steps.len(), off_steps.len(), "記録の数");
    for (index, (on, off)) in on_steps.iter().zip(&off_steps).enumerate() {
        assert_documents_same_bits(&on.document, &off.document, &format!("手順 {index} の版"));
        assert!(on.left == off.left, "手順 {index} の再生 (左)");
        assert!(on.right == off.right, "手順 {index} の再生 (右)");
    }

    // 前提: まとめた履歴では、補正を取り消してからかけ直した版 (5) が最初の補正の版 (3) と共有し、まとめない履歴では共有しない
    let on_versions = on.loaded.session.history_parts().0;
    let off_versions = off.loaded.session.history_parts().0;
    assert_shared(
        &phrases_of(&on_versions[5]),
        &phrases_of(&on_versions[3]),
        "まとめる",
    );
    assert_equal_but_not_shared(
        &phrases_of(&off_versions[5]),
        &phrases_of(&off_versions[3]),
        "まとめない",
    );
    // 前提: 補正した版の出力は、元の音と違う
    let source = bits(&on.samples);
    assert!(on_steps[0].left != source, "補正の出力は元の音と違う");
    assert!(on_steps[1].left == source, "補正を取り消した出力は元の音");
    assert_same_history(&on, &off);
}

#[test]
fn s10_saved_files_equal_the_unshared_run_also_after_reopening() {
    let tmp_on = TempDir::new("phrase-sharing-on");
    let tmp_off = TempDir::new("phrase-sharing-off");
    let ((mut on, _), (mut off, _)) = run_both(&tmp_on, &tmp_off);

    let saved_on = save(&mut on, &tmp_on, "first");
    let saved_off = save(&mut off, &tmp_off, "first");
    let (project_on, history_on) = saved_files(&tmp_on, &saved_on);
    let (project_off, history_off) = saved_files(&tmp_off, &saved_off);
    assert!(project_on == project_off, "project.json");
    assert!(history_on == history_off, "history.bin");

    // 開いて、さらに編集して保存したものも同じ
    for (rig, saved) in [(&mut on, &saved_on), (&mut off, &saved_off)] {
        open(rig, saved);
        let command = set_center(rig, 2, 5_700.0);
        apply(rig, command);
    }
    let saved_on = save(&mut on, &tmp_on, "second");
    let saved_off = save(&mut off, &tmp_off, "second");
    let (project_on, history_on) = saved_files(&tmp_on, &saved_on);
    let (project_off, history_off) = saved_files(&tmp_off, &saved_off);
    assert!(project_on == project_off, "開いた後の project.json");
    assert!(history_on == history_off, "開いた後の history.bin");
    assert_same_history(&on, &off);
}
