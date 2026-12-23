# f172: PowerShell から動かしても下書きのテストが通るようにする (feature doc)

- 日付: 2026-12-23
- design doc: [2026-12-23-recent-list-and-release-test-design.md](2026-12-23-recent-list-and-release-test-design.md)
- 対象: `scripts/test-release-workflow.ps1`、`docs/release.md`
- 依存: なし
- Issue: #327

## 目的

公開のワークフローのテストが、PowerShell と Git Bash のどちらから動かしても同じ結果になるようにする。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 5. どちらから実行してもすべて `ok`。 偽の `gh` が先頭にないときは `NG` | `### PATH のそろえ方`、`### 変えないもの` | 対象 | W1〜W3、W5 |
| 6. `docs/release.md` の断りを消す | `### 文書` | 対象外 (文書だけ) | W4 |

## 実装範囲

### PATH のそろえ方

テストが作る `launch.sh` で、`cygpath` を呼ぶ前に `/usr/bin` を PATH に足す。 段を流すときに見つかる順は、今と同じ「偽の `gh` と `sleep` の置き場所 → `/usr/bin` → 元の PATH」にする。 `/usr/bin` には本物の `sleep` があるので、偽の置き場所を必ず先にする。

### 変えないもの

- 偽の `gh` と `sleep` が先頭にあることを確かめる条件と、違えば段を流さずに終了コード 97 で終え、その件を `NG` にする扱い
- 確かめる件 (Y1〜Y9、S1〜S7、D1〜D11) の数と中身、`release.yml`、`ci.yml`
- Git for Windows が要ること。 スクリプトの冒頭の「git と Git Bash が要る」は残す

### 文書

`docs/release.md` の `### 配布のスクリプトやワークフローを変えたとき` から、`test-release-workflow.ps1` を Git Bash で実行するという文 (かっこの中の、PowerShell からでは `NG` になるという説明を含む) を消す。 同じ段落のほかの文と、3 つのコマンドは残す。

`docs/thoughts/2026-12-23-release-docs-choices.md` は、その時点の判断の記録なので変えない。

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| W1 | `cygpath` が PATH にない PowerShell から実行すると、すべての件が `ok`、終了コードが 0 になる。 実行の前に、`Get-Command cygpath` で見つからないことを確かめる。 Git Bash から開いた PowerShell は PATH を引き継ぐので、この確認に使わない | `cygpath` が PATH にない場合とある場合 (ある場合は W2) | 5 |
| W2 | Git Bash から実行しても、すべての件が `ok`、終了コードが 0 になる | W1 と同じ | 5 |
| W3 | 偽の `gh` が先頭にないようにスクリプトを一時的に書き換えると、D1〜D11 が段を流さずに `NG` になり、終了コードが 1 になる。 本物の `gh` は呼ばれない。 書き換えた版はコミットしない | 偽の `gh` が先頭にある場合とない場合 | 5 |
| W4 | `docs/release.md` から、Git Bash で実行するという断りがなくなり、同じ段落のほかの文と 3 つのコマンドが残っている | なし | 6 |
| W5 | 確かめる件の数と中身、`release.yml`、`ci.yml` が変わっていない | なし | 5 |

## 受け入れ条件

1. `## 検証項目` の W1〜W5 をすべて満たす

## 実装計画で決めること

- `launch.sh` の PATH の行の書き方と、コメント
- W1 の、`cygpath` が PATH にない PowerShell の用意の仕方
- W3 の、一時的な書き換え方と、本物の `gh` が呼ばれていないことの確かめ方

## 範囲外

- `release.yml` と、GitHub の上のワークフローの動きの変更
- Git for Windows なしで動くようにすること
- このテストを CI で流すこと
