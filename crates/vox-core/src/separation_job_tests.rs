//! 分離のジョブと結果の反映 (f226) のテスト。 分離は `FakeSeparator`、モデルは `SMALL_MODELS` を使う。
//! 同期は `StopHandle` と `poll` で取り、時間では待たない。

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use vox_engine::FakeOutput;
use vox_io::source_files::source_file_name;
use vox_io::{Flow, LoadObserver, Stage};
use vox_model::{FrameOffset, GeneratedFrom, SourceHash, TrackId};

use crate::autosave_tests::{AutosaveRig, s};
use crate::project_tests::{Rig, device};
use crate::separation_job::input_failure;
use crate::test_doubles::autosave_fs::ScriptAutosaveFs;
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_doubles::separation::{
    FakeSeparator, SMALL_MODELS, SeparateStep, place_small_model,
};
use crate::test_doubles::stop::{StopHandle, StopSignal};
use crate::test_support::{
    TempDir, WAIT_LIMIT, config, l1_wav, load_and_wait, load_track, wait_idle,
};
use crate::{
    Command, JobId, JobKind, JobStatus, ObserverHook, RemoveModelError, SeparationDevice,
    SeparationError, SeparationFailure, SeparationStatus, Session, SessionConfig, SessionEvent,
    TrackRole,
};

// ---- 治具 ----

pub(crate) const GPU_BYTES: u64 = 8_000_000_000;

/// 分離を偽物にした、小さなモデルのセッション。
pub(crate) fn rig_with_separator(
    separator: &Arc<FakeSeparator>,
    edit: impl FnOnce(&mut SessionConfig),
) -> Rig {
    let tmp = TempDir::new("separation-job");
    let fake = FakeOutput::new(vec![device(&[44100, 48000])]);
    let mut session_config = config(tmp.cache_dir());
    session_config.output = Arc::new(fake.clone());
    session_config.vocal_separator = separator.clone();
    session_config.separation_models = SMALL_MODELS;
    edit(&mut session_config);
    let mut rig = Rig {
        session: Session::new(session_config),
        fake,
        files: 0,
        tmp,
    };
    rig.session.wait_audio_idle();
    rig
}

/// すべてのモデルを置いて、GPU を調べ終える。
fn prepare_models(session: &mut Session) {
    let files = session.separation_model_files();
    for model in SMALL_MODELS {
        place_small_model(&files.model_dir(model), model);
    }
    session.refresh_separation_models();
    session.start_gpu_probe();
    wait_idle(session);
}

fn load(
    session: &mut Session,
    tmp: &TempDir,
    role: TrackRole,
    name: &str,
    bytes: &[u8],
) -> TrackId {
    let path = tmp.write(name, bytes);
    let (_, events) = load_and_wait(session, role, &path);
    let added = events.iter().find_map(|event| match event {
        SessionEvent::TrackAdded(id) => Some(*id),
        _ => None,
    });
    added.expect("トラックが加わる")
}

/// オリジナル音源 `song.wav` を読み込み、モデルを置いた、自動保存つきのセッション。
pub(crate) struct Harness {
    pub(crate) auto: AutosaveRig,
    pub(crate) separator: Arc<FakeSeparator>,
    pub(crate) original: TrackId,
    source: SourceHash,
}

impl Harness {
    fn new() -> Harness {
        Harness::with(FakeSeparator::with_gpu(GPU_BYTES))
    }

    fn with(separator: Arc<FakeSeparator>) -> Harness {
        Harness::configured(separator, |_| {})
    }

    pub(crate) fn configured(
        separator: Arc<FakeSeparator>,
        edit: impl FnOnce(&mut SessionConfig),
    ) -> Harness {
        let rig = rig_with_separator(&separator, edit);
        let mut auto = AutosaveRig::start(rig, ScriptAutosaveFs::new(), 0, "autosave");
        prepare_models(&mut auto.rig.session);
        let original = load(
            &mut auto.rig.session,
            &auto.rig.tmp,
            TrackRole::OriginalMix,
            "song.wav",
            &l1_wav(),
        );
        let source = auto.rig.session.document().tracks()[0].source;
        Harness {
            auto,
            separator,
            original,
            source,
        }
    }

    /// カラオケを読み込んでからオリジナル音源を読み込んだもの。 「元に戻す」1 回で、カラオケだけの版になる。
    fn with_karaoke_first() -> Harness {
        let mut h = Harness::new();
        assert!(h.session().undo());
        load(
            &mut h.auto.rig.session,
            &h.auto.rig.tmp,
            TrackRole::Karaoke,
            "karaoke.wav",
            &vox_testkit::wav_pcm16(1, 44100, &[1, 2, 3]),
        );
        h.original = load(
            &mut h.auto.rig.session,
            &h.auto.rig.tmp,
            TrackRole::OriginalMix,
            "song.wav",
            &l1_wav(),
        );
        h
    }

    pub(crate) fn session(&mut self) -> &mut Session {
        &mut self.auto.rig.session
    }

    pub(crate) fn start(&mut self) -> JobId {
        let original = self.original;
        let started = self.session().start_separation(original);
        assert!(started.is_some(), "分離を始められる");
        started.unwrap()
    }

    /// すべてのジョブが終わるまで待って、出来事を返す。
    fn finish(&mut self) -> Vec<SessionEvent> {
        wait_idle(self.session())
    }

    fn separate(&mut self) -> Vec<SessionEvent> {
        self.start();
        self.finish()
    }
}

/// トラックの (名前、役割、ミュート、開始位置)。
fn tracks(session: &Session) -> Vec<(String, TrackRole, bool, FrameOffset)> {
    session
        .document()
        .tracks()
        .iter()
        .map(|track| (track.name.clone(), track.role, track.mute, track.offset))
        .collect()
}

fn row(name: &str, role: TrackRole, offset: i64) -> (String, TrackRole, bool, FrameOffset) {
    (name.to_string(), role, true, FrameOffset(offset))
}

/// 分離し終えた `song.wav` の 3 本。
fn separated(name: &str, offset: i64) -> Vec<(String, TrackRole, bool, FrameOffset)> {
    vec![
        row(name, TrackRole::OriginalMix, offset),
        row(
            &format!("{name}（ボーカル）"),
            TrackRole::OriginalVocal,
            offset,
        ),
        row(
            &format!("{name}（カラオケ）"),
            TrackRole::OriginalKaraoke,
            offset,
        ),
    ]
}

