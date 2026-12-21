---
name: consultant-usage
description: 相談役 consultant の使い方の正本。 いつ相談するか、何を渡して何を受け取るか、失敗したときと上限を超えたときの扱い
---

## 目的と対象

本 doc は、規約が定める場面でオーケストレーターが相談役のサブエージェントに相談するときの扱いの正本である。 相談するのは、本 doc が定める場面 (`## 執筆方針の相談`、`## 設計ステージのエスカレーション`、`## 実装ステージのエスカレーション`、`## implementer の行き詰まり`、`## code-reviewer の判定不能`) である。

- 相談役は [consultant](../../.claude/agents/consultant.md) (`fable` / `high`) と [consultant-fallback](../../.claude/agents/consultant-fallback.md) (`opus` / `xhigh`) の 2 つである。 2 つは役割とツール (`Read` / `Glob` / `Grep` だけ) が同じで、`model` と `effort` が異なる
- consultant-fallback は、consultant の dispatch が失敗したときだけ使う予備の定義である (`## dispatch の失敗`)
- 相談役を dispatch するのはオーケストレーターだけである。 `spec-writer`・`implementer`・`code-reviewer` などのサブエージェントは相談役を dispatch しない。 自動委譲でも選ばない
- 相談役の役割は、渡された材料と根拠のファイルを読み、推奨案と理由 (`## 執筆方針の相談` では執筆方針) を返すことに限る。 判断の結果を自分で実行しない
- 以降、「consultant に相談する」は、consultant の dispatch が失敗して consultant-fallback に相談した場合を含む。 `## dispatch で渡すものと返すもの` は consultant-fallback にも同じく適用する

## 相談の数え方

- 相談の回数の上限は、consultant と consultant-fallback の相談を合わせて数える
- `implementer` と `code-reviewer` の相談の上限 (「1 dispatch あたり」) を数える単位は、`Agent` で起動してから最終の完了報告を返すまでの 1 体のサブエージェントとする。 `SendMessage` による継続はこの単位に含め、相談の結果を `SendMessage` で渡して再開させても、数は元に戻らない

## model と effort

consultant と consultant-fallback の `model` と `effort` は、ほかのサブエージェントと同じく定義ファイルの frontmatter だけで管理する。 dispatch 時に `model` も `effort` も渡さない。

## dispatch で渡すものと返すもの

- オーケストレーターは dispatch プロンプトに、状況、試したこと、根拠のファイルパス、選択肢の 4 つを明示して渡す。 consultant は会話履歴を受け取らないためである。 サブエージェントの報告から相談する場合は、その報告から 4 つを取り出して渡す
- Issue の内容にかかわる相談では、`gh issue view <番号> --json title,labels,body` の出力を加工せずにスクラッチパッドの `consult-issue-<番号>.json` に保存し、そのパスを「根拠のファイルパス」として渡す。 consultant は `gh` を実行できないためである
- consultant は根拠のファイルを `Read` / `Glob` / `Grep` で確かめ、推奨案と理由を返す。 推奨案は渡された選択肢の 1 つか、それに代わる案とする。 理由には、根拠にしたファイルと箇所を含める。 返答の先頭行の目印は [consultant.md](../../.claude/agents/consultant.md) の `## 出力形式` が定める
- 推奨案は判断の材料であり、人間の確認に代わらない。 推奨案に従っても破壊的操作 ([workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) の `## エスカレーション` の 2 項目目) が必要なままなら、人間に質問する
- 推奨案が一次資料 (ファイルの記述、実行の結果) と食い違うときは、一次資料を優先する。 食い違いを解くための追加の相談は、`implementer` の場合だけ上限の回数の中で行える (`## implementer の行き詰まり`)

## dispatch の失敗

- consultant の dispatch (`Agent` / `SendMessage`) が失敗したら (使用量の上限による失敗を含む)、同じ判断点で consultant-fallback を dispatch する。 consultant を即時に再試行することはしない
- consultant-fallback の dispatch も失敗したら、それ以上再試行せず、人間に質問する。 ただし `## 執筆方針の相談` では人間に質問せず、方針なしで進める
- 呼び出しは返ったが推奨案を含まない dispatch (使用量の上限のメッセージが結果として返った、材料が足りず推奨できないと返した `NO_RECOMMENDATION` など) も失敗として扱う。 consultant がそう返ったら consultant-fallback を dispatch し、consultant-fallback も推奨案を返さなければ人間に質問する (`## 執筆方針の相談` を除く)。 `## 執筆方針の相談` では、執筆方針を推奨案と読み替える。 同節の合意要件の矛盾や抜けの指摘だけの返答 (`REQUIREMENT_ISSUES`) は、失敗として扱わない
- consultant と consultant-fallback の dispatch の失敗は、[subagent-dispatch.md](subagent-dispatch.md) の再試行の対象外とする。 また、失敗したことを理由に、本 doc の `## 設計ステージのエスカレーション`・`## 実装ステージのエスカレーション` (workflow-1・workflow-2 の `## エスカレーション`) の相談の手順に戻って consultant に相談し直すことはしない (相談の失敗から相談に戻る循環を作らない)。 失敗した後に人間に質問するときの扱いは `## 人間への質問` に従う
- 失敗した dispatch (推奨案を含まずに返ったものを含む) は相談の回数に数えない。 推奨案が返った dispatch だけを数える

