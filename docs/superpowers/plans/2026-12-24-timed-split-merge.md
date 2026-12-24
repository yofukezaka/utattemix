# 動かした音符の分割・結合 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 開始位置か長さを変えた音符と、隣を動かしたために伸び縮みした音符を、聞こえる位置を変えずに分割・結合できるようにする。

**Architecture:** vox-core の新しいモジュール `split_merge_plan.rs` が、版と解析のフレームの値から、分割・結合のコマンドと書く値を決める。 位置は `PlacementSolver` で解き、別の式で計算しない。 コマンドは計画が決めた値を書くだけにし、画面は「計画がコマンドを返すか」で有効・無効を決める。

**Tech Stack:** Rust、vox-model (`PlacementSolver`・`TimeMap`)、vox-core (`Command`・`Session`・`note_edit`)、vox-app (`app/note_ops.rs`)

**Spec:** `docs/superpowers/specs/2026-12-22-f120-timed-split-merge.md`、`docs/superpowers/specs/2026-12-22-phase3-timing-edit-design.md` の `### 操作の共通の決まり: 操作の計画`

## Global Constraints

- 端の位置と、値を書く条件は、design doc の規則 1〜4 と「結合の例外」を正本とする。 位置は `PlacementSolver` か `resolve_time_map` で求め、別の式で計算しない
- 選んでいない音符の値は書き換えない
- 値を渡さないコマンドの結果は、今と同じにする。 `sm1_split_a_note_with_timing_manual_is_none` と `sm6_timing_manual_breaks_a_run` の期待値は変えない
- `timing.manual` を持つ音符がないトラックでは、値を書かず、結果が今と同じである。 解析のフレームの値がなくても使える
- `timing.manual` を持つ音符が 1 つでもあり、解析のフレームの値がないトラックでは、分割も結合もできない
- 1 回の操作は元に戻す操作の 1 回分。 `setting_target` は `None` のままで、トランザクションで受けない
- 分割・結合の後の選択、音高などの値の引き継ぎは変えない
- `docs/superpowers/specs/` は変えない。 `timing_plan.rs` は変えない (別のセッションが設計の直しで変える予定)
- 期待値は literal か、独立に書いた計算で作る。 コード内の名詞は英語、コメントと文書は日本語
- 公開リポジトリなので、個人のパス・音源のファイル名・曲名を書かない

## 決めたこと

- **コマンドの形**: `SplitNote { track, note, at, timings: Option<[OutputSpan; 2]> }` (前、後ろの順)、`MergeNotes { track, notes, timings: Vec<(NoteId, OutputSpan)> }` (列の先頭の音符の識別子と、まとめた音符に書く値)
- **計画の口**: `Session::plan_split(track, note, at) -> Option<Command>` と `Session::plan_merge(track, notes: &[NoteId]) -> Option<Command>`
- **出力時刻の丸め**: 分けた境を M0 で写した位置は小数になりうる。 最も近い整数のフレームに丸め (`f64::round`)、前の音符の終わりと後ろの音符の始まりに同じ値を使う。 値を書かないときに「1 と同じ」かを比べるのも、丸めた値とする
- **速さ**: 3000 音符の `PlacementSolver` の準備と解きは数 ms かかりうる。 メニューを開いている間に毎フレーム求め直さないよう、vox-app が最後の計画を 1 つ覚え、版 (`Arc<Document>` の同一性)、トラック、音符、位置、解析のフレームの値の有無が同じなら使い回す

## Review Focus

1. 分ける位置が丸めで音符の始まりか終わりと重なる (強く縮めた音符): 長さ 0 の値を書かず、計画が `None` を返す → Task 2
2. 選んだ列の一部だけに手で決めた音符がある: 列を切らずに 1 つにまとまる → Task 3
3. 列が 2 つ以上で、前の列をまとめた結果が後ろの列の基準を動かす: 1 列ずつ当てた結果と、1 回のコマンドの結果が一致する → Task 3
4. メニューを開いている間に、解析のフレームの値が読み込まれるか、元に戻して版が変わる: 古い計画を使わない → Task 4
5. 選択に、もうない音符の識別子が混ざる: 今と同じく、残りの音符で決める → Task 3

---

### Task 1: コマンドに書く値を持たせる

