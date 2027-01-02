//! `project.json` と `history.bin` の JSON の形。 書く側と読む側は、同じ 1 組の型定義 (`Serialize` と `Deserialize` の
//! 両方を持つ所有する型) を使う。 読む側は `Value` を経由して型へ変換し (`&Value` を `Deserializer` として読む)、範囲の確認と
//! 範囲の端への切り詰めをモデルへの変換で行う。 欠けたキーは不正にするため、`#[serde(default)]` は使わず、`Option` の
//! フィールドは `deserialize_with` を付けて (キーが欠けたら `Option` でも誤りにして) 読む。 未知のキーは無視するため
//! `#[serde(deny_unknown_fields)]` も使わない (ADR 0012)。 不正な値は `None` にし、種類の判定は呼び出し側が行う。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;

use serde::de::value::MapAccessDeserializer;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use vox_model::{
    AlignmentOutcome, AnalysisHash, AutoPitchRecord, BeatResolution, Cents, CurveOverride,
    CurveSpan, Document, Estimated, ExpressionTag, FrameCount, FrameOffset, GeneratedFrom,
    KeyChoice, KeyMode, Layered, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, MusicalKey, Note, NoteId,
    NoteMatch, NoteMatches, OutputSpan, PAN_MAX, PAN_MIN, PanelVisibility, Phrase, PitchMarksHash,
    Seconds, SongAlignmentFound, SongAlignmentRecord, SongKey, SongMap, SongMapPoint, SongTempo,
    Source, SourceFrame, SourceHash, SourceRange, TempoOrigin, TempoSection, TempoSections,
    TimeSignature, TimingLayers, TimingRecord, Track, TrackCorrection, TrackFrame, TrackId,
    TrackKey, TrackRole, TransposeSemitones, VOLUME_DB_MAX, VOLUME_DB_MIN, ViewSettings,
    VocalAlignment, VocalAnalysis,
};

use crate::project::{HistoryData, ProjectData};

/// `history.bin` の先頭の 8 バイト。
pub(crate) const HISTORY_MAGIC: &[u8; 8] = b"VOXHIST1";
/// `history.bin` のヘッダー (マジック 8 バイトとスキーマバージョン 4 バイト) の長さ。
pub(crate) const HISTORY_HEADER_LEN: usize = 12;

/// `vocal_alignments[].found.others` の数の上限。
const ALIGNMENT_OTHERS_MAX: usize = 2;

// ---- 型定義 (書く側と読む側で共通) ----
//
// フィールドの宣言順がファイルのキーの順になる。 `#[serde(deserialize_with = ...)]` は、構造体のフィールドが
// 配列 (値を位置で並べたもの) からも読めてしまうのを防ぎ、JSON のオブジェクトだけを受け付けるためのもの。

/// 分離で作った音源の印 (版 10)。 `from` の形と `model` が空でないことの検査は `sources_from_json`。
#[derive(Serialize, Deserialize)]
struct GeneratedJson {
    from: String,
    model: String,
}

#[derive(Serialize, Deserialize)]
struct SourceJson {
    hash: String,
    path: String,
    sample_rate: u64,
    channels: u64,
    frames: u64,
    /// 分離で作った音源の印 (版 10)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "required_option_object")]
    generated: Option<GeneratedJson>,
}

/// 常に `null` で書き、`null` だけを読む値 (`original`)。
/// キーが欠けたとき・`null` 以外のときは誤りになる。
struct Null;

impl Serialize for Null {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }
}

impl<'de> Deserialize<'de> for Null {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_unit(NullVisitor)
    }
}

struct NullVisitor;

impl Visitor<'_> for NullVisitor {
    type Value = Null;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("null")
    }

    fn visit_unit<E>(self) -> Result<Null, E> {
        Ok(Null)
    }
}

/// 出力上の範囲。
#[derive(Serialize, Deserialize)]
struct SpanJson {
    start: i64,
    len: i64,
}

/// タイミングの層。 `quantize` (自動の値) は版 9 から値を持ち、`original` は常に `null`。
#[derive(Serialize, Deserialize)]
struct TimingJson {
    #[serde(deserialize_with = "object")]
    base: SpanJson,
    #[serde(deserialize_with = "required_option_object")]
    quantize: Option<SpanJson>,
    original: Null,
    #[serde(deserialize_with = "required_option_object")]
    manual: Option<SpanJson>,
}

/// 値の層。 `auto` は `center` だけが `null` 以外を持てる (版 5)。 ほかの層の `auto` は `null` でなければ不正で、
/// `center.auto` の範囲の検査は `note_from_json` が行う。 キーは必須 (欠けたら誤り)。
#[derive(Serialize, Deserialize)]
struct LayerJson {
    base: f64,
    #[serde(deserialize_with = "required_option")]
    auto: Option<f64>,
    #[serde(deserialize_with = "required_option")]
    manual: Option<f64>,
}

#[derive(Serialize, Deserialize)]
struct NoteJson {
    id: i64,
    src_start: i64,
    src_end: i64,
    #[serde(deserialize_with = "object")]
    center: LayerJson,
    #[serde(deserialize_with = "object")]
    modulation_scale: LayerJson,
    #[serde(deserialize_with = "object")]
    drift_scale: LayerJson,
    #[serde(deserialize_with = "object")]
    gain_db: LayerJson,
    confidence: f64,
    tags: Vec<String>,
    #[serde(deserialize_with = "object")]
    timing: TimingJson,
    /// `null` か、描いた区間の配列。 区間は点の配列、点は `[元音源時刻, 相対値]` の 2 要素の配列。
    /// キーは必須 (欠けたら誤り)。 空の配列・不変条件を満たさない値は、モデルへの変換 (`note_from_json`) で不正にする。
    #[serde(deserialize_with = "required_option")]
    curve_override: Option<Vec<Vec<(i64, f64)>>>,
    muted: bool,
    /// 分割・結合でできた音符と、発音位置の修正で始まりか終わりが動いた音符なら真 (版 4)。 キーは必須。
    boundaries_edited: bool,
    /// 補正の保留の印 (版 6)。 キーは必須。 真は、`center.auto` を持ち、`center.manual` を持たず、手で直した音符のときだけ
    /// 許す (モデルへの変換 `note_from_json` が検査する)。
    pitch_correction_held: bool,
}

/// フレーズ。 `history.bin` のフレーズのハッシュは、この型の JSON (整形なし) のバイト列から求める。
#[derive(Serialize)]
struct PhraseJson {
    notes: Vec<NoteJson>,
}

/// `PhraseJson` の読む側の形。 JSON のオブジェクトだけから読むため、`PhraseJson` の `Deserialize` が経由する。
#[derive(Deserialize)]
struct PhraseFields {
    #[serde(deserialize_with = "objects")]
    notes: Vec<NoteJson>,
}

impl<'de> Deserialize<'de> for PhraseJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Object::<PhraseFields>::deserialize(deserializer).map(|fields| PhraseJson {
            notes: fields.0.notes,
        })
    }
}

/// トラックの解析結果。 `P` はフレーズの表し方で、`project.json` は `PhraseJson`、`history.bin` はフレーズのハッシュ。
#[derive(Serialize, Deserialize)]
struct AnalysisJson<P> {
    frames: String,
    next_note_id: i64,
    phrases: Vec<P>,
}

/// `history.bin` のトラックのハッシュは、この型 (`P` はフレーズのハッシュ) の JSON (整形なし) のバイト列から求める。
#[derive(Serialize, Deserialize)]
#[serde(bound(deserialize = "P: Deserialize<'de>"))]
struct TrackJson<P> {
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
    /// 開始位置を手で直した印 (版 8)。 キーは必須。
    offset_by_hand: bool,
    /// `オリジナルと一緒に動かす` (版 13)。 どの役割にも書く。 キーは必須。
    follows_original: bool,
    /// トラックのキー (版 8)。 `null` は曲のキーと同じ。 キーは必須。
    #[serde(deserialize_with = "required_option_object")]
    key: Option<KeyChoiceJson>,
    /// 手で決めた対応 (版 14)。 どの役割にも書く。 キーは必須。
    #[serde(deserialize_with = "objects")]
    note_matches: Vec<NoteMatchJson>,
    /// 解析結果のない (`null`) トラックでもキーは必須。
    #[serde(deserialize_with = "required_option_object")]
    analysis: Option<AnalysisJson<P>>,
}

