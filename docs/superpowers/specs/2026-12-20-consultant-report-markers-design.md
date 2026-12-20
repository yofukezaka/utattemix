# consultant の相談の報告に目印を付け、#210 の残課題を直す (design doc)

- 日付: 2026-12-20
- 対象: 規約文書 (`docs/rules/`) とエージェント定義 (`.claude/agents/`) の、相談役 consultant にかかわる手順
- Phase: 2 (アプリのコードと Phase の機能に手を付けない。 `CLAUDE.md` の `現在の Phase：2` は変えない)
- 関連文書: [2026-12-20-advisor-replacement-design.md](2026-12-20-advisor-replacement-design.md) と [f100 の feature doc](2026-12-20-f100-consultant-agent.md) (consultant を導入した設計)、[consultant-usage.md](../../rules/consultant-usage.md)、[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md)、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[design-depth.md](../../rules/design-depth.md)

## 背景

- #210 (PR #211、マージ済み) で、組み込みの advisor ツールによる相談を、オーケストレーターが dispatch する相談役 consultant に置き換えた (f100)
- その最終ブランチレビューで、f100 の範囲外として次の 4 点が残った。 出典は [2026-12-20-issue-210-implementation-rulings.md](../../thoughts/2026-12-20-issue-210-implementation-rulings.md) の 4 の「別の Issue に回したもの」である
  - m7: `spec-writer` の自己検証の経路に、workflow-2 の手順 2 の差し戻しがない。 差し戻しはゲートの指摘の反映ではないため、spec-writer.md の経路のどれにも当たらない
  - m9: `code-reviewer` の 3 種類の報告 (判定を決められない、相談した後も決められない、dispatch プロンプトの情報不足) を、オーケストレーターが見分ける目印がない
  - Minor 5: superpowers の implementer のテンプレートが報告の状態を `DONE` / `DONE_WITH_CONCERNS` / `BLOCKED` / `NEEDS_CONTEXT` の 4 つと指示するため、`implementer` が行き詰まっても `BLOCKED` を返すおそれがある。 報告ファイルを使う dispatch では、短い応答の先頭行が `NEEDS_CONSULT` になる保証もない
  - 文面: consultant-usage.md の `## 目的と対象` の 1 文目と consultant の description の「判断に迷った場面で」は、相談する場面を規約が定める場面に絞った f100 の方針と合わない。 spec-writer.md の `## 入力` の「`## 守ること` のとおり」は、どのファイルの節かが読み取れない

## 合意要件

1. `spec-writer.md` の自己検証の経路に、workflow-2 の手順 2 の差し戻し (実装計画の作成中に (A)〜(D) に関わる項目が見つかり、feature doc を直す場合) を加える。 観点は、この修正が次に通る仕様レビューゲートの観点 (feature doc にかかわる範囲) と、要件レビューゲートの観点 2・3 とする。 差し戻しの dispatch で渡すものは、workflow-2 の手順 2 か `spec-writer.md` に書く
2. `code-reviewer` が、判定の代わりに次の 3 種類の報告を返すときは、先頭行に目印を付ける。 `NEEDS_CONSULT` (判定を決められず、相談を求める)、`UNDECIDABLE` (相談した後も決められない)、`NEEDS_CONTEXT` (dispatch プロンプトの情報が足りない)。 この 3 つは通常の判定の出力とは別の報告とする。 先頭行に続けて書く項目は、今の規約のとおり (決められない点と矛盾する文書、または判定できないことと足りない情報) とする
3. オーケストレーターは、`NEEDS_CONSULT` を受けたら consultant-usage.md の `## code-reviewer の判定不能` のとおり相談し、`UNDECIDABLE` を受けたら人間に質問し、`NEEDS_CONTEXT` を受けたら相談せずに足りない情報を補って dispatch し直す。 相談の上限 (1 dispatch あたり 1 回) は変えない
4. workflow-2 の手順 3 で `implementer` を dispatch するときは、プロンプトに「行き詰まったときは `NEEDS_CONSULT` を報告の状態として使う」ことと、報告ファイルを使う場合も短い応答の先頭行を `NEEDS_CONSULT` にすることを書く。 superpowers のテンプレートの 4 つの状態と並ぶ報告として扱う
5. workflow-2 の手順 3・手順 5 で `code-reviewer` を dispatch するときは、2 の目印を使えることをプロンプトに書く
6. consultant-usage.md の `## 目的と対象` の 1 文目と、consultant / consultant-fallback の description にある「判断に迷った場面で」を、規約が定める場面での相談だと分かる言い方に直す。 consultant と consultant-fallback の本文は、最初の見出しの行を除いて同じに保つ
7. `spec-writer.md` の「`## 守ること` のとおり」を「本ファイルの `## 守ること` のとおり」にする
8. superpowers のプラグイン自体は変えない。 相談の上限と相談の場面 (5 つ) は変えない。 `escalation-implementer` に相談の手順を持たせない
9. 規約とエージェント定義の変更なので、Issue・worktree・PR を通して直す

## 設計

手順の詳細と対象ファイルは [f101 の feature doc](2026-12-20-f101-consultant-report-markers.md) に書く。 本節は全体の方針を書く。

