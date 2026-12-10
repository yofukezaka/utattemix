//! `project.json` と `history.bin` の JSON の形。 書く側は直列化用の構造体、読む側は `Value` を明示的に検査する
//! (キーがない値を `Option` が受け付けてしまわないように、ADR 0012)。 不正な値は `None` にし、種類の判定は呼び出し側が行う。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;
use vox_model::{
    Document, OFFSET_LIMIT_SECONDS, PAN_MAX, PAN_MIN, PanelVisibility, Source, SourceHash, Track,
    TrackId, TrackRole, VOLUME_DB_MAX, VOLUME_DB_MIN, ViewSettings,
};

use crate::project::{HistoryData, ProjectData};

/// `history.bin` の先頭の 8 バイト。
pub(crate) const HISTORY_MAGIC: &[u8; 8] = b"VOXHIST1";
/// `history.bin` のヘッダー (マジック 8 バイトとスキーマバージョン 4 バイト) の長さ。
pub(crate) const HISTORY_HEADER_LEN: usize = 12;

/// `sources[].sample_rate` の下限と上限 (f003 の受け付ける範囲)。
const SAMPLE_RATE_MIN: u64 = 8000;
const SAMPLE_RATE_MAX: u64 = 384_000;

// ---- 書く側 ----

#[derive(Serialize)]
struct SourceJson {
    hash: String,
    path: String,
    sample_rate: u32,
    channels: u16,
    frames: u64,
}

/// フィールドの宣言順がファイルのキーの順になる。 `history.bin` のトラックのハッシュはこの JSON のバイト列から求める。
#[derive(Serialize)]
struct TrackJson {
    id: u64,
    role: &'static str,
    source: String,
    name: String,
    volume_db: f64,
    pan: f64,
    fade_in: u64,
    fade_out: u64,
    mute: bool,
    solo: bool,
    visible: bool,
    offset: i64,
}

#[derive(Serialize)]
struct DocumentJson {
    next_track_id: u64,
    tracks: Vec<TrackJson>,
}

#[derive(Serialize)]
struct PanelsJson {
    toolbar: bool,
    track_list: bool,
    inspector: bool,
    transport: bool,
    status: bool,
}

#[derive(Serialize)]
struct ViewJson {
    pixels_per_second: f64,
    view_start: f64,
    panels: PanelsJson,
    track_list_width: f64,
    inspector_width: f64,
}

#[derive(Serialize)]
struct ProjectJson {
    schema_version: u32,
    sources: Vec<SourceJson>,
    document: DocumentJson,
    view: ViewJson,
}

#[derive(Serialize)]
struct VersionJson {
    next_track_id: u64,
    tracks: Vec<String>,
}

#[derive(Serialize)]
struct HistoryJson {
    tracks: BTreeMap<String, TrackJson>,
    versions: Vec<VersionJson>,
    current: usize,
}

fn role_name(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Karaoke => "Karaoke",
        TrackRole::OriginalMix => "OriginalMix",
        TrackRole::OriginalVocal => "OriginalVocal",
        TrackRole::CoverVocal => "CoverVocal",
    }
}

fn role_from_name(name: &str) -> Option<TrackRole> {
    match name {
        "Karaoke" => Some(TrackRole::Karaoke),
        "OriginalMix" => Some(TrackRole::OriginalMix),
        "OriginalVocal" => Some(TrackRole::OriginalVocal),
        "CoverVocal" => Some(TrackRole::CoverVocal),
        _ => None,
    }
}

fn track_json(track: &Track) -> TrackJson {
    TrackJson {
        id: track.id.0,
        role: role_name(track.role),
        source: track.source.to_string(),
        name: track.name.clone(),
        volume_db: track.volume_db,
        pan: track.pan,
        fade_in: track.fade_in,
        fade_out: track.fade_out,
        mute: track.mute,
        solo: track.solo,
        visible: track.visible,
        offset: track.offset,
    }
}

fn document_json(document: &Document) -> DocumentJson {
    DocumentJson {
        next_track_id: document.next_track_id().0,
        tracks: document
            .tracks()
            .iter()
            .map(|track| track_json(track))
            .collect(),
    }
}

