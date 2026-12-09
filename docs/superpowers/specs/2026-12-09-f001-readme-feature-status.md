# f001: README の特徴のうち Phase 4 以降の機能に提供予定の Phase を明記する (feature doc)

- 日付: 2026-12-09
- design doc: [2026-12-09-readme-feature-status-design.md](2026-12-09-readme-feature-status-design.md)
- 対象ファイル: [README.md](../../../README.md)
- 対応する Issue: 既存の Issue #1 (新しい Issue は作らない。 design doc の `### Issue の扱い` を参照)
- 依存: なし

## 目的

README.md を初期リリース (Phase 3 完了時点) で使える機能を基準とした記述にする。 `## 特徴` のうち Phase 4 以降の機能を含む 4 項目に提供予定の Phase を書き、Phase 3 までの機能の記述 (3 行目、5 行目、`## 特徴` のほかの 2 項目) は現在形のまま残す。

## 割り当てた合意要件

「テスト対象」は、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 本 feature にはコードの変更がなく `cargo test` で検証できる項目はないため、`## 受け入れ条件` の検証コマンドを観点 7 のテストとする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証コマンド |
| --- | --- | --- | --- |
| 1. README.md は、初期リリース（Phase 3 完了時点）で使える機能を基準に書く。Phase 3 までに提供する機能は現在形のままでよい | `### 変更しない行`、`### Phase の表記を追記する 4 項目` | 対象 | T2 (Phase 4 以降の項目に表記がある)、T5 (Phase 3 までの項目が変わらない) |
| 2. 3 行目の紹介文と、冒頭の段落（5 行目）は変えない | `### 変更しない行` | 対象外 (変えない範囲) | T1 (確認用として持つ) |
| 3. `## 特徴` のうち Phase 4 以降の機能を含む項目には、その機能の提供予定の Phase を書く。1 つの項目に Phase 3 までの機能と Phase 4 以降の機能が混ざる場合は、Phase 4 以降の部分がどれかを分かるように書く。Phase は CLAUDE.md の「リリース段階」の表と一致させる | `### Phase の表記を追記する 4 項目` | 対象 | T2 |
| 4. 変更するのは README.md だけとし、`## ロードマップ` の表と、`## 想定する使い方` 以降の節は変えない | `### 変更しない行`、`### 変更しないファイル` | 対象外 (対象ファイルの範囲) | T3、T4、T5、T6 (確認用として持つ) |

