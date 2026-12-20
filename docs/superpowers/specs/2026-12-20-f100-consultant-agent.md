# f100: 相談役 consultant を作り、advisor への依存をなくす (feature doc)

- 日付: 2026-12-20
- design doc: [2026-12-20-advisor-replacement-design.md](2026-12-20-advisor-replacement-design.md)
- 対象: 規約文書 (`docs/rules/`)、エージェント定義 (`.claude/agents/`)、`CLAUDE.md`
- 依存: なし

## 目的

組み込みの `advisor` ツールが 2027-01-05 に終了するため、advisor に持たせていた相談の役割を、オーケストレーターが dispatch する読み取り専用の相談役サブエージェント `consultant` に移す。 規約とエージェント定義から advisor への言及をなくし、advisor-usage.md を consultant-usage.md に置き換える。 設計ステージでは、初回の執筆の前に consultant に執筆方針をまとめさせて `spec-writer` に渡し、`spec-writer` と `spec-reviewer` の effort を上げる。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. consultant.md (fable / high) と consultant-fallback.md (opus / xhigh) の新設 | `### consultant の定義`、`### model と effort の管理` | 対象 | C1、C14 |
| 2. dispatch の 4 つの材料と、推奨案と理由の返却 | `### dispatch で渡すものと返すもの` | 対象 | C2 |
| 3. consultant の失敗で consultant-fallback、それも失敗したら人間 | `### dispatch の失敗`、`### model と effort の管理` | 対象 | C3、C14、C16 |
| 4. 設計ステージのエスカレーション | `### 設計ステージのエスカレーション` | 対象 | C4 |
| 5. 実装ステージのエスカレーション | `### 実装ステージのエスカレーション`、`### 人間への質問` | 対象 | C5、C13 |
| 6. implementer の行き詰まり | `### implementer の行き詰まり` | 対象 | C6、C13 |
| 7. escalation-implementer は相談手順を持たない | `### escalation-implementer` | 対象 | C7 |
| 8. code-reviewer の判定不能 | `### code-reviewer の判定不能` | 対象 | C8、C13 |
| 9. spec-writer が執筆方針を前提に書き、一次資料との食い違いを報告し、自己検証する | `### spec-writer` | 対象 | C9 |
| 10. spec-reviewer の一次資料に基づく判定 | `### spec-reviewer` | 対象 | C10 |
| 11. advisor-usage.md の置き換えと advisor への言及の除去 | `### 対象ファイル`、`### advisor への言及の除去` | 対象 | C11、C12 |
| 12. エスカレーション報告の「consultant への相談の有無と結果」 | `### 人間への質問`、`### エスカレーションの報告` | 対象 | C13 |
| 13. 2027-01-05 より前に main へ反映する | design doc の `### 反映の期日 (合意要件 13)` | 対象外 (期日。 構成) | なし |
| 14. 初回の執筆の前の執筆方針の相談 | `### 執筆方針の相談` | 対象 | C15、C16 |
| 15. spec-writer の effort を high に上げる | `### spec-writer と spec-reviewer の effort` | 対象 | C17 |
| 16. spec-reviewer の effort を xhigh に上げる | `### spec-writer と spec-reviewer の effort` | 対象 | C17 |

## 実装範囲

行番号は main (1fbd58d) の時点の値である。

### 対象ファイル

