# f052 音高の変更 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 選んだ音符の中心音高を、ドラッグ・キー・右クリックメニューで変えられるようにし、ドラッグの間も音と表示が追いつくようにする (Issue #108)。

**Architecture:**
- vox-core にコマンド `SetNoteCenters`・`ResetNoteCenters` を加え、再生のレンダリング待ちの規則を「切り替えの単位ごとに、できた順に鳴らす」形に改める。
- vox-app は、動かす量の計算を egui の型を持たない純粋な関数 (`pitch_move.rs`) に切り出す。 そのうえで、既存の `NoteSelectTool` に音符の本体のドラッグを加え、`ShortcutTable` に矢印キーを、右クリックで開く音符のメニューと「詳細」の「音符」の欄を加える。
- ピッチカーブは、編集値を持つフレーズだけを目標のピッチカーブで描く。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest 0.38

**Spec:**
- feature doc: [docs/superpowers/specs/2026-12-12-f052-pitch-move.md](../specs/2026-12-12-f052-pitch-move.md)
- design doc: [docs/superpowers/specs/2026-12-12-phase2-manual-editing-design.md](../specs/2026-12-12-phase2-manual-editing-design.md)

## Global Constraints

- **期待値:** テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは、境界の両側の値で確かめる。
- **既存のテスト:** 期待値 (literal) を変えない。 例外は、下の「意図した変更で期待値を変えるテスト」の表に挙げたテストだけ。
  - ヌルテスト N1〜N5 (`crates/vox-core/src/null_tests.rs`) も含む。
  - 表にないテストの期待値を変える必要が出たら、実装を止めてオーケストレーターに報告する。
- **範囲外:** feature doc の `## 範囲外` には手を付けない。
  - 開始位置・長さの変更、拍へのスナップ、ガイド ①-4 の切り替え (f056)、「音符を解析値に戻す」
  - f053〜f055 の項目 (分割・結合・無音化・描いたカーブ)
  - Phase 4 のオニオンスキン
- **依存:** 依存ライブラリを加えない。
- **vox-app の依存:** vox-app は vox-core だけに依存する (docs/tech-spec.md)。 vox-render の関数は vox-core の再公開を通して使う。
- **画面の文言:** feature doc のとおりにする。「半音に合わせる」「音符」「音高を元に戻す」。
- **名前:** コードの識別子は英語にする。 新しい名前は docs/glossary.md の行と一致させる。
- **コミットメッセージ:**
  - 形は `<種別>: <要約>` で、要約は日本語で書く。
  - #108 を閉じるキーワード (`Closes`・`Fixes`) を書かない。
  - 帰属行は、コミットするエージェント自身のセッションの指定に従う。

## Review Focus

1. **ドラッグ中のドキュメントの差し替え (新規・開く・復旧):** `cancel_tools(Discard)` で、押す前の選択を書き戻さない。 書き戻すと、差し替えの前の選択が復活する。 Task 5 のテストで確かめる。
2. **ドラッグの途中で Alt を押す・離す:** その後の動きから、スナップが切り替わる。 押下のときの修飾キーだけでなく、今の Alt を動きのたびに読む。 Task 5 の PM4 で確かめる。
3. **トランザクションの最中の矢印キーと「音高を元に戻す」:** ドラッグ中は何もしない。 `Session::apply` に溜めると、離した後に予期しない段が積まれる。 Task 6 で確かめる。
4. **新旧の版が混ざった列:** 隙間も重なりもなく、音源の全体を覆う。 のりしろがずれる単位も同じ。 Task 2 の PM16 で確かめる。
5. **古い番号の版のジョブの結果:** Undo の後に届いても、すでに新しい版にした単位へは使わない。 Task 2 の PM12・PM13 で確かめる。

## 実装計画で決めること への回答

| 項目 (feature doc / Issue) | 決定 |
| --- | --- |
| `SetNoteCenters`・`ResetNoteCenters` のフィールドと `setting_target` | `SetNoteCenters { track: TrackId, centers: Vec<(NoteId, Cents)> }` と `ResetNoteCenters { track: TrackId, notes: Vec<NoteId> }` にする。 `setting_target` は、`SetNoteCenters` を `Some(*track)` の側、`ResetNoteCenters` を `None` の側に置く (トランザクションで受けない) |
| 半音の位置のちょうど中間の丸め | 上へ丸める (`f64::round`。 音高のセントは正なので、0 から遠い方 = 上)。 押した時点の有効値が 6000 のとき、マウスの差が +49 なら 0、+50 なら +100、+51 なら +100、-49・-50 なら 0、-51 なら -100 |
| 音符のドラッグの `EditTool` と、範囲のドラッグとの振り分け | 既存の `NoteSelectTool` に統合する。 `on_press` で決める `pressed_on` が `Some` なら音符のドラッグ (距離は垂直の差の絶対値、`uses_transaction` は真、閾値は `DRAG_THRESHOLD_PX` = 4)、`None` なら今の範囲のドラッグ (変えない)。 取り消し・フォーカス喪失・差し替えを 1 か所で扱えるため、別のツールに分けない |
| 右クリックメニューの部品とショートカットの表記 | vox-app の入力処理 (`input_event`) で `PointerButton::Secondary` の押下を拾い、当たり判定と選択の変更をする。 開いた位置は `VoxApp` の `note_menu: Option<Pos2>` に持ち、`egui::Popup` (`PopupKind::Menu`、外のクリックで閉じる) で描く。 項目は `menu_items::item` で描く。「音高を元に戻す」にはキーがないので、表記を出さない |
| 「詳細」の「音符」の欄の見た目 | インスペクターの下に、区切りの線、見出し「音符」、チェックボックス「半音に合わせる」を並べる。 余白はインスペクターの `PADDING` とそろえる。 設定は選択に結びつかないので、トラックや音符を選んでいないときも同じように出す |
| 目標のピッチカーブの関数を vox-app から呼ぶ経路と、毎回求めるか | `crates/vox-core/src/lib.rs` に `pub use vox_render::target_pitch_curve;` を足す。 描くたびに、表示範囲に重なり、`has_render_edit` を持つ音符を含むフレーズだけ求める (覚えておかない)。 重さが問題になったら別の Issue にする |
| 切り替えの単位、単位ごとの版の持ち方、判定の置き場所 | 下の Task 2 の Interfaces のとおり、すべて vox-core の `Playback`・`SegmentPlanner` の側に持ち、vox-engine の型 (`PlaybackSegment`・`TrackPlayback`) は変えない |
| 各検証項目を確かめる手段・期待値・置き場所 | 下の「検証項目の確かめ方」の表のとおり。 すべて `cargo test` で確かめる |