**Files:**
- Modify: `crates/vox-core/src/command.rs`、`crates/vox-core/src/note_edit.rs`
- Modify (組み立て方だけ): `SplitNote`・`MergeNotes` を作るほかのテスト (`null_tests.rs`、`pitch_correction_tests.rs`、`render_playback_tests.rs`、`time_map_store.rs`) と `crates/vox-app/src/app/note_ops.rs`

**Interfaces:**
- Produces:
  - `Command::SplitNote { track: TrackId, note: NoteId, at: SourceFrame, timings: Option<[OutputSpan; 2]> }`
  - `Command::MergeNotes { track: TrackId, notes: Vec<NoteId>, timings: Vec<(NoteId, OutputSpan)> }`
  - `note_edit::split_note(analysis, note, at, timings: Option<[OutputSpan; 2]>) -> Option<VocalAnalysis>`
  - `note_edit::merge_notes(analysis, notes: &HashSet<NoteId>, timings: &[(NoteId, OutputSpan)]) -> Option<VocalAnalysis>`
  - `note_edit::merge_runs(analysis, notes: &HashSet<NoteId>) -> Vec<Vec<NoteId>>`: 手で決めた音符で切らない、2 つ以上の列 (前から順、列の中も前から順)

- [ ] **Step 1: 失敗するテストを書く** (`command.rs` の `mod tests` の SM の並び)
  - `m_split_writes_the_given_timings`: 手の値 (開始 100、長さ 400) を持つ音符を、値 2 つ (100・150、250・250) を渡して分けると、前と後ろの `timing.manual` がそのとおりになり、ほかの値の引き継ぎは値を渡さないときと同じ
  - `m_split_with_an_empty_timing_changes_nothing`: どちらかの長さが 0 なら `None`
  - `m_merge_with_a_timing_joins_a_run_across_manual_notes`: 自動・手・自動の 3 音符がつながる列に、先頭の識別子の値を渡すと 1 つになり、`timing.manual` が渡した値になる。 値を渡さなければ今と同じ (手の音符で切れ、`None`)
  - `m_merge_mixes_runs_with_and_without_timings`: 値を渡した列と、渡さない列 (手の音符を含まない) が、1 回のコマンドで両方まとまる。 渡さない列のまとめた音符は `timing.manual` を持たない
  - `m_merge_with_a_timing_for_a_note_that_does_not_head_a_run_changes_nothing`: 列の先頭でない識別子、`notes` にない識別子、長さ 0 の値、同じ識別子の重複では `None`
