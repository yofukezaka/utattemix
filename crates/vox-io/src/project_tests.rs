//! プロジェクトの保存・開く (`write_project`・`read_project`) のテスト。
//! 期待値は feature doc (f006) の表の literal。 JSON と先頭のバイト列は文字・数値で直接書く。
//! `Session` が要る行 (S3、S4、S12 など) は vox-core のテストが持つ。

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use vox_model::{
    AnalysisFrames, AnalysisHash, AutoPitchRecord, BeatResolution, Cents, CurveOverride, CurveSpan,
    Document, Estimated, ExpressionTag, FrameClass, FrameCount, FrameOffset, GeneratedFrom,
    KeyChoice, KeyMode, Layered, MusicalKey, Note, NoteId, OutputSpan, PanelVisibility, Phrase,
    Seconds, SongKey, SongTempo, Source, SourceFrame, SourceHash, SourceRange, TempoOrigin,
    TempoSection, TempoSections, TimeMapInput, TimeMapParams, TimeSignature, TimingLayers,
    TimingRecord, Track, TrackCorrection, TrackFrame, TrackId, TrackKey, TrackRole,
    TransposeSemitones, ViewSettings, VocalAnalysis, resolve_time_map,
};

use crate::fs_ops::{FileOps, RealFileOps};
use crate::project::{
    HistoryData, Migrations, OpenError, OpenedProject, ProjectData, ProjectFiles, SaveError,
    SavedSources, ensure_voxproj_suffix, has_voxproj_suffix, migrate_history_v1_to_v2,
    migrate_history_v3_to_v4, migrate_history_v4_to_v5, migrate_history_v5_to_v6,
    migrate_history_v7_to_v8, migrate_history_v8_to_v9, migrate_history_v9_to_v10,
    migrate_history_v11_to_v12, migrate_project_v1_to_v2, migrate_project_v3_to_v4,
    migrate_project_v4_to_v5, migrate_project_v5_to_v6, migrate_project_v7_to_v8,
    migrate_project_v8_to_v9, migrate_project_v9_to_v10, migrate_project_v11_to_v12, read_project,
    serialize_history, serialize_project, write_project, write_project_with_files,
};
use crate::source_files::SourceFile;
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
        generated: None,
    }
}

fn source_bb() -> Source {
    Source {
        hash: SourceHash([0xbb; 32]),
        path: PathBuf::from(r"C:\audio\karaoke.wav"),
        sample_rate: 44100,
        channels: 2,
        frames: FrameCount(441000),
        generated: None,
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
        offset_by_hand: false,
        follows_original: true,
        key: TrackKey::default(),
        note_matches: Default::default(),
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
        pitch_marks: Vec::new(),
        vocal_alignments: Vec::new(),
        song_alignments: Vec::new(),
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

/// 保存形式の版 2 で `write_project` を呼ぶ (f029 の保存の版)。
fn write_project_v2(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    fs: &dyn FileOps,
) -> Result<(), SaveError> {
    write_project(dir, data, history, fs, 2)
}

/// 保存形式の版 3 で `write_project` を呼ぶ (f046 の保存の版)。
fn write_project_v3(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    fs: &dyn FileOps,
) -> Result<(), SaveError> {
    write_project(dir, data, history, fs, 3)
}

/// 保存形式の版 4 で `write_project` を呼ぶ (f051 の保存の版)。
fn write_project_v4(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    fs: &dyn FileOps,
) -> Result<(), SaveError> {
    write_project(dir, data, history, fs, 4)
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

/// 一時フォルダと、その下の保存先 (`song.voxproj`) を返す。 音量が `volumes` の履歴を保存済み (版 1 の見出し)。
fn saved(label: &str, volumes: &[f64], current: usize) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    save_volumes(&dir, volumes, current);
    (tmp, dir)
}

/// `saved` の版 2 版。 音量が `volumes` の履歴を、版 2 で保存済み。
fn saved_v2(label: &str, volumes: &[f64], current: usize) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    let result = write_project_v2(
        &dir,
        &project_with(doc(volumes[current])),
        &history_of(volumes, current),
        &RealFileOps,
    );
    assert_eq!(result, Ok(()), "保存できる");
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
    /// この名前のファイルの全バイトの読み取り (`read_all`) が (アクセス拒否で) 失敗する。
    /// 読み取りは操作の記録 (`log`) に含めない。
    fail_read_all: Option<&'static str>,
    /// この名前のファイルの書き出し (`sync_all`) が失敗する。
    fail_sync_all: Option<&'static str>,
    /// このパスのファイルを新しく作ると失敗する (名前の末尾などで合わせる)。
    fail_create_new_if: Option<PathPredicate>,
    /// このパスのファイルの削除が常に失敗する。
    fail_remove_if: Option<PathPredicate>,
    /// フォルダの削除 (`remove_dir`) が常に失敗する。
    fail_remove_dir: bool,
    /// 書き出しとリネームの記録 (呼ばれた順の (操作名, ファイル名)。 リネームは元のファイル名)。
    /// フォルダの削除 (`remove_dir`) も、フォルダの名前で記録する。
    log: Mutex<Vec<(&'static str, String)>>,
    /// `open_read` で開こうとしたパス (呼ばれた順)。 `log` には含めない。
    opened: Mutex<Vec<PathBuf>>,
}

/// パスで操作の失敗を決める条件。
type PathPredicate = Box<dyn Fn(&Path) -> bool + Send + Sync>;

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

    fn read_all_denied(name: &'static str) -> FaultyFs {
        FaultyFs {
            fail_read_all: Some(name),
            ..FaultyFs::default()
        }
    }

    fn sync_all_of(name: &'static str) -> FaultyFs {
        FaultyFs {
            fail_sync_all: Some(name),
            ..FaultyFs::default()
        }
    }

    fn create_new_if(failing: impl Fn(&Path) -> bool + Send + Sync + 'static) -> FaultyFs {
        FaultyFs {
            fail_create_new_if: Some(Box::new(failing)),
            ..FaultyFs::default()
        }
    }

    fn remove_file_if(failing: impl Fn(&Path) -> bool + Send + Sync + 'static) -> FaultyFs {
        FaultyFs {
            fail_remove_if: Some(Box::new(failing)),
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
        if self
            .fail_create_new_if
            .as_ref()
            .is_some_and(|failing| failing(path))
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

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.record("remove_dir", path);
        if self.fail_remove_dir {
            return Err(injected(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.remove_dir(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        if self
            .fail_remove_if
            .as_ref()
            .is_some_and(|failing| failing(path))
        {
            return Err(injected(io::ErrorKind::PermissionDenied));
        }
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

    fn read_all(&self, path: &Path) -> io::Result<Vec<u8>> {
        if self.fail_read_all.is_some_and(|name| is_named(path, name)) {
            return Err(injected(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.read_all(path)
    }

    fn open_read(&self, path: &Path) -> io::Result<Box<dyn crate::decode::ReadSeek + Send>> {
        self.opened.lock().unwrap().push(path.to_path_buf());
        if self.fail_open_read.is_some_and(|name| is_named(path, name)) {
            return Err(injected(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.open_read(path)
    }
}

// ---- S1・S2: ファイルの構成と形式 ----

const TRACK_JSON_TEXT: &str = r#"{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"vocal","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null}"#;

fn track_json_value() -> Value {
    json!({
        "id": 1, "role": "CoverVocal", "source": HASH_AA, "name": "vocal",
        "volume_db": 0.0, "pan": 0.0, "fade_in": 0, "fade_out": 0,
        "mute": false, "solo": false, "visible": true, "offset": 0,
        "offset_by_hand": false, "follows_original": true, "key": null, "note_matches": [], "analysis": null
    })
}

/// 版 13 の、キーもテンポも未判定で補正の記録と移調量の手の値と曲の時間の対応がないドキュメントの項目を、カラオケのない版に足す。
fn unestimated_fields(mut document: Value) -> Value {
    document["key"] = json!({ "detected": null, "manual": null });
    document["tempo"] = json!({
        "origin": { "track": null, "seconds": 0.0 },
        "detected": null, "manual": null, "time_signature": "4/4"
    });
    document["analyzed_karaoke"] = Value::Null;
    document["auto_pitch"] = Value::Null;
    document["transpose_semitones"] = Value::Null;
    document["song_maps"] = json!([]);
    document
}

#[test]
fn s1_save_makes_the_folder_with_exactly_the_two_files() {
    let (_tmp, dir) = saved("s1-files", &[0.0], 0);
    assert!(dir.is_dir());
    assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
}

#[test]
fn s1_project_json_has_exactly_the_documented_keys_and_values() {
    let (_tmp, dir) = saved_v10("s1-json", &[0.0], 0);
    let expected = json!({
        "schema_version": 10,
        "sources": [
            { "hash": HASH_AA, "path": "C:\\audio\\vocal.wav", "sample_rate": 48000, "channels": 1, "frames": 48000, "generated": null }
        ],
        "document": unestimated_fields(json!({ "next_track_id": 2, "tracks": [ track_json_value() ] })),
        "view": {
            "pixels_per_second": 100.0,
            "view_start": 0.0,
            "panels": { "toolbar": true, "track_list": true, "inspector": true, "transport": true, "status": true },
            "track_list_width": 200.0,
            "inspector_width": 280.0
        },
        "pitch_marks": [],
        "vocal_alignments": [],
        "song_alignments": []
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
        TrackRole::OriginalKaraoke,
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
    let document = Document::from_parts(tracks, TrackId(6));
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
        vec![
            "Karaoke",
            "OriginalMix",
            "OriginalVocal",
            "OriginalKaraoke",
            "CoverVocal"
        ]
    );
    // 開き直すと、役割は同じに戻る
    let reopened: Vec<TrackRole> = open_ok(&dir)
        .project
        .document
        .tracks()
        .iter()
        .map(|t| t.role)
        .collect();
    assert_eq!(reopened, roles);
}

#[test]
fn s2_schema_version_is_5_and_the_history_header_is_12_literal_bytes() {
    let (_tmp, dir) = saved_v10("s2", &[0.0], 0);
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(10));
    assert_eq!(
        history_header(&dir),
        vec![
            0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x0A, 0x00, 0x00, 0x00
        ]
    );
}

#[test]
fn history_bin_has_the_documented_shape_and_keys_tracks_by_the_blake3_of_their_json() {
    let (_tmp, dir) = saved_v2("history-shape", &[0.0], 0);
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
        "phrases": {},
        "tracks": { key.clone(): track_json_value() },
        "versions": [ unestimated_fields(json!({ "next_track_id": 2, "tracks": [ key ] })) ],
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
    let result = write_project_v2(&dir, &project_with(version(3.0)), &history, &RealFileOps);
    assert_eq!(result, Ok(()));
    let json = read_history_json(&dir);
    assert_eq!(json["tracks"].as_object().expect("オブジェクト").len(), 5);
    assert_eq!(json["phrases"].as_object().expect("オブジェクト").len(), 0);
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
        pitch_marks: Vec::new(),
        vocal_alignments: Vec::new(),
        song_alignments: Vec::new(),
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
            if index == 0 {
                t.analysis = Some(floaty_analysis());
            }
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
            pitch_marks: Vec::new(),
            vocal_alignments: Vec::new(),
            song_alignments: Vec::new(),
        };
        let history = HistoryData {
            versions: vec![document.clone()],
            current: 0,
        };
        assert_eq!(
            write_project_v2(&dir, &project, &history, &RealFileOps),
            Ok(())
        );
        let opened = open_ok(&dir);
        let read = &opened.project.document;
        assert_eq!(read.tracks().len(), volumes.len());
        assert_eq!(
            note_float_bits(&read.tracks()[0]),
            note_float_bits(&document.tracks()[0]),
            "音符の浮動小数点数"
        );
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
        assert_eq!(
            note_float_bits(&history.versions[0].tracks()[0]),
            note_float_bits(&document.tracks()[0]),
            "履歴の音符の浮動小数点数"
        );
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

fn keep_as_is(value: Value) -> Value {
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
        project: vec![add_x, rename_x_to_y, keep_as_is],
        history: Vec::new(),
    };
    assert_eq!(migrations.current_version(), 4);
    let migrated = migrations.migrate_project(json!({"schema_version": 1}), 1);
    assert_eq!(migrated, json!({"schema_version": 4, "y": 1}));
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
fn t10_the_current_version_is_14() {
    assert_eq!(Migrations::default().current_version(), 14);
}

#[test]
fn s8_schema_version_1_opens() {
    let (_tmp, dir) = saved("s8-ok", &[0.0], 0);
    assert!(open(&dir).is_ok());
}

#[test]
fn s8_a_newer_schema_version_is_not_opened() {
    let (_tmp, dir) = saved("s8-newer", &[0.0], 0);
    edit_json(&dir, "project.json", |v| v["schema_version"] = json!(15));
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
    set_history_header_version(&dir, 15);
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

#[test]
fn s8_a_newer_project_json_wins_over_other_invalid_values() {
    // (2) は (3) より先
    let (_tmp, dir) = saved("s8-order-2", &[0.0], 0);
    edit_json(&dir, "project.json", |v| {
        v["schema_version"] = json!(15);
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
    set_history_header_version(&dir, 15);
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
    // フォルダ自体がない場合は「見つからない」
    assert_eq!(
        open(&tmp.path().join("missing.voxproj")).err(),
        Some(OpenError::FolderNotFound)
    );
}

#[test]
fn s9_a_folder_that_exists_with_a_broken_project_json_is_cannot_open() {
    let tmp = TempDir::new("s9-broken");
    let dir = tmp.path().join("broken.voxproj");
    std::fs::create_dir(&dir).unwrap();
    write_bytes(&dir.join("project.json"), b"{");
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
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
    set_history_header_version(&dir, 15);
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
        pitch_marks: Vec::new(),
        vocal_alignments: Vec::new(),
        song_alignments: Vec::new(),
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
        pitch_marks: Vec::new(),
        vocal_alignments: Vec::new(),
        song_alignments: Vec::new(),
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
        pitch_marks: Vec::new(),
        vocal_alignments: Vec::new(),
        song_alignments: Vec::new(),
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
    let (_tmp, dir) = saved_v2("serialize-shared", &[0.0, 1.0], 1);

    let project_bytes = serialize_project(&project_with(doc(1.0)), 2).expect("直列化できる");
    let history_bytes = serialize_history(&history_of(&[0.0, 1.0], 1), 2).expect("直列化できる");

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

// ---- P3: 保存形式 (版 14) のバイト列のゴールデン ----
// 期待値は、feature doc (f029) の表から手で書いた literal (トラックのハッシュは、literal のトラックの JSON の blake3)。
// 型定義を変えても同じバイト列が出ることを確かめる。

/// 版 14 の `history.bin` の先頭 12 バイト。
const GOLDEN_HISTORY_HEADER: [u8; 12] = [
    0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x0E, 0x00, 0x00, 0x00,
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
            pitch_marks: Vec::new(),
            vocal_alignments: Vec::new(),
            song_alignments: Vec::new(),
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
        pitch_marks: Vec::new(),
        vocal_alignments: Vec::new(),
        song_alignments: Vec::new(),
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
    let project_bytes = crate::project_format::encode_project(&project, 14).expect("直列化できる");
    assert_eq!(
        String::from_utf8(project_bytes).expect("UTF-8"),
        expected_project
    );
    let history_bytes = crate::project_format::encode_history(&history, 14).expect("直列化できる");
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
  "schema_version": 14,
  "sources": [],
  "document": {
    "next_track_id": 1,
    "tracks": [],
    "key": {
      "detected": null,
      "manual": null
    },
    "tempo": {
      "origin": {
        "track": null,
        "seconds": 0.0
      },
      "detected": null,
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": null,
    "auto_pitch": null,
    "transpose_semitones": null,
    "song_maps": []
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
  },
  "pitch_marks": [],
  "vocal_alignments": [],
  "song_alignments": []
}"#;

const GOLDEN_EMPTY_HISTORY: &str = r#"{"phrases":{},"tracks":{},"versions":[{"next_track_id":1,"tracks":[],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":null,"seconds":0.0},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]}],"current":0}"#;

const GOLDEN_ONE_MONO_TRACK_PROJECT: &str = r#"{
  "schema_version": 14,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000,
      "generated": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
      }
    ],
    "key": {
      "detected": null,
      "manual": null
    },
    "tempo": {
      "origin": {
        "track": null,
        "seconds": 0.0
      },
      "detected": null,
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": null,
    "auto_pitch": null,
    "transpose_semitones": null,
    "song_maps": []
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
  },
  "pitch_marks": [],
  "vocal_alignments": [],
  "song_alignments": []
}"#;

const GOLDEN_ONE_MONO_TRACK_HISTORY: &str = r#"{"phrases":{},"tracks":{"871d5cc3b9baa9fcfd633265b5bcbe350ed870d86c3f90dcd908606ab17ca4c0":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"vocal","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null}},"versions":[{"next_track_id":2,"tracks":["871d5cc3b9baa9fcfd633265b5bcbe350ed870d86c3f90dcd908606ab17ca4c0"],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":null,"seconds":0.0},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]}],"current":0}"#;

const GOLDEN_VERSIONS_SHARING_A_TRACK_PROJECT: &str = r#"{
  "schema_version": 14,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000,
      "generated": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
      }
    ],
    "key": {
      "detected": null,
      "manual": null
    },
    "tempo": {
      "origin": {
        "track": null,
        "seconds": 0.0
      },
      "detected": null,
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": null,
    "auto_pitch": null,
    "transpose_semitones": null,
    "song_maps": []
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
  },
  "pitch_marks": [],
  "vocal_alignments": [],
  "song_alignments": []
}"#;

const GOLDEN_VERSIONS_SHARING_A_TRACK_HISTORY: &str = r#"{"phrases":{},"tracks":{"17b1ffefab97b24428b77101949e3faf0d275fe541b855a92c25f9e387ba073a":{"id":2,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"b","volume_db":-3.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null},"3097a9f382b9844f0844bb581db852cb48092a6832e4edf47af286ce3314e246":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"a","volume_db":1.5,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null},"9526664dfad2d6a6c099e08b05bf49d88834ae561f36080c81c79269c47e0f5c":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"a","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null}},"versions":[{"next_track_id":2,"tracks":["9526664dfad2d6a6c099e08b05bf49d88834ae561f36080c81c79269c47e0f5c"],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":null,"seconds":0.0},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]},{"next_track_id":3,"tracks":["9526664dfad2d6a6c099e08b05bf49d88834ae561f36080c81c79269c47e0f5c","17b1ffefab97b24428b77101949e3faf0d275fe541b855a92c25f9e387ba073a"],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":null,"seconds":0.0},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]},{"next_track_id":3,"tracks":["3097a9f382b9844f0844bb581db852cb48092a6832e4edf47af286ce3314e246","17b1ffefab97b24428b77101949e3faf0d275fe541b855a92c25f9e387ba073a"],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":null,"seconds":0.0},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]}],"current":1}"#;

const GOLDEN_STEREO_NEGATIVE_OFFSET_PROJECT: &str = r#"{
  "schema_version": 14,
  "sources": [
    {
      "hash": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "path": "C:\\audio\\karaoke.wav",
      "sample_rate": 44100,
      "channels": 2,
      "frames": 441000,
      "generated": null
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
        "offset": -48000,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
      }
    ],
    "key": {
      "detected": null,
      "manual": null
    },
    "tempo": {
      "origin": {
        "track": 1,
        "seconds": null
      },
      "detected": null,
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": null,
    "auto_pitch": null,
    "transpose_semitones": null,
    "song_maps": []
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
  },
  "pitch_marks": [],
  "vocal_alignments": [],
  "song_alignments": []
}"#;

const GOLDEN_STEREO_NEGATIVE_OFFSET_HISTORY: &str = r#"{"phrases":{},"tracks":{"47f29fec6a52434e1143f80901b5fd1dc4924984c935367a634910f41b91ec9c":{"id":1,"role":"Karaoke","source":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","name":"karaoke","volume_db":-12.5,"pan":0.25,"fade_in":4410,"fade_out":8820,"mute":true,"solo":false,"visible":true,"offset":-48000,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null}},"versions":[{"next_track_id":2,"tracks":["47f29fec6a52434e1143f80901b5fd1dc4924984c935367a634910f41b91ec9c"],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":1,"seconds":null},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]}],"current":0}"#;

const GOLDEN_EXTREME_FLOATS_PROJECT: &str = r#"{
  "schema_version": 14,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000,
      "generated": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
      }
    ],
    "key": {
      "detected": null,
      "manual": null
    },
    "tempo": {
      "origin": {
        "track": null,
        "seconds": 0.0
      },
      "detected": null,
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": null,
    "auto_pitch": null,
    "transpose_semitones": null,
    "song_maps": []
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
  },
  "pitch_marks": [],
  "vocal_alignments": [],
  "song_alignments": []
}"#;

const GOLDEN_EXTREME_FLOATS_HISTORY: &str = r#"{"phrases":{},"tracks":{"7306d5843529b6cf7f84d69a6867d52ecde48e35e2b578d11c8a14b463961ae7":{"id":4,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":-0.0,"pan":0.3333333333333333,"fade_in":0,"fade_out":0,"mute":false,"solo":true,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null},"75b5b360ac75c324f6cc51a5db8719aead5c370ae0795132cd389fa4115afab1":{"id":3,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":0.30000000000000004,"pan":-0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":false,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null},"9644dc110948c00199bd90d40724dce589cc5c0f07113157b795841a431580c3":{"id":2,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":6.0,"pan":1.0,"fade_in":0,"fade_out":0,"mute":false,"solo":true,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null},"e639d09cd3442628a01d5125d949cb77440b41c0525b5d51d27dc659646d64c7":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":-60.0,"pan":-1.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null}},"versions":[{"next_track_id":5,"tracks":["e639d09cd3442628a01d5125d949cb77440b41c0525b5d51d27dc659646d64c7","9644dc110948c00199bd90d40724dce589cc5c0f07113157b795841a431580c3","75b5b360ac75c324f6cc51a5db8719aead5c370ae0795132cd389fa4115afab1","7306d5843529b6cf7f84d69a6867d52ecde48e35e2b578d11c8a14b463961ae7"],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":null,"seconds":0.0},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]}],"current":0}"#;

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

const TRACK_KEYS: [&str; 15] = [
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
    "offset_by_hand",
    "key",
    "analysis",
];

/// `assert_cannot_open` の版 10 版 (`analysis`・`offset_by_hand`・`key` を消す形は、古い版のファイルでは移行が補って
/// しまうため、版 10 で保存する。 これらの鍵の形は版 12 と同じ)。
fn assert_cannot_open_v10(label: &str, edit: impl FnOnce(&mut Value)) {
    let (_tmp, dir) = saved_v10("p7-cannot", &[0.0], 0);
    edit_json(&dir, "project.json", edit);
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
}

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
    for key in [
        "hash",
        "path",
        "sample_rate",
        "channels",
        "frames",
        "generated",
    ] {
        cases.push(("/sources/0", key));
    }
    for key in TRACK_KEYS {
        cases.push(("/document/tracks/0", key));
    }
    for key in ["toolbar", "track_list", "inspector", "transport", "status"] {
        cases.push(("/view/panels", key));
    }
    assert_eq!(cases.len(), 11 + 6 + 15 + 5);
    for (pointer, key) in cases {
        assert_cannot_open_v10(&format!("{pointer}/{key} がない"), |v| {
            remove_key(v, pointer, key)
        });
    }
}

#[test]
fn p7_removing_any_required_key_of_history_bin_drops_the_history() {
    let mut cases: Vec<(&str, &str)> = vec![
        ("", "phrases"),
        ("", "tracks"),
        ("", "versions"),
        ("", "current"),
        ("/versions/0", "next_track_id"),
        ("/versions/0", "tracks"),
        ("/versions/0", "key"),
        ("/versions/0", "tempo"),
        ("/versions/0", "analyzed_karaoke"),
        ("/versions/0", "auto_pitch"),
    ];
    for key in TRACK_KEYS {
        cases.push(("/tracks/<referenced>", key));
    }
    for (pointer, key) in cases {
        let (_tmp, dir) = saved_v10("p7-history", &[0.0], 0);
        edit_history_json_v10(&dir, |h| {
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
  "schema_version": 14,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000,
      "generated": null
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
        "offset": 9223372036854775807,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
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
        "offset": -9223372036854775808,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": null
      }
    ],
    "key": {
      "detected": null,
      "manual": null
    },
    "tempo": {
      "origin": {
        "track": null,
        "seconds": 0.0
      },
      "detected": null,
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": null,
    "auto_pitch": null,
    "transpose_semitones": null,
    "song_maps": []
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
  },
  "pitch_marks": [],
  "vocal_alignments": [],
  "song_alignments": []
}"#;

const GOLDEN_LARGE_NUMBERS_HISTORY: &str = r#"{"phrases":{},"tracks":{"bbd4a809585eb27f987d06c216d486425f267d9dbbdf5801e882daf7db949cb4":{"id":1,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":9223372036854775807,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null},"caab5cbfd86ab7d3222b2fff34a793ac0e03312387d0b6a942c2b9eaecf38dfb":{"id":2,"role":"CoverVocal","source":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"t","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":-9223372036854775808,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":null}},"versions":[{"next_track_id":3,"tracks":["bbd4a809585eb27f987d06c216d486425f267d9dbbdf5801e882daf7db949cb4","caab5cbfd86ab7d3222b2fff34a793ac0e03312387d0b6a942c2b9eaecf38dfb"],"key":{"detected":null,"manual":null},"tempo":{"origin":{"track":null,"seconds":0.0},"detected":null,"manual":null,"time_signature":"4/4"},"analyzed_karaoke":null,"auto_pitch":null,"transpose_semitones":null,"song_maps":[]}],"current":0}"#;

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

// ---- f029: 版 2 (トラックの解析結果と音符のフレーズ) ----
// 期待値は feature doc (f029) の `### project.json`・`### history.bin` の表から手で書いた literal。
// フレーズとトラックのハッシュは、literal の JSON テキストの blake3 (blake3 クレート) で求める。

/// `analysis.frames` のハッシュ ("ab" を 32 回繰り返した 64 桁)。
const FRAMES_HEX: &str = "abababababababababababababababababababababababababababababababab";

fn layered(base: f64) -> Layered<f64> {
    Layered {
        base,
        auto: None,
        manual: None,
    }
}

/// 音符 1。 id 1、`src` 4800..9600 (48000 Hz)。 手動値なし。
fn note1() -> Note {
    Note {
        id: NoteId(1),
        src: SourceRange {
            start: SourceFrame(4800),
            end: SourceFrame(9600),
        },
        center: Layered {
            base: Cents(6900.0),
            auto: None,
            manual: None,
        },
        modulation_scale: layered(1.0),
        drift_scale: layered(1.0),
        gain_db: layered(0.0),
        confidence: 0.75,
        tags: BTreeSet::from([ExpressionTag::Vibrato]),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(4800),
                len: FrameCount(4800),
            },
            quantize: None,
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

/// 音符 2。 id 2、`src` 14400..19200 (音符 1 との間は 100 ms)。 `center.manual` と `timing.manual` を持つ。
fn note2() -> Note {
    Note {
        id: NoteId(2),
        src: SourceRange {
            start: SourceFrame(14400),
            end: SourceFrame(19200),
        },
        center: Layered {
            base: Cents(7100.0),
            auto: None,
            manual: Some(Cents(7000.0)),
        },
        confidence: 0.5,
        tags: BTreeSet::from([ExpressionTag::Scoop, ExpressionTag::Fall]),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(14400),
                len: FrameCount(4800),
            },
            quantize: None,
            manual: Some(OutputSpan {
                start: TrackFrame(14000),
                len: FrameCount(5000),
            }),
        },
        ..note1()
    }
}

fn phrase_of(notes: Vec<Note>) -> Arc<Phrase> {
    let phrase = Phrase::new(notes);
    assert!(phrase.is_some(), "フレーズを作れる");
    Arc::new(phrase.unwrap())
}

fn analysis_of(phrases: Vec<Arc<Phrase>>, next_note_id: u64) -> VocalAnalysis {
    VocalAnalysis {
        frames: AnalysisHash([0xab; 32]),
        phrases,
        next_note_id: NoteId(next_note_id),
    }
}

/// 音符 1 のフレーズと音符 2 のフレーズ。 `next_note_id` は 3。
fn two_phrase_analysis() -> VocalAnalysis {
    analysis_of(vec![phrase_of(vec![note1()]), phrase_of(vec![note2()])], 3)
}

/// 歌ってみたボーカルのトラック (ソース aa、音量 0.0)。
fn cover_with(id: u64, name: &str, analysis: Option<VocalAnalysis>) -> Track {
    Track {
        analysis,
        ..track(id, 0xaa, name, 0.0)
    }
}

/// トラック 1 つ (識別子 1) のドキュメント。
fn doc_with_analysis(analysis: Option<VocalAnalysis>) -> Document {
    Document::from_parts(vec![Arc::new(cover_with(1, "vocal", analysis))], TrackId(2))
}

/// 浮動小数点数が 2 進数でちょうど表せない値・最小の正規化数・非正規化数の音符を持つ解析結果。
fn floaty_analysis() -> VocalAnalysis {
    let note = Note {
        center: Layered {
            base: Cents(0.1 + 0.2),
            auto: None,
            manual: Some(Cents(1.0 / 3.0)),
        },
        // 倍率の `base` は読み込みで 1.0 にそろえる (f067) ので、往復で変わらない 1.0 にする
        modulation_scale: Layered {
            base: 1.0,
            auto: None,
            manual: Some(5e-324),
        },
        drift_scale: Layered {
            base: 1.0,
            auto: None,
            manual: Some(1e-310),
        },
        gain_db: Layered {
            base: f64::MIN_POSITIVE,
            auto: None,
            manual: Some(5.999999999999999),
        },
        confidence: 1.0 / 3.0,
        ..note1()
    };
    analysis_of(vec![phrase_of(vec![note])], 2)
}

/// 最初の音符の浮動小数点数のビット列 (`center`・`modulation_scale`・`drift_scale`・`gain_db` の `base` と `manual`、`confidence`)。
fn note_float_bits(track: &Track) -> Vec<u64> {
    assert!(track.analysis.is_some(), "解析結果がある");
    let analysis = track.analysis.as_ref().unwrap();
    assert!(!analysis.phrases.is_empty(), "フレーズがある");
    let note = &analysis.phrases[0].notes()[0];
    let bits = |value: Option<f64>| value.map_or(u64::MAX, f64::to_bits);
    vec![
        note.center.base.0.to_bits(),
        bits(note.center.manual.map(|cents| cents.0)),
        note.modulation_scale.base.to_bits(),
        bits(note.modulation_scale.manual),
        note.drift_scale.base.to_bits(),
        bits(note.drift_scale.manual),
        note.gain_db.base.to_bits(),
        bits(note.gain_db.manual),
        note.confidence.to_bits(),
    ]
}

fn note1_json() -> Value {
    json!({
        "id": 1, "src_start": 4800, "src_end": 9600,
        "center": { "base": 6900.0, "auto": null, "manual": null },
        "modulation_scale": { "base": 1.0, "auto": null, "manual": null },
        "drift_scale": { "base": 1.0, "auto": null, "manual": null },
        "gain_db": { "base": 0.0, "auto": null, "manual": null },
        "confidence": 0.75,
        "tags": ["Vibrato"],
        "timing": {
            "base": { "start": 4800, "len": 4800 },
            "quantize": null, "original": null, "manual": null
        },
        "curve_override": null,
        "muted": false,
        "boundaries_edited": false,
        "pitch_correction_held": false
    })
}

fn note2_json() -> Value {
    json!({
        "id": 2, "src_start": 14400, "src_end": 19200,
        "center": { "base": 7100.0, "auto": null, "manual": 7000.0 },
        "modulation_scale": { "base": 1.0, "auto": null, "manual": null },
        "drift_scale": { "base": 1.0, "auto": null, "manual": null },
        "gain_db": { "base": 0.0, "auto": null, "manual": null },
        "confidence": 0.5,
        "tags": ["Scoop", "Fall"],
        "timing": {
            "base": { "start": 14400, "len": 4800 },
            "quantize": null, "original": null,
            "manual": { "start": 14000, "len": 5000 }
        },
        "curve_override": null,
        "muted": false,
        "boundaries_edited": false,
        "pitch_correction_held": false
    })
}

/// 音符 1 の JSON (整形なし)。 キーの順が表の順であることを文字列で確かめる。
const NOTE1_TEXT: &str = r#"{"id":1,"src_start":4800,"src_end":9600,"center":{"base":6900.0,"auto":null,"manual":null},"modulation_scale":{"base":1.0,"auto":null,"manual":null},"drift_scale":{"base":1.0,"auto":null,"manual":null},"gain_db":{"base":0.0,"auto":null,"manual":null},"confidence":0.75,"tags":["Vibrato"],"timing":{"base":{"start":4800,"len":4800},"quantize":null,"original":null,"manual":null},"curve_override":null,"muted":false,"boundaries_edited":false,"pitch_correction_held":false}"#;

/// 音符 2 の JSON (整形なし)。
const NOTE2_TEXT: &str = r#"{"id":2,"src_start":14400,"src_end":19200,"center":{"base":7100.0,"auto":null,"manual":7000.0},"modulation_scale":{"base":1.0,"auto":null,"manual":null},"drift_scale":{"base":1.0,"auto":null,"manual":null},"gain_db":{"base":0.0,"auto":null,"manual":null},"confidence":0.5,"tags":["Scoop","Fall"],"timing":{"base":{"start":14400,"len":4800},"quantize":null,"original":null,"manual":{"start":14000,"len":5000}},"curve_override":null,"muted":false,"boundaries_edited":false,"pitch_correction_held":false}"#;

fn blake3_hex(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// フレーズ (`notes` に音符の JSON のテキスト 1 つ) の JSON のテキスト。
fn phrase_text(note_text: &str) -> String {
    format!(r#"{{"notes":[{note_text}]}}"#)
}

/// `history.bin` に書かれるトラック (識別子 1、`vocal`) の JSON のテキスト。 フレーズは 2 つ。
fn track_text_with_two_phrases(first_hash: &str, second_hash: &str) -> String {
    format!(
        r#"{{"id":1,"role":"CoverVocal","source":"{HASH_AA}","name":"vocal","volume_db":0.0,"pan":0.0,"fade_in":0,"fade_out":0,"mute":false,"solo":false,"visible":true,"offset":0,"offset_by_hand":false,"follows_original":true,"key":null,"note_matches":[],"analysis":{{"frames":"{FRAMES_HEX}","next_note_id":3,"phrases":["{first_hash}","{second_hash}"]}}}}"#
    )
}

/// 解析結果を持つ歌ってみたボーカル (2 音符・2 フレーズ)、`phrases` が空の解析結果を持つ歌ってみたボーカル、
/// 解析結果を持たないカラオケの 3 トラックのドキュメント。
fn three_track_document() -> Document {
    let karaoke = Track {
        role: TrackRole::Karaoke,
        ..track(3, 0xaa, "karaoke", 0.0)
    };
    Document::from_parts(
        vec![
            Arc::new(cover_with(1, "vocal", Some(two_phrase_analysis()))),
            Arc::new(cover_with(2, "empty", Some(analysis_of(Vec::new(), 1)))),
            Arc::new(karaoke),
        ],
        TrackId(4),
    )
}

/// 新しい一時フォルダの `song.voxproj` に、保存形式の版 10 で書く。 一時フォルダとプロジェクトのフォルダを返す。
#[track_caller]
fn save_to_new_dir(label: &str, data: &ProjectData, history: &HistoryData) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    let result = write_project_v10(&dir, data, history, &RealFileOps);
    assert_eq!(result, Ok(()), "保存できる");
    (tmp, dir)
}

/// `save_to_new_dir` の今の版 (14) の形。 版 12 以下で書くと、開くときの移行が `follows_original` を `true` に置き換える。
#[track_caller]
fn save_to_new_dir_v14(
    label: &str,
    data: &ProjectData,
    history: &HistoryData,
) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    let result = write_project(&dir, data, history, &RealFileOps, 14);
    assert_eq!(result, Ok(()), "保存できる");
    (tmp, dir)
}

#[test]
fn v2_project_json_has_the_documented_analysis_keys() {
    let document = three_track_document();
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    let tmp = TempDir::new("v1-keys");
    let dir = tmp.path().join("song.voxproj");
    let result = write_project_v10(&dir, &project_with(document), &history, &RealFileOps);
    assert_eq!(result, Ok(()), "保存できる");

    let project = read_json(&dir, "project.json");
    assert_eq!(project["schema_version"], json!(10));
    assert_eq!(
        history_header(&dir),
        vec![
            0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x0A, 0x00, 0x00, 0x00
        ]
    );
    let base = |id: u64, role: &str, name: &str| {
        json!({
            "id": id, "role": role, "source": HASH_AA, "name": name,
            "volume_db": 0.0, "pan": 0.0, "fade_in": 0, "fade_out": 0,
            "mute": false, "solo": false, "visible": true, "offset": 0,
            "offset_by_hand": false, "follows_original": true, "key": null, "note_matches": []
        })
    };
    let with_analysis = |mut track: Value, analysis: Value| {
        track["analysis"] = analysis;
        track
    };
    let expected = json!({
        "next_track_id": 4,
        "key": { "detected": null, "manual": null },
        "tempo": {
            "origin": { "track": 3, "seconds": null },
            "detected": null, "manual": null, "time_signature": "4/4"
        },
        "analyzed_karaoke": null,
        "auto_pitch": null,
        "transpose_semitones": null,
        "song_maps": [],
        "tracks": [
            with_analysis(base(1, "CoverVocal", "vocal"), json!({
                "frames": FRAMES_HEX,
                "next_note_id": 3,
                "phrases": [
                    { "notes": [ note1_json() ] },
                    { "notes": [ note2_json() ] }
                ]
            })),
            with_analysis(base(2, "CoverVocal", "empty"), json!({
                "frames": FRAMES_HEX,
                "next_note_id": 1,
                "phrases": []
            })),
            with_analysis(base(3, "Karaoke", "karaoke"), Value::Null)
        ]
    });
    assert_eq!(project["document"], expected);

    // 各トラックの最後のキーが `analysis` (キーの順は表の順)
    let text = String::from_utf8(read_bytes(&dir.join("project.json"))).expect("UTF-8");
    assert_eq!(
        text.matches("\"key\": null,\n        \"note_matches\": [],\n        \"analysis\": ")
            .count(),
        3
    );
    assert_eq!(text.matches("\"analysis\"").count(), 3);
    assert!(
        text.contains("\"analysis\": null\n      }"),
        "カラオケは null"
    );
    assert!(
        text.contains("\"phrases\": []\n        }"),
        "空の解析結果は phrases が空の配列"
    );
}

#[test]
fn v2_round_trip_restores_notes_phrases_and_history() {
    let document = three_track_document();
    // 版 0: 解析結果なし、版 1: 現在の版 (音符・フレーズ・空の解析結果を含む)
    let before = Document::from_parts(
        vec![
            Arc::new(cover_with(1, "vocal", None)),
            Arc::new(cover_with(2, "empty", None)),
            document.tracks()[2].clone(),
        ],
        TrackId(4),
    );
    let history = HistoryData {
        versions: vec![before, document.clone()],
        current: 1,
    };
    let data = project_with(document);
    let (_tmp, dir) = save_to_new_dir("v2-round-trip", &data, &history);

    let opened = open_ok(&dir);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
}

fn analysis_of_first_track(document: &Document) -> VocalAnalysis {
    assert!(!document.tracks().is_empty(), "トラックがある");
    assert!(document.tracks()[0].analysis.is_some(), "解析結果がある");
    document.tracks()[0].analysis.clone().unwrap()
}

#[test]
fn history_writes_an_unchanged_phrase_once_and_shares_it_on_read() {
    let first = phrase_of(vec![note1()]);
    // 2 番目のフレーズの音符 2 の `center.manual` だけが違う 2 つの版
    let edited_note2 = Note {
        center: Layered {
            base: Cents(7100.0),
            auto: None,
            manual: Some(Cents(7050.0)),
        },
        ..note2()
    };
    let version =
        |second: Arc<Phrase>| doc_with_analysis(Some(analysis_of(vec![first.clone(), second], 3)));
    let history = HistoryData {
        versions: vec![
            version(phrase_of(vec![note2()])),
            version(phrase_of(vec![edited_note2])),
        ],
        current: 1,
    };
    let data = project_with(history.versions[1].clone());
    let (_tmp, dir) = save_to_new_dir("v3", &data, &history);

    let written = read_history_json(&dir);
    assert!(written["phrases"].is_object(), "phrases がある");
    assert_eq!(
        written["phrases"].as_object().expect("オブジェクト").len(),
        3,
        "変わらないフレーズ 1 つと、変わったフレーズ 2 通り"
    );
    assert_eq!(
        written["tracks"].as_object().expect("オブジェクト").len(),
        2
    );

    let opened = open_ok(&dir);
    assert!(opened.history.is_some(), "{HISTORY_CORRUPT}");
    let read = opened.history.unwrap();
    assert_eq!(read, history);
    let phrases_of = |version: usize| analysis_of_first_track(&read.versions[version]).phrases;
    let (older, newer) = (phrases_of(0), phrases_of(1));
    assert!(
        Arc::ptr_eq(&older[0], &newer[0]),
        "変わらないフレーズは同じ Arc"
    );
    assert!(
        !Arc::ptr_eq(&older[1], &newer[1]),
        "変わったフレーズは別の Arc"
    );
}

#[test]
fn phrase_and_track_hashes_are_the_blake3_of_their_compact_json() {
    let document = doc_with_analysis(Some(two_phrase_analysis()));
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    let (_tmp, dir) = save_to_new_dir("v4", &project_with(document), &history);

    let first_text = phrase_text(NOTE1_TEXT);
    let second_text = phrase_text(NOTE2_TEXT);
    let first_hash = blake3_hex(&first_text);
    let second_hash = blake3_hex(&second_text);
    let track_text = track_text_with_two_phrases(&first_hash, &second_hash);
    let track_hash = blake3_hex(&track_text);

    let bytes = read_bytes(&dir.join("history.bin"));
    let body = String::from_utf8(bytes[12..].to_vec()).expect("UTF-8");
    for text in [&first_text, &second_text, &track_text] {
        assert!(body.contains(text.as_str()), "{text} が書かれる: {body}");
    }
    let parse = |text: &str| parse_json(text.as_bytes());
    let expected = json!({
        "phrases": {
            first_hash.clone(): parse(&first_text),
            second_hash.clone(): parse(&second_text)
        },
        "tracks": { track_hash.clone(): parse(&track_text) },
        "versions": [ unestimated_fields(json!({ "next_track_id": 2, "tracks": [ track_hash ] })) ],
        "current": 0
    });
    assert_eq!(read_history_json(&dir), expected);
}

/// 解析結果を持つトラック 1 つ (2 音符・2 フレーズ) の版 4 の保存の golden。
#[test]
fn p3_golden_bytes_of_a_track_with_analysis() {
    let first_text = phrase_text(NOTE1_TEXT);
    let second_text = phrase_text(NOTE2_TEXT);
    let first_hash = blake3_hex(&first_text);
    let second_hash = blake3_hex(&second_text);
    let track_text = track_text_with_two_phrases(&first_hash, &second_hash);
    let track_hash = blake3_hex(&track_text);
    // `phrases` は鍵 (ハッシュ) の昇順
    let mut phrases = [(first_hash, first_text), (second_hash, second_text)];
    phrases.sort();
    let phrase_entries: Vec<String> = phrases
        .iter()
        .map(|(hash, text)| format!("\"{hash}\":{text}"))
        .collect();
    let history = format!(
        "{{\"phrases\":{{{}}},\"tracks\":{{\"{track_hash}\":{track_text}}},\"versions\":[{{\"next_track_id\":2,\"tracks\":[\"{track_hash}\"],\"key\":{{\"detected\":null,\"manual\":null}},\"tempo\":{{\"origin\":{{\"track\":null,\"seconds\":0.0}},\"detected\":null,\"manual\":null,\"time_signature\":\"4/4\"}},\"analyzed_karaoke\":null,\"auto_pitch\":null,\"transpose_semitones\":null,\"song_maps\":[]}}],\"current\":0}}",
        phrase_entries.join(",")
    );
    assert_golden(
        golden_project(
            vec![source_aa()],
            doc_with_analysis(Some(two_phrase_analysis())),
        ),
        GOLDEN_TRACK_WITH_ANALYSIS_PROJECT,
        &history,
    );
}

const GOLDEN_TRACK_WITH_ANALYSIS_PROJECT: &str = r#"{
  "schema_version": 14,
  "sources": [
    {
      "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "path": "C:\\audio\\vocal.wav",
      "sample_rate": 48000,
      "channels": 1,
      "frames": 48000,
      "generated": null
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
        "offset": 0,
        "offset_by_hand": false,
        "follows_original": true,
        "key": null,
        "note_matches": [],
        "analysis": {
          "frames": "abababababababababababababababababababababababababababababababab",
          "next_note_id": 3,
          "phrases": [
            {
              "notes": [
                {
                  "id": 1,
                  "src_start": 4800,
                  "src_end": 9600,
                  "center": {
                    "base": 6900.0,
                    "auto": null,
                    "manual": null
                  },
                  "modulation_scale": {
                    "base": 1.0,
                    "auto": null,
                    "manual": null
                  },
                  "drift_scale": {
                    "base": 1.0,
                    "auto": null,
                    "manual": null
                  },
                  "gain_db": {
                    "base": 0.0,
                    "auto": null,
                    "manual": null
                  },
                  "confidence": 0.75,
                  "tags": [
                    "Vibrato"
                  ],
                  "timing": {
                    "base": {
                      "start": 4800,
                      "len": 4800
                    },
                    "quantize": null,
                    "original": null,
                    "manual": null
                  },
                  "curve_override": null,
                  "muted": false,
                  "boundaries_edited": false,
                  "pitch_correction_held": false
                }
              ]
            },
            {
              "notes": [
                {
                  "id": 2,
                  "src_start": 14400,
                  "src_end": 19200,
                  "center": {
                    "base": 7100.0,
                    "auto": null,
                    "manual": 7000.0
                  },
                  "modulation_scale": {
                    "base": 1.0,
                    "auto": null,
                    "manual": null
                  },
                  "drift_scale": {
                    "base": 1.0,
                    "auto": null,
                    "manual": null
                  },
                  "gain_db": {
                    "base": 0.0,
                    "auto": null,
                    "manual": null
                  },
                  "confidence": 0.5,
                  "tags": [
                    "Scoop",
                    "Fall"
                  ],
                  "timing": {
                    "base": {
                      "start": 14400,
                      "len": 4800
                    },
                    "quantize": null,
                    "original": null,
                    "manual": {
                      "start": 14000,
                      "len": 5000
                    }
                  },
                  "curve_override": null,
                  "muted": false,
                  "boundaries_edited": false,
                  "pitch_correction_held": false
                }
              ]
            }
          ]
        }
      }
    ],
    "key": {
      "detected": null,
      "manual": null
    },
    "tempo": {
      "origin": {
        "track": null,
        "seconds": 0.0
      },
      "detected": null,
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": null,
    "auto_pitch": null,
    "transpose_semitones": null,
    "song_maps": []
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
  },
  "pitch_marks": [],
  "vocal_alignments": [],
  "song_alignments": []
}"#;

// ---- V7: 読むときの検査 ----

/// トラックの JSON (フレーズを埋め込んだ形) を書き換える関数。
type TrackEdit = Box<dyn Fn(&mut Value)>;

fn edit_case(label: impl Into<String>, edit: impl Fn(&mut Value) + 'static) -> (String, TrackEdit) {
    (label.into(), Box::new(edit))
}

/// 検査の土台にする解析結果: 音符 1 のフレーズ、音符 2 のフレーズ。 `next_note_id` は 10。
fn checked_analysis() -> VocalAnalysis {
    analysis_of(vec![phrase_of(vec![note1()]), phrase_of(vec![note2()])], 10)
}

/// 土台の解析結果を持つトラック 1 つを保存し、`project.json` の最初のトラックを `edit` で書き換えて開く。
/// `history.bin` は書き換えない (書き換えた `project.json` と食い違うので読まれない)。
fn open_project_with_track_edit(
    label: &str,
    edit: &dyn Fn(&mut Value),
) -> Result<OpenedProject, OpenError> {
    let document = doc_with_analysis(Some(checked_analysis()));
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    let (_tmp, dir) = save_to_new_dir(label, &project_with(document), &history);
    edit_json(&dir, "project.json", |project| {
        edit(&mut project["document"]["tracks"][0])
    });
    open(&dir)
}

/// 版 0 (土台の解析結果を持つ) と現在の版 1 (解析結果なし) の履歴を保存し、`history.bin` の版 0 の最初のトラックだけを
/// `edit` で書き換えて開く。 現在の版 (`project.json`) は書き換えない。 書き換えは、フレーズをトラックに埋め込んだ形で行い、
/// 終わったらフレーズを `phrases` に戻す (読むときは鍵を名前としてしか使わない)。
fn open_history_with_track_edit(label: &str, edit: &dyn Fn(&mut Value)) -> OpenedProject {
    let history = HistoryData {
        versions: vec![
            doc_with_analysis(Some(checked_analysis())),
            doc_with_analysis(None),
        ],
        current: 1,
    };
    let (_tmp, dir) = save_to_new_dir(label, &project_with(history.versions[1].clone()), &history);
    edit_older_history_track(&dir, 10, edit);
    open_ok(&dir)
}

/// `dir` の `history.bin` の版 0 の最初のトラックを `edit` で書き換え、版 `version` の見出しで書き戻す。
fn edit_older_history_track(dir: &Path, version: u32, edit: &dyn Fn(&mut Value)) {
    let mut written = read_history_json(dir);
    let key = written["versions"][0]["tracks"][0]
        .as_str()
        .expect("鍵")
        .to_string();
    let mut track = written["tracks"][key.as_str()].clone();
    if let Some(hashes) = track
        .pointer("/analysis/phrases")
        .and_then(Value::as_array)
        .cloned()
    {
        let inline: Vec<Value> = hashes
            .iter()
            .map(|hash| written["phrases"][hash.as_str().expect("鍵")].clone())
            .collect();
        *track.pointer_mut("/analysis/phrases").expect("phrases") = Value::Array(inline);
    }
    edit(&mut track);
    if let Some(phrases) = track
        .pointer_mut("/analysis/phrases")
        .and_then(Value::as_array_mut)
    {
        for (index, phrase) in phrases.iter_mut().enumerate() {
            if phrase.is_object() {
                let name = format!("edited-{index}");
                written["phrases"][name.as_str()] = phrase.take();
                *phrase = Value::String(name);
            }
        }
    }
    written["tracks"]["edited"] = track;
    written["versions"][0]["tracks"][0] = json!("edited");
    write_history(dir, version, &written);
}

fn note_of(track: &mut Value, phrase: usize, note: usize) -> &mut Value {
    &mut track["analysis"]["phrases"][phrase]["notes"][note]
}

fn push_note(track: &mut Value, phrase: usize, id: u64, src_start: u64, src_end: u64) {
    let mut note = note1_json();
    note["id"] = json!(id);
    note["src_start"] = json!(src_start);
    note["src_end"] = json!(src_end);
    track["analysis"]["phrases"][phrase]["notes"]
        .as_array_mut()
        .expect("配列")
        .push(note);
}

/// `invalid_analysis_cases` のうち、役割を替える例の名前。
const NO_ANALYSIS_ROLE_CASE: &str = "解析結果を持てない役割 (カラオケ音源) の解析結果";

fn invalid_analysis_cases() -> Vec<(String, TrackEdit)> {
    let mut cases = vec![
        edit_case(NO_ANALYSIS_ROLE_CASE, |t| t["role"] = json!("Karaoke")),
        edit_case("next_note_id が負", |t| {
            t["analysis"]["next_note_id"] = json!(-1)
        }),
        edit_case("next_note_id が整数でない", |t| {
            t["analysis"]["next_note_id"] = json!(2.5)
        }),
        edit_case("phrases がオブジェクト", |t| {
            t["analysis"]["phrases"] = json!({})
        }),
        edit_case("phrases が null", |t| {
            t["analysis"]["phrases"] = Value::Null
        }),
        edit_case("フレーズが配列", |t| {
            t["analysis"]["phrases"][0] = json!([note1_json()])
        }),
        edit_case("notes が空のフレーズ", |t| {
            t["analysis"]["phrases"][0]["notes"] = json!([])
        }),
        edit_case("notes がオブジェクト", |t| {
            t["analysis"]["phrases"][0]["notes"] = json!({})
        }),
        edit_case("音符が配列", |t| {
            *note_of(t, 0, 0) = json!([1, 4800, 9600])
        }),
        edit_case("src_start と src_end が等しい", |t| {
            note_of(t, 0, 0)["src_start"] = json!(9600)
        }),
        edit_case("src_start が src_end より大きい", |t| {
            note_of(t, 0, 0)["src_start"] = json!(9601)
        }),
        edit_case("src_start が負", |t| {
            note_of(t, 0, 0)["src_start"] = json!(-1)
        }),
        edit_case("src_end が整数でない", |t| {
            note_of(t, 0, 0)["src_end"] = json!(9600.5)
        }),
        edit_case(
            "src_end がソースのフレーム数より 1 大きい",
            |t| note_of(t, 1, 0)["src_end"] = json!(48001),
        ),
        edit_case("同じフレーズの中で 1 フレーム重なる", |t| {
            push_note(t, 0, 3, 9599, 10000)
        }),
        edit_case("同じフレーズの中で順が逆", |t| {
            push_note(t, 0, 3, 100, 200)
        }),
        edit_case("フレーズをまたいで順が逆", |t| {
            note_of(t, 1, 0)["src_start"] = json!(0);
            note_of(t, 1, 0)["src_end"] = json!(4000);
        }),
        edit_case("フレーズをまたいで 1 フレーム重なる", |t| {
            note_of(t, 1, 0)["src_start"] = json!(9599);
            note_of(t, 1, 0)["src_end"] = json!(12000);
        }),
        edit_case("id が 0", |t| note_of(t, 0, 0)["id"] = json!(0)),
        edit_case("id が負", |t| note_of(t, 0, 0)["id"] = json!(-1)),
        edit_case("フレーズをまたいで id が重なる", |t| {
            note_of(t, 1, 0)["id"] = json!(1)
        }),
        edit_case("同じフレーズの中で id が重なる", |t| {
            push_note(t, 0, 1, 10000, 11000)
        }),
        edit_case("id が next_note_id と等しい", |t| {
            note_of(t, 1, 0)["id"] = json!(10)
        }),
        edit_case("id が next_note_id より大きい", |t| {
            note_of(t, 1, 0)["id"] = json!(11)
        }),
        edit_case("timing.base.len が 0", |t| {
            note_of(t, 0, 0)["timing"]["base"]["len"] = json!(0)
        }),
        edit_case("timing.base.len が負", |t| {
            note_of(t, 0, 0)["timing"]["base"]["len"] = json!(-1)
        }),
        edit_case("timing.manual.len が 0", |t| {
            note_of(t, 1, 0)["timing"]["manual"]["len"] = json!(0)
        }),
        edit_case("timing.manual が数", |t| {
            note_of(t, 1, 0)["timing"]["manual"] = json!(1)
        }),
        edit_case("timing.base が配列", |t| {
            note_of(t, 0, 0)["timing"]["base"] = json!([4800, 4800])
        }),
        edit_case("quantize が数", |t| {
            note_of(t, 0, 0)["timing"]["quantize"] = json!(1)
        }),
        edit_case("quantize に len がない", |t| {
            note_of(t, 0, 0)["timing"]["quantize"] = json!({ "start": 4800 })
        }),
        edit_case("original が null でない", |t| {
            note_of(t, 0, 0)["timing"]["original"] = json!({})
        }),
        edit_case(
            "curve_override が数 (null でも配列でもない)",
            |t| note_of(t, 0, 0)["curve_override"] = json!(0),
        ),
        edit_case("confidence が null", |t| {
            note_of(t, 0, 0)["confidence"] = Value::Null
        }),
        edit_case("confidence が文字列", |t| {
            note_of(t, 0, 0)["confidence"] = json!("0.5")
        }),
        edit_case("muted が真偽値でない", |t| {
            note_of(t, 0, 0)["muted"] = json!(1)
        }),
        edit_case("tags が文字列", |t| {
            note_of(t, 0, 0)["tags"] = json!("Vibrato")
        }),
        edit_case("tags の要素が文字列でない", |t| {
            note_of(t, 0, 0)["tags"] = json!([1])
        }),
        edit_case("frames が数", |t| t["analysis"]["frames"] = json!(1)),
    ];
    for bad in [
        "a".repeat(63),
        "a".repeat(65),
        "AB".repeat(32),
        format!("{}g", "a".repeat(63)),
    ] {
        cases.push(edit_case(format!("frames が {bad}"), move |t| {
            t["analysis"]["frames"] = json!(bad.clone())
        }));
    }
    for layer in ["center", "modulation_scale", "drift_scale", "gain_db"] {
        cases.push(edit_case(
            // `center` は範囲の外 (`center.base` は 6900 なので 1.0 は 1200 セントより遠い)、ほかの層は `null` でない
            format!("{layer}.auto が 1.0 (center は範囲の外、ほかの層は null でない)"),
            move |t| note_of(t, 0, 0)[layer]["auto"] = json!(1.0),
        ));
        cases.push(edit_case(format!("{layer}.base が null"), move |t| {
            note_of(t, 0, 0)[layer]["base"] = Value::Null
        }));
        cases.push(edit_case(format!("{layer}.base が文字列"), move |t| {
            note_of(t, 0, 0)[layer]["base"] = json!("1.0")
        }));
        cases.push(edit_case(
            format!("{layer}.manual が文字列"),
            move |t| note_of(t, 0, 0)[layer]["manual"] = json!("1.0"),
        ));
        cases.push(edit_case(format!("{layer} が配列"), move |t| {
            note_of(t, 0, 0)[layer] = json!([1.0, null, null])
        }));
    }
    cases
}

#[test]
fn each_invalid_analysis_value_cannot_be_opened() {
    // 対照: 書き換えない土台は開け、履歴も読める
    let control = open_project_with_track_edit("v7-control", &|_| {});
    assert!(control.is_ok(), "{control:?}");
    let control = open_history_with_track_edit("v7-history-control", &|_| {});
    assert!(control.history.is_some(), "{HISTORY_CORRUPT}");

    let cases = invalid_analysis_cases();
    assert_eq!(cases.len(), 39 + 4 + 4 * 5);
    for (label, edit) in &cases {
        // project.json の不正は「開けない」
        let result = open_project_with_track_edit("v7-project", edit.as_ref());
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
        // history.bin の不正 (現在の版以外の版にだけある) は「編集履歴を読み込めなかった」
        let opened = open_history_with_track_edit("v7-history", edit.as_ref());
        assert_eq!(volume_of(&opened), 0.0, "{label}");
        assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
    }
}

#[test]
fn a_history_track_that_references_an_unknown_phrase_drops_the_history() {
    let opened = open_history_with_track_edit("v7-unknown-phrase", &|t| {
        t["analysis"]["phrases"][0] = json!(HASH_ZERO)
    });
    assert_eq!(volume_of(&opened), 0.0);
    assert_eq!(opened.history, None, "{HISTORY_CORRUPT}");
}

/// 解析結果を (project.json から、history.bin の版 0 から) 読む。 どちらも開けることを確かめる。
fn read_analysis_both_ways(label: &str, edit: &dyn Fn(&mut Value)) -> [VocalAnalysis; 2] {
    let from_project = open_project_with_track_edit(label, edit);
    assert!(from_project.is_ok(), "{label}: {from_project:?}");
    let from_project = analysis_of_first_track(&from_project.unwrap().project.document);
    let from_history = open_history_with_track_edit(label, edit);
    assert!(from_history.history.is_some(), "{label}: {HISTORY_CORRUPT}");
    let from_history = analysis_of_first_track(&from_history.history.unwrap().versions[0]);
    [from_project, from_history]
}

#[test]
fn the_boundary_values_of_an_analysis_open() {
    // src_end がソースのフレーム数 (48000) に等しい
    for analysis in read_analysis_both_ways("v7-src-end", &|t| {
        note_of(t, 1, 0)["src_end"] = json!(48000)
    }) {
        assert_eq!(analysis.phrases[1].notes()[0].src.end, SourceFrame(48000));
    }
    // 前の音符の終わりと次の音符の始まりが接する (フレーズをまたぐ)
    for analysis in read_analysis_both_ways("v7-touching", &|t| {
        note_of(t, 1, 0)["src_start"] = json!(9600)
    }) {
        assert_eq!(analysis.phrases[1].notes()[0].src.start, SourceFrame(9600));
    }
    // id が next_note_id - 1
    for analysis in read_analysis_both_ways("v7-id", &|t| note_of(t, 1, 0)["id"] = json!(9)) {
        assert_eq!(analysis.phrases[1].notes()[0].id, NoteId(9));
    }
    // len が 1
    for analysis in read_analysis_both_ways("v7-len", &|t| {
        note_of(t, 0, 0)["timing"]["base"]["len"] = json!(1);
        note_of(t, 1, 0)["timing"]["manual"]["len"] = json!(1);
    }) {
        assert_eq!(
            analysis.phrases[0].notes()[0].timing.base.len,
            FrameCount(1)
        );
        assert_eq!(
            analysis.phrases[1].notes()[0]
                .timing
                .manual
                .map(|span| span.len),
            Some(FrameCount(1))
        );
    }
    // phrases が空の配列
    for analysis in read_analysis_both_ways("v7-empty", &|t| t["analysis"]["phrases"] = json!([])) {
        assert!(analysis.phrases.is_empty());
        assert_eq!(analysis.next_note_id, NoteId(10));
    }
    // manual の null は手動値なし
    for analysis in read_analysis_both_ways("v7-manual-null", &|t| {
        note_of(t, 1, 0)["center"]["manual"] = Value::Null;
        note_of(t, 1, 0)["timing"]["manual"] = Value::Null;
    }) {
        let note = &analysis.phrases[1].notes()[0];
        assert_eq!(note.center.manual, None);
        assert_eq!(note.timing.manual, None);
    }
}

#[test]
fn confidence_outside_zero_to_one_is_clamped_to_the_edge() {
    for (written, expected) in [
        (1.5, 1.0),
        (-0.5, 0.0),
        (0.0, 0.0),
        (1.0, 1.0),
        (1.0000000000000002, 1.0),
        (-0.0000000000000001, 0.0),
    ] {
        for analysis in read_analysis_both_ways("v7-confidence", &|t| {
            note_of(t, 0, 0)["confidence"] = json!(written)
        }) {
            let confidence = analysis.phrases[0].notes()[0].confidence;
            assert_eq!(confidence, expected, "{written}");
            assert_eq!(analysis.phrases[1].notes()[0].confidence, 0.5);
        }
    }
}

#[test]
fn unknown_keys_and_unknown_tags_in_an_analysis_are_ignored() {
    for analysis in read_analysis_both_ways("v7-unknown", &|t| {
        t["analysis"]["extra"] = json!(1);
        t["analysis"]["phrases"][0]["extra"] = json!([1]);
        let note = note_of(t, 0, 0);
        note["extra"] = json!("x");
        note["center"]["extra"] = json!(null);
        note["timing"]["extra"] = json!(1);
        note["timing"]["base"]["extra"] = json!(1);
        note["tags"] = json!(["Vibrato", "Unknown"]);
    }) {
        let note = &analysis.phrases[0].notes()[0];
        assert_eq!(note.tags, BTreeSet::from([ExpressionTag::Vibrato]));
        assert_eq!(analysis, checked_analysis());
    }
}

fn layer_pointer(layer: &str) -> &'static str {
    match layer {
        "center" => "/analysis/phrases/0/notes/0/center",
        "modulation_scale" => "/analysis/phrases/0/notes/0/modulation_scale",
        "drift_scale" => "/analysis/phrases/0/notes/0/drift_scale",
        _ => "/analysis/phrases/0/notes/0/gain_db",
    }
}

#[test]
fn every_required_analysis_key_is_required() {
    let mut cases: Vec<(&str, &str)> = vec![
        ("", "analysis"),
        ("/analysis", "frames"),
        ("/analysis", "next_note_id"),
        ("/analysis", "phrases"),
        ("/analysis/phrases/0", "notes"),
    ];
    for key in [
        "id",
        "src_start",
        "src_end",
        "center",
        "modulation_scale",
        "drift_scale",
        "gain_db",
        "confidence",
        "tags",
        "timing",
        "curve_override",
        "muted",
        "boundaries_edited",
        "pitch_correction_held",
    ] {
        cases.push(("/analysis/phrases/0/notes/0", key));
    }
    for layer in ["center", "modulation_scale", "drift_scale", "gain_db"] {
        for key in ["base", "auto", "manual"] {
            cases.push((layer_pointer(layer), key));
        }
    }
    for key in ["base", "quantize", "original", "manual"] {
        cases.push(("/analysis/phrases/0/notes/0/timing", key));
    }
    for key in ["start", "len"] {
        cases.push(("/analysis/phrases/0/notes/0/timing/base", key));
        cases.push(("/analysis/phrases/1/notes/0/timing/manual", key));
    }
    assert_eq!(cases.len(), 5 + 14 + 4 * 3 + 4 + 4);
    for (pointer, key) in cases {
        let label = format!("{pointer}/{key} がない");
        let remove = |t: &mut Value| {
            let object = t
                .pointer_mut(pointer)
                .and_then(Value::as_object_mut)
                .unwrap_or_else(|| panic!("{pointer} はオブジェクト"));
            assert!(object.remove(key).is_some(), "{pointer} に {key} がある");
        };
        let result = open_project_with_track_edit("required-project", &remove);
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
        let opened = open_history_with_track_edit("required-history", &remove);
        assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
    }
}

// ---- V8: 版 1 のファイルの移行 ----

/// 版 2・版 3・版 4 で保存したファイルを版 1 の形にする (`analysis` と `pitch_marks` のキーと `history.bin` の `phrases` を除き、
/// `schema_version` とヘッダーの版を 1 にする)。 解析結果を持たないドキュメントでだけ使う。
fn downgrade_to_v1(dir: &Path) {
    edit_json(dir, "project.json", |project| {
        project["schema_version"] = json!(1);
        // 版 3 で加わった `pitch_marks` も除く (版 1 にはない)
        project.as_object_mut().unwrap().remove("pitch_marks");
        for track in project["document"]["tracks"]
            .as_array_mut()
            .expect("tracks は配列")
        {
            assert_eq!(track["analysis"], Value::Null, "解析結果を持たない");
            assert!(track.as_object_mut().unwrap().remove("analysis").is_some());
        }
    });
    let mut history = read_history_json(dir);
    assert_eq!(history["phrases"], json!({}), "フレーズを持たない");
    assert!(history.as_object_mut().unwrap().remove("phrases").is_some());
    for track in history["tracks"]
        .as_object_mut()
        .expect("tracks はオブジェクト")
        .values_mut()
    {
        assert!(track.as_object_mut().unwrap().remove("analysis").is_some());
    }
    write_history(dir, 1, &history);
}

#[test]
fn a_v1_project_opens_without_analysis_and_saves_as_v6() {
    let tmp = TempDir::new("v8");
    let dir = tmp.path().join("song.voxproj");
    let history = history_of(&[0.0, 1.0], 1);
    let result = write_project_v10(&dir, &project_with(doc(1.0)), &history, &RealFileOps);
    assert_eq!(result, Ok(()));
    strip_key_and_auto_pitch(&dir);
    downgrade_to_v1(&dir);
    // 前提: 版 1 の形になっている
    let project = read_json(&dir, "project.json");
    assert_eq!(project["schema_version"], json!(1));
    assert!(project["document"]["tracks"][0].get("analysis").is_none());
    assert_eq!(&history_header(&dir)[8..], &[1, 0, 0, 0]);
    assert!(project.get("pitch_marks").is_none());
    assert!(read_history_json(&dir).get("phrases").is_none());

    let opened = open_ok(&dir);
    assert!(
        opened
            .project
            .document
            .tracks()
            .iter()
            .all(|track| track.analysis.is_none())
    );
    assert_eq!(opened.history, Some(history.clone()));
    // Undo で前の版に戻れる
    let read = opened.history.clone().expect("編集履歴を読める");
    assert_eq!(read.current, 1);
    assert_eq!(read.versions[read.current - 1].tracks()[0].volume_db, 0.0);

    // 保存すると版 10 で書かれる
    let resaved = tmp.path().join("resaved.voxproj");
    let result = write_project_v10(&resaved, &opened.project, &read, &RealFileOps);
    assert_eq!(result, Ok(()));
    assert_eq!(
        read_json(&resaved, "project.json")["schema_version"],
        json!(10)
    );
    assert_eq!(
        read_json(&resaved, "project.json")["pitch_marks"],
        json!([])
    );
    assert_eq!(&history_header(&resaved)[8..], &[10, 0, 0, 0]);
    assert!(read_json(&resaved, "project.json")["document"]["tracks"][0]["analysis"].is_null());
    assert!(read_history_json(&resaved)["phrases"].is_object());
    let reopened = open_ok(&resaved);
    assert_eq!(reopened.project, opened.project);
    assert_eq!(reopened.history, Some(read));
}

#[test]
fn the_v1_to_v2_migrations_add_analysis_and_phrases() {
    let project = json!({
        "schema_version": 1,
        "document": {
            "next_track_id": 3,
            "tracks": [ { "id": 1 }, { "id": 2, "analysis": { "frames": "x" } }, 5 ]
        }
    });
    let migrated = migrate_project_v1_to_v2(project);
    assert_eq!(
        migrated["document"]["tracks"][0],
        json!({ "id": 1, "analysis": null })
    );
    assert_eq!(
        migrated["document"]["tracks"][1],
        json!({ "id": 2, "analysis": null }),
        "版 1 では未知のキーだった analysis は null にする"
    );
    assert_eq!(
        migrated["document"]["tracks"][2],
        json!(5),
        "オブジェクト以外はそのまま"
    );
    assert_eq!(migrated["document"]["next_track_id"], json!(3));

    let history = json!({
        "tracks": { "h1": { "id": 1 }, "h2": [1] },
        "versions": [ { "next_track_id": 2, "tracks": ["h1"] } ],
        "current": 0
    });
    let migrated = migrate_history_v1_to_v2(history);
    assert_eq!(
        migrated["tracks"]["h1"],
        json!({ "id": 1, "analysis": null })
    );
    assert_eq!(
        migrated["tracks"]["h2"],
        json!([1]),
        "オブジェクト以外はそのまま"
    );
    assert_eq!(migrated["phrases"], json!({}));
    assert_eq!(migrated["current"], json!(0));

    // 形が違うものはそのまま通す (読む側が不正として扱う)
    assert_eq!(migrate_project_v1_to_v2(json!(7)), json!(7));
    assert_eq!(migrate_history_v1_to_v2(json!([1])), json!([1]));
}

// ---- f030: 解析結果のファイル (A3〜A7、A9 のファイルの段) ----
// 期待値は feature doc (f030) の `### ファイルの形式`・`### 保存`・`### 開く・復旧` から手で書いた literal。
// ファイルの名前は、literal のバイト列の blake3 (blake3 クレート) で求める。

mod f030 {
    use super::*;
    use crate::analysis_file::decode_analysis_frames;
    use crate::project::{AnalysisLoad, read_project_analysis, write_project_with_analysis};
    use vox_model::{AnalysisFrames, FrameClass};

    /// 解析結果の違い (サンプルレートと、1 つ目のフレームの F0)。
    pub(super) type Spec = (u32, f64);

    /// 版 0 が参照する解析結果 F。
    pub(super) const F: Spec = (48000, 6900.0);
    /// 版 1 が参照する解析結果 G。
    pub(super) const G: Spec = (48000, 7000.0);

    /// 2 フレームのファイルの全バイトを、feature doc の表の順に literal の値から組み立てる。
    pub(super) fn bytes_of(spec: Spec) -> Vec<u8> {
        let (sample_rate, center) = spec;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXANLS1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&480u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&2u64.to_le_bytes());
        for f0 in [center, f64::NAN] {
            bytes.extend_from_slice(&f0.to_le_bytes());
        }
        for drift in [1.5, f64::NAN] {
            bytes.extend_from_slice(&drift.to_le_bytes());
        }
        for probability in [0.9f32, 0.1] {
            bytes.extend_from_slice(&probability.to_le_bytes());
        }
        for loudness in [-20.0f32, -30.0] {
            bytes.extend_from_slice(&loudness.to_le_bytes());
        }
        bytes.extend_from_slice(&[2u8, 1]);
        bytes
    }

    /// `bytes_of(spec)` と同じ値の `AnalysisFrames`。
    pub(super) fn frames_of(spec: Spec) -> Arc<AnalysisFrames> {
        let (sample_rate, center) = spec;
        let frames = AnalysisFrames::new(
            sample_rate,
            480,
            1,
            vec![Some(Cents(center)), None],
            vec![Some(Cents(1.5)), None],
            vec![0.9, 0.1],
            vec![-20.0, -30.0],
            vec![FrameClass::Voiced, FrameClass::Unvoiced],
        );
        assert!(frames.is_some(), "正しい列");
        Arc::new(frames.unwrap())
    }

    pub(super) fn hash_of(spec: Spec) -> AnalysisHash {
        AnalysisHash(*blake3::hash(&bytes_of(spec)).as_bytes())
    }

    fn hex_of(spec: Spec) -> String {
        blake3::hash(&bytes_of(spec)).to_hex().to_string()
    }

    /// 解析結果のファイルの名前 (`<64 桁の小文字の 16 進>.bin`)。
    pub(super) fn name_of(spec: Spec) -> String {
        format!("{}.bin", hex_of(spec))
    }

    pub(super) fn leaked(text: String) -> &'static str {
        Box::leak(text.into_boxed_str())
    }

    /// 保存する内容。 版 i のトラックが `specs[i]` の解析結果を参照し、現在の版は最後。
    pub(super) struct Built {
        pub(super) data: ProjectData,
        pub(super) history: HistoryData,
        pub(super) analysis: Vec<Arc<AnalysisFrames>>,
    }

    pub(super) fn build(specs: &[Spec]) -> Built {
        let versions: Vec<Document> = specs
            .iter()
            .map(|spec| {
                doc_with_analysis(Some(VocalAnalysis {
                    frames: hash_of(*spec),
                    ..two_phrase_analysis()
                }))
            })
            .collect();
        let current = versions.len() - 1;
        Built {
            data: project_with(versions[current].clone()),
            history: HistoryData { versions, current },
            analysis: specs.iter().map(|spec| frames_of(*spec)).collect(),
        }
    }

    pub(super) fn save(dir: &Path, built: &Built, fs: &dyn FileOps) -> Result<(), SaveError> {
        write_project_with_analysis(
            dir,
            &built.data,
            &built.history,
            &built.analysis,
            &[],
            fs,
            2,
        )
    }

    pub(super) fn analysis_dir(dir: &Path) -> PathBuf {
        dir.join("analysis")
    }

    pub(super) fn analysis_names(dir: &Path) -> Vec<String> {
        file_names(&analysis_dir(dir))
    }

    pub(super) fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    /// F と G を保存した一時フォルダ。
    pub(super) fn saved_f_g(label: &str) -> (TempDir, PathBuf) {
        let tmp = TempDir::new(label);
        let dir = tmp.path().join("song.voxproj");
        assert_eq!(save(&dir, &build(&[F, G]), &RealFileOps), Ok(()));
        (tmp, dir)
    }

    pub(super) fn open_with_analysis(
        dir: &Path,
        fs: &dyn FileOps,
    ) -> (OpenedProject, AnalysisLoad) {
        let mut opened = open_ok(dir);
        let load = read_project_analysis(dir, &mut opened, fs);
        (opened, load)
    }

    pub(super) fn first_track_analysis(opened: &OpenedProject) -> Option<AnalysisHash> {
        opened.project.document.tracks()[0]
            .analysis
            .as_ref()
            .map(|analysis| analysis.frames)
    }

    pub(super) fn entry(spec: Spec) -> (AnalysisHash, AnalysisFrames) {
        (hash_of(spec), (*frames_of(spec)).clone())
    }

    // ---- A3: 保存が書くファイル ----

    #[test]
    fn a3_save_writes_one_file_per_referenced_analysis_named_by_its_blake3() {
        let (_tmp, dir) = saved_f_g("f030-a3");
        assert_eq!(
            file_names(&dir),
            vec!["analysis", "history.bin", "project.json"]
        );
        assert_eq!(
            analysis_names(&dir),
            sorted(vec![name_of(F), name_of(G)]),
            "名前は blake3 の 64 桁の小文字の 16 進 + .bin"
        );
        assert_eq!(name_of(F).len(), 64 + ".bin".len());
        assert_eq!(
            read_bytes(&analysis_dir(&dir).join(name_of(F))),
            bytes_of(F)
        );
        assert_eq!(
            read_bytes(&analysis_dir(&dir).join(name_of(G))),
            bytes_of(G)
        );
    }

    #[test]
    fn a3_the_saved_project_reads_back_with_the_original_values() {
        let (_tmp, dir) = saved_f_g("f030-a3-read");
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert!(opened.history.is_some(), "編集履歴はそのまま");
        assert_eq!(first_track_analysis(&opened), Some(hash_of(G)));
        assert_eq!(load.frames, vec![entry(F), entry(G)], "版の順");
    }

    #[test]
    fn a3_write_project_without_analysis_is_the_same_as_an_empty_slice() {
        let tmp = TempDir::new("f030-a3-delegate");
        let (first, second) = (tmp.path().join("a"), tmp.path().join("b"));
        let built = build(&[F, G]);
        assert_eq!(
            write_project(&first, &built.data, &built.history, &RealFileOps, 2),
            Ok(())
        );
        assert_eq!(
            write_project_with_analysis(
                &second,
                &built.data,
                &built.history,
                &[],
                &[],
                &RealFileOps,
                2
            ),
            Ok(())
        );
        for name in ["project.json", "history.bin"] {
            assert_eq!(
                read_bytes(&first.join(name)),
                read_bytes(&second.join(name))
            );
        }
        assert_eq!(file_names(&first), vec!["history.bin", "project.json"]);
    }

    // ---- A4: 同じ名前のファイルは書かない ----

    #[test]
    fn a4_a_second_save_does_not_rewrite_the_existing_files() {
        let (_tmp, dir) = saved_f_g("f030-a4");
        let stamp = |spec: Spec| {
            let path = analysis_dir(&dir).join(name_of(spec));
            (
                std::fs::metadata(&path).unwrap().modified().unwrap(),
                read_bytes(&path),
            )
        };
        let before = (stamp(F), stamp(G));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let fs = FaultyFs::default();
        assert_eq!(save(&dir, &build(&[F, G]), &fs), Ok(()));
        assert_eq!((stamp(F), stamp(G)), before, "更新時刻もバイト列も同じ");
        let renamed: Vec<String> = fs.log().into_iter().map(|(_, name)| name).collect();
        assert!(
            !renamed.iter().any(|name| name.ends_with(".bin.tmp")
                && name != "history.bin.tmp"
                && name != "project.json.tmp"),
            "解析結果の .tmp を書いていない: {renamed:?}"
        );
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
    }

    #[test]
    fn a4_saving_to_another_folder_writes_both_files() {
        let (tmp, _dir) = saved_f_g("f030-a4-other");
        let other = tmp.path().join("copy.voxproj");
        assert_eq!(save(&other, &build(&[F, G]), &RealFileOps), Ok(()));
        assert_eq!(analysis_names(&other), sorted(vec![name_of(F), name_of(G)]));
        assert_eq!(
            read_bytes(&analysis_dir(&other).join(name_of(G))),
            bytes_of(G)
        );
    }

    #[test]
    fn a4_a_save_writes_only_the_missing_file() {
        let (_tmp, dir) = saved_f_g("f030-a4-missing");
        std::fs::remove_file(analysis_dir(&dir).join(name_of(F))).unwrap();
        let g_before = std::fs::metadata(analysis_dir(&dir).join(name_of(G)))
            .unwrap()
            .modified()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(save(&dir, &build(&[F, G]), &RealFileOps), Ok(()));
        assert_eq!(
            read_bytes(&analysis_dir(&dir).join(name_of(F))),
            bytes_of(F)
        );
        let g_after = std::fs::metadata(analysis_dir(&dir).join(name_of(G)))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(g_before, g_after);
    }

    // ---- A5: 保存の途中の失敗 ----

    /// 解析結果のフォルダの中の、`.bin.tmp` で終わるファイルか。
    pub(super) fn is_analysis_tmp(path: &Path) -> bool {
        path.parent()
            .is_some_and(|parent| is_named(parent, "analysis"))
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".bin.tmp"))
    }

    /// 保存の途中の失敗の差し込み。 (見出し、失敗させるファイル操作、保存済みの `history.bin` が要るか)。
    fn faults() -> Vec<(&'static str, FaultyFs, bool)> {
        let g_tmp = format!("{}.tmp", name_of(G));
        let g_tmp_for_create = g_tmp.clone();
        vec![
            (
                "解析結果の .bin.tmp の作成",
                FaultyFs::create_new_if(is_analysis_tmp),
                false,
            ),
            (
                "2 つ目の解析結果 (G) の .bin.tmp の作成",
                FaultyFs::create_new_if(move |path| is_named(path, &g_tmp_for_create)),
                false,
            ),
            (
                "2 つ目の解析結果 (G) の .bin.tmp の書き出し",
                FaultyFs::sync_all_of(leaked(g_tmp.clone())),
                false,
            ),
            (
                "2 つ目の解析結果 (G) のリネーム",
                FaultyFs::rename_from(leaked(g_tmp)),
                false,
            ),
            (
                "project.json.tmp の作成",
                FaultyFs::create_new_of("project.json.tmp"),
                false,
            ),
            (
                "history.bin.tmp のリネーム",
                FaultyFs::rename_from("history.bin.tmp"),
                false,
            ),
            (
                "project.json.tmp のリネーム",
                FaultyFs::rename_from("project.json.tmp"),
                false,
            ),
            (
                "history.bin の .bak への退避",
                FaultyFs::rename_from("history.bin"),
                true,
            ),
            (
                "project.json の .bak への退避",
                FaultyFs::rename_from("project.json"),
                true,
            ),
        ]
    }

    #[test]
    fn a5_a_failed_first_save_leaves_nothing_and_the_next_save_succeeds() {
        for (label, fs, needs_previous) in faults() {
            if needs_previous {
                continue;
            }
            let tmp = TempDir::new("f030-a5-first");
            let dir = tmp.path().join("song.voxproj");
            let built = build(&[F, G]);
            assert_eq!(
                save(&dir, &built, &fs),
                Err(SaveError::WriteFailed),
                "{label}"
            );
            assert_eq!(
                file_names(&dir),
                Vec::<String>::new(),
                "{label}: project.json・history.bin・analysis\\ のどれもない"
            );
            let removed: Vec<_> = fs
                .log()
                .into_iter()
                .filter(|(op, _)| *op == "remove_dir")
                .collect();
            assert_eq!(
                removed,
                vec![("remove_dir", "analysis".to_string())],
                "{label}: 作った analysis\\ を消す"
            );
            // 失敗を差し込まない次の保存は、保存先の確認で拒まれずに成功する
            assert_eq!(
                save(&dir, &built, &RealFileOps),
                Ok(()),
                "{label}: 次の保存"
            );
            assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
        }
    }

    #[test]
    fn a5_a_failed_save_keeps_the_previous_save_and_its_analysis_files() {
        for (label, fs, _) in faults() {
            let tmp = TempDir::new("f030-a5-previous");
            let dir = tmp.path().join("song.voxproj");
            assert_eq!(save(&dir, &build(&[F]), &RealFileOps), Ok(()));
            let project_before = read_bytes(&dir.join("project.json"));
            let history_before = read_bytes(&dir.join("history.bin"));

            assert_eq!(
                save(&dir, &build(&[F, G]), &fs),
                Err(SaveError::WriteFailed),
                "{label}"
            );
            assert_eq!(
                read_bytes(&dir.join("project.json")),
                project_before,
                "{label}"
            );
            assert_eq!(
                read_bytes(&dir.join("history.bin")),
                history_before,
                "{label}"
            );
            assert_eq!(
                file_names(&dir),
                vec!["analysis", "history.bin", "project.json"],
                "{label}: .tmp も .bak も残らない"
            );
            assert_eq!(
                analysis_names(&dir),
                vec![name_of(F)],
                "{label}: 前と同じファイルだけ"
            );
            assert!(
                !fs.log().iter().any(|(op, _)| *op == "remove_dir"),
                "{label}: 前からある analysis\\ は消さない"
            );
        }
    }

    #[test]
    fn a5_a_failed_save_after_a_save_without_analysis_removes_the_new_folder_and_files() {
        for (label, fs, _) in faults() {
            let tmp = TempDir::new("f030-a5-plain");
            let dir = tmp.path().join("song.voxproj");
            let plain = ProjectData {
                sources: vec![source_aa()],
                document: doc(0.0),
                view: ViewSettings::default(),
                pitch_marks: Vec::new(),
                vocal_alignments: Vec::new(),
                song_alignments: Vec::new(),
            };
            assert_eq!(
                write_project(&dir, &plain, &history_of(&[0.0], 0), &RealFileOps, 2),
                Ok(())
            );
            let project_before = read_bytes(&dir.join("project.json"));
            let history_before = read_bytes(&dir.join("history.bin"));

            assert_eq!(
                save(&dir, &build(&[F, G]), &fs),
                Err(SaveError::WriteFailed),
                "{label}"
            );
            assert_eq!(read_bytes(&dir.join("project.json")), project_before);
            assert_eq!(read_bytes(&dir.join("history.bin")), history_before);
            assert_eq!(
                file_names(&dir),
                vec!["history.bin", "project.json"],
                "{label}: analysis\\ も .tmp も .bak もない"
            );
        }
    }

    #[test]
    fn a5_a_rollback_that_cannot_remove_the_folder_still_reports_the_save_failure() {
        let tmp = TempDir::new("f030-a5-remove-dir");
        let dir = tmp.path().join("song.voxproj");
        let fs = FaultyFs {
            fail_rename_from: Some("project.json.tmp"),
            fail_remove_dir: true,
            ..FaultyFs::default()
        };
        assert_eq!(
            save(&dir, &build(&[F, G]), &fs),
            Err(SaveError::WriteFailed)
        );
        assert!(fs.log().contains(&("remove_dir", "analysis".to_string())));
        assert!(!dir.join("project.json").exists());
        assert!(!dir.join("history.bin").exists());
        assert_eq!(
            analysis_names(&dir),
            Vec::<String>::new(),
            "書いたファイルは消す"
        );
    }

    // ---- A6: 使われなくなったファイルの掃除 ----

    fn hex_of_byte(byte: &str) -> String {
        byte.repeat(32)
    }

    /// 掃除の対象になる 2 つ (参照されない `<64 桁の小文字>.bin` と `.bin.tmp`) と、対象にならない 5 つを置く。
    /// 戻り値は対象にならないものの名前。
    fn seed_analysis_dir(dir: &Path) -> Vec<String> {
        let folder = analysis_dir(dir);
        std::fs::create_dir_all(&folder).unwrap();
        write_bytes(&folder.join(format!("{}.bin", hex_of_byte("11"))), &[1]);
        write_bytes(&folder.join(format!("{}.bin.tmp", hex_of_byte("22"))), &[2]);
        let kept = vec![
            "notes.txt".to_string(),
            format!("{}.bin", "3".repeat(63)),
            format!("{}.bin", hex_of_byte("AB")),
            format!("{}.tmp", hex_of_byte("66")),
            "sub".to_string(),
        ];
        for name in &kept {
            if name == "sub" {
                std::fs::create_dir_all(folder.join("sub")).unwrap();
                write_bytes(
                    &folder
                        .join("sub")
                        .join(format!("{}.bin", hex_of_byte("55"))),
                    &[5],
                );
            } else {
                write_bytes(&folder.join(name), &[9]);
            }
        }
        kept
    }

    #[test]
    fn a6_a_save_removes_only_unreferenced_files_that_match_the_name_rule() {
        let tmp = TempDir::new("f030-a6");
        let dir = tmp.path().join("song.voxproj");
        assert_eq!(save(&dir, &build(&[F]), &RealFileOps), Ok(()));
        let kept = seed_analysis_dir(&dir);

        assert_eq!(save(&dir, &build(&[F, G]), &RealFileOps), Ok(()));
        let mut expected = kept;
        expected.push(name_of(F));
        expected.push(name_of(G));
        assert_eq!(analysis_names(&dir), sorted(expected));
        assert_eq!(
            read_bytes(
                &analysis_dir(&dir)
                    .join("sub")
                    .join(format!("{}.bin", hex_of_byte("55")))
            ),
            vec![5],
            "サブフォルダの中は触らない"
        );
        assert_eq!(
            read_bytes(&analysis_dir(&dir).join("notes.txt")),
            vec![9],
            "名前の規則に合わないファイルは変えない"
        );
    }

    #[test]
    fn a6_a_file_that_an_older_version_references_is_kept_and_one_no_version_references_is_removed()
    {
        let (_tmp, dir) = saved_f_g("f030-a6-versions");
        // 版 0 (F) を履歴から外した保存。 F はどの版も参照しない
        assert_eq!(save(&dir, &build(&[G]), &RealFileOps), Ok(()));
        assert_eq!(analysis_names(&dir), vec![name_of(G)]);
    }

    #[test]
    fn a6_a_cleanup_that_cannot_remove_files_does_not_fail_the_save() {
        let tmp = TempDir::new("f030-a6-fail");
        let dir = tmp.path().join("song.voxproj");
        assert_eq!(save(&dir, &build(&[F]), &RealFileOps), Ok(()));
        let kept = seed_analysis_dir(&dir);
        let fs = FaultyFs::remove_file_if(|path| {
            path.parent()
                .is_some_and(|parent| is_named(parent, "analysis"))
        });
        assert_eq!(save(&dir, &build(&[F, G]), &fs), Ok(()));

        let mut expected = kept;
        expected.push(name_of(F));
        expected.push(name_of(G));
        expected.push(format!("{}.bin", hex_of_byte("11")));
        expected.push(format!("{}.bin.tmp", hex_of_byte("22")));
        assert_eq!(
            analysis_names(&dir),
            sorted(expected),
            "消せなかったものが残る"
        );
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert!(opened.history.is_some());
        assert_eq!(load.frames, vec![entry(F), entry(G)]);
    }

    // ---- A7: 解析結果がなければ analysis\ を作らない ----

    #[test]
    fn a7_a_document_without_analysis_does_not_make_the_analysis_folder() {
        let tmp = TempDir::new("f030-a7");
        let dir = tmp.path().join("song.voxproj");
        let plain = ProjectData {
            sources: vec![source_aa()],
            document: doc(0.0),
            view: ViewSettings::default(),
            pitch_marks: Vec::new(),
            vocal_alignments: Vec::new(),
            song_alignments: Vec::new(),
        };
        assert_eq!(
            write_project_with_analysis(
                &dir,
                &plain,
                &history_of(&[0.0], 0),
                &[],
                &[],
                &RealFileOps,
                2
            ),
            Ok(())
        );
        assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
    }

    #[test]
    fn a7_a_reference_without_the_values_does_not_make_the_analysis_folder() {
        let tmp = TempDir::new("f030-a7-empty");
        let dir = tmp.path().join("song.voxproj");
        let built = build(&[F, G]);
        assert_eq!(
            write_project_with_analysis(
                &dir,
                &built.data,
                &built.history,
                &[],
                &[],
                &RealFileOps,
                2
            ),
            Ok(())
        );
        assert_eq!(file_names(&dir), vec!["history.bin", "project.json"]);
    }

    // ---- A9 (ファイルの段): 欠けた・壊れたファイル ----

    fn assert_current_analysis_lost(opened: &OpenedProject, label: &str) {
        assert_eq!(first_track_analysis(opened), None, "{label}: 解析結果なし");
        assert_eq!(opened.project.document.tracks().len(), 1, "{label}");
        assert_eq!(opened.project.document.tracks()[0].name, "vocal", "{label}");
        assert_eq!(opened.history, None, "{label}: 編集履歴を読み込めなかった");
    }

    #[test]
    fn a9_nothing_broken_keeps_the_history_and_returns_both_files() {
        let (_tmp, dir) = saved_f_g("f030-a9-intact");
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert!(opened.history.is_some());
        assert_eq!(first_track_analysis(&opened), Some(hash_of(G)));
        assert_eq!(load.frames, vec![entry(F), entry(G)]);
    }

    #[test]
    fn a9_a_missing_file_of_the_current_version_loses_its_analysis_and_the_history() {
        let (_tmp, dir) = saved_f_g("f030-a9-missing-g");
        std::fs::remove_file(analysis_dir(&dir).join(name_of(G))).unwrap();
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_current_analysis_lost(&opened, "G がない");
        assert_eq!(load.frames, Vec::new(), "F も、使われないので入れない");
    }

    #[test]
    fn a9_a_file_with_one_changed_byte_is_treated_as_broken() {
        let (_tmp, dir) = saved_f_g("f030-a9-corrupt-g");
        let path = analysis_dir(&dir).join(name_of(G));
        let mut bytes = read_bytes(&path);
        // 1 つ目のフレームの F0 (有限の値) の 1 バイト。 形式としては正しいままで、名前のハッシュだけが合わなくなる
        bytes[32] ^= 1;
        assert!(
            decode_analysis_frames(&bytes).is_some(),
            "形式としては正しいままである"
        );
        write_bytes(&path, &bytes);
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_current_analysis_lost(&opened, "G の 1 バイトが違う");
        assert_eq!(load.frames, Vec::new());
    }

    #[test]
    fn a9_a_file_that_cannot_be_read_is_treated_as_missing() {
        let (_tmp, dir) = saved_f_g("f030-a9-denied-g");
        let fs = FaultyFs::open_read_denied(leaked(name_of(G)));
        let (opened, load) = open_with_analysis(&dir, &fs);
        assert_current_analysis_lost(&opened, "G を読めない");
        assert_eq!(load.frames, Vec::new());
    }

    #[test]
    fn a9_a_file_that_is_not_in_the_format_is_treated_as_broken() {
        let (_tmp, dir) = saved_f_g("f030-a9-garbage-g");
        write_bytes(
            &analysis_dir(&dir).join(name_of(G)),
            b"not an analysis file",
        );
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_current_analysis_lost(&opened, "G が形式でない");
        assert_eq!(load.frames, Vec::new());
    }

    #[test]
    fn a9_a_missing_file_of_an_older_version_loses_only_the_history() {
        let (_tmp, dir) = saved_f_g("f030-a9-missing-f");
        std::fs::remove_file(analysis_dir(&dir).join(name_of(F))).unwrap();
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_eq!(opened.history, None, "編集履歴を読み込めなかった");
        assert_eq!(
            first_track_analysis(&opened),
            Some(hash_of(G)),
            "現在の版の解析結果は残る"
        );
        assert_eq!(load.frames, vec![entry(G)], "F はない");
    }

    /// G のファイルを `edit` で書き換え、書き換えたバイト列の blake3 の名前を付け直し、
    /// `project.json` と `history.bin` の参照も新しいハッシュにする。
    fn rewrite_g(dir: &Path, edit: impl FnOnce(&mut Vec<u8>)) {
        let folder = analysis_dir(dir);
        let mut bytes = read_bytes(&folder.join(name_of(G)));
        edit(&mut bytes);
        let new_hex = blake3::hash(&bytes).to_hex().to_string();
        std::fs::remove_file(folder.join(name_of(G))).unwrap();
        write_bytes(&folder.join(format!("{new_hex}.bin")), &bytes);
        for name in ["project.json", "history.bin"] {
            let before = read_bytes(&dir.join(name));
            let after = replace_all(&before, hex_of(G).as_bytes(), new_hex.as_bytes());
            assert_ne!(before, after, "{name} が G を参照している");
            write_bytes(&dir.join(name), &after);
        }
    }

    fn replace_all(haystack: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
        assert_eq!(from.len(), to.len());
        let mut out = haystack.to_vec();
        let mut at = 0;
        while at + from.len() <= out.len() {
            if out[at..at + from.len()] == *from {
                out[at..at + from.len()].copy_from_slice(to);
                at += from.len();
            } else {
                at += 1;
            }
        }
        out
    }

    #[test]
    fn a9_a_renamed_file_with_the_same_sample_rate_as_the_source_is_usable() {
        // 対照: 値を変えて名前を付け直しても、サンプルレートがソースと同じなら使える
        let (_tmp, dir) = saved_f_g("f030-a9-renamed-ok");
        rewrite_g(&dir, |bytes| bytes[32] ^= 1);
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert!(opened.history.is_some(), "編集履歴はそのまま");
        assert_eq!(load.frames.len(), 2);
        assert_eq!(load.frames[1].1.sample_rate(), 48000);
    }

    #[test]
    fn a9_a_file_whose_sample_rate_differs_from_the_source_is_treated_as_broken() {
        let (_tmp, dir) = saved_f_g("f030-a9-rate");
        assert_eq!(source_aa().sample_rate, 48000);
        rewrite_g(&dir, |bytes| {
            bytes[12..16].copy_from_slice(&44100u32.to_le_bytes());
        });
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_current_analysis_lost(&opened, "サンプルレートが違う");
        assert_eq!(load.frames, Vec::new());
    }

    /// 解析結果 G を、ソース aa (48000 Hz) のトラックと、サンプルレートが `second_rate` のソースのトラックの
    /// 2 つが参照するプロジェクトを保存して開く。
    fn open_with_two_sources(second_rate: u32, label: &str) -> (OpenedProject, AnalysisLoad) {
        let tmp = TempDir::new(label);
        let dir = tmp.path().join("song.voxproj");
        let analysis = VocalAnalysis {
            frames: hash_of(G),
            ..two_phrase_analysis()
        };
        let document = Document::from_parts(
            vec![
                Arc::new(cover_with(1, "vocal", Some(analysis.clone()))),
                Arc::new(Track {
                    analysis: Some(analysis),
                    ..track(2, 0xbb, "other", 0.0)
                }),
            ],
            TrackId(3),
        );
        let data = ProjectData {
            sources: vec![
                source_aa(),
                Source {
                    sample_rate: second_rate,
                    ..source_bb()
                },
            ],
            document: document.clone(),
            view: ViewSettings::default(),
            pitch_marks: Vec::new(),
            vocal_alignments: Vec::new(),
            song_alignments: Vec::new(),
        };
        let history = HistoryData {
            versions: vec![document],
            current: 0,
        };
        assert_eq!(
            write_project_with_analysis(
                &dir,
                &data,
                &history,
                &[frames_of(G)],
                &[],
                &RealFileOps,
                2
            ),
            Ok(())
        );
        open_with_analysis(&dir, &RealFileOps)
    }

    #[test]
    fn a9_a_file_that_two_sources_share_is_usable_only_if_every_source_matches() {
        // 両方のソースが 48000 Hz なら使える
        let (opened, load) = open_with_two_sources(48000, "f030-a9-two-ok");
        assert!(opened.history.is_some());
        assert_eq!(load.frames, vec![entry(G)]);
        assert!(
            opened
                .project
                .document
                .tracks()
                .iter()
                .all(|track| track.analysis.is_some())
        );

        // 片方のソースだけ 44100 Hz なら、どちらのトラックも解析結果を失う
        let (opened, load) = open_with_two_sources(44100, "f030-a9-two-mismatch");
        assert_eq!(opened.history, None);
        assert_eq!(opened.project.document.tracks().len(), 2);
        assert!(
            opened
                .project
                .document
                .tracks()
                .iter()
                .all(|track| track.analysis.is_none())
        );
        assert_eq!(load.frames, Vec::new());
    }

    #[test]
    fn a9_without_a_history_only_the_current_document_is_checked() {
        let (_tmp, dir) = saved_f_g("f030-a9-no-history");
        std::fs::remove_file(dir.join("history.bin")).unwrap();
        std::fs::remove_file(analysis_dir(&dir).join(name_of(F))).unwrap();
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_eq!(opened.history, None);
        assert_eq!(first_track_analysis(&opened), Some(hash_of(G)));
        assert_eq!(load.frames, vec![entry(G)]);
    }

    #[test]
    fn a9_without_a_history_a_missing_current_file_loses_only_the_analysis() {
        let (_tmp, dir) = saved_f_g("f030-a9-no-history-missing");
        std::fs::remove_file(dir.join("history.bin")).unwrap();
        std::fs::remove_file(analysis_dir(&dir).join(name_of(G))).unwrap();
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_current_analysis_lost(&opened, "履歴がなく G もない");
        assert_eq!(load.frames, Vec::new(), "F は読まない");
    }

    #[test]
    fn a9_a_missing_analysis_folder_loses_the_analysis_and_the_history() {
        let (_tmp, dir) = saved_f_g("f030-a9-no-folder");
        std::fs::remove_dir_all(analysis_dir(&dir)).unwrap();
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert_current_analysis_lost(&opened, "analysis\\ がない");
        assert_eq!(load.frames, Vec::new());
    }

    #[test]
    fn a9_a_hash_that_many_versions_reference_is_listed_once() {
        let tmp = TempDir::new("f030-a9-dedupe");
        let dir = tmp.path().join("song.voxproj");
        assert_eq!(save(&dir, &build(&[F, G, F]), &RealFileOps), Ok(()));
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert!(opened.history.is_some());
        assert_eq!(first_track_analysis(&opened), Some(hash_of(F)));
        assert_eq!(load.frames, vec![entry(F), entry(G)]);
    }

    #[test]
    fn a9_a_project_without_analysis_returns_nothing() {
        let (_tmp, dir) = saved("f030-a9-plain", &[0.0, 1.0], 1);
        let (opened, load) = open_with_analysis(&dir, &RealFileOps);
        assert!(opened.history.is_some());
        assert_eq!(load.frames, Vec::new());
    }
}

// ---- f033: 保存先にある、名前と中身の合わない解析結果のファイルを書き直す (B1〜B6 の保存) ----
// 期待値は feature doc (f033) の `### 既存のファイルの確かめ方`・`### 保存` から手で書いた literal。
// ファイルの中身と名前は f030 の補助 (literal のバイト列とその blake3) を使う。

mod f033 {
    use super::f030::{
        F, G, Spec, analysis_dir, analysis_names, build, bytes_of, entry, first_track_analysis,
        hash_of, is_analysis_tmp, leaked, name_of, open_with_analysis, save, saved_f_g, sorted,
    };
    use super::*;

    /// 保存の 2 回目に足す解析結果 H (G とは違う F0)。
    const H: Spec = (48000, 7100.0);

    fn path_of(dir: &Path, spec: Spec) -> PathBuf {
        analysis_dir(dir).join(name_of(spec))
    }

    fn tmp_name_of(spec: Spec) -> String {
        format!("{}.tmp", name_of(spec))
    }

    /// ファイルの最後の 1 バイトのビットを 1 つ反転して書き戻し、化けたバイト列を返す。
    fn garble(path: &Path) -> Vec<u8> {
        let mut bytes = read_bytes(path);
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        write_bytes(path, &bytes);
        bytes
    }

    fn stamp(path: &Path) -> (std::time::SystemTime, Vec<u8>) {
        (
            std::fs::metadata(path).unwrap().modified().unwrap(),
            read_bytes(path),
        )
    }

    /// 記録の中の、`<spec の名前>.tmp` を元にした操作 `op` の数。
    fn tmp_ops(fs: &FaultyFs, spec: Spec, op: &str) -> usize {
        let name = tmp_name_of(spec);
        fs.log()
            .iter()
            .filter(|(logged, file)| *logged == op && *file == name)
            .count()
    }

    fn sleep_past_the_timestamp_resolution() {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // ---- B1: 名前と中身が一致するファイルは書き直さない ----

    #[test]
    fn b1_a_save_does_not_rewrite_files_whose_content_matches_the_name() {
        let (_tmp, dir) = saved_f_g("f033-b1");
        let before = (stamp(&path_of(&dir, F)), stamp(&path_of(&dir, G)));
        sleep_past_the_timestamp_resolution();
        let fs = FaultyFs::default();
        assert_eq!(save(&dir, &build(&[F, G]), &fs), Ok(()));
        assert_eq!(
            (stamp(&path_of(&dir, F)), stamp(&path_of(&dir, G))),
            before,
            "更新時刻もバイト列も同じ"
        );
        for spec in [F, G] {
            for op in ["sync_all", "rename"] {
                assert_eq!(tmp_ops(&fs, spec, op), 0, "{} の {op}", tmp_name_of(spec));
            }
        }
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
    }

    // ---- B2: 1 バイト化けたファイルを置き換える ----

    #[test]
    fn b2_a_save_replaces_a_file_with_one_changed_byte_and_leaves_the_others() {
        let (_tmp, dir) = saved_f_g("f033-b2-save");
        let garbled = garble(&path_of(&dir, G));
        assert_ne!(garbled, bytes_of(G));
        assert_eq!(garbled.len(), bytes_of(G).len(), "長さは同じ");
        let f_before = stamp(&path_of(&dir, F));
        sleep_past_the_timestamp_resolution();

        let fs = FaultyFs::default();
        assert_eq!(save(&dir, &build(&[F, G]), &fs), Ok(()));
        assert_eq!(read_bytes(&path_of(&dir, G)), bytes_of(G), "G が置き換わる");
        assert_eq!(stamp(&path_of(&dir, F)), f_before, "F は書き直さない");
        assert_eq!(tmp_ops(&fs, G, "rename"), 1, "G の .tmp のリネームは 1 回");
        assert_eq!(tmp_ops(&fs, F, "rename"), 0);
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
    }

    #[test]
    fn b2_save_as_replaces_the_changed_file_in_the_destination_folder() {
        let (tmp, _song) = saved_f_g("f033-b2-save-as");
        let copy = tmp.path().join("copy.voxproj");
        assert_eq!(save(&copy, &build(&[F, G]), &RealFileOps), Ok(()));
        garble(&path_of(&copy, F));

        // song.voxproj の保存とは別に、同じ内容を copy.voxproj に保存する
        assert_eq!(save(&copy, &build(&[F, G]), &RealFileOps), Ok(()));
        assert_eq!(read_bytes(&path_of(&copy, F)), bytes_of(F));
        assert_eq!(read_bytes(&path_of(&copy, G)), bytes_of(G));
        assert_eq!(analysis_names(&copy), sorted(vec![name_of(F), name_of(G)]));
    }

    // ---- B3: 長さの違うファイルを置き換える ----

    #[test]
    fn b3_a_save_replaces_a_file_that_is_one_byte_shorter_one_byte_longer_or_empty() {
        let mut shorter = bytes_of(G);
        shorter.pop();
        let mut longer = bytes_of(G);
        longer.push(0x00);
        for (label, content) in [
            ("1 バイト短い", shorter),
            ("1 バイト長い", longer),
            ("空", Vec::new()),
        ] {
            let (_tmp, dir) = saved_f_g("f033-b3");
            write_bytes(&path_of(&dir, G), &content);
            assert_eq!(save(&dir, &build(&[F, G]), &RealFileOps), Ok(()), "{label}");
            assert_eq!(read_bytes(&path_of(&dir, G)), bytes_of(G), "{label}");
            assert_eq!(
                analysis_names(&dir),
                sorted(vec![name_of(F), name_of(G)]),
                "{label}"
            );
        }
    }

    // ---- B4: 読めないものには触れない ----

    #[test]
    fn b4_a_file_that_cannot_be_read_is_left_alone_and_the_save_succeeds() {
        let (_tmp, dir) = saved_f_g("f033-b4-read");
        let garbled = garble(&path_of(&dir, G));
        let fs = FaultyFs::read_all_denied(leaked(name_of(G)));
        assert_eq!(save(&dir, &build(&[F, G]), &fs), Ok(()));
        assert_eq!(read_bytes(&path_of(&dir, G)), garbled, "化けたまま残る");
        assert_eq!(tmp_ops(&fs, G, "sync_all"), 0);
        assert_eq!(tmp_ops(&fs, G, "rename"), 0);
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
    }

    #[test]
    fn b4_a_folder_with_the_name_is_left_alone_and_the_save_succeeds() {
        let (_tmp, dir) = saved_f_g("f033-b4-folder");
        std::fs::remove_file(path_of(&dir, G)).unwrap();
        std::fs::create_dir(path_of(&dir, G)).unwrap();
        let fs = FaultyFs::default();
        assert_eq!(save(&dir, &build(&[F, G]), &fs), Ok(()));
        assert!(path_of(&dir, G).is_dir(), "フォルダのまま残る");
        assert_eq!(tmp_ops(&fs, G, "sync_all"), 0);
        assert_eq!(tmp_ops(&fs, G, "rename"), 0);
        assert_eq!(
            analysis_names(&dir),
            sorted(vec![name_of(F), name_of(G)]),
            ".tmp は残らない"
        );
    }

    // ---- B5: 置き換えの失敗 ----

    #[test]
    fn b5_a_failed_replacement_fails_the_save_and_leaves_everything_as_before() {
        let g_tmp = tmp_name_of(G);
        let g_tmp_for_create = g_tmp.clone();
        let cases = vec![
            (
                "置き換えの .tmp の作成",
                FaultyFs::create_new_if(move |path| is_named(path, &g_tmp_for_create)),
            ),
            ("置き換えのリネーム", FaultyFs::rename_from(leaked(g_tmp))),
        ];
        for (label, fs) in cases {
            let (_tmp, dir) = saved_f_g("f033-b5");
            let garbled = garble(&path_of(&dir, G));
            let project_before = read_bytes(&dir.join("project.json"));
            let history_before = read_bytes(&dir.join("history.bin"));

            assert_eq!(
                save(&dir, &build(&[F, G]), &fs),
                Err(SaveError::WriteFailed),
                "{label}"
            );
            assert_eq!(
                read_bytes(&dir.join("project.json")),
                project_before,
                "{label}"
            );
            assert_eq!(
                read_bytes(&dir.join("history.bin")),
                history_before,
                "{label}"
            );
            assert_eq!(
                read_bytes(&path_of(&dir, G)),
                garbled,
                "{label}: 化けたまま残る"
            );
            assert_eq!(
                analysis_names(&dir),
                sorted(vec![name_of(F), name_of(G)]),
                "{label}: .tmp は残らない"
            );
        }
    }

    // ---- B6: 置き換えた後の失敗 ----

    #[test]
    fn b6_a_failure_after_a_replacement_keeps_the_replaced_file_and_removes_the_new_one() {
        let h_tmp = tmp_name_of(H);
        let cases = vec![
            (
                "H の .tmp の作成",
                FaultyFs::create_new_if(move |path| is_named(path, &h_tmp)),
            ),
            (
                "project.json.tmp のリネーム",
                FaultyFs::rename_from("project.json.tmp"),
            ),
        ];
        for (label, fs) in cases {
            let (_tmp, dir) = saved_f_g("f033-b6");
            garble(&path_of(&dir, G));
            let project_before = read_bytes(&dir.join("project.json"));
            let history_before = read_bytes(&dir.join("history.bin"));

            assert_eq!(
                save(&dir, &build(&[F, G, H]), &fs),
                Err(SaveError::WriteFailed),
                "{label}"
            );
            assert_eq!(
                read_bytes(&path_of(&dir, G)),
                bytes_of(G),
                "{label}: 置き換えた G は正しいバイト列のまま残る"
            );
            assert!(
                !path_of(&dir, H).exists(),
                "{label}: H のファイルは残らない"
            );
            assert_eq!(
                analysis_names(&dir),
                sorted(vec![name_of(F), name_of(G)]),
                "{label}: H と .tmp は残らない"
            );
            assert_eq!(
                read_bytes(&dir.join("project.json")),
                project_before,
                "{label}"
            );
            assert_eq!(
                read_bytes(&dir.join("history.bin")),
                history_before,
                "{label}"
            );

            // 変わらずに残った project.json を開くと、G を参照するトラックの解析結果と編集履歴が戻る
            let (opened, load) = open_with_analysis(&dir, &RealFileOps);
            assert!(opened.history.is_some(), "{label}: 編集履歴が戻る");
            assert_eq!(first_track_analysis(&opened), Some(hash_of(G)), "{label}");
            assert_eq!(load.frames, vec![entry(F), entry(G)], "{label}");
        }
    }

    // ---- 前の保存が落ちて残った .tmp ----

    #[test]
    fn a_leftover_tmp_of_the_replaced_file_is_overwritten_and_not_left_behind() {
        let (_tmp, dir) = saved_f_g("f033-leftover");
        garble(&path_of(&dir, G));
        let tmp_path = analysis_dir(&dir).join(tmp_name_of(G));
        write_bytes(&tmp_path, b"leftover");
        assert!(is_analysis_tmp(&tmp_path));

        assert_eq!(save(&dir, &build(&[F, G]), &RealFileOps), Ok(()));
        assert_eq!(read_bytes(&path_of(&dir, G)), bytes_of(G));
        assert!(!tmp_path.exists(), ".tmp は残らない");
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
    }
}

// ---- f046: ピッチマークのファイルと保存形式の版 3 (P6・P7・P10・移行) ----
// 期待値は feature doc (f046) の `### ファイルの形式`・`### 保存形式の版 3`・`### 保存・自動保存` から手で書いた literal。
// ファイルの名前は、literal のバイト列の blake3 (blake3 クレート) で求める。

mod f046 {
    use super::f030::{
        F, G, Spec, analysis_dir, analysis_names, build, bytes_of, hash_of, name_of, sorted,
    };
    use super::*;
    use crate::project::{
        Migrations, migrate_history_v2_to_v3, migrate_project_v2_to_v3, read_project_analysis,
        read_project_pitch_marks, write_project_with_analysis,
    };
    use vox_model::{PitchMarks, PitchMarksHash};

    /// 保存の版 (版 3)。
    const V3: u32 = 3;

    /// どの版も参照しない解析結果 H。
    const H: Spec = (48000, 7100.0);

    /// 解析 `spec` の組のピッチマーク (音源 `[0xaa; 32]`、48000 Hz、求め方の版 2) のファイルの全バイトを、feature doc の表の順に
    /// literal の値から組み立てる。
    fn pitch_bytes_of(spec: Spec, marks: &[u64]) -> Vec<u8> {
        pitch_bytes_with(0xaa, spec, 48000, marks)
    }

    /// `pitch_bytes_of` の、音源 (`[source_byte; 32]`) とサンプルレートを選べる形。
    fn pitch_bytes_with(source_byte: u8, spec: Spec, sample_rate: u32, marks: &[u64]) -> Vec<u8> {
        pitch_bytes_with_version(source_byte, spec, sample_rate, 2, marks)
    }

    /// `pitch_bytes_with` の、求め方の版 (ヘッダーのオフセット 16 の u32) も選べる形。
    fn pitch_bytes_with_version(
        source_byte: u8,
        spec: Spec,
        sample_rate: u32,
        method_version: u32,
        marks: &[u64],
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXPMRK1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&method_version.to_le_bytes());
        bytes.extend_from_slice(&[source_byte; 32]);
        bytes.extend_from_slice(&hash_of(spec).0);
        bytes.extend_from_slice(&(marks.len() as u64).to_le_bytes());
        for mark in marks {
            bytes.extend_from_slice(&mark.to_le_bytes());
        }
        bytes
    }

    /// 解析 F の組のマーク。
    const MARKS_F: [u64; 3] = [100, 209, 318];
    /// 解析 G の組のマーク。
    const MARKS_G: [u64; 2] = [7, 8];
    /// 解析 H の組のマーク。
    const MARKS_H: [u64; 1] = [5];

    type Marks = (Arc<PitchMarks>, PitchMarksHash);

    /// `pitch_bytes_of(spec, values)` と同じ値のピッチマークと、そのファイルのハッシュ。
    fn marks_of(spec: Spec, values: &[u64]) -> Marks {
        let marks = PitchMarks::new(
            SourceHash([0xaa; 32]),
            hash_of(spec),
            48000,
            2,
            values.iter().map(|value| SourceFrame(*value)).collect(),
        );
        assert!(marks.is_some(), "狭義に増える列");
        let hash = PitchMarksHash(*blake3::hash(&pitch_bytes_of(spec, values)).as_bytes());
        (Arc::new(marks.unwrap()), hash)
    }

    fn marks_f() -> Marks {
        marks_of(F, &MARKS_F)
    }

    fn marks_g() -> Marks {
        marks_of(G, &MARKS_G)
    }

    fn marks_h() -> Marks {
        marks_of(H, &MARKS_H)
    }

    /// ピッチマークのファイルの名前 (`<64 桁の小文字の 16 進>.bin`)。
    fn pitch_name(marks: &Marks) -> String {
        format!("{}.bin", blake3::Hash::from_bytes(marks.1.0).to_hex())
    }

    fn pitch_path(dir: &Path, marks: &Marks) -> PathBuf {
        analysis_dir(dir).join(pitch_name(marks))
    }

    /// `<64 桁の 16 進>.bin.tmp` の形の名前か (`history.bin.tmp` は含めない)。
    fn is_hashed_tmp(name: &str) -> bool {
        name.len() == 64 + ".bin.tmp".len() && name.ends_with(".bin.tmp")
    }

    fn stamp(path: &Path) -> (std::time::SystemTime, Vec<u8>) {
        (
            std::fs::metadata(path).unwrap().modified().unwrap(),
            read_bytes(path),
        )
    }

    /// 保存する内容。 `project.json` の `pitch_marks` には、渡したピッチマークのハッシュを昇順に並べる。
    struct Marked {
        built: super::f030::Built,
        marks: Vec<Marks>,
    }

    fn marked(specs: &[Spec], marks: Vec<Marks>) -> Marked {
        let mut built = build(specs);
        let mut hashes: Vec<PitchMarksHash> = marks.iter().map(|(_, hash)| *hash).collect();
        hashes.sort();
        built.data.pitch_marks = hashes;
        Marked { built, marks }
    }

    fn save_marked(dir: &Path, marked: &Marked, fs: &dyn FileOps) -> Result<(), SaveError> {
        write_project_with_analysis(
            dir,
            &marked.built.data,
            &marked.built.history,
            &marked.built.analysis,
            &marked.marks,
            fs,
            V3,
        )
    }

    /// F と G のピッチマーク付きで保存した一時フォルダ。
    fn saved_with_marks(label: &str) -> (TempDir, PathBuf) {
        let tmp = TempDir::new(label);
        let dir = tmp.path().join("song.voxproj");
        let content = marked(&[F, G], vec![marks_f(), marks_g()]);
        assert_eq!(save_marked(&dir, &content, &RealFileOps), Ok(()));
        (tmp, dir)
    }

    /// 解析結果 F・G のファイルと、ピッチマーク `marks` のファイルの名前 (並べ替え済み)。
    fn expected_names(marks: &[&Marks]) -> Vec<String> {
        let mut names = vec![name_of(F), name_of(G)];
        names.extend(marks.iter().map(|marks| pitch_name(marks)));
        sorted(names)
    }

    fn listed_hexes(dir: &Path) -> Vec<String> {
        read_json(dir, "project.json")["pitch_marks"]
            .as_array()
            .expect("pitch_marks は配列")
            .iter()
            .map(|hash| hash.as_str().expect("文字列").to_string())
            .collect()
    }

    // ---- P6: 保存が書くファイル ----

    #[test]
    fn p6_save_writes_one_file_per_pitch_marks_named_by_its_blake3_and_lists_them_ascending() {
        let (_tmp, dir) = saved_with_marks("f046-p6");
        let (f, g) = (marks_f(), marks_g());
        assert_eq!(analysis_names(&dir), expected_names(&[&f, &g]));
        assert_eq!(
            read_bytes(&pitch_path(&dir, &f)),
            pitch_bytes_of(F, &MARKS_F),
            "ファイルの中身は表の順の literal のバイト列"
        );
        assert_eq!(
            read_bytes(&pitch_path(&dir, &g)),
            pitch_bytes_of(G, &MARKS_G)
        );
        // 名前は 64 桁の小文字の 16 進 + .bin
        assert_eq!(pitch_name(&f).len(), 64 + ".bin".len());
        // `project.json` の最上位に、ハッシュの 16 進が昇順で並ぶ
        let mut expected = vec![
            blake3::hash(&pitch_bytes_of(F, &MARKS_F))
                .to_hex()
                .to_string(),
            blake3::hash(&pitch_bytes_of(G, &MARKS_G))
                .to_hex()
                .to_string(),
        ];
        expected.sort();
        assert_eq!(listed_hexes(&dir), expected);
        // 読み戻すと、`ProjectData` に同じ順でハッシュが入る
        let opened = open_ok(&dir);
        let mut hashes = vec![f.1, g.1];
        hashes.sort();
        assert_eq!(opened.project.pitch_marks, hashes);
    }

    #[test]
    fn p6_a_second_save_does_not_rewrite_the_pitch_marks_files() {
        let (_tmp, dir) = saved_with_marks("f046-p6-twice");
        let (f, g) = (marks_f(), marks_g());
        let before = [stamp(&pitch_path(&dir, &f)), stamp(&pitch_path(&dir, &g))];
        std::thread::sleep(std::time::Duration::from_millis(50));
        let fs = FaultyFs::default();

        let again = marked(&[F, G], vec![marks_f(), marks_g()]);
        assert_eq!(save_marked(&dir, &again, &fs), Ok(()));

        let after = [stamp(&pitch_path(&dir, &f)), stamp(&pitch_path(&dir, &g))];
        assert_eq!(after, before, "更新時刻もバイト列も同じ");
        let renamed: Vec<String> = fs.log().into_iter().map(|(_, name)| name).collect();
        assert!(
            !renamed.iter().any(|name| is_hashed_tmp(name)),
            "解析結果にもピッチマークにも .tmp を書いていない: {renamed:?}"
        );
        assert_eq!(analysis_names(&dir), expected_names(&[&f, &g]));
    }

    #[test]
    fn p6_saving_to_another_folder_writes_the_pitch_marks_files_there() {
        let (tmp, _dir) = saved_with_marks("f046-p6-other");
        let other = tmp.path().join("copy.voxproj");
        let again = marked(&[F, G], vec![marks_f(), marks_g()]);
        assert_eq!(save_marked(&other, &again, &RealFileOps), Ok(()));
        let (f, g) = (marks_f(), marks_g());
        assert_eq!(analysis_names(&other), expected_names(&[&f, &g]));
        assert_eq!(
            read_bytes(&pitch_path(&other, &g)),
            pitch_bytes_of(G, &MARKS_G)
        );
    }

    #[test]
    fn p6_the_cleanup_removes_unlisted_pitch_marks_files_and_keeps_listed_ones() {
        let (_tmp, dir) = saved_with_marks("f046-p6-clean");
        let (f, g, h) = (marks_f(), marks_g(), marks_h());
        // どの版も参照しない組のピッチマークのファイル (前の保存の残り) を置く
        write_bytes(&pitch_path(&dir, &h), &pitch_bytes_of(H, &MARKS_H));
        assert!(pitch_path(&dir, &h).exists());

        // F の組だけを並べて保存する。 G と H のピッチマークのファイルは並べないので消え、F のものは残る
        let only_f = marked(&[F, G], vec![marks_f()]);
        assert_eq!(save_marked(&dir, &only_f, &RealFileOps), Ok(()));

        assert!(pitch_path(&dir, &f).exists(), "並べたものは消えない");
        assert!(!pitch_path(&dir, &g).exists(), "並べないものは消える");
        assert!(!pitch_path(&dir, &h).exists(), "並べないものは消える");
        assert_eq!(analysis_names(&dir), expected_names(&[&f]));
        assert_eq!(listed_hexes(&dir), vec![f.1.to_string()]);
    }

    #[test]
    fn p6_the_cleanup_keeps_a_listed_file_that_no_analysis_hash_names_and_removes_a_stray_analysis_file()
     {
        // ピッチマークのファイルは解析結果のファイルと同じ名前の形。 解析結果の参照だけで掃除すると消えてしまう
        let tmp = TempDir::new("f046-p6-clean-names");
        let dir = tmp.path().join("song.voxproj");
        let f = marks_f();
        let only_f = marked(&[F], vec![marks_f()]);
        assert_eq!(save_marked(&dir, &only_f, &RealFileOps), Ok(()));
        assert_eq!(
            analysis_names(&dir),
            sorted(vec![name_of(F), pitch_name(&f)])
        );

        // どの版も参照しない解析結果のファイル (名前の形は同じ) は、従来どおり消える
        let stray = analysis_dir(&dir).join(name_of(G));
        write_bytes(&stray, &bytes_of(G));
        assert_eq!(save_marked(&dir, &only_f, &RealFileOps), Ok(()));
        assert!(!stray.exists());
        assert!(pitch_path(&dir, &f).exists());
    }

    #[test]
    fn p6_without_pitch_marks_no_pitch_marks_file_is_written_and_the_list_is_empty() {
        let tmp = TempDir::new("f046-p6-none");
        let dir = tmp.path().join("song.voxproj");
        let none = marked(&[F, G], Vec::new());
        assert_eq!(save_marked(&dir, &none, &RealFileOps), Ok(()));
        assert_eq!(analysis_names(&dir), expected_names(&[]));
        assert_eq!(read_json(&dir, "project.json")["pitch_marks"], json!([]));
    }

    #[test]
    fn p6_a_failure_writing_a_pitch_marks_file_is_write_failed_and_changes_neither_project_json_nor_history_bin()
     {
        let tmp = TempDir::new("f046-p6-fail");
        let dir = tmp.path().join("song.voxproj");
        let (f, g) = (marks_f(), marks_g());
        assert_eq!(
            save_marked(&dir, &marked(&[F, G], vec![marks_f()]), &RealFileOps),
            Ok(())
        );
        let project_before = read_bytes(&dir.join("project.json"));
        let history_before = read_bytes(&dir.join("history.bin"));

        // G のピッチマークのファイルの `.tmp` を作れない
        let failing_name = format!("{}.tmp", pitch_name(&g));
        let fs = FaultyFs::create_new_if(move |path| is_named(path, &failing_name));
        assert_eq!(
            save_marked(&dir, &marked(&[F, G], vec![marks_f(), marks_g()]), &fs),
            Err(SaveError::WriteFailed)
        );

        assert_eq!(read_bytes(&dir.join("project.json")), project_before);
        assert_eq!(read_bytes(&dir.join("history.bin")), history_before);
        assert_eq!(
            analysis_names(&dir),
            expected_names(&[&f]),
            "G のファイルも .tmp も残らない"
        );
    }

    #[test]
    fn p6_a_failure_after_the_pitch_marks_files_removes_the_ones_this_save_wrote() {
        let tmp = TempDir::new("f046-p6-fail-later");
        let dir = tmp.path().join("song.voxproj");
        let (f, g) = (marks_f(), marks_g());
        assert_eq!(
            save_marked(&dir, &marked(&[F, G], vec![marks_f()]), &RealFileOps),
            Ok(())
        );
        let project_before = read_bytes(&dir.join("project.json"));
        let history_before = read_bytes(&dir.join("history.bin"));

        let fs = FaultyFs::rename_from("project.json.tmp");
        assert_eq!(
            save_marked(&dir, &marked(&[F, G], vec![marks_f(), marks_g()]), &fs),
            Err(SaveError::WriteFailed)
        );

        assert_eq!(read_bytes(&dir.join("project.json")), project_before);
        assert_eq!(read_bytes(&dir.join("history.bin")), history_before);
        assert_eq!(
            analysis_names(&dir),
            expected_names(&[&f]),
            "この保存で新しく書いた G のピッチマークのファイルは消える"
        );
        assert!(!pitch_path(&dir, &g).exists());
    }

    #[test]
    fn p6_a_failed_first_save_leaves_no_analysis_folder() {
        let tmp = TempDir::new("f046-p6-fail-first");
        let dir = tmp.path().join("song.voxproj");
        let g = marks_g();
        let failing_name = format!("{}.tmp", pitch_name(&g));
        let fs = FaultyFs::create_new_if(move |path| is_named(path, &failing_name));

        assert_eq!(
            save_marked(&dir, &marked(&[F, G], vec![marks_f(), marks_g()]), &fs),
            Err(SaveError::WriteFailed)
        );

        assert!(
            !analysis_dir(&dir).exists(),
            "この保存で作った analysis\\ は消える"
        );
        assert!(!dir.join("project.json").exists());
    }

    // ---- P7: 同じ名前のファイルの確かめと置き換え ----

    #[test]
    fn p7_a_pitch_marks_file_whose_content_does_not_match_its_name_is_replaced() {
        let (_tmp, dir) = saved_with_marks("f046-p7");
        let (f, g) = (marks_f(), marks_g());
        write_bytes(&pitch_path(&dir, &g), b"existing");
        let f_stamp = stamp(&pitch_path(&dir, &f));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let fs = FaultyFs::default();

        let again = marked(&[F, G], vec![marks_f(), marks_g()]);
        assert_eq!(save_marked(&dir, &again, &fs), Ok(()));

        assert_eq!(
            read_bytes(&pitch_path(&dir, &g)),
            pitch_bytes_of(G, &MARKS_G),
            "名前と合わないファイルは置き換わる"
        );
        assert_eq!(
            stamp(&pitch_path(&dir, &f)),
            f_stamp,
            "名前と中身が合うファイルは書き直さない"
        );
        let renamed: Vec<String> = fs
            .log()
            .into_iter()
            .filter(|(op, name)| *op == "rename" && is_hashed_tmp(name))
            .map(|(_, name)| name)
            .collect();
        assert_eq!(renamed, vec![format!("{}.tmp", pitch_name(&g))]);
    }

    #[test]
    fn p7_an_unreadable_pitch_marks_file_of_the_same_name_is_left_alone() {
        let (_tmp, dir) = saved_with_marks("f046-p7-unreadable");
        let g = marks_g();
        let name: &'static str = Box::leak(pitch_name(&g).into_boxed_str());
        let fs = FaultyFs::read_all_denied(name);

        let again = marked(&[F, G], vec![marks_f(), marks_g()]);
        assert_eq!(save_marked(&dir, &again, &fs), Ok(()));

        assert_eq!(
            read_bytes(&pitch_path(&dir, &g)),
            pitch_bytes_of(G, &MARKS_G)
        );
        assert!(
            !fs.log().iter().any(|(_, name)| is_hashed_tmp(name)),
            "読めないものは書かない"
        );
    }

    // ---- P10: 版 3 の `pitch_marks` の検査 ----

    /// F と G を保存した版 3 のフォルダで、`project.json` の `pitch_marks` を `edit` で書き換えて開く。
    fn open_with_pitch_marks(label: &str, edit: impl FnOnce(&mut Value)) -> Result<(), OpenError> {
        let (_tmp, dir) = saved_with_marks(label);
        edit_json(&dir, "project.json", edit);
        open(&dir).map(|_| ())
    }

    fn set_pitch_marks(value: Value) -> impl FnOnce(&mut Value) {
        move |project| project["pitch_marks"] = value
    }

    fn lowercase(len: usize) -> String {
        "a".repeat(len)
    }

    #[test]
    fn p10_a_missing_pitch_marks_key_cannot_be_opened() {
        let result = open_with_pitch_marks("f046-p10-missing", |project| {
            assert!(
                project
                    .as_object_mut()
                    .unwrap()
                    .remove("pitch_marks")
                    .is_some()
            );
        });
        assert_eq!(result, Err(OpenError::CannotOpen));
    }

    #[test]
    fn p10_a_pitch_marks_value_that_is_not_an_array_cannot_be_opened() {
        for (label, value) in [
            ("object", json!({})),
            ("string", json!("a")),
            ("null", Value::Null),
            ("number", json!(1)),
        ] {
            let result = open_with_pitch_marks("f046-p10-not-array", set_pitch_marks(value));
            assert_eq!(result, Err(OpenError::CannotOpen), "{label}");
        }
    }

    #[test]
    fn p10_an_element_that_is_not_a_string_cannot_be_opened() {
        for (label, value) in [
            ("number", json!([1])),
            ("null", json!([null])),
            ("object", json!([{}])),
        ] {
            let result = open_with_pitch_marks("f046-p10-element", set_pitch_marks(value));
            assert_eq!(result, Err(OpenError::CannotOpen), "{label}");
        }
    }

    #[test]
    fn p10_the_hash_length_boundary_is_64_digits() {
        // 63 桁と 65 桁は開けず、64 桁の小文字は開ける
        for len in [63usize, 65] {
            let result =
                open_with_pitch_marks("f046-p10-length", set_pitch_marks(json!([lowercase(len)])));
            assert_eq!(result, Err(OpenError::CannotOpen), "{len} 桁");
        }
        let result = open_with_pitch_marks(
            "f046-p10-length-ok",
            set_pitch_marks(json!([lowercase(64)])),
        );
        assert_eq!(result, Ok(()), "64 桁の小文字");
    }

    #[test]
    fn p10_an_uppercase_hash_cannot_be_opened_and_a_lowercase_one_can() {
        let upper = "A".repeat(64);
        let mixed = format!("{}A", lowercase(63));
        for (label, text) in [("すべて大文字", upper), ("1 桁だけ大文字", mixed)] {
            let result = open_with_pitch_marks("f046-p10-upper", set_pitch_marks(json!([text])));
            assert_eq!(result, Err(OpenError::CannotOpen), "{label}");
        }
        let non_hex = format!("{}g", lowercase(63));
        let result = open_with_pitch_marks("f046-p10-non-hex", set_pitch_marks(json!([non_hex])));
        assert_eq!(result, Err(OpenError::CannotOpen), "16 進でない文字");
        let lower = format!("{}f", "0".repeat(63));
        let result = open_with_pitch_marks("f046-p10-lower", set_pitch_marks(json!([lower])));
        assert_eq!(result, Ok(()), "小文字の 16 進");
    }

    #[test]
    fn p10_the_same_hash_twice_cannot_be_opened_and_two_different_ones_can() {
        let (a, b) = (lowercase(64), "b".repeat(64));
        let result = open_with_pitch_marks(
            "f046-p10-duplicate",
            set_pitch_marks(json!([a.clone(), a.clone()])),
        );
        assert_eq!(result, Err(OpenError::CannotOpen));
        let result = open_with_pitch_marks("f046-p10-distinct", set_pitch_marks(json!([a, b])));
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn p10_an_empty_array_can_be_opened_and_reads_back_empty() {
        let (_tmp, dir) = saved_with_marks("f046-p10-empty");
        edit_json(&dir, "project.json", |project| {
            project["pitch_marks"] = json!([]);
        });
        let opened = open_ok(&dir);
        assert_eq!(opened.project.pitch_marks, Vec::<PitchMarksHash>::new());
        assert!(opened.history.is_some(), "編集履歴は読める");
    }

    #[test]
    fn p10_one_lowercase_hash_reads_back_as_that_hash() {
        let (_tmp, dir) = saved_with_marks("f046-p10-one");
        edit_json(&dir, "project.json", |project| {
            project["pitch_marks"] = json!([lowercase(64)]);
        });
        let opened = open_ok(&dir);
        assert_eq!(opened.project.pitch_marks, vec![PitchMarksHash([0xaa; 32])]);
    }

    #[test]
    fn p10_an_unknown_top_level_key_is_still_ignored() {
        let (_tmp, dir) = saved_with_marks("f046-p10-unknown");
        edit_json(&dir, "project.json", |project| {
            project["future_key"] = json!(1);
        });
        assert!(open(&dir).is_ok());
    }

    // ---- 版 2 → 版 3 の移行 ----

    #[test]
    fn the_v2_to_v3_project_migration_adds_an_empty_pitch_marks_array_and_keeps_the_rest() {
        let input = json!({ "schema_version": 2, "sources": [], "view": {} });
        assert_eq!(
            migrate_project_v2_to_v3(input),
            json!({ "schema_version": 2, "sources": [], "view": {}, "pitch_marks": [] })
        );
        // 形が違うものはそのまま通す
        assert_eq!(migrate_project_v2_to_v3(json!(7)), json!(7));
    }

    #[test]
    fn the_v2_to_v3_history_migration_is_the_identity() {
        let input = json!({ "phrases": {}, "tracks": {}, "versions": [], "current": 0 });
        assert_eq!(migrate_history_v2_to_v3(input.clone()), input);
        assert_eq!(migrate_history_v2_to_v3(json!([1])), json!([1]));
    }

    /// 版 3 で保存したフォルダを版 2 の形にする (`project.json` の `pitch_marks` を除き、`schema_version` とヘッダーの版を
    /// 2 にする)。 `history.bin` の JSON は変えない。
    fn downgrade_to_v2(dir: &Path) {
        edit_json(dir, "project.json", |project| {
            project["schema_version"] = json!(2);
            assert!(
                project
                    .as_object_mut()
                    .unwrap()
                    .remove("pitch_marks")
                    .is_some()
            );
        });
        super::set_history_header_version(dir, 2);
    }

    #[test]
    fn a_v2_project_opens_as_v3_with_no_pitch_marks_and_an_unchanged_history_json() {
        let (_tmp, dir) = saved_with_marks("f046-v2");
        downgrade_to_v2(&dir);
        // 前提: 版 2 の形になっている
        let project = read_json(&dir, "project.json");
        assert_eq!(project["schema_version"], json!(2));
        assert!(project.get("pitch_marks").is_none());
        assert_eq!(&history_header(&dir)[8..], &[2, 0, 0, 0]);
        let history_before = read_history_json(&dir);

        let opened = open_ok(&dir);

        assert_eq!(opened.project.pitch_marks, Vec::<PitchMarksHash>::new());
        assert!(opened.history.is_some(), "編集履歴を読める");
        let migrations = Migrations::default();
        assert_eq!(migrations.current_version(), 14);
        assert_eq!(
            migrate_history_v2_to_v3(history_before.clone()),
            history_before,
            "history.bin の JSON は版 2 → 版 3 の移行で変わらない"
        );
        // 版 2 の project.json を移行すると `pitch_marks` が `[]`、版が 14
        let migrated = migrations.migrate_project(project, 2);
        assert_eq!(migrated["pitch_marks"], json!([]));
        assert_eq!(migrated["schema_version"], json!(14));
    }

    #[test]
    fn saving_an_opened_v2_project_writes_version_10_with_an_empty_pitch_marks_array() {
        let (tmp, dir) = saved_with_marks("f046-v2-resave");
        downgrade_to_v2(&dir);
        let opened = open_ok(&dir);
        let history = opened.history.clone().expect("編集履歴を読める");

        let resaved = tmp.path().join("resaved.voxproj");
        assert_eq!(
            write_project(&resaved, &opened.project, &history, &RealFileOps, 10),
            Ok(())
        );

        let project = read_json(&resaved, "project.json");
        assert_eq!(project["schema_version"], json!(10));
        assert_eq!(project["pitch_marks"], json!([]));
        assert_eq!(&history_header(&resaved)[8..], &[10, 0, 0, 0]);
    }

    // ---- P8: 開くときに読む (`read_project_pitch_marks`) ----

    type Loaded = Vec<(PitchMarks, PitchMarksHash)>;

    /// `dir` を開き、解析結果のファイルを読んだ後に、ピッチマークのファイルを読む。
    fn read_pitch(dir: &Path, fs: &dyn FileOps) -> (OpenedProject, Loaded) {
        let mut opened = open_ok(dir);
        read_project_analysis(dir, &mut opened, fs);
        let loaded = read_project_pitch_marks(dir, &opened, fs);
        (opened, loaded)
    }

    /// 読んだ結果のハッシュ (16 進) を、読んだ順に並べたもの。
    fn loaded_hexes(loaded: &Loaded) -> Vec<String> {
        loaded.iter().map(|(_, hash)| hash.to_string()).collect()
    }

    fn hex_of_marks(marks: &Marks) -> String {
        marks.1.to_string()
    }

    /// 読んだ結果が、`expected` の値とハッシュの組だけであること (順は `pitch_marks` の並びのとおりで、別に確かめる)。
    fn assert_loaded_set(loaded: &Loaded, expected: &[&Marks]) {
        let mut actual: Loaded = loaded.clone();
        actual.sort_by_key(|(_, hash)| *hash);
        let mut wanted: Loaded = expected
            .iter()
            .map(|marks| ((*marks.0).clone(), marks.1))
            .collect();
        wanted.sort_by_key(|(_, hash)| *hash);
        assert_eq!(actual, wanted);
    }

    /// `bytes` を、内容の blake3 の名前で `analysis\` に書き、その名前の 16 進を返す。
    fn put_pitch_file(dir: &Path, bytes: &[u8]) -> String {
        let hex = blake3::hash(bytes).to_hex().to_string();
        write_bytes(&analysis_dir(dir).join(format!("{hex}.bin")), bytes);
        hex
    }

    /// `project.json` の `pitch_marks` を `hexes` (この順) にする。
    fn set_listed(dir: &Path, hexes: &[String]) {
        edit_json(dir, "project.json", |project| {
            project["pitch_marks"] = json!(hexes);
        });
    }

    /// `old` のファイルを消し、`new_bytes` を内容の blake3 の名前で書いて、`pitch_marks` の同じ位置に並べ替える。
    fn swap_listed(dir: &Path, old: &Marks, new_bytes: &[u8]) -> String {
        std::fs::remove_file(pitch_path(dir, old)).unwrap();
        let hex = put_pitch_file(dir, new_bytes);
        let old_hex = hex_of_marks(old);
        let mut listed = listed_hexes(dir);
        let position = listed.iter().position(|item| *item == old_hex);
        assert!(position.is_some(), "並んでいる");
        listed[position.unwrap()] = hex.clone();
        set_listed(dir, &listed);
        hex
    }

    #[test]
    fn p8_both_pairs_are_read_in_the_listed_order_with_their_values_and_hashes() {
        let (_tmp, dir) = saved_with_marks("f046-p8");
        let (f, g) = (marks_f(), marks_g());

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&f, &g]);
        assert_eq!(loaded_hexes(&loaded), listed_hexes(&dir), "並びの順");
        assert_eq!(loaded.len(), 2);
    }

    #[test]
    fn p8_a_project_without_pitch_marks_returns_nothing() {
        let tmp = TempDir::new("f046-p8-none");
        let dir = tmp.path().join("song.voxproj");
        let content = marked(&[F, G], Vec::new());
        assert_eq!(save_marked(&dir, &content, &RealFileOps), Ok(()));

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_eq!(loaded, Vec::new());
    }

    #[test]
    fn p8_a_missing_file_is_dropped_and_the_other_pair_is_kept() {
        let (_tmp, dir) = saved_with_marks("f046-p8-a");
        let (f, g) = (marks_f(), marks_g());
        std::fs::remove_file(pitch_path(&dir, &f)).unwrap();

        let (opened, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&g]);
        assert!(opened.history.is_some(), "編集履歴を失わない");
    }

    #[test]
    fn p8_a_file_with_one_byte_changed_is_dropped() {
        let (_tmp, dir) = saved_with_marks("f046-p8-b");
        let (f, g) = (marks_f(), marks_g());
        let path = pitch_path(&dir, &f);
        let mut bytes = read_bytes(&path);
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        write_bytes(&path, &bytes);

        let (opened, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&g]);
        assert!(opened.history.is_some(), "編集履歴を失わない");
    }

    #[test]
    fn p8_a_file_that_cannot_be_read_is_dropped() {
        let (_tmp, dir) = saved_with_marks("f046-p8-unreadable");
        let (f, g) = (marks_f(), marks_g());
        let name: &'static str = Box::leak(pitch_name(&f).into_boxed_str());
        let fs = FaultyFs::open_read_denied(name);

        let (opened, loaded) = read_pitch(&dir, &fs);

        assert_loaded_set(&loaded, &[&g]);
        assert!(opened.history.is_some(), "編集履歴を失わない");
    }

    #[test]
    fn p8_a_file_that_is_not_in_the_format_is_dropped_even_if_its_name_matches() {
        let (_tmp, dir) = saved_with_marks("f046-p8-format");
        let (f, g) = (marks_f(), marks_g());
        let garbage = b"not a pitch marks file".to_vec();
        swap_listed(&dir, &f, &garbage);

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&g]);
    }

    #[test]
    fn p8_a_valid_file_under_a_name_that_is_not_its_blake3_is_dropped() {
        let (_tmp, dir) = saved_with_marks("f046-p8-name");
        let (f, g) = (marks_f(), marks_g());
        // 中身は正しい (デコードできる) F の組のファイルを、blake3 と違う 64 桁の名前に置き換える
        std::fs::remove_file(pitch_path(&dir, &f)).unwrap();
        let wrong = "c".repeat(64);
        assert_ne!(wrong, hex_of_marks(&f));
        write_bytes(
            &analysis_dir(&dir).join(format!("{wrong}.bin")),
            &pitch_bytes_of(F, &MARKS_F),
        );
        let old_hex = hex_of_marks(&f);
        let listed: Vec<String> = listed_hexes(&dir)
            .into_iter()
            .map(|hex| if hex == old_hex { wrong.clone() } else { hex })
            .collect();
        set_listed(&dir, &listed);

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&g]);
    }

    #[test]
    fn p8_a_pair_that_no_version_references_is_dropped() {
        let (_tmp, dir) = saved_with_marks("f046-p8-c");
        let (f, g, h) = (marks_f(), marks_g(), marks_h());
        // 正しい形の H の組のファイルを、名前を blake3 に合わせて `pitch_marks` に並べる。 H はどの版も参照しない
        let hex = put_pitch_file(&dir, &pitch_bytes_of(H, &MARKS_H));
        assert_eq!(hex, hex_of_marks(&h), "前提: 名前は blake3");
        let mut listed = listed_hexes(&dir);
        listed.push(hex);
        set_listed(&dir, &listed);

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&f, &g]);
    }

    #[test]
    fn p8_a_pair_of_a_source_that_the_tracks_do_not_use_is_dropped() {
        let (_tmp, dir) = saved_with_marks("f046-p8-source");
        let (f, g) = (marks_f(), marks_g());
        // 解析 F は同じでも、音源 (0xbb) が違う組 (トラックの音源は 0xaa) はどのトラックも参照しない
        swap_listed(&dir, &f, &pitch_bytes_with(0xbb, F, 48000, &MARKS_F));

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&g]);
    }

    #[test]
    fn p8_a_file_whose_sample_rate_differs_from_the_source_is_dropped() {
        let (_tmp, dir) = saved_with_marks("f046-p8-d");
        let (f, g) = (marks_f(), marks_g());
        // 音源は 48000 Hz。 F の組を 44100 Hz のファイルにする
        swap_listed(&dir, &f, &pitch_bytes_with(0xaa, F, 44100, &MARKS_F));

        let (opened, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&g]);
        assert!(opened.history.is_some(), "編集履歴を失わない");
    }

    #[test]
    fn p8_the_last_mark_must_be_below_the_source_frame_count() {
        let (_tmp, dir) = saved_with_marks("f046-p8-e");
        let (f, g) = (marks_f(), marks_g());
        // 音源は 48000 フレーム。 F の組は最後のマークが 47999 (使う)、G の組は 48000 (捨てる)
        let hex_f = swap_listed(&dir, &f, &pitch_bytes_of(F, &[100, 47999]));
        swap_listed(&dir, &g, &pitch_bytes_of(G, &[7, 48000]));

        let (opened, loaded) = read_pitch(&dir, &RealFileOps);

        assert_eq!(loaded_hexes(&loaded), vec![hex_f]);
        assert_eq!(loaded[0].0.marks(), &[SourceFrame(100), SourceFrame(47999)]);
        assert!(opened.history.is_some(), "編集履歴を失わない");
    }

    #[test]
    fn p8_a_last_mark_far_above_the_frame_count_is_dropped() {
        let (_tmp, dir) = saved_with_marks("f046-p8-e-large");
        let (f, g) = (marks_f(), marks_g());
        swap_listed(&dir, &f, &pitch_bytes_of(F, &[100, 48001]));

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&g]);
    }

    #[test]
    fn p8_a_pair_listed_twice_uses_the_first_file_in_either_order() {
        let (_tmp, dir) = saved_with_marks("f046-p8-dup");
        let first_bytes = pitch_bytes_of(F, &[100, 209, 318]);
        let second_bytes = pitch_bytes_of(F, &[100, 209]);
        let first_hex = put_pitch_file(&dir, &first_bytes);
        let second_hex = put_pitch_file(&dir, &second_bytes);
        assert_ne!(first_hex, second_hex);

        set_listed(&dir, &[first_hex.clone(), second_hex.clone()]);
        let (_, loaded) = read_pitch(&dir, &RealFileOps);
        assert_eq!(loaded_hexes(&loaded), vec![first_hex.clone()]);
        assert_eq!(loaded[0].0.marks().len(), 3);

        set_listed(&dir, &[second_hex.clone(), first_hex]);
        let (_, loaded) = read_pitch(&dir, &RealFileOps);
        assert_eq!(loaded_hexes(&loaded), vec![second_hex]);
        assert_eq!(loaded[0].0.marks().len(), 2);
    }

    #[test]
    fn p8_an_unusable_first_file_of_a_pair_does_not_hide_a_usable_second_one() {
        let (_tmp, dir) = saved_with_marks("f046-p8-dup-unusable");
        let (f, g) = (marks_f(), marks_g());
        // 1 つ目は最後のマークが音源のフレーム数と等しく、捨てる。 2 つ目は使える
        let bad_hex = put_pitch_file(&dir, &pitch_bytes_of(F, &[100, 48000]));
        set_listed(&dir, &[bad_hex, hex_of_marks(&f), hex_of_marks(&g)]);

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_loaded_set(&loaded, &[&f, &g]);
    }

    #[test]
    fn p8_without_a_history_only_the_current_document_decides_the_references() {
        let (_tmp, dir) = saved_with_marks("f046-p8-nohistory");
        let (f, g) = (marks_f(), marks_g());
        // 前提: 編集履歴があれば、現在の版 (G) も古い版 (F) も参照する
        let (_, with_history) = read_pitch(&dir, &RealFileOps);
        assert_loaded_set(&with_history, &[&f, &g]);
        std::fs::remove_file(dir.join("history.bin")).unwrap();

        let (opened, loaded) = read_pitch(&dir, &RealFileOps);

        assert!(opened.history.is_none(), "前提: 編集履歴なし");
        assert_loaded_set(&loaded, &[&g]);
    }

    #[test]
    fn p8_reading_does_not_change_the_opened_project() {
        let (_tmp, dir) = saved_with_marks("f046-p8-unchanged");
        let f = marks_f();
        std::fs::remove_file(pitch_path(&dir, &f)).unwrap();
        let mut opened = open_ok(&dir);
        read_project_analysis(&dir, &mut opened, &RealFileOps);
        let before = opened.clone();

        let loaded = read_project_pitch_marks(&dir, &opened, &RealFileOps);

        assert_eq!(loaded.len(), 1);
        assert_eq!(opened, before);
        assert!(opened.history.is_some());
    }

    // ---- f066: 求め方の版が 1 のファイルは捨てる (M7 の vox-io の段、M8) ----

    /// `dir` の `project.json` と、`analysis\` の全ファイル (名前順) のバイト列。
    fn bytes_under(dir: &Path) -> (Vec<u8>, Vec<(String, Vec<u8>)>) {
        let analysis = analysis_names(dir)
            .into_iter()
            .map(|name| {
                let bytes = read_bytes(&analysis_dir(dir).join(&name));
                (name, bytes)
            })
            .collect();
        (read_bytes(&dir.join("project.json")), analysis)
    }

    #[test]
    fn a_pitch_marks_file_of_method_version_1_is_dropped() {
        let tmp = TempDir::new("f066-v1-dropped");
        let dir = tmp.path().join("song.voxproj");
        let content = marked(&[F, G], Vec::new());
        assert_eq!(save_marked(&dir, &content, &RealFileOps), Ok(()));
        let bytes_v1 = pitch_bytes_with_version(0xaa, F, 48000, 1, &MARKS_F);
        let hex = put_pitch_file(&dir, &bytes_v1);
        set_listed(&dir, std::slice::from_ref(&hex));
        let before = bytes_under(&dir);
        assert!(
            before
                .1
                .iter()
                .any(|(name, _)| *name == format!("{hex}.bin")),
            "前提: 版 1 のファイルが analysis にある"
        );

        let (opened, loaded) = read_pitch(&dir, &RealFileOps);

        assert_eq!(loaded, Vec::new());
        assert!(opened.history.is_some(), "編集履歴を失わない");
        assert_eq!(
            bytes_under(&dir),
            before,
            "読むだけ。 何も消さず書き換えない"
        );
        assert_eq!(
            listed_hexes(&dir),
            vec![hex],
            "pitch_marks の並びもそのまま"
        );
    }

    #[test]
    fn pitch_marks_files_of_method_versions_2_and_3_are_used() {
        let tmp = TempDir::new("f066-v2-v3-used");
        let dir = tmp.path().join("song.voxproj");
        let content = marked(&[F, G], Vec::new());
        assert_eq!(save_marked(&dir, &content, &RealFileOps), Ok(()));
        let hex_f = put_pitch_file(&dir, &pitch_bytes_with_version(0xaa, F, 48000, 2, &MARKS_F));
        let hex_g = put_pitch_file(&dir, &pitch_bytes_with_version(0xaa, G, 48000, 3, &MARKS_G));
        set_listed(&dir, &[hex_f.clone(), hex_g.clone()]);

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_eq!(loaded_hexes(&loaded), vec![hex_f, hex_g]);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].0.method_version(), 2);
        assert_eq!(loaded[0].0.analysis(), &hash_of(F));
        assert_eq!(loaded[1].0.method_version(), 3);
        assert_eq!(loaded[1].0.analysis(), &hash_of(G));
    }

    #[test]
    fn a_version_1_file_listed_before_a_version_2_file_of_the_same_pair_gives_the_version_2_file() {
        let tmp = TempDir::new("f066-v1-then-v2");
        let dir = tmp.path().join("song.voxproj");
        let content = marked(&[F, G], Vec::new());
        assert_eq!(save_marked(&dir, &content, &RealFileOps), Ok(()));
        let hex_v1 = put_pitch_file(
            &dir,
            &pitch_bytes_with_version(0xaa, F, 48000, 1, &[100, 209, 318]),
        );
        let hex_v2 = put_pitch_file(
            &dir,
            &pitch_bytes_with_version(0xaa, F, 48000, 2, &[100, 209]),
        );
        assert_ne!(hex_v1, hex_v2);
        set_listed(&dir, &[hex_v1, hex_v2.clone()]);

        let (_, loaded) = read_pitch(&dir, &RealFileOps);

        assert_eq!(loaded_hexes(&loaded), vec![hex_v2]);
        assert_eq!(loaded[0].0.method_version(), 2);
        assert_eq!(loaded[0].0.marks(), &[SourceFrame(100), SourceFrame(209)]);
    }
}

// ---- f067: 揺れとドリフトの倍率の解析値 (`base`) を読み込みで 1.0 にそろえる ----
// 期待値は feature doc (f067) の検証項目 B2〜B5・B7 の literal。 `f64` のビット列は 16 進数で直接書く。
// 版 2〜版 14 のファイルを、`project.json` の現在の版の音符と、`history.bin` の各版の音符を JSON で書き換えて作る。
// 注意: テストは版を `for version in [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]` に固定している。 保存形式の版を上げる次の feature (版 15 にする feature) は、この一覧 (B2〜B5・B7 のすべて) に新しい版を足す。

/// 1.0 の `f64` のビット列。
const ONE_BITS: u64 = 0x3FF0_0000_0000_0000;

/// そろえる対象の 2 つの層の名前。
const SCALE_LAYERS: [&str; 2] = ["modulation_scale", "drift_scale"];

/// 範囲を超える数 (`1e400`) の文字列に書き換えるための目印の数。
const SENTINEL: &str = "123456789.125";

/// 書き換える場所。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scope {
    /// `project.json` の音符だけ。
    ProjectOnly,
    /// `history.bin` のすべての版の音符だけ。
    HistoryAll,
    /// `history.bin` の現在の版の音符だけ。
    HistoryCurrent,
    /// `history.bin` の現在の版以外の版の音符だけ。
    HistoryNonCurrent,
    /// `project.json` と `history.bin` のすべての版の音符。
    Everywhere,
}

/// 版 0 (現在の版でない。 音符 1 のフレーズ、音量 -3.0) と版 1 (現在の版。 音符 2 のフレーズ) の履歴を、版 `version` で
/// 保存する。 フレーズが版ごとに別なので、`history.bin` の版ごとに音符の JSON が別になる。
fn f067_saved(label: &str, version: u32) -> (TempDir, PathBuf) {
    let old = Document::from_parts(
        vec![Arc::new(Track {
            volume_db: -3.0,
            ..cover_with(
                1,
                "vocal",
                Some(analysis_of(vec![phrase_of(vec![note1()])], 3)),
            )
        })],
        TrackId(2),
    );
    let current = doc_with_analysis(Some(analysis_of(vec![phrase_of(vec![note2()])], 3)));
    let history = HistoryData {
        versions: vec![old, current.clone()],
        current: 1,
    };
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    let result = write_project(
        &dir,
        &project_with(current),
        &history,
        &RealFileOps,
        version,
    );
    assert_eq!(result, Ok(()), "保存できる");
    if (5..=7).contains(&version) {
        reshape_to_v7(&dir);
    }
    (tmp, dir)
}

fn edit_phrase_notes(phrase: &mut Value, edit: &dyn Fn(&mut Value)) {
    for note in phrase["notes"].as_array_mut().expect("notes は配列") {
        edit(note);
    }
}

/// `history.bin` の版 `version` が参照するフレーズの鍵。
fn history_phrase_keys(history: &Value, version: usize) -> Vec<String> {
    let mut keys = Vec::new();
    for track_key in history["versions"][version]["tracks"]
        .as_array()
        .expect("tracks は配列")
    {
        let track = &history["tracks"][track_key.as_str().expect("鍵")];
        for key in track["analysis"]["phrases"]
            .as_array()
            .expect("phrases は配列")
        {
            keys.push(key.as_str().expect("鍵").to_string());
        }
    }
    keys
}

/// `f067_saved` のファイルの音符のうち `scope` のものに `variant` を適用して書き戻す。 どの音符にも (`scope` に関わらず)
/// `center.base` に 6950.5、`gain_db.base` に 2.5 を置く。 そろえる対象でない層が読んだ値のままであることを確かめるため。
/// 現在の版の音符の `project.json` と `history.bin` が、`variant` 以外で食い違わないようにするためにも要る。
fn f067_write(
    label: &str,
    version: u32,
    scope: Scope,
    variant: &dyn Fn(&mut Value),
) -> (TempDir, PathBuf) {
    let (tmp, dir) = f067_saved(label, version);
    let context = |note: &mut Value| {
        note["center"]["base"] = json!(6950.5);
        note["gain_db"]["base"] = json!(2.5);
    };
    edit_json(&dir, "project.json", |project| {
        let phrases = project["document"]["tracks"][0]["analysis"]["phrases"]
            .as_array_mut()
            .expect("phrases は配列");
        for phrase in phrases {
            edit_phrase_notes(phrase, &context);
            if matches!(scope, Scope::ProjectOnly | Scope::Everywhere) {
                edit_phrase_notes(phrase, variant);
            }
        }
    });
    let mut history = read_history_json(&dir);
    let current = usize::try_from(history["current"].as_u64().expect("current")).expect("usize");
    let current_keys = history_phrase_keys(&history, current);
    let all_keys: Vec<String> = history["phrases"]
        .as_object()
        .expect("phrases はオブジェクト")
        .keys()
        .cloned()
        .collect();
    assert_eq!(all_keys.len(), 2, "フレーズは版ごとに 1 つ");
    assert_eq!(current_keys.len(), 1, "現在の版のフレーズは 1 つ");
    for key in &all_keys {
        let is_current = current_keys.contains(key);
        let phrase = &mut history["phrases"][key.as_str()];
        edit_phrase_notes(phrase, &context);
        let applies = match scope {
            Scope::ProjectOnly => false,
            Scope::HistoryAll | Scope::Everywhere => true,
            Scope::HistoryCurrent => is_current,
            Scope::HistoryNonCurrent => !is_current,
        };
        if applies {
            edit_phrase_notes(phrase, variant);
        }
    }
    write_history(&dir, version, &history);
    (tmp, dir)
}

/// 層 `layer` の `base` を `base` にする書き換え。
fn set_scale_base(layer: &'static str, base: Value) -> impl Fn(&mut Value) {
    move |note| note[layer]["base"] = base.clone()
}

fn notes_of(document: &Document) -> Vec<Note> {
    analysis_of_first_track(document)
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().to_vec())
        .collect()
}

/// `document` のすべての音符で、2 つの倍率の `base` が 1.0 (ビット列 `0x3FF0000000000000`)、`center.base` と
/// `gain_db.base` が `f067_write` が置いた値のまま。
fn assert_scale_bases_are_one(document: &Document, label: &str) {
    let notes = notes_of(document);
    assert!(!notes.is_empty(), "{label}: 音符がある");
    for note in &notes {
        assert_eq!(
            note.modulation_scale.base.to_bits(),
            ONE_BITS,
            "{label}: modulation_scale.base ({})",
            note.modulation_scale.base
        );
        assert_eq!(
            note.drift_scale.base.to_bits(),
            ONE_BITS,
            "{label}: drift_scale.base ({})",
            note.drift_scale.base
        );
        assert_eq!(note.center.base, Cents(6950.5), "{label}: center.base");
        assert_eq!(note.gain_db.base, 2.5, "{label}: gain_db.base");
    }
}

/// 履歴を読めて、現在の版以外を含むすべての版の音符で `assert_scale_bases_are_one` が成り立つ。
fn assert_history_scale_bases_are_one(opened: &OpenedProject, label: &str) {
    let history = opened.history.as_ref();
    assert!(history.is_some(), "{label}: {HISTORY_CORRUPT}");
    let history = history.unwrap();
    assert_eq!(history.versions.len(), 2, "{label}");
    for (index, version) in history.versions.iter().enumerate() {
        assert_scale_bases_are_one(version, &format!("{label} 版 {index}"));
    }
}

#[test]
fn b2_non_unit_scale_bases_are_read_as_one_in_project_json_and_history_bin() {
    let values = [
        1.0,
        1.0000000000000002,
        0.9999999999999999,
        0.0,
        -0.0,
        0.5,
        1.5,
        -2.0,
    ];
    for version in [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] {
        for scope in [Scope::ProjectOnly, Scope::HistoryAll] {
            for layer in SCALE_LAYERS {
                for value in values {
                    let label = format!("版 {version}、{scope:?}、{layer}.base = {value:?}");
                    let variant = set_scale_base(layer, json!(value));
                    let (_tmp, dir) = f067_write("b2", version, scope, &variant);

                    let opened = open_ok(&dir);

                    assert_scale_bases_are_one(&opened.project.document, &label);
                    if scope == Scope::HistoryAll {
                        assert_history_scale_bases_are_one(&opened, &label);
                    }
                }
            }
        }
    }
}

#[test]
fn b3_scale_manuals_keep_their_bits() {
    // (書く値, 読んだときのビット列)。 `None` は `null`
    let manuals: [(Option<f64>, Option<u64>); 4] = [
        (None, None),
        (Some(1.0), Some(0x3FF0_0000_0000_0000)),
        (Some(0.5), Some(0x3FE0_0000_0000_0000)),
        (Some(2.5), Some(0x4004_0000_0000_0000)),
    ];
    let bits = |manual: Option<f64>| manual.map(f64::to_bits);
    for version in [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] {
        // `manual` は食い違うと編集履歴を使わない決まりなので、`project.json` と `history.bin` の両方に置く
        for scope in [Scope::ProjectOnly, Scope::Everywhere] {
            for (index, (modulation, modulation_bits)) in manuals.iter().enumerate() {
                // ドリフトには別の値を割り当てて、2 つの層の取り違えを見分ける
                let (drift, drift_bits) = manuals[(index + 1) % manuals.len()];
                let label =
                    format!("版 {version}、{scope:?}、modulation {modulation:?}、drift {drift:?}");
                let variant = |note: &mut Value| {
                    // 手動値のうち 1 つは、そろえる前の `base` と同じ値 (0.5)
                    note["modulation_scale"]["base"] = json!(0.5);
                    note["modulation_scale"]["manual"] = json!(modulation);
                    note["drift_scale"]["base"] = json!(1.5);
                    note["drift_scale"]["manual"] = json!(drift);
                };
                let (_tmp, dir) = f067_write("b3", version, scope, &variant);

                let opened = open_ok(&dir);

                let mut documents = vec![opened.project.document.clone()];
                if scope == Scope::Everywhere {
                    assert_history_scale_bases_are_one(&opened, &label);
                    documents.extend(opened.history.as_ref().unwrap().versions.clone());
                }
                for document in documents {
                    for note in notes_of(&document) {
                        assert_eq!(
                            bits(note.modulation_scale.manual),
                            *modulation_bits,
                            "{label}: modulation_scale.manual"
                        );
                        assert_eq!(
                            bits(note.drift_scale.manual),
                            drift_bits,
                            "{label}: drift_scale.manual"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn b4_null_string_and_out_of_range_bases_are_still_invalid() {
    for version in [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] {
        for layer in SCALE_LAYERS {
            // 比べる側: 範囲の中の 1.0 以外の値 (0.5) は、project.json でも履歴の現在の版以外でも開ける
            let control = set_scale_base(layer, json!(0.5));
            let (_tmp, dir) =
                f067_write("b4-control-project", version, Scope::ProjectOnly, &control);
            assert!(open(&dir).is_ok(), "版 {version}、{layer}: 0.5 は開ける");
            let (_tmp, dir) = f067_write(
                "b4-control-history",
                version,
                Scope::HistoryNonCurrent,
                &control,
            );
            let opened = open_ok(&dir);
            assert!(
                opened.history.is_some(),
                "版 {version}、{layer}: {HISTORY_CORRUPT}"
            );

            // `null` と文字列: project.json は開けない。 履歴の現在の版以外にあると、編集履歴を読み込めない
            for (name, bad) in [("null", Value::Null), ("文字列", json!("1.0"))] {
                let label = format!("版 {version}、{layer}.base が {name}");
                let variant = set_scale_base(layer, bad);
                let (_tmp, dir) = f067_write("b4-project", version, Scope::ProjectOnly, &variant);
                assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
                let (_tmp, dir) =
                    f067_write("b4-history", version, Scope::HistoryNonCurrent, &variant);
                let opened = open_ok(&dir);
                assert_eq!(volume_of(&opened), 0.0, "{label}");
                assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
            }

            // `f64` の範囲を超える数 (`1e400`): JSON 全体の解析が失敗する。 project.json は開けない。
            // history.bin は、現在の版にあっても、それ以外の版にあっても、編集履歴を読み込めない
            let marker = set_scale_base(layer, json!(123456789.125));
            let (_tmp, dir) = f067_write("b4-big-project", version, Scope::ProjectOnly, &marker);
            replace_in_file(&dir.join("project.json"), SENTINEL, "1e400");
            assert_eq!(
                open(&dir).err(),
                Some(OpenError::CannotOpen),
                "版 {version}、{layer}: project.json の 1e400"
            );
            for scope in [Scope::HistoryCurrent, Scope::HistoryNonCurrent] {
                let (_tmp, dir) = f067_write("b4-big-history", version, scope, &marker);
                replace_in_file(&dir.join("history.bin"), SENTINEL, "1e400");
                let opened = open_ok(&dir);
                assert_eq!(volume_of(&opened), 0.0, "版 {version}、{layer}、{scope:?}");
                assert_eq!(
                    opened.history, None,
                    "版 {version}、{layer}、{scope:?}: 1e400 は {HISTORY_CORRUPT}"
                );
            }
        }
    }
}

#[test]
fn b5_every_history_version_is_normalized_and_one_sided_differences_still_match() {
    let variant = |note: &mut Value| {
        note["modulation_scale"]["base"] = json!(0.5);
        note["drift_scale"]["base"] = json!(1.5);
    };
    for version in [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] {
        // 現在の版とそれ以外の版の両方 (project.json も)。 どの版も 1.0 で、Undo で戻る版も 1.0
        let (_tmp, dir) = f067_write("b5-all", version, Scope::Everywhere, &variant);
        let opened = open_ok(&dir);
        assert_scale_bases_are_one(&opened.project.document, &format!("版 {version}、すべて"));
        assert_history_scale_bases_are_one(&opened, &format!("版 {version}、すべて"));
        let history = opened.history.as_ref().unwrap();
        assert_eq!(history.current, 1);
        assert_eq!(history.versions[history.current], opened.project.document);

        // 片方だけ: そろえた後に同じになるので、編集履歴を読める
        for scope in [
            Scope::ProjectOnly,
            Scope::HistoryCurrent,
            Scope::HistoryNonCurrent,
        ] {
            let label = format!("版 {version}、{scope:?}");
            let (_tmp, dir) = f067_write("b5-one-sided", version, scope, &variant);
            let opened = open_ok(&dir);
            assert_scale_bases_are_one(&opened.project.document, &label);
            assert_history_scale_bases_are_one(&opened, &label);
        }
    }
}

#[test]
fn b7_saving_writes_unit_bases_to_every_version() {
    let variant = |note: &mut Value| {
        note["modulation_scale"]["base"] = json!(0.5);
        note["modulation_scale"]["manual"] = json!(2.5);
        note["drift_scale"]["base"] = json!(1.5);
        note["drift_scale"]["manual"] = json!(0.75);
    };
    let notes_are_written_as_expected = |notes: &mut dyn Iterator<Item = &Value>, label: &str| {
        let mut count = 0;
        for note in notes {
            count += 1;
            assert_eq!(note["modulation_scale"]["base"], json!(1.0), "{label}");
            assert_eq!(note["modulation_scale"]["manual"], json!(2.5), "{label}");
            assert_eq!(note["drift_scale"]["base"], json!(1.0), "{label}");
            assert_eq!(note["drift_scale"]["manual"], json!(0.75), "{label}");
            assert_eq!(note["center"]["base"], json!(6950.5), "{label}");
            assert_eq!(note["gain_db"]["base"], json!(2.5), "{label}");
        }
        assert!(count > 0, "{label}: 音符がある");
    };
    for version in [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] {
        let (_tmp, dir) = f067_write("b7-source", version, Scope::Everywhere, &variant);
        let opened = open_ok(&dir);
        let history = opened.history.clone();
        assert!(history.is_some(), "版 {version}: {HISTORY_CORRUPT}");
        let history = history.unwrap();

        let tmp = TempDir::new("b7-saved");
        let saved_dir = tmp.path().join("resaved.voxproj");
        let result = write_project_v3(&saved_dir, &opened.project, &history, &RealFileOps);
        assert_eq!(result, Ok(()), "保存できる");

        let project = read_json(&saved_dir, "project.json");
        let mut project_notes = project["document"]["tracks"][0]["analysis"]["phrases"]
            .as_array()
            .expect("phrases は配列")
            .iter()
            .flat_map(|phrase| phrase["notes"].as_array().expect("notes は配列"));
        notes_are_written_as_expected(&mut project_notes, &format!("版 {version}、project.json"));
        let written = read_history_json(&saved_dir);
        let mut history_notes = written["phrases"]
            .as_object()
            .expect("phrases はオブジェクト")
            .values()
            .flat_map(|phrase| phrase["notes"].as_array().expect("notes は配列"));
        notes_are_written_as_expected(&mut history_notes, &format!("版 {version}、history.bin"));
        assert_eq!(
            written["phrases"].as_object().unwrap().len(),
            2,
            "すべての版のフレーズを書く"
        );

        // 開き直すと、保存の前と同じドキュメントと編集履歴
        let reopened = open_ok(&saved_dir);
        assert_eq!(reopened.project, opened.project, "版 {version}");
        assert_eq!(reopened.history, Some(history), "版 {version}");
    }
}

// ---- f051: 描いたカーブ (`curve_override`) と境界の印 (`boundaries_edited`)、保存形式の版 4 ----
// 期待値は feature doc (f051) の `### 保存形式の版 4` と NS15〜NS18 の literal。

/// 点 (元音源時刻, 相対値) の列から区間を作る。
fn curve_span(points: &[(u64, f64)]) -> CurveSpan {
    let span = CurveSpan::new(
        points
            .iter()
            .map(|&(frame, cents)| (SourceFrame(frame), Cents(cents)))
            .collect(),
    );
    assert!(span.is_some(), "区間を作れる: {points:?}");
    span.unwrap()
}

/// `note` の `src` の中に収まる区間の列から、描いたカーブを作る。
fn curve_of(spans: Vec<CurveSpan>, note: &Note) -> CurveOverride {
    let curve = CurveOverride::new(spans, note.src);
    assert!(curve.is_some(), "描いたカーブを作れる");
    curve.unwrap()
}

/// 区間 1 つの描いたカーブと境界の印を持つ音符 (音符 1 の値のまま)。 `src` は 4800..9600。
fn note_with_one_span() -> Note {
    let note = note1();
    Note {
        curve_override: Some(curve_of(
            vec![curve_span(&[(4900, 0.0), (5500, -12.5), (9599, 30.0)])],
            &note,
        )),
        boundaries_edited: true,
        ..note
    }
}

/// 区間 2 つの描いたカーブと境界の印を持つ音符 (音符 2 の値のまま)。 `src` は 14400..19200。
fn note_with_two_spans() -> Note {
    let note = note2();
    Note {
        curve_override: Some(curve_of(
            vec![
                curve_span(&[(14500, 5.5), (15000, -5.5)]),
                curve_span(&[(16000, 0.0), (19199, 100.0)]),
            ],
            &note,
        )),
        boundaries_edited: true,
        ..note
    }
}

fn curve_document() -> Document {
    doc_with_analysis(Some(analysis_of(
        vec![
            phrase_of(vec![note_with_one_span()]),
            phrase_of(vec![note_with_two_spans()]),
        ],
        3,
    )))
}

#[test]
fn ns15_a_curve_and_a_boundary_mark_round_trip() {
    let document = curve_document();
    let history = HistoryData {
        versions: vec![doc_with_analysis(None), document.clone()],
        current: 1,
    };
    let data = project_with(document);
    let (_tmp, dir) = save_to_new_dir("ns15", &data, &history);

    // 保存したファイルの版が 10
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(10));
    assert_eq!(
        history_header(&dir),
        vec![
            0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x0A, 0x00, 0x00, 0x00
        ]
    );
    // 書かれた形: 区間の配列、点は [元音源時刻, 相対値]
    let project = read_json(&dir, "project.json");
    let phrases = &project["document"]["tracks"][0]["analysis"]["phrases"];
    assert_eq!(
        phrases[0]["notes"][0]["curve_override"],
        json!([[[4900, 0.0], [5500, -12.5], [9599, 30.0]]])
    );
    assert_eq!(phrases[0]["notes"][0]["boundaries_edited"], json!(true));
    assert_eq!(
        phrases[1]["notes"][0]["curve_override"],
        json!([
            [[14500, 5.5], [15000, -5.5]],
            [[16000, 0.0], [19199, 100.0]]
        ])
    );
    assert_eq!(phrases[1]["notes"][0]["boundaries_edited"], json!(true));
    let written = read_history_json(&dir);
    let history_notes: Vec<&Value> = written["phrases"]
        .as_object()
        .expect("phrases はオブジェクト")
        .values()
        .flat_map(|phrase| phrase["notes"].as_array().expect("notes は配列"))
        .collect();
    assert_eq!(history_notes.len(), 2, "音符を持つフレーズは 2 つ");
    assert!(history_notes.iter().all(|note| {
        note["boundaries_edited"] == json!(true)
            && note["curve_override"]
                .as_array()
                .is_some_and(|c| !c.is_empty())
    }));

    // 開くと同じ値 (project.json と history.bin の両方)
    let opened = open_ok(&dir);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
    let notes = notes_of(&opened.project.document);
    assert_eq!(notes[0].curve_override, note_with_one_span().curve_override);
    assert_eq!(
        notes[1].curve_override,
        note_with_two_spans().curve_override
    );
    assert_eq!(notes[0].curve_override.as_ref().unwrap().spans().len(), 1);
    assert_eq!(notes[1].curve_override.as_ref().unwrap().spans().len(), 2);
    assert!(notes[0].boundaries_edited && notes[1].boundaries_edited);
}

/// 版 3 以前の形にするため、`project.json` と `history.bin` のすべての音符から `boundaries_edited` を除く。
fn strip_boundaries_edited(dir: &Path, history_version: u32) {
    let strip = |notes: &mut Value| {
        for note in notes.as_array_mut().expect("notes は配列") {
            assert!(
                note.as_object_mut()
                    .unwrap()
                    .remove("boundaries_edited")
                    .is_some()
            );
        }
    };
    edit_json(dir, "project.json", |project| {
        for phrase in project["document"]["tracks"][0]["analysis"]["phrases"]
            .as_array_mut()
            .expect("phrases は配列")
        {
            strip(&mut phrase["notes"]);
        }
    });
    let mut history = read_history_json(dir);
    for phrase in history["phrases"]
        .as_object_mut()
        .expect("phrases はオブジェクト")
        .values_mut()
    {
        strip(&mut phrase["notes"]);
    }
    write_history(dir, history_version, &history);
}

#[test]
fn ns16_v1_v2_v3_projects_open_as_v4() {
    // 版 2・版 3: 音符を持つ (`boundaries_edited` のない形にして開く)
    let expected_document = doc_with_analysis(Some(two_phrase_analysis()));
    let expected_history = HistoryData {
        versions: vec![doc_with_analysis(None), expected_document.clone()],
        current: 1,
    };
    for version in [2u32, 3] {
        let tmp = TempDir::new("ns16");
        let dir = tmp.path().join("song.voxproj");
        let result = write_project(
            &dir,
            &project_with(expected_document.clone()),
            &expected_history,
            &RealFileOps,
            version,
        );
        assert_eq!(result, Ok(()), "保存できる");
        strip_boundaries_edited(&dir, version);
        edit_json(&dir, "project.json", |project| {
            project["schema_version"] = json!(version);
            if version == 2 {
                project.as_object_mut().unwrap().remove("pitch_marks");
            }
        });
        // 前提: 版 `version` の形になっている
        let before = read_json(&dir, "project.json");
        assert_eq!(before["schema_version"], json!(version));
        assert!(
            before["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]
                .get("boundaries_edited")
                .is_none()
        );
        assert_eq!(&history_header(&dir)[8..], &[version as u8, 0, 0, 0]);

        let opened = open_ok(&dir);

        let notes = notes_of(&opened.project.document);
        assert_eq!(notes.len(), 2, "版 {version}");
        for note in &notes {
            assert!(!note.boundaries_edited, "版 {version}");
            assert_eq!(note.curve_override, None, "版 {version}");
        }
        assert_eq!(opened.project.document, expected_document, "版 {version}");
        // 編集履歴の版の数が変わらず、どの版の音符も同じ
        let history = opened.history.expect("編集履歴を読める");
        assert_eq!(history.versions.len(), 2, "版 {version}");
        assert_eq!(history.current, 1, "版 {version}");
        assert_eq!(history, expected_history, "版 {version}");
        for note in notes_of(&history.versions[1]) {
            assert!(!note.boundaries_edited && note.curve_override.is_none());
        }
    }

    // 版 1: 音符を持たない。 編集履歴の版の数が変わらない
    let tmp = TempDir::new("ns16-v1");
    let dir = tmp.path().join("song.voxproj");
    let history = history_of(&[0.0, 1.0, 2.0], 2);
    let result = write_project_v10(&dir, &project_with(doc(2.0)), &history, &RealFileOps);
    assert_eq!(result, Ok(()));
    strip_key_and_auto_pitch(&dir);
    downgrade_to_v1(&dir);
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(1));
    let opened = open_ok(&dir);
    assert_eq!(opened.project.document, doc(2.0));
    let read = opened.history.expect("編集履歴を読める");
    assert_eq!(read.versions.len(), 3);
    assert_eq!(read.current, 2);
    assert_eq!(read, history);
}

#[test]
fn the_v3_to_v4_migrations_add_boundaries_edited_false_to_every_note() {
    let project = json!({
        "schema_version": 3,
        "sources": [],
        "document": {
            "next_track_id": 4,
            "tracks": [
                { "id": 1, "analysis": { "frames": "x", "phrases": [
                    { "notes": [ { "id": 1 }, { "id": 2, "boundaries_edited": true }, 7 ] },
                    { "notes": [ { "id": 3, "curve_override": null } ] },
                    5,
                    { "notes": 9 }
                ] } },
                { "id": 2, "analysis": null },
                { "id": 3 },
                8
            ]
        }
    });
    let migrated = migrate_project_v3_to_v4(project);
    assert_eq!(
        migrated,
        json!({
            "schema_version": 3,
            "sources": [],
            "document": {
                "next_track_id": 4,
                "tracks": [
                    { "id": 1, "analysis": { "frames": "x", "phrases": [
                        { "notes": [
                            { "id": 1, "boundaries_edited": false },
                            { "id": 2, "boundaries_edited": false },
                            7
                        ] },
                        { "notes": [ { "id": 3, "curve_override": null, "boundaries_edited": false } ] },
                        5,
                        { "notes": 9 }
                    ] } },
                    { "id": 2, "analysis": null },
                    { "id": 3 },
                    8
                ]
            }
        }),
        "音符だけに足し、ほかは変えない (オブジェクトでないものも)"
    );
    // 形が違うものはそのまま通す
    assert_eq!(migrate_project_v3_to_v4(json!(7)), json!(7));
    assert_eq!(migrate_project_v3_to_v4(json!({})), json!({}));

    let history = json!({
        "phrases": {
            "h1": { "notes": [ { "id": 1 }, { "id": 2, "boundaries_edited": true } ] },
            "h2": { "notes": [ { "id": 3, "curve_override": null }, "x" ] },
            "h3": 5,
            "h4": { "notes": 9 }
        },
        "tracks": { "t1": { "id": 1, "analysis": null } },
        "versions": [ { "next_track_id": 2, "tracks": ["t1"] } ],
        "current": 0
    });
    let migrated = migrate_history_v3_to_v4(history);
    assert_eq!(
        migrated,
        json!({
            "phrases": {
                "h1": { "notes": [
                    { "id": 1, "boundaries_edited": false },
                    { "id": 2, "boundaries_edited": false }
                ] },
                "h2": { "notes": [
                    { "id": 3, "curve_override": null, "boundaries_edited": false },
                    "x"
                ] },
                "h3": 5,
                "h4": { "notes": 9 }
            },
            "tracks": { "t1": { "id": 1, "analysis": null } },
            "versions": [ { "next_track_id": 2, "tracks": ["t1"] } ],
            "current": 0
        })
    );
    assert_eq!(migrate_history_v3_to_v4(json!([1])), json!([1]));
    assert_eq!(migrate_history_v3_to_v4(json!({})), json!({}));
}

/// 音符 (フレーズ 0 の音符 0。 `src` は 4800..9600) を書き換える場合。
fn note_edit(label: &str, edit: impl Fn(&mut Value) + 'static) -> (String, TrackEdit) {
    edit_case(label, move |track| edit(note_of(track, 0, 0)))
}

#[test]
fn ns17_invalid_v4_note_keys_cannot_be_opened() {
    let set_curve = |curve: Value| move |note: &mut Value| note["curve_override"] = curve.clone();
    let cases: Vec<(String, TrackEdit)> = vec![
        note_edit("boundaries_edited がない", |note| {
            assert!(
                note.as_object_mut()
                    .unwrap()
                    .remove("boundaries_edited")
                    .is_some()
            )
        }),
        note_edit("boundaries_edited が文字列 \"true\"", |note| {
            note["boundaries_edited"] = json!("true")
        }),
        note_edit("boundaries_edited が数 1", |note| {
            note["boundaries_edited"] = json!(1)
        }),
        note_edit("boundaries_edited が null", |note| {
            note["boundaries_edited"] = Value::Null
        }),
        note_edit("curve_override が数 0", set_curve(json!(0))),
        note_edit("curve_override がオブジェクト", set_curve(json!({}))),
        note_edit("curve_override が文字列", set_curve(json!("x"))),
        note_edit("curve_override がない", |note| {
            assert!(
                note.as_object_mut()
                    .unwrap()
                    .remove("curve_override")
                    .is_some()
            )
        }),
        note_edit("curve_override が空の配列", set_curve(json!([]))),
        note_edit("区間が空の配列", set_curve(json!([[]]))),
        note_edit("点が 1 つの区間", set_curve(json!([[[5000, 0.0]]]))),
        note_edit(
            "2 つ目の区間の点が 1 つ",
            set_curve(json!([[[5000, 0.0], [5100, 0.0]], [[6000, 0.0]]])),
        ),
        note_edit(
            "同じ時刻の点",
            set_curve(json!([[[5000, 0.0], [5000, 1.0]]])),
        ),
        note_edit(
            "減る時刻の点",
            set_curve(json!([[[5100, 0.0], [5000, 1.0]]])),
        ),
        note_edit(
            "src.end の点",
            set_curve(json!([[[5000, 0.0], [9600, 1.0]]])),
        ),
        note_edit(
            "src.start より 1 前の点",
            set_curve(json!([[[4799, 0.0], [5000, 1.0]]])),
        ),
        note_edit(
            "区間が接する (前の最後の点と次の最初の点が同じ時刻)",
            set_curve(json!([
                [[5000, 0.0], [6000, 0.0]],
                [[6000, 0.0], [7000, 0.0]]
            ])),
        ),
        note_edit(
            "区間が重なる",
            set_curve(json!([
                [[5000, 0.0], [6000, 0.0]],
                [[5900, 0.0], [7000, 0.0]]
            ])),
        ),
        note_edit(
            "区間の順が逆",
            set_curve(json!([
                [[7000, 0.0], [8000, 0.0]],
                [[5000, 0.0], [6000, 0.0]]
            ])),
        ),
        note_edit(
            "相対値が文字列",
            set_curve(json!([[[5000, "0.0"], [6000, 0.0]]])),
        ),
        note_edit(
            "相対値が null",
            set_curve(json!([[[5000, 0.0], [6000, null]]])),
        ),
        note_edit(
            "元音源時刻が文字列",
            set_curve(json!([[["5000", 0.0], [6000, 0.0]]])),
        ),
        note_edit(
            "元音源時刻が小数",
            set_curve(json!([[[5000.5, 0.0], [6000, 0.0]]])),
        ),
        note_edit(
            "元音源時刻が負",
            set_curve(json!([[[-1, 0.0], [6000, 0.0]]])),
        ),
        note_edit(
            "点が 3 要素",
            set_curve(json!([[[5000, 0.0, 1.0], [6000, 0.0]]])),
        ),
        note_edit("点が 1 要素", set_curve(json!([[[5000], [6000, 0.0]]]))),
        note_edit(
            "点がオブジェクト",
            set_curve(json!([[{ "t": 5000, "v": 0.0 }, [6000, 0.0]]])),
        ),
        note_edit("区間が数", set_curve(json!([1]))),
    ];
    // 対照: 書き換えない土台は、project.json でも history.bin でも開ける
    let control = open_project_with_track_edit("ns17-control", &|_| {});
    assert!(control.is_ok(), "{control:?}");
    let control = open_history_with_track_edit("ns17-history-control", &|_| {});
    assert!(control.history.is_some(), "{HISTORY_CORRUPT}");

    assert_eq!(cases.len(), 28);
    for (label, edit) in &cases {
        // project.json の不正は「開けない」
        let result = open_project_with_track_edit("ns17-project", edit.as_ref());
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
        // history.bin の不正 (現在の版以外の版にだけある) は「編集履歴を読み込めなかった」
        let opened = open_history_with_track_edit("ns17-history", edit.as_ref());
        assert_eq!(volume_of(&opened), 0.0, "{label}");
        assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
    }
}

#[test]
fn ns17_the_boundary_values_of_a_curve_override_open() {
    let note_src = SourceRange {
        start: SourceFrame(4800),
        end: SourceFrame(9600),
    };
    let expected = |spans: Vec<CurveSpan>| {
        Some(curve_of(
            spans,
            &Note {
                src: note_src,
                ..note1()
            },
        ))
    };
    // (ラベル, 書く curve_override, 読んだ値)
    let cases: Vec<(&str, Value, Option<CurveOverride>)> = vec![
        (
            "src.start の点",
            json!([[[4800, 0.0], [5000, 1.0]]]),
            expected(vec![curve_span(&[(4800, 0.0), (5000, 1.0)])]),
        ),
        (
            "src.end - 1 の点",
            json!([[[5000, 0.0], [9599, 1.0]]]),
            expected(vec![curve_span(&[(5000, 0.0), (9599, 1.0)])]),
        ),
        (
            "1 フレーム離れる区間",
            json!([[[5000, 0.0], [6000, 0.0]], [[6001, 0.0], [7000, 0.0]]]),
            expected(vec![
                curve_span(&[(5000, 0.0), (6000, 0.0)]),
                curve_span(&[(6001, 0.0), (7000, 0.0)]),
            ]),
        ),
        (
            "点が 2 つの区間 (整数で書いた相対値)",
            json!([[[5000, 0], [5001, -3]]]),
            expected(vec![curve_span(&[(5000, 0.0), (5001, -3.0)])]),
        ),
        ("null", Value::Null, None),
    ];
    for (label, written, expected) in cases {
        let edit = move |track: &mut Value| {
            let note = note_of(track, 0, 0);
            note["curve_override"] = written.clone();
            note["boundaries_edited"] = json!(true);
        };
        for analysis in read_analysis_both_ways("ns17-boundary", &edit) {
            let note = &analysis.phrases[0].notes()[0];
            assert_eq!(note.curve_override, expected, "{label}");
            assert!(note.boundaries_edited, "{label}");
        }
    }
}

// ---- f060: キーと補正の記録 (`key`・`auto_pitch`)、`center.auto`、保存形式の版 5 ----
// 期待値は feature doc (f060) の `### 保存形式の版 5` と KA8〜KA11 の literal。

/// `saved` の版 10 版。 音量が `volumes` の履歴を、版 10 で保存済み。
fn saved_v10(label: &str, volumes: &[f64], current: usize) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    let result = write_project_v10(
        &dir,
        &project_with(doc(volumes[current])),
        &history_of(volumes, current),
        &RealFileOps,
    );
    assert_eq!(result, Ok(()), "保存できる");
    (tmp, dir)
}

fn musical_key(tonic: u8, mode: KeyMode) -> MusicalKey {
    let key = MusicalKey::new(tonic, mode);
    assert!(key.is_some(), "キーを作れる: {tonic}");
    key.unwrap()
}

/// 音符 1 (`center.base` は 6900) の `center.auto` を `auto` にした音符。
fn note1_with_center_auto(auto: Option<f64>) -> Note {
    let note = note1();
    Note {
        center: Layered {
            auto: auto.map(Cents),
            ..note.center
        },
        ..note
    }
}

/// キー・補正の記録・音符 1 の `center.auto` を組にしたドキュメント (音符 2 は今のまま)。
fn f060_document(
    key: Option<MusicalKey>,
    record: Option<AutoPitchRecord>,
    center_auto: Option<f64>,
) -> Document {
    let analysis = analysis_of(
        vec![
            phrase_of(vec![note1_with_center_auto(center_auto)]),
            phrase_of(vec![note2()]),
        ],
        3,
    );
    doc_with_analysis(Some(analysis))
        .with_key(key)
        .with_auto_pitch(record)
}

/// 検査の土台にするキーと補正の記録: `B minor`、`{keys: {1: Some(C major)}, reanalyzed: true}`。
fn f060_base_document() -> Document {
    f060_document(
        Some(musical_key(11, KeyMode::Minor)),
        Some(AutoPitchRecord {
            tracks: [(
                TrackId(1),
                TrackCorrection {
                    key: Some(musical_key(0, KeyMode::Major)),
                    timing: None,
                },
            )]
            .into(),
            reanalyzed: true,
        }),
        Some(7000.0),
    )
}

#[test]
fn v5_round_trips_key_auto_pitch_and_center_auto() {
    let keys = [
        None,
        Some(musical_key(0, KeyMode::Major)),
        Some(musical_key(11, KeyMode::Minor)),
    ];
    let records = [
        None,
        Some(AutoPitchRecord {
            tracks: [(
                TrackId(1),
                TrackCorrection {
                    key: Some(musical_key(0, KeyMode::Major)),
                    timing: None,
                },
            )]
            .into(),
            reanalyzed: false,
        }),
        Some(AutoPitchRecord {
            tracks: [(
                TrackId(1),
                TrackCorrection {
                    key: None,
                    timing: None,
                },
            )]
            .into(),
            reanalyzed: true,
        }),
    ];
    // 音符 1 の `center.base` 6900 + 1200
    let center_autos = [None, Some(8100.0)];
    let mut combinations = Vec::new();
    for key in keys {
        for record in &records {
            for center_auto in center_autos {
                combinations.push(f060_document(key, record.clone(), center_auto));
            }
        }
    }
    assert_eq!(combinations.len(), 18);

    // 組ごとに保存して開く (編集履歴は、何もない版と、その組の版)
    for (index, document) in combinations.iter().enumerate() {
        let history = HistoryData {
            versions: vec![f060_document(None, None, None), document.clone()],
            current: 1,
        };
        let data = project_with(document.clone());
        let (_tmp, dir) = save_to_new_dir("v5-round-trip", &data, &history);
        let opened = open_ok(&dir);
        assert_eq!(opened.project, data, "組 {index} の project.json");
        assert_eq!(opened.history, Some(history), "組 {index} の history.bin");
        assert_eq!(opened.project.document.key(), document.key());
        assert_eq!(opened.project.document.auto_pitch(), document.auto_pitch());
    }

    // 編集履歴のすべての版 (18 の組) が、版ごとに同じ値で戻る
    let history = HistoryData {
        versions: combinations.clone(),
        current: 17,
    };
    let data = project_with(combinations[17].clone());
    let (_tmp, dir) = save_to_new_dir("v5-round-trip-all", &data, &history);
    let opened = open_ok(&dir);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));

    // 保存したファイルの版が 10、書かれた形
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(10));
    assert_eq!(
        history_header(&dir),
        vec![
            0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x0A, 0x00, 0x00, 0x00
        ]
    );
    let project = read_json(&dir, "project.json");
    // 最後の組: `B minor`、補正の記録は `{keys: {1: None}, reanalyzed: true}`、`center.auto` は 8100
    assert_eq!(
        project["document"]["key"],
        json!({ "detected": null, "manual": { "key": { "tonic": 11, "mode": "minor" } } })
    );
    assert_eq!(
        project["document"]["auto_pitch"],
        json!({ "keys": [ { "track": 1, "key": null, "timing": null } ], "reanalyzed": true })
    );
    assert_eq!(
        project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]["center"],
        json!({ "base": 6900.0, "auto": 8100.0, "manual": null })
    );
    let written = read_history_json(&dir);
    // 版 1 は、手で選んだ「キーなし」で、補正の記録なし
    assert_eq!(
        written["versions"][1]["key"],
        json!({ "detected": null, "manual": { "key": null } })
    );
    assert_eq!(written["versions"][1]["auto_pitch"], Value::Null);
    assert_eq!(
        written["versions"][17]["key"],
        json!({ "detected": null, "manual": { "key": { "tonic": 11, "mode": "minor" } } })
    );
    assert_eq!(
        written["versions"][2]["auto_pitch"],
        json!({ "keys": [ { "track": 1, "key": { "tonic": 0, "mode": "major" }, "timing": null } ], "reanalyzed": false })
    );
    assert_eq!(
        written["versions"][4]["auto_pitch"],
        json!({ "keys": [ { "track": 1, "key": null, "timing": null } ], "reanalyzed": true })
    );
}

/// 版 7 の null のキーは、手で選んだ「キーなし」ではなく未判定として読む。
#[test]
fn v7_null_key_reads_as_unestimated() {
    let history = HistoryData {
        versions: vec![doc(1.0), doc(2.0)],
        current: 1,
    };
    let data = project_with(doc(2.0));
    let (_tmp, dir) = save_at_version("v7-null-key", 7, &data, &history);
    assert_eq!(
        read_json(&dir, "project.json")["document"]["key"],
        Value::Null
    );
    let opened = open_ok(&dir);
    let unestimated = SongKey {
        detected: None,
        manual: None,
    };
    assert_eq!(opened.project.document.song_key(), &unestimated);
    let read = opened.history.expect("編集履歴を読める");
    assert_eq!(read.versions.len(), 2);
    for version in &read.versions {
        assert_eq!(version.song_key(), &unestimated);
    }
}

/// 版 4 以前の形にするため、`project.json` の `document` と `history.bin` の `versions[]` から `key` と `auto_pitch` を除く。
/// `history.bin` のヘッダーの版は変えない。
fn strip_key_and_auto_pitch(dir: &Path) {
    edit_json(dir, "project.json", |project| {
        let document = project["document"].as_object_mut().expect("document");
        assert!(document.remove("key").is_some());
        assert!(document.remove("auto_pitch").is_some());
    });
    let header = history_header(dir);
    let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let mut history = read_history_json(dir);
    for item in history["versions"].as_array_mut().expect("versions は配列") {
        let item = item.as_object_mut().expect("版はオブジェクト");
        assert!(item.remove("key").is_some());
        assert!(item.remove("auto_pitch").is_some());
    }
    write_history(dir, version, &history);
}

/// 編集履歴 (何もない版、解析結果を持つ版) を持つ、キーなし・補正の記録なしのドキュメントの組。
fn f060_old_project() -> (Document, HistoryData) {
    let expected_document = doc_with_analysis(Some(two_phrase_analysis()));
    let expected_history = HistoryData {
        versions: vec![doc_with_analysis(None), expected_document.clone()],
        current: 1,
    };
    (expected_document, expected_history)
}

#[test]
fn v1_to_v4_projects_migrate_to_v5() {
    let (expected_document, expected_history) = f060_old_project();
    // 版 4・3・2: 音符を持つ (その版にないキーを除いた形にして開く)
    for version in [4u32, 3, 2] {
        let tmp = TempDir::new("v5-from-old");
        let dir = tmp.path().join("song.voxproj");
        let result = write_project(
            &dir,
            &project_with(expected_document.clone()),
            &expected_history,
            &RealFileOps,
            version,
        );
        assert_eq!(result, Ok(()), "保存できる");
        strip_key_and_auto_pitch(&dir);
        if version < 4 {
            strip_boundaries_edited(&dir, version);
        }
        edit_json(&dir, "project.json", |project| {
            project["schema_version"] = json!(version);
            if version == 2 {
                project.as_object_mut().unwrap().remove("pitch_marks");
            }
        });
        // 前提: 版 `version` の形になっている
        let before = read_json(&dir, "project.json");
        assert_eq!(before["schema_version"], json!(version));
        assert!(before["document"].get("key").is_none());
        assert!(before["document"].get("auto_pitch").is_none());
        assert!(read_history_json(&dir)["versions"][0].get("key").is_none());
        assert_eq!(&history_header(&dir)[8..], &[version as u8, 0, 0, 0]);

        let opened = open_ok(&dir);

        assert_eq!(opened.project.document.key(), None, "版 {version}");
        assert_eq!(opened.project.document.auto_pitch(), None, "版 {version}");
        assert_eq!(opened.project.document, expected_document, "版 {version}");
        for note in notes_of(&opened.project.document) {
            assert_eq!(note.center.auto, None, "版 {version}");
            assert_eq!(note.modulation_scale.auto, None, "版 {version}");
            assert_eq!(note.drift_scale.auto, None, "版 {version}");
            assert_eq!(note.gain_db.auto, None, "版 {version}");
        }
        // 編集履歴の版の数が変わらない
        let history = opened.history.expect("編集履歴を読める");
        assert_eq!(history.versions.len(), 2, "版 {version}");
        assert_eq!(history.current, 1, "版 {version}");
        assert_eq!(history, expected_history, "版 {version}");
        for document in &history.versions {
            assert_eq!(document.key(), None, "版 {version}");
            assert_eq!(document.auto_pitch(), None, "版 {version}");
        }
    }

    // 版 1: 音符を持たない。 編集履歴の版の数が変わらない
    let tmp = TempDir::new("v5-from-v1");
    let dir = tmp.path().join("song.voxproj");
    let history = history_of(&[0.0, 1.0, 2.0], 2);
    let result = write_project_v4(&dir, &project_with(doc(2.0)), &history, &RealFileOps);
    assert_eq!(result, Ok(()));
    strip_key_and_auto_pitch(&dir);
    downgrade_to_v1(&dir);
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(1));
    let opened = open_ok(&dir);
    assert_eq!(opened.project.document, doc(2.0));
    assert_eq!(opened.project.document.key(), None);
    assert_eq!(opened.project.document.auto_pitch(), None);
    let read = opened.history.expect("編集履歴を読める");
    assert_eq!(read.versions.len(), 3);
    assert_eq!(read.current, 2);
    assert_eq!(read, history);
}

#[test]
fn the_v4_to_v5_migrations_add_null_key_and_auto_pitch() {
    let project = json!({
        "schema_version": 4,
        "document": { "next_track_id": 2, "tracks": [] },
        "view": {}
    });
    assert_eq!(
        migrate_project_v4_to_v5(project),
        json!({
            "schema_version": 4,
            "document": { "next_track_id": 2, "tracks": [], "key": null, "auto_pitch": null },
            "view": {}
        }),
        "document にだけ足し、ほかは変えない"
    );
    // 版 4 では未知のキーだった `key` と `auto_pitch` は null に置き換える
    assert_eq!(
        migrate_project_v4_to_v5(json!({ "document": { "key": 7, "auto_pitch": "x" } })),
        json!({ "document": { "key": null, "auto_pitch": null } })
    );
    // 形が違うものはそのまま通す
    assert_eq!(migrate_project_v4_to_v5(json!(7)), json!(7));
    assert_eq!(migrate_project_v4_to_v5(json!({})), json!({}));
    assert_eq!(
        migrate_project_v4_to_v5(json!({ "document": 3 })),
        json!({ "document": 3 })
    );

    let history = json!({
        "phrases": {},
        "tracks": { "t1": { "id": 1, "analysis": null } },
        "versions": [
            { "next_track_id": 2, "tracks": ["t1"] },
            { "next_track_id": 2, "tracks": ["t1"], "key": 1 },
            5
        ],
        "current": 0
    });
    assert_eq!(
        migrate_history_v4_to_v5(history),
        json!({
            "phrases": {},
            "tracks": { "t1": { "id": 1, "analysis": null } },
            "versions": [
                { "next_track_id": 2, "tracks": ["t1"], "key": null, "auto_pitch": null },
                { "next_track_id": 2, "tracks": ["t1"], "key": null, "auto_pitch": null },
                5
            ],
            "current": 0
        }),
        "versions[] の各要素に足し、ほかは変えない (オブジェクトでないものも)"
    );
    assert_eq!(migrate_history_v4_to_v5(json!([1])), json!([1]));
    assert_eq!(migrate_history_v4_to_v5(json!({})), json!({}));
}

/// 土台 (`f060_base_document`) を版 10 で保存し、`project.json` の `document` を `edit` で書き換えて開く。
fn open_project_with_document_edit(
    label: &str,
    edit: &dyn Fn(&mut Value),
) -> Result<OpenedProject, OpenError> {
    let document = f060_base_document();
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    let (_tmp, dir) = save_to_new_dir(label, &project_with(document), &history);
    edit_json(&dir, "project.json", |project| {
        edit(&mut project["document"])
    });
    open(&dir)
}

/// 版 0 (土台) と現在の版 1 (キーなし) の履歴を版 10 で保存し、`history.bin` の版 0 の項目を `edit` で書き換えて開く。
/// 現在の版 (`project.json`) は書き換えない。
fn open_history_with_version_edit(label: &str, edit: &dyn Fn(&mut Value)) -> OpenedProject {
    let history = HistoryData {
        versions: vec![f060_base_document(), f060_document(None, None, None)],
        current: 1,
    };
    let (_tmp, dir) = save_to_new_dir(label, &project_with(history.versions[1].clone()), &history);
    let mut written = read_history_json(&dir);
    edit(&mut written["versions"][0]);
    write_history(&dir, 10, &written);
    open_ok(&dir)
}

/// `document` の JSON を書き換える不正の組。
fn invalid_key_cases() -> Vec<(String, TrackEdit)> {
    let mut cases = vec![
        edit_case("key がない", |d| remove_key(d, "", "key")),
        edit_case("auto_pitch がない", |d| remove_key(d, "", "auto_pitch")),
        edit_case("key が配列", |d| d["key"] = json!([null, null])),
        edit_case("key が文字列", |d| d["key"] = json!("C major")),
        edit_case("key.tonic がない", |d| {
            remove_key(d, "/key/manual/key", "tonic")
        }),
        edit_case("key.mode がない", |d| {
            remove_key(d, "/key/manual/key", "mode")
        }),
        edit_case("key.mode が null", |d| {
            d["key"]["manual"]["key"]["mode"] = Value::Null
        }),
        edit_case("key.mode が大文字", |d| {
            d["key"]["manual"]["key"]["mode"] = json!("Major")
        }),
        edit_case("auto_pitch が配列", |d| {
            d["auto_pitch"] = json!([null, true])
        }),
        edit_case("auto_pitch.key がない", |d| {
            remove_key(d, "/auto_pitch/keys/0", "key")
        }),
        edit_case("auto_pitch.reanalyzed がない", |d| {
            remove_key(d, "/auto_pitch", "reanalyzed")
        }),
        edit_case("auto_pitch.reanalyzed が数 1", |d| {
            d["auto_pitch"]["reanalyzed"] = json!(1)
        }),
        edit_case("auto_pitch.reanalyzed が null", |d| {
            d["auto_pitch"]["reanalyzed"] = Value::Null
        }),
        edit_case("auto_pitch.key.tonic がない", |d| {
            remove_key(d, "/auto_pitch/keys/0/key", "tonic")
        }),
    ];
    for tonic in [json!(12), json!(-1), json!(1.5), json!("0"), json!(256)] {
        let label = format!("key.tonic が {tonic}");
        let tonic_of_key = tonic.clone();
        cases.push(edit_case(label, move |d| {
            d["key"]["manual"]["key"]["tonic"] = tonic_of_key.clone()
        }));
        let label = format!("auto_pitch.key.tonic が {tonic}");
        cases.push(edit_case(label, move |d| {
            d["auto_pitch"]["keys"][0]["key"]["tonic"] = tonic.clone()
        }));
    }
    for mode in [json!("dorian"), json!(0)] {
        let label = format!("key.mode が {mode}");
        let mode_of_key = mode.clone();
        cases.push(edit_case(label, move |d| {
            d["key"]["manual"]["key"]["mode"] = mode_of_key.clone()
        }));
        let label = format!("auto_pitch.key.mode が {mode}");
        cases.push(edit_case(label, move |d| {
            d["auto_pitch"]["keys"][0]["key"]["mode"] = mode.clone()
        }));
    }
    cases.push(edit_case("auto_pitch.reanalyzed が \"yes\"", |d| {
        d["auto_pitch"]["reanalyzed"] = json!("yes")
    }));
    cases
}

/// トラックの JSON の音符 (フレーズ 0 の音符 0。 `center.base` は 6900) を書き換える不正の組。
fn invalid_auto_cases() -> Vec<(String, TrackEdit)> {
    vec![
        edit_case("center.auto が \"x\"", |t| {
            note_of(t, 0, 0)["center"]["auto"] = json!("x")
        }),
        edit_case("center.auto が base + 1200.000001", |t| {
            note_of(t, 0, 0)["center"]["auto"] = json!(8100.000001)
        }),
        edit_case("center.auto が base - 1200.000001", |t| {
            note_of(t, 0, 0)["center"]["auto"] = json!(5699.999999)
        }),
        edit_case("center.auto が配列", |t| {
            note_of(t, 0, 0)["center"]["auto"] = json!([6900.0])
        }),
        edit_case("center.auto がない", |t| {
            remove_key(note_of(t, 0, 0), "/center", "auto")
        }),
        edit_case("modulation_scale.auto が 1.0", |t| {
            note_of(t, 0, 0)["modulation_scale"]["auto"] = json!(1.0)
        }),
        edit_case("drift_scale.auto が 1.0", |t| {
            note_of(t, 0, 0)["drift_scale"]["auto"] = json!(1.0)
        }),
        edit_case("gain_db.auto が 0.0", |t| {
            note_of(t, 0, 0)["gain_db"]["auto"] = json!(0.0)
        }),
    ]
}

#[test]
fn v5_rejects_invalid_key_and_auto() {
    // 対照: 書き換えない土台は、project.json でも history.bin でも開ける
    let control = open_project_with_document_edit("v5-control", &|_| {});
    assert!(control.is_ok(), "{control:?}");
    let control = control.unwrap();
    assert_eq!(control.project.document, f060_base_document());
    let control = open_history_with_version_edit("v5-history-control", &|_| {});
    assert!(control.history.is_some(), "{HISTORY_CORRUPT}");

    let key_cases = invalid_key_cases();
    assert_eq!(key_cases.len(), 29);
    for (label, edit) in &key_cases {
        let result = open_project_with_document_edit("v5-key-project", edit.as_ref());
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
    }
    let auto_cases = invalid_auto_cases();
    assert_eq!(auto_cases.len(), 8);
    for (label, edit) in &auto_cases {
        let result = open_project_with_track_edit("v5-auto-project", edit.as_ref());
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
    }

    // history.bin の版の中にある同じ不正は「編集履歴を読み込めなかった」。 3 つで確かめる
    let history_cases = vec![
        edit_case("key.tonic が 12", |version| {
            version["key"]["manual"]["key"]["tonic"] = json!(12)
        }),
        edit_case("auto_pitch がない", |version| {
            remove_key(version, "", "auto_pitch")
        }),
    ];
    for (label, edit) in &history_cases {
        let opened = open_history_with_version_edit("v5-history", edit.as_ref());
        assert_eq!(volume_of(&opened), 0.0, "{label}");
        assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
    }
    let out_of_range =
        |track: &mut Value| note_of(track, 0, 0)["center"]["auto"] = json!(8100.000001);
    let opened = open_history_with_track_edit("v5-history-center-auto", &out_of_range);
    assert_eq!(
        opened.history, None,
        "center.auto が範囲の外: {HISTORY_CORRUPT}"
    );

    // 開ける境界: tonic は 0 と 11、center.auto は base ± 1200 ちょうど
    for tonic in [0u8, 11] {
        let edit = move |document: &mut Value| {
            document["key"]["manual"]["key"]["tonic"] = json!(tonic);
            document["auto_pitch"]["keys"][0]["key"]["tonic"] = json!(tonic);
        };
        let opened = open_project_with_document_edit("v5-tonic-boundary", &edit);
        assert!(opened.is_ok(), "tonic {tonic}: {opened:?}");
        let document = opened.unwrap().project.document;
        assert_eq!(document.key().map(MusicalKey::tonic), Some(tonic));
        assert_eq!(
            document
                .auto_pitch()
                .and_then(|record| record
                    .tracks
                    .get(&TrackId(1))
                    .and_then(|correction| correction.key))
                .map(MusicalKey::tonic),
            Some(tonic)
        );
        let opened = open_history_with_version_edit("v5-tonic-boundary-history", &edit);
        let history = opened.history.expect("編集履歴を読める");
        assert_eq!(
            history.versions[0].key().map(MusicalKey::tonic),
            Some(tonic)
        );
    }
    for (written, expected) in [(8100.0, Cents(8100.0)), (5700.0, Cents(5700.0))] {
        let edit = move |track: &mut Value| note_of(track, 0, 0)["center"]["auto"] = json!(written);
        for analysis in read_analysis_both_ways("v5-auto-boundary", &edit) {
            let note = &analysis.phrases[0].notes()[0];
            assert_eq!(note.center.auto, Some(expected), "{written}");
        }
    }
    // 未知のキーは無視する
    let opened = open_project_with_document_edit("v5-unknown-key", &|document| {
        document["key"]["extra"] = json!(1);
        document["auto_pitch"]["extra"] = json!("x");
    });
    assert!(opened.is_ok(), "{opened:?}");
}

#[test]
fn v15_is_newer_version() {
    // 版 14 は開ける (境界の対照)
    let tmp = TempDir::new("v15-ok");
    let dir = tmp.path().join("song.voxproj");
    let history = history_of(&[0.0, 1.0], 1);
    let data = project_with(doc(1.0));
    assert_eq!(
        write_project(&dir, &data, &history, &RealFileOps, 14),
        Ok(())
    );
    let opened = open_ok(&dir);
    assert!(opened.history.is_some(), "{HISTORY_CORRUPT}");

    // project.json の版が 15
    let (_tmp, dir) = save_at_version("v15-project", 14, &data, &history);
    edit_json(&dir, "project.json", |v| v["schema_version"] = json!(15));
    assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));

    // project.json は版 14 で、history.bin のヘッダーの版が 15
    let (_tmp, dir) = save_at_version("v15-history-newer", 14, &data, &history);
    set_history_header_version(&dir, 15);
    assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));

    // 判定の順: project.json の不正は history.bin の版より先、新しい版は不正より先
    let (_tmp, dir) = save_at_version("v15-order", 14, &data, &history);
    edit_json(&dir, "project.json", |v| {
        v["schema_version"] = json!(15);
        v["document"]["tracks"][0]["name"] = json!("");
    });
    assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));
    let (_tmp, dir) = save_at_version("v15-order-2", 14, &data, &history);
    edit_json(&dir, "project.json", |v| {
        v["document"]["tracks"][0]["name"] = json!("")
    });
    set_history_header_version(&dir, 15);
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));
}

/// 音符 1 の `gain_db.auto` だけを持たせたドキュメント。
fn document_with_gain_db_auto(auto: Option<f64>) -> Document {
    let note = note1();
    let note = Note {
        gain_db: Layered {
            auto,
            ..note.gain_db
        },
        ..note
    };
    let analysis = analysis_of(vec![phrase_of(vec![note])], 2);
    doc_with_analysis(Some(analysis))
}

#[test]
fn the_writer_refuses_an_auto_value_the_reader_would_reject() {
    // 範囲の境界: 音符 1 の `center.base` は 6900。 +1200 ちょうど (8100) は書け、それを超えると書けない
    let cases: [(&str, Document, bool); 7] = [
        (
            "center.auto が base + 1200 ちょうど",
            f060_document(None, None, Some(6900.0 + 1200.0)),
            true,
        ),
        (
            "center.auto が base - 1200 ちょうど",
            f060_document(None, None, Some(6900.0 - 1200.0)),
            true,
        ),
        (
            "center.auto が base + 1200.000001",
            f060_document(None, None, Some(6900.0 + 1200.000001)),
            false,
        ),
        (
            "center.auto が base - 1200.000001",
            f060_document(None, None, Some(6900.0 - 1200.000001)),
            false,
        ),
        (
            "center.auto が NaN",
            f060_document(None, None, Some(f64::NAN)),
            false,
        ),
        (
            "gain_db.auto が Some(0.0)",
            document_with_gain_db_auto(Some(0.0)),
            false,
        ),
        (
            "gain_db.auto が None (対照)",
            document_with_gain_db_auto(None),
            true,
        ),
    ];
    for (label, document, writable) in cases {
        // project.json
        assert_eq!(
            crate::project_format::encode_project(&project_with(document.clone()), 1).is_some(),
            writable,
            "encode_project: {label}"
        );
        // history.bin
        let history = HistoryData {
            versions: vec![document.clone()],
            current: 0,
        };
        assert_eq!(
            crate::project_format::encode_history(&history, 1).is_some(),
            writable,
            "encode_history: {label}"
        );
        // 保存の全体: 書けないなら保存が失敗し、何も作らない
        let tmp = TempDir::new("auto-refusal");
        let dir = tmp.path().join("song.voxproj");
        let result = write_project(&dir, &project_with(document), &history, &RealFileOps, 1);
        if writable {
            assert_eq!(result, Ok(()), "write_project: {label}");
        } else {
            assert_eq!(
                result,
                Err(SaveError::WriteFailed),
                "write_project: {label}"
            );
            assert!(!dir.exists(), "write_project (何も作らない): {label}");
        }
    }
}

// ---- f080: 補正の保留の印 (`pitch_correction_held`) ----
// 期待値は feature doc (f080) の `### 保存と互換` と P1・P2。

/// 版の番号を 10 にして `write_project` を呼ぶ。 中身の形は書き手の今の版で、版 10 との違いは移行が置き直す
/// `transpose_semitones` の鍵だけ。
fn write_project_v10(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    fs: &dyn FileOps,
) -> Result<(), SaveError> {
    write_project(dir, data, history, fs, 10)
}

/// 印を付けられる音符 1: `muted` (手で直した音符)、`center.auto` は 6950 (`center.base` は 6900)。
fn held_candidate1(held: bool) -> Note {
    let note = note1();
    Note {
        center: Layered {
            auto: Some(Cents(6950.0)),
            ..note.center
        },
        muted: true,
        pitch_correction_held: held,
        ..note
    }
}

/// 音符 2 (`center.manual` を持つ。 印は付けない): `center.auto` は 7050。
fn note2_with_auto() -> Note {
    let note = note2();
    Note {
        center: Layered {
            auto: Some(Cents(7050.0)),
            ..note.center
        },
        ..note
    }
}

/// 音符 3: 手で直していない。 `center.auto` は 6950。 `src` は 24000..28800。
fn note3_with_auto() -> Note {
    let note = note1();
    Note {
        id: NoteId(3),
        src: SourceRange {
            start: SourceFrame(24000),
            end: SourceFrame(28800),
        },
        center: Layered {
            auto: Some(Cents(6950.0)),
            ..note.center
        },
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(24000),
                len: FrameCount(4800),
            },
            quantize: None,
            manual: None,
        },
        ..note
    }
}

/// 音符 4: 描いたカーブだけで手で直した音符。 `center.auto` は 6950。 `src` は 33600..38400。
fn held_candidate4(held: bool) -> Note {
    let note = Note {
        id: NoteId(4),
        src: SourceRange {
            start: SourceFrame(33600),
            end: SourceFrame(38400),
        },
        center: Layered {
            auto: Some(Cents(6950.0)),
            ..note1().center
        },
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(33600),
                len: FrameCount(4800),
            },
            quantize: None,
            manual: None,
        },
        ..note1()
    };
    Note {
        curve_override: Some(curve_of(
            vec![curve_span(&[(33700, 0.0), (34000, 5.0)])],
            &note,
        )),
        pitch_correction_held: held,
        ..note
    }
}

/// 4 つのフレーズ (音符 1〜4) のドキュメント。 `held` が真なら、音符 1 と 4 に印がある (ほかは印なし)。
fn f080_document(held: bool) -> Document {
    doc_with_analysis(Some(analysis_of(
        vec![
            phrase_of(vec![held_candidate1(held)]),
            phrase_of(vec![note2_with_auto()]),
            phrase_of(vec![note3_with_auto()]),
            phrase_of(vec![held_candidate4(held)]),
        ],
        5,
    )))
}

#[test]
fn p1_the_hold_mark_round_trips_in_project_json_and_history_bin() {
    let with_marks = f080_document(true);
    let without_marks = f080_document(false);
    let history = HistoryData {
        versions: vec![
            doc_with_analysis(None),
            without_marks.clone(),
            with_marks.clone(),
        ],
        current: 2,
    };
    let data = project_with(with_marks.clone());
    let (_tmp, dir) = save_to_new_dir("p1", &data, &history);

    // 保存したファイルの版が 10
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(10));
    assert_eq!(
        history_header(&dir),
        vec![
            0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x0A, 0x00, 0x00, 0x00
        ]
    );
    // 書かれた形: すべての音符に真偽値のキー
    let project = read_json(&dir, "project.json");
    let phrases = &project["document"]["tracks"][0]["analysis"]["phrases"];
    let written: Vec<&Value> = (0..4)
        .map(|index| &phrases[index]["notes"][0]["pitch_correction_held"])
        .collect();
    assert_eq!(
        written,
        vec![&json!(true), &json!(false), &json!(false), &json!(true)]
    );
    let written_history = read_history_json(&dir);
    let history_notes: Vec<&Value> = written_history["phrases"]
        .as_object()
        .expect("phrases はオブジェクト")
        .values()
        .flat_map(|phrase| phrase["notes"].as_array().expect("notes は配列"))
        .collect();
    // 印が違う音符 1 と 4 が 2 つずつ、音符 2 と 3 が 1 つずつ
    assert_eq!(history_notes.len(), 6);
    assert!(
        history_notes
            .iter()
            .all(|note| note["pitch_correction_held"].is_boolean())
    );
    assert_eq!(
        history_notes
            .iter()
            .filter(|note| note["pitch_correction_held"] == json!(true))
            .count(),
        2
    );

    // 開くと同じ値 (project.json と history.bin の両方)。 history.bin は、どの版の印も戻る (Undo・Redo の先)
    let opened = open_ok(&dir);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
    let notes = notes_of(&opened.project.document);
    let marks: Vec<bool> = notes
        .iter()
        .map(|note| note.pitch_correction_held)
        .collect();
    assert_eq!(marks, vec![true, false, false, true]);
    let read = open_ok(&dir).history.expect("編集履歴を読める");
    let marks_of = |document: &Document| -> Vec<bool> {
        notes_of(document)
            .iter()
            .map(|note| note.pitch_correction_held)
            .collect()
    };
    assert_eq!(marks_of(&read.versions[1]), vec![false; 4]);
    assert_eq!(marks_of(&read.versions[2]), vec![true, false, false, true]);
}

#[test]
fn p1_the_serializers_used_by_autosave_write_the_hold_mark() {
    let document = f080_document(true);
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    let project_bytes = serialize_project(&project_with(document), 10).expect("直列化できる");
    let project = parse_json(&project_bytes);
    assert_eq!(project["schema_version"], json!(10));
    assert_eq!(
        project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]["pitch_correction_held"],
        json!(true)
    );
    let history_bytes = serialize_history(&history, 10).expect("直列化できる");
    let written = parse_json(&history_bytes[12..]);
    assert!(
        written["phrases"]
            .as_object()
            .unwrap()
            .values()
            .any(|phrase| phrase["notes"][0]["pitch_correction_held"] == json!(true))
    );
}

/// 版 5 以前の形にするため、`project.json` と `history.bin` のすべての音符から `pitch_correction_held` を除く。
/// `history.bin` のヘッダーの版を `history_version` にし、`project.json` の `schema_version` も同じにする。
fn strip_pitch_correction_held(dir: &Path, history_version: u32) {
    let strip = |notes: &mut Value| {
        for note in notes.as_array_mut().expect("notes は配列") {
            assert!(
                note.as_object_mut()
                    .unwrap()
                    .remove("pitch_correction_held")
                    .is_some()
            );
        }
    };
    edit_json(dir, "project.json", |project| {
        for phrase in project["document"]["tracks"][0]["analysis"]["phrases"]
            .as_array_mut()
            .expect("phrases は配列")
        {
            strip(&mut phrase["notes"]);
        }
        project["schema_version"] = json!(history_version);
    });
    let mut history = read_history_json(dir);
    for phrase in history["phrases"]
        .as_object_mut()
        .expect("phrases はオブジェクト")
        .values_mut()
    {
        strip(&mut phrase["notes"]);
    }
    write_history(dir, history_version, &history);
}

#[test]
fn p2_v5_projects_open_with_every_mark_off() {
    let history = HistoryData {
        versions: vec![
            doc_with_analysis(None),
            f080_document(false),
            f080_document(true),
        ],
        current: 2,
    };
    let (_tmp, dir) = save_to_new_dir("p2-v5", &project_with(f080_document(true)), &history);
    reshape_to_v7(&dir);
    strip_pitch_correction_held(&dir, 5);
    // 前提: 版 5 の形になっている
    let before = read_json(&dir, "project.json");
    assert_eq!(before["schema_version"], json!(5));
    assert!(
        before["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]
            .get("pitch_correction_held")
            .is_none()
    );
    assert_eq!(&history_header(&dir)[8..], &[5, 0, 0, 0]);

    let opened = open_ok(&dir);

    // 音符の印はすべて外れ、ほかの値は変わらない (版 5 は印を持たない)
    assert_eq!(opened.project.document, f080_document(false));
    let read = opened.history.expect("編集履歴を読める");
    assert_eq!(read.versions.len(), 3);
    assert_eq!(read.current, 2);
    assert_eq!(
        read.versions,
        vec![
            doc_with_analysis(None),
            f080_document(false),
            f080_document(false)
        ]
    );
    for document in &read.versions[1..] {
        assert!(
            notes_of(document)
                .iter()
                .all(|note| !note.pitch_correction_held)
        );
    }
}

#[test]
fn the_v5_to_v6_migrations_add_false_to_every_note() {
    let project = json!({
        "schema_version": 5,
        "sources": [],
        "document": {
            "next_track_id": 4,
            "tracks": [
                { "id": 1, "analysis": { "frames": "x", "phrases": [
                    { "notes": [ { "id": 1 }, { "id": 2, "pitch_correction_held": true }, 7 ] },
                    { "notes": [ { "id": 3, "curve_override": null } ] },
                    5,
                    { "notes": 9 }
                ] } },
                { "id": 2, "analysis": null },
                { "id": 3 },
                8
            ]
        }
    });
    let migrated = migrate_project_v5_to_v6(project);
    assert_eq!(
        migrated,
        json!({
            "schema_version": 5,
            "sources": [],
            "document": {
                "next_track_id": 4,
                "tracks": [
                    { "id": 1, "analysis": { "frames": "x", "phrases": [
                        { "notes": [
                            { "id": 1, "pitch_correction_held": false },
                            { "id": 2, "pitch_correction_held": false },
                            7
                        ] },
                        { "notes": [ { "id": 3, "curve_override": null, "pitch_correction_held": false } ] },
                        5,
                        { "notes": 9 }
                    ] } },
                    { "id": 2, "analysis": null },
                    { "id": 3 },
                    8
                ]
            }
        }),
        "音符だけに足し、ほかは変えない (オブジェクトでないものも。 版 5 では未知のキーだった印は false に置き換える)"
    );
    // 形が違うものはそのまま通す
    assert_eq!(migrate_project_v5_to_v6(json!(7)), json!(7));
    assert_eq!(migrate_project_v5_to_v6(json!({})), json!({}));

    let history = json!({
        "phrases": {
            "h1": { "notes": [ { "id": 1 }, { "id": 2, "pitch_correction_held": true } ] },
            "h2": { "notes": [ { "id": 3, "curve_override": null }, "x" ] },
            "h3": 5,
            "h4": { "notes": 9 }
        },
        "tracks": { "t1": { "id": 1, "analysis": null } },
        "versions": [ { "next_track_id": 2, "tracks": ["t1"] } ],
        "current": 0
    });
    let migrated = migrate_history_v5_to_v6(history);
    assert_eq!(
        migrated,
        json!({
            "phrases": {
                "h1": { "notes": [
                    { "id": 1, "pitch_correction_held": false },
                    { "id": 2, "pitch_correction_held": false }
                ] },
                "h2": { "notes": [
                    { "id": 3, "curve_override": null, "pitch_correction_held": false },
                    "x"
                ] },
                "h3": 5,
                "h4": { "notes": 9 }
            },
            "tracks": { "t1": { "id": 1, "analysis": null } },
            "versions": [ { "next_track_id": 2, "tracks": ["t1"] } ],
            "current": 0
        })
    );
    assert_eq!(migrate_history_v5_to_v6(json!([1])), json!([1]));
    assert_eq!(migrate_history_v5_to_v6(json!({})), json!({}));
}

/// 音符 (フレーズ 0 の音符 0。 `center.base` は 6900) に印と、印の不変条件の材料を書く。
fn set_hold(note: &mut Value, auto: Value, manual: Value, muted: bool) {
    note["pitch_correction_held"] = json!(true);
    note["center"]["auto"] = auto;
    note["center"]["manual"] = manual;
    note["muted"] = json!(muted);
}

#[test]
fn p2_invalid_hold_marks_cannot_be_opened() {
    let cases: Vec<(String, TrackEdit)> = vec![
        note_edit("pitch_correction_held がない", |note| {
            assert!(
                note.as_object_mut()
                    .unwrap()
                    .remove("pitch_correction_held")
                    .is_some()
            )
        }),
        note_edit("pitch_correction_held が文字列 \"true\"", |note| {
            note["pitch_correction_held"] = json!("true")
        }),
        note_edit("pitch_correction_held が数 1", |note| {
            note["pitch_correction_held"] = json!(1)
        }),
        note_edit("pitch_correction_held が null", |note| {
            note["pitch_correction_held"] = Value::Null
        }),
        note_edit("印が真で center.auto が null", |note| {
            set_hold(note, Value::Null, Value::Null, true)
        }),
        note_edit("印が真で center.manual が値", |note| {
            set_hold(note, json!(7000.0), json!(6950.0), true)
        }),
        note_edit("印が真で手で直した音符でない", |note| {
            set_hold(note, json!(7000.0), Value::Null, false)
        }),
    ];
    // 対照: 書き換えない土台は開ける
    let control = open_project_with_track_edit("p2-control", &|_| {});
    assert!(control.is_ok(), "{control:?}");
    let control = open_history_with_track_edit("p2-history-control", &|_| {});
    assert!(control.history.is_some(), "{HISTORY_CORRUPT}");

    for (label, edit) in &cases {
        // project.json の不正は「開けない」
        let result = open_project_with_track_edit("p2-project", edit.as_ref());
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
        // history.bin の不正は「編集履歴を読み込めなかった」
        let opened = open_history_with_track_edit("p2-history", edit.as_ref());
        assert_eq!(volume_of(&opened), 0.0, "{label}");
        assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
    }
}

#[test]
fn p2_a_hold_mark_that_keeps_the_invariant_opens() {
    // 手で直した音符の 4 条件のうち `center.manual` 以外の 4 つのそれぞれ (どれか 1 つで開ける)
    let cases: Vec<(&str, TrackEdit)> = vec![
        ("muted", Box::new(|note| note["muted"] = json!(true))),
        (
            "描いたカーブ",
            Box::new(|note| note["curve_override"] = json!([[[5000, 0.0], [6000, 1.0]]])),
        ),
        (
            "揺れの倍率",
            Box::new(|note| note["modulation_scale"]["manual"] = json!(0.5)),
        ),
        (
            "ふらつきの倍率",
            Box::new(|note| note["drift_scale"]["manual"] = json!(1.5)),
        ),
    ];
    for (label, hand_edit) in &cases {
        let edit = |track: &mut Value| {
            let note = note_of(track, 0, 0);
            set_hold(note, json!(7000.0), Value::Null, false);
            hand_edit(note);
        };
        for analysis in read_analysis_both_ways("p2-valid", &edit) {
            let note = &analysis.phrases[0].notes()[0];
            assert!(note.pitch_correction_held, "{label}");
            assert!(note.is_hand_edited(), "{label}");
            assert_eq!(note.center.auto, Some(Cents(7000.0)), "{label}");
            assert_eq!(note.center.manual, None, "{label}");
        }
    }
    // 印が偽なら、`center.auto` が null でも、手で直した音符でなくても開ける
    let edit = |track: &mut Value| {
        note_of(track, 0, 0)["pitch_correction_held"] = json!(false);
    };
    for analysis in read_analysis_both_ways("p2-false", &edit) {
        assert!(!analysis.phrases[0].notes()[0].pitch_correction_held);
    }
}

#[test]
fn the_writer_refuses_a_hold_mark_the_reader_would_reject() {
    let document_with = |edit: &dyn Fn(Note) -> Note| {
        doc_with_analysis(Some(analysis_of(
            vec![phrase_of(vec![edit(held_candidate1(true))])],
            2,
        )))
    };
    let cases: [(&str, Document, bool); 4] = [
        (
            "不変条件を満たす印 (対照)",
            document_with(&|note| note),
            true,
        ),
        (
            "印が真で center.auto が None",
            document_with(&|note| Note {
                center: Layered {
                    auto: None,
                    ..note.center
                },
                ..note
            }),
            false,
        ),
        (
            "印が真で center.manual が値",
            document_with(&|note| Note {
                center: Layered {
                    manual: Some(Cents(6950.0)),
                    ..note.center
                },
                ..note
            }),
            false,
        ),
        (
            "印が真で手で直した音符でない",
            document_with(&|note| Note {
                muted: false,
                ..note
            }),
            false,
        ),
    ];
    for (label, document, writable) in cases {
        assert_eq!(
            crate::project_format::encode_project(&project_with(document.clone()), 6).is_some(),
            writable,
            "encode_project: {label}"
        );
        let history = HistoryData {
            versions: vec![document.clone()],
            current: 0,
        };
        assert_eq!(
            crate::project_format::encode_history(&history, 6).is_some(),
            writable,
            "encode_history: {label}"
        );
        let tmp = TempDir::new("hold-refusal");
        let dir = tmp.path().join("song.voxproj");
        let result = write_project_v10(&dir, &project_with(document), &history, &RealFileOps);
        if writable {
            assert_eq!(result, Ok(()), "write_project: {label}");
        } else {
            assert_eq!(
                result,
                Err(SaveError::WriteFailed),
                "write_project: {label}"
            );
            assert!(!dir.exists(), "write_project (何も作らない): {label}");
        }
    }
}

// ---- f096: 音符の時刻から開始位置補正を外す、保存形式の版 7 ----
// 期待値は feature doc (f096) の `### 保存形式の版 7` の literal。 ファイルの音符の時刻の値から、読み込みで切り詰めた
// 後の開始位置補正を引いた値になる (版 6 以前だけ)。 48000 Hz のソースの限度は 172_800_000 フレーム。

/// 版 `version` で `write_project` を呼んで新しいフォルダに保存する。
fn save_at_version(
    label: &str,
    version: u32,
    data: &ProjectData,
    history: &HistoryData,
) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    let result = write_project(&dir, data, history, &RealFileOps, version);
    assert_eq!(result, Ok(()), "保存できる");
    if (5..=7).contains(&version) {
        reshape_to_v7(&dir);
    }
    (tmp, dir)
}

/// 版 10 の形で書いたフォルダの JSON を版 7 の形にする (版の番号は変えない)。 版 5〜版 7 からの移行は版 8 の項目を
/// 上書きするとは限らないので、版 10 の形のままでは版 5〜版 7 のファイルにならない (版 4 以前は `key` と `auto_pitch` を
/// null にする移行を通るので、この書き換えは要らない)。
fn reshape_to_v7(dir: &Path) {
    let strip_track = |track: &mut Value| {
        let track = track.as_object_mut().expect("トラックはオブジェクト");
        assert!(track.remove("offset_by_hand").is_some());
        assert!(track.remove("key").is_some());
    };
    let reshape = |document: &mut Value| {
        let manual = document["key"]["manual"].clone();
        document["key"] = if manual.is_null() {
            Value::Null
        } else {
            manual["key"].clone()
        };
        let object = document.as_object_mut().expect("版はオブジェクト");
        assert!(object.remove("tempo").is_some());
        assert!(object.remove("analyzed_karaoke").is_some());
        if let Some(record) = object["auto_pitch"].as_object_mut() {
            let keys = record.remove("keys").expect("keys がある");
            let key = keys
                .get(0)
                .map_or(Value::Null, |entry| entry["key"].clone());
            record.insert("key".to_string(), key);
        }
    };
    edit_json(dir, "project.json", |project| {
        let object = project.as_object_mut().expect("オブジェクト");
        assert!(object.remove("vocal_alignments").is_some());
        reshape(&mut project["document"]);
        for track in project["document"]["tracks"].as_array_mut().expect("配列") {
            strip_track(track);
        }
    });
    let version = u32::from(history_header(dir)[8]);
    let mut history = read_history_json(dir);
    for track in history["tracks"]
        .as_object_mut()
        .expect("tracks はオブジェクト")
        .values_mut()
    {
        strip_track(track);
    }
    for document in history["versions"].as_array_mut().expect("配列") {
        reshape(document);
    }
    write_history(dir, version, &history);
}

/// 開始位置補正が `offset` のトラック (歌ってみたボーカル、ソース aa)。
fn offset_track(id: u64, offset: i64, analysis: Option<VocalAnalysis>) -> Track {
    Track {
        offset: FrameOffset(offset),
        ..cover_with(id, &format!("t{id}"), analysis)
    }
}

/// 音符 1 (`timing.base.start` が `first_start`) のフレーズと、音符 2 (`timing.base.start` が `second_base_start`、
/// `timing.manual.start` が `second_manual_start`) のフレーズを持つ解析結果。 `src` と長さは `note1`・`note2` のまま。
fn two_phrase_analysis_at(
    first_start: i64,
    second_base_start: i64,
    second_manual_start: i64,
) -> VocalAnalysis {
    let first = Note {
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(first_start),
                len: FrameCount(4800),
            },
            quantize: None,
            manual: None,
        },
        ..note1()
    };
    let second = Note {
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(second_base_start),
                len: FrameCount(4800),
            },
            quantize: None,
            manual: Some(OutputSpan {
                start: TrackFrame(second_manual_start),
                len: FrameCount(5000),
            }),
        },
        ..note2()
    };
    analysis_of(vec![phrase_of(vec![first]), phrase_of(vec![second])], 3)
}

fn document_of_tracks(tracks: Vec<Track>, next_track_id: u64) -> Document {
    Document::from_parts(
        tracks.into_iter().map(Arc::new).collect(),
        TrackId(next_track_id),
    )
}

fn single_version_history(document: &Document) -> HistoryData {
    HistoryData {
        versions: vec![document.clone()],
        current: 0,
    }
}

/// T9: 版 6 の `project.json` は、切り詰めた後の `offset` を、全音符の `timing.base.start` と `timing.manual.start` から引く。
#[test]
fn f096_t9_a_v6_project_json_subtracts_the_clamped_offset_from_every_note_start() {
    let document = document_of_tracks(
        vec![
            offset_track(1, -500, Some(two_phrase_analysis())),
            offset_track(2, 0, Some(two_phrase_analysis())),
            offset_track(3, 1500, Some(two_phrase_analysis())),
            // 限度 172_800_000 の外側。 切り詰めた後の 172_800_000 を引く
            offset_track(4, 200_000_000, Some(two_phrase_analysis())),
            offset_track(5, -200_000_000, Some(two_phrase_analysis())),
            // 解析結果のないトラックも開ける
            offset_track(6, 700, None),
        ],
        7,
    );
    let (_tmp, dir) = save_at_version(
        "f096-t9",
        6,
        &project_with(document.clone()),
        &single_version_history(&document),
    );

    let opened = open_ok(&dir);
    let tracks = opened.project.document.tracks();
    assert_eq!(tracks.len(), 6);
    let offsets: Vec<i64> = tracks.iter().map(|track| track.offset.0).collect();
    assert_eq!(offsets, vec![-500, 0, 1500, 172_800_000, -172_800_000, 700]);
    let expected = [
        two_phrase_analysis_at(5300, 14900, 14500),
        two_phrase_analysis_at(4800, 14400, 14000),
        two_phrase_analysis_at(3300, 12900, 12500),
        two_phrase_analysis_at(-172_795_200, -172_785_600, -172_786_000),
        two_phrase_analysis_at(172_804_800, 172_814_400, 172_814_000),
    ];
    for (index, expected) in expected.iter().enumerate() {
        assert_eq!(tracks[index].analysis.as_ref(), Some(expected), "{index}");
    }
    assert_eq!(tracks[5].analysis, None);
}

/// T9 の境界: 限度ちょうどの `offset` は切り詰めず、限度より 1 大きい `offset` は限度に切り詰めてから引く。
/// 負の側の限度 (`-172_800_000`) と、それより 1 小さい `offset` も同じ。
#[test]
fn f096_t9_the_offset_at_the_limit_and_one_beyond_it_are_subtracted_after_clamping() {
    let document = document_of_tracks(
        vec![
            offset_track(1, 172_800_000, Some(two_phrase_analysis())),
            offset_track(2, 172_800_001, Some(two_phrase_analysis())),
            offset_track(3, -172_800_000, Some(two_phrase_analysis())),
            offset_track(4, -172_800_001, Some(two_phrase_analysis())),
        ],
        5,
    );
    let (_tmp, dir) = save_at_version(
        "f096-t9-limit",
        6,
        &project_with(document.clone()),
        &single_version_history(&document),
    );

    let opened = open_ok(&dir);
    let tracks = opened.project.document.tracks();
    assert_eq!(tracks[0].offset.0, 172_800_000);
    assert_eq!(tracks[1].offset.0, 172_800_000);
    let expected = two_phrase_analysis_at(-172_795_200, -172_785_600, -172_786_000);
    assert_eq!(tracks[0].analysis.as_ref(), Some(&expected));
    assert_eq!(tracks[1].analysis.as_ref(), Some(&expected));
    assert_eq!(tracks[2].offset.0, -172_800_000);
    assert_eq!(tracks[3].offset.0, -172_800_000);
    let expected_negative = two_phrase_analysis_at(172_804_800, 172_814_400, 172_814_000);
    assert_eq!(tracks[2].analysis.as_ref(), Some(&expected_negative));
    assert_eq!(tracks[3].analysis.as_ref(), Some(&expected_negative));
}

/// T10: 版ごとに `offset` の違う版 6 の `history.bin` は、各版の音符の時刻から、その版のトラックの `offset` を引く。
#[test]
fn f096_t10_a_v6_history_subtracts_the_offset_of_each_version() {
    let version_of = |offset: i64| {
        document_of_tracks(
            vec![offset_track(1, offset, Some(two_phrase_analysis()))],
            2,
        )
    };
    let history = HistoryData {
        versions: vec![version_of(0), version_of(1000), version_of(-300)],
        current: 2,
    };
    let (_tmp, dir) = save_at_version(
        "f096-t10",
        6,
        &project_with(history.versions[2].clone()),
        &history,
    );

    let opened = open_ok(&dir);
    assert!(opened.history.is_some(), "{HISTORY_CORRUPT}");
    let history = opened.history.unwrap();
    assert_eq!(history.versions.len(), 3);
    assert_eq!(history.current, 2);
    let offsets: Vec<i64> = history
        .versions
        .iter()
        .map(|document| document.tracks()[0].offset.0)
        .collect();
    assert_eq!(offsets, vec![0, 1000, -300]);
    let expected = [
        two_phrase_analysis_at(4800, 14400, 14000),
        two_phrase_analysis_at(3800, 13400, 13000),
        two_phrase_analysis_at(5100, 14700, 14300),
    ];
    for (index, expected) in expected.iter().enumerate() {
        assert_eq!(
            history.versions[index].tracks()[0].analysis.as_ref(),
            Some(expected),
            "版 {index}"
        );
    }
    assert_eq!(history.versions[2], opened.project.document);
}

/// T11: 同じフレーズの鍵を `offset` の違う 2 つのトラックの項目が参照する版 6 の `history.bin` は、項目ごとの `offset` を
/// 引いたフレーズを持つ。 同じ `offset` の項目どうしは同じ `Arc` のフレーズを持つ。
#[test]
fn f096_t11_one_phrase_key_read_by_entries_with_different_offsets_gives_each_its_own_phrase() {
    let analysis = two_phrase_analysis();
    let document = document_of_tracks(
        vec![
            offset_track(1, 0, Some(analysis.clone())),
            offset_track(2, 1000, Some(analysis.clone())),
            offset_track(3, 1000, Some(analysis.clone())),
        ],
        4,
    );
    let history = single_version_history(&document);
    let (_tmp, dir) = save_at_version("f096-t11", 6, &project_with(document), &history);
    // 3 つの項目は同じ 2 つのフレーズの鍵を参照する
    let written = read_history_json(&dir);
    assert_eq!(written["phrases"].as_object().map(|map| map.len()), Some(2));
    assert_eq!(written["tracks"].as_object().map(|map| map.len()), Some(3));

    let opened = open_ok(&dir);
    assert!(opened.history.is_some(), "{HISTORY_CORRUPT}");
    let history = opened.history.unwrap();
    let tracks = history.versions[0].tracks();
    let analyses: Vec<VocalAnalysis> = tracks
        .iter()
        .map(|track| track.analysis.clone().expect("解析結果がある"))
        .collect();
    assert_eq!(analyses[0], two_phrase_analysis_at(4800, 14400, 14000));
    assert_eq!(analyses[1], two_phrase_analysis_at(3800, 13400, 13000));
    assert_eq!(analyses[2], two_phrase_analysis_at(3800, 13400, 13000));
    for phrase in 0..2 {
        assert!(
            Arc::ptr_eq(&analyses[1].phrases[phrase], &analyses[2].phrases[phrase]),
            "同じ offset の項目はフレーズ {phrase} を共有する"
        );
        assert!(
            !Arc::ptr_eq(&analyses[0].phrases[phrase], &analyses[1].phrases[phrase]),
            "offset の違う項目はフレーズ {phrase} を共有しない"
        );
    }
}

/// T13: 版 10 で保存した 2 つのファイルの版は 10 で、開き直すと同じドキュメントと履歴になる (読み替えない)。
#[test]
fn f096_t13_files_saved_as_v10_carry_version_10_and_reopen_unchanged() {
    let version_of = |offset: i64| {
        document_of_tracks(
            vec![offset_track(1, offset, Some(two_phrase_analysis()))],
            2,
        )
    };
    let history = HistoryData {
        versions: vec![version_of(0), version_of(1000)],
        current: 1,
    };
    let data = project_with(history.versions[1].clone());
    let (_tmp, dir) = save_at_version("f096-t13", 10, &data, &history);

    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(10));
    assert_eq!(
        history_header(&dir),
        vec![
            0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 0x0A, 0x00, 0x00, 0x00
        ]
    );
    let opened = open_ok(&dir);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
}

/// T13: 版 6 から開いて保存すると、アプリの今の版 (14) で書かれ、音符の時刻は読み替えた値になる。
#[test]
fn f096_t13_opening_a_v6_project_and_saving_it_writes_version_14_with_the_converted_times() {
    let document = document_of_tracks(vec![offset_track(1, 1000, Some(two_phrase_analysis()))], 2);
    let history = single_version_history(&document);
    let (_tmp, dir) = save_at_version("f096-t13-v6", 6, &project_with(document), &history);
    let opened = open_ok(&dir);

    let resaved_tmp = TempDir::new("f096-t13-resaved");
    let resaved = resaved_tmp.path().join("song.voxproj");
    let current = Migrations::default().current_version();
    assert_eq!(current, 14);
    let result = write_project(
        &resaved,
        &opened.project,
        &opened.history.clone().expect("編集履歴を読み込めた"),
        &RealFileOps,
        current,
    );
    assert_eq!(result, Ok(()), "保存できる");

    let project = read_json(&resaved, "project.json");
    assert_eq!(project["schema_version"], json!(14));
    assert_eq!(
        project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]["timing"]["base"]["start"],
        json!(3800)
    );
    assert_eq!(
        project["document"]["tracks"][0]["analysis"]["phrases"][1]["notes"][0]["timing"]["manual"]
            ["start"],
        json!(13000)
    );
    assert_eq!(history_header(&resaved)[8..], [0x0E, 0x00, 0x00, 0x00]);
    // 開き直しても同じ (版 14 は読み替えない)
    let reopened = open_ok(&resaved);
    assert_eq!(reopened.project, opened.project);
    assert_eq!(reopened.history, opened.history);
}

/// T15: 同じ JSON の中身で版の番号だけが違うファイル。 音符を持てる版 2〜6 は (各版の移行を通って) 読み替え、版 7 は読み替えない。
/// 版 1 は音符 (解析結果) を持てない (版 1 → 版 2 の移行がすべてのトラックに `analysis: null` を置く) ので、読み替える音符がない。
#[test]
fn f096_t15_versions_2_to_6_are_converted_and_version_7_is_not() {
    let document = document_of_tracks(vec![offset_track(1, 1000, Some(two_phrase_analysis()))], 2);
    let history = single_version_history(&document);
    for version in [2, 3, 4, 5, 6] {
        let (_tmp, dir) = save_at_version(
            "f096-t15-old",
            version,
            &project_with(document.clone()),
            &history,
        );
        let opened = open_ok(&dir);
        assert_eq!(
            opened.project.document.tracks()[0].analysis,
            Some(two_phrase_analysis_at(3800, 13400, 13000)),
            "版 {version} の project.json"
        );
        assert_eq!(
            opened.history.expect("編集履歴を読める").versions[0].tracks()[0].analysis,
            Some(two_phrase_analysis_at(3800, 13400, 13000)),
            "版 {version} の history.bin"
        );
    }
    let (_tmp, dir) = save_at_version("f096-t15-v7", 7, &project_with(document), &history);
    let opened = open_ok(&dir);
    assert_eq!(
        opened.project.document.tracks()[0].analysis,
        Some(two_phrase_analysis_at(4800, 14400, 14000))
    );
    assert_eq!(
        opened.history.expect("版 7 の履歴").versions[0].tracks()[0].analysis,
        Some(two_phrase_analysis_at(4800, 14400, 14000))
    );
}

/// Review Focus: 版 6 の `project.json` と版 7 の `history.bin` のヘッダーの組は、今と同じく編集履歴を読み込まない
/// (版 7 の読み替えを当てない)。 `project.json` は開ける。
#[test]
fn f096_a_v6_project_with_a_v7_history_header_does_not_read_the_history() {
    let document = document_of_tracks(vec![offset_track(1, 1000, Some(two_phrase_analysis()))], 2);
    let history = single_version_history(&document);
    let (_tmp, dir) = save_at_version("f096-mixed", 6, &project_with(document), &history);
    let mut bytes = read_bytes(&dir.join("history.bin"));
    bytes[8..12].copy_from_slice(&7u32.to_le_bytes());
    write_bytes(&dir.join("history.bin"), &bytes);

    let opened = open_ok(&dir);
    assert_eq!(opened.history, None, "{HISTORY_CORRUPT}");
    assert_eq!(
        opened.project.document.tracks()[0].analysis,
        Some(two_phrase_analysis_at(3800, 13400, 13000))
    );
}

/// 引き算が `i64` に収まらない版 6 の `project.json` は不正として開けない。 収まる境界の値は開ける。
#[test]
fn f096_a_v6_project_whose_note_start_minus_the_offset_overflows_cannot_be_opened() {
    let analysis_at = |start: i64| two_phrase_analysis_at(start, 14400, 14000);
    let open_with = |label: &str, start: i64| {
        let document = document_of_tracks(vec![offset_track(1, 1000, Some(analysis_at(start)))], 2);
        let (_tmp, dir) = save_at_version(
            label,
            6,
            &project_with(document.clone()),
            &single_version_history(&document),
        );
        open(&dir).map(|opened| opened.project)
    };
    // i64::MIN + 1000 - 1000 は i64::MIN で収まる
    let fits = open_with("f096-overflow-fits", i64::MIN + 1000);
    assert!(fits.is_ok(), "{fits:?}");
    let fits = fits.unwrap();
    assert_eq!(
        fits.document.tracks()[0].analysis.as_ref().unwrap().phrases[0].notes()[0]
            .timing
            .base
            .start,
        TrackFrame(i64::MIN)
    );
    // i64::MIN + 999 - 1000 は収まらない
    assert_eq!(
        open_with("f096-overflow-over", i64::MIN + 999),
        Err(OpenError::CannotOpen)
    );
    // 負の補正を引く (足し算になる) 側の端: `i64::MAX - 999` から `-1000` を引くと収まらない
    let document = document_of_tracks(
        vec![offset_track(1, -1000, Some(analysis_at(i64::MAX - 999)))],
        2,
    );
    let (_tmp, dir) = save_at_version(
        "f096-overflow-max",
        6,
        &project_with(document.clone()),
        &single_version_history(&document),
    );
    assert_eq!(open(&dir).map(|o| o.project), Err(OpenError::CannotOpen));
}

/// 引き算が `i64` に収まらない版を持つ版 6 の `history.bin` は、編集履歴を読み込めない。 `project.json` は開ける。
#[test]
fn f096_a_v6_history_whose_note_start_minus_the_offset_overflows_is_not_read() {
    let overflowing = document_of_tracks(
        vec![offset_track(
            1,
            1000,
            Some(two_phrase_analysis_at(i64::MIN + 10, 14400, 14000)),
        )],
        2,
    );
    let current = document_of_tracks(vec![offset_track(1, 1000, None)], 2);
    let history = HistoryData {
        versions: vec![overflowing, current.clone()],
        current: 1,
    };
    let (_tmp, dir) = save_at_version("f096-history-overflow", 6, &project_with(current), &history);

    let opened = open_ok(&dir);
    assert_eq!(opened.history, None, "{HISTORY_CORRUPT}");
}

// ---- f124: テンポ・キー・手の印、保存形式の版 8 ----
// 期待値は design doc の `### 保存形式の版 8` の表と、実装計画の版 8 の JSON の例の literal。

/// 版 7 のトラックの JSON (ソース aa)。 `analyzed` なら、フレーズのない解析結果を持つ。
fn v7_track(id: u64, role: &str, offset: i64, analyzed: bool) -> Value {
    let analysis = if analyzed {
        json!({ "frames": FRAMES_HEX, "next_note_id": 1, "phrases": [] })
    } else {
        Value::Null
    };
    json!({
        "id": id, "role": role, "source": HASH_AA, "name": format!("t{id}"),
        "volume_db": 0.0, "pan": 0.0, "fade_in": 0, "fade_out": 0,
        "mute": false, "solo": false, "visible": true, "offset": offset,
        "analysis": analysis
    })
}

/// 版 7 の版の項目 (`project.json` の `document` と `history.bin` の `versions[]` の形)。
fn v7_version(tracks: Value, key: Value, auto_pitch: Value) -> Value {
    json!({ "next_track_id": 6, "tracks": tracks, "key": key, "auto_pitch": auto_pitch })
}

/// 版 7 の `project.json` (`document`) と `history.bin` (`history`) を直接書いたフォルダ。
fn write_v7_folder(label: &str, document: Value, history: Value) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    std::fs::create_dir_all(&dir).expect("フォルダを作れる");
    let project = json!({
        "schema_version": 7,
        "sources": [
            { "hash": HASH_AA, "path": "C:\\audio\\vocal.wav", "sample_rate": 48000, "channels": 1, "frames": 48000 }
        ],
        "document": document,
        "view": {
            "pixels_per_second": 100.0, "view_start": 0.0,
            "panels": { "toolbar": true, "track_list": true, "inspector": true, "transport": true, "status": true },
            "track_list_width": 200.0, "inspector_width": 280.0
        },
        "pitch_marks": []
    });
    write_json(&dir, "project.json", &project);
    write_history(&dir, 7, &history);
    (tmp, dir)
}

/// 版 7 の 3 つの版の履歴。 版 0 はカラオケなし、版 1 はカラオケ 2 つ (並びの後ろが識別子の小さいほう)、版 2 は
/// カラオケ 1 つ。 現在の版は 1。 返すのは (`project.json` の `document`, `history.bin`)。
fn v7_three_versions() -> (Value, Value) {
    let tracks = json!({
        "v0": v7_track(1, "CoverVocal", 0, true),
        "vp": v7_track(2, "CoverVocal", 1, true),
        "vm": v7_track(3, "CoverVocal", -1, false),
        "k5": v7_track(5, "Karaoke", 0, false),
        "k4": v7_track(4, "Karaoke", 1, false),
    });
    let c_major = json!({ "tonic": 0, "mode": "major" });
    let a_minor = json!({ "tonic": 9, "mode": "minor" });
    let versions = [
        (
            vec!["v0", "vp", "vm"],
            Value::Null,
            json!({ "key": c_major, "reanalyzed": false }),
        ),
        (
            vec!["v0", "vp", "vm", "k5", "k4"],
            a_minor,
            json!({ "key": null, "reanalyzed": true }),
        ),
        (vec!["v0", "k5"], Value::Null, Value::Null),
    ];
    let document = |(names, key, record): &(Vec<&str>, Value, Value)| {
        let inline: Vec<Value> = names.iter().map(|name| tracks[*name].clone()).collect();
        v7_version(Value::Array(inline), key.clone(), record.clone())
    };
    let history = json!({
        "phrases": {},
        "tracks": tracks,
        "versions": versions
            .iter()
            .map(|(names, key, record)| v7_version(json!(names), key.clone(), record.clone()))
            .collect::<Vec<_>>(),
        "current": 1
    });
    (document(&versions[1]), history)
}

/// 版の各トラックの (識別子, 手の印)。
fn marks_of(document: &Document) -> Vec<(u64, bool)> {
    document
        .tracks()
        .iter()
        .map(|track| (track.id.0, track.offset_by_hand))
        .collect()
}

fn auto_record(keys: &[(u64, Option<MusicalKey>)], reanalyzed: bool) -> Option<AutoPitchRecord> {
    Some(AutoPitchRecord {
        tracks: keys
            .iter()
            .map(|&(id, key)| (TrackId(id), TrackCorrection { key, timing: None }))
            .collect(),
        reanalyzed,
    })
}

#[test]
fn m11_v7_project_and_history_become_version_8_by_the_table() {
    let (document, history) = v7_three_versions();
    let (_tmp, dir) = write_v7_folder("m11", document, history);

    let opened = open_ok(&dir);
    let read = opened.history.expect("編集履歴を読める");
    assert_eq!(read.current, 1);
    assert_eq!(read.versions.len(), 3);
    let (v0, v1, v2) = (&read.versions[0], &read.versions[1], &read.versions[2]);
    assert_eq!(&opened.project.document, v1);

    // 手の印: 歌ってみたボーカルの開始位置補正が 0 以外のときだけ。 カラオケは 1 でも付かない
    assert_eq!(marks_of(v0), [(1, false), (2, true), (3, true)]);
    assert_eq!(
        marks_of(v1),
        [(1, false), (2, true), (3, true), (5, false), (4, false)]
    );
    assert_eq!(marks_of(v2), [(1, false), (5, false)]);

    // キー: 値は手の値に、null は未判定に。 トラックのキーは「曲のキーと同じ」
    let unestimated = SongKey {
        detected: None,
        manual: None,
    };
    assert_eq!(v0.song_key(), &unestimated);
    assert_eq!(
        v1.song_key(),
        &SongKey {
            detected: None,
            manual: Some(KeyChoice::Key(musical_key(9, KeyMode::Minor))),
        }
    );
    assert_eq!(v2.song_key(), &unestimated);
    for version in &read.versions {
        for track in version.tracks() {
            assert_eq!(track.key, TrackKey::SameAsSong);
        }
    }

    // テンポは未判定で 4/4。 起点は版ごとの使うカラオケ (識別子が最小)、なければ固定の 0 秒
    let tempo = |origin| SongTempo {
        origin,
        layers: Estimated {
            detected: None,
            manual: None,
        },
        time_signature: TimeSignature::FourFour,
    };
    assert_eq!(v0.tempo(), &tempo(TempoOrigin::Fixed(Seconds(0.0))));
    assert_eq!(v1.tempo(), &tempo(TempoOrigin::Track(TrackId(4))));
    assert_eq!(v2.tempo(), &tempo(TempoOrigin::Track(TrackId(5))));
    for version in &read.versions {
        assert_eq!(version.analyzed_karaoke(), None);
    }

    // 記録のキーは、その版の、解析結果を持つ歌ってみたボーカル (1 と 2。 3 は解析がない) のそれぞれに写る
    let c_major = Some(musical_key(0, KeyMode::Major));
    assert_eq!(
        v0.auto_pitch(),
        auto_record(&[(1, c_major), (2, c_major)], false).as_ref()
    );
    assert_eq!(
        v1.auto_pitch(),
        auto_record(&[(1, None), (2, None)], true).as_ref()
    );
    assert_eq!(v2.auto_pitch(), None);

    // 版どうしのトラックは共有したまま
    assert!(Arc::ptr_eq(&v0.tracks()[0], &v1.tracks()[0]));
    assert!(Arc::ptr_eq(&v0.tracks()[2], &v1.tracks()[2]));
    assert!(Arc::ptr_eq(&v1.tracks()[3], &v2.tracks()[1]));
}

#[test]
fn m11_v7_files_with_a_broken_key_or_record_cannot_be_opened() {
    type Edit = fn(&mut Value);
    let cases: [(&str, Edit); 5] = [
        ("key が文字列", |d| d["key"] = json!("C major")),
        ("key がない", |d| remove_key(d, "", "key")),
        ("auto_pitch.key がない", |d| {
            remove_key(d, "/auto_pitch", "key")
        }),
        ("auto_pitch.key が文字列", |d| {
            d["auto_pitch"]["key"] = json!("C major")
        }),
        ("auto_pitch がない", |d| remove_key(d, "", "auto_pitch")),
    ];
    for (label, edit) in cases {
        let (mut document, history) = v7_three_versions();
        edit(&mut document);
        let (_tmp, dir) = write_v7_folder("m11-broken", document, history);
        assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
    }
}

#[test]
fn m11_the_v7_to_v8_migrations_pass_other_shapes_through() {
    assert_eq!(migrate_project_v7_to_v8(json!(7)), json!(7));
    assert_eq!(
        migrate_project_v7_to_v8(json!({ "document": 3 })),
        json!({ "document": 3, "vocal_alignments": [] })
    );
    assert_eq!(migrate_history_v7_to_v8(json!([1])), json!([1]));
    assert_eq!(
        migrate_history_v7_to_v8(json!({ "tracks": 5, "versions": [7] })),
        json!({ "tracks": 5, "versions": [7] })
    );
}

/// 版 7 で加わっていないキーを持つトラックや版は、版 8 の値で置き換える。
#[test]
fn m11_the_v7_to_v8_project_migration_replaces_unknown_keys() {
    let input = json!({
        "schema_version": 7,
        "document": {
            "next_track_id": 2,
            "tracks": [ { "id": 1, "role": "Karaoke", "offset": 5, "key": 1, "offset_by_hand": true } ],
            "key": null,
            "tempo": "x",
            "analyzed_karaoke": 9,
            "auto_pitch": null
        },
        "vocal_alignments": "x"
    });
    assert_eq!(
        migrate_project_v7_to_v8(input),
        json!({
            "schema_version": 7,
            "document": {
                "next_track_id": 2,
                "tracks": [ { "id": 1, "role": "Karaoke", "offset": 5, "key": null, "offset_by_hand": false } ],
                "key": { "detected": null, "manual": null },
                "tempo": {
                    "origin": { "track": 1, "seconds": null },
                    "detected": null, "manual": null, "time_signature": "4/4"
                },
                "analyzed_karaoke": null,
                "auto_pitch": null
            },
            "vocal_alignments": []
        })
    );
}

fn section(start: Option<f64>, bpm: f64, bar_start: f64, on_detected_beats: bool) -> TempoSection {
    TempoSection {
        start: start.map(Seconds),
        bpm,
        bar_start: Seconds(bar_start),
        on_detected_beats,
    }
}

fn sections(list: Vec<TempoSection>) -> TempoSections {
    let sections = TempoSections::new(list);
    assert!(sections.is_some(), "区切りの条件を満たす");
    sections.unwrap()
}

/// 版 8 の新しい項目のすべてに、既定でない値を置いた版。 トラックは、カラオケ (識別子 1、補正 24000) と、
/// 歌ってみたボーカル 3 つ (2 は印あり・独自のキー、3 は印あり・キーなし、4 は既定)。
fn rich_document() -> Document {
    let karaoke = Track {
        role: TrackRole::Karaoke,
        offset: FrameOffset(24000),
        ..track(1, 0xaa, "karaoke", 0.0)
    };
    let own_key = Track {
        offset_by_hand: true,
        follows_original: false,
        key: TrackKey::Own(KeyChoice::Key(musical_key(9, KeyMode::Minor))),
        ..track(2, 0xaa, "a", 0.0)
    };
    let no_key = Track {
        offset_by_hand: true,
        follows_original: false,
        key: TrackKey::Own(KeyChoice::NoKey),
        ..track(3, 0xaa, "b", 0.0)
    };
    let plain = track(4, 0xaa, "c", 0.0);
    let tracks = [karaoke, own_key, no_key, plain];
    Document::from_parts(tracks.into_iter().map(Arc::new).collect(), TrackId(5))
        .with_song_key(SongKey {
            detected: Some([
                musical_key(4, KeyMode::Major),
                musical_key(1, KeyMode::Minor),
                musical_key(11, KeyMode::Major),
            ]),
            manual: Some(KeyChoice::NoKey),
        })
        .with_tempo(SongTempo {
            origin: TempoOrigin::Track(TrackId(1)),
            layers: Estimated {
                detected: Some(sections(vec![
                    section(None, 113.98765432109876, 0.5, true),
                    section(Some(10.0), 90.5, 10.25, false),
                ])),
                manual: Some(sections(vec![
                    section(None, 228.0, -0.25, false),
                    section(Some(12.5), 100.0, 12.5, true),
                ])),
            },
            time_signature: TimeSignature::SixEight,
        })
        .with_analyzed_karaoke(Some(TrackId(1)))
        .with_auto_pitch(auto_record(
            &[(2, Some(musical_key(7, KeyMode::Major))), (3, None)],
            true,
        ))
}

/// カラオケのない版。 起点は固定の -1.5 秒、手の値のキー、判定に使ったカラオケは削除済みの 9。
fn rich_document_without_karaoke() -> Document {
    Document::from_parts(vec![Arc::new(track(2, 0xaa, "a", 0.0))], TrackId(10))
        .with_song_key(SongKey {
            detected: None,
            manual: Some(KeyChoice::Key(musical_key(2, KeyMode::Major))),
        })
        .with_tempo(SongTempo {
            origin: TempoOrigin::Fixed(Seconds(-1.5)),
            layers: Estimated {
                detected: None,
                manual: Some(sections(vec![section(None, 72.25, 1.75, false)])),
            },
            time_signature: TimeSignature::TwoFour,
        })
        .with_analyzed_karaoke(Some(TrackId(9)))
        .with_auto_pitch(auto_record(&[(9, None)], false))
}

#[test]
fn m12_every_new_field_is_written_and_read_back() {
    let history = HistoryData {
        versions: vec![
            Document::new(),
            rich_document_without_karaoke(),
            rich_document(),
        ],
        current: 2,
    };
    let data = project_with(rich_document());
    let (_tmp, dir) = save_to_new_dir_v14("m12", &data, &history);

    let project = read_json(&dir, "project.json");
    assert_eq!(project["vocal_alignments"], json!([]));
    let document = &project["document"];
    assert_eq!(document["tracks"][1]["follows_original"], json!(false));
    assert_eq!(document["tracks"][3]["follows_original"], json!(true));
    let c_sharp_minor = json!({ "tonic": 1, "mode": "minor" });
    assert_eq!(
        document["key"],
        json!({
            "detected": [ { "tonic": 4, "mode": "major" }, c_sharp_minor, { "tonic": 11, "mode": "major" } ],
            "manual": { "key": null }
        })
    );
    assert_eq!(
        document["tempo"],
        json!({
            "origin": { "track": 1, "seconds": null },
            "detected": [
                { "start": null, "bpm": 113.98765432109876, "bar_start": 0.5, "on_detected_beats": true },
                { "start": 10.0, "bpm": 90.5, "bar_start": 10.25, "on_detected_beats": false }
            ],
            "manual": [
                { "start": null, "bpm": 228.0, "bar_start": -0.25, "on_detected_beats": false },
                { "start": 12.5, "bpm": 100.0, "bar_start": 12.5, "on_detected_beats": true }
            ],
            "time_signature": "6/8"
        })
    );
    assert_eq!(document["analyzed_karaoke"], json!(1));
    assert_eq!(
        document["auto_pitch"],
        json!({
            "keys": [ { "track": 2, "key": { "tonic": 7, "mode": "major" }, "timing": null }, { "track": 3, "key": null, "timing": null } ],
            "reanalyzed": true
        })
    );
    let marks_and_keys: Vec<(Value, Value)> = document["tracks"]
        .as_array()
        .expect("配列")
        .iter()
        .map(|track| (track["offset_by_hand"].clone(), track["key"].clone()))
        .collect();
    assert_eq!(
        marks_and_keys,
        [
            (json!(false), Value::Null),
            (
                json!(true),
                json!({ "key": { "tonic": 9, "mode": "minor" } })
            ),
            (json!(true), json!({ "key": null })),
            (json!(false), Value::Null),
        ]
    );
    // 版の項目も同じ 5 つを持つ。 固定の起点は秒だけを持つ
    let written = read_history_json(&dir);
    for key in [
        "key",
        "tempo",
        "analyzed_karaoke",
        "auto_pitch",
        "transpose_semitones",
    ] {
        assert_eq!(written["versions"][2][key], document[key], "{key}");
    }
    assert_eq!(
        written["versions"][1]["tempo"]["origin"],
        json!({ "track": null, "seconds": -1.5 })
    );
    assert_eq!(
        written["versions"][0]["key"],
        json!({ "detected": null, "manual": null })
    );

    let opened = open_ok(&dir);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
    let bpm = opened
        .project
        .document
        .tempo()
        .layers
        .detected
        .as_ref()
        .map(|sections| sections.as_slice()[0].bpm.to_bits());
    assert_eq!(bpm, Some(113.98765432109876_f64.to_bits()));
}

/// `rich_document` を版 10 で保存し、`project.json` を `edit` で書き換えて開く。
fn open_rich_project_edited(
    document: &Document,
    edit: &dyn Fn(&mut Value),
) -> Result<OpenedProject, OpenError> {
    let history = HistoryData {
        versions: vec![document.clone()],
        current: 0,
    };
    let (_tmp, dir) = save_to_new_dir("m13", &project_with(document.clone()), &history);
    edit_json(&dir, "project.json", edit);
    open(&dir)
}

/// (ラベル, 版 10 の `project.json` の書き換え, 開けるか) の組を確かめる。
fn check_m13(document: &Document, cases: &[(String, TrackEdit, bool)]) {
    for (label, edit, opens) in cases {
        let result = open_rich_project_edited(document, edit.as_ref());
        match result {
            Ok(_) => assert!(*opens, "{label}: 開けないはず"),
            Err(error) => {
                assert!(!*opens, "{label}: 開けるはず ({error:?})");
                assert_eq!(error, OpenError::CannotOpen, "{label}");
            }
        }
    }
}

fn set_case(
    label: &str,
    pointer: &'static str,
    value: Value,
    opens: bool,
) -> (String, TrackEdit, bool) {
    let edit: TrackEdit = Box::new(move |project: &mut Value| {
        let target = project.pointer_mut(pointer);
        assert!(target.is_some(), "{pointer} がある");
        if let Some(target) = target {
            *target = value.clone();
        }
    });
    (label.to_string(), edit, opens)
}

#[test]
fn m13_broken_tempo_key_and_record_values_cannot_be_opened() {
    let first =
        json!({ "start": null, "bpm": 120.0, "bar_start": 0.0, "on_detected_beats": false });
    let at = |start: f64| json!({ "start": start, "bpm": 120.0, "bar_start": start, "on_detected_beats": false });
    let detected = "/document/tempo/detected";
    let manual = "/document/tempo/manual";
    let bpm = "/document/tempo/detected/0/bpm";
    let signature = "/document/tempo/time_signature";
    let origin = "/document/tempo/origin";
    let keys = "/document/auto_pitch/keys";
    let detected_key = "/document/key/detected";
    let three_keys = |tonic: u8| {
        json!([
            { "tonic": tonic, "mode": "major" },
            { "tonic": 0, "mode": "major" },
            { "tonic": 0, "mode": "major" }
        ])
    };
    let entry = |track: i64| json!({ "track": track, "key": null, "timing": null });
    let cases = [
        set_case("区切り 0 個", detected, json!([]), false),
        set_case("手の区切り 0 個", manual, json!([]), false),
        set_case("区切り 1 個", detected, json!([first]), true),
        set_case(
            "始まりが 10.0・10.0",
            detected,
            json!([first, at(10.0), at(10.0)]),
            false,
        ),
        set_case(
            "始まりが 10.0・10.5",
            detected,
            json!([first, at(10.0), at(10.5)]),
            true,
        ),
        set_case("最初の区切りに始まり", detected, json!([at(0.0)]), false),
        set_case(
            "2 つ目に始まりがない",
            detected,
            json!([first, first]),
            false,
        ),
        set_case("bpm 0", bpm, json!(0.0), false),
        set_case("bpm -1", bpm, json!(-1.0), false),
        // 手で入力できる範囲 (20〜400) は、保存された値に当てはめない
        set_case("bpm 19.5", bpm, json!(19.5), true),
        set_case("bpm 400.5", bpm, json!(400.5), true),
        set_case("拍子 7/8", signature, json!("7/8"), false),
        set_case("拍子 2/4", signature, json!("2/4"), true),
        set_case(
            "起点が固定の秒",
            origin,
            json!({ "track": null, "seconds": 0.0 }),
            false,
        ),
        set_case(
            "起点が版にないトラック",
            origin,
            json!({ "track": 9, "seconds": null }),
            false,
        ),
        set_case(
            "起点がボーカル",
            origin,
            json!({ "track": 2, "seconds": null }),
            false,
        ),
        set_case(
            "起点が両方 null",
            origin,
            json!({ "track": null, "seconds": null }),
            false,
        ),
        set_case(
            "起点が両方に値",
            origin,
            json!({ "track": 1, "seconds": 0.0 }),
            false,
        ),
        set_case(
            "判定のキー 2 つ",
            detected_key,
            json!([entry_key(), entry_key()]),
            false,
        ),
        set_case(
            "判定のキー 4 つ",
            detected_key,
            json!([entry_key(), entry_key(), entry_key(), entry_key()]),
            false,
        ),
        set_case("判定のキー 3 つ", detected_key, three_keys(11), true),
        set_case(
            "判定のキーの tonic が 12",
            detected_key,
            three_keys(12),
            false,
        ),
        set_case(
            "手のキーの tonic が 12",
            "/document/key/manual",
            json!({ "key": { "tonic": 12, "mode": "major" } }),
            false,
        ),
        set_case(
            "トラックのキーの tonic が 12",
            "/document/tracks/1/key/key/tonic",
            json!(12),
            false,
        ),
        set_case(
            "記録のキーの tonic が 12",
            "/document/auto_pitch/keys/0/key/tonic",
            json!(12),
            false,
        ),
        set_case(
            "記録のトラックが重なる",
            keys,
            json!([entry(2), entry(2)]),
            false,
        ),
        set_case(
            "記録のトラックが違う",
            keys,
            json!([entry(2), entry(3)]),
            true,
        ),
        set_case("記録のトラックが版にない", keys, json!([entry(99)]), true),
        set_case("記録のトラックが負", keys, json!([entry(-1)]), false),
        set_case(
            "判定に使ったカラオケが版にない",
            "/document/analyzed_karaoke",
            json!(99),
            true,
        ),
        set_case(
            "判定に使ったカラオケが負",
            "/document/analyzed_karaoke",
            json!(-1),
            false,
        ),
        set_case(
            "vocal_alignments がオブジェクト",
            "/vocal_alignments",
            json!({}),
            false,
        ),
        set_case(
            // f135 で要素に型が付いた (それまでは配列であることだけを確かめていた)
            "vocal_alignments の要素が数",
            "/vocal_alignments",
            json!([1]),
            false,
        ),
        // 新しいオブジェクトは、値を位置で並べた配列では読まない
        set_case("key が配列", "/document/key", json!([null, null]), false),
        set_case(
            "manual が配列",
            "/document/key/manual",
            json!([null]),
            false,
        ),
        set_case(
            "tempo が配列",
            "/document/tempo",
            json!([{ "track": 1, "seconds": null }, null, null, "4/4"]),
            false,
        ),
        set_case("origin が配列", origin, json!([1, null]), false),
        set_case(
            "区切りが配列",
            detected,
            json!([[null, 120.0, 0.0, false]]),
            false,
        ),
        set_case("記録の項目が配列", keys, json!([[2, null]]), false),
        set_case(
            "トラックのキーが配列",
            "/document/tracks/1/key",
            json!([null]),
            false,
        ),
    ];
    check_m13(&rich_document(), &cases);
    // カラオケのない版の起点は固定の秒だけ
    let cases = [
        set_case(
            "カラオケなしで起点がトラック",
            origin,
            json!({ "track": 2, "seconds": null }),
            false,
        ),
        set_case(
            "カラオケなしで起点が固定",
            origin,
            json!({ "track": null, "seconds": 3.0 }),
            true,
        ),
    ];
    check_m13(&rich_document_without_karaoke(), &cases);
    // 2 つ目のカラオケを起点にはできない
    let cases = [
        set_case(
            "起点が 1 つ目のカラオケ",
            origin,
            json!({ "track": 1, "seconds": null }),
            true,
        ),
        set_case(
            "起点が 2 つ目のカラオケ",
            origin,
            json!({ "track": 5, "seconds": null }),
            false,
        ),
    ];
    check_m13(&document_with_second_karaoke(), &cases);
}

/// `rich_document` に、2 つ目のカラオケ (識別子 5) を加えたドキュメント。 起点は 1 つ目のカラオケ。
fn document_with_second_karaoke() -> Document {
    let doc = rich_document();
    let mut tracks = doc.tracks().to_vec();
    tracks.push(Arc::new(Track {
        role: TrackRole::Karaoke,
        ..track(5, 0xaa, "k2", 0.0)
    }));
    Document::from_parts(tracks, TrackId(6)).with_tempo(doc.tempo().clone())
}

fn entry_key() -> Value {
    json!({ "tonic": 0, "mode": "major" })
}

#[test]
fn the_writer_refuses_a_tempo_origin_the_reader_would_reject() {
    let with_origin = |document: Document, origin: TempoOrigin| {
        let tempo = SongTempo {
            origin,
            ..document.tempo().clone()
        };
        document.with_tempo(tempo)
    };
    let cases: [(&str, Document, bool); 6] = [
        ("起点が使うカラオケ (対照)", rich_document(), true),
        (
            "カラオケがなくて固定の秒 (対照)",
            rich_document_without_karaoke(),
            true,
        ),
        (
            "カラオケがあるのに固定の秒",
            with_origin(rich_document(), TempoOrigin::Fixed(Seconds(0.0))),
            false,
        ),
        (
            "カラオケがないのにトラック",
            with_origin(
                rich_document_without_karaoke(),
                TempoOrigin::Track(TrackId(2)),
            ),
            false,
        ),
        (
            "起点が 1 つ目のカラオケ (対照)",
            document_with_second_karaoke(),
            true,
        ),
        (
            "起点が 2 つ目のカラオケ",
            with_origin(
                document_with_second_karaoke(),
                TempoOrigin::Track(TrackId(5)),
            ),
            false,
        ),
    ];
    for (label, document, writable) in cases {
        // project.json
        assert_eq!(
            crate::project_format::encode_project(&project_with(document.clone()), 10).is_some(),
            writable,
            "encode_project: {label}"
        );
        // history.bin
        let history = HistoryData {
            versions: vec![document.clone()],
            current: 0,
        };
        assert_eq!(
            crate::project_format::encode_history(&history, 10).is_some(),
            writable,
            "encode_history: {label}"
        );
        // 保存の全体: 書けないなら保存が失敗し、何も作らない
        let tmp = TempDir::new("origin-refusal");
        let dir = tmp.path().join("song.voxproj");
        let result = write_project_v10(&dir, &project_with(document), &history, &RealFileOps);
        if writable {
            assert_eq!(result, Ok(()), "write_project: {label}");
        } else {
            assert_eq!(
                result,
                Err(SaveError::WriteFailed),
                "write_project: {label}"
            );
            assert!(!dir.exists(), "write_project (何も作らない): {label}");
        }
    }
}

#[test]
fn m13_every_new_key_is_required() {
    let cases: [(&str, &str); 27] = [
        ("", "vocal_alignments"),
        ("/document", "tempo"),
        ("/document", "analyzed_karaoke"),
        ("/document/tracks/0", "offset_by_hand"),
        ("/document/tracks/0", "key"),
        ("/document/tracks/1/key", "key"),
        ("/document/key", "detected"),
        ("/document/key", "manual"),
        ("/document/key/manual", "key"),
        ("/document/tempo", "origin"),
        ("/document/tempo", "detected"),
        ("/document/tempo", "manual"),
        ("/document/tempo", "time_signature"),
        ("/document/tempo/origin", "track"),
        ("/document/tempo/origin", "seconds"),
        ("/document/tempo/detected/0", "start"),
        ("/document/tempo/detected/0", "bpm"),
        ("/document/tempo/detected/0", "bar_start"),
        ("/document/tempo/detected/0", "on_detected_beats"),
        ("/document/tempo/manual/0", "start"),
        ("/document/auto_pitch", "keys"),
        ("/document/auto_pitch", "reanalyzed"),
        ("/document/auto_pitch/keys/0", "track"),
        ("/document/auto_pitch/keys/0", "key"),
        ("/document/auto_pitch/keys/0", "timing"),
        ("/document/key/detected/0", "tonic"),
        ("/document/key/detected/0", "mode"),
    ];
    for (pointer, key) in cases {
        let result = open_rich_project_edited(&rich_document(), &|project| {
            remove_key(project, pointer, key)
        });
        assert_eq!(
            result.err(),
            Some(OpenError::CannotOpen),
            "{pointer}/{key} がない"
        );
    }
}

#[test]
fn m13_a_broken_value_only_in_history_bin_drops_the_history() {
    let edits: [(&str, HistoryEdit); 3] = [
        ("区切り 0 個", |v| v["tempo"]["detected"] = json!([])),
        ("起点が固定の秒", |v| {
            v["tempo"]["origin"] = json!({ "track": null, "seconds": 0.0 })
        }),
        ("起点がない", |v| remove_key(v, "/tempo", "origin")),
    ];
    let history = HistoryData {
        versions: vec![rich_document(), rich_document()],
        current: 1,
    };
    let data = project_with(rich_document());
    for (label, edit) in edits {
        let (_tmp, dir) = save_to_new_dir_v14("m13-history", &data, &history);
        let mut json = read_history_json(&dir);
        edit(&mut json["versions"][0]);
        write_history(&dir, 14, &json);
        let opened = open_ok(&dir);
        assert_eq!(opened.project, data, "{label}");
        assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
    }
}

/// `history.bin` の JSON を書き換える (ヘッダーの版は 10)。
fn edit_history_json_v10(dir: &Path, edit: impl FnOnce(&mut Value)) {
    let mut value = read_history_json(dir);
    edit(&mut value);
    write_history(dir, 10, &value);
}

/// 版 1〜6 のファイルは版 7 を経て今の版になる。 開始位置補正 1 の歌ってみたボーカルは、版 2〜6 では音符の時刻の
/// 読み替えと手の印の両方を受ける (版 1 は解析結果を持てない)。 カラオケには付かず、起点はカラオケになる。
#[test]
fn m11_files_before_version_7_get_the_time_shift_the_hand_mark_and_the_origin() {
    let karaoke = Track {
        role: TrackRole::Karaoke,
        ..offset_track(2, 1, None)
    };
    let document = document_of_tracks(
        vec![offset_track(1, 1, Some(two_phrase_analysis())), karaoke],
        3,
    );
    let history = single_version_history(&document);
    for version in [1, 2, 3, 4, 5, 6] {
        let (_tmp, dir) = save_at_version(
            "m11-old",
            version,
            &project_with(document.clone()),
            &history,
        );
        let opened = open_ok(&dir);
        let read = opened.history.expect("編集履歴を読める");
        let analysis = (version >= 2).then(|| two_phrase_analysis_at(4799, 14399, 13999));
        for (label, read) in [
            ("project.json", &opened.project.document),
            ("history.bin", &read.versions[0]),
        ] {
            let label = format!("版 {version} の {label}");
            assert_eq!(read.tracks()[0].analysis, analysis, "{label}");
            assert_eq!(marks_of(read), [(1, true), (2, false)], "{label}");
            assert_eq!(
                read.tempo().origin,
                TempoOrigin::Track(TrackId(2)),
                "{label}"
            );
        }
    }
}

// ---- f137: タイミングの自動の値と記録、保存形式の版 9 ----
// 期待値は feature doc (f137) の検証項目 N11〜N13 と、実装計画の版 9 の JSON の形の literal。

const RECORD_RESOLUTIONS: [(BeatResolution, &str); 5] = [
    (BeatResolution::Quarter, "quarter"),
    (BeatResolution::Eighth, "eighth"),
    (BeatResolution::EighthTriplet, "eighth_triplet"),
    (BeatResolution::Sixteenth, "sixteenth"),
    (BeatResolution::SixteenthTriplet, "sixteenth_triplet"),
];

/// 区切りが 1 個か 2 個の列。
fn record_sections(count: usize) -> TempoSections {
    let first = section(None, 113.98765432109876, -0.25, false);
    match count {
        1 => sections(vec![first]),
        _ => sections(vec![first, section(Some(10.5), 90.0, 10.75, false)]),
    }
}

fn output_span(start: i64, len: u64) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

/// `note` に自動の値を持たせた音符。
fn quantized_note(note: Note, quantize: OutputSpan) -> Note {
    Note {
        timing: TimingLayers {
            quantize: Some(quantize),
            ..note.timing
        },
        ..note
    }
}

/// 音符 1 と音符 2 の解析結果で、音符 1 だけが自動の値を持つ。
fn quantized_analysis(quantize: OutputSpan) -> VocalAnalysis {
    analysis_of(
        vec![
            phrase_of(vec![quantized_note(note1(), quantize)]),
            phrase_of(vec![note2()]),
        ],
        3,
    )
}

/// 補正の記録の項目 (キーは C major、タイミングの記録は `timing`)。
fn correction(timing: Option<TimingRecord>) -> TrackCorrection {
    TrackCorrection {
        key: Some(musical_key(0, KeyMode::Major)),
        timing,
    }
}

/// 音符 1 の自動の値と、トラック 1 のタイミングの記録を持つドキュメント。
fn quantized_document(sections_count: usize, resolution: BeatResolution) -> Document {
    let timing = TimingRecord::new(record_sections(sections_count), resolution);
    doc_with_analysis(Some(quantized_analysis(output_span(5000, 4000)))).with_auto_pitch(Some(
        AutoPitchRecord {
            tracks: [(TrackId(1), correction(Some(timing)))].into(),
            reanalyzed: false,
        },
    ))
}

#[test]
fn n12_quantizes_and_timing_records_round_trip() {
    let versions: Vec<Document> = [1, 2]
        .iter()
        .flat_map(|&count| {
            RECORD_RESOLUTIONS
                .iter()
                .map(move |&(resolution, _)| quantized_document(count, resolution))
        })
        .collect();
    assert_eq!(versions.len(), 10);
    let history = HistoryData {
        current: versions.len() - 1,
        versions,
    };
    let data = project_with(history.versions[history.current].clone());
    let (_tmp, dir) = save_to_new_dir("n12-round-trip", &data, &history);

    let opened = open_ok(&dir);

    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
}

#[test]
fn n12_the_version_9_json_of_a_quantize_and_a_timing_record() {
    for (resolution, name) in RECORD_RESOLUTIONS {
        let document = quantized_document(2, resolution);
        let history = single_version_history(&document);
        let (_tmp, dir) = save_to_new_dir("n12-shape", &project_with(document), &history);
        let project = read_json(&dir, "project.json");
        let written = read_history_json(&dir);
        let record = json!({
            "sections": [
                { "start": null, "bpm": 113.98765432109876, "bar_start": -0.25, "on_detected_beats": false },
                { "start": 10.5, "bpm": 90.0, "bar_start": 10.75, "on_detected_beats": false }
            ],
            "resolution": name
        });
        let entry = json!({ "track": 1, "key": { "tonic": 0, "mode": "major" }, "timing": record });

        assert_eq!(project["document"]["auto_pitch"]["keys"], json!([entry]));
        assert_eq!(written["versions"][0]["auto_pitch"]["keys"], json!([entry]));
        assert_eq!(
            project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]["timing"]["quantize"],
            json!({ "start": 5000, "len": 4000 })
        );
        assert_eq!(
            project["document"]["tracks"][0]["analysis"]["phrases"][1]["notes"][0]["timing"]["quantize"],
            Value::Null
        );
    }
}

/// 版 9 で保存したフォルダを版 8 の形にする (記録の項目の `timing` を除き、版の番号を 8 にする)。 版 8 の音符の
/// `quantize` は `null` なので、自動の値のないドキュメントでだけ使う。
fn downgrade_to_v8(dir: &Path) {
    let strip = |document: &mut Value| {
        if let Some(entries) = document
            .pointer_mut("/auto_pitch/keys")
            .and_then(Value::as_array_mut)
        {
            for entry in entries {
                entry
                    .as_object_mut()
                    .expect("項目はオブジェクト")
                    .remove("timing");
            }
        }
    };
    edit_json(dir, "project.json", |project| {
        project["schema_version"] = json!(8);
        strip(&mut project["document"]);
    });
    let mut history = read_history_json(dir);
    for version in history["versions"].as_array_mut().expect("配列") {
        strip(version);
    }
    write_history(dir, 8, &history);
}

/// 歌ってみたボーカル 2 つ (識別子 1 と 2) の版の列。 記録がない版、片方だけの版、両方の版。 現在は 2 つ目。
fn v8_mixed_history() -> HistoryData {
    let tracks = vec![
        Arc::new(cover_with(1, "a", Some(two_phrase_analysis()))),
        Arc::new(cover_with(2, "b", Some(two_phrase_analysis()))),
    ];
    let base = Document::from_parts(tracks, TrackId(3));
    let recorded = |ids: &[u64]| {
        base.with_auto_pitch(Some(AutoPitchRecord {
            tracks: ids
                .iter()
                .map(|&id| (TrackId(id), correction(None)))
                .collect(),
            reanalyzed: false,
        }))
    };
    HistoryData {
        versions: vec![base.clone(), recorded(&[1]), recorded(&[1, 2])],
        current: 1,
    }
}

#[test]
fn n11_version_8_files_open_with_no_quantize_and_no_timing_record() {
    let history = v8_mixed_history();
    let data = project_with(history.versions[history.current].clone());
    let (tmp, dir) = save_to_new_dir("n11", &data, &history);
    downgrade_to_v8(&dir);
    // 前提: 版 8 のファイルで、記録の項目に `timing` がない
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(8));
    assert_eq!(history_header(&dir)[8..], [0x08, 0x00, 0x00, 0x00]);
    assert_eq!(
        read_json(&dir, "project.json")["document"]["auto_pitch"]["keys"][0],
        json!({ "track": 1, "key": { "tonic": 0, "mode": "major" } })
    );

    let opened = open_ok(&dir);

    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history.clone()));

    let resaved = tmp.path().join("resaved.voxproj");
    assert_eq!(
        write_project_v10(&resaved, &opened.project, &history, &RealFileOps),
        Ok(())
    );
    assert_eq!(
        read_json(&resaved, "project.json")["schema_version"],
        json!(10)
    );
    assert_eq!(history_header(&resaved)[8..], [0x0A, 0x00, 0x00, 0x00]);
    assert_eq!(
        read_json(&resaved, "project.json")["document"]["auto_pitch"]["keys"][0],
        json!({ "track": 1, "key": { "tonic": 0, "mode": "major" }, "timing": null })
    );
    assert_eq!(
        read_history_json(&resaved)["versions"][2]["auto_pitch"]["keys"][1],
        json!({ "track": 2, "key": { "tonic": 0, "mode": "major" }, "timing": null })
    );
}

#[test]
fn n11_the_v8_to_v9_migrations_add_a_null_timing_to_each_record_entry() {
    let version = |auto_pitch: Value| json!({ "next_track_id": 3, "auto_pitch": auto_pitch });
    let record = |entries: Value| json!({ "keys": entries, "reanalyzed": true });
    let old = record(
        json!([{ "track": 1, "key": null }, { "track": 2, "key": { "tonic": 0, "mode": "major" } }]),
    );
    let new = record(json!([
        { "track": 1, "key": null, "timing": null },
        { "track": 2, "key": { "tonic": 0, "mode": "major" }, "timing": null }
    ]));

    assert_eq!(
        migrate_project_v8_to_v9(
            json!({ "document": version(old.clone()), "vocal_alignments": [1] })
        ),
        json!({ "document": version(new.clone()), "vocal_alignments": [1] })
    );
    let history = |first: Value, second: Value| {
        json!({
            "phrases": { "p": { "notes": [] } },
            "tracks": { "t": { "id": 1 } },
            "versions": [version(first), version(second)],
            "current": 1
        })
    };
    assert_eq!(
        migrate_history_v8_to_v9(history(Value::Null, old)),
        history(Value::Null, new)
    );
    // 形の違う値は変えない (読む側が不正として扱う)
    for other in [
        json!(7),
        json!({ "document": 3, "versions": 5 }),
        json!({ "document": { "auto_pitch": { "keys": 5 } }, "versions": [7] }),
        json!({ "document": { "auto_pitch": { "keys": [7] } } }),
    ] {
        assert_eq!(migrate_project_v8_to_v9(other.clone()), other);
        assert_eq!(migrate_history_v8_to_v9(other.clone()), other);
    }
}

#[test]
fn n13_broken_quantizes_are_reported_as_corrupt() {
    let bad = [
        json!({ "start": 0, "len": 0 }),
        json!({ "start": 0, "len": -1 }),
        json!({ "start": 0 }),
        json!({ "len": 1 }),
        json!({ "start": 0.5, "len": 1 }),
        json!([0, 1]),
        json!(1),
    ];
    for value in bad {
        let edit = |t: &mut Value| note_of(t, 0, 0)["timing"]["quantize"] = value.clone();
        let result = open_project_with_track_edit("n13-quantize", &edit);
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{value}");
        let opened = open_history_with_track_edit("n13-quantize", &edit);
        assert_eq!(opened.history, None, "{value}: {HISTORY_CORRUPT}");
    }
}

#[test]
fn n13_a_quantize_of_length_1_is_read() {
    let edit =
        |t: &mut Value| note_of(t, 0, 0)["timing"]["quantize"] = json!({ "start": -7, "len": 1 });
    let opened = open_project_with_track_edit("n13-len-1", &edit);
    assert!(opened.is_ok(), "開ける: {opened:?}");
    let opened = opened.unwrap();
    let analysis = opened.project.document.tracks()[0].analysis.clone();
    assert_eq!(
        analysis.expect("解析結果がある").phrases[0].notes()[0]
            .timing
            .quantize,
        Some(output_span(-7, 1))
    );
}

/// 版 0 (タイミングの記録を持つ) と現在の版 1 (版 0 と同じ) を保存し、`project.json` と `history.bin` の版 0 の記録の項目を
/// `edit` で書き換えて開いた結果 (`project.json` を書き換えた結果、`history.bin` を書き換えた結果)。
fn open_record_edit(
    edit: &dyn Fn(&mut Value),
) -> (Result<OpenedProject, OpenError>, OpenedProject) {
    let document = quantized_document(2, BeatResolution::Eighth);
    let history = HistoryData {
        versions: vec![document.clone(), document.clone()],
        current: 1,
    };
    let data = project_with(document);

    let (_tmp, dir) = save_to_new_dir("n13-record-project", &data, &history);
    edit_json(&dir, "project.json", |project| {
        edit(&mut project["document"]["auto_pitch"]["keys"][0])
    });
    let project = open(&dir);

    let (_tmp, dir) = save_to_new_dir("n13-record-history", &data, &history);
    edit_history_json_v10(&dir, |json| {
        edit(&mut json["versions"][0]["auto_pitch"]["keys"][0])
    });
    (project, open_ok(&dir))
}

#[test]
fn n13_broken_timing_records_are_reported_as_corrupt() {
    let first =
        json!({ "start": null, "bpm": 120.0, "bar_start": 0.0, "on_detected_beats": false });
    let second = json!({ "start": 2.0, "bpm": 90.0, "bar_start": 2.0, "on_detected_beats": false });
    let with = |key: &str, value: Value| {
        let mut section = first.clone();
        section[key] = value;
        section
    };
    let without = |section: &Value, key: &str| {
        let mut section = section.clone();
        assert!(section.as_object_mut().unwrap().remove(key).is_some());
        section
    };
    let record = |sections: Value, resolution: Value| json!({ "sections": sections, "resolution": resolution });
    let eighth = json!("eighth");
    let bad = [
        ("数", json!(1)),
        ("配列", json!([[first.clone()], "eighth"])),
        ("sections がない", json!({ "resolution": "eighth" })),
        ("resolution がない", json!({ "sections": [first.clone()] })),
        ("区切り 0 個", record(json!([]), eighth.clone())),
        ("区切りが null", record(Value::Null, eighth.clone())),
        (
            "区切りが配列の配列",
            record(json!([[null, 120.0, 0.0, false]]), eighth.clone()),
        ),
        (
            "最初の区切りに始まりがある",
            record(json!([second.clone()]), eighth.clone()),
        ),
        (
            "2 つ目に始まりがない",
            record(json!([first.clone(), first.clone()]), eighth.clone()),
        ),
        (
            "始まりが増える順でない",
            record(
                json!([first.clone(), second.clone(), second.clone()]),
                eighth.clone(),
            ),
        ),
        (
            "BPM が 0",
            record(json!([with("bpm", json!(0.0))]), eighth.clone()),
        ),
        (
            "BPM が負",
            record(json!([with("bpm", json!(-120.0))]), eighth.clone()),
        ),
        (
            "BPM が null",
            record(json!([with("bpm", Value::Null)]), eighth.clone()),
        ),
        (
            "start がない",
            record(json!([without(&first, "start")]), eighth.clone()),
        ),
        (
            "bpm がない",
            record(json!([without(&first, "bpm")]), eighth.clone()),
        ),
        (
            "bar_start がない",
            record(json!([without(&first, "bar_start")]), eighth.clone()),
        ),
        (
            "on_detected_beats がない",
            record(
                json!([without(&first, "on_detected_beats")]),
                eighth.clone(),
            ),
        ),
        (
            "細かさが auto",
            record(json!([first.clone()]), json!("auto")),
        ),
        (
            "知らない細かさ",
            record(json!([first.clone()]), json!("half")),
        ),
        (
            "細かさの大文字",
            record(json!([first.clone()]), json!("Eighth")),
        ),
        ("細かさが数", record(json!([first.clone()]), json!(8))),
        ("細かさが null", record(json!([first.clone()]), Value::Null)),
    ];
    for (label, value) in bad {
        let (project, history) = open_record_edit(&|entry| entry["timing"] = value.clone());
        assert_eq!(project.err(), Some(OpenError::CannotOpen), "{label}");
        assert_eq!(history.history, None, "{label}: {HISTORY_CORRUPT}");
    }
    let (project, history) = open_record_edit(&|entry| {
        assert!(entry.as_object_mut().unwrap().remove("timing").is_some());
    });
    assert_eq!(project.err(), Some(OpenError::CannotOpen), "timing がない");
    assert_eq!(history.history, None, "timing がない: {HISTORY_CORRUPT}");
}

#[test]
fn n13_a_timing_record_with_the_on_detected_beats_mark_is_read_without_the_mark() {
    let value = json!({
        "sections": [{ "start": null, "bpm": 120.0, "bar_start": 0.0, "on_detected_beats": true }],
        "resolution": "eighth"
    });
    let (project, _) = open_record_edit(&|entry| entry["timing"] = value.clone());
    let record = project
        .expect("開ける")
        .project
        .document
        .auto_pitch()
        .and_then(|record| record.tracks.get(&TrackId(1)).cloned())
        .and_then(|correction| correction.timing);
    assert_eq!(
        record,
        Some(TimingRecord::new(
            sections(vec![section(None, 120.0, 0.0, false)]),
            BeatResolution::Eighth
        ))
    );
}

/// 音符 1 (元音源 4800〜9600) と音符 2 (14400〜19200) が有声の、48000 フレームの解析のフレームの値。
fn two_note_frames() -> AnalysisFrames {
    let voiced = |frame: usize| (10..20).contains(&frame) || (30..40).contains(&frame);
    let class: Vec<FrameClass> = (0..100)
        .map(|frame| {
            if voiced(frame) {
                FrameClass::Voiced
            } else {
                FrameClass::Silence
            }
        })
        .collect();
    let f0: Vec<Option<Cents>> = (0..100)
        .map(|frame| voiced(frame).then_some(Cents(6000.0)))
        .collect();
    let probability = (0..100).map(|frame| if voiced(frame) { 1.0 } else { 0.0 });
    let loudness = (0..100).map(|frame| if voiced(frame) { -10.0 } else { -80.0 });
    AnalysisFrames::new(
        48000,
        480,
        1,
        f0,
        vec![None; 100],
        probability.collect(),
        loudness.collect(),
        class,
    )
    .expect("解析のフレーム")
}

#[test]
fn n13_overlapping_and_out_of_limit_quantizes_are_read_and_placed_within_the_limits() {
    let plain = Note {
        timing: TimingLayers {
            manual: None,
            ..note2().timing
        },
        ..note2()
    };
    // 音符 1 は音符 2 と重なって曲の終わりを超え、音符 2 は曲の始まりより前にある
    let analysis = analysis_of(
        vec![
            phrase_of(vec![quantized_note(note1(), output_span(30000, 40000))]),
            phrase_of(vec![quantized_note(plain, output_span(-100_000, 1))]),
        ],
        3,
    );
    let document = doc_with_analysis(Some(analysis));
    let history = single_version_history(&document);
    let data = project_with(document);
    let (_tmp, dir) = save_to_new_dir("n13-limits", &data, &history);

    let opened = open_ok(&dir);

    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
    let read = opened.project.document.tracks()[0].analysis.clone();
    let frames = two_note_frames();
    let map = resolve_time_map(&TimeMapInput {
        phrases: &read.expect("解析結果がある").phrases,
        frames: Some(&frames),
        source_len: FrameCount(48000),
        sample_rate: 48000,
        params: &TimeMapParams::default(),
    });
    let placed: Vec<(i64, i64)> = map
        .notes()
        .iter()
        .map(|note| {
            let start = note.span.start.0;
            (start, start + note.span.len.0 as i64)
        })
        .collect();
    assert_eq!(placed.len(), 2);
    assert!(placed[0].0 >= 0 && placed[0].0 < placed[0].1, "{placed:?}");
    assert!(placed[0].1 <= placed[1].0, "重ならない: {placed:?}");
    assert!(
        placed[1].0 < placed[1].1 && placed[1].1 <= 48000,
        "{placed:?}"
    );
    assert_ne!(placed, [(4800, 9600), (14400, 19200)], "自動の値が効く");
}

#[test]
fn n13_a_quantize_in_a_file_older_than_version_9_is_corrupt() {
    let document = doc_with_analysis(Some(two_phrase_analysis()));
    let history = HistoryData {
        versions: vec![document.clone(), document.clone()],
        current: 1,
    };
    let data = project_with(document);
    let quantize = |track: &mut Value| {
        track["analysis"]["phrases"][0]["notes"][0]["timing"]["quantize"] =
            json!({ "start": 4800, "len": 4800 });
    };

    let (_tmp, dir) = save_to_new_dir("n13-old-project", &data, &history);
    downgrade_to_v8(&dir);
    edit_json(&dir, "project.json", |project| {
        quantize(&mut project["document"]["tracks"][0])
    });
    assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen));

    let (_tmp, dir) = save_to_new_dir("n13-old-history", &data, &history);
    downgrade_to_v8(&dir);
    let mut written = read_history_json(&dir);
    for phrase in written["phrases"]
        .as_object_mut()
        .expect("phrases")
        .values_mut()
    {
        if phrase["notes"][0]["id"] == json!(1) {
            phrase["notes"][0]["timing"]["quantize"] = json!({ "start": 4800, "len": 4800 });
        }
    }
    write_history(&dir, 8, &written);
    let opened = open_ok(&dir);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, None, "{HISTORY_CORRUPT}");
}

/// 読む側が不正とする長さ 0 の範囲は書かない。 解析値・自動の値・手の値のどれでも同じ。 長さ 1 は書ける (対照)。
#[test]
fn n13_a_span_of_length_0_is_not_written() {
    type SpanOfNote = fn(&mut TimingLayers, OutputSpan);
    let layers: [(&str, SpanOfNote); 3] = [
        ("base", |timing, span| timing.base = span),
        ("quantize", |timing, span| timing.quantize = Some(span)),
        ("manual", |timing, span| timing.manual = Some(span)),
    ];
    for (layer, set) in layers {
        for (len, writable) in [(0, false), (1, true)] {
            let label = format!("{layer} の長さ {len}");
            let mut note = note1();
            set(&mut note.timing, output_span(4800, len));
            let document = doc_with_analysis(Some(analysis_of(
                vec![phrase_of(vec![note]), phrase_of(vec![note2()])],
                3,
            )));
            let history = single_version_history(&document);
            let data = project_with(document);

            assert_eq!(
                crate::project_format::encode_project(&data, 10).is_some(),
                writable,
                "encode_project: {label}"
            );
            assert_eq!(
                crate::project_format::encode_history(&history, 10).is_some(),
                writable,
                "encode_history: {label}"
            );
            let tmp = TempDir::new("zero-length-span");
            let dir = tmp.path().join("song.voxproj");
            let result = write_project(&dir, &data, &history, &RealFileOps, 10);
            if writable {
                assert_eq!(result, Ok(()), "write_project: {label}");
            } else {
                assert_eq!(
                    result,
                    Err(SaveError::WriteFailed),
                    "write_project: {label}"
                );
                assert!(!dir.exists(), "write_project (何も作らない): {label}");
            }
        }
    }
}

// ---- f135: 歌い出しを試した結果 (`vocal_alignments`) ----

mod vocal_alignment {
    use vox_model::{AlignmentOutcome, VocalAlignment};

    use super::*;

    /// 版 10 で、`vocal_alignments` だけを `results` にしたプロジェクトを `dir` に保存する。
    fn write_results(dir: &Path, results: Vec<VocalAlignment>) -> Result<(), SaveError> {
        let data = ProjectData {
            vocal_alignments: results,
            ..project_with(doc(0.0))
        };
        write_project(dir, &data, &history_of(&[0.0], 0), &RealFileOps, 10)
    }

    fn result(track: u64, outcome: AlignmentOutcome) -> VocalAlignment {
        VocalAlignment {
            track: TrackId(track),
            source: SourceHash([0xaa; 32]),
            karaoke: TrackId(9),
            karaoke_source: SourceHash([0xbb; 32]),
            original: Seconds(0.5),
            outcome,
        }
    }

    fn found(best: f64, others: &[f64]) -> AlignmentOutcome {
        AlignmentOutcome::Found {
            best: Seconds(best),
            others: others.iter().copied().map(Seconds).collect(),
        }
    }

    /// 手で書いた JSON の 1 件。
    fn entry() -> Value {
        json!({
            "track": 1,
            "source": HASH_AA,
            "karaoke": 2,
            "karaoke_source": HASH_BB,
            "original": 0.5,
            "found": { "best": -0.25, "others": [0.1] }
        })
    }

    /// 保存済みのプロジェクトの `vocal_alignments` を `value` に書き換えて開く。
    fn open_with(value: Value) -> Result<OpenedProject, OpenError> {
        let (_tmp, dir) = saved("alignment-edit", &[0.0], 0);
        edit_json(&dir, "project.json", |project| {
            project["schema_version"] = json!(10);
            project["vocal_alignments"] = value;
        });
        open(&dir)
    }

    fn assert_rejected(label: &str, value: Value) {
        assert_eq!(
            open_with(value).err(),
            Some(OpenError::CannotOpen),
            "{label}"
        );
    }

    #[test]
    fn results_of_every_shape_are_the_same_after_writing_and_reading() {
        let tmp = TempDir::new("alignment-roundtrip");
        let dir = tmp.path().join("a.voxproj");
        let results = vec![
            result(1, AlignmentOutcome::NotFound),
            result(2, found(-0.25, &[])),
            result(3, found(0.125, &[-0.1])),
            result(4, found(0.0, &[0.2, -0.3])),
        ];

        assert_eq!(write_results(&dir, results.clone()), Ok(()));

        assert_eq!(open_ok(&dir).project.vocal_alignments, results);
    }

    #[test]
    fn project_json_writes_each_result_with_the_documented_keys() {
        let tmp = TempDir::new("alignment-shape");
        let dir = tmp.path().join("a.voxproj");
        let results = vec![
            result(1, AlignmentOutcome::NotFound),
            result(2, found(-0.25, &[0.1, 0.2])),
        ];

        assert_eq!(write_results(&dir, results), Ok(()));

        assert_eq!(
            read_json(&dir, "project.json")["vocal_alignments"],
            json!([
                {
                    "track": 1,
                    "source": HASH_AA,
                    "karaoke": 9,
                    "karaoke_source": HASH_BB,
                    "original": 0.5,
                    "found": null
                },
                {
                    "track": 2,
                    "source": HASH_AA,
                    "karaoke": 9,
                    "karaoke_source": HASH_BB,
                    "original": 0.5,
                    "found": { "best": -0.25, "others": [0.1, 0.2] }
                }
            ])
        );
    }

    #[test]
    fn seconds_of_a_result_are_restored_bit_for_bit() {
        let tmp = TempDir::new("alignment-bits");
        let dir = tmp.path().join("a.voxproj");
        let mut written = result(1, found(1.0 / 3.0, &[5e-324, -1e-300]));
        written.original = Seconds(0.1 + 0.2);

        assert_eq!(write_results(&dir, vec![written]), Ok(()));

        let read = open_ok(&dir).project.vocal_alignments;
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].original.0.to_bits(), (0.1_f64 + 0.2).to_bits());
        let AlignmentOutcome::Found { best, others } = &read[0].outcome else {
            panic!("合う位置がある: {:?}", read[0].outcome);
        };
        assert_eq!(best.0.to_bits(), (1.0_f64 / 3.0).to_bits());
        let others: Vec<u64> = others.iter().map(|seconds| seconds.0.to_bits()).collect();
        assert_eq!(others, vec![5e-324_f64.to_bits(), (-1e-300_f64).to_bits()]);
    }

    #[test]
    fn results_of_a_version_8_project_are_read_as_they_are() {
        let tmp = TempDir::new("alignment-v8");
        let dir = tmp.path().join("a.voxproj");
        let results = vec![
            result(1, found(-0.25, &[0.1])),
            result(2, AlignmentOutcome::NotFound),
        ];
        assert_eq!(write_results(&dir, results.clone()), Ok(()));
        downgrade_to_v8(&dir);
        // 前提: 版 8 のファイルで、`vocal_alignments` に中身がある
        let project = read_json(&dir, "project.json");
        assert_eq!(project["schema_version"], json!(8));
        assert_eq!(
            project["vocal_alignments"].as_array().map(Vec::len),
            Some(2)
        );

        let opened = open_ok(&dir);

        assert_eq!(opened.project.vocal_alignments, results);
    }

    #[test]
    fn an_empty_array_reads_as_no_results() {
        let results = open_with(json!([])).map(|opened| opened.project.vocal_alignments);
        assert_eq!(results, Ok(Vec::new()));
    }

    #[test]
    fn the_same_track_with_another_source_is_a_different_pair() {
        let mut second = entry();
        second["source"] = json!(HASH_BB);
        let count =
            open_with(json!([entry(), second])).map(|opened| opened.project.vocal_alignments.len());
        assert_eq!(count, Ok(2));
    }

    #[test]
    fn a_result_with_a_missing_key_cannot_be_opened() {
        for key in [
            "track",
            "source",
            "karaoke",
            "karaoke_source",
            "original",
            "found",
        ] {
            let mut value = entry();
            assert!(value.as_object_mut().unwrap().remove(key).is_some());
            assert_rejected(key, json!([value]));
        }
        for key in ["best", "others"] {
            let mut value = entry();
            assert!(
                value["found"]
                    .as_object_mut()
                    .unwrap()
                    .remove(key)
                    .is_some()
            );
            assert_rejected(key, json!([value]));
        }
    }

    #[test]
    fn an_invalid_result_cannot_be_opened() {
        let edited = |key: &str, to: Value| {
            let mut value = entry();
            value[key] = to;
            json!([value])
        };
        assert_rejected("配列でない", json!({}));
        assert_rejected("要素が数", json!([1]));
        assert_rejected(
            "要素が位置で並べた配列",
            json!([[1, HASH_AA, 2, HASH_BB, 0.5, null]]),
        );
        assert_rejected(
            "found が位置で並べた配列",
            edited("found", json!([-0.25, []])),
        );
        assert_rejected("track が 0", edited("track", json!(0)));
        assert_rejected("karaoke が 0", edited("karaoke", json!(0)));
        assert_rejected("track が負", edited("track", json!(-1)));
        assert_rejected("track が小数", edited("track", json!(1.0)));
        // 有限でない秒は、JSON では `null` としてしか書けない
        assert_rejected("original が null", edited("original", Value::Null));
        assert_rejected(
            "best が null",
            edited("found", json!({ "best": null, "others": [] })),
        );
        assert_rejected(
            "others の要素が null",
            edited("found", json!({ "best": 0.0, "others": [null] })),
        );
        assert_rejected(
            "others が 3 つ",
            edited("found", json!({ "best": 0.0, "others": [0.1, 0.2, 0.3] })),
        );
        for key in ["source", "karaoke_source"] {
            assert_rejected("ハッシュが 63 桁", edited(key, json!("a".repeat(63))));
            assert_rejected("ハッシュが大文字", edited(key, json!("A".repeat(64))));
        }
        assert_rejected("同じ組が 2 つ", json!([entry(), entry()]));
    }

    /// 読めないプロジェクトになる値は、書かずに保存の失敗にする。
    #[test]
    fn a_result_that_could_not_be_read_back_is_not_saved() {
        let mut not_finite = result(1, AlignmentOutcome::NotFound);
        not_finite.original = Seconds(f64::NAN);
        let cases = [
            ("original が非有限", not_finite),
            ("best が非有限", result(1, found(f64::INFINITY, &[]))),
            ("others が非有限", result(1, found(0.0, &[f64::NAN]))),
            ("others が 3 つ", result(1, found(0.0, &[0.1, 0.2, 0.3]))),
        ];
        for (label, invalid) in cases {
            let tmp = TempDir::new("alignment-unwritable");
            let dir = tmp.path().join("a.voxproj");
            assert_eq!(
                write_results(&dir, vec![invalid]),
                Err(SaveError::WriteFailed),
                "{label}"
            );
        }
    }
}

// ---- f222: 分離した音源の印と保存形式の版 10 ----
// 期待値は feature doc (f222) の検証項目 T9・T10 と、design doc の `### 契約: 分離した音源の印と保存形式の版 10`。

/// 分離元が `bb`×32、モデルの一覧にない識別子の印。
fn mark() -> GeneratedFrom {
    GeneratedFrom {
        from: SourceHash([0xbb; 32]),
        model: "unknown-model-v99".to_string(),
    }
}

/// 印のある `aa` (オリジナルボーカル) と印のない `bb` (カラオケ音源) のプロジェクトと履歴。
fn marked_project() -> (ProjectData, HistoryData) {
    let vocal = Track {
        role: TrackRole::OriginalVocal,
        ..track(1, 0xaa, "vocal", 0.0)
    };
    let karaoke = Track {
        role: TrackRole::Karaoke,
        ..track(2, 0xbb, "karaoke", 0.0)
    };
    let document = Document::from_parts(vec![Arc::new(vocal), Arc::new(karaoke)], TrackId(3));
    let history = single_version_history(&document);
    let data = ProjectData {
        sources: vec![
            Source {
                generated: Some(mark()),
                ..source_aa()
            },
            source_bb(),
        ],
        ..project_with(document)
    };
    (data, history)
}

/// `marked_project` を版 10 で保存したフォルダ。
fn saved_marked(label: &str) -> (TempDir, PathBuf) {
    let (data, history) = marked_project();
    let tmp = TempDir::new(label);
    let dir = tmp.path().join("song.voxproj");
    assert_eq!(
        write_project(&dir, &data, &history, &RealFileOps, 10),
        Ok(())
    );
    (tmp, dir)
}

#[test]
fn the_writer_refuses_a_generated_mark_the_reader_would_reject() {
    // 境界: モデルの識別子は空 (0 文字) なら書けず、1 文字なら書ける
    for (model, writable) in [("", false), ("x", true)] {
        let (mut data, history) = marked_project();
        data.sources[0].generated = Some(GeneratedFrom {
            from: SourceHash([0xbb; 32]),
            model: model.to_string(),
        });
        assert_eq!(
            crate::project_format::encode_project(&data, 10).is_some(),
            writable,
            "encode_project: {model:?}"
        );
        let tmp = TempDir::new("writer-generated");
        let dir = tmp.path().join("song.voxproj");
        let expected = if writable {
            Ok(())
        } else {
            Err(SaveError::WriteFailed)
        };
        assert_eq!(
            write_project(&dir, &data, &history, &RealFileOps, 10),
            expected,
            "write_project: {model:?}"
        );
    }
}

/// 版 11 以下の本当の形にする (`document` と `versions[]` から `transpose_semitones` の鍵を除く)。 版の番号は変えない。
fn remove_transpose_keys(dir: &Path) {
    edit_json(dir, "project.json", |project| {
        remove_key(project, "/document", "transpose_semitones")
    });
    let header = history_header(dir);
    let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let mut history = read_history_json(dir);
    for item in history["versions"].as_array_mut().expect("versions は配列") {
        remove_key(item, "", "transpose_semitones");
    }
    write_history(dir, version, &history);
}

/// 版 10 のフォルダを版 9 の本当の形にする (`sources[]` から `generated` の鍵、ドキュメントの版から
/// `transpose_semitones` の鍵を除き、版の番号を 9 にする)。
fn downgrade_to_v9(dir: &Path) {
    remove_transpose_keys(dir);
    edit_json(dir, "project.json", |project| {
        project["schema_version"] = json!(9);
        for source in project["sources"].as_array_mut().expect("sources は配列") {
            assert!(
                source
                    .as_object_mut()
                    .expect("項目はオブジェクト")
                    .remove("generated")
                    .is_some()
            );
        }
    });
    set_history_header_version(dir, 9);
}

#[test]
fn v10_the_v9_to_v10_migrations_add_a_null_generated_to_each_source() {
    let input = json!({
        "sources": [{ "hash": "a" }, { "hash": "b", "generated": 5 }],
        "document": { "tracks": [{ "mute": false }] }
    });
    assert_eq!(
        migrate_project_v9_to_v10(input),
        json!({
            "sources": [
                { "hash": "a", "generated": null },
                { "hash": "b", "generated": null }
            ],
            "document": { "tracks": [{ "mute": false }] }
        })
    );
    for other in [json!(7), json!({ "sources": 5 }), json!({ "sources": [7] })] {
        assert_eq!(migrate_project_v9_to_v10(other.clone()), other);
    }
    let history = json!({
        "phrases": {},
        "tracks": { "h": { "mute": false } },
        "versions": [],
        "current": 0
    });
    assert_eq!(migrate_history_v9_to_v10(history.clone()), history);
}

#[test]
fn v10_a_generated_mark_and_the_roles_round_trip() {
    let (data, history) = marked_project();
    let (_tmp, dir) = saved_marked("v10-round-trip");

    let written = read_json(&dir, "project.json");
    assert_eq!(
        written["sources"][0]["generated"],
        json!({ "from": HASH_BB, "model": "unknown-model-v99" })
    );
    assert_eq!(written["sources"][1]["generated"], Value::Null);

    let opened = open_ok(&dir);
    assert_eq!(opened.project.sources, data.sources);
    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
}

#[test]
fn v10_a_broken_generated_mark_cannot_be_opened() {
    let assert_rejected = |label: &str, edit: &dyn Fn(&mut serde_json::Map<String, Value>)| {
        let (_tmp, dir) = saved_marked("v10-broken");
        edit_json(&dir, "project.json", |project| {
            edit(
                project["sources"][0]
                    .as_object_mut()
                    .expect("項目はオブジェクト"),
            );
        });
        assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
    };
    assert_rejected("鍵がない", &|source| {
        source.remove("generated");
    });
    let values = [
        ("数", json!(5)),
        ("文字列", json!("x")),
        ("空の配列", json!([])),
        ("値を位置で並べた配列", json!([HASH_BB, "m"])),
        ("空のオブジェクト", json!({})),
        ("from がない", json!({ "model": "m" })),
        ("model がない", json!({ "from": HASH_BB })),
        ("model が数", json!({ "from": HASH_BB, "model": 1 })),
        ("model が空", json!({ "from": HASH_BB, "model": "" })),
        (
            "from が 63 桁",
            json!({ "from": "b".repeat(63), "model": "m" }),
        ),
        (
            "from が 65 桁",
            json!({ "from": "b".repeat(65), "model": "m" }),
        ),
        (
            "from が大文字",
            json!({ "from": "B".repeat(64), "model": "m" }),
        ),
        (
            "from に 16 進でない字",
            json!({ "from": format!("g{}", "b".repeat(63)), "model": "m" }),
        ),
    ];
    for (label, value) in values {
        assert_rejected(label, &|source| {
            source.insert("generated".to_string(), value.clone());
        });
    }
}

#[test]
fn v10_unknown_keys_in_a_mark_and_a_one_letter_model_are_opened() {
    let cases = [
        (
            "知らない鍵",
            json!({ "from": HASH_BB, "model": "unknown-model-v99", "extra": 1 }),
            "unknown-model-v99",
        ),
        (
            "model が 1 文字",
            json!({ "from": HASH_BB, "model": "x" }),
            "x",
        ),
    ];
    for (label, value, model) in cases {
        let (_tmp, dir) = saved_marked("v10-accepted");
        edit_json(&dir, "project.json", |project| {
            project["sources"][0]["generated"] = value;
        });
        let opened = open(&dir);
        assert!(opened.is_ok(), "{label}: {opened:?}");
        assert_eq!(
            opened.unwrap().project.sources[0].generated,
            Some(GeneratedFrom {
                from: SourceHash([0xbb; 32]),
                model: model.to_string(),
            }),
            "{label}"
        );
    }
}

#[test]
fn v10_a_version_9_project_opens_with_its_track_settings_and_history() {
    let original = |id: u64, source: u8, role: TrackRole, volume_db: f64, offset: i64| {
        Arc::new(Track {
            role,
            mute: false,
            offset: FrameOffset(offset),
            ..track(id, source, "original", volume_db)
        })
    };
    let version_of = |mix_volume_db: f64| {
        Document::from_parts(
            vec![
                original(1, 0xaa, TrackRole::OriginalMix, mix_volume_db, 1200),
                original(2, 0xbb, TrackRole::OriginalVocal, -6.0, -2400),
            ],
            TrackId(3),
        )
    };
    let history = HistoryData {
        versions: vec![version_of(0.0), version_of(-3.5)],
        current: 1,
    };
    let data = ProjectData {
        sources: vec![source_aa(), source_bb()],
        ..project_with(history.versions[1].clone())
    };
    let tmp = TempDir::new("v10-from-v9");
    let dir = tmp.path().join("song.voxproj");
    assert_eq!(
        write_project(&dir, &data, &history, &RealFileOps, 10),
        Ok(())
    );
    downgrade_to_v9(&dir);
    // 前提: 版 9 のファイルで、`generated` の鍵がない
    let project = read_json(&dir, "project.json");
    assert_eq!(project["schema_version"], json!(9));
    assert!(project["sources"][0].get("generated").is_none());
    assert!(project["sources"][1].get("generated").is_none());
    assert_eq!(history_header(&dir)[8..], [0x09, 0x00, 0x00, 0x00]);

    let opened = open_ok(&dir);

    // 版 13 の移行で、開始位置が 0 でないオリジナルのトラックに手の印が付く
    let marked = |document: &Document| {
        let tracks = document
            .tracks()
            .iter()
            .map(|track| {
                Arc::new(Track {
                    offset_by_hand: true,
                    ..(**track).clone()
                })
            })
            .collect();
        Document::from_parts(tracks, document.next_track_id())
    };
    let expected_history = HistoryData {
        versions: history.versions.iter().map(marked).collect(),
        current: 1,
    };
    let expected = ProjectData {
        document: expected_history.versions[1].clone(),
        ..data.clone()
    };
    assert_eq!(opened.project, expected);
    assert_eq!(opened.history, Some(expected_history));

    let resaved = tmp.path().join("resaved.voxproj");
    let current = Migrations::default().current_version();
    assert_eq!(
        write_project(&resaved, &opened.project, &history, &RealFileOps, current),
        Ok(())
    );
    let written = read_json(&resaved, "project.json");
    assert_eq!(written["schema_version"], json!(14));
    assert_eq!(written["sources"][0]["generated"], Value::Null);
    assert_eq!(history_header(&resaved)[8..], [0x0E, 0x00, 0x00, 0x00]);
}

// ---- f228: お手本の解析結果と保存形式の版 11 ----
// 期待値は feature doc (f228) の検証項目 T10・T11 と、design doc の `### 契約: 保存形式の版 11`。

/// 役割 `role` のトラック 1 つ (識別子 1) のドキュメント。
fn role_document(role: TrackRole, analysis: Option<VocalAnalysis>) -> Document {
    Document::from_parts(
        vec![Arc::new(Track {
            role,
            ..cover_with(1, "vocal", analysis)
        })],
        TrackId(2),
    )
}

/// 版 0 だけが解析結果を持ち、現在の版 1 は持たない履歴。
fn analysis_only_in_an_older_version(role: TrackRole) -> HistoryData {
    HistoryData {
        versions: vec![
            role_document(role, Some(checked_analysis())),
            role_document(role, None),
        ],
        current: 1,
    }
}

#[test]
fn t10_an_original_vocal_analysis_is_valid_from_version_11() {
    // (ファイルの版, 役割, 解析結果が有効か)
    let cases = [
        (10, TrackRole::OriginalVocal, false),
        (11, TrackRole::OriginalVocal, true),
        (11, TrackRole::Karaoke, false),
        (11, TrackRole::OriginalMix, false),
        (11, TrackRole::OriginalKaraoke, false),
        (10, TrackRole::CoverVocal, true),
        (11, TrackRole::CoverVocal, true),
    ];
    for (version, role, valid) in cases {
        let label = format!("版 {version}、{role:?}");

        // 現在の版が持つ: `project.json` の検査
        let document = role_document(role, Some(checked_analysis()));
        let (_tmp, dir) = save_at_version(
            "t10-project",
            version,
            &project_with(document.clone()),
            &single_version_history(&document),
        );
        let result = open(&dir);
        if valid {
            assert!(result.is_ok(), "{label}: {result:?}");
            assert_eq!(
                analysis_of_first_track(&result.unwrap().project.document),
                checked_analysis(),
                "{label}"
            );
        } else {
            assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
        }

        // 現在でない版だけが持つ: `history.bin` の検査
        let history = analysis_only_in_an_older_version(role);
        let (_tmp, dir) = save_at_version(
            "t10-history",
            version,
            &project_with(history.versions[1].clone()),
            &history,
        );
        let opened = open(&dir);
        assert!(opened.is_ok(), "{label}: {opened:?}");
        assert_eq!(
            opened.unwrap().history,
            valid.then_some(history),
            "{label}: {HISTORY_CORRUPT}"
        );
    }

    // 版 15 は、役割によらず新しい版
    for role in [
        TrackRole::Karaoke,
        TrackRole::OriginalVocal,
        TrackRole::CoverVocal,
    ] {
        let document = role_document(role, Some(checked_analysis()));
        let (_tmp, dir) = save_at_version(
            "t10-newer",
            15,
            &project_with(document.clone()),
            &single_version_history(&document),
        );
        assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion), "{role:?}");
    }
}

#[test]
fn t10_version_10_files_open_unchanged() {
    let version_of = |volume_db: f64| {
        let of_role = |id: u64, source: u8, role: TrackRole| {
            Arc::new(Track {
                role,
                ..track(id, source, "t", volume_db)
            })
        };
        Document::from_parts(
            vec![
                of_role(1, 0xbb, TrackRole::Karaoke),
                of_role(2, 0xbb, TrackRole::OriginalMix),
                of_role(3, 0xaa, TrackRole::OriginalVocal),
                of_role(4, 0xbb, TrackRole::OriginalKaraoke),
                Arc::new(Track {
                    volume_db,
                    ..cover_with(5, "cover", Some(checked_analysis()))
                }),
            ],
            TrackId(6),
        )
    };
    let history = HistoryData {
        versions: vec![version_of(0.0), version_of(-3.5)],
        current: 1,
    };
    let data = ProjectData {
        sources: vec![
            source_aa(),
            Source {
                generated: Some(mark()),
                ..source_bb()
            },
        ],
        ..project_with(history.versions[1].clone())
    };
    let (_tmp, dir) = save_at_version("t10-v10", 10, &data, &history);
    remove_transpose_keys(&dir);
    // 前提: 版 10 のファイル
    assert_eq!(read_json(&dir, "project.json")["schema_version"], json!(10));
    assert_eq!(history_header(&dir)[8..], [0x0A, 0x00, 0x00, 0x00]);

    let opened = open_ok(&dir);

    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
}

#[test]
fn t11_edited_reference_notes_round_trip() {
    let note = |id: u64, src_start: u64| {
        let mut note = note1();
        note.id = NoteId(id);
        note.src = SourceRange {
            start: SourceFrame(src_start),
            end: SourceFrame(src_start + 4800),
        };
        note
    };
    let mut raised = note(1, 4800);
    raised.center.manual = Some(Cents(6100.0));
    let mut muted = note(2, 14400);
    muted.muted = true;
    let notes = vec![raised, muted, note(3, 24000)];
    let document = role_document(
        TrackRole::OriginalVocal,
        Some(analysis_of(vec![phrase_of(notes.clone())], 4)),
    );
    let (_tmp, dir) = save_at_version(
        "t11",
        11,
        &project_with(document.clone()),
        &single_version_history(&document),
    );

    let result = open(&dir);

    assert!(result.is_ok(), "{result:?}");
    let opened = result.unwrap();
    let history = opened.history.expect("編集履歴を読める");
    for read in [&opened.project.document, &history.versions[0]] {
        let read = notes_of(read);
        assert_eq!(read, notes);
        assert_eq!(read[0].center.manual, Some(Cents(6100.0)));
        assert!(read[1].muted);
        assert_eq!(
            read.iter().map(Note::has_manual_edit).collect::<Vec<_>>(),
            vec![true, true, false]
        );
    }
}

/// オリジナルボーカルに土台の解析結果を持たせた版 11 の `project.json` を、`edit` で書き換えて開く。
fn open_reference_project_with_track_edit(
    edit: &dyn Fn(&mut Value),
) -> Result<OpenedProject, OpenError> {
    let document = role_document(TrackRole::OriginalVocal, Some(checked_analysis()));
    let (_tmp, dir) = save_at_version(
        "t10-invalid-project",
        11,
        &project_with(document.clone()),
        &single_version_history(&document),
    );
    edit_json(&dir, "project.json", |project| {
        edit(&mut project["document"]["tracks"][0])
    });
    open(&dir)
}

/// 版 11 の `history.bin` の版 0 (現在の版でない) のオリジナルボーカルを、`edit` で書き換えて開く。
/// 書き換えの形は `open_history_with_track_edit` と同じ。
fn open_reference_history_with_track_edit(
    edit: &dyn Fn(&mut Value),
) -> Result<OpenedProject, OpenError> {
    let history = analysis_only_in_an_older_version(TrackRole::OriginalVocal);
    let (_tmp, dir) = save_at_version(
        "t10-invalid-history",
        11,
        &project_with(history.versions[1].clone()),
        &history,
    );
    edit_older_history_track(&dir, 11, edit);
    open(&dir)
}

#[test]
fn t10_invalid_analysis_values_of_an_original_vocal_cannot_be_opened() {
    // 対照: 書き換えない土台は開け、履歴も読める
    let control = open_reference_project_with_track_edit(&|_| {});
    assert!(control.is_ok(), "{control:?}");
    let control = open_reference_history_with_track_edit(&|_| {});
    assert!(
        control
            .as_ref()
            .is_ok_and(|opened| opened.history.is_some()),
        "{control:?}"
    );

    let cases: Vec<_> = invalid_analysis_cases()
        .into_iter()
        .filter(|(label, _)| label != NO_ANALYSIS_ROLE_CASE)
        .collect();
    assert_eq!(cases.len(), 38 + 4 + 4 * 5);
    for (label, edit) in &cases {
        let result = open_reference_project_with_track_edit(edit.as_ref());
        assert_eq!(result.err(), Some(OpenError::CannotOpen), "{label}");
        let result = open_reference_history_with_track_edit(edit.as_ref());
        assert!(result.is_ok(), "{label}: {result:?}");
        assert_eq!(result.unwrap().history, None, "{label}: {HISTORY_CORRUPT}");
    }
}

// ---- f223: 中に置く音源を `sources\` にそろえる ----

/// `dir` に `name` で `bytes` を置き、その内容のハッシュを持つ写す音源にする。
fn source_file_at(dir: &Path, name: &str, bytes: &[u8]) -> SourceFile {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    SourceFile {
        hash: SourceHash(*blake3::hash(bytes).as_bytes()),
        path,
    }
}

fn wav_name_of(bytes: &[u8]) -> String {
    format!("{}.wav", blake3::hash(bytes).to_hex())
}

fn wav_tmp_name_of(bytes: &[u8]) -> String {
    format!("{}.wav.tmp", blake3::hash(bytes).to_hex())
}

const WAV_1: &[u8] = b"generated audio 1";
const WAV_2: &[u8] = b"generated audio 2";
const WAV_3: &[u8] = b"generated audio 3";

/// `file_names` と同じ。 フォルダがなければ `None`。
fn names_in(dir: &Path) -> Option<Vec<String>> {
    dir.is_dir().then(|| file_names(dir))
}

fn sorted_names(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

/// 解析のフレームの値 1 つ。 `analysis\` に書かせるためのもの。
fn one_frame() -> Arc<AnalysisFrames> {
    let frames = AnalysisFrames::new(
        48000,
        480,
        1,
        vec![None],
        vec![None],
        vec![0.0],
        vec![-20.0],
        vec![FrameClass::Unvoiced],
    );
    Arc::new(frames.unwrap())
}

/// 音量 `volume` の版 1 つを、`sources` と `analysis` を付けて版 1 で保存する。
fn save_with_files(
    dir: &Path,
    volume: f64,
    sources: &[SourceFile],
    analysis: &[Arc<AnalysisFrames>],
    fs: &dyn FileOps,
) -> Result<SavedSources, SaveError> {
    write_project_with_files(
        dir,
        &project_with(doc(volume)),
        &history_of(&[volume], 0),
        &ProjectFiles {
            analysis,
            pitch_marks: &[],
            sources,
        },
        fs,
        1,
    )
}

#[test]
fn f223_saving_copies_the_sources_and_reports_them_in_the_given_order() {
    let tmp = TempDir::new("f223-copy");
    let dir = tmp.path().join("song.voxproj");
    let outside = tmp.path().join("session");
    let first = source_file_at(&outside, "a.wav", WAV_2);
    let second = source_file_at(&outside, "b.wav", WAV_1);
    let sources = [first.clone(), second.clone()];

    let result = save_with_files(&dir, 1.0, &sources, &[], &RealFileOps);

    assert_eq!(
        result,
        Ok(SavedSources {
            copied: vec![first.hash, second.hash],
            unusable: vec![],
        })
    );
    assert_eq!(
        names_in(&dir.join("sources")),
        Some(sorted_names(vec![wav_name_of(WAV_1), wav_name_of(WAV_2)]))
    );
    assert_eq!(
        std::fs::read(dir.join("sources").join(wav_name_of(WAV_1))).ok(),
        Some(WAV_1.to_vec())
    );
    assert_eq!(
        std::fs::read(dir.join("sources").join(wav_name_of(WAV_2))).ok(),
        Some(WAV_2.to_vec())
    );
    assert!(dir.join("project.json").is_file());
}

#[test]
fn f223_the_sources_are_placed_before_the_analysis_files_and_the_project_files() {
    let tmp = TempDir::new("f223-order");
    let dir = tmp.path().join("song.voxproj");
    let source = source_file_at(&tmp.path().join("session"), "a.wav", WAV_1);
    let fs = FaultyFs::default();

    let result = save_with_files(&dir, 1.0, &[source], &[one_frame()], &fs);

    assert!(result.is_ok(), "{result:?}");
    let renamed: Vec<String> = fs
        .log()
        .into_iter()
        .filter(|(op, _)| *op == "rename")
        .map(|(_, name)| name)
        .collect();
    assert_eq!(renamed.len(), 4, "{renamed:?}");
    assert_eq!(renamed[0], wav_tmp_name_of(WAV_1));
    assert!(renamed[1].ends_with(".bin.tmp"), "{renamed:?}");
    assert_eq!(renamed[2..], ["history.bin.tmp", "project.json.tmp"]);
}

#[test]
fn f223_t5_a_source_read_from_the_destination_is_not_opened_or_reported() {
    let tmp = TempDir::new("f223-t5-inside");
    let dir = tmp.path().join("song.voxproj");
    std::fs::create_dir_all(dir.join("sources")).unwrap();
    std::fs::write(dir.join("project.json"), b"previous").unwrap();
    std::fs::write(dir.join("sources").join(wav_name_of(WAV_1)), WAV_1).unwrap();
    // 大文字・小文字の違う書き方でも、同じ場所として扱う
    let inside = SourceFile {
        hash: SourceHash(*blake3::hash(WAV_1).as_bytes()),
        path: tmp
            .path()
            .join("SONG.voxproj")
            .join("Sources")
            .join(wav_name_of(WAV_1)),
    };
    let fs = FaultyFs::default();

    let result = save_with_files(&dir, 2.0, &[inside], &[], &fs);

    assert_eq!(result, Ok(SavedSources::default()));
    assert_eq!(volume_of(&open_ok(&dir)), 2.0);
    assert_eq!(*fs.opened.lock().unwrap(), Vec::<PathBuf>::new());
    assert!(
        fs.log()
            .iter()
            .all(|(_, name)| *name != wav_tmp_name_of(WAV_1))
    );
    assert_eq!(
        std::fs::read(dir.join("sources").join(wav_name_of(WAV_1))).ok(),
        Some(WAV_1.to_vec())
    );
}

#[test]
fn f223_t5_a_source_read_from_elsewhere_replaces_even_a_correct_file_of_the_same_name() {
    let tmp = TempDir::new("f223-t5-outside");
    let dir = tmp.path().join("song.voxproj");
    let source = source_file_at(&tmp.path().join("session"), "a.wav", WAV_1);
    std::fs::create_dir_all(dir.join("sources")).unwrap();
    std::fs::write(dir.join("project.json"), b"previous").unwrap();
    std::fs::write(dir.join("sources").join(wav_name_of(WAV_1)), WAV_1).unwrap();
    let fs = FaultyFs::default();

    let result = save_with_files(&dir, 2.0, std::slice::from_ref(&source), &[], &fs);

    assert_eq!(
        result,
        Ok(SavedSources {
            copied: vec![source.hash],
            unusable: vec![],
        })
    );
    let renames = fs
        .log()
        .iter()
        .filter(|(op, name)| *op == "rename" && *name == wav_tmp_name_of(WAV_1))
        .count();
    assert_eq!(renames, 1);
}

#[test]
fn f223_no_sources_make_no_sources_folder() {
    let tmp = TempDir::new("f223-none");
    let dir = tmp.path().join("song.voxproj");

    let result = save_with_files(&dir, 1.0, &[], &[], &RealFileOps);

    assert_eq!(result, Ok(SavedSources::default()));
    assert_eq!(
        names_in(&dir),
        Some(vec!["history.bin".to_string(), "project.json".to_string()])
    );
}

#[test]
fn f223_a_save_with_only_unusable_sources_succeeds_and_leaves_no_empty_folder() {
    let tmp = TempDir::new("f223-unusable");
    let outside = tmp.path().join("session");
    // 元がないものと、内容が変わったもの
    let missing = SourceFile {
        hash: SourceHash(*blake3::hash(WAV_1).as_bytes()),
        path: outside.join("gone.wav"),
    };
    let mut changed = source_file_at(&outside, "changed.wav", b"changed");
    changed.hash = SourceHash(*blake3::hash(WAV_2).as_bytes());

    for (label, source) in [("missing", missing), ("changed", changed)] {
        let dir = tmp.path().join(format!("{label}.voxproj"));

        let result = save_with_files(&dir, 1.0, std::slice::from_ref(&source), &[], &RealFileOps);

        assert_eq!(
            result,
            Ok(SavedSources {
                copied: vec![],
                unusable: vec![source.hash],
            }),
            "{label}"
        );
        assert_eq!(
            names_in(&dir),
            Some(vec!["history.bin".to_string(), "project.json".to_string()]),
            "{label}"
        );
    }
}

#[test]
fn f223_a_missing_file_read_from_the_destination_is_unusable_without_being_opened() {
    let tmp = TempDir::new("f223-inside-missing");
    let dir = tmp.path().join("song.voxproj");
    let inside = SourceFile {
        hash: SourceHash(*blake3::hash(WAV_1).as_bytes()),
        path: dir.join("sources").join(wav_name_of(WAV_1)),
    };
    let fs = FaultyFs::default();

    let result = save_with_files(&dir, 1.0, std::slice::from_ref(&inside), &[], &fs);

    assert_eq!(
        result,
        Ok(SavedSources {
            copied: vec![],
            unusable: vec![inside.hash],
        })
    );
    assert_eq!(*fs.opened.lock().unwrap(), Vec::<PathBuf>::new());
    assert_eq!(
        names_in(&dir),
        Some(vec!["history.bin".to_string(), "project.json".to_string()])
    );
}

/// 保存を失敗させる 3 つの場所。 2 つ目の音源の書き込み、`analysis\` の書き込み、`project.json.tmp` のリネーム。
fn f223_failures() -> [(&'static str, FaultyFs); 3] {
    [
        (
            "2 つ目の音源",
            FaultyFs::create_new_if(|path| is_named(path, &wav_tmp_name_of(WAV_2))),
        ),
        (
            "analysis",
            FaultyFs::create_new_if(|path| {
                path.parent()
                    .is_some_and(|parent| is_named(parent, "analysis"))
            }),
        ),
        (
            "project.json.tmp のリネーム",
            FaultyFs::rename_from("project.json.tmp"),
        ),
    ]
}

#[test]
fn f223_t6_a_failed_save_keeps_the_previous_files_and_removes_the_new_sources() {
    for (label, fs) in f223_failures() {
        let (tmp, dir, project, history) = saved_volume_one("f223-t6-previous");
        let outside = tmp.path().join("session");
        let sources = [
            source_file_at(&outside, "a.wav", WAV_1),
            source_file_at(&outside, "b.wav", WAV_2),
        ];

        let result = save_with_files(&dir, 2.0, &sources, &[one_frame()], &fs);

        assert_eq!(result, Err(SaveError::WriteFailed), "{label}");
        assert_previous_save_untouched(&dir, &project, &history);
        assert!(!dir.join("sources").exists(), "{label}");
    }
}

#[test]
fn f223_t6_a_failed_first_save_leaves_an_empty_folder_that_can_be_saved_into_again() {
    for (label, fs) in f223_failures() {
        let tmp = TempDir::new("f223-t6-first");
        let dir = tmp.path().join("new.voxproj");
        let outside = tmp.path().join("session");
        let sources = [
            source_file_at(&outside, "a.wav", WAV_1),
            source_file_at(&outside, "b.wav", WAV_2),
        ];

        let result = save_with_files(&dir, 2.0, &sources, &[one_frame()], &fs);

        assert_eq!(result, Err(SaveError::WriteFailed), "{label}");
        assert_eq!(names_in(&dir), Some(Vec::new()), "{label}");
        let again = save_with_files(&dir, 2.0, &sources, &[one_frame()], &RealFileOps);
        assert_eq!(
            again.map(|saved| saved.copied),
            Ok(vec![sources[0].hash, sources[1].hash]),
            "{label}"
        );
    }
}

#[test]
fn f223_t6_a_failed_save_keeps_the_sources_folder_and_the_files_that_were_there() {
    for (label, fs) in f223_failures() {
        let tmp = TempDir::new("f223-t6-existing");
        let dir = tmp.path().join("song.voxproj");
        let outside = tmp.path().join("session");
        let sources = [
            source_file_at(&outside, "a.wav", WAV_1),
            source_file_at(&outside, "b.wav", WAV_2),
        ];
        std::fs::create_dir_all(dir.join("sources")).unwrap();
        std::fs::write(dir.join("project.json"), b"previous").unwrap();
        std::fs::write(dir.join("sources").join(wav_name_of(WAV_3)), WAV_3).unwrap();

        let result = save_with_files(&dir, 2.0, &sources, &[one_frame()], &fs);

        assert_eq!(result, Err(SaveError::WriteFailed), "{label}");
        assert_eq!(
            names_in(&dir.join("sources")),
            Some(vec![wav_name_of(WAV_3)]),
            "{label}"
        );
    }
}

#[test]
fn f223_t6_a_replaced_broken_file_stays_replaced_when_the_save_fails() {
    for (label, fs) in f223_failures() {
        let tmp = TempDir::new("f223-t6-replaced");
        let dir = tmp.path().join("song.voxproj");
        let outside = tmp.path().join("session");
        let sources = [
            source_file_at(&outside, "a.wav", WAV_1),
            source_file_at(&outside, "b.wav", WAV_2),
        ];
        std::fs::create_dir_all(dir.join("sources")).unwrap();
        std::fs::write(dir.join("project.json"), b"previous").unwrap();
        let placed = dir.join("sources").join(wav_name_of(WAV_1));
        std::fs::write(&placed, b"broken audio data").unwrap();

        let result = save_with_files(&dir, 2.0, &sources, &[one_frame()], &fs);

        assert_eq!(result, Err(SaveError::WriteFailed), "{label}");
        assert_eq!(std::fs::read(&placed).ok(), Some(WAV_1.to_vec()), "{label}");
        assert_eq!(
            names_in(&dir.join("sources")),
            Some(vec![wav_name_of(WAV_1)]),
            "{label}"
        );
    }
}

#[test]
fn f223_an_empty_sources_folder_that_was_there_stays_after_a_save() {
    let outside = TempDir::new("f223-empty-folder-session");
    let existing = || {
        let tmp = TempDir::new("f223-empty-folder");
        let dir = tmp.path().join("song.voxproj");
        std::fs::create_dir_all(dir.join("sources")).unwrap();
        std::fs::write(dir.join("project.json"), b"previous").unwrap();
        (tmp, dir)
    };

    // 保存の失敗の後
    for (label, fs) in f223_failures() {
        let (_tmp, dir) = existing();
        let sources = [
            source_file_at(outside.path(), "a.wav", WAV_1),
            source_file_at(outside.path(), "b.wav", WAV_2),
        ];

        let result = save_with_files(&dir, 2.0, &sources, &[one_frame()], &fs);

        assert_eq!(result, Err(SaveError::WriteFailed), "{label}");
        assert_eq!(names_in(&dir.join("sources")), Some(Vec::new()), "{label}");
    }

    // 使えない音源だけの保存の後
    let (_tmp, dir) = existing();
    let gone = SourceFile {
        hash: SourceHash(*blake3::hash(WAV_1).as_bytes()),
        path: outside.path().join("gone.wav"),
    };

    let result = save_with_files(&dir, 2.0, &[gone], &[], &RealFileOps);

    assert_eq!(result.map(|saved| saved.unusable.len()), Ok(1));
    assert_eq!(names_in(&dir.join("sources")), Some(Vec::new()));
}

// ---- f231: 原曲とのキーの差の手の値と保存形式の版 12 ----
// 期待値は feature doc (f231) の検証項目 T8 と、design doc の `### 契約: 保存形式の版 12`。

/// 移調量の手の値を `semitones` にした版。
fn with_transpose(document: Document, semitones: Option<i32>) -> Document {
    document.with_transpose_semitones(semitones.map(|value| {
        let value = TransposeSemitones::new(value);
        assert!(value.is_some(), "移調量は範囲の中");
        value.unwrap()
    }))
}

/// 版ごとの手の値が `values` のとおりの履歴。 現在の版は `current`。
fn transpose_history(values: &[Option<i32>], current: usize) -> HistoryData {
    HistoryData {
        versions: values
            .iter()
            .map(|value| with_transpose(doc(0.0), *value))
            .collect(),
        current,
    }
}

#[test]
fn t8_the_manual_transpose_is_written_as_null_or_an_integer() {
    let history = transpose_history(&[None, Some(-3)], 1);
    let (_tmp, dir) = save_at_version(
        "t8-shape",
        12,
        &project_with(history.versions[1].clone()),
        &history,
    );
    // 鍵がないことと `null` を区別するために `get` で読む
    let project = read_json(&dir, "project.json");
    assert_eq!(
        project["document"].get("transpose_semitones"),
        Some(&json!(-3))
    );
    let written = read_history_json(&dir);
    assert_eq!(
        written["versions"][0].get("transpose_semitones"),
        Some(&Value::Null)
    );
    assert_eq!(
        written["versions"][1].get("transpose_semitones"),
        Some(&json!(-3))
    );

    let history = transpose_history(&[None], 0);
    let (_tmp, dir) = save_at_version(
        "t8-shape-none",
        12,
        &project_with(history.versions[0].clone()),
        &history,
    );
    assert_eq!(
        read_json(&dir, "project.json")["document"].get("transpose_semitones"),
        Some(&Value::Null)
    );
}

#[test]
fn t8_the_manual_transpose_of_every_version_round_trips() {
    let values = [None, Some(-24), Some(-3), Some(0), Some(24)];
    for current in 0..values.len() {
        let history = transpose_history(&values, current);
        let data = project_with(history.versions[current].clone());
        let (_tmp, dir) = save_at_version("t8-round-trip", 12, &data, &history);

        let opened = open_ok(&dir);

        assert_eq!(opened.project, data, "現在の版 {current}");
        assert_eq!(opened.history, Some(history), "現在の版 {current}");
    }
}

#[test]
fn t8_the_v11_to_v12_migrations_put_a_null_transpose_on_every_version() {
    let input = json!({
        "sources": [{ "hash": "a" }],
        "document": {
            "next_track_id": 2,
            "tracks": [{ "id": 1, "analysis": { "phrases": [{ "notes": [] }] } }],
            "transpose_semitones": 5
        }
    });
    assert_eq!(
        migrate_project_v11_to_v12(input),
        json!({
            "sources": [{ "hash": "a" }],
            "document": {
                "next_track_id": 2,
                "tracks": [{ "id": 1, "analysis": { "phrases": [{ "notes": [] }] } }],
                "transpose_semitones": null
            }
        })
    );
    for other in [
        json!(7),
        json!({ "document": 5 }),
        json!({ "document": [1] }),
    ] {
        assert_eq!(migrate_project_v11_to_v12(other.clone()), other);
    }

    let input = json!({
        "phrases": { "p": { "notes": [] } },
        "tracks": { "h": { "id": 1 } },
        "versions": [{ "next_track_id": 2 }, { "transpose_semitones": 5 }, 7],
        "current": 0
    });
    assert_eq!(
        migrate_history_v11_to_v12(input),
        json!({
            "phrases": { "p": { "notes": [] } },
            "tracks": { "h": { "id": 1 } },
            "versions": [
                { "next_track_id": 2, "transpose_semitones": null },
                { "transpose_semitones": null },
                7
            ],
            "current": 0
        })
    );
    for other in [json!([1]), json!({ "versions": 5 })] {
        assert_eq!(migrate_history_v11_to_v12(other.clone()), other);
    }
}

#[test]
fn t8_files_before_version_12_open_without_a_manual_transpose() {
    let history = transpose_history(&[None, None], 1);
    let data = project_with(history.versions[1].clone());
    for version in 1..=11 {
        let (_tmp, dir) = save_at_version("t8-old", version, &data, &history);
        remove_transpose_keys(&dir);

        let opened = open_ok(&dir);

        assert_eq!(opened.project, data, "版 {version}");
        assert_eq!(opened.history, Some(history.clone()), "版 {version}");
    }
}

#[test]
fn t8_a_version_11_file_with_an_unknown_transpose_key_opens_without_a_manual_value() {
    let history = transpose_history(&[None, None], 1);
    let data = project_with(history.versions[1].clone());
    let (_tmp, dir) = save_at_version("t8-v11-unknown", 11, &data, &history);
    edit_json(&dir, "project.json", |project| {
        project["document"]["transpose_semitones"] = json!(5)
    });
    let mut written = read_history_json(&dir);
    for item in written["versions"].as_array_mut().expect("versions は配列") {
        item["transpose_semitones"] = json!(5);
    }
    write_history(&dir, 11, &written);

    let opened = open_ok(&dir);

    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
}

#[test]
fn t8_a_version_11_project_with_reference_notes_opens_with_the_same_notes() {
    let document = role_document(TrackRole::OriginalVocal, Some(checked_analysis()));
    let history = single_version_history(&document);
    let data = project_with(document);
    let (_tmp, dir) = save_at_version("t8-v11-notes", 11, &data, &history);
    remove_transpose_keys(&dir);

    let opened = open_ok(&dir);

    assert_eq!(opened.project, data);
    assert_eq!(opened.history, Some(history));
}

/// `value` を `transpose_semitones` に置く書き換え (`None` は鍵を除く)。
fn put_transpose(target: &mut Value, value: &Option<Value>) {
    let object = target.as_object_mut().expect("版はオブジェクト");
    match value {
        Some(value) => {
            object.insert("transpose_semitones".to_string(), value.clone());
        }
        None => {
            assert!(object.remove("transpose_semitones").is_some());
        }
    }
}

#[test]
fn t8_an_invalid_manual_transpose_is_not_read() {
    // (書く値, 読んだ値)。 読んだ値の `None` は不正。 端の値に寄せない
    let cases: [(Option<Value>, Option<i32>); 8] = [
        (Some(json!(-24)), Some(-24)),
        (Some(json!(24)), Some(24)),
        (Some(json!(-25)), None),
        (Some(json!(25)), None),
        (Some(json!("3")), None),
        (Some(json!(1.5)), None),
        (Some(json!(true)), None),
        (None, None),
    ];
    for (value, read) in cases {
        let label = format!("{value:?}");
        let history = transpose_history(&[Some(3), Some(3)], 1);
        let data = project_with(history.versions[1].clone());

        // `project.json`: 不正なら開けない
        let (_tmp, dir) = save_at_version("t8-invalid-project", 12, &data, &history);
        edit_json(&dir, "project.json", |project| {
            put_transpose(&mut project["document"], &value)
        });
        let opened = open(&dir);
        match read {
            // 編集履歴の現在の版は手の値が 3 で、`project.json` と食い違うので使わない
            Some(read) => assert_eq!(
                opened.map(|opened| (opened.project.document, opened.history)),
                Ok((with_transpose(doc(0.0), Some(read)), None)),
                "{label}: {HISTORY_CORRUPT}"
            ),
            None => assert_eq!(opened.err(), Some(OpenError::CannotOpen), "{label}"),
        }

        // `history.bin` の現在でない版: 不正なら編集履歴を読み込まない
        let (_tmp, dir) = save_at_version("t8-invalid-history", 12, &data, &history);
        let mut written = read_history_json(&dir);
        put_transpose(&mut written["versions"][0], &value);
        write_history(&dir, 12, &written);
        let opened = open(&dir);
        assert!(opened.is_ok(), "{label}: {opened:?}");
        let opened = opened.unwrap();
        assert_eq!(opened.project, data, "{label}");
        assert_eq!(
            opened.history,
            read.map(|read| transpose_history(&[Some(read), Some(3)], 1)),
            "{label}: {HISTORY_CORRUPT}"
        );
    }
}

// ---- f233: 連動の設定、曲の時間の対応、試した結果、保存形式の版 13 ----
// 期待値は design doc の `### 契約: 保存形式の版 13` と、feature doc (f233) の検証項目 T12 の literal。

mod version_13 {
    use vox_model::{SongAlignmentFound, SongAlignmentRecord, SongMap, SongMapPoint};

    use super::*;

    const HASH_CC: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    fn map_of(song: u8, karaoke: u8, values: &[(f64, f64)]) -> SongMap {
        let points = values
            .iter()
            .map(|(source, mapped)| SongMapPoint {
                source: Seconds(*source),
                mapped: Seconds(*mapped),
            })
            .collect();
        let map = SongMap::new(SourceHash([song; 32]), SourceHash([karaoke; 32]), points);
        assert!(map.is_some(), "対応を作れる");
        map.expect("対応を作れる")
    }

    /// 合った結果 1 件と、合わなかった結果 1 件。
    fn records() -> Vec<SongAlignmentRecord> {
        vec![
            SongAlignmentRecord {
                song: SourceHash([0xaa; 32]),
                karaoke: SourceHash([0xbb; 32]),
                original: Seconds(-1.25),
                found: Some(SongAlignmentFound {
                    position: Seconds(0.1),
                    partial: true,
                    tempo_differs: false,
                }),
            },
            SongAlignmentRecord {
                song: SourceHash([0xcc; 32]),
                karaoke: SourceHash([0xbb; 32]),
                original: Seconds(0.5),
                found: None,
            },
        ]
    }

    /// 連動を切った歌ってみたボーカル (識別子 1) とカラオケ (識別子 2) に、`map` の対応を持つ版。
    fn version(volume_db: f64, map: SongMap) -> Document {
        let cover = Track {
            follows_original: false,
            ..track(1, 0xaa, "vocal", volume_db)
        };
        let karaoke = Track {
            role: TrackRole::Karaoke,
            ..track(2, 0xbb, "karaoke", 0.0)
        };
        Document::from_parts(vec![Arc::new(cover), Arc::new(karaoke)], TrackId(3))
            .with_song_map(map)
    }

    /// 2 つの版で対応とトラックが違う履歴と、現在の版 (版 1) を持つプロジェクト。
    fn full_project() -> (ProjectData, HistoryData) {
        let history = HistoryData {
            versions: vec![
                version(-3.0, map_of(0xaa, 0xbb, &[(1.0, 2.0), (3.0, 5.0)])),
                version(0.0, map_of(0xaa, 0xbb, &[(0.5, 0.5), (10.25, 10.0)])),
            ],
            current: 1,
        };
        let data = ProjectData {
            sources: vec![source_aa(), source_bb()],
            song_alignments: records(),
            ..project_with(history.versions[1].clone())
        };
        (data, history)
    }

    fn save_full(label: &str) -> (TempDir, PathBuf, ProjectData, HistoryData) {
        let (data, history) = full_project();
        let tmp = TempDir::new(label);
        let dir = tmp.path().join("song.voxproj");
        assert_eq!(
            write_project(&dir, &data, &history, &RealFileOps, 13),
            Ok(()),
            "版 13 で保存できる"
        );
        (tmp, dir, data, history)
    }

    /// 空白と改行を除いた文字列 (名前と場所に空白のないファイルでだけ使う)。
    pub(super) fn without_spaces(bytes: &[u8]) -> String {
        String::from_utf8(bytes.to_vec())
            .expect("UTF-8")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    }

    #[test]
    fn v13_writes_the_new_keys_in_the_documented_places() {
        let (_tmp, dir, _, _) = save_full("v13-shape");
        let project = without_spaces(&read_bytes(&dir.join("project.json")));
        assert!(project.contains(r#""schema_version":13,"#), "{project}");
        // `follows_original` は `offset_by_hand` の直後
        assert!(
            project.contains(r#""offset_by_hand":false,"follows_original":false,"key":null"#),
            "{project}"
        );
        assert!(
            project.contains(r#""offset_by_hand":false,"follows_original":true,"key":null"#),
            "{project}"
        );
        // `song_maps` は `document` の `transpose_semitones` の直後
        let map = format!(
            r#""transpose_semitones":null,"song_maps":[{{"song":"{HASH_AA}","karaoke":"{HASH_BB}","points":[[0.5,0.5],[10.25,10.0]]}}]}}"#
        );
        assert!(project.contains(&map), "{project}");
        // `song_alignments` は最上位の `vocal_alignments` の直後
        let results = format!(
            r#""vocal_alignments":[],"song_alignments":[{{"song":"{HASH_AA}","karaoke":"{HASH_BB}","original":-1.25,"found":{{"position":0.1,"partial":true,"tempo_differs":false}}}},{{"song":"{HASH_CC}","karaoke":"{HASH_BB}","original":0.5,"found":null}}]}}"#
        );
        assert!(project.ends_with(&results), "{project}");

        // `history.bin` は、版ごとの対応を `transpose_semitones` の直後に書き、試した結果を持たない
        let history = without_spaces(&read_bytes(&dir.join("history.bin"))[12..]);
        for points in ["[[1.0,2.0],[3.0,5.0]]", "[[0.5,0.5],[10.25,10.0]]"] {
            let map = format!(
                r#""transpose_semitones":null,"song_maps":[{{"song":"{HASH_AA}","karaoke":"{HASH_BB}","points":{points}}}]}}"#
            );
            assert!(history.contains(&map), "{history}");
        }
        assert!(
            history.contains(r#""offset_by_hand":false,"follows_original":false,"key":null"#),
            "{history}"
        );
        assert!(!history.contains("song_alignments"), "{history}");
    }

    #[test]
    fn v13_round_trips_the_follow_flag_the_maps_and_the_results() {
        let (_tmp, dir, data, history) = save_full("v13-round-trip");
        let opened = open_ok(&dir);
        assert_eq!(opened.project, data);
        assert_eq!(opened.history, Some(history));
    }

    /// `project.json` の書き換え。
    pub(super) type Edit = Box<dyn Fn(&mut Value)>;

    pub(super) fn edit(edit: impl Fn(&mut Value) + 'static) -> Edit {
        Box::new(edit)
    }

    /// トラックの項目への不正な書き換え。
    fn invalid_track_edits() -> Vec<(&'static str, Edit)> {
        vec![
            (
                "follows_original がない",
                edit(|track| remove_key(track, "", "follows_original")),
            ),
            (
                "follows_original が数",
                edit(|track| track["follows_original"] = json!(1)),
            ),
            (
                "follows_original が null",
                edit(|track| track["follows_original"] = Value::Null),
            ),
        ]
    }

    /// 版の項目 (`document` と `versions[]`) への不正な書き換え。 元の版は対応を 1 つ持つ。
    fn invalid_version_edits() -> Vec<(&'static str, Edit)> {
        let item =
            |change: fn(&mut Value)| edit(move |version| change(&mut version["song_maps"][0]));
        vec![
            (
                "song_maps がない",
                edit(|version| remove_key(version, "", "song_maps")),
            ),
            (
                "song_maps が null",
                edit(|version| version["song_maps"] = Value::Null),
            ),
            (
                "song_maps がオブジェクト",
                edit(|version| version["song_maps"] = json!({})),
            ),
            (
                "項目が配列",
                edit(|version| {
                    version["song_maps"] = json!([[HASH_AA, HASH_BB, [[0.5, 0.5], [10.25, 10.0]]]])
                }),
            ),
            ("song がない", item(|map| remove_key(map, "", "song"))),
            ("karaoke がない", item(|map| remove_key(map, "", "karaoke"))),
            ("points がない", item(|map| remove_key(map, "", "points"))),
            ("song が数", item(|map| map["song"] = json!(1))),
            ("karaoke が null", item(|map| map["karaoke"] = Value::Null)),
            (
                "song が 63 桁",
                item(|map| map["song"] = json!("a".repeat(63))),
            ),
            (
                "karaoke が 63 桁",
                item(|map| map["karaoke"] = json!("b".repeat(63))),
            ),
            (
                "song が大文字",
                item(|map| map["song"] = json!("A".repeat(64))),
            ),
            (
                "karaoke が大文字",
                item(|map| map["karaoke"] = json!("B".repeat(64))),
            ),
            ("points が null", item(|map| map["points"] = Value::Null)),
            (
                "点の要素が 1 個",
                item(|map| map["points"] = json!([[0.5], [10.25, 10.0]])),
            ),
            (
                "点の要素が 3 個",
                item(|map| map["points"] = json!([[0.5, 0.5, 0.5], [10.25, 10.0]])),
            ),
            (
                "点がオブジェクト",
                item(|map| map["points"] = json!([{"source": 0.5, "mapped": 0.5}, [10.25, 10.0]])),
            ),
            (
                "点の値が null",
                item(|map| map["points"] = json!([[0.5, null], [10.25, 10.0]])),
            ),
            (
                "点の値が文字列",
                item(|map| map["points"] = json!([["0.5", 0.5], [10.25, 10.0]])),
            ),
            ("点が 0 個", item(|map| map["points"] = json!([]))),
            ("点が 1 個", item(|map| map["points"] = json!([[0.5, 0.5]]))),
            (
                "原曲の秒が同じ",
                item(|map| map["points"] = json!([[0.5, 0.5], [0.5, 10.0]])),
            ),
            (
                "対応の秒が同じ",
                item(|map| map["points"] = json!([[0.5, 0.5], [10.25, 0.5]])),
            ),
            (
                "秒が減る",
                item(|map| map["points"] = json!([[10.25, 10.0], [0.5, 0.5]])),
            ),
            (
                "同じ song が 2 回",
                edit(|version| {
                    let first = version["song_maps"][0].clone();
                    version["song_maps"] = json!([first.clone(), first]);
                }),
            ),
        ]
    }

    /// 最上位の `song_alignments` への不正な書き換え。 元は 2 件 (1 件目は合った結果、2 件目は合わなかった結果)。
    fn invalid_result_edits() -> Vec<(&'static str, Edit)> {
        let item = |change: fn(&mut Value)| {
            edit(move |project| change(&mut project["song_alignments"][0]))
        };
        let found = |change: fn(&mut Value)| {
            edit(move |project| change(&mut project["song_alignments"][0]["found"]))
        };
        vec![
            (
                "song_alignments がない",
                edit(|project| remove_key(project, "", "song_alignments")),
            ),
            (
                "song_alignments が null",
                edit(|project| project["song_alignments"] = Value::Null),
            ),
            (
                "song_alignments がオブジェクト",
                edit(|project| project["song_alignments"] = json!({})),
            ),
            (
                "項目が配列",
                edit(|project| project["song_alignments"] = json!([[HASH_AA, HASH_BB, 0.5, null]])),
            ),
            ("song がない", item(|result| remove_key(result, "", "song"))),
            (
                "karaoke がない",
                item(|result| remove_key(result, "", "karaoke")),
            ),
            (
                "original がない",
                item(|result| remove_key(result, "", "original")),
            ),
            (
                "found がない",
                item(|result| remove_key(result, "", "found")),
            ),
            (
                "original が null",
                item(|result| result["original"] = Value::Null),
            ),
            (
                "original が文字列",
                item(|result| result["original"] = json!("0.5")),
            ),
            (
                "found が真偽値",
                item(|result| result["found"] = json!(true)),
            ),
            (
                "found が配列",
                item(|result| result["found"] = json!([0.1, true, false])),
            ),
            (
                "song が 63 桁",
                item(|result| result["song"] = json!("a".repeat(63))),
            ),
            (
                "song が大文字",
                item(|result| result["song"] = json!("A".repeat(64))),
            ),
            (
                "karaoke が 63 桁",
                item(|result| result["karaoke"] = json!("b".repeat(63))),
            ),
            (
                "karaoke が大文字",
                item(|result| result["karaoke"] = json!("B".repeat(64))),
            ),
            (
                "position がない",
                found(|found| remove_key(found, "", "position")),
            ),
            (
                "partial がない",
                found(|found| remove_key(found, "", "partial")),
            ),
            (
                "tempo_differs がない",
                found(|found| remove_key(found, "", "tempo_differs")),
            ),
            (
                "position が null",
                found(|found| found["position"] = Value::Null),
            ),
            (
                "partial が null",
                found(|found| found["partial"] = Value::Null),
            ),
            (
                "tempo_differs が数",
                found(|found| found["tempo_differs"] = json!(0)),
            ),
            (
                "同じ song が 2 回",
                edit(|project| {
                    let first = project["song_alignments"][0].clone();
                    let mut second = project["song_alignments"][1].clone();
                    second["song"] = first["song"].clone();
                    project["song_alignments"] = json!([first, second]);
                }),
            ),
        ]
    }

    #[test]
    fn v13_an_invalid_value_in_project_json_cannot_be_opened() {
        let (_tmp, dir, data, history) = save_full("v13-invalid-project");
        // 対照: 書き換える前は、値どおりに開ける
        let opened = open_ok(&dir);
        assert_eq!(opened.project, data);
        assert_eq!(opened.history, Some(history));

        let original = read_json(&dir, "project.json");
        let mut cases: Vec<(String, Value)> = Vec::new();
        for (label, change) in invalid_track_edits() {
            let mut value = original.clone();
            change(&mut value["document"]["tracks"][0]);
            cases.push((format!("トラック: {label}"), value));
        }
        for (label, change) in invalid_version_edits() {
            let mut value = original.clone();
            change(&mut value["document"]);
            cases.push((format!("document: {label}"), value));
        }
        for (label, change) in invalid_result_edits() {
            let mut value = original.clone();
            change(&mut value);
            cases.push((format!("最上位: {label}"), value));
        }
        for (label, value) in cases {
            write_json(&dir, "project.json", &value);
            assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
        }
    }

    #[test]
    fn v13_an_invalid_value_in_history_bin_opens_without_the_history() {
        let (_tmp, dir, data, history) = save_full("v13-invalid-history");
        // 対照: 書き換える前は、値どおりに開ける
        let opened = open_ok(&dir);
        assert_eq!(opened.project, data);
        assert_eq!(opened.history, Some(history));

        let original = read_history_json(&dir);
        // 現在でない版 (版 0) とそのトラックだけを書き換える。 現在の版との食い違いでは読めなくならないため
        let old_track = original["versions"][0]["tracks"][0]
            .as_str()
            .expect("鍵")
            .to_string();
        assert_ne!(
            original["versions"][0]["tracks"][0],
            original["versions"][1]["tracks"][0]
        );
        let mut cases: Vec<(String, Value)> = Vec::new();
        for (label, change) in invalid_track_edits() {
            let mut value = original.clone();
            change(&mut value["tracks"][&old_track]);
            cases.push((format!("トラック: {label}"), value));
        }
        for (label, change) in invalid_version_edits() {
            let mut value = original.clone();
            change(&mut value["versions"][0]);
            cases.push((format!("versions[0]: {label}"), value));
        }
        for (label, value) in cases {
            write_history(&dir, 13, &value);
            let opened = open_ok(&dir);
            assert_eq!(opened.project, data, "{label}");
            assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
        }
    }

    #[test]
    fn v13_values_that_are_not_invalid_open_as_written() {
        // 曲とカラオケはどのトラックにもない音源で、最初の点の 2 つの値は違い、点は 2 つ。
        // 歌ってみたボーカルの `follows_original` は偽
        let document = version(0.0, map_of(0xcc, 0xdd, &[(1.0, 2.0), (3.0, 5.0)]));
        let history = single_version_history(&document);
        let data = ProjectData {
            sources: vec![source_aa(), source_bb()],
            song_alignments: vec![SongAlignmentRecord {
                song: SourceHash([0xcc; 32]),
                karaoke: SourceHash([0xdd; 32]),
                original: Seconds(0.0),
                found: None,
            }],
            ..project_with(document)
        };
        let tmp = TempDir::new("v13-valid");
        let dir = tmp.path().join("song.voxproj");
        assert_eq!(
            write_project(&dir, &data, &history, &RealFileOps, 13),
            Ok(())
        );
        let opened = open_ok(&dir);
        assert_eq!(opened.project, data);
        assert_eq!(opened.history, Some(history));
    }

    #[test]
    fn v13_the_writer_refuses_a_result_whose_seconds_are_not_finite() {
        for (label, original, position) in [
            ("original が NaN", f64::NAN, 0.0),
            ("original が無限大", f64::INFINITY, 0.0),
            ("position が NaN", 0.0, f64::NAN),
            ("position が無限大", 0.0, f64::NEG_INFINITY),
        ] {
            let (mut data, history) = full_project();
            data.song_alignments[0].original = Seconds(original);
            data.song_alignments[0].found = Some(SongAlignmentFound {
                position: Seconds(position),
                partial: false,
                tempo_differs: false,
            });
            let tmp = TempDir::new("v13-writer");
            let dir = tmp.path().join("song.voxproj");
            assert_eq!(
                write_project(&dir, &data, &history, &RealFileOps, 13),
                Err(SaveError::WriteFailed),
                "{label}"
            );
        }
    }

    /// 版 13 で加わった鍵をすべて除く (版 12 以下の形にする)。 版の番号は変えない。
    pub(super) fn remove_v13_keys(dir: &Path) {
        let strip = |value: &mut Value, key: &str| {
            if let Some(object) = value.as_object_mut() {
                object.remove(key);
            }
        };
        edit_json(dir, "project.json", |project| {
            strip(project, "song_alignments");
            strip(&mut project["document"], "song_maps");
            for track in project["document"]["tracks"]
                .as_array_mut()
                .expect("tracks は配列")
            {
                strip(track, "follows_original");
            }
        });
        let header = history_header(dir);
        let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let mut history = read_history_json(dir);
        for item in history["versions"].as_array_mut().expect("versions は配列") {
            strip(item, "song_maps");
        }
        for (_, track) in history["tracks"]
            .as_object_mut()
            .expect("tracks はオブジェクト")
        {
            strip(track, "follows_original");
        }
        write_history(dir, version, &history);
    }

    /// 移行の確かめに使うトラック: (役割, 開始位置, 版 12 の手の印, 版 13 の手の印)。
    const MIGRATED_TRACKS: [(TrackRole, i64, bool, bool); 17] = [
        (TrackRole::Karaoke, -1, false, false),
        (TrackRole::Karaoke, 0, false, false),
        (TrackRole::Karaoke, 1, false, false),
        (TrackRole::OriginalMix, -1, false, true),
        (TrackRole::OriginalMix, 0, false, false),
        (TrackRole::OriginalMix, 1, false, true),
        (TrackRole::OriginalVocal, -1, false, true),
        (TrackRole::OriginalVocal, 0, false, false),
        (TrackRole::OriginalVocal, 1, false, true),
        (TrackRole::OriginalKaraoke, -1, false, true),
        (TrackRole::OriginalKaraoke, 0, false, false),
        (TrackRole::OriginalKaraoke, 1, false, true),
        (TrackRole::CoverVocal, -1, false, false),
        (TrackRole::CoverVocal, 0, false, false),
        (TrackRole::CoverVocal, 1, false, false),
        (TrackRole::CoverVocal, 0, true, true),
        (TrackRole::OriginalMix, 0, true, true),
    ];

    /// `MIGRATED_TRACKS` のトラック (識別子は 1 から順) の版。 手の印は `by_hand` で選ぶ。 先頭のトラックの音量を `volume_db` にする。
    fn migrated_version(
        by_hand: fn(&(TrackRole, i64, bool, bool)) -> bool,
        volume_db: f64,
    ) -> Document {
        let tracks = MIGRATED_TRACKS
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let (role, offset, _, _) = *row;
                Arc::new(Track {
                    role,
                    offset: FrameOffset(offset),
                    offset_by_hand: by_hand(row),
                    ..track(
                        index as u64 + 1,
                        0xaa,
                        "t",
                        if index == 0 { volume_db } else { 0.0 },
                    )
                })
            })
            .collect();
        Document::from_parts(tracks, TrackId(18))
    }

    #[test]
    fn v13_migrating_version_12_adds_the_hand_mark_to_moved_originals_only() {
        let before = |row: &(TrackRole, i64, bool, bool)| row.2;
        let after = |row: &(TrackRole, i64, bool, bool)| row.3;
        let old_history = HistoryData {
            versions: vec![
                migrated_version(before, -3.0),
                migrated_version(before, 0.0),
            ],
            current: 1,
        };
        let old_data = project_with(old_history.versions[1].clone());
        let tmp = TempDir::new("v13-migrate");
        let dir = tmp.path().join("song.voxproj");
        assert_eq!(
            write_project(&dir, &old_data, &old_history, &RealFileOps, 12),
            Ok(())
        );
        remove_v13_keys(&dir);
        // 前提: 版 12 のファイルで、版 13 の鍵がない
        let project = read_json(&dir, "project.json");
        assert_eq!(project["schema_version"], json!(12));
        assert!(project.get("song_alignments").is_none());
        assert!(project["document"].get("song_maps").is_none());
        assert!(
            project["document"]["tracks"][0]
                .get("follows_original")
                .is_none()
        );

        let opened = open_ok(&dir);

        let expected_history = HistoryData {
            versions: vec![migrated_version(after, -3.0), migrated_version(after, 0.0)],
            current: 1,
        };
        assert_eq!(
            opened.project,
            project_with(expected_history.versions[1].clone())
        );
        assert!(opened.project.song_alignments.is_empty());
        assert!(opened.project.document.song_maps().is_empty());
        assert!(
            opened
                .project
                .document
                .tracks()
                .iter()
                .all(|track| track.follows_original)
        );
        assert_eq!(opened.history, Some(expected_history));
        // 版どうしで同じトラックは共有したまま (違うのは先頭だけ)
        let history = opened.history.expect("編集履歴を読める");
        let tracks = |index: usize| history.versions[index].tracks();
        assert!(!Arc::ptr_eq(&tracks(0)[0], &tracks(1)[0]));
        for index in 1..MIGRATED_TRACKS.len() {
            assert!(
                Arc::ptr_eq(&tracks(0)[index], &tracks(1)[index]),
                "{index} 番目"
            );
        }
    }
}

// ---- f238: 手で決めた対応の表、保存形式の版 14 ----
// 期待値は design doc の `### 契約: 手で決めた対応` と `### 契約: 保存形式の版 14` の literal。

mod version_14 {
    use vox_model::{NoteMatch, NoteMatches};

    use super::f030::{Spec, analysis_dir, frames_of, hash_of, name_of, open_with_analysis};
    use super::version_13::{Edit, edit, remove_v13_keys, without_spaces};
    use super::*;
    use crate::project::write_project_with_analysis;

    /// (音符, お手本, 相手) の行の表。
    fn matches(rows: &[(u64, u64, &[u64])]) -> NoteMatches {
        let rows = rows
            .iter()
            .map(|(note, reference, partners)| NoteMatch {
                note: NoteId(*note),
                reference: TrackId(*reference),
                partners: partners.iter().copied().map(NoteId).collect(),
            })
            .collect();
        let table = NoteMatches::new(rows);
        assert!(table.is_some(), "表を作れる");
        table.expect("表を作れる")
    }

    /// 歌ってみた (識別子 1。 解析結果を持ち、`table` を持つ) と、ほかの 4 つの役割のトラック (識別子 2〜5)。
    fn version(table: NoteMatches) -> Document {
        let cover = Track {
            note_matches: table,
            ..cover_with(1, "vocal", Some(two_phrase_analysis()))
        };
        let of_role = |id: u64, source: u8, role: TrackRole| Track {
            role,
            ..track(id, source, "t", 0.0)
        };
        let tracks = [
            cover,
            of_role(2, 0xbb, TrackRole::Karaoke),
            of_role(3, 0xaa, TrackRole::OriginalVocal),
            of_role(4, 0xbb, TrackRole::OriginalMix),
            of_role(5, 0xbb, TrackRole::OriginalKaraoke),
        ];
        Document::from_parts(tracks.into_iter().map(Arc::new).collect(), TrackId(6))
    }

    fn project_of(history: &HistoryData) -> ProjectData {
        ProjectData {
            sources: vec![source_aa(), source_bb()],
            ..project_with(history.versions[history.current].clone())
        }
    }

    /// 版ごとに違う表を持つ履歴。 版 0 は相手が 1 個の行、現在の版 (版 1) は相手が 2 個と 0 個の行。
    fn full_history() -> HistoryData {
        HistoryData {
            versions: vec![
                version(matches(&[(1, 3, &[5])])),
                version(matches(&[(1, 3, &[2, 9]), (2, 3, &[])])),
            ],
            current: 1,
        }
    }

    fn save(label: &str, history: &HistoryData) -> (TempDir, PathBuf) {
        save_at_version(label, 14, &project_of(history), history)
    }

    /// `history` の版 `index` の、`position` 番目のトラックの `history.bin` の鍵。
    fn track_key_of(history_json: &Value, index: usize, position: usize) -> String {
        let key = history_json["versions"][index]["tracks"][position].as_str();
        key.expect("トラックの鍵").to_string()
    }

    fn assert_tables(document: &Document, expected: &[&NoteMatches], label: &str) {
        let tables: Vec<&NoteMatches> = document
            .tracks()
            .iter()
            .map(|track| &track.note_matches)
            .collect();
        assert_eq!(tables, expected, "{label}");
    }

    #[test]
    fn v14_writes_note_matches_after_the_key_in_every_role() {
        let history = full_history();
        let (_tmp, dir) = save("v14-shape", &history);
        let project = without_spaces(&read_bytes(&dir.join("project.json")));
        assert!(project.contains(r#""schema_version":14,"#), "{project}");
        let table = r#""key":null,"note_matches":[{"note":1,"reference":3,"partners":[2,9]},{"note":2,"reference":3,"partners":[]}],"analysis":{"#;
        assert!(project.contains(table), "{project}");
        let empty = r#""key":null,"note_matches":[],"analysis":null"#;
        assert_eq!(project.matches(empty).count(), 4, "{project}");

        let history = without_spaces(&read_bytes(&dir.join("history.bin"))[12..]);
        assert!(history.contains(table), "{history}");
        let old =
            r#""key":null,"note_matches":[{"note":1,"reference":3,"partners":[5]}],"analysis":{"#;
        assert!(history.contains(old), "{history}");
        // 表が空のトラックは、版どうしで共有する
        assert_eq!(history.matches(empty).count(), 4, "{history}");
    }

    #[test]
    fn v14_round_trips_rows_with_0_1_and_2_partners() {
        let history = full_history();
        let (_tmp, dir) = save("v14-round-trip", &history);
        let opened = open_ok(&dir);
        assert_eq!(opened.project, project_of(&history));
        let read = &opened.project.document.tracks()[0].note_matches;
        assert_eq!(
            read,
            &matches(&[(1, 3, &[2, 9]), (2, 3, &[])]),
            "現在の版の表"
        );
        assert_eq!(opened.history, Some(history));
    }

    #[test]
    fn v14_a_table_does_not_change_the_phrase_entries_of_the_history() {
        let history = full_history();
        let (_tmp, dir) = save("v14-phrases", &history);
        let bare = HistoryData {
            versions: vec![version(NoteMatches::default()); 2],
            current: 1,
        };
        let (_bare_tmp, bare_dir) = save("v14-phrases-bare", &bare);
        let with_tables = read_history_json(&dir);
        let without_tables = read_history_json(&bare_dir);
        assert_eq!(with_tables["phrases"], without_tables["phrases"]);
        assert_eq!(
            with_tables["phrases"].as_object().map(|items| items.len()),
            Some(2)
        );
        // 表の違う版は、別のトラックの項目になる
        assert_ne!(
            track_key_of(&with_tables, 0, 0),
            track_key_of(&with_tables, 1, 0)
        );
        assert_eq!(
            track_key_of(&without_tables, 0, 0),
            track_key_of(&without_tables, 1, 0)
        );
    }

    /// 歌ってみたのトラックの項目への不正な書き換え。 元の表は 1 行以上。
    fn invalid_table_edits() -> Vec<(&'static str, Edit)> {
        let row = |change: fn(&mut Value)| edit(move |track| change(&mut track["note_matches"][0]));
        let table = |value: Value| edit(move |track| track["note_matches"] = value.clone());
        vec![
            (
                "note_matches がない",
                edit(|track| remove_key(track, "", "note_matches")),
            ),
            ("note_matches が null", table(Value::Null)),
            ("note_matches がオブジェクト", table(json!({}))),
            ("行が配列", table(json!([[1, 3, [2]]]))),
            ("note がない", row(|row| remove_key(row, "", "note"))),
            (
                "reference がない",
                row(|row| remove_key(row, "", "reference")),
            ),
            (
                "partners がない",
                row(|row| remove_key(row, "", "partners")),
            ),
            ("note が文字列", row(|row| row["note"] = json!("1"))),
            ("note が小数", row(|row| row["note"] = json!(1.5))),
            ("note が 0", row(|row| row["note"] = json!(0))),
            ("note が -1", row(|row| row["note"] = json!(-1))),
            (
                "reference が文字列",
                row(|row| row["reference"] = json!("3")),
            ),
            ("reference が 0", row(|row| row["reference"] = json!(0))),
            ("reference が -1", row(|row| row["reference"] = json!(-1))),
            ("partners が null", row(|row| row["partners"] = Value::Null)),
            ("partners が数", row(|row| row["partners"] = json!(2))),
            ("相手が文字列", row(|row| row["partners"] = json!(["2"]))),
            ("相手が 0", row(|row| row["partners"] = json!([0]))),
            ("相手が -1", row(|row| row["partners"] = json!([-1]))),
            ("相手が同じ値", row(|row| row["partners"] = json!([5, 5]))),
            ("相手が減る", row(|row| row["partners"] = json!([9, 2]))),
            (
                "同じ note と reference が 2 回",
                table(json!([
                    { "note": 1, "reference": 3, "partners": [2] },
                    { "note": 2, "reference": 3, "partners": [] },
                    { "note": 1, "reference": 3, "partners": [4] }
                ])),
            ),
        ]
    }

    /// 歌ってみたボーカル以外の 4 つの役割のトラックの位置 (`version` の並び) と役割。
    const OTHER_ROLES: [(usize, &str); 4] = [
        (1, "Karaoke"),
        (2, "OriginalVocal"),
        (3, "OriginalMix"),
        (4, "OriginalKaraoke"),
    ];

    fn unmatched_row() -> Value {
        json!([{ "note": 1, "reference": 3, "partners": [] }])
    }

    #[test]
    fn v14_an_invalid_table_in_project_json_cannot_be_opened() {
        let history = full_history();
        let (_tmp, dir) = save("v14-invalid-project", &history);
        // 対照: 書き換える前は、値どおりに開ける
        let opened = open_ok(&dir);
        assert_eq!(opened.project, project_of(&history));

        let original = read_json(&dir, "project.json");
        let mut cases: Vec<(String, Value)> = Vec::new();
        for (label, change) in invalid_table_edits() {
            let mut value = original.clone();
            change(&mut value["document"]["tracks"][0]);
            cases.push((label.to_string(), value));
        }
        for (position, role) in OTHER_ROLES {
            let mut value = original.clone();
            assert_eq!(value["document"]["tracks"][position]["role"], json!(role));
            value["document"]["tracks"][position]["note_matches"] = unmatched_row();
            cases.push((format!("{role} の表が空でない"), value));
        }
        for (label, value) in cases {
            write_json(&dir, "project.json", &value);
            assert_eq!(open(&dir).err(), Some(OpenError::CannotOpen), "{label}");
        }
    }

    #[test]
    fn v14_an_invalid_table_in_history_bin_opens_without_the_history() {
        let history = full_history();
        let (_tmp, dir) = save("v14-invalid-history", &history);
        // 対照: 書き換える前は、値どおりに開ける
        let opened = open_ok(&dir);
        assert_eq!(opened.history, Some(history.clone()));

        let original = read_history_json(&dir);
        let mut cases: Vec<(String, Value)> = Vec::new();
        // 現在でない版 (版 0) の歌ってみたのトラックだけを書き換える
        let cover = track_key_of(&original, 0, 0);
        for (label, change) in invalid_table_edits() {
            let mut value = original.clone();
            change(&mut value["tracks"][&cover]);
            cases.push((label.to_string(), value));
        }
        for (position, role) in OTHER_ROLES {
            let mut value = original.clone();
            let key = track_key_of(&original, 0, position);
            assert_eq!(value["tracks"][&key]["role"], json!(role));
            value["tracks"][&key]["note_matches"] = unmatched_row();
            cases.push((format!("{role} の表が空でない"), value));
        }
        for (label, value) in cases {
            write_history(&dir, 14, &value);
            let opened = open_ok(&dir);
            assert_eq!(opened.project, project_of(&history), "{label}");
            assert_eq!(opened.history, None, "{label}: {HISTORY_CORRUPT}");
        }
    }

    #[test]
    fn v14_rows_that_point_at_nothing_or_cross_open_and_are_sorted() {
        // 表を持つ版は解析結果がない (どの音符もない)。 お手本 42 のトラックはなく、相手は続き番号でなく、
        // 音符 2 と 3 の相手は順番が入れ替わっている
        let table = matches(&[(1, 42, &[99]), (2, 3, &[2, 9]), (3, 3, &[1]), (3, 4, &[1])]);
        let cover = Track {
            note_matches: table.clone(),
            ..track(1, 0xaa, "vocal", 0.0)
        };
        let document = Document::from_parts(vec![Arc::new(cover)], TrackId(2));
        let history = single_version_history(&document);
        let data = project_with(document);
        let (_tmp, dir) = save_at_version("v14-valid", 14, &data, &history);
        let opened = open_ok(&dir);
        assert_eq!(opened.project, data);
        assert_eq!(opened.history, Some(history.clone()));

        // ファイルの行の並びを逆にしても、読んだ表は (音符, お手本) の順になる
        let reverse = |track: &mut Value| {
            let rows = track["note_matches"].as_array_mut().expect("配列");
            rows.reverse();
            assert_eq!(rows[0]["note"], json!(3));
            assert_eq!(rows[0]["reference"], json!(4));
        };
        edit_json(&dir, "project.json", |project| {
            reverse(&mut project["document"]["tracks"][0])
        });
        let mut history_json = read_history_json(&dir);
        let key = track_key_of(&history_json, 0, 0);
        reverse(&mut history_json["tracks"][&key]);
        write_history(&dir, 14, &history_json);

        let opened = open_ok(&dir);
        assert_tables(&opened.project.document, &[&table], "並べ替わる");
        assert_eq!(opened.project, data);
        assert_eq!(opened.history, Some(history));
    }

    #[test]
    fn v14_the_writer_refuses_an_id_above_the_i64_maximum() {
        let above = i64::MAX as u64 + 1;
        for (label, row) in [
            ("note", (above, 3, 2)),
            ("reference", (1, above, 2)),
            ("partners", (1, 3, above)),
        ] {
            let (note, reference, partner) = row;
            let history = HistoryData {
                versions: vec![version(matches(&[(note, reference, &[partner])]))],
                current: 0,
            };
            let tmp = TempDir::new("v14-writer");
            let dir = tmp.path().join("song.voxproj");
            assert_eq!(
                write_project(&dir, &project_of(&history), &history, &RealFileOps, 14),
                Err(SaveError::WriteFailed),
                "{label}"
            );
        }
    }

    /// 版 14 で加わった鍵をすべて除く (版 13 以下の形にする)。 版の番号は変えない。
    fn remove_v14_keys(dir: &Path) {
        let strip = |track: &mut Value| {
            if let Some(object) = track.as_object_mut() {
                object.remove("note_matches");
            }
        };
        edit_json(dir, "project.json", |project| {
            let tracks = project["document"]["tracks"].as_array_mut();
            tracks.expect("tracks は配列").iter_mut().for_each(strip);
        });
        let header = history_header(dir);
        let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let mut history = read_history_json(dir);
        let tracks = history["tracks"].as_object_mut();
        for (_, track) in tracks.expect("tracks はオブジェクト") {
            strip(track);
        }
        write_history(dir, version, &history);
    }

    #[test]
    fn v14_versions_1_to_14_open_with_empty_tables_and_15_is_newer() {
        let data = project_with(doc(1.0));
        let history = history_of(&[0.0, 1.0], 1);
        for version in 1..=14 {
            let (_tmp, dir) = save_at_version("v14-versions", version, &data, &history);
            if version <= 13 {
                remove_v14_keys(&dir);
                assert!(
                    read_json(&dir, "project.json")["document"]["tracks"][0]
                        .get("note_matches")
                        .is_none(),
                    "版 {version} のファイルに鍵はない"
                );
            }
            if version <= 12 {
                remove_v13_keys(&dir);
            }
            let opened = open_ok(&dir);
            assert_eq!(opened.project, data, "版 {version}");
            assert_eq!(opened.history, Some(history.clone()), "版 {version}");
            assert_tables(
                &opened.project.document,
                &[&NoteMatches::default()],
                "空の表",
            );
        }

        let (_tmp, dir) = save_at_version("v14-newer-project", 14, &data, &history);
        edit_json(&dir, "project.json", |v| v["schema_version"] = json!(15));
        assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));
        // `history.bin` だけが新しい版でも、今までどおりプロジェクトを開かない (f006)
        let (_tmp, dir) = save_at_version("v14-newer-history", 14, &data, &history);
        set_history_header_version(&dir, 15);
        assert_eq!(open(&dir).err(), Some(OpenError::NewerVersion));
    }

    #[test]
    fn v14_migrating_version_13_ignores_an_unknown_note_matches() {
        let history = full_history();
        let (_tmp, dir) = save_at_version("v14-unknown", 13, &project_of(&history), &history);
        // 前提: 版 13 のファイルに、空でない `note_matches` がある
        let project = read_json(&dir, "project.json");
        assert_eq!(project["schema_version"], json!(13));
        assert_eq!(
            project["document"]["tracks"][0]["note_matches"][0]["note"],
            json!(1)
        );

        let opened = open_ok(&dir);

        let expected = HistoryData {
            versions: vec![version(NoteMatches::default()); 2],
            current: 1,
        };
        assert_eq!(opened.project, project_of(&expected));
        assert_eq!(opened.history, Some(expected));
    }

    // ---- 解析の結果のファイルがないトラック (T5) ----

    /// トラック 4 つがそれぞれ参照する解析結果。
    const SPECS: [Spec; 4] = [
        (48000, 6900.0),
        (48000, 7000.0),
        (48000, 7100.0),
        (48000, 7200.0),
    ];

    /// 歌ってみた T1 (行 (1, T3)、(2, T4))・T2 (行 (1, T3))、お手本 T3・T4 を持つプロジェクト。
    fn save_analyzed(label: &str) -> (TempDir, PathBuf) {
        let analyzed = |id: u64, role: TrackRole, table: NoteMatches| {
            let spec = SPECS[id as usize - 1];
            Arc::new(Track {
                role,
                note_matches: table,
                ..cover_with(
                    id,
                    "t",
                    Some(VocalAnalysis {
                        frames: hash_of(spec),
                        ..two_phrase_analysis()
                    }),
                )
            })
        };
        let document = Document::from_parts(
            vec![
                analyzed(
                    1,
                    TrackRole::CoverVocal,
                    matches(&[(1, 3, &[1]), (2, 4, &[2])]),
                ),
                analyzed(2, TrackRole::CoverVocal, matches(&[(1, 3, &[1])])),
                analyzed(3, TrackRole::OriginalVocal, NoteMatches::default()),
                analyzed(4, TrackRole::OriginalVocal, NoteMatches::default()),
            ],
            TrackId(5),
        );
        let tmp = TempDir::new(label);
        let dir = tmp.path().join("song.voxproj");
        let result = write_project_with_analysis(
            &dir,
            &project_with(document.clone()),
            &single_version_history(&document),
            &SPECS.map(frames_of),
            &[],
            &RealFileOps,
            14,
        );
        assert_eq!(result, Ok(()), "保存できる");
        (tmp, dir)
    }

    #[test]
    fn v14_a_track_opened_without_its_analysis_loses_the_rows_of_its_notes() {
        let first = matches(&[(1, 3, &[1]), (2, 4, &[2])]);
        let second = matches(&[(1, 3, &[1])]);
        let empty = NoteMatches::default();
        let only_fourth = matches(&[(2, 4, &[2])]);
        for (label, missing, expected) in [
            ("全部ある", None, [&first, &second, &empty, &empty]),
            ("T3 がない", Some(2), [&only_fourth, &empty, &empty, &empty]),
            ("T1 がない", Some(0), [&empty, &second, &empty, &empty]),
        ] {
            let (_tmp, dir) = save_analyzed("v14-unanalyzed");
            if let Some(index) = missing {
                let file = analysis_dir(&dir).join(name_of(SPECS[index]));
                assert_eq!(std::fs::remove_file(file).ok(), Some(()), "{label}");
            }
            let (opened, _) = open_with_analysis(&dir, &RealFileOps);
            let document = &opened.project.document;
            assert_tables(document, &expected, label);
            for (index, track) in document.tracks().iter().enumerate() {
                assert_eq!(
                    track.analysis.is_none(),
                    missing == Some(index),
                    "{label}: {index} 番目"
                );
            }
        }
    }
}
