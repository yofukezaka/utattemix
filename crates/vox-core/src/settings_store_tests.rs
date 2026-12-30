//! `settings_store` のテスト。 ID は feature doc f004 の `## テスト` の `### オーディオ設定 (vox-core)`。
//! 期待値は literal で書く。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;

use crate::audio_settings::{AudioSettings, BufferChoice, DeviceChoice, RateChoice};
use crate::settings_store::*;
use crate::test_support::{FakeSettingsFs, TempDir, ThreadNameFs};

fn settings(device: DeviceChoice, rate: RateChoice, buffer: BufferChoice) -> AudioSettings {
    AudioSettings {
        device,
        rate,
        buffer,
    }
}

/// S1 の設定 (出力デバイス `Speakers (Test)`、48000、512)。
fn s1_settings() -> AudioSettings {
    settings(
        DeviceChoice::Named("Speakers (Test)".to_string()),
        RateChoice::Fixed(48000),
        BufferChoice::Fixed(512),
    )
}

/// キャッシュの上限が既定値 (10)、分離のモデルが既定 (distilled) の、書き込む値。
fn stored(audio: AudioSettings) -> StoredSettings {
    StoredSettings {
        audio,
        cache_limit_gb: 10,
        separation_model: "distilled".to_string(),
    }
}

fn real() -> RealSettingsFs {
    RealSettingsFs
}

/// `settings.json` を JSON として読む。
fn read_json(dir: &Path) -> serde_json::Value {
    let bytes = std::fs::read(dir.join("settings.json")).expect("settings.json がある");
    serde_json::from_slice(&bytes).expect("settings.json は JSON")
}

/// フォルダの `.tmp` で終わるファイル名。
fn tmp_files(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect()
}

/// 末尾に `\` を付けた文字列のパス。
fn with_trailing_backslash(dir: &Path) -> PathBuf {
    PathBuf::from(format!("{}\\", dir.display()))
}

// ---- 読み込み ----

#[test]
fn s3_read_returns_missing_when_there_is_no_file() {
    let tmp = TempDir::new("settings-missing");
    assert_eq!(read_settings(tmp.path(), &real()), SettingsLoad::Missing);
}

#[test]
fn read_returns_missing_when_the_folder_does_not_exist() {
    let tmp = TempDir::new("settings-nofolder");
    let dir = tmp.path().join("nothing").join("here");
    assert_eq!(read_settings(&dir, &real()), SettingsLoad::Missing);
}

fn read_text(label: &str, text: &str) -> SettingsLoad {
    let tmp = TempDir::new(label);
    tmp.write("settings.json", text.as_bytes());
    read_settings(tmp.path(), &real())
}

#[test]
fn read_accepts_the_documented_default_file() {
    let load = read_text(
        "settings-default",
        r#"{"output_device": null, "sample_rate": "match_cover_vocal", "buffer_size": "device_default"}"#,
    );
    assert_eq!(load, SettingsLoad::Loaded(AudioSettings::default()));
}

#[test]
fn read_accepts_a_named_device_and_integers() {
    let load = read_text(
        "settings-s1",
        r#"{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512}"#,
    );
    assert_eq!(load, SettingsLoad::Loaded(s1_settings()));
}

#[test]
fn read_accepts_whitespace_and_key_order_freely() {
    let load = read_text(
        "settings-order",
        "\n  {\n \"buffer_size\" : 256 ,\"sample_rate\":44100,\n\"output_device\":\"USB\"}\n\n",
    );
    assert_eq!(
        load,
        SettingsLoad::Loaded(settings(
            DeviceChoice::Named("USB".to_string()),
            RateChoice::Fixed(44100),
            BufferChoice::Fixed(256),
        ))
    );
}

#[test]
fn s4_a_file_with_only_an_open_brace_is_invalid() {
    assert_eq!(read_text("settings-s4", "{"), SettingsLoad::Invalid);
}

#[test]
fn an_empty_file_and_non_object_json_are_invalid() {
    for (label, text) in [
        ("empty", ""),
        ("array", "[]"),
        ("string", "\"settings\""),
        ("null", "null"),
        ("number", "48000"),
        ("empty-object", "{}"),
    ] {
        assert_eq!(
            read_text(&format!("settings-top-{label}"), text),
            SettingsLoad::Invalid,
            "{label}"
        );
    }
}

