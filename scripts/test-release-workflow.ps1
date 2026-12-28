#Requires -Version 7
# .github/workflows/release.yml、ci.yml、main.yml を確かめる。
# PowerShell 7 で `pwsh scripts/test-release-workflow.ps1` として実行する。 git と Git Bash と cargo が要る。
# ネットは使わない。 GitHub の上でワークフローは動かさず、本物の gh も呼ばない。
#
# Y1〜Y10 と Y12 は、YAML を読んで構造を確かめる。
# Y11 は、cargo metadata で、CI のどのジョブでも流れないテストがないことを確かめる。
# Y13 は、CI が動かない範囲と、判定が文書とみなす範囲がそろうことを確かめる。
# S1〜S7 は、verify と package のジョブの pwsh の段を取り出し、作り物のスクリプトで動かす。
# D1〜D11 は、draft のジョブの bash の段を取り出し、偽の gh と偽の sleep で動かす。
#
# 出力: 1 件ごとに `Y1 ok` か `Y1 NG: 理由`。 1 つでも NG なら終了コード 1。

param(
    # 確かめるワークフロー。 一時的に書き換えた版を確かめるときに変える
    [string]$WorkflowPath,
    [string]$CiPath,
    [string]$MainPath,
    [string]$DecidePath,
    [string]$ManifestPath
)

$ErrorActionPreference = 'Stop'

$repositoryRoot = Split-Path -Parent $PSScriptRoot
if (-not $WorkflowPath) { $WorkflowPath = Join-Path $repositoryRoot '.github/workflows/release.yml' }
if (-not $CiPath) { $CiPath = Join-Path $repositoryRoot '.github/workflows/ci.yml' }
if (-not $MainPath) { $MainPath = Join-Path $repositoryRoot '.github/workflows/main.yml' }
if (-not $DecidePath) { $DecidePath = Join-Path $repositoryRoot 'scripts/decide-main-ci.ps1' }
if (-not $ManifestPath) { $ManifestPath = Join-Path $repositoryRoot 'Cargo.toml' }
# 自分で作るフォルダ。 最後に消すのはこのフォルダだけ
$workDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('utattemix-workflow-test-' + [guid]::NewGuid().ToString('N'))
$utf8 = [System.Text.UTF8Encoding]::new($false)
$script:failureCount = 0

$repository = 'example/utattemix'
$tag = 'v0.0.1'
$version = '0.0.1'
$zipName = 'utattemix-0.0.1-windows-x64.zip'
$sumName = 'utattemix-0.0.1-windows-x64.zip.sha256'
$bot = 'github-actions[bot]'
# draft の段が一覧から取り出すもの。 偽の gh は、この式のときだけ答え、この順の列を返す
$listFilter = '.[] | [.id, .tag_name, .draft, .author.login, .html_url, ([.assets[] | select(.state == "uploaded") | .name] | sort | join(" "))] | @tsv'

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Assert-Equal([string]$Expected, [string]$Actual, [string]$Message) {
    Assert-True ($Expected -ceq $Actual) "$Message (期待: $Expected / 実際: $Actual)"
}

