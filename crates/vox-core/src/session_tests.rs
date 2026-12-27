//! `Session` と読み込みのジョブのテスト (feature doc の `### 読み込みのジョブとドキュメント (vox-core)`)。
//! 期待値は feature doc の表の literal。 `<ハッシュ>` は blake3 を直接呼んで求める。
//! 止まる偽の処理は `observer_hook` で差し込み、同期はチャンネルと条件変数で取る。

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vox_io::Stage;

use crate::test_doubles::stop::{Gate, StopHandle};
use crate::test_support::{
    Capture, CountingDecoder, FakeFs, L1_SAMPLES, L14_BYTES, TempDir, WAIT_LIMIT, blake3_hex,
    config, l1_wav, load_and_wait, long_wav, panicking_hook, pcm_file, place_pcm, stepping_hook,
    stopping_hook, wait_events, wait_idle,
};
use crate::{
    Command, FrameCount, JobId, JobKind, JobStatus, LoadError, ObserverHook, Session, SessionEvent,
    SourceHash, TrackId, TrackRole,
};
use vox_testkit::wav_pcm16;

fn track_names(session: &Session) -> Vec<String> {
    session
        .document()
        .tracks()
        .iter()
        .map(|track| track.name.clone())
        .collect()
}

fn track_ids(session: &Session) -> Vec<u64> {
    session
        .document()
        .tracks()
        .iter()
        .map(|track| track.id.0)
        .collect()
}

fn track_count(session: &Session) -> usize {
    session.document().tracks().len()
}

/// 1 つのトラックを加えた出来事 (識別子 1)。
fn added(id: u64) -> SessionEvent {
    SessionEvent::TrackAdded(TrackId(id))
}

/// `CacheWriteFailed` が 1 件だけで、ファイル名が `file_name`、`pcm` フォルダが末尾に `\` を付けたパスであること。
fn assert_cache_write_failed(events: &[SessionEvent], expected_name: &str) {
    assert_eq!(events.len(), 1, "{events:?}");
    let SessionEvent::LoadFailed(LoadError::CacheWriteFailed { file_name, pcm_dir }) = &events[0]
    else {
        panic!("CacheWriteFailed のはず: {events:?}");
    };
    assert_eq!(file_name, expected_name);
    assert!(
        pcm_dir.to_string_lossy().ends_with("pcm\\"),
        "pcm_dir = {pcm_dir:?}"
    );
}

fn hash_of(session: &Session, index: usize) -> SourceHash {
    let tracks = session.document().tracks();
    assert!(
        index < tracks.len(),
        "トラックが {} 個しかない",
        tracks.len()
    );
    tracks[index].source
}

/// ジョブが 1 つだけ実行中で、その進捗の整数。
fn only_job_percent(session: &Session) -> u8 {
    let jobs = session.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    jobs[0].percent
}

/// `stopping_hook` が作った手を、ジョブを始めた順に `expected` 個取り出す。
fn stop_handles(handles: &Mutex<Vec<Arc<StopHandle>>>, expected: usize) -> Vec<Arc<StopHandle>> {
    let handles = handles.lock().unwrap().clone();
    assert_eq!(
        handles.len(),
        expected,
        "止まる偽の処理がジョブごとに作られる"
    );
    handles
}

/// L14 の先頭 8 バイトを `VOXPCM00` にしたバイト列 (L23 (a) の壊れた内容)。
fn l23_a_bytes() -> Vec<u8> {
    let mut bytes = L14_BYTES.to_vec();
    bytes[..8].copy_from_slice(b"VOXPCM00");
    bytes
}

// ---- L12、L13、L33 ----

#[test]
fn l12_copies_share_one_cache_file_and_the_registry_keeps_the_first_path() {
    let tmp = TempDir::new("l12");
    let bytes = l1_wav();
    let x = tmp.write("x/sine.wav", &bytes);
    let y = tmp.write("y/sine.wav", &bytes);
    let changed = wav_pcm16(1, 44100, &[0, 16384, -32768, 32766]);
    let z = tmp.write("z/sine.wav", &changed);
    let hash_hex = blake3_hex(&bytes);
    let mut session = Session::new(config(tmp.cache_dir()));

    load_and_wait(&mut session, TrackRole::CoverVocal, &x);
    load_and_wait(&mut session, TrackRole::CoverVocal, &y);

    assert_eq!(track_count(&session), 2);
    assert_eq!(hash_of(&session, 0).to_string(), hash_hex);
    assert_eq!(hash_of(&session, 1).to_string(), hash_hex);
    assert_eq!(tmp.pcm_files(), vec![format!("{hash_hex}.pcm")]);
    assert_eq!(session.registry().len(), 1);
    assert_eq!(
        session.registry().get(&hash_of(&session, 0)).unwrap().path,
        x
    );

    // サンプルを変えた WAV はハッシュが異なり、別のソースとして登録される
    load_and_wait(&mut session, TrackRole::CoverVocal, &z);
    let changed_hex = blake3_hex(&changed);
    assert_ne!(changed_hex, hash_hex);
    assert_eq!(hash_of(&session, 2).to_string(), changed_hex);
    assert_eq!(session.registry().len(), 2);
    assert_eq!(tmp.pcm_files(), {
        let mut names = vec![format!("{hash_hex}.pcm"), format!("{changed_hex}.pcm")];
        names.sort();
        names
    });
    // 最初のパスのまま変わらない
    assert_eq!(
        session.registry().get(&hash_of(&session, 1)).unwrap().path,
        x
    );
}

