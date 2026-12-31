#Requires -Version 7
# 配布する ZIP と照合用の値を dist/ に作る。
# PowerShell 7 で `pwsh scripts/build-package.ps1` として実行する。 引数はない。 版は vox-app の版から取る。
#
# ZIP に入れる DLL は get-package-dlls.ps1 が取り寄せる (target/package-dlls にあれば取り寄せない)。
# DLL はビルドの前に読んで SHA-256 を確かめ、ZIP にはそのとき読んだものを入れる。
#
# 出力: dist/utattemix-<版>-windows-x64.zip と .zip.sha256。 最後の行に ZIP のパスを出す。
# 失敗したときは 0 でない終了コードで終わり、その版の ZIP と .sha256 を、前に作ったものも含めて残さない。
# 版が取れずに失敗したときだけは、dist/ に触れない。

$ErrorActionPreference = 'Stop'
# cargo の失敗は終了コードで見て、することを添えて知らせる
$PSNativeCommandUseErrorActionPreference = $false
# TOML の引用符を含む引数を、そのまま cargo に渡す
$PSNativeCommandArgumentPassing = 'Standard'

. (Join-Path $PSScriptRoot 'package-paths.ps1')

# 今いるフォルダでなく、このスクリプトの場所から決める。 呼んだときの大小の表記が cargo に渡ると、
# パスの置き換えが合わなくなるので、ファイルシステム上の表記にそろえる
$root = Get-ActualPath ([System.IO.Path]::GetDirectoryName($PSScriptRoot))
$target = 'x86_64-pc-windows-msvc'
$distDirectory = Join-Path $root 'dist'
# 普段の target/release と作り直し合わないように分ける
$targetDirectory = Join-Path $root 'target/package'
# ZIP の中の文書の名前と、元の文書
$documents = [ordered]@{
    'はじめにお読みください.txt' = 'packaging/readme.txt'
    'LICENSE.txt'                = 'LICENSE.md'
    'THIRD-PARTY-NOTICES.txt'    = 'THIRD-PARTY-NOTICES.txt'
}
# ZIP に入れる実行ファイル。 vox-app と vox-separator がビルドする
$executables = 'utattemix.exe', 'vox-separator.exe'
# package-paths.ps1 が返す順の、置き換えた後の名前
$remapNames = 'user', 'cargo', 'utattemix'

function Get-AppVersion {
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
    $package = (($json -join "`n") | ConvertFrom-Json).packages | Where-Object name -CEQ 'vox-app'
    if (-not $package.version) {
        throw 'cargo metadata の出力に vox-app の版がない'
    }
    return [string]$package.version
}

# あるものを消し、消せなかったファイルの名前を返す
function Remove-Files([string[]]$Paths) {
    foreach ($path in $Paths) {
        try {
            if ([System.IO.File]::Exists($path)) { [System.IO.File]::Delete($path) }
        } catch {
            [System.IO.Path]::GetFileName($path)
        }
    }
}

