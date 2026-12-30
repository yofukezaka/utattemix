#Requires -Version 7
# 配布する ZIP が、配ってよい中身かを確かめる。 ビルドはしない。
# PowerShell 7 で `pwsh scripts/check-package.ps1 <ZIP のパス>` として実行する。
# 探すフォルダの場所は、動かした環境から求める。 ZIP を作ったのと同じ環境で、作った直後に動かす。
#
# 出力: 合格なら `合格: <ZIP の名前>` を出して終了コード 0。 落ちたものがあれば、すべてを
# `NG <種類>: <内容>` の 1 行ずつで出して終了コード 1。 見つけたフォルダの場所そのものは出さない。

param([string]$ZipPath)

$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'package-paths.ps1')

# ---- ZIP の中身の一覧と、許す DLL の一覧。 中身や読み込む DLL が増えるときは、ここを直す ----
$executableName = 'utattemix.exe'   # 版と、必ず入っている文字を確かめる実行ファイル
$documentNames = 'はじめにお読みください.txt', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt'
# 許すのは、Windows 10 に最初から入っているものだけ。 VCRUNTIME、MSVCP、api-ms-win-crt-*、ucrtbase は入れない。
# 例外は 2 つ。 dxcompiler.dll の api-ms-win-crt-* (ADR 0058) と、$onnxruntimeDlls の終わりの 4 つである。
# この 4 つは、Windows 10 の最初の版 (10.0.10240) にあることを文書から確かめられない。 分離を動かすのは
# Windows 10 の 22H2 (10.0.19045) と Windows 11 だけなので、許す (ADR 0064)。
# $allowedDlls はどのファイルにも許すので、実行ファイル (utattemix.exe、vox-separator.exe) が読み込むものだけを置く。
# DLL だけが読み込むものは、$onnxruntimeDlls と $dxcompilerDlls に分け、その DLL にだけ許す。
# 通信の DLL は、実行ファイルが読み込むものでも $allowedDlls に置かず、$utattemixDlls に分ける。
# 足すときは、Windows 10 に入っていることを Microsoft の文書で確かめ、理由をここに書く。
# 下の各行は、「推定」と書いた行を除き、確かめた文書 (https://learn.microsoft.com/en-us/ の下) と、そこに書かれた最初の版。
#   関数の文書は、Requirements の表の DLL の行を見た
#   「all devices」は、uwp/win32-and-com/win32-apis (Windows 10 のすべての端末にある API の一覧)
#   「TP」は、previous-versions/dn764993(v=vs.85) (Windows 10 Technical Preview の API セットの一覧。 製品版より前の版)
#   「Nano」は、previous-versions/windows/desktop/legacy/mt588480(v=vs.85) (Nano Server の API の一覧。 版の記載はない)
$allowedDlls = @(
    'kernel32.dll'          # windows/win32/api/fileapi/nf-fileapi-createfilew (Windows XP)
    'ntdll.dll'             # windows/win32/api/winternl/nf-winternl-rtlntstatustodoserror (Windows XP)
    'user32.dll'            # windows/win32/api/winuser/nf-winuser-sendinput (Windows 2000)
    'gdi32.dll'             # windows/win32/api/wingdi/nf-wingdi-swapbuffers (Windows 2000)
    'opengl32.dll'          # windows/win32/api/wingdi/nf-wingdi-wglmakecurrent (Windows 2000)
    'ole32.dll'             # windows/win32/api/combaseapi/nf-combaseapi-coinitializeex (Windows 2000)
    'oleaut32.dll'          # all devices の SysFreeString (10.0.10240)
    'combase.dll'           # windows/win32/api/roapi/nf-roapi-rogetactivationfactory (Windows 8)
    'shell32.dll'           # windows/win32/api/shobjidl_core/nf-shobjidl_core-shcreateitemfromparsingname (Windows Vista)
    'setupapi.dll'          # windows/win32/api/setupapi/nf-setupapi-setupdigetclassdevsw (Windows 2000)
    'imm32.dll'             # windows/win32/api/imm/nf-imm-immgetcontext (Windows XP)
    'dwmapi.dll'            # windows/win32/api/dwmapi/nf-dwmapi-dwmsetwindowattribute (Windows Vista)
    'uxtheme.dll'           # windows/win32/api/uxtheme/nf-uxtheme-setwindowtheme (Windows Vista)
    'dxgi.dll'              # windows/win32/api/dxgi/nf-dxgi-createdxgifactory1 (Windows 7)
    'mmdevapi.dll'          # windows/win32/api/mmdeviceapi/nf-mmdeviceapi-activateaudiointerfaceasync (Windows 8)
    'bcryptprimitives.dll'  # windows/win32/seccng/processprng (Windows 8)
    # 次の 2 つは API セット。 C ランタイムの api-ms-win-crt-* とは別で、Windows そのものの一部
    'api-ms-win-core-synch-l1-2-0.dll'        # windows/win32/api/synchapi/nf-synchapi-waitonaddress (Windows 8)
    # winrt-error の行は推定を含む。 この DLL から読み込むのは RoOriginateErrorW だけ。
    #   Windows SDK 10.0.26100 の App Certification Kit の SupportedAPIsXML-6.2.0.xml (Windows 8) と
    #   SupportedAPIsXML-6.3.0.xml (8.1) は、この関数をこの DLL に載せている。 関数の文書の表には DLL の行がない。
    #   Windows 10 の 1507〜1703 は、前後の版にあることからの推定 (all devices の一覧では、
    #   10.0.10240 で l1-1-1 に入り、10.0.16299 で l1-1-0 に移った)
    'api-ms-win-core-winrt-error-l1-1-0.dll'  # 8 と 8.1 の一覧にある。 1507〜1703 は推定
    'd3d12.dll'             # all devices の D3D12CreateDevice (10.0.10240)
)

