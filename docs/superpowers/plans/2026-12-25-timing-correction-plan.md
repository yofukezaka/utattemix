# タイミングの補正の計画とコマンド Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 狙う線と強さから音符ごとの自動の値を限界の中で決める計画と、音高と一緒に 1 回で書くコマンド、結果の数、線とずれたかの判定を作る (Issue #268)。 画面からは、まだタイミングの補正をかけない。

**Architecture:** 限界と「今のまま」にする音符の判定は、配置の材料 (`NoteLayout`) が見える `vox-model` の時間マップの中に、純粋な関数 `plan_quantizes` として置く。 狙う線、対象、記録、数は `vox-core` の純粋な計画 (`correction_plan.rs`) が決め、広げた 4 つのコマンドの値にする。 コマンドは渡された値を書くだけにする。

**Tech Stack:** Rust、proptest (導入済み)。 新しい依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f139-timing-correction-plan.md` (検証項目 V1〜V17)、design doc `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` の `### 言葉`・`### 補正の計画`・`### 補正の記録と知らせ`・`### 補正の実行`・`### 保存する値`

## Global Constraints

- 総当たりか性質テストで、手で決めた音符が動く、限界を破る、値と置かれた位置が一致しない、などの反例が見つかったら、規則を直さずに、最小の反例を添えて BLOCKED で報告する (設計ステージに戻す)
- 伸び縮みの範囲 (0.5 倍と 2 倍) は `TimeMapParams::stretch_min`・`stretch_max` を参照し、別の定数を作らない
- 計画を求めても版は変わらない。 同じ入力からは同じ結果を返す。 どの入力 (負、巨大、重なる値、壊れたファイルの値) でも panic も overflow もしない
- コマンドは渡された値を書くだけで、限界の判定をしない。 `docs/spec.md` にない画面の変更をしない。 画面からの補正と取り消しの動きは変えない
- 音高の結果は、タイミングの強さと細かさに左右されない。 音高の補正の規則は変えない
- 自動の値があっても「開始が `src` から動いている」とはみなさない。 動いたかは、開始を `src` の開始と比べて決める
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは、境界の両側の値で確かめる
- 識別子は英語、コメントと文書は日本語。 個人のパス・曲名を書かない
- コミットは `<種別>: <日本語の要約>`。 帰属行は、コミットするエージェント自身のセッションの指定に従って付ける

## 実装計画で決めたこと

| 項目 | 決定 |
| --- | --- |
| 1 段目と計算を共有する形 | `decide_offsets` (`time_map/offsets.rs`) を使う。 限界の列だけを `plan_quantizes` が組む |
| 総当たりの大きさ | 音符 2 個と 3 個。 長さ・間・狙い・区別を小さい候補から全部組む (Task 1) |
| 解析のフレームの値がないトラック | 計画を解く必要があるときだけ、前の自動の値と記録を残す (`NoFrames`)。 強さ 0%、テンポなし、推定できないときは、解かずに消せるので消す |
| 状態の優先 | 強さ 0% → テンポなし → 推定できない → フレームの値なし → 計画を求められない → 補正した |
| 狙いの丸め | design doc の手順 1 のとおり、`強さ × (狙う線 − 補正前の位置)` の秒を `TrackTimebase::frame_at` でフレームにする (ちょうど半分は 0 から遠い方) |
| 線がずれたかの比べ方 | 記録と今の線を、どちらもボーカルの元音源時刻の秒で比べる。 1 ms の判定は、秒の丸めを `SAME_TIME_SECONDS` (1 µs) だけ許す |
| V16 | 履歴は `history_growth.rs` に筋書きを足す。 計画の時間は `#[ignore]` のテストで測る。 記録は `docs/thoughts/2026-12-25-f139-measurements.md` |

## Review Focus

- ある音符の自動の値が、限界の数値を変えた版で書かれて P1 とずれているとき: 補正した後の値は置かれた位置と一致する (Task 1)
- 音符が 0 個か 1 個のトラック、空の `phrases`: 補正しても panic せず、記録と数が決まりどおりになる (Task 1、Task 4)
- カラオケの音源が外れて格子を作れないとき: テンポがないときと同じ扱いになる (Task 3、Task 4)
- 記録を持つトラックを、値を渡さない今の画面の補正でかけ直したとき: 自動の値と記録が残る (Task 2)
- 画面のドラッグの最中 (トランザクション) に計画を求めたとき: `None` になる (Task 4)

