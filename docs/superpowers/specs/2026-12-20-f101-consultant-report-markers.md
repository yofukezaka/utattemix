# f101: consultant の相談の報告に目印を付け、#210 の残課題を直す (feature doc)

- 日付: 2026-12-20
- design doc: [2026-12-20-consultant-report-markers-design.md](2026-12-20-consultant-report-markers-design.md)
- 対象: 規約文書 (`docs/rules/`)、エージェント定義 (`.claude/agents/`)
- 依存: なし (f100 は main (61b0c20) にマージ済み)

## 目的

#210 の最終ブランチレビューで f100 の範囲外として残った 4 点を直す。 `spec-writer` の自己検証の経路に workflow-2 の手順 2 の差し戻しを加える。 `code-reviewer` が判定の代わりに返す 3 種類の報告に目印を付け、オーケストレーターが目印で扱いを分ける。 `implementer` と `code-reviewer` の dispatch プロンプトで目印を伝える。 consultant と spec-writer の文面を直す。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. spec-writer の自己検証の経路に差し戻しを加え、渡すものを書く | `### 差し戻しの経路の自己検証` | 対象 | V1、V2 |
| 2. code-reviewer の 3 種類の報告の目印 | `### code-reviewer の報告の目印` | 対象 | V3 |
| 3. 目印ごとのオーケストレーターの扱い | `### オーケストレーターの扱い` | 対象 | V4 |
| 4. implementer の dispatch プロンプトに `NEEDS_CONSULT` を書く | `### implementer の dispatch プロンプト` | 対象 | V6 |
| 5. code-reviewer の dispatch プロンプトに目印を書く | `### code-reviewer の dispatch プロンプト` | 対象 | V5 |
| 6. 「判断に迷った場面で」の言い換えと、consultant と consultant-fallback の本文を同じに保つこと | `### 文面の修正` | 対象 | V7 |
| 7. spec-writer.md の「本ファイルの `## 守ること` のとおり」 | `### 文面の修正` | 対象 | V8 |
| 8. superpowers、相談の上限と場面、escalation-implementer を変えない | `### 変えないもの` | 対象 (リポジトリの中で確かめられる不変だけ) | V9 |
| 9. Issue・worktree・PR を通して直す | design doc の全体 (進め方) | 対象外 (進め方。 構成) | なし |

## 実装範囲

行番号は main (426868a) の時点の値であり、補助として示す。 箇所は節の名前と引用で特定する。

### 対象ファイル

| ファイル | 変更 |
| --- | --- |
| `docs/rules/consultant-usage.md` | `## 目的と対象` の 1 文目 (8 行) を直す (`### 文面の修正`)。 `## code-reviewer の判定不能` (84〜90 行) に、3 つの目印と、目印ごとのオーケストレーターの扱いを定める (`### code-reviewer の報告の目印`、`### オーケストレーターの扱い`) |
| `docs/rules/workflow-2-implementation-stage.md` | 手順 2 の差し戻しの「未付与経路のうち feature doc を修正する経路 … で修正する」の箇条 (73 行) に、渡すものは spec-writer.md の `## 入力` のとおりとする参照を加える (`### 差し戻しの経路の自己検証`)。 手順 3 (80〜88 行) に、`implementer` と `code-reviewer` の dispatch プロンプトに書くことを加え (`### implementer の dispatch プロンプト`、`### code-reviewer の dispatch プロンプト`)、「`code-reviewer` (task reviewer / scoped re-review) から判定不能の報告を受けたときは」の箇条 (86 行) を 3 つの目印で扱いを分ける形に直す。 手順 5 (97〜102 行) に、`code-reviewer` の dispatch プロンプトに書くことを加え、「`code-reviewer` から判定不能の報告を受けたときは」の箇条 (102 行) を同じ形に直す (`### オーケストレーターの扱い`) |
| `.claude/agents/spec-writer.md` | `## 入力` の「`## 守ること` のとおり」(23 行) を直す (`### 文面の修正`)。 `## 入力` に、差し戻しの修正の依頼で受け取るものの段落を、指摘反映 (25 行) と feature-id の振り直し (27 行) の段落と並べて加える。 `## 守ること` の自己検証の経路 (42〜44 行) に、差し戻しの修正を加える (`### 差し戻しの経路の自己検証`) |
| `.claude/agents/code-reviewer.md` | `## 守ること` の「返すのは判定と指摘のみとする」(14 行) を、判定の代わりに目印の報告を返せることと矛盾しない形に直す。 判定不能の手順 (15〜20 行) に、3 つの目印と先頭行に続けて書く項目を加える (`### code-reviewer の報告の目印`) |
| `.claude/agents/consultant.md` | frontmatter の `description` (3 行) を直す (`### 文面の修正`) |
| `.claude/agents/consultant-fallback.md` | 変更なし。 `description` に「判断に迷った場面で」がなく、本文は consultant.md と同じまま保つ |

