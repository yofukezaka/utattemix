---
name: workflow-2-implementation-stage
description: 実装ステージ: 実装 (Issue Driven Development)
---

起点: GitHub Issue 番号を指定して実装を指示、または単に「実装せよ」と指示された場合に発動する。

組み込みの `/goal` コマンドで指定された場合は、対象 Issue が無くなるまで Issue をひとつずつ順に以下の実装処理を繰り返す。
`/goal` の評価器はツールを実行できず、会話に表出した内容のみで判定する。 そのため各ループの完了時に必ず証拠 (下記手順 10) を出力すること。

## 禁止事項

GitHub Issue なしの実装は禁止する。
`approved` ラベルのない Issue の実装は禁止する (単発の Issue 番号指定・ `/goal` による一括処理のどちらの経路でも同様) 。
Issue 起点で実装を始めた場合も、 Issue の目的から外れるコードは書かない。

## 対象 Issue の決定

- Issue 番号の指定があればその Issue 。 着手前に `gh issue view <番号> --json labels` で `approved` ラベルの付与を確認する。 未付与の場合は実装に進まず、次表に従う。 実行不能の場合を除き、設計ステージの仕様レビューゲートのみを実行する。 手順 1 以降には進まない

| 状況 | 修正対象 | 行き先 |
| --- | --- | --- |
| 実行不能 (対応する feature doc が存在しない、または design doc に `## 合意要件` がない) | — | 仕様レビューゲートを実行せず、ユーザーに報告する |
| `PASS` (Minor なし) | なし | `approved` を付与し、その旨をユーザーに報告して実装指示を待つ |
| `PASS` (Minor あり) | Issue 本文のみ | `gh issue edit` で Minor をすべて反映 → 付与・報告・実装指示待ち。 [workflow-1-design-stage.md](workflow-1-design-stage.md) の定めに従い仕様レビューゲートは再実行しない |
| `PASS` (Minor あり) | リポジトリ内ファイルに及ぶ | doc 修正専用の worktree と PR で Minor をすべて反映 → 付与・報告・実装指示待ち。 [workflow-1-design-stage.md](workflow-1-design-stage.md) の定めに従い仕様レビューゲートは再実行しない |
| `CHANGES_REQUESTED` | Issue 本文のみ | `gh issue edit` で修正し、仕様レビューゲートを再実行する |
| `CHANGES_REQUESTED` | feature doc や `docs/thoughts/` などリポジトリ内ファイル | doc 修正専用の worktree と PR で修正し、PR をマージしてから仕様レビューゲートを再実行する。 feature doc を修正した場合は Issue 本文も `gh issue edit` で合わせ、再実行時は [workflow-1-design-stage.md](workflow-1-design-stage.md) の定めに従い観点に要件レビューゲートの観点 2 と観点 3 を追加し、渡す比較対象は同ファイルの `### dispatch の方法` に従う |
| ラウンド上限まで `PASS` に至らない | — | 設計ステージのエスカレーション手順に従う |

- 「未完了すべて」の場合は `gh issue list --state open --label approved` を取得し、依存関係を考慮して依存元 → 古い順に処理

未付与経路の共通事項:

- 計画送りは Minor と同じ扱いとする ([workflow-1-design-stage.md](workflow-1-design-stage.md) の `### 判定の扱い`)。 計画送りは feature doc と Issue 本文の両方の `## 実装計画で決めること` に記録するため、計画送りがある `PASS` は表の「リポジトリ内ファイルに及ぶ」行に従う。 「`PASS` (Minor なし)」の行は、Minor も計画送りもない場合に限る
- doc 修正専用の worktree のブランチ名は `docs-issue-<番号>-spec-gate` とし、main には直接コミットしない。 マージと後始末は `## Issue ごとの手順` の手順 8〜9 を準用する (手順 1 以降に進むという意味ではない)。 PR 本文に `Closes #<番号>` は含めない。 対象 Issue は実装完了時に閉じる
- この経路で付与の対象となるのは指定された当該 Issue のみとし、設計ステージの一括付与の単位 (全 Issue の `PASS` 後にまとめて付与する) は適用しない
- doc 修正専用の worktree で feature doc を修正する場合、修正の執筆は [workflow-1-design-stage.md](workflow-1-design-stage.md) の `## spec-writer への委譲` に従い `spec-writer` に委譲する。 ただし、[CLAUDE.md](../../CLAUDE.md) の原則 3 の例外に当たる機械的な修正 (誤字・脱字の修正、リンク切れの修正、Markdown の書式の修正) は、オーケストレーターが worktree 内の feature doc を直接修正してよい。 直接修正した後の仕様レビューゲートの扱いは、`spec-writer` が同じ修正をした場合と同じとする。 `spec-writer` は `Bash` を持たず cd できないため、 dispatch / `SendMessage` には worktree 内の feature doc の絶対パスを渡す (main の作業ツリーのパスを渡すと main を直接編集してしまう) 。 worktree の作成・コミット・PR はオーケストレーターが行う。 `docs/thoughts/` の判断記録はオーケストレーターが書く

## サブエージェントの dispatch

実装ステージで使うサブエージェントは `.claude/agents/` の定義を `subagent_type` で指定する。

| `subagent_type` | model | effort | 使う場面 |
| --- | --- | --- | --- |
| `implementer` | `sonnet` | `high` | 手順 3 の実装タスク、最終ブランチレビュー後の修正 dispatch |
| `code-reviewer` | `opus` | `high` | 手順 3 の task reviewer / scoped re-review 、手順 5 の code-reviewer / 最終ブランチレビュー |
| `escalation-implementer` | `fable` | `high` | 手順 3 の修正ループ round 4-5 の fresh implementer |
| `spec-writer` | `opus` | `high` | `## 対象 Issue の決定` の未付与経路で、doc 修正専用の worktree の feature doc を修正するとき |
| `consultant` | `fable` | `high` | `## エスカレーション` の相談、手順 3 の `implementer` の行き詰まりと、手順 3・手順 5 の `code-reviewer` の判定不能の相談 ([consultant-usage.md](consultant-usage.md)) |
| `consultant-fallback` | `opus` | `xhigh` | `consultant` の dispatch が失敗したときの、同じ相談 |

この 6 つは dispatch 時に `model` も `effort` も渡さない。 model と effort はいずれも定義ファイルの frontmatter が持つ。
`Agent` ツールは dispatch 時に `effort` を指定できるが、model と effort の管理箇所を frontmatter の 1 つにするため、dispatch 時には渡さない。 dispatch 時に `model` や `effort` を渡すと frontmatter の値を上書きし、管理箇所が 2 つになって値が食い違う。

superpowers のスキルが `general-purpose` を dispatch するよう指示している箇所は、上表の `subagent_type` に読み替える。

## Issue ごとの手順(順序厳守・スキップ禁止)

1. worktree 作成: superpowers:using-git-worktrees を使用。 ブランチ名 `issue-<番号>-<slug>`。 着手前に main に未コミットが残っていないこと、設計ステージの docs を main に push 済みであること、テストのベースラインがグリーンであることを確認
   - worktree は EnterWorktree で作る。 EnterWorktree が作るブランチ名は `worktree-<name>` のため、作成直後に `git branch -m issue-<番号>-<slug>` で改名する
   - EnterWorktree は origin/main から分岐するため、設計ステージで main に直接コミットした docs は、push していないと worktree に含まれない。 push 済みであることは、worktree を作る前に `git fetch origin main` のあと `git log --oneline origin/main..main` の出力が空であることで確かめる
   - worktree セッションでは、git を含む複合コマンド (`&&` / `||` / `;` / `|` で複数のコマンドをつなぎ、そのいずれかが git であるもの)、`cd ... &&`、`git -C`、実行時に展開する変数を含むパス (`$HOME/...` など) を使わず、1 コマンドずつ実行する。 Bash ツールがこれらを含むコマンドを拒否することがあるためである。 拒否されたら 1 コマンドずつに分割して再実行する。 この定めは Bash ツールで実行するコマンドに適用する。 PowerShell ツールで実行するコマンドは対象外とする
