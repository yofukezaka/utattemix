# 動かない補正でタイミングの記録を変えない (f182) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 選んだ音符だけの補正で音符が 1 つも動かないときに、タイミングの記録を変えないようにし、余分な「線とずれた」の判定をなくす。

**Architecture:** 計画 (`Planned`) に、例外の音符 (対象の手で決めた音符のうち、「今のまま」にせず、動く量が 0 でないもの) の有無を足す。 `plan_correction_of_notes` が、記録を書く条件を満たすときだけ `record_after_selected` を呼ぶ。

**Tech Stack:** Rust、vox-core。 依存は増やさない。

**Spec:** [f182](../specs/2026-12-25-f182-timing-record-keep.md)、[design doc](../specs/2026-12-25-timing-record-keep-design.md)、Issue #385

## Global Constraints

- 記録を変えない条件は、design doc の `### 言葉` と `### 記録を変えない条件` を正本とする
- 全体の補正、自動の値、K と T の数え方、音高の補正、`TrackTimingResult`、`has_timing_off_the_lines`、保存形式、画面の文は変えない
- 既存のテストは変えない (R6)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- `docs/spec.md` と `docs/glossary.md` は変えない
- コミットメッセージは `<種別>: <要約>` の形で、要約は日本語

## Review Focus

追加で見つかったものはない。 記録の有無、線のずれの有無、選んだ外の動きの有無、無音・手で決めた音符・短い音符の組み合わせは、R1〜R5 のテストに入れる。

## 「実装計画で決めること」への答え

| 項目 | 決定 |
| --- | --- |
| 条件を判定する場所 | `correction_plan.rs` の `Planned::rewrites_record(&self) -> bool`。 `plan_correction_of_notes` が `Corrected` のときに見る。 偽なら `TimingRecordChange::Keep` |
| 例外の音符の有無を渡す形 | `Planned` のフィールド `hand_placed_moved: bool`。 `record_after_selected` の引数は変えない (既存のテストを変えないため) |
| `record_after_selected` のコメント | 行の番号で指すのをやめ、「記録を変えない条件に当たらないときだけ呼ぶ」ことと、置き換え・足す・共通の細かさ・変えないの規則がこの関数にあることを書く |
| テストの置き場所 | `correction_plan_tests.rs` の V14 の節の後に「f182」の節を足す。 具体値は Task 1 の表 |

---

### Task 1: 動かない補正で記録を変えない

**Files:**
- Modify: `crates/vox-core/src/correction_plan.rs`、`crates/vox-core/src/timing_record.rs` (コメントだけ)
- Modify: `docs/tech-spec.md` (`### タイミングの補正の計画` の「選んだ音符の補正」の項目)
- Test: `crates/vox-core/src/correction_plan_tests.rs`

**Interfaces (Produces):**

```rust
// struct Planned に足す
/// 対象の手で決めた音符のうち、今のままにせず、動く量が 0 でないものがある。 手の値を消すと新しい線の位置に戻る。
hand_placed_moved: bool,

/// 選んだ音符の補正で、タイミングの記録を書き換えるか。
/// K が 1 以上、または、`others_moved` が偽で `hand_placed_moved` が真のとき。
fn rewrites_record(&self) -> bool;
```

**テストの共通の値:** 既存の `Song`・`note`・`muted`・`span`・`is_off` を使う。 16 分の線は 1024 フレーム、8 分の線は 2048 フレームごと。 小節の頭 0.03125 秒は 256 フレーム、0.125 秒は 1024 フレーム (16 分の線 1 本分)。

- `STAY` = `note(1, 8320, 9920)`: 小節の頭が 0 でも 0.03125 秒でも、最も近い線から 128 フレームで、動かない
- `HAND` = `note(2, 16864, 18464)`: 小節の頭 0 で 16384、0.03125 秒で 16640 (差 -224) に合う。 全体の補正の後に `edit` で `manual = span(16600, 1600)` を入れる
- `MOVE` = `note(3, 25056, 26656)`: 小節の頭 0 で 24576、0.03125 秒で 24832 (差 -224) に合う

以下、「全体」は `correct(1.0, Sixteenth)`、「選ぶ」は、断りがなければ強さ 1.0・`Eighth` の `correct_notes`。 「前の記録」は `timing_record(0.0, Sixteenth)`、「今の記録」は `timing_record(0.03125, Eighth)`。

- [ ] **Step 1: 失敗するテストを書く**

`f182_r1_a_correction_that_moves_nothing_keeps_the_record` (R1、R7)。 各行で、全体 (小節の頭 0) → 選ぶ → 記録が前の記録、K が 0、T が表の値、選んだ音符の音高が `Some(6020.0)`、`heard_start` が表の値。 自動の値 (`values`) が選ぶ前後で同じ。 続けて `set_tempo(Some(0.125))` で `!is_off`。

| 場合 | 音符 | 選ぶ | T | 選んだ音符の聞こえる開始 |
| --- | --- | --- | --- | --- |
| 短い音符 | `note(1, 8672, 10272)`、`note(2, 10272, 10912)` | 2 | 0 | 9792 |
| 手で決めた音符 | `note(1, 8672, 10272)`、`HAND` (全体の後に手で決める) | 2 | 1 | 16600 |
| 線に近い音符 | `note(1, 8672, 10272)`、`note(2, 16484, 18084)` | 2 | 0 | 16484 |
| 無音の音符 | `note(1, 8672, 10272)`、`muted(note(2, 16864, 18464))` | 2 | 0 | 16864 |