#[test]
fn l13_loading_the_same_file_twice_decodes_once_and_makes_two_tracks() {
    let tmp = TempDir::new("l13");
    let path = tmp.write("sine.wav", &l1_wav());
    let decoder = CountingDecoder::new();
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = decoder.clone();
    let mut session = Session::new(cfg);

    load_and_wait(&mut session, TrackRole::Karaoke, &path);
    load_and_wait(&mut session, TrackRole::CoverVocal, &path);

    assert_eq!(decoder.count(), 1);
    assert_eq!(track_count(&session), 2);
    assert_eq!(session.registry().len(), 1);
    assert_eq!(session.document().tracks()[0].role, TrackRole::Karaoke);
    assert_eq!(session.document().tracks()[1].role, TrackRole::CoverVocal);
}

#[test]
fn l33_track_name_is_the_file_name_without_the_last_extension() {
    let tmp = TempDir::new("l33");
    let bytes = l1_wav();
    let dot_wav = tmp.write(".wav", &bytes);
    let a_b_wav = tmp.write("a.b.wav", &bytes);
    let no_ext = tmp.write("noext", &bytes);
    let mut session = Session::new(config(tmp.cache_dir()));

    load_and_wait(&mut session, TrackRole::CoverVocal, &dot_wav);
    load_and_wait(&mut session, TrackRole::CoverVocal, &a_b_wav);
    load_and_wait(&mut session, TrackRole::CoverVocal, &no_ext);

    assert_eq!(track_names(&session), [".wav", "a.b", "noext"]);
}

// ---- L32 ----

#[test]
fn l32_tracks_are_appended_in_load_order_with_ids_from_1() {
    let tmp = TempDir::new("l32-sequential");
    let a = tmp.write("a.wav", &l1_wav());
    let b = tmp.write("b.wav", &wav_pcm16(1, 8000, &[1]));
    let c = tmp.write("c.wav", &wav_pcm16(2, 44100, &[1000, -1000]));
    let mut session = Session::new(config(tmp.cache_dir()));

    let (_, events_a) = load_and_wait(&mut session, TrackRole::CoverVocal, &a);
    let (_, events_b) = load_and_wait(&mut session, TrackRole::CoverVocal, &b);
    let (_, events_c) = load_and_wait(&mut session, TrackRole::CoverVocal, &c);

    assert_eq!(events_a, [added(1)]);
    assert_eq!(events_b, [added(2)]);
    assert_eq!(events_c, [added(3)]);
    assert_eq!(track_names(&session), ["a", "b", "c"]);
    assert_eq!(track_ids(&session), [1, 2, 3]);
}

#[test]
fn l32_tracks_are_appended_in_completion_order_when_jobs_overlap() {
    let tmp = TempDir::new("l32-overlap");
    let a = tmp.write("a.wav", &l1_wav());
    let b = tmp.write("b.wav", &wav_pcm16(1, 8000, &[1]));
    let (hook, handles) = stopping_hook(Stage::Decode, 0.5);
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = CountingDecoder::halfway();
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);

    let id_a = session.start_load(TrackRole::CoverVocal, a);
    let id_b = session.start_load(TrackRole::CoverVocal, b);
    let stops = stop_handles(&handles, 2);
    stops[0].wait_arrived();
    stops[1].wait_arrived();
    // ステータス表示の行は、始めた順
    assert_eq!(
        session.jobs(),
        vec![
            JobStatus {
                id: id_a,
                kind: JobKind::Load,
                file_name: "a.wav".to_string(),
                percent: 50
            },
            JobStatus {
                id: id_b,
                kind: JobKind::Load,
                file_name: "b.wav".to_string(),
                percent: 50
            },
        ]
    );

    // b を先に完了させる。 完了した順に末尾に加え、その行だけが消える
    stops[1].release();
    let events = wait_events(&mut session, 1);
    assert_eq!(events, [added(1)]);
    assert_eq!(track_names(&session), ["b"]);
    assert_eq!(
        session.jobs(),
        vec![JobStatus {
            id: id_a,
            kind: JobKind::Load,
            file_name: "a.wav".to_string(),
            percent: 50
        }]
    );

    stops[0].release();
    let events = wait_idle(&mut session);
    assert_eq!(events, [added(2)]);
    assert_eq!(track_names(&session), ["b", "a"]);
    assert_eq!(track_ids(&session), [1, 2]);
    assert!(session.jobs().is_empty());
}

// ---- L15、L36、L28 (止まる偽の処理) ----

#[test]
fn l15_cancelling_a_stopped_job_adds_no_track_and_leaves_no_cache_file() {
    let tmp = TempDir::new("l15");
    let path = tmp.write("sine.wav", &l1_wav());
    let (hook, handles) = stopping_hook(Stage::Decode, 0.5);
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = CountingDecoder::halfway();
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);

    let id = session.start_load(TrackRole::CoverVocal, path);
    let stop = stop_handles(&handles, 1).remove(0);
    stop.wait_arrived();
    // ハッシュの計算は済んでいるため (1 + 0.5 + 0) ÷ 3 × 100 = 50。 一時ファイルは書きかけで残っている
    assert_eq!(
        session.jobs(),
        vec![JobStatus {
            id,
            kind: JobKind::Load,
            file_name: "sine.wav".to_string(),
            percent: 50
        }]
    );
    assert!(session.has_running_jobs());
    assert_eq!(tmp.tmp_files().len(), 1);

    session.cancel_job(id);
    stop.release();
    let events = wait_idle(&mut session);

    assert!(
        events.is_empty(),
        "キャンセルは出来事にならない: {events:?}"
    );
    assert_eq!(track_count(&session), 0);
    assert!(tmp.pcm_files().is_empty(), "{:?}", tmp.pcm_files());
    assert!(session.jobs().is_empty());
    assert!(!session.has_running_jobs());
    assert_eq!(session.registry().len(), 0);
}