2. 計画: superpowers:writing-plans で Issue と feature doc から実装計画を作成。 タスクリストを `gh issue edit` で Issue 本文の `## タスクリスト` に追加
   - 実装計画は `docs/superpowers/plans/YYYY-MM-DD-<feature-name>.md` に保存する。 `YYYY-MM-DD` は計画を作成した日付、`<feature-name>` は対象 feature を表す英小文字とハイフンの識別子とする (例: Issue #3 の計画は `docs/superpowers/plans/2026-09-21-title-screen.md`)
   - 実装計画は作成した直後にオーケストレーター自身がコミットし、ブランチの最初のコミットとする (`## コミットとプッシュの実施主体`)。 このコミットは手順 7 の PR の差分の一部としてマージする
   - 実装計画にコミットメッセージの例を書く場合、`Co-Authored-By` の行を literal で書かない。 帰属行は、コミットを実行するエージェント自身のセッションの指定に従って付ける
   - Issue 本文と feature doc の `## 実装計画で決めること` の全項目に、実装計画の中で答える。 設計で決める範囲と実装計画で決める範囲の境界は [design-depth.md](design-depth.md) に従う
   - 答える途中で (A)〜(D) に関わると分かった項目があれば、手順 3 に進まず設計ステージに差し戻す。 差し戻しは、次の順序で行う。 worktree のセッションの中からは EnterWorktree の `name` で新しい worktree を作れないため、実装用の worktree を削除してから、doc 修正専用の worktree を作る
     - Issue の `approved` を外す
     - 実装用の worktree を ExitWorktree で削除し、main のチェックアウトに戻る。 ユーザーに確認せず削除してよい条件は、この下の箇条に定める
     - main に戻ってから、`git branch -D <改名したブランチ>` で改名したローカルブランチを消す。 手順 7 までプッシュしないため、この時点でリモートにブランチはなく、リモートのブランチは削除しない
     - `## 対象 Issue の決定` の未付与経路のうち feature doc を修正する経路 (doc 修正専用の worktree、`spec-writer` による修正、PR のマージ、要件レビューゲートの観点 2・3 を加えた仕様レビューゲート) で修正する
       - `spec-writer` に渡すものは、[spec-writer.md](../../.claude/agents/spec-writer.md) の `## 入力` の差し戻しの修正の段落のとおりとし、本規約には書き写さない
   - 修正が合意要件そのものに及ぶ場合は、[workflow-1-design-stage.md](workflow-1-design-stage.md) の `## エスカレーション` の合意要件の再確認に従う
   - 差し戻しの修正を終えて `approved` が付き直した後は、ユーザーの実装指示を待たずに手順 1 からやり直す。 実装指示は差し戻しの前に受けているため、未付与経路の表の「実装指示待ち」は、差し戻した経路には適用しない
   - 差し戻しで実装用の worktree を削除するときは、次の 2 つを両方満たせば、ユーザーに確認せず、ExitWorktree の `action: "remove"` に `discard_changes: true` を付けて実行してよい。 どちらかを満たさなければユーザーに確認する。 この条件は差し戻しの削除だけに使い、手順 9 の削除条件とは別とする
     - ブランチのコミットが実装計画のコミットだけである。 worktree 内で `git log --name-only --format= origin/main..HEAD` を実行し、出力の空でない行がすべて `docs/superpowers/plans/` 配下のファイルだけを指していれば満たす。 `docs/superpowers/plans/` 配下以外のファイル (`docs/thoughts/` の判断記録など) を変更したコミットが 1 つでもあれば、実装計画と同じコミットで変更した場合も含めて満たさない。 ブランチのコミットが 0 件で出力が空の場合は満たす
     - worktree 内で実行した `git status --porcelain` の出力が空である
   - 実装計画のテストは、期待値を literal で書き本番コードの関数で計算しないこと、境界を持つ振る舞いは境界の両側の値で確かめることを満たす。 本番コードは、テストの対象であるクレートのコード (`#[cfg(test)]` のモジュールと `tests/` 配下を除く) を指す。 境界の定義は [design-depth.md](design-depth.md) を参照する
3. 実装: superpowers:subagent-driven-development に従い、各実装タスクをサブエージェントに委譲。 互いに独立なタスクは superpowers:dispatching-parallel-agents で並列実行してよい
   - 実装タスクの dispatch は `subagent_type: implementer` を使う。 最終ブランチレビュー後の修正 dispatch も同じ `implementer` を使う
   - `implementer` の dispatch プロンプトには、次の 2 つを書く。 最終ブランチレビュー後の修正 dispatch にも書く。 `escalation-implementer` の dispatch には書かない。 行き詰まりの定義と相談の上限は、プロンプトにも本規約にも書き写さず、[implementer.md](../../.claude/agents/implementer.md) と [consultant-usage.md](consultant-usage.md) の `## implementer の行き詰まり` を参照させる
     - 行き詰まったときは、`NEEDS_CONSULT` を報告の状態として使うこと。 `NEEDS_CONSULT` は、superpowers のテンプレートの 4 つの状態 (`DONE` / `DONE_WITH_CONCERNS` / `BLOCKED` / `NEEDS_CONTEXT`) と並ぶ 5 つ目の状態である
     - 報告ファイルを使う場合も、短い応答の先頭行を `NEEDS_CONSULT` の語だけにすること。 `Status:` の行の中には書かない。 続けて、`## implementer の行き詰まり` が定める 5 項目を短い応答に書くこと。 この定めは、テンプレートの短い応答の行数の指示より優先すること。 報告ファイルを使わない dispatch でも、報告の先頭行は `NEEDS_CONSULT` の語だけにすること
   - 修正ループ round 4-5 の fresh implementer は `subagent_type: escalation-implementer` を使う
   - subagent-driven-development の task reviewer と scoped re-review は `subagent_type: code-reviewer` を使う。 これらの dispatch は本手順の実行中に発生するため手順 5 ではなくここに従う。 ただし実装タスクが 1 件の場合は手順 5 の規定に従い、タスクレビューの dispatch に手順 5 の観点を含める
   - 手順 3 で `code-reviewer` を dispatch するプロンプト (実装タスクが 1 件のときの、手順 5 の観点を含めたタスクレビューを含む) には、判定を決められないときなどは、判定の代わりに [code-reviewer.md](../../.claude/agents/code-reviewer.md) が定める目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) を先頭行にした報告を返してよいことを書く。 この報告は、superpowers のテンプレートが応答の先頭で求める判定の書式に代わる。 目印の意味と続けて書く項目は、プロンプトに書き写さず、code-reviewer.md を参照させる
   - superpowers のスキルが `general-purpose` を dispatch するよう指示している箇所は、上記の `subagent_type` に読み替える
   - `implementer` から `NEEDS_CONSULT` の行き詰まりの報告を受けたときは、[consultant-usage.md](consultant-usage.md) の `## implementer の行き詰まり` に従い、consultant に相談して推奨案を `SendMessage` で同じ `implementer` に返す。 `NEEDS_CONSULT` は `BLOCKED` とは別の報告であり、`## エスカレーション` には直接入らない。 `escalation-implementer` には相談させない (同 doc の `## escalation-implementer`)
   - `code-reviewer` (task reviewer / scoped re-review) から目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) の報告を受けたときは、[consultant-usage.md](consultant-usage.md) の `## code-reviewer の判定不能` に従い、目印で扱いを分ける。 `NEEDS_CONSULT` は consultant に相談して推奨案を `SendMessage` で同じ `code-reviewer` に渡し、`UNDECIDABLE` は人間に質問し、`NEEDS_CONTEXT` は consultant に相談せず足りない情報を補う。 `NEEDS_CONSULT` の相談の後に `NEEDS_CONTEXT` を受けたときは、新しい `Agent` で起動し直さず、`SendMessage` で同じ `code-reviewer` に補う。 先頭行が目印でなく判定も返していない報告は、`SendMessage` で返し直させる。 目印の報告はレビューの完了ではなく、手順 3 の修正ループのラウンドを消費せず、`## エスカレーション` のレビューの失敗にも数えない。 一部の項目を確かめられなかったと書く判定は判定であり、目印の報告ではない
   - サブエージェントは superpowers:test-driven-development を厳守し、ユニットテストから書く。 RED と認める条件、スタブ、変異による確認と、完了報告に貼る出力は [implementer.md](../../.claude/agents/implementer.md) と [escalation-implementer.md](../../.claude/agents/escalation-implementer.md) の `## 守ること` と `## 完了報告` に従う
   - タスク完了ごとに `gh issue edit` で Issue のチェックボックスを処理済みにする
