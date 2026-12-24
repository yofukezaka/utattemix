# 補正した音符の分割・結合・発音位置の修正 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** タイミングの自動の値 (`timing.quantize`) を持つ音符を、聞こえる位置を変えず、自動の値を手の値に変えずに、分割・結合でき、発音位置も直せるようにする (Issue #267)。

**Architecture:** 分割・結合・発音位置の計画の前に「自動の値を写す段」を加える。 P1 (自動の値だけで決まる配置) の時間マップで触った音符の新しい端を写し、`PlacementSolver` の `home()` がその端とほかの音符の前の P1 に一致するかを確かめる。 続けて、手の値を決める今の段を、自動の値を入れた口の上でそのまま当てる。 コマンドは決めた自動の値を運び、渡されなければ、自動の値を持つ音符を触る版を作らない。

**Tech Stack:** Rust (vox-model、vox-core、vox-app)。 依存は増やさない。

**Spec:** `docs/superpowers/specs/2026-12-22-f138-quantized-note-edits.md` (検証項目 U1〜U10)。 design doc は `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` の `### 分割・結合・発音位置の修正・ドラッグ` と `### 文言`。 手の値の段の正本は `docs/superpowers/specs/2026-12-22-phase3-timing-edit-design.md` の `### 操作の共通の決まり: 操作の計画`。

## Global Constraints

- 触った音符は、分割ではできた 2 つ、結合ではまとめた音符、発音位置の修正では押した音符と、終わりが一緒に動く前の音符
- 写した開始と長さが、どちらも `src` (音源の長さで切った `NoteLimits::src`) と同じなら、自動の値は書かない (`None`)。 自動の値を持たなかった音符でも、違えば書く
- 自動の値の段は、触った音符の端が写した値と、ほかの音符の端が前の P1 と、すべて一致しなければ失敗とする。 長さ 0 の端も失敗。 「結合の例外」は、この段には当てない
- トラックのどの音符にも自動の値がなければ、この段は何もせず、コマンドも結果も今と同じ (自動の値を渡さない)
- 自動の値を手の値に変えない。 `timing.manual` を書く条件は今の段のままで、変えない
- 自動の値を持つ音符が 1 つでもあるトラックで、解析のフレームの値がないときは、分割も結合もできない
- 1 回の操作は履歴の 1 段。 できない操作の見え方 (キーは何もしない、メニューは選べない) は変えない
- 発音位置の線が自動の値の段で止まったときの文 (一字も変えない): `この音符か近くの音符のタイミングを補正してあるため、これ以上動かせません。先にその音符を選び、「詳細」の「選択中の音符の補正を消す」を使うと動かせます。音の高さの補正も一緒に消えます。`
- 識別子は英語、コメントと文書は日本語。 秘密情報・個人のパス・曲名をコミットしない。 コミットは `<種別>: <日本語の要約>`
- 重いテストは、数十秒で終わる大きさにする。 素の `git stash` を使わない

## 計画で決めたこと

- **コマンドの形**: `SplitNote.quantizes: Option<[Option<OutputSpan>; 2]>`、`MoveNoteOnset.quantizes` と `MergeNotes.quantizes` は `Vec<(NoteId, Option<OutputSpan>)>`。 内側の `None` は「自動の値なし」と決めたことを表し、項目がないこと (決めていない) と区別する。 区別しないと、値が `src` と同じになって消える場合と、渡し忘れを見分けられない
- **結合で自動の値の段が失敗したとき**: `plan_merge` は `None` を返す。 `MergeDecision::MovesHandPlacedNote` の文は「手で動かした音符」と「タイミングを元に戻す」を案内するので、この場合には当たらない。 feature doc は、できない操作の見え方を変えないと定めている。 Task 3 で、小さい曲の総当たりでこの失敗が起きるかを数え、起きる配置があれば報告に書く

## Review Focus

