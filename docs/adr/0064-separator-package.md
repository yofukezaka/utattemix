# 0064: 配布物に vox-separator と DLL を入れる

- 日付: 2026-12-30
- 対象クレート: なし
- 状態: 採用

法的な助言ではない。 このプロジェクトの判断の記録である。

## 背景

ボーカルの分離は、別のプロセス `vox-separator.exe` が、`onnxruntime.dll` と `dxcompiler.dll` を使って行う ([ADR 0058](0058-onnxruntime-webgpu.md))。 この 3 つを配布する ZIP に入れる。 このため、ZIP の中身と許す DLL ([ADR 0052](0052-release-distribution.md))、ライセンスの一覧の集め方 ([ADR 0051](0051-license-notices.md)) の決定を変える。 Issue は #512 (f248)、仕様は [f248 の feature doc](../superpowers/specs/2026-12-30-f248-separator-package.md) である。 依存クレートは足さないので、対象クレートは「なし」とする。

## 確認した項目

この ADR の「依存」は、ZIP に入れる DLL 2 つと、それを作る・取り寄せる PowerShell のスクリプトとワークフローである。 6 項目は、これに当てはめて書く。

### Windows 対応状況と Rust との互換性

- DLL は Windows (x64) 向けで、`vox-separator` が実行時に読み込む (ADR 0058)。 ビルドにはリンクしないので、普段のビルド、テスト、CI は DLL を取りに行かない。
- スクリプトは PowerShell 7 で動く。
- 分離できる Windows は、Windows 11 と Windows 10 の 22H2 (10.0.19045) だけとする (下の `### 古い Windows 10`)。

### メンテナンス状況

- ONNX Runtime と DirectX Shader Compiler は Microsoft が保守している。
- スクリプトとワークフローはこのリポジトリで保守する。 `scripts/test-package-dlls.ps1` と `scripts/test-package.ps1` は手元で流し、CI では流さない。

### ライセンス

- 2 つの DLL の区分と条件は、ADR 0058 の `## 配る DLL の再配布` と、下の `### ADR 0058 の部品の表への補足` と `### 表の例にない許諾と、MPL-2.0 のファイル` による。

### 処理速度と音質

- 配り方を決めるだけで、音の計算は変えない。
- ADR 0058 の数値の差と時間は、手元で作った `onnxruntime.dll` の値である。 配る DLL (GitHub の上で作るもの) では、同じ比べ方では測っていない。 配る DLL で分けた時間と、元の音との差は、下の `### 実機での確認の結果` に書く。
- ZIP は大きくなる。 公開した DLL を入れて手元で作った ZIP は約 29.9 MB、公開した 0.1.0 の ZIP は約 9.4 MB である。 差には 0.1.0 の後のアプリの変更も含まれる。 設計の見込みは約 17 MB の増加だった。

### 既存ライブラリとの競合

- クレートも外部のアクションも足さない (ワークフローが使うのは `actions/checkout` と `actions/upload-artifact` だけである)。
- DLL は `vox-separator.exe` が隣から絶対パスで読み込み、アプリ本体 (`utattemix.exe`) は読み込まない ([ADR 0061](0061-separator-windows.md))。

### 未成熟・実験的な場合のリスクと撤退方法

- GitHub の `windows-2022` の画像がなくなるか、入る道具の版が変わると、`onnxruntime.dll` を作り直せなくなることがある。 そのときは、使う画像と Visual Studio の条項を確かめ直す。
- 入手元の URL が使えなくなると、取り寄せが失敗し、ZIP は作れない。 違う中身に替わると、SHA-256 の違いで失敗する。
- 撤退は、ZIP と検査の一覧から 3 つを外すことである。 分離は使えなくなる。

## 決定

### ZIP の中身

ADR 0052 の `#### 中身` の 4 つに、3 つを足して 7 つにする。 足す 3 つは、`utattemix.exe` と同じフォルダに置く。

| ZIP の中の名前 | 元 |
| --- | --- |
| `utattemix.exe` | ADR 0052 のとおり |
| `vox-separator.exe` | `utattemix.exe` と同じ 1 回の `cargo build` (`-p vox-app -p vox-separator`) の結果 |
| `onnxruntime.dll` | `packaging/separator-dlls.json` の入手元 |
| `dxcompiler.dll` | 同上 |
| `はじめにお読みください.txt` | ADR 0052 のとおり |
| `LICENSE.txt` | ADR 0052 のとおり |
| `THIRD-PARTY-NOTICES.txt` | ADR 0052 のとおり |