/// 手で決めた対応の 1 行 (版 14)。 `partners` が空なら「対応させない」。 キーはすべて必須。
#[derive(Serialize, Deserialize)]
struct NoteMatchJson {
    note: i64,
    reference: i64,
    partners: Vec<i64>,
}

/// キーの `mode`。 小文字の `major` か `minor` だけを受け付ける。
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum KeyModeJson {
    Major,
    Minor,
}

/// キー。 `tonic` は 0 以上 11 以下の整数 (範囲の検査は `key_from_json`)。
#[derive(Serialize, Deserialize)]
struct KeyJson {
    tonic: u8,
    mode: KeyModeJson,
}

/// 手で選んだキー (版 8)。 `key` が `null` なら「キーなし」。
#[derive(Serialize, Deserialize)]
struct KeyChoiceJson {
    #[serde(deserialize_with = "required_option_object")]
    key: Option<KeyJson>,
}

/// 曲のキー (版 8)。 `detected` は可能性の高い順の 3 つのキー (数の検査は `song_key_from_json`)。
#[derive(Serialize, Deserialize)]
struct SongKeyJson {
    #[serde(deserialize_with = "required_option_objects")]
    detected: Option<Vec<KeyJson>>,
    #[serde(deserialize_with = "required_option_object")]
    manual: Option<KeyChoiceJson>,
}

/// テンポの起点 (版 8)。 `track` と `seconds` の片方だけが値を持つ。
#[derive(Serialize, Deserialize)]
struct TempoOriginJson {
    #[serde(deserialize_with = "required_option")]
    track: Option<i64>,
    #[serde(deserialize_with = "required_option")]
    seconds: Option<f64>,
}

/// テンポの区切り (版 8)。 最初の区切りだけ `start` が `null`。
#[derive(Serialize, Deserialize)]
struct TempoSectionJson {
    #[serde(deserialize_with = "required_option")]
    start: Option<f64>,
    bpm: f64,
    bar_start: f64,
    on_detected_beats: bool,
}

/// 曲のテンポ (版 8)。
#[derive(Serialize, Deserialize)]
struct TempoJson {
    #[serde(deserialize_with = "object")]
    origin: TempoOriginJson,
    #[serde(deserialize_with = "required_option_objects")]
    detected: Option<Vec<TempoSectionJson>>,
    #[serde(deserialize_with = "required_option_objects")]
    manual: Option<Vec<TempoSectionJson>>,
    time_signature: String,
}

/// タイミングの記録の細かさ (版 9)。 記録は `自動` を 16 分にするので、`auto` はない。
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ResolutionJson {
    Quarter,
    Eighth,
    EighthTriplet,
    Sixteenth,
    SixteenthTriplet,
}

/// タイミングの記録 (版 9)。
#[derive(Serialize, Deserialize)]
struct TimingRecordJson {
    #[serde(deserialize_with = "objects")]
    sections: Vec<TempoSectionJson>,
    resolution: ResolutionJson,
}

/// 自動補正の記録の 1 トラック分 (版 8。 `timing` は版 9)。
#[derive(Serialize, Deserialize)]
struct RecordKeyJson {
    track: i64,
    #[serde(deserialize_with = "required_option_object")]
    key: Option<KeyJson>,
    #[serde(deserialize_with = "required_option_object")]
    timing: Option<TimingRecordJson>,
}

/// 自動補正の記録。
#[derive(Serialize, Deserialize)]
struct AutoPitchJson {
    #[serde(deserialize_with = "objects")]
    keys: Vec<RecordKeyJson>,
    reanalyzed: bool,
}

/// 版の項目のうち、`next_track_id` と `tracks` でないもの。 `project.json` の `document` と `history.bin` の
/// `versions[]` は同じ 6 つを持つ。
struct SettingsJson {
    key: SongKeyJson,
    tempo: TempoJson,
    analyzed_karaoke: Option<i64>,
    auto_pitch: Option<AutoPitchJson>,
    transpose_semitones: Option<i64>,
    song_maps: Vec<SongMapJson>,
}

/// 曲の時間の対応 (版 13)。 `points` の要素は (原曲の秒、対応した後の秒) の 2 つで、キーはすべて必須。
/// 点の数と増え方の検査は `SongMap::new`。
#[derive(Serialize, Deserialize)]
struct SongMapJson {
    song: String,
    karaoke: String,
    points: Vec<(f64, f64)>,
}

#[derive(Serialize, Deserialize)]
struct DocumentJson {
    next_track_id: i64,
    #[serde(deserialize_with = "objects")]
    tracks: Vec<TrackJson<PhraseJson>>,
    /// 曲のキー (版 5。 判定値と手の値は版 8)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "object")]
    key: SongKeyJson,
    /// 曲のテンポ (版 8)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "object")]
    tempo: TempoJson,
    /// 判定に使ったカラオケ (版 8)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "required_option")]
    analyzed_karaoke: Option<i64>,
    /// 自動補正の記録 (版 5)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "required_option_object")]
    auto_pitch: Option<AutoPitchJson>,
    /// 移調量の手の値 (版 12)。 手で決めていなければ `null`。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "required_option")]
    transpose_semitones: Option<i64>,
    /// 曲の時間の対応 (版 13)。 キーは必須。
    #[serde(deserialize_with = "objects")]
    song_maps: Vec<SongMapJson>,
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

/// 歌い出しを試して見つけた合う位置 (版 8)。 秒はカラオケの開始位置に対する相対。
#[derive(Serialize, Deserialize)]
struct FoundJson {
    best: f64,
    others: Vec<f64>,
}

/// 歌い出しを試した結果の 1 件 (版 8)。 `found` が `null` は、合う位置がなかった。 キーは必須。
#[derive(Serialize, Deserialize)]
struct VocalAlignmentJson {
    track: i64,
    source: String,
    karaoke: i64,
    karaoke_source: String,
    original: f64,
    #[serde(deserialize_with = "required_option_object")]
    found: Option<FoundJson>,
}

/// 曲の位置合わせで合った位置 (版 13)。 秒は「組の開始位置 − カラオケの開始位置」。 キーはすべて必須。
#[derive(Serialize, Deserialize)]
struct SongFoundJson {
    position: f64,
    partial: bool,
    tempo_differs: bool,
}

/// 曲の位置合わせを試した結果の 1 件 (版 13)。 `found` が `null` は、合わなかった。 キーはすべて必須。
#[derive(Serialize, Deserialize)]
struct SongAlignmentJson {
    song: String,
    karaoke: String,
    original: f64,
    #[serde(deserialize_with = "required_option_object")]
    found: Option<SongFoundJson>,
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
    /// ピッチマークのファイルのハッシュ (64 桁の小文字の 16 進)。 欠けたキーは不正 (`default` を付けない)。
    pitch_marks: Vec<String>,
    /// 歌い出しを試した結果 (版 8)。
    #[serde(deserialize_with = "objects")]
    vocal_alignments: Vec<VocalAlignmentJson>,
    /// 曲の位置合わせを試した結果 (版 13)。
    #[serde(deserialize_with = "objects")]
    song_alignments: Vec<SongAlignmentJson>,
}

#[derive(Serialize, Deserialize)]
struct VersionJson {
    next_track_id: i64,
    tracks: Vec<String>,
    /// 曲のキー (版 5。 判定値と手の値は版 8)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "object")]
    key: SongKeyJson,
    /// 曲のテンポ (版 8)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "object")]
    tempo: TempoJson,
    /// 判定に使ったカラオケ (版 8)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "required_option")]
    analyzed_karaoke: Option<i64>,
    /// 自動補正の記録 (版 5)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "required_option_object")]
    auto_pitch: Option<AutoPitchJson>,
    /// 移調量の手の値 (版 12)。 キーは必須 (欠けたら誤り)。
    #[serde(deserialize_with = "required_option")]
    transpose_semitones: Option<i64>,
    /// 曲の時間の対応 (版 13)。 キーは必須。
    #[serde(deserialize_with = "objects")]
    song_maps: Vec<SongMapJson>,
}

/// `history.bin` の JSON。 `T` は `tracks` の値の型、`P` は `phrases` の値の型で、書く側は `TrackJson<String>` と
/// `PhraseJson`、読む側はどちらも `Value` にする。 読む側が `Value` にするのは、どの版も参照しない項目を検査しないため
/// (参照される項目だけを変換する)。
#[derive(Serialize, Deserialize)]
struct HistoryJson<T, P> {
    phrases: BTreeMap<String, P>,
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

/// `#[serde(deserialize_with = "required_option_objects")]`: `required_option` で、値があるときは JSON のオブジェクト
/// だけを要素とする配列を受け付ける。
fn required_option_objects<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let items = Option::<Vec<Object<T>>>::deserialize(deserializer)?;
    Ok(items.map(|items| items.into_iter().map(|item| item.0).collect()))
}

/// `#[serde(deserialize_with = "required_option")]`: `Option` のフィールドを、キーが欠けたら誤りにして読む。
/// (`deserialize_with` を付けると、serde は欠けたキーを `None` にせず誤りにする。 `null` は `None`。)
fn required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// `#[serde(deserialize_with = "required_option_object")]`: `required_option` で、値があるときは JSON のオブジェクトだけを受け付ける。
fn required_option_object<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<Object<T>>::deserialize(deserializer).map(|value| value.map(|object| object.0))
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
        TrackRole::OriginalKaraoke => "OriginalKaraoke",
        TrackRole::CoverVocal => "CoverVocal",
    }
}