## 執筆方針の相談

設計ステージで、初回の執筆の前に consultant に執筆方針をまとめさせる相談である。

- [workflow-1-design-stage.md](workflow-1-design-stage.md) の手順 2 で合意要件の確認を得た後、`spec-writer` に初回の執筆 (design doc と feature doc) を依頼する前に、オーケストレーターは consultant に執筆方針をまとめさせ、`spec-writer` への初回の dispatch で方針を渡す
- dispatch プロンプトに、執筆方針の相談であることを明示する。 [consultant.md](../../.claude/agents/consultant.md) の執筆方針の相談の振る舞いは、この明示を条件にするためである
- 渡す材料は `spec-writer` への初回の dispatch と同じ (合意要件、却下した代替案と理由、参照すべきファイルパス、書式の参考、design doc のファイル名・feature-id の開始番号・feature 分割の方針) とする。 外部クレートにかかわる設計では、`spec-writer` に渡すのと同じく、クレートのソースの場所 (`cargo metadata` の `manifest_path`) も渡す。 この相談では、`## dispatch で渡すものと返すもの` の 4 つの材料をこれらの材料で渡す。 状況は合意要件と依頼する doc、試したことは却下した代替案、根拠のファイルパスは参照すべきファイルと書式の参考、選択肢は feature 分割の方針と却下した代替案に当たる
- consultant は推奨案と理由に代えて、doc の構成、feature の分け方、リポジトリで裏取りが必要な点、書き漏らしやすい境界や例外の 4 つからなる執筆方針を返す。 返答の先頭行は `WRITING_POLICY` で、`### doc の構成`、`### feature の分け方`、`### 裏取りが必要な点`、`### 書き漏らしやすい境界や例外` の 4 つの見出しを続ける
- consultant は合意要件とユーザーが選んだ方式を変えない。 合意要件の矛盾や抜けに気づいたら、方針を返さずに指摘だけ (先頭行は `REQUIREMENT_ISSUES`) を返す。 オーケストレーターは手順 2 に戻り、合意要件をユーザーに確かめ直した後に、改めて方針をまとめさせる
- ユーザーが合意要件を変えずに再確認したときは、再依頼の dispatch に、前回の指摘の内容と、ユーザーが変更なしと確認したことを明示する。 consultant はその点を再び指摘せずに方針を返す。 再依頼でも指摘だけが返ったら、方針なしで `spec-writer` に依頼し、そのことと返った指摘の要旨をユーザーに伝える (両方の dispatch が失敗したときと同じく、返答を待たずに続ける)。 再依頼で返った指摘が前回と別の指摘でも同じ扱いとする。 指摘の要旨を伝えるのは、ユーザーが方針なしで進めてよいかを判断できるようにするためである
- [consultant.md](../../.claude/agents/consultant.md) と [consultant-fallback.md](../../.claude/agents/consultant-fallback.md) に、この相談での振る舞い (方針の 4 つの中身を返すこと、合意要件と方式を変えないこと、矛盾や抜けには指摘だけを返すこと、dispatch で確認済みと明示された指摘を繰り返さないこと) を定める。 consultant が自分の定義だけで正しく振る舞えるようにするためである
- 方針をまとめさせるのは設計 1 件につき 1 回とする。 方針が返った相談だけを数え、指摘だけが返った相談は数えない
- 次では呼ばない: 要件レビューゲート・仕様レビューゲートの指摘の反映 (計画送り、`PASS` 後の Minor を含む)、feature-id の振り直し、実装ステージの未付与経路での feature doc の修正、合意要件の再転記
- consultant と consultant-fallback の dispatch がどちらも失敗したら (方針も指摘も含まずに返った場合を含む)、方針なしで `spec-writer` に依頼し、そのことをユーザーに伝える。 `## dispatch の失敗` の「人間に質問する」の例外であり、ユーザーの返答を待たずに設計ステージを続ける。 `## 人間への質問` には当たらず、`## エスカレーションの報告` の書式は使わない
- superpowers:brainstorming との関係: この相談は手順 2 と `spec-writer` への dispatch の間に挟むだけで、ユーザーが方式を選ぶこと、承認の前に doc を作らないことという brainstorming の決まりには触れない

