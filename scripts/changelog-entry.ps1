#Requires -Version 7
# CHANGELOG から、1 つの版の項目の本文を取り出す。
# PowerShell 7 で `pwsh scripts/changelog-entry.ps1 <版> [-Path CHANGELOG.md]` として実行する。
# 項目は `## <版> (YYYY-MM-DD)` の見出しの次の行から、次の `## ` の見出しの前か末尾まで。
#
# 出力: 本文を、前後の空行だけを除き、書いてあるとおりに UTF-8 (BOM なし) で出す。 最後は改行 1 つ。
# 標準出力にバイト列を直接書くので、子のプロセスとして呼んで受け取る。
# 見出しがない、2 つ以上ある、本文が空のときは、理由を標準エラーに出して終了コード 1。

[CmdletBinding()]
param(
    [Parameter(Position = 0)][string]$Version,
    [string]$Path = 'CHANGELOG.md'
)

$ErrorActionPreference = 'Stop'

# 本文を返す。 取り出せなければ、理由を例外にする
function Get-Entry {
    if (-not $Version) {
        throw '版を指定する (pwsh scripts/changelog-entry.ps1 <版>)'
    }
    $fullPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
    if (-not [System.IO.File]::Exists($fullPath)) {
        throw "$Path がない"
    }
    $fileBytes = [System.IO.File]::ReadAllBytes($fullPath)
    # UTF-8 でないファイルは、化けた文を出さずに失敗にする
    try {
        $text = [System.Text.UTF8Encoding]::new($false, $true).GetString($fileBytes)
    } catch {
        throw "$Path が UTF-8 でない。 UTF-8 で保存し直す"
    }
    if ($text.Length -gt 0 -and $text[0] -eq [char]0xFEFF) { $text = $text.Substring(1) }

    # 行は、改行を付けたまま持つ
    $lines = @($text -split '(?<=\n)')
    $heading = '\A## ' + [regex]::Escape($Version) + ' \([0-9]{4}-[0-9]{2}-[0-9]{2}\)\r?\n?\z'
    $headings = @(for ($i = 0; $i -lt $lines.Count; $i++) { if ($lines[$i] -cmatch $heading) { $i } })
    if ($headings.Count -eq 0) {
        throw "$Path に '## $Version (YYYY-MM-DD)' の見出しがない。 公開する版の項目を書く"
    }
    if ($headings.Count -gt 1) {
        throw "$Path に $Version の見出しが 2 つ以上ある ($($headings.Count) 個)。 1 つにまとめる"
    }

    $first = $headings[0] + 1
    $end = $first
    while ($end -lt $lines.Count -and -not $lines[$end].StartsWith('## ', [System.StringComparison]::Ordinal)) { $end++ }
    while ($first -lt $end -and [string]::IsNullOrWhiteSpace($lines[$first])) { $first++ }
    while ($end -gt $first -and [string]::IsNullOrWhiteSpace($lines[$end - 1])) { $end-- }
    if ($first -eq $end) {
        throw "$Path の $Version の項目の本文が空。 変更点を書く"
    }

    $body = -join $lines[$first..($end - 1)]
    # ファイルの最後の行に改行がないときだけ、ファイルの改行に合わせて足す
    if (-not $body.EndsWith("`n", [System.StringComparison]::Ordinal)) {
        $body += if ($text.Contains("`r`n")) { "`r`n" } else { "`n" }
    }
    return $body
}

try {
    $bytes = [System.Text.UTF8Encoding]::new($false).GetBytes((Get-Entry))
} catch {
    # 日本語の理由が化けないよう、書く間だけ UTF-8 にする
    $previousEncoding = [Console]::OutputEncoding
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    [Console]::Error.WriteLine($_.Exception.Message)
    [Console]::OutputEncoding = $previousEncoding
    exit 1
}
# Write-Output はコンソールの文字コードと改行で書き直すので、バイト列を直接書く
$standardOutput = [Console]::OpenStandardOutput()
$standardOutput.Write($bytes, 0, $bytes.Length)
$standardOutput.Flush()
exit 0
