#Requires -Version 7
# 実行ファイルと、配布物に入れる DLL の部品の許諾文を集めて、THIRD-PARTY-NOTICES.txt を作る。
# PowerShell 7 で `pwsh scripts/update-license-notices.ps1` として実行する。
#
# 読むのは Cargo.lock (cargo を通して)、rust-toolchain.toml、cargo が取得したクレートのソース、
# licenses/ の手で置いた文、packaging/separator-dlls.json、LICENSE.md、deny.toml だけ。
# 失敗は対象の名前とすることをまとめて出し、終了コード 1 で終わる。 失敗があるときは文書を書かない。
param(
    # 文書を書かずに、作り直した結果と置いてある文書を比べる。 改行の種類の違いは無視する
    [switch]$Check,
    # LICENSE.md・deny.toml・rust-toolchain.toml・licenses/・packaging/・THIRD-PARTY-NOTICES.txt のあるフォルダ
    [string]$Root = (Split-Path -Parent $PSScriptRoot),
    # 確かめるためのもの。 [{ name, version, license, directory }] の JSON を読み、cargo を呼ばない
    [string]$PackagesFile
)

$ErrorActionPreference = 'Stop'

$Root = (Resolve-Path -LiteralPath $Root).ProviderPath
$noticesName = 'THIRD-PARTY-NOTICES.txt'
$updateCommand = 'pwsh scripts/update-license-notices.ps1'
$standardLibraryName = 'Rust の標準ライブラリ'
$standardLibraryLicense = 'MIT OR Apache-2.0'
$runtimeName = 'Microsoft の C ランタイム'

# egui の既定のフォント。 許諾文は epaint_default_fonts の fonts/ にある
$fontCrate = 'epaint_default_fonts'
$fonts = @(
    @{ Name = 'Hack'; License = 'MIT AND Bitstream-Vera'; FontFile = 'Hack-Regular.ttf'; TextFile = 'Hack-Regular.txt' }
    @{ Name = 'Noto Emoji'; License = 'OFL-1.1'; FontFile = 'NotoEmoji-Regular.ttf'; TextFile = 'OFL.txt' }
    @{ Name = 'Ubuntu Light'; License = 'Ubuntu-font-1.0'; FontFile = 'Ubuntu-Light.ttf'; TextFile = 'UFL.txt' }
    @{ Name = 'emoji-icon-font'; License = 'MIT'; FontFile = 'emoji-icon-font.ttf'; TextFile = 'emoji-icon-font-mit-license.txt' }
    @{ Name = 'egui-icons'; License = 'MIT'; FontFile = 'egui-icons.ttf'; TextFile = 'egui-icons.txt' }
)
# epaint_default_fonts の式のうち、フォントの行の文で満たすもの
$fontLicenses = @('OFL-1.1', 'Ubuntu-font-1.0')
# 中身を確かめる語句を持つ識別子 (Get-ContentLicense が見分けるもの)
$phraseLicenses = @('MIT', 'Apache-2.0', 'BSD-1-Clause', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'Unicode-3.0', 'MPL-2.0', 'W3C-20150513', 'SunPro', 'NCSA', 'BSL-1.0')
# licenses/ の見出しの `種類:` の値。 この印のある文は、ソースの文に加えて載せる
$additionalKind = '追加の表示'
# 配布物に入れる DLL の部品の文。 `含むもの:` の DLL が、packaging/separator-dlls.json の名前と版に合うことを確かめる
$dllKind = 'DLL'
$dllListName = 'packaging/separator-dlls.json'
# 大文字と小文字を区別して調べる識別子の、正式な書き方
$canonicalIdentifiers = $phraseLicenses + $fontLicenses + @('MIT-0', '0BSD', 'CC0-1.0', 'Unlicense', 'GPL-2.0-only', 'GPL-3.0-only', 'LLVM-exception')

$failures = [System.Collections.Generic.List[string]]::new()

function Add-Failure([string]$Message) {
    if (-not $failures.Contains($Message)) {
        $failures.Add($Message)
    }
}

# UTF-8 として読み、BOM を落として改行を LF にそろえる。 読めなければ失敗を記録して $null
function Read-Utf8Text([string]$Path, [string]$Label) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $offset = 0
    if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
        $offset = 3
    }
    try {
        $text = [System.Text.UTF8Encoding]::new($false, $true).GetString($bytes, $offset, $bytes.Length - $offset)
    } catch {
        Add-Failure "$Label が UTF-8 でない。 文字コードを確かめて、扱い方を決める"
        return $null
    }
    return $text.Replace("`r`n", "`n").Replace("`r", "`n")
}

function Get-SortedFileNames([string]$Directory, [string]$Pattern) {
    $names = [string[]]@(Get-ChildItem -LiteralPath $Directory -File -Force | Where-Object { $_.Name -match $Pattern } | ForEach-Object Name)
    [array]::Sort($names, [System.StringComparer]::Ordinal)
    return , $names
}

