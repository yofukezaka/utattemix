# f065: feature-id の採番の規則を設計ステージの規約に加える (feature doc)

- 日付: 2026-12-12
- design doc: [2026-12-12-feature-id-numbering-rule-design.md](2026-12-12-feature-id-numbering-rule-design.md)
- type: docs
- 対象ファイル: [workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[spec-writer.md](../../../.claude/agents/spec-writer.md)
- 依存: なし

## 目的

feature doc の番号が並行するセッションの間で重複したまま main に入らないように、次の 3 つを設計ステージの規約とエージェント定義に加える。

- 新しい feature-id を `docs/superpowers/specs/` の feature doc の最大の番号の次から振る規則
- オーケストレーターと `spec-writer` が番号を 3 回確かめる手順
- 重複が見つかったときの振り直しの手順

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 最大の番号の次から使う規則を加える | `### workflow-1 の変更` (W1、W2、W3) | 対象 | V1、V2 |
| 2. 3 回の確認と振り直し | `### workflow-1 の変更` (W2、W3、W4)、`### spec-writer.md の変更` (S1〜S4) | 対象 | V2〜V8 |
| 3. f026〜f029 は振り直さない | `### workflow-1 の変更` (W3) | 対象 | V9 |
| 範囲外 (既存の番号・ファイル名の変更、欠番を埋めること) | `### 変えないもの`、`## 範囲外` | 対象外 (範囲外) | V10 (確認用として持つ) |

[CLAUDE.md](../../../CLAUDE.md) の `### 設計と実装の原則` の原則 6 により、本 feature は Issue、worktree、PR で反映する。

## 変更内容

本件は、加える文の文面がそのまま手順と判定 ([design-depth.md](../../rules/design-depth.md) の読み替えた (A)) を決めるため、加える文を文面まで設計で決める。 実装計画では文面を変えず、次の文面をそのまま使う。

### workflow-1 の変更

[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) に次の 4 か所の変更を加える。

**W1: 手順 3 の末尾に 1 文を加える。** 手順 3 の箇条 (「`spec-writer` に design doc の内容を…」で始まり「…`SendMessage` で継続する」で終わる) の末尾に、区切りの「。 」を足して次の 1 文を続ける。 「。 」を足すことも W1 の変更に含まれる。 置き換え後の箇条の末尾は次の形になる。

```markdown
…分けて依頼する場合は、 feature doc の執筆は同じ `spec-writer` に `SendMessage` で継続する。 feature-id の番号は `### feature-id の採番` に従って振る
```

**W2: `## spec-writer への委譲` の dispatch で渡す事項の箇条を置き換える。** 現行の箇条

```markdown
- design doc のファイル名、feature doc の feature-id の開始番号 (複数に分割する場合は `spec-writer` が連番で採番する)、feature 分割の方針
```

を次の箇条に置き換える。

```markdown
- design doc のファイル名、feature doc の feature-id の開始番号 (`### feature-id の採番` に従ってオーケストレーターが確かめた番号。 複数に分割する場合は `spec-writer` が連番で採番する)、feature 分割の方針
```

**W3: `## spec-writer への委譲` の末尾に節を加える。** 同節の最後の段落 (「オーケストレーターが design doc / feature doc を直接編集してよいのは…」) の後、`## レビューゲート` の前に、次の節を置く。

```markdown
### feature-id の採番

新しい feature doc の feature-id は、`docs/superpowers/specs/` にある feature doc の最大の番号の次から使う。 番号は feature doc のファイル名 `YYYY-MM-DD-<feature-id>-<feature>.md` の `<feature-id>` で数える。 design doc のファイル名は feature-id を持たないため数えない。 最大の番号より小さい欠番は使わない。

番号は次の 3 回で確かめる。

1. オーケストレーターが、`spec-writer` に開始番号を渡す前に、最新の main を取得して最大の番号を確かめる。 `git fetch origin main` を実行した後に、`origin/main` とローカルの `main` のそれぞれの `docs/superpowers/specs/` のファイル名を `git ls-tree --name-only <参照> docs/superpowers/specs/` で得て、自分の作業ツリーの `docs/superpowers/specs/` のファイル名と合わせ、その中の最大の番号の次を開始番号として渡す。 ローカルの `main` を合わせて見るのは、main へ直接コミットした場合に、まだ push していない feature doc を数えるためである。 作業ツリーを合わせて見るのは、まだコミットしていない feature doc を数えるためである。 main 以外のブランチにあってまだマージされていない feature doc は見えないため数えず、その feature doc との重複は 3 で見つける
2. `spec-writer` が、新しい feature doc を書く前に、手元の `docs/superpowers/specs/` で最大の番号を確かめる。 `spec-writer` は `Bash` を持たず `git fetch` を実行できないため、dispatch で渡されたリポジトリの作業ツリーの `docs/superpowers/specs/` のファイル名を `Glob` で得て、最大の番号を求める。 この確認は、渡された開始番号の数え違いと、同じ作業ツリーで後から増えた feature doc を拾うためのものである
3. オーケストレーターが、新しい feature doc を含むコミットを main へ push する直前に、最新の main を取り込んで、番号が重複していないことを確かめる。 `git fetch origin main` を実行し、push するブランチを `git rebase origin/main` で最新の main の上に載せた後に、作業ツリーの `docs/superpowers/specs/` で、新しい feature doc の feature-id を持つ feature doc がほかにないことを確かめる。 重複していたら、下の振り直しの手順で番号を振り直してから push する。 push が non-fast-forward で拒まれたら、3 をやり直す。 main へ push する経路では、新しい feature doc を含むコミットは、手順 5 で Issue を登録する前に 3 を経て main へ push する

2 で、渡された開始番号が最大の番号以下なら、`spec-writer` は最大の番号の次から振り、完了報告で、渡された開始番号・使った番号・確かめた最大の番号を伝える。 渡された開始番号が最大の番号より大きければ、`spec-writer` は渡された番号をそのまま使い、下げない。 作業ツリーが `origin/main` より古いと、2 の最大の番号は 1 の最大の番号より小さくなるためである。 開始番号が渡されないまま新しい feature doc を書く場合は、`spec-writer` は 2 の最大の番号の次から振り、完了報告でそのことを伝える。

3 で重複が見つかったときは、重複した新しい feature doc だけを、取り込んだ後の `docs/superpowers/specs/` の最大の番号の次から振り直す。 main にすでにある feature doc と、同じ設計のほかの新しい feature doc は変えない。 オーケストレーターが `git mv` でファイル名を新しい番号に変え、`spec-writer` に新旧の番号と対象のファイル (振り直した feature doc と、それを指す design doc と feature doc) を渡して、doc の中の feature-id とリンクの書き換えを委譲する。 feature-id の書き換えは [CLAUDE.md](../../CLAUDE.md) の原則 3 の機械的な修正に当たらないため、オーケストレーターは直接書き換えない。 `docs/superpowers/specs/` の外 (その設計で書いた `docs/thoughts/` の判断記録) にある番号は、オーケストレーターが書き換える。 書き換えが feature-id とファイル名のリンクだけに収まることをオーケストレーターが差分で確かめれば、レビュー済みの doc の要件レビューゲートはやり直さない。 Issue の登録後に振り直した場合は、オーケストレーターが、振り直した feature doc を参照するすべての Issue のタイトルと本文の feature-id とリンクを `gh issue edit` で合わせ、それらの Issue の仕様レビューゲートを再実行する。 `approved` を付けた後なら、外してから再実行し、`PASS` で付け直す。

main へ push する経路では、push は 1 つずつしか通らず、先に入った変更を取り込んでいない push は non-fast-forward で拒まれるため、3 を経た feature doc が重複したまま main に入ることはない。 design doc / feature doc を main 以外のブランチにコミットして PR でマージする場合は、3 をマージの直前に行う。 ブランチを `git rebase origin/main` で最新の main の上に載せて重複を確かめ、重複していれば振り直して push してからマージする。 確かめてからマージするまでの間に別の PR が同じ番号の feature doc を入れることは 3 では防げないため、マージした後に見つかった重複は振り直さず、`docs/thoughts/` に記録する。

すでに重複している f026〜f029 は振り直さない。 扱いは [2026-12-12-duplicate-feature-ids-f026-f029.md](../thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md) に記録したとおりとする。
```

**W4: main へのコミットの段落に 1 文を加える。** 手順の後の段落「作成・修正した design doc / feature doc / 判断記録は、その都度 main へ直接コミットする。」の後に、同じ段落の 2 文目として次の文を続ける。

```markdown
新しい feature doc を含むコミットを main へ push する直前に、`### feature-id の採番` の 3 の確認を行う。
```

### spec-writer.md の変更

[spec-writer.md](../../../.claude/agents/spec-writer.md) に次の 4 か所の変更を加える。

**S1: `## 入力` の箇条を置き換える。** 現行の箇条

```markdown
- design doc のファイル名、feature doc の feature-id の開始番号 (複数に分割する場合は `spec-writer` が連番で採番する)、feature 分割の方針
```

を次の箇条に置き換える。

```markdown
- design doc のファイル名、feature doc の feature-id の開始番号 (オーケストレーターが最新の main で確かめた番号。 複数に分割する場合は `spec-writer` が連番で採番する)、feature 分割の方針
```

**S2: `## 守ること` に箇条を加える。** 「feature doc は「独立して実装・マージ可能な機能の単位」に分割し、…」の箇条の直後に、次の箇条を置く。

```markdown
- 新しい feature doc を書く前に、dispatch で渡されたリポジトリの作業ツリーの `docs/superpowers/specs/` のファイル名を `Glob` で得て、feature doc の最大の番号を確かめる。 渡された開始番号がその番号以下なら最大の番号の次から振り、その番号より大きければ渡された番号をそのまま使う。 開始番号が渡されなければ、最大の番号の次から振る。 採番の規則の正本は [workflow-1-design-stage.md](../../docs/rules/workflow-1-design-stage.md) の `### feature-id の採番` である
```

**S3: `## 完了報告` に箇条を加える。** 「書いた (または修正した) ファイルのパス一覧」の箇条の直後に、次の箇条を置く。

```markdown
- 渡された feature-id の開始番号を変えた場合は、渡された開始番号、使った番号、確かめた最大の番号。 開始番号が渡されなかった場合は、そのことと、使った番号、確かめた最大の番号
```

**S4: `## 入力` の指摘反映の段落の後に段落を加える。** 「要件レビューゲート / 仕様レビューゲートの指摘反映を依頼されたときは、…」の段落の直後に、次の段落を置く。

```markdown
feature-id の振り直しを依頼されたときは、新旧の番号と対象のファイルのパスを受け取り、doc の中の feature-id とファイル名のリンクだけを書き換える。 ファイル名の変更はオーケストレーターが済ませている。 手順は [workflow-1-design-stage.md](../../docs/rules/workflow-1-design-stage.md) の `### feature-id の採番` に従う。
```

### 変えないもの

- 2 ファイルの中で変えるのは W1〜W4 と S1〜S4 だけとする。 ほかの節の文と、手順 3 と main へのコミットの段落の既存の文は変えない
- 次のファイルは変えない: [CLAUDE.md](../../../CLAUDE.md) (原則 3 の機械的な修正の範囲を含む)、[spec-reviewer.md](../../../.claude/agents/spec-reviewer.md)、[design-depth.md](../../rules/design-depth.md)、[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md)、`.claude/skills/` 配下。 いずれも採番の規則を持つ必要がない (design doc の `### 変更範囲`)
- `docs/superpowers/specs/` の既存の feature doc の番号とファイル名は変えない。 f026〜f029 の重複も振り直さない
- 2 ファイルのほかに差分に含まれてよいのは、本 feature の実装ステージで新しく作る実装計画 (`docs/superpowers/plans/` の下の新しいファイル) と判断記録 (`docs/thoughts/` の下の新しいファイル) だけである ([workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の手順 2 と `## コミットとプッシュの実施主体`)

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| V1 | workflow-1 の `## spec-writer への委譲` の末尾 (`## レビューゲート` の前) に `### feature-id の採番` があり、W3 の第 1 段落の文面 (最大の番号の次から使う、ファイル名の `<feature-id>` で数える、design doc を数えない、欠番を使わない) を含む | 開始番号が最大の番号の次か、最大の番号以下か (以下は規則に反する) | 1 |
| V2 | workflow-1 の手順 3 の末尾が W1 の形 (区切りの「。 」と 1 文) になり、dispatch で渡す事項の箇条が W2 の文面に置き換わっている。 どちらも `### feature-id の採番` を指す | なし | 1、2 |
| V3 | `### feature-id の採番` の 1 の文面が、オーケストレーターが開始番号を渡す前に `git fetch origin main` を実行し、`origin/main`、ローカルの `main`、作業ツリーの 3 つの `docs/superpowers/specs/` のファイル名を合わせて最大の番号を求めると定め、main 以外のブランチの未マージの feature doc は 3 で見つけると定めている | feature doc が 3 つのうち 1 つにだけある場合も最大の番号に数えるか | 2 |
| V4 | `### feature-id の採番` の 2 と続く段落の文面が、`spec-writer` が書く前に作業ツリーの `docs/superpowers/specs/` を `Glob` で見て、渡された開始番号が最大の番号以下なら最大の番号の次から振って 3 つの番号を完了報告で伝え、最大の番号より大きければ下げずに使い、開始番号が渡されなければ最大の番号の次から振って報告すると定めている | 渡された開始番号が `spec-writer` の見た最大の番号以下か、より大きいか、渡されないか | 2 |
| V5 | `### feature-id の採番` の 3 の文面が、新しい feature doc を含むコミットを main へ push する直前に `git fetch origin main` と `git rebase origin/main` で取り込み、新しい feature doc の feature-id の重複を確かめ、重複していれば振り直してから push し、non-fast-forward で拒まれたら 3 をやり直し、Issue の登録 (手順 5) より前に push すると定めている。 W4 の 1 文が main へのコミットの段落にあり、3 を指す | 取り込んだ後の `docs/superpowers/specs/` に同じ feature-id の feature doc がほかにあるか、ないか | 2 |
| V6 | 振り直しの段落の文面が、重複した新しい feature doc だけを取り込んだ後の最大の番号の次から振り直し (同じ設計のほかの新しい feature doc は変えない)、ファイル名の変更をオーケストレーター、doc の中の feature-id とリンクの書き換えを `spec-writer` が行い、`docs/superpowers/specs/` の外 (`docs/thoughts/` の判断記録) の番号はオーケストレーターが書き換え、差分が feature-id とリンクだけなら要件レビューゲートをやり直さず、Issue の登録後なら振り直した feature doc を参照するすべての Issue を `gh issue edit` で合わせて仕様レビューゲートを再実行する (`approved` は外して付け直す) と定めている | 振り直しが Issue の登録の前か後か。 差分が feature-id とリンクだけか、それ以外を含むか | 2 |
| V7 | 経路の段落の文面が、main へ push する経路では重複したまま main に入らない理由 (push が 1 つずつ通り non-fast-forward が拒まれる) を示し、PR でマージする経路では 3 をマージの直前に行い、マージ後に見つかった重複は振り直さず `docs/thoughts/` に記録すると定めている | main へ push する経路か、PR でマージする経路か | 2 |
| V8 | spec-writer.md の `## 入力` の箇条が S1 の文面に置き換わり、`## 入力` に S4 の段落、`## 守ること` に S2 の箇条、`## 完了報告` に S3 の箇条がある。 S2 の判定が V4 の規則と同じで、S2 と S4 が `### feature-id の採番` へのリンクを持つ | 渡された開始番号が `spec-writer` の見た最大の番号以下か、より大きいか、渡されないか | 2 |
| V9 | `### feature-id の採番` の最後の段落が、f026〜f029 を振り直さないことと、判断記録へのリンクを含み、リンクが解決する | なし | 3 |
| V10 | 変更の差分に含まれるファイルが、workflow-1、spec-writer.md と `### 変えないもの` が認める新しいファイルだけである (`CLAUDE.md`、`docs/superpowers/specs/`、`crates/`、ほかの `docs/rules/` と `.claude/` のファイルを含まない)。 2 ファイルの中の差分が W1〜W4 と S1〜S4 の箇所だけに収まる | 差分のファイルと箇所が認めた範囲の内か外か | 3、範囲外 |

## 受け入れ条件

1. `## 検証項目` の V1〜V10 をすべて満たす

## 実装計画で決めること

- V1〜V10 を確かめる手段 (検証コマンドか手作業の確認か)、そのコマンドと期待値

## 範囲外

- 既存の feature doc の番号・ファイル名の変更 (f026〜f029 の重複の振り直しと、PR の経路でマージした後に見つかった重複の振り直しを含む)
- 欠番 (f034〜f039) を埋めること
- CLAUDE.md の原則 3 の機械的な修正の範囲を広げること
