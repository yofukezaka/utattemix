//! プロジェクトの保存・開く (`write_project`・`read_project`) のテスト。
//! 期待値は feature doc (f006) の表の literal。 JSON と先頭のバイト列は文字・数値で直接書く。
//! `Session` が要る行 (S3、S4、S12 など) は vox-core のテストが持つ。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use vox_model::{
    Document, FrameCount, FrameOffset, PanelVisibility, Seconds, Source, SourceHash, Track,
    TrackId, TrackRole, ViewSettings,
};

use crate::fs_ops::{FileOps, RealFileOps};
use crate::project::{
    HistoryData, Migrations, OpenError, OpenedProject, ProjectData, SaveError,
    ensure_voxproj_suffix, has_voxproj_suffix, read_project, serialize_history, serialize_project,
    write_project,
};
use crate::test_support::TempDir;

const HASH_AA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_BB: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const HASH_ZERO: &str = "0000000000000000000000000000000000000000000000000000000000000000";

const HISTORY_CORRUPT: &str = "編集履歴を読み込めなかった";

// ---- テストデータ ----

/// 48000 Hz、モノラル、48000 フレームのソース。
fn source_aa() -> Source {
    Source {
        hash: SourceHash([0xaa; 32]),
        path: PathBuf::from(r"C:\audio\vocal.wav"),
        sample_rate: 48000,
        channels: 1,
        frames: FrameCount(48000),
    }
}

fn source_bb() -> Source {
    Source {
        hash: SourceHash([0xbb; 32]),
        path: PathBuf::from(r"C:\audio\karaoke.wav"),
        sample_rate: 44100,
        channels: 2,
        frames: FrameCount(441000),
    }
}

fn track(id: u64, source: u8, name: &str, volume_db: f64) -> Track {
    Track {
        id: TrackId(id),
        role: TrackRole::CoverVocal,
        source: SourceHash([source; 32]),
        name: name.to_string(),
        volume_db,
        pan: 0.0,
        fade_in: FrameCount(0),
        fade_out: FrameCount(0),
        mute: false,
        solo: false,
        visible: true,
        offset: FrameOffset(0),
        analysis: None,
    }
}

/// トラック 1 つ (識別子 1、`vocal`、ソース aa) のドキュメント。
fn doc(volume_db: f64) -> Document {
    Document::from_parts(
        vec![Arc::new(track(1, 0xaa, "vocal", volume_db))],
        TrackId(2),
    )
}

fn project_with(document: Document) -> ProjectData {
    ProjectData {
        sources: vec![source_aa()],
        document,
        view: ViewSettings::default(),
    }
}

/// 版ごとにトラック 1 つの音量が `volumes` のとおりの履歴。 現在の版は `current`。
fn history_of(volumes: &[f64], current: usize) -> HistoryData {
    HistoryData {
        versions: volumes.iter().map(|volume| doc(*volume)).collect(),
        current,
    }
}

/// 保存形式の版 1 で `write_project` を呼ぶ (Phase 1 の保存の版)。
fn write_project_v1(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    fs: &dyn FileOps,
) -> Result<(), SaveError> {
    write_project(dir, data, history, fs, 1)
}

/// 音量が `volumes` の版を持ち、現在の版が `current` の履歴を保存する。
fn save_volumes(dir: &Path, volumes: &[f64], current: usize) {
    let result = write_project_v1(
        dir,
        &project_with(doc(volumes[current])),
        &history_of(volumes, current),
        &RealFileOps,
    );
    assert_eq!(result, Ok(()), "保存できる");
}

/// 一時フォルダと、その下の保存先 (`song.voxproj`) を返す。 音量が `volumes` の履歴を保存済み。
fn saved(label: &str, volumes: &[f64], current: usize) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    save_volumes(&dir, volumes, current);
    (tmp, dir)
}

fn open(dir: &Path) -> Result<OpenedProject, OpenError> {
    read_project(dir, &RealFileOps, &Migrations::default())
}

fn open_ok(dir: &Path) -> OpenedProject {
    let result = open(dir);
    assert!(result.is_ok(), "開ける: {result:?}");
    result.unwrap()
}

/// 現在の版の最初のトラックの音量。
fn volume_of(opened: &OpenedProject) -> f64 {
    assert!(
        !opened.project.document.tracks().is_empty(),
        "トラックがある"
    );
    opened.project.document.tracks()[0].volume_db
}

// ---- ファイルの読み書きの補助 ----

fn read_bytes(path: &Path) -> Vec<u8> {
    let result = std::fs::read(path);
    assert!(result.is_ok(), "{path:?} を読める: {result:?}");
    result.unwrap()
}

fn write_bytes(path: &Path, bytes: &[u8]) {
    let result = std::fs::write(path, bytes);
    assert!(result.is_ok(), "{path:?} に書ける: {result:?}");
}

fn parse_json(bytes: &[u8]) -> Value {
    let result = serde_json::from_slice::<Value>(bytes);
    assert!(result.is_ok(), "JSON として読める: {result:?}");
    result.unwrap()
}

fn read_json(dir: &Path, name: &str) -> Value {
    parse_json(&read_bytes(&dir.join(name)))
}

fn write_json(dir: &Path, name: &str, value: &Value) {
    write_bytes(
        &dir.join(name),
        &serde_json::to_vec_pretty(value).expect("JSON にできる"),
    );
}

/// `name` の JSON を読み、`edit` で書き換えて書き戻す。
fn edit_json(dir: &Path, name: &str, edit: impl FnOnce(&mut Value)) {
    let mut value = read_json(dir, name);
    edit(&mut value);
    write_json(dir, name, &value);
}

/// `history.bin` の先頭 12 バイトを返す。
fn history_header(dir: &Path) -> Vec<u8> {
    let bytes = read_bytes(&dir.join("history.bin"));
    assert!(bytes.len() >= 12, "ヘッダーがある");
    bytes[..12].to_vec()
}

fn read_history_json(dir: &Path) -> Value {
    let bytes = read_bytes(&dir.join("history.bin"));
    assert!(bytes.len() > 12, "ヘッダーの後ろに JSON がある");
    parse_json(&bytes[12..])
}

/// `VOXHIST1` とスキーマバージョン `version`、`json` を並べて `history.bin` に書く。
fn write_history(dir: &Path, version: u32, json: &Value) {
    let mut bytes = b"VOXHIST1".to_vec();
    bytes.extend_from_slice(&version.to_le_bytes());
    bytes.extend_from_slice(&serde_json::to_vec(json).expect("JSON にできる"));
    write_bytes(&dir.join("history.bin"), &bytes);
}

fn edit_history_json(dir: &Path, edit: impl FnOnce(&mut Value)) {
    let mut value = read_history_json(dir);
    edit(&mut value);
    write_history(dir, 1, &value);
}

/// `project.json` の `document` を 1 つの版とする `history.bin` を書き直す (`current` は 0)。
fn rebuild_history_from_project(dir: &Path) {
    let project = read_json(dir, "project.json");
    let tracks = project["document"]["tracks"]
        .as_array()
        .expect("tracks は配列")
        .clone();
    let mut map = serde_json::Map::new();
    let mut keys = Vec::new();
    for (index, track) in tracks.into_iter().enumerate() {
        let key = format!("t{index}");
        map.insert(key.clone(), track);
        keys.push(Value::String(key));
    }
    write_history(
        dir,
        1,
        &json!({
            "tracks": Value::Object(map),
            "versions": [{ "next_track_id": project["document"]["next_track_id"].clone(), "tracks": keys }],
            "current": 0,
        }),
    );
}

/// ファイルの文字列の `from` を `to` に置き換える。 `from` がなければテストの誤りとして落とす。
fn replace_in_file(path: &Path, from: &str, to: &str) {
    let text = String::from_utf8(read_bytes(path)).expect("UTF-8");
    assert!(text.contains(from), "{path:?} に {from:?} がある");
    write_bytes(path, text.replacen(from, to, 1).as_bytes());
}

/// フォルダ直下のファイル名を昇順で返す。
fn file_names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir);
    assert!(entries.is_ok(), "{dir:?} を一覧できる");
    let mut names: Vec<String> = entries
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn rename(from: &Path, to: &Path) {
    let result = std::fs::rename(from, to);
    assert!(
        result.is_ok(),
        "{from:?} を {to:?} にリネームできる: {result:?}"
    );
}

// ---- 失敗を作る偽のファイル操作 ----

