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
9. spec-writer: consultant から受け取った執筆方針を前提に書き、調べた一次資料が方針と食い違ったら一次資料に従い、食い違った点と理由を完了報告に書く。完了前に合意要件と該当するゲートの観点で自己検証する手順を定義に加える
10. spec-reviewer: 判定はリポジトリの一次資料に基づき、決めきれない点は根拠を添えて指摘に書く
11. `docs/rules/advisor-usage.md` を削除し、consultant の使い方を定める `docs/rules/consultant-usage.md` に置き換える。エージェント定義の `tools` の `advisor`、CLAUDE.md の `advisor` 節とモデル指定の節 (consultant の行を追加)、workflow-1・workflow-2・subagent-dispatch.md から advisor への言及をなくす。`docs/thoughts/` と既存の design doc / feature doc は過去の記録として書き換えない
12. エスカレーション報告の「観測した advisor の状態」は、「consultant への相談の有無と結果」に置き換える
13. 2027-01-05 より前に main へ反映する
14. 設計ステージで初回の執筆を依頼する前に、オーケストレーターは consultant に執筆方針をまとめさせ、spec-writer への初回の dispatch で渡す。渡す材料は spec-writer への初回の dispatch と同じとする。方針の中身は、doc の構成、feature の分け方、リポジトリで裏取りが必要な点、書き漏らしやすい境界や例外の 4 つとする。consultant は合意要件とユーザーが選んだ方式を変えず、合意要件の矛盾や抜けに気づいたら指摘だけを返す (オーケストレーターは手順 2 に戻る)。方針をまとめさせるのは設計 1 件につき 1 回とし、指摘の反映では呼ばない。consultant と consultant-fallback の dispatch がどちらも失敗したら、方針なしで spec-writer に依頼し、そのことをユーザーに伝える (合意要件 3 の「人間に質問する」の例外)
15. spec-writer の frontmatter の `effort` を medium から high に上げ、CLAUDE.md のモデル指定の節も合わせる
16. spec-reviewer の frontmatter の `effort` を high から xhigh に上げ、CLAUDE.md のモデル指定の節も合わせる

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
- consultant と consultant-fallback の dispatch の失敗は、consultant-usage.md が扱い、subagent-dispatch.md の「同じ判断点で即時に 1 回だけ再試行」の対象から外す。 consultant の dispatch が失敗したら、consultant を再試行せず、consultant-fallback を dispatch する。 それも失敗したら人間に質問する。 ただし、合意要件 14 の執筆方針の相談では人間に質問せず、方針なしで進める (`### 執筆方針の相談 (合意要件 14)`)
- 呼び出しは返ったが推奨案を含まない dispatch も失敗として扱い、consultant-fallback に回す。 consultant-fallback も推奨案を返さなければ人間に質問する
- consultant と consultant-fallback の dispatch の失敗を理由に、エスカレーションの相談の手順に戻って consultant に相談し直すことはしない。 相談の失敗から相談に戻る循環を作らない
- consultant と consultant-fallback の dispatch がどちらも失敗したとき (執筆方針の相談を除く) と、`code-reviewer` の相談の後も判定を決められないときの人間への質問は、実装ステージでは 4 条件のエスカレーションと、subagent-dispatch.md の再試行も失敗してエスカレーションに入る場合と並んで、自律実行を中断してよい場合とし (workflow-2 が個別にユーザーへの確認を定める箇所 (worktree の削除など) はこの対象外)、報告は `### エスカレーションの報告 (合意要件 12)` の書式に従う。 workflow-2 の「自律実行を中断してよい唯一の条件」の文は、これと矛盾しない形に直す
- 本 doc と f100 で「consultant に相談する」と書くときは、consultant の dispatch が失敗して consultant-fallback に相談した場合を含む。 回数の上限も 2 つを合わせて数える

### 回数 (合意要件 4・5・6・8)