function Invoke-Cargo([string[]]$Arguments) {
    # cargo は UTF-8 で出力するため、コンソールの文字コードが 932 などでも非 ASCII が化けないよう、実行の間だけ UTF-8 にする
    $previousEncoding = [Console]::OutputEncoding
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    try {
        $output = cargo @Arguments
        $exitCode = $LASTEXITCODE
    } finally {
        [Console]::OutputEncoding = $previousEncoding
    }
    if ($exitCode -ne 0) {
        throw "cargo $($Arguments[0]) が失敗した (exit $exitCode)"
    }
    return , @($output)
}

# 2 つの実行ファイル (utattemix.exe と vox-separator.exe) に入る外部クレート。 name・version・license・directory を持つ
function Get-RuntimePackages {
    if ($PackagesFile) {
        return , @(Get-Content -LiteralPath $PackagesFile -Raw -Encoding utf8 | ConvertFrom-Json)
    }
    $manifest = Join-Path $Root 'Cargo.toml'
    $target = 'x86_64-pc-windows-msvc'
    # 載せるクレートは cargo tree で決める。 cargo metadata の依存のグラフは、機能の指定をワークスペース全体でまとめる
    $tree = Invoke-Cargo @('tree', '--locked', '--manifest-path', $manifest, '-p', 'vox-app', '-p', 'vox-separator', '-e', 'normal,no-proc-macro', '--target', $target, '--prefix', 'none', '-f', '{p}')
    $json = Invoke-Cargo @('metadata', '--locked', '--manifest-path', $manifest, '--format-version', '1', '--filter-platform', $target)
    $metadata = ($json -join "`n") | ConvertFrom-Json
    $byKey = [System.Collections.Generic.Dictionary[string, object]]::new([System.StringComparer]::Ordinal)
    foreach ($package in $metadata.packages) {
        $byKey["$($package.name) $($package.version)"] = $package
    }
    $packages = [System.Collections.Generic.List[object]]::new()
    $seen = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    foreach ($line in $tree) {
        if ([string]::IsNullOrWhiteSpace($line)) {
            continue
        }
        if ($line -notmatch '^(\S+) v(\S+)') {
            Add-Failure "cargo tree の読めない行がある: $line。 出力を確かめて、scripts/update-license-notices.ps1 の読み方を直す"
            continue
        }
        $key = "$($Matches[1]) $($Matches[2])"
        if (-not $seen.Add($key)) {
            continue
        }
        if (-not $byKey.ContainsKey($key)) {
            throw "cargo tree の $key が cargo metadata にない"
        }
        $package = $byKey[$key]
        # source がないのはワークスペースのクレート
        if ($null -eq $package.source) {
            continue
        }
        $packages.Add([pscustomobject]@{
                name      = [string]$package.name
                version   = [string]$package.version
                license   = [string]$package.license
                directory = Split-Path -Parent $package.manifest_path
            })
    }
    return , $packages.ToArray()
}

# クレートの名前 (序数比較)、版の順
function Compare-Package($Left, $Right) {
    $order = [string]::CompareOrdinal($Left.name, $Right.name)
    if ($order -ne 0) {
        return $order
    }
    $leftVersion = $null
    $rightVersion = $null
    if ([semver]::TryParse($Left.version, [ref]$leftVersion) -and [semver]::TryParse($Right.version, [ref]$rightVersion)) {
        $order = $leftVersion.CompareTo($rightVersion)
        if ($order -ne 0) {
            return $order
        }
    }
    return [string]::CompareOrdinal($Left.version, $Right.version)
}

# deny.toml の許すライセンス。 全体の allow と、クレートごとの例外
function Read-DenyAllowList {
    $global = [System.Collections.Generic.List[string]]::new()
    $exceptions = [System.Collections.Generic.Dictionary[string, object]]::new([System.StringComparer]::Ordinal)
    $sections = [System.Collections.Generic.List[object]]::new()
    $current = $null
    foreach ($line in (Get-Content -LiteralPath (Join-Path $Root 'deny.toml') -Encoding utf8)) {
        # 文字列の外の # から後は、コメント
        $code = $line -replace '^((?:[^"#]|"[^"]*")*)#.*$', '$1'
        if ($code -match '^\s*(\[\[?[A-Za-z0-9_.\-]+\]\]?)\s*$') {
            $current = @{ Header = $Matches[1]; Body = [System.Text.StringBuilder]::new() }
            $sections.Add($current)
        } elseif ($null -ne $current) {
            [void]$current.Body.Append($code).Append("`n")
        }
    }
    foreach ($section in $sections) {
        $body = $section.Body.ToString()
        $allowed = @()
        if ($body -match '(?sm)^\s*allow\s*=\s*\[(.*?)\]') {
            $allowed = @([regex]::Matches($Matches[1], '"([^"]*)"') | ForEach-Object { $_.Groups[1].Value })
        }
        if ($section.Header -ceq '[licenses]') {
            $global.AddRange([string[]]$allowed)
        } elseif ($section.Header -ceq '[[licenses.exceptions]]' -and $body -match '(?m)^\s*(?:crate|name)\s*=\s*"([^"@]+)') {
            $exceptions[$Matches[1]] = [string[]]$allowed
        }
    }
    return @{ Global = $global; Exceptions = $exceptions }
}