/// `index` 番目のトラックの音源の印。
fn mark_of(session: &Session, index: usize) -> Option<GeneratedFrom> {
    let hash = session.document().tracks()[index].source;
    session
        .registry()
        .get(&hash)
        .expect("登録簿にある")
        .generated
        .clone()
}

fn mark(from: SourceHash, model: &str) -> Option<GeneratedFrom> {
    Some(GeneratedFrom {
        from,
        model: model.to_string(),
    })
}

fn status(harness: &Harness, percent: u8, on_cpu_after_gpu: bool) -> Option<SeparationStatus> {
    Some(SeparationStatus {
        track: harness.original,
        source: harness.source,
        percent,
        on_cpu_after_gpu,
    })
}

// ---- 成功 ----

#[test]
fn t1_the_result_uses_the_name_and_the_offset_at_the_end() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.5);
    h.start();
    hold.wait_arrived();
    let track = h.original;
    assert!(h.session().apply(Command::SetName {
        track,
        name: "new".to_string(),
    }));
    assert!(h.session().apply(Command::SetOffset {
        track,
        samples: FrameOffset(100),
    }));
    hold.release();

    let events = h.finish();

    assert_eq!(events, []);
    assert_eq!(tracks(h.session()), separated("new", 100));
    // 原曲は手で動かしたので、加わる 2 本にも手の印が付く
    let marks: Vec<bool> = h
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.offset_by_hand)
        .collect();
    assert_eq!(marks, [true; 3]);
    let calls = h.separator.separations();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].model, calls[0].device, calls[0].origin),
        ("small-distilled", SeparationDevice::Gpu, h.source)
    );
    let source = h.source;
    assert_eq!(mark_of(h.session(), 1), mark(source, "small-distilled"));
    assert_eq!(mark_of(h.session(), 2), mark(source, "small-distilled"));
}

#[test]
fn t7_one_undo_removes_both_and_redo_returns_them() {
    let mut h = Harness::new();
    let history = h.session().history_len();
    h.separate();
    assert_eq!(h.session().history_len(), history + 1);

    assert!(h.session().undo());
    assert_eq!(
        tracks(h.session()),
        vec![row("song", TrackRole::OriginalMix, 0)]
    );
    assert!(h.session().redo());
    assert_eq!(tracks(h.session()), separated("song", 0));
}

#[test]
fn t11_saved_and_reopened_without_separating_again() {
    let mut h = Harness::new();
    h.separate();
    let results: Vec<SourceHash> = h
        .session()
        .document()
        .tracks()
        .iter()
        .skip(1)
        .map(|track| track.source)
        .collect();
    assert_eq!(results.len(), 2);
    let samples = |session: &Session| -> Vec<Vec<f32>> {
        results
            .iter()
            .map(|hash| session.source_samples(hash).expect("鳴る").to_vec())
            .collect()
    };
    let separated_sound = samples(h.session());
    assert_eq!(
        separated_sound,
        [vec![0.25, -0.25, 0.125, 0.0], vec![0.5, -0.5, 0.25, 0.0]]
    );
    h.auto.rig.save(&h.auto.rig.dir("song"));
    let project = h.auto.rig.dir("song.voxproj");

    let mut other = rig_with_separator(&h.separator, |_| {});
    other.open(&project);
    assert_eq!(samples(&other.session), separated_sound);

    // モデルを消した後でも同じ
    let files = h.session().separation_model_files();
    for model in SMALL_MODELS {
        std::fs::remove_dir_all(files.model_dir(model)).unwrap();
    }
    h.auto.rig.open(&project);
    assert_eq!(samples(h.session()), separated_sound);
    assert_eq!(h.separator.separations().len(), 1);
}

// ---- 進み具合 ----

#[test]
fn t5_progress_never_goes_down() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.25);
    let id = h.start();
    hold.wait_arrived();

    // 検証 2 と、分離 92 の 4 分の 1
    let expected = status(&h, 25, false);
    assert_eq!(h.session().separation_status(), expected);
    assert_eq!(
        h.session().jobs(),
        vec![JobStatus {
            id,
            kind: JobKind::SeparateVocals,
            file_name: "song".to_string(),
            percent: 25,
        }]
    );
    hold.release();

    let mut last = 25;
    let deadline = Instant::now() + WAIT_LIMIT;
    while let Some(now) = h.session().separation_status() {
        assert!(
            (last..=100).contains(&now.percent),
            "{last} {}",
            now.percent
        );
        last = now.percent;
        h.session().poll();
        assert!(Instant::now() < deadline, "分離が終わらない");
        std::thread::yield_now();
    }
    assert_eq!(tracks(h.session()), separated("song", 0));
}

/// `armed` の後で、2 回目の波形ピークの終わり (カラオケの配置の最後の通知) で止まる受け手を作る口。
fn stop_at_the_last_peaks(armed: Arc<AtomicBool>, signal: Arc<StopSignal>) -> ObserverHook {
    struct StopAt {
        armed: Arc<AtomicBool>,
        ends: AtomicUsize,
        signal: Arc<StopSignal>,
    }
    impl LoadObserver for StopAt {
        fn progress(&self, stage: Stage, fraction: f64) -> Flow {
            if self.armed.load(Ordering::SeqCst)
                && stage == Stage::Peaks
                && fraction >= 1.0
                && self.ends.fetch_add(1, Ordering::SeqCst) == 1
            {
                self.signal.fire();
            }
            Flow::Continue
        }
    }
    Arc::new(move |_id: JobId| {
        Arc::new(StopAt {
            armed: Arc::clone(&armed),
            ends: AtomicUsize::new(0),
            signal: Arc::clone(&signal),
        }) as Arc<dyn LoadObserver>
    })
}

#[test]
fn t5_the_percent_is_99_until_the_job_finishes() {
    let armed = Arc::new(AtomicBool::new(false));
    let (signal, stop) = StopSignal::new();
    let hook = stop_at_the_last_peaks(Arc::clone(&armed), signal);
    let mut h = Harness::configured(FakeSeparator::with_gpu(GPU_BYTES), |config| {
        config.observer_hook = Some(hook);
    });
    armed.store(true, Ordering::SeqCst);
    h.start();
    stop.wait_arrived();

    let expected = status(&h, 99, false);
    assert_eq!(h.session().separation_status(), expected);
    stop.release();
    h.finish();
    assert_eq!(h.session().separation_status(), None);
}

