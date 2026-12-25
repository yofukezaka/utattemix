# 0016: vox-app のローカル時刻の時差の取得、ウィンドウの最大化の状態の確認、フォルダを開く操作に windows-sys を使う

- 日付: 2026-12-10
- 改訂: 2026-12-24 (ウィンドウの最大化の状態を OS に尋ねる `IsZoomed` を加えた。 #340)
- 改訂: 2026-12-25 (書き出し先のフォルダをエクスプローラーで開く `ShellExecuteW` を加えた。 #279)
- 対象クレート: windows-sys
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性

- windows-sys 0.61.2。 Windows API の生の FFI 宣言 (`windows_link::link!` で `kernel32.dll` などを結ぶ) を持つクレートである。 `rust-version` は 1.71 で、`rust-toolchain.toml` の 1.100.1 から使える (確認したファイル: windows-sys 0.61.2 の `Cargo.toml`。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 `%CARGO_HOME%\registry\src\index.crates.io-<hash>\windows-sys-0.61.2\Cargo.toml`)。
- 使った API (確認したファイル: windows-sys 0.61.2 の `src\Windows\Win32\System\Time\mod.rs`): `GetTimeZoneInformation(lptimezoneinformation: *mut TIME_ZONE_INFORMATION) -> u32` と、`TIME_ZONE_INFORMATION` の `Bias: i32`、`StandardBias: i32`、`DaylightBias: i32` (いずれも分)。 戻り値は 0 (夏時間の区別なし・不明)、1 (標準時)、2 (夏時間)。 時差 (秒) は、`-(Bias + 戻り値に応じた StandardBias か DaylightBias) × 60` で求める。
- 使った API (確認したファイル: windows-sys 0.61.2 の `src\Windows\Win32\UI\WindowsAndMessaging\mod.rs`): `IsZoomed(hwnd: HWND) -> BOOL` (`user32.dll`)。 ウィンドウが最大化されていれば 0 以外を返す。 ハンドルは、eframe のウィンドウの `window_handle` から得る。
- 使った API (確認したファイル: windows-sys 0.61.2 の `src\Windows\Win32\UI\Shell\mod.rs`): `ShellExecuteW(hwnd: HWND, lpoperation: PCWSTR, lpfile: PCWSTR, lpparameters: PCWSTR, lpdirectory: PCWSTR, nshowcmd: SHOW_WINDOW_CMD) -> HINSTANCE` (`shell32.dll`)。 動詞は `explore`、表示の指定は `SW_SHOWNORMAL` (`src\Windows\Win32\UI\WindowsAndMessaging\mod.rs`)。 戻り値が 32 より大きければ成功。 宣言は `#[cfg(feature = "Win32_UI_WindowsAndMessaging")]` の付いた項目で、モジュール `UI::Shell` には `Win32_UI_Shell` が要る。
- feature は `default-features = false` で、`Win32_System_Time`、`Win32_UI_Shell`、`Win32_UI_WindowsAndMessaging` だけを有効にする (`Cargo.toml` の `Win32_System_Time = ["Win32_System"]`、`Win32_UI_Shell = ["Win32_UI"]`、`Win32_UI_WindowsAndMessaging = ["Win32_UI"]`)。 `HWND` と `HINSTANCE` の `Foundation` は、`Win32_UI` が依存する `Win32` が有効にする。 テスト (dev-dependencies) では ADR 0053 の feature `Win32_Storage_FileSystem` も使うが、本番のビルドの feature は変わらない。
- `Cargo.lock` に新しい版は加わらない。 windows-sys 0.61.2 は eframe、egui-winit、rfd がすでに使っている。 vox-app の依存の一覧に加わるだけである。

### メンテナンス状況

- Microsoft の `windows-rs` リポジトリが生成・公開するクレートで、Windows API の定義を Microsoft が機械的に生成している。 egui 系のクレートと rfd がこの版を使っており、ビルドは既存の依存と同じ版で済む。

### ライセンス

- `MIT OR Apache-2.0` (windows-sys 0.61.2 の `Cargo.toml` の `license`)。 MIT を選べるため、MIT のままアプリを配布できる。 `docs/tech-stack.md` の「使ってよい」区分に当たり、`deny.toml` の `allow` に加える識別子はない。 `cargo deny check licenses` で確かめた。

### 処理速度と音質

- 音質には関係しない。 復旧の提案のダイアログを描くときに、時差を取る関数を呼ぶだけで、ほとんど時間がかからない。 `IsZoomed` は、ウィンドウの写しを取るたび (`App::logic` のたび) に呼ぶが、状態を読むだけである。 `ShellExecuteW` は、ユーザーが `フォルダを開く` を押したときだけ呼ぶ。

### 既存ライブラリとの競合

- 競合するライブラリはない。 時刻の変換用のクレート (`chrono`、`time` など) を新しく加える代わりに、すでに依存の中にあるクレートを直接使う。 時差の取得は `LocalOffset` トレイトの裏に置き (`crates/vox-app/src/local_offset.rs`)、テストは固定の時差を返す偽の実装に差し替える。 `unsafe` は、`GetTimeZoneInformation` (`local_offset.rs`)、`IsZoomed` (`layout_memory.rs`)、`ShellExecuteW` (`os_features.rs`) を呼ぶ 3 箇所だけである。 フォルダを開く操作は `OsFeatures` トレイトの裏に置く。 フォルダを開くためのクレート (`open`、`opener` など) は新しく加えない。
- `IsZoomed` を使う理由: winit の `is_maximized` だけでは、最大化のまま最小化したウィンドウを戻す瞬間 (大きさは最大化後なのに、まだ最大化と答えない) を見分けられず、最大化の前の位置と大きさを最大化の大きさで上書きする。 比べた案の「写しが 2 回続けて同じになったら確定する」は、直前の位置を取り損ねる間が 500 ms に延びるので採らない。

### 未成熟・実験的な場合のリスクと撤退方法

- 保守が続いており、実験的な機能は使わない。
- 撤退する場合は、`SystemLocalOffset` を別の実装 (別のクレートの時差の API など) に置き換える。 `LocalOffset` トレイトの裏にあるため、`local_offset.rs` と vox-app の `Cargo.toml` だけの変更で済む。 `IsZoomed` をやめる場合は、`layout_memory.rs` の `is_zoomed` を別の見分け方に置き換える。 `ShellExecuteW` をやめる場合は、`SystemOsFeatures` を別の実装 (`explorer.exe` の起動や別のクレート) に置き換える。 `OsFeatures` トレイトの裏にあるため、`os_features.rs` と vox-app の `Cargo.toml` だけの変更で済む。

## 決定

- vox-app のローカル時刻の時差の取得、ウィンドウの最大化の状態の確認、フォルダを開く操作に windows-sys を使う。 版の指定は `0.61`、`default-features = false`、feature は `Win32_System_Time`、`Win32_UI_Shell`、`Win32_UI_WindowsAndMessaging`。 `Cargo.lock` が 0.61.2 に固定する。
- 復旧の提案のダイアログの「自動保存した日時」は、自動保存した時刻 (Unix 秒) にこの時差を足して表示する。
- 配置の記憶のウィンドウの写しは、winit の `is_maximized` と `IsZoomed` が食い違う間は取らない。
- フォルダを開くときは、先にフォルダがあるかを調べ、なければ OS を呼ばない。