| ファイル | 変更 |
| --- | --- |
| `.claude/agents/consultant.md` | 新しく作る (`### consultant の定義`。 執筆方針の相談での振る舞いは `### 執筆方針の相談`) |
| `.claude/agents/consultant-fallback.md` | 新しく作る (`### consultant の定義`。 執筆方針の相談での振る舞いは `### 執筆方針の相談`) |
| `docs/rules/consultant-usage.md` | 新しく作る。 consultant の使い方の正本。 含める内容は、`### consultant の定義` のうち相談の数え方 (consultant と consultant-fallback の相談を合わせて数えること、「1 dispatch あたり」を数える単位) と、本 doc の次の節の内容である (consultant-usage.md の節の構成は実装計画で決める): `### dispatch で渡すものと返すもの`、`### dispatch の失敗`、`### 執筆方針の相談`、`### 設計ステージのエスカレーション`、`### 実装ステージのエスカレーション`、`### implementer の行き詰まり`、`### escalation-implementer`、`### code-reviewer の判定不能`、`### 人間への質問`、`### エスカレーションの報告` |
| `docs/rules/advisor-usage.md` | 削除する |
| `.claude/agents/spec-writer.md` | 4 行の `tools` から `advisor` を除く。 6 行の `effort` を `high` にする (`### spec-writer と spec-reviewer の effort`)。 39 行を除き、`### spec-writer` の手順を加える。 `## 入力` に、初回の執筆で consultant の執筆方針を受け取ることを加える |
| `.claude/agents/spec-reviewer.md` | 4 行の `tools` から `advisor` を除く。 6 行の `effort` を `xhigh` にする (`### spec-writer と spec-reviewer の effort`)。 36 行を除き、`### spec-reviewer` の手順を加える |
| `.claude/agents/implementer.md` | 19 行を、`### implementer の行き詰まり` の手順 (consultant-usage.md への参照) に置き換える |
| `.claude/agents/escalation-implementer.md` | 20 行を除く (`### escalation-implementer`) |
| `.claude/agents/code-reviewer.md` | 15 行を、`### code-reviewer の判定不能` の手順 (consultant-usage.md への参照) に置き換える |
| `docs/rules/workflow-1-design-stage.md` | 手順 2 と手順 3 の間、または `## spec-writer への委譲` (35〜41 行の初回の dispatch プロンプト) に、`### 執筆方針の相談` を加える。 `## エスカレーション` (123〜133 行) を `### 設計ステージのエスカレーション`、`### 人間への質問`、`### エスカレーションの報告` に合わせる。 33 行 (`spec-writer`) と 73 行 (`spec-reviewer`) には、それぞれの dispatch で `effort` も渡さないことだけを加える。 consultant と consultant-fallback を dispatch 時に `model` も `effort` も渡さないことは、`## エスカレーション` か consultant-usage.md に書く (`### model と effort の管理`) |
| `docs/rules/workflow-2-implementation-stage.md` | `## エスカレーション` (131〜142 行) を `### 実装ステージのエスカレーション`、`### 人間への質問`、`### エスカレーションの報告` に合わせる。 131 行の「自律実行を中断してよい唯一の条件」の文を、`### 人間への質問` の場合と矛盾しない形に直す。 `## サブエージェントの dispatch` の表 (44〜49 行) に consultant と consultant-fallback の行を加え、`spec-writer` の行 (49 行) の effort を `high` にし、51 行の「この 4 つは」の数を表の行の数に合わせる。 52 行の理由づけを直す (`### model と effort の管理`)。 手順 3 に、`implementer` の行き詰まりと `code-reviewer` の判定不能の報告を受けたときは consultant-usage.md に従うことを加える。 手順 5 にも、`code-reviewer` の判定不能の報告を受けたときは consultant-usage.md に従うことを加える |
| `docs/rules/subagent-dispatch.md` | 6 行を、consultant と consultant-fallback の dispatch の失敗は consultant-usage.md が定め、本 doc の再試行の対象外とする文に置き換える |
| `CLAUDE.md` | `## サブエージェントのモデル指定` に consultant (fable / high) と consultant-fallback (opus / xhigh) の行を加え、spec-writer の行 (109 行) の effort を `high`、spec-reviewer の行 (111 行) の effort を `xhigh` にする。 120 行の Fable の使用量上限の説明と矛盾しないように、consultant が fable を使う理由 (エスカレーションのときだけ呼び、上限のときは consultant-fallback を dispatch する) を添える。 `## \`advisor\` ツールの使用` (128〜130 行) を、consultant-usage.md を指す節 (オーケストレーターが consultant を dispatch するかを判断する前に読む) に置き換える |

### consultant の定義

- consultant.md と consultant-fallback.md の 2 つを作る。 frontmatter の model と effort だけが異なり、ツールと役割は同じとする
  - consultant.md: `model: fable`、`effort: high`
  - consultant-fallback.md: `model: opus`、`effort: xhigh`。 consultant の dispatch が失敗したときだけ使う予備の定義である (`### dispatch の失敗`)
- `tools` は `Read, Glob, Grep` だけとする。 ファイルの編集、git / gh の操作、サブエージェントの dispatch はしない
- `description` に、オーケストレーターだけが dispatch することと、自動委譲で選ばないことを書く。 consultant-fallback.md の `description` には、consultant の dispatch が失敗したときだけ使うことも書く
- 役割は、渡された材料と根拠のファイルを読み、推奨案と理由 (`### 執筆方針の相談` では執筆方針) を返すことに限る。 判断の結果を自分で実行しない
- 以下、本 doc で「consultant に相談する」は、consultant の dispatch が失敗して consultant-fallback に相談した場合を含む。 相談の回数の上限は 2 つを合わせて数える。 `### dispatch で渡すものと返すもの` は consultant-fallback にも同じく適用する
- `implementer` と `code-reviewer` の相談の上限 (「1 dispatch あたり」) を数える単位は、`Agent` で起動してから最終の完了報告を返すまでの 1 体のサブエージェントとする。 `SendMessage` による継続はこの単位に含め、相談の結果を `SendMessage` で渡して再開させても、数は元に戻らない

### model と effort の管理