# ライセンスの式を木にする。 OR・AND・WITH・括弧と、古い書き方の / (OR と同じ) を読む。 読めなければ $null
function Read-Expression([string]$Expression) {
    $script:tokens = @([regex]::Matches($Expression, '\(|\)|/|[^\s()/]+') | ForEach-Object Value)
    $script:position = 0
    $node = Read-OrExpression
    if ($script:position -ne $script:tokens.Count) {
        return $null
    }
    return $node
}

function Test-Token([string[]]$Values) {
    return $script:position -lt $script:tokens.Count -and $Values -ccontains $script:tokens[$script:position]
}

function Read-OrExpression {
    $items = [System.Collections.Generic.List[object]]::new()
    while ($true) {
        $node = Read-AndExpression
        if ($null -eq $node) {
            return $null
        }
        # 括弧の中の OR は、外の OR の選択肢にする
        if ($node.Operator -ceq 'OR') {
            $items.AddRange([object[]]$node.Items)
        } else {
            $items.Add($node)
        }
        if (-not (Test-Token @('OR', '/'))) {
            break
        }
        $script:position++
    }
    if ($items.Count -eq 1) {
        return $items[0]
    }
    return @{ Operator = 'OR'; Items = $items.ToArray() }
}

function Read-AndExpression {
    $items = [System.Collections.Generic.List[object]]::new()
    while ($true) {
        $node = Read-Term
        if ($null -eq $node) {
            return $null
        }
        $items.Add($node)
        if (-not (Test-Token @('AND'))) {
            break
        }
        $script:position++
    }
    if ($items.Count -eq 1) {
        return $items[0]
    }
    return @{ Operator = 'AND'; Items = $items.ToArray() }
}

function Read-Identifier {
    if ($script:position -ge $script:tokens.Count) {
        return $null
    }
    $token = $script:tokens[$script:position]
    if ($token -cnotmatch '^[A-Za-z0-9.+\-]+$' -or @('OR', 'AND', 'WITH') -ccontains $token) {
        return $null
    }
    # 大文字と小文字だけが正式な書き方と違う識別子は、読めない
    if ($canonicalIdentifiers -contains $token -and $canonicalIdentifiers -cnotcontains $token) {
        return $null
    }
    $script:position++
    return $token
}

function Read-Term {
    if (Test-Token @('(')) {
        $script:position++
        $node = Read-OrExpression
        if ($null -eq $node -or -not (Test-Token @(')'))) {
            return $null
        }
        $script:position++
        return $node
    }
    $identifier = Read-Identifier
    if ($null -eq $identifier) {
        return $null
    }
    if (Test-Token @('WITH')) {
        $script:position++
        $exception = Read-Identifier
        if ($null -eq $exception) {
            return $null
        }
        $identifier = "$identifier WITH $exception"
    }
    return @{ Operator = 'ID'; Identifier = $identifier }
}

# 式に出る識別子
function Get-Identifiers($Node) {
    if ($Node.Operator -ceq 'ID') {
        return $Node.Identifier
    }
    foreach ($item in $Node.Items) {
        Get-Identifiers $item
    }
}

# 式を満たすために載せる識別子。 使える識別子 ($Usable) で満たせなければ $null
function Resolve-Expression($Node, [System.Collections.Generic.HashSet[string]]$Usable) {
    if ($Node.Operator -ceq 'ID') {
        if ($Usable.Contains($Node.Identifier)) {
            return , @($Node.Identifier)
        }
        return $null
    }
    if ($Node.Operator -ceq 'OR') {
        # 選べる中に MIT があれば MIT だけにする
        foreach ($item in $Node.Items) {
            if ($item.Operator -ceq 'ID' -and $item.Identifier -ceq 'MIT') {
                return Resolve-Expression $item $Usable
            }
        }
    }
    $selected = [System.Collections.Generic.List[string]]::new()
    foreach ($item in $Node.Items) {
        $identifiers = Resolve-Expression $item $Usable
        if ($null -eq $identifiers) {
            if ($Node.Operator -ceq 'AND') {
                return $null
            }
            continue
        }
        foreach ($identifier in $identifiers) {
            if (-not $selected.Contains($identifier)) {
                $selected.Add($identifier)
            }
        }
    }
    if ($selected.Count -eq 0) {
        return $null
    }
    return , $selected.ToArray()
}

