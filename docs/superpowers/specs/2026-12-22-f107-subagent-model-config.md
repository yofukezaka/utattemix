# f107: consultant を一本化し、サブエージェントの model / effort を変える (feature doc)

- 日付: 2026-12-22
- design doc: [2026-12-22-agent-config-cleanup-design.md](2026-12-22-agent-config-cleanup-design.md)
- 対象: `CLAUDE.md`、規約文書 (`docs/rules/`)、エージェント定義 (`.claude/agents/`)
- 依存: なし

## 目的

相談役を consultant (`opus` / `xhigh`) の 1 つにし、consultant-fallback を削除する。 consultant の dispatch が失敗したときは再試行せず、今の「consultant と consultant-fallback の dispatch がどちらも失敗した」ときと同じ扱いにする。 あわせて、`spec-writer`・`spec-reviewer`・`escalation-implementer` の model / effort を変え、値を書いているすべての箇所を合わせ、`CLAUDE.md` の Fable に関する記載を削る。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 3. consultant を `opus` / `xhigh` にし、consultant-fallback を削除し、失敗時の扱いと参照を合わせる | `### consultant の一本化と失敗時の扱い` | 対象 | V1、V2、V3、V4、V7 |
| 4. `spec-writer`・`spec-reviewer`・`escalation-implementer` の model / effort を変え、`CLAUDE.md` の Fable の記載を削る | `### model / effort の値` | 対象 | V5、V6、V7 |

## 実装範囲

行番号は main (9a17253) の時点の値であり、補助として示す。 本 feature は行を削るため、箇所は節の名前と引用で特定する。

### 対象ファイル

| ファイル | 変更 | 合意要件 |
| --- | --- | --- |
| `.claude/agents/consultant.md` | frontmatter の `model` と `effort` | 3 |
| `.claude/agents/consultant-fallback.md` | ファイルを削除する | 3 |
| `.claude/agents/spec-writer.md` | frontmatter の `effort`。 `## 守ること` の「方針が渡されないとき」の箇条 (49 行) | 4、3 |
| `.claude/agents/spec-reviewer.md` | frontmatter の `effort` | 4 |
| `.claude/agents/escalation-implementer.md` | frontmatter の `model` と `effort` | 4 |
| `CLAUDE.md` | `## サブエージェントのモデル指定` (109・111・114・118・120〜121・124・126 行)、`## 相談役 consultant の使用` (136 行) | 3、4 |
| `docs/rules/consultant-usage.md` | consultant-fallback への参照と 2 段構成を前提にした言い回し (下の表) | 3 |
| `docs/rules/subagent-dispatch.md` | 冒頭の段落 (6 行) | 3 |
| `docs/rules/workflow-1-design-stage.md` | `### 執筆方針の相談` (62 行)、`## エスカレーション` (137・140・146・148 行) | 3 |
| `docs/rules/workflow-2-implementation-stage.md` | `## サブエージェントの dispatch` の表と続く文 (48〜53 行)、`## エスカレーション` (142・150・152・154 行) | 3、4 |

### consultant の一本化と失敗時の扱い

- consultant.md の frontmatter を `model: opus`、`effort: xhigh` にする。 description、`tools`、本文 (役割、守ること、執筆方針の相談、出力形式) は変えない
- `.claude/agents/consultant-fallback.md` を削除する
- consultant の dispatch の失敗は、`Agent` / `SendMessage` の呼び出しの失敗 (使用量の上限によるものを含む) と、呼び出しは返ったが推奨案を含まない返答 (使用量の上限のメッセージ、`NO_RECOMMENDATION` など。 執筆方針の相談では、方針も指摘も含まない返答) を指す。 失敗したら再試行せず (再試行 0 回)、1 回目の失敗で、場面ごとに次のとおり扱う。 どれも今の「どちらも失敗した」ときの扱いと同じである
  - 執筆方針の相談: 方針なしで `spec-writer` に依頼し、そのことをユーザーに伝える。 ユーザーの返答を待たずに設計ステージを続ける。 `## 人間への質問` に当たらず、`## エスカレーションの報告` の書式を使わない
  - 設計ステージの 2 回目の終了時点の相談: 3 回目のレビューをせず、人間に質問する
  - 実装ステージのエスカレーションの相談: 相談を飛ばして人間に質問する
  - `implementer` の `NEEDS_CONSULT` と `code-reviewer` の `NEEDS_CONSULT`: 人間に質問する (`## 人間への質問`)
