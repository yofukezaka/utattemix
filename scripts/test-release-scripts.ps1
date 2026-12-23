#Requires -Version 7
# scripts/check-release-version.ps1 と scripts/changelog-entry.ps1 を確かめる。
# PowerShell 7 で `pwsh scripts/test-release-scripts.ps1` として実行する。 引数はない。 ネットは使わない。
# V1〜V9 は、一時フォルダに作る、外の依存のないワークスペース (クレートは alpha と beta) で版の照合を確かめる。
# L1〜L10 は、変更点の取り出しを確かめる。 L9 だけはこのリポジトリの CHANGELOG.md を、ほかは一時フォルダに作る CHANGELOG を読む。
# 対象のスクリプトは、自分のコンソールを持つ子のプロセスで流すので、呼んだ側の文字コードは変わらない。
#
# 出力: 1 件ごとに `V1 ok` か `V1 NG: 理由`。 1 つでも NG なら終了コード 1。

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$repositoryRoot = Split-Path -Parent $PSScriptRoot
$versionScript = Join-Path $PSScriptRoot 'check-release-version.ps1'
$changelogScript = Join-Path $PSScriptRoot 'changelog-entry.ps1'
$pwshPath = (Get-Process -Id $PID).Path
# 自分で作るフォルダ。 最後に消すのはこのフォルダだけ
$workDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('utattemix-release-test-' + [guid]::NewGuid().ToString('N'))
$utf8 = [System.Text.UTF8Encoding]::new($false)
$script:failureCount = 0

function Set-TextFile([string]$Path, [string]$Content) {
    [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($Path))
    [System.IO.File]::WriteAllText($Path, $Content, $utf8)
}

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Assert-Equal([string]$Expected, [string]$Actual, [string]$Message) {
    Assert-True ([string]::Equals($Expected, $Actual, [System.StringComparison]::Ordinal)) "$Message (期待: $Expected / 実際: $Actual)"
}

# 子の pwsh を流し、終了コード、標準出力のバイト列と文字列、標準エラーを返す
function Invoke-Child([string]$Directory, [string[]]$Arguments) {
    $startInfo = [System.Diagnostics.ProcessStartInfo]::new($pwshPath)
    foreach ($argument in @('-NoProfile', '-NonInteractive') + $Arguments) { $startInfo.ArgumentList.Add($argument) }
    $startInfo.WorkingDirectory = $Directory
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.StandardErrorEncoding = $utf8
    $process = [System.Diagnostics.Process]::Start($startInfo)
    $standardError = $process.StandardError.ReadToEndAsync()
    $standardOutput = [System.IO.MemoryStream]::new()
    $process.StandardOutput.BaseStream.CopyTo($standardOutput)
    $process.WaitForExit()
    $bytes = $standardOutput.ToArray()
    return @{ Code = $process.ExitCode; Bytes = $bytes; Out = $utf8.GetString($bytes); Error = $standardError.Result }
}

# 失敗は終了コード 1。 標準出力には何も出さず、理由を標準エラーに出す
function Assert-Failed($Result, [string]$Part) {
    Assert-True ($Result.Code -eq 1) "終了コードが $($Result.Code) (期待: 1)。 標準出力: $($Result.Out) / 標準エラー: $($Result.Error)"
    Assert-True ($Result.Out.Length -eq 0) "失敗したのに標準出力がある: $($Result.Out)"
    Assert-True ($Result.Error.Contains($Part, [System.StringComparison]::Ordinal)) "標準エラーに「$Part」がない: $($Result.Error)"
}

function Invoke-Case([string]$Id, [scriptblock]$Body) {
    try {
        & $Body
        Write-Output "$Id ok"
    } catch {
        $script:failureCount++
        Write-Output "$Id NG: $($_.Exception.Message -replace '\s*\r?\n\s*', ' ')"
    }
}

# ---- 版の照合 ----

