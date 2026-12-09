# f008: 設計ステージの記述深度の基準を規約に定める (feature doc)

- 日付: 2026-12-10
- design doc: [2026-12-10-design-depth-baseline-design.md](2026-12-10-design-depth-baseline-design.md)
- 対象ファイル: `docs/rules/design-depth.md` (新規)、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md)、[spec-writer.md](../../../.claude/agents/spec-writer.md)、[spec-reviewer.md](../../../.claude/agents/spec-reviewer.md)
- 依存: なし

## 目的

設計で決める範囲を (A)〜(D) の判定テストで区切る基準を `docs/rules/design-depth.md` に置き、設計ステージと実装ステージの規約、spec-writer と spec-reviewer の定義をこの基準に合わせる。 設計の範囲外の細部は `## 実装計画で決めること` で実装計画に引き継ぎ、要件レビューゲートが細部の指摘で収束しなくなることを防ぐ。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 本 feature にはコードの変更がなく、本 feature のレビューは現行規約で判定するため (design doc の `### 本件への適用`)、`## 検証コマンド` を観点 7 のテストとする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証 |
| --- | --- | --- | --- |
| 1. 判定テスト (規約系 feature での (A) の読み替えを含む) | `### design-depth.md (新規)` | 対象 | V1 |
| 2. 書く範囲と書かない範囲の表 | `### design-depth.md (新規)` | 対象 | V2 |
| 3. テストは検証項目で書き、観点 7 (b)(c) を移す | 各ファイルの節 | 対象 | V3、V4 |
| 4. `## 実装計画で決めること` 節と手順 2 での回答、差し戻し | `### design-depth.md (新規)`、`### workflow-1`、`### workflow-2` | 対象 | V5、V6 |
| 5. 合格基準の変更と計画送りの新設 | `### workflow-1`、`### workflow-2`、`### spec-reviewer.md` | 対象 | V7、V8 |
| 6. 再レビューの範囲 | `### workflow-1`、`### spec-reviewer.md` | 対象 | V9 |
| 7. spec-writer は細部を書き足さず計画送りにする | `### workflow-1`、`### spec-writer.md` | 対象 | V10 |
| 8. 250 行の目安 | `### design-depth.md (新規)`、`### spec-writer.md`、`### spec-reviewer.md` | 対象 | V11 |
| 9. design-depth.md の配置、参照、較正例 | `### design-depth.md (新規)`、各ファイルの節 | 対象 | V12、V13 |
| 10. f002〜f007 への遡及適用は扱わない | `## 範囲外` | 対象外 (範囲外) | V14 (確認用として持つ) |

## 変更内容

各ファイルに定める内容を示す。 言い回しと節内の配置は `## 実装計画で決めること` に送る。 ただし `### 規約に含める字句` の字句は、検証コマンドが検索するため、そのまま含める。 既存の見出しは名前を変えない。 (A)〜(D) は合意要件 1 のとおりとする。

### design-depth.md (新規)

`docs/rules/design-depth.md` を新設し、次を定める。 ほかの規約とエージェント定義は、これらを複製せずリンクで参照する。