- モデル、`dxil.dll`、`d3dcompiler_47.dll` は入れない。
- 静的リンクの指定 (`.cargo/config.toml`) とパスの置き換え (`--remap-path-prefix`) は、`vox-separator.exe` にも当たる。
- 最初に読む説明には、ほかのファイルを消したり動かしたりしないことと、Microsoft の部分が実行ファイル以外にもあることを書く。

### DLL の版と SHA-256 の置き場所、取り寄せ

- 名前、版、入手元の URL、ZIP の中の場所 (入手元が ZIP のとき)、SHA-256 は、`packaging/separator-dlls.json` の 1 か所に書く。
- `scripts/get-package-dlls.ps1` が `target/package-dlls/<SHA-256>/<名前>` (git の対象外) に取り寄せる。 使う前に毎回 SHA-256 を確かめ、合えば取り直さない。 途中で切れたものや違う中身は、正しい名前で残さない。
- `scripts/build-package.ps1` がこれを呼ぶ。 DLL はビルドの前に読んで SHA-256 を確かめ、そのとき読んだものを ZIP に入れる。 手元と GitHub で同じで、`release.yml` は変えない。

### onnxruntime.dll の作り方

- `packaging/onnxruntime/build.ps1` で、ADR 0058 の版と指定でソースから作る。 DXC をビルドしない 2 か所の変更も、このスクリプトが当てる。 判断は [記録](../thoughts/2026-12-30-onnxruntime-build-script.md)。
- 配る DLL は、手で起動するワークフロー `.github/workflows/build-onnxruntime.yml` で作る (最初の版の作り方は、下の `#### GitHub の上の全体のビルドの結果`)。 `windows-2022` の Visual Studio Enterprise 2022 を使い、書き込みの権限は求めない。 手元の Build Tools で作ったものは配らない (ADR 0052、ADR 0058)。
- 道具は版を固定する (CMake 3.31.10、Ninja 1.13.2 など)。 `patch.exe` は Git for Windows のものに固定する。 GitHub の環境では Strawberry Perl の `patch.exe` が選ばれ、ONNX のパッチが当たらずに失敗したためである。
- 次のどれかがあると失敗する。 Visual C++ のランタイム、UCRT、通信の DLL (`winhttp.dll`、`wininet.dll`) の読み込み。 DLL の中の、`<ドライブ>:\Users\` の形や、ADR 0052 の 3 つのフォルダの場所。
- 成果物は、起動のときに指定したときだけ残す。 公開リポジトリの成果物は外から取れるので、ユーザーの了承を得てから指定する。

#### GitHub の上の全体のビルドの結果

配る DLL は、実行 52856208775 (2026-12-31) で作った。 ワークフローが main に入る前だったので、使い捨てのブランチに `push` のきっかけと、成果物を残す条件を足して流した。 ビルドの入力 (`packaging/onnxruntime`、`scripts/package-paths.ps1`) は変えていない。 DLL を取った後、成果物と使い捨てのブランチは消した。

- 環境: `windows-2022` (Image Version 20261213.394.1)、Visual Studio Enterprise 2022 17.14.37930.15、MSVC 14.44.35207、Windows SDK 10.0.26100.0
- 道具: CMake 3.31.10、Ninja 1.13.2、patch 2.8.1 (Git for Windows)
- 時間: DLL を作る段に約 69 分 (ジョブの制限は 350 分)
- できた DLL: 29,346,816 バイト、SHA-256 `7e4ef8593f7b56f39203740c1b63493836afaeab380ca7066b2aea914ca448e7`。 公開した URL から取り直しても同じ値である
- 読み込みの DLL は、通常が 44 個、遅延が 1 個。 リンクの指定にある `.lib` は 164 個。 どちらも、名前まで手元の確認用の DLL と同じ
- フォルダの場所と、読み込んではいけない DLL の検査は合格。 DLL の中には、個人の名前と `Users` の下の場所はなく、ビルドしたフォルダ `D:\ort` のほかに、パソコンの場所を示すものはない
- 開発用の PC (Visual C++ のランタイムがある) で、この DLL を ZIP の中身に置き換えて、10 秒の音で蒸留版の GPU と CPU、本家版の GPU が終了コード 0 で終わった

先に流した実行 52743583063 (2026-12-30。 成果物なし) の DLL は、大きさ、読み込みの DLL の名前、`.lib` の数が同じで、SHA-256 は `ed85fe1ff8d2fe6a0652c9aa42e771fc7133c3c237d6d65f5e6f2a4a4441592b` だった。 作り直すと値は変わる。

### onnxruntime.dll の置き場所

このリポジトリの Release の添付に置く。 公開することと、DLL に含まれる第三者のコードの許諾の扱いは、2026-12-31 にユーザーが了承した。 最初の版は、プレリリース [onnxruntime-1.31.1-1](https://github.com/yofukezaka/utattemix/releases/tag/onnxruntime-1.31.1-1) で、添付は `onnxruntime.dll` と `THIRD-PARTY-NOTICES.txt` である。 置き場所を書く文書はこの節だけにし、ほかの文書はここを指す。

- プレリリースにする。 「最新の版」にならない (置いた後も v0.1.0 が Latest のままである)。 タグが `v*` の形でないので、`release.yml` は動かない。
- タグは `onnxruntime-<版>-<番号>` とする。 作り直すときは、置いたものを差し替えず、終わりの番号を上げる。
- リリースの題と説明に「アプリではない」と書き、アプリの版のリリースと見分けられるようにする。
- 添付は `onnxruntime.dll` と、許諾文として `THIRD-PARTY-NOTICES.txt` とする。 DLL だけを置いても配布になるためである。
- 理由: サインインなしで URL から取れ、期限で消えず、SHA-256 を固定できる。 手元と GitHub で同じ取り寄せ方になる。
- 短所: リリースの一覧に、アプリでない項目が並ぶ。 一覧の上のほうに出て、アプリの新しい版と取り違えるおそれがある。 題と説明の「アプリではない」の表示は、これを和らげるためである。

比べた案は次のとおりで、どれも選ばなかった。

| 案 | 選ばない理由 |
| --- | --- |
| 公開のたびに毎回ビルドする | 公開に長い時間がかかる。 作るたびにハッシュが変わりうるので、SHA-256 を先に決められない |
| Git か Git LFS に入れる | 約 29 MB のバイナリが、作り直すたびに履歴か LFS の容量に積み重なる |
| ワークフローの成果物に置く | 期限で消える。 取るのにサインインが要る |
| GitHub Actions のキャッシュに置く | 消えることがある。 手元から同じ方法で取れない |
| DLL 専用の別の公開リポジトリの Release に置く | アプリの版との取り違えは避けられるが、管理するリポジトリが増える |

#### 次の版を置くときのコマンド

DLL は、[release.md](../release.md) の「分離の DLL を作り直す、版を上げる」の手順 1 から 4 で作って取り、手順 5 で許諾文の一覧を直してから置く (手順 6)。 公開の了承は、版ごとにユーザーから得る。 了承の後、次のコマンドで置く。 `<版>-<番号>` はタグの版と番号、`<フォルダ>` は DLL を取ったフォルダ、`<commit>` は ONNX Runtime の commit (`build.ps1` の `$ortCommit`)、`<実行の ID>` はその DLL を作った実行の ID である。

手順 5 で一覧を作り直して、新しい DLL の許諾文が入った、DLL を作り直す変更のブランチの作業ツリーのルートで実行する。 変更をマージする前の main の作業ツリーで実行すると、古い `THIRD-PARTY-NOTICES.txt` が付く。

`--target` は付けない。 ブランチは squash でマージされて消えるためである。 タグは実行した時点の main の先頭に付き、DLL を作ったコミットではない。 どこから作ったかは、リリースの説明に書く、実行の ID、ONNX Runtime の commit、`build.ps1` のパスで示す。

```powershell
gh release create onnxruntime-<版>-<番号> '<フォルダ>\onnxruntime.dll' THIRD-PARTY-NOTICES.txt --prerelease --latest=false --title 'onnxruntime.dll <版>-<番号> (アプリではありません)' --notes 'Utattemix の配布物に入れる onnxruntime.dll です。 アプリではありません。 アプリは、v で始まる版のリリースから取ってください。 許諾文は添付の THIRD-PARTY-NOTICES.txt にあります。 ONNX Runtime の commit <commit> から、このリポジトリの packaging/onnxruntime/build.ps1 を使い、GitHub Actions の実行 <実行の ID> で作りました。'
```

置いた後は、[release.md](../release.md) の同じ手順の 7 (`separator-dlls.json` の `url` と `sha256` を直し、ZIP を作って確かめる) を行う。 この ADR の版と SHA-256 の記述も直す。 マージの前に、[release.md](../release.md) の「GitHub で作る (手での実行)」で、配布物を作れることを確かめる。

### 配布物の検査と、許す DLL の足し方の例外

`scripts/check-package.ps1` は、ADR 0052 の確認を次のように広げる。

- 中身の一覧は、上の 7 つである。
- 黒い窓が出ない形かは、2 つの実行ファイルで確かめる。
- 読み込みの表は、2 つの実行ファイルと 2 つの DLL で確かめる。 4 つとも、`KERNEL32.dll` の読み込みを読み取れることも確かめる。
- フォルダの場所の検査はゆるめない。
- 許す DLL の一覧は、4 つに分ける。 どのファイルにも許すもの (実行ファイルが読み込むもの。 通信の DLL を除く)、`utattemix.exe` だけに許すもの (`winhttp.dll`)、`onnxruntime.dll` だけに許すもの (`dbghelp.dll` と API セット)、`dxcompiler.dll` だけに許すもの (`advapi32.dll` と、UCRT の `api-ms-win-crt-*`) である。
- `winhttp.dll` を `utattemix.exe` だけに許すのは、通信するのがモデルのダウンロード ([ADR 0062](0062-model-download-winhttp-sha2.md)) だけで、ADR 0058 が `onnxruntime.dll` の使用状況の収集の通信を認めていないためである。
- 同じ ZIP の DLL も、読み込みの表では許さない。 どのファイルも読み込んでいない。
- 判断は [記録](../thoughts/2026-12-30-package-check-dll-decisions.md)。

ADR 0052 の `#### 許す DLL の足し方` の例外は、次の 2 つである。