### 差し戻しの経路の自己検証

- spec-writer.md の `## 守ること` の自己検証の経路に、workflow-2 の手順 2 の差し戻しの修正 (実装計画の作成中に (A)〜(D) に関わる項目が見つかり、feature doc を直す場合) を加える。 観点は次の 2 つとする。 自己検証は、今の定めのとおり合意要件とこれらの観点で行う
  - 仕様レビューゲートの観点 (workflow-1 の `### 仕様レビューゲート: GitHub Issue (手順 6)`)。 仕様レビューゲートの指摘の反映の経路と同じく、feature doc にかかわる範囲で適用する
  - 要件レビューゲートの観点 2・3 (workflow-1 の `### 要件レビューゲート: design doc / feature doc (手順 4)`)
- 根拠: 差し戻しの修正は、workflow-2 の手順 2 の差し戻しの箇条 (73 行) のとおり、未付与経路で「要件レビューゲートの観点 2・3 を加えた仕様レビューゲート」に通る
- この経路を使うのは、差し戻しの最初の修正の依頼だけとする。 その修正の後の仕様レビューゲートが `CHANGES_REQUESTED` を返したときの反映は、既存の仕様レビューゲートの指摘の反映の経路で自己検証する。 修正が合意要件そのものに及び、design doc の `## 合意要件` を再転記する依頼は、既存の合意要件の再転記の経路 (要件レビューゲートの観点 1〜7) で自己検証する
- 差し戻しの dispatch で渡すものは spec-writer.md の `## 入力` に書く (正本)。 workflow-2 の手順 2 の差し戻しの箇条は、spec-writer.md の `## 入力` を参照し、渡すものを書き写さない。 渡すものは次の 3 つとする
  - 差し戻しの修正であることと、(A)〜(D) に関わると分かった項目とその理由
  - worktree 内の、修正する feature doc の絶対パス (workflow-2 の `## 対象 Issue の決定` の未付与経路の共通事項のとおり)
  - worktree 内の、design doc と、その design doc の全 feature doc の絶対パス (要件レビューゲートの観点 2・3 で比べるため。 workflow-1 の `### dispatch の方法` の比較対象と同じ範囲)
- consultant の執筆方針は渡さない (consultant-usage.md の `## 執筆方針の相談` が、未付与経路での feature doc の修正では相談しないと定めるため)
- spec-writer.md の `## 入力` の差し戻しの段落に、変更してよい範囲の限定として次を書く: (A)〜(D) に関わると分かった項目を解消するのに要る箇所のほかは変更しない。 要る箇所とは、その項目を含む `## 実装計画で決めること` の項目と、それに対応する実装範囲の節と検証項目である

### code-reviewer の報告の目印

- `code-reviewer` は、判定の代わりに次の 3 種類の報告を返すとき、報告の先頭行を目印の語だけにする。 1 つの報告に付ける目印は 1 つとする。 判定を返すときは目印を付けない
  - `NEEDS_CONSULT`: リポジトリと dispatch プロンプトの材料を調べても、判定や指摘の深刻度を決められず、相談を求める。 先頭行に続けて、決められない点と、矛盾する文書 (ファイルパスと箇所) を書く
  - `UNDECIDABLE`: 相談の結果 (推奨案と理由) を受け取った後も決められない。 先頭行に続けて、決められない点を書く
  - `NEEDS_CONTEXT`: dispatch プロンプトの情報が足りず判定できない。 先頭行に続けて、判定できないことと、足りない情報を書く
