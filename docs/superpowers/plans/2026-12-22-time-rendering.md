# f113: 時間を変えるレンダラーと計画、キャッシュキー 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 時間マップと音符の値から、フレーズと間の音を作る新しい入口 (計画、フレーズの時間を変えるレンダリング、間のレンダリング、キャッシュキー) を vox-render に足す。 今の入口 (`plan_segments`・`PsolaRenderer`・`RenderKey`) の動作は変えず、アプリの再生も変えない。

**Architecture:** vox-render に `time_plan.rs` (計画)・`time_render.rs` (フレーズの時間を変えるレンダリング)・`gap_render.rs` (間のレンダリング)・`time_key.rs` (キー) を足す。 今の `renderer.rs` は、目標のカーブを求める範囲と書き出す範囲を分けた内部関数を持つように分け直し (`PsolaRenderer::render` の結果は変えない)、時間を変えるレンダリングから再利用する。 声の伸縮は f112 の `vox_dsp::psola_stretch`、間は `gap_shrink`・`gap_extend` を使う。 時間マップは f111 の `vox_model::resolve_time_map` の結果を受け取る。

**Tech Stack:** Rust (vox-render、vox-core のテストだけ。 新しい依存なし)

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-22-f113-time-rendering.md` (`## 実装範囲`、`## 検証項目` V1〜V12)
- design doc: `docs/superpowers/specs/2026-12-22-phase3-time-foundation-design.md` (`### 言葉の定義`、`### 声の伸縮と周期の端数`、`### 間の伸縮`、`### 計画とキャッシュキー`、`### 数値`)
- Issue: #239 (f112 からの申し送りのコメントを含む)

## Global Constraints

- `plan_segments`・`phrase_render_ranges`・`phrase_render_range`・`RenderKey` (今の `new` の結果)・`PsolaRenderer` の今の動作は変えない。 `plan.rs` の `phrases_without_render_edits_are_referenced_from_source` と `cache.rs` の `gain_and_timing_do_not_change_the_key` を含む既存のテストは、期待値を変えずに成功する (V12)
- vox-core の `segment_planner.rs`・`render_jobs.rs`・再生は変えない (再生に使うのは f116)
- 新しい計画の列は、開始位置補正を足す前の出力時刻の [0, N) を隙間も重なりもなく覆い、出力時刻の順に並ぶ。 位置は `OutputSpan`、要素は対応する元音源時刻の範囲 (`SourceRange`) も持つ
- 数値はコードの 1 か所 (`TimeRenderParams::default()`) に置き、関数は引数で受ける (f114 で候補を比べるため)。 初期値は design doc の `### 数値`: つなぎの長さ 5 ms、繰り返す長さ 20〜50 ms、端数の吸収は 1 周期あたり 10 セント未満 (f112 の `psola_stretch` の 8 セントの上限をそのまま使う)
- 同じ入力からは、ビット単位で同じ結果を返す。 panic・overflow しない (`saturating_*`・`checked_*`)。 解析のフレームの値・ピッチマークがない、マークが使えないときも、求めた長さの出力を返す
- ステレオは左右に同じ処理をかける (ピッチマーク・比・係数は共通)
- 新しい依存を足さない。 テストの期待値は literal かテストの中で作った配列で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 公開する型と関数の名前は `docs/glossary.md` に足す (Task 8)

## Review Focus

1. 曲の頭・終わりの間が 0 フレームかホップより短いときに、端数が戻しきれない: 出力の長さを保ち、端数は捨て、有限の値を返す (Task 6 の `the_end_of_the_song_drops_the_carry`)
2. 解析のフレームの値・ピッチマークがない、有声と判定された部分にマークがないフレーズ: 求めた長さの出力を返し、panic しない (Task 5 の `missing_marks_still_return_the_requested_length`)
3. 隣の要素とのつなぎ目 (要素の境の前後のフレーム) で、要素をつないだ音が連続する: 間の要素の両端、のりしろを止めた端 (Task 4・6・7)
4. 低い声 (半周期がつなぎの長さ 5 ms より長い、80 Hz など) で端数を戻す (Task 6 の `low_voice_returns_the_carry_within_the_joint`)
5. 極端な伸縮比 (範囲の外: 0.3、3.0) でも音を作る (比は 0.5〜2.0 に収まる。 Task 5)

