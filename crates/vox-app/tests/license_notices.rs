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

/// `licenses/ms-separator-dlls.txt` の全文。 C ランタイムの文の後に続ける
const SEPARATOR_RUNTIME_STATEMENT: &str = "ボーカルの分離に使う部品について

「onnxruntime.dll」にも、Microsoft の C と C++ のランタイムの一部が入っています。 「dxcompiler.dll」は Microsoft が配っている部品で、Microsoft の条件が当たる可能性があります。

この 2 つの Microsoft の部分にも、上に書いた「しないでください」の 4 つと、Microsoft の定める条件が当てはまります。";

/// 配る DLL の部品の行。 ADR 0058 の `## 配る DLL の再配布` の部品 (Microsoft のランタイムは、C ランタイムの節の文で扱う) と、
/// 部品のソースの中にある、別の許諾の文をまとめた行
const DLL_ROWS: [&str; 22] = [
    "ONNX Runtime 1.31.1 (onnxruntime.dll) | MIT",
    "Dawn と Tint v20260916.214021 (onnxruntime.dll) | BSD-3-Clause",
    "Abseil 20250814.0 (onnxruntime.dll) | Apache-2.0",
    "FlatBuffers 23.5.26 (onnxruntime.dll) | Apache-2.0",
    "ONNX 1.22.0 (onnxruntime.dll) | Apache-2.0",
    "protobuf-lite 33.6 (onnxruntime.dll) | BSD-3-Clause",
    "RE2 2024-07-02 (onnxruntime.dll) | BSD-3-Clause",
    "utf8_range 33.6 (onnxruntime.dll) | MIT",
    "cpuinfo 66ee79c (onnxruntime.dll) | BSD-2-Clause",
    "GSL 4.2.1 (onnxruntime.dll) | MIT",
    "SafeInt 3.0.28 (onnxruntime.dll) | MIT",
    "nlohmann/json 3.11.3 (onnxruntime.dll) | MIT",
    "WIL 1.0.250325.1 (onnxruntime.dll) | MIT",
    "RenderDoc の API のヘッダー 1.40 (onnxruntime.dll) | MIT",
    "Boost.Mp11 1.82.0 (onnxruntime.dll) | BSL-1.0",
    "Eigen 1d8b82b (onnxruntime.dll) | MPL-2.0",
    "Eigen のソースの中の表示 1d8b82b (onnxruntime.dll) | BSD-3-Clause",
    "ONNX Runtime の MPL-2.0 のファイル 1.31.1 (onnxruntime.dll) | MPL-2.0",
    "DirectXShaderCompiler 1.8.2502 (dxcompiler.dll) | NCSA",
    "SPIRV-Tools 4d2f0b4 (dxcompiler.dll) | Apache-2.0",
    "SPIRV-Headers 3f17b2a (dxcompiler.dll) | MIT",
    "DirectX-Headers 980971e (dxcompiler.dll) | MIT",
];

