# 0052: 配布の形と、Microsoft の C ランタイムの扱い

- 日付: 2026-12-22
- 対象クレート: なし
- 状態: 採用

法的な助言ではない。 条文と前例を読んだ、このプロジェクトの判断の記録である。 条件の出典と解釈の経緯は [docs/thoughts/2026-12-22-ms-c-runtime-notice.md](../thoughts/2026-12-22-ms-c-runtime-notice.md) にある。

## 背景

Phase 3 の完了 (初期リリース) で、実行ファイルを配る。 配る形と、実行ファイルに静的に入れる Microsoft の C ランタイムの扱いを決める。 依存クレートの追加ではないので、対象クレートは「なし」とする。 Issue は #283 (f153) である。 配布の形のうち、ZIP の中身と作り方は f155、GitHub の上での作り方は f156 が、それぞれ下の節に書き足す。

## 確認した項目

この ADR の「依存」は、`+crt-static` で実行ファイルに入る Microsoft の C ランタイムの静的ライブラリ (`libucrt.lib`、`libvcruntime.lib`、`libcmt.lib`) である。 6 項目は、これに当てはめて書く。

### Windows 対応状況と Rust との互換性

- ビルドは `x86_64-pc-windows-msvc` で、`.cargo/config.toml` の `rustflags = ["-C", "target-feature=+crt-static"]` の 1 か所で指定する。 リンクした実行ファイルは、Visual C++ のランタイムと `api-ms-win-crt-*` を読み込まない。 追加の部品を入れていない Windows でも起動できる (要件 4)。 環境変数 `RUSTFLAGS` を設定すると、`.cargo/config.toml` の `rustflags` より優先され、この指定が黙って外れる。 配るものを作るときは `RUSTFLAGS` を設定しない。
- 設計のときに、同じ指定を環境変数 `RUSTFLAGS` で全体に渡し、全クレートのテストを動かして、成功 4245、失敗 0、無視 23 だった。 リサンプラーのビット単位のハッシュも、期待値を変えずに通った。 設定ファイルに置いた形では、この feature の実装で、テスト用のプロファイルとリリースのプロファイルの両方で `cargo test --workspace` が失敗 0 で通り、期待値は変えていない (手元。 GitHub の CI の確認は PR で行う)。

### メンテナンス状況

