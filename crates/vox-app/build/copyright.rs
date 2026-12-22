//! `LICENSE.md` から著作権の行を取り出す。 `build.rs` と `tests/exe_properties.rs` が `#[path]` で同じファイルを共有する

/// 著作権の行の目印。 行頭がこの文字で始まる行を、著作権の行とする
const COPYRIGHT_PREFIX: &str = "Copyright (c)";

/// `Copyright (c)` で始まる行をちょうど 1 つ取り出す。 行末の空白と CR は除く。 行頭の空白は取り除かないので、空白で始まる行と、本文の途中に目印を含む行は当てはまらない。
/// 0 行または 2 行以上のときは、`LICENSE.md` と見つかった行の数を入れた文を返す
pub fn copyright_line(license: &str) -> Result<String, String> {
    let lines: Vec<&str> = license
        .lines()
        .map(str::trim_end)
        .filter(|line| line.starts_with(COPYRIGHT_PREFIX))
        .collect();
    match lines.as_slice() {
        [line] => Ok((*line).to_string()),
        _ => Err(format!(
            "LICENSE.md に、`{COPYRIGHT_PREFIX}` で始まる行が {} 行ある。 ちょうど 1 行が要る",
            lines.len()
        )),
    }
}