- [ ] **Step 2: 落ちることを確かめる**: `cargo test -p vox-core command::` (コンパイルが通らないこと)
- [ ] **Step 3: 実装する**
  - 値を渡した分割は、`timing.manual` を持つ音符も分ける。 渡さない分割は今の判定のまま
  - 結合は、`merge_runs` の列のうち、先頭の識別子が `timings` にあるものは丸ごとまとめて値を書き、ないものは今と同じく `timing.manual` を持つ音符で切る。 まとめた音符の `timing.manual` は、値を渡さないとき先頭の音符 (手の値を持たない) の `None` のまま
  - ほかの呼び出し元は `timings: None`・`timings: Vec::new()` を足すだけにし、期待値は変えない
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-core` と `cargo test -p vox-app split_merge_mute`
- [ ] **Step 5: コミット**: `feat: 分割と結合のコマンドに書く値を持たせる (#247)`

### Task 2: 分割の計画

**Files:**
- Create: `crates/vox-core/src/split_merge_plan.rs`、`crates/vox-core/src/split_merge_plan_tests.rs`
- Modify: `crates/vox-core/src/lib.rs`、`crates/vox-core/src/session.rs`

**Interfaces:**
- Consumes: Task 1 の `split_note`、`PlacementSolver::{new, solve}`、`Session::time_map`、`Session::plan_timing` の材料のそろえ方
- Produces:
  - `pub(crate) fn plan_split(track: TrackId, analysis: &VocalAnalysis, input: Option<(&TimeMapInput, &TimeMap)>, note: NoteId, at: SourceFrame) -> Option<Command>` (`input` は解析のフレームの値があるときだけ。 `TimeMap` は M0)
  - `Session::plan_split(&self, track: TrackId, note: NoteId, at: SourceFrame) -> Option<Command>`

規則 (design doc の 1〜4 を分割に当てたもの):
1. トラックに `timing.manual` を持つ音符がなければ、値を渡さない `SplitNote` を、適用できるときだけ返す。 解析のフレームの値は見ない
2. あれば、解析のフレームの値と M0 が要る。 なければ `None`
3. 新しい端は、もとの音符の M0 の始まり、`at` を M0 で写して丸めた境、M0 の終わり
4. 分ける音符が手で決めた音符でなければ、値を渡さずに分けた版を解く。 できた 2 つの端が 3 と、ほかの全音符の端が M0 と同じなら、値を渡さないコマンドを返す
5. そうでなければ、3 の端を値として渡して分けた版を解く。 同じ比較が成り立てば値を渡すコマンドを返し、成り立たなければ `None`。 例外は当てない

- [ ] **Step 1: 失敗するテストを書く** (`split_merge_plan_tests.rs`。 曲の治具は `timing_plan_tests.rs` の `Song` にならって、このファイルに置く)
  - `m1_*`: 後ろへ動かした音符、伸ばした音符、縮めた音符を、分割できる範囲の両端で分けると、もとの始まり・終わり・分けた境 (M0 で写した位置を丸めた literal)・ほかの端が変わらない
  - `m2_every_boundary_matches_the_direct_check`: 総当たりの曲で、音符の中のすべてのホップの境について、計画が返るかが、テスト側で分けた版 (値なしと値あり) を `resolve_time_map` で直接解いて比べた結果と一致する。 曲は 2〜4 音符で、最短の長さちょうどとその 1 つ外、間 0・短い間・長い間、値の位置に置けずにいる手の音符 (直接続く、手で決めていない音符を 1 つ挟む) を含む
  - `m2_a_boundary_that_rounds_onto_an_edge_is_refused`: 強く縮めた音符で、境が始まりか終わりと同じフレームになる位置は `None`
  - `m3_*`: 隣を 1 フレーム伸ばして (縮めて) 1 フレーム縮んだ、手で決めていない音符を分けると、2 つに値が書かれ、端と境が変わらない。 伸び縮みが 0 なら値を書かない
  - `m4_*`: 手で決めた音符のないトラックと、離れた所にだけ手で決めた音符があるトラックで、値を渡さないコマンドが返り、適用した版が今の `SplitNote` の結果と同じ
  - `m8_undo_and_redo_restore_values_and_positions` (`Session` を通す)、`m9_split_needs_frames_only_with_hand_placed_notes`
- [ ] **Step 2: 落ちることを確かめる**: `cargo test -p vox-core split_merge_plan`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-core split_merge_plan` と `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 5: コミット**: `feat: 動かした音符を分割する計画を作る (#247)`

### Task 3: 結合の計画

**Files:**
- Modify: `crates/vox-core/src/split_merge_plan.rs`、`crates/vox-core/src/split_merge_plan_tests.rs`、`crates/vox-core/src/session.rs`

**Interfaces:**
- Consumes: Task 1 の `merge_notes`・`merge_runs`、Task 2 の比べ方
- Produces:
  - `pub(crate) fn plan_merge(track: TrackId, analysis: &VocalAnalysis, input: Option<(&TimeMapInput, &TimeMap)>, notes: &[NoteId]) -> Option<Command>`
  - `Session::plan_merge(&self, track: TrackId, notes: &[NoteId]) -> Option<Command>`

規則:
1. トラックに `timing.manual` を持つ音符がなければ、値を渡さない `MergeNotes` を、適用できるときだけ返す
2. あれば、解析のフレームの値が要る。 `merge_runs` の列を前から 1 列ずつまとめる。 次の列の M0 は、前の列までをまとめた版の配置とする
3. 列に手で決めた音符がなければ、まず値を書かずに解き、すべての端が同じか「結合の例外」を満たせば書かない
4. そうでなければ、列の最初の始まりから最後の終わりまで (その列の M0) を値として解き、同じ判定をする。 満たさなければ全体が `None`
5. 結合の例外: まとめた音符のほかの手で決めた音符のうち、開始が M0 から動いた最も前のものを R とする。 R の開始が M0 の位置と値の位置の間 (両端を含む) にあり、R がまとめた音符より後ろなら、まとめた音符の開始とそれより前の音符の端がすべて M0 と同じであること。 R がなければ例外は当たらない

- [ ] **Step 1: 失敗するテストを書く**
  - `m5_*` の literal: 手で決めた音符を含む列、含まない列、2 つのフレーズにまたがる列、伸ばせない音符を含む列。 後ろの D が戻る 5 通り (つながる、短い間、長い間、手で決めていない音符を 1 つ挟む、その後ろにも送られた音符)、前の A が戻る 4 通り × 列に手で決めた音符がある・ない、前後の両方、両隣が手で決めた音符。 それぞれで、値を書くか、まとめた音符の始まりと終わり、R の新しい開始を literal で確かめる
  - `m5_two_runs_are_judged_one_after_the_other`: 前の列をまとめると後ろの列の基準が動く配置で、2 つ目の値が動いた後の位置になる
  - `m5_a_partly_selected_run_and_unknown_ids`: 手の音符を含む列の一部だけを選んだとき、もうない識別子が混ざるとき
  - `m5_exhaustive`: 総当たりの曲 (3〜5 音符と、固定の種の乱数) のすべての続きの選択と 2 列の選択で、計画が `Some` を返し、独立に書いた規則の判定 (値を書くか、端の位置) と、適用した版を `resolve_time_map` で解いた結果が一致する。 選んでいない音符の値が変わらない
  - `m4_*`・`m8_*`・`m9_*` を結合についても足す
  - `measure_split_and_merge_plans_with_3000_notes` (`#[ignore]`): 1 音符の分割、1 列、300 列の結合の時間
- [ ] **Step 2: 落ちることを確かめる**
- [ ] **Step 3: 実装する**。 結合できない配置が見つかったら、設計の見込みに反するので、直さずに `NEEDS_CONSULT` で止まる
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-core split_merge_plan` (debug で 20 秒以内)、clippy、計測の値を報告に書く
- [ ] **Step 5: コミット**: `feat: 動かした音符を結合する計画を作る (#247)`

### Task 4: 画面と文書

**Files:**
- Modify: `crates/vox-app/src/app/note_ops.rs`、`crates/vox-app/src/app.rs` (計画を覚える所)、`crates/vox-app/src/app_tests/split_merge_mute.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces:**
- Consumes: `Session::plan_split`、`Session::plan_merge`

- [ ] **Step 1: 失敗するテストを書く** (`split_merge_mute.rs`)
  - `m6_s_splits_a_moved_note_where_it_is_seen`: 動かした音符の上で S を押すと、見えている位置で分かれ、端の x が変わらない
  - `m6_s_does_nothing_where_the_edges_cannot_be_kept`: 分割できる範囲の 1 つ外では、版も履歴も変わらず、「ここで分割」が選べない。 範囲の端では分かれる
  - `m7_*`: J、「結合」、「音符を結合」が、手で決めた音符を含む列で働き、まとめた音符が選ばれたままになる
  - `m8_*`: 分割・結合を元に戻す・やり直すと、値と端が戻る
  - `m9_*`: 手で決めた音符があり、解析のフレームの値がないときは、3 つとも選べず、キーは何もしない。 手で決めた音符がないときの結合は使える
  - `the_plan_is_kept_while_nothing_changes`: メニューを開いたまま数フレーム進めても計画を作り直さず、版が変わるか、解析のフレームの値が入ると作り直す (回数を数える)
  - `sm2_s_cannot_split_a_note_with_a_manual_timing` は、端を保てる位置で分割できることを確かめる形に直し、名前も合わせる
- [ ] **Step 2: 落ちることを確かめる**: `cargo test -p vox-app split_merge_mute`
- [ ] **Step 3: 実装する**: `split_target_at`・`can_split_note`・`split_note` は `plan_split`、`can_merge_selected_notes`・`merge_selected_notes` は `plan_merge` が返すコマンドを使う。 無音・カーブを消す操作は今のまま
- [ ] **Step 4: 文書を直す**: f120 の `### 文書` の箇所。 用語集に分割・結合の計画の行を足す。 `docs/thoughts/2026-12-24-f119-timing-plan-rulings.md` の 9 の「13・14 や 7・10 で終わるもの」は「14 や 7・10 で終わるもの」に直す (右端では 13 は返らない)
- [ ] **Step 5: 通ることを確かめる**: `cargo test -p vox-app`、fmt、clippy
- [ ] **Step 6: コミット**: `feat: 動かした音符を画面から分割・結合できるようにする (#247)`、`docs: 動かした音符の分割と結合を書く (#247)`

## 検証項目との対応

| 検証項目 | Task |
| --- | --- |
| M1・M2・M3 | 2 |
| M4・M8・M9 | 2 (分割)、3 (結合)、4 (画面) |
| M5 | 3 |
| M6・M7・M10 | 4 |
