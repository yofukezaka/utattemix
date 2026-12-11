# ADR の検査の文字コードの切り替え 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `scripts/check-adr.ps1` が、コンソールの文字コードが 932 でも非 ASCII を含む `cargo metadata` の出力を読めるようにする (Issue #59)。

**Architecture:** `cargo metadata` の実行だけを `try` / `finally` で囲み、その間だけ `[Console]::OutputEncoding` を UTF-8 (BOM なし) にする。 `ConvertFrom-Json` 以降は戻した後に行う。

**Tech Stack:** PowerShell 7

**Spec:** [docs/superpowers/specs/2026-12-11-f027-check-adr-utf8.md](../specs/2026-12-11-f027-check-adr-utf8.md)、design doc [2026-12-11-phase1-small-leftovers-design.md](../specs/2026-12-11-phase1-small-leftovers-design.md)

## Global Constraints

- 引数 (`-AdrDirectory`、`-Dependencies`) とその意味、出力の形式 (ADR のないクレート名を序数比較の昇順に 1 行ずつ、最後の行に `True` か `False`)、`cargo metadata` が失敗したときに例外で終わること、先頭のコメントの使い方は変えない
- `-Dependencies` を渡したときは `cargo metadata` を実行せず、文字コードに触れない
- リポジトリのクレートに日本語の `description` を足さない。 検証用のクレートは一時フォルダに作る

## Review Focus

- `cargo metadata` が終了コード 0 以外で終わったとき、`throw` より前に文字コードが戻っていること (V1 の `T2-failure`)
- `cargo` が見つからないなど、実行で例外が出たときも `finally` で戻ること (`try` の中で `cargo` を呼ぶことで満たす。 検証は V1 の失敗のケースで代える)
- `ConvertFrom-Json` が戻した後の文字コードで動くこと (UTF-8 にしたまま後続を実行しない)

## 実装計画で決めること への答え

| 項目 | 決定 |
| --- | --- |
| 一時クレートの作り方と、`cargo metadata` を失敗させる方法 | 一時フォルダ (`[IO.Path]::GetTempPath()` の下の `check-adr-verify-<guid>`) に、`description = "テスト用の部品"` と依存 `beta-dep = "1"`・`alpha-dep = "1"` を持つ `ok` クレートを作る (`--no-deps` は依存を解決しないため、実在しないクレート名でよい)。 失敗させる側は、`package.name` のない `Cargo.toml` を置いた `bad` フォルダとする。 `-AdrDirectory` には存在しないフォルダを渡し、依存のすべてを ADR なしにする |
| 文字コードを 932 にして実行し、後の文字コードを読む方法 | 新しい `pwsh -NoProfile -File` のプロセスで V1 の検証スクリプトを動かし、その中で `[Console]::OutputEncoding` を設定して同じプロセスで `& <check-adr.ps1>` を呼び、呼んだ後の `[Console]::OutputEncoding.CodePage` を読む |
| T1・T2 を確かめる手段、置き場所 | 下の V1 の検証スクリプトを、作業ツリーの外 (一時フォルダかスクラッチパッド) に保存して実行する。 リポジトリには置かない (これまでの check-adr.ps1 の検証と同じく、計画の検証コマンドで確かめる) |
| UTF-8 の値と戻す処理 | `[System.Text.UTF8Encoding]::new($false)`。 `$previous = [Console]::OutputEncoding` を覚え、`try { $json = cargo metadata ...; $exitCode = $LASTEXITCODE } finally { [Console]::OutputEncoding = $previous }` の後に終了コードを判定して `throw` し、`ConvertFrom-Json` を呼ぶ |

## 検証コマンド

V1: 次のスクリプトを作業ツリーの外に `verify-check-adr.ps1` として保存し、`pwsh -NoProfile -File <保存先> -Script (Resolve-Path scripts/check-adr.ps1).Path` をリポジトリのルートで実行する。

```powershell
#Requires -Version 7
param([Parameter(Mandatory)][string]$Script)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ("check-adr-verify-" + [guid]::NewGuid())
$ok = Join-Path $root 'ok'
$bad = Join-Path $root 'bad'
$noAdr = Join-Path $root 'no-adr'
New-Item -ItemType Directory -Path (Join-Path $ok 'src'), $bad | Out-Null
$utf8 = [System.Text.UTF8Encoding]::new($false)
[IO.File]::WriteAllText((Join-Path $ok 'Cargo.toml'), @"
[package]
name = "adr-probe"
version = "0.0.0"
edition = "2021"
description = "テスト用の部品"

[dependencies]
beta-dep = "1"
alpha-dep = "1"
"@, $utf8)
[IO.File]::WriteAllText((Join-Path $ok 'src/lib.rs'), '', $utf8)
[IO.File]::WriteAllText((Join-Path $bad 'Cargo.toml'), "[package]`ndescription = `"テスト用の部品`"`n", $utf8)