合意要件 5 (既存の Issue #1 のタイトルと本文を直して使う) は設計ステージの手順であり、本 feature には割り当てない (design doc の `## 合意要件の対応表`)。

## 変更内容

行番号は、本 doc の作成時点の main の README.md のものである。 検証コマンドは行番号ではなく行の書き出しの文字列で対象を特定する。

### Phase の表記を追記する 4 項目

表記の規則:

- 表記は `（Phase N で提供予定）` とする。 括弧は全角 (`（` `）`)、`Phase` と数字の間と、数字と「で」の間は半角スペース 1 つとする
- 項目の機能がすべて Phase 4 以降で、Phase が 1 つの場合は、行の末尾 (最後の「。」の後) に表記を 1 つ追記する
- 項目に Phase 3 までの機能と Phase 4 以降の機能が混ざる場合は、Phase 4 以降の機能を指す語句の直後に表記を挿入する。 Phase 3 までの機能には表記を付けない
- 項目の機能がすべて Phase 4 以降で Phase が複数の場合は、Phase ごとの機能を指す語句の直後にそれぞれ表記を挿入する
- 表記の前後の文言は変更しない

| 行 | 項目の行の書き出し | 種別 | 変更の仕方 |
| --- | --- | --- | --- |
| 12 | `- **オリジナルとの比較**：` | すべて Phase 4 以降 | 行の末尾に `（Phase 4 で提供予定）` を追記する |
| 13 | `- **2種類のタイミング補正**：` | 混在 (クオンタイズは Phase 3、オリジナルに寄せる補正は Phase 5) | 語句 `オリジナルの歌い方に寄せる補正` の直後に `（Phase 5 で提供予定）` を挿入する |
| 14 | `- **オリジナル基準のピッチ補正**：` | すべて Phase 4 以降 | 行の末尾に `（Phase 5 で提供予定）` を追記する |
| 15 | `- **MIX**：` | すべて Phase 4 以降 | 行の末尾に `（Phase 6 で提供予定）` を追記する |

変更後の 4 行は次のとおりとなる。

```text
- **オリジナルとの比較**：オリジナル曲のボーカルのピッチを、自分の歌のピッチに重ねて表示します。キーやテンポが違っても、フレーズ単位で対応付けて比べられます。（Phase 4 で提供予定）
- **2種類のタイミング補正**：カラオケ音源の拍に合わせる「クオンタイズ」と、オリジナルの歌い方に寄せる補正（Phase 5 で提供予定）を、それぞれ0〜100%の強さでかけられます。
- **オリジナル基準のピッチ補正**：ビブラートやしゃくりなどの歌い方を残したまま、音程だけをオリジナルに寄せられます。（Phase 5 で提供予定）
- **MIX**：EQ、コンプレッサー、ディエッサー、リバーブ、ディレイ、マキシマイザーなど、歌ってみたのMIXに必要なエフェクトを内蔵しています。（Phase 6 で提供予定）
```

#### Phase を決めた根拠

各項目の本文が含む要素を、[CLAUDE.md](../../../CLAUDE.md) の `## リリース段階` の表の語に対応付けた。

| 項目 | 本文の要素 | Phase | CLAUDE.md の表の語 (補足の根拠) |
| --- | --- | --- | --- |
| 音符単位のピッチ・タイミング編集 | 解析したボーカルを音符として表示 | 2 | 「ピッチ解析」「ピッチカーブと音符の表示」 |
| 同上 | ドラッグで音高を変える | 2 | 「音高変更」 |
| 同上 | ドラッグで開始位置・長さを変える | 3 | 「開始位置と長さの変更」 |
| 同上 | ピッチカーブの描き直し | 2 | 「ピッチカーブ編集」 |
| 同上 | ビブラートの強さの調整 | 2 | 表に語はない。 [docs/spec.md](../../spec.md) の `## ピッチ編集画面` の操作表で「揺れの量の調整」として「ピッチカーブ編集」と並ぶピッチ編集の操作であり、ピッチカーブの揺れ (モジュレーション) を変える操作のため「ピッチカーブ編集」の Phase 2 に置く。 [docs/tech-spec.md](../../tech-spec.md) の `## フェーズごとの実装の要点` も Phase 2 に「`Layered` の手動層」を置き、揺れの倍率 `modulation_scale` は `Layered` である |
| オリジナルとの比較 | オリジナル曲のボーカルのピッチを自分のピッチに重ねて表示 | 4 | 「オニオンスキン」 |
| 同上 | テンポが違ってもフレーズ単位で対応付けて比べる | 4 | 「時間軸同期と同期アンカー」 |
| 同上 | キーが違っても比べる | 4 | 表に語はない。 [docs/spec.md](../../spec.md) の `## オリジナル音源との比較` が「キーが違う場合は移調量を推定して比較に反映する」と比較機能の一部として定め、[docs/tech-spec.md](../../tech-spec.md) の `## フェーズごとの実装の要点` が「キー推定」を Phase 4 に置く |
| 2種類のタイミング補正 | カラオケ音源の拍に合わせる「クオンタイズ」 | 3 | 「拍へのクオンタイズ」 |
| 同上 | オリジナルの歌い方に寄せる補正 | 5 | 「タイミング補正」 (Phase 5 オリジナル基準の補正) |
| オリジナル基準のピッチ補正 | 歌い方を残したまま音程をオリジナルに寄せる | 5 | 「ピッチ補正」 (Phase 5 オリジナル基準の補正) |
| MIX | EQ、コンプレッサー、ディエッサー、リバーブ、ディレイ、マキシマイザーなどのエフェクト | 6 | 「エフェクト」「センド」「ノーマライズとマキシマイザー」 |
| 非破壊編集 | 音声ファイルを変更しない、編集を取り消せる、未編集部分を元の音のまま書き出す | 1 から守る原則 | 「Undo/Redo」(Phase 1)。 CLAUDE.md の `## 守るべき原則` の原則 1・2 |

「音符単位のピッチ・タイミング編集」(Phase 2・Phase 3) と「非破壊編集」は Phase 4 以降の機能を含まないため、変更しない。

### 変更しない行

- README.md のうち、上の 4 行以外のすべての行。 タイトル、3 行目 (「歌ってみたのボーカルを、」で始まる紹介文)、5 行目 (「ボーカル音源を音符単位に自動分割する機能」で始まる冒頭の段落)、`> **開発状況**` の行、見出し、空行、`## 特徴` の「音符単位のピッチ・タイミング編集」と「非破壊編集」の行、`## 想定する使い方` 以降の節 (`## ロードマップ` の表を含む) を含む
- README.md の行数 (4 行の変更は、いずれも 1 行を 1 行に置き換える)

### 変更しないファイル

- README.md 以外のファイル。 ただし実装ステージの PR に含まれる実装計画 (`docs/superpowers/plans/` 配下) と判断記録 (`docs/thoughts/` 配下) は除く。 これらは [workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の `## Issue ごとの手順` の手順 2 と `## コミットとプッシュの実施主体` が同じブランチに含めると定める開発プロセスの記録であり、合意要件 4 の「変更するのは README.md だけ」が指す変更対象ではない (design doc の `### 変更範囲`)

## 受け入れ条件

1. T1〜T6 の検証コマンドが、それぞれ `## 検証コマンド` に書いた期待値を出力する
2. `## 境界の確認` の B0〜B14 が、それぞれ表に書いた期待値を出力する。 B0〜B8 と B14 は README.md を書き換えず、メモリ上の `$new` だけを差し替えて T1、T2、T4、T5 の判定の境界の両側を確かめる。 B9〜B13 は literal の配列を `Test-ChangedFiles` に渡して T3 の判定の境界の両側を確かめる

## 検証コマンド

PowerShell 7 で、実装ブランチの作業ツリーのルートを現在のディレクトリにして実行する。 各コマンドの前に、同じセッションで次の前処理を 1 回実行する。

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
git fetch origin main
$old = [string[]]@(git show origin/main:README.md)
$new = [string[]]@(Get-Content -LiteralPath README.md -Encoding utf8)
function Find-Line([string[]]$lines, [string]$prefix) {
    for ($x = 0; $x -lt $lines.Count; $x++) { if ($lines[$x].StartsWith($prefix, [System.StringComparison]::Ordinal)) { return $x } }
    return -1
}
function Test-ChangedFiles([string[]]$files) {
    $rest = @($files | Where-Object { -not $_.StartsWith('docs/superpowers/plans/', [System.StringComparison]::Ordinal) -and -not $_.StartsWith('docs/thoughts/', [System.StringComparison]::Ordinal) })
    ($rest.Count -eq 1) -and ($rest[0] -ceq 'README.md')
}
```

- `$old` は変更前 (origin/main) の README.md、`$new` は変更後の README.md の行の配列である
- `Find-Line` は、指定した文字列で始まる最初の行の位置 (なければ `-1`) を返す検証用の補助関数である
- `Test-ChangedFiles` は、変更したファイルのパスの配列を受け取り、`docs/superpowers/plans/` と `docs/thoughts/` で始まるパスを除いた残りが `README.md` の 1 件だけなら `True` を返す検証用の補助関数である
- 期待値はすべて literal であり、本番コードの関数では計算しない。 README.md に BOM がないことは本 doc の作成時点で確認済みである

### T1: 3 行目と 5 行目が変わっていない (合意要件 2)

```powershell
foreach ($k in @('歌ってみたのボーカルを、', 'ボーカル音源を音符単位に自動分割する機能')) {
    $i = Find-Line $old $k
    ($i -ge 0) -and ($new[$i] -ceq $old[$i])
}
```

期待値: `True` が 2 行

### T2: Phase 4 以降の機能に提供予定の Phase が書かれている (合意要件 1・3)

```powershell
$i = Find-Line $old '- **オリジナルとの比較**：'
($i -ge 0) -and ($new[$i] -ceq ($old[$i] + '（Phase 4 で提供予定）'))
$i = Find-Line $old '- **2種類のタイミング補正**：'
($i -ge 0) -and (([regex]::Matches($old[$i], 'オリジナルの歌い方に寄せる補正')).Count -eq 1) -and ($new[$i] -ceq $old[$i].Replace('オリジナルの歌い方に寄せる補正', 'オリジナルの歌い方に寄せる補正（Phase 5 で提供予定）'))
$i = Find-Line $old '- **オリジナル基準のピッチ補正**：'
($i -ge 0) -and ($new[$i] -ceq ($old[$i] + '（Phase 5 で提供予定）'))
$i = Find-Line $old '- **MIX**：'
($i -ge 0) -and ($new[$i] -ceq ($old[$i] + '（Phase 6 で提供予定）'))
```

期待値: `True` が 4 行 (上から、オリジナルとの比較、2種類のタイミング補正、オリジナル基準のピッチ補正、MIX)

### T3: 変更したファイルが README.md だけである (合意要件 4)

対象物をコミットした後に実行する (`git diff <rev>...<rev>` は作業ツリーの未コミット変更を含まないため)。

```powershell
Test-ChangedFiles @(git diff --name-only origin/main...HEAD)
```

期待値: `True`

### T4: `## 想定する使い方` 以降の節が変わっていない (合意要件 4)

`## ロードマップ` の表はこの範囲に含まれる。

```powershell
$io = [array]::IndexOf($old, '## 想定する使い方')
$in = [array]::IndexOf($new, '## 想定する使い方')
($io -ge 0) -and ($in -ge 0) -and (($old[$io..($old.Count - 1)] -join "`n") -ceq ($new[$in..($new.Count - 1)] -join "`n"))
```

期待値: `True`

### T5: 対象の 4 行以外の行が変わっていない (合意要件 1・2・4)

Phase 3 までの機能の行 (3 行目、5 行目、「音符単位のピッチ・タイミング編集」、「非破壊編集」) が現在形のまま残ることも、この検証で確かめる。

```powershell
$targets = @(
    '- **オリジナルとの比較**：'
    '- **2種類のタイミング補正**：'
    '- **オリジナル基準のピッチ補正**：'
    '- **MIX**：'
)
$changedOthers = @(0..($old.Count - 1) | Where-Object { $old[$_] -cne $new[$_] } | Where-Object { $line = $old[$_]; @($targets | Where-Object { $line.StartsWith($_, [System.StringComparison]::Ordinal) }).Count -eq 0 })
($old.Count -eq $new.Count) -and ($changedOthers.Count -eq 0)
```

期待値: `True`

### T6: README.md の変更が 4 行の置き換えだけである (合意要件 4)

T1〜T5 は行の配列で比べるため、改行コードと末尾の改行の変化を検出できない。 T6 は git の差分の行数でこれを確かめる。 T3 と同じく、対象物をコミットした後に実行する。

```powershell
git diff --numstat origin/main...HEAD -- README.md
```

期待値: `4	4	README.md` (追加 4 行、削除 4 行、ファイル名をタブで区切った 1 行)

## 境界の確認

観点 7 の (c) に従い、合否の境界の両側を確かめる。 B0〜B8 と B14 は README.md を書き換えず、`## 検証コマンド` の前処理を実行した後に、メモリ上の `$new` を差し替えてから表の検証コマンドを実行する。 各 B は前処理からやり直すか、`$new` を作り直してから実行する。

### 合格側の組み立て (B1〜B8 と B14 の共通の準備)

`## 変更内容` の規則どおりに書き換えた行の配列をメモリ上に作る。

```powershell
$new = [string[]]$old.Clone()
$j = Find-Line $old '- **オリジナルとの比較**：'; $new[$j] = $old[$j] + '（Phase 4 で提供予定）'
$j = Find-Line $old '- **2種類のタイミング補正**：'; $new[$j] = $old[$j].Replace('オリジナルの歌い方に寄せる補正', 'オリジナルの歌い方に寄せる補正（Phase 5 で提供予定）')
$j = Find-Line $old '- **オリジナル基準のピッチ補正**：'; $new[$j] = $old[$j] + '（Phase 5 で提供予定）'
$j = Find-Line $old '- **MIX**：'; $new[$j] = $old[$j] + '（Phase 6 で提供予定）'
```

### 境界のテスト

| ID | 入力の作り方 | 実行する検証 | 期待値 |
| --- | --- | --- | --- |
| B0 | `$new = $old` (変更前の README.md そのもの) | T1、T2、T4、T5 | T1 は `True` が 2 行、T2 は `False` が 4 行、T4 は `True`、T5 は `True` |
| B1 | 合格側の組み立てだけを行う | T1、T2、T4、T5 | T1 は `True` が 2 行、T2 は `True` が 4 行、T4 は `True`、T5 は `True` |
| B2 | 合格側の組み立ての後、`$j = Find-Line $old '- **2種類のタイミング補正**：'; $new[$j] = $old[$j] + '（Phase 5 で提供予定）'` (混在項目の表記を語句の直後ではなく行の末尾に置く) | T2 | `True`、`False`、`True`、`True` の 4 行 |
| B3 | 合格側の組み立ての後、`$j = Find-Line $old '- **オリジナルとの比較**：'; $new[$j] = $old[$j] + '（Phase 5 で提供予定）'` (Phase の数字が表と異なる) | T2 | `False`、`True`、`True`、`True` の 4 行 |
| B4 | 合格側の組み立ての後、`$j = Find-Line $old '- **MIX**：'; $new[$j] = $old[$j] + '（Phase6 で提供予定）'` (`Phase` と数字の間の半角スペースがない) | T2 | `True`、`True`、`True`、`False` の 4 行 |
| B5 | 合格側の組み立ての後、`$j = Find-Line $old '- **音符単位のピッチ・タイミング編集**：'; $new[$j] = $old[$j] + '（Phase 3 で提供予定）'` (Phase 3 までの項目に表記を付ける) | T5 | `False` |
| B6 | 合格側の組み立ての後、`$j = Find-Line $old '歌ってみたのボーカルを、'; $new[$j] = 'x'` (3 行目を変える) | T1、T5 | T1 は `False`、`True` の 2 行、T5 は `False` |
| B7 | 合格側の組み立ての後、`$j = Find-Line $old 'ボーカル音源を音符単位に自動分割する機能'; $new[$j] = 'x'` (5 行目を変える) | T1、T5 | T1 は `True`、`False` の 2 行、T5 は `False` |
| B8 | 合格側の組み立ての後、`$j = [array]::IndexOf($old, '## ロードマップ') + 4; $new[$j] = $old[$j].Replace('開発中', '予定')` (`## ロードマップ` の表の Phase 1 の行の「状況」を変える。 見出しの 4 行後が Phase 1 の行である) | T4、T5 | T4 は `False`、T5 は `False` |
| B9 | `Test-ChangedFiles @('README.md')` | T3 の判定 | `True` |
| B10 | `Test-ChangedFiles @('README.md', 'docs/thoughts/x.md')` | T3 の判定 | `True` |
| B11 | `Test-ChangedFiles @('docs/superpowers/plans/p.md', 'README.md')` | T3 の判定 | `True` |
| B12 | `Test-ChangedFiles @('README.md', 'docs/spec.md')` | T3 の判定 | `False` |
| B13 | `Test-ChangedFiles @()` | T3 の判定 | `False` |
| B14 | 合格側の組み立ての後、`$new = [string[]]($new + '')` (行数が 1 増える) | T5 | `False` |

## 範囲外

- 3 行目の紹介文、5 行目の冒頭の段落、`> **開発状況**` の行、`## ロードマップ` の表の変更
- `## 特徴` の「音符単位のピッチ・タイミング編集」と「非破壊編集」の行の変更
- `## 特徴` の 4 項目の、Phase の表記以外の文言の書き換え
- README.md 以外の文書 (docs/spec.md など) の変更
- Issue #1 のタイトルと本文の書き換え (設計ステージでオーケストレーターが行う)
