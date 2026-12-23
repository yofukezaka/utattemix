//! アイコンの画像 (`assets/icon.svg`・`icon.ico`・`icon.png`) と、作り直しの文書の検査 (f154 の A1〜A3)

use eframe::icon_data::from_png_bytes;

const ICON_SVG: &str = include_str!("../assets/icon.svg");
const ICON_ICO: &[u8] = include_bytes!("../assets/icon.ico");
const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
const ASSETS_README: &str = include_str!("../assets/README.md");

/// f154 の `### 絵柄` の SVG
const EXPECTED_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
<rect x="8" y="8" width="240" height="240" rx="52" fill="#1C1F26" stroke="#4A5264" stroke-width="6"/>
<rect x="30" y="103.0" width="16" height="38" rx="8" fill="#4FD1C5"/>
<rect x="56" y="66.0" width="16" height="80" rx="8" fill="#4FD1C5"/>
<rect x="184" y="126.0" width="16" height="80" rx="8" fill="#4FD1C5"/>
<rect x="210" y="131.0" width="16" height="38" rx="8" fill="#4FD1C5"/>
<g transform="translate(-3 0) rotate(38 128 128) translate(128 128) scale(1.0) translate(-128 -128)">
<circle cx="128" cy="78" r="38" fill="#FF9F45"/>
<rect x="84" y="82" width="88" height="9" fill="#1C1F26"/>
<path d="M106 124 H150 L142 202 Q141 210 133 210 H123 Q115 210 114 202 Z" fill="#FF9F45" stroke="#FF9F45" stroke-width="4" stroke-linejoin="round"/>
</g>
</svg>"##;

/// 改行 (CRLF・LF) の違いと、末尾の改行を無視するために、行ごとに分けて比べる
fn normalized_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

/// ICO の見出しの 1 つ分 (どの大きさの絵がどこにあるか)
struct IcoEntry {
    /// 見出しの幅 (256 は 0 と書かれる決まりなので、そのまま持つ)
    raw_width: u8,
    raw_height: u8,
    size: usize,
    offset: usize,
}

fn read_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// ICO の見出しを読む。 読めなければ、空の `Vec` を返す
fn read_ico_entries(ico: &[u8]) -> Vec<IcoEntry> {
    if ico.len() < 6 || read_u16(ico, 0) != 0 || read_u16(ico, 2) != 1 {
        return Vec::new();
    }
    let count = usize::from(read_u16(ico, 4));
    if ico.len() < 6 + 16 * count {
        return Vec::new();
    }
    (0..count)
        .map(|index| {
            let at = 6 + 16 * index;
            IcoEntry {
                raw_width: ico[at],
                raw_height: ico[at + 1],
                size: read_u32(ico, at + 8) as usize,
                offset: read_u32(ico, at + 12) as usize,
            }
        })
        .collect()
}

/// 見出しの幅・高さの 0 は 256 と読む
fn real_size(raw: u8) -> u32 {
    if raw == 0 { 256 } else { u32::from(raw) }
}

/// 読んだ絵 (RGBA)
struct Picture {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Picture {
    fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let at = 4 * (y * self.width + x);
        [
            self.rgba[at],
            self.rgba[at + 1],
            self.rgba[at + 2],
            self.rgba[at + 3],
        ]
    }
}

/// PNG の bytes を読む。 読めなければ `None`
fn decode_png(bytes: &[u8]) -> Option<Picture> {
    let icon = from_png_bytes(bytes).ok()?;
    Some(Picture {
        width: icon.width as usize,
        height: icon.height as usize,
        rgba: icon.rgba,
    })
}

const ORANGE: [u8; 3] = [0xFF, 0x9F, 0x45];
const TEAL: [u8; 3] = [0x4F, 0xD1, 0xC5];

/// 縁の外端 (線の幅の外側の端)。 256 の座標で、四角の辺は 5〜251、角の半径は 55
/// (四角は x=8・幅 240・rx=52 で、線の幅 6 の半分の 3 だけ外へ出る)
const OUTER_MIN: f64 = 5.0;
const OUTER_MAX: f64 = 251.0;
const OUTER_RADIUS: f64 = 55.0;