/// onnxruntime.dll にコンパイルしたソースと、読んだヘッダーの中にある許諾の文。 (対象, 本文にある語句)
const SOURCE_NOTICES: [(&str, &str); 49] = [
    (
        "RE2 2024-07-02",
        "Copyright (c) 2002 by Lucent Technologies.",
    ),
    ("RE2 2024-07-02", "provided that this entire notice"),
    (
        "Dawn と Tint v20260916.214021",
        "Copyright (c) 2019, \"WebGPU native\" developers",
    ),
    (
        "Dawn と Tint v20260916.214021",
        "Copyright (c) 2009 The Chromium Authors. All rights reserved.",
    ),
    (
        "nlohmann/json 3.11.3",
        "Copyright (c) 2009 Florian Loitsch.",
    ),
    (
        "nlohmann/json 3.11.3",
        "Copyright (c) 2008-2009 Bjoern Hoehrmann",
    ),
    (
        "nlohmann/json 3.11.3",
        "SPDX-FileCopyrightText: 2016-2021 Evan Nemerson",
    ),
    (
        "nlohmann/json 3.11.3",
        "SPDX-FileCopyrightText: 2018 The Abseil Authors",
    ),
    (
        "Abseil 20250814.0",
        "Copyright 2016 Google Inc. All Rights Reserved.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright 2015 The TensorFlow Authors.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright 2016 The TensorFlow Authors.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2016-present, Facebook, Inc.",
    ),
    ("ONNX Runtime 1.31.1", "Copyright 2024 Arm Limited"),
    ("ONNX Runtime 1.31.1", "Copyright 2026 Arm Limited"),
    ("ONNX Runtime 1.31.1", "Oracle and/or its affiliates"),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) Intel Corporation. All rights reserved.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2020 Intel Corporation.",
    ),
    ("ONNX Runtime 1.31.1", "Copyright(C) 2019 Intel Corporation"),
    ("ONNX Runtime 1.31.1", "Copyright(C) 2022 Intel Corporation"),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2023 NVIDIA Corporation.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2025 NVIDIA CORPORATION & AFFILIATES.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2023 Advanced Micro Devices, Inc.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) Huawei. All rights reserved.",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2019, NXP Semiconductor, Inc.",
    ),
    // ソースが由来を書き、ONNX Runtime の `ThirdPartyNotices.txt` に文があるもの (PyTorch と Caffe2、Caffe、scikit-learn、dlfcn-win32、Pillow)
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2011-2012 NEC Laboratories America (Koray Kavukcuoglu)",
    ),
    (
        "ONNX Runtime 1.31.1",
        "Copyright (c) 2014-2017 The Regents of the University of California (Regents)",
    ),
    ("ONNX Runtime 1.31.1", "The scikit-learn developers."),
    (
        "ONNX Runtime 1.31.1",
        "dlfcn-win32/dlfcn-win32 is licensed under the MIT License",
    ),
    ("ONNX Runtime 1.31.1", "1997-2011 by Secret Labs AB"),
    (
        "ONNX Runtime の MPL-2.0 のファイル 1.31.1",
        "https://github.com/microsoft/onnxruntime/blob/6af1a932e2286d5c58166085d24c68783033edee/include/onnxruntime/core/platform/Barrier.h",
    ),
    (
        "ONNX Runtime の MPL-2.0 のファイル 1.31.1",
        "https://github.com/microsoft/onnxruntime/blob/6af1a932e2286d5c58166085d24c68783033edee/include/onnxruntime/core/platform/EigenNonBlockingThreadPool.h",
    ),
    (
        "ONNX Runtime の MPL-2.0 のファイル 1.31.1",
        "Copyright (C) 2016 Dmitry Vyukov",
    ),
    (
        "ONNX Runtime の MPL-2.0 のファイル 1.31.1",
        "Mozilla Public License Version 2.0",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (c) 2014-2015, Open Source Robotics Foundation",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (c) 2011, Intel Corporation.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (c) 2001 Intel Corporation.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (c) Fabian Giesen, 2016",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (c) 1994 by Xerox Corporation.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (c) 1998-2003 by the University of Florida.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright 2017 The TensorFlow Authors.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright 1984, 1987, 1992, 2000 by Stephen L. Moshier",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright 1985, 1987, 1992 by Stephen L. Moshier",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (c) 2006, Timothy A. Davis.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "LDL Copyright (c) 2005 by Timothy A. Davis.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "See LEGAL.TXT for all the legal information.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "Copyright (C) 2005, the Regents of the University of Minnesota",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "released under the terms of the GNU LGPL:",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "However, Yousef Saad gave us permission to relicense his ILUT code to MPL2.",
    ),
    (
        "Eigen のソースの中の表示 1d8b82b",
        "http://comments.gmane.org/gmane.comp.lib.eigen/3302",
    ),
];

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
fn notices_start_with_app_license_then_runtime_statements_then_list() {
    let sections = read_sections();
    let license = read_repository_file("LICENSE.md");

    assert_eq!(
        sections[0],
        format!("{APP_HEADING}\n\n{}", license.trim_end_matches('\n')),
        "{REBUILD_HINT}"
    );
    assert_eq!(
        sections[1],
        format!("{RUNTIME_STATEMENT}\n\n{SEPARATOR_RUNTIME_STATEMENT}"),
        "{REBUILD_HINT}"
    );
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
        // DLL の部品の行は `Cargo.lock` にない。 外すのは `DLL_ROWS` にある行だけ
        if !DLL_ROWS.contains(&row.as_str()) && !ROWS_OUTSIDE_LOCK_FILE.contains(&name) {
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
fn list_has_the_crates_of_the_separator() {
    let rows = list_rows(&read_sections());

    for expected in [
        "libloading 0.9.1 | ISC",
        "ort 2.0.0-rc.15 | MIT OR Apache-2.0",
        "ort-sys 2.0.0-rc.15 | MIT OR Apache-2.0",
    ] {
        assert!(
            rows.iter().any(|row| row == expected),
            "行がない: {expected}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn list_has_every_part_of_the_shipped_dlls() {
    let rows = list_rows(&read_sections());

    for expected in DLL_ROWS {
        assert!(
            rows.iter().any(|row| row == expected),
            "行がない: {expected}。 {REBUILD_HINT}"
        );
    }
}

#[test]
fn notices_have_the_statements_of_the_dll_parts() {
    let texts = &read_sections()[3];
    let apache = "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION";

    for (target, phrase) in [
        ("ONNX Runtime 1.31.1", "Copyright (c) Microsoft Corporation"),
        (
            "Dawn と Tint v20260916.214021",
            "Copyright 2017-2026 The Dawn & Tint Authors",
        ),
        ("Abseil 20250814.0", apache),
        ("FlatBuffers 23.5.26", apache),
        ("ONNX 1.22.0", apache),
        (
            "ONNX 1.22.0",
            "This product includes software from the following third-party projects",
        ),
        ("protobuf-lite 33.6", "Copyright 2008 Google Inc."),
        ("RE2 2024-07-02", "Copyright (c) 2009 The RE2 Authors."),
        ("utf8_range 33.6", "Copyright (c) 2019 Yibo Cai"),
        ("cpuinfo 66ee79c", "Copyright (C) 2010-2012 Marat Dukhan"),
        ("GSL 4.2.1", "Copyright (c) 2015 Microsoft Corporation."),
        ("SafeInt 3.0.28", "Copyright (c) 2018 Microsoft"),
        (
            "nlohmann/json 3.11.3",
            "Copyright (c) 2013-2022 Niels Lohmann",
        ),
        (
            "WIL 1.0.250325.1",
            "Copyright (c) Microsoft Corporation. All rights reserved.",
        ),
        // WIL の `wistd` のヘッダーは libc++ の写しを含む
        ("WIL 1.0.250325.1", "Libc++"),
        (
            "RenderDoc の API のヘッダー 1.40",
            "Copyright (c) 2019-2025 Baldur Karlsson",
        ),
        ("Boost.Mp11 1.82.0", "Boost Software License - Version 1.0"),
        ("Boost.Mp11 1.82.0", "Peter Dimov"),
        ("Eigen 1d8b82b", "Mozilla Public License Version 2.0"),
        (
            "DirectXShaderCompiler 1.8.2502",
            "University of Illinois/NCSA",
        ),
        (
            "DirectXShaderCompiler 1.8.2502",
            "Copyrights and Licenses for Third Party Software Distributed with LLVM:",
        ),
        (
            "DirectXShaderCompiler 1.8.2502",
            "THIRD-PARTY SOFTWARE NOTICES AND INFORMATION",
        ),
        ("SPIRV-Tools 4d2f0b4", apache),
        ("SPIRV-Headers 3f17b2a", "The Khronos Group Inc."),
        (
            "DirectX-Headers 980971e",
            "Copyright (c) Microsoft Corporation.",
        ),
    ]
    .into_iter()
    .chain(SOURCE_NOTICES)
    {
        assert!(
            has_notice(texts, target, phrase),
            "{target} の文がない: {phrase}。 {REBUILD_HINT}"
        );
    }
}

/// MPL-2.0 の Eigen は、ソースの入手先と、当てたパッチと、ライセンスの全文を載せる
#[test]
fn eigen_notice_has_its_source_locations_and_the_whole_license() {
    let texts = &read_sections()[3];

    for phrase in [
        "https://github.com/eigen-mirror/eigen/tree/1d8b82b0740839c0de7f1242a3585e3390ff5f33",
        "https://github.com/microsoft/onnxruntime/blob/v1.31.1/cmake/patches/eigen/s390x-build.patch",
        "1. Definitions",
        "Exhibit B - \"Incompatible With Secondary Licenses\" Notice",
    ] {
        assert!(
            has_notice(texts, "Eigen 1d8b82b", phrase),
            "Eigen の文がない: {phrase}。 {REBUILD_HINT}"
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
