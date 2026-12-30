#Requires -Version 7
# scripts/get-package-dlls.ps1 を確かめる。
# PowerShell 7 で `pwsh scripts/test-package-dlls.ps1` として実行する。 引数はない。 ネットは使わない。
# 作り物のルートを一時フォルダに作り、入手元を file:/// の URL にして流す。 このリポジトリの target/ には触れない。
#
# 出力: 1 件ごとに `D1 ok` か `D1 NG: 理由`。 1 つでも NG なら終了コード 1。

$ErrorActionPreference = 'Stop'

$repositoryRoot = Split-Path -Parent $PSScriptRoot
# 自分で作るフォルダ。 最後に消すのはこのフォルダだけ
$workDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('utattemix-dlls-test-' + [guid]::NewGuid().ToString('N'))
$utf8 = [System.Text.UTF8Encoding]::new($false)
$script:failureCount = 0

# 作り物の DLL の中身と、その SHA-256
$firstName = 'first.dll'
$firstContent = 'fake first dll'
$firstHash = 'a4a6cd2679701f517c26c8a5ac351ef9385a8d701cf400cdd870c47f705114ca'
$secondName = 'second.dll'
$secondContent = 'fake second dll'
$secondHash = 'cb0bc898267276ed24ccf6b92a16ff802a65d6b489330107269efa6c3e7a78a6'
$secondEntry = 'build/native/bin/x64/second.dll'

function Set-TextFile([string]$Path, [string]$Content) {
    [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($Path))
    [System.IO.File]::WriteAllText($Path, $Content, $utf8)
}

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Assert-Equal([string]$Expected, [string]$Actual, [string]$Message) {
    Assert-True ($Expected -ceq $Actual) "$Message (期待: $Expected / 実際: $Actual)"
}

function Assert-Contains([string]$Text, [string]$Part, [string]$Message) {
    Assert-True ($Text.Contains($Part, [System.StringComparison]::Ordinal)) "$Message (含まれない: $Part)"
}

function Get-FileUrl([string]$Path) {
    return ([uri]$Path).AbsoluteUri
}

# 直接の DLL (first) と、ZIP の中の DLL (second) を指す一覧
function New-DllList($Fixture) {
    return @(
        [ordered]@{ name = $firstName; version = '1.0.0'; url = Get-FileUrl $Fixture.FirstSource; entry = $null; sha256 = $firstHash }
        [ordered]@{ name = $secondName; version = '2.0.0'; url = Get-FileUrl $Fixture.SecondSource; entry = $secondEntry; sha256 = $secondHash }
    )
}

function Set-DllList($Fixture, [object[]]$List) {
    Set-TextFile (Join-Path $Fixture.Root 'packaging/separator-dlls.json') (ConvertTo-Json -InputObject $List)
}

# 作り物のルートと、入手元のファイル
function New-Fixture([string]$Name) {
    $base = Join-Path $workDirectory $Name
    $root = Join-Path $base 'root'
    $sources = Join-Path $base 'sources'
    [void][System.IO.Directory]::CreateDirectory((Join-Path $root 'scripts'))
    Copy-Item -LiteralPath (Join-Path $repositoryRoot 'scripts/get-package-dlls.ps1') -Destination (Join-Path $root 'scripts')
    $fixture = @{
        Base         = $base
        Root         = $root
        FirstSource  = Join-Path $sources $firstName
        SecondSource = Join-Path $sources 'second.nupkg'
        Cache        = Join-Path $root 'target/package-dlls'
    }
    Set-TextFile $fixture.FirstSource $firstContent
    $archive = [System.IO.Compression.ZipFile]::Open($fixture.SecondSource, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        $stream = $archive.CreateEntry($secondEntry).Open()
        try { $stream.Write($utf8.GetBytes($secondContent)) } finally { $stream.Dispose() }
    } finally {
        $archive.Dispose()
    }
    Set-DllList $fixture (New-DllList $fixture)
    return $fixture
}

