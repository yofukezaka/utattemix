//! `separation_models` のテスト。 通信も本物の GPU の調べも使わない。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use vox_io::{FileOps, Flow, ModelCheck, RealFileOps};
use vox_model::SeparationModel;

use crate::settings_store::SettingsFs;
use crate::test_doubles::separation::{
    FakeSeparator, SMALL_MODELS, place_small_model, small_content,
};
use crate::test_support::{FakeSettingsFs, TempDir, WAIT_LIMIT, config, wait_idle};
use crate::{
    CacheUsage, GpuAdapter, GpuState, Notice, RateChoice, RemoveModelError, SeparationDevice,
    SeparationError, Session, SessionConfig, SessionEvent, ViewSettings, app_data_base,
};

const DISTILLED: &SeparationModel = &SMALL_MODELS[0];
const FULL: &SeparationModel = &SMALL_MODELS[1];

/// `tmp` の下の設定フォルダとモデルのフォルダを使う設定。
fn separation_config(tmp: &TempDir, separator: &Arc<FakeSeparator>) -> SessionConfig {
    let mut config = config(tmp.cache_dir());
    config.separation_models = SMALL_MODELS;
    config.models_dir = tmp.path().join("models");
    config.vocal_separator = separator.clone();
    config
}

fn session(tmp: &TempDir, separator: &Arc<FakeSeparator>) -> Session {
    Session::new(separation_config(tmp, separator))
}

/// GPU を調べ終えたセッション。
fn probed(tmp: &TempDir, separator: &Arc<FakeSeparator>) -> Session {
    let mut session = session(tmp, separator);
    session.start_gpu_probe();
    wait_idle(&mut session);
    session
}

/// 本家版も使える PC。
fn big_gpu() -> Arc<FakeSeparator> {
    FakeSeparator::with_gpu(6_000_000_000)
}

fn no_gpu() -> Arc<FakeSeparator> {
    FakeSeparator::answering(Ok(None))
}

fn model_dir(tmp: &TempDir, model: &SeparationModel) -> PathBuf {
    tmp.path().join("models").join(model.id)
}

fn place(tmp: &TempDir, model: &SeparationModel) {
    place_small_model(&model_dir(tmp, model), model);
}

fn settings_path(tmp: &TempDir) -> PathBuf {
    tmp.path().join("settings-for-test").join("settings.json")
}

/// `separation_model` が `model_json` (JSON の書き方のまま。 `None` なら鍵がない) の設定ファイルを置き、中身を返す。
fn write_settings_file(tmp: &TempDir, model_json: Option<&str>) -> String {
    let model = model_json.map_or_else(String::new, |value| {
        format!(r#", "separation_model": {value}"#)
    });
    let text = format!(
        r#"{{"output_device": null, "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 37{model}}}"#
    );
    tmp.write("settings-for-test/settings.json", text.as_bytes());
    text
}

fn read_settings_text(tmp: &TempDir) -> String {
    std::fs::read_to_string(settings_path(tmp)).unwrap_or_default()
}

fn saved_json(session: &mut Session, tmp: &TempDir) -> serde_json::Value {
    session.wait_audio_idle();
    serde_json::from_str(&read_settings_text(tmp)).unwrap_or(serde_json::Value::Null)
}

fn shown(session: &Session) -> &'static str {
    session.shown_separation_model().display_name
}

fn active(session: &Session) -> Option<(&'static str, SeparationDevice)> {
    session
        .active_separation_model()
        .map(|active| (active.model.display_name, active.device))
}

/// この feature の出来事だけ。
fn separation_events(events: Vec<SessionEvent>) -> Vec<SessionEvent> {
    events
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                SessionEvent::GpuProbeFinished | SessionEvent::SeparationModelBroken { .. }
            )
        })
        .collect()
}

fn test_gpu(dedicated_bytes: u64) -> GpuState {
    GpuState::Known(Some(GpuAdapter {
        name: "Test GPU".to_string(),
        dedicated_bytes,
    }))
}

// ---- 置き場所 ----

