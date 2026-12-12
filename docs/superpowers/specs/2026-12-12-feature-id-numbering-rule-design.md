# feature-id の採番の規則を設計ステージの規約に加える (design doc)

- 日付: 2026-12-12
- 対象ファイル: [workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[spec-writer.md](../../../.claude/agents/spec-writer.md)

## 背景

- feature doc の番号 f026〜f029 は、2026-12-11 の設計と 2026-12-12 の設計が同じ番号を使い、2 つずつある ([2026-12-12-duplicate-feature-ids-f026-f029.md](../../thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md))。 並行するセッションが同じ番号を取りうる
- 直近の設計では、オーケストレーターが開始番号 f057 を渡したが f057〜f059 は使用済みで、`spec-writer` が f060 から振って重複を避けた
- 現行の規約は、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の `## spec-writer への委譲` の dispatch で渡す事項と、[spec-writer.md](../../../.claude/agents/spec-writer.md) の `## 入力` に「feature doc の feature-id の開始番号 (複数に分割する場合は `spec-writer` が連番で採番する)」と書くだけで、開始番号の決め方をどこにも定めていない
- `spec-writer` は `Bash` を持たず (`Read`、`Glob`、`Grep`、`Write`、`Edit`、`advisor` だけ)、`git fetch` を実行できない。 見られるのは dispatch で渡された作業ツリーのファイルだけである
- 設計ステージの doc は main へ直接コミットする ([workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の手順の後の段落、[CLAUDE.md](../../../CLAUDE.md) の `### 設計と実装の原則` の原則 2)。 main へ直接コミットした場合は、コミットしてから push するまでの間、その feature doc は `origin/main` には現れない
- workflow-1 には push の手順を定めた記述がない。 [workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の手順 1 が、実装の着手前に「設計ステージの docs を main に push 済みであること」を確かめると定めているだけである
- `origin` の main への push は 1 つずつしか通らず、先に入った変更を取り込んでいない push は non-fast-forward で拒まれる

## 合意要件

1. 設計ステージの規約に、feature-id の採番の規則を加える: 新しい feature doc の feature-id は、`docs/superpowers/specs/` にある feature doc の最大の番号の次から使う。
2. 採番の番号は、次の 3 回で確かめる。 (1) オーケストレーターが、`spec-writer` に開始番号を渡す前に、最新の main を取得して最大の番号を確かめる。 (2) `spec-writer` が、feature doc を書く前に、手元の `docs/superpowers/specs/` で最大の番号を確かめる。 渡された開始番号がすでに使われていたら、最大の番号の次から振り、完了報告でそのことを伝える。 (3) オーケストレーターが、新しい feature doc を main へ push する直前に、最新の main を取り込んで、番号が重複していないことを確かめる。 重複していたら、番号を振り直してから push する。
3. すでに重複している f026〜f029 は振り直さない。 対応は `docs/thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md` に記録したとおりとする。

### 範囲外

- 既存の feature doc の番号・ファイル名の変更。
- 欠番 (f034〜f039) を埋めること。

## 設計

本件は規約文書とエージェント定義の変更であり、[design-depth.md](../../rules/design-depth.md) の判定テストの (A) を「オーケストレーター・サブエージェント・開発者が従う手順と、レビューやゲートの判定結果」と読み替える。 本件は、加える文の文面がそのまま手順と判定 (読み替えた (A)) を決めるため、加える文を文面まで feature doc で決め、実装計画では文面を変えない (f009・f044 が文面を実装計画に送ったのとは扱いが異なる)。

### 採番の規則 (合意要件 1)

- 新しい feature doc の feature-id は、`docs/superpowers/specs/` にある feature doc の最大の番号の次から使う
- 番号は feature doc のファイル名 `YYYY-MM-DD-<feature-id>-<feature>.md` の `<feature-id>` で数える。 design doc のファイル名は feature-id を持たないため数えない
- 最大の番号より小さい欠番は使わない (合意要件 1 の「最大の番号の次から」の帰結である。 既存の欠番 f034〜f039 を埋めないことは範囲外の定めとも一致する)
- 規則の正本は [workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の `## spec-writer への委譲` に新しく置く `### feature-id の採番` とし、手順 3、dispatch で渡す事項、main へのコミットの段落からそこを指す。 [spec-writer.md](../../../.claude/agents/spec-writer.md) は自分が行う確認と振り直しの書き換えだけを書き、規則は正本へのリンクで参照する

### 3 回の確認 (合意要件 2)

確かめる主体ごとに、使えるツールで見る方法を定める。

- (1) オーケストレーター (開始番号を渡す前): `git fetch origin main` を実行した後に、`origin/main` とローカルの `main` のそれぞれの `docs/superpowers/specs/` のファイル名と、自分の作業ツリーの `docs/superpowers/specs/` のファイル名を合わせて最大の番号を求め、その次を開始番号として渡す
  - ローカルの `main` を合わせるのは、main へ直接コミットした場合に、まだ push していない feature doc を数えるためである。 worktree はローカルの `main` の参照を共有するため、別の worktree のセッションが main へ直接コミットしたものも見える
  - 作業ツリーを合わせるのは、同じセッションでまだコミットしていない feature doc を数えるためである
  - main 以外のブランチにあってまだマージされていない feature doc は見えないため数えない。 その feature doc との重複は (3) で見つける
- (2) `spec-writer` (新しい feature doc を書く前): `git fetch` を実行できないため、dispatch で渡されたリポジトリの作業ツリーの `docs/superpowers/specs/` のファイル名を `Glob` で得て、最大の番号を求める。 この確認は最新の main を見るものではなく、渡された開始番号の数え違いと、同じ作業ツリーで後から増えた feature doc を拾うためのものである
  - 渡された開始番号が最大の番号以下なら、最大の番号の次から振り、完了報告で、渡された開始番号・使った番号・確かめた最大の番号を伝える
  - 渡された開始番号が最大の番号より大きければ、渡された番号をそのまま使い、下げない。 作業ツリーが `origin/main` より古いと `spec-writer` の見る最大の番号は小さくなるため、下げると使用済みの番号に戻りうる
  - 開始番号が渡されないまま新しい feature doc を書く場合は、最大の番号の次から振り、完了報告でそのことを伝える
  - 複数の feature doc に分割する場合に開始番号から連番で振る定めは変えない。 開始番号が最大の番号より大きければ、続く連番もすべて未使用である
- (3) オーケストレーター (新しい feature doc を含むコミットを main へ push する直前): `git fetch origin main` を実行し、push するブランチを `git rebase origin/main` で最新の main の上に載せた後に、作業ツリーの `docs/superpowers/specs/` で、新しい feature doc の feature-id を持つ feature doc がほかにないことを確かめる。 重複していたら、次節の手順で振り直してから push する。 push が non-fast-forward で拒まれたら、(3) をやり直す
  - (3) は、workflow-1 の手順の後にある「作成・修正した design doc / feature doc / 判断記録は、その都度 main へ直接コミットする」の段落に push の直前の確認として加え、`### feature-id の採番` を指す
  - main へ push する経路では、新しい feature doc を含むコミットは、手順 5 で Issue を登録する前に (3) を経て main へ push する。 Issue には feature doc へのリンクを含めるため、登録の時点で main にその feature doc がある必要があり、Issue の登録後に振り直す事態を避けられる

### 番号の振り直し (合意要件 2 の (3))

- 振り直すのは重複した新しい feature doc だけとし、取り込んだ後の `docs/superpowers/specs/` の最大の番号の次から振る。 main にすでにある feature doc (範囲外) と、同じ設計のほかの新しい feature doc は変えない
- 分担は次のとおりとする
  - オーケストレーターが `git mv` で feature doc のファイル名を新しい番号に変える。 ファイル名の変更は git の操作であり、`spec-writer` は `Bash` を持たず実行できない
  - オーケストレーターが `spec-writer` に新旧の番号と対象のファイル (振り直した feature doc と、それを指す design doc と feature doc) を渡し、doc の中の feature-id とリンクの書き換えを委譲する
  - `docs/superpowers/specs/` の外 (その設計で書いた `docs/thoughts/` の判断記録) にある番号は、オーケストレーターが書き換える。 `spec-writer` は `docs/superpowers/specs/` の外を書けず、判断記録はオーケストレーターが書くものである
  - 理由: feature-id の書き換え (見出し、feature doc の表、本文の番号) は、[CLAUDE.md](../../../CLAUDE.md) の原則 3 がオーケストレーターに直接の修正を許す機械的な修正 (誤字・脱字の修正、リンク切れの修正、Markdown の書式の修正の 3 つに限る) に当たらない。 規約で機械的な修正に含めるには CLAUDE.md の原則 3 を変える必要があり、本件の範囲を超える
- 書き換えが feature-id とファイル名のリンクだけに収まることをオーケストレーターが差分で確かめれば、レビュー済みの doc の要件レビューゲートはやり直さない。 番号は (A)〜(D) のどれも変えないためである
- Issue の登録後に振り直した場合 (main 以外のブランチの経路で、マージの直前に重複が見つかった場合など) は、オーケストレーターが、振り直した feature doc を参照するすべての Issue のタイトルと本文の feature-id とリンクを `gh issue edit` で合わせ、それらの Issue の仕様レビューゲートを再実行する (workflow-1 の「feature doc を修正した場合は、その feature doc を参照する他の Issue の仕様レビューゲートも再実行する」に揃える)。 Issue の本文と feature doc の一致 (仕様レビューゲートの観点 1・2) を確かめ直すためである。 `approved` を付けた後なら、外してから再実行し、`PASS` で付け直す

### 同時の競合 (合意要件 2 の (3))

- main へ push する経路では、push は 1 つずつしか通らず、先に入った変更を取り込んでいない push は non-fast-forward で拒まれる。 拒まれた側は (3) をやり直すため、最新の main を取り込んだ上で重複を確かめることになり、(1) と (2) を同時に通った 2 つのセッションの feature doc が重複したまま main に入ることはない
- design doc / feature doc を main 以外のブランチにコミットして PR でマージする経路では、(3) をマージの直前に行う。 ブランチを `git rebase origin/main` で最新の main の上に載せ、重複を確かめ、重複していれば振り直して push してからマージする
- それでも残るもの: PR のマージは別の feature doc のファイル名が違えば衝突せず拒まれないため、確かめてからマージするまでの間に別の PR が同じ番号の feature doc を入れることは (3) で防げない。 マージした後に見つかった重複は振り直さず、f026〜f029 と同じく `docs/thoughts/` に記録する

### f026〜f029 (合意要件 3)

- 採番の規則の節に、すでに重複している f026〜f029 は振り直さず、扱いは判断記録のとおりとする、という 1 文を置く。 規則を読んだ者が重複を見つけて振り直すことを防ぐ
- 既存の feature doc の番号とファイル名は変えない (範囲外)

### 変更範囲

- 変更するのは [workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) と [spec-writer.md](../../../.claude/agents/spec-writer.md) の 2 ファイルとする
- 次のファイルは変えない。 採番に触れる記述がないことを Grep で確かめた
  - [CLAUDE.md](../../../CLAUDE.md): `### 設計と実装の原則` は手順を規約文書へ委ねており、採番の規則を持つ必要がない。 振り直しの書き換えは `spec-writer` に委譲するため、原則 3 の機械的な修正の範囲も変えない
  - [spec-reviewer.md](../../../.claude/agents/spec-reviewer.md)、[design-depth.md](../../rules/design-depth.md)、`.claude/skills/create-github-issue/SKILL.md`
  - [workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md): `## 対象 Issue の決定` の feature doc を修正する経路は既存の feature doc を直すだけで、新しい feature-id を振らない
- [CLAUDE.md](../../../CLAUDE.md) の原則 6 により、本件は Issue、worktree、PR で反映する。 実装ステージの PR に含まれる実装計画 (`docs/superpowers/plans/` 配下) と判断記録 (`docs/thoughts/` 配下) は変更対象に数えない

### 外部ライブラリ

- 本件は規約文書とエージェント定義の変更だけであり、外部クレートに言及しない。 要件レビューゲートの観点 6 の対象となる記述はない

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| 重複している f026〜f029 の片方の 4 件を新しい番号に振り直す | ファイル名・コード・テスト名・計画書・tech-spec を変える必要があり、マージ済みの Issue・PR・コミットメッセージの番号は直せず、かえって食い違いが増える ([2026-12-12-duplicate-feature-ids-f026-f029.md](../../thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md) の案 B) |
| `spec-writer` の見た最大の番号と渡された開始番号が食い違うとき、常に `spec-writer` の見た最大の番号の次を使う | 作業ツリーが `origin/main` より古いと番号が下がり、オーケストレーターが避けた使用済みの番号に戻りうる |
| 振り直しの書き換えを、規約で機械的な修正に含めてオーケストレーターが直接行う | CLAUDE.md の原則 3 が機械的な修正を 3 つに限っており、規約文書だけでは広げられない。 CLAUDE.md を変えるのは合意要件の範囲を超える |

## feature doc

| feature-id | feature doc | 内容 |
| --- | --- | --- |
| f065 | [2026-12-12-f065-feature-id-numbering-rule.md](2026-12-12-f065-feature-id-numbering-rule.md) | workflow-1 に `### feature-id の採番` (3 回の確認と振り直し) を加えて手順 3・dispatch で渡す事項・main へのコミットの段落から指し、spec-writer.md に書く前の確認・振り直しの書き換え・完了報告の項目を加える |

変更は 2 ファイルの互いに関連する箇所 (同じ規則の正本と、それに従うエージェント定義) に限られ、片方だけをマージすると正本へのリンクが切れるか規則と手順が食い違うため、feature doc は 1 件とする。

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. 最大の番号の次から使う規則を加える | f065 | `### 採番の規則` | 対象 (規約の手順を変える) |
| 2. 3 回の確認 ((1) 渡す前、(2) 書く前、(3) main へ push する直前) と振り直し | f065 | `### 3 回の確認`、`### 番号の振り直し`、`### 同時の競合` | 対象 |
| 3. f026〜f029 は振り直さない | f065 | `### f026〜f029` | 対象 (規約に 1 文を加える) |
| 範囲外 (既存の番号・ファイル名の変更、欠番を埋めること) | f065 (範囲外として記載) | `### 採番の規則`、`### 番号の振り直し`、`### f026〜f029`、`### 変更範囲` | 対象外 (範囲外)。 ただし f065 は確認用の検証項目を持つ |

## 登録 Issue

| feature-id | Issue |
| --- | --- |
| f065 | #121 |
