# 技術スタック

Windows 10/11（x64）向けに、Rust と egui/eframe で作る。下表の採用技術は第一候補である。着手時に最新版のメンテナンス状況とライセンスを確認し、「ライブラリ選定基準」を満たす代替があれば差し替えてよい。

## 実行環境と言語

| 項目 | 採用 | 備考 |
| --- | --- | --- |
| OS | Windows 10 / Windows 11（x64） | ARM64版Windowsは初期対象外。ボーカルの分離は、Windows 11 と Windows 10 の 22H2 だけに対応する |
| 言語 | Rust stable | MSRV（最低対応バージョン）を rust-toolchain.toml で固定する |
| ビルド | Cargoワークスペース | |
| GUI | egui / eframe | 描画バックエンドは wgpu を第一候補とする |

## 主要ライブラリ

| 用途 | 第一候補 | 補足・リスク |
| --- | --- | --- |
| 音声出力 | cpal（WASAPI） | ASIOは cpal の機能で対応できるが、Steinberg ASIO SDK のライセンス確認が必要なためオプション扱い |
| 音声デコード | symphonia | WAV・FLAC・MP3・OGG Vorbis |
| WAV書き出し | 自作（vox-io） | 見出しとサンプルを標準ライブラリだけで書き、一時ファイルから置き換える。 hound は使わない（[ADR 0048](adr/0048-export-mix-dither-wav.md)） |
| サンプルレート変換 | rubato | |
| FFT | rustfft + realfft | |
| ニューラルモデル推論 | ort（ONNX Runtime） | ボーカル分離、任意でニューラルピッチ推定。GPUは WebGPU (Dawn の D3D12) を使う。`onnxruntime.dll` は自前でビルドする。 [ADR 0058](adr/0058-onnxruntime-webgpu.md) |
| 大きなファイルの読み出し | memmap2 | デコード済みPCMキャッシュのメモリマップ |
| スレッド間通信 | rtrb（リアルタイム用のロックフリーSPSCキュー）、crossbeam-channel（一般用） | |
| 共有状態の差し替え | arc-swap | 再生用スナップショットの受け渡し |
| 並列処理 | rayon | 解析・レンダリング |
| シリアライズ | serde + serde_json（編集データ）、独自の単純なバイナリ形式（解析結果のファイル） | 汎用バイナリ形式のクレートを使う場合は保守状況を確認する |
| ハッシュ | blake3 | 音源の同一性確認、レンダリングキャッシュのキー |
| SHA-256 | sha2 | 分離モデルのダウンロードと使う直前の検証。 [ADR 0062](adr/0062-model-download-winhttp-sha2.md) |
| エラー処理・ログ | thiserror、tracing、tracing-subscriber | |
| eframe の保存の失敗のログ | log | eframe が `log` で知らせる、配置の記憶のファイルの失敗を受けて tracing に渡す (`log_bridge.rs`)。 [ADR 0057](adr/0057-log.md) |
| ウィンドウとペインの配置の保存 | eframe の `persistence` feature | ファイルの読み書きと、ウィンドウの復元を任せる。 [ADR 0001](adr/0001-gui-eframe-egui.md) |
| ファイル選択ダイアログ、起動の失敗のメッセージ | rfd | 音声ファイル、プロジェクトの保存先、開くプロジェクトのフォルダを選ぶ、OS のネイティブのダイアログ。 画面が出る前の起動の失敗を知らせる、OS のメッセージの画面 |
| Windows API の呼び出し | windows-sys | ローカル時刻の UTC からの時差の取得、ウィンドウの最大化の状態の確認 (`IsZoomed`)、フォルダとリンクを開く (`ShellExecuteW`)、クリップボードへのコピー、Windows の版の取得 (`RtlGetVersion`)、分離の子のプロセスをアプリと一緒に終わらせるジョブ オブジェクト。 [ADR 0016](adr/0016-app-windows-sys.md)。 分離モデルのダウンロードの通信 (WinHTTP。 [ADR 0062](adr/0062-model-download-winhttp-sha2.md)) |
| 分離の GPU の一覧と DLL の読み込み | windows | DXGI と D3D12 で使う GPU を選び、ONNX Runtime の DLL を読む (`vox-separator`)。 [ADR 0061](adr/0061-separator-windows.md) |
| ウィンドウの位置と最大化 | egui-winit | 初回に、隠れているウィンドウを画面に出さずに最大化する。 配置の記憶は、ウィンドウの位置・大きさ・最大化の型 (`WindowSettings`) を使う。 eframe がすでに使っている。 版は eframe とそろえる。 [ADR 0056](adr/0056-egui-winit.md) |
| 実行ファイルへのアイコン・版の埋め込み | winresource | ビルド用の依存 (`build.rs`)。 アイコン、製品名、版、著作権を Windows の資源として実行ファイルに入れる。 [ADR 0053](adr/0053-winresource.md) |
| テスト | cargo test、proptest、criterion、egui_kittest、assert_no_alloc | |
| ライセンス検査 | cargo-deny | 依存ライブラリのライセンスを CI で検査する |
| 配布 | ZIP (自作のスクリプトと GitHub Actions) | MSI インストーラーは後で決める。 コード署名は付けない。 [ADR 0052](adr/0052-release-distribution.md)。 分離の実行ファイルと DLL は [ADR 0064](adr/0064-separator-package.md) |

## ライブラリ選定基準

新しいライブラリを導入するときは次を確認し、結果を ADR（Architecture Decision Record）として `docs/adr/` に残す。

- Windows 対応状況と Rust との互換性
- メンテナンス状況（最終リリース日、issue への対応）
- ライセンス（下の「ライセンス」を満たすこと）
- 処理速度と音質
- 既存ライブラリとの競合
- 未成熟・実験的なライブラリを採る場合は、そのリスクと撤退方法