/// 指定したファイル名の操作だけを失敗させ、ほかは実際のファイルシステムに委ねる。
#[derive(Default)]
struct FaultyFs {
    /// この名前のファイルを新しく作ると失敗する。
    fail_create_new: Option<&'static str>,
    /// この名前のファイルを元にしたリネームが失敗する。
    fail_rename_from: Option<&'static str>,
    /// この名前のファイルの削除が、残り回数だけ失敗する (`usize::MAX` なら常に)。
    fail_remove: Option<(&'static str, AtomicUsize)>,
    /// この名前のファイルを開いて読むのが (アクセス拒否で) 失敗する。
    fail_open_read: Option<&'static str>,
    /// この名前のファイルの書き出し (`sync_all`) が失敗する。
    fail_sync_all: Option<&'static str>,
    /// 書き出しとリネームの記録 (呼ばれた順の (操作名, ファイル名)。 リネームは元のファイル名)。
    log: Mutex<Vec<(&'static str, String)>>,
}

fn injected(kind: io::ErrorKind) -> io::Error {
    io::Error::new(kind, "injected failure")
}

fn is_named(path: &Path, name: &str) -> bool {
    path.file_name().is_some_and(|n| n == name)
}

impl FaultyFs {
    fn create_new_of(name: &'static str) -> FaultyFs {
        FaultyFs {
            fail_create_new: Some(name),
            ..FaultyFs::default()
        }
    }

    fn rename_from(name: &'static str) -> FaultyFs {
        FaultyFs {
            fail_rename_from: Some(name),
            ..FaultyFs::default()
        }
    }

    fn remove_failing(name: &'static str, times: usize) -> FaultyFs {
        FaultyFs {
            fail_remove: Some((name, AtomicUsize::new(times))),
            ..FaultyFs::default()
        }
    }

    fn open_read_denied(name: &'static str) -> FaultyFs {
        FaultyFs {
            fail_open_read: Some(name),
            ..FaultyFs::default()
        }
    }

    fn sync_all_of(name: &'static str) -> FaultyFs {
        FaultyFs {
            fail_sync_all: Some(name),
            ..FaultyFs::default()
        }
    }

    fn record(&self, op: &'static str, path: &Path) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        self.log.lock().unwrap().push((op, name));
    }

    /// 書き出しとリネームの記録。
    fn log(&self) -> Vec<(&'static str, String)> {
        self.log.lock().unwrap().clone()
    }
}

impl FileOps for FaultyFs {
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        if self
            .fail_create_new
            .is_some_and(|name| is_named(path, name))
        {
            return Err(injected(io::ErrorKind::Other));
        }
        RealFileOps.create_new(path)
    }

    fn sync_all(&self, path: &Path) -> io::Result<()> {
        self.record("sync_all", path);
        if self.fail_sync_all.is_some_and(|name| is_named(path, name)) {
            return Err(injected(io::ErrorKind::Other));
        }
        RealFileOps.sync_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.record("rename", from);
        if self
            .fail_rename_from
            .is_some_and(|name| is_named(from, name))
        {
            return Err(injected(io::ErrorKind::Other));
        }
        RealFileOps.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        if let Some((name, remaining)) = &self.fail_remove
            && is_named(path, name)
        {
            let left = remaining.load(Ordering::SeqCst);
            if left == usize::MAX {
                return Err(injected(io::ErrorKind::PermissionDenied));
            }
            if left > 0 {
                remaining.store(left - 1, Ordering::SeqCst);
                return Err(injected(io::ErrorKind::PermissionDenied));
            }
        }
        RealFileOps.remove_file(path)
    }

    fn open_read(&self, path: &Path) -> io::Result<Box<dyn crate::decode::ReadSeek + Send>> {
        if self.fail_open_read.is_some_and(|name| is_named(path, name)) {
            return Err(injected(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.open_read(path)
    }
}

// ---- S1・S2: ファイルの構成と形式 ----

const TRACK_JSON_TEXT: &str = r#"{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"vocal","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0}"#;

fn track_json_value() -> Value {
    json!({
        "id": 1, "role": "CoverVocal", "source": HASH_AA, "name": "vocal",
        "volume_db": 0.0, "pan": 0.0, "fade_in": 0, "fade_out": 0,
        "mute": false, "solo": false, "visible": true, "offset": 0
    })
}

#[test]
fn s1_save_makes_the_folder_with_exactly_the_two_files() {
    let (_tmp, dir) = saved("s1-files", &[0.0], 0);
    assert!(dir.is_dir());
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
}

#[test]
fn s1_project_json_has_exactly_the_documented_keys_and_values() {
    let (_tmp, dir) = saved("s1-json", &[0.0], 0);
    let expected = json!({
        "schema_version": 1,
        "sources": [
            { "hash": HASH_AA, "path": "C:\\audio\\vocal.wav", "sample_rate": 48000, "channels": 1, "frames": 48000 }
        ],
        "document": { "next_track_id": 2, "tracks": [ track_json_value() ] },
        "view": {
            "pixels_per_second": 100.0,
            "view_start": 0.0,
            "panels": { "toolbar": true, "track_list": true, "inspector": true, "transport": true, "status": true },
            "track_list_width": 200.0,
            "inspector_width": 280.0
        }
    });
    assert_eq!(read_json(&dir, "project.json"), expected);
}

#[test]
fn s1_project_json_writes_every_role_name() {
    let tmp = TempDir::new("s1-roles");
    let dir = tmp.path().join("roles.voxproj");
    let roles = [
        TrackRole::Karaoke,
        TrackRole::OriginalMix,
        TrackRole::OriginalVocal,
        TrackRole::CoverVocal,
    ];
    let tracks: Vec<Arc<Track>> = roles
        .iter()
        .enumerate()
        .map(|(index, role)| {
            let mut t = track(index as u64 + 1, 0xaa, "t", 0.0);
            t.role = *role;
            Arc::new(t)
        })
        .collect();
    let document = Document::from_parts(tracks, TrackId(5));
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    let result = write_project_v1(&dir, &project_with(document), &history, &RealFileOps);
    assert_eq!(result, Ok(()));
    let project = read_json(&dir, "project.json");
    let names: Vec<&str> = project["document"]["tracks"]
        .as_array()
        .expect("配列")
        .iter()
        .map(|t| t["role"].as_str().expect("文字列"))
        .collect();
    assert_eq!(
        names,
        vec!["Karaoke", "OriginalMix", "OriginalVocal", "CoverVocal"]
    );
}

#[test]
fn s2_schema_version_is_1_and_the_history_header_is_12_literal_bytes() {
    let (_tmp, dir) = saved("s2", &[0.0], 0);
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(1));
    assert_eq!(
        history_header(&dir),
        vec![
            0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x01, 0x00, 0x00, 0x00
        ]
    );
}

#[test]
fn history_bin_has_the_documented_shape_and_keys_tracks_by_the_blake3_of_their_json() {
    let (_tmp, dir) = saved("history-shape", &[0.0], 0);
    let bytes = read_bytes(&dir.join("history.bin"));
    // 先頭 12 バイトの後ろは UTF-8 の JSON で、トラックは README の形・キーの順のまま書かれる
    let body = String::from_utf8(bytes[12..].to_vec()).expect("UTF-8");
    assert!(
        body.contains(TRACK_JSON_TEXT),
        "トラックの JSON がハッシュの対象と同じ文字列で書かれる: {body}"
    );
    let key = blake3::hash(TRACK_JSON_TEXT.as_bytes())
        .to_hex()
        .to_string();
    assert_eq!(key.len(), 64);
    let expected = json!({
        "tracks": { key.clone(): track_json_value() },
        "versions": [ { "next_track_id": 2, "tracks": [ key ] } ],
        "current": 0
    });
    assert_eq!(read_history_json(&dir), expected);
}

#[test]
fn s5_history_writes_a_track_with_the_same_content_once() {
    let tmp = TempDir::new("s5");
    let dir = tmp.path().join("s5.voxproj");
    // トラック A (識別子 1) の音量を 0.0、1.0、2.0、3.0 と変えた 4 つの版。 B (識別子 2) は変えない
    let version = |volume: f64| {
        Document::from_parts(
            vec![
                Arc::new(track(1, 0xaa, "a", volume)),
                Arc::new(track(2, 0xaa, "b", 0.0)),
            ],
            TrackId(3),
        )
    };
    let history = HistoryData {
        versions: vec![version(0.0), version(1.0), version(2.0), version(3.0)],
        current: 3,
    };
    let result = write_project_v1(&dir, &project_with(version(3.0)), &history, &RealFileOps);
    assert_eq!(result, Ok(()));
    let json = read_history_json(&dir);
    assert_eq!(json["tracks"].as_object().expect("オブジェクト").len(), 5);
    assert_eq!(json["versions"].as_array().expect("配列").len(), 4);
}

// ---- 書いて読む ----

#[test]
fn roundtrip_restores_the_document_every_version_the_current_position_and_the_view() {
    let tmp = TempDir::new("roundtrip");
    let dir = tmp.path().join("rt.voxproj");
    let mut second = track(2, 0xbb, "karaoke", -12.5);
    second.role = TrackRole::Karaoke;
    second.pan = -0.25;
    second.fade_in = FrameCount(4410);
    second.fade_out = FrameCount(441000);
    second.mute = true;
    second.solo = true;
    second.visible = false;
    second.offset = FrameOffset(-44100);
    let version = |volume: f64| {
        Document::from_parts(
            vec![
                Arc::new(track(1, 0xaa, "ボーカル", volume)),
                Arc::new(second.clone()),
            ],
            TrackId(3),
        )
    };
    let history = HistoryData {
        versions: vec![Document::new(), version(0.0), version(1.5), version(2.5)],
        current: 2,
    };
    let view = ViewSettings {
        pixels_per_second: 250.5,
        view_start: Seconds(12.25),
        panels: PanelVisibility {
            inspector: false,
            status: false,
            ..PanelVisibility::default()
        },
        track_list_width: 333.0,
        inspector_width: 222.0,
    };
    let project = ProjectData {
        sources: vec![source_aa(), source_bb()],
        document: version(1.5),
        view,
    };
    assert_eq!(
        write_project_v1(&dir, &project, &history, &RealFileOps),
        Ok(())
    );

    let opened = open_ok(&dir);
    assert_eq!(opened.project, project);
    assert_eq!(opened.history, Some(history));
}

#[test]
fn roundtrip_of_a_history_whose_current_is_the_last_version_keeps_every_older_version() {
    let (_tmp, dir) = saved("roundtrip-last", &[0.0, 1.0, 2.0, 3.0], 3);
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 3.0);
    assert_eq!(opened.history, Some(history_of(&[0.0, 1.0, 2.0, 3.0], 3)));
}

#[test]
fn roundtrip_of_a_history_with_undone_versions_keeps_the_redo_versions() {
    let (_tmp, dir) = saved("roundtrip-undone", &[0.0, 1.0, 2.0, 3.0], 2);
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 2.0);
    assert_eq!(opened.history, Some(history_of(&[0.0, 1.0, 2.0, 3.0], 2)));
}

#[test]
fn roundtrip_restores_every_64_bit_float_bit_for_bit() {
    let tmp = TempDir::new("roundtrip-bits");
    let dir = tmp.path().join("bits.voxproj");
    // 範囲の内側にある、2 進数でちょうど表せない値・端の隣の値・最小の正規化数・非正規化数 (-0.0 は含めない)
    let volumes = [
        -60.0,
        6.0,
        5.999999999999999,
        -59.99999999999999,
        0.1 + 0.2,
        1.0 / 3.0,
        f64::MIN_POSITIVE,
        5e-324,
        -1e-300,
    ];
    let pans = [
        -1.0,
        1.0,
        0.9999999999999999,
        -0.9999999999999999,
        1e-310,
        2.0 / 3.0,
        0.1 + 0.2,
        1e-300,
        -5e-324,
    ];
    let tracks: Vec<Arc<Track>> = volumes
        .iter()
        .zip(pans.iter())
        .enumerate()
        .map(|(index, (volume, pan))| {
            let mut t = track(index as u64 + 1, 0xaa, "t", *volume);
            t.pan = *pan;
            Arc::new(t)
        })
        .collect();
    let document = Document::from_parts(tracks, TrackId(volumes.len() as u64 + 1));
    let view = ViewSettings {
        pixels_per_second: 100.00000000000001,
        view_start: Seconds(0.1 + 0.2),
        track_list_width: 333.3333333333333,
        inspector_width: 480.0,
        ..ViewSettings::default()
    };
    let edges = ViewSettings {
        pixels_per_second: 65536.0,
        view_start: Seconds(5e-324),
        track_list_width: 120.0,
        inspector_width: 200.0,
        ..ViewSettings::default()
    };
    let low_edge = ViewSettings {
        pixels_per_second: 0.5,
        view_start: Seconds(36000.0),
        track_list_width: 480.0,
        inspector_width: 200.00000000000003,
        ..ViewSettings::default()
    };
    for view in [view, edges, low_edge] {
        let project = ProjectData {
            sources: vec![source_aa()],
            document: document.clone(),
            view,
        };
        let history = HistoryData {
            versions: vec![document.clone()],
            current: 0,
        };
        assert_eq!(
            write_project_v1(&dir, &project, &history, &RealFileOps),
            Ok(())
        );
        let opened = open_ok(&dir);
        let read = &opened.project.document;
        assert_eq!(read.tracks().len(), volumes.len());
        for (index, t) in read.tracks().iter().enumerate() {
            assert_eq!(
                t.volume_db.to_bits(),
                volumes[index].to_bits(),
                "音量 {index}"
            );
            assert_eq!(t.pan.to_bits(), pans[index].to_bits(), "パン {index}");
        }
        let v = opened.project.view;
        assert_eq!(
            v.pixels_per_second.to_bits(),
            view.pixels_per_second.to_bits()
        );
        assert_eq!(v.view_start.0.to_bits(), view.view_start.0.to_bits());
        assert_eq!(
            v.track_list_width.to_bits(),
            view.track_list_width.to_bits()
        );
        assert_eq!(v.inspector_width.to_bits(), view.inspector_width.to_bits());
        let history = opened.history.expect("履歴も読める");
        for (index, t) in history.versions[0].tracks().iter().enumerate() {
            assert_eq!(
                t.volume_db.to_bits(),
                volumes[index].to_bits(),
                "履歴の音量 {index}"
            );
            assert_eq!(t.pan.to_bits(), pans[index].to_bits(), "履歴のパン {index}");
        }
    }
}

// ---- S6・S44・S45・S54: 保存の手順と失敗 ----

/// 音量 1.0 で保存したフォルダ。 2 つのファイルの全バイトを返す。
fn saved_volume_one(label: &str) -> (TempDir, PathBuf, Vec<u8>, Vec<u8>) {
    let (tmp, dir) = saved(label, &[1.0], 0);
    let project = read_bytes(&dir.join("project.json"));
    let history = read_bytes(&dir.join("history.bin"));
    (tmp, dir, project, history)
}

fn save_volume_two_with(dir: &Path, fs: &dyn FileOps) -> Result<(), SaveError> {
    write_project_v1(dir, &project_with(doc(2.0)), &history_of(&[2.0], 0), fs)
}

fn assert_previous_save_untouched(dir: &Path, project: &[u8], history: &[u8]) {
    assert_eq!(read_bytes(&dir.join("project.json")), project);
    assert_eq!(read_bytes(&dir.join("history.bin")), history);
    assert_eq!(
        file_names(dir),
        vec!["history.bin", "project.json"],
        ".tmp と .bak で終わるファイルがない"
    );
}

#[test]
fn s6_failing_the_project_json_rename_keeps_the_previous_files_byte_for_byte() {
    let (_tmp, dir, project, history) = saved_volume_one("s6");
    // このとき history.bin はいったん置き換え済みで、退避ファイルから戻したことになる
    let result = save_volume_two_with(&dir, &FaultyFs::rename_from("project.json.tmp"));
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_previous_save_untouched(&dir, &project, &history);
}

#[test]
fn s6_failing_the_history_bin_rename_keeps_the_previous_files_byte_for_byte() {
    let (_tmp, dir, project, history) = saved_volume_one("s6-first-rename");
    let result = save_volume_two_with(&dir, &FaultyFs::rename_from("history.bin.tmp"));
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_previous_save_untouched(&dir, &project, &history);
}

#[test]
fn s6_failing_to_back_up_history_bin_keeps_the_previous_files_byte_for_byte() {
    let (_tmp, dir, project, history) = saved_volume_one("s6-backup-history");
    // 退避のリネーム (`history.bin` → `history.bin.bak`) が最初に失敗する。 何も退避していない
    let result = save_volume_two_with(&dir, &FaultyFs::rename_from("history.bin"));
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_previous_save_untouched(&dir, &project, &history);
}

#[test]
fn s6_failing_to_back_up_project_json_keeps_the_previous_files_byte_for_byte() {
    let (_tmp, dir, project, history) = saved_volume_one("s6-backup-project");
    // `history.bin` を退避した後に、`project.json` の退避が失敗する。 退避した `history.bin.bak` を戻す
    let result = save_volume_two_with(&dir, &FaultyFs::rename_from("project.json"));
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_previous_save_untouched(&dir, &project, &history);
}

#[test]
fn s6_failing_to_write_a_tmp_file_keeps_the_previous_files_byte_for_byte() {
    for name in ["project.json.tmp", "history.bin.tmp"] {
        let (_tmp, dir, project, history) = saved_volume_one("s6-tmp-write");
        let result = save_volume_two_with(&dir, &FaultyFs::create_new_of(name));
        assert_eq!(result, Err(SaveError::WriteFailed), "{name}");
        assert_previous_save_untouched(&dir, &project, &history);
    }
}

#[test]
fn p10_each_tmp_file_is_synced_before_it_is_renamed() {
    let tmp = TempDir::new("p10-sync");
    let dir = tmp.path().join("song.voxproj");
    let fs = FaultyFs::default();
    let result = write_project_v1(&dir, &project_with(doc(1.0)), &history_of(&[1.0], 0), &fs);
    assert_eq!(result, Ok(()));
    let expected: Vec<(&'static str, String)> = vec![
        ("sync_all", "project.json.tmp".to_string()),
        ("sync_all", "history.bin.tmp".to_string()),
        ("rename", "history.bin.tmp".to_string()),
        ("rename", "project.json.tmp".to_string()),
    ];
    assert_eq!(fs.log(), expected);
}

#[test]
fn p11_a_failed_sync_of_history_tmp_keeps_the_previous_save() {
    let (_tmp, dir, project, history) = saved_volume_one("p11-history");
    let fs = FaultyFs::sync_all_of("history.bin.tmp");
    let result = save_volume_two_with(&dir, &fs);
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_previous_save_untouched(&dir, &project, &history);
    assert!(
        fs.log().iter().all(|(op, _)| *op != "rename"),
        "リネームまで進まない"
    );
}

#[test]
fn p11_a_failed_sync_of_project_tmp_keeps_the_previous_save() {
    let (_tmp, dir, project, history) = saved_volume_one("p11-project");
    let fs = FaultyFs::sync_all_of("project.json.tmp");
    let result = save_volume_two_with(&dir, &fs);
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_previous_save_untouched(&dir, &project, &history);
    assert!(
        fs.log().iter().all(|(op, _)| *op != "rename"),
        "リネームまで進まない"
    );
}

#[test]
fn s6_failing_the_first_ever_save_leaves_no_project_files() {
    let tmp = TempDir::new("s6-first-save");
    let dir = tmp.path().join("new.voxproj");
    let result = write_project_v1(
        &dir,
        &project_with(doc(2.0)),
        &history_of(&[2.0], 0),
        &FaultyFs::rename_from("project.json.tmp"),
    );
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_eq!(file_names(&dir), Vec::<String>::new());
}

#[test]
fn s6_a_leftover_tmp_file_from_a_crashed_save_does_not_block_the_next_save() {
    let (_tmp, dir, _project, _history) = saved_volume_one("s6-leftover-tmp");
    write_bytes(&dir.join("project.json.tmp"), b"half written");
    write_bytes(&dir.join("history.bin.tmp"), b"half written");
    assert_eq!(save_volume_two_with(&dir, &RealFileOps), Ok(()));
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
    assert_eq!(volume_of(&open_ok(&dir)), 2.0);
}

#[test]
fn s44_two_saves_in_a_row_leave_only_the_two_files_with_the_latest_content() {
    let tmp = TempDir::new("s44");
    let dir = tmp.path().join("p0.voxproj");
    save_volumes(&dir, &[0.0], 0);
    save_volumes(&dir, &[2.0], 0);
    save_volumes(&dir, &[3.0], 0);
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
    assert_eq!(
        read_json(&dir, "project.json")["document"]["tracks"][0]["volume_db"],
        json!(3.0)
    );
}

/// S45 の 1 回目の保存の直後の状態を作る。 `project.json` の音量は 2.0、`project.json.bak` (音量 0.0) が残る。
fn after_failed_bak_removal(label: &str) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("p0.voxproj");
    save_volumes(&dir, &[0.0], 0);
    let fs = FaultyFs::remove_failing("project.json.bak", 1);
    let result = save_volume_two_with(&dir, &fs);
    assert_eq!(
        result,
        Ok(()),
        "退避ファイルの削除の失敗は保存の成功として扱う"
    );
    (tmp, dir)
}

