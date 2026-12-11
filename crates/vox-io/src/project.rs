//! プロジェクト (フォルダ形式) の保存と読み込み。 `project.json` と `history.bin` の形式、保存の手順、
//! 開くときの `.bak` の復元と検査、スキーマバージョンの移行を持つ。 ユーザー向けの文は持たず、種類だけを返す。

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use vox_model::{Document, Source, ViewSettings};

use crate::fs_ops::FileOps;
use crate::project_format::{
    HISTORY_HEADER_LEN, HISTORY_MAGIC, encode_history, encode_project, parse_history, parse_project,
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
}

/// 版 n の JSON を版 n + 1 の JSON にする関数。
pub type MigrationFn = fn(Value) -> Value;

/// スキーマバージョンの移行関数の列。 テストから列を与えられる。 `Default` は現在の版 (2) までの移行関数を持つ。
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
            project: vec![migrate_project_v1_to_v2],
            history: vec![migrate_history_v1_to_v2],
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
    let project_bytes = serialize_project(data, schema_version).ok_or(SaveError::WriteFailed)?;
    let history_bytes = serialize_history(history, schema_version).ok_or(SaveError::WriteFailed)?;
    check_destination(dir, fs)?;
    fs.create_dir_all(dir).map_err(|_| SaveError::WriteFailed)?;
    let mut save = Save::new(dir, fs);
    save.run(&history_bytes, &project_bytes)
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

    /// `path` に `bytes` を新しく書き、書き込み口を閉じてからディスクに書き出す。 前の保存が落ちて残った同名のファイルは消す。
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.fs.exists(path) {
            self.fs.remove_file(path)?;
        }
        let mut writer = self.fs.create_new(path)?;
        writer.write_all(bytes)?;
        writer.flush()?;
        drop(writer);
        self.fs.sync_all(path)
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
/// 読めない・`schema_version` が不正 → `CannotOpen`、(2) `schema_version` が現在の版より大きい → `NewerVersion`、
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
    let bytes = read_all(fs, &dir.join(PROJECT_FILE)).map_err(|_| OpenError::CannotOpen)?;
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
    let project = parse_project(&migrated).ok_or(OpenError::CannotOpen)?;
    // (4)(5)
    let history = read_history(dir, fs, migrations, file_version, &project)?;
    Ok(OpenedProject { project, history })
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
    let history = parse_history(&migrated, &project.sources).filter(|history| {
        // `versions[current]` が `project.json` の `document` と同じであること
        history.versions[history.current] == project.document
    });
    Ok(history)
}
