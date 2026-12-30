# 公開済みの版の直しを枝から出す手順 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** main から公開できない間でも、`docs/release.md` だけを見て、公開済みの版の直し (0.1.1 など) を、タグから切った枝で出せるようにする。

**Architecture:** 文書だけを変える。 `docs/release.md` の最後に節 11 を足し、節 6 と節 9 から案内する。 節 11 は節 2〜9 との違いだけを書き、同じ手順は節の番号で指す。

**Tech Stack:** Markdown。 `git`、`gh`、PowerShell 7。

**Spec:** `docs/superpowers/specs/2026-12-30-f246-patch-release-branch.md` (Issue #510)、`docs/superpowers/specs/2026-12-30-phase4-review-fixes-design.md` の `## 合意要件` の A-7 と A-9

## Global Constraints

- 決まりは feature doc の `## 実装範囲` を正とし、すべて書く。 そこにない決まりは、下の `## 「実装計画で決めること」への答え` にあるものだけを足す
- 変えるファイルは `docs/release.md` だけ。 ワークフロー、スクリプト、ほかの文書は変えない
- 今の節 1〜10 の番号と題は変えない。 今の節への変更は、節 6 と節 9 の `### 公開の後` に案内を足すことだけ
- 書き方は今の `docs/release.md` に合わせる。 節と小見出しごとに誰が行うかを示し、コマンドには、成功したときに見えるものを添える。 です・ます体
- 例の版は、直す版を `0.1.0`、出す版を `0.1.1` とし、置き換えることを書く
- 手元のパス、アカウント名を書かない (公開リポジトリ)
- リモートを変えるコマンド (`git push`、`gh workflow run`、`gh pr create`、`gh issue close` など) を、確かめるためにこのリポジトリで実行しない

## 「実装計画で決めること」への答え

### 節の題と並び

題は `## 11. 公開済みの版の直しを、枝から出す`。 中の小見出しは次の順とする。

1. `### 使う場面`
2. `### 順番と、行う人` (表)
3. `### 作業の場所`
4. `### 直しを main に入れる`
5. `### 枝を切る`
6. `### 直しを枝に取り込む`
7. `### 枝への PR で、代わりに行うこと`
8. `### 準備の PR`
9. `### タグと公開`
10. `### 公開の後に行うこと`

`### 順番と、行う人` の表は、次の順と行う人にする。

| 順 | すること | 誰が |
| --- | --- | --- |
| 1 | 直しの Issue と、公開の準備の Issue を作る。 準備の Issue に、その版に入れる直しの Issue を並べる | 実装者 (AI) |
| 2 | 直しを main に入れる | 実装者 (AI) |
| 3 | 直す版のタグから枝を切る | 実装者 (AI) |
| 4 | 直しを枝に取り込む | 実装者 (AI) |
| 5 | 枝へ準備の PR を出す | 実装者 (AI) |
| 6 | 試しの ZIP を作り、実機で確かめる (節 4、5) | ZIP は実装者 (AI)、確認は人 |
| 7 | PR を枝にマージし、枝のそのコミットにタグを付ける (節 6) | マージは実装者 (AI)、タグは人 |
| 8 | 下書きの ZIP で短い確認をして、公開する (節 7、8) | 人 (版の比べは実装者 (AI)) |
| 9 | 変更点を main にも入れ、枝を消す | 実装者 (AI) |

### 作業ツリーの使い方

- main のチェックアウトでは枝に切り替えない。 ほかの作業と共有しているためである。 枝への PR ごとに、枝から分かれたブランチの作業ツリーを `.claude/worktrees/` (git の対象外) に作る
- Claude Code の EnterWorktree の `name` は main から分かれるので、枝への PR には使わない。 `git worktree add` で作り、EnterWorktree の `path` で入ると書く
- 手順は main の `docs/release.md` を読む。 作業ツリーの中では `git show origin/main:docs/release.md` で読める

### コマンドの形

枝を切る (作業ツリーを変えず、GitHub に直接作る)。 成功すると `[new branch]` の行が出て、最後の 2 つの値が同じになる。

```powershell
git fetch origin --tags
git ls-remote --heads origin release/0.1.1
git push origin 'v0.1.0^{commit}:refs/heads/release/0.1.1'
git fetch origin
git rev-parse 'v0.1.0^{commit}' origin/release/0.1.1
```

2 行目で何も出ないときだけ 3 行目へ進む。 何か出たら、その枝がすでにあるので、作り直さずに中身を確かめる。

取り込む。 `--no-track` は、PR のブランチの送り先が `release/0.1.1` にならないようにするためである。

```powershell
git fetch origin
git worktree add --no-track -b <PR のブランチ> .claude/worktrees/<PR のブランチ> origin/release/0.1.1
gh pr view <main への PR の番号> --json mergeCommit --jq .mergeCommit.oid
```

ここから先は、作った作業ツリーの中で実行する。

```powershell
git cherry-pick -x <main のコミット>
git log --oneline origin/release/0.1.1..HEAD
```

- 直しが 2 つ以上あるときは、main に入った順に取り込む
- 成功すると、取り込んだコミットだけが一覧に出る
- ぶつかったら、直しに要る変更だけを残す。 枝にない main の機能を持ち込まない。 `git add` の後に `git cherry-pick --continue`。 やめるときは `git cherry-pick --abort`

PR を出してマージする。 `gh pr create` は既定で main へ出すので、`--base` を必ず付ける。

```powershell
git push -u origin <PR のブランチ>
gh pr create --base release/0.1.1
gh pr view <PR の番号> --json baseRefName --jq .baseRefName
```

3 行目が `release/0.1.1` なら成功。 マージは `gh pr merge <PR の番号> --squash`。

枝を消す。 先に、枝のコミットがすべてタグに入っていることを確かめる。 1 つ目のログで何も出ないときだけ消す。

```powershell
git fetch origin --tags
git log --oneline v0.1.1..origin/release/0.1.1
```

```powershell
git push origin --delete release/0.1.1
git ls-remote --heads origin release/0.1.1
```

2 つ目の組の最後で何も出なければ成功。 何か出たコミットがあるときは、消さずに、main に入っているかを調べる。

### `release.yml` の実行と、成果物を消す案内

`### 枝への PR で、代わりに行うこと` の表の下に置く。 起動と実行の ID の見方は節 4 の `### GitHub で作る (手での実行)` を指す。

- 直しを取り込む PR の実行: 版を上げる前なので、成果物の `package` には、**公開済みの版と同じ名前の ZIP** ができる。 実機の確認には使わず、`check` の 3 つのジョブの成功を確かめたら、マージの前後を問わずすぐに消す。 消すコマンドは節 4 の `### 試しの実行の成果物を消す` を指す
- 準備の PR の実行: 節 4 の試しの実行を兼ねる。 成果物は、節 5 の実機の確認が終わってから消す
- 実行の後に PR へコミットを足したら、実行し直す。 実行のコミットと PR の先頭のコミットが同じことを、次で確かめる

```powershell
gh run view <実行の ID> --json headSha --jq .headSha
gh pr view <PR の番号> --json headRefOid --jq .headRefOid
```

### 準備の Issue を閉じる時点

準備の Issue には節 7 までの記録を書き続けるので、枝への準備の PR のマージでは閉じない。 公開の後に `CHANGELOG.md` を main へ入れる PR の本文に `Closes #<準備の Issue の番号>` を書いて閉じる。 これは「main への PR で閉じていない Issue だけを手で閉じる」という feature doc の決まりの中に収まる。

### 取り込み漏れの確かめ方

節 3 の手順 2 の確認 (Issue がすべて閉じたこと) に加えて、準備の Issue に並べた直しの Issue の 1 件ごとに、枝への PR がマージ済みであることを、次の一覧と見比べる。

```powershell
git fetch origin
git log --oneline v0.1.0..origin/release/0.1.1
```

### 変更点を main に入れたときの確かめ方

main から分かれた作業ツリーで `CHANGELOG.md` を直した後に、`git diff v0.1.1 -- CHANGELOG.md` を実行し、その版の項目が差分に出なければ、文が枝のものと同じである。 あわせて `pwsh scripts/changelog-entry.ps1 0.1.1` を節 3 のとおりに実行する。

置く場所は `## 未公開` の下で、版の新しい順。 0.2.0 を公開した後の 0.1.2 は、0.2.0 の項目の下、0.1.1 の項目の上に置く。

## Review Focus

- タグを付ける人が、main のコミットに付けてしまわない (節 6 を開いた人が、付ける前に読み替えに気づく)
- 枝への PR のつもりで main へ PR を出してしまわない
- 確認のための実行が残す、公開済みの版と同じ名前の ZIP を、配布物と取り違えない
- main に入れた直しの枝への取り込みを忘れたまま公開しない
- 0.2.0 の公開の後に 0.1.2 を出しても、`Latest` が 0.1.2 にならない

---

### Task 1: `docs/release.md` に節 11 と案内を足す

**Files:**
- Modify: `docs/release.md` (節 6、節 9 の `### 公開の後`、末尾)

- [ ] **Step 1: 足す前の確かめ**

Run: `grep -nE '^## ' docs/release.md`
Expected: `## 1.` から `## 10.` までの 10 節が出て、`## 11.` がない。 出力を控える

- [ ] **Step 2: 節 11 を書く**

feature doc の `### 使う場面`〜`### 公開の後` の決まりをすべて、上の答えの並びとコマンドで書く。 `### タグと公開` には、節 1 の表の順 4、節 6、節 9 (`PR を main にマージ` の 3 か所) の読み替え、節 8 の `Set as latest release` と「いちばん新しい版」の確認の読み替えを、節ごとに分けて書く

- [ ] **Step 3: 節 6 と節 9 に案内を足す**

- 節 6: 「タグを付けるのは、準備の PR をマージした main のコミットです。」の段落の直後 (1 つ目のコマンドの前) に、枝から出すときは枝のコミットに読み替えることと節 11 へのリンク
- 節 9 の `### 公開の後`: main から公開できないときは節 11 を見ることとリンク

リンクは `#11-公開済みの版の直しを枝から出す` の形 (GitHub の見出しの変換で `、` は消える)

- [ ] **Step 4: git のコマンドを、捨てるリポジトリで動かす**

一時フォルダに、bare のリポジトリを origin とする小さなリポジトリを作る (main、`v0.1.0` のタグ、main だけの途中の機能、main への直しのコミット)。 文書の「枝を切る」「取り込む」「取り込み漏れの一覧」「`git diff v0.1.1 -- CHANGELOG.md`」「枝を消す」のコマンドを、`gh` の行を除いて書いてあるとおりに動かす。 PR のマージは `git merge --squash` で代える。
Expected: 文書に書いた「成功すると」の結果が出る。 枝に main だけの機能が入っていない。 違えば文書を直す

- [ ] **Step 5: `gh` のコマンドを、読むだけのものは動かし、変えるものはヘルプで引数を確かめる**

`gh pr view 490 --json mergeCommit --jq .mergeCommit.oid`、`gh pr view 490 --json baseRefName --jq .baseRefName`、`gh run view 52480425423 --json headSha --jq .headSha` は動かす。 `gh pr create`、`gh pr merge`、`gh issue close` は `--help` で確かめる

- [ ] **Step 6: T1〜T6 と受け入れ条件を確かめる**

- T1・T2・T4・T6: feature doc の各項目を、節 11 の行番号と 1 つずつ対応させる
- T3: `.github/workflows/ci.yml` と `release.yml` の `on:` と照らす
- T5: `grep -nE '^## ' docs/release.md` で、節 1〜10 の行が Step 1 と同じ文で、`## 11.` が 1 つ増えている。 2 つの案内のリンク先が節 11 の見出しと合う
- `git diff --stat` に出るファイルが `docs/release.md` だけで、`git diff` の削除行 (`^-` で、`---` を除く) が 0 行

- [ ] **Step 7: コミット** `docs: 公開済みの版の直しを枝から出す手順を足す (#510)`
