#Requires -Version 7
# scripts/update-license-notices.ps1 を、作り物のクレートで確かめる。
# PowerShell 7 で実行する。 cargo は呼ばず、ネットも使わない。
#
# 出力: 1 件ごとに `S1 ok` か `S1 NG: 理由`。 1 つでも NG なら終了コード 1。

$ErrorActionPreference = 'Stop'

$targetScript = Join-Path $PSScriptRoot 'update-license-notices.ps1'
# 自分で作るフォルダ。 最後に消すのはこのフォルダだけ
$workDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('utattemix-license-notices-test-' + [guid]::NewGuid().ToString('N'))
$utf8 = [System.Text.UTF8Encoding]::new($false)
$script:failureCount = 0

function Set-TextFile([string]$Path, $Content) {
    [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($Path))
    if ($Content -is [byte[]]) {
        [System.IO.File]::WriteAllBytes($Path, $Content)
    } else {
        [System.IO.File]::WriteAllText($Path, [string]$Content, $utf8)
    }
}

# 作り物の -Root。 LICENSE.md・deny.toml・rust-toolchain.toml と、標準ライブラリと C ランタイムの文を持つ
function New-Fixture([string]$Name) {
    $root = Join-Path $workDirectory "$Name/root"
    Set-TextFile (Join-Path $root 'LICENSE.md') "MIT License`n`nCopyright (c) 2026 App Author`n"
    $deny = @(
        '[graph]'
        'targets = ["x86_64-pc-windows-msvc"]'
        ''
        '[licenses]'
        '# コメントの中の "GPL-3.0-only" は許さない'
        'allow = ['
        '    "MIT",'
        '    "Apache-2.0",'
        '    "BSD-3-Clause",'
        '    "Unicode-3.0",'
        ']'
        ''
        '[[licenses.exceptions]]'
        'crate = "epaint_default_fonts"'
        'allow = ["OFL-1.1", "Ubuntu-font-1.0"]'
        ''
        '[[licenses.exceptions]]'
        'crate = "symphonia-core"'
        'allow = ["MPL-2.0"]'
        ''
        '[[licenses.exceptions]]'
        'crate = "symphonia"'
        'allow = ["MPL-2.0"]'
        ''
        '[[licenses.exceptions]]'
        'crate = "assert_no_alloc"'
        'allow = ["BSD-1-Clause"]'
    )
    Set-TextFile (Join-Path $root 'deny.toml') (($deny -join "`n") + "`n")
    Set-TextFile (Join-Path $root 'rust-toolchain.toml') "[toolchain]`nchannel = `"1.100.1`"`n"
    Set-TextFile (Join-Path $root 'licenses/rust-std.txt') "対象: Rust の標準ライブラリ 1.100.1`n確かめた場所: https://example.invalid/std`n---`n標準ライブラリの文`n"
    Set-TextFile (Join-Path $root 'licenses/ms-c-runtime.txt') "対象: Microsoft の C ランタイム`n確かめた場所: https://example.invalid/ms`n確かめた日: 2026-12-22`n---`nC ランタイムの説明`n"
    return @{
        Root     = $root
        Crates   = Join-Path $workDirectory "$Name/crates"
        Json     = Join-Path $workDirectory "$Name/packages.json"
        Packages = [System.Collections.Generic.List[object]]::new()
    }
}

function Add-Crate($Fixture, [string]$Name, [string]$Version, [string]$License, [hashtable]$Files = @{}) {
    $directory = Join-Path $Fixture.Crates "$Name-$Version"
    [void][System.IO.Directory]::CreateDirectory($directory)
    foreach ($key in $Files.Keys) {
        Set-TextFile (Join-Path $directory $key) $Files[$key]
    }
    $Fixture.Packages.Add([ordered]@{ name = $Name; version = $Version; license = $License; directory = $directory })
}

# licenses/ に置くクレートの文
function Add-LicenseText($Fixture, [string]$FileName, [string]$Targets, [string]$License, [string]$Body) {
    Set-TextFile (Join-Path $Fixture.Root "licenses/$FileName") "対象: $Targets`nライセンス: $License`n確かめた場所: https://example.invalid/$FileName`n---`n$Body`n"
}