# utattemix.exe だけに許すもの。 分離モデルをダウンロードする通信。 ほかの 3 つは通信しない (ADR 0058)
$utattemixDlls = @(
    'winhttp.dll'           # windows/win32/api/winhttp/nf-winhttp-winhttpopen (Windows XP)
)

# onnxruntime.dll だけに許すもの。 版は、出典がその名前を載せる最初の版。
# 10.0.10240 が 1507、10.0.10586 が 1511、10.0.14393 が 1607、10.0.16299 が 1709
$onnxruntimeDlls = @(
    'dbghelp.dll'           # windows/win32/debug/dbghelp-versions (サポートされるすべての版の Windows にある。 版の記載はない)

    # all devices が、この名前を 10.0.10240 で載せる
    'api-ms-win-core-handle-l1-1-0.dll'                  # 10.0.10240
    'api-ms-win-core-kernel32-legacy-l1-1-1.dll'         # 10.0.10240
    'api-ms-win-core-libraryloader-l1-2-0.dll'           # 10.0.10240
    'api-ms-win-core-profile-l1-1-0.dll'                 # 10.0.10240
    'api-ms-win-core-string-l1-1-0.dll'                  # 10.0.10240
    'api-ms-win-core-synch-l1-2-1.dll'                   # 10.0.10240
    'api-ms-win-core-timezone-l1-1-0.dll'                # 10.0.10240
    'api-ms-win-core-util-l1-1-0.dll'                    # 10.0.10240
    'api-ms-win-eventing-provider-l1-1-0.dll'            # 10.0.10240

    # all devices は、10.0.10240 では同じ系列の上の版 (括弧内) に関数を載せ、この名前は後の版から載せる。
    # 上の版があるので、この名前も 1507 からあると推定する
    'api-ms-win-core-datetime-l1-1-0.dll'                # この名前の記載はない (10.0.10240 は l1-1-1)。 推定
    'api-ms-win-core-debug-l1-1-0.dll'                   # 10.0.16299 (10.0.10240 は l1-1-1)。 1507〜1703 は推定
    'api-ms-win-core-errorhandling-l1-1-0.dll'           # 10.0.16299 (10.0.10240 は l1-1-1)。 1507〜1703 は推定
    'api-ms-win-core-fibers-l1-1-0.dll'                  # 10.0.16299 (10.0.10240 は l1-1-1)。 1507〜1703 は推定
    'api-ms-win-core-file-l1-1-0.dll'                    # 10.0.16299 (10.0.10240 は l1-2-1)。 1507〜1703 は推定
    'api-ms-win-core-file-l1-2-0.dll'                    # 10.0.16299 (10.0.10240 は l1-2-1)。 1507〜1703 は推定
    'api-ms-win-core-file-l2-1-0.dll'                    # 10.0.16299 (10.0.10240 は l2-1-1)。 1507〜1703 は推定
    'api-ms-win-core-heap-l1-1-0.dll'                    # 10.0.16299 (10.0.10240 は l1-2-0)。 1507〜1703 は推定
    'api-ms-win-core-interlocked-l1-1-0.dll'             # 10.0.16299 (10.0.10240 は l1-2-0)。 1507〜1703 は推定
    'api-ms-win-core-io-l1-1-0.dll'                      # 10.0.16299 (10.0.10240 は l1-1-1)。 1507〜1703 は推定
    'api-ms-win-core-kernel32-legacy-l1-1-0.dll'         # 10.0.16299 (10.0.10240 は l1-1-1)。 1507〜1703 は推定
    'api-ms-win-core-localization-l1-2-0.dll'            # 10.0.16299 (10.0.10240 は l1-2-1)。 1507〜1703 は推定
    'api-ms-win-core-memory-l1-1-0.dll'                  # 10.0.16299 (10.0.10240 は l1-1-2)。 1507〜1703 は推定
    'api-ms-win-core-namedpipe-l1-1-0.dll'               # 10.0.16299 (TP は l1-2-0)。 1507〜1703 は推定
    'api-ms-win-core-processenvironment-l1-1-0.dll'      # 10.0.16299 (10.0.10240 は l1-2-0)。 1507〜1703 は推定
    'api-ms-win-core-processthreads-l1-1-0.dll'          # 10.0.16299 (10.0.10240 は l1-1-2)。 1507〜1703 は推定
    'api-ms-win-core-processthreads-l1-1-1.dll'          # 10.0.16299 (10.0.10240 は l1-1-2)。 1507〜1703 は推定
    'api-ms-win-core-rtlsupport-l1-1-0.dll'              # 10.0.16299 (10.0.10240 は l1-2-0)。 1507〜1703 は推定
    'api-ms-win-core-synch-l1-1-0.dll'                   # 10.0.16299 (10.0.10240 は l1-2-0)。 1507〜1703 は推定
    'api-ms-win-core-sysinfo-l1-1-0.dll'                 # 10.0.16299 (10.0.10240 は l1-2-1)。 1507〜1703 は推定
    'api-ms-win-core-sysinfo-l1-2-0.dll'                 # 10.0.16299 (10.0.10240 は l1-2-1)。 1507〜1703 は推定

    # TP がこの名前を載せる。 製品版にあることは、TP からの推定
    'api-ms-win-core-console-l1-1-0.dll'                 # all devices は 10.0.16299 から。 1507〜1703 は推定
    'api-ms-win-core-console-l2-1-0.dll'                 # all devices は 10.0.16299 から。 1507〜1703 は推定
    'api-ms-win-core-path-l1-1-0.dll'                    # all devices は 10.0.16299 から。 1507〜1703 は推定
    'api-ms-win-core-registry-l1-1-0.dll'                # 製品版の版の記載はない。 推定

    # Nano がこの名前を載せ、TP は上の版の l1-2-0 を載せる
    'api-ms-win-core-processtopology-l1-1-0.dll'         # 版の記載はない。 推定

    # 次の 4 つは、1507 (10.0.10240) にあることを、文書から推定できない。 古い Windows 10 では onnxruntime.dll を
    # 読み込めないおそれがあるが、10.0.19045 より古い Windows では分離を動かさない (ADR 0064。 判定は #468 が作る)。
    # 確かめた実物の Windows 10 は 10.0.19045 (ADR 0058)
    'api-ms-win-core-file-l1-2-2.dll'                    # all devices で 10.0.10586 から
    'api-ms-win-core-libraryloader-l1-2-1.dll'           # all devices で 10.0.10586 から
    'api-ms-win-core-heap-l2-1-0.dll'                    # all devices で 10.0.14393 から
    # 版の記載はない。 Windows SDK 10.0.26100 の App Certification Kit の SupportedAPIs-x64.xml に名前がある。
    # Windows 10 にあることは推定
    'api-ms-win-core-kernel32-legacy-l1-1-6.dll'
)