---

### Task 1: 限界の中で動く量を決める計算 (`vox-model`)

**Files:**
- Create: `crates/vox-model/src/time_map/correction.rs` (本体と単体のテスト)
- Create: `crates/vox-model/src/time_map/correction_proptests.rs` (`#[cfg(test)]`。 総当たりと性質テスト)
- Modify: `crates/vox-model/src/time_map/mod.rs`、`crates/vox-model/src/lib.rs` (公開)
- Modify (要るときだけ): `crates/vox-model/src/time_map/layout.rs` (`NoteLayout` に母音の長さの合計を返すメソッドを足し、`segments.rs` の `vowel_totals` も使う)

**Interfaces:**
- Consumes: `decide_offsets(own: &[OffsetRange], steps: &[OffsetRange], targets: &[i128]) -> Option<Vec<i128>>`、`PlacementSolver` (`home()`・`notes()`・`gaps()`・`solve`)、`layout_track`、`settle_quantizes`、`resolve_time_map`、`time_map/fixture.rs`
- Produces (`vox_model` から公開):

```rust
/// 一緒に動かす音符の組と、その狙い。
pub struct QuantizeCluster {
    /// トラックの全音符の列の中の位置。
    pub notes: Range<usize>,
    /// 動く量の狙い (フレーム)。 `None` は今のまま (無音の音符、対象でない音符)。
    pub aim: Option<i64>,
}
pub struct PlannedNote {
    pub id: NoteId,
    /// 計画の後の動く量 (P1 の開始 − `src` の開始)。
    pub offset: i64,
    /// 今のままにしたか。
    pub held: bool,
}
pub struct QuantizePlan {
    /// 今の値から変わる音符だけの、書く自動の値 (`None` は消す)。
    pub quantizes: Vec<(NoteId, Option<OutputSpan>)>,
    /// 全音符。 元音源時刻の順。
    pub notes: Vec<PlannedNote>,
}
/// 解析のフレームの値がない、音符が元音源時刻の順でない、`clusters` が全音符を順に過不足なく分けていない、
/// 解き直しても条件を満たす配置がないとき (守り) は `None`。
pub fn plan_quantizes(input: &TimeMapInput, clusters: &[QuantizeCluster]) -> Option<QuantizePlan>;
```

**決め方** (正本は design doc `### 補正の計画`。 ここは読み方を決める):

1. P1 は `PlacementSolver::home()`、M0 は `input` の `manual` で解いた仕上がりの配置。 今の動く量は「P1 の開始 − `src` の開始」とする (`src` は `NoteLimits::src`)
2. 今のままにする音符を、手順 1 の 1〜5 で決め、まとまりの 1 つでも今のままなら全部を今のままにする。 1 と 2 は `aim: None` で渡る。 3・4・5 はこの関数が決める。 5 は、置けていない手で決めた音符から前と後ろへ、長さが変わらない間も変わる間もまたいでたどり、「手で決めた音符を 1 つも含まない続く列」の音符に最初に着いたらそれを含めて止める。 すべて前からと後ろからの 1 回ずつの走査で求め、O(音符の数) にする
3. 限界は i128 で組む。 端数は、下の限界を切り上げ、上の限界を切り捨てる
   - 音符の長さの下限 = max(最短の長さ, 長さ − 母音 + ⌈stretch_min × 母音⌉)、上限 = 長さ − 母音 + ⌊stretch_max × 母音⌋。 母音は `voiced_parts` の長さの合計で、**有声の子音を引かない**。 伸ばせない音符は、どちらももとの長さ
   - `steps` (隣どうしの差): まとまりの中は、今のままでなければ {0, 0}。 ほかは下限・上限・間の下限から決め (間の長さが変わるときは上の限界なし)、今の差 (P1) を含むまで広げる。 **組んだ `steps` は、どれも 0 を含む**
   - `own` (1 つの音符の範囲): 曲の頭、曲の終わり、手で決めた音符を含む B の並びの端 (A・D)。 今の動く量を含むまで広げる。 B の並びの端の限界は `steps` でなく `own` に入れる。 今のままの音符は今の動く量に固定する
