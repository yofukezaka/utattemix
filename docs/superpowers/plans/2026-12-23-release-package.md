# 配布する ZIP Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 1 つのコマンドで配布する ZIP を作り、別の 1 つのコマンドで、配ってよい中身かを確かめる。

**Architecture:** `build-package.ps1` がリリースのビルドをパスの置き換えつきで行い、.NET の `ZipArchive` で ZIP を作る。 `check-package.ps1` が ZIP を展開し、PE の表を自分で読んで確かめる。 置き換える 3 つの場所は、両方が使う `package-paths.ps1` の 1 か所で求める。

**Tech Stack:** PowerShell 7、cargo、.NET (`System.IO.Compression`)。 依存と外部の道具 (dumpbin など) は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f155-release-package.md` (Issue #285)、`docs/superpowers/specs/2026-12-22-phase3-release-design.md` の `### ZIP の中身と作り方`・`### 検査`

## Global Constraints

- 名前・中身・文字コード・照合用の値の形・失敗の条件は、上の 2 つの文書を正とする
- 版は vox-app の版 (`cargo metadata --no-deps`) から取り、引数で受け取らない。 ビルドは `cargo build --release -p vox-app --locked --target x86_64-pc-windows-msvc`。 `-p vox-app` は、ライセンスの一覧の数え方 (ADR 0051) と合わせるためで、`--workspace` にしない
- スクリプトは PowerShell 7 で、失敗したら 0 でない終了コードで終わる。 失敗の文に、することを書く
- リリースのプロファイル、アプリの機能・画面・保存形式は変えない
- 手元のパスとアカウント名を、コミットするもの・ログの見本に書かない
- 文書とコメントは日本語、識別子は英語。 テストの期待値はリテラルで書く
- コミットは `<種別>: <日本語の要約> (#285)`。 プッシュはしない。 タグとリリースは作らない

## `## 実装計画で決めること` への答え

- **PE の読み方**: バイト列から自分で読む。 `MZ` → `e_lfanew` → `PE\0\0` → PE32+ (`0x20B`) を確かめ、データの表の 1 番 (読み込み) と 13 番 (遅延読み込み) を、セクションの表で RVA からファイルの位置に直してたどる。 名前は ASCII。 範囲の外を指す、終わりの印がない、PE32+ でないときは、合格にせず失敗する。 遅延の表がない (RVA 0) のは正しい状態とする
- **置き換えた後の名前**: ユーザーのフォルダは `user`、`CARGO_HOME` は `cargo`、リポジトリのルートは `utattemix`。 この順に渡し、それぞれ `\` と `/` の 2 とおりを渡す
- **`--config` の渡し方**: `target.x86_64-pc-windows-msvc.rustflags=[...]` を、TOML の基本文字列 (`\` と `"` をエスケープ) で渡す。 空白を含むパスでも 1 つの引数になる
- **専用のターゲットのフォルダ**: `target/package`
- **ZIP の作り方**: `System.IO.Compression.ZipArchive` に UTF-8 を指定して作る。 日本語の名前の項目に、UTF-8 の印 (汎用のフラグの 11 ビット目) が立つことをテストで見る。 フォルダだけの項目は作らない
- **`cargo metadata` の文字コード**: `scripts/check-adr.ps1` と同じく、呼ぶ間だけ UTF-8 にして戻す
- **Z8 の「静的リンクなし」**: 設定を消さず、`--config` の配列の最後に `-C target-feature=-crt-static` を足したビルドで作る。 後の指定が効くので、親のフォルダの設定に左右されず、違いも 1 つになる
  - 実装で改めた: 後の指定は効かず、`+crt-static` が残る。 作り方は `docs/thoughts/2026-12-23-static-link-off-build.md` のとおり