# クレートが alpha と beta の 2 つのワークスペースと、合った Cargo.lock を作り、そのフォルダを返す。
# $BetaVersion を指定すると、beta だけ、その版を自分の Cargo.toml に書く
function New-Workspace([string]$Name, [string]$Version = '1.2.3', [string]$BetaVersion) {
    $root = Join-Path $workDirectory $Name
    Set-TextFile (Join-Path $root 'Cargo.toml') "[workspace]`nmembers = [`"alpha`", `"beta`"]`nresolver = `"2`"`n`n[workspace.package]`nversion = `"$Version`"`n"
    foreach ($crate in 'alpha', 'beta') {
        $line = if ($crate -eq 'beta' -and $BetaVersion) { "version = `"$BetaVersion`"" } else { 'version.workspace = true' }
        # unused-key は、cargo に警告を出させて、標準出力に混ざらないことを見るため
        Set-TextFile (Join-Path $root "$crate/Cargo.toml") "[package]`nname = `"$crate`"`n$line`nedition = `"2021`"`nunused-key = `"x`"`n"
        Set-TextFile (Join-Path $root "$crate/src/lib.rs") ''
    }
    $log = cargo generate-lockfile --offline --manifest-path (Join-Path $root 'Cargo.toml') 2>&1
    if ($LASTEXITCODE -ne 0) { throw "作り物のワークスペースの Cargo.lock を作れない: $log" }
    return $root
}

function Invoke-VersionCheck([string]$Directory, [string[]]$Arguments = @()) {
    return Invoke-Child $Directory (@('-File', $versionScript) + $Arguments)
}

function Assert-Passed($Result, [string]$Version) {
    Assert-True ($Result.Code -eq 0) "終了コードが $($Result.Code) (期待: 0)。 標準エラー: $($Result.Error)"
    Assert-Equal "$Version`n" ($Result.Out -replace "`r`n", "`n") '標準出力が版の 1 行だけでない'
}

# ---- 変更点の取り出し ----

# $Lines を $Eol でつないだ CHANGELOG を作り、そのパスを返す
function New-Changelog([string]$Name, [string[]]$Lines, [string]$Eol = "`n", [switch]$NoFinalEol) {
    $path = Join-Path $workDirectory "$Name/CHANGELOG.md"
    $text = $Lines -join $Eol
    if (-not $NoFinalEol) { $text += $Eol }
    Set-TextFile $path $text
    return $path
}

function Invoke-Entry([string]$Version, [string]$Path) {
    return Invoke-Child $workDirectory @('-File', $changelogScript, $Version, '-Path', $Path)
}