## 設計ステージのエスカレーション

- レビューゲートの同じ dispatch 単位のレビューは合計 3 回までとする規定を保つ。 2 回目で `PASS` に至らないときに consultant に 1 回相談し、推奨案を反映して 3 回目のレビューを 1 回だけ行う。 3 回目で `PASS` に至らなければ人間に質問する
- 2 回目の終了時点の相談で、consultant と consultant-fallback の dispatch がどちらも失敗したら、3 回目のレビューをせず、その時点で人間に質問する
- レビュー以外の理由で判断できない場合 (要件の矛盾、破壊的操作が必要になったなど) と、サブエージェントの dispatch が [subagent-dispatch.md](subagent-dispatch.md) の再試行を含めて失敗した場合も、判断点ごとに consultant に 1 回相談し、解決しなければ人間に質問する
- 合意要件そのものに及ぶ指摘の扱い (手順 2 に戻る) は変えない

## 実装ステージのエスカレーション

- エスカレーションに入る 4 条件 (要件が判断できない・矛盾している、破壊的操作が必要、CI またはレビューの失敗が同一原因で 3 回連続して解消できない、superpowers のスキルが人間への確認を要求した) は変えない
- 4 条件のどれかに当たったら、人間に質問する前に、判断点ごとに consultant に 1 回相談する。 解決しなければ人間に質問する。 consultant と consultant-fallback の dispatch がどちらも失敗したら、相談を飛ばして人間に質問する
- `implementer` の行き詰まりや `code-reviewer` の判定不能で consultant に相談して解決しなかった同じ問題がエスカレーションに至ったときは、consultant に再び相談せず、相談の結果を添えて人間に質問する

## implementer の行き詰まり

- 行き詰まりは、同じ原因で修正の試みが 3 回続けて失敗したことを指す。 次は行き詰まりに数えない: superpowers:test-driven-development の手順で意図して失敗させた RED、すでに解消したエラー、サンドボックスやツールの制限による環境の失敗
- 相談の結果 (推奨案と理由) を受け取った時点で、連続失敗の数を 0 に戻す。 相談の後も、同じ原因で修正の試みが新たに 3 回続けて失敗したときに、また行き詰まったとする
- 行き詰まった `implementer` は作業を止め、オーケストレーターに行き詰まりの報告を返す。 報告の先頭行は `NEEDS_CONSULT` とする。 superpowers の `DONE` / `DONE_WITH_CONCERNS` / `BLOCKED` / `NEEDS_CONTEXT` とは別の語であり、オーケストレーターが `BLOCKED` の扱いや workflow-2 のエスカレーションと取り違えない。 先頭行に続けて、`状況`、`試したこと`、`根拠のファイルパス`、`選択肢`、`これまでの相談の回数` を書く
- オーケストレーターは `NEEDS_CONSULT` の報告を受けたら、報告から 4 つの材料 (状況、試したこと、根拠のファイルパス、選択肢) を取り出して consultant に相談し、推奨案と理由を `SendMessage` で同じ `implementer` に返す。 `implementer` は推奨案を踏まえて作業を続ける
- 相談は `implementer` の 1 dispatch あたり最大 2 回とする (数える単位は `## 相談の数え方` のとおりで、`SendMessage` で再開しても数は元に戻らない)。 推奨案と一次資料の食い違いを解くための相談も 2 回に含める。 推奨案が一次資料と食い違うと分かったら、`implementer` は 3 回の失敗を待たずに、`NEEDS_CONSULT` の報告と同じ書式で報告してよい。 2 回相談した後にまた行き詰まったら、`implementer` は `NEEDS_CONSULT` ではなく `BLOCKED` を報告し、オーケストレーターは superpowers のスキルの手順で扱う
- consultant と consultant-fallback の dispatch がどちらも失敗したら、オーケストレーターは人間に質問する (`## 人間への質問`)

## escalation-implementer

- `escalation-implementer` は相談の手順を持たない
- 行き詰まったときは、完了報告のとおり未解消の問題として報告する。 オーケストレーターは `escalation-implementer` に `## implementer の行き詰まり` の相談をせず、修正ループと `## 実装ステージのエスカレーション` の手順で扱う

## code-reviewer の判定不能

- `code-reviewer` は、判定の代わりに次の 3 種類の報告を返すとき、報告の先頭行を目印の語だけにする。 1 つの報告に付ける目印は 1 つとし、判定を返すときは目印を付けない
  - `NEEDS_CONSULT`: リポジトリと dispatch プロンプトの材料を調べても、判定や指摘の深刻度を決められず (判定の根拠の文書どうしが矛盾し、一次資料でどちらが正しいか決まらないなど)、相談を求める。 先頭行に続けて、決められない点と、矛盾する文書 (ファイルパスと箇所) を書く
  - `UNDECIDABLE`: 相談の結果 (推奨案と理由) を受け取った後も決められない。 先頭行に続けて、決められない点を書く
  - `NEEDS_CONTEXT`: dispatch プロンプトの情報が足りず判定できない。 先頭行に続けて、判定できないことと、足りない情報を書く