fn role_from_name(name: &str) -> Option<TrackRole> {
    match name {
        "Karaoke" => Some(TrackRole::Karaoke),
        "OriginalMix" => Some(TrackRole::OriginalMix),
        "OriginalVocal" => Some(TrackRole::OriginalVocal),
        "OriginalKaraoke" => Some(TrackRole::OriginalKaraoke),
        "CoverVocal" => Some(TrackRole::CoverVocal),
        _ => None,
    }
}

fn tag_name(tag: ExpressionTag) -> &'static str {
    match tag {
        ExpressionTag::Vibrato => "Vibrato",
        ExpressionTag::Scoop => "Scoop",
        ExpressionTag::Fall => "Fall",
    }
}

/// 知らない名前は `None` (読むときは無視する)。
fn tag_from_name(name: &str) -> Option<ExpressionTag> {
    match name {
        "Vibrato" => Some(ExpressionTag::Vibrato),
        "Scoop" => Some(ExpressionTag::Scoop),
        "Fall" => Some(ExpressionTag::Fall),
        _ => None,
    }
}

fn layer_json(base: f64, auto: Option<f64>, manual: Option<f64>) -> LayerJson {
    LayerJson { base, auto, manual }
}

fn key_json(key: MusicalKey) -> KeyJson {
    KeyJson {
        tonic: key.tonic(),
        mode: match key.mode() {
            KeyMode::Major => KeyModeJson::Major,
            KeyMode::Minor => KeyModeJson::Minor,
        },
    }
}

fn key_choice_json(choice: KeyChoice) -> KeyChoiceJson {
    KeyChoiceJson {
        key: choice.key().map(key_json),
    }
}

fn sections_json(sections: &TempoSections) -> Vec<TempoSectionJson> {
    sections
        .as_slice()
        .iter()
        .map(|section| TempoSectionJson {
            start: section.start.map(|start| start.0),
            bpm: section.bpm,
            bar_start: section.bar_start.0,
            on_detected_beats: section.on_detected_beats,
        })
        .collect()
}

fn timing_record_json(record: &TimingRecord) -> TimingRecordJson {
    TimingRecordJson {
        sections: sections_json(record.sections()),
        resolution: match record.resolution() {
            BeatResolution::Quarter => ResolutionJson::Quarter,
            BeatResolution::Eighth => ResolutionJson::Eighth,
            BeatResolution::EighthTriplet => ResolutionJson::EighthTriplet,
            // `TimingRecord::new` が `Auto` を 16 分にする
            BeatResolution::Auto | BeatResolution::Sixteenth => ResolutionJson::Sixteenth,
            BeatResolution::SixteenthTriplet => ResolutionJson::SixteenthTriplet,
        },
    }
}