## 実装計画で決めること への回答

判断の理由は `docs/thoughts/2026-12-22-f113-time-rendering-plan-rulings.md` に記録する (Task 1 でコミット)。

| 項目 | 決定 |
| --- | --- |
| 型と関数の名前、共有の分け方、トレイト | 別のトレイト `TimeVoiceRenderer: Send + Sync { fn method(&self) -> &'static str; fn render(&self, input: &TimeRenderInput<'_>) -> TimeRenderedSegment; }` と実装 `PsolaTimeRenderer` (手法の名前と版 `"psola-time-1"`) を足す。 今の `VoiceRenderer` には足さない (出力の長さが元の範囲と違い、テスト用の実装が多いため)。 間は関数 `render_gap(input: &GapRenderInput<'_>) -> Vec<f32>` (手法 `GAP_METHOD = "gap-1"`)。 計画は `plan_time_segments(input: &TimePlanInput<'_>) -> Vec<TimePlannedSegment>`。 `renderer.rs` の非公開の補助 (`voiced_runs`・`muted_ranges`・`mute_coefficient`・`run_blend_weight`・`margin_weight`・`blend`・`shift_at`・`frames_in_ms`・`frame_index`) は `pub(crate)` にして共有する |
| のりしろを止めたときの `psola-1` の経路 | 目標の範囲を別に渡す。 `renderer.rs` に `pub(crate) fn render_psola(input: &PhraseRenderInput<'_>, target: SourceRange) -> RenderedSegment` を作り、目標のカーブと PSOLA は `target` (今の候補の範囲) で求め、書き出すのは `input.range` だけにする。 のりしろのクロスフェードは書き出す範囲の端から最初の音符の始まりまで (短くなった長さ) でかける。 `PsolaRenderer::render` は `render_psola(input, input.range)` と同じにする (結果はビット単位で今と同じ)。 キーは `RenderKey::with_target(.., range, target, ..)` を足し、`target` フィールドを持たせる (`new` では `target = range` なので、今のキーの等しさは変わらない) |
| キーに入れる時間マップの部分 | `TimeMapPart { segments: Vec<SegmentKey>, notes: Vec<(i64, u64)> }`。 `SegmentKey { source_start: u64, source_len: u64, output_start: i64, output_len: u64, kind: u8, material: Option<(i64, u64)> }` は、要素の範囲に重なる区分を、元音源の側は要素の元音源の範囲の始まりからの相対、出力の側は要素の出力の範囲の始まりからの相対で表す。 `notes` は要素の中の音符の解決した位置 (要素の出力の始まりからの相対の開始、長さ)。 `kind` は Identity 0・VowelStretch 1・GapShrink 2・GapExtend 3。 Identity の `shift` は相対の位置に含まれるので入れない |
| 時間を変えるレンダリングのキー | `TimeRenderKey { source, analysis, pitch_marks, range: SourceRange (元音源の範囲。絶対), targets: Vec<SourceRange> (フレーズごとの目標の範囲、範囲の始まりからの相対), output_len: u64, sample_rate, method, notes: Vec<NoteKey> (今の `NoteKey` を再利用), map: TimeMapPart, params: ParamsKey }`。 `ParamsKey` は出力に効く数値 (つなぎの長さ、繰り返す長さの下限と上限) |
| 間のレンダリングのキー | `GapKey { source, region: SourceRange, material: SourceRange (広げた後), output_len: u64, params: ParamsKey, sample_rate, method }` |
| 端数を戻すつなぎ (音符の直後の部分、短い間) | 「端数だけずらして続けた前の声」(元のサンプルを `shift + round(carry)` で写したもの) から「時間マップの位置の音」(`shift` で写したもの、短い間なら作った間) への線形のクロスフェードを、つなぎの長さ `L` で重ねる。 音符の直後の部分では `L` = つなぎの長さ (5 ms)。 短い間では `L = min(つなぎの長さ, 出力の間の長さ − 直前の子音とみなす部分)` で、間の出力の頭に重ねる。 低い声で半周期が `L` より長くても、ずれは半周期以内の 1 つの値なので同じ形でよい。 `L = 0` のときは時間マップの位置の音に切り替える (継ぎ目の基準を当てない場合)。 端数が 0 なら重ねない |
| 前ののりしろが 0 の継ぎ目 | クロスフェードをかけず、作った声と隣の音を直接つなぐ。 音高の変化量は音符の端で 0 で、有声の区間の端の 5 ms のつなぎは有声が続く所には入れない (feature doc `### フレーズのレンダリング`)。 端数は隣へ持ち込まず捨てる |
| まとめた要素の中で、端数が届かない音符を今の経路と同じにする方法 | 時間の編集がないフレーズを `render_psola(フレーズの入力, 今の候補の範囲)` で作り、端数を戻しきった位置 (最初の有声でないフレームから戻すつなぎの終わり) より後ろのサンプルは、その結果を写す。 端数が届く所 (境から最初の有声でないフレームまで) だけを、ずらして続けた声で作る |
| 曲の終わりの間がホップより短い・0 フレーム | 出力の長さを要素の出力の範囲の長さに保ち、つなぎは `L = min(つなぎの長さ, 残りの長さ)` で入る分だけかける。 0 フレームなら戻さず、端数は捨てる。 継ぎ目の基準は当てず、長さ・位置・有限の値だけを確かめる |
| 下へ移調した部分の音量 (f112 の申し送り 1) | f113 では補わない。 f114 の試聴で判断する (判断記録に書く) |
| 合成した歌声 | `vox-core/tests/common/sung.rs` に `sung_voice(spec: &[SungPart], rate) -> SungVoice` を置く。 `SungPart::{Silence(ms), Consonant(ms), Vowel { ms, hz }, QuietGap(ms)}` を並べ、母音は `vox_testkit::formant_voice`、子音は `vox_testkit::noise` (振幅 0.05)、静かな間は −60 dBFS 相当の雑音。 解析は `vox_core::dev::shift_vocal::prepare` と同じ手順 (`analyze_vocal` → `estimate_pitch_marks` → `merge_analysis`) で通す。 始まりの位置は、音符の出だし (1:1 で写る 50 ms) の出力と元のサンプルの相互相関が最大になるずれで測る。 ステレオは右チャンネルを `quadrature_vowel` の方式で作り、左右とも同じずれと基準を満たすことを確かめる |