- `NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方の条件に当たるときは `NEEDS_CONTEXT` を返す。 相談の結果を受け取る前に情報を補い、なお決められなければ `NEEDS_CONSULT` を返す
- 3 つの目印は通常の判定の出力とは別の報告である。 判定の中で一部の項目を確かめられなかったと書く報告 (task reviewer の「⚠️ Cannot verify from diff」を含む判定など) は判定であり、目印を付けない。 `NEEDS_CONTEXT` は、判定そのものを返せないときに限る
- 相談の結果を受け取った後は `NEEDS_CONSULT` を返さない。 決められなければ `UNDECIDABLE` を返す。 相談の結果を受け取った後に情報を補い、足りない情報がなくなったうえでなお決められない場合も `UNDECIDABLE` を返す。 補った後もなお情報が足りず判定そのものを返せない場合は、相談の前後を問わず `NEEDS_CONTEXT` を返す。 情報を補って決められたときは、相談の前後を問わず、目印を付けずに判定を返す
- 推奨案が一次資料と食い違うときは、追加の相談も目印の報告もせず、一次資料に基づいて判定する
- オーケストレーターは、目印の報告を次のとおり扱う
  - `NEEDS_CONSULT`: consultant に相談し、推奨案と理由を `SendMessage` で同じ `code-reviewer` に渡す。 `code-reviewer` はそれを踏まえて判定する。 consultant の dispatch が失敗したときは consultant-fallback に回し (`## dispatch の失敗`)、どちらも失敗したときは人間に質問する (`## 人間への質問`)
  - `UNDECIDABLE`: 人間に質問する。 `## 人間への質問` の「`code-reviewer` の相談の後も判定を決められない場合」に当たり、報告は `## エスカレーションの報告` の書式に従う
  - `NEEDS_CONTEXT`: consultant に相談せずに、足りない情報を補って `code-reviewer` を dispatch し直す。 相談の回数は `## 相談の数え方` で数え、`NEEDS_CONTEXT` は相談の回数に数えない。 `NEEDS_CONSULT` の相談の後に `NEEDS_CONTEXT` を受けたときは、`SendMessage` で同じ `code-reviewer` に情報を補う。 新しい `Agent` で起動し直すと、相談の数が元に戻るためである。 相談の前に受けたときの dispatch し直す手段は限定しない
- 先頭行が目印でなく、判定も返していない報告を受けたときは、`SendMessage` で同じ `code-reviewer` に、判定か 3 つの目印のどれかで返し直させる。 これは相談の回数に数えない
- 相談は `code-reviewer` の 1 dispatch あたり最大 1 回とする (数える単位は `## 相談の数え方` のとおりで、`SendMessage` で再開しても数は元に戻らない)
- 目印の報告はレビューの完了ではない。 判定が返るまで、レビューの対象 (タスクやブランチ) はレビュー済みにならない。 目印の報告は、[workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) の手順 3 の修正ループのラウンドを消費せず、同 doc の `## エスカレーション` のレビューの失敗にも数えない

## 人間への質問

- consultant の相談の結果として、workflow-1・workflow-2 の `## エスカレーション` の外で人間に質問する場合は次の 2 つとする。 consultant と consultant-fallback の dispatch がどちらも失敗した場合 (推奨案を含まずに返った場合を含む。 `## 執筆方針の相談` の失敗を除く)。 `code-reviewer` の相談の後も判定を決められない場合
- 実装ステージでは、この 2 つを、4 条件のエスカレーションと [subagent-dispatch.md](subagent-dispatch.md) の再試行も失敗してエスカレーションに入る場合と並んで、自律実行を中断してよい場合として扱う。 [workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) が個別にユーザーへの確認や報告を定める箇所 (worktree の削除、実行不能の報告など) は、この扱いと別に従う
- この質問の報告は、設計ステージ・実装ステージのどちらでも `## エスカレーションの報告` の書式に従う

## エスカレーションの報告

- [workflow-1-design-stage.md](workflow-1-design-stage.md) と [workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) の `## エスカレーション` の報告は、「状況 / 試したこと / 選択肢と推奨案」と「consultant への相談の有無と結果」を書く
- 相談したときは、推奨案の要旨と、それでも解決しなかった理由を書く
- 相談しなかったときは、理由を書く。 理由は、consultant と consultant-fallback の dispatch がどちらも失敗した、または同じ問題を `implementer` / `code-reviewer` の相談で相談済みである、のどちらかである
