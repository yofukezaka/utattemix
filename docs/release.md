# 公開の手順

Utattemix の新しい版を公開するときの手順です。 上から順に進めます。 配る形と、その理由は [ADR 0052](adr/0052-release-distribution.md) にあります。

この文書の読み方:

- 例の版は `0.1.0` (タグは `v0.1.0`) です。 公開する版に置き換えます。
- `<準備の PR の番号>` のように `< >` で書いた所は、実際の値に置き換えます (`< >` は消します)。
- コマンドは、断りがなければ、PowerShell 7 (`pwsh`) で、リポジトリのルートのフォルダで実行します。 `gh` (GitHub のコマンド) は、サインインしておきます。
- 画面の項目の名前は、GitHub の画面の英語のままで書きます。 画面は変わることがあります。

言葉の意味:

| 言葉 | 意味 |
| --- | --- |
| タグ | どのコミットがその版かを示す印。 名前は `v0.1.0` の形 |
| 下書き | 作った人など、書き込みの権限がある人だけに見えるリリース。 公開のボタンを押すまで、ほかの人は手に入れられない |
| 成果物 | GitHub の上の実行が残すファイル。 画面では `Artifacts` |
| 照合用の値 | ファイルが壊れていないかを確かめる値 (SHA-256)。 `.sha256` のファイルに入っている |

## 1. 役割

**行う人**: 下の表のとおり。 タグを付けること、公開のボタンを押すこと、実機で確かめることは、人が行います。

| 順 | すること | 誰が | この文書の節 |
| --- | --- | --- | --- |
| 1 | Phase 3 のほかの Issue がすべて閉じたことを確かめる (2 回目からは、その版に入れる Issue) | 実装者 (AI) | 3 |
| 2 | 公開の準備の PR を作る (変更点の文、最初に読む説明の確定) | 実装者 (AI) | 2、3 |
| 3 | 試しの ZIP を作り、実機で確かめる | ZIP は実装者 (AI)、確認は人 | 4、5 |
| 4 | PR をマージし、main のそのコミットにタグを付ける | マージは実装者 (AI)、タグは人 | 6 |
| 5 | 下書きの ZIP で、短い確認をする | 人 | 7 |
| 6 | 公開のボタンを押す | 人 | 8 |
| 7 | Phase を進める PR を作る (別の Issue) | 実装者 (AI) | 10 |

## 2. 版の決め方

**行う人**: 実装者 (AI)

版は `<メジャー>.<マイナー>.<パッチ>` の形です。 最初の公開は `0.1.0` です。

| 今回の中身 | 上げる所 | 例 |
| --- | --- | --- |
| 機能を加えた | マイナーを上げ、パッチは 0 に戻す | `0.1.3` → `0.2.0` |
| 直しだけ | パッチを上げる | `0.1.0` → `0.1.1` |

版は、ルートの [Cargo.toml](../Cargo.toml) の `[workspace.package]` の `version` の 1 か所で変えます。 `Cargo.lock` も同じ PR で直します。 版を書き換えてから、次を実行します。

```powershell
cargo update --workspace
pwsh scripts/check-release-version.ps1 -Tag v0.1.0
```

成功すると、`cargo update` は `Cargo.lock` のこのアプリのクレートの版を直し、`check-release-version.ps1` は版 (`0.1.0`) だけを出します。

## 3. 公開の準備

**行う人**: 実装者 (AI)

1. 公開の準備の Issue を作ります。 2 回目からの公開でも作ります。 4、5、7 の記録は、この Issue に書きます。
2. その版に入れる Issue がすべて閉じたことを確かめます (最初の公開では、Phase 3 のほかの Issue)。
3. 準備の PR を作ります。 中身は、版 (2 の手順。 最初の公開の `0.1.0` は、設定済みです)、[CHANGELOG.md](../CHANGELOG.md) の項目、最初に読む説明 ([packaging/readme.txt](../packaging/readme.txt)) の文の確定です。

### CHANGELOG.md の書き方

先頭に `## 未公開` を置き、その下に、新しい版から順に項目を置きます。

```markdown
## 未公開

## 0.1.0 (2026-12-31)

- 最初の公開です。
```

- 見出しは `## <版> (YYYY-MM-DD)` の形にします。 日付は公開を予定する日です。 実際の公開とずれても、直しません。
- 本文は、使う人に分かる日本語で書きます。 この文が、そのまま下書きのリリースの説明になります。
- 本文は、次の `## ` の見出しの前までです。 本文の中で見出しを使うときは、`### ` にします。

### 手元で確かめる

`CHANGELOG.md` だけを変えた PR では、CI が動きません。 項目の不備は、何もしなければ、タグを付けたときに初めて分かります。 次を実行して、手元で確かめます。

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
pwsh scripts/changelog-entry.ps1 0.1.0
$LASTEXITCODE
```

成功すると、その版の本文が出て、最後に `0` が出ます。 失敗すると、理由と `1` が出ます。 1 行目は、日本語が化けないようにするためです。

## 4. 試しの ZIP の作り方

**行う人**: 実装者 (AI)

試しの ZIP は、本番の配布物と**同じ名前**になります。 取り違えないように、本番のものとは別のフォルダに置きます。 作り方は、手元と GitHub の 2 つです。 5 の実機での確認と、下の版の確認には、GitHub で作ったものを使います。

### 手元で作る

ビルドには、[README](../README.md) の `## ビルド` に書いたツールが要ります。

```powershell
pwsh scripts/build-package.ps1
pwsh scripts/check-package.ps1 dist/utattemix-0.1.0-windows-x64.zip
$LASTEXITCODE
```

成功すると、1 つ目は最後の行に `dist` の中の ZIP の場所を出し、2 つ目は `合格: utattemix-0.1.0-windows-x64.zip` を出して、最後に `0` が出ます。 `dist/` には ZIP と `.sha256` のファイルができます。

- 手元で作った ZIP は、配りません。 配る ZIP は GitHub の上で作ります ([ADR 0052](adr/0052-release-distribution.md) の「確かめた版」)。
- `build-package.ps1` は、ボーカルの分離に使う DLL 2 つ (`onnxruntime.dll`、`dxcompiler.dll`) を `scripts/get-package-dlls.ps1` で取り寄せて、ZIP に入れます。 名前、版、入手元、SHA-256 は [packaging/separator-dlls.json](../packaging/separator-dlls.json) にあります。 取ったものは `target/package-dlls` に残り、SHA-256 が合えば取り直しません。 残っていないときは、ネットが要ります。 GitHub の上でも同じです。
- `onnxruntime.dll` の置き場所は [ADR 0064](adr/0064-separator-package.md) の `### onnxruntime.dll の置き場所` にあります。
- `build-package.ps1` を Ctrl+C で止めると、終了コードが 0 になることがあります。 止めたときは、終了コードで成功と判断しないでください (ZIP は残りません)。

### 配布のスクリプトやワークフローを変えたとき

次の 5 つは CI で流れません。 対象のスクリプトやワークフローを変えた PR では、手元で流します。 `test-release-workflow.ps1` は、`main.yml` か `scripts/decide-main-ci.ps1` を変えた PR と、examples か benches の `test` の指定を `Cargo.toml` に足した PR でも流します。 `test-package.ps1` は、`dist/` の ZIP を作り直します。

```powershell
pwsh scripts/test-package.ps1
pwsh scripts/test-package-dlls.ps1
pwsh scripts/test-release-scripts.ps1
pwsh scripts/test-release-workflow.ps1
pwsh scripts/test-decide-main-ci.ps1
```

どれも、1 件ごとに `ok` (流さない件は `skip`) が出て、`NG` がなければ成功です。

`vox-separator` の実行ファイル (引数、出力の書き方、`windows_subsystem`) を変えた PR では、次も流します。 CI のテストは debug の形だけなので、配る形 (コンソールの窓が出ない形) の実行ファイルの標準出力がパイプに届くことは、これでしか確かめられません。

```powershell
cargo test --release -p vox-separator --test executable
```

`test result: ok.` が出れば成功です。

### 分離の DLL を作り直す、版を上げる