// ---- 始める条件 ----

#[test]
fn it_starts_only_for_an_original_mix_after_the_probe_and_only_one_at_a_time() {
    let separator = FakeSeparator::with_gpu(GPU_BYTES);
    let rig = rig_with_separator(&separator, |_| {});
    let mut auto = AutosaveRig::start(rig, ScriptAutosaveFs::new(), 0, "autosave");
    let session = &mut auto.rig.session;
    let tmp = &auto.rig.tmp;
    let original = load(session, tmp, TrackRole::OriginalMix, "song.wav", &l1_wav());
    let karaoke = load(
        session,
        tmp,
        TrackRole::Karaoke,
        "karaoke.wav",
        &vox_testkit::wav_pcm16(1, 44100, &[1, 2, 3]),
    );
    assert_eq!(session.start_separation(original), None, "GPU を調べる前");

    prepare_models(session);
    assert_eq!(session.start_separation(karaoke), None);
    assert_eq!(session.start_separation(TrackId(99)), None);
    assert_eq!(session.poll(), []);
    assert_eq!(separator.separations(), []);

    let hold = separator.hold_separation_at(0.5);
    assert!(session.start_separation(original).is_some());
    hold.wait_arrived();
    assert_eq!(session.start_separation(original), None, "動いている");
    hold.release();
    wait_idle(session);
    assert_eq!(separator.separations().len(), 1);
}

#[test]
fn auto_analyzes_follows_the_setting() {
    for auto_analyze in [false, true] {
        let separator = FakeSeparator::with_gpu(GPU_BYTES);
        let rig = rig_with_separator(&separator, |config| config.auto_analyze = auto_analyze);
        assert_eq!(rig.session.auto_analyzes(), auto_analyze);
    }
}

// ---- モデル ----

#[test]
fn t9_the_distilled_model_runs_on_the_cpu_without_a_usable_gpu() {
    for (bytes, device) in [
        (2_999_999_999, SeparationDevice::Cpu),
        (3_000_000_000, SeparationDevice::Gpu),
    ] {
        let mut h = Harness::with(FakeSeparator::with_gpu(bytes));

        h.separate();

        let calls = h.separator.separations();
        assert_eq!(calls.len(), 1, "{bytes}");
        assert_eq!(calls[0].device, device, "{bytes}");
        assert_eq!(tracks(h.session()), separated("song", 0), "{bytes}");
    }
}

#[test]
fn t12_the_started_model_is_kept_when_the_selection_changes() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.5);
    h.start();
    hold.wait_arrived();
    h.session().select_separation_model(&SMALL_MODELS[1]);
    assert_eq!(h.session().shown_separation_model().id, "small-full");
    hold.release();
    h.finish();

    let source = h.source;
    assert_eq!(mark_of(h.session(), 1), mark(source, "small-distilled"));
    h.separate();
    let used: Vec<&str> = h
        .separator
        .separations()
        .iter()
        .map(|call| call.model)
        .collect();
    assert_eq!(used, ["small-distilled", "small-full"]);
}

#[test]
fn the_model_in_use_cannot_be_removed() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.5);
    h.start();
    hold.wait_arrived();

    assert_eq!(
        h.session().remove_separation_model(&SMALL_MODELS[0]),
        Err(RemoveModelError::InUse)
    );
    hold.release();
    h.finish();
    assert_eq!(
        h.session().remove_separation_model(&SMALL_MODELS[0]),
        Ok(())
    );
}

// ---- 一時ファイル ----

/// 自分のセッションの `sources\` にある、分離の一時ファイルの名前 (並べ替え済み)。
fn temporary_files(harness: &mut Harness) -> Vec<String> {
    let folder = harness.auto.folder().join("sources");
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("separation-"))
        .collect();
    names.sort();
    names
}

#[test]
fn t6_no_temporary_file_remains() {
    for step in [
        SeparateStep::Succeed,
        SeparateStep::Fail(SeparationError::Input),
        SeparateStep::SucceedWithoutFiles,
        SeparateStep::Panic,
    ] {
        let mut h = Harness::new();
        h.separator.plan_separations([step]);
        let hold = h.separator.hold_separation_at(0.5);
        h.start();
        hold.wait_arrived();
        assert_eq!(temporary_files(&mut h).len(), 3, "{step:?}");
        hold.release();

        h.finish();

        assert_eq!(temporary_files(&mut h), Vec::<String>::new(), "{step:?}");
    }
}

/// panic したジョブは順番の錠に壊れた印を付ける。 次のジョブはそのまま順番を取る。
#[test]
fn a_separation_after_a_panic_still_gets_its_turn() {
    let mut h = Harness::new();
    h.separator.plan_separations([SeparateStep::Panic]);
    assert_eq!(h.separate(), [failed("song", SeparationFailure::Other)]);

    assert_eq!(h.separate(), []);

    assert_eq!(h.separator.separations().len(), 2);
    assert_eq!(tracks(h.session()), separated("song", 0));
}

// ---- キャンセル ----

#[test]
fn t6_cancel_adds_nothing_and_can_start_again() {
    let mut h = Harness::new();
    let history = h.session().history_len();
    let hold = h.separator.hold_separation_at(0.5);
    let id = h.start();
    hold.wait_arrived();

    h.session().cancel_job(id);

    assert_eq!(h.session().separation_status(), None);
    assert_eq!(h.finish(), []);
    assert_eq!(h.session().history_len(), history);
    assert_eq!(
        tracks(h.session()),
        vec![row("song", TrackRole::OriginalMix, 0)]
    );
    assert_eq!(temporary_files(&mut h), Vec::<String>::new());
    assert_eq!(h.separate(), []);
    assert_eq!(tracks(h.session()), separated("song", 0));
}

#[test]
fn t6_closing_the_app_stops_the_separation() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.5);
    h.start();
    hold.wait_arrived();

    h.session().cancel_all_and_wait();

    assert!(!h.session().has_running_jobs());
    assert_eq!(h.session().separation_status(), None);
    assert_eq!(temporary_files(&mut h), Vec::<String>::new());
}

