#Requires -Version 7
# scripts/build-package.ps1 を、作り物の cargo で確かめる。
# PowerShell 7 で実行する。 本物のビルドはせず、ネットも使わない。
# 偽の cargo は、引数の渡り方を本物と同じにするため、rustc でこの場で実行ファイルにする。
# 環境変数は子のプロセスだけで変えるので、呼んだ側には残らない。
#
# 出力: 1 件ごとに `P1 ok` か `P1 NG: 理由`。 1 つでも NG なら終了コード 1。

$ErrorActionPreference = 'Stop'

$repositoryRoot = Split-Path -Parent $PSScriptRoot
# 自分で作るフォルダ。 最後に消すのはこのフォルダだけ
$workDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('utattemix-package-test-' + [guid]::NewGuid().ToString('N'))
$utf8 = [System.Text.UTF8Encoding]::new($false)
$script:failureCount = 0

$zipName = 'utattemix-9.8.7-windows-x64.zip'
$sumName = 'utattemix-9.8.7-windows-x64.zip.sha256'
$folderName = 'utattemix-9.8.7-windows-x64'
$otherZipName = 'utattemix-1.0.0-windows-x64.zip'
$otherSumName = 'utattemix-1.0.0-windows-x64.zip.sha256'
$readmeName = 'はじめにお読みください.txt'
# ZIP の中の文書の名前と、元の文書
$documents = [ordered]@{
    $readmeName                 = 'packaging/readme.txt'
    'LICENSE.txt'               = 'LICENSE.md'
    'THIRD-PARTY-NOTICES.txt'   = 'THIRD-PARTY-NOTICES.txt'
}

# 偽の cargo。 FAKE_CARGO_STATE のフォルダに引数と作業フォルダを書き、そこの指示どおりに終わる
$fakeCargoSource = @'
use std::{env, fs, path::PathBuf, process::exit};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let state = PathBuf::from(env::var_os("FAKE_CARGO_STATE").expect("FAKE_CARGO_STATE"));
    let command = args.first().cloned().unwrap_or_default();
    let cwd = env::current_dir().expect("cwd");
    fs::write(state.join(format!("{command}-args.txt")), args.join("\n")).expect("args");
    fs::write(state.join(format!("{command}-cwd.txt")), cwd.display().to_string()).expect("cwd");
    if let Ok(code) = fs::read_to_string(state.join(format!("{command}-exit.txt"))) {
        eprintln!("fake cargo {command} failed");
        exit(code.trim().parse().expect("exit code"));
    }
    match command.as_str() {
        "metadata" => {
            print!("{}", fs::read_to_string(state.join("metadata.json")).expect("metadata"));
        }
        "build" => {
            let position = args.iter().position(|a| a == "--target-dir").expect("--target-dir");
            let out = PathBuf::from(&args[position + 1]).join("x86_64-pc-windows-msvc/release");
            fs::create_dir_all(&out).expect("target");
            let built = state.join("utattemix.exe");
            if built.exists() {
                fs::copy(built, out.join("utattemix.exe")).expect("copy");
            }
        }
        _ => exit(2),
    }
}
'@

