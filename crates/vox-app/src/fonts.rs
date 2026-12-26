//! システムフォントの読み込みと、GUI ライブラリのフォント定義の組み立て。 アプリと画面のテストが同じものを使う。
//!
//! 英数字は Segoe UI、日本語は候補のうち最初に見つかった 1 つ、残りの記号は Segoe UI Symbol で描く。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use eframe::egui::epaint::text::VariationCoords;

/// 英数字の書体のファイル名と、フォント定義に登録するときの名前。
const LATIN_FONT_FILE: &str = "segoeui.ttf";
const LATIN_FONT_NAME: &str = "system-latin";

/// 日本語の書体を登録するときの名前。
const JAPANESE_FONT_NAME: &str = "system-jp";

/// 記号 (`▾` `▸` など、ほかの書体にない文字) の書体のファイル名と、登録するときの名前。
const SYMBOL_FONT_FILE: &str = "seguisym.ttf";
const SYMBOL_FONT_NAME: &str = "system-symbol";

/// 日本語の書体の候補。
pub struct JapaneseFont {
    pub file_name: &'static str,
    /// ファイルの中の書体の番号。
    pub index: u32,
    /// 太さ (`wght` の値)。 指定しない書体は `None`。
    pub weight: Option<f32>,
}

/// 読み込みを試す日本語の書体。 上から順に試す。
pub const JAPANESE_FONTS: [JapaneseFont; 4] = [
    // 可変フォントで、指定しないと極細 (100) になる
    JapaneseFont {
        file_name: "NotoSansJP-VF.ttf",
        index: 0,
        weight: Some(400.0),
    },
    // 1 番は Yu Gothic UI
    JapaneseFont {
        file_name: "YuGothM.ttc",
        index: 1,
        weight: None,
    },
    JapaneseFont {
        file_name: "meiryo.ttc",
        index: 0,
        weight: None,
    },
    JapaneseFont {
        file_name: "msgothic.ttc",
        index: 0,
        weight: None,
    },
];

/// 読み取れた日本語の書体。
pub struct SelectedFont {
    pub font: &'static JapaneseFont,
    pub bytes: Vec<u8>,
}

/// 読めた書体。 読めなかったものは `None`。
pub struct SystemFonts {
    pub latin: Option<Vec<u8>>,
    pub japanese: Option<SelectedFont>,
    pub symbol: Option<Vec<u8>>,
}

/// `dir` の下の書体を読む。 日本語は、全バイトを読み取れて、指定の番号の書体を持つ最初の候補を選ぶ。
pub fn read_system_fonts(dir: &Path) -> SystemFonts {
    let candidates: &'static [JapaneseFont] = &JAPANESE_FONTS;
    SystemFonts {
        latin: std::fs::read(dir.join(LATIN_FONT_FILE)).ok(),
        japanese: candidates
            .iter()
            .find_map(|font| read_japanese_font(dir, font)),
        symbol: std::fs::read(dir.join(SYMBOL_FONT_FILE)).ok(),
    }
}

/// `dir` の下の日本語の書体 `font`。 読み取れないときと、指定の番号の書体がないときは `None`。
pub fn read_japanese_font(dir: &Path, font: &'static JapaneseFont) -> Option<SelectedFont> {
    let bytes = std::fs::read(dir.join(font.file_name)).ok()?;
    has_face(&bytes, font.index).then_some(SelectedFont { font, bytes })
}

