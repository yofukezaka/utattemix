# advisor ツールの終了に備えて相談役 consultant に置き換える (design doc)

- 日付: 2026-12-20
- 対象: 規約文書 (`docs/rules/`)、エージェント定義 (`.claude/agents/`)、`CLAUDE.md` の、組み込みの `advisor` ツールに依存する手順
- Phase: 2 (アプリのコードと Phase の機能に手を付けない。 `CLAUDE.md` の `現在の Phase：2` は変えない)
- 関連文書: `docs/rules/advisor-usage.md` (置き換える前の規約。 f100 で削除する)、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md)、[subagent-dispatch.md](../../rules/subagent-dispatch.md)、[design-depth.md](../../rules/design-depth.md)

## 背景

- Claude Code の組み込みの `advisor` ツールは 2027-01-05 に終了する
- 今のワークフローは advisor に次の役割を持たせている (main (1fbd58d) の時点)
  - 設計ステージのエスカレーション: レビューゲートの 2 回目で `PASS` に至らないときの相談と、それを受けた 3 回目のレビュー (workflow-1 の `## エスカレーション`)
  - 実装ステージのエスカレーション: 人間に質問する前の相談 (workflow-2 の `## エスカレーション`)
  - `spec-writer` と `spec-reviewer`: 作業前・完了前の相談 (advisor-usage.md の Rule 1)
  - `implementer` と `escalation-implementer`: 行き詰まったときの相談 (1 dispatch あたり最大 2 回。 Rule 2)
  - `code-reviewer`: 判定を決められないときの相談 (1 dispatch あたり最大 1 回。 Rule 3)
- advisor が終了しても、今の規約は「advisor が存在しない」状態として扱い、ワークフローは止まらない。 ただし、設計レビューの 3 回目がなくなり、人間へのエスカレーションが増える。 そこで、相談の役割を、オーケストレーターが dispatch する読み取り専用の相談役サブエージェント `consultant` に移す
- Claude Code では、サブエージェントが別のサブエージェントを dispatch できない。 そのため、サブエージェントが相談を要するときは、オーケストレーターに報告し、オーケストレーターが consultant を dispatch する

## 合意要件

1. `.claude/agents/consultant.md` を新設する。ツールは読み取り専用 (Read, Glob, Grep)、frontmatter は `model: fable`、`effort: high`。あわせて、frontmatter を `model: opus`、`effort: xhigh` とする予備の定義 `.claude/agents/consultant-fallback.md` を新設する (ツールと役割は consultant と同じ)。どちらもオーケストレーターだけが dispatch し、自動委譲では選ばない
2. consultant への dispatch では「状況 / 試したこと / 根拠のファイルパス / 選択肢」を明示して渡す (advisor と違い会話履歴は自動で渡らないため)。consultant は推奨案と理由を返す
3. fable が使用量の上限などで consultant の dispatch に失敗したら、consultant-fallback を dispatch する。それも失敗したら人間に質問する
4. 設計ステージのエスカレーション: advisor への相談を consultant の dispatch に置き換える。「2 回目で PASS しなければ相談 → 3 回目のレビューを 1 回だけ」の回数規定は維持する。レビュー以外の理由で判断できない場合と dispatch 失敗時も同様
5. 実装ステージのエスカレーション: 人間に聞く前の相談先を consultant に置き換える。エスカレーションに入る 4 条件は変えない
6. implementer が行き詰まったとき (同一原因で 3 回連続失敗): 作業を止めて状況をオーケストレーターに報告する。オーケストレーターが consultant に相談し、助言を `SendMessage` で implementer に返す。相談は 1 dispatch あたり最大 2 回
7. escalation-implementer は相談手順を持たない
8. code-reviewer が判定を決められないとき: 決められない点と矛盾する文書をオーケストレーターに報告し、オーケストレーターが consultant に相談して結果を渡し判定させる。1 dispatch あたり最大 1 回。dispatch プロンプトの情報不足による判定不能は、現行どおり不足情報を報告する
9. spec-writer: 書き始める前に解釈と前提を完了報告に書き、完了前に合意要件と該当するゲートの観点で自己検証する手順を定義に加える
10. spec-reviewer: 判定はリポジトリの一次資料に基づき、決めきれない点は根拠を添えて指摘に書く
11. `docs/rules/advisor-usage.md` を削除し、consultant の使い方を定める `docs/rules/consultant-usage.md` に置き換える。エージェント定義の `tools` の `advisor`、CLAUDE.md の `advisor` 節とモデル指定の節 (consultant の行を追加)、workflow-1・workflow-2・subagent-dispatch.md から advisor への言及をなくす。`docs/thoughts/` と既存の design doc / feature doc は過去の記録として書き換えない
12. エスカレーション報告の「観測した advisor の状態」は、「consultant への相談の有無と結果」に置き換える
13. 2027-01-05 より前に main へ反映する