- f100 の方針を引き継ぐ。 相談の扱いの正本は consultant-usage.md とし、workflow-2 とエージェント定義はリンクで参照して独自の判定を持たない。 f100 の定めは f101 に写し直さない
- 節の名前 `## code-reviewer の判定不能` と `## implementer の行き詰まり` は変えない。 workflow-2、code-reviewer.md、implementer.md が節の名前で参照しているためである

### spec-writer の差し戻しの経路の自己検証 (合意要件 1)

- spec-writer.md の自己検証の経路 (初回の執筆、要件レビューゲートの指摘の反映、仕様レビューゲートの指摘の反映、合意要件の再転記、feature-id の振り直し) に、workflow-2 の手順 2 の差し戻しの修正を加える
- 差し戻しの修正は、workflow-2 の `## 対象 Issue の決定` の未付与経路で、要件レビューゲートの観点 2・3 を加えた仕様レビューゲートに通る。 そのため、自己検証の観点は、仕様レビューゲートの観点 (feature doc にかかわる範囲) と要件レビューゲートの観点 2・3 とする。 「feature doc にかかわる範囲」は、仕様レビューゲートの指摘の反映の経路と同じ言い方である
- この観点を使うのは差し戻しの最初の修正だけとする。 その後の仕様レビューゲートが `CHANGES_REQUESTED` を返したときの反映は、既存の仕様レビューゲートの指摘の反映の経路になる。 修正が合意要件そのものに及ぶときの design doc の再転記は、既存の合意要件の再転記の経路になる
- 差し戻しの dispatch で渡すものは spec-writer.md の `## 入力` に書き、workflow-2 の手順 2 は参照する。 渡すものは既存の定めから導ける範囲にとどめ、consultant の執筆方針は渡さない (consultant-usage.md の `## 執筆方針の相談` は、未付与経路の feature doc の修正では相談しないと定める)
- 差し戻しの修正で変更してよい範囲は、(A)〜(D) に関わると分かった項目を解消するのに要る箇所に限る。 ほかの依頼 (指摘の反映、feature-id の振り直し) と同じく変更の範囲を限り、要件レビューゲートの観点 1・4〜7 を再審査しない経路に、関係しない書き換えが入らないようにする

### code-reviewer の報告の目印とオーケストレーターの扱い (合意要件 2・3・5)

`code-reviewer` は、判定の代わりに次の 3 種類の報告を返すとき、報告の先頭行に目印を付ける。 判定を返すときは目印を付けない。

| 目印 | 返す場面 | 先頭行に続けて書く項目 | オーケストレーターの扱い |
| --- | --- | --- | --- |
| `NEEDS_CONSULT` | 判定や指摘の深刻度を決められず、相談を求める | 決められない点と、矛盾する文書 (ファイルパスと箇所) | consultant-usage.md の `## code-reviewer の判定不能` のとおり consultant に相談し、推奨案と理由を `SendMessage` で同じ `code-reviewer` に渡す |
| `UNDECIDABLE` | 相談の結果を受け取った後も決められない | 決められない点 | 人間に質問する (consultant-usage.md の `## 人間への質問` の、`code-reviewer` の相談の後も判定を決められない場合) |
| `NEEDS_CONTEXT` | dispatch プロンプトの情報が足りず判定できない | 判定できないことと、足りない情報 | 相談せずに、足りない情報を補って dispatch し直す |

- 3 つの目印の定義とオーケストレーターの扱いの正本は consultant-usage.md の `## code-reviewer の判定不能` に置く。 code-reviewer.md は、自分の定義だけで目印を返せるように同じ目印を持つが、独自の判定は持たない。 code-reviewer.md の「返すのは判定と指摘のみとする」は、目印の報告を返すことと矛盾しない形にする
- 目印の報告はレビューの完了ではない。 判定が返るまで、レビューの対象は未レビューのままである。 目印の報告は、修正ループのラウンドを消費せず、実装ステージのエスカレーションのレビューの失敗にも数えない
- `NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方に当たるときは `NEEDS_CONTEXT` を先に返す。 1 回しかない相談を、材料が欠けたまま使わないためである
- 相談の後に `NEEDS_CONTEXT` を受けたときは、`SendMessage` で同じ `code-reviewer` に情報を補い、相談の数を元に戻さない。 先頭行が目印でなく判定も返していない報告を受けたときは、`SendMessage` で同じ `code-reviewer` に、判定か目印で返し直させる (相談の回数に数えない)
- 相談の上限 (`code-reviewer` の 1 dispatch あたり 1 回) は変えない
- workflow-2 の手順 3・手順 5 で `code-reviewer` を dispatch するときは、目印の報告を判定の代わりに返せることをプロンプトに書く。 手順 3・手順 5 の判定不能の報告の扱いは、3 つの目印で扱いを分ける形に直し、どちらも consultant-usage.md を参照する

### implementer の NEEDS_CONSULT を dispatch プロンプトで伝える (合意要件 4)

- superpowers のテンプレートは変えず (合意要件 8)、workflow-2 の手順 3 で `implementer` を dispatch するときのプロンプトで、行き詰まったときは `NEEDS_CONSULT` を報告の状態として使うことを伝える
- 報告ファイルを使う dispatch でも、短い応答の先頭行を `NEEDS_CONSULT` にする。 consultant-usage.md の `## implementer の行き詰まり` の「先頭行に続けて 5 項目を書く」定めは短い応答に当てはまり、テンプレートの短い応答の行数の指示より優先する
- `NEEDS_CONSULT` は、テンプレートの 4 つの状態と並ぶ 5 つ目の報告の状態として選べる。 扱いは今のとおり `BLOCKED` とは別で、workflow-2 の `## エスカレーション` には直接入らない
- `escalation-implementer` の dispatch には書かない (合意要件 8)