4. 完了検証: superpowers:verification-before-completion を実行。 下記の検査をローカルですべて通す。 コマンド出力結果が正常なことを確認せず完了と判断しない
   - 実行するのは次の 4 つ。 `.github/workflows/ci.yml` が CI で実行する検査と同じであり、ci.yml を正本とする。 ci.yml の検査を変えるときは、同じ PR で本項も更新する
     1. フォーマット: `cargo fmt --all -- --check`
     2. lint: `cargo clippy --workspace --all-targets -- -D warnings`
     3. テスト: `cargo test --workspace`
     4. ライセンス検査: `cargo deny check licenses`。 許可するライセンスは `deny.toml` が持つ ([tech-stack.md](../tech-stack.md) の `## ライセンス`)
   - `cargo test` はテストが 0 件でも exit 0 を返す。 出力の `test result:` の行で、実行件数が 1 件以上であり `FAILED` が無いことを確認する
   - 本手順の 4 つはオーケストレーター自身が実行し、その出力を確認する。 実装者の完了報告を本手順の証拠として扱わない。 実装者が同じ検査を実行して報告していても、オーケストレーターは改めて実行する
5. コードレビュー: superpowers:requesting-code-review を実行。 コード品質に加え、feature doc および design doc の `## 合意要件` と Issue まで遡って意図どおりの実装になっているか確認する。 superpowers:subagent-driven-development がブランチ全体の最終レビューを実施済みの場合はそれを本手順のレビューと見なし、二重にレビューを実行しない。 ただしこの整合確認が最終レビューに含まれていなかった場合はその観点のみ追加でレビューする
   - コードレビューの観点に、テストの期待値が literal であることと、境界を持つ振る舞いを境界の両側の値で確かめていることを加える。 実装タスクが 1 件の場合のタスクレビューは、次項の定めにより本手順の観点を含むため、この 2 点も含める
   - 実装計画の実装タスク (ファイルを変更する `### Task N`。検証のみのタスクは数えない) が 1 件だけの場合、そのタスクレビューと最終ブランチレビューは同じ diff を対象とするため 1 回にまとめる。 タスクレビューの dispatch に本手順の観点 (feature doc / design doc の `## 合意要件` / Issue との整合) を含め、最終ブランチレビューは実行しない。 このタスクレビューを本手順のレビューと見なし、requesting-code-review の `code-reviewer` も別途 dispatch しない。 これは superpowers:subagent-driven-development の定めを意図的に上書きするものである
   - requesting-code-review の code-reviewer と、subagent-driven-development の最終ブランチレビューは `subagent_type: code-reviewer` を使う
   - 手順 5 で `code-reviewer` を dispatch するプロンプト (requesting-code-review の code-reviewer と最終ブランチレビュー。 実装タスクが 1 件のときのまとめたタスクレビューを含む) にも、手順 3 と同じく、判定の代わりに [code-reviewer.md](../../.claude/agents/code-reviewer.md) が定める目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) を先頭行にした報告を返してよいことを書く。 この報告は、superpowers のテンプレートが応答の先頭で求める判定の書式に代わる。 目印の意味と続けて書く項目は書き写さず、code-reviewer.md を参照させる
   - superpowers のスキルが `general-purpose` を dispatch するよう指示している箇所は `code-reviewer` に読み替える
   - `code-reviewer` から目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) の報告を受けたときは、[consultant-usage.md](consultant-usage.md) の `## code-reviewer の判定不能` に従い、目印で扱いを分ける。 `NEEDS_CONSULT` は consultant に相談して推奨案を `SendMessage` で同じ `code-reviewer` に渡し、`UNDECIDABLE` は人間に質問し、`NEEDS_CONTEXT` は consultant に相談せず足りない情報を補う。 `NEEDS_CONSULT` の相談の後に `NEEDS_CONTEXT` を受けたときは、新しい `Agent` で起動し直さず、`SendMessage` で同じ `code-reviewer` に補う。 先頭行が目印でなく判定も返していない報告は、`SendMessage` で返し直させる。 目印の報告はレビューの完了ではなく、手順 3 の修正ループのラウンドを消費せず、`## エスカレーション` のレビューの失敗にも数えない。 一部の項目を確かめられなかったと書く判定は判定であり、目印の報告ではない