/// 順番を待っているジョブがあるか、2 回目の分離が呼ばれるまで `poll` する。
fn wait_for_the_second(h: &mut Harness) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while h.session().separation_waiting_for_test() == 0 && h.separator.separations().len() < 2 {
        h.session().poll();
        assert!(Instant::now() < deadline, "2 つ目が待たない");
        std::thread::yield_now();
    }
}

#[test]
fn cancelled_and_restarted_never_run_together() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.5);
    let ending = h.separator.linger_after_cancel();
    let first = h.start();
    hold.wait_arrived();
    h.session().cancel_job(first);
    ending.wait_arrived();

    h.start();
    wait_for_the_second(&mut h);

    assert_eq!(h.separator.separations().len(), 1, "前のプロセスが終わる前");
    ending.release();
    assert_eq!(h.finish(), []);
    assert_eq!(h.separator.most_running_at_once(), 1);
    assert_eq!(h.separator.separations().len(), 2);
    assert_eq!(tracks(h.session()), separated("song", 0));
}

#[test]
fn a_waiting_separation_stops_when_cancelled_while_the_other_process_runs() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.5);
    let ending = h.separator.linger_after_cancel();
    let first = h.start();
    hold.wait_arrived();
    h.session().cancel_job(first);
    ending.wait_arrived();
    let second = h.start();
    wait_for_the_second(&mut h);
    assert_eq!(h.separator.separations().len(), 1);

    h.session().cancel_job(second);

    let deadline = Instant::now() + WAIT_LIMIT;
    while h.session().jobs().iter().any(|job| job.id == second) {
        h.session().poll();
        assert!(Instant::now() < deadline, "待っているジョブが終わらない");
        std::thread::yield_now();
    }
    assert_eq!(
        h.session()
            .jobs()
            .iter()
            .map(|job| job.id)
            .collect::<Vec<_>>(),
        [first]
    );
    ending.release();
    assert_eq!(h.finish(), []);
    assert_eq!(h.separator.separations().len(), 1);
}

#[test]
fn t6_cleanups_during_the_separation_keep_the_files() {
    let mut h = Harness::new();
    let hold = h.separator.hold_separation_at(0.5);
    h.start();
    hold.wait_arrived();
    let running = temporary_files(&mut h);
    assert_eq!(running.len(), 3);
    // 守られていない一時ファイルは掃除が消すので、掃除が走ったことが分かる
    let stray = h
        .auto
        .folder()
        .join("sources")
        .join("separation-999999.wav");

    for (step, name) in ["first", "second"].into_iter().enumerate() {
        std::fs::write(&stray, b"stray").unwrap();
        let project = h.auto.rig.dir(name);
        h.auto.rig.save(&project);
        h.auto.set_volume(-1.0 - step as f64);
        h.auto.tick_at(s(60 * (step as u64 + 1)));
        assert_eq!(temporary_files(&mut h), running, "{name}");
    }

    hold.release();
    h.finish();
    assert_eq!(tracks(h.session())[1..], separated("song", 0)[1..]);
}

// ---- やめる条件 ----

/// 分離を始めて、割合を報告した所で止める。
fn start_and_hold(h: &mut Harness) -> StopHandle {
    let hold = h.separator.hold_separation_at(0.5);
    h.start();
    hold.wait_arrived();
    hold
}

fn karaoke_wav() -> Vec<u8> {
    vox_testkit::wav_pcm16(1, 44100, &[1, 2, 3])
}

#[test]
fn t7_deleting_the_target_stops() {
    let mut h = Harness::new();
    let _hold = start_and_hold(&mut h);
    let track = h.original;

    assert!(h.session().apply(Command::RemoveTrack { track }));

    assert_eq!(h.session().separation_status(), None);
    assert_eq!(h.finish(), []);
    assert_eq!(tracks(h.session()), []);
    assert_eq!(h.session().registry().all_sources().len(), 1);
    // 削除を取り消しても、分離は戻らない
    assert!(h.session().undo());
    assert_eq!(h.session().separation_status(), None);
}

#[test]
fn t7_undo_keeps_it_and_redo_before_the_end_applies() {
    let mut h = Harness::new();
    let hold = start_and_hold(&mut h);

    assert!(h.session().undo());
    let expected = status(&h, 48, false);
    assert_eq!(h.session().separation_status(), expected);
    assert!(h.session().redo());
    hold.release();

    assert_eq!(h.finish(), []);
    assert_eq!(tracks(h.session()), separated("song", 0));
}

#[test]
fn t7_ending_while_undone_applies_nothing() {
    for step in [
        SeparateStep::Succeed,
        SeparateStep::Fail(SeparationError::Input),
    ] {
        let mut h = Harness::new();
        h.separator.plan_separations([step]);
        let hold = start_and_hold(&mut h);
        assert!(h.session().undo());
        hold.release();

        assert_eq!(h.finish(), [], "{step:?}");

        assert_eq!(tracks(h.session()), [], "{step:?}");
        assert_eq!(h.session().registry().all_sources().len(), 1, "{step:?}");
        assert!(h.session().redo(), "{step:?}");
        assert_eq!(
            tracks(h.session()),
            vec![row("song", TrackRole::OriginalMix, 0)],
            "{step:?}"
        );
    }
}

#[test]
fn t7_a_new_edit_after_undo_stops_it() {
    for by_drag in [false, true] {
        let mut h = Harness::with_karaoke_first();
        let _hold = start_and_hold(&mut h);
        assert!(h.session().undo());
        let karaoke = h.session().document().tracks()[0].id;
        let edit = Command::SetVolume {
            track: karaoke,
            db: -3.0,
        };

        if by_drag {
            assert!(h.session().begin_transaction());
            h.session().update_transaction(edit);
            assert!(h.session().separation_status().is_some(), "確定する前");
            assert!(h.session().commit_transaction());
        } else {
            assert!(h.session().apply(edit));
        }

        assert_eq!(h.session().separation_status(), None, "{by_drag}");
        assert_eq!(h.finish(), [], "{by_drag}");
        assert_eq!(tracks(h.session()).len(), 1, "{by_drag}");
    }
}