### 検証項目の確かめ方

| ID | 手段とテストの置き場所 | Task |
| --- | --- | --- |
| PM1・PM2 | `crates/vox-core/src/command.rs` の `mod tests` | 1 |
| PM11・PM12・PM13・PM16 | `crates/vox-core/src/render_playback_tests.rs` (`Rig`) | 2 |
| PM5・PM7 の境界 (動かせる量・半音・丸め) | `crates/vox-app/src/pitch_move.rs` の単体テスト | 3 |
| PM9 | `crates/vox-app/src/app_tests/pitch_move.rs` | 4 |
| PM3〜PM6 | `crates/vox-app/src/app_tests/pitch_move.rs` | 5 |
| PM7 | `crates/vox-app/src/app_tests/pitch_move.rs` | 6 |
| PM8 | `crates/vox-app/src/app_tests/pitch_move.rs` | 7 |
| PM10 | `crates/vox-app/src/app_tests/vocal_editor.rs` (`curve_paths`) | 8 |
| PM14 | `cargo test --workspace` (各 Task の最後と完了検証) | 全 |
| PM15 | 文書の差分の確認 (レビュー) | 9 |

### 意図した変更で期待値を変えるテスト

feature doc の `### 以前の feature からの意図した変更` の表の、各行に当たるテストを挙げる。

| feature doc の行 | テスト (ファイル:行は計画を書いた時点) | 改め方 |
| --- | --- | --- |
| 1 行目 (待ちの規則) | `s5_the_previous_list_plays_until_rendering_finishes` (`crates/vox-core/src/render_playback_tests.rs:1105`) のうち、`:1161-1201` の版 3・版 4 の場面 | 版 3 のジョブが動いている間は版 4 のジョブが出ない (`started()` は 3 のまま)。 版 3 が完了すると B は版 3 の出力になる。 続けて版 4 のジョブが出て、完了すると版 4 の出力になる。 最後に版 4 の結果になる期待値は変えない |
| 1 行目 (同じ範囲に重なるジョブを出さない) | `one_worker_thread_renders_one_job_at_a_time` (`:1288`) と `two_worker_threads_render_two_jobs_at_once` (`:1312`)、補助 `show_two_versions_and_wait` (`:1272`) | 同じフレーズ B の 2 つの版でなく、A と B の 2 つのフレーズを同じ版で変える形に改める。 スレッドの数の期待値 (1 スレッドなら 1 つずつ、2 スレッドなら同時に 2 つ) は変えない |
| 1 行目 (トラック単位で待つこと) | トラック単位で待つことだけを確かめる専用のテストはない。 この規則を確かめているのは上の S5 だけ | 上の S5 の改めに含める |
| 2 行目 (ピッチカーブ) | `e5_the_curve_follows_the_voiced_f0_and_breaks_at_the_other_frames` (`crates/vox-app/src/app_tests/vocal_editor.rs:688`) と `e5_a_dense_zoomed_out_curve_keeps_the_peaks_and_valleys_within_one_pixel` (`:726`) | 入力に編集値がないので、期待値は変えない。 編集値を持つ入力は、PM10 の新しいテストで確かめる |

### #107 (f051) からの持ち越しで本 Issue が扱うもの

- **「すべての音符を選択」の有効の判定と Ctrl+A を、同じ版に合わせる。**
  - 今は、メニューの有効の判定 (`target_has_notes`) が確定した版 (`committed_document`) を読み、実行と Ctrl+A は仮の版 (`document`) を読んでいる。
  - 本 Issue でドラッグのトランザクションが加わると、この食い違いがドラッグの間に表に出る。
  - `target_has_notes` も `session.document()` を読むように改める (Task 6)。
- **`Shortcut::in_menu` の説明のコメントの誤記を直す。**
  - 今は「Ctrl+Z の「やり直す」の 2 行目」と書いてある。 正しくは「Ctrl+Shift+Z の「やり直す」の行は付けない」(Task 6。 本 Issue で同じ表を改めるため)。
- **ポップアップが開いているときの Esc:**
  - f051 の規則 (docs/thoughts/2026-12-13-f051-vocal-editor-keys.md の 2) が、音符のメニューでも効くことを Task 7 のテストで確かめる。
  - f051 の feature doc の文言は、本 Issue では変えない。