6. レビュー対応: superpowers:receiving-code-review で指摘を評価。 Critical / Important が残っていれば手順 3 に戻る
7. PR 作成: `## コミットとプッシュの実施主体` に従ってすべての変更がコミット済みであることを `git status --porcelain` で確認し、プッシュして `gh pr create` する。本文に `Closes #<番号>` を含める
8. マージ: `gh pr checks --watch` で CI 通過を確認 → PR の diff を最終検証 → 問題なければ `gh pr merge <PR 番号> --squash` を `--delete-branch` なしで実行 → `gh pr view <PR 番号> --json state` で `MERGED` を確認 → リモートの head ブランチを `gh api -X DELETE repos/<owner>/<repo>/git/refs/heads/<branch>` で削除
   - `.github/workflows/ci.yml` を導入するまでは、どの PR にも CI が付かず `gh pr checks` は「no checks reported」を返す。 その間は CI 通過の確認を省略し、手順 4 のローカルの検査の結果で代える。 ci.yml を導入した後も、PR の変更がすべて `.github/workflows/ci.yml` の `pull_request` の `paths-ignore` のいずれかのパターンに当たる場合は、ワークフローが起動しないため CI が 1 つも付かず、`gh pr checks` は「no checks reported」を返す。 パターンの正本は ci.yml であり、本規約には書き写さない (現在の ci.yml では `docs/**` などを指定している)。 規定がないと CI の障害と区別できないため、`gh pr checks` が「no checks reported」を返し、かつ PR の変更ファイル (`gh pr diff <PR 番号> --name-only`) がすべて ci.yml の `pull_request` の `paths-ignore` のいずれかのパターンに当たることを確認したうえで、`gh pr checks --watch` による CI 通過の確認だけを省略する。 1 つでも当たらないファイルがあれば省略しない。 PR の diff の最終検証とマージは通常どおり行う。 これは `## 対象 Issue の決定` の doc 修正専用の worktree (手順 8〜9 を準用) にも適用される
   - worktree セッションで `gh pr merge` に `--delete-branch` を付けると `failed to run git: fatal: 'main' is already used by worktree at '<main checkout>'` で失敗するが、サーバー側のマージは成功している。 このエラーをマージの失敗と誤判定しないよう `--delete-branch` は付けず、マージの結果は `gh pr view` で確かめる。 マージが失敗したまま head ブランチを消すと PR が閉じるため、ブランチの削除は `MERGED` を確かめてから行う。 `<branch>` は PR の head ブランチの名前である