# ファイルの名前に付いたライセンスの印。 印がなければ $null
function Get-NameMark([string]$Name) {
    if ($Name -match '^UNLICENSE') {
        return 'Unlicense'
    }
    $suffix = $Name -replace '^(LICEN[SC]E|COPYING)', '' -replace '\.(txt|md)$', ''
    # MIT-0・0BSD・LLVM の例外を、MIT・BSD・Apache-2.0 より先に調べる
    $patterns = @(
        @('MIT[-_.]?0(?![0-9])', 'MIT-0'),
        @('LLVM', 'Apache-2.0 WITH LLVM-exception'),
        @('APACHE|(?<![A-Z0-9])A2(?![A-Z0-9])', 'Apache-2.0'),
        @('(?<![A-Z0-9])0BSD', '0BSD'),
        @('CC0', 'CC0-1.0'),
        @('GPL', 'GPL'),
        @('(?<![A-Z])MIT(?![A-Z])', 'MIT'),
        @('BSD', 'BSD'),
        @('ZLIB', 'Zlib'),
        @('UNICODE', 'Unicode-3.0'),
        @('(?<![A-Z])ISC(?![A-Z])', 'ISC'),
        @('MPL', 'MPL-2.0'),
        @('UNLICENSE', 'Unlicense')
    )
    foreach ($pattern in $patterns) {
        if ($suffix -match $pattern[0]) {
            return $pattern[1]
        }
    }
    return $null
}

function Test-NameMark([string]$Mark, [string]$Identifier) {
    # BSD の印は、条項の数を問わない
    if ($Mark -ceq 'BSD') {
        return $Identifier.StartsWith('BSD-', [System.StringComparison]::Ordinal)
    }
    return $Mark -ceq $Identifier
}

# 印のない名前のファイルを、中身の決まった語句で見分ける
function Get-ContentLicense([string]$Text) {
    $flat = ($Text -replace '\s+', ' ').ToLowerInvariant()
    if ($flat.Contains('permission is hereby granted, free of charge, to any person obtaining') -and
        $flat.Contains('shall be included in all copies or substantial portions')) {
        'MIT'
    }
    if ($flat.Contains('apache license') -and $flat.Contains('terms and conditions for use, reproduction, and distribution')) {
        'Apache-2.0'
    }
    if ($flat.Contains('redistribution and use in source and binary forms')) {
        if ($flat.Contains('endorse or promote products')) {
            'BSD-3-Clause'
        } elseif ($flat.Contains('redistributions in binary form')) {
            'BSD-2-Clause'
        } else {
            'BSD-1-Clause'
        }
    }
    if ($flat -match 'permission to use, copy, modify, and(/or)? distribute this software' -and
        $flat.Contains('above copyright notice and this permission notice appear')) {
        'ISC'
    }
    if ($flat.Contains('this software is provided') -and $flat.Contains('altered source versions must be plainly marked')) {
        'Zlib'
    }
    if ($flat.Contains('unicode license v3')) {
        'Unicode-3.0'
    }
    if ($flat.Contains('mozilla public license version 2.0') -and $flat.Contains('1. definitions')) {
        'MPL-2.0'
    }
    if ($flat.Contains('by obtaining and/or copying this work') -and
        $flat.Contains('permission to copy, modify, and distribute this work, with or without modification')) {
        'W3C-20150513'
    }
    if ($flat.Contains('permission to use, copy, modify, and distribute this software is freely granted, provided that this notice is preserved')) {
        'SunPro'
    }
    if ($flat.Contains('university of illinois/ncsa open source license') -and $flat.Contains('redistributions in binary form')) {
        'NCSA'
    }
    if ($flat.Contains('boost software license - version 1.0') -and
        $flat.Contains('permission is hereby granted, free of charge, to any person or organization')) {
        'BSL-1.0'
    }
}

# 文が識別子の許諾文でないときの理由と、すること。 許諾文なら $null
function Get-TextProblem([string]$Text, [string]$License, [string]$Remedy) {
    if ($phraseLicenses -cnotcontains $License) {
        return "$License の中身を確かめる語句がない。 scripts/update-license-notices.ps1 の Get-ContentLicense に語句を足す"
    }
    if (@(Get-ContentLicense $Text) -cnotcontains $License) {
        return "$License の許諾文でない。 $Remedy"
    }
    return $null
}

# クレートのファイルに、識別子の許諾文が 1 つでもあるか
function Test-SourceText($Package, [string[]]$Names, [string]$License) {
    foreach ($name in $Names) {
        $text = Read-Utf8Text (Join-Path $Package.directory $name) "$($Package.name) $($Package.version) の $name"
        if ($null -ne $text -and $null -eq (Get-TextProblem $text $License '')) {
            return $true
        }
    }
    return $false
}

# licenses/ の 1 つのファイル。 `---` の行より前が見出し、後が文。 `注記:` の見出しだけは、何行でも書ける
function Read-PlacedText([string]$Path, [string[]]$RequiredKeys) {
    $label = "licenses/$([System.IO.Path]::GetFileName($Path))"
    $content = Read-Utf8Text $Path $label
    if ($null -eq $content) {
        return $null
    }
    $lines = $content.Split("`n")
    $separator = [array]::IndexOf($lines, '---')
    $headers = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)
    $notes = [System.Collections.Generic.List[string]]::new()
    for ($index = 0; $index -lt $separator; $index++) {
        if ($lines[$index] -match '^([^:]+):\s*(.*?)\s*$') {
            $headers[$Matches[1]] = $Matches[2]
            if ($Matches[1] -ceq '注記') {
                $notes.Add($Matches[2])
            }
        }
    }
    $missing = @($RequiredKeys | Where-Object { -not $headers.ContainsKey($_) -or -not $headers[$_] })
    $body = ''
    if ($separator -ge 0 -and $separator + 1 -lt $lines.Count) {
        $body = ($lines[($separator + 1)..($lines.Count - 1)] -join "`n").TrimEnd("`n")
    }
    if ($separator -lt 0 -or $missing.Count -gt 0 -or $body.Length -eq 0) {
        Add-Failure "$label の形式が違う。 見出し ($($RequiredKeys -join '、'))、`---` の行、文の順に書く"
        return $null
    }
    return @{ Label = $label; Headers = $headers; Body = $body; Notes = $notes.ToArray() }
}

