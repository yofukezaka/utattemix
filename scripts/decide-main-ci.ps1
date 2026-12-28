#Requires -Version 7
# main への push で、CI を省けるかを判定する。
# PowerShell 7 で `pwsh scripts/decide-main-ci.ps1 [-Repository <owner/repo>] [-Commit <sha>] [-Before <sha>]` として実行する。 gh が要る。
# キャッシュの有無は、環境変数 CACHE_TEST_LIB、CACHE_LINT_AND_BIN、CACHE_TEST_INTEGRATION の true か false で受ける。
#
# 出力: 条件ごとの結果と理由を、標準出力と GITHUB_STEP_SUMMARY に書き、結果を `skip=true` か `skip=false` で GITHUB_OUTPUT に書く。
# 終了コードは、どの場合も 0。 main の実行の成否を、テストと検査の結果だけで決めるためである。

[CmdletBinding()]
param(
    [string]$Repository = $env:GITHUB_REPOSITORY,
    # push で main の先頭になったコミット
    [string]$Commit = $env:GITHUB_SHA,
    # push の前の main のコミット
    [string]$Before = $env:BEFORE_SHA,
    # PR の一覧が空のときに、問い合わせ直すまでの秒数
    [int]$RetryIntervalSeconds = 5
)

$ErrorActionPreference = 'Stop'
# gh の失敗は終了コードで見る
$PSNativeCommandUseErrorActionPreference = $false

# CI が動かない範囲と同じ
$documentPatterns = @('docs/**', '**/*.md', '.claude/**')
# 上の範囲でも、ビルドかテストが読むので、文書とみなさないもの
$buildInputDocuments = @('LICENSE.md', 'crates/vox-app/assets/README.md')

# -ceq は文化に従う比較で、幅のない文字などを無視するので、使わない
function Test-Same([string]$Left, [string]$Right) {
    return [string]::Equals($Left, $Right, [System.StringComparison]::Ordinal)
}

# --- GitHub への問い合わせ ---

function Invoke-GitHubApi([string]$Path) {
    if (-not ($Repository -and $Commit -and $Before)) { throw 'Repository、Commit、Before のどれかが指定されていない' }
    $output = gh api "repos/$Repository/$Path"
    # gh は HTTP の失敗でも標準出力に JSON を出すので、中身より先に終了コードを見る
    if ($LASTEXITCODE -ne 0) { throw "gh api が失敗した (exit $LASTEXITCODE): $Path" }
    $text = $output -join "`n"
    if (-not $text.Trim()) { throw "応答が空である: $Path" }
    # -NoEnumerate がないと、1 件や 0 件の配列がほどける
    return , (ConvertFrom-Json -InputObject $text -NoEnumerate)
}

# ない項目は黙って $null になるので、使う項目はあることを確かめて取る
function Get-Field($Object, [string]$Name) {
    $property = if ($Object -is [System.Management.Automation.PSCustomObject]) { $Object.PSObject.Properties[$Name] }
    if (-not $property) { throw "応答に $Name がない" }
    return , $property.Value
}

function Assert-List($Value, [string]$Name) {
    if ($Value -isnot [object[]]) { throw "応答の $Name が一覧でない" }
}

# このコミットをマージした PR の head。 PR が 1 つに決まらなければ、Head は $null
function Find-MergedPull {
    for ($attempt = 1; ; $attempt++) {
        $pulls = Invoke-GitHubApi "commits/$Commit/pulls?per_page=100"
        Assert-List $pulls 'PR の一覧'
        # マージの直後は、まだ返らないことがある
        if ($pulls.Count -gt 0 -or $attempt -ge 6) { break }
        Start-Sleep -Seconds $RetryIntervalSeconds
    }
    if ($pulls.Count -ge 100) { throw 'PR の一覧が切れている (100 件以上ある)' }

    $merged = @(foreach ($pull in $pulls) {
            $base = Get-Field (Get-Field $pull 'base') 'ref'
            $mergedAt = Get-Field $pull 'merged_at'
            $mergeCommit = Get-Field $pull 'merge_commit_sha'
            $head = Get-Field (Get-Field $pull 'head') 'sha'
            if ((Test-Same $base 'main') -and $null -ne $mergedAt) { @{ MergeCommit = $mergeCommit; Head = $head } }
        })
    if ($merged.Count -ne 1) { return @{ Head = $null; Reason = "main にマージした PR が $($merged.Count) 件ある" } }
    if (-not (Test-Same $merged[0].MergeCommit $Commit)) {
        return @{ Head = $null; Reason = 'PR のマージのコミットが、このコミットでない' }
    }
    return @{ Head = $merged[0].Head; Reason = '' }
}

