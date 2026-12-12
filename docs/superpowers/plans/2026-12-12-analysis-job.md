# f032 解析のジョブ・自動の解析・解析し直す・ガイドの ①-1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** vox-core にワーカープールと解析のジョブ (`JobKind::Analyze`) を作り、読み込み・開く・再リンクの後の自動の解析、「補正」>「解析し直す」>「音符」、ガイドの ①-1 を動かす (Issue #75)。

**Architecture:** 解析のジョブは f016 の `JobDefinition` で 1 ジョブ 1 スレッドで動き、本体の中で `analyze_vocal` を vox-core が持つ rayon の `ThreadPool::install` の中で呼ぶ。 結果は UI スレッドで解析のフレームの値を保持の場所に入れたあと、新しい `Command::ApplyAnalysis` として適用する (トランザクションの最中は既存の `pending_commands` に積まれ commit の後に適用される)。 音符への変換と「解析し直す」の合わせ方は、`apply_to` が適用する時点の版に対して行う純粋な関数に置く。

**Tech Stack:** Rust、rayon 1.12.0 (ADR 0030)、vox-analysis (`analyze_vocal`・`Pyin`)、egui 0.38 / egui_kittest。

**Spec:** [docs/superpowers/specs/2026-12-12-f032-analysis-job.md](../specs/2026-12-12-f032-analysis-job.md) (design doc: [2026-12-12-phase2-analysis-display-design.md](../specs/2026-12-12-phase2-analysis-display-design.md))

## Global Constraints

- 失敗の文 (literal): `「<トラックの名前>」の音符の解析に失敗しました。「補正」→「解析し直す」→「音符」でやり直してください。`
- ジョブの行の文 (literal): `解析しています: <トラックの名前> <進捗>%`。 名前はジョブを始めた時点のトラックの名前
- ガイドの ①-1 の文言 (literal): `読み込む…`、`音符に分けています…`、`＋ 追加`、`音符に分けました（N 個）` (全角の括弧)、`まだ音符に分けていません`
- 「解析し直す」のサブメニューの子: `音符`、`テンポとキー`、`歌い出しの位置`、`お手本の歌声` (この順。 `音符` だけが条件つきで有効)
- 推定器は `Pyin`。 ステレオは 2 チャンネルの平均 `(l + r) * 0.5`、モノラルはそのまま。 サンプルレートは変えない
- 進捗は 1 段階 (重み 1.0)。 進捗の整数は `default_percent` (終わったときだけ 100)
- 解析の結果は再生用スナップショットとレンダラーの入力に使わない (ヌルテストが通る)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- 既存のテストの期待値 (literal) は、f022 の P8 (app_tests/guide.rs) と f023 の M2 の「補正」・M7 (app_tests/menu.rs) を除き変えない
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること (feature doc の節への回答)

| 項目 | 決定 |
| --- | --- |
| ワーカープールのスレッドの数・名前・作る時点 | 数は `max(1, available_parallelism − 1)` (`available_parallelism` が失敗したら 1)。 名前は `analysis-pool-{index}`。 最初の解析のジョブを始めるときに `Session` が作り (`Option<Arc<rayon::ThreadPool>>`)、以後はセッションの中で共有する。 `build()` が失敗したらプールを持たないままジョブを始め、本体が失敗 (`AnalyzeOutput::Failed`) を返す (失敗の文が出る) |
| 解析のジョブの定義の形、`AnalysisProgress` と `JobContext` のつなぎ方、ワーカースレッドの名前の接頭辞 | `analyze_job.rs` の `AnalyzeJob` (`JobDefinition`)。 本体は `pool.install(|| analyze_vocal(..., &JobProgress { ctx }))`。 `JobProgress::report(f)` は `ctx.report(0, f)`、`is_cancelled` は `ctx.is_cancelled()`。 接頭辞は `analysis-job`。 ログの種類の名前は `analyze`、ログの `path` はソースのパス |
| 解析の結果をドキュメントに入れるコマンドの形 | `Command::ApplyAnalysis { track, source, frames, notes }` を加える (`setting_target()` は `None`)。 判断記録: docs/thoughts/2026-12-12-f032-apply-analysis-command.md |
| `SessionConfig` の自動の解析の設定の名前と切り替え方 | `auto_analyze: bool` (既定 `true`)。 推定器の差し込み口 `analysis_estimator: Option<Arc<dyn F0Estimator + Send + Sync>>` (既定 `None` = `Pyin`)。 既存のテストのヘルパーは `auto_analyze: false`、新しい J のテストだけ `true` |
| ガイドの ①-1 のボタンと文の配置と大きさ | 手順 1 の行 (28 px) の下に、高さ 28 px の結果の行を 1 つ置く。 結果の行は題と同じ左端 (`title_left`) から、文 (通常の文字色のラベル) → 間 8 px → ボタン (既定の大きさの `egui::Button`) を左から並べる。 `読み込む…` だけのときはボタンだけを置く。 済みの印は番号の丸と同じ中心・半径 9 px の塗りの丸 (緑 `theme::DONE_GREEN` を新設、モックアップの `.ck` と同じ `#5FD38D`) に白の 2 本線のチェック |
| `### 以前の feature からの意図した変更` の 3 行目のテストの一覧 | 下の「自動の解析を止めて動かす既存のテスト」 |
| 各検証項目の手段・期待値・置き場所 | 下の「検証項目の対応」 |

