//! ウィンドウとペインの配置の記憶 (#340)。 設定フォルダの `window_layout.ron` に、eframe の保存の形 (キーと、RON で
//! 書いた値の文字列の組) で 4 つの値を置く。 ファイルの読み書きと、ウィンドウを前の位置に戻すことは eframe が行う。
//! ここは、値の読み出し・検査・書き込みと、最小化していない間のウィンドウの写しを受け持つ。 最大化の状態が winit と
//! OS で食い違う間も、写しを取らない。

use std::path::{Path, PathBuf};

use egui_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use egui_winit::winit::window::Window;
use egui_winit::{WindowGeometry, WindowSettings};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;

/// 記憶のファイルの名前
const FILE_NAME: &str = "window_layout.ron";

/// ウィンドウの位置・大きさ・最大化のキー (eframe が決めた名前)
const WINDOW_KEY: &str = "window";
const UPPER_HEIGHT_KEY: &str = "upper_pane_height";
const TRACK_LIST_WIDTH_KEY: &str = "track_list_width";
const SIDE_PANE_WIDTH_KEY: &str = "side_pane_width";

/// 記憶のファイルのパス
pub fn file_path(settings_dir: &Path) -> PathBuf {
    settings_dir.join(FILE_NAME)
}

/// 記憶のファイルがあるのに開けないときに、WARN を 1 行書く。 eframe は開けないことを知らせないので、eframe が読む
/// 前に呼ぶ。 ファイルがないことは失敗としない
pub fn warn_if_unreadable(path: &Path) {
    if let Err(error) = std::fs::File::open(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(path = %path.display(), error = %error, "saved layout file cannot be opened");
    }
}

/// 覚えるペインの大きさ (px)。 記憶がない値は `None`
#[derive(Default, PartialEq, Debug, Clone, Copy)]
pub struct PaneSizes {
    /// 上段の元の高さ
    pub upper_height: Option<f32>,
    pub track_list_width: Option<f32>,
    pub side_pane_width: Option<f32>,
}

/// 読んだ記憶
pub struct SavedLayout {
    pub window: Option<WindowSettings>,
    pub panes: PaneSizes,
}

/// 記憶を読む。 値ごとに独立で、復号できない値と有限でない値は `None` にして WARN を 1 行書く。 キーがないだけなら
/// 何も書かない。 範囲への丸めは、値を受け取る側が行う。
pub fn load(storage: Option<&dyn eframe::Storage>) -> SavedLayout {
    let Some(storage) = storage else {
        return SavedLayout {
            window: None,
            panes: PaneSizes::default(),
        };
    };
    let window = match eframe::try_get_value(storage, WINDOW_KEY) {
        Ok(window) => window,
        Err(error) => {
            warn_unreadable(WINDOW_KEY, &error);
            None
        }
    };
    let panes = PaneSizes {
        upper_height: load_size(storage, UPPER_HEIGHT_KEY),
        track_list_width: load_size(storage, TRACK_LIST_WIDTH_KEY),
        side_pane_width: load_size(storage, SIDE_PANE_WIDTH_KEY),
    };
    SavedLayout { window, panes }
}

/// ペインの大きさを 1 つ読む
fn load_size(storage: &dyn eframe::Storage, key: &str) -> Option<f32> {
    match eframe::try_get_value::<f32>(storage, key) {
        Ok(Some(size)) if !size.is_finite() => {
            tracing::warn!(key = %key, value = %size, "saved layout value is not finite");
            None
        }
        Ok(size) => size,
        Err(error) => {
            warn_unreadable(key, &error);
            None
        }
    }
}

fn warn_unreadable(key: &str, error: &dyn std::fmt::Display) {
    tracing::warn!(key = %key, error = %error, "saved layout value cannot be read");
}

/// 最大化していないときの位置と大きさ。 `window` を読めていればその値を使い、`place` (初回の処理) は呼ばない。
pub fn normal_geometry_or_place(
    saved: Option<&WindowSettings>,
    place: impl FnOnce() -> Option<WindowGeometry>,
) -> Option<WindowGeometry> {
    match saved {
        Some(saved) => Some(saved.normal_geometry()),
        None => place(),
    }
}

/// 最小化していない間のウィンドウの写し。 eframe が保存の時点で書く値は、最小化している間は壊れることがあるので、
/// この写しで置き換える。
pub struct WindowMemory {
    latest: Option<WindowSettings>,
    /// 最大化していないときの位置と大きさ。 最大化している間の写しは、これを保つ
    normal: Option<WindowGeometry>,
}

impl WindowMemory {
    /// `normal` は、最大化したまま始まるときに使う位置と大きさ
    pub fn new(normal: Option<WindowGeometry>) -> Self {
        Self {
            latest: None,
            normal,
        }
    }