1. 判定テスト: (A)〜(D) のどれかが変わる記述は design doc / feature doc で決め、変わらない記述は実装計画で決める。 (C) はほかの feature が使う型・関数・状態の意味と、マージ順に関わる置き場所を含む。 規約文書・エージェント定義・CI を変える feature では、(A) を「オーケストレーター・サブエージェント・開発者が従う手順と、レビューやゲートの判定結果」と読み替える
2. 書く範囲と書かない範囲: design doc の表と、feature doc の 7 区分ごとの表。 内容は design doc の `### 書く範囲と書かない範囲` のとおりとし、競合・異常系は方針だけを書く
3. feature doc のテストの書き方: 検証項目の表で書き、各項目に確かめること、境界の位置、対応する合意要件を示し、literal な期待値を書かない。 境界は閾値・範囲の端・切り替わりの位置を指し、境界を持たない項目は境界の位置に「なし」と書く。 検証の手段 (`cargo test` か検証コマンドか) とその期待値は実装計画で決める。 feature doc の受け入れ条件は「検証項目をすべて満たす」と書き、検証可能かどうかは各検証項目の確かめることと境界の位置で判断する。 Issue 本文の受け入れ条件の転記と仕様レビューゲートの観点 4 も、この書き方を前提とする
4. `## 実装計画で決めること` 節の役割: feature doc に置き、設計で決めない細部を 1 項目ずつ書く。 spec-writer が意図して残した細部と、計画送りに分類された項目を書く。 Issue 本文に転記し、実装計画で全項目に答える。 項目がない場合も、feature doc と Issue 本文の両方に節を置き「なし」と書く
5. 分量の目安: feature doc は 250 行程度。 ゲートではなく、超えたら feature の分割か細部の実装計画への移動を見直す合図とする
6. 較正例: [2026-12-10-phase1-per-feature-review-calls.md](../../thoughts/2026-12-10-phase1-per-feature-review-calls.md) の Phase 1 の判断から作り、出典として同ファイルへリンクする。 各例に「設計」か「計画」の分類と、該当する (A)〜(D) または該当しない理由を付ける。 「設計」と「計画」の両方の例と、規約文書・エージェント定義・CI を変える feature の例 (f002 の deny.toml の判断など) を 1 件以上含める

### workflow-1

[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) に次を定める。

- design-depth.md へのリンクを置き、design doc / feature doc の記述深度はそれに従うと定める
- 要件レビューゲートの観点 5: TBD / 未定 / 二通りに解釈できる記述の対象を、(A)〜(D) が変わるものに限る。 `## 実装計画で決めること` の項目は、(A)〜(D) のどれも変わらない項目に限り対象外とし、変わる項目は指摘する
- 要件レビューゲートの観点 7: (a) は変えない。 (a) の「テスト」は feature doc の検証項目を指すと定め直し、この定義は workflow-1 に残す。 (b)(c) を「各検証項目に確かめること・境界の位置・対応する合意要件が示されているか」に置き換え、(b)(c) の不備の分類を定めた文も合わせて直す。 本番コードの定義は workflow-2 に移し、境界の定義は design-depth.md を参照する
- `### dispatch の方法`: 第 2 ラウンド以降の再レビューでは、前回のレビューの指摘全文と、指摘ごとの修正箇所の一覧を渡す。 一覧は、spec-writer が修正した場合は完了報告のうち指摘ごとの修正箇所の部分とし、オーケストレーターが修正した場合 (Issue 本文の `gh issue edit`、機械的な修正) はオーケストレーターが指摘ごとに修正したファイルまたは Issue と箇所を列挙する。 一覧には事実だけを書き、修正の理由や設計判断の根拠を含めない
- `### 判定の扱い`: 「補う対象は 4 項目に限る」を前項に合わせる。 第 2 ラウンド以降の再レビューの範囲は spec-reviewer.md の定めに従うと書く
- `### 判定の扱い`: 計画送りの項目は、オーケストレーターが spec-writer に渡し、spec-writer が feature doc の `## 実装計画で決めること` に追記する。 `PASS` の後は Minor の反映と同じ dispatch で行い、再レビューは要しない。 `CHANGES_REQUESTED` の後はほかの指摘の反映と同じ dispatch で行う。 Issue 登録後に追記した場合は、オーケストレーターが Issue 本文の同じ節を合わせる
- `## GitHub Issue 記載事項`: feature doc の `## 実装計画で決めること` を Issue 本文の同名の節に転記する。 項目がなければ「なし」と書く

### workflow-2

[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) に次を定める。

