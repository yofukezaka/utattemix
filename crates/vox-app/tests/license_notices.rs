//! リポジトリに置いた `THIRD-PARTY-NOTICES.txt` (一覧の文書) の中身を確かめる。
//!
//! 文書は `scripts/update-license-notices.ps1` が作る。 ここで落ちたときは、直す先は文書ではなく、スクリプトか `licenses/` である。
//! 依存を変えた後など、一覧が古いだけのときは `pwsh scripts/update-license-notices.ps1` を流して作り直す。

use std::collections::HashSet;
use std::path::Path;

/// feature doc `2026-12-22-f151-license-notices.md` の `### Microsoft の C ランタイムの文` の全文
const RUNTIME_STATEMENT: &str = "Microsoft の C ランタイムについて

Utattemix の実行ファイルには、Microsoft の C ランタイムという部品の一部が入っています。 この部分は、Utattemix の MIT ライセンスの対象外です。

Utattemix を使う人と配る人は、この Microsoft の部分について、次のことをしないでください。

・部品の著作権などの表示を変えること
・Microsoft の製品である、または Microsoft が公認していると誤解させること
・Windows 以外で動かすために配ること
・悪意のある、または違法なプログラムに入れること

このほかは、Microsoft の定める条件に従います。
これらの条件は、Microsoft の部分だけに当てはまります。 ほかの部分の MIT ライセンスは変わりません。

Microsoft の条件は、Visual Studio と Windows SDK の使用許諾契約書にあります。
・Visual Studio: 製品と版ごとの契約書を、次の場所で読めます。
  https://visualstudio.microsoft.com/license-terms/
・Windows SDK: Windows SDK に付いている「sdk_license.rtf」で読めます。

Microsoft は Utattemix を作っておらず、公認もサポートもしていません。";

/// 文書の中身を確かめる失敗の文に添える、直し方
const REBUILD_HINT: &str =
    "一覧が古いときは `pwsh scripts/update-license-notices.ps1` を流して作り直す";

const APP_HEADING: &str = "Utattemix は MIT ライセンスのソフトウェアです。";
const LIST_HEADING: &str = "Utattemix は、次のソフトウェアとフォントを使っています。";

/// フォントと標準ライブラリの行の名前。 `Cargo.lock` にはない
const ROWS_OUTSIDE_LOCK_FILE: [&str; 6] = [
    "Hack",
    "Noto Emoji",
    "Ubuntu Light",
    "emoji-icon-font",
    "egui-icons",
    "Rust の標準ライブラリ",
];

/// リポジトリのファイルを読み、改行を LF にそろえる
fn read_repository_file(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path))
        .unwrap_or_else(|error| panic!("{path} を読めない: {error}"))
        .replace("\r\n", "\n")
}

/// 文書を `=` 80 文字の行で分ける。 アプリのライセンス、C ランタイムの文、一覧、許諾文の 4 つになる
fn read_sections() -> Vec<String> {
    let separator = format!("\n\n{}\n\n", "=".repeat(80));
    let sections: Vec<String> = read_repository_file("THIRD-PARTY-NOTICES.txt")
        .split(&separator)
        .map(str::to_owned)
        .collect();
    assert_eq!(sections.len(), 4, "文書の区切りの数が違う。 {REBUILD_HINT}");
    sections
}

/// 一覧の行。 1 行は `名前 版 | ライセンスの式`
fn list_rows(sections: &[String]) -> Vec<String> {
    let rows = sections[2].strip_prefix(&format!("{LIST_HEADING}\n\n"));
    assert!(
        rows.is_some(),
        "一覧が見出しの文で始まらない。 {REBUILD_HINT}"
    );
    rows.unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn name_and_version(row: &str) -> (&str, &str) {
    let parts = row
        .split_once(" | ")
        .and_then(|(package, _)| package.rsplit_once(' '));
    assert!(
        parts.is_some(),
        "一覧の行の形が違う: {row}。 {REBUILD_HINT}"
    );
    parts.unwrap_or_default()
}

/// `Cargo.lock` の `[[package]]` の名前と版
fn locked_packages() -> HashSet<(String, String)> {
    let value = |line: Option<&str>, key: &str| {
        line.and_then(|line| line.strip_prefix(key))
            .map(|rest| rest.trim_matches('"').to_owned())
    };
    read_repository_file("Cargo.lock")
        .split("[[package]]\n")
        .skip(1)
        .filter_map(|block| {
            let mut lines = block.lines();
            let name = value(lines.next(), "name = ")?;
            let version = value(lines.next(), "version = ")?;
            Some((name, version))
        })
        .collect()
}

/// 許諾文の節に、`対象:` の行に `target` があり、本文に `phrase` がある文があるか
fn has_notice(texts: &str, target: &str, phrase: &str) -> bool {
    let start = format!("\n{}\n対象: ", "-".repeat(80));
    format!("\n{texts}").split(&start).any(|block| {
        block.split_once('\n').is_some_and(|(targets, body)| {
            targets.split(", ").any(|name| name == target) && body.contains(phrase)
        })
    })
}

/// ドライブ名で始まるパス (`C:\`、`d:/` など) を含むか。 `https://` は数えない
fn contains_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(3).enumerate().any(|(index, window)| {
        window[0].is_ascii_alphabetic()
            && window[1] == b':'
            && (window[2] == b'\\' || window[2] == b'/')
            && (index == 0 || !bytes[index - 1].is_ascii_alphanumeric())
    })
}