| 場面 | 相談の回数 | 上限を超えた後・相談で解決しないとき |
| --- | --- | --- |
| 設計ステージの執筆方針 (合意要件 14) | 設計 1 件につき 1 回 (方針が返った相談だけを数える) | 指摘の反映では呼ばない。 dispatch がどちらも失敗したら方針なしで `spec-writer` に依頼し、ユーザーに伝える。 合意要件を変えずに再確認した後の再依頼でも指摘だけが返ったら、方針なしで `spec-writer` に依頼し、そのことと指摘の要旨をユーザーに伝える |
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

### 執筆方針の相談 (合意要件 14)

- 設計ステージの手順 2 で合意要件の確認を得た後、`spec-writer` に初回の執筆を依頼する前に、オーケストレーターは consultant に執筆方針をまとめさせ、`spec-writer` への初回の dispatch で方針を渡す
- 渡す材料は、`spec-writer` への初回の dispatch と同じ (合意要件、却下した代替案と理由、参照すべきファイルパス、書式の参考、design doc のファイル名・feature-id の開始番号・feature 分割の方針) とする。 外部クレートにかかわる設計では、`spec-writer` に渡すのと同じく、クレートのソースの場所 (`cargo metadata` の `manifest_path`) も渡す。 この相談では、合意要件 2 の 4 つの材料はこれらの材料で渡す (状況は合意要件と依頼する doc、試したことは却下した代替案、根拠のファイルパスは参照すべきファイルと書式の参考、選択肢は feature 分割の方針と却下した代替案に当たる)
- consultant は推奨案と理由に代えて、doc の構成、feature の分け方、リポジトリで裏取りが必要な点、書き漏らしやすい境界や例外の 4 つからなる執筆方針を返す
- consultant は合意要件とユーザーが選んだ方式を変えない。 合意要件の矛盾や抜けに気づいたら、方針を返さずに指摘だけを返す。 指摘だけの返答は `### 予備の定義と dispatch の失敗` の「推奨案を含まない dispatch」に当たらず、consultant-fallback に回さない。 オーケストレーターは手順 2 に戻り、合意要件をユーザーに確かめ直した後に、改めて方針をまとめさせる
- ユーザーが合意要件を変えずに再確認したときは、再依頼の dispatch に、前回の指摘の内容と、ユーザーが変更なしと確認したことを明示する。 consultant はその点を再び指摘せずに方針を返す。 再依頼でも指摘だけが返ったら、方針なしで `spec-writer` に依頼し、そのことと返った指摘の要旨をユーザーに伝える (返答を待たずに続ける)。 再依頼で返った指摘が前回と別の指摘でも同じ扱いとする。 指摘の要旨を伝えるのは、ユーザーが方針なしで進めてよいかを判断できるようにするためである
- consultant が執筆方針の相談での振る舞い (方針の 4 つの中身、合意要件と方式を変えないこと、指摘だけを返すこと、確認済みの指摘を繰り返さないこと) を自分の定義だけで知れるよう、consultant.md と consultant-fallback.md に定める
- 方針をまとめさせるのは設計 1 件につき 1 回とする。 回数に数えるのは方針が返った相談だけで、指摘だけが返った相談は数えない。 指摘の反映 (要件レビューゲート・仕様レビューゲートの指摘、計画送り、`PASS` 後の Minor)、feature-id の振り直し、実装ステージの未付与経路での feature doc の修正、合意要件の再転記では呼ばない
- consultant と consultant-fallback の dispatch がどちらも失敗したら (推奨案に当たる方針を含まずに返った場合を含む)、方針なしで `spec-writer` に依頼し、そのことをユーザーに伝える。 合意要件 3 の「人間に質問する」の例外であり、ユーザーの返答を待たずに設計ステージを続ける。 `### エスカレーションの報告` の書式は使わない
- superpowers:brainstorming との関係: この相談は手順 2 と `spec-writer` への dispatch の間に挟むだけである。 ユーザーが方式を選ぶこと、承認の前に doc を作らないことという brainstorming の決まりには触れない。 consultant が合意要件や方式を蒸し返さないことで、この決まりを保つ