# 子のプロセスで流す。 出力は、コンソールの文字コードで化けないように、子の中で UTF-8 のファイルに書いて読む。
# 作業フォルダは $workDirectory で、相対の -Destination はここから見る
function Invoke-Get($Fixture, [string]$Destination = '') {
    $runner = Join-Path $workDirectory 'run.ps1'
    Set-TextFile $runner @'
param([string]$ScriptPath, [string]$OutputPath, [string]$Destination)
$lines = [System.Collections.Generic.List[string]]::new()
try {
    $rest = @{}
    if ($Destination) { $rest.Destination = $Destination }
    & $ScriptPath @rest | ForEach-Object { $lines.Add([string]$_) }
    $code = 0
} catch {
    $lines.Add([string]$_)
    $code = 1
}
[System.IO.File]::WriteAllLines($OutputPath, $lines, [System.Text.UTF8Encoding]::new($false))
exit $code
'@
    $outputPath = Join-Path $workDirectory ('output-' + [guid]::NewGuid().ToString('N') + '.txt')
    $info = [System.Diagnostics.ProcessStartInfo]::new([System.Environment]::ProcessPath)
    foreach ($argument in '-NoProfile', '-File', $runner, '-ScriptPath', (Join-Path $Fixture.Root 'scripts/get-package-dlls.ps1'), '-OutputPath', $outputPath) {
        $info.ArgumentList.Add($argument)
    }
    if ($Destination) { $info.ArgumentList.Add('-Destination'); $info.ArgumentList.Add($Destination) }
    $info.WorkingDirectory = $workDirectory
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $process = [System.Diagnostics.Process]::Start($info)
    $standardOutput = $process.StandardOutput.ReadToEndAsync()
    $standardError = $process.StandardError.ReadToEndAsync()
    $process.WaitForExit()
    $lines = @(if ([System.IO.File]::Exists($outputPath)) { [System.IO.File]::ReadAllLines($outputPath, $utf8) })
    return @{ Code = $process.ExitCode; Lines = $lines; Output = (($lines + $standardOutput.Result + $standardError.Result) -join "`n") }
}

function Assert-Success($Result) {
    Assert-True ($Result.Code -eq 0) "成功するはずが終了コード $($Result.Code): $($Result.Output)"
}

function Assert-Failure($Result, [string]$Part) {
    Assert-True ($Result.Code -ne 0) "失敗するはずが終了コード 0: $($Result.Output)"
    Assert-Contains $Result.Output $Part "失敗の出力: $($Result.Output)"
    Assert-Contains $Result.Output 'もう一度実行する' "することがない: $($Result.Output)"
}

function Get-CachePath($Fixture, [string]$Hash, [string]$Name) {
    return Join-Path $Fixture.Cache "$Hash/$Name"
}

# 置き場所にあるファイルの名前を、序数の順に / でつないで返す
function Get-CacheNames($Fixture) {
    if (-not [System.IO.Directory]::Exists($Fixture.Cache)) { return '' }
    $names = [string[]]@(Get-ChildItem -LiteralPath $Fixture.Cache -Recurse -File -Force | ForEach-Object Name)
    [System.Array]::Sort($names, [System.StringComparer]::Ordinal)
    return $names -join ' / '
}

