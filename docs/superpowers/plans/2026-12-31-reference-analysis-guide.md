# 分離との接続とガイドの ②-1 (#493、f229) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** オリジナル音源を読み込むだけで、分離からお手本の音符までが続けてでき、その様子がガイドの ②-1 に出る。

**Architecture:** `Session::apply_separated` が、反映の前後の版を比べて、分離の結果のファイルを使うオリジナルボーカルの違いを求め、前の音源の解析をやめて新しい解析を始める。 vox-app は、②-1 の値 (`OriginalStep`) にお手本の状態を足し、参照切れの理由を `missing_hint` で選ぶ。

**Tech Stack:** Rust、egui。 依存は足さない

**Spec:** [f229](../specs/2026-12-29-f229-reference-analysis-guide.md)、[design doc](../specs/2026-12-29-reference-vocal-analysis-design.md)、Issue #493。 食い違えば f229 と design doc を優先し、報告する。

## Global Constraints

- 画面の文は f229 の literal のまま使う: `お手本を音符に分けています… <n>%`、`お手本の音符数 <N>`、`音符に分ける`、`ボーカルを分離する`、`歌声と伴奏に分けました`。 説明の文とホバーは足さない (押せない理由だけを出す)
- テストの期待値は literal で書き、対象のクレートの本番コードの関数や定数で計算しない。 境界は両側の値で確かめる
- お手本の音符はまとめない。 解析の計算、歌ってみたボーカルの解析、保存形式は変えない
- 分離は `FakeSeparator`、解析は短い合成の音と `GatedEstimator` で動かす。 本物の分離、モデル、通信は使わない。 同期は止める口と `poll` (描画) で取り、時間では待たない。 vox-app で分離を始めるときは、`start_held` のように描画しながら待つ
- キーの差、位置合わせの行、`お手本の音符数` のホバー、音符を直す操作は作らない (後の feature)
- 無関係な整形や移動をしない。 コメントは周りと同じ日本語で短く書く。 識別子は英語
- コミットは `<種別>: <要約> (#493)`。 帰属行は自分のセッションの指定に従う。 プッシュしない
- 作業は worktree の中だけ。 ほかの worktree、ブランチ、プロセスに触れない。 曲名、人の名前、個人のパスを書かない
- ほかのセッションもビルドしているので、重い `cargo` を同時に 2 つ走らせない。 途中は対象のテストだけを動かし、`cargo test --workspace` はタスクの最後に 1 回とする

## Review Focus

- 分離の結果が、前の音源の解析の結果と同じ `poll` で届く: 前の解析の結果が新しい音源のトラックに入らない (Task 1)
- 分離し直した後に「元に戻す」で前の音源に戻し、もう一度分離し直す: 同じ組の解析が動いていれば 2 つ目を始めず、その結果が入る (Task 1)
- 分離し直した後、結果が入る前に保存して開き直す: 新しい音源と前の音符の組で開け、自動では解析し直さない (Task 1)
- 参照切れの分離した音声を、同じ結果の分離で直す: 解析済みなら始めず、未解析なら始める (Task 1)
- ②-1 で別に用意したオリジナルボーカルが使うお手本のとき、分離で作ったほうの解析が動いても、②-1 の行と済みの印は変わらない (Task 2)

## 実装計画で決めること (Issue と f229) への答え