- design-depth.md へのリンクを置く
- `## 対象 Issue の決定` の表: 計画送りは Minor と同じ扱いとする。 計画送りがある `PASS` は feature doc と Issue 本文の両方に記録するため「リポジトリ内ファイルに及ぶ」行に従い、「`PASS` (Minor なし)」の行は Minor も計画送りもない場合に限る
- 手順 2: Issue 本文と feature doc の `## 実装計画で決めること` の全項目に、実装計画の中で答える
- 手順 2: 答える途中で (A)〜(D) に関わると分かった項目があれば、手順 3 に進まず設計ステージに差し戻す。 差し戻しは、Issue の `approved` を外し、`## 対象 Issue の決定` の未付与経路のうち feature doc を修正する経路 (doc 修正専用の worktree、spec-writer による修正、PR のマージ、要件レビューゲートの観点 2・3 を加えた仕様レビューゲート) で行う。 修正が合意要件そのものに及ぶ場合は workflow-1 の `## エスカレーション` の合意要件の再確認に従う。 `approved` が付き直した後、手順 2 からやり直す
- 手順 2: 実装計画のテストは、期待値を literal で書き本番コードの関数で計算しないこと、境界を持つ振る舞いは境界の両側の値で確かめることを満たす (旧観点 7 の (b)(c))。 本番コードの定義 (テストの対象であるクレートのコードで、`#[cfg(test)]` のモジュールと `tests/` 配下を除く) もここに移す
- 手順 5: コードレビューの観点に、テストの期待値が literal であることと、境界の両側の値で確かめていることを加える。 実装タスクが 1 件の場合のタスクレビューは、既存の定めにより手順 5 の観点を含む

### spec-writer.md

[spec-writer.md](../../../.claude/agents/spec-writer.md) に次を定める。

- `## 守ること`: design-depth.md へリンクし、判定テストで (A)〜(D) が変わらない記述は書かず、残したい細部は `## 実装計画で決めること` に書く
- `## 守ること` のテストの項目: (a) は変えない。 (b)(c) を、検証項目 (確かめること、境界の位置、対応する合意要件) で書き literal な期待値を書かない、に置き換える
- `## 守ること` の「TBD / 未定 / 二通りに解釈できる記述を残さない」: 対象を (A)〜(D) が変わる記述に限る
- `## 守ること`: 指摘に応えるために設計範囲外の細部を書き足さない。 指摘が (A)〜(D) に当たらなければ、計画送りとして `## 実装計画で決めること` に追記する
- `## 守ること`: feature doc の分量は design-depth.md の分量の目安を参照する
- `## 入力`: 指摘反映の依頼で計画送りの項目を受け取ることを加える

### spec-reviewer.md

[spec-reviewer.md](../../../.claude/agents/spec-reviewer.md) に次を定める。

- design-depth.md へのリンクを置き、(A)〜(D) と書く範囲はそれを参照する
- `## 入力`: 第 2 ラウンド以降は、前回の指摘全文と指摘ごとの修正箇所の一覧を受け取る
- `## 判定スタンス`: 「迷ったら挙げる」と「書かれていないことを探す」を、design-depth.md の書く範囲に限る。 書かない範囲の欠落や曖昧さを Critical / Important にしない
- `## 合格基準` の条件 3: 「二通りに解釈でき、解釈によって (A)〜(D) のどれかが変わる」とする
- `## 合格基準` の条件 5 の段落: 観点 7 の (b)(c) を旧定義で説明している文を、新しい観点 7 に合わせて直す
- `## 合格基準` の格上げの段落: 検証不能な受け入れ条件の条件 3 への格上げを、(A)〜(D) が変わる場合に限る
- `## 合格基準`: 計画送りの区分を新設する。 (A)〜(D) に当たらない曖昧さ・欠落を分類し、`PASS` を妨げず、doc の修正としては求めない
- `## 合格基準`: 第 2 ラウンド以降の再レビューは、前回の指摘の解消と修正で変わった箇所の退行だけを見る。 変更していない箇所への新しい指摘は、条件 1・2 に当たるときだけ Critical / Important とし、それ以外は Minor か計画送りとする。 前回に判定不能だった観点は、この限定を適用せず全面的に審査する
- `## 合格基準`: design-depth.md の分量の目安を参照し、行数を理由に Critical / Important としない
- `## 出力形式`: 計画送りを Critical / Important / Minor と並ぶ区分として列挙する。 再レビューの出力の定めを前項に合わせる

