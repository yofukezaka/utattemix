//! 読み込み・プロジェクトを開く・再リンクのジョブと、キャッシュの掃除の結び付けのテスト (f057 の C4・C6・C9・C11)。
//! 期待値は literal で書く。 待ち合わせはゲート・バリアと、期限付きの `poll` の繰り返しで行い、`sleep` しない。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vox_io::{FileOps, Flow, LoadObserver, RealFileOps, Stage};
use vox_model::SourceHash;

use crate::project_tests::{Rig, RigOptions, missing_project};
use crate::test_support::{
    Capture, CountingDecoder, FakeFs, L14_BYTES, WAIT_LIMIT, blake3_hex, l1_wav, only_for_job,
    pcm_file, place_pcm, stopping_hook, wait_idle,
};
use crate::{CacheUsage, JobId, ObserverHook, Session, SessionEvent, TrackRole};

const TWO_DAYS: Duration = Duration::from_secs(2 * 24 * 60 * 60);

// ---- 治具 ----

/// 差し込んだ受け手が、通知で何をするか。
#[derive(Clone, Copy)]
enum Action {
    Cancel,
    Panic,
}

/// `Rig` の一時フォルダの `pcm` フォルダ。 `Rig` を作った後で決まるので、後から入れる。
type PcmDir = Arc<Mutex<PathBuf>>;

/// `pcm` フォルダに、`.pcm` (一時ファイルでないもの) が 1 つでもあるか。
fn any_pcm(dir: &PcmDir) -> bool {
    let dir = dir.lock().unwrap().clone();
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".pcm"))
    })
}

/// 通知のたびに `decide` を呼び、`Some` なら、キャンセルを返すか panic する受け手を渡す口。
struct Trigger {
    decide: Box<dyn Fn(Stage, f64) -> Option<Action> + Send + Sync>,
}

impl LoadObserver for Trigger {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        match (self.decide)(stage, fraction) {
            Some(Action::Cancel) => Flow::Cancel,
            Some(Action::Panic) => panic!("通知での panic (テスト)"),
            None => Flow::Continue,
        }
    }
}

fn trigger_hook(
    decide: impl Fn(Stage, f64) -> Option<Action> + Send + Sync + Clone + 'static,
) -> ObserverHook {
    Arc::new(move |_id: JobId| {
        Arc::new(Trigger {
            decide: Box::new(decide.clone()),
        }) as Arc<dyn LoadObserver>
    })
}

/// 受け手を差し込んだ `Rig` と、その `pcm` フォルダの入れ物。 `decide` には、`.pcm` があるかを返す関数を渡す。
fn rig_with_trigger(
    decide: impl Fn(Stage, f64, bool) -> Option<Action> + Send + Sync + Clone + 'static,
    options: RigOptions,
) -> Rig {
    let dir: PcmDir = Arc::new(Mutex::new(PathBuf::new()));
    let shared = Arc::clone(&dir);
    let hook = trigger_hook(move |stage, fraction| decide(stage, fraction, any_pcm(&shared)));
    let rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..options
    });
    *dir.lock().unwrap() = rig.tmp.pcm_dir();
    rig
}

/// 使用量が `Measuring` でなくなるまで `poll` を繰り返す。
fn settle(session: &mut Session) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while session.cache_usage() == CacheUsage::Measuring {
        session.poll();
        assert!(Instant::now() < deadline, "使用量が確定しない");
        std::thread::yield_now();
    }
}

/// 上限 1 バイトで掃除を依頼し、終わるのを待つ。
fn clean_with_limit_of_one_byte(session: &mut Session) {
    session.set_cache_limit_bytes_for_test(1);
    settle(session);
}

fn has_track_added(events: &[SessionEvent]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, SessionEvent::TrackAdded(_)))
}

fn has_load_failed(events: &[SessionEvent]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, SessionEvent::LoadFailed(_)))
}

/// `rig` の一時フォルダに `a.wav` (L1) を書いて読み込みを始め、終わるのを待つ。
fn load_l1(rig: &mut Rig) -> Vec<SessionEvent> {
    let path = rig.tmp.write("a.wav", &l1_wav());
    rig.session.start_load(TrackRole::CoverVocal, path);
    wait_idle(&mut rig.session)
}