# dxcompiler.dll だけに許すもの
$dxcompilerDlls = @(
    'advapi32.dll'          # windows/win32/api/evntprov/nf-evntprov-eventregister (Windows Vista)
    # ここから UCRT。 cpp/windows/universal-crt-deployment: Windows 10 からは OS の一部 (10.0.10240)
    'api-ms-win-crt-convert-l1-1-0.dll'
    'api-ms-win-crt-environment-l1-1-0.dll'
    'api-ms-win-crt-filesystem-l1-1-0.dll'
    'api-ms-win-crt-heap-l1-1-0.dll'
    'api-ms-win-crt-locale-l1-1-0.dll'
    'api-ms-win-crt-math-l1-1-0.dll'
    'api-ms-win-crt-runtime-l1-1-0.dll'
    'api-ms-win-crt-stdio-l1-1-0.dll'
    'api-ms-win-crt-string-l1-1-0.dll'
    'api-ms-win-crt-time-l1-1-0.dll'
    'api-ms-win-crt-utility-l1-1-0.dll'
)

# ZIP に入れる実行ファイルと DLL。 中身が増えるときは、ここに行を足す
#   CheckSubsystem: 黒い窓が出ない形かを見るか。 DLL は見ない
#   ExtraAllowed:   このファイルだけに、追加で許す DLL
#   Required:       検査が壊れて、いつも合格になることを防ぐ。 必ず読み込むので、同じ読み方で見つけられること
$binaries = [ordered]@{
    'utattemix.exe'     = @{ CheckSubsystem = $true; ExtraAllowed = $utattemixDlls; Required = 'KERNEL32.dll' }
    'vox-separator.exe' = @{ CheckSubsystem = $true; ExtraAllowed = @(); Required = 'KERNEL32.dll' }
    'onnxruntime.dll'   = @{ CheckSubsystem = $false; ExtraAllowed = $onnxruntimeDlls; Required = 'KERNEL32.dll' }
    'dxcompiler.dll'    = @{ CheckSubsystem = $false; ExtraAllowed = $dxcompilerDlls; Required = 'KERNEL32.dll' }
}