#[test]
fn the_models_are_kept_under_local_app_data_and_outside_the_cache() {
    let config = SessionConfig::default();
    assert_eq!(
        config.models_dir,
        app_data_base().join("Utattemix").join("models")
    );
    assert!(!config.models_dir.starts_with(&config.cache_dir));
    let ids: Vec<&str> = config.separation_models.iter().map(|m| m.id).collect();
    assert_eq!(
        ids,
        ["melband-roformer-distilled-1", "melband-roformer-full-1"]
    );
}

#[test]
fn the_session_uses_the_configured_list_and_folder() {
    let tmp = TempDir::new("models-config");
    let session = session(&tmp, &no_gpu());
    assert_eq!(session.separation_models(), SMALL_MODELS);
    assert_eq!(
        session.separation_model_files().model_dir(FULL),
        model_dir(&tmp, FULL)
    );
}

// ---- GPU の調べ ----

#[test]
fn the_gpu_is_not_probed_until_asked() {
    let tmp = TempDir::new("probe-not-asked");
    let separator = big_gpu();
    let mut session = session(&tmp, &separator);
    session.refresh_separation_models();
    session.select_separation_model(DISTILLED);
    wait_idle(&mut session);
    assert_eq!(separator.probe_count(), 0);
    assert_eq!(session.gpu_state(), &GpuState::Probing);
}

#[test]
fn the_gpu_is_probed_once_and_the_answer_is_kept() {
    let tmp = TempDir::new("probe-once");
    let separator = big_gpu();
    let mut session = session(&tmp, &separator);
    assert_eq!(active(&session), None);

    session.start_gpu_probe();
    session.start_gpu_probe();
    let events = wait_idle(&mut session);
    assert_eq!(separation_events(events), [SessionEvent::GpuProbeFinished]);
    assert_eq!(session.gpu_state(), &test_gpu(6_000_000_000));
    assert_eq!(active(&session), Some(("蒸留版", SeparationDevice::Gpu)));

    session.start_gpu_probe();
    assert_eq!(separation_events(wait_idle(&mut session)), []);
    assert_eq!(separator.probe_count(), 1);
}

#[test]
fn the_probe_has_no_job_row() {
    let tmp = TempDir::new("probe-row");
    let separator = big_gpu();
    separator.hold();
    let mut session = session(&tmp, &separator);
    session.start_gpu_probe();
    assert!(session.has_running_jobs());
    assert_eq!(session.jobs(), []);
    separator.release();
    wait_idle(&mut session);
}

#[test]
fn a_failed_probe_means_no_gpu() {
    let failures = [
        (
            "missing",
            FakeSeparator::answering(Err(SeparationError::ProgramMissing)),
            false,
        ),
        (
            // 自分がキャンセルしていないのに返った `Cancelled` も、調べの失敗
            "cancelled",
            FakeSeparator::answering(Err(SeparationError::Cancelled)),
            false,
        ),
        ("panic", FakeSeparator::panicking(), false),
        ("spawn", big_gpu(), true),
    ];
    for (label, separator, fail_spawn) in failures {
        let tmp = TempDir::new(&format!("probe-{label}"));
        let mut session = session(&tmp, &separator);
        if fail_spawn {
            session.job_host().fail_next_spawn();
        }
        session.start_gpu_probe();
        let events = wait_idle(&mut session);
        assert_eq!(session.gpu_state(), &GpuState::Known(None), "{label}");
        assert_eq!(
            separation_events(events),
            [SessionEvent::GpuProbeFinished],
            "{label}"
        );
    }
}

#[test]
fn the_probe_continues_across_a_new_project() {
    let tmp = TempDir::new("probe-new-project");
    let separator = big_gpu();
    separator.hold();
    let mut session = session(&tmp, &separator);
    session.start_gpu_probe();
    assert!(session.new_project());
    separator.release();
    let events = wait_idle(&mut session);
    assert_eq!(session.gpu_state(), &test_gpu(6_000_000_000));
    assert_eq!(separation_events(events), [SessionEvent::GpuProbeFinished]);
}

#[test]
fn closing_stops_the_probe() {
    let tmp = TempDir::new("probe-close");
    let separator = big_gpu();
    separator.hold();
    let mut session = session(&tmp, &separator);
    session.start_gpu_probe();
    let started = Instant::now();
    while separator.probe_count() == 0 {
        assert!(started.elapsed() < WAIT_LIMIT, "調べが始まらない");
        std::thread::yield_now();
    }
    let closing = Instant::now();
    session.cancel_all_and_wait();
    assert!(closing.elapsed() < Duration::from_secs(5));
    assert!(!session.has_running_jobs());
}