- 次の定めは保つ
  - 執筆方針の相談では、執筆方針を推奨案と読み替える。 `REQUIREMENT_ISSUES` (合意要件の矛盾や抜けの指摘だけの返答) は失敗ではない
  - 失敗した dispatch は相談の回数に数えず、推奨案が返った dispatch だけを数える (consultant-usage.md 39 行)
  - consultant の dispatch の失敗は subagent-dispatch.md の再試行の対象外である
  - 失敗を理由に、エスカレーションの相談の手順に戻って consultant に相談し直さない (相談の失敗から相談に戻る循環を作らない)
  - 失敗した後に人間に質問するときは `## 人間への質問` に従い、報告は `## エスカレーションの報告` の書式に従う
- 節の名前 (`## dispatch の失敗`、`## 人間への質問`、`## 執筆方針の相談`、`## 相談の数え方`、`## model と effort` など) は変えない

変える箇所と、変えた後の意味は次のとおりである。 consultant-fallback への Markdown リンクは、規約では consultant-usage.md の 10 行と 51 行だけにある。

| ファイル | 箇所 | 変えた後の意味 |
| --- | --- | --- |
| consultant-usage.md | `## 目的と対象` 10 行 | 相談役は consultant (`opus` / `xhigh`) である。 consultant-fallback へのリンクと、2 つの違いの説明をなくす |
| consultant-usage.md | 同 11 行 (予備の定義) と 14 行 (「consultant に相談する」は consultant-fallback に相談した場合を含む) | なくす |
| consultant-usage.md | `## 相談の数え方` 18 行 (2 つを合わせて数える) | 合わせて数える定めをなくす。 19 行の数える単位は変えない |
| consultant-usage.md | `## model と effort` 23 行 | consultant の `model` と `effort` は frontmatter だけで管理し、dispatch 時に渡さない |
| consultant-usage.md | `## dispatch の失敗` 35〜38 行 | consultant の dispatch が失敗したら再試行せず人間に質問する (`## 執筆方針の相談` は方針なしで進める)。 推奨案を含まない返答も失敗とし、`REQUIREMENT_ISSUES` は失敗でない。 consultant の dispatch の失敗は subagent-dispatch.md の再試行の対象外で、相談に戻る循環を作らない |
| consultant-usage.md | `## 執筆方針の相談` 50 行の「両方の dispatch が失敗したときと同じく」 | consultant の dispatch が失敗したときと同じく、返答を待たずに続ける |
| consultant-usage.md | 同 51 行 | 執筆方針の相談での振る舞いは consultant.md に定める |
| consultant-usage.md | 同 54 行 | consultant の dispatch が失敗したら (方針も指摘も含まずに返った場合を含む)、方針なしで `spec-writer` に依頼する。 ほかは今のまま |
| consultant-usage.md | `## 設計ステージのエスカレーション` 60 行 | consultant の dispatch が失敗したら、3 回目のレビューをせず人間に質問する |
| consultant-usage.md | `## 実装ステージのエスカレーション` 67 行 | consultant の dispatch が失敗したら、相談を飛ばして人間に質問する |
| consultant-usage.md | `## implementer の行き詰まり` 77 行 | consultant の dispatch が失敗したら、人間に質問する |
| consultant-usage.md | `## code-reviewer の判定不能` 95 行の `NEEDS_CONSULT` の扱いの最後の文 | consultant の dispatch が失敗したときは人間に質問する |
| consultant-usage.md | `## 人間への質問` 104 行 | 人間に質問する 2 つの場合の 1 つ目は、consultant の dispatch が失敗した場合 (推奨案を含まずに返った場合を含む。 執筆方針の相談の失敗を除く) |
| consultant-usage.md | `## エスカレーションの報告` 112 行 | 相談しなかった理由は、consultant の dispatch が失敗した、または同じ問題を `implementer` / `code-reviewer` の相談で相談済みである、のどちらか |
| subagent-dispatch.md | 6 行 | consultant の dispatch の失敗は consultant-usage.md が定め、再試行の対象外 |
| workflow-1 | `### 執筆方針の相談` 62 行 | consultant の dispatch が失敗したら (方針も指摘も含まずに返った場合を含む)、方針なしで `spec-writer` に依頼する。 ほかは今のまま |
| workflow-1 | `## エスカレーション` 137 行 | consultant-usage.md を正本とする consultant の扱いは、dispatch で渡すもの、dispatch が失敗したときの扱い、相談の数え方である (括弧書きから consultant-fallback をなくす)。 frontmatter が持つのは consultant の model と effort |
| workflow-1 | 同 140 行 | consultant の dispatch が失敗したら、3 回目のレビューをせず、2 回目の終了時点で人間に質問する |
| workflow-1 | 同 146 行 | consultant の dispatch の失敗は再試行の対象外で、consultant-usage.md の `## dispatch の失敗` に従う |
| workflow-1 | 同 148 行 | 相談しなかった理由は、consultant の dispatch が失敗したこと |
| workflow-2 | `## サブエージェントの dispatch` の表の `consultant-fallback` の行 (51 行) | 行をなくす |
| workflow-2 | 同 53 行の「この 6 つ」 | 表のすべての行 (5 つ) を指す |
| workflow-2 | `## エスカレーション` 142 行 | consultant-usage.md を正本とする consultant の扱いは、dispatch で渡すもの、dispatch が失敗したときの扱い、相談の数え方である (括弧書きから consultant-fallback をなくす) |
| workflow-2 | 同 150 行 | consultant の dispatch が失敗したら、相談を飛ばして人間に質問する |
| workflow-2 | 同 152 行 | consultant の dispatch の失敗は再試行の対象外で、consultant-usage.md の `## dispatch の失敗` に従う |
| workflow-2 | 同 154 行 | 相談しなかった理由は、consultant の dispatch が失敗した、または相談済みである、のどちらか |
| spec-writer.md | `## 守ること` 49 行 | 方針が渡されないときの 1 つは、consultant の dispatch が失敗したとき |
| `CLAUDE.md` | `## サブエージェントのモデル指定` 120〜121 行 (consultant-fallback の箇条と下位の箇条) | なくす |
| `CLAUDE.md` | 同 126 行 | 行ごと削る (合意要件 4 と同じ削除) |
| `CLAUDE.md` | `## 相談役 consultant の使用` 136 行の「(失敗したときは consultant-fallback)」 | なくす。 ほかは今のまま |