function Invoke-Notices($Fixture, [switch]$Check) {
    Set-TextFile $Fixture.Json (ConvertTo-Json -InputObject @($Fixture.Packages) -Depth 4)
    $arguments = @('-NoProfile', '-File', $targetScript, '-Root', $Fixture.Root, '-PackagesFile', $Fixture.Json)
    if ($Check) { $arguments += '-Check' }
    $output = & pwsh @arguments 2>&1
    return @{ Code = $LASTEXITCODE; Output = (@($output) | ForEach-Object { [string]$_ }) -join "`n" }
}

function Get-NoticesPath($Fixture) {
    return Join-Path $Fixture.Root 'THIRD-PARTY-NOTICES.txt'
}

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Assert-Contains([string]$Text, [string]$Part, [string]$Message) {
    Assert-True ($Text.Contains($Part, [System.StringComparison]::Ordinal)) "$Message (含まれない: $Part)"
}

function Assert-NotContains([string]$Text, [string]$Part, [string]$Message) {
    Assert-True (-not $Text.Contains($Part, [System.StringComparison]::Ordinal)) "$Message (含まれる: $Part)"
}

function Get-Count([string]$Text, [string]$Part) {
    return $Text.Split($Part).Count - 1
}

# 成功して文書ができることを確かめ、その中身を返す
function Get-Notices($Fixture) {
    $result = Invoke-Notices $Fixture
    Assert-True ($result.Code -eq 0) "成功するはずが終了コード $($result.Code): $($result.Output)"
    $path = Get-NoticesPath $Fixture
    Assert-True ([System.IO.File]::Exists($path)) '文書ができていない'
    return [System.IO.File]::ReadAllText($path, $utf8)
}