### 規約に含める字句

検証コマンドが検索する字句を次のとおり決め、各ファイルの指定した範囲にそのまま含める。 「範囲」は見出しの節 (次の同じ階層以上の見出しの前まで) を指し、workflow-2 の手順 N は、`## Issue ごとの手順(順序厳守・スキップ禁止)` の節の中で `N. ` で始まる行から次の手順の行の前までを指す。

| ID | ファイル | 範囲 | 含める字句 | 含めない字句 |
| --- | --- | --- | --- | --- |
| S1 | design-depth.md | 全体 | `(A)`、`(B)`、`(C)`、`(D)`、`設計で決める`、`実装計画で決める`、`オーケストレーター・サブエージェント・開発者が従う手順` | |
| S2 | design-depth.md | 全体 | 表の行の先頭 `\| 挙動 \|`、`\| 競合・異常系 \|`、`\| 数値 \|`、`\| データ形式 \|`、`\| 契約 \|`、`\| 外部クレート \|`、`\| テスト \|`、および `方針だけ` | |
| S3 | design-depth.md | 全体 | `確かめること`、`境界の位置`、`対応する合意要件`、`literal な期待値を書かない`、`「なし」`、`実装計画で決めること`、`250`、`ゲートではなく`、`2026-12-10-phase1-per-feature-review-calls.md`、較正例の表の分類の列の値 `設計` と `計画` | |
| S4 | workflow-1 | `### 要件レビューゲート: design doc / feature doc (手順 4)` | `(A)〜(D)`、`確かめること`、`境界の位置`、`対応する合意要件` | `本番コードの関数で計算` (ファイル全体) |
| S5 | workflow-1 | `### dispatch の方法` | `前回の指摘`、`修正箇所` | |
| S6 | workflow-1 | `### 判定の扱い` / `## GitHub Issue 記載事項` | `計画送り` / `実装計画で決めること` | |
| S7 | workflow-2 | 手順 2 / 手順 5 / `## 対象 Issue の決定` | `実装計画で決めること`、`全項目`、`差し戻す`、`approved`、`本番コードの関数で計算`、`境界の両側` / `literal`、`境界の両側` / `計画送り`、`計画送りもない` | |
| S8 | spec-writer.md | `## 守ること` | `書き足さない`、`実装計画で決めること`、`確かめること`、`境界の位置`、`分量の目安` | `本番コードの関数で計算` (ファイル全体) |
| S9 | spec-reviewer.md | `## 入力` / `## 判定スタンス` / `## 合格基準` / `## 出力形式` | `前回の指摘` / `書く範囲` / `(A)〜(D)`、`計画送り`、`前回の指摘`、`変更していない箇所`、`判定不能だった観点`、`分量の目安` / `計画送り` | `本番コードの関数で計算` (ファイル全体) |
| S10 | workflow-1、workflow-2、spec-writer.md、spec-reviewer.md | 全体 | リンク先 `design-depth.md)` | |

`(A)〜(D)` の `〜` は合意要件と同じ U+301C とする。

### 変更しないファイル

- 上の 5 ファイル以外。 [CLAUDE.md](../../../CLAUDE.md)、`.claude/skills/create-github-issue/SKILL.md`、`code-reviewer` など実装ステージのエージェント定義、Phase 1 の design doc と f002〜f007 を含む
- 実装ステージの PR に含まれる実装計画 (`docs/superpowers/plans/` 配下) と判断記録 (`docs/thoughts/` 配下) は除く

## 受け入れ条件

1. `## 検証コマンド` の V1〜V14 が、それぞれ表に書いた期待値を出力する
2. V14 は対象物をコミットした後に実行する (`git diff <rev>...<rev>` は作業ツリーの未コミット変更を含まないため)

## 検証コマンド