#[test]
fn s45_failing_to_remove_a_bak_after_the_swap_is_still_a_success() {
    let (_tmp, dir) = after_failed_bak_removal("s45-first");
    assert_eq!(
        read_json(&dir, "project.json")["document"]["tracks"][0]["volume_db"],
        json!(2.0)
    );
    assert_eq!(
        file_names(&dir),
        vec!["history.bin", "project.json", "project.json.bak"]
    );
    assert_eq!(
        volume_of(&open_ok(&dir)),
        2.0,
        "両方のファイルがあれば .bak を使わない"
    );
}

#[test]
fn s45_the_next_save_removes_the_leftover_bak() {
    let (_tmp, dir) = after_failed_bak_removal("s45-second");
    let fs = FaultyFs::remove_failing("project.json.bak", 0);
    let result = write_project_v1(&dir, &project_with(doc(3.0)), &history_of(&[3.0], 0), &fs);
    assert_eq!(result, Ok(()));
    assert_eq!(
        read_json(&dir, "project.json")["document"]["tracks"][0]["volume_db"],
        json!(3.0)
    );
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
}

#[test]
fn s54_failing_to_remove_a_leftover_bak_fails_the_save_and_changes_nothing() {
    let (_tmp, dir) = after_failed_bak_removal("s54");
    let project = read_bytes(&dir.join("project.json"));
    let history = read_bytes(&dir.join("history.bin"));
    let stale_bak = read_bytes(&dir.join("project.json.bak"));
    let fs = FaultyFs::remove_failing("project.json.bak", usize::MAX);
    let result = write_project_v1(&dir, &project_with(doc(3.0)), &history_of(&[3.0], 0), &fs);
    assert_eq!(result, Err(SaveError::WriteFailed));
    assert_eq!(read_bytes(&dir.join("project.json")), project);
    assert_eq!(read_bytes(&dir.join("history.bin")), history);
    assert_eq!(
        read_bytes(&dir.join("project.json.bak")),
        stale_bak,
        "退避も上書きもしない"
    );
    assert_eq!(
        file_names(&dir),
        vec!["history.bin", "project.json", "project.json.bak"],
        ".tmp で終わるファイルがない"
    );
}

// ---- S11・S11b・S10: 保存先の確認と名前 ----

#[test]
fn s11_a_non_empty_folder_without_project_json_is_not_saved_into() {
    let tmp = TempDir::new("s11");
    let dir = tmp.path().join("other.voxproj");
    std::fs::create_dir(&dir).unwrap();
    write_bytes(&dir.join("a.txt"), b"keep me");
    let result = write_project_v1(
        &dir,
        &project_with(doc(0.0)),
        &history_of(&[0.0], 0),
        &RealFileOps,
    );
    assert_eq!(result, Err(SaveError::NotAProjectFolder));
    assert_eq!(file_names(&dir), vec!["a.txt"]);
    assert_eq!(read_bytes(&dir.join("a.txt")), b"keep me");
}

#[test]
fn s11_a_folder_holding_only_a_subfolder_is_also_not_empty() {
    let tmp = TempDir::new("s11-subfolder");
    let dir = tmp.path().join("other.voxproj");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let result = write_project_v1(
        &dir,
        &project_with(doc(0.0)),
        &history_of(&[0.0], 0),
        &RealFileOps,
    );
    assert_eq!(result, Err(SaveError::NotAProjectFolder));
    assert_eq!(file_names(&dir), vec!["sub"]);
}

#[test]
fn s11_a_folder_with_project_json_and_other_files_is_saved_into() {
    let (_tmp, dir) = saved("s11-existing", &[1.0], 0);
    write_bytes(&dir.join("notes.txt"), b"x");
    assert_eq!(save_volume_two_with(&dir, &RealFileOps), Ok(()));
    assert_eq!(
        file_names(&dir),
        vec!["history.bin", "notes.txt", "project.json"]
    );
    assert_eq!(volume_of(&open_ok(&dir)), 2.0);
}

#[test]
fn s11b_an_existing_empty_folder_is_saved_into_without_error() {
    let tmp = TempDir::new("s11b");
    let dir = tmp.path().join("new.voxproj");
    std::fs::create_dir(&dir).unwrap();
    let result = write_project_v1(
        &dir,
        &project_with(doc(0.0)),
        &history_of(&[0.0], 0),
        &RealFileOps,
    );
    assert_eq!(result, Ok(()));
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
}

#[test]
fn saving_into_a_missing_folder_creates_it() {
    let tmp = TempDir::new("save-creates");
    let dir = tmp.path().join("deep").join("new.voxproj");
    let result = write_project_v1(
        &dir,
        &project_with(doc(0.0)),
        &history_of(&[0.0], 0),
        &RealFileOps,
    );
    assert_eq!(result, Ok(()));
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
}

#[test]
fn s10_ensure_voxproj_suffix_adds_the_suffix_only_when_missing() {
    let base = Path::new(r"C:\tmp");
    assert_eq!(
        ensure_voxproj_suffix(&base.join("song")),
        base.join("song.voxproj")
    );
    assert_eq!(
        ensure_voxproj_suffix(&base.join("song.voxproj")),
        base.join("song.voxproj")
    );
    // 大文字・小文字は区別しない: 付けない
    assert_eq!(
        ensure_voxproj_suffix(&base.join("Song.VOXPROJ")),
        base.join("Song.VOXPROJ")
    );
    assert_eq!(
        ensure_voxproj_suffix(&base.join("Song.VoxProj")),
        base.join("Song.VoxProj")
    );
    // 似ているだけの名前には付ける
    assert_eq!(
        ensure_voxproj_suffix(&base.join("song.voxprojx")),
        base.join("song.voxprojx.voxproj")
    );
    assert_eq!(
        ensure_voxproj_suffix(&base.join("song.vox")),
        base.join("song.vox.voxproj")
    );
    assert_eq!(
        ensure_voxproj_suffix(&base.join("voxproj")),
        base.join("voxproj.voxproj")
    );
}

#[test]
fn s10_ensure_voxproj_suffix_ignores_a_trailing_separator() {
    assert_eq!(
        ensure_voxproj_suffix(Path::new("C:\\tmp\\song\\")),
        Path::new("C:\\tmp").join("song.voxproj")
    );
}

#[test]
fn s10_has_voxproj_suffix_ignores_ascii_case_and_checks_the_folder_name_only() {
    for name in [
        "song.voxproj",
        "Song.VOXPROJ",
        "a.VoxProj",
        ".voxproj",
        "x.y.voxproj",
    ] {
        assert!(
            has_voxproj_suffix(&Path::new(r"C:\tmp").join(name)),
            "{name}"
        );
    }
    for name in [
        "plain",
        "song.voxprojx",
        "song.voxproj.bak",
        "voxproj",
        "song.vox",
        "xvoxproj",
    ] {
        assert!(
            !has_voxproj_suffix(&Path::new(r"C:\tmp").join(name)),
            "{name}"
        );
    }
    // 親のフォルダの名前は見ない
    assert!(!has_voxproj_suffix(
        &Path::new(r"C:\a.voxproj").join("plain")
    ));
}

// ---- S7・S8・S8b: スキーマバージョンと移行 ----

fn add_x(mut value: Value) -> Value {
    value["x"] = json!(1);
    value
}

fn rename_x_to_y(mut value: Value) -> Value {
    let x = value.as_object_mut().expect("オブジェクト").remove("x");
    value["y"] = x.expect("x がある");
    value
}

fn write_wrong_schema_version(value: Value) -> Value {
    // 関数が schema_version を書き換えても、仕組みが n + 1 で上書きする
    let mut value = value;
    value["schema_version"] = json!(99);
    value
}

#[test]
fn s7_migration_applies_the_functions_in_order_and_sets_the_schema_version() {
    let migrations = Migrations {
        project: vec![add_x, rename_x_to_y],
        history: Vec::new(),
    };
    assert_eq!(migrations.current_version(), 3);
    let migrated = migrations.migrate_project(json!({"schema_version": 1}), 1);
    assert_eq!(migrated, json!({"schema_version": 3, "y": 1}));
}

#[test]
fn s7_migration_starts_from_the_file_version() {
    let migrations = Migrations {
        project: vec![add_x, rename_x_to_y],
        history: Vec::new(),
    };
    // 版 2 のファイルは 2 → 3 の関数だけを通る (x は最初からある)
    let migrated = migrations.migrate_project(json!({"schema_version": 2, "x": 7}), 2);
    assert_eq!(migrated, json!({"schema_version": 3, "y": 7}));
    // 現在の版のファイルは変えない
    let same = migrations.migrate_project(json!({"schema_version": 3, "y": 7}), 3);
    assert_eq!(same, json!({"schema_version": 3, "y": 7}));
}

#[test]
fn s7_the_mechanism_overwrites_a_schema_version_written_by_a_function() {
    let migrations = Migrations {
        project: vec![write_wrong_schema_version],
        history: Vec::new(),
    };
    let migrated = migrations.migrate_project(json!({"schema_version": 1}), 1);
    assert_eq!(migrated, json!({"schema_version": 2}));
}

#[test]
fn s7_history_migration_uses_its_own_list_and_adds_no_schema_version() {
    let migrations = Migrations {
        project: vec![add_x],
        history: vec![add_x],
    };
    assert_eq!(migrations.migrate_history(json!({}), 1), json!({"x": 1}));
    assert_eq!(migrations.migrate_history(json!({}), 2), json!({}));
}

#[test]
fn the_default_migrations_have_current_version_1() {
    assert_eq!(Migrations::default().current_version(), 1);
}

#[test]
fn s8_schema_version_1_opens() {
    let (_tmp, dir) = saved("s8-ok", &[0.0], 0);
    assert!(open(&dir).is_ok());
}

#[test]
fn s8_a_newer_schema_version_is_not_opened() {
    let (_tmp, dir) = saved("s8-newer", &[0.0], 0);
    edit_json(&dir, "project.json", |v| v["schema_version"] = json!(2));
    assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));
}

#[test]
fn s8_an_invalid_schema_version_cannot_be_opened() {
    let cases: Vec<(&str, Option<Value>)> = vec![
        ("0", Some(json!(0))),
        ("1.5", Some(json!(1.5))),
        ("1.0", Some(json!(1.0))),
        ("\"1\"", Some(json!("1"))),
        ("-1", Some(json!(-1))),
        ("null", Some(Value::Null)),
        ("missing", None),
    ];
    for (label, value) in cases {
        let (_tmp, dir) = saved("s8-invalid", &[0.0], 0);
        edit_json(&dir, "project.json", |v| match value {
            Some(value) => v["schema_version"] = value,
            None => {
                v.as_object_mut().unwrap().remove("schema_version");
            }
        });
        assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
    }
}

#[test]
fn s8_an_exponent_form_schema_version_is_not_an_integer() {
    let (_tmp, dir) = saved("s8-exp", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"schema_version\": 1",
        "\"schema_version\": 1e0",
    );
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

#[test]
fn s8_an_invalid_project_json_wins_over_a_newer_history_header() {
    // 判定の順 (1)〜(3) が (4) より先: project.json が開けないときは history.bin を判定しない
    let (_tmp, dir) = saved("s8-order", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["document"]["tracks"][0]["name"] = json!("")
    });
    let mut bytes = read_bytes(&dir.join("history.bin"));
    bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
    write_bytes(&dir.join("history.bin"), &bytes);
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

#[test]
fn s8_a_newer_project_json_wins_over_other_invalid_values() {
    // (2) は (3) より先
    let (_tmp, dir) = saved("s8-order-2", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["schema_version"] = json!(2);
        v["document"]["tracks"][0]["name"] = json!("");
    });
    assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));
}

fn set_history_header_version(dir: &Path, version: u32) {
    let mut bytes = read_bytes(&dir.join("history.bin"));
    bytes[8..12].copy_from_slice(&version.to_le_bytes());
    write_bytes(&dir.join("history.bin"), &bytes);
}

