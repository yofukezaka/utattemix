# コミットの種別・原則 3・code-reviewer の目印を整理し、サブエージェントのモデル構成を変える (design doc)

- 日付: 2026-12-22
- 対象: `CLAUDE.md`、規約文書 (`docs/rules/`)、エージェント定義 (`.claude/agents/`)
- Phase: 2 (アプリのコードと Phase の機能に手を付けない。 `CLAUDE.md` の `現在の Phase：2` は変えない)
- 関連文書: [2026-12-20-advisor-replacement-design.md](2026-12-20-advisor-replacement-design.md) と [f100 の feature doc](2026-12-20-f100-consultant-agent.md) (consultant と consultant-fallback を導入した設計)、[2026-12-20-reviewer-marker-precedence-design.md](2026-12-20-reviewer-marker-precedence-design.md) と [f103 の feature doc](2026-12-20-f103-reviewer-marker-precedence.md) (`code-reviewer` の目印の定めを直した設計)、[consultant-usage.md](../../rules/consultant-usage.md)、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md)、[workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md)、[design-depth.md](../../rules/design-depth.md)
- 行番号の基準: main (9a17253)

## 背景

- コミットの種別と Issue の type が一致していない。 `CLAUDE.md` の `## 開発コマンドと規約` はコミットの種別を `feat`、`fix`、`docs`、`refactor`、`test`、`ci`、`chore` の 7 種とする (38 行)。 一方、`create-github-issue` スキル (`.claude/skills/create-github-issue/SKILL.md`) の `### タイプ一覧` は Issue のタイトルの type を 10 種 (7 種に `style`、`perf`、`build` を加えたもの) とする。 `style`・`perf`・`build` の Issue を実装したコミットに付ける種別がない
- `CLAUDE.md` の `### 設計と実装の原則` の原則 3 (94 行) は、オーケストレーターが design doc / feature doc を直接修正してよい例外を、使える経路、対象、機械的な修正の 3 種、対象外、直接修正した後のレビューの扱いまで 1 項目の中に書いている。 例外の条件は workflow-1 の `## spec-writer への委譲` (50 行) と workflow-2 の `## 対象 Issue の決定` の未付与経路の共通事項 (38 行) にも書かれており、原則が読みにくい
- 相談役は consultant (`fable` / `high`) と、consultant の dispatch が失敗したときだけ使う consultant-fallback (`opus` / `xhigh`) の 2 段構成である (f100)。 ユーザーは、Opus 5.6 のほうが Fable より新しくコストパフォーマンスに優れると判断し、consultant を `opus` / `xhigh` に変え、consultant-fallback をなくすことを選んだ。 あわせて、`spec-writer`・`spec-reviewer`・`escalation-implementer` の model / effort を変えることを選んだ
- `code-reviewer` が情報を補った後もなお情報が足りない場合の扱いは、f103 で定めないまま残した (consultant-usage.md の `## code-reviewer の判定不能` の 92 行と code-reviewer.md の `## 守ること` の 22 行の「補った後もなお情報が足りない場合の扱いは、ここでは定めない」)。 本件でこれを定める

## 合意要件

1. `CLAUDE.md` のコミットの種別に `style`、`perf`、`build` を足して 10 種類にし、`create-github-issue` スキルの Issue の type と一致させる
2. `CLAUDE.md` の `## 設計と実装の原則` の原則 3 を整理する。 「オーケストレーターは仕様書とコードを直接書かず、サブエージェントに委譲する」原則は保つ。 例外は「design doc / feature doc の意味・挙動を変えない機械的な修正 (誤字・脱字の修正、リンク切れの修正、Markdown の書式の修正) に限る」と 1 文で書き、例外が使える経路などの細かい条件は `docs/rules/workflow-1-design-stage.md` の `## spec-writer への委譲` (同じ内容が既に書かれている) に任せる
3. `consultant` の model / effort を `opus` / `xhigh` に変え、`consultant-fallback` (`.claude/agents/consultant-fallback.md`) を削除する。 consultant の dispatch が失敗したとき (推奨案を含まずに返った場合を含む) は再試行せず、現行の「consultant と consultant-fallback の dispatch がどちらも失敗した」ときと同じ扱いにする (人間に質問する。 執筆方針の相談だけは方針なしで進める)。 規約文書 (`docs/rules/`) とエージェント定義 (`.claude/agents/`)、`CLAUDE.md` にある consultant-fallback への参照をすべて合わせる。 `docs/thoughts/` と既存の design doc / feature doc の過去の記録は書き換えない
4. サブエージェントの model / effort を次のとおり変える: `spec-writer` は `opus` / `medium`、`spec-reviewer` は `opus` / `high`、`escalation-implementer` は `opus` / `xhigh`。 値を書いている 3 箇所 (各エージェント定義の frontmatter、`CLAUDE.md` の `## サブエージェントのモデル指定`、`docs/rules/workflow-2-implementation-stage.md` の表) を合わせる。 `CLAUDE.md` の Fable に関する記載 (124 行目の「spec-reviewer と code-reviewer を opus にしているのは、…Fable が使えなくなるためである。」と 126 行目の「consultant は fable にしている。 …consultant-fallback を dispatch する。」) は行ごと削除する
5. 「補った後もなお情報が足りない場合の扱いは、ここでは定めない」という同じ文を、次の 2 か所で同じ意味の「補った後もなお情報が足りないときは、相談の前後を問わず `NEEDS_CONTEXT` を返す」趣旨の定めに変える (`NEEDS_CONTEXT` は相談の回数に数えない)。 2 ファイルは同じ意味にする
   - `.claude/agents/code-reviewer.md` の `## 守ること` (22 行)
   - 正本の `docs/rules/consultant-usage.md` の `## code-reviewer の判定不能` (92 行)。 正本で変えるのはこの 1 文だけとする
   - `NEEDS_CONTEXT` を返す回数の上限は今回も定めず、範囲外として design doc に記録する (オーケストレーターが都度情報を補うため)