function Assert-Contains([string]$Text, [string]$Part, [string]$Message) {
    Assert-True ($Text.Contains($Part, [System.StringComparison]::Ordinal)) "$Message (含まれない: $Part)"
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

function Set-TextFile([string]$Path, [string]$Content) {
    [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($Path))
    [System.IO.File]::WriteAllText($Path, $Content, $utf8)
}

# --- YAML の読み取り。 この 2 つのワークフローで使う書き方だけを扱い、ほかは失敗にする ---

function ConvertFrom-SimpleYaml([string]$Text) {
    $script:yamlLines = $Text.Replace("`r`n", "`n").Split("`n")
    $script:yamlIndex = 0
    $node = Read-YamlNode
    Assert-True ($null -eq (Get-YamlLine)) "YAML を最後まで読めない: $($script:yamlLines[$script:yamlIndex])"
    return $node
}

# 次の意味のある行。 空行とコメントの行は飛ばす
function Get-YamlLine {
    while ($script:yamlIndex -lt $script:yamlLines.Count) {
        $line = $script:yamlLines[$script:yamlIndex]
        $trimmed = $line.TrimStart()
        if ($trimmed -and -not $trimmed.StartsWith('#')) {
            return @{ Indent = $line.Length - $trimmed.Length; Text = $trimmed.TrimEnd() }
        }
        $script:yamlIndex++
    }
    return $null
}

function Read-YamlNode {
    $first = Get-YamlLine
    if ($first.Text -ceq '-' -or $first.Text.StartsWith('- ')) {
        return , (Read-YamlSequence $first.Indent)
    }
    return Read-YamlMapping $first.Indent
}

function Read-YamlSequence([int]$Indent) {
    $items = [System.Collections.Generic.List[object]]::new()
    while (($line = Get-YamlLine) -and $line.Indent -eq $Indent -and $line.Text.StartsWith('- ')) {
        $rest = $line.Text.Substring(2)
        if ($rest -cmatch '^[A-Za-z0-9_-]+:( |$)') {
            $script:yamlLines[$script:yamlIndex] = (' ' * ($Indent + 2)) + $rest
            $items.Add((Read-YamlMapping ($Indent + 2)))
        } else {
            $script:yamlIndex++
            $items.Add((ConvertFrom-YamlScalar $rest))
        }
    }
    return , $items.ToArray()
}

function Read-YamlMapping([int]$Indent) {
    $map = [ordered]@{}
    while (($line = Get-YamlLine) -and $line.Indent -eq $Indent) {
        Assert-True ($line.Text -cmatch '^([A-Za-z0-9_.-]+):(?: +(.*))?$') "YAML の行が読めない: $($line.Text)"
        $key = $Matches[1]
        $rest = [string]$Matches[2]
        Assert-True (-not $map.Contains($key)) "YAML のキーが重なる: $key"
        $script:yamlIndex++
        if ($rest -ceq '|') {
            $map[$key] = Read-YamlBlockText $Indent
        } elseif ($rest -eq '' -or $rest.StartsWith('#')) {
            $next = Get-YamlLine
            $map[$key] = if ($next -and $next.Indent -gt $Indent) { Read-YamlNode } else { $null }
        } else {
            $map[$key] = ConvertFrom-YamlScalar $rest
        }
    }
    return $map
}

function Read-YamlBlockText([int]$ParentIndent) {
    $body = [System.Collections.Generic.List[string]]::new()
    $blockIndent = -1
    while ($script:yamlIndex -lt $script:yamlLines.Count) {
        $line = $script:yamlLines[$script:yamlIndex]
        $length = $line.Length - $line.TrimStart().Length
        if ($line.Trim()) {
            if ($length -le $ParentIndent) { break }
            if ($blockIndent -lt 0) { $blockIndent = $length }
            $body.Add($line.Substring($blockIndent))
        } else {
            $body.Add('')
        }
        $script:yamlIndex++
    }
    return ($body -join "`n").TrimEnd("`n") + "`n"
}

function ConvertFrom-YamlScalar([string]$Value) {
    if ($Value -cmatch "^'([^']*)'\s*(#.*)?$" -or $Value -cmatch '^"([^"\\]*)"\s*(#.*)?$') { return $Matches[1] }
    $plain = ($Value -creplace '\s+#.*$', '').Trim()
    Assert-True ($plain -cnotmatch '^[&*{>|''"]') "YAML の値の書き方を扱えない: $Value"
    if ($plain -cmatch '^\[(.*)\]$') {
        return , @($Matches[1].Split(',') | ForEach-Object { ConvertFrom-YamlScalar $_.Trim() })
    }
    return $plain
}

function Read-Workflow([string]$Path) {
    Assert-True ([System.IO.File]::Exists($Path)) "ワークフローがない: $([System.IO.Path]::GetFileName($Path))"
    return ConvertFrom-SimpleYaml ([System.IO.File]::ReadAllText($Path, $utf8))
}

function Get-Job($Workflow, [string]$Id) {
    Assert-True ($Workflow.jobs.Contains($Id)) "ジョブ $Id がない"
    return $Workflow.jobs[$Id]
}

function Get-RunStep($Workflow, [string]$JobId, [string]$Part) {
    $found = @((Get-Job $Workflow $JobId).steps | Where-Object { $_.run -and $_.run.Contains($Part) })
    Assert-True ($found.Count -eq 1) "ジョブ $JobId に、$Part を含む run の段が $($found.Count) 個ある"
    return $found[0]
}

function ConvertTo-KeyValueText($Map) {
    if ($null -eq $Map) { return '' }
    return (@($Map.Keys | Sort-Object | ForEach-Object { "$_=$($Map[$_] -join ',')" }) -join '; ')
}

# 持っているキーの一覧。 env と with は中のキーも、uses は呼ぶものも並べる
function Get-Shape($Map) {
    $parts = foreach ($key in $Map.Keys) {
        if ($key -cin 'env', 'with') { "$key($(@($Map[$key].Keys | Sort-Object) -join ' '))" }
        elseif ($key -ceq 'uses') { "uses=$($Map[$key])" }
        else { $key }
    }
    return @($parts | Sort-Object) -join ','
}

# 段の中身の全部を、キーと値を並べた 1 つの文にする。 env と with は中も並べる
function ConvertTo-StepText($Step) {
    $parts = foreach ($key in $Step.Keys | Sort-Object) {
        if ($Step[$key] -is [System.Collections.IDictionary]) { "$key={$(ConvertTo-KeyValueText $Step[$key])}" }
        else { "$key=$($Step[$key])" }
    }
    return $parts -join '; '
}

function Assert-Steps($Job, [string[]]$Expected, [string]$JobId) {
    $actual = @($Job.steps | ForEach-Object { ConvertTo-StepText $_ })
    for ($i = 0; $i -lt [System.Math]::Max($actual.Count, $Expected.Count); $i++) {
        Assert-Equal $Expected[$i] $actual[$i] "$JobId の $($i + 1) 番目の段"
    }
}

# 段の env の ${{ 名前 }} を、$Context の値に置き換える
function Resolve-StepEnvironment($Step, [System.Collections.IDictionary]$Context) {
    $resolved = @{}
    if ($null -eq $Step.env) { return $resolved }
    foreach ($name in $Step.env.Keys) {
        $value = [string]$Step.env[$name]
        if ($value -cmatch '^\$\{\{ (.+) \}\}$') {
            Assert-True ($Context.Contains($Matches[1])) "env の $name が、テストにない式を使う: $value"
            $value = $Context[$Matches[1]]
        }
        $resolved[$name] = $value
    }
    return $resolved
}

function Invoke-Process([string]$FileName, [string[]]$Arguments, [string]$WorkingDirectory, [System.Collections.IDictionary]$Environment) {
    $info = [System.Diagnostics.ProcessStartInfo]::new($FileName)
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $info.WorkingDirectory = $WorkingDirectory
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = $utf8
    $info.StandardErrorEncoding = $utf8
    # 呼んだ側のトークンと設定を渡さない。 万一、本物の gh が呼ばれても、何もできないようにする
    foreach ($name in 'GH_TOKEN', 'GITHUB_TOKEN', 'GH_ENTERPRISE_TOKEN', 'GITHUB_ENTERPRISE_TOKEN', 'GH_REPO') {
        [void]$info.Environment.Remove($name)
    }
    $info.Environment['GH_HOST'] = 'fake-gh.invalid'
    $info.Environment['GH_CONFIG_DIR'] = Join-Path $workDirectory 'empty-gh-config'
    foreach ($name in $Environment.Keys) { $info.Environment[$name] = [string]$Environment[$name] }
    $process = [System.Diagnostics.Process]::Start($info)
    $standardOutput = $process.StandardOutput.ReadToEndAsync()
    $standardError = $process.StandardError.ReadToEndAsync()
    $process.WaitForExit()
    return @{ Code = $process.ExitCode; Output = $standardOutput.Result + $standardError.Result; StandardOutput = $standardOutput.Result }
}

# --- verify と package の pwsh の段 ---

# 作り物のスクリプトを置いたフォルダ。 呼ばれた引数を calls.txt に足し、FAIL の名前のスクリプトは失敗する
function New-StepFixture([string]$Name) {
    $root = Join-Path $workDirectory "steps/$Name"
    $stub = @'
$name = [System.IO.Path]::GetFileNameWithoutExtension($PSCommandPath)
Add-Content -LiteralPath calls.txt -Value (@($name) + @($args | ForEach-Object { "[$_]" }) -join ' ')
if ($env:FAIL -eq $name) { [Console]::Error.WriteLine("$name は失敗した"); exit 1 }
'@
    foreach ($script in 'check-release-version', 'changelog-entry', 'build-package', 'check-package') {
        Set-TextFile (Join-Path $root "scripts/$script.ps1") $stub
    }
    Add-Content -LiteralPath (Join-Path $root 'scripts/check-release-version.ps1') -Value "'0.0.1'"
    Add-Content -LiteralPath (Join-Path $root 'scripts/changelog-entry.ps1') -Value @'
$out = [Console]::OpenStandardOutput()
$bytes = [System.IO.File]::ReadAllBytes('CHANGELOG.md')
$out.Write($bytes, 0, $bytes.Length)
$out.Flush()
'@
    return $root
}

# GitHub の pwsh の段と同じように、前後に文を足して流す
function Invoke-PwshStep([string]$Root, $Step, [System.Collections.IDictionary]$Context, [System.Collections.IDictionary]$Environment = @{}) {
    Assert-Equal 'pwsh' $Step.shell 'pwsh で流す段の shell'
    $script = "`$ErrorActionPreference = 'stop'`n" + $Step.run +
        "`nif ((Test-Path -LiteralPath variable:\LASTEXITCODE)) { exit `$LASTEXITCODE }`n"
    Set-TextFile (Join-Path $Root 'step.ps1') $script
    $variables = Resolve-StepEnvironment $Step $Context
    $variables['GITHUB_OUTPUT'] = Join-Path $Root 'output.txt'
    foreach ($name in $Environment.Keys) { $variables[$name] = $Environment[$name] }
    Set-TextFile $variables['GITHUB_OUTPUT'] ''
    $result = Invoke-Process ([System.Environment]::ProcessPath) @('-NoProfile', '-NonInteractive', '-command', ". './step.ps1'") $Root $variables
    $calls = Join-Path $Root 'calls.txt'
    $result.Calls = if ([System.IO.File]::Exists($calls)) { @([System.IO.File]::ReadAllLines($calls)) -join "`n" } else { '' }
    $result.StepOutput = [System.IO.File]::ReadAllText($variables['GITHUB_OUTPUT']).Trim()
    return $result
}

# --- draft の bash の段 ---

# 偽の gh。 リリースは releases.tsv に、呼ばれた引数は calls/ に置く。
# releases.tsv の列: ページ、何回目の一覧から見えるか、id、タグ、下書きか、作った人、URL、付いたファイル
$fakeGh = @'
#!/usr/bin/env bash
set -u
if [[ ${1-} == --fake-probe ]]; then echo fake-gh; exit 0; fi
# 本物の gh と同じく、GitHub の上ではトークンがないと何もできない
if [[ -z ${GH_TOKEN-} ]]; then echo 'gh: GH_TOKEN がない' >&2; exit 4; fi
state=$(cygpath -u "$FAKE_STATE")
count() {
  local n=0
  [[ -f $state/$1 ]] && read -r n < "$state/$1"
  echo $((n + 1)) > "$state/$1"
  echo $((n + 1))
}
call=$(count call-count)
printf '%s\n' "$@" > "$state/calls/$(printf '%03d' "$call")"

add_release() { # 見えるまでの一覧の回数、id、タグ、下書きか、作った人、付いたファイル
  local listed=0
  [[ -f $state/list-count ]] && read -r listed < "$state/list-count"
  printf '1\t%s\t%s\t%s\t%s\t%s\thttps://example.invalid/releases/%s\t%s\n' \
    "$((listed + 1 + $1))" "$2" "$3" "$4" "$5" "$2" "$6" >> "$state/releases.tsv"
}

case "${1-} ${2-}" in
  'api --paginate' | 'api repos/'*)
    paginate=0
    shift
    if [[ $1 == --paginate ]]; then paginate=1; shift; fi
    url=$1
    if [[ $url != "repos/$GH_REPO/releases?per_page=100" || ${2-} != --jq || ${3-} != "$FAKE_FILTER" || $# != 3 ]]; then
      echo "偽の gh: 知らない一覧の呼び方: $*" >&2; exit 99
    fi
    n=$(count list-count)
    if [[ ,${FAKE_LIST_FAIL-}, == *,"$n",* ]]; then echo 'gh: HTTP 502' >&2; exit 1; fi
    while IFS=$'\t' read -r page from rest; do
      ((n >= from)) || continue
      if ((page > 1 && !paginate)); then continue; fi
      if ((page > 1)) && [[ ${FAKE_PAGE_FAIL-} == 1 ]]; then echo 'gh: HTTP 502' >&2; exit 1; fi
      printf '%s\n' "$rest"
    done < "$state/releases.tsv"
    ;;
  'api -X')
    if [[ $3 != DELETE || $4 != "repos/$GH_REPO/releases/"* || $# != 4 ]]; then
      echo "偽の gh: 知らない api の呼び方: $*" >&2; exit 99
    fi
    id=${4##*/}
    if [[ ${FAKE_DELETE_FAIL-} == 1 ]]; then echo 'gh: HTTP 500' >&2; exit 1; fi
    found=0
    : > "$state/releases.new"
    while IFS= read -r line; do
      IFS=$'\t' read -r _ _ current _ <<< "$line"
      if [[ $current == "$id" ]]; then found=1; else printf '%s\n' "$line" >> "$state/releases.new"; fi
    done < "$state/releases.tsv"
    mv "$state/releases.new" "$state/releases.tsv"
    if ((!found)); then echo 'gh: HTTP 404' >&2; exit 1; fi
    echo "$id" >> "$state/deleted"
    ;;
  'release create')
    shift 2
    tag=$1; shift
    draft=false; verify=0; title=''; notes=''; files=()
    while (($#)); do
      case $1 in
        --draft) draft=true ;;
        --verify-tag) verify=1 ;;
        --title) title=$2; shift ;;
        --notes-file) notes=$2; shift ;;
        -*) echo "偽の gh: 知らない指定: $1" >&2; exit 99 ;;
        *) files+=("$1") ;;
      esac
      shift
    done
    names=''
    for file in "${files[@]}"; do
      [[ -f $file ]] || { echo "偽の gh: ファイルがない: $file" >&2; exit 1; }
      names+="${names:+ }${file##*/}"
    done
    cp "$notes" "$state/body"
    printf '%s\n' "$tag" "$draft" "$verify" "$title" "$names" > "$state/created"
    mode=${FAKE_CREATE-ok}
    lag=${FAKE_LAG-0}
    if [[ -n ${FAKE_OTHER_DRAFT-} ]]; then add_release 0 500 "$tag" true someone ''; fi
    if [[ -n ${FAKE_RETAG-} ]]; then
      sed -i "s/\t900\tv0\.0\.9\t/\t900\t$tag\t/" "$state/releases.tsv"
    fi
    case $mode in
      ok) add_release "$lag" 1000 "$tag" "$draft" 'github-actions[bot]' "$names" ;;
      one-asset) add_release "$lag" 1000 "$tag" "$draft" 'github-actions[bot]' "${names%% *}" ;;
      published) add_release "$lag" 1000 "$tag" false 'github-actions[bot]' "$names" ;;
      upload-fail-keep)
        # 下書きを指定すると、gh はファイルを付けるのに失敗しても下書きを消さない
        add_release "$lag" 1000 "$tag" "$draft" 'github-actions[bot]' "${names%% *}"
        echo 'gh: upload failed' >&2; exit 1 ;;
      upload-fail-delete) echo 'gh: upload failed' >&2; exit 1 ;;
    esac
    echo "https://example.invalid/releases/tag/untagged-1000"
    ;;
  *)
    echo "偽の gh: 知らない呼び方: $*" >&2; exit 99
    ;;