### 自動の解析を止めて動かす既存のテスト

`SessionConfig` を作る次のヘルパー・箇所で `auto_analyze: false` にする。 これらを通るすべてのテストが対象で、期待値は変えない。

- vox-core: `test_support::config` を使うすべてのテスト。 歌ってみたボーカルを読み込む・開くものを含むモジュールは `session_tests`・`playback_tests`・`project_tests`・`history_tests`・`logging_events_tests`・`null_tests`・`audio_settings_tests`・`settings_store_tests`・`autosave_tests`・`recovery_tests`・`relink_tests`
- vox-app: `app.rs` の `g1_app_renders_three_frames`、`app_tests.rs:390` のヘルパー、`app_tests/autosave.rs:271`・`:871`、`app_tests/project.rs:301`、`edit_tool.rs:314`、`vocal_editor.rs:910` を通るテスト (`app_tests` の全モジュール、`edit_tool`・`vocal_editor` のテスト)

### 検証項目の対応

すべて `cargo test --workspace` で確かめる。

| ID | 置き場所 | Task |
| --- | --- | --- |
| J1 | vox-core `analysis_job_tests.rs` | 3 |
| J2・J3・J4・J6・J9・J13 | vox-core `analysis_job_tests.rs` | 2 |
| J5 | vox-core `analysis_job_tests.rs` (PCM を読めない、panic)、vox-app `app_tests/analysis.rs` (panic → 「エラー」ウィンドウ) | 2・4 |
| J7・J8・J17・J18 | vox-core `analysis_job_tests.rs` | 3 |
| J10 | vox-app `app_tests/menu.rs` | 4 |
| J11・J14 (変換と合わせ方) | vox-core `analysis_result.rs` の `#[cfg(test)]` | 1 |
| J14 (ハッシュとセッション) | vox-core `analysis_job_tests.rs` | 2 |
| J12 | vox-app `app_tests/guide.rs` | 5 |
| J15 | vox-core `null_tests.rs` | 3 |
| J16 | 既存のテストすべて (手順 4 の `cargo test --workspace`) | 6 |

## Review Focus

1. 置き換えでキャンセルしたジョブが「動いている」と数えられる: キャンセルの旗が立ったエントリは `poll` まで一覧に残るので、同じ `TrackId` のトラックを持つプロジェクトを開いても新しいジョブが始まらない恐れ → Task 2 の `analysis_running` はキャンセル済みを数えない、Task 3 の J17 で確かめる
2. 解析の途中で Undo してトラックの解析結果が変わった後の完了: 合わせ方を始めた時点の版で計算すると手で直したフレーズを消す → `apply_to` が適用する時点の版で合わせる (Task 1 のテスト `apply_analysis_merges_against_the_current_version`)
3. 末尾まで有声で PCM のフレーム数がホップの倍数でない音源・全サンプル 0 の音源の保存と開き直し → J18 (Task 3)
4. 開始位置補正が 0 でないトラックの音符の出力時刻 → J14 (offset 0 と 4800)
5. 解析の途中でトラックの音量を変える・トラックを消す → J4・J6 (Task 2)

---

### Task 1: 音符への変換と「解析し直す」の合わせ方、`Command::ApplyAnalysis`