6. `create-github-issue` スキルのラベル一覧 (`accessibility` を含む) は変えない

## 設計

変更する箇所の一覧は feature doc ([f106](2026-12-22-f106-small-rule-fixes.md)、[f107](2026-12-22-f107-subagent-model-config.md)) に書く。 本節は合意要件ごとの方針を書く。

- 規約文書・エージェント定義の変更なので、Issue・worktree・PR を通して直す (`CLAUDE.md` の原則 6)
- model と effort は、引き続き各エージェント定義の frontmatter だけで管理し、dispatch 時に渡さない。 `CLAUDE.md` と workflow-2 の表と consultant-usage.md の値は、frontmatter の値を書き写したものとして合わせる

### コミットの種別 (合意要件 1)

- `CLAUDE.md` の `## 開発コマンドと規約` の種別の箇条 (38 行) に `style`、`perf`、`build` を足し、10 種にする。 10 種の集合は SKILL.md の `### タイプ一覧` の表の type の集合と一致させる。 SKILL.md は一致の相手であり、変えない
- 足すのは 3 語だけとする。 種別の意味の説明や、Issue の type との対応表を `CLAUDE.md` に足さない。 `<種別>: <要約>` の形と、要約を日本語で書くことは変えない

### 原則 3 の整理 (合意要件 2)

- 整理の後の原則 3 は、次の 3 つだけで成り立つ。 原則の番号 3 は変えない
  - (a) 原則の文: オーケストレーターは仕様書とコードを直接書かず、design doc / feature doc の執筆とレビュー、コードの実装とレビューをサブエージェントに委譲する
  - (b) 例外の 1 文: 例外は、design doc / feature doc の意味・挙動を変えない機械的な修正 (誤字・脱字の修正、リンク切れの修正、Markdown の書式の修正) に限る。 3 種の列挙は残す。 workflow-1 の 50・77 行と workflow-2 の 38 行が「原則 3 の機械的な修正」として参照するためである
  - (c) 例外が使える経路などの条件を、workflow-1 の `## spec-writer への委譲` に任せる参照
- 役割を分ける。 機械的な修正の定義 (対象の文書、意味・挙動を変えないこと、3 種) は `CLAUDE.md` が持ち、例外を使える経路 (設計ステージと、workflow-2 の未付与経路)、design doc の `## 合意要件` 節の対象外、直接修正した後のレビューの扱いは workflow-1 の `## spec-writer への委譲` (50 行) が持つ。 定義を互いに相手に任せる循環にしない
- 今の原則 3 の例外は次の 5 つの要素からなる。 整理の後も 5 つがすべて読み取れるようにする。 読み取れる定めは変えない (手順とレビューの判定結果を変えない)
  1. 使える経路: 設計ステージと、workflow-2 の `## 対象 Issue の決定` の未付与経路に限る。 workflow-1 の `## spec-writer への委譲` は設計ステージの規約であり、50 行の最後の文が未付与経路にも適用すると定める。 (c) の参照から読む
  2. 対象: design doc / feature doc の、意味・挙動を変えない機械的な修正。 (b) から読む
  3. 機械的な修正の 3 種。 (b) から読む
  4. 対象外: コード、規約文書 (`docs/rules/`)、`.claude/` は、例外を design doc / feature doc に限る (b) から読む。 design doc の `## 合意要件` 節は workflow-1 の 50 行から読む
  5. 直接修正した後のレビューの扱い: `spec-writer` が同じ修正をした場合と同じ。 workflow-1 の 50 行 (と workflow-2 の 38 行) から読む
