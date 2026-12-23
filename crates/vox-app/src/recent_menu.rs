//! 「最近使ったプロジェクト」のサブメニューの項目の名前。 項目はフォルダの名前で、同じ名前 (大文字と小文字を区別しない)
//! が 2 つ以上あるときは、それらすべてに場所を添える。 長い場所は一部を省く。

use std::path::{Component, Path, PathBuf};

/// 場所を添えるときの、場所の最大の文字数 (char)。
pub const MAX_LOCATION_CHARS: usize = 60;

/// フォルダの名前。 名前を持たないパス (ドライブの根など) は、パス全体。
fn folder_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// 一覧 `paths` の各項目の名前 (一覧と同じ順)。 `<フォルダの名前>`。 同じ名前 (大文字と小文字を区別しない) が
/// 2 つ以上あれば、それらのすべてを `<フォルダの名前>（<場所>）` にする。 場所はフォルダの親のパスで、長ければ省く。
pub fn recent_labels(paths: &[PathBuf]) -> Vec<String> {
    let names: Vec<String> = paths.iter().map(|path| folder_name(path)).collect();
    let keys: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    paths
        .iter()
        .zip(&names)
        .map(|(path, name)| {
            let key = name.to_lowercase();
            if keys.iter().filter(|other| **other == key).count() < 2 {
                return name.clone();
            }
            match path.parent() {
                Some(parent) => {
                    format!("{name}（{}）", elide_location(parent, MAX_LOCATION_CHARS))
                }
                None => name.clone(),
            }
        })
        .collect()
}

/// `text` の末尾の `count` 文字。
fn last_chars(text: &str, count: usize) -> String {
    let skip = text.chars().count().saturating_sub(count);
    text.chars().skip(skip).collect()
}

/// 場所 `path` を `max_chars` 文字 (char) 以内にして返す。 収まるときはそのまま。 収まらないときは、先頭の要素
/// (ドライブ、例 `C:\`) + `…\` + 末尾の要素から、全体が `max_chars` 文字以内に収まるだけを残す。 先頭の要素を付けると
/// 末尾の 1 要素さえ収まらないときは、先頭の要素を外して `…\` + 末尾の 1 要素にする。 それでも収まらないときは、
/// その要素の末尾 `max_chars - 1` 文字の前に `…` を付ける。 省いたときは、必ず `…` が付く。
pub fn elide_location(path: &Path, max_chars: usize) -> String {
    let full = path.to_string_lossy();
    if full.chars().count() <= max_chars {
        return full.into_owned();
    }
    let mut head = String::new();
    let mut names: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => head.push_str(&prefix.as_os_str().to_string_lossy()),
            Component::RootDir => head.push('\\'),
            other => names.push(other.as_os_str().to_string_lossy().into_owned()),
        }
    }
    let Some(last) = names.last() else {
        return format!("…{}", last_chars(&full, max_chars.saturating_sub(1)));
    };
    let prefix = format!("{head}…\\");
    let prefix_chars = prefix.chars().count();
    let last_chars_count = last.chars().count();
    if prefix_chars + last_chars_count > max_chars {
        // 先頭の要素は付けられない。 省いた印は残す
        let mark = "…\\";
        return if last_chars_count + mark.chars().count() <= max_chars {
            format!("{mark}{last}")
        } else {
            format!("…{}", last_chars(last, max_chars.saturating_sub(1)))
        };
    }
    let mut tail = last.clone();
    for name in names[..names.len() - 1].iter().rev() {
        let candidate = format!("{name}\\{tail}");
        if prefix_chars + candidate.chars().count() > max_chars {
            break;
        }
        tail = candidate;
    }
    format!("{prefix}{tail}")
}