/// `project.json` のバイト列。 ドキュメントの数値は有限である (NaN と無限大は JSON に書けない) ことを前提にする。
pub(crate) fn encode_project(data: &ProjectData, schema_version: u32) -> Option<Vec<u8>> {
    let view = &data.view;
    let json = ProjectJson {
        schema_version,
        sources: data
            .sources
            .iter()
            .map(|source| SourceJson {
                hash: source.hash.to_string(),
                path: source.path.to_string_lossy().into_owned(),
                sample_rate: source.sample_rate,
                channels: source.channels,
                frames: source.frames,
            })
            .collect(),
        document: document_json(&data.document),
        view: ViewJson {
            pixels_per_second: view.pixels_per_second,
            view_start: view.view_start,
            panels: PanelsJson {
                toolbar: view.panels.toolbar,
                track_list: view.panels.track_list,
                inspector: view.panels.inspector,
                transport: view.panels.transport,
                status: view.panels.status,
            },
            track_list_width: view.track_list_width,
            inspector_width: view.inspector_width,
        },
    };
    serde_json::to_vec_pretty(&json).ok()
}

/// `history.bin` のバイト列 (ヘッダーと JSON)。 同じ内容のトラックは `tracks` に 1 回だけ書く。
pub(crate) fn encode_history(history: &HistoryData, schema_version: u32) -> Option<Vec<u8>> {
    let mut tracks: BTreeMap<String, TrackJson> = BTreeMap::new();
    let mut versions = Vec::with_capacity(history.versions.len());
    for document in &history.versions {
        let mut keys = Vec::with_capacity(document.tracks().len());
        for track in document.tracks() {
            let json = track_json(track);
            // トラックのハッシュ: そのトラックの JSON (compact) の UTF-8 のバイト列の blake3
            let key = blake3::hash(&serde_json::to_vec(&json).ok()?)
                .to_hex()
                .to_string();
            tracks.entry(key.clone()).or_insert(json);
            keys.push(key);
        }
        versions.push(VersionJson {
            next_track_id: document.next_track_id().0,
            tracks: keys,
        });
    }
    let json = HistoryJson {
        tracks,
        versions,
        current: history.current,
    };
    let body = serde_json::to_vec(&json).ok()?;
    let mut bytes = Vec::with_capacity(HISTORY_HEADER_LEN + body.len());
    bytes.extend_from_slice(HISTORY_MAGIC);
    bytes.extend_from_slice(&schema_version.to_le_bytes());
    bytes.extend_from_slice(&body);
    Some(bytes)
}

// ---- 読む側 ----

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object()?.get(key)
}

fn string_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    field(value, key)?.as_str()
}

fn bool_field(value: &Value, key: &str) -> Option<bool> {
    field(value, key)?.as_bool()
}

/// 数 (整数の形でも小数の形でも) として読む。
fn f64_field(value: &Value, key: &str) -> Option<f64> {
    let number = field(value, key)?;
    if number.is_number() {
        number.as_f64()
    } else {
        None
    }
}

/// 整数の形 (`1.0` や `1e2` でない) で 64 bit 符号付き整数に収まる値として読む。
fn i64_field(value: &Value, key: &str) -> Option<i64> {
    field(value, key)?.as_i64()
}

fn u64_field(value: &Value, key: &str) -> Option<u64> {
    field(value, key)?.as_u64()
}

fn array_field<'a>(value: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    field(value, key)?.as_array()
}

/// `project.json` の全体を読む。 範囲の外の値は範囲の端にする。
pub(crate) fn parse_project(value: &Value) -> Option<ProjectData> {
    let sources = parse_sources(field(value, "sources")?)?;
    let document_value = field(value, "document")?;
    let document = parse_document(document_value, &sources)?;
    let view = parse_view(field(value, "view")?)?;
    Some(ProjectData {
        sources,
        document,
        view,
    })
}

fn parse_sources(value: &Value) -> Option<Vec<Source>> {
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for item in value.as_array()? {
        let hash = SourceHash::from_hex(string_field(item, "hash")?)?;
        let path = PathBuf::from(string_field(item, "path")?);
        let sample_rate = u64_field(item, "sample_rate")?;
        let channels = u64_field(item, "channels")?;
        let frames = u64_field(item, "frames")?;
        if !(SAMPLE_RATE_MIN..=SAMPLE_RATE_MAX).contains(&sample_rate)
            || !(1..=2).contains(&channels)
            || frames < 1
            || !seen.insert(hash)
        {
            return None;
        }
        sources.push(Source {
            hash,
            path,
            sample_rate: u32::try_from(sample_rate).ok()?,
            channels: u16::try_from(channels).ok()?,
            frames,
        });
    }
    Some(sources)
}

fn parse_document(value: &Value, sources: &[Source]) -> Option<Document> {
    let next_track_id = i64_field(value, "next_track_id")?;
    let mut tracks = Vec::new();
    for item in array_field(value, "tracks")? {
        tracks.push(Arc::new(parse_track(item, sources)?));
    }
    build_document(next_track_id, tracks)
}

