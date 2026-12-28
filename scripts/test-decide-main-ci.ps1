#Requires -Version 7
# scripts/decide-main-ci.ps1 を、偽の gh で確かめる。
# PowerShell 7 で `pwsh scripts/test-decide-main-ci.ps1` として実行する。
# 本物の GitHub には問い合わせない。
#
# 出力: 1 件ごとに `T1 ok` か `T1 NG: 理由`。 1 つでも NG なら終了コード 1。

param(
    # 確かめるスクリプト。 一時的に書き換えた版を確かめるときに変える
    [string]$ScriptPath
)

$ErrorActionPreference = 'Stop'

if (-not $ScriptPath) { $ScriptPath = Join-Path $PSScriptRoot 'decide-main-ci.ps1' }
$ScriptPath = (Resolve-Path -LiteralPath $ScriptPath).Path
# 自分で作るフォルダ。 最後に消すのはこのフォルダだけ
$workDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('utattemix-decide-test-' + [guid]::NewGuid().ToString('N'))
$fakeBin = Join-Path $workDirectory 'fake-bin'
$utf8 = [System.Text.UTF8Encoding]::new($false)
$script:failureCount = 0
$script:runCount = 0

$repository = 'example/utattemix'
$mainCommit = '1' * 40
$beforeCommit = '2' * 40
$headCommit = '3' * 40
$otherCommit = '4' * 40
$conditionNames = 'PR のマージ', 'PR の最後の CI', '中身', '依存と Rust の版', 'キャッシュ'
# 判定が使う環境変数。 呼んだ側の値は渡さない
$decideVariables = 'GITHUB_OUTPUT', 'GITHUB_STEP_SUMMARY', 'GITHUB_REPOSITORY', 'GITHUB_SHA', 'BEFORE_SHA',
    'CACHE_TEST_LIB', 'CACHE_LINT_AND_BIN', 'CACHE_TEST_INTEGRATION'

# 偽の gh。 呼ばれた URL を calls.txt に足し、responses.json の応答を返す。
# 同じ URL の n 回目の呼び出しには n 番目の応答を返し、足りなければ最後の応答を返し続ける
$fakeGh = @'
if ($args.Count -eq 1 -and $args[0] -ceq '--fake-probe') { 'fake-gh'; exit 0 }
if ($args.Count -ne 2 -or $args[0] -cne 'api') {
    [Console]::Error.WriteLine("偽の gh (fake-gh-unknown): 知らない呼び方: $args"); exit 99
}
$url = [string]$args[1]
$responses = [System.IO.File]::ReadAllText((Join-Path $env:FAKE_STATE 'responses.json')) | ConvertFrom-Json -AsHashtable
$calls = Join-Path $env:FAKE_STATE 'calls.txt'
[System.IO.File]::AppendAllText($calls, "$url`n")
if (-not $responses.ContainsKey($url)) {
    [Console]::Error.WriteLine("偽の gh (fake-gh-unknown): 知らない URL: $url"); exit 99
}
$list = @($responses[$url])
$count = @([System.IO.File]::ReadAllLines($calls) | Where-Object { $_ -ceq $url }).Count
$response = $list[[Math]::Min($count, $list.Count) - 1]
if ($response.body) { $response.body }
exit [int]$response.code
'@

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Assert-Equal([string]$Expected, [string]$Actual, [string]$Message) {
    Assert-True ($Expected -ceq $Actual) "$Message (期待: $Expected / 実際: $Actual)"
}

function Assert-Contains([string]$Text, [string]$Part, [string]$Message) {
    Assert-True ($Text.Contains($Part, [System.StringComparison]::Ordinal)) "$Message (含まれない: $Part)"
}

function Invoke-Case([string]$Id, [scriptblock]$Body) {
    try {
        & $Body
        Write-Output "$Id ok"
    } catch {
        $script:failureCount++
        Write-Output "$Id NG: $($_.Exception.Message)"
    }
}

function Set-TextFile([string]$Path, [string]$Content) {
    [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($Path))
    [System.IO.File]::WriteAllText($Path, $Content, $utf8)
}

