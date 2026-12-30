//! 参照切れの検出と再リンクのテスト (feature doc f006 の `## テスト` の S14〜S17、S26、S35、S38、S51、S52 のうち
//! vox-core の部分)。 期待値は feature doc の表の literal。 止められる偽のファイル操作は
//! `test_doubles::project_fs::ScriptFs`。 同期は、チャンネルと条件変数 (`StopHandle`) と、状態の変化を待つ `poll` で取り、
//! 時間では待たない。
// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use serde_json::Value;
use vox_io::Stage;
use vox_model::SourceHash;

use crate::cache_job_tests::NoTouchFs;
use crate::project_tests::{
    FailingDecoder, Rig, RigOptions, device, generated_mark, generated_mark_json, missing_project,
    project_events, read_json, registered_generated_mark, rewrite_json, saved_generated_mark,
    write_generated_mark,
};
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_support::{
    Capture, CountingDecoder, L14_BYTES, WAIT_LIMIT, blake3_hex, l1_wav, load_and_wait, long_wav,
    only_for_job, panicking_hook, place_pcm, stepping_hook, stopping_hook,
};
use crate::{
    Command, JobId, JobKind, MissingKind, RateChoice, Seconds, SessionEvent, TrackId, TrackRole,
};
use vox_testkit::wav_pcm16;

// ---- 治具 ----

/// 「S14 のプロジェクト」を保存して `a.wav` を削除した状態。 `writer` は一時フォルダ (プロジェクトの置き場) を持つ。
struct Fixture {
    writer: Rig,
    a_path: PathBuf,
    hash: SourceHash,
}

impl Fixture {
    fn new() -> Fixture {
        let mut writer = Rig::new();
        let (a_path, hash) = missing_project(&mut writer);
        std::fs::remove_file(&a_path).unwrap();
        Fixture {
            writer,
            a_path,
            hash,
        }
    }

    /// 保存したプロジェクトを開いたセッション。 `a.wav` は参照切れ。
    fn open(&self, options: RigOptions) -> Rig {
        let mut rig = Rig::with(options);
        rig.open(&self.writer.dir("m.voxproj"));
        assert!(rig.session.missing_source(&self.hash).is_some());
        rig
    }

    fn open_default(&self) -> Rig {
        self.open(RigOptions::default())
    }
}

/// `rig` の一時フォルダの `other` の下に、`bytes` のファイル `name` を書く (「別のフォルダ」のコピー)。
fn write_copy(rig: &Rig, name: &str, bytes: &[u8]) -> PathBuf {
    rig.tmp.write(&format!("other/{name}"), bytes)
}

/// `b.wav`: `a.wav` の最後のサンプルを 32766 に変えた WAV。
fn b_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &[0, 16384, -32768, 32766])
}

/// 再リンクのジョブを始める (始められなければ、アサーションで失敗する)。
fn start_relink(rig: &mut Rig, hash: SourceHash, path: PathBuf) -> JobId {
    let started = rig.session.start_relink(hash, path);
    assert!(started.is_some(), "再リンクのジョブを始められる");
    started.unwrap()
}

/// 再リンクのジョブがなくなるまで `poll` を繰り返し、その間の出来事を返す。
fn wait_relink(rig: &mut Rig) -> Vec<SessionEvent> {
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while rig
        .session
        .jobs()
        .iter()
        .any(|job| job.kind == JobKind::Relink)
    {
        events.extend(rig.session.poll());
        assert!(Instant::now() < deadline, "再リンクが終わらない");
        std::thread::yield_now();
    }
    events.extend(rig.session.poll());
    events
}

/// `events` のうち、再リンクに関する出来事だけ。
fn relink_events(events: &[SessionEvent]) -> Vec<SessionEvent> {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                SessionEvent::RelinkCompleted { .. }
                    | SessionEvent::RelinkHashMismatch { .. }
                    | SessionEvent::RelinkUnreadable { .. }
            )
        })
        .cloned()
        .collect()
}

fn relink_completed(hash: SourceHash, path: &std::path::Path) -> SessionEvent {
    SessionEvent::RelinkCompleted {
        hash,
        path: path.to_path_buf(),
    }
}

/// 再生を先頭から始めて、出力の左の `frames` フレームを読む。
fn play_from_start_and_read_left(rig: &mut Rig, frames: usize) -> Vec<f32> {
    rig.session.stop();
    rig.session.seek(Seconds(0.0));
    rig.session.play();
    rig.session.wait_audio_idle();
    rig.read(frames).0
}

