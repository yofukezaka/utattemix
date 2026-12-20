# code-reviewer の目印の定めの食い違いを直し、workflow-2 の書き写しをなくす (design doc)

- 日付: 2026-12-20
- 対象: 規約文書 (`docs/rules/`) とエージェント定義 (`.claude/agents/`) の、`code-reviewer` の目印の報告にかかわる定め
- Phase: 2 (アプリのコードと Phase の機能に手を付けない。 `CLAUDE.md` の `現在の Phase：2` は変えない)
- 関連文書: [2026-12-20-consultant-report-markers-design.md](2026-12-20-consultant-report-markers-design.md) と [f101 の feature doc](2026-12-20-f101-consultant-report-markers.md) (目印を導入した設計)、[consultant-usage.md](../../rules/consultant-usage.md)、[code-reviewer.md](../../../.claude/agents/code-reviewer.md)、[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md)、[design-depth.md](../../rules/design-depth.md)

## 背景

- #212 (PR #213、2026-12-20 マージ、f101) のタスクレビューで、`code-reviewer` が次の 2 点を Minor として挙げた。 どちらもブロックせず、別の Issue で直すと判定された
- Minor 1: consultant-usage.md の `## code-reviewer の判定不能` の「`NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方の条件に当たるときは `NEEDS_CONTEXT` を返す。 情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」と「相談の結果を受け取った後は `NEEDS_CONSULT` を返さない。 決められなければ `UNDECIDABLE` を返す」が、`NEEDS_CONSULT` → 相談 → `NEEDS_CONTEXT` → 情報を補う → それでも決められない、の流れでどちらに当たるか読み取れない。 code-reviewer.md の `## 守ること` の同じ 2 文も同じである
  - f101 の `### code-reviewer の報告の目印` の 2 文 (「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」と「相談の結果を受け取った後は `NEEDS_CONSULT` を返さない」) をそのまま写した結果であり、実装の逸脱ではない
  - 相談は `code-reviewer` の 1 dispatch あたり最大 1 回 (consultant-usage.md の `## code-reviewer の判定不能` と `## 相談の数え方`、code-reviewer.md の `## 守ること`) なので、この流れの意図は `UNDECIDABLE` である
- Minor 2: workflow-2 の手順 3 と手順 5 の、`code-reviewer` から目印の報告を受けたときの箇条は、consultant-usage.md の `## code-reviewer の判定不能` の扱いを短く言い換えている。 今は食い違いも追加の規則もないが、同じ扱いが 3 か所 (正本、手順 3、手順 5) にあるため、正本を直したときに書き換え漏れが起こりうる

## 合意要件

1. consultant-usage.md の `## code-reviewer の判定不能` と code-reviewer.md の「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」に、相談の結果を受け取った後に情報を補った場合は `UNDECIDABLE` を返すことを加え、2 つの定めのどちらに当たるかが読み取れるようにする
2. workflow-2 の手順 3 と手順 5 の、目印の報告を受けたときの箇条は、3 つの目印の語と consultant-usage.md の `## code-reviewer の判定不能` への参照だけにし、扱いを書き写さない
3. 手順 3・手順 5 の dispatch プロンプトに目印を書く箇条、`implementer` の `NEEDS_CONSULT` の箇条、目印の意味とオーケストレーターの扱いの中身、相談の上限と場面は変えない
4. 規約とエージェント定義の変更なので、Issue・worktree・PR を通して直す

## 設計

手順の詳細と対象ファイルは [f103 の feature doc](2026-12-20-f103-reviewer-marker-precedence.md) に書く。 本節は全体の方針を書く。

- f100・f101 の方針を引き継ぐ。 目印の定義とオーケストレーターの扱いの正本は consultant-usage.md の `## code-reviewer の判定不能` とし、code-reviewer.md は自分の定義だけで目印を返せるように同じ目印を持つが、独自の判定は持たない
- 節の名前 `## code-reviewer の判定不能` は変えない。 workflow-2 と code-reviewer.md が節の名前で参照しているためである

### 相談の結果を受け取った後に情報を補った場合の目印 (合意要件 1)