- エスカレーションの報告の「相談しなかった理由」の 3 か所 (consultant-usage.md 112 行、workflow-1 148 行、workflow-2 154 行) は、consultant の dispatch が失敗したことについて同じ意味にする

### model / effort の値

値を変えるエージェントと、値を書いている箇所は次のとおりである。 consultant の値は合意要件 3 で変える。

| エージェント | 変えた後の model / effort | frontmatter | `CLAUDE.md` の `## サブエージェントのモデル指定` | workflow-2 の表 | consultant-usage.md |
| --- | --- | --- | --- | --- | --- |
| `spec-writer` | `opus` / `medium` | 5〜6 行 | 109 行 | 49 行 | 行なし |
| `spec-reviewer` | `opus` / `high` | 5〜6 行 | 111 行 | 行なし (足さない) | 行なし |
| `escalation-implementer` | `opus` / `xhigh` | 4〜5 行 | 114 行 | 48 行 | 行なし |
| `consultant` | `opus` / `xhigh` | 5〜6 行 | 118 行 | 50 行 | `## 目的と対象` 10 行 |

- `implementer` (`sonnet` / `high`) と `code-reviewer` (`opus` / `high`) の値は、どの箇所でも変えない
- `CLAUDE.md` の 124 行 (「spec-reviewer と code-reviewer を opus にしているのは、…Fable が使えなくなるためである。」) と 126 行 (「consultant は fable にしている。 …consultant-fallback を dispatch する。」) は、書き換えずに行ごと削る。 代わりの理由の文を足さない
- 削った後は、`CLAUDE.md`、`docs/rules/`、`.claude/agents/` に fable (大文字小文字を問わない) の記載が残らない
- workflow-1 の 33・87・137 行は「frontmatter が持つ」と書くだけで値を持たないため、値については変えない (137 行は合意要件 3 で変える)