## ライセンス

アプリは MIT ライセンスで公開する。依存ライブラリと同梱物は、MIT のまま配布できるものに限る。

| 区分 | 例 | 扱い |
| --- | --- | --- |
| 使ってよい | MIT、Apache-2.0、BSD-2-Clause、BSD-3-Clause、ISC、Zlib、Unicode-3.0 | そのまま使える。配布物にライセンス表記を含める |
| 個別に判断 | MPL-2.0、LGPL、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause、NCSA、BSL-1.0 | 採用前に ADR で、配布形態と義務を整理してから決める。MPL-2.0、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause は ADR で許可した（MPL-2.0 は [ADR 0003](adr/0003-decoder-symphonia.md)、OFL-1.1 と Ubuntu-font-1.0 は [ADR 0001](adr/0001-gui-eframe-egui.md)、BSD-1-Clause は [ADR 0010](adr/0010-engine-realtime.md)）。 W3C-20150513 と SunPro は、ソースの中の表示に限り [ADR 0051](adr/0051-license-notices.md) で認めた。 配る DLL に入る部品の MPL-2.0 (Eigen)、NCSA、BSL-1.0 は [ADR 0058](adr/0058-onnxruntime-webgpu.md) で許可した。 同じく配る DLL の、ONNX Runtime 本体の MPL-2.0 のファイル、独自の許諾文 (Lucent、Xerox、University of Florida、Intel、Fabian Giesen)、HPND、作者の許可で Eigen に取り込まれた Cephes は [ADR 0064](adr/0064-separator-package.md) で認めた |
| 使わない | GPL、AGPL（例：Rubber Band）、非商用限定、ライセンス不明 | 採用しない |

- cargo-deny で許可するライセンスの一覧を設定し、CI で検査する。
- Cargo.toml の各クレートに `license = "MIT"` を書く。
- Microsoft の C ランタイム (静的ライブラリ) は MIT の対象外の例外とし、[ADR 0052](adr/0052-release-distribution.md) を根拠に、守る条件を満たして実行ファイルに入れて配る。 `onnxruntime.dll` に静的に入る Microsoft のランタイムも同じ扱いとする ([ADR 0058](adr/0058-onnxruntime-webgpu.md))。
- `dxcompiler.dll` (Microsoft の DirectX Shader Compiler) は、Microsoft の条件が当たる可能性が残るため、MIT の対象外の例外とし、[ADR 0058](adr/0058-onnxruntime-webgpu.md) を根拠に、守る条件を満たして配布ZIPに入れて配る。
- ASIO 対応は Steinberg ASIO SDK のライセンスがオープンソースでの再配布と合わないため、既定のビルドには含めない。
- 配布ZIPには、依存ライブラリのライセンス表記一覧 (`THIRD-PARTY-NOTICES.txt`) を入れる。 MSI インストーラーを作るときも同じとする。

### ライセンス表記の一覧

アプリの「ライセンス表記」に出す文は、リポジトリ直下の `THIRD-PARTY-NOTICES.txt` に置き、実行ファイルに埋め込む。 作り方と判断は [ADR 0051](adr/0051-license-notices.md) に書く。

- `pwsh scripts/update-license-notices.ps1` で作る。 手では直さない。 `-Check` を付けると、書かずに、置いてある文書が古くないかを調べる。 CI はこれを流す。
- 依存ライブラリを足す・外す・版を変えるときは、同じ変更で作り直す。 ソースに許諾文がないクレートは、その版の上流のリポジトリで確かめた文を `licenses/` に置く。 ソースのファイルの中に別の許諾文があるクレートは、その文を `種類: 追加の表示` を付けて `licenses/` に置く ([ADR 0051](adr/0051-license-notices.md))。 `licenses/` の文の対象の版が `Cargo.lock` と違うと失敗するので、その版の文を確かめてから、版を直す。 版を上げたときは、`crates/vox-app/tests/license_notices.rs` に版を書いた期待値も直す。
- `rust-toolchain.toml` の版を変えるときは、その版の配布物の文書 (`share/doc/rust/COPYRIGHT-library.html`) と上流の文を確かめて `licenses/rust-std.txt` を直し、作り直す。 直すまで検査は失敗する。
- `LICENSE.md` を変えるときは、同じ変更で作り直す。 `LICENSE.md` だけの変更では CI が動かないためである。
- Microsoft の C ランタイムの文は `licenses/ms-c-runtime.txt` に置く。 この文は版を持たず、条件を確かめた場所と日付を残す。
- `onnxruntime.dll` と `dxcompiler.dll` に含まれる部品の文は `licenses/dll-*.txt` に置く。 集め方は [ADR 0064](adr/0064-separator-package.md) による。

## 学習済みモデルの扱い

- ボーカル分離などのモデルは、コードのライセンスと重みのライセンスを別々に確認する。学習データ由来で非商用に限られる重みがあり、MIT で配布するアプリには同梱できないため。
- 同梱するモデルは、重みのライセンスに加えて学習データの条件も含めて判断する。 同梱せず使う人がダウンロードするモデルは、重みのライセンスで判断し、学習データの条件は画面の文で知らせる。 分離のモデルは後者である ([ADR 0065](adr/0065-separation-models.md))。
- 重みのライセンスが「使ってよい」に当てはまらないモデルは同梱しない。使う場合は、ユーザーが自分で入手して読み込む形にする。
- モデルは ONNX 形式で、同梱するか、使う人の操作でダウンロードする。 ダウンロードするモデルは、版と SHA-256 を一覧 (`SEPARATION_MODELS`) に固定する。