1. `dxcompiler.dll` の UCRT (`api-ms-win-crt-*`)。 Windows 10 から OS の一部である (ADR 0058)。 ほかの 3 つのファイルには許さない。 Visual C++ のランタイムは、どのファイルにも許さない。
2. `onnxruntime.dll` の、下の `### 古い Windows 10` の 4 つの API セット。 Windows 10 の最初の版にあるとは言えないが、分離を動かすのは Windows 10 の 22H2 と Windows 11 だけなので許す。

API セットの行には、文書に書かれた最初の版か、推定であることを書く。

### 古い Windows 10

分離できるのは、Windows 11 と、Windows 10 の 22H2 (10.0.19045) だけとする。 それ以外の Windows では、アプリが分離を始めず、ボタンを押せない表示にして理由を出す。 オリジナル音源の読み込みと再生はできる。 この判定と画面は #468 が作るもので、まだない (#512 では作らない)。

`onnxruntime.dll` が読み込む次の 4 つは、Windows 10 の最初の版 (1507、10.0.10240) にあると、Microsoft の文書から言えない。 ADR 0052 の「Windows 10 に最初から入っている DLL だけ」の例外になる。

| DLL | 文書に載る最初の版 |
| --- | --- |
| `api-ms-win-core-file-l1-2-2.dll` | 10.0.10586 (1511) |
| `api-ms-win-core-libraryloader-l1-2-1.dll` | 10.0.10586 (1511) |
| `api-ms-win-core-heap-l2-1-0.dll` | 10.0.14393 (1607) |
| `api-ms-win-core-kernel32-legacy-l1-1-6.dll` | 版の記載なし |

