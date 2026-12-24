# 解析中の読み込み直し (f178) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 歌ってみたボーカルの解析中に読み込みを元に戻して別のボーカルを読み込んでも、新しいボーカルの解析がすぐに始まり、不要になった解析はキャンセルされるようにする。

**Architecture:** 解析のジョブを `TrackId` だけでなく (`TrackId`, `SourceHash`) の組と歌ってみたボーカルという役割で照合する。 トラックを加えてその解析を新しく始めたときに、編集履歴のどの版にも相手のない解析をキャンセルする。

**Tech Stack:** Rust、vox-core、vox-app (テストだけ)。 依存は増やさない。

**Spec:** [f178](../specs/2026-12-25-f178-reload-during-analysis.md)、[design doc](../specs/2026-12-25-reload-during-analysis-design.md)、Issue #373

## Global Constraints

- `TrackId` の振り方、編集履歴、保存形式、画面の文言は変えない。 歌い出しの探索のジョブとその行も変えない
- 既存のテストの期待値は変えない (R10)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 時間では待たず、`poll` と条件変数で同期する
- 止める解析は、中に入ってから次のジョブを始める (`docs/thoughts/2026-12-25-f135-waiting-set.md` の 4)
- コミットメッセージは `<種別>: <要約>` の形で、要約は日本語

## Review Focus

- 同じファイルを 2 本のトラックに読み込み、2 本目だけを元に戻して B を読み込む: 2 本目の解析だけがキャンセルされ、1 本目は続く
- 自動の解析が無効で、手で始めた A の解析中に A を元に戻して B を読み込む: B は解析中と出ず、手で解析を始められる。 新しい解析が始まっていないので A はキャンセルしない
- キャンセルした A が、止まる前に失敗する: 失敗を知らせない
- A を元に戻して B を読み込み、B も元に戻して A を読み込み直す: キャンセル済みの A の解析は使わず、新しく始める
- 不要な解析と、削除したが元に戻せる解析が同時にある: 不要な方だけをキャンセルする

どれも Task 1 のテストで確かめる。

## 「実装計画で決めること」への答え

| 項目 | 決定 |
| --- | --- |
| 組を指定してキャンセルする関数 | `JobHost::cancel_of::<D>` を `job.rs` に置く (`any_active_of` と同じ形の条件)。 履歴を調べて呼ぶのは `Session::cancel_unreachable_analyses` |
| `apply_now` の中の順 | `vocal_alignments.remove_track` → `auto_analyze_tracks` → 始めたら `cancel_unreachable_analyses` → `waiting_alignments` への追加。 加えた組は履歴にあるので、始めた後にキャンセルしても新しい解析は対象にならない |
| 始めたことの受け取り方 | `auto_analyze_tracks` が、1 つ以上始めたかを `bool` で返す |
| 組の求め方 | `Session::cover_vocal_pair(track)` が、最後に commit した版から歌ってみたボーカルの組を返す。 照合の 4 箇所すべてで使う |
| 既存のテストへの影響 | `analysis_running` の偽を待つ箇所は、どれもトラックがある間の待ちなので影響しない見込み。 全テストの実行で確かめる |
| 治具 | `vocal_alignment_flow_tests.rs` の `Flow` と `LevelEstimator` を `pub(crate)` にして使う。 キャンセルに応えない解析を作れるように `LevelEstimator::ignore_cancel` を足す |
| テストの置き場所 | `crates/vox-core/src/reload_during_analysis_tests.rs` (新規)。 `cancel_of` は `job_tests.rs`、ガイドの ①-2 は `crates/vox-app/src/app_tests/guide.rs` |

---

### Task 1: 解析を組で照合し、不要になった解析をキャンセルする

照合だけ、キャンセルだけでは誤った状態が残る (design doc の `## feature doc`) ため、1 つのタスクにする。

**Files:**
- Modify: `crates/vox-core/src/job.rs`、`crates/vox-core/src/analyze_job.rs`、`crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs` (テストのモジュールの宣言)
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`
- Test: `crates/vox-core/src/reload_during_analysis_tests.rs` (新規)、`crates/vox-core/src/job_tests.rs`、`crates/vox-core/src/vocal_alignment_flow_tests.rs` (治具だけ)、`crates/vox-app/src/app_tests/guide.rs`

**Interfaces (Produces):**

```rust
// job.rs。 定義の型が `D` で、条件に合うジョブにキャンセルを要求する (待たない)
pub(crate) fn cancel_of<D: JobDefinition>(&self, matches: impl Fn(&D) -> bool);
// job.rs。 型が `D` で、キャンセルを要求していないジョブの識別子 (始めた順)
#[cfg(test)]
pub(crate) fn active_ids_of<D: JobDefinition>(&self) -> Vec<JobId>;

// analyze_job.rs。 `track()` をこれに置き換える
pub(crate) fn pair(&self) -> (TrackId, SourceHash);