#[test]
fn l36_cancelling_during_peaks_keeps_the_pcm_and_removes_tmp_files() {
    let tmp = TempDir::new("l36");
    let bytes = long_wav();
    let path = tmp.write("long.wav", &bytes);
    let (hook, handles) = stopping_hook(Stage::Peaks, 0.5);
    let mut cfg = config(tmp.cache_dir());
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);

    let id = session.start_load(TrackRole::CoverVocal, path);
    let stop = stop_handles(&handles, 1).remove(0);
    stop.wait_arrived();
    session.cancel_job(id);
    stop.release();
    let events = wait_idle(&mut session);

    assert!(events.is_empty());
    assert_eq!(track_count(&session), 0);
    assert_eq!(tmp.pcm_files(), vec![format!("{}.pcm", blake3_hex(&bytes))]);
    assert_eq!(session.registry().len(), 0);
    assert!(session.jobs().is_empty());
}

/// L28: 止まっている間のジョブの進捗の整数を読み、ジョブをキャンセルして終わらせる。
fn percent_while_stopped(
    label: &str,
    file_name: &str,
    bytes: &[u8],
    stage: Stage,
    at: f64,
    existing_pcm: Option<&[u8]>,
) -> u8 {
    let tmp = TempDir::new(label);
    let path = tmp.write(file_name, bytes);
    if let Some(existing) = existing_pcm {
        place_pcm(&tmp, &blake3_hex(bytes), existing);
    }
    let (hook, handles) = stopping_hook(stage, at);
    let mut cfg = config(tmp.cache_dir());
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);

    let id = session.start_load(TrackRole::CoverVocal, path);
    let stop = stop_handles(&handles, 1).remove(0);
    stop.wait_arrived();
    let percent = only_job_percent(&session);
    session.cancel_job(id);
    stop.release();
    wait_idle(&mut session);
    percent
}

#[test]
fn l28_a_progress_is_16_when_the_hash_is_half_done() {
    // 512 KiB のファイル。 ハッシュは 256 KiB ずつ読むため、1 回目の区切りで割合 0.5 になる
    let percent =
        percent_while_stopped("l28a", "a.wav", &vec![0u8; 524_288], Stage::Hash, 0.5, None);
    assert_eq!(percent, 16);
}

#[test]
fn l28_b_progress_is_33_when_the_hash_is_done_and_decode_has_not_started() {
    let percent = percent_while_stopped("l28b", "sine.wav", &l1_wav(), Stage::Decode, 0.0, None);
    assert_eq!(percent, 33);
}

#[test]
fn l28_c_progress_is_83_when_peaks_are_half_done() {
    let percent = percent_while_stopped("l28c", "long.wav", &long_wav(), Stage::Peaks, 0.5, None);
    assert_eq!(percent, 83);
}

#[test]
fn l28_d_progress_counts_decode_as_done_when_an_existing_pcm_is_used() {
    let percent = percent_while_stopped(
        "l28d",
        "sine.wav",
        &l1_wav(),
        Stage::Peaks,
        0.0,
        Some(&L14_BYTES),
    );
    assert_eq!(percent, 66);
}

// ---- L16 ----

#[test]
fn l16_progress_never_decreases_starts_at_0_or_more_and_ends_at_100() {
    let tmp = TempDir::new("l16");
    let path = tmp.write("sine.wav", &l1_wav());
    let (hook, arrived, go) = stepping_hook();
    let mut cfg = config(tmp.cache_dir());
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);

    session.start_load(TrackRole::CoverVocal, path);
    // 通知のたびにジョブが止まる。 通知の直後の進捗を読んで、次へ進める。 最後の通知はピークの作成が終わったとき
    let mut percents: Vec<u8> = Vec::new();
    loop {
        let message = arrived.recv_timeout(WAIT_LIMIT);
        assert!(message.is_ok(), "通知が届く: {message:?}");
        let (stage, fraction) = message.unwrap();
        percents.push(only_job_percent(&session));
        go.send(()).unwrap();
        if stage == Stage::Peaks && fraction >= 1.0 {
            break;
        }
    }
    let events = wait_idle(&mut session);

    assert_eq!(events, [added(1)]);
    assert!(percents.len() >= 4, "{percents:?}");
    assert!(
        percents.windows(2).all(|pair| pair[0] <= pair[1]),
        "{percents:?}"
    );
    assert_eq!(*percents.last().unwrap(), 100);
    // 100 はジョブの最後の処理が終わったときだけ
    assert!(
        percents[..percents.len() - 1].iter().all(|p| *p < 100),
        "{percents:?}"
    );
}

// ---- L17 ----