---

### Task 1: vox-core の音符のコマンド (PM1・PM2) と、目標のピッチカーブの再公開

**Files:**
- Modify: `crates/vox-core/src/command.rs` (`Command`・`setting_target`・`apply_to`、`mod tests`)
- Modify: `crates/vox-core/src/lib.rs` (`pub use vox_render::target_pitch_curve;`)

**Interfaces:**
- Produces:
  - `Command::SetNoteCenters { track: TrackId, centers: Vec<(NoteId, Cents)> }`
  - `Command::ResetNoteCenters { track: TrackId, notes: Vec<NoteId> }`
  - `vox_core::target_pitch_curve(phrase: &Phrase, frames: &AnalysisFrames) -> Vec<Option<Cents>>`

- [ ] **Step 1: 失敗するテストを書く (PM1・PM2)**

  `vocal_setup` と `apply_analysis` を使い、歌ってみたボーカルに次の 3 音符を入れる。
  - フレーズ P1: 音符 1 と 2。 中心音高の `base` は 6000 と 6200
  - フレーズ P2: 音符 3。 `base` は 6400

  テスト:
  - `pm1_the_center_is_kept_within_1200_cents_and_clamped_beyond`:
    - 音符 1 に 7200 を与えると、`manual` は `Some(Cents(7200.0))` になる。 7201 なら `Some(Cents(7200.0))`。
    - 4800 なら `Some(Cents(4800.0))`。 4799 なら `Some(Cents(4800.0))`。
  - `pm1_a_non_finite_value_an_unknown_note_or_track_changes_nothing`:
    - 次のどれでも `apply_to` が `None` を返す。
      - `f64::NAN` を 1 つ含む `centers` (ほかの値が正しくても)
      - `f64::INFINITY`
      - ない音符の識別子 `NoteId(99)`
      - ないトラック
      - カラオケのトラック
      - 解析結果のない歌ってみたボーカル
  - `pm1_the_same_value_is_none`: 「値が変わらない」は、適用の後の `center.manual` を前と比べて決める。
    - 音符 1 に 7000 を与えた後、もう一度 7000 を与えると `None`。
    - `manual` が `None` の音符 1 に `base` と同じ 6000 を与えると、`manual` が `Some(Cents(6000.0))` になる (`None` を返さない)。
  - `pm1_only_the_changed_phrase_gets_a_new_arc`:
    - 音符 3 だけを変えると、P1 の `Arc` は前の版と `Arc::ptr_eq`、P2 は ptr_eq でない。
    - ほかのトラックの `Arc<Track>` は ptr_eq。
  - `pm1_negative_zero_is_stored_as_zero`: `base` が 0 の音符に `-0.0` を与えると、`manual` の値の `is_sign_positive()` が真。
  - `pm1_set_note_centers_is_accepted_by_a_transaction`:
    - `Session` で `begin_transaction` → `update_transaction(SetNoteCenters)` の後、`document()` の音符 1 の `manual` が `Some(Cents(6500.0))`、`committed_document()` は `None`。
    - `update_transaction(ResetNoteCenters)` は `document()` を変えない。
  - `pm2_reset_clears_only_the_notes_with_manual`:
    - 音符 1 と 3 に `manual` を持たせ、`ResetNoteCenters { notes: [1, 2, 3] }` で 1 と 3 が `None` になり、P1 と P2 が新しい `Arc` になる。
    - どの音符も `manual` を持たないときは `None`。
  - 既存の全コマンドを列挙するテスト (`h13_a_every_setting_command_for_an_unknown_track_is_none` など) に新しいコマンドを足すのは、そのテストの期待値の形を変えない場合に限る。

- [ ] **Step 2: テストを実行し、失敗を確かめる**

  Run: `cargo test -p vox-core command::tests::pm`
  Expected: コンパイルエラー (`SetNoteCenters` がない)

- [ ] **Step 3: 実装する**
  - 判定: 対象トラックが `TrackRole::CoverVocal` で、かつ `analysis` が `Some`。 先に全部の値と識別子を検査し、どれかが不正なら `None` を返す。
  - 値は `normalize_zero(value.clamp(base - 1200.0, base + 1200.0))` にする。
  - `analysis.phrases` を複製し、変わった音符を含むフレーズだけ `Arc::new(Phrase::new(..).expect(..))` に替える。 1 つも変わらなければ `None` を返す。
  - `lib.rs` に再公開を足す。

- [ ] **Step 4: テストを実行し、通ることを確かめる**

  Run: `cargo test -p vox-core`
  Expected: PASS

- [ ] **Step 5: コミットする**

  `feat: 音符の中心音高を変えるコマンドと元に戻すコマンドを加える`

### Task 2: 編集中の再生の追従 (PM11・PM12・PM13・PM16)

**Files:**
- Modify: `crates/vox-core/src/playback.rs`
- Modify: `crates/vox-core/src/segment_planner.rs`
- Modify: `crates/vox-core/src/render_jobs.rs`
- Test: `crates/vox-core/src/render_playback_tests.rs`

