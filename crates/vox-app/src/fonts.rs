//! 日本語表示のためのシステムフォントの選択と、GUI ライブラリのフォント定義への追加。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;

/// 読み込みを試すシステムフォントのファイル名。 上から順に試す。
pub const FONT_CANDIDATES: [&str; 3] = ["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"];

/// フォント定義に登録するときの名前。
pub const SYSTEM_FONT_NAME: &str = "system-jp";

/// 読み取れたシステムフォント。
pub struct SelectedFont {
    /// テストが選択結果を確かめるために読む。 本体はバイト列だけを使う。
    #[cfg_attr(not(test), expect(dead_code))]
    pub file_name: &'static str,
    pub bytes: Vec<u8>,
}

/// `dir` の下の候補を順に読み、全バイトを読み取れた最初の 1 つを返す。 読み取れない候補は飛ばす。
pub fn select_system_font(dir: &Path) -> Option<SelectedFont> {
    FONT_CANDIDATES.iter().find_map(|&file_name| {
        let bytes = std::fs::read(dir.join(file_name)).ok()?;
        Some(SelectedFont { file_name, bytes })
    })
}

/// 既定のフォントフォルダ。 `%WINDIR%\Fonts`。 `WINDIR` がなければ `C:\Windows\Fonts`。
pub fn default_font_dir() -> PathBuf {
    font_dir_from(std::env::var_os("WINDIR"))
}

fn font_dir_from(windir: Option<OsString>) -> PathBuf {
    match windir {
        Some(windir) => PathBuf::from(windir).join("Fonts"),
        None => PathBuf::from(r"C:\Windows\Fonts"),
    }
}