// ---- 選択 ----

#[test]
fn only_a_usable_model_can_be_selected() {
    let tmp = TempDir::new("select-unusable");
    let separator = no_gpu();
    let mut session = session(&tmp, &separator);
    // 調べる前
    session.select_separation_model(FULL);
    assert_eq!(shown(&session), "蒸留版");
    session.start_gpu_probe();
    wait_idle(&mut session);
    // 使える GPU がない
    session.select_separation_model(FULL);
    assert_eq!(shown(&session), "蒸留版");
    session.wait_audio_idle();
    assert!(!settings_path(&tmp).exists());
}

#[test]
fn the_selection_is_saved_and_survives_a_restart() {
    let tmp = TempDir::new("select-restart");
    write_settings_file(&tmp, None);
    {
        let mut session = probed(&tmp, &big_gpu());
        session.select_separation_model(FULL);
        assert_eq!(shown(&session), "本家版");
        assert_eq!(active(&session), Some(("本家版", SeparationDevice::Gpu)));
        assert_eq!(
            saved_json(&mut session, &tmp),
            json!({"output_device": null, "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 37, "separation_model": "full"})
        );
    }
    let mut session = session(&tmp, &big_gpu());
    // 調べている間も、印は変えない
    assert_eq!(shown(&session), "本家版");
    assert_eq!(active(&session), None);
    assert_eq!(session.cache_limit_gb(), 37);
    assert_eq!(session.audio_settings().rate, RateChoice::Fixed(48000));
    // ほかの設定を書いても、選択は残る
    session.set_cache_limit_gb(20);
    assert_eq!(saved_json(&mut session, &tmp)["separation_model"], "full");
}

#[test]
fn the_saved_full_model_waits_for_a_usable_gpu() {
    let tmp = TempDir::new("select-waits");
    let text = write_settings_file(&tmp, Some("\"full\""));
    {
        let mut session = probed(&tmp, &no_gpu());
        assert_eq!(shown(&session), "蒸留版");
        assert_eq!(active(&session), Some(("蒸留版", SeparationDevice::Cpu)));
        session.wait_audio_idle();
        assert_eq!(read_settings_text(&tmp), text);
    }
    let session = probed(&tmp, &big_gpu());
    assert_eq!(shown(&session), "本家版");
    assert_eq!(active(&session), Some(("本家版", SeparationDevice::Gpu)));
}

#[test]
fn pressing_the_shown_model_saves_it() {
    let tmp = TempDir::new("select-shown");
    write_settings_file(&tmp, Some("\"full\""));
    {
        let mut session = probed(&tmp, &no_gpu());
        session.select_separation_model(DISTILLED);
        assert_eq!(
            saved_json(&mut session, &tmp)["separation_model"],
            "distilled"
        );
    }
    let session = probed(&tmp, &big_gpu());
    assert_eq!(shown(&session), "蒸留版");
}

#[test]
fn opening_and_reselecting_do_not_write_the_settings_file() {
    for (label, model_json) in [("without-key", None), ("saved", Some("\"distilled\""))] {
        let tmp = TempDir::new(&format!("select-no-write-{label}"));
        let text = write_settings_file(&tmp, model_json);
        let mut session = probed(&tmp, &big_gpu());
        session.refresh_separation_models();
        session.select_separation_model(DISTILLED);
        session.wait_audio_idle();
        assert_eq!(read_settings_text(&tmp), text, "{label}");
    }
}

#[test]
fn a_missing_or_unknown_saved_value_is_the_default() {
    for (label, model_json) in [
        ("without-key", None),
        ("other", Some("\"other\"")),
        ("number", Some("1")),
        ("null", Some("null")),
    ] {
        let tmp = TempDir::new(&format!("select-default-{label}"));
        write_settings_file(&tmp, model_json);
        let mut session = probed(&tmp, &big_gpu());
        assert_eq!(shown(&session), "蒸留版", "{label}");
        assert_eq!(session.cache_limit_gb(), 37, "{label}");
        assert_eq!(session.audio_settings().rate, RateChoice::Fixed(48000));
        assert!(
            !session
                .status_notices()
                .contains(&Notice::SettingsUnreadable)
        );
        session.set_cache_limit_gb(20);
        assert_eq!(
            saved_json(&mut session, &tmp)["separation_model"],
            "distilled",
            "{label}"
        );
    }
}

/// 分離のモデルの選択の知らせの数。
fn not_saved_count(session: &mut Session) -> usize {
    session.wait_audio_idle();
    wait_idle(session);
    session
        .status_notices()
        .iter()
        .filter(|notice| **notice == Notice::SeparationModelNotSaved)
        .count()
}

#[test]
fn a_failed_save_is_reported_until_the_next_successful_save() {
    let tmp = TempDir::new("select-not-saved");
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);
    let mut config = separation_config(&tmp, &big_gpu());
    config.settings_fs = Arc::clone(&fs) as Arc<dyn SettingsFs>;
    let mut session = Session::new(config);
    session.start_gpu_probe();
    wait_idle(&mut session);

    session.select_separation_model(FULL);
    assert_eq!(not_saved_count(&mut session), 1);
    assert_eq!(shown(&session), "本家版");
    assert_eq!(active(&session), Some(("本家版", SeparationDevice::Gpu)));

    fs.set_fail_create_dir_all(false);
    session.select_separation_model(DISTILLED);
    assert_eq!(not_saved_count(&mut session), 0);

    // ほかの設定の書き込みの成功でも消える
    fs.set_fail_create_dir_all(true);
    session.select_separation_model(FULL);
    assert_eq!(not_saved_count(&mut session), 1);
    fs.set_fail_create_dir_all(false);
    session.set_cache_limit_gb(20);
    assert_eq!(not_saved_count(&mut session), 0);
}

// ---- ファイル ----

#[test]
fn the_downloaded_state_is_refreshed_from_the_disk() {
    let tmp = TempDir::new("downloaded");
    place(&tmp, FULL);
    let mut session = session(&tmp, &big_gpu());
    assert!(session.separation_model_is_downloaded(FULL));
    assert!(!session.separation_model_is_downloaded(DISTILLED));

    // 1 つ目のファイルだけではそろわない
    let dir = model_dir(&tmp, DISTILLED);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("core.onnx"), small_content("core.onnx")).unwrap();
    session.refresh_separation_models();
    assert!(!session.separation_model_is_downloaded(DISTILLED));

    place(&tmp, DISTILLED);
    assert!(!session.separation_model_is_downloaded(DISTILLED));
    session.refresh_separation_models();
    assert!(session.separation_model_is_downloaded(DISTILLED));

    // 別のアプリが消した
    std::fs::remove_file(model_dir(&tmp, FULL).join("full.onnx")).unwrap();
    assert!(session.separation_model_is_downloaded(FULL));
    session.refresh_separation_models();
    assert!(!session.separation_model_is_downloaded(FULL));
}