**Files:**
- Modify: `crates/vox-core/Cargo.toml` (`vox-analysis = { path = "../vox-analysis" }` を `[dependencies]` に)
- Create: `crates/vox-core/src/analysis_result.rs`
- Modify: `crates/vox-core/src/lib.rs` (mod 登録、`pub use vox_analysis::{AnalysisProgress, AnalyzedNote, F0Estimator, F0Frame, F0Track, Pyin};`)
- Modify: `crates/vox-core/src/command.rs`

**Interfaces:**
- Produces:
  - `pub(crate) fn notes_from_output(notes: &[AnalyzedNote], first_id: NoteId, timebase: TrackTimebase) -> Vec<Note>`
  - `pub(crate) fn merge_analysis(current: Option<&VocalAnalysis>, new_notes: &[AnalyzedNote], frames: AnalysisHash, timebase: TrackTimebase) -> VocalAnalysis`
  - `Command::ApplyAnalysis { track: TrackId, source: SourceHash, frames: AnalysisHash, notes: Vec<AnalyzedNote> }`

- [ ] **Step 1: 失敗するテストを書く** (`analysis_result.rs` の `#[cfg(test)] mod tests`。 サンプルレート 48000。 ヘルパー `analyzed(start, end, center) -> AnalyzedNote` (confidence 0.75、タグ `{Vibrato}`) と、手で直した値を持つ音符を作るヘルパーを置く)

  - `j14_notes_take_base_values_from_the_output_with_offset_zero`: `notes_from_output(&[analyzed(48000, 96000, Cents(6000.0))], NoteId(1), TrackTimebase::new(48000, FrameOffset(0)))` → 1 個。 `id == NoteId(1)`、`src == SourceRange { start: SourceFrame(48000), end: SourceFrame(96000) }`、`timing.base == OutputSpan { start: TrackFrame(48000), len: FrameCount(48000) }`、`timing.manual == None`、`center == Layered { base: Cents(6000.0), manual: None }`、`modulation_scale.base == 1.0`、`drift_scale.base == 1.0`、`gain_db.base == 0.0`、各 `manual == None`、`confidence == 0.75`、`tags == {Vibrato}`、`muted == false`
  - `j14_notes_shift_by_a_nonzero_offset`: 同じ入力を `FrameOffset(4800)` で → `timing.base.start == TrackFrame(52800)`、`len == FrameCount(48000)`。 `FrameOffset(-4800)` で `TrackFrame(43200)`
  - `merge_without_current_numbers_from_one`: `merge_analysis(None, [a(0..4800), b(9600..14400)], h, tb)` → `next_note_id == NoteId(3)`、ids `[1, 2]`、`frames == h`、フレーズ 2 つ (間 4800 = 100 ms ちょうどで分かれる) ← 境界: 間 4799 なら 1 つのフレーズ (`merge_groups_notes_4799_frames_apart`)
  - `merge_with_zero_new_notes_is_an_empty_analysis`: `merge_analysis(None, [], h, tb)` → `phrases.is_empty()`、`next_note_id == NoteId(1)`
  - `j11_merge_without_manual_edits_replaces_everything`: 今の解析結果 (ids 1..=3、手で直した値なし、`next_note_id == NoteId(4)`) に新しい音符 2 個 → フレーズの音符の ids が `[4, 5]`、`next_note_id == NoteId(6)`
  - `j11_merge_keeps_a_phrase_with_a_manual_edit_by_arc`: 今の解析結果のフレーズ K (src 96000..97000、音符 id 3、`center.manual = Some(Cents(6100.0))`) と、手で直していないフレーズ P (src 10000..20000、id 1・2)、`next_note_id == NoteId(4)`。 新しい音符: n0 `94000..96000` (K の始まりにちょうど接する → 残る)、n1 `96999..98000` (K の終わりの 1 フレーム手前から → 捨てる)、n2 `97000..97400` (K の終わりにちょうど接する → 残る)、n3 `10000..20000`。 期待: `Arc::ptr_eq` で K が同じ `Arc`、K の音符が変わらない、残った新しい音符の ids が時刻順に `[4, 5, 6]` (n3 → 4、n0 → 5、n2 → 6)、`next_note_id == NoteId(7)`、フレーズの順は `[{n3}, {n0}, K, {n2}]`、平らにした音符の `src.start` が昇順
  - `j11_short_kept_phrase_splits_neighbours_closer_than_100ms`: K (src 96000..97000、手で直した値あり)、新しい音符 m1 `93000..95500`、m2 `97500..100000` (m1 と m2 の間は 2000 フレームで、K がなければ同じフレーズになる)。 期待: フレーズは `[{m1}, K, {m2}]` の 3 つで、m1 と m2 は別のフレーズ
  - `apply_analysis_rejects_a_missing_track_or_a_different_source`: `Command::ApplyAnalysis` の `apply_to` が、ドキュメントにないトラックと、`source` が違うトラックで `None`
  - `apply_analysis_merges_against_the_current_version`: 手で直した音符を含む解析結果を持つ版に `apply_to` すると、そのフレーズの `Arc` が残る (同じコマンドを手で直していない版に `apply_to` すると残らない)