/// `bytes` が `Some` のとき、`system-jp` として登録し、Proportional と Monospace の末尾に加える。
/// ttc は face 番号 0 を使う。 `None` のときは何もしない。
pub fn add_system_font(defs: &mut egui::FontDefinitions, bytes: Option<Vec<u8>>) {
    let Some(bytes) = bytes else {
        return;
    };
    defs.font_data.insert(
        SYSTEM_FONT_NAME.to_owned(),
        Arc::new(egui::FontData::from_owned(bytes)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        defs.families
            .entry(family)
            .or_default()
            .push(SYSTEM_FONT_NAME.to_owned());
    }
}

/// 記号 (`▾` `▸` など、日本語のフォントにない文字) を描くためのシステムフォントのファイル名。
pub const SYMBOL_FONT_FILE: &str = "seguisym.ttf";

/// 記号のフォントをフォント定義に登録するときの名前。
pub const SYMBOL_FONT_NAME: &str = "system-symbol";

/// `dir` の下の記号のフォントの全バイト。 読み取れなければ `None`。
pub fn read_symbol_font(dir: &Path) -> Option<Vec<u8>> {
    std::fs::read(dir.join(SYMBOL_FONT_FILE)).ok()
}

/// `bytes` が `Some` のとき、`system-symbol` として登録し、Proportional と Monospace の末尾に加える
/// (日本語のフォントの後ろ。 日本語のフォントが持つ文字は、日本語のフォントで描く)。 `None` のときは何もしない。
pub fn add_symbol_font(defs: &mut egui::FontDefinitions, bytes: Option<Vec<u8>>) {
    let Some(bytes) = bytes else {
        return;
    };
    defs.font_data.insert(
        SYMBOL_FONT_NAME.to_owned(),
        Arc::new(egui::FontData::from_owned(bytes)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        defs.families
            .entry(family)
            .or_default()
            .push(SYMBOL_FONT_NAME.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// テストごとに一意な一時フォルダを作り、破棄時に消す。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "vox-app-fonts-test-{}-{}",
                std::process::id(),
                unique
            ));
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        fn touch(&self, name: &str) {
            fs::write(self.0.join(name), b"").unwrap();
        }

        fn mkdir(&self, name: &str) {
            fs::create_dir(self.0.join(name)).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn selected_name(dir: &TempDir) -> Option<&'static str> {
        select_system_font(&dir.0).map(|font| font.file_name)
    }

    #[test]
    fn g2_select_system_font() {
        // (a) 3 つすべて
        let dir = TempDir::new();
        dir.touch("YuGothM.ttc");
        dir.touch("meiryo.ttc");
        dir.touch("msgothic.ttc");
        assert_eq!(selected_name(&dir), Some("YuGothM.ttc"));

        // (b) meiryo.ttc と msgothic.ttc
        let dir = TempDir::new();
        dir.touch("meiryo.ttc");
        dir.touch("msgothic.ttc");
        assert_eq!(selected_name(&dir), Some("meiryo.ttc"));

        // (c) msgothic.ttc だけ
        let dir = TempDir::new();
        dir.touch("msgothic.ttc");
        assert_eq!(selected_name(&dir), Some("msgothic.ttc"));

        // (d) 何もない
        let dir = TempDir::new();
        assert_eq!(selected_name(&dir), None);

        // (e) YuGothM.ttc というディレクトリと meiryo.ttc
        let dir = TempDir::new();
        dir.mkdir("YuGothM.ttc");
        dir.touch("meiryo.ttc");
        assert_eq!(selected_name(&dir), Some("meiryo.ttc"));
    }

    #[test]
    fn g2_select_system_font_returns_file_bytes() {
        let dir = TempDir::new();
        fs::write(dir.0.join("meiryo.ttc"), [9u8, 8, 7]).unwrap();
        let selected = select_system_font(&dir.0).map(|font| (font.file_name, font.bytes));
        assert_eq!(selected, Some(("meiryo.ttc", vec![9u8, 8, 7])));
    }

    #[test]
    fn g2b_default_font_dir_without_windir() {
        assert_eq!(font_dir_from(None), PathBuf::from(r"C:\Windows\Fonts"));
        assert_eq!(
            font_dir_from(Some("D:\\Win".into())),
            PathBuf::from(r"D:\Win\Fonts")
        );
    }

    #[test]
    fn g3_add_system_font_some() {
        let default_defs = egui::FontDefinitions::default();
        let mut defs = egui::FontDefinitions::default();
        add_system_font(&mut defs, Some(vec![0u8, 1, 2, 3]));

        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let default_names = &default_defs.families[&family];
            let names = &defs.families[&family];
            assert_eq!(names.len(), default_names.len() + 1);
            assert_eq!(names.last().map(String::as_str), Some("system-jp"));
            assert_eq!(&names[..names.len() - 1], &default_names[..]);
        }
        let data = &defs.font_data["system-jp"];
        assert_eq!(data.bytes(), &[0u8, 1, 2, 3]);
        assert_eq!(data.index, 0);
    }

    #[test]
    fn g3_add_system_font_none() {
        let default_defs = egui::FontDefinitions::default();
        let mut defs = egui::FontDefinitions::default();
        add_system_font(&mut defs, None);

        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            assert_eq!(defs.families[&family], default_defs.families[&family]);
        }
        let names: Vec<&String> = defs.font_data.keys().collect();
        let default_names: Vec<&String> = default_defs.font_data.keys().collect();
        assert_eq!(names, default_names);
        assert!(!defs.font_data.contains_key("system-jp"));
    }

    #[test]
    fn g4_read_symbol_font_reads_the_file_or_none() {
        let dir = TempDir::new();
        assert_eq!(read_symbol_font(&dir.0), None);
        fs::write(dir.0.join("seguisym.ttf"), [5u8, 6]).unwrap();
        assert_eq!(read_symbol_font(&dir.0), Some(vec![5u8, 6]));
    }

    #[test]
    fn g4_add_symbol_font_goes_after_the_japanese_font() {
        let default_defs = egui::FontDefinitions::default();
        let mut defs = egui::FontDefinitions::default();
        add_system_font(&mut defs, Some(vec![9u8]));
        add_symbol_font(&mut defs, Some(vec![0u8, 1, 2]));

        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let default_names = &default_defs.families[&family];
            let names = &defs.families[&family];
            assert_eq!(names.len(), default_names.len() + 2);
            assert_eq!(names[names.len() - 2], "system-jp");
            assert_eq!(names[names.len() - 1], "system-symbol");
        }
        assert_eq!(defs.font_data["system-symbol"].bytes(), &[0u8, 1, 2]);
    }

    #[test]
    fn g4_add_symbol_font_none_changes_nothing() {
        let default_defs = egui::FontDefinitions::default();
        let mut defs = egui::FontDefinitions::default();
        add_symbol_font(&mut defs, None);
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            assert_eq!(defs.families[&family], default_defs.families[&family]);
        }
        assert!(!defs.font_data.contains_key("system-symbol"));
    }
}
