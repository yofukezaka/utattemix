# 吹き出しの残り時間で最小化中の処理の間隔を短くしない Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** トラック一覧の音量の吹き出しが出たまま最小化しても、アプリの処理が短い間隔で動き続けないようにする。

**Architecture:** 次の描画を求める間隔のうち、再生・ジョブ・待機で決まる分は、描画しない間も動く `logic_pass` と描画の `draw` の両方で使う。 吹き出しの残り時間で縮めるのは `draw` だけにする。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f217](../specs/2026-12-29-f217-volume-text-minimized-interval.md)、[design doc](../specs/2026-12-29-slider-followups-design.md) の `### 最小化中の処理の間隔`、[Issue #477](https://github.com/yofukezaka/utattemix/issues/477)

## Global Constraints

- 何もしていないとき (250 ms)、再生中 (0)、ジョブ中 (100 ms) の間隔そのものは変えない
- 表示中は、今までどおり最後の ← / → から 1 秒で、何も操作しなくても吹き出しが消える
- 依存ライブラリは変えない。 テストのためだけの本番コードの変更はしない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 間隔の求め方の分け方: `repaint_interval(&self) -> Duration` が再生・ジョブ・待機で決まる間隔を返す。 `logic_pass` はそれをそのまま求める。 `draw` の終わりは、`track_volume_key` があれば残り時間以下に縮めて求める。 同じ描画の中では最も短い要求が残るので、`logic_pass` の要求が先にあっても、表示中の吹き出しは 1 秒で消える
- 描画しない間の間隔の読み取り方: 既存の `requested_repaint_after` で、アプリが求めた値を読む。 あわせて、egui の `Context::run_logic` (最小化中に eframe が使う入口) の中で `logic_pass` を呼び、`Context::set_request_repaint_callback` で egui が外へ伝える間隔も確かめる
- 最小化中の間隔を確かめる手段: 変える前のコードでは、上のテストで、`run_logic` を繰り返しても短い間隔を求め続けることを確かめる。 eframe が実際にその間隔で `App::logic` を呼ぶかは、同じ版の eframe で最小の窓を作る一時的なプログラムで回数を数える (コミットしない)
- 各検証項目の具体値: 下の Step 1 のとおり

## Review Focus

1. 吹き出しが出ている間に最小化し、1 秒を過ぎて元に戻す: 最初の描画で吹き出しが見えない
2. 吹き出しが出ている間に最小化し、描画しないままジョブが終わる: 間隔が 100 ms から 250 ms へ戻る
3. 吹き出しが出ている間に再生を始める: 描画の間隔は 0 のままで、残り時間で延びない
4. ← / → を続けて押し、残り時間が延びる: 最後の押下から 1 秒で消える

---

### Task 1: 残り時間を、描画するときの間隔にだけ使う

**Files:**
- Modify: `crates/vox-app/src/app.rs` (`schedule_repaint` と、`logic_pass`・`draw` からの呼び出し、コメント)
- Test: `crates/vox-app/src/app_tests/track_row.rs` の f212 K12・K13 の吹き出しのテストの近く。 大きくなるなら新しい `app_tests/volume_text_interval.rs`
- Modify: `docs/tech-spec.md` の「**トラック一覧の音量**」の項目の最後の文 (今の 728 行付近)

- [ ] **Step 1: 失敗するテストを書く**

`f217_m1_hidden_passes_use_the_idle_interval`:

- トラック一覧の音量に枠を付けて → を押し、残りが 0.25 秒より短くなる時刻 (押下から 0.9 秒) まで描く。 描画の後の `requested_repaint_after` が 250 ms より短いこと (前提)
- `Context::run_logic` の中で `logic_pass` を 3 回続けて呼ぶ。 毎回、アプリが求めた間隔も、egui が外へ伝えた間隔も 250 ms である
- 境界の反対側: 残りが 0.25 秒より長い (押下から 0.5 秒) ときも、描画しない間の処理は 250 ms を求める

`f217_m2_hidden_passes_keep_the_playing_and_job_intervals`: 吹き出しがあるときとないときの両方で、描画しない間の処理が求める間隔が、再生中は 0、ジョブ中は 100 ms である。 ジョブが終わった後は 250 ms に戻る。

`f217_m3_...`: 表示中に、最後の押下から 1 秒の手前では吹き出しがあり、1 秒で消える。 描画のたびに `requested_repaint_after` の時間だけ時刻を進めて、入力なしで消えることを確かめる。 既存の K12・K13 のテストが同じことを確かめていれば、足さずに、どのテストが M3 に当たるかを報告に書く。

`f217_m4_the_text_is_gone_in_the_first_frame_after_a_hidden_second`:

- 描画しない処理だけを続け、押下から 1.0 秒と 1.5 秒の時刻で描画を再開すると、最初の描画で吹き出しがない
- 押下から 0.9 秒で再開すると、最初の描画で吹き出しがあり、求める間隔が 0.1 秒以下で、1.0 秒の描画で消える

- [ ] **Step 2: 落ちることを確かめ、変える前の動きを記録する**

Run: `cargo test -p vox-app f217`
Expected: M1 が、250 ms より短い間隔で失敗する。 3 回続けても短いままかを記録する

一時的なプログラム (`crates/vox-app/examples/` に置き、終わったら消す。 コミットしない) で、eframe 0.38.0 の最小の窓を最小化し、`App::logic` で 5 ms、100 ms、250 ms の再描画をそれぞれ求めたときの、1 秒あたりの呼び出し回数を数える。 アプリ本体は起動しない (設定や自動保存のフォルダに触るため)。 窓は 10 秒以内に自分で閉じる。

- [ ] **Step 3: `app.rs` の間隔の求め方を分ける**

`repaint_interval(&self) -> Duration` を切り出し、`logic_pass` と `draw` のそれぞれで求める。 `repaint_after` には、これまでと同じく最後に求めた値を入れる。 描画しない間は吹き出しの残り時間を使わない理由 (egui の時刻が進まず、吹き出しを消す処理も動かない) をコメントに書く。

- [ ] **Step 4: テストが通ることを確かめる**

Run: `cargo test -p vox-app f217`、`cargo test -p vox-app track_row`
Expected: すべて PASS

- [ ] **Step 5: 文書を直す**

`docs/tech-spec.md` の「**トラック一覧の音量**」の最後の文を、描画するときの予定だけを残り時間以下にし、描画しない間 (最小化中など) の処理の間隔には使わないことに直す。

- [ ] **Step 6: 全体の検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて成功

コミット: `fix: 音量の吹き出しの残り時間で、最小化中の処理の間隔を短くしない (f217)`
