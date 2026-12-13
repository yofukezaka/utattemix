# CI の高速化 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** テストの内容を変えずに、 CI (`.github/workflows/ci.yml`) の 1 回あたりの実行時間を短くする。

**Architecture:** cargo-deny をビルド済みのバイナリで入れ、 `Swatinem/rust-cache` でビルドをキャッシュし、テストのビルドを `opt-level = 1` で最適化する。 あわせて PR の古い実行を取り消し、 Markdown と `.claude/` だけの変更では CI を走らせない。

**Tech Stack:** GitHub Actions (`windows-latest`)、 `taiki-e/install-action@v2`、 `Swatinem/rust-cache@v2`、 Cargo のプロファイル

**Spec:** GitHub Issue #128 (feature doc はない。 Issue の本文が仕様の正本)

## Global Constraints

- 変更するファイルは `.github/workflows/ci.yml` と、ワークスペースの `Cargo.toml` の 2 つだけとする
- CI が実行する検査のコマンドは変えない: `cargo fmt --all -- --check`、 `cargo clippy --workspace --all-targets -- -D warnings`、 `cargo test --workspace`、 `cargo deny check licenses`
- テストのコード (`#[cfg(test)]` と `tests/`) は変えない
- cargo-deny のバージョンは現行と同じ `0.22.3` に固定する
- ランナーは `windows-latest` のまま変えない
- 新しい Rust の依存クレートは追加しない (GitHub Actions のアクションはクレートではないため ADR は不要)

## Review Focus

1. `opt-level = 1` でテストの結果が変わらないこと。 Rust の最適化は浮動小数点の結果を変えず、 `overflow-checks` と `debug-assertions` は `opt-level` と独立に dev の既定 (有効) のまま残る。 `[profile.test]` に `opt-level` 以外を書かないことで確かめる
2. main への push の実行が取り消されないこと。 `cancel-in-progress` は `pull_request` のときだけ `true` になる式にする
3. `paths-ignore` を広げても、 Rust のビルドに関わるファイル (`*.rs`、 `Cargo.toml`、 `Cargo.lock`、 `deny.toml`、 `rust-toolchain.toml`、 `.github/**`) の変更では CI が走ること。 追加するパターンは `**/*.md` と `.claude/**` の 2 つだけとする
4. rust-cache のキーにツールチェーンが反映されること。 `rustup toolchain install` の後に rust-cache を置く
5. cargo-deny のインストールが失敗したときに検査が素通りしないこと。 インストールのステップが失敗すればジョブが失敗する (`continue-on-error` を付けない)

## 実装計画で決めること への回答

- キャッシュの保存: すべてのブランチで保存する (rust-cache の既定)。 PR ブランチは main のキャッシュも読める。 Actions のキャッシュは 10 GB を超えると古いものから消えるため、保存先を絞らない
- デバッグ情報: CI だけ `CARGO_PROFILE_DEV_DEBUG=0` と `CARGO_PROFILE_TEST_DEBUG=0` を設定する。 テストの失敗時の panic のメッセージのファイル名と行番号はコンパイル時に埋め込まれるため、デバッグ情報がなくても失われない
- `opt-level = 1` は CI だけでなく手元の `cargo test` にも効く。 手元のテストも速くなるため `Cargo.toml` に置く

---

### Task 1: CI のワークフローとテストのプロファイルを変える

**Files:**
- Modify: `.github/workflows/ci.yml`
- Modify: `Cargo.toml` (ワークスペースのルート)

**Interfaces:**
- Consumes: なし
- Produces: なし (後続のタスクはない)

CI の設定にはユニットテストを書けないため、 TDD の RED の代わりに、変更前の検査の結果 (テストの件数) を記録してから変え、変更後に同じ件数であることを確かめる。

- [ ] **Step 1: 変更前のテストの件数を記録する**

Run: `cargo test --workspace 2>&1 | grep "test result:"`
Expected: すべての行が `ok` 。 passed と ignored の件数の合計を記録する (オーケストレーターが記録したベースラインは dispatch のプロンプトで渡す)

- [ ] **Step 2: `Cargo.toml` に `[profile.test]` を追加する**

```toml
[profile.test]
opt-level = 1
```

`opt-level` 以外のキーは書かない。

- [ ] **Step 3: `.github/workflows/ci.yml` を変える**

- `on.push.paths-ignore` と `on.pull_request.paths-ignore` の両方に `'**/*.md'` と `'.claude/**'` を追加する (`'docs/**'` は残す)
- ワークフローの最上位に次を追加する

```yaml
concurrency:
  group: ${{ github.workflow }}-${{ github.event.pull_request.number || github.ref }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}
```

- ジョブの `env` に `CARGO_INCREMENTAL: 0`、 `CARGO_PROFILE_DEV_DEBUG: 0`、 `CARGO_PROFILE_TEST_DEBUG: 0` を設定する
- ステップの順序を次にする: checkout → `rustup toolchain install` → `uses: Swatinem/rust-cache@v2` → `uses: taiki-e/install-action@v2` (`with: tool: cargo-deny@0.22.3`) → fmt → clippy → test → deny
- `cargo install cargo-deny --locked --version 0.22.3` のステップは削除する

- [ ] **Step 4: YAML として読めることを確かめる**

Run: `python -c "import sys,yaml; d=yaml.safe_load(open('.github/workflows/ci.yml',encoding='utf-8')); print(sorted(d.keys(), key=str)); print(d['concurrency'])"`
Expected: キーに `concurrency` と `jobs` があり、 `concurrency` の `group` と `cancel-in-progress` が Step 3 の文字列のとおり表示される (PyYAML は `on` を `True` と読むが問題ない)

- [ ] **Step 5: 手元で 4 つの検査を通す**

Run:
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace 2>&1 | grep "test result:"`
- `cargo deny check licenses`

Expected: すべて exit 0 。 `test result:` の行に `FAILED` がなく、 passed と ignored の合計が Step 1 と同じ

- [ ] **Step 6: Commit**

```bash
git add .github/workflows/ci.yml Cargo.toml
git commit -m "ci: キャッシュとビルド済みの cargo-deny とテストの最適化で CI を短くする"
```

### Task 2 (検証のみ・オーケストレーター): CI の時間を記録する

- [ ] PR を作った後の 1 回目 (キャッシュなし) と、空コミットなどで走らせた 2 回目 (キャッシュあり) の各ステップの時間を `gh run view <id> --json jobs` で取り、 Issue #128 の現状の計測値と比べて PR に記録する
- [ ] cargo-deny のインストールのステップが 30 秒以内であることを確かめる

## 範囲外

- `docs/rules/workflow-2-implementation-stage.md` の手順 8 は「`paths-ignore: docs/**` により」 CI が付かない PR を説明している。 本 Issue で `**/*.md` と `.claude/**` を加えると、この説明が実態より狭くなる。 規約文書の変更は CLAUDE.md の原則 6 により別 Issue で扱う