- consultant-usage.md の `## code-reviewer の判定不能` と code-reviewer.md の `## 守ること` の「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」に、相談の結果を受け取った後に情報を補った場合は、なお決められなければ `UNDECIDABLE` を返すことを加える
- 加えた後の 2 ファイルは、次の 3 つが読み取れるようにする
  - 相談の結果を受け取る前に情報を補い、なお決められない場合は `NEEDS_CONSULT` を返す
  - 相談の結果を受け取った後に情報を補い、足りない情報がなくなったうえでなお決められない場合は `UNDECIDABLE` を返す。 補った後もなお情報が足りない場合 (相談の結果を受け取った後に `UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たる場合) は、この文の対象に含めない。 その場合の優先と `NEEDS_CONTEXT` の回数の上限は、`## 範囲外` のとおり本件では定めず、加える文の文言でも決めない
  - 情報を補って決められた場合は、相談の前後を問わず、目印を付けずに判定を返す
- 「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」の文は、その文だけを読んでも、相談の結果を受け取る前に限ると読めるようにする。 そのため、`UNDECIDABLE` を返すことを加える文の位置にかかわらず、この文そのものに、相談の結果を受け取る前に限ることを示す語を入れる
- 「相談の結果を受け取った後」かどうかは、相談の数を数える単位 (consultant-usage.md の `## 相談の数え方`。 `Agent` で起動してから最終の完了報告を返すまでの 1 体) の中で、その `code-reviewer` が相談の結果を受け取ったかで決まる。 相談の前に `NEEDS_CONTEXT` を受け、新しい `Agent` で起動し直した場合 (consultant-usage.md は相談の前の dispatch し直す手段を限定しない) は、相談の前の側に入る。 これは既存の定め (相談の数え方、相談の後の `NEEDS_CONTEXT` は `SendMessage` で同じ `code-reviewer` に補うこと) から導ける読み方であり、新しい規則ではない
- consultant-usage.md と code-reviewer.md に加える内容は同じ意味にする。 code-reviewer.md の「本ファイルは独自の判定を持たない」を保つ
- この修正は、どちらの定めに当たるかを明確にするだけで、3 つの目印の意味 (`UNDECIDABLE` は相談の結果を受け取った後も決められないこと) とオーケストレーターの扱いは変えない (合意要件 3)

### workflow-2 の目印の報告を受けたときの箇条を参照だけにする (合意要件 2)

- workflow-2 の手順 3 の「`code-reviewer` (task reviewer / scoped re-review) から目印 (…) の報告を受けたときは」の箇条と、手順 5 の「`code-reviewer` から目印 (…) の報告を受けたときは」の箇条を、3 つの目印の語 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) と consultant-usage.md の `## code-reviewer の判定不能` への参照だけにする
- 2 つの箇条は、どちらも独立した箇条として残す。 1 つにまとめたり、消したりしない。 オーケストレーターが手順 3・手順 5 を進める中で、目印の報告を受けたときの参照先に届くようにするためである
- 2 つの箇条から削る扱いは、どれも consultant-usage.md の `## code-reviewer の判定不能` に定めがあり、workflow-2 だけにある定めはない。 削る扱いと正本の対応は f103 に書く
- 「先頭行が目印でなく判定も返していない報告」は目印の報告ではない。 箇条を参照だけにすると、workflow-2 からこの報告への言及がなくなり、正本 (consultant-usage.md の `## code-reviewer の判定不能`) だけに残る。 合意要件 2 の「だけ」に従い、workflow-2 には残さない
- 目印の語を含む箇条のうち、dispatch プロンプトに目印を書く箇条 (手順 3・手順 5 の「`code-reviewer` を dispatch するプロンプト」の箇条) は、本件の対象ではなく、変えない (合意要件 3)
- 扱いの書き写しがある箇所は、workflow-2 の上記 2 つの箇条だけである。 workflow-2 の `## サブエージェントの dispatch` の表と `## エスカレーション`、`CLAUDE.md` は、`code-reviewer` の判定不能という場面の名前を挙げるだけで、扱いを書いていない

### f101 との関係