## 設計

手順の詳細と対象ファイルは [f100 の feature doc](2026-12-20-f100-consultant-agent.md) に書く。 本節は全体の方針を書く。

### 相談の流れ (合意要件 1・2・6・8)

- consultant を dispatch するのはオーケストレーターだけとする。 サブエージェント (`implementer`、`code-reviewer`) は相談を要するときに作業を止めてオーケストレーターに報告し、オーケストレーターが consultant を dispatch して、結果を `SendMessage` で同じサブエージェントに返す
- consultant は会話履歴を受け取らないので、オーケストレーターは「状況 / 試したこと / 根拠のファイルパス / 選択肢」を dispatch プロンプトに明示する。 consultant は根拠のファイルを自分で読み、推奨案と理由を返す
- consultant の推奨案は判断の材料であり、人間の確認に代わらない。 推奨案に従っても破壊的操作が必要なままなら、人間に質問する
- 推奨案が一次資料 (ファイルの記述、実行の結果) と食い違うときは、一次資料を優先する (advisor-usage.md の `# For executer` と Rule 3 の扱いを引き継ぐ)
- consultant の使い方 (いつ dispatch するか、渡すもの、回数の上限、失敗したときの扱い) の正本は `docs/rules/consultant-usage.md` とし、workflow-1・workflow-2・各エージェント定義はリンクで参照する。 advisor-usage.md と同じく、ほかの文書は独自の判定を持たない

### 予備の定義と dispatch の失敗 (合意要件 1・3)

- 予備の定義 `consultant-fallback` (opus / xhigh。 ツールと役割は consultant と同じ) を用意する。 model と effort は、ほかのサブエージェントと同じく定義ファイルの frontmatter だけで管理し、dispatch 時に `model` も `effort` も渡さない。 consultant と consultant-fallback もこの方針の対象に加える
- consultant と consultant-fallback の dispatch の失敗は、consultant-usage.md が扱い、subagent-dispatch.md の「同じ判断点で即時に 1 回だけ再試行」の対象から外す。 consultant の dispatch が失敗したら、consultant を再試行せず、consultant-fallback を dispatch する。 それも失敗したら人間に質問する
- 呼び出しは返ったが推奨案を含まない dispatch も失敗として扱い、consultant-fallback に回す。 consultant-fallback も推奨案を返さなければ人間に質問する
- consultant と consultant-fallback の dispatch の失敗を理由に、エスカレーションの相談の手順に戻って consultant に相談し直すことはしない。 相談の失敗から相談に戻る循環を作らない
- consultant と consultant-fallback の dispatch がどちらも失敗したときと、`code-reviewer` の相談の後も判定を決められないときの人間への質問は、実装ステージでは 4 条件のエスカレーションと、subagent-dispatch.md の再試行も失敗してエスカレーションに入る場合と並んで、自律実行を中断してよい場合とし (workflow-2 が個別にユーザーへの確認を定める箇所 (worktree の削除など) はこの対象外)、報告は `### エスカレーションの報告 (合意要件 12)` の書式に従う。 workflow-2 の「自律実行を中断してよい唯一の条件」の文は、これと矛盾しない形に直す
- 本 doc と f100 で「consultant に相談する」と書くときは、consultant の dispatch が失敗して consultant-fallback に相談した場合を含む。 回数の上限も 2 つを合わせて数える