/// 同じ WAV の読み込みを 2 つ始め、どちらもデコードの割合 0.5 で止める。
fn two_stopped_jobs(tmp: &TempDir) -> (Session, Vec<JobId>, Vec<Arc<StopHandle>>) {
    let path = tmp.write("sine.wav", &l1_wav());
    let (hook, handles) = stopping_hook(Stage::Decode, 0.5);
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = CountingDecoder::halfway();
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);
    let first = session.start_load(TrackRole::CoverVocal, path.clone());
    let second = session.start_load(TrackRole::CoverVocal, path);
    let stops = stop_handles(&handles, 2);
    stops[0].wait_arrived();
    stops[1].wait_arrived();
    (session, vec![first, second], stops)
}

#[test]
fn l17_two_parallel_jobs_of_the_same_file_both_complete() {
    let tmp = TempDir::new("l17-both");
    let hash_hex = blake3_hex(&l1_wav());
    let (mut session, _, stops) = two_stopped_jobs(&tmp);
    // 一時ファイルはジョブごとに別の名前
    assert_eq!(tmp.tmp_files().len(), 2);

    stops[0].release();
    stops[1].release();
    let events = wait_idle(&mut session);

    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(track_count(&session), 2);
    assert_eq!(session.registry().len(), 1);
    assert_eq!(tmp.pcm_files(), vec![format!("{hash_hex}.pcm")]);
}

#[test]
fn l17_cancelling_one_of_two_parallel_jobs_leaves_the_other_complete() {
    let tmp = TempDir::new("l17-one");
    let hash_hex = blake3_hex(&l1_wav());
    let (mut session, ids, stops) = two_stopped_jobs(&tmp);

    session.cancel_job(ids[0]);
    stops[0].release();
    stops[1].release();
    let events = wait_idle(&mut session);

    assert_eq!(events, [added(1)]);
    assert_eq!(track_count(&session), 1);
    assert_eq!(session.registry().len(), 1);
    assert_eq!(tmp.pcm_files(), vec![format!("{hash_hex}.pcm")]);
}

// ---- L18 ----

/// リネームに失敗する偽のファイル操作を持つ設定。 `on_rename` は (何回目か 0 始まり、一時ファイル、リネーム先) で呼ばれ、
/// `Ok` を返すと実際にリネームする。
fn rename_config(
    tmp: &TempDir,
    on_rename: impl Fn(usize, &Path) -> std::io::Result<()> + Send + Sync + 'static,
) -> (crate::SessionConfig, Arc<Mutex<Vec<String>>>) {
    let names = Arc::new(Mutex::new(Vec::<String>::new()));
    let recorded = Arc::clone(&names);
    let calls = AtomicUsize::new(0);
    let fs = FakeFs {
        rename: Some(Box::new(move |from, to| {
            recorded
                .lock()
                .unwrap()
                .push(from.file_name().unwrap().to_string_lossy().into_owned());
            let call = calls.fetch_add(1, Ordering::SeqCst);
            on_rename(call, to)?;
            std::fs::rename(from, to)
        })),
        ..FakeFs::default()
    };
    let mut cfg = config(tmp.cache_dir());
    cfg.fs = Arc::new(fs);
    (cfg, names)
}

/// リネーム先に `bytes` を置いてから、リネームを失敗させる。
fn fail_after_placing(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(to, bytes).unwrap();
    Err(std::io::Error::other("リネームの失敗 (テスト)"))
}

fn assert_tmp_names(names: &Mutex<Vec<String>>, hash_hex: &str, id: JobId, expected_calls: usize) {
    let expected = format!("{hash_hex}.{}-{}.pcm.tmp", std::process::id(), id.0);
    let names = names.lock().unwrap();
    assert_eq!(names.len(), expected_calls, "{names:?}");
    assert!(names.iter().all(|name| *name == expected), "{names:?}");
}

#[test]
fn l18_a_rename_failure_with_a_valid_existing_pcm_uses_the_existing_one() {
    let tmp = TempDir::new("l18a");
    let bytes = l1_wav();
    let path = tmp.write("sine.wav", &bytes);
    let hash_hex = blake3_hex(&bytes);
    let (cfg, names) = rename_config(&tmp, |_, to| fail_after_placing(to, &L14_BYTES));
    let mut session = Session::new(cfg);

    let (id, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);

    assert_eq!(events, [added(1)]);
    assert_tmp_names(&names, &hash_hex, id, 1);
    assert!(tmp.tmp_files().is_empty());
    assert_eq!(tmp.pcm_files(), vec![format!("{hash_hex}.pcm")]);
}

#[test]
fn l18_b_a_rename_failure_without_an_existing_pcm_is_a_cache_write_failure() {
    let tmp = TempDir::new("l18b");
    let bytes = l1_wav();
    let path = tmp.write("sine.wav", &bytes);
    let hash_hex = blake3_hex(&bytes);
    let (cfg, names) = rename_config(&tmp, |_, _| Err(std::io::Error::other("失敗 (テスト)")));
    let mut session = Session::new(cfg);

    let (id, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);

    assert_cache_write_failed(&events, "sine.wav");
    assert_tmp_names(&names, &hash_hex, id, 1);
    assert_eq!(track_count(&session), 0);
    assert!(tmp.tmp_files().is_empty());
}