- workflow-1 の 50 行が許す、手順 8 の `## 登録 Issue` 節への Issue 番号の追記は、原則 3 の例外とは別の許可である。 整理の後の原則 3 は、この追記を禁じると読めないようにする
- 合意要件 2 では workflow-1 と workflow-2 を変えない。 原則 3 を番号で参照する箇所 (workflow-1 の 50・77・129 行、workflow-2 の 38・133 行) は、整理の後の原則 3 にも参照先の中身 (委譲の原則、機械的な修正の 3 種、例外) があるため、そのまま成り立つ

### code-reviewer の、補った後もなお情報が足りないときの目印 (合意要件 5)

- consultant-usage.md の `## code-reviewer の判定不能` (92 行) と code-reviewer.md の `## 守ること` (22 行) の「補った後もなお情報が足りない場合の扱いは、ここでは定めない」の 1 文を、「補った後もなお情報が足りないときは、相談の前後を問わず `NEEDS_CONTEXT` を返す」趣旨の定めに置き換える。 どちらのファイルでも、変えるのはこの 1 文だけとする
- 置き換えた後の 2 ファイルから、次が読み取れる
  - 情報を補った後もなお情報が足りなければ、相談の結果を受け取る前でも後でも `NEEDS_CONTEXT` を返す。 相談の結果を受け取った後に `UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たるときは `NEEDS_CONTEXT` を返す
  - 情報を補って足りない情報がなくなり、なお決められなければ、従来どおり、相談の結果を受け取る前は `NEEDS_CONSULT`、受け取った後は `UNDECIDABLE` を返す
  - 情報を補って決められたら、相談の前後を問わず、目印を付けずに判定を返す
- `NEEDS_CONTEXT` は相談の回数に数えない。 これは consultant-usage.md の `NEEDS_CONTEXT` の扱い (97 行) に既にある定めであり、置き換える文はこれと矛盾させない
- `NEEDS_CONTEXT` を返す回数の上限は定めない (`## 範囲外`)。 置き換える文は、上限を定める文言にも、「何度でも返してよい」と上限のないことを積極的に定める文言にもしない
- 2 ファイルは同じ意味にする。 code-reviewer.md の「本ファイルは独自の判定を持たない」(15 行) を保つ
- 合意要件 5 では、オーケストレーターの扱い (consultant-usage.md の 95〜97 行) と、workflow-2 の手順 3・手順 5 を変えない (95 行の consultant-fallback にかかわる文は、合意要件 3 で f107 が変える)

### consultant の一本化と失敗時の扱い (合意要件 3)

- consultant の frontmatter を `model: opus`、`effort: xhigh` に変え、`.claude/agents/consultant-fallback.md` を削除する。 consultant の役割・ツール・出力形式 (本文) は変えない
- consultant の dispatch が失敗したとき (`Agent` / `SendMessage` の呼び出しが失敗した場合と、呼び出しは返ったが推奨案を含まない場合 (使用量の上限のメッセージ、`NO_RECOMMENDATION` など)) は、再試行しない (再試行 0 回)。 1 回目の失敗で、場面ごとに今の「consultant と consultant-fallback の dispatch がどちらも失敗した」ときと同じ扱いにする
  - 執筆方針の相談: 方針なしで `spec-writer` に依頼し、そのことをユーザーに伝える。 ユーザーの返答を待たずに設計ステージを続ける。 `## 人間への質問` に当たらず、`## エスカレーションの報告` の書式を使わない
  - 設計ステージの 2 回目の終了時点の相談: 3 回目のレビューをせず、人間に質問する
  - 実装ステージのエスカレーションの相談: 相談を飛ばして人間に質問する
  - `implementer` の `NEEDS_CONSULT`: 人間に質問する
  - `code-reviewer` の `NEEDS_CONSULT`: 人間に質問する