#[test]
fn t7_a_load_finished_after_undo_stops_it() {
    let mut h = Harness::new();
    let _hold = start_and_hold(&mut h);
    assert!(h.session().undo());

    // 止まっている分離を待たないように、トラックが加わるまでだけ待つ
    let other = load_track(
        &mut h.auto.rig.session,
        &h.auto.rig.tmp,
        TrackRole::OriginalMix,
        "other.wav",
        &karaoke_wav(),
    );

    assert_eq!(h.session().separation_status(), None);
    assert!(h.session().start_separation(other).is_some());
    assert_eq!(h.finish(), []);
    assert_eq!(tracks(h.session()), separated("other", 0));
}

#[test]
fn t7_replacing_the_project_stops_it() {
    for open in [false, true] {
        let mut h = Harness::new();
        h.auto.rig.save(&h.auto.rig.dir("m"));
        let _hold = start_and_hold(&mut h);

        if open {
            let project = h.auto.rig.dir("m.voxproj");
            h.auto.rig.open(&project);
        } else {
            assert!(h.session().new_project());
        }

        assert_eq!(h.session().separation_status(), None, "{open}");
        h.finish();
        assert_eq!(tracks(h.session()).len(), usize::from(open), "{open}");
        assert_eq!(temporary_files(&mut h), Vec::<String>::new(), "{open}");
    }
}

#[test]
fn t6_cleanups_after_new_and_open_keep_the_next_files() {
    for open in [false, true] {
        let mut h = Harness::new();
        h.auto.rig.save(&h.auto.rig.dir("m"));
        let _first = start_and_hold(&mut h);
        if open {
            let project = h.auto.rig.dir("m.voxproj");
            h.auto.rig.open(&project);
        } else {
            assert!(h.session().new_project());
            load_track(
                &mut h.auto.rig.session,
                &h.auto.rig.tmp,
                TrackRole::OriginalMix,
                "song.wav",
                &l1_wav(),
            );
        }
        h.original = h.session().document().tracks()[0].id;
        let second = start_and_hold(&mut h);
        let running = temporary_files(&mut h);
        assert_eq!(running.len(), 3, "{open}");
        let stray = h
            .auto
            .folder()
            .join("sources")
            .join("separation-999999.wav");
        std::fs::write(&stray, b"stray").unwrap();

        let track = h.original;
        assert!(h.session().apply(Command::SetVolume { track, db: -1.0 }));
        h.auto.tick_at(s(60));

        assert_eq!(temporary_files(&mut h), running, "{open}");
        second.release();
        h.finish();
        assert_eq!(tracks(h.session()).len(), 3, "{open}");
    }
}

// ---- ドラッグの最中の結果 ----

/// ドラッグの最中に分離を終わらせる。 返すのは、始める前の履歴の件数。
fn finish_during_a_drag(h: &mut Harness) -> usize {
    let hold = start_and_hold(h);
    let history = h.session().history_len();
    let track = h.original;
    assert!(h.session().begin_transaction());
    h.session()
        .update_transaction(Command::SetVolume { track, db: -6.0 });
    hold.release();
    assert_eq!(h.finish(), []);
    history
}

#[test]
fn t7_a_result_during_a_drag_is_added_after_the_commit() {
    let mut h = Harness::new();
    let history = finish_during_a_drag(&mut h);

    let waiting = status(&h, 100, false);
    assert_eq!(h.session().separation_status(), waiting);
    assert_eq!(h.session().committed_document().tracks().len(), 1);
    assert_eq!(h.session().history_len(), history);
    let track = h.original;
    assert_eq!(h.session().start_separation(track), None);
    // 掃除が走っても、置いた音源は残る
    let stray = h
        .auto
        .folder()
        .join("sources")
        .join("separation-999999.wav");
    std::fs::write(&stray, b"stray").unwrap();
    h.auto.tick_at(s(60));
    assert!(!stray.exists(), "掃除が走る");

    assert!(h.session().commit_transaction());

    assert_eq!(h.session().separation_status(), None);
    assert_eq!(tracks(h.session()), separated("song", 0));
    assert_eq!(h.session().history_len(), history + 2);
    assert_eq!(h.session().document().tracks()[0].volume_db, -6.0);
    for index in [1, 2] {
        let hash = h.session().document().tracks()[index].source;
        let path = h.session().registry().get(&hash).unwrap().path.clone();
        assert!(path.exists(), "{index}");
    }
}

#[test]
fn t7_a_failure_during_a_drag_is_told_only_once() {
    let mut h = Harness::new();
    h.separator
        .plan_separations([SeparateStep::Fail(SeparationError::Input)]);
    let hold = start_and_hold(&mut h);
    let track = h.original;
    assert!(h.session().begin_transaction());
    h.session()
        .update_transaction(Command::SetVolume { track, db: -6.0 });
    hold.release();

    assert_eq!(
        h.finish(),
        [failed("song", SeparationFailure::SourceUnreadable)]
    );
    assert!(h.session().commit_transaction());

    assert_eq!(h.session().poll(), []);
    assert_eq!(h.session().separation_status(), None);
    assert_eq!(
        tracks(h.session()),
        vec![row("song", TrackRole::OriginalMix, 0)]
    );
}

#[test]
fn a_held_result_is_dropped_on_replacement() {
    let mut h = Harness::new();
    finish_during_a_drag(&mut h);

    assert!(h.session().new_project());

    assert_eq!(h.session().separation_status(), None);
    assert_eq!(tracks(h.session()), []);

    let mut h = Harness::new();
    finish_during_a_drag(&mut h);

    h.session().discard_transaction();

    assert_eq!(h.session().separation_status(), None);
    assert!(!h.session().commit_transaction());
    assert_eq!(tracks(h.session()).len(), 1);

    // アプリを閉じるときも加えない
    let mut h = Harness::new();
    finish_during_a_drag(&mut h);

    h.session().cancel_all_and_wait();

    assert_eq!(h.session().separation_status(), None);
    assert!(h.session().commit_transaction());
    assert_eq!(tracks(h.session()).len(), 1);
}

#[test]
fn a_held_result_is_dropped_when_a_held_removal_runs_at_commit() {
    let mut h = Harness::new();
    finish_during_a_drag(&mut h);
    let track = h.original;
    assert!(!h.session().apply(Command::RemoveTrack { track }), "保留");

    assert!(h.session().commit_transaction());

    assert_eq!(h.session().separation_status(), None);
    assert_eq!(tracks(h.session()), []);
    assert_eq!(h.session().registry().all_sources().len(), 1);
}