#[test]
fn selecting_looks_at_the_disk_again() {
    let tmp = TempDir::new("downloaded-select");
    let mut session = probed(&tmp, &big_gpu());
    place(&tmp, FULL);
    session.select_separation_model(FULL);
    assert!(session.separation_model_is_downloaded(FULL));
}

#[test]
fn a_held_model_cannot_be_removed() {
    let tmp = TempDir::new("remove-held");
    place(&tmp, DISTILLED);
    place(&tmp, FULL);
    let mut session = probed(&tmp, &big_gpu());
    session.select_separation_model(FULL);

    let first = session.hold_separation_model(FULL);
    let second = session.hold_separation_model(FULL);
    assert!(session.separation_model_is_in_use(FULL));
    assert!(!session.separation_model_is_in_use(DISTILLED));
    assert_eq!(
        session.remove_separation_model(FULL),
        Err(RemoveModelError::InUse)
    );
    assert!(model_dir(&tmp, FULL).join("full.onnx").exists());

    drop(first);
    assert_eq!(
        session.remove_separation_model(FULL),
        Err(RemoveModelError::InUse)
    );
    drop(second);
    assert!(!session.separation_model_is_in_use(FULL));
    assert_eq!(session.remove_separation_model(FULL), Ok(()));
    assert!(!model_dir(&tmp, FULL).exists());
    assert!(!session.separation_model_is_downloaded(FULL));
    // 選択と、もう一方のモデルは変わらない
    assert_eq!(shown(&session), "本家版");
    assert!(session.separation_model_is_downloaded(DISTILLED));
    assert!(model_dir(&tmp, DISTILLED).join("core.onnx.data").exists());
}