function Invoke-Process([string[]]$Arguments, [System.Collections.IDictionary]$Environment) {
    $info = [System.Diagnostics.ProcessStartInfo]::new([System.Environment]::ProcessPath)
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $info.WorkingDirectory = $workDirectory
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = $utf8
    $info.StandardErrorEncoding = $utf8
    # 呼んだ側のトークンと設定を渡さない。 万一、本物の gh が呼ばれても、何もできないようにする
    foreach ($name in @('GH_TOKEN', 'GITHUB_TOKEN', 'GH_ENTERPRISE_TOKEN', 'GITHUB_ENTERPRISE_TOKEN', 'GH_REPO') + $decideVariables) {
        [void]$info.Environment.Remove($name)
    }
    $info.Environment['GH_HOST'] = 'fake-gh.invalid'
    $info.Environment['GH_CONFIG_DIR'] = Join-Path $workDirectory 'empty-gh-config'
    $info.Environment['PATH'] = $fakeBin + [System.IO.Path]::PathSeparator + $env:PATH
    foreach ($name in $Environment.Keys) {
        if ($null -ne $Environment[$name]) { $info.Environment[$name] = [string]$Environment[$name] }
    }
    $process = [System.Diagnostics.Process]::Start($info)
    $standardOutput = $process.StandardOutput.ReadToEndAsync()
    $standardError = $process.StandardError.ReadToEndAsync()
    $process.WaitForExit()
    return @{ Code = $process.ExitCode; Output = $standardOutput.Result + $standardError.Result }
}

# --- GitHub の状態 ---

# ファイルの一覧。 パスから "<mode> <sha>" を引く。 パスは大小を区別する
function New-Files {
    $files = [System.Collections.Generic.SortedDictionary[string, string]]::new([System.StringComparer]::Ordinal)
    foreach ($path in @(
            '.claude/a.json', '.github/workflows/ci.yml', '.github/workflows/main.yml',
            'Cargo.lock', 'Cargo.toml', 'LICENSE.md', 'README.md', 'crates/vox-app/assets/README.md',
            'crates/x/Cargo.toml', 'crates/x/notes.md', 'crates/x/src/lib.rs', 'docs/a.txt', 'rust-toolchain.toml')) {
        $files[$path] = "100644 blob-of-$path"
    }
    return , $files
}

function New-Pull([string]$Base = 'main', $MergedAt = '2026-12-28T00:00:00Z', [string]$MergeCommit = $mainCommit, [string]$Head = $headCommit) {
    return @{ base = @{ ref = $Base }; merged_at = $MergedAt; merge_commit_sha = $MergeCommit; head = @{ sha = $Head } }
}

function New-Run([int]$Number, [string]$Status = 'completed', $Conclusion = 'success', [string]$HeadSha = $headCommit) {
    return @{ head_sha = $HeadSha; event = 'pull_request'; run_number = $Number; status = $Status; conclusion = $Conclusion }
}

# 既定の状態は、5 つの条件をすべて満たす
function New-Scenario {
    return @{
        Before      = $beforeCommit
        Head        = $headCommit
        Pulls       = @(New-Pull)
        Parents     = @($beforeCommit)
        Runs        = @(New-Run 10)
        HeadFiles   = New-Files
        CommitFiles = New-Files
        BeforeFiles = New-Files
        # URL から応答の列を引く。 ここに入れた URL は、上の状態より優先する
        Override    = [System.Collections.Generic.Dictionary[string, object]]::new([System.StringComparer]::Ordinal)
    }
}

function Get-Url($Scenario, [string]$Kind) {
    switch ($Kind) {
        'pulls' { return "repos/$repository/commits/$mainCommit/pulls?per_page=100" }
        'commit' { return "repos/$repository/git/commits/$mainCommit" }
        'runs' { return "repos/$repository/actions/workflows/ci.yml/runs?head_sha=$($Scenario.Head)&event=pull_request&per_page=100" }
        'headTree' { return "repos/$repository/git/trees/$($Scenario.Head)?recursive=1" }
        'commitTree' { return "repos/$repository/git/trees/$($mainCommit)?recursive=1" }
        'beforeTree' { return "repos/$repository/git/trees/$($Scenario.Before)?recursive=1" }
        default { throw "知らない問い合わせ: $Kind" }
    }
}