#[test]
fn s8b_a_newer_history_header_does_not_open_the_whole_project() {
    let (_tmp, dir) = saved("s8b-a", &[0.0], 0);
    set_history_header_version(&dir, 2);
    assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));
}

#[test]
fn s8b_a_history_header_version_0_opens_without_the_history() {
    let (_tmp, dir) = saved("s8b-b", &[0.0, 1.0, 2.0, 3.0], 3);
    set_history_header_version(&dir, 0);
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 3.0);
    assert_eq!(opened.history, None, "{HISTORY_CORRUPT}");
}

#[test]
fn s8b_a_history_header_version_1_is_the_boundary_that_still_reads() {
    let (_tmp, dir) = saved("s8b-1", &[0.0, 3.0], 1);
    assert_eq!(open_ok(&dir).history, Some(history_of(&[0.0, 3.0], 1)));
}

static PROJECT_MIGRATION_CALLS: AtomicUsize = AtomicUsize::new(0);
static HISTORY_MIGRATION_CALLS: AtomicUsize = AtomicUsize::new(0);

fn count_project_migration(value: Value) -> Value {
    PROJECT_MIGRATION_CALLS.fetch_add(1, Ordering::SeqCst);
    value
}

fn count_history_migration(value: Value) -> Value {
    HISTORY_MIGRATION_CALLS.fetch_add(1, Ordering::SeqCst);
    value
}

#[test]
fn s8b_each_migration_list_is_applied_once_to_a_version_1_project() {
    let (_tmp, dir) = saved("s8b-c", &[0.0, 1.0, 2.0, 3.0], 3);
    let migrations = Migrations {
        project: vec![count_project_migration],
        history: vec![count_history_migration],
    };
    let result = read_project(&dir, &RealFileOps, &migrations);
    assert!(result.is_ok(), "{result:?}");
    let opened = result.unwrap();
    assert_eq!(PROJECT_MIGRATION_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(HISTORY_MIGRATION_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(volume_of(&opened), 3.0);
    assert_eq!(
        opened.history,
        Some(history_of(&[0.0, 1.0, 2.0, 3.0], 3)),
        "Undo できる回数は保存時と同じ 3 回"
    );
}

fn halve_volumes_in_history(mut value: Value) -> Value {
    for track in value["tracks"]
        .as_object_mut()
        .expect("オブジェクト")
        .values_mut()
    {
        let volume = track["volume_db"].as_f64().expect("数");
        track["volume_db"] = json!(volume / 2.0);
    }
    value
}

fn halve_volumes_in_project(mut value: Value) -> Value {
    let volume = value["document"]["tracks"][0]["volume_db"]
        .as_f64()
        .expect("数");
    value["document"]["tracks"][0]["volume_db"] = json!(volume / 2.0);
    value
}

#[test]
fn s8b_the_migrated_json_is_what_gets_read() {
    let (_tmp, dir) = saved("s8b-migrated", &[0.0, 2.0, 4.0], 2);
    let migrations = Migrations {
        project: vec![halve_volumes_in_project],
        history: vec![halve_volumes_in_history],
    };
    let result = read_project(&dir, &RealFileOps, &migrations);
    assert!(result.is_ok(), "{result:?}");
    let opened = result.unwrap();
    assert_eq!(volume_of(&opened), 2.0);
    assert_eq!(opened.history, Some(history_of(&[0.0, 1.0, 2.0], 2)));
}

#[test]
fn s8b_a_history_header_version_that_differs_from_the_project_json_one_is_not_read() {
    // project.json は現在の版 2 だが、history.bin のヘッダーは 1 (移行前の版と違う)
    let (_tmp, dir) = saved("s8b-differs", &[0.0, 3.0], 1);
    edit_json(&dir, "project.json", |v| v["schema_version"] = json!(2));
    let migrations = Migrations {
        project: vec![add_x],
        history: vec![add_x],
    };
    let result = read_project(&dir, &RealFileOps, &migrations);
    assert!(result.is_ok(), "{result:?}");
    let opened = result.unwrap();
    assert_eq!(volume_of(&opened), 3.0);
    assert_eq!(opened.history, None, "{HISTORY_CORRUPT}");
}

// ---- S6b・S50: 開くときの .bak の復元 ----

#[test]
fn s6b_a_only_baks_exist_they_are_renamed_back_and_the_project_opens() {
    let (_tmp, dir) = saved("s6b-a", &[1.0], 0);
    rename(&dir.join("project.json"), &dir.join("project.json.bak"));
    rename(&dir.join("history.bin"), &dir.join("history.bin.bak"));
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 1.0);
    assert_eq!(opened.history, Some(history_of(&[1.0], 0)));
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
}

#[test]
fn s6b_b_a_new_history_bin_is_replaced_by_its_bak_when_project_json_is_missing() {
    let (tmp, dir) = saved("s6b-b", &[1.0], 0);
    // 音量 2.0 の新しい history.bin (戻す途中で落ちた状態)
    let other = tmp.path().join("other.voxproj");
    save_volumes(&other, &[2.0], 0);
    rename(&dir.join("project.json"), &dir.join("project.json.bak"));
    rename(&dir.join("history.bin"), &dir.join("history.bin.bak"));
    write_bytes(
        &dir.join("history.bin"),
        &read_bytes(&other.join("history.bin")),
    );
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 1.0);
    assert_eq!(
        opened.history,
        Some(history_of(&[1.0], 0)),
        "履歴は .bak の内容"
    );
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
}

#[test]
fn s6b_the_restored_project_json_is_the_bak_content_byte_for_byte() {
    let (_tmp, dir, project, history) = saved_volume_one("s6b-bytes");
    rename(&dir.join("project.json"), &dir.join("project.json.bak"));
    rename(&dir.join("history.bin"), &dir.join("history.bin.bak"));
    open_ok(&dir);
    assert_eq!(read_bytes(&dir.join("project.json")), project);
    assert_eq!(read_bytes(&dir.join("history.bin")), history);
}

#[test]
fn bak_files_are_not_used_when_both_files_exist() {
    let (_tmp, dir) = saved("bak-unused", &[1.0], 0);
    write_bytes(&dir.join("project.json.bak"), b"stale");
    write_bytes(&dir.join("history.bin.bak"), b"stale");
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 1.0);
    assert_eq!(opened.history, Some(history_of(&[1.0], 0)));
    assert_eq!(read_bytes(&dir.join("project.json.bak")), b"stale");
    assert_eq!(read_bytes(&dir.join("history.bin.bak")), b"stale");
}

#[test]
fn a_missing_history_bin_without_a_bak_opens_without_the_history() {
    let (_tmp, dir) = saved("no-history", &[1.0], 0);
    let removed = std::fs::remove_file(dir.join("history.bin"));
    assert!(removed.is_ok(), "history.bin を消せる: {removed:?}");
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 1.0);
    assert_eq!(opened.history, None);
}

#[test]
fn s50_a_missing_history_bin_is_restored_from_its_bak_and_project_json_bak_is_left_alone() {
    let (_tmp, dir) = after_failed_bak_removal("s50");
    let project = read_bytes(&dir.join("project.json"));
    let stale_project_bak = read_bytes(&dir.join("project.json.bak"));
    rename(&dir.join("history.bin"), &dir.join("history.bin.bak"));
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 2.0);
    assert_eq!(
        read_bytes(&dir.join("project.json")),
        project,
        "project.json.bak で上書きしない"
    );
    assert!(dir.join("history.bin").is_file(), "history.bin.bak を戻す");
    assert_eq!(
        read_bytes(&dir.join("project.json.bak")),
        stale_project_bak,
        "project.json.bak はそのまま残す"
    );
    assert_eq!(opened.history, Some(history_of(&[2.0], 0)));
}

// ---- S9・S13・S48・S53: 開けないものと履歴だけ読めないもの ----

#[test]
fn s9_a_folder_without_project_json_cannot_be_opened() {
    let tmp = TempDir::new("s9");
    let dir = tmp.path().join("empty.voxproj");
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
    // フォルダ自体がない場合も同じ
    assert_eq!(
        open(&tmp.path().join("missing.voxproj")).err(),
        Some(OpenError::CannotOpen)
    );
}

#[test]
fn s9_a_project_json_that_is_not_json_cannot_be_opened() {
    for text in [
        &b"broken"[..],
        b"",
        b"[1, 2]",
        b"\"text\"",
        b"{\"schema_version\": 1",
    ] {
        let (_tmp, dir) = saved("s9-garbage", &[0.0], 0);
        write_bytes(&dir.join("project.json"), text);
        assert_eq!(
            open(&dir).err(),
            Some(OpenError::CannotOpen),
            "{:?}",
            String::from_utf8_lossy(text)
        );
    }
}

#[test]
fn s13_a_broken_history_bin_opens_without_the_history() {
    let (_tmp, dir) = saved("s13", &[0.0, 1.0, 2.0, 3.0], 3);
    write_bytes(&dir.join("history.bin"), b"broken");
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 3.0);
    assert_eq!(opened.history, None);
}

#[test]
fn s13_other_broken_shapes_of_history_bin_open_without_the_history() {
    let magic_only = b"VOXHIST1".to_vec();
    let mut truncated_json = b"VOXHIST1".to_vec();
    truncated_json.extend_from_slice(&1u32.to_le_bytes());
    truncated_json.extend_from_slice(b"{\"tracks\":");
    let mut wrong_magic = b"VOXHIST2".to_vec();
    wrong_magic.extend_from_slice(&1u32.to_le_bytes());
    wrong_magic.extend_from_slice(b"{}");
    for (label, bytes) in [
        ("empty", Vec::new()),
        ("magic only", magic_only),
        ("11 bytes", b"VOXHIST1\x01\x00\x00".to_vec()),
        ("truncated json", truncated_json),
        ("wrong magic", wrong_magic),
    ] {
        let (_tmp, dir) = saved("s13-shapes", &[0.0, 3.0], 1);
        write_bytes(&dir.join("history.bin"), &bytes);
        let opened = open_ok(&dir);
        assert_eq!(opened.history, None, "{label}");
        assert_eq!(volume_of(&opened), 3.0, "{label}");
    }
}

#[test]
fn s48_a_number_out_of_range_in_an_unreferenced_history_track_drops_only_the_history() {
    let (_tmp, dir) = saved("s48", &[0.0, 1.0, 2.0, 3.0], 3);
    let path = dir.join("history.bin");
    let mut bytes = read_bytes(&path);
    let body = String::from_utf8(bytes[12..].to_vec()).unwrap();
    assert!(body.contains("\"volume_db\":1.0"));
    bytes.truncate(12);
    bytes.extend_from_slice(
        body.replacen("\"volume_db\":1.0", "\"volume_db\":1e999", 1)
            .as_bytes(),
    );
    write_bytes(&path, &bytes);
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 3.0);
    assert_eq!(opened.history, None);
}

#[test]
fn s53_an_io_error_reading_project_json_cannot_be_opened() {
    let (_tmp, dir) = saved("s53", &[0.0], 0);
    let fs = FaultyFs::open_read_denied("project.json");
    let result = read_project(&dir, &fs, &Migrations::default());
    assert_eq!(result.err(), Some(OpenError::CannotOpen));
}

#[test]
fn an_io_error_reading_history_bin_opens_without_the_history() {
    let (_tmp, dir) = saved("history-io", &[0.0, 3.0], 1);
    let fs = FaultyFs::open_read_denied("history.bin");
    let result = read_project(&dir, &fs, &Migrations::default());
    assert!(result.is_ok(), "{result:?}");
    let opened = result.unwrap();
    assert_eq!(volume_of(&opened), 3.0);
    assert_eq!(opened.history, None);
}

// ---- S28: 範囲の端への切り詰めと数として読めない値 ----

#[test]
fn s28_a_values_out_of_range_are_clamped_and_the_changed_document_drops_the_history() {
    let (_tmp, dir) = saved("s28-a", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["document"]["tracks"][0]["volume_db"] = json!(100.0);
        v["document"]["tracks"][0]["pan"] = json!(-3.0);
        v["view"]["pixels_per_second"] = json!(0.1);
        v["view"]["track_list_width"] = json!(1000.0);
    });
    let opened = open_ok(&dir);
    let t = &opened.project.document.tracks()[0];
    assert_eq!(t.volume_db, 6.0);
    assert_eq!(t.pan, -1.0);
    assert_eq!(opened.project.view.pixels_per_second, 0.5);
    assert_eq!(opened.project.view.track_list_width, 480.0);
    // project.json だけを書き換えたため versions[current] と document が違う
    assert_eq!(opened.history, None);
}

