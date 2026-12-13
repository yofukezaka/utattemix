# f048: 再生をセグメントの列にしてレンダリングする 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 再生用スナップショットの 1 トラックを音源全体を覆うセグメントの列にし、編集値を持つフレーズをワーカープールでレンダリングして、メモリ上の LRU に置いた結果を鳴らす。

**Architecture:** vox-engine の `TrackPlayback` が `Arc<[PlaybackSegment]>` を持ち、`TrackInput` が列をまたいで読む (リサンプラーの入力の口 `TrackInput::fill` は形を変えない)。 vox-render の `RenderCache` をレンダリング結果の LRU に作り替える。 vox-core の `Playback` が `plan_segments` で計画し、キャッシュを引き、なければ rayon のプールにジョブを出し、結果をチャンネルで受けて列を作り直す。

**Tech Stack:** Rust (edition 2024)、rayon 1.12.0 (`ThreadPool::spawn`)、crossbeam-channel、assert_no_alloc

**Spec:** [docs/superpowers/specs/2026-12-12-f048-segmented-playback.md](../specs/2026-12-12-f048-segmented-playback.md) (Issue #101)。 design doc: [2026-12-12-phase2-render-foundation-design.md](../specs/2026-12-12-phase2-render-foundation-design.md)

## Global Constraints

- 編集値を持つフレーズのないトラックは、音源の全体を参照する 1 つの要素の列とし、再生と出力が今とビット単位で同じ (合意要件 2)
- 列の中身が変わっても入力の版番号 (`input_version`) は変えない。 変えるのは今と同じ場合 (トラックの追加・戻り・ソースの違い、開始位置補正・フェードの変更) だけ
- オーディオコールバックの中でメモリの確保・解放をしない (assert_no_alloc)。 使い終えたスナップショットとレンダリング結果は回収スレッドで解放する
- レンダリングは UI スレッドとオーディオコールバックで行わない。 ジョブの一覧 (`JobKind`) に入れず、ステータス表示に行を出さない
- 失敗 (panic を含む) はログに残し、画面に出さない。 同じドキュメントの版の間は同じキーのジョブを出し直さない
- ディスクのキャッシュを作らない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- `### 以前の feature からの意図した変更` の表に挙げたテスト以外の既存テストの期待値 (literal) を変えない (S14)
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| `PlaybackSegment` の型の形 | `pub struct PlaybackSegment { pub range: SourceRange, pub content: SegmentContent }`、`pub enum SegmentContent { Source(Arc<dyn SegmentSamples>), Rendered(Arc<dyn SegmentSamples>) }`。 `Source` は音源全体 (フレーム番号は元音源時刻そのまま) を指し、`range` の部分だけを読む。 `Rendered` は `range` の長さだけのサンプルを持ち、`index − range.start` で読む |
| 列から要素を探す方法 | `TrackInput` が `&[PlaybackSegment]` を持ち、`frame_at` は `partition_point` (二分探索。 確保なし) で要素を探す。 `fill` は要素をまたいで区間ごとに `copy_from_slice` (フェードありはフレームごと) で書く。 要素が 1 つのときは今と同じ 1 回のコピーになる |
| 先読み (`prefetch.rs`) | 先読みの範囲を要素ごとに切り分け、`SegmentContent::Source` の要素の範囲だけを `touch` する (`Rendered` はヒープ上にあり先読み不要) |
| LRU の上限 | `DEFAULT_RENDER_CACHE_BYTES = 256 * 1024 * 1024` (256 MiB)。 テストは `RenderCache::with_capacity(bytes)` で小さい上限を渡す |
| キャッシュの型 | vox-render の `RenderCache` を LRU に作り替える (`HashMap<RenderKey, Entry>` と使用の通し番号。 外すときは通し番号が最小のものを線形に探す)。 音源参照のセグメントはキャッシュしない |
| キャッシュキーのハッシュ | `RenderKey` を `#[derive(Hash, Eq)]` の値の構造体にし、`HashMap` の既定のハッシュに任せる (別のハッシュ関数を使わない)。 浮動小数点数は `to_bits()` で持つ |
| `-0.0` と `0.0` | 正規化する (`if v == 0.0 { 0.0 } else { v }` の後に `to_bits()`)。 有効値が等しい (`==`) 値は同じキーにする (S16) |
| プールのスレッドの名前 | `analysis-pool-{index}` のまま変えない。 変えると既存テスト `analysis_job_tests.rs` の literal (`"analysis-pool-"`) を変えることになり S14 に反する。 プールの作成は `Session::analysis_pool` から新しい `WorkerPool` (vox-core `worker_pool.rs`) に移し、`Session` と `Playback` が `Arc<WorkerPool>` を共有する (最初に要るときに作る) |
| レンダリングの順番 | 計画の順 (元音源時刻の順) に出す。 古い版のためのジョブは始まる前に取りやめない (結果はキャッシュに入れる) |
| ピッチマークが加わったことを伝える口 | `Session::complete_pitch_marks` の最後で `self.playback.refresh(&current_document, &self.registry, &inputs)` を呼ぶ (`Playback::refresh` は版を変えずに列を作り直す) |
| 意図した変更の表のテスト | Task 1・2・3 の「書き換えるテスト」に挙げる |
| 検証項目の手段 | すべて `cargo test`。 各タスクのテスト名を参照 |

`docs/thoughts/2026-12-13-f048-plan-decisions.md` に、スレッド名を変えない判断と `-0.0` の正規化の判断を記録する (オーケストレーターが書いてコミットする)。

## Review Focus

1. 要素の境界をまたぐコールバックのバッファ (1 フレーム、境界の 1 フレーム前から 2 フレーム) — どの位置で切っても出力が同じ。 Task 1 の `fill_across_elements_matches_for_every_split`
2. 開始位置補正が負で、最初の要素の途中から鳴り始めるトラック — 補正の前は 0.0、要素の境界でずれない。 Task 1 の S11 のテスト
3. ステレオの音源の列 — `Rendered` の要素もチャンネル数 2 でインターリーブのまま読む。 Task 1 の `stereo_rendered_element_is_read_interleaved`
4. レンダリング待ちの間に同じトラックを削除して Undo で戻す — 直前の列がないので音源を鳴らす。 Task 5 の S5 のテスト
5. キャッシュの上限より大きい 1 つの結果 — 入れた直後にほかをすべて外しても、その結果自体は使われ (スナップショットに入り)、合計は上限を超えたままにせず外す。 Task 2 の `an_entry_larger_than_the_capacity_is_returned_but_not_kept`

---

### Task 1: vox-engine — セグメントの列

**Files:**
- Modify: `crates/vox-engine/src/snapshot.rs` (`PlaybackSegment`、`SegmentContent`、`TrackPlayback::segments`、`TrackInput`)
- Modify: `crates/vox-engine/src/mixer.rs`、`resample.rs`、`prefetch.rs`、`lib.rs` (再エクスポート)
- Modify: `crates/vox-engine/src/test_support.rs`、`engine/realtime_tests.rs`、`engine/resample_tests.rs`、`tests/real_device.rs` (`TrackPlayback` の作り方)
- Modify: `crates/vox-core/src/playback.rs` (`render_segment` が 1 要素の列を返す形に合わせるだけ)、`source_adapter.rs` (テストの作り方)、`null_tests.rs` (`playback_values`)
- Test: `crates/vox-engine/src/snapshot.rs` の `#[cfg(test)]`、`crates/vox-engine/src/engine/segment_list_tests.rs` (新規)

**Interfaces:**
- Produces:
  - `pub struct PlaybackSegment { pub range: SourceRange, pub content: SegmentContent }`、`#[derive(Clone)]`
  - `pub enum SegmentContent { Source(Arc<dyn SegmentSamples>), Rendered(Arc<dyn SegmentSamples>) }`、`#[derive(Clone)]`
  - `impl PlaybackSegment { pub fn same_content(&self, other: &PlaybackSegment) -> bool }` — 両方 `Source` なら真、両方 `Rendered` で `Arc::ptr_eq` (データのポインタ) なら真
  - `TrackPlayback { pub track, pub segments: Arc<[PlaybackSegment]>, pub input_version, pub mix }` (`segment` フィールドは消す)
  - `impl TrackPlayback { pub fn sample_rate(&self) -> u32; pub fn channels(&self) -> u16; pub fn frames(&self) -> FrameCount; pub fn whole_source(segment: Arc<dyn SegmentSamples>) -> Arc<[PlaybackSegment]> }` — `sample_rate`・`channels` は先頭の要素から、`frames` は最後の要素の `range.end`。 列が空なら 0。 `whole_source` は `[0, segment.frames())` を `Source` で覆う 1 要素の列

**書き換えるテスト (意図した変更、期待値は変えない):** `null_tests.rs` の `playback_values` (`.segment.frames()` → `.frames()`、`.segment.sample_rate()` → `.sample_rate()`)、`source_adapter.rs` の `rd4_the_engine_reads_only_the_segment_and_never_calls_the_source` と `segment_view_exposes_the_segment_samples_without_copying` (作り方だけ)、`vox-engine` の `test_support.rs` の `track`・`track_v`・`probe_track` を使うすべてのテスト (作り方だけ)、`tests/real_device.rs`

- [ ] **Step 1: 失敗するテストを書く** (`segment_list_tests.rs`、`test_support.rs` に `fn list_track(id: u64, elements: Vec<(u64, u64, Element)>, channels: u16, rate: u32) -> TrackPlayback` を加える。 `Element` は「音源のサンプル列」か「レンダリング結果のサンプル列」)
  - `single_source_element_matches_the_previous_output`: 1 要素の列のトラックの `Rig::read(4096)` が、音源のサンプル `[0.1, 0.2, ...]` (literal) をそのまま左右に並べたものと一致 (S1)
  - `fill_across_elements_matches_for_every_split`: 音源 `[1.0..=8.0]` (8 フレーム、モノラル) を `[0,3)` Source、`[3,5)` Rendered `[30.0, 40.0]`、`[5,8)` Source の列にし、出力の左が `[1,2,3,30,40,6,7,8]` (literal)。 コールバックのバッファを 1、2、3、7、100 フレームにしても同じ (S2 のバッファの大きさ、境界の両側)
  - `stereo_rendered_element_is_read_interleaved`: ステレオで同じ形、`Rendered` の要素の左右が入れ替わらない
  - `s11_offset_and_fade_apply_over_the_whole_track`: 音源 `[1.0..=8.0]` (モノラル) を `[0,3) Source、[3,5) Rendered [30.0, 40.0]、[5,8) Source` の列にし、フェードイン 3・フェードアウト 3 フレーム (フェードの境が要素の境 3 と 5 に重なる)、開始位置補正 +2 と −2 の各場合で、出力の左をフェードを掛けた値の literal で確かめる (補正 +2 なら `[0, 0, 1×0/3, 2×1/3, 3×2/3, 30, 40, 6×2/3, 7×1/3, 8×0/3]` を f32 で計算した値)。 あわせて、中身を全部 Source にした 3 要素の列と 1 要素の列の出力がビット単位で同じ
  - `s10_no_allocation_with_multiple_elements`: 3 要素の列で再生・シーク・ループの折り返しを含む `Rig::callback` (既存の violation 検査) が通る。 スナップショットを差し替えた後、`Rendered` の要素の `ProbeSegment` が回収スレッド (`vox-engine-reclaim`) で drop される
  - `s9_resampler_is_kept_and_far_output_is_unchanged`: トラック 44100 Hz・出力 48000 Hz で、同じ `input_version` のまま列だけを `[0,a) Source、[a,b) Rendered、[b,n) Source` に差し替えたスナップショットに替えると、リサンプラーの受け渡しの数 (`Rig` の既存の数え方) が増えず、出力時刻で `[a − W, b + W)` (W はリサンプラーが入力を参照する幅) の外の出力が、差し替えない場合とビット単位で同じ。 W は `vox_dsp` の `StreamResampler` のブロックの長さと `latency_frames()` から求めた値を literal で書き、求め方をコメントに残す。 S9 は feature doc が「編集値のない同じトラックの出力と同じ」という同値の確かめとして定めているため、比較の相手は同じテストの中で作った出力とする (W は literal)
- [ ] **Step 2: テストを実行して失敗を確かめる** — `cargo test -p vox-engine segment_list` がコンパイルエラーか失敗
- [ ] **Step 3: 実装する** — 上の Interfaces の型を `snapshot.rs` に置き、`TrackInput::new(segments: &'a [PlaybackSegment], channels, mix)` に変える。 `frame_at`・`fill`・`index_at`・フェードの `length` (= `frames()`) は列の全体の元音源時刻で数える。 `mixer.rs`・`resample.rs` (`needs_resampler`、`ResamplerDelivery::matches`、`mix_track`)・`end_frame` は `segment.*()` の代わりに `TrackPlayback` のメソッドを使う。 `prefetch.rs` は要素ごとに範囲を切り分けて `Source` の要素だけ `touch` する。 vox-core の `Playback::render_segment` は `TrackPlayback::whole_source(segment_view)` を返す
- [ ] **Step 4: テストを実行して通ることを確かめる** — `cargo test -p vox-engine` と `cargo test -p vox-core` がすべて PASS (既存テストの期待値は変えていない)
- [ ] **Step 5: コミット** — `feat: 再生のトラックをセグメントの列にする`

### Task 2: vox-render — レンダリング結果の LRU とキャッシュキー

**Files:**
- Modify: `crates/vox-render/src/cache.rs` (作り替え)、`segment.rs` (`Segment::new` を `pub` に)、`lib.rs`
- Test: `crates/vox-render/src/cache.rs` の `#[cfg(test)]`

**Interfaces:**
- Produces:
  - `pub const DEFAULT_RENDER_CACHE_BYTES: usize = 256 * 1024 * 1024;`
  - `#[derive(Debug, Clone, PartialEq, Eq, Hash)] pub struct RenderKey { .. }` — 中身は private。 `pub fn RenderKey::new(source: SourceHash, analysis: AnalysisHash, pitch_marks: PitchMarksHash, phrase: &Phrase, range: SourceRange, sample_rate: u32, method: &'static str) -> RenderKey`。 音符ごとに `src`、`center.base`、`center.effective()`、`modulation_scale.effective()`、`drift_scale.effective()`、`muted` を持つ (浮動小数点数は `-0.0` を `0.0` にしてから `to_bits()`)。 `gain_db`・`timing`・`manual` の有無は入れない。 `pub fn source(&self) -> SourceHash`
  - `pub struct RenderCache` — `pub fn new() -> Self` (上限は `DEFAULT_RENDER_CACHE_BYTES`)、`pub fn with_capacity(bytes: usize) -> Self`、`pub fn get(&mut self, key: &RenderKey) -> Option<Arc<RenderedSegment>>` (当たれば最近使ったことにする)、`pub fn insert(&mut self, key: RenderKey, rendered: Arc<RenderedSegment>)` (容量 = `samples.len() * 4` バイト。 合計が上限を超える間、最も長く使われていないものを外す。 入れたもの自身が上限を超えるなら保持しない)、`pub fn used_bytes(&self) -> usize`、`pub fn len(&self) -> usize`、`pub fn retain_sources(&mut self, keep: &HashSet<SourceHash>)`
  - `SegmentKey` と `ALGORITHM_VERSION` と `RenderCache::render`・`render_count`・`cached_sources` は消す (vox-core の `Playback::render_segment` は本タスクで `Segment::new` を直接使う形にし、`Playback` の `render_cache` は `RenderCache::new()` のまま持つ。 `retain_sources` の呼び出しは残す)

**書き換えるテスト (意図した変更):** `rd1_identity_render_is_bit_exact`、`rd1_segment_references_source_without_copy`、`rd1_partial_range_is_a_slice_of_the_source`、`rd1_stereo_range_is_in_frames`、`rd1_range_end_beyond_source_is_clamped` は `Segment::new` を直接使う形で `segment.rs` のテストに移し、期待値は変えない。 `rd2_same_key_renders_once`、`rd3_different_source_renders_again`、`rd3_range_differing_by_one_frame_renders_again`、`rd3_key_carries_algorithm_version`、`t1_t2_kept_source_stays_and_dropped_source_goes`、`t3_all_ranges_of_a_source_follow_the_source`、`t4_empty_set_removes_everything`、`t5_retain_does_not_decrease_render_count` は、`RenderKey` と `get`/`insert` の形に書き換える (rd2 → 同じキーは `get` で当たる、rd3 → 音源・範囲 1 フレーム違い・`method` 違いは当たらない、t1〜t4 → `retain_sources` の同じ期待、t5 → `retain_sources` の後も残すソースの結果は `get` で当たる)

- [ ] **Step 1: 失敗するテストを書く**
  - `s6_total_bytes_never_exceed_the_capacity`: 上限 100 バイトのキャッシュに 40 バイト (10 サンプル) の結果を 3 つ入れると、`used_bytes()` が 80 で `len()` が 2、最初に入れたものが `get` で `None` (境界: 80 は上限の内、120 は外)
  - `s6_least_recently_used_is_evicted_first`: A、B を入れて A を `get` した後に C を入れると、B が外れ A と C が残る
  - `an_entry_larger_than_the_capacity_is_returned_but_not_kept`: 上限 100 バイトに 104 バイトの結果を入れると `len()` が 0 で `used_bytes()` が 0。 呼び出し側が持つ `Arc` はそのまま読める
  - `s6_evicted_result_stays_alive_while_referenced`: 外れた結果の `Arc` の `strong_count` が 1 で中身が読める
  - `s16_same_effective_values_make_the_same_key`: 中心音高の `manual` が `base` と同じ値の音符と `manual` なしの音符で、`RenderKey::new` が等しい。 `manual` が `base` + 1 セントなら等しくない (境界の両側)。 揺れ・ドリフトの倍率も同じ
  - `negative_zero_and_zero_make_the_same_key`: `drift_scale.manual` が `-0.0` と `0.0` で等しい
  - `gain_and_timing_do_not_change_the_key`: `gain_db.manual` と `timing.manual` だけが違う音符で等しい
  - `analysis_and_pitch_marks_change_the_key`: `AnalysisHash`・`PitchMarksHash`・`sample_rate` のどれかが違えば等しくない
- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-render cache` が失敗
- [ ] **Step 3: 実装する** — 上の Interfaces のとおり
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-render` と `cargo build --workspace` が成功
- [ ] **Step 5: コミット** — `feat: レンダリング結果のキャッシュを容量上限つきの LRU にする`

### Task 3: vox-core — ワーカープールとレンダリングのジョブ

**Files:**
- Create: `crates/vox-core/src/worker_pool.rs` (`WorkerPool`)、`crates/vox-core/src/render_jobs.rs` (`RenderJobs`。 単体テストは同じファイルの `#[cfg(test)]`)
- Modify: `crates/vox-core/src/session.rs` (`analysis_pool` を `WorkerPool` に置き換える。 解析とピッチマークのジョブの挙動は変えない)、`lib.rs`

**Interfaces:**
- Consumes: Task 2 の `RenderKey`、vox-render の `VoiceRenderer`・`PhraseRenderInput`・`RenderedSegment`
- Produces:
  - `pub(crate) struct WorkerPool` — `pub(crate) fn new() -> Arc<WorkerPool>`、`pub(crate) fn get(&self) -> Option<Arc<rayon::ThreadPool>>` (最初の呼び出しで、今の `analysis_pool` と同じスレッド数・名前 `analysis-pool-{index}` で作る。 作れなければ `None`。 `OnceLock` で 1 回だけ作る)、`pub(crate) fn with_threads(n: usize) -> Arc<WorkerPool>` (テスト用)
  - `pub(crate) struct RenderRequest { pub key: RenderKey, pub source: Arc<dyn SourceSamples>, pub phrase: Arc<Phrase>, pub range: SourceRange, pub frames: Arc<AnalysisFrames>, pub pitch_marks: Arc<PitchMarks> }`
  - `pub(crate) struct RenderDone { pub key: RenderKey, pub result: Result<Arc<RenderedSegment>, String> }`
  - `pub(crate) struct RenderJobs` — `pub(crate) fn new(pool: Arc<WorkerPool>, renderer: Arc<dyn VoiceRenderer>) -> RenderJobs`、`pub(crate) fn submit(&mut self, request: RenderRequest)` (`in_flight` にあるキーは出さない。 出したら `started` を 1 増やす)、`pub(crate) fn is_in_flight(&self, key: &RenderKey) -> bool`、`pub(crate) fn try_recv(&mut self) -> Option<RenderDone>` (`epoch` が今と違う結果は捨てて次を見る。 受けたキーは `in_flight` から外す)、`pub(crate) fn new_epoch(&mut self)` (`epoch += 1`、`in_flight` を空にする)、`pub(crate) fn started(&self) -> u64`、`pub(crate) fn set_renderer(&mut self, renderer: Arc<dyn VoiceRenderer>)`
  - ジョブの中身: `WorkerPool::get()` の `ThreadPool::spawn` に、`catch_unwind(AssertUnwindSafe(|| renderer.render(&input)))` を包んだ処理を渡し、`(epoch, RenderDone)` を crossbeam のチャンネルで送る。 panic は `Err(panic のメッセージ)` にする。 プールがなければ、出さずに `Err` の結果をすぐ受けられるようにする

- [ ] **Step 1: 失敗するテストを書く** (テスト用の `VoiceRenderer` は、入力のサンプルに 2.0 を掛ける・panic する・呼ばれたスレッドの名前を記録する、の 3 つ)
  - `a_result_comes_back_through_the_channel`: 4 フレームの入力 `[0.5, -0.25, 1.0, 0.0]` を出すと、`try_recv` を待って受けた結果の `samples` が `[1.0, -0.5, 2.0, 0.0]`
  - `the_same_key_is_not_submitted_twice_while_in_flight`: 結果を受ける前に同じキーを 2 回出すと `started()` が 1。 受けた後にもう一度出すと 2
  - `a_panic_becomes_a_failed_result`: panic するレンダラーで `Err` を受け、プロセスが止まらない
  - `results_from_an_older_epoch_are_dropped`: 出した後に `new_epoch()` すると、その結果を `try_recv` が返さない
  - `s4_rendering_runs_on_the_worker_pool_threads`: 記録したスレッドの名前が `analysis-pool-` で始まり、テストのスレッドの名前と違う
  - `s13_rendering_is_the_same_for_one_and_many_threads`: `PsolaRenderer` で、`WorkerPool::with_threads(1)` と `with_threads(4)` で同じ入力を 2 回ずつ出した 4 つの結果の `samples` がビット単位で同じ (入力は vox-testkit の正弦波と、そのフレームの値・ピッチマーク)
- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-core render_jobs` が失敗
- [ ] **Step 3: 実装する** — 上の Interfaces のとおり。 `Session` は `Arc<WorkerPool>` を持ち、解析とピッチマークのジョブは `pool.get()` を使う
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core` がすべて PASS (`analysis_job_tests.rs` の既存テストを含む)
- [ ] **Step 5: コミット** — `feat: レンダリングのジョブをワーカープールで動かす口を加える`

### Task 4: vox-core — 計画、結果の反映

**Files:**
- Modify: `crates/vox-core/src/source_adapter.rs` (`RenderedView`: `Arc<RenderedSegment>` とチャンネル数・サンプルレートを持ち `SegmentSamples` を実装)、`crates/vox-core/src/session.rs` (`poll` と `complete_pitch_marks` からの呼び出し、テスト用の口)、`crates/vox-core/src/playback.rs`
- Test: `crates/vox-core/src/render_playback_tests.rs` (新規)

**Interfaces:**
- Consumes: Task 1 の `PlaybackSegment`・`SegmentContent`・`TrackPlayback::segments`、Task 2 の `RenderKey`・`RenderCache`、Task 3 の `WorkerPool`・`RenderJobs`・`RenderRequest`・`RenderDone`、vox-render の `plan_segments`・`PlannedSegment`・`VoiceRenderer`・`PsolaRenderer`・`PhraseRenderInput`・`RenderedSegment`
- Produces:
  - `pub(crate) struct RenderInputs<'a> { pub analysis: &'a AnalysisStore, pub pitch_marks: &'a PitchMarkStore }` — `Session` が自分のフィールド (`self.analysis`、`self.pitch_marks`) への参照から作る (クロージャで `self` 全体を借りると `self.playback` の可変の借用と衝突するため、ストアを直接渡す)
  - `Playback::document_changed(&mut self, old: &Document, new: &Document, registry: &SourceRegistry, inputs: &RenderInputs)` — 版が変わった: 失敗の集合を空にしてから列を作り直す
  - `Playback::refresh(&mut self, document: &Document, registry: &SourceRegistry, inputs: &RenderInputs)` — 版を変えずに列を作り直す (ピッチマークが加わったとき・レンダリングの結果を受けたとき)。 失敗の集合は空にしない。 入力の版番号は変えない
  - `Playback::poll_renders(&mut self) -> bool` — 結果を受けてキャッシュ (成功) か失敗の集合 (失敗。 `tracing::warn!` でログ) に入れ、1 つでも受けたら真。 `Session::poll` が真なら `refresh` を呼ぶ
  - テスト用 (`#[cfg(any(test, feature = "test-hooks"))]`): `Session::set_voice_renderer_for_test(&mut self, renderer: Arc<dyn VoiceRenderer>)`、`Session::set_render_cache_capacity_for_test(&mut self, bytes: usize)`、`Session::render_jobs_started_for_test(&self) -> u64`、`Session::insert_pitch_marks_for_test` (既存がなければ)

**列の作り方 (`Playback` のトラックごと):**
1. 歌ってみたボーカルで解析結果を持たないか、ほかの役割のトラック → `TrackPlayback::whole_source`。 既存の列が 1 要素の Source ならその `Arc` を使い回す
2. 解析結果を持つボーカル → `plan_segments(&analysis.phrases, frames, rate)`。 `Source(range)` は `Source` の要素。 `Render { phrase, range }` は: 解析のフレームの値かピッチマークがなければ `Source`。 あれば `RenderKey::new(...)` を作り、次の順に引く。
   1. 使用中の結果 (`in_use: HashMap<RenderKey, Arc<RenderedView>>`。 今の列の `Rendered` の要素と、`poll_renders` が受けたばかりの結果) にあれば、その `Arc<RenderedView>` をそのまま使う (包み直さない。 `same_content` の `Arc::ptr_eq` を保つため)
   2. キャッシュにあれば、`RenderedView` で包んで `in_use` に入れて使う
   3. 失敗の集合にあれば `Source`
   4. それ以外は「待ち」とし、そのキーが `in_flight` になければジョブを出す
   - 列を作り終えたら、`in_use` を今のすべての列の `Rendered` の要素のキーだけに絞る。 これで、キャッシュから外れた結果も、列にある間はジョブを出し直さない (外れた結果をまた使うときにレンダリングし直すのは、列から一度消えた後)。 上限より大きい結果も、列にある間は鳴り続け、出し直さない
3. トラックに待ちがあり、直前の列 (`self.tracks` に同じソースで残っている列) があれば直前の列を使う。 なければ待ちを `Source` にした列を使う。 係数・補正・フェードは新しい版の値
4. 新しい列が直前の列と要素ごとに同じ範囲・`same_content` なら直前の `Arc` を使い回す
5. 入力の版番号は今の決まりのまま (列の中身では変えない)

**ジョブ:** `Playback` が `RenderJobs` と `failed: HashSet<RenderKey>` を持つ。 `Playback::document_replaced` は `RenderJobs::new_epoch()`、`failed`・`in_use` を空にし、キャッシュは `retain_sources(&keep)`。

**書き換えるテスト:** なし (`analysis_job_tests.rs` のスレッド名の期待値は変えない)

期待値の扱い: S2 の比較の相手 `PsolaRenderer` は vox-render のコードで、テストの対象 (vox-core) の本番コードに当たらないため、その出力との比較を期待値にしてよい。 元のサンプルは vox-testkit で作ったテストの入力を literal として扱う。

- [ ] **Step 1: 失敗するテストを書く** (`render_playback_tests.rs`。 既存の `null_tests.rs` の `Loaded`・`play_from_the_start` と `FakeOutput::callback` を使い、3 フレーズの歌ってみたボーカルの解析結果とピッチマークをテストが入れる)
  - `s1_tracks_without_edits_have_one_whole_source_element`: 解析結果なし・あり (編集値なし)・カラオケで、各トラックの列が 1 要素で `range` が `[0, 音源のフレーム数)`、`SegmentContent::Source`、入力の版番号が今と同じ値 (literal)
  - `s2_only_the_edited_phrase_is_rendered`: 真ん中のフレーズの 1 音符の中心音高の `manual` を `base` + 100 にし、レンダリングが終わるまで `poll` した後の出力が、前後のフレーズの音符の範囲と、のりしろの外で元のサンプルとビット単位で同じで、レンダリングの範囲で `PsolaRenderer.render(...)` を直接呼んだ結果とビット単位で同じ。 のりしろの端の 1 フレーム内側と外側を確かめる。 バッファ 1、100、4096 で同じ
  - `s3_gain_or_timing_only_does_not_render`: `gain_db.manual` だけ、`timing.manual` だけの各場合に、出力が元のサンプルとビット単位で同じで `render_jobs_started_for_test()` が 0
  - `s4_rendering_is_not_on_the_ui_or_callback_thread_and_adds_no_job_row`: 呼ばれたスレッドの名前を記録するテスト用の `VoiceRenderer` で、名前が `analysis-pool-` で始まり、テストのスレッドとコールバックのスレッドの名前でない。 レンダリング中も `session.jobs()` が空
  - `s7_without_pitch_marks_the_source_plays_until_marks_arrive`: ピッチマークなしで編集値を持たせると出力が元のサンプルとビット単位で同じでジョブ 0。 `complete_pitch_marks` を通してマークを加えると 1 回レンダリングされ、出力がその結果になる。 ピッチマークを求めるのに失敗させた組 (`record_pitch_marks_failure`) ではジョブ 0、出力が元のまま、`session.jobs()` が空でエラーのイベントが出ない
  - `s8_a_panicking_renderer_falls_back_to_the_source`: panic するテスト用の `VoiceRenderer` で、`poll` を重ねても出力が元のサンプルとビット単位で同じ、エラーのイベントなし、`render_jobs_started_for_test()` が 1 のまま (同じ版の間は出し直さない)。 版を変えた (別の音符の音量を変えた) 後は 2 になる
  - `s16_manual_equal_to_base_does_not_render`: 中心音高・揺れ・ドリフトの `manual` を `base` と同じ値にした音符だけのフレーズで、出力が元のままでジョブ 0。 1 音符の中心音高を `base` + 100 にするとそのフレーズだけがジョブになり (ジョブ 1)、ほかの音符の `manual` (base と同じ値) の有無だけ違う版に替えてもジョブが 1 のまま
  - `two_edited_phrases_with_a_cache_for_one_settle`: 上限をレンダリング結果 1 つ分にして 2 つのフレーズを同時に編集すると、`poll` と `refresh` を 10 回重ねてもジョブが 2 のまま増えず、出力が 2 つのレンダリング結果になる
  - `an_oversized_result_plays_and_is_not_rendered_again`: 上限を結果 1 つより小さくすると、ジョブが 1 のまま増えず、出力がその結果になる
  - `s6_cache_hit_and_eviction`: 上限をレンダリング結果 1 つ分にして、フレーズ A を編集 → レンダリング (1)、Undo → Redo で同じキー → 出し直さない (1)、フレーズ B を編集 → (2) で A が外れる、A に戻すとまたレンダリング (3)。 外れた A を持つスナップショットのコールバックが鳴り続ける。 アプリのキャッシュのフォルダ (テストのセッションのキャッシュのディレクトリ) のファイルの一覧が、レンダリングの前と後で同じ
- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-core render_playback` が失敗
- [ ] **Step 3: 実装する** — 上の「列の作り方」と「ジョブ」のとおり。 `Session` の `document_changed` の呼び出し 6 か所に `RenderInputs` を渡す
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core` がすべて PASS
- [ ] **Step 5: コミット** — `feat: 編集値を持つフレーズをワーカープールでレンダリングして鳴らす`

### Task 5: vox-core — 直前の版を鳴らす、差し替え

**Files:**
- Modify: `crates/vox-core/src/playback.rs`、`session.rs` (必要なら)
- Test: `crates/vox-core/src/render_playback_tests.rs`

**Interfaces:**
- Consumes: Task 3・Task 4 のすべて

- [ ] **Step 1: 失敗するテストを書く** (結果を手で止められるテスト用の `VoiceRenderer`: `release()` するまで `render` が返らない)
  - `s5_the_previous_list_plays_until_rendering_finishes`: フレーズ B を編集した版 1 のレンダリングを終えて鳴らした後、B の編集値を変えた版 2 にすると、止めている間の出力が版 1 の出力とビット単位で同じ。 `release` して `poll` した後は版 2 の結果。 待ちの間に版 3 にすると最後は版 3 の結果。 待ちの間に音量を変えると、待たずに出力の大きさが変わる (literal の倍率で確かめる)
  - `s5_a_track_without_a_previous_list_plays_the_source`: 読み込んだ直後に編集値を持たせた版では、止めている間の出力が元のサンプルとビット単位で同じ。 トラックを削除して Undo で戻した直後も同じ
  - `s12_results_from_before_a_replacement_are_not_used`: 待ちの間に新規プロジェクト (と、別のプロジェクトを開く) にし、`release` して `poll` しても、新しいドキュメントのスナップショットに前の結果の要素がない (列がすべて `Source`)
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する** — Task 4 の「列の作り方」の手順 3 と、Task 3 の `epoch` が足りていなければ補う
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`
- [ ] **Step 5: コミット** — `feat: レンダリングを待つ間は直前の版の列を鳴らす`

### Task 6: 文書

**Files:**
- Modify: `docs/tech-spec.md` (`## レンダリングとキャッシュ`、`## スレッド設計`)、`docs/glossary.md`
- Create: `docs/adr/0034-render-cache-in-memory-lru.md` (PR を作る時点で次の番号を確かめる)

- [ ] **Step 1:** tech-spec の `## レンダリングとキャッシュ` を、セグメントの列の形、ビット一致の単位 (フレーズ) とのりしろ (最大 20 ms)、直前の版を鳴らす規則、メモリの LRU だけ (上限 256 MiB) でディスクは Issue #31 と後で扱うこと、キャッシュキーの中身に改める。 `## スレッド設計` のワーカープールの行と段落をレンダリングを載せた形に改める
- [ ] **Step 2:** ADR を `docs/adr/README.md` のテンプレートで書く。 決定 (メモリの LRU だけ、キャッシュキーに解析のフレームの値とピッチマークのハッシュ)、ADR 0020 からの変更、f030 の `## 範囲外` の「容量の管理 (Issue #31、round 2)」と合意要件 16 の食い違いの経緯、`- 対象クレート: なし`。 f030 は変えない
- [ ] **Step 3:** glossary の `Segment`・`RenderCache` の行を改め、`PlaybackSegment`・`SegmentContent`・`RenderKey`・`WorkerPool` の行を加える
- [ ] **Step 4:** `pwsh scripts/check-adr.ps1` が `True`、`git diff origin/main -- docs/superpowers/specs/2026-12-12-f030*` が空 (S15)
- [ ] **Step 5: コミット** — `docs: セグメントの列とレンダリングのキャッシュの文書を改める`

## 検証項目との対応

| 検証項目 | テスト |
| --- | --- |
| S1 | Task 1 `single_source_element_matches_the_previous_output`、Task 4 `s1_tracks_without_edits_have_one_whole_source_element`、既存の N1〜N5・`notes_do_not_change_the_playback`・`an_analysis_only_change_keeps_the_playback_input_and_the_output`・J15 |
| S2 | Task 1 `fill_across_elements_matches_for_every_split`、Task 4 `s2_only_the_edited_phrase_is_rendered` |
| S3 | Task 4 `s3_gain_or_timing_only_does_not_render` |
| S4 | Task 3 `s4_rendering_runs_on_the_worker_pool_threads`、Task 4 `s4_rendering_is_not_on_the_ui_or_callback_thread_and_adds_no_job_row` |
| S5 | Task 5 `s5_*` |
| S6 | Task 2 `s6_*`・`an_entry_larger_than_the_capacity_is_returned_but_not_kept`、Task 4 `s6_cache_hit_and_eviction` |
| S7 | Task 4 `s7_without_pitch_marks_the_source_plays_until_marks_arrive` |
| S8 | Task 4 `s8_a_panicking_renderer_falls_back_to_the_source` |
| S9 | Task 1 `s9_resampler_is_kept_and_far_output_is_unchanged` |
| S10 | Task 1 `s10_no_allocation_with_multiple_elements` |
| S11 | Task 1 `s11_offset_and_fade_apply_over_the_whole_track` |
| S12 | Task 5 `s12_results_from_before_a_replacement_are_not_used` |
| S13 | Task 3 `s13_rendering_is_the_same_for_one_and_many_threads` |
| S14 | `cargo test --workspace` (各タスクの「書き換えるテスト」以外の期待値を変えない) |
| S15 | Task 6 |
| S16 | Task 2 `s16_same_effective_values_make_the_same_key`、Task 4 `s16_manual_equal_to_base_does_not_render` |