- consultant と consultant-fallback の model と effort は、ほかのサブエージェントと同じく定義ファイルの frontmatter だけで管理し、dispatch 時に `model` も `effort` も渡さない。 この方針は変えない
- workflow-2 の 51 行の「dispatch 時に `model` を渡さない」の対象に consultant と consultant-fallback を加え、「この 4 つは」の数を、表に加えた後の行の数に合わせる。 51 行に、dispatch 時に `effort` も渡さないことを書く
- workflow-1 では、consultant と consultant-fallback を dispatch 時に `model` も `effort` も渡さないことを、`## エスカレーション` か consultant-usage.md に書く。 33 行 (`spec-writer` の dispatch) と 73 行 (`spec-reviewer` の dispatch) には consultant を並べず、それぞれの dispatch で `effort` も渡さないことだけを加える
- workflow-2 の 52 行の理由づけ (effort は `Agent` ツールの dispatch パラメーターに存在しない) は、方針を変えずに、管理箇所を 1 つにするためという理由に寄せる。 `Agent` ツールで `effort` を指定できるようになり、52 行の理由づけが事実に合わなくなったためである

### dispatch で渡すものと返すもの

- オーケストレーターは dispatch プロンプトに、状況、試したこと、根拠のファイルパス、選択肢の 4 つを明示して渡す。 consultant は会話履歴を受け取らないためである。 サブエージェントの報告から相談する場合は、その報告から 4 つを取り出して渡す
- consultant は根拠のファイルを `Read` / `Glob` / `Grep` で確かめ、推奨案と理由を返す。 推奨案は渡された選択肢の 1 つか、それに代わる案とする。 理由には、根拠にしたファイルと箇所を含める
- 推奨案は判断の材料であり、人間の確認に代わらない。 推奨案に従っても破壊的操作 (workflow-2 の `## エスカレーション` の 2 項目目) が必要なままなら、人間に質問する
- 推奨案が一次資料 (ファイルの記述、実行の結果) と食い違うときは、一次資料を優先する。 食い違いを解くための追加の相談は、`implementer` の場合だけ上限の回数の中で行える (`### implementer の行き詰まり`)

### dispatch の失敗

- consultant の dispatch (`Agent` / `SendMessage`) が失敗したら (使用量の上限による失敗を含む)、同じ判断点で consultant-fallback を dispatch する。 consultant を即時に再試行することはしない
- consultant-fallback の dispatch も失敗したら、それ以上再試行せず、人間に質問する。 ただし `### 執筆方針の相談` では人間に質問せず、方針なしで進める
- 呼び出しは返ったが推奨案を含まない dispatch (使用量の上限のメッセージが結果として返った、材料が足りず推奨できないと返したなど) も失敗として扱う。 consultant がそう返ったら consultant-fallback を dispatch し、consultant-fallback も推奨案を返さなければ人間に質問する (`### 執筆方針の相談` を除く)。 `### 執筆方針の相談` では、執筆方針を推奨案と読み替える。 同節の合意要件の矛盾や抜けの指摘だけの返答は、失敗として扱わない
- consultant と consultant-fallback の dispatch の失敗は、subagent-dispatch.md の再試行の対象外とする。 また、失敗したことを理由に workflow-1・workflow-2 の `## エスカレーション` の相談の手順に戻って consultant に相談し直すことはしない (相談の失敗から相談に戻る循環を作らない)。 失敗した後に人間に質問するときの扱いは `### 人間への質問` に従う
- 失敗した dispatch (推奨案を含まずに返ったものを含む) は相談の回数に数えない。 推奨案が返った dispatch だけを数える

### 執筆方針の相談

