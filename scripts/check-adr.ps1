#Requires -Version 7
# 依存クレートのすべてに ADR (docs/adr/README.md) があるかを検査する。
# PowerShell 7 で、リポジトリのルートを現在のディレクトリにして実行する。
#
# 出力: ADR のない依存のクレート名を序数比較の昇順に 1 行ずつ、最後の行に True (すべてある) か False (欠けがある)。
param(
    # ADR を置いたフォルダ。 存在しない場合は ADR なしとして扱う
    [string]$AdrDirectory = 'docs/adr',
    # 検査する依存のクレート名。 空の配列は依存なし。
    # 引数そのものを省略したときだけ、cargo metadata からワークスペース外の依存をすべて集める
    [string[]]$Dependencies
)

$ErrorActionPreference = 'Stop'

if (-not $PSBoundParameters.ContainsKey('Dependencies')) {
    # cargo は UTF-8 で出力するため、コンソールの文字コードが 932 などでも非 ASCII が化けないよう、実行の間だけ UTF-8 にする
    $previousEncoding = [Console]::OutputEncoding
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    try {
        $json = cargo metadata --format-version 1 --no-deps
        $exitCode = $LASTEXITCODE
    } finally {
        [Console]::OutputEncoding = $previousEncoding
    }
    if ($exitCode -ne 0) {
        throw "cargo metadata が失敗した (exit $exitCode)"
    }
    $meta = ($json -join "`n") | ConvertFrom-Json
    $workspaceNames = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    foreach ($package in $meta.packages) {
        [void]$workspaceNames.Add([string]$package.name)
    }
    $collected = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    foreach ($package in $meta.packages) {
        foreach ($dependency in $package.dependencies) {
            $name = [string]$dependency.name
            if (-not $workspaceNames.Contains($name)) {
                [void]$collected.Add($name)
            }
        }
    }
    $Dependencies = [string[]]@($collected)
}

# ADR のあるクレート名 (大文字・小文字を区別する)
$documented = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
if (Test-Path -LiteralPath $AdrDirectory -PathType Container) {
    $files = Get-ChildItem -LiteralPath $AdrDirectory -File |
        Where-Object { $_.Name -like '*.md' -and $_.Name -ine 'README.md' }
    foreach ($file in $files) {
        foreach ($line in (Get-Content -LiteralPath $file.FullName -Encoding utf8)) {
            if ($line.StartsWith('- 対象クレート: ', [System.StringComparison]::Ordinal)) {
                $list = $line.Substring('- 対象クレート: '.Length)
                foreach ($part in $list.Split(',')) {
                    $name = $part.Trim()
                    if ($name.Length -gt 0) {
                        [void]$documented.Add($name)
                    }
                }
            }
        }
    }
}

$missing = [System.Collections.Generic.List[string]]::new()
foreach ($dependency in $Dependencies) {
    if (-not $documented.Contains($dependency) -and -not $missing.Contains($dependency)) {
        $missing.Add($dependency)
    }
}
$missing.Sort([System.StringComparer]::Ordinal)

foreach ($name in $missing) {
    Write-Output $name
}
if ($missing.Count -eq 0) { Write-Output 'True' } else { Write-Output 'False' }
