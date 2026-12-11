# CLAUDE.md の参照を必要なときに読む形にする (design doc)

- 日付: 2026-12-12
- 対象ファイル: `CLAUDE.md` (プロジェクトの CLAUDE.md)
- Phase: 該当なし (開発環境の変更。 アプリのコードは変えない)

## 背景

- Claude Code の CLAUDE.md の `@パス` は、セッション開始時に参照先を全文読み込むインポート指定である (https://code.claude.com/docs/en/memory の「Import additional files」)
- プロジェクトの `CLAUDE.md` には `@docs/...` が 10 か所 (9 行目の文中、16〜20 行目、82〜83 行目、123 行目、127 行目) あり、参照先は 9 ファイルである (`docs/tech-stack.md` が 9 行目と 17 行目の 2 か所)。 参照先は約 68,000 文字で、毎回の初期コンテキストの約 60K トークンを占める。 `CLAUDE.md` 本体は約 5,800 文字である
- 参照先の多くは、特定の作業のときにだけ要る。 `CLAUDE.md` の `## 関連ドキュメント` も「必要になったときに読むこと。」としている
- `.claude/agents/` の 5 定義 (`spec-writer.md`、`spec-reviewer.md`、`implementer.md`、`escalation-implementer.md`、`code-reviewer.md`) は、すでに `docs/rules/advisor-usage.md` を通常のリンクで参照している

## 合意要件

1. CLAUDE.md の `@docs/...` 9 か所をすべて Markdown のリンク `[docs/xxx.md](docs/xxx.md)` に置き換え、セッション開始時に自動で読み込まれないようにする。
2. 各リンクに「いつ読むか」の条件を付ける。既存の「〜のときに読む」の文言はそのまま残す。
3. 「開発ワークフロー」の判定の箇所に、「どちらのステージかを判定したら、着手前に該当する規約のファイルを Read する」と明記する。
4. 「`advisor` ツールの使用」の箇所に、「advisor を呼ぶかを判断する前に advisor-usage.md を読む」と明記する。サブエージェント失敗時の箇所にも、「dispatch が失敗したときに subagent-dispatch.md を読む」と明記する。
5. 同じ状態に戻らないよう、CLAUDE.md に「CLAUDE.md では `@` インポートを使わず、通常のリンクで参照する」という一文を加える。
6. 範囲外: 参照先の文書（docs/ と docs/rules/）の内容と、`.claude/` は変えない。

## 設計

### 置き換えの対象 (合意要件 1)

- 対象は `CLAUDE.md` の中の `@docs/` のすべての出現とする。 実ファイルでは 10 か所 (参照先は 9 ファイル) であり、合意要件 1 の「9 か所」はこのすべての出現を指す
- 置き換え後のリンクは、`CLAUDE.md` からの相対パスで参照先のファイルを指す
- 置き換えた後の `CLAUDE.md` には、インポートとして解釈される `@` (パスが直後に続く `@`) を、コードスパンとコードブロックの外に 1 つも残さない。 `@docs/` 以外の形のものも含む

### 読む条件 (合意要件 2、3、4)

各リンクの「いつ読むか」の条件は、次の表のとおりとする。

| 箇所 | 参照先 | 条件の出どころ |
| --- | --- | --- |
| `## ライセンス` の箇条 (9 行目) | `docs/tech-stack.md` | 合意要件 2。 今の文は「判断基準は…を参照」で読む時点を書いていないため、読む条件を書き足す |
| `## 関連ドキュメント` の 5 項目 (16〜20 行目) | `docs/spec.md`、`docs/tech-stack.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/test-audio.md` | 合意要件 2。 既存の「〜のときに読む」「〜前に必ず読む」の文言をそのまま残す |
| `### ステージ規約` の 2 項目 (82〜83 行目) | `docs/rules/workflow-1-design-stage.md`、`docs/rules/workflow-2-implementation-stage.md` | 合意要件 3。 判定の箇所に「どちらのステージかを判定したら、着手前に該当する規約のファイルを Read する」と書く |
| `## サブエージェントの dispatch の失敗` (123 行目) | `docs/rules/subagent-dispatch.md` | 合意要件 4。 「dispatch が失敗したときに subagent-dispatch.md を読む」と書く |
| ``## `advisor` ツールの使用`` (127 行目) | `docs/rules/advisor-usage.md` | 合意要件 4。 「advisor を呼ぶかを判断する前に advisor-usage.md を読む」と書く |

### 再発の防止 (合意要件 5)

- `CLAUDE.md` に「CLAUDE.md では `@` インポートを使わず、通常のリンクで参照する」という一文を加える
- この一文の中の `@` はコードスパンに入れ、直後にパスを続けない。 一文そのものが新しいインポートにならないようにする

### 変えないもの (合意要件 6)

- 参照先の文書 (`docs/` と `docs/rules/`) の内容と `.claude/` は変えない
- ユーザーのグローバルの CLAUDE.md も対象外とする

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| 案 B: ワークフロー規約の 2 ファイル (`workflow-1-design-stage.md`、`workflow-2-implementation-stage.md`) だけ `@` のまま残す | 削減量が約 43,000 文字に半減する。 規約を使わない質問・調査のセッションでも、毎回約 25,000 文字が残る |
| エージェント定義の側へ `advisor-usage.md` の参照を移す | `.claude/agents/` の 5 定義がすでにリンクで参照しており、作業が要らないため取り下げた |

## feature doc

| feature-id | feature doc | 内容 |
| --- | --- | --- |
| f040 | [2026-12-12-f040-claude-md-lazy-references.md](2026-12-12-f040-claude-md-lazy-references.md) | `CLAUDE.md` の `@docs/` をリンクに置き換え、読む条件と再発防止の一文を書く |

変更は `CLAUDE.md` の 1 ファイルに閉じ、単独でマージできるため、feature doc は 1 件とする。

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. `@docs/` をすべてリンクに置き換え、セッション開始時に読み込まれないようにする | f040 | `### 置き換えの対象` | 対象 |
| 2. 各リンクに読む条件を付け、既存の「〜のときに読む」を残す | f040 | `### 読む条件` | 対象 |
| 3. 開発ワークフローの判定の箇所に、判定後に着手前に規約を Read すると書く | f040 | `### 読む条件` | 対象 |
| 4. advisor の箇所と dispatch の失敗の箇所に、読む時点を書く | f040 | `### 読む条件` | 対象 |
| 5. `@` インポートを使わない一文を加える | f040 | `### 再発の防止` | 対象 |
| 6. 範囲外 (参照先の文書と `.claude/` を変えない) | f040 | `### 変えないもの` | 対象外 (範囲外) |

## 登録 Issue

| feature-id | Issue |
| --- | --- |
| f040 | [#67](https://github.com/yofukezaka/utattemix/issues/67) |