# DLL を読んで、読んだものの SHA-256 が一覧の値と合うことを確かめる。 ファイル名 → 中身 を返す。
# ビルドの後で読むと、その間に置き場所が変わっても気づけないので、確かめたものをそのまま持っておく
function Read-Dlls([string[]]$Paths) {
    $list = @([System.IO.File]::ReadAllText((Join-Path $root 'packaging/separator-dlls.json'), [System.Text.Encoding]::UTF8) | ConvertFrom-Json)
    $contents = [ordered]@{}
    foreach ($path in $Paths) {
        $name = [System.IO.Path]::GetFileName($path)
        $bytes = [System.IO.File]::ReadAllBytes($path)
        $hash = [System.Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
        if ($hash -cne ($list | Where-Object name -CEQ $name).sha256) {
            throw "読んだ $name の SHA-256 が、packaging/separator-dlls.json の値と合わない。 target/package-dlls を消してから、もう一度実行する"
        }
        $contents[$name] = $bytes
    }
    return $contents
}

function ConvertTo-TomlString([string]$Value) {
    return '"' + $Value.Replace('\', '\\').Replace('"', '\"') + '"'
}

# BOM 付きの UTF-8 と CRLF にする。 .md は、開くアプリが決まっていないパソコンで開けないので、.txt で入れる
function ConvertTo-PackagedText([string]$Text) {
    $encoding = [System.Text.UTF8Encoding]::new($true)
    $body = $Text.Replace("`r`n", "`n").Replace("`n", "`r`n")
    return , [byte[]]($encoding.GetPreamble() + $encoding.GetBytes($body))
}

function Add-ZipEntry([System.IO.Compression.ZipArchive]$Archive, [string]$EntryName, [byte[]]$Content) {
    $stream = $Archive.CreateEntry($EntryName, [System.IO.Compression.CompressionLevel]::Optimal).Open()
    try { $stream.Write($Content, 0, $Content.Length) } finally { $stream.Dispose() }
}

function Invoke-ReleaseBuild {
    $places = @(Get-PrivatePaths -Root $root)
    # 後の指定が効くので、広い場所から並べる。 置き換えは文字どおりの一致なので、\ と / の両方を渡す
    $flags = for ($i = 0; $i -lt $places.Count; $i++) {
        foreach ($from in $places[$i].Path, $places[$i].Path.Replace('\', '/')) {
            ConvertTo-TomlString "--remap-path-prefix=$from=$($remapNames[$i])"
        }
    }
    # --config の配列は .cargo/config.toml の配列とつながるので、静的リンクの設定も残る
    $config = "target.$target.rustflags=[$($flags -join ', ')]"
    # 依存のソースは CARGO_HOME の指定の表記のままコンパイルされるので、cargo が見る値も置き換える表記にする
    $previousCargoHome = $env:CARGO_HOME
    $env:CARGO_HOME = $places[1].Path
    try {
        cargo build --release -p vox-app -p vox-separator --locked --target $target --target-dir $targetDirectory --config $config
        $exitCode = $LASTEXITCODE
    } finally {
        $env:CARGO_HOME = $previousCargoHome
    }
    if ($exitCode -ne 0) {
        throw "cargo build が失敗した (exit $exitCode)。 上の cargo の出力を直してから、もう一度実行する"
    }
}

# cargo は、今いるフォルダから .cargo/config.toml と rust-toolchain.toml を読む
Push-Location -LiteralPath $root
try {
    try {
        $version = Get-AppVersion
    } catch {
        throw "$($_.Exception.Message)。 原因を直してから、もう一度実行する。 版が分からないので dist/ には触れていない。 残っている ZIP は今回のものではない"
    }
    $name = "utattemix-$version-windows-x64"
    $zipPath = Join-Path $distDirectory "$name.zip"
    $sumPath = "$zipPath.sha256"
    # 途中で止めても完成した名前で残らないように、別の名前で作ってから置く
    $zipPartial = "$zipPath.partial"
    $sumPartial = "$sumPath.partial"
    $outputs = $zipPath, $sumPath, $zipPartial, $sumPartial

    $succeeded = $false
    try {
        # 前のものを今回のものと取り違えないように、先に消す
        $locked = @(Remove-Files $outputs)
        if ($locked.Count -gt 0) {
            throw "古い $($locked -join '、') を消せない。 開いているアプリ (エクスプローラーや圧縮のアプリなど) を閉じてから、もう一度実行する"
        }

        foreach ($variable in 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS') {
            if (Test-Path -LiteralPath "env:$variable") {
                throw "環境変数 $variable がある。 .cargo/config.toml の静的リンクの設定が黙って外れるので、消して (Remove-Item Env:$variable) から、もう一度実行する"
            }
        }
        foreach ($source in $documents.Values) {
            $sourcePath = Join-Path $root $source
            if (-not [System.IO.File]::Exists($sourcePath)) {
                throw "元の文書 $source がない。 戻してから、もう一度実行する"
            }
            if ([string]::IsNullOrWhiteSpace([System.IO.File]::ReadAllText($sourcePath, [System.Text.Encoding]::UTF8))) {
                throw "元の文書 $source が空 (空白だけの場合を含む)。 中身を戻してから、もう一度実行する"
            }
        }

        # 取り寄せに失敗するときに長いビルドを待たせないように、ビルドの前に行う
        $dlls = Read-Dlls @(& (Join-Path $PSScriptRoot 'get-package-dlls.ps1'))

        Invoke-ReleaseBuild

        $exePaths = foreach ($executable in $executables) {
            $exePath = Join-Path $targetDirectory "$target/release/$executable"
            if (-not [System.IO.File]::Exists($exePath)) {
                throw "ビルドの後に $executable がない。 target/package を消してから、もう一度実行する"
            }
            $exePath
        }

        try {
            [void][System.IO.Directory]::CreateDirectory($distDirectory)
            $zipStream = [System.IO.File]::Open($zipPartial, [System.IO.FileMode]::CreateNew)
            try {
                # 日本語の名前を UTF-8 として記録する
                $archive = [System.IO.Compression.ZipArchive]::new($zipStream, [System.IO.Compression.ZipArchiveMode]::Create, $false, [System.Text.Encoding]::UTF8)
                try {
                    foreach ($path in $exePaths) {
                        Add-ZipEntry $archive "$name/$([System.IO.Path]::GetFileName($path))" ([System.IO.File]::ReadAllBytes($path))
                    }
                    foreach ($dllName in $dlls.Keys) {
                        Add-ZipEntry $archive "$name/$dllName" $dlls[$dllName]
                    }
                    foreach ($entryName in $documents.Keys) {
                        $text = [System.IO.File]::ReadAllText((Join-Path $root $documents[$entryName]), [System.Text.Encoding]::UTF8)
                        if ($documents[$entryName] -eq 'packaging/readme.txt') { $text = $text.Replace('{{VERSION}}', $version) }
                        Add-ZipEntry $archive "$name/$entryName" (ConvertTo-PackagedText $text)
                    }
                } finally {
                    $archive.Dispose()
                }
            } finally {
                $zipStream.Dispose()
            }

            $hash = (Get-FileHash -LiteralPath $zipPartial -Algorithm SHA256).Hash.ToLowerInvariant()
            [System.IO.File]::WriteAllText($sumPartial, "$hash  $name.zip`n", [System.Text.UTF8Encoding]::new($false))
            [System.IO.File]::Move($zipPartial, $zipPath)
            [System.IO.File]::Move($sumPartial, $sumPath)
        } catch {
            throw "dist/ に ZIP を作れない ($name.zip と $name.zip.sha256): $($_.Exception.Message) dist がファイルでないこと、空きがあること、書き込めることを確かめ、dist/ の同じ名前のものを消してから、もう一度実行する"
        }
        $succeeded = $true
    } finally {
        if (-not $succeeded) {
            $remaining = @(Remove-Files $outputs)
            if ($remaining.Count -gt 0) {
                Write-Warning "dist/ に残った $($remaining -join '、') は、今回のものではない"
            }
        }
    }
} finally {
    Pop-Location
}

Write-Output $zipPath