`f182_r2_nothing_moved_anywhere_keeps_the_record_or_its_absence` (R2)。 選んだ外に動いている音符がない。 全体をかけてから `set_tempo(Some(0.03125))` して選ぶと、前の記録のまま。 全体をかけずに選ぶと、記録は `None` のまま。

| 場合 | 音符 | 選ぶ |
| --- | --- | --- |
| 動かない音符 | `STAY`、`note(2, 16512, 18112)` | 2 |
| 前の値を持つ「今のまま」の音符 | `timed_by_hand(note(1, 8400, 10000), span(8400, 1600))`、`quantized(note(2, 10000, 11600), span(10080, 1600))` | 2 |

「今のまま」の場合は、選んだ後も音符 2 の値が `Some((10080, 1600))` であることも確かめる。

`f182_r3_a_hand_placed_note_that_would_follow_the_new_lines_sets_the_record` (R3)。 音符は `STAY` と `HAND`。 全体 → 手で決める → `set_tempo(Some(0.03125))` → 選ぶ。

| 変える点 | 選ぶ | 記録 |
| --- | --- | --- |
| なし | 2 | 今の記録 |
| なし | 1、2 | 今の記録 |
| 全体をかけない (記録なし) | 2 | 今の記録 |
| `MOVE` を足す (選んだ外で動いている音符が 1 個) | 2 | 前の記録 |
| 強さ 0.004 (動く量 -1) | 2 | 今の記録 |
| 強さ 0.002 (動く量 0) | 2 | 前の記録 |
| 手で決めるときに無音にもする (「今のまま」) | 2 | 前の記録 |

今の記録になる行では、続けて手の値を消しても `!is_off`。 強さ 1.0 の行では、音符 2 の値が `Some((16640, 1600))`。

`f182_r4_the_old_record_reports_after_the_hand_value_is_removed` (R4)。 全体 → 手で決める → `set_tempo(Some(0.03125))` → 音符 2 だけを選ぶ → 記録は前の記録。

| 音符 | 手で決める | 手の値を消す前 | 消した後 |
| --- | --- | --- | --- |
| `STAY`、`note(2, 9920, 10560)`、`note(3, 16864, 18464)` | 3 を `span(16600, 1600)` | ずれていない | ずれている |
| `note(1, 8672, 10272)`、`note(2, 10272, 10912)` | 1 を `span(8192, 1600)` | ずれている | ずれている |

`f182_r5_a_moved_note_writes_the_record_with_unmoved_and_hand_placed_notes` (R5)。 音符は `STAY`、`HAND`、`MOVE`。 全体 → `HAND` を手で決める → 1、2、3 を選ぶ。

| 小節の頭 | 足す音符 | 記録 |
| --- | --- | --- |
| 0.03125 | なし | 今の記録 |
| 0.03125 | `note(4, 33248, 34848)` (選ばない) | 前の記録 |
| 0.0 | `note(4, 33248, 34848)` (選ばない) | `timing_record(0.0, Eighth)` |

どれも K は 1、T は 1。 さらに、`STAY` と `MOVE` だけの曲で、全体 → `set_tempo(Some(0.03125))` → 1、3 を選ぶ。 強さ 0.002 で K が 0・前の記録、0.004 で K が 1・今の記録。

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-core f182`
Expected: R1、R2、R3、R4、R5 (強さ 0.002) が、記録の `assert_eq!` で FAILED。 特に R1 と R4 は、表の全行が直す前のコードで失敗することを、行ごとに確かめて報告に貼る (先に落ちた行で止まるため、行を絞って実行してよい。 絞りはコミットしない)。

- [ ] **Step 3: 実装する**

`Planned` のフィールドと `rewrites_record` を足し、`plan_correction_of_notes` で使う。 `hand_placed_moved` は `plan.notes`・`self.notes`・`targets` から求める。 `record_after_selected` のコメントを直す。 動きは変えない。

- [ ] **Step 4: 成功を確かめる**

Run: `cargo test -p vox-core` → 既存のテストを変えずに全部成功。
Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` → 指摘なし。

R3 と R5 のうち直す前から成功する行は、`rewrites_record` の条件の変異 (`others_moved` の項を外す、`hand_placed_moved` の項を外す、K の条件を外す) でテストが落ちることを確かめ、変異を戻す。

- [ ] **Step 5: `docs/tech-spec.md` を直す (R8)**

「選んだ音符の補正」の項目の「`Corrected` でなければ変えない。」の後に、次の 2 つを足す。 動かした音符 (`moved`) がなければ変えない (記録がなければ「なし」のまま)。 例外として、対象の手で決めた音符に、今のままにせず動く量が 0 でないものがあり、対象でない音符に自動の値で動いているもの (手で決めた音符を除く) がなければ、今の記録に置き換える。 続く文は、動かした音符があるときの規則と読めるようにする。

- [ ] **Step 6: コミットする**

`fix: 選んだ音符が 1 つも動かない補正でタイミングの記録を変えない (#385)`