- [ ] **Step 2: テストを実行して失敗を確かめる**

  Run: `cargo test -p vox-core analysis_result`
  Expected: コンパイルエラー (`notes_from_output` などがない)

- [ ] **Step 3: 実装する**

  - `notes_from_output`: ids は `first_id` から 1 ずつ。 `timing.base.start` は `timebase.track_frame(src.start)` (`None` は起きない範囲だが、`expect` ではなく `TrackFrame(i64::MAX)` に飽和させる)、`len` は `FrameCount(src.end.0 - src.start.0)`
  - `merge_analysis`: 残すフレーズ = `current` のうち `notes().iter().any(Note::has_manual_edit)` のもの。 各残すフレーズの範囲は最初の音符の `src.start` から最後の音符の `src.end` (半開区間)。 新しい音符は `start < kept.end && end > kept.start` のとき捨てる。 残りを `current.next_note_id` (なければ 1) から時刻順に番号を振り、残すフレーズの境界で区間に分けて区間ごとに `group_phrases(notes, timebase.sample_rate())`。 残すフレーズと新しいフレーズを最初の音符の `src.start` の順に並べる。 `next_note_id` は `max(current.next_note_id, 最後に振った id + 1)`
  - `Command::ApplyAnalysis` の `apply_to`: トラックが `track` で `source` が一致しなければ `None`。 `registry` からソースのサンプルレートを、トラックの `offset` から `TrackTimebase` を作り、`merge_analysis(track.analysis.as_ref(), ...)` の結果で `Document::with_track_analysis`。 `setting_target()` は `None`

- [ ] **Step 4: テストを実行して成功を確かめる**

  Run: `cargo test -p vox-core analysis_result` と `cargo test -p vox-core command`
  Expected: PASS

- [ ] **Step 5: Commit** — `feat: 解析の結果を音符に変えて今の解析結果と合わせるコマンドを加える`

### Task 2: ワーカープールと解析のジョブ、セッションの API

**Files:**
- Modify: `crates/vox-core/Cargo.toml` (`rayon = "1.12.0"`)
- Create: `crates/vox-core/src/analyze_job.rs`、`crates/vox-core/src/analysis_job_tests.rs`
- Modify: `crates/vox-core/src/job.rs` (`JobKind::Analyze`、`kind_name` の `analyze`、キャンセル済みを数えない問い合わせ)、`crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`、`crates/vox-core/src/test_support.rs`、vox-app の `SessionConfig` を作る 6 か所 (「自動の解析を止めて動かす既存のテスト」)、`crates/vox-app/src/status.rs` (`JobKind::Analyze => "解析しています"`。 網羅の match を通すため。 テストは Task 4)
- Create (テスト用の推定器): `crates/vox-core/src/test_estimator.rs` (`#[cfg(any(test, feature = "test-hooks"))]`、`pub mod`)

**Interfaces:**
- Consumes: Task 1 の `Command::ApplyAnalysis`
- Produces:
  - `JobKind::Analyze` (`JobStatus::file_name` はトラックの名前)
  - `SessionConfig { auto_analyze: bool, analysis_estimator: Option<Arc<dyn F0Estimator + Send + Sync>>, .. }`
  - `SessionEvent::AnalysisFailed { track_name: String }`
  - `Session::start_analysis(&mut self, track: TrackId) -> Option<JobId>`: 最後に commit した版にトラックがない、`CoverVocal` でない、ソースが参照切れ (`registry.pcm` が `None`)、そのトラックの解析が動いているときは始めず `None`
  - `Session::analysis_running(&self, track: TrackId) -> bool` (キャンセルを要求したジョブは数えない)
  - `Session::can_start_analysis(&self, track: TrackId) -> bool` (`start_analysis` が始める条件と同じ)
  - PCM を読めない場合のテストは、crate 内で `AnalyzeJob::new` に `pcm: None` を渡して `Session::start_job` で始める
  - `vox_core::test_estimator::GatedEstimator` (`new(inner: Pyin)`、`release()`、`set_panic(bool)`、`thread_names() -> Vec<String>`、`reports() -> Vec<f64>`、`started() -> bool`): `estimate` の中で報告を記録し、`release` されるまで `is_cancelled` を見ながら待ち、`set_panic(true)` なら panic する。 待ちを抜けたら `inner` で推定する