#[test]
fn s28_b_a_number_out_of_the_f64_range_cannot_be_opened() {
    let (_tmp, dir) = saved("s28-b", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"volume_db\": 0.0",
        "\"volume_db\": 1e999",
    );
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

fn view_after_editing(label: &str, key: &str, value: f64) -> ViewSettings {
    let (_tmp, dir) = saved(label, &[0.0], 0);
    edit_json(&dir, "project.json", |v| v["view"][key] = json!(value));
    open_ok(&dir).project.view
}

#[test]
fn s28_c_the_view_values_are_clamped_at_both_edges() {
    for (input, expected) in [
        (199.0, 200.0),
        (200.0, 200.0),
        (480.0, 480.0),
        (481.0, 480.0),
    ] {
        let view = view_after_editing("s28-c-inspector", "inspector_width", input);
        assert_eq!(view.inspector_width, expected, "inspector_width {input}");
    }
    for (input, expected) in [(-0.5, 0.0), (0.0, 0.0), (36000.0, 36000.0)] {
        let view = view_after_editing("s28-c-start", "view_start", input);
        assert_eq!(view.view_start, Seconds(expected), "view_start {input}");
    }
    for (input, expected) in [
        (65536.0, 65536.0),
        (65537.0, 65536.0),
        (0.5, 0.5),
        (0.49, 0.5),
    ] {
        let view = view_after_editing("s28-c-zoom", "pixels_per_second", input);
        assert_eq!(
            view.pixels_per_second, expected,
            "pixels_per_second {input}"
        );
    }
    for (input, expected) in [
        (119.0, 120.0),
        (120.0, 120.0),
        (480.0, 480.0),
        (481.0, 480.0),
    ] {
        let view = view_after_editing("s28-c-list", "track_list_width", input);
        assert_eq!(view.track_list_width, expected, "track_list_width {input}");
    }
}

#[test]
fn s28_c_a_view_value_that_is_not_a_number_cannot_be_opened() {
    for key in [
        "pixels_per_second",
        "view_start",
        "track_list_width",
        "inspector_width",
    ] {
        let (_tmp, dir) = saved("s28-view-type", &[0.0], 0);
        edit_json(&dir, "project.json", |v| v["view"][key] = json!("100"));
        assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{key}");
    }
}

// ---- S28b: トラックの値の端 ----

/// `project.json` を `edit` で書き換え、`history.bin` を書き換えた後の `document` だけを持つ 1 つの版で書き直して開く。
fn open_after_editing(
    label: &str,
    edit: impl FnOnce(&mut Value),
) -> Result<OpenedProject, OpenError> {
    let (_tmp, dir) = saved(label, &[0.0], 0);
    edit_json(&dir, "project.json", edit);
    rebuild_history_from_project(&dir);
    open(&dir)
}

fn open_after_editing_track(
    label: &str,
    key: &str,
    value: Value,
) -> Result<OpenedProject, OpenError> {
    open_after_editing(label, |v| v["document"]["tracks"][0][key] = value)
}

fn first_track(opened: &OpenedProject) -> Track {
    assert_eq!(opened.project.document.tracks().len(), 1);
    (*opened.project.document.tracks()[0]).clone()
}

#[test]
fn s28b_volume_is_clamped_to_minus_60_through_6() {
    let cases = [
        (-60.0, -60.0),
        (6.0, 6.0),
        (5.9, 5.9),
        (6.1, 6.0),
        (-60.1, -60.0),
    ];
    for (input, expected) in cases {
        let result = open_after_editing_track("s28b-volume", "volume_db", json!(input));
        assert!(result.is_ok(), "{input}: {result:?}");
        let opened = result.unwrap();
        assert_eq!(first_track(&opened).volume_db, expected, "音量 {input}");
        assert!(
            opened.history.is_some(),
            "切り詰め後は document と同じ: {input}"
        );
    }
}

#[test]
fn s28b_pan_is_clamped_to_minus_1_through_1() {
    let cases = [
        (-1.0, -1.0),
        (1.0, 1.0),
        (0.99, 0.99),
        (1.01, 1.0),
        (-1.01, -1.0),
    ];
    for (input, expected) in cases {
        let result = open_after_editing_track("s28b-pan", "pan", json!(input));
        assert!(result.is_ok(), "{input}: {result:?}");
        let opened = result.unwrap();
        assert_eq!(first_track(&opened).pan, expected, "パン {input}");
        assert!(opened.history.is_some(), "{input}");
    }
}

#[test]
fn s28b_fade_in_is_clamped_to_zero_through_the_source_frames() {
    let cases: [(i64, u64); 4] = [(48000, 48000), (48001, 48000), (0, 0), (-1, 0)];
    for (input, expected) in cases {
        let result = open_after_editing_track("s28b-fade-in", "fade_in", json!(input));
        assert!(result.is_ok(), "{input}: {result:?}");
        let opened = result.unwrap();
        assert_eq!(
            first_track(&opened).fade_in.0,
            expected,
            "フェードイン {input}"
        );
        assert!(opened.history.is_some(), "{input}");
    }
}

#[test]
fn s28b_fade_out_is_clamped_to_zero_through_the_source_frames() {
    let cases: [(i64, u64); 5] = [
        (47999, 47999),
        (48000, 48000),
        (48001, 48000),
        (0, 0),
        (-1, 0),
    ];
    for (input, expected) in cases {
        let result = open_after_editing_track("s28b-fade-out", "fade_out", json!(input));
        assert!(result.is_ok(), "{input}: {result:?}");
        let opened = result.unwrap();
        assert_eq!(
            first_track(&opened).fade_out.0,
            expected,
            "フェードアウト {input}"
        );
        assert!(opened.history.is_some(), "{input}");
    }
}

#[test]
fn s28b_offset_is_clamped_to_3600_seconds_of_the_source_rate() {
    let cases: [(i64, i64); 4] = [
        (172_800_000, 172_800_000),
        (172_800_001, 172_800_000),
        (-172_800_000, -172_800_000),
        (-172_800_001, -172_800_000),
    ];
    for (input, expected) in cases {
        let result = open_after_editing_track("s28b-offset", "offset", json!(input));
        assert!(result.is_ok(), "{input}: {result:?}");
        let opened = result.unwrap();
        assert_eq!(
            first_track(&opened).offset.0,
            expected,
            "開始位置補正 {input}"
        );
        assert!(opened.history.is_some(), "{input}");
    }
}

#[test]
fn s28b_the_offset_and_fade_limits_follow_the_track_source_not_a_fixed_rate() {
    let (_tmp, dir) = saved("s28b-source-rate", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["sources"][0]["sample_rate"] = json!(8000);
        v["sources"][0]["frames"] = json!(10);
        v["document"]["tracks"][0]["offset"] = json!(28_800_001);
        v["document"]["tracks"][0]["fade_in"] = json!(11);
        v["document"]["tracks"][0]["fade_out"] = json!(10);
    });
    let t = first_track(&open_ok(&dir));
    assert_eq!(t.offset.0, 28_800_000);
    assert_eq!(t.fade_in.0, 10);
    assert_eq!(t.fade_out.0, 10);
}

// ---- S28c: 不正な値の組み合わせ ----

fn assert_cannot_open(label: &str, edit: impl FnOnce(&mut Value)) {
    let (_tmp, dir) = saved("s28c-cannot", &[0.0], 0);
    edit_json(&dir, "project.json", edit);
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
}

#[test]
fn s28c_a_to_g_invalid_project_json_values_cannot_be_opened() {
    assert_cannot_open("(a) 空の name", |v| {
        v["document"]["tracks"][0]["name"] = json!("")
    });
    assert_cannot_open("(b) role", |v| {
        v["document"]["tracks"][0]["role"] = json!("Lead")
    });
    assert_cannot_open("(c) fade_in 1.5", |v| {
        v["document"]["tracks"][0]["fade_in"] = json!(1.5)
    });
    assert_cannot_open("(d) offset 1.0", |v| {
        v["document"]["tracks"][0]["offset"] = json!(1.0)
    });
    assert_cannot_open("(e) schema_version 1.0", |v| {
        v["schema_version"] = json!(1.0)
    });
    assert_cannot_open("(f) 同じ id のトラック", |v| {
        let first = v["document"]["tracks"][0].clone();
        v["document"]["tracks"].as_array_mut().unwrap().push(first);
        v["document"]["next_track_id"] = json!(3);
    });
    assert_cannot_open("(g) next_track_id が既存の id 以下", |v| {
        v["document"]["next_track_id"] = json!(1);
    });
}

#[test]
fn s28c_d_a_decimal_looking_offset_and_the_exponent_form_cannot_be_opened() {
    let cases = [
        ("\"offset\": 0", "\"offset\": 0.0"),
        ("\"offset\": 0", "\"offset\": 1e2"),
        ("\"fade_in\": 0", "\"fade_in\": 1e2"),
        ("\"fade_out\": 0", "\"fade_out\": 2.5"),
        ("\"id\": 1", "\"id\": 1.0"),
        ("\"next_track_id\": 2", "\"next_track_id\": 2.0"),
        ("\"next_track_id\": 2", "\"next_track_id\": 2e0"),
    ];
    for (from, to) in cases {
        let (_tmp, dir) = saved("s28c-t", &[0.0], 0);
        replace_in_file(&dir.join("project.json"), from, to);
        assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{to}");
    }
}

#[test]
fn s28c_h_i_s_a_history_that_does_not_fit_opens_without_the_history() {
    // (h) current が versions の数と同じ
    let (_tmp, dir) = saved("s28c-h", &[0.0], 0);
    edit_history_json(&dir, |h| h["current"] = json!(1));
    let opened = open_ok(&dir);
    assert_eq!((volume_of(&opened), opened.history), (0.0, None), "(h)");

    // (i) tracks にないハッシュを指す
    let (_tmp, dir) = saved("s28c-i", &[0.0], 0);
    edit_history_json(&dir, |h| {
        h["versions"][0]["tracks"]
            .as_array_mut()
            .unwrap()
            .push(json!(HASH_ZERO));
    });
    assert_eq!(open_ok(&dir).history, None, "(i)");

    // (s) current が -1
    let (_tmp, dir) = saved("s28c-s", &[0.0], 0);
    edit_history_json(&dir, |h| h["current"] = json!(-1));
    assert_eq!(open_ok(&dir).history, None, "(s)");
}

#[test]
fn s28c_h_the_last_valid_current_still_reads() {
    let (_tmp, dir) = saved("s28c-h-edge", &[0.0, 3.0], 1);
    edit_history_json(&dir, |h| h["current"] = json!(1));
    assert!(open_ok(&dir).history.is_some());
    edit_history_json(&dir, |h| h["current"] = json!(0));
    assert_eq!(
        open_ok(&dir).history,
        None,
        "versions[current] が document と違う"
    );
}

#[test]
fn s28c_j_an_invalid_project_json_wins_over_a_newer_history_header() {
    let (_tmp, dir) = saved("s28c-j", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["document"]["tracks"][0]["name"] = json!("")
    });
    set_history_header_version(&dir, 2);
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

/// トラックのない、`next_track_id` が 1 のドキュメントを保存する。
fn saved_empty(label: &str) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("empty.voxproj");
    let project = ProjectData {
        sources: Vec::new(),
        document: Document::new(),
        view: ViewSettings::default(),
    };
    let history = HistoryData {
        versions: vec![Document::new()],
        current: 0,
    };
    assert_eq!(
        write_project_v1(&dir, &project, &history, &RealFileOps),
        Ok(())
    );
    (tmp, dir)
}

#[test]
fn s28c_k_l_the_next_track_id_of_an_empty_document_must_be_1_or_more() {
    let (_tmp, dir) = saved_empty("s28c-k");
    assert_eq!(
        read_json(&dir, "project.json")["document"]["tracks"],
        json!([])
    );
    assert_eq!(
        read_json(&dir, "project.json")["document"]["next_track_id"],
        json!(1)
    );
    // (l) 1 のまま: 開ける
    let opened = open_ok(&dir);
    assert_eq!(opened.project.document.tracks().len(), 0);
    assert_eq!(opened.project.document.next_track_id(), TrackId(1));
    assert_eq!(
        opened.history,
        Some(HistoryData {
            versions: vec![Document::new()],
            current: 0
        })
    );
    // (k) 0: 開けない
    edit_json(&dir, "project.json", |v| {
        v["document"]["next_track_id"] = json!(0)
    });
    edit_history_json(&dir, |h| h["versions"][0]["next_track_id"] = json!(0));
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

#[test]
fn s28c_m_a_history_version_whose_next_track_id_is_not_above_its_ids_drops_the_history() {
    let (_tmp, dir) = saved("s28c-m", &[0.0], 0);
    edit_history_json(&dir, |h| h["versions"][0]["next_track_id"] = json!(1));
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 0.0);
    assert_eq!(opened.history, None);
}

#[test]
fn s28c_n_to_q_t_wrong_types_and_duplicates_cannot_be_opened() {
    assert_cannot_open("(n) mute が文字列", |v| {
        v["document"]["tracks"][0]["mute"] = json!("yes")
    });
    assert_cannot_open("(o) name が数", |v| {
        v["document"]["tracks"][0]["name"] = json!(1)
    });
    assert_cannot_open("(p) tracks がオブジェクト", |v| {
        v["document"]["tracks"] = json!({})
    });
    assert_cannot_open("(q) sources に同じ項目が 2 つ", |v| {
        let first = v["sources"][0].clone();
        v["sources"].as_array_mut().unwrap().push(first);
    });
    assert_cannot_open("solo が数", |v| {
        v["document"]["tracks"][0]["solo"] = json!(0)
    });
    assert_cannot_open("visible がない", |v| {
        v["document"]["tracks"][0]
            .as_object_mut()
            .unwrap()
            .remove("visible");
    });
    assert_cannot_open("volume_db が文字列", |v| {
        v["document"]["tracks"][0]["volume_db"] = json!("0.0");
    });
    assert_cannot_open("source が数", |v| {
        v["document"]["tracks"][0]["source"] = json!(1)
    });
    assert_cannot_open("path が数", |v| v["sources"][0]["path"] = json!(1));
    assert_cannot_open("sources がオブジェクト", |v| {
        v["sources"] = json!({})
    });
    assert_cannot_open("document が配列", |v| v["document"] = json!([]));
    assert_cannot_open("view がない", |v| {
        v.as_object_mut().unwrap().remove("view");
    });
    assert_cannot_open("panels の値が数", |v| {
        v["view"]["panels"]["toolbar"] = json!(1)
    });
    assert_cannot_open("panels がない", |v| {
        v["view"].as_object_mut().unwrap().remove("panels");
    });
    assert_cannot_open("トラックがオブジェクトでない", |v| {
        v["document"]["tracks"][0] = json!(1)
    });
    assert_cannot_open("document がない", |v| {
        v.as_object_mut().unwrap().remove("document");
    });
    assert_cannot_open("トラックの id が文字列", |v| {
        v["document"]["tracks"][0]["id"] = json!("1");
    });
}

#[test]
fn s28c_t_a_track_that_references_a_source_not_in_sources_cannot_be_opened() {
    assert_cannot_open("source が sources にない", |v| {
        v["document"]["tracks"][0]["source"] = json!(HASH_BB);
    });
}