### 変えないもの

- consultant-usage.md の `## code-reviewer の判定不能` のうち、95 行の consultant-fallback にかかわる文を除く記述。 特に 92 行の「補った後もなお情報が足りない場合の扱いは、ここでは定めない。」の文 (f106 の持ち分) に触れない
- consultant-usage.md のうち、上の表にない記述。 特に、相談の場面と上限 (`implementer` の 1 dispatch あたり 2 回、`code-reviewer` の 1 dispatch あたり 1 回、エスカレーションの判断点ごとに 1 回、執筆方針の相談の設計 1 件につき 1 回)、`## 相談の数え方` の数える単位 (19 行)、失敗した dispatch を数えない定め (39 行)、`## escalation-implementer`
- consultant.md の description、`tools`、本文
- `.claude/agents/code-reviewer.md` と `.claude/agents/implementer.md` のすべて
- `escalation-implementer.md` の description と本文 (「上位モデル」を含む。 `opus` は `implementer` の `sonnet` より上位のモデルである)
- `spec-writer.md` と `spec-reviewer.md` の、frontmatter の `effort` と spec-writer.md の 49 行を除く記述
- `CLAUDE.md` のうち、上の箇所を除く記述。 特に、`## サブエージェントのモデル指定` の 110・112・113・115〜117・119・122 行と、128 行 (組み込みの `/code-review` `/security-review`)、38 行と 94 行 (f106 の持ち分)
- workflow-2 の表の `implementer` と `code-reviewer` の行。 表に `spec-reviewer` の行を足さない
- `docs/rules/design-depth.md`、`.claude/skills/create-github-issue/SKILL.md`、アプリのコード、CI の設定
- 過去の記録: `docs/thoughts/`、既存の design doc / feature doc (`docs/superpowers/specs/`。 f100 とその design doc を含む)、既存の実装計画 (`docs/superpowers/plans/`。 consultant-fallback に触れる 2 ファイルを含む)
- workflow-1・workflow-2・subagent-dispatch.md・spec-writer.md のうち、`### consultant の一本化と失敗時の扱い` の表と `### model / effort の値` の表にない記述 (表に挙げた行のうち、変えない部分を含む)
- `### 対象ファイル` の表にない既存のファイル

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| V1 | consultant.md の frontmatter が `model: opus`、`effort: xhigh` であり、description・`tools`・本文が変わっていない。 `.claude/agents/consultant-fallback.md` が存在しない | なし | 3 |
| V2 | `CLAUDE.md`、`docs/rules/`、`.claude/` に、consultant-fallback への参照 (文字列とリンク) が残っていない。 2 段構成を前提にした言い回し (相談役が 2 つ、2 つの相談を合わせて数える、両方・どちらもの dispatch の失敗、workflow-2 の表の行の数) が残っておらず、workflow-2 の 53 行が表のすべての行を指す (数を書く場合は、consultant-fallback の行をなくした後の表の行の数と一致する)。 削除したファイルへのリンク切れがない | なし | 3 |
| V3 | consultant の dispatch が失敗したとき (呼び出しの失敗と、推奨案を含まない返答の両方) に再試行せず、1 回目の失敗で次のとおり扱うと、consultant-usage.md と、同じ場面を書く workflow-1・workflow-2・spec-writer.md から読み取れる: 執筆方針の相談は方針なしで `spec-writer` に依頼してユーザーに伝え、返答を待たない (人間への質問に当たらず、エスカレーションの報告の書式を使わない)。 設計ステージの 2 回目の終了時点は 3 回目のレビューをせず人間に質問する。 実装ステージのエスカレーションは相談を飛ばして人間に質問する。 `implementer` と `code-reviewer` の `NEEDS_CONSULT` は人間に質問する。 推奨案が返ったときは今と同じく相談の結果として扱う | 推奨案 (執筆方針の相談では執筆方針) が返ったか、返らなかったか。 失敗の回数が 1 回目か (1 回目で人間への質問などに移り、再試行は 0 回) | 3 |
| V4 | 次が今と同じ意味で残っている: `REQUIREMENT_ISSUES` は失敗でない。 失敗した dispatch は相談の回数に数えない。 consultant の dispatch の失敗は subagent-dispatch.md の再試行の対象外である。 失敗を理由にエスカレーションの相談に戻らない。 `## 人間への質問` の 2 つの場合と自律実行を中断してよい扱い。 エスカレーションの報告の「相談しなかった理由」の 3 か所 (consultant-usage.md、workflow-1、workflow-2) が consultant の dispatch の失敗について同じ意味である。 `### consultant の一本化と失敗時の扱い` が挙げる節の名前 (`## dispatch の失敗`、`## 人間への質問`、`## 執筆方針の相談`、`## 相談の数え方`、`## model と effort` など) が変わっていない | `REQUIREMENT_ISSUES` (失敗でない) と、方針も指摘も含まない返答 (失敗) | 3 |
| V5 | `spec-writer` (`opus` / `medium`)、`spec-reviewer` (`opus` / `high`)、`escalation-implementer` (`opus` / `xhigh`)、`consultant` (`opus` / `xhigh`) の値が、`### model / effort の値` の表の各箇所 (frontmatter、`CLAUDE.md`、workflow-2 の表、consultant-usage.md) で一致する。 `implementer` (`sonnet` / `high`) と `code-reviewer` (`opus` / `high`) の値がどの箇所でも変わっていない。 workflow-2 の表に `spec-reviewer` の行がない | 値を変える 4 つのエージェントと、変えない 2 つのエージェント (`implementer`、`code-reviewer`) | 4、3 |
| V6 | `CLAUDE.md` の 124 行と 126 行の文が行ごとなくなり、代わりの理由の文がない。 `CLAUDE.md`、`docs/rules/`、`.claude/agents/` に fable (大文字小文字を問わない) の記載がない | なし | 4 |
| V7 | `### 変えないもの` の記述 (consultant-usage.md の 92 行の文、相談の場面と上限、19 行と 39 行、code-reviewer.md と implementer.md、escalation-implementer.md の description と本文、`CLAUDE.md` の挙げた行、design-depth.md、SKILL.md、過去の記録、workflow-1・workflow-2・subagent-dispatch.md・spec-writer.md のうち 2 つの表にない記述 (表に挙げた行のうち変えない部分を含む)、`### 対象ファイル` の表にない既存のファイルを含む) が変わっていない。 変わっていないことは、ブランチの元にした (rebase した後の) main との差分で確かめる。 f106 が先にマージされ、f106 の持ち分がすでに変わっている場合も、本 feature の差分がそこに触れていなければ満たす | なし | 3、4 |

## 受け入れ条件

1. `## 検証項目` の V1〜V7 をすべて満たす

## 実装計画で決めること

- 各箇所の変えた後の文言。 `### consultant の一本化と失敗時の扱い` の表の「変えた後の意味」を満たす範囲で決める
- consultant-usage.md の `## 相談の数え方` の 18 行の項目を削るか、consultant の相談の回数を数えると書き直すか。 どちらでも 19 行の数える単位と上限の数え方は変わらない
- consultant-usage.md の `## dispatch の失敗` の 35〜38 行を、何項目にまとめるか
- `CLAUDE.md` の 120〜121・124・126 行を削った後の空行の整理
- workflow-2 の 53 行の「この 6 つ」の言い換え (数を書くか、「表のすべて」と書くか)
- 各検証項目を確かめる手段 (検証コマンドか目視か) と、その期待値