9. クリーンアップ: worktree を ExitWorktree で削除し、main を最新化する
   - worktree 内でバックグラウンドのコマンド (`gh run watch` など) が動いている間は、worktree を削除しない。 完了前に削除すると、コマンドの本体が成功していても exit 1 で終わる
   - ExitWorktree の `action: "remove"` は、EnterWorktree の時点から追加したコミットがある worktree では、squash マージ済みでもユーザーへの確認を求めて止まる。 PR が `MERGED` であること、ブランチで変更したファイルに限って HEAD と `origin/main` の差分が空であること、worktree 内で実行した `git status --porcelain` の出力が空であることの 3 つを満たせば、`discard_changes: true` を付けてユーザーへの確認なしで実行してよい。 1 つでも満たさなければユーザーに確認する。 差分の比べ方は次のとおり。 `git fetch origin main` のあと、worktree 内で `git -c core.quotePath=false diff --name-only --no-renames origin/main...HEAD` を実行して、ブランチで変更したファイル (分岐点から HEAD までに変えたファイル) の一覧を得る。 `--no-renames` は、`git diff` が既定でリネームを検出してリネーム元のパスを出さないことを避けるために付ける。 `core.quotePath=false` は、非 ASCII のパスが引用符付きでエスケープされて pathspec と一致しないことを避けるために付ける。 `gh pr view --json files` では代えない。 一覧のファイルをパスに並べて `git diff --name-only HEAD origin/main -- <ファイル> ...` を実行し、出力が空であれば満たす。 ブランチで変更していないファイルが HEAD と `origin/main` で異なっていても、条件を妨げない。 ブランチで変更したファイルに差分が残る場合 (別セッションが同じファイルを後から変えた場合など) は、ユーザーに確認する。 一覧が空の場合は、パスを指定しない `git diff` が全ファイルを比べてしまうため、比べずにユーザーに確認する。 `discard_changes: true` はコミットしていない変更も捨てるが、`git diff` はコミット済みの内容しか比べないため、`git status --porcelain` でコミットしていない変更が無いことを確かめる
   - ExitWorktree で削除するとセッションは main のチェックアウトに戻るが、改名したローカルブランチは残るため、main に戻ってから `git branch -D <改名したブランチ>` で消す。 そのあと `git pull` で main を最新化する