- `NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方の条件に当たるときは `NEEDS_CONTEXT` を返す。 情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す
- この 3 つは通常の判定の出力とは別の報告である。 判定の中で一部の項目を確かめられなかったと書く報告は判定であり、目印を付けない。 `NEEDS_CONTEXT` は、判定そのものを返せないときに限る。 この境目は consultant-usage.md の `## code-reviewer の判定不能` と code-reviewer.md に書く
- 相談の結果を受け取った後は `NEEDS_CONSULT` を返さない。 決められなければ `UNDECIDABLE` を返す
- 推奨案が一次資料と食い違うときは、今のとおり、目印を返さず一次資料に基づいて判定する
- 3 つの目印の定義の正本は consultant-usage.md の `## code-reviewer の判定不能` に置く。 code-reviewer.md は、自分の定義だけで目印を返せるように同じ目印と続けて書く項目を持ち、「本ファイルは独自の判定を持たない」を保つ
- code-reviewer.md の「返すのは判定と指摘のみとする」は、目印の報告も返すものに含むと読める形にする。 ファイルの編集、コミット、PR やラベルの操作をしないことは変えない
- 目印の報告は判定ではないため、code-reviewer.md の `## 手順の受け取り方` の「判定の形式は dispatch prompt で受け取る」の対象に入らない。 この文は変えない

### オーケストレーターの扱い

- consultant-usage.md の `## code-reviewer の判定不能` に、目印ごとの扱いを定める
  - `NEEDS_CONSULT`: 今の定めのとおり consultant に相談し、推奨案と理由を `SendMessage` で同じ `code-reviewer` に渡す。 consultant と consultant-fallback の dispatch がどちらも失敗したときは、今のとおり人間に質問する (`## 人間への質問`)
  - `UNDECIDABLE`: 人間に質問する。 これは `## 人間への質問` の「`code-reviewer` の相談の後も判定を決められない場合」に当たり、報告は `## エスカレーションの報告` の書式に従う。 `## 人間への質問` に場合を足さない
  - `NEEDS_CONTEXT`: consultant に相談せずに、足りない情報を補って `code-reviewer` を dispatch し直す。 相談の回数は `## 相談の数え方` で数え、`NEEDS_CONTEXT` は相談の回数に数えない。 `NEEDS_CONSULT` の相談の後に `NEEDS_CONTEXT` を受けたときは、`SendMessage` で同じ `code-reviewer` に情報を補う (新しい `Agent` で起動し直さない。 相談の数を元に戻さないため)。 相談の前に受けたときの dispatch し直す手段は限定しない
- 先頭行が目印でなく、判定も返していない報告を受けたときは、`SendMessage` で同じ `code-reviewer` に、判定か 3 つの目印のどれかで返し直させる。 これは相談の回数に数えない
- 相談の上限 (`code-reviewer` の 1 dispatch あたり 1 回) は変えない
- 目印の報告はレビューの完了ではない。 判定が返るまで、レビューの対象 (タスクやブランチ) はレビュー済みにならない。 目印の報告は、手順 3 の修正ループのラウンドを消費せず、workflow-2 の `## エスカレーション` のレビューの失敗にも数えない
- workflow-2 の手順 3 の判定不能の箇条 (86 行) と手順 5 の判定不能の箇条 (102 行) は、3 つの目印で扱いを分ける形に直す。 どちらも consultant-usage.md の `## code-reviewer の判定不能` を参照し、2 か所で食い違う定めを持たない
- `code-reviewer` の `NEEDS_CONTEXT` は、呼び出しが成功して報告が返った場合であり、subagent-dispatch.md の dispatch の失敗に当たらない。 subagent-dispatch.md の `## 対象とする失敗` の `NEEDS_CONTEXT` の文 (superpowers のスキルの手順に従って処理する) にも当たるが、扱い (足りない情報を補って dispatch し直す) が一致するため subagent-dispatch.md は変えない

### code-reviewer の dispatch プロンプト

- workflow-2 の手順 3・手順 5 で `code-reviewer` を dispatch するときは、プロンプトに、判定の代わりに 3 つの目印の報告を返せることを書く。 superpowers のテンプレートは応答を判定から始めるよう指示するため、目印の報告がその判定の代わりになることが伝わる書き方にする
- 対象は、手順 3・手順 5 で `code-reviewer` を dispatch するすべての場合とする: 手順 3 の task reviewer と scoped re-review、実装タスクが 1 件のときに手順 5 の観点を含めてまとめたタスクレビュー、手順 5 の requesting-code-review の code-reviewer と最終ブランチレビュー
- 目印の意味と続けて書く項目は、プロンプトに書き写さず code-reviewer.md を参照させてよい