/// `bytes` に `index` 番の書体があるか。 ないまま定義に入れると、GUI ライブラリが panic する。 0 番は調べない
/// (壊れたファイル一般の妥当性は検査しない)。 1 番以降は、ttc の見出し (`ttcf`、版、書体の数、書体ごとの位置) を読む。
fn has_face(bytes: &[u8], index: u32) -> bool {
    if index == 0 {
        return true;
    }
    let Some(header) = bytes.first_chunk::<12>() else {
        return false;
    };
    let count = u32::from_be_bytes([header[8], header[9], header[10], header[11]]);
    header.starts_with(b"ttcf") && count > index && bytes.len() >= 12 + 4 * (index as usize + 1)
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

/// egui の標準の書体に `fonts` を加えた定義。 Proportional と Monospace の両方に加える。
///
/// 英数字の書体があれば、英数字・日本語・記号の順で標準の書体より前に置く。 なければ、日本語と記号を標準の書体の
/// 後ろに置き、英数字は標準の書体のまま描く (日本語の書体で描かない)。
pub fn font_definitions(fonts: SystemFonts) -> egui::FontDefinitions {
    let has_latin = fonts.latin.is_some();
    let latin = fonts
        .latin
        .map(|bytes| (LATIN_FONT_NAME, egui::FontData::from_owned(bytes)));
    let japanese = fonts.japanese.map(|selected| {
        let mut data = egui::FontData::from_owned(selected.bytes);
        data.index = selected.font.index;
        if let Some(weight) = selected.font.weight {
            data.tweak.coords = VariationCoords::new([(b"wght", weight)]);
        }
        (JAPANESE_FONT_NAME, data)
    });
    let symbol = fonts
        .symbol
        .map(|bytes| (SYMBOL_FONT_NAME, egui::FontData::from_owned(bytes)));

    let mut definitions = egui::FontDefinitions::default();
    let mut added = Vec::new();
    for (name, data) in [latin, japanese, symbol].into_iter().flatten() {
        definitions
            .font_data
            .insert(name.to_owned(), Arc::new(data));
        added.push(name.to_owned());
    }
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let names = definitions.families.entry(family).or_default();
        let at = if has_latin { 0 } else { names.len() };
        names.splice(at..at, added.iter().cloned());
    }
    definitions
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::epaint::text::VariationCoords;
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

        fn write(&self, name: &str, bytes: &[u8]) {
            fs::write(self.0.join(name), bytes).unwrap();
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

    static CANDIDATES: &[JapaneseFont] = &JAPANESE_FONTS;

    const JAPANESE_FILES: [&str; 4] = [
        "NotoSansJP-VF.ttf",
        "YuGothM.ttc",
        "meiryo.ttc",
        "msgothic.ttc",
    ];

    /// 中の書体の数が `count` の、長さ `len` の偽の ttc。
    fn fake_ttc(count: u32, len: usize) -> Vec<u8> {
        let mut bytes = b"ttcf\x00\x01\x00\x00".to_vec();
        bytes.extend_from_slice(&count.to_be_bytes());
        bytes.resize(len, 0);
        bytes
    }

    /// `name` の候補を、読める中身で置く。 `YuGothM.ttc` は 1 番の書体を持つ形にする。
    fn put_japanese(dir: &TempDir, name: &str) {
        if name == "YuGothM.ttc" {
            dir.write(name, &fake_ttc(2, 20));
        } else {
            dir.write(name, b"");
        }
    }

    fn japanese_name(dir: &TempDir) -> Option<&'static str> {
        read_system_fonts(&dir.0)
            .japanese
            .map(|selection| selection.font.file_name)
    }

    #[test]
    fn s1_the_first_japanese_font_that_is_found_is_selected() {
        for first in 0..=JAPANESE_FILES.len() {
            let dir = TempDir::new();
            for name in &JAPANESE_FILES[first..] {
                put_japanese(&dir, name);
            }
            assert_eq!(
                japanese_name(&dir),
                JAPANESE_FILES.get(first).copied(),
                "置いた候補: {:?}",
                &JAPANESE_FILES[first..]
            );
        }
    }

    #[test]
    fn s1_a_directory_with_the_name_of_a_candidate_is_skipped() {
        for index in 0..JAPANESE_FILES.len() - 1 {
            let dir = TempDir::new();
            dir.mkdir(JAPANESE_FILES[index]);
            put_japanese(&dir, JAPANESE_FILES[index + 1]);
            assert_eq!(japanese_name(&dir), Some(JAPANESE_FILES[index + 1]));
        }
    }

    #[test]
    fn s1_yu_gothic_without_face_1_is_skipped() {
        let mut not_a_collection = fake_ttc(2, 20);
        not_a_collection[0] = b'x';
        let cases: [(&str, Vec<u8>, &str); 5] = [
            ("空", Vec::new(), "meiryo.ttc"),
            ("書体の数が 1", fake_ttc(1, 20), "meiryo.ttc"),
            ("書体の数が 2 で 19 バイト", fake_ttc(2, 19), "meiryo.ttc"),
            ("先頭が ttcf でない", not_a_collection, "meiryo.ttc"),
            ("書体の数が 2 で 20 バイト", fake_ttc(2, 20), "YuGothM.ttc"),
        ];
        for (label, bytes, expected) in cases {
            let dir = TempDir::new();
            dir.write("YuGothM.ttc", &bytes);
            dir.write("meiryo.ttc", b"");
            assert_eq!(japanese_name(&dir), Some(expected), "{label}");
        }
    }

    #[test]
    fn s1_the_bytes_of_the_three_files_are_read_or_none() {
        let dir = TempDir::new();
        let fonts = read_system_fonts(&dir.0);
        assert_eq!(fonts.latin, None);
        assert!(fonts.japanese.is_none());
        assert_eq!(fonts.symbol, None);

        dir.write("segoeui.ttf", &[1, 2]);
        dir.write("meiryo.ttc", &[9, 8, 7]);
        dir.write("seguisym.ttf", &[5, 6]);
        let fonts = read_system_fonts(&dir.0);
        assert_eq!(fonts.latin, Some(vec![1, 2]));
        assert_eq!(
            fonts.japanese.map(|selection| selection.bytes),
            Some(vec![9, 8, 7])
        );
        assert_eq!(fonts.symbol, Some(vec![5, 6]));
    }

    #[test]
    fn s2_each_japanese_font_has_its_face_index_and_only_noto_has_a_weight() {
        let noto_weight = VariationCoords::new([(b"wght", 400.0)]);
        let expected = [
            (0, noto_weight),
            (1, VariationCoords::default()),
            (0, VariationCoords::default()),
            (0, VariationCoords::default()),
        ];
        for (name, (index, coords)) in JAPANESE_FILES.into_iter().zip(expected) {
            let dir = TempDir::new();
            put_japanese(&dir, name);
            dir.write("segoeui.ttf", b"");
            dir.write("seguisym.ttf", b"");
            let definitions = font_definitions(read_system_fonts(&dir.0));
            let japanese = definitions
                .font_data
                .get("system-jp")
                .map(|data| (data.index, data.tweak.coords.clone()));
            assert_eq!(japanese, Some((index, coords)), "{name}");
            for other in ["system-latin", "system-symbol"] {
                let data = definitions.font_data.get(other);
                assert_eq!(
                    data.map(|data| (data.index, data.tweak.coords.clone())),
                    Some((0, VariationCoords::default())),
                    "{other}"
                );
            }
        }
    }

    #[test]
    fn s3_the_order_of_the_families_for_every_combination() {
        let standard = egui::FontDefinitions::default();
        for has_latin in [true, false] {
            for has_japanese in [true, false] {
                for has_symbol in [true, false] {
                    let label = format!(
                        "Segoe UI: {has_latin}、日本語: {has_japanese}、記号: {has_symbol}"
                    );
                    let definitions = font_definitions(SystemFonts {
                        latin: has_latin.then(|| vec![1]),
                        japanese: has_japanese.then(|| SelectedFont {
                            font: &CANDIDATES[2],
                            bytes: vec![2],
                        }),
                        symbol: has_symbol.then(|| vec![3]),
                    });

                    let mut added = Vec::new();
                    if has_latin {
                        added.push("system-latin".to_owned());
                    }
                    if has_japanese {
                        added.push("system-jp".to_owned());
                    }
                    if has_symbol {
                        added.push("system-symbol".to_owned());
                    }
                    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        let standard_names = standard.families[&family].clone();
                        let expected = if has_latin {
                            [added.clone(), standard_names].concat()
                        } else {
                            [standard_names, added.clone()].concat()
                        };
                        assert_eq!(definitions.families[&family], expected, "{label}");
                    }

                    let mut names: Vec<String> = standard.font_data.keys().cloned().collect();
                    names.extend(added);
                    names.sort();
                    let mut actual: Vec<String> = definitions.font_data.keys().cloned().collect();
                    actual.sort();
                    assert_eq!(actual, names, "{label}");
                    for (name, bytes) in [
                        ("system-latin", 1u8),
                        ("system-jp", 2),
                        ("system-symbol", 3),
                    ] {
                        if let Some(data) = definitions.font_data.get(name) {
                            assert_eq!(data.bytes(), &[bytes], "{label}: {name}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn g2b_default_font_dir_without_windir() {
        assert_eq!(font_dir_from(None), PathBuf::from(r"C:\Windows\Fonts"));
        assert_eq!(
            font_dir_from(Some("D:\\Win".into())),
            PathBuf::from(r"D:\Win\Fonts")
        );
    }
}
