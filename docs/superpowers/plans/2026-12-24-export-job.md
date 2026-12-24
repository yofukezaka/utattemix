# 書き出しのジョブと事前の確認 Implementation Plan (#276)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** #274 の音と #275 のファイルをつなぎ、WAV の書き出しをバックグラウンドのジョブとして動かし、画面 (#279) が使う口を `Session` に置く。

**Architecture:** `export_request.rs` が設定・断る条件・内容の決定を、`export_job.rs` がジョブの本体を持つ。 使用中の音源は、`Session`・読み込みのジョブ・書き出しのジョブが共有する一覧 (`files_in_use.rs`) で調べ、置き換えが終わるまで一覧のロックを持って、確認と置き換えの間に読み込みが始まることを防ぐ。 キャンセルの旗が立っても結果を捨てない口を `JobDefinition` に足し、書き出しだけが使う。

**Tech Stack:** Rust、vox-core (`vox-dsp` を dev 依存から通常の依存に移す)、vox-io、vox-engine、vox-app (網羅の分だけ)

**Spec:** `docs/superpowers/specs/2026-12-22-f146-export-job.md` (正本は `docs/superpowers/specs/2026-12-22-phase3-export-help-design.md` の `### 書き出し: 音量・整数化・ディザ`・`### 書き出し: 安全な書き込み`・`### 書き出し: ジョブ`)

## Global Constraints

