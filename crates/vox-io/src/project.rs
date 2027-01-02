//! プロジェクト (フォルダ形式) の保存と読み込み。 `project.json` と `history.bin` の形式、保存の手順、
//! 開くときの `.bak` の復元と検査、スキーマバージョンの移行を持つ。 ユーザー向けの文は持たず、種類だけを返す。

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use vox_model::{
    AnalysisFrames, AnalysisHash, Document, PitchMarks, PitchMarksHash, SongAlignmentRecord,
    Source, SourceHash, ViewSettings, VocalAlignment,
};

use crate::analysis_file::{
    ANALYSIS_DIR, ExistingAnalysisFile, analysis_file_name, analysis_hash,
    analysis_hash_in_file_name, check_existing_analysis_file, decode_analysis_frames,
    encode_analysis_frames,
};
use crate::fs_ops::FileOps;
use crate::pitch_marks_file::{
    decode_pitch_marks, encode_pitch_marks, pitch_marks_file_name, pitch_marks_hash,
};
use crate::project_format::{
    HISTORY_HEADER_LEN, HISTORY_MAGIC, encode_history, encode_project, parse_history, parse_project,
};
use crate::source_files::{
    CopyOutcome, SOURCES_DIR, SourceFile, copy_source_file, is_same_place, source_file_path,
};

/// プロジェクトのフォルダの名前の末尾。
pub const VOXPROJ_SUFFIX: &str = ".voxproj";

const PROJECT_FILE: &str = "project.json";
const HISTORY_FILE: &str = "history.bin";

/// `project.json` の内容。
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectData {
    /// 編集履歴のどれかの版が参照するすべてのソース。
    pub sources: Vec<Source>,
    /// 現在の版。
    pub document: Document,
    pub view: ViewSettings,
    /// `analysis\` に書いたピッチマークのファイルのハッシュ (`project.json` の最上位の `pitch_marks`)。
    /// ドキュメントの版には入れない。
    pub pitch_marks: Vec<PitchMarksHash>,
    /// 歌い出しを試した結果 (`project.json` の最上位の `vocal_alignments`)。 ドキュメントの版には入れない。
    /// (`track`、`source`) の組ごとに 1 つ。
    pub vocal_alignments: Vec<VocalAlignment>,
    /// 曲の位置合わせを試した結果 (`project.json` の最上位の `song_alignments`)。 ドキュメントの版には入れない。
    /// 曲ごとに 1 つ。
    pub song_alignments: Vec<SongAlignmentRecord>,
}

/// `history.bin` の内容。
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryData {
    /// 古い順の版。
    pub versions: Vec<Document>,
    /// 現在の版の位置 (0 始まり)。 これより前が Undo で戻れる版、後ろが Redo でやり直せる版。
    pub current: usize,
}

/// 開いた結果。
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedProject {
    pub project: ProjectData,
    /// `None` は「編集履歴を読み込めなかった」。 呼び出し側は `project.document` だけを 1 つの版とする履歴にする。
    pub history: Option<HistoryData>,
}

/// 保存のエラーの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    /// 保存先が、`project.json` を持たない空でないフォルダ。 何も書いていない。
    #[error("not a project folder")]
    NotAProjectFolder,
    /// 書き込めなかった。 前回保存した内容は変えていない。
    #[error("failed to write the project")]
    WriteFailed,
}

/// 開くときのエラーの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// プロジェクトとして開けない (`project.json` がない・壊れている・不正)。
    #[error("cannot open the project")]
    CannotOpen,
    /// アプリより新しい版で保存されている。
    #[error("saved by a newer version")]
    NewerVersion,
    /// プロジェクトのフォルダそのものがない。
    #[error("project folder not found")]
    FolderNotFound,
}

/// 版 n の JSON を版 n + 1 の JSON にする関数。
pub type MigrationFn = fn(Value) -> Value;

/// スキーマバージョンの移行関数の列。 テストから列を与えられる。 `Default` は現在の版 (14) までの移行関数を持つ。
///
/// 版 6 → 版 7 の移行関数は恒等である。 版 7 は音符の時刻から開始位置補正を外した版で、その読み替えは JSON の移行ではなく、
/// モデルへの変換 (`project_format` の `track_from_json`) が、ファイルの版が 7 未満のときに行う。 `history.bin` の JSON は
/// 音源のサンプルレートを持たず、移行関数は、限度で切り詰めた後の `offset` を求められないため。
///
/// 版 7 → 版 8 は、テンポ・曲のキー・手の印・トラックのキー・補正の記録の形を JSON の移行で作る。
///
/// 版 8 → 版 9 は、補正の記録のトラックごとの項目に、タイミングの記録 (`timing: null`) を足す。 音符の `timing.quantize` は、
/// 版 8 でも `null` のキーがあるので変えない。
///
/// 版 9 → 版 10 は、`project.json` の `sources[]` の各項目に、分離の印なし (`generated: null`) を足す。 トラックと
/// `history.bin` の中身は変えない。
///
/// 版 10 → 版 11 は、`project.json` も `history.bin` も中身を変えない。 違うのは、`analysis` に値を持てる役割である
/// (版 10 以下は歌ってみたボーカルだけ、版 11 はオリジナルボーカルも)。 判定は、モデルへの変換 (`project_format` の
/// `track_from_json`) が、移行する前のファイルの版で行う。
///
/// 版 11 → 版 12 は、`project.json` の `document` と `history.bin` の `versions[]` の各項目に、移調量の手の値なし
/// (`transpose_semitones: null`) を足す。
///
/// 版 12 → 版 13 は、トラックに連動の設定 (`follows_original: true`)、`document` と `versions[]` に曲の時間の対応なし
/// (`song_maps: []`)、`project.json` の最上位に試した結果なし (`song_alignments: []`) を足す。 オリジナルの 3 つの役割で
/// 開始位置補正が 0 でないトラックには、手の印を付ける (付けないと、後から読み込んだカラオケへの自動の位置合わせで動く)。
///
/// 版 13 → 版 14 は、トラックに手で決めた対応の空の表 (`note_matches: []`) を足す。
#[derive(Debug, Clone)]
pub struct Migrations {
    /// `project.json` 用。 `project[n - 1]` が版 n → n + 1。 長さがアプリの現在の版 - 1 になる。
    pub project: Vec<MigrationFn>,
    /// `history.bin` の JSON 用。 `history[n - 1]` が版 n → n + 1。 足りない版は変えずに通す。
    pub history: Vec<MigrationFn>,
}

impl Default for Migrations {
    fn default() -> Migrations {
        Migrations {
            project: vec![
                migrate_project_v1_to_v2,
                migrate_project_v2_to_v3,
                migrate_project_v3_to_v4,
                migrate_project_v4_to_v5,
                migrate_project_v5_to_v6,
                migrate_project_v6_to_v7,
                migrate_project_v7_to_v8,
                migrate_project_v8_to_v9,
                migrate_project_v9_to_v10,
                migrate_project_v10_to_v11,
                migrate_project_v11_to_v12,
                migrate_project_v12_to_v13,
                migrate_project_v13_to_v14,
            ],
            history: vec![
                migrate_history_v1_to_v2,
                migrate_history_v2_to_v3,
                migrate_history_v3_to_v4,
                migrate_history_v4_to_v5,
                migrate_history_v5_to_v6,
                migrate_history_v6_to_v7,
                migrate_history_v7_to_v8,
                migrate_history_v8_to_v9,
                migrate_history_v9_to_v10,
                migrate_history_v10_to_v11,
                migrate_history_v11_to_v12,
                migrate_history_v12_to_v13,
                migrate_history_v13_to_v14,
            ],
        }
    }
}

