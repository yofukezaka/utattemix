# feature-id の採番の規則を設計ステージの規約に加える (design doc)

- 日付: 2026-12-12
- 対象ファイル: [workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[spec-writer.md](../../../.claude/agents/spec-writer.md)

## 背景

- feature doc の番号 f026〜f029 は、2026-12-11 の設計と 2026-12-12 の設計が同じ番号を使い、2 つずつある ([2026-12-12-duplicate-feature-ids-f026-f029.md](../../thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md))。 並行するセッションが同じ番号を取りうる
- 直近の設計では、オーケストレーターが開始番号 f057 を渡したが f057〜f059 は使用済みで、`spec-writer` が f060 から振って重複を避けた
- 現行の規約は、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の `## spec-writer への委譲` の dispatch で渡す事項と、[spec-writer.md](../../../.claude/agents/spec-writer.md) の `## 入力` に「feature doc の feature-id の開始番号 (複数に分割する場合は `spec-writer` が連番で採番する)」と書くだけで、開始番号の決め方をどこにも定めていない
- `spec-writer` は `Bash` を持たず (`Read`、`Glob`、`Grep`、`Write`、`Edit`、`advisor` だけ)、`git fetch` を実行できない。 見られるのは dispatch で渡された作業ツリーのファイルだけである
- 設計ステージの doc は main へ直接コミットする ([CLAUDE.md](../../../CLAUDE.md) の `### 設計と実装の原則` の原則 2)。 コミットしてからプッシュするまでの間、その feature doc は `origin/main` には現れない

## 合意要件

1. 設計ステージの規約に、feature-id の採番の規則を加える: 新しい feature doc の feature-id は、`docs/superpowers/specs/` にある feature doc の最大の番号の次から使う。
2. 採番の前に、その時点の最新の main の `docs/superpowers/specs/` を見て最大の番号を確かめる。 確かめるのは、オーケストレーターが `spec-writer` に開始番号を渡す前と、`spec-writer` が feature doc を書く前の 2 回とする。 渡された開始番号がすでに使われていたら、`spec-writer` は最大の番号の次から振り、完了報告でそのことを伝える。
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
- 規則の正本は [workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の `## spec-writer への委譲` に新しく置く `### feature-id の採番` とし、手順 3 と dispatch で渡す事項からそこを指す。 [spec-writer.md](../../../.claude/agents/spec-writer.md) は自分が行う確認だけを書き、規則は正本へのリンクで参照する

### 最新の main で確かめる 2 回の確認 (合意要件 2)

確かめる主体ごとに、使えるツールで「その時点の最新の main」を見る方法を定める。

- オーケストレーター (開始番号を渡す前): `git fetch origin main` を実行した後に、`origin/main` とローカルの `main` のそれぞれの `docs/superpowers/specs/` のファイル名と、自分の作業ツリーの `docs/superpowers/specs/` のファイル名を合わせて最大の番号を求め、その次を開始番号として渡す
  - ローカルの `main` を合わせるのは、main へ直接コミットしてまだプッシュしていない feature doc を数えるためである。 worktree はローカルの `main` の参照を共有するため、別の worktree のセッションがコミットしたものも見える
  - 作業ツリーを合わせるのは、同じセッションでまだコミットしていない feature doc を数えるためである
- `spec-writer` (feature doc を書く前): `git fetch` を実行できないため、dispatch で渡されたリポジトリの作業ツリーの `docs/superpowers/specs/` のファイル名を `Glob` で得て、最大の番号を求める
- 2 つの確認の食い違いは、番号を下げない側に倒す
  - 渡された開始番号が `spec-writer` の見た最大の番号以下なら、`spec-writer` は最大の番号の次から振り、完了報告で、渡された開始番号・使った番号・確かめた最大の番号を伝える
  - 渡された開始番号が `spec-writer` の見た最大の番号より大きければ、渡された番号をそのまま使い、下げない。 作業ツリーが `origin/main` より古いと `spec-writer` の見る最大の番号は小さくなるため、下げると使用済みの番号に戻りうる
- 複数の feature doc に分割する場合に `spec-writer` が開始番号から連番で振る定めは変えない。 開始番号が最大の番号より大きければ、続く連番もすべて未使用である

### f026〜f029 (合意要件 3)

- 採番の規則の節に、すでに重複している f026〜f029 は振り直さず、扱いは判断記録のとおりとする、という 1 文を置く。 規則を読んだ者が重複を見つけて振り直すことを防ぐ
- 既存の feature doc の番号とファイル名は変えない (範囲外)

### 変更範囲

- 変更するのは [workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) と [spec-writer.md](../../../.claude/agents/spec-writer.md) の 2 ファイルとする
- 次のファイルは変えない。 採番に触れる記述がないことを Grep で確かめた
  - [CLAUDE.md](../../../CLAUDE.md): `### 設計と実装の原則` は手順を規約文書へ委ねており、採番の規則を持つ必要がない
  - [spec-reviewer.md](../../../.claude/agents/spec-reviewer.md)、[design-depth.md](../../rules/design-depth.md)、`.claude/skills/create-github-issue/SKILL.md`
  - [workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md): `## 対象 Issue の決定` の feature doc を修正する経路は既存の feature doc を直すだけで、新しい feature-id を振らない
- [CLAUDE.md](../../../CLAUDE.md) の原則 6 により、本件は Issue、worktree、PR で反映する。 実装ステージの PR に含まれる実装計画 (`docs/superpowers/plans/` 配下) と判断記録 (`docs/thoughts/` 配下) は変更対象に数えない

### 残る競合

- 2 つのセッションが、どちらもまだコミットしていない時点で同時に確かめると、同じ番号を取りうる。 合意要件はこの窓を閉じる手段 (コミットの直前の 3 回目の確認など) を定めていないため、本件では扱わない

### 外部ライブラリ

- 本件は規約文書とエージェント定義の変更だけであり、外部クレートに言及しない。 要件レビューゲートの観点 6 の対象となる記述はない

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| 重複している f026〜f029 の片方の 4 件を新しい番号に振り直す | ファイル名・コード・テスト名・計画書・tech-spec を変える必要があり、マージ済みの Issue・PR・コミットメッセージの番号は直せず、かえって食い違いが増える ([2026-12-12-duplicate-feature-ids-f026-f029.md](../../thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md) の案 B) |
| `spec-writer` の見た最大の番号と渡された開始番号が食い違うとき、常に `spec-writer` の見た最大の番号の次を使う | 作業ツリーが `origin/main` より古いと番号が下がり、オーケストレーターが避けた使用済みの番号に戻りうる |

## feature doc

| feature-id | feature doc | 内容 |
| --- | --- | --- |
| f065 | [2026-12-12-f065-feature-id-numbering-rule.md](2026-12-12-f065-feature-id-numbering-rule.md) | workflow-1 に `### feature-id の採番` を加え、手順 3 と dispatch で渡す事項から指し、spec-writer.md に書く前の確認と完了報告の項目を加える |

変更は 2 ファイルの互いに関連する箇所 (同じ規則の正本と、それに従うエージェント定義) に限られ、片方だけをマージすると正本へのリンクが切れるか規則と手順が食い違うため、feature doc は 1 件とする。

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. 最大の番号の次から使う規則を加える | f065 | `### 採番の規則` | 対象 (規約の手順を変える) |
| 2. 最新の main で 2 回確かめ、使用済みなら `spec-writer` がずらして報告する | f065 | `### 最新の main で確かめる 2 回の確認` | 対象 |
| 3. f026〜f029 は振り直さない | f065 | `### f026〜f029` | 対象 (規約に 1 文を加える) |
| 範囲外 (既存の番号・ファイル名の変更、欠番を埋めること) | f065 (範囲外として記載) | `### f026〜f029`、`### 採番の規則`、`### 変更範囲` | 対象外 (範囲外)。 ただし f065 は確認用の検証項目を持つ |

## 登録 Issue