版や作り方を変えて `onnxruntime.dll` を作り直すときの手順です。 [build-onnxruntime.yml](../.github/workflows/build-onnxruntime.yml) で作ります。

1. 版を上げるときは、[packaging/onnxruntime/build.ps1](../packaging/onnxruntime/build.ps1) の版 (`$ortCommit` と道具の版)、同じフォルダの `no-dxc.patch`、Dawn の置き換えを直します。
2. 試しに作ります。 成果物は残りません。 手で起動するワークフローは、main にあるものだけを起動できます。 DLL を作る段に約 69 分かかります (2026-12-30 の実行の値。 ジョブの制限は 350 分)。

   ```powershell
   gh workflow run build-onnxruntime.yml --ref <PR のブランチ>
   gh run list --workflow build-onnxruntime.yml --limit 3
   gh run watch <実行の ID>
   gh run view <実行の ID> --log
   ```

3. 実行の記録を確かめます。 次が出ます。 読み込んではいけない DLL か、フォルダの場所があると、実行は失敗します。
   - Visual Studio、MSVC、Windows SDK の版。 [ADR 0052](adr/0052-release-distribution.md) の `#### 確かめた版` の `windows-2022` の行と比べます。 違えば、下の「ビルドに使われた版と条項を確かめる」の手順 4 と同じ扱いにします。
   - 大きさと SHA-256
   - 通常と遅延の読み込みの DLL。 [scripts/check-package.ps1](../scripts/check-package.ps1) の一覧にないものがあれば、[ADR 0064](adr/0064-separator-package.md) の足し方で確かめてから足します。
   - リンクの指定にある `.lib`。 部品が増えたか変わったときは、[ADR 0058](adr/0058-onnxruntime-webgpu.md) の部品の表、`licenses/dll-*.txt` を直します。
4. ユーザーの了承を得てから、成果物を残して作ります。 公開リポジトリの成果物は、外から取れます。

   ```powershell
   gh workflow run build-onnxruntime.yml --ref <PR のブランチ> -f keep_artifact=true
   gh run download <実行の ID> -n onnxruntime -D <新しい空のフォルダ>
   ```

   作るたびに SHA-256 が変わることがあるので、配るのは、この実行で取った DLL です。 中の `onnxruntime.dll.sha256` の値と、DLL の値が合うことを確かめます。 実行の記録は、手順 3 のとおりに確かめます。
   取って値を確かめたら、成果物を消します。 コマンドは下の「試しの実行の成果物を消す」と同じですが、節 5 の確認を待たずに消します。
5. DLL を置く前に、ライセンスの一覧を、置く DLL に合わせます。 置くときに、この一覧を一緒に付けるためです。
   - 版を上げたときは、`packaging/separator-dlls.json` の `version` を直し、`licenses/dll-*.txt` の文を新しい版で確かめて、`含むもの:` の DLL の版を直します。 [crates/vox-app/tests/license_notices.rs](../crates/vox-app/tests/license_notices.rs) の、版を書いた期待値も直します。
   - 部品が増えたか変わったときは、`licenses/dll-*.txt` の `対象:` の版と `確かめた場所:`、文も直します。
   - 一覧を作り直し (`pwsh scripts/update-license-notices.ps1`。 `licenses/` の文の版が JSON の `version` と違うと失敗します)、`cargo test -p vox-app --test license_notices` が通ることを確かめます。
   - `url` と `sha256` は、ここではまだ直しません。 このスクリプトが JSON と照らすのは DLL の名前と版だけなので、古いままでも作れます。
6. DLL と、手順 5 の後の `THIRD-PARTY-NOTICES.txt` を、[ADR 0064](adr/0064-separator-package.md) の `### onnxruntime.dll の置き場所` のとおりに置きます。
7. `packaging/separator-dlls.json` の `url` と `sha256` を直し、ZIP を作って確かめ、節 5 の「ボーカルの分離の確認」をします。

`dxcompiler.dll` の版を上げるときは、`separator-dlls.json` の `version`、`url`、`entry`、`sha256` を直し、読み込みの DLL を確かめてから、手順 5 の一覧の直しと、手順 7 の ZIP の確認をします。 Microsoft が配るものを取るので、手順 6 はありません。

### GitHub で作る (手での実行)

手での実行は、同じ ZIP を成果物として作るだけで、リリースは作りません。 準備の PR のブランチで動かします。

- 画面: リポジトリの `Actions` タブ → 左の一覧の `Release` → `Run workflow` → `Branch` で準備の PR のブランチを選ぶ → `Run workflow`
- コマンド:

```powershell
gh workflow run release.yml --ref <準備の PR のブランチ>
gh run list --workflow release.yml --event workflow_dispatch --limit 3
gh run watch <実行の ID>
```

2 行目で出る一覧の `ID` の列が、実行の ID です。 起動した直後は、一覧に前の実行だけが出ることがあります。 `BRANCH` の列が準備の PR のブランチで、始まった時刻 (`AGE` の列) が今のものかを見ます。 出ていなければ、少し待ってから 2 行目をもう一度実行します。 今回の実行が出てから、3 行目を実行します。

成功すると、`verify`、`check / test-lib`、`check / lint-and-bin`、`check / test-integration`、`package` の 5 つのジョブが成功し、`draft` のジョブは動きません (飛ばされます)。 全体で約 13 分かかります (2026-12-28 の手での実行の値)。

### ZIP を取り出す

成果物 `package` の中に、配るのと同じ形の ZIP と `.sha256` のファイルが入っています。 成果物は 14 日で消えます。

- 画面: 実行のページの `Artifacts` の `package` を押すと、`package.zip` がダウンロードされます。 これを展開すると、`utattemix-0.1.0-windows-x64.zip` と `.sha256` のファイルが出ます。 使う人に配る形の ZIP は、この中の `utattemix-0.1.0-windows-x64.zip` です。
- コマンド (新しい空のフォルダを指定します。 2 つのファイルがそのまま入ります):

```powershell
gh run download <実行の ID> -n package -D <新しい空のフォルダ>
```

コマンドで取った ZIP には、ダウンロードしたという印が付きません。 5 の実機での確認では、ブラウザーで取ります。

### ビルドに使われた版と条項を確かめる

GitHub の実行環境は、リポジトリを変えなくても変わります。 試しの実行の後、5 の前に、ビルドに使われた Visual Studio の製品と年の版、Windows SDK の版、それぞれの条項が、[ADR 0052](adr/0052-release-distribution.md) の記録から変わっていないかを確かめます。

**1. 実行の記録を見る** (実行がすべて終わると読めます)

```powershell
$job = gh run view <実行の ID> --json jobs --jq '.jobs[] | select(.name=="package") | .databaseId'
gh run view --job $job --log | Select-String 'Set up job.*(Image|Version|Included Software):'
```

画面では、実行のページの `package` のジョブ → `Set up job` → `Runner Image` を開きます。 次の 3 つを控えます。

- `Image:` の値 (例: `windows-2025-vs2026`)
- `Image:` の**次の行**の `Version:` の値 (それより前の `Version:` は別のものです)
- `Included Software:` のリンク

**2. リンクの先の一覧を開く**

記録には Visual Studio と Windows SDK の版そのものは出ないので、リンクの先の一覧で調べます。

| 調べること | 一覧の場所 |
| --- | --- |
| Visual Studio の製品と年の版 | `Visual Studio <製品> <年>` の見出しの表 (例: `Visual Studio Enterprise 2026`、版の番号 `18.13.12503.80`) |
| Windows SDK の版 | `Installed Windows SDKs` の一覧 (例: `10.0.26100.0`) と、表の `Windows Software Development Kit` の行 (例: `10.1.26100.9457`) |