### 回数 (合意要件 4・5・6・8)

| 場面 | 相談の回数 | 上限を超えた後・相談で解決しないとき |
| --- | --- | --- |
| 設計ステージのレビューゲート | 2 回目のレビューで `PASS` に至らないときに 1 回 | 助言を反映して 3 回目のレビューを 1 回だけ行い、それでも `PASS` に至らなければ人間に質問する |
| 設計ステージのレビュー以外の判断不能・dispatch の失敗 | 判断点ごとに 1 回 | 人間に質問する |
| 実装ステージのエスカレーション (4 条件) | 判断点ごとに 1 回 | 人間に質問する |
| `implementer` の行き詰まり | 1 dispatch あたり最大 2 回 | `implementer` は `BLOCKED` を報告し、オーケストレーターは superpowers のスキルの手順で扱う |
| `code-reviewer` の判定不能 | 1 dispatch あたり最大 1 回 | 相談の結果を添えて人間に質問する |

- `implementer` と `code-reviewer` の「1 dispatch あたり」は、`Agent` で起動してから最終の完了報告を返すまでの 1 体のサブエージェントを単位とし、`SendMessage` による継続を含む。 相談の結果を `SendMessage` で渡して再開させても、数は元に戻らない
- `implementer` は、相談の結果を受け取った時点で連続失敗の数を 0 に戻す。 相談の後に同じ原因で新たに 3 回続けて失敗したら、また行き詰まったとする
- `implementer` と `code-reviewer` の相談で解決しなかった同じ問題がエスカレーションに至ったときは、エスカレーションで consultant に再び相談せず、相談の結果を添えて人間に質問する。 同じ問いを同じ材料で繰り返さないためである
- `escalation-implementer` は相談の手順を持たない (合意要件 7)。 行き詰まりは完了報告の未解消の問題として返し、オーケストレーターは修正ループと実装ステージのエスカレーションの手順で扱う

### エスカレーションの報告 (合意要件 12)

- 人間へのエスカレーションの報告は、「状況 / 試したこと / 選択肢と推奨案」に、「consultant への相談の有無と結果」を添える。 相談したときは推奨案の要旨と、それでも解決しなかった理由を書く。 相談しなかったときは、その理由 (consultant と consultant-fallback の dispatch がどちらも失敗した、または同じ問題を `implementer` / `code-reviewer` の相談で相談済みである) を書く
- 設計ステージと実装ステージで同じ書き方にする

### サブエージェント自身の検証 (合意要件 9・10)

- `spec-writer` と `spec-reviewer` は作業前・完了前の相談をなくし、自己検証の手順に代える。 完了後の第三者の確認はレビューゲートが担う
- `spec-writer` は、書き始める前に合意要件の解釈と前提を書き出して完了報告に含め、完了前に合意要件と該当するゲートの観点で自己検証し、その結果を完了報告に含める
- `spec-reviewer` は、判定をリポジトリの一次資料 (渡された doc と Issue、`Read` / `Glob` / `Grep` で確かめた規約・コード) に基づかせ、決めきれない点は根拠を添えて指摘に書く

### 反映の期日 (合意要件 13)

- f100 は 2027-01-05 より前に main にマージする。 advisor の終了後に規約が advisor を参照したまま残ると、設計レビューの 3 回目が消え、人間へのエスカレーションが増えるためである

## 範囲外

