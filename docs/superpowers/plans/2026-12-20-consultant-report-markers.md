# consultant の相談の報告の目印 (f101) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Issue #212 (f101) の V1〜V9 を満たすよう、規約文書とエージェント定義を直す。

**Architecture:** Markdown だけの変更。 code-reviewer の 3 つの目印の正本は `docs/rules/consultant-usage.md` の `## code-reviewer の判定不能` に置き、`.claude/agents/code-reviewer.md` は同じ目印を持ち、workflow-2 の手順 3・手順 5 は正本を参照する。 機械的に確かめられる項目は検査スクリプトで、文の意味はレビューで確かめる。

**Tech Stack:** Markdown、Python (検査スクリプト)

**Spec:** `docs/superpowers/specs/2026-12-20-f101-consultant-report-markers.md` (design doc: `docs/superpowers/specs/2026-12-20-consultant-report-markers-design.md`)

## Global Constraints

- 書く内容は f101 の `## 実装範囲` の各節が正本。 節の各項目を規約の文として漏れなく書き、f101 にない規則を足さない
- 変更するファイルは 5 つだけ: `docs/rules/consultant-usage.md`、`docs/rules/workflow-2-implementation-stage.md`、`.claude/agents/spec-writer.md`、`.claude/agents/code-reviewer.md`、`.claude/agents/consultant.md`。 `.claude/agents/consultant-fallback.md` は変えない
- 目印の語は `NEEDS_CONSULT`、`UNDECIDABLE`、`NEEDS_CONTEXT` の 3 つ。 先頭行は目印の語だけとし、1 つの報告に 1 つ
- 節の名前 `## code-reviewer の判定不能` と `## implementer の行き詰まり`、consultant-usage.md のほかの見出し、`## 目的と対象` の 2 文目 (5 つの場面の列挙) を変えない
- 相談の上限 (implementer 2 回、code-reviewer 1 回、判断点ごとに 1 回、設計 1 件につき 1 回) を変えない
- 規約は日本語で書く。 識別子・ファイル名・目印は英語。 既存の書式と改行コードを保つ
- consultant.md と consultant-fallback.md の本文は最初の見出しの行を除いて同じに保つ (f101 は本文を変えない)

## 実装計画で決めること への回答