`Installed Windows SDKs` に版が複数並ぶときは、Rust のリンクの仕組みが選ぶ版を使います。 このリポジトリの rustc 1.100.1 は、探し方に [find-msvc-tools 0.1.11](https://docs.rs/crate/find-msvc-tools/0.1.11/source/src/find_tools.rs) を使い、C ランタイムの `libucrt.lib` は、`Windows Kits\10\Lib\` の下の `ucrt` のフォルダがある `10.` で始まる版のうち、番号がいちばん新しいものから取ります。 `rust-toolchain.toml` の版を変えた後などで、どれが使われるか決めきれないときは、並ぶ版のすべての条項を確かめます。

**3. ADR 0052 と比べる**

- 版: ADR 0052 の `#### 確かめた版` の表の、GitHub の `windows-latest` か `windows-2025` の行と比べます (`windows-2022` の行は、`onnxruntime.dll` を作るときのものです)。 比べるのは、Visual Studio の製品と年の版 (例: `Enterprise 2026`) と、Windows SDK の版 (例: `10.0.26100.0`) です。
- 条項: ADR 0052 の `#### 条件と出典` の下に挙げた文書で読みます。
  - Visual Studio: 使われた製品のライセンスのページから文書を取り、ファイルの名前 (ADR に `Last Updated` の日付があれば、日付も) が ADR の記録と同じかを見ます。 `Distributable Code` の節を読み、ADR の表の条件と比べます。
  - Windows SDK: その版の SDK が入っているパソコンの `C:\Program Files (x86)\Windows Kits\10\Licenses\<版>\sdk_license.rtf` の `Distributable Code` の節を、ADR の表の条件と比べます。

**4. 違いがあったとき**

- 版が記録と違うか、条項が変わっていたら、公開の作業を止めます。 ADR 0052 と、ライセンスの一覧の文 ([licenses/ms-c-runtime.txt](../licenses/ms-c-runtime.txt)。 直したら `pwsh scripts/update-license-notices.ps1` で一覧を作り直す) を見直します。
- 条件が増えていたら、設計ステージに戻します。

**5. 記録する**

変わっていなくても、調べた版と結果を、公開の準備の Issue に書きます。

```markdown
## ビルドに使われた版 (試しの実行)

- 確かめた日:
- 実行の ID:
- Image と Version:
- Visual Studio (製品と年の版、番号):
- Windows SDK の版:
- ADR 0052 の版との比べ: 同じ / 違う (内容)
- 条項: 変わっていない / 変わった (内容)
```

### 試しの実行の成果物を消す

**5 の実機での確認が終わってから**消します。 成果物の中の ZIP は本番の配布物と同じ名前なので、残すと取り違えるおそれがあります。

```powershell
gh api "repos/{owner}/{repo}/actions/runs/<実行の ID>/artifacts" --jq '.artifacts[] | [.id, .name] | @tsv'
gh api -X DELETE "repos/{owner}/{repo}/actions/artifacts/<成果物の ID>"
```

`{owner}/{repo}` は、書いたままにします (`gh` が置き換えます)。 1 つ目の行の最初の数が、成果物の ID です。 消した後に 1 つ目をもう一度実行して、何も出なければ成功です。 画面では、実行のページの `Artifacts` のごみ箱の印で消します。 試しの実行を何回かしたときは、どの実行の成果物も消します。

あわせて、手元に取った試しの ZIP も消します。 ブラウザーでダウンロードした `package.zip` とそれを展開したもの、`gh run download` で取ったファイル、手元で作った `dist/` の ZIP と `.sha256` です。 ほかのパソコンや仮想の環境に取ったものは、そこで消します。

## 5. 実機での確認

**行う人**: 人

4 の GitHub の試しの実行の成果物を、確かめるパソコンのブラウザーでダウンロードして使います。 成果物のダウンロードには、GitHub へのサインインが要ります。

| 確かめること | 見る所 |
| --- | --- |
| 手に入れ方 | ブラウザーでダウンロードし、エクスプローラーで展開する。 手元で作った ZIP や `gh` で取った ZIP では、ダウンロードしたという印が付かず、警告が出ないことがある |
| 開発用のツールが入っていない Windows での起動 | 追加の部品を求められず、黒い窓が出ずに開く。 日本語が正しく出る |
| 警告 | 出た文と、開くまでの操作が、最初に読む説明と合う |
| アイコンとプロパティ | ファイル、ウィンドウ、タスクバー |
| 音源の読み込みから書き出しまで | カラオケと歌の読み込み、自動補正、再生、WAV の書き出し。 書き出した WAV を、別のアプリで再生する |
| ウイルス対策ソフトの反応 | ZIP と実行ファイルを、Windows の標準の対策ソフトで調べる。 開いたときと、書き出したときに止められない |
| 新しい版への替え方 | 前の版の設定、ウィンドウの配置、自動保存、最近使ったプロジェクトの一覧がある状態で、新しいフォルダから開くと残っている |
| ボーカル分離のモデルのウィンドウ | アプリを起動して、「設定」メニューの「ボーカル分離のモデル…」を開く。 黒い窓が出ず、注意の文と、蒸留版と本家版の作者・ライセンス・ダウンロード元、「ダウンロード」が表示される。 起動してから最初に開くと `vox-separator.exe probe` で GPU を調べるので、GPU の専用メモリが 6 GB 以上の PC では、少し待つと本家版を選べることも見る |
| ボーカルの分離 | `vox-separator.exe` が入る版では、下の「ボーカルの分離の確認」をする |

- 警告の文や操作が説明と違ったときは、[packaging/readme.txt](../packaging/readme.txt) の文を直します (準備の PR)。
- 「違った」があったときや、直しが要るときは、9 の「タグを付ける前」のとおりに直して、やり直します。 直さずに既知の問題として公開するか、設計ステージに戻すかは、ユーザーが決めます (ウイルス対策ソフトが止めたときは、下の決まりに従います)。
- 最初の公開では前の版がないので、「新しい版への替え方」は、同じ ZIP を別のフォルダに展開して開き、残っていることを見ます。
- ZIP を別のパソコンや仮想の環境にコピーすると、ダウンロードしたという印がなくなることがあります。 「手に入れ方」と「警告」は、ブラウザーでダウンロードしたパソコンで確かめます。

### 確認の決まり

- 確かめた日、Windows の版 (`winver` の表示)、ZIP の照合用の値、結果を記録します。 パソコンの名前、アカウント名、パスは書きません。
- 音源は、[test-audio.md](test-audio.md) の方針に従います。
- **開発用のツールが入っていない Windows**: 別のパソコン、仮想マシン、Windows サンドボックスのどれかを使います。 仮想の環境で画面や音が出ないときは、アプリの問題と決めつけず、実際のパソコンで確かめます。 どれも用意できないときは、公開の作業を止め、ユーザーが決めます。 仮想マシンや Windows サンドボックスの中で成果物を取るときは、その中のブラウザーで GitHub にサインインします。
- **Windows 10 と 11**: 両方で確かめます。 片方しか用意できないときは、確かめていない方を記録し、その版の変更点に「Windows <10 か 11> では動作を確かめていません」と書きます。 それで公開するかは、ユーザーが決めます。
- **ウイルス対策ソフトが止めたとき**: 公開の作業を止めます。 誤りの報告をするか、作り方を変えるかを、ユーザーが決めます。 対策ソフトを切って使うように案内しません。
- **日本語のフォント**: 画面の日本語の文字は、`NotoSansJP-VF.ttf`、`YuGothM.ttc`、`meiryo.ttc`、`msgothic.ttc` のどれかを使います ([fonts.rs](../crates/vox-app/src/fonts.rs))。 どれもない Windows では日本語が出ません。 これは前からの制限なので、公開を止める理由にしません。

### 結果の書き方

次の形を、公開の準備の Issue に貼ります。 Windows の版 (10、11) ごとに 1 つ使います。

```markdown
## 実機の確認の結果

- 確かめた日:
- Windows の版 (`winver` の表示):
- ZIP の照合用の値:
- 環境: 実際のパソコン / 仮想マシン / Windows サンドボックス

| 確かめること | 結果 (よい / 違った / 確かめていない) | 気づいたこと |
| --- | --- | --- |
| 手に入れ方 | | |
| 開発用のツールが入っていない Windows での起動 | | |
| 警告 | | |
| アイコンとプロパティ | | |
| 音源の読み込みから書き出しまで | | |
| ウイルス対策ソフトの反応 | | |
| 新しい版への替え方 | | |
| ボーカル分離のモデルのウィンドウ | | |
| ボーカルの分離 (組ごとの結果は、「ボーカルの分離の確認」の形で別に貼る) | | |
```

### ボーカルの分離の確認

**行う人**: 人

組ごとの終了コードと時間を見るために、展開した ZIP の `vox-separator.exe` を PowerShell から直接動かし (手順 1〜4)、その後で、アプリの画面から分離できることを確かめます (手順 5)。 直接動かすときのモデルは、アプリの画面でダウンロードしたものを渡します。 この項目のコマンドは、Windows に最初から入っている Windows PowerShell (5.1) でも動きます。 開発用のツールを入れていない Windows では、こちらを使います。

#### 確かめる組と環境

| 組 | `--model` | `--device` | GPU の専用メモリ |
| --- | --- | --- | --- |
| 蒸留版の CPU | `melband-roformer-distilled-1` | `cpu` | 使わない |
| 蒸留版の GPU | `melband-roformer-distilled-1` | `gpu` | 3 GB 以上が要る |
| 本家版の GPU | `melband-roformer-full-1` | `gpu` | 6 GB 以上が要る |

- 分離を確かめる Windows は、Windows 10 の 22H2 (10.0.19045) と Windows 11 です。 ほかの Windows は、分離の対象にしません ([ADR 0064](adr/0064-separator-package.md) の `### 古い Windows 10`)。
- 蒸留版の CPU は、Visual C++ のランタイムのない Windows 10 (22H2) と 11 で確かめます。 片方しか用意できないときは、上の「確認の決まり」のとおりです。
- GPU の 2 つの組は、GPU のある PC で確かめます。 GPU の組をランタイムのない環境で確かめていないときは、そのことを記録し、進めるかはユーザーが決めます。
- **仮想マシンと Windows サンドボックスでは、Windows 10 (22H2) と 11 のどちらも、蒸留版の CPU だけを確かめます。** ソフトウェアの GPU での計算は、数時間かかっても終わらないことがありました ([ADR 0058](adr/0058-onnxruntime-webgpu.md) の「確認 4 の実行」)。 `vox-separator` はソフトウェアの GPU と専用メモリの足りない GPU を使わないので、`--device gpu` は終了コード 4 で終わる作りですが、仮想マシンでは確かめていません。
- GPU のある PC で CPU の動きを確かめるときも、`--device cpu` を指定します。 本家版は CPU では動きません。
- 蒸留版の CPU は、メインメモリを 2 GB より多く使います。

#### 1. 準備

ZIP をブラウザーでダウンロードしてエクスプローラーで展開し、PowerShell を開いて次を実行します。 `<...>` は置き換えます。 同じウィンドウで、下の手順まで続けて実行します。

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$app = '<展開した中の utattemix.exe があるフォルダ>'
$song = '<分ける曲の WAV>'
$work = Join-Path $env:TEMP 'utattemix-separate'
$models = Join-Path $env:LOCALAPPDATA 'Utattemix\models'
New-Item -ItemType Directory -Force "$work\out" | Out-Null
$exe = Join-Path $app 'vox-separator.exe'
```

曲は [test-audio.md](test-audio.md) の方針に従います。 WAV は、モノラルかステレオにします。 音源とモデルは、リポジトリに入れません。

Visual C++ のランタイムがないことを確かめます。 ない環境では、4 行とも `False` が出ます。

```powershell
Test-Path "$env:SystemRoot\System32\vcruntime140.dll"
Test-Path "$env:SystemRoot\System32\vcruntime140_1.dll"
Test-Path "$env:SystemRoot\System32\msvcp140.dll"
Test-Path 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64'
```

#### 2. モデルを置く

展開した ZIP の `utattemix.exe` を起動し、「設定」メニューの「ボーカル分離のモデル…」で、確かめる組のモデルを選んで「ダウンロード」を押し、「ダウンロード済み」が出るまで待ちます (蒸留版は 219 MB、本家版は 464 MB)。 本家版は、GPU の専用メモリが 6 GB 以上の PC でだけ選べます。 アプリは、大きさと SHA-256 が合ったファイルだけを使える名前で置くので、下の SHA-256 の確認は要りません。

ファイルは `%LOCALAPPDATA%\Utattemix\models\<モデルの識別子>` に置かれます。 手順 1 の `$models` はその 1 つ上を指し、フォルダの名前は `--model` の値と同じなので、下のコマンドはこのフォルダをそのまま `--model-dir` に渡します。

画面を使わずに置くときは、次でダウンロードします (合わせて約 680 MB)。 画面のダウンロードが失敗してこちらを使うときは、失敗したことを記録します。 `curl` ではなく `curl.exe` と書きます。

```powershell
$models = Join-Path $work 'models'
New-Item -ItemType Directory -Force "$models\melband-roformer-distilled-1", "$models\melband-roformer-full-1" | Out-Null
$base = 'https://huggingface.co/musetric/mel-band-roformer-duality-student-onnx/resolve/741b477ba585290d0a5ca6310ad44230be544c62'
foreach ($name in 'duality_student_core_t1100.onnx', 'duality_student_core_t1100.onnx.data') {
    curl.exe --fail --location --output "$models\melband-roformer-distilled-1\$name" "$base/$name"
}
$base = 'https://huggingface.co/audiojs/mel-roformer/resolve/c1aba02c00a0bee852d6754fe6ede8164f90a4b3'
curl.exe --fail --location --output "$models\melband-roformer-full-1\mel-roformer.fp16.onnx" "$base/mel-roformer.fp16.onnx"
Get-ChildItem "$models\*\*" | ForEach-Object { '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name }
```

`curl.exe` で取ったときは、最後の行の値が、次と合うことを確かめます (正本は [design doc](superpowers/specs/2026-12-28-vocal-separation-design.md) の `### 契約: モデルの一覧`)。

| ファイル | SHA-256 |
| --- | --- |
| `duality_student_core_t1100.onnx` | `0198c50e408bf040522aa1b12042628e3218c61c958f06fdc9bb1aad9465a594` |
| `duality_student_core_t1100.onnx.data` | `d7bea7fae93748cbc210208b8b9728dc274e1cc9e0bdad852ad08294ee1c335b` |
| `mel-roformer.fp16.onnx` | `adcbbb826f12453fbb86652b503242d565a9c81cdef1bca2fe0e54752eba91ef` |

#### 3. 分離する

初めに、使う GPU を調べます。

```powershell
& $exe probe | Out-Host
$LASTEXITCODE
```

`{"adapter":{"dedicated_bytes":...,"name":"..."},"type":"gpu"}` の 1 行と `0` が出ます。 使える GPU がないときは、`adapter` が `null` です。

続けて、3 つの組を順に動かします。 GPU を使わない環境では、1 つ目だけを実行します。

```powershell
function Invoke-Separation($name, $model, $device) {
    $time = Measure-Command {
        & $exe separate --model $model --model-dir "$models\$model" --device $device --origin ('0' * 64) --input $song --vocals "$work\out\$name-vocals.wav" --instrumental "$work\out\$name-instrumental.wav" | Out-Host
    }
    "${name}: 終了コード $LASTEXITCODE、$([int]$time.TotalSeconds) 秒"
}
Invoke-Separation distilled-cpu melband-roformer-distilled-1 cpu
Invoke-Separation distilled-gpu melband-roformer-distilled-1 gpu
Invoke-Separation full-gpu melband-roformer-full-1 gpu
```

- 成功すると、進み具合の行 (`"type":"progress"`) の後に `{"type":"done"}` が出て、終了コードは `0` です。 `$work\out` にボーカルとカラオケの WAV ができるので、聴いて確かめます。
- 失敗すると、`"type":"error"` の行が出ます。 終了コードは、1 (その他)、2 (呼び方)、3 (モデル)、4 (GPU)、5 (入力)、6 (出力)、7 (DLL などの実行の部品) です。
- 出力のパイプ (`| Out-Host`) は外さないでください。 外すと、PowerShell は終わるのを待たず、終了コードも分かりません。

#### 4. 黒い窓が出ないことを見る

上の呼び方では、PowerShell のウィンドウを使うので、窓が出る形でも新しい窓は開きません。 次の呼び方で蒸留版の CPU をもう一度動かし、終わるまで黒い窓が出ないことを見ます。 最後に `0` が出れば、分離も成功しています。

```powershell
$arguments = "separate --model melband-roformer-distilled-1 --model-dir `"$models\melband-roformer-distilled-1`" --device cpu --origin $('0' * 64) --input `"$song`" --vocals `"$work\out\window-vocals.wav`" --instrumental `"$work\out\window-instrumental.wav`""
(Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -Wait).ExitCode
```

#### 5. アプリの画面から確かめる

手順 1〜4 の後に行います。 確かめる人のダウンロード済みのモデルは消さずに、アプリの保存先を空のフォルダに替えて、モデルがない状態を作ります。 アプリは、モデル、設定、自動保存などを、環境変数 `LOCALAPPDATA` のフォルダに置きます。 次で替える値は、その PowerShell と、そこから起動したアプリだけに効きます。 手順 1 の `$models` は替える前の値から決めているので、手順 1〜4 より先には替えません。 手順 5 の後に手順 1〜4 をやり直すときは、`LOCALAPPDATA` が替わったままなので、PowerShell を開き直します。

開いている Utattemix をすべて閉じてから、手順 1 と同じ PowerShell で次を実行します。 エクスプローラーから起動すると、いつもの保存先が使われるので、この手順では、起動し直すときも PowerShell から起動します。

前に使った `$work\appdata` が残っているときは、先に次で消します。 `$work` が空のままだと別の場所を指すので、手順 1 で `$work` を設定した後に実行します。

```powershell
Remove-Item -Recurse -Force "$work\appdata"
```

```powershell
$env:LOCALAPPDATA = Join-Path $work 'appdata'
& "$app\utattemix.exe"
```

PowerShell を開き直したときは、次の全部を実行して、値を設定し直してから起動します。

```powershell
$app = '<展開した中の utattemix.exe があるフォルダ>'
$work = Join-Path $env:TEMP 'utattemix-separate'
$env:LOCALAPPDATA = Join-Path $work 'appdata'
& "$app\utattemix.exe"
```

ガイドの「② もっと補正」を開いておきます。 どの分離でも、黒い窓が出ないことと、進み具合がステータス表示 (`ボーカルを分離しています: <トラック名> <n>%`) とガイドの ②-1 (`ボーカルを分離しています… <n>%`) に出ることを見ます。

GPU を使えない環境 (仮想マシンなど) では、次の 1 だけを行います。 蒸留版が CPU で動くので、結果は蒸留版の CPU の行に書きます。

1. **蒸留版の GPU (モデルがない状態から)**
   1. 「トラック」メニューの「オリジナル音源を読み込む…」で、手順 1 の曲を読み込みます。 「ボーカル分離のモデル」のウィンドウが開きます。
   2. 蒸留版が選ばれていることを見ます。 専用メモリが 6 GB 以上の GPU のある PC では、本家版が選べることも見ます (GPU を調べ終わるまで少し待ちます)。 次に「ダウンロード」を押します。 終わるとウィンドウが閉じ、分離が始まります。 本家版が選べなかったとき (GPU の調べに失敗していて、下のやり直しの文も出ずに、初めから CPU で動きます) と、②-1 に `GPU で分離できなかったため、CPU で分離しています… <n>%` が出たときは、蒸留版の GPU は「違った」とします。
   3. 名前の終わりが「（ボーカル）」と「（カラオケ）」の 2 本のトラックが、ミュートで加わります。 ミュートを外して聴きます。
   4. 「ファイル」メニューの「保存」で、`%TEMP%\utattemix-separate` (手順 1 の `$work`) に保存します。 アプリを閉じて起動し直し、「開く…」で開くと、分離は始まらず、同じ音が鳴ります。
2. **本家版の GPU**: 「設定」メニューの「ボーカル分離のモデル…」で本家版を選んで「ダウンロード」を押し、「ダウンロード済み」が出たらウィンドウを閉じます。 「解析」メニューの「ボーカルを分離し直す」を選びます。 2 本のトラックの音が替わり、トラックは増えません。 終わったら「保存」します。
3. **蒸留版の CPU**: アプリを閉じ、デバイス マネージャーで GPU を無効にして、蒸留版の下限 (専用メモリ 3 GB) に満たない GPU だけか、GPU がない状態にしてから起動し直します (アプリは、使える GPU を閉じるまで覚えています)。 専用メモリが 6 GB 以上の GPU のある PC では、「ボーカル分離のモデル」のウィンドウで本家版が選べないことを見ます。 保存したプロジェクトを開き、「解析」メニューの「ボーカルを分離し直す」を選びます。 本家版を選んだままでも、蒸留版で分離します。 終わったら聴きます。 **終わったら、GPU を有効に戻します。** この状態で画面が出ない PC では、上の「3. 分離する」の蒸留版の CPU の結果で代え、そのことを記録と完了の報告に書きます。

#### 6. 記録する

次の形を、Windows の版と環境ごとに 1 つ、公開の準備の Issue に貼ります (この項目を Issue #512 で確かめた分は、#512 のコメントに書きます。 #468 で確かめた分は、#468 のコメントに書きます)。 パソコンの名前、アカウント名、パス、曲名は書きません。

```markdown
## ボーカルの分離の確認の結果

- 確かめた日:
- Windows の版 (`winver` の表示):
- ZIP の照合用の値:
- 環境: 実際のパソコン / 仮想マシン / Windows サンドボックス
- Visual C++ のランタイム: ない / ある
- モデルの置き方: 画面でダウンロード / `curl.exe` (画面のダウンロードが失敗したときは、そのことも書く)
- `probe` の行:

| 組 | 終了コード | かかった時間 | 出力を聴いた結果 (よい / 違った / 確かめていない) | 気づいたこと |
| --- | --- | --- | --- | --- |
| 蒸留版の CPU | | | | |
| 蒸留版の GPU | | | | |
| 本家版の GPU | | | | |

- 黒い窓: 出ない / 出た / 確かめていない

| アプリの画面から | 結果 (よい / 違った / 確かめていない) | 気づいたこと |
| --- | --- | --- |
| 蒸留版の GPU (モデルがない状態から、ダウンロード、分離、保存、開き直し) | | |
| 本家版の GPU (分離し直し) | | |
| 蒸留版の CPU (分離し直し。 GPU を使えない環境では、ダウンロードから開き直しまで) | | |

- 画面からの分離の黒い窓: 出ない / 出た / 確かめていない
- 画面の進み具合 (ステータス表示とガイドの ②-1): 出る / 出ない / 確かめていない
- 蒸留版の CPU の確かめ方: 画面 / 画面が出ないので「3. 分離する」の結果で代えた
```

終わったら、アプリを閉じて `Remove-Item -Recurse -Force $work` を実行し、出力、`curl.exe` で取ったモデル、手順 5 の保存先とプロジェクト (そこにダウンロードしたモデルを含む) を消します。 手順 2 で画面からダウンロードしたモデルは、いつもの保存先に残ります。 要らなければ、エクスプローラーから起動したアプリで、ウィンドウの「削除」で消します。 前から持っていたモデルは消しません。

### 確認が終わった後

上の表の確認と、「ボーカルの分離の確認」の両方が終わってから、実装者 (AI) が、4 の「試しの実行の成果物を消す」を行います。 人は、確かめに使ったパソコンの `package.zip` と試しの ZIP を消します。 分離の確認でも同じ ZIP を使うので、先に消しません。

## 6. タグと下書き

**行う人**: PR のマージは実装者 (AI)。 タグは人

5 の結果がそろっていることを確かめてから始めます。 「違った」か「確かめていない」が残っている場合は、ユーザーがそのまま公開すると決めたときだけ進みます (決めたことを Issue に書き、「違った」は既知の問題として変更点に書きます)。 ウイルス対策ソフトが止めたときは、5 の決まりに従います。

タグを付けるのは、準備の PR をマージした main のコミットです。 実装者 (AI) が PR をマージした後、人が次の 2 つを、同じウィンドウで順に実行します。

枝から出すとき ([11. 公開済みの版の直しを、枝から出す](#11-公開済みの版の直しを枝から出す)) は、main のコミットではなく、**準備の PR をマージした枝のコミット**に付けます。 下の `v0.1.0` は、出す版のタグにします。 節 8 と 9 にも読み替えがあるので、先に節 11 の「タグと公開」を読みます。

**1 つ目: コミットを調べる**

```powershell
git fetch origin
$commit = gh pr view <準備の PR の番号> --json mergeCommit --jq .mergeCommit.oid
$commit
git log -1 --oneline "$commit"
```

40 文字の値と、準備の PR の題が出たときだけ、2 つ目に進みます。 エラーが出た、値が出ない、違う題が出たときは、ここで止めます。

**2 つ目: タグを付けて送る**

```powershell
if ("$commit" -match '\A[0-9a-f]{40}\z') {
    git tag v0.1.0 $commit
    if ((git rev-parse 'v0.1.0^{commit}') -eq $commit) {
        git push origin v0.1.0
    } else {
        Write-Error 'タグが $commit を指していないので、送らない'
    }
} else {
    Write-Error '$commit にコミットの値がないので、何もしない'
}
```

`$commit` が空のときは、何もせずにエラーを出します。 タグが `$commit` を指していないときは、送りません。

手元に同じ名前の古いタグがあって止まったとき (`tag 'v0.1.0' already exists` と出ます) は、9 の、タグだけがあるときの確認 (`gh release view v0.1.0` が `release not found`) をしてから、`git tag -d v0.1.0` で手元のタグを消して、2 つ目をやり直します。 GitHub にも同じ名前のタグがあるときは、9 の手順で GitHub のタグも消します。

- タグは 1 つだけを送ります。 4 つ以上をまとめて送ると、ワークフローが動きません。

タグを送ると、GitHub の上で検査とビルドが始まります。 全体で約 13 分かかります (2026-12-28 の手での実行の値。 タグでは測っていません)。

```powershell
gh run list --workflow release.yml --event push --limit 3
gh run watch <実行の ID>
```

送った直後は、一覧に前の実行だけが出ることがあります。 `BRANCH` の列が今回のタグ (`v0.1.0`) で、始まった時刻 (`AGE` の列) が今のものかを見ます。 出ていなければ、少し待ってから 1 行目をもう一度実行します。 今回の実行が出てから、その `ID` の値を使って 2 行目を実行します。

`verify`、`check / test-lib`、`check / lint-and-bin`、`check / test-integration`、`package`、`draft` の 6 つのジョブがすべて成功すると、下書きのリリースができます。 失敗したら、9 を見ます。

### 下書きの見方

- 画面: リポジトリの最初のページの右の `Releases` → `Draft` の印が付いた項目
- コマンド: `gh release view v0.1.0`

次がそろっていれば成功です。 下書きであること、題が `Utattemix 0.1.0`、説明が `CHANGELOG.md` の項目の本文、添付に `utattemix-0.1.0-windows-x64.zip` と `.sha256` のファイル (このほかの `Source code` は GitHub が自動で付けます)。

## 7. 下書きの ZIP での短い確認

**行う人**: 確認は人。 版の比べは実装者 (AI)

### 人が確かめること

1. 下書きの添付の ZIP と `.sha256` のファイルを、ブラウザーでダウンロードします。 試しの ZIP と同じ名前なので、新しい空のフォルダに入れます。
2. 照合用の値を比べます。 ダウンロードしたフォルダで、次を実行します。 `True` が出れば合っています。

```powershell
(Get-FileHash utattemix-0.1.0-windows-x64.zip -Algorithm SHA256).Hash -eq (Get-Content utattemix-0.1.0-windows-x64.zip.sha256).Split(' ')[0]
```

3. ZIP を展開して、`utattemix.exe` を起動します。
4. 「ヘルプ」メニューの「バージョン情報」の版が、公開する版と同じことを確かめます。
5. 音源を読み込んで再生し、「ファイル」メニューの「MIX 音源を書き出す…」で WAV を書き出します。

結果は、次の形で、公開の準備の Issue に書きます。 パソコンの名前、アカウント名、パスは書きません。 違ったものがあれば、公開せず、9 を見ます。

```markdown
## 下書きの ZIP の短い確認の結果

- 確かめた日:
- Windows の版 (`winver` の表示):
- ZIP の照合用の値:
- 照合用の値の比べ: 合った / 違った
- 起動: よい / 違った
- バージョン情報の版: 同じ / 違った
- 再生: よい / 違った
- WAV の書き出し: よい / 違った
- 気づいたこと:
```

### 版が試しの実行と同じかを確かめる

配る ZIP は、タグの push で改めてビルドされます。 その間に GitHub の実行環境が変わることがあるので、公開のボタンを押す前に、実装者 (AI) が確かめます。

- 調べ方は、4 の「ビルドに使われた版と条項を確かめる」と同じです。 `<実行の ID>` は、タグの実行のものにします。
- Visual Studio の製品と年の版、Windows SDK の版が、4 で記録した試しの実行の版と同じなら、そのまま進みます。
- 違えば、公開のボタンを押す前に、4 と同じ扱いにします。 条項も含めて ADR 0052 の記録と比べ、変わっていれば公開の作業を止めます。
- 調べた版と結果は、4 と同じ Issue に書きます。

```markdown
## ビルドに使われた版 (タグの実行)

- 確かめた日:
- 実行の ID:
- Image と Version:
- Visual Studio (製品と年の版、番号):
- Windows SDK の版:
- 試しの実行との比べ: 同じ / 違う (内容と、ADR 0052 と比べた結果)
```

## 8. 公開

**行う人**: 人

### 押す前に見る所

- 5 の結果が Issue にそろっている。 「違った」か「確かめていない」が残っている場合は、ユーザーがそのまま公開すると決めたことが Issue に書いてあり、「違った」は既知の問題として変更点に書いてある
- 7 の確認の結果と、版の比べの結果が Issue に書いてある
- 下書きの題、タグ (`v0.1.0`)、説明、2 つの添付が正しい
- `Set as latest release` にチェックがあり、`This is a pre-release` にチェックがない

公開した後は、タグもファイルも差し替えません。

### 公開する

`Releases` → 下書きの鉛筆の印 (`Edit`) → 中身を確かめて `Publish release`

### 押した後に見る所

GitHub にサインインしていないブラウザー (プライベート ウィンドウなど) で、[README](../README.md) の `入手方法` の `Releases` のリンクを開き、次を確かめます。

- いちばん新しい版が、公開した版になっている
- `utattemix-0.1.0-windows-x64.zip` と `.sha256` のファイルをダウンロードできる

## 9. うまくいかないとき

**行う人**: 原因を調べて直すのは実装者 (AI)。 下書きとタグを消すこと、タグを付け直すこと、公開は人

### タグを付ける前

4 や 5 で問題が見つかったときの戻り方です。

- 直しは、準備の PR で行います。 アプリの不具合など、準備の PR の範囲を超える直しは、別の Issue と PR で直して、準備の PR に取り込みます。
- ZIP の中身が変わる直し (アプリのコード、`packaging/readme.txt`、ライセンスの文書、版など) をしたら、4 の試しの実行からやり直し、5 も新しい ZIP で行います。 `build-package.ps1` など、ZIP の作り方が変わる直しも、こちらに入ります。
- `CHANGELOG.md` だけの直しは ZIP に入らないので、やり直しは要りません。
- ほかの、ZIP の中身が変わらない直し (テスト、ワークフロー、配布のスクリプトなど) は、5 のやり直しは要りません。 ワークフローか配布のスクリプトを直したときは、4 の試しの実行だけやり直します。

### 失敗した実行の見方

- 画面: `Actions` → `Release` → 失敗した実行 → 赤い印のジョブ (失敗した段は開いた状態で出ます)
- コマンド:

```powershell
gh run view <実行の ID>
gh run view <実行の ID> --log-failed
```

1 つ目は、ジョブごとの成否と、失敗の文 (`ANNOTATIONS`) を出します。 2 つ目の出力では、`##[error]` のある行を探します。

| 失敗したジョブ | 主な原因 |
| --- | --- |
| `verify` | タグと版が違う。 `Cargo.lock` が直っていない。 `CHANGELOG.md` に版の項目がない |
| `check / test-lib`、`check / lint-and-bin`、`check / test-integration` | CI と同じ検査 (フォーマット、lint、テスト、ライセンス) に落ちた |
| `package` | ビルドに失敗した。 ZIP の確認に落ちた (`NG` で始まる行) |
| `draft` | 同じタグのリリースが、下書きか公開済みですでにある。 下書きを作れなかった |

### タグを付けた後、公開の前

下書きとタグを消して直し、同じ版で付け直します。 通信の失敗などで直す所がないときも、下書きとタグを消してから、同じコミットに付け直します。

```powershell
gh release list
gh release view v0.1.0 --json isDraft --jq .isDraft
```

2 行目が `true` のときだけ、次を実行します。 確かめの問いに `y` と答えると、下書きとタグ (GitHub と手元の両方) を消します。

```powershell
gh release delete v0.1.0 --cleanup-tag
```

下書きができる前に失敗して、タグだけがあるときは、タグを消します。 先に、そのタグのリリースがないことを確かめます。

```powershell
gh release view v0.1.0
```

`release not found` と出たときだけ、次を実行します。 下書きが出たときは、上の手順で消します。 公開済みのリリースが出たときは、何も消しません。

```powershell
git push origin --delete v0.1.0
git tag -d v0.1.0
```

直すときは、PR で直してから付け直します。

- ZIP の中身が変わる直しは、直しの PR のブランチで 4 の試しの実行からやり直し、5 を新しい ZIP で行ってから、PR を main にマージして、6 に進みます。 `build-package.ps1` など、ZIP の作り方が変わる直しも、こちらに入ります。
- `CHANGELOG.md` だけの直しは、PR を main にマージして、6 に進みます。
- ほかの、ZIP の中身が変わらない直し (テスト、ワークフロー、配布のスクリプトなど) は、5 のやり直しは要りません。 PR を main にマージして、6 に進みます。 ワークフローか配布のスクリプトを直したときは、マージの前に、直しの PR のブランチで 4 の試しの実行だけやり直します。
- 6 では、`<準備の PR の番号>` を直しの PR の番号にします (出る題も、直しの PR のものになります)。 直す所がないときは、番号を変えずに 6 を行います。

- 同じタグの下書きが残っていると、やり直しても失敗します。 実行を途中で取り消したとき、時間の上限に達したときなどは、下書きが残ることがあります (ADR 0052 の「残りうるもの」)。 `gh release list` か `Releases` のページで確かめて、消します。

### 公開の後

**タグもファイルも差し替えません。** 上の消す手順は、公開したリリースには使いません。 直して、パッチを上げた版 (例: `0.1.0` → `0.1.1`) を、3 から改めて公開します。

main から公開できないときは、[11. 公開済みの版の直しを、枝から出す](#11-公開済みの版の直しを枝から出す) を見ます。

## 10. 公開の後

**行う人**: 実装者 (AI)

次の Phase へ進めるときは、別の Issue で PR を作ります。 [CLAUDE.md](../CLAUDE.md) の「現在の Phase」を変える PR では、README の開発状況とロードマップも同じ PR で直します。

## 11. 公開済みの版の直しを、枝から出す

**行う人**: 下の「順番と、行う人」の表のとおり。

公開済みの版の直しを、その版のタグから切った枝で公開する手順です。 ここに書いた違いのほかは、節 2〜9 のとおりに進めます。

- この節の「枝」は `release/<出す版>` のブランチです。 「PR のブランチ」は、枝から分かれて、枝への PR を出すためのブランチです。
- この節の例は、直す版が `0.1.0`、出す版が `0.1.1` です。 実際の版に置き換えます。
- 節 2〜9 の例の `0.1.0` と `v0.1.0` は、出す版 (`0.1.1`、`v0.1.1`) に読み替えます。 そのまま実行すると、公開済みの版を指してしまいます。

### 使う場面

- 公開済みの版に直しが要り、main からは公開できないとき (main に、まだ公開できない途中の機能があるときなど) に使います。 main から公開できるときは、今までどおり main から公開します。
- 枝で出すのは、直しだけの版 (パッチを上げる版) です。 機能を加えた版は、main から出します。
- 0.2.0 のための枝は切りません。 文書も実装も main に入れます。

### 順番と、行う人

| 順 | すること | 誰が |
| --- | --- | --- |
| 1 | 直しの Issue と、公開の準備の Issue を作る。 準備の Issue に、その版に入れる直しの Issue を並べる | 実装者 (AI) |
| 2 | 直しを main に入れる | 実装者 (AI) |
| 3 | 直す版のタグから枝を切る | 実装者 (AI) |
| 4 | 直しを枝に取り込む | 実装者 (AI) |
| 5 | 枝へ準備の PR を出す | 実装者 (AI) |
| 6 | 試しの ZIP を作り、実機で確かめる (節 4、5) | ZIP は実装者 (AI)、確認は人 |
| 7 | PR を枝にマージし、枝のそのコミットにタグを付ける (節 6) | マージは実装者 (AI)、タグは人 |
| 8 | 下書きの ZIP で短い確認をして、公開する (節 7、8) | 人 (版の比べは実装者 (AI)) |
| 9 | 変更点を main にも入れ、枝を消す | 実装者 (AI) |

枝を切ること、直しの取り込み、準備の PR、Issue を閉じること、公開の後の main への取り込み、枝を消すことは、実装者 (AI) が行います。 実機での確認、タグ、公開は、節 1 のとおり人が行います。

### 作業の場所

**行う人**: 実装者 (AI)

- main のチェックアウト (リポジトリの元のフォルダ) では、枝に切り替えません。 ほかの作業と共有しているためです。
- 枝への PR ごとに、PR のブランチの作業ツリー (同じリポジトリを別のフォルダに取り出したもの) を、`.claude/worktrees/` (git の対象外) に作ります。
- Claude Code の EnterWorktree の `name` は main から分かれるので、枝への PR には使いません。 `git worktree add` で作り、EnterWorktree の `path` で入ります。
- 手順は、main の `docs/release.md` を読みます。 タグから切った枝の `docs/release.md` には、この節がないことがあるためです。 作業ツリーの中では、次で読みます (1 行目は、日本語が化けないようにするためです)。

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
git fetch origin
git show origin/main:docs/release.md
```

### 直しを main に入れる

**行う人**: 実装者 (AI)

- 直しは、先に main へ、通常の Issue と PR で入れます。 その後に、枝への PR で同じ直しを取り込みます。 枝だけを直すと、次の版で同じ不具合が戻るためです。
- main に当たらない直し (main ではその機能がなくなったか、作りが変わって起きない) は、枝だけに入れます。 当たらない理由を Issue に書きます。

### 枝を切る

**行う人**: 実装者 (AI)

枝は、直す版の、最後に公開したタグから切ります。 例えば `0.1.1` は `v0.1.0` から、`0.1.2` は `v0.1.1` から切ります。 名前は `release/<出す版>` です。 手元のファイルは変えず、GitHub に直接作ります。

先に、同じ名前の枝がないことを確かめます。

```powershell
git fetch origin --tags
git ls-remote --heads origin release/0.1.1
```

2 行目で何も出ないときだけ、次に進みます。 何か出たら、その枝はすでにあるので、作り直さずに中身を確かめます。

```powershell
git push origin 'v0.1.0^{commit}:refs/heads/release/0.1.1'
git fetch origin
git rev-parse 'v0.1.0^{commit}' origin/release/0.1.1
```

成功すると、1 行目は `[new branch]` の行を出し、3 行目は同じ値を 2 つ出します。

### 直しを枝に取り込む

**行う人**: 実装者 (AI)

枝へも直接コミットせず、PR で入れます。 レビューも、main への PR と同じに行います。

main のチェックアウトのルートで、作業ツリーを作ります。 `<PR のブランチ>` は、新しく付ける名前です。 `--no-track` は、PR のブランチの送り先が `release/0.1.1` にならないようにするためです。

```powershell
git fetch origin
git worktree add --no-track -b <PR のブランチ> .claude/worktrees/<PR のブランチ> origin/release/0.1.1
gh pr view <main への PR の番号> --json mergeCommit --jq .mergeCommit.oid
```

成功すると、2 行目は `HEAD is now at` の行を出し、3 行目は直しが main に入ったコミットの値 (40 文字) を出します。

ここから先は、作った作業ツリーの中で実行します。 `<main のコミット>` は、上で出た 40 文字の値です。

```powershell
git cherry-pick -x <main のコミット>
git log --oneline origin/release/0.1.1..HEAD
```

- 成功すると、取り込んだコミットだけが一覧に出ます。
- 直しが 2 つ以上あるときは、main に入った順に取り込みます。
- ぶつかったら (`CONFLICT` と出ます)、直しに要る変更だけを残します。 枝にない main の機能を持ち込みません。 直したファイルを `git add` してから、`git cherry-pick --continue` を実行します。 やめるときは `git cherry-pick --abort` です。
- main に当たらない直しは、取り込む代わりに、この作業ツリーで直してコミットします。

PR を出します。

```powershell
git push -u origin <PR のブランチ>
gh pr create --base release/0.1.1 --title '<PR の題>' --body '<PR の本文>'
gh pr view <PR の番号> --json baseRefName --jq .baseRefName
```

`gh pr create` は、指定しないと main へ PR を出すので、`--base` を必ず付けます。 対話のない実行では、題と本文がないと失敗するので、両方を指定します。 中身は main への PR と同じように書きます。 空白を含むので引用符で囲みます。 単引用符 (`'`) なら、本文の `` ` `` や `$` がそのまま渡ります。 値の中の `'` は `''` と 2 つ重ねます。 3 行目が `release/0.1.1` を出せば成功です。 次の「枝への PR で、代わりに行うこと」を済ませてから、マージします。

```powershell
gh pr merge <PR の番号> --squash
```

マージした後は (準備の PR も同じ)、作業ツリーから出て、main のチェックアウトのルートで次を実行して片付けます。 EnterWorktree の `path` で入った作業ツリーは、ExitWorktree では消えないためです。 何も出なければ成功です。

```powershell
git worktree remove .claude/worktrees/<PR のブランチ>
```

### 枝への PR で、代わりに行うこと

**行う人**: 実装者 (AI)

| 違い | 代わりにすること |
| --- | --- |
| CI (`ci.yml`) は、main への PR でしか動かない | マージの前に、[CLAUDE.md](../CLAUDE.md) の `## 開発コマンドと規約` の検査を手元で通す。 加えて、下の確認の実行で、`check / test-lib`、`check / lint-and-bin`、`check / test-integration` の 3 つのジョブが成功したことを確かめる |
| main 以外へのマージでは、`Closes #<番号>` が Issue を閉じない | main への PR で閉じていない Issue (枝だけに入れた直しなど) だけを、マージの後に `gh issue close <Issue の番号>` で閉じる |

[実装ステージの規約](rules/workflow-2-implementation-stage.md) の手順 8 の `gh pr checks` による CI の確認は、枝への PR では、この確認の実行で代えます。

確認の実行は、次で始めます。 実行の ID の見方と終わりの待ち方は、節 4 の「GitHub で作る (手での実行)」と同じです。

```powershell
gh workflow run release.yml --ref <PR のブランチ>
```

実行は成果物 `package` を残します。 消し方は、節 4 の「試しの実行の成果物を消す」のとおりです。 消す時点は、PR によって違います。

- **直しを取り込む PR**: 版を上げる前なので、`package` の中の ZIP は、**公開済みの版と同じ名前** (例: `utattemix-0.1.0-windows-x64.zip`) です。 実機の確認には使いません。 3 つのジョブの成功を確かめたら、マージの前後を問わず、すぐに消します。
- **準備の PR**: 節 4 の試しの実行が、この確認を兼ねます。 成果物は、節 5 の実機の確認が終わってから消します。

実行の後に PR へコミットを足したら、実行し直します。 実行のコミットと PR の先頭のコミットが同じことを、次で確かめます。

```powershell
gh run view <実行の ID> --json headSha --jq .headSha
gh pr view <PR の番号> --json headRefOid --jq .headRefOid
```

同じ値が 2 つ出れば成功です。

### 準備の PR

**行う人**: 実装者 (AI)

直しをすべて枝に入れた後に、「直しを枝に取り込む」と同じ方法で作業ツリーを作ります。 節 2、3 のとおりに、版 (`0.1.1`)、`Cargo.lock`、`CHANGELOG.md` の項目、最初に読む説明を変えて、枝へ PR を出します。 PR の出し方とマージも同じコマンドで、`--base release/0.1.1` を必ず付けます。

節 3 の手順 2 では、Issue がすべて閉じたことに加えて、直しがすべて枝に入っていることも確かめます。 main へ入れた直しの Issue は main へのマージで閉じるので、閉じていることだけでは、取り込み漏れに気づけないためです。 準備の Issue に並べた直しの Issue の 1 件ごとに、枝への PR がマージ済みであることを、次の一覧と見比べます。

```powershell
git fetch origin
git log --oneline v0.1.0..origin/release/0.1.1
```

成功すると、枝に取り込んだコミットが一覧に出ます。 足りない直しがあれば、先に取り込みます。

準備の Issue は、この PR のマージでは閉じません。 節 7 までの記録を書き続け、公開の後に閉じます。

### タグと公開

**行う人**: PR のマージは実装者 (AI)。 タグと公開は人

次のように読み替えます。

- **節 1 の表の順 4**: 「main のそのコミットにタグを付ける」は、枝のそのコミットにタグを付けます。
- **節 6**: 「準備の PR をマージした main のコミット」は、「準備の PR をマージした枝のコミット」です。 `<準備の PR の番号>` は、枝への準備の PR の番号です。
- **節 9**: 「PR を main にマージ」(3 か所) は、枝へのマージです。 「直しの PR の番号」は、枝への PR の番号です (main への PR の番号を使うと、main のコミットにタグが付きます)。 準備の PR の後に見つかった直しも、「直しを main に入れる」のとおり、先に main へ入れます。
- **節 8**: もっと新しい版を公開済みのとき (例: `0.2.0` を公開した後に `0.1.2` を出す) は、`Set as latest release` のチェックを付けません。 押した後の「いちばん新しい版が、公開した版になっている」の確認は、新しい版 (`0.2.0`) のままであることの確認に替えます。

### 公開の後に行うこと

**行う人**: 実装者 (AI)

**1. 変更点を main にも入れる**

main から分かれた作業ツリーで、`CHANGELOG.md` にその版の項目を足し、main へ PR を出します。

- 文は、枝のものと同じにします。
- 置く場所は `## 未公開` の下で、版の新しい順です。 `0.2.0` を公開した後の `0.1.2` は、`0.2.0` の項目の下、`0.1.1` の項目の上に置きます。
- main の `Cargo.toml` の版は変えません。 main の次の公開で、節 2 のとおりに決めます。
- PR の本文に `Closes #<準備の Issue の番号>` を書きます。 マージすると、準備の Issue が閉じます。

PR を出す前に、作業ツリーの中で次を実行します。

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
git fetch origin --tags
git diff v0.1.1 -- CHANGELOG.md
pwsh scripts/changelog-entry.ps1 0.1.1
$LASTEXITCODE
```

`git diff` の差分 (`+` と `-` の行) にその版の項目が出なければ、文は枝のものと同じです。 `changelog-entry.ps1` は、節 3 の「手元で確かめる」のとおり、本文と `0` が出れば成功です。

**2. 枝を消す**

main への取り込みが済んだら、枝を消します。 次の直しは、タグから切り直します。 先に、枝のコミットがすべてタグに入っていることを確かめます。

```powershell
git fetch origin --tags
git log --oneline v0.1.1..origin/release/0.1.1
```

2 行目で何も出ないときだけ、次に進みます。 コミットが出たときは、消さずに、その中身が main に入っているかを調べます。

```powershell
git push origin --delete release/0.1.1
git ls-remote --heads origin release/0.1.1
```

2 行目で何も出なければ成功です。