# 許諾文を載せる。 同じ文は 1 つにまとめ、最初に使うものの順に並べる
function Add-NoticeText([string]$Text, [string]$User, [string]$Note) {
    if (-not $noticeTexts.ContainsKey($Text)) {
        $entry = @{
            Text  = $Text
            Users = [System.Collections.Generic.List[string]]::new()
            Notes = [System.Collections.Generic.List[string]]::new()
        }
        $noticeTexts[$Text] = $entry
        $noticeOrder.Add($entry)
    }
    $entry = $noticeTexts[$Text]
    if (-not $entry.Users.Contains($User)) {
        $entry.Users.Add($User)
    }
    if ($Note -and -not $entry.Notes.Contains($Note)) {
        $entry.Notes.Add($Note)
    }
}

# 文の下に添える行
function Get-Note($Package, [string]$License) {
    if ($License -ceq 'MPL-2.0') {
        return "$($Package.name) $($Package.version) のソース: https://crates.io/crates/$($Package.name)/$($Package.version)"
    }
    if ($Package.name -ceq 'blake3' -and $License -ceq 'Apache-2.0') {
        return 'blake3 は、選べるライセンスのうち Apache-2.0 を選んだ。'
    }
    return ''
}

# 使える識別子のうち、deny.toml が許すもの
function Get-UsableSet([string[]]$Identifiers, [System.Collections.Generic.HashSet[string]]$Allowed) {
    $set = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    $set.UnionWith($Identifiers)
    $set.IntersectWith($Allowed)
    return , $set
}

