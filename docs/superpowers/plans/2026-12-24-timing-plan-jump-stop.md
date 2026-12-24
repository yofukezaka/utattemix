# 操作の計画を、音符が跳ぶ手前で止め、右端の理由の順を直す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `TimingPlan` の範囲を、どの音符も跳ばない所までにし、右端の操作では列の先頭が伸び縮みできないこと (11・12) をほかの理由より先に返す (Issue #356、f176)。

**Architecture:** `Operation::reach` は、式の幅ごとに解いた配置 (`LinearSpan`) を持っている。 前の幅の最後の配置と、次の幅の最初の配置を比べ、跳べば手前で止める。 解く回数は増やさない。 13・14 の原因の音符は、範囲の端の版とも比べる。 右端の 11・12 は、`stop` の最初と、基準の版が M0 と違う分岐で、列の先頭だけを見て返す。

**Tech Stack:** Rust、vox-core、`vox_model::PlacementSolver`

**Spec:** [f176](../specs/2026-12-24-f176-timing-plan-jump-stop.md)。 規則の正本は [design doc](../specs/2026-12-22-phase3-timing-edit-design.md) の `### 操作の共通の決まり: 動かせる範囲` と `### 理由の文の一覧`

## Global Constraints

- 変えるのは `crates/vox-core/src/timing_plan.rs`、`crates/vox-core/src/timing_plan_tests.rs`、`docs/tech-spec.md` だけ。 `command.rs`・`session.rs`・`lib.rs` と vox-model は変えない (別のセッションが #247 で触っている)
- 公開の型と名前、`TimingStop` の種類と `priority()` の数 (design doc の番号 1〜14) を変えない
- 跳ぶ: 隣り合う δ の配置で、どれかの音符の開始か終わりが **1 フレームより大きく** 動くこと。 1 フレームちょうどは跳びではない。 選んだ音符と、手で決めていない音符も含む
- 本体と ← / → の理由の順は変えない
- 期待値を変えてよい既存のテストは、f176 の `### 以前の feature からの意図した変更` に挙げたものだけ。 ほかが落ちたら、テストを直さずに止まって報告する
- 総当たりの照合は、本番のコードを使わずに、design doc の文から別に書く
- コード内の名前は英語、コメントは日本語

## 実装計画で決めること (Issue の同名の節への答え)

| 項目 | 答え |
| --- | --- |
| 跳ばない条件を速く調べる手順 | 式が同じ幅の中では、位置の傾きは -1〜1 なので跳ばない。 幅の境目だけを、前の幅の配置を `u = width` で、次の幅の配置を `u = 0` で見て比べる。 `solve` は足さない (Task 1) |
| 総当たりの `holds` と `range` のどちらに足すか | `range`。 跳ぶかどうかは 1 つの δ では決まらないため。 `holds` を直接呼ぶ `p4_the_range_does_not_jump_over_a_break_right_next_to_zero` はそのまま残る。 `p4_the_range_ends_at_the_first_break_even_if_a_far_delta_holds` と `p4_the_range_ends_before_a_break_that_doubling_steps_would_skip` は、コメントの「すべての条件をまた満たす」を「跳ばないことのほかの条件をまた満たす」に直す |
| 速さの確かめ方 | `measure_timing_plan_with_3000_notes` を release で、直す前と後に同じ機械で動かして比べる。 `solve_linear` の回数が増えないことと、`plan_timing` の最小の時間が 2 割を超えて延びないことを見る (Task 3) |
| 右端の順の持ち方 | `priority()` は変えない。 `stop` の最初で列の先頭を調べ、11 か 12 に当たればそれを返す (Task 2) |
| 跳ぶ配置の例 | 下の `## 跳ぶ配置の例` の 4 つ |
| 期待値を変えるテスト | Task 2 の Step 1 の 3 つ (意図した変更の表の 1・2 行目) と、総当たりの照合 (3 行目) |
| 具体値と置き場所 | 各タスクに書く。 すべて `timing_plan_tests.rs` |

## 跳ぶ配置の例

200 Hz (`SMALL_RATE`)。 数は (元の開始, 元の終わり, 手の値 (開始, 長さ))。

| 名前 | N | 音符 | 操作 | 範囲 | 止まった理由 |
| --- | --- | --- | --- | --- | --- |
| A: 値の側へ跳ぶ | 189 | `(23,73,(23,50)), (74,117,(74,43)), (140,189,(91,79))` | `[2]` 本体 | `(-30, 13)` | 上: `DisplacedNoteMove(After)`、下: `PreviousAtMinimum` |
| B: M0 の位置へ跳んで戻る | 242 | `(4,89,(4,85)), (108,161,(168,57)), (173,217,(169,47)), (219,225)` | `[2]` 本体 | `(-3, 0)` | 下: `DisplacedNoteMove(After)`、上: `GapToNextMove` |
| C: 0 から 1 フレームで跳ぶ | 254 | `(5,73), (75,116,(25,88)), (117,126), (143,172), (174,244,(174,70))` | `[1]` 本体 | `(-4, 0)` | 上: `DisplacedNoteMove(After)`、下: `HeadGap` |
| D: 右端 | 260 | `(24,103,(77,88)), (105,142), (142,184,(119,64)), (186,195), (201,253,(204,34))` | `[1]` 右端 | 片側が 22 で止まる | その側: `DisplacedNoteRightEdge(_)` |

直す前の範囲は、A が `(-30, 44)`、B が `(-125, 0)`、C が `(-4, 48)`。

## Review Focus

- **跳ぶ条件とほかの条件が同じ δ で破れる**: 今までの条件の理由 (1〜12) が先に返り、跳びだけのときに 13・14 になる → Task 1 の総当たりの照合
- **止まって離し、もう一度同じ向きに動かす**: 進まず、理由が返る。 理由が空にならない → Task 1 の J4 の照合
- **0 から ±1 で跳ぶ**: その向きの範囲が 0 で、反対の向きには動かせる → 例 C
- **曲の端の近くの大きな値や、幅が 0 の区間**: 桁あふれせず、無限に続かない → 既存の `p4_huge_values_stay_inside_the_range` を変えずに通す
- **離れた列を複数選んだ右端**: 後ろの列の先頭だけが短くても 11・12 が返る → Task 2 の表

---

### Task 1: 跳ぶ手前で止め、理由を返す

**Files:**
- Modify: `crates/vox-core/src/timing_plan.rs` (モジュールの説明、`reach`、`stop`、`displaced_stop`、`plan_timing` の基準の版が違う分岐)
- Test: `crates/vox-core/src/timing_plan_tests.rs`

**Interfaces:**
- Consumes: `PlacementSolver::solve_linear(&[Option<LinearSpan>]) -> (Vec<LinearSpan>, u64)` (幅は、同じ式のまま進める最後の u)
- Produces:
  - `fn jumps(before: &[OutputSpan], after: &[OutputSpan]) -> bool` (`timing_plan.rs` の非公開の関数。 テストから `super::` か `crate::timing_plan::` で呼べる見え方にする)
  - `fn displaced_stop(&self, spans: &[OutputSpan], edge: &[OutputSpan]) -> Option<TimingStop>`。 `edge` は、基準の版が違うときは M0、同じときは範囲の端の版

- [ ] **Step 1: 失敗するテストを書く**

```rust
#[test]
fn j1_a_move_of_one_frame_is_not_a_jump() {
    let at = |start: i64, len: u64| OutputSpan { start: TrackFrame(start), len: FrameCount(len) };
    let before = [at(100, 50), at(200, 50)];
    // 開始も終わりも 1 フレームまで。
    assert!(!jumps(&before, &[at(101, 50), at(200, 50)]));
    assert!(!jumps(&before, &[at(99, 52), at(200, 50)]));
    // 開始が 2 フレーム (終わりは 1 フレーム)。
    assert!(jumps(&before, &[at(100, 50), at(202, 49)]));
    assert!(jumps(&before, &[at(98, 51), at(200, 50)]));
    // 終わりだけが 2 フレーム。
    assert!(jumps(&before, &[at(100, 52), at(200, 50)]));
    assert!(jumps(&before, &[at(100, 48), at(200, 50)]));
}
```

  - `j1_the_range_ends_before_a_note_jumps`: 例 A〜D の `stops` が表のとおり。 A では、端の隣の配置も literal で確かめる: δ 13 の配置が `[(23,63),(87,43),(140,49)]`、δ 14 が `[(23,64),(88,20),(110,79)]`。 B では δ -3 が `[(4,85),(148,20),(170,47),(219,6)]`、δ -4 が `[(4,85),(147,24),(173,44),(219,6)]` (3 番目が M0 の 173 へ戻る)。 D の反対側の端と、前後の別は、総当たりの素朴な計算の結果を見て literal で書く
  - `j4_dragging_again_from_the_stop_goes_no_further`: A は `step(13)` を当てた曲で `stops` が `((-43, 0), PreviousAtMinimum, DisplacedNoteMove(After))`、B は `step(-3)` を当てた曲で `((0, 0), DisplacedNoteMove(After), GapToNextMove)`
  - 総当たりの照合
    - `Naive::range`: 前の δ の配置 (最初は基準の版) と比べ、開始か終わりが 1 フレームより大きく動いたら止める。 `jumps` は使わずに書く。 跳びだけで止まった向きを `NaiveRange` に持つ
    - `displaced_fact`・`named_notes`: 判定する版の開始が、M0 か範囲の端の版のどちらかと違うもの
    - `check_stops`: 跳びだけで止まった向きでは、原因が 13 (本体) か 14 (右端) である。 その端の値を書いた曲で計画を作り直すと、同じ向きの範囲が 0 で、原因が返る (J4)
    - `check_inside`: 範囲の中の隣り合う δ で、どの音符の開始も終わりも 1 フレームまでしか動かない (J2)。 `range` の結果に頼らず、配置から調べる
    - `Tally` に跳びで止まった数を足して出力し、乱数の曲で 0 でないことを確かめる
  - 上の表の、2 つのテストのコメントを直す

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-core --lib timing_plan`
Expected: `jumps` がなくコンパイルできない。 常に `false` を返す仮の `jumps` を置くと、例 A が `(-30, 44)`、B が `(-125, 0)`、C が `(-4, 48)` で落ち、乱数の曲の範囲の照合も落ちる

- [ ] **Step 3: `timing_plan.rs` を直す**

  - `reach`: 幅ごとの配置を持ち越し、幅の境目で `jumps` を調べる。 今までの条件が破れる方が先ならそちらで止める。 跳ぶときは、前の幅の最後の δ を返す。 `u64` の幅を `i128` で計算し、桁をあふれさせない
  - `displaced_stop`: 開始が M0 か `edge` のどちらかから変わる音符を原因にする
  - モジュールの説明に、跳ぶ手前で止めることと、幅の境目だけを調べればよい理由を足す

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p vox-core --lib timing_plan`
Expected: PASS。 乱数の曲の出力で、跳びで止まった数が 1 以上

- [ ] **Step 5: 変異で確かめる**: `jumps` のしきい値を 2 にする、終わりを見ない、`displaced_stop` の `edge` との比較を外す。 どれも、追加したテストが落ちる。 元に戻す

- [ ] **Step 6: 全テスト・fmt・clippy を通してコミット**: `feat: 操作の計画を、音符が跳ぶ手前で止める (#356)`

### Task 2: 右端で、列の先頭が伸び縮みできないことを先に返す

**Files:**
- Modify: `crates/vox-core/src/timing_plan.rs` (`plan_timing` の基準の版が違う分岐、`stop`、`column_head_stop`、`head_gave_way`)
- Test: `crates/vox-core/src/timing_plan_tests.rs`

**Interfaces:**
- Consumes: Task 1 の `displaced_stop(spans, edge)`
- Produces: `fn column_heads_stop(&self, spans: &[OutputSpan], direction: i64) -> Option<TimingStop>`。 本体の操作では `None`。 右端では、どれかの列の先頭が伸ばせなければ `SelectedNotStretchable`、なければ、縮める向き (`direction < 0`) でどれかの列の先頭の `spans` の長さが最短なら `SelectedAtMinimum`

- [ ] **Step 1: 失敗するテストを書く**

`j5_right_edge_reports_a_column_head_that_cannot_change_first`: 1000 Hz、N は書いてなければ 3000。 範囲はどれも `(0, 0)`。

| 同時に当たる理由 | 音符 | 選択 | 縮める向き | 延ばす向き |
| --- | --- | --- | --- | --- |
| 11 と 1 | `(1000,1040), (1040,1080)` | 1 | 11 | 11 |
| 11 と 4 | `(1000,1040), (1040,1140)` | 1 | 11 | 11 |
| 11 と 7 | `(1000,1040), (1100,1400,(1050,300))` | 1 | 11 | 11 |
| 11 と 10 | `(1000,1040)`、N 1040 | 1 | 11 | 11 |
| 11 と 14 | `(1000,1300,(1300,300)), (1300,1340), (1340,1640)` | 2 | 11 | 11 |
| 12 と 1 | `(1000,1100), (1100,1140)` | 1 | 12 | 1 |
| 最短の 1 フレーム上 | `(1000,1101), (1101,1141)` | 1 | 1 | 1 |
| 12 と 4 | `(1000,1100), (1100,1140,(1100,40))` | 1 | 12 | 4 |
| 最短の 1 フレーム上 | `(1000,1101), (1101,1141,(1101,40))` | 1 | 4 | 4 |
| 12 と 10 | `(1000,1100)`、N 1100 | 1 | 12 | 10 |
| 最短の 1 フレーム上 | `(1000,1101)`、N 1101 | 1 | 10 | 10 |
| 12 と 14 | `(1000,1300,(1300,300)), (1300,1600), (1600,1900)` | 2 | 12 | 14 (前) |
| 後ろの列の先頭だけが伸ばせない | `(1000,1300), (1300,1340), (1500,1540)` | 1、3 | 11 | 11 |
| 後ろの列の先頭だけが最短 | `(1000,1300), (1300,1340), (1500,1600)` | 1、3 | 12 | 1 |
| 11 と 12 が別の列 | `(1000,1100), (1400,1440)` | 1、2 | 11 | 11 |
| 同じ (逆の並び) | `(1000,1040), (1400,1500)` | 1、2 | 11 | 11 |

  - 期待値を直す既存のテスト
    - `p9_a_column_head_that_would_have_to_move_its_start`: `rigid` の上の向きが `SelectedNotStretchable`
    - `p9_a_displaced_note_before_the_selection`、`p9_a_base_that_differs_comes_before_every_other_reason`: 右端の下の向きが `SelectedAtMinimum`。 上の向きは今のまま。 後者は名前と内容が合わなくなるので、名前か説明を「本体では」に合わせる
  - 総当たりの照合
    - `check_stops`: 右端で、列の先頭 (`is_column_head`) のどれかが伸ばせなければ、どちらの向きも 11。 なければ、縮める向きで、列の先頭のどれかが最短 (基準の版が違えば M0、同じなら範囲の端の版の長さ) のとき 12。 どちらでもなければ 11・12 は返らない
    - `check_advice`: 右端の「1 つ足すだけで広がる」の条件を外し、代わりに「範囲が広がらないまま、たどった先のどれかが 11・12 で終わることはない」を確かめる (J6)。 本体の条件は変えない。 コメントも、設計を見直した後の内容に直す

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-core --lib timing_plan`
Expected: 表の 11 と 1、11 と 10、12 と 1 などが、直す前の理由 (1、10、1 など) で落ちる

- [ ] **Step 3: `column_heads_stop` を実装し、`stop` の最初と、基準の版が違う分岐の両方で使う**

  先に調べるので、`stop` の中の `column_head_stop` と `head_gave_way` は要らなくなる見込みである。 消して、総当たりが通ることで確かめる。 落ちるなら残し、理由を報告する。 `priority()` の数は変えない

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p vox-core --lib timing_plan`
Expected: PASS

- [ ] **Step 5: 変異で確かめる**: 基準の版が違う分岐で調べない、延ばす向きでも 12 を返す、最初の列の先頭だけを見る。 どれもテストが落ちる。 元に戻す

- [ ] **Step 6: 全テスト・fmt・clippy を通してコミット**: `feat: 右端の操作で、選んだ音符が短いことを先に返す (#356)`

### Task 3: 速さを測り、内部仕様の文書を合わせる

**Files:**
- Modify: `docs/tech-spec.md` (`## 編集と Undo/Redo` の「開始位置と長さを変える操作の計画」の項目)

- [ ] **Step 1: 速さを測る**: `cargo test -p vox-core --release --lib measure_timing_plan -- --ignored --nocapture` を、Task 1 の前のコミットと今の両方で動かし、報告に表で並べる。 ほかの重い処理と同時に動かさない。 `solve_linear` の回数は、範囲が同じ場合は増えないこと。 `plan_timing` の最小の時間が 2 割を超えて延びた行があれば、もう一度測り、それでも延びていれば `DONE_WITH_CONCERNS` で報告する
- [ ] **Step 2: 文書を直す** (f176 の `### 文書`)
  - 範囲の条件: 跳ぶ手前で止めること。 「値から遠ざからない」の読み替えは、design doc に書かれたので、参照に短くする
  - 止まった原因: 右端では 11・12 を先に返すこと、13・14 の原因の音符は M0 か範囲の端の版から開始が変わるものであること。 規則の正本として design doc の `### 理由の文の一覧` を参照する
  - 範囲の求め方: 幅の中では跳ばないので、幅の境目だけを比べること
  - 速さ: 測った数字に合わせる。 既知の問題の記述は残す
  - 「画面からはまだ使わない」の記述は変えない (f121・f122 が直す)
- [ ] **Step 3: `docs/glossary.md` に、変わった名前や意味がないことを確かめる** (`TimingStop` などの行を読む。 なければ変えない)
- [ ] **Step 4: コミット**: `docs: 操作の計画の、跳ぶ手前で止めることと右端の理由の順を書く (#356)`

## 検証項目とタスクの対応

| ID | タスク |
| --- | --- |
| J1、J2、J3、J4 | 1 |
| J5、J6 | 2 |
| J7 | 1、2 (ほかの既存のテストを変えずに通す) |
| J8 | 3 |