# 検査が壊れて、いつも合格になることを防ぐ。 utattemix.exe に必ずある文字を、同じ探し方で見つけられること
$requiredUtf8Text = 'C:\Windows\Fonts'   # フォントを探す場所 (crates/vox-app/src/fonts.rs)
$requiredUtf16Text = 'Utattemix'         # 版の情報の製品名 (crates/vox-app/build.rs)

$failures = [System.Collections.Generic.List[string]]::new()
# 種類 (場所の名前) → 探す正規表現
$placePatterns = [ordered]@{}

function Add-Failure([string]$Category, [string]$Message) {
    $failures.Add("NG ${Category}: $Message")
}

# ---- 探し方 ----

# パスか語を、区切りの書き方 (\、/、2 つ重ねた \) が違っても見つかる正規表現にする
function ConvertTo-SearchPattern([string]$Text) {
    return ($Text.Split([char[]]'\/') | ForEach-Object { [regex]::Escape($_) }) -join '(?:\\\\|\\|/)'
}

# 同じバイト列を、UTF-8 と、UTF-16LE (偶数の位置と奇数の位置) の文字列にする
function Get-TextViews([byte[]]$Bytes) {
    $odd = if ($Bytes.Length -gt 1) { [System.Text.Encoding]::Unicode.GetString($Bytes, 1, $Bytes.Length - 1) } else { '' }
    return @{
        'UTF-8'  = @([System.Text.Encoding]::UTF8.GetString($Bytes))
        'UTF-16' = @([System.Text.Encoding]::Unicode.GetString($Bytes), $odd)
    }
}

# 大文字と小文字を区別せずに数える。 [regex] のメソッドを使わないのは、PowerShell がメソッドの引数を記録するので、
# 実行ファイルの大きさの文字列を渡すと、1 回に 1 秒を超えるためである
function Get-MatchCount([string[]]$Texts, [string]$Pattern) {
    $count = 0
    foreach ($text in $Texts) {
        $count += ($text -split $Pattern, 0, 'IgnoreCase, CultureInvariant').Count - 1
    }
    return $count
}

