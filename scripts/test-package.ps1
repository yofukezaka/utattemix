#Requires -Version 7
# scripts/build-package.ps1 と scripts/check-package.ps1 を確かめる。
# PowerShell 7 で `pwsh scripts/test-package.ps1 [-WithBuild]` として実行する。
# P1〜P13 は、作り物の cargo で build-package.ps1 を確かめる。 偽の cargo は、引数の渡り方を本物と同じにするため、
# rustc でこの場で実行ファイルにする。 DLL も作り物を file:/// の URL から取るので、ネットは使わない。
# C1〜C16 は、本物の build-package.ps1 で作った ZIP から、1 か所だけ変えた ZIP を check-package.ps1 に掛ける。
# このため、このリポジトリの dist/ の ZIP と .sha256 は作り直される。 本物の DLL が target/package-dlls にないと、取りに行く。
# -WithBuild を付けると、違う設定で実物をビルドする C2〜C4 も流す (target/package-test を使う。 数分かかる)。
# 環境変数は、子のプロセスの中で変えるか、変えた後で戻すので、呼んだ側には残らない。
#
# 出力: 1 件ごとに `P1 ok` か `P1 NG: 理由`。 流さない件は `C2 skip`。 1 つでも NG なら終了コード 1。

param([switch]$WithBuild)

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
    let cargo_home = env::var("CARGO_HOME").unwrap_or_default();
    fs::write(state.join(format!("{command}-cargo-home.txt")), cargo_home).expect("cargo home");
    if let Ok(code) = fs::read_to_string(state.join(format!("{command}-exit.txt"))) {
        eprintln!("fake cargo {command} failed");
        exit(code.trim().parse().expect("exit code"));
    }
    match command.as_str() {
        "metadata" => {
            print!("{}", fs::read_to_string(state.join("metadata.json")).expect("metadata"));
        }
        "build" => {
            if let Ok(path) = fs::read_to_string(state.join("tamper-during-build.txt")) {
                fs::write(path, "changed during the build").expect("tamper");
            }
            let position = args.iter().position(|a| a == "--target-dir").expect("--target-dir");
            let out = PathBuf::from(&args[position + 1]).join("x86_64-pc-windows-msvc/release");
            fs::create_dir_all(&out).expect("target");
            for name in ["utattemix.exe", "vox-separator.exe"] {
                let built = state.join(name);
                if built.exists() {
                    fs::copy(built, out.join(name)).expect("copy");
                }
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
    Set-TextFile (Join-Path $state 'vox-separator.exe') 'fake separator 1'
    # 作り物の DLL の一覧と中身。 本物の一覧を上書きする
    $dlls = @(
        foreach ($dll in @{ Name = 'onnxruntime.dll'; Content = 'fake onnxruntime'; Hash = '050ca5b117232f94f7c4f79246879fabc7ba783faf0a391c5bbfe3d2f560f893' },
            @{ Name = 'dxcompiler.dll'; Content = 'fake dxcompiler'; Hash = '1bac14c966c35f33ce26115a83a854afbd28a21ad29756ff743788ceff4894f5' }) {
            $source = Join-Path $root "fake-dlls/$($dll.Name)"
            Set-TextFile $source $dll.Content
            [ordered]@{ name = $dll.Name; version = '1.0.0'; url = ([uri]$source).AbsoluteUri; entry = $null; sha256 = $dll.Hash }
        }
    )
    Set-TextFile (Join-Path $root 'packaging/separator-dlls.json') (ConvertTo-Json -InputObject $dlls)
    return @{ Root = $root; State = $state; Dist = Join-Path $root 'dist' }
}

# 対象のスクリプトを子のプロセスで流す。 子の標準出力はコンソールの文字コードで読み書きされ、
# 同じコンソールのほかのプロセスが文字コードを変えると化けるので、子の中で UTF-8 のファイルに書いて読む。
# $Environment の値が $null の変数は、子から消す
# $Fixture が $null のときは、偽の cargo を使わず、今の環境のまま流す (本物のビルドと確認)
function Invoke-Script($Fixture, [string]$ScriptPath, [System.Collections.IDictionary]$Environment = @{}, [string[]]$ScriptArguments = @()) {
    $runner = Join-Path $workDirectory 'run.ps1'
    Set-TextFile $runner @'
param([string]$ScriptPath, [string]$OutputPath, [string]$Argument)
$lines = [System.Collections.Generic.List[string]]::new()
try {
    $rest = @(if ($Argument) { $Argument })
    & $ScriptPath @rest *>&1 | ForEach-Object { $lines.Add([string]$_) }
    $code = $LASTEXITCODE
} catch {
    $lines.Add([string]$_)
    $code = 1
}
[System.IO.File]::WriteAllLines($OutputPath, $lines, [System.Text.UTF8Encoding]::new($false))
exit $code
'@
    $outputPath = Join-Path $workDirectory ('output-' + [guid]::NewGuid().ToString('N') + '.txt')
    $arguments = @('-File', $runner, '-ScriptPath', $ScriptPath, '-OutputPath', $outputPath)
    foreach ($argument in $ScriptArguments) { $arguments += '-Argument', $argument }
    $run = Invoke-Pwsh $Fixture $arguments $Environment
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
    if ($null -ne $Fixture) {
        $info.Environment['PATH'] = (Join-Path $workDirectory 'fake-bin') + [System.IO.Path]::PathSeparator + $env:PATH
        $info.Environment['FAKE_CARGO_STATE'] = $Fixture.State
        foreach ($name in 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'CARGO_HOME') { [void]$info.Environment.Remove($name) }
    }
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
    return Read-ZipEntries $path
}

function Read-ZipEntries([string]$path) {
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
    # 元の文書はあるが、中身がないか、空白だけ (ZIP には BOM が付くので、大きさでは分からない)
    @{ Id = 'empty-license'; Source = 'LICENSE.md'; Content = [byte[]]@(); Message = 'LICENSE.md が空' }
    @{ Id = 'blank-readme'; Source = 'packaging/readme.txt'; Content = "`r`n  `t`n"; Message = 'packaging/readme.txt が空' }
    @{ Id = 'bom-notices'; Source = 'THIRD-PARTY-NOTICES.txt'; Content = [byte[]](0xEF, 0xBB, 0xBF); Message = 'THIRD-PARTY-NOTICES.txt が空' }
    # DLL の SHA-256 が違う、DLL を取れない。 ビルドは始めない
    @{ Id = 'dll-hash'; Source = 'fake-dlls/dxcompiler.dll'; Content = 'tampered'; Message = 'dxcompiler.dll の SHA-256 が合わない'; BeforeBuild = $true }
    @{ Id = 'dll-missing'; Delete = 'fake-dlls/onnxruntime.dll'; Message = 'onnxruntime.dll を取れない'; BeforeBuild = $true }
)

function New-ScenarioFixture([string]$Name, $Scenario) {
    $fixture = New-Fixture $Name
    if ($Scenario.Delete) { Remove-Item -LiteralPath (Join-Path $fixture.Root $Scenario.Delete) }
    if ($Scenario.State) { Set-TextFile (Join-Path $fixture.State $Scenario.State) '1' }
    if ($Scenario.Source) { Set-TextFile (Join-Path $fixture.Root $Scenario.Source) $Scenario.Content }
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
    [void][System.IO.Directory]::CreateDirectory($workDirectory)
    # 8.3 形式の短い名前は下の GetDirectories に当たらないので、Get-ActualPath と同じく、先に GetFullPath を通す
    $segments = [System.IO.Path]::GetFullPath($workDirectory).Split('\', [System.StringSplitOptions]::RemoveEmptyEntries)
    $actual = $segments[0].ToUpperInvariant() + '\'
    foreach ($segment in $segments | Select-Object -Skip 1) {
        $actual = [System.IO.DirectoryInfo]::new($actual).GetDirectories($segment)[0].FullName
    }
    $workDirectory = $actual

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
        $expected = 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt', 'dxcompiler.dll', 'onnxruntime.dll', 'utattemix.exe', 'vox-separator.exe', $readmeName
        Assert-Equal (($expected | ForEach-Object { "$folderName/$_" }) -join ' / ') ($names -join ' / ') 'ZIP の項目が違う'
        Assert-Equal 'fake exe 1' ($utf8.GetString($entries["$folderName/utattemix.exe"])) '実行ファイルがビルドの結果でない'
        Assert-Equal 'fake separator 1' ($utf8.GetString($entries["$folderName/vox-separator.exe"])) 'vox-separator.exe がビルドの結果でない'
        Assert-Equal 'fake onnxruntime' ($utf8.GetString($entries["$folderName/onnxruntime.dll"])) 'onnxruntime.dll の中身が違う'
        Assert-Equal 'fake dxcompiler' ($utf8.GetString($entries["$folderName/dxcompiler.dll"])) 'dxcompiler.dll の中身が違う'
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
        Assert-Contains $text '実行ファイルなどには Microsoft のプログラムの一部が入っていて、' '説明の文がない'
        Assert-Contains $text 'フォルダの中のほかのファイルは、アプリが使います。 消したり、別の場所へ動かしたりしないでください。' '説明の文がない'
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
        foreach ($scenario in $scenarios[7..9]) {
            Assert-Scenario 'p7' $scenario
            # することが添えられ、ビルドは始めていない
            $f = New-ScenarioFixture "p7-action-$($scenario.Id)" $scenario
            $result = Invoke-Build $f
            Assert-Contains $result.Output 'もう一度実行する' "$($scenario.Id): することがない"
            Assert-True (-not [System.IO.File]::Exists((Join-Path $f.State 'build-args.txt'))) "$($scenario.Id): ビルドを始めている"
        }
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
                if ($scenario.BeforeBuild) {
                    Assert-Contains $result.Output 'もう一度実行する' "$($scenario.Id): することがない"
                    Assert-True (-not [System.IO.File]::Exists((Join-Path $f.State 'build-args.txt'))) "$($scenario.Id): ビルドを始めている"
                }
            }
        }

        # ビルドは成功したのに、実行ファイルがない
        $f = New-Fixture 'p9-no-exe'
        Remove-Item -LiteralPath (Join-Path $f.State 'utattemix.exe')
        Add-DistFile $f $zipName
        Add-DistFile $f $sumName
        Assert-Failure (Invoke-Build $f) 'utattemix.exe がない'
        Assert-Equal '' (Get-DistNames $f) '実行ファイルがないとき、dist に残っている'

        $f = New-Fixture 'p9-no-separator'
        Remove-Item -LiteralPath (Join-Path $f.State 'vox-separator.exe')
        Add-DistFile $f $zipName
        Add-DistFile $f $sumName
        Assert-Failure (Invoke-Build $f) 'vox-separator.exe がない'
        Assert-Equal '' (Get-DistNames $f) 'vox-separator.exe がないとき、dist に残っている'

        # ZIP を置いた後の失敗 (.sha256 の場所がフォルダで、置けない)。 置いた ZIP も残さない
        $f = New-Fixture 'p9-late'
        Add-DistFile $f "$sumName/keep.txt"
        Assert-Failure (Invoke-Build $f) $sumName
        Assert-Equal $sumName (Get-DistNames $f) '途中の失敗で、作りかけか ZIP が残っている'

        # dist が同じ名前のファイル。 ZIP を書く段階の失敗にも、することを添える
        $f = New-Fixture 'p9-dist-file'
        Set-TextFile $f.Dist 'not a folder'
        $result = Invoke-Build $f
        Assert-Failure $result 'ZIP を作れない'
        Assert-Contains $result.Output 'もう一度実行する' 'することがない'
        Assert-Equal 'not a folder' ([System.IO.File]::ReadAllText($f.Dist, $utf8)) 'dist のファイルが変わった'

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
            'build', '--release', '-p', 'vox-app', '-p', 'vox-separator', '--locked', '--target', 'x86_64-pc-windows-msvc',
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

        # 大小の違う表記で呼んでも、ファイルシステム上の表記にそろえる (rustc は大小を区別して置き換える)
        [void][System.IO.Directory]::CreateDirectory($cargoHome)
        $f2 = New-Fixture "p11 空白 と ' の場所/case/Repo"
        $root2 = $f2.Root
        $result = Invoke-Script $f2 (Join-Path $root2.ToUpperInvariant() 'scripts/build-package.ps1') @{
            USERPROFILE = $userProfile.ToUpperInvariant(); CARGO_HOME = $cargoHome.ToUpperInvariant()
        }
        Assert-Success $result
        $flags = foreach ($pair in @(, @($userProfile, 'user')) + @(, @($cargoHome, 'cargo')) + @(, @($root2, 'utattemix'))) {
            '"--remap-path-prefix=' + $pair[0].Replace('\', '\\') + '=' + $pair[1] + '"'
            '"--remap-path-prefix=' + $pair[0].Replace('\', '/') + '=' + $pair[1] + '"'
        }
        $lines = [System.IO.File]::ReadAllText((Join-Path $f2.State 'build-args.txt'), $utf8).Split("`n")
        Assert-Equal ('target.x86_64-pc-windows-msvc.rustflags=[' + ($flags -join ', ') + ']') $lines[-1] '表記の違うパスの置き換えが違う'
        Assert-Equal (Join-Path $root2 'target\package') $lines[-3] '--target-dir の表記が違う'
        Assert-Equal $root2 ([System.IO.File]::ReadAllText((Join-Path $f2.State 'build-cwd.txt'), $utf8)) '作業フォルダの表記が違う'
        # cargo が見る CARGO_HOME も、置き換える表記と同じにする
        Assert-Equal $cargoHome ([System.IO.File]::ReadAllText((Join-Path $f2.State 'build-cargo-home.txt'), $utf8)) 'cargo に渡る CARGO_HOME の表記が違う'
        Assert-Equal (Join-Path $root2 "dist\$zipName") ([string]($result.Lines | Select-Object -Last 1)) '最後の行の表記が違う'

        # ない場所は、あるところまでをそろえ、残りは指定のままにする。 失敗にはしない
        $probe2 = Join-Path $root2 'scripts/probe.ps1'
        Set-TextFile $probe2 ([System.IO.File]::ReadAllText($probe, $utf8))
        $result = Invoke-Script $f2 $probe2 @{ USERPROFILE = 'q:\No Such\User'; CARGO_HOME = (Join-Path $base.ToUpperInvariant() 'No Such Home') }
        Assert-Success $result
        Assert-Equal "ユーザーのフォルダ|Q:\No Such\User / CARGO_HOME|$(Join-Path $base 'No Such Home') / リポジトリのルート|$root2" ($result.Lines -join ' / ') 'ない場所の扱いが違う'
    }

    Invoke-Case 'P12' {
        $f = New-Fixture 'p12'
        # ビルドの間に置き場所の DLL が変わっても、ZIP には確かめたバイト列が入る
        $cached = Join-Path $f.Root 'target/package-dlls/1bac14c966c35f33ce26115a83a854afbd28a21ad29756ff743788ceff4894f5/dxcompiler.dll'
        Set-TextFile (Join-Path $f.State 'tamper-during-build.txt') $cached
        Assert-Success (Invoke-Build $f)
        Assert-Equal 'changed during the build' ([System.IO.File]::ReadAllText($cached, $utf8)) 'ビルドの間の書き換えが起きていない'
        $entries = Read-Zip $f
        Assert-Equal 'fake dxcompiler' ($utf8.GetString($entries["$folderName/dxcompiler.dll"])) 'ZIP の dxcompiler.dll が、確かめたものでない'
        Assert-Equal 'fake onnxruntime' ($utf8.GetString($entries["$folderName/onnxruntime.dll"])) 'ZIP の onnxruntime.dll が、確かめたものでない'
    }

    Invoke-Case 'P13' {
        $f = New-Fixture 'p13'
        # 受け取ったパスの中身が一覧の値と違うと、ビルドの前に失敗する
        Set-TextFile (Join-Path $f.Root 'scripts/get-package-dlls.ps1') @'
$directory = Join-Path (Split-Path -Parent $PSScriptRoot) 'stub-dlls'
[void][System.IO.Directory]::CreateDirectory($directory)
$contents = [ordered]@{
    'onnxruntime.dll' = 'fake onnxruntime'
    'dxcompiler.dll'  = 'changed after the check'
}
foreach ($name in $contents.Keys) {
    $path = Join-Path $directory $name
    [System.IO.File]::WriteAllText($path, $contents[$name])
    Write-Output $path
}
'@
        Assert-Failure (Invoke-Build $f) '読んだ dxcompiler.dll の SHA-256 が、packaging/separator-dlls.json の値と合わない'
        Assert-True (-not [System.IO.File]::Exists((Join-Path $f.State 'build-args.txt'))) 'ビルドを始めている'
        Assert-Equal '' (Get-DistNames $f) 'dist に何か残っている'
    }

    # ここから check-package.ps1 の確認。 本物の ZIP を 1 つ作り、その中身の 1 か所だけを変えて掛ける
    $checkScript = Join-Path $repositoryRoot 'scripts/check-package.ps1'
    $latin1 = [System.Text.Encoding]::Latin1
    $utf16 = [System.Text.Encoding]::Unicode

    $build = Invoke-Script $null (Join-Path $repositoryRoot 'scripts/build-package.ps1')
    $realZip = $null
    $realName = 'utattemix-0.0.0-windows-x64'
    $realEntries = [ordered]@{}
    if ($build.Code -eq 0) {
        $realZip = [string]($build.Lines | Select-Object -Last 1)
        $realName = [System.IO.Path]::GetFileNameWithoutExtension($realZip)
        $realEntries = Read-ZipEntries $realZip
    }
    $exeKey = "$realName/utattemix.exe"
    $separatorKey = "$realName/vox-separator.exe"
    $onnxKey = "$realName/onnxruntime.dll"
    $dxcKey = "$realName/dxcompiler.dll"
    # 実行ファイルより後に足した 3 つ
    $addedKeys = $separatorKey, $onnxKey, $dxcKey
    $readmeKey = "$realName/$readmeName"
    $licenseKey = "$realName/LICENSE.txt"
    $noticesKey = "$realName/THIRD-PARTY-NOTICES.txt"

    function Copy-Entries {
        Assert-True ($realEntries.Count -eq 7) "本物の ZIP がない (build-package.ps1: $($build.Output))"
        $copy = [ordered]@{}
        foreach ($key in $realEntries.Keys) { $copy[$key] = $realEntries[$key] }
        return $copy
    }

    function Get-Sha256Text([string]$Zip, [string]$Name) {
        return "$((Get-FileHash -LiteralPath $Zip -Algorithm SHA256).Hash.ToLowerInvariant())  $Name.zip`n"
    }

    # $Entries (ZIP の中の名前 → バイト列) から、ZIP と対の .sha256 を新しいフォルダに作り、ZIP のパスを返す。
    # 速くするため、圧縮しない
    function New-Package([System.Collections.IDictionary]$Entries, [string]$Name = $realName) {
        $directory = Join-Path $workDirectory ('package-' + [guid]::NewGuid().ToString('N'))
        [void][System.IO.Directory]::CreateDirectory($directory)
        $zip = Join-Path $directory "$Name.zip"
        $archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Create, [System.Text.Encoding]::UTF8)
        try {
            foreach ($key in $Entries.Keys) {
                $stream = $archive.CreateEntry($key, [System.IO.Compression.CompressionLevel]::NoCompression).Open()
                try { $stream.Write($Entries[$key], 0, $Entries[$key].Length) } finally { $stream.Dispose() }
            }
        } finally {
            $archive.Dispose()
        }
        Set-TextFile "$zip.sha256" (Get-Sha256Text $zip $Name)
        return $zip
    }

    # 同じプロセスで check-package.ps1 を流す。 環境変数は、流した後で戻す
    function Invoke-Check([string]$Zip, [System.Collections.IDictionary]$Environment = @{}) {
        $saved = @{}
        foreach ($name in $Environment.Keys) {
            $saved[$name] = [System.Environment]::GetEnvironmentVariable($name)
            [System.Environment]::SetEnvironmentVariable($name, [string]$Environment[$name])
        }
        $lines = [System.Collections.Generic.List[string]]::new()
        $global:LASTEXITCODE = 999
        try {
            & $checkScript $Zip *>&1 | ForEach-Object { $lines.Add([string]$_) }
            $code = $global:LASTEXITCODE
        } catch {
            $lines.Add([string]$_)
            $code = -1
        } finally {
            foreach ($name in $saved.Keys) {
                # .NET の呼び出しに $null を渡すと "" になり、なかった変数が空で残るので、消して戻す
                if ($null -eq $saved[$name]) {
                    Remove-Item -LiteralPath "env:$name" -ErrorAction Ignore
                } else {
                    [System.Environment]::SetEnvironmentVariable($name, $saved[$name])
                }
            }
        }
        return @{ Code = $code; Lines = $lines.ToArray(); Output = ($lines -join "`n") }
    }

    # 落ちた確認の種類 (`NG <種類>: ...` の行) が $Categories と同じであることを見る。 空なら合格
    function Assert-Check($Result, [string[]]$Categories = @()) {
        $found = [string[]]@($Result.Lines | ForEach-Object { if ($_ -cmatch '^NG ([^:]+):') { $Matches[1] } } | Select-Object -Unique)
        $expected = [string[]]@($Categories)
        [System.Array]::Sort($found, [System.StringComparer]::Ordinal)
        [System.Array]::Sort($expected, [System.StringComparer]::Ordinal)
        Assert-Equal ($expected -join ' / ') ($found -join ' / ') "落ちる確認が違う: $($Result.Output)"
        if ($expected.Count -eq 0) {
            Assert-True ($Result.Code -eq 0) "合格するはずが終了コード $($Result.Code): $($Result.Output)"
            Assert-Contains $Result.Output "合格: $realName.zip" "合格の行がない: $($Result.Output)"
            Assert-NotContains $Result.Output 'この ZIP は配らない' "合格なのに配らないと出る: $($Result.Output)"
        } else {
            Assert-True ($Result.Code -eq 1) "失敗するはずが終了コード $($Result.Code): $($Result.Output)"
            Assert-Contains ([string]$Result.Lines[-1]) 'この ZIP は配らない' "最後の行に、することがない: $($Result.Output)"
        }
    }

    # 実行ファイルか文書の 1 つを差し替えた ZIP を確かめる
    function Test-Replaced([string]$Key, [byte[]]$Content, [System.Collections.IDictionary]$Environment = @{}) {
        $entries = Copy-Entries
        $entries[$Key] = $Content
        return Invoke-Check (New-Package $entries) $Environment
    }

    function Add-Tail([byte[]]$Original, [byte[]]$Tail) {
        $bytes = [byte[]]::new($Original.Length + $Tail.Length)
        [System.Array]::Copy($Original, $bytes, $Original.Length)
        [System.Array]::Copy($Tail, 0, $bytes, $Original.Length, $Tail.Length)
        return , $bytes
    }

    function Add-DocumentLine([byte[]]$Original, [string]$Line) {
        return , (Add-Tail $Original $utf8.GetBytes("$Line`r`n"))
    }

    # $Find (大文字と小文字は区別しない) を、すべて同じ長さの $Replacement に書き換えた写しを返す
    function Set-Everywhere([byte[]]$Original, [byte[]]$Find, [byte[]]$Replacement) {
        Assert-True ($Find.Length -eq $Replacement.Length) '書き換える前と後の長さが違う'
        $bytes = [byte[]]$Original.Clone()
        # [regex] のメソッドに大きい文字列を渡すと遅いので、コマンドレットで探す
        $found = @(($latin1.GetString($Original) | Select-String -Pattern ([regex]::Escape($latin1.GetString($Find))) -AllMatches).Matches)
        Assert-True ($found.Count -gt 0) "実行ファイルに、書き換える文字がない: $($latin1.GetString($Find))"
        foreach ($match in $found) { [System.Array]::Copy($Replacement, 0, $bytes, $match.Index, $Replacement.Length) }
        return , $bytes
    }

    function Set-UInt32([byte[]]$Bytes, [int]$Offset, [uint32]$Value) {
        [System.Array]::Copy([System.BitConverter]::GetBytes($Value), 0, $Bytes, $Offset, 4)
    }

    # 実行ファイルの見出しのうち、壊したり足したりする場所
    function Get-PeLayout([byte[]]$Bytes) {
        $pe = [System.BitConverter]::ToInt32($Bytes, 0x3C)
        $optional = $pe + 24
        $table = $optional + [System.BitConverter]::ToUInt16($Bytes, $pe + 20)
        $sections = for ($i = 0; $i -lt [System.BitConverter]::ToUInt16($Bytes, $pe + 6); $i++) {
            $header = $table + 40 * $i
            [pscustomobject]@{
                Header      = $header
                VirtualSize = [int][System.BitConverter]::ToUInt32($Bytes, $header + 8)
                Address     = [int][System.BitConverter]::ToUInt32($Bytes, $header + 12)
                RawSize     = [int][System.BitConverter]::ToUInt32($Bytes, $header + 16)
                RawPointer  = [int][System.BitConverter]::ToUInt32($Bytes, $header + 20)
            }
        }
        $import = [int][System.BitConverter]::ToUInt32($Bytes, $optional + 112 + 8)
        return @{ Optional = $optional; ImportDirectory = $optional + 112 + 8; DelayDirectory = $optional + 112 + 8 * 13; ImportRva = $import; Sections = $sections }
    }

    # 空きのいちばん大きいセクションの空きを、読み込まれる範囲に加えて返す ($Bytes を書き換える)
    function Add-SlackSpace([byte[]]$Bytes) {
        $section = (Get-PeLayout $Bytes).Sections | Sort-Object { $_.RawSize - $_.VirtualSize } -Descending | Select-Object -First 1
        $start = ($section.VirtualSize + 3) -band -4
        Assert-True ($section.RawSize - $start -ge 128) '実行ファイルに、表を足す空きがない'
        Set-UInt32 $Bytes ($section.Header + 8) $section.RawSize
        return @{
            Offset = $section.RawPointer + $start; Rva = $section.Address + $start
            End = $section.RawPointer + $section.RawSize; EndRva = $section.Address + $section.RawSize
        }
    }

    # 遅延読み込みの表を、$DllNames を読む表にした写しを返す (本物の表は使われなくなる)
    function Add-DelayImport([byte[]]$Original, [string[]]$DllNames, [uint32]$Attributes = 1) {
        $bytes = [byte[]]$Original.Clone()
        $space = Add-SlackSpace $bytes
        # DLL ごとの 32 バイトの項目と、終わりの印の後に、名前を並べる
        $tableSize = 32 * ($DllNames.Count + 1)
        $names = @($DllNames | ForEach-Object { , $latin1.GetBytes("$_`0") })
        $size = $tableSize
        foreach ($name in $names) { $size += $name.Length }
        Assert-True ($space.End - $space.Offset -ge $size) "実行ファイルに、$($DllNames.Count) 個の DLL を足す空きがない"
        [System.Array]::Clear($bytes, $space.Offset, $size)
        $at = $tableSize
        for ($i = 0; $i -lt $names.Count; $i++) {
            Set-UInt32 $bytes ($space.Offset + 32 * $i) $Attributes
            Set-UInt32 $bytes ($space.Offset + 32 * $i + 4) ($space.Rva + $at)
            [System.Array]::Copy($names[$i], 0, $bytes, $space.Offset + $at, $names[$i].Length)
            $at += $names[$i].Length
        }
        $directory = (Get-PeLayout $bytes).DelayDirectory
        Set-UInt32 $bytes $directory $space.Rva
        Set-UInt32 $bytes ($directory + 4) $tableSize
        return , $bytes
    }

    # $Imports (ZIP の中の名前 → DLL の名前の列) のとおりに読み込みを足した ZIP を 1 つ作り、検査する
    function Test-Imports([System.Collections.IDictionary]$Imports) {
        $entries = Copy-Entries
        foreach ($key in $Imports.Keys) { $entries[$key] = Add-DelayImport $entries[$key] $Imports[$key] }
        return Invoke-Check (New-Package $entries)
    }

    # 足した DLL が、どれも 1 行ずつ失敗として出る
    function Assert-Denied([System.Collections.IDictionary]$Imports) {
        $result = Test-Imports $Imports
        Assert-Check $result @('追加の部品')
        foreach ($key in $Imports.Keys) {
            foreach ($dll in $Imports[$key]) {
                Assert-Contains $result.Output "NG 追加の部品: $($key.Split('/')[1]): 許した一覧にない DLL を読み込む: $dll" "許している: $($result.Output)"
            }
        }
    }

    function Assert-NoPlace([string]$Output, [string]$Place) {
        foreach ($form in $Place, $Place.Replace('\', '/'), $Place.Replace('\', '\\')) {
            Assert-True (-not $Output.Contains($form, [System.StringComparison]::OrdinalIgnoreCase)) '出力にパスそのものが出ている'
        }
    }

    # 実物にない場所。 3 つの場所を 1 つずつ確かめるときに使う
    $fakePlaces = @{ USERPROFILE = "Q:\利用者 の 家\Élodie テ'スト"; CARGO_HOME = 'Q:\道具 の 場所\cargo home' }

    Invoke-Case 'C1' {
        Assert-True ($build.Code -eq 0) "build-package.ps1 が失敗した: $($build.Output)"
        # 展開先の後始末を見るため、一時フォルダをこの件だけのものにする (ほかの実行のフォルダを数えない)
        $privateTemp = Join-Path $workDirectory 'c1-temp'
        [void][System.IO.Directory]::CreateDirectory($privateTemp)
        $temp = @{ TMP = $privateTemp; TEMP = $privateTemp }
        # 使い方のとおりに呼ぶ
        Assert-Check (Invoke-Script $null $checkScript $temp @($realZip))
        # 今いる場所からの相対のパスでも読める
        Push-Location -LiteralPath ([System.IO.Path]::GetDirectoryName($realZip))
        try { Assert-Check (Invoke-Check "$realName.zip" $temp) } finally { Pop-Location }
        # 同じ中身を作り直した ZIP も合格する (C5 からの ZIP の作り方の確認)
        Assert-Check (Invoke-Check (New-Package (Copy-Entries)) $temp)
        Assert-True (@([System.IO.Directory]::GetDirectories($privateTemp, 'utattemix-check-*')).Count -eq 0) '展開したフォルダが残っている'
    }

    if ($WithBuild) {
        # build-package.ps1 と同じ置き換えの指定
        function Get-RemapFlags {
            . (Join-Path $repositoryRoot 'scripts/package-paths.ps1')
            $places = @(Get-PrivatePaths -Root $repositoryRoot)
            $names = 'user', 'cargo', 'utattemix'
            for ($i = 0; $i -lt $places.Count; $i++) {
                "--remap-path-prefix=$($places[$i].Path)=$($names[$i])"
                "--remap-path-prefix=$($places[$i].Path.Replace('\', '/'))=$($names[$i])"
            }
        }

        # 違う設定で実物をビルドして、2 つの実行ファイルの、ZIP の中の名前 → バイト列を返す。 普段と配布のビルドを壊さないように、フォルダを分ける。
        # $Rustflags は .cargo/config.toml の指定に足す。 -ReplaceConfig のときは、設定ファイルの指定を丸ごと置き換える
        function Build-Variant([string]$Directory, [string]$ProfileDirectory, [string[]]$ProfileArguments, [string[]]$Rustflags, [switch]$ReplaceConfig) {
            $targetDirectory = Join-Path $repositoryRoot "target/package-test/$Directory"
            $arguments = @('build', '-p', 'vox-app', '-p', 'vox-separator', '--locked', '--target', 'x86_64-pc-windows-msvc', '--target-dir', $targetDirectory) + $ProfileArguments
            if ($Rustflags -and -not $ReplaceConfig) {
                $values = $Rustflags | ForEach-Object { '"' + $_.Replace('\', '\\').Replace('"', '\"') + '"' }
                $arguments += '--config', "target.x86_64-pc-windows-msvc.rustflags=[$($values -join ', ')]"
            }
            $log = Join-Path $workDirectory "cargo-$Directory.log"
            $PSNativeCommandArgumentPassing = 'Standard'
            $previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
            if ($ReplaceConfig) { $env:CARGO_ENCODED_RUSTFLAGS = $Rustflags -join [char]0x1F }
            Push-Location -LiteralPath $repositoryRoot
            try {
                cargo @arguments *> $log
                Assert-True ($LASTEXITCODE -eq 0) "cargo build が失敗した: $((Get-Content -LiteralPath $log -Tail 20) -join "`n")"
            } finally {
                Pop-Location
                $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
            }
            $built = [ordered]@{}
            foreach ($key in $exeKey, $separatorKey) {
                $built[$key] = [System.IO.File]::ReadAllBytes((Join-Path $targetDirectory "x86_64-pc-windows-msvc/$ProfileDirectory/$($key.Split('/')[1])"))
            }
            return $built
        }

        Invoke-Case 'C2' {
            # -C target-feature=-crt-static を後ろに足しても、+crt-static があれば静的のままになる (rustc は + を優先する)。
            # worktree では親のフォルダの設定も読まれるので、設定ファイルの指定をまとめて置き換えて、静的リンクだけを外す
            $built = Build-Variant 'no-crt-static' 'release' @('--release') @(Get-RemapFlags) -ReplaceConfig
            foreach ($key in $built.Keys) {
                $result = Test-Replaced $key $built[$key]
                Assert-Check $result @('追加の部品')
                Assert-Contains $result.Output "NG 追加の部品: $($key.Split('/')[1]): " "ファイルの名前がない: $($result.Output)"
                Assert-True ($result.Output -match 'vcruntime140\.dll') "C ランタイムの DLL の名前がない: $($result.Output)"
                Assert-Contains $result.Output 'docs/adr/0052-release-distribution.md' "一覧に足す前に読む文書がない: $($result.Output)"
            }
        }
        Invoke-Case 'C3' {
            $built = Build-Variant 'no-remap' 'release' @('--release') @()
            foreach ($key in $built.Keys) {
                $result = Test-Replaced $key $built[$key]
                Assert-Check $result @('フォルダの場所')
                Assert-Contains $result.Output "/$($key.Split('/')[1]) に" "ファイルの名前がない: $($result.Output)"
            }
        }
        Invoke-Case 'C4' {
            $built = Build-Variant 'dev' 'debug' @() @(Get-RemapFlags)
            $result = Test-Replaced $exeKey $built[$exeKey]
            # dev の utattemix.exe は userenv.dll も読み込む。 配布のビルドは読み込まないので、許す一覧には足さない
            Assert-Check $result @('追加の部品', '黒い窓')
            Assert-Equal 'NG 追加の部品: utattemix.exe: 許した一覧にない DLL を読み込む: userenv.dll' (@($result.Lines -cmatch '^NG 追加の部品:') -join ' / ') 'dev だけの読み込みが違う'
            Assert-Contains $result.Output 'NG 黒い窓: utattemix.exe の' "ファイルの名前がない: $($result.Output)"
            $result = Test-Replaced $separatorKey $built[$separatorKey]
            Assert-Check $result @('黒い窓')
            Assert-Contains $result.Output 'NG 黒い窓: vox-separator.exe の' "ファイルの名前がない: $($result.Output)"
        }
    } else {
        foreach ($id in 'C2', 'C3', 'C4') { Write-Output "$id skip" }
    }

    Invoke-Case 'C5' {
        foreach ($key in $addedKeys) {
            $entries = Copy-Entries
            $entries.Remove($key)
            $result = Invoke-Check (New-Package $entries)
            Assert-Check $result @('中身')
            Assert-Contains $result.Output "NG 中身: $($key.Split('/')[1]) がない" "足りないファイルの名前がない: $($result.Output)"
        }
        $entries = Copy-Entries
        $entries.Remove($licenseKey)
        $result = Invoke-Check (New-Package $entries)
        Assert-Check $result @('中身')
        Assert-Contains $result.Output 'LICENSE.txt' '足りないファイルの名前がない'
        Assert-NotContains $result.Output '0052' "DLL で落ちていないのに ADR を指す: $($result.Output)"
        $result = Test-Replaced $noticesKey ([byte[]]@())
        Assert-Check $result @('中身')
        Assert-Contains $result.Output 'THIRD-PARTY-NOTICES.txt' '空のファイルの名前がない'
        Assert-True (@($result.Lines -cmatch 'THIRD-PARTY-NOTICES\.txt が空').Count -eq 1) "0 バイトで同じ文が 1 回でない: $($result.Output)"
        # BOM を除くと、何もないか空白だけの文書
        foreach ($body in '', "`r`n`r`n", " `u{3000}`t`r`n") {
            $result = Test-Replaced $licenseKey ([byte[]](@(0xEF, 0xBB, 0xBF) + $utf8.GetBytes($body)))
            Assert-Check $result @('中身')
            Assert-Contains $result.Output 'LICENSE.txt が空' "BOM を除くと空の文書の文がない: $($result.Output)"
        }
    }

    Invoke-Case 'C6' {
        # 項目が 0 個の ZIP も、中身の確認で落ちる
        Assert-Check (Invoke-Check (New-Package ([ordered]@{}))) @('中身')
        foreach ($extra in "$realName/extra.txt", "$realName/sub/extra.txt", 'other/extra.txt', 'extra.txt') {
            $entries = Copy-Entries
            $entries[$extra] = $utf8.GetBytes('x')
            Assert-Check (Invoke-Check (New-Package $entries)) @('中身')
        }
        # 配らない DLL が入っていると落ちる
        $entries = Copy-Entries
        $entries["$realName/dxil.dll"] = $utf8.GetBytes('x')
        $result = Invoke-Check (New-Package $entries)
        Assert-Check $result @('中身')
        Assert-Contains $result.Output 'NG 中身: 余分なものがある: dxil.dll' "余分なものの名前がない: $($result.Output)"
        $entries = [ordered]@{}
        foreach ($pair in (Copy-Entries).GetEnumerator()) { $entries[$pair.Key.Replace("$realName/", 'utattemix/')] = $pair.Value }
        $result = Invoke-Check (New-Package $entries)
        Assert-Check $result @('中身')
        Assert-Contains $result.Output 'utattemix/' 'フォルダの名前がない'
    }

    Invoke-Case 'C7' {
        foreach ($other in 'utattemix-99.0.0-windows-x64', 'utattemix-package') {
            $entries = [ordered]@{}
            foreach ($pair in (Copy-Entries).GetEnumerator()) { $entries[$pair.Key.Replace("$realName/", "$other/")] = $pair.Value }
            $result = Invoke-Check (New-Package $entries $other)
            Assert-Check $result @('中身')
            if ($other -like '*99.0.0*') { Assert-Contains $result.Output '製品バージョン' '版の違いの文がない' }
        }
    }

    Invoke-Case 'C8' {
        $breaks = @(
            { param($sum, $text) [System.IO.File]::Delete($sum) }
            { param($sum, $text) Set-TextFile $sum ($(if ($text[0] -eq '0') { '1' } else { '0' }) + $text.Substring(1)) }
            { param($sum, $text) Set-TextFile $sum $text.Replace("$realName.zip", 'other.zip') }
            { param($sum, $text) Set-TextFile $sum $text.Replace("`n", "`r`n") }
        )
        foreach ($break in $breaks) {
            $zip = New-Package (Copy-Entries)
            & $break "$zip.sha256" (Get-Sha256Text $zip $realName)
            Assert-Check (Invoke-Check $zip) @('照合用の値')
        }
    }

    Invoke-Case 'C9' {
        $original = Copy-Entries
        $readme = $utf8.GetString($original[$readmeKey])
        $version = $realName.Split('-')[1]
        $notices = $utf8.GetString($original[$noticesKey])
        $first = $notices.IndexOf("`r`n", [System.StringComparison]::Ordinal)
        $cases = @(
            @{ Key = $readmeKey; Content = $utf8.GetBytes($readme.Replace("Utattemix $version", 'Utattemix {{VERSION}}')); Message = '{{VERSION}}' }
            @{ Key = $licenseKey; Content = [byte[]]($original[$licenseKey] | Select-Object -Skip 3); Message = 'BOM' }
            @{ Key = $noticesKey; Content = $utf8.GetBytes($notices.Remove($first, 1)); Message = 'CRLF' }
            @{ Key = $licenseKey; Content = (Add-Tail $original[$licenseKey] ([byte[]]@(0xFF, 13, 10))); Message = 'UTF-8' }
        )
        foreach ($case in $cases) {
            $result = Test-Replaced $case.Key $case.Content
            Assert-Check $result @('中身')
            Assert-Contains $result.Output $case.Message "文がない: $($result.Output)"
        }
    }

    Invoke-Case 'C10' {
        $exe = (Copy-Entries)[$exeKey]
        foreach ($path in 'D:\Users\x\', 'D:/Users/x/', 'D:\\Users\\x\\') {
            foreach ($encoding in $utf8, $utf16) {
                Assert-Check (Test-Replaced $exeKey (Add-Tail $exe $encoding.GetBytes($path))) @('フォルダの場所')
            }
        }
        # UTF-16 が奇数の位置にあっても見つける
        Assert-Check (Test-Replaced $exeKey (Add-Tail $exe ([byte[]]@(0x21) + $utf16.GetBytes('d:\users\x\')))) @('フォルダの場所')
        # 文書の中も探す
        Assert-Check (Test-Replaced $readmeKey (Add-DocumentLine (Copy-Entries)[$readmeKey] 'C:\Users\x\Music')) @('フォルダの場所')
    }

    Invoke-Case 'C11' {
        $tail = [byte[]]@()
        foreach ($path in 'D:\Windows\Fonts', 'D:\Userspace\', 'D:/Userspace/') {
            $tail += $utf8.GetBytes($path) + 0 + $utf16.GetBytes($path) + 0 + 0
        }
        Assert-Check (Test-Replaced $exeKey (Add-Tail (Copy-Entries)[$exeKey] $tail))
    }

    Invoke-Case 'C12' {
        # 呼んだ側になかった環境変数を、流した後に残さない。 この件の間は CARGO_HOME をなくして確かめる
        $callerCargoHome = $env:CARGO_HOME
        Remove-Item -LiteralPath env:CARGO_HOME -ErrorAction Ignore
        try {
            $license = (Copy-Entries)[$licenseKey]
            # 実物にない場所を環境変数で指定しても、正しい ZIP は合格する
            Assert-Check (Invoke-Check (New-Package (Copy-Entries)) $fakePlaces)
            $user = $fakePlaces.USERPROFILE
            $cargo = $fakePlaces.CARGO_HOME
            $cases = @(
                @{ Place = $user; Written = $user; Label = 'ユーザーのフォルダ'; Environment = $fakePlaces }
                @{ Place = $user; Written = $user.Replace('\', '/').ToLowerInvariant(); Label = 'ユーザーのフォルダ'; Environment = $fakePlaces }
                @{ Place = $cargo; Written = $cargo; Label = 'CARGO_HOME'; Environment = $fakePlaces }
                @{ Place = $cargo; Written = $cargo.Replace('\', '\\').ToUpperInvariant(); Label = 'CARGO_HOME'; Environment = $fakePlaces }
                @{ Place = $repositoryRoot; Written = $repositoryRoot; Label = 'リポジトリのルート'; Environment = @{} }
                @{ Place = $env:USERPROFILE; Written = $env:USERPROFILE; Label = 'ユーザーのフォルダ'; Environment = @{} }
            )
            foreach ($case in $cases) {
                $result = Test-Replaced $licenseKey (Add-DocumentLine $license $case.Written) $case.Environment
                Assert-Check $result @('フォルダの場所')
                Assert-Contains $result.Output $case.Label "場所の種類がない: $($result.Output)"
                Assert-NoPlace $result.Output $case.Place
            }
            $result = Test-Replaced $exeKey (Add-Tail (Copy-Entries)[$exeKey] $utf16.GetBytes($cargo)) $fakePlaces
            Assert-Check $result @('フォルダの場所')
            Assert-Contains $result.Output 'CARGO_HOME' '場所の種類がない'
            Assert-NoPlace $result.Output $cargo
            Assert-True (-not (Test-Path -LiteralPath env:CARGO_HOME)) '呼んだ側になかった CARGO_HOME が残っている'
        } finally {
            $env:CARGO_HOME = $callerCargoHome
        }
    }

    Invoke-Case 'C13' {
        $exe = (Copy-Entries)[$exeKey]
        $result = Test-Replaced $exeKey (Set-Everywhere $exe $latin1.GetBytes("imm32.dll`0") $latin1.GetBytes("evil3.dll`0"))
        Assert-Check $result @('追加の部品')
        Assert-Contains $result.Output 'evil3.dll' 'DLL の名前がない'
        Assert-Contains $result.Output 'docs/adr/0052-release-distribution.md' "一覧に足す前に読む文書がない: $($result.Output)"
        # 遅延読み込みの表。 一覧にある名前なら合格し、ない名前なら落ちる
        Assert-Check (Test-Replaced $exeKey (Add-DelayImport $exe 'DXGI.DLL'))
        $result = Test-Replaced $exeKey (Add-DelayImport $exe 'evil.dll')
        Assert-Check $result @('追加の部品')
        Assert-Contains $result.Output 'NG 追加の部品: utattemix.exe: 許した一覧にない DLL を読み込む: evil.dll' "どのファイルかが出ない: $($result.Output)"

        # ほかの 3 つでも、通常と遅延の読み込みの表を見て、どのファイルかを出す。 Find は、そのファイルが通常の表で読む DLL
        $targets = @(
            @{ Key = $separatorKey; Find = "d3d12.dll`0"; Replacement = "evil3.dll`0" }
            @{ Key = $onnxKey; Find = "dbghelp.dll`0"; Replacement = "evil007.dll`0" }
            @{ Key = $dxcKey; Find = "ADVAPI32.dll`0"; Replacement = "evil0032.dll`0" }
        )
        foreach ($target in $targets) {
            $name = $target.Key.Split('/')[1]
            $original = (Copy-Entries)[$target.Key]
            $evil = $target.Replacement.TrimEnd([char]0)
            $result = Test-Replaced $target.Key (Set-Everywhere $original $latin1.GetBytes($target.Find) $latin1.GetBytes($target.Replacement))
            Assert-Check $result @('追加の部品')
            Assert-Contains $result.Output "NG 追加の部品: $($name): 許した一覧にない DLL を読み込む: $evil" "どのファイルかが出ない: $($result.Output)"
            $result = Test-Replaced $target.Key (Add-DelayImport $original 'evil.dll')
            Assert-Check $result @('追加の部品')
            Assert-Contains $result.Output "NG 追加の部品: $($name): 許した一覧にない DLL を読み込む: evil.dll" "遅延の表のどのファイルかが出ない: $($result.Output)"
        }

        # UCRT は dxcompiler.dll だけに許す
        $ucrt = 'api-ms-win-crt-heap-l1-1-0.dll'
        $dxc = (Copy-Entries)[$dxcKey]
        Assert-Check (Test-Replaced $dxcKey (Add-DelayImport $dxc $ucrt))
        foreach ($key in $exeKey, $separatorKey, $onnxKey) {
            $result = Test-Replaced $key (Add-DelayImport (Copy-Entries)[$key] $ucrt)
            Assert-Check $result @('追加の部品')
            Assert-Contains $result.Output "NG 追加の部品: $($key.Split('/')[1]): 許した一覧にない DLL を読み込む: $ucrt" "UCRT を許している: $($result.Output)"
        }
        # dxcompiler.dll に許すのは、今読み込んでいる 11 個だけ
        Assert-Denied ([ordered]@{ $dxcKey = 'api-ms-win-crt-conio-l1-1-0.dll' })
        # 1507 にあると言えない 4 つの API セットは、onnxruntime.dll だけに許す。 advapi32.dll は dxcompiler.dll だけに許す
        $fourApiSets = @(
            'api-ms-win-core-file-l1-2-2.dll'
            'api-ms-win-core-libraryloader-l1-2-1.dll'
            'api-ms-win-core-heap-l2-1-0.dll'
            'api-ms-win-core-kernel32-legacy-l1-1-6.dll'
        )
        Assert-Check (Test-Imports ([ordered]@{ $onnxKey = $fourApiSets }))
        Assert-Denied ([ordered]@{
                $exeKey       = $fourApiSets + 'advapi32.dll'
                $separatorKey = $fourApiSets + 'advapi32.dll'
                # 2 つの DLL の入れ違い
                $onnxKey      = 'advapi32.dll'
                $dxcKey       = 'api-ms-win-core-heap-l2-1-0.dll'
            })
        # Visual C++ のランタイムと、同じ ZIP の DLL は、どのファイルの読み込みの表でも許さない
        # (onnxruntime.dll と dxcompiler.dll は、実行の途中にフォルダを付けて読むので、表には現れない)
        $nowhere = 'vcruntime140.dll', 'onnxruntime.dll', 'dxcompiler.dll'
        Assert-Denied ([ordered]@{ $exeKey = $nowhere; $separatorKey = $nowhere; $onnxKey = $nowhere; $dxcKey = $nowhere })
        # 通信の winhttp.dll は、モデルをダウンロードする utattemix.exe だけに許す (ADR 0058 は DLL の通信を認めない)
        $winhttp = 'winhttp.dll'
        Assert-Check (Test-Replaced $exeKey (Add-DelayImport $exe $winhttp))
        foreach ($key in $separatorKey, $onnxKey, $dxcKey) {
            $result = Test-Replaced $key (Add-DelayImport (Copy-Entries)[$key] $winhttp)
            Assert-Check $result @('追加の部品')
            Assert-Contains $result.Output "NG 追加の部品: $($key.Split('/')[1]): 許した一覧にない DLL を読み込む: $winhttp" "通信の DLL を許している: $($result.Output)"
        }
    }

    Invoke-Case 'C14' {
        $exe = (Copy-Entries)[$exeKey]
        $layout = Get-PeLayout $exe
        $broken = [ordered]@{}
        $bytes = [byte[]]$exe.Clone(); Set-UInt32 $bytes $layout.ImportDirectory 0x7FFFFFF0; $broken['読み込みの表の RVA'] = $bytes
        $bytes = [byte[]]$exe.Clone(); Set-UInt32 $bytes $layout.ImportDirectory 0; $broken['読み込みの表がない'] = $bytes
        $bytes = [byte[]]$exe.Clone(); $bytes[0] = 0x58; $broken['MZ'] = $bytes
        $bytes = [byte[]]$exe.Clone(); $bytes[[System.BitConverter]::ToInt32($exe, 0x3C)] = 0x58; $broken['PE'] = $bytes
        $bytes = [byte[]]$exe.Clone(); Set-UInt32 $bytes 0x3C 4294967280; $broken['e_lfanew'] = $bytes
        $bytes = [byte[]]$exe.Clone(); $bytes[$layout.Optional] = 0x0B; $bytes[$layout.Optional + 1] = 0x01; $broken['PE32+ でない'] = $bytes
        $half = [byte[]]::new($exe.Length / 2); [System.Array]::Copy($exe, $half, $half.Length); $broken['半分'] = $half
        $head = [byte[]]::new(100); [System.Array]::Copy($exe, $head, 100); $broken['100 バイト'] = $head
        # 終わりの印の前にセクションが終わる。 本物の 1 つ目の項目を、セクションの終わりの 20 バイトに置く
        $bytes = [byte[]]$exe.Clone()
        $section = $layout.Sections | Where-Object { $layout.ImportRva -ge $_.Address -and $layout.ImportRva -lt $_.Address + $_.VirtualSize }
        $first = $section.RawPointer + $layout.ImportRva - $section.Address
        $space = Add-SlackSpace $bytes
        [System.Array]::Copy($exe, $first, $bytes, $space.End - 20, 20)
        Set-UInt32 $bytes $layout.ImportDirectory ($space.EndRva - 20)
        $broken['終わりの印がない'] = $bytes
        # 末尾が欠けている。 読み込みの表も版の情報も残るが、最後のセクションがファイルに収まらない
        $cut = [byte[]]::new($exe.Length - 4097); [System.Array]::Copy($exe, $cut, $cut.Length); $broken['末尾が欠けている'] = $cut
        # 名前がセクションの外を指す
        $bytes = [byte[]]$exe.Clone(); Set-UInt32 $bytes ($first + 12) 0x7FFFFFF0; $broken['名前の RVA'] = $bytes
        $broken['遅延の表の RVA'] = Add-DelayImport $exe 'dxgi.dll'
        Set-UInt32 $broken['遅延の表の RVA'] $layout.DelayDirectory 0x7FFFFFF0
        $broken['遅延の表が RVA でない'] = Add-DelayImport $exe 'dxgi.dll' 0
        # 読めるが、サブシステムだけが 3 (console)。 -WithBuild でない実行でも、黒い窓の確認を見る
        $bytes = [byte[]]$exe.Clone(); $bytes[$layout.Optional + 68] = 3
        Assert-Check (Test-Replaced $exeKey $bytes) @('黒い窓')
        foreach ($name in $broken.Keys) {
            $result = Test-Replaced $exeKey $broken[$name]
            Assert-True ($result.Code -eq 1) "$($name): 失敗するはずが終了コード $($result.Code): $($result.Output)"
            Assert-True ($result.Output -cmatch '(?m)^NG 追加の部品: .*読めない') "$($name): 読めないことが出ない: $($result.Output)"
        }
        # ほかの 3 つも、途中で切れると落ちる。 署名の付いた DLL は末尾が署名なので、最後のセクションの 1 バイト手前でも切る
        foreach ($key in $addedKeys) {
            $name = $key.Split('/')[1]
            $original = (Copy-Entries)[$key]
            $end = [int](((Get-PeLayout $original).Sections | ForEach-Object { $_.RawPointer + $_.RawSize }) | Measure-Object -Maximum).Maximum
            foreach ($length in [int][Math]::Floor($original.Length / 2), ($end - 1)) {
                $cut = [byte[]]::new($length)
                [System.Array]::Copy($original, $cut, $length)
                $result = Test-Replaced $key $cut
                Assert-True ($result.Code -eq 1) "$name ($length): 失敗するはずが終了コード $($result.Code): $($result.Output)"
                Assert-Contains $result.Output "NG 追加の部品: $($name): 読み込みの表を読めない" "$name ($length): 読めないことが出ない: $($result.Output)"
            }
        }
        $separator = (Copy-Entries)[$separatorKey]
        $bytes = [byte[]]$separator.Clone(); $bytes[(Get-PeLayout $separator).Optional + 68] = 3
        $result = Test-Replaced $separatorKey $bytes
        Assert-Check $result @('黒い窓')
        Assert-Contains $result.Output 'NG 黒い窓: vox-separator.exe のサブシステムが 3 である' "どのファイルかが出ない: $($result.Output)"
        # ZIP でないファイルと、ないファイル
        $zip = New-Package (Copy-Entries)
        Set-TextFile $zip 'not a zip'
        Set-TextFile "$zip.sha256" (Get-Sha256Text $zip $realName)
        Assert-Check (Invoke-Check $zip) @('中身')
        Assert-Check (Invoke-Check (Join-Path $workDirectory "none/$realName.zip")) @('中身')
        # 同じ名前の項目が 2 つあって展開できない ZIP。 失敗の文に、展開先 (ユーザーのフォルダの下) のパスを出さない
        $zip = New-Package (Copy-Entries)
        $archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Update)
        try { [void]$archive.CreateEntry($licenseKey) } finally { $archive.Dispose() }
        Set-TextFile "$zip.sha256" (Get-Sha256Text $zip $realName)
        $result = Invoke-Check $zip
        Assert-Check $result @('中身')
        Assert-Contains $result.Output '展開できない' "展開の失敗の文がない: $($result.Output)"
        Assert-NotContains $result.Output 'utattemix-check-' '出力に展開先のパスが出ている'
        Assert-NoPlace $result.Output $env:USERPROFILE
    }

    Invoke-Case 'C15' {
        $exe = (Copy-Entries)[$exeKey]
        $cases = @(
            @{ Find = $latin1.GetBytes('kernel32.dll'); Replacement = $latin1.GetBytes('oleaut32.dll'); Message = 'KERNEL32.dll' }
            @{ Find = $utf8.GetBytes('C:\Windows\Fonts'); Replacement = $utf8.GetBytes('C:\Windows\Fontz'); Message = 'UTF-8' }
            @{ Find = $utf16.GetBytes('Utattemix'); Replacement = $utf16.GetBytes('Utattemiz'); Message = 'UTF-16' }
        )
        foreach ($case in $cases) {
            $result = Test-Replaced $exeKey (Set-Everywhere $exe $case.Find $case.Replacement)
            Assert-Check $result @('検査が壊れている')
            Assert-Contains $result.Output $case.Message "文がない: $($result.Output)"
        }
        foreach ($key in $addedKeys) {
            $name = $key.Split('/')[1]
            $result = Test-Replaced $key (Set-Everywhere (Copy-Entries)[$key] $latin1.GetBytes('kernel32.dll') $latin1.GetBytes('oleaut32.dll'))
            Assert-Check $result @('検査が壊れている')
            Assert-Contains $result.Output "NG 検査が壊れている: $($name): KERNEL32.dll の読み込みを読み取れない" "どのファイルかが出ない: $($result.Output)"
        }
    }

    Invoke-Case 'C16' {
        $entries = Copy-Entries
        $entries.Remove($licenseKey)
        $entries[$exeKey] = Add-Tail $entries[$exeKey] $utf8.GetBytes('D:\Users\x\')
        $zip = New-Package $entries
        Set-TextFile "$zip.sha256" ('0' * 64 + "  $realName.zip`n")
        Assert-Check (Invoke-Check $zip) @('中身', '照合用の値', 'フォルダの場所')
        # 直接呼んだときも、0 でない終了コードで終わる
        $run = Invoke-Pwsh $null @('-File', $checkScript, $zip) @{}
        Assert-True ($run.Code -eq 1) "直接呼ぶと終了コードが $($run.Code)"
    }
} finally {
    if ([System.IO.Directory]::Exists($workDirectory)) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