- 自動の値と手の値が混ざるトラックで、触った音符に手の値だけ・自動の値だけがある場合: 片方の層がもう片方に写らない (Task 3・4)
- 保存した自動の値がまだ収め直されておらず、P1 の開始と値の開始が違う音符を触る場合: 聞こえている P1 の位置を保ち、値もその位置になる (Task 3)
- 3000 音符のトラックで発音位置の線を引き続けた場合: 1 回の操作の手間が今の計画の数倍に収まり、引っかからない (Task 4 の測定)
- 補正した音符を分割し、「元に戻す」「やり直す」と保存・開き直しを挟んだ場合: 両方の層が戻る (Task 3)
- 分割してできた 2 つをすぐ結合した場合: 聞こえる位置と自動の値がもとに戻り、手の値が付かない (Task 3)

---

### Task 1: 口 (`PlacementSolver`) が自動の値を引き継ぐ

**Files:**
- Modify: `crates/vox-model/src/time_map/resolve.rs` (`join_notes`、`move_note_start` とそのテスト)
- Modify (呼び出し側、挙動は今のまま): `crates/vox-core/src/split_merge_plan.rs`、`crates/vox-core/src/onset_plan.rs`、それらのテスト

**Interfaces:**
- Produces:
  - `PlacementSolver::join_notes(&self, range: Range<usize>, input: &TimeMapInput, quantize: Option<OutputSpan>) -> Option<PlacementSolver>`: まとめた音符の自動の値を `quantize` にする
  - `PlacementSolver::move_note_start(&self, index: usize, at: SourceFrame, input: &TimeMapInput, quantizes: [Option<OutputSpan>; 2]) -> Option<PlacementSolver>`: `[つながった前の音符, 押した音符]` の自動の値。 前の音符がつながっていなければ、1 つ目は使わない

- [ ] **Step 1: 失敗するテストを書く** (`resolve.rs`)。 自動の値を持つ 3〜4 音符の曲で、まとめた版・動かした版を音符の列から作り、触った音符に値を入れて `PlacementSolver::new` で作った口と、`notes()`・`gaps()`・`home()`・`solve(...)` が一致すること。 値が `Some` と `None`、つながった前の音符がある・ないの組をすべて含める

```rust
fn joined_solver_takes_the_quantize_of_the_merged_note()
fn moved_solver_takes_the_quantizes_of_the_touched_notes()
fn moved_solver_ignores_the_front_quantize_when_the_notes_are_apart()
```

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-model time_map::resolve`。 引数の数が違うコンパイルエラーになる
- [ ] **Step 3: 実装する** — 引数の値を `quantizes` に入れてから `refresh_home` を呼ぶ。 「引き継ぎは f138」のコメントを、渡された値を使う説明に直す。 vox-core の呼び出しは `None` / `[None, None]` を渡す
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-model time_map` と `cargo test -p vox-core plan`
- [ ] **Step 5: コミット** — `feat: 音符をまとめる口と始まりを動かす口で、自動の値を渡せるようにする`

### Task 2: コマンドが自動の値を運ぶ

**Files:**
- Modify: `crates/vox-core/src/command.rs`、`crates/vox-core/src/note_edit.rs`
- Modify (項目を足すだけ): `Command::SplitNote`・`MergeNotes`・`MoveNoteOnset` を作る、または分解するすべての箇所 (vox-core、vox-app、テスト)。 自動の値を渡さない形 (`None` / `Vec::new()`) にする
- Test: `crates/vox-core/src/command.rs`、`crates/vox-core/src/note_edit.rs` の中のテスト

**Interfaces:**
- Produces:
  - `Command::SplitNote { track, note, at, timings, quantizes: Option<[Option<OutputSpan>; 2]> }`
  - `Command::MoveNoteOnset { track, note, at, timings, quantizes: Vec<(NoteId, Option<OutputSpan>)> }`
  - `Command::MergeNotes { track, notes, timings, quantizes: Vec<(NoteId, Option<OutputSpan>)> }` (識別子は、まとめる範囲の先頭の音符)
  - `note_edit::split_note(analysis, note, at, timings, quantizes: Option<[Option<OutputSpan>; 2]>)`
  - `note_edit::move_note_start(analysis, note, at, timings, quantizes: &[(NoteId, Option<OutputSpan>)])`
  - `note_edit::merge_notes(analysis, notes, timings, quantizes: &[(NoteId, Option<OutputSpan>)])`