/// 画素 (x, y) の四角が、縁の外端の形 (角丸の四角) の外に完全に出ているか。
/// 角丸の四角は、内側の四角 (外端を半径だけ縮めたもの) から半径以内の点の集まりなので、
/// 画素の四角と内側の四角の距離が半径より大きければ、完全に外にある
fn is_fully_outside_outer_edge(x: usize, y: usize, size: usize) -> bool {
    let scale = 256.0 / size as f64;
    let (x0, x1) = (x as f64 * scale, (x + 1) as f64 * scale);
    let (y0, y1) = (y as f64 * scale, (y + 1) as f64 * scale);
    let (inner_min, inner_max) = (OUTER_MIN + OUTER_RADIUS, OUTER_MAX - OUTER_RADIUS);
    let dx = (x0 - inner_max).max(inner_min - x1).max(0.0);
    let dy = (y0 - inner_max).max(inner_min - y1).max(0.0);
    dx.hypot(dy) > OUTER_RADIUS
}

fn close_to(pixel: [u8; 4], color: [u8; 3], tolerance: u8) -> bool {
    pixel[3] == 255 && (0..3).all(|channel| pixel[channel].abs_diff(color[channel]) <= tolerance)
}

/// 色が「近い」とみなす、各チャンネルの差の上限。
/// 20 の大きさでは、波形の棒の幅が 1.25 画素で、青緑の画素が 1 つもできない
/// (いちばん近い画素でも差が 44)。 そのため 20 の青緑だけ 48 とし、ほかは 24 とする
fn color_tolerance(size: usize, color: [u8; 3]) -> u8 {
    if size == 20 && color == TEAL { 48 } else { 24 }
}

/// 四隅のアルファが 0 で、橙と青緑の不透明の画素がそれぞれ 1 つ以上あるかを調べ、問題の文を返す
fn check_picture(label: &str, picture: &Picture) -> Vec<String> {
    let mut problems = Vec::new();
    let (width, height) = (picture.width, picture.height);
    if width == 0 || height == 0 {
        problems.push(format!("{label}: empty picture"));
        return problems;
    }
    for (corner, x, y) in [
        ("top-left", 0, 0),
        ("top-right", width - 1, 0),
        ("bottom-left", 0, height - 1),
        ("bottom-right", width - 1, height - 1),
    ] {
        let alpha = picture.pixel(x, y)[3];
        if alpha != 0 {
            problems.push(format!("{label}: {corner} alpha is {alpha}"));
        }
    }
    // 縁の外端より完全に外にある画素は、アルファが 0 (線の幅の外側も透明)
    for y in 0..height {
        for x in 0..width {
            if is_fully_outside_outer_edge(x, y, width) {
                let alpha = picture.pixel(x, y)[3];
                if alpha != 0 {
                    problems.push(format!(
                        "{label}: pixel ({x}, {y}) outside the edge has alpha {alpha}"
                    ));
                }
            }
        }
    }
    let mut has_orange = false;
    let mut has_teal = false;
    for y in 0..height {
        for x in 0..width {
            let pixel = picture.pixel(x, y);
            has_orange |= close_to(pixel, ORANGE, color_tolerance(width, ORANGE));
            has_teal |= close_to(pixel, TEAL, color_tolerance(width, TEAL));
        }
    }
    if !has_orange {
        problems.push(format!("{label}: no orange pixel"));
    }
    if !has_teal {
        problems.push(format!("{label}: no teal pixel"));
    }
    problems
}

#[test]
fn icon_svg_matches_the_spec() {
    assert_eq!(normalized_lines(ICON_SVG), normalized_lines(EXPECTED_SVG));
}

