# f089 音符の一括コマンドの積の計算をなくす Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `SetNoteScale`・`SetNotesMuted`・`SetNoteCenters`・`ResetNoteCenters`・`MergeNotes` と `note_edit::set_notes_muted`・`note_edit::merge_notes` の 1 回の適用の計算を O(選択数 + 全音符数) にし、結果は変えない。

**Architecture:** `command.rs` に、解析結果の全音符の識別子を 1 回たどって、選んだ識別子がすべてあるかを確かめ、選んだ識別子の集合 (`HashSet<NoteId>`) を返す補助の関数を 1 つ置く。 5 つのコマンドは、選んだ識別子ごとの `has_note` の代わりにこれを使い、対象かの判定を集合で引く。 `SetNoteCenters` は識別子から値を引く `HashMap` を別に作る (後ろの値が勝つ)。 `note_edit` の 2 つの関数は引数を今のスライスのまま受け、中で集合を作る。 B6 は、テストのときだけ数える「識別子を見た回数」で確かめる。

**Tech Stack:** Rust 標準ライブラリ (`std::collections::{HashSet, HashMap}`、`std::cell::Cell` の `thread_local!`)。 新しい依存は加えない。

**Spec:** `docs/superpowers/specs/2026-12-19-f089-bulk-note-command-cost.md` (design doc: `docs/superpowers/specs/2026-12-19-carryover-perf-and-test-design.md`、Issue #150)

## Global Constraints

- 変えるのは `crates/vox-core/src/command.rs` と `crates/vox-core/src/note_edit.rs` だけ
- 結果、同じ識別子が重なったときの扱い、存在しない識別子で `None` を返す扱い、Undo の単位は今と同じ
- 既存のテストの期待値 (literal) を変えない
- `has_note` を 1 つの識別子だけ確かめる用途 (`SplitNote`・`DrawNoteCurve` など) は変えない。 `ClearNoteCurves` は変えない (f086 = #187 が、本 Issue の補助の関数に寄せる)
- 範囲外: `selected_analysis` (`pitch_correction.rs`)、`replace_notes` の複製・版の比較・レンダリングのキー

## 実装計画で決めること への答え

### 補助の関数の名前、置き場所、集合の型

- `pub(crate) fn selected_note_set(analysis: &VocalAnalysis, notes: &[NoteId]) -> Option<HashSet<NoteId>>` を `crates/vox-core/src/command.rs` の `has_note` の直後に置く
- 中身: 全フレーズの全音符の識別子を 1 回たどって `HashSet<NoteId>` (全音符) を作り、`notes` の各識別子がその中にあるかを引く。 1 つでもなければ `None`。 すべてあれば `notes` の識別子の集合 (重なりは 1 つになる) を返す
- f086 (#187) はまだマージされていないので、本 Issue が同じ役目の関数を 1 つだけ作る (B8 の「本 Issue が先」の側)。 `ClearNoteCurves` をこれに寄せるのは f086 の PR が行う

### `SetNoteCenters` の識別子から値を引く表

- 補助の関数とは別に持つ。 値の検査 (`is_finite`) を先に行い、識別子の列を集めて `selected_note_set` で存在を確かめた後、`centers` を前から順に `HashMap<NoteId, Cents>` に入れる (同じ識別子は後ろの値で上書きされ、今の「後ろの値を使う」と同じになる)
- 別に持つ理由: 補助の関数はほかの 4 つのコマンドと同じ形 (識別子だけ) に保ち、値を持つのは `SetNoteCenters` だけだから

### `note_edit::merge_notes` と `note_edit::set_notes_muted` に集合を渡す形

- 引数は今の `&[NoteId]` のまま。 関数の中で最初に `HashSet<NoteId>` を 1 回作り、`selected` / `differs` はそれを引く
- 理由: 既存の `note_edit` のテストと呼び出し元の形を変えずに済み、集合を作る費用は O(選択数) で目標を満たす。 コマンドの側で作った集合と二重に作ることになるが、どちらも O(選択数)

### B6 の「積に比例しない」を確かめる手段

- `command.rs` に、テストのときだけ数える「識別子を見た回数」を置く:

```rust
#[cfg(test)]
thread_local! {
    pub(crate) static NOTE_ID_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 識別子を 1 回見たことを数える (テストのときだけ)。
#[inline]
pub(crate) fn count_note_id_visit() {
    #[cfg(test)]
    NOTE_ID_VISITS.with(|visits| visits.set(visits.get() + 1));
}
```

- 数える場所: `has_note` が見る音符 1 つごと、`selected_note_set` が見る音符 1 つごとと選んだ識別子 1 つごと、5 つのコマンドの対象かの判定 (集合や表を引く 1 回ごと)、`note_edit::merge_notes` の `selected` と `note_edit::set_notes_muted` の `differs` の 1 回ごと
- `has_note` に数えるのを先に入れて (RED)、今のコードで回数が積に比例することを確かめる
- 大きな入力での時間の比は使わない (負荷で揺れるため)

### B1〜B5 の「この変更の前と同じ」と比べる方法

- 既存のテスト (`pm1_*`・`pm2_*`・`sm5_*`・`sm6_*`・`sm7_*`・`sm_*`・`va1_*` など) を期待値を変えずに通す
- 境界のうち既存のテストで押さえていないもの (同じ識別子の重なり、変わる音符が 0 個と 1 個など) は、新しいテストを、変更の前のコードに対して先に書いて成功することを確かめ (今の振る舞いを literal で固定する)、そのあと変更しても成功し続けることで確かめる

### 各検証項目を確かめる手段

すべて `cargo test -p vox-core command::tests::` で確かめる。 テストは `command.rs` の `mod tests` の、各コマンドの節の末尾に置く。 新しいテストは既存の補助 (`pm_setup`・`sm_setup`・`sc_setup`・`set_centers`・`reset_centers`・`merge`・`mute`・`set_scale`・`manual_of`・`sm_layout`・`sm_note_of`・`modulation_manual`・`drift_manual`) を使う。

| ID | テスト (新規) | 期待値 (literal) |
| --- | --- | --- |
| B1 | `va1_duplicated_ids_are_the_same_as_once` | `sc_setup(.., &[], &[])` に `set_scale(Modulation, &[1, 1, 3], 0.5)` と `set_scale(Drift, &[2, 2], 1.5)` を適用した結果が、それぞれ `&[1, 3]`・`&[2]` を適用した結果と等しい (`modulation_manual(.., 1) == Some(0.5)`、`(.., 2) == None`、`(.., 3) == Some(0.5)`、`drift_manual(.., 2) == Some(1.5)`)。 `set_scale(Modulation, &[1, 9], 0.5)` と `set_scale(Modulation, &[1], f64::NAN)` は `None` (既存の `va1_rejects_non_finite_and_unknown_notes` が押さえていればそれを確かめ、なければ足す) |
| B2 | `sm7_duplicated_ids_and_one_changed_note` | `sm_setup(.., sm_standard())` に `mute(&[2, 2], true)` → 音符 2 だけ `muted == true`、1・3 は `false`。 そのドキュメントに `mute(&[2], true)` → `None` (変わる音符 0 個)、`mute(&[2, 9], false)` → `None` (ない識別子) |
| B3 | `pm1_the_later_of_two_values_for_the_same_note_wins` | `pm_setup(.., &[])` に `set_centers(&[(1, 6100.0), (2, 6300.0), (1, 5900.0)])` → `manual_of(.., 1) == Some(Cents(5900.0))`、`(.., 2) == Some(Cents(6300.0))`、`(.., 3) == None`。 `set_centers(&[(1, 6100.0), (9, 6000.0)])` と `set_centers(&[(1, f64::INFINITY)])` は `None` (既存の `pm1_a_non_finite_value_an_unknown_note_or_track_changes_nothing` が押さえていれば足さない) |
| B4 | `pm2_reset_with_duplicated_ids_and_one_manual_note` | `pm_setup(.., &[(1, 6100.0)])` に `reset_centers(&[1, 1, 2])` → `manual_of(.., 1) == None`。 `pm_setup(.., &[])` に `reset_centers(&[1, 2])` → `None` (手動値を持つ音符が 0 個) |
| B5 | `sm5_merge_with_duplicated_ids_is_the_same_as_once` | `sm_setup(.., sm_standard())` に `merge(&[1, 2, 2, 1])` → `sm_layout == vec![vec![1], vec![3]]`。 `merge(&[1, 2, 9])` → `None`。 `merge(&[1, 3])` → `None` (まとめる列 0 個) |
| B6 | `bulk_note_commands_visit_ids_in_proportion_to_the_sum` | 1 つのフレーズに 2000 個の音符 (識別子 1〜2000、長さ 10 フレームで隙間なく並べる。 `next_note_id` は 2001) の解析結果で、識別子 1〜1000 を選んだ 5 つのコマンド (`SetNoteScale(Modulation, 0.5)`、`SetNotesMuted(true)`、`SetNoteCenters` (各 6100.0)、`ResetNoteCenters` (前もって全音符に手動値 6100.0)、`MergeNotes`) をそれぞれ 1 回適用し、`NOTE_ID_VISITS` を適用の前に 0 にして、適用後の値が `<= 12000` (= 4 × (1000 + 2000)) であることを確かめる。 積は 2,000,000 |
| B7 | 既存のテスト全部と `sm5_one_application_of_several_runs_is_one_history_step` | 期待値を変えずに成功 |
| B8 | レビューで確かめる | `selected_note_set` が同じ役目の唯一の関数である |

B6 の音符の値は `pm_note(id, start, end, base)` (`base` は 6000.0) で作ってよい。 `MergeNotes` は隙間なく並ぶので 1000 個が 1 つにまとまる。

## Review Focus

- `SetNoteCenters` の検査の順序: 今のコードは「値が有限でない」か「識別子がない」のどちらか 1 つでもあれば `None`。 順序を変えても結果は同じ `None` であること
- `selected_note_set` が空の選択 (`notes` が空) を受けたとき: 今のコードは `all` が真になり先に進む。 同じく空の集合を返して先に進むこと (各コマンドが変わる音符なしで `None` を返すのは今と同じ)
- `MergeNotes` の `selected` は `timing.manual` を持つ音符で列を切る今の条件を保つ
- `count_note_id_visit` は `#[cfg(test)]` の外では何もしない (本番のコードに数えるための状態を持たない)
- `ClearNoteCurves` と、1 つの識別子の `has_note` の呼び出しは変えない

---

### Task 1: 選んだ識別子の集合を引く形にする

**Files:**
- Modify: `crates/vox-core/src/command.rs` (補助の関数、数える関数、5 つのコマンド、tests)
- Modify: `crates/vox-core/src/note_edit.rs` (`merge_notes`、`set_notes_muted`)

**Interfaces:**
- Produces: `pub(crate) fn selected_note_set(analysis: &VocalAnalysis, notes: &[NoteId]) -> Option<HashSet<NoteId>>`、`pub(crate) fn count_note_id_visit()`、`#[cfg(test)] NOTE_ID_VISITS` (いずれも `command.rs`)。 `note_edit.rs` は `crate::command::count_note_id_visit` を呼ぶ

- [ ] **Step 1: B1〜B5 の新しいテストを書き、今のコードで成功することを確かめる**

表の B1〜B5 のテストを足す。

Run: `cargo test -p vox-core command::tests::`
Expected: PASS (今の振る舞いを固定するテスト。 変更の前に成功することが確かめる内容)

- [ ] **Step 2: B6 のテストと数える関数を足し、RED を確かめる**

`count_note_id_visit` と `NOTE_ID_VISITS` を足し、今の `has_note` の音符 1 つごと、今の対象かの判定 (`notes.contains`・`centers.iter().rev().find`・`targets.contains`・`selected`・`differs`) の 1 回ごとに呼ぶ。 B6 のテストを足す。

Run: `cargo test -p vox-core bulk_note_commands_visit_ids_in_proportion_to_the_sum`
Expected: FAIL (今のコードでは 1 つ目のコマンドで回数が 12000 を大きく超える)。 出力を完了報告に貼る

- [ ] **Step 3: `selected_note_set` を足し、5 つのコマンドと `note_edit` の 2 つの関数を集合で引く形にする**

- `ResetNoteCenters`・`MergeNotes`・`SetNotesMuted`・`SetNoteScale`: `notes.iter().all(|note_id| has_note(..))` を `let selected = selected_note_set(analysis, notes)?;` に替え、対象かの判定を `selected.contains(&note.id)` にする (`MergeNotes`・`SetNotesMuted` は `note_edit` に今の `notes` を渡す)
- `SetNoteCenters`: `### SetNoteCenters の識別子から値を引く表` のとおり
- `note_edit::merge_notes`・`set_notes_muted`: 関数の最初で `let notes: HashSet<NoteId> = notes.iter().copied().collect();` を作り、`selected`・`differs` で引く
- 集合や表を引く 1 回ごとに `count_note_id_visit()` を呼ぶ

- [ ] **Step 4: GREEN を確かめる**

Run: `cargo test -p vox-core`
Expected: 失敗 0 (B1〜B6 と既存のテスト)

Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 警告 0

- [ ] **Step 5: Commit**

```bash
git add crates/vox-core/src/command.rs crates/vox-core/src/note_edit.rs
git commit -m "perf: 音符の一括コマンドで選んだ音符の集合を引き、積の計算をなくす"
```