- 設計ステージの手順 2 で合意要件の確認を得た後、`spec-writer` に初回の執筆 (design doc と feature doc) を依頼する前に、オーケストレーターは consultant に執筆方針をまとめさせ、`spec-writer` への初回の dispatch で方針を渡す
- 渡す材料は `spec-writer` への初回の dispatch と同じ (合意要件、却下した代替案と理由、参照すべきファイルパス、書式の参考、design doc のファイル名・feature-id の開始番号・feature 分割の方針) とする。 外部クレートにかかわる設計では、`spec-writer` に渡すのと同じく、クレートのソースの場所 (`cargo metadata` の `manifest_path`) も渡す。 この相談では、`### dispatch で渡すものと返すもの` の 4 つの材料をこれらの材料で渡す (状況は合意要件と依頼する doc、試したことは却下した代替案、根拠のファイルパスは参照すべきファイルと書式の参考、選択肢は feature 分割の方針と却下した代替案に当たる)
- consultant は推奨案と理由に代えて、doc の構成、feature の分け方、リポジトリで裏取りが必要な点、書き漏らしやすい境界や例外の 4 つからなる執筆方針を返す
- consultant は合意要件とユーザーが選んだ方式を変えない。 合意要件の矛盾や抜けに気づいたら、方針を返さずに指摘だけを返す。 オーケストレーターは手順 2 に戻り、合意要件をユーザーに確かめ直した後に、改めて方針をまとめさせる
- ユーザーが合意要件を変えずに再確認したときは、再依頼の dispatch に、前回の指摘の内容と、ユーザーが変更なしと確認したことを明示する。 consultant はその点を再び指摘せずに方針を返す。 再依頼でも指摘だけが返ったら、方針なしで `spec-writer` に依頼し、そのことと返った指摘の要旨をユーザーに伝える (両方の dispatch が失敗したときと同じく、返答を待たずに続ける)。 再依頼で返った指摘が前回と別の指摘でも同じ扱いとする。 指摘の要旨を伝えるのは、ユーザーが方針なしで進めてよいかを判断できるようにするためである
- consultant.md と consultant-fallback.md に、執筆方針の相談での振る舞い (方針の 4 つの中身を返すこと、合意要件と方式を変えないこと、矛盾や抜けには指摘だけを返すこと、dispatch で確認済みと明示された指摘を繰り返さないこと) を定める。 consultant が自分の定義だけで正しく振る舞えるようにするためである
- 方針をまとめさせるのは設計 1 件につき 1 回とする。 方針が返った相談だけを数え、指摘だけが返った相談は数えない
- 次では呼ばない: 要件レビューゲート・仕様レビューゲートの指摘の反映 (計画送り、`PASS` 後の Minor を含む)、feature-id の振り直し、実装ステージの未付与経路での feature doc の修正、合意要件の再転記
- consultant と consultant-fallback の dispatch がどちらも失敗したら (方針を含まずに返った場合を含む)、方針なしで `spec-writer` に依頼し、そのことをユーザーに伝える。 合意要件 3 の「人間に質問する」の例外であり、ユーザーの返答を待たずに設計ステージを続ける。 `### 人間への質問` には当たらず、`### エスカレーションの報告` の書式は使わない
- superpowers:brainstorming との関係: この相談は手順 2 と `spec-writer` への dispatch の間に挟むだけで、ユーザーが方式を選ぶこと、承認の前に doc を作らないことという brainstorming の決まりには触れない

### spec-writer と spec-reviewer の effort

- `spec-writer.md` の frontmatter の `effort` を `medium` から `high` に、`spec-reviewer.md` の frontmatter の `effort` を `high` から `xhigh` に上げる。 model はどちらも `opus` のままとする
- `CLAUDE.md` の `## サブエージェントのモデル指定` の spec-writer・spec-reviewer の行と、workflow-2 の `## サブエージェントの dispatch` の表の `spec-writer` の行を、上げた後の値に合わせる

### 設計ステージのエスカレーション

- レビューゲートの同じ dispatch 単位のレビューは合計 3 回までとする規定を保つ。 2 回目で `PASS` に至らないときに consultant に 1 回相談し、推奨案を反映して 3 回目のレビューを 1 回だけ行う。 3 回目で `PASS` に至らなければ人間に質問する
- 2 回目の終了時点の相談で、consultant と consultant-fallback の dispatch がどちらも失敗したら、3 回目のレビューをせず、その時点で人間に質問する
- レビュー以外の理由で判断できない場合 (要件の矛盾、破壊的操作が必要になったなど) と、サブエージェントの dispatch が subagent-dispatch.md の再試行を含めて失敗した場合も、判断点ごとに consultant に 1 回相談し、解決しなければ人間に質問する
- 合意要件そのものに及ぶ指摘の扱い (手順 2 に戻る) は変えない

### 実装ステージのエスカレーション

- エスカレーションに入る 4 条件 (要件が判断できない・矛盾している、破壊的操作が必要、CI またはレビューの失敗が同一原因で 3 回連続して解消できない、superpowers のスキルが人間への確認を要求した) は変えない
- workflow-2 の 131 行の「自律実行を中断してよい唯一の条件」の文は、`### 人間への質問` の場合 (consultant-usage.md に従って人間に質問する場合) も自律実行を中断してよいことと矛盾しない形に直す。 中断してよいのは、4 条件と、subagent-dispatch.md の再試行も失敗してエスカレーションに入る場合に加えて、`### 人間への質問` の場合とする。 本規約が個別にユーザーへの確認や報告を定める箇所 (worktree の削除、実行不能の報告など) はこの文の対象外とする
- 4 条件のどれかに当たったら、人間に質問する前に、判断点ごとに consultant に 1 回相談する。 解決しなければ人間に質問する。 consultant と consultant-fallback の dispatch がどちらも失敗したら、相談を飛ばして人間に質問する
- `implementer` の行き詰まりや `code-reviewer` の判定不能で consultant に相談して解決しなかった同じ問題がエスカレーションに至ったときは、consultant に再び相談せず、相談の結果を添えて人間に質問する
- `## サブエージェントの dispatch` の表に、consultant (`fable` / `high`、エスカレーション・`implementer` の行き詰まり・`code-reviewer` の判定不能の相談) と consultant-fallback (`opus` / `xhigh`、consultant の dispatch が失敗したときの同じ相談) の行を加える