**Interfaces:**
- Consumes: Task 1 の `SetNoteCenters`・`ResetNoteCenters` (PM11・PM13 で `Session::apply` / `undo` / `redo` を通す)
- Produces: 公開の型・関数は変えない (vox-core の内部の変更)。 決めたことは次のとおり。
  - **再生の版番号:**
    - `Playback` に `playback_version: u64` を持ち、`Playback::document_changed` の先頭で 1 増やす。
    - コマンド・トランザクション・`discard_transaction`・Undo/Redo・差し替えは、すべてここを通る。 `refresh` では増やさない。
  - **ジョブ:**
    - `RenderRequest` と `RenderDone` に `version: u64` を持たせる。
    - `RenderJobs` の動いているジョブは、キーごとに `(SourceRange, u64)` を持つ。
    - `RenderJobs::overlaps_in_flight(range: &SourceRange) -> bool` で、範囲の重なり (端が接するだけは重なりでない) を判定する。
    - (実装で改めた点) タスクレビューを受けて `overlaps_in_flight(source, range)` に改め、同じ音源のジョブとだけ比べる。 また、置き場の要素は版 0 ではなく、その計画の版と置き場の印を持つ。 理由は docs/thoughts/2026-12-14-f052-switch-unit-implementation.md
  - **要素の版:**
    - `SegmentPlanner` は、トラックごとに、鳴らしている列の要素と同じ並びの版の列 (`Vec<u64>`) を持つ (`HashMap<TrackId, Vec<u64>>`)。
    - `Source` の要素の版は、その列を作った版番号とする。
  - **切り替えの単位:**
    - 鳴らしている列と、ある版の計画の両方で要素の境になる位置で区切る。
    - 関数 `fn switch_units(current: &[SourceRange], planned: &[SourceRange]) -> Vec<SourceRange>` (純粋な関数) で求める。
  - **判定の置き場所:**
    - 「版が変わったとき」は `Playback::rebuild` → `SegmentPlanner::plan_track` で行う。
    - 「ジョブが終わったとき」は `SegmentPlanner::poll_renders` で、終わったジョブの版を記録し、`Playback::refresh` で行う。 V = そのジョブの版、続けて V = 最新の版の順にする。
    - 判定の後、最新の版の待ちのうち、重なるジョブが動いていないもののジョブを出す。

- [ ] **Step 1: テスト用のレンダラーを用意する**

  `PhraseGatedRenderer` を作る。 入力のフレーズの最初の音符の中心音高の有効値 (`Cents`) ごとに門を選び、完了を止める。 `SequencedRenderer` と同じ形にし、門は値で引く。

- [ ] **Step 2: 失敗するテストを書く**

  場面は `Rig` の A・B・C、`raise(id, cents)` で作る。

  - `pm12_versions_made_while_a_job_runs_do_not_start_jobs_for_that_phrase`:
    - B の版 V1 (+100) のジョブを止める。 V2〜V5 (+200〜+500) を `show` しても、`started()` は 1 のまま。
    - V1 の門を開けると、B の区間が V1 の出力になる (`rig.direct` で求めた V1 の B と一致)。
    - 続けて `started()` が 2 になり、V5 のジョブが出る。 完了すると V5 の出力になる。
  - `pm12_returning_to_a_version_ready_from_cache_switches_at_once`:
    - V1 (+100) を完了させてキャッシュに入れる。
    - V2 (+200) のジョブを止めた状態で V1 と同じ内容の版を `show` すると、`poll` の 1 回で B が V1 の出力になる。
    - その後 V2 の門を開けても、B は V1 の出力のまま。
  - `pm13_undo_to_a_rendered_version_while_a_newer_job_runs`:
    - `Session::apply(SetNoteCenters)` で B を +100 にして完了させる。
    - もう一度 +200 にしてジョブを止め、`undo` すると、すぐ +100 の出力に戻る。
    - +200 の門を開けても替わらない。 `redo` すると +200 の出力になる (キャッシュにある)。
  - `pm16_two_phrases_switch_in_the_order_their_jobs_finish`:
    - A と B を同じ版で変え、B だけ門を開けると、B だけが新しい出力、A は前の出力。
    - A の門を開けると A も替わる。
  - `pm16_a_unit_whose_margin_shifted_switches_only_when_complete`:
    - B のりしろが C の編集で変わる配置 (C の範囲が B に近づく) で、ずれた範囲がそろうまで替わらない。
    - そろったら一度に替わる。
    - どの時点でも、列の要素が隙間も重なりもなく `0..音源の長さ` を覆う。 `rig.column()` の範囲を並べて確かめる。
  - `pm16_a_unit_playing_a_newer_version_is_not_replaced_by_an_older_job`:
    - のりしろがずれて B と C が 1 つの単位にまとまる配置で、C だけが新しい版 V3 の出力を鳴らしている。
    - そこへ版 V2 のジョブが完了しても、その単位は替わらない。
  - `pm11_only_the_edited_phrase_differs_and_reset_restores_the_source`:
    - `Session::apply` で B を +100 にすると、B の区間はレンダリングの結果で、A・C の区間は元の音とビット単位で同じになる (`null_tests::assert_bit_identical`)。
    - `ResetNoteCenters` の後は、全体が元の音とビット単位で同じになる。
  - 表の 3 つの既存テストを、上の「意図した変更で期待値を変えるテスト」のとおりに改める。

- [ ] **Step 3: テストを実行し、失敗を確かめる**

  Run: `cargo test -p vox-core render_playback_tests`
  Expected: 新しいテストと改めたテストが FAIL

- [ ] **Step 4: 実装する (上の Interfaces のとおり)**

  - f048 の規則 (係数、開始位置補正・フェード、直前の列のないトラック、差し替え、失敗の扱い) は変えない。
  - `segment_planner.rs` のトラック単位で待つ行 (`if waiting && let Some(prior) = prior { return Some(Arc::clone(prior)); }`) は、単位ごとの判定に置き換える。

