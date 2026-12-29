# 「再リンク」の後も音量とパンの枠を残す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「再リンク」のボタンが消えても出ても、「詳細」の音量とパンのスライダーの枠を残し、← / → を続けて効かせる。

**Architecture:** 音量とパンの行を、固定の `scope_id` を持つ子の `Ui` の中に置く。 中の自動の識別子は、その子の中で置いた順だけで決まるので、前にある「再リンク」のボタンの有無で変わらない。 トラックが変わったときに枠を外す処理 (`review_slider_focus`) は、そのまま使う。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f216](../specs/2026-12-29-f216-relink-keeps-slider-frame.md)、[design doc](../specs/2026-12-29-slider-followups-design.md) の `### 再リンクの後の枠`、[Issue #474](https://github.com/yofukezaka/utattemix/issues/474)

## Global Constraints

- 枠が残るようになるのは、音量とパンのスライダーだけである。 「再リンク」のボタンより後ろの、チェックボックスなどの部品のフォーカスの動きは変えない (範囲外)
- 部品の位置、大きさ、文言、Tab の順、読み上げの名前は変えない。 依存ライブラリも変えない
- `review_slider_focus` の、別のトラックになったら枠を外す決まりは変えない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- テストのためだけの本番コードの変更はしない
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 識別子を変えない方法: `Panel::show` の「音量」の見出しから「パン」の行までを、`ui.scope_builder(UiBuilder::new().scope_id(Id::unique("inspector_volume_and_pan")), ...)` で囲む。 `Ui::skip_ahead_auto_ids` は使わない (後ろのチェックボックスの動きも変わるため。 [判断の記録](../../thoughts/2026-12-29-f216-slider-scope-id.md))
- 同じトラックが参照切れになる状況: 同じプロジェクトを、音源があるうちに開いた画面と、音源を消してから開いた画面の 2 つを `Fixture` で作り、枠を付けた後に `session_mut()` どうしを `std::mem::swap` で入れ替える。 トラックの番号は同じで、`missing_source` だけが変わる。 開いた出来事は入れ替えの前に処理し終えているので、プロジェクトの差し替えの処理は走らない。 本番コードにテスト用の入口は足さない
- 「詳細」のトラックをマウスなしで変える方法: 既存の `select_track_for_test`
- 各検証項目の具体値: 下の Step 1 のとおり

## Review Focus

1. 再リンクが終わった描画と、その次の描画に → が届く: どちらでも音量が動き、音符は動かない
2. 参照切れのトラックから、そうでないトラックへ切り替えた直後の →: 切り替え先の音量とパンが変わらない (識別子が同じになったので、外す処理だけが頼り)
3. 再リンクに失敗してエラーの文が出たとき: 枠が残る
4. 音量の数値の入力欄に入力中に再リンクが終わる: 今と同じく、入力欄のフォーカスと入力中の文字が残る
5. 右ペインが低く「詳細」がスクロールするとき: ボタンが消えて行が上へずれても、見えていれば枠が残る

---

### Task 1: 音量とパンの識別子を「再リンク」のボタンの有無で変えない

**Files:**
- Modify: `crates/vox-app/src/inspector.rs` (`Panel::show`)
- Create: `crates/vox-app/src/app_tests/relink_slider_frame.rs`、`app_tests.rs` に `mod` を足す
- Modify: `docs/tech-spec.md` の「スライダーのキーボードのフォーカス」の「**置いた部品**」の項目 (今の 732 行付近)

**Interfaces:**
- Consumes (既存): `app_tests/slider_focus.rs` の `Which`・`click_knob`・`assert_frame_on`・`assert_no_frame`・`send_key`・`note_of`・`timing_of`、`app_tests/project.rs` の `make_project`、`ScriptFs` の `stop`・`fail`、`install_analysis`、`select_notes_of`、`select_track_for_test`、`session_mut`
- 使う範囲で、既存の補助の可視性を `pub(super)` に上げてよい

場面 (R1・R2): 10 秒の無音の歌ってみたボーカル 1 本のプロジェクトを `make_project` で作り、音源を消してから開く。 `install_analysis` で音符を置き、「詳細」を出して音符を 1 つ選ぶ。 `disabled_reasons_notes.rs` の `h6_a_missing_source_replaces_the_not_loaded_sentence` が同じ作り方をしている。 再リンクのジョブは `ScriptFs` の `stop(Op::OpenRead, ...)` で止め、止まっている間にスライダーを押して枠を付け、放してから `wait_jobs` で待つ。

- [ ] **Step 1: 失敗するテストを書く**

`r1_the_frame_stays_after_a_relink_succeeds`: 音量とパンのそれぞれで

- 前提: 「再リンク」のボタンがあり、枠が付いていて、音符が選ばれている
- 再リンクが成功した後: 「再リンク」のボタンがなく、枠が残る
- → で音量は 0.0 → 0.5、パンは 0.00 → 0.05。 続けて ← を 2 回で、音量は -0.5、パンは -0.05
- 選んだ音符の開始位置が、始めから変わらない
- `f216` の対照: 枠を外してから → を押すと、同じ音符が動く (この場面で → が音符に届くことの確認)

つまみを押す位置で値が 0 から動かないこと (0 への吸い付き) を前提として確かめる。

`r2_the_frame_stays_when_the_source_goes_missing`: 音源がある画面で枠を付け、`session` を入れ替える。 ボタンが出て、枠が残り、→ で値が 1 刻み増える (両方のスライダー)。

`r2_the_frame_stays_when_a_relink_fails`: 次の 2 つで、ボタンが残り、枠が残り、→ で値が 1 刻み増える (両方のスライダー)。 エラーの文が出ていることも確かめる。

- 内容の違うファイルを選ぶ
- `ScriptFs::fail` で読み取りが失敗する

`r2_the_frame_stays_when_a_canceled_relink_ends`: ジョブを止めたまま「キャンセル」を押し、その後でスライダーを押して枠を付け、ジョブを放す。 ジョブが終わった後も枠が残り、→ で値が 1 刻み増える。 あわせて、枠を付けてから「キャンセル」を押すと枠が外れること (今の決まり) も確かめる。

`r3_showing_another_track_removes_the_frame`: 参照切れのトラック 2 本と、そうでないトラック 2 本のプロジェクトで、次の 4 通りを両方のスライダーで確かめる。

| 切り替え前 | 切り替え後 |
| --- | --- |
| 参照切れ | 参照切れでない |
| 参照切れでない | 参照切れ |
| 参照切れ | 参照切れ (別のトラック) |
| 参照切れでない | 参照切れでない (別のトラック) |

- 前提: 切り替え前に枠がある。 切り替え後のボタンの有無が表のとおりである
- 切り替え後: 枠がなく、→ を押しても、4 本すべてのトラックの音量とパンが変わらない

Review Focus の 4 と 5 のテストも足す。

- `the_volume_field_keeps_its_text_when_a_relink_ends`: ジョブを止めている間に音量の数値の入力欄へ「-3」と入力し、放す。 終わった後も入力欄にフォーカスがあり、文字が「-3」のままで、Enter で音量が -3.0 になる
- `the_frame_stays_when_the_rows_move_up_in_a_scrolled_inspector`: 「詳細」がスクロールする高さで、音量に枠を付けて再リンクが成功する。 スライダーの見えている部分がある間は枠が残り、→ で 0.5 になる

- [ ] **Step 2: 落ちることを確かめる**

Run: `cargo test -p vox-app relink_slider_frame`
Expected: `r1_...` と `r2_the_frame_stays_when_the_source_goes_missing` と、スクロールのテストが、枠がないことで失敗する。 ほかは変える前から通ってよい (今の動きを守るテスト)。 変える前に → で音符が実際に動くかも、`r1` の場面で一時的に確かめて結果を報告に書く (Issue の「実行しては確かめていない」への答え)

- [ ] **Step 3: `Panel::show` の音量とパンの行を、固定の `scope_id` の子に置く**

「音量」の見出し、音量の行、「パン」の見出し、パンの行を 1 つの `scope_builder` で囲む。 囲む理由 (前の「再リンク」のボタンが出たり消えたりしても、識別子を変えない) をコメントに書く。

- [ ] **Step 4: テストが通ることを確かめる**

Run: `cargo test -p vox-app relink_slider_frame`
Expected: すべて PASS

変異で確かめる: `review_slider_focus` の `retargeted` を常に偽にすると、`r3_...` の 4 通りがすべて失敗する。

- [ ] **Step 5: 文書を直す**

`docs/tech-spec.md` の「**置いた部品**」の項目に、「詳細」の音量とパンの行は、インスペクターの中でさらに固定の `scope_id` を持つ子に置き、参照切れの間だけ前に出る「再リンク」のボタンの有無で識別子が変わらないことを足す。

- [ ] **Step 6: 全体の検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて成功

コミット: `fix: 再リンクが終わっても、「詳細」の音量とパンの枠を残す (f216)`
