# 書き出しの音を作る計算 Implementation Plan (#274)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 1 つの版のドキュメントから、再生と同じ実装で、全体の MIX の音 (2 チャンネルの 32 bit float) を作れるようにする。

**Architecture:** vox-engine に、`Mixer::mix` と `ResamplerBank` をコールバックの外で動かす `ExportMixer` を置く。 vox-core では、UI スレッドで書き出しの内容 (`ExportContent`) を写し取り、別のスレッドで足りないレンダリングを作って書き出し専用の列 (`ExportAudio`) にし、範囲を決めて少しずつ混ぜる (`ExportMix`)。 計画の要素とキーを作る処理は、`SegmentPlanner` から状態を持たない関数に切り出し、再生と共有する。

**Tech Stack:** Rust、vox-dsp、vox-engine、vox-core (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f144-export-mix.md` (正本は `docs/superpowers/specs/2026-12-22-phase3-export-help-design.md` の `### 書き出し: 音の作り方`・`### 書き出し: 範囲`)

## Global Constraints

- 書き出しは、再生と同じ `Mixer::mix` (切り替えなし) と `ResamplerBank` を使う。 混ぜる式とリサンプルを別に書かない
- 書き出しのレートと同じレートのトラックは、リサンプルしない。 違うトラックは 1 回だけリサンプルする
- 出力を切り詰めない。 有限でない値は 0 にしてログに残す
- 再生中のスナップショット、比較の設定、待ちの間の置き場は使わない。 パンは、いつもトラックの値
- 同じ版の再生と、同じキー・同じ要素になる。 音が出るトラックの判定は、再生の `rebuild` と共有する 1 つの関数にする
- 作れないときに、元の音で代えない。 解析のフレームの値がないことと、レンダリングの失敗を、見分けられる形で返す
- 再生中のエンジンと `Session` の状態を変えない。 ドキュメント・履歴・保存形式・画面を変えない
- 既存のテストの期待値を変えない (ヌルテストを含む)。 変えないと通らないテストが見つかったら、直さずに `NEEDS_CONSULT` で止まる
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない
- テストの期待値は literal で書き、確かめる対象の関数で計算しない
- 依存ライブラリを足さない。 書き出しのジョブ、断る条件の画面、モノラル化、整数化、ファイルは作らない (#275・#276)

## Review Focus

- 同じ音源の 2 つのトラックで、編集が同じ・違う: 同じ要素は 1 回だけ作り、違う編集は混ざらない (Task 4 の `tracks_of_one_source_share_equal_elements_only`)
- ステレオの音源で編集がある: 左右が入れ替わらず、長さが狂わない (Task 5 の `m2_a_stereo_edited_track_matches_the_playback`)
- 中止を求めたとき、動いているレンダリングが長くても、終わるのを待たずに戻る (Task 4 の `m12_cancel_returns_while_a_render_is_running`)
- 書き出しの途中で編集・トラックの削除・プロジェクトの差し替えがあっても、写し取った内容の音のままである (Task 5 の `the_content_is_unchanged_by_later_edits`)
- 開始位置補正が負で大きく、曲の頭より前で終わるトラックがある: panic せず、曲の終わりは残りのトラックで決まる (Task 2 の `a_track_that_ends_before_the_song_is_silent`)

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 口の形と名前 | 繰り返し呼ぶ形。 `next_block` を呼ぶたびに 1 区切りを進め、呼び出し側が区切りの間で中止と進み具合を扱う。 名前は各タスクの Interfaces |
| 共有する部分の切り出し方 | `plan_elements`・`work_of`・`new_element_key`・`has_timing_edit`・`method_of` を、状態を持たない `track_plan.rs` に移す。 前の計画からのキーの使い回しは、`previous` を渡す引数で残す。 書き出しは空の `previous` を渡す |
| 並列の数とプールの分け方 | 再生と同じ `WorkerPool` を使い、書き出しが同時に出すジョブを `max(1, スレッド数 ÷ 2)` までにする。 残りのスレッドが空くので、再生のジョブが後ろで待ち続けない。 プールを分けるとスレッドが増え、CPU の取り合いになる |
| 1 回に作るフレーム数 | 4096 (`EXPORT_BLOCK_FRAMES`)。 レートの比の最大 48 でも入力のバッファに収まり、中止を短い間隔で確かめられる |
| 進み具合の数え方 | 用意は 0.0〜1.0 の割合。 ピッチマークを求める分を 0.0〜0.2、レンダリングを 0.2〜1.0 とし、レンダリングは作った出力のフレーム数 ÷ 作る出力のフレーム数。 戻らない。 混ぜる段は `ExportMix::progress` が (済んだフレーム数, 全体のフレーム数) を返し、範囲の前を捨てる分も数える |
| M2 と音が出ないトラック | 両方で確かめる。 音が出るトラックだけのデータでは `to_bits()` で比べる。 音が出ないトラックを含むデータでは、両方が 0.0 (符号は問わない) か、`to_bits()` が同じなら同じとする |
| 検証項目の具体値と置き場所 | 下の表と各タスク |

| ID | 置き場所 |
| --- | --- |
| M1 | vox-dsp `resample.rs` のテスト (Task 1)、vox-engine `export.rs` のテスト (Task 2) |
| M5・M6・M10 の計算 | vox-engine `export.rs` のテスト (Task 2) |
| M8・M9・M12 (用意) | vox-core `export_audio_tests.rs` (Task 4) |
| M2・M3・M4・M6 (秒の丸め)・M7・M12 (混ぜる段) | vox-core `export_mix_tests.rs` (Task 5) |
| M11 | Task 6 |
| M10 の既存のテスト | 全テスト |

**順番**: Task 1・2 は、ほかの作業を待たずに進める。 Task 3 からは `segment_planner.rs` と `playback.rs` に触れるので、#244 のマージを取り込んでから始める。

---

### Task 1: リサンプラーの出力が 1 回のフレーム数によらないことを確かめる (M1)

**Files:**
- Test: `crates/vox-dsp/src/resample.rs` (`mod tests`)

**Interfaces:**
- Consumes: `StreamResampler::new(source_rate, target_rate, channels, input_capacity_frames)`、`render(frames, fill, emit)`
- Produces: なし (本番のコードは変えない)

- [ ] **Step 1: テスト `the_output_does_not_depend_on_the_frames_per_call` を書く**

入力はステレオで、左が `0.5 * sin(2π·440·n/source_rate)`、右が `0.25 * sin(2π·1000·n/source_rate)`。 次の表の組ごとに、`total` フレームを 1 回 4096 (最後は端数) で作ったものを基準にし、1 回 `1`・`block − 1`・`block`・`block + 1`・`16384` で作ったものと、`1, block, 7, block + 1, 4096` を順に繰り返して作ったものを、`to_bits()` で比べる。 表の `block` が `resampler.block_out` と等しいことも確かめる。

| 入力 → 出力のレート | 選んだ理由 | `block` | `total` | 方式 |
| --- | --- | --- | --- | --- |
| 44100 → 48000 | 上げる。 簡単でない比 | 320 | 20000 | `Fft` |
| 48000 → 44100 | 下げる。 簡単でない比 | 294 | 20000 | `Fft` |
| 48000 → 96000 | 上げる。 簡単な比 | 512 | 20000 | `Fft` |
| 96000 → 48000 | 下げる。 簡単な比 | 128 | 20000 | `Fft` |
| 44101 → 48000 | 最大公約数が 1 で、内部のブロックが大きい | 48000 | 100000 | `Fft` |
| 383999 → 8000 | sinc 補間 | 32 | 20000 | `Async` |

基準の出力に、0.0 でないサンプルがあることも確かめる (空振りを防ぐ)。 1 フレームずつの 44101 → 48000 が 5 秒を超えるなら、その組の `1` だけ `total` を 50000 にしてよい (ブロックの境 48000 は越える)。

- [ ] **Step 2: 実行する**

Run: `cargo test -p vox-dsp the_output_does_not_depend_on_the_frames_per_call`
Expected: PASS。 性質を確かめるテストなので、本番のコードを変えずに通るのが想定。 通ったら、テストが違いを見つけられることを、比べる列の 1 サンプルを一時的に変えて確かめ、戻す

通らなければ、直さずに `NEEDS_CONSULT` で止まる。 どの組・どの幅で、何フレーム目から違うかを報告に書く (仕様の `### 最初に確かめること` の扱いに入る)。

- [ ] **Step 3: コミット**

`test: リサンプラーの出力が 1 回のフレーム数によらないことを確かめる (#274)`

---

### Task 2: vox-engine の書き出し用のミックスの口

**Files:**
- Create: `crates/vox-engine/src/export.rs`
- Modify: `crates/vox-engine/src/lib.rs`、`snapshot.rs` (`track_end_frame` の切り出し)、`resample.rs` (`MAX_RESAMPLER_TRACKS` を `pub` にするだけ)

**Interfaces:**
- Consumes: `Mixer::mix(&mut bank, tracks, None, from, out)`、`ResamplerBank::{new, deliver, adopt}`、`Resampler::new(track_rate, output_rate, channels)`
- Produces (すべて `vox_engine` から公開する):
  ```rust
  /// 1 回に混ぜるフレーム数の上限。
  pub const EXPORT_BLOCK_FRAMES: usize = 4096;

  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum ExportMixError {
      /// リサンプルするトラックが `MAX_RESAMPLER_TRACKS` (256) 本を超える。
      TooManyTracks,
      /// リサンプルの処理が失敗した。
      Resample,
  }

  /// 1 区切りの結果。
  #[derive(Debug, PartialEq)]
  pub enum ExportBlock<'a> {
      /// 範囲の前を作って捨てた (リサンプラーの状態を曲の頭からそろえるため)。
      Skipped,
      /// 範囲の中の音。 2 チャンネルのインターリーブで、1 フレーム以上 `EXPORT_BLOCK_FRAMES` フレーム以下。
      Audio(&'a [f32]),
  }

  pub struct ExportMixer { /* tracks, mixer, bank, buffer, range, position, start, non_finite */ }
  impl ExportMixer {
      pub fn new(tracks: Arc<[TrackPlayback]>, output_rate: u32, range: Range<u64>) -> Result<ExportMixer, ExportMixError>;
      /// 次の区切り。 範囲の終わりまで作ったら `None`。
      pub fn next_block(&mut self) -> Result<Option<ExportBlock<'_>>, ExportMixError>;
      /// (済んだフレーム数, 全体のフレーム数)。 捨てる分も数える。
      pub fn progress(&self) -> (u64, u64);
      /// 0 にした、有限でないサンプルの数 (範囲の中だけ)。
      pub fn non_finite_samples(&self) -> u64;
  }

  /// トラックの終端の出力のフレーム番号 (`TrackPlayback::end_frame` の計算)。
  pub fn track_end_frame(frames: FrameCount, offset: FrameOffset, track_rate: u32, output_rate: u32) -> u64;
  ```

規則:

- 渡された列はすべて混ぜる。 音が出るかの判定は呼び出し側が行う。 `compare` は `Off`、`uncorrected` は `None` の前提 (`debug_assert!`)
- レートが `output_rate` と違うトラックが 1 本でもあれば、位置 0 から混ぜ、`range.start` の前を捨てる。 なければ `range.start` から始める。 区切りは `range.start` で必ず切る
- リサンプラーは、違うトラックごとに 1 つ (`active` だけ。 予備は渡さない) を `deliver` し、`adopt(tracks, &[])` で使い始める。 256 本を超えたら `TooManyTracks`。 256 本ちょうどは作れる
- `range` が空なら、最初の `next_block` が `None` で、`progress` は `(0, 0)`
- 範囲を曲の終わりで切るのは呼び出し側。 終わりの後ろを渡されたら無音になる
- 混ぜた後、有限でないサンプルを 0.0 にして数える。 ほかの値は変えない (切り詰めない。 −0.0 もそのまま)
- `Resample` を返した後は、もう一度呼んでも `Resample` を返す

- [ ] **Step 1: 失敗するテストを書く** (`export.rs` の `mod tests`。 列は `test_support` の `track`・`list_track` などで作る)

| テスト | 確かめること |
| --- | --- |
| `same_rate_tracks_are_mixed_without_resampling` (M5) | 48000 Hz のモノラル `[0.1, -0.2, 0.3, 1.5]` を 48000 で作ると、左右とも同じビット。 `bank` のリサンプラーの数が 0 |
| `m1_the_block_width_does_not_change_the_mix` (M1) | 44100 Hz と 48000 Hz の 2 トラックを 48000 で作った出力が、`Engine` と同じ `Mixer`・`ResamplerBank` を 1 回 1・319・320・321 フレームで直接呼んで作った出力と、ビット単位で同じ |
| `m5_the_length_follows_the_output_rate` (M5) | 44100 フレーム (44100 Hz) のトラックは、`track_end_frame` が 48000 で 48000、96000 で 96000、22050 で 22050。 補正 +4410 なら 48000 で 52800、−44100 と −44101 なら 0 |
| `m5_tracks_of_different_rates_stay_aligned` (M5) | 44100 Hz と 48000 Hz のトラックの、0.5 秒の位置に 1 サンプルの山 (1.0) を置き、それぞれを 96000 で作ると、絶対値が最大のフレームがどちらも 48000 から 1 フレーム以内 |
| `m6_a_range_equals_the_same_part_of_the_whole` (M6) | 44100 Hz と 48000 Hz の 2 トラック (20000 フレーム以上) を 48000 で全体を作り、範囲 `0..1`、`1..2`、`4095..4097`、`4096..8192`、`5000..12345`、`終わり−1..終わり` が、全体の同じ部分とビット単位で同じ。 48000 Hz だけの列でも同じ |
| `m6_an_empty_range_has_no_blocks` (M6) | `5..5` は最初から `None` で、`progress` は `(0, 0)` |
| `m6_a_silent_range_is_silent` (M6) | 開始位置補正 +10000 のトラックの `0..5000` は、5000 フレームすべてが 0.0 と等しい |
| `blocks_cover_the_range_in_order` | 44100 Hz のトラックを 48000 の範囲 `5000..14000` で作ると、`Skipped` の後に `Audio` が続き、`Audio` のフレーム数の和が 9000、どれも 4096 以下。 `progress` は `(4096, 14000)` から始まり、戻らずに `(14000, 14000)` で終わる |
| `m10_non_finite_values_become_zero` (M10) | `[0.5, NaN, inf, -inf, 2.0]` は `[0.5, 0.0, 0.0, 0.0, 2.0]` になり、`non_finite_samples` は 6 (左右の分)。 2.0 は切り詰めない |
| `too_many_resampled_tracks_are_refused` | リサンプルする 257 本は `TooManyTracks`。 リサンプルしない 257 本は作れる。 メモリを使いすぎないよう、257 本の判定はリサンプラーを作る前に行う |
| `a_track_that_ends_before_the_song_is_silent` | 100 フレームのトラックを補正 −200 で、ほかのトラックと一緒に混ぜても、ほかのトラックだけの出力とビット単位で同じ。 同じレートと違うレートの両方で確かめる |

- [ ] **Step 2: 実行して、失敗することを確かめる** — `cargo test -p vox-engine export`
- [ ] **Step 3: 実装する** — `TrackPlayback::end_frame` は `track_end_frame` を呼ぶ形にする
- [ ] **Step 4: 実行して通ることを確かめる** — `cargo test -p vox-engine`、`cargo clippy -p vox-engine --all-targets -- -D warnings`
- [ ] **Step 5: コミット** — `feat: 書き出し用のミックスの口を作る (#274)`

---

### Task 3: 計画の要素とキーを作る処理と、音が出るトラックの判定を共有できる形にする

動きは変えない。 #244 の変更を取り込んだ後のコードを正とし、時間マップを引く所は #244 の形のまま残す。

**Files:**
- Create: `crates/vox-core/src/track_plan.rs`、`crates/vox-core/src/audible.rs`
- Modify: `crates/vox-core/src/segment_planner.rs`、`playback.rs` (`rebuild`)、`render_jobs.rs`、`source_adapter.rs`、`lib.rs`

**Interfaces:**
- Produces:
  ```rust
  // track_plan.rs
  pub(crate) struct TrackPlanInput<'a> {
      pub source: SourceHash,
      pub analysis: &'a VocalAnalysis,
      pub source_frames: FrameCount,
      pub sample_rate: u32,
      pub frames: Option<&'a AnalysisFrames>,
      pub marks_hash: Option<PitchMarksHash>,
      pub time_map: &'a Arc<TimeMap>,
      pub renderers: &'a Renderers,
      /// 前の計画。 同じ入力の要素のキーを使い回す。 なければ空。
      pub previous: &'a [PlanElement],
  }
  /// 今の `SegmentPlanner::plan_elements` と同じ計画。
  pub(crate) fn plan_track_elements(input: &TrackPlanInput<'_>) -> Vec<PlanElement>;
  /// レンダリングの計画に使う解析結果 (歌ってみたボーカルだけが持つ)。
  pub(crate) fn planned_analysis(track: &Track) -> Option<&VocalAnalysis>;

  // audible.rs
  /// 音が出るトラックか (ソロが 1 つでもあれば、ソロでミュートでないトラック。 なければ、ミュートでないトラック) を返す関数。
  pub(crate) fn audible_in(tracks: &[Track]) -> impl Fn(&Track) -> bool + use<>;

  // render_jobs.rs: `run` を pub(crate) にして `run_render` と名付ける
  pub(crate) fn run_render(renderers: &Renderers, request: RenderRequest) -> RenderDone;

  // segment_planner.rs
  pub(crate) fn push_merging_sources(elements: &mut Vec<PlaybackSegment>, next: PlaybackSegment);
  pub(crate) fn source_segment(span: OutputSpan, source_start: SourceFrame, samples: Arc<dyn SegmentSamples>) -> PlaybackSegment;
  ```
- `has_timing_edit` は、vox-model の `manual_equals_src` (非公開) と同じ条件で、両方のコメントが互いを指している。 移した先に合わせて、vox-model の側のコメントも直す (コードは変えない)
- テスト用の `reuse_keys` と `RENDER_KEY_BUILDS` は、今のテストが変わらずに通る形で残す (使い回しを切るときは空の `previous` を渡す)

- [ ] **Step 1: `audible.rs` のテスト `audible_follows_mute_and_solo` を書く** (M3 の判定)

(ミュート, ソロ) の並びと、音が出るか:

| トラック | 期待値 |
| --- | --- |
| `(偽, 偽), (真, 偽)` | `真, 偽` |
| `(偽, 偽), (偽, 真)` | `偽, 真` |
| `(偽, 偽), (真, 真)` | `偽, 偽` |
| `(偽, 真), (真, 真), (偽, 真)` | `真, 偽, 真` |

- [ ] **Step 2: 失敗を確かめ、`audible_in` を作って `rebuild` で使う**
- [ ] **Step 3: `track_plan.rs` に移し、`SegmentPlanner` から呼ぶ**
- [ ] **Step 4: 期待値を 1 つも変えずに全テストが通ることを確かめる** — `cargo test -p vox-core`、clippy
- [ ] **Step 5: コミット** — `refactor: 再生の計画と音が出るトラックの判定を共有できる形にする (#274)`

---

### Task 4: 書き出しの内容を写し取り、足りない音を作る

**Files:**
- Create: `crates/vox-core/src/export_audio.rs`、`crates/vox-core/src/export_audio_tests.rs`
- Modify: `crates/vox-core/src/session.rs` (`export_content`)、`playback.rs`・`segment_planner.rs` (すでにある結果とレンダラーを読む口)、`crates/vox-render/src/cache.rs` (結果の一覧)、`source_adapter.rs`、`lib.rs`

**Interfaces:**
- Consumes: Task 3 の `plan_track_elements`・`planned_analysis`・`audible_in`・`run_render`・`push_merging_sources`・`source_segment`、`vox_analysis::estimate_pitch_marks`、`AnalysisProgress`
- Produces (`vox_core` から公開する。 #276 が使う):
  ```rust
  /// 書き出す内容。 写し取った後の編集・解析の反映・トラックの削除・プロジェクトの差し替えで変わらない。
  pub struct ExportContent { .. }              // Send
  /// 音が出るトラックのうち、参照切れのもの (並びの順)。
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct MissingExportSources(pub Vec<TrackId>);

  impl Session {
      /// 最後に確定した版から写し取る。 状態は変えない。 UI スレッドで呼び、レンダリングはしない。
      pub fn export_content(&self) -> Result<ExportContent, MissingExportSources>;
  }
  impl ExportContent {
      /// 音が出るトラックの数。
      pub fn audible_tracks(&self) -> usize;
      /// 足りない音を作る。 UI スレッドとプールのスレッドの外で呼ぶ。 音がそろうか、失敗・中止まで戻らない。
      pub fn render(self, progress: &dyn AnalysisProgress) -> Result<ExportAudio, ExportAudioError>;
  }
  #[derive(Debug, Clone, PartialEq)]
  pub enum ExportAudioError {
      /// 編集があるのに、解析のフレームの値がない。
      MissingAnalysis { track: TrackId, name: String, at: Seconds },
      /// 音を作れなかった。
      RenderFailed { track: TrackId, name: String, at: Seconds },
      Cancelled,
  }
  /// 書き出し専用の列。 音がすべてそろっている。
  pub struct ExportAudio { .. }                // Clone は安い (`Arc`)
  ```

規則:

- `export_content` は `Session::document()` の版を使い、ドラッグの途中の仮の版は使わない。 音が出るトラックごとに、音源の PCM、解析結果、解析のフレームの値、ピッチマーク、名前、`TrackMix` (`audible` は真、パンはトラックの値) を持つ。 音が出ないトラックは、曲の終わりのための (フレーム数, 開始位置補正, レート) だけを持つ (参照切れなら、再生と同じく数えない)
- すでにあるレンダリングの結果 (使用中、受けたばかり、LRU) は、音が出るトラックの音源のものを `Arc` で写し取る。 LRU の「最近使った」の順は変えない。 計画で使わなかった分は、計画の後に手放す
- レンダラーは、再生が今使っているもの (`Renderers`) を写し取る
- 計画は `plan_track_elements`。 時間マップは、再生とは別に求める (`TimeMapParams::default()`)。 計画はジョブの側 (`render` の中) で行う
- ピッチマークがないトラックは、まずピッチマークなしで計画し、`Fallback` がなければそのまま使う。 あれば、解析のフレームの値がないなら `MissingAnalysis`、あるなら `estimate_pitch_marks` をプールの中で求めて計画し直す。 同じ (音源, 解析) の組は 1 回だけ求める。 ピッチマークの計算が panic したら `RenderFailed`
- 足りない要素は、同じキーを 1 回だけ作る。 同時に出すのは `max(1, スレッド数 ÷ 2)` まで。 プールを作れなければ `RenderFailed`
- 失敗の `at` は、曲の頭からの時刻 `max(0, 要素の出力の始まり + 開始位置補正) ÷ 音源のレート`。 `MissingAnalysis` は最初の `Fallback` の始まり (時間の編集があると 0)。 いくつもあるときは、トラックの並び、次に位置の順で最初に見つかったもの。 レンダリングの失敗は、見つけた時点で残りを出さずに返す。 失敗の理由の文字列は `tracing::warn!` に残し、トラックの名前はログに書かない
- 中止は、計画の間、ジョブを出す前、結果を待つ間 (50 ms 以内の間隔) に確かめる。 動いているレンダリングは待たない。 後から届く結果は捨てる
- 進み具合は、上の表の数え方で `progress.report` に伝える。 最後は 1.0

- [ ] **Step 1: 失敗するテストを書く** (`export_audio_tests.rs`。 `render_playback_tests::Rig` と `timed_playback_tests` の `moved`・`marked`・`show_and_wait` を使う。 列の音は `timed_playback_tests::column_audio` で並べる)

| テスト | 確かめること |
| --- | --- |
| `the_export_plan_has_the_keys_of_the_playback` | 音符 1 を +100 セント、B を 1200 フレーム動かした版で、書き出しの計画のキーの並びが `planned_element_keys` と同じ |
| `m8_the_audio_is_the_same_with_and_without_finished_renders` (M8) | 同じ版で、すべてのジョブが終わった後の書き出しと、門で止めたレンダラーで 1 つも終わっていないときの書き出しの列の音が、ビット単位で同じで、`expected_timed` とも同じ。 前者はレンダラーを 1 回も呼ばない |
| `m8_missing_pitch_marks_are_estimated` (M8) | ピッチマークを入れない版でも作れる。 その列の音は、同じ音源・解析のピッチマークを `estimate_pitch_marks` で求めて入れたセッションの書き出しと、ビット単位で同じ。 `Session` のピッチマークは増えない |
| `m8_evicted_results_do_not_change_the_audio` (M8) | 内容を写し取った後に `set_render_cache_capacity(0)` を呼んでも、列の音が同じ |
| `m9_an_edit_without_analysis_frames_fails` (M9) | 保持の場所にない `AnalysisHash` を持つ版で、音符 3 を +100 セントなら `MissingAnalysis` で、`at` は計画の `Fallback` の始まりの literal。 時間の編集なら `at` は 0。 補正 +48000 なら、どちらも 1 秒増える |
| `m9_no_edit_without_analysis_frames_succeeds` (M9) | 編集がなければ、音源のままの列になる |
| `m9_a_failed_render_reports_the_track_and_position` (M9) | panic するレンダラーで `RenderFailed`。 音符 3 を +100 セントなら `at` は `18240 ÷ 48000` = 0.38 秒。 名前も合う |
| `tracks_of_one_source_share_equal_elements_only` | 同じ音源の 2 トラックが同じ編集なら、レンダラーを呼ぶ回数は 1 トラックの分。 編集が違えば両方の分で、それぞれ `expected_timed` と同じ |
| `m12_cancel_returns_while_a_render_is_running` (M12) | 門で止めたレンダラーが動いている間に中止を求めると、門を開けずに 1 秒以内に `Cancelled` |
| `m12_progress_never_goes_back` (M12) | `report` の値が減らず、0.0 以上 1.0 以下で、最後が 1.0。 ピッチマークを求めるときと、そうでないときの両方 |
| `missing_sources_are_returned` | 音が出るトラックが参照切れなら `MissingExportSources` に並びの順で入る。 ミュートの参照切れは妨げない |
| `the_export_uses_at_most_half_of_the_pool` | 2 スレッドのプールで、門で止めた書き出しのレンダリングが動いている間も、再生のジョブが 1 つ終わる |

- [ ] **Step 2: 実行して、失敗することを確かめる** — `cargo test -p vox-core export_audio`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`、`cargo test -p vox-render`、clippy
- [ ] **Step 5: コミット** — `feat: 書き出し専用の列を作る (#274)`

---

### Task 5: 範囲を決めて混ぜる

**Files:**
- Modify: `crates/vox-core/src/export_audio.rs`、`lib.rs`
- Create: `crates/vox-core/src/export_mix_tests.rs`

**Interfaces:**
- Consumes: Task 2 の `ExportMixer`・`ExportBlock`・`ExportMixError`・`track_end_frame`、Task 4 の `ExportContent`・`ExportAudio`、`playback::seconds_to_frames`
- Produces (`vox_core` から公開する):
  ```rust
  impl ExportContent {
      /// 書き出しのレート `rate` での曲の終わり (音が出ないトラックも含む)。
      pub fn song_end(&self, rate: u32) -> u64;
      /// 書き出すフレームの範囲。 `None` は曲全体。 秒は始まりと終わりを別々に四捨五入し、曲の終わりで切る。 空なら `None`。
      pub fn frame_range(&self, range: Option<(Seconds, Seconds)>, rate: u32) -> Option<Range<u64>>;
  }
  impl ExportAudio {
      /// `frames` を混ぜる。 何回でも作れて、同じ音になる。
      pub fn mix(&self, rate: u32, frames: Range<u64>) -> Result<ExportMix, ExportMixError>;
  }
  /// `ExportMixer` を包み、有限でない値を 0 にしたことを、最初の 1 回だけログに残す。
  pub struct ExportMix { .. }  // next_block と progress は ExportMixer と同じ形
  ```
  `ExportBlock`・`ExportMixError` は `vox_core` からも公開する。

- [ ] **Step 1: 失敗するテストを書く** (`export_mix_tests.rs`。 再生の出力は `Loaded::play_from_the_start`)

| テスト | 確かめること |
| --- | --- |
| `m2_the_export_matches_the_playback` (M2) | 音符 1 を +100 セント、音符 5 の終わりを 1200 フレーム短く、B を 1200 フレーム後ろへ動かし、音量 −3 dB、パン 0.5、フェードイン 2000・フェードアウト 3000 フレーム、補正 +700 と −700 で、すべてのジョブが終わった再生の先頭からの出力と、48000 での書き出しが `to_bits()` で同じ。 補正・音量・パン・フェードのない版でも同じ |
| `m2_a_stereo_edited_track_matches_the_playback` (M2) | 左右の違うステレオの音源で、音高と開始位置を編集して同じ |
| `m2_silent_tracks_only_change_the_sign_of_zero` (M2) | ミュートのトラックを加えた版で、両方が 0.0 か `to_bits()` が同じ |
| `m3_only_audible_tracks_are_mixed` (M3) | 定数 0.25・0.5・0.125 の 3 トラックで、ソロなし (2 本目をミュート) は 0.375、3 本目だけソロは 0.125、2 本目がソロでミュートなら 0.0 |
| `m3_track_settings_are_applied` (M3) | 定数 0.5 のモノラルのトラック (100 フレーム)。 パン +0.5 で左 0.25・右 0.5。 フェードイン 4 で始めの 5 フレームが再生と同じ。 補正 +10 で始めの 10 フレームが 0、補正 −10 で長さが 90 |
| `m4_comparing_does_not_change_the_export` (M4) | 編集とパン 0.5 のある版で、補正前を聴く・左右で比較の 2 つの設定にしても、書き出しが比較なしのときとビット単位で同じ |
| `m6_seconds_are_rounded_separately_and_cut_at_the_end` (M6) | 長さ 48000 の曲を 48000 で。 `0.00390625` 秒 (187.5 フレーム) は 188。 `(0.00390625, 0.01171875)` (187.5 と 562.5) は `188..563`。 終わり 1.0 と 2.0 はどちらも 48000。 `(0.5, 0.5)` と `(1.0, 2.0)` は `None`。 1 フレームの長さは `Some` |
| `m6_the_song_end_counts_silent_tracks` (M6) | ミュートの長いトラックがあれば、曲の終わりはその終わり。 書き出しの長さもそこまでで、後ろは 0.0。 すべてが曲の頭より前で終わるなら、曲全体は `None` |
| `m7_unedited_parts_are_the_source` (M7) | 音符 3 を +100 セントにした版で、レンダリングの範囲 `[18240, 29760)` の外 (18239 と 29760 を含む) が、左右とも音源とビット単位で同じ。 B を 1200 フレーム動かした版では、A と C の部分 (動かした所と吸収する間の外) が同じ。 編集なしと、中心音高・揺れ・ドリフトの `manual` が解析値と同じ版 (補正率 0%) では、全体が同じ |
| `m12_mixing_can_stop_between_blocks` (M12) | 1 区切り目の後にやめても panic せず、`progress` は `(4096, 48000)` |
| `the_content_is_unchanged_by_later_edits` | 写し取った後に、音高の編集・トラックの削除・新規プロジェクトへの差し替えをしても、書き出しが変わらない |
| `non_finite_samples_are_logged_once` (M10) | NaN を返すレンダラーで、その所が 0.0 になり、ログが 1 件 |

- [ ] **Step 2: 実行して、失敗することを確かめる** — `cargo test -p vox-core export_mix`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`、clippy
- [ ] **Step 5: コミット** — `feat: 書き出しの範囲を決めて混ぜる (#274)`

---

### Task 6: 文書 (M11)

**Files:**
- Modify: `docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: `docs/tech-spec.md` を直す**
  - `## クレート構成` の表: vox-engine の責務に「書き出し用のミックス (`ExportMixer`)」、vox-core の責務に「書き出し専用の列 (`ExportContent`・`ExportAudio`)」を加える。 vox-render の行の「書き出し」を除く (vox-render には書き出しのコードがない)
  - `## レンダリングとキャッシュ` の 9: ミックスまでの音を作る口が f144 で作られたこと、再生と同じ `Mixer::mix`・`ResamplerBank`・計画の関数を使うこと、待ちの間の置き場と元の音で代えないこと (作れなければ失敗にする)、リサンプルするトラックがあるときは曲の頭から作って範囲の前を捨てること、範囲の丸め方と曲の終わりを書く。 「まだない」は、ジョブ (f146) と画面 (f149) だけにする
- [ ] **Step 2: `docs/glossary.md` に加える** — `## 再生・書き出し` の表に「音が出るトラック」(`audible_in`) と「書き出し専用の列」(`ExportAudio`)。 「ヌルテスト」の行の、書き出しについての記述が実装と違えば直す
- [ ] **Step 3: 確かめる** — 書いた型・関数の名前を `grep` でコードと突き合わせる。 `grep -n "f144" docs/tech-spec.md` の行に「まだない」が残っていない
- [ ] **Step 4: コミット** — `docs: 書き出しの音の作り方を tech-spec と用語集に書く (#274)`
