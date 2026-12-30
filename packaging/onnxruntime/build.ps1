#Requires -Version 7
# 配布する onnxruntime.dll を、ONNX Runtime のソースから作る。 版、指定、DXC をビルドしない 2 か所の変更は ADR 0058。
# PowerShell 7 で `pwsh packaging/onnxruntime/build.ps1 -WorkDirectory <空のフォルダ> [-Jobs 4]` として実行する。
# -AllowBuildTools は、Enterprise がないときに Build Tools を使う。 確認用で、作った DLL は配ってはいけない。
#
# 出力: <WorkDirectory>/out/onnxruntime.dll と .sha256。 標準出力に、大きさ、SHA-256、読み込む DLL、
# リンクの指定にある .lib を出す。 どの段も、失敗したら 0 でない終了コードで終わる。
# DLL にはビルドしたフォルダの絶対パスが入るので、ユーザーのフォルダ、CARGO_HOME、リポジトリの下では作らない。

param(
    [Parameter(Mandatory)][string]$WorkDirectory,
    [ValidateRange(1, 64)][int]$Jobs = 4,
    [switch]$AllowBuildTools
)

$ErrorActionPreference = 'Stop'
# 外部のコマンドの失敗は終了コードで見て、することを添えて知らせる
$PSNativeCommandUseErrorActionPreference = $false

. (Join-Path $PSScriptRoot '../../scripts/package-paths.ps1')

$ortRepository = 'https://github.com/microsoft/onnxruntime.git'
$ortCommit = '6af1a932e2286d5c58166085d24c68783033edee'   # v1.31.1
# ADR 0058 の確認で通った組み合わせ。 依存の依存を黙って入れないように、すべてを並べる
$pythonPackages = @(
    'cmake==3.31.10'
    'ninja==1.13.2'
    'numpy==2.6.0'
    'onnx==1.24.0'
    'protobuf==7.37.1'
    'ml_dtypes==0.7.0'
)

# 読み込んではいけない DLL。 Visual C++ のランタイム、UCRT、通信 (使用状況の収集) に使うもの
$forbiddenImports = [ordered]@{
    'Visual C++ のランタイム' = '\A((vcruntime|msvcp|msvcr|concrt|vccorlib|vcomp|vcamp|mfcm?|atl)[0-9]|libomp|msvcrtd?\.dll\z)'
    'UCRT'                    = '\A(api-ms-win-crt-|ucrtbase)'
    '通信'                    = '\A(winhttp|wininet)\.dll\z'
}
# 検査が壊れて、いつも合格になることを防ぐ。 DLL に必ずあるものを、同じ読み方・探し方で見つけられること
$requiredDll = 'KERNEL32.dll'
$requiredText = 'onnxruntime'

function Assert-ExitCode([string]$What) {
    if ($LASTEXITCODE -ne 0) { throw "$What が失敗した (exit $LASTEXITCODE)" }
}

# ---- 道具 ----

function Find-VisualStudio([switch]$AllowBuildTools) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (-not [System.IO.File]::Exists($vswhere)) { throw 'vswhere.exe がない。 Visual Studio 2022 を入れる' }
    $products = @('Enterprise')
    if ($AllowBuildTools) { $products += 'BuildTools' }
    foreach ($product in $products) {
        # JSON の出力は、説明の日本語がコンソールの文字コードで化けて読めないことがあるので、値を 1 つずつ取る
        $arguments = '-products', "Microsoft.VisualStudio.Product.$product", '-version', '[17.0,18.0)',
            '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-latest', '-property'
        $path = & $vswhere @arguments installationPath
        Assert-ExitCode 'vswhere'
        if ($path) {
            $version = & $vswhere @arguments installationVersion
            Assert-ExitCode 'vswhere'
            if ($product -ne 'Enterprise') {
                Write-Warning 'Build Tools で作る。 この DLL は確認用で、配ってはいけない (ADR 0058)'
            }
            return [pscustomobject]@{ Product = $product; InstallationPath = $path; Version = $version }
        }
    }
    throw 'Visual Studio Enterprise 2022 (C++ の道具) がない。 確認用に Build Tools で作るときは -AllowBuildTools を付ける'
}