19045 より古い Windows では分離を動かさないので、この 4 つが 1507 にあると言えないことは影響しない。

- この 4 つはアプリ本体には許していないので、分離のほかの機能には影響しない。
- `onnxruntime.dll` を読み込めないときは、`vox-separator` が `runtime` (終了コード 7) で終わる作りである。 古い版で確かめてはいない。
- DLL の作り方を変えてこの 4 つの読み込みをなくす案は、試していない。

分離を確かめた Windows は、10.0.19045 の Windows 10 と Windows 11 だけである (ADR 0058)。

### 許諾文の集め方

ADR 0051 の `### 一覧の作り方` を次のように広げる。 `pwsh scripts/update-license-notices.ps1` で作り、`-Check` で古さを調べることと、ネットに取りに行かないことは変えない。

- クレートは、`cargo tree -p vox-app -p vox-separator` で決める。 名前と版が同じものは 1 つにまとめる。
- DLL の部品の文は、`licenses/dll-*.txt` に、部品ごとに `種類: DLL` の見出しで置く。 `含むもの:` の DLL の版が `packaging/separator-dlls.json` の版と違うと失敗し、JSON の DLL に文が 1 つもないときも失敗する。
- DLL の中の Microsoft の部分の文は、`licenses/ms-separator-dlls.txt` に置く。
- `onnxruntime.dll` に入る部品のソースの中の許諾文にも、ADR 0051 の `### ソースのファイルの中の許諾文` の基準を当てる。 `ThirdPartyNotices.txt` は、DLL に入るコードに当たる節だけを載せる。
- 調べ方、載せた文と載せなかった文は、[記録](../thoughts/2026-12-30-separator-dll-notices.md) にある。