1. **各ファイルの文面と配置**
   - consultant-usage.md `## code-reviewer の判定不能`: 箇条を次の順に組み直す。 (1) 判定の代わりに返す 3 つの目印と、先頭行に続けて書く項目 (2) 1 つの報告に 1 つ、判定には付けない (3) `NEEDS_CONSULT` と `NEEDS_CONTEXT` の両方に当たるときは `NEEDS_CONTEXT` (4) 一部の項目を確かめられなかった判定は目印なし、`NEEDS_CONTEXT` は判定そのものを返せないときだけ (5) 相談の後は `NEEDS_CONSULT` を返さず `UNDECIDABLE` (6) 推奨案が一次資料と食い違うときは目印を返さず一次資料で判定 (7) オーケストレーターの目印ごとの扱い (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`、相談の後の `NEEDS_CONTEXT` は `SendMessage`) (8) 目印も判定もない報告は `SendMessage` で返し直させる (9) 目印の報告はレビューの完了ではなく、修正ループのラウンドもレビューの失敗も消費しない (10) 上限は 1 回のまま。 既存の箇条の内容 (consultant-fallback に回す、人間に質問する、`## 人間への質問`) は残す
   - code-reviewer.md: `## 守ること` の 1 つ目の箇条を「返すのは判定と指摘、または下の目印の報告のみとする」の形にし、判定不能の箇条の下の子箇条を目印に合わせて組み直す。 「本ファイルは独自の判定を持たない」と consultant-usage.md へのリンクは残す
   - workflow-2 手順 3: 「実装タスクの dispatch は `subagent_type: implementer`」の箇条の後に implementer の dispatch プロンプトの箇条を、task reviewer と scoped re-review の箇条の後に code-reviewer の dispatch プロンプトの箇条を足す。 判定不能の箇条 (「`code-reviewer` (task reviewer / scoped re-review) から判定不能の報告を受けたときは」) を、目印で扱いを分け consultant-usage.md を参照する形に直す
   - workflow-2 手順 5: 「requesting-code-review の code-reviewer と、subagent-driven-development の最終ブランチレビューは」の箇条の後に code-reviewer の dispatch プロンプトの箇条を足し (実装タスクが 1 件のときのまとめたタスクレビューも含む)、判定不能の箇条を手順 3 と同じ形に直す
   - workflow-2 手順 2: 差し戻しの「未付与経路のうち feature doc を修正する経路 … で修正する」の子箇条に、`spec-writer` に渡すものは spec-writer.md の `## 入力` の差し戻しの段落のとおりとする参照を足す
   - spec-writer.md `## 入力`: feature-id の振り直しの段落の後に、差し戻しの修正の段落 (受け取る 3 つ、方針は渡されないこと、変更してよい範囲の限定) を足す。 `## 守ること` の自己検証の箇条に差し戻しの経路を足す
2. **spec-writer.md の括弧書き (41 行)**: 差し戻しの修正を並べる。 方針が渡されない場面の列挙を 1 か所で読めるようにするため
3. **dispatch プロンプトの文言**: 目印の意味は書き写さず、code-reviewer.md / consultant-usage.md と implementer.md を参照させる。 workflow-2 に書く要件は次のとおり
   - code-reviewer: 判定を決められないときなどは、判定の代わりに code-reviewer.md の定める目印 (`NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT`) を先頭行にした報告を返してよく、その報告はテンプレートが求める判定の書式に代わること
   - implementer: 行き詰まったときは `NEEDS_CONSULT` を報告の状態として使うこと (定義は implementer.md と consultant-usage.md の `## implementer の行き詰まり`)。 報告ファイルを使う場合も短い応答の先頭行を `NEEDS_CONSULT` の語だけにし (`Status:` の行の中に書かない)、続けて 5 項目を短い応答に書くこと。 この定めはテンプレートの短い応答の行数の指示より優先すること。 `escalation-implementer` の dispatch には書かないこと
4. **合意要件 6 の言い換え**
   - consultant-usage.md 1 文目: 「本 doc は、規約が定める場面でオーケストレーターが相談役のサブエージェントに相談するときの扱いの正本である。」
   - consultant.md description (frontmatter なのでリンクにしない): 「consultant-usage.md が定める場面で、渡された材料と根拠のファイルを読み、推奨案と理由 (執筆方針の相談では執筆方針) を返す相談役。 オーケストレーターだけが dispatch する。 自動委譲で選ばないこと」
5. **検証の手段と期待値**: 下の検査スクリプトで機械的な項目を確かめ、すべて `PASS` と `RESULT: PASS` を期待値とする。 文の意味 (V1〜V6 の扱いと境界) はタスクレビュー (手順 5 の観点を含む) で V1〜V9 ごとに読んで確かめる

## Review Focus

- 目印の報告と、task reviewer の「⚠️ Cannot verify from diff」を含む判定の境目が、オーケストレーターとレビュアーの両方から一通りに読めるか
- 相談の後に `NEEDS_CONTEXT` が返ったとき、新しい `Agent` で起動し直さず `SendMessage` で補うことが、手順 3・手順 5 のどちらからも辿れるか
- implementer の短い応答の `NEEDS_CONSULT` と 5 項目が、superpowers のテンプレートの 15 行の指示と衝突したときに、プロンプトの定めが勝つと読めるか
- escalation-implementer の dispatch に `NEEDS_CONSULT` の指示を書かないことが、同じテンプレートを使う手順 3 の中で取り違えられないか
- 差し戻しの修正の後の仕様レビューゲートの指摘の反映が、差し戻しの経路でなく既存の経路で自己検証されると読めるか

## 検査スクリプト

保存先はスクラッチパッドの `check_f101.py`。 実行: `python -I check_f101.py <worktree の絶対パス> 739dda5`

```python
"""f101 (#212) の機械的な検査。 使い方: python -I check_f101.py <worktree root> <base sha>"""
import os
import re
import subprocess
import sys

root = sys.argv[1]
base = sys.argv[2]
results = []


def read(rel):
    with open(os.path.join(root, rel), encoding="utf-8") as f:
        return f.read().replace("\r\n", "\n")


def show_base(rel):
    out = subprocess.run(["git", "-C", root, "show", f"{base}:{rel}"], capture_output=True)
    return out.stdout.decode("utf-8").replace("\r\n", "\n")


def check(name, ok, detail=""):
    results.append((name, ok, detail))


def section(text, heading):
    m = re.search(r"^" + re.escape(heading) + r"\n(.*?)(?=^## |\Z)", text, re.S | re.M)
    return m.group(1) if m else ""


def body_without_title(text):
    parts = text.split("---\n", 2)
    body = parts[2] if len(parts) == 3 else text
    return "\n".join(l for l in body.splitlines() if not l.startswith("# "))


def description(text):
    m = re.search(r"^description: (.*)$", text, re.M)
    return m.group(1) if m else ""


usage = read("docs/rules/consultant-usage.md")
reviewer = read(".claude/agents/code-reviewer.md")
writer = read(".claude/agents/spec-writer.md")
wf2 = read("docs/rules/workflow-2-implementation-stage.md")
cons = read(".claude/agents/consultant.md")
fallback = read(".claude/agents/consultant-fallback.md")
esc = read(".claude/agents/escalation-implementer.md")

markers = ["NEEDS_CONSULT", "UNDECIDABLE", "NEEDS_CONTEXT"]
undecidable = section(usage, "## code-reviewer の判定不能")
for mk in markers:
    check(f"V3 usage 判定不能に {mk}", mk in undecidable)
    check(f"V3 code-reviewer.md に {mk}", mk in reviewer)

phrase = "判断に迷った場面で"
check("V7 usage に語なし", phrase not in usage)
check("V7 consultant.md に語なし", phrase not in cons)
check("V7 consultant-fallback.md に語なし", phrase not in fallback)
for text, label in ((cons, "consultant.md"),):
    d = description(text)
    check(f"V7 {label} description にオーケストレーターだけ", "オーケストレーターだけが dispatch する" in d)
    check(f"V7 {label} description に自動委譲で選ばない", "自動委譲で選ばないこと" in d)
check("V7 本文が見出しを除いて同じ", body_without_title(cons) == body_without_title(fallback))

second = "相談するのは、本 doc が定める場面 (`## 執筆方針の相談`、`## 設計ステージのエスカレーション`、`## 実装ステージのエスカレーション`、`## implementer の行き詰まり`、`## code-reviewer の判定不能`) である。"
check("V9 目的と対象の 2 文目が変わらない", second in section(usage, "## 目的と対象"))
check("V9 usage の見出しが変わらない",
      re.findall(r"^## .*$", usage, re.M) == re.findall(r"^## .*$", show_base("docs/rules/consultant-usage.md"), re.M))
for cap in ("最大 2 回", "最大 1 回", "判断点ごとに consultant に 1 回", "設計 1 件につき 1 回"):
    check(f"V9 上限 {cap}", cap in usage)
check("V9 escalation-implementer.md に相談なし", "consultant" not in esc and "NEEDS_CONSULT" not in esc)

check("V8 本ファイルの `## 守ること` のとおり", "本ファイルの `## 守ること` のとおり" in writer)
check("V8 本ファイルのを伴わない語なし",
      len(re.findall(r"(?<!本ファイルの )`## 守ること` のとおり", writer)) == 0)

check("V1/V2 spec-writer.md に差し戻し", "差し戻し" in writer)
step2 = re.search(r"^2\. 計画.*?(?=^3\. 実装)", wf2, re.S | re.M)
check("V2 workflow-2 手順 2 が spec-writer.md を参照", bool(step2) and "spec-writer.md" in step2.group(0))
step3 = re.search(r"^3\. 実装.*?(?=^4\. 完了検証)", wf2, re.S | re.M)
step5 = re.search(r"^5\. コードレビュー.*?(?=^6\. )", wf2, re.S | re.M)
for m, label in ((step3, "手順 3"), (step5, "手順 5")):
    t = m.group(0) if m else ""
    check(f"V4/V5 workflow-2 {label} に目印", "目印" in t)
    check(f"V4 workflow-2 {label} が判定不能の節を参照", "`## code-reviewer の判定不能`" in t)
check("V6 workflow-2 手順 3 に NEEDS_CONSULT のプロンプト", bool(step3) and "短い応答" in step3.group(0) and "escalation-implementer" in step3.group(0))

unchanged = [
    ".claude/agents/consultant-fallback.md",
    ".claude/agents/implementer.md",
    ".claude/agents/escalation-implementer.md",
    ".claude/agents/spec-reviewer.md",
    "docs/rules/workflow-1-design-stage.md",
    "docs/rules/subagent-dispatch.md",
    "CLAUDE.md",
]
changed = subprocess.run(["git", "-C", root, "diff", "--name-status", f"{base}...HEAD"],
                         capture_output=True, text=True, encoding="utf-8").stdout.splitlines()
changed_files = {l.split("\t")[-1]: l.split("\t")[0] for l in changed if l.strip()}
for f in unchanged:
    check(f"V9 {f} を変えていない", f not in changed_files)
bad = [f for f, st in changed_files.items()
       if f.startswith("docs/thoughts/") or (f.startswith("docs/superpowers/specs/"))
       or (f.startswith("docs/superpowers/plans/") and st != "A")]
check("V9 thoughts と specs を変えていない (plans は新規だけ)", not bad, ", ".join(bad))
allowed = {
    "docs/rules/consultant-usage.md",
    "docs/rules/workflow-2-implementation-stage.md",
    ".claude/agents/spec-writer.md",
    ".claude/agents/code-reviewer.md",
    ".claude/agents/consultant.md",
}
extra = [f for f, st in changed_files.items()
         if f not in allowed and not (f.startswith("docs/superpowers/plans/") and st == "A")]
check("V9 対象ファイル以外の既存ファイルを変えていない", not extra, ", ".join(extra))

broken = []
for f in changed_files:
    if not f.endswith(".md") or not os.path.exists(os.path.join(root, f)):
        continue
    for target in re.findall(r"\]\(([^)#\s]+)(?:#[^)]*)?\)", read(f)):
        if target.startswith("http"):
            continue
        if not os.path.exists(os.path.normpath(os.path.join(root, os.path.dirname(f), target))):
            broken.append(f"{f} -> {target}")
check("相対リンクが解決する", not broken, ", ".join(broken))

fails = 0
for name, ok, detail in results:
    print(("PASS " if ok else "FAIL ") + name + (f" [{detail}]" if detail and not ok else ""))
    fails += 0 if ok else 1
print("RESULT: PASS" if fails == 0 else f"RESULT: FAIL ({fails})")
```

---

### Task 1: 目印・差し戻し・文面を規約とエージェント定義に書く

**Files:**
- Modify: `docs/rules/consultant-usage.md`、`docs/rules/workflow-2-implementation-stage.md`、`.claude/agents/spec-writer.md`、`.claude/agents/code-reviewer.md`、`.claude/agents/consultant.md`

**Interfaces:**
- Consumes: f100 で入った consultant-usage.md の節の名前、implementer.md の `NEEDS_CONSULT` の定義
- Produces: 目印 `NEEDS_CONSULT` / `UNDECIDABLE` / `NEEDS_CONTEXT` (code-reviewer)、spec-writer.md `## 入力` の差し戻しの段落

- [ ] **Step 1: 検査スクリプトを保存し、RED を確かめる**

Run: `python -I check_f101.py <worktree> 739dda5`
Expected: `RESULT: FAIL` (V3・V7・V8・V1/V2・V4/V5・V6 の行が FAIL)

- [ ] **Step 2: 5 つのファイルを「実装計画で決めること への回答」のとおりに直す**

- [ ] **Step 3: GREEN を確かめる**

Run: `python -I check_f101.py <worktree> 739dda5`
Expected: すべての行が `PASS`、最終行が `RESULT: PASS`

- [ ] **Step 4: コミット**

```
git add docs/rules/consultant-usage.md docs/rules/workflow-2-implementation-stage.md .claude/agents/spec-writer.md .claude/agents/code-reviewer.md .claude/agents/consultant.md
git commit -m "docs: code-reviewer の報告に目印を付け #210 の残課題を直す (#212)"
```