- 本件は、f101 の次の記述を改める。 f101 の design doc / feature doc は書き換えない (f101 の design doc の `## 範囲外` が既存の design doc / feature doc の書き換えを範囲外にした先例に倣う)
  - 合意要件 1: f101 の `### code-reviewer の報告の目印` の「`NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方の条件に当たるときは `NEEDS_CONTEXT` を返す。 情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」と「相談の結果を受け取った後は `NEEDS_CONSULT` を返さない。 決められなければ `UNDECIDABLE` を返す」の組み合わせに、相談の結果を受け取った後に情報を補った場合の目印を加える
  - 合意要件 2: f101 の `### オーケストレーターの扱い` の「workflow-2 の手順 3 の判定不能の箇条 (86 行) と手順 5 の判定不能の箇条 (102 行) は、3 つの目印で扱いを分ける形に直す。 どちらも consultant-usage.md の `## code-reviewer の判定不能` を参照し、2 か所で食い違う定めを持たない」と、f101 の V4 の最後の文「workflow-2 の手順 3 と手順 5 の判定不能の箇条が、3 つの目印で扱いを分け、どちらも consultant-usage.md を参照し、独自の定めを持たない」を、「3 つの目印の語と参照だけ」に改める

## 範囲外

- 目印の意味とオーケストレーターの扱いの中身、相談の上限 (`code-reviewer` の 1 dispatch あたり 1 回を含む) と相談の場面 (consultant-usage.md の `## 目的と対象` が挙げる 5 つ) の変更 (合意要件 3)
- 手順 3・手順 5 の dispatch プロンプトに目印を書く箇条と、`implementer` の `NEEDS_CONSULT` の箇条の変更 (合意要件 3)
- 本件で規則を足さないもの。 次の 2 つは今の規約に定めがなく、本件では足さない。 合意要件 1 で加える文の文言でも、定めないまま残す
  - 相談の結果を受け取った後に、`UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たるときの優先
  - `NEEDS_CONTEXT` の回数の上限
- 合意要件が挙げていないファイルの変更: `.claude/agents/implementer.md`、`.claude/agents/escalation-implementer.md`、`.claude/agents/spec-reviewer.md`、`.claude/agents/spec-writer.md`、`.claude/agents/consultant.md`、`.claude/agents/consultant-fallback.md`、`docs/rules/workflow-1-design-stage.md`、`docs/rules/subagent-dispatch.md`、`CLAUDE.md`
- `docs/thoughts/` と既存の design doc / feature doc (`docs/superpowers/specs/`。 f101 を含む)、既存の実装計画 (`docs/superpowers/plans/`) の書き換え
- アプリのコード、CI の設定

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| workflow-2 の手順 3・手順 5 の扱いの書き写しを残し、正本と同じであることを検査で確かめる | 文の意味の一致は機械で確かめにくく、手間に見合わない。 正本を 1 か所にすれば、合意要件 1 のような修正も 1 か所で済む |

## feature doc

2 点は同じ目印の定めにかかわる 3 ファイルの文面の修正であり、分けてもマージ順の依存が増えるだけである。 合意要件 2 を同時に入れれば、合意要件 1 の修正箇所が正本 (consultant-usage.md) と code-reviewer.md の 2 か所で済む。 そのため 1 つの feature にまとめる。

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f103 | [2026-12-20-f103-reviewer-marker-precedence.md](2026-12-20-f103-reviewer-marker-precedence.md) | 相談の結果を受け取った後に情報を補った場合の目印を明確にし、workflow-2 の手順 3・手順 5 の目印の報告を受けたときの箇条を目印の語と参照だけにする | なし (f101 は PR #213 でマージ済み) |

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. 相談の結果を受け取った後に情報を補った場合は `UNDECIDABLE` を返すことを加える | f103 | `### 相談の結果を受け取った後に情報を補った場合の目印 (合意要件 1)` | 対象 |
| 2. workflow-2 の手順 3・手順 5 の目印の報告を受けたときの箇条を目印の語と参照だけにする | f103 | `### workflow-2 の目印の報告を受けたときの箇条を参照だけにする (合意要件 2)` | 対象 |
| 3. dispatch プロンプトの箇条、`implementer` の箇条、目印の意味と扱いの中身、相談の上限と場面を変えない | f103 | `## 範囲外` | 対象 (リポジトリの中で確かめられる不変) |
| 4. Issue・worktree・PR を通して直す | f103 | 本 doc 全体 (進め方) | 対象外 (進め方。 構成) |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f103 | #215 |