- **古いものを消す順序**: (1) 版を取る → (2) その版の ZIP と `.sha256` を消す → (3) 環境変数 → (4) 元の文書 → (5) ビルド → (6) ZIP と照合用の値。 (2) の後のどこで失敗しても、`finally` で、その版の 2 つと作業用のものを消す。 版を取れないまま失敗したときは `/dist/` に触れず、残っている ZIP が今回のものでないことを出す
- **必ず入っている文字**: UTF-8 は `C:\Windows\Fonts` (`crates/vox-app/src/fonts.rs`)、UTF-16 は版の情報の `Utattemix` (`crates/vox-app/build.rs`)。 フォルダの場所を探すのと同じ関数で探す。 見つからなければ失敗する
- **探し方**: 大文字と小文字を区別しない。 `\`・`/`・`\\` (2 つ重ね) の 3 とおりと、UTF-8・UTF-16LE の 2 とおり。 ユーザーのフォルダの形は `[A-Za-z]:` の後に区切りと `Users` と区切り。 見つけたときは、場所の種類 (例: 「ユーザーのフォルダ」)・符号化・件数を出し、パスそのものは出さない
- **確かめ方**: `scripts/test-package.ps1` を作る。 (a) 偽の `cargo` を使う、ビルドの失敗の確認と、(b) 1 つの正しい ZIP から 1 か所だけ変えた ZIP の確認は、いつも流す。 (c) 実物を違う設定でビルドする 3 つは `-WithBuild` を付けたときだけ流す。 CI では流さない (f156 のワークフローは、本物の 2 つのスクリプトを流す)

| 検証項目 | 確かめるもの |
| --- | --- |
| Z1 | Task 1 の P1・P2、Task 2 の実機の確認 (起動) |
| Z2 | Task 1 の P2〜P4 |
| Z3 | Task 2 の実機の確認 |
| Z4 | Task 1 の P5 |
| Z5 | Task 1 の実物、Task 2 の C1 |
| Z6 | Task 1 の P6〜P10 |
| Z7〜Z10 | Task 2 の C1〜C16 |
| Z11 | Task 2 の実機の確認 |
| Z12 | Task 1・2 の文書とレビュー |

## Review Focus

- ユーザーのフォルダの名前に、空白・日本語・`'` がある: 置き換えも探し方も効く
- 環境変数の `CARGO_HOME` が、末尾に `\` のある形や `/` で書いた形: そろえてから使い、置き換えと検査の両方で同じ場所になる
- リポジトリを別のフォルダから呼ぶ (`pwsh <場所>/scripts/build-package.ps1`): 今いるフォルダでなく、スクリプトの場所からルートを決める
- `dist/` の古い ZIP が、ほかのアプリで開かれていて消せない: 古いものを新しいものと取り違えさせず、閉じるように出して失敗する
- 途中で Ctrl+C で止める: 作りかけの ZIP が、完成した名前で残らない

---

### Task 1: ZIP を作るスクリプト

**Files:**
- Create: `scripts/package-paths.ps1`、`scripts/build-package.ps1`、`scripts/test-package.ps1`、`packaging/readme.txt`
- Modify: `.gitignore`

**Interfaces:**
- Produces:
  - `scripts/package-paths.ps1` (ドットで読み込む): `Get-PrivatePaths -Root <ルート>` が、`Label` と `Path` を持つ 3 つを、広い順 (ユーザーのフォルダ、`CARGO_HOME`、ルート) に返す。 パスは絶対パスで、`\` に直し、末尾の区切りを除く
  - `pwsh scripts/build-package.ps1`: 成功したら `dist/utattemix-<版>-windows-x64.zip` と `.zip.sha256` ができ、最後の行に ZIP のパスを出す
  - `pwsh scripts/test-package.ps1 [-WithBuild]`: 1 件ごとに `P1 ok` / `P1 NG: 理由`。 1 つでも NG なら終了コード 1。 作業用のフォルダは自分が作ったものだけを消す

`packaging/readme.txt` は、feature doc の `### 最初に読む説明の全文` から、行頭の `> ` と `〔仮〕 ` を除いた全文とする。 UTF-8 (BOM なし) で置き、ZIP に入れるときに BOM と CRLF にする。

- [ ] **Step 1: `test-package.ps1` に P1〜P10 を書く**。 一時フォルダに `scripts/`・`packaging/`・`LICENSE.md`・`THIRD-PARTY-NOTICES.txt` の写しと、偽の `cargo` (PATH の先頭) を置いて流す

| 番号 | 条件 | 期待 |
| --- | --- | --- |
| P1 | 偽の版 9.8.7 で成功 | `utattemix-9.8.7-windows-x64.zip` と `.sha256` だけができる |
| P2 | 同上 | 項目は `utattemix-9.8.7-windows-x64/` の下の `utattemix.exe`・`はじめにお読みください.txt`・`LICENSE.txt`・`THIRD-PARTY-NOTICES.txt` の 4 つだけ。 日本語の名前に UTF-8 の印が立つ |
| P3 | 同上 | 3 つの文書が BOM と CRLF (単独の LF がない)。 LF にそろえると元と同じ。 元が CRLF でも LF でも同じ結果 |
| P4 | 同上 | `.sha256` が `<小文字 16 進 64 桁>  utattemix-9.8.7-windows-x64.zip` と LF の 1 行、BOM なしで、値が ZIP と合う |
| P5 | 同上 | 説明の 1 行目が `Utattemix 9.8.7`。 `{{`・`〔仮〕` がない。 `個別のお問い合わせは受け付けていません`・`Utattemix は無保証です。`・`%LOCALAPPDATA%\Utattemix` がある |
| P6 | `RUSTFLAGS` がある、`CARGO_ENCODED_RUSTFLAGS` がある、どちらもない | 失敗、失敗、成功。 失敗の文に変数の名前 |
| P7 | 元の文書 3 つを 1 つずつなくす | どれも失敗し、文書の名前が出る |
| P8 | 偽の `cargo build` が 1 で終わる、`cargo metadata` が 1 で終わる | 失敗 |
| P9 | P6〜P8 の失敗を、前に作った同じ版の 2 つがある状態とない状態で | どちらも、その版の 2 つと作りかけが残らない (`metadata` の失敗では、前のものに触れない)。 ほかの版の ZIP は消さない |
| P10 | 前に作った 2 つがある状態で、中身を変えて成功 | 両方が新しくなり、値が合う |
| P11 | 偽の `cargo` が受け取った引数を記録 | `--release -p vox-app --locked`、置き換えが 6 つで広い順、空白と日本語と `'` のある場所でも 1 つの引数のまま |

