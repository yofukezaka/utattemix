# vox-separator の配布物 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 配布する ZIP に `vox-separator.exe` と 2 つの DLL を入れ、足りないもの、余分なもの、許諾文の漏れを検査で見つけられるようにする (Issue #512、f248)。

**Architecture:** 入れる DLL の名前、版、入手元、SHA-256 を `packaging/separator-dlls.json` の 1 か所に書く。 取り寄せるスクリプトが SHA-256 を確かめ、配布物を作るスクリプトがそれを使う。 `onnxruntime.dll` は、手で起動する別のワークフローで、GitHub の Visual Studio Enterprise を使って作る。

**Tech Stack:** PowerShell 7、GitHub Actions、Rust (属性 1 行だけ)。 依存クレートは足さない。

**Spec:** [f248](../specs/2026-12-30-f248-separator-package.md)、[ボーカル分離の設計](../specs/2026-12-28-vocal-separation-design.md) の `## 合意要件` (A、7) と `### 文書の更新`、[Phase 4 の設計の見直し](../specs/2026-12-30-phase4-review-fixes-design.md) の A-3、[ADR 0058](../../adr/0058-onnxruntime-webgpu.md) の `### f224 と f248 が守ること`、[ADR 0052](../../adr/0052-release-distribution.md)、[ADR 0051](../../adr/0051-license-notices.md)

## Global Constraints

