//! F10: クレートの依存と、ライセンスの記載。 Cargo.toml を文字列で読んで確かめる。

const ANALYSIS_MANIFEST: &str = include_str!("../Cargo.toml");
const DSP_MANIFEST: &str = include_str!("../../vox-dsp/Cargo.toml");

/// `[dependencies]` の節のキー (`name = ...` の `name`) を、現れた順に返す。
fn dependency_keys(manifest: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_dependencies = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_dependencies = line == "[dependencies]";
            continue;
        }
        if !in_dependencies || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = line.split_once('=') {
            keys.push(key.trim().to_string());
        }
    }
    keys
}

/// `dependency_keys` が読めない書き方 (`[dependencies.foo]` の表、`[target.'cfg(..)'.dependencies]`) を
/// 使っていないか。 使っていると依存を見落とすので、テストを失敗させる。
fn uses_only_plain_dependencies_table(manifest: &str) -> bool {
    !manifest.contains("[dependencies.") && !manifest.contains(".dependencies]")
}

fn sorted(mut keys: Vec<String>) -> Vec<String> {
    keys.sort();
    keys
}

fn has_mit_license(manifest: &str) -> bool {
    manifest
        .lines()
        .any(|line| line.trim() == "license = \"MIT\"")
}

#[test]
fn analysis_depends_only_on_rayon_dsp_and_model() {
    assert_eq!(
        sorted(dependency_keys(ANALYSIS_MANIFEST)),
        vec!["rayon", "vox-dsp", "vox-model"]
    );
}

#[test]
fn dsp_depends_only_on_realfft_rubato_and_rustfft() {
    assert_eq!(
        sorted(dependency_keys(DSP_MANIFEST)),
        vec!["realfft", "rubato", "rustfft"]
    );
}

#[test]
fn both_crates_declare_the_mit_license() {
    assert!(has_mit_license(ANALYSIS_MANIFEST));
    assert!(has_mit_license(DSP_MANIFEST));
}

#[test]
fn manifests_use_only_the_plain_dependencies_table() {
    assert!(uses_only_plain_dependencies_table(ANALYSIS_MANIFEST));
    assert!(uses_only_plain_dependencies_table(DSP_MANIFEST));
}

#[test]
fn plain_table_check_rejects_unreadable_forms() {
    let plain = "[dependencies]\nfoo = \"1\"\n\n[dev-dependencies]\nbar = \"1\"\n";
    assert!(uses_only_plain_dependencies_table(plain));
    let table = "[dependencies]\nfoo = \"1\"\n\n[dependencies.serde]\nversion = \"1\"\n";
    assert!(!uses_only_plain_dependencies_table(table));
    let target = "[target.'cfg(windows)'.dependencies]\nwindows-sys = \"0.59\"\n";
    assert!(!uses_only_plain_dependencies_table(target));
}

#[test]
fn dependency_keys_ignores_other_sections_and_comments() {
    let manifest = "[package]\nname = \"x\"\n\n[dependencies]\n# コメント\nfoo = \"1\"\nbar = { path = \"../bar\" }\n\n[dev-dependencies]\nbaz = \"2\"\n";
    assert_eq!(dependency_keys(manifest), vec!["foo", "bar"]);
    assert!(!has_mit_license(manifest));
}