/// 出力のサンプルレートを固定 44100 Hz にした、対応 {44100, 48000} の偽のデバイスの設定。
fn fixed_44100_options() -> RigOptions {
    RigOptions {
        devices: Some(vec![device(&[44100, 48000])]),
        ..RigOptions::default()
    }
}

fn source_path_of(rig: &Rig, hash: &SourceHash) -> PathBuf {
    rig.session
        .registry()
        .get(hash)
        .expect("登録簿にある")
        .path
        .clone()
}

/// `project.json` の `sources` のパス (`hash` のソースのもの)。
fn saved_source_path(dir: &std::path::Path, hash: &SourceHash) -> PathBuf {
    let json = read_json(dir, "project.json");
    let sources = json["sources"].as_array().expect("sources は配列");
    let entry = sources
        .iter()
        .find(|source| source["hash"] == Value::String(hash.to_string()))
        .expect("ソースがある");
    PathBuf::from(entry["path"].as_str().expect("path は文字列"))
}

// ---- 参照切れの種類: S14、S16、S22、S49、S52 ----

#[test]
fn s14_missing_source_reports_not_found_for_a_deleted_file() {
    let fx = Fixture::new();
    let rig = fx.open_default();

    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    // 参照切れでないソースと、登録していないハッシュは `None`
    let other = rig.session.document().tracks()[1].source;
    assert_eq!(rig.session.missing_source(&other), None);
    assert_eq!(rig.session.missing_source(&SourceHash([7; 32])), None);
}

#[test]
fn s16_missing_source_reports_a_hash_mismatch_for_changed_content() {
    let fx = Fixture::new();
    std::fs::write(&fx.a_path, b_wav()).unwrap();
    let rig = fx.open_default();

    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::HashMismatch {
            path: fx.a_path.clone()
        })
    );
}

#[test]
fn s22_missing_source_reports_unreadable_for_a_read_error() {
    let fx = Fixture::new();
    // 削除した `a.wav` を戻し、その読み取りだけを I/O エラーにする
    std::fs::write(&fx.a_path, l1_wav()).unwrap();
    let fs = ScriptFs::new();
    fs.fail(
        Op::OpenRead,
        "a.wav",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    let rig = fx.open(RigOptions {
        fs: Some(fs),
        ..RigOptions::default()
    });

    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::Unreadable {
            path: fx.a_path.clone()
        })
    );
}

#[test]
fn s52_missing_source_reports_not_found_with_the_relative_path() {
    let fx = Fixture::new();
    rewrite_json(&fx.writer.dir("m.voxproj"), "project.json", |json| {
        json["sources"][0]["path"] = "a.wav".into();
    });
    let rig = fx.open_default();

    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: PathBuf::from("a.wav")
        })
    );
}

// ---- 再リンク: S15、S17、S26 ----

#[test]
fn s15_relinking_with_a_copy_clears_the_missing_state_sets_the_path_and_dirties() {
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    assert!(!rig.session.is_dirty());
    assert!(!rig.session.relink_running(&fx.hash));

    let id = start_relink(&mut rig, fx.hash, copy.clone());
    // ジョブの行は、選んだファイルの名前を持つ
    let jobs = rig.session.jobs();
    let job = jobs.iter().find(|job| job.id == id).expect("行がある");
    assert_eq!(job.kind, JobKind::Relink);
    assert_eq!(job.file_name, "a-copy.wav");
    let events = wait_relink(&mut rig);

    assert_eq!(
        relink_events(&events),
        vec![relink_completed(fx.hash, &copy)]
    );
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert_eq!(source_path_of(&rig, &fx.hash), copy);
    assert!(rig.session.is_dirty());
    assert!(!rig.session.relink_running(&fx.hash));
    assert!(rig.session.jobs().is_empty());
    // 登録簿のサンプルを読める (サンプルを用意した)
    assert_eq!(
        rig.session.source_samples(&fx.hash),
        Some(&[0.0, 0.5, -1.0, 0.999969482421875][..])
    );

    // 音量を変えて Undo しても、ソースのパスは新しいパスのまま
    assert!(rig.session.apply(Command::SetVolume {
        track: TrackId(1),
        db: -6.0
    }));
    assert!(rig.session.undo());
    assert_eq!(rig.session.document().tracks()[0].volume_db, 0.0);
    assert_eq!(source_path_of(&rig, &fx.hash), copy);
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert!(rig.session.is_dirty());
}

