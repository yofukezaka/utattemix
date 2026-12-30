//! 本物の通信と、本物の `vox-separator.exe` を使う通しのテスト。 CI では動かせないので、すべて `#[ignore]`。
//! 手元で `cargo test -p vox-core --test separation_real -- --ignored --nocapture --test-threads=1` として動かす。

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vox_core::{
    FakeOutput, Flow, GpuState, ModelCheck, ModelDownloadResult, ModelTransport, ProcessSeparator,
    SEPARATION_MODELS, SeparationModel, Session, SessionConfig, SessionEvent, TransportError,
    TransportResponse, WinHttpTransport, fake_device,
};
use vox_testkit::TempDir;

/// 1 回のダウンロードを待つ上限。
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(30 * 60);

/// 呼ばれた URL を覚えて、本物の WinHTTP に渡す。
#[derive(Default)]
struct Recording(Mutex<Vec<String>>);

impl ModelTransport for Recording {
    fn get(&self, url: &str) -> Result<TransportResponse, TransportError> {
        self.0.lock().unwrap().push(url.to_string());
        WinHttpTransport.get(url)
    }
}

/// 利用者のフォルダに触れないように、すべてを `tmp` の下に置く設定。
fn config(tmp: &TempDir, models_dir: PathBuf) -> SessionConfig {
    SessionConfig {
        cache_dir: tmp.path().join("cache"),
        settings_dir: tmp.path().join("settings"),
        models_dir,
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        auto_analyze: false,
        ..SessionConfig::default()
    }
}