10. `gh issue list --state open --label approved` を実行し、残 Issue 一覧をそのまま出力する (`/goal` 評価器の判定材料) 。残っていれば次の Issue へ。無ければ全体サマリ (処理した Issue / PR / 残課題) を報告して終了

## コミットとプッシュの実施主体

コミットとプッシュの実施主体を対象物ごとに次のとおり定める。 本節がこの分担の正本である。 feature doc は分担を独自に定義せず本節を参照する。

| 対象物 | 実施主体 | 実施時点 |
| --- | --- | --- |
| 実装計画 (`docs/superpowers/plans/` 配下) の作成と訂正 | オーケストレーター | 手順 2 で作成した直後。 ブランチの最初のコミットとする |
| 実装タスクによるファイルの変更 | 実装者 (`implementer` / `escalation-implementer`) | 手順 3 の各実装タスクの完了時 |
| レビュー指摘の修正 | 修正を行った実装者 | 手順 6 のレビュー対応で指示した修正の完了時 (修正の実施が手順 3 に戻る場合を含む) |
| `docs/thoughts/` の判断記録 | オーケストレーター (執筆とコミットの両方) | 判断を記録した時点 |
| プッシュと `gh pr create` | オーケストレーター | 手順 7 |
| doc 修正専用の worktree でのコミット | オーケストレーター | `## 対象 Issue の決定` の未付与経路 |