#[test]
fn s15_relinking_with_a_file_of_different_content_changes_nothing() {
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    let b = write_copy(&rig, "b.wav", &b_wav());

    start_relink(&mut rig, fx.hash, b.clone());
    let events = wait_relink(&mut rig);

    assert_eq!(
        relink_events(&events),
        vec![SessionEvent::RelinkHashMismatch {
            hash: fx.hash,
            path: b
        }]
    );
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    assert_eq!(source_path_of(&rig, &fx.hash), fx.a_path);
    assert!(!rig.session.is_dirty());
    assert!(!rig.session.relink_running(&fx.hash));
    // 一致しなかったファイルのサンプルは、ソースキャッシュに用意しない (ハッシュの段階で終える)
    assert_eq!(rig.session.source_samples(&fx.hash), None);
}

#[test]
fn s15_a_relink_is_refused_for_a_source_that_is_not_missing_or_unknown() {
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let other = rig.session.document().tracks()[1].source;

    assert_eq!(rig.session.start_relink(other, copy.clone()), None);
    assert_eq!(
        rig.session.start_relink(SourceHash([7; 32]), copy.clone()),
        None
    );
    assert!(rig.session.jobs().is_empty());
    // 参照切れのソースなら始められる (境界の反対側)
    assert!(rig.session.start_relink(fx.hash, copy).is_some());
    wait_relink(&mut rig);
}

#[test]
fn s15_relinking_makes_every_track_sharing_the_source_play() {
    let mut writer = Rig::new();
    let (a_path, _) = writer.add_file("a.wav", &l1_wav());
    let hash = writer.session.document().tracks()[0].source;
    // 同じソースを使うトラックをもう 1 つ加える
    let again = load_and_wait(&mut writer.session, TrackRole::Karaoke, &a_path).1;
    assert!(
        again
            .iter()
            .any(|event| matches!(event, SessionEvent::TrackAdded(_)))
    );
    writer.save(&writer.dir("shared"));
    std::fs::remove_file(&a_path).unwrap();
    let mut rig = Rig::with(fixed_44100_options());
    rig.open(&writer.dir("shared.voxproj"));
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.session.wait_audio_idle();
    assert_eq!(rig.track_count(), 2);
    assert_eq!(
        play_from_start_and_read_left(&mut rig, 4),
        vec![0.0, 0.0, 0.0, 0.0]
    );
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());

    start_relink(&mut rig, hash, copy);
    wait_relink(&mut rig);
    rig.session.wait_audio_idle();

    assert_eq!(
        play_from_start_and_read_left(&mut rig, 4),
        vec![0.0, 1.0, -2.0, 1.99993896484375]
    );
}

#[test]
fn s17_relink_save_and_open_never_change_the_copy() {
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let bytes_before = std::fs::read(&copy).unwrap();
    let modified_before = std::fs::metadata(&copy).unwrap().modified().unwrap();

    start_relink(&mut rig, fx.hash, copy.clone());
    wait_relink(&mut rig);
    rig.save(&rig.dir("r17"));
    rig.open(&rig.dir("r17.voxproj"));

    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert_eq!(std::fs::read(&copy).unwrap(), bytes_before);
    assert_eq!(
        std::fs::metadata(&copy).unwrap().modified().unwrap(),
        modified_before
    );
}

#[test]
fn s26_cancelling_a_relink_changes_neither_the_path_nor_the_missing_state() {
    let fx = Fixture::new();
    let fs = ScriptFs::new();
    let mut rig = fx.open(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let stop = fs.stop(Op::OpenRead, "a-copy.wav");

    let id = start_relink(&mut rig, fx.hash, copy);
    stop.wait_arrived();
    // 止まっている間は、ジョブの行があり、そのソースの再リンクは実行中
    let jobs = rig.session.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id, id);
    assert_eq!(jobs[0].kind, JobKind::Relink);
    assert_eq!(jobs[0].file_name, "a-copy.wav");
    assert!(rig.session.relink_running(&fx.hash));
    rig.session.cancel_job(id);
    stop.release();
    let events = wait_relink(&mut rig);

    assert_eq!(relink_events(&events), vec![]);
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    assert_eq!(source_path_of(&rig, &fx.hash), fx.a_path);
    assert!(rig.session.jobs().is_empty());
    assert!(!rig.session.relink_running(&fx.hash));
    assert!(!rig.session.is_dirty());
}