# パスから、Fields の値を並べた文字を引く。 フォルダの行は、中のファイルで比べるので入れない
function Get-TreeFiles([string]$Sha, [string[]]$Fields) {
    $response = Invoke-GitHubApi "git/trees/$($Sha)?recursive=1"
    if (-not (Test-Same (Get-Field $response 'sha') $Sha)) { throw "別のツリーの応答が返った: $Sha" }
    $truncated = Get-Field $response 'truncated'
    if ($truncated -isnot [bool] -or $truncated) { throw "ツリーの一覧が切れている: $Sha" }
    $entries = Get-Field $response 'tree'
    Assert-List $entries 'tree'
    # 大小だけが違うパスは、別のファイルである
    $files = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)
    foreach ($entry in $entries) {
        $path = Get-Field $entry 'path'
        $type = Get-Field $entry 'type'
        $values = foreach ($field in $Fields) { Get-Field $entry $field }
        if (-not (Test-Same $type 'tree')) { $files.Add($path, $values -join ' ') }
    }
    return $files
}

# 片方にしかないパスと、値の違うパス
function Get-DifferentPaths($Left, $Right) {
    $paths = [System.Collections.Generic.SortedSet[string]]::new([System.StringComparer]::Ordinal)
    foreach ($files in $Left, $Right) {
        # ファイル名が Keys だと、.Keys はその値を返すので、get_Keys() を使う
        foreach ($path in $files.get_Keys()) { [void]$paths.Add($path) }
    }
    foreach ($path in $paths) {
        if (-not ($Left.ContainsKey($path) -and $Right.ContainsKey($path) -and (Test-Same $Left[$path] $Right[$path]))) { $path }
    }
}

function Test-Document([string]$Path) {
    if ([System.Array]::IndexOf($buildInputDocuments, $Path) -ge 0) { return $false }
    foreach ($pattern in $documentPatterns) {
        # `**/` は、フォルダがなくても合う
        $expression = [regex]::Escape($pattern).Replace('\*\*/', '(?:.*/)?').Replace('\*\*', '.*').Replace('\*', '[^/]*')
        if ($Path -cmatch "\A(?s:$expression)\z") { return $true }
    }
    return $false
}

function Format-Paths([string[]]$Paths) {
    $text = ($Paths | Select-Object -First 5) -join '、'
    if ($Paths.Count -gt 5) { $text += "、ほか $($Paths.Count - 5) 個" }
    return $text
}

# --- 条件 ---

function New-Verdict([bool]$Met, [string]$Reason) {
    return @{ Status = $Met ? '満たす' : '満たさない'; Reason = $Reason }
}

function Test-PullMerge {
    $response = Invoke-GitHubApi "git/commits/$Commit"
    if (-not (Test-Same (Get-Field $response 'sha') $Commit)) { throw '別のコミットの応答が返った' }
    $parents = Get-Field $response 'parents'
    Assert-List $parents 'parents'
    $parentShas = @(foreach ($parent in $parents) { Get-Field $parent 'sha' })
    if ($parentShas.Count -ne 1) { return New-Verdict $false "コミットの親が $($parentShas.Count) 個ある" }
    if (-not (Test-Same $parentShas[0] $Before)) { return New-Verdict $false 'コミットの親が、push の前の main でない' }
    # PR のブランチを main へ直接 push しても、GitHub はマージ済みとして扱うことがある
    if (Test-Same $pull.Head $Commit) { return New-Verdict $false 'コミットが PR の head そのものである' }
    return New-Verdict $true 'PR のマージで入ったコミットである'
}

function Test-LastRun {
    $head = $pull.Head
    $response = Invoke-GitHubApi "actions/workflows/ci.yml/runs?head_sha=$head&event=pull_request&per_page=100"
    $total = Get-Field $response 'total_count'
    $runs = Get-Field $response 'workflow_runs'
    Assert-List $runs 'workflow_runs'
    if ($total -ne $runs.Count) { throw "実行の一覧が切れている (全 $total 件のうち $($runs.Count) 件)" }
    $latest = $null
    foreach ($run in $runs) {
        if (-not ((Test-Same (Get-Field $run 'head_sha') $head) -and (Test-Same (Get-Field $run 'event') 'pull_request'))) {
            throw '頼んでいない実行が返った'
        }
        $entry = @{
            Number     = [long](Get-Field $run 'run_number')
            Status     = Get-Field $run 'status'
            Conclusion = Get-Field $run 'conclusion'
        }
        # 応答の並びに頼らない
        if (-not $latest -or $entry.Number -gt $latest.Number) { $latest = $entry }
    }
    if (-not $latest) { return New-Verdict $false 'PR の head に対する実行がない' }
    $met = (Test-Same $latest.Status 'completed') -and (Test-Same $latest.Conclusion 'success')
    return New-Verdict $met "いちばん新しい実行 (run_number $($latest.Number)) は status=$($latest.Status)、conclusion=$($latest.Conclusion)"
}

function Test-Contents {
    $fields = 'mode', 'type', 'sha'
    $different = @(Get-DifferentPaths (Get-TreeFiles $pull.Head $fields) (Get-TreeFiles $Commit $fields) |
            Where-Object { -not (Test-Document $_) })
    if ($different.Count -gt 0) { return New-Verdict $false "PR の head と違うファイル: $(Format-Paths $different)" }
    return New-Verdict $true '文書を除き、PR の head と同じ'
}

