---
name: subagent-dispatch
description: サブエージェントの dispatch の呼び出しが失敗したときの扱い
---

本 doc は、サブエージェントの dispatch の呼び出し自体が失敗したときの扱いの正本である。 ただし、consultant と consultant-fallback の dispatch の失敗は [consultant-usage.md](consultant-usage.md) が定め、本 doc の再試行の対象外とする。

## 対象とする失敗

`Agent` によるサブエージェントの dispatch と、`SendMessage` による継続の呼び出しが、エラーを返した場合を失敗とする。 観測例は `API Error: 529 Overloaded` である。

次は本 doc の対象ではない。 いずれも呼び出し自体は成功しており、サブエージェントが起動して報告を返しているためである。

- サブエージェントが `BLOCKED` を報告した場合
- サブエージェントが `NEEDS_CONTEXT` を報告した場合

この 2 つは superpowers のスキルが扱う正常な報告であり、そのスキルの手順に従って処理する。

## 失敗したときの扱い

同じ判断点で即時に 1 回だけ再試行する。 再試行は dispatch を呼び出した側が行う。 2 回目も失敗した場合はエスカレーションする。

失敗として扱う範囲はその判断点に限る。 セッション全体を dispatch できない状態とは見なさず、エスカレーションを経て作業を再開した後の次の判断点では改めて dispatch する。

エスカレーションの手順は、設計ステージでは [workflow-1-design-stage.md](workflow-1-design-stage.md) の `## エスカレーション`、実装ステージでは [workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) の `## エスカレーション` に従う。

## ラウンドの数え方

失敗した dispatch はラウンドを消費しない。 消費しないのは次の 2 つである。

- [workflow-1-design-stage.md](workflow-1-design-stage.md) の `## エスカレーション` が数えるレビューゲートのラウンド
- [workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) の手順 3 の修正ループのラウンド

再試行が成功して得られた結果を、そのラウンドの結果とする。
