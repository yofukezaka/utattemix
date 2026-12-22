//! 実行ファイルに、アイコンと版・著作権の情報を埋め込む (Windows のときだけ)。 docs/adr/0053-winresource.md

#[path = "build/copyright.rs"]
mod copyright;

use std::path::PathBuf;
use std::{env, fs};

/// 製品名とファイルの説明。 エクスプローラーのプロパティや、タスクマネージャーに出る
const APP_NAME: &str = "Utattemix";

fn main() {
    // 版の変化は `CARGO_PKG_VERSION` の変化で Cargo が作り直す。 ここに挙げるのは、ファイルの変化だけ
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/copyright.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=../../LICENSE.md");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let license_path = manifest_dir.join("../../LICENSE.md");
    let license = fs::read_to_string(&license_path)
        .unwrap_or_else(|error| panic!("{} を読めない: {error}", license_path.display()));
    let copyright =
        copyright::copyright_line(&license).unwrap_or_else(|message| panic!("{message}"));
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let icon_path = manifest_dir.join("assets/icon.ico");

    // 数の版 (FILEVERSION・PRODUCTVERSION) は、winresource が `CARGO_PKG_VERSION_*` から作る。 4 つ目の数は 0 になる
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(&icon_path.to_string_lossy())
        .set("ProductName", APP_NAME)
        .set("FileDescription", APP_NAME)
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .set("LegalCopyright", &copyright);
    resource.compile().unwrap_or_else(|error| {
        panic!("実行ファイルの資源 (アイコンと版の情報) を埋め込めない: {error}")
    });
}
