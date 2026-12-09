# f002: ワークスペースと CI の基盤を作る (feature doc)

- 日付: 2026-12-09
- design doc: [2026-12-09-phase1-foundation-design.md](2026-12-09-phase1-foundation-design.md)
- 依存: なし

## 目的

Cargo ワークスペースと 6 つのクレートの骨組み、toolchain の固定、ライセンス検査、CI、ADR の書式と検査スクリプトを作り、空のウィンドウで起動するアプリを用意する。 CI の導入に合わせて、規約文書 ([workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md))、[CLAUDE.md](../../../CLAUDE.md)、[README.md](../../../README.md) を更新する。

## 割り当てた合意要件

「テスト対象」は、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 `cargo test` で検証できない項目 (構成・規約文書・CI) は、`## 受け入れ条件` の検証コマンドを対応するテストとする。

| 合意要件 | 本 doc の節 | テスト対象 | テスト |
| --- | --- | --- | --- |
| 1. 範囲 (含めない機能) | `## 範囲外` | 対象外 (範囲外) | なし |
| 2. 基盤 | `### ワークスペースとクレート`、`### toolchain`、`### ライセンス検査`、`### CI`、`### 規約文書・CLAUDE.md・README の更新` | 対象 | K1〜K7、K11、K12、G1 |
| 3. 依存を追加するたびに ADR (書式と検査スクリプトを作る。 本 feature で追加する依存の ADR を書く) | `### ADR の書式と検査スクリプト` | 対象 | K8、K9 |
| 9. 画面 (ウィンドウのタイトルと日本語のフォント。 design doc の `### 画面 (f003〜f005)` の 1 つ目の箇条) | `### アプリの起動` | 対象 | G2 (フォントの選択)、G3 (フォントの加え方)、K10 (タイトル) |
| 15. テスト手段 (egui_kittest を導入する。 合成信号だけを使う) | `### アプリの起動`、`## 受け入れ条件` | 対象 | G1 (egui_kittest を使う)、受け入れ条件 6 (音声ファイルを追加していない) |
| 16. 各 feature のマージ時点でアプリが起動できる | `### アプリの起動` | 分割と順序は対象外 (構成)。 起動できることは対象 | G1、K10 |

## 実装範囲

### ワークスペースとクレート

- リポジトリのルートに仮想マニフェストの `Cargo.toml` を置き、`crates/` の下に vox-model、vox-io、vox-render、vox-engine、vox-core、vox-app の 6 つのクレートを作る。 vox-app はバイナリクレート、ほかの 5 つはライブラリクレートとする
- ルートの `Cargo.toml` は `[package]` を持たない仮想マニフェストとし、`[workspace]` に `resolver = "3"` の行を、`[workspace.package]` に `edition = "2024"` の行と `rust-version` を書く
- 各クレートの `Cargo.toml` には、`edition.workspace = true` と `rust-version.workspace = true` を書いて継承し (継承しないと各クレートに効かないため必須とする)、`license = "MIT"` を literal で書く ([docs/tech-stack.md](../../tech-stack.md) の `## ライセンス`)
- ワークスペース内の依存は design doc の `### クレート構成と依存の向き` の表の範囲に限る。 本 feature では、vox-app は vox-core に依存する (この依存を作る)。 それ以外のワークスペース内の依存は作らなくてよい
- vox-model、vox-io、vox-render、vox-engine、vox-core は、本 feature では公開する型を持たない空のライブラリでよい

### toolchain

- ルートに `rust-toolchain.toml` を置き、`[toolchain]` の `channel` に、実装時点で確かめた最新の stable のバージョン番号そのものを `1.N.P` の形で書く (最新がパッチ版の `1.91.1` なら `"1.91.1"`、`1.92.0` なら `"1.92.0"`)。 `components` に `rustfmt` と `clippy` を含める
- `[workspace.package]` の `rust-version` を、`channel` と一致させる。 書き方は `"1.N"` (マイナー版まで) か、`channel` と同じ `"1.N.P"` のどちらかとする
- 「最新の stable」は、実装時点で https://static.rust-lang.org/dist/channel-rust-stable.toml の `[pkg.rust]` の `version` が示す版とし、K12 で確かめる

### ライセンス検査

- ルートに `deny.toml` を置き、`[licenses]` の `allow` に `MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0` の 7 つを含める
- この 7 つにないライセンスの依存が入る場合は、その依存を外す設定 (クレートの feature を無効にするなど) を優先する。 「外せる」とは、f002〜f007 の受け入れ条件と design doc が使う機能を失わずに外せることをいう。 外すと f002〜f007 の受け入れ条件か design doc が使う機能が失われる場合は「外せない」とし、失われる機能を ADR に書く。 ただし、GUI ライブラリの既定のフォント (`### アプリの起動` で、欧文の描画と、システムフォントが見つからないときに使うもの) は外さない。 既定のフォントのライセンスがこの 7 つにない場合は、外す設定を取らずに次の ADR の手順で扱う。 外せない場合と既定のフォントの場合に限り、ADR に判断を残し、その ADR に `- 許可に加えるライセンス: <識別子>` の行を書いてから `allow` に加える。 `<識別子>` は SPDX 識別子、または `LicenseRef-` で始まる識別子とする
- [docs/tech-stack.md](../../tech-stack.md) の `## ライセンス` の「使わない」区分 (GPL、AGPL、非商用限定、ライセンス不明) は、ADR を書いても `allow` に加えない。 その場合は、その依存か候補のクレートを替える。 「個別に判断」区分 (MPL-2.0、LGPL) を加える ADR には、配布形態と、そのライセンスが課す義務 (ソースの開示の範囲など) とその果たし方を書く
- `allow` には、`GPL-` または `AGPL-` で始まる識別子 (大文字・小文字を区別する。 `LGPL-` で始まる識別子はこれに当たらない) を書かない。 K4 で確かめる
- `deny.toml` には `exceptions` と `clarify` を、キー (`exceptions = ...`、`clarify = ...`) としても表 (`[[licenses.exceptions]]`、`[[licenses.clarify]]`) としても書かない。 特定のクレートだけに許可を足す設定と、ライセンスの判定を上書きする設定は使わず、許可はすべて `allow` で行う。 K4 で確かめる
- `deny.toml` の `[graph]` に `targets = ["x86_64-pc-windows-msvc"]` の行を書き、検査の対象をこのターゲットだけにする ([docs/tech-stack.md](../../tech-stack.md) の対象 OS は Windows x64 だけのため)。 K4 で確かめる
- `cargo deny check licenses` が成功する

### CI

`.github/workflows/ci.yml` を次の条件で作る。

