//! 依存の決まり。 vox-separator は通信せず、ワークスペースの下の層だけを使う。

use std::collections::BTreeSet;
use std::process::Command;

/// 通信用とみなすクレート。
const NETWORK_CRATES: [&str; 19] = [
    "ureq",
    "reqwest",
    "hyper",
    "curl",
    "curl-sys",
    "isahc",
    "attohttpc",
    "minreq",
    "tungstenite",
    "quinn",
    "h2",
    "socket2",
    "mio",
    "tokio",
    "native-tls",
    "openssl",
    "openssl-sys",
    "schannel",
    "rustls",
];

/// 実行ファイルとそのビルドに入る依存を、1 行に 1 クレートで返す。
fn tree(format: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "-p",
            "vox-separator",
            "-e",
            "normal,build",
            "--target",
            "x86_64-pc-windows-msvc",
            "--prefix",
            "none",
            "-f",
            format,
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("start cargo");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn names() -> BTreeSet<String> {
    let names: BTreeSet<String> = tree("{p}")
        .iter()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    // 読めていないのに、どの検査も通ることがないようにする
    assert!(names.contains("vox-separator"), "{names:?}");
    names
}

#[test]
fn no_crate_for_the_network_is_used() {
    let names = names();
    let found: Vec<&str> = NETWORK_CRATES
        .into_iter()
        .filter(|name| names.contains(*name))
        .collect();
    assert_eq!(found, Vec::<&str>::new());
}

#[test]
fn the_only_workspace_dependencies_are_the_lower_layers() {
    let workspace: Vec<String> = names()
        .into_iter()
        .filter(|name| name.starts_with("vox-") && name != "vox-separator")
        .collect();
    assert_eq!(workspace, ["vox-dsp", "vox-io", "vox-model"]);
}

#[test]
fn ort_loads_the_dll_and_downloads_nothing() {
    let lines = tree("{p} {f}");
    let ort: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("ort ") || line.starts_with("ort-sys "))
        .collect();
    assert!(!ort.is_empty(), "{lines:?}");
    for line in &ort {
        assert!(!line.contains("download-binaries"), "{line}");
    }
    assert!(
        ort.iter()
            .any(|line| line.contains("load-dynamic") && line.contains("webgpu")),
        "{ort:?}"
    );
}