- [ ] **Step 1: 失敗するテストを書く** (`analysis_job_tests.rs`。 `auto_analyze: false` のヘルパー config で、1 秒・48000 Hz の歌声の合成信号 (vox-testkit の信号) の WAV を `CoverVocal` で読み込み、`GatedEstimator` を差して `start_analysis` で始める)

  - `j2_row_text_progress_never_decreases_and_stays_below_100_until_done`: 止めている間の `jobs()` の行が `kind == JobKind::Analyze`、`file_name == "vocal"` (ファイル名 `vocal.wav`)、`percent <= 99`。 `release` の後、完了まで `poll` ごとに読んだ `percent` の列が減らない。 完了した `poll` の後は行がない
  - `j3_cancel_leaves_the_document_and_history_unchanged`: 止めている間に `cancel_job` → 完了まで `poll` しても `history_len` と `committed_document()` が同じで、`AnalysisFailed` が出ない
  - `j4_volume_change_play_load_and_save_continue_during_analysis`: 止めている間に `apply(SetVolume { db: -6.0 })` で `history_len` が 1 増え、`play` で `playhead_frames` が 0 より大きくなり、別の WAV の `start_load` が完了して `TrackAdded`、`save_project` が `ProjectSaved`。 `release` 後、トラックの `volume_db == -6.0` のまま `analysis.is_some()`
  - `j5_unreadable_pcm_reports_the_failure_with_the_track_name`: `AnalyzeJob::new` に `pcm: None` を渡して始める → `SessionEvent::AnalysisFailed { track_name: "vocal".to_string() }`、ドキュメントが変わらない
  - `j5_a_panic_reports_the_failure_and_the_session_keeps_working`: `set_panic(true)` → 同じ出来事。 そのあと `apply(SetVolume)` が成功する
  - `j6_result_is_one_history_entry_and_undo_redo_toggle_it`: 完了で `history_len` が 1 増え、`is_dirty()`。 `undo` で `analysis.is_none()`、`redo` で `is_some()`
  - `j6_result_for_a_removed_track_is_dropped_silently`: 止めている間に `RemoveTrack` → 完了後 `history_len` が増えず、出来事なし。 読み込みを `undo` した場合も同じ
  - `j6_result_during_a_transaction_lands_after_commit_as_its_own_entry`: `begin_transaction` → `update_transaction(SetVolume)` の最中に完了 → `analysis.is_none()`。 `commit_transaction` の後 `history_len` が 2 増え、1 回の `undo` で解析結果がなく音量は変えた値、もう 1 回で音量が元に戻る
  - `j9_a_second_analysis_of_the_same_track_does_not_start_while_running`: 止めている間 `start_analysis` が `None`、`can_start_analysis` が `false`。 `cancel_job` の後は (結果を受け取る前でも) `analysis_running == false` で `start_analysis` が `Some`
  - `j13_frames_run_on_pool_threads_and_loads_do_not_wait`: `thread_names()` がすべて `analysis-pool-` で始まる。 止めている間に `start_load` した読み込みが完了する (解析は止まったまま)
  - `j14_hash_matches_blake3_of_the_encoded_frames_and_frames_are_retrievable`: 完了後のトラックの `analysis.frames` が `blake3::hash(&encode_analysis_frames(&frames))` の 32 バイトに等しく、`analysis_frames(&hash)` が `Some`

- [ ] **Step 2: テストを実行して失敗を確かめる** — Run: `cargo test -p vox-core analysis_job` / Expected: コンパイルエラー