- [ ] **Step 5: テストを実行し、通ることを確かめる**

  Run: `cargo test --workspace`
  Expected: PASS。 ヌルテストと、表にないテストの期待値は変えない。

- [ ] **Step 6: コミットする**

  `feat: レンダリング待ちを、変わったフレーズごとにできた順に鳴らす形にする`

### Task 3: 動かす量の計算 (vox-app の純粋な関数)

**Files:**
- Create: `crates/vox-app/src/pitch_move.rs` (`main.rs` に `mod pitch_move;`)

**Interfaces:**
- Produces:
  - `pub struct MoveRange { pub low: f64, pub high: f64 }`
    - 動かせる量 (セントの差) の範囲。
  - `pub fn move_range(notes: &[(f64, f64)]) -> MoveRange`
    - 引数は `(base, start)` の列。 各音符の `[base - 1200 - start, base + 1200 - start]` の共通部分を返す。
  - `pub fn snapped_drag_amount(grabbed_start: f64, mouse_diff: f64, range: MoveRange) -> Option<f64>`
    - 範囲に入る半音の位置 (100 の整数倍) のうち、`grabbed_start + mouse_diff` に最も近い位置から `grabbed_start` を引いた量を返す。 中間では上へ丸める。
    - 範囲に入る位置がなければ `None`。
  - `pub fn free_amount(mouse_diff: f64, range: MoveRange) -> f64`
    - 範囲に収めた量を返す。
  - `pub fn next_semitone_amount(reference: f64, up: bool, range: MoveRange) -> Option<f64>`
    - 今の値より上 (下) で最も近い半音の位置への量を返す。 範囲の外なら `None`。
  - `pub fn clamped_step(step: f64, range: MoveRange) -> f64`
    - 100 セント・10 セントの動きを、範囲に収める。

- [ ] **Step 1: 失敗するテストを書く (literal)**

  - **`move_range`**
    - `[(6000, 6000)]` → `low = -1200, high = 1200`
    - `[(6000, 6000), (6400, 7550)]` → `low = -1200, high = 50`
  - **`snapped_drag_amount`** (`grabbed_start` = 6000、範囲 ±1200)
    - マウスの差 49 → `Some(0)`、50 → `Some(100)`、51 → `Some(100)`
    - -49 → `Some(0)`、-50 → `Some(0)`、-51 → `Some(-100)`
    - 範囲の端: `grabbed_start` 6000、`high` 1200 で、マウスの差 1249 → `Some(1200)`、1251 → `Some(1200)`。 範囲の外の半音の位置 (7300) には行かない。
    - 範囲に半音の位置がない: `grabbed_start` 6030、`low = -20, high = 20` → `None`
  - **`free_amount`**
    - 37.5 → 37.5
    - `high` 50 で 80 → 50
  - **`next_semitone_amount`**
    - 6000 から上 → `Some(100)`、下 → `Some(-100)`
    - 6001 から上 → `Some(99)`、下 → `Some(-1)`
    - `high` 50 で 6000 から上 → `None`
  - **`clamped_step`**
    - `high` 50 で 100 → 50
    - `high` 5 で 10 → 5
    - `high` 1200 で 100 → 100
    - `low` -50 で -100 → -50

- [ ] **Step 2: 失敗を確かめる**

  Run: `cargo test -p vox-app pitch_move::tests`
  Expected: コンパイルエラー

- [ ] **Step 3: 実装する**

- [ ] **Step 4: 通ることを確かめる**

  Run: `cargo test -p vox-app pitch_move::tests`
  Expected: PASS

- [ ] **Step 5: コミットする**

  `feat: 音符を動かす量の計算を加える`

### Task 4: 半音スナップの設定と「詳細」の「音符」の欄 (PM9)

**Files:**
- Modify: `crates/vox-app/src/vocal_editor.rs` (`VocalEditorState` に `pub snap_to_semitone: bool`。 `new()` で `true`)
- Create: `crates/vox-app/src/note_section.rs`。 「音符」の欄の描画: `pub fn show(ui: &mut egui::Ui, rect: Rect, snap_to_semitone: &mut bool)`
- Modify: `crates/vox-app/src/app.rs` (`SidePaneMode::Detail` の描画で、`rects.content` を縦に分ける。 下の部分の高さは `NOTE_SECTION_HEIGHT` で、内部の値として決める)
- Test: `crates/vox-app/src/app_tests/pitch_move.rs` (新しいモジュール。 `app_tests.rs` に `mod pitch_move;`)

- [ ] **Step 1: 失敗するテストを書く**

  - `pm9_snap_is_on_at_start_and_the_checkbox_toggles_it`:
    - 起動直後に `vocal_editor().snap_to_semitone` が `true` で、「詳細」にチェックボックス「半音に合わせる」が出ている。
    - 押すと `false` になる。 もう一度押すと `true` になる。
  - `pm9_new_and_open_keep_the_setting`:
    - `false` にしてから「新規」と「開く」(`open_dir`) をしても `false` のまま。
  - `pm9_the_setting_is_not_saved_and_a_restart_turns_it_on`:
    - `false` にして保存したプロジェクトの JSON に `snap` を含む文字列がない。
    - eframe の永続化 (`save` に渡す storage) にも書かれない。
    - 新しい `Fixture` (起動し直し) では `true`。
  - `pm9_the_section_is_shown_without_a_selected_track`:
    - トラックを選んでいなくても、見出し「音符」とチェックボックスが出る。