- 実装計画をオーケストレーターがコミットするのは、手順 3 のタスクレビューが対象とする diff に実装計画が混ざらないようにするためである。 実装計画は手順 2 でオーケストレーター自身が superpowers:writing-plans に従って作成する。 [CLAUDE.md](../../CLAUDE.md) の原則 3 が禁じるのは仕様書 (design doc / feature doc) とコードを直接書くことであり、実装計画の作成とコミットはこれに当たらない
- 実装ステージ中に書く `docs/thoughts/` の判断記録は、main へ直接コミットせず worktree のコミットに含めて PR を通す。 [CLAUDE.md](../../CLAUDE.md) の原則 2 が main への直接コミットを許すのは、設計ステージで作成する design doc / feature doc と `docs/thoughts/` の判断記録に限られるためである。 `## 対象 Issue の決定` の未付与経路には「`docs/thoughts/` の判断記録はオーケストレーターが書く」とあり、本節の表はそれを通常の経路にも広げ、コミットの主体も併せて定める
- doc 修正専用の worktree でのコミットだけが「書いた者がコミットする」から外れる。 feature doc の執筆は `spec-writer` に委譲するが、`spec-writer` は `Bash` を持たず `git` を実行できないため、コミットはオーケストレーターが行う (`## 対象 Issue の決定` の未付与経路の共通事項)
- 実装者はコミットするが、プッシュはしない。 リモートへの反映は手順 7 でオーケストレーターがまとめて行う
- 実装者が自分の変更をコミットしないまま完了を報告した場合、オーケストレーターは手順 7 に進まず実装者へ差し戻す。 オーケストレーターが代わりにコミットしない
- 受け入れ条件が `git diff origin/main...HEAD` を使う場合、その条件の評価時点は対象物のコミットの後である。 `git diff <rev>...<rev>` はコミット間の比較であり、作業ツリーの未コミット変更を含まない

## エスカレーション

以下の場合はまず consultant に相談し、それでも解決しない場合は人間に質問する。 相談は判断点ごとに 1 回とする。 consultant の扱い (dispatch で渡すもの、consultant の dispatch が失敗したときの consultant-fallback、相談の数え方) は [consultant-usage.md](consultant-usage.md) を正本とする。
自律実行を中断してよいのは、次の 4 項目と、サブエージェントの dispatch が [subagent-dispatch.md](subagent-dispatch.md) の再試行を含めて失敗してエスカレーションに入る場合と、consultant-usage.md の `## 人間への質問` の場合である。 本規約が個別にユーザーへの確認や報告を定める箇所 (worktree の削除、実行不能の報告など) は、この文の対象外とし、それぞれの定めに従う。

- 要件が design doc / Issue から判断できない、または矛盾している
- 破壊的操作 (データ削除、外部サービスへの不可逆な変更、依存の大規模更新など) が必要
- CI またはレビューの失敗が同一原因で 3 回連続して解消できない
- superpowers のスキル (subagent-driven-development のレビュー指摘と plan の矛盾、サーキットブレーカー発動時の BLOCKED 報告など) が人間への確認を要求した場合。 この場合も直接人間に質問せず、まず consultant に相談する

consultant と consultant-fallback の dispatch がどちらも失敗したら、相談を飛ばして人間に質問する。 同じ判断点で相談した後に、同じ判断点でもう一度相談はしない。 `implementer` の行き詰まりや `code-reviewer` の判定不能で consultant に相談して解決しなかった同じ問題がエスカレーションに至ったときは、consultant に再び相談せず、相談の結果を添えて人間に質問する。

サブエージェントの dispatch (`Agent` / `SendMessage`) の呼び出し自体が失敗した場合の扱いは [subagent-dispatch.md](subagent-dispatch.md) を正本とする。 同 doc の定める再試行も失敗したときは、上記の 4 項目と同じく本節のエスカレーションに入る。 consultant と consultant-fallback の dispatch の失敗は、同 doc の再試行の対象外であり、consultant-usage.md の `## dispatch の失敗` に従う。

エスカレーション時は「状況 / 試したこと / 選択肢と推奨案」と「consultant への相談の有無と結果」を添えること。 相談したときは、推奨案の要旨と、それでも解決しなかった理由を書く。 相談しなかったときは、理由 (consultant と consultant-fallback の dispatch がどちらも失敗した、または同じ問題を `implementer` / `code-reviewer` の相談で相談済みである) を書く。 consultant-usage.md の `## 人間への質問` に従って人間に質問する場合も、同じ書式で報告する。
