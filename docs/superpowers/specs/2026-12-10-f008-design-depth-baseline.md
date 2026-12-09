# f008: 設計ステージの記述深度の基準を規約に定める (feature doc)

- 日付: 2026-12-10
- design doc: [2026-12-10-design-depth-baseline-design.md](2026-12-10-design-depth-baseline-design.md)
- 対象ファイル: `docs/rules/design-depth.md` (新規)、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md)、[spec-writer.md](../../../.claude/agents/spec-writer.md)、[spec-reviewer.md](../../../.claude/agents/spec-reviewer.md)
- 依存: なし

## 目的

設計で決める範囲を (A)〜(D) の判定テストで区切る基準を `docs/rules/design-depth.md` に置き、設計ステージと実装ステージの規約、spec-writer と spec-reviewer の定義をこの基準に合わせる。 設計の範囲外の細部は `## 実装計画で決めること` で実装計画に引き継ぎ、要件レビューゲートが細部の指摘で収束しなくなることを防ぐ。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 本 feature にはコードの変更がないため、`## 検証項目` を観点 7 のテストとする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 判定テスト | `### design-depth.md (新規)` | 対象 | V1 |
| 2. 書く範囲と書かない範囲の表 | `### design-depth.md (新規)` | 対象 | V2 |
| 3. テストは検証項目で書き、観点 7 (b)(c) を移す | `### design-depth.md (新規)`、`### workflow-1`、`### workflow-2`、`### spec-writer.md`、`### spec-reviewer.md` | 対象 | V3、V4 |
| 4. `## 実装計画で決めること` 節と手順 2 での回答、差し戻し | `### design-depth.md (新規)`、`### workflow-1`、`### workflow-2` | 対象 | V5、V6 |
| 5. 合格基準の変更と計画送りの新設 | `### workflow-1`、`### spec-reviewer.md` | 対象 | V7、V8 |
| 6. 再レビューの範囲 | `### workflow-1`、`### spec-reviewer.md` | 対象 | V9 |
| 7. spec-writer は細部を書き足さず計画送りにする | `### workflow-1`、`### spec-writer.md` | 対象 | V10 |
| 8. 250 行の目安 | `### design-depth.md (新規)`、`### spec-writer.md` | 対象 | V11 |
| 9. design-depth.md の配置、参照、較正例 | `### design-depth.md (新規)`、各ファイルの節 | 対象 | V12、V13 |
| 10. f002〜f007 への遡及適用は扱わない | `## 範囲外` | 対象外 (範囲外) | V14 (確認用として持つ) |

## 変更内容

各ファイルに定める内容を示す。 文面と節内の配置は `## 実装計画で決めること` に送る。 (A)〜(D) は合意要件 1 のとおりとする。

### design-depth.md (新規)

`docs/rules/design-depth.md` を新設し、次を定める。 ほかの規約とエージェント定義は、これらを複製せずリンクで参照する。

1. 判定テスト: 2 人の実装者が別々に選んだとき (A)〜(D) のどれかが変わる記述は design doc / feature doc で決め、変わらない記述は実装計画で決める。 (C) はほかの feature が使う型・関数・状態の意味と、マージ順に関わる置き場所を含む
2. 書く範囲と書かない範囲: design doc の表と、feature doc の区分 (挙動、競合・異常系、数値、データ形式、契約、外部クレート、テスト) ごとの表。 内容は design doc の `### 書く範囲と書かない範囲` の 2 つの表のとおりとする。 競合・異常系は方針だけを書く
3. feature doc のテストの書き方: 検証項目の表で書き、各項目に確かめること、境界の位置、対応する合意要件を示す。 literal な期待値を書かない
4. `## 実装計画で決めること` 節の役割: feature doc に置き、設計で決めない細部を 1 項目ずつ書く。 spec-writer が意図して残した細部と、レビューで計画送りに分類された項目を書く。 Issue 本文に転記し、実装計画で全項目に答える
5. 分量の目安: feature doc は 250 行程度。 ゲートではなく、超えたら feature の分割か細部の実装計画への移動を見直す合図とする
6. 較正例: [2026-12-10-phase1-per-feature-review-calls.md](../../thoughts/2026-12-10-phase1-per-feature-review-calls.md) の Phase 1 の判断から作る。 各例に「設計」か「計画」の分類と、該当する (A)〜(D) または該当しない理由を付ける。 「設計」の例と「計画」の例の両方を含め、出典として同ファイルへリンクする

### workflow-1

[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) に次を定める。