/// `.pcm` の更新時刻を、今から 2 日前にする。
fn age(path: &Path) {
    RealFileOps
        .set_modified(path, SystemTime::now() - TWO_DAYS)
        .unwrap();
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

/// 2 つの音源 (`a.wav` と `t1.wav`) を持つ「m」を保存した `Rig` と、その音源の情報。
struct Project {
    writer: Rig,
    dir: PathBuf,
    a_path: PathBuf,
    t1_path: PathBuf,
    a_hash: SourceHash,
    t1_hash: SourceHash,
}

fn project() -> Project {
    let mut writer = Rig::new();
    let (a_path, a_hash) = missing_project(&mut writer);
    let t1_hash = writer.session.document().tracks()[1].source;
    let t1_path = writer.tmp.path().join("t1.wav");
    assert!(t1_path.exists());
    let dir = writer.dir("m.voxproj");
    Project {
        writer,
        dir,
        a_path,
        t1_path,
        a_hash,
        t1_hash,
    }
}

// ---- 読み込みのジョブ (C9) ----

#[test]
fn c9_a_load_that_created_a_pcm_starts_a_cleanup() {
    let mut rig = Rig::new();
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);

    let events = load_l1(&mut rig);

    assert!(has_track_added(&events));
    assert_eq!(rig.session.cleanup_requests_for_test(), 2);
}

#[test]
fn c9_a_load_that_only_reused_starts_none() {
    let mut rig = Rig::new();
    load_l1(&mut rig);
    assert_eq!(rig.session.cleanup_requests_for_test(), 2);

    let events = load_l1(&mut rig);

    assert!(has_track_added(&events));
    assert_eq!(rig.session.cleanup_requests_for_test(), 2);
}

#[test]
fn c9_a_rename_failure_that_used_the_existing_pcm_starts_none() {
    // リネームの直前に別のプロセスが同じ `.pcm` を置いた状態を、コピーしてから失敗することで作る
    let fs = FakeFs {
        rename: Some(Box::new(|from, to| {
            std::fs::copy(from, to)?;
            Err(io::Error::other("リネームの失敗 (テスト)"))
        })),
        ..FakeFs::default()
    };
    let mut rig = Rig::with(RigOptions {
        fs: Some(Arc::new(fs)),
        ..RigOptions::default()
    });

    let events = load_l1(&mut rig);

    assert!(has_track_added(&events));
    assert_eq!(rig.tmp.pcm_files().len(), 1);
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);
}

#[test]
fn c9_cancel_fail_and_panic_after_the_rename_still_start_one() {
    // キャンセル: リネームの後の `Decode` の 1.0 (`.pcm` があるときの `Decode` の通知)
    let mut rig = rig_with_trigger(
        |stage, _, pcm_exists| (stage == Stage::Decode && pcm_exists).then_some(Action::Cancel),
        RigOptions::default(),
    );
    let events = load_l1(&mut rig);
    assert!(!has_track_added(&events) && !has_load_failed(&events));
    assert_eq!(
        rig.tmp.pcm_files().len(),
        1,
        "キャンセルの時点で .pcm はある"
    );
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "cancel");

    // 失敗: リネームの後にメモリマップできない
    let mut rig = Rig::with(RigOptions {
        fs: Some(Arc::new(FakeFs {
            map_fails: true,
            ..FakeFs::default()
        })),
        ..RigOptions::default()
    });
    let events = load_l1(&mut rig);
    assert!(has_load_failed(&events));
    assert_eq!(rig.tmp.pcm_files().len(), 1, "失敗の時点で .pcm はある");
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "fail");

    // panic: ピークの段階
    let mut rig = rig_with_trigger(
        |stage, _, _| (stage == Stage::Peaks).then_some(Action::Panic),
        RigOptions::default(),
    );
    let events = load_l1(&mut rig);
    assert!(has_load_failed(&events));
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "panic");
}