# .NET の失敗の文には、展開先などのフォルダの場所とユーザーの名前が入る。 最初の絶対パスから後を落とす。
# パスの終わりは、空白や ' を含む名前があると見分けられないためである
function Hide-Paths([string]$Text) {
    return $Text -replace '(?s)([A-Za-z]:[\\/]|\\\\).*', '<パス>'
}

# ---- 実行ファイル (PE) の読み方。 範囲の外を指すもの、終わりがないものは、読めないとして例外にする ----

function Assert-Range([byte[]]$Bytes, [long]$Offset, [long]$Length) {
    if ($Offset -lt 0 -or $Offset + $Length -gt $Bytes.Length) { throw 'ファイルの外を指している' }
}

function Read-UInt16([byte[]]$Bytes, [long]$Offset) {
    Assert-Range $Bytes $Offset 2
    return [System.BitConverter]::ToUInt16($Bytes, [int]$Offset)
}

function Read-UInt32([byte[]]$Bytes, [long]$Offset) {
    Assert-Range $Bytes $Offset 4
    return [long][System.BitConverter]::ToUInt32($Bytes, [int]$Offset)
}

function Read-PeHeader([byte[]]$Bytes) {
    if ((Read-UInt16 $Bytes 0) -ne 0x5A4D) { throw 'MZ の印がない' }
    $pe = Read-UInt32 $Bytes 0x3C
    if ((Read-UInt32 $Bytes $pe) -ne 0x4550) { throw 'PE の印がない' }
    $sectionCount = Read-UInt16 $Bytes ($pe + 6)
    $optionalSize = Read-UInt16 $Bytes ($pe + 20)
    $optional = $pe + 24
    if ((Read-UInt16 $Bytes $optional) -ne 0x20B) { throw 'PE32+ (64 ビット) でない' }
    if ($optionalSize -lt 112) { throw '見出しが短い' }
    $sections = for ($i = 0; $i -lt $sectionCount; $i++) {
        $section = $optional + $optionalSize + 40 * $i
        $virtualSize = Read-UInt32 $Bytes ($section + 8)
        $rawSize = Read-UInt32 $Bytes ($section + 16)
        $rawPointer = Read-UInt32 $Bytes ($section + 20)
        # 途中で切れたファイルは、読み込みの表と版の情報が残っていても壊れているので、全セクションを確かめる
        if ($rawSize -gt 0 -and $rawPointer + $rawSize -gt $Bytes.Length) {
            throw 'セクションがファイルに収まらない (ファイルが途中で切れている)'
        }
        [pscustomobject]@{
            Address    = Read-UInt32 $Bytes ($section + 12)
            # ファイルに中身があり、読み込まれる長さ
            Size       = if ($virtualSize -eq 0) { $rawSize } else { [Math]::Min($virtualSize, $rawSize) }
            RawPointer = $rawPointer
        }
    }
    return @{
        Optional       = $optional
        OptionalSize   = $optionalSize
        DirectoryCount = Read-UInt32 $Bytes ($optional + 108)
        Subsystem      = Read-UInt16 $Bytes ($optional + 68)
        Sections       = @($sections)
    }
}

# 読み込まれた後の位置 (RVA) を、ファイルの位置と、そのセクションの終わりに直す
function Resolve-Rva([byte[]]$Bytes, $Header, [long]$Rva) {
    foreach ($section in $Header.Sections) {
        if ($Rva -ge $section.Address -and $Rva -lt $section.Address + $section.Size) {
            Assert-Range $Bytes $section.RawPointer $section.Size
            return @{ Offset = $section.RawPointer + ($Rva - $section.Address); End = $section.RawPointer + $section.Size }
        }
    }
    throw 'どのセクションにもない位置を指している'
}