### implementer の行き詰まり

- 行き詰まりは、同じ原因で修正の試みが 3 回続けて失敗したことを指す。 次は行き詰まりに数えない: superpowers:test-driven-development の手順で意図して失敗させた RED、すでに解消したエラー、サンドボックスやツールの制限による環境の失敗
- 相談の結果 (推奨案と理由) を受け取った時点で、連続失敗の数を 0 に戻す。 相談の後も、同じ原因で修正の試みが新たに 3 回続けて失敗したときに、また行き詰まったとする
- 行き詰まった `implementer` は作業を止め、オーケストレーターに行き詰まりの報告を返す。 報告には、状況、試したこと、根拠のファイルパス、選択肢を含める。 この報告は superpowers の `BLOCKED` / `NEEDS_CONTEXT` とは区別できる形にする (オーケストレーターが `BLOCKED` の扱いや workflow-2 のエスカレーションと取り違えないため)
- オーケストレーターは報告を受けたら consultant に相談し、推奨案と理由を `SendMessage` で同じ `implementer` に返す。 `implementer` は推奨案を踏まえて作業を続ける
- 相談は `implementer` の 1 dispatch あたり最大 2 回とする (数える単位は `### consultant の定義` のとおりで、`SendMessage` で再開しても数は元に戻らない)。 推奨案と一次資料の食い違いを解くための相談も 2 回に含める。 推奨案が一次資料と食い違うと分かったら、`implementer` は 3 回の失敗を待たずに、行き詰まりの報告と同じ書式で報告してよい。 2 回相談した後にまた行き詰まったら、`implementer` は行き詰まりの報告ではなく `BLOCKED` を報告し、オーケストレーターは superpowers のスキルの手順で扱う
- consultant と consultant-fallback の dispatch がどちらも失敗したら、オーケストレーターは人間に質問する (`### 人間への質問`)

### escalation-implementer

- 相談の手順を持たない。 advisor-usage.md の Rule 2 の「着手時に 1 回呼んでよい」例外もなくす
- 行き詰まったときは、今の完了報告のとおり未解消の問題として報告する。 オーケストレーターは `escalation-implementer` に `### implementer の行き詰まり` の相談をせず、修正ループと `### 実装ステージのエスカレーション` の手順で扱う

### code-reviewer の判定不能

- リポジトリと dispatch プロンプトの材料を調べても、判定や指摘の深刻度を決められないとき (判定の根拠の文書どうしが矛盾し、一次資料でどちらが正しいか決まらないなど) は、決められない点と、矛盾する文書 (ファイルパスと箇所) をオーケストレーターに報告する
- オーケストレーターは consultant に相談し、推奨案と理由を `SendMessage` で同じ `code-reviewer` に渡す。 `code-reviewer` はそれを踏まえて判定する
- 相談は `code-reviewer` の 1 dispatch あたり最大 1 回とする (数える単位は `### consultant の定義` のとおりで、`SendMessage` で再開しても数は元に戻らない)。 推奨案が一次資料と食い違うときは、追加の相談をせず、一次資料に基づいて判定する
- 相談した後も決められないとき、または consultant と consultant-fallback の dispatch がどちらも失敗したときは、オーケストレーターは人間に質問する (`### 人間への質問`)
- dispatch プロンプトの情報不足で判定できないときは、今のとおり、判定できないことと不足する情報を報告する。 この場合はオーケストレーターに consultant への相談を求めない

### spec-writer

- 初回の執筆では、dispatch で渡された consultant の執筆方針 (`### 執筆方針の相談`) を前提に書く。 調べた一次資料 (リポジトリのファイルの記述) が方針と食い違ったら一次資料に従い、食い違った点と理由を完了報告に書く
- 方針が渡されないとき (指摘の反映、feature-id の振り直し、合意要件の再転記、consultant と consultant-fallback の dispatch がどちらも失敗したとき、再依頼でも指摘だけが返ったとき) は、方針なしで書く
- 完了を報告する前に、書いた doc を合意要件と該当するゲートの観点で自己検証し、結果を完了報告に含める。 該当するゲートは、初回の執筆と要件レビューゲートの指摘の反映では要件レビューゲートの観点 1〜7、仕様レビューゲートの指摘の反映では仕様レビューゲートの観点 (feature doc にかかわる範囲で適用する。 `spec-writer` は Issue を編集しないため) と、追加された要件レビューゲートの観点とする
- 合意要件の再転記の依頼では、要件レビューゲートの観点 1〜7 で自己検証する
- feature-id の振り直しの依頼 (feature-id とファイル名のリンクだけを書き換える) は、自己検証の対象外とする
- 自己検証で見つけた不備は、完了報告の前に直す。 直せない点は、決めきれず判断を要する点として報告する