/// トラックの JSON に `analysis: null` を置く (版 1 では未知のキーだった `analysis` があれば `null` に置き換える)。
/// オブジェクト以外は変えない (読む側が不正として扱う)。
fn set_analysis_null(track: &mut Value) {
    if let Some(track) = track.as_object_mut() {
        track.insert("analysis".to_string(), Value::Null);
    }
}

/// `project.json` の版 1 → 版 2。 `document.tracks` の各トラックに `analysis: null` を加える。
pub fn migrate_project_v1_to_v2(mut value: Value) -> Value {
    if let Some(tracks) = value
        .pointer_mut("/document/tracks")
        .and_then(Value::as_array_mut)
    {
        tracks.iter_mut().for_each(set_analysis_null);
    }
    value
}

/// `history.bin` の JSON の版 1 → 版 2。 `tracks` の各トラックに `analysis: null` を加え、空の `phrases` を加える。
/// 移行したトラックの鍵 (ハッシュ) は版 1 のまま (読むときの名前にしか使わない)。
pub fn migrate_history_v1_to_v2(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        if let Some(tracks) = object.get_mut("tracks").and_then(Value::as_object_mut) {
            tracks.values_mut().for_each(set_analysis_null);
        }
        object.insert("phrases".to_string(), Value::Object(Default::default()));
    }
    value
}

/// `project.json` の版 2 → 版 3。 最上位に空の `pitch_marks` を置く (版 2 では未知のキーだった `pitch_marks` があれば
/// 空に置き換える)。 オブジェクト以外は変えない (読む側が不正として扱う)。
pub fn migrate_project_v2_to_v3(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.insert("pitch_marks".to_string(), Value::Array(Vec::new()));
    }
    value
}

/// `history.bin` の JSON の版 2 → 版 3。 中身を変えない。
pub fn migrate_history_v2_to_v3(value: Value) -> Value {
    value
}

/// 音符の JSON の `notes` の配列にある各音符 (オブジェクト) に `"boundaries_edited": false` を置く
/// (版 3 では未知のキーだった `boundaries_edited` があれば `false` に置き換える)。 `curve_override` は版 3 で常に
/// `null` なので変えない。 オブジェクト以外は変えない (読む側が不正として扱う)。
fn set_boundaries_edited_false(phrase: &mut Value) {
    if let Some(notes) = phrase.get_mut("notes").and_then(Value::as_array_mut) {
        for note in notes {
            if let Some(note) = note.as_object_mut() {
                note.insert("boundaries_edited".to_string(), Value::Bool(false));
            }
        }
    }
}

/// `project.json` の版 3 → 版 4。 `document.tracks` の各トラックの `analysis.phrases` の各音符に
/// `"boundaries_edited": false` を加える。 オブジェクト以外は変えない。
pub fn migrate_project_v3_to_v4(mut value: Value) -> Value {
    if let Some(tracks) = value
        .pointer_mut("/document/tracks")
        .and_then(Value::as_array_mut)
    {
        for track in tracks {
            if let Some(phrases) = track
                .pointer_mut("/analysis/phrases")
                .and_then(Value::as_array_mut)
            {
                phrases.iter_mut().for_each(set_boundaries_edited_false);
            }
        }
    }
    value
}

/// `history.bin` の JSON の版 3 → 版 4。 `phrases` の各フレーズの各音符に `"boundaries_edited": false` を加える。
/// 移行したフレーズとトラックの鍵 (ハッシュ) は版 3 のまま (読むときの名前にしか使わない。 次の保存で版 4 のハッシュで
/// 書き直す)。 オブジェクト以外は変えない。
pub fn migrate_history_v3_to_v4(mut value: Value) -> Value {
    if let Some(phrases) = value.get_mut("phrases").and_then(Value::as_object_mut) {
        phrases.values_mut().for_each(set_boundaries_edited_false);
    }
    value
}

/// `project.json` の版 4 → 版 5。 `document` に `key: null` と `auto_pitch: null` を置く (版 4 では未知のキーだった
/// `key` と `auto_pitch` があれば `null` に置き換える)。 オブジェクト以外は変えない (読む側が不正として扱う)。
pub fn migrate_project_v4_to_v5(mut value: Value) -> Value {
    if let Some(document) = value.get_mut("document") {
        set_key_and_auto_pitch_null(document);
    }
    value
}

/// `history.bin` の JSON の版 4 → 版 5。 `versions` の各要素に `key: null` と `auto_pitch: null` を置く。
/// トラックとフレーズの鍵 (ハッシュ) は変えない (`center` 以外の層の `auto` は版 4 のまま `null` で書くため、トラックの
/// JSON は変わらない)。 オブジェクト以外は変えない。
pub fn migrate_history_v4_to_v5(mut value: Value) -> Value {
    if let Some(versions) = value.get_mut("versions").and_then(Value::as_array_mut) {
        versions.iter_mut().for_each(set_key_and_auto_pitch_null);
    }
    value
}

/// 音符の JSON の `notes` の配列にある各音符 (オブジェクト) に `"pitch_correction_held": false` を置く
/// (版 5 では未知のキーだった `pitch_correction_held` があれば `false` に置き換える)。 オブジェクト以外は変えない
/// (読む側が不正として扱う)。
fn set_pitch_correction_held_false(phrase: &mut Value) {
    if let Some(notes) = phrase.get_mut("notes").and_then(Value::as_array_mut) {
        for note in notes {
            if let Some(note) = note.as_object_mut() {
                note.insert("pitch_correction_held".to_string(), Value::Bool(false));
            }
        }
    }
}

/// `project.json` の版 5 → 版 6。 `document.tracks` の各トラックの `analysis.phrases` の各音符に
/// `"pitch_correction_held": false` を加える (古いデータは印なしとして読む)。 オブジェクト以外は変えない。
pub fn migrate_project_v5_to_v6(mut value: Value) -> Value {
    if let Some(tracks) = value
        .pointer_mut("/document/tracks")
        .and_then(Value::as_array_mut)
    {
        for track in tracks {
            if let Some(phrases) = track
                .pointer_mut("/analysis/phrases")
                .and_then(Value::as_array_mut)
            {
                phrases.iter_mut().for_each(set_pitch_correction_held_false);
            }
        }
    }
    value
}

/// `history.bin` の JSON の版 5 → 版 6。 `phrases` の各フレーズの各音符に `"pitch_correction_held": false` を加える。
/// 移行したフレーズとトラックの鍵 (ハッシュ) は版 5 のまま (読むときの名前にしか使わない。 次の保存で版 6 のハッシュで
/// 書き直す)。 オブジェクト以外は変えない。
pub fn migrate_history_v5_to_v6(mut value: Value) -> Value {
    if let Some(phrases) = value.get_mut("phrases").and_then(Value::as_object_mut) {
        phrases
            .values_mut()
            .for_each(set_pitch_correction_held_false);
    }
    value
}

/// `project.json` の版 6 → 版 7。 恒等 (音符の時刻の読み替えはモデルへの変換が行う。 `Migrations` の説明を参照)。
pub fn migrate_project_v6_to_v7(value: Value) -> Value {
    value
}

/// `history.bin` の JSON の版 6 → 版 7。 恒等 (音符の時刻の読み替えはモデルへの変換が行う。 `Migrations` の説明を参照)。
pub fn migrate_history_v6_to_v7(value: Value) -> Value {
    value
}

/// 版 7 → 版 8 で、版ごとの起点と補正の記録を決めるのに使うトラックの要点。
#[derive(Debug, Clone, Copy, Default)]
struct MigratedTrack {
    /// 整数でない識別子は `None` (読む側がトラックを不正とする)。
    id: Option<i64>,
    karaoke: bool,
    /// 解析結果を持つ歌ってみたボーカル。
    analyzed_cover: bool,
}