$cp932 = [System.Text.Encoding]::GetEncoding(932)
function Invoke-Case([string]$Dir, [System.Text.Encoding]$Encoding, [hashtable]$Extra) {
    [Console]::OutputEncoding = $Encoding
    Push-Location -LiteralPath $Dir
    try {
        $out = & $Script -AdrDirectory $noAdr @Extra
        [pscustomobject]@{ Output = (@($out) -join ','); Error = ''; After = [Console]::OutputEncoding.CodePage }
    } catch {
        [pscustomobject]@{ Output = ''; Error = $_.Exception.Message; After = [Console]::OutputEncoding.CodePage }
    } finally {
        Pop-Location
    }
}
$r1 = Invoke-Case $ok $cp932 @{}
$r2 = Invoke-Case $ok $utf8 @{}
$r3 = Invoke-Case $bad $cp932 @{}
$r4 = Invoke-Case $ok $cp932 @{ Dependencies = @('beta-dep', 'alpha-dep') }
"T1-932: $($r1.Output) | err=$($r1.Error)"
"T1-utf8: $($r2.Output) | err=$($r2.Error)"
"T2-success-after: $($r1.After)"
"T2-failure: threw=$($r3.Error -ne '') after=$($r3.After)"
"T2-deps: $($r4.Output) after=$($r4.After)"
Remove-Item -LiteralPath $root -Recurse -Force
```

期待値 (最後の 5 行。 ほかに `bad` の `cargo metadata` のエラー出力が標準エラーに出る):

```text
T1-932: alpha-dep,beta-dep,False | err=
T1-utf8: alpha-dep,beta-dep,False | err=
T2-success-after: 932
T2-failure: threw=True after=932
T2-deps: alpha-dep,beta-dep,False after=932
```

| 行 | 検証項目 |
| --- | --- |
| `T1-932`、`T1-utf8` | T1 (932 の側と UTF-8 の側で同じ一覧と最後の行) |
| `T2-success-after`、`T2-failure` | T2 (成功と失敗の両側で 932 に戻る) |
| `T2-deps` | T2 (`-Dependencies` を渡したとき文字コードが変わらず、出力の形式が同じ) |

修正前の実測: `T1-932` が `| err=...After parsing a value an unexpected character was encountered: s. Path 'packages[0].description'...` になる (RED)。

V2: `pwsh scripts/check-adr.ps1 | Select-Object -Last 1` をリポジトリのルートで実行し、`True` (リポジトリでの通常の動作が変わらない)。

---

### Task 1: `cargo metadata` の間だけ UTF-8 にする

**Files:**
- Modify: `scripts/check-adr.ps1:17-21`

**Interfaces:**
- Consumes: なし
- Produces: なし (スクリプトの引数と出力は変えない)

- [ ] **Step 1: RED を確かめる**

V1 を実行し、`T1-932` の行が `err=` に `ConvertFrom-Json` のエラーを持つことを確かめる (修正前の実測と同じ)。

- [ ] **Step 2: 実装**

`if (-not $PSBoundParameters.ContainsKey('Dependencies'))` の中で、`cargo metadata --format-version 1 --no-deps` の実行と `$LASTEXITCODE` の保存を `try` に入れ、直前に `$previous = [Console]::OutputEncoding` を覚えて `[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)` にし、`finally` で `$previous` に戻す。 終了コードの判定 (`throw "cargo metadata が失敗した (exit <code>)"`。 文面は今のまま) と `ConvertFrom-Json` は `finally` の後に置く。 UTF-8 にする理由を 1 行のコメントで書く。

- [ ] **Step 3: GREEN を確かめる**

V1 の出力の最後の 5 行が期待値と一致し、V2 が `True` を出す。

- [ ] **Step 4: Commit**

```powershell
git add scripts/check-adr.ps1
git commit -m "fix: ADR の検査が cargo metadata の間だけ文字コードを UTF-8 にする"
```