- design-depth.md へのリンクを置き、design doc / feature doc の記述深度はそれに従うと定める
- 要件レビューゲートの観点 5: 二通りに解釈できる記述の対象を、(A)〜(D) が変わるものに限る。 TBD / 未定の対象も設計で書く範囲に限り、`## 実装計画で決めること` に書いた項目は対象としない
- 要件レビューゲートの観点 7: (a) は変えない。 (b)(c) を「各検証項目に確かめること・境界の位置・対応する合意要件が示されているか」に置き換える。 (b)(c) の不備の分類を定めた文も合わせて直す
- `### dispatch の方法`: 第 2 ラウンド以降の再レビューでは、前回のレビューの指摘全文と、spec-writer の完了報告のうち指摘ごとの修正箇所を渡す。 `### 判定の扱い` の「補う対象は 4 項目に限る」もこれに合わせる
- `### 判定の扱い`: 計画送りの項目は、オーケストレーターが spec-writer に渡し、spec-writer が feature doc の `## 実装計画で決めること` に追記する。 `PASS` の後は Minor の反映と同じ dispatch で行い、再レビューは要しない。 `CHANGES_REQUESTED` の後はほかの指摘の反映と同じ dispatch で行う。 Issue 登録後に追記した場合は、オーケストレーターが Issue 本文の同じ節を合わせる
- `### 判定の扱い`: 第 2 ラウンド以降の再レビューの範囲は spec-reviewer.md の定めに従うと書く
- `## GitHub Issue 記載事項`: feature doc の `## 実装計画で決めること` を Issue 本文の同名の節に転記する

### workflow-2

