# code-reviewer の目印の定めの食い違い (f103) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Issue #215 (f103) の V1〜V4 を満たすよう、consultant-usage.md・code-reviewer.md・workflow-2 の文面を直す。

**Architecture:** Markdown だけの変更。 相談の前と後で返す目印を 2 ファイルで同じ文で定め、workflow-2 の手順 3・手順 5 の箇条を正本への参照だけにする。 文面は本計画で literal に決め、検査スクリプトが「base に決めた置き換えだけを当てた内容」と一致することを確かめる。 文の意味はレビューで確かめる。

**Tech Stack:** Markdown、Python (検査スクリプト)

**Spec:** `docs/superpowers/specs/2026-12-20-f103-reviewer-marker-precedence.md` (design doc: `docs/superpowers/specs/2026-12-20-reviewer-marker-precedence-design.md`)

## Global Constraints

- 書く内容は f103 の `## 実装範囲` が正本。 f103 にない規則を足さない
- 変更するファイルは 3 つだけ: `docs/rules/consultant-usage.md`、`.claude/agents/code-reviewer.md`、`docs/rules/workflow-2-implementation-stage.md`
- 3 ファイルとも、下の「決めた文面」の置き換えのほかは 1 字も変えない。 改行コード (CRLF) を保つ
- 相談の結果を受け取った後に `UNDECIDABLE` と `NEEDS_CONTEXT` の両方の条件に当たるときの優先と、`NEEDS_CONTEXT` の回数の上限は定めない
- 節の名前 `## code-reviewer の判定不能`、相談の上限、相談の場面を変えない

## 実装計画で決めること への回答

1. **加える文の文言と位置**: 「情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す」(consultant-usage.md 90 行、code-reviewer.md 20 行) を「相談の結果を受け取る前に情報を補い、なお決められなければ `NEEDS_CONSULT` を返す」に置き換える (限定の語)。 `UNDECIDABLE` を返すことは、相談の後の文 (consultant-usage.md 92 行、code-reviewer.md 22 行) の末尾に足す。 相談の後の扱いを 1 か所に集めるためである。 足す文は 2 ファイルで同じにする
2. **相談の数え方への言及**: 含めない。 「受け取った後」の読み方は `## 相談の数え方` と 97 行から導け、手順は変わらないため、足す文を短く保つ
3. **workflow-2 の箇条の文言**: 主語の限定「(task reviewer / scoped re-review)」は手順 3 に残す。 手順 3 と手順 5 の箇条を区別するためで、扱いではない
4. **補った後もなお情報が足りない場合の書き方**: 「補った後もなお情報が足りない場合の扱いは、ここでは定めない」と書く。 `UNDECIDABLE` 側にも `NEEDS_CONTEXT` 側にも読めないようにするためである
5. **検証の手段と期待値**: 下の検査スクリプトで V2・V3・V4 と、V1 の文面の一致を確かめ、すべて `PASS` と `RESULT: PASS` を期待値とする。 V1 の意味 (相談の前後の境界、補った後も足りない場合を定めないこと、2 ファイルが同じ意味であること) はタスクレビュー (手順 5 の観点を含む) で読んで確かめる

## 決めた文面

置き換え元はいずれも base (393a0af) に 1 つだけある。

- consultant-usage.md と code-reviewer.md の両方で、次の部分を置き換える
  - 元: `情報を補った後もなお決められなければ ` + "`NEEDS_CONSULT`" + ` を返す`
  - 新: `相談の結果を受け取る前に情報を補い、なお決められなければ ` + "`NEEDS_CONSULT`" + ` を返す`
- 相談の後の文の末尾 (consultant-usage.md は「- 相談の結果を受け取った後は `NEEDS_CONSULT` を返さない。 決められなければ `UNDECIDABLE` を返す」、code-reviewer.md は「相談の結果を受け取った後は `NEEDS_CONSULT` を返さず、決められなければ `UNDECIDABLE` を返す」) の直後に、次をそのまま足す (行は増やさない)

```text
。 相談の結果を受け取った後に情報を補い、足りない情報がなくなったうえでなお決められない場合も `UNDECIDABLE` を返す。 補った後もなお情報が足りない場合の扱いは、ここでは定めない。 情報を補って決められたときは、相談の前後を問わず、目印を付けずに判定を返す
```

- workflow-2 の 2 つの箇条を、それぞれ次の 1 行に置き換える (行頭の空白 3 つを保つ)