/// トラックの JSON に版 8 の手の印とキーを置く。 手の印は、歌ってみたボーカルの開始位置補正が 0 でないときだけ付ける。
/// キーは曲のキーと同じ (`null`)。 オブジェクト以外は変えない。
fn migrate_track_v7_to_v8(track: &mut Value) -> MigratedTrack {
    let Some(track) = track.as_object_mut() else {
        return MigratedTrack::default();
    };
    let role = track.get("role").and_then(Value::as_str);
    let karaoke = role == Some("Karaoke");
    let cover = role == Some("CoverVocal");
    let offset_by_hand = cover
        && track
            .get("offset")
            .and_then(Value::as_i64)
            .is_some_and(|offset| offset != 0);
    let migrated = MigratedTrack {
        id: track.get("id").and_then(Value::as_i64),
        karaoke,
        analyzed_cover: cover
            && track
                .get("analysis")
                .is_some_and(|analysis| !analysis.is_null()),
    };
    track.insert("offset_by_hand".to_string(), Value::Bool(offset_by_hand));
    track.insert("key".to_string(), Value::Null);
    migrated
}

/// 版の項目 (`project.json` の `document` と `history.bin` の `versions[]`) を版 8 の形にする。 `tracks` はその版の
/// トラックの要点。 曲のキーは、値を手の値に、`null` を未判定にする。 テンポは未判定で、起点は版の使うカラオケ
/// (なければ固定の 0 秒)。 補正の記録のキーは、解析結果を持つ歌ってみたボーカルのそれぞれの記録に写す。
/// オブジェクト以外や型の違うものは変えない (読む側が不正として扱う)。
fn migrate_version_v7_to_v8(version: &mut Value, tracks: &[MigratedTrack]) {
    let Some(version) = version.as_object_mut() else {
        return;
    };
    if let Some(key) = version.get_mut("key")
        && (key.is_null() || key.is_object())
    {
        let manual = match key.take() {
            Value::Null => Value::Null,
            manual => serde_json::json!({ "key": manual }),
        };
        *key = serde_json::json!({ "detected": null, "manual": manual });
    }
    let karaoke = tracks
        .iter()
        .filter(|track| track.karaoke)
        .filter_map(|track| track.id)
        .min();
    let origin = match karaoke {
        Some(id) => serde_json::json!({ "track": id, "seconds": null }),
        None => serde_json::json!({ "track": null, "seconds": 0.0 }),
    };
    version.insert(
        "tempo".to_string(),
        serde_json::json!({
            "origin": origin, "detected": null, "manual": null, "time_signature": "4/4"
        }),
    );
    version.insert("analyzed_karaoke".to_string(), Value::Null);
    if let Some(record) = version.get_mut("auto_pitch").and_then(Value::as_object_mut)
        && record
            .get("key")
            .is_some_and(|key| key.is_null() || key.is_object())
        && let Some(key) = record.remove("key")
    {
        let keys = tracks
            .iter()
            .filter(|track| track.analyzed_cover)
            .filter_map(|track| track.id)
            .map(|id| serde_json::json!({ "track": id, "key": key }))
            .collect();
        record.insert("keys".to_string(), Value::Array(keys));
    }
}

/// `project.json` の版 7 → 版 8。 空の `vocal_alignments` を加え、`document` とそのトラックを版 8 の形にする。
pub fn migrate_project_v7_to_v8(mut value: Value) -> Value {
    if let Some(project) = value.as_object_mut() {
        project.insert("vocal_alignments".to_string(), Value::Array(Vec::new()));
    }
    if let Some(document) = value.get_mut("document") {
        let tracks: Vec<MigratedTrack> = document
            .get_mut("tracks")
            .and_then(Value::as_array_mut)
            .map(|tracks| tracks.iter_mut().map(migrate_track_v7_to_v8).collect())
            .unwrap_or_default();
        migrate_version_v7_to_v8(document, &tracks);
    }
    value
}