// ---- CPU でのやり直し ----

/// GPU の分離が 0.5 まで進んで失敗し、CPU の分離を割合 0.5 で止めた状態にする。
fn hold_the_retry(h: &mut Harness) -> StopHandle {
    h.separator
        .plan_separations([SeparateStep::FailAfter(0.5, SeparationError::Gpu)]);
    let first = start_and_hold(h);
    let expected = status(h, 48, false);
    assert_eq!(h.session().separation_status(), expected);
    // 1 回目が戻る前に、2 回目の止める口を置く
    let second = h.separator.hold_separation_at(0.5);
    first.release();
    second.wait_arrived();
    second
}

#[test]
fn t9_the_cpu_retry_continues_from_the_reached_progress() {
    let mut h = Harness::new();
    let retry = hold_the_retry(&mut h);

    // 分離の段は 0.5 + 0.5 × 0.5 = 0.75
    let expected = status(&h, 71, true);
    assert_eq!(h.session().separation_status(), expected);
    let calls = h.separator.separations();
    let used: Vec<(&str, SeparationDevice, bool)> = calls
        .iter()
        .map(|call| (call.model, call.device, call.found_outputs))
        .collect();
    assert_eq!(
        used,
        [
            ("small-distilled", SeparationDevice::Gpu, false),
            ("small-distilled", SeparationDevice::Cpu, false),
        ]
    );
    retry.release();
    assert_eq!(h.finish(), []);
    assert_eq!(tracks(h.session()), separated("song", 0));
}

#[test]
fn t9_a_cancel_during_the_cpu_retry_adds_nothing() {
    let mut h = Harness::new();
    let _retry = hold_the_retry(&mut h);
    let id = h.session().jobs()[0].id;

    h.session().cancel_job(id);

    assert_eq!(h.finish(), []);
    assert_eq!(tracks(h.session()).len(), 1);
    assert_eq!(temporary_files(&mut h), Vec::<String>::new());
}

#[test]
fn t9_gpu_and_other_failures_retry_on_the_cpu() {
    for error in [SeparationError::Gpu, SeparationError::Other] {
        let mut h = Harness::new();
        h.separator.plan_separations([SeparateStep::Fail(error)]);

        assert_eq!(h.separate(), [], "{error:?}");

        assert_eq!(
            devices(&h),
            [SeparationDevice::Gpu, SeparationDevice::Cpu],
            "{error:?}"
        );
        assert_eq!(tracks(h.session()), separated("song", 0), "{error:?}");
    }
}

fn devices(h: &Harness) -> Vec<SeparationDevice> {
    h.separator
        .separations()
        .iter()
        .map(|call| call.device)
        .collect()
}

#[test]
fn t10_failures_that_repeat_on_the_cpu_do_not_retry() {
    for error in [
        SeparationError::Usage,
        SeparationError::Input,
        SeparationError::Output,
        SeparationError::Model,
        SeparationError::ProgramMissing,
    ] {
        let mut h = Harness::new();
        h.separator.plan_separations([SeparateStep::Fail(error)]);

        h.separate();

        assert_eq!(devices(&h), [SeparationDevice::Gpu], "{error:?}");
    }
}

#[test]
fn a_cpu_failure_is_not_retried() {
    let mut h = Harness::with(FakeSeparator::with_gpu(2_999_999_999));
    h.separator
        .plan_separations([SeparateStep::Fail(SeparationError::Other)]);

    assert_eq!(h.separate(), [failed("song", SeparationFailure::Other)]);

    assert_eq!(devices(&h), [SeparationDevice::Cpu]);
}

// ---- 失敗の種類 ----

fn failed(track_name: &str, failure: SeparationFailure) -> SessionEvent {
    SessionEvent::SeparationFailed {
        track_name: track_name.to_string(),
        failure,
    }
}

/// 本家版を選んだ治具。
fn with_the_full_model() -> Harness {
    let mut h = Harness::new();
    h.session().select_separation_model(&SMALL_MODELS[1]);
    h
}

#[test]
fn t10_the_full_model_does_not_retry() {
    let mut h = with_the_full_model();
    h.separator
        .plan_separations([SeparateStep::Fail(SeparationError::Gpu)]);

    assert_eq!(
        h.separate(),
        [failed("song", SeparationFailure::GpuOnlyModel)]
    );

    assert_eq!(devices(&h), [SeparationDevice::Gpu]);
}

#[test]
fn t10_each_error_becomes_its_failure() {
    use SeparateStep::{Fail, Panic, SucceedWithoutFiles};
    use SeparationFailure::{GpuOnlyModel, Other, ProgramMissing, SourceUnreadable, WriteFailed};
    // (振る舞い、蒸留版の失敗、本家版の失敗)
    for (step, distilled, full) in [
        (
            Fail(SeparationError::ProgramMissing),
            ProgramMissing,
            ProgramMissing,
        ),
        (
            Fail(SeparationError::Input),
            SourceUnreadable,
            SourceUnreadable,
        ),
        (Fail(SeparationError::Output), WriteFailed, WriteFailed),
        (Fail(SeparationError::Usage), Other, GpuOnlyModel),
        (Fail(SeparationError::Model), Other, GpuOnlyModel),
        (Fail(SeparationError::Gpu), Other, GpuOnlyModel),
        (Fail(SeparationError::Other), Other, GpuOnlyModel),
        (SucceedWithoutFiles, Other, GpuOnlyModel),
        (Panic, Other, GpuOnlyModel),
    ] {
        for (mut h, expected) in [(Harness::new(), distilled), (with_the_full_model(), full)] {
            // やり直しても同じ失敗になるようにする
            h.separator.plan_separations([step, step]);
            let hold = start_and_hold(&mut h);
            let track = h.original;
            assert!(h.session().apply(Command::SetName {
                track,
                name: "new".to_string(),
            }));
            hold.release();

            // 名前は、始めた時点のもの
            assert_eq!(h.finish(), [failed("song", expected)], "{step:?}");

            assert_eq!(
                tracks(h.session()),
                vec![row("new", TrackRole::OriginalMix, 0)],
                "{step:?}"
            );
            assert_eq!(temporary_files(&mut h), Vec::<String>::new(), "{step:?}");
        }
    }
}