# 標準出力が、UTF-8 (BOM なし) で $Expected と 1 バイトも違わないこと
function Assert-Body($Result, [string]$Expected) {
    Assert-True ($Result.Code -eq 0) "終了コードが $($Result.Code) (期待: 0)。 標準エラー: $($Result.Error)"
    $expectedBytes = $utf8.GetBytes($Expected)
    Assert-True ([System.Convert]::ToHexString($Result.Bytes) -ceq [System.Convert]::ToHexString($expectedBytes)) `
        "本文が違う (期待: $($Expected | ConvertTo-Json) / 実際: $($Result.Out | ConvertTo-Json))"
}

try {
    [void][System.IO.Directory]::CreateDirectory($workDirectory)

    Invoke-Case 'V1' {
        $root = New-Workspace 'v1'
        Assert-Passed (Invoke-VersionCheck $root @('-Tag', 'v1.2.3')) '1.2.3'
        Assert-Passed (Invoke-VersionCheck $root @('v1.2.3')) '1.2.3'
    }

    Invoke-Case 'V2' {
        $root = New-Workspace 'v2'
        Assert-Passed (Invoke-VersionCheck $root) '1.2.3'
    }

    Invoke-Case 'V3' {
        $root = New-Workspace 'v3'
        foreach ($tag in 'v1.2.4', 'v1.3.3', 'v2.2.3') {
            Assert-Failed (Invoke-VersionCheck $root @('-Tag', $tag)) "タグ '$tag' が版と合わない"
        }
    }

    Invoke-Case 'V4' {
        $root = New-Workspace 'v4'
        # 最後は、幅のない空白 (U+200B) の付いたタグ。 文化に従う比較では、同じとみなされる
        foreach ($tag in '1.2.3', 'V1.2.3', 'v1.2', 'v1.2.3-rc1', 'v1.2.3 ', 'v01.2.3', "v1.2.3`u{200B}") {
            Assert-Failed (Invoke-VersionCheck $root @('-Tag', $tag)) "タグ '$tag' が版と合わない"
        }
    }

    Invoke-Case 'V5' {
        $root = New-Workspace 'v5'
        Assert-Failed (Invoke-VersionCheck $root @('-Tag', '')) 'タグが空の文字である'
        Assert-Failed (Invoke-VersionCheck $root @('')) 'タグが空の文字である'
    }

    Invoke-Case 'V6' {
        $root = New-Workspace 'v6'
        # Cargo.lock は 1.2.3 のまま、版だけを上げる
        $manifest = Join-Path $root 'Cargo.toml'
        Set-TextFile $manifest ([System.IO.File]::ReadAllText($manifest).Replace('1.2.3', '1.2.4'))
        $lock = Join-Path $root 'Cargo.lock'
        $before = [System.Convert]::ToHexString([System.IO.File]::ReadAllBytes($lock))
        foreach ($arguments in @('-Tag', 'v1.2.4'), @()) {
            Assert-Failed (Invoke-VersionCheck $root $arguments) 'Cargo.lock'
            Assert-Equal $before ([System.Convert]::ToHexString([System.IO.File]::ReadAllBytes($lock))) 'Cargo.lock が変わった'
        }
    }

    Invoke-Case 'V7' {
        $root = New-Workspace 'v7' -BetaVersion '1.2.4'
        foreach ($arguments in @('-Tag', 'v1.2.3'), @()) {
            $result = Invoke-VersionCheck $root $arguments
            Assert-Failed $result 'クレートの版がそろっていない'
            Assert-Failed $result '1.2.4 (beta)'
        }
    }

    Invoke-Case 'V8' {
        foreach ($version in '1.2.3-rc1', '1.2.3+build') {
            $root = New-Workspace "v8-$version" $version
            foreach ($arguments in @('-Tag', "v$version"), @()) {
                Assert-Failed (Invoke-VersionCheck $root $arguments) "版 '$version' が <メジャー>.<マイナー>.<パッチ> の形でない"
            }
        }
    }

    Invoke-Case 'V9' {
        $root = Join-Path $workDirectory 'v9'
        [void][System.IO.Directory]::CreateDirectory($root)
        Assert-Failed (Invoke-VersionCheck $root) 'cargo metadata --locked が失敗した'
    }

    Invoke-Case 'L1' {
        $path = New-Changelog 'l1' @(
            '# 変更点', '', '## 未公開', '',
            '## 0.3.0 (2027-03-01)', '', '', '- 三つ目の機能', '- 三つ目の直し', '', '',
            '## 0.2.0 (2027-02-01)', '   ', '- 二つ目', '  ', '',
            '## 0.1.0 (2027-01-01)', '', '- 最初の公開', ''
        )
        # -Path を省くと、今いるフォルダの CHANGELOG.md を読む
        $directory = Split-Path -Parent $path
        Assert-Body (Invoke-Child $directory @('-File', $changelogScript, '0.3.0')) "- 三つ目の機能`n- 三つ目の直し`n"
        Assert-Body (Invoke-Entry '0.2.0' $path) "- 二つ目`n"
        Assert-Body (Invoke-Entry '0.1.0' $path) "- 最初の公開`n"
    }

    Invoke-Case 'L2' {
        $body = @(
            '### 追加', '', '  行頭の空白と行末の空白  ', '- 日本語の「歌い出し」と絵文字 🎤', '', '',
            '- `code` と $HOME と $(Get-Date) と "引用"', '@先頭の印', '- -Tag'
        )
        $path = New-Changelog 'l2' (@('## 0.1.0 (2027-01-01)', '') + $body + @('', '## 0.0.9 (2026-12-01)', '', '- 前の版'))
        Assert-Body (Invoke-Entry '0.1.0' $path) (($body -join "`n") + "`n")
    }

    Invoke-Case 'L3' {
        $path = New-Changelog 'l3' @('## 0.2.0 (2027-02-01)', '', '- 二つ目', '', '## 0.1.0 (2027-01-01)', '', '- 一行目', '- 最後の行') -NoFinalEol
        Assert-Body (Invoke-Entry '0.1.0' $path) "- 一行目`n- 最後の行`n"
    }

    Invoke-Case 'L4' {
        $path = New-Changelog 'l4' @('# 変更点', '', '## 未公開', '', '- まだ版のない変更')
        Assert-Failed (Invoke-Entry '0.1.0' $path) '見出しがない'
        Assert-Failed (Invoke-Entry '0.1.0' (Join-Path $workDirectory 'l4/none.md')) 'none.md がない'
        Assert-Failed (Invoke-Child $workDirectory @('-File', $changelogScript)) '版を指定する'
    }

    Invoke-Case 'L5' {
        $path = New-Changelog 'l5' @('## 0.1.0 (2027-01-01)', '', '- 一つ目', '', '## 0.1.0 (2027-01-02)', '', '- 二つ目')
        Assert-Failed (Invoke-Entry '0.1.0' $path) '見出しが 2 つ以上ある'
    }

    Invoke-Case 'L6' {
        $path = New-Changelog 'l6-next' @('## 0.1.0 (2027-01-01)', '## 0.0.9 (2026-12-01)', '', '- 前の版')
        Assert-Failed (Invoke-Entry '0.1.0' $path) '本文が空'
        $path = New-Changelog 'l6-blank' @('## 0.1.0 (2027-01-01)', '', '   ', "`t", '　', '') -Eol "`r`n"
        Assert-Failed (Invoke-Entry '0.1.0' $path) '本文が空'
    }

    Invoke-Case 'L7' {
        # 1 つずつ別のファイルにする。 まとめると、2 つに当たる誤りが「2 つ以上ある」の失敗になって隠れる
        $index = 0
        foreach ($heading in @(
                '## 0.1.01 (2027-01-01)', '## 10.1.0 (2027-01-01)', '## 0.1.0-rc1 (2027-01-01)',
                '## 0x1x0 (2027-01-01)', '## 0.1.0', '### 0.1.0 (2027-01-01)', '## 0.1.0 (2027-01-01) ')) {
            $index++
            $path = New-Changelog "l7-$index" @($heading, '', '- 似た版')
            Assert-Failed (Invoke-Entry '0.1.0' $path) '見出しがない'
        }
    }

    Invoke-Case 'L8' {
        $path = New-Changelog 'l8' @('## 0.1.0 (2027-01-01)', '', '- 日本語の表示と「ソ」「能」', '', '- 絵文字 🎤', '') -Eol "`r`n"
        # コンソールの文字コードを 932 にしてから、同じプロセスで呼ぶ
        $command = "[Console]::OutputEncoding = [System.Text.Encoding]::GetEncoding(932); " +
        "& '$($changelogScript.Replace("'", "''"))' 0.1.0 -Path '$($path.Replace("'", "''"))'; exit `$LASTEXITCODE"
        Assert-Body (Invoke-Child $workDirectory @('-Command', $command)) "- 日本語の表示と「ソ」「能」`r`n`r`n- 絵文字 🎤`r`n"
    }

    Invoke-Case 'L9' {
        # 版の項目は公開の準備で増えるので、時期に左右されないことだけを見る
        $path = Join-Path $repositoryRoot 'CHANGELOG.md'
        $unreleased = @([System.IO.File]::ReadAllLines($path) | Where-Object { $_ -ceq '## 未公開' })
        Assert-Equal '1' "$($unreleased.Count)" 'CHANGELOG.md の「## 未公開」の数が違う'
        # 0.0.0 は、公開に使わない版
        Assert-Failed (Invoke-Entry '0.0.0' $path) '見出しがない'
    }

    Invoke-Case 'L10' {
        $path = New-Changelog 'l10' @('## 0.1.0 (2027-01-01)')
        # 見出しの後に、Shift-JIS の「日本」を足す
        [System.IO.File]::WriteAllBytes($path, [byte[]]($utf8.GetBytes("## 0.1.0 (2027-01-01)`n`n- ") + @(0x93, 0xFA, 0x96, 0x7B, 0x0A)))
        Assert-Failed (Invoke-Entry '0.1.0' $path) 'CHANGELOG.md が UTF-8 でない。 UTF-8 で保存し直す'
    }
} finally {
    if ([System.IO.Directory]::Exists($workDirectory)) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