4. `decide_offsets` で決める。 狙いは、今のままの音符では今の動く量、ほかは `aim`。 解がないときは、今の動く量がそろっていない (まだ今のままでない) まとまりをすべて今のままに加え、3 から 1 回だけやり直す (設計の差し戻しで 2026-12-25 に決めた)
5. 今のままでない音符の値は、動く量が 0 なら `None`、ほかは {`src` の開始 + 動く量, `src` の長さ} とする。 今のままの音符に値があれば、1 段目を解く前に、その開始を今の置かれた位置 (`src` の開始 + 今の動く量) に合わせる (長さの希望は変えない)。 書いた版に `settle_quantizes` を当て、直しを重ねてから、もとの値と違うものだけを返す

- [ ] **Step 1: スタブと、単体の失敗するテストを書く** (サンプルレート 1000、`standard_frames`、既定の `TimeMapParams`)

  各テストは `(まとまりと狙い) → 動く量の列、書く値` を literal で確かめる。 少なくとも次を置く。

  - `notes_within_limits_reach_their_aims`: 間が長い 2 音符、狙い 40 と −30 → 動く量 40、−30。 値は {`src` 開始 + 動く量, `src` 長さ}
  - `a_note_with_zero_aim_loses_its_old_value`: 前の値 +40、狙い 0 → 動く量 0、値は `None`
  - `clusters_move_together_and_connected_notes_absorb`: つながった音符のまとまりが同じ量だけ動き、前の音符は開始が動かず、長さが変わる
  - `a_note_shrinks_to_half_its_vowel_and_stretches_to_twice`: 母音の長さが偶数と奇数の音符で、0.5 倍と 2 倍のちょうどまで動き、その 1 フレーム先の狙いでも同じ所で止まる
  - `a_long_gap_stops_at_its_limit` (G ちょうどと 1 フレーム先)、`a_short_gap_is_kept_and_the_next_length_is_not` (短い間の上限 10 フレームと 11 フレーム)
  - `head_and_tail_gaps_of_zero_and_one_frame`、`the_last_note_is_not_shortened`
  - `the_earlier_of_two_approaching_notes_wins`、`unstretchable_notes_tie_the_next_cluster` (同じ向き、逆の向き、片方が 0。 つながる場合と短い間の場合)
  - `notes_right_after_a_hand_placed_note_are_held` (つながる、短い間、長い間では今のままにならない。 それにつながる短い音符のまとまりも)
  - `displaced_notes_are_held_on_both_sides` (仕上がりと P1 の開始の差が 0 と 1 フレーム)
  - `an_unmet_hand_placed_note_holds_up_to_the_first_free_column` (前と後ろ。 開始だけが置けない、長さだけが置けない)
  - `neighbors_keep_their_distance_from_heard_hand_placed_notes`: A (並びの前) と D (並びの後ろ) が、聞こえる端に対する限界のちょうどで止まる。 つながる、短い間、長い間
  - `values_that_disagree_with_p1_are_settled` (今のままの音符のずれた値が直る)
  - `an_uneven_cluster_against_a_hand_placed_note_is_held` (そろえられない差が 1 フレーム → そろっていないまとまりが今のまま。 0 フレーム → そろう)
  - `no_frames_or_bad_clusters_have_no_plan`、`an_empty_track_has_an_empty_plan`
  - `steps_always_contain_zero`: 有声の子音を持つフレーム (`voiced_consonant.rs` のテストの作り方) を含む乱数の場面で、組んだ `steps` がどれも 0 を含む

- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-model time_map::correction` で、アサーションで落ちる
- [ ] **Step 3: `plan_quantizes` を実装し、単体のテストを通す**
- [ ] **Step 4: 総当たりを書く** (`correction_proptests.rs`)

  音符 2 個と 3 個の小さい曲で、出だし・残す母音・短い間の上限などを数フレームに小さくした `TimeMapParams` を使い、長さ (伸ばせない音符を含む)、間 (0、短い間の上限、上限 + 1、長い間)、狙い (−3〜3)、手の値の有無、前の自動の値の有無を全部組む。 参照の答えは本番の関数を使わずに、次の手順で求める。

  1. 音符ごとの動く量の候補を全部並べ、「配置の条件」(長さの範囲、間、頭と終わり、まとまり、固定、B の並びの端) を、位置そのもので 1 つずつ判定して、満たす組だけを残す
  2. 残った組から音符ごとの最小と最大を取り H_i とする。 z_i と c_i の間に絞る
  3. 絞った組の中から、前の音符から順に、狙いとの差が最も小さいものを選ぶ

  残った組がなければ、参照の側でも、そろっていないまとまりを固定して 1 からやり直す。 `offset` の列が一致すること。 実行した組の数が 0 でないことも確かめる。 debug のビルドで 10 秒以内に収まる大きさにする。

- [ ] **Step 5: 性質テストを書く** (proptest と、`random_scene` を使う乱数の場面)

  短い音符、伸ばせない音符、短い間、長い間、無音 (`aim: None`)、手で決めた音符、前の自動の値 (前の計画で作った、P1 と一致する値) を混ぜる。 計画を書いた版を `resolve_time_map`・`resolve_quantized_time_map` で置き、次を確かめる。

  - 書いた値の開始が P1 の開始と一致する (`settle_quantizes` が空になる)
  - 今のままでない音符の動く量が、0・狙い・全音符の今の動く量の間にある。 今のままの音符の動く量が変わらない
  - まとまりの中の、今のままでない音符の動く量が同じ
  - P1 での母音の伸縮比が 0.5〜2 倍に収まる。 もとの P1 で外れていた音符は、もとより外へ進まない
  - **手で決めた音符の、仕上がりの開始と長さが、計画の前と 1 フレームも違わない**
  - 手の値をすべて消した版の仕上がりが、P1 と一致する
  - 別の狙いで 1 度かけた版からの計画が、はじめからの計画と同じ版になる (V2)。 比べるのは、design doc の「前の補正との関係」の 2 種類の音符が、どちらの計算にも 1 つもない場面
  - 音符の順が正しい場面では、計画が必ず求まる (V15)
  - 手の値と自動の値に `i64::MIN`・`i64::MAX`、長さ 0・`u64::MAX`、P1 とずれた値を入れても panic しない

  乱数の場面は、開発中に release で 100 万場面以上を 1 回走らせ、結果を報告に書く。 コミットするテストは debug で 10 秒以内にする。 反例が出たら Global Constraints のとおり BLOCKED で報告する。

- [ ] **Step 6: `cargo test -p vox-model`・`cargo clippy -p vox-model --all-targets -- -D warnings`・`cargo fmt --all` を通し、コミットする** — `feat: タイミングの補正で動く量を限界の中で決める計算を作る (#268)`

### Task 2: 4 つのコマンドをタイミングに広げる (`vox-core`)

**Files:**
- Modify: `crates/vox-core/src/command.rs`、`crates/vox-core/src/pitch_correction.rs`、`crates/vox-core/src/lib.rs`
- Modify: コマンドを組み立てる所 (`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/note_ops.rs`、`history_growth.rs`、既存のテスト)。 期待値は変えない
- Modify: `crates/vox-app/src/auto_correction.rs` (`can_clear` が下の `can_clear` を呼ぶ)
- Test: `crates/vox-core/src/pitch_correction_tests.rs` に足す (大きくなりすぎるなら `timing_correction_command_tests.rs` を作る)

**Interfaces:**
- Produces:

```rust
/// 補正のコマンドが書くタイミングの記録。
#[derive(Debug, Clone, PartialEq)]
pub enum TimingRecordChange {
    /// 変えない。
    Keep,
    /// 置き換える (`None` は「なし」にする)。
    Set(Option<TimingRecord>),
}
/// 1 つのトラックに書く、タイミングの補正の値。
#[derive(Debug, Clone, PartialEq)]
pub struct TimingCorrection {
    /// 書く自動の値 (`None` は消す)。 ここにない音符の値は変えない。
    pub quantizes: Vec<(NoteId, Option<OutputSpan>)>,
    pub record: TimingRecordChange,
}
// Command
ApplyPitchCorrection { amount: f64, timings: Vec<(TrackId, TimingCorrection)> }
ClearPitchCorrection // 形は変えない
ApplyPitchCorrectionToNotes { track: TrackId, notes: BTreeSet<NoteId>, amount: f64, timing: Option<TimingCorrection> }
ClearPitchCorrectionOfNotes { track: TrackId, notes: BTreeSet<NoteId>, quantizes: Vec<(NoteId, Option<OutputSpan>)> }
// PitchCorrectionCounts
/// 取り消しを押せるか。 消せる補正の値か、補正の記録があるとき。
pub fn can_clear(&self, doc: &Document) -> bool
```

- 既存の画面とテストは、`timings: Vec::new()`・`timing: None`・`quantizes: Vec::new()` を渡す。 このとき、自動の値もトラックごとのタイミングの記録も変わらない (全体の補正でも、対象のトラックの前の `TrackCorrection::timing` を引き継ぐ。 今は `None` で置き換えているので直す)
- `ClearPitchCorrection` は、`center.auto` と一緒に、すべての音符の `timing.quantize` を消す
- 長さ 0 の値、ドキュメントにない音符、対象でないトラック、トラックか音符の重複が 1 つでもあれば、コマンドの全体が何もしない
- `PitchCorrectionCounts::clearable` は「`center.auto` か `timing.quantize` を持つ音符の数」にする。 `clearable_kept` は変えない

- [ ] **Step 1: 失敗するテストを書く**
  - `apply_writes_pitch_and_timing_in_one_version`: 2 トラックに値と記録を渡す → 1 つの版で、`center.auto`、`timing.quantize`、記録がすべて変わる。 `History` に 1 回積み、1 回の Undo で両方が戻る (V8)
  - `without_timing_values_the_quantize_and_the_record_stay`: 自動の値と記録を持つ版に、4 つの形のうち「値を渡さない」3 つを当てる → 自動の値と記録が前と同じ。 音高はこれまでと同じ
  - `clear_all_removes_every_quantize_and_the_record`: カーブを描いた音符、無音、手で決めた音符を含む。 音高の値だけの版、タイミングの値だけの版、記録だけの版 (V8)
  - `apply_to_notes_writes_values_of_unselected_notes_and_the_record`、`record_keep_and_set`、`clear_of_notes_writes_the_given_values_and_keeps_the_record`
  - `a_bad_timing_value_changes_nothing` (上の不正の 5 通り)
  - `pitch_values_do_not_depend_on_the_timing_values`: 違うタイミングの値を渡した 2 つの版で、すべての `center`・印が同じ
  - `clearable_counts_notes_with_pitch_or_timing_values` と `can_clear` (値も記録もない / 音高だけ / タイミングだけ / 記録だけ)
- [ ] **Step 2: RED を確かめる** (型とスタブを先に置く)
- [ ] **Step 3: 実装する。 値と音高は、1 回の `replace_notes` で一緒に書く。 `clear_correction` は `note_edit` と凍結した写しも使うので、意味を変えない**
- [ ] **Step 4: `cargo test --workspace`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo fmt --all` を通す**
- [ ] **Step 5: コミットする** — `feat: 補正の 4 つのコマンドがタイミングの値と記録も書けるようにする (#268)`

### Task 3: タイミングの記録と、線とずれたかの判定 (`vox-core`)

**Files:**
- Create: `crates/vox-core/src/timing_record.rs`、`crates/vox-core/src/timing_record_tests.rs`
- Modify: `crates/vox-core/src/tempo_edit.rs` (`Session::grid` の中身を `grid_of` に移す)、`crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Produces:

```rust
// tempo_edit.rs。 `Session::grid` もこれを使う
pub(crate) fn grid_of(doc: &Document, registry: &SourceRegistry) -> Option<Grid>;
// timing_record.rs
/// 今の有効なテンポの区切りを、ボーカル `track` の元音源時刻の秒に直した記録。 テンポか音源がなければ `None`。
pub(crate) fn current_record(doc: &Document, registry: &SourceRegistry, track: &Track, resolution: BeatResolution) -> Option<TimingRecord>;
/// 記録の線と今の線が、ボーカルの長さの範囲でずれているか。 今テンポがなければ真。
pub(crate) fn record_is_off(doc: &Document, registry: &SourceRegistry, track: &Track, record: &TimingRecord) -> bool;
/// 選んだ音符だけの補正の後の記録の書き換え (design doc `**記録の書き方**` の表の 3〜6 行目)。
pub(crate) fn record_after_selected(doc: &Document, registry: &SourceRegistry, track: &Track, resolution: BeatResolution, others_moved: bool) -> TimingRecordChange;
/// 線とずれたトラックがあるか。
pub fn has_timing_off_the_lines(doc: &Document, registry: &SourceRegistry) -> bool;
// Session。 最後に確定した版で判定する
pub fn timing_is_off_the_lines(&self) -> bool;
```

- `others_moved` は「補正の後に、対象でない音符のうち、手で決めた音符を除いて、自動の値で開始が動いているものがある」
- 線の比べ方: 記録の線と今の線を、ボーカルの元音源時刻の秒で求める (記録は `Grid::new(sections, Seconds(0.0), …)`、今は起点の出力時刻 − ボーカルの開始位置補正の秒を起点にする)。 細かさは記録のもの。 [−1 ms, 長さ + 1 ms] の線を集め、[0, 長さ] の端から 1 ms より内側の線が、相手の線のどれかと 1 ms 未満の差にあることを、両方向に確かめる。 早い順の 2 つの列を 1 回ずつ進めて求める。 1 ms ちょうどは「ずれた」とする (`SAME_TIME_SECONDS` だけ許す)
- 記録に直した区切りが `TempoSections` の条件を満たさないとき (極端な値) は `None`
- 音源が登録簿にないボーカルは、ずれたとみなさない。 起点が求められないときは、テンポがないときと同じ
- 知らせるのは、手で決めておらず、自動の値の開始が `src` の開始と違う音符が 1 つ以上あり、記録があるトラックだけ。 `has_timing_off_the_lines` のコメントに、描画のたびには呼ばず、結果を使い回すことを書く

- [ ] **Step 1: 失敗するテストを書く** (V12〜V14 の判定の部分)
  - 線が動くと真、戻すと偽: BPM、小節の頭、カラオケの開始位置、ボーカルの開始位置。 テンポを消すと真
  - 差が 1 ms ちょうどは真、0.9 ms は偽。 本数が同じ場合と違う場合 (BPM が違い、範囲の中の本数が変わる)
  - 範囲の端から 1 ms の内と外の線の出入り (端から 0.9 ms の線だけが出入りしても偽、1.1 ms では真)
  - 偽のまま: カラオケとボーカルを同じ量だけ動かす、小節の頭を線の間隔の整数倍だけ動かす、拍子だけを変える
  - 動いた音符が 0 個と 1 個。 動いた音符が手で決めた音符だけ。 長さだけが違う自動の値だけ (開始は `src` と同じ) → 偽。 記録がない → 偽
  - `record_after_selected` の表のすべての行と、細かさの組 (5 つの細かさの全部の組を literal の表で)。 `Auto` は 16 分として扱う。 置き換えるのは細かさだけで、区切りは記録のもの
  - 開始位置補正が負・0・正のボーカルで、`current_record` の区切りの時刻
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test -p vox-core`・clippy・fmt を通し、コミットする** — `feat: 補正したタイミングが拍の線とずれたかを判定する (#268)`

### Task 4: 補正の計画と `Session` の口 (`vox-core`)

**Files:**
- Create: `crates/vox-core/src/correction_plan.rs`、`crates/vox-core/src/correction_plan_tests.rs`
- Modify: `crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 の `plan_quantizes`、Task 2 のコマンド、Task 3 の `grid_of`・`current_record`・`record_after_selected`、`beat_targets(notes, timebase, grid, resolution, &EstimateSettings) -> BeatTargets`、`note_clusters`、`settle_quantizes`
- Produces:

```rust
/// タイミングの補正のかけ方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimingSettings {
    /// 0.0 以上 1.0 以下に寄せる。 0.0 は `しない`。
    pub strength: f64,
    pub resolution: BeatResolution,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingStatus { Corrected, ZeroStrength, NoTempo, CannotEstimate, NoFrames, NoPlan }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackTimingResult {
    pub track: TrackId,
    pub status: TimingStatus,
    /// 動かした音符の数 (K)。
    pub moved: usize,
    /// 対象のうち手で決めた音符の数 (T)。 `NoFrames` と `NoPlan` では 0。
    pub hand_placed: usize,
}
#[derive(Debug, Clone, PartialEq)]
pub struct CorrectionPlan { pub command: Command, pub tracks: Vec<TrackTimingResult> }

pub(crate) fn plan_correction(doc: &Document, registry: &SourceRegistry, frames: &AnalysisStore, amount: f64, timing: TimingSettings) -> Option<CorrectionPlan>;
pub(crate) fn plan_correction_of_notes(doc, registry, frames, track: TrackId, notes: &BTreeSet<NoteId>, amount: f64, timing: TimingSettings) -> Option<CorrectionPlan>;
pub(crate) fn plan_clear_correction_of_notes(doc, registry, frames, track: TrackId, notes: &BTreeSet<NoteId>) -> Option<Command>;
// Session。 最後に確定した版で求める。 トランザクションの最中は None
pub fn plan_correction(&self, amount: f64, timing: TimingSettings) -> Option<CorrectionPlan>;
pub fn plan_correction_of_notes(&self, track: TrackId, notes: &BTreeSet<NoteId>, amount: f64, timing: TimingSettings) -> Option<CorrectionPlan>;
pub fn plan_clear_correction_of_notes(&self, track: TrackId, notes: &BTreeSet<NoteId>) -> Option<Command>;
```

- `doc` を受け取る関数にするのは、f143 が、手の値を消した版で使うためである
- `amount` か `strength` が有限でなければ `None`。 対象のトラックか音符がなければ `None` (今のコマンドが何もしない条件と同じ)
- 全体の対象は、解析結果のある歌ってみたボーカルのすべて。 音源が登録簿にないトラックは、`timings` にも `tracks` にも入れない
- タイミングの対象は design doc の「タイミングの対象」の表のとおり、まとまりで決める。 対象でないまとまりと無音のまとまりは `aim: None`
- `BeatTarget::Line` のまとまりの狙いは、上の「狙いの丸め」のとおり。 `Stay` は 0
- 強さ 0%・テンポなし・推定できないときは、対象の自動の値を消し、残りの音符は、消した版の `settle_quantizes` の直しを書く。 計画は解かない
- 記録: 全体は、`Corrected` なら `Set(Some(今の記録))`、消したときは `Set(None)`、`NoFrames`・`NoPlan` は `Keep`。 選んだ音符は、`Corrected` なら `record_after_selected`、ほかは `Keep`
- 選んだ音符の補正を消すコマンドは、選んだ音符と、先頭を選んだまとまりの残りの音符の値を消し、ほかは `settle_quantizes` の直しを書く
- `EstimateSettings` は `Default` を使う

- [ ] **Step 1: 失敗するテストを書く** (V1〜V3、V7、V9〜V11、V14、V15 の、曲とテンポを通した確認)
  - V1: 強さ 0%・1%・100%、開始位置補正が負・0・正、ちょうど半分のフレームの正と負。 期待するフレームは literal。 2 進で正確に表せるサンプルレートと BPM を選ぶ (例: 1024 Hz、120 BPM)
  - V2: 80%・16 分でかけてから 50%・8 分でかけた版と、はじめから 50%・8 分の版の、音符がすべて同じ
  - V3: 長さが 100 ms ちょうどと、わずかに小さい音符。 短い間の後ろの短い音符
  - V7: 音高・カーブ・揺れ・ふらつきだけを直した音符と、分割・結合・発音位置の修正 (`boundaries_edited`) だけの音符は動き、手の値が同じ。 無音は動かない
  - V9: `ZeroStrength` (0% と 1% の境)、`NoTempo`、`CannotEstimate` で、`center.auto` が書かれ、対象の前の自動の値が消え、全体では記録も消える。 状態で見分けられる
  - V10: `自動` で、選んだ音符だけの補正の動く量が全体の補正と同じ。 先頭だけ、後ろの短い音符だけを選ぶ場合の、0%・1%・補正を消す操作の 6 通り。 選んでいないまとまりの値は変わらない。 消した後に、残りの値と P1 が一致する。 音高は選んだ音符だけが変わる
  - V11: K が 0 と 1、T が 0 と 1。 手で決めた音符のすぐ後ろの音符と、ずれている音符は、前の値を持っていても K に入らない。 推定できるトラックとできないトラックが混ざる。 フレームの値がないトラックは音高だけが変わり、K と T が 0。 音源が登録簿にないトラック
  - V14: 選んだ音符だけの補正を続けたときの記録の表。 対象の外に残る前の線の音符が 0 個と 1 個。 全体をかけ直すと「ずれた」が消える。 2 つの細かさで補正した後に、共通する線が動かない変更ではずれたと判定しない
  - V15: 音符を無音にしてかけ、無音を戻し、別の音符を無音にしてかけ直して解がなくなるトラックで、そろっていないまとまりだけが今のままになり K に入らず、ほかの音符とほかのトラックは補正される。 音符が時間の順に並んでいないトラックは `NoPlan` になり、自動の値と記録は同じで、音高は変わる
  - `Session`: 計画を求めても版と履歴が変わらない。 `apply` すると 1 つの履歴になり、`undo` で音高とタイミングが戻る。 トランザクションの最中は `None`。 起点のカラオケの音源が外れていると `NoTempo`
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test -p vox-core`・clippy・fmt を通し、コミットする** — `feat: 音高と一緒に拍へ合わせる補正の計画を作る (#268)`

### Task 5: 大きさと時間の測定、文書

**Files:**
- Modify: `crates/vox-core/src/history_growth.rs` (筋書き (t) を足す)、`crates/vox-core/src/correction_plan_tests.rs` (`#[ignore]` の計測)
- Modify: `docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: 筋書きを足す** — `GrowthScenario::TimingCorrection` (ラベル `t`)。 メインとハモリのすべての音符に、版ごとに違う自動の値 (開始を ±1〜20 ms) と記録を、`ApplyPitchCorrection` で書き続ける。 既存の `every_scenario_pushes_a_new_version_for_each_operation` に加え、`#[ignore]` の `history_growth_t_timing_correction` を既存の 4 つと同じ点で置く
- [ ] **Step 2: 計画の時間を測るテストを置く** — `#[ignore]` の `measure_correction_plan`。 音符 750・1500・3000・6000 個、`自動` と `16分`、手で決めた音符が 0 個と 1 割で、`plan_correction` の 7 回の最小と中央値を出す。 `cargo test -p vox-core --release <名前> -- --ignored --nocapture --test-threads=1` で走らせ、生の出力を報告に書く (記録の文書はオーケストレーターが書く)
- [ ] **Step 3: 文書を直す** — `docs/tech-spec.md` に、補正の計画 (入力、今のままにする音符、限界、解がないとき)、4 つのコマンドの新しい形、タイミングの記録の書き方、線とずれたかの判定、履歴の大きさ (測定の記録 `docs/thoughts/2026-12-25-f139-measurements.md` へのリンク) を書く。 「今は `quantize` の値を新しく作る操作はない」などの古い記述と、`clearable` の説明を直す。 `docs/glossary.md` に、補正の計画、動く量、補正の記録、補正の知らせの行を足すか直し、4 つのコマンドの行を直す。 画面からはまだかけないことを書く
- [ ] **Step 4: `cargo test --workspace`・clippy・fmt を通し、コミットする** — `docs: 拍に合わせる補正の計画を内部仕様と用語集に書く (#268)` (計測のコードは `test:` の別のコミット)