- 契機は `main` への `push` と、`main` を対象とする `pull_request` とする。 どちらも `branches: [main]` の行で対象のブランチを指定し、どちらにも `paths-ignore` で `docs/**` を指定する ([workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の手順 8 の前提)
- ランナーは `windows-latest` とする
- toolchain は `rust-toolchain.toml` の指定に従って導入する。 ci.yml には toolchain のバージョンを書かず、cargo のコマンドより前に、引数なしの `rustup toolchain install` を実行するステップを置く
  - 根拠: rustup 1.29.3 (2026-11-02) の `rustup toolchain install` の help は "Install or update the given toolchains, or by default the active toolchain" であり、引数なしでは有効な (active) toolchain を導入する。 有効な toolchain は `rust-toolchain.toml` が決める。 同じ版の `rustup show` の help は "Show the active and installed toolchains or profiles" であり、toolchain を導入しないため使わない (オーケストレーターが確かめた結果)
- 最初のステップで `actions/checkout@v<メジャー版>` (`uses:` の行) によりリポジトリを取得する
- 次の 4 つのコマンドを、この文字列のまま 1 つずつのステップ (`run:` の行 1 つにコマンド 1 つ) で実行する
  1. `cargo fmt --all -- --check`
  2. `cargo clippy --workspace --all-targets -- -D warnings`
  3. `cargo test --workspace`
  4. `cargo deny check licenses`
- cargo-deny は `cargo install cargo-deny --locked --version <x.y.z>` で版を固定して導入する。 `<x.y.z>` は、実装時点で確かめた cargo-deny の最新版のうち、`rust-toolchain.toml` の toolchain でビルドできる版とする (版を固定しないと、cargo-deny の MSRV が上がったときに CI が通らなくなるため)

### ADR の書式と検査スクリプト

- `docs/adr/README.md` に ADR の書き方とテンプレートを置く。 書き方には、`deny.toml` の `allow` に 7 つ以外のライセンスを加える ADR では `- 許可に加えるライセンス: <識別子>` の行 (`<識別子>` は SPDX 識別子、または `LicenseRef-` で始まる識別子。 1 行に 1 つ) を書くこと (`### ライセンス検査`) を含める。 ADR のファイル名は `docs/adr/NNNN-<題を表す英小文字とハイフン>.md` (`NNNN` は 0001 からの 4 桁の連番) とする。 1 つの ADR で複数のクレートを扱ってよい
- テンプレートは次のとおりとする。 `### ` の 6 項目は [docs/tech-stack.md](../../tech-stack.md) の `## ライブラリ選定基準` の確認項目である

```markdown
# NNNN: <題>

- 日付: YYYY-MM-DD
- 対象クレート: <クレート名>, <クレート名>
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性
### メンテナンス状況
### ライセンス
### 処理速度と音質
### 既存ライブラリとの競合
### 未成熟・実験的な場合のリスクと撤退方法

## 決定
```

- 依存ではない判断 (design doc の `### tech-spec からの変更`) の ADR は `- 対象クレート: なし` と書く
- `scripts/check-adr.ps1` を作る。 PowerShell 7 で動き、次のとおりに振る舞う
  - 引数 `-AdrDirectory` (省略時は `docs/adr`) と `-Dependencies` (文字列の配列。 空の配列を与えた場合は依存なしとして扱う。 引数そのものを省略した場合だけ、 `cargo metadata --format-version 1 --no-deps` の出力から、ワークスペースの全パッケージの `dependencies` の `name` のうちワークスペースのパッケージ名でないものを重複なく集める。 通常・開発・ビルドの依存をすべて含む) を取る
  - `-AdrDirectory` の下の `*.md` (ただし `README.md` は読む対象から除く) から、`- 対象クレート: ` で始まる行を集め、その後ろを `,` で区切って前後の空白を除いたものを、ADR のあるクレート名とする
  - `-Dependencies` のうち ADR のあるクレート名に含まれないもの (比較は大文字・小文字を区別する) を、名前の昇順 (序数比較。 `[System.StringComparer]::Ordinal`) に 1 行ずつ出力し、最後の行に、1 つもなければ `True`、あれば `False` を出力する
- 本 feature で追加する依存 (候補: GUI の egui と eframe、GUI テストの egui_kittest) の ADR を書く

### アプリの起動

- `cargo run -p vox-app` で、タイトルが `Utattemix` のウィンドウが開く。 ウィンドウの中身は空でよい
- 日本語を表示するため、起動時に Windows のシステムフォントを読み込んで UI のフォントに加える。 フォントファイルは同梱しない。 `%WINDIR%\Fonts\` の下の次のファイルを上から順に読み、ファイルとして全バイトを読み取れた最初の 1 つを使う。 読み取りに失敗した候補 (ファイルがない、ディレクトリである、アクセスが拒否されたなど) は飛ばして次の候補へ進む。 すべて飛ばしたら、GUI ライブラリの既定のフォントのまま起動する (パニックしない)。 読み取れたバイト列のフォントとしての妥当性は検査せず、解析の失敗は扱わない
  1. `YuGothM.ttc`
  2. `meiryo.ttc`
  3. `msgothic.ttc`
- 探すフォルダはテストから与えられる作りにする (既定は `%WINDIR%\Fonts\`)
- 読み込んだフォントは、`system-jp` という名前で GUI ライブラリのフォント定義に登録し、Proportional と Monospace の 2 つの family の両方で、既定のフォントの後ろ (末尾) に加える (欧文は既定のフォントで描き、既定のフォントにない日本語の文字をこのフォントで描く)。 ttc は face 番号 0 を使う。 読み取れた候補がないときは、フォント定義を既定のまま変えない
- フォントの選択と読み込みは、`main` の中で、GUI ライブラリのイベントループを始める前 (ウィンドウを出す前) に行う (design doc の `### 画面 (f003〜f005)` が UI スレッドでファイルを読んでよいとする「ウィンドウを出す前の起動処理」に当たる)
- G1〜G3 のテストは、vox-app の `src` の中の `#[cfg(test)]` のモジュールに置く (vox-app はバイナリクレートで lib のターゲットを持たず (K11)、`tests/` から vox-app のコードを使えないため)

### 規約文書・CLAUDE.md・README の更新

#### workflow-2 手順 4

[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の手順 4 の 1 つ目の下位項目の行を、次のとおり置き換える。 ほかの行は変えない。

変更前:

```text
   - 実行するのは次の 4 つ。 `.github/workflows/ci.yml` を導入した後は、CI と同じ検査になるよう ci.yml を正本として本項を更新する
```

変更後:

```text
   - 実行するのは次の 4 つ。 `.github/workflows/ci.yml` が CI で実行する検査と同じであり、ci.yml を正本とする。 ci.yml の検査を変えるときは、同じ PR で本項も更新する
```

#### CLAUDE.md

[CLAUDE.md](../../../CLAUDE.md) の `## 開発コマンドと規約` の本文 (「Phase 1 開発時に実環境に基づいて追記する」で始まる 1 行) を、次の内容に置き換える。 見出しとほかの節は変えない。

```markdown
| 用途 | コマンド |
| --- | --- |
| ビルド | `cargo build --workspace` |
| 起動 | `cargo run -p vox-app` |
| フォーマット | `cargo fmt --all` (検査は `cargo fmt --all -- --check`) |
| lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| テスト | `cargo test --workspace` |
| ライセンス検査 | `cargo deny check licenses` |
| ADR の検査 | `pwsh scripts/check-adr.ps1` |

- CI (`.github/workflows/ci.yml`) はフォーマット・lint・テスト・ライセンス検査の 4 つを実行する。 ADR の検査は CI では実行しないため、依存を変えた PR では手元で実行する。
- 依存ライブラリを追加したら、`docs/adr/README.md` のテンプレートで ADR を書く。
- コミットメッセージは `<種別>: <要約>` の形で、要約を日本語で書く。 種別は `feat`、`fix`、`docs`、`refactor`、`test`、`ci`、`chore` から選ぶ。
```

#### README

[README.md](../../../README.md) の `## ビルド` の本文 (「Rust と egui/eframe で開発しています。」で始まる 1 行) を、次の内容に置き換える。 見出しとほかの節は変えない。

~~~markdown
Rust と egui/eframe で開発しています。 ビルドには Windows 10/11 (x64) と次のツールが必要です。

- [rustup](https://rustup.rs/) (Rust のバージョンは `rust-toolchain.toml` で固定しています。 リポジトリのフォルダで `rustup toolchain install` を実行すると、そのバージョンが導入されます)
- Visual Studio Build Tools の「C++ によるデスクトップ開発」

```powershell
cargo build --release -p vox-app
cargo run --release -p vox-app
```
~~~

### 用語

本 feature では [docs/glossary.md](../../glossary.md) に追記する用語はない。

## 受け入れ条件

1. `## テスト` の G1〜G3 を含む `cargo test --workspace` が成功し、出力の `test result:` の行に `FAILED` がなく、実行件数の合計が 1 件以上である
2. `## 検証コマンド` の K1〜K12 が、それぞれ書いた期待値を出力する
3. `## 境界の確認` の B1〜B24 (B1b、B1c、B5b、B8b、B10b〜B10d、B12b〜B12i、B15b、B15c、B17b、B17c、B19b、B19c を含む) が、それぞれ表に書いた期待値を出力する
4. f002 の PR で `.github/workflows/ci.yml` のワークフローが起動し、4 つの検査のステップがすべて成功する
5. [workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の手順 4 の 4 つの検査 (`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`) がローカルで成功する
6. リポジトリに音声ファイルを追加していない。 PowerShell 7 で `@(git diff --name-only origin/main...HEAD | Where-Object { $_ -match '(?i)\.(wav|flac|mp3|ogg|m4a|aac)$' }).Count` を実行し、出力が `0` である (拡張子は大文字・小文字を区別しない)

## テスト

`cargo test --workspace` で実行するテスト。 期待値は literal で書く。

| ID | 種類 | 入力・操作 | 期待値 |
| --- | --- | --- | --- |
| G1 | egui_kittest (vox-app) | アプリの状態を作り、3 フレーム描画する | パニックせずに終わる |
| G2 | 単体 (vox-app) | フォントの選択に、一時フォルダを探すフォルダとして与える。 一時フォルダに置くものは (a) 空のファイル `YuGothM.ttc`、`meiryo.ttc`、`msgothic.ttc` のすべて (b) 空のファイル `meiryo.ttc` と `msgothic.ttc` (c) 空のファイル `msgothic.ttc` だけ (d) 何も置かない (e) `YuGothM.ttc` という名前のディレクトリと、空のファイル `meiryo.ttc` | (a) `YuGothM.ttc` (b) `meiryo.ttc` (c) `msgothic.ttc` (d) なし (既定のフォントを使う。 パニックしない) (e) `meiryo.ttc` (読み取れない `YuGothM.ttc` を飛ばす) |

| G3 | 単体 (vox-app) | フォントの加え方の関数に、GUI ライブラリの既定のフォント定義と、(a) 読み取れたバイト列 `[0u8, 1, 2, 3]` (b) 読み取れた候補なし、を与える | (a) Proportional と Monospace の family のそれぞれで、最後の要素が `system-jp`、要素の数が既定の定義の同じ family の要素の数 + 1、最後の要素を除いた列が既定の定義の同じ family の列と同じ。 `system-jp` に登録したフォントのバイト列が `[0, 1, 2, 3]` で face 番号が `0` (b) Proportional と Monospace の family の列が既定の定義と同じで、登録したフォントの名前の集合が既定の定義と同じ (`system-jp` がない) |

G1〜G3 は vox-app の `src` の中の `#[cfg(test)]` のモジュールに置く (`### アプリの起動`)。 G2 のテストは、フォントを探すフォルダをテストから与え、選んだファイル名 (なければなし) を確かめる。 G3 の「既定の定義」は、テストの中で GUI ライブラリの既定のフォント定義の値を作って得る (vox-app の関数で求めない)。 空のファイルは 0 バイトを読み取れるため、読み取れた候補として扱う (フォントとしての妥当性は検査しない)。

## 検証コマンド

PowerShell 7 で、実装ブランチの作業ツリーのルートを現在のディレクトリにして実行する。 各コマンドの前に、同じセッションで次の前処理を 1 回実行する。

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
git fetch origin main
$meta = cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
function Test-Packages($packages) {
    $names = @($packages | ForEach-Object { $_.name } | Sort-Object)
    (($names -join ',') -ceq 'vox-app,vox-core,vox-engine,vox-io,vox-model,vox-render') -and (@($packages | Where-Object { $_.license -cne 'MIT' }).Count -eq 0)
}
function Test-InternalDeps($packages) {
    $allowed = @{ 'vox-model' = @(); 'vox-io' = @('vox-model'); 'vox-render' = @('vox-model'); 'vox-engine' = @('vox-model'); 'vox-core' = @('vox-model', 'vox-io', 'vox-render', 'vox-engine'); 'vox-app' = @('vox-core') }
    $bad = @(foreach ($p in $packages) { foreach ($d in @($p.dependencies | Where-Object { $_.name.StartsWith('vox-', [System.StringComparison]::Ordinal) })) { if ($allowed[$p.name] -cnotcontains $d.name) { "$($p.name)->$($d.name)" } } })
    $bad.Count -eq 0
}
function Test-AppDependsCore($packages) {
    @($packages | Where-Object { $_.name -ceq 'vox-app' } | ForEach-Object { @($_.dependencies) } | Where-Object { $_.name -ceq 'vox-core' }).Count -eq 1
}
function Test-RustVersion($packages) {
    (@($packages).Count -gt 0) -and (@($packages | Where-Object { [string]::IsNullOrEmpty([string]$_.rust_version) }).Count -eq 0)
}
function Test-Workspace([string[]]$rootLines, $packages) {
    $noPackage = -not ($rootLines -ccontains '[package]')
    $resolver = $rootLines -ccontains 'resolver = "3"'
    $edition = @($packages | Where-Object { $_.edition -cne '2024' }).Count -eq 0
    $badKind = @(foreach ($p in $packages) {
        $kinds = @(foreach ($t in $p.targets) { foreach ($k in $t.kind) { $k } })
        $want = if ($p.name -ceq 'vox-app') { 'bin' } else { 'lib' }
        $other = if ($p.name -ceq 'vox-app') { 'lib' } else { 'bin' }
        if (-not ($kinds -ccontains $want) -or ($kinds -ccontains $other)) { $p.name }
    })
    $noPackage -and $resolver -and $edition -and ($badKind.Count -eq 0)
}
function Test-LatestStable([string]$tc, [string]$channelToml) {
    $m1 = [regex]::Match($tc, '(?m)^channel\s*=\s*"(1\.\d+\.\d+)"\s*$')
    $m2 = [regex]::Match($channelToml, '(?s)\[pkg\.rust\][^\[]*?\bversion\s*=\s*"(\d+\.\d+\.\d+)')
    $m1.Success -and $m2.Success -and ($m1.Groups[1].Value -ceq $m2.Groups[1].Value)
}
function Test-OutsideSame([string[]]$old, [string[]]$new, [string]$heading) {
    $so = [array]::IndexOf($old, $heading); $sn = [array]::IndexOf($new, $heading)
    if (($so -lt 0) -or ($sn -ne $so)) { return $false }
    $eo = $old.Count; for ($x = $so + 1; $x -lt $old.Count; $x++) { if ($old[$x].StartsWith('## ', [System.StringComparison]::Ordinal)) { $eo = $x; break } }
    $en = $new.Count; for ($x = $sn + 1; $x -lt $new.Count; $x++) { if ($new[$x].StartsWith('## ', [System.StringComparison]::Ordinal)) { $en = $x; break } }
    $pre = (($old[0..$so]) -join "`n") -ceq (($new[0..$sn]) -join "`n")
    $post = (($old.Count - $eo) -eq ($new.Count - $en)) -and ((@($old | Select-Object -Skip $eo) -join "`n") -ceq (@($new | Select-Object -Skip $en) -join "`n"))
    $pre -and $post
}
function Test-LicenseLiteral([string[]]$lines) { $lines -ccontains 'license = "MIT"' }
function Test-Toolchain([string]$tc, [string]$ct) {
    $m1 = [regex]::Match($tc, '(?m)^channel\s*=\s*"1\.(\d+)\.(\d+)"\s*$')
    $m2 = [regex]::Match($ct, '(?m)^rust-version\s*=\s*"1\.(\d+)(\.\d+)?"\s*$')
    $patchOk = $m2.Success -and (($m2.Groups[2].Value -ceq '') -or ($m2.Groups[2].Value -ceq ('.' + $m1.Groups[2].Value)))
    $m1.Success -and $m2.Success -and ($m1.Groups[1].Value -ceq $m2.Groups[1].Value) -and $patchOk -and $tc.Contains('"rustfmt"') -and $tc.Contains('"clippy"')
}
function Test-DenyAllow([string]$text) {
    $m = [regex]::Match($text, '(?s)\[licenses\].*?allow\s*=\s*\[(.*?)\]')
    if (-not $m.Success) { return $false }
    $items = @([regex]::Matches($m.Groups[1].Value, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    @(@('MIT', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'Unicode-3.0') | Where-Object { $items -cnotcontains $_ }).Count -eq 0
}
function Test-DenyAllowAdr([string]$text, [string[]]$adrLines) {
    $m = [regex]::Match($text, '(?s)\[licenses\].*?allow\s*=\s*\[(.*?)\]')
    if (-not $m.Success) { return $false }
    $items = @([regex]::Matches($m.Groups[1].Value, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    $base = @('MIT', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'Unicode-3.0')
    @($items | Where-Object { ($base -cnotcontains $_) -and ($adrLines -cnotcontains ('- 許可に加えるライセンス: ' + $_)) }).Count -eq 0
}
function Test-DenyRules([string]$text) {
    $m = [regex]::Match($text, '(?s)\[licenses\].*?allow\s*=\s*\[(.*?)\]')
    if (-not $m.Success) { return $false }
    $items = @([regex]::Matches($m.Groups[1].Value, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    $noGpl = @($items | Where-Object { [regex]::IsMatch($_, '^A?GPL-') }).Count -eq 0
    $noException = -not [regex]::IsMatch($text, '(?m)^\s*(\[\[licenses\.(exceptions|clarify)\]\]|(exceptions|clarify)\s*=)')
    $target = [regex]::IsMatch($text, '(?s)\[graph\][^\[]*?\btargets\s*=\s*\[\s*"x86_64-pc-windows-msvc"\s*\]')
    $noGpl -and $noException -and $target
}
function Test-Ci([string]$text) {
    $need = @('docs/**', 'windows-latest')
    $runs = @('cargo fmt --all -- --check', 'cargo clippy --workspace --all-targets -- -D warnings', 'cargo test --workspace', 'cargo deny check licenses')
    $runOk = @($runs | Where-Object { -not [regex]::IsMatch($text, '(?m)^\s*-\s*run:\s*' + [regex]::Escape($_) + '\s*$') }).Count -eq 0
    $checkout = [regex]::IsMatch($text, '(?m)^\s*-\s*uses:\s*actions/checkout@v\d+\s*$')
    $deny = [regex]::IsMatch($text, '(?m)^\s*-\s*run:\s*cargo install cargo-deny --locked --version \d+\.\d+\.\d+\s*$')
    $push = [regex]::IsMatch($text, '(?m)^\s*push:\s*$')
    $pr = [regex]::IsMatch($text, '(?m)^\s*pull_request:\s*$')
    $branches = [regex]::Matches($text, '(?m)^\s*branches:\s*\[\s*main\s*\]\s*$').Count
    $ignore = [regex]::Matches($text, '(?m)^\s*paths-ignore:').Count
    $docs = [regex]::Matches($text, "(?m)^\s*-\s*'?docs/\*\*'?\s*$").Count
    $install = [regex]::IsMatch($text, '(?m)^\s*(-\s*)?run:\s*rustup toolchain install\s*$')
    $lines = $text -split [char]10
    $iInstall = -1; $iCargo = -1
    for ($k = 0; $k -lt $lines.Count; $k++) {
        if (($iInstall -lt 0) -and [regex]::IsMatch($lines[$k], '^\s*(-\s*)?run:\s*rustup toolchain install\s*$')) { $iInstall = $k }
        if (($iCargo -lt 0) -and [regex]::IsMatch($lines[$k], '^\s*(-\s*)?run:.*\bcargo ')) { $iCargo = $k }
    }
    $order = ($iInstall -ge 0) -and ($iCargo -ge 0) -and ($iInstall -lt $iCargo)
    $push -and $pr -and ($branches -ge 2) -and ($ignore -ge 2) -and ($docs -ge 2) -and $install -and $order -and $runOk -and $checkout -and $deny -and (@($need | Where-Object { -not $text.Contains($_) }).Count -eq 0)
}
$wf2Old = '   - 実行するのは次の 4 つ。 `.github/workflows/ci.yml` を導入した後は、CI と同じ検査になるよう ci.yml を正本として本項を更新する'
$wf2New = '   - 実行するのは次の 4 つ。 `.github/workflows/ci.yml` が CI で実行する検査と同じであり、ci.yml を正本とする。 ci.yml の検査を変えるときは、同じ PR で本項も更新する'
function Test-Wf2([string[]]$lines) { ($lines -ccontains $wf2New) -and -not ($lines -ccontains $wf2Old) }
function Get-Section([string[]]$lines, [string]$heading) {
    $s = [array]::IndexOf($lines, $heading)
    if ($s -lt 0) { return @() }
    $e = $lines.Count
    for ($x = $s + 1; $x -lt $lines.Count; $x++) { if ($lines[$x].StartsWith('## ', [System.StringComparison]::Ordinal)) { $e = $x; break } }
    @($lines[$s..($e - 1)])
}
function Test-ClaudeMd([string[]]$lines) {
    $sec = (Get-Section $lines '## 開発コマンドと規約') -join "`n"
    $need = @('`cargo build --workspace`', '`cargo run -p vox-app`', '`cargo fmt --all -- --check`', '`cargo clippy --workspace --all-targets -- -D warnings`', '`cargo test --workspace`', '`cargo deny check licenses`', '`pwsh scripts/check-adr.ps1`', '`<種別>: <要約>`')
    ($sec.Length -gt 0) -and -not $sec.Contains('Phase 1 開発時に実環境に基づいて追記する') -and (@($need | Where-Object { -not $sec.Contains($_) }).Count -eq 0)
}
function Test-Readme([string[]]$lines) {
    $sec = (Get-Section $lines '## ビルド') -join "`n"
    ($sec.Length -gt 0) -and -not $sec.Contains('ビルド手順は Phase 1 の開発で整え次第') -and $sec.Contains('cargo build --release -p vox-app') -and $sec.Contains('cargo run --release -p vox-app') -and $sec.Contains('rust-toolchain.toml')
}
```

期待値はすべて literal であり、本番コードの関数では計算しない。

### K1: 6 つのクレートがあり、すべて `license = "MIT"` である (合意要件 2)

```powershell
Test-Packages $meta.packages
Get-ChildItem crates/*/Cargo.toml | ForEach-Object { Test-LicenseLiteral (Get-Content -LiteralPath $_.FullName -Encoding utf8) }
Test-RustVersion $meta.packages
```

期待値: `True` が 8 行 (1 行目は `Test-Packages`、続く 6 行は 6 つのクレートの `Cargo.toml` のそれぞれ、最後の行は全パッケージの `rust_version` が空でないこと)。 `cargo metadata` は `license.workspace = true` を解決して `MIT` を返すため、`Test-Packages` だけでは継承で書いた場合を見分けられない。 2 つ目のコマンドで、各クレートの `Cargo.toml` に `license = "MIT"` の行が literal であることを確かめる

### K2: ワークスペース内の依存が許した範囲に収まる (合意要件 2)

```powershell
Test-InternalDeps $meta.packages
Test-AppDependsCore $meta.packages
```

期待値: `True` が 2 行 (2 行目は vox-app が vox-core に依存していること)

### K3: toolchain が番号で固定され、`rust-version` と一致する (合意要件 2)

```powershell
Test-Toolchain (Get-Content -LiteralPath rust-toolchain.toml -Encoding utf8 -Raw) (Get-Content -LiteralPath Cargo.toml -Encoding utf8 -Raw)
```

期待値: `True`

### K4: deny.toml の許可一覧が 7 つのライセンスを含み、それ以外のライセンスには ADR がある (合意要件 2)

```powershell
Test-DenyAllow (Get-Content -LiteralPath deny.toml -Encoding utf8 -Raw)
Test-DenyAllowAdr (Get-Content -LiteralPath deny.toml -Encoding utf8 -Raw) ([string[]]@(Get-ChildItem docs/adr/*.md | Where-Object { $_.Name -cne 'README.md' } | ForEach-Object { Get-Content -LiteralPath $_.FullName -Encoding utf8 }))
Test-DenyRules (Get-Content -LiteralPath deny.toml -Encoding utf8 -Raw)
```

期待値: `True` が 3 行。 2 行目は、`allow` の各項目が 7 つのどれかであるか、`docs/adr/` の `README.md` 以外のどれかの `.md` に `- 許可に加えるライセンス: <その項目>` と完全に一致する行があることを示す (`README.md` の書き方の例は ADR として数えない)。 3 行目は、`allow` に `GPL-` または `AGPL-` で始まる項目がなく、`exceptions` と `clarify` がなく、`[graph]` の `targets` が `["x86_64-pc-windows-msvc"]` であることを示す

### K5: ci.yml が 4 つの検査と契機・ランナーの条件を含む (合意要件 2)

```powershell
Test-Ci (Get-Content -LiteralPath .github/workflows/ci.yml -Encoding utf8 -Raw)
```

期待値: `True`

### K6: workflow-2 手順 4 が更新されている (合意要件 2)

```powershell
Test-Wf2 ([string[]]@(Get-Content -LiteralPath docs/rules/workflow-2-implementation-stage.md -Encoding utf8))
$o = [string[]]@(git show origin/main:docs/rules/workflow-2-implementation-stage.md)
$n = [string[]]@(Get-Content -LiteralPath docs/rules/workflow-2-implementation-stage.md -Encoding utf8)
($o.Count -eq $n.Count) -and (@(0..($o.Count - 1) | Where-Object { ($o[$_] -cne $n[$_]) -and ($o[$_] -cne $wf2Old) }).Count -eq 0)
```

期待値: `True` が 2 行 (2 行目は、置き換えた 1 行以外が変わっていないことを示す)

### K7: CLAUDE.md と README が更新されている (合意要件 2)

```powershell
Test-ClaudeMd ([string[]]@(Get-Content -LiteralPath CLAUDE.md -Encoding utf8))
Test-Readme ([string[]]@(Get-Content -LiteralPath README.md -Encoding utf8))
Test-OutsideSame ([string[]]@(git show origin/main:CLAUDE.md)) ([string[]]@(Get-Content -LiteralPath CLAUDE.md -Encoding utf8)) '## 開発コマンドと規約'
Test-OutsideSame ([string[]]@(git show origin/main:README.md)) ([string[]]@(Get-Content -LiteralPath README.md -Encoding utf8)) '## ビルド'
```

期待値: `True` が 4 行 (3 行目と 4 行目は、置き換えた節の本文以外の行 (見出しを含む) が origin/main と同じであること)

### K8: 追加した依存のすべてに ADR がある (合意要件 3)

```powershell
pwsh scripts/check-adr.ps1
```

期待値: 最後の行が `True` (その前に行がない)

### K9: ADR のテンプレートがある (合意要件 3)

```powershell
$t = Get-Content -LiteralPath docs/adr/README.md -Encoding utf8 -Raw
@('- 対象クレート: ', '### Windows 対応状況と Rust との互換性', '### メンテナンス状況', '### ライセンス', '### 処理速度と音質', '### 既存ライブラリとの競合', '### 未成熟・実験的な場合のリスクと撤退方法') | ForEach-Object { $t.Contains($_) }
```

期待値: `True` が 7 行

### K10: アプリが起動する (合意要件 16)

```powershell
cargo build -p vox-app
$p = Start-Process -FilePath cargo -ArgumentList @('run', '-p', 'vox-app') -PassThru
Start-Sleep -Seconds 60
$alive = -not $p.HasExited
$title = (Get-Process -Name vox-app -ErrorAction SilentlyContinue | Select-Object -First 1).MainWindowTitle
Get-Process -Name vox-app -ErrorAction SilentlyContinue | Stop-Process
$alive
$title
```

期待値: `cargo build` の出力の後に、`True` と `Utattemix` の 2 行 (60 秒は、1 行目のビルドの後に起動を待つ時間)

### K11: ワークスペースの構成 (合意要件 2)

```powershell
Test-Workspace ([string[]]@(Get-Content -LiteralPath Cargo.toml -Encoding utf8)) $meta.packages
```

期待値: `True` (ルートの `Cargo.toml` に `[package]` の行がなく `resolver = "3"` の行があり、全パッケージの edition が `2024`、vox-app が bin で、ほかの 5 つが lib)

### K12: toolchain が実装時点の最新の stable である (合意要件 2)

f002 の PR の作成時に 1 回実行する (その後に新しい stable が出ても、f002 の受け入れ条件としては再実行しない)。

```powershell
$tmp = New-TemporaryFile
Invoke-WebRequest -Uri https://static.rust-lang.org/dist/channel-rust-stable.toml -OutFile $tmp.FullName
$rel = Get-Content -LiteralPath $tmp.FullName -Encoding utf8 -Raw
Test-LatestStable (Get-Content -LiteralPath rust-toolchain.toml -Encoding utf8 -Raw) $rel
```

期待値: `True`

## 境界の確認

観点 7 の (c) に従い、合否の境界の両側を確かめる。 `## 検証コマンド` の前処理を実行した後に、literal の入力を判定の関数に渡す。 ファイルは書き換えない。

| ID | 実行するコマンド | 期待値 |
| --- | --- | --- |
| B1 | `Test-Packages @([pscustomobject]@{name='vox-app';license='MIT';dependencies=@()},[pscustomobject]@{name='vox-core';license='MIT';dependencies=@()},[pscustomobject]@{name='vox-engine';license='MIT';dependencies=@()},[pscustomobject]@{name='vox-io';license='MIT';dependencies=@()},[pscustomobject]@{name='vox-model';license='MIT';dependencies=@()},[pscustomobject]@{name='vox-render';license='MIT';dependencies=@()})` | `True` |
| B1b | (a) `Test-LicenseLiteral @('[package]', 'name = "vox-model"', 'license = "MIT"')` (b) `Test-LicenseLiteral @('[package]', 'name = "vox-model"', 'license.workspace = true')` | (a) `True` (b) `False` |
| B1c | (a) `Test-RustVersion @([pscustomobject]@{name='vox-app';rust_version='1.90'},[pscustomobject]@{name='vox-core';rust_version='1.90'})` (b) `Test-RustVersion @([pscustomobject]@{name='vox-app';rust_version='1.90'},[pscustomobject]@{name='vox-core';rust_version=$null})` | (a) `True` (b) `False` |
| B2 | B1 の入力の `vox-render` の `license` を `'MIT OR Apache-2.0'` にする | `False` |
| B3 | B1 の入力から `vox-render` を除く (5 クレート) | `False` |
| B4 | `Test-InternalDeps @([pscustomobject]@{name='vox-app';dependencies=@([pscustomobject]@{name='vox-core'})})` | `True` |
| B5 | `Test-InternalDeps @([pscustomobject]@{name='vox-app';dependencies=@([pscustomobject]@{name='vox-engine'})})` | `False` |
| B5b | (a) `Test-AppDependsCore @([pscustomobject]@{name='vox-app';dependencies=@([pscustomobject]@{name='vox-core'})})` (b) `Test-AppDependsCore @([pscustomobject]@{name='vox-app';dependencies=@()})` | (a) `True` (b) `False` |
| B6 | `Test-Toolchain (@('[toolchain]', 'channel = "1.90.0"', 'components = ["rustfmt", "clippy"]') -join [char]10) 'rust-version = "1.90"'` | `True` |
| B7 | B6 の `channel` を `"stable"` にする | `False` |
| B8 | B6 の `rust-version` を `"1.89"` にする | `False` |
| B8b | `Test-Toolchain (@('[toolchain]', 'channel = "1.91.1"', 'components = ["rustfmt", "clippy"]') -join [char]10) X` を、X が (a) `'rust-version = "1.91.1"'` (b) `'rust-version = "1.91"'` (c) `'rust-version = "1.91.0"'` で実行する | (a) `True` (b) `True` (c) `False` |
| B9 | `Test-DenyAllow '[licenses] allow = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0"]'` | `True` |
| B10 | B9 の一覧から `"Zlib", ` を除く (6 つ) | `False` |
| B10b | `$a = '[licenses] allow = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "MPL-2.0"]'` とし、(a) `Test-DenyAllowAdr $a @('- 許可に加えるライセンス: MPL-2.0')` (b) `Test-DenyAllowAdr $a @('- 許可に加えるライセンス: LGPL-3.0')` (c) `Test-DenyAllowAdr $a @()` (d) `Test-DenyAllowAdr '[licenses] allow = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0"]' @()` を実行する | (a) `True` (b) `False` (c) `False` (d) `True` |
| B10c | `$g = '[graph]' + [char]10 + 'targets = ["x86_64-pc-windows-msvc"]' + [char]10 + '[licenses]' + [char]10 + 'allow = ["MIT", X]'` の `X` を、(a) `"LGPL-3.0-only"` (b) `"GPL-3.0-only"` (c) `"AGPL-3.0-or-later"` (d) `"GPL-2.0-or-later"` にした文字列を作り、それぞれ `Test-DenyRules` に渡す | (a) `True` (`LGPL-` は「個別に判断」区分で、この判定では拒まない) (b) `False` (c) `False` (d) `False` |
| B10d | `$h = '[graph]' + [char]10 + 'targets = ["x86_64-pc-windows-msvc"]' + [char]10 + '[licenses]' + [char]10 + 'allow = ["MIT"]'` とし、(a) `Test-DenyRules $h` (b) `Test-DenyRules ($h + [char]10 + '[[licenses.exceptions]]' + [char]10 + 'crate = "foo"' + [char]10 + 'allow = ["MPL-2.0"]')` (c) `Test-DenyRules ($h + [char]10 + '[[licenses.clarify]]' + [char]10 + 'crate = "foo"')` (d) `Test-DenyRules ($h.Replace('allow = ["MIT"]', 'allow = ["MIT"]' + [char]10 + 'exceptions = []'))` (e) `Test-DenyRules ($h.Replace('targets = ["x86_64-pc-windows-msvc"]', 'targets = ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]'))` (f) `Test-DenyRules ($h.Replace('targets = ["x86_64-pc-windows-msvc"]' + [char]10, ''))` | (a) `True` (b) `False` (c) `False` (d) `False` (e) `False` (f) `False` |
| B11 | `Test-Ci ($ciLines -join [char]10)` (`$ciLines` は表の後のコードブロックで定める) | `True` |
| B12 | `Test-Ci (($ciLines[0..3] + $ciLines[5..6] + $ciLines[8..19]) -join [char]10)` (`docs/**` の 2 行がない) | `False` |
| B12b | `Test-Ci (($ciLines[0..7] + $ciLines[9..19]) -join [char]10)` (`pull_request` の `branches: [main]` の行がない) | `False` |
| B12c | `Test-Ci (($ciLines[0..13] + $ciLines[15..19]) -join [char]10)` (`rustup toolchain install` の行がない) | `False` |
| B12d | `Test-Ci (($ciLines[0..13] + @('      - run: rustup toolchain install stable') + $ciLines[15..19]) -join [char]10)` (引数で toolchain を指定している) | `False` |
| B12e | `Test-Ci (($ciLines[0..13] + $ciLines[15] + $ciLines[14] + $ciLines[16..19]) -join [char]10)` (`rustup toolchain install` の行と、最初に `cargo ` を含む `run:` の行 `cargo install cargo-deny --locked --version 0.18.3` を入れ替えた) | `False` |
| B12f | `Test-Ci (($ciLines[0..14] + @('      - run: cargo install cargo-deny --locked') + $ciLines[16..19]) -join [char]10)` (cargo-deny の版を固定していない) | `False` |
| B12g | `Test-Ci (($ciLines[0..12] + $ciLines[14..19]) -join [char]10)` (`actions/checkout` の行がない) | `False` |
| B12h | `Test-Ci (($ciLines[0..15] + @('      - run: cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings') + $ciLines[18..19]) -join [char]10)` (2 つのコマンドを 1 つの `run:` の行に書いた) | `False` |
| B12i | (a) `Test-Ci (($ciLines[0..6] + $ciLines[8..19]) -join [char]10)` (`pull_request` の `docs/**` の行だけがない) (b) `Test-Ci (($ciLines[0..3] + $ciLines[5..19]) -join [char]10)` (`push` の `docs/**` の行だけがない) | (a) `False` (b) `False` |
| B13 | `Test-Wf2 @($wf2New)` | `True` |
| B14 | `Test-Wf2 @($wf2Old)` | `False` |
| B15 | `Test-ClaudeMd @('## 開発コマンドと規約', 'Phase 1 開発時に実環境に基づいて追記する（ビルド・テスト・lint・フォーマットのコマンド、コーディング規約、コミットメッセージの書き方など）。', '## 目的')` (変更前の節) | `False` |
| B15b | `Test-ClaudeMd (@('## 開発コマンドと規約') + $claudeNew + @('## 目的'))` (f002 の置き換え後の節) | `True` |
| B15c | `Test-ClaudeMd (@('## 開発コマンドと規約') + @($claudeNew \| Where-Object { -not $_.Contains('cargo deny check licenses') }) + @('## 目的'))` (ライセンス検査のコマンドの行を欠く) | `False` |
| B16 | `$d = (New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid()))).FullName` で一時フォルダを作り、`Set-Content -LiteralPath (Join-Path $d '0001-gui.md') -Value '- 対象クレート: eframe, egui' -Encoding utf8` で `0001-gui.md` を作る。 `& ./scripts/check-adr.ps1 -AdrDirectory $d -Dependencies @('eframe', 'egui')` | `True` の 1 行 |
| B17 | B16 と同じフォルダで `& ./scripts/check-adr.ps1 -AdrDirectory $d -Dependencies @('eframe', 'egui', 'egui_kittest')` | `egui_kittest` と `False` の 2 行 |
| B17b | B16 と同じフォルダで `& ./scripts/check-adr.ps1 -AdrDirectory $d -Dependencies @('zeta', 'alpha')` | `alpha`、`zeta`、`False` の 3 行 (この順) |
| B17c | B16 と同じフォルダで `& ./scripts/check-adr.ps1 -AdrDirectory $d -Dependencies @('Eframe')` | `Eframe` と `False` の 2 行 (大文字・小文字を区別する) |
| B18 | B16 と同じフォルダで `& ./scripts/check-adr.ps1 -AdrDirectory $d -Dependencies @()` | `True` の 1 行 |
| B19 | `Test-Readme @('## ビルド', 'Rust と egui/eframe で開発しています。ビルド手順は Phase 1 の開発で整え次第、ここに記載します。', '## ドキュメント')` (変更前の節) | `False` |
| B19b | `Test-Readme (@('## ビルド') + $readmeNew + @('## ドキュメント'))` (f002 の置き換え後の節) | `True` |
| B19c | `Test-Readme (@('## ビルド') + @($readmeNew \| Where-Object { -not $_.Contains('cargo run --release -p vox-app') }) + @('## ドキュメント'))` (起動のコマンドの行を欠く) | `False` |
| B20 | `$wp = @([pscustomobject]@{name='vox-app';edition='2024';targets=@([pscustomobject]@{kind=@('bin')})},[pscustomobject]@{name='vox-core';edition='2024';targets=@([pscustomobject]@{kind=@('lib')})})` とし、(a) `Test-Workspace @('[workspace]', 'resolver = "3"') $wp` (b) `Test-Workspace @('[package]', '[workspace]', 'resolver = "3"') $wp` (c) `Test-Workspace @('[workspace]', 'resolver = "2"') $wp` (d) `Test-Workspace @('[workspace]', 'resolver = "3"') @([pscustomobject]@{name='vox-app';edition='2024';targets=@([pscustomobject]@{kind=@('lib')})})` (e) `Test-Workspace @('[workspace]', 'resolver = "3"') @([pscustomobject]@{name='vox-core';edition='2021';targets=@([pscustomobject]@{kind=@('lib')})})` | (a) `True` (b) `False` (c) `False` (d) `False` (e) `False` |
| B21 | (a) `Test-LatestStable 'channel = "1.92.0"' (@('[pkg.rust]', 'version = "1.92.0 (ded5c06cf 2025-12-08)"') -join [char]10)` (b) `Test-LatestStable 'channel = "1.91.1"' (@('[pkg.rust]', 'version = "1.92.0 (ded5c06cf 2025-12-08)"') -join [char]10)` | (a) `True` (b) `False` |
| B22 | (a) `Test-OutsideSame @('# A', '## X', 'old', '## Y', 'z') @('# A', '## X', 'new1', 'new2', '## Y', 'z') '## X'` (b) `Test-OutsideSame @('# A', '## X', 'old', '## Y', 'z') @('# A', '## X', 'new1', '## Y', 'z2') '## X'` | (a) `True` (b) `False` |
| B23 | `@(@('a/b.WAV', 'c/d.m4a', 'e/f.txt', 'g/wav.md') \| Where-Object { $_ -match '(?i)\.(wav\|flac\|mp3\|ogg\|m4a\|aac)$' }).Count` (受け入れ条件 6 の判定) | `2` |
| B24 | 実装ブランチの作業ツリーのルートで、`$e = (New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid()))).FullName` で空の一時フォルダを作り、`$out = @(& ./scripts/check-adr.ps1 -AdrDirectory $e)` (`-Dependencies` を省略) を実行して、`$out -ccontains 'egui_kittest'`、`@($out \| Where-Object { $_.StartsWith('vox-', [System.StringComparison]::Ordinal) }).Count`、`$out[-1]` を出力する | `True`、`0`、`False` の 3 行 (省略時は開発の依存 (egui_kittest) を含めて集め、ワークスペースのパッケージ (vox-) を含めない。 ADR がないため最後の行が `False`) |

表の中のコマンドの `\|` は、Markdown の表のための書き方であり、`|` と読み替えて実行する。

B11〜B12h で使う `$ciLines` は次の 20 行 (添字 0〜19) である。 15 行目 (添字 15) の `0.18.3` は境界の確認のための例であり、実際の ci.yml の版は `### CI` のとおり実装時点で決める。

```powershell
$ciLines = [string[]]@(
    'on:'
    '  push:'
    '    branches: [main]'
    '    paths-ignore:'
    "      - 'docs/**'"
    '  pull_request:'
    '    paths-ignore:'
    "      - 'docs/**'"
    '    branches: [main]'
    'jobs:'
    '  check:'
    '    runs-on: windows-latest'
    '    steps:'
    '      - uses: actions/checkout@v4'
    '      - run: rustup toolchain install'
    '      - run: cargo install cargo-deny --locked --version 0.18.3'
    '      - run: cargo fmt --all -- --check'
    '      - run: cargo clippy --workspace --all-targets -- -D warnings'
    '      - run: cargo test --workspace'
    '      - run: cargo deny check licenses'
)
```

B15b・B15c で使う `$claudeNew` と、B19b・B19c で使う `$readmeNew` は、`### 規約文書・CLAUDE.md・README の更新` の置き換え後の本文 (コードブロックの中身) を 1 行ずつ並べたものである。

~~~powershell
$claudeNew = [string[]]@(
    '| 用途 | コマンド |'
    '| --- | --- |'
    '| ビルド | `cargo build --workspace` |'
    '| 起動 | `cargo run -p vox-app` |'
    '| フォーマット | `cargo fmt --all` (検査は `cargo fmt --all -- --check`) |'
    '| lint | `cargo clippy --workspace --all-targets -- -D warnings` |'
    '| テスト | `cargo test --workspace` |'
    '| ライセンス検査 | `cargo deny check licenses` |'
    '| ADR の検査 | `pwsh scripts/check-adr.ps1` |'
    ''
    '- CI (`.github/workflows/ci.yml`) はフォーマット・lint・テスト・ライセンス検査の 4 つを実行する。 ADR の検査は CI では実行しないため、依存を変えた PR では手元で実行する。'
    '- 依存ライブラリを追加したら、`docs/adr/README.md` のテンプレートで ADR を書く。'
    '- コミットメッセージは `<種別>: <要約>` の形で、要約を日本語で書く。 種別は `feat`、`fix`、`docs`、`refactor`、`test`、`ci`、`chore` から選ぶ。'
)
$readmeNew = [string[]]@(
    'Rust と egui/eframe で開発しています。 ビルドには Windows 10/11 (x64) と次のツールが必要です。'
    ''
    '- [rustup](https://rustup.rs/) (Rust のバージョンは `rust-toolchain.toml` で固定しています。 リポジトリのフォルダで `rustup toolchain install` を実行すると、そのバージョンが導入されます)'
    '- Visual Studio Build Tools の「C++ によるデスクトップ開発」'
    ''
    '```powershell'
    'cargo build --release -p vox-app'
    'cargo run --release -p vox-app'
    '```'
)
~~~

## 範囲外

- 読み込み、波形、再生、トラックの設定、Undo/Redo、プロジェクト、自動保存 (f003〜f007)
- 小節・拍グリッド、テンポマップ、A/B 切替・左右振り分け比較、ピッチ編集エリア、書き出し、エフェクト (合意要件 1)
- vox-dsp、vox-analysis、vox-separator のクレート
- インストーラーとポータブル ZIP の作成
- [workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の手順 4 の 1 つ目の下位項目以外の行 (手順 8 の CI に関する記述を含む) の変更
