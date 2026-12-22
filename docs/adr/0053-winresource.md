# 0053: winresource (実行ファイルへのアイコンと版の情報の埋め込み)

- 日付: 2026-12-22
- 対象クレート: winresource
- 状態: 採用

## 背景

実行ファイル `utattemix.exe` に、アイコンと、エクスプローラーのプロパティに出る名前・版・著作権を持たせる (Issue #284、f154)。 vox-app の `build.rs` が、`crates/vox-app/assets/icon.ico` と版の情報を Windows の資源として実行ファイルに埋め込む。 ウィンドウのアイコン (eframe の `icon_data::from_png_bytes`) は依存を増やさないので、この ADR の対象ではない。

## 確認した項目

### Windows 対応状況と Rust との互換性

- Windows のための crate である。 `x86_64-pc-windows-msvc` で、Windows SDK の `rc.exe` を探して資源をコンパイルし、`cargo:rustc-link-arg` でリンクする。 `rc.exe` は Visual Studio のビルドツールと一緒に入る。 GitHub の CI のランナーで動くかは、PR の CI で確かめる (手元では動いた)。
- `rust-version` の指定はなく、この版で使っている Rust 1.100.1 でビルドできた。
- `build.rs` では `CARGO_CFG_TARGET_OS` が `windows` のときだけ呼ぶ。 Windows 以外では何もしない。
- 埋め込める欄を、実際に確かめた。 `winresource::WindowsResource` で、アイコンと次の欄を入れられる。

| 欄 | 入れ方 | 確かめた結果 (`utattemix.exe`) |
| --- | --- | --- |
| アイコン | `set_icon("…/icon.ico")` (名前 ID 1) | 実行ファイルから 32×32 のアイコンを取り出せた |
| `ProductName`・`FileDescription` | `set("…", "Utattemix")` | `Utattemix` |
| `ProductVersion`・`FileVersion` (文字) | `set("…", CARGO_PKG_VERSION)` | `0.1.0` |
| `LegalCopyright` | `set("LegalCopyright", …)` | `LICENSE.md` の `Copyright (c)` の行と同じ文字 |
| 数の版 (`FILEVERSION`・`PRODUCTVERSION`、固定の部分) | `CARGO_PKG_VERSION_MAJOR`・`MINOR`・`PATCH` から自動で作られる | 4 つ目の数は 0 |

- 既定では `ProductName` と `FileDescription` が `CARGO_PKG_NAME` (`vox-app`) になるため、どちらも上書きした。 `InternalName`・`OriginalFilename` は、既定では入らない。 版の情報のブロックに `vox-app` が出ないことは、`crates/vox-app/tests/exe_properties.rs` が確かめる。
- マニフェストは、`set_manifest` を呼ばなければ入らない。 画面の拡大率の扱いやダイアログの見た目を変えないため、入れない。

### メンテナンス状況

- 最後のリリースは 0.1.34 (2026-10-12)。 2026 年に 0.1.29 から 0.1.34 まで 6 回出ている。 直近の push は 2026-10-12。 crates.io の直近の取得数は約 830 万で、Rust の Windows アプリで広く使われている。 リポジトリは `BenjaminRi/winresource` で、アーカイブされていない。

### ライセンス

- winresource は MIT。 `cargo deny check licenses` が通る (`deny.toml` に例外を加えない)。
- 推移的な依存 (通常の依存の閉包) は 13 クレートで、ライセンスはすべて `deny.toml` の `allow` にある。

| クレート | ライセンス |
| --- | --- |
| winresource 0.1.34 | MIT |
| toml 1.2.3、toml_datetime 1.1.3、toml_parser 1.1.7、toml_writer 1.2.0、serde_spanned 1.1.3、serde_core 1.0.230 | MIT OR Apache-2.0 |
| indexmap 2.14.2、hashbrown 0.17.2、equivalent 1.0.3 | MIT OR Apache-2.0 |
| version_check 0.9.5 | MIT/Apache-2.0 |
| winnow 1.0.5 | MIT |
| memchr 2.8.4 | Unlicense OR MIT |
| foldhash 0.2.0 | Zlib |

- ワークスペースに新しく入るクレートは、winresource と toml_writer の 2 つである。 ほかは、すでに別の依存が持ち込んでいる。
- ビルド用の依存なので、実行ファイルにはコードが入らない。 配布物の許諾文の一覧 (f151) には載らない。 `cargo deny check licenses` と `pwsh scripts/check-adr.ps1` の対象にはなる。
- 埋め込む `icon.ico` の絵は、自作で MIT である (f154)。

### 処理速度と音質

- 処理速度にも音にも関わらない。 ビルドのときに `rc.exe` を 1 回呼ぶだけで、実行時のコードを増やさない。 実行ファイルの大きさは、資源 (アイコンの 8 つの大きさ) の分だけ増える。

### 既存ライブラリとの競合

- 競合しない。 `windows-sys` とは別の crate で、実行時には何も使わない。
- 版の情報を読んで確かめるテストのために、`windows-sys` (ADR 0016) の feature `Win32_Storage_FileSystem` を `[dev-dependencies]` に足す。 本番のビルドの feature は変わらない。 新しい crate は増えない。

### 未成熟・実験的な場合のリスクと撤退方法

- 未成熟ではない。 ただし、`rc.exe` が見つからない環境ではビルドが失敗する。 リリースのビルドは Windows ランナーで行うので、問題にならない。
- 撤退は、embed-resource への入れ替えである。 `build.rs` の `winresource::WindowsResource` の組み立てを、`.rc` ファイルと `embed_resource::compile` に替える。 `copyright_line` と統合テストは変えずに使える。 撤退してもテストで同じ欄を確かめられる。

## 決定

- 実行ファイルへのアイコンと版の情報の埋め込みに、winresource 0.1.34 を `crates/vox-app` の `[build-dependencies]` に加える。 対象クレートは vox-app である。
- embed-resource (3.0.12、MIT) と比べた。
  - embed-resource は、手で書いた `.rc` ファイルをコンパイルして埋め込む。 アイコンと欄は入れられるが、版・著作権を `.rc` に渡す書き方 (マクロの定義と引用符の扱い) を自分で組む必要がある。 数の版 (固定の部分) も `.rc` に手で書く。
  - winresource は、`CARGO_PKG_VERSION` から数の版 (4 つ目は 0) を作り、欄を `set` で渡せる。 アイコンと、必要な 5 つの欄のすべてを入れられたので、替える理由がなかった。 embed-resource は動かして確かめていない。
- マニフェストは入れない。
- 著作権の行は `LICENSE.md` から `build.rs` が読む。 取り出す関数 `copyright_line` は `crates/vox-app/build/copyright.rs` にあり、`build.rs` とテストが同じファイルを `#[path]` で共有する。
