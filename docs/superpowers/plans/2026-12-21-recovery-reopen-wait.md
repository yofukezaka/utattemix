# 復旧の後の開き直しの待ち 実装計画 (Issue #204 / f094)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「復旧する」の後に、テストが出力ストリームの開き直しの完了まで待つ補助の関数を足し、復旧の終わりを待つ 18 か所をそれに切り替える。

**Architecture:** `AutoFixture` に `wait_recovered_and_reopen` を足す。 中身は `wait_recovered` の後に f091 の `Fixture::wait_reopen` を呼ぶだけ。 `Opts` に出力の差し替え (`FakeOutput`) を足し、開き直しを止めて放す T1 のテストで待ちを確かめる。 製品のコードは変えない。

**Tech Stack:** Rust、egui_kittest (`Fixture`)、`vox_engine::FakeOutput`

**Spec:** [docs/superpowers/specs/2026-12-20-f094-recovery-reopen-wait.md](../specs/2026-12-20-f094-recovery-reopen-wait.md) (design doc: [2026-12-20-recovery-reopen-wait-design.md](../specs/2026-12-20-recovery-reopen-wait-design.md))

## Global Constraints

- 変更は `crates/vox-app/src/app_tests.rs` と `crates/vox-app/src/app_tests/` の中だけ。 製品のコード、`crates/vox-engine/src/fake_output.rs` を変えない (合意要件 6)
- `wait_recovered` の中身と意味を変えない。 f091 の `wait_reopen`・`wait_jobs_and_reopen` と `Fixture::load` の待ち方を変えない
- 切り替えるテストの期待値 (literal) と確かめる内容を変えない。 待ちの呼び出しを替えるだけ
- 待ち方は「条件が満たされるまで描画を繰り返す」形にしない (f068 の判断 2)。 `wait_reopen` (`settle` + `harness.run()`) をそのまま使う

## 実装計画で決めること への答え

### 待つ経路の一覧 (すべて `crates/vox-app/src/app_tests/autosave.rs`、行番号は main 409355f の時点)

対象 (`wait_recovered` の 18 か所すべて。 `wait_recovered_and_reopen` に切り替える):

| 行 | テスト |
| --- | --- |
| 1483、1503 | `a9_a_discarded_session_is_removed_and_the_next_is_proposed` の (b) と (c) |
| 1716 | `a8_recovering_opens_the_work_and_writes_a_forced_autosave_before_removing_the_original` |
| 1743 | `a8_recovering_keeps_the_pitch_zoom_and_the_curve_visibility_and_recenters_the_pitch_axis` |
| 1764 | `ns12_b_recovering_leaves_the_note_selection_empty` |
| 1785 | `gc8_result_row_is_cleared_by_recovering` |
| 1804 | `st3_recovering_with_status_false_still_draws_the_status_bar` |
| 1841 | `a8b_a_failed_forced_autosave_keeps_the_original_folder` |
| 1864 | `a12_a_broken_project_json_shows_only_the_corrupt_autosave_sentence` (復旧に失敗する。 開き直しは起きず、補助の関数は待ち続けずに戻る) |
| 2082 | `a32_an_untitled_recovery_has_no_project_name_and_ctrl_s_asks_for_a_folder` |
| 2096 | `a36_a_recovered_project_stays_changed_after_undo_and_redo` |
| 2116、2128 | `a43_the_unsaved_state_ends_with_a_new_project_or_an_opened_one` |
| 2217 | `recovering_with_an_unreadable_history_opens_without_history_and_says_so` |
| 2305 | `a28_a_history_from_a_later_autosave_opens_without_history_and_says_so` |
| 2350 | `a31_the_forced_autosave_waits_for_the_normal_write_and_then_removes_the_original` (A31 の 2 段目。 止めた書き込みを放した後の終わりの待ち) |
| 2365 | `a44_the_forced_autosave_moves_the_base_time_to_when_it_started` |
| 2588 | `u2_recovering_keeps_the_compare_settings` |

対象にしない (待ちを足さない。 T3):