#[test]
fn s28c_r_unknown_keys_are_ignored_at_every_level() {
    let (_tmp, dir) = saved("s28c-r", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["extra"] = json!(1);
        v["document"]["extra"] = json!(1);
        v["document"]["tracks"][0]["extra"] = json!(1);
        v["sources"][0]["extra"] = json!(1);
        v["view"]["extra"] = json!(1);
        v["view"]["panels"]["extra"] = json!(1);
    });
    let opened = open_ok(&dir);
    assert_eq!(opened.project.document, doc(0.0));
    assert_eq!(
        opened.history,
        Some(history_of(&[0.0], 0)),
        "未知のキーは document の一致に影響しない"
    );
}

#[test]
fn s28c_r_unknown_keys_in_history_bin_are_ignored_too() {
    let (_tmp, dir) = saved("s28c-r-history", &[0.0], 0);
    edit_history_json(&dir, |h| {
        h["extra"] = json!(1);
        h["versions"][0]["extra"] = json!(1);
        let tracks = h["tracks"].as_object_mut().unwrap();
        for track in tracks.values_mut() {
            track["extra"] = json!(1);
        }
    });
    assert_eq!(open_ok(&dir).history, Some(history_of(&[0.0], 0)));
}

#[test]
fn s28c_the_values_of_a_project_json_hand_written_as_integers_are_accepted_as_numbers() {
    // volume_db や view の値が整数の形 (0、100) でも数として読める
    let (_tmp, dir) = saved("s28c-int-as-number", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"volume_db\": 0.0",
        "\"volume_db\": 0",
    );
    replace_in_file(
        &dir.join("project.json"),
        "\"pixels_per_second\": 100.0",
        "\"pixels_per_second\": 100",
    );
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 0.0);
    assert_eq!(opened.project.view.pixels_per_second, 100.0);
}

// ---- S28d: ソースと識別子の端 ----

#[test]
fn s28d_a_sample_rate_is_accepted_from_8000_to_384000() {
    for (input, ok) in [(7999, false), (8000, true), (384000, true), (384001, false)] {
        let result = open_after_editing("s28d-rate", |v| {
            v["sources"][0]["sample_rate"] = json!(input)
        });
        assert_eq!(result.is_ok(), ok, "sample_rate {input}: {result:?}");
        if !ok {
            assert_eq!(result.err(), Some(OpenError::CannotOpen));
        }
    }
}

#[test]
fn s28d_a_sample_rate_that_is_not_an_integer_cannot_be_opened() {
    for text in ["48000.0", "4.8e4", "\"48000\"", "-48000"] {
        let (_tmp, dir) = saved("s28d-rate-type", &[0.0], 0);
        replace_in_file(
            &dir.join("project.json"),
            "\"sample_rate\": 48000",
            &format!("\"sample_rate\": {text}"),
        );
        assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{text}");
    }
}

#[test]
fn s28d_b_channels_are_accepted_for_1_and_2_only() {
    for (input, ok) in [(0, false), (1, true), (2, true), (3, false)] {
        let result = open_after_editing("s28d-channels", |v| {
            v["sources"][0]["channels"] = json!(input)
        });
        assert_eq!(result.is_ok(), ok, "channels {input}: {result:?}");
    }
}

#[test]
fn s28d_c_frames_must_be_1_or_more() {
    for (input, ok) in [(0, false), (1, true)] {
        let result =
            open_after_editing("s28d-frames", |v| v["sources"][0]["frames"] = json!(input));
        assert_eq!(result.is_ok(), ok, "frames {input}: {result:?}");
    }
}

#[test]
fn s28d_d_a_track_id_must_be_1_or_more() {
    let result = open_after_editing("s28d-id-0", |v| v["document"]["tracks"][0]["id"] = json!(0));
    assert_eq!(
        result.err(),
        Some(OpenError::CannotOpen),
        "id 0 (next_track_id は 2 のまま)"
    );
    let result = open_after_editing("s28d-id-1", |v| v["document"]["tracks"][0]["id"] = json!(1));
    assert!(result.is_ok(), "{result:?}");
    let result = open_after_editing("s28d-id-neg", |v| {
        v["document"]["tracks"][0]["id"] = json!(-1)
    });
    assert_eq!(result.err(), Some(OpenError::CannotOpen));
}

#[test]
fn s28d_e_a_hash_must_be_64_lowercase_hex_digits() {
    let upper = HASH_AA.to_uppercase();
    let short = &HASH_AA[..63];
    for (label, hash) in [("大文字", upper.as_str()), ("63 桁", short)] {
        let result = open_after_editing("s28d-hash", |v| {
            v["sources"][0]["hash"] = json!(hash);
            v["document"]["tracks"][0]["source"] = json!(hash);
        });
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
    }
}

#[test]
fn s28d_e_a_hash_with_a_non_hex_letter_or_65_digits_cannot_be_opened() {
    let non_hex = format!("{}g", &HASH_AA[..63]);
    let long = format!("{HASH_AA}a");
    for (label, hash) in [("16 進数でない文字", non_hex), ("65 桁", long)] {
        let result = open_after_editing("s28d-hash-2", |v| {
            v["sources"][0]["hash"] = json!(hash.clone());
            v["document"]["tracks"][0]["source"] = json!(hash.clone());
        });
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
    }
}

#[test]
fn s28d_f_an_offset_at_the_i64_edges_is_read_and_clamped_or_rejected() {
    let (_tmp, dir) = saved("s28d-f-max", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"offset\": 0",
        "\"offset\": 9223372036854775807",
    );
    assert_eq!(first_track(&open_ok(&dir)).offset.0, 172_800_000);

    let (_tmp, dir) = saved("s28d-f-over", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"offset\": 0",
        "\"offset\": 9223372036854775808",
    );
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

#[test]
fn s28d_g_an_offset_below_the_i64_minimum_is_rejected_and_the_minimum_is_clamped() {
    let (_tmp, dir) = saved("s28d-g-min", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"offset\": 0",
        "\"offset\": -9223372036854775808",
    );
    assert_eq!(first_track(&open_ok(&dir)).offset.0, -172_800_000);

    let (_tmp, dir) = saved("s28d-g-under", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"offset\": 0",
        "\"offset\": -9223372036854775809",
    );
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

#[test]
fn the_source_values_of_project_json_are_returned_as_written() {
    let tmp = TempDir::new("sources-as-written");
    let dir = tmp.path().join("two.voxproj");
    let project = ProjectData {
        sources: vec![source_bb(), source_aa()],
        document: doc(0.0),
        view: ViewSettings::default(),
    };
    assert_eq!(
        write_project_v1(&dir, &project, &history_of(&[0.0], 0), &RealFileOps),
        Ok(())
    );
    assert_eq!(
        open_ok(&dir).project.sources,
        vec![source_bb(), source_aa()]
    );
}

#[test]
fn a_source_not_used_by_the_current_document_is_kept() {
    let tmp = TempDir::new("unused-source");
    let dir = tmp.path().join("unused.voxproj");
    // 履歴の古い版だけが bb を参照する
    let old = Document::from_parts(vec![Arc::new(track(1, 0xbb, "old", 0.0))], TrackId(2));
    let history = HistoryData {
        versions: vec![old, doc(0.0)],
        current: 1,
    };
    let project = ProjectData {
        sources: vec![source_aa(), source_bb()],
        document: doc(0.0),
        view: ViewSettings::default(),
    };
    assert_eq!(
        write_project_v1(&dir, &project, &history, &RealFileOps),
        Ok(())
    );
    let opened = open_ok(&dir);
    assert_eq!(opened.project.sources.len(), 2);
    assert_eq!(opened.history, Some(history));
}

#[test]
fn a_history_track_with_a_source_missing_from_sources_drops_the_history() {
    let (_tmp, dir) = saved("history-unknown-source", &[0.0, 1.0], 1);
    edit_history_json(&dir, |h| {
        for track in h["tracks"].as_object_mut().unwrap().values_mut() {
            if track["volume_db"] == json!(0.0) {
                track["source"] = json!(HASH_BB);
            }
        }
    });
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 1.0);
    assert_eq!(opened.history, None);
}

#[test]
fn history_values_out_of_range_are_clamped_before_comparing_with_the_document() {
    // project.json と history.bin のどちらも範囲の外の値のとき、切り詰めた後に同じなら履歴を読める
    let (_tmp, dir) = saved("clamp-both", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["document"]["tracks"][0]["volume_db"] = json!(100.0)
    });
    edit_history_json(&dir, |h| {
        for track in h["tracks"].as_object_mut().unwrap().values_mut() {
            track["volume_db"] = json!(7.5);
        }
    });
    let opened = open_ok(&dir);
    assert_eq!(volume_of(&opened), 6.0);
    assert_eq!(opened.history, Some(history_of(&[6.0], 0)));
}

#[test]
fn opening_does_not_write_anything_when_the_files_are_consistent() {
    let (_tmp, dir, project, history) = saved_volume_one("open-readonly");
    open_ok(&dir);
    assert_previous_save_untouched(&dir, &project, &history);
}

#[test]
fn serialized_bytes_are_exactly_the_bytes_that_write_project_puts_in_the_files() {
    let (_tmp, dir) = saved("serialize-shared", &[0.0, 1.0], 1);

    let project_bytes = serialize_project(&project_with(doc(1.0)), 1).expect("直列化できる");
    let history_bytes = serialize_history(&history_of(&[0.0, 1.0], 1), 1).expect("直列化できる");

    assert_eq!(
        project_bytes,
        std::fs::read(dir.join("project.json")).unwrap()
    );
    assert_eq!(
        history_bytes,
        std::fs::read(dir.join("history.bin")).unwrap()
    );
}

// ---- P2: 書く版は引数で決まる ----

#[test]
fn p2_the_schema_version_argument_is_written_to_project_json_and_the_history_header() {
    let project_bytes = serialize_project(&project_with(doc(1.0)), 3).expect("直列化できる");
    let history_bytes = serialize_history(&history_of(&[0.0, 1.0], 1), 3).expect("直列化できる");

    assert_eq!(parse_json(&project_bytes)["schema_version"], 3);
    assert_eq!(
        history_bytes[..12],
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 3, 0, 0, 0]
    );
}

#[test]
fn p2_write_project_writes_the_given_version_to_both_files() {
    let tmp = TempDir::new("p2-write");
    let dir = tmp.path().join("song.voxproj");

    let result = write_project(
        &dir,
        &project_with(doc(1.0)),
        &history_of(&[0.0, 1.0], 1),
        &RealFileOps,
        3,
    );

    assert_eq!(result, Ok(()));
    assert_eq!(read_json(&dir, "project.json")["schema_version"], 3);
    assert_eq!(
        history_header(&dir),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 3, 0, 0, 0]
    );
}

// ---- P3: 保存形式 (版 1) のバイト列のゴールデン ----
// 期待値は、f014 の前のコードが出力したバイト列を貼り付けた literal。 型定義を変えても同じバイト列が出ることを確かめる。

/// 版 1 の `history.bin` の先頭 12 バイト。
const GOLDEN_HISTORY_HEADER: [u8; 12] = [
    0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x01, 0x00, 0x00, 0x00,
];

fn golden_project(sources: Vec<Source>, document: Document) -> (ProjectData, HistoryData) {
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    (
        ProjectData {
            sources,
            document,
            view: ViewSettings::default(),
        },
        history,
    )
}

/// トラックなし、既定の表示設定、版 1 つ。
fn golden_empty() -> (ProjectData, HistoryData) {
    golden_project(Vec::new(), Document::new())
}

/// モノラルのソース 1 つ、トラック 1 つ。
fn golden_one_mono_track() -> (ProjectData, HistoryData) {
    golden_project(vec![source_aa()], doc(0.0))
}

/// 版 3 つ (トラック A だけ → A と B → A の音量を変えたものと B)。 現在の版は 1。
fn golden_versions_sharing_a_track() -> (ProjectData, HistoryData) {
    let a = Arc::new(track(1, 0xaa, "a", 0.0));
    let b = Arc::new(track(2, 0xaa, "b", -3.0));
    let changed_a = Arc::new(track(1, 0xaa, "a", 1.5));
    let versions = vec![
        Document::from_parts(vec![a.clone()], TrackId(2)),
        Document::from_parts(vec![a, b.clone()], TrackId(3)),
        Document::from_parts(vec![changed_a, b], TrackId(3)),
    ];
    let project = ProjectData {
        sources: vec![source_aa()],
        document: versions[1].clone(),
        view: ViewSettings::default(),
    };
    (
        project,
        HistoryData {
            versions,
            current: 1,
        },
    )
}

/// ステレオのソース、負の開始位置補正、0 でないフェード。
fn golden_stereo_track_with_a_negative_offset() -> (ProjectData, HistoryData) {
    let mut stereo = track(1, 0xbb, "karaoke", -12.5);
    stereo.role = TrackRole::Karaoke;
    stereo.pan = 0.25;
    stereo.fade_in = FrameCount(4410);
    stereo.fade_out = FrameCount(8820);
    stereo.mute = true;
    stereo.offset = FrameOffset(-48000);
    golden_project(
        vec![source_bb()],
        Document::from_parts(vec![Arc::new(stereo)], TrackId(2)),
    )
}