### spec-reviewer

- 判定は、リポジトリの一次資料 (渡されたレビュー対象と比較対象、`Read` / `Glob` / `Grep` で確かめた規約・コード・ドキュメント) に基づかせる。 一般知識や推測だけを根拠にしない
- 一次資料を調べても決めきれない点は、指摘に書き、根拠 (調べたファイルと箇所、決めきれない理由) を添える。 深刻度の分類は `## 合格基準` のとおり機械的に決める

### advisor への言及の除去

- `docs/rules/`、`.claude/`、`CLAUDE.md` から、advisor への言及 (ツール名、advisor-usage.md へのリンク、advisor の 3 状態の扱い) をなくす。 新しく作る consultant.md と consultant-usage.md も、advisor という語を使わない (「advisor の代わりに」などの経緯の説明も書かない)
- `docs/thoughts/`、`docs/superpowers/specs/`、`docs/superpowers/plans/` は書き換えない
- `implementer.md`・`escalation-implementer.md`・`code-reviewer.md` には `tools` の行を加えない。 この 3 つはツールをすべて受け継ぐため、マージから 2027-01-05 までの間は受け継いだ advisor を使えるままになるが、これを許容する (design doc の `### マージから advisor の終了までの扱い (合意要件 11・13)`)。 エージェント定義に advisor が無いことは、`tools` の行の文字列に advisor が無いこと (行が無ければ満たす) で確かめる

### 人間への質問

- consultant-usage.md に従って人間に質問する場合は次の 2 つとする: consultant と consultant-fallback の dispatch がどちらも失敗した場合 (推奨案を含まずに返った場合を含む。 `### 執筆方針の相談` の失敗を除く)、`code-reviewer` の相談の後も判定を決められない場合
- 実装ステージでは、この 2 つを、4 条件のエスカレーションと subagent-dispatch.md の再試行も失敗してエスカレーションに入る場合と並んで、自律実行を中断してよい場合として扱う。 workflow-2 が個別にユーザーへの確認や報告を定める箇所 (worktree の削除、実行不能の報告など) は、この扱いと別に従う
- この質問の報告は、設計ステージ・実装ステージのどちらでも `### エスカレーションの報告` の書式に従う

### エスカレーションの報告