#[test]
fn a_model_that_cannot_be_removed_is_reported() {
    let tmp = TempDir::new("remove-failed");
    place(&tmp, FULL);
    let mut session = session(&tmp, &big_gpu());
    let _open = RealFileOps
        .open_read_deny_delete(&model_dir(&tmp, FULL).join("full.onnx"))
        .unwrap();
    assert_eq!(
        session.remove_separation_model(FULL),
        Err(RemoveModelError::Failed)
    );
    assert!(session.separation_model_is_downloaded(FULL));
}

#[test]
fn a_model_that_failed_the_check_before_use_is_reported() {
    let tmp = TempDir::new("broken");
    place(&tmp, FULL);
    let mut session = session(&tmp, &big_gpu());
    // 大きさは同じで、中身が違う
    std::fs::write(model_dir(&tmp, FULL).join("full.onnx"), b"FULL MODEL").unwrap();
    let check = session
        .separation_model_files()
        .check_before_use(FULL, &mut |_| Flow::Continue);
    assert_eq!(check, ModelCheck::Removed);
    assert!(session.separation_model_is_downloaded(FULL));

    session.report_unusable_model(FULL, check);
    assert!(!session.separation_model_is_downloaded(FULL));
    assert_eq!(
        separation_events(session.poll()),
        [SessionEvent::SeparationModelBroken {
            model: FULL,
            removed: true
        }]
    );

    session.report_unusable_model(FULL, ModelCheck::RemoveFailed);
    assert_eq!(
        separation_events(session.poll()),
        [SessionEvent::SeparationModelBroken {
            model: FULL,
            removed: false
        }]
    );

    for check in [
        ModelCheck::Valid,
        ModelCheck::Cancelled,
        ModelCheck::Unreadable,
    ] {
        session.report_unusable_model(FULL, check);
        assert_eq!(separation_events(session.poll()), [], "{check:?}");
    }
}

#[test]
fn the_broken_model_event_is_kept_across_a_new_project() {
    let tmp = TempDir::new("broken-new-project");
    let mut session = session(&tmp, &big_gpu());
    session.report_unusable_model(FULL, ModelCheck::Removed);
    assert!(session.new_project());
    assert_eq!(
        separation_events(session.poll()),
        [SessionEvent::SeparationModelBroken {
            model: FULL,
            removed: true
        }]
    );
}

fn cache_bytes(session: &mut Session) -> u64 {
    session.measure_cache_usage();
    let started = Instant::now();
    loop {
        session.poll();
        if let CacheUsage::Measured { bytes } = session.cache_usage() {
            return bytes;
        }
        assert!(started.elapsed() < WAIT_LIMIT, "測定が終わらない");
        std::thread::yield_now();
    }
}

/// `dir` の下のすべてのファイルの名前。
fn file_names_under(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            names.extend(file_names_under(&path));
        } else {
            names.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    names
}

#[test]
fn model_files_are_not_counted_in_the_cache_nor_saved_in_the_project() {
    let tmp = TempDir::new("models-outside");
    let mut session = session(&tmp, &big_gpu());
    let dir = session.separation_model_files().model_dir(DISTILLED);
    assert_eq!(dir, model_dir(&tmp, DISTILLED));
    let before = cache_bytes(&mut session);
    place_small_model(&dir, DISTILLED);
    session.refresh_separation_models();
    assert!(session.separation_model_is_downloaded(DISTILLED));
    assert_eq!(cache_bytes(&mut session), before);

    let project = tmp.path().join("p.voxproj");
    assert!(session.save_project(
        project.clone(),
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false
    ));
    let started = Instant::now();
    while session.is_saving() {
        session.poll();
        assert!(started.elapsed() < WAIT_LIMIT, "保存が終わらない");
        std::thread::yield_now();
    }
    let names = file_names_under(&project);
    assert!(names.contains(&"project.json".to_string()), "{names:?}");
    assert!(
        !names.iter().any(|name| name.starts_with("core.onnx")),
        "{names:?}"
    );
}