- `docs/thoughts/` と既存の design doc / feature doc (`docs/superpowers/specs/`)、既存の実装計画 (`docs/superpowers/plans/`) の advisor への言及の書き換え (合意要件 11)
- サブエージェントから consultant を直接 dispatch すること (Claude Code ではできない)
- `spec-writer`・`spec-reviewer`・`escalation-implementer` の consultant への相談
- レビューゲートのラウンドの上限、実装ステージのエスカレーションの 4 条件、修正ループの round の数の変更
- アプリのコード、CI の設定

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| consultant を opus / xhigh に固定する | レビュアー (opus / high) と同じモデルになり、より強い目としての効果が薄い。 fable は週ごとの使用量上限があるが、consultant はエスカレーションのときだけ呼ぶので回数が少なく、上限のときは予備の consultant-fallback (opus / xhigh) を dispatch する (合意要件 3) |
| サブエージェントから直接 consultant を呼ぶ | Claude Code ではサブエージェントが別のサブエージェントを dispatch できない。 オーケストレーターを経由する |
| `spec-writer` / `spec-reviewer` にも作業前・完了前の consultant への相談を残す | サブエージェントから呼べないうえ、完了後の第三者の確認はレビューゲートが担う。 自己検証の手順で代える (合意要件 9・10) |
| `escalation-implementer` にも相談を残す | すでに上位のモデル (fable) であり、dispatch されること自体が行き詰まりの扱いである (合意要件 7) |
| 何もしない (「advisor が存在しない」状態の扱いに任せる) | ワークフローは止まらないが、設計レビューの 3 回目がなくなり、人間へのエスカレーションが増え、質が落ちる |

## feature doc

advisor-usage.md の削除と、各規約・エージェント定義からの advisor への言及の除去は、同時に入らないとリンク切れや規約の間の矛盾が生じ、独立してマージできない。 そのため 1 つの feature にまとめる。

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f100 | [2026-12-20-f100-consultant-agent.md](2026-12-20-f100-consultant-agent.md) | consultant と consultant-fallback の定義と consultant-usage.md を作り、advisor-usage.md を消して、規約・エージェント定義・CLAUDE.md の相談の手順を consultant に置き換える | なし |

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. consultant.md (fable / high) と consultant-fallback.md (opus / xhigh) の新設 (読み取り専用、オーケストレーターだけが dispatch) | f100 | `### 相談の流れ (合意要件 1・2・6・8)`、`### 予備の定義と dispatch の失敗 (合意要件 1・3)` | 対象 |
| 2. dispatch で 4 つの材料を渡し、推奨案と理由を返す | f100 | `### 相談の流れ (合意要件 1・2・6・8)` | 対象 |
| 3. consultant の dispatch の失敗で consultant-fallback を dispatch し、それも失敗したら人間に質問する | f100 | `### 予備の定義と dispatch の失敗 (合意要件 1・3)` | 対象 |
| 4. 設計ステージのエスカレーションの相談先を consultant にし、回数規定を保つ | f100 | `### 回数 (合意要件 4・5・6・8)` | 対象 |
| 5. 実装ステージのエスカレーションの相談先を consultant にし、4 条件を保つ | f100 | `### 回数 (合意要件 4・5・6・8)` | 対象 |
| 6. implementer の行き詰まりの報告と、オーケストレーター経由の相談 (最大 2 回) | f100 | `### 相談の流れ (合意要件 1・2・6・8)`、`### 回数 (合意要件 4・5・6・8)` | 対象 |
| 7. escalation-implementer は相談手順を持たない | f100 | `### 回数 (合意要件 4・5・6・8)` | 対象 |
| 8. code-reviewer の判定不能の報告と、オーケストレーター経由の相談 (最大 1 回) | f100 | `### 相談の流れ (合意要件 1・2・6・8)`、`### 回数 (合意要件 4・5・6・8)` | 対象 |
| 9. spec-writer の解釈・前提の記録と自己検証 | f100 | `### サブエージェント自身の検証 (合意要件 9・10)` | 対象 |
| 10. spec-reviewer の一次資料に基づく判定 | f100 | `### サブエージェント自身の検証 (合意要件 9・10)` | 対象 |
| 11. advisor-usage.md の削除と consultant-usage.md への置き換え、advisor への言及の除去 | f100 | `### 相談の流れ (合意要件 1・2・6・8)`、`## 範囲外` | 対象 |
| 12. エスカレーション報告を「consultant への相談の有無と結果」にする | f100 | `### エスカレーションの報告 (合意要件 12)` | 対象 |
| 13. 2027-01-05 より前に main へ反映する | f100 | `### 反映の期日 (合意要件 13)` | 対象外 (期日。 構成) |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f100 | #210 |