function Read-DllName([byte[]]$Bytes, $Header, [long]$Rva) {
    $place = Resolve-Rva $Bytes $Header $Rva
    $name = [System.Text.StringBuilder]::new()
    for ($i = $place.Offset; $i -lt $place.End; $i++) {
        $value = $Bytes[$i]
        if ($value -eq 0 -and $name.Length -gt 0) { return $name.ToString() }
        if ($value -lt 0x20 -or $value -gt 0x7E) { throw 'DLL の名前が ASCII の文字でない' }
        [void]$name.Append([char]$value)
    }
    throw 'DLL の名前が終わらない'
}

# データの表の $Index 番をたどり、DLL の名前を返す。 表がなければ $null。
# 通常の読み込みは 1 番 (1 項目 20 バイト)、遅延読み込みは 13 番 (32 バイト)。 すべて 0 の項目が終わり
function Get-ImportedDlls([byte[]]$Bytes, $Header, [int]$Index, [int]$EntrySize, [int]$NameOffset, [bool]$Delayed) {
    if ($Index -ge $Header.DirectoryCount) { return $null }
    if (112 + 8 * ($Index + 1) -gt $Header.OptionalSize) { throw 'データの表が見出しに収まらない' }
    $rva = Read-UInt32 $Bytes ($Header.Optional + 112 + 8 * $Index)
    if ($rva -eq 0) { return $null }
    $place = Resolve-Rva $Bytes $Header $rva
    $names = [System.Collections.Generic.List[string]]::new()
    for ($offset = $place.Offset; ; $offset += $EntrySize) {
        if ($offset + $EntrySize -gt $place.End) { throw '表の終わりの印がない' }
        # 0 でないバイトが 1 つもない項目が、終わりの印
        if (-not ($Bytes[$offset..($offset + $EntrySize - 1)] -ne 0).Count) { break }
        # 遅延読み込みの表は、属性の 1 ビット目が立っていれば、位置が RVA で書かれている
        if ($Delayed -and ((Read-UInt32 $Bytes $offset) -band 1) -eq 0) { throw '遅延読み込みの表が RVA で書かれていない' }
        $names.Add((Read-DllName $Bytes $Header (Read-UInt32 $Bytes ($offset + $NameOffset))))
    }
    return , $names.ToArray()
}

# ---- 確かめること ----

# ZIP の隣の .sha256 が、決めた形で、ZIP と合うこと
function Test-Checksum([string]$Path, [string]$Name) {
    $sumPath = "$Path.sha256"
    if (-not [System.IO.File]::Exists($sumPath)) {
        Add-Failure '照合用の値' "$Name.sha256 がない"
        return
    }
    $hash = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
    $expected = [System.Text.Encoding]::UTF8.GetBytes("$hash  $Name`n")
    $actual = [System.IO.File]::ReadAllBytes($sumPath)
    if ([System.Convert]::ToBase64String($actual) -cne [System.Convert]::ToBase64String($expected)) {
        Add-Failure '照合用の値' "$Name.sha256 が ZIP と合わない (「<SHA-256>  <ZIP の名前>」の 1 行、BOM なし、行末は LF)"
    }
}

# フォルダが 1 つで、名前が ZIP と同じで、決めたものが過不足なくあること。 中身を確かめるフォルダを返す
function Test-Layout([string]$Directory, [string]$FolderName) {
    $top = @(Get-ChildItem -LiteralPath $Directory -Force)
    if ($top.Count -ne 1 -or -not $top[0].PSIsContainer -or $top[0].Name -cne $FolderName) {
        $found = @($top | ForEach-Object { if ($_.PSIsContainer) { "$($_.Name)/" } else { $_.Name } }) -join '、'
        if (-not $found) { $found = '(何もない)' }
        Add-Failure '中身' "ZIP の中が $FolderName/ のフォルダ 1 つだけでない: $found"
    }
    $folders = @($top | Where-Object PSIsContainer)
    $folder = @($folders | Where-Object Name -CEQ $FolderName) + $folders | Select-Object -First 1
    if (-not $folder) { return $null }

    $items = @(Get-ChildItem -LiteralPath $folder.FullName -Force)
    $allowed = @($binaries.Keys) + $documentNames
    foreach ($name in $allowed) {
        $item = $items | Where-Object { $_.Name -ceq $name -and -not $_.PSIsContainer }
        if (-not $item) {
            Add-Failure '中身' "$name がない"
        } elseif ($item.Length -eq 0) {
            Add-Failure '中身' "$name が空"
        }
    }
    foreach ($item in $items) {
        if ($item.Name -cnotin $allowed -or $item.PSIsContainer) { Add-Failure '中身' "余分なものがある: $($item.Name)" }
    }
    return $folder.FullName
}

