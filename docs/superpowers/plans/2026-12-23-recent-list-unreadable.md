# 一覧のファイルを読めないときに上書きしない Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `recent_projects.json` を一時的に読めないときに、前の項目を消さない (#334)。

**Architecture:** 読み込みを、読み出しの失敗を分けて返す内部の関数と、今の公開関数 (失敗を空の一覧にする) に分ける。 ワーカーは内部の関数を使い、`NotFound` 以外の失敗を、書き込みの失敗と同じ道 (メモリに当て、操作を残し、`Err` を返す) に流す。 画面の側 (`Session`) は変えない。

**Tech Stack:** Rust (vox-core)

**Spec:** [f171](../specs/2026-12-23-f171-recent-list-unreadable.md)、[design doc](../specs/2026-12-23-recent-list-and-release-test-design.md) の `### 一覧を更新するときの扱い`・`### 画面と保存の時期`・`### 使う人への影響と既知の性質`

## Global Constraints

- 「読めない」は、`NotFound` 以外の読み出しの失敗のすべて。 加える・消す・すべて消すで同じ扱い
- 読めないときは、一覧のファイルに書かず、一時ファイルも作らない
- 残した操作は、次に書けたときに渡した順で当て、続けて今回の操作を当てる。 その後は二度と当てない
- 自分からの再試行はしない。 失敗はログだけに残し、画面には知らせない
- 変えないもの: ファイルがない・壊れている (空のファイルを含む) ときの書き直し、新しい版に書かないこと、起動時の動き (失敗はログにも出ない)、公開関数 `read_recent_projects` の名前・引数・戻り値と動き、ファイルの形、`settings.json` の読み書き
- 既存のテストの期待値を変えない
- テストの期待値は literal で書く
- 公開の名前を足さない (`docs/glossary.md` は変えない)

## Review Focus

- 起動時に読めず空で始まり、その後も読めないまま操作し、次に読めた場合: 前の項目と残した操作の両方がそろう
- 読めない失敗と書き込みの失敗が続けて起きた場合: 残した操作の順が保たれる
- 読めない間に別の書き手がファイルを書き直した場合: その項目も残る
- 読めない間の `Clear` の後に `Add`: 前の項目は消え、後の項目だけが残る

## 実装計画で決めること

| 項目 | 決定 |
| --- | --- |
| 「読めない」を見分ける形 | 非公開の `fn load_recent_projects(dir: &Path, fs: &dyn SettingsFs) -> io::Result<RecentProjects>`。 `NotFound` は `Ok(RecentProjects::default())`、ほかの読み出しの失敗は `Err`、読めた後の判断は今と同じ。 `read_recent_projects` は `load_recent_projects(dir, fs).unwrap_or_default()` にする |
| ワーカーの分け方 | `WorkerState::handle` で、読み出しの `Err` と書き込みの `Err` を、同じ 1 つの処理 (メモリに当てる、`unsaved` に足す、`Err(RecentWriteError)`) に流す。 同じ処理を 2 回書かない |
| ログの文 | 読めないとき: `tracing::warn!(error = %error, "cannot read recent_projects.json")`。 書けないときの文は変えない。 どちらもパスを出さない |
| `RecentWriteError` の説明 | 「一覧をファイルに書けなかったこと。 ファイルを読めず、上書きを避けて書かなかった場合を含む。 原因はログに残す」。 `Display` の文は変えない (書けなかったことに変わりはない) |
| 一覧の読み出しだけを失敗させる方法 | ワーカーのテストは `settings.json` を読まないので、`FakeSettingsFs` の `read_error` を使う。 `Session` のテストは、`recent_projects.json` の読み出しだけを、切り替えのある間 `PermissionDenied` か OS エラー 32 で失敗させる偽の操作を `recent_projects_session_tests.rs` に置く |
| テストの置き場所 | U1〜U5 のワーカーの動きは `recent_projects_tests.rs`、画面の一覧と出来事 (U1・U2・U5・U6) は `recent_projects_session_tests.rs`、ログ (U6) は `logging_events_tests.rs` の今の仕組み |

---

### Task 1: 読めないときに上書きしない

**Files:**
- Modify: `crates/vox-core/src/recent_projects.rs`
- Test: `crates/vox-core/src/recent_projects_tests.rs`、`recent_projects_session_tests.rs`、`logging_events_tests.rs`

- [ ] **Step 1: 失敗するテストを書く**