esac
'@

$fakeSleep = @'
#!/usr/bin/env bash
echo "$1" >> "$(cygpath -u "$FAKE_STATE")/sleeps"
'@

# 本物の gh に届かないように、偽の gh が先に見つかることを確かめてから段を流す
$launcher = @'
set -u
# PowerShell から起動すると、/usr/bin が PATH になく cygpath が見つからないことがある
export PATH="/usr/bin:$PATH"
fake=$(cygpath -u "$FAKE_BIN")
export PATH="$fake:/usr/bin:$PATH"
if [[ $(command -v gh) != "$fake/gh" || $(command -v sleep) != "$fake/sleep" || $(gh --fake-probe) != fake-gh ]]; then
  echo '偽の gh が先頭にないので、段を流さない'
  exit 97
fi
exec bash --noprofile --norc -eo pipefail ./step.sh
'@

# 一覧にすでにあるリリース
function New-Release([string]$Id, [string]$Tag, [string]$Draft = 'true', [string]$Author = 'someone', [int]$Page = 1) {
    return "$Page`t1`t$Id`t$Tag`t$Draft`t$Author`thttps://example.invalid/releases/$Id`t"
}

# draft のジョブの成果物と、偽の gh の状態を用意する。 置き場所は download-artifact の指定から取る
function New-DraftFixture([string]$Name, [string[]]$Releases = @(), [string]$Body = "- 変更点`n") {
    $workflow = Read-Workflow $WorkflowPath
    $steps = @((Get-Job $workflow 'draft').steps)
    $root = Join-Path $workDirectory "draft/$Name/work"
    $state = Join-Path $workDirectory "draft/$Name/state"
    [void][System.IO.Directory]::CreateDirectory($root)
    [void][System.IO.Directory]::CreateDirectory((Join-Path $state 'calls'))
    $directories = @{}
    foreach ($artifact in 'changelog', 'package') {
        $download = @($steps | Where-Object { $_.uses -like 'actions/download-artifact@*' -and $_.with.name -ceq $artifact })
        Assert-True ($download.Count -eq 1) "成果物 $artifact をダウンロードする段がない"
        $directories[$artifact] = Join-Path $root $download[0].with.path
    }
    $notes = Join-Path $directories['changelog'] 'changelog.md'
    Set-TextFile $notes $Body
    $zip = Join-Path $directories['package'] $zipName
    Set-TextFile $zip 'fake zip'
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-TextFile (Join-Path $directories['package'] $sumName) "$hash  $zipName`n"
    Set-TextFile (Join-Path $state 'releases.tsv') (@($Releases | ForEach-Object { "$_`n" }) -join '')
    $run = @($steps | Where-Object { $_.run })
    Assert-True ($run.Count -eq 1) "draft のジョブの run の段が $($run.Count) 個ある"
    return @{ Root = $root; State = $state; Step = $run[0]; Notes = $notes; Zip = $zip; Sum = Join-Path $directories['package'] $sumName }
}