// session.rs
/// 最後に commit した版の、歌ってみたボーカル `track` の組。 トラックがないか、別の役割なら `None`
fn cover_vocal_pair(&self, track: TrackId) -> Option<(TrackId, SourceHash)>;
/// 編集履歴のどの版にも、組が同じ歌ってみたボーカルのトラックがない解析のジョブをキャンセルする
fn cancel_unreachable_analyses(&self);
/// 返り値は、1 つ以上の解析を始めたか
pub(crate) fn auto_analyze_tracks(&mut self, wanted: impl Fn(&Track) -> bool) -> bool;
/// `source` を足す
pub(crate) fn analysis_failed(&mut self, track: TrackId, source: SourceHash, track_name: &str,
    failure: AnalysisFailure, events: &mut Vec<SessionEvent>);
#[cfg(test)]
pub(crate) fn active_analyses_for_test(&self) -> Vec<JobId>;
```

`analysis_running`・`analysis_percent` の引数と返り値は変えない。

- [ ] **Step 1: 治具を用意する**

`Flow`・`LevelEstimator` と、使うメソッドとフィールド・`judged_karaoke`・`assert_searched_once` を `pub(crate)` にする。 `LevelEstimator::ignore_cancel(&self, level: i16)` を足す (その大きさの音源は、止まっている間、キャンセルされても `release` まで返らない)。 `active_ids_of` と `active_analyses_for_test` は、テストだけの部品なので先に本実装を置く。 `cancel_of` は、何もしないスタブを置く。

新しいテストのファイルに、音符の数の違うボーカルを作る関数を置く。 `voice(level: i16, notes: usize) -> Vec<u8>`: 48000 Hz のモノラル 16-bit、`note_sequence` で `notes` 個の音符を作り、最初のサンプルだけを `level` に置き換える (`LevelEstimator` が見分けるため)。 A は `(1, 1)`、B は `(2, 2)`、C は `(3, 3)`。

- [ ] **Step 2: 失敗するテストを書く**

`job_tests.rs`: `cancel_of_flags_only_the_matching_jobs_of_the_type` (型が同じで条件に合うもの、型が同じで合わないもの、型が違うもの)。

`reload_during_analysis_tests.rs`。 「続く」「キャンセルされた」は `active_analyses_for_test` に識別子があるかで、「行が消えた」は `jobs()` で確かめる。

| テスト | 操作と期待値 |
| --- | --- |
| `r1_r2_the_new_vocal_is_analyzed_while_the_old_job_is_still_stopping` | A を `ignore_cancel` して止める → `undo` → B を読み込む。 A の行が残ったまま B の解析が動いている。 B の `TrackId` は 1。 A を放さずに B の解析が終わり、音符は 2 個、履歴は 2。 A を放すと行が消え、音符は 2 個、履歴は 2 のまま。 `AnalysisFailed` は 1 つも出ない |
| `r2_a_cancelled_job_that_fails_is_not_reported` | 上と同じで、A を `fail` にしてから放す。 `AnalysisFailed` は出ない |
| `r1_the_old_job_ending_before_the_new_track_is_added_changes_nothing` | A を元に戻し、A の解析が終わってから B を読み込む。 A の終わりでは履歴が 0 のまま。 B の音符は 2 個 |
| `r3_every_unreachable_job_is_cancelled` | A (1) と B (2) を止める → `undo` 2 回 → C を読み込む。 A も B もキャンセルされて行が消え、C だけが動く |
| `r3_a_job_is_cancelled_after_a_karaoke_took_its_track_id` | カラオケが別のファイルの場合と A と同じファイルの場合。 A を元に戻してカラオケを読み込んだ時点では A は続き、B を読み込むとキャンセルされる |
| `r4_jobs_of_present_and_restorable_vocals_go_on` | 今ある A、解析済みの A の解析し直し、`RemoveTrack` で消した A の 3 通り。 B を読み込んでも同じ識別子のジョブが続く |
| `r4_only_the_unreachable_job_is_cancelled_beside_a_removed_vocal` | A を止めて読み込み、C を止めて読み込んで `undo`、A を `RemoveTrack` → B を読み込む。 A は続き、C はキャンセルされる |
| `r4_the_same_file_on_two_tracks_is_told_apart` | A を 2 本 (1 と 2) → `undo` → B を読み込む。 1 の解析は続き、2 の解析だけがキャンセルされる |
| `r5_undo_alone_keeps_the_job_and_redo_uses_its_result` | `undo` の後も同じジョブが続く → `redo` で `analysis_running(1)` が真 → 放すと音符は 1 個。 始めた解析は 1 回 |
| `r5_loading_failing_or_cancelling_the_next_vocal_keeps_the_job` | B の読み込みを始めて `poll` する前、読めないファイルで失敗した後、キャンセルした後の 3 通りで A のジョブが続き、`redo` で戻せる |
| `r6_reloading_the_same_content_uses_the_running_job` | 名前だけが違う同じ内容を読み込む。 同じジョブが続き、`start_analysis(1)` は `None`、始めた解析は 1 回。 放すと音符は 1 個 |
| `r6_reloading_two_vocals_in_order_uses_both_jobs` | A と B を元に戻して A を読み込むと両方続き、B も読み込むと両方続く。 始めた解析は 2 回。 音符は 1 個と 2 個 |
| `r6_a_cancelled_job_is_not_reused` | A → `undo` → B → `undo` → A。 新しいジョブが A に始まり、最初の A のジョブとは識別子が違う。 音符は 1 個 |
| `r7_a_vocal_with_the_same_track_id_does_not_show_the_old_job` | `auto_analyze` を無効にし、A の解析を手で始めて止める → `undo` → B を読み込む。 `analysis_running(1)` は偽、`analysis_percent(1)` は `None`、`analyzing_export_tracks()` は空、`can_start_analysis(1)` は真。 A は続く。 A が失敗しても知らせず、手で始めた B の解析は音符 2 個になる。 `undo` の前は、順に真、`Some(0)`、`[1]`、偽 |
| `r7_a_karaoke_with_the_same_track_id_is_untouched_by_the_old_job` | カラオケが別のファイル・A と同じファイル × A の解析が成功・失敗の 4 通り。 判定は止めたままにする。 動いていない・`None`・空、`AnalysisFailed` は出ず、カラオケの `analysis` は `None`、履歴は 1 のまま |
| `r7_the_failure_of_a_present_vocal_is_reported` | A がある間の失敗は `AnalysisFailed` が 1 つ |
| `r8_the_new_vocal_is_searched_once_after_its_analysis` | `judged_karaoke` の後に A を止めて `undo` → B を止めて読み込む。 B は待ちで、探索は 0 回。 B を放すと `assert_searched_once` (`Flow::held_vocal` の音源を使う) |
| `r9_a_load_finished_during_a_drag_takes_effect_on_release` | A を元に戻し、`begin_transaction` → B の読み込みが終わる。 A は続き、始めた解析は 1 回。 `commit_transaction` の後、B の解析が動き、A はキャンセルされる |

`app_tests/guide.rs`: `f178_the_guide_does_not_show_the_analysis_of_an_undone_vocal`。 自動の解析が無効な治具で、A の解析を手で始めて止めると `cover_vocal_step` は `Analyzing { percent: 0 }`。 `undo` して別の内容の B を読み込むと `NotAnalyzed`。

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p vox-core reload_during_analysis`、`cargo test -p vox-core cancel_of`、`cargo test -p vox-app f178`
Expected: `r1_r2`、`r3` の 2 つ、`r4` の後の 2 つ、`r6_a_cancelled_job_is_not_reused`、`r7` の最初の 2 つ、`r8`、`r9`、`cancel_of`、`f178` がアサーションで落ちる。 残り (今までどおりの動き) は通るので、実装の後に変異で確かめる。 予想と違う結果は、理由を報告に書く。