# 1 つのクレートの式を満たす文を選んで載せる
function Add-PackageNotices($Package) {
    $key = "$($Package.name) $($Package.version)"
    $expression = Read-Expression $Package.license
    if ($null -eq $expression) {
        Add-Failure "$($key): ライセンスの式を読めない (式「$($Package.license)」)。 クレートの Cargo.toml を確かめて、扱い方を決める"
        return
    }

    $allowed = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    $allowed.UnionWith([string[]]$allowList.Global)
    if ($allowList.Exceptions.ContainsKey($Package.name)) {
        $allowed.UnionWith([string[]]$allowList.Exceptions[$Package.name])
    }
    if ($null -eq (Resolve-Expression $expression $allowed)) {
        Add-Failure "$($key): 式「$($Package.license)」を、deny.toml が許すライセンスで満たせない。 依存に使えるかを確かめる"
        return
    }

    # クレートの直下のファイルから、識別子ごとの文を探す
    $names = Get-SortedFileNames $Package.directory '^(LICEN[SC]E|COPYING|UNLICENSE)(?!.*THIRD-PARTY)'
    $unmarked = @($names | Where-Object { $null -eq (Get-NameMark $_) } | ForEach-Object {
            $text = Read-Utf8Text (Join-Path $Package.directory $_) "$key の $_"
            if ($null -ne $text) {
                @{ Name = $_; Licenses = @(Get-ContentLicense $text) }
            }
        })
    $sourceFiles = [System.Collections.Generic.Dictionary[string, string[]]]::new([System.StringComparer]::Ordinal)
    foreach ($identifier in (Get-Identifiers $expression)) {
        $found = @($names | Where-Object {
                $mark = Get-NameMark $_
                $null -ne $mark -and (Test-NameMark $mark $identifier)
            })
        # 名前で決まるファイルがないときだけ、中身で見分けたファイルを使う
        if ($found.Count -eq 0) {
            $found = @($unmarked | Where-Object { $_.Licenses -ccontains $identifier } | ForEach-Object { $_.Name })
        }
        if ($found.Count -gt 0) {
            $sourceFiles[$identifier] = [string[]]$found
        }
    }

    # 追加の表示の文は、式を満たす文の代わりにも、使われない文にもしないで、最後に載せる
    $additional = @($placedTexts | Where-Object { $_.Additional -and $_.Targets -ccontains $key })
    $placed = @($placedTexts | Where-Object { -not $_.Additional -and $_.Targets -ccontains $key })
    $fontProvided = [string[]]@(if ($Package.name -ceq $fontCrate) { $fontLicenses })

    # ファイルの名前だけで選ぶと載ることになるライセンス。 そのファイルが許諾文でなければ、置いた文で代える
    $selectedByName = Resolve-Expression $expression (Get-UsableSet (@($sourceFiles.Keys) + $fontProvided) $allowed)
    $replaced = $false
    foreach ($item in $placed) {
        $identifier = $item.License
        if (-not $sourceFiles.ContainsKey($identifier) -or ($null -ne $selectedByName -and $selectedByName -cnotcontains $identifier)) {
            continue
        }
        if (-not (Test-SourceText $Package $sourceFiles[$identifier] $identifier)) {
            [void]$sourceFiles.Remove($identifier)
            $replaced = $true
        }
    }

    $usable = Get-UsableSet (@($sourceFiles.Keys) + $fontProvided) $allowed
    $selected = Resolve-Expression $expression $usable
    $unused = @()
    if ($null -ne $selected -and -not $replaced) {
        $unused = $placed
        $placed = @()
    } else {
        # ソースに文のあるライセンスには、置いた文を重ねない
        $unused = @($placed | Where-Object {
                $fontProvided -ccontains $_.License -or
                ($sourceFiles.ContainsKey($_.License) -and (Test-SourceText $Package $sourceFiles[$_.License] $_.License))
            })
        $placed = @($placed | Where-Object { $unused -notcontains $_ })
        foreach ($item in $placed) {
            if ($allowed.Contains($item.License)) {
                [void]$usable.Add($item.License)
            }
        }
        $selected = Resolve-Expression $expression $usable
    }
    foreach ($item in $unused) {
        Add-Failure "$($item.Label): $key はソースに文があるので、この文は使われない。 ファイルを消すか、対象を直す"
    }
    if ($null -eq $selected) {
        Add-Failure "$($key): 式「$($Package.license)」を満たす許諾文がない。 この版の上流のリポジトリで文を確かめて、licenses/ に置く"
        return
    }

    $usesApache = $false
    foreach ($identifier in $selected) {
        if (-not $sourceFiles.ContainsKey($identifier)) {
            continue
        }
        foreach ($name in $sourceFiles[$identifier]) {
            $text = Read-Utf8Text (Join-Path $Package.directory $name) "$key の $name"
            if ($null -ne $text) {
                # 名前に印があっても、中身が許諾文でなければ載せない
                $problem = Get-TextProblem $text $identifier '中身を確かめ、この版の上流の文を licenses/ に置く'
                if ($problem) {
                    Add-Failure "$key の $($name): $problem"
                    continue
                }
                Add-NoticeText $text.TrimEnd("`n") $key (Get-Note $Package $identifier)
                $usesApache = $usesApache -or $identifier.StartsWith('Apache-2.0', [System.StringComparison]::Ordinal)
            }
        }
    }
    # このクレートに置いた文は、式の選び方で要らないものも載せる
    foreach ($item in @($placed) + @($additional)) {
        Add-NoticeText $item.Body $key (Get-Note $Package $item.License)
        $usesApache = $usesApache -or $item.License.StartsWith('Apache-2.0', [System.StringComparison]::Ordinal)
    }
    if ($usesApache) {
        foreach ($name in (Get-SortedFileNames $Package.directory '^NOTICE')) {
            $text = Read-Utf8Text (Join-Path $Package.directory $name) "$key の $name"
            if ($null -ne $text) {
                Add-NoticeText $text.TrimEnd("`n") $key ''
            }
        }
    }
}

$packageList = [System.Collections.Generic.List[object]]::new()
$packageList.AddRange([object[]](Get-RuntimePackages))
$packageList.Sort([System.Comparison[object]] { param($left, $right) Compare-Package $left $right })
$allowList = Read-DenyAllowList

# 配布物に入れる DLL。 ファイルがなければ、DLL は配らない
$dlls = @()
$dllListPath = Join-Path $Root $dllListName
if (Test-Path -LiteralPath $dllListPath -PathType Leaf) {
    $dlls = @(Get-Content -LiteralPath $dllListPath -Raw -Encoding utf8 | ConvertFrom-Json)
}

