# ProbeSegment の解放で名前を先に記録する 実装計画 (Issue #214 / f102)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `ProbeSegment` の解放で、スレッドの名前を記録してから ID を記録するようにし、s10 の間欠的な失敗をなくす。

**Architecture:** `crates/vox-engine/src/test_support.rs` (`#[cfg(test)]` のモジュール。 `lib.rs` 16〜17 行) の `impl Drop for ProbeSegment` の 2 つの書き込みの順を入れ替え、同じファイルに `#[cfg(test)] mod tests` を足して順序を決定的に確かめる。 1 タスクで行う。

**Tech Stack:** Rust (std の `Mutex`・`thread`)

**Spec:** [docs/superpowers/specs/2026-12-20-f102-probe-segment-drop-order.md](../specs/2026-12-20-f102-probe-segment-drop-order.md) (design doc: [2026-12-20-probe-segment-drop-order-design.md](../specs/2026-12-20-probe-segment-drop-order-design.md))

## Global Constraints

- 変えるのは `crates/vox-engine/src/test_support.rs` だけ。 s10 の本体 (`segment_list_tests.rs` 255〜294 行)、ほかのテストのファイル、製品のコード、`reclaim.rs`、`wait_until`、`probe_segment`・`probe_track` のシグネチャ、`live_switch_tests.rs` の `Probe44100` は変えない
- 既存のテストの期待値を変えない
- poisoned のロックは今と同じく `into_inner()` で扱い、解放で panic しない

## 実装計画で決めること への答え (行番号は 27c68ff の時点)

- **ロックの取り方:** 名前のロックを取って書き、**放してから** ID のロックを取って書く (2 つの文を別の式にし、名前のロックの guard が ID のロックを取る前に drop されるようにする)。 名前の置き場がない (`dropped_name` が `None`) ときは ID だけを書く。 名前のロックを持ったまま ID のロックを待たないので、下のテストが止まったままにならない
- **P1 を決定的に確かめるテスト** (`test_support.rs` の `#[cfg(test)] mod tests`。 名前は `p1_the_name_is_recorded_before_the_id`):
  1. `probe_segment(vec![0.0; 4])` で segment と 2 つの置き場を作る
  2. テストのスレッドが ID の置き場のロックを取ったまま (`let id_guard = dropped_on.lock()...`)、`thread::Builder::new().name("probe-drop".into())` のスレッドに segment を move して drop させる
  3. `wait_until(|| dropped_name.lock()... .as_deref() == Some("probe-drop"))` が `true` であること (直した後は、解放が名前を書いてから ID のロックで待つので成り立つ。 直す前は解放が ID のロックで待ち、名前を書かないので 10 秒で `false` になり、アサートで失敗する。 止まったままにはならない)
  4. アサートの前に `id_guard` を放し、スレッドを join する (直す前の失敗でもスレッドが残らないよう、`wait_until` の結果を変数に取ってから `drop(id_guard)` と `join` をしてアサートする)
  5. ID の置き場が、解放したスレッドの ID (`JoinHandle::thread().id()`) であること
- **名前の置き場がないとき** (`p1_without_a_name_slot_only_the_id_is_recorded`): `probe_track(1, vec![0.0; 4])` のトラックを名前付きのスレッドで drop し、ID の置き場がそのスレッドの ID になることを確かめる
- **P1 を直す前に失敗させる手順:** テストを先に書き、今の順 (ID を先に書く) で `p1_the_name_is_recorded_before_the_id` が約 10 秒の後にアサートで失敗することを確かめてから、順を入れ替える
- **P2** (`p2_poisoned_locks_do_not_stop_the_records`): 名前のロックだけ、ID のロックだけ、両方の 3 通りで、別スレッドがロックを持ったまま panic してロックを poisoned にし (`thread::spawn(...).join()` の `Err` を確かめる)、その後 segment を名前付きのスレッドで drop し、panic せず (join が `Ok`) に 2 つの置き場が書かれる (ID が解放したスレッド、名前が `Some("probe-drop")`) ことを確かめる。 置き場を読むときも `into_inner()` で読む
- **P3 のコメント:** `impl Drop for ProbeSegment` の `drop` の中 (順を入れ替えた 2 つの書き込みの前) に置く。 文面の趣旨: 「名前を記録してから ID を記録する。 ID の置き場を待つテスト (s10) が、ID を見た時点で名前の記録が終わっているようにするため (ID が記録されていれば名前の記録は終わっているが、逆は言えない)。 名前の置き場がないとき (`probe_track`) は ID だけを記録し、名前のないスレッドで解放されたときは名前に `None` を記録する。 名前のロックは ID のロックを取る前に放す」
- **P7:** オーケストレーターが行う。 `cargo test -p vox-engine --lib -- --test-threads=16` を 30 回続けて実行し、30 回とも s10 を含めて失敗 0 であること。 加えて `cargo test --workspace` を 1 回
- **P4・P5:** オーケストレーターが `git diff --name-only main` で、変えたファイルが `test_support.rs` (と計画・判断記録) だけであることを確かめる。 P4 は `git diff main -- crates/vox-engine/src/segment_list_tests.rs` が空であること
- **確かめる手段:** P1・P2 は `cargo test -p vox-engine --lib test_support`、P6 は `cargo test --workspace`

## Review Focus

- 直す前のテストの失敗が、止まったまま (デッドロック) ではなく 10 秒の後のアサートの失敗になる
- poisoned のロックを作るスレッドの panic の出力が、テストの失敗と取り違えられない (join の `Err` を確かめる)

---

### Task 1: 解放の記録の順を入れ替える (vox-engine のテストの補助)

**Files:**
- Modify: `crates/vox-engine/src/test_support.rs` (`impl Drop for ProbeSegment`、`#[cfg(test)] mod tests`)

- [ ] **Step 1: テストを書く** — `p1_the_name_is_recorded_before_the_id`、`p1_without_a_name_slot_only_the_id_is_recorded`、`p2_poisoned_locks_do_not_stop_the_records`
- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-engine --lib test_support` で `p1_the_name_is_recorded_before_the_id` がアサートで失敗する (止まらない)
- [ ] **Step 3: 実装する** — 上の「答え」のとおり順を入れ替え、コメントを書く
- [ ] **Step 4: 成功を確かめる** — `cargo test -p vox-engine --lib` 失敗 0、`cargo clippy --workspace --all-targets -- -D warnings` 警告なし
- [ ] **Step 5: コミット** — `test: ProbeSegment の解放で名前を先に記録する`
