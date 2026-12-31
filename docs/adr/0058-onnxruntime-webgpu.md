# 0058: ボーカル分離の実行方式 (ort、ONNX Runtime、WebGPU)

- 日付: 2026-12-30
- 対象クレート: ort
- 状態: 採用

法的な助言ではない。 ライセンスの節は、条文を読んだ上での、このプロジェクトの判断の記録である。

## 背景

ボーカル分離のモデル (蒸留版と本家版) を、Rust の ort から ONNX Runtime の WebGPU で動かして配る。 実装 (f224) の前に、動くことと配れることを確かめた (Issue #511、[feature doc](../superpowers/specs/2026-12-30-f247-separator-feasibility.md))。 選んだ経緯は [docs/thoughts/2026-12-30-separator-runtime-choices.md](../thoughts/2026-12-30-separator-runtime-choices.md) にある。

確認 4 (Visual C++ のランタイムがない Windows での実行) は、Windows 11 と Windows 10 の仮想マシンで合格した。

依存を足すのは f224 である。

## 確認した項目

### Windows 対応状況と Rust との互換性

- ort は 2.0.0-rc.15 を使う。 `rust-version` は 1.92 で、`rust-toolchain.toml` の 1.100.1 で使える。 `default-features = false` とし、feature は `std`、`load-dynamic`、`api-31`、`webgpu` を使う。 ort が ONNX Runtime を取得する `download-binaries` は使わず、配る DLL を実行時に読み込む。
- ONNX Runtime は v1.31.1 (commit `6af1a932e2286d5c58166085d24c68783033edee`) を使う。 最新の公式版は 1.32.0 だが、ort 2.0.0-rc.15 が対象とする 1.31 系 (`api-31`) に合わせる。
- DLL の入手元は、`onnxruntime.dll` が自前のビルド、`dxcompiler.dll` が NuGet の `Microsoft.Direct3D.DXC` 1.8.2502.8 である (値は `## 決定`)。
- 自前でビルドする理由は 2 つある。
  - 公開されている WebGPU 入りの ONNX Runtime は、調べた 5 つのすべてが Visual C++ のランタイムを読み込む。 公式の ZIP 1.32.0、NuGet の `Microsoft.ML.OnnxRuntime.EP.WebGpu` 0.6.0、npm の `onnxruntime-node` 1.31.1、PyPI の `onnxruntime-webgpu` 1.27.0、pyke の 1.31.0 (ort が既定で取得するもの) である。
  - 公式のビルドは、使用状況の収集が既定で有効で、1DS SDK が HTTPS で送る (ONNX Runtime の `docs/Privacy.md`)。 通信はモデルのダウンロードだけとする分離の[合意要件](../superpowers/specs/2026-12-28-vocal-separation-design.md) 18 に反する。 `--no_telemetry` で作った DLL は、WinHTTP も WinINet も読み込まない。

### メンテナンス状況

- ort (pykeio/ort) は、2026-12-29 に更新があり、アーカイブされていない。 2.0 系は rc だけで正式版がない (rc.8 が 2024-10、rc.15 が 2026-10-19)。
- ONNX Runtime は Microsoft が保守している。

### ライセンス

- ort は MIT OR Apache-2.0、ONNX Runtime は MIT である。 ort が持ち込むクレート (ort-sys、libloading、smallvec、windows-link、ビルド用の glob) のライセンスは、`deny.toml` の `allow` にある。
- 配る DLL の再配布の区分と条件は、下の `## 配る DLL の再配布` に書く。

### 処理速度と音質

- 曲 1 (216 秒) を使い、同じモデル、同じ入力、同じ区間の切り方で、Python の onnxruntime-webgpu 1.27.0 のボーカルと比べた。 差は `20*log10(rms(Python) / rms(Rust - Python))` で、40 dB 以上を合格とする。 両方の RMS が 0 でなく有限で、フレーム数が同じことを確かめてから比べた。
- PC は Ryzen 7 7800X3D、RTX 4070 Ti、Windows 11 (build 26300) で、試作は `crt-static` でビルドした。 各 1 回の値で、時間はほかのビルドと並走した参考値である。

| 組 | 差 | 合否 | 自前ビルドの時間 (読み込みを含む) | GPU の専用メモリの最大 |
| --- | --- | --- | --- | --- |
| 蒸留版 CPU どうし | 67.64 dB | 合格 | 89 秒 | 使わない (メインメモリ 2.1 GiB) |
| 蒸留版 GPU どうし | 51.70 dB | 合格 | 12 秒 | 1590 MiB |
| 本家版 GPU どうし | 68.78 dB | 合格 | 18 秒 | 3625 MiB |

- 参考: 蒸留版の CPU と GPU の差は 48.75 dB である (npm の DLL 1.31.1 での値)。
- 配る 2 つの DLL の組でも、GPU の 2 組を曲 1 の全体で測った。 蒸留版 51.70 dB、本家版 68.78 dB で、出力は表の値を測ったときのものとビット単位で一致した。
- 表の時間とメモリ、確認 2、3 は、`Microsoft.ML.OnnxRuntime.EP.WebGpu` 0.6.0 の `dxcompiler.dll` (版は同じ 1.8.2502.8 で、ファイルは異なる) での値である。 蒸留版の CPU の組は `dxcompiler.dll` を使わない。 確認 2 の、WARP での推論の間に RTX の使用量が増えないことは、npm の DLL の蒸留版と、配る組の小さなモデルで確かめた。

### 既存ライブラリとの競合

- 推論のライブラリは、ほかにない。
- libloading は、ワークスペースにすでにある 0.8 系とは別に、0.9 系が増える。
- 画面の wgpu とは別に、`onnxruntime.dll` の中の Dawn が D3D12 を使う。 分離は別のプロセス `vox-separator` で動かすので、画面の描画とはデバイスを共有しない。

### 未成熟・実験的な場合のリスクと撤退方法

- ort は正式版がなく、rc の間は API が変わりうる。 版は `=2.0.0-rc.15` に固定する。
- 推論は `vox-separator` の別のプロセスに閉じる。 ort が使えなくなったら、同じ DLL の ONNX Runtime の C API を直接呼ぶ。
- WebGPU が使えない PC では、蒸留版を CPU で動かす。
- 自前のビルドは、版を上げるたびに作り直す手間がかかる (この PC で約 24 分)。 版を上げるときは、下の 2 か所の変更が当たること、DLL が読み込むもの、静的に入る部品を調べ直す。 `dxcompiler.dll` の版を変えるときも、読み込むものを調べ直す (`101.7.2207.25` は Visual C++ のランタイムを読み込んだ)。

## 動作確認の結果

番号は feature doc の `### 確かめること` に対応する。

| 確認 | 結果 | 内容 |
| --- | --- | --- |
| 1. 蒸留版は CPU と WebGPU、本家版は WebGPU で動き、数値の差の基準を満たす | 合格 | 上の表のとおり、3 組とも 40 dB 以上 |
| 2. 選んだ GPU を名指しして使わせられる | 合格 | `adapterIndex` で指定できた。 実物の GPU は 1 枚なので、2 つ目にはソフトウェアの WARP を使った。 npm の DLL では WARP を指定して推論まで行い、RTX の使用量は列挙の分 (自プロセスの計測で 13 MiB、性能カウンタで 17 MiB) から増えなかった。 自前のビルド (配る組) でも、小さなモデル (`### 確認 4 の実行`) の WARP の推論で、RTX の使用量は 13 MiB のままだった。 蒸留版は、RTX のある PC では WARP を指定したセッションの作成までを確かめた。 蒸留版と本家版の WARP での推論は、GPU のない仮想マシンで通った。 GPU が 2 枚ある PC では試していない |
| 3. CPU への切り替わりを検出できる | 合格 | 範囲外の番号、WebGPU のない DLL (公式の CPU 版 1.32.0)、`dxcompiler.dll` の不足が、どれも失敗になる。 正常なときは、両モデルとも全ノードが WebGPU に載る (蒸留版 3135、本家版 5964)。 確かめたのはセッションを作る時点までである |
| 4. DLL が、Visual C++ のランタイムのない Windows 10 と 11 で動く | 合格 | 内容は下の `### 確認 4 の実行`。 読み込みの表では、`onnxruntime.dll` は、Visual C++ のランタイムも `api-ms-win-crt-*` も読み込まない。 `dxcompiler.dll` は、Visual C++ のランタイムを読み込まず、UCRT (`api-ms-win-crt-*`。 Windows 10 から OS の一部) を読み込む |
| 5. 配るすべての DLL の再配布が許され、許諾文を載せられる | 合格 | `## 配る DLL の再配布`。 残る不確かさも同じ節にある |
| 6. DLL が `<ドライブ>:\Users\` の形のパスを含まない | 合格 | 2 つの DLL を、ASCII と UTF-16 で探した。 ただし `onnxruntime.dll` には、ビルドしたフォルダの絶対パスが約 960 か所入る (`## 決定` の `### パスの埋め込み`) |

確かめていないこと。

- Windows 10 の仮想マシンでの、蒸留版と本家版の WARP での推論と、開発用の PC との出力の比較
- GPU が 2 枚ある PC、AMD と Intel の GPU (使うメモリも測っていない)
- 実行中の GPU の失敗 (メモリ不足、デバイスの喪失)

### 確認 4 の実行

ユーザーの GPU のない仮想マシン 2 台で、2026-12-30 に確かめた。 どちらも、Visual C++ のランタイムのファイルとレジストリの登録がないことを、スクリプトで確かめてから実行した。 配る 2 つの DLL の組と、10 秒の切り抜きを使った。 「小さなモデル」は、入出力の形が蒸留版と同じで、重みが乱数のモデルである。

#### Windows 11

Windows 11 Pro build 26300、メモリ約 4 GB。 次のすべてが終了コード 0 だった。

| 実行 | 時間 |
| --- | --- |
| 蒸留版の CPU の推論 | 32 秒 |
| 小さなモデルの CPU の推論 | 1 秒 |
| 小さなモデルの WARP の推論 | 20 秒 |
| 蒸留版の WARP での読み込み | 2 秒 |
| 蒸留版の WARP での推論 | 1,662 秒 |
| 本家版の WARP での推論 | 1,310 秒 |

- WARP の 4 つでは、配る `dxcompiler.dll` が読み込まれた。
- 出力の差は次のとおりである。
  - 小さなモデルの CPU と WARP (仮想マシンの中): 125.65 dB
  - 仮想マシンと開発用の PC: 蒸留版の CPU どうし 71.13 dB、蒸留版の WARP と RTX 45.86 dB、本家版の WARP と RTX 129.48 dB

#### Windows 10

Windows 10 Pro build 19045.6456、メモリ約 8 GB。 合否は、次の 4 つで決めた。 `onnxruntime.dll` は実際のモデルの推論で、`dxcompiler.dll` はシェーダーのコンパイルと推論で確かめられるためである。 4 つとも終了コード 0 だった。

| 実行 | 時間 | 配る `dxcompiler.dll` の読み込み |
| --- | --- | --- |
| 蒸留版の CPU の推論 | 25 秒 | なし |
| 小さなモデルの CPU の推論 | 1 秒 | なし |
| 小さなモデルの WARP の推論 | 18 秒 | あり |
| 蒸留版の WARP での読み込み | 3 秒 | あり |

- 推論の 3 つは、出力のファイルが期待どおりの大きさ (Windows 11 と同じ 3,528,068 バイト) だった。
- 続けて蒸留版を Basic Render Driver で推論したが、ユーザーによると数時間で終わらず、中断した。 原因は確かめていない。 合否には使わない。 本家版の推論は行っていない。
- この値は、ユーザーが貼った画面の表示から書き写したものである。 ログのファイルと WAV は手元に戻っていないので、開発用の PC との音の比較はしていない。

### 終了で止まった 1 回

npm の DLL で、本家版の GPU の実行のうち 1 回だけ、出力を書いた後に `onnxruntime.dll` の終了の処理で止まり、プロセスが残った。 その後の繰り返しでは再現せず、原因は分からない。

- npm の DLL: 64 回 (本家版 52 回、蒸留版 12 回)。 止まったときと同じ指定の実行を含む。 回ごとの指定と入力の長さは記録していない。
- 自前のビルド: 40 回 (両モデル 20 回ずつ)。 5 秒の切り抜きを GPU で分離し、`--terminate-on-exit` を付けず、普通の終了の処理を通した。

### モデルのライセンス

2026-12-30 に配布元で確かめた。 設計のとおりで、3 つのファイルの大きさと SHA-256 も設計の値と一致した。 モデルの採用の ADR は f225 が書く。

| モデル | ライセンス |
| --- | --- |
| 蒸留版 `musetric/mel-band-roformer-duality-student-onnx` (版 `741b477b…`) | Apache-2.0 (モデルカード)。 元の重み `musetric/mel-band-roformer-duality-student` と、教師の `Aname-Tommy/Mel-Band-Roformer_Duality` も Apache-2.0 |
| 本家版 `audiojs/mel-roformer` (版 `c1aba02c…`) | MIT (`LICENSE` は Kimberley Jensen の著作権の表示)。 元の `KimberleyJSN/melbandroformer` も MIT。 学習の音源は、リポジトリに書かれていないとモデルカードにある |

## 配る DLL の再配布

ソースを調べて分かった、下の表への補足と、DLL の配り方の決定は [ADR 0064](0064-separator-package.md) にある。

配布 ZIP に入れて配るのは `onnxruntime.dll` と `dxcompiler.dll` の 2 つである。 確認した日は、すべて 2026-12-30 である。 区分は [技術スタック](../tech-stack.md) の `## ライセンス` の表による。

### onnxruntime.dll

- 本体: MIT (区分は「使ってよい」)。 出典は ONNX Runtime v1.31.1 の [LICENSE](https://github.com/microsoft/onnxruntime/blob/v1.31.1/LICENSE) と [ThirdPartyNotices.txt](https://github.com/microsoft/onnxruntime/blob/v1.31.1/ThirdPartyNotices.txt)。 条件は、著作権の表示と許諾文を配布物に載せることである。
- DLL に入る部品は、下の表のとおりである。 リンクするライブラリと、コンパイルで読んだヘッダーから調べた。 出典は、ビルドで取得した各部品の許諾文である。 版は ONNX Runtime v1.31.1 の `cmake/deps.txt` による。

| 部品 | 入り方 | ライセンス | 区分 |
| --- | --- | --- | --- |
| Dawn と Tint (v20260916.214021) | 静的リンク | BSD-3-Clause | 使ってよい |
| Abseil (20250814.0)、FlatBuffers (23.5.26)、ONNX (1.22.0) | 静的リンク | Apache-2.0 | 使ってよい |
| protobuf-lite (33.6)、RE2 (2024-07-02) | 静的リンク | BSD-3-Clause | 使ってよい |
| utf8_range (protobuf に同梱) | 静的リンク | MIT | 使ってよい |
| cpuinfo (`66ee79c…`) | 静的リンク | BSD-2-Clause | 使ってよい |
| GSL (4.2.1)、SafeInt (3.0.28)、nlohmann/json (3.11.3)、WIL (1.0.250325.1)、RenderDoc の API のヘッダー (Dawn に同梱) | ヘッダー | MIT | 使ってよい |
| Boost.Mp11 (1.82.0) | ヘッダー | BSL-1.0 | 表の例になく、個別に判断 |
| Eigen (`1d8b82b…`) | ヘッダー | MPL-2.0 | 個別に判断 |
| Microsoft の C と C++ のランタイム、ほかの静的ライブラリ (`delayimp.lib`、`dxguid.lib` など) | 静的リンク | Microsoft の条件 | MIT の対象外の例外 |

- BSL-1.0 は、機械が読むオブジェクトコードだけを配るときは、表示を求めない。 ライセンスの一覧には載せる。
- Eigen (MPL-2.0):
  - ONNX Runtime のビルドは `EIGEN_MPL2_ONLY` を指定する。
  - ONNX Runtime のパッチ (`cmake/patches/eigen/s390x-build.patch`) が、DLL に入る `Eigen/src/Core/RandomImpl.h` を変えている。
  - 義務は、ソースの入手先を知らせることで果たす。 配布物のライセンスの一覧に、Eigen の版のソースの URL ([eigen-mirror/eigen](https://github.com/eigen-mirror/eigen) の上の commit)、ONNX Runtime v1.31.1 の上のパッチ、MPL-2.0 の全文を載せる。 自分で Eigen を変えるときは、変えたファイルを MPL-2.0 で公開し、この ADR を直す。
- Microsoft のランタイム:
  - [ADR 0052](0052-release-distribution.md) の条件と同じ扱いとする。 ADR 0052 が確かめたのは C ランタイムで、C++ の標準ライブラリとほかの静的ライブラリの名指しは確かめていない。
  - ADR 0052 のとおり、手元の Build Tools のライセンスには `Distributable Code` の節がない。 今回の DLL は Build Tools で作った確認用で、配らない。

### dxcompiler.dll

- 出典は NuGet の [Microsoft.Direct3D.DXC 1.8.2502.8](https://www.nuget.org/packages/Microsoft.Direct3D.DXC/1.8.2502.8) の中の文書である。
  - `ReleaseNotes.md` の表は、`d3d12shader.h` を除くすべてのファイルに `LICENSE-LLVM.txt` (University of Illinois/NCSA) が当たるとする。
  - `distributable_files.txt` に `dxcompiler.dll` がある。
  - `.nuspec` は `<license type="file">LICENSE-LLVM.txt</license>` と宣言している。
- NCSA は表の例にないので、「個別に判断」とする。 条件は、著作権の表示、条件の一覧、免責の文を配布物に載せることと、作者の名前を宣伝に使わないことである。
- DXC のリポジトリの `LICENSE.TXT` にある LLVM の第三者の部分の表示と、`ThirdPartyNotices.txt` も載せる。
- DLL には SPIR-V のコードの生成が入っている。 SPIRV-Tools ([Apache-2.0](https://github.com/KhronosGroup/SPIRV-Tools/blob/4d2f0b40bfe290dea6c6904dafdf7fd8328ba346/LICENSE)) と SPIRV-Headers ([Khronos の MIT 形式](https://github.com/KhronosGroup/SPIRV-Headers/blob/3f17b2af6784bfa2c5aa5dbb8e0e74a607dd8b3b/LICENSE)) の許諾文も載せる。 リンクは DXC v1.8.2502 が固定する commit である。 パッケージの文書には、この 2 つの記載がない。
- DirectX-Headers ([MIT](https://github.com/microsoft/DirectX-Headers/blob/980971e835876dc0cde415e8f9bc646e64667bf7/LICENSE)。 DXC v1.8.2502 が固定する commit) の許諾文も載せる。 DXC の `CMakeLists.txt` が include に足すので DLL に入っている可能性が高いが、ビルドの記録では確かめていない。
- 残る不確かさ:
  - 同じパッケージに Microsoft の条件 (`LICENSE-MS.txt`) も入っていて、どのファイルに当たるか書かれていない。
  - `LICENSE-MS.txt` には情報の収集の条項もある。 `dxcompiler.dll` の読み込みの表に、通信用の DLL はない。
  - 当たるとしても、`distributable_files.txt` のファイルは配布できる。 ただし、主要な機能を加えること、配る人と使う人に同じ程度に守る条件への同意を求めること、Microsoft を請求から守り補償すること、Microsoft の商標で公認と思わせないこと、などの条件がある。
  - このため、C ランタイムと同じ形の例外 (ライセンスの一覧に条件を書く) で受ける。 同意のボタンと使う人への補償は、ADR 0052 と同じく扱う。
  - Microsoft の条件が当たる場合は、公開する人が Microsoft を請求から守り補償する義務を負う。 これを踏まえて `dxcompiler.dll` を配布物に入れることを、ユーザーが 2026-12-30 に了承した。

## 決定

- ボーカル分離は、ort 2.0.0-rc.15 と ONNX Runtime 1.31.1 の WebGPU (Dawn の D3D12) で動かす。 WebGPU を選ぶので、GPU の会社ごとの部品を配らずに済む。
- CPU で動かすときも、同じ DLL を使う。

### DirectML を選ばない理由

- 試用 (2026-12-28〜29) で、蒸留版が CPU より遅かった (モデルが opset 23 で、GPU がほぼ使われない)。
- DirectML は保守だけの段階にある。

### f224 と f248 が守ること

#### DLL の入手元とビルド (f224、f248)

- 配る DLL は 2 つで、同じフォルダに置く。 `dxcompiler.dll` は `onnxruntime.dll` の隣にないと失敗する。
  - `onnxruntime.dll`: 自前のビルド。 確認に使ったものは 29,383,680 バイトである。 作り直すとハッシュは変わりうるので、配る DLL のハッシュは f248 が決める。
  - `dxcompiler.dll`: `Microsoft.Direct3D.DXC` 1.8.2502.8 の `build/native/bin/x64`。 17,986,592 バイト、SHA-256 は `f79943b02f73b621421b58a569fd6ee120d0023fb6bfa23844ecad6b00d6a295`、Microsoft の署名がある。
- `dxil.dll` と `d3dcompiler_47.dll` は配らない。 どちらも隣に置かずに動いた。
- 配る `onnxruntime.dll` は、ADR 0052 で条項を確かめた Visual Studio (GitHub の上の Enterprise) で作る。 Build Tools で作ったものを配るときは、条項を改めて確かめる。
- どこでビルドして置くかは、f224 と f248 で決める。
- この ADR の値は、手元の 1 回のビルドのものである。 配る DLL を別の環境で初めて作るときも、読み込みの表、パス、静的に入る部品を調べ直す。
- ビルドは、確認では MSVC 14.44 (Build Tools 2022) の開発用の環境で、CMake 3.31 と Ninja を使い、次の指定で行った。

```text
python tools\ci_build\build.py --build_dir <ビルドのフォルダ> --config Release --update --build
  --build_shared_lib --use_webgpu --enable_msvc_static_runtime --no_telemetry
  --skip_tests --skip_submodule_sync --compile_no_warning_as_error
  --target onnxruntime --cmake_generator Ninja --parallel 8
  --cmake_extra_defines onnxruntime_BUILD_UNIT_TESTS=OFF
```

- DXC はビルドしない (ビルドには Visual Studio の ATL が要り、時間も大きく増える)。 そのために 2 か所を変える。 Dawn は `dxcompiler.dll` を実行時に名前で読み込むので、リンクは要らない。
  1. ONNX Runtime の `cmake/onnxruntime_providers_webgpu.cmake`: `dxcompiler` への依存の追加と DLL の写しをする `if (WIN32 AND onnxruntime_ENABLE_DAWN_BACKEND_D3D12 AND NOT onnxruntime_DAWN_PREBUILT_DIR)` の条件を、`if (FALSE)` にする。
  2. Dawn の `src/dawn/native/CMakeLists.txt` (CMake の構成で `<ビルドのフォルダ>/Release/_deps/dawn-src` に取得される): `target_link_libraries(dawn_native PRIVATE dxcompiler)` を囲む `if` の条件 (コメント `Linking with dxcompiler after bundling` の下) を、`if (FALSE)` にする。

#### 配布物の検査 (f248)

- `dxcompiler.dll` だけは、UCRT (`api-ms-win-crt-*`) の読み込みを許す。 Windows 10 から OS の一部だからである。 `utattemix.exe`、`vox-separator.exe`、`onnxruntime.dll` では、今までどおり許さない。 これは、C ランタイムの DLL を足さないとする ADR 0052 の「[許す DLL の足し方](0052-release-distribution.md#許す-dll-の足し方)」の例外で、f248 の ADR で改める。
- 2 つの DLL は、`scripts/check-package.ps1` の許す一覧にない DLL を多く読み込む。 ADR 0052 の上の足し方に従い、1 つずつ出典と最初の版を確かめる。 今回のビルドでは次のとおりである (通常と遅延の読み込みの表)。
  - `onnxruntime.dll`: 40 個。 `api-ms-win-core-*` が 38 個 (`api-ms-win-core-kernel32-legacy-l1-1-6.dll`、`api-ms-win-core-path-l1-1-0.dll` など) と、`api-ms-win-eventing-provider-l1-1-0.dll`、`dbghelp.dll`。
  - `dxcompiler.dll`: 12 個。 `advapi32.dll` と、上の例外に当たる `api-ms-win-crt-*` の 11 個。
- ライセンスの一覧に、`## 配る DLL の再配布` の表示を載せる。

#### パスの埋め込み (f248)

- `onnxruntime.dll` には、アサーションの文などに、ビルドしたフォルダの絶対パスが入る。 ビルドする場所か `pathmap` の指定で、配布物の検査の 3 つの場所 (ユーザーのフォルダ、`CARGO_HOME`、リポジトリのルート。 [ADR 0052](0052-release-distribution.md)) にも、`<ドライブ>:\Users\` の形にも当たらないようにする。 検査はゆるめない。

#### セッションの設定 (f224)

- WebGPU の設定に、次の 3 つのキーを渡す (ort の `ep::WebGPU` の `with_arbitrary_config`)。

| キー | 値 |
| --- | --- |
| `adapterIndex` | 使う GPU の番号 |
| `dawnBackendType` | `D3D12` |
| `powerPreference` | `high-performance` |

- `adapterIndex` は、次の順で求める。
  1. `EnumAdapters1` の一覧から、使う GPU を選び、その LUID を覚える。
  2. `IDXGIFactory6::EnumAdapterByGpuPreference(HIGH_PERFORMANCE)` の順で、D3D12 のデバイスを作れるものだけを 0 から数え、LUID が一致する番号を使う。
- 番号は、推論するのと同じプロセスで求める。 Dawn が GPU を飛ばす条件はこれより厳しいので、番号がずれる余地は残る。 `IDXGIFactory6` がない古い Windows 10 は、確かめていない。
- ソフトウェアの旗だけでは、ソフトウェアの GPU を除けない。 確認 4 の仮想マシンでは、Microsoft Basic Render Driver (vendor `0x1414`、device `0x008c`、専用メモリ 0) が 3 つ列挙され、うち 2 つにはソフトウェアの旗が立っていなかった。 これを GPU と扱うと、10 秒の音の分離に約 28 分かかる (蒸留版)。 Windows 10 の仮想マシンでも同じで (3 つのうち旗が立っているのは 1 つだけ)、`HIGH_PERFORMANCE` の順では旗の立っていないものが先頭だった。 そこでは蒸留版の分離が数時間で終わらなかった。 [設計](../superpowers/specs/2026-12-28-vocal-separation-design.md)の専用メモリの下限で「使える GPU」からは外れるので、f224 は下限の判定を必ず通し、旗だけに頼らない。
- WebGPU の登録には `error_on_failure` を付ける。 ort の既定は、失敗すると黙って全ノードを CPU に替える。
- GPU で動かすときは、`session.disable_cpu_ep_fallback=1` も付ける。 CPU で動かすときに付けると失敗する。
- 環境は `with_telemetry(false)` で作る。
- 上の時間とメモリは、メモリのパターンを無効にし、CPU のアリーナを無効にして測った。
- DLL の不足は WebGPU のデバイスの失敗として現れるので、GPU の失敗と取り違えないように、始めに DLL があることを確かめる。

#### 終了のしかた (f224)

- `vox-separator` は、出力と `done` の行を flush した後に、自分を `TerminateProcess` で終える。 親も、`done` の後は時間を切って止める。 再現していない停止への備えで、これで防げることは実証していない。
