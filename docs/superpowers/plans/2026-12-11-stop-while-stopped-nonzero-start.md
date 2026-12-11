# 停止中の「停止」を開始位置が 0 でない場合で確かめる 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 停止中にメニューの「停止」を選んだとき、再生の開始位置 (`play_start`) が 0 でなくても開始位置に戻ることをテストで確かめる (Issue #61)。 製品のコードは変えない。

**Architecture:** `crates/vox-app/src/app_tests/menu.rs` の M5 のテスト群に 1 つ足す。 製品はすでにこの振る舞いを持つため、RED は製品のコードを一時的に変える変異 (「停止」が常に 0 に戻る) で示し、変異はコミットしない。

**Tech Stack:** Rust、egui_kittest

**Spec:** [docs/superpowers/specs/2026-12-11-f029-stop-while-stopped-nonzero-start.md](../specs/2026-12-11-f029-stop-while-stopped-nonzero-start.md)、design doc [2026-12-11-phase1-small-leftovers-design.md](../specs/2026-12-11-phase1-small-leftovers-design.md)

## Global Constraints

- 製品のコード (`#[cfg(test)]` と `tests/` の外)、`Cargo.toml`、`Cargo.lock` は変えない
- `m5_stop_item_while_stopped_returns_to_the_play_start_like_the_toolbar` は名前・入力・期待値を変えない。 ほかの既存のテストも変えない
- 期待値は literal で書く

## Review Focus

- 一時停止した位置が開始位置と異なること (25024 ≠ 24000) を「停止」の前に確かめていること。 同じなら「停止」で動いたかを区別できない
- 「停止」の前に停止中であること (`is_playing()` が `false`) を確かめていること

## 実装計画で決めること への答え

| 項目 | 決定 |
| --- | --- |
| テストの名前 | `m5_stop_item_while_stopped_returns_to_a_nonzero_play_start` |
| 再生位置を進める量と手順、一時停止した位置の確かめ方 | `m5_play_pause_stop_items_match_the_toolbar` と同じく、再生を始めて `settle` の後に `read_left(&fake, 1024)` で 1024 フレームを読み、`harness.run_steps(2)` で再生位置を 25024 にする。 メニューの「再生 / 一時停止」で一時停止し、`playhead_frames()` が `25024` で、`is_playing()` が `false` であることを確かめる |
| `app().playhead()` (秒) も確かめるか | 確かめる。 `Seconds(0.5)` (24000 フレーム、48000 Hz)。 既存の開始位置 0 のテストが `Seconds(0.0)` を確かめているのと揃える |
| T1〜T3 を確かめる手段 | T1・T2 は `cargo test -p vox-app m5_stop_item_while_stopped` (2 passed)。 T3 は V1 |

## 検証コマンド

| ID | コマンド (リポジトリのルートで実行) | 期待値 | 検証項目 |
| --- | --- | --- | --- |
| V1 | `git -c core.quotePath=false diff --name-only origin/main...HEAD` | `crates/vox-app/src/app_tests/menu.rs` と `docs/superpowers/plans/2026-12-11-stop-while-stopped-nonzero-start.md` の 2 行だけ (`app_tests` は `crates/vox-app/src/main.rs` で `#[cfg(test)] mod app_tests;` と宣言されている) | T3 |
| V2 | `git diff origin/main...HEAD -- crates/vox-app/src/app_tests/menu.rs \| Select-String -Pattern '^-[^-]'` | 出力が空 (既存の行を消していない。 追加だけ) | T2 |

---

### Task 1: 開始位置が 0 でない場合のテストを足す

**Files:**
- Modify: `crates/vox-app/src/app_tests/menu.rs` (`m5_stop_item_while_stopped_returns_to_the_play_start_like_the_toolbar` の直後に足す)

**Interfaces:**
- Consumes: 同じファイルの既存の部品 (`FakeOutput::new(vec![speakers()])`、`Fixture::with_audio`、`load_numbered`、`click_ruler`、`choose_menu_item_stepping`、`settle`、`read_left`、`harness.run_steps`、`session().playhead_frames()`、`session().is_playing()`、`app().playhead()`)

- [ ] **Step 1: テストを書く**

```rust
#[test]
fn m5_stop_item_while_stopped_returns_to_a_nonzero_play_start() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("m5-stop-nonzero", &fake, None);
    fixture.load_numbered("カラオケ音源");
    // 再生位置を 0.5 秒 (24000) に動かしてから再生を始める。 再生の開始位置は 24000 になる
    fixture.click_ruler(50.0);
    assert_eq!(fixture.session().playhead_frames(), 24000);
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.harness.run_steps(2);
    // 開始位置より先で一時停止する
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 25024);
    // 停止中に「停止」を選ぶと、0 ではなく再生の開始位置 (24000) に戻り、停止のまま
    fixture.choose_menu_item_stepping("再生", "停止");
    assert_eq!(fixture.session().playhead_frames(), 24000);
    assert_eq!(fixture.app().playhead(), Seconds(0.5));
    assert!(!fixture.session().is_playing());
}
```

- [ ] **Step 2: GREEN を確かめる**

Run: `cargo test -p vox-app m5_stop_item_while_stopped`
Expected: 2 passed (足したテストと、既存の開始位置 0 のテスト)。

- [ ] **Step 3: 変異で RED を確かめる (コミットしない)**

「停止」の処理 (`crates/vox-app/src` の中で、停止の操作から vox-core の停止を呼ぶ箇所、または vox-core の停止が `play_start` に戻す箇所) を一時的に変え、停止中の「停止」が常に 0 に戻るようにする。
Run: `cargo test -p vox-app m5_stop_item_while_stopped`
Expected: 足したテストが `left: 0, right: 24000` で FAILED、既存の開始位置 0 のテストは passed (既存のテストだけでは区別できないことの確認)。
変異を元に戻し、`git status --porcelain` に `menu.rs` 以外が出ないことを確かめる。

- [ ] **Step 4: 全体を確かめる**

Run: `cargo test -p vox-app` → `FAILED` なし。 `cargo clippy -p vox-app --all-targets -- -D warnings`、`cargo fmt --all -- --check` → 成功。 V2 が空。

- [ ] **Step 5: Commit**

```powershell
git add crates/vox-app/src/app_tests/menu.rs
git commit -m "test: 停止中の「停止」を開始位置が 0 でない場合で確かめる"
```