function Set-TextFile([string]$Path, $Content) {
    [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($Path))
    if ($Content -is [byte[]]) {
        [System.IO.File]::WriteAllBytes($Path, $Content)
    } else {
        [System.IO.File]::WriteAllText($Path, [string]$Content, $utf8)
    }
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

function Assert-NotContains([string]$Text, [string]$Part, [string]$Message) {
    Assert-True (-not $Text.Contains($Part, [System.StringComparison]::Ordinal)) "$Message (含まれる: $Part)"
}

# 作り物のリポジトリと、偽の cargo への指示を置くフォルダ
function New-Fixture([string]$Name) {
    $root = Join-Path $workDirectory "$Name/root"
    $state = Join-Path $workDirectory "$Name/state"
    [void][System.IO.Directory]::CreateDirectory($root)
    [void][System.IO.Directory]::CreateDirectory($state)
    foreach ($source in 'scripts', 'packaging', 'LICENSE.md', 'THIRD-PARTY-NOTICES.txt') {
        Copy-Item -LiteralPath (Join-Path $repositoryRoot $source) -Destination $root -Recurse
    }
    Set-TextFile (Join-Path $state 'metadata.json') '{"packages":[{"name":"vox-core","version":"0.0.1"},{"name":"vox-app","version":"9.8.7"}]}'
    Set-TextFile (Join-Path $state 'utattemix.exe') 'fake exe 1'
    return @{ Root = $root; State = $state; Dist = Join-Path $root 'dist' }
}

# 対象のスクリプトを子のプロセスで流す。 子の標準出力はコンソールの文字コードで読み書きされ、
# 同じコンソールのほかのプロセスが文字コードを変えると化けるので、子の中で UTF-8 のファイルに書いて読む。
# $Environment の値が $null の変数は、子から消す
function Invoke-Script($Fixture, [string]$ScriptPath, [System.Collections.IDictionary]$Environment = @{}) {
    $runner = Join-Path $workDirectory 'run.ps1'
    Set-TextFile $runner @'
param([string]$ScriptPath, [string]$OutputPath)
$lines = [System.Collections.Generic.List[string]]::new()
try {
    & $ScriptPath *>&1 | ForEach-Object { $lines.Add([string]$_) }
    $code = $LASTEXITCODE
} catch {
    $lines.Add([string]$_)
    $code = 1
}
[System.IO.File]::WriteAllLines($OutputPath, $lines, [System.Text.UTF8Encoding]::new($false))
exit $code
'@
    $outputPath = Join-Path $workDirectory ('output-' + [guid]::NewGuid().ToString('N') + '.txt')
    $run = Invoke-Pwsh $Fixture @('-File', $runner, '-ScriptPath', $ScriptPath, '-OutputPath', $outputPath) $Environment
    $lines = @(if ([System.IO.File]::Exists($outputPath)) { [System.IO.File]::ReadAllLines($outputPath, $utf8) })
    return @{ Code = $run.Code; Lines = $lines; Output = (($lines + $run.Console) -join "`n") }
}

function Invoke-Pwsh($Fixture, [string[]]$Arguments, [System.Collections.IDictionary]$Environment) {
    $info = [System.Diagnostics.ProcessStartInfo]::new([System.Environment]::ProcessPath)
    foreach ($argument in @('-NoProfile') + $Arguments) { $info.ArgumentList.Add($argument) }
    # リポジトリの外から呼ぶ。 スクリプトは、今いるフォルダでなく自分の場所からルートを決める
    $info.WorkingDirectory = $workDirectory
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.Environment['PATH'] = (Join-Path $workDirectory 'fake-bin') + [System.IO.Path]::PathSeparator + $env:PATH
    $info.Environment['FAKE_CARGO_STATE'] = $Fixture.State
    foreach ($name in 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'CARGO_HOME') { [void]$info.Environment.Remove($name) }
    foreach ($name in $Environment.Keys) {
        if ($null -eq $Environment[$name]) {
            [void]$info.Environment.Remove($name)
        } else {
            $info.Environment[$name] = [string]$Environment[$name]
        }
    }
    $process = [System.Diagnostics.Process]::Start($info)
    $standardOutput = $process.StandardOutput.ReadToEndAsync()
    $standardError = $process.StandardError.ReadToEndAsync()
    $process.WaitForExit()
    return @{ Code = $process.ExitCode; Console = @($standardOutput.Result, $standardError.Result) }
}

function Invoke-Build($Fixture, [System.Collections.IDictionary]$Environment = @{}) {
    return Invoke-Script $Fixture (Join-Path $Fixture.Root 'scripts/build-package.ps1') $Environment
}

function Assert-Success($Result) {
    Assert-True ($Result.Code -eq 0) "成功するはずが終了コード $($Result.Code): $($Result.Output)"
}

function Assert-Failure($Result, [string]$Part) {
    Assert-True ($Result.Code -ne 0) "失敗するはずが終了コード 0: $($Result.Output)"
    Assert-Contains $Result.Output $Part "失敗の出力: $($Result.Output)"
}

# dist の中のファイルとフォルダの名前を、序数の順に / でつないで返す
function Get-DistNames($Fixture) {
    if (-not [System.IO.Directory]::Exists($Fixture.Dist)) { return '' }
    $names = [string[]]@(Get-ChildItem -LiteralPath $Fixture.Dist -Force | ForEach-Object Name)
    [System.Array]::Sort($names, [System.StringComparer]::Ordinal)
    return $names -join ' / '
}

# ZIP の項目の名前と中身
function Read-Zip($Fixture) {
    $path = Join-Path $Fixture.Dist $zipName
    Assert-True ([System.IO.File]::Exists($path)) "ZIP ができていない: $zipName"
    $entries = [ordered]@{}
    $archive = [System.IO.Compression.ZipFile]::OpenRead($path)
    try {
        foreach ($entry in $archive.Entries) {
            $memory = [System.IO.MemoryStream]::new()
            $stream = $entry.Open()
            try { $stream.CopyTo($memory) } finally { $stream.Dispose() }
            $entries[$entry.FullName] = $memory.ToArray()
        }
    } finally {
        $archive.Dispose()
    }
    return $entries
}

# ZIP の中央のディレクトリを読み、項目の名前 (UTF-8 として読む) と汎用のフラグを返す
function Read-ZipFlags([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $end = $bytes.Length - 22
    while ($end -ge 0 -and [System.BitConverter]::ToUInt32($bytes, $end) -ne 0x06054b50) { $end-- }
    Assert-True ($end -ge 0) 'ZIP の終わりの印がない'
    $count = [System.BitConverter]::ToUInt16($bytes, $end + 10)
    $offset = [int][System.BitConverter]::ToUInt32($bytes, $end + 16)
    $flags = [ordered]@{}
    for ($i = 0; $i -lt $count; $i++) {
        $nameLength = [System.BitConverter]::ToUInt16($bytes, $offset + 28)
        $name = [System.Text.Encoding]::UTF8.GetString($bytes, $offset + 46, $nameLength)
        $flags[$name] = [int][System.BitConverter]::ToUInt16($bytes, $offset + 8)
        $offset += 46 + $nameLength + [System.BitConverter]::ToUInt16($bytes, $offset + 30) + [System.BitConverter]::ToUInt16($bytes, $offset + 32)
    }
    return $flags
}

# BOM と CRLF を確かめ、LF にそろえた本文を返す
function ConvertFrom-PackagedText([byte[]]$Bytes, [string]$Name) {
    Assert-True ($Bytes.Length -gt 3 -and $Bytes[0] -eq 0xEF -and $Bytes[1] -eq 0xBB -and $Bytes[2] -eq 0xBF) "$Name に BOM がない"
    $text = $utf8.GetString($Bytes, 3, $Bytes.Length - 3)
    Assert-True (-not $text.StartsWith([string][char]0xFEFF, [System.StringComparison]::Ordinal)) "$Name の BOM が 2 つある"
    Assert-True (-not [regex]::IsMatch($text, '(?<!\r)\n')) "$Name に単独の LF がある"
    Assert-True (-not [regex]::IsMatch($text, '\r(?!\n)')) "$Name に単独の CR がある"
    return $text.Replace("`r`n", "`n")
}

# .sha256 の形と値を確かめる
function Assert-Checksum($Fixture) {
    $sumPath = Join-Path $Fixture.Dist $sumName
    Assert-True ([System.IO.File]::Exists($sumPath)) "照合用の値のファイルがない: $sumName"
    $bytes = [System.IO.File]::ReadAllBytes($sumPath)
    Assert-True ($bytes.Length -gt 0 -and $bytes[0] -ne 0xEF) '.sha256 に BOM がある'
    $text = $utf8.GetString($bytes)
    Assert-True ($text -cmatch '\A[0-9a-f]{64}  utattemix-9\.8\.7-windows-x64\.zip\n\z') ".sha256 の形が違う: $text"
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hash = [Convert]::ToHexString($sha.ComputeHash([System.IO.File]::ReadAllBytes((Join-Path $Fixture.Dist $zipName)))).ToLowerInvariant()
    } finally {
        $sha.Dispose()
    }
    Assert-Equal $hash $text.Substring(0, 64) '.sha256 の値が ZIP と合わない'
}

function Add-DistFile($Fixture, [string]$Name, [string]$Content = 'old') {
    Set-TextFile (Join-Path $Fixture.Dist $Name) $Content
}

function Get-DistText($Fixture, [string]$Name) {
    return [System.IO.File]::ReadAllText((Join-Path $Fixture.Dist $Name), $utf8)
}

# P6〜P9 で使う、失敗する条件。 Message は失敗の文に出る語
$scenarios = @(
    @{ Id = 'rustflags'; Environment = @{ RUSTFLAGS = '-C opt-level=3' }; Message = '環境変数 RUSTFLAGS' }
    @{ Id = 'encoded'; Environment = @{ CARGO_ENCODED_RUSTFLAGS = '-Copt-level=3' }; Message = '環境変数 CARGO_ENCODED_RUSTFLAGS' }
    @{ Id = 'readme'; Delete = 'packaging/readme.txt'; Message = 'packaging/readme.txt' }
    @{ Id = 'license'; Delete = 'LICENSE.md'; Message = 'LICENSE.md' }
    @{ Id = 'notices'; Delete = 'THIRD-PARTY-NOTICES.txt'; Message = 'THIRD-PARTY-NOTICES.txt' }
    @{ Id = 'build'; State = 'build-exit.txt'; Message = 'cargo build が失敗した' }
    @{ Id = 'metadata'; State = 'metadata-exit.txt'; Message = 'cargo metadata が失敗した'; KeepsPrevious = $true }
)

function New-ScenarioFixture([string]$Name, $Scenario) {
    $fixture = New-Fixture $Name
    if ($Scenario.Delete) { Remove-Item -LiteralPath (Join-Path $fixture.Root $Scenario.Delete) }
    if ($Scenario.State) { Set-TextFile (Join-Path $fixture.State $Scenario.State) '1' }
    return $fixture
}

function Assert-Scenario([string]$Prefix, $Scenario) {
    $fixture = New-ScenarioFixture "$Prefix-$($Scenario.Id)" $Scenario
    $environment = if ($Scenario.Environment) { $Scenario.Environment } else { @{} }
    Assert-Failure (Invoke-Build $fixture $environment) $Scenario.Message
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
    $fakeBin = Join-Path $workDirectory 'fake-bin'
    [void][System.IO.Directory]::CreateDirectory($fakeBin)
    Set-TextFile (Join-Path $workDirectory 'fake-cargo.rs') $fakeCargoSource
    # rust-toolchain.toml の版を使うため、リポジトリのルートで呼ぶ
    Push-Location -LiteralPath $repositoryRoot
    try {
        rustc --edition 2021 -o (Join-Path $fakeBin 'cargo.exe') (Join-Path $workDirectory 'fake-cargo.rs')
        if ($LASTEXITCODE -ne 0) { throw "偽の cargo を作れない (rustc exit $LASTEXITCODE)" }
    } finally {
        Pop-Location
    }

    $main = New-Fixture 'main'
    $mainResult = Invoke-Build $main

    Invoke-Case 'P1' {
        Assert-Success $mainResult
        Assert-Equal "$zipName / $sumName" (Get-DistNames $main) 'dist の中身が違う'
        Assert-Equal (Join-Path $main.Dist $zipName) ([string]($mainResult.Lines | Select-Object -Last 1)) '最後の行が ZIP のパスでない'
    }

    Invoke-Case 'P2' {
        $entries = Read-Zip $main
        $names = [string[]]@($entries.Keys)
        [System.Array]::Sort($names, [System.StringComparer]::Ordinal)
        Assert-Equal "$folderName/LICENSE.txt / $folderName/THIRD-PARTY-NOTICES.txt / $folderName/utattemix.exe / $folderName/$readmeName" ($names -join ' / ') 'ZIP の項目が違う'
        Assert-Equal 'fake exe 1' ($utf8.GetString($entries["$folderName/utattemix.exe"])) '実行ファイルがビルドの結果でない'
        $flags = Read-ZipFlags (Join-Path $main.Dist $zipName)
        Assert-True ($flags.Contains("$folderName/$readmeName")) '日本語の名前が UTF-8 で記録されていない'
        Assert-True (($flags["$folderName/$readmeName"] -band 0x800) -ne 0) '日本語の名前に UTF-8 の印がない'
    }

    Invoke-Case 'P3' {
        $results = @{}
        foreach ($newLine in "`n", "`r`n") {
            $f = New-Fixture ('p3-' + $newLine.Length)
            $expected = @{}
            foreach ($name in $documents.Keys) {
                $path = Join-Path $f.Root $documents[$name]
                $text = [System.IO.File]::ReadAllText($path, $utf8).Replace("`r`n", "`n")
                Set-TextFile $path $text.Replace("`n", $newLine)
                $expected[$name] = $text.Replace('{{VERSION}}', '9.8.7')
            }
            Assert-Success (Invoke-Build $f)
            $entries = Read-Zip $f
            foreach ($name in $documents.Keys) {
                $bytes = $entries["$folderName/$name"]
                Assert-True ($expected[$name] -ceq (ConvertFrom-PackagedText $bytes $name)) "$name の本文が元と違う"
                $encoded = [Convert]::ToBase64String($bytes)
                if ($results.ContainsKey($name)) {
                    Assert-True ($results[$name] -ceq $encoded) "$name が、元の改行の違いで変わる"
                } else {
                    $results[$name] = $encoded
                }
            }
        }
    }

    Invoke-Case 'P4' { Assert-Checksum $main }

    Invoke-Case 'P5' {
        $entries = Read-Zip $main
        $text = ConvertFrom-PackagedText $entries["$folderName/$readmeName"] $readmeName
        Assert-Equal 'Utattemix 9.8.7' ($text.Split("`n")[0]) '説明の 1 行目が違う'
        Assert-NotContains $text '{{' '説明に印が残っている'
        Assert-NotContains $text '〔仮〕' '説明に仮の印が残っている'
        Assert-Contains $text '個別のお問い合わせは受け付けていません' '説明の文がない'
        Assert-Contains $text 'Utattemix は無保証です。' '説明の文がない'
        Assert-Contains $text '%LOCALAPPDATA%\Utattemix' '説明の文がない'
    }

    Invoke-Case 'P6' {
        Assert-Scenario 'p6' $scenarios[0]
        Assert-Scenario 'p6' $scenarios[1]
        # 空の値でも、cargo は設定の rustflags を使わなくなる
        Assert-Failure (Invoke-Build (New-Fixture 'p6-empty') @{ RUSTFLAGS = '' }) '環境変数 RUSTFLAGS'
        Assert-Success (Invoke-Build (New-Fixture 'p6-none'))
    }

    Invoke-Case 'P7' {
        foreach ($scenario in $scenarios[2..4]) { Assert-Scenario 'p7' $scenario }
    }

    Invoke-Case 'P8' {
        foreach ($scenario in $scenarios[5..6]) { Assert-Scenario 'p8' $scenario }
        # 直接呼んだときも、0 でない終了コードで終わる
        $f = New-ScenarioFixture 'p8-direct' $scenarios[5]
        $run = Invoke-Pwsh $f @('-File', (Join-Path $f.Root 'scripts/build-package.ps1')) @{}
        Assert-True ($run.Code -ne 0) '直接呼ぶと終了コードが 0 になる'
    }

    Invoke-Case 'P9' {
        foreach ($scenario in $scenarios) {
            foreach ($hasPrevious in $false, $true) {
                $f = New-ScenarioFixture "p9-$($scenario.Id)-$hasPrevious" $scenario
                Add-DistFile $f $otherZipName
                Add-DistFile $f $otherSumName
                if ($hasPrevious) {
                    Add-DistFile $f $zipName
                    Add-DistFile $f $sumName
                }
                $environment = if ($scenario.Environment) { $scenario.Environment } else { @{} }
                $result = Invoke-Build $f $environment
                Assert-Failure $result $scenario.Message
                $expected = "$otherZipName / $otherSumName"
                if ($hasPrevious -and $scenario.KeepsPrevious) {
                    $expected = "$otherZipName / $otherSumName / $zipName / $sumName"
                    Assert-Equal 'old' (Get-DistText $f $zipName) "$($scenario.Id): 前の ZIP が変わった"
                    Assert-Equal 'old' (Get-DistText $f $sumName) "$($scenario.Id): 前の .sha256 が変わった"
                }
                if ($scenario.KeepsPrevious) {
                    Assert-Contains $result.Output '今回のものではない' "$($scenario.Id): 残る ZIP の注意がない"
                }
                Assert-Equal $expected (Get-DistNames $f) "$($scenario.Id) (前のもの: $hasPrevious): dist の中身が違う"
            }
        }

        # ビルドは成功したのに、実行ファイルがない
        $f = New-Fixture 'p9-no-exe'
        Remove-Item -LiteralPath (Join-Path $f.State 'utattemix.exe')
        Add-DistFile $f $zipName
        Add-DistFile $f $sumName
        Assert-Failure (Invoke-Build $f) 'utattemix.exe がない'
        Assert-Equal '' (Get-DistNames $f) '実行ファイルがないとき、dist に残っている'

        # ZIP を置いた後の失敗 (.sha256 の場所がフォルダで、置けない)。 置いた ZIP も残さない
        $f = New-Fixture 'p9-late'
        Add-DistFile $f "$sumName/keep.txt"
        Assert-Failure (Invoke-Build $f) $sumName
        Assert-Equal $sumName (Get-DistNames $f) '途中の失敗で、作りかけか ZIP が残っている'

        # 古い ZIP が開かれていて消せない。 対の .sha256 は消し、ビルドはしない
        $f = New-Fixture 'p9-locked'
        Add-DistFile $f $zipName
        Add-DistFile $f $sumName
        $lock = [System.IO.File]::Open((Join-Path $f.Dist $zipName), 'Open', 'Read', 'None')
        try {
            $result = Invoke-Build $f
            Assert-Failure $result '閉じて'
            Assert-Contains $result.Output $zipName '消せないファイルの名前がない'
        } finally {
            $lock.Dispose()
        }
        Assert-Equal $zipName (Get-DistNames $f) '消せないときの dist の中身が違う'
        Assert-True (-not [System.IO.File]::Exists((Join-Path $f.State 'build-args.txt'))) '消せないのにビルドした'
    }

    Invoke-Case 'P10' {
        $f = New-Fixture 'p10'
        Assert-Success (Invoke-Build $f)
        Assert-Equal "$zipName / $sumName" (Get-DistNames $f) '1 回目で ZIP ができていない'
        $previousZip = [Convert]::ToBase64String([System.IO.File]::ReadAllBytes((Join-Path $f.Dist $zipName)))
        $previousSum = Get-DistText $f $sumName
        Set-TextFile (Join-Path $f.State 'utattemix.exe') 'fake exe 2'
        Set-TextFile (Join-Path $f.Root 'LICENSE.md') 'new license'
        Assert-Success (Invoke-Build $f)
        $entries = Read-Zip $f
        Assert-Equal 'fake exe 2' ($utf8.GetString($entries["$folderName/utattemix.exe"])) '実行ファイルが古い'
        Assert-Equal 'new license' (ConvertFrom-PackagedText $entries["$folderName/LICENSE.txt"] 'LICENSE.txt') '文書が古い'
        Assert-True ($previousZip -cne [Convert]::ToBase64String([System.IO.File]::ReadAllBytes((Join-Path $f.Dist $zipName)))) 'ZIP が古い'
        Assert-True ($previousSum -cne (Get-DistText $f $sumName)) '.sha256 が古い'
        Assert-Checksum $f
        Assert-Equal "$zipName / $sumName" (Get-DistNames $f) 'dist の中身が違う'
    }

    Invoke-Case 'P11' {
        $base = Join-Path $workDirectory "p11 空白 と ' の場所"
        $f = New-Fixture "p11 空白 と ' の場所/repo"
        $root = $f.Root
        $userProfile = Join-Path $base "利用者 テ'スト"
        $cargoHome = Join-Path $base 'cargo の 家'
        [void][System.IO.Directory]::CreateDirectory($userProfile)
        # CARGO_HOME は、/ で書いて末尾に区切りのある形
        $environment = @{ USERPROFILE = $userProfile; CARGO_HOME = $cargoHome.Replace('\', '/') + '/' }
        Assert-Success (Invoke-Build $f $environment)

        $flags = foreach ($pair in @(, @($userProfile, 'user')) + @(, @($cargoHome, 'cargo')) + @(, @($root, 'utattemix'))) {
            '"--remap-path-prefix=' + $pair[0].Replace('\', '\\') + '=' + $pair[1] + '"'
            '"--remap-path-prefix=' + $pair[0].Replace('\', '/') + '=' + $pair[1] + '"'
        }
        $expected = @(
            'build', '--release', '-p', 'vox-app', '--locked', '--target', 'x86_64-pc-windows-msvc',
            '--target-dir', (Join-Path $root 'target\package'),
            '--config', ('target.x86_64-pc-windows-msvc.rustflags=[' + ($flags -join ', ') + ']')
        )
        $argumentsPath = Join-Path $f.State 'build-args.txt'
        Assert-True ([System.IO.File]::Exists($argumentsPath)) 'cargo build が呼ばれていない'
        $actual = [System.IO.File]::ReadAllText($argumentsPath, $utf8)
        Assert-Equal ($expected -join "`n") $actual 'cargo build の引数が違う'
        foreach ($command in 'metadata', 'build') {
            Assert-Equal $root ([System.IO.File]::ReadAllText((Join-Path $f.State "$command-cwd.txt"), $utf8)) "cargo $command の作業フォルダがルートでない"
        }

        # 置き換える場所の名前と順番。 CARGO_HOME の末尾の \、相対の指定、決めていない場合
        $probe = Join-Path $root 'scripts/probe.ps1'
        Set-TextFile $probe @'
. (Join-Path $PSScriptRoot 'package-paths.ps1')
Get-PrivatePaths -Root ((Split-Path -Parent $PSScriptRoot) + '\') | ForEach-Object { "$($_.Label)|$($_.Path)" }
'@
        $cases = @(
            @{ CargoHome = "$cargoHome\"; Expected = $cargoHome }
            @{ CargoHome = 'relative-home'; Expected = Join-Path $root 'relative-home' }
            @{ CargoHome = $null; Expected = Join-Path $userProfile '.cargo' }
        )
        foreach ($case in $cases) {
            $result = Invoke-Script $f $probe @{ USERPROFILE = "$userProfile\"; CARGO_HOME = $case.CargoHome }
            Assert-Success $result
            Assert-Equal "ユーザーのフォルダ|$userProfile / CARGO_HOME|$($case.Expected) / リポジトリのルート|$root" ($result.Lines -join ' / ') '置き換える場所が違う'
        }
        Assert-Failure (Invoke-Script $f $probe @{ USERPROFILE = $null }) '環境変数 USERPROFILE'
    }
} finally {
    if ([System.IO.Directory]::Exists($workDirectory)) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