#[test]
fn s26_a_read_error_on_the_chosen_file_keeps_the_source_missing() {
    let fx = Fixture::new();
    let fs = ScriptFs::new();
    let mut rig = fx.open(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    fs.fail(
        Op::OpenRead,
        "a-copy.wav",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    start_relink(&mut rig, fx.hash, copy.clone());
    let events = wait_relink(&mut rig);

    assert_eq!(
        relink_events(&events),
        vec![SessionEvent::RelinkUnreadable {
            hash: fx.hash,
            path: copy
        }]
    );
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    assert_eq!(source_path_of(&rig, &fx.hash), fx.a_path);
    assert!(!rig.session.is_dirty());
}

#[test]
fn s26_a_file_whose_samples_cannot_be_prepared_keeps_the_source_missing() {
    let fx = Fixture::new();
    let mut rig = fx.open(RigOptions {
        decoder: Some(Arc::new(FailingDecoder)),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());

    start_relink(&mut rig, fx.hash, copy.clone());
    let events = wait_relink(&mut rig);

    assert_eq!(
        relink_events(&events),
        vec![SessionEvent::RelinkUnreadable {
            hash: fx.hash,
            path: copy
        }]
    );
    assert_eq!(source_path_of(&rig, &fx.hash), fx.a_path);
    assert!(rig.session.missing_source(&fx.hash).is_some());
}

// ---- 「音声を読み込む」による再リンク: S35、S51 ----

#[test]
fn s35_loading_a_same_content_file_relinks_every_track_sharing_the_missing_source() {
    let fx = Fixture::new();
    let mut rig = fx.open(fixed_44100_options());
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.session.wait_audio_idle();
    // サンプル `[0.25]` のトラック (識別子 2) をミュートする
    assert!(rig.session.apply(Command::SetMute {
        track: TrackId(2),
        on: true
    }));
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    assert_eq!(
        play_from_start_and_read_left(&mut rig, 4),
        vec![0.0, 0.0, 0.0, 0.0]
    );

    let (_, events) = load_and_wait(&mut rig.session, TrackRole::Karaoke, &copy);
    rig.session.wait_audio_idle();

    assert!(
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::TrackAdded(_)))
    );
    assert_eq!(rig.track_count(), 3);
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert_eq!(source_path_of(&rig, &fx.hash), copy);
    assert!(rig.session.is_dirty());
    assert_eq!(
        play_from_start_and_read_left(&mut rig, 4),
        vec![0.0, 1.0, -2.0, 1.99993896484375]
    );

    // Undo でトラックの追加を戻しても、パスは新しいパスのままで、既存のトラックは鳴る
    assert!(rig.session.undo());
    rig.session.wait_audio_idle();
    assert_eq!(rig.track_count(), 2);
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert_eq!(source_path_of(&rig, &fx.hash), copy);
    assert!(rig.session.is_dirty());
    assert_eq!(
        play_from_start_and_read_left(&mut rig, 4),
        vec![0.0, 0.5, -1.0, 0.999969482421875]
    );
}

#[test]
fn s35_loading_a_file_of_a_source_that_is_not_missing_keeps_the_registered_path() {
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    // サンプル `[0.25]` のトラックのソースと同じ内容のコピーを読み込む (参照切れでないソース)
    let other = rig.session.document().tracks()[1].source;
    let registered = source_path_of(&rig, &other);
    let copy = write_copy(&rig, "t1-copy.wav", &std::fs::read(&registered).unwrap());

    load_and_wait(&mut rig.session, TrackRole::Karaoke, &copy);

    assert_eq!(rig.track_count(), 3);
    assert_eq!(source_path_of(&rig, &other), registered);
    // 参照切れの `a.wav` はそのまま
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
}

#[test]
fn s51_a_load_that_resolves_the_missing_source_during_a_relink_wins_over_the_relink() {
    let fx = Fixture::new();
    let fs = ScriptFs::new();
    let mut rig = fx.open(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let copy2 = write_copy(&rig, "a-copy2.wav", &l1_wav());
    let stop = fs.stop(Op::OpenRead, "a-copy.wav");

    start_relink(&mut rig, fx.hash, copy.clone());
    stop.wait_arrived();
    // (a) 実行中は、そのソースの再リンクのジョブを 2 つ同時に走らせない
    assert!(rig.session.relink_running(&fx.hash));
    assert_eq!(rig.session.start_relink(fx.hash, copy2.clone()), None);
    // (b) 別のコピーを「音声を読み込む」で読み込む
    // (止まっている再リンクのジョブは待たず、読み込みのジョブだけを待つ)
    rig.session.start_load(TrackRole::Karaoke, copy2.clone());
    let events = rig.wait_loads();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::TrackAdded(_)))
    );
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert_eq!(source_path_of(&rig, &fx.hash), copy2);
    // 再リンクのジョブを再開して完了させても、パスを変えない
    stop.release();
    let events = wait_relink(&mut rig);

    assert_eq!(relink_events(&events), vec![]);
    assert_eq!(source_path_of(&rig, &fx.hash), copy2);
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert!(!rig.session.relink_running(&fx.hash));
    assert_eq!(rig.track_count(), 3);
}