`recent_projects_tests.rs` (前のファイルは `b, a` の順。 `path("x")` などは今の補助を使う):

| テスト | 確かめること |
| --- | --- |
| `an_unreadable_file_is_not_overwritten_by_any_operation` (U1) | `Add(c)`・`Remove(a)`・`Clear` のそれぞれで、結果が `Err(RecentWriteError)`、ファイルのバイト列が同じ、`.tmp` がない、`create_new` と `rename` が呼ばれない |
| `operations_during_an_unreadable_file_are_kept_for_the_next_write` (U2) | 1 件 (`Add(c)`) と 2 件 (`Add(c)`、`Add(d)`) のそれぞれで、読めるようにして `Add(e)` を渡すと、結果とファイルが `e, c, b, a` / `e, d, c, b, a`。 次の `Remove(c)` の後に `c` が戻らない |
| `a_kept_remove_or_clear_is_applied_at_the_next_write` (U2) | `Remove(a)` の後の `Add(e)` で `e, b`。 `Clear`、`Add(c)` の後の `Add(e)` で `e, c` |
| `entries_written_by_another_writer_during_an_unreadable_file_are_kept` (U2) | 読めない間に別の書き手が `x` を加え、`Add(c)` を残し、`Add(e)` の後に `e, c, x, b, a` |
| `a_missing_or_broken_file_is_rewritten_with_the_kept_operations` (U3) | `Add(c)` を残した後、ファイルを消した場合、`{` にした場合、空にした場合のどれでも、`Add(e)` で `e, c` を書く。 `NotFound` を返す `read_error` では残さずに書き直す |
| `a_newer_version_after_an_unreadable_file_is_not_written` (U4) | `Add(c)` を残した後に版 2 のファイルにすると、`Add(e)` の結果は `e, c` を含み `writable()` が偽で、ファイルのバイト列が同じ。 版 1 なら書く |
| `an_unreadable_file_and_a_failed_write_keep_the_order` | 読めない `Add(c)`、書けない `Add(d)`、成功する `Add(e)` で `e, d, c, b, a` |

`recent_projects_session_tests.rs`:

| テスト | 確かめること |
| --- | --- |
| `an_unreadable_list_keeps_the_previous_entries_on_screen_and_in_the_file` (U1、U2、U6) | `p0` を保存して書き込みを待つ → 読めなくして別の場所 `other` に保存。 出来事は `saved(&other)` だけ、続く `poll` は空、画面は `other, p0` (待つ前と後)、ファイルは `p0` だけ。 読めるようにして `third` を保存すると、画面とファイルが `third, other, p0` |
| `a_list_unreadable_at_startup_comes_back_with_the_next_operation` (U5) | 項目のあるファイルを読めない状態で `Session` を作ると空。 読めるようにして保存すると、画面とファイルに前の項目が戻る。 開くの出来事も今と同じ |

`logging_events_tests.rs`: `an_unreadable_recent_list_is_logged` (U6)。 更新のときの読み出しの失敗で `cannot read recent_projects.json` が 1 行だけ `WARN` で残り、行にフォルダのパスを含まない。 起動時の失敗では残らない。

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-core --lib recent_projects`、`cargo test -p vox-core --lib an_unreadable_recent_list_is_logged`
Expected: 新しいテストのうち、読めないときに書かないことを求めるものがアサーションで失敗し、既存のテストは成功する。

- [ ] **Step 3: 実装する** — 上の決定のとおり

- [ ] **Step 4: 成功を確かめてコミットする**

Run: `cargo test -p vox-core`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
Expected: すべて成功し、既存のテストの期待値は変わっていない。

`fix: 一覧のファイルを読めないときに前の項目を消さないようにする (#334)`

### Task 2: 文書

**Files:**
- Modify: `docs/spec.md` (`## ファイル`)、`docs/tech-spec.md` (`## 永続化`)、`docs/adr/0050-recent-projects.md`

- [ ] **Step 1: f171 の `### 文書` のとおりに直す**

ADR 0050 は本文を変えず、末尾に `## 追記 (2026-12-23、f171)` を置き、変えた決まり、理由、比べた案 (design doc の A〜C)、既知の性質 5 つを書く。 `docs/spec.md` は利用者から見える動きだけを書き、内部の名前を書かない。

- [ ] **Step 2: 検査してコミットする**

Run: `pwsh scripts/check-adr.ps1`
Expected: `True`

`docs: 一覧のファイルを読めないときの扱いの説明を直す (#334)`