| 項目 | 決定 |
| --- | --- |
| 替わったトラックを呼び出し側に伝える方法 | コマンドの形は変えない。 `separation_result.rs` に `pub(crate) fn separated_vocals(before: &Document, after: &Document, vocals: &SourceHash) -> Vec<SeparatedVocal>` を作り、反映の前後の版を比べる。 `SeparatedVocal { track: TrackId, change: VocalChange }`、`VocalChange::{Added, Replaced { from: SourceHash }, Unchanged}`。 対象は、`after` の役割がオリジナルボーカルで音源が `vocals` のトラック (ドキュメントの順)。 `before` に同じ識別子がなければ `Added`、音源が違えば `Replaced`、同じなら `Unchanged` |
| 前の音源の解析をやめる時点 | 反映の直後、新しい解析を始める前。 `Replaced` ごとに、(トラック、`from`、オリジナルボーカル) の `AnalyzeJob` を `cancel_of` でやめる。 キャンセルの旗が立ったジョブの結果は `handle_done` が捨てる。 `auto_analyze` が切れていても、やめることは行う |
| 解析の開始 | `auto_analyze` が有効なときだけ、`Added` と `Replaced` は解析済みでも、`Unchanged` は未解析のときだけ `launch_analysis` を呼ぶ (参照切れと、同じ組の解析が動いているトラックは、今の確かめで始まらない)。 1 つでも始めたら `cancel_unreachable_analyses` を呼ぶ。 反映の `apply_now` が `false` (変わるトラックがない) でも、この処理は行う |
| ②-1 のお手本の状態 | `guide_original_step.rs` に `pub enum ReferenceStep { NoVocal, Analyzing { percent: u8 }, Analyzed { notes: usize }, NotAnalyzed }` と `fn reference_step(session: &Session) -> ReferenceStep` (対象は `used_reference_vocal`、最後に commit した版)。 `OriginalStep` に `reference: ReferenceStep` と `analyze: Availability` を足す。 音符の数は `cover_vocal_step` と同じ数え方を、共用の関数 `guide::note_count(&VocalAnalysis) -> usize` に出して使う |
| ボタンの操作 | `OriginalStepPressed::analyze`、`GuideOutput::reference_analysis_requested: bool`。 `app.rs` は、閉じる処理の最中でなければ、使うお手本に `Session::start_analysis` を呼ぶ |
| 押せない理由 | `VoxApp::reanalyze_reference_availability()` の中身を `reference_availability(&self, target: Option<&Track>) -> Availability` に出し、メニューは `reference_target()`、②-1 は使うお手本を渡す。 参照切れの理由は `self.missing_hint(&track.source)`。 ②-1 は `.and_quiet(!self.flow.closing)` を重ねる |
| 余白と部品の共用 | 分離の行とお手本の行を、1 つの `status_body_ui` の中に上から並べる (間は `status_body_ui` の `MANUAL_ITEM_GAP`、下の余白は 1 回だけ)。 最初に置くものがボタンのときだけ、上に `MANUAL_ITEM_GAP` を空ける (今の決まり)。 `音符に分ける` は、`show_notes_button` から `pub(crate) fn notes_button(ui: &mut egui::Ui, availability: Availability) -> bool` を出して、①-2 と共用する |
| `済みの印` の「分離」と「ダウンロード待ち」 | 今の f226 の実装と同じく、②-1 の対象の分離と待ち (GPU の調べの待ちを含む) を見る。 オリジナル音源がなければ、見るものはない。 理由は `docs/thoughts/2026-12-31-reference-guide-calls.md` |
| テストの道具 | `FakeSeparator::set_vocals(&self, samples: Vec<f32>)`: 以後の `Succeed` のボーカルの出力を、この値 (どのチャンネルも同じ) に替える。 `GatedEstimator::hold(&self)`: もう一度止める (`released` と `started` を偽に戻す) |

### 直すテスト

自動の開始が有効なまま分離するテストでは、解析の 1 回が履歴に足され、②-1 に行が足される。 次のものを、新しい動きの literal に直す。 期待値を弱めない。 分離だけを見るテストで解析が余計なら、自動の開始を切ってよい。

| 場所 | 変え方 |
| --- | --- |
| `vox-app` の `app_tests/vocal_separation.rs` のうち、分離の後に `undo` するか、履歴やジョブの数を数えるもの (Task 1) | 解析の 1 回を足した回数にする |
| 同じファイルの `t12_guide_*`、`t15_guide_*`、`t5_the_same_percent_...`、`t9_the_guide_...` (Task 2) | お手本の行 (偽物の 4 フレームの声では `お手本の音符数 0`、自動を切れば `音符に分ける`) と、新しい済みの条件に合わせる |
| 同じファイルの `t12_guide_one_result_left_is_enough` (Task 2) | f229 の B-5 の動きに直し、名前も合わせる (T8) |
| `app_tests/guide.rs`、`export.rs`、`rhea_layout.rs`、`rhea_widgets.rs`、`reference_analysis.rs` など、`GuideView` を直に作るか ② を読むもの (Task 2) | 値の形と行に合わせる |

---

### Task 1: 分離の反映から解析を始める (vox-core)

