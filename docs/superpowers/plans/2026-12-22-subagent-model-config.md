# consultant の一本化と model / effort の変更 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** 相談役を consultant の 1 つにし、4 つのサブエージェントの model / effort を変える (Issue #227)。

**Architecture:** 定義ファイルの frontmatter、規約、`CLAUDE.md` の文言を書き換え、consultant-fallback.md を削除する。 文言は本計画で確定する。

**Tech Stack:** Markdown

**Spec:** `docs/superpowers/specs/2026-12-22-f107-subagent-model-config.md` (行番号はこの時点の main と数行ずれる場合がある。 箇所は節の名前と引用で特定する)

## Global Constraints

- 本計画に挙げない記述は変えない (spec の `### 変えないもの`)。 節の名前は変えない
- `implementer` (`sonnet` / `high`) と `code-reviewer` (`opus` / `high`) の値は変えない
- 改行コードと文字コードは元のファイルのまま

## Review Focus

- テストを持たない文書の変更である。 レビューでは、失敗時の扱いが 4 つの場面 (執筆方針、設計ステージの 2 回目の終了、実装ステージのエスカレーション、`NEEDS_CONSULT`) で 1 回目の失敗から一貫して読めること、「相談しなかった理由」の 3 か所が同じ意味であることを確かめる

---

### Task 1: 一本化と値の変更

**Files:**
- Delete: `.claude/agents/consultant-fallback.md` (`git rm`)
- Modify: `.claude/agents/{consultant,spec-writer,spec-reviewer,escalation-implementer}.md`、`CLAUDE.md`、`docs/rules/{consultant-usage,subagent-dispatch,workflow-1-design-stage,workflow-2-implementation-stage}.md`

- [ ] **Step 1: frontmatter**

| ファイル | 変えた後 |
| --- | --- |
| consultant.md | `model: opus`、`effort: xhigh` |
| spec-writer.md | `effort: medium` |
| spec-reviewer.md | `effort: high` |
| escalation-implementer.md | `model: opus`、`effort: xhigh` |

spec-writer.md の `## 守ること` の「方針が渡されないとき」の箇条は、「consultant と consultant-fallback の dispatch がどちらも失敗したとき」を「consultant の dispatch が失敗したとき」に置き換える。

- [ ] **Step 2: `CLAUDE.md`**

- `## サブエージェントのモデル指定`: spec-writer を `effort: "medium"`、spec-reviewer を `effort: "high"`、エスカレーション実装者と consultant を `model: "opus"`, `effort: "xhigh"` にする
- 「相談役の予備 (consultant-fallback)」の箇条と下位の箇条を削る
- 「spec-reviewer と code-reviewer を opus にしているのは」の段落と「consultant は fable にしている。」の段落を削り、箇条の末尾と「組み込みの `/code-review`」の段落の間の空行を 1 行にする
- `## 相談役 consultant の使用` の「(失敗したときは consultant-fallback)」を削る

- [ ] **Step 3: `docs/rules/consultant-usage.md`**

- `## 目的と対象` の 1 項目目を次に置き換え、「consultant-fallback は、…予備の定義である」と「以降、「consultant に相談する」は、…」の 2 項目を削る

```
- 相談役は [consultant](../../.claude/agents/consultant.md) (`opus` / `xhigh`) である。 ツールは `Read` / `Glob` / `Grep` だけである
```

- `## 相談の数え方`: 「相談の回数の上限は、consultant と consultant-fallback の相談を合わせて数える」の項目を削る
- `## model と effort`: 「consultant と consultant-fallback の」を「consultant の」にする
- `## dispatch の失敗`: 最後の項目 (失敗した dispatch は数えない) は変えず、その前の 4 項目を次の 3 項目に置き換える