/// `history.bin` の JSON の版 7 → 版 8。 `tracks` の各トラックを版 8 の形にし (版が参照するハッシュは変えないので、
/// 版どうしの共有は保つ)、`versions[]` の起点と補正の記録を、版ごとのトラックから決める。
pub fn migrate_history_v7_to_v8(mut value: Value) -> Value {
    let mut tracks_by_hash: HashMap<String, MigratedTrack> = HashMap::new();
    if let Some(tracks) = value.get_mut("tracks").and_then(Value::as_object_mut) {
        for (hash, track) in tracks.iter_mut() {
            tracks_by_hash.insert(hash.clone(), migrate_track_v7_to_v8(track));
        }
    }
    if let Some(versions) = value.get_mut("versions").and_then(Value::as_array_mut) {
        for version in versions {
            let tracks: Vec<MigratedTrack> = version
                .get("tracks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|hash| tracks_by_hash.get(hash.as_str()?).copied())
                .collect();
            migrate_version_v7_to_v8(version, &tracks);
        }
    }
    value
}

/// 版の項目 (`project.json` の `document` と `history.bin` の `versions[]`) の補正の記録の、トラックごとの項目に、
/// タイミングの記録なし (`timing: null`) を置く。 オブジェクト以外や型の違うものは変えない (読む側が不正として扱う)。
fn migrate_version_v8_to_v9(version: &mut Value) {
    let Some(entries) = version
        .pointer_mut("/auto_pitch/keys")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for entry in entries.iter_mut().filter_map(Value::as_object_mut) {
        entry.insert("timing".to_string(), Value::Null);
    }
}

/// `project.json` の版 8 → 版 9。
pub fn migrate_project_v8_to_v9(mut value: Value) -> Value {
    if let Some(document) = value.get_mut("document") {
        migrate_version_v8_to_v9(document);
    }
    value
}

/// `history.bin` の JSON の版 8 → 版 9。 フレーズとトラックの鍵は変えない。
pub fn migrate_history_v8_to_v9(mut value: Value) -> Value {
    if let Some(versions) = value.get_mut("versions").and_then(Value::as_array_mut) {
        for version in versions {
            migrate_version_v8_to_v9(version);
        }
    }
    value
}

/// `project.json` の版 9 → 版 10。 `sources[]` の各項目に、分離の印なし (`"generated": null`) を置く (版 9 では
/// 未知のキーだった `generated` があれば `null` に置き換える)。 オブジェクト以外は変えない (読む側が不正として扱う)。
pub fn migrate_project_v9_to_v10(mut value: Value) -> Value {
    if let Some(sources) = value.get_mut("sources").and_then(Value::as_array_mut) {
        for source in sources.iter_mut().filter_map(Value::as_object_mut) {
            source.insert("generated".to_string(), Value::Null);
        }
    }
    value
}

/// `history.bin` の JSON の版 9 → 版 10。 中身を変えない (分離の印は音源の登録に付き、編集履歴にはない)。
pub fn migrate_history_v9_to_v10(value: Value) -> Value {
    value
}

/// `project.json` の版 10 → 版 11。 恒等 (版で違うのは `analysis` を持てる役割だけ。 `Migrations` の説明を参照)。
pub fn migrate_project_v10_to_v11(value: Value) -> Value {
    value
}

/// `history.bin` の JSON の版 10 → 版 11。 恒等 (`project.json` と同じ)。
pub fn migrate_history_v10_to_v11(value: Value) -> Value {
    value
}

/// 版の項目 (`project.json` の `document` と `history.bin` の `versions[]`) に、移調量の手の値なし
/// (`transpose_semitones: null`) を置く (版 11 では未知のキーだった `transpose_semitones` があれば `null` に置き換える)。
/// オブジェクト以外は変えない (読む側が不正として扱う)。
fn set_transpose_semitones_null(version: &mut Value) {
    if let Some(object) = version.as_object_mut() {
        object.insert("transpose_semitones".to_string(), Value::Null);
    }
}

/// `project.json` の版 11 → 版 12。
pub fn migrate_project_v11_to_v12(mut value: Value) -> Value {
    if let Some(document) = value.get_mut("document") {
        set_transpose_semitones_null(document);
    }
    value
}

/// `history.bin` の JSON の版 11 → 版 12。 フレーズとトラックは変えない。
pub fn migrate_history_v11_to_v12(mut value: Value) -> Value {
    if let Some(versions) = value.get_mut("versions").and_then(Value::as_array_mut) {
        versions.iter_mut().for_each(set_transpose_semitones_null);
    }
    value
}

/// トラックの JSON に版 13 の連動の設定を置き、オリジナルの 3 つの役割で開始位置補正が 0 でないものに手の印を付ける
/// (版 12 以下では未知のキーだった `follows_original` があれば `true` に置き換える)。 ほかのトラックの手の印は変えない。
/// オブジェクト以外は変えない (読む側が不正として扱う)。
fn migrate_track_v12_to_v13(track: &mut Value) {
    let Some(track) = track.as_object_mut() else {
        return;
    };
    let original = matches!(
        track.get("role").and_then(Value::as_str),
        Some("OriginalMix" | "OriginalVocal" | "OriginalKaraoke")
    );
    let moved = track
        .get("offset")
        .and_then(Value::as_i64)
        .is_some_and(|offset| offset != 0);
    if original && moved {
        track.insert("offset_by_hand".to_string(), Value::Bool(true));
    }
    track.insert("follows_original".to_string(), Value::Bool(true));
}

/// 版の項目 (`project.json` の `document` と `history.bin` の `versions[]`) に、曲の時間の対応なし (`song_maps: []`) を
/// 置く。 オブジェクト以外は変えない。
fn set_song_maps_empty(version: &mut Value) {
    if let Some(object) = version.as_object_mut() {
        object.insert("song_maps".to_string(), Value::Array(Vec::new()));
    }
}

/// `project.json` の版 12 → 版 13。
pub fn migrate_project_v12_to_v13(mut value: Value) -> Value {
    if let Some(project) = value.as_object_mut() {
        project.insert("song_alignments".to_string(), Value::Array(Vec::new()));
    }
    if let Some(document) = value.get_mut("document") {
        if let Some(tracks) = document.get_mut("tracks").and_then(Value::as_array_mut) {
            tracks.iter_mut().for_each(migrate_track_v12_to_v13);
        }
        set_song_maps_empty(document);
    }
    value
}

/// `history.bin` の JSON の版 12 → 版 13。 版が参照するハッシュは変えないので、版どうしの共有は保つ。
pub fn migrate_history_v12_to_v13(mut value: Value) -> Value {
    if let Some(tracks) = value.get_mut("tracks").and_then(Value::as_object_mut) {
        tracks.values_mut().for_each(migrate_track_v12_to_v13);
    }
    if let Some(versions) = value.get_mut("versions").and_then(Value::as_array_mut) {
        versions.iter_mut().for_each(set_song_maps_empty);
    }
    value
}

/// トラックの JSON に版 14 の手で決めた対応の空の表 (`note_matches: []`) を置く (版 13 以下では未知のキーだった
/// `note_matches` があれば空に置き換える)。 オブジェクト以外は変えない (読む側が不正として扱う)。
fn set_note_matches_empty(track: &mut Value) {
    if let Some(track) = track.as_object_mut() {
        track.insert("note_matches".to_string(), Value::Array(Vec::new()));
    }
}

/// `project.json` の版 13 → 版 14。
pub fn migrate_project_v13_to_v14(mut value: Value) -> Value {
    if let Some(tracks) = value
        .pointer_mut("/document/tracks")
        .and_then(Value::as_array_mut)
    {
        tracks.iter_mut().for_each(set_note_matches_empty);
    }
    value
}

/// `history.bin` の JSON の版 13 → 版 14。 版が参照するハッシュは変えないので、版どうしの共有は保つ。
pub fn migrate_history_v13_to_v14(mut value: Value) -> Value {
    if let Some(tracks) = value.get_mut("tracks").and_then(Value::as_object_mut) {
        tracks.values_mut().for_each(set_note_matches_empty);
    }
    value
}

/// オブジェクトに `key: null` と `auto_pitch: null` を置く。 オブジェクト以外は変えない。
fn set_key_and_auto_pitch_null(target: &mut Value) {
    if let Some(object) = target.as_object_mut() {
        object.insert("key".to_string(), Value::Null);
        object.insert("auto_pitch".to_string(), Value::Null);
    }
}

impl Migrations {
    /// アプリの現在のスキーマバージョン。
    pub fn current_version(&self) -> u32 {
        u32::try_from(self.project.len()).map_or(u32::MAX, |len| len.saturating_add(1))
    }

    /// `project.json` の JSON を版 `from` から現在の版まで順に移行する。 関数を 1 つ適用するたびに、
    /// `schema_version` を n + 1 にする (関数が書き換えていても上書きする)。
    pub fn migrate_project(&self, value: Value, from: u32) -> Value {
        migrate(value, from, self.current_version(), &self.project, true)
    }

    /// `history.bin` の JSON を版 `from` から現在の版まで順に移行する。 JSON に `schema_version` はない。
    pub fn migrate_history(&self, value: Value, from: u32) -> Value {
        migrate(value, from, self.current_version(), &self.history, false)
    }
}

fn migrate(
    mut value: Value,
    from: u32,
    current: u32,
    functions: &[MigrationFn],
    set_schema_version: bool,
) -> Value {
    for version in from..current {
        let function = usize::try_from(version)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|index| functions.get(index));
        if let Some(function) = function {
            value = function(value);
        }
        if set_schema_version && let Some(object) = value.as_object_mut() {
            object.insert("schema_version".to_string(), Value::from(version + 1));
        }
    }
    value
}

// ---- 名前 ----

/// 名前が `.voxproj` で終わるか (英字の大文字・小文字を区別しない)。
pub fn has_voxproj_suffix(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        let suffix = VOXPROJ_SUFFIX.as_bytes();
        let bytes = name.as_bytes();
        bytes.len() >= suffix.len()
            && bytes[bytes.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    })
}

/// 名前が `.voxproj` で終わらなければ後ろに付ける (終わっていれば大文字・小文字にかかわらずそのまま)。
pub fn ensure_voxproj_suffix(path: &Path) -> PathBuf {
    if has_voxproj_suffix(path) {
        return path.to_path_buf();
    }
    match path.file_name() {
        Some(name) => {
            let mut name = name.to_os_string();
            name.push(VOXPROJ_SUFFIX);
            path.with_file_name(name)
        }
        None => path.to_path_buf(),
    }
}

// ---- 保存 ----

/// 同じフォルダの中の `<名前>.<拡張子>` のパス。
fn sibling(dir: &Path, name: &str, extension: &str) -> PathBuf {
    dir.join(format!("{name}.{extension}"))
}

/// `project.json` のバイト列 (f006 の保存と自動保存が共用する)。 直列化できなければ `None`。
/// `schema_version` は書く版で、呼び出し側が `Migrations::current_version` から決める。
pub fn serialize_project(data: &ProjectData, schema_version: u32) -> Option<Vec<u8>> {
    encode_project(data, schema_version)
}

/// `history.bin` のバイト列 (f006 の保存と自動保存が共用する)。 直列化できなければ `None`。
/// `schema_version` は先頭のヘッダーに書く版で、`serialize_project` に渡す版と同じにする。
pub fn serialize_history(history: &HistoryData, schema_version: u32) -> Option<Vec<u8>> {
    encode_history(history, schema_version)
}

