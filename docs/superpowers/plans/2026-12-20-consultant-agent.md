# f100: 相談役 consultant への置き換え 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** advisor に持たせていた相談の役割を、オーケストレーターが dispatch する相談役 `consultant` / `consultant-fallback` に移し、規約・エージェント定義・CLAUDE.md から advisor への言及をなくす。

**Architecture:** 相談の正本を新しい `docs/rules/consultant-usage.md` に置き、各エージェント定義と workflow-1・workflow-2・subagent-dispatch.md・CLAUDE.md はそこを参照する。 Markdown だけの変更なので、TDD のテストは下の検査スクリプト `check_f100.py` (機械的に確かめられる項目) とし、文の意味はタスクレビューが検証項目ごとに読んで確かめる。

**Tech Stack:** Markdown、Python 3 (検査スクリプト)

**Spec:** [docs/superpowers/specs/2026-12-20-f100-consultant-agent.md](../specs/2026-12-20-f100-consultant-agent.md) (Issue #210)。 design doc は [2026-12-20-advisor-replacement-design.md](../specs/2026-12-20-advisor-replacement-design.md)

## Global Constraints

- 書く内容は f100 の `## 実装範囲` の各節が正本。 節の各項目を、規約の文として漏れなく書く。 f100 にない規則を足さない
- 変えてよいファイルは f100 の `### 対象ファイル` の 13 ファイルと、この計画だけ。 `docs/thoughts/`・`docs/superpowers/specs/`・既存の `docs/superpowers/plans/` は変えない
- 新しく書く文にも、変えた後のファイルにも、`advisor` という語 (大文字小文字を問わない) を残さない。 「以前は〜」などの経緯も書かない
- 規約は日本語で書く。 識別子・ファイル名・状態の目印は英語
- workflow-1 の手順の番号は振り直さない (ほかの文書が「手順 4」などで参照しているため)
- 行番号は main (1fbd58d) の時点の値。 変える前に現物で位置を確かめる
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

1. **consultant-usage.md の言語と構成:** 日本語。 frontmatter (`name: consultant-usage`、`description`) の後に、次の節をこの順で置く。 各節の中身は括弧の中の f100 の節
   - `## 目的と対象` (オーケストレーターだけが dispatch する。 consultant / consultant-fallback の定義ファイルへのリンク)
   - `## 相談の数え方` (`### consultant の定義` の最後の 2 項目: 2 つを合わせて数える、「1 dispatch あたり」の単位)
   - `## model と effort` (`### model と effort の管理` の 1 項目目: dispatch 時に `model` も `effort` も渡さない)
   - `## dispatch で渡すものと返すもの`、`## dispatch の失敗`、`## 執筆方針の相談`、`## 設計ステージのエスカレーション`、`## 実装ステージのエスカレーション`、`## implementer の行き詰まり`、`## escalation-implementer`、`## code-reviewer の判定不能`、`## 人間への質問`、`## エスカレーションの報告` (f100 の同名の節)
2. **consultant.md の本文と出力の書式:** 日本語。 本文の節は `## 役割`、`## 守ること` (読み取りだけ・実行しない・一次資料を根拠に、合意要件とユーザーが選んだ方式を変えない、dispatch で確認済みと明示された指摘を繰り返さない)、`## 出力形式`。 出力の先頭行は次の目印のどれか 1 つだけとする
   - `RECOMMENDATION`: 推奨案、理由、根拠 (ファイルパスと箇所) を続ける
   - `WRITING_POLICY`: 執筆方針の相談の返答。 `### doc の構成`、`### feature の分け方`、`### 裏取りが必要な点`、`### 書き漏らしやすい境界や例外` の 4 つの見出しを続ける
   - `REQUIREMENT_ISSUES`: 執筆方針の相談で合意要件の矛盾や抜けに気づいたとき。 指摘だけを続け、方針は書かない
   - `NO_RECOMMENDATION`: 材料が足りず推奨できないとき。 足りない材料を続ける (オーケストレーターは失敗として扱う)
3. **consultant-fallback.md の本文:** consultant.md と同じ文面を持つ。 異なるのは frontmatter (`name`・`description`・`model`・`effort`) と、本文の最初の見出しの行 (`# consultant` / `# consultant-fallback`) だけ。 検査スクリプトが最初の見出しの行を除いた本文の一致を確かめる
4. **implementer の行き詰まりの報告の目印:** 報告の先頭行を `NEEDS_CONSULT` とする (superpowers の `DONE` / `DONE_WITH_CONCERNS` / `BLOCKED` / `NEEDS_CONTEXT` と別の語)。 続けて `状況`、`試したこと`、`根拠のファイルパス`、`選択肢`、`これまでの相談の回数` を書く
5. **文面と配置:**
   - workflow-1: 執筆方針の相談は `## spec-writer への委譲` に `### 執筆方針の相談` として置き (初回の dispatch プロンプトの箇条の前)、初回の dispatch プロンプトの箇条に「consultant の執筆方針 (返らなかったときは、そのこと)」を加える。 詳細は consultant-usage.md を参照させる。 `## エスカレーション` は consultant-usage.md を参照する形に書き換え、回数 (3 回まで、2 回目の後に相談) と報告の書式は本文に残す
   - workflow-2: `## エスカレーション` を同様に書き換える。 手順 3 と手順 5 に、`NEEDS_CONSULT` の報告・code-reviewer の判定不能の報告を受けたときは consultant-usage.md に従う箇条を加える
   - CLAUDE.md: `## \`advisor\` ツールの使用` を `## 相談役 consultant の使用` に置き換える
6. **検証の手段:** 機械的に確かめる項目は下の `check_f100.py` で確かめる (期待値: 全行 `PASS`、最後の行 `RESULT: PASS`)。 意味を読む項目は、タスクレビューと最終ブランチレビューが、下の「レビューで確かめる検証項目」に沿って読んで確かめる
7. **workflow-1 の執筆方針の相談の置き場所と方針の書式:** 5 と 2 のとおり (`## spec-writer への委譲` の `### 執筆方針の相談`。 書式は `WRITING_POLICY` の 4 見出し)
8. **Issue の内容を consultant に渡す方法:** spec-reviewer と同じく `gh issue view <番号> --json title,labels,body` の出力を加工せずにスクラッチパッドの `consult-issue-<番号>.json` に保存し、そのパスを「根拠のファイルパス」として渡す。 consultant-usage.md の `## dispatch で渡すものと返すもの` に書く

## 検査スクリプト

Task 1 の Step 1 で、実行者のスクラッチパッドに `check_f100.py` として保存する (コミットしない)。 実行は `python -I <スクラッチパッド>/check_f100.py <worktree のルート> <group>`。 `<group>` は `new` / `agents` / `rules` / `all`。

```python
import sys, re, pathlib, subprocess

root = pathlib.Path(sys.argv[1]); group = sys.argv[2]
fails = []

def ok(cond, msg):
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails.append(msg)

def read(p):
    f = root / p
    return f.read_text(encoding="utf-8").replace("\r\n", "\n") if f.exists() else ""

def front(p):
    t = read(p)
    m = re.match(r"---\n(.*?)\n---\n", t, re.S)
    if not m:
        return {}, t
    d = {}
    for line in m.group(1).splitlines():
        k, _, v = line.partition(":")
        d[k.strip()] = v.strip()
    return d, t[m.end():]

def no_advisor(p):
    ok("advisor" not in read(p).lower(), f"{p}: advisor という語がない")

def body_without_title(body):
    lines = body.lstrip("\n").split("\n")
    return "\n".join(lines[1:]) if lines and lines[0].startswith("# ") else body

A = ".claude/agents/"

if group in ("new", "all"):
    c, cb = front(A + "consultant.md")
    f, fb = front(A + "consultant-fallback.md")
    ok(c.get("model") == "fable" and c.get("effort") == "high", "C1 consultant.md は fable / high")
    ok(f.get("model") == "opus" and f.get("effort") == "xhigh", "C1 consultant-fallback.md は opus / xhigh")
    ok(c.get("tools") == "Read, Glob, Grep" and f.get("tools") == "Read, Glob, Grep", "C1 tools は Read, Glob, Grep だけ")
    ok(c.get("name") == "consultant" and f.get("name") == "consultant-fallback", "C1 name")
    for d, n in ((c, "consultant"), (f, "consultant-fallback")):
        ok("オーケストレーター" in d.get("description", "") and "自動委譲" in d.get("description", ""), f"C1 {n} の description")
    ok("失敗" in f.get("description", ""), "C1 consultant-fallback の description が失敗したときだけ使うことを示す")
    ok(cb.strip() != "" and body_without_title(cb) == body_without_title(fb), "C1 2 つの本文が見出しの行を除いて同じ")
    for mark in ("RECOMMENDATION", "WRITING_POLICY", "REQUIREMENT_ISSUES", "NO_RECOMMENDATION"):
        ok(mark in cb, f"consultant.md に出力の目印 {mark}")
    u = read("docs/rules/consultant-usage.md")
    ok(u != "", "C11 consultant-usage.md がある")
    for h in ("相談の数え方", "model と effort", "dispatch で渡すものと返すもの", "dispatch の失敗", "執筆方針の相談",
              "設計ステージのエスカレーション", "実装ステージのエスカレーション", "implementer の行き詰まり",
              "escalation-implementer", "code-reviewer の判定不能", "人間への質問", "エスカレーションの報告"):
        ok(re.search(r"^## " + re.escape(h), u, re.M) is not None, f"consultant-usage.md の節 {h}")
    ok("NEEDS_CONSULT" in u, "consultant-usage.md が NEEDS_CONSULT を定める")
    for p in (A + "consultant.md", A + "consultant-fallback.md", "docs/rules/consultant-usage.md"):
        no_advisor(p)

if group in ("agents", "all"):
    sw, _ = front(A + "spec-writer.md")
    sr, _ = front(A + "spec-reviewer.md")
    ok(sw.get("tools") == "Read, Glob, Grep, Write, Edit" and sw.get("model") == "opus" and sw.get("effort") == "high", "C11/C17 spec-writer.md の frontmatter")
    ok(sr.get("tools") == "Read, Glob, Grep" and sr.get("model") == "opus" and sr.get("effort") == "xhigh", "C11/C17 spec-reviewer.md の frontmatter")
    for n in ("implementer", "escalation-implementer", "code-reviewer"):
        d, _ = front(A + n + ".md")
        ok("tools" not in d, f"C11 {n}.md に tools の行を加えていない")
    for n in ("spec-writer", "spec-reviewer", "implementer", "escalation-implementer", "code-reviewer"):
        no_advisor(A + n + ".md")
    ok("NEEDS_CONSULT" in read(A + "implementer.md") and "consultant-usage.md" in read(A + "implementer.md"), "C6 implementer.md が NEEDS_CONSULT と consultant-usage.md を示す")
    ok("consultant-usage.md" in read(A + "code-reviewer.md"), "C8 code-reviewer.md が consultant-usage.md を示す")
    ok("consultant" not in read(A + "escalation-implementer.md"), "C7 escalation-implementer.md に相談の手順がない")
    ok("consultant" in read(A + "spec-writer.md"), "C9 spec-writer.md が執筆方針を受け取ることを示す")

if group in ("rules", "all"):
    ok(not (root / "docs/rules/advisor-usage.md").exists(), "C11 advisor-usage.md がない")
    targets = [p for p in (root / "docs/rules").rglob("*.md")] + [root / "CLAUDE.md"]
    targets += [p for p in (root / ".claude").rglob("*") if p.is_file() and "worktrees" not in p.relative_to(root / ".claude").parts]
    for p in targets:
        if "advisor" in p.read_text(encoding="utf-8", errors="replace").lower():
            ok(False, f"C11 {p.relative_to(root)} に advisor が残っている")
    ok(True, "C11 docs/rules・.claude・CLAUDE.md の advisor の検索を終えた")
    cl = read("CLAUDE.md")
    ok(re.search(r"spec-writer\) 系.*effort: \"high\"", cl) is not None, "C17 CLAUDE.md の spec-writer は high")
    ok(re.search(r"spec-reviewer\) 系.*effort: \"xhigh\"", cl) is not None, "C17 CLAUDE.md の spec-reviewer は xhigh")
    ok(re.search(r"consultant\b(?!-).*\"fable\".*\"high\"", cl) is not None, "C11 CLAUDE.md に consultant (fable / high) の行")
    ok(re.search(r"consultant-fallback.*\"opus\".*\"xhigh\"", cl) is not None, "C11 CLAUDE.md に consultant-fallback (opus / xhigh) の行")
    ok("docs/rules/consultant-usage.md" in cl, "C11 CLAUDE.md が consultant-usage.md を指す")
    w2 = read("docs/rules/workflow-2-implementation-stage.md")
    sec = w2.split("## サブエージェントの dispatch", 1)[1].split("\n## ", 1)[0]
    rows = re.findall(r"^\| `([a-z-]+)` \| `([a-z0-9]+)` \| `([a-z]+)` \|", sec, re.M)
    names = [r[0] for r in rows]
    ok("consultant" in names and "consultant-fallback" in names, "C5 workflow-2 の表に consultant と consultant-fallback")
    for n, model, effort in rows:
        d, _ = front(A + n + ".md")
        ok(d.get("model") == model and d.get("effort") == effort, f"C14/C17 workflow-2 の表の {n} が frontmatter と一致")
    ok(re.search(rf"この {len(rows)} つは", sec) is not None, f"C14 workflow-2 の数の記述が表の行の数 {len(rows)} と一致")
    for p in ("docs/rules/workflow-1-design-stage.md", "docs/rules/workflow-2-implementation-stage.md", "docs/rules/subagent-dispatch.md"):
        ok("consultant-usage.md" in read(p), f"{p} が consultant-usage.md を参照する")

if group == "all":
    out = subprocess.run(["git", "-C", str(root), "diff", "--name-only", "origin/main...HEAD"], capture_output=True, text=True).stdout.split()
    bad = [p for p in out if p.startswith(("docs/thoughts/", "docs/superpowers/specs/")) or (p.startswith("docs/superpowers/plans/") and p != "docs/superpowers/plans/2026-12-20-consultant-agent.md")]
    ok(not bad, f"C12 過去の記録を変えていない {bad}")
    changed = [p for p in out if p.endswith(".md") and (root / p).exists()]
    for p in changed:
        for link in re.findall(r"\]\(([^)\s#]+)(?:#[^)]*)?\)", read(p)):
            if link.startswith(("http://", "https://", "mailto:")):
                continue
            ok((root / p).parent.joinpath(link).resolve().exists(), f"リンク {p} -> {link}")

print("RESULT: " + ("PASS" if not fails else f"FAIL ({len(fails)})"))
```

## レビューで確かめる検証項目

機械的に確かめられない次の項目は、タスクレビュー (担当のタスク) と最終ブランチレビュー (全部) が、f100 の `## 検証項目` の文面と照らして読んで確かめる: C2、C3、C4、C5 (相談の回数と「唯一の条件」の文)、C6、C7 (consultant-usage.md 側)、C8、C9、C10、C13、C14 (workflow-1 の 33・73 行と、consultant を並べないこと)、C15、C16。 境界を持つ項目は、境界の両側の扱いが文で読み取れることを確かめる。

## Review Focus

1. 2 つの定義ファイルで、本文が食い違ったまま片方だけ直される (検査スクリプトの本文一致で捕らえる。 Task 1)
2. workflow-1・workflow-2 に残った「advisor の 3 状態」の名残の文が、consultant-usage.md と違う回数や失敗時の扱いを述べる (Task 3 のレビューで両者を突き合わせる)
3. 相対リンクの切れ (advisor-usage.md への旧リンク、新しい consultant-usage.md へのリンクの階層違い。 検査スクリプトの `all` で捕らえる)
4. 執筆方針の相談の失敗 (方針なしで進める) と、ほかの相談の失敗 (人間に質問する) の書き分けの取り違え (C3・C16。 Task 1 と Task 3 のレビュー)
5. `NEEDS_CONSULT` の目印が implementer.md と consultant-usage.md で違う語になる (検査スクリプトで両方に同じ語があることを捕らえる。 Task 1・Task 2)

---

### Task 1: consultant の定義 2 つと consultant-usage.md を作る

**Files:**
- Create: `.claude/agents/consultant.md`
- Create: `.claude/agents/consultant-fallback.md`
- Create: `docs/rules/consultant-usage.md`

**Interfaces:**
- Produces: エージェント名 `consultant` / `consultant-fallback`。 出力の目印 `RECOMMENDATION` / `WRITING_POLICY` / `REQUIREMENT_ISSUES` / `NO_RECOMMENDATION`。 行き詰まりの目印 `NEEDS_CONSULT`。 規約のパス `docs/rules/consultant-usage.md` と、その節の見出し (「実装計画で決めること への回答」の 1)

- [ ] **Step 1: 検査スクリプトを保存する。** 上の `## 検査スクリプト` のコードを、実行者のスクラッチパッドに `check_f100.py` として保存する
- [ ] **Step 2: 失敗を確かめる。** `python -I <スクラッチパッド>/check_f100.py <worktree のルート> new` を実行し、`FAIL` の行が出て最後の行が `RESULT: FAIL (...)` であることを確かめる
- [ ] **Step 3: 3 つのファイルを書く。** consultant.md は f100 の `### consultant の定義`・`### dispatch で渡すものと返すもの`・`### 執筆方針の相談` の consultant 側の振る舞いと、出力形式 (回答 2) を書く。 consultant-fallback.md は回答 3 のとおり。 consultant-usage.md は回答 1 の節の構成で、各節に f100 の対応する節の全項目を書く。 回答 4 の `NEEDS_CONSULT` と回答 8 の Issue の渡し方も書く
- [ ] **Step 4: 通ることを確かめる。** 同じコマンドで、全行が `PASS`、最後の行が `RESULT: PASS`
- [ ] **Step 5: コミットする。** `git add .claude/agents/consultant.md .claude/agents/consultant-fallback.md docs/rules/consultant-usage.md` のあと `git commit -m "docs: 相談役 consultant の定義と使い方の規約を加える (#210)"`

### Task 2: エージェント定義 5 つを直す

**Files:**
- Modify: `.claude/agents/spec-writer.md`、`.claude/agents/spec-reviewer.md`、`.claude/agents/implementer.md`、`.claude/agents/escalation-implementer.md`、`.claude/agents/code-reviewer.md`

**Interfaces:**
- Consumes: Task 1 の `docs/rules/consultant-usage.md` (各定義からは `../../docs/rules/consultant-usage.md` でリンクする) と `NEEDS_CONSULT`

- [ ] **Step 1: 失敗を確かめる。** `python -I <スクラッチパッド>/check_f100.py <worktree のルート> agents` で `RESULT: FAIL (...)`
- [ ] **Step 2: 5 つを直す。** f100 の `### 対象ファイル` の 5 行のとおり。 spec-writer.md は `### spec-writer` の全項目 (`## 入力` に執筆方針、`## 守ること` に方針と一次資料の扱い・自己検証の経路、`## 完了報告` に食い違った点と自己検証の結果) と effort `high`。 spec-reviewer.md は `### spec-reviewer` の 2 項目と effort `xhigh`。 implementer.md は `### implementer の行き詰まり` の要点 (定義、数えない 3 つ、0 に戻す、`NEEDS_CONSULT` の報告、上限 2 回と単位、食い違いの報告、上限後の `BLOCKED`) と consultant-usage.md へのリンク。 escalation-implementer.md は 20 行を除くだけ。 code-reviewer.md は `### code-reviewer の判定不能` の要点と consultant-usage.md へのリンク
- [ ] **Step 3: 通ることを確かめる。** 同じコマンドで `RESULT: PASS`
- [ ] **Step 4: コミットする。** 5 ファイルを `git add` し、`git commit -m "docs: エージェント定義を consultant の相談の手順に合わせる (#210)"`

### Task 3: workflow-1・workflow-2・subagent-dispatch.md・CLAUDE.md を直し、advisor-usage.md を消す

**Files:**
- Modify: `docs/rules/workflow-1-design-stage.md`、`docs/rules/workflow-2-implementation-stage.md`、`docs/rules/subagent-dispatch.md`、`CLAUDE.md`
- Delete: `docs/rules/advisor-usage.md`

**Interfaces:**
- Consumes: Task 1 の consultant-usage.md の節の見出し (リンクのアンカーに使うなら、見出しの文字列と合わせる)

- [ ] **Step 1: 失敗を確かめる。** `python -I <スクラッチパッド>/check_f100.py <worktree のルート> rules` で `RESULT: FAIL (...)`
- [ ] **Step 2: 4 つを直し、1 つを消す。** f100 の `### 対象ファイル` の該当の 5 行と、回答 5 の配置のとおり。 workflow-2 の表には `consultant` (`fable` / `high`) と `consultant-fallback` (`opus` / `xhigh`) の行を加え、`spec-writer` の行を `high` にし、表の下の文を「この 6 つは dispatch 時に `model` も `effort` も渡さない」の趣旨にして、理由づけを「管理箇所を 1 つにするため」に直す (`Agent` ツールで `effort` を指定できるようになったことを踏まえる)。 `git rm docs/rules/advisor-usage.md`
- [ ] **Step 3: 通ることを確かめる。** `python -I <スクラッチパッド>/check_f100.py <worktree のルート> all` で全行 `PASS`、`RESULT: PASS`
- [ ] **Step 4: コミットする。** 4 ファイルを `git add` し (削除は Step 2 の `git rm` で済み)、`git commit -m "docs: 規約と CLAUDE.md の相談先を consultant に置き換える (#210)"`
