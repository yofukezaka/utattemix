# tech-spec の Phase 3・Phase 4 の行と書き出しの手順の修正 実装計画 (f109 / #233)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `docs/tech-spec.md` の 3 行を、`CLAUDE.md` のリリース段階の表と、サンプルレートの違うトラックを混ぜられる書き出しの手順に合わせる。

**Architecture:** 文書の 3 行だけを置き換える。 コードは変えない。

**Tech Stack:** Markdown

**Spec:** `docs/superpowers/specs/2026-12-22-f109-tech-spec-phase3-and-export.md` (合意要件は `docs/superpowers/specs/2026-12-22-f0-time-lag-and-tech-spec-fixes-design.md`)

## Global Constraints

- 変えるのは `docs/tech-spec.md` の、手順 9「書き出し」、Phase 3 の行、Phase 4 の行の 3 行だけ
- spec の `### 変えないもの` に挙げた記述 (内部処理の 32-bit float、リサンプルの回数、エフェクトの実装、オーディオ設定の変更、vox-analysis の責務の「キー推定」、解析アルゴリズムの表、`CLAUDE.md`、`README.md`、`docs/spec.md`) に触れない
- 指定サンプルレートと同じトラックが「ビット単位で同じに書き出される」とは書かない

## Review Focus

なし (文書の記述だけの変更で、入力や実行時の振る舞いがない)。

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 3 か所の文言 | Task 1 に示す |
| Phase 3 の行の並び順 | 今ある 5 つの項目を先に残し、その後に、キーの自動判定、歌い出しの開始位置の自動補正、WAV書き出しの順で足す。 書き出しはほかの処理の結果を使うので最後に置く |
| 確かめる手段 | 下の表 |

| ID | 手段 | 期待値 |
| --- | --- | --- |
| K1 | `grep -nE '^- \*\*Phase [34]\*\*' docs/tech-spec.md` | Phase 3 の行に 8 つの項目がある。 Phase 4 の行に「キー差の推定」があり「キー推定」がない |
| K2 | `grep -n '^9\. \*\*書き出し\*\*' docs/tech-spec.md` と `grep -c 'ミックス後に指定サンプルレート' docs/tech-spec.md`、リサンプルの回数の箇条との目視の突き合わせ | 前者は Task 1 の文言の 1 行。 後者は 0 |
| K3 | `git diff --numstat origin/main...HEAD -- docs/tech-spec.md` と `git diff --name-only origin/main...HEAD` | `3	3	docs/tech-spec.md`。 ファイルは計画と `docs/tech-spec.md` だけ |

---

### Task 1: 3 行を直す

**Files:**
- Modify: `docs/tech-spec.md`

- [ ] **Step 1: 直す前に K1・K2 のコマンドを実行し、期待値を満たさないことを確かめる**

- [ ] **Step 2: 次の 3 行に置き換える**

手順 9 (`## レンダリングとキャッシュ`):

```markdown
9. **書き出し**：同じレンダラーで全セグメントを作り（キャッシュ再利用可）、トラックごとに指定サンプルレートへ1回だけ変換し（指定サンプルレートと同じサンプルレートのトラックは変換しない）、その後にミックスして、最後に1回だけ整数化とディザ（TPDF）を行う。
```

Phase 3 と Phase 4 の行 (`## フェーズごとの実装の要点`):

```markdown
- **Phase 3**：時間マップ、発音位置の表示と修正、拍追跡、時間伸縮、クオンタイズ層、キーの自動判定、歌い出しの開始位置の自動補正、WAV書き出し。
- **Phase 4**：分離プロセス、キー差の推定、DTW同期、オニオンスキン表示。
```

- [ ] **Step 3: K1・K2 のコマンドを実行し、期待値を満たすことを確かめる**

- [ ] **Step 4: コミットし、K3 のコマンドで確かめる**

`docs: tech-spec の Phase 3・Phase 4 の行と書き出しの手順を直す`