#[test]
fn icon_ico_has_exactly_the_eight_sizes() {
    let entries = read_ico_entries(ICON_ICO);
    let mut sizes: Vec<(u32, u32)> = entries
        .iter()
        .map(|entry| (real_size(entry.raw_width), real_size(entry.raw_height)))
        .collect();
    sizes.sort_unstable();
    assert_eq!(
        sizes,
        vec![
            (16, 16),
            (20, 20),
            (24, 24),
            (32, 32),
            (40, 40),
            (48, 48),
            (64, 64),
            (256, 256),
        ]
    );
    // 256 は、見出しの幅と高さで 0 と書く決まり
    let largest = entries
        .iter()
        .find(|entry| real_size(entry.raw_width) == 256)
        .expect("the 256 entry exists");
    assert_eq!((largest.raw_width, largest.raw_height), (0, 0));
}

#[test]
fn icon_png_is_256_square() {
    let picture = decode_png(ICON_PNG);
    assert!(picture.is_some(), "icon.png is not a readable PNG");
    let picture = picture.expect("checked above");
    assert_eq!((picture.width, picture.height), (256, 256));
}

#[test]
fn every_icon_size_is_transparent_at_the_corners_and_has_both_colors() {
    let mut problems = Vec::new();
    for entry in read_ico_entries(ICON_ICO) {
        let label = format!("ico {}", real_size(entry.raw_width));
        let end = entry.offset + entry.size;
        let Some(bytes) = ICON_ICO.get(entry.offset..end) else {
            problems.push(format!("{label}: entry points outside the file"));
            continue;
        };
        match decode_png(bytes) {
            Some(picture) => {
                let expected = real_size(entry.raw_width) as usize;
                if (picture.width, picture.height) != (expected, expected) {
                    problems.push(format!(
                        "{label}: PNG is {}x{}",
                        picture.width, picture.height
                    ));
                }
                problems.extend(check_picture(&label, &picture));
            }
            None => problems.push(format!("{label}: not a readable PNG")),
        }
    }
    match decode_png(ICON_PNG) {
        Some(picture) => problems.extend(check_picture("icon.png", &picture)),
        None => problems.push("icon.png: not a readable PNG".to_owned()),
    }
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(read_ico_entries(ICON_ICO).len(), 8);
}

#[test]
fn the_regeneration_document_has_no_local_paths() {
    assert!(
        !ASSETS_README.trim().is_empty(),
        "assets/README.md is empty"
    );
    let has_drive_path = ASSETS_README
        .as_bytes()
        .windows(3)
        .any(|window| window[0].is_ascii_alphabetic() && window[1] == b':' && window[2] == b'\\');
    assert!(!has_drive_path, "README has a drive letter path");
    assert!(!ASSETS_README.contains("Users"), "README mentions Users");
    assert!(!ASSETS_README.contains("/home/"), "README mentions /home/");
}

#[test]
fn the_window_icon_is_icon_png() {
    let options = crate::native_options(std::path::PathBuf::from("window_layout.ron"));
    assert!(
        options.viewport.icon.is_some(),
        "the viewport has no window icon"
    );
    let icon = options.viewport.icon.expect("checked above");
    let expected = from_png_bytes(ICON_PNG).expect("icon.png is a readable PNG");
    assert_eq!((icon.width, icon.height), (expected.width, expected.height));
    assert!(!icon.rgba.is_empty(), "the window icon is empty");
    assert_eq!(icon.rgba, expected.rgba);
}

#[test]
fn the_window_has_the_title_and_the_initial_size() {
    let options = crate::native_options(std::path::PathBuf::from("window_layout.ron"));
    // 描画の方式は、アイコンの追加で変えない
    assert_eq!(options.renderer, eframe::Renderer::Wgpu);
    let viewport = options.viewport;
    assert_eq!(viewport.title.as_deref(), Some(crate::APP_TITLE));
    // アイコンのほかは、題と初回の大きさだけを設定する (最大化と位置は、ウィンドウを作った後に決める)
    let mut without_icon = viewport;
    without_icon.icon = None;
    assert_eq!(
        without_icon,
        eframe::egui::ViewportBuilder::default()
            .with_title(crate::APP_TITLE)
            .with_inner_size([1280.0, 720.0])
    );
}