/// プロジェクトを `dir` に保存する。
///
/// 手順: 保存先の確認 → `.tmp` を書く → 前の保存から残った `.bak` を消す → 既存のファイルを `.bak` に退避する →
/// `.tmp` を本来の名前にリネームする (`history.bin`、`project.json` の順) → `.bak` を消す。
/// 失敗したら、置き換えたファイルを消して退避したファイルを元の名前に戻し、`.tmp` を消す。
/// 最後の `.bak` の削除の失敗は成功として扱う。 書く版は `schema_version` (2 つのファイルで同じ)。
pub fn write_project(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    fs: &dyn FileOps,
    schema_version: u32,
) -> Result<(), SaveError> {
    write_project_with_analysis(dir, data, history, &[], &[], fs, schema_version)
}

/// `write_project` に解析結果のファイル (`analysis\`) の書き込みと掃除を加えたもの。
/// `sources\` に置く音源がない `write_project_with_files` である。
pub fn write_project_with_analysis(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    analysis: &[Arc<AnalysisFrames>],
    pitch_marks: &[(Arc<PitchMarks>, PitchMarksHash)],
    fs: &dyn FileOps,
    schema_version: u32,
) -> Result<(), SaveError> {
    let files = ProjectFiles {
        analysis,
        pitch_marks,
        sources: &[],
    };
    write_project_with_files(dir, data, history, &files, fs, schema_version).map(|_| ())
}

/// `write_project_with_files` が `project.json` と `history.bin` と一緒に書くファイル。
pub struct ProjectFiles<'a> {
    pub analysis: &'a [Arc<AnalysisFrames>],
    pub pitch_marks: &'a [(Arc<PitchMarks>, PitchMarksHash)],
    /// `sources\` にそろえる音源。 ハッシュは重ならない (呼び出し側がそろえる)。
    pub sources: &'a [SourceFile],
}

/// 保存で `sources\` にそろえた結果。 どちらも渡した順。 読む場所が保存先のそのファイルで、ファイルがある音源は
/// どちらにも入れない。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedSources {
    /// 写した音源。
    pub copied: Vec<SourceHash>,
    /// 読む場所のファイルがないか、読めないか、内容が変わっていて、置けなかった音源。
    pub unusable: Vec<SourceHash>,
}

/// `write_project` に、音源 (`sources\`) と解析結果のファイル (`analysis\`) の書き込みと、解析結果の掃除を加えたもの。
///
/// 手順: 保存先の確認 → 保存先のフォルダの作成 → `files.sources` の各音源を `sources\<ハッシュ>.wav` にそろえる →
/// `files.analysis` の各要素を `analysis\<ハッシュ>.bin` に書く
/// (同じ名前のものがあれば全バイトを読んで `analysis_hash` を名前と比べ、一致すれば書かず、読めなければ書かず、
/// 一致しなければ置き換える。 `.tmp` に書いて書き出し、リネームする) → `files.pitch_marks` の各要素を同じ規則で
/// `analysis\<ハッシュ>.bin` に書く → `write_project` の手順 → 編集履歴のどの版も (と `project.json` のドキュメントも)
/// 参照しない解析結果のファイルと、`data.pitch_marks` に並べていないピッチマークのファイルを消す (消せなくても成功)。
///
/// 音源は、読む場所が保存先のそのファイルなら、ファイルがあるかだけを見て、中身は読まない。 ほかの場所なら、
/// 保存先の同じ名前のファイルを調べずに写し直す (`copy_source_file`)。 置けない音源があっても保存は続ける。
///
/// 音源か解析結果かピッチマークの書き込みか `write_project` の手順が失敗したら、この保存で新しく置いたファイル
/// (置き換えたものは残す) と、この保存で作った `sources\` と `analysis\` を消す (消せなくても `WriteFailed`)。
/// 書くものがなければ `sources\` も `analysis\` も作らない。
/// `data.pitch_marks` は、`files.pitch_marks` のハッシュを並べたものである (呼び出し側がそろえる)。
pub fn write_project_with_files(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    files: &ProjectFiles<'_>,
    fs: &dyn FileOps,
    schema_version: u32,
) -> Result<SavedSources, SaveError> {
    let project_bytes = serialize_project(data, schema_version).ok_or(SaveError::WriteFailed)?;
    let history_bytes = serialize_history(history, schema_version).ok_or(SaveError::WriteFailed)?;
    check_destination(dir, fs)?;
    fs.create_dir_all(dir).map_err(|_| SaveError::WriteFailed)?;
    let mut sources = SourcePlacement::new(dir, fs);
    let Ok(saved) = sources.write(files.sources) else {
        sources.roll_back();
        return Err(SaveError::WriteFailed);
    };
    let mut analysis = AnalysisPlacement::new(dir, fs);
    if analysis.write(files.analysis).is_err()
        || analysis.write_pitch_marks(files.pitch_marks).is_err()
    {
        analysis.roll_back();
        sources.roll_back();
        return Err(SaveError::WriteFailed);
    }
    let mut save = Save::new(dir, fs);
    if let Err(error) = save.run(&history_bytes, &project_bytes) {
        analysis.roll_back();
        sources.roll_back();
        return Err(error);
    }
    remove_unreferenced_analysis(dir, data, history, fs);
    Ok(saved)
}

/// 保存先が、`project.json` を持たない空でないフォルダなら保存しない。
fn check_destination(dir: &Path, fs: &dyn FileOps) -> Result<(), SaveError> {
    match fs.list_dir(dir) {
        Ok(entries) => {
            if entries.is_empty() || fs.exists(&dir.join(PROJECT_FILE)) {
                Ok(())
            } else {
                Err(SaveError::NotAProjectFolder)
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(SaveError::WriteFailed),
    }
}

/// 保存 1 回ぶんの `sources\` への音源の書き込み。 失敗したときに、この保存で置いたものだけを消せるようにする。
struct SourcePlacement<'a> {
    fs: &'a dyn FileOps,
    dir: &'a Path,
    folder: PathBuf,
    /// この保存で `sources\` を作った (作る前になかった)。
    created_folder: bool,
    /// この保存で新しく置いたファイル (置き換えたものは含めない)。
    placed: Vec<PathBuf>,
}

impl<'a> SourcePlacement<'a> {
    fn new(dir: &'a Path, fs: &'a dyn FileOps) -> SourcePlacement<'a> {
        SourcePlacement {
            fs,
            dir,
            folder: dir.join(SOURCES_DIR),
            created_folder: false,
            placed: Vec::new(),
        }
    }

    /// 音源ごとに `sources\` にそろえる。 `Err` は書く側の失敗だけ (書きかけの `.tmp` は `copy_source_file` が消す)。
    /// 何も置かなかったのに、この保存で作った `sources\` が空で残るときは消す。
    fn write(&mut self, sources: &[SourceFile]) -> io::Result<SavedSources> {
        let mut saved = SavedSources::default();
        for source in sources {
            let target = source_file_path(self.dir, &source.hash);
            if is_same_place(&source.path, &target) {
                if !self.fs.exists(&target) {
                    saved.unusable.push(source.hash);
                }
                continue;
            }
            let existed = self.fs.exists(&target);
            if !self.created_folder && !self.fs.exists(&self.folder) {
                self.created_folder = true;
            }
            match copy_source_file(self.fs, &source.path, &self.folder, &source.hash)? {
                CopyOutcome::Copied => {
                    // 置き換えたファイルは、失敗しても消さない (名前どおりの内容なので、前の保存も開ける)
                    if !existed {
                        self.placed.push(target);
                    }
                    saved.copied.push(source.hash);
                }
                CopyOutcome::Unusable => saved.unusable.push(source.hash),
            }
        }
        if self.placed.is_empty() {
            self.remove_created_folder();
        }
        Ok(saved)
    }

    /// この保存で新しく置いたファイル (置き換えたものは除く) を消し、この保存で作った `sources\` を消す。 失敗は扱わない。
    fn roll_back(&self) {
        for path in &self.placed {
            let _ = self.fs.remove_file(path);
        }
        self.remove_created_folder();
    }

    /// この保存で作った `sources\` を、空なら消す。
    fn remove_created_folder(&self) {
        if self.created_folder && self.fs.exists(&self.folder) {
            let _ = self.fs.remove_dir(&self.folder);
        }
    }
}