#[test]
fn c9_cancel_and_panic_before_the_rename_start_none() {
    // キャンセル: `Decode` の 0.0
    let mut rig = rig_with_trigger(
        |stage, fraction, _| (stage == Stage::Decode && fraction == 0.0).then_some(Action::Cancel),
        RigOptions::default(),
    );
    let events = load_l1(&mut rig);
    assert!(!has_track_added(&events) && !has_load_failed(&events));
    assert!(rig.tmp.pcm_files().is_empty());
    assert_eq!(rig.session.cleanup_requests_for_test(), 1, "cancel");

    // panic: デコード中 (`.pcm` ができる前の `Decode` の通知)
    let mut rig = rig_with_trigger(
        |stage, fraction, pcm_exists| {
            (stage == Stage::Decode && fraction > 0.0 && !pcm_exists).then_some(Action::Panic)
        },
        RigOptions::default(),
    );
    let events = load_l1(&mut rig);
    assert!(has_load_failed(&events), "panic の結果の LoadFailed");
    assert_eq!(rig.session.cleanup_requests_for_test(), 1, "panic");
}

#[test]
fn c9_a_load_that_failed_before_creating_a_pcm_starts_none() {
    let mut rig = Rig::new();
    let path = rig.tmp.write("broken.wav", b"not an audio file");
    rig.session.start_load(TrackRole::CoverVocal, path);

    let events = wait_idle(&mut rig.session);

    assert!(has_load_failed(&events));
    assert!(!has_track_added(&events));
    assert!(rig.tmp.pcm_files().is_empty());
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);
}

#[test]
fn c9_a_job_cancelled_by_the_user_after_the_rename_still_starts_one() {
    // ピークの段階で止めておき、その間にユーザーがキャンセルする (リネームは済んでいる)
    let (hook, handles) = stopping_hook(Stage::Peaks, 0.0);
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    let path = rig.tmp.write("a.wav", &l1_wav());
    let id = rig.session.start_load(TrackRole::CoverVocal, path);
    let handle = Arc::clone(&handles.lock().unwrap()[0]);
    handle.wait_arrived();
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);

    rig.session.cancel_job(id);
    handle.release();
    let events = wait_idle(&mut rig.session);

    assert!(!has_track_added(&events));
    assert_eq!(rig.session.cleanup_requests_for_test(), 2);
}

// ---- プロジェクトを開く・再リンク (C9) ----

#[test]
fn c9_open_project_and_relink() {
    let project = project();
    let t1_path = project.t1_path.clone();

    // 2 つ目の音源でキャンセル: 1 つ目の `.pcm` を作った後 (2 つ目のハッシュの通知の時点で `.pcm` がある)
    let mut rig = rig_with_trigger(
        |stage, _, pcm_exists| (stage == Stage::Hash && pcm_exists).then_some(Action::Cancel),
        RigOptions::default(),
    );
    assert_eq!(rig.session.cleanup_requests_for_test(), 1);
    rig.open(&project.dir);
    assert_eq!(rig.tmp.pcm_files().len(), 1, "1 つ目だけ作った");
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "open cancel");

    // 2 つ目の音源で panic
    let mut rig = rig_with_trigger(
        |stage, _, pcm_exists| (stage == Stage::Hash && pcm_exists).then_some(Action::Panic),
        RigOptions::default(),
    );
    rig.open(&project.dir);
    assert_eq!(rig.tmp.pcm_files().len(), 1, "1 つ目だけ作った");
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "open panic");

    // 2 つ目の音源が読めず (参照切れ)、プロジェクトは開ける
    std::fs::rename(&t1_path, project.writer.dir("t1-moved.wav")).unwrap();
    let mut rig = Rig::new();
    rig.open(&project.dir);
    assert!(rig.session.missing_source(&project.t1_hash).is_some());
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "open fail");
    std::fs::rename(project.writer.dir("t1-moved.wav"), &t1_path).unwrap();

    // どの音源も使い回しただけなら増えない
    let mut rig = Rig::new();
    rig.open(&project.dir);
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "open create");
    rig.open(&project.dir);
    assert_eq!(rig.session.cleanup_requests_for_test(), 2, "open reuse");
}