[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の `## Issue ごとの手順` に次を定める。

- 手順 2: Issue 本文と feature doc の `## 実装計画で決めること` の全項目に、実装計画の中で答える
- 手順 2: 答える途中で (A)〜(D) に関わると分かった項目があれば、手順 3 に進まず設計ステージに差し戻す。 差し戻しは、Issue の `approved` を外し、`## 対象 Issue の決定` の未付与経路のうち feature doc を修正する経路 (doc 修正専用の worktree、spec-writer による修正、PR のマージ、要件レビューゲートの観点 2・3 を加えた仕様レビューゲート) で行う。 修正が合意要件そのものに及ぶ場合は workflow-1 の `## エスカレーション` の合意要件の再確認に従う。 `approved` が付き直した後、手順 2 からやり直す
- 手順 2: 実装計画のテストは、期待値を literal で書き本番コードの関数で計算しないこと、境界を持つ振る舞いは境界の両側の値で確かめることを満たす (旧観点 7 の (b)(c))。 旧観点 7 にある本番コードの定義 (テストの対象であるクレートのコードで、`#[cfg(test)]` のモジュールと `tests/` 配下を除く) と境界の定義 (閾値・範囲の端・切り替わりの位置) も、この定めとともに workflow-2 に移す
- 手順 5: コードレビューの観点に、テストが手順 2 の前項の 2 点を満たすかを加える。 実装タスクが 1 件の場合のタスクレビューは、既存の定めにより手順 5 の観点を含む

### spec-writer.md

[spec-writer.md](../../../.claude/agents/spec-writer.md) に次を定める。

- `## 守ること`: design-depth.md へリンクし、判定テストで (A)〜(D) が変わらない記述は書かず、残したい細部は `## 実装計画で決めること` に書く
- `## 守ること` のテストの項目: (a) は変えない。 (b)(c) を、検証項目 (確かめること、境界の位置、対応する合意要件) で書き literal な期待値を書かない、に置き換える
- `## 守ること` の「TBD / 未定 / 二通りに解釈できる記述を残さない」: 対象を設計で書く範囲に限る
- `## 守ること`: 指摘に応えるために設計範囲外の細部を書き足さない。 指摘が (A)〜(D) に当たらなければ、計画送りとして `## 実装計画で決めること` に追記する
- `## 守ること`: feature doc の分量は design-depth.md の目安を参照する
- `## 入力`: 指摘反映の依頼で計画送りの項目を受け取ることを加える

### spec-reviewer.md

[spec-reviewer.md](../../../.claude/agents/spec-reviewer.md) に次を定める。

- design-depth.md へのリンクを置き、(A)〜(D) と書く範囲はそれを参照する
- `## 入力`: 第 2 ラウンド以降は、前回の指摘全文と spec-writer の修正箇所を受け取る
- `## 判定スタンス`: 「迷ったら挙げる」と「書かれていないことを探す」を、design-depth.md の書く範囲に限る。 書かない範囲の欠落や曖昧さを Critical / Important にしない
- `## 合格基準` の条件 3: 「二通りに解釈でき、解釈によって (A)〜(D) のどれかが変わる」とする
- `## 合格基準` の条件 5 の段落: 観点 7 の (b)(c) を旧定義で説明している文を、新しい観点 7 に合わせて直す
- `## 合格基準` の格上げの段落: 検証不能な受け入れ条件の条件 3 への格上げを、(A)〜(D) が変わる場合に限る
- `## 合格基準`: 計画送りの区分を新設する。 (A)〜(D) に当たらない曖昧さ・欠落を分類し、`PASS` を妨げず、doc の修正としては求めない
- `## 合格基準`: 第 2 ラウンド以降の再レビューは、前回の指摘の解消と修正で変わった箇所の退行だけを見る。 変更していない箇所への新しい指摘は、条件 1・2 に当たるときだけ Critical / Important とし、それ以外は Minor か計画送りとする
- `## 出力形式`: 計画送りを Critical / Important / Minor と並ぶ区分として列挙する。 再レビューの出力の定めを前項に合わせる

### 変更しないファイル

- 上の 5 ファイル以外。 [CLAUDE.md](../../../CLAUDE.md)、`.claude/skills/create-github-issue/SKILL.md`、`code-reviewer` など実装ステージのエージェント定義、Phase 1 の design doc と f002〜f007 を含む
- 実装ステージの PR に含まれる実装計画 (`docs/superpowers/plans/` 配下) と判断記録 (`docs/thoughts/` 配下) は除く

## 検証項目

確かめ方は、合意要件が名前を決めている語 (下表で「語」として示したもの) の有無を `## 検証コマンド` の `rg` の固定文字列検索で調べることと、対象の節を読んで記述を確かめることとする。 「境界」は、規約が両側を書き分けるべき切り替わりを示し、検証ではその両側の記述があることを確かめる。

| ID | 確かめること | 境界 | 合意要件 |
| --- | --- | --- | --- |
| V1 | `docs/rules/design-depth.md` があり、(A)〜(D) の 4 つと、変わる記述は設計、変わらない記述は実装計画で決めることが書かれている | (A)〜(D) のどれかが変わる / どれも変わらない | 1 |
| V2 | design-depth.md に design doc の表と、7 区分 (挙動、競合・異常系、数値、データ形式、契約、外部クレート、テスト) を行に持つ feature doc の表があり、競合・異常系は方針だけを書くと定めている | 書く列 / 書かない列 | 2 |
| V3 | design-depth.md と spec-writer.md に、テストを検証項目 (確かめること、境界の位置、対応する合意要件) で書き literal な期待値を書かない定めがある。 workflow-1 の観点 7 が (b)(c) を検証項目の記述の確認に置き換えている | なし | 3 |
| V4 | 語「本番コードの関数で計算」が workflow-1、spec-writer.md、spec-reviewer.md に無く、workflow-2 の手順 2 にある。 workflow-2 の手順 5 が、テストが手順 2 の 2 点を満たすかをコードレビューの観点に含めている | 設計ステージの規約から消え、実装ステージの規約に現れる | 3 |
| V5 | 語「`## 実装計画で決めること`」が design-depth.md、workflow-1 の `## GitHub Issue 記載事項`、workflow-2 の手順 2、spec-writer.md にあり、手順 2 が全項目に答えると定めている | なし | 4 |
| V6 | workflow-2 の手順 2 が、(A)〜(D) に関わる項目を手順 3 に進まず差し戻すことと、その経路 (`approved` を外し未付与経路の feature doc 修正で直す) を定めている | (A)〜(D) に関わる項目は差し戻す / 関わらない項目は計画で答える | 4 |
| V7 | spec-reviewer.md の条件 3 と格上げの段落、workflow-1 の観点 5 が、(A)〜(D) が変わる場合に限ると定めている。 `## 判定スタンス` の 2 つの方針が書く範囲に限られている | (A)〜(D) が変わる曖昧さは条件 3 / 変わらない曖昧さは計画送り | 5 |
| V8 | 語「計画送り」が spec-reviewer.md の `## 合格基準` と `## 出力形式` にあり、`PASS` を妨げず doc の修正を求めないと定めている | なし | 5 |
| V9 | spec-reviewer.md が第 2 ラウンド以降の範囲 (前回の指摘の解消、修正箇所の退行) と、変更していない箇所の新しい指摘の分類を定め、workflow-1 の `### dispatch の方法` が前回の指摘全文と修正箇所を渡すと定めている | 変更した箇所 / 変更していない箇所。 条件 1・2 は Critical / Important / それ以外は Minor か計画送り | 6 |
| V10 | spec-writer.md が、指摘に応えて設計範囲外の細部を書き足さず `## 実装計画で決めること` に追記すると定め、workflow-1 の `### 判定の扱い` が計画送りの項目を spec-writer に渡すと定めている | 指摘が (A)〜(D) に当たる / 当たらない | 7 |
| V11 | design-depth.md に 250 行程度の目安があり、ゲートではなく分割か細部の移動を見直す合図と定めている。 spec-writer.md がそれを参照している | 目安を超えても不合格にしない | 8 |
| V12 | workflow-1、workflow-2、spec-writer.md、spec-reviewer.md の 4 ファイルに design-depth.md へのリンクがある | なし | 9 |
| V13 | design-depth.md の較正例に「設計」と「計画」の両方の分類の例があり、各例に (A)〜(D) または該当しない理由が付き、出典の判断記録へのリンクがある | 設計 / 計画 | 9 |
| V14 | `git diff --name-only origin/main...HEAD` の出力が、`## 変更内容` の 5 ファイルと、`docs/superpowers/plans/`・`docs/thoughts/` 配下のファイルだけである。 f002〜f007 の feature doc と CLAUDE.md を含まない | なし | 10 (確認用) |

## 受け入れ条件

1. V1〜V14 をすべて満たす。 語の有無は `## 検証コマンド` で確かめ、それ以外は表の「確かめること」に挙げた節を読んで確かめる
2. V14 は対象物をコミットした後に確かめる (`git diff <rev>...<rev>` は作業ツリーの未コミット変更を含まないため)

## 検証コマンド

PowerShell 7 で、実装ブランチの作業ツリーのルートを現在のディレクトリにして実行する。 検索する語は合意要件が名前を決めている語であり、合否は件数の有無で判定する。

```powershell
git fetch origin main
$designStage = @('docs/rules/workflow-1-design-stage.md', '.claude/agents/spec-writer.md', '.claude/agents/spec-reviewer.md')
$refFiles = @('docs/rules/workflow-1-design-stage.md', 'docs/rules/workflow-2-implementation-stage.md', '.claude/agents/spec-writer.md', '.claude/agents/spec-reviewer.md')
Test-Path -LiteralPath docs/rules/design-depth.md                                           # V1
rg -c -F '本番コードの関数で計算' $designStage                                               # V4 (設計ステージ側)
rg -n -F '本番コードの関数で計算' docs/rules/workflow-2-implementation-stage.md              # V4 (実装ステージ側)
rg -c -F '実装計画で決めること' docs/rules/design-depth.md docs/rules/workflow-1-design-stage.md docs/rules/workflow-2-implementation-stage.md .claude/agents/spec-writer.md   # V5
rg -n -F '計画送り' .claude/agents/spec-reviewer.md                                          # V8
rg -c -F 'design-depth.md' $refFiles                                                         # V12
git diff --name-only origin/main...HEAD                                                      # V14
```

| ID | 合格の条件 |
| --- | --- |
| V1 | `True` |
| V4 (設計ステージ側) | 出力が無い (3 ファイルとも 0 件) |
| V4 (実装ステージ側) | 1 件以上あり、出力の行番号が `## Issue ごとの手順` の手順 2 の範囲にある |
| V5 | 4 ファイルすべてが 1 件以上 |
| V8 | 1 件以上あり、`## 合格基準` と `## 出力形式` の両方の範囲に行がある |
| V12 | 4 ファイルすべてが 1 件以上 |
| V14 | `## 変更内容` の 5 ファイルと、`docs/superpowers/plans/`・`docs/thoughts/` で始まるパスだけが出力される |

## 実装計画で決めること

- 各ファイルに加える文面と、既存の節の中での配置 (新しい節を設けるか、既存の箇条に加えるか)
- design-depth.md の節の構成と見出しの名前
- design-depth.md に載せる較正例の行の選び方と件数
- 差し戻しの間の実装用 worktree と実装計画のコミットの扱い (破棄するか、`approved` が付き直した後に再利用するか)
- 再レビューの dispatch で修正箇所を渡す形式 (spec-writer の完了報告をそのまま渡すか、抜き出すか)

## 範囲外

- Phase 1 の既存 feature doc (f002〜f007) と Phase 1 の design doc への遡及適用 (合意要件 10)
- CLAUDE.md、`create-github-issue` スキル、実装ステージのエージェント定義の変更
- 実装計画のレビュー手順の新設 (`## 実装計画で決めること` への回答の有無を別のレビューで確かめること)
