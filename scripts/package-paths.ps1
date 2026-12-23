#Requires -Version 7
# 配布する実行ファイルに入れてはいけない 3 つの場所。
# build-package.ps1 (置き換える) と check-package.ps1 (探す) が、ドットで読み込んで使う。

# ファイルシステム上の表記 (大文字と小文字) にそろえた絶対パスを返す。 rustc の --remap-path-prefix は、
# ドライブの文字以外の大小を区別するためである。 ないところと調べられないところは、指定のままにする
function Get-ActualPath {
    param([Parameter(Mandatory)][string]$Path)

    $full = [System.IO.Path]::GetFullPath($Path)
    $actual = [System.IO.Path]::GetPathRoot($full)
    $segments = $full.Substring($actual.Length).Split('\', [System.StringSplitOptions]::RemoveEmptyEntries)
    if ($actual -match '\A[a-z]:') { $actual = $actual.Substring(0, 1).ToUpperInvariant() + $actual.Substring(1) }
    foreach ($segment in $segments) {
        $found = $null
        try {
            $found = [System.IO.Directory]::GetFileSystemEntries($actual, $segment) | Select-Object -First 1
        } catch {
            # 親がないか、一覧を読めない。 指定のままにする
        }
        $actual = if ($found) { $found } else { [System.IO.Path]::Combine($actual, $segment) }
    }
    return $actual
}

# Label と Path を持つ 3 つを、広い順 (ユーザーのフォルダ、CARGO_HOME、リポジトリのルート) に返す。
# Path は絶対パスで、区切りは \、末尾の区切りはなく、表記はファイルシステム上のものにそろえる
function Get-PrivatePaths {
    param([Parameter(Mandatory)][string]$Root)

    if ([string]::IsNullOrEmpty($env:USERPROFILE)) {
        throw '環境変数 USERPROFILE がない。 ユーザーのフォルダを設定してから、もう一度実行する'
    }
    $rootPath = Get-ActualPath $Root
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { [System.IO.Path]::Combine($env:USERPROFILE, '.cargo') }
    $places = [ordered]@{
        'ユーザーのフォルダ' = $env:USERPROFILE
        'CARGO_HOME'         = $cargoHome
        'リポジトリのルート' = $rootPath
    }
    foreach ($label in $places.Keys) {
        # 相対の指定は、cargo を呼ぶフォルダ (ルート) から見る
        $full = Get-ActualPath ([System.IO.Path]::GetFullPath($places[$label], $rootPath))
        [pscustomobject]@{ Label = $label; Path = [System.IO.Path]::TrimEndingDirectorySeparator($full) }
    }
}