- [ ] **Step 1: 失敗するテストを書く**。 3 つの操作のそれぞれで確かめる

```rust
// 渡した値が、触った音符の timing.quantize になる。 Some と None の両方。 timing.manual は timings だけで決まる
fn u8_the_edit_writes_the_given_quantizes()
// 触った音符のどれかが自動の値を持ち、その値を渡さないと、ドキュメントが変わらない (適用の結果が None)
fn u7_an_edit_without_quantizes_is_refused_on_a_quantized_note()
// 触らない音符だけが自動の値を持つなら、渡さなくても今と同じ結果になり、その音符の自動の値は残る
fn an_edit_away_from_quantized_notes_needs_no_quantizes()
// 長さ 0 の値、同じ識別子の重複、触らない (先頭でない) 識別子の値は拒む
fn quantizes_with_a_bad_value_or_note_are_refused()
```

発音位置では、つながった前の音符だけが自動の値を持ち、押した音符の分だけを渡した場合も拒むこと。 結合では、2 つの列のうち片方の値だけを渡した場合に全体を拒むこと。

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-core quantizes`
- [ ] **Step 3: 実装する** — 触った音符の `timing.quantize` を、渡された項目の値にする。 項目がなく、もとの音符 (結合ではまとめる範囲のどれか) が自動の値を持てば `None` を返す。 `Command` の文書コメントに、渡さないときの扱いを書く。 `note_edit.rs` の「引き継ぎは f138」のコメントを消す
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core` と `cargo build --workspace --all-targets`。 触った音符の自動の値が消えることを期待していた既存のテストは、拒む期待に直し、直したテストを報告に挙げる
- [ ] **Step 5: コミット** — `feat: 分割・結合・発音位置のコマンドに、書く自動の値を持たせる`

### Task 3: 分割と結合の計画

**Files:**
- Modify: `crates/vox-core/src/split_merge_plan.rs`、`crates/vox-core/src/session.rs` (文書コメント)
- Test: `crates/vox-core/src/split_merge_plan_tests.rs`

**Interfaces:**
- Consumes: Task 1 の `join_notes`、Task 2 の `split_note`・`merge_notes`・コマンド、`vox_model::resolve_quantized_time_map(&TimeMapInput) -> TimeMap`、`PlacementSolver::home()`・`notes()`
- Produces (Task 4 が使う):
  - `pub(crate) fn has_quantize(analysis: &VocalAnalysis) -> bool`
  - `pub(crate) fn quantize_of(end: OutputSpan, src: SourceRange) -> Option<OutputSpan>`: `src` の開始と長さと同じなら `None`

計画の手順 (分割):

1. 自動の値も手の値もなければ今のまま。 どちらかがあれば `input` が要る
2. 自動の値があれば、`resolve_quantized_time_map(input)` を Q0 とし、もとの音符の Q0 の始まり、`at` を Q0 の `output_at` で写して丸めた境、Q0 の終わりで 2 つの端を作る。 長さ 0 があれば `None`。 `quantize_of` で値にする
3. その値で `split_note` した版の口を作り、`home()` が「前の P1 の、もとの音符を 2 つの端に替えた列」と一致しなければ `None`
4. 今の段 (M0 の端を保つ。 書かずに済めば書かない) を、同じ自動の値を渡した版に当てる。 コマンドに `quantizes: Some(値)` を持たせる