**Files:**
- Modify: `crates/vox-core/src/separation_result.rs`、`crates/vox-core/src/separation_session.rs`、`crates/vox-core/src/session.rs` (`launch_analysis`・`cancel_unreachable_analyses` の可視性と doc コメント)
- Modify: `crates/vox-core/src/test_doubles/separation.rs`、`crates/vox-core/src/test_estimator.rs`
- Create: `crates/vox-core/src/separated_reference_tests.rs` (`lib.rs` に今のテストのモジュールと同じ形で足す)
- Test: `crates/vox-core/src/separation_result_tests.rs`、`crates/vox-app/src/app_tests/vocal_separation.rs` (上の表)
- Modify: `docs/spec.md` (686 行付近の「分離の直後には始まらない」)、`docs/tech-spec.md` (`## ボーカル分離` の 771 行付近の結果の反映、825 行付近の自動の開始)、`docs/glossary.md` (分離の結果の反映の近くに `separated_vocals` の 1 行)

**Interfaces:**
- Produces: 分離の反映の後、`Session::analysis_running`・`analysis_percent` が新しい音源の解析を返す。 `FakeSeparator::set_vocals(&self, samples: Vec<f32>)`、`GatedEstimator::hold(&self)`

- [ ] **Step 1: テストを書く** (`separated_reference_tests.rs`。 `separation_job_tests.rs` の `Harness` を `pub(crate)` にして使い、`auto_analyze: true` と `GatedEstimator` を渡す。 声は `vox_testkit::note_sequence` の 44,100 Hz の 2 つ以上の音符。 1 回目と 2 回目の分離で音符の高さを変え、どちらの結果かを `center.base` で見分ける (期待は literal のセント ± 20))
  - `separation_result_tests.rs` の `separated_vocals_tells_added_replaced_and_unchanged`: `before` にないトラック、音源が替わったトラック (`from` が前の音源)、変わらないトラック、ほかの音源のオリジナルボーカル、`vocals` を使うほかの役割のトラックで、返る列を等しいかで確かめる
  - **T1** `t1_the_analysis_starts_after_the_separation_without_a_cover_vocal`: 分離の後、`JobKind::Analyze` の行が 1 つ出て (歌ってみたボーカルはない)、放すと `song（ボーカル）` に音符が入る。 履歴は、分離と解析で 2 つ増える
  - **T1** `t1_a_separation_that_ends_during_a_drag_starts_the_analysis_after_the_commit`: トランザクションの間は、分離が終わっても解析のジョブが 0。 `commit_transaction` の後に 1 つ動く
  - **T1** `t1_nothing_starts_when_the_automatic_analysis_is_off`: `auto_analyze: false` では、分離しても解析のジョブが 0
  - **T2** `t2_the_first_undo_removes_the_notes_and_the_second_the_tracks`: `undo` 1 回で 3 本のままお手本の解析結果だけが `None`、2 回で 1 本。 どちらの後も解析のジョブが増えない。 `redo` 2 回で戻り、やはり増えない
  - **T3** `t3_separating_again_keeps_the_old_notes_until_the_new_result`: 2 回目の分離の後、放すまでは解析結果が前と等しく (`VocalAnalysis` の等価)、放すと新しい高さになる。 1 つのフレーズの音符の `center.manual` を 6100.0 にしておくと、そのフレーズが放した後も等しく残る (フレーズが 2 つ以上になる声を使う)
  - **T3** `t3_every_replaced_track_is_analyzed_and_a_prepared_one_is_not`: 前の結果の音源を使うオリジナルボーカルが 2 本と、別に用意した 1 本 (解析済み) で分離し直すと、2 本の解析だけが始まり、2 本とも新しい高さになる。 用意したものの解析結果は前と等しい
  - **T4** `t4_the_analysis_of_the_replaced_source_is_dropped`: 1 回目の解析を止めたまま 2 回目の分離が終わると、動いている解析は新しい音源の 1 つだけで、放すと新しい高さだけが入り、履歴は解析の分が 1 つだけ増える。 1 回目の解析が終わって結果が届いたまま `poll` していない場合も同じ (届いた結果が分離の反映より後に処理される順を、`set_late` か `delivered_count` で作る。 作れなければ、作れない理由を報告する)
  - **T4** `t4_undo_during_the_new_analysis_keeps_it_and_redo_before_the_end_applies_it`: 新しい解析の途中で `undo` すると、ジョブは残り、`redo` してから放すと新しい高さが入る
  - **T4** `t4_ending_while_undone_drops_it_and_redo_leaves_the_new_source_with_the_old_notes`: `undo` したまま放すと前の音源と前の音符のまま、その後の `redo` で新しい音源と前の音符。 `can_start_analysis` が真で、`start_analysis` で新しい高さが入る
  - **T4** `t4_an_edit_after_undo_drops_the_new_result`: `undo` の後にトラック名を変えてから放すと、結果は入らず `can_redo` が偽
  - **T4** `t4_a_cancelled_or_failed_new_analysis_keeps_the_old_notes`: キャンセルと `set_panic(true)` の 2 つで、前の音符が残り、失敗では `AnalysisFailed { role: OriginalVocal, .. }` が 1 つ出て、キャンセルでは出来事がなく、どちらも `start_analysis` でやり直せる
  - **T4** `t4_the_same_result_starts_only_an_unanalyzed_track`: 同じ結果の分離し直しで、解析済みなら解析のジョブが増えず、`undo` で未解析に戻してからなら 1 つ増える。 参照切れにした結果 (`t11_separating_again_repairs_a_missing_result` の作り方) でも、解析済みと未解析の両方で同じ
  - `separating_again_after_undo_joins_the_running_analysis` (Review Focus): 2 回目の解析の途中で `undo` し、もう一度同じ結果の分離をすると、解析のジョブは 1 つのままで、放すと新しい高さが入る
  - `the_new_source_and_the_old_notes_can_be_saved_and_reopened` (Review Focus): 2 回目の解析を止めたまま保存し、自動の解析を有効にした別のセッションで開くと、新しい音源と前の音符で開き、解析のジョブが 0