# vcvars64.bat が作る環境変数を、このプロセスに取り込む
function Import-VcVars([string]$InstallationPath, [string]$Directory) {
    $vcvars = Join-Path $InstallationPath 'VC\Auxiliary\Build\vcvars64.bat'
    if (-not [System.IO.File]::Exists($vcvars)) { throw 'vcvars64.bat がない' }
    $batch = Join-Path $Directory 'vcvars.cmd'
    [System.IO.File]::WriteAllLines($batch, [string[]]('@echo off', "call `"$vcvars`" >nul || exit /b 1", 'set'))
    # コードページは変えない。 chcp 65001 にすると、後の CMake の構成が失敗することがある。
    # cmd の出力と、PowerShell が読む文字コードは、どちらも今のコンソールのもので一致する
    $variables = & cmd.exe /d /c $batch
    Assert-ExitCode 'vcvars64.bat'
    foreach ($line in $variables) {
        if ($line -match '\A([^=]+)=(.*)\z') { [System.Environment]::SetEnvironmentVariable($Matches[1], $Matches[2]) }
    }
}

# 作業フォルダの仮想環境に、版を決めたものを入れて、PATH の先頭に置く
function New-BuildEnvironment([string]$Directory) {
    python --version
    Assert-ExitCode 'python'
    python -m venv $Directory
    Assert-ExitCode '仮想環境の作成'
    $python = Join-Path $Directory 'Scripts/python.exe'
    & $python -m pip install --disable-pip-version-check --only-binary=:all: --no-deps @pythonPackages
    Assert-ExitCode 'pip install'
    & $python -m pip check --disable-pip-version-check
    Assert-ExitCode 'pip check'
    $env:PATH = (Join-Path $Directory 'Scripts') + ';' + $env:PATH

    $cmakeVersion = @(cmake --version)[0]
    Assert-ExitCode 'cmake'
    if ($cmakeVersion -notmatch '\Acmake version 3\.31\.') { throw "cmake が 3.31 系でない: $cmakeVersion" }
    Write-Output $cmakeVersion
    $ninjaVersion = ninja --version
    Assert-ExitCode 'ninja'
    Write-Output "ninja $ninjaVersion"
}

# Git for Windows の patch.exe の場所を返す。 PATH の順に任せると、ほかの道具の patch.exe (Strawberry Perl など) が
# 選ばれて、ONNX Runtime の依存のパッチが当たらないことがある
function Find-GitPatch {
    $git = Get-Command git -CommandType Application -ErrorAction Ignore | Select-Object -First 1
    if ($git) {
        # git.exe は、<Git>\cmd、<Git>\bin、<Git>\mingw64\bin などにある
        $directory = [System.IO.Path]::GetDirectoryName($git.Source)
        foreach ($level in 1, 2) {
            $directory = [System.IO.Path]::GetDirectoryName($directory)
            if (-not $directory) { break }
            $patch = Join-Path $directory 'usr/bin/patch.exe'
            # CMake に渡すので、区切りは / にする
            if ([System.IO.File]::Exists($patch)) { return [System.IO.Path]::GetFullPath($patch).Replace('\', '/') }
        }
    }
    throw 'Git for Windows の patch.exe (<Git>\usr\bin\patch.exe) がない。 Git for Windows を入れて、その git が PATH で最初に見つかるようにする'
}

# ---- ソース ----

function Get-OrtSource([string]$Directory) {
    git init --quiet $Directory
    Assert-ExitCode 'git init'
    # 確認に使ったビルドと同じ行末にする
    git -C $Directory config core.autocrlf true
    Assert-ExitCode 'git config core.autocrlf'
    git -C $Directory config core.longpaths true
    Assert-ExitCode 'git config core.longpaths'
    git -C $Directory fetch --quiet --depth 1 $ortRepository $ortCommit
    Assert-ExitCode 'ONNX Runtime の取得'
    git -C $Directory checkout --quiet --detach FETCH_HEAD
    Assert-ExitCode 'git checkout'
    $head = git -C $Directory rev-parse HEAD
    Assert-ExitCode 'git rev-parse'
    if ($head -cne $ortCommit) { throw "取り出した commit が違う: $head (決めた値は $ortCommit)" }
    Write-Output "ONNX Runtime: $head"
}

function Add-NoDxcPatch([string]$SourceDirectory) {
    git -C $SourceDirectory apply --verbose (Join-Path $PSScriptRoot 'no-dxc.patch')
    Assert-ExitCode 'no-dxc.patch の適用'
    git -C $SourceDirectory diff --quiet
    if ($LASTEXITCODE -ne 1) { throw 'no-dxc.patch を当てても、ソースが変わらない' }
}

# Dawn の CMakeLists.txt の中身から、dxcompiler へのリンクを外したものを返す
function Edit-DawnCMakeLists([string]$Content) {
    $pattern = '(?m)^(# Linking with dxcompiler after bundling[^\n]*\n(?:#[^\n]*\n)*)if \(DAWN_USE_BUILT_DXC\)' +
        '(?=\r?\n[ \t]*target_link_libraries\(dawn_native PRIVATE dxcompiler\)\r?$)'
    $count = [regex]::Matches($Content, $pattern).Count
    if ($count -ne 1) { throw "Dawn の CMakeLists.txt の置き換える文が $count 回ある (1 回でない)。 ADR 0058 の手順を見直す" }
    return [regex]::Replace($Content, $pattern, '${1}if (FALSE)')
}

# ---- ビルド ----

function Invoke-OrtBuild([string]$SourceDirectory, [string]$BuildDirectory, [string]$Step, [string]$PatchPath) {
    $arguments = @(
        'tools/ci_build/build.py', '--build_dir', $BuildDirectory, '--config', 'Release', $Step
        '--build_shared_lib', '--use_webgpu', '--enable_msvc_static_runtime', '--no_telemetry'
        '--skip_tests', '--skip_submodule_sync', '--compile_no_warning_as_error'
        '--target', 'onnxruntime', '--cmake_generator', 'Ninja', '--parallel', "$Jobs"
        '--cmake_extra_defines', 'onnxruntime_BUILD_UNIT_TESTS=OFF', "Patch_EXECUTABLE=$PatchPath"
    )
    Push-Location -LiteralPath $SourceDirectory
    try {
        python @arguments
        Assert-ExitCode "build.py $Step"
    } finally {
        Pop-Location
    }
}

# CMakeCache.txt に書かれた値を返す
function Get-CMakeCacheValue([string]$Content, [string]$Name) {
    $match = [regex]::Match($Content, "(?m)^$([regex]::Escape($Name)):[A-Z]+=([^\r\n]*)")
    if (-not $match.Success) { throw "CMakeCache.txt に $Name がない" }
    return $match.Groups[1].Value
}

# ---- 検査 ----

# dumpbin で、通常と遅延の読み込みの DLL の名前を読む
function Get-DllDependencies([string]$Path) {
    $previousLanguage = $env:VSLANG
    $env:VSLANG = '1033'   # 見出しを英語にする
    try {
        $output = dumpbin /nologo /dependents $Path
        Assert-ExitCode 'dumpbin'
    } finally {
        $env:VSLANG = $previousLanguage
    }
    $normal = [System.Collections.Generic.List[string]]::new()
    $delayed = [System.Collections.Generic.List[string]]::new()
    $current = $null
    foreach ($line in $output) {
        if ($line -match 'has the following dependencies:') { $current = $normal }
        elseif ($line -match 'has the following delay load dependencies:') { $current = $delayed }
        elseif ($line -match '\A\s*Summary\s*\z') { $current = $null }
        elseif ($null -ne $current -and $line -match '\A\s+(\S+\.dll)\s*\z') { $current.Add($Matches[1]) }
    }
    if ($requiredDll -notin $normal) { throw "検査が壊れている: $requiredDll の読み込みを読み取れない" }
    return [pscustomobject]@{ Normal = $normal.ToArray(); Delayed = $delayed.ToArray() }
}

# 読み込んではいけない DLL を、1 件 1 行で返す
function Find-ForbiddenImports([string[]]$Names) {
    foreach ($name in $Names) {
        foreach ($kind in $forbiddenImports.Keys) {
            if ($name -match $forbiddenImports[$kind]) { "NG 読み込み ($kind): $name" }
        }
    }
}

# DLL に入っているフォルダの場所を返す。 見つけた場所そのものは出さない (公開される記録に残るため)。
# 探し方は scripts/check-package.ps1 と同じ
function Find-PrivatePlaces([byte[]]$Bytes, [string]$Root) {
    $patterns = [ordered]@{ '<ドライブ>:\Users\ の形' = '[A-Za-z]:(?:\\\\|\\|/)Users(?:\\\\|\\|/)' }
    foreach ($place in Get-PrivatePaths -Root $Root) {
        $patterns[$place.Label] = ($place.Path.Split([char[]]'\/') | ForEach-Object { [regex]::Escape($_) }) -join '(?:\\\\|\\|/)'
    }
    # 同じバイト列を、UTF-8 と、UTF-16LE (偶数の位置と奇数の位置) の文字列にする
    $views = [ordered]@{
        'UTF-8'  = @([System.Text.Encoding]::UTF8.GetString($Bytes))
        'UTF-16' = @(
            [System.Text.Encoding]::Unicode.GetString($Bytes)
            [System.Text.Encoding]::Unicode.GetString($Bytes, 1, $Bytes.Length - 1)
        )
    }
    foreach ($encoding in $views.Keys) {
        if (-not ($views[$encoding] -match $requiredText)) { "NG 検査が壊れている: $requiredText を見つけられない ($encoding)" }
        foreach ($label in $patterns.Keys) {
            $count = 0
            foreach ($text in $views[$encoding]) {
                # [regex] のメソッドは、PowerShell が引数を記録して大きな文字列で遅いので、-split で数える
                $count += ($text -split $patterns[$label], 0, 'IgnoreCase, CultureInvariant').Count - 1
            }
            if ($count -gt 0) { "NG フォルダの場所: $label が $count 件ある ($encoding)" }
        }
    }
}

# build.ninja から、onnxruntime.dll のリンクの指定にある .lib の名前を読む。 静的ライブラリのほかに、DLL を読み込むための
# .lib (kernel32.lib など) も含む。 指定に書かれない C と C++ のランタイムと、ヘッダーだけの部品は出ない
function Get-LinkedLibraries([string]$NinjaContent) {
    $block = [regex]::Match($NinjaContent,
        '(?m)^build onnxruntime\.dll[^\r\n]*: CXX_SHARED_LIBRARY_LINKER__onnxruntime_[^\r\n]*(?:\r?\n  [^\r\n]*)*')
    $line = [regex]::Match($block.Value, '(?m)^  LINK_LIBRARIES = ([^\r\n]*)')
    if (-not $line.Success) { throw 'build.ninja に onnxruntime.dll のリンクの指定がない' }
    # ninja は、空白、:、$ の前に $ を置く
    $line.Groups[1].Value -split '(?<!\$) +' |
        ForEach-Object { $_ -replace '\$([ :$])', '$1' } |
        Where-Object { $_ -match '\.lib\z' } |
        Select-Object -Unique
}

# ---- 順に流す ----

$root = Get-ActualPath (Join-Path $PSScriptRoot '../..')
$work = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($WorkDirectory)
if ([System.IO.Directory]::Exists($work) -and [System.IO.Directory]::GetFileSystemEntries($work).Count -gt 0) {
    throw '作業フォルダが空でない。 空のフォルダを指定する'
}
[void][System.IO.Directory]::CreateDirectory($work)
# vcvars64.bat は PATH の前に足すので、取り込む前の git を使う
$patch = Find-GitPatch
$sourceDirectory = Join-Path $work 'src'
$buildDirectory = Join-Path $work 'b'
$releaseDirectory = Join-Path $buildDirectory 'Release'

$visualStudio = Find-VisualStudio -AllowBuildTools:$AllowBuildTools
Import-VcVars $visualStudio.InstallationPath $work
Write-Output "Visual Studio: $($visualStudio.Product) $($visualStudio.Version)"
Write-Output "MSVC: $env:VCToolsVersion"
Write-Output "Windows SDK: $("$env:WindowsSDKVersion".TrimEnd('\'))"
$patchVersion = @(& $patch --version)[0]
Assert-ExitCode 'patch.exe'
Write-Output "patch: $patchVersion ($patch)"

New-BuildEnvironment (Join-Path $work 'venv')
Get-OrtSource $sourceDirectory
Add-NoDxcPatch $sourceDirectory

Invoke-OrtBuild $sourceDirectory $buildDirectory '--update' $patch
# 道具が PATH の順で思わぬものにならないかを、後で調べられるように記録する
$cache = [System.IO.File]::ReadAllText((Join-Path $releaseDirectory 'CMakeCache.txt'))
foreach ($name in 'CMAKE_CXX_COMPILER', 'CMAKE_MAKE_PROGRAM', 'Patch_EXECUTABLE') {
    Write-Output "${name}: $(Get-CMakeCacheValue $cache $name)"
}
$usedPatch = (Get-CMakeCacheValue $cache 'Patch_EXECUTABLE').Replace('\', '/')
if ($usedPatch -ne $patch) { throw "CMake が使った patch.exe が違う: $usedPatch (指定は $patch)" }
# Dawn のソースは CMake の構成で取得されるので、構成とビルドの間で直す
$dawnCMakeLists = Join-Path $releaseDirectory '_deps/dawn-src/src/dawn/native/CMakeLists.txt'
[System.IO.File]::WriteAllText($dawnCMakeLists, (Edit-DawnCMakeLists ([System.IO.File]::ReadAllText($dawnCMakeLists))))
Invoke-OrtBuild $sourceDirectory $buildDirectory '--build' $patch

$dll = Join-Path $releaseDirectory 'onnxruntime.dll'
if (-not [System.IO.File]::Exists($dll)) { throw 'ビルドの後に onnxruntime.dll がない' }
$bytes = [System.IO.File]::ReadAllBytes($dll)
$hash = (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash.ToLowerInvariant()
$dependencies = Get-DllDependencies $dll

Write-Output "大きさ: $($bytes.Length) バイト"
Write-Output "SHA-256: $hash"
Write-Output "通常の読み込み ($($dependencies.Normal.Count) 個):"
$dependencies.Normal | ForEach-Object { "  $_" }
Write-Output "遅延の読み込み ($($dependencies.Delayed.Count) 個):"
$dependencies.Delayed | ForEach-Object { "  $_" }
$libraries = @(Get-LinkedLibraries ([System.IO.File]::ReadAllText((Join-Path $releaseDirectory 'build.ninja'))))
Write-Output "リンクの指定にある .lib ($($libraries.Count) 個。 読み込み用を含む。 C と C++ のランタイムとヘッダーだけの部品は出ない):"
$libraries | ForEach-Object { "  $_" }

$failures = @(
    Find-ForbiddenImports ($dependencies.Normal + $dependencies.Delayed)
    Find-PrivatePlaces $bytes $root
)
if ($failures.Count -gt 0) {
    $failures
    Write-Output 'この DLL は配らない'
    exit 1
}

$outDirectory = Join-Path $work 'out'
[void][System.IO.Directory]::CreateDirectory($outDirectory)
Copy-Item -LiteralPath $dll -Destination $outDirectory
[System.IO.File]::WriteAllText((Join-Path $outDirectory 'onnxruntime.dll.sha256'), "$hash  onnxruntime.dll`n")
if ($visualStudio.Product -eq 'Enterprise') {
    Write-Output '合格: out/onnxruntime.dll'
} else {
    Write-Output "確認用。 配ってはいけない ($($visualStudio.Product) で作った): out/onnxruntime.dll"
}
exit 0