#[test]
fn c9_relink_starts_a_cleanup_only_when_it_created_a_pcm() {
    let mut project = project();
    let copy = project.writer.tmp.write("other/a.wav", &l1_wav());
    std::fs::remove_file(&project.a_path).unwrap();

    // 作る: 新しいキャッシュで開くと `a.wav` の `.pcm` はない
    let mut rig = Rig::new();
    rig.open(&project.dir);
    assert!(rig.session.missing_source(&project.a_hash).is_some());
    let before = rig.session.cleanup_requests_for_test();
    assert_eq!(before, 2, "t1 の読み込みで 1 増えている");
    assert!(
        rig.session
            .start_relink(project.a_hash, copy.clone())
            .is_some()
    );
    wait_idle(&mut rig.session);
    assert!(rig.session.missing_source(&project.a_hash).is_none());
    assert_eq!(rig.session.cleanup_requests_for_test(), 3, "relink create");

    // 使い回す: 書き込んだセッションのキャッシュには `a.wav` の `.pcm` が残っている
    project.writer.open(&project.dir);
    assert!(
        project
            .writer
            .session
            .missing_source(&project.a_hash)
            .is_some()
    );
    let before = project.writer.session.cleanup_requests_for_test();
    assert!(
        project
            .writer
            .session
            .start_relink(project.a_hash, copy)
            .is_some()
    );
    wait_idle(&mut project.writer.session);
    assert!(
        project
            .writer
            .session
            .missing_source(&project.a_hash)
            .is_none()
    );
    assert_eq!(
        project.writer.session.cleanup_requests_for_test(),
        before,
        "relink reuse"
    );
}

// ---- 更新時刻 (C4) ----

#[test]
fn c4_open_project_and_relink_update_the_modified_time() {
    let mut project = project();
    let a_pcm = pcm_file(&project.writer.tmp, &project.a_hash.to_string());
    let t1_pcm = pcm_file(&project.writer.tmp, &project.t1_hash.to_string());
    let old = SystemTime::now() - TWO_DAYS;

    // プロジェクトを開く: 使い回した `.pcm` が新しくなる
    age(&a_pcm);
    age(&t1_pcm);
    project.writer.open(&project.dir);
    assert!(modified(&a_pcm) > old + Duration::from_secs(60 * 60));
    assert!(modified(&t1_pcm) > old + Duration::from_secs(60 * 60));

    // 再リンク: 使い回した `.pcm` が新しくなる
    let copy = project.writer.tmp.write("other/a.wav", &l1_wav());
    std::fs::remove_file(&project.a_path).unwrap();
    project.writer.open(&project.dir);
    age(&a_pcm);
    assert!(
        project
            .writer
            .session
            .start_relink(project.a_hash, copy)
            .is_some()
    );
    wait_idle(&mut project.writer.session);
    assert!(modified(&a_pcm) > old + Duration::from_secs(60 * 60));
}

/// `set_modified` だけが必ず失敗するファイル操作。
pub(crate) struct NoTouchFs;

impl FileOps for NoTouchFs {
    fn set_modified(&self, _path: &Path, _time: SystemTime) -> io::Result<()> {
        Err(io::Error::other("更新時刻の書き換えの失敗 (テスト)"))
    }
}

#[test]
fn c4_a_failed_time_update_is_logged_and_the_load_still_completes() {
    let capture = Capture::start();
    let mut rig = Rig::with(RigOptions {
        fs: Some(Arc::new(NoTouchFs)),
        ..RigOptions::default()
    });
    load_l1(&mut rig);
    // 2 回目は使い回しの読み込み
    let events = load_l1(&mut rig);

    assert!(has_track_added(&events));
    assert_eq!(capture.lines("cache file time not updated").len(), 2);
}

// ---- 保護 (C6) ----

#[test]
fn c6_registered_sources_are_kept_even_when_oldest() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());
    let registered = pcm_file(&rig.tmp, &blake3_hex(&l1_wav()));
    let orphan_hex = "b".repeat(64);
    place_pcm(&rig.tmp, &orphan_hex, &[0u8; 100]);
    let orphan = pcm_file(&rig.tmp, &orphan_hex);
    RealFileOps
        .set_modified(&registered, UNIX_EPOCH + Duration::from_secs(1000))
        .unwrap();
    RealFileOps
        .set_modified(&orphan, UNIX_EPOCH + Duration::from_secs(2000))
        .unwrap();

    clean_with_limit_of_one_byte(&mut rig.session);

    assert_eq!(
        rig.tmp.pcm_files(),
        vec![format!("{}.pcm", blake3_hex(&l1_wav()))]
    );
}