/// 保存 1 回ぶんの解析結果のファイルの書き込み。 失敗したときに、この保存で書いたものだけを消せるようにする。
struct AnalysisPlacement<'a> {
    fs: &'a dyn FileOps,
    folder: PathBuf,
    /// この保存で `analysis\` を作った (作る前になかった)。
    created_folder: bool,
    /// この保存で新しく置いたファイル (置き換えたものは含めない)。
    placed: Vec<PathBuf>,
    /// 書いている途中の `.tmp`。
    writing: Option<PathBuf>,
}

impl<'a> AnalysisPlacement<'a> {
    fn new(dir: &Path, fs: &'a dyn FileOps) -> AnalysisPlacement<'a> {
        AnalysisPlacement {
            fs,
            folder: dir.join(ANALYSIS_DIR),
            created_folder: false,
            placed: Vec::new(),
            writing: None,
        }
    }

    /// 解析結果ごとに、同じ名前のものを確かめ (`check_existing_analysis_file`)、名前と中身が一致するもの
    /// (`Matching`) と読めないもの (`Unreadable`) は書かない。 ないもの (`Absent`) と、中身が名前と合わないもの
    /// (`Mismatched`) は、`<名前>.tmp` → 書き出し → リネームの順で書く (リネームは既存のファイルを置き換える)。
    /// 書くものが 1 つもなければ `analysis\` を作らない。
    fn write(&mut self, analysis: &[Arc<AnalysisFrames>]) -> io::Result<()> {
        for frames in analysis {
            let bytes = encode_analysis_frames(frames);
            let hash = analysis_hash(&bytes);
            self.place(&analysis_file_name(&hash), &bytes, &hash.0)?;
        }
        Ok(())
    }

    /// ピッチマークごとに、解析結果と同じ規則 (`write` の説明) で `analysis\<ハッシュ>.bin` を書く。 名前は渡された
    /// `PitchMarksHash` で、中身はエンコードしたバイト列 (名前と一致しなければ、確かめで置き換え対象になる)。
    fn write_pitch_marks(
        &mut self,
        pitch_marks: &[(Arc<PitchMarks>, PitchMarksHash)],
    ) -> io::Result<()> {
        for (marks, hash) in pitch_marks {
            let bytes = encode_pitch_marks(marks);
            self.place(&pitch_marks_file_name(hash), &bytes, &hash.0)?;
        }
        Ok(())
    }

    /// `name` のファイルに `bytes` を書く。 同じ名前のものを確かめ (`check_existing_analysis_file`。 `expected` は名前のハッシュ)、
    /// 名前と中身が一致するもの (`Matching`) と読めないもの (`Unreadable`) は書かない。
    fn place(&mut self, name: &str, bytes: &[u8], expected: &[u8; 32]) -> io::Result<()> {
        let path = self.folder.join(name);
        let existing = check_existing_analysis_file(
            self.fs.exists(&path),
            || self.fs.read_all(&path),
            expected,
        );
        if matches!(
            existing,
            ExistingAnalysisFile::Matching | ExistingAnalysisFile::Unreadable
        ) {
            return Ok(());
        }
        if !self.created_folder && !self.fs.exists(&self.folder) {
            self.created_folder = true;
            self.fs.create_dir_all(&self.folder)?;
        }
        let tmp = self.folder.join(format!("{name}.tmp"));
        self.writing = Some(tmp.clone());
        write_new_file(self.fs, &tmp, bytes)?;
        self.fs.rename(&tmp, &path)?;
        self.writing = None;
        // 置き換えたファイルは、失敗しても消さない (置き換える前の壊れたファイルは、リネームで失われて戻せない)
        if existing == ExistingAnalysisFile::Absent {
            self.placed.push(path);
        }
        Ok(())
    }

    /// この保存で新しく書いたファイル (置き換えたものは除く) と `.tmp` を消し、この保存で作った `analysis\` を消す。 失敗は扱わない。
    fn roll_back(&self) {
        if let Some(tmp) = &self.writing
            && self.fs.exists(tmp)
        {
            let _ = self.fs.remove_file(tmp);
        }
        for path in &self.placed {
            let _ = self.fs.remove_file(path);
        }
        if self.created_folder {
            let _ = self.fs.remove_dir(&self.folder);
        }
    }
}

/// `path` に `bytes` を新しく書き、書き込み口を閉じてからディスクに書き出す。 前の保存が落ちて残った同名のファイルは消す。
fn write_new_file(fs: &dyn FileOps, path: &Path, bytes: &[u8]) -> io::Result<()> {
    if fs.exists(path) {
        fs.remove_file(path)?;
    }
    let mut writer = fs.create_new(path)?;
    writer.write_all(bytes)?;
    writer.flush()?;
    drop(writer);
    fs.sync_all(path)
}

/// `analysis\` の中の、名前が `<64 桁の小文字の 16 進>.bin` か `<64 桁の小文字の 16 進>.bin.tmp` で、
/// 編集履歴のどの版も (と `project.json` のドキュメントも) 参照する解析結果のハッシュでも、`data.pitch_marks` に並べた
/// ピッチマークのハッシュでもないファイルを消す。 そのほかのファイルとフォルダには触れない。 失敗は無視する。
fn remove_unreferenced_analysis(
    dir: &Path,
    data: &ProjectData,
    history: &HistoryData,
    fs: &dyn FileOps,
) {
    let Ok(entries) = fs.list_dir(&dir.join(ANALYSIS_DIR)) else {
        return;
    };
    let mut referenced: HashSet<[u8; 32]> = history
        .versions
        .iter()
        .chain(std::iter::once(&data.document))
        .flat_map(|document| document.tracks())
        .filter_map(|track| track.analysis.as_ref().map(|analysis| analysis.frames.0))
        .collect();
    referenced.extend(data.pitch_marks.iter().map(|hash| hash.0));
    for path in entries {
        let hash = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(analysis_hash_in_file_name);
        if hash.is_some_and(|hash| !referenced.contains(&hash.0)) {
            let _ = fs.remove_file(&path);
        }
    }
}

/// 1 ファイルぶんのパス。
struct Paths {
    name: PathBuf,
    tmp: PathBuf,
    bak: PathBuf,
}

impl Paths {
    fn new(dir: &Path, stem: &str, extension: &str) -> Paths {
        Paths {
            name: sibling(dir, stem, extension),
            tmp: sibling(dir, stem, &format!("{extension}.tmp")),
            bak: sibling(dir, stem, &format!("{extension}.bak")),
        }
    }
}

/// 保存 1 回ぶんの進み具合。 失敗したときに何を戻すかを持つ。
struct Save<'a> {
    fs: &'a dyn FileOps,
    history: Paths,
    project: Paths,
    /// 手順 2 で退避したファイル。
    backed_up_history: bool,
    backed_up_project: bool,
    /// 手順 3 で新しく置いたファイル。
    placed_history: bool,
    placed_project: bool,
}

