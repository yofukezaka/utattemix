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
- `build-package.ps1` を Ctrl+C で止めると、終了コードが 0 になることがあります。 止めたときは、終了コードで成功と判断しないでください (ZIP は残りません)。

### 配布のスクリプトやワークフローを変えたとき

次の 3 つは CI で流れません。 対象のスクリプトやワークフローを変えた PR では、手元で流します。 `test-package.ps1` は、`dist/` の ZIP を作り直します。 `test-release-workflow.ps1` は、Git Bash を開いて実行します (PowerShell から直接実行すると、`D1` から `D11` が `NG` になることがあります)。

```powershell
pwsh scripts/test-package.ps1
pwsh scripts/test-release-scripts.ps1
pwsh scripts/test-release-workflow.ps1
```

どれも、1 件ごとに `ok` (流さない件は `skip`) が出て、`NG` がなければ成功です。

### GitHub で作る (手での実行)

手での実行は、同じ ZIP を成果物として作るだけで、リリースは作りません。 準備の PR のブランチで動かします。

- 画面: リポジトリの `Actions` タブ → 左の一覧の `Release` → `Run workflow` → `Branch` で準備の PR のブランチを選ぶ → `Run workflow`
- コマンド:

```powershell
gh workflow run release.yml --ref <準備の PR のブランチ>
gh run list --workflow release.yml --event workflow_dispatch --limit 3
gh run watch <実行の ID>
```

2 行目で出る一覧の `ID` の列が、実行の ID です。 成功すると、`verify`、`check / check`、`package` の 3 つのジョブが成功し、`draft` のジョブは動きません (飛ばされます)。 全体で 10 分前後かかります (2026-12-23 の手での実行は約 8 分)。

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

- 版: ADR 0052 の `#### 確かめた版` の表の、GitHub の行と比べます。 比べるのは、Visual Studio の製品と年の版 (例: `Enterprise 2026`) と、Windows SDK の版 (例: `10.0.26100.0`) です。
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

## 5. 実機での確認

**行う人**: 人

4 の GitHub の試しの実行の成果物を、確かめるパソコンのブラウザーでダウンロードして使います。

| 確かめること | 見る所 |
| --- | --- |
| 手に入れ方 | ブラウザーでダウンロードし、エクスプローラーで展開する。 手元で作った ZIP や `gh` で取った ZIP では、ダウンロードしたという印が付かず、警告が出ないことがある |
| 開発用のツールが入っていない Windows での起動 | 追加の部品を求められず、黒い窓が出ずに開く。 日本語が正しく出る |
| 警告 | 出た文と、開くまでの操作が、最初に読む説明と合う |
| アイコンとプロパティ | ファイル、ウィンドウ、タスクバー |
| 音源の読み込みから書き出しまで | カラオケと歌の読み込み、自動補正、再生、WAV の書き出し。 書き出した WAV を、別のアプリで再生する |
| ウイルス対策ソフトの反応 | ZIP と実行ファイルを、Windows の標準の対策ソフトで調べる。 開いたときと、書き出したときに止められない |
| 新しい版への替え方 | 前の版の設定、自動保存、最近使ったプロジェクトの一覧がある状態で、新しいフォルダから開くと残っている |

- 警告の文や操作が説明と違ったときは、[packaging/readme.txt](../packaging/readme.txt) の文を直します (準備の PR)。
- 最初の公開では前の版がないので、「新しい版への替え方」は、同じ ZIP を別のフォルダに展開して開き、残っていることを見ます。
- ZIP を別のパソコンや仮想の環境にコピーすると、ダウンロードしたという印がなくなることがあります。 「手に入れ方」と「警告」は、ブラウザーでダウンロードしたパソコンで確かめます。

### 確認の決まり