```text
   - `code-reviewer` (task reviewer / scoped re-review) から目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) の報告を受けたときは、[consultant-usage.md](consultant-usage.md) の `## code-reviewer の判定不能` に従う
   - `code-reviewer` から目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) の報告を受けたときは、[consultant-usage.md](consultant-usage.md) の `## code-reviewer の判定不能` に従う
```

1 行目は手順 3 の「`code-reviewer` (task reviewer / scoped re-review) から目印 (…) の報告を受けたときは、」で始まる箇条 (91 行)、2 行目は手順 5 の「`code-reviewer` から目印 (…) の報告を受けたときは、」で始まる箇条 (108 行) を置き換える。

## Review Focus

- 相談の後に情報を補い、決められたとき: 目印なしの判定を返すと読めること (「補った後は必ず `UNDECIDABLE`」と読めない)
- 相談の前に `NEEDS_CONTEXT` を受け、新しい `Agent` で起動し直した場合: 相談の前の側 (`NEEDS_CONSULT` を返せる) に入ると、既存の `## 相談の数え方` から読めること
- 補った後もなお情報が足りない場合: `UNDECIDABLE` にも `NEEDS_CONTEXT` 優先にも読めないこと
- workflow-2 だけを読むオーケストレーター: 参照先の節名が実在し、扱いを正本で見つけられること
- code-reviewer.md の「本ファイルは独自の判定を持たない」と、足した文が正本と同じ意味であること

## 検査スクリプト

使い方: `python -I check_f103.py <worktree root> 393a0af`。 スクリプトはスクラッチパッドに置き、リポジトリには入れない。

```python
"""f103 (Issue #215) の検査。 使い方: python -I check_f103.py <worktree root> <base rev>"""
import subprocess, sys

root, base = sys.argv[1], sys.argv[2]
OK = []

def check(name, cond):
    OK.append(cond)
    print(("PASS " if cond else "FAIL ") + name)

def git(*a):
    return subprocess.run(["git", "-C", root, *a], capture_output=True, text=True, encoding="utf-8", check=True).stdout

def at_base(path):
    return git("show", f"{base}:{path}").replace("\r\n", "\n")

def now(path):
    return open(f"{root}/{path}", encoding="utf-8", newline="").read()

USAGE = "docs/rules/consultant-usage.md"
CR = ".claude/agents/code-reviewer.md"
WF2 = "docs/rules/workflow-2-implementation-stage.md"

OLD_PRE = "情報を補った後もなお決められなければ `NEEDS_CONSULT` を返す"
NEW_PRE = "相談の結果を受け取る前に情報を補い、なお決められなければ `NEEDS_CONSULT` を返す"
ADD = ("。 相談の結果を受け取った後に情報を補い、足りない情報がなくなったうえでなお決められない場合も `UNDECIDABLE` を返す。"
       " 補った後もなお情報が足りない場合の扱いは、ここでは定めない。"
       " 情報を補って決められたときは、相談の前後を問わず、目印を付けずに判定を返す")
OLD_POST_USAGE = "- 相談の結果を受け取った後は `NEEDS_CONSULT` を返さない。 決められなければ `UNDECIDABLE` を返す"
OLD_POST_CR = "相談の結果を受け取った後は `NEEDS_CONSULT` を返さず、決められなければ `UNDECIDABLE` を返す"
REF = " の報告を受けたときは、[consultant-usage.md](consultant-usage.md) の `## code-reviewer の判定不能` に従う"
MARKS = "目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`)"
WF2_P3 = f"   - `code-reviewer` (task reviewer / scoped re-review) から{MARKS}"
WF2_P5 = f"   - `code-reviewer` から{MARKS}"

def replace_once(text, old, new, label):
    n = text.count(old)
    check(f"base に置き換え元が 1 つ: {label}", n == 1)
    return text.replace(old, new)

def replace_line(text, prefix, new_line, label):
    lines = text.split("\n")
    hits = [i for i, l in enumerate(lines) if l.startswith(prefix + " の報告を受けたときは、")]
    check(f"base に置き換え元の箇条が 1 つ: {label}", len(hits) == 1)
    for i in hits:
        lines[i] = new_line
    return "\n".join(lines)

