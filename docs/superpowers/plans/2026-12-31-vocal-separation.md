# ボーカルの分離 (#468、f226) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** オリジナル音源を読み込むだけで、オリジナルボーカルとオリジナルカラオケのトラックができるようにする。

**Architecture:** vox-core が、分離のジョブ (`SeparationJob`)、結果の反映のコマンド、分離をやめる条件を持つ。 vox-app が、始めるかの判断 (Windows の版、別に用意したボーカル、モデルの待ち)、②-1、「解析」メニュー、文を持つ。 自動の開始は vox-app だけが行い、vox-core は始めろと言われた分離だけを動かす。

**Tech Stack:** Rust、egui 0.38。 依存は足さない

**Spec:** [f226](../specs/2026-12-28-f226-vocal-separation.md)、[design doc](../specs/2026-12-28-vocal-separation-design.md)、Issue #468。 画面の文と条件の正本は f226。 本計画と食い違えば f226 を優先し、報告する。 vox-core の受け口の決まりは [tech-spec.md](../../tech-spec.md) の `#### f226 との契約` と「分離の結果の受け口」。

## Global Constraints

- 画面の文は f226 と design doc の literal のまま使う (句点の後の半角の空白、全角のかっこも含む)。 テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界は両側の値で確かめる
- 本物の `vox-separator`、通信、GPU、Windows の版は、テストでは偽物に替える。 本物のモデルを取りに行かない
- 同期は `StopHandle` などの止める口と `poll` で取り、時間では待たない
- `AcceptedSource` は、トラックの追加が確定するか結果を捨てるまで持つ。 印の `model` は空にしない
- 分離に時間の上限を付けない。 止めるのはキャンセルだけ
- 判定 (Windows) は vox-app だけで行い、vox-core と vox-separator に足さない。 呼ぶたびに `OsFeatures::windows_version()` を読む (覚えない)
- 本体は新しいファイルに置き、`session.rs`、`app.rs`、`project_flow.rs` の変更は小さくする。 無関係な整形や移動をしない
- コメントは周りと同じ日本語で、必要な所だけに短く書く。 識別子は英語
- コミットは `<種別>: <要約> (#468)`。 帰属行は自分のセッションの指定に従う。 プッシュしない
- worktree の中だけで作業する。 ほかの worktree、ブランチ、プロセス、f247 の作業フォルダに触れない
- README、`packaging/readme.txt`、文書は Task 6 だけが変える。 `docs/release.md` は #512 のマージを取り込んだ後に変える (Task 7)

## 実装計画で決めること (Issue と f226) への答え

| 項目 | 決定 |
| --- | --- |
| 2 本の追加と置き換えのコマンド | `Command::ApplySeparation { track, source, vocals, instrumental }`。 名前と開始位置は、適用する時点の版の `track` から取る。 変わるトラックがなければ `None` (履歴を積まない) |
| ジョブの名前 | `JobKind::SeparateVocals` と `SeparationJob` (`separation_job.rs`) |
| 段階と重み | モデルの検証 2、分離 92、ボーカルの配置 1・1・1、カラオケの配置 1・1・1 (`place` の 3 段ずつ)。 100 は `finish` だけ |
| GPU の失敗の後の割り当て | 分離の段で GPU が割合 `p` まで届いていたら、CPU の割合 `f` を `p + (1 − p) × f` に写す |
| 自動の開始を切る方法 | 今の `SessionConfig::auto_analyze` を使う。 口は `Session::auto_analyzes()`。 vox-core のテストは、自動の開始が vox-app にあるので影響を受けない |
| 待っている状態の持ち場所 | vox-app の `SeparationWait` (`app/separation_flow.rs`)。 毎回の `logic_pass` で、出来事ではなく今の状態から進める。 最小化の間もウィンドウを描かずに進む。 `SeparationModelsWindow` の `ModelWaitOutcome` と `take_wait_outcome` はなくし、`open_for_separation`、`is_open`、`close` にする |
| Windows の判定の渡し方 | `VoxApp::separation_supported()` が毎回 `self.os_features.windows_version()` から求める。 ウィンドウの `open` と `show` には引数で渡す |
| 分離をやめる条件を調べる時点 | 版を積むたび (`apply_now` と `commit_transaction`)。 積んだ版に (トラック, 音源) の組がなければ、動いている分離をキャンセルする。 履歴を動かすだけの「元に戻す」と「やり直す」では調べない。 版を積むとやり直す側が消えるので、この 1 つの条件が「削除」「差し替え」「履歴のどの版にもない」をすべて満たす。 `install` は種類でキャンセルする |
| 置いた音源を手放す時点 | `ApplySeparation` を適用した直後か、結果を捨てたとき。 ドラッグの最中に終わった結果は `Session::held_separation` が `PlacedSource` のまま持ち、commit の後に反映する。 `discard_transaction` と `install` で捨てる |
| 成功したときの一時 WAV | 入力も出力も、配置が終わったらワーカーがその場で消して返す。 曲の長さに比例して大きいためである。 成功、失敗、キャンセル、panic のどれも、同じ後始末 (`Drop`) を通る |
| 同時に 1 つ | キャンセルを要求した分離は「動いている」に数えず、次を始められる。 前のプロセスが終わるまで、次のジョブは `Session` が持つ順番の錠を待つ (待つ間もキャンセルを見る)。 2 つのプロセスは同時に動かない |
| 直すテスト | `h7_every_feature_not_yet_available_says_the_same_sentence` と `p8_only_the_open_stage_steps_are_shown_disabled` (②-1 を外す)、`app_tests/separation_models.rs` の `t11_*` 4 件と `the_window_from_the_menu_neither_closes_itself_nor_tells` (待つ形の終わり方を、画面の外から見える結果で確かめ直す)、`app_tests/menu.rs` の「解析」の項目の一覧、`SessionEvent` と `JobKind` を並べるテスト。 ほかに落ちたものは、理由を報告に書いてから直す |
| T13 の記録の置き場所 | この Issue の PR の説明と、`docs/thoughts/` の記録。 手順は Task 7 |