- ZIP に足すのは `vox-separator.exe`、`onnxruntime.dll`、`dxcompiler.dll` の 3 つだけ。 `utattemix.exe` と同じフォルダに置く。 モデル、`dxil.dll`、`d3dcompiler_47.dll` は入れない
- ONNX Runtime は v1.31.1 (commit `6af1a932e2286d5c58166085d24c68783033edee`)、DXC は NuGet の `Microsoft.Direct3D.DXC` 1.8.2502.8 の `build/native/bin/x64/dxcompiler.dll` (17,986,592 バイト、SHA-256 `f79943b02f73b621421b58a569fd6ee120d0023fb6bfa23844ecad6b00d6a295`)
- 配る `onnxruntime.dll` は、手元の Build Tools で作ったものを使わない
- UCRT (`api-ms-win-crt-*`) の読み込みを許すのは `dxcompiler.dll` だけ。 Visual C++ のランタイムはどれにも許さない
- フォルダの場所の検査はゆるめない
- 普段のビルド、テスト、CI では、DLL を取りに行かない
- ユーザーの了承なしに、DLL を Release、成果物、コミットなど、外から取れる所へ置かない
- 新しい外部のアクションは足さない (`actions/checkout`、`actions/upload-artifact` だけ)。 リポジトリへの書き込みの権限を求めない
- f247 (#511) の確認に使った手元の作業フォルダは読むだけ
- 記録と出力に、パソコンの名前、アカウント名、手元のパス、曲名を書かない
- コミットメッセージは `<種別>: <日本語の要約> (#512)`。 帰属行は自分のセッションの指定に従う
- テストの期待値は literal で書く

## 計画で決めたこと (Issue と f248 の `## 実装計画で決めること`)

| 項目 | 決めたこと |
| --- | --- |
| DLL の版と SHA-256 を書く所 | `packaging/separator-dlls.json` |
| 取り寄せたものの置き場所 | `target/package-dlls/<SHA-256>/<名前>` (git の対象外)。 使う前に毎回 SHA-256 を確かめる |
| GitHub の実行環境での取り寄せ方 | 手元と同じ `scripts/get-package-dlls.ps1` を `build-package.ps1` が呼ぶ。 `release.yml` は変えない |
| `onnxruntime.dll` のビルド | `.github/workflows/build-onnxruntime.yml` (手で起動)。 `windows-2022` の Visual Studio Enterprise 2022 を使う。 確認に使った MSVC 14.44、CMake 3.31、Ninja 1.13.2 と同じ系統で、ADR 0052 が条項を確かめた製品と年の版だからである |
| `onnxruntime.dll` の置き場所 | 推奨は、このリポジトリの Release (プレリリース、タグ `onnxruntime-1.31.1-1`) の添付。 **ユーザーが決める。** 決まるまで JSON の URL はこの案の値、SHA-256 は手元の確認用の DLL の値を仮に置き、マージの前に本物へ替える |
| 2 つのパッケージからの集め方 | `cargo tree -p vox-app -p vox-separator` を 1 回呼ぶ。 名前と版が同じ行は 1 つにまとめる (今の `$seen`)。 ビルドも 1 回の `cargo build -p vox-app -p vox-separator` にして、機能の合わせ方をそろえる |
| DLL の許諾文 | `licenses/` に、部品ごとの文を `種類: DLL` の見出しで置く。 `含むもの:` の DLL の版が JSON の版と違うと失敗する |
| 直すテスト | `scripts/test-package.ps1`、`scripts/test-license-notices.ps1`、`crates/vox-app/tests/license_notices.rs`。 新しく `scripts/test-package-dlls.ps1`。 `scripts/test-release-workflow.ps1` は `release.yml` を変えないので直さない |
| 実機での確認の手順と記録の置き場所 | 手順は `docs/release.md`、結果は Issue #512 のコメントと新しい ADR |
| ADR の番号 | 0064 (0060 は #496、0061 は使用済み、0062 は並走する #467 のために空ける)。 マージの直前に確かめ直す |

`vox-separator.exe` は今、コンソールの形でビルドされる。 T1 を満たすため、`crates/vox-separator/src/main.rs` に `utattemix.exe` と同じ `windows_subsystem` の指定を足す。 f248 の「対象」に `crates/` はないが、検証項目が求める最小の変更である。

## Review Focus

- 取り寄せた DLL の置き場所に、途中で切れたファイルや違う中身が残っている → 使わずに取り直す (Task 2)
- 入手元が 404 やエラーのページを返す → 失敗し、ZIP も、壊れた DLL の置き場所も残らない (Task 2)
- 空白と日本語を含むフォルダで取り寄せ、配布物を作る → 成功する (Task 2)
- リリースの `vox-separator.exe` の標準出力と標準エラーを、パイプでつないで読む → `windows` の形でも行と終了コードが届く (Task 3)
- DLL の版を JSON だけで上げる → 許諾文の検査が、古い文の名前を挙げて失敗する (Task 4)

---

### Task 1: onnxruntime.dll を GitHub の上で作るワークフロー

**Files:**
- Create: `packaging/onnxruntime/build.ps1`、`packaging/onnxruntime/no-dxc.patch`、`.github/workflows/build-onnxruntime.yml`

**Interfaces:**
- Produces: `pwsh packaging/onnxruntime/build.ps1 -WorkDirectory <空のフォルダ> [-Jobs 4]`。 成功すると `<WorkDirectory>/out/onnxruntime.dll` を置き、大きさ、SHA-256、通常と遅延の読み込みの DLL の一覧、リンクした静的ライブラリの一覧を標準出力に出す
- Produces: ワークフローの入力 `keep_artifact` (真偽、既定は `false`)。 `true` のときだけ成果物 `onnxruntime` (DLL と `.sha256`) を残す

- [ ] **Step 1:** ADR 0058 の `#### DLL の入手元とビルド` と、作業フォルダの `tools/` を読む。 `build.ps1` は次の順にする。 どの段も、失敗したらそこで 0 でない終了コードで終わる
  1. `vswhere` で `Microsoft.VisualStudio.Product.Enterprise` の 2022 を探し、`vcvars64.bat` の環境を取り込む。 なければ失敗する (`-AllowBuildTools` を付けたときだけ Build Tools も使え、「配ってはいけない」と警告する)
  2. `cmake` 3.31 系と `ninja` があることを確かめ、版を出す。 Python の仮想環境を作業フォルダに作り、ビルドに要るものを版を固定して入れる
  3. ONNX Runtime を commit の指定で取り、`git rev-parse HEAD` が Global Constraints の値と同じことを確かめ、`no-dxc.patch` を `git apply` で当てる
  4. `build.py --update` (引数は ADR 0058)、Dawn の `src/dawn/native/CMakeLists.txt` の変更 (置き換える文がちょうど 1 回あることを確かめる)、`build.py --build` の順に流す
  5. 検査: Visual C++ のランタイム、`api-ms-win-crt-*`、`ucrtbase`、WinHTTP、WinINet を読み込んでいれば失敗。 `<ドライブ>:\Users\` の形、リポジトリのルート、`CARGO_HOME`、ユーザーのフォルダのどれかが入っていれば失敗
- [ ] **Step 2:** ワークフローを書く。 きっかけは `workflow_dispatch` だけ、`permissions: contents: read`、`runs-on: windows-2022`、`timeout-minutes: 350`。 作業フォルダは、リポジトリの外の `D:\ort` か、D ドライブがなければ `C:\ort` にする。 始めに Visual Studio、MSVC、Windows SDK の版を出す
- [ ] **Step 3:** 手元で、ビルドを始めずに確かめられる所 (構文、パッチが当たること、Dawn の置き換え、検査の関数を確認用の DLL に当てた結果) を確かめる。 全体のビルドは手元では流さない。 パッチは `ort-src` の写しか `git show` の内容に当てる
- [ ] **Step 4:** コミット `build: onnxruntime.dll を GitHub の上で作るワークフローを加える (#512)`

オーケストレーターが、使い捨てのブランチに `push` のきっかけを足して、`keep_artifact` が `false` の相当で 1 回流す。 DLL は外に出ない。 結果で Task 3 の許す一覧と Task 4 の部品の一覧を見直す。

### Task 2: DLL の取り寄せと、ZIP への追加 (T2)

**Files:**
- Create: `packaging/separator-dlls.json`、`scripts/get-package-dlls.ps1`、`scripts/test-package-dlls.ps1`
- Modify: `scripts/build-package.ps1`、`scripts/test-package.ps1` (P の件と偽の cargo)

**Interfaces:**
- Produces: JSON は `[{ "name", "version", "url", "entry", "sha256" }]`。 `entry` は URL の先が ZIP のときの中のパスで、直接の DLL なら `null`
- Produces: `pwsh scripts/get-package-dlls.ps1 [-Destination <フォルダ>]`。 確かめた DLL の絶対パスを 1 行ずつ出す。 `-Destination` を付けると、そこへも写す (開発で `target\debug` に置くため)

- [ ] **Step 1:** 失敗するテストを `test-package-dlls.ps1` に書く。 書き方は `test-package.ps1` にそろえ、作り物のルートと `file:///` の URL を使い、ネットは使わない
  - D1 直接の DLL と ZIP の中の DLL を取り、中身が同じで、パスが 2 行出る
  - D2 SHA-256 が 1 文字違うと失敗し、置き場所にファイルが残らない。 文に DLL の名前がある
  - D3 置き場所にあれば、入手元がなくても成功する
  - D4 置き場所の中身が違うと、取り直して正しい中身になる。 入手元もなければ失敗する
  - D5 URL の先がない、`entry` が ZIP にない、のどちらも失敗する
  - D6 空白、日本語、`'` を含むフォルダで成功する
  - D7 `-Destination` に 2 つの DLL が写る
  - D8 JSON の `name` にフォルダの区切りがある、`sha256` が 64 桁の小文字の 16 進でない、は失敗する
- [ ] **Step 2:** 流して、スクリプトがないので失敗することを見る
- [ ] **Step 3:** `get-package-dlls.ps1` を書く。 取り寄せは Windows 付属の `System32\curl.exe` (`--fail --location --proto "=https,file" --retry 3`)。 別の名前で受けて、SHA-256 が合ってから置く
- [ ] **Step 4:** `test-package.ps1` の P の件を直す。 `New-Fixture` は、作り物の JSON と DLL を置く。 偽の cargo は `vox-separator.exe` も作る
  - P2 の項目は 7 つ (`LICENSE.txt`、`THIRD-PARTY-NOTICES.txt`、`dxcompiler.dll`、`onnxruntime.dll`、`utattemix.exe`、`vox-separator.exe`、`はじめにお読みください.txt`) で、DLL と 2 つの実行ファイルの中身が元と同じ
  - P9 に、DLL の SHA-256 が違う、DLL を取れない、`vox-separator.exe` ができない、の 3 つを足す。 どれも失敗し、その版の ZIP と `.sha256` が、前のものも含めて残らない。 DLL の 2 つではビルドを始めない
  - P11 の `cargo build` の引数は `-p vox-app -p vox-separator`
- [ ] **Step 5:** `build-package.ps1` を直す。 DLL は、文書の確かめの後、ビルドの前に取り寄せる
- [ ] **Step 6:** `pwsh scripts/test-package-dlls.ps1` と `pwsh scripts/test-package.ps1` の P の件がすべて `ok`。 C の件は Task 3 で直すので、落ちる件を報告に書く
- [ ] **Step 7:** コミット `build: 配布物に vox-separator と DLL を入れる (#512)`

JSON の `onnxruntime.dll` の URL は `https://github.com/yofukezaka/utattemix/releases/download/onnxruntime-1.31.1-1/onnxruntime.dll`、SHA-256 は作業フォルダの `dll-ship/onnxruntime.dll` の値を仮に置く。 手元の確認では、この DLL を `target/package-dlls/` に写して使う。 `dxcompiler.dll` は `https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.dxc/1.8.2502.8/microsoft.direct3d.dxc.1.8.2502.8.nupkg` から取る。

### Task 3: 配布物の検査を広げる (T1)

**Files:**
- Modify: `crates/vox-separator/src/main.rs` (先頭の属性)、`scripts/check-package.ps1`、`scripts/test-package.ps1` (C の件)

**Interfaces:**
- Consumes: Task 2 の ZIP の 7 つの項目

- [ ] **Step 1:** `test-package.ps1` の C の件を足し、直す。 ZIP は本物の `build-package.ps1` で作る
  - C5 と C6: 新しい 3 つのどれがなくても `中身` で落ちる。 `dxil.dll` があると `余分なもの` で落ちる
  - C13: `vox-separator.exe`、`onnxruntime.dll`、`dxcompiler.dll` のどれも、許していない DLL (通常と遅延) を読み込むと `追加の部品` で落ち、どのファイルかが文に出る。 `api-ms-win-crt-*` は `dxcompiler.dll` では合格し、ほかの 3 つでは落ちる。 `vcruntime140.dll` は `dxcompiler.dll` でも落ちる
  - C14: 新しい 3 つも、途中で切れると落ちる。 `vox-separator.exe` のサブシステムが 3 だと `黒い窓` で落ちる
  - C15: 新しい 3 つでも、必ず読み込む DLL を読み取れなければ `検査が壊れている` で落ちる
  - `-WithBuild` の C2〜C4 は、2 つの実行ファイルで確かめる
- [ ] **Step 2:** 流して、新しい件が落ちることを見る
- [ ] **Step 3:** `main.rs` に `#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]` を足す。 `cargo test -p vox-separator` と `cargo test --release -p vox-separator --test executable` が通ることを確かめる (標準出力、標準エラー、終了コードが親に届く)
- [ ] **Step 4:** `check-package.ps1` を直す。 確かめるファイルごとに、サブシステムを見るか、追加で許す DLL、必ずある DLL を 1 つの表に持つ。 許すのは、共通の一覧、同じ ZIP に入れた DLL、`dxcompiler.dll` だけに許す 11 個の UCRT である。 足す DLL (`d3d12.dll`、`onnxruntime.dll` の 40 個、`dxcompiler.dll` の `advapi32.dll` など) は、ADR 0052 の「許す DLL の足し方」のとおり、1 つずつ Microsoft の文書で Windows 10 にあることと最初の版を確かめ、出典をその行に書く。 直接の記載がなく推定したものは「推定」と書く
- [ ] **Step 5:** `pwsh scripts/test-package.ps1 -WithBuild` がすべて `ok`
- [ ] **Step 6:** コミット `build: 配布物の検査を vox-separator と DLL に広げる (#512)`

### Task 4: ライセンス表記 (T3)

**Files:**
- Modify: `scripts/update-license-notices.ps1`、`scripts/test-license-notices.ps1`、`crates/vox-app/tests/license_notices.rs`、`THIRD-PARTY-NOTICES.txt` (作り直す)
- Create: `licenses/dll-<部品>.txt` (部品ごと)、`licenses/ms-separator-dlls.txt`

**Interfaces:**
- Consumes: `packaging/separator-dlls.json` の `name` と `version`
- Produces: `種類: DLL` の見出し。 `対象: <部品> <版>`、`含むもの: <DLL の名前> <DLL の版>`、`ライセンス:` (`AND` でつなげる)、`確かめた場所:`、任意の `注記:` (複数の行)。 一覧の行は `<部品> <版> (<DLL の名前>) | <ライセンス>` で、クレートとフォントの行の後に並べる

- [ ] **Step 1:** 失敗するテストを足す
  - `test-license-notices.ps1`: DLL の文が一覧と許諾文に出る。 `含むもの` の版が JSON と違うと、ファイルの名前を挙げて失敗する。 JSON にある DLL の文が 1 つもないと失敗する。 JSON にない DLL を指す文は失敗する。 文と `ライセンス` が合わないと失敗する。 `vox-separator` だけが使うクレートが載り、両方が使うクレートは 1 行になる
  - `license_notices.rs`: `ort 2.0.0-rc.15` の行がある。 ADR 0058 の部品の表と `### dxcompiler.dll` に挙げた部品のすべての行がある。 Eigen の文に、版のソースの URL とパッチの URL がある。 `ms-separator-dlls.txt` の文が C ランタイムの文の後にある
- [ ] **Step 2:** 流して落ちることを見る
- [ ] **Step 3:** スクリプトを直す。 `cargo tree` は 2 つの `-p`。 `Get-ContentLicense` に、NCSA と BSL-1.0 の見分けを足す
- [ ] **Step 4:** 文を置く。 出典は ADR 0058 の `## 配る DLL の再配布` で、作業フォルダの `licenses/`、`dl/x-dxc28/`、`b/Release/_deps/*-src` の写しを、版を固定した上流の文と照らしてから使う。 Eigen には、ソースの URL、ONNX Runtime v1.31.1 の `cmake/patches/eigen/s390x-build.patch` の URL、MPL-2.0 の全文を入れる。 DXC には、`LICENSE-LLVM.txt`、リポジトリの `LICENSE.TXT` の第三者の部分、`ThirdPartyNotices.txt`、SPIRV-Tools、SPIRV-Headers、DirectX-Headers の文を入れる
- [ ] **Step 5:** `ms-separator-dlls.txt` に次の文を置き、文書では C ランタイムの文の後に空行を挟んで続ける

```text
ボーカルの分離に使う部品について

「onnxruntime.dll」にも、Microsoft の C と C++ のランタイムの一部が入っています。 「dxcompiler.dll」は Microsoft が配っている部品で、Microsoft の条件が当たる可能性があります。

この 2 つの Microsoft の部分にも、上に書いた「しないでください」の 4 つと、Microsoft の定める条件が当てはまります。
```

- [ ] **Step 6:** 一覧を作り直す。 `-Check`、`pwsh scripts/test-license-notices.ps1`、`cargo test -p vox-app --test license_notices`、`cargo test -p vox-app license` が通る
- [ ] **Step 7:** コミット `build: ライセンス表記に vox-separator の依存と DLL を加える (#512)`

### Task 5: 文書

**Files:**
- Create: `docs/adr/0064-separator-package.md`
- Modify: `docs/adr/0051-license-notices.md`、`docs/adr/0052-release-distribution.md`、`docs/adr/0058-onnxruntime-webgpu.md` (新しい ADR への参照だけ)、`docs/release.md`、`packaging/readme.txt`、`docs/tech-spec.md` (分離の開発の手順、C ランタイム、配布)、`docs/tech-stack.md`、`scripts/test-package.ps1` (P5 の文)

- [ ] **Step 1:** ADR 0064 を、`docs/adr/README.md` の形で書く。 決定は、ZIP の 7 つの項目、許す DLL の足し方の例外 (`dxcompiler.dll` の UCRT)、DLL の版と SHA-256 の置き場所、`onnxruntime.dll` の作り方と置き場所、許諾文の集め方。 確かめていないことも書く。 実機の結果と置き場所の決定は、決まってから書き足す
- [ ] **Step 2:** `docs/release.md` に足す。 節 4 に、DLL の取り寄せ、`test-package-dlls.ps1`、DLL を作り直すときの手順。 節 5 に、DLL を足した ZIP で分離を確かめる項目。 モデルを手で置き、`vox-separator.exe` を PowerShell から動かすコマンド、3 つの組、環境の決まり、記録の形を書く。 画面からの分離は f226 が足すので書かない
- [ ] **Step 3:** `packaging/readme.txt` のライセンスの節を「実行ファイルなどには Microsoft のプログラムの一部が入っていて、」に直す。 始め方の 4 の後に「フォルダの中のほかのファイルは、アプリが使います。 消したり、別の場所へ動かしたりしないでください。」を足す。 P5 で確かめる
- [ ] **Step 4:** `docs/tech-spec.md` の開発の手順は、`pwsh scripts/get-package-dlls.ps1 -Destination target\debug` に替える
- [ ] **Step 5:** `pwsh scripts/check-adr.ps1` が `True`。 文書のリンクが切れていない
- [ ] **Step 6:** コミット `docs: vox-separator の配布物の ADR と公開の手順を書く (#512)`

### Task 6: 検証 (オーケストレーター。 ファイルは変えない)

- [ ] 規約の手順 4 の 4 つの検査、`update-license-notices.ps1 -Check`、`check-adr.ps1`、配布のスクリプトのテスト 5 つ
- [ ] GitHub のビルドの結果を、許す一覧、部品の一覧、パスの検査と比べる
- [ ] 手元で作った ZIP (仮の DLL) を展開し、開発用の PC で 3 つの組を流す
- [ ] ユーザーに、DLL の置き場所と実機での確認を頼む (T4)
- [ ] 決まった後に、本物の DLL の URL と SHA-256 に替え、検査をやり直す