- [ ] **Step 4: 実装する**

- `analysis_running`・`analysis_percent`・`complete_analysis`・`analysis_failed` を `cover_vocal_pair` での照合に変える。 `complete_analysis` と `analysis_failed` は `cover_vocal_pair(track) == Some((track, source))` のときだけ反映・通知する
- `cancel_unreachable_analyses` は、`history.versions()` の歌ってみたボーカルの組を集合に集め、`cancel_of::<AnalyzeJob>` で集合にない組をキャンセルする
- `apply_now` は、表の順で、`auto_analyze_tracks` が真を返したときだけ `cancel_unreachable_analyses` を呼ぶ
- 変えた関数の文書コメント (`start_analysis`、`apply_now` などの「そのトラックの解析」) を、組と役割での照合に合わせる

- [ ] **Step 5: テストが通ること、変異で落ちることを確かめる**

Step 3 のコマンドがすべて通る。 Step 3 で初めから通ったテストは、次の変異で落ちることを確かめて戻す。 変異: (1) `cancel_unreachable_analyses` を、加えた組以外をすべてキャンセルする形にする (`r4` の最初)、(2) 動いている解析を使うときも呼ぶ (`r6` の 2 本)、(3) `undo` で呼ぶ、または履歴のうち今の版だけを見る (`r5`)、(4) `analysis_failed` が常に知らせない (`r7` の最後)。

- [ ] **Step 6: 文書を直す**

- `docs/spec.md` の `## 自動解析`: 1 項目を足す。 内容は、解析の間にボーカルの読み込みを元に戻しただけなら解析は続き、解析が終わる前に「やり直す」で戻せば結果が入ること、別のボーカルを読み込むと前の解析をやめて新しいボーカルを解析すること
- `docs/tech-spec.md` の `## スレッド設計` の、解析のジョブの項目と自動の開始の項目: f178 の `### 文書` のとおり
- `docs/glossary.md`: 「解析のジョブ」「解析の開始・動作中・開始できるか」「解析の失敗の通知」の行を、組と役割での照合に合わせる

- [ ] **Step 7: 全体の検査**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて成功。 既存のテストの期待値の変更は 0 件。 新しいテストは `cargo test -p vox-core reload_during_analysis` を 10 回続けて実行し、すべて成功する。

- [ ] **Step 8: コミット**

`fix: 解析中に読み込みを取り消して別のボーカルを読み込んだときも解析を始める (#373)`
