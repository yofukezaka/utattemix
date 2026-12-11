//! `project.json` と `history.bin` の JSON の形。 書く側と読む側は、同じ 1 組の型定義 (`Serialize` と `Deserialize` の
//! 両方を持つ所有する型) を使う。 読む側は `Value` を経由して型へ変換し (`&Value` を `Deserializer` として読む)、範囲の確認と
//! 範囲の端への切り詰めをモデルへの変換で行う。 欠けたキーは不正にするため、`Option` と `#[serde(default)]` は使わず、
//! 未知のキーは無視するため `#[serde(deny_unknown_fields)]` も使わない (ADR 0012)。 不正な値は `None` にし、種類の判定は
//! 呼び出し側が行う。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;

use serde::de::value::MapAccessDeserializer;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use vox_model::{
    Document, FrameCount, FrameOffset, PAN_MAX, PAN_MIN, PanelVisibility, Seconds, Source,
    SourceHash, Track, TrackId, TrackRole, VOLUME_DB_MAX, VOLUME_DB_MIN, ViewSettings,
};

use crate::project::{HistoryData, ProjectData};

/// `history.bin` の先頭の 8 バイト。
pub(crate) const HISTORY_MAGIC: &[u8; 8] = b"VOXHIST1";
/// `history.bin` のヘッダー (マジック 8 バイトとスキーマバージョン 4 バイト) の長さ。
pub(crate) const HISTORY_HEADER_LEN: usize = 12;

/// `sources[].sample_rate` の下限と上限 (f003 の受け付ける範囲)。
const SAMPLE_RATE_MIN: u64 = 8000;
const SAMPLE_RATE_MAX: u64 = 384_000;

// ---- 型定義 (書く側と読む側で共通) ----
//
// フィールドの宣言順がファイルのキーの順になる。 `#[serde(deserialize_with = ...)]` は、構造体のフィールドが
// 配列 (値を位置で並べたもの) からも読めてしまうのを防ぎ、JSON のオブジェクトだけを受け付けるためのもの。

#[derive(Serialize, Deserialize)]
struct SourceJson {
    hash: String,
    path: String,
    sample_rate: u64,
    channels: u64,
    frames: u64,
}

/// `history.bin` のトラックのハッシュは、この型の JSON (整形なし) のバイト列から求める。
#[derive(Serialize, Deserialize)]
struct TrackJson {
    id: i64,
    role: String,
    source: String,
    name: String,
    volume_db: f64,
    pan: f64,
    fade_in: i64,
    fade_out: i64,
    mute: bool,
    solo: bool,
    visible: bool,
    offset: i64,
}

#[derive(Serialize, Deserialize)]
struct DocumentJson {
    next_track_id: i64,
    #[serde(deserialize_with = "objects")]
    tracks: Vec<TrackJson>,
}

#[derive(Serialize, Deserialize)]
struct PanelsJson {
    toolbar: bool,
    track_list: bool,
    inspector: bool,
    transport: bool,
    status: bool,
}

#[derive(Serialize, Deserialize)]
struct ViewJson {
    pixels_per_second: f64,
    view_start: f64,
    #[serde(deserialize_with = "object")]
    panels: PanelsJson,
    track_list_width: f64,
    inspector_width: f64,
}

#[derive(Serialize, Deserialize)]
struct ProjectJson {
    /// 読む側でも必須のキーにしてよい。 `read_project` が先に `schema_version` を確かめ、移行が関数を適用するたびに
    /// 上書きするので、変換の時点で必ず 1 以上・現在の版以下の整数がある。
    schema_version: u32,
    #[serde(deserialize_with = "objects")]
    sources: Vec<SourceJson>,
    #[serde(deserialize_with = "object")]
    document: DocumentJson,
    #[serde(deserialize_with = "object")]
    view: ViewJson,
}

#[derive(Serialize, Deserialize)]
struct VersionJson {
    next_track_id: i64,
    tracks: Vec<String>,
}

/// `history.bin` の JSON。 `T` は `tracks` の値の型で、書く側は `TrackJson`、読む側は `Value` にする。
/// 読む側が `Value` にするのは、どの版も参照しない項目を検査しないため (参照される項目だけを `TrackJson` に変換する)。
#[derive(Serialize, Deserialize)]
struct HistoryJson<T> {
    tracks: BTreeMap<String, T>,
    #[serde(deserialize_with = "objects")]
    versions: Vec<VersionJson>,
    current: u64,
}