- [ ] **Step 3: 実装する**

  - `AnalyzeJob { track: TrackId, source: SourceHash, track_name: String, source_path: PathBuf, sample_rate: u32, channels: u16, pcm: Option<Arc<PcmMap>>, pool: Option<Arc<ThreadPool>>, estimator: Option<Arc<dyn F0Estimator + Send + Sync>> }`。 出力 `AnalyzeOutput::{Analyzed(VocalAnalysisOutput), Failed, Cancelled}`。 `on_panic`・`on_spawn_failed` は `Failed`。 `stages()` は `vec![1.0]`
  - `run`: `pcm` か `pool` が `None` なら `Failed`。 モノラルの PCM を作り、`pool.install(|| analyze_vocal(&mono, sample_rate, estimator, &JobProgress { ctx }))`。 `None` は `Cancelled`。 完了で `ctx.finish()`
  - `apply` (UI スレッド): `Analyzed` は `session.complete_analysis(...)`: 最後に commit した版にトラック (同じ id・同じソース) がなければ捨てる。 あれば `insert_analysis_frames` してから `apply(Command::ApplyAnalysis { .. })` (トランザクションの最中は既存の保留に積まれる)。 `Failed` はトラックが今の版にあるときだけ `AnalysisFailed { track_name }` を積む
  - プール: `Session` に `pool: Option<Arc<ThreadPool>>` を持たせ、最初の `start_analysis` で `ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("analysis-pool-{i}")).build()`
  - `JobHost::any_active_of<D>(&self, matches)`: キャンセルの旗が立っていないエントリだけを見る。 `analysis_running` はこれを使う
  - `install` の `cancel_matching` に `JobKind::Analyze => true` を加える
  - `SessionConfig::default()` は `auto_analyze: true`、`analysis_estimator: None`

- [ ] **Step 4: テストを実行して成功を確かめる** — Run: `cargo test -p vox-core` と `cargo test -p vox-app` / Expected: すべて PASS (既存のテストは期待値を変えずに通る)

- [ ] **Step 5: Commit** — `feat: ワーカープールで歌ってみたボーカルを解析するジョブを加える`

### Task 3: 自動の解析とドキュメントの差し替え

**Files:**
- Modify: `crates/vox-core/src/session.rs`、`crates/vox-core/src/analysis_job_tests.rs`、`crates/vox-core/src/null_tests.rs`

**Interfaces:**
- Consumes: Task 2 の `start_analysis`・`analysis_running`
- Produces: `fn auto_analyze_tracks(&mut self, filter)` (session 内部)。 呼ぶ場所は次の 3 つ。 どれも `config.auto_analyze` が偽なら何もしない
  - `apply_now` で `Command::AddTrack { role: CoverVocal, .. }` を適用したとき (読み込みの完了と、commit の後の保留の適用の両方がここを通る) → 加えたトラック
  - `apply_pending_replacement` で `install` した後 → 解析結果のない `CoverVocal` のトラックごと
  - `source_relinked(hash)` (再リンクのジョブと「音声を読み込む」による再リンクの両方) → そのソースを参照する、解析結果のない `CoverVocal` のトラックごと
  - Undo/Redo (`move_in_history`) では呼ばない

- [ ] **Step 1: 失敗するテストを書く** (`auto_analyze: true` のヘルパー config)

  - `j1_each_cover_vocal_load_starts_its_own_analysis`: 歌ってみたボーカルを 2 つ読み込むと `Analyze` の行が 2 つになり、完了まで `poll` すると両方のトラックが `analysis.is_some()`
  - `j1_a_karaoke_load_starts_no_analysis`: カラオケ音源を読み込んでも `Analyze` の行がない
  - `j1_load_completed_during_a_transaction_starts_analysis_after_commit`: トランザクションの最中に完了した読み込みは commit まで解析を始めず、commit の後に始める
  - `j7_opening_a_v1_project_analyzes_and_a_v2_project_with_analysis_does_not`: 版 1 のプロジェクト (既存の版 1 の作り方) を開くと `Analyze` の行があり、完了で解析結果を持つ。 解析結果を持つ版 2 のプロジェクトでは行がない
  - `j7_a_missing_analysis_file_and_recovery_start_analysis`: f030 の A9 (a) の作り方で解析結果のファイルを消したプロジェクトを開くと始まる。 同じ状態の自動保存から `recover` しても始まる
  - `j8_a_missing_source_waits_for_relink`: ソースを消したプロジェクトを開いても行がなく、`start_relink` が完了すると始まる
  - `j9_the_auto_trigger_does_not_start_a_second_job`: 解析が止まっている間に同じソースの再リンク相当 (`source_relinked` を通る経路) が来ても 2 つ目を始めない
  - `j17_opening_another_project_cancels_and_restarts_for_the_same_track_id`: 止めている間に、同じ `TrackId` の歌ってみたボーカルを持つ別のプロジェクト (ソースが同じ場合と違う場合の 2 ケース) を開くと、開いたプロジェクトのそのトラックの新しい `Analyze` の行があり、前のジョブの結果は反映されない (`release` の後の解析結果のハッシュが、開いたプロジェクトの PCM を解析したもの)
  - `j17_new_project_cancels_and_drops_the_result`: 止めている間に `new_project` → `release` 後もトラックがなく出来事なし
  - `j18_edge_audio_round_trips_through_save_and_open`: (a) 末尾まで有声でフレーム数がホップ (240) の倍数でない WAV (48000 × 1 + 17 フレーム)、(b) 全サンプル 0 の WAV (音符 0 個。 `phrases.is_empty()`)、(c) 頭と末尾 0.2 秒が 0 の WAV。 解析 → 保存 → 開くと、開いた版のトラックの `analysis` が保存前と `==` で、`analysis_frames` が引ける
  - `null_tests` に `j15_playback_after_analysis_is_bit_identical`: 既存のヌルテストの手順で、解析の結果を反映した後に出力を取り、元のサンプルと `to_bits` で同じ