#[test]
fn drive_path_detection_ignores_urls() {
    assert!(contains_drive_path(r"C:\work"));
    assert!(contains_drive_path("(d:/work)"));
    assert!(!contains_drive_path("https://example.invalid/"));
}

#[test]
fn notices_start_with_app_license_then_runtime_statement_then_list() {
    let sections = read_sections();
    let license = read_repository_file("LICENSE.md");

    assert_eq!(
        sections[0],
        format!("{APP_HEADING}\n\n{}", license.trim_end_matches('\n')),
        "{REBUILD_HINT}"
    );
    assert_eq!(sections[1], RUNTIME_STATEMENT, "{REBUILD_HINT}");
    assert_eq!(
        sections[2].lines().next(),
        Some(LIST_HEADING),
        "{REBUILD_HINT}"
    );
}

#[test]
fn placed_runtime_statement_is_the_statement_of_the_spec() {
    let placed = read_repository_file("licenses/ms-c-runtime.txt");
    let body = placed.split_once("\n---\n").map(|(_, body)| body);

    assert_eq!(
        body.map(|body| body.trim_end_matches('\n')),
        Some(RUNTIME_STATEMENT)
    );
}

#[test]
fn list_rows_are_unique_and_locked() {
    let rows = list_rows(&read_sections());
    let locked = locked_packages();

    let mut seen = HashSet::new();
    for row in &rows {
        let (name, version) = name_and_version(row);
        assert!(
            seen.insert((name, version)),
            "行が重なる: {row}。 {REBUILD_HINT}"
        );
        if !ROWS_OUTSIDE_LOCK_FILE.contains(&name) {
            assert!(
                locked.contains(&(name.to_owned(), version.to_owned())),
                "Cargo.lock にない: {row}。 {REBUILD_HINT}"
            );
        }
    }
}

#[test]
fn list_has_crates_fonts_and_standard_library() {
    let rows = list_rows(&read_sections());

    for expected in [
        "cpal 0.18.2 | Apache-2.0",
        "Hack 0.38.0 | MIT AND Bitstream-Vera",
        "Noto Emoji 0.38.0 | OFL-1.1",
        "Ubuntu Light 0.38.0 | Ubuntu-font-1.0",
        "emoji-icon-font 0.38.0 | MIT",
        "egui-icons 0.38.0 | MIT",
        "Rust の標準ライブラリ 1.100.1 | MIT OR Apache-2.0",
    ] {
        assert!(
            rows.iter().any(|row| row == expected),
            "行がない: {expected}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn list_has_no_build_only_or_test_only_crates() {
    let rows = list_rows(&read_sections());

    for name in ["proc-macro2", "syn", "egui_kittest"] {
        assert!(
            !rows.iter().any(|row| row.starts_with(&format!("{name} "))),
            "実行ファイルに入らないクレートが載っている: {name}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn symphonia_crates_have_their_source_locations() {
    let texts = &read_sections()[3];

    for name in [
        "symphonia",
        "symphonia-bundle-flac",
        "symphonia-bundle-mp3",
        "symphonia-codec-vorbis",
        "symphonia-common",
        "symphonia-core",
        "symphonia-format-ogg",
        "symphonia-metadata",
    ] {
        let line = format!("\n{name} 0.6.1 のソース: https://crates.io/crates/{name}/0.6.1\n");
        assert!(
            texts.contains(&line),
            "ソースの入手先がない: {name}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn notices_name_the_chosen_blake3_license_and_chromium_authors() {
    let texts = &read_sections()[3];

    for phrase in [
        "\nblake3 は、選べるライセンスのうち Apache-2.0 を選んだ。\n",
        "The Chromium Authors",
        "Copyright 2018 The Chromium Authors. All rights reserved.",
    ] {
        assert!(
            texts.contains(phrase),
            "文がない: {phrase}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn notices_name_the_accesskit_and_kurbo_authors() {
    let texts = &read_sections()[3];

    for phrase in ["The AccessKit Authors", "The kurbo Authors"] {
        assert!(
            texts.contains(phrase),
            "文がない: {phrase}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn notices_have_the_statements_written_in_crate_sources() {
    let texts = &read_sections()[3];

    for (target, phrase) in [
        (
            "tracing-subscriber 0.3.23",
            "Copyright © 2005-2020 Rich Felker, et al.",
        ),
        (
            "cursor-icon 1.2.0",
            "Copyright © 2023 World Wide Web Consortium",
        ),
        (
            "winit 0.30.13",
            "Copyright © 2021 World Wide Web Consortium",
        ),
        (
            "libm 0.2.16",
            "Developed at SunPro, a Sun Microsystems, Inc. business.",
        ),
        ("libm 0.2.16", "Copyright (c) 2005 David Schultz"),
        ("libm 0.2.16", "Copyright (c) 2021-2022 Alexei Sibidanov."),
        ("image 0.25.10", "Copyright (c) 2018 Guillaume Gomez"),
        ("serde_json 1.0.157", "copyright Alexander Huszagh."),
        (
            "Rust の標準ライブラリ 1.100.1",
            "Copyright 2015 Andrew Gallant, bluss and Nicolas Koch",
        ),
        (
            "Rust の標準ライブラリ 1.100.1",
            "Developed at SunPro, a Sun Microsystems, Inc. business.",
        ),
    ] {
        assert!(
            has_notice(texts, target, phrase),
            "{target} の文がない: {phrase}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn notices_have_no_local_paths() {
    let document = read_repository_file("THIRD-PARTY-NOTICES.txt");

    assert!(!contains_drive_path(&document), "ドライブ名のパスがある");
    assert!(!document.contains(".cargo"));
    assert!(!document.contains("Users"));
}
