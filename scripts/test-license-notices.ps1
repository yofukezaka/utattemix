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
        '    "BSD-2-Clause",'
        '    "ISC",'
        '    "Zlib",'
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
        ''
        '[[licenses.exceptions]]'
        'crate = "zeroed"'
        'allow = ["CC0-1.0"]'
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

# licenses/ に置くクレートの文。 $Extra は、見出しに足す行
function Add-LicenseText($Fixture, [string]$FileName, [string]$Targets, [string]$License, [string]$Body, [string]$Extra = '') {
    $line = if ($Extra) { "$Extra`n" } else { '' }
    Set-TextFile (Join-Path $Fixture.Root "licenses/$FileName") "対象: $Targets`nライセンス: $License`n$($line)確かめた場所: https://example.invalid/$FileName`n---`n$Body`n"
}

# 対象のスクリプトを子のプロセスで流す。 子の標準出力はコンソールの文字コードで読み書きされ、
# 同じコンソールのほかのプロセスが文字コードを変えると化けるので、子の中で UTF-8 のファイルに書いて読む
function Invoke-Script([string[]]$Arguments) {
    $runner = Join-Path $workDirectory 'run.ps1'
    Set-TextFile $runner @'
param([string]$ScriptPath, [string]$OutputPath, [string]$Root, [string]$PackagesFile, [switch]$Check)
$parameters = @{ Root = $Root }
if ($PackagesFile) { $parameters.PackagesFile = $PackagesFile }
if ($Check) { $parameters.Check = $true }
$lines = [System.Collections.Generic.List[string]]::new()
try {
    & $ScriptPath @parameters *>&1 | ForEach-Object { $lines.Add([string]$_) }
    $code = $LASTEXITCODE
} catch {
    $lines.Add([string]$_)
    $code = 1
}
[System.IO.File]::WriteAllLines($OutputPath, $lines, [System.Text.UTF8Encoding]::new($false))
exit $code
'@
    $outputPath = Join-Path $workDirectory ('output-' + [guid]::NewGuid().ToString('N') + '.txt')
    $console = & pwsh -NoProfile -File $runner -ScriptPath $targetScript -OutputPath $outputPath @Arguments 2>&1
    $code = $LASTEXITCODE
    $lines = @(if ([System.IO.File]::Exists($outputPath)) { [System.IO.File]::ReadAllLines($outputPath, $utf8) })
    $lines += @($console | ForEach-Object { [string]$_ })
    return @{ Code = $code; Output = $lines -join "`n" }
}