| 行 | 箇所 | 理由 |
| --- | --- | --- |
| 1876 | `a16_start` (A16 の 2 つのテストが使う) | 復旧のジョブを止めたまま途中を確かめ、キャンセル後はジョブの終わりだけを `step_until` で待つ |
| 1949 | `a37_the_job_row_of_an_untitled_recovery_is_named_untitled` | 復旧の途中のジョブの行を確かめる |
| 1994 | `a17_a_newer_version_is_reported_and_kept_and_the_next_is_proposed` | 失敗の後、ジョブの終わりだけを待つ |
| 2019 | `a39_the_error_window_can_be_closed_while_the_proposal_is_shown` | 失敗の後、次の提案だけを待つ |
| 2048 | `a23_an_edit_during_a_failing_recovery_is_kept_and_no_other_proposal_follows` | 止めている間の読み込みとジョブの終わりだけを待つ |
| 2165 | `a38_closing_while_a_forced_autosave_waits_does_not_start_it` | 強制の自動保存の書き込みを止めたまま確かめる |
| 2321 | `a31_start` (A31 の前半) | 開くジョブと書き込みを止めたまま確かめる |

上の 2 つの表のどちらにも当てはめられない箇所が見つかったときは、対象にしない側に置き、完了報告に理由とともに挙げる。

### 補助の関数の名前と置き場所

`AutoFixture::wait_recovered_and_reopen(&mut self)` を `autosave.rs` の `wait_recovered` の直後に置く。 本体は `self.wait_recovered(); self.fixture.wait_reopen();`。 `wait_reopen` は `app_tests.rs` の `impl Fixture` の非公開の関数だが、`autosave` は `app_tests` の子のモジュールなので呼べる。

### 出力の差し替えと使うデバイス

`Opts` に `output: Option<FakeOutput>` を足し、`Opts::new()` では `None`、ビルダー `fn output(mut self, fake: &FakeOutput) -> Opts` (clone して `Some`) を足す。 `AutoFixture::start` の `Fixture::with_parts` の設定の関数で `Some` なら `config.output = Arc::new(output)` にする。 デバイスは `super::audio::speakers()` (calibrate.rs の f091 のテストと同じ。 既定のレート 48000 Hz)。

### T1 のテストの作り方

- calibrate.rs の `assert_layout_settled` を `pub(super)` にして autosave.rs から使う。 `release_opens_after_a_second` は使わない (放す時点を「復旧の終わりの後」に固定するため、テストの中で放すスレッドを作る)
- 残ったセッションは `a8_start` (44100 Hz の `l1_wav` を歌ってみたボーカルに持つ) を使う

## Review Focus

- 復旧の最中に開き直しを止めると `wait_recovered` が終わらない (復旧や強制の自動保存が開き直しを待つ) 場合: T1 が詰まる。 起きたら作り方を変えずに `NEEDS_CONSULT` で報告する
- 復旧に失敗する箇所 (1864) で補助の関数が待ち続けないこと: 既存のテストがそのまま成功することで確かめる
- 再生中に `harness.run()` を呼ぶと描画を求め続ける: 対象の 18 か所は「復旧する」の直後で再生を始める前であることを切り替え時に確かめる

---

### Task 1: 復旧の後の開き直しの待ちを足し、18 か所を切り替える

**Files:**
- Modify: `crates/vox-app/src/app_tests/autosave.rs` (`Opts`、`AutoFixture::start`、`wait_recovered_and_reopen`、T1 のテスト、18 か所の切り替え)
- Modify: `crates/vox-app/src/app_tests/calibrate.rs` (`assert_layout_settled` を `pub(super)` にするだけ)

**Interfaces:**
- Consumes: `Fixture::wait_reopen(&mut self)` (app_tests.rs)、`assert_layout_settled(fixture: &mut Fixture, message: &str)` (calibrate.rs)、`FakeOutput::{block_opens, wait_until_open_blocked, release_opens}`、`super::audio::{speakers, NO_COVER_VOCAL_NOTICE}`
- Produces: `Opts::output(self, fake: &FakeOutput) -> Opts`、`AutoFixture::wait_recovered_and_reopen(&mut self)`

- [ ] **Step 1: T1 のテストを書く** (`autosave.rs`、A8 のテストの近く)