- 次の定めは保つ: 執筆方針の相談では執筆方針を推奨案と読み替える。 `REQUIREMENT_ISSUES` は失敗ではない。 失敗した dispatch は相談の回数に数えない。 consultant の dispatch の失敗は subagent-dispatch.md の再試行の対象外である。 失敗を理由にエスカレーションの相談の手順に戻らない (相談の失敗から相談に戻る循環を作らない)
- 規約文書、エージェント定義、`CLAUDE.md` の consultant-fallback への参照を、すべて consultant だけの形に合わせる。 文字列 `consultant-fallback` を含まなくても 2 段構成を前提にした言い回し (「2 つである」、「合わせて数える」、「両方の dispatch が失敗したときと同じく」、「どちらも失敗」、workflow-2 の表の行の数「この 6 つ」) も合わせる
- 節の名前 (`## dispatch の失敗`、`## 人間への質問`、`## 執筆方針の相談`、`## 相談の数え方` など) は変えない。 ほかの文書が節の名前で参照しているためである
- エスカレーションの報告の「相談しなかった理由」の 3 か所 (consultant-usage.md 112 行、workflow-1 148 行、workflow-2 154 行) は、consultant の dispatch が失敗したことを理由とする同じ意味に合わせる

### サブエージェントの model / effort (合意要件 4)

| エージェント | 変更後の model / effort | 値を書いている箇所 |
| --- | --- | --- |
| `spec-writer` | `opus` / `medium` | frontmatter、`CLAUDE.md` の `## サブエージェントのモデル指定`、workflow-2 の `## サブエージェントの dispatch` の表 |
| `spec-reviewer` | `opus` / `high` | frontmatter、`CLAUDE.md` の `## サブエージェントのモデル指定` (workflow-2 の表には行がなく、足さない) |
| `escalation-implementer` | `opus` / `xhigh` | frontmatter、`CLAUDE.md` の `## サブエージェントのモデル指定`、workflow-2 の表 |
| `consultant` (合意要件 3) | `opus` / `xhigh` | frontmatter、`CLAUDE.md` の `## サブエージェントのモデル指定`、workflow-2 の表、consultant-usage.md の `## 目的と対象` |

- `implementer` (`sonnet` / `high`) と `code-reviewer` (`opus` / `high`) の値は変えない
- `CLAUDE.md` の 124 行と 126 行は、書き換えずに行ごと削る。 代わりの理由の文を足さない。 126 行の削除は、合意要件 3 の consultant-fallback への参照の解消にも当たる。 削除の後は、`CLAUDE.md`・`docs/rules/`・`.claude/agents/` に fable の記載が残らない
- `escalation-implementer` の description と本文の「上位モデル」は変えない。 `opus` は `implementer` の `sonnet` より上位のモデルであるため、変えた後も成り立つ

### 先行設計との関係

- 本件は先行設計の次の記述を改める。 先行設計の design doc / feature doc は書き換えない (f103 の design doc の `### f101 との関係` が既存の doc を書き換えなかった先例に倣う)
  - 合意要件 5: f103 の design doc の `## 範囲外` (61〜63 行) が定めないまま残した 2 つのうち、「相談の結果を受け取った後に、`UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たるときの優先」を `NEEDS_CONTEXT` に定める。 f103 の V1・V4 の「定めないまま残す」も、この点について改める。 もう 1 つの「`NEEDS_CONTEXT` の回数の上限」は、引き続き定めない
  - 合意要件 3: 2026-12-20-advisor-replacement-design.md の合意要件 1・3 と `### 予備の定義と dispatch の失敗 (合意要件 1・3)`、f100 の consultant と consultant-fallback の 2 段構成をやめる。 同 doc の `## 検討した代替案` で却下した「consultant を opus / xhigh に固定する」案を、ユーザーの選択により採る
  - 合意要件 4: 2026-12-20-advisor-replacement-design.md の `### spec-writer と spec-reviewer の effort (合意要件 15・16)` が上げた `spec-writer` の effort (high) と `spec-reviewer` の effort (xhigh) を、それぞれ medium と high に変える

## 範囲外