fn file_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// ダウンロードの終わりまで `poll` する。 進み具合が減らないことを確かめ、`on_percent` に渡す。
fn wait_finished(
    session: &mut Session,
    mut on_percent: impl FnMut(&mut Session, u8),
) -> ModelDownloadResult {
    let started = Instant::now();
    let mut seen = 0;
    loop {
        for event in session.poll() {
            if let SessionEvent::ModelDownloadFinished { result, .. } = event {
                return result;
            }
        }
        if let Some(download) = session.model_download() {
            assert!(
                download.percent >= seen,
                "進み具合が {seen} から {} に減った",
                download.percent
            );
            seen = download.percent;
            on_percent(session, seen);
        }
        assert!(
            started.elapsed() < DOWNLOAD_LIMIT,
            "ダウンロードが終わらない"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn check_before_use(session: &Session, model: &SeparationModel) -> ModelCheck {
    session
        .separation_model_files()
        .check_before_use(model, &mut |_| Flow::Continue)
}

/// ファイルの中ほどの 1 バイトを書き換える (大きさは変えない)。
fn flip_one_byte(path: &Path) {
    let mut file = File::options().read(true).write(true).open(path).unwrap();
    let middle = file.metadata().unwrap().len() / 2;
    let mut byte = [0];
    file.seek(SeekFrom::Start(middle)).unwrap();
    file.read_exact(&mut byte).unwrap();
    file.seek(SeekFrom::Start(middle)).unwrap();
    file.write_all(&[!byte[0]]).unwrap();
}

/// 蒸留版の約 219 MB を 1 回と、キャンセルまでの分を受け取る。
#[test]
#[ignore = "本物の通信で、蒸留版のモデルを受け取る"]
fn the_distilled_model_can_be_cancelled_downloaded_checked_and_removed() {
    let model = &SEPARATION_MODELS[0];
    assert_eq!(model.id, "melband-roformer-distilled-1");
    let [core, weights] = model.files else {
        panic!("蒸留版は 2 ファイル");
    };
    let url = |name: &str| format!("https://{}/resolve/{}/{name}", model.source, model.revision);
    let tmp = TempDir::new("real-download");
    let models_dir = tmp.path().join("models");
    let dir = models_dir.join(model.id);
    let transport = Arc::new(Recording::default());
    let mut config_with_transport = config(&tmp, models_dir);
    config_with_transport.model_transport = transport.clone();
    let mut session = Session::new(config_with_transport);

    // 重みの途中でキャンセルする
    let started = Instant::now();
    assert!(session.start_model_download(model).is_some());
    let mut cancelled_at = None;
    let result = wait_finished(&mut session, |session, percent| {
        if percent > 10 && cancelled_at.is_none() {
            println!("cancel at {percent}% after {:?}", started.elapsed());
            cancelled_at = Some(Instant::now());
            let job = session.model_download().unwrap().job;
            session.cancel_job(job);
        }
    });
    let waited = cancelled_at.expect("10% を超える").elapsed();
    println!("{result:?} {waited:?} after the cancel");
    assert_eq!(result, ModelDownloadResult::Cancelled);
    assert!(waited < Duration::from_secs(5));
    assert_eq!(file_names(&dir), [core.name]);
    assert!(!session.separation_model_is_downloaded(model));

    // もう一度。 そろったファイルは取り直さない
    let core_written = fs::metadata(dir.join(core.name))
        .unwrap()
        .modified()
        .unwrap();
    let started = Instant::now();
    assert!(session.start_model_download(model).is_some());
    let mut first_percent = None;
    let result = wait_finished(&mut session, |_, percent| {
        first_percent.get_or_insert(percent);
    });
    println!(
        "{result:?} in {:?}, first seen {first_percent:?}%",
        started.elapsed()
    );
    assert_eq!(result, ModelDownloadResult::Completed);
    assert!(session.separation_model_is_downloaded(model));
    assert_eq!(file_names(&dir), [core.name, weights.name]);
    assert_eq!(
        fs::metadata(dir.join(core.name))
            .unwrap()
            .modified()
            .unwrap(),
        core_written
    );
    assert_eq!(
        *transport.0.lock().unwrap(),
        [url(core.name), url(weights.name), url(weights.name)]
    );
    let started = Instant::now();
    assert_eq!(check_before_use(&session, model), ModelCheck::Valid);
    println!("check_before_use passed in {:?}", started.elapsed());

    // 写しの 1 バイトを書き換えると、使う直前の検証で落ちる
    let copies = tmp.path().join("copies");
    let copy_dir = copies.join(model.id);
    fs::create_dir_all(&copy_dir).unwrap();
    for file in model.files {
        fs::copy(dir.join(file.name), copy_dir.join(file.name)).unwrap();
    }
    flip_one_byte(&copy_dir.join(weights.name));
    let mut broken = Session::new(config(&tmp, copies));
    assert!(broken.separation_model_is_downloaded(model));
    let check = check_before_use(&broken, model);
    println!("check_before_use of the changed copy: {check:?}");
    assert_eq!(check, ModelCheck::Removed);
    broken.report_unusable_model(model, check);
    assert!(!broken.separation_model_is_downloaded(model));
    assert!(
        broken
            .poll()
            .contains(&SessionEvent::SeparationModelBroken {
                model,
                removed: true
            })
    );

    // 削除
    assert_eq!(session.remove_separation_model(model), Ok(()));
    assert!(!dir.exists());
    assert!(!session.separation_model_is_downloaded(model));
}

/// ビルドした `vox-separator.exe`。 このテストの実行ファイルより上の `target` のフォルダにある。
fn built_separator() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .ancestors()
        .map(|dir| dir.join("vox-separator.exe"))
        .find(|path| path.is_file())
        .expect("先に `cargo build -p vox-separator` を動かす")
}

#[test]
#[ignore = "本物の GPU と、vox-separator.exe の隣の onnxruntime.dll と dxcompiler.dll が要る"]
fn the_real_separator_reports_the_gpu_of_this_pc() {
    let tmp = TempDir::new("real-probe");
    let mut config = config(&tmp, tmp.path().join("models"));
    config.vocal_separator = Arc::new(ProcessSeparator::new(built_separator()));
    let mut session = Session::new(config);
    let started = Instant::now();
    session.start_gpu_probe();
    while !session.poll().contains(&SessionEvent::GpuProbeFinished) {
        assert!(
            started.elapsed() < Duration::from_secs(90),
            "調べが終わらない"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("{:?} in {:?}", session.gpu_state(), started.elapsed());
    assert!(
        matches!(session.gpu_state(), GpuState::Known(Some(adapter)) if adapter.dedicated_bytes > 0),
        "GPU が返らない (DLL がないときも、こうなる)"
    );
}