PowerShell 7 で、実装ブランチの作業ツリーのルートを現在のディレクトリにして、同じセッションで次の前処理を 1 回実行してから各 V を実行する。 期待値はすべて literal であり、各字句は `### 規約に含める字句` で決めたものである。

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
git fetch origin main
$dd = 'docs/rules/design-depth.md'; $w1 = 'docs/rules/workflow-1-design-stage.md'; $w2 = 'docs/rules/workflow-2-implementation-stage.md'
$sw = '.claude/agents/spec-writer.md'; $sr = '.claude/agents/spec-reviewer.md'
function Body([string]$file) { (Get-Content -LiteralPath $file -Encoding utf8) -join "`n" }
function Sec([string]$file, [string]$heading) {
    $l = [string[]]@(Get-Content -LiteralPath $file -Encoding utf8); $s = [array]::IndexOf($l, $heading)
    if ($s -lt 0) { return '' }; $d = $heading.IndexOf(' '); $e = $l.Count
    for ($i = $s + 1; $i -lt $l.Count; $i++) { if ($l[$i] -match "^#{1,$d} ") { $e = $i; break } }
    ($l[$s..($e - 1)] -join "`n")
}
function Step([int]$n) {
    $l = [string[]]((Sec $w2 '## Issue ごとの手順(順序厳守・スキップ禁止)') -split "`n"); $s = -1; $e = $l.Count
    for ($i = 0; $i -lt $l.Count; $i++) { if ($s -lt 0 -and $l[$i].StartsWith("$n. ")) { $s = $i } elseif ($s -ge 0 -and $l[$i].StartsWith("$($n + 1). ")) { $e = $i; break } }
    if ($s -lt 0) { return '' }; ($l[$s..($e - 1)] -join "`n")
}
function Has([string]$text, [string[]]$words) { foreach ($w in $words) { $text.Contains($w) } }
```

- `Sec` は指定した見出しの行から、次の同じ階層以上の見出しの前までの本文を返す。 `Step` は workflow-2 の `## Issue ごとの手順(順序厳守・スキップ禁止)` の節の中から手順 N の本文を返す。 `Has` は字句ごとに、本文に含まれれば `True`、なければ `False` を 1 行ずつ出力する
- 補助関数は検証用であり、期待値の計算には使わない

| ID | 実行する検証 | 期待値 |
| --- | --- | --- |
| V1 | `Has (Body $dd) @('(A)', '(B)', '(C)', '(D)', '設計で決める', '実装計画で決める', 'オーケストレーター・サブエージェント・開発者が従う手順')` | `True` が 7 行 |
| V2 | `foreach ($k in @('挙動', '競合・異常系', '数値', 'データ形式', '契約', '外部クレート', 'テスト')) { @(Get-Content -LiteralPath $dd -Encoding utf8 \| Where-Object { $_.StartsWith("\| $k \|") }).Count -ge 1 }; Has (Body $dd) @('方針だけ')` | `True` が 8 行 |
| V3 | `Has (Body $dd) @('確かめること', '境界の位置', '対応する合意要件', 'literal な期待値を書かない', '「なし」'); Has (Sec $w1 '### 要件レビューゲート: design doc / feature doc (手順 4)') @('確かめること', '境界の位置', '対応する合意要件'); Has (Sec $sw '## 守ること') @('確かめること', '境界の位置')` | `True` が 10 行 |
| V4 | `foreach ($f in @($w1, $sw, $sr)) { (Body $f).Contains('本番コードの関数で計算') }; Has (Step 2) @('本番コードの関数で計算', '境界の両側'); Has (Step 5) @('literal', '境界の両側')` | `False` が 3 行、続けて `True` が 4 行 |
| V5 | `Has (Body $dd) @('実装計画で決めること'); Has (Sec $w1 '## GitHub Issue 記載事項') @('実装計画で決めること'); Has (Step 2) @('実装計画で決めること', '全項目'); Has (Sec $sw '## 守ること') @('実装計画で決めること')` | `True` が 5 行 |
| V6 | `Has (Step 2) @('差し戻す', 'approved')` | `True` が 2 行 |
| V7 | `Has (Sec $w1 '### 要件レビューゲート: design doc / feature doc (手順 4)') @('(A)〜(D)'); Has (Sec $sr '## 合格基準') @('(A)〜(D)'); Has (Sec $sr '## 判定スタンス') @('書く範囲')` | `True` が 3 行 |
| V8 | `Has (Sec $sr '## 合格基準') @('計画送り'); Has (Sec $sr '## 出力形式') @('計画送り'); Has (Sec $w2 '## 対象 Issue の決定') @('計画送り', '計画送りもない')` | `True` が 4 行 |
| V9 | `Has (Sec $sr '## 入力') @('前回の指摘'); Has (Sec $sr '## 合格基準') @('前回の指摘', '変更していない箇所', '判定不能だった観点'); Has (Sec $w1 '### dispatch の方法') @('前回の指摘', '修正箇所')` | `True` が 6 行 |
| V10 | `Has (Sec $sw '## 守ること') @('書き足さない'); Has (Sec $w1 '### 判定の扱い') @('計画送り')` | `True` が 2 行 |
| V11 | `Has (Body $dd) @('250', 'ゲートではなく'); Has (Sec $sw '## 守ること') @('分量の目安'); Has (Sec $sr '## 合格基準') @('分量の目安')` | `True` が 4 行 |
| V12 | `foreach ($f in @($w1, $w2, $sw, $sr)) { (Body $f).Contains('design-depth.md)') }` | `True` が 4 行 |
| V13 | `Has (Body $dd) @('2026-12-10-phase1-per-feature-review-calls.md', '\| 設計', '\| 計画')` | `True` が 3 行 |
| V14 | `git diff --name-only origin/main...HEAD \| Where-Object { -not $_.StartsWith('docs/superpowers/plans/') -and -not $_.StartsWith('docs/thoughts/') } \| Sort-Object` | 次の 5 行だけ: `.claude/agents/spec-reviewer.md`、`.claude/agents/spec-writer.md`、`docs/rules/design-depth.md`、`docs/rules/workflow-1-design-stage.md`、`docs/rules/workflow-2-implementation-stage.md` |

