#Requires -Version 7
# 今いるフォルダのワークスペースの版と、付けるタグを照合する。
# PowerShell 7 で `pwsh scripts/check-release-version.ps1 [-Tag <タグ>]` として実行する。
# タグを省くと、タグとの一致だけを省く。 空の文字を渡したときは、省いたとみなさず失敗する。
# ワークフローからタグを渡すときは、必ず `-Tag` を付ける。 子のプロセスに、位置の引数で $null (空の環境変数など) を
# 渡すと、PowerShell が引数を落とすので、このスクリプトは省いたときと見分けられず、合格する。 -Tag を付ければ失敗する。
#
# 出力: 合格なら版 (v を付けない) だけを 1 行で出して終了コード 0。
# 違えば、何が違うかとすることを標準エラーに出して終了コード 1。 Cargo.lock は書き換えない。

[CmdletBinding()]
param([string]$Tag)

$ErrorActionPreference = 'Stop'
# cargo の失敗は終了コードで見て、することを添えて知らせる
$PSNativeCommandUseErrorActionPreference = $false

# 版を返す。 合わないものがあれば、その内容を例外にする
function Get-ReleaseVersion([bool]$HasTag) {
    if ($HasTag -and $Tag.Length -eq 0) {
        throw 'タグが空の文字である。 タグを指定するか、-Tag を省く'
    }

    # --no-deps を付けると Cargo.lock のずれを見ないので、付けない
    $json = cargo metadata --locked --format-version 1
    if ($LASTEXITCODE -ne 0) {
        throw "cargo metadata --locked が失敗した (exit $LASTEXITCODE)。 上の cargo の文を確かめる。 Cargo.lock が版とずれているときは、cargo update --workspace で直してコミットする"
    }
    $metadata = ($json -join "`n") | ConvertFrom-Json
    $crates = @($metadata.packages | Where-Object { $_.id -cin $metadata.workspace_members })

    $versions = @($crates | Group-Object version -CaseSensitive)
    if ($versions.Count -ne 1) {
        $found = @($versions | ForEach-Object { "$($_.Name) ($(@($_.Group.name | Sort-Object) -join '、'))" }) -join '、'
        throw "クレートの版がそろっていない: $found。 各クレートの Cargo.toml を version.workspace = true にする"
    }
    $version = $versions[0].Name
    if ($version -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z') {
        throw "版 '$version' が <メジャー>.<マイナー>.<パッチ> の形でない。 ルートの Cargo.toml の [workspace.package] の version を直す"
    }
    # -ceq は文化に従う比較で、幅のない文字などを無視するので、使わない
    if ($HasTag -and -not [string]::Equals($Tag, "v$version", [System.StringComparison]::Ordinal)) {
        throw "タグ '$Tag' が版と合わない。 版は $version なので、付けるタグは v$version。 タグか版を直す"
    }
    return $version
}

# cargo の出力を読むことと、標準エラーの日本語を書くことのために、実行の間だけ UTF-8 にする
$previousEncoding = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    try {
        Write-Output (Get-ReleaseVersion $PSBoundParameters.ContainsKey('Tag'))
    } catch {
        [Console]::Error.WriteLine($_.Exception.Message)
        exit 1
    }
} finally {
    [Console]::OutputEncoding = $previousEncoding
}
exit 0