### ADR 0058 の部品の表への補足

ADR 0058 の表は、部品の本体のライセンスを書いている。 ソースを調べると、次の部品には、表にないライセンスや第三者の表示があった。 ファイルと文の一覧は、上の記録にある。

| 部品 | 本体のほかにあるもの |
| --- | --- |
| RE2 | Lucent Technologies の許諾文 |
| Dawn | `"WebGPU native" developers` の BSD-3-Clause と、The Chromium Authors の表示 |
| nlohmann/json、Abseil | 第三者の著作権の表示 |
| ONNX Runtime | TensorFlow と Facebook の Apache-2.0 の表示、ほかの著作権者の表示、MPL-2.0 の 2 ファイル、`ThirdPartyNotices.txt` の節 (PyTorch と Caffe2、Caffe、scikit-learn、dlfcn-win32、Pillow) |
| Eigen | BSD-3-Clause、TensorFlow の Apache-2.0、下の独自の許諾文と Cephes、第三者の著作権の表示 |

### 表の例にない許諾と、MPL-2.0 のファイル

[技術スタック](../tech-stack.md) の `## ライセンス` の「個別に判断」に当たるものを、次のように決める。

次の文は、表の例にない独自の許諾文である。 本文を読み、表示を残せば利用、複製、変更 (か派生物の作成)、配布を認める文であることを確かめた。 MIT で配るアプリに入れられると判断し、条件の表示は一覧に文の全体を載せて満たす。 ADR 0051 の W3C-20150513 と SunPro の扱いに合わせる。

| 文 | 入っている所 |
| --- | --- |
| Lucent Technologies | RE2 |
| Xerox (SuperLU)、University of Florida (COLAMD)、Intel、Fabian Giesen | Eigen |
| HPND (Pillow) | ONNX Runtime の `ThirdPartyNotices.txt` の節 |

- **Cephes (Stephen L. Moshier)** は、上の文と違い、利用や配布の条件を定めた許諾文ではない。 作者の許可で Eigen に取り込まれ、Eigen の MPL-2.0 で受け取る。 一覧には、Eigen のソースの表示を残す。
- **ONNX Runtime 本体の MPL-2.0 の 2 ファイル** (`Barrier.h`、`EigenNonBlockingThreadPool.h`) を使う。 ADR 0058 が認めた MPL-2.0 は Eigen の分だけなので、ここで認める。 義務の果たし方は Eigen と同じで、ソースの入手先と MPL-2.0 の全文を一覧に載せる。 自分でこのファイルを変えるときは、変えたファイルを MPL-2.0 で公開し、この ADR を直す。
- **Eigen の `IncompleteLUT.h`** には、元になった SPARSKIT が GNU LGPL だという記述がある。 ファイルは MPL-2.0 で、原作者の Yousef Saad が MPL-2.0 への変更を許したと書かれていることを確かめた。 MPL-2.0 で受け取り、この記述の全体を一覧に載せる。

### vox-separator.exe の窓

`vox-separator.exe` はコンソールの形でビルドされていた。 黒い窓が出ないように、`utattemix.exe` と同じ `windows_subsystem` の指定を足した。 debug とテストのビルドは、今までどおりである。

リリースのものを PowerShell から動かすときは、出力をパイプでつなぐ。 つながないと、PowerShell は終わるのを待たない。