# 文書が BOM 付きの UTF-8 と CRLF で、本文があり、置き換え前の印が残っていないこと
function Test-Document([string]$Path, [string]$Name) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 3 -or $bytes[0] -ne 0xEF -or $bytes[1] -ne 0xBB -or $bytes[2] -ne 0xBF) {
        Add-Failure '中身' "$Name に BOM がない"
    }
    try {
        $text = [System.Text.UTF8Encoding]::new($false, $true).GetString($bytes)
    } catch {
        Add-Failure '中身' "$Name が UTF-8 でない"
        return
    }
    # BOM を除くと空白だけの文書。 0 バイトは Test-Layout が落としている。 U+FEFF は空白に数えられないので除く
    if ($bytes.Length -gt 0 -and [string]::IsNullOrWhiteSpace($text.TrimStart([char]0xFEFF))) {
        Add-Failure '中身' "$Name が空"
    }
    if ($text -match '(?<!\r)\n|\r(?!\n)') { Add-Failure '中身' "$Name の改行が CRLF でない" }
    if ($text.Contains('{{VERSION}}')) { Add-Failure '中身' "$Name に {{VERSION}} が残っている" }
}

# 実行ファイルと DLL の版、黒い窓の設定、読み込む DLL。 見るものは $binaries の $Name の行で決める
function Test-Binary([string]$Path, [byte[]]$Bytes, [string]$Name, [string]$Version) {
    $rule = $binaries[$Name]
    if ($Version -and $Name -ceq $executableName) {
        $productVersion = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($Path).ProductVersion
        if ($productVersion -cne $Version) {
            Add-Failure '中身' "$Name の製品バージョン ($productVersion) が、ZIP の名前の版 ($Version) と違う"
        }
    }

    try {
        $header = Read-PeHeader $Bytes
    } catch {
        Add-Failure '追加の部品' "${Name}: 読み込みの表を読めない: $($_.Exception.Message)"
        if ($rule.CheckSubsystem) { Add-Failure '黒い窓' "${Name}: サブシステムを読めない: $($_.Exception.Message)" }
        return
    }
    if ($rule.CheckSubsystem -and $header.Subsystem -ne 2) {
        Add-Failure '黒い窓' "$Name のサブシステムが $($header.Subsystem) である (2 = windows でない)"
    }

    try {
        $imported = Get-ImportedDlls $Bytes $header 1 20 12 $false
        if ($null -eq $imported) { throw '通常の読み込みの表がない' }
        $delayed = Get-ImportedDlls $Bytes $header 13 32 4 $true
    } catch {
        Add-Failure '追加の部品' "${Name}: 読み込みの表を読めない: $($_.Exception.Message)"
        return
    }
    $allowed = $allowedDlls + $rule.ExtraAllowed
    foreach ($dll in @($imported) + @($delayed) | Where-Object { $_ }) {
        if ($dll -notin $allowed) { Add-Failure '追加の部品' "${Name}: 許した一覧にない DLL を読み込む: $dll" }
    }
    if ($rule.Required -notin $imported) {
        Add-Failure '検査が壊れている' "${Name}: $($rule.Required) の読み込みを読み取れない"
    }
}

# 実行ファイルに必ずある文字が、フォルダの場所と同じ探し方で見つかること
function Test-RequiredText($Views) {
    if ((Get-MatchCount $Views['UTF-8'] (ConvertTo-SearchPattern $requiredUtf8Text)) -eq 0) {
        Add-Failure '検査が壊れている' "必ず入っている UTF-8 の文字 ($requiredUtf8Text) を見つけられない"
    }
    if ((Get-MatchCount $Views['UTF-16'] (ConvertTo-SearchPattern $requiredUtf16Text)) -eq 0) {
        Add-Failure '検査が壊れている' "必ず入っている UTF-16 の文字 ($requiredUtf16Text) を見つけられない"
    }
}