- workflow-1 と workflow-2 の `## エスカレーション` の報告の定めを、「状況 / 試したこと / 選択肢と推奨案」と「consultant への相談の有無と結果」に変える
- 相談したときは推奨案の要旨と、それでも解決しなかった理由を書く。 相談しなかったときは理由 (consultant と consultant-fallback の dispatch がどちらも失敗した、または同じ問題を `implementer` / `code-reviewer` の相談で相談済みである) を書く

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| C1 | consultant.md と consultant-fallback.md の `tools` が Read・Glob・Grep だけで、frontmatter が consultant.md は `model: fable`・`effort: high`、consultant-fallback.md は `model: opus`・`effort: xhigh` であり、役割が同じで、どちらの `description` もオーケストレーターだけが dispatch し自動委譲で選ばないことを示し、consultant-fallback.md の `description` が consultant の dispatch が失敗したときだけ使うことを示す | なし | 1 |
| C2 | consultant-usage.md が、dispatch プロンプトに状況・試したこと・根拠のファイルパス・選択肢の 4 つを明示して渡すことを定め、consultant.md が推奨案と理由 (根拠のファイルと箇所を含む) を返すことを定める。 推奨案が人間の確認に代わらないことと、推奨案が一次資料と食い違うときは一次資料を優先することを consultant-usage.md が定める | なし | 2 |
| C3 | consultant の dispatch が失敗したら consultant を再試行せずに consultant-fallback を dispatch し、それも失敗したら人間に質問すること (執筆方針の相談を除く。 C16)、推奨案を含まずに返った dispatch も失敗として同じく扱うこと、2 つの dispatch の失敗が subagent-dispatch.md の再試行の対象外で、エスカレーションの相談の手順に戻らないこと、失敗した dispatch を回数に数えず、回数の上限を 2 つを合わせて数えることが定まっている | consultant の 1 段目の失敗、consultant-fallback の 2 段目の失敗。 それぞれについて、呼び出しのエラーと、推奨案を含まずに返った場合 | 3 |
| C4 | workflow-1 で、2 回目のレビューで `PASS` に至らないときに consultant に 1 回相談し、3 回目のレビューを 1 回だけ行い、それでも至らなければ人間に質問する。 consultant と consultant-fallback の dispatch がどちらも失敗したら 2 回目の終了時点で人間に質問する。 レビュー以外の判断不能と dispatch の失敗も判断点ごとに 1 回相談する | 2 回目のレビューの終了時点、3 回目のレビュー | 4 |
| C5 | workflow-2 の `## エスカレーション` の 4 条件の内容が変わらず、人間に質問する前の相談先が consultant (判断点ごとに 1 回) になり、consultant と consultant-fallback の行が `## サブエージェントの dispatch` の表にある。 131 行の「唯一の条件」の文が、`### 人間への質問` の 2 つの場合にも自律実行を中断してよいことと矛盾しない | 同じ判断点の相談の 1 回目 (できる) と 2 回目 (できない) | 5 |
| C6 | `implementer` が同じ原因の 3 回連続の失敗で作業を止め、`BLOCKED` / `NEEDS_CONTEXT` と区別できる行き詰まりの報告を返し、オーケストレーターが consultant に相談して `SendMessage` で返すことが定まっている。 行き詰まりに数えない 3 つの場合が定まっている。 相談の結果を受け取った時点で連続失敗の数を 0 に戻すことが定まっている。 相談の上限と、上限の後に `BLOCKED` を報告することが定まっていて、上限を数える単位が `Agent` で起動してから最終の完了報告までで、`SendMessage` で再開しても数が元に戻らない。 推奨案が一次資料と食い違うと分かったら 3 回の失敗を待たずに同じ書式で報告してよく、その相談も上限 2 回に数えることが定まっている | 同じ原因の失敗の 2 回目 (相談しない) と 3 回目 (相談する)。 相談後の同じ原因の失敗の 2 回目 (相談しない) と 3 回目 (相談する)。 相談の 2 回目 (できる) と 3 回目 (できない) | 6 |
| C7 | escalation-implementer.md に相談の手順と着手時の例外がなく、consultant-usage.md がオーケストレーターに `escalation-implementer` の相談をさせない | なし | 7 |
| C8 | `code-reviewer` が決められない点と矛盾する文書を報告し、オーケストレーターが consultant に相談して `SendMessage` で渡すこと、上限が 1 回で、推奨案と一次資料が食い違えば一次資料で判定すること、相談の後も決められないときに人間に質問すること、情報不足の判定不能は相談せず不足情報を報告することが定まっている。 上限を数える単位が `Agent` で起動してから最終の完了報告までで、`SendMessage` で再開しても数が元に戻らない | 相談の 1 回目 (できる) と 2 回目 (できない) | 8 |
| C9 | spec-writer.md が、初回の執筆で consultant の執筆方針を前提に書くこと、調べた一次資料が方針と食い違ったら一次資料に従い、食い違った点と理由を完了報告に書くこと、方針が渡されないときは方針なしで書くことを定め、完了前に合意要件と該当するゲートの観点で自己検証して結果を完了報告に含めることを定める。 該当するゲートの観点が経路 (初回・要件レビューゲート・仕様レビューゲート・合意要件の再転記) ごとに定まっていて、仕様レビューゲートの観点を feature doc にかかわる範囲で適用すること、feature-id の振り直しの依頼を自己検証の対象外とすることが定まっている | なし | 9 |
| C10 | spec-reviewer.md が、判定をリポジトリの一次資料に基づかせ、決めきれない点を根拠を添えて指摘に書くことを定める | なし | 10 |
| C11 | `docs/rules/advisor-usage.md` がなく、`docs/rules/consultant-usage.md` があり、`docs/rules/`・`.claude/`・`CLAUDE.md` に advisor への言及が残らない。 エージェント定義の frontmatter の `tools` の行の文字列に `advisor` がない (行が無い定義は満たすものとし、受け継いだツールに advisor が含まれるかは問わない)。 CLAUDE.md のモデル指定の節に consultant と consultant-fallback の行があり、consultant-usage.md を指す節がある | なし | 11 |
| C12 | `docs/thoughts/`・`docs/superpowers/specs/`・`docs/superpowers/plans/` の既存のファイルを変更していない | なし | 11 |
| C13 | workflow-1 と workflow-2 のエスカレーションの報告の定めが「consultant への相談の有無と結果」を求め、相談しなかったときの理由の書き方が定まっていて、advisor の状態を求めない。 同じ問題を相談済みのエスカレーションでは再び相談しないことが定まっている。 `### 人間への質問` の 2 つの場合の質問も同じ報告の書式に従うことが定まっている | `implementer` / `code-reviewer` の相談で相談済みの問題 (再び相談しない) と、相談していない問題 (相談する) | 12、5、6、8 |
| C14 | workflow-2 の 51 行と、workflow-1 の `## エスカレーション` または consultant-usage.md で、consultant と consultant-fallback が「dispatch 時に `model` も `effort` も渡さない」の対象に入り、workflow-1 の 33 行・73 行が `spec-writer`・`spec-reviewer` の dispatch で `effort` も渡さないことを示し (consultant を並べない)、workflow-2 の対象の数の記述が `## サブエージェントの dispatch` の表の行の数と合い、model と effort を frontmatter だけで管理する方針が保たれている | なし | 1、3 |
| C15 | workflow-1 と consultant-usage.md が、手順 2 の確認の後、`spec-writer` への初回の dispatch の前に consultant に執筆方針をまとめさせ、初回の dispatch で渡すことを定める。 渡す材料が `spec-writer` への初回の dispatch と同じで、方針が 4 つ (doc の構成、feature の分け方、裏取りが必要な点、書き漏らしやすい境界や例外) からなり、consultant が合意要件と方式を変えず、矛盾や抜けには指摘だけを返し、オーケストレーターが手順 2 に戻ることを定める。 外部クレートにかかわる設計ではクレートのソースの場所 (`manifest_path`) も渡すことを定める。 ユーザーが合意要件を変えずに再確認したときは、再依頼の dispatch に指摘の内容と変更なしの確認を明示し、再依頼でも指摘だけが返ったら (前回と別の指摘を含む) 方針なしで `spec-writer` に依頼し、そのことと指摘の要旨をユーザーに伝えることを定める。 consultant.md と consultant-fallback.md が、執筆方針の相談での振る舞い (方針の 4 つの中身、合意要件と方式を変えないこと、指摘だけを返すこと、確認済みの指摘を繰り返さないこと) を定める。 brainstorming の決まり (方式の選択、承認前に doc を作らない) を変えない | 指摘だけの返答 (手順 2 に戻る) と、方針が返った返答 (`spec-writer` に渡す)。 再依頼でも指摘だけが返った場合 (前回と別の指摘を含む。 方針なしで依頼し、指摘の要旨をユーザーに伝える) | 14 |
| C16 | 執筆方針の相談が設計 1 件につき 1 回 (方針が返った相談だけを数える) で、指摘の反映・feature-id の振り直し・未付与経路の feature doc の修正では呼ばないこと、consultant と consultant-fallback の dispatch がどちらも失敗したら方針なしで `spec-writer` に依頼してユーザーに伝え、返答を待たずに続けること (`### 人間への質問` と `### エスカレーションの報告` に当たらない) が定まっていて、`### dispatch の失敗` と `### 人間への質問` の定めと食い違わない | 方針が返った 1 回目 (渡す) と、同じ設計の 2 回目 (呼ばない)。 consultant の失敗 (consultant-fallback に回す) と consultant-fallback の失敗 (方針なしで依頼する) | 14、3 |
| C17 | `spec-writer.md` の frontmatter の `effort` が `high`、`spec-reviewer.md` の `effort` が `xhigh` で、model がどちらも `opus` のままであり、CLAUDE.md の `## サブエージェントのモデル指定` と workflow-2 の `## サブエージェントの dispatch` の表の値が frontmatter と一致する | なし | 15、16 |