## Review Focus

1. ダウンロードの間にウィンドウを最小化した: 終わると分離が始まる (Task 4、`logic_pass` だけを回す)
2. キャンセルしてすぐ始め直した: 前のプロセスが終わるまで次のプロセスは動かず、結果は新しい方だけが入る (Task 2)
3. 分離の間にオリジナル音源の名前を変えた: 新しい名前でトラックができる (Task 1、2)
4. 分離が成功と言ったのに出力の WAV がないか壊れている: 「上のどれでもない」の文が出て、一時ファイルが残らず、トラックは変わらない (Task 2)
5. GPU の調べが終わる前に読み込んだ: 調べ終わってから始まる。 その間に別のオリジナル音源を読み込んでも 2 つ目は始まらない (Task 4)

## ファイルの構成

| ファイル | 役割 |
| --- | --- |
| `crates/vox-core/src/separation_result.rs` (新、+ `_tests.rs`) | 前の結果の見分け、`ApplySeparation` の計算、別に用意したボーカルの有無 |
| `crates/vox-core/src/separation_job.rs` (新、+ `_tests.rs`) | ジョブの本体、失敗の種類、CPU でのやり直し、一時ファイルの後始末 |
| `crates/vox-core/src/separation_session.rs` (新) | `Session` の、始める、状態、反映、やめる条件 |
| `crates/vox-core/src/test_doubles/separation.rs` | `FakeSeparator::separate` を動くようにする |
| `crates/vox-app/src/separation_support.rs` (新) | 対応する Windows の判定と理由 |
| `crates/vox-app/src/app/separation_flow.rs` (新) | 対象、押せる条件、待ち、自動と手の開始 |
| `crates/vox-app/src/guide_original_step.rs` (新) | ②-1 の状態と描画 |

---

### Task 1: 結果を反映するコマンド (vox-core)

**Files:** Create `separation_result.rs`、`separation_result_tests.rs`。 Modify `command.rs`、`lib.rs`

**Interfaces — Produces:**

```rust
// command.rs
Command::ApplySeparation { track: TrackId, source: SourceHash, vocals: SourceHash, instrumental: SourceHash }
// separation_result.rs
/// 音源の印の分離元が `original` で、役割が `role` のトラック。
pub fn separated_tracks<'d>(document: &'d Document, registry: &SourceRegistry, original: &SourceHash, role: TrackRole) -> Vec<&'d Track>;
/// 分離で作ったものではないオリジナルボーカルのトラックがあるか。 印のない音源を別に用意したものとする。
pub fn has_prepared_original_vocal(document: &Document, registry: &SourceRegistry) -> bool;
pub(crate) fn apply_separation(document: &Document, registry: &SourceRegistry, track: TrackId, source: SourceHash, vocals: SourceHash, instrumental: SourceHash) -> Option<Document>;
```