// ---- JSON のオブジェクトだけを受け付ける ----

/// JSON のオブジェクトだけから読める `T`。 derive した構造体は、`Value` の配列 (値を位置で並べたもの) からも
/// 読めてしまうため、オブジェクトであることを先に確かめる (`Value::deserialize_map` は配列を拒む)。
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
    type Value = Object<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Object<T>, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map)).map(Object)
    }
}

/// `#[serde(deserialize_with = "object")]`: フィールドを JSON のオブジェクトだけから読む。
fn object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Object::<T>::deserialize(deserializer).map(|object| object.0)
}

/// `#[serde(deserialize_with = "objects")]`: フィールドを、JSON のオブジェクトだけを要素とする配列から読む。
fn objects<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let items = Vec::<Object<T>>::deserialize(deserializer)?;
    Ok(items.into_iter().map(|item| item.0).collect())
}

/// `value` を JSON のオブジェクトから `T` に読む。 配列・オブジェクト以外・型の違い・欠けたキーは `None`。
/// `&Value` は `Deserializer` を実装していて、`deserialize_map` がオブジェクト以外を拒むため、読む前に `Value` を複製しない
/// (`serde_json-1.0.157\src\value\de.rs` の 817 行と 999-1007 行)。
fn from_object<'a, T: Deserialize<'a>>(value: &'a Value) -> Option<T> {
    Object::<T>::deserialize(value).ok().map(|object| object.0)
}

// ---- 書く側 ----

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

/// 64 bit 符号付き整数に収まらない識別子とフェードの長さは書けない (`None`)。
fn track_json(track: &Track) -> Option<TrackJson> {
    Some(TrackJson {
        id: i64::try_from(track.id.0).ok()?,
        role: role_name(track.role).to_string(),
        source: track.source.to_string(),
        name: track.name.clone(),
        volume_db: track.volume_db,
        pan: track.pan,
        fade_in: i64::try_from(track.fade_in.0).ok()?,
        fade_out: i64::try_from(track.fade_out.0).ok()?,
        mute: track.mute,
        solo: track.solo,
        visible: track.visible,
        offset: track.offset.0,
    })
}

/// `history.bin` のトラックのハッシュ: そのトラックの JSON (整形なし) の UTF-8 のバイト列の blake3。
fn track_hash(json: &TrackJson) -> Option<String> {
    Some(
        blake3::hash(&serde_json::to_vec(json).ok()?)
            .to_hex()
            .to_string(),
    )
}

fn document_json(document: &Document) -> Option<DocumentJson> {
    Some(DocumentJson {
        next_track_id: i64::try_from(document.next_track_id().0).ok()?,
        tracks: document
            .tracks()
            .iter()
            .map(|track| track_json(track))
            .collect::<Option<Vec<_>>>()?,
    })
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
                sample_rate: u64::from(source.sample_rate),
                channels: u64::from(source.channels),
                frames: source.frames.0,
            })
            .collect(),
        document: document_json(&data.document)?,
        view: ViewJson {
            pixels_per_second: view.pixels_per_second,
            view_start: view.view_start.0,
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
            let json = track_json(track)?;
            let key = track_hash(&json)?;
            tracks.entry(key.clone()).or_insert(json);
            keys.push(key);
        }
        versions.push(VersionJson {
            next_track_id: i64::try_from(document.next_track_id().0).ok()?,
            tracks: keys,
        });
    }
    let json = HistoryJson {
        tracks,
        versions,
        current: u64::try_from(history.current).ok()?,
    };
    let body = serde_json::to_vec(&json).ok()?;
    let mut bytes = Vec::with_capacity(HISTORY_HEADER_LEN + body.len());
    bytes.extend_from_slice(HISTORY_MAGIC);
    bytes.extend_from_slice(&schema_version.to_le_bytes());
    bytes.extend_from_slice(&body);
    Some(bytes)
}

// ---- 読む側 ----

/// `project.json` の全体を読む。 範囲の外の値は範囲の端にする。
pub(crate) fn parse_project(value: &Value) -> Option<ProjectData> {
    let json: ProjectJson = from_object(value)?;
    let sources = sources_from_json(&json.sources)?;
    let document = document_from_json(&json.document, &sources)?;
    let view = view_from_json(&json.view);
    Some(ProjectData {
        sources,
        document,
        view,
    })
}

