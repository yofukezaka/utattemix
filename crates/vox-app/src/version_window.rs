//! 「バージョン情報」ウィンドウ。 名前、版、ライセンス、GitHub の場所と、人に見てもらうための 2 行を出す。
//! リンクを開く、コピーする、Windows の版を得る、は `OsFeatures` を通す。

use eframe::egui;

use crate::help_frame::HelpFrame;
use crate::os_features::{OsFeatures, WindowsVersion};

/// ウィンドウの題。
const TITLE: &str = "バージョン情報";
/// 本文の幅 (px)。
const BODY_WIDTH: f32 = 420.0;
/// まとまり (アプリ、GitHub、人に伝える内容) の間に足す余白 (px)。
const GROUP_GAP: f32 = 8.0;
/// GitHub のリポジトリの最初のページ。
const REPOSITORY_URL: &str = "https://github.com/yofukezaka/utattemix";
/// Windows 11 の最初のビルド番号。 Windows 11 の内部の版も 10.0 なので、ビルド番号で分ける。
const WINDOWS_11_FIRST_BUILD: u32 = 22000;

/// ウィンドウの表示状態と、開いている間だけ持つ値。
pub struct VersionWindow {
    frame: HelpFrame,
    /// 人に見てもらうための 2 行。 開いたときに作る。
    support_info: String,
    /// 最後に押した `GitHub を開く` が失敗したか。
    link_failed: bool,
    /// 最後に押した `コピー` が成功したか。 押していなければ `None`。
    copied: Option<bool>,
}

impl Default for VersionWindow {
    fn default() -> Self {
        Self {
            frame: HelpFrame::new(TITLE),
            support_info: String::new(),
            link_failed: false,
            copied: None,
        }
    }
}

impl VersionWindow {
    /// 「ヘルプ」>「バージョン情報」を選んだとき。 閉じていれば、Windows の版を得て、前の結果の文を消して開く。
    /// すでに開いていれば、前に出すだけ。
    pub fn open(&mut self, ctx: &egui::Context, os: &dyn OsFeatures) {
        if !self.frame.is_open() {
            self.support_info = support_info(env!("CARGO_PKG_VERSION"), os.windows_version());
            self.link_failed = false;
            self.copied = None;
        }
        self.frame.open(ctx);
    }

    /// ウィンドウを描く。 閉じていれば何もしない。
    pub fn show(&mut self, ctx: &egui::Context, os: &dyn OsFeatures) {
        let Self {
            frame,
            support_info,
            link_failed,
            copied,
        } = self;
        frame.show(ctx, BODY_WIDTH, |ui| {
            ui.label("Utattemix");
            ui.label(concat!("バージョン ", env!("CARGO_PKG_VERSION")));
            ui.label("MIT ライセンス");

            ui.add_space(GROUP_GAP);
            ui.label(REPOSITORY_URL);
            if ui.button("GitHub を開く").clicked() {
                *link_failed = !os.open_link(REPOSITORY_URL);
            }
            if *link_failed {
                ui.label("ブラウザーを開けませんでした。 上の場所をブラウザーに入力してください。");
            }

            ui.add_space(GROUP_GAP);
            ui.label("パソコンにくわしい人に見てもらうときは、次の内容を伝えてください。");
            ui.label(support_info.as_str());
            if ui.button("コピー").clicked() {
                *copied = Some(os.copy_text(support_info));
            }
            match copied {
                Some(true) => {
                    ui.label("コピーしました");
                }
                Some(false) => {
                    ui.label("コピーできませんでした。 上の内容を書き写してください。");
                }
                None => {}
            }
        });
    }
}

/// 人に見てもらうための 2 行。 アプリの版と Windows の版だけで、パスや名前は入れない。
fn support_info(version: &str, windows: Option<WindowsVersion>) -> String {
    let windows = match windows {
        Some(WindowsVersion {
            major,
            minor,
            build,
        }) => {
            let name = if build >= WINDOWS_11_FIRST_BUILD {
                "11"
            } else {
                "10"
            };
            format!("Windows {name} ({major}.{minor}.{build})")
        }
        None => "Windows (版を取得できませんでした)".to_string(),
    };
    format!("Utattemix {version}\n{windows}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_info_names_windows_11_from_build_22000() {
        let windows = |build| {
            Some(WindowsVersion {
                major: 10,
                minor: 0,
                build,
            })
        };
        assert_eq!(
            support_info("0.1.0", windows(22000)),
            "Utattemix 0.1.0\nWindows 11 (10.0.22000)"
        );
        assert_eq!(
            support_info("0.1.0", windows(21999)),
            "Utattemix 0.1.0\nWindows 10 (10.0.21999)"
        );
    }

    #[test]
    fn support_info_says_when_the_windows_version_is_unknown() {
        assert_eq!(
            support_info("0.1.0", None),
            "Utattemix 0.1.0\nWindows (版を取得できませんでした)"
        );
    }
}