# 失敗して、出力に指定の語がすべて出て、文書を作らないことを確かめる
function Assert-Failure($Fixture, [string[]]$Parts, [switch]$Check) {
    $path = Get-NoticesPath $Fixture
    $existed = [System.IO.File]::Exists($path)
    $before = if ($existed) { [Convert]::ToBase64String([System.IO.File]::ReadAllBytes($path)) } else { '' }
    $result = Invoke-Notices $Fixture -Check:$Check
    Assert-True ($result.Code -eq 1) "終了コード 1 で失敗するはずが $($result.Code): $($result.Output)"
    foreach ($part in $Parts) {
        Assert-Contains $result.Output $part "失敗の出力: $($result.Output)"
    }
    Assert-True ([System.IO.File]::Exists($path) -eq $existed) '失敗したのに文書の有無が変わった'
    if ($existed) {
        Assert-True ([Convert]::ToBase64String([System.IO.File]::ReadAllBytes($path)) -ceq $before) '失敗したのに文書が書き換わった'
    }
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

# 中身で見分けるための決まった語句
$mitPhrases = "Permission is hereby granted, free of charge, to any person obtaining a copy`nof this software.`n`nThe above copyright notice and this permission notice shall be included in all`ncopies or substantial portions of the Software."
$apachePhrases = "Apache License`nVersion 2.0, January 2004`n`nTERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION"
$bsd3Phrases = "Redistribution and use in source and binary forms, with or without modification,`nare permitted.`nRedistributions in binary form must reproduce the above copyright notice.`nNeither the name of the copyright holder may be used to endorse or promote`nproducts derived from this software."

try {
    Invoke-Case 'S1' {
        $f = New-Fixture 's1'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-MIT' = 'text-mit'; 'LICENSE-APACHE' = 'text-apache' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-NotContains $doc 'text-apache' 'Apache の文が載った'
    }

    Invoke-Case 'S2' {
        $f = New-Fixture 's2'
        Add-Crate $f 'alpha' '1.0.0' 'Apache-2.0/MIT' @{ 'license-mit' = 'text-mit'; 'license-apache-2.0' = 'text-apache' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-NotContains $doc 'text-apache' 'Apache の文が載った'
        Assert-Contains $doc 'alpha 1.0.0 | Apache-2.0/MIT' '式の表記が変わった'
    }

    Invoke-Case 'S3' {
        $f = New-Fixture 's3'
        Add-Crate $f 'alpha' '1.0.0' 'BSD-3-Clause OR Apache-2.0' @{ 'LICENSE.md' = "text-bsd`n$bsd3Phrases"; 'LICENSE-APACHE.md' = 'text-apache' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-bsd' 'BSD の文がない'
        Assert-Contains $doc 'text-apache' 'Apache の文がない'
    }

    Invoke-Case 'S4' {
        $f = New-Fixture 's4'
        Add-Crate $f 'alpha' '1.0.0' 'CC0-1.0 OR MIT-0 OR Apache-2.0' @{ 'LICENSE-CC0' = 'text-cc0'; 'LICENSE-MIT0' = 'text-zero'; 'LICENSE-APACHE' = 'text-apache' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-apache' 'Apache の文がない'
        Assert-NotContains $doc 'text-cc0' 'CC0 の文が載った'
        Assert-NotContains $doc 'text-zero' 'MIT-0 の文が載った'
    }

    Invoke-Case 'S5' {
        $f = New-Fixture 's5'
        Add-Crate $f 'alpha' '1.0.0' '(MIT OR Apache-2.0) AND Unicode-3.0' @{ 'LICENSE-MIT' = 'text-mit'; 'LICENSE-APACHE' = 'text-apache'; 'LICENSE-UNICODE' = 'text-unicode' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-Contains $doc 'text-unicode' 'Unicode の文がない'
        Assert-NotContains $doc 'text-apache' 'Apache の文が載った'
    }

    Invoke-Case 'S6' {
        $f = New-Fixture 's6'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{
            'LICENSE-MIT'         = 'text-mit'
            'LICENSE.txt'         = "text-guide`nThis crate is dual-licensed under either of:`n- Apache License, Version 2.0 (see LICENSE-APACHE)`n- MIT license (see LICENSE-MIT)"
            'LICENSE-THIRD-PARTY' = "text-third`n$mitPhrases"
        }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-NotContains $doc 'text-guide' '案内だけの文が載った'
        Assert-NotContains $doc 'text-third' 'THIRD-PARTY の文が載った'

        # 名前で決まるファイルがあれば、中身が合っていても印のないファイルは使わない
        $f = New-Fixture 's6b'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit'; 'LICENSE' = "text-plain`n$mitPhrases" }
        $doc = Get-Notices $f
        Assert-NotContains $doc 'text-plain' '印のないファイルの文が載った'

        # THIRD-PARTY の文は、ほかに文がなくても使わない
        $f = New-Fixture 's6c'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-THIRD-PARTY' = "text-third`n$mitPhrases" }
        Assert-Failure $f @('alpha 1.0.0', 'licenses/')
    }

    Invoke-Case 'S7' {
        $f = New-Fixture 's7'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "Copyright (c) 2020 Author`ntext-year`n" }
        Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "Copyright (c) 2021 Author`ntext-year`n" }
        Add-Crate $f 'delta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "text-same`r`nsecond`r`n" }
        Add-Crate $f 'gamma' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "text-same`nsecond`n" }
        $doc = Get-Notices $f
        Assert-True ((Get-Count $doc 'text-year') -eq 2) '著作権の年が違う文が 2 つ載らない'
        Assert-Contains $doc 'Copyright (c) 2020 Author' '2020 年の表示がない'
        Assert-Contains $doc 'Copyright (c) 2021 Author' '2021 年の表示がない'
        Assert-True ((Get-Count $doc 'text-same') -eq 1) '改行の種類だけが違う文が 1 つにまとまらない'
        Assert-Contains $doc "対象: delta 1.0.0, gamma 1.0.0`n" 'まとめた文の対象に 2 つの名前がない'
    }

    Invoke-Case 'S8' {
        $f = New-Fixture 's8'
        Add-Crate $f 'alpha' '1.0.0' 'Apache-2.0' @{ 'LICENSE-APACHE' = 'text-apache'; 'NOTICE' = 'text-notice-alpha' }
        Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit'; 'NOTICE' = 'text-notice-beta' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-notice-alpha' 'Apache のクレートの NOTICE がない'
        Assert-NotContains $doc 'text-notice-beta' 'MIT のクレートの NOTICE が載った'
    }

    Invoke-Case 'S9' {
        $f = New-Fixture 's9'
        Add-Crate $f 'nolicense' '1.0.0' 'MIT'
        Assert-Failure $f @('nolicense 1.0.0', 'licenses/')
        Add-LicenseText $f 'nolicense-MIT.txt' 'nolicense 1.0.0' 'MIT' 'text-placed'
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-placed' '置いた文がない'
        Assert-NotContains $doc '確かめた場所' '見出しが文書に写った'
    }

    Invoke-Case 'S10' {
        $f = New-Fixture 's10'
        Add-Crate $f 'foo' '1.0.1' 'MIT'
        Add-LicenseText $f 'foo-MIT.txt' 'foo 1.0.0' 'MIT' 'text-placed'
        Assert-Failure $f @('foo-MIT.txt', 'foo の対象の版は 1.0.0', '使っている版は 1.0.1')
    }

    Invoke-Case 'S11' {
        $f = New-Fixture 's11a'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
        Add-LicenseText $f 'ghost-MIT.txt' 'ghost 1.0.0' 'MIT' 'text-ghost'
        Assert-Failure $f @('ghost-MIT.txt', 'ghost 1.0.0')

        $f = New-Fixture 's11b'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
        Add-LicenseText $f 'alpha-MIT.txt' 'alpha 1.0.0' 'MIT' 'text-extra'
        Assert-Failure $f @('alpha-MIT.txt', 'alpha 1.0.0')
    }

    Invoke-Case 'S12' {
        $f = New-Fixture 's12'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'Rust の標準ライブラリ 1.100.1 | MIT OR Apache-2.0' '標準ライブラリの行がない'
        Assert-Contains $doc '標準ライブラリの文' '標準ライブラリの文がない'

        Set-TextFile (Join-Path $f.Root 'rust-toolchain.toml') "[toolchain]`nchannel = `"1.101.0`"`n"
        Assert-Failure $f @('Rust の標準ライブラリ', 'rust-std.txt', '1.100.1', '1.101.0')

        Remove-Item -LiteralPath (Join-Path $f.Root 'licenses/rust-std.txt')
        Assert-Failure $f @('Rust の標準ライブラリ', 'rust-std.txt')
    }

    Invoke-Case 'S13' {
        $f = New-Fixture 's13'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'C ランタイムの説明' 'C ランタイムの文がない'

        Remove-Item -LiteralPath (Join-Path $f.Root 'licenses/ms-c-runtime.txt')
        Assert-Failure $f @('Microsoft の C ランタイム', 'ms-c-runtime.txt')
    }

    Invoke-Case 'S14' {
        $f = New-Fixture 's14'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
        $doc = Get-Notices $f
        $path = Get-NoticesPath $f
        foreach ($content in @($doc, $doc.Replace("`n", "`r`n"))) {
            Set-TextFile $path $content
            $stamp = [datetime]::new(2000, 1, 1, 0, 0, 0, [System.DateTimeKind]::Utc)
            [System.IO.File]::SetLastWriteTimeUtc($path, $stamp)
            $result = Invoke-Notices $f -Check
            Assert-True ($result.Code -eq 0) "-Check が失敗した: $($result.Output)"
            Assert-True ([System.IO.File]::ReadAllText($path, $utf8) -ceq $content) '-Check が文書を書き換えた'
            Assert-True ([System.IO.File]::GetLastWriteTimeUtc($path) -eq $stamp) '-Check が文書を書き直した'
        }
    }

    Invoke-Case 'S15' {
        $command = 'pwsh scripts/update-license-notices.ps1'
        $newFixture = {
            param($Name)
            $f = New-Fixture $Name
            Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
            Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
            [void](Get-Notices $f)
            return $f
        }

        $f = & $newFixture 's15a'
        $path = Get-NoticesPath $f
        Set-TextFile $path ([System.IO.File]::ReadAllText($path, $utf8).Replace('text-mit', 'text-Mit'))
        Assert-Failure $f @($command) -Check

        $f = & $newFixture 's15b'
        Add-Crate $f 'gamma' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
        Assert-Failure $f @($command) -Check

        $f = & $newFixture 's15c'
        $f.Packages.RemoveAt(1)
        Assert-Failure $f @($command) -Check

        $f = & $newFixture 's15d'
        $f.Packages[1].version = '1.0.1'
        Assert-Failure $f @($command) -Check
    }

    Invoke-Case 'S16' {
        $f = New-Fixture 's16'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-alpha' }
        Add-Crate $f 'beta' '1.0.0' 'Apache-2.0' @{ 'LICENSE' = $apachePhrases }
        Add-Crate $f 'gamma' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-alpha' }
        $path = Get-NoticesPath $f
        [void](Get-Notices $f)
        $first = [Convert]::ToBase64String([System.IO.File]::ReadAllBytes($path))
        [void](Get-Notices $f)
        $second = [Convert]::ToBase64String([System.IO.File]::ReadAllBytes($path))
        $f.Packages.Reverse()
        [void](Get-Notices $f)
        $bytes = [System.IO.File]::ReadAllBytes($path)
        $third = [Convert]::ToBase64String($bytes)
        Assert-True ($first -ceq $second) '2 回目で文書が変わった'
        Assert-True ($first -ceq $third) 'クレートの並びを逆にすると文書が変わった'
        Assert-True ($bytes[0] -ne 0xEF) '文書に BOM がある'
        Assert-True (-not ($bytes -contains 13)) '文書に CR がある'
        Assert-NotContains $utf8.GetString($bytes) ([System.IO.Path]::GetFileName($workDirectory)) '手元のパスが入った'
    }

    Invoke-Case 'S17' {
        $f = New-Fixture 's17a'
        Add-Crate $f 'unknown' '1.0.0' 'Foo-1.0' @{ 'LICENSE' = 'text-foo' }
        Assert-Failure $f @('unknown 1.0.0', 'Foo-1.0', 'deny.toml')

        $f = New-Fixture 's17b'
        Add-Crate $f 'copyleft' '1.0.0' 'GPL-3.0-only' @{ 'LICENSE-GPL' = 'text-gpl' }
        Assert-Failure $f @('copyleft 1.0.0', 'GPL-3.0-only', 'deny.toml')

        $f = New-Fixture 's17c'
        Add-Crate $f 'garbled' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = [byte[]](0x82, 0xA0, 0x0A) }
        Assert-Failure $f @('garbled 1.0.0', 'LICENSE-MIT', 'UTF-8')

        $f = New-Fixture 's17d'
        Add-Crate $f 'dangling' '1.0.0' 'MIT OR' @{ 'LICENSE-MIT' = 'text-mit' }
        Add-Crate $f 'unclosed' '1.0.0' '(MIT OR Apache-2.0' @{ 'LICENSE-MIT' = 'text-mit' }
        Add-Crate $f 'blank' '1.0.0' '' @{ 'LICENSE-MIT' = 'text-mit' }
        Assert-Failure $f @('dangling 1.0.0: ライセンスの式を読めない', 'unclosed 1.0.0: ライセンスの式を読めない', 'blank 1.0.0: ライセンスの式を読めない')
    }

    Invoke-Case 'S18' {
        $f = New-Fixture 's18'
        Add-Crate $f 'twin' '0.10.0' 'MIT' @{ 'LICENSE-MIT' = 'text-new' }
        Add-Crate $f 'twin' '0.8.9' 'MIT' @{ 'LICENSE-MIT' = 'text-old' }
        $doc = Get-Notices $f
        Assert-Contains $doc "twin 0.8.9 | MIT`ntwin 0.10.0 | MIT`n" '2 行が版の順に並ばない'
        Assert-True ($doc.IndexOf('text-old', [System.StringComparison]::Ordinal) -lt $doc.IndexOf('text-new', [System.StringComparison]::Ordinal)) '文が版の順に並ばない'
    }

    # egui の既定のフォント
    Invoke-Case 'S19' {
        $fontFiles = @{
            'fonts/Hack-Regular.ttf'                  = 'ttf'
            'fonts/NotoEmoji-Regular.ttf'             = 'ttf'
            'fonts/Ubuntu-Light.ttf'                  = 'ttf'
            'fonts/emoji-icon-font.ttf'               = 'ttf'
            'fonts/egui-icons.ttf'                    = 'ttf'
            'fonts/Hack-Regular.txt'                  = 'text-hack'
            'fonts/OFL.txt'                           = 'text-ofl'
            'fonts/UFL.txt'                           = 'text-ufl'
            'fonts/emoji-icon-font-mit-license.txt'   = 'text-emoji'
            'fonts/egui-icons.txt'                    = 'text-icons'
        }
        $newFixture = {
            param($Name)
            $f = New-Fixture $Name
            Add-Crate $f 'epaint_default_fonts' '0.38.0' '(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0' $fontFiles
            Add-LicenseText $f 'egui-MIT.txt' 'epaint_default_fonts 0.38.0' 'MIT' 'text-crate'
            return $f
        }

        $f = & $newFixture 's19a'
        $doc = Get-Notices $f
        $rows = @(
            'epaint_default_fonts 0.38.0 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0'
            'Hack 0.38.0 | MIT AND Bitstream-Vera'
            'Noto Emoji 0.38.0 | OFL-1.1'
            'Ubuntu Light 0.38.0 | Ubuntu-font-1.0'
            'emoji-icon-font 0.38.0 | MIT'
            'egui-icons 0.38.0 | MIT'
            'Rust の標準ライブラリ 1.100.1 | MIT OR Apache-2.0'
        )
        Assert-Contains $doc (($rows -join "`n") + "`n") 'フォントの行がない'
        Assert-Contains $doc "対象: Hack 0.38.0`n`ntext-hack" 'Hack の文がない'
        Assert-Contains $doc "対象: Noto Emoji 0.38.0`n`ntext-ofl" 'OFL の文がない'
        Assert-Contains $doc "対象: Ubuntu Light 0.38.0`n`ntext-ufl" 'UFL の文がない'
        Assert-Contains $doc "対象: emoji-icon-font 0.38.0`n`ntext-emoji" 'emoji-icon-font の文がない'
        Assert-Contains $doc "対象: egui-icons 0.38.0`n`ntext-icons" 'egui-icons の文がない'
        Assert-Contains $doc "対象: epaint_default_fonts 0.38.0`n`ntext-crate" 'クレートの文がない'

        $f = & $newFixture 's19b'
        Set-TextFile (Join-Path $f.Packages[0].directory 'fonts/New-Font.ttf') 'ttf'
        Assert-Failure $f @('New-Font.ttf')

        $f = & $newFixture 's19c'
        Remove-Item -LiteralPath (Join-Path $f.Packages[0].directory 'fonts/UFL.txt')
        Assert-Failure $f @('Ubuntu Light', 'UFL.txt')
    }

    # blake3 の選んだライセンスと、MPL-2.0 のクレートのソースの入手先
    Invoke-Case 'S20' {
        $f = New-Fixture 's20'
        Add-Crate $f 'blake3' '1.8.9' 'CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception' @{ 'LICENSE_A2' = 'text-a2'; 'LICENSE_A2LLVM' = 'text-llvm'; 'LICENSE_CC0' = 'text-cc0' }
        Add-Crate $f 'symphonia' '0.6.1' 'MPL-2.0' @{ 'LICENSE' = "text-mpl`nMozilla Public License Version 2.0`n`n1. Definitions" }
        Add-Crate $f 'symphonia-core' '0.6.1' 'MPL-2.0' @{ 'LICENSE' = "text-mpl`nMozilla Public License Version 2.0`n`n1. Definitions" }
        $doc = Get-Notices $f
        Assert-NotContains $doc 'text-llvm' 'LLVM の例外の付いた文が載った'
        Assert-NotContains $doc 'text-cc0' 'CC0 の文が載った'
        Assert-Contains $doc "対象: blake3 1.8.9`nblake3 は、選べるライセンスのうち Apache-2.0 を選んだ。`n`ntext-a2" 'blake3 の選んだライセンスの行がない'
        $expected = "対象: symphonia 0.6.1, symphonia-core 0.6.1`n" +
            "symphonia 0.6.1 のソース: https://crates.io/crates/symphonia/0.6.1`n" +
            "symphonia-core 0.6.1 のソース: https://crates.io/crates/symphonia-core/0.6.1`n`ntext-mpl"
        Assert-Contains $doc $expected 'ソースの入手先がない'
    }

    # deny.toml の例外は、そのクレートだけに効く
    Invoke-Case 'S21' {
        $bsd1 = "text-bsd1`nRedistribution and use in source and binary forms are permitted."
        $f = New-Fixture 's21a'
        Add-Crate $f 'assert_no_alloc' '1.1.2' 'BSD-1-Clause' @{ 'LICENSE' = $bsd1 }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-bsd1' '例外で許した文がない'

        $f = New-Fixture 's21b'
        Add-Crate $f 'other' '1.0.0' 'BSD-1-Clause' @{ 'LICENSE' = $bsd1 }
        Assert-Failure $f @('other 1.0.0', 'deny.toml')
    }

    # 1 つのクレートに置いた文は、式の選び方で要らないものも載せる。 BOM は落とす
    Invoke-Case 'S22' {
        $f = New-Fixture 's22'
        Add-Crate $f 'accesskit' '0.25.2' 'MIT OR Apache-2.0'
        Add-Crate $f 'egui' '0.38.0' 'MIT OR Apache-2.0'
        $body = "対象: accesskit 0.25.2, egui 0.38.0`nライセンス: MIT`n確かめた場所: https://example.invalid/mit`n---`ntext-mit`n"
        Set-TextFile (Join-Path $f.Root 'licenses/egui-MIT.txt') ([byte[]](@(0xEF, 0xBB, 0xBF) + $utf8.GetBytes($body.Replace("`n", "`r`n"))))
        Add-LicenseText $f 'accesskit-BSD-3-Clause.txt' 'accesskit 0.25.2' 'BSD-3-Clause' 'text-chromium'
        $doc = Get-Notices $f
        Assert-Contains $doc "対象: accesskit 0.25.2`n`ntext-chromium`n" '要らない方の文がない'
        Assert-Contains $doc "対象: accesskit 0.25.2, egui 0.38.0`n`ntext-mit`n" '2 つのクレートの文がない'
        Assert-NotContains $doc ([string][char]0xFEFF) 'BOM が残った'
    }

    # 印のない名前のファイルは中身で見分ける
    Invoke-Case 'S23' {
        $f = New-Fixture 's23a'
        Add-Crate $f 'alpha' '1.0.0' 'Apache-2.0' @{ 'LICENSE' = "text-apache`n$apachePhrases" }
        Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'COPYING' = "text-mit`n$mitPhrases" }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-apache' 'Apache の文がない'
        Assert-Contains $doc 'text-mit' 'MIT の文がない'

        $f = New-Fixture 's23b'
        Add-Crate $f 'guide' '1.0.0' 'MIT' @{ 'LICENSE.txt' = 'This project is dual-licensed: MIT license (see LICENSE-MIT)' }
        Assert-Failure $f @('guide 1.0.0', 'licenses/')

        # 式に MIT があれば MIT の文を求め、ほかの文で代えない
        $f = New-Fixture 's23c'
        Add-Crate $f 'onlyapache' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-APACHE' = 'text-apache' }
        Assert-Failure $f @('onlyapache 1.0.0', 'licenses/')
    }

    # 失敗は 1 つで止めずにまとめて出し、置いてある文書は変えない
    Invoke-Case 'S24' {
        $f = New-Fixture 's24'
        Set-TextFile (Get-NoticesPath $f) 'old'
        Add-Crate $f 'first' '1.0.0' 'MIT'
        Add-Crate $f 'second' '2.0.0' 'MIT'
        Remove-Item -LiteralPath (Join-Path $f.Root 'licenses/ms-c-runtime.txt')
        Assert-Failure $f @('first 1.0.0', 'second 2.0.0', 'Microsoft の C ランタイム')
    }

    # 文書の形
    Invoke-Case 'S25' {
        $f = New-Fixture 's25'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "text-alpha`r`n`r`n" }
        $doc = Get-Notices $f
        $line = '=' * 80
        $rule = '-' * 80
        $expected = @(
            'Utattemix は MIT ライセンスのソフトウェアです。'
            ''
            'MIT License'
            ''
            'Copyright (c) 2026 App Author'
            ''
            $line
            ''
            'C ランタイムの説明'
            ''
            $line
            ''
            'Utattemix は、次のソフトウェアとフォントを使っています。'
            ''
            'alpha 1.0.0 | MIT'
            'Rust の標準ライブラリ 1.100.1 | MIT OR Apache-2.0'
            ''
            $line
            ''
            $rule
            '対象: alpha 1.0.0'
            ''
            'text-alpha'
            ''
            $rule
            '対象: Rust の標準ライブラリ 1.100.1'
            ''
            '標準ライブラリの文'
            ''
        ) -join "`n"
        Assert-True ($doc -ceq $expected) "文書の形が違う:`n$doc"
    }

    # 大文字と小文字だけが違う文は、別の文
    Invoke-Case 'S26' {
        $f = New-Fixture 's26'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-case Holder' }
        Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-case HOLDER' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-case Holder' '1 つ目の文がない'
        Assert-Contains $doc 'text-case HOLDER' '2 つ目の文がない'
    }

    # 文書がないときの -Check
    Invoke-Case 'S27' {
        $f = New-Fixture 's27'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = 'text-mit' }
        Assert-Failure $f @('pwsh scripts/update-license-notices.ps1') -Check
    }
} finally {
    if (Test-Path -LiteralPath $workDirectory) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