#[test]
fn l18_c_a_broken_existing_pcm_is_removed_and_the_rename_is_retried_once() {
    let tmp = TempDir::new("l18c");
    let bytes = l1_wav();
    let path = tmp.write("sine.wav", &bytes);
    let hash_hex = blake3_hex(&bytes);
    let broken = l23_a_bytes();
    let (cfg, names) = rename_config(&tmp, move |call, to| {
        if call == 0 {
            fail_after_placing(to, &broken)
        } else {
            Ok(())
        }
    });
    let mut session = Session::new(cfg);

    let (id, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);

    assert_eq!(events, [added(1)]);
    assert_tmp_names(&names, &hash_hex, id, 2);
    assert_eq!(std::fs::read(pcm_file(&tmp, &hash_hex)).unwrap(), L14_BYTES);
    assert!(tmp.tmp_files().is_empty());
}

#[test]
fn l18_d_the_retried_rename_failing_too_is_a_cache_write_failure() {
    let tmp = TempDir::new("l18d");
    let bytes = l1_wav();
    let path = tmp.write("sine.wav", &bytes);
    let hash_hex = blake3_hex(&bytes);
    let broken = l23_a_bytes();
    let (cfg, names) = rename_config(&tmp, move |call, to| {
        if call == 0 {
            fail_after_placing(to, &broken)
        } else {
            Err(std::io::Error::other("やり直しも失敗 (テスト)"))
        }
    });
    let mut session = Session::new(cfg);

    let (id, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);

    assert_cache_write_failed(&events, "sine.wav");
    assert_tmp_names(&names, &hash_hex, id, 2);
    assert_eq!(track_count(&session), 0);
    assert!(tmp.tmp_files().is_empty());
}

// ---- L19 ----

#[test]
fn l19_a_file_with_zero_frames_fails_while_a_file_with_one_frame_loads() {
    let tmp = TempDir::new("l19");
    let empty = tmp.write("empty.wav", &wav_pcm16(1, 44100, &[]));
    let one = tmp.write("one.wav", &wav_pcm16(1, 8000, &[1]));
    let mut session = Session::new(config(tmp.cache_dir()));

    let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &empty);
    assert_eq!(
        events,
        [SessionEvent::LoadFailed(LoadError::DecodeFailed {
            file_name: "empty.wav".to_string()
        })]
    );
    assert_eq!(track_count(&session), 0);
    assert!(tmp.tmp_files().is_empty());

    let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &one);
    assert_eq!(events, [added(1)]);
    assert_eq!(track_count(&session), 1);
}

#[test]
fn a_missing_file_is_reported_as_not_found_and_its_row_is_removed() {
    let tmp = TempDir::new("missing");
    let missing = tmp.path().join("missing.wav");
    let mut session = Session::new(config(tmp.cache_dir()));

    let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &missing);

    assert_eq!(
        events,
        [SessionEvent::LoadFailed(LoadError::NotFound {
            path: missing
        })]
    );
    assert!(session.jobs().is_empty());
    assert_eq!(track_count(&session), 0);
}

// ---- L21 ----

#[test]
fn l21_samples_are_read_from_the_memory_mapped_cache_file() {
    let tmp = TempDir::new("l21");
    let bytes = l1_wav();
    let path = tmp.write("sine.wav", &bytes);
    let hash_hex = blake3_hex(&bytes);
    let mut session = Session::new(config(tmp.cache_dir()));
    load_and_wait(&mut session, TrackRole::CoverVocal, &path);
    let hash = hash_of(&session, 0);

    // 元のファイルを消しても、キャッシュファイルから読める
    std::fs::remove_file(&path).unwrap();
    assert_eq!(session.source_samples(&hash).unwrap(), L1_SAMPLES);

    // キャッシュファイルのデータ部の先頭 4 バイト (位置 32) を 0.25 に書き換えると、読み直した値が変わる
    // (ヒープに複製せず、メモリマップを読んでいる)
    {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(pcm_file(&tmp, &hash_hex))
            .unwrap();
        file.seek(SeekFrom::Start(32)).unwrap();
        file.write_all(&[0x00, 0x00, 0x80, 0x3E]).unwrap();
        file.flush().unwrap();
    }
    assert_eq!(session.source_samples(&hash).unwrap()[0], 0.25);
}

#[test]
fn the_registry_returns_nothing_for_an_unknown_hash() {
    let tmp = TempDir::new("unknown-hash");
    let session = Session::new(config(tmp.cache_dir()));
    let unknown = SourceHash([9; 32]);
    assert!(session.registry().get(&unknown).is_none());
    assert!(session.source_samples(&unknown).is_none());
    assert!(session.peaks(&unknown).is_none());
    assert_eq!(session.registry().len(), 0);
    assert!(session.registry().is_empty());
}

#[test]
fn the_job_builds_the_waveform_peaks_and_registers_the_source_info() {
    let tmp = TempDir::new("peaks");
    let path = tmp.write("sine.wav", &l1_wav());
    let mut session = Session::new(config(tmp.cache_dir()));
    load_and_wait(&mut session, TrackRole::CoverVocal, &path);
    let hash = hash_of(&session, 0);

    let peaks = session.peaks(&hash).expect("ジョブがピークを作る");
    assert_eq!(peaks.levels(), 8..=8);
    assert_eq!(peaks.block(0, 8, 0), (-1.0, L1_SAMPLES[3]));
    let source = session.registry().get(&hash).unwrap();
    assert_eq!(source.hash, hash);
    assert_eq!(source.path, path);
    assert_eq!(source.sample_rate, 44100);
    assert_eq!(source.channels, 1);
    assert_eq!(source.frames, FrameCount(4));
}