#[test]
fn c6_a_missing_source_of_an_open_project_is_kept() {
    let project = project();
    std::fs::remove_file(&project.a_path).unwrap();
    let mut rig = Rig::new();
    // 参照切れの音源の `.pcm` (元のファイルがないので読み込みは使わない) と、登録簿にない `.pcm`
    place_pcm(&rig.tmp, &project.a_hash.to_string(), &L14_BYTES);
    place_pcm(&rig.tmp, &"b".repeat(64), &[0u8; 100]);
    rig.open(&project.dir);
    assert!(rig.session.missing_source(&project.a_hash).is_some());

    clean_with_limit_of_one_byte(&mut rig.session);

    let mut expected = vec![
        format!("{}.pcm", project.a_hash),
        format!("{}.pcm", project.t1_hash),
    ];
    expected.sort();
    assert_eq!(rig.tmp.pcm_files(), expected);
}

#[test]
fn c6_the_pins_are_released_when_the_project_is_replaced() {
    let project = project();
    let mut rig = Rig::new();
    rig.open(&project.dir);
    clean_with_limit_of_one_byte(&mut rig.session);
    assert_eq!(rig.tmp.pcm_files().len(), 2, "開いている間は残る");

    assert!(rig.session.new_project());
    // 描画のワーカーが共有を手放すのを待つため、消えるまで掃除を依頼し直す
    let deadline = Instant::now() + WAIT_LIMIT;
    while !rig.tmp.pcm_files().is_empty() {
        clean_with_limit_of_one_byte(&mut rig.session);
        assert!(Instant::now() < deadline, "保護が外れない");
        std::thread::yield_now();
    }
}

// ---- 実行中の読み込みと掃除 (C11) ----

#[test]
fn c11_a_running_load_keeps_its_pcm() {
    let decoder = CountingDecoder::new();
    let (hook, handles) = stopping_hook(Stage::Decode, 1.0);
    let mut rig = Rig::with(RigOptions {
        hook: Some(only_for_job(0, hook)),
        decoder: Some(decoder.clone()),
        ..RigOptions::default()
    });
    let hex = blake3_hex(&l1_wav());
    place_pcm(&rig.tmp, &hex, &L14_BYTES);
    let path = rig.tmp.write("a.wav", &l1_wav());
    rig.session.start_load(TrackRole::CoverVocal, path);
    let handle = Arc::clone(&handles.lock().unwrap()[0]);
    handle.wait_arrived();

    // 使い回しの読み込みが `Decode` の最後で止まっている間に、上限 1 バイトで掃除する
    clean_with_limit_of_one_byte(&mut rig.session);
    assert_eq!(rig.tmp.pcm_files(), vec![format!("{hex}.pcm")]);

    handle.release();
    let events = wait_idle(&mut rig.session);
    assert!(has_track_added(&events));
    assert_eq!(decoder.count(), 0, "使い回した");
    assert_eq!(rig.tmp.pcm_files(), vec![format!("{hex}.pcm")]);
}

#[test]
fn c11_a_load_racing_a_cleanup_never_fails() {
    // ハッシュの計算の最後の通知で、読み込みとテストのスレッドを揃えてから、`.pcm` を保護なしで消す
    let slot: Arc<Mutex<Option<Arc<Barrier>>>> = Arc::new(Mutex::new(None));
    let shared = Arc::clone(&slot);
    let hook = trigger_hook(move |stage, fraction| {
        if stage == Stage::Hash && fraction >= 1.0 {
            let barrier = shared.lock().unwrap().take();
            if let Some(barrier) = barrier {
                barrier.wait();
            }
        }
        None
    });
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    let hex = blake3_hex(&l1_wav());
    let pcm = pcm_file(&rig.tmp, &hex);
    let path = rig.tmp.write("a.wav", &l1_wav());

    for round in 0..20 {
        if !pcm.exists() {
            place_pcm(&rig.tmp, &hex, &L14_BYTES);
        }
        let barrier = Arc::new(Barrier::new(2));
        *slot.lock().unwrap() = Some(Arc::clone(&barrier));
        let remover = {
            let pcm = pcm.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let _ = std::fs::remove_file(pcm);
            })
        };
        rig.session.start_load(TrackRole::CoverVocal, path.clone());
        let events = wait_idle(&mut rig.session);
        remover.join().unwrap();
        assert!(
            has_track_added(&events) && !has_load_failed(&events),
            "{round} 回目の読み込みが TrackAdded で終わる: {events:?}"
        );
    }
}