## 検証項目の具体値とテストの置き場所

- 単体テスト (vox-render): サンプルレート 48 kHz、ホップ 240、音符・フレーム・ピッチマークは手で組む (`time_plan.rs`・`time_render.rs`・`gap_render.rs`・`time_key.rs` の `#[cfg(test)]`。 共通の組み立ては `crates/vox-render/src/test_fixture.rs` (`#[cfg(test)] pub(crate)`) に置く)。 時間マップは `vox_model::resolve_time_map` に、自前で組んだ `TimeMapInput` を渡して求める
- 品質テスト (vox-core): `crates/vox-core/tests/time_rendering_quality.rs`。 合成した歌声 (例: 無音 200 ms・子音 40 ms・母音 400 ms 220 Hz・間 120 ms・子音 40 ms・母音 300 ms 247 Hz・間 60 ms・母音 300 ms 196 Hz・無音 300 ms)
- V1: 2 つ目の音符を前へ 60 ms と後ろへ 80 ms 動かし、動かした音符と次の音符の始まりのずれ − 時間マップのずれが ±半周期以内 (220 Hz で ±109 サンプル)。 1 つ目の音符の位置は 0 (ビット単位)
- V3: 伸縮比 0.8・1.25・1.5 と、それに +200 セントを合わせた条件。 基準は f112 と同じ (`F0_LIMIT` 5 セント、声色の上乗せ、`SEAM_LIMIT` 1.1、10 セント)
- V4: 変化量のつなぎ (50 ms = 2400 サンプル) の端の 1 サンプル前・端・1 サンプル後
- V5: のりしろ (960 サンプル) と間の伸び縮みする所が重なる位置の前後 (間 1500・1919・1920・1921 サンプル)
- V6・V7: 間がつなぎの長さ (240 サンプル) ちょうど・239・241、1 フレーム (1 サンプル)、0 フレーム。 有声・無声・無音の 1 ホップの間
- V8: 間がちょうど 100 ms (4800) と 4799、つなぎの長さちょうどと前後
- V10: フレーズの間が 0・1 フレームとつなぎの長さちょうど、境の直前のフレームが有声か無声か
- V9・V11・V12: 境界なし