// ---- L23 ----

/// L1 の WAV の `<ハッシュ>.pcm` を事前に置いてから読み込む。
struct Preplaced {
    tmp: TempDir,
    session: Session,
    decoder: Arc<CountingDecoder>,
    events: Vec<SessionEvent>,
    hash_hex: String,
}

fn load_l1_with_existing_pcm(label: &str, existing: &[u8], fs: Option<FakeFs>) -> Preplaced {
    let tmp = TempDir::new(label);
    let bytes = l1_wav();
    let path = tmp.write("sine.wav", &bytes);
    let hash_hex = blake3_hex(&bytes);
    place_pcm(&tmp, &hash_hex, existing);
    let decoder = CountingDecoder::new();
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = decoder.clone();
    if let Some(fs) = fs {
        cfg.fs = Arc::new(fs);
    }
    let mut session = Session::new(cfg);
    let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);
    Preplaced {
        tmp,
        session,
        decoder,
        events,
        hash_hex,
    }
}

#[test]
fn l23_a_pcm_with_a_wrong_magic_is_decoded_again() {
    let run = load_l1_with_existing_pcm("l23a", &l23_a_bytes(), None);
    assert_eq!(run.decoder.count(), 1);
    assert_eq!(
        std::fs::read(pcm_file(&run.tmp, &run.hash_hex)).unwrap(),
        L14_BYTES
    );
    assert_eq!(run.events, [added(1)]);
    assert_eq!(track_count(&run.session), 1);
}

#[test]
fn l23_b_a_pcm_that_is_4_bytes_short_is_decoded_again() {
    let run = load_l1_with_existing_pcm("l23b", &L14_BYTES[..44], None);
    assert_eq!(run.decoder.count(), 1);
    assert_eq!(
        std::fs::read(pcm_file(&run.tmp, &run.hash_hex)).unwrap(),
        L14_BYTES
    );
    assert_eq!(track_count(&run.session), 1);
}

#[test]
fn l23_c_a_valid_existing_pcm_is_used_without_decoding() {
    let run = load_l1_with_existing_pcm("l23c", &L14_BYTES, None);
    assert_eq!(run.decoder.count(), 0);
    assert_eq!(run.events, [added(1)]);
    assert_eq!(track_count(&run.session), 1);
    assert_eq!(
        std::fs::read(pcm_file(&run.tmp, &run.hash_hex)).unwrap(),
        L14_BYTES
    );
    assert_eq!(
        run.session
            .source_samples(&hash_of(&run.session, 0))
            .unwrap(),
        L1_SAMPLES
    );
}

#[test]
fn l23_d_a_broken_pcm_that_cannot_be_removed_is_a_cache_write_failure() {
    let fs = FakeFs {
        remove_file: Some(Box::new(|path| {
            if path.extension().is_some_and(|ext| ext == "pcm") {
                Err(std::io::Error::other("削除の失敗 (テスト)"))
            } else {
                std::fs::remove_file(path)
            }
        })),
        ..FakeFs::default()
    };
    let run = load_l1_with_existing_pcm("l23d", &l23_a_bytes(), Some(fs));
    assert_cache_write_failed(&run.events, "sine.wav");
    assert_eq!(track_count(&run.session), 0);
    assert!(run.tmp.tmp_files().is_empty());
}

// ---- L27 ----

fn l14_with(change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut bytes = L14_BYTES.to_vec();
    change(&mut bytes);
    bytes
}

#[test]
fn l27_broken_headers_are_removed_and_decoded_again() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "a チャンネル数 3",
            l14_with(|b| b[12..14].copy_from_slice(&3u16.to_le_bytes())),
        ),
        (
            "b チャンネル数 0",
            l14_with(|b| b[12..14].copy_from_slice(&0u16.to_le_bytes())),
        ),
        (
            "c サンプルレート 7999",
            l14_with(|b| b[8..12].copy_from_slice(&7999u32.to_le_bytes())),
        ),
        (
            "d サンプルレート 384001",
            l14_with(|b| b[8..12].copy_from_slice(&384_001u32.to_le_bytes())),
        ),
        (
            "e フレーム数 0 でデータ部なし",
            l14_with(|b| {
                b[16..24].copy_from_slice(&0u64.to_le_bytes());
                b.truncate(32);
            }),
        ),
        (
            "f 位置 14 が 01 00",
            l14_with(|b| b[14..16].copy_from_slice(&[0x01, 0x00])),
        ),
        ("g 位置 31 が 01", l14_with(|b| b[31] = 0x01)),
    ];
    for (label, existing) in cases {
        let run = load_l1_with_existing_pcm("l27-broken", &existing, None);
        assert_eq!(run.decoder.count(), 1, "{label}");
        assert_eq!(
            std::fs::read(pcm_file(&run.tmp, &run.hash_hex)).unwrap(),
            L14_BYTES,
            "{label}"
        );
        assert_eq!(run.events, [added(1)], "{label}");
    }
}