結合は、列を 1 つまとめるごとに、2〜3 を「列の最初の始まりから最後の終わりまで」で行ってから今の `merge_run` の判定を当てる。 Q0 の時間マップは要らず、途中の口の `home()` から端を取る。 値は `(列の先頭, Option<値>)` で集める。 この段で失敗した列があれば `plan_merge` は `None`。

- [ ] **Step 1: テストの曲に自動の値を足す** — `Song` に `quantized(self, values: &[(u64, Option<Span>)]) -> Song` を足す。 `split`・`joined` は自動の値も受け取れるようにする。 直接の確かめ (`direct` と結合の側) に、テスト側で作った版の P1 を `resolve_quantized_time_map` で解いて前の P1 と比べる段を足す。 期待値の側では `split_merge_plan.rs` と `note_edit.rs` の関数を使わない
- [ ] **Step 2: 失敗するテストを書く**

```rust
fn u1_splitting_a_quantized_note_keeps_every_end_and_writes_no_manual()   // 分割できる範囲の両端で。 is_hand_placed の理由になる値がない
fn u2_merging_quantized_and_plain_notes_keeps_the_outer_ends()            // 先頭だけ、末尾だけ、2 つのフレーズにまたがる列
fn u3_a_note_stretched_by_a_quantized_neighbor_gets_a_quantize()          // 伸び縮みが 0 (書かない) と 1 フレーム (書く)
fn u4_both_layers_are_kept_and_resetting_the_timing_returns_to_p1()       // 操作の後に全音符の manual を消した版の配置 = 操作の前の P1
fn u6_every_boundary_and_run_matches_the_direct_check_with_quantizes()    // 総当たり。 できる・できない (自動の値の段、手の値の段) の 3 つの数がどれも偏らないことも確かめる
fn u7_split_and_merge_need_frames_when_any_note_has_a_quantize()          // 自動の値を持つ音符が 0 個と 1 個
fn u8_quantizes_match_the_placed_positions_and_undo_restores_both_layers() // Session で適用・元に戻す・やり直し・保存して開き直し
fn splitting_and_merging_back_restores_the_quantized_note()
fn an_unsettled_quantize_is_rewritten_to_its_heard_position()
```

U1 の最初の例は literal で書く: 間が 100 の A (1000〜1300)・B (1400〜1700、自動の値 開始 1420・長さ 300)・C (1800〜2100) の B を 1550 で分けると、書く値は `[(1420, 境 - 1420), (境, 1720 - 境)]` (境はテスト側の Q0 で写した位置) で、`timings` は `None`。

- [ ] **Step 3: 失敗を確かめる** — `cargo test -p vox-core split_merge_plan`
- [ ] **Step 4: 上の手順のとおりに実装する**
- [ ] **Step 5: 通ることを確かめる** — `cargo test -p vox-core split_merge_plan`。 自動の値のない既存の M1〜M9 は、期待値を変えずに通ること (U7)
- [ ] **Step 6: 結合が自動の値の段で失敗した数を数え、0 でなければ最も小さい曲を報告に書く**
- [ ] **Step 7: コミット** — `feat: 補正した音符を、聞こえる位置を変えずに分割・結合する`

### Task 4: 発音位置の計画と、止まった理由の文

**Files:**
- Modify: `crates/vox-core/src/onset_plan.rs`、`crates/vox-app/src/messages.rs`、`crates/vox-core/src/session.rs` (文書コメント)
- Test: `crates/vox-core/src/onset_plan_tests.rs`、`crates/vox-app/src/messages.rs` の中のテスト

**Interfaces:**
- Consumes: Task 1 の `move_note_start`、Task 2 の `Command::MoveNoteOnset`、Task 3 の `has_quantize`・`quantize_of`
- Produces: `OnsetStop::MovesCorrectedPosition` (自動の値の段で、端の聞こえる位置を保てない)

決め方:

- 自動の値か手の値がトラックにあれば `Check` を作る。 自動の値があるときだけ、Q0 と前の P1 を計画の作成時に 1 回だけ求めて持つ
- `kept_timings` は `Result<{timings, quantizes}, OnsetStop>` を返す。 先に自動の値の段を調べ、失敗なら `MovesCorrectedPosition`、次に手の値の段を調べ、失敗なら `MovesHeardPosition`
- `Reach::blocked` は `Option<OnsetStop>` にして、次の境で保てなかった理由を覚える。 目標がそこより先のときの `stop` はその理由にする
- 自動の値のないトラックでは `quantizes` を空にする

- [ ] **Step 1: 失敗するテストを書く**

```rust
fn u5_moving_the_line_of_a_quantized_note_keeps_every_end()        // 出だしの終わりの前後。 直した音符の src.start = 直した位置
fn u3_u5_a_joined_front_note_and_a_stretched_neighbor_get_quantizes()
fn u4_moving_the_line_with_both_layers_returns_to_p1_after_a_reset()
fn u6_every_movement_matches_the_direct_check_with_quantizes()      // 総当たり。 今の walk / kept / expected に P1 の確かめを足す
fn u8_undo_and_redo_restore_both_layers_after_moving_a_line()
fn u10_the_stop_tells_which_stage_blocked_the_line()                // 止まる位置 (stop は None) とその先。 自動の値だけ、手の値だけ、両方の配置。 両方で止まる位置は MovesCorrectedPosition
```

`messages.rs` のテストに、Global Constraints の文と一字一句同じであることを足す。

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-core onset_plan`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core onset_plan` と `cargo test -p vox-app messages`。 既存の O5〜O11 は期待値を変えない
- [ ] **Step 5: 測定する** — 今の `measure_onset_plan_with_3000_notes` に、全音符が自動の値を持つ曲を足して release で走らせ、計画の作成と 1 回の `step` の時間を報告に書く (1 分以内で終わる大きさにする)
- [ ] **Step 6: コミット** — `feat: 補正した音符の発音位置を、聞こえる位置を変えずに直す`

### Task 5: 画面からの通しの確かめと文書

**Files:**
- Test: `crates/vox-app` の S・J・発音位置の線のテストがあるファイル
- Modify: `docs/spec.md` (分割・結合の表と箇条書き、発音位置の修正)、`docs/tech-spec.md` (`SplitNote`・`MergeNotes`・`MoveNoteOnset`、操作の計画)、`docs/glossary.md` (同じコマンド、計画、`OnsetStop` の行)
- Modify (#266 のレビューの残り): `docs/tech-spec.md` の時間マップの計算量の「別の条件の測定」(約 155 ms) を「データの条件は記録にない」に、ADR 0046 の性能の節に「合成データ (1000 Hz、フレームの間隔 1 ms)」を、`docs/glossary.md` の `PlanMemo` の説明に解析値に戻すコマンドを足す
- Create: `docs/thoughts/2026-12-25-f138-plan-decisions.md` は計画と一緒に書いてある。 実装で変えた判断があれば足す

- [ ] **Step 1: 画面のテストを書いて通す** — 自動の値を持つ音符で、S と J が履歴を 1 段だけ増やし、白い線の理由になる手の値が付かないこと。 解析のフレームの値がないときは S と J が何もせず、メニューの項目が選べないこと。 発音位置の線が補正のために止まったとき、新しい文が出ること
- [ ] **Step 2: 文書を直す** — `docs/spec.md` には、補正した音符でも聞こえる位置が変わらないこと、発音位置を直した後に補正をかけ直すと直した位置から計算し直すこと、線が補正のために止まったときの文を書く。 自動の値を書く補正がまだないことは、今の書き方にそろえて tech-spec だけに書く。 各文を実装と突き合わせる
- [ ] **Step 3: 残りの `f138` のコメントを探す** — `grep -rn 'f138' crates` で、済んだ予定を書いたコメントが残っていないこと
- [ ] **Step 4: 検査** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
- [ ] **Step 5: コミット** — `docs: 補正した音符の分割・結合・発音位置の修正を文書に加える`