#[test]
fn trailing_garbage_after_the_object_is_invalid() {
    let text = r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 512} x"#;
    assert_eq!(read_text("settings-garbage", text), SettingsLoad::Invalid);
}

#[test]
fn a_file_that_is_not_utf8_is_invalid() {
    let tmp = TempDir::new("settings-binary");
    tmp.write("settings.json", &[0xFF, 0xFE, 0x00, 0x7B]);
    assert_eq!(read_settings(tmp.path(), &real()), SettingsLoad::Invalid);
}

fn json_with(sample_rate: &str, buffer_size: &str) -> String {
    format!(
        r#"{{"output_device": null, "sample_rate": {sample_rate}, "buffer_size": {buffer_size}}}"#
    )
}

#[test]
fn s7_every_rate_choice_is_accepted() {
    for rate in [44100u32, 48000, 88200, 96000, 176400, 192000] {
        let load = read_text(
            &format!("settings-rate-{rate}"),
            &json_with(&rate.to_string(), "\"device_default\""),
        );
        assert_eq!(
            load,
            SettingsLoad::Loaded(settings(
                DeviceChoice::SystemDefault,
                RateChoice::Fixed(rate),
                BufferChoice::DeviceDefault,
            )),
            "{rate}"
        );
    }
}

#[test]
fn s7_rates_next_to_the_choices_are_invalid() {
    for rate in [
        "22050",
        "44099",
        "44101",
        "47999",
        "48001",
        "191999",
        "192001",
        "0",
        "-48000",
        "48000.0",
        "48000.5",
        "true",
        "null",
        "\"48000\"",
        "\"other\"",
        "\"MATCH_COVER_VOCAL\"",
        "[]",
        "{}",
    ] {
        let load = read_text(
            &format!("settings-badrate-{}", rate.len()),
            &json_with(rate, "\"device_default\""),
        );
        assert_eq!(load, SettingsLoad::Invalid, "sample_rate {rate}");
    }
}

#[test]
fn s7_every_buffer_choice_is_accepted() {
    for size in [64u32, 128, 256, 512, 1024, 2048, 4096] {
        let load = read_text(
            &format!("settings-buffer-{size}"),
            &json_with("\"match_cover_vocal\"", &size.to_string()),
        );
        assert_eq!(
            load,
            SettingsLoad::Loaded(settings(
                DeviceChoice::SystemDefault,
                RateChoice::MatchCoverVocal,
                BufferChoice::Fixed(size),
            )),
            "{size}"
        );
    }
}

#[test]
fn s7_buffers_next_to_the_choices_are_invalid() {
    for size in [
        "100",
        "63",
        "65",
        "127",
        "4095",
        "4097",
        "8192",
        "0",
        "-512",
        "512.0",
        "512.5",
        "true",
        "null",
        "\"512\"",
        "\"other\"",
        "\"DEVICE_DEFAULT\"",
        "[]",
        "{}",
    ] {
        let load = read_text(
            &format!("settings-badbuffer-{}", size.len()),
            &json_with("\"match_cover_vocal\"", size),
        );
        assert_eq!(load, SettingsLoad::Invalid, "buffer_size {size}");
    }
}

