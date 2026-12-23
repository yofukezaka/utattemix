#Requires -Version 7
# 配布する実行ファイルに入れてはいけない 3 つの場所。
# build-package.ps1 (置き換える) と check-package.ps1 (探す) が、ドットで読み込んで使う。

# Label と Path を持つ 3 つを、広い順 (ユーザーのフォルダ、CARGO_HOME、リポジトリのルート) に返す。
# Path は絶対パスで、区切りは \、末尾の区切りはない
function Get-PrivatePaths {
    param([Parameter(Mandatory)][string]$Root)

    if ([string]::IsNullOrEmpty($env:USERPROFILE)) {
        throw '環境変数 USERPROFILE がない。 ユーザーのフォルダを設定してから、もう一度実行する'
    }
    $rootPath = [System.IO.Path]::GetFullPath($Root)
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { [System.IO.Path]::Combine($env:USERPROFILE, '.cargo') }
    $places = [ordered]@{
        'ユーザーのフォルダ' = $env:USERPROFILE
        'CARGO_HOME'         = $cargoHome
        'リポジトリのルート' = $rootPath
    }
    foreach ($label in $places.Keys) {
        # 相対の指定は、cargo を呼ぶフォルダ (ルート) から見る
        $full = [System.IO.Path]::GetFullPath($places[$label], $rootPath)
        [pscustomobject]@{ Label = $label; Path = [System.IO.Path]::TrimEndingDirectorySeparator($full) }
    }
}