- Microsoft が保守する。 Rust の `x86_64-pc-windows-msvc` の標準の選択肢で、C ランタイムの文書は静的に入れることを選択肢として説明している ([crt-library-features](https://learn.microsoft.com/en-us/cpp/c-runtime-library/crt-library-features))。 その文書は、デバッグ版だけを「Not redistributable」としている。

### ライセンス

次の `## 決定` の `### Microsoft の C ランタイム` に書く。 要点は、MIT の対象外だが、条件を満たして実行ファイルに入れて配れる、ということである。

### 処理速度と音質

- 動的リンクでも、起動のためのコード (`msvcrt.lib`) は静的に入る。 静的リンクで処理速度が下がるかは、測っていない。 下がる理由は見当たらない。
- `vox-dsp`・`vox-render`・`vox-analysis` は `sin` や `exp` などを使い、これらは C ランタイムの実装を通るとみられる (確かめていない)。 普段のビルド、テスト、CI にも同じ設定を効かせるのは、配るものとテストしたものを同じにして、テストしていない数学関数で音を作ることを避けるためである。

### 既存ライブラリとの競合

- 競合するクレートはない。 `cargo deny` は Rust のクレートのライセンスを見るので、この静的ライブラリの条件は検査に現れない。 このため、結論をこの ADR に書く。

### 未成熟・実験的な場合のリスクと撤退方法

- 撤退は、`.cargo/config.toml` の指定を外して動的リンクに戻すことである。 ただし、要件 4 (追加の部品が要らない) とは両立しない。 動的リンクでも、起動のための Microsoft のコードは実行ファイルに残るので、条件がなくなるとは言えない。
- 専門家から、同意のボタンが要る、または静的に入れて配れないと言われたときは、公開を止めて設計ステージに戻す。

## 決定

### 配布の形

- 配るのは、Windows (x64) 向けの ZIP だけとする。 ZIP に実行ファイルと文書を入れ、展開すれば使える形にする。 MSI インストーラーは、後で決める。
- ZIP は GitHub の上で作り、人が確認してから公開する。 自動では公開しない。 作り方は f156 が、ZIP の中身は f155 が、下の節に書く。
- コード署名は付けない。
- Microsoft の C ランタイムは、実行ファイルに静的に入れる (`crt-static`)。
- [ADR 0001](0001-gui-eframe-egui.md)・[ADR 0003](0003-decoder-symphonia.md)・[ADR 0010](0010-engine-realtime.md) の、インストーラー (MSI) とポータブル ZIP で配布するという記述は、当時の記録として直さない。 配布の形は、この ADR で改める。 ZIP だけで配り、MSI は後で決める。 ADR 0001 のフォント、ADR 0003 の symphonia (MPL-2.0)、ADR 0010 の assert_no_alloc (BSD-1-Clause) の義務の果たし方は、配布物をインストーラーと ZIP から ZIP だけに読み替えて変わらない。

### Microsoft の C ランタイム

`+crt-static` が実行ファイルに入れる UCRT の静的ライブラリ (`libucrt.lib`) は、Windows SDK の Distributable Code である。 ほかの静的ライブラリ (`libvcruntime.lib`、`libcmt.lib`) は、Visual C++ 側にある。 実行ファイルに入れて配るときの条件は、次のとおり。

#### 条件と出典

確かめた日は 2026-12-22 である。

| 出典 | 配布する人への条件 |
| --- | --- |
| Windows SDK 10.0.26100.0 の `sdk_license.rtf` の `Distributable Code` (`libucrt.lib`) | 主要な機能を加える。 `.lib` はリンクした結果だけを配る。 配る人と使う人に、同じ程度に守る条件への同意を求める。 自分の著作権の表示をプログラムに出す。 Microsoft を請求から守り、補償する |
| Visual Studio 2022 の Community (`Distributable Code` の節の `Distribution Requirements`) | 主要な機能を加える。 同意を求める。 著作権の表示と補償の条件はない |
| Visual Studio 2022 の Enterprise / Professional、Visual Studio 2026 の Community と Enterprise / Professional (同じ節) | 上に、補償が加わる (請求が Distributable Code だけによる場合を除く) |

- 禁止されること: Microsoft の表示を変える、商標を名前に使う・公認と思わせる、Windows 以外で動かすために配る、悪意のある・人をだます・違法なプログラムに入れる (SDK)。 ソースの公開や改変の許可を条件とするライセンスの対象にする (SDK と Visual Studio)
- [Windows SDK の配布できるものの一覧](https://learn.microsoft.com/en-us/legal/windows-sdk/redist) は、`Lib\<版>\ucrt\x64` の `.lib` を挙げている。 `libucrt.lib` と `ucrt.lib` は、どちらもこのフォルダにある
- Visual Studio の配布できるものの一覧 ([2022](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution)) に、`libcmt.lib` と `libvcruntime.lib` の名前はない
- 動的リンクでも、起動のためのコード (`msvcrt.lib`) は必ず静的に入る ([crt-library-features](https://learn.microsoft.com/en-us/cpp/c-runtime-library/crt-library-features))

条項の本文は、次のライセンス文書から読んだ。

- Windows SDK: 手元の `C:\Program Files (x86)\Windows Kits\10\Licenses\10.0.26100.0\sdk_license.rtf`
- Visual Studio 2022 Community: [license-terms/vs2022-ga-community](https://visualstudio.microsoft.com/license-terms/vs2022-ga-community/) の文書 (`Visual-Studio-2022-Community-License-EN-3-1.docx`)
- Visual Studio 2022 Enterprise / Professional: [license-terms/vs2022-ga-proenterprise](https://visualstudio.microsoft.com/license-terms/vs2022-ga-proenterprise/) の文書 (`Visual-Studio-2022-Enterprise-Professional-License-EN-2-1.docx`)
- Visual Studio 2026 Community: [license-terms/vs2026-ga-community](https://visualstudio.microsoft.com/license-terms/vs2026-ga-community/) の文書 (`Visual_Studio_2026-License-Community_ENU-2-1.docx`。 Last Updated: October 1, 2025)
- Visual Studio 2026 Enterprise / Professional: [license-terms/vs2026-ga-pro-enterprise](https://visualstudio.microsoft.com/license-terms/vs2026-ga-pro-enterprise/) の文書 (`Visual_Studio_2026-License-Enterprise_Professional_ENU-2-1.docx`。 Last Updated: October 1, 2025)

#### 確かめた版

| 場所 | Visual Studio | Windows SDK | 確かめ方 |
| --- | --- | --- | --- |
| 開発用の手元 (Windows 11) | Visual Studio Build Tools 2022 (17.14.47)。 MSVC は 14.44.35207 | 10.0.26100.0 | `vswhere` と、`C:\Program Files (x86)\Windows Kits\10\Licenses\` と `Lib\` の下 |
| GitHub の `windows-latest` (公開の一覧では Windows Server 2025 with Visual Studio 2026、Image Version 20261213.340.1) | Visual Studio Enterprise 2026 (18.13.12503.80) | 10.0.26100.0 (Windows Software Development Kit 10.1.26100.9457) | [actions/runner-images の README](https://github.com/actions/runner-images/blob/main/README.md) の対応表と、[Windows2025-VS2026-Readme.md](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-VS2026-Readme.md) |
| GitHub の `windows-2025` の、Visual Studio 2022 の画像 (同じ日付 20261213 に公開。 Image Version 20261213.363.1) | Visual Studio Enterprise 2022 (17.14.37930.15) | 10.0.26100.0 (Windows Software Development Kit 10.1.26100.9457) | [Windows2025-Readme.md](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md) |
| GitHub の `windows-2022` (Image Version 20261213.394.1)。 `onnxruntime.dll` を作るのに使う ([ADR 0064](0064-separator-package.md)) | Visual Studio Enterprise 2022 (17.14.37930.15)。 MSVC は 14.44.35207 | 10.0.26100.0 | 2026-12-30 の実行の記録 (`Set up job` と、道具の版を出す段)。 版を見ただけで、この画像について条項の文書は読み直していない |

- `-latest` の移行は段階的に行われる (runner-images の README の `Label scheme`)。 2026-12-22 には、README の対応表が `windows-latest` を Visual Studio 2026 の画像に結び付けているが、Visual Studio 2022 の画像も同じ日付で更新されている。 実際にどちらで動いたかは、CI の `Set up job` の `Image:` と `Version:` の行で見分ける。 どちらも Enterprise で、Windows SDK は 10.0.26100.0 である。 Visual Studio の条項は Enterprise の 2022 と 2026 の両方を確かめたので、どちらで作られても、下の条件は変わらない
- 手元の Visual Studio Build Tools 2022 のライセンス (Microsoft Visual Studio 2022 Remote Debugger, IntelliTrace Collector, other Debuggers, Agents and Build Tools。 [license-terms/vs2022-ga-diagnosticbuildtools](https://visualstudio.microsoft.com/license-terms/vs2022-ga-diagnosticbuildtools/) の文書 `Visual-Studio-2022-Diagnostic-Build-Tools-Agent-License_Update-March-2024_EN-2-1.docx`) には、`Distributable Code` の節がない。 Windows の部品は、別の合意と、インストール先の `Licenses` フォルダの条件に従う、とある。 このため、この ADR は、配る ZIP を GitHub の上 (Visual Studio Enterprise) で作ることを前提にする。 手元の Build Tools で作った実行ファイルを配るときは、条項を改めて確かめる

#### 条件の満たし方

- 守る条件と、Microsoft の C ランタイムが MIT の対象外であることは、ライセンスの一覧 (f151) に載せ、ZIP にも入れる (f155)。 このほかは「Microsoft の定める条件に従います」の文で受ける
- 自分の著作権の表示は、実行ファイルのプロパティ (f154)、ライセンス表記の画面 (f151)、ZIP の `LICENSE.txt` (f155) で示す。 名義は `LICENSE.md` と同じにする
- 主要な機能を加える条件は、このアプリが音声編集のアプリであり、C ランタイムはその実行に使うだけであることで満たす
- `.lib` は、リンクした結果の実行ファイルだけを配る。 ライブラリのファイルそのものは配らない
- 最初に読む説明 (f155) では、別の条件の部分があることを知らせる

#### 同意のボタンと、使う人への補償

- 起動のときに、同意のボタンや画面は付けない。 「同意を求める」条件は、ライセンスの一覧と ZIP の文書に条件を書き、使い始めることで足りるとする。 [Python の Windows 版](https://raw.githubusercontent.com/python/cpython/main/PC/crtlicense.txt)、[NVDA](https://github.com/nvaccess/nvda/blob/master/copying.txt)、[Bridge](https://github.com/ComplyEaze/bridge/blob/main/NOTICE) が近い書き方をしている。 ボタンを出す前例は見つからなかった
- 使う人に、Microsoft への補償は求めない。 使う人に向けては、MIT ライセンスにすでにある免責を、最初に読む説明に日本語でも書く。 Microsoft が作成・公認・サポートをしていないことは、ライセンスの一覧に書く

#### 公開する人が負う補償

- Microsoft への補償 (Windows SDK、Visual Studio 2022 の Enterprise / Professional、Visual Studio 2026 の条項にある。 Visual Studio 2022 の Community にはない) は、公開する人と Microsoft の間の約束である。 使う人に向けた免責を書いても消えない。 補償を免れると書いている例は、読んだ範囲で見つからなかった
- 公開する人が補償を負うことを、ユーザーが了承した。 この ADR に書く。 使う人には求めない

#### ソースの公開を条件とするライセンスの禁止に当たらない理由

- 条文が禁じるのは、Distributable Code (Microsoft のコード) のソースが、ソースの公開や改変の許可を条件とするライセンスの対象になることである。 このアプリは Microsoft のソースコードを配らない
- アプリは MIT で、`+crt-static` で入れる C ランタイムの静的ライブラリは、リンクした結果として入るだけである。 symphonia (MPL-2.0) の条件はファイル単位で、C ランタイムには及ばない ([ADR 0003](0003-decoder-symphonia.md))

#### 残る不確かさ

- 「同意を求める」条件が、文書だけで足りるかは、条文に明記がない。 ボタンを付けないのは、前例と、使う人の手順を増やさないことによる判断である
- `libcmt.lib` と `libvcruntime.lib` は、Visual Studio の配布できるものの一覧に名指しされていない。 Visual Studio の条項が配布を許すのは一覧にあるコードで、これらの名前はない。 C ランタイムの文書は、静的に入れることを選択肢として説明し、デバッグ版だけを再配布できないとしている。 一覧に名指しされていないことは、不確かさとして残る
- 手元の Build Tools のライセンスに `Distributable Code` の節がないことは、上の「確かめた版」に書いた

#### 見直すきっかけ

- Visual Studio か Windows SDK の条項が変わったとき
- ビルドに使う Visual Studio の製品か年の版 (例: 2022 から 2026)、または Windows SDK の版が変わったとき。 GitHub の実行環境は、リポジトリを変えなくても変わりうるので、公開の手順書 (f157) の試しの ZIP の確認で、ビルドに使われた版をこの ADR の表と比べる。 条件が増えていれば、設計ステージに戻る

#### 法的な助言ではない

- この節は、条文を読んだ上での、このプロジェクトの判断の記録である。 法的な助言ではない。 間違いが見つかったときは、この ADR と、ライセンスの一覧の文を見直す。

### ZIP の中身 (f155)

Issue は #285 である。 `scripts/build-package.ps1` が `dist/` に ZIP と照合用の値を作り、`scripts/check-package.ps1 <ZIP のパス>` が、配ってよい中身かを確かめる。 どちらも PowerShell 7 で、依存と外部の道具は足さない。

#### 中身

2026-12-30: `vox-separator.exe` と DLL 2 つを足し、中身は 7 つになった。 許す DLL の一覧と足し方の例外も含め、[ADR 0064](0064-separator-package.md) で改めた。

- ZIP の名前は `utattemix-<版>-windows-x64.zip` とする。 版は vox-app の版である。 中には、ZIP と同じ名前 (`.zip` を除く) のフォルダを 1 つだけ置き、次の 4 つだけを入れる。

| ZIP の中の名前 | 元 |
| --- | --- |
| `utattemix.exe` | `cargo build --release -p vox-app --locked --target x86_64-pc-windows-msvc` の結果 |
| `はじめにお読みください.txt` | `packaging/readme.txt` (`{{VERSION}}` を版に置き換える) |
| `LICENSE.txt` | `LICENSE.md` |
| `THIRD-PARTY-NOTICES.txt` | リポジトリの直下の同じ名前の文書 |

- 文書は BOM 付きの UTF-8 と CRLF にする。 元の文書がないか、空 (空白だけの場合を含む) のときは、ビルドせずに失敗する。
- 照合用の値は `<ZIP の名前>.sha256` に書く。 `<小文字の 16 進 64 桁>  <ZIP の名前>` の 1 行で、BOM なし、行末は LF とする。

#### パスの置き換え

- ビルドに使ったパソコンのユーザーの名前とフォルダの場所を実行ファイルに入れないために、`--remap-path-prefix` で、ユーザーのフォルダを `user`、`CARGO_HOME` を `cargo`、リポジトリのルートを `utattemix` に置き換える。
- `cargo build` の `--config` で `target.x86_64-pc-windows-msvc.rustflags` に渡す。 `.cargo/config.toml` の配列とつながるので、静的リンクの指定は残る。 `RUSTFLAGS` か `CARGO_ENCODED_RUSTFLAGS` があるときは、この指定が使われないので、ビルドせずに失敗する。
- 複数当たると後のものが効くので、広い場所から順に、`\` と `/` の 2 とおりの書き方を渡す。
- rustc は、ドライブの文字以外の大小を区別して置き換える。 3 つの場所はファイルシステム上の表記にそろえ、ビルドの間は `CARGO_HOME` にも同じ表記を渡す。 3 つの場所の求め方は `scripts/package-paths.ps1` の 1 か所に置き、置き換える側と探す側で使う。

#### 確認の決まり

ZIP を一時フォルダに展開して確かめる。 落ちたものをすべて出してから失敗し、展開したフォルダは消す。 ZIP の中身の一覧と、許す DLL の一覧は、`check-package.ps1` の先頭の 1 か所に置く。

| 確かめること | 合格の条件 |
| --- | --- |
| 中身 | 上の 4 つが過不足なくあり、空でない (文書は、BOM を除いた本文にも、空白でない文字がある)。 実行ファイルの製品バージョンが、ZIP の名前の版と同じ。 文書が BOM 付きの UTF-8 と CRLF で、`{{VERSION}}` がない |
| 照合用の値 | ZIP の隣の `.sha256` が、上の形で、ZIP と合う |
| 追加の部品 | 実行ファイルの通常の読み込みと遅延読み込みの表にある DLL が、すべて許した一覧にある |
| フォルダの場所 | 展開したすべてのファイルに、`<ドライブ>:\Users\` の形も、上の 3 つの場所もない。 UTF-8 と UTF-16 で、`\`・`/`・`\\` の書き方を、大小を区別せずに探す。 ドライブの文字だけ、アカウント名だけでは判定しない |
| 黒い窓 | 実行ファイルのサブシステムが 2 (`windows`) である |

- 3 つの場所は、確かめるときの環境から求める。 ZIP を作ったのと同じ環境で、作った直後に動かす。
- 検査が壊れていつも合格になることを防ぐため、毎回、`KERNEL32.dll` の読み込み、UTF-8 の `C:\Windows\Fonts`、UTF-16 の `Utattemix` が見つかることを確かめる。 実行ファイルの見出しや読み込みの表が読めないとき、セクションの中身がファイルに収まらない (途中で切れた) ときも、合格にしない。
- 出力には、見つけた場所の種類と件数だけを出し、パスそのものは出さない。
- 確かめるのは読み込みの表だけである。 実行中に名前を指定して読み込む DLL (画面の描画のドライバーなど) は、この検査に現れない。

#### 許す DLL の足し方

- 足せるのは、Windows 10 に最初から入っている DLL だけである。 Microsoft の文書で確かめ、出典と最初の版を、`check-package.ps1` の一覧のその行に書く。 分離の DLL の例外は [ADR 0064](0064-separator-package.md) にある。
- Visual C++ のランタイム (`VCRUNTIME`、`MSVCP`) と、C ランタイムの `api-ms-win-crt-*`・`ucrtbase` は足さない。 読み込みに現れたら、静的リンクの指定が外れている。 `api-ms-win-core-*` は Windows の API セットで、これには当たらない。
- 一覧は、今の実行ファイルが読み込む DLL だけを並べる。 ビルドする環境が変わって増えたときは、上の手順で確かめてから足す。
- 残る不確かさ: `api-ms-win-core-winrt-error-l1-1-0.dll` が Windows 10 の 1507〜1703 にあることは、直接には確かめていない。 Windows SDK 10.0.26100 の App Certification Kit の一覧 (Windows 8、8.1) と、Microsoft の all devices の一覧 (10.0.16299 から。 それより前の入り先は `l1-1-1.dll` としている) の、前後の版にあることからの推定である。

#### C ランタイムの条件の満たし方と実物の照合

2026-12-23 に、手元で作った ZIP で確かめた。

- ライセンスの一覧には、MIT の対象外であること、守る条件、「Microsoft の定める条件に従います」、Microsoft が作成・公認・サポートをしていないことがある。 同じ文書が ZIP の `THIRD-PARTY-NOTICES.txt` に入っている。
- 自分の著作権の行 (`LICENSE.md` と同じ) は、実行ファイルのプロパティ、ライセンス表記の画面に埋め込む一覧の文書、ZIP の `LICENSE.txt` にある。
- ZIP に `.lib` はない。 最初に読む説明は、別の条件の部分があることを知らせている。
- 実行ファイルは、Visual C++ のランタイムも `api-ms-win-crt-*` も読み込まない。
- 上の `### Microsoft の C ランタイム` の記述と違うところはなかった。 この照合は手元の Build Tools で作ったもので行った。 配る ZIP を作る環境の版との比較は、同じ節の `#### 見直すきっかけ` のとおり、公開の手順で行う。

### GitHub の上での作り方と、下書きのリリース (f156)

#### ワークフローの形

`.github/workflows/release.yml` は、`v*` のタグの push と、手での実行で動く。

| ジョブ | 内容 | 実行環境 | 書き込みの権限 |
| --- | --- | --- | --- |
| `verify` | 版と `Cargo.lock` の照合 (`check-release-version.ps1`)。 タグの push では、タグとの一致と、CHANGELOG の項目の取り出し (`changelog-entry.ps1`) も行う | `windows-latest` | なし |
| `check` | `ci.yml` を呼ぶ (`workflow_call`)。 検査を二重に書かないためである。 `test-lib`、`lint-and-bin`、`test-integration` の 3 つのジョブが流れる | `ci.yml` に従う | なし |
| `package` | `build-package.ps1` で ZIP を作り、`check-package.ps1` で確かめる。 キャッシュは使わない | `windows-latest` | なし |
| `draft` | 下書きのリリースを作る。 前の 3 つがすべて成功し、出来事が `push` のときだけ動く | `ubuntu-latest` | `contents: write` |

- 手での実行は、同じ ZIP と照合用の値を成果物として作るだけで、リリースは作らない。 タグを選んで手で実行しても作らないように、参照でなく出来事で決める。
- 成果物は `changelog` と `package` の 2 つで、14 日残す。 同じ実行をやり直せるように、上書きを許す。
- 同じタグの実行は、同時に 1 つだけ動かし、動いている実行は止めない。 `concurrency` の名前は `release-tag-<ref>` とする。 呼ばれた `ci.yml` の `github.workflow` は呼び出し側の名前になるので、違う形にして、互いに待たないようにする。
- 直接使うアクションは `actions/checkout`、`actions/upload-artifact`、`actions/download-artifact` だけである。

#### 権限の分け方

- 全体は `contents: read` とし、`draft` だけが `contents: write` を持つ。 `ci.yml` が使う第三者のアクションや、依存クレートのビルドのコードに、書き込みの権限を渡さないためである。
- `draft` は、リポジトリを取り出さず、前のジョブの成果物と、実行環境にある `gh` だけを使う。 変更点の文も、`verify` が成果物として渡す。
- タグの名前などの外から来る値は、`run` の文に埋め込まず、環境変数で渡す。

#### 下書きまでにする理由

- 公開の前に、人が下書きの ZIP を起動して確かめる (要件 8・12)。 公開した後は、タグもファイルも差し替えない。
- 公開する操作は、ワークフローのどこにも書かない。

#### 下書きの作り方と後始末

- 作る前に、ZIP と照合用の値が合うことを確かめ、下書きを含むリリースの一覧を全ページ取る。 同じタグのリリースがあれば、何も変えずに失敗する。 一覧を取れないときも失敗し、「ない」とみなさない。
- `gh release create` に `--draft` と `--verify-tag` を付けて作り、一覧を取り直して、下書きのままで 2 つのファイルが付いていることを確かめる。 作った直後の一覧には現れないことがあるので、5 秒おきに 6 回まで確かめ直す。
- `--draft` を付けた `gh release create` は、ファイルを付けるのに失敗しても、下書きを消さない (cli/cli v2.108.0 の `pkg/cmd/release/create/create.go`。 `gh` が自分で消すのは、公開するリリースを一時的に下書きにしたときだけである)。 このため、作り始めた後に失敗したら、ワークフローが消す。 消すのは、作る前の一覧になく、タグが同じで、下書きで、作った人が `github-actions[bot]` のものだけである。 REST の API で消すので、タグは残る。

#### 残りうるもの

次の場合は、下書きが (ファイルが欠けたまま) 残ることがある。 残った下書きがあると、同じタグでやり直しても失敗するので、リリースの一覧を見て、手で消す。

- 下書きを作っている途中で、実行が取り消されたとき、時間の上限に達したとき、実行環境が失われたとき。 取り消しでは、後始末に使える時間が約 10 秒しかない ([Workflow cancellation reference](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-cancellation))
- 確かめ直しと後始末の間、作った下書きが一覧に現れないか、一覧を取れないとき
- 削除の呼び出しが失敗したとき。 このときは、残った下書きの URL を実行の記録に出す

下書きができて確かめも済んだ後の取り消しでは、そろった下書きが残る。

下書きのほかに、キャッシュが残る。 `check` が呼ぶ `ci.yml` の rust-cache は、同じ鍵のキャッシュを復元できずに成功すると、タグの範囲にキャッシュを残す (ジョブごとに 1 個、最大 3 個。 1 個 約 240〜480 MB、3 個で約 1.1 GB)。 本番のタグでも残ることがある。 `package` はキャッシュを使わないので、配布物には混ざらない。

#### 確かめ方

`pwsh scripts/test-release-workflow.ps1` で、手元で確かめる。 CI では実行しないので、`release.yml`、`ci.yml`、`main.yml`、`scripts/decide-main-ci.ps1` を変えた PR と、examples か benches の `test` の指定を `Cargo.toml` に足した PR では手元で実行する。

- `release.yml` の構造。 ワークフロー、ジョブ、段が持つキーは、決めた一覧と完全に一致させる (`continue-on-error` や `if` が加わると、検査が効かないまま下書きができるためである)。 段やキーを足すときは、この一覧も直す
- `ci.yml` の、きっかけとその条件、`concurrency`、書き込みの権限を求めていないこと。 ジョブと段は丸ごと比べる (テストや検査が減ることと、失敗を成功に変える指定や飛ばす条件が足されることを見逃さないためである)
- どのクレートの examples と benches にも `test = true` がないこと (あると、そのテストはどのジョブでも流れない)
- `main.yml` の、きっかけとその条件、権限、ジョブ、`decide` の段、`ci` が動く条件と、`concurrency` がないこと。 `decide` の環境変数が `ci.yml` のジョブと同じこと (違うと、`ci.yml` のキャッシュが見つからない)
- 動かない条件が、`ci.yml`、`main.yml`、判定が文書とみなす範囲でそろっていること
- 各段のコマンドの失敗の扱いと、下書きの段の動き (偽の `gh`)

省略の判定の動きは、`pwsh scripts/test-decide-main-ci.ps1` で、偽の `gh` を使って確かめる。 これも CI では実行しないので、`scripts/decide-main-ci.ps1` を変えた PR では手元で実行する。
