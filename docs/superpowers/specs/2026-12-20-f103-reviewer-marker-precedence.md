# f103: code-reviewer の目印の定めの食い違いを直し、workflow-2 の書き写しをなくす (feature doc)

- 日付: 2026-12-20
- design doc: [2026-12-20-reviewer-marker-precedence-design.md](2026-12-20-reviewer-marker-precedence-design.md)
- 対象: 規約文書 (`docs/rules/`)、エージェント定義 (`.claude/agents/`)
- 依存: なし (f101 は PR #213 でマージ済み)

## 目的

#212 (PR #213、f101) のタスクレビューで Minor として残った 2 点を直す。 `code-reviewer` が相談の結果を受け取った後に情報を補い、なお決められない場合に `NEEDS_CONSULT` と `UNDECIDABLE` のどちらを返すかを読み取れるようにする。 workflow-2 の手順 3・手順 5 の、目印の報告を受けたときの箇条を目印の語と consultant-usage.md への参照だけにし、扱いの書き写しをなくす。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 相談の結果を受け取った後に情報を補った場合は `UNDECIDABLE` を返すことを加える | `### 相談の結果を受け取った後に情報を補った場合の目印` | 対象 | V1 |
| 2. workflow-2 の手順 3・手順 5 の目印の報告を受けたときの箇条を目印の語と参照だけにする | `### 目印の報告を受けたときの箇条` | 対象 | V2、V3 |
| 3. dispatch プロンプトの箇条、`implementer` の箇条、目印の意味と扱いの中身、相談の上限と場面を変えない | `### 変えないもの` | 対象 (リポジトリの中で確かめられる不変) | V4 |
| 4. Issue・worktree・PR を通して直す | design doc の全体 (進め方) | 対象外 (進め方。 構成) | なし |

## 実装範囲

行番号は main (21cf0ad) の時点の値であり、補助として示す。 箇所は節の名前と引用で特定する。

### 対象ファイル

| ファイル | 変更 |
| --- | --- |
| `docs/rules/consultant-usage.md` | `## code-reviewer の判定不能` の「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」(90 行) と「相談の結果を受け取った後は `NEEDS_CONSULT` を返さない。 決められなければ `UNDECIDABLE` を返す」(92 行) のあたりに、相談の結果を受け取った後に情報を補った場合の目印を加える (`### 相談の結果を受け取った後に情報を補った場合の目印`) |
| `.claude/agents/code-reviewer.md` | `## 守ること` の「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」(20 行) と「相談の結果を受け取った後は `NEEDS_CONSULT` を返さず、決められなければ `UNDECIDABLE` を返す」(22 行) のあたりに、consultant-usage.md と同じ意味の内容を加える (`### 相談の結果を受け取った後に情報を補った場合の目印`) |
| `docs/rules/workflow-2-implementation-stage.md` | 手順 3 の「`code-reviewer` (task reviewer / scoped re-review) から目印 (…) の報告を受けたときは」の箇条 (91 行) と、手順 5 の「`code-reviewer` から目印 (…) の報告を受けたときは」の箇条 (108 行) を、目印の語と参照だけにする (`### 目印の報告を受けたときの箇条`) |

### 相談の結果を受け取った後に情報を補った場合の目印

- consultant-usage.md の `## code-reviewer の判定不能` と code-reviewer.md の `## 守ること` に、相談の結果を受け取った後に情報を補った場合は、なお決められなければ `UNDECIDABLE` を返すことを加える
- 加えた後の 2 ファイルから、次の 3 つが読み取れる
  - 相談の結果を受け取る前に情報を補い、なお決められない場合は `NEEDS_CONSULT` を返す
  - 相談の結果を受け取った後に情報を補い、足りない情報がなくなったうえでなお決められない場合は `UNDECIDABLE` を返す
  - 情報を補って決められた場合は、相談の前後を問わず、目印を付けずに判定を返す。 「情報を補った後は必ず `UNDECIDABLE`」と読める書き方にしない
- 加える文が対象とするのは、相談の結果を受け取った後に情報を補い、足りない情報がなくなったうえでなお決められない場合である。 補った後もなお情報が足りない場合 (相談の結果を受け取った後に `UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たる場合) は対象に含めない。 その場合の優先と、`NEEDS_CONTEXT` の回数の上限は、加える文の文言で決めない (design doc の `## 範囲外`。 `### 変えないもの` にも書く)。 補った後もなお情報が足りない場合に `UNDECIDABLE` を返すと読める文言にしない
- 2 ファイルとも、「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」の文 (consultant-usage.md 90 行、code-reviewer.md 20 行) が、その文だけを読んでも相談の結果を受け取る前に限ると読める。 そのため、`UNDECIDABLE` を返すことを加える文を 90 行・20 行の側と相談の後の文 (consultant-usage.md 92 行、code-reviewer.md 22 行) の側のどこに置くかにかかわらず、90 行・20 行の文そのものに、相談の結果を受け取る前に限ることを示す語を入れる
- 「相談の結果を受け取った後」かどうかは、相談の数を数える単位 (consultant-usage.md の `## 相談の数え方`) の中で、その `code-reviewer` が相談の結果を受け取ったかで決まる。 相談の前に `NEEDS_CONTEXT` を受けて新しい `Agent` で起動し直した場合は、相談の前の側に入る。 根拠は次のとおりで、新しい規則ではない
  - consultant-usage.md の `## 相談の数え方` (19 行): 数える単位は `Agent` で起動してから最終の完了報告を返すまでの 1 体で、`SendMessage` で再開しても数は戻らない
  - consultant-usage.md の `## code-reviewer の判定不能` (97 行): 相談の後の `NEEDS_CONTEXT` は `SendMessage` で同じ `code-reviewer` に補う。 相談の前に受けたときの dispatch し直す手段は限定しない
  - consultant-usage.md の `## code-reviewer の判定不能` (99 行) と code-reviewer.md の `## 守ること` (23 行): 相談は 1 dispatch あたり最大 1 回
- 加える内容は、consultant-usage.md の `UNDECIDABLE` の定義 (88 行「相談の結果 (推奨案と理由) を受け取った後も決められない」) の範囲に収まり、目印の意味を変えない。 この修正は、どちらの定めに当たるかを明確にするだけである
- consultant-usage.md と code-reviewer.md に加える内容は同じ意味にする。 code-reviewer.md の「本ファイルは独自の判定を持たない」(15 行) を保つ

### 目印の報告を受けたときの箇条

- workflow-2 の手順 3 の箇条 (91 行) と手順 5 の箇条 (108 行) を、3 つの目印の語 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) と consultant-usage.md の `## code-reviewer の判定不能` への参照だけにする。 目印ごとの扱いと、目印の報告の扱いにかかわる定めを書き写さない
- 2 つの箇条は、どちらも独立した箇条として残す。 1 つにまとめたり、消したりしない
- 2 つの箇条から削る文と、その定めが残る正本の箇所は次のとおりである。 workflow-2 だけにある定めはない

| 削る文 (91 行・108 行の共通の内容) | 定めが残る正本の箇所 |
| --- | --- |
| `NEEDS_CONSULT` は consultant に相談して推奨案を `SendMessage` で同じ `code-reviewer` に渡す | consultant-usage.md の `## code-reviewer の判定不能` の `NEEDS_CONSULT` の扱い (95 行) |
| `UNDECIDABLE` は人間に質問する | 同節の `UNDECIDABLE` の扱い (96 行) |
| `NEEDS_CONTEXT` は consultant に相談せず足りない情報を補う | 同節の `NEEDS_CONTEXT` の扱い (97 行) |
| `NEEDS_CONSULT` の相談の後に `NEEDS_CONTEXT` を受けたときは、新しい `Agent` で起動し直さず、`SendMessage` で同じ `code-reviewer` に補う | 同節の `NEEDS_CONTEXT` の扱い (97 行) |
| 先頭行が目印でなく判定も返していない報告は、`SendMessage` で返し直させる | 同節の「先頭行が目印でなく、判定も返していない報告を受けたときは」(98 行) |
| 目印の報告はレビューの完了ではなく、手順 3 の修正ループのラウンドを消費せず、`## エスカレーション` のレビューの失敗にも数えない | 同節の「目印の報告はレビューの完了ではない」(100 行) |
| 一部の項目を確かめられなかったと書く判定は判定であり、目印の報告ではない | 同節の「3 つの目印は通常の判定の出力とは別の報告である」(91 行) |

- 「先頭行が目印でなく判定も返していない報告」は目印の報告ではない。 箇条を参照だけにすると、workflow-2 からこの報告への言及がなくなり、正本の consultant-usage.md 98 行だけに残る。 合意要件 2 の「だけ」に従い、workflow-2 には残さない
- consultant-usage.md 100 行は、workflow-2 の手順 3 の修正ループと `## エスカレーション` を参照している。 2 つの箇条を縮めても、この参照先は workflow-2 に残る
- 扱いの書き写しがある箇所は、workflow-2 の上記 2 つの箇条だけである。 workflow-2 の `## サブエージェントの dispatch` の表 (50 行) と `## エスカレーション` (150 行)、`CLAUDE.md` は、`code-reviewer` の判定不能という場面の名前を挙げるだけで、扱いを書いていない

### 変えないもの

- workflow-2 の変更は、手順 3 の箇条 (91 行) と手順 5 の箇条 (108 行) に限る。 ほかの箇所は変えない。 特に次の箇所
  - 手順 3 の `implementer` の dispatch プロンプトの箇条 (83〜85 行)、手順 3・手順 5 の `code-reviewer` の dispatch プロンプトに目印を書く箇条 (88 行、106 行)、手順 3 の `implementer` の `NEEDS_CONSULT` の報告を受けたときの箇条 (90 行)
  - `## サブエージェントの dispatch` の表の `consultant` の行 (50 行)
  - `## エスカレーション` の「相談は判断点ごとに 1 回とする」(142 行) と、`implementer` の行き詰まりや `code-reviewer` の判定不能で相談済みの問題の扱いを含む段落 (150 行)
- consultant-usage.md の変更は、`## code-reviewer の判定不能` の中の、合意要件 1 で加える内容と 90 行の文に入れる限定の語に限る。 ほかの節 (`## dispatch の失敗`、`## エスカレーションの報告` を含む) は変えない
- consultant-usage.md の `## code-reviewer の判定不能` のうち、合意要件 1 で加える内容と、90 行の文に入れる限定の語を除く記述 (3 つの目印の定義と続けて書く項目、目印ごとのオーケストレーターの扱い、目印でも判定でもない報告の扱い、相談の上限、目印の報告がレビューの完了でないこと)
- code-reviewer.md のうち、合意要件 1 で加える内容と、20 行の文に入れる限定の語を除く記述
- consultant-usage.md の `## 相談の数え方`、`## 人間への質問`、相談の上限 (`implementer` の 1 dispatch あたり 2 回、`code-reviewer` の 1 dispatch あたり 1 回、エスカレーションの判断点ごとに 1 回、執筆方針の相談の設計 1 件につき 1 回)、`## 目的と対象` が挙げる 5 つの場面
- 節の名前 `## code-reviewer の判定不能` (workflow-2 と code-reviewer.md が名前で参照する)
- 今の規約に定めがない次の 2 つは、どちらも定めないまま残す (design doc の `## 範囲外`)。 合意要件 1 で加える文の文言でも定めない
  - 相談の結果を受け取った後に、`UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たるときの優先
  - `NEEDS_CONTEXT` の回数の上限
- `### 対象ファイル` の表にない既存のファイル。 特に `.claude/agents/implementer.md`、`.claude/agents/spec-writer.md`、`CLAUDE.md`、`docs/thoughts/`、`docs/superpowers/specs/` の既存のファイル (f101 の design doc / feature doc を含む)

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| V1 | consultant-usage.md の `## code-reviewer の判定不能` と code-reviewer.md の `## 守ること` の両方で、相談の結果を受け取った後に情報を補い、足りない情報がなくなったうえでなお決められない場合は `UNDECIDABLE` を返すことが定まっている。 「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」の文が、その文だけを読んでも相談の結果を受け取る前に限ると読める。 情報を補って決められた場合は目印を付けずに判定を返すと読め、「情報を補った後は必ず `UNDECIDABLE`」とは読めない。 加えた文が、相談の結果を受け取った後に `UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たるときの優先と、`NEEDS_CONTEXT` の回数の上限を定めていない (補った後もなお情報が足りない場合に `UNDECIDABLE` を返すとは定めていない)。 2 ファイルの内容が同じ意味であり、code-reviewer.md が独自の判定を持たない | 同じ dispatch の単位の中で、相談の結果を受け取る前に情報を補った場合 (なお決められなければ `NEEDS_CONSULT`) と、受け取った後に情報を補った場合 (足りない情報がなくなってなお決められなければ `UNDECIDABLE`)。 相談の結果を受け取った後に情報を補い、足りない情報がなくなってなお決められない場合 (`UNDECIDABLE`) と、補った後もなお情報が足りない場合 (本件では定めない)。 情報を補って決められた場合 (目印なしの判定) と、決められない場合 (目印) | 1 |
| V2 | workflow-2 の手順 3 と手順 5 の、`code-reviewer` から目印の報告を受けたときの箇条が、それぞれ独立した箇条として残り、3 つの目印の語と consultant-usage.md の `## code-reviewer の判定不能` への参照だけからなる。 目印ごとの扱い、相談の後の `NEEDS_CONTEXT` の補い方、目印でも判定でもない報告の返し直し、目印の報告がレビューの完了でないこととラウンドとレビューの失敗の数え方、一部の項目を確かめられなかった判定の扱いを書いていない | 目印の報告を受けたときの箇条 (対象) と、dispatch プロンプトに目印を書く箇条 (対象外。 V4)。 手順 3 の箇条と手順 5 の箇条 (両方) | 2 |
| V3 | V2 で 2 つの箇条から削った各文 (`### 目印の報告を受けたときの箇条` の表の各行) に対応する定めが、consultant-usage.md の `## code-reviewer の判定不能` に残っている | なし | 2 |
| V4 | workflow-2 の変更が手順 3 の箇条 (91 行) と手順 5 の箇条 (108 行) に限られ、ほかの箇所 (手順 3 の `implementer` の dispatch プロンプトの箇条、手順 3・手順 5 の `code-reviewer` の dispatch プロンプトに目印を書く箇条、手順 3 の `implementer` の `NEEDS_CONSULT` の報告を受けたときの箇条、`## サブエージェントの dispatch` の表の `consultant` の行、`## エスカレーション` の「相談は判断点ごとに 1 回」と 150 行の段落を含む) が変わらない。 consultant-usage.md の変更が `## code-reviewer の判定不能` の中に限られ、ほかの節 (`## dispatch の失敗`、`## エスカレーションの報告` を含む) が変わらない。 consultant-usage.md の `## code-reviewer の判定不能` と code-reviewer.md が、合意要件 1 で加える内容と、「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」の文に入れる限定の語のほかに変わらない。 consultant-usage.md の `## 相談の数え方`、`## 人間への質問`、相談の上限、`## 目的と対象` の 5 つの場面が変わらない。 節の名前 `## code-reviewer の判定不能` が変わらない。 相談の結果を受け取った後に `UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たるときの優先と、`NEEDS_CONTEXT` の回数の上限が、どちらも定められないまま残る。 `### 対象ファイル` の表にない既存のファイルを変更していない | なし | 3 |

## 受け入れ条件

1. `## 検証項目` の V1〜V4 をすべて満たす

## 実装計画で決めること

- consultant-usage.md と code-reviewer.md に加える文の文言と、`UNDECIDABLE` を返すことを加える文の位置 (consultant-usage.md の 90 行の側か 92 行の側か、code-reviewer.md の 20 行の側か 22 行の側かを含む)。 90 行・20 行の文に限定の語を入れることは位置にかかわらず要る。 `### 相談の結果を受け取った後に情報を補った場合の目印` の条件を満たす範囲で決める
- 加える文に、相談の数を数える単位 (`## 相談の数え方`) への言及を含めるか。 含めても含めなくても、「受け取った後」の読み方は既存の定めから導けるため、手順は変わらない
- workflow-2 の手順 3・手順 5 の箇条の文言。 手順 3 の箇条の主語の限定「(task reviewer / scoped re-review)」を残すかを含む。 主語の限定は扱いではなく、残しても合意要件 2 に反しない
- 各検証項目を確かめる手段 (検証コマンドか目視か) と、その期待値