- 断る条件は、書き出しが動いている → 音が出るトラックがない → 参照切れ → 256 本超 → 範囲が空 → 大きさの上限、の順に調べ、最初に当たったものを返す
- 段の順は、足りない音を作る → 最大を測る (16・24 bit だけ) → 一時ファイルに書く → 置き換える
- 32 bit float では、測定、下げる処理、整数化を通さない。 モノラル化は通す
- 最後のキャンセルの確認は置き換えの直前。 置き換えた後は、旗が立っていても完了を返す。 キャンセルでは、完了も失敗も返さない
- 一時ファイルの後始末は `export_wav` に任せる。 書き出し先のファイルは、置き換え以外で触らない
- ドキュメント、履歴、保存していない変更の印、保存形式、再生の状態を変えない
- 新規・開く・復旧では、書き出しをキャンセルしない
- 失敗が持つトラックの名前は、内容を決めた時点のもの。 位置は曲の頭からの時刻
- ログに、トラックの名前を書かない
- 既存のテストの期待値を変えない (`JobKind` の種類を並べるテストに 1 つ増えるのを除く)。 変えないと通らないテストが見つかったら `NEEDS_CONSULT` で止まる
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない
- テストの期待値は literal で書き、確かめる対象の関数で計算しない
- 設定画面、保存ダイアログ、結果の表示は作らない (#279)

## Review Focus

- キャンセルを押した直後 (前の書き出しがまだ片付いていない) に、もう一度書き出す: 2 つ同時に動かず、`AlreadyRunning` で断る (Task 4 の `x5_a_cancelled_export_still_blocks_the_next`)
- 内容を決めた後でプロジェクトを差し替え、差し替える前の音源のファイルを書き出し先に選ぶ: 上書きしない (Task 4 の `x8_the_sources_of_the_content_stay_protected`)
- 開くジョブが音源を読み終え、差し替えを待っている間に置き換えの時が来る: 置き換えない (Task 2 の `a_staged_project_keeps_its_files_in_use`)
- 置き換えだけが失敗する (書き出し先をほかのアプリが開いている): 元のファイルが残り、`Replace` になる (Task 4 の `x11_each_cause_is_reported`)
- 範囲が曲の途中から始まり、音源と違うレートで書き出す: 捨てる区切りをファイルに書かず、フレームの数が合う (Task 4 の `a_range_at_another_rate_is_written`)

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 型と出来事の名前、設定の写し方 | Task 3・4 の Interfaces。 レートは今の `RateChoice` を使う。 `ExportFormat` は `Int16 { dither }`・`Int24 { dither }`・`Float32` とし、32 bit float のディザを型で作れなくする。 `WavFormat` と `IntDepth` には `ExportFormat` の関数で写す |
| 段ごとの割り当て | 重みで、音を作る 6・測る 1・書く 3。 32 bit float では、音を作る 6・書く 3 (測る段を置かない)。 100 は、置き換えに成功した後の `JobContext::finish` だけが出す |
| 2 回目の `start_export` | 専用の理由 `StartExportError::AlreadyRunning` を返す。 キャンセルを要求したジョブも、結果を受け取るまでは動いているものに数える |
| キャンセルを確かめる間隔 | 音を作る間は 10 ms (#274 の実装のまま)。 測る間と書く間は 1 区切り (4096 フレーム) ごと。 置き換えの直前に 1 回。 ファイルの同期と置き換えは途中で止めない |
| 使用中の音源の 2 回目の確認 | 登録の状態を写した一覧 `FilesInUse` を、`Session` とジョブが `Arc` で共有する。 ジョブは、ファイルの場所の正規化をロックの外で済ませ、一覧が変わっていなければロックを持ったまま置き換える (変わっていれば初めから調べ直す)。 ロックの間に始まる読み込みは、置き換えが終わるまで待つので、読むのは置き換えた後のファイルになる |
| プールの分け合い方 | 音を作る段は #274 のまま (スレッド数の半分まで)。 測る段と書く段は、ジョブのスレッドだけで動き、プールを使わない |
| 検証項目の具体値と置き場所 | 下の表と各タスク |

| ID | 置き場所 |
| --- | --- |
| X1・X7・X9・X10 | `export_request_tests.rs` (Task 3)。 X1 の「書き出せる」は `export_job_tests.rs` |
| X2〜X6、X8、X11〜X13 | `export_job_tests.rs` (Task 4)。 X5 の行の文は vox-app `status.rs` (Task 1)、X8 の一覧の計算は `files_in_use.rs` (Task 2) |
| X14 | Task 5 |

仕様の文面より広げる点: 使用中の音源には、内容を決めた時点で登録されていた音源も含める。 内容を決めた後にプロジェクトを差し替えると、登録だけでは元の音源を守れず、「読み込んだ音声ファイルを上書きしない」に反するためである。

---

### Task 1: ジョブの種類と、キャンセルの後も結果を返す口

**Files:**
- Modify: `crates/vox-core/src/job.rs`、`crates/vox-core/src/session.rs` (`install` の `cancel_matching`)、`crates/vox-app/src/status.rs`
- Test: `crates/vox-core/src/job_tests.rs`、`crates/vox-app/src/status.rs`

**Interfaces:**
- Produces: `JobKind::Export` (`file_name` は書き出し先の、拡張子を含むファイル名。 ログの名前は `"export"`)、`JobDefinition::keeps_result_when_cancelled(&self, output: &Self::Output) -> bool` (既定は `false`)

- [ ] **Step 1: 失敗するテストを書く**
  - `a_kept_result_is_applied_after_a_cancel`: `keeps_result_when_cancelled` が真の偽の定義で、旗を立てた後に結果が届くと、`apply` が 1 回、`discarded` が 0 回呼ばれ、ログは「job completed」
  - `other_results_are_discarded_after_a_cancel`: 偽を返す結果では、`apply` が 0 回、`discarded` が 1 回、ログは「job cancelled」 (今の動き)
  - `replacing_the_project_keeps_the_export_running`: 種類が `Export` の偽のジョブを止めておき、`new_project` をしても、`JobContext::is_cancelled` が偽のまま
  - `the_export_job_row_names_the_file_and_the_percent`: `job_row_text(&job(JobKind::Export, "mix.wav", 42))` が `"書き出しています: mix.wav 42%"`
- [ ] **Step 2: 失敗を確かめる** (`cargo test -p vox-core job_tests`、`cargo test -p vox-app status`)
- [ ] **Step 3: 実装する**。 `handle_done` は、旗が立っていて、かつ結果を残さないときだけ捨てる。 `ErasedJob` にも同じ口を足す。 `install` の `match` は `JobKind::Export => false`
- [ ] **Step 4: 全テスト、fmt、clippy を通す**
- [ ] **Step 5: コミット** `feat: 書き出しのジョブの種類と、キャンセルの後も結果を返す口を加える (#276)`

### Task 2: 使用中の音源の一覧

**Files:**
- Create: `crates/vox-core/src/files_in_use.rs`
- Modify: `load_job.rs`、`relink.rs`、`project_session.rs` (`OpenJob`・`OpenedBundle`)、`session.rs`、`lib.rs`

**Interfaces:**
- Produces:
  - `FilesInUse` (`Clone`、中身は `Arc`)、`FilesInUse::reading(&self, path: &Path) -> ReadingGuard` (捨てると一覧から外れる)、`set_registered(&self, paths: Vec<PathBuf>)`
  - `FilesInUse::contains(&self, dest: &Path) -> bool`
  - `FilesInUse::lock_unless_used(&self, dest: &Path, also: &[PathBuf]) -> Option<FilesInUseLock<'_>>` (使用中なら `None`。 返った値を持つ間、`reading` と `set_registered` は待つ)
  - `is_same_file(a: &Path, b: &Path) -> bool`

比べ方: ファイルがあれば正規化したパス (`canonicalize`)、なければ絶対パス (`std::path::absolute`) を、小文字にして比べる。

- [ ] **Step 1: 失敗するテストを書く**
  - `the_same_file_is_found_by_other_spellings`: `a.wav` に対して、`A.WAV`、`sub\..\a.wav` が同じ。 `b.wav` は違う。 ファイルがある場合とない場合の両方で確かめる
  - `reading_files_are_in_use_until_the_guard_is_dropped`: 同じパスの 2 つの `ReadingGuard` の片方を捨てても使用中で、両方を捨てると外れる
  - `the_lock_blocks_new_readers`: `lock_unless_used` の値を持つ間、別のスレッドの `reading` が戻らず、捨てると戻る
  - `the_list_follows_the_registry`: `Session` で、読み込みの完了、再リンク (古い場所が外れ、新しい場所が入る)、開く、新規の後に、一覧が登録簿と合う。 トラックの追加を「元に戻す」しても、一覧に残る
  - `a_loading_file_is_in_use`: 止めた読み込みと再リンクの間、そのファイルが使用中で、失敗とキャンセルの後 (結果を受け取った後) に外れる
  - `a_staged_project_keeps_its_files_in_use`: 開くジョブの間 (まだ読んでいない音源も含む) と、差し替えを待つ間、開くプロジェクトの音源が使用中である
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する**
  - 読み込みと再リンクの `ReadingGuard` は、ジョブの定義が持つ (結果の反映が済むまで残る)。 開くジョブは、`project.json` を読んだ直後にすべての音源の分を取り、`OpenedBundle` に入れて、`install` で登録の一覧を替えた後に手放す
  - 登録簿を変える所 (`register_or_relink`・`relink`・`install`) の直後に、`set_registered` を呼ぶ
  - `lock_unless_used` は、一覧の写しと変更の番号を取り、ロックの外で正規化して比べ、ロックを取り直して番号が同じなら返す。 違えば繰り返す (ネットワークの場所の正規化が遅くても、UI スレッドを待たせないため)
- [ ] **Step 4: 全テスト、fmt、clippy を通す**
- [ ] **Step 5: コミット** `feat: 使用中の音源のファイルの一覧を加える (#276)`

### Task 3: 設定、断る条件、内容の決定 (X1・X7・X9・X10)

**Files:**
- Create: `crates/vox-core/src/export_request.rs`、`crates/vox-core/src/export_request_tests.rs`
- Modify: `session.rs`、`lib.rs`、`Cargo.toml` (`vox-dsp` を `[dependencies]` に移す。 このリポジトリのクレートなので ADR は要らない)

**Interfaces:**
- Produces:

```rust
pub enum ExportFormat { Int16 { dither: bool }, Int24 { dither: bool }, Float32 }
pub enum ExportChannels { Mono, Stereo }
pub struct ExportSettings { pub rate: RateChoice, pub format: ExportFormat, pub channels: ExportChannels }
pub enum ExportRefusal { AlreadyRunning, NoAudibleTrack, MissingSources(Vec<TrackId>), TooManyTracks, EmptyRange, TooLarge }
pub enum ExportRateSource { CoverVocal, FirstAudible }
pub struct ExportMatchRate { pub rate: u32, pub source: ExportRateSource }
/// 決めた内容。 `Clone` にしない。
pub struct PreparedExport { /* ExportContent、WavSpec、フレームの範囲、ExportFormat、登録されていた音源の場所 */ }

impl Session {
    pub fn export_match_rate(&self) -> Option<ExportMatchRate>;
    pub fn export_refusal(&self, settings: &ExportSettings, range: Option<(Seconds, Seconds)>) -> Option<ExportRefusal>;
    pub fn prepare_export(&self, settings: &ExportSettings, range: Option<(Seconds, Seconds)>) -> Result<PreparedExport, ExportRefusal>;
    pub fn analyzing_export_tracks(&self) -> Vec<TrackId>;
}
```

  - `export_refusal` は、内容を写し取らずに同じ判定をする。 #279 の画面が、開いている間ずっと呼ぶためである。 `prepare_export` は、同じ判定の関数を通ってから写し取る
  - どの口も `committed_document()` を見る

- [ ] **Step 1: 失敗するテストを書く**
  - `x1_the_rate_follows_the_first_cover_vocal`: 並びが伴奏 48000・歌 44100・歌 96000 で、`{44100, CoverVocal}`。 その歌をミュートしても同じ
  - `x1_without_a_cover_vocal_the_first_audible_track_is_used`: 伴奏 32000 (ミュート)・伴奏 22050 で、`{22050, FirstAudible}`。 トラックがなければ `None`
  - `x7_no_audible_track_is_refused`: トラック 0 本と、1 本でミュートのときに `NoAudibleTrack`。 ミュートを外すと断らない
  - `x7_only_audible_missing_sources_are_refused`: 音が出る 2 本が参照切れなら、並びの順に 2 つとも返る。 ミュートの参照切れと、ソロでないために音が出ない参照切れでは断らない
  - `x9_more_than_256_audible_tracks_are_refused`: 256 本は通り、257 本は `TooManyTracks`。 257 本のうち 1 本がミュートなら通る。 書き出しのレートが音源と同じでも断る
  - `x9_an_empty_range_is_refused`: 100 フレームの音源で、開始位置補正 −100 は `EmptyRange`、−99 は通る (長さ 1)。 曲の終わりより後ろの範囲と、始まりと終わりが同じ範囲も `EmptyRange`
  - `x9_too_large_files_are_refused`: 48000 Hz・ステレオ・32 bit float で、曲の長さが 536,870,904 フレームなら通り、536,870,905 なら `TooLarge` (開始位置補正で長さを作る)。 1 秒のバイト数が 32 bit に収まらないレートも `TooLarge` で、panic しない
  - `the_first_reason_wins`: 2 つの条件に当たる組 (音が出ない と 空の範囲、参照切れ と 257 本、257 本 と 空の範囲、書き出し中 と 音が出ない) で、先の理由が返る。 書き出し中の組は、Task 4 で足す
  - `x10_only_audible_tracks_being_analyzed_are_returned`: 止めた解析の間だけ、そのトラックが返る。 ミュートにすると返らない。 `prepare_export` は断らない
  - `the_check_and_the_preparation_agree`: 上の各場合で、`export_refusal` と `prepare_export` の理由が同じ
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する**。 256 は `vox_engine::MAX_RESAMPLER_TRACKS` を使う。 レートとフレームの範囲は 1 つの値にまとめて持ち、`mix` に違うレートを渡せないようにする。 今ある解析の種類は音符の解析だけなので、`analysis_running` を使う (#262・#263 の分は、後の Issue が足す)
- [ ] **Step 4: 全テスト、fmt、clippy、`cargo deny check licenses` を通す**
- [ ] **Step 5: コミット** `feat: 書き出しの設定と断る条件、内容の決定を加える (#276)`

### Task 4: 書き出しのジョブ (X1〜X6、X8、X11〜X13)

**Files:**
- Create: `crates/vox-core/src/export_job.rs`、`crates/vox-core/src/export_job_tests.rs`
- Modify: `session.rs` (`start_export`、出来事)、`lib.rs`、`export_audio.rs` (公開の範囲)、vox-app `app.rs`・`app/project_flow.rs` (出来事の網羅。 受け取って何も出さない)

**Interfaces:**
- Consumes: Task 1 の `keeps_result_when_cancelled`、Task 2 の `FilesInUse`、Task 3 の `PreparedExport`、`export_wav`、`mix_to_mono`・`PeakMeter`・`Attenuation`・`Quantizer`
- Produces:

```rust
pub enum StartExportError { AlreadyRunning, SourceInUse }
pub enum ExportFailure {
    MissingAnalysis { track_name: String },
    RenderFailed { track_name: String, at: Seconds },
    SourceInUse, Write, Replace, Other,
}
impl Session {
    pub fn start_export(&mut self, prepared: PreparedExport, dest: PathBuf) -> Result<JobId, StartExportError>;
}
// SessionEvent に足す。 `attenuation_tenths_db` は下げた量 (0.1 dB 単位)。 下げなければ `None`
ExportCompleted { path: PathBuf, attenuation_tenths_db: Option<u32> },
ExportFailed { path: PathBuf, failure: ExportFailure },
```

本体の決まり:
- `JobDefinition::run` は `&self` なので、`PreparedExport` は `Mutex<Option<_>>` で持ち、取り出して使う
- 測る回の `ExportMix` は、書く回を作る前に捨てる (リサンプラーの入力のバッファが、トラック 1 本につき約 3.2 MB あるため)
- 1 区切りの処理は、モノラル化 → (16・24 bit だけ) 下げる → 整数化。 `mix_to_mono` と `quantize` は後ろに足すので、毎回 `clear` する。 `first_frame` は、ファイルの中のフレームの番号。 `Skipped` では何も書かず、進み具合だけを進める
- 解析のデータがない・音を作れない・キャンセルは `WavBodyError::Stopped` で止める。 `before_replace` は、`lock_unless_used` を取ってからキャンセルを確かめ、ロックを `export_wav` が戻るまで持つ
- `FrameCount`・`TooLarge`・`ExportMixError`・panic・スレッドを作れない、は `Other`。 失敗の詳しい理由と、`on_leftover` のパスは、ログに書く
- `keeps_result_when_cancelled` は、完了の結果だけ真
- `Session::export_content`・`ExportContent`・`ExportAudio`・`ExportMix` などは `pub(crate)` に狭め、`lib.rs` の再公開を外す。 `EXPORT_BLOCK_FRAMES` は、使わなければ vox-engine の外への公開を外す

- [ ] **Step 1: 失敗するテストを書く**
  - `x1_an_unlisted_rate_is_written`: 音源 22050 Hz に合わせて書いた見出しのレートが 22050
  - `x2_an_unedited_source_survives_to_the_file`: 音源が 16 bit・24 bit・32 bit float、1・2 チャンネル、ディザのオン・オフの全部で、読み直したサンプルが元と `to_bits()` で同じ。 書き出しは同じビット深度 (32 bit float は `Float32`)。 1 チャンネルの音源は、`Mono` では元と、`Stereo` では左右とも元と同じ
  - `x2_unedited_parts_survive_next_to_an_edit`: #274 の `m7_unedited_parts_are_the_source` と同じ編集と同じ境 (`0..18_240`・`29_760..48_000`) を、16 bit・ディザありのファイルまで通す
  - `x3_a_loud_mix_is_lowered`: 一定の値 0.75 の 2 本を重ねた最大 1.5 で、量が 36 (3.6 dB)、読み直した最大が 1.0 以下。 0.5 の 2 本 (最大 1.0 ちょうど) では `None`。 0.5 と 0.50001 では 1。 `Float32` では最大 1.5 のまま `None`。 `Mono` では、モノラルにした後の値で測る
  - `x4_later_changes_do_not_reach_the_file`: 内容を決めた後 (ジョブの前) と、ジョブを始めた後 (`create_new` で止めた間) のそれぞれで、音量の変更・トラックの削除・新規プロジェクトを行い、書いたバイト列が、何もしないときと同じ
  - `x5_progress_never_goes_back_and_ends_at_100`: 区切りごとに記録した値が減らず、置き換えの前は 99 以下、終わりが 100
  - `x5_editing_and_playback_continue`: 書き出しを止めている間に、コマンドが当たり、偽のデバイスの再生が無音にならずに進む
  - `x5_a_second_export_is_refused`: 内容を 2 つ決めてから続けて始めると、2 つ目が `AlreadyRunning`。 `export_refusal` も `AlreadyRunning`
  - `x5_a_cancelled_export_still_blocks_the_next`: キャンセルの後、`poll` で受け取るまでは断り、受け取った後は始められる
  - `x6_cancelling_leaves_nothing`: 音を作る途中・測る途中・書く途中・置き換えの直前 (同期で止める) のキャンセルで、一時ファイルがなく、元のファイルのバイト列が同じで、出来事が 0 件
  - `x6_a_cancel_after_the_replacement_completes`: `rename` が成功した直後 (偽のファイル操作の中) に旗を立てると、`ExportCompleted` が返る
  - `x8_a_source_file_is_refused`: 音源の場所、大文字にした場所、`..` を通る場所、参照切れの音源の元の場所、追加を「元に戻す」した音源で、`SourceInUse`。 ファイルは変わらない
  - `x8_the_sources_of_the_content_stay_protected`: 内容を決めた後に新規プロジェクトにしても、元の音源の場所は `SourceInUse`
  - `x8_a_file_loaded_during_the_export_is_not_replaced`: 同期で止めた間に書き出し先を読み込み、読み込みが済んだ場合と、途中で止めた場合の両方で、`ExportFailed { failure: SourceInUse }` になり、ファイルが変わらない
  - `x9_refused_exports_create_no_file`: 断られた後、書き出し先のフォルダが空
  - `x11_each_cause_is_reported`: 6 つの原因のそれぞれで、`failure` が literal と一致し、一時ファイルがなく、元のファイルが変わらず、続けてもう一度書き出せる。 音を作れない失敗の `at` は、範囲を曲の途中から選んでも、曲の頭からの時刻
  - `x11_the_track_name_is_the_one_at_the_decision`: 内容を決めた後の、名前の変更・トラックの削除・新規プロジェクトの 3 つで、同じ名前が入る
  - `x12_the_cache_cleanup_does_not_affect_the_export`: 書き出しを止め、新規プロジェクトにしてからキャッシュの掃除を動かし、`.pcm` が残り、書いたバイト列が変わらない
  - `x12_quitting_cancels_and_cleans_up`: 書く途中で `cancel_all_and_wait` を呼ぶと、戻った時点で一時ファイルがない
  - `x13_the_project_is_unchanged`: 書き出しの前後で、版の識別子、`is_dirty`、`can_undo`、保存した `project.json` と `history.bin` のバイト列が同じ
  - `a_range_at_another_rate_is_written`: 48000 Hz の音源の 0.25〜0.75 秒を 44100 Hz で書くと、22050 フレームで、曲全体を書いたファイルの 11025〜33075 と同じ (`Float32`)
  - Task 3 の `the_first_reason_wins` に、書き出し中の組を足す
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 全テスト、fmt、clippy を通す**
- [ ] **Step 5: コミット** `feat: 書き出しをバックグラウンドのジョブで動かす (#276)`

### Task 5: 文書 (X14)

**Files:**
- Modify: `docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1**: `docs/tech-spec.md` に、ジョブ (種類、差し替えで続けること、キャンセルと完了、段の重み、使用中の音源の一覧とロック)、クレートの責務の表 (ジョブは vox-core、vox-core が vox-dsp に依存すること)、`## レンダリングとキャッシュ` の 9 の「まだない」、`## テスト戦略` のヌルテストの行 (書き出したファイルまで通す) を書く
- [ ] **Step 2**: `docs/glossary.md` に、書き出しの内容 (`PreparedExport`)、書き出しのジョブと失敗、使用中の音源の一覧を足し、ヌルテストの行の「書き出しは Phase 3」と、公開の範囲が変わった型の行を直す
- [ ] **Step 3**: 書いた名前・数値・順を、コードと 1 つずつ照らし合わせる
- [ ] **Step 4: コミット** `docs: 書き出しのジョブと事前の確認を tech-spec と用語集に書く (#276)`