# 期待する内容 = base に決めた置き換えだけを当てたもの (V1・V2・V4)
exp_usage = at_base(USAGE)
exp_usage = replace_once(exp_usage, OLD_PRE, NEW_PRE, "usage 相談の前")
exp_usage = replace_once(exp_usage, OLD_POST_USAGE, OLD_POST_USAGE + ADD, "usage 相談の後")
exp_cr = at_base(CR)
exp_cr = replace_once(exp_cr, OLD_PRE, NEW_PRE, "code-reviewer 相談の前")
exp_cr = replace_once(exp_cr, OLD_POST_CR, OLD_POST_CR + ADD, "code-reviewer 相談の後")
exp_wf2 = at_base(WF2)
exp_wf2 = replace_line(exp_wf2, WF2_P3, WF2_P3 + REF, "workflow-2 手順 3")
exp_wf2 = replace_line(exp_wf2, WF2_P5, WF2_P5 + REF, "workflow-2 手順 5")

for path, exp in [(USAGE, exp_usage), (CR, exp_cr), (WF2, exp_wf2)]:
    raw = now(path)
    check(f"改行コードが CRLF のまま: {path}", "\r\n" in raw and "\n" not in raw.replace("\r\n", ""))
    check(f"内容が決めた置き換えだけを当てたものと同じ: {path}", raw.replace("\r\n", "\n") == exp)

# V2: 手順 3・手順 5 の箇条に扱いが残っていない
wf2 = now(WF2).replace("\r\n", "\n").split("\n")
for prefix, label in [(WF2_P3, "手順 3"), (WF2_P5, "手順 5")]:
    hit = [l for l in wf2 if l.startswith(prefix + " の報告を受けたときは、")]
    check(f"V2 {label} の箇条が 1 つで参照だけ", len(hit) == 1 and hit[0] == prefix + REF)

# V3: 削った定めが正本に残る
usage = now(USAGE).replace("\r\n", "\n")
for s in ["推奨案と理由を `SendMessage` で同じ `code-reviewer` に渡す",
          "- `UNDECIDABLE`: 人間に質問する",
          "consultant に相談せずに、足りない情報を補って `code-reviewer` を dispatch し直す",
          "`NEEDS_CONSULT` の相談の後に `NEEDS_CONTEXT` を受けたときは、`SendMessage` で同じ `code-reviewer` に情報を補う",
          "先頭行が目印でなく、判定も返していない報告を受けたときは",
          "目印の報告はレビューの完了ではない",
          "修正ループのラウンドを消費せず",
          "は判定であり、目印を付けない"]:
    check(f"V3 正本に残る: {s[:30]}", s in usage)

# V4: 変更したファイルの範囲
changed = [l for l in git("diff", "--name-only", f"{base}...HEAD").split("\n") if l]
dirty = [l[3:] for l in git("status", "--porcelain").split("\n") if l]
allowed = {USAGE, CR, WF2}
others = [p for p in changed + dirty if p not in allowed and not p.startswith("docs/superpowers/plans/")]
check("V4 対象の 3 ファイルと plans のほかに変更がない", others == [])
plans_mod = [l for l in git("diff", "--name-status", f"{base}...HEAD", "--", "docs/superpowers/plans/").split("\n") if l and not l.startswith("A")]
check("V4 既存の plans を変えていない", plans_mod == [])

print("RESULT: " + ("PASS" if all(OK) else f"FAIL ({OK.count(False)})"))
sys.exit(0 if all(OK) else 1)
```

---

### Task 1: 目印の定めを直し、workflow-2 の箇条を参照だけにする

**Files:**
- Modify: `docs/rules/consultant-usage.md`
- Modify: `.claude/agents/code-reviewer.md`
- Modify: `docs/rules/workflow-2-implementation-stage.md`

**Interfaces:**
- Consumes: なし
- Produces: なし

- [ ] **Step 1: 検査を実行して失敗を確かめる (RED)**

Run: `python -I check_f103.py <worktree root> 393a0af`
Expected: `FAIL` が 5 件 (3 ファイルの「内容が決めた置き換えだけを当てたものと同じ」、V2 の手順 3・手順 5) で、`RESULT: FAIL (5)`

- [ ] **Step 2: 「決めた文面」のとおりに 3 ファイルを直す**

置き換えのほかは変えず、CRLF を保つ。

- [ ] **Step 3: 検査を実行して通ることを確かめる (GREEN)**

Run: `python -I check_f103.py <worktree root> 393a0af`
Expected: すべて `PASS`、`RESULT: PASS`

- [ ] **Step 4: コミット**

3 ファイルだけをコミットする。 メッセージは `docs: code-reviewer の目印の定めの食い違いを直し workflow-2 の書き写しをなくす (#215)`
