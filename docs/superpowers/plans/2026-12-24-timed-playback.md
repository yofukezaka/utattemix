# 再生が時間マップを使う Implementation Plan (#242)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符の開始位置と長さの値を、アプリの再生に反映し、再生中に変えても音切れなく切り替える。

**Architecture:** `SegmentPlanner` が `resolve_time_map` と `plan_time_segments` で計画を作る。 計画と列の要素は、出力時刻の範囲と元音源時刻の範囲の両方を持ち、切り替えの単位は両方の対応が一致する境で区切る。 レンダリングのジョブとキャッシュは、フレーズ・時間を変えるフレーズ・間の 3 種を同じ仕組みで扱う。

**Tech Stack:** Rust、vox-core、vox-render (既存のクレートだけ。 依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f116-timed-playback.md` (土台は `2026-12-22-phase3-time-foundation-design.md` の `### 計画とキャッシュキー`・`### 再生の列と切り替え`)。 決めたことの理由は `docs/thoughts/2026-12-24-f116-timed-playback-rulings.md`

## Global Constraints

- 時間の編集がないトラックは、今と同じ計画・同じキー・同じ結果・同じジョブの数になる
- `timing.manual` を持たないデータのテストの期待値と、ヌルテストの期待値は変えない。 変えないと通らないテストが見つかったら、直さずに `NEEDS_CONSULT` で止まる
- `src` と違う `timing.manual` を持つデータの、列・範囲・ジョブの期待値は、時間の編集が音に効くようになったことだけが理由なら、理由を報告に書いて求め直してよい
- 保存形式、コマンド、Undo/Redo の仕組み、画面、補正前との比較の音、`plan_segments` などの今の入口の動作は変えない
- 失敗はログに残し、画面に出さない。 オーディオのスレッドと vox-engine は変えない。 UI スレッドでレンダリングしない
- 数値は `TimeMapParams::default()` と `TimeRenderParams::default()` を使う。 別の場所に数値を書かない
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない
- 依存ライブラリを足さない

## Review Focus

- ドラッグのように版が続けて変わる: 前の版のジョブが動いている間に次の版が来ても、版が 1 つもそろわないまま古い音が鳴り続けることがない (Task 4 の `e5_continuous_changes_keep_switching`)
- 失敗した要素の隣が、同じ版ですでに新しい音に替わっている: ひと続きの全体が元の位置に戻る (Task 4 の `e7_a_late_failure_brings_back_the_whole_shifted_run`)
- 同じ音源の 2 つのトラックで、時間の編集が違う: 互いの結果を使わない (Task 3 の `two_tracks_of_one_source_keep_their_own_timing`)
- ステレオの音源: 長さの検査とずれが、チャンネル数で狂わない (Task 1 の `a_stereo_time_result_is_checked_by_output_length`)
- 時間の編集があるトラックの音高のドラッグ: 時間マップを求め直さず、変わったフレーズのキーだけを作る (Task 3 の `a_pitch_drag_on_a_timed_track_reuses_the_map_and_other_keys`)

## 用語

- **ひと続き (run)**: 計画の要素を、対応のずれが 0 の境 (出力時刻 = 前の要素の元音源の終わり = 後ろの要素の元音源の始まり) で区切った 1 つ分。 時間の編集がないトラックでは、要素 1 つが 1 つのひと続きになる
- **境の対応**: `(出力時刻, 前の要素の元音源の終わり, 後ろの要素の元音源の始まり)`。 計画は出力の長さが 0 の要素を除くので、前の終わりと後ろの始まりは違うことがある

---

### Task 1: 3 種のレンダリングを同じジョブとキャッシュで扱う

**Files:**
- Modify: `crates/vox-render/src/renderer.rs`、`cache.rs`、`time_key.rs`、`time_render.rs` (`render_psola` の呼び出し)、`lib.rs`
- Create: `crates/vox-core/src/render_work.rs`
- Modify: `crates/vox-core/src/render_jobs.rs`、`segment_planner.rs` (呼び出しの形だけ)、`dev/shift_timing.rs`、`dev/shift_vocal.rs`、`PhraseRenderInput` を作るテスト

**Interfaces:**
- Produces (vox-render):
  - `PhraseRenderInput` に `pub target: SourceRange` を加える (目標のピッチカーブを求める範囲。 のりしろを止めないときは `range` と同じ)。 `PsolaRenderer::render` は `render_psola(input)` を呼び、`render_psola` の引数 `target` は `input.target` に置き換える
  - `pub trait SourceKeyed { fn source(&self) -> SourceHash; }` を `RenderKey`・`TimeRenderKey`・`GapKey` に実装する (`RenderKey::source` は残す)
  - `pub struct RenderCache<K = RenderKey>`。 `K: Clone + Eq + Hash + SourceKeyed`。 メソッドの名前と動作は今のまま
- Produces (vox-core `render_work.rs`):
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq, Hash)]
  pub(crate) enum ElementKey { Phrase(RenderKey), Time(TimeRenderKey), Gap(GapKey) } // SourceKeyed を実装

  /// 1 つの要素を作るのに要る値。 解析のフレームの値とピッチマークは RenderRequest が持つ。
  #[derive(Clone)]
  pub(crate) enum ElementWork {
      Phrase { phrase: Arc<Phrase>, target: SourceRange },
      Time { phrases: Vec<Arc<Phrase>>, targets: Vec<SourceRange>, time_map: Arc<TimeMap> },
      Gap { material: Option<SourceRange> }, // region は要素の元音源の範囲
  }

  pub(crate) type GapRenderer = dyn Fn(&GapRenderInput<'_>) -> Vec<f32> + Send + Sync;

  #[derive(Clone)]
  pub(crate) struct Renderers {
      pub voice: Arc<dyn VoiceRenderer>,
      pub time: Arc<dyn TimeVoiceRenderer>,
      pub gap: Arc<GapRenderer>,
  } // Default は PsolaRenderer・PsolaTimeRenderer・render_gap
  ```
  - `RenderRequest { key: ElementKey, version, source, work: ElementWork, range: SourceRange, output: OutputSpan, frames, pitch_marks }`。 `RenderDone.key` も `ElementKey`
  - 結果はどの種類も `RenderedSegment` (`range` は要素の元音源の範囲、`samples` は出力の長さ × チャンネル数)
  - テスト用に `RenderJobs::set_renderers(Renderers)` と `SegmentPlanner::set_renderers` を加え、今の `set_renderer` は `voice` だけを替える

- [ ] **Step 1: 落ちるテストを書く**
  - `renderer.rs`: `render_uses_the_given_target`: `target` が `range` より広い入力の `PsolaRenderer.render` の音符の中のサンプルが、`range` を `target` まで広げて作った結果の同じ位置とビット単位で同じ。 `range` の端のサンプルは元のサンプルと同じ
  - `cache.rs`: `a_cache_of_another_key_type_evicts_and_retains_the_same_way`: `GapKey` のキャッシュで、容量を超えると最も古いものが外れ、`retain_sources` がソースで絞る
  - `render_jobs.rs`: `each_kind_of_work_matches_a_direct_call` (3 種のジョブの結果が、レンダラーを直接呼んだ結果とビット単位で同じ)、`a_time_or_gap_result_of_the_wrong_length_is_a_failure` (1 フレーム短い・長い)、`a_stereo_time_result_is_checked_by_output_length`、`a_panicking_gap_is_a_failure`
- [ ] **Step 2: 落ちることを確かめる**: `cargo test -p vox-render -p vox-core --lib` がコンパイルエラーか失敗になる
- [ ] **Step 3: 実装する**。 結果の検査は、サンプル数 = `output.len × チャンネル数`。 フレーズの結果は、今の「範囲が要求と同じ」の検査も残す。 `PhraseRenderInput` を作る今の所は `target: range` を足す (動作は変わらない)。 `dev/shift_timing.rs` の `TimePlannedKind::Render` は、`target` で作って切り出すのをやめ、`range: element.source, target: *target` で作る (再生と同じ音にするため。 `tests/shift_timing.rs` の直接の組み立ても同じに直す)
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-render -p vox-core` が、今のテストの期待値を変えずに成功する
- [ ] **Step 5: コミット**: `refactor: フレーズと間のレンダリングを同じジョブとキャッシュで扱う (#242)`

---

### Task 2: 列と計画の要素に、出力時刻と元音源時刻の両方を持たせる

この Task では再生の動作を変えない (計画は今の `plan_segments` のまま)。

**Files:**
- Create: `crates/vox-core/src/plan_elements.rs` (要素の型と、下の純粋な関数とそのテスト)
- Modify: `crates/vox-core/src/segment_planner.rs`

**Interfaces:**
- Consumes: Task 1 の `ElementKey`・`ElementWork`
- Produces:
  ```rust
  #[derive(Clone)]
  pub(crate) struct PlanElement { pub output: OutputSpan, pub source: SourceRange, pub kind: PlanKind }
  #[derive(Clone)]
  pub(crate) enum PlanKind {
      Source,
      /// 元の位置の音源の置き場。 failed が真なら失敗、偽ならフレームの値かマークがない
      Fallback { failed: bool },
      Render { key: Arc<ElementKey>, work: ElementWork, inputs: KeyInputs },
  }
  /// 境の対応
  #[derive(Clone, Copy, PartialEq, Eq, Debug)]
  pub(crate) struct Boundary { pub output: i64, pub source_before: u64, pub source_after: u64 }

  /// 計画のひと続きの、要素の番号の範囲 (順に、すべての要素を覆う)
  pub(crate) fn runs(plan: &[PlanElement]) -> Vec<Range<usize>>;
  /// is_fallback が Some(failed) を返す要素を含むひと続きを、元の位置の Fallback 1 要素に替えた計画
  pub(crate) fn with_fallbacks(plan: &[PlanElement], is_fallback: impl Fn(&PlanElement) -> Option<bool>) -> Vec<PlanElement>;
  /// 切り替えの単位。 (列の要素の番号の範囲, 計画の要素の番号の範囲) の列
  pub(crate) fn switch_units(playing: &[(OutputSpan, Option<SourceRange>)], planned: &[(OutputSpan, SourceRange)]) -> Vec<(Range<usize>, Range<usize>)>;
  ```
  - `ColumnElement` に `source: Option<SourceRange>` を加える。 `None` は、対応が分からないレンダリング結果 (版つきの要素を持たない直前の列から来たもの)。 `None` に接する境は、共有の境にしない
  - `switch_units` の境は、出力時刻と `Boundary` の両方が一致する所だけ。 列の始まりと終わりは必ず境
  - `split_sources` は、計画の境のうち、その要素の対応 (`source_start` + 要素の始まりからの長さ) が境の `source_before` と `source_after` の両方と一致する所だけで分ける
  - `ColumnElement::replaceable_by(version, failed: bool)`: 今の条件に、「`failed` で、版が同じ」を加える

- [ ] **Step 1: 落ちるテストを書く** (`plan_elements.rs`。 具体値で書く)
  - `units_need_both_times_to_match`: 列 `[0,10)→元 [0,10)`、`[10,20)→元 [12,22)`、`[20,30)→元 [20,30)` と、計画 `[0,10)→[0,10)`、`[10,20)→[10,20)`、`[20,30)→[20,30)` では、出力時刻の境 10 と 20 がそろっていても、1 つの単位 `[0,30)` になる
  - `a_shared_shifted_boundary_splits_units`: 新旧とも `[10,20)→[12,22)`、`[20,30)→[22,32)` なら、出力時刻 20 (ずれ 2) が境になる
  - `an_unknown_source_does_not_make_a_boundary`
  - `runs_break_only_where_the_shift_is_zero`: ずれが `0, 5, 5, 0, 0` の要素の列が、`0..1, 1..3, 3..4, 4..5` になる (間の要素で、ずれが 0 から 5、5 から 0 に変わる例も加える)
  - `a_fallback_covers_the_whole_run_at_the_original_position`: 要素の 1 つが当たると、ひと続きの全体が `output.start = source.start` の 1 要素になり、ほかのひと続きは変わらない
  - `split_sources_ignores_a_boundary_with_another_shift`
  - 今の `switch_units` のテスト 6 件は、恒等の対応を渡す形に書き直し、期待する単位は変えない
- [ ] **Step 2: 落ちることを確かめる**
- [ ] **Step 3: 実装する**。 今の `Unavailable` は、`with_fallbacks` の `failed: false` に、失敗は `failed: true` に置き換える。 元の位置の `Fallback { failed: false }` だけを置き場 (`placeholder`) にする。 失敗は、単位を比べる前に計画へ当てる
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-core` が、今の再生のテストの期待値を変えずに成功する
- [ ] **Step 5: コミット**: `refactor: 再生の計画の要素に出力時刻と元音源時刻の両方を持たせる (#242)`

---

### Task 3: 時間マップで計画し、鳴らす

**Files:**
- Modify: `crates/vox-core/src/segment_planner.rs`、`render_playback_tests.rs` (`s3_gain_or_timing_only_does_not_render` を音量だけにし、名前を `s3_gain_only_does_not_render` にする)、要るなら `example_analysis` を再生するテスト
- Create: `crates/vox-core/src/timed_playback_tests.rs` (`render_playback_tests.rs` の `Rig` などを `pub(crate)` にして使う)

**Interfaces:**
- Consumes: Task 1・2 の型と関数
- Produces: `TrackColumn` に `time_map: Option<TimeMapMemo>` を加える
  ```rust
  /// 時間マップと、それを決めた入力。 入力が同じなら、同じ Arc を使い回す
  struct TimeMapMemo { analysis: AnalysisHash, has_frames: bool, notes: Vec<(NoteId, SourceRange, TimingLayers)>, map: Arc<TimeMap> }
  ```
  テスト用の `expected_timed(rig: &Rig, phrases: &[Arc<Phrase>]) -> Vec<f32>` (`resolve_time_map`・`plan_time_segments` と、レンダラーの直接の呼び出しで組み立てる。 `SegmentPlanner` のコードを使わない) と、`moved(phrase_notes: &[(u64, i64, i64)])` (音符の識別子ごとに、開始と長さの変化を `timing.manual` に入れる)

規則:
- フレーズが 1 つもないトラックの扱いは、今と同じ
- キーの使い回し: 前の計画に、同じ範囲・同じ入力 (`KeyInputs`)・同じ `Arc` のフレーズで、`Phrase` は同じ `target`、`Time` は同じ `targets`・同じ出力の長さ・同じ `Arc` の `TimeMap`、の要素があれば、そのキーを使う。 `Gap` は毎回作る。 数え方 (`RENDER_KEY_BUILDS`) は、フレーズを持つキー (`Phrase`・`Time`) だけを数える
- 解析のフレームの値かピッチマークがないときは、`Source` だけでない (ずれ 0 の `Source` 1 つではない) ひと続きをすべて `Fallback { failed: false }` にする。 間だけを作るひと続きも含む
- 解析のフレームの値がなく、`src` と違う `timing.manual` を持つ音符があるときは、時間マップを求められず、ひと続きの境が分からない。 トラックの全体を 1 つの `Fallback { failed: false }` にする (版が変わらずに値が届いても、全体を置き換えられるように)
- 失敗したキーを含むひと続きは `Fallback { failed: true }` にする。 そのひと続きの残りのジョブは出さない
- **ジョブを出す単位はひと続き**: ひと続きの中に待ちの要素があり、ひと続きの元音源の範囲が動いているジョブのどれとも重ならないときに、待ちの要素のジョブをまとめて出す。 重なる間は 1 つも出さない (理由は判断の記録の 4)

- [ ] **Step 1: 落ちるテストを書く** (音符とフレーズの位置は `Rig` のもの。 B は音符 3・4)
  - `e1_timed_playback_matches_the_direct_plan`: 次のそれぞれで、出力が `expected_timed` とビット単位で同じ: B を +960、B を −960、音符 3 の長さを +480、音符 4 の開始を −480、B を +960 と音符 3 の音高 +100 セント、音符 3 の長さ +480 と音符 5 の音高 −200 セント
  - `e2_a_shifted_phrase_is_the_same_samples_and_only_gaps_render`: B を +960。 出力の `[20160, 29760)` が元の `[19200, 28800)` とビット単位で同じ。 出したジョブの種類がすべて間で、B のフレーズのレンダラーが 1 度も呼ばれない
  - `e3_equal_manuals_change_nothing_and_one_frame_does`: すべての `manual` が `src` と同じなら、ジョブは 0、列は音源の全体の 1 要素。 音高の編集があるときのキーは `RenderKey::new` と同じ。 B を +1 フレームにすると、出力の `[19201, 28801)` が元の `[19200, 28800)` と同じになり、間のジョブが出る
  - `e4_a_far_phrase_does_not_change`: B を +960 にしても、A と C の `src` の範囲の出力は元と同じ。 A と C に音高の編集があるときは、時間の編集がないときの出力と同じ
  - `e4_a_neighbour_edit_does_not_reuse_an_old_time_key`: 同じ `Arc` のフレーズ B (音符 4 の長さ +480) を持つまま、C の音符 5 の開始を変えて B の後ろの間を変える。 使い回しあり・なし (`set_key_reuse`) でキーが同じで、出力が `expected_timed` と同じ。 この値で B の解決した位置が変わらないときは、変わる値を選ぶ (変わることをテストの中で確かめる)
  - `two_tracks_of_one_source_keep_their_own_timing`
  - `a_time_element_passes_its_targets`: `targets` が要素の元音源の範囲と違う `Time` の要素を鳴らし、`expected_timed` と同じ。 `render_jobs.rs` の `run()` が `targets: &[]` を渡すように一時的に変えると落ちることを確かめる
  - `a_pitch_drag_on_a_timed_track_reuses_the_map_and_other_keys`: B の時間の編集と A の音高の編集があり、C の音高だけを変えると、作るキーは C の 1 つだけで、`TimeMap` の `Arc` が同じ
- [ ] **Step 2: 落ちることを確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-core`。 期待値を求め直したテストは、名前と理由を報告に書く
- [ ] **Step 5: コミット**: `feat: 音符の開始位置と長さを再生に反映する (#242)`

---

### Task 4: 切り替え・待ち・失敗・保存の動作を確かめる

**Files:**
- Modify: `crates/vox-core/src/timed_playback_tests.rs`、見つかった不具合の所 (`segment_planner.rs`)

**Interfaces:**
- Consumes: Task 1 の `set_renderers` (フレーズ・時間・間の 3 つを門つきのレンダラーに替える)、Task 3 の `expected_timed`・`moved`

出力の途切れと並びの確かめ方: 小さなバッファで再生しながら切り替え、切り替えの重なりの外のどのフレームも、鳴らしていた版か新しい版の `expected_timed` の同じ位置と、ビット単位で同じことを確かめる。 重なりの長さは、エンジンの今の値を使う。 列については、どの時点でも、隣り合う要素の境が、いずれかの版の計画の境の対応と一致し、出力時刻を隙間なく覆うことを確かめる。

- [ ] **Step 1: テストを書く**
  - `e5_the_previous_sound_plays_until_the_run_is_complete`: B を +960。 間の 1 つだけができた時点では前の音のまま。 そろうと新しい音になる
  - `e5_continuous_changes_keep_switching`: B を +240 ずつ 8 回変え、1 回ごとに、門で待つ間のジョブを 1 つだけ通す。 最後の版が来る前に、途中の版に少なくとも 1 回替わる。 すべて通すと、最後の版の `expected_timed` になる
  - `e5_a_boundary_with_equal_output_but_other_source_is_not_split`: 新旧で出力時刻の境だけがそろい、元音源時刻がずれる 2 つの版で、片側のジョブだけができても、混ざった並びにならない
  - `e5_finished_runs_switch_first`: A と C を動かし、C だけができると、C の側だけが新しくなる
  - `e6_undo_returns_at_once_from_the_cache` (ジョブが増えず、`poll` を待たずに前の音になる。 Redo も同じ)、`e6_an_old_job_does_not_replace_a_newer_version`
  - `e7_missing_frames_or_marks_play_the_original_run`: B を +960 と A の音高 +100 セント。 フレームの値がないときと、マークがないときに、全体が元の音。 マークが届くと、版が変わらなくても `expected_timed` になる。 フレームの値が後から入って列を作り直したときも同じ
  - `e7_a_failed_gap_brings_back_only_its_run`: B の前の間が失敗すると、ひと続きが元の位置の元の音になる。 A の音高の編集は鳴る。 ひと続きの始まりの直前と終わりの直後のフレームも確かめる。 版が変わると、また試す
  - `e7_a_late_failure_brings_back_the_whole_shifted_run`: 全部の音符を +960 動かした版が鳴っている所で、A と B の音高を同じ版で変える。 A ができて替わった後に B が失敗すると、ひと続きの全体が元の位置の元の音になる
  - `e7_a_track_without_a_previous_column_plays_the_original_then_switches`
  - `e8_an_offset_change_starts_no_job`: 開始位置補正 −1000 と +1000 で、ジョブが増えず、出力が 1000 フレームずれる (音源の外に出る所は今の扱い)
  - `e9_a_saved_project_plays_the_same`: 保存して開き、同じ出力になる。 保存形式の版の定数が、`main` の値と同じ
  - `e10_the_uncorrected_stream_stays_at_the_original_position`: 補正前との比較で、補正前の流れが音源の全体の 1 要素
- [ ] **Step 2: 走らせ、落ちたものを直す**。 直しの前に、落ちた理由を報告に書く。 初めから通ったテストは、対応する規則を一時的に壊して落ちることを確かめ、戻す
- [ ] **Step 3: `cargo test -p vox-core -p vox-app` が成功する** (E10・E11。 画面のテストの期待値は変えない)
- [ ] **Step 4: コミット**: `test: 開始位置と長さを変えたときの切り替えを確かめる (#242)`

---

### Task 5: 文書

**Files:**
- Modify: `docs/tech-spec.md`、`docs/glossary.md`、コードのコメントのうち「再生はまだ使わない」「vox-core の列はずれがない」とするもの

- [ ] **Step 1**: feature doc の `### 文書` に挙がった所をすべて直す。 加えて、`docs/tech-spec.md` の時間マップの「前の結果の使い回しは f116 で決める」を、決めた内容 (音符の識別子・元音源の範囲・時刻の値が同じなら使い回す) に直す。 「ひと続き」、ジョブをまとめて出す規則、失敗のときの戻し方も書く
- [ ] **Step 2**: `grep -rnE "f116|再生はまだ|ずれが常に" docs/tech-spec.md docs/glossary.md crates --include=*.md --include=*.rs` に、古い記述が残らない
- [ ] **Step 3**: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` が成功する
- [ ] **Step 4: コミット**: `docs: 再生が時間マップを使うことを内部仕様に書く (#242)`