表のセル内の `\|` は Markdown の表のエスケープであり、実行するコマンドでは `|` と読む。

### 境界の確認

規約が両側を書き分ける切り替わりは、両側の記述がそろっていることを上の検証で確かめる。

| 境界 | 一方の側 | 他方の側 |
| --- | --- | --- |
| 設計で決める / 実装計画で決める | V1 の `設計で決める` | V1 の `実装計画で決める` |
| 設計ステージの規約 / 実装ステージの規約 (旧 (b)(c) の移動) | V4 の `False` 3 行 | V4 の `True` 4 行 |
| 変更した箇所 / 変更していない箇所 (再レビュー) | V9 の `前回の指摘` | V9 の `変更していない箇所` |
| 前回に判定不能だった観点 / それ以外の観点 | V9 の `判定不能だった観点` | V9 の `前回の指摘` |
| 計画送りの有無 (未付与経路の表) | V8 の `## 対象 Issue の決定` の `計画送り` (計画送りがある `PASS` の扱い) | V8 の `## 対象 Issue の決定` の `計画送りもない` (「`PASS` (Minor なし)」の行を Minor も計画送りもない場合に限る定め) |

## 実装計画で決めること

- 各ファイルに加える文面の言い回しと、既存の節の中での配置 (新しい節を設けるか、既存の箇条に加えるか)。 `### 規約に含める字句` の字句と範囲は変えない
- design-depth.md の節の構成と見出しの名前
- design-depth.md に載せる較正例の行の選び方と件数 (`### design-depth.md (新規)` の 6 の条件は満たす)
- 差し戻しの間の実装用 worktree と実装計画のコミットの扱い (破棄するか、`approved` が付き直した後に再利用するか)
- 修正箇所の一覧の書式

## 範囲外

- Phase 1 の既存 feature doc (f002〜f007) と Phase 1 の design doc への遡及適用 (合意要件 10)
- CLAUDE.md、`create-github-issue` スキル、実装ステージのエージェント定義の変更
- 実装計画のレビュー手順の新設 (`## 実装計画で決めること` への回答の有無を別のレビューで確かめること)