- [ ] **Step 2: テストを実行して失敗を確かめる** — Run: `cargo test -p vox-core analysis_job` / Expected: FAIL (自動の解析が始まらない)

- [ ] **Step 3: 実装する** (Interfaces のとおり。 判定には最後に commit した版を使う)

- [ ] **Step 4: テストを実行して成功を確かめる** — Run: `cargo test -p vox-core` / Expected: PASS

- [ ] **Step 5: Commit** — `feat: 読み込み・開く・再リンクの後に歌ってみたボーカルを自動で解析する`

### Task 4: ステータス表示の行、失敗の文、「解析し直す」のサブメニュー

**Files:**
- Modify: `crates/vox-app/src/status.rs`、`crates/vox-app/src/messages.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/menu.rs`、`crates/vox-app/src/menu_items.rs`
- Create: `crates/vox-app/src/app_tests/analysis.rs`
- Modify (期待値の変更): `crates/vox-app/src/app_tests/menu.rs` の `m2_correction_menu_items` と M7 の節

**Interfaces:**
- Consumes: `Session::can_start_analysis`・`start_analysis`、`SessionEvent::AnalysisFailed`、`vocal_editor_target`
- Produces: `pub fn analysis_failed_message(track_name: &str) -> String` (messages.rs)、`menu_items::submenu(ui, label, children: &[(&str, bool)]) -> Option<usize>`

- [ ] **Step 1: 失敗するテストを書く**

  - status.rs: `job_row_text` が `JobStatus { kind: JobKind::Analyze, file_name: "vocal".into(), percent: 42, .. }` で `"解析しています: vocal 42%"`
  - messages.rs: `analysis_failed_message("vocal") == "「vocal」の音符の解析に失敗しました。「補正」→「解析し直す」→「音符」でやり直してください。"`
  - `app_tests/analysis.rs` `j5_a_failed_analysis_shows_the_error_window`: `GatedEstimator` を `set_panic(true)` で差して歌ってみたボーカルを読み込むと、`error_messages()` が上の文 1 つ
  - `app_tests/menu.rs` `j10_reanalyze_submenu_enables_only_notes`: 「補正」>「解析し直す」を開くと 4 つの子が並び、`音符` だけが有効。 無効の条件: トラックなし / 表示対象のソースが参照切れ / 表示対象の解析のジョブが動いている。 それぞれで `音符` が無効で、条件を外すと有効
  - `j10_notes_targets_the_display_target`: 歌ってみたボーカルを 2 つ持ち下の方を選んで `音符` → 下のトラックの解析が動く。 カラオケ音源を選んでいるときは表示順で最も上の歌ってみたボーカル。 完了で `history_len` が 1 増え、`undo` 1 回で前の解析結果に戻る
  - `m2_correction_menu_items` と M7 を、「解析し直す」を無効の項目から除く形に改める (他の項目の期待値は変えない)

- [ ] **Step 2: テストを実行して失敗を確かめる** — Run: `cargo test -p vox-app` / Expected: FAIL

- [ ] **Step 3: 実装する**

  - `correction_menu` を `&self` にし、`Option<CorrectionAction>` (`ReanalyzeNotes`) を返す。 `解析し直す` は `menu_items::submenu` で開け、`音符` の有効は `vocal_editor_target(selected, committed_document)` が `Some(t)` かつ `can_start_analysis(t)`。 選ばれたら `run_menu_outcome` で `start_analysis(t)`
  - `logic_pass` の `SessionEvent::AnalysisFailed { track_name }` は `self.errors.push(analysis_failed_message(&track_name))`