---

### Task 1: `renderer.rs` の分け直しと `RenderKey` の目標の範囲

**Files:**
- Modify: `crates/vox-render/src/renderer.rs`、`crates/vox-render/src/cache.rs`、`crates/vox-render/src/lib.rs`
- Create: `docs/thoughts/2026-12-22-f113-time-rendering-plan-rulings.md` (オーケストレーターが書いてコミット済み。 実装者は読むだけ)

**Interfaces:**
- Produces: `pub(crate) fn render_psola(input: &PhraseRenderInput<'_>, target: SourceRange) -> RenderedSegment`、`renderer.rs` の補助の `pub(crate)` 化、`RenderKey::with_target(source, analysis, pitch_marks, phrase, range, target, sample_rate, method) -> RenderKey`、`pub(crate) struct NoteKey` と `pub(crate) fn note_keys(phrase: &Phrase) -> Vec<NoteKey>`

- [ ] **Step 1: 失敗するテストを書く** (`renderer.rs`・`cache.rs` の `#[cfg(test)]`)
  - `render_psola_with_the_same_target_matches_render`: 編集した音符の フレーズで、`render_psola(input, input.range)` と `PsolaRenderer.render(input)` がビット単位で同じ
  - `render_psola_writes_only_the_range_and_keeps_the_target_curve`: 目標の範囲 [9600, 62400) で作り、書き出す範囲 [10560, 62400) (前ののりしろを 960 → 0 に止めた) の結果の、音符の範囲 [10560, 52800) のサンプルが、目標の範囲で作った結果の同じ位置とビット単位で同じ
  - `a_stopped_margin_fades_over_the_shortened_margin`: 書き出す範囲 [10080, ..) (のりしろ 480) で、10080 は元のサンプル、10560 はレンダリング結果、間は線形
  - `with_target_equal_to_the_range_matches_new` と `a_different_target_changes_the_key`
- [ ] **Step 2: RED を確かめる**: `cargo test -p vox-render renderer cache`
- [ ] **Step 3: 実装する** (`render` は `render_psola(input, input.range)` を呼ぶだけにする)
- [ ] **Step 4: GREEN**: `cargo test --workspace` (既存のテストの件数と期待値が変わらないこと)
- [ ] **Step 5: コミット**: `refactor: vox-render で目標の範囲と書き出す範囲を分けて psola-1 を作れるようにする`

### Task 2: 数値と計画の型、時間の編集がない列

**Files:**
- Create: `crates/vox-render/src/time_plan.rs`、`crates/vox-render/src/test_fixture.rs`
- Modify: `crates/vox-render/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub struct TimeRenderParams { pub joint_ms: u32, pub repeat_min_ms: u32, pub repeat_max_ms: u32 }` (`Default`: 5・20・50)
  - `pub struct TimePlanInput<'a> { pub phrases: &'a [Arc<Phrase>], pub time_map: &'a TimeMap, pub frames: Option<&'a AnalysisFrames>, pub source_frames: FrameCount, pub sample_rate: u32, pub params: &'a TimeRenderParams }`
  - `pub struct TimePlannedSegment { pub output: OutputSpan, pub source: SourceRange, pub kind: TimePlannedKind }`
  - `pub enum TimePlannedKind { Source, Render { phrase: Arc<Phrase>, target: SourceRange }, TimeRender { phrases: Vec<Arc<Phrase>>, targets: Vec<SourceRange> }, Gap { region: SourceRange, material: Option<SourceRange> } }` (`Source` の元音源の始まりは `source.start`。 `Render` は今の `psola-1` の経路 (目標の範囲 `target`、書き出す範囲 `source`)。 `TimeRender` の `targets` はフレーズごとの今の候補の範囲。 `Gap` の `material` は `GapExtend` のときだけ)
  - `pub fn plan_time_segments(input: &TimePlanInput<'_>) -> Vec<TimePlannedSegment>`
- Consumes: Task 1 の補助