/// 64 bit 符号付き整数に収まらない識別子は書けない (`None`)。
fn auto_pitch_json(record: &AutoPitchRecord) -> Option<AutoPitchJson> {
    let keys = record
        .tracks
        .iter()
        .map(|(track, correction)| {
            Some(RecordKeyJson {
                track: i64::try_from(track.0).ok()?,
                key: correction.key.map(key_json),
                timing: correction.timing.as_ref().map(timing_record_json),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(AutoPitchJson {
        keys,
        reanalyzed: record.reanalyzed,
    })
}

/// テンポの起点が版の使うカラオケ (カラオケがなければ固定の秒) か。 違うものは、読む側 (`build_document`) が不正とし、
/// 書く側 (`settings_json`) は書かない。
fn origin_matches_used_karaoke(document: &Document) -> bool {
    match (document.tempo().origin, document.used_karaoke()) {
        (TempoOrigin::Track(track), Some(karaoke)) => track == karaoke.id,
        (TempoOrigin::Fixed(_), None) => true,
        _ => false,
    }
}

/// 64 bit 符号付き整数に収まらない識別子と、使うカラオケと違う起点は書けない (`None`)。
fn settings_json(document: &Document) -> Option<SettingsJson> {
    // 読む側が不正とするものは書かない。 書けなければ `None` を返し、保存を失敗にする
    if !origin_matches_used_karaoke(document) {
        return None;
    }
    let song_key = document.song_key();
    let tempo = document.tempo();
    let origin = match tempo.origin {
        TempoOrigin::Track(track) => TempoOriginJson {
            track: Some(i64::try_from(track.0).ok()?),
            seconds: None,
        },
        TempoOrigin::Fixed(seconds) => TempoOriginJson {
            track: None,
            seconds: Some(seconds.0),
        },
    };
    Some(SettingsJson {
        key: SongKeyJson {
            detected: song_key.detected.map(|keys| keys.map(key_json).into()),
            manual: song_key.manual.map(key_choice_json),
        },
        tempo: TempoJson {
            origin,
            detected: tempo.layers.detected.as_ref().map(sections_json),
            manual: tempo.layers.manual.as_ref().map(sections_json),
            time_signature: tempo.time_signature.name().to_string(),
        },
        analyzed_karaoke: match document.analyzed_karaoke() {
            Some(track) => Some(i64::try_from(track.0).ok()?),
            None => None,
        },
        auto_pitch: match document.auto_pitch() {
            Some(record) => Some(auto_pitch_json(record)?),
            None => None,
        },
        transpose_semitones: document
            .transpose_semitones()
            .map(|semitones| i64::from(semitones.get())),
        song_maps: document.song_maps().iter().map(song_map_json).collect(),
    })
}

/// `SongMap` の値は有限なので、そのまま書ける。
fn song_map_json(map: &SongMap) -> SongMapJson {
    SongMapJson {
        song: map.song().to_string(),
        karaoke: map.karaoke().to_string(),
        points: map
            .points()
            .iter()
            .map(|point| (point.source.0, point.mapped.0))
            .collect(),
    }
}

/// 長さが 0 の範囲 (読む側が不正とする) と、64 bit 符号付き整数に収まらない長さは書けない (`None`)。
fn span_json(span: OutputSpan) -> Option<SpanJson> {
    Some(SpanJson {
        start: span.start.0,
        len: i64::try_from(span.len.0).ok().filter(|len| *len >= 1)?,
    })
}

/// 補正の保留の印が不変条件を破っているか。 印が真で、`center.auto` が `None`、`center.manual` が値を持つ、
/// 手で直した音符 (`Note::is_hand_edited`) でない、のどれかなら真。 読む側 (`note_from_json`) は不正とし、
/// 書く側 (`note_json`) は書かない。
fn breaks_hold_invariant(note: &Note) -> bool {
    note.pitch_correction_held
        && (note.center.auto.is_none() || note.center.manual.is_some() || !note.is_hand_edited())
}

/// 64 bit 符号付き整数に収まらない識別子と元音源時刻、長さは書けない (`None`)。
fn note_json(note: &Note) -> Option<NoteJson> {
    // 読む側 (`note_from_json`) が不正とするものは書かない。 `center.auto` は有限で `center.base` ± 1200 セント以内、
    // ほかの層の `auto` は `None` だけ。 書けなければ `None` を返し、保存を失敗にする
    if let Some(auto) = note.center.auto
        && !(auto.0.is_finite()
            && note.center.base.0 - 1200.0 <= auto.0
            && auto.0 <= note.center.base.0 + 1200.0)
    {
        return None;
    }
    if note.modulation_scale.auto.is_some()
        || note.drift_scale.auto.is_some()
        || note.gain_db.auto.is_some()
    {
        return None;
    }
    if breaks_hold_invariant(note) {
        return None;
    }
    Some(NoteJson {
        id: i64::try_from(note.id.0).ok()?,
        src_start: i64::try_from(note.src.start.0).ok()?,
        src_end: i64::try_from(note.src.end.0).ok()?,
        center: layer_json(
            note.center.base.0,
            note.center.auto.map(|cents| cents.0),
            note.center.manual.map(|cents| cents.0),
        ),
        modulation_scale: layer_json(
            note.modulation_scale.base,
            note.modulation_scale.auto,
            note.modulation_scale.manual,
        ),
        drift_scale: layer_json(
            note.drift_scale.base,
            note.drift_scale.auto,
            note.drift_scale.manual,
        ),
        gain_db: layer_json(note.gain_db.base, note.gain_db.auto, note.gain_db.manual),
        confidence: note.confidence,
        tags: note
            .tags
            .iter()
            .map(|tag| tag_name(*tag).to_string())
            .collect(),
        timing: TimingJson {
            base: span_json(note.timing.base)?,
            quantize: match note.timing.quantize {
                Some(span) => Some(span_json(span)?),
                None => None,
            },
            original: Null,
            manual: match note.timing.manual {
                Some(span) => Some(span_json(span)?),
                None => None,
            },
        },
        curve_override: match &note.curve_override {
            Some(curve) => Some(
                curve
                    .spans()
                    .iter()
                    .map(|span| {
                        span.points()
                            .iter()
                            .map(|(frame, relative)| {
                                Some((i64::try_from(frame.0).ok()?, relative.0))
                            })
                            .collect::<Option<Vec<_>>>()
                    })
                    .collect::<Option<Vec<_>>>()?,
            ),
            None => None,
        },
        muted: note.muted,
        boundaries_edited: note.boundaries_edited,
        pitch_correction_held: note.pitch_correction_held,
    })
}

fn phrase_json(phrase: &Phrase) -> Option<PhraseJson> {
    Some(PhraseJson {
        notes: phrase
            .notes()
            .iter()
            .map(note_json)
            .collect::<Option<Vec<_>>>()?,
    })
}

/// フレーズの JSON (整形なし) の UTF-8 のバイト列の blake3 の 16 進。
fn phrase_hash(json: &PhraseJson) -> Option<String> {
    Some(
        blake3::hash(&serde_json::to_vec(json).ok()?)
            .to_hex()
            .to_string(),
    )
}

fn analysis_json<P>(
    analysis: &VocalAnalysis,
    mut phrase: impl FnMut(&Arc<Phrase>) -> Option<P>,
) -> Option<AnalysisJson<P>> {
    Some(AnalysisJson {
        frames: analysis.frames.to_string(),
        next_note_id: i64::try_from(analysis.next_note_id.0).ok()?,
        phrases: analysis
            .phrases
            .iter()
            .map(&mut phrase)
            .collect::<Option<Vec<_>>>()?,
    })
}

/// 64 bit 符号付き整数に収まらない識別子は書けない (`None`)。
fn note_matches_json(matches: &NoteMatches) -> Option<Vec<NoteMatchJson>> {
    let id = |value: u64| i64::try_from(value).ok();
    matches
        .rows()
        .iter()
        .map(|row| {
            Some(NoteMatchJson {
                note: id(row.note.0)?,
                reference: id(row.reference.0)?,
                partners: row
                    .partners
                    .iter()
                    .map(|partner| id(partner.0))
                    .collect::<Option<Vec<_>>>()?,
            })
        })
        .collect()
}

/// 64 bit 符号付き整数に収まらない識別子とフェードの長さは書けない (`None`)。 `phrase` はフレーズを `P` にする
/// (`project.json` は `PhraseJson`、`history.bin` はフレーズのハッシュ)。
fn track_json<P>(
    track: &Track,
    phrase: impl FnMut(&Arc<Phrase>) -> Option<P>,
) -> Option<TrackJson<P>> {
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
        offset_by_hand: track.offset_by_hand,
        follows_original: track.follows_original,
        key: match track.key {
            TrackKey::SameAsSong => None,
            TrackKey::Own(choice) => Some(key_choice_json(choice)),
        },
        note_matches: note_matches_json(&track.note_matches)?,
        analysis: match &track.analysis {
            Some(analysis) => Some(analysis_json(analysis, phrase)?),
            None => None,
        },
    })
}

/// `history.bin` のトラックのハッシュ: そのトラックの JSON (整形なし) の UTF-8 のバイト列の blake3。
fn track_hash(json: &TrackJson<String>) -> Option<String> {
    Some(
        blake3::hash(&serde_json::to_vec(json).ok()?)
            .to_hex()
            .to_string(),
    )
}

fn document_json(document: &Document) -> Option<DocumentJson> {
    let settings = settings_json(document)?;
    Some(DocumentJson {
        next_track_id: i64::try_from(document.next_track_id().0).ok()?,
        tracks: document
            .tracks()
            .iter()
            .map(|track| track_json(track, |phrase| phrase_json(phrase)))
            .collect::<Option<Vec<_>>>()?,
        key: settings.key,
        tempo: settings.tempo,
        analyzed_karaoke: settings.analyzed_karaoke,
        auto_pitch: settings.auto_pitch,
        transpose_semitones: settings.transpose_semitones,
        song_maps: settings.song_maps,
    })
}

/// 有限の秒。 非有限の値は JSON では `null` になって読めなくなるので、書く側も読む側も `None` にする。
fn finite_seconds(seconds: f64) -> Option<f64> {
    seconds.is_finite().then_some(seconds)
}

/// ほかの候補が 2 つを超える、秒が有限でない、識別子が `i64` に収まらない結果は書けない (`None`)。 読む側
/// (`vocal_alignments_from_json`) が不正とする残りの 2 つ (1 未満の識別子、組の重複) はここでは確かめない
/// (識別子はドキュメントのトラックのもので、組の重複は保持の場所が許さない)。
fn vocal_alignment_json(result: &VocalAlignment) -> Option<VocalAlignmentJson> {
    let found = match &result.outcome {
        AlignmentOutcome::NotFound => None,
        AlignmentOutcome::Found { best, others } => {
            if others.len() > ALIGNMENT_OTHERS_MAX {
                return None;
            }
            Some(FoundJson {
                best: finite_seconds(best.0)?,
                others: others
                    .iter()
                    .map(|other| finite_seconds(other.0))
                    .collect::<Option<Vec<_>>>()?,
            })
        }
    };
    Some(VocalAlignmentJson {
        track: i64::try_from(result.track.0).ok()?,
        source: result.source.to_string(),
        karaoke: i64::try_from(result.karaoke.0).ok()?,
        karaoke_source: result.karaoke_source.to_string(),
        original: finite_seconds(result.original.0)?,
        found,
    })
}

/// 秒が有限でない結果は書けない (`None`)。 曲の重複はここでは確かめない (保持の場所が許さない)。
fn song_alignment_json(record: &SongAlignmentRecord) -> Option<SongAlignmentJson> {
    let found = match record.found {
        Some(found) => Some(SongFoundJson {
            position: finite_seconds(found.position.0)?,
            partial: found.partial,
            tempo_differs: found.tempo_differs,
        }),
        None => None,
    };
    Some(SongAlignmentJson {
        song: record.song.to_string(),
        karaoke: record.karaoke.to_string(),
        original: finite_seconds(record.original.0)?,
        found,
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
            .map(|source| {
                let generated = match &source.generated {
                    // 読む側は空の `model` を拒むので、書かない
                    Some(generated) if generated.model.is_empty() => return None,
                    Some(generated) => Some(GeneratedJson {
                        from: generated.from.to_string(),
                        model: generated.model.clone(),
                    }),
                    None => None,
                };
                Some(SourceJson {
                    hash: source.hash.to_string(),
                    path: source.path.to_string_lossy().into_owned(),
                    sample_rate: u64::from(source.sample_rate),
                    channels: u64::from(source.channels),
                    frames: source.frames.0,
                    generated,
                })
            })
            .collect::<Option<Vec<_>>>()?,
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
        pitch_marks: data.pitch_marks.iter().map(ToString::to_string).collect(),
        vocal_alignments: data
            .vocal_alignments
            .iter()
            .map(vocal_alignment_json)
            .collect::<Option<Vec<_>>>()?,
        song_alignments: data
            .song_alignments
            .iter()
            .map(song_alignment_json)
            .collect::<Option<Vec<_>>>()?,
    };
    serde_json::to_vec_pretty(&json).ok()
}

/// `history.bin` のバイト列 (ヘッダーと JSON)。 同じ内容のフレーズとトラックは、`phrases` と `tracks` に 1 回だけ書く。
pub(crate) fn encode_history(history: &HistoryData, schema_version: u32) -> Option<Vec<u8>> {
    let mut phrases: BTreeMap<String, PhraseJson> = BTreeMap::new();
    // `Arc` が同じフレーズは、JSON にしてハッシュを求めるのを 1 回で済ませる (`history` が `Arc` を持つ間、ポインタは変わらない)
    let mut phrase_keys: HashMap<*const Phrase, String> = HashMap::new();
    let mut tracks: BTreeMap<String, TrackJson<String>> = BTreeMap::new();
    let mut versions = Vec::with_capacity(history.versions.len());
    for document in &history.versions {
        let mut keys = Vec::with_capacity(document.tracks().len());
        for track in document.tracks() {
            let json = track_json(track, |phrase| {
                let pointer = Arc::as_ptr(phrase);
                if let Some(key) = phrase_keys.get(&pointer) {
                    return Some(key.clone());
                }
                let json = phrase_json(phrase)?;
                let key = phrase_hash(&json)?;
                phrases.entry(key.clone()).or_insert(json);
                phrase_keys.insert(pointer, key.clone());
                Some(key)
            })?;
            let key = track_hash(&json)?;
            tracks.entry(key.clone()).or_insert(json);
            keys.push(key);
        }
        let settings = settings_json(document)?;
        versions.push(VersionJson {
            next_track_id: i64::try_from(document.next_track_id().0).ok()?,
            tracks: keys,
            key: settings.key,
            tempo: settings.tempo,
            analyzed_karaoke: settings.analyzed_karaoke,
            auto_pitch: settings.auto_pitch,
            transpose_semitones: settings.transpose_semitones,
            song_maps: settings.song_maps,
        });
    }
    let json = HistoryJson {
        phrases,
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

/// 音符の時刻が開始位置補正を含まなくなった保存形式の版。 これより前の版のファイルの音符の時刻は、開始位置補正を
/// 足した値で書かれているので、読み込みで、切り詰めた後の `offset` を引く (`track_from_json`)。
const OFFSET_FREE_NOTE_TIMING_VERSION: u32 = 7;

/// 自動の値 (`timing.quantize`) が値を持てる保存形式の版。 これより前の版のファイルは `null` だけが正しく、値があれば
/// 壊れたファイルとする (`track_from_json`)。
const QUANTIZE_VERSION: u32 = 9;

/// オリジナルボーカルが解析結果を持てる保存形式の版。 これより前の版のファイルは、歌ってみたボーカルだけが持てる。
const REFERENCE_ANALYSIS_VERSION: u32 = 11;

/// 版 `file_version` のファイルで、役割 `role` のトラックが解析結果を持てるか。
fn may_hold_analysis(role: TrackRole, file_version: u32) -> bool {
    match role {
        TrackRole::CoverVocal => true,
        TrackRole::OriginalVocal => file_version >= REFERENCE_ANALYSIS_VERSION,
        TrackRole::Karaoke | TrackRole::OriginalMix | TrackRole::OriginalKaraoke => false,
    }
}

/// 読み込みで音符の時刻から引く開始位置補正 (フレーム数)。 `file_version` は移行する前のファイルの版。
/// 版 7 以降のファイルは音符の時刻が開始位置補正を含まないので 0 を返す。
fn note_time_shift(file_version: u32, offset: FrameOffset) -> i64 {
    if file_version < OFFSET_FREE_NOTE_TIMING_VERSION {
        offset.0
    } else {
        0
    }
}

/// `project.json` の全体を読む。 範囲の外の値は範囲の端にする。 `file_version` は移行する前のファイルの版で、
/// 版 7 未満なら音符の時刻から開始位置補正を引く。
pub(crate) fn parse_project(value: &Value, file_version: u32) -> Option<ProjectData> {
    let json: ProjectJson = from_object(value)?;
    let sources = sources_from_json(&json.sources)?;
    let document = document_from_json(&json.document, &sources, file_version)?;
    let view = view_from_json(&json.view);
    let pitch_marks = pitch_marks_from_json(&json.pitch_marks)?;
    let vocal_alignments = vocal_alignments_from_json(&json.vocal_alignments)?;
    let song_alignments = song_alignments_from_json(&json.song_alignments)?;
    Some(ProjectData {
        sources,
        document,
        view,
        pitch_marks,
        vocal_alignments,
        song_alignments,
    })
}

/// `pitch_marks` の各要素を 64 桁の小文字の 16 進のハッシュにする。 そうでない要素と、同じ値が 2 回あるときは `None`。
fn pitch_marks_from_json(items: &[String]) -> Option<Vec<PitchMarksHash>> {
    let mut seen = HashSet::new();
    let mut hashes = Vec::with_capacity(items.len());
    for item in items {
        let hash = PitchMarksHash::from_hex(item)?;
        if !seen.insert(hash) {
            return None;
        }
        hashes.push(hash);
    }
    Some(hashes)
}

/// 歌い出しを試した結果を読む。 識別子が 1 未満、ハッシュが 64 桁の小文字の 16 進でない、秒が有限でない、ほかの候補が
/// 2 つを超える、(`track`、`source`) の組が 2 回あるときは `None`。 使ったカラオケが `sources` やトラックにあるかは
/// 確かめない (カラオケを消した後も結果は残る)。
fn vocal_alignments_from_json(items: &[VocalAlignmentJson]) -> Option<Vec<VocalAlignment>> {
    let track_id = |id: i64| u64::try_from(id).ok().filter(|id| *id >= 1).map(TrackId);
    let seconds = |value: f64| finite_seconds(value).map(Seconds);
    let mut seen = HashSet::new();
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        let track = track_id(item.track)?;
        let source = SourceHash::from_hex(&item.source)?;
        if !seen.insert((track, source)) {
            return None;
        }
        let outcome = match &item.found {
            Some(found) if found.others.len() > ALIGNMENT_OTHERS_MAX => return None,
            Some(found) => AlignmentOutcome::Found {
                best: seconds(found.best)?,
                others: found
                    .others
                    .iter()
                    .map(|other| seconds(*other))
                    .collect::<Option<Vec<_>>>()?,
            },
            None => AlignmentOutcome::NotFound,
        };
        results.push(VocalAlignment {
            track,
            source,
            karaoke: track_id(item.karaoke)?,
            karaoke_source: SourceHash::from_hex(&item.karaoke_source)?,
            original: seconds(item.original)?,
            outcome,
        });
    }
    Some(results)
}

/// 曲の位置合わせを試した結果を読む。 ハッシュが 64 桁の小文字の 16 進でない、秒が有限でない、同じ曲が 2 回あるときは
/// `None`。 曲やカラオケが `sources` やトラックにあるかは確かめない。
fn song_alignments_from_json(items: &[SongAlignmentJson]) -> Option<Vec<SongAlignmentRecord>> {
    let seconds = |value: f64| finite_seconds(value).map(Seconds);
    let mut seen = HashSet::new();
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        let song = SourceHash::from_hex(&item.song)?;
        if !seen.insert(song) {
            return None;
        }
        let found = match &item.found {
            Some(found) => Some(SongAlignmentFound {
                position: seconds(found.position)?,
                partial: found.partial,
                tempo_differs: found.tempo_differs,
            }),
            None => None,
        };
        results.push(SongAlignmentRecord {
            song,
            karaoke: SourceHash::from_hex(&item.karaoke)?,
            original: seconds(item.original)?,
            found,
        });
    }
    Some(results)
}

/// 版 `document` に曲の時間の対応を読んで置く。 ハッシュが 64 桁の小文字の 16 進でない、点が条件に合わない
/// (`SongMap::new`)、同じ曲が 2 回あるときは `None`。 曲やカラオケがその版にあるかは確かめない。
fn with_song_maps(mut document: Document, items: &[SongMapJson]) -> Option<Document> {
    let mut seen = HashSet::new();
    for item in items {
        let song = SourceHash::from_hex(&item.song)?;
        if !seen.insert(song) {
            return None;
        }
        let points = item
            .points
            .iter()
            .map(|(source, mapped)| SongMapPoint {
                source: Seconds(*source),
                mapped: Seconds(*mapped),
            })
            .collect();
        let map = SongMap::new(song, SourceHash::from_hex(&item.karaoke)?, points)?;
        document = document.with_song_map(map);
    }
    Some(document)
}

fn sources_from_json(items: &[SourceJson]) -> Option<Vec<Source>> {
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for item in items {
        let hash = SourceHash::from_hex(&item.hash)?;
        // `sources[].sample_rate` は f003 の受け付ける範囲。 `u32` に入らない値も範囲の外
        if !(u64::from(MIN_SAMPLE_RATE)..=u64::from(MAX_SAMPLE_RATE)).contains(&item.sample_rate)
            || !(1..=2).contains(&item.channels)
            || item.frames < 1
            || !seen.insert(hash)
        {
            return None;
        }
        // 知らないモデルの識別子は不正にしない (モデルの一覧が後で変わっても開けるようにする)
        let generated = match &item.generated {
            Some(generated) if generated.model.is_empty() => return None,
            Some(generated) => Some(GeneratedFrom {
                from: SourceHash::from_hex(&generated.from)?,
                model: generated.model.clone(),
            }),
            None => None,
        };
        sources.push(Source {
            hash,
            path: PathBuf::from(&item.path),
            sample_rate: u32::try_from(item.sample_rate).ok()?,
            channels: u16::try_from(item.channels).ok()?,
            frames: FrameCount(item.frames),
            generated,
        });
    }
    Some(sources)
}

fn document_from_json(
    json: &DocumentJson,
    sources: &[Source],
    file_version: u32,
) -> Option<Document> {
    let mut tracks = Vec::new();
    for item in &json.tracks {
        let track = track_from_json(item, sources, file_version, |phrase, shift| {
            Some(Arc::new(phrase_from_json(phrase, shift)?))
        })?;
        tracks.push(Arc::new(track));
    }
    let document = build_document(
        json.next_track_id,
        tracks,
        &json.key,
        &json.tempo,
        json.analyzed_karaoke,
        json.auto_pitch.as_ref(),
        json.transpose_semitones,
    )?;
    with_song_maps(document, &json.song_maps)
}

/// キーを読む。 `tonic` が 11 を超えるときは `None`。
fn key_from_json(json: &KeyJson) -> Option<MusicalKey> {
    let mode = match json.mode {
        KeyModeJson::Major => KeyMode::Major,
        KeyModeJson::Minor => KeyMode::Minor,
    };
    MusicalKey::new(json.tonic, mode)
}

fn key_choice_from_json(json: &KeyChoiceJson) -> Option<KeyChoice> {
    match &json.key {
        Some(key) => key_from_json(key).map(KeyChoice::Key),
        None => Some(KeyChoice::NoKey),
    }
}

/// 曲のキーを読む。 判定値のキーが 3 つでないとき、`tonic` が 11 を超えるキーがあるときは `None`。
fn song_key_from_json(json: &SongKeyJson) -> Option<SongKey> {
    let detected = match &json.detected {
        Some(keys) => {
            let keys = keys.iter().map(key_from_json).collect::<Option<Vec<_>>>()?;
            Some(<[MusicalKey; 3]>::try_from(keys).ok()?)
        }
        None => None,
    };
    let manual = match &json.manual {
        Some(choice) => Some(key_choice_from_json(choice)?),
        None => None,
    };
    Some(SongKey { detected, manual })
}

/// 区切りの列を読む。 外側の `Option` は不正 (`TempoSections::new` が拒む列)、内側の `Option` は値がない (`null`)。
fn sections_from_json(json: Option<&[TempoSectionJson]>) -> Option<Option<TempoSections>> {
    let Some(sections) = json else {
        return Some(None);
    };
    let sections = sections
        .iter()
        .map(|section| TempoSection {
            start: section.start.map(Seconds),
            bpm: section.bpm,
            bar_start: Seconds(section.bar_start),
            on_detected_beats: section.on_detected_beats,
        })
        .collect();
    TempoSections::new(sections).map(Some)
}

/// テンポを読む。 起点の `track` と `seconds` が両方値か両方 `null`、区切りの列が不正、知らない拍子のときは `None`。
/// 起点が版のトラックと合うかは `build_document` が確かめる。
fn tempo_from_json(json: &TempoJson) -> Option<SongTempo> {
    let origin = match (json.origin.track, json.origin.seconds) {
        (Some(track), None) => TempoOrigin::Track(TrackId(u64::try_from(track).ok()?)),
        (None, Some(seconds)) => TempoOrigin::Fixed(Seconds(seconds)),
        _ => return None,
    };
    Some(SongTempo {
        origin,
        layers: Estimated {
            detected: sections_from_json(json.detected.as_deref())?,
            manual: sections_from_json(json.manual.as_deref())?,
        },
        time_signature: TimeSignature::ALL
            .into_iter()
            .find(|signature| signature.name() == json.time_signature)?,
    })
}

/// タイミングの記録を読む。 区切りの列が不正なときは `None`。
fn timing_record_from_json(json: &TimingRecordJson) -> Option<TimingRecord> {
    let sections = sections_from_json(Some(&json.sections))??;
    let resolution = match json.resolution {
        ResolutionJson::Quarter => BeatResolution::Quarter,
        ResolutionJson::Eighth => BeatResolution::Eighth,
        ResolutionJson::EighthTriplet => BeatResolution::EighthTriplet,
        ResolutionJson::Sixteenth => BeatResolution::Sixteenth,
        ResolutionJson::SixteenthTriplet => BeatResolution::SixteenthTriplet,
    };
    Some(TimingRecord::new(sections, resolution))
}

/// 補正の記録を読む。 同じトラックが 2 回あるとき、キーかタイミングの記録が不正なときは `None`。 トラックは版になくてもよい。
fn auto_pitch_from_json(json: &AutoPitchJson) -> Option<AutoPitchRecord> {
    let mut tracks = BTreeMap::new();
    for entry in &json.keys {
        let track = TrackId(u64::try_from(entry.track).ok()?);
        let key = match &entry.key {
            Some(key) => Some(key_from_json(key)?),
            None => None,
        };
        let timing = match &entry.timing {
            Some(timing) => Some(timing_record_from_json(timing)?),
            None => None,
        };
        let correction = TrackCorrection { key, timing };
        if tracks.insert(track, correction).is_some() {
            return None;
        }
    }
    Some(AutoPitchRecord {
        tracks,
        reanalyzed: json.reanalyzed,
    })
}

/// 識別子が重ならず、`next_track_id` が 1 以上で最大の識別子より大きく、曲のキー・テンポ・補正の記録が正しく、
/// 移調量の手の値が範囲の中で、テンポの起点が版の使うカラオケ (カラオケがなければ固定の秒) のときだけ作る。
fn build_document(
    next_track_id: i64,
    tracks: Vec<Arc<Track>>,
    key: &SongKeyJson,
    tempo: &TempoJson,
    analyzed_karaoke: Option<i64>,
    auto_pitch: Option<&AutoPitchJson>,
    transpose_semitones: Option<i64>,
) -> Option<Document> {
    let key = song_key_from_json(key)?;
    let tempo = tempo_from_json(tempo)?;
    let analyzed_karaoke = match analyzed_karaoke {
        Some(track) => Some(TrackId(u64::try_from(track).ok()?)),
        None => None,
    };
    let auto_pitch = match auto_pitch {
        Some(record) => Some(auto_pitch_from_json(record)?),
        None => None,
    };
    // 範囲の外は、端に寄せずに不正とする。 手で決めた値を黙って変えないため
    let transpose_semitones = match transpose_semitones {
        Some(semitones) => Some(TransposeSemitones::new(i32::try_from(semitones).ok()?)?),
        None => None,
    };
    let next_track_id = u64::try_from(next_track_id).ok().filter(|id| *id >= 1)?;
    let mut ids = HashSet::new();
    for track in &tracks {
        if !ids.insert(track.id) || track.id.0 >= next_track_id {
            return None;
        }
    }
    let document = Document::from_parts(tracks, TrackId(next_track_id))
        .with_song_key(key)
        .with_tempo(tempo)
        .with_analyzed_karaoke(analyzed_karaoke)
        .with_auto_pitch(auto_pitch)
        .with_transpose_semitones(transpose_semitones);
    origin_matches_used_karaoke(&document).then_some(document)
}

/// 音符 1 つを読む。 識別子が 1 未満、`src_start` が `src_end` 以上、タイミングの `len` が 1 未満なら `None`。
/// 補正の保留の印が真で、`center.auto` が `null`・`center.manual` が値を持つ・手で直した音符でない、のどれかなら `None`。
/// `confidence` は 0.0 以上 1.0 以下にする。 揺れの倍率とドリフトの倍率の `base` は、読んだ値によらず 1.0 にする
/// (`scale_layer_from_json`)。 トラックの中での順序・重なり・識別子の重なり、ソースのフレーム数との
/// 比較は、トラック全体を見る `analysis_from_json` が行う。
/// `shift` は `timing` の各層の `start` から引くフレーム数 (版 7 未満のファイルの読み替え。 版 7 未満のファイルは
/// `quantize` を持たない)。
/// 引き算が `i64` に収まらないときは `None`。
fn note_from_json(json: &NoteJson, shift: i64) -> Option<Note> {
    let span = |span: &SpanJson| -> Option<OutputSpan> {
        Some(OutputSpan {
            start: TrackFrame(span.start.checked_sub(shift)?),
            len: FrameCount(u64::try_from(span.len).ok().filter(|len| *len >= 1)?),
        })
    };
    let src_start = u64::try_from(json.src_start).ok()?;
    let src_end = u64::try_from(json.src_end).ok()?;
    if src_start >= src_end {
        return None;
    }
    let center = &json.center;
    // `center.auto` は有限で、`center.base` から 1200 セント以内。 ほかの層の `auto` は `null` だけ
    if let Some(auto) = center.auto
        && !(auto.is_finite() && center.base - 1200.0 <= auto && auto <= center.base + 1200.0)
    {
        return None;
    }
    if json.modulation_scale.auto.is_some()
        || json.drift_scale.auto.is_some()
        || json.gain_db.auto.is_some()
    {
        return None;
    }
    let note = Note {
        id: NoteId(u64::try_from(json.id).ok().filter(|id| *id >= 1)?),
        src: SourceRange {
            start: SourceFrame(src_start),
            end: SourceFrame(src_end),
        },
        center: Layered {
            base: Cents(center.base),
            auto: center.auto.map(Cents),
            manual: center.manual.map(Cents),
        },
        modulation_scale: scale_layer_from_json(&json.modulation_scale),
        drift_scale: scale_layer_from_json(&json.drift_scale),
        gain_db: Layered {
            base: json.gain_db.base,
            auto: None,
            manual: json.gain_db.manual,
        },
        confidence: json.confidence.clamp(0.0, 1.0),
        tags: json
            .tags
            .iter()
            .filter_map(|name| tag_from_name(name))
            .collect::<BTreeSet<_>>(),
        timing: TimingLayers {
            base: span(&json.timing.base)?,
            quantize: match &json.timing.quantize {
                Some(quantize) => Some(span(quantize)?),
                None => None,
            },
            manual: match &json.timing.manual {
                Some(manual) => Some(span(manual)?),
                None => None,
            },
        },
        muted: json.muted,
        curve_override: curve_override_from_json(json, src_start, src_end)?,
        boundaries_edited: json.boundaries_edited,
        pitch_correction_held: json.pitch_correction_held,
    };
    (!breaks_hold_invariant(&note)).then_some(note)
}

/// 描いたカーブを読む。 外側の `Option` は不正 (`None`)、内側の `Option` は描いていない (`null`)。
/// 空の配列、点が 2 つ未満の区間、元音源時刻が 0 未満か狭義に増えない区間、`src` の範囲 (`src_start` 以上
/// `src_end` 未満) の外の点、区間が重なるか接する列は不正にする (検査は `CurveSpan::new` と `CurveOverride::new`)。
fn curve_override_from_json(
    json: &NoteJson,
    src_start: u64,
    src_end: u64,
) -> Option<Option<CurveOverride>> {
    let Some(spans) = &json.curve_override else {
        return Some(None);
    };
    let spans = spans
        .iter()
        .map(|points| {
            let points = points
                .iter()
                .map(|(frame, relative)| {
                    Some((SourceFrame(u64::try_from(*frame).ok()?), Cents(*relative)))
                })
                .collect::<Option<Vec<_>>>()?;
            CurveSpan::new(points)
        })
        .collect::<Option<Vec<_>>>()?;
    let src = SourceRange {
        start: SourceFrame(src_start),
        end: SourceFrame(src_end),
    };
    CurveOverride::new(spans, src).map(Some)
}

/// 揺れの倍率かドリフトの倍率の層を読む。 解析値 (`base`) は、読んだ値によらず常に 1.0 にする。
/// `pitch_shift_curve` は倍率の解析値が 1.0 であることを前提にした式で、`Note::has_render_edit` は
/// `有効値 != base` で判定するため、決まりを破る値を読み込みで取り除く。 `manual` は読んだ値のまま (ビット単位で
/// 同じ) 残す。 `base` が `null`・数でない・`f64` の範囲を超える数のときは、ここに来る前に serde が (範囲を超える数は
/// ファイル全体の JSON の解析が) 不正にするので、1.0 にそろえる対象は有限の数だけである。 知らせは出さない。
fn scale_layer_from_json(layer: &LayerJson) -> Layered<f64> {
    Layered {
        base: 1.0,
        auto: None,
        manual: layer.manual,
    }
}

/// フレーズ 1 つを読む。 `notes` が空、音符が元音源時刻の順でない・重なるときは `None`。
/// `shift` は各音符の時刻から引くフレーム数 (`note_from_json`)。
fn phrase_from_json(json: &PhraseJson, shift: i64) -> Option<Phrase> {
    let notes = json
        .notes
        .iter()
        .map(|note| note_from_json(note, shift))
        .collect::<Option<Vec<_>>>()?;
    Phrase::new(notes)
}

/// 解析結果を読む。 `resolve` はフレーズの表し方 (`P`) と、音符の時刻から引くフレーム数からフレーズを得る。 `source_frames` はトラックのソースのフレーム数。
/// 音符の順序と重なり・識別子の重なり・識別子と `next_note_id` の関係・`src_end` とソースのフレーム数の関係を、
/// フレーズをまたいでトラック全体で確かめる。
fn analysis_from_json<P>(
    json: &AnalysisJson<P>,
    source_frames: FrameCount,
    shift: i64,
    mut resolve: impl FnMut(&P, i64) -> Option<Arc<Phrase>>,
) -> Option<VocalAnalysis> {
    let frames = AnalysisHash::from_hex(&json.frames)?;
    let next_note_id = u64::try_from(json.next_note_id).ok()?;
    let phrases = json
        .phrases
        .iter()
        .map(|phrase| resolve(phrase, shift))
        .collect::<Option<Vec<_>>>()?;
    let mut ids = HashSet::new();
    let mut previous_end = 0;
    for note in phrases.iter().flat_map(|phrase| phrase.notes()) {
        if note.src.end.0 > source_frames.0
            || note.id.0 >= next_note_id
            || !ids.insert(note.id)
            || note.src.start.0 < previous_end
        {
            return None;
        }
        previous_end = note.src.end.0;
    }
    Some(VocalAnalysis {
        frames,
        phrases,
        next_note_id: NoteId(next_note_id),
    })
}

/// 手で決めた対応の表を読む。 識別子が 1 未満、同じ `note` と `reference` が 2 回ある、`partners` が増える順でない、
/// 歌ってみたボーカル以外の役割で空でないときは `None`。 音符、相手、お手本のトラックがその版にあるかは確かめない。
fn note_matches_from_json(items: &[NoteMatchJson], role: TrackRole) -> Option<NoteMatches> {
    if role != TrackRole::CoverVocal && !items.is_empty() {
        return None;
    }
    let id = |value: i64| u64::try_from(value).ok().filter(|id| *id >= 1);
    let rows = items
        .iter()
        .map(|item| {
            Some(NoteMatch {
                note: NoteId(id(item.note)?),
                reference: TrackId(id(item.reference)?),
                partners: item
                    .partners
                    .iter()
                    .map(|partner| id(*partner).map(NoteId))
                    .collect::<Option<Vec<_>>>()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    NoteMatches::new(rows)
}

/// トラック 1 つを読む。 ソースが `sources` になければ `None`。 範囲の外の値は、そのソースの範囲の端にする。
/// `file_version` は移行する前のファイルの版で、7 未満なら、切り詰めた後の `offset` を全音符の時刻から引く
/// (`note_time_shift`)。 解析結果を持てる役割も版で違う (版 10 以下は歌ってみたボーカルだけ、版 11 はオリジナル
/// ボーカルも。 `may_hold_analysis`)。 持てない役割に解析結果があれば `None`。
/// `resolve` は解析結果のフレーズの表し方 (`P`) と、音符の時刻から引くフレーム数からフレーズを得る。
fn track_from_json<P>(
    json: &TrackJson<P>,
    sources: &[Source],
    file_version: u32,
    resolve: impl FnMut(&P, i64) -> Option<Arc<Phrase>>,
) -> Option<Track> {
    let id = u64::try_from(json.id).ok().filter(|id| *id >= 1)?;
    let role = role_from_name(&json.role)?;
    let source_hash = SourceHash::from_hex(&json.source)?;
    let source = sources.iter().find(|source| source.hash == source_hash)?;
    if json.name.is_empty() {
        return None;
    }
    let offset_limit = FrameOffset::limit(source.sample_rate);
    let offset = FrameOffset(json.offset).clamp(FrameOffset(-offset_limit.0), offset_limit);
    let shift = note_time_shift(file_version, offset);
    let analysis = match &json.analysis {
        Some(analysis) if may_hold_analysis(role, file_version) => {
            Some(analysis_from_json(analysis, source.frames, shift, resolve)?)
        }
        Some(_) => return None,
        None => None,
    };
    if file_version < QUANTIZE_VERSION && analysis.as_ref().is_some_and(has_quantize) {
        return None;
    }
    let key = match &json.key {
        Some(choice) => TrackKey::Own(key_choice_from_json(choice)?),
        None => TrackKey::SameAsSong,
    };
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
        offset,
        offset_by_hand: json.offset_by_hand,
        follows_original: json.follows_original,
        key,
        note_matches: note_matches_from_json(&json.note_matches, role)?,
        analysis,
    })
}

/// 自動の値を持つ音符があるか。
fn has_quantize(analysis: &VocalAnalysis) -> bool {
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .any(|note| note.timing.quantize.is_some())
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
/// どの版も参照しない `tracks` と `phrases` の項目は検査しない。 `file_version` は移行する前のファイルの版で、7 未満なら
/// トラックの項目ごとに、切り詰めた後の `offset` を音符の時刻から引く。
pub(crate) fn parse_history(
    value: &Value,
    sources: &[Source],
    file_version: u32,
) -> Option<HistoryData> {
    let json: HistoryJson<Value, Value> = from_object(value)?;
    let current = usize::try_from(json.current).ok()?;
    if current >= json.versions.len() {
        return None;
    }
    // 同じトラック・同じフレーズを参照する版どうしは、読んだ `Arc` を共有する。 フレーズは (鍵, 音符の時刻から引く
    // フレーム数) で区別する (版 7 以降は引かないので、常に鍵だけで区別するのと同じ)
    let mut parsed: HashMap<&str, Arc<Track>> = HashMap::new();
    let mut parsed_phrases: HashMap<(&str, i64), Arc<Phrase>> = HashMap::new();
    let mut versions = Vec::with_capacity(json.versions.len());
    for version in &json.versions {
        let mut tracks = Vec::new();
        for key in &version.tracks {
            let track = match parsed.get(key.as_str()) {
                Some(track) => track.clone(),
                None => {
                    let track_json: TrackJson<String> = from_object(json.tracks.get(key)?)?;
                    let track =
                        track_from_json(&track_json, sources, file_version, |hash, shift| {
                            if let Some(phrase) = parsed_phrases.get(&(hash.as_str(), shift)) {
                                return Some(phrase.clone());
                            }
                            let (name, value) = json.phrases.get_key_value(hash)?;
                            let phrase = Arc::new(phrase_from_json(&from_object(value)?, shift)?);
                            parsed_phrases.insert((name.as_str(), shift), phrase.clone());
                            Some(phrase)
                        })?;
                    let track = Arc::new(track);
                    parsed.insert(key, track.clone());
                    track
                }
            };
            tracks.push(track);
        }
        let document = build_document(
            version.next_track_id,
            tracks,
            &version.key,
            &version.tempo,
            version.analyzed_karaoke,
            version.auto_pitch.as_ref(),
            version.transpose_semitones,
        )?;
        versions.push(with_song_maps(document, &version.song_maps)?);
    }
    Some(HistoryData { versions, current })
}