### サブエージェント自身の検証 (合意要件 9・10)

- `spec-writer` と `spec-reviewer` は、執筆中・レビュー中に consultant に相談しない。 `spec-writer` は書く前の方針をオーケストレーター経由で受け取り (合意要件 14)、完了前は自己検証で確かめる。 完了後の第三者の確認はレビューゲートが担う
- `spec-writer` は、consultant から受け取った執筆方針を前提に書く。 調べた一次資料が方針と食い違ったら一次資料に従い、食い違った点と理由を完了報告に書く。 方針が渡されなかったとき (指摘の反映、feature-id の振り直し、合意要件の再転記、consultant と consultant-fallback の dispatch がどちらも失敗したとき、再依頼でも指摘だけが返ったとき) は方針なしで書く。 完了前に合意要件と該当するゲートの観点で自己検証し、その結果を完了報告に含める
- `spec-reviewer` は、判定をリポジトリの一次資料 (渡された doc と Issue、`Read` / `Glob` / `Grep` で確かめた規約・コード) に基づかせ、決めきれない点は根拠を添えて指摘に書く

### spec-writer と spec-reviewer の effort (合意要件 15・16)

- `spec-writer` の frontmatter の `effort` を medium から high に、`spec-reviewer` の frontmatter の `effort` を high から xhigh に上げる。 model はどちらも opus のままとする
- `CLAUDE.md` の `## サブエージェントのモデル指定` と、workflow-2 の `## サブエージェントの dispatch` の表の `spec-writer` の行を、上げた後の値に合わせる

### 反映の期日 (合意要件 13)

- f100 は 2027-01-05 より前に main にマージする。 advisor の終了後に規約が advisor を参照したまま残ると、設計レビューの 3 回目が消え、人間へのエスカレーションが増えるためである

### マージから advisor の終了までの扱い (合意要件 11・13)

- `implementer`・`escalation-implementer`・`code-reviewer` の定義は frontmatter に `tools` の行を持たず、ツールをすべて受け継ぐ。 f100 で advisor の呼び出しを制限する行を除くため、マージから 2027-01-05 までの間、この 3 つは受け継いだ advisor を制限なく使えるままになる。 これを許容する
- 理由: 期間は約 2 週間で、害は相談が増えることにとどまり、強いモデルの助言が得られる分むしろ有益である。 advisor を名指しで禁じる設定は、合意要件 11 の advisor への言及の除去と衝突する
- そのため、advisor がエージェント定義に無いことは、`tools` の行の文字列に advisor が無いこと (行が無ければ満たす) で確かめ、実際に使えるツールに advisor が無いことは求めない

## 範囲外