#[test]
fn l27_headers_at_the_edge_of_validity_are_used_without_decoding() {
    // (ラベル, 置く `.pcm`, サンプルレート, チャンネル数, フレーム数)
    let cases: Vec<(&str, Vec<u8>, u32, u16, u64)> = vec![
        (
            "h サンプルレート 8000",
            l14_with(|b| b[8..12].copy_from_slice(&8000u32.to_le_bytes())),
            8000,
            1,
            4,
        ),
        (
            "i サンプルレート 384000",
            l14_with(|b| b[8..12].copy_from_slice(&384_000u32.to_le_bytes())),
            384_000,
            1,
            4,
        ),
        (
            "j チャンネル数 2 でフレーム数 2",
            l14_with(|b| {
                b[12..14].copy_from_slice(&2u16.to_le_bytes());
                b[16..24].copy_from_slice(&2u64.to_le_bytes());
            }),
            44100,
            2,
            2,
        ),
        (
            "k フレーム数 1 でデータ部は 4 バイト",
            l14_with(|b| {
                b[16..24].copy_from_slice(&1u64.to_le_bytes());
                b.truncate(36);
            }),
            44100,
            1,
            1,
        ),
    ];
    for (label, existing, sample_rate, channels, frames) in cases {
        let run = load_l1_with_existing_pcm("l27-valid", &existing, None);
        assert_eq!(run.decoder.count(), 0, "{label}");
        assert_eq!(run.events, [added(1)], "{label}");
        let source = run
            .session
            .registry()
            .get(&hash_of(&run.session, 0))
            .unwrap()
            .clone();
        assert_eq!(source.sample_rate, sample_rate, "{label}");
        assert_eq!(source.channels, channels, "{label}");
        assert_eq!(source.frames, FrameCount(frames), "{label}");
        // 置いた `.pcm` はそのまま
        assert_eq!(
            std::fs::read(pcm_file(&run.tmp, &run.hash_hex)).unwrap(),
            existing,
            "{label}"
        );
    }
}

// ---- L34 ----

fn load_sine_with_fs(label: &str, fs: FakeFs) -> (TempDir, Session, Vec<SessionEvent>) {
    let tmp = TempDir::new(label);
    let path = tmp.write("sine.wav", &l1_wav());
    let mut cfg = config(tmp.cache_dir());
    cfg.fs = Arc::new(fs);
    let mut session = Session::new(cfg);
    let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);
    (tmp, session, events)
}

#[test]
fn l34_a_failing_pcm_folder_creation_is_a_cache_write_failure() {
    let fs = FakeFs {
        create_dir_all: Some(Box::new(|path| {
            if path.file_name().is_some_and(|name| name == "pcm") {
                Err(std::io::Error::other("フォルダを作れない (テスト)"))
            } else {
                std::fs::create_dir_all(path)
            }
        })),
        ..FakeFs::default()
    };
    let (tmp, session, events) = load_sine_with_fs("l34a", fs);
    assert_cache_write_failed(&events, "sine.wav");
    assert_eq!(track_count(&session), 0);
    assert!(tmp.tmp_files().is_empty());
}

#[test]
fn l34_b_a_failing_memory_map_is_a_cache_write_failure() {
    let fs = FakeFs {
        map_fails: true,
        ..FakeFs::default()
    };
    let (tmp, session, events) = load_sine_with_fs("l34b", fs);
    assert_cache_write_failed(&events, "sine.wav");
    assert_eq!(track_count(&session), 0);
    assert!(tmp.tmp_files().is_empty());
}

// ---- コマンドと window を閉じるときのキャンセル ----

#[test]
fn apply_replaces_the_document_with_a_new_version() {
    let tmp = TempDir::new("apply");
    let path = tmp.write("karaoke.wav", &l1_wav());
    let mut session = Session::new(config(tmp.cache_dir()));
    load_and_wait(&mut session, TrackRole::Karaoke, &path);
    let before = Arc::clone(session.document());
    let sources = session.registry().len();

    let changed = session.apply(Command::SetName {
        track: TrackId(1),
        name: "renamed".to_string(),
    });

    assert!(changed);
    assert_eq!(before.tracks()[0].name, "karaoke");
    assert!(!Arc::ptr_eq(&before, session.document()));
    assert_eq!(track_names(&session), ["renamed"]);
    assert_eq!(track_ids(&session), [1]);
    // コマンドは登録簿を変えない
    assert_eq!(session.registry().len(), sources);
}

#[test]
fn apply_keeps_the_version_when_the_command_does_not_change_the_document() {
    let tmp = TempDir::new("apply-none");
    let path = tmp.write("karaoke.wav", &l1_wav());
    let mut session = Session::new(config(tmp.cache_dir()));
    load_and_wait(&mut session, TrackRole::Karaoke, &path);
    let before = Arc::clone(session.document());

    // 同じ値の設定、ドキュメントにないトラック、登録簿にないソースの追加
    let same = session.apply(Command::SetMute {
        track: TrackId(1),
        on: false,
    });
    let ghost = session.apply(Command::RemoveTrack { track: TrackId(9) });
    let unregistered = session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source: SourceHash([5; 32]),
        name: "ghost".to_string(),
    });

    assert!(!same);
    assert!(!ghost);
    assert!(!unregistered);
    assert!(Arc::ptr_eq(&before, session.document()));
}