function ConvertTo-Body($Value) {
    return ConvertTo-Json -InputObject $Value -Depth 10 -Compress
}

function New-Response([string]$Body, [int]$Code = 0) {
    return @{ body = $Body; code = $Code }
}

# GitHub と同じく、フォルダの行も返す。 フォルダの sha は、中のファイルが変われば変わる
function New-TreeValue([string]$Sha, $Files) {
    $directories = [System.Collections.Generic.SortedDictionary[string, string]]::new([System.StringComparer]::Ordinal)
    $entries = [System.Collections.Generic.List[object]]::new()
    # ファイル名が Keys だと、.Keys はその値を返すので、get_Keys() を使う
    foreach ($path in $Files.get_Keys()) {
        $mode, $blob = $Files[$path].Split(' ', 2)
        $entries.Add(@{ path = $path; mode = $mode; type = 'blob'; sha = $blob })
        $parts = $path.Split('/')
        for ($length = 1; $length -lt $parts.Count; $length++) {
            $directory = $parts[0..($length - 1)] -join '/'
            $directories[$directory] = "$($directories[$directory]);$path=$($Files[$path])"
        }
    }
    foreach ($directory in $directories.get_Keys()) {
        $entries.Add(@{ path = $directory; mode = '040000'; type = 'tree'; sha = "tree-of-$($directories[$directory])" })
    }
    return @{ sha = $Sha; truncated = $false; tree = $entries.ToArray() }
}

function Get-DefaultBody($Scenario, [string]$Kind) {
    switch ($Kind) {
        'pulls' { return ConvertTo-Body @($Scenario.Pulls) }
        'commit' { return ConvertTo-Body @{ sha = $mainCommit; parents = @($Scenario.Parents | ForEach-Object { @{ sha = $_ } }) } }
        'runs' { return ConvertTo-Body @{ total_count = @($Scenario.Runs).Count; workflow_runs = @($Scenario.Runs) } }
        'headTree' { return ConvertTo-Body (New-TreeValue $Scenario.Head $Scenario.HeadFiles) }
        'commitTree' { return ConvertTo-Body (New-TreeValue $mainCommit $Scenario.CommitFiles) }
        'beforeTree' { return ConvertTo-Body (New-TreeValue $Scenario.Before $Scenario.BeforeFiles) }
    }
}

# 判定を子のプロセスで流す。 Environment の値が $null の変数は渡さない
function Invoke-Decide($Scenario, [System.Collections.IDictionary]$Environment = @{}, [string[]]$Arguments = @()) {
    $script:runCount++
    $state = Join-Path $workDirectory "run$($script:runCount)"
    $responses = [System.Collections.Generic.Dictionary[string, object]]::new([System.StringComparer]::Ordinal)
    # head がこのコミット自身のときは、後のコミットのツリーが残る
    foreach ($kind in 'pulls', 'commit', 'runs', 'beforeTree', 'headTree', 'commitTree') {
        $responses[(Get-Url $Scenario $kind)] = @(New-Response (Get-DefaultBody $Scenario $kind))
    }
    foreach ($url in $Scenario.Override.Keys) { $responses[$url] = @($Scenario.Override[$url]) }
    Set-TextFile (Join-Path $state 'responses.json') (ConvertTo-Json -InputObject $responses -Depth 5)
    Set-TextFile (Join-Path $state 'output.txt') ''
    Set-TextFile (Join-Path $state 'summary.md') ''
    $variables = @{
        FAKE_STATE             = $state
        GITHUB_OUTPUT          = Join-Path $state 'output.txt'
        GITHUB_STEP_SUMMARY    = Join-Path $state 'summary.md'
        GITHUB_REPOSITORY      = $repository
        GITHUB_SHA             = $mainCommit
        BEFORE_SHA             = $Scenario.Before
        CACHE_TEST_LIB         = 'true'
        CACHE_LINT_AND_BIN     = 'true'
        CACHE_TEST_INTEGRATION = 'true'
    }
    foreach ($name in $Environment.Keys) { $variables[$name] = $Environment[$name] }
    $result = Invoke-Process (@('-NoProfile', '-NonInteractive', '-File', $ScriptPath, '-RetryIntervalSeconds', '0') + $Arguments) $variables
    Assert-True (-not $result.Output.Contains('fake-gh-unknown')) "偽の gh が知らない呼び方がある: $($result.Output)"
    $calls = Join-Path $state 'calls.txt'
    $result.Calls = if ([System.IO.File]::Exists($calls)) { @([System.IO.File]::ReadAllLines($calls)) } else { @() }
    $result.OutputLines = @([System.IO.File]::ReadAllLines((Join-Path $state 'output.txt')))
    $result.Summary = [System.IO.File]::ReadAllText((Join-Path $state 'summary.md'), $utf8)
    return $result
}