function Invoke-Notices($Fixture, [switch]$Check) {
    Set-TextFile $Fixture.Json (ConvertTo-Json -InputObject @($Fixture.Packages) -Depth 4)
    $arguments = @('-Root', $Fixture.Root, '-PackagesFile', $Fixture.Json)
    if ($Check) { $arguments += '-Check' }
    return Invoke-Script $arguments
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

# 中身で見分けるための決まった語句
$mitPhrases = "Permission is hereby granted, free of charge, to any person obtaining a copy`nof this software.`n`nThe above copyright notice and this permission notice shall be included in all`ncopies or substantial portions of the Software."
$apachePhrases = "Apache License`nVersion 2.0, January 2004`n`nTERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION"
$bsd3Phrases = "Redistribution and use in source and binary forms, with or without modification,`nare permitted.`nRedistributions in binary form must reproduce the above copyright notice.`nNeither the name of the copyright holder may be used to endorse or promote`nproducts derived from this software."

# 作り物の許諾文。 1 行目の目印で、どのファイルの文かを見分ける
function Get-Mit([string]$Marker) { "$Marker`n$mitPhrases" }
function Get-Apache([string]$Marker) { "$Marker`n$apachePhrases" }
function Get-Bsd3([string]$Marker) { "$Marker`n$bsd3Phrases" }
function Get-Unicode([string]$Marker) { "$Marker`nUNICODE LICENSE V3" }

# 配布物に入れる DLL の一覧 (packaging/separator-dlls.json) と、その DLL に当たる Microsoft の条件の文を置く。
# $Dlls は @{ name; version } の並び
function Set-DllList($Fixture, [object[]]$Dlls) {
    Set-TextFile (Join-Path $Fixture.Root 'packaging/separator-dlls.json') (ConvertTo-Json -InputObject @($Dlls) -Depth 3)
    Set-TextFile (Join-Path $Fixture.Root 'licenses/ms-separator-dlls.txt') "対象: 分離の部品`n確かめた場所: https://example.invalid/ms-dll`n確かめた日: 2026-12-30`n---`n分離の部品の説明`n"
}

# licenses/ に置く DLL の部品の文。 $Notes は、見出しに足す `注記:` の行
function Add-DllText($Fixture, [string]$FileName, [string]$Target, [string]$Contained, [string]$License, [string]$Body, [string[]]$Notes = @()) {
    $lines = @('種類: DLL', "対象: $Target", "含むもの: $Contained", "ライセンス: $License", "確かめた場所: https://example.invalid/$FileName") +
        @($Notes | ForEach-Object { "注記: $_" })
    Set-TextFile (Join-Path $Fixture.Root "licenses/$FileName") (($lines -join "`n") + "`n---`n$Body`n")
}

function Get-Ncsa([string]$Marker) { "$Marker`nUniversity of Illinois/NCSA`nOpen Source License`n`nRedistributions in binary form must reproduce the above copyright notice." }
function Get-Bsl([string]$Marker) { "$Marker`nBoost Software License - Version 1.0 - August 17th, 2003`n`nPermission is hereby granted, free of charge, to any person or organization`nobtaining a copy of the software." }

# cargo を作り物に差し替えて、-PackagesFile なしで流す。 tree は行をそのまま返し、metadata は作り物のクレートを返す
function Invoke-WithFakeCargo($Fixture, [string[]]$TreeLines, [string[]]$SeparatorTreeLines = @()) {
    $directory = Join-Path $Fixture.Root '../fake-cargo'
    $packages = @(
        @{ name = 'vox-app'; version = '0.1.0'; license = 'MIT'; source = $null; manifest_path = (Join-Path $Fixture.Root 'Cargo.toml') }
        @{ name = 'vox-separator'; version = '0.1.0'; license = 'MIT'; source = $null; manifest_path = (Join-Path $Fixture.Root 'Cargo.toml') }
        foreach ($package in $Fixture.Packages) {
            @{ name = $package.name; version = $package.version; license = $package.license; source = 'registry+https://example.invalid'; manifest_path = (Join-Path $package.directory 'Cargo.toml') }
        }
    )
    Set-TextFile (Join-Path $directory 'tree.txt') (($TreeLines -join "`n") + "`n")
    Set-TextFile (Join-Path $directory 'tree-separator.txt') (($SeparatorTreeLines -join "`n") + "`n")
    Set-TextFile (Join-Path $directory 'metadata.json') (ConvertTo-Json -InputObject @{ packages = $packages } -Depth 4)
    Set-TextFile (Join-Path $directory 'cargo.ps1') @'
if ($args[0] -eq 'tree') {
    Get-Content -LiteralPath (Join-Path $PSScriptRoot 'tree.txt') -Encoding utf8
    # 本物の cargo tree と同じく、vox-separator の依存は -p で名指ししたときだけ出る
    if ($args -contains 'vox-separator') {
        Get-Content -LiteralPath (Join-Path $PSScriptRoot 'tree-separator.txt') -Encoding utf8
    }
} else {
    Get-Content -LiteralPath (Join-Path $PSScriptRoot 'metadata.json') -Raw -Encoding utf8
}
exit 0
'@
    $previousPath = $env:PATH
    $env:PATH = (Resolve-Path -LiteralPath $directory).ProviderPath + [System.IO.Path]::PathSeparator + $env:PATH
    try {
        return Invoke-Script @('-Root', $Fixture.Root)
    } finally {
        $env:PATH = $previousPath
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

try {
    Invoke-Case 'S1' {
        $f = New-Fixture 's1'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit'); 'LICENSE-APACHE' = (Get-Apache 'text-apache') }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-NotContains $doc 'text-apache' 'Apache の文が載った'
    }

    Invoke-Case 'S2' {
        $f = New-Fixture 's2'
        Add-Crate $f 'alpha' '1.0.0' 'Apache-2.0/MIT' @{ 'license-mit' = (Get-Mit 'text-mit'); 'license-apache-2.0' = (Get-Apache 'text-apache') }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-NotContains $doc 'text-apache' 'Apache の文が載った'
        Assert-Contains $doc 'alpha 1.0.0 | Apache-2.0/MIT' '式の表記が変わった'
    }

    Invoke-Case 'S3' {
        $f = New-Fixture 's3'
        Add-Crate $f 'alpha' '1.0.0' 'BSD-3-Clause OR Apache-2.0' @{ 'LICENSE.md' = (Get-Bsd3 'text-bsd'); 'LICENSE-APACHE.md' = (Get-Apache 'text-apache') }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-bsd' 'BSD の文がない'
        Assert-Contains $doc 'text-apache' 'Apache の文がない'
    }

    Invoke-Case 'S4' {
        $f = New-Fixture 's4'
        Add-Crate $f 'alpha' '1.0.0' 'CC0-1.0 OR MIT-0 OR Apache-2.0' @{ 'LICENSE-CC0' = 'text-cc0'; 'LICENSE-MIT0' = 'text-zero'; 'LICENSE-APACHE' = (Get-Apache 'text-apache') }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-apache' 'Apache の文がない'
        Assert-NotContains $doc 'text-cc0' 'CC0 の文が載った'
        Assert-NotContains $doc 'text-zero' 'MIT-0 の文が載った'
    }

    Invoke-Case 'S5' {
        $f = New-Fixture 's5'
        Add-Crate $f 'alpha' '1.0.0' '(MIT OR Apache-2.0) AND Unicode-3.0' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit'); 'LICENSE-APACHE' = (Get-Apache 'text-apache'); 'LICENSE-UNICODE' = (Get-Unicode 'text-unicode') }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-Contains $doc 'text-unicode' 'Unicode の文がない'
        Assert-NotContains $doc 'text-apache' 'Apache の文が載った'
    }

    Invoke-Case 'S6' {
        $f = New-Fixture 's6'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{
            'LICENSE-MIT'         = (Get-Mit 'text-mit')
            'LICENSE.txt'         = "text-guide`nThis crate is dual-licensed under either of:`n- Apache License, Version 2.0 (see LICENSE-APACHE)`n- MIT license (see LICENSE-MIT)"
            'LICENSE-THIRD-PARTY' = "text-third`n$mitPhrases"
        }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'MIT の文がない'
        Assert-NotContains $doc 'text-guide' '案内だけの文が載った'
        Assert-NotContains $doc 'text-third' 'THIRD-PARTY の文が載った'

        # 名前で決まるファイルがあれば、中身が合っていても印のないファイルは使わない
        $f = New-Fixture 's6b'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit'); 'LICENSE' = "text-plain`n$mitPhrases" }
        $doc = Get-Notices $f
        Assert-NotContains $doc 'text-plain' '印のないファイルの文が載った'

        # THIRD-PARTY の文は、ほかに文がなくても使わない
        $f = New-Fixture 's6c'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-THIRD-PARTY' = "text-third`n$mitPhrases" }
        Assert-Failure $f @('alpha 1.0.0', 'licenses/')
    }

    Invoke-Case 'S7' {
        $f = New-Fixture 's7'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "Copyright (c) 2020 Author`ntext-year`n$mitPhrases`n" }
        Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "Copyright (c) 2021 Author`ntext-year`n$mitPhrases`n" }
        Add-Crate $f 'delta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = ((Get-Mit "text-same`nsecond").Replace("`n", "`r`n") + "`r`n") }
        Add-Crate $f 'gamma' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = ((Get-Mit "text-same`nsecond") + "`n") }
        $doc = Get-Notices $f
        Assert-True ((Get-Count $doc 'text-year') -eq 2) '著作権の年が違う文が 2 つ載らない'
        Assert-Contains $doc 'Copyright (c) 2020 Author' '2020 年の表示がない'
        Assert-Contains $doc 'Copyright (c) 2021 Author' '2021 年の表示がない'
        Assert-True ((Get-Count $doc 'text-same') -eq 1) '改行の種類だけが違う文が 1 つにまとまらない'
        Assert-Contains $doc "対象: delta 1.0.0, gamma 1.0.0`n" 'まとめた文の対象に 2 つの名前がない'
    }

    Invoke-Case 'S8' {
        $f = New-Fixture 's8'
        Add-Crate $f 'alpha' '1.0.0' 'Apache-2.0' @{ 'LICENSE-APACHE' = (Get-Apache 'text-apache'); 'NOTICE' = 'text-notice-alpha' }
        Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit'); 'NOTICE' = 'text-notice-beta' }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-notice-alpha' 'Apache のクレートの NOTICE がない'
        Assert-NotContains $doc 'text-notice-beta' 'MIT のクレートの NOTICE が載った'
    }

    Invoke-Case 'S9' {
        $f = New-Fixture 's9'
        Add-Crate $f 'nolicense' '1.0.0' 'MIT'
        Assert-Failure $f @('nolicense 1.0.0', 'licenses/')
        Add-LicenseText $f 'nolicense-MIT.txt' 'nolicense 1.0.0' 'MIT' (Get-Mit 'text-placed')
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-placed' '置いた文がない'
        Assert-NotContains $doc '確かめた場所' '見出しが文書に写った'
    }

    Invoke-Case 'S10' {
        $f = New-Fixture 's10'
        Add-Crate $f 'foo' '1.0.1' 'MIT'
        Add-LicenseText $f 'foo-MIT.txt' 'foo 1.0.0' 'MIT' (Get-Mit 'text-placed')
        Assert-Failure $f @('foo-MIT.txt', 'foo の対象の版は 1.0.0', '使っている版は 1.0.1')
    }

    Invoke-Case 'S11' {
        $f = New-Fixture 's11a'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-LicenseText $f 'ghost-MIT.txt' 'ghost 1.0.0' 'MIT' (Get-Mit 'text-ghost')
        Assert-Failure $f @('ghost-MIT.txt', 'ghost 1.0.0')

        $f = New-Fixture 's11b'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-LicenseText $f 'alpha-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Mit 'text-extra')
        Assert-Failure $f @('alpha-MIT.txt', 'alpha 1.0.0')
    }

    Invoke-Case 'S12' {
        $f = New-Fixture 's12'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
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
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        $doc = Get-Notices $f
        Assert-Contains $doc 'C ランタイムの説明' 'C ランタイムの文がない'

        Remove-Item -LiteralPath (Join-Path $f.Root 'licenses/ms-c-runtime.txt')
        Assert-Failure $f @('Microsoft の C ランタイム', 'ms-c-runtime.txt')
    }

    Invoke-Case 'S14' {
        $f = New-Fixture 's14'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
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
            Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
            Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
            [void](Get-Notices $f)
            return $f
        }

        $f = & $newFixture 's15a'
        $path = Get-NoticesPath $f
        Set-TextFile $path ([System.IO.File]::ReadAllText($path, $utf8).Replace('text-mit', 'text-Mit'))
        Assert-Failure $f @($command) -Check

        $f = & $newFixture 's15b'
        Add-Crate $f 'gamma' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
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
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-alpha') }
        Add-Crate $f 'beta' '1.0.0' 'Apache-2.0' @{ 'LICENSE' = $apachePhrases }
        Add-Crate $f 'gamma' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-alpha') }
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
        Add-Crate $f 'dangling' '1.0.0' 'MIT OR' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-Crate $f 'unclosed' '1.0.0' '(MIT OR Apache-2.0' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-Crate $f 'blank' '1.0.0' '' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Assert-Failure $f @('dangling 1.0.0: ライセンスの式を読めない', 'unclosed 1.0.0: ライセンスの式を読めない', 'blank 1.0.0: ライセンスの式を読めない')
    }

    Invoke-Case 'S18' {
        $f = New-Fixture 's18'
        Add-Crate $f 'twin' '0.10.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-new') }
        Add-Crate $f 'twin' '0.8.9' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-old') }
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
            Add-LicenseText $f 'egui-MIT.txt' 'epaint_default_fonts 0.38.0' 'MIT' (Get-Mit 'text-crate')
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

        # フォントの文は中身を照合しないが、空と空白だけのファイルは失敗させる
        $f = & $newFixture 's19d'
        Set-TextFile (Join-Path $f.Packages[0].directory 'fonts/Hack-Regular.txt') ''
        Assert-Failure $f @('Hack: ', 'fonts/Hack-Regular.txt が空')

        $f = & $newFixture 's19e'
        Set-TextFile (Join-Path $f.Packages[0].directory 'fonts/UFL.txt') " `t`r`n`r`n　`n"
        Assert-Failure $f @('Ubuntu Light: ', 'fonts/UFL.txt が空')
    }

    # blake3 の選んだライセンスと、MPL-2.0 のクレートのソースの入手先
    Invoke-Case 'S20' {
        $f = New-Fixture 's20'
        Add-Crate $f 'blake3' '1.8.9' 'CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception' @{ 'LICENSE_A2' = (Get-Apache 'text-a2'); 'LICENSE_A2LLVM' = 'text-llvm'; 'LICENSE_CC0' = 'text-cc0' }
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
        $body = "対象: accesskit 0.25.2, egui 0.38.0`nライセンス: MIT`n確かめた場所: https://example.invalid/mit`n---`n$(Get-Mit 'text-mit')`n"
        Set-TextFile (Join-Path $f.Root 'licenses/egui-MIT.txt') ([byte[]](@(0xEF, 0xBB, 0xBF) + $utf8.GetBytes($body.Replace("`n", "`r`n"))))
        Add-LicenseText $f 'accesskit-BSD-3-Clause.txt' 'accesskit 0.25.2' 'BSD-3-Clause' (Get-Bsd3 'text-chromium')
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
        Add-Crate $f 'onlyapache' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-APACHE' = (Get-Apache 'text-apache') }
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
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = "text-alpha`r`nPermission is hereby granted, free of charge, to any person obtaining a copy. It shall be included in all copies or substantial portions.`r`n`r`n" }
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
            'Permission is hereby granted, free of charge, to any person obtaining a copy. It shall be included in all copies or substantial portions.'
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
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-case Holder') }
        Add-Crate $f 'beta' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-case HOLDER') }
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-case Holder' '1 つ目の文がない'
        Assert-Contains $doc 'text-case HOLDER' '2 つ目の文がない'
    }

    # 文書がないときの -Check
    Invoke-Case 'S27' {
        $f = New-Fixture 's27'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Assert-Failure $f @('pwsh scripts/update-license-notices.ps1') -Check
    }
    # 名前に印があっても、中身が許諾文でなければ失敗する
    Invoke-Case 'S28' {
        $f = New-Fixture 's28'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = '' }
        Assert-Failure $f @('alpha 1.0.0', 'LICENSE-MIT', 'MIT の許諾文でない')
    }

    Invoke-Case 'S29' {
        $f = New-Fixture 's29'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = '../LICENSE-MIT' }
        Assert-Failure $f @('alpha 1.0.0', 'LICENSE-MIT', 'MIT の許諾文でない')
    }

    # guillotiere 0.7.0 の LICENSE-APACHE と同じ、案内だけの文
    Invoke-Case 'S30' {
        $f = New-Fixture 's30'
        $guide = @(
            'Copyright 2019 Nicolas Silva'
            ''
            'Licensed under the Apache License, Version 2.0 (the "License");'
            'you may not use this file except in compliance with the License.'
            'You may obtain a copy of the License at'
            ''
            '    http://www.apache.org/licenses/LICENSE-2.0'
        ) -join "`n"
        Add-Crate $f 'alpha' '1.0.0' 'Apache-2.0' @{ 'LICENSE-APACHE' = $guide }
        Assert-Failure $f @('alpha 1.0.0', 'LICENSE-APACHE', 'Apache-2.0 の許諾文でない')
    }

    # 中身を確かめる語句のないライセンス
    Invoke-Case 'S31' {
        $f = New-Fixture 's31'
        Add-Crate $f 'zeroed' '1.0.0' 'CC0-1.0' @{ 'LICENSE-CC0' = 'CC0 1.0 Universal' }
        Assert-Failure $f @('zeroed 1.0.0', 'LICENSE-CC0', 'CC0-1.0 の中身を確かめる語句がない')
    }

    # licenses/ に置いた文も、見出しのライセンスと中身を照らす
    Invoke-Case 'S32' {
        $f = New-Fixture 's32a'
        Add-Crate $f 'alpha' '1.0.0' 'MIT'
        Add-LicenseText $f 'alpha-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Apache 'text-wrong')
        Assert-Failure $f @('licenses/alpha-MIT.txt', 'alpha 1.0.0', 'MIT の許諾文でない')

        $f = New-Fixture 's32b'
        Add-Crate $f 'zeroed' '1.0.0' 'CC0-1.0'
        Add-LicenseText $f 'zeroed-CC0.txt' 'zeroed 1.0.0' 'CC0-1.0' 'CC0 1.0 Universal'
        Assert-Failure $f @('licenses/zeroed-CC0.txt', 'zeroed 1.0.0', 'CC0-1.0 の中身を確かめる語句がない')
    }

    # 許諾文でないファイルは、licenses/ に置いた文で代える
    Invoke-Case 'S33' {
        $f = New-Fixture 's33a'
        Add-Crate $f 'alpha' '1.0.0' 'Apache-2.0' @{ 'LICENSE-APACHE' = 'text-guide' }
        Add-LicenseText $f 'alpha-Apache-2.0.txt' 'alpha 1.0.0' 'Apache-2.0' (Get-Apache 'text-placed')
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-placed' '置いた文がない'
        Assert-NotContains $doc 'text-guide' '許諾文でないファイルが載った'

        # 選べる中の 1 つだけが許諾文でないとき
        $f = New-Fixture 's33b'
        Add-Crate $f 'alpha' '1.0.0' 'BSD-3-Clause OR Apache-2.0' @{ 'LICENSE-BSD' = (Get-Bsd3 'text-bsd'); 'LICENSE-APACHE' = 'text-guide' }
        Add-LicenseText $f 'alpha-Apache-2.0.txt' 'alpha 1.0.0' 'Apache-2.0' (Get-Apache 'text-placed')
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-bsd' 'ソースの BSD の文がない'
        Assert-Contains $doc 'text-placed' '置いた文がない'
        Assert-NotContains $doc 'text-guide' '許諾文でないファイルが載った'

        # 選ばれないファイルは、中身を問わない
        $f = New-Fixture 's33c'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit'); 'LICENSE-APACHE' = 'text-guide' }
        $doc = Get-Notices $f
        Assert-NotContains $doc 'text-guide' '選ばれないファイルが載った'

        # 両方のファイルが許諾文でないときは、置いた文を両方載せる
        $f = New-Fixture 's33d'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-MIT' = 'text-guide'; 'LICENSE-APACHE' = 'text-guide' }
        Add-LicenseText $f 'alpha-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Mit 'text-mit')
        Add-LicenseText $f 'alpha-Apache-2.0.txt' 'alpha 1.0.0' 'Apache-2.0' (Get-Apache 'text-apache')
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' '置いた MIT の文がない'
        Assert-Contains $doc 'text-apache' '置いた Apache の文がない'
    }

    # ソースに文のあるライセンスに、licenses/ の文を重ねない
    Invoke-Case 'S34' {
        $newFixture = {
            param($Name)
            $f = New-Fixture $Name
            Add-Crate $f 'alpha' '1.0.0' 'MIT AND Unicode-3.0' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
            Add-LicenseText $f 'alpha-Unicode-3.0.txt' 'alpha 1.0.0' 'Unicode-3.0' (Get-Unicode 'text-unicode')
            return $f
        }

        $f = & $newFixture 's34a'
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-mit' 'ソースの MIT の文がない'
        Assert-Contains $doc 'text-unicode' '置いた Unicode の文がない'

        $f = & $newFixture 's34b'
        Add-LicenseText $f 'alpha-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Mit 'text-extra')
        Assert-Failure $f @('licenses/alpha-MIT.txt', 'alpha 1.0.0', 'この文は使われない')

        # 式の選び方で要らないライセンスでも、ソースに文があれば重ねない
        $f = New-Fixture 's34c'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-APACHE' = (Get-Apache 'text-apache') }
        Add-LicenseText $f 'alpha-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Mit 'text-mit')
        Add-LicenseText $f 'alpha-Apache-2.0.txt' 'alpha 1.0.0' 'Apache-2.0' (Get-Apache 'text-extra')
        Assert-Failure $f @('licenses/alpha-Apache-2.0.txt', 'alpha 1.0.0', 'この文は使われない')

        # ソースの文で式を満たせるときは、選ばれないファイルが許諾文でなくても、置いた文は使われない
        $f = New-Fixture 's34d'
        Add-Crate $f 'alpha' '1.0.0' 'MIT OR Apache-2.0' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit'); 'LICENSE-APACHE' = 'text-guide' }
        Add-LicenseText $f 'alpha-Apache-2.0.txt' 'alpha 1.0.0' 'Apache-2.0' (Get-Apache 'text-extra')
        Assert-Failure $f @('licenses/alpha-Apache-2.0.txt', 'alpha 1.0.0', 'この文は使われない')
    }

    Invoke-Case 'S35' {
        $f = New-Fixture 's35'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        [void][System.IO.Directory]::CreateDirectory((Join-Path $f.Root 'licenses/nested'))
        Assert-Failure $f @('licenses/nested')
    }

    # cargo tree の読めない行
    Invoke-Case 'S36' {
        $f = New-Fixture 's36'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        $lines = @('vox-app v0.1.0 (C:\work\vox-app)', 'alpha v1.0.0', '', 'alpha v1.0.0 (*)')
        $result = Invoke-WithFakeCargo $f $lines
        Assert-True ($result.Code -eq 0) "空行のある出力で失敗した: $($result.Output)"
        Assert-Contains $result.Output 'クレート 1 個' 'クレートの数が違う'

        Remove-Item -LiteralPath (Get-NoticesPath $f)
        $result = Invoke-WithFakeCargo $f ($lines + 'beta 2.0.0')
        Assert-True ($result.Code -eq 1) "読めない行があるのに終了コード $($result.Code): $($result.Output)"
        Assert-Contains $result.Output 'cargo tree の読めない行がある: beta 2.0.0' '読めない行が出ない'
        Assert-True (-not (Test-Path -LiteralPath (Get-NoticesPath $f))) '失敗したのに文書ができた'
    }

    # 大文字と小文字が正式な書き方と違う識別子
    Invoke-Case 'S37' {
        $f = New-Fixture 's37'
        Add-Crate $f 'lower' '1.0.0' 'mit' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-Crate $f 'mixed' '1.0.0' 'MIT OR apache-2.0' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-Crate $f 'excepted' '1.0.0' 'MIT OR Apache-2.0 WITH llvm-exception' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Assert-Failure $f @('lower 1.0.0: ライセンスの式を読めない', 'mixed 1.0.0: ライセンスの式を読めない', 'excepted 1.0.0: ライセンスの式を読めない')
    }

    # 中身で見分ける BSD-2-Clause・ISC・Zlib と、BSD の条項の数の境界
    Invoke-Case 'S38' {
        $bsd2 = "text-bsd2`nRedistribution and use in source and binary forms, with or without modification,`nare permitted.`nRedistributions in binary form must reproduce the above copyright notice."
        $isc = "text-isc`nPermission to use, copy, modify, and/or distribute this software for any purpose with or without`nfee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies."
        $zlib = "text-zlib`nThis software is provided 'as-is', without any express or implied warranty.`nAltered source versions must be plainly marked as such."

        $f = New-Fixture 's38a'
        Add-Crate $f 'two' '1.0.0' 'BSD-2-Clause' @{ 'LICENSE' = $bsd2 }
        Add-Crate $f 'isc' '1.0.0' 'ISC' @{ 'LICENSE' = $isc }
        Add-Crate $f 'zlib' '1.0.0' 'Zlib' @{ 'LICENSE' = $zlib }
        $doc = Get-Notices $f
        Assert-Contains $doc "対象: two 1.0.0`n`ntext-bsd2" 'BSD-2-Clause の文がない'
        Assert-Contains $doc "対象: isc 1.0.0`n`ntext-isc" 'ISC の文がない'
        Assert-Contains $doc "対象: zlib 1.0.0`n`ntext-zlib" 'Zlib の文がない'

        $f = New-Fixture 's38b'
        Add-Crate $f 'two' '1.0.0' 'BSD-2-Clause' @{ 'LICENSE' = (Get-Bsd3 'text-bsd3') }
        Add-Crate $f 'three' '1.0.0' 'BSD-3-Clause' @{ 'LICENSE' = $bsd2 }
        Assert-Failure $f @('two 1.0.0: 式「BSD-2-Clause」を満たす許諾文がない', 'three 1.0.0: 式「BSD-3-Clause」を満たす許諾文がない')
    }
    # 種類: 追加の表示の文は、ソースの文に加えて載せる
    Invoke-Case 'S39' {
        $f = New-Fixture 's39'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-source') }
        Add-LicenseText $f 'alpha-part-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Mit 'text-part-mit') '種類: 追加の表示'
        # 式にないライセンスの文も載せる
        Add-LicenseText $f 'alpha-part-BSD-3-Clause.txt' 'alpha 1.0.0' 'BSD-3-Clause' (Get-Bsd3 'text-part-bsd') '種類: 追加の表示'
        $doc = Get-Notices $f
        Assert-Contains $doc "対象: alpha 1.0.0`n`ntext-source" 'ソースの文がない'
        Assert-Contains $doc "対象: alpha 1.0.0`n`ntext-part-mit" 'MIT の追加の表示がない'
        Assert-Contains $doc "対象: alpha 1.0.0`n`ntext-part-bsd" 'BSD の追加の表示がない'

        # ソースの文の代わりに置いた文と、並べて置ける
        $f = New-Fixture 's39b'
        Add-Crate $f 'bare' '1.0.0' 'MIT'
        Add-LicenseText $f 'bare-MIT.txt' 'bare 1.0.0' 'MIT' (Get-Mit 'text-substitute')
        Add-LicenseText $f 'bare-part-BSD-3-Clause.txt' 'bare 1.0.0' 'BSD-3-Clause' (Get-Bsd3 'text-part') '種類: 追加の表示'
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-substitute' '代わりに置いた文がない'
        Assert-Contains $doc 'text-part' '追加の表示がない'
    }

    # 追加の表示の文は、式を満たす文の代わりにしない
    Invoke-Case 'S40' {
        $f = New-Fixture 's40'
        Add-Crate $f 'bare' '1.0.0' 'MIT'
        Add-LicenseText $f 'bare-part-MIT.txt' 'bare 1.0.0' 'MIT' (Get-Mit 'text-part') '種類: 追加の表示'
        Assert-Failure $f @('bare 1.0.0: 式「MIT」を満たす許諾文がない')
    }

    # 追加の表示の文も、対象のクレートと版は確かめる
    Invoke-Case 'S41' {
        $f = New-Fixture 's41a'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-LicenseText $f 'ghost-part-MIT.txt' 'ghost 1.0.0' 'MIT' (Get-Mit 'text-part') '種類: 追加の表示'
        Assert-Failure $f @('ghost-part-MIT.txt', 'ghost 1.0.0 は一覧にないので')

        $f = New-Fixture 's41b'
        Add-Crate $f 'alpha' '1.0.1' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-LicenseText $f 'alpha-part-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Mit 'text-part') '種類: 追加の表示'
        Assert-Failure $f @('alpha-part-MIT.txt', 'alpha の対象の版は 1.0.0', '使っている版は 1.0.1')
    }

    # 追加の表示の文も、見出しのライセンスと中身を照合する。 知らない種類は失敗させる
    Invoke-Case 'S42' {
        $f = New-Fixture 's42a'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-LicenseText $f 'alpha-part-MIT.txt' 'alpha 1.0.0' 'MIT' (Get-Bsd3 'text-part') '種類: 追加の表示'
        Assert-Failure $f @('alpha-part-MIT.txt', 'MIT の許諾文でない')

        $f = New-Fixture 's42b'
        Add-Crate $f 'bare' '1.0.0' 'MIT'
        Add-LicenseText $f 'bare-MIT.txt' 'bare 1.0.0' 'MIT' (Get-Mit 'text-typo') '種類: 追加表示'
        Assert-Failure $f @('bare-MIT.txt', '知らない種類', '追加表示')

        $f = New-Fixture 's42c'
        Add-Crate $f 'bare' '1.0.0' 'MIT'
        Add-LicenseText $f 'bare-MIT.txt' 'bare 1.0.0' 'MIT' (Get-Mit 'text-empty') '種類:'
        Assert-Failure $f @('bare-MIT.txt', '知らない種類')
    }

    # 中身で見分ける W3C と SunPro
    Invoke-Case 'S43' {
        $w3c = "text-w3c`nBy obtaining and/or copying this work, you (the licensee) agree.`nPermission to copy, modify, and distribute this work, with or without`nmodification, for any purpose and without fee or royalty is hereby granted."
        $sun = "text-sun`nPermission to use, copy, modify, and distribute this`nsoftware is freely granted, provided that this notice`nis preserved."

        $f = New-Fixture 's43a'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-LicenseText $f 'alpha-W3C-20150513.txt' 'alpha 1.0.0' 'W3C-20150513' $w3c '種類: 追加の表示'
        Add-LicenseText $f 'alpha-SunPro.txt' 'alpha 1.0.0' 'SunPro' $sun '種類: 追加の表示'
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-w3c' 'W3C の文がない'
        Assert-Contains $doc 'text-sun' 'SunPro の文がない'

        $f = New-Fixture 's43b'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-mit') }
        Add-LicenseText $f 'alpha-W3C-20150513.txt' 'alpha 1.0.0' 'W3C-20150513' $sun '種類: 追加の表示'
        Add-LicenseText $f 'alpha-SunPro.txt' 'alpha 1.0.0' 'SunPro' $w3c '種類: 追加の表示'
        Assert-Failure $f @('W3C-20150513 の許諾文でない', 'SunPro の許諾文でない')
    }
    # vox-separator だけが使うクレートも載り、2 つのパッケージが使うクレートは 1 行になる
    Invoke-Case 'S44' {
        $f = New-Fixture 's44'
        Add-Crate $f 'shared' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-shared') }
        Add-Crate $f 'only' '2.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-only') }
        $result = Invoke-WithFakeCargo $f @('vox-app v0.1.0 (C:\work\vox-app)', 'shared v1.0.0') @('vox-separator v0.1.0 (C:\work\vox-separator)', 'only v2.0.0', 'shared v1.0.0 (*)')
        Assert-True ($result.Code -eq 0) "失敗した: $($result.Output)"
        $doc = [System.IO.File]::ReadAllText((Get-NoticesPath $f), $utf8)
        Assert-Contains $doc "only 2.0.0 | MIT`nshared 1.0.0 | MIT`nRust の標準ライブラリ" 'クレートの行が違う'
        Assert-Contains $doc 'text-only' 'vox-separator だけが使うクレートの文がない'
    }

    # DLL の部品の行と文。 行はクレートの後に、JSON の DLL の順、ファイルの名前の順で並ぶ
    Invoke-Case 'S45' {
        $f = New-Fixture 's45'
        Add-Crate $f 'alpha' '1.0.0' 'MIT' @{ 'LICENSE-MIT' = (Get-Mit 'text-alpha') }
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' }, @{ name = 'b.dll'; version = '2.0.0' })
        Add-DllText $f 'dll-aaa.txt' 'Zeta 4.0' 'b.dll 2.0.0' 'Apache-2.0 AND MIT' ((Get-Apache 'text-zeta') + "`n" + $mitPhrases)
        Add-DllText $f 'dll-zzz.txt' 'Part One と Two v3.0' 'a.dll 1.0.0' 'MIT' (Get-Mit 'text-part') @('ソース: https://example.invalid/source', 'パッチ: https://example.invalid/patch')
        $doc = Get-Notices $f
        $rows = @(
            'alpha 1.0.0 | MIT'
            'Part One と Two v3.0 (a.dll) | MIT'
            'Zeta 4.0 (b.dll) | Apache-2.0 AND MIT'
            'Rust の標準ライブラリ 1.100.1 | MIT OR Apache-2.0'
        )
        Assert-Contains $doc (($rows -join "`n") + "`n") 'DLL の行が違う'
        Assert-Contains $doc "対象: Part One と Two v3.0`nソース: https://example.invalid/source`nパッチ: https://example.invalid/patch`n`ntext-part" '注記の付いた文がない'
        Assert-Contains $doc "対象: Zeta 4.0`n`ntext-zeta" 'DLL の文がない'
        Assert-Contains $doc "C ランタイムの説明`n`n分離の部品の説明`n`n$('=' * 80)" 'C ランタイムの文の後に、分離の部品の文がない'
        Assert-NotContains $doc '含むもの' '見出しが文書に写った'
    }

    # DLL の版を JSON だけで上げると、古い文のファイルの名前を挙げて失敗する
    Invoke-Case 'S46' {
        $f = New-Fixture 's46'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.1' })
        Add-DllText $f 'dll-part.txt' 'Part 3.0' 'a.dll 1.0.0' 'MIT' (Get-Mit 'text-part')
        Assert-Failure $f @('licenses/dll-part.txt', 'a.dll の版は 1.0.0', '1.0.1')
    }

    # JSON にある DLL の文が 1 つもない
    Invoke-Case 'S47' {
        $f = New-Fixture 's47'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' }, @{ name = 'b.dll'; version = '2.0.0' })
        Add-DllText $f 'dll-part.txt' 'Part 3.0' 'a.dll 1.0.0' 'MIT' (Get-Mit 'text-part')
        Assert-Failure $f @('b.dll 2.0.0 の許諾文がない')
    }

    # JSON にない DLL を指す文
    Invoke-Case 'S48' {
        $f = New-Fixture 's48a'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' })
        Add-DllText $f 'dll-part.txt' 'Part 3.0' 'a.dll 1.0.0' 'MIT' (Get-Mit 'text-part')
        Add-DllText $f 'dll-ghost.txt' 'Ghost 1.0' 'ghost.dll 1.0.0' 'MIT' (Get-Mit 'text-ghost')
        Assert-Failure $f @('licenses/dll-ghost.txt', 'ghost.dll', 'separator-dlls.json にない')

        # JSON がないときも、DLL の文は使われない
        $f = New-Fixture 's48b'
        Add-DllText $f 'dll-ghost.txt' 'Ghost 1.0' 'ghost.dll 1.0.0' 'MIT' (Get-Mit 'text-ghost')
        Assert-Failure $f @('licenses/dll-ghost.txt', 'ghost.dll', 'separator-dlls.json にない')
    }

    # DLL の文も、見出しのライセンスと中身を照合する。 AND は、すべての文を求める
    Invoke-Case 'S49' {
        $f = New-Fixture 's49a'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' })
        Add-DllText $f 'dll-wrong.txt' 'Wrong 1.0' 'a.dll 1.0.0' 'MIT' (Get-Bsd3 'text-wrong')
        Add-DllText $f 'dll-half.txt' 'Half 1.0' 'a.dll 1.0.0' 'MIT AND Apache-2.0' (Get-Mit 'text-half')
        Assert-Failure $f @('licenses/dll-wrong.txt', 'MIT の許諾文でない', 'licenses/dll-half.txt', 'Apache-2.0 の許諾文でない')

        # 含むものの形が違う文と、含むものがない文
        $f = New-Fixture 's49b'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' })
        Add-DllText $f 'dll-part.txt' 'Part 3.0' 'a.dll 1.0.0' 'MIT' (Get-Mit 'text-part')
        Add-DllText $f 'dll-noversion.txt' 'NoVersion 1.0' 'a.dll' 'MIT' (Get-Mit 'text-noversion')
        Add-DllText $f 'dll-nocontent.txt' 'NoContent 1.0' '' 'MIT' (Get-Mit 'text-nocontent')
        Assert-Failure $f @('licenses/dll-noversion.txt の形式が違う', 'licenses/dll-nocontent.txt の形式が違う')
    }

    # 中身で見分ける NCSA と BSL-1.0
    Invoke-Case 'S50' {
        $f = New-Fixture 's50a'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' })
        Add-DllText $f 'dll-ncsa.txt' 'Ncsa 1.0' 'a.dll 1.0.0' 'NCSA' (Get-Ncsa 'text-ncsa')
        Add-DllText $f 'dll-bsl.txt' 'Bsl 1.0' 'a.dll 1.0.0' 'BSL-1.0' (Get-Bsl 'text-bsl')
        $doc = Get-Notices $f
        Assert-Contains $doc 'text-ncsa' 'NCSA の文がない'
        Assert-Contains $doc 'text-bsl' 'BSL-1.0 の文がない'

        $f = New-Fixture 's50b'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' })
        Add-DllText $f 'dll-ncsa.txt' 'Ncsa 1.0' 'a.dll 1.0.0' 'NCSA' (Get-Bsl 'text-bsl')
        Add-DllText $f 'dll-bsl.txt' 'Bsl 1.0' 'a.dll 1.0.0' 'BSL-1.0' (Get-Ncsa 'text-ncsa')
        Assert-Failure $f @('NCSA の許諾文でない', 'BSL-1.0 の許諾文でない')
    }

    # DLL を配るときは、Microsoft の条件の文が要る
    Invoke-Case 'S51' {
        $f = New-Fixture 's51'
        Set-DllList $f @(@{ name = 'a.dll'; version = '1.0.0' })
        Add-DllText $f 'dll-part.txt' 'Part 3.0' 'a.dll 1.0.0' 'MIT' (Get-Mit 'text-part')
        Remove-Item -LiteralPath (Join-Path $f.Root 'licenses/ms-separator-dlls.txt')
        Assert-Failure $f @('ms-separator-dlls.txt')
    }
} finally {
    if (Test-Path -LiteralPath $workDirectory) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