#[test]
fn cancel_all_and_wait_stops_every_job_and_removes_the_tmp_files() {
    let tmp = TempDir::new("close-window");
    let (mut session, _, stops) = two_stopped_jobs(&tmp);
    assert_eq!(tmp.tmp_files().len(), 2);
    let released = AtomicBool::new(false);

    std::thread::scope(|scope| {
        scope.spawn(|| {
            // ジョブは止まっていて、終わるまで待つ呼び出しは戻れない。 呼び出しが待っていれば、戻る前に再開される
            std::thread::sleep(Duration::from_millis(50));
            released.store(true, Ordering::SeqCst);
            for stop in &stops {
                stop.release();
            }
        });
        session.cancel_all_and_wait();
        assert!(
            released.load(Ordering::SeqCst),
            "ジョブが終わるのを待たずに戻った"
        );
    });

    assert!(!session.has_running_jobs());
    assert!(session.jobs().is_empty());
    assert!(tmp.tmp_files().is_empty(), "{:?}", tmp.tmp_files());
    // 閉じる操作の後は、トラックを加えない
    assert!(session.poll().is_empty());
    assert_eq!(track_count(&session), 0);
    assert_eq!(session.registry().len(), 0);
}

// ---- 読み込みのジョブの panic と、セッションを捨てるときの挙動: 今の挙動の特性のテスト (f016 の J4) ----

#[test]
fn j4_a_panicking_load_reports_decode_failed_with_the_file_name() {
    let tmp = TempDir::new("j4-load");
    let path = tmp.write("song.wav", &l1_wav());
    let (hook, armed) = panicking_hook(false);
    let mut cfg = config(tmp.cache_dir());
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);
    armed.store(true, Ordering::SeqCst);

    let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);

    assert_eq!(
        events,
        [SessionEvent::LoadFailed(LoadError::DecodeFailed {
            file_name: "song.wav".to_string()
        })]
    );
    assert_eq!(track_count(&session), 0);
    assert_eq!(session.registry().len(), 0);
    assert!(session.jobs().is_empty());
}

/// 進捗の通知を数え、デコードの割合 0.5 の最初の通知で、テストが再開させるまで止まる受け手。
/// ワーカーのスレッドが終わって受け手を捨てたとき、`done` に知らせる。
struct CountingStopper {
    calls: Arc<AtomicUsize>,
    fired: AtomicBool,
    arrived: crossbeam_channel::Sender<()>,
    gate: Arc<Gate>,
    done: crossbeam_channel::Sender<()>,
}

impl vox_io::LoadObserver for CountingStopper {
    fn progress(&self, stage: Stage, fraction: f64) -> vox_io::Flow {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if stage == Stage::Decode && fraction >= 0.5 && !self.fired.swap(true, Ordering::SeqCst) {
            let _ = self.arrived.send(());
            self.gate.wait_open();
        }
        vox_io::Flow::Continue
    }
}

impl Drop for CountingStopper {
    fn drop(&mut self) {
        let _ = self.done.send(());
    }
}

#[test]
fn dropping_the_session_requests_cancel_and_does_not_wait() {
    let tmp = TempDir::new("drop-session");
    let path = tmp.write("sine.wav", &l1_wav());
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Gate::new();
    let (arrived_tx, arrived_rx) = crossbeam_channel::bounded(1);
    let (done_tx, done_rx) = crossbeam_channel::bounded(1);
    let hook: ObserverHook = {
        let calls = Arc::clone(&calls);
        let gate = Arc::clone(&gate);
        Arc::new(move |_id: JobId| {
            Arc::new(CountingStopper {
                calls: Arc::clone(&calls),
                fired: AtomicBool::new(false),
                arrived: arrived_tx.clone(),
                gate: Arc::clone(&gate),
                done: done_tx.clone(),
            }) as Arc<dyn vox_io::LoadObserver>
        })
    };
    let mut cfg = config(tmp.cache_dir());
    cfg.decoder = CountingDecoder::halfway();
    cfg.observer_hook = Some(hook);
    let mut session = Session::new(cfg);
    session.start_load(TrackRole::CoverVocal, path);
    let arrived = arrived_rx.recv_timeout(WAIT_LIMIT);
    assert!(arrived.is_ok(), "ジョブが止まる位置に届く: {arrived:?}");
    let calls_at_stop = calls.load(Ordering::SeqCst);

    // ジョブは止まったまま。 捨てる操作は、ジョブが終わるのを待たずに戻る
    drop(session);
    assert!(
        done_rx.try_recv().is_err(),
        "ジョブが終わるのを待って戻った"
    );

    // 再開させると、通知の後でキャンセルが見つかり、これ以上通知を受けずに終わる
    gate.open();
    let done = done_rx.recv_timeout(WAIT_LIMIT);
    assert!(done.is_ok(), "ジョブが終わる: {done:?}");
    assert_eq!(calls.load(Ordering::SeqCst), calls_at_stop);
}

#[test]
fn j4_a_spawn_failure_of_load_reports_decode_failed_with_the_file_name() {
    let capture = Capture::start();
    let tmp = TempDir::new("j4-load-spawn");
    let path = tmp.write("song.wav", &l1_wav());
    let mut session = Session::new(config(tmp.cache_dir()));
    session.job_host().fail_next_spawn();

    let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, &path);

    assert_eq!(
        events,
        [SessionEvent::LoadFailed(LoadError::DecodeFailed {
            file_name: "song.wav".to_string()
        })]
    );
    assert_eq!(track_count(&session), 0);
    assert_eq!(session.registry().len(), 0);
    assert!(session.jobs().is_empty());
    // スレッドを作れなかったので、panic を捕まえていない
    assert_eq!(capture.lines("panic caught").len(), 0);
    assert_eq!(capture.lines("job started").len(), 1);
    assert_eq!(capture.lines("job failed").len(), 1);
}