/// 範囲の中の 64 bit 浮動小数点数の端の値。
fn golden_extreme_floats() -> (ProjectData, HistoryData) {
    let mut tracks = Vec::new();
    for (index, (volume_db, pan)) in [
        (-60.0, -1.0),
        (6.0, 1.0),
        (0.1 + 0.2, -0.0),
        (-0.0, 1.0 / 3.0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut t = track(index as u64 + 1, 0xaa, "t", volume_db);
        t.pan = pan;
        t.solo = index % 2 == 1;
        t.visible = index != 2;
        tracks.push(Arc::new(t));
    }
    let document = Document::from_parts(tracks, TrackId(5));
    let (mut project, history) = golden_project(vec![source_aa()], document);
    project.view = ViewSettings {
        pixels_per_second: 100.0 / 3.0,
        view_start: Seconds(5e-324),
        panels: PanelVisibility {
            toolbar: false,
            track_list: true,
            inspector: false,
            transport: true,
            status: false,
        },
        track_list_width: 1000.0 / 3.0,
        inspector_width: 200.0 + 1.0 / 3.0,
    };
    (project, history)
}

fn assert_golden(
    (project, history): (ProjectData, HistoryData),
    expected_project: &str,
    expected_history_body: &str,
) {
    let project_bytes = crate::project_format::encode_project(&project, 1).expect("直列化できる");
    assert_eq!(
        String::from_utf8(project_bytes).expect("UTF-8"),
        expected_project
    );
    let history_bytes = crate::project_format::encode_history(&history, 1).expect("直列化できる");
    assert_eq!(history_bytes[..12], GOLDEN_HISTORY_HEADER);
    assert_eq!(
        String::from_utf8(history_bytes[12..].to_vec()).expect("UTF-8"),
        expected_history_body
    );
}

#[test]
fn p3_golden_bytes_of_an_empty_project() {
    assert_golden(golden_empty(), GOLDEN_EMPTY_PROJECT, GOLDEN_EMPTY_HISTORY);
}

#[test]
fn p3_golden_bytes_of_one_mono_track() {
    assert_golden(
        golden_one_mono_track(),
        GOLDEN_ONE_MONO_TRACK_PROJECT,
        GOLDEN_ONE_MONO_TRACK_HISTORY,
    );
}

#[test]
fn p3_golden_bytes_of_versions_sharing_a_track() {
    assert_golden(
        golden_versions_sharing_a_track(),
        GOLDEN_VERSIONS_SHARING_A_TRACK_PROJECT,
        GOLDEN_VERSIONS_SHARING_A_TRACK_HISTORY,
    );
}

#[test]
fn p3_golden_bytes_of_a_stereo_track_with_a_negative_offset() {
    assert_golden(
        golden_stereo_track_with_a_negative_offset(),
        GOLDEN_STEREO_NEGATIVE_OFFSET_PROJECT,
        GOLDEN_STEREO_NEGATIVE_OFFSET_HISTORY,
    );
}

#[test]
fn p3_golden_bytes_of_extreme_floats() {
    assert_golden(
        golden_extreme_floats(),
        GOLDEN_EXTREME_FLOATS_PROJECT,
        GOLDEN_EXTREME_FLOATS_HISTORY,
    );
}

const GOLDEN_EMPTY_PROJECT: &str = r#"{
  "schema_version": 1,
  "sources": [],
  "document": {
    "next_track_id": 1,
    "tracks": []
  },
  "view": {
    "pixels_per_second": 100.0,
    "view_start": 0.0,
    "panels": {
      "toolbar": true,
      "track_list": true,
      "inspector": true,
      "transport": true,
      "status": true
    },
    "track_list_width": 200.0,
    "inspector_width": 280.0
  }
}"#;

const GOLDEN_EMPTY_HISTORY: &str =
    r#"{"tracks":{},"versions":[{"next_track_id":1,"tracks":[]}],"current":0}"#;

const GOLDEN_ONE_MONO_TRACK_PROJECT: &str = r#"{
  "schema_version": 1,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000
    }
  ],
  "document": {
    "next_track_id": 2,
    "tracks": [
      {
        "id": 1,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "vocal",
        "volume_db": 0.0,
        "pan": 0.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": false,
        "visible": true,
        "offset": 0
      }
    ]
  },
  "view": {
    "pixels_per_second": 100.0,
    "view_start": 0.0,
    "panels": {
      "toolbar": true,
      "track_list": true,
      "inspector": true,
      "transport": true,
      "status": true
    },
    "track_list_width": 200.0,
    "inspector_width": 280.0
  }
}"#;

const GOLDEN_ONE_MONO_TRACK_HISTORY: &str = r#"{"tracks":{"d966c7f3531c76aa7b831d5402c8aebddc510a9cbc4d791ddadb552d467afae0":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"vocal","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0}},"versions":[{"next_track_id":2,"tracks":["d966c7f3531c76aa7b831d5402c8aebddc510a9cbc4d791ddadb552d467afae0"]}],"current":0}"#;

const GOLDEN_VERSIONS_SHARING_A_TRACK_PROJECT: &str = r#"{
  "schema_version": 1,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000
    }
  ],
  "document": {
    "next_track_id": 3,
    "tracks": [
      {
        "id": 1,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "a",
        "volume_db": 0.0,
        "pan": 0.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": false,
        "visible": true,
        "offset": 0
      },
      {
        "id": 2,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "b",
        "volume_db": -3.0,
        "pan": 0.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": false,
        "visible": true,
        "offset": 0
      }
    ]
  },
  "view": {
    "pixels_per_second": 100.0,
    "view_start": 0.0,
    "panels": {
      "toolbar": true,
      "track_list": true,
      "inspector": true,
      "transport": true,
      "status": true
    },
    "track_list_width": 200.0,
    "inspector_width": 280.0
  }
}"#;

const GOLDEN_VERSIONS_SHARING_A_TRACK_HISTORY: &str = r#"{"tracks":{"17e380918127e0548cec3ed5949eadc87030c724ab1eca584f2ae3b0c694388e":{"id":2,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"b","volume_db":-3.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0},"62b8e1b69975d0568c9050cd7fa979a188750e2beb2c8d08494e9cc609fd4988":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"a","volume_db":1.5,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0},"96d40f9fa3c6e0c5845e41a430960cd953ea71123b59c2db195ff96aea30c06e":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"a","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0}},"versions":[{"next_track_id":2,"tracks":["96d40f9fa3c6e0c5845e41a430960cd953ea71123b59c2db195ff96aea30c06e"]},{"next_track_id":3,"tracks":["96d40f9fa3c6e0c5845e41a430960cd953ea71123b59c2db195ff96aea30c06e","17e380918127e0548cec3ed5949eadc87030c724ab1eca584f2ae3b0c694388e"]},{"next_track_id":3,"tracks":["62b8e1b69975d0568c9050cd7fa979a188750e2beb2c8d08494e9cc609fd4988","17e380918127e0548cec3ed5949eadc87030c724ab1eca584f2ae3b0c694388e"]}],"current":1}"#;

const GOLDEN_STEREO_NEGATIVE_OFFSET_PROJECT: &str = r#"{
  "schema_version": 1,
  "sources": [
    {
      "hash": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "path": "C:\\audio\\karaoke.wav",
      "sample_rate": 44100,
      "channels": 2,
      "frames": 441000
    }
  ],
  "document": {
    "next_track_id": 2,
    "tracks": [
      {
        "id": 1,
        "role": "Karaoke",
        "source": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "name": "karaoke",
        "volume_db": -12.5,
        "pan": 0.25,
        "fade_in": 4410,
        "fade_out": 8820,
        "mute": true,
        "solo": false,
        "visible": true,
        "offset": -48000
      }
    ]
  },
  "view": {
    "pixels_per_second": 100.0,
    "view_start": 0.0,
    "panels": {
      "toolbar": true,
      "track_list": true,
      "inspector": true,
      "transport": true,
      "status": true
    },
    "track_list_width": 200.0,
    "inspector_width": 280.0
  }
}"#;

const GOLDEN_STEREO_NEGATIVE_OFFSET_HISTORY: &str = r#"{"tracks":{"87718c1c94504b4c27e3e6a08abd0a361c157eb851db1ee4acbc6d6db33ae5d3":{"id":1,"role":"Karaoke","source":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","name":"karaoke","volume_db":-12.5,"pan":0.25,"fade_in":4410,"fade_out":8820,"mute":true,"solo":false,"visible":true,"offset":-48000}},"versions":[{"next_track_id":2,"tracks":["87718c1c94504b4c27e3e6a08abd0a361c157eb851db1ee4acbc6d6db33ae5d3"]}],"current":0}"#;

const GOLDEN_EXTREME_FLOATS_PROJECT: &str = r#"{
  "schema_version": 1,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000
    }
  ],
  "document": {
    "next_track_id": 5,
    "tracks": [
      {
        "id": 1,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "t",
        "volume_db": -60.0,
        "pan": -1.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": false,
        "visible": true,
        "offset": 0
      },
      {
        "id": 2,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "t",
        "volume_db": 6.0,
        "pan": 1.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": true,
        "visible": true,
        "offset": 0
      },
      {
        "id": 3,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "t",
        "volume_db": 0.30000000000000004,
        "pan": -0.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": false,
        "visible": false,
        "offset": 0
      },
      {
        "id": 4,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "t",
        "volume_db": -0.0,
        "pan": 0.3333333333333333,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": true,
        "visible": true,
        "offset": 0
      }
    ]
  },
  "view": {
    "pixels_per_second": 33.333333333333336,
    "view_start": 5e-324,
    "panels": {
      "toolbar": false,
      "track_list": true,
      "inspector": false,
      "transport": true,
      "status": false
    },
    "track_list_width": 333.3333333333333,
    "inspector_width": 200.33333333333334
  }
}"#;

const GOLDEN_EXTREME_FLOATS_HISTORY: &str = r#"{"tracks":{"01a8fea5d9368e37576af5c7e69f79ab2de41a4aabe2de371a3ee195efef24b5":{"id":3,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":0.30000000000000004,"pan":-0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":false,"offset":0},"03ffc8c9d16c859a192c138533ae96fde9a5658bc9f4d9bfd5586475a69d20c6":{"id":4,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":-0.0,"pan":0.3333333333333333,"fade_in":0,"fade_out":0,"mute":false,"solo":true,"visible":true,"offset":0},"64e624f6240ca9bb33c2ce8d1e9b3e4a2f0fb12296bbb9531151a8d2d6a13d2e":{"id":2,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":6.0,"pan":1.0,"fade_in":0,"fade_out":0,"mute":false,"solo":true,"visible":true,"offset":0},"d0a43fd4a3e7844e66707e04326c5825dc912f47b48b6b89ac45f3f495bb7fd1":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":-60.0,"pan":-1.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0}},"versions":[{"next_track_id":5,"tracks":["d0a43fd4a3e7844e66707e04326c5825dc912f47b48b6b89ac45f3f495bb7fd1","64e624f6240ca9bb33c2ce8d1e9b3e4a2f0fb12296bbb9531151a8d2d6a13d2e","01a8fea5d9368e37576af5c7e69f79ab2de41a4aabe2de371a3ee195efef24b5","03ffc8c9d16c859a192c138533ae96fde9a5658bc9f4d9bfd5586475a69d20c6"]}],"current":0}"#;

// ---- f014: 読む側の型変換 (P5〜P8、P15、オブジェクトの確認) ----
// sample_rate の範囲 (P5) は s28d_a、フェードの範囲 (P6) は s28b_fade_in・s28b_fade_out、未知のキー (P7) は
// s28c_r が確かめている。 ここには、それらにない組み合わせだけを足す。

/// `project.json` の `"<key>": <from>` を `"<key>": <to>` に書き換えて開く。
fn open_with_literal(
    label: &str,
    key: &str,
    from: &str,
    to: &str,
) -> Result<OpenedProject, OpenError> {
    let (_tmp, dir) = saved(label, &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        &format!("\"{key}\": {from}"),
        &format!("\"{key}\": {to}"),
    );
    open(&dir)
}

#[test]
fn p5_integer_fields_written_as_fractions_exponents_or_2_pow_63_cannot_be_opened() {
    for (key, original) in [
        ("id", "1"),
        ("next_track_id", "2"),
        ("fade_in", "0"),
        ("fade_out", "0"),
        ("offset", "0"),
    ] {
        for text in ["1.0", "1e2", "9223372036854775808"] {
            let result = open_with_literal("p5-integer-form", key, original, text);
            assert_eq!(result.err(), Some(OpenError::CannotOpen), "{key}: {text}");
        }
    }
}

#[test]
fn p5_i64_max_is_accepted_and_clamped() {
    let opened = open_with_literal(
        "p5-next-track-id",
        "next_track_id",
        "2",
        "9223372036854775807",
    )
    .expect("開ける");
    assert_eq!(
        opened.project.document.next_track_id(),
        TrackId(9_223_372_036_854_775_807)
    );
    let opened =
        open_with_literal("p5-fade-in", "fade_in", "0", "9223372036854775807").expect("開ける");
    assert_eq!(first_track(&opened).fade_in.0, 48000);
    let opened =
        open_with_literal("p5-fade-out", "fade_out", "0", "9223372036854775807").expect("開ける");
    assert_eq!(first_track(&opened).fade_out.0, 48000);
    let opened =
        open_with_literal("p5-offset", "offset", "0", "9223372036854775807").expect("開ける");
    assert_eq!(first_track(&opened).offset.0, 172_800_000);
}

#[test]
fn p5_an_id_must_stay_below_next_track_id_at_the_i64_limit() {
    for (id, ok) in [
        (9_223_372_036_854_775_806_i64, true),
        (9_223_372_036_854_775_807_i64, false),
    ] {
        let result = open_after_editing("p5-id-limit", |v| {
            v["document"]["next_track_id"] = json!(9_223_372_036_854_775_807_i64);
            v["document"]["tracks"][0]["id"] = json!(id);
        });
        assert_eq!(result.is_ok(), ok, "id {id}: {result:?}");
        if !ok {
            assert_eq!(result.err(), Some(OpenError::CannotOpen));
        }
    }
}

#[test]
fn p5_volume_db_written_as_an_integer_is_accepted() {
    let opened = open_with_literal("p5-volume-int", "volume_db", "0.0", "1").expect("開ける");
    assert_eq!(first_track(&opened).volume_db, 1.0);
}

/// `value` の `pointer` のオブジェクトから `key` を消す。
fn remove_key(value: &mut Value, pointer: &str, key: &str) {
    let object = value
        .pointer_mut(pointer)
        .and_then(Value::as_object_mut)
        .unwrap_or_else(|| panic!("{pointer} はオブジェクト"));
    assert!(object.remove(key).is_some(), "{pointer} に {key} がある");
}