```
- consultant の dispatch (`Agent` / `SendMessage`) が失敗したら (使用量の上限による失敗を含む)、再試行せず、人間に質問する。 ただし `## 執筆方針の相談` では人間に質問せず、方針なしで進める
- 呼び出しは返ったが推奨案を含まない dispatch (使用量の上限のメッセージが結果として返った、材料が足りず推奨できないと返した `NO_RECOMMENDATION` など) も失敗として扱う。 `## 執筆方針の相談` では、執筆方針を推奨案と読み替える。 同節の合意要件の矛盾や抜けの指摘だけの返答 (`REQUIREMENT_ISSUES`) は、失敗として扱わない
- consultant の dispatch の失敗は、[subagent-dispatch.md](subagent-dispatch.md) の再試行の対象外とする。 また、失敗したことを理由に、本 doc の `## 設計ステージのエスカレーション`・`## 実装ステージのエスカレーション` (workflow-1・workflow-2 の `## エスカレーション`) の相談の手順に戻って consultant に相談し直すことはしない (相談の失敗から相談に戻る循環を作らない)。 失敗した後に人間に質問するときの扱いは `## 人間への質問` に従う
```

- 以下は該当の句だけを置き換える

| 節 | 変える前の句 | 変えた後の句 |
| --- | --- | --- |
| 執筆方針の相談 (再確認の項目) | 両方の dispatch が失敗したときと同じく | consultant の dispatch が失敗したときと同じく |
| 執筆方針の相談 (振る舞いの項目) | `[consultant.md](…) と [consultant-fallback.md](…) に` | `[consultant.md](../../.claude/agents/consultant.md) に` |
| 執筆方針の相談 (最後の項目)、設計ステージのエスカレーション、実装ステージのエスカレーション、implementer の行き詰まり | consultant と consultant-fallback の dispatch がどちらも失敗し | consultant の dispatch が失敗し |
| code-reviewer の判定不能 (`NEEDS_CONSULT` の扱い) | consultant の dispatch が失敗したときは consultant-fallback に回し (`## dispatch の失敗`)、どちらも失敗したときは人間に質問する | consultant の dispatch が失敗したときは人間に質問する |
| 人間への質問 | consultant と consultant-fallback の dispatch がどちらも失敗した場合 | consultant の dispatch が失敗した場合 |
| エスカレーションの報告 | consultant と consultant-fallback の dispatch がどちらも失敗した、 | consultant の dispatch が失敗した、 |

- [ ] **Step 4: subagent-dispatch.md、workflow-1、workflow-2**

3 ファイル共通で次を置き換える。

| 変える前の句 | 変えた後の句 |
| --- | --- |
| consultant と consultant-fallback の dispatch がどちらも失敗 (した / したら / した場合) | consultant の dispatch が失敗 (した / したら / した場合) |
| consultant と consultant-fallback の dispatch の失敗は | consultant の dispatch の失敗は |
| (dispatch で渡すもの、consultant の dispatch が失敗したときの consultant-fallback、相談の数え方) | (dispatch で渡すもの、consultant の dispatch が失敗したときの扱い、相談の数え方) |
| consultant と consultant-fallback は、ほかのサブエージェントと同じく | consultant は、ほかのサブエージェントと同じく |

workflow-2 の `## サブエージェントの dispatch` はさらに次を変える。

- 表: `escalation-implementer` を `opus` / `xhigh`、`spec-writer` を `opus` / `medium`、`consultant` を `opus` / `xhigh` にし、`consultant-fallback` の行を削る
- 表の次の文の「この 6 つは」を「表のサブエージェントはいずれも」にする

- [ ] **Step 5: 検証**

| 項目 | コマンドと期待値 |
| --- | --- |
| V1・V2 | `ls .claude/agents/consultant-fallback.md` が失敗する。 `grep -rn "consultant-fallback\|どちらも失敗\|両方の dispatch\|この 6 つ" CLAUDE.md docs/rules .claude` が 0 件 |
| V3・V4 | 目視。 `git diff` で節の見出しの行が変わっていない |
| V5 | `grep -n "^model:\|^effort:" .claude/agents/*.md` が consultant `opus`/`xhigh`、escalation-implementer `opus`/`xhigh`、spec-writer `opus`/`medium`、spec-reviewer `opus`/`high`、implementer `sonnet`/`high`、code-reviewer `opus`/`high`。 `CLAUDE.md` と workflow-2 の表は目視で一致 |
| V6 | `grep -rniI "fable" CLAUDE.md docs/rules .claude/agents` が 0 件 |
| V7 | `git diff origin/main -- . ':!docs/superpowers/plans' ':!docs/thoughts'` を目視し、本計画に挙げた箇所だけである。 `git diff --stat` は 10 ファイル |

- [ ] **Step 6: Commit** (`docs: consultant を一本化し、サブエージェントの model / effort を変える`)