fn sources_from_json(items: &[SourceJson]) -> Option<Vec<Source>> {
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for item in items {
        let hash = SourceHash::from_hex(&item.hash)?;
        if !(SAMPLE_RATE_MIN..=SAMPLE_RATE_MAX).contains(&item.sample_rate)
            || !(1..=2).contains(&item.channels)
            || item.frames < 1
            || !seen.insert(hash)
        {
            return None;
        }
        sources.push(Source {
            hash,
            path: PathBuf::from(&item.path),
            sample_rate: u32::try_from(item.sample_rate).ok()?,
            channels: u16::try_from(item.channels).ok()?,
            frames: FrameCount(item.frames),
        });
    }
    Some(sources)
}

fn document_from_json(json: &DocumentJson, sources: &[Source]) -> Option<Document> {
    let mut tracks = Vec::new();
    for item in &json.tracks {
        tracks.push(Arc::new(track_from_json(item, sources)?));
    }
    build_document(json.next_track_id, tracks)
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
fn track_from_json(json: &TrackJson, sources: &[Source]) -> Option<Track> {
    let id = u64::try_from(json.id).ok().filter(|id| *id >= 1)?;
    let role = role_from_name(&json.role)?;
    let source_hash = SourceHash::from_hex(&json.source)?;
    let source = sources.iter().find(|source| source.hash == source_hash)?;
    if json.name.is_empty() {
        return None;
    }
    let offset_limit = FrameOffset::limit(source.sample_rate);
    Some(Track {
        id: TrackId(id),
        role,
        source: source_hash,
        name: json.name.clone(),
        volume_db: json.volume_db.clamp(VOLUME_DB_MIN, VOLUME_DB_MAX),
        pan: json.pan.clamp(PAN_MIN, PAN_MAX),
        fade_in: clamp_fade(json.fade_in, source.frames),
        fade_out: clamp_fade(json.fade_out, source.frames),
        mute: json.mute,
        solo: json.solo,
        visible: json.visible,
        offset: FrameOffset(json.offset).clamp(FrameOffset(-offset_limit.0), offset_limit),
        analysis: None,
    })
}

/// フェードの長さを 0 以上 `frames` 以下にする。
fn clamp_fade(samples: i64, frames: FrameCount) -> FrameCount {
    FrameCount(u64::try_from(samples).map_or(0, |samples| samples.min(frames.0)))
}

fn view_from_json(json: &ViewJson) -> ViewSettings {
    ViewSettings {
        pixels_per_second: json.pixels_per_second,
        view_start: Seconds(json.view_start),
        panels: PanelVisibility {
            toolbar: json.panels.toolbar,
            track_list: json.panels.track_list,
            inspector: json.panels.inspector,
            transport: json.panels.transport,
            status: json.panels.status,
        },
        track_list_width: json.track_list_width,
        inspector_width: json.inspector_width,
    }
    .clamped()
}

/// `history.bin` の JSON を読む。 `sources` は `project.json` のもの。
/// 版・トラックの不正、`current` の範囲外、`tracks` にないハッシュへの参照は `None`。
/// どの版も参照しない `tracks` の項目は検査しない。
pub(crate) fn parse_history(value: &Value, sources: &[Source]) -> Option<HistoryData> {
    let json: HistoryJson<Value> = from_object(value)?;
    let current = usize::try_from(json.current).ok()?;
    if current >= json.versions.len() {
        return None;
    }
    // 同じトラックを参照する版どうしは、読んだ `Arc` を共有する
    let mut parsed: HashMap<&str, Arc<Track>> = HashMap::new();
    let mut versions = Vec::with_capacity(json.versions.len());
    for version in &json.versions {
        let mut tracks = Vec::new();
        for key in &version.tracks {
            let track = match parsed.get(key.as_str()) {
                Some(track) => track.clone(),
                None => {
                    let track_json: TrackJson = from_object(json.tracks.get(key)?)?;
                    let track = Arc::new(track_from_json(&track_json, sources)?);
                    parsed.insert(key, track.clone());
                    track
                }
            };
            tracks.push(track);
        }
        versions.push(build_document(version.next_track_id, tracks)?);
    }
    Some(HistoryData { versions, current })
}