- [ ] **Step 1: 失敗するテストを書く**
  - **V9** `without_time_edits_the_plan_matches_plan_segments`: 時間の編集がない (`timing.manual` なし、`manual` が `src` と同じ、フレームの値なし) 3 つのトラックで、列が `plan_segments` の各要素と同じ範囲 (`output.start == source.start`)・同じ中身 (`Source` ↔ `Source`、`Render { phrase, target == source }` ↔ `Render { phrase, range }`) になる
  - `the_plan_tiles_the_output`: 補助 `assert_tiles_output(plan, N)` (出力時刻の順に [0, N) を隙間も重なりもなく覆い、各要素の元音源の範囲の長さは `Source`・`Render` では出力の長さと同じ)
- [ ] **Step 2: RED**: `cargo test -p vox-render time_plan`
- [ ] **Step 3: 型と、時間の編集がないときの変換 (`plan_segments` の結果を写す) を実装する**
- [ ] **Step 4: GREEN**: `cargo test -p vox-render`
- [ ] **Step 5: コミット**: `feat: vox-render に時間を変える計画の型と数値を作る`

### Task 3: 時間の編集がある計画

**Files:**
- Modify: `crates/vox-render/src/time_plan.rs`

**Interfaces:**
- Consumes: Task 2 の型、`TimeMap::segments()`・`notes()`・`has_time_edit_in`

- [ ] **Step 1: 失敗するテストを書く** (feature doc `### 計画`)
  - **V8** `a_whole_phrase_shift_without_edits_is_a_shifted_source_and_a_gap`: フレーズを丸ごと 30 ms 後ろへ動かすと、フレーズは `Source` (元音源の始まり = 元の位置、出力 = +1440)、作るのは `Gap` だけ
  - `a_whole_phrase_shift_with_edits_is_a_shifted_render`: 音高の編集があれば `Render`、出力 = 元の範囲 + ずれ、`target` は今の候補の範囲
  - `a_stretch_makes_a_time_render`: 母音を伸ばした音符のフレーズは `TimeRender`
  - `a_time_render_includes_the_part_after_the_last_note`: 範囲の終わりが「最後の音符の終わり + つなぎの長さ」以上。 後ろが短い間 (240・239 サンプル) なら間の全体を含める
  - **V5 の計画側** `margins_stop_before_the_stretching_part_of_a_gap`: 間 1500・1919・1920・1921 で、のりしろが間の伸び縮みする所の手前で止まり、0 になりうる。 隣の `TimeRender` の音符の直後の部分・短い間の手前でも止まる
  - **V10 の計画側** `adjacent_phrases_merge_only_when_the_carry_can_cross`: 間 0 フレームで、境より前の母音を伸ばした所から境まで有声・間なしならまとめる (挟まるフレーズが全部有声でも)。 途中に無声のフレームか間 (1 フレーム) があれば別の要素。 短い間 (240) で隔てられたら、間が有声でもまとめない
  - `segments_keep_their_source_range`: 各要素の `source` が時間マップの区分と対応する
- [ ] **Step 2: RED → Step 3: 実装 → Step 4: GREEN** (`cargo test -p vox-render`)
- [ ] **Step 5: コミット**: `feat: vox-render で時間マップから再生の列の計画を作る`

### Task 4: 間のレンダリング

**Files:**
- Create: `crates/vox-render/src/gap_render.rs`

**Interfaces:**
- Produces: `pub struct GapRenderInput<'a> { pub source: &'a dyn SourceSamples, pub region: SourceRange, pub material: Option<SourceRange>, pub output_len: u64, pub params: &'a TimeRenderParams }`、`pub fn render_gap(input: &GapRenderInput<'_>) -> Vec<f32>` (インターリーブ、長さ = `output_len × チャンネル数`)、`pub const GAP_METHOD: &str = "gap-1"`

- [ ] **Step 1: 失敗するテストを書く**
  - `shrinking_keeps_both_ends_of_the_region`、`extending_widens_the_material_within_the_allowed_range` (素材が 20 ms 未満なら `material` の中で広げる。 広げても足りなければある分だけ)
  - **V8 の音側** `gap_edges_continue_into_the_neighbours`: 計画の `Gap` の前後の `Source` とつないだ音で、境の前後のサンプルが元の連続した 2 サンプルと同じ (出力の両端は区分の両端のサンプル)
  - `silent_gaps_stay_silent`、`the_same_input_returns_the_same_samples`、ステレオ