function Test-Dependencies {
    # ワークフローが変わると、キャッシュを作り直す必要があるので、依存と同じに扱う
    $pattern = '(?:\A|/)(?:Cargo\.toml|Cargo\.lock|rust-toolchain\.toml|\.cargo/config\.toml)\z|\A\.github/workflows/(?:ci|main)\.yml\z'
    $different = @(Get-DifferentPaths (Get-TreeFiles $Before 'sha') (Get-TreeFiles $Commit 'sha') |
            Where-Object { $_ -cmatch $pattern })
    if ($different.Count -gt 0) { return New-Verdict $false "push の前の main と違うファイル: $(Format-Paths $different)" }
    return New-Verdict $true 'push の前の main と同じ'
}

function Test-Caches {
    $met = $true
    $known = $true
    $found = foreach ($name in 'CACHE_TEST_LIB', 'CACHE_LINT_AND_BIN', 'CACHE_TEST_INTEGRATION') {
        $value = [string][System.Environment]::GetEnvironmentVariable($name)
        if (-not (Test-Same $value 'true')) {
            $met = $false
            if (-not (Test-Same $value 'false')) { $known = $false }
        }
        "$name='$value'"
    }
    if (-not $known) { throw "キャッシュの有無が分からない: $($found -join '、')" }
    return New-Verdict $met ($found -join '、')
}

# 問い合わせの失敗は、その条件を「確かめられない」にして、ほかの条件は調べ続ける
function Get-Verdict([string]$Name, [scriptblock]$Check, [switch]$NeedsPull) {
    try {
        if ($NeedsPull -and $pullError) { throw $pullError }
        # PR が決まらないと、head を問い合わせられない
        $verdict = if ($NeedsPull -and -not $pull.Head) { New-Verdict $false $pull.Reason } else { & $Check }
    } catch {
        $verdict = @{ Status = '確かめられない'; Reason = $_.Exception.Message }
    }
    $verdict.Name = $Name
    $verdict.Reason = $verdict.Reason -replace '[\r\n]+', ' '
    return $verdict
}

# --- 判定 ---

$utf8 = [System.Text.UTF8Encoding]::new($false)
$warning = '::warning::main の CI を省けるか確かめられなかったので、すべて流す'
$skip = $false
$previousEncoding = [Console]::OutputEncoding
try {
    try {
        # gh の出力を読むことと、日本語を書くことのために、実行の間だけ UTF-8 にする
        [Console]::OutputEncoding = $utf8
        $pull = $null
        $pullError = $null
        try { $pull = Find-MergedPull } catch { $pullError = "PR を確かめられない: $($_.Exception.Message)" }
        $verdicts = @(
            Get-Verdict 'PR のマージ' { Test-PullMerge } -NeedsPull
            Get-Verdict 'PR の最後の CI' { Test-LastRun } -NeedsPull
            Get-Verdict '中身' { Test-Contents } -NeedsPull
            Get-Verdict '依存と Rust の版' { Test-Dependencies }
            Get-Verdict 'キャッシュ' { Test-Caches }
        )
        $allMet = @($verdicts | Where-Object { Test-Same $_.Status '満たす' }).Count -eq $verdicts.Count

        $summary = @("## main の CI: $($allMet ? '省いた' : 'すべて流す')", '') +
            @($verdicts | ForEach-Object { "- $($_.Name): $($_.Status)。 $($_.Reason)" })
        Write-Output $summary
        foreach ($verdict in $verdicts | Where-Object { Test-Same $_.Status '確かめられない' }) {
            Write-Output "$($warning): $($verdict.Name): $($verdict.Reason)"
        }
        if ($env:GITHUB_STEP_SUMMARY) {
            [System.IO.File]::AppendAllText($env:GITHUB_STEP_SUMMARY, ($summary -join "`n") + "`n", $utf8)
        }
        # すべてを終えた後にだけ、省くと決める
        $skip = $allMet
    } catch {
        Write-Output "$($warning): 判定: $($_.Exception.Message -replace '[\r\n]+', ' ')"
    }
    if ($env:GITHUB_OUTPUT) {
        try {
            [System.IO.File]::AppendAllText($env:GITHUB_OUTPUT, "skip=$($skip ? 'true' : 'false')`n", $utf8)
        } catch {
            $skip = $false
            Write-Output "$($warning): 結果の書き出し: $($_.Exception.Message -replace '[\r\n]+', ' ')"
            # 概要が「省いた」のまま残らないようにする。 追記できなくても、すべて流すことは変わらない
            if ($env:GITHUB_STEP_SUMMARY) {
                try {
                    [System.IO.File]::AppendAllText($env:GITHUB_STEP_SUMMARY, "`n結果を書き出せなかったので、すべて流す`n", $utf8)
                } catch { }
            }
        }
    }
    Write-Output "skip=$($skip ? 'true' : 'false')"
} finally {
    [Console]::OutputEncoding = $previousEncoding
}
exit 0