- [ ] **Step 2: スタブ (`separated_vocals` が空の列) で、`cargo test -p vox-core separated` の新しいテストが正しい理由で失敗することを見る**
- [ ] **Step 3: 上の決定の表のとおりに実装する。** `apply_separated`、`start_analysis`、`apply_now` の doc コメントも合わせる
- [ ] **Step 4: 文書を直す。** `docs/spec.md` の 686 行付近は、分離の結果で加わったか音源が替わったオリジナルボーカルを、解析済みでも自動で解析すること、変わらなかったものは未解析なら始めること、結果が入るまで前の音符が残ること、別に用意したものは解析し直さないこと、キャンセルと失敗では前の音符が残ること、分離と解析は別の 1 回の「元に戻す」であることに置き換える。 `docs/tech-spec.md` は 771 行付近と 825 行付近に、`separated_vocals`、前の音源の解析をやめる時点、始める条件、「元に戻す」で外れた解析の扱いを書き、「分離の結果では始めない」とする文を直す
- [ ] **Step 5: 期待が変わったほかのテストを直し、`cargo test --workspace`、`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` を通す**
- [ ] **Step 6: コミットする** (`feat: 分離の結果からお手本の解析を自動で始める (#493)`)

### Task 2: ガイドの ②-1 と参照切れの理由 (vox-app)

**Files:**
- Modify: `crates/vox-app/src/guide_original_step.rs`、`crates/vox-app/src/guide.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/separation_flow.rs`、`crates/vox-app/src/app/availability.rs`
- Create: `crates/vox-app/src/app_tests/reference_guide.rs` (`app_tests.rs` に足す)
- Test: 上の「直すテスト」の Task 2 の行
- Modify: `docs/spec.md` (75〜96 行付近の参照切れの理由、584 行の段階の表、664〜671 行付近の ②-1 と済みの印、709 行付近の対応しない Windows、924 行付近の参照切れの文)、`docs/tech-spec.md` (776 行と 1004 行付近)、`docs/glossary.md` (354 行と 357 行付近、新しい行「②-1 のお手本の状態」)

**Interfaces:**
- Consumes: Task 1 の自動の開始、`FakeSeparator::set_vocals`、`GatedEstimator::hold`
- Produces: `ReferenceStep`、`OriginalStep { state, done, load_hint, separate, reference, analyze }`、`GuideOutput::reference_analysis_requested`

**変える所:**

- `OriginalStepState::Separated` は、対象の前の結果のオリジナルボーカルがあるときだけにする
- `done` は、`reference` が `Analyzed` で、対象の分離が動いておらず、対象が待っていないとき。 対象 (オリジナル音源) がなくても `Analyzed` なら真
- お手本の行は、オリジナル音源がなくても出す
- `docs/spec.md` の 584 行は「原曲とのキーの差の判定はまだない」だけを残す