### 実機での確認の結果

- 2026-12-31 に、ユーザーが合格とした。
- 確かめた日は 2026-12-31。 ZIP は、`release.yml` の手での実行 52868242150 (コミット `3d203c52`) で作ったもので、SHA-256 は `c12f892465f9e5e9e44566629f9a19ffff7f9fb8e3528f7ef8cd60886a320ed9`。 この実行は全ジョブ合格だった (下書きを作るジョブは、手での実行なので飛ばされた)。 成果物は消した。
- 音は 10 秒。 ZIP は道具で新しいフォルダに展開した。 モデルは、3 つの環境ともアプリの画面でダウンロードできた。 分離は、展開した `vox-separator.exe` を直接動かした (アプリの画面から分離する機能は #468 が作る。 まだない)。

| 環境 | Visual C++ のランタイム | `probe` (終了コード 0) | 組 | 終了コード | かかった時間 |
| --- | --- | --- | --- | --- | --- |
| Windows 10 22H2 (19045.6466) の仮想マシン | ない | `adapter` は `null` | 蒸留版の CPU | 0 | 22 秒 |
| Windows 11 26H2 (26300.10251) の仮想マシン | ない | `adapter` は `null` | 蒸留版の CPU | 0 | 27 秒 |
| Windows 11 26H2 (26300.10253) の実際の PC (GPU あり) | ある | NVIDIA GeForce RTX 4070 Ti、専用メモリ 12,576,620,544 バイト | 蒸留版の GPU | 0 | 3 秒 |
| 同上 | ある | 同上 | 本家版の GPU | 0 | 3 秒 |

- 黒い窓は、3 つの環境とも、アプリの画面でも分離でも出なかった。 分離の窓は、`vox-separator.exe` を新しいプロセスとして起動して見た (終了コード 0)。
- どの出力も、元の音と「ボーカル + カラオケ」の差 (RMS) は約 -101 dBFS だった。 ユーザーは、壊れている WAV はとくになかったと言っている。

開発用の PC で、公開した `onnxruntime.dll` を使って 1 曲 (約 3 分半) を分けた結果は、次のとおり。 どれも終了コード 0 だった。

| 組 | かかった時間 | 元の曲と「ボーカル + カラオケ」の差 |
| --- | --- | --- |
| 蒸留版の GPU | 10 秒 | -97.5 dBFS |
| 本家版の GPU | 21 秒 | -94.2 dBFS |
| 蒸留版の CPU | 152 秒 | -97.7 dBFS |

蒸留版の GPU と CPU の出力の差は -67.2 dBFS だった。

## 確かめていないこと

- 蒸留版の GPU と本家版の GPU は、Visual C++ のランタイムのない環境では確かめていない。 仮想マシンでは、GPU の組を流していない。
- 配布物の実機での確認 ([release.md](../release.md) の 5) の表の、分離とモデルのダウンロードのほかの項目 (手に入れ方、警告、アイコンとプロパティ、音源の読み込みから書き出しまで、ウイルス対策ソフトの反応、新しい版への替え方、日本語の表示、モデルのウィンドウの注意の文と作者・ライセンスの表示)。
- 10.0.19045 より古い Windows 10 で `onnxruntime.dll` を読み込めるか (分離を動かさない対象なので、確かめる予定はない)。
- 対象の外の Windows で分離を始めない判定と画面 (#468 で作った。 偽の版で確かめ、実機では確かめていない)。
- AMD と Intel の GPU、GPU が 2 枚ある PC。
- `windows-2022` の画像では、道具の版を実行の記録で見ただけで、Visual Studio と Windows SDK の条項の文書を読み直してはいない ([ADR 0052](0052-release-distribution.md) の `#### 確かめた版`)。
- `dxcompiler.dll` はこちらでコンパイルしていないので、ソースの中の許諾文は調べていない。
- 由来を書かずに写されたコードは、ソースの記述から調べられない。
- `vox-separator.exe` の標準エラーがパイプで親に届くことには、自動のテストがない。 一時的に、標準エラーに 1 行書いて panic するように書き換えたリリースのビルドで、パイプに届くことは手で 1 回確かめた (書き換えは元に戻した)。 書き換えていない実行ファイルが標準エラーに書く経路 (GPU の列挙の失敗と panic) では確かめていない。