- `docs/thoughts/` と既存の design doc / feature doc (`docs/superpowers/specs/`)、既存の実装計画 (`docs/superpowers/plans/`) の advisor への言及の書き換え (合意要件 11)
- サブエージェントから consultant を直接 dispatch すること (Claude Code ではできない)
- `spec-writer` の執筆中と `spec-reviewer` のレビュー中の consultant への相談、`escalation-implementer` の consultant への相談 (`spec-writer` が受け取るのは合意要件 14 の執筆方針だけ)
- `spec-reviewer` と `spec-writer` の model の変更 (どちらも opus のまま)
- レビューゲートのラウンドの上限、実装ステージのエスカレーションの 4 条件、修正ループの round の数の変更
- アプリのコード、CI の設定

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| consultant を opus / xhigh に固定する | レビュアー (opus / high) と同じモデルになり、より強い目としての効果が薄い。 fable は週ごとの使用量上限があるが、consultant はエスカレーションのときだけ呼ぶので回数が少なく、上限のときは予備の consultant-fallback (opus / xhigh) を dispatch する (合意要件 3) |
| サブエージェントから直接 consultant を呼ぶ | Claude Code ではサブエージェントが別のサブエージェントを dispatch できない。 オーケストレーターを経由する |
| `spec-writer` / `spec-reviewer` が作業前・完了前に consultant へ相談する | サブエージェントから呼べない。 書く前の方針はオーケストレーターが consultant にまとめさせて渡し (合意要件 14)、完了後の第三者の確認はレビューゲートが担う。 完了前は自己検証の手順で代える (合意要件 9・10) |
| 完了前の自己検証と、書き始める前の解釈・前提の記録だけで代える (旧案) | advisor の実績 (2026-12-09〜12-20、助言が返った 233 回) のうち 184 回が `spec-writer` / `spec-reviewer` の呼び出しで、`spec-writer` の 75 回中 74 回は「調べ終えて書き始める直前」だった。 完了前の確認としての呼び出しは 1〜2 回だった。 旧案では、実際に使われていた「書く前に方針を強いモデルに確かめる」役割が失われる。 そのため合意要件 14 を加えた |
| `spec-writer` に方針メモを返させ、consultant に確かめさせてから書かせる 2 段方式 | `spec-writer` とオーケストレーターと consultant の往復のオーバーヘッドが大きい。 オーケストレーターが初めに consultant に方針をまとめさせて渡す (合意要件 14) |
| `spec-reviewer` を fable にする | fable は週ごとの使用量上限で週の後半に使えない。 opus のまま effort を xhigh に上げ (合意要件 16)、書いた後の解釈のずれは `spec-reviewer` が拾う |
| `escalation-implementer` にも相談を残す | すでに上位のモデル (fable) であり、dispatch されること自体が行き詰まりの扱いである (合意要件 7) |
| 何もしない (「advisor が存在しない」状態の扱いに任せる) | ワークフローは止まらないが、設計レビューの 3 回目がなくなり、人間へのエスカレーションが増え、質が落ちる |

## feature doc

advisor-usage.md の削除と、各規約・エージェント定義からの advisor への言及の除去は、同時に入らないとリンク切れや規約の間の矛盾が生じ、独立してマージできない。 そのため 1 つの feature にまとめる。

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f100 | [2026-12-20-f100-consultant-agent.md](2026-12-20-f100-consultant-agent.md) | consultant と consultant-fallback の定義と consultant-usage.md を作り、advisor-usage.md を消して、規約・エージェント定義・CLAUDE.md の相談の手順を consultant に置き換える。 設計ステージの執筆方針の相談を加え、spec-writer と spec-reviewer の effort を上げる | なし |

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
| 9. spec-writer が執筆方針を前提に書き、一次資料との食い違いを報告し、自己検証する | f100 | `### サブエージェント自身の検証 (合意要件 9・10)` | 対象 |
| 10. spec-reviewer の一次資料に基づく判定 | f100 | `### サブエージェント自身の検証 (合意要件 9・10)` | 対象 |
| 11. advisor-usage.md の削除と consultant-usage.md への置き換え、advisor への言及の除去 | f100 | `### 相談の流れ (合意要件 1・2・6・8)`、`### マージから advisor の終了までの扱い (合意要件 11・13)`、`## 範囲外` | 対象 |
| 12. エスカレーション報告を「consultant への相談の有無と結果」にする | f100 | `### エスカレーションの報告 (合意要件 12)` | 対象 |
| 13. 2027-01-05 より前に main へ反映する | f100 | `### 反映の期日 (合意要件 13)` | 対象外 (期日。 構成) |
| 14. 初回の執筆の前に consultant に執筆方針をまとめさせて spec-writer に渡す | f100 | `### 執筆方針の相談 (合意要件 14)` | 対象 |
| 15. spec-writer の effort を high に上げる | f100 | `### spec-writer と spec-reviewer の effort (合意要件 15・16)` | 対象 |
| 16. spec-reviewer の effort を xhigh に上げる | f100 | `### spec-writer と spec-reviewer の effort (合意要件 15・16)` | 対象 |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f100 | #210 |
