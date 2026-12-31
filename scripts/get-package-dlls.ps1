#Requires -Version 7
# 配布する ZIP に入れる DLL を取り寄せて、SHA-256 を確かめる。 一覧は packaging/separator-dlls.json。
# PowerShell 7 で `pwsh scripts/get-package-dlls.ps1 [-Destination <フォルダ>]` として実行する。
# -Destination を付けると、そのフォルダ (開発では target\debug) にも写す。
#
# 置き場所は target/package-dlls/<SHA-256>/<名前>。 使う前に毎回 SHA-256 を確かめ、合えば取り寄せない。
# 出力: 確かめた DLL の、置き場所の絶対パスを 1 行ずつ。 失敗したときは 0 でない終了コードで終わる。

[CmdletBinding()]
param([string]$Destination)

$ErrorActionPreference = 'Stop'
# curl の失敗は終了コードで見て、することを添えて知らせる
$PSNativeCommandUseErrorActionPreference = $false

$root = [System.IO.Path]::GetDirectoryName($PSScriptRoot)
$listName = 'packaging/separator-dlls.json'
$cacheDirectory = Join-Path $root 'target/package-dlls'
$curl = Join-Path $env:SystemRoot 'System32\curl.exe'

function Test-Hash([string]$Path, [string]$Sha256) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant() -ceq $Sha256
}

# $Dll の url の先を $Path に取る
function Save-Download($Dll, [string]$Path) {
    & $curl --fail --location --proto '=https,file' --retry 3 --retry-all-errors --silent --show-error --output $Path $Dll.url
    if ($LASTEXITCODE -ne 0) {
        throw "$($Dll.name) を取れない (curl exit $LASTEXITCODE): $($Dll.url)。 ネットと $listName の url を確かめて、もう一度実行する"
    }
}

# entry のある $Dll は url の先が ZIP なので、$ZipPath の中の entry を $Path に取り出す
function Expand-Entry($Dll, [string]$ZipPath, [string]$Path) {
    try {
        $archive = [System.IO.Compression.ZipFile]::OpenRead($ZipPath)
        try {
            $entry = $archive.GetEntry($Dll.entry)
            if ($null -eq $entry) {
                throw "取り寄せた ZIP に $($Dll.entry) がない"
            }
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $Path, $true)
        } finally {
            $archive.Dispose()
        }
    } catch {
        throw "$($Dll.name) を取り出せない: $($_.Exception.Message)。 $listName の url と entry を確かめて、もう一度実行する"
    }
}

# 置き場所に、SHA-256 の合う DLL を置いて、そのパスを返す
function Get-Dll($Dll) {
    $directory = Join-Path $cacheDirectory $Dll.sha256
    $path = Join-Path $directory $Dll.name
    if ([System.IO.File]::Exists($path)) {
        if (Test-Hash $path $Dll.sha256) { return $path }
        [System.IO.File]::Delete($path)
    }
    [void][System.IO.Directory]::CreateDirectory($directory)
    # 途中で切れたものや違う中身が正しい名前で残らないように、別の名前で受けて、合ってから置く
    $download = "$path.download"
    $partial = "$path.partial"
    try {
        Save-Download $Dll $download
        $received = $download
        if ($Dll.entry) {
            Expand-Entry $Dll $download $partial
            $received = $partial
        }
        if (-not (Test-Hash $received $Dll.sha256)) {
            $actual = (Get-FileHash -LiteralPath $received -Algorithm SHA256).Hash.ToLowerInvariant()
            throw "$($Dll.name) の SHA-256 が合わない (期待: $($Dll.sha256) / 実際: $actual)。 $listName の url と sha256 を確かめて、もう一度実行する"
        }
        [System.IO.File]::Move($received, $path)
    } finally {
        foreach ($temporary in $download, $partial) {
            if ([System.IO.File]::Exists($temporary)) { [System.IO.File]::Delete($temporary) }
        }
    }
    return $path
}

$listPath = Join-Path $root $listName
if (-not [System.IO.File]::Exists($listPath)) {
    throw "$listName がない。 戻してから、もう一度実行する"
}
$dlls = @([System.IO.File]::ReadAllText($listPath, [System.Text.Encoding]::UTF8) | ConvertFrom-Json)
if ($dlls.Count -eq 0) {
    throw "$listName に DLL が 1 つもない。 直してから、もう一度実行する"
}

# name と sha256 は置き場所のパスになるので、何か取る前に、すべて確かめる
foreach ($dll in $dlls) {
    $name = [string]$dll.name
    if ($name -in '', '.', '..' -or [System.IO.Path]::GetFileName($name) -cne $name) {
        throw "$listName の name がファイル名でない: '$name'。 直してから、もう一度実行する"
    }
    if ([string]$dll.sha256 -cnotmatch '\A[0-9a-f]{64}\z') {
        throw "$listName の sha256 が、64 桁の小文字の 16 進でない: $name。 直してから、もう一度実行する"
    }
}

$paths = @(foreach ($dll in $dlls) { Get-Dll $dll })

if ($Destination) {
    # 相対の指定は、呼んだ側の今いる場所から見る
    $destinationPath = $PSCmdlet.GetUnresolvedProviderPathFromPSPath($Destination)
    [void][System.IO.Directory]::CreateDirectory($destinationPath)
    foreach ($path in $paths) {
        Copy-Item -LiteralPath $path -Destination $destinationPath -Force
    }
}

Write-Output $paths