**決まり:**
- 組 (`track`, `source`) の、役割 `OriginalMix` のトラックが版にないか、`vocals` か `instrumental` が登録簿になければ `None`
- 役割ごとに (ボーカル、カラオケの順)、前の結果があれば、音源が違うものだけ `source` を替える (ほかの設定は残す)。 なければ `with_track_added` で加え、開始位置を元のトラックと同じにする。 名前は `<名前>（ボーカル）`、`<名前>（カラオケ）`
- `setting_target` は `None`、`clears_alignment_reports` は偽
- 音源だけが替わったトラックが再生で新しい音になることを、テストで確かめる (`playback.rs` の `rebuild` は、音源が違えば前の入力を使わない)

- [ ] **Step 1:** 失敗するテストを書く (`separation_result_tests.rs`)
  - `t1_adds_the_two_tracks_in_order_muted_at_the_same_offset`: 名前 `song`、開始位置 480 のオリジナル音源から、`song（ボーカル）` (`OriginalVocal`) と `song（カラオケ）` (`OriginalKaraoke`) がこの順に末尾へ加わる。 どちらもミュート ON、開始位置 480、音量 0.0、パン 0.0、表示 ON、ソロ OFF
  - `t8_replaces_only_the_source_and_keeps_the_settings`: 名前、音量、パン、フェード、ミュート OFF、ソロ、非表示、開始位置を変えた 2 本で、音源だけが替わる
  - `t8_adds_only_the_missing_one`: ボーカルを消した後は、ボーカルだけが加わり、カラオケは音源が替わる。 逆も確かめる
  - `t8_replaces_every_matching_track`: 同じ印のボーカルが 2 本あれば両方替わる
  - `t8_the_same_result_changes_nothing`: `apply_to` が `None`
  - `t8_a_silent_song_with_one_file_for_both_roles`: ボーカルとカラオケが同じハッシュでも 2 本になり、もう一度適用しても `None`
  - `t8_another_song_is_not_touched`: 別の分離元の印のトラックは同じ `Arc` のまま
  - `t4_a_prepared_vocal_is_not_replaced`: 印のないオリジナルボーカルは変わらず、2 本が加わる
  - `prepared_vocal_is_seen_even_when_muted_hidden_or_missing`: `has_prepared_original_vocal` が真。 印のあるものだけなら偽
  - `a_missing_target_or_source_is_none`: トラックがない、音源が違う、役割が違う、登録がない、の 4 つ
  - `t8_the_replaced_source_is_heard`: 替えた後の再生が新しい音源の音になる (既存の再生のテストの治具を使う)