# 成功して、置き場所の 2 つの中身が合い、そのパスが 2 行出る
function Assert-Fetched($Fixture, $Result) {
    Assert-Success $Result
    $first = Get-CachePath $Fixture $firstHash $firstName
    $second = Get-CachePath $Fixture $secondHash $secondName
    Assert-Equal "$first`n$second" ($Result.Lines -join "`n") '出るパスが違う'
    Assert-Equal $firstContent ([System.IO.File]::ReadAllText($first, $utf8)) "$firstName の中身が違う"
    Assert-Equal $secondContent ([System.IO.File]::ReadAllText($second, $utf8)) "$secondName の中身が違う"
    Assert-Equal "$firstName / $secondName" (Get-CacheNames $Fixture) '置き場所に余分なファイルがある'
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

try {
    [void][System.IO.Directory]::CreateDirectory($workDirectory)

    Invoke-Case 'D1' {
        $f = New-Fixture 'd1'
        Assert-Fetched $f (Invoke-Get $f)
    }

    Invoke-Case 'D2' {
        foreach ($index in 0, 1) {
            $f = New-Fixture "d2-$index"
            $list = New-DllList $f
            $hash = $list[$index].sha256
            $list[$index].sha256 = $(if ($hash[0] -ceq '0') { '1' } else { '0' }) + $hash.Substring(1)
            Set-DllList $f @($list[$index])
            Assert-Failure (Invoke-Get $f) "$($list[$index].name) の SHA-256 が合わない"
            Assert-Equal '' (Get-CacheNames $f) "$($list[$index].name): 置き場所にファイルが残っている"
        }
    }

    Invoke-Case 'D3' {
        $f = New-Fixture 'd3'
        Assert-Success (Invoke-Get $f)
        [System.IO.File]::Delete($f.FirstSource)
        [System.IO.File]::Delete($f.SecondSource)
        Assert-Fetched $f (Invoke-Get $f)
    }

    Invoke-Case 'D4' {
        $f = New-Fixture 'd4'
        Set-TextFile (Get-CachePath $f $firstHash $firstName) 'broken'
        Set-TextFile (Get-CachePath $f $secondHash $secondName) ''
        Assert-Fetched $f (Invoke-Get $f)

        Set-TextFile (Get-CachePath $f $firstHash $firstName) 'broken'
        [System.IO.File]::Delete($f.FirstSource)
        Assert-Failure (Invoke-Get $f) "$firstName を取れない"
        Assert-True (-not [System.IO.File]::Exists((Get-CachePath $f $firstHash $firstName))) '違う中身が置き場所に残っている'
    }

    Invoke-Case 'D5' {
        $f = New-Fixture 'd5-url'
        [System.IO.File]::Delete($f.FirstSource)
        Assert-Failure (Invoke-Get $f) "$firstName を取れない"
        Assert-Equal '' (Get-CacheNames $f) 'URL の先がないのに、置き場所にファイルが残っている'

        $f = New-Fixture 'd5-entry'
        $list = New-DllList $f
        $list[1].entry = 'build/native/bin/x64/none.dll'
        Set-DllList $f @($list[1])
        Assert-Failure (Invoke-Get $f) 'build/native/bin/x64/none.dll がない'
        Assert-Equal '' (Get-CacheNames $f) 'entry がないのに、置き場所にファイルが残っている'
    }

    Invoke-Case 'D6' {
        $f = New-Fixture "d6 空白 と ' の場所"
        Assert-Fetched $f (Invoke-Get $f (Join-Path $f.Base "出力 の '先"))
        Assert-Equal $secondContent ([System.IO.File]::ReadAllText((Join-Path $f.Base "出力 の '先/$secondName"), $utf8)) '写した中身が違う'
    }

    Invoke-Case 'D7' {
        $f = New-Fixture 'd7'
        # 相対の指定は、呼んだ側の今いる場所から見る。 ないフォルダは作り、あるファイルは上書きする
        Set-TextFile (Join-Path $workDirectory "d7-destination/sub/$firstName") 'old'
        Assert-Fetched $f (Invoke-Get $f 'd7-destination/sub')
        Assert-Equal $firstContent ([System.IO.File]::ReadAllText((Join-Path $workDirectory "d7-destination/sub/$firstName"), $utf8)) "$firstName が写っていない"
        Assert-Equal $secondContent ([System.IO.File]::ReadAllText((Join-Path $workDirectory "d7-destination/sub/$secondName"), $utf8)) "$secondName が写っていない"
    }

    Invoke-Case 'D8' {
        $cases = @(
            @{ Property = 'name'; Value = 'sub/first.dll' }
            @{ Property = 'name'; Value = 'sub\first.dll' }
            @{ Property = 'name'; Value = '..' }
            @{ Property = 'name'; Value = '' }
            @{ Property = 'sha256'; Value = $firstHash.ToUpperInvariant() }
            @{ Property = 'sha256'; Value = $firstHash.Substring(1) }
            @{ Property = 'sha256'; Value = 'g' + $firstHash.Substring(1) }
            @{ Property = 'sha256'; Value = $firstHash + '0' }
        )
        for ($i = 0; $i -lt $cases.Count; $i++) {
            $case = $cases[$i]
            $f = New-Fixture "d8-$i"
            $list = New-DllList $f
            # 悪い指定は後ろに置く。 1 つでも悪ければ、何も取り寄せない
            $list[1][$case.Property] = $case.Value
            Set-DllList $f $list
            Assert-Failure (Invoke-Get $f) "separator-dlls.json の $($case.Property)"
            Assert-Equal '' (Get-CacheNames $f) "$($case.Property) = $($case.Value): 取り寄せている"
        }
        # 一覧が空だと、DLL を足し忘れた ZIP ができるので失敗する
        $f = New-Fixture 'd8-empty'
        Set-DllList $f @()
        Assert-Failure (Invoke-Get $f) 'separator-dlls.json に DLL が 1 つもない'
    }
    Invoke-Case 'D9' {
        $f = New-Fixture 'd9'
        # 一時の失敗とはみなされない失敗 (入手元が少しの間ない) も、curl にやり直させる
        [System.IO.File]::Delete($f.FirstSource)
        Set-DllList $f @((New-DllList $f)[0])
        $restore = Start-ThreadJob -ArgumentList $f.FirstSource, $firstContent {
            param($Path, $Content)
            Start-Sleep -Seconds 3
            [System.IO.File]::WriteAllText($Path, $Content)
        }
        try {
            Assert-Success (Invoke-Get $f)
        } finally {
            [void]($restore | Wait-Job)
            $restore | Remove-Job
        }
        Assert-Equal $firstContent ([System.IO.File]::ReadAllText((Get-CachePath $f $firstHash $firstName), $utf8)) "$firstName の中身が違う"
    }

} finally {
    if ([System.IO.Directory]::Exists($workDirectory)) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
