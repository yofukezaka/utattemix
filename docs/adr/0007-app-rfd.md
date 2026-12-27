# 0007: vox-app のファイル選択ダイアログに rfd を使う

- 日付: 2026-12-10
- 対象クレート: rfd
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性

- rfd 0.18.0。 Windows (x64) では `windows-sys` 0.61 の COM (`IFileOpenDialog`) を使うネイティブのダイアログを開く。 `edition` は 2021、`rust-version` は 1.92 で、`rust-toolchain.toml` の 1.100.1 とワークスペースの edition 2024 から使える (確認したファイル: rfd 0.18.0 の `Cargo.toml`。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 `%CARGO_HOME%\registry\src\index.crates.io-<hash>\rfd-0.18.0\Cargo.toml`)。
- feature は `default-features = false` で、すべて外す。 既定の `xdg-portal` と `wayland` は Linux 向けで、Windows のビルドには要らない。 `common-controls-v6` (マニフェストで ComCtl32 v6 を要求する) は使わない。
- 使った API (確認したファイル: `src\file_dialog.rs`): `rfd::FileDialog::new()`、`set_title(impl Into<String>)`、`add_filter(impl Into<String>, &[impl ToString])`、`set_parent<W: HasWindowHandle + HasDisplayHandle + ?Sized>(self, &W)`、`pick_file(self) -> Option<PathBuf>`。 同期版で、ダイアログを閉じるまで呼び出しスレッドを止める。 `set_parent` の引数には `eframe::Frame` を渡す (`eframe::Frame` は `raw-window-handle` の `HasWindowHandle` と `HasDisplayHandle` を実装している)。 親ウィンドウを指定すると、ダイアログを閉じるまで親ウィンドウの操作を受け付けない (モーダル)。 そのため、`raw-window-handle` を直接の依存に加える必要も、`unsafe` を書く必要もない。
- 起動の失敗のメッセージで使う API (f200、2026-12-28 に追記。 確認したファイル: `src\message_dialog.rs`、`src\backend\win_cid\message_dialog.rs`): `rfd::MessageDialog::new()`、`set_level(rfd::MessageLevel::Error)`、`set_title`、`set_description`、`set_buttons(rfd::MessageButtons::Ok)`、`show()`。 今の feature の設定 (`common-controls-v6` なし) では Windows の `MessageBoxW` になり、閉じるまで戻らず、親のウィンドウがなくても出せる。 依存と feature は変えない。
- Windows のビルドで `Cargo.lock` に加わるのは `rfd` だけである。 `windows-sys` 0.61.2 と `raw-window-handle`、`log`、`percent-encoding` は GUI ライブラリ経由ですでにある。 macOS・Web 向けのクレート (`objc2-uniform-type-identifiers` 0.3.2 など) も `Cargo.lock` に加わるが、Windows のビルドには入らない。

### メンテナンス状況

2026-12-10 に GitHub の API (`gh api repos/PolyMeilex/rfd`、`releases/latest`、`issues?state=closed`) で確かめた。 リポジトリは `Cargo.toml` の `repository` (github.com/PolyMeilex/rfd) である。

- 最終リリース: 0.18.0 (2026-11-07)。 採用する版と同じで、2026-12-10 の時点で約 1 か月前である。
- 最終の push: 2026-11-28。 リポジトリはアーカイブされていない。
- issue への対応: 直近の closed の issue に、2026-11-28 と 2026-11-29 に閉じたもの (#346、#352、#367、#368。 いずれも Windows・macOS・zenity 向けのダイアログの結果や拡張子の修正) がある。 開いている issue と PR の合計は 85 件 (API の `open_issues_count`)。 利用者の報告に継続して対応している。
- 保守が続いているとみなす根拠: 上記のとおり、直近 1 か月以内にリリースと issue の対応がある。 採用するのは同期版のファイル選択 (`FileDialog::pick_file`) だけで、API が小さい。 (f200、2026-12-28 に追記: 起動の失敗のメッセージ (`MessageDialog`、同期版の `show`) も使う。)

### ライセンス

- `MIT` (rfd 0.18.0 の `Cargo.toml` の `license`)。 MIT のままアプリを配布できる。 `docs/tech-stack.md` の「使ってよい」区分に当たり、`deny.toml` の `allow` に加える識別子はない。 `cargo deny check licenses` で確かめた。

### 処理速度と音質

- 音質には関係しない。 ファイルを選ぶ操作のときだけ、UI スレッドで 1 回呼ぶ。 ダイアログを開いている間は UI スレッドが止まるが、実行中の読み込みのジョブはワーカースレッドで動き続ける。 ダイアログを閉じた後の最初のフレームで進捗を反映する。

### 既存ライブラリとの競合

- 競合するライブラリはない。 `docs/tech-stack.md` にファイル選択ダイアログの第一候補の指定はなく、egui/eframe で使うネイティブのダイアログとして rfd を選んだ。 `FileDialog` トレイト (`crates/vox-app/src/file_dialog.rs`) の裏に置くため、テストは偽のダイアログに差し替える。

### 未成熟・実験的な場合のリスクと撤退方法

- 保守が続いている (上記)。 使う API は同期版のファイル選択だけで、実験的な機能 (非同期版、`xdg-portal`、`gtk3`、`gtk4`) は使わない。 (f200、2026-12-28 に追記: 起動の失敗のメッセージ (`MessageDialog`、同期版の `show`) も使う。)
- 撤退する場合は、`RfdFileDialog` を別の実装 (自前の egui のファイル選択画面など) に置き換える。 `FileDialog` トレイトの裏にあるため、`vox-app` の `file_dialog.rs` と `Cargo.toml` だけの変更で済む。 (f200、2026-12-28 に追記: 撤退するときは、`startup.rs` の `show_startup_message` も置き換える。)

## 決定

- vox-app のファイル選択ダイアログに rfd を使う。 版の指定は `0.18.0` で、`default-features = false`。 `Cargo.lock` が 0.18.0 に固定する。
- 音声ファイルの選択は `FileDialog` トレイトの `pick_audio` (親ウィンドウなし) と `pick_audio_modal` (親ウィンドウを指定) を通して呼ぶ。
- 画面が出る前の起動の失敗のメッセージにも、rfd の `MessageDialog` を使う (f200)。 `startup::show_startup_message` が呼び、自動テストは `startup::finish` の引数で差し替える。