# licenses/ のクレートと DLL の部品の文。 標準ライブラリと Microsoft の条件の文は、別に扱う
$licensesDirectory = Join-Path $Root 'licenses'
$standardLibraryFile = 'rust-std.txt'
$runtimeFile = 'ms-c-runtime.txt'
$dllRuntimeFile = 'ms-separator-dlls.txt'
$placedTexts = [System.Collections.Generic.List[object]]::new()
$dllTexts = [System.Collections.Generic.List[object]]::new()
if (Test-Path -LiteralPath $licensesDirectory -PathType Container) {
    foreach ($directory in (Get-ChildItem -LiteralPath $licensesDirectory -Directory -Force)) {
        Add-Failure "licenses/$($directory.Name): licenses/ の下のフォルダは読まない。 文を licenses/ の直下に置く"
    }
    foreach ($name in (Get-SortedFileNames $licensesDirectory '.')) {
        if ($name -eq $standardLibraryFile -or $name -eq $runtimeFile -or $name -eq $dllRuntimeFile) {
            continue
        }
        $item = Read-PlacedText (Join-Path $licensesDirectory $name) @('対象', 'ライセンス', '確かめた場所')
        if ($null -ne $item) {
            if ($item.Headers.ContainsKey('種類') -and $item.Headers['種類'] -ceq $dllKind) {
                if (-not $item.Headers.ContainsKey('含むもの') -or $item.Headers['含むもの'] -notmatch '^(\S+) (\S+)$') {
                    Add-Failure "$($item.Label) の形式が違う。 見出しに「含むもの: <DLL の名前> <DLL の版>」を書く"
                    continue
                }
                $item.DllName = $Matches[1]
                $item.DllVersion = $Matches[2]
                $item.Target = $item.Headers['対象']
                $item.License = $item.Headers['ライセンス']
                # AND でつないだライセンスは、どれも文にあることを確かめる
                foreach ($identifier in ($item.License -split ' AND ')) {
                    $problem = Get-TextProblem $item.Body $identifier '見出しのライセンスと文を確かめて直す'
                    if ($problem) {
                        Add-Failure "$($item.Label) ($($item.Target)): $problem"
                    }
                }
                $dllTexts.Add($item)
                continue
            }
            $item.License = $item.Headers['ライセンス']
            $item.Targets = @($item.Headers['対象'].Split(',') | ForEach-Object { $_.Trim() })
            $item.Additional = $false
            if ($item.Headers.ContainsKey('種類')) {
                if ($item.Headers['種類'] -ceq $additionalKind) {
                    $item.Additional = $true
                } else {
                    Add-Failure "$($item.Label): 知らない種類「$($item.Headers['種類'])」。 見出しを「種類: $additionalKind」か「種類: $dllKind」にするか、行を消す"
                }
            }
            $problem = Get-TextProblem $item.Body $item.License '見出しのライセンスと文を確かめて直す'
            if ($problem) {
                Add-Failure "$($item.Label) ($($item.Targets -join '、')): $problem"
            }
            $placedTexts.Add($item)
        }
    }
}

$noticeTexts = [System.Collections.Generic.Dictionary[string, object]]::new([System.StringComparer]::Ordinal)
$noticeOrder = [System.Collections.Generic.List[object]]::new()
$rows = [System.Collections.Generic.List[string]]::new()

foreach ($package in $packageList) {
    $rows.Add("$($package.name) $($package.version) | $($package.license)")
    Add-PackageNotices $package
}

# 置いた文の対象が、使っているクレートと版に合っているか
foreach ($item in $placedTexts) {
    foreach ($target in $item.Targets) {
        $name, $version = $target -split ' ', 2
        $versions = @($packageList | Where-Object { $_.name -ceq $name } | ForEach-Object version)
        if ($versions.Count -eq 0) {
            Add-Failure "$($item.Label): $target は一覧にないので、この文は使われない。 ファイルを消すか、対象を直す"
        } elseif ($versions -cnotcontains $version) {
            Add-Failure "$($item.Label): $name の対象の版は $version だが、使っている版は $($versions -join '、')。 その版の文を上流で確かめて、licenses/ を直す"
        }
    }
}

foreach ($package in @($packageList | Where-Object { $_.name -ceq $fontCrate })) {
    $fontDirectory = Join-Path $package.directory 'fonts'
    if (Test-Path -LiteralPath $fontDirectory -PathType Container) {
        $knownFiles = @($fonts | ForEach-Object { $_.FontFile })
        foreach ($name in (Get-SortedFileNames $fontDirectory '\.ttf$')) {
            if ($knownFiles -cnotcontains $name) {
                Add-Failure "$($fontCrate): fonts/$name がフォントの表にない。 許諾文を確かめて、scripts/update-license-notices.ps1 の表に加える"
            }
        }
    }
    foreach ($font in $fonts) {
        $user = "$($font.Name) $($package.version)"
        $rows.Add("$user | $($font.License)")
        $path = Join-Path $fontDirectory $font.TextFile
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            Add-Failure "$($font.Name): $fontCrate の fonts/$($font.TextFile) がない。 この版の文の場所を確かめて、scripts/update-license-notices.ps1 の表を直す"
            continue
        }
        $text = Read-Utf8Text $path "$($font.Name) の $($font.TextFile)"
        if ($null -ne $text) {
            # フォントの文は中身を照合しないので、空だけは確かめる
            if ([string]::IsNullOrWhiteSpace($text)) {
                Add-Failure "$($font.Name): $fontCrate の fonts/$($font.TextFile) が空。 この版の文の場所を確かめて、scripts/update-license-notices.ps1 の表を直す"
                continue
            }
            Add-NoticeText $text.TrimEnd("`n") $user ''
        }
    }
}