#[test]
fn t10_a_result_that_is_not_a_wav_is_an_other_failure() {
    let mut h = Harness::new();
    h.separator
        .plan_separations([SeparateStep::SucceedWithBrokenFiles]);

    assert_eq!(h.separate(), [failed("song", SeparationFailure::Other)]);

    assert_eq!(tracks(h.session()).len(), 1);
    assert_eq!(temporary_files(&mut h), Vec::<String>::new());
}

#[test]
fn t10_a_result_that_cannot_be_placed_says_write_failed() {
    // `sources\` への写しと、キャッシュのファイルの書き込み
    for pattern in ["*.wav.tmp", "*.pcm.tmp"] {
        let fs = ScriptFs::new();
        let for_session = fs.clone();
        let mut h = Harness::configured(FakeSeparator::with_gpu(GPU_BYTES), |config| {
            config.fs = for_session;
        });
        fs.fail(
            Op::CreateNew,
            pattern,
            io::ErrorKind::PermissionDenied,
            u64::MAX,
        );

        let events = h.separate();

        assert_eq!(
            events,
            [failed("song", SeparationFailure::WriteFailed)],
            "{pattern}"
        );
        assert_eq!(tracks(h.session()).len(), 1, "{pattern}");
    }
}

#[test]
fn a_session_folder_that_cannot_hold_the_files_says_write_failed() {
    let mut h = Harness::new();
    let sources = h.auto.folder().join("sources");
    std::fs::write(sources, b"not a folder").unwrap();

    assert_eq!(
        h.separate(),
        [failed("song", SeparationFailure::WriteFailed)]
    );

    assert_eq!(h.separator.separations(), []);
}

#[test]
fn a_model_that_cannot_be_read_or_a_thread_that_cannot_start_is_an_other_failure() {
    let fs = ScriptFs::new();
    let for_session = fs.clone();
    let mut h = Harness::configured(FakeSeparator::with_gpu(GPU_BYTES), |config| {
        config.models_fs = for_session;
    });
    fs.fail(
        Op::OpenRead,
        "core.onnx",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    assert_eq!(h.separate(), [failed("song", SeparationFailure::Other)]);
    assert_eq!(h.separator.separations(), []);

    let mut h = with_the_full_model();
    h.session().job_host().fail_next_spawn();

    assert_eq!(
        h.separate(),
        [failed("song", SeparationFailure::GpuOnlyModel)]
    );
}

#[test]
fn t10_a_broken_model_starts_no_separation() {
    for removed in [true, false] {
        let fs = ScriptFs::new();
        let for_session = fs.clone();
        let mut h = Harness::configured(FakeSeparator::with_gpu(GPU_BYTES), |config| {
            config.models_fs = for_session;
        });
        let model = &SMALL_MODELS[0];
        let core = h.session().separation_model_files().model_dir(model);
        // 大きさは同じで、中身が違う
        std::fs::write(core.join("core.onnx"), b"distilled corE").unwrap();
        if !removed {
            fs.fail(
                Op::RemoveFile,
                "core.onnx",
                io::ErrorKind::PermissionDenied,
                u64::MAX,
            );
        }

        let events = h.separate();

        assert_eq!(
            events,
            [SessionEvent::SeparationModelBroken { model, removed }]
        );
        assert_eq!(h.separator.separations(), [], "{removed}");
        assert_eq!(tracks(h.session()).len(), 1, "{removed}");
        if removed {
            assert!(!h.session().separation_model_is_downloaded(model));
        }
    }
}

#[test]
fn a_broken_model_is_told_even_when_cancelled_while_it_is_removed() {
    let fs = ScriptFs::new();
    let for_session = fs.clone();
    let mut h = Harness::configured(FakeSeparator::with_gpu(GPU_BYTES), |config| {
        config.models_fs = for_session;
    });
    let model = &SMALL_MODELS[0];
    let core = h.session().separation_model_files().model_dir(model);
    std::fs::write(core.join("core.onnx"), b"distilled corE").unwrap();
    let removal = fs.stop(Op::RemoveFile, "core.onnx");
    let id = h.start();
    removal.wait_arrived();

    h.session().cancel_job(id);
    removal.release();

    assert_eq!(
        h.finish(),
        [SessionEvent::SeparationModelBroken {
            model,
            removed: true
        }]
    );
    assert!(!h.session().separation_model_is_downloaded(model));
}

// ---- 始める前の失敗 ----

#[test]
fn t10_the_length_limit_is_the_wav_limit() {
    // 32 bit float の見出しは 58 バイトで、ファイルは 4,294,967,295 バイトまで
    for (frames, channels, expected) in [
        (1_073_741_809_usize, 1_u16, None),
        (1_073_741_810, 1, Some(SeparationFailure::TooLong)),
        (536_870_904, 2, None),
        (536_870_905, 2, Some(SeparationFailure::TooLong)),
    ] {
        let samples = frames * usize::from(channels);
        assert_eq!(
            input_failure(samples, 48_000, channels),
            expected,
            "{frames} {channels}"
        );
    }
}

#[test]
fn without_a_session_folder_it_says_write_failed() {
    let separator = FakeSeparator::with_gpu(GPU_BYTES);
    let mut rig = rig_with_separator(&separator, |_| {});
    prepare_models(&mut rig.session);
    let original = load(
        &mut rig.session,
        &rig.tmp,
        TrackRole::OriginalMix,
        "song.wav",
        &l1_wav(),
    );

    assert_eq!(rig.session.start_separation(original), None);

    assert_eq!(
        rig.session.poll(),
        [failed("song", SeparationFailure::WriteFailed)]
    );
    assert_eq!(separator.separations(), []);
    assert_eq!(rig.session.jobs(), []);
}

#[test]
fn a_missing_source_says_it_cannot_be_read() {
    let mut h = Harness::new();
    h.auto.rig.save(&h.auto.rig.dir("m"));
    std::fs::remove_file(h.auto.rig.dir("song.wav")).unwrap();
    let project = h.auto.rig.dir("m.voxproj");
    h.auto.rig.open(&project);
    let track = h.original;

    assert_eq!(h.session().start_separation(track), None);

    assert_eq!(
        h.session().poll(),
        [failed("song", SeparationFailure::SourceUnreadable)]
    );
    assert_eq!(h.separator.separations(), []);
}

// ---- 分離し直し ----

/// 分離の結果の 2 つの音源を、今読んでいる場所から取り出した中身。
fn result_bytes(h: &mut Harness) -> [Vec<u8>; 2] {
    [1, 2].map(|index| {
        let hash = h.session().document().tracks()[index].source;
        let path = h.session().registry().get(&hash).unwrap().path.clone();
        std::fs::read(path).unwrap()
    })
}

#[test]
fn t8_the_same_result_makes_no_undo_step_and_no_unsaved_change() {
    let mut h = Harness::new();
    h.separate();
    h.auto.rig.save(&h.auto.rig.dir("m"));
    assert!(!h.session().is_dirty());
    let history = h.session().history_len();

    assert_eq!(h.separate(), []);

    assert_eq!(h.separator.separations().len(), 2);
    assert_eq!(h.session().history_len(), history);
    assert!(!h.session().is_dirty());
    assert_eq!(tracks(h.session()), separated("song", 0));
}

#[test]
fn t8_a_loaded_separated_wav_becomes_the_previous_result() {
    let mut first = Harness::new();
    first.separate();
    let [vocals, instrumental] = result_bytes(&mut first);

    // 分離で作った WAV を、普通の音源として先に読み込む
    let mut h = Harness::new();
    for (role, name, bytes) in [
        (TrackRole::OriginalVocal, "vocals.wav", &vocals),
        (
            TrackRole::OriginalKaraoke,
            "instrumental.wav",
            &instrumental,
        ),
    ] {
        load(&mut h.auto.rig.session, &h.auto.rig.tmp, role, name, bytes);
    }
    assert_eq!(mark_of(h.session(), 1), None);
    h.auto.rig.save(&h.auto.rig.dir("m"));
    let before = tracks(h.session());
    let history = h.session().history_len();

    h.separate();

    assert_eq!(mark_of(h.session(), 1), mark(h.source, "small-distilled"));
    assert_eq!(mark_of(h.session(), 2), mark(h.source, "small-distilled"));
    assert!(h.session().is_dirty());
    assert_eq!(h.session().history_len(), history);
    assert_eq!(tracks(h.session()), before);
}

#[test]
fn t8_two_silent_songs_do_not_mix() {
    let mut h = Harness::new();
    let songs = [("first.wav", 3), ("second.wav", 4)].map(|(name, length)| {
        load(
            &mut h.auto.rig.session,
            &h.auto.rig.tmp,
            TrackRole::OriginalMix,
            name,
            &vox_testkit::wav_pcm16(1, 44100, &vec![0; length]),
        )
    });
    for track in songs {
        h.original = track;
        h.separate();
    }
    let separated: Vec<SourceHash> = h
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.source)
        .collect();
    // song、first、second と、後の 2 曲の結果の 4 本
    assert_eq!(separated.len(), 7);
    assert_ne!(separated[3], separated[5]);
    let history = h.session().history_len();

    for track in songs {
        h.original = track;
        h.separate();
    }

    let again: Vec<SourceHash> = h
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.source)
        .collect();
    assert_eq!(again, separated);
    assert_eq!(h.session().history_len(), history);
}