- [ ] **Step 2: RED → Step 3: 実装 (`vox_dsp::gap_shrink`・`gap_extend`、チャンネルごと) → Step 4: GREEN**
- [ ] **Step 5: コミット**: `feat: vox-render に間のレンダリングを作る`

### Task 5: フレーズの時間を変えるレンダリング (伸縮・音高・無音化・フレーズの中の間)

**Files:**
- Create: `crates/vox-render/src/time_render.rs`

**Interfaces:**
- Produces: `pub trait TimeVoiceRenderer`、`pub struct PsolaTimeRenderer`、`pub struct TimeRenderInput<'a> { pub source: &'a dyn SourceSamples, pub phrases: &'a [Arc<Phrase>], pub targets: &'a [SourceRange], pub time_map: &'a TimeMap, pub output: OutputSpan, pub range: SourceRange, pub frames: &'a AnalysisFrames, pub pitch_marks: &'a PitchMarks, pub params: &'a TimeRenderParams }`、`pub struct TimeRenderedSegment { pub output: OutputSpan, pub samples: Vec<f32> }`
- Consumes: Task 1 の `render_psola` と補助、Task 4 の間の作り方 (フレーズの中の間)

- [ ] **Step 1: 失敗するテストを書く** (合成した母音・無声子音を手で組み、フレームとマークは定義から作る)
  - `the_output_has_the_length_of_the_output_span`
  - **V4** `unchanged_parts_are_shifted_source_samples`: 出だしと直前の子音、音高の変化量が 0 で伸縮もない部分が、元のサンプルを時間マップのずれで写したものとビット単位で同じ。 音高を変えた音符の隣では、変化量のつなぎ (2400 サンプル) の端の外で同じ (端の 1 サンプル前・端・後)
  - **V2** `edits_apply_together_with_the_stretch`: 伸ばした音符に、音高 +200 セント・揺れ 0.5・ふらつき 0・描いたカーブ・無音化を合わせ、測った音高が目標 (元音源時刻の今の規則の目標を、出力の時刻に写したもの) から 5 セント以内。 無音化した範囲が出力の側の位置で 0、フェードの長さは 5 ms。 続く音符が編集を持つ場合と、続く音符も伸縮する場合
  - `intra_phrase_gaps_follow_the_time_map`: フレーズの中の間 (100 ms 未満) が時間マップの長さになる
  - `missing_marks_still_return_the_requested_length`、`out_of_range_ratios_still_render` (0.3、3.0)、`stereo_channels_get_the_same_processing`、`the_same_input_returns_the_same_samples`
- [ ] **Step 2: RED → Step 3: 実装** (区分ごとに `source_positions` と `ratios` を作り `psola_stretch` を呼ぶ。 目標のカーブは `targets` の範囲で `pitch_shift_curve_in` を求め、出力の時刻に当たる元音源時刻の値を使う。 無音化の範囲は時間マップで出力に写して `mute_coefficient`) **→ Step 4: GREEN**
- [ ] **Step 5: コミット**: `feat: vox-render にフレーズの時間を変えるレンダリングを作る`

### Task 6: 端数の持ち越しと戻し、まとめた要素

**Files:**
- Modify: `crates/vox-render/src/time_render.rs`

**Interfaces:**
- Consumes: Task 5

- [ ] **Step 1: 失敗するテストを書く**
  - **V6** `the_carry_shifts_the_following_note_by_less_than_half_a_period`: 端数を持ち越した後ろの音符が、元のサンプルを半周期以内ずらしたもの。 声が途切れた後と間の後は時間マップの位置 (ビット単位)。 戻すつなぎが直前の子音の中にない。 1 ホップの間 (有声・無声・無音)
  - **V7** `the_carry_returns_within_the_part_after_the_note`: 有声のままフレーズの終わりに達し、後ろの間が 241 サンプル以上なら、音符の直後の部分で戻しきり、音符の中のサンプルは戻すために変わらない (最も静かな所が音符の直後まで続く場合も)。 間が 240・239 なら間の中で戻しきる (間が変わらないときと延びるとき)
  - `low_voice_returns_the_carry_within_the_joint` (80 Hz)、`the_end_of_the_song_drops_the_carry` (終わりの間 0・100 サンプル)
  - `a_zero_margin_edge_connects_directly`: のりしろが 0 の端で、作った声と隣の音を直接つなぐ (クロスフェードなし)
  - **V10 と V5 の音側** `merged_elements_keep_unreached_notes_bitwise`: まとめた要素の中で、時間の編集がないフレーズの、端数が届かない音符のサンプルが、`PsolaRenderer` の今の結果とビット単位で同じ。 声が途切れた後に音高だけを変えた音符が境まで続く場合 (まとめない) も、後ろのフレーズのキーと結果が今と同じ