### 文面の修正 (合意要件 6・7)

- consultant-usage.md の `## 目的と対象` の 1 文目と consultant.md の description の「判断に迷った場面で」を、規約が定める場面での相談だと分かる言い方に直す。 consultant-fallback.md の description にはこの語がなく、直すところはない
- consultant.md と consultant-fallback.md の本文は、最初の見出しの行を除いて同じに保つ
- spec-writer.md の `## 入力` の「`## 守ること` のとおり」を「本ファイルの `## 守ること` のとおり」にする

## 範囲外

- superpowers のプラグインの変更 (合意要件 8)
- 相談の上限 (`implementer` の 1 dispatch あたり 2 回、`code-reviewer` の 1 dispatch あたり 1 回、エスカレーションの判断点ごとに 1 回、執筆方針の相談の設計 1 件につき 1 回) と、相談の場面 (consultant-usage.md の `## 目的と対象` が挙げる 5 つ) の変更 (合意要件 8)
- `escalation-implementer` に相談の手順を持たせること (合意要件 8)
- 合意要件が挙げていないファイルの変更: `.claude/agents/implementer.md`、`.claude/agents/escalation-implementer.md`、`.claude/agents/spec-reviewer.md`、`docs/rules/workflow-1-design-stage.md`、`docs/rules/subagent-dispatch.md`、`CLAUDE.md`
- `docs/thoughts/` と既存の design doc / feature doc (`docs/superpowers/specs/`)、既存の実装計画 (`docs/superpowers/plans/`) の書き換え
- アプリのコード、CI の設定

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| `code-reviewer` の報告に目印を付けず、今のまま文面で見分ける | #210 の最終レビューで曖昧さとして指摘された点 (3 種類の報告を見分けられない) が残るため |
| superpowers のテンプレート (subagent-driven-development の implementer-prompt.md の 4 状態) を直す | 外部のプラグインであり、このリポジトリで管理できないため |

## feature doc

要件 2・3・5 は同時に入らないと食い違う。 目印の定義と、目印で分けるオーケストレーターの扱いが別々に入ると、未定義の目印を参照する規約ができる。 要件 1・4・6・7 は同じファイルの別の箇所を直すだけで、分けるとマージ順の依存だけが増える。 そのため 1 つの feature にまとめる。

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f101 | [2026-12-20-f101-consultant-report-markers.md](2026-12-20-f101-consultant-report-markers.md) | spec-writer の差し戻しの経路の自己検証、code-reviewer の 3 種類の報告の目印とオーケストレーターの扱い、implementer と code-reviewer の dispatch プロンプトへの目印の記載、consultant と spec-writer の文面の修正 | なし (f100 はマージ済み) |

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. spec-writer の自己検証の経路に差し戻しを加え、渡すものを書く | f101 | `### spec-writer の差し戻しの経路の自己検証 (合意要件 1)` | 対象 |
| 2. code-reviewer の 3 種類の報告の目印 | f101 | `### code-reviewer の報告の目印とオーケストレーターの扱い (合意要件 2・3・5)` | 対象 |
| 3. 目印ごとのオーケストレーターの扱い | f101 | `### code-reviewer の報告の目印とオーケストレーターの扱い (合意要件 2・3・5)` | 対象 |
| 4. implementer の dispatch プロンプトに `NEEDS_CONSULT` を書く | f101 | `### implementer の NEEDS_CONSULT を dispatch プロンプトで伝える (合意要件 4)` | 対象 |
| 5. code-reviewer の dispatch プロンプトに目印を書く | f101 | `### code-reviewer の報告の目印とオーケストレーターの扱い (合意要件 2・3・5)` | 対象 |
| 6. 「判断に迷った場面で」の言い換えと、consultant と consultant-fallback の本文を同じに保つこと | f101 | `### 文面の修正 (合意要件 6・7)` | 対象 |
| 7. spec-writer.md の「本ファイルの `## 守ること` のとおり」 | f101 | `### 文面の修正 (合意要件 6・7)` | 対象 |
| 8. superpowers、相談の上限と場面、escalation-implementer を変えない | f101 | `## 範囲外` | 対象 (リポジトリの中で確かめられる不変だけ。 superpowers のプラグインはリポジトリの外のため範囲外にだけ書く) |
| 9. Issue・worktree・PR を通して直す | f101 | 本 doc 全体 (進め方) | 対象外 (進め方。 構成) |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f101 | #212 |