- [ ] **Step 2:** `cargo test -p vox-core separation_result` で、アサーションで落ちることを確かめる
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo test -p vox-core` が通ることを確かめる
- [ ] **Step 5:** コミット `feat: 分離の結果を 1 回の操作でトラックにするコマンドを足す (#468)`

### Task 2: 分離のジョブとセッション (vox-core)

**Files:** Create `separation_job.rs`、`separation_job_tests.rs`、`separation_session.rs`。 Modify `session.rs`、`job.rs`、`generated_intake.rs`、`process_separator.rs`、`test_doubles/separation.rs`、`lib.rs`、vox-app の `status.rs`、`messages.rs`、`app/project_flow.rs`

**Interfaces — Consumes:** Task 1 の `Command::ApplySeparation`。 `GeneratedIntake::{separation_file, create_folder, place}`、`Session::{generated_intake, accept_placed, active_separation_model, hold_separation_model, report_unusable_model, separation_model_files}`、`ModelFiles::check_before_use(model, &mut dyn FnMut(u64) -> Flow) -> ModelCheck`

**Interfaces — Produces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeparationFailure { ProgramMissing, SourceUnreadable, TooLong, WriteFailed, GpuOnlyModel, Other }
SessionEvent::SeparationFailed { track_name: String, failure: SeparationFailure }

/// 動いている分離 (キャンセルを要求したものは除く。 ドラッグの終わりを待つ結果は含む)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeparationStatus { pub track: TrackId, pub source: SourceHash, pub percent: u8, pub on_cpu_after_gpu: bool }

impl Session {
    pub fn separation_status(&self) -> Option<SeparationStatus>;
    /// 最後に commit した版の、オリジナル音源 `track` の分離を、今使うモデルで始める。 分離が動いているか、
    /// そのトラックがないか、GPU を調べ終わっていなければ始めない。 始める前に分かる失敗は `SeparationFailed` で知らせる。
    pub fn start_separation(&mut self, track: TrackId) -> Option<JobId>;
    pub fn auto_analyzes(&self) -> bool;
}
// process_separator.rs: 一時 WAV の形を決める 1 か所。 上限を超えるかの判定にも使う
pub(crate) fn input_spec(..) // 今の関数を、判定からも使える形にする
```

`FakeSeparator` に足す口 (既存の `answering`、`with_gpu` などはそのまま使え、既定では、決めた短い音の 2 つの WAV を書いて成功する):

```rust
pub enum SeparateStep { Fail(SeparationError), FailAfter(f64, SeparationError), Succeed, SucceedWithoutFiles, Panic }
impl FakeSeparator {
    pub fn plan_separations(&self, steps: impl IntoIterator<Item = SeparateStep>); // 呼ばれた順に使い、なくなれば Succeed
    pub fn hold_separation_at(&self, fraction: f64) -> StopHandle; // 次の分離を、割合を報告した所で止める。 キャンセルでは戻る
    pub fn separations(&self) -> Vec<SeparationCall>; // モデルの識別子、device、origin、input・vocals・instrumental のパス
    pub fn most_running_at_once(&self) -> usize;
}
```

偽物の出力は、本物と同じく分離元のハッシュとモデルの識別子を独自のチャンクに入れる (分離元が違えばハッシュが違う)。

**決まり:**
- 本体の順: 順番の錠 → モデルの検証 → 一時ファイル 3 つの登録とフォルダの作成 → 分離 (要ればやり直し) → ボーカル、カラオケの `place` → 一時ファイルを消して返す
- `start_separation` が、ジョブを作る前に確かめる失敗: PCM がない → `SourceUnreadable`、一時 WAV の大きさが `None` → `TooLong`、`generated_intake()` が `None` → `WriteFailed`。 プロセスは始めない
- 対応: `ProgramMissing` → `ProgramMissing`、`Input` → `SourceUnreadable`、`Output` → `WriteFailed`、配置の `WriteFailed` と `Prepare(CacheWriteFailed)` → `WriteFailed`。 ほか (モデルの検証の `Unreadable`、配置のほかの失敗、panic、スレッドを作れないを含む) は、`runs_on_cpu` が偽のモデルなら `GpuOnlyModel`、真なら `Other`
- やり直すのは、GPU で動かし、`runs_on_cpu` が真で、失敗が `Gpu` か `Other` のとき 1 回だけ。 やり直す前に書きかけの出力を消す。 `on_cpu_after_gpu` を真にする
- 検証が `Removed` か `RemoveFailed` なら、反映の処理で `report_unusable_model` を呼び、`SeparationFailed` は出さない
- 反映: 組が最後に commit した版になければ、`accept_placed` を呼ばずに捨てる。 あれば 2 つを `accept_placed` し、`ApplySeparation` を適用してから、印を手放す。 失敗も、組が今の版にないときは知らせない
- `accept_placed` に `#[must_use]` を付け、もう要らない `expect(dead_code)` を外す
- `JobKind::SeparateVocals` の行は `ボーカルを分離しています: <トラック名> <n>%` (名前は始めた時点のもの)。 `install` のキャンセルの対象に加える
- vox-app の失敗の文は `messages.rs` の `separation_failed_message(track_name: &str, failure: SeparationFailure) -> String`。 6 つの文は f226 の `### モデルと失敗` の表のとおり

- [ ] **Step 1:** 失敗するテストを書く (`separation_job_tests.rs`)。 自動保存を組み込んだ治具 (`autosave_tests::AutosaveRig`) と `SMALL_MODELS` を使う
  - 成功: `t1_the_result_uses_the_name_and_the_offset_at_the_end` (途中で名前と開始位置を変える)、`t7_one_undo_removes_both_and_redo_returns_them`、`t11_saved_and_reopened_without_separating_again` (呼ばれた回数 1、開き直した音が同じ、モデルのフォルダを消した後も同じ)
  - 進み具合: `t5_progress_never_goes_down`、`t9_the_cpu_retry_continues_from_the_reached_progress` (GPU が 0.5 で失敗した時点の値より減らず、CPU の 0.5 で分離の段が 0.75 になる)
  - 一時ファイル: `t6_no_temporary_file_remains` (成功、失敗、キャンセル、panic、出力なしの成功のどの後も `sources\` に `separation-*.wav` がない)、`t6_cleanups_during_the_separation_keep_the_files` (保存、名前を付けて保存、自動保存)、`t6_cleanups_after_new_and_open_keep_the_next_files`
  - キャンセル: `t6_cancel_adds_nothing_and_can_start_again`、`cancelled_and_restarted_never_run_together` (`most_running_at_once() == 1`)、`t6_closing_the_app_stops_the_separation` (`cancel_all_and_wait`)
  - やめる条件: `t7_deleting_the_target_stops`、`t7_undo_keeps_it_and_redo_before_the_end_applies`、`t7_ending_while_undone_applies_nothing`、`t7_a_new_edit_after_undo_stops_it` (`apply` と、ドラッグの commit の両方)、`t7_a_load_finished_after_undo_stops_it`、`t7_replacing_the_project_stops_it` (新規と開く)
  - ドラッグ: `t7_a_result_during_a_drag_is_added_after_the_commit`、`a_held_result_is_dropped_on_replacement`
  - 分離し直し: `t8_the_same_result_makes_no_undo_step_and_no_unsaved_change`、`t8_a_loaded_separated_wav_becomes_the_previous_result` (印が付き、未保存の変更あり、履歴は増えず、トラックは増えない)、`t8_two_silent_songs_do_not_mix`、`t11_separating_again_repairs_a_missing_result` (同じファイルと違うファイル。 保存して開き直しても鳴る)
  - モデルと失敗: `t9_the_distilled_model_runs_on_the_cpu_without_a_usable_gpu` (2,999,999,999 バイトは CPU、3,000,000,000 バイトは GPU)、`t9_gpu_and_other_failures_retry_on_the_cpu`、`t10_failures_that_repeat_on_the_cpu_do_not_retry` (`Usage`、`Input`、`Output`、`Model`、`ProgramMissing`)、`t10_the_full_model_does_not_retry`、`t10_each_error_becomes_its_failure`、`t10_a_broken_model_starts_no_separation` (`SeparationModelBroken` だけが出る)、`t12_the_started_model_is_kept_when_the_selection_changes`、`the_model_in_use_cannot_be_removed`
  - 長さ: `t10_the_length_limit_is_the_wav_limit` (判定の関数に、上限ちょうどのフレーム数と 1 つ多いフレーム数を渡す。 大きな音は作らない)
  - 始める前の失敗: `without_a_session_folder_it_says_write_failed`
  - vox-app: `messages.rs` に 6 つの文の literal のテスト、`status.rs` に行の文のテスト
- [ ] **Step 2:** `cargo test -p vox-core separation_job` で落ちることを確かめる
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo test -p vox-core` と `cargo test -p vox-app status messages` 相当 (名前ごとに分けて実行) が通ることを確かめる
- [ ] **Step 5:** コミット `feat: 分離のジョブと結果の反映を足す (#468)`

### Task 3: 分離に対応する Windows (vox-app)

**Files:** Create `separation_support.rs`。 Modify `separation_models_window.rs`、`app.rs`、`app/menu.rs`、`app/dialogs.rs`、`app_tests/separation_models.rs`

**Interfaces — Produces:**

```rust
/// 押せない理由。
pub const UNSUPPORTED_WINDOWS: &str = "Windows 11 か Windows 10（22H2）で使えます";
pub fn supports_separation(version: Option<WindowsVersion>) -> bool;
impl VoxApp { pub(super) fn separation_supported(&self) -> bool; }
impl SeparationModelsWindow {
    pub fn open(&mut self, session: &mut Session, supported: bool);
    pub fn show(&mut self, ctx, session, enabled: bool, supported: bool) -> Option<String>;
}
```

- [ ] **Step 1:** 失敗するテストを書く
  - `t14_support_follows_the_major_and_the_build` (`separation_support.rs`): (10, 19045) 真、(10, 19044) 偽、(9, 19045) 偽、(10, 22000) 真、(11, 19045) 真、`None` 真
  - `t16_*` (`app_tests/separation_models.rs`): 偽の版 19044 で、開いても `probe_count() == 0`。 ラジオボタン 2 つと `ダウンロード` が押せず、ホバーは理由だけ (モデルの説明も `ダウンロード済みです` も出ない)。 保存した選択が `distilled` でも `full` でも、印と保存した値が変わらない。 `削除` で消せる。 19045 では今までどおり
- [ ] **Step 2:** 落ちることを確かめる。 **Step 3:** 実装する。 対応しないときは、`open` で `start_gpu_probe` を呼ばない
- [ ] **Step 4:** `cargo test -p vox-app separation` が通ることを確かめる
- [ ] **Step 5:** コミット `feat: 分離に対応しない Windows ではモデルを選べないようにする (#468)`

### Task 4: 始める流れと「解析」メニュー (vox-app)

**Files:** Create `app/separation_flow.rs`、`app_tests/vocal_separation.rs`。 Modify `separation_models_window.rs`、`app.rs`、`app/menu.rs`、`app/availability.rs`、`availability.rs`、`app/project_flow.rs`、`app/dialogs.rs`、`app_tests/separation_models.rs`、`app_tests/menu.rs`

**Interfaces — Consumes:** Task 2 の `Session::{start_separation, separation_status, auto_analyzes}`、Task 1 の `has_prepared_original_vocal`、Task 3 の `separation_supported`

**Interfaces — Produces:**

```rust
/// モデルか GPU の調べを待っている分離。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SeparationWait { track: TrackId, source: SourceHash, by_hand: bool, window_shown: bool }
impl VoxApp {
    /// 選んでいるオリジナル音源。 なければ、一覧 (`display_order`) で最も上のオリジナル音源。 最後に commit した版で決める。
    pub(super) fn separation_target(&self) -> Option<&Track>;
    pub(super) fn separation_availability(&self) -> Availability;
    pub(super) fn waits_for_model(&self, track: &Track) -> bool; // 組が同じ待ちがあるか
    pub(super) fn separate_by_hand(&mut self);
    pub(super) fn separate_loaded_track(&mut self, track: TrackId);  // `TrackAdded` で呼ぶ
    pub(super) fn advance_separation_wait(&mut self);                // `after_poll` の後に毎回呼ぶ
}
impl SeparationModelsWindow {
    pub fn open_for_separation(&mut self, session: &mut Session); // 開いていれば最前面に出す
    pub fn is_open(&self) -> bool;
    pub fn close(&mut self);
}
// availability.rs
pub const NO_ORIGINAL: &str = "オリジナル音源を読み込むと使えます";
pub const SEPARATING: &str = "ボーカルの分離が終わると使えます";
```

**待ちの進め方** (上から最初に当てはまるもの):
1. 閉じる処理の最中か、組が最後に commit した版にない → 待つのをやめる。 ウィンドウは閉じない
2. 使うモデルが決まっていて (`active_separation_model`)、ダウンロード済み → 自動の待ちで `has_prepared_original_vocal` なら始めず、そうでなければ `start_separation`。 どちらも待つのをやめ、待つ形で開いたウィンドウを閉じる
3. 使うモデルが決まっていないか、ダウンロード済みでない:
   - ウィンドウをまだ開いていない: ダウンロードが要ると分かれば開く。 分かるのは、使うモデルが決まっているか、選ばれたモデルが CPU でも動く (GPU の調べで替わらない) ときである。 分からない間は、開かずに調べの終わりを待つ
   - ウィンドウを開いた後で、閉じていて、ダウンロードも動いていない → 待つのをやめる。 ただし、使うモデルが決まっておらず (GPU の調べの途中)、画面で選ばれているモデルがダウンロード済みなら、調べの終わりを待つ

- 自動 (`separate_loaded_track`): `auto_analyzes()`、対応する Windows、役割が `OriginalMix`、別に用意したボーカルがない、分離が動いていない、待ちがない (古い待ちを先に 1 で片付ける)、をすべて満たすときだけ待ちを作り、すぐ進める。 待ちを作るときに `refresh_separation_models` と `start_gpu_probe` を呼ぶ
- 手 (`separate_by_hand`): 押せないときと閉じる処理の最中は何もしない。 待ちを今の対象の `by_hand: true` で置き換える。 すでに待ちのウィンドウを開いた後なら、もう一度開いて最前面に出す
- 差し替え (`reset_for_replacement`) で待ちを捨てる
- 押せない理由の順は f226 の `### 手で始める` の 1〜4。 参照切れは `SOURCE_MISSING`
- 「解析」の `ボーカルを分離し直す` は `音符を解析し直す` の下。 `AnalysisAction::SeparateVocals`
- `ModelWaitOutcome` と `take_wait_outcome` を消し、`t11_*` を、ウィンドウの開閉と分離が呼ばれた回数で確かめ直す

- [ ] **Step 1:** 失敗するテストを書く (`app_tests/vocal_separation.rs`。 自動保存を組み込み、`FakeSeparator`、`FakeTransport`、偽の `OsFeatures` を使う)
  - `t2_*`: モデルがあれば読み込みだけで 2 本ができる。 開く、復旧、再リンク、「元に戻す」「やり直す」、ほかの 3 つの役割の読み込みでは `separations()` が空
  - `t3_*`: モデルがなければウィンドウが開き、ダウンロードの成功で始まる。 ダウンロード済みのモデルへの選び直しで始まる。 キャンセルか失敗の後は開いたままで、やり直すと始まる。 閉じるとやめ、後でモデルを入れても始まらない。 ダウンロードの途中で閉じても、終われば始まる。 待つ間の削除、「元に戻す」、新規、開くでは、終わっても始まらない
  - `t4_*`: 別に用意したボーカルがあると始まらない。 分離で作ったものだけなら始まる (2 曲目)。 待ちの間に読み込むと始まらず、ウィンドウは閉じる。 待ちの間に `ボーカルを分離し直す` を押していれば始まる
  - `t5_editing_playback_saving_and_export_work_during_the_separation`
  - `t6_a_second_song_does_not_start_and_can_be_started_later`、`t6_closing_asks_nothing_and_stops`
  - `t7_*`: 続いている間の別の曲のメニューの理由が `ボーカルの分離が終わると使えます`。 取り消した後に別のオリジナル音源を読み込むと、古い分離が止まり、新しい分離が始まる
  - `t10_each_failure_has_its_sentence_in_the_error_window` (6 つの literal)
  - `t12_*`: メニューの位置、理由の順、選んでいるオリジナル音源が対象になる、選び直したモデルが次から使われる、閉じる処理の最中は始まらない
  - `t15_*`: 19044 では、モデルがあってもなくても始まらず、ウィンドウも開かず、トラックはミュートで加わり、外すと鳴る。 メニューの理由は、オリジナル音源がないとき、参照切れのとき、あるときのどれも `Windows 11 か Windows 10（22H2）で使えます`。 19045 では始まる
  - `a_minimized_window_still_starts_the_separation` (`logic_pass` だけを回す)、`a_load_before_the_probe_ends_waits_without_a_window` (保存した選択が `full`。 2 曲目は始まらない)
- [ ] **Step 2:** 落ちることを確かめる。 **Step 3:** 実装する
- [ ] **Step 4:** `cargo test -p vox-app` が通ることを確かめる
- [ ] **Step 5:** コミット `feat: オリジナル音源の読み込みで分離を始める (#468)`

### Task 5: ガイドの ②-1 と参照切れの文 (vox-app)

**Files:** Create `guide_original_step.rs`。 Modify `guide.rs`、`app.rs`、`track_list.rs`、`availability.rs`、`app_tests/vocal_separation.rs`、`app_tests/guide.rs`、`app_tests/disabled_reasons_rest.rs`

**Interfaces — Produces:**

```rust
pub enum OriginalStepState { NoOriginal, RetryingOnCpu { percent: u8 }, Separating { percent: u8 }, Downloading { percent: u8 }, Separated, NotSeparated }
pub struct OriginalStep { pub state: OriginalStepState, pub done: bool, pub load_hint: &'static str, pub separate: Availability }
// GuideStepKind::LoadOriginal、GuideView::original、GuideOutput::{original_load_requested, separation_requested}
// availability.rs
pub const SEPARATED_SOURCE_MISSING: &str = "分離した音声が見つからないか、読み込めません。 「解析」→「ボーカルを分離し直す」で作り直してください";
```

**決まり:**
- 状態は f226 の `### ガイドの ②-1` の表を上から見る。 `Separating` と `Downloading` は、今の対象の組についてのもの。 ほかの曲が動いているときは、前の結果があれば `Separated`、なければ押せないボタンと理由
- 済み: 対象があり、その対象を分離もしておらず待ってもおらず、前の結果か、別に用意したオリジナルボーカルがある
- ホバー: 対応する Windows は `読み込むと、歌声と伴奏に分けます`、しない Windows は `読み込んで聴けます。 歌声と伴奏に分けられるのは、Windows 11 か Windows 10（22H2）です`
- 読み込みのボタン、題、小さい文字、余白、済みの印は、①-1 と同じ部品を使う (新しい見た目を作らない)
- 参照切れのホバー: 音源に印があり、対応する Windows で、分離元の音源を使う `OriginalMix` のトラックが今の版にあるときだけ `SEPARATED_SOURCE_MISSING`。 ほかは今の文
- 同じフレームに複数の読み込みが押されたら、①-1、①-2、②-1 の順に優先する

- [ ] **Step 1:** 失敗するテストを書く: `t12_guide_*` (6 つの状態、理由、済みの印、別の曲が動いているとき、閉じる処理の最中)、`t5_the_same_percent_in_the_status_and_the_guide`、`t9_the_guide_says_it_continues_on_the_cpu` (`GPU で分離できなかったため、CPU で分離しています… <n>%`、キャンセルできる)、`t11_the_missing_hint_*` (印があり分離元がある、分離元のトラックがない、印がない)、`t15_guide_*` (`読み込む…` が押せる、ホバー、ボタンの理由、オリジナル音源がないときはボタンなし、別に用意したボーカルで済み、分離済みのプロジェクトで `歌声と伴奏に分けました` と済み、参照切れは今の文)。 `h7_*` と `p8_*` を、②-1 が使える形に直す
- [ ] **Step 2:** 落ちることを確かめる。 **Step 3:** 実装する。 **Step 4:** `cargo test -p vox-app` が通ることを確かめる
- [ ] **Step 5:** コミット `feat: ガイドの ②-1 からオリジナル音源を読み込んで分離できるようにする (#468)`

### Task 6: 文書

**Files:** Modify `docs/spec.md`、`docs/tech-spec.md`、`docs/tech-stack.md`、`docs/glossary.md`、`docs/design-system.md`、`README.md`、`packaging/readme.txt`、`CHANGELOG.md`

- [ ] **Step 1:** design doc の `### 文書の更新` の f226 の欄と、合意要件 19・20 のための表の箇所 (`docs/release.md` を除く) を、実装に合わせて直す。 f226 の `### 文書` の 2 つも入れる。 `docs/tech-spec.md` では、「今は呼ぶ所がない」などの古い記述、`#### f226 との契約` の `take_wait_outcome`、ジョブの一覧、差し替えでキャンセルするジョブを、今のコードに合わせる
- [ ] **Step 2:** `pwsh scripts/check-adr.ps1` と、`readme.txt` を読むテスト (`cargo test -p vox-app --test license_notices`) が通ることを確かめる
- [ ] **Step 3:** コミット `docs: ボーカルの分離に文書を合わせる (#468)`

### Task 7: 検査と、#512 を待つ残り (検証のみ。 オーケストレーターが行う)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`、`pwsh scripts/update-license-notices.ps1 -Check`
- [ ] 最終のブランチレビュー、PR (下書き)
- [ ] #512 のマージの後: `origin/main` を取り込み、`docs/release.md` の `## 5. 実機での確認` に、分離の確認項目 (本物のモデルをアプリから入れることを含む) と、分離を確かめる Windows 10 は 22H2 とすることを、#512 の記述と重ならないように足す (`implementer`)。 検査をやり直す
- [ ] T13: 展開した配布物で、ユーザーが次を確かめ、合否を決める
  1. 蒸留版 (GPU): オリジナル音源を読み込む → ウィンドウで `ダウンロード` → 2 本のトラックができる → ミュートを外して聴く → 保存 → 開き直して、分離せずに同じ音が鳴る
  2. 本家版 (GPU): `本家版` を選んでダウンロード → 「解析」→「ボーカルを分離し直す」→ 音が替わり、トラックは増えない
  3. 蒸留版 (CPU): GPU を無効にしてアプリを起動し直し、「ボーカルを分離し直す」。 終わったら GPU を有効に戻す