# フォルダの場所が入っていないこと
function Test-Places([string]$Name, $Views) {
    foreach ($label in $placePatterns.Keys) {
        foreach ($encoding in 'UTF-8', 'UTF-16') {
            $count = Get-MatchCount $Views[$encoding] $placePatterns[$label]
            if ($count -gt 0) { Add-Failure 'フォルダの場所' "$Name に、$label が $count 件ある ($encoding)" }
        }
    }
}

function Test-Package {
    if (-not $ZipPath) {
        Add-Failure '中身' '確かめる ZIP のパスを指定する (pwsh scripts/check-package.ps1 <ZIP のパス>)'
        return
    }
    # ドライブの文字だけでは判定しない (C:\Windows\Fonts は正しい文字)。 アカウント名だけでも探さない
    $placePatterns['<ドライブ>:\Users\ の形'] = '[A-Za-z]:(?:\\\\|\\|/)Users(?:\\\\|\\|/)'
    foreach ($place in Get-PrivatePaths -Root (Split-Path -Parent $PSScriptRoot)) {
        $placePatterns[$place.Label] = ConvertTo-SearchPattern $place.Path
    }

    $path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ZipPath)
    $name = [System.IO.Path]::GetFileName($path)
    if (-not [System.IO.File]::Exists($path)) {
        Add-Failure '中身' "ZIP がない: $name"
        return
    }
    $version = $null
    if ($name -cmatch '\Autattemix-([0-9]+\.[0-9]+\.[0-9]+)-windows-x64\.zip\z') {
        $version = $Matches[1]
    } else {
        Add-Failure '中身' "ZIP の名前が utattemix-<版>-windows-x64.zip の形でない: $name"
    }
    Test-Checksum $path $name

    $directory = Join-Path ([System.IO.Path]::GetTempPath()) ('utattemix-check-' + [guid]::NewGuid().ToString('N'))
    try {
        try {
            # 項目が 0 個の ZIP は展開先を作らないので、先に作る
            [void][System.IO.Directory]::CreateDirectory($directory)
            [System.IO.Compression.ZipFile]::ExtractToDirectory($path, $directory)
        } catch {
            Add-Failure '中身' "ZIP を展開できない: $(Hide-Paths $_.Exception.Message)"
            return
        }
        $folder = Test-Layout $directory ([System.IO.Path]::GetFileNameWithoutExtension($name))

        # ないものは Test-Layout が落としている
        if ($folder) {
            foreach ($binaryName in $binaries.Keys) {
                $binary = Join-Path $folder $binaryName
                if (-not [System.IO.File]::Exists($binary)) { continue }
                $bytes = [System.IO.File]::ReadAllBytes($binary)
                Test-Binary $binary $bytes $binaryName $version
                if ($binaryName -ceq $executableName) { Test-RequiredText (Get-TextViews $bytes) }
            }
            foreach ($documentName in $documentNames) {
                $document = Join-Path $folder $documentName
                if ([System.IO.File]::Exists($document)) { Test-Document $document $documentName }
            }
        }
        foreach ($file in Get-ChildItem -LiteralPath $directory -Recurse -File -Force) {
            $relative = [System.IO.Path]::GetRelativePath($directory, $file.FullName).Replace('\', '/')
            Test-Places $relative (Get-TextViews ([System.IO.File]::ReadAllBytes($file.FullName)))
        }
    } finally {
        if ([System.IO.Directory]::Exists($directory)) {
            Remove-Item -LiteralPath $directory -Recurse -Force
        }
    }
}

try {
    Test-Package
} catch {
    Add-Failure '検査が壊れている' "確認の途中で失敗した: $(Hide-Paths $_.Exception.Message)"
}

if ($failures.Count -gt 0) {
    $failures
    if ($failures -match '^NG 追加の部品:') {
        Write-Output '許す DLL の一覧に足す前に、docs/adr/0052-release-distribution.md の「許す DLL の足し方」を読む'
    }
    Write-Output 'この ZIP は配らない。 原因を直し、build-package.ps1 で作り直してから、もう一度確かめる'
    exit 1
}
Write-Output "合格: $([System.IO.Path]::GetFileName($ZipPath))"
exit 0