- [ ] **Step 2: 失敗を確かめる**

  Run: `cargo test -p vox-app app_tests::pitch_move::pm9`
  Expected: FAIL

- [ ] **Step 3: 実装する**

- [ ] **Step 4: 通ることを確かめる**

  Run: `cargo test -p vox-app app_tests::`
  Expected: PASS

- [ ] **Step 5: コミットする**

  `feat: 「詳細」に「音符」の欄と「半音に合わせる」を加える`

### Task 5: 音符の本体のドラッグ (PM3・PM4・PM5・PM6)

**Files:**
- Modify: `crates/vox-app/src/note_select_tool.rs`
- Modify: `crates/vox-app/src/app/input.rs`
- Modify: `crates/vox-app/src/selection.rs` (`anchor()`・`contains()` の `expect(dead_code)` を外す)
- Test: `crates/vox-app/src/app_tests/pitch_move.rs`

**Interfaces:**
- Consumes:
  - Task 1 の `Command::SetNoteCenters`
  - Task 3 の `move_range`・`snapped_drag_amount`・`free_amount`
  - Task 4 の `VocalEditorState::snap_to_semitone`
- Produces: `NoteSelectEnv` に次のフィールドを足す。
  - `snap_to_semitone: bool`
  - `alt_held: bool` (今の Alt。 動きのたびに `ctx.input(|i| i.modifiers.alt)` を入れる)
  - `cents_per_px: f64` (縦軸の換算。 `PitchAxis::y_to_cents` の差から求める)

**決めたこと:**
- **押したとき:**
  - `on_press` で `pressed_on` が `Some` なら、押す前の選択と起点を退避する (`NoteSelection: Clone`)。
  - そのうえで、feature doc の `### ドラッグ` の仮の変更 (修飾キーなし・Ctrl) か、Shift の範囲選択を、その場で当てる。
- **ドラッグにならずに離したとき:** 退避した選択に戻し、f051 のクリックの規則を当てる。
- **始めたとき:** `can_begin` で、選んだ音符の (`base`, 押した時点の有効値) を取り、`move_range` を求めて覚える。
- **動きのたび:** `on_drag` で、マウスの縦の差をセントにする (上が正)。 スナップ (`snap_to_semitone != alt_held`) に従って量を決め、`session.update_transaction(SetNoteCenters)` を呼ぶ。
- **取り消し:** `on_cancel` で、`CancelKind::Discard` のときは選択を書き戻さない。
- **右ボタン:** 右ボタンの押下は、ここでは扱わない (Task 7)。

- [ ] **Step 1: 失敗するテストを書く**

  場面は、f051 の `three_notes_fixture` (音符 A・B・C。 縦軸は 19 px/半音) を使う。 補助は `note_selection.rs` の `press_with`・`move_to`・`release_with` を `pub(super)` にして使う。

  - **PM3** `pm3_a_snapped_drag_moves_to_the_nearest_semitone_and_pushes_one_step`:
    - A を上へ 19 px ドラッグすると、A の `manual` が `Some(Cents(6100.0))` になり、`history_len` が 1 増える。
    - 上へ 9 px (47.4 セント) なら 6000 のまま、10 px (52.6 セント) なら 6100。
  - **PM3** `pm3_three_pixels_is_a_click_and_four_pixels_is_a_drag`:
    - 縦 3 px で離すと、トランザクションは始まらない。
    - 縦 4 px で始まる。
  - **PM3** `pm3_a_horizontal_move_does_not_change_the_pitch`:
    - 横 40 px・縦 0 px で離すと、音高は変わらず、履歴も増えない。
  - **PM3** `pm3_returning_to_the_press_point_pushes_no_step`
  - **PM4** `pm4_without_snap_the_drag_follows_the_mouse`:
    - OFF で上へ 10 px → 6052.63 (セントを小数第 2 位で比べる。 `assert_close` の許容は 0.01)
  - **PM4** `pm4_alt_inverts_the_snap_from_the_next_move`:
    - ON でドラッグの途中に `Event::ModifiersChanged(ALT)` を入れると、その後の動きは自由になる。
    - 離すと吸い付きに戻る。
  - **PM5** `pm5_the_grabbed_note_snaps_and_the_others_move_by_the_same_amount`:
    - A・B・C を選び、B を掴んで上へ動かす。 B は半音の位置、A と C は同じ量だけ動く。
    - 離すと履歴が 1 段増え、`undo` 1 回で 3 つとも `None` に戻る。
  - **PM5** `pm5_the_whole_selection_stops_when_one_note_reaches_the_end`:
    - C の `manual` を `base + 1150` にしてから、3 つを選び、スナップ ON のまま C を掴んで上へ大きくドラッグする (例: 上へ 380 px)。 C が `base + 1200`、A と B は +50 になる。
    - 掴むのは C にする。 スナップ ON で A や B を掴むと、範囲 (+50 まで) に入る半音の位置がないので動かない (feature doc の「範囲に入る半音の位置がなければ動かさない」)。
    - スナップ OFF で B を掴んで同じだけ動かした場合も、全体が +50 で止まることを確かめる。
  - **PM6** `pm6_*`: feature doc の PM6 の 9 通りを 1 テストずつ書く。
    - 修飾キーなし・Ctrl・Shift・Alt・Ctrl+Shift と、押した音符が選ばれている・いない、ドラッグになる・ならない、の組み合わせ。
    - 期待する選択は `selection_state().notes.ids()` と `anchor()` を literal で書く。
  - **Review Focus 1** `pm6_replacing_the_document_during_a_drag_keeps_the_cleared_selection`:
    - ドラッグの途中で「新規」をすると、選択が空のまま。

