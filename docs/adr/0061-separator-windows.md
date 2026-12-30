# 0061: vox-separator の GPU の一覧と DLL の読み込みに windows を使う

- 日付: 2026-12-30
- 対象クレート: windows
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性

- windows 0.62.2。 Microsoft の `windows-rs` が、Windows API の定義から生成するクレートで、COM のインターフェイスも持つ。 `rust-version` は 1.82 で、`rust-toolchain.toml` の 1.100.1 で使える (確認したファイル: windows 0.62.2 の `Cargo.toml`)。
- 使う API (確認したファイル: windows 0.62.2 の `src\Windows\Win32\` の下の `mod.rs`):
  - `Graphics\Dxgi`: `CreateDXGIFactory1`、`IDXGIFactory1::EnumAdapters1`、`IDXGIAdapter1::GetDesc1`、`IDXGIFactory6::EnumAdapterByGpuPreference`
  - `Graphics\Direct3D12`: `D3D12CreateDevice` (出力先を null にして、作れるかだけを尋ねる)
  - `System\LibraryLoader`: `SetDefaultDllDirectories`、`LoadLibraryExW`
  - `System\Diagnostics\Debug`: `GetErrorMode`、`SetErrorMode`
  - `Foundation`: `FreeLibrary`
  - `System\Threading`: `GetCurrentProcess`、`TerminateProcess`
- feature は `Win32_Graphics_Direct3D`、`Win32_Graphics_Direct3D12`、`Win32_Graphics_Dxgi`、`Win32_Graphics_Dxgi_Common`、`Win32_System_Diagnostics_Debug`、`Win32_System_LibraryLoader`、`Win32_System_Threading` を有効にする。 テストだけで、`Win32_System_Console` と `Win32_UI_WindowsAndMessaging` も有効にする。
- `IDXGIFactory6` がない古い Windows 10 では `adapterIndex` を求められず、GPU の失敗になる。 そのような Windows では確かめていない ([ADR 0058](0058-onnxruntime-webgpu.md))。
- `vox-separator.exe` は `dxgi.dll` と `d3d12.dll` を読み込む (リリースのビルドの読み込みの表で確かめた)。 `d3d12.dll` は `scripts/check-package.ps1` の許す一覧にないので、`vox-separator.exe` を配布物に入れるとき (f248) に、[ADR 0052](0052-release-distribution.md) の足し方で加える。
- `Cargo.lock` に windows の新しい版は加わらない。 0.62.2 は、cpal 0.18.2 (vox-engine) と、eframe が使う wgpu がすでに使っている。

### メンテナンス状況

- `microsoft/windows-rs` はアーカイブされておらず、2026-12-30 に更新があった。
- crates.io の最新の版は 0.101.0 (2026-11-30) である。 使う 0.62.2 は 2025-10-06 の版で、取り下げられていない。 cpal と wgpu が使う版にそろえ、同じクレートを 2 つの版でビルドしないようにする。

### ライセンス

- `MIT OR Apache-2.0` (windows 0.62.2 の `Cargo.toml` の `license`)。 「使ってよい」区分に当たり、`deny.toml` の `allow` に加える識別子はない。 `cargo deny check licenses` で確かめた。

### 処理速度と音質

- 音には関係しない。 呼ぶのは、起動時のエラーモードの設定と DLL の読み込み、GPU の一覧、終了だけである。 開発用の PC のリリースのビルドで、`probe` (2 つの DLL の読み込みと GPU の一覧) は起動から終了まで 0.13 秒だった。

### 既存ライブラリとの競合

- windows-sys 0.61.2 ([ADR 0016](0016-app-windows-sys.md)) には、DXGI と D3D12 の定義がない (`src\Windows\Win32\Graphics` にモジュールがないことを確かめた)。
- `vox-separator` で `unsafe` があるのは、`dxgi.rs`、`runtime_files.rs`、`main.rs` の 3 ファイルである。 GPU の一覧と推論は `Backend` トレイトの裏に置き、テストは偽の実装に差し替える。

### 未成熟・実験的な場合のリスクと撤退方法

- Microsoft が保守している。 版の間で関数の形が変わることはある。
- 撤退する場合は、`dxgi.rs`、`runtime_files.rs`、`main.rs` の呼び出しを、ほかの FFI の宣言に置き換える。 `Backend` トレイトの外には、windows の型が出ない。

## 決定

- `vox-separator` の GPU の一覧 (DXGI と D3D12)、DLL の読み込み、プロセスの終了に windows を使う。 版の指定は `0.62` で、`Cargo.lock` が 0.62.2 に固定する。
- 起動してすぐ、DLL を読む前に、プロセスのエラーモードに `SEM_FAILCRITICALERRORS` を足す (今の値は残す)。 足さないと、壊れた DLL の `LoadLibraryExW` は「正しくないイメージ」のダイアログを出し、閉じられるまで戻らないため、`runtime` の失敗にならない。 アプリをエクスプローラーから起動すると、子のエラーモードは普通は 0 になる。 エラーモードはプロセス全体に効くので、Dawn が後で読む DLL にも効く。 `tests/executable.rs` が、`CREATE_DEFAULT_ERROR_MODE` で起動して確かめる。
- DLL は、絶対パスにしてから `LoadLibraryExW` で読む。 探すのは、その DLL のフォルダと OS の既定のフォルダだけにする。
- 起動してすぐ、DLL を読む前に `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)` を呼び、プロセス全体で、名前だけで読む DLL を現在のフォルダと PATH から探さないようにする。 失敗は `runtime` とする。 `dxcompiler.dll` が `dxil.dll` を名前だけで読みにいくためで、呼ばないと、現在のフォルダや PATH に置かれた `dxil.dll` が読み込まれて実行される。 おとりの `dxil.dll` で、呼ばないと読み込まれること、呼ぶと読み込まれず、`probe`、蒸留版の GPU と CPU、本家版の GPU が成功することを確かめた。
- 推論の ort と ONNX Runtime は [ADR 0058](0058-onnxruntime-webgpu.md) に従う。
- 合わせて使うクレート:
  - `vox-separator` は、標準出力の行と、出力の WAV の独自のチャンクの JSON に serde_json ([ADR 0012](0012-core-serde.md)) を使う。
  - `vox-core` は、`vox-separator` の子のプロセスをアプリと一緒に終わらせるジョブ オブジェクトに、windows-sys ([ADR 0016](0016-app-windows-sys.md)) を使う。