```rust
/// f094 T1: 開き直しを止めたまま復旧の終わりを待ち、その後に放す。 補助の関数は開き直しの完了まで戻らない。
#[test]
fn t1_wait_recovered_and_reopen_waits_for_the_stream_reopen_after_recovering() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let (mut fixture, _folder) = a8_start("a-f094-t1", Opts::new().output(&fake));
    assert!(fixture.has_label(NO_COVER_VOCAL_NOTICE), "起動直後は知らせが出ている");
    fake.block_opens();
    fixture.recover();
    fixture.wait_recovered();
    // 境界: 開き直しの完了が復旧の終わりより後になる
    assert!(fixture.has_label(NO_COVER_VOCAL_NOTICE), "復旧の終わりの時点では開き直しが止まっていて知らせが残っている");
    let releaser = {
        let fake = fake.clone();
        std::thread::spawn(move || {
            fake.wait_until_open_blocked();
            std::thread::sleep(Duration::from_secs(1));
            fake.release_opens();
        })
    };
    fixture.wait_recovered_and_reopen();
    assert!(!fixture.has_label(NO_COVER_VOCAL_NOTICE), "待ちから戻った時点で知らせが消えている");
    assert_layout_settled(&mut fixture, "待ちから戻った時点で下段の位置が落ち着いている");
    releaser.join().unwrap();
}
```

`NO_COVER_VOCAL_NOTICE`・`Duration`・`FakeOutput`・`assert_layout_settled` の import は、足りなければ `use super::audio::NO_COVER_VOCAL_NOTICE;` などで足す。

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-app t1_wait_recovered_and_reopen`
Expected: `Opts::output` と `wait_recovered_and_reopen` がないためコンパイルエラー。 続けて `Opts::output` だけを足し、`wait_recovered_and_reopen` を `wait_recovered` だけを呼ぶスタブにして実行し、`待ちから戻った時点で知らせが消えている` の assert で FAIL することを確かめる (待ちが開き直しを待たないことの RED)。 2 つ目の assert (`復旧の終わりの時点では…知らせが残っている`) が先に失敗する場合は、境界を作れていないので `NEEDS_CONSULT` で報告する。

- [ ] **Step 3: `Opts::output` と `AutoFixture::wait_recovered_and_reopen` を実装する** (上の「実装計画で決めること への答え」のとおり)。 doc コメントに、`wait_recovered` の後に開き直しの完了まで待つこと、開き直しが起きないときは待ち続けずに戻ること (Issue #204) を書く

- [ ] **Step 4: T1 の成功を確かめる**

Run: `cargo test -p vox-app t1_wait_recovered_and_reopen`
Expected: PASS

- [ ] **Step 5: 対象の 18 か所の `fixture.wait_recovered();` を `fixture.wait_recovered_and_reopen();` に替える**。 表の「対象にしない」箇所は替えない。 前後の期待値は変えない

- [ ] **Step 6: autosave のテストを実行する**

Run: `cargo test -p vox-app app_tests::autosave`
Expected: 失敗 0。 `test result:` の実行件数が 1 以上

- [ ] **Step 7: 範囲を確かめる (T4)**

Run: `git diff --name-only origin/main...HEAD` (コミットの後)
Expected: `crates/vox-app/src/app_tests/autosave.rs` と `crates/vox-app/src/app_tests/calibrate.rs` と実装計画だけ。 `git grep -n "wait_recovered()" crates/vox-app/src/app_tests/autosave.rs` が、`wait_recovered_and_reopen` の本体の 1 か所と T1 の 1 か所だけを出す

- [ ] **Step 8: コミット**

```bash
git add crates/vox-app/src/app_tests/autosave.rs crates/vox-app/src/app_tests/calibrate.rs
git commit -m "test: 復旧の後もテストが出力ストリームの開き直しを待つ"
```

## 検証 (オーケストレーターが手順 4 で行う)

- 4 つの検査 (fmt、clippy、test、deny)
- 負荷の下での繰り返し: `cargo test -p vox-app` を既定の並列で 5 回続けて実行し、5 回とも失敗 0 (f091 の判断記録の判断 2 と同じ。 失敗を観測していない予防の変更で、T1 が待ちを決定的に確かめるため)
- T3: 「対象にしない」表の 7 か所が差分に現れないことを `git diff` で確かめる