#[test]
fn output_device_must_be_null_or_a_string() {
    for device in ["1", "true", "[]", "{}"] {
        let text =
            format!(r#"{{"output_device": {device}, "sample_rate": 48000, "buffer_size": 512}}"#);
        assert_eq!(
            read_text(&format!("settings-baddevice-{}", device.len()), &text),
            SettingsLoad::Invalid,
            "output_device {device}"
        );
    }
}

#[test]
fn s9_a_missing_key_is_invalid() {
    for (label, text) in [
        ("buffer", r#"{"output_device": null, "sample_rate": 48000}"#),
        ("rate", r#"{"output_device": null, "buffer_size": 512}"#),
        ("device", r#"{"sample_rate": 48000, "buffer_size": 512}"#),
    ] {
        assert_eq!(
            read_text(&format!("settings-nokey-{label}"), text),
            SettingsLoad::Invalid,
            "キー {label} がない"
        );
    }
}

#[test]
fn s9_extra_keys_are_ignored() {
    let load = read_text(
        "settings-extra",
        r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 512, "extra": 1}"#,
    );
    assert_eq!(
        load,
        SettingsLoad::Loaded(settings(
            DeviceChoice::SystemDefault,
            RateChoice::Fixed(48000),
            BufferChoice::Fixed(512),
        ))
    );
}

#[test]
fn a_read_failure_other_than_not_found_is_invalid() {
    let tmp = TempDir::new("settings-readerr");
    tmp.write(
        "settings.json",
        br#"{"output_device": null, "sample_rate": 48000, "buffer_size": 512}"#,
    );
    let fs = FakeSettingsFs::new();
    *fs.read_error.lock().unwrap() = Some(io::ErrorKind::PermissionDenied);
    assert_eq!(
        read_settings(tmp.path(), fs.as_ref()),
        SettingsLoad::Invalid
    );

    *fs.read_error.lock().unwrap() = Some(io::ErrorKind::NotFound);
    assert_eq!(
        read_settings(tmp.path(), fs.as_ref()),
        SettingsLoad::Missing
    );
}

// ---- キャッシュの上限の読み込み ----

/// `cache_limit_gb` の値 (JSON の書き方のまま) を足した、3 つのキーが正しい設定ファイルの中身。
fn with_limit(limit_json: &str) -> String {
    format!(
        r#"{{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": {limit_json}}}"#
    )
}

/// `cache_limit_gb` のない、3 つのキーが正しい設定ファイルの中身。
const WITHOUT_LIMIT: &str =
    r#"{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512}"#;

/// オーディオ設定の結果と、キャッシュの上限。
fn audio_and_limit(dir: &Path, fs: &dyn SettingsFs) -> (SettingsLoad, u32) {
    let read = read_stored_settings(dir, fs);
    (read.audio, read.cache_limit_gb)
}

fn read_stored_text(label: &str, text: &str) -> (SettingsLoad, u32) {
    let tmp = TempDir::new(label);
    tmp.write("settings.json", text.as_bytes());
    audio_and_limit(tmp.path(), &real())
}

#[test]
fn c1_the_limit_is_read_at_the_ends_of_the_range() {
    assert_eq!(
        read_stored_text("limit-min", &with_limit("1")),
        (SettingsLoad::Loaded(s1_settings()), 1)
    );
    assert_eq!(
        read_stored_text("limit-max", &with_limit("1000")),
        (SettingsLoad::Loaded(s1_settings()), 1000)
    );
    assert_eq!(
        read_stored_text("limit-mid", &with_limit("37")),
        (SettingsLoad::Loaded(s1_settings()), 37)
    );
}

#[test]
fn c1_values_outside_the_range_or_not_integers_give_10() {
    let without_limit = read_stored_text("limit-none-reference", WITHOUT_LIMIT);
    assert_eq!(without_limit, (SettingsLoad::Loaded(s1_settings()), 10));

    for (label, limit_json) in [
        ("zero", "0"),
        ("over", "1001"),
        ("negative", "-1"),
        ("fraction", "10.5"),
        ("one-point-zero", "1.0"),
        ("exponent", "1e3"),
        ("string", "\"10\""),
        ("null", "null"),
    ] {
        let (load, limit) = read_stored_text(&format!("limit-{label}"), &with_limit(limit_json));
        assert_eq!(limit, 10, "{label}");
        assert_eq!(load, without_limit.0, "{label}");
    }
}

#[test]
fn c1_an_unreadable_or_missing_file_gives_10_and_keeps_the_audio_result() {
    let tmp = TempDir::new("limit-missing-file");
    assert_eq!(
        audio_and_limit(tmp.path(), &real()),
        (SettingsLoad::Missing, 10)
    );

    let tmp = TempDir::new("limit-read-error");
    tmp.write("settings.json", with_limit("5").as_bytes());
    let fs = FakeSettingsFs::new();
    *fs.read_error.lock().unwrap() = Some(io::ErrorKind::PermissionDenied);
    assert_eq!(
        audio_and_limit(tmp.path(), fs.as_ref()),
        (SettingsLoad::Invalid, 10)
    );

    assert_eq!(
        read_stored_text("limit-not-json", "{"),
        (SettingsLoad::Invalid, 10)
    );

    // 上限は、オーディオ設定とは独立に読む
    assert_eq!(
        read_stored_text(
            "limit-bad-audio",
            r#"{"output_device": null, "sample_rate": 22050, "buffer_size": 512, "cache_limit_gb": 5}"#
        ),
        (SettingsLoad::Invalid, 5)
    );
}

#[test]
fn c1_json_that_is_not_an_object_gives_10_and_invalid_audio_settings() {
    // JSON としては読めるが、オブジェクトでない (中の `cache_limit_gb` は読まない)
    assert_eq!(
        read_stored_text("limit-array-of-object", r#"[{"cache_limit_gb": 5}]"#),
        (SettingsLoad::Invalid, 10)
    );
}

#[test]
fn c2_an_old_file_without_the_limit_still_loads_the_audio_settings() {
    assert_eq!(
        read_stored_text("limit-old-file", WITHOUT_LIMIT),
        (SettingsLoad::Loaded(s1_settings()), 10)
    );
    assert_eq!(
        read_text("limit-old-file-read", WITHOUT_LIMIT),
        SettingsLoad::Loaded(s1_settings())
    );
}

// ---- 書き込み ----

#[test]
fn s1_write_creates_the_documented_json_and_reads_back_the_same_values() {
    let tmp = TempDir::new("settings-s1-write");
    write_settings(tmp.path(), &stored(s1_settings()), &real()).unwrap();

    assert_eq!(
        read_json(tmp.path()),
        json!({"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 10, "separation_model": "distilled"})
    );
    assert_eq!(
        read_settings(tmp.path(), &real()),
        SettingsLoad::Loaded(s1_settings())
    );
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn write_default_settings_uses_null_and_the_two_keywords() {
    let tmp = TempDir::new("settings-write-default");
    write_settings(tmp.path(), &stored(AudioSettings::default()), &real()).unwrap();
    assert_eq!(
        read_json(tmp.path()),
        json!({"output_device": null, "sample_rate": "match_cover_vocal", "buffer_size": "device_default", "cache_limit_gb": 10, "separation_model": "distilled"})
    );
    assert_eq!(
        read_settings(tmp.path(), &real()),
        SettingsLoad::Loaded(AudioSettings::default())
    );
}

#[test]
fn write_keeps_the_documented_key_order() {
    let tmp = TempDir::new("settings-write-order");
    write_settings(tmp.path(), &stored(s1_settings()), &real()).unwrap();
    let text = std::fs::read_to_string(tmp.path().join("settings.json")).unwrap();
    let positions: Vec<Option<usize>> = [
        "\"output_device\"",
        "\"sample_rate\"",
        "\"buffer_size\"",
        "\"cache_limit_gb\"",
        "\"separation_model\"",
    ]
    .iter()
    .map(|key| text.find(key))
    .collect();
    assert!(
        positions.windows(2).all(
            |pair| matches!((pair[0], pair[1]), (Some(first), Some(second)) if first < second)
        ),
        "{text}"
    );
}

#[test]
fn c2_written_files_have_five_keys_and_read_back_the_same() {
    let tmp = TempDir::new("settings-c2-write");
    let values = StoredSettings {
        audio: s1_settings(),
        cache_limit_gb: 37,
        separation_model: "full".to_string(),
    };
    write_settings(tmp.path(), &values, &real()).unwrap();

    assert_eq!(
        read_json(tmp.path()),
        json!({"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 37, "separation_model": "full"})
    );
    assert_eq!(
        audio_and_limit(tmp.path(), &real()),
        (SettingsLoad::Loaded(s1_settings()), 37)
    );
    let text = std::fs::read_to_string(tmp.path().join("settings.json")).unwrap();
    let positions: Vec<Option<usize>> = [
        "\"output_device\"",
        "\"sample_rate\"",
        "\"buffer_size\"",
        "\"cache_limit_gb\"",
        "\"separation_model\"",
    ]
    .iter()
    .map(|key| text.find(key))
    .collect();
    assert!(
        positions.windows(2).all(
            |pair| matches!((pair[0], pair[1]), (Some(first), Some(second)) if first < second)
        ),
        "{text}"
    );
    assert!(text.ends_with("}\n"), "{text:?}");
}

#[test]
fn write_replaces_an_existing_file() {
    let tmp = TempDir::new("settings-replace");
    write_settings(tmp.path(), &stored(s1_settings()), &real()).unwrap();
    let second = settings(
        DeviceChoice::SystemDefault,
        RateChoice::Fixed(96000),
        BufferChoice::Fixed(256),
    );
    write_settings(tmp.path(), &stored(second), &real()).unwrap();
    assert_eq!(
        read_json(tmp.path()),
        json!({"output_device": null, "sample_rate": 96000, "buffer_size": 256, "cache_limit_gb": 10, "separation_model": "distilled"})
    );
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn s8_write_creates_missing_folders() {
    let tmp = TempDir::new("settings-s8");
    let dir = tmp.path().join("a").join("b");
    let only_buffer = buffer_only(512);
    write_settings(&dir, &stored(only_buffer), &real()).unwrap();
    assert_eq!(read_json(&dir)["buffer_size"], json!(512));
}

fn buffer_only(size: u32) -> AudioSettings {
    settings(
        DeviceChoice::SystemDefault,
        RateChoice::MatchCoverVocal,
        BufferChoice::Fixed(size),
    )
}

/// 一時ファイルのパスが `<file_name>.<プロセス ID>.<連番>.tmp` の形のとき、その連番。
fn tmp_sequence(path: &Path, file_name: &str) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    let prefix = format!("{file_name}.{}.", std::process::id());
    name.strip_prefix(&prefix)?
        .strip_suffix(".tmp")?
        .parse()
        .ok()
}

#[test]
fn write_goes_through_a_temp_file_named_with_the_process_id_and_a_sequence_number() {
    let tmp = TempDir::new("settings-tmpname");
    let fs = FakeSettingsFs::new();
    write_settings(tmp.path(), &stored(buffer_only(512)), fs.as_ref()).unwrap();
    let created = fs.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].parent().unwrap(), tmp.path());
    assert!(
        tmp_sequence(&created[0], "settings.json").is_some(),
        "一時ファイル名が `settings.json.<pid>.<連番>.tmp` の形でない: {:?}",
        created[0]
    );
}

#[test]
fn each_write_uses_a_new_temp_file_name() {
    let tmp = TempDir::new("settings-tmpname-unique");
    let fs = FakeSettingsFs::new();
    write_settings(tmp.path(), &stored(buffer_only(512)), fs.as_ref()).unwrap();
    write_settings(tmp.path(), &stored(buffer_only(256)), fs.as_ref()).unwrap();
    let created = fs.created.lock().unwrap().clone();
    assert_eq!(created.len(), 2);
    assert_ne!(created[0], created[1]);
}

#[test]
fn write_replaces_a_stale_temp_file_of_the_same_name() {
    /// 最初の `create_new` で、同じ名前の古いファイルがすでにあったことにする。
    struct StaleOnce {
        armed: std::sync::atomic::AtomicBool,
    }
    impl SettingsFs for StaleOnce {
        fn create_new(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
            if self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
                std::fs::write(path, b"old")?;
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            RealSettingsFs.create_new(path)
        }
    }

    let tmp = TempDir::new("settings-stale");
    let fs = StaleOnce {
        armed: std::sync::atomic::AtomicBool::new(true),
    };
    write_settings(tmp.path(), &stored(buffer_only(512)), &fs).unwrap();
    assert_eq!(read_json(tmp.path())["buffer_size"], json!(512));
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn s5_a_folder_that_cannot_be_created_reports_the_folder_with_a_trailing_backslash() {
    let tmp = TempDir::new("settings-s5");
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);

    let error = write_settings(tmp.path(), &stored(buffer_only(512)), fs.as_ref()).unwrap_err();
    assert_eq!(
        error,
        SettingsWriteError {
            dir: with_trailing_backslash(tmp.path())
        }
    );
    assert!(!tmp.path().join("settings.json").exists());

    fs.set_fail_create_dir_all(false);
    write_settings(tmp.path(), &stored(buffer_only(256)), fs.as_ref()).unwrap();
    assert_eq!(read_json(tmp.path())["buffer_size"], json!(256));
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn the_reported_folder_has_exactly_one_trailing_backslash() {
    let tmp = TempDir::new("settings-slash");
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);

    let already = with_trailing_backslash(tmp.path());
    let error = write_settings(&already, &stored(buffer_only(512)), fs.as_ref()).unwrap_err();
    assert_eq!(error.dir, with_trailing_backslash(tmp.path()));
}

#[test]
fn the_reported_folder_is_an_absolute_path() {
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);
    let error = write_settings(
        Path::new("rel\\sub"),
        &stored(buffer_only(512)),
        fs.as_ref(),
    )
    .unwrap_err();
    let expected = format!("{}\\rel\\sub\\", std::env::current_dir().unwrap().display());
    assert_eq!(error.dir, PathBuf::from(expected));
}

#[test]
fn s10_a_failing_write_leaves_no_temp_file_and_keeps_the_old_settings() {
    let tmp = TempDir::new("settings-s10");
    write_settings(tmp.path(), &stored(s1_settings()), &real()).unwrap();
    let before = std::fs::read(tmp.path().join("settings.json")).unwrap();

    let fs = FakeSettingsFs::new();
    fs.set_fail_write(true);
    let error = write_settings(tmp.path(), &stored(buffer_only(256)), fs.as_ref()).unwrap_err();
    assert_eq!(error.dir, with_trailing_backslash(tmp.path()));

    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
    assert_eq!(
        std::fs::read(tmp.path().join("settings.json")).unwrap(),
        before
    );
}

#[test]
fn s10_a_failing_write_with_no_earlier_file_leaves_no_settings_json() {
    let tmp = TempDir::new("settings-s10-none");
    let fs = FakeSettingsFs::new();
    fs.set_fail_write(true);
    assert!(write_settings(tmp.path(), &stored(buffer_only(512)), fs.as_ref()).is_err());
    assert!(!tmp.path().join("settings.json").exists());
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn a_failing_rename_removes_the_temp_file_and_keeps_the_old_settings() {
    let tmp = TempDir::new("settings-rename");
    write_settings(tmp.path(), &stored(s1_settings()), &real()).unwrap();
    let before = std::fs::read(tmp.path().join("settings.json")).unwrap();

    let fs = FakeSettingsFs::new();
    fs.set_fail_rename(true);
    assert!(write_settings(tmp.path(), &stored(buffer_only(256)), fs.as_ref()).is_err());

    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
    assert_eq!(
        std::fs::read(tmp.path().join("settings.json")).unwrap(),
        before
    );
}

#[test]
fn a_temp_file_that_cannot_be_removed_stays_and_the_write_still_fails() {
    let tmp = TempDir::new("settings-keep-tmp");
    let fs = FakeSettingsFs::new();
    fs.set_fail_rename(true);
    fs.set_fail_remove_file(true);

    assert!(write_settings(tmp.path(), &stored(buffer_only(512)), fs.as_ref()).is_err());
    let left = tmp_files(tmp.path());
    assert_eq!(left.len(), 1);
    assert!(
        tmp_sequence(&tmp.path().join(&left[0]), "settings.json").is_some(),
        "残った一時ファイル名が `settings.json.<pid>.<連番>.tmp` の形でない: {}",
        left[0]
    );
    assert!(!tmp.path().join("settings.json").exists());
}

#[test]
fn a_file_that_cannot_be_created_is_a_write_failure() {
    let tmp = TempDir::new("settings-nocreate");
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_new(true);
    assert!(write_settings(tmp.path(), &stored(buffer_only(512)), fs.as_ref()).is_err());
    assert!(!tmp.path().join("settings.json").exists());
}

// ---- SettingsWriter ----

fn writer_for(dir: &Path, fs: &Arc<FakeSettingsFs>) -> SettingsWriter {
    SettingsWriter::new(dir.to_path_buf(), Arc::clone(fs) as Arc<dyn SettingsFs>)
}

#[test]
fn the_writer_writes_on_the_worker_and_reports_success_in_the_queue() {
    let tmp = TempDir::new("writer-ok");
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);
    assert_eq!(writer.try_recv_result(), None);

    writer.write(SettingsWriteKind::Audio, stored(s1_settings()));
    assert!(writer.wait_idle());

    assert_eq!(
        writer.try_recv_result(),
        Some((SettingsWriteKind::Audio, Ok(())))
    );
    assert_eq!(writer.try_recv_result(), None);
    assert_eq!(
        read_settings(tmp.path(), &real()),
        SettingsLoad::Loaded(s1_settings())
    );
}

#[test]
fn the_writer_tags_each_result_with_its_kind() {
    let tmp = TempDir::new("writer-kinds");
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);

    fs.set_fail_create_dir_all(true);
    writer.write(SettingsWriteKind::Audio, stored(buffer_only(512)));
    assert!(writer.wait_idle());
    fs.set_fail_create_dir_all(false);
    writer.write(SettingsWriteKind::CacheLimit, stored(buffer_only(512)));
    assert!(writer.wait_idle());

    assert_eq!(
        writer.try_recv_result(),
        Some((
            SettingsWriteKind::Audio,
            Err(SettingsWriteError {
                dir: with_trailing_backslash(tmp.path())
            })
        ))
    );
    assert_eq!(
        writer.try_recv_result(),
        Some((SettingsWriteKind::CacheLimit, Ok(())))
    );
    assert_eq!(writer.try_recv_result(), None);
}

#[test]
fn wait_idle_returns_at_once_when_nothing_was_written() {
    let tmp = TempDir::new("writer-idle");
    let writer = writer_for(tmp.path(), &FakeSettingsFs::new());
    assert!(writer.wait_idle());
    assert_eq!(writer.try_recv_result(), None);
}

#[test]
fn wait_idle_reports_a_timeout_instead_of_returning_silently() {
    let tmp = TempDir::new("writer-timeout");
    let fs = FakeSettingsFs::new();
    let stop = fs.block_create_new();
    let writer = writer_for(tmp.path(), &fs);

    writer.write(SettingsWriteKind::Audio, stored(buffer_only(512)));
    stop.wait_arrived();
    // 書き込みが止まっている間は、上限を過ぎると false
    assert!(!writer.wait_idle_for(std::time::Duration::from_millis(50)));

    stop.release();
    // 書き終えれば true
    assert!(writer.wait_idle_for(std::time::Duration::from_secs(30)));
    assert_eq!(read_json(tmp.path())["buffer_size"], json!(512));
}

#[test]
fn s5_the_writer_reports_a_failure_then_succeeds_after_the_folder_becomes_writable() {
    let tmp = TempDir::new("writer-s5");
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);
    let writer = writer_for(tmp.path(), &fs);

    writer.write(SettingsWriteKind::Audio, stored(buffer_only(512)));
    assert!(writer.wait_idle());
    assert_eq!(
        writer.try_recv_result(),
        Some((
            SettingsWriteKind::Audio,
            Err(SettingsWriteError {
                dir: with_trailing_backslash(tmp.path())
            })
        ))
    );
    assert!(!tmp.path().join("settings.json").exists());

    fs.set_fail_create_dir_all(false);
    writer.write(SettingsWriteKind::Audio, stored(buffer_only(256)));
    assert!(writer.wait_idle());
    assert_eq!(
        writer.try_recv_result(),
        Some((SettingsWriteKind::Audio, Ok(())))
    );
    assert_eq!(read_json(tmp.path())["buffer_size"], json!(256));
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn s11_writes_are_done_in_the_order_given_and_the_last_one_remains() {
    let tmp = TempDir::new("writer-s11");
    let fs = FakeSettingsFs::new();
    let stop = fs.block_create_new();
    let writer = writer_for(tmp.path(), &fs);

    // ワーカーが止まっている間も、write は待たずに戻る
    writer.write(SettingsWriteKind::Audio, stored(buffer_only(512)));
    stop.wait_arrived();
    writer.write(SettingsWriteKind::Audio, stored(buffer_only(256)));
    assert_eq!(writer.try_recv_result(), None);
    assert!(!tmp.path().join("settings.json").exists());

    stop.release();
    assert!(writer.wait_idle());

    assert_eq!(
        writer.try_recv_result(),
        Some((SettingsWriteKind::Audio, Ok(())))
    );
    assert_eq!(
        writer.try_recv_result(),
        Some((SettingsWriteKind::Audio, Ok(())))
    );
    assert_eq!(writer.try_recv_result(), None);
    assert_eq!(read_json(tmp.path())["buffer_size"], json!(256));
    assert_eq!(fs.created.lock().unwrap().len(), 2);
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn dropping_the_writer_finishes_the_queued_writes() {
    let tmp = TempDir::new("writer-drop");
    let writer = writer_for(tmp.path(), &FakeSettingsFs::new());
    writer.write(SettingsWriteKind::Audio, stored(buffer_only(1024)));
    drop(writer);
    assert_eq!(read_json(tmp.path())["buffer_size"], json!(1024));
}

#[test]
fn a_panicking_file_operation_is_reported_as_a_failure_and_the_worker_goes_on() {
    struct PanicOnce {
        armed: std::sync::atomic::AtomicBool,
    }
    impl SettingsFs for PanicOnce {
        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            if self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
                panic!("偽の操作のパニック (テスト)");
            }
            RealSettingsFs.create_dir_all(path)
        }
    }

    let tmp = TempDir::new("writer-panic");
    let fs = Arc::new(PanicOnce {
        armed: std::sync::atomic::AtomicBool::new(true),
    });
    let writer = SettingsWriter::new(tmp.path().to_path_buf(), fs);

    writer.write(SettingsWriteKind::Audio, stored(buffer_only(512)));
    assert!(writer.wait_idle());
    assert_eq!(
        writer.try_recv_result(),
        Some((
            SettingsWriteKind::Audio,
            Err(SettingsWriteError {
                dir: with_trailing_backslash(tmp.path())
            })
        ))
    );

    writer.write(SettingsWriteKind::Audio, stored(buffer_only(256)));
    assert!(writer.wait_idle());
    assert_eq!(
        writer.try_recv_result(),
        Some((SettingsWriteKind::Audio, Ok(())))
    );
    assert_eq!(read_json(tmp.path())["buffer_size"], json!(256));
}

#[test]
fn the_writer_runs_on_the_settings_writer_thread() {
    let tmp = TempDir::new("writer-thread-name");
    let fs = Arc::new(ThreadNameFs::default());
    let writer = SettingsWriter::new(
        tmp.path().to_path_buf(),
        Arc::clone(&fs) as Arc<dyn SettingsFs>,
    );

    writer.write(SettingsWriteKind::Audio, stored(buffer_only(512)));
    assert!(writer.wait_idle());

    assert_eq!(fs.name().as_deref(), Some("settings-writer"));
}

// ---- 分離のモデルの選択 (f225) ----

/// `separation_model` の値 (JSON の書き方のまま) を足した、3 つのキーが正しい設定ファイルの中身。
fn with_model(model_json: &str) -> String {
    format!(
        r#"{{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 37, "separation_model": {model_json}}}"#
    )
}

fn read_stored(label: &str, text: &str) -> SettingsRead {
    let tmp = TempDir::new(label);
    tmp.write("settings.json", text.as_bytes());
    read_stored_settings(tmp.path(), &real())
}

#[test]
fn the_separation_model_is_read_only_when_it_is_a_string() {
    for (label, model_json, expected) in [
        ("distilled", "\"distilled\"", Some("distilled")),
        ("full", "\"full\"", Some("full")),
        ("other", "\"other\"", Some("other")),
        ("number", "1", None),
        ("null", "null", None),
    ] {
        assert_eq!(
            read_stored(&format!("model-{label}"), &with_model(model_json)),
            SettingsRead {
                audio: SettingsLoad::Loaded(s1_settings()),
                cache_limit_gb: 37,
                separation_model: expected.map(str::to_string),
            },
            "{label}"
        );
    }
    let without = read_stored("model-without-key", WITHOUT_LIMIT);
    assert_eq!(without.separation_model, None);
    assert_eq!(without.audio, SettingsLoad::Loaded(s1_settings()));
}

#[test]
fn the_separation_model_is_read_even_when_the_other_settings_are_bad() {
    let read = read_stored(
        "model-bad-audio",
        r#"{"output_device": null, "sample_rate": 22050, "cache_limit_gb": 0, "separation_model": "full"}"#,
    );
    assert_eq!(
        read,
        SettingsRead {
            audio: SettingsLoad::Invalid,
            cache_limit_gb: 10,
            separation_model: Some("full".to_string()),
        }
    );
}

#[test]
fn the_separation_model_is_written_after_the_cache_limit_and_read_back() {
    let tmp = TempDir::new("model-write");
    let values = StoredSettings {
        audio: s1_settings(),
        cache_limit_gb: 37,
        separation_model: "full".to_string(),
    };
    write_settings(tmp.path(), &values, &real()).unwrap();
    let text = std::fs::read_to_string(tmp.path().join("settings.json")).unwrap();
    assert!(
        text.ends_with("  \"cache_limit_gb\": 37,\n  \"separation_model\": \"full\"\n}\n"),
        "{text:?}"
    );
    assert_eq!(
        read_stored_settings(tmp.path(), &real()).separation_model,
        Some("full".to_string())
    );
}