### implementer の dispatch プロンプト

- workflow-2 の手順 3 で `implementer` を dispatch するときは、プロンプトに次の 2 つを書く
  - 行き詰まったときは `NEEDS_CONSULT` を報告の状態として使うこと
  - 報告ファイルを使う場合も、短い応答の先頭行を `NEEDS_CONSULT` にすること
- 対象は、手順 3 の `implementer` の dispatch すべてとする (最終ブランチレビュー後の修正 dispatch を含む)。 `escalation-implementer` の dispatch には書かない
- 先頭行は `NEEDS_CONSULT` の語だけとし、テンプレートの短い応答の状態の行 (`Status:`) の中に書かない。 報告ファイルを使わない dispatch でも同じとする
- 報告ファイルを使う場合も、consultant-usage.md の `## implementer の行き詰まり` の定め (先頭行に続けて `状況`、`試したこと`、`根拠のファイルパス`、`選択肢`、`これまでの相談の回数` を書く) は短い応答に当てはまり、5 項目を短い応答に書く。 テンプレートの短い応答の行数の指示より、この定めを優先することがプロンプトから読める書き方にする。 根拠: オーケストレーターは報告から 4 つの材料を取り出して相談する (同節)。 テンプレートも `BLOCKED` / `NEEDS_CONTEXT` の詳細は最終の応答に書かせる
- `NEEDS_CONSULT` は、テンプレートの 4 つの状態と並ぶ 5 つ目の報告の状態として選べる。 扱いは今のとおり `BLOCKED` とは別の報告であり、workflow-2 の `## エスカレーション` には直接入らない
- 行き詰まりの定義と相談の上限は、workflow-2 にもプロンプトにも書き写さず、consultant-usage.md と implementer.md を参照させる。 本節の 2 つの指示と、テンプレートの行数の指示より優先する定めはプロンプトに書く

### 文面の修正

- 合意要件 6: consultant-usage.md の `## 目的と対象` の 1 文目と、consultant.md の `description` の「判断に迷った場面で」を、規約が定める場面での相談だと分かる言い方に直す。 満たす条件は次のとおりとする
  - 直した後の文から、相談が consultant-usage.md (規約) の定める場面に限られることが分かる
  - consultant-usage.md の `## 目的と対象`、consultant.md と consultant-fallback.md の `description` に「判断に迷った場面で」が残らない
  - consultant-usage.md の `## 目的と対象` の 2 文目 (相談する 5 つの場面の列挙) は変えない
  - consultant.md の `description` に、オーケストレーターだけが dispatch することと、自動委譲で選ばないことが残る。 consultant-fallback.md の `description` (consultant の dispatch が失敗したときだけ使うこと、オーケストレーターだけが dispatch すること、自動委譲で選ばないこと) は変えない
- consultant.md と consultant-fallback.md の本文 (frontmatter の後) は、最初の見出しの行を除いて同じに保つ。 f101 は 2 つの本文を変えない
- 合意要件 7: spec-writer.md の `## 入力` の「方針を受けたときの扱いは `## 守ること` のとおりとする」(23 行) の「`## 守ること` のとおり」を「本ファイルの `## 守ること` のとおり」にする。 spec-writer.md でこの語があるのは 23 行の 1 か所だけである

### 変えないもの