- [ ] **Step 1: テストを書く** (`reference_guide.rs`。 `vocal_separation.rs` の `Setup`・`Scene`・`original_step`・`done_count` を `pub(super)` にして使う。 `Setup` に推定器を渡す口を足す)
  - **T5** `t5_the_reference_line_follows_the_state`: 分離の途中は分離の行だけ。 分離が終わって解析を止めている間は [`読み込む…`、`歌声と伴奏に分けました`、`お手本を音符に分けています… 10%`] で、`<n>` がステータス表示の `解析しています: song（ボーカル） 10%` と同じ。 放すと 3 行目が `お手本の音符数 2`。 音符 1 つを `muted` にしても 2 のまま。 解析を `undo` すると `音符に分ける`
  - **T5** `t5_the_percent_never_goes_down_and_matches_the_status`: 解析の途中 (`GatedEstimator` で止めた所と、放した後の各描画) で、②-1 の値がステータス表示の値と等しく、減らない
  - **T5** `t5_an_analysis_with_old_notes_shows_the_progress`: 解析済みで解析し直すと、進み具合の行に替わる。 キャンセルすると前の数に戻る
  - **T5** `t5_zero_notes_are_shown_as_zero`: 偽物の 4 フレームの声で `お手本の音符数 0`、済みの印は 1
  - **T6** `t6_the_line_is_about_the_used_reference_whatever_is_selected`: 分離で作った 1 本 (音符 2) で `2`。 用意したもの (音符 3) を読み込むと `3`。 どの行を選んでも `3`。 用意したものを消すと `2`
  - **T6** `t6_the_line_is_shown_without_an_original_mix`: オリジナル音源なしで用意したものだけだと [`読み込む…`、`お手本の音符数 2`]、済みの印は 1。 オリジナルボーカルが 0 本なら [`読み込む…`]、0
  - **T7** `t7_the_done_mark_needs_the_notes_and_nothing_running`: 済みの印が、未解析 0、解析中 0、解析済み 1、解析済みで対象の分離中 0、ダウンロード待ち 0、使うお手本を解析し直す間 0、使わないオリジナルボーカルを解析する間 1 (行も変わらない)
  - **T7** `t7_the_button_analyzes_the_used_reference_whatever_is_selected`: 自動を切り、使わないほうのオリジナルボーカルを選んで `音符に分ける` を押すと、使うお手本だけに音符が入る。 押した後は進み具合の行になる
  - **T7** `t7_the_button_is_disabled_while_closing`: 閉じる処理の最中は無効で理由がなく、押しても解析のジョブが 0
  - **T7** `t7_a_missing_reference_has_the_reason_of_its_source`: ②-1 の `音符に分ける` とメニューの `お手本の音符を解析し直す` の両方で、次の理由を literal で確かめる。 分離した音声が参照切れで、分離元があり、対応する Windows なら `分離した音声が見つからないか、読み込めません。 「解析」→「ボーカルを分離し直す」で作り直してください`。 分離元のトラックを消した後、対応しない Windows (19044)、別に用意したものの参照切れの 3 つは `音源が見つからないか、読み込めません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください`。 解析は未解析のまま保存しておく
  - **T8** `t8_deleting_only_the_separated_vocal_offers_the_separation_again`: ボーカルだけを消すと [`読み込む…`、`ボーカルを分離する`] で済みの印は 0。 `undo` で完了の文に戻る。 もう一度消してボタンを押すと、オリジナルボーカルだけが加わって 3 本になり、カラオケの識別子は同じ。 カラオケだけを消したときは完了の文のまま
- [ ] **Step 2: スタブ (`reference_step` が `NoVocal`) で、新しいテストが正しい理由で失敗することを見る**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 文書を直す**
- [ ] **Step 5: 「直すテスト」を直し、`cargo test --workspace`、`cargo fmt --all`、clippy を通す**
- [ ] **Step 6: コミットする** (`feat: ガイドの ②-1 にお手本の音符の状態を出す (#493)`)

### Task 3: 検証 (ファイルは変えない)

- [ ] 規約の手順 4 の 4 つの検査と、`pwsh scripts/update-license-notices.ps1 -Check` をオーケストレーターが実行する
