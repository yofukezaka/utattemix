# 新規プロジェクトの後のキーの選択のテストの修正 実装計画 (Issue #292 / f162)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** テスト `k1_key_select_is_enabled_and_shows_no_key` が、キーを選んだプロジェクトから新規プロジェクトにした後の状態を、本当に確かめるようにする。

**Architecture:** テスト 1 件だけを直す。 製品のコードとほかのテストは変えない。

**Tech Stack:** 今ある egui_kittest のテストの部品だけ

**Spec:** [f162](../specs/2026-12-22-f162-key-select-new-project-test.md)、[design doc](../specs/2026-12-22-phase3-followups-design.md)

## Global Constraints

- `crates/` の下の差分は `k1` の中だけとする。 補助の関数も増やさない
- `k1` が確かめている、起動時の状態 (選択が有効、`キーなし`) を残す

## Review Focus

製品の動作を変えないので、入力についての項目はない。 確かめるのは、直したテストが、キーが戻らない誤りと、確認で止まったままの状態の両方で失敗することである。

## 実装計画で決めること への答え

- 選ぶキーは `A minor` とし、画面の一覧から選ぶ (`choose_key`)。 マウスとキーボードの操作で選ぶので、実際の使い方と同じ経路を通る
- 待ち方は、同じファイルの `k4_opening_a_project_shows_its_key` が使う `wait_reopen` とする。 「保存しない」は、ほかのテストと同じボタンの補助の関数で押す
- K2 の誤りは、`crates/vox-core/src/session.rs` の `new_project` が作る新しいドキュメントに、前のドキュメントのキーを移す形で入れる。 リポジトリの外の写しで行う

---

### Task 1: `k1` の修正

**Files:** Modify `crates/vox-app/src/app_tests/key_select.rs` (`k1_key_select_is_enabled_and_shows_no_key` だけ)

- [ ] 起動時の確認は、今のまま残す
- [ ] `load_a` の後に `choose_key("A minor")` で選び、`key_text()` が `A minor`、`track_count()` が 1 であることを確かめる
- [ ] 「新規プロジェクト」を選び、確認の「保存しない」を押し、`wait_reopen` で待つ
- [ ] `track_count()` が 0、`key_enabled()` が真、`key_text()` が `キーなし` であることを確かめる。 失敗したときに、どの段階かが分かる文を付ける
- [ ] **K2**: 写しで上の誤りを入れると、直した `k1` が、キーの表示の確認で失敗する。 今の `k1` は、同じ誤りを入れても成功する (見落としがあったことの裏付け)
- [ ] 「保存しない」を押す行を写しで消すと、直した `k1` が失敗する
- [ ] **K3**: `git diff` で、`k1` だけが変わったことを確かめる
- [ ] コミット: `test: 新規プロジェクトの後のキーの選択を確かめる (#292)`