- superpowers のプラグイン (テンプレートを含む)
- 相談の上限: `implementer` の 1 dispatch あたり 2 回、`code-reviewer` の 1 dispatch あたり 1 回、エスカレーションの判断点ごとに 1 回、執筆方針の相談の設計 1 件につき 1 回
- 相談の場面: consultant-usage.md の `## 目的と対象` の 2 文目が挙げる 5 つ
- `escalation-implementer` は相談の手順を持たない。 escalation-implementer.md と consultant-usage.md の `## escalation-implementer` は変えない
- 節の名前 `## code-reviewer の判定不能` と `## implementer の行き詰まり`
- `### 対象ファイル` の表にない既存のファイル。 特に `.claude/agents/implementer.md`、`.claude/agents/escalation-implementer.md`、`.claude/agents/spec-reviewer.md`、`docs/rules/workflow-1-design-stage.md`、`docs/rules/subagent-dispatch.md`、`CLAUDE.md`、`docs/thoughts/`、`docs/superpowers/specs/` の既存のファイル

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| V1 | spec-writer.md の `## 守ること` の自己検証の経路に workflow-2 の手順 2 の差し戻しの修正があり、観点が仕様レビューゲートの観点 (feature doc にかかわる範囲) と要件レビューゲートの観点 2・3 である。 その修正の後の仕様レビューゲートの `CHANGES_REQUESTED` の反映が既存の仕様レビューゲートの指摘の反映の経路に、合意要件の再転記が既存の再転記の経路 (観点 1〜7) になることが読み取れる | 差し戻しの最初の修正 (差し戻しの経路の観点) と、その後の仕様レビューゲートの指摘の反映 (既存の経路の観点)。 修正が合意要件に及ばない場合と、及んで再転記する場合 | 1 |
| V2 | spec-writer.md の `## 入力` に差し戻しの修正で受け取るもの (差し戻しであることと (A)〜(D) に関わる項目とその理由、worktree 内の修正する feature doc の絶対パス、worktree 内の design doc とその全 feature doc の絶対パス) と、(A)〜(D) に関わると分かった項目を解消するのに要る箇所 (その項目を含む `## 実装計画で決めること` の項目と、対応する実装範囲の節と検証項目) のほかは変更しないことがあり、workflow-2 の手順 2 の差し戻しの箇条がそれを参照し、渡すものを別に定めていない。 差し戻しの修正で consultant の執筆方針を渡さないことが定まっている | なし | 1 |
| V3 | consultant-usage.md の `## code-reviewer の判定不能` と code-reviewer.md が、3 つの目印 (`NEEDS_CONSULT`、`UNDECIDABLE`、`NEEDS_CONTEXT`) を、判定の代わりに返す報告の先頭行の語として定め、目印ごとに続けて書く項目が合意要件 2 のとおり (`UNDECIDABLE` は決められない点だけ) で、1 つの報告に目印が 1 つで、判定を返すときは目印を付けないことが定まっている。 `NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方に当たるときは `NEEDS_CONTEXT` を返し、情報を補った後もなお決められなければ `NEEDS_CONSULT` を返すことが定まっている。 一部の項目を確かめられなかった判定は目印を付けず、`NEEDS_CONTEXT` は判定そのものを返せないときに限ることが、consultant-usage.md と code-reviewer.md に定まっている。 相談の結果を受け取った後は `NEEDS_CONSULT` を返さず `UNDECIDABLE` を返すこと、推奨案が一次資料と食い違うときは目印を返さず一次資料で判定することが定まっている。 code-reviewer.md が独自の判定を持たないことと、「返すのは判定と指摘のみ」が目印の報告と矛盾しないことを保つ | 判定を返す報告 (目印なし) と、判定の代わりに返す報告 (目印あり)。 一部の項目を確かめられなかった判定 (目印なし) と、判定そのものを返せない報告 (`NEEDS_CONTEXT`)。 `NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方に当たる報告 (`NEEDS_CONTEXT`)。 相談の結果を受け取る前 (`NEEDS_CONSULT`) と後 (`UNDECIDABLE`) | 2 |
| V4 | consultant-usage.md の `## code-reviewer の判定不能` が、`NEEDS_CONSULT` で consultant に相談して `SendMessage` で同じ `code-reviewer` に渡すこと、`UNDECIDABLE` で人間に質問すること (`## 人間への質問` の既存の場合に当たり、場合を足していない)、`NEEDS_CONTEXT` で相談せずに足りない情報を補って dispatch し直し、相談の回数に数えないことを定める。 相談の後に `NEEDS_CONTEXT` を受けたときは `SendMessage` で同じ `code-reviewer` に情報を補うことを定める。 先頭行が目印でなく判定も返していない報告を受けたときは、`SendMessage` で同じ `code-reviewer` に判定か 3 つの目印のどれかで返し直させ、相談の回数に数えないことを定める。 `NEEDS_CONSULT` の相談で consultant と consultant-fallback の dispatch がどちらも失敗したら人間に質問することが残る。 目印の報告ではレビューが完了せず、目印の報告が修正ループのラウンドを消費せず、`## エスカレーション` のレビューの失敗にも数えないことが読み取れる。 workflow-2 の手順 3 と手順 5 の判定不能の箇条が、3 つの目印で扱いを分け、どちらも consultant-usage.md を参照し、独自の定めを持たない | 同じ dispatch で相談する前の報告 (`NEEDS_CONSULT` → 相談する) と、相談した後の報告 (`UNDECIDABLE` → 人間に質問する)。 `NEEDS_CONSULT` の相談の consultant の失敗 (consultant-fallback に回す) と consultant-fallback の失敗 (人間に質問する)。 相談の前の `NEEDS_CONTEXT` (手段を限定しない) と、相談の後の `NEEDS_CONTEXT` (`SendMessage` で同じ `code-reviewer` に補う) | 3 |
| V5 | workflow-2 の手順 3 と手順 5 が、`code-reviewer` を dispatch するすべての場合 (task reviewer、scoped re-review、実装タスクが 1 件のときのまとめたタスクレビュー、requesting-code-review の code-reviewer、最終ブランチレビュー) で、判定の代わりに 3 つの目印の報告を返せることをプロンプトに書くよう定める | なし | 5 |
| V6 | workflow-2 の手順 3 が、`implementer` の dispatch (最終ブランチレビュー後の修正 dispatch を含む) のプロンプトに、行き詰まったときは `NEEDS_CONSULT` を報告の状態として使うことと、報告ファイルを使う場合も短い応答の先頭行を `NEEDS_CONSULT` の語だけにすることを書くよう定める。 報告ファイルを使う場合に 5 項目を短い応答に書き、テンプレートの短い応答の行数の指示よりこれを優先することが読み取れる。 `NEEDS_CONSULT` が `BLOCKED` と別の報告で `## エスカレーション` に直接入らないことが残る。 行き詰まりの定義を workflow-2 に書き写していない | `implementer` の dispatch (書く) と `escalation-implementer` の dispatch (書かない)。 報告ファイルを使う dispatch と使わない dispatch (どちらも先頭行は `NEEDS_CONSULT` の語だけ) | 4 |
| V7 | consultant-usage.md の `## 目的と対象`、consultant.md と consultant-fallback.md の `description` に「判断に迷った場面で」が残らず、consultant-usage.md の 1 文目と consultant.md の `description` から相談が規約の定める場面に限られることが分かる。 `## 目的と対象` の 2 文目の 5 つの場面の列挙が変わらない。 consultant.md の `description` にオーケストレーターだけが dispatch することと自動委譲で選ばないことが残り、consultant-fallback.md の `description` が変わらない。 consultant.md と consultant-fallback.md の本文が最初の見出しの行を除いて同じである | なし | 6 |
| V8 | spec-writer.md の `## 入力` の執筆方針の箇条が「本ファイルの `## 守ること` のとおり」と書き、「本ファイルの」を伴わない「`## 守ること` のとおり」が spec-writer.md に残らない | なし | 7 |
| V9 | 相談の上限 (`implementer` 2 回、`code-reviewer` 1 回、エスカレーションの判断点ごとに 1 回、執筆方針の相談の設計 1 件につき 1 回) の記述と、consultant-usage.md の `## 目的と対象` の 2 文目の 5 つの場面が変わらない。 escalation-implementer.md と consultant-usage.md の `## escalation-implementer` が変わらず、escalation-implementer.md に相談の手順がない。 節の名前 `## code-reviewer の判定不能` と `## implementer の行き詰まり` が変わらない。 `### 対象ファイル` の表にない既存のファイルを変更していない | なし | 8 |

## 受け入れ条件

1. `## 検証項目` の V1〜V9 をすべて満たす

## 実装計画で決めること

- 各ファイルの文面と、節の中の配置 (consultant-usage.md の `## code-reviewer の判定不能` の中の目印の定めと扱いの書き方、code-reviewer.md の判定不能の手順の箇条の組み方、workflow-2 の手順 3・手順 5 に加える箇条の位置を含む)
- spec-writer.md の `## 守ること` の「方針が渡されないとき (…)」の括弧書き (41 行) に、差し戻しの修正を並べるか。 差し戻しの修正で方針を渡さないことは `## 入力` の段落で定まり、どちらでも手順は変わらない
- `implementer` と `code-reviewer` の dispatch プロンプトに足す文の文言 (目印の意味をプロンプトに書くか、code-reviewer.md / consultant-usage.md を参照させるかを含む)
- 合意要件 6 の言い換えの文言 (`### 文面の修正` の条件を満たす範囲で決める)
- 各検証項目を確かめる手段 (検証コマンドか目視か) と、その期待値