function Invoke-Draft($Fixture, [System.Collections.IDictionary]$Environment = @{}) {
    Assert-Equal 'bash' $Fixture.Step.shell 'draft の段の shell'
    Set-TextFile (Join-Path $Fixture.Root 'step.sh') $Fixture.Step.run
    $context = @{ 'github.token' = 'fake-token-for-test'; 'github.repository' = $repository; 'github.ref_name' = $tag; 'needs.verify.outputs.version' = $version }
    $variables = Resolve-StepEnvironment $Fixture.Step $context
    $variables['FAKE_BIN'] = Join-Path $workDirectory 'fake-bin'
    $variables['FAKE_STATE'] = $Fixture.State
    $variables['FAKE_FILTER'] = $listFilter
    foreach ($name in $Environment.Keys) { $variables[$name] = $Environment[$name] }
    $result = Invoke-Process $script:bash @('--noprofile', '--norc', (Join-Path $workDirectory 'launch.sh').Replace('\', '/')) $Fixture.Root $variables
    Assert-True ($result.Code -ne 97) $result.Output
    Assert-True (-not $result.Output.Contains('偽の gh:')) "偽の gh が知らない呼び方がある: $($result.Output)"
    $calls = @(Get-ChildItem -LiteralPath (Join-Path $Fixture.State 'calls') | Sort-Object Name |
        ForEach-Object { @([System.IO.File]::ReadAllLines($_.FullName)) -join ' ' })
    $result.Calls = $calls
    $result.Creates = @($calls | Where-Object { $_.StartsWith('release create ') }).Count
    $result.Lists = @($calls | Where-Object { $_.StartsWith('api --paginate ') }).Count
    $deleted = Join-Path $Fixture.State 'deleted'
    $result.Deleted = if ([System.IO.File]::Exists($deleted)) { @([System.IO.File]::ReadAllLines($deleted)) -join ',' } else { '' }
    $result.Remaining = @([System.IO.File]::ReadAllLines((Join-Path $Fixture.State 'releases.tsv')) |
        ForEach-Object { $_.Split("`t")[2] }) -join ','
    return $result
}

function Assert-Success($Result) {
    Assert-True ($Result.Code -eq 0) "成功するはずが終了コード $($Result.Code): $($Result.Output)"
}

function Assert-Failure($Result) {
    Assert-True ($Result.Code -ne 0) "失敗するはずが終了コード 0: $($Result.Output)"
}

# 何も作らず、消さずに失敗する
function Assert-Untouched($Result, [string]$Remaining) {
    Assert-Failure $Result
    Assert-True ($Result.Creates -eq 0) "作成を呼んでいる: $($Result.Output)"
    Assert-Equal '' $Result.Deleted '消したリリース'
    Assert-True (-not (@($Result.Calls) -match ' -X ')) "api で変える呼び出しがある: $($Result.Calls -join ' | ')"
    Assert-Equal $Remaining $Result.Remaining '残るリリース'
}

try {
    [void][System.IO.Directory]::CreateDirectory($workDirectory)
    $gitRoot = [System.IO.Path]::GetFullPath((Join-Path (git --exec-path) '../../..'))
    $script:bash = Join-Path $gitRoot 'usr/bin/bash.exe'
    Assert-True ([System.IO.File]::Exists($script:bash)) 'Git Bash (usr/bin/bash.exe) が見つからない'
    Set-TextFile (Join-Path $workDirectory 'fake-bin/gh') $fakeGh.Replace("`r`n", "`n")
    Set-TextFile (Join-Path $workDirectory 'fake-bin/sleep') $fakeSleep.Replace("`r`n", "`n")
    Set-TextFile (Join-Path $workDirectory 'launch.sh') $launcher.Replace("`r`n", "`n")

    Invoke-Case 'Y1' {
        $on = (Read-Workflow $WorkflowPath).on
        Assert-Equal 'push,workflow_dispatch' (@($on.Keys | Sort-Object) -join ',') 'きっかけ'
        Assert-Equal 'tags=v*' (ConvertTo-KeyValueText $on.push) 'push の条件'
        Assert-Equal '' (ConvertTo-KeyValueText $on.workflow_dispatch) '手での実行の指定'
    }

    Invoke-Case 'Y2' {
        $workflow = Read-Workflow $WorkflowPath
        Assert-Equal 'contents=read' (ConvertTo-KeyValueText $workflow.permissions) '全体の権限'
        Assert-Equal 'check,draft,package,verify' (@($workflow.jobs.Keys | Sort-Object) -join ',') 'ジョブ'
        foreach ($id in 'verify', 'check', 'package') {
            Assert-Equal 'contents=read' (ConvertTo-KeyValueText (Get-Job $workflow $id).permissions) "$id の権限"
        }
        Assert-Equal 'contents=write' (ConvertTo-KeyValueText (Get-Job $workflow 'draft').permissions) 'draft の権限'
    }

    Invoke-Case 'Y3' {
        $steps = @((Get-Job (Read-Workflow $WorkflowPath) 'draft').steps)
        $uses = @($steps | Where-Object { $_.uses } | ForEach-Object { $_.uses })
        Assert-Equal 'actions/download-artifact@v8,actions/download-artifact@v8' ($uses -join ',') 'draft のアクション'
        foreach ($step in $steps | Where-Object { $_.run }) {
            Assert-True (-not $step.run.Contains('scripts/')) 'draft の段が、リポジトリのスクリプトを呼ぶ'
        }
    }

    Invoke-Case 'Y4' {
        $workflow = Read-Workflow $WorkflowPath
        Assert-Equal 'verify' (@((Get-Job $workflow 'check').needs) -join ',') 'check が待つもの'
        Assert-Equal './.github/workflows/ci.yml' (Get-Job $workflow 'check').uses 'check が呼ぶもの'
        Assert-Equal 'verify' (@((Get-Job $workflow 'package').needs) -join ',') 'package が待つもの'
        Assert-Equal 'check,package,verify' (@((Get-Job $workflow 'draft').needs | Sort-Object) -join ',') 'draft が待つもの'
        Assert-Equal "github.event_name == 'push'" (Get-Job $workflow 'draft').if 'draft の条件'
        foreach ($id in 'verify', 'check', 'package') {
            Assert-True ($null -eq (Get-Job $workflow $id).if) "$id に条件がある"
        }
    }

    Invoke-Case 'Y5' {
        $workflow = Read-Workflow $WorkflowPath
        $uses = @($workflow.jobs.Values | ForEach-Object { $_.steps } | Where-Object { $_.uses } | ForEach-Object { $_.uses })
        Assert-Equal 'actions/checkout@v7,actions/download-artifact@v8,actions/upload-artifact@v7' `
            (@($uses | Sort-Object -Unique) -join ',') '使うアクション'
        $options = @($workflow.jobs.Values | ForEach-Object { $_.steps } | Where-Object { $_.with } | ForEach-Object { $_.with.Keys })
        Assert-True (-not ($options -match 'cache')) "キャッシュの指定がある: $($options -join ',')"
    }

    Invoke-Case 'Y6' {
        $ci = Read-Workflow $CiPath
        Assert-Equal 'pull_request,workflow_call' (@($ci.on.Keys | Sort-Object) -join ',') 'ci.yml のきっかけ'
        Assert-Equal '' (ConvertTo-KeyValueText $ci.on.workflow_call) 'workflow_call の指定'
        Assert-Equal 'branches=main; paths-ignore=docs/**,**/*.md,.claude/**' (ConvertTo-KeyValueText $ci.on.pull_request) 'ci.yml の pull_request の条件'
        Assert-Equal ('cancel-in-progress=${{ github.event_name == ''pull_request'' }}; ' +
            'group=${{ github.workflow }}-${{ github.event.pull_request.number || github.run_id }}') `
            (ConvertTo-KeyValueText $ci.concurrency) 'ci.yml の concurrency'
        foreach ($owner in @($ci) + @($ci.jobs.Values)) {
            $permissions = $owner.permissions
            $values = if ($permissions -is [System.Collections.IDictionary]) { $permissions.Values } else { $permissions }
            Assert-True (-not (@($values) -match 'write')) 'ci.yml が書き込みを求めている'
        }

        $release = Read-Workflow $WorkflowPath
        Assert-Equal 'release-tag-${{ github.ref }}' $release.concurrency.group 'release.yml の concurrency の名前'
        Assert-Equal 'false' $release.concurrency['cancel-in-progress'] '動いている実行を止めないこと'
        # 呼ばれた ci.yml の github.workflow は、呼び出し側の名前になる。 大小の違いは区別されない
        $ciGroup = "$($release.name)-123456"
        foreach ($ref in 'refs/tags/v0.0.1', 'refs/heads/main') {
            Assert-True ($ciGroup -ine "release-tag-$ref") "concurrency の名前が重なる: $ciGroup"
        }
    }

    Invoke-Case 'Y7' {
        $workflow = Read-Workflow $WorkflowPath
        foreach ($step in $workflow.jobs.Values | ForEach-Object { $_.steps } | Where-Object { $_.run }) {
            Assert-True (-not $step.run.Contains('${{')) "run に式を埋め込んでいる: $($step.run)"
        }
        $text = [System.IO.File]::ReadAllText($WorkflowPath, $utf8)
        foreach ($pattern in '--draft=false', 'release edit', 'release upload', 'release delete', '--cleanup-tag', '\bPATCH\b', 'git/refs') {
            Assert-True ($text -notmatch $pattern) "公開やタグを変える書き方がある: $pattern"
        }
    }

    Invoke-Case 'Y8' {
        $workflow = Read-Workflow $WorkflowPath
        foreach ($expected in @('verify', 'windows-latest', '10'), @('package', 'windows-latest', '30'), @('draft', 'ubuntu-latest', '10')) {
            $job = Get-Job $workflow $expected[0]
            Assert-Equal $expected[1] $job['runs-on'] "$($expected[0]) の実行環境"
            Assert-Equal $expected[2] $job['timeout-minutes'] "$($expected[0]) の時間の上限"
        }
        $uploads = @($workflow.jobs.Values | ForEach-Object { $_.steps } | Where-Object { $_.uses -like 'actions/upload-artifact@*' })
        Assert-Equal 'changelog,package' (@($uploads | ForEach-Object { $_.with.name }) -join ',') '成果物の名前'
        foreach ($upload in $uploads) {
            Assert-Equal '14' $upload.with['retention-days'] '残す日数'
            Assert-Equal 'true' $upload.with.overwrite '上書き'
            Assert-Equal 'error' $upload.with['if-no-files-found'] 'ファイルがないとき'
        }
        # 手での実行では、CHANGELOG の項目がなくても動く
        foreach ($step in (Get-RunStep $workflow 'verify' 'changelog-entry.ps1'), $uploads[0]) {
            Assert-Equal "github.event_name == 'push'" $step.if '変更点の段の条件'
        }
        Assert-Equal 'version' (Get-RunStep $workflow 'verify' 'check-release-version.ps1').id '版を照合する段の id'
        Assert-Equal '${{ steps.version.outputs.version }}' (Get-Job $workflow 'verify').outputs.version 'verify の出力'
        $paths = @($uploads[1].with.path.TrimEnd("`n").Split("`n"))
        Assert-Equal ('dist/utattemix-${{ needs.verify.outputs.version }}-windows-x64.zip,' +
            'dist/utattemix-${{ needs.verify.outputs.version }}-windows-x64.zip.sha256') ($paths -join ',') '渡すファイル'
    }

    Invoke-Case 'Y9' {
        # 決めたもの以外のキー (continue-on-error、if、defaults など) があると、確かめた値があっても検査が効かなくなる
        $workflow = Read-Workflow $WorkflowPath
        Assert-Equal 'concurrency,jobs,name,on,permissions' (Get-Shape $workflow) '一番上のキー'
        Assert-Equal 'cancel-in-progress,group' (Get-Shape $workflow.concurrency) 'concurrency のキー'
        $jobShapes = [ordered]@{
            verify  = 'outputs,permissions,runs-on,steps,timeout-minutes'
            check   = 'needs,permissions,uses=./.github/workflows/ci.yml'
            package = 'needs,permissions,runs-on,steps,timeout-minutes'
            draft   = 'if,needs,permissions,runs-on,steps,timeout-minutes'
        }
        foreach ($id in $jobShapes.Keys) {
            Assert-Equal $jobShapes[$id] (Get-Shape (Get-Job $workflow $id)) "$id のキー"
        }
        $upload = 'uses=actions/upload-artifact@v7,with(if-no-files-found name overwrite path retention-days)'
        $download = 'uses=actions/download-artifact@v8,with(name path)'
        $stepShapes = [ordered]@{
            verify  = @('uses=actions/checkout@v7', 'run', 'env(EVENT_NAME TAG),id,name,run,shell', 'env(VERSION),if,name,run,shell', "if,$upload")
            package = @('uses=actions/checkout@v7', 'run', 'name,run,shell', 'env(VERSION),name,run,shell', $upload)
            draft   = @($download, $download, 'env(GH_REPO GH_TOKEN TAG VERSION),name,run,shell')
        }
        foreach ($id in $stepShapes.Keys) {
            $actual = @((Get-Job $workflow $id).steps | ForEach-Object { Get-Shape $_ })
            Assert-Equal ($stepShapes[$id] -join ' | ') ($actual -join ' | ') "$id の段とキー"
        }
        # この段は S と D で流さないので、中身をここで確かめる
        foreach ($id in 'verify', 'package') {
            Assert-Equal 'rustup toolchain install' @((Get-Job $workflow $id).steps)[1].run "$id の 2 番目の段"
        }
    }

    Invoke-Case 'Y10' {
        # 段を丸ごと比べる。 テストや検査が減ること、失敗を成功に変える指定や飛ばす条件が足されることを見逃さない
        $workflow = Read-Workflow $CiPath
        Assert-Equal 'concurrency,jobs,name,on' (Get-Shape $workflow) 'ci.yml の一番上のキー'
        Assert-Equal 'lint-and-bin,test-integration,test-lib' (@($workflow.jobs.Keys | Sort-Object) -join ',') 'ci.yml のジョブ'
        $check = 'if=${{ !cancelled() && steps.setup.outcome == ''success'' }}'
        $checks = [ordered]@{
            'test-lib'         = @("$check; run=cargo test --workspace --lib --no-fail-fast")
            'lint-and-bin'     = @(
                "$check; run=cargo fmt --all -- --check"
                "$check; run=cargo clippy --workspace --all-targets -- -D warnings"
                "$check; run=pwsh scripts/update-license-notices.ps1 -Check"
                "$check; run=cargo test --workspace --bins --no-fail-fast"
                "$check; uses=taiki-e/install-action@v2; with={tool=cargo-deny@0.22.3}"
                "$check; run=cargo deny check licenses"
            )
            'test-integration' = @(
                "$check; run=cargo test --workspace --test '*' --no-fail-fast"
                "$check; run=cargo test --workspace --doc --no-fail-fast"
                "$check; run=cargo build --workspace --examples --profile test"
            )
        }
        foreach ($id in $checks.Keys) {
            $job = Get-Job $workflow $id
            Assert-Equal 'env(CARGO_INCREMENTAL CARGO_PROFILE_DEV_DEBUG CARGO_PROFILE_TEST_DEBUG),runs-on,steps' (Get-Shape $job) "$id のキー"
            Assert-Equal 'windows-latest' $job['runs-on'] "$id の実行環境"
            Assert-Equal 'CARGO_INCREMENTAL=0; CARGO_PROFILE_DEV_DEBUG=0; CARGO_PROFILE_TEST_DEBUG=0' (ConvertTo-KeyValueText $job.env) "$id の env"
            $setup = @(
                'uses=actions/checkout@v7'
                'run=rustup toolchain install'
                "id=setup; uses=Swatinem/rust-cache@v2; with={shared-key=$id}"
            )
            Assert-Steps $job ($setup + $checks[$id]) $id
        }
    }

    Invoke-Case 'Y11' {
        # examples と benches のテストは、どのジョブのコマンドも選ばない
        $result = Invoke-Process 'cargo' @('metadata', '--no-deps', '--offline', '--format-version', '1', '--manifest-path', $ManifestPath) $repositoryRoot @{}
        Assert-True ($result.Code -eq 0) "cargo metadata が失敗した: $($result.Output)"
        $found = @(foreach ($package in (ConvertFrom-Json -InputObject $result.StandardOutput).packages) {
                foreach ($target in $package.targets) {
                    if ($target.test -and ($target.kind -contains 'example' -or $target.kind -contains 'bench')) {
                        "$($package.name) の $($target.kind -join ',') $($target.name)"
                    }
                }
            })
        Assert-True ($found.Count -eq 0) "test = true の対象がある: $($found -join '、')。 どのジョブでも流れないので ci.yml を直す"
    }

    Invoke-Case 'Y12' {
        $workflow = Read-Workflow $MainPath
        Assert-Equal 'jobs,name,on,permissions' (Get-Shape $workflow) 'main.yml の一番上のキー'
        Assert-Equal 'push' (@($workflow.on.Keys | Sort-Object) -join ',') 'main.yml のきっかけ'
        Assert-Equal 'branches=main; paths-ignore=docs/**,**/*.md,.claude/**' (ConvertTo-KeyValueText $workflow.on.push) 'main.yml の push の条件'
        Assert-Equal 'contents=read' (ConvertTo-KeyValueText $workflow.permissions) '全体の権限'
        Assert-Equal 'ci,decide' (@($workflow.jobs.Keys | Sort-Object) -join ',') 'main.yml のジョブ'

        $ci = Get-Job $workflow 'ci'
        Assert-Equal 'if,needs,permissions,uses=./.github/workflows/ci.yml' (Get-Shape $ci) 'ci のキー'
        Assert-Equal 'contents=read' (ConvertTo-KeyValueText $ci.permissions) 'ci の権限'
        Assert-Equal 'decide' (@($ci.needs) -join ',') 'ci が待つもの'
        # 判定が失敗しても流れるように、decide の成否は条件にしない
        Assert-Equal '${{ !cancelled() && needs.decide.outputs.skip != ''true'' }}' $ci.if 'ci の条件'

        $decide = Get-Job $workflow 'decide'
        Assert-Equal 'env(CARGO_INCREMENTAL CARGO_PROFILE_DEV_DEBUG CARGO_PROFILE_TEST_DEBUG),outputs,permissions,runs-on,steps,timeout-minutes' (Get-Shape $decide) 'decide のキー'
        Assert-Equal 'windows-latest' $decide['runs-on'] 'decide の実行環境'
        Assert-Equal '10' $decide['timeout-minutes'] 'decide の時間の上限'
        Assert-Equal 'actions=read; contents=read; pull-requests=read' (ConvertTo-KeyValueText $decide.permissions) 'decide の権限'
        Assert-Equal 'skip=${{ steps.decide.outputs.skip }}' (ConvertTo-KeyValueText $decide.outputs) 'decide の出力'
        # 環境変数はキャッシュのキーに入るので、違うと ci.yml のキャッシュが見つからない
        $jobs = (Read-Workflow $CiPath).jobs
        foreach ($id in $jobs.Keys) {
            Assert-Equal (ConvertTo-KeyValueText $jobs[$id].env) (ConvertTo-KeyValueText $decide.env) "decide の env と $id の env"
        }
        $lookups = foreach ($id in 'test-lib', 'lint-and-bin', 'test-integration') {
            "continue-on-error=true; id=cache-$id; uses=Swatinem/rust-cache@v2; with={lookup-only=true; save-if=false; shared-key=$id}"
        }
        $judge = 'env={BEFORE_SHA=${{ github.event.before }}; ' +
            'CACHE_LINT_AND_BIN=${{ steps.cache-lint-and-bin.outputs.cache-hit }}; ' +
            'CACHE_TEST_INTEGRATION=${{ steps.cache-test-integration.outputs.cache-hit }}; ' +
            'CACHE_TEST_LIB=${{ steps.cache-test-lib.outputs.cache-hit }}; ' +
            'GH_TOKEN=${{ github.token }}}; id=decide; run=pwsh scripts/decide-main-ci.ps1; shell=pwsh; timeout-minutes=5'
        Assert-Steps $decide (@('uses=actions/checkout@v7', 'run=rustup toolchain install') + $lookups + @($judge)) 'decide'
    }

    Invoke-Case 'Y13' {
        $expected = 'docs/**,**/*.md,.claude/**'
        Assert-Equal $expected ((Read-Workflow $CiPath).on.pull_request['paths-ignore'] -join ',') 'ci.yml の動かない条件'
        Assert-Equal $expected ((Read-Workflow $MainPath).on.push['paths-ignore'] -join ',') 'main.yml の動かない条件'
        # 判定のスクリプトは動かさず、代入の右辺の値だけを読む
        $syntax = [System.Management.Automation.Language.Parser]::ParseFile($DecidePath, [ref]$null, [ref]$null)
        $assignments = @($syntax.FindAll({
                    param($node)
                    $node -is [System.Management.Automation.Language.AssignmentStatementAst] -and
                    $node.Left.Extent.Text -eq '$documentPatterns'
                }, $true))
        Assert-True ($assignments.Count -eq 1) "判定のスクリプトで、`$documentPatterns への代入が $($assignments.Count) 個ある"
        Assert-Equal $expected (@($assignments[0].Right.Expression.SafeGetValue()) -join ',') '判定が文書とみなす範囲'
    }

    Invoke-Case 'S1' {
        $step = Get-RunStep (Read-Workflow $WorkflowPath) 'verify' 'check-release-version.ps1'
        $result = Invoke-PwshStep (New-StepFixture 'S1') $step @{ 'github.event_name' = 'push'; 'github.ref_name' = 'v0.0.1' }
        Assert-Success $result
        Assert-Equal 'check-release-version [-Tag] [v0.0.1]' $result.Calls '呼び方'
        Assert-Equal 'version=0.0.1' $result.StepOutput '段の出力'
    }

    Invoke-Case 'S2' {
        $step = Get-RunStep (Read-Workflow $WorkflowPath) 'verify' 'check-release-version.ps1'
        $result = Invoke-PwshStep (New-StepFixture 'S2') $step @{ 'github.event_name' = 'workflow_dispatch'; 'github.ref_name' = 'v9.9.9' }
        Assert-Success $result
        Assert-Equal 'check-release-version' $result.Calls '手での実行の呼び方'
        Assert-Equal 'version=0.0.1' $result.StepOutput '段の出力'
    }

    Invoke-Case 'S3' {
        $step = Get-RunStep (Read-Workflow $WorkflowPath) 'verify' 'check-release-version.ps1'
        foreach ($event in 'push', 'workflow_dispatch') {
            $result = Invoke-PwshStep (New-StepFixture "S3-$event") $step @{ 'github.event_name' = $event; 'github.ref_name' = 'v0.0.2' } @{ FAIL = 'check-release-version' }
            Assert-Failure $result
            Assert-Equal '' $result.StepOutput "$event で失敗した後の段の出力"
        }
    }

    Invoke-Case 'S4' {
        # git のタグの名前に使える文字で、シェルなら実行になるもの
        $step = Get-RunStep (Read-Workflow $WorkflowPath) 'verify' 'check-release-version.ps1'
        $name = 'v$(New-Item${IFS}pwned);"&|`id`'
        $root = New-StepFixture 'S4'
        $result = Invoke-PwshStep $root $step @{ 'github.event_name' = 'push'; 'github.ref_name' = $name }
        Assert-Equal "check-release-version [-Tag] [$name]" $result.Calls '引数が書いたとおりに渡ること'
        Assert-True (-not [System.IO.File]::Exists((Join-Path $root 'pwned'))) 'タグの名前が実行された'
    }

    Invoke-Case 'S5' {
        $workflow = Read-Workflow $WorkflowPath
        $step = Get-RunStep $workflow 'verify' 'changelog-entry.ps1'
        $upload = @((Get-Job $workflow 'verify').steps | Where-Object { $_.uses -like 'actions/upload-artifact@*' })[0]
        $root = New-StepFixture 'S5'
        $entry = [byte[]]$utf8.GetBytes("- 音を `$(直した) ``x`` `"y`"`r`n- ふたつめ`n")
        # 本物と同じく CHANGELOG.md を読む。 Windows はファイル名の大小を区別しないので、書き先が重なってはいけない
        [System.IO.File]::WriteAllBytes((Join-Path $root 'CHANGELOG.md'), $entry)
        $result = Invoke-PwshStep $root $step @{ 'steps.version.outputs.version' = '0.0.1' }
        Assert-Success $result
        Assert-Equal 'changelog-entry [0.0.1]' $result.Calls '呼び方'
        Assert-Equal 'changelog.md' ([System.IO.Path]::GetFileName($upload.with.path)) '成果物のファイルの名前'
        $written = [System.IO.File]::ReadAllBytes((Join-Path $root $upload.with.path))
        Assert-Equal ([System.Convert]::ToHexString($entry)) ([System.Convert]::ToHexString($written)) 'changelog.md のバイト'
        $source = [System.IO.File]::ReadAllBytes((Join-Path $root 'CHANGELOG.md'))
        Assert-Equal ([System.Convert]::ToHexString($entry)) ([System.Convert]::ToHexString($source)) 'CHANGELOG.md が変わらないこと'
    }

    Invoke-Case 'S6' {
        $step = Get-RunStep (Read-Workflow $WorkflowPath) 'verify' 'changelog-entry.ps1'
        $root = New-StepFixture 'S6'
        [System.IO.File]::WriteAllBytes((Join-Path $root 'CHANGELOG.md'), [byte[]]@())
        $result = Invoke-PwshStep $root $step @{ 'steps.version.outputs.version' = '0.0.3' } @{ FAIL = 'changelog-entry' }
        Assert-Failure $result
    }

    Invoke-Case 'S7' {
        $workflow = Read-Workflow $WorkflowPath
        $build = Get-RunStep $workflow 'package' 'build-package.ps1'
        $check = Get-RunStep $workflow 'package' 'check-package.ps1'
        $context = @{ 'needs.verify.outputs.version' = '0.0.1' }
        $result = Invoke-PwshStep (New-StepFixture 'S7a') $build $context
        Assert-Success $result
        Assert-Equal 'build-package' $result.Calls 'ビルドの呼び方'
        $result = Invoke-PwshStep (New-StepFixture 'S7b') $check $context
        Assert-Success $result
        Assert-Equal 'check-package [dist/utattemix-0.0.1-windows-x64.zip]' $result.Calls '確認の呼び方'
        Assert-Failure (Invoke-PwshStep (New-StepFixture 'S7c') $build $context @{ FAIL = 'build-package' })
        Assert-Failure (Invoke-PwshStep (New-StepFixture 'S7d') $check $context @{ FAIL = 'check-package' })
    }

    Invoke-Case 'D1' {
        # タグが似ているだけのリリースは、じゃまにしない
        $fixture = New-DraftFixture 'D1' @((New-Release '1' 'v0.0.10'), (New-Release '2' 'v0.0.2' 'false'))
        $result = Invoke-Draft $fixture
        Assert-Success $result
        Assert-True ($result.Creates -eq 1) "作成の回数 $($result.Creates)"
        $created = @([System.IO.File]::ReadAllLines((Join-Path $fixture.State 'created')))
        Assert-Equal "v0.0.1|true|1|Utattemix 0.0.1|$zipName $sumName" ($created -join '|') 'タグ、--draft、--verify-tag、題、ファイル'
        Assert-Equal ([System.IO.File]::ReadAllText($fixture.Notes)) ([System.IO.File]::ReadAllText((Join-Path $fixture.State 'body'))) '本文'
        Assert-Equal '' $result.Deleted '消したリリース'
        Assert-Equal '1,2,1000' $result.Remaining '残るリリース'
    }

    Invoke-Case 'D2' {
        $body = "- ``code```n- `$(touch pwned) `${HOME} %s \n`n- `"引用`" 'quote'`n-n @someone`n"
        $fixture = New-DraftFixture 'D2' @() $body
        $result = Invoke-Draft $fixture
        Assert-Success $result
        Assert-True ($result.Creates -eq 1) "作成の回数 $($result.Creates)"
        $sent = [System.IO.File]::ReadAllBytes((Join-Path $fixture.State 'body'))
        Assert-Equal ([System.Convert]::ToHexString($utf8.GetBytes($body))) ([System.Convert]::ToHexString($sent)) '本文のバイト'
        Assert-True (-not [System.IO.File]::Exists((Join-Path $fixture.Root 'pwned'))) '本文が実行された'
    }

    Invoke-Case 'D3' {
        $cases = @{
            '照合用の値が違う' = { param($f) Set-TextFile $f.Sum (('0' * 64) + "  $zipName`n") }
            '照合用の値の名前が違う' = { param($f) Set-TextFile $f.Sum ([System.IO.File]::ReadAllText($f.Sum).Replace('0.0.1', '0.0.2')) }
            'ZIP がない' = { param($f) Remove-Item -LiteralPath $f.Zip }
            '照合用の値がない' = { param($f) Remove-Item -LiteralPath $f.Sum }
            '本文がない' = { param($f) Remove-Item -LiteralPath $f.Notes }
        }
        $index = 0
        foreach ($name in $cases.Keys) {
            $index++
            $fixture = New-DraftFixture "D3-$index"
            & $cases[$name] $fixture
            $result = Invoke-Draft $fixture
            Assert-Untouched $result ''
        }
    }

    Invoke-Case 'D4' {
        foreach ($case in @(
                @{ Name = 'draft'; Releases = @(New-Release '1' 'v0.0.1') }
                @{ Name = 'published'; Releases = @(New-Release '1' 'v0.0.1' 'false') }
                @{ Name = 'bot'; Releases = @(New-Release '1' 'v0.0.1' 'true' $bot) }
                @{ Name = 'page2'; Releases = @((New-Release '2' 'v0.0.2'), (New-Release '1' 'v0.0.1' 'true' 'someone' 2)) })) {
            $fixture = New-DraftFixture "D4-$($case.Name)" $case.Releases
            $result = Invoke-Draft $fixture
            $ids = @($case.Releases | ForEach-Object { $_.Split("`t")[2] }) -join ','
            Assert-Untouched $result $ids
            Assert-Contains $result.Output 'https://example.invalid/releases/1' "$($case.Name): すでにあるリリースの URL"
        }
    }

    Invoke-Case 'D5' {
        $fixture = New-DraftFixture 'D5a'
        Assert-Untouched (Invoke-Draft $fixture @{ FAKE_LIST_FAIL = '1' }) ''
        $fixture = New-DraftFixture 'D5b' @((New-Release '2' 'v0.0.2'), (New-Release '3' 'v0.0.3' 'true' 'someone' 2))
        Assert-Untouched (Invoke-Draft $fixture @{ FAKE_PAGE_FAIL = '1' }) '2,3'
    }

    Invoke-Case 'D6' {
        foreach ($case in @(
                @{ Name = 'keep'; Environment = @{ FAKE_CREATE = 'upload-fail-keep' }; Deleted = '1000' }
                @{ Name = 'delete'; Environment = @{ FAKE_CREATE = 'upload-fail-delete' }; Deleted = '' }
                # 失敗の直後の一覧に、まだ現れない
                @{ Name = 'late'; Environment = @{ FAKE_CREATE = 'upload-fail-keep'; FAKE_LAG = '3' }; Deleted = '1000' }
                # 後始末の一覧が、一度失敗する
                @{ Name = 'list-error'; Environment = @{ FAKE_CREATE = 'upload-fail-keep'; FAKE_LIST_FAIL = '2' }; Deleted = '1000' })) {
            $fixture = New-DraftFixture "D6-$($case.Name)" @(New-Release '1' 'v0.0.2')
            $result = Invoke-Draft $fixture $case.Environment
            Assert-Failure $result
            Assert-Equal $case.Deleted $result.Deleted "$($case.Name): 消したリリース"
            Assert-Equal '1' $result.Remaining "$($case.Name): 残るリリース"
        }
    }

    Invoke-Case 'D7' {
        $fixture = New-DraftFixture 'D7a'
        $result = Invoke-Draft $fixture @{ FAKE_CREATE = 'one-asset' }
        Assert-Failure $result
        Assert-Equal '1000' $result.Deleted 'ファイルが 1 つのとき、消したリリース'
        Assert-Contains $result.Output "https://example.invalid/releases/1000 (下書き、付いたファイル: $zipName)" 'ファイルが 1 つのとき、何が違ったか'
        $fixture = New-DraftFixture 'D7b'
        $result = Invoke-Draft $fixture @{ FAKE_CREATE = 'published' }
        Assert-Failure $result
        Assert-Equal '' $result.Deleted '公開済みになったとき、消したリリース'
        Assert-Equal '1000' $result.Remaining '公開済みになったとき、残るリリース'
        Assert-Contains $result.Output "https://example.invalid/releases/1000 (下書きでない、付いたファイル: $zipName $sumName)" '公開済みになったとき、何が違ったか'
        Assert-Contains $result.Output '下書きでないリリースは消していない: https://example.invalid/releases/1000' '消していないことの知らせ'
        Assert-True (-not $result.Output.Contains('消す下書きが見つからない')) "見つからないとだけ出る: $($result.Output)"
    }

    Invoke-Case 'D8' {
        $fixture = New-DraftFixture 'D8a'
        $result = Invoke-Draft $fixture @{ FAKE_CREATE = 'upload-fail-keep'; FAKE_OTHER_DRAFT = '1' }
        Assert-Failure $result
        Assert-Equal '1000' $result.Deleted '失敗したとき、消したリリース'
        Assert-Equal '500' $result.Remaining '失敗したとき、残るリリース'
        $fixture = New-DraftFixture 'D8b'
        $result = Invoke-Draft $fixture @{ FAKE_OTHER_DRAFT = '1' }
        Assert-Success $result
        Assert-Equal '500,1000' $result.Remaining '成功したとき、残るリリース'
        # 前からあったリリースは、実行の間にタグが同じになっても消さない
        $fixture = New-DraftFixture 'D8c' @(New-Release '900' 'v0.0.9' 'true' $bot)
        $result = Invoke-Draft $fixture @{ FAKE_CREATE = 'upload-fail-keep'; FAKE_RETAG = '1' }
        Assert-Failure $result
        Assert-Equal '1000' $result.Deleted '前からあったリリースがあるとき、消したリリース'
        Assert-Equal '900' $result.Remaining '前からあったリリースがあるとき、残るリリース'
    }

    Invoke-Case 'D9' {
        $fixture = New-DraftFixture 'D9'
        $result = Invoke-Draft $fixture @{ FAKE_CREATE = 'upload-fail-keep'; FAKE_DELETE_FAIL = '1' }
        Assert-Failure $result
        Assert-Equal '1000' $result.Remaining '残るリリース'
        Assert-Contains $result.Output '下書きを消せない' '消せないことの知らせ'
        Assert-Contains $result.Output 'https://example.invalid/releases/1000' '残った下書きの URL'
        Assert-Contains $result.Output '手で消す' 'すること'
    }

    Invoke-Case 'D10' {
        # 作った直後の一覧に、まだ現れないときと、一覧が一度失敗するときは、確かめ直す
        foreach ($environment in @{ FAKE_LAG = '3' }, @{ FAKE_LIST_FAIL = '2,3' }) {
            $name = @($environment.Keys)[0]
            $fixture = New-DraftFixture "D10-$name"
            $result = Invoke-Draft $fixture $environment
            Assert-Success $result
            Assert-Equal '' $result.Deleted "$($name): 消したリリース"
            Assert-Equal '1000' $result.Remaining "$($name): 残るリリース"
        }
    }

    Invoke-Case 'D11' {
        # いつまでも現れないときは、決めた回数で打ち切って失敗し、手で確かめることを知らせる
        $fixture = New-DraftFixture 'D11'
        $result = Invoke-Draft $fixture @{ FAKE_LAG = '100' }
        Assert-Failure $result
        Assert-Equal '' $result.Deleted '消したリリース'
        # 作る前の 1 回と、確かめ直し 6 回と、後始末の 6 回
        Assert-True ($result.Lists -eq 13) "一覧の回数 $($result.Lists)"
        $sleeps = @([System.IO.File]::ReadAllLines((Join-Path $fixture.State 'sleeps')))
        Assert-Equal '5,5,5,5,5,5,5,5,5,5' ($sleeps -join ',') '待つ秒数'
        Assert-Contains $result.Output "https://github.com/$repository/releases" '確かめる場所'
        Assert-Contains $result.Output '作ったリリースを、一覧で見つけられていない (現れていないか、一覧を取れていない)' '打ち切るときの知らせ'
    }
} finally {
    if ([System.IO.Directory]::Exists($workDirectory)) {
        Remove-Item -LiteralPath $workDirectory -Recurse -Force
    }
}

if ($script:failureCount -gt 0) { exit 1 }
exit 0
