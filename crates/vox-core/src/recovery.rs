//! 異常終了で残った自動保存のセッションの検出と復旧 (f007)。 ユーザー向けの文は持たず、状態の種類だけを返す
//! (文は vox-app が組み立てる)。

use std::path::{Path, PathBuf};

use serde_json::Value;
use vox_io::autosave_files::{AutosaveFs, LOCK_FILE, PROJECT_FILE, SESSION_FILE, SessionDir};

/// `session.json` の `saved_at` に許す最大値 (9999-12-31 23:59:59 UTC の Unix 秒)。
const SAVED_AT_MAX: i64 = 253_402_300_799;

/// 異常終了で残った自動保存のセッション。 提案のダイアログに出す内容を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftoverSession {
    /// セッションのフォルダ。
    pub folder: PathBuf,
    /// 自動保存を始めた時点の壁時計の時刻 (Unix 秒)。
    pub saved_at: i64,
    /// 元のプロジェクトのフォルダの絶対パス。 一度も保存していなければ `None`。
    pub project_path: Option<PathBuf>,
}

/// 提案する残ったセッションと、扱いが決まるまで開いたままにする `session.lock`。
pub(crate) struct Held {
    pub(crate) leftover: LeftoverSession,
    pub(crate) dir: SessionDir,
}

/// セッションのフォルダの名前が `^[0-9]+-[0-9]+(-[0-9]+)?$` に一致するか。
pub(crate) fn is_session_folder_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('-').collect();
    (parts.len() == 2 || parts.len() == 3)
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// `session.json` を検査して、`(saved_at, project_path)` を返す。 次のどれかに当たれば `None`: JSON として読めない、
/// `saved_at` のキーがない、`saved_at` が 0 以上 253402300799 以下の整数でない (`1000.0`、`1e3` のような形も
/// 整数でない)、`project_path` のキーがない、`project_path` が文字列でも `null` でもない、`project_path` が空の
/// 文字列か絶対パスでない文字列。
pub(crate) fn parse_session_json(bytes: &[u8]) -> Option<(i64, Option<PathBuf>)> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let object = value.as_object()?;
    let saved_at = object.get("saved_at")?.as_i64()?;
    if !(0..=SAVED_AT_MAX).contains(&saved_at) {
        return None;
    }
    let project_path = match object.get("project_path")? {
        Value::Null => None,
        Value::String(text) => {
            let path = PathBuf::from(text);
            if text.is_empty() || !path.is_absolute() {
                return None;
            }
            Some(path)
        }
        _ => return None,
    };
    Some((saved_at, project_path))
}

/// 自動保存のフォルダ `root` の下の、自分 (`own_folder`) 以外のセッションのフォルダを調べて、提案するものを
/// 提案する順 (`saved_at` の新しい順、同じならフォルダ名の降順) に返す。
///
/// - 名前が `^[0-9]+-[0-9]+(-[0-9]+)?$` に一致するフォルダだけを対象にし、それ以外 (ファイルを含む) は変えない
/// - `session.lock` は、既存のファイルだけを開くモードで排他で開く。 ない・開けないものには触らない
/// - 開けたもののうち `project.json` がないものは、提案せずに消す
/// - `session.json` を検査して、無効なものは無視する (`session.lock` を閉じ、変えない)
/// - 残ったものの `session.lock` は、扱いが決まるまで開いたままにする
pub(crate) fn scan(fs: &dyn AutosaveFs, root: &Path, own_folder: Option<&Path>) -> Vec<Held> {
    let Ok(entries) = fs.list_dir(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for folder in entries {
        let is_candidate = folder
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_session_folder_name);
        if !is_candidate || own_folder == Some(folder.as_path()) || !fs.is_dir(&folder) {
            continue;
        }
        let Ok(lock) = fs.open_lock_existing(&folder.join(LOCK_FILE)) else {
            continue;
        };
        let mut dir = SessionDir::adopt(folder.clone(), lock);
        if !fs.exists(&folder.join(PROJECT_FILE)) {
            // 最初の自動保存の前に終わったもの。 提案せずに消す
            dir.remove(fs);
            continue;
        }
        let parsed = fs
            .read_file(&folder.join(SESSION_FILE))
            .ok()
            .and_then(|bytes| parse_session_json(&bytes));
        let Some((saved_at, project_path)) = parsed else {
            // 無視する (`dir` を捨てて `session.lock` を閉じる)
            continue;
        };
        found.push(Held {
            leftover: LeftoverSession {
                folder,
                saved_at,
                project_path,
            },
            dir,
        });
    }
    found.sort_by(|a, b| {
        b.leftover
            .saved_at
            .cmp(&a.leftover.saved_at)
            .then_with(|| folder_name(&b.leftover.folder).cmp(folder_name(&a.leftover.folder)))
    });
    found
}

fn folder_name(folder: &Path) -> &str {
    folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}