- [ ] **Step 2: 失敗を確かめる**

  Run: `cargo test -p vox-app app_tests::pitch_move`
  Expected: FAIL

- [ ] **Step 3: 実装する**

- [ ] **Step 4: 通ることを確かめる**

  Run: `cargo test -p vox-app app_tests::`
  Expected: PASS。 f051 の `note_selection` の既存テストも期待値を変えずに通る。

- [ ] **Step 5: コミットする**

  `feat: 音符の本体を上下にドラッグして音高を変えられるようにする`

### Task 6: 矢印キー (PM7) と、持ち越しの 2 件

**Files:**
- Modify: `crates/vox-app/src/shortcut_table.rs`
- Modify: `crates/vox-app/src/app/input.rs`
- Modify: `crates/vox-app/src/app.rs` (`target_has_notes` を `session.document()` に)
- Test: `crates/vox-app/src/app_tests/pitch_move.rs`、`shortcut_table.rs` の単体テスト

**Interfaces:**
- Produces: `ShortcutAction` に 6 つの操作を足す。 それぞれに表の行を 1 行ずつ足す。
  - 操作: `RaisePitch`・`LowerPitch` (↑ / ↓)、`RaisePitchInverted`・`LowerPitchInverted` (Alt+↑ / ↓)、`RaisePitchFine`・`LowerPitchFine` (Shift+↑ / ↓)
  - 行の値: `scope: VocalEditor`、`in_text_edit: false`、`in_menu: true`、`repeat: true`、`yields_to_popup: true`
  - `in_menu: true` にするのは、「操作ごとにちょうど 1 行」の既存テストを変えないため (f051 の Esc と同じ)。 メニューには出さない。

**決めたこと:**
- **基準の音符:** 起点の音符が選ばれていればそれ、なければ選んだ音符のうち `src.start` が最も早い音符。
- **キーを押したとき:**
  - 1 回の押下 (繰り返しを含む) で、`session.apply(SetNoteCenters)` を 1 回行う。
  - 選択が空、またはトランザクションの最中 (`session.in_transaction()`) なら、何もしない。

- [ ] **Step 1: 失敗するテストを書く**

  - **PM7** `pm7_arrow_with_snap_moves_to_the_next_semitone`:
    - 基準が 6000 のとき、↑ で 6100、↓ で 5900。
    - 基準が 6001 のとき、↑ で 6100、↓ で 6000。 ほかの音符は同じ量だけ動く。
  - **PM7** `pm7_arrow_outside_the_range_changes_nothing`:
    - 基準が `base + 1150` のとき、↑ は履歴を増やさない。
  - **PM7** `pm7_arrow_without_snap_moves_100_cents`
  - **PM7** `pm7_alt_arrow_inverts_the_snap`:
    - ON のとき、基準 6001 から Alt+↑ で 6101。 OFF のとき、6001 から Alt+↑ で 6100。
  - **PM7** `pm7_shift_arrow_moves_10_cents_regardless_of_snap`
  - **PM7** `pm7_a_100_cent_move_stops_50_cents_short`:
    - 1 つが端の手前 50 なら、全体が 50 動く。
  - **PM7** `pm7_a_10_cent_move_stops_5_cents_short`:
    - 1 つが端の手前 5 なら、全体が 5 動く。
  - **PM7** `pm7_one_press_pushes_one_step_and_a_repeat_also_moves`
  - **PM7** `pm7_nothing_happens_without_a_selection_in_a_text_field_or_with_the_mixer`
  - **PM7** `pm7_alt_shift_arrow_is_not_assigned`:
    - `press_key_in_one_frame` が、キーが残る (`true`) を返す。
  - **Review Focus 3** `pm7_an_arrow_during_a_drag_does_nothing`:
    - ドラッグの途中で ↑ を押して離しても、履歴は 1 段だけ増える。
  - 単体テスト `all_lists_every_action_once` と `every_action_has_exactly_one_menu_row` は、件数の literal を新しい数にする。 表に行を足す変更の一部で、期待値の意味は変えない。
  - **持ち越し** `select_all_menu_and_ctrl_a_read_the_same_version`:
    - ドラッグの最中に、メニューの有効の判定と Ctrl+A の実行が、同じ版 (`document()`) を読む。
    - 確かめ方: トランザクションの最中に `target_has_notes()` が `document()` の音符の有無を返す。

- [ ] **Step 2: 失敗を確かめる**

  Run: `cargo test -p vox-app pm7`
  Expected: FAIL

- [ ] **Step 3: 実装する**

  `in_menu` の説明のコメントを、「Ctrl+Shift+Z の「やり直す」の行は付けない」に直す。

- [ ] **Step 4: 通ることを確かめる**

  Run: `cargo test -p vox-app`
  Expected: PASS

- [ ] **Step 5: コミットする**

  `feat: 矢印キーで選んだ音符の音高を変えられるようにする`

### Task 7: 右クリックの音符のメニューと「音高を元に戻す」 (PM8)