- [ ] **Step 2: RED → Step 3: 実装 → Step 4: GREEN**
- [ ] **Step 5: コミット**: `feat: vox-render で周期の端数を持ち越して戻す`

### Task 7: キャッシュキー

**Files:**
- Create: `crates/vox-render/src/time_key.rs`

**Interfaces:**
- Produces: `pub struct TimeRenderKey`、`pub struct GapKey`、`TimeRenderKey::new(source, analysis, pitch_marks, phrases: &[Arc<Phrase>], targets: &[SourceRange], range: SourceRange, output: OutputSpan, time_map: &TimeMap, params: &TimeRenderParams, sample_rate, method) -> TimeRenderKey`、`GapKey::new(source, region, material, output_len, params, sample_rate, method) -> GapKey`
- Consumes: Task 1 の `note_keys`

- [ ] **Step 1: 失敗するテストを書く** (**V11**)
  - `a_neighbour_edit_that_changes_my_segments_changes_the_key`、`a_whole_shift_keeps_the_key`、`equal_resolved_maps_give_equal_keys` (`timing.manual` があっても解決した結果が同じなら同じ)、`different_params_or_material_give_different_keys`
  - `the_same_key_renders_the_same_samples`: 同じキーの 2 つの入力を `PsolaTimeRenderer` と `render_gap` で作り、ビット単位で同じ
  - `a_shifted_render_keeps_the_current_key`: フレーズ全体が同じ量だけずれる `Render` の要素は、ずれによらず今の `RenderKey::new` (のりしろを止めたときは `with_target`) のキー
- [ ] **Step 2: RED → Step 3: 実装 → Step 4: GREEN**
- [ ] **Step 5: コミット**: `feat: vox-render に時間を変えるレンダリングと間のキャッシュキーを作る`

### Task 8: 品質テストと文書

**Files:**
- Create: `crates/vox-core/tests/time_rendering_quality.rs`、`crates/vox-core/tests/common/sung.rs`
- Modify: `crates/vox-core/tests/common/mod.rs` (`sung` を足す。 継ぎ目の基準 `seam_ratio`・`largest_second_difference`・`SEAM_LIMIT` を `time_stretch_quality.rs` から `common/quality.rs` へ移し、両方から使う)、`docs/tech-spec.md` (`## レンダリングとキャッシュ` の計画とキーの箇条に時間を変える入口と、再生がまだ使わないこと)、`docs/glossary.md` (公開した型と関数の名前)

- [ ] **Step 1: 失敗するテストを書く** (合成した歌声を解析に通し、計画の列をつないだ音で測る)
  - **V1** `moved_notes_start_within_half_a_period_of_the_map`
  - **V3** `stretched_notes_meet_the_f112_limits` (周期が合う条件と端数が残る条件、伸縮と +200 セント。 継ぎ目の基準は 1 ホップ以上の間に当てる)
  - **V5** `unedited_notes_keep_their_samples_when_a_neighbour_moves`
  - **V6** `the_carry_returns_to_the_map_after_a_break` (継ぎ目の基準を含む)
  - `both_stereo_channels_meet_the_limits`
- [ ] **Step 2: RED** (テストのファイルを足した時点で失敗するのは、補助がないコンパイルエラーでよい) **→ Step 3: 補助と文書 → Step 4: GREEN**: `cargo test --workspace`
- [ ] **Step 5: コミット**: `test: 時間を変えるレンダリングを合成した歌声で確かめ、tech-spec と用語集に書く`

解析したマークで継ぎ目の基準を満たせないとき (f112 の申し送り 2) は、基準を緩めず `NEEDS_CONSULT` で返す。