function Get-CallCount($Result, [string]$Url) {
    return @($Result.Calls | Where-Object { $_ -ceq $Url }).Count
}

function Assert-Skip($Result, [string]$Expected, [string]$Label) {
    Assert-True ($Result.Code -eq 0) "$($Label): 終了コード $($Result.Code): $($Result.Output)"
    Assert-Equal "skip=$Expected" ($Result.OutputLines -join '|') "$($Label): GITHUB_OUTPUT"
}

function Assert-Verdict($Result, [string]$Name, [string]$Status, [string]$Label) {
    Assert-Contains $Result.Summary "- $($Name): $($Status)。 " "$($Label): $Name の結果"
}

function Assert-NoWarning($Result, [string]$Label) {
    Assert-True (-not $Result.Output.Contains('::warning::')) "$($Label): 警告が出ている: $($Result.Output)"
}

function Assert-Warning($Result, [string]$Name, [string]$Label) {
    Assert-Contains $Result.Output "::warning::main の CI を省けるか確かめられなかったので、すべて流す: $($Name): " "$($Label): 警告"
}

try {
    Set-TextFile (Join-Path $fakeBin 'gh.ps1') $fakeGh

    # 本物の gh に届かないように、子のプロセスで偽の gh が見つかることを確かめてから判定を流す
    $probe = Invoke-Process @('-NoProfile', '-NonInteractive', '-Command', '(Get-Command gh).Source; gh --fake-probe') @{}
    $probeLines = @($probe.Output.Trim() -split '\r?\n')
    if ($probe.Code -ne 0 -or $probeLines.Count -ne 2 -or $probeLines[0] -ine (Join-Path $fakeBin 'gh.ps1') -or $probeLines[1] -cne 'fake-gh') {
        throw "偽の gh が先に見つからないので、判定を流さない: $($probe.Output)"
    }

    Invoke-Case 'T1' {
        $result = Invoke-Decide (New-Scenario)
        Assert-Skip $result 'true' '既定の状態'
        Assert-NoWarning $result '既定の状態'
        Assert-Contains $result.Summary '## main の CI: 省いた' '概要の見出し'
        foreach ($name in $conditionNames) { Assert-Verdict $result $name '満たす' '既定の状態' }
    }

    Invoke-Case 'T2' {
        $cases = [ordered]@{
            'base が develop'           = @(New-Pull -Base 'develop')
            'merged_at が null'         = @(New-Pull -MergedAt $null)
            '条件に合う PR が 2 つ'     = @((New-Pull), (New-Pull -MergeCommit $otherCommit))
            'merge_commit_sha が別の値' = @(New-Pull -MergeCommit $otherCommit)
        }
        foreach ($label in $cases.Keys) {
            $scenario = New-Scenario
            $scenario.Pulls = $cases[$label]
            $result = Invoke-Decide $scenario
            Assert-Skip $result 'false' $label
            Assert-NoWarning $result $label
            foreach ($name in 'PR のマージ', 'PR の最後の CI', '中身') { Assert-Verdict $result $name '満たさない' $label }
            foreach ($kind in 'runs', 'headTree') {
                Assert-Equal 0 (Get-CallCount $result (Get-Url $scenario $kind)) "$($label): $kind の問い合わせの回数"
            }
        }
        # main に向けていない PR や、マージしていない PR は数えない
        $scenario = New-Scenario
        $scenario.Pulls = @((New-Pull -Base 'develop'), (New-Pull), (New-Pull -MergedAt $null))
        Assert-Skip (Invoke-Decide $scenario) 'true' '条件に合わない PR が混じる'
        # 一覧が切れているとみなすのは 100 件から (T11)
        $scenario = New-Scenario
        $scenario.Pulls = @(@(New-Pull) + @(1..98 | ForEach-Object { New-Pull -Base 'develop' }))
        Assert-Skip (Invoke-Decide $scenario) 'true' 'PR が 99 件'
    }

    Invoke-Case 'T3' {
        $scenario = New-Scenario
        $scenario.Pulls = @()
        $result = Invoke-Decide $scenario
        Assert-Skip $result 'false' 'PR が 0 件'
        Assert-NoWarning $result 'PR が 0 件'
        Assert-Verdict $result 'PR のマージ' '満たさない' 'PR が 0 件'
        Assert-Equal 6 (Get-CallCount $result (Get-Url $scenario 'pulls')) 'PR の問い合わせの回数'
    }

    Invoke-Case 'T4' {
        foreach ($case in @(@{ Empty = 5; Skip = 'true' }, @{ Empty = 6; Skip = 'false' })) {
            $label = "空が $($case.Empty) 回"
            $scenario = New-Scenario
            $scenario.Override[(Get-Url $scenario 'pulls')] =
                @(@(1..$case.Empty | ForEach-Object { New-Response '[]' }) + @(New-Response (Get-DefaultBody $scenario 'pulls')))
            $result = Invoke-Decide $scenario
            Assert-Skip $result $case.Skip $label
            Assert-Equal 6 (Get-CallCount $result (Get-Url $scenario 'pulls')) "$($label): PR の問い合わせの回数"
        }
    }

    Invoke-Case 'T5' {
        $cases = [ordered]@{
            'failure'     = @(New-Run 10 'completed' 'failure')
            'cancelled'   = @(New-Run 10 'completed' 'cancelled')
            'in_progress' = @(New-Run 10 'in_progress' $null)
            'in_progress で conclusion が success' = @(New-Run 10 'in_progress' 'success')
            '実行なし'    = @()
        }
        foreach ($label in $cases.Keys) {
            $scenario = New-Scenario
            $scenario.Runs = $cases[$label]
            $result = Invoke-Decide $scenario
            Assert-Skip $result 'false' $label
            Assert-NoWarning $result $label
            Assert-Verdict $result 'PR の最後の CI' '満たさない' $label
        }
    }

    Invoke-Case 'T6' {
        $oldSuccess = New-Run 9
        $newFailure = New-Run 10 'completed' 'failure'
        $oldFailure = New-Run 9 'completed' 'failure'
        $newSuccess = New-Run 10
        foreach ($case in @(
                @{ Label = '古い成功が先'; Runs = @($oldSuccess, $newFailure); Skip = 'false' }
                @{ Label = '新しい失敗が先'; Runs = @($newFailure, $oldSuccess); Skip = 'false' }
                @{ Label = '古い失敗が先で新しい成功'; Runs = @($oldFailure, $newSuccess); Skip = 'true' })) {
            $scenario = New-Scenario
            $scenario.Runs = $case.Runs
            Assert-Skip (Invoke-Decide $scenario) $case.Skip $case.Label
        }
    }

    Invoke-Case 'T7' {
        $twoCommits = New-Scenario
        $twoCommits.Before = $otherCommit
        $localMerge = New-Scenario
        $localMerge.Parents = @($beforeCommit, $headCommit)
        $headPush = New-Scenario
        $headPush.Head = $mainCommit
        $headPush.Pulls = @(New-Pull -Head $mainCommit)
        $headPush.Runs = @(New-Run 10 -HeadSha $mainCommit)
        # 新しいブランチの push の before は 0 だけになり、GitHub は 404 を返す
        $zeroBefore = New-Scenario
        $zeroBefore.Before = '0' * 40
        $zeroBefore.Override[(Get-Url $zeroBefore 'beforeTree')] = @(New-Response '{"message":"Not Found","status":"404"}' 1)
        foreach ($case in @(
                @{ Label = '親が Before でない'; Scenario = $twoCommits }
                @{ Label = '親が 2 つ'; Scenario = $localMerge }
                @{ Label = 'コミットが PR の head'; Scenario = $headPush }
                @{ Label = 'Before が 0 だけ'; Scenario = $zeroBefore })) {
            $result = Invoke-Decide $case.Scenario
            Assert-Skip $result 'false' $case.Label
            Assert-Verdict $result 'PR のマージ' '満たさない' $case.Label
        }
    }

    Invoke-Case 'T8' {
        # PR の head の側を書き換えて、このコミットとの違いを作る
        foreach ($path in 'docs/a.txt', 'README.md', 'crates/x/notes.md', '.claude/a.json') {
            $scenario = New-Scenario
            $scenario.HeadFiles[$path] = '100644 changed'
            $result = Invoke-Decide $scenario
            Assert-Skip $result 'true' "文書 $path"
            Assert-Verdict $result '中身' '満たす' "文書 $path"
        }
        $lib = 'crates/x/src/lib.rs'
        $changes = [ordered]@{
            '中身'       = @{ Path = $lib; Apply = { param($f) $f[$lib] = '100644 changed' } }
            '追加'       = @{ Path = 'crates/x/src/new.rs'; Apply = { param($f) $f['crates/x/src/new.rs'] = '100644 new' } }
            '削除'       = @{ Path = $lib; Apply = { param($f) [void]$f.Remove($lib) } }
            '名前の変更' = @{ Path = 'crates/x/src/other.rs'; Apply = { param($f) $f['crates/x/src/other.rs'] = $f[$lib]; [void]$f.Remove($lib) } }
            '大小だけの名前の変更' = @{ Path = 'crates/x/src/Lib.rs'; Apply = { param($f) $f['crates/x/src/Lib.rs'] = $f[$lib]; [void]$f.Remove($lib) } }
            'mode の変更' = @{ Path = $lib; Apply = { param($f) $f[$lib] = "100755 blob-of-$lib" } }
        }
        foreach ($path in 'LICENSE.md', 'crates/vox-app/assets/README.md', 'docs2/a.txt', 'crates/docs/a.txt', 'a.MD') {
            $changes[$path] = @{ Path = $path; Apply = { param($f, $p) $f[$p] = '100644 changed' } }
        }
        foreach ($label in $changes.Keys) {
            $scenario = New-Scenario
            & $changes[$label].Apply $scenario.HeadFiles $changes[$label].Path
            $result = Invoke-Decide $scenario
            Assert-Skip $result 'false' $label
            Assert-NoWarning $result $label
            Assert-Verdict $result '中身' '満たさない' $label
            Assert-Contains $result.Summary $changes[$label].Path "$($label): 違うファイル"
        }
        # 違うファイルは、最初の 5 個までと残りの数を出す。 行の終わりまで比べて、残りの数の有無を確かめる
        foreach ($case in @(@{ Count = 5; Rest = '' }, @{ Count = 6; Rest = '、ほか 1 個' })) {
            $scenario = New-Scenario
            foreach ($number in 1..$case.Count) { $scenario.HeadFiles["src/f$number.rs"] = '100644 changed' }
            $result = Invoke-Decide $scenario
            Assert-Contains $result.Summary "src/f1.rs、src/f2.rs、src/f3.rs、src/f4.rs、src/f5.rs$($case.Rest)`n" "違うファイルが $($case.Count) 個"
        }
    }

    Invoke-Case 'T9' {
        # head とこのコミットは同じに保ち、push の前の main を書き換える
        foreach ($path in 'Cargo.lock', 'Cargo.toml', 'crates/x/Cargo.toml', 'rust-toolchain.toml',
            '.cargo/config.toml', 'crates/x/.cargo/config.toml', '.github/workflows/ci.yml', '.github/workflows/main.yml') {
            $scenario = New-Scenario
            # push で加わったファイルは、head とこのコミットの両方にある
            if ($path.EndsWith('.cargo/config.toml', [System.StringComparison]::Ordinal)) {
                $scenario.HeadFiles[$path] = '100644 added'
                $scenario.CommitFiles[$path] = '100644 added'
            } else {
                $scenario.BeforeFiles[$path] = '100644 before'
            }
            $result = Invoke-Decide $scenario
            Assert-Skip $result 'false' $path
            Assert-NoWarning $result $path
            Assert-Verdict $result '依存と Rust の版' '満たさない' $path
            Assert-Verdict $result '中身' '満たす' $path
        }
        $scenario = New-Scenario
        $scenario.BeforeFiles['crates/x/src/lib.rs'] = '100644 before'
        $result = Invoke-Decide $scenario
        Assert-Skip $result 'true' 'crates/x/src/lib.rs'
        Assert-Verdict $result '依存と Rust の版' '満たす' 'crates/x/src/lib.rs'

        # 直下に Keys という名前のファイルがあっても、違いを見落とさない
        $scenario = New-Scenario
        foreach ($files in $scenario.HeadFiles, $scenario.CommitFiles, $scenario.BeforeFiles) { $files['Keys'] = '100644 blob-of-Keys' }
        $scenario.BeforeFiles['Cargo.lock'] = '100644 before'
        $result = Invoke-Decide $scenario
        Assert-Verdict $result '依存と Rust の版' '満たさない' 'Keys と Cargo.lock'
        Assert-Verdict $result '中身' '満たす' 'Keys と Cargo.lock'
        Assert-Skip $result 'false' 'Keys と Cargo.lock'
        $scenario.BeforeFiles['Cargo.lock'] = $scenario.CommitFiles['Cargo.lock']
        Assert-Skip (Invoke-Decide $scenario) 'true' 'Keys だけ'
    }

    Invoke-Case 'T10' {
        foreach ($name in 'CACHE_TEST_LIB', 'CACHE_LINT_AND_BIN', 'CACHE_TEST_INTEGRATION') {
            $result = Invoke-Decide (New-Scenario) @{ $name = 'false' }
            Assert-Skip $result 'false' $name
            Assert-NoWarning $result $name
            Assert-Verdict $result 'キャッシュ' '満たさない' $name
        }
    }

    Invoke-Case 'T11' {
        $queries = [ordered]@{
            pulls      = 'PR のマージ', 'PR の最後の CI', '中身'
            commit     = , 'PR のマージ'
            runs       = , 'PR の最後の CI'
            headTree   = , '中身'
            commitTree = '中身', '依存と Rust の版'
            beforeTree = , '依存と Rust の版'
        }
        $cases = [System.Collections.Generic.List[object]]::new()
        foreach ($kind in $queries.Keys) {
            $body = Get-DefaultBody (New-Scenario) $kind
            foreach ($broken in @(
                    @{ Label = '終了コード 1'; Response = New-Response $body 1 }
                    @{ Label = '空の応答'; Response = New-Response '' }
                    @{ Label = '途中で切れた JSON'; Response = New-Response $body.Substring(0, $body.Length - 5) }
                    @{ Label = '項目がない'; Response = New-Response '{}' })) {
                $cases.Add(@{ Label = "$kind $($broken.Label)"; Kind = $kind; Response = $broken.Response; Names = $queries[$kind] })
            }
        }
        foreach ($kind in 'headTree', 'commitTree', 'beforeTree') {
            $body = Get-DefaultBody (New-Scenario) $kind
            $cases.Add(@{ Label = "$kind truncated"; Kind = $kind; Names = $queries[$kind]
                    Response = New-Response $body.Replace('"truncated":false', '"truncated":true') })
            $value = $body | ConvertFrom-Json
            $value.sha = $otherCommit
            $cases.Add(@{ Label = "$kind 別の sha"; Kind = $kind; Names = $queries[$kind]
                    Response = New-Response (ConvertTo-Body $value) })
        }
        $cases.Add(@{ Label = 'コミットの別の sha'; Kind = 'commit'; Names = $queries['commit']
                Response = New-Response (ConvertTo-Body @{ sha = $otherCommit; parents = @(@{ sha = $beforeCommit }) }) })
        $cases.Add(@{ Label = 'PR が 100 件'; Kind = 'pulls'; Names = $queries['pulls']
                Response = New-Response (ConvertTo-Body @(@(New-Pull) + @(1..99 | ForEach-Object { New-Pull -Base 'develop' }))) })
        $cases.Add(@{ Label = '実行の total_count が多い'; Kind = 'runs'; Names = $queries['runs']
                Response = New-Response (ConvertTo-Body @{ total_count = 2; workflow_runs = @(New-Run 10) }) })
        $cases.Add(@{ Label = '実行の head_sha が違う'; Kind = 'runs'; Names = $queries['runs']
                Response = New-Response (ConvertTo-Body @{ total_count = 1; workflow_runs = @(New-Run 10 -HeadSha $otherCommit) }) })
        $run = New-Run 10
        $run.event = 'push'
        $cases.Add(@{ Label = '実行の event が違う'; Kind = 'runs'; Names = $queries['runs']
                Response = New-Response (ConvertTo-Body @{ total_count = 1; workflow_runs = @($run) }) })
        foreach ($case in $cases) {
            $scenario = New-Scenario
            $scenario.Override[(Get-Url $scenario $case.Kind)] = @($case.Response)
            $result = Invoke-Decide $scenario
            Assert-Skip $result 'false' $case.Label
            foreach ($name in $case.Names) {
                Assert-Verdict $result $name '確かめられない' $case.Label
                Assert-Warning $result $name $case.Label
            }
        }
        foreach ($value in '', $null, 'True') {
            $label = "キャッシュの値が '$value'"
            $result = Invoke-Decide (New-Scenario) @{ CACHE_LINT_AND_BIN = $value }
            Assert-Skip $result 'false' $label
            Assert-Verdict $result 'キャッシュ' '確かめられない' $label
            Assert-Warning $result 'キャッシュ' $label
        }
    }

    Invoke-Case 'T12' {
        $directory = Join-Path $workDirectory 'not-a-file'
        [void][System.IO.Directory]::CreateDirectory($directory)
        $result = Invoke-Decide (New-Scenario) @{ GITHUB_STEP_SUMMARY = $directory }
        Assert-Skip $result 'false' '概要に書けない'
        Assert-Contains $result.Output '::warning::' '概要に書けないときの警告'
        Assert-True (-not $result.Output.Contains('skip=true')) "概要に書けないのに skip=true が出る: $($result.Output)"

        $result = Invoke-Decide (New-Scenario) @{ GITHUB_OUTPUT = $directory }
        Assert-True ($result.Code -eq 0) "出力に書けないときの終了コード $($result.Code): $($result.Output)"
        Assert-Contains $result.Output '::warning::' '出力に書けないときの警告'
        Assert-True (-not $result.Output.Contains('skip=true')) "出力に書けないのに skip=true が出る: $($result.Output)"
        Assert-Contains $result.Summary '結果を書き出せなかったので、すべて流す' '出力に書けないときの概要'

        $result = Invoke-Decide (New-Scenario) @{ GITHUB_REPOSITORY = '' }
        Assert-Skip $result 'false' 'GITHUB_REPOSITORY が空'
        Assert-Contains $result.Output '::warning::' 'GITHUB_REPOSITORY が空のときの警告'
        Assert-Equal 0 $result.Calls.Count 'GITHUB_REPOSITORY が空のときの問い合わせの回数'
    }

    Invoke-Case 'T13' {
        # 手元での実行。 引数で指定し、GitHub の環境変数はない
        $result = Invoke-Decide (New-Scenario) @{
            GITHUB_OUTPUT = $null; GITHUB_STEP_SUMMARY = $null
            GITHUB_REPOSITORY = $null; GITHUB_SHA = $null; BEFORE_SHA = $null
        } @('-Repository', $repository, '-Commit', $mainCommit, '-Before', $beforeCommit)
        Assert-True ($result.Code -eq 0) "終了コード $($result.Code): $($result.Output)"
        foreach ($name in $conditionNames) {
            Assert-Contains $result.Output "- $($name): 満たす。 " "標準出力の $name の結果"
        }
        Assert-Contains $result.Output 'skip=true' '標準出力の結果'
    }
} finally {
    if ([System.IO.Directory]::Exists($workDirectory)) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