- [ ] **Step 2: 失敗を見る → `package-paths.ps1`・`build-package.ps1`・`packaging/readme.txt` を書く → 通す**
- [ ] **Step 3: `packaging/readme.txt` を、feature doc から機械的に取り出したものと比べて、同じことを確かめる**
- [ ] **Step 4: 本物で 1 回作り、かかった時間・大きさ・終了コードと、`Users` のパスの件数を報告に書く**
- [ ] **Step 5: `.gitignore` のコメントを直し、コミット** `build: 配布する ZIP を作るスクリプトを加える (#285)`

### Task 2: ZIP を確かめるスクリプトと、実機の確認

**Files:**
- Create: `scripts/check-package.ps1`
- Modify: `scripts/test-package.ps1`、`docs/adr/0052-release-distribution.md` (`### ZIP の中身` の節。 違いがあれば C ランタイムの節も)

**Interfaces:**
- Consumes: Task 1 の `Get-PrivatePaths` と `build-package.ps1`
- Produces: `pwsh scripts/check-package.ps1 <ZIP のパス>`。 合格は終了コード 0。 落ちたものをすべて出してから 1 で終わる。 展開は一時フォルダの新しいフォルダに行い、終わったら消す。 許す DLL と、決めた 4 つの名前は、このスクリプトの先頭の 1 か所に置く

- [ ] **Step 1: `test-package.ps1` に C1〜C16 を足す**。 C2 からは、正しい ZIP から 1 か所だけ変えたもので、当てはまる確認だけが落ちることを見る

| 番号 | ZIP | 期待 |
| --- | --- | --- |
| C1 | `build-package.ps1` が作ったもの | 合格 |
| C2 (`-WithBuild`) | 静的リンクなし | DLL で落ちる |
| C3 (`-WithBuild`) | パスの置き換えなし | フォルダの場所で落ちる |
| C4 (`-WithBuild`) | 開発用のビルド (パスの置き換えと静的リンクはあり) | サブシステムで落ちる |
| C5 | 文書が 1 つ足りない、空の文書が 1 つある | 落ち、名前が出る |
| C6 | 余分なファイルが 1 つ、フォルダが 2 つ、フォルダの名前が違う | 落ちる |
| C7 | ZIP とフォルダの名前の版だけが違う | 製品バージョンで落ちる |
| C8 | `.sha256` がない、値が 1 文字違う、名前が違う | 落ちる |
| C9 | `{{VERSION}}` が残る、BOM がない、LF がある | 落ちる |
| C10 | 実行ファイルの末尾に `D:\Users\x\` を UTF-8・UTF-16 で、`/` と `\\` の形でも足す | どれも落ちる |
| C11 | 末尾に `D:\Windows\Fonts`、`D:\Userspace\` を足す | 合格 |
| C12 | 文書に、3 つの場所のそれぞれを書く | どれも落ちる。 出力にパスそのものが出ない |
| C13 | 通常の表の DLL の名前を 1 つ、一覧にない名前に書き換える。 遅延の表でも同じ | 落ち、名前が出る |
| C14 | 読み込みの表の RVA を壊す、`MZ` を壊す、途中で切れた実行ファイル | 合格にならず失敗する |
| C15 | `KERNEL32.dll` の名前を許した別の名前にする、必ずある文字 (UTF-8・UTF-16) を消す | 検査が壊れているとして失敗する |
| C16 | 2 つの違いを同時に持つ | 両方が出る |

- [ ] **Step 2: 失敗を見る → `check-package.ps1` を書く → 通す**。 許す DLL は、本物が読み込むもののうち、Windows 10 に最初から入っていると Microsoft の文書などで確かめたものだけを並べる
- [ ] **Step 3: `-WithBuild` を含めて全部を流す**
- [ ] **Step 4: 実機の確認**。 `LOCALAPPDATA` を一時フォルダに変えた環境で行い、利用者の設定に触れない。 自分が起動したプロセスだけを ID で止める
  - 展開した実行ファイルが起動し、ウィンドウが出て、黒い窓が出ない
  - エクスプローラーの展開の仕組み (`Shell.Application` の `CopyHere`) で展開し、日本語の名前が化けない
  - 3 つの文書をメモ帳で開き、文字と改行が正しい (画像を残す)
  - 設定・自動保存・最近使ったプロジェクトの一覧がある状態で、別のフォルダに展開した ZIP から開き、3 つとも残っている
  - アプリに、更新を調べる通信の処理がないことを、依存とコードの検索で確かめる
- [ ] **Step 5: ADR 0052 の `### ZIP の中身` を書く** (中身、パスの置き換え、確認の決まり、許す DLL の足し方)。 C ランタイムの条件の満たし方を、実物 (一覧、プロパティ、ZIP) と照らす
- [ ] **Step 6: コミット** `build: 配布する ZIP を確かめるスクリプトを加える (#285)`