**Files:**
- Modify: `crates/vox-app/src/app/input.rs` (`input_event` に `PointerButton::Secondary` の押下を加える)
- Create: `crates/vox-app/src/note_menu.rs` (メニューの描画。 項目の並びは feature doc の順。 本 Issue では「音高を元に戻す」だけを置く)
- Modify: `crates/vox-app/src/app.rs` (`note_menu: Option<Pos2>`)
- Modify: `crates/vox-app/src/app_tests.rs` (`secondary_button(pos, pressed)` の補助)
- Test: `crates/vox-app/src/app_tests/pitch_move.rs`

**Interfaces:**
- Consumes: Task 1 の `Command::ResetNoteCenters`
- Produces: `note_menu::show(ui, ...)`
  - f053・f055 が項目を足す場所。 区切りの位置は feature doc の 1〜5 の順に合わせ、項目のない区切りは描かない。

- [ ] **Step 1: 失敗するテストを書く**

  - `pm8_right_click_on_an_unselected_note_selects_only_it_and_opens_the_menu`:
    - 選択は `{B}`、起点は B。 「音高を元に戻す」が出る。
  - `pm8_right_click_on_a_selected_note_keeps_the_selection`
  - `pm8_reset_is_enabled_only_when_a_selected_note_has_manual`:
    - `manual` を持つ音符が 0 個のとき無効、1 個のとき有効。
  - `pm8_reset_clears_every_selected_manual_and_pushes_one_step`
  - `pm8_right_click_on_empty_space_opens_nothing`:
    - メニューは開かず、選択も変わらない。
  - **持ち越し** `pm8_escape_closes_the_menu_and_keeps_the_selection`

- [ ] **Step 2: 失敗を確かめる**

  Run: `cargo test -p vox-app pm8`
  Expected: FAIL

- [ ] **Step 3: 実装する**

- [ ] **Step 4: 通ることを確かめる**

  Run: `cargo test -p vox-app`
  Expected: PASS

- [ ] **Step 5: コミットする**

  `feat: 音符の右クリックメニューに「音高を元に戻す」を加える`

### Task 8: ピッチカーブを目標のピッチカーブで描く (PM10)

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`paint_curve`)
- Test: `crates/vox-app/src/app_tests/vocal_editor.rs`

**Interfaces:**
- Consumes: Task 1 の `vox_core::target_pitch_curve`

- [ ] **Step 1: 失敗するテストを書く**

  - `pm10_an_edited_phrase_draws_the_target_curve`:
    - A の `manual` を `base + 100` にすると、A のフレーズの区間のカーブの点の y が、F0 で描いたときより 19 px 上になる (縦軸は 19 px/半音)。
    - 期待値は、既存の E5 のテストと同じ入力のフレームの F0 から、literal の y で書く。
  - `pm10_the_curve_follows_during_a_drag`:
    - ドラッグの途中 (離す前) で、カーブの点が動いている。
  - `pm10_an_unedited_phrase_draws_the_f0_as_before`:
    - B の区間のカーブの点が、変える前と同じ。

- [ ] **Step 2: 失敗を確かめる**

  Run: `cargo test -p vox-app pm10`
  Expected: FAIL

- [ ] **Step 3: 実装する**

  - 表示範囲のフレーズのうち、`has_render_edit` を持つ音符を含むフレーズについて、`target_pitch_curve` の値で、そのフレーズのフレームの点を置き換える。
  - `Voiced` でないフレームで切ることと、間引き (`thin_curve`) は変えない。

- [ ] **Step 4: 通ることを確かめる**

  Run: `cargo test -p vox-app`
  Expected: PASS。 E5 の 2 つのテストを含む。

- [ ] **Step 5: コミットする**

  `feat: 編集したフレーズのピッチカーブを目標のカーブで描く`

### Task 9: 文書 (PM15)

**Files:**
- Modify: `docs/spec.md` (`## ボーカル編集` の「音高変更」の行と説明)
- Modify: `docs/tech-spec.md` (`## 編集と Undo/Redo`、`## レンダリングとキャッシュ` の 5・7・8)
- Modify: `docs/glossary.md`
  - 足す行: `SetNoteCenters`、`ResetNoteCenters`、半音に合わせる (`VocalEditorState::snap_to_semitone`)、音符のメニュー (`note_menu`)、切り替えの単位 (`switch_units`)、再生の版番号 (`Playback::playback_version`)
- Create: `docs/adr/NNNN-render-wait-per-switch-unit.md`
  - 番号は、PR を作る時点の次の番号にする (計画を書いた時点では 0037)。
  - `- 対象クレート: なし`。 0036 と同じ `## 背景`・`## 選択肢`・`## 決定` の節立てにする。

- [ ] **Step 1: feature doc の `### 文書` のとおりに書く**

  - spec.md の文言には、次を含める。
    - 上下ドラッグ
    - 半音スナップ (既定 ON、「半音に合わせる」で切り替え、Alt で一時的に逆)
    - ↑ / ↓ で半音、Shift で 10 セント
    - 解析した音高から上下 12 半音
    - 右クリックの「音高を元に戻す」
  - ADR には、次を書く。
    - f048 の規則
    - round 2 の design doc がセグメント単位の案を却下した理由
    - そこから変えた理由 (design doc の `### ドラッグ中の聞こえ方` と `## 検討した代替案`)

- [ ] **Step 2: 確かめる**

  Run: `cargo test --workspace` (文書の変更がテストに影響しないこと)
  Expected: PASS

- [ ] **Step 3: コミットする**

  `docs: 音高の変更と、フレーズごとに鳴らす待ちの規則を文書に書く`
