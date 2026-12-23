# 時々失敗する一覧のテストの直し Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `p9_a_broken_file_starts_empty_and_save_and_open_work_as_usual` が、何度実行しても同じ結果になるようにする (#329)。

**Architecture:** テストの偽のファイル操作が、一覧のファイルへのリネームが成功した後は実際の中身を返すようにする。 テストは、書き込みの完了を待つ前と後の両方で一覧を確かめる。 製品のコードは変えない。

**Tech Stack:** Rust (vox-core のテスト)

**Spec:** [f170](../specs/2026-12-23-f170-recent-list-flaky-test.md)、[design doc](../specs/2026-12-23-recent-list-and-release-test-design.md)

## Global Constraints

- `crates/` の下で変えるのは `crates/vox-core/src/recent_projects_session_tests.rs` だけ。 その中でも、変えるのは偽のファイル操作と、このテストだけ
- 今確かめている内容 (空の一覧で始まること、保存と開くの出来事、最後の一覧) をすべて残す
- 「書き直された」は、`recent_projects.json` へのリネームが成功したとき。 ほかのファイルへのリネームと、失敗したリネームでは切り替えない
- ほかの操作は実際のファイルに対して行う
- 直す前に戻した版はコミットしない

## Review Focus

- `settings.json` へのリネームで切り替わらないこと: このテストの中で設定の書き込みが先に起きても、壊れた中身を返し続ける
- リネームの失敗: 切り替わらない
- 書き込みの完了を待った後に `poll` を呼び忘れると、取り込む前の一覧を 2 回見るだけになる

## 実装計画で決めること

| 項目 | 決定 |
| --- | --- |
| 書き直されたことを覚える方法 | 偽の操作に `replaced: AtomicBool` を持たせる。 `rename` が成功し、`to` のファイル名が一覧のファイル名なら `true` にする。 `read` は `false` の間だけ壊れた中身を返す |
| 名前とコメント | `FixedReadFs` を `BrokenUntilReplacedFs` に改める。 コメントに、ワーカーが操作ごとに読み直すので、書き直された後も壊れた中身を返すと、先に加えた項目が消えることを書く |
| 100 回と 20 回 | ビルドしたテストの実行ファイルを直接くり返し起動する。 100 回は `--exact` でこのテストだけ、20 回は lib のテスト全体。 数えるのは、出力の `test recent_projects_session_tests::p9_a_broken_file_starts_empty_and_save_and_open_work_as_usual ... ok` の行の数。 オーケストレーターが実行する |

---

### Task 1: 偽のファイル操作とテストを直す

**Files:**
- Modify/Test: `crates/vox-core/src/recent_projects_session_tests.rs`

- [ ] **Step 1: 必ず失敗する形にする (T3)**

テストの最後の `assert_eq!(recent(&rig), vec![s4, p0]);` の後に、書き込みの完了を待ち (`rig.session.wait_recent_writes_for_test()`)、`rig.session.poll()` で結果を取り込んでから、もう一度同じ一覧を確かめる行を加える。 期待値は literal の `vec![s4, p0]`。

Run: `cargo test -p vox-core --lib p9_a_broken_file` を 5 回
Expected: 5 回とも失敗し、`left` が `s4` だけになる。

- [ ] **Step 2: 偽のファイル操作を直す**

`FixedReadFs` を上の決定のとおり `BrokenUntilReplacedFs` に直す。

Run: 同じコマンドを 5 回
Expected: 5 回とも成功する。

- [ ] **Step 3: 検査してコミットする**

`cargo test -p vox-core --lib recent_projects`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` がすべて成功することを確かめ、`fix: 一覧のテストの偽のファイル操作が書き直しの後も壊れた中身を返さないようにする (#329)` でコミットする。

## 繰り返しの確認 (T2、オーケストレーター)

- [ ] このテストだけの 100 回: `ok` が 100
- [ ] vox-core の lib のテスト全体の 20 回: このテストの `ok` が 20。 ほかのテストの失敗は、直さずに PR に書く