- [ ] **Step 4: テストを実行して成功を確かめる** — Run: `cargo test -p vox-app` / Expected: PASS

- [ ] **Step 5: Commit** — `feat: 解析のジョブの行と失敗の文、「解析し直す」>「音符」を出す`

### Task 5: ガイドの ①-1

**Files:**
- Modify: `crates/vox-app/src/guide.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/dialogs.rs`、`crates/vox-app/src/theme.rs` (`DONE_GREEN`)
- Modify (期待値の変更): `crates/vox-app/src/app_tests/guide.rs` の P8 の手順 1 の期待値

**Interfaces:**
- Produces:
  - `pub enum CoverVocalStep { NoVocal, Analyzing, Analyzed { notes: usize }, NotAnalyzed }` と `pub fn cover_vocal_step(session: &Session, selected: Option<TrackId>) -> CoverVocalStep` (表の行を上から判定)
  - `guide::show(ui, rect, open, step: CoverVocalStep, load_enabled: bool) -> bool` (`読み込む…` か `＋ 追加` が押されたら `true`)
  - 押されたら `VoxApp` が `TrackRole::CoverVocal` の読み込みを、メニューの `TrackAction::Load` と同じ `show_dialogs` の経路で行う (閉じる途中は始めない)

- [ ] **Step 1: 失敗するテストを書く** (`app_tests/guide.rs`)

  - `j12_no_vocal_shows_the_number_and_load_button`: 番号 `1`、ボタン `読み込む…`、結果の文なし
  - `j12_running_analysis_shows_analyzing_even_when_analysis_exists`: 解析結果を持つ表示対象を解析し直している間 `音符に分けています…` と `＋ 追加`
  - `j12_analyzed_shows_the_check_and_note_count`: 音符 0 個 (無音の WAV) で `音符に分けました（0 個）`、1 個以上で `音符に分けました（N 個）` (N は表示対象の音符の数の literal)。 済みの印の位置に番号のテキスト `1` がない
  - `j12_not_analyzed_shows_the_number_and_not_yet`: キャンセルの後と、Undo の後に `まだ音符に分けていません`
  - `j12_state_follows_the_display_target`: 解析結果を持つものと持たないものの 2 つの歌ってみたボーカルで、選ぶトラックを変えると文が切り替わる。 カラオケ音源を選ぶと表示順で最も上の歌ってみたボーカルの状態
  - `j12_buttons_open_the_cover_vocal_dialog`: `読み込む…` と `＋ 追加` を押すと、テスト用のファイル選択ダイアログの `pick_audio` が呼ばれ、選んだファイルが歌ってみたボーカルとして読み込まれる
  - P8 の既存のテスト: ① の手順 1 を J12 の表示に改め、手順 2〜4 と ②〜④ の手順が無効のラベルであることは期待値を変えない

- [ ] **Step 2: テストを実行して失敗を確かめる** — Run: `cargo test -p vox-app guide` / Expected: FAIL

- [ ] **Step 3: 実装する** (Interfaces と「実装計画で決めること」の配置のとおり)

- [ ] **Step 4: テストを実行して成功を確かめる** — Run: `cargo test -p vox-app` / Expected: PASS

- [ ] **Step 5: Commit** — `feat: ガイドの ①-1 に読み込みと音符に分けた結果を出す`

### Task 6: 文書

**Files:**
- Modify: `docs/glossary.md` (解析のジョブ `JobKind::Analyze`、ワーカープール、`auto_analyze` など、実装で付けた名前)、`docs/tech-spec.md` の `## スレッド設計` (プールの作る時点・スレッドの数と名前)、`docs/adr/0030-rayon.md` (vox-core の `[dependencies]` に加えた確認: `cargo tree -p vox-core -e normal` で増えたクレートがないこと、`cargo deny check licenses` の結果、`ThreadPoolBuilder::thread_name`・`num_threads`・`ThreadPool::install` を使うこと)

- [ ] **Step 1: 文書を合わせる**
- [ ] **Step 2: 検査** — Run: `pwsh scripts/check-adr.ps1` / Expected: 最後の行が `True`
- [ ] **Step 3: Commit** — `docs: 解析のジョブとワーカープールに合わせて用語集と内部仕様を直す`