- 確かめた日、Windows の版 (`winver` の表示)、ZIP の照合用の値、結果を記録します。 パソコンの名前、アカウント名、パスは書きません。
- 音源は、[test-audio.md](test-audio.md) の方針に従います。
- **開発用のツールが入っていない Windows**: 別のパソコン、仮想マシン、Windows サンドボックスのどれかを使います。 仮想の環境で画面や音が出ないときは、アプリの問題と決めつけず、実際のパソコンで確かめます。 どれも用意できないときは、公開の作業を止め、ユーザーが決めます。
- **Windows 10 と 11**: 両方で確かめます。 片方しか用意できないときは、確かめていない方を記録し、その版の変更点に「Windows <10 か 11> では動作を確かめていません」と書きます。 それで公開するかは、ユーザーが決めます。
- **ウイルス対策ソフトが止めたとき**: 公開の作業を止めます。 誤りの報告をするか、作り方を変えるかを、ユーザーが決めます。 対策ソフトを切って使うように案内しません。
- **日本語のフォント**: 画面の文字は、`YuGothM.ttc`、`meiryo.ttc`、`msgothic.ttc` のどれかを使います ([fonts.rs](../crates/vox-app/src/fonts.rs))。 どれもない Windows では日本語が出ません。 これは前からの制限なので、公開を止める理由にしません。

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
```

確認が終わったら、実装者 (AI) が、4 の「試しの実行の成果物を消す」を行います。

## 6. タグと下書き

**行う人**: PR のマージは実装者 (AI)。 タグは人

タグを付けるのは、準備の PR をマージした main のコミットです。 実装者 (AI) が PR をマージした後、人が次を実行します。

```powershell
git fetch origin
$commit = gh pr view <準備の PR の番号> --json mergeCommit --jq .mergeCommit.oid
git log -1 --oneline $commit
git tag v0.1.0 $commit
git push origin v0.1.0
```

3 行目で、準備の PR の題が出ることを確かめてから、4 行目に進みます。

- タグは 1 つだけを送ります。 4 つ以上をまとめて送ると、ワークフローが動きません。

タグを送ると、GitHub の上で検査とビルドが始まります。 全体で約 12 分かかります (2026-12-23 の試験)。

```powershell
gh run list --workflow release.yml --event push --limit 3
gh run watch <実行の ID>
```

`verify`、`check / check`、`package`、`draft` の 4 つのジョブがすべて成功すると、下書きのリリースができます。 失敗したら、9 を見ます。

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

- 7 の確認が済み、版の比べの結果が Issue に書いてある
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
| `check / check` | CI と同じ検査 (フォーマット、lint、テスト、ライセンス) に落ちた |
| `package` | ビルドに失敗した。 ZIP の確認に落ちた (`NG` で始まる行) |
| `draft` | 同じタグのリリースが、下書きか公開済みですでにある。 下書きを作れなかった |

### 公開の前: 直すものがないとき

通信の失敗などで、コードを直さなくてよいときは、同じ実行の失敗したジョブをやり直せます。 先に、下書きが残っていないかを一覧で確かめます。

```powershell
gh release list
```

`v0.1.0` の下書き (`Draft`) が残っていたら、消してからやり直します。 タグは残すので、`--cleanup-tag` は付けません。

```powershell
gh release view v0.1.0 --json isDraft --jq .isDraft
gh release delete v0.1.0
```

1 行目が `true` のときだけ、2 行目を実行します。 2 行目は、確かめの問いに `y` と答えると消します。 下書きがなくなったら、やり直します。

```powershell
gh run rerun <実行の ID> --failed
```

### 公開の前: 直すとき

下書きとタグを消して直し、同じ版で付け直します。

```powershell
gh release list
gh release view v0.1.0 --json isDraft --jq .isDraft
gh release delete v0.1.0 --cleanup-tag
```

2 行目が `true` のときだけ、3 行目を実行します。 3 行目は、確かめの問いに `y` と答えると、下書きとタグ (GitHub と手元の両方) を消します。

下書きができる前に失敗して、タグだけがあるときは、タグを消します。

```powershell
git push origin --delete v0.1.0
git tag -d v0.1.0
```

直しを PR で main に入れてから、6 の手順で付け直します (`$commit` は、直しの PR のマージのコミットにします)。

- 同じタグの下書きが残っていると、やり直しても失敗します。 実行を途中で取り消したとき、時間の上限に達したときなどは、下書きが残ることがあります (ADR 0052 の「残りうるもの」)。 `gh release list` か `Releases` のページで確かめて、消します。

### 公開の後

**タグもファイルも差し替えません。** 上の消す手順は、公開したリリースには使いません。 直して、パッチを上げた版 (例: `0.1.0` → `0.1.1`) を、3 から改めて公開します。

## 10. 公開の後

**行う人**: 実装者 (AI)

次の Phase へ進めるときは、別の Issue で PR を作ります。 [CLAUDE.md](../CLAUDE.md) の「現在の Phase」を変える PR では、README の開発状況とロードマップも同じ PR で直します。