#[test]
fn t8_one_undo_after_separating_again_returns_the_previous_sound() {
    let mut h = Harness::new();
    h.separate();
    let results = |session: &Session| -> Vec<SourceHash> {
        session.document().tracks()[1..]
            .iter()
            .map(|track| track.source)
            .collect()
    };
    let previous = results(h.session());
    assert_eq!(previous.len(), 2);
    h.session().select_separation_model(&SMALL_MODELS[1]);
    h.separate();
    let replaced = results(h.session());
    assert_ne!(replaced[0], previous[0]);
    assert_ne!(replaced[1], previous[1]);
    // 前の結果は、編集履歴だけが参照する状態で掃除を受ける
    let stray = h
        .auto
        .folder()
        .join("sources")
        .join("separation-999999.wav");
    std::fs::write(&stray, b"stray").unwrap();
    h.auto.tick_at(s(60));
    assert!(!stray.exists(), "掃除が走る");

    assert!(h.session().undo());

    assert_eq!(results(h.session()), previous);
    assert_eq!(tracks(h.session()), separated("song", 0));
    for (hash, samples) in previous
        .iter()
        .zip([[0.25, -0.25, 0.125, 0.0], [0.5, -0.5, 0.25, 0.0]])
    {
        assert_eq!(h.session().source_samples(hash), Some(&samples[..]));
        let path = h.session().registry().get(hash).unwrap().path.clone();
        assert!(path.exists(), "前の音源のファイルが残る");
    }
}

/// `dir` の下にある、名前が `name` のファイルをすべて消す。
pub(crate) fn remove_files_named(dir: &std::path::Path, name: &str) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            remove_files_named(&path, name);
        } else if path.file_name().is_some_and(|found| found == name) {
            std::fs::remove_file(path).unwrap();
        }
    }
}

#[test]
fn t11_separating_again_repairs_a_missing_result() {
    for another_model in [false, true] {
        let mut h = Harness::new();
        h.separate();
        h.auto.rig.save(&h.auto.rig.dir("m"));
        let project = h.auto.rig.dir("m.voxproj");
        let results: Vec<SourceHash> = h.session().document().tracks()[1..]
            .iter()
            .map(|track| track.source)
            .collect();
        assert!(h.session().new_project());
        for hash in &results {
            remove_files_named(h.auto.rig.tmp.path(), &source_file_name(hash));
        }
        h.auto.rig.open(&project);
        for hash in &results {
            assert!(h.session().registry().missing(hash).is_some());
        }
        if another_model {
            h.session().select_separation_model(&SMALL_MODELS[1]);
        }
        let history = h.session().history_len();

        h.separate();

        let now: Vec<SourceHash> = h.session().document().tracks()[1..]
            .iter()
            .map(|track| track.source)
            .collect();
        assert_eq!(now == results, !another_model);
        assert_eq!(
            h.session().history_len(),
            history + usize::from(another_model)
        );
        h.auto.rig.save(&project);
        h.auto.rig.open(&project);
        for hash in &now {
            assert!(
                h.session().source_samples(hash).is_some(),
                "{another_model}"
            );
        }
    }
}