impl<'a> Save<'a> {
    fn new(dir: &Path, fs: &'a dyn FileOps) -> Save<'a> {
        Save {
            fs,
            history: Paths::new(dir, "history", "bin"),
            project: Paths::new(dir, "project", "json"),
            backed_up_history: false,
            backed_up_project: false,
            placed_history: false,
            placed_project: false,
        }
    }

    fn run(&mut self, history_bytes: &[u8], project_bytes: &[u8]) -> Result<(), SaveError> {
        // 1. .tmp を書く
        if self.write_tmp_files(history_bytes, project_bytes).is_err() {
            self.remove_tmp_files();
            return Err(SaveError::WriteFailed);
        }
        // 2. 前の保存から残った .bak を消し、既存のファイルを .bak に退避する。 残った .bak を消せなければ何もせずに終える
        if self.remove_stale_baks().is_err() {
            self.remove_tmp_files();
            return Err(SaveError::WriteFailed);
        }
        // 2・3 の途中で失敗したら、この保存が変えたものだけを戻す
        if self.swap().is_err() {
            self.roll_back();
            return Err(SaveError::WriteFailed);
        }
        // 4. .bak を消す。 失敗しても、新しいファイルは置き換え済みなので成功として扱う
        if self.backed_up_history {
            let _ = self.fs.remove_file(&self.history.bak);
        }
        if self.backed_up_project {
            let _ = self.fs.remove_file(&self.project.bak);
        }
        Ok(())
    }

    fn write_tmp_files(&self, history_bytes: &[u8], project_bytes: &[u8]) -> io::Result<()> {
        self.write_new(&self.project.tmp, project_bytes)?;
        self.write_new(&self.history.tmp, history_bytes)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_new_file(self.fs, path, bytes)
    }

    fn remove_stale_baks(&self) -> io::Result<()> {
        for bak in [&self.history.bak, &self.project.bak] {
            if self.fs.exists(bak) {
                self.fs.remove_file(bak)?;
            }
        }
        Ok(())
    }

    /// 既存のファイルを `.bak` に退避し、`.tmp` を本来の名前にリネームする。
    fn swap(&mut self) -> io::Result<()> {
        if self.fs.exists(&self.history.name) {
            self.fs.rename(&self.history.name, &self.history.bak)?;
            self.backed_up_history = true;
        }
        if self.fs.exists(&self.project.name) {
            self.fs.rename(&self.project.name, &self.project.bak)?;
            self.backed_up_project = true;
        }
        self.fs.rename(&self.history.tmp, &self.history.name)?;
        self.placed_history = true;
        self.fs.rename(&self.project.tmp, &self.project.name)?;
        self.placed_project = true;
        Ok(())
    }

    /// 新しく置いたファイルを消し、退避したファイルを元の名前に戻し、残った `.tmp` を消す。
    /// 戻す処理自体の失敗は扱わない (退避ファイルを消さずに残す)。
    fn roll_back(&self) {
        if self.placed_project {
            let _ = self.fs.remove_file(&self.project.name);
        }
        if self.placed_history {
            let _ = self.fs.remove_file(&self.history.name);
        }
        if self.backed_up_project {
            let _ = self.fs.rename(&self.project.bak, &self.project.name);
        }
        if self.backed_up_history {
            let _ = self.fs.rename(&self.history.bak, &self.history.name);
        }
        self.remove_tmp_files();
    }

    fn remove_tmp_files(&self) {
        for tmp in [&self.project.tmp, &self.history.tmp] {
            if self.fs.exists(tmp) {
                let _ = self.fs.remove_file(tmp);
            }
        }
    }
}

// ---- 開く ----

fn read_all(fs: &dyn FileOps, path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs.open_read(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `dir` のプロジェクトを開く。
///
/// `.bak` の復元 → `project.json` を読む → `history.bin` を読む の順。 判定の順は、(1) `project.json` がない・JSON として
/// 読めない・`schema_version` が不正 → `CannotOpen` (フォルダそのものがないときは `FolderNotFound`)、(2) `schema_version` が現在の版より大きい → `NewerVersion`、
/// (3) そのほかの不正 → `CannotOpen`、(4) `history.bin` のヘッダーの版が現在の版より大きい → `NewerVersion`、
/// (5) `history.bin` のそのほかの不正 → `history: None`。 範囲の外の値は範囲の端にする。
pub fn read_project(
    dir: &Path,
    fs: &dyn FileOps,
    migrations: &Migrations,
) -> Result<OpenedProject, OpenError> {
    restore_baks(dir, fs);
    let current = migrations.current_version();

    // (1)
    let bytes = match read_all(fs, &dir.join(PROJECT_FILE)) {
        Ok(bytes) => bytes,
        // `project.json` を読めないときだけ、フォルダそのものがあるかを確かめる
        Err(_) => {
            return Err(match fs.metadata(dir) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => OpenError::FolderNotFound,
                _ => OpenError::CannotOpen,
            });
        }
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| OpenError::CannotOpen)?;
    let file_version = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .filter(|version| *version >= 1)
        .ok_or(OpenError::CannotOpen)?;
    // (2)
    if file_version > u64::from(current) {
        return Err(OpenError::NewerVersion);
    }
    let file_version = u32::try_from(file_version).map_err(|_| OpenError::CannotOpen)?;
    // (3)
    let migrated = migrations.migrate_project(value, file_version);
    let project = parse_project(&migrated, file_version).ok_or(OpenError::CannotOpen)?;
    // (4)(5)
    let history = read_history(dir, fs, migrations, file_version, &project)?;
    Ok(OpenedProject { project, history })
}

/// 解析結果のファイルを読んだ結果。
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisLoad {
    /// 使えた解析結果 (ハッシュと値)。 参照が現れる版の順 (古い順)、トラックの順。
    pub frames: Vec<(AnalysisHash, AnalysisFrames)>,
}

/// 開いたプロジェクトが参照する解析結果のファイル (`analysis\<ハッシュ>.bin`) を読み、検査する。
///
/// 読む対象は、`opened.history` があれば全版、なければ `opened.project.document` だけが参照するもの。
/// 読めない、形式として壊れている、全バイトの blake3 が名前と違う、参照するトラックのソースのサンプルレートと
/// 違う、のどれかのファイルは使えない。 使えないファイルが 1 つでもあれば、`opened.project.document` でそれを
/// 参照するトラックを解析結果なしにし、`opened.history` を `None` (編集履歴を読み込めなかった) にする。
/// 解析結果なしにしたトラックの音符を指す手の対応の行は、自分の側も相手の側も捨てる (解析し直すと音符の識別子が
/// 1 から振られ、別の音符を指すため)。
/// 戻り値には、使えたもののうち、結果の `opened.project.document` が参照するものだけを入れる。
pub fn read_project_analysis(
    dir: &Path,
    opened: &mut OpenedProject,
    fs: &dyn FileOps,
) -> AnalysisLoad {
    let references = analysis_references(opened);
    let mut usable: Vec<(AnalysisHash, AnalysisFrames)> = Vec::new();
    let mut unusable: HashSet<AnalysisHash> = HashSet::new();
    for (hash, source_hashes) in references {
        let frames = read_analysis_file(dir, &hash, fs).filter(|frames| {
            source_hashes.iter().all(|source_hash| {
                opened
                    .project
                    .sources
                    .iter()
                    .find(|source| source.hash == *source_hash)
                    .is_some_and(|source| source.sample_rate == frames.sample_rate())
            })
        });
        match frames {
            Some(frames) => usable.push((hash, frames)),
            None => {
                unusable.insert(hash);
            }
        }
    }
    if unusable.is_empty() {
        return AnalysisLoad { frames: usable };
    }
    let affected: Vec<_> = opened
        .project
        .document
        .tracks()
        .iter()
        .filter(|track| {
            track
                .analysis
                .as_ref()
                .is_some_and(|analysis| unusable.contains(&analysis.frames))
        })
        .map(|track| track.id)
        .collect();
    for id in affected {
        if let Some(document) = opened.project.document.with_track_analysis(id, None) {
            opened.project.document = document.without_matches_of(id);
        }
    }
    // 使えないファイルは、`history` がある場合は必ずどれかの版が参照している
    opened.history = None;
    let kept: HashSet<AnalysisHash> = opened
        .project
        .document
        .tracks()
        .iter()
        .filter_map(|track| track.analysis.as_ref().map(|analysis| analysis.frames))
        .collect();
    usable.retain(|(hash, _)| kept.contains(hash));
    AnalysisLoad { frames: usable }
}

/// ピッチマークの求め方の版のうち、開くときに捨てて求め直させる版 (f066。 版 1 は、2 つ目以降のマークが別の山へ乗り移る)。
/// vox-io は vox-analysis に依存しないため、今の版とは別にここへ置く。 これより新しい版は求め直さずに使う。
const DISCARDED_PITCH_MARK_METHOD_VERSION: u32 = 1;

/// 開いたプロジェクトの `pitch_marks` に並ぶピッチマークのファイル (`analysis\<ハッシュ>.bin`) を読み、検査する。
///
/// `read_project_analysis` の後に呼ぶ (解析結果が使えず編集履歴を捨てた後の `opened` で、参照する版を決める)。
/// 参照を決める版は、`opened.history` があれば全版、なければ `opened.project.document` だけ。 次のファイルは捨てる:
/// 読めない、形式として壊れている、全バイトの blake3 が名前と違う、求め方の版が 1 (捨てた組は、ピッチマークだけを求める
/// ジョブが求め直す。 ファイルは消さない)、ヘッダーの (音源、解析のフレームの値) の組を
/// 参照する版のトラックがない、サンプルレートが `opened.project.sources` のその音源の項目と違う (項目がなければ捨てる。
/// 音源のファイルが参照切れでも、項目と合えば使う)、最後のマークがその項目のフレーム数以上。 捨てたものがあっても
/// `opened` は変えない。 同じ組の使えるファイルが 2 つ以上あれば、`pitch_marks` の列の最初のものだけを返す。
/// 戻り値は `pitch_marks` の列の順。
pub fn read_project_pitch_marks(
    dir: &Path,
    opened: &OpenedProject,
    fs: &dyn FileOps,
) -> Vec<(PitchMarks, PitchMarksHash)> {
    let references = analysis_references(opened);
    let mut loaded: Vec<(PitchMarks, PitchMarksHash)> = Vec::new();
    for hash in &opened.project.pitch_marks {
        let Some(marks) = read_pitch_marks_file(dir, hash, fs) else {
            continue;
        };
        // 重複の判定より前に捨てる。 同じ組の版 1 と版 2 が並べば、版 2 を使う
        if marks.method_version() == DISCARDED_PITCH_MARK_METHOD_VERSION {
            continue;
        }
        let referenced = references.iter().any(|(analysis, sources)| {
            analysis == marks.analysis() && sources.contains(marks.source())
        });
        let matches_source = opened
            .project
            .sources
            .iter()
            .find(|source| source.hash == *marks.source())
            .is_some_and(|source| {
                source.sample_rate == marks.sample_rate()
                    && marks
                        .marks()
                        .last()
                        .is_none_or(|last| last.0 < source.frames.0)
            });
        let duplicated = loaded.iter().any(|(listed, _)| {
            listed.source() == marks.source() && listed.analysis() == marks.analysis()
        });
        if referenced && matches_source && !duplicated {
            loaded.push((marks, *hash));
        }
    }
    loaded
}

/// `analysis\<ハッシュ>.bin` を読み、全バイトの blake3 が名前と合い、形式として正しければ値を返す。
fn read_pitch_marks_file(
    dir: &Path,
    hash: &PitchMarksHash,
    fs: &dyn FileOps,
) -> Option<PitchMarks> {
    let path = dir.join(ANALYSIS_DIR).join(pitch_marks_file_name(hash));
    let bytes = read_all(fs, &path).ok()?;
    if pitch_marks_hash(&bytes) != *hash {
        return None;
    }
    decode_pitch_marks(&bytes)
}

/// 読む対象の解析結果のハッシュと、それを参照するトラックのソースのハッシュ。 重複なく、参照が現れる順。
fn analysis_references(opened: &OpenedProject) -> Vec<(AnalysisHash, Vec<SourceHash>)> {
    let documents: Vec<&Document> = match &opened.history {
        Some(history) => history.versions.iter().collect(),
        None => vec![&opened.project.document],
    };
    let mut references: Vec<(AnalysisHash, Vec<SourceHash>)> = Vec::new();
    for track in documents.iter().flat_map(|document| document.tracks()) {
        let Some(analysis) = &track.analysis else {
            continue;
        };
        match references
            .iter_mut()
            .find(|(hash, _)| *hash == analysis.frames)
        {
            Some((_, sources)) => {
                if !sources.contains(&track.source) {
                    sources.push(track.source);
                }
            }
            None => references.push((analysis.frames, vec![track.source])),
        }
    }
    references
}

/// `analysis\<ハッシュ>.bin` を読み、全バイトの blake3 が名前と合い、形式として正しければ値を返す。
fn read_analysis_file(dir: &Path, hash: &AnalysisHash, fs: &dyn FileOps) -> Option<AnalysisFrames> {
    let path = dir.join(ANALYSIS_DIR).join(analysis_file_name(hash));
    let bytes = read_all(fs, &path).ok()?;
    if analysis_hash(&bytes) != *hash {
        return None;
    }
    decode_analysis_frames(&bytes)
}

/// 前の保存や戻す処理が途中で落ちて残った `.bak` を元の名前に戻す。 戻す処理の失敗は無視する (そのあとの読み取りが失敗として扱う)。
///
/// `project.json` がなければ、残っている `.bak` をすべて戻す (どれもその保存で退避したものだから)。
/// `project.json` があり `history.bin` がなければ、`history.bin.bak` だけを戻す (古い `project.json.bak` で
/// 新しい `project.json` を上書きしないため)。 両方あれば何もしない。
fn restore_baks(dir: &Path, fs: &dyn FileOps) {
    let history = Paths::new(dir, "history", "bin");
    let project = Paths::new(dir, "project", "json");
    if !fs.exists(&project.name) {
        for paths in [&history, &project] {
            if fs.exists(&paths.bak) {
                if fs.exists(&paths.name) {
                    let _ = fs.remove_file(&paths.name);
                }
                let _ = fs.rename(&paths.bak, &paths.name);
            }
        }
    } else if !fs.exists(&history.name) && fs.exists(&history.bak) {
        let _ = fs.rename(&history.bak, &history.name);
    }
}

/// `history.bin` を読む。 `Err` は (4) のアプリより新しい版だけ。 読めない場合は `Ok(None)`。
fn read_history(
    dir: &Path,
    fs: &dyn FileOps,
    migrations: &Migrations,
    project_file_version: u32,
    project: &ProjectData,
) -> Result<Option<HistoryData>, OpenError> {
    let Ok(bytes) = read_all(fs, &dir.join(HISTORY_FILE)) else {
        return Ok(None);
    };
    if bytes.len() < HISTORY_HEADER_LEN {
        return Ok(None);
    }
    let header_version = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    // (4) マジックの検査より先に、ヘッダーの版が現在の版より大きいかを判定する
    if header_version > migrations.current_version() {
        return Err(OpenError::NewerVersion);
    }
    if bytes[..8] != HISTORY_MAGIC[..]
        || header_version < 1
        || header_version != project_file_version
    {
        return Ok(None);
    }
    let Ok(value) = serde_json::from_slice::<Value>(&bytes[HISTORY_HEADER_LEN..]) else {
        return Ok(None);
    };
    let migrated = migrations.migrate_history(value, header_version);
    let history = parse_history(&migrated, &project.sources, header_version).filter(|history| {
        // `versions[current]` が `project.json` の `document` と同じであること
        history.versions[history.current] == project.document
    });
    Ok(history)
}