/// 識別子が重ならず、`next_track_id` が 1 以上で最大の識別子より大きいときだけ作る。
fn build_document(next_track_id: i64, tracks: Vec<Arc<Track>>) -> Option<Document> {
    let next_track_id = u64::try_from(next_track_id).ok().filter(|id| *id >= 1)?;
    let mut ids = HashSet::new();
    for track in &tracks {
        if !ids.insert(track.id) || track.id.0 >= next_track_id {
            return None;
        }
    }
    Some(Document::from_parts(tracks, TrackId(next_track_id)))
}

/// トラック 1 つを読む。 ソースが `sources` になければ `None`。 範囲の外の値は、そのソースの範囲の端にする。
fn parse_track(value: &Value, sources: &[Source]) -> Option<Track> {
    let id = u64::try_from(i64_field(value, "id")?)
        .ok()
        .filter(|id| *id >= 1)?;
    let role = role_from_name(string_field(value, "role")?)?;
    let source_hash = SourceHash::from_hex(string_field(value, "source")?)?;
    let source = sources.iter().find(|source| source.hash == source_hash)?;
    let name = string_field(value, "name")?;
    if name.is_empty() {
        return None;
    }
    let volume_db = f64_field(value, "volume_db")?;
    let pan = f64_field(value, "pan")?;
    let fade_in = i64_field(value, "fade_in")?;
    let fade_out = i64_field(value, "fade_out")?;
    let offset = i64_field(value, "offset")?;
    let offset_limit = OFFSET_LIMIT_SECONDS * i64::from(source.sample_rate);
    Some(Track {
        id: TrackId(id),
        role,
        source: source_hash,
        name: name.to_string(),
        volume_db: volume_db.clamp(VOLUME_DB_MIN, VOLUME_DB_MAX),
        pan: pan.clamp(PAN_MIN, PAN_MAX),
        fade_in: clamp_fade(fade_in, source.frames),
        fade_out: clamp_fade(fade_out, source.frames),
        mute: bool_field(value, "mute")?,
        solo: bool_field(value, "solo")?,
        visible: bool_field(value, "visible")?,
        offset: offset.clamp(-offset_limit, offset_limit),
    })
}

/// フェードの長さを 0 以上 `frames` 以下にする。
fn clamp_fade(samples: i64, frames: u64) -> u64 {
    u64::try_from(samples).map_or(0, |samples| samples.min(frames))
}

fn parse_view(value: &Value) -> Option<ViewSettings> {
    let panels = field(value, "panels")?;
    let view = ViewSettings {
        pixels_per_second: f64_field(value, "pixels_per_second")?,
        view_start: f64_field(value, "view_start")?,
        panels: PanelVisibility {
            toolbar: bool_field(panels, "toolbar")?,
            track_list: bool_field(panels, "track_list")?,
            inspector: bool_field(panels, "inspector")?,
            transport: bool_field(panels, "transport")?,
            status: bool_field(panels, "status")?,
        },
        track_list_width: f64_field(value, "track_list_width")?,
        inspector_width: f64_field(value, "inspector_width")?,
    };
    Some(view.clamped())
}

/// `history.bin` の JSON を読む。 `sources` は `project.json` のもの。
/// 版・トラックの不正、`current` の範囲外、`tracks` にないハッシュへの参照は `None`。
pub(crate) fn parse_history(value: &Value, sources: &[Source]) -> Option<HistoryData> {
    let track_values = field(value, "tracks")?.as_object()?;
    let version_values = array_field(value, "versions")?;
    let current = usize::try_from(u64_field(value, "current")?).ok()?;
    if current >= version_values.len() {
        return None;
    }
    // 同じトラックを参照する版どうしは、読んだ `Arc` を共有する
    let mut parsed: HashMap<&str, Arc<Track>> = HashMap::new();
    let mut versions = Vec::with_capacity(version_values.len());
    for version in version_values {
        let next_track_id = i64_field(version, "next_track_id")?;
        let mut tracks = Vec::new();
        for key in array_field(version, "tracks")? {
            let key = key.as_str()?;
            let track = match parsed.get(key) {
                Some(track) => track.clone(),
                None => {
                    let track = Arc::new(parse_track(track_values.get(key)?, sources)?);
                    parsed.insert(key, track.clone());
                    track
                }
            };
            tracks.push(track);
        }
        versions.push(build_document(next_track_id, tracks)?);
    }
    Some(HistoryData { versions, current })
}