#[test]
fn s51_a_relink_to_a_different_file_finishing_after_the_load_resolved_the_source_reports_nothing() {
    let fx = Fixture::new();
    let fs = ScriptFs::new();
    let mut rig = fx.open(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    // 再リンクには内容の違う `b.wav` を選び、読み込みには同じ内容のコピーを選ぶ
    let b = write_copy(&rig, "b.wav", &b_wav());
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let stop = fs.stop(Op::OpenRead, "b.wav");

    start_relink(&mut rig, fx.hash, b);
    stop.wait_arrived();
    rig.session.start_load(TrackRole::Karaoke, copy.clone());
    rig.wait_loads();
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    stop.release();
    let events = wait_relink(&mut rig);

    // 参照切れが解消済みなので、ハッシュの不一致を知らせない
    assert_eq!(relink_events(&events), vec![]);
    assert_eq!(rig.session.missing_source(&fx.hash), None);
    assert_eq!(source_path_of(&rig, &fx.hash), copy);
    assert!(!rig.session.relink_running(&fx.hash));
}

#[test]
fn s27_replacing_the_document_cancels_a_running_relink() {
    let fx = Fixture::new();
    let fs = ScriptFs::new();
    let mut rig = fx.open(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let stop = fs.stop(Op::OpenRead, "a-copy.wav");
    start_relink(&mut rig, fx.hash, copy);
    stop.wait_arrived();

    // 同じプロジェクトを開き直して差し替える (差し替えた後の登録簿でも、そのソースは参照切れ)
    rig.open(&fx.writer.dir("m.voxproj"));
    stop.release();
    let events = wait_relink(&mut rig);

    assert_eq!(relink_events(&events), vec![]);
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    assert!(!rig.session.is_dirty());
}

// ---- 未保存の変更: S38 ----

#[test]
fn s38_a_relink_completed_during_a_save_stays_unsaved_after_it() {
    let fx = Fixture::new();
    let fs = ScriptFs::new();
    let mut rig = fx.open(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let project = rig.dir("rl.voxproj");
    rig.save(&rig.dir("rl"));
    assert!(!rig.session.is_dirty());
    let stop = fs.stop(Op::CreateNew, "project.json.tmp");
    rig.start_save(&project, false);
    stop.wait_arrived();

    // 保存が止まっている間に、再リンクを完了させる
    start_relink(&mut rig, fx.hash, copy.clone());
    let events = wait_relink(&mut rig);
    assert_eq!(
        relink_events(&events),
        vec![relink_completed(fx.hash, &copy)]
    );
    stop.release();
    let events = rig.wait_save();

    assert_eq!(project_events(&events).len(), 1);
    // 保存した `sources[].path` は保存を始めた時点のパス。 保存の後も未保存の変更あり
    assert_eq!(saved_source_path(&project, &fx.hash), fx.a_path);
    assert!(rig.session.is_dirty());
    // 続けて保存すると、新しいパスを書き、未保存の変更なしになる
    rig.save(&rig.dir("rl"));
    assert_eq!(saved_source_path(&project, &fx.hash), copy);
    assert!(!rig.session.is_dirty());
}

#[test]
fn s38_a_relink_completed_before_the_save_starts_is_saved_and_clean() {
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    let project = rig.dir("rb.voxproj");
    start_relink(&mut rig, fx.hash, copy.clone());
    wait_relink(&mut rig);
    assert!(rig.session.is_dirty());

    rig.save(&rig.dir("rb"));

    assert_eq!(saved_source_path(&project, &fx.hash), copy);
    assert!(!rig.session.is_dirty());
}

#[test]
fn s38_a_new_project_resets_the_baseline_of_the_relink_dirtiness() {
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    start_relink(&mut rig, fx.hash, copy);
    wait_relink(&mut rig);
    assert!(rig.session.is_dirty());

    // 新規プロジェクトに差し替えると、再リンクによる未保存の変更の判定の起点もその時点になる
    assert!(rig.session.new_project());

    assert!(!rig.session.is_dirty());
}

// ---- 再リンクの進捗と panic: 今の挙動の特性のテスト (f016 の J2、J4) ----

/// `a.wav` に `bytes` を使い、保存してから消した状態 (`Fixture::new` の `a.wav` を差し替えたもの)。
fn fixture_with_a_wav(bytes: &[u8]) -> Fixture {
    let mut writer = Rig::new();
    let (a_path, a_id) = writer.add_file("a.wav", bytes);
    let hash = writer.session.document().tracks()[usize::try_from(a_id.0 - 1).unwrap()].source;
    writer.add_track(&[0.25]);
    writer.save(&writer.dir("m"));
    std::fs::remove_file(&a_path).unwrap();
    Fixture {
        writer,
        a_path,
        hash,
    }
}

/// 参照切れのソースの再リンクを、`stage` の処理済みの割合が `at` 以上になった最初の通知で止め、そのときの
/// 再リンクのジョブの進捗の整数を読む (読んだ後はキャンセルして終わらせる)。 開くジョブは止めない。
/// `existing_pcm` があれば、再リンクの前に、そのバイト列を同じ内容のキャッシュファイルとして置く。
/// 進捗の整数と、再リンクのジョブがデコーダーを呼んだ回数を返す。
fn relink_percent_while_stopped(
    fx: &Fixture,
    copy_name: &str,
    copy_bytes: &[u8],
    stage: Stage,
    at: f64,
    existing_pcm: Option<&[u8]>,
) -> (u8, usize) {
    let (hook, handles) = stopping_hook(stage, at);
    let decoder = CountingDecoder::new();
    // 開くジョブが 1 番目、再リンクのジョブが 2 番目
    let mut rig = fx.open(RigOptions {
        hook: Some(only_for_job(1, hook)),
        decoder: Some(decoder.clone()),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, copy_name, copy_bytes);
    if let Some(pcm) = existing_pcm {
        place_pcm(&rig.tmp, &blake3_hex(&l1_wav()), pcm);
    }

    // 開くジョブがほかのソース (参照切れでないもの) をデコードした回数を、数えから除く
    let decoded_before = decoder.count();
    let id = start_relink(&mut rig, fx.hash, copy);
    let stop = handles.lock().unwrap()[0].clone();
    stop.wait_arrived();
    let jobs = rig.session.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].kind, JobKind::Relink);
    let percent = jobs[0].percent;
    rig.session.cancel_job(id);
    stop.release();
    wait_relink(&mut rig);
    (percent, decoder.count() - decoded_before)
}

#[test]
fn j2_relink_progress_is_16_when_the_hash_is_half_done() {
    let fx = Fixture::new();
    // 512 KiB のファイル。 ハッシュは 256 KiB ずつ読むため、1 回目の区切りで割合 0.5 になる
    let (percent, _) =
        relink_percent_while_stopped(&fx, "big.bin", &vec![0u8; 524_288], Stage::Hash, 0.5, None);
    assert_eq!(percent, 16);
}

#[test]
fn j2_relink_progress_is_33_when_the_hash_is_done_and_decode_has_not_started() {
    let fx = Fixture::new();
    let (percent, _) =
        relink_percent_while_stopped(&fx, "a-copy.wav", &l1_wav(), Stage::Decode, 0.0, None);
    assert_eq!(percent, 33);
}

#[test]
fn j2_relink_progress_is_83_when_peaks_are_half_done() {
    let fx = fixture_with_a_wav(&long_wav());
    let (percent, _) =
        relink_percent_while_stopped(&fx, "long-copy.wav", &long_wav(), Stage::Peaks, 0.5, None);
    assert_eq!(percent, 83);
}

#[test]
fn j2_relink_progress_counts_decode_as_done_when_an_existing_pcm_is_used() {
    let fx = Fixture::new();
    let (percent, decode_count) = relink_percent_while_stopped(
        &fx,
        "a-copy.wav",
        &l1_wav(),
        Stage::Peaks,
        0.0,
        Some(&L14_BYTES),
    );
    assert_eq!(percent, 66);
    // 既存のキャッシュファイルを使ったので、デコーダーは呼ばれない
    assert_eq!(decode_count, 0);
}

#[test]
fn j2_relink_progress_never_decreases_and_ends_at_100() {
    let fx = Fixture::new();
    let (hook, arrived, go) = stepping_hook();
    let mut rig = fx.open(RigOptions {
        hook: Some(only_for_job(1, hook)),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());

    start_relink(&mut rig, fx.hash, copy.clone());
    // 通知のたびにジョブが止まる。 通知の直後の進捗を読んで、次へ進める。 最後の通知はピークの作成が終わったとき
    let mut percents: Vec<u8> = Vec::new();
    loop {
        let message = arrived.recv_timeout(WAIT_LIMIT);
        assert!(message.is_ok(), "通知が届く: {message:?}");
        let (stage, fraction) = message.unwrap();
        let jobs = rig.session.jobs();
        assert_eq!(jobs.len(), 1, "{jobs:?}");
        assert_eq!(jobs[0].kind, JobKind::Relink);
        percents.push(jobs[0].percent);
        go.send(()).unwrap();
        if stage == Stage::Peaks && fraction >= 1.0 {
            break;
        }
    }
    let events = wait_relink(&mut rig);

    assert_eq!(
        relink_events(&events),
        vec![relink_completed(fx.hash, &copy)]
    );
    assert!(percents.len() >= 4, "{percents:?}");
    assert!(
        percents.windows(2).all(|pair| pair[0] <= pair[1]),
        "{percents:?}"
    );
    assert_eq!(*percents.last().unwrap(), 100);
    // 100 はジョブの最後の処理が終わったときだけ
    assert!(
        percents[..percents.len() - 1].iter().all(|p| *p <= 99),
        "{percents:?}"
    );
}

#[test]
fn j4_a_panicking_relink_reports_unreadable() {
    let fx = Fixture::new();
    let (hook, armed) = panicking_hook(false);
    let mut rig = fx.open(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    // 開くジョブは終わっている。 ここからの再リンクのジョブだけが panic する
    armed.store(true, Ordering::SeqCst);

    start_relink(&mut rig, fx.hash, copy.clone());
    let events = wait_relink(&mut rig);

    assert_eq!(
        events,
        vec![SessionEvent::RelinkUnreadable {
            hash: fx.hash,
            path: copy
        }]
    );
    // 参照切れのまま
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    assert!(rig.session.jobs().is_empty());
}

#[test]
fn j4_a_spawn_failure_of_relink_reports_unreadable() {
    let capture = Capture::start();
    let fx = Fixture::new();
    let mut rig = fx.open_default();
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    rig.session.job_host().fail_next_spawn();

    start_relink(&mut rig, fx.hash, copy.clone());
    let events = wait_relink(&mut rig);

    assert_eq!(
        events,
        vec![SessionEvent::RelinkUnreadable {
            hash: fx.hash,
            path: copy
        }]
    );
    // 参照切れのまま
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    assert!(rig.session.jobs().is_empty());
    assert_eq!(capture.lines("panic caught").len(), 0);
    assert_eq!(capture.lines("job failed").len(), 1);
}

// ---- 途中のキャンセルと、更新時刻の警告 (f195 の R6) ----

#[test]
fn cancelling_a_relink_during_peaks_changes_nothing() {
    let fx = fixture_with_a_wav(&long_wav());
    let (hook, handles) = stopping_hook(Stage::Peaks, 0.5);
    // 開くジョブが 1 番目、再リンクのジョブが 2 番目
    let mut rig = fx.open(RigOptions {
        hook: Some(only_for_job(1, hook)),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "long-copy.wav", &long_wav());

    let id = start_relink(&mut rig, fx.hash, copy);
    let stop = handles.lock().unwrap()[0].clone();
    stop.wait_arrived();
    rig.session.cancel_job(id);
    stop.release();
    let events = wait_relink(&mut rig);

    assert_eq!(relink_events(&events), vec![]);
    assert_eq!(
        rig.session.missing_source(&fx.hash),
        Some(MissingKind::NotFound {
            path: fx.a_path.clone()
        })
    );
    assert_eq!(source_path_of(&rig, &fx.hash), fx.a_path);
    assert!(!rig.session.is_dirty());
    assert!(rig.session.jobs().is_empty());
}

#[test]
fn a_failed_time_update_is_logged_and_the_relink_still_completes() {
    let capture = Capture::start();
    let fx = Fixture::new();
    let decoder = CountingDecoder::new();
    let mut rig = fx.open(RigOptions {
        fs: Some(Arc::new(NoTouchFs)),
        decoder: Some(decoder.clone()),
        ..RigOptions::default()
    });
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());
    // 使い回しのキャッシュから再リンクする
    place_pcm(&rig.tmp, &blake3_hex(&l1_wav()), &L14_BYTES);
    let decoded_before = decoder.count();
    // 開くジョブが、参照切れでないソースを読んだときの 1 行
    assert_eq!(capture.lines("cache file time not updated").len(), 1);

    start_relink(&mut rig, fx.hash, copy.clone());
    let events = wait_relink(&mut rig);

    assert_eq!(
        relink_events(&events),
        vec![relink_completed(fx.hash, &copy)]
    );
    assert_eq!(decoder.count(), decoded_before, "使い回した");
    assert_eq!(capture.lines("cache file time not updated").len(), 2);
}

// ---- f222: 分離した音源の印とミュートは、再リンクで変わらない ----

/// `a.wav` を役割「オリジナルボーカル」(ミュート OFF) で読み込み、もう 1 本を足して保存し、`a.wav` の音源に分離の印を
/// 書いてから `a.wav` を削除した状態。 印のある音源は `sources\` から読むので、そこにファイルのないこの状態では、
/// 開くと参照切れになる。
fn marked_fixture() -> Fixture {
    let mut writer = Rig::new();
    let a_path = writer.tmp.write("a.wav", &l1_wav());
    load_and_wait(&mut writer.session, TrackRole::OriginalVocal, &a_path);
    // オリジナルはミュートして加わるので外す
    assert!(writer.session.apply(Command::SetMute {
        track: TrackId(1),
        on: false,
    }));
    assert!(!writer.session.document().tracks()[0].mute);
    let hash = writer.session.document().tracks()[0].source;
    writer.add_track(&[0.25]);
    writer.save(&writer.dir("m"));
    write_generated_mark(&writer.dir("m.voxproj"), &hash);
    std::fs::remove_file(&a_path).unwrap();
    Fixture {
        writer,
        a_path,
        hash,
    }
}

/// 参照切れが解消した後に、登録簿の印とオリジナルのミュート OFF が残り、保存にも同じ値が書かれる。
fn assert_mark_and_mute_are_kept(rig: &mut Rig, hash: &SourceHash) {
    assert_eq!(rig.session.missing_source(hash), None);
    assert_eq!(registered_generated_mark(rig, hash), Some(generated_mark()));
    assert!(!rig.session.document().tracks()[0].mute);
    let out = rig.dir("out");
    rig.save(&out);
    let saved = rig.dir("out.voxproj");
    assert_eq!(saved_generated_mark(&saved, hash), generated_mark_json());
    assert_eq!(
        read_json(&saved, "project.json")["document"]["tracks"][0]["mute"],
        Value::Bool(false)
    );
}

#[test]
fn a_generated_mark_and_an_unmuted_original_survive_a_relink() {
    let fx = marked_fixture();
    let mut rig = fx.open_default();
    assert!(!rig.session.document().tracks()[0].mute);
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());

    start_relink(&mut rig, fx.hash, copy);
    wait_relink(&mut rig);

    assert_mark_and_mute_are_kept(&mut rig, &fx.hash);
}

#[test]
fn a_generated_mark_survives_loading_the_same_file_while_the_source_is_missing() {
    let fx = marked_fixture();
    let mut rig = fx.open_default();
    let copy = write_copy(&rig, "a-copy.wav", &l1_wav());

    load_and_wait(&mut rig.session, TrackRole::Karaoke, &copy);

    assert_eq!(rig.track_count(), 3);
    assert_mark_and_mute_are_kept(&mut rig, &fx.hash);
}