## 受け入れ条件

1. `## 検証項目` の C1〜C17 をすべて満たす

## 実装計画で決めること

- consultant-usage.md の文面、節の構成、言語 (日本語か英語か)
- consultant.md の本文の文面と、返す推奨案と理由の出力の書式
- consultant-fallback.md の本文を consultant.md と同じ文面で持つか、共通の本文の置き方 (役割が同じであることは C1 で確かめる)
- `implementer` の行き詰まりの報告の書式と、`BLOCKED` / `NEEDS_CONTEXT` と区別する目印の文言
- workflow-1・workflow-2・subagent-dispatch.md・CLAUDE.md・各エージェント定義の文面と、節の中の配置
- 各検証項目を確かめる手段 (検証コマンドか目視か)、その期待値
- 執筆方針の相談を workflow-1 のどこに置くか (手順 2 と手順 3 の間の手順か、`## spec-writer への委譲` か) と、consultant が返す執筆方針の書式
- Issue の内容を consultant に渡す方法。 consultant は `Read` / `Glob` / `Grep` しか持たず `gh` を実行できないため、Issue にかかわる相談で Issue の内容をどう渡すか (例: `spec-reviewer` と同じく `gh issue view` の出力をスクラッチパッドのファイルに保存し、「根拠のファイルパス」として渡す) を決める。 4 つの材料を明示して渡す手順と、consultant が根拠を読んで推奨案を返す結果は、渡し方によって変わらない