- 合意要件 6: `create-github-issue` スキルのラベル一覧 (`accessibility` を含む) は変えない。 SKILL.md は、本件のどの feature でも変えない
- `NEEDS_CONTEXT` を返す回数の上限 (合意要件 5)。 オーケストレーターが都度情報を補うため、際限なく繰り返すおそれは小さい
- consultant の dispatch が失敗したときの再試行 (合意要件 3)。 再試行の規則を足さない
- `docs/thoughts/` と既存の design doc / feature doc (`docs/superpowers/specs/`。 f100・f103 とその design doc を含む)、既存の実装計画 (`docs/superpowers/plans/`) の書き換え。 過去の記録にある consultant-fallback と fable への言及もそのまま残す
- 合意要件が挙げていないファイルの変更: `.claude/agents/implementer.md`、`docs/rules/design-depth.md`、`.claude/skills/create-github-issue/SKILL.md`
- アプリのコード、CI の設定

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| consultant の失敗時に 1 回再試行してから人間に質問する (B) | 使用量の上限による失敗は再試行でも同じ理由で失敗しやすく、規約の追加も要る |
| `CLAUDE.md` の Fable の記載を「Opus 5.6 のほうが新しくコスト性能に優れるため Fable を使わない」と書き換える | ユーザーが行ごとの削除を選んだ |
| Issue の type とコミットの種別の不一致を、スキル側に対応表を書いて解く (b) | ユーザーが `CLAUDE.md` に種別を足す案 (a) を選んだ |
| consultant と consultant-fallback を残し、dispatch 時に model を渡して 1 つにまとめる | 規約の「model と effort は frontmatter だけで管理する」に反する (ユーザーは fallback の削除を選んだ) |
| 合意要件 5 で code-reviewer.md だけを変える | 正本 consultant-usage.md と食い違い、code-reviewer.md の「独自の判定を持たない」に反する |
| `NEEDS_CONTEXT` の回数に上限を設ける | オーケストレーターが都度情報を補うため際限ない繰り返しの心配は小さく、先行設計 (2026-12-20-reviewer-marker-precedence-design.md) と同じく範囲外とした |
| 原則 3 の例外を `CLAUDE.md` に全文残す | 例外の詳細が workflow-1 に重複しており、原則が読みにくいため整理を選んだ |

## feature doc

合意要件 1・2・5 は、互いに依存しない、規約とエージェント定義の小さな定めの整理 3 点である。 合意要件 3・4 は、同じ箇所 (`CLAUDE.md` の `## サブエージェントのモデル指定`、workflow-2 の表、各エージェント定義の frontmatter) を書き換えるので分けない (`CLAUDE.md` の 126 行の削除は合意要件 3 と 4 の両方に当たる)。 そのため 2 つの feature に分ける。

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f106 | [2026-12-22-f106-small-rule-fixes.md](2026-12-22-f106-small-rule-fixes.md) | コミットの種別を 10 種にし、原則 3 を整理し、`code-reviewer` が補った後もなお情報が足りないときに `NEEDS_CONTEXT` を返すと定める | なし |
| f107 | [2026-12-22-f107-subagent-model-config.md](2026-12-22-f107-subagent-model-config.md) | consultant を `opus` / `xhigh` にして consultant-fallback を削除し、失敗時の扱いと参照を合わせる。 `spec-writer`・`spec-reviewer`・`escalation-implementer` の model / effort を変え、`CLAUDE.md` の Fable の記載を削る | なし |

- 2 つの feature は互いの変更を前提としない。 マージ順は問わない
- 2 つの feature が同じファイルを変える箇所は次のとおりで、変える行は別である
  - `CLAUDE.md`: f106 は 38 行と 94 行、f107 は 109〜126 行と 136 行
  - `docs/rules/consultant-usage.md`: f106 は `## code-reviewer の判定不能` の 92 行の 1 文だけ、f107 は 95 行を含む広い範囲 (consultant-fallback への参照)
- consultant-usage.md の 92 行と 95 行が近く、先にマージした側の変更でテキストの衝突が起こりうる。 後からマージする側が、ブランチを最新の main の上に rebase して衝突を解く。 解いた後も、各 feature doc の `### 変えないもの` の相手の持ち分を変えていないことを確かめる

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. コミットの種別に `style`、`perf`、`build` を足して 10 種にし、Issue の type と一致させる | f106 | `### コミットの種別 (合意要件 1)` | 対象 |
| 2. 原則 3 を整理し、例外を 1 文にして細かい条件を workflow-1 に任せる | f106 | `### 原則 3 の整理 (合意要件 2)` | 対象 (整理の後も読み取れる定めが変わらないことを確かめる) |
| 3. consultant を `opus` / `xhigh` にし、consultant-fallback を削除し、失敗時の扱いと参照を合わせる | f107 | `### consultant の一本化と失敗時の扱い (合意要件 3)` | 対象 |
| 4. `spec-writer`・`spec-reviewer`・`escalation-implementer` の model / effort を変え、`CLAUDE.md` の Fable の記載を削る | f107 | `### サブエージェントの model / effort (合意要件 4)` | 対象 |
| 5. 補った後もなお情報が足りないときは相談の前後を問わず `NEEDS_CONTEXT` を返すと 2 ファイルで定める | f106 | `### code-reviewer の、補った後もなお情報が足りないときの目印 (合意要件 5)`、`## 範囲外` (回数の上限) | 対象 |
| 6. `create-github-issue` スキルのラベル一覧を変えない | なし | `## 範囲外` | 対象外 (範囲外。 変更しない) |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f106 | #226 |
| f107 | #227 |