const TRACK_KEYS: [&str; 12] = [
    "id",
    "role",
    "source",
    "name",
    "volume_db",
    "pan",
    "fade_in",
    "fade_out",
    "mute",
    "solo",
    "visible",
    "offset",
];

#[test]
fn p7_removing_any_required_key_of_project_json_cannot_be_opened() {
    let mut cases: Vec<(&str, &str)> = vec![
        ("", "schema_version"),
        ("", "sources"),
        ("", "document"),
        ("", "view"),
        ("/document", "next_track_id"),
        ("/document", "tracks"),
        ("/view", "pixels_per_second"),
        ("/view", "view_start"),
        ("/view", "panels"),
        ("/view", "track_list_width"),
        ("/view", "inspector_width"),
    ];
    for key in ["hash", "path", "sample_rate", "channels", "frames"] {
        cases.push(("/sources/0", key));
    }
    for key in TRACK_KEYS {
        cases.push(("/document/tracks/0", key));
    }
    for key in ["toolbar", "track_list", "inspector", "transport", "status"] {
        cases.push(("/view/panels", key));
    }
    assert_eq!(cases.len(), 11 + 5 + 12 + 5);
    for (pointer, key) in cases {
        assert_cannot_open(&format!("{pointer}/{key} がない"), |v| {
            remove_key(v, pointer, key)
        });
    }
}

#[test]
fn p7_removing_any_required_key_of_history_bin_drops_the_history() {
    let mut cases: Vec<(&str, &str)> = vec![
        ("", "tracks"),
        ("", "versions"),
        ("", "current"),
        ("/versions/0", "next_track_id"),
        ("/versions/0", "tracks"),
    ];
    for key in TRACK_KEYS {
        cases.push(("/tracks/<referenced>", key));
    }
    for (pointer, key) in cases {
        let (_tmp, dir) = saved("p7-history", &[0.0], 0);
        edit_history_json(&dir, |h| {
            let hash = h["tracks"]
                .as_object()
                .and_then(|tracks| tracks.keys().next().cloned())
                .expect("トラックが 1 つある");
            remove_key(h, &pointer.replace("<referenced>", &hash), key);
        });
        let opened = open_ok(&dir);
        assert_eq!(volume_of(&opened), 0.0, "{pointer}/{key}");
        assert_eq!(opened.history, None, "{pointer}/{key} がない");
    }
}

/// `value` の `keys` の値を、その順に並べた配列にする (構造体を位置で並べた形)。
fn positional(value: &Value, keys: &[&str]) -> Value {
    Value::Array(keys.iter().map(|key| value[*key].clone()).collect())
}

/// `history.bin` の JSON を書き換える関数。
type HistoryEdit = fn(&mut Value);

#[test]
fn an_array_in_place_of_an_object_cannot_be_opened() {
    let panel_keys = ["toolbar", "track_list", "inspector", "transport", "status"];
    let view_keys = [
        "pixels_per_second",
        "view_start",
        "panels",
        "track_list_width",
        "inspector_width",
    ];
    let source_keys = ["hash", "path", "sample_rate", "channels", "frames"];
    assert_cannot_open("view.panels を位置で並べた配列", |v| {
        v["view"]["panels"] = positional(&v["view"]["panels"], &panel_keys);
    });
    assert_cannot_open("view を位置で並べた配列", |v| {
        v["view"] = positional(&v["view"], &view_keys);
    });
    assert_cannot_open("sources[0] を位置で並べた配列", |v| {
        v["sources"][0] = positional(&v["sources"][0], &source_keys);
    });
    assert_cannot_open("document.tracks[0] を位置で並べた配列", |v| {
        v["document"]["tracks"][0] = positional(&v["document"]["tracks"][0], &TRACK_KEYS);
    });
    assert_cannot_open("document を位置で並べた配列", |v| {
        v["document"] = positional(&v["document"], &["next_track_id", "tracks"]);
    });

    // history.bin: 版・トラックの項目・全体を配列にしたものは、編集履歴だけを読み込めない
    let history_cases: [(&str, HistoryEdit); 3] = [
        ("versions[0] を位置で並べた配列", |h| {
            h["versions"][0] = positional(&h["versions"][0], &["next_track_id", "tracks"]);
        }),
        (
            "参照されるトラックを位置で並べた配列",
            |h| {
                let hash = h["tracks"]
                    .as_object()
                    .and_then(|tracks| tracks.keys().next().cloned())
                    .expect("トラックが 1 つある");
                h["tracks"][hash.as_str()] = positional(&h["tracks"][hash.as_str()], &TRACK_KEYS);
            },
        ),
        ("history 全体を位置で並べた配列", |h| {
            *h = positional(h, &["tracks", "versions", "current"]);
        }),
    ];
    for (label, edit) in history_cases {
        let (_tmp, dir) = saved("array-history", &[0.0], 0);
        edit_history_json(&dir, edit);
        let opened = open_ok(&dir);
        assert_eq!(volume_of(&opened), 0.0, "{label}");
        assert_eq!(opened.history, None, "{label}");
    }
}

#[test]
fn p8_a_duplicated_key_uses_the_later_value() {
    let (_tmp, dir) = saved("p8", &[0.0], 0);
    replace_in_file(
        &dir.join("project.json"),
        "\"volume_db\": 0.0,",
        "\"volume_db\": -3.0,\n        \"volume_db\": 2.0,",
    );
    assert_eq!(volume_of(&open_ok(&dir)), 2.0);
}

/// 版 2 つ (音量 0.0 と 3.0、現在は 1) の `history.bin` の `tracks` に、`extra` を `"extra"` のキーで足して開く。
/// `referenced` なら、版 0 (次の識別子を 3 にする) がそれを参照する。
fn open_with_extra_history_track(extra: Value, referenced: bool) -> OpenedProject {
    let (_tmp, dir) = saved("p15", &[0.0, 3.0], 1);
    edit_history_json(&dir, |h| {
        h["tracks"]["extra"] = extra;
        if referenced {
            h["versions"][0]["next_track_id"] = json!(3);
            h["versions"][0]["tracks"]
                .as_array_mut()
                .expect("配列")
                .push(json!("extra"));
        }
    });
    open_ok(&dir)
}

fn second_track_json() -> Value {
    let mut track = track_json_value();
    track["id"] = json!(2);
    track
}

#[test]
fn p15_a_broken_unreferenced_history_track_is_ignored_and_a_referenced_one_drops_the_history() {
    let mut without_name = second_track_json();
    without_name.as_object_mut().unwrap().remove("name");
    let mut fractional_id = second_track_json();
    fractional_id["id"] = json!(2.0);

    // どの版も参照しない項目は検査しない
    for (label, extra) in [
        ("name がない", without_name.clone()),
        ("id が 2.0", fractional_id.clone()),
    ] {
        let opened = open_with_extra_history_track(extra, false);
        assert_eq!(opened.history, Some(history_of(&[0.0, 3.0], 1)), "{label}");
    }
    // 参照される正しい項目は読める (対照)
    let opened = open_with_extra_history_track(second_track_json(), true);
    let history = opened.history.expect("編集履歴を読める");
    assert_eq!(history.versions[0].tracks().len(), 2);
    // 参照される壊れた項目は、編集履歴を読み込めなくする
    for (label, extra) in [("name がない", without_name), ("id が 2.0", fractional_id)] {
        let opened = open_with_extra_history_track(extra, true);
        assert_eq!(volume_of(&opened), 3.0, "{label}");
        assert_eq!(opened.history, None, "{label}");
    }
}

// ---- f014 レビュー対応: 大きな数のゴールデン、書く側の 64 bit 符号付き整数の境界、`Arc` の共有 ----

/// 表示設定に指数の形で書かれる大きな小数、`offset` に `i64` の最大・最小の値を持つ。
fn golden_large_numbers() -> (ProjectData, HistoryData) {
    let mut largest_offset = track(1, 0xaa, "t", 0.0);
    largest_offset.offset = FrameOffset(i64::MAX);
    let mut smallest_offset = track(2, 0xaa, "t", 0.0);
    smallest_offset.offset = FrameOffset(i64::MIN);
    let document = Document::from_parts(
        vec![Arc::new(largest_offset), Arc::new(smallest_offset)],
        TrackId(3),
    );
    let (mut project, history) = golden_project(vec![source_aa()], document);
    project.view = ViewSettings {
        pixels_per_second: 65536.0,
        view_start: Seconds(f64::MAX),
        panels: PanelVisibility::default(),
        track_list_width: 480.0,
        inspector_width: 480.0,
    };
    (project, history)
}

#[test]
fn p3_golden_bytes_of_large_numbers() {
    assert_golden(
        golden_large_numbers(),
        GOLDEN_LARGE_NUMBERS_PROJECT,
        GOLDEN_LARGE_NUMBERS_HISTORY,
    );
}

const GOLDEN_LARGE_NUMBERS_PROJECT: &str = r#"{
  "schema_version": 1,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000
    }
  ],
  "document": {
    "next_track_id": 3,
    "tracks": [
      {
        "id": 1,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "t",
        "volume_db": 0.0,
        "pan": 0.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": false,
        "visible": true,
        "offset": 9223372036854775807
      },
      {
        "id": 2,
        "role": "CoverVocal",
        "source": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "name": "t",
        "volume_db": 0.0,
        "pan": 0.0,
        "fade_in": 0,
        "fade_out": 0,
        "mute": false,
        "solo": false,
        "visible": true,
        "offset": -9223372036854775808
      }
    ]
  },
  "view": {
    "pixels_per_second": 65536.0,
    "view_start": 1.7976931348623157e+308,
    "panels": {
      "toolbar": true,
      "track_list": true,
      "inspector": true,
      "transport": true,
      "status": true
    },
    "track_list_width": 480.0,
    "inspector_width": 480.0
  }
}"#;

const GOLDEN_LARGE_NUMBERS_HISTORY: &str = r#"{"tracks":{"34dd34bc05eba8f8df220b3bdf548c6690d4b45df7cb219f8dcaa362d7eb9b44":{"id":2,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":-9223372036854775808},"37f0f4e1473a8641c2baa7993728ca96aed32119449d8a36d9fff82d2bdd3173":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":9223372036854775807}},"versions":[{"next_track_id":3,"tracks":["37f0f4e1473a8641c2baa7993728ca96aed32119449d8a36d9fff82d2bdd3173","34dd34bc05eba8f8df220b3bdf548c6690d4b45df7cb219f8dcaa362d7eb9b44"]}],"current":0}"#;

/// 識別子・次の識別子・フェードの長さのうち `field` を `value` にした、トラック 1 つのドキュメント。
fn document_with_large(field: &str, value: u64) -> Document {
    let mut target = track(1, 0xaa, "vocal", 0.0);
    let mut next_track_id = 2;
    match field {
        "id" => target.id = TrackId(value),
        "fade_in" => target.fade_in = FrameCount(value),
        "fade_out" => target.fade_out = FrameCount(value),
        "next_track_id" => next_track_id = value,
        _ => panic!("知らない項目: {field}"),
    }
    Document::from_parts(vec![Arc::new(target)], TrackId(next_track_id))
}

#[test]
fn the_writer_refuses_a_value_above_the_i64_maximum_and_accepts_the_maximum() {
    // 境界の両側: 2^63 - 1 は書け、2^63 は書けない (`None`)。 モデルの型でどの項目も作れる (`u64`)
    for field in ["id", "fade_in", "fade_out", "next_track_id"] {
        for (value, writable) in [
            (9_223_372_036_854_775_807_u64, true),
            (9_223_372_036_854_775_808_u64, false),
        ] {
            let large = document_with_large(field, value);
            let normal = doc(0.0);
            let label = format!("{field} = {value}");

            // project.json に書くドキュメントが大きい
            let project = project_with(large.clone());
            assert_eq!(
                crate::project_format::encode_project(&project, 1).is_some(),
                writable,
                "encode_project: {label}"
            );
            let normal_history = HistoryData {
                versions: vec![normal.clone()],
                current: 0,
            };
            assert!(
                crate::project_format::encode_history(&normal_history, 1).is_some(),
                "encode_history (普通の版): {label}"
            );

            // history.bin に書く版が大きい
            let history = HistoryData {
                versions: vec![large],
                current: 0,
            };
            assert_eq!(
                crate::project_format::encode_history(&history, 1).is_some(),
                writable,
                "encode_history: {label}"
            );
            assert!(
                crate::project_format::encode_project(&project_with(normal), 1).is_some(),
                "encode_project (普通のドキュメント): {label}"
            );
        }
    }
}

#[test]
fn versions_of_a_saved_history_share_the_arc_of_a_track_with_the_same_content() {
    let (data, history) = golden_versions_sharing_a_track();
    let tmp = TempDir::new("arc-sharing");
    let dir = tmp.path().join("song.voxproj");
    assert_eq!(
        write_project_v1(&dir, &data, &history, &RealFileOps),
        Ok(())
    );

    let opened = open_ok(&dir);
    let versions = opened.history.expect("編集履歴を読める").versions;
    assert_eq!(versions.len(), 3);
    let track_of = |version: usize, index: usize| versions[version].tracks()[index].clone();

    // 版 0 と版 1 の A、版 1 と版 2 の B は同じ内容なので同じ `Arc`
    assert!(Arc::ptr_eq(&track_of(0, 0), &track_of(1, 0)), "A (版 0, 1)");
    assert!(Arc::ptr_eq(&track_of(1, 1), &track_of(2, 1)), "B (版 1, 2)");
    // 内容が違うものは別の `Arc` (音量を変えた A と、元の A、B)
    assert!(
        !Arc::ptr_eq(&track_of(1, 0), &track_of(2, 0)),
        "A と音量を変えた A"
    );
    assert!(!Arc::ptr_eq(&track_of(1, 0), &track_of(1, 1)), "A と B");
    assert_eq!(track_of(2, 0).volume_db, 1.5);
}