    /// 写しを 1 つ取る。 `take` は、最大化していないときの前の位置と大きさを受け取る。 `ready` が偽 (写しを取っては
    /// いけない状態。 `may_observe`) の間は `take` を呼ばず、前の写しを保つ。
    pub fn observe(
        &mut self,
        ready: bool,
        take: impl FnOnce(Option<WindowGeometry>) -> WindowSettings,
    ) {
        if !ready {
            return;
        }
        let settings = take(self.normal);
        self.normal = Some(settings.normal_geometry());
        self.latest = Some(settings);
    }

    /// ウィンドウから写しを取る。 拡大 (Ctrl と +/-) は次の起動に残らないので、拡大は 1.0 とする
    pub fn observe_window(&mut self, window: &Window) {
        let ready = may_observe(
            window.is_minimized() == Some(true),
            window.is_maximized(),
            is_zoomed(window),
        );
        self.observe(ready, |normal| {
            WindowSettings::from_window(1.0, window, normal)
        });
    }

    pub fn latest(&self) -> Option<&WindowSettings> {
        self.latest.as_ref()
    }
}

/// 記憶を書く。 `None` の値は書かない。 ただし、上段の高さがまだ決まっていないのに前のキーが残っていれば消す
/// (読めなかった値を残さない)。 `force` は、値が前の保存と同じでもファイルに書かせる。
pub fn save(
    storage: &mut dyn eframe::Storage,
    window: Option<&WindowSettings>,
    panes: PaneSizes,
    force: bool,
) {
    if let Some(window) = window {
        eframe::set_value(storage, WINDOW_KEY, window);
    }
    match panes.upper_height {
        Some(height) => eframe::set_value(storage, UPPER_HEIGHT_KEY, &height),
        None => {
            if storage.get_string(UPPER_HEIGHT_KEY).is_some() {
                storage.remove_string(UPPER_HEIGHT_KEY);
            }
        }
    }
    if let Some(width) = panes.track_list_width {
        // eframe は値が変わらないとファイルを書かない。 キーを消すと、必ず「変わった」になる
        if force {
            storage.remove_string(TRACK_LIST_WIDTH_KEY);
        }
        eframe::set_value(storage, TRACK_LIST_WIDTH_KEY, &width);
    }
    if let Some(width) = panes.side_pane_width {
        eframe::set_value(storage, SIDE_PANE_WIDTH_KEY, &width);
    }
}

/// ウィンドウの写しを取ってよいか。 `maximized` は winit の `is_maximized`、`zoomed` は OS の答え (分からなければ
/// `None`)。 最大化のまま最小化したウィンドウを戻す瞬間は、大きさが最大化のものになっているのに、winit はまだ最大化と
/// 答えない (winit は WM_WINDOWPOSCHANGED で `Moved` を送った後、WM_SIZE で最大化の印を立てる)。 この瞬間の写しは、
/// 最大化の前の位置と大きさを最大化の大きさで上書きするので、OS の答えと食い違う間は取らない。
fn may_observe(minimized: bool, maximized: bool, zoomed: Option<bool>) -> bool {
    !minimized && zoomed.is_none_or(|zoomed| zoomed == maximized)
}

/// OS がウィンドウを最大化していると見るか (Win32 の `IsZoomed`)。 ウィンドウのハンドルを得られなければ `None`
fn is_zoomed(window: &Window) -> Option<bool> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let hwnd = handle.hwnd.get() as HWND;
    // SAFETY: `hwnd` は、借りている `window` が生きている間は有効なウィンドウのハンドルである。 `IsZoomed` は状態を
    // 読むだけで、ポインタを受け取らない。
    Some(unsafe { IsZoomed(hwnd) } != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m7_a_window_is_observed_only_when_not_minimized_and_maximize_agrees() {
        // (最小化, winit の最大化, OS の最大化, 写しを取ってよいか)
        for (minimized, maximized, zoomed, expected) in [
            (false, false, false, true),
            (false, true, true, true),
            // 最大化のまま最小化から戻す瞬間は、OS だけが最大化と答える
            (false, false, true, false),
            (false, true, false, false),
            (true, false, false, false),
            (true, true, true, false),
            (true, false, true, false),
            (true, true, false, false),
        ] {
            assert_eq!(
                may_observe(minimized, maximized, Some(zoomed)),
                expected,
                "最小化 {minimized}、winit {maximized}、OS {zoomed}"
            );
        }
    }

    #[test]
    fn m7_without_an_answer_from_the_os_only_minimizing_stops_the_observation() {
        assert!(may_observe(false, false, None));
        assert!(may_observe(false, true, None));
        assert!(!may_observe(true, false, None));
        assert!(!may_observe(true, true, None));
    }
}