# 配布物に入れる DLL の部品。 版は JSON と照らし、JSON の DLL の順に並べる
foreach ($item in $dllTexts) {
    $dll = @($dlls | Where-Object { $_.name -ceq $item.DllName })
    if ($dll.Count -eq 0) {
        Add-Failure "$($item.Label): $($item.DllName) は $dllListName にないので、この文は使われない。 ファイルを消すか、含むものを直す"
    } elseif ($dll[0].version -cne $item.DllVersion) {
        Add-Failure "$($item.Label): $($item.DllName) の版は $($item.DllVersion) だが、$dllListName の版は $($dll[0].version)。 その版の部品と文を上流で確かめて、licenses/ を直す"
    }
}
foreach ($dll in $dlls) {
    $parts = @($dllTexts | Where-Object { $_.DllName -ceq $dll.name })
    if ($parts.Count -eq 0) {
        Add-Failure "$($dll.name) $($dll.version) の許諾文がない。 DLL に入る部品を確かめて、licenses/ に「種類: $dllKind」の文を置く"
    }
    foreach ($part in $parts) {
        $rows.Add("$($part.Target) ($($dll.name)) | $($part.License)")
        foreach ($note in $(if ($part.Notes.Count -gt 0) { $part.Notes } else { '' })) {
            Add-NoticeText $part.Body $part.Target $note
        }
    }
}

# 標準ライブラリ
$toolchain = Get-Content -LiteralPath (Join-Path $Root 'rust-toolchain.toml') -Raw -Encoding utf8
if ($toolchain -notmatch '(?m)^\s*channel\s*=\s*"([^"]+)"') {
    throw 'rust-toolchain.toml に channel の版がない'
}
$toolchainVersion = $Matches[1]
$standardLibraryUser = "$standardLibraryName $toolchainVersion"
$rows.Add("$standardLibraryUser | $standardLibraryLicense")
$path = Join-Path $licensesDirectory $standardLibraryFile
if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
    Add-Failure "$($standardLibraryName): licenses/$standardLibraryFile がない。 $toolchainVersion の配布物で文を確かめて置く"
} else {
    $item = Read-PlacedText $path @('対象', '確かめた場所')
    if ($null -ne $item) {
        if ($item.Headers['対象'] -cne $standardLibraryUser) {
            $placedVersion = $item.Headers['対象'].Replace("$standardLibraryName ", '')
            Add-Failure "$($standardLibraryName): licenses/$standardLibraryFile の対象の版は $placedVersion だが、rust-toolchain.toml の版は $toolchainVersion。 $toolchainVersion の配布物で文を確かめて直す"
        }
        Add-NoticeText $item.Body $standardLibraryUser ''
    }
}

# C ランタイムの文。 版は照合しない
$runtimeText = ''
$path = Join-Path $licensesDirectory $runtimeFile
if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
    Add-Failure "$($runtimeName): licenses/$runtimeFile がない。 仕様の文を置く"
} else {
    $item = Read-PlacedText $path @('対象', '確かめた場所', '確かめた日')
    if ($null -ne $item) {
        $runtimeText = $item.Body
    }
}

# DLL の中の Microsoft の部分の文。 DLL を配るときに、C ランタイムの文の後に続ける
if ($dlls.Count -gt 0) {
    $path = Join-Path $licensesDirectory $dllRuntimeFile
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        Add-Failure "$($runtimeName): licenses/$dllRuntimeFile がない。 DLL に当たる Microsoft の条件の文を置く"
    } else {
        $item = Read-PlacedText $path @('対象', '確かめた場所', '確かめた日')
        if ($null -ne $item) {
            $runtimeText = "$runtimeText`n`n$($item.Body)"
        }
    }
}

$appLicense = Read-Utf8Text (Join-Path $Root 'LICENSE.md') 'LICENSE.md'

if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Output $_ }
    Write-Output "失敗が $($failures.Count) 件ある (調べたクレートは $($packageList.Count) 個)。 $noticesName は作っていない"
    exit 1
}

$sectionLine = '=' * 80
$textLine = '-' * 80
$blocks = foreach ($entry in $noticeOrder) {
    (@($textLine, "対象: $($entry.Users -join ', ')") + $entry.Notes + @('', $entry.Text)) -join "`n"
}
$sections = @(
    "Utattemix は MIT ライセンスのソフトウェアです。`n`n$($appLicense.TrimEnd("`n"))"
    $runtimeText
    "Utattemix は、次のソフトウェアとフォントを使っています。`n`n$($rows -join "`n")"
    $blocks -join "`n`n"
)
$document = ($sections -join "`n`n$sectionLine`n`n") + "`n"

$noticesPath = Join-Path $Root $noticesName
if ($Check) {
    if (-not (Test-Path -LiteralPath $noticesPath -PathType Leaf)) {
        Write-Output "$noticesName がない。 $updateCommand を流して作る"
        exit 1
    }
    $existing = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($noticesPath)).Replace("`r`n", "`n")
    if (-not [string]::Equals($existing, $document, [System.StringComparison]::Ordinal)) {
        Write-Output "$noticesName が古い。 $updateCommand を流して作り直す"
        exit 1
    }
    Write-Output "$noticesName は最新 (クレート $($packageList.Count) 個)"
    exit 0
}

[System.IO.File]::WriteAllText($noticesPath, $document, [System.Text.UTF8Encoding]::new($false))
Write-Output "$noticesName を作った (クレート $($packageList.Count) 個)"
exit 0
