# 揺れ・ふらつきの量の調整 (f054) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 選んだ音符の「揺れ」(モジュレーション) と「ふらつき」(ドリフト) の量を、右ペインの「詳細」の 0〜200% のスライダーで変えられるようにする。

**Architecture:**
- vox-core に `Command::SetNoteScale` を加え、トランザクションで受ける。
- 音への反映は、round 2 (f047) の目標のピッチカーブの式と `has_render_edit` がすでに倍率の有効値を読むので、vox-render は変えない。
- vox-app は「音符」の欄にスライダーを 2 つ足す。 ドラッグは、既存の `EditTool` / `ToolMachine` の仕組みで 1 つのトランザクションにする。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest 0.38

**Spec:**
- feature doc: docs/superpowers/specs/2026-12-12-f054-modulation-drift-amount.md (正本)
- design doc: docs/superpowers/specs/2026-12-12-phase2-manual-editing-design.md (`## 合意要件` 14・15・23・31)
- Issue: #110

## Global Constraints

- 既存テストの期待値 (literal) は変えない。 feature doc の「以前の feature からの意図した変更」は「なし」である。 変える必要が出たら、変えずに止めて報告する。
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは、境界の両側の値で確かめる。
- ヌルテスト N1〜N5、f047 の R1〜R17、f052・f053 のテストは、期待値を変えずに通る。
- 新しい依存は足さない。
- UI の文言は feature doc のとおりにする: 「揺れ」「ふらつき」。 値は `100%` の形 (整数と `%`) で出す。
- コミットメッセージは `<種別>: <日本語の要約>` で書く。 Closes や Fixes は書かない。

## 計画で決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **`kind` の型:** vox-core の command.rs に `pub enum NoteScaleKind { Modulation, Drift }` (`Debug, Clone, Copy, PartialEq, Eq`) を置く。 `Modulation` は `modulation_scale`、`Drift` は `drift_scale` を指す。 コマンドは `Command::SetNoteScale { track: TrackId, kind: NoteScaleKind, notes: Vec<NoteId>, scale: f64 }` とする。
2. **スライダーの部品:** egui の `Slider` は使わない。 インスペクターの自前のスライダー (`inspector::draw_slider`、`slider_ratio`) を使い、音量・パンと見た目をそろえる。
   - 幅: 欄の幅から、名前の列 (64 px) と値の列 (48 px) を引いた幅。 最小は 40 px。
   - 行: 左に名前 (「揺れ」「ふらつき」)、中央にスライダー、右に値 (`100%`) を置く。 2 行を「半音に合わせる」の下に置く。
   - 値と位置の対応:
     - 位置から値: 比率 r (0〜1) を `percent = (r × 200).round()` で整数の % にし、倍率は `percent / 100` とする。
     - 値から位置: 比率は `percent / 200` とする。
   - ドラッグの扱い: 押したときの値ではなく、押した位置とドラッグの位置を値にする。 音量のスライダーと同じ。
   - 部品は f056 (ガイドの ①-4) からも使えるように、新しいモジュール `crates/vox-app/src/scale_slider.rs` に置く。 中身は次の 2 つ。
     - 描画: `pub(crate) fn show_scale_slider(ui, width, kind, percent: u32, enabled: bool) -> ScaleSliderLayout`
     - ツール: `NoteScaleTool` (`EditTool` を実装する)
3. **キーボードの操作:** 受けない。 理由は次の 2 つ。
   - 既存の `draw_slider` は、キー操作で値を変えない。 フォーカスの間は矢印キーをロックするだけである。 音量・パンと同じ扱いにする。
   - 矢印キーは、ボーカル編集で音高の移動に使っている (f052)。
4. **欄の高さ:**
   - `NOTE_SECTION_HEIGHT` を 72 から 128 にする。 増やす 56 は、スライダー 1 行の高さ 22 と、行の間隔 6 を足した 28 の 2 行分である。
   - 高さを増やすと、インスペクターに渡る高さが減る。 そのため、既存のテストが落ちた場合は、期待値を変えずに止めて報告する。
5. **表示する値:** 次の順で音符を選び、その倍率の有効値 × 100 を整数に丸めて出す。
   - 起点の音符が選ばれていれば、その音符
   - なければ、選んだ音符のうち元音源時刻が最も早い音符 (同じ時刻なら識別子の小さいほう)
   - 選び方は `app/input.rs` の `move_selected_notes` と同じ。 選び方の関数は 1 つにまとめ、両方から使う。
6. **当たり判定:** 欄の描画で得た 2 つのスライダーの矩形を `app.rs` の layout に置き、入力の処理で押下を `NoteScaleTool` に渡す。 これは音量・パンの `layout.volume_slider` と同じ流れである。
   - 欄が低い窓で切れたときは、見えている部分だけを当たり判定にする。 前例は `pm9_pressing_the_checkbox_in_a_low_window_does_not_move_a_hidden_slider`。
7. **トランザクションの扱い:**
   - ドラッグの間は、`update_transaction(SetNoteScale { scale: その位置の値 })` を呼ぶ。
   - クリックは、`session.apply(SetNoteScale)` で 1 回 1 段にする。
   - 値が変わらなければ、どちらも履歴を積まない。 理由は、`apply_to` が `None` を返し、`commit_transaction` は差がないと積まないため。
   - 選んだ音符がないときと、ほかのトランザクションの最中は、押下を受けない。
8. **VA6 の確かめ方:**
   - f047 の R3 (`crates/vox-core/tests/psola_quality.rs` の `modulation_and_drift_scales_follow_the_target`) は、倍率 0 の音符で、変換後の F0 が目標に 5 セント以内で従うことをすでに確かめている。 倍率 0 の目標には、揺れ (ドリフト) の成分がない。
   - そこで VA6 では、`SetNoteScale` で 0.0 にした音符が R3 の `scaled(note, 0.0, 1.0)` / `scaled(note, 1.0, 0.0)` と同じ値 (`manual` が `Some(0.0)`) を持つことを、command.rs の単体テストで確かめる。 これで R3 の結果を `SetNoteScale` に結び付ける。
   - さらに、`psola_quality.rs` に VA6 のテストを 1 つ足す。 基準は R3 と同じとする。
     - 揺れを 0.0 にした音符と、ふらつきを 0.0 にした音符を、それぞれレンダリングする。
     - 変換後の F0 の、モジュレーション (またはドリフト) の成分を持たない目標に対する誤差の中央値 (`f0_error_median`) が、`F0_LIMIT` (5 セント) 以下であることを確かめる。
     - その目標自体に、揺れ (またはドリフト) の成分がないことも確かめる。 具体的には、目標 − (中心音高 + 残す成分) がどのフレームでも 0 である。
9. **f053 からの申し送り (音高の違う音符を結合した後に揺れの量を変える場合) の扱い:**
   - feature doc の式をそのまま実装し、結合した音符の扱いは変えない。 結合した音符の後ろの部分では、元の音高の差がモジュレーションの成分に入る。 そのため、揺れを 100% から離すと、その部分の音高が動く。
   - f054 の feature doc はこの場面を定めていない。 結合やドリフトの扱いを変えるのは、spec.md にない、ユーザーから見える変更になる。 よって、f054 では直さず、f056 の設計に申し送る。
   - 判断は docs/thoughts/2026-12-14-f054-merged-note-scale.md に記録する。 PR の本文と完了の報告にも書く。

## 意図した変更のテスト

feature doc のとおり、なし。 落ちたら止めて報告する。 ただし、次の 1 件は計画で決めておく。

| 変わりうるテスト | 扱い |
| --- | --- |
| `app_tests/pitch_move.rs` の `pm9_pressing_the_checkbox_in_a_low_window_does_not_move_a_hidden_slider` | 欄の高さを 128 にすると、チェックボックスの位置が上がる。 その結果、前提 (チェックボックスの中心が音量スライダーに重なる) が崩れることがある。 崩れたときは、`LOW_WINDOW_HEIGHT` などの窓の高さだけを改めて、前提を保つ。 確かめていること (チェックボックスが効き、隠れたスライダーは動かない) と、アサーションの期待値は変えない。 改めたときは、PR の本文に書く |

上の表以外で、既存のテストが落ちたら止めて報告する。

## Review Focus

1. **ドラッグの途中で選択が変わる、または対象のトラックが消える:** ドラッグを始めたときの音符の一覧とトラックを、ツールの中に持つ。 途中で選択が変わっても、対象の音符は変わらない。 トラックが消えたら、`update_transaction` が `None` になるだけで、パニックしない。 Task 3 で確かめる。
2. **ほかのトランザクションの最中 (音高のドラッグの最中) にスライダーを押す:** 何もしない。 Task 3 で確かめる。
3. **低い窓:** 欄が切れて見えないスライダーは、押しても動かない。 隠れたスライダーの当たり判定が、インスペクターの部品に重ならない。 Task 3 で確かめる。
4. **揺れとふらつきの片方だけを変える:** もう片方の `manual` は変わらない。 揺れを変えたフレーズで、ふらつきの値が保たれる。 Task 1 で確かめる。
5. **f053 の塊との関係:** 分割した 2 つの音符の片方だけの倍率を変えると、塊が分かれ、値の違う音符の境界としてつながる。 両方を同じ値にすると、塊に戻る。 Task 2 で確かめる (vox-render の `same_target_values` は倍率を比べるので、コードの変更は要らない)。
6. **ドラッグの取り消し:** ドラッグの途中で、Esc を押す、フォーカスを失う、ほかの取り消し (`CancelKind`) が起きても、トランザクションが開いたまま残らない。 扱いは、インスペクターの `SliderTool` と同じ経路にする。 Task 3 で確かめる。

---

### Task 1: vox-core の `SetNoteScale`

**Files:**
- Modify: `crates/vox-core/src/command.rs` (enum、`apply_to` の腕、`setting_target`、補助関数、テスト)
- Modify: `crates/vox-core/src/lib.rs` (`NoteScaleKind` の再公開。 `Command` と同じ形で)

**Interfaces:**
- Produces:
  - `pub enum NoteScaleKind { Modulation, Drift }`
  - `Command::SetNoteScale { track: TrackId, kind: NoteScaleKind, notes: Vec<NoteId>, scale: f64 }`
  - `pub const NOTE_SCALE_MAX: f64 = 2.0` (最小は 0.0)

- [ ] **Step 1: テストを書く** (command.rs の tests。 既存の `pm_analysis` / `pm_setup` を手本に、`sc_` で始まる補助を足す)
  - `va1_scale_is_clamped_and_one_clears_manual`: 次の 6 つの値で適用した後の `modulation_scale.manual` を確かめる。

    | 入力 | `manual` |
    | --- | --- |
    | 0.0 | `Some(0.0)` |
    | -0.01 | `Some(0.0)` |
    | 2.0 | `Some(2.0)` |
    | 2.01 | `Some(2.0)` |
    | 1.0 | `None` |
    | 1.5 | `Some(1.5)` |

    - 1.0 にするときは、先に 1.5 にしておき、`None` に戻ることを確かめる。
  - `va1_negative_zero_is_stored_as_zero`: `-0.0` を適用すると、`manual` の値が `0.0` で、`is_sign_negative()` が偽。
  - `va1_only_the_given_kind_changes`: `Modulation` を 0.5 にしても `drift_scale.manual` は `None` のまま。 逆も同じ。
  - `va1_rejects_non_finite_and_unknown_notes`: NaN、+∞、-∞、ない音符の識別子が 1 つ混ざる場合、ないトラック、カラオケのトラック、解析結果のないトラックで、`apply_to` が `None` を返す。
  - `va1_returns_none_when_nothing_changes`: すでに 1.5 の音符に 1.5 を適用すると `None`。 `manual` が `None` の音符に 1.0 を適用すると `None`。
  - `va1_sets_all_given_notes_to_the_same_value`: 0.5・1.0・1.8 の 3 つの音符に 1.2 を適用すると、3 つとも `Some(1.2)` になる。
  - `va1_unchanged_phrases_share_their_arc`: 音符 1 だけを変えると、音符 3 のフレーズは `Arc::ptr_eq` で同じ。
  - `va1_is_accepted_by_a_transaction`: `setting_target` が `Some(track)` を返す。 `Session` で `begin_transaction` → `update_transaction(SetNoteScale 0.5)` → `update_transaction(SetNoteScale 0.7)` → `commit_transaction` とすると、履歴が 1 段増え、値は 0.7 になる。 Undo の 1 回で `None` に戻る。
  - `va6_zero_scale_matches_the_scaled_fixture`: 0.0 を適用した音符の `modulation_scale` が `Layered { base: 1.0, manual: Some(0.0) }`。
  - `va2_back_to_one_leaves_no_manual_edit`: 1.5 にしてから 1.0 に戻した音符は `has_manual_edit()` が偽。 ほかに中心音高の `manual` がある音符では真のまま。
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-core va1_ va2_ va6_`。 コンパイルエラーか、スタブの `None` で落ちること。
- [ ] **Step 3: 実装する**
  - 値の検査:
    1. 有限でなければ `None`。
    2. `clamp(0.0, NOTE_SCALE_MAX)` で寄せる。
    3. `-0.0` を `0.0` にする (既存の `normalize_zero` を使う)。
    4. 1.0 なら `manual` を `None` にする。
  - ない音符が 1 つでもあれば `None`。
  - 音符を差し替える補助は、`replace_note_centers` を、音符を受け取って新しい `manual` を返す形に一般化する。 もしくは、同じ形の `replace_note_scales` を足す。 どちらにするかは実装者が決めてよい。 ただし、変わらないフレーズの `Arc` を共有し、1 つも変わらなければ `None` を返すこと。
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`
- [ ] **Step 5: コミット** — `feat: 音符の揺れとふらつきの倍率を変えるコマンドを加える (f054)`

### Task 2: 音への反映 (VA2・VA6・VA7・VA8)

**Files:**
- Modify: `crates/vox-core/src/null_tests.rs` (VA2)
- Modify: `crates/vox-core/src/render_playback_tests.rs` (VA8。 門の鍵を倍率に対応させる)
- Modify: `crates/vox-core/tests/psola_quality.rs` (VA6)
- Modify: `crates/vox-render/src/target.rs` の tests (VA7、Review Focus 5)

**Interfaces:**
- Consumes: Task 1 の `Command::SetNoteScale`、`NoteScaleKind`

本番コードは変えない予定である。 テストが通らなければ、本番コードを変えずに止めて報告する。

- [ ] **Step 1: テストを書く**
  - `va2_scale_back_to_one_plays_the_source_without_rendering` (null_tests): 自動解析で読み込んだ後、すべての音符の揺れを 1.5 にし、続いて 1.0 にする。 その後、`assert_plays_the_source_without_rendering` が通る。 ふらつきでも同じことを確かめる。
  - `va2_ninety_nine_and_one_hundred_one_percent_render` (null_tests): 0.99 と 1.01 では、`render_jobs_started_for_test()` が 1 以上になる (境界の外側)。
  - `va7_two_hundred_percent_doubles_the_modulation` (target.rs): フレームの F0 と、ドリフトとモジュレーションの成分を literal で持つフィクスチャを作る。 音符 1 つだけのフレーズにする。 確かめるのは、有声の端とフレーズの端から 50 ms 以上離れた内側のフレームだけとする (端ではつなぎが入るため)。 そのフレームで、2.0 の音符の目標のずらし量が、モジュレーションの成分 × 1 であることを確かめる。 つまり、目標 = 中心音高 + ドリフト + 2 × モジュレーションで、元の F0 からのずらし量はモジュレーションと同じ値になる。 0.0 ではずらし量が −モジュレーション、1.0 では 0 になることも確かめる。
  - `va7_drift_scale_scales_only_the_drift` (target.rs): ドリフトの倍率を 2.0 にしたときのずらし量が、ドリフトの成分と同じになる。
  - `rf5_different_scales_split_a_block_and_equal_scales_join_it` (target.rs): 分割した 2 つの音符の片方の揺れを 1.5 にすると、境界でつなぎが入る。 つまり、境界の前後 50 ms の値が、2 つの目標の間を補間した値になる。 両方を 1.5 にすると、分割の前の 1.5 の音符とビット単位で同じになる。
  - `va6_zero_scale_leaves_no_modulation_or_drift` (psola_quality): 計画で決めたことの 8 のとおり。 R3 のフィクスチャ (`Kind::VibratoDrift`) を使い、揺れ 0.0 とふらつき 0.0 をそれぞれ試す。
  - `va8_dragging_a_scale_replaces_the_phrase_each_time_a_job_finishes` (render_playback_tests): PM12・PM16 の前例を手本にする。
    1. 門つきレンダラーの鍵に、揺れの倍率の有効値を加える。 倍率が 1.0 のときは鍵が今と同じ値になるようにして、PM12・PM16 などの既存のテストの挙動を変えない。
    2. 再生中に `begin_transaction` → `update_transaction(SetNoteScale 1.5)` とし、ジョブが終わると、その仮の版の出力に替わることを確かめる。
    3. 続けて 1.8 にし、ジョブが終わると、1.8 の出力に替わることを確かめる。
    4. 離す (`commit_transaction`) 前に替わることを確かめる。
- [ ] **Step 2: 実行する** — `cargo test -p vox-core va2_ va6_ va8_` と `cargo test -p vox-render va7_ rf5_`。 これらは Task 1 の後なので、最初から通る見込みである。 そのため変異で確かめる。
  - `has_render_edit` の倍率の比較を外すと、VA2 の 99%・101% が落ちる。
  - `shift` の `modulation_scale` を 1.0 に固定すると、VA7 が落ちる。
  - 変異で確かめた後は、元に戻す。
- [ ] **Step 3: コミット** — `test: 揺れとふらつきの倍率が音に反映され、100% では音源のまま鳴ることを確かめる (f054)`

### Task 3: vox-app のスライダー

**Files:**
- Create: `crates/vox-app/src/scale_slider.rs` (描画と `NoteScaleTool`)
- Modify: `crates/vox-app/src/note_section.rs` (2 行のスライダー、`NOTE_SECTION_HEIGHT` を 128 に)
- Modify: `crates/vox-app/src/app.rs` (欄の呼び出し、layout の矩形、ツールの状態)
- Modify: `crates/vox-app/src/app/input.rs` (押下・移動・離すの経路。 基準の音符を選ぶ関数の共有)
- Modify: `crates/vox-app/src/note_select_tool.rs` (`SelectedNote` に `modulation_scale: f64`・`drift_scale: f64` (有効値) を足す)
- Modify: `crates/vox-app/src/main.rs` (`mod scale_slider`)
- Test: `crates/vox-app/src/app_tests/scale_slider.rs` (新規。 `app_tests.rs` に `mod` を足す)

**Interfaces:**
- Consumes: Task 1 の `Command::SetNoteScale`、`NoteScaleKind`、`NOTE_SCALE_MAX`
- Produces (f056 も使う):
  - `pub(crate) fn percent_at(x: f32, x0: f32, x1: f32) -> u32` (0〜200)
  - `pub(crate) fn ratio_of_percent(percent: u32) -> f64`
  - `pub(crate) fn show_scale_slider(ui: &mut egui::Ui, width: f32, kind: NoteScaleKind, percent: u32, enabled: bool) -> ScaleSliderLayout`
  - `pub(crate) struct NoteScaleTool` (`EditTool` を実装する。 env は対象のトラックと音符の一覧)
  - `pub(crate) fn reference_note(notes: &[SelectedNote], anchor: Option<NoteId>) -> Option<&SelectedNote>` (起点、なければ最も早い音符。 `move_selected_notes` もこれを使う)

- [ ] **Step 1: 単体テストを書く** (`scale_slider.rs` の tests)
  - `percent_at_rounds_to_whole_percent`: レールの x0 = 0、x1 = 200 で、次の値になる。

    | x | percent |
    | --- | --- |
    | 0.0 | 0 |
    | 0.4 | 0 |
    | 0.6 | 1 |
    | 100.0 | 100 |
    | 199.6 | 200 |
    | 200.0 | 200 |
    | −10.0 | 0 (端で止まる) |
    | 250.0 | 200 (端で止まる) |

  - `ratio_of_percent_is_linear`: 0 → 0.0、100 → 0.5、200 → 1.0。
- [ ] **Step 2: 画面のテストを書く** (`app_tests/scale_slider.rs`。 前例は `app_tests/pitch_move.rs` の PM9 と `app_tests/inspector.rs` の音量のスライダー)
  - `va3_sliders_are_disabled_and_show_100_without_a_selection`: 「揺れ」「ふらつき」のスライダーが無効で、値の文字が `100%`。
  - `va3_sliders_show_the_anchor_note_value`: 揺れが 0.5 (起点) と 1.8 の 2 つを選ぶと `50%`。 起点を外して 2 つを `select_range` で選ぶと、早いほうの値が出る。 選んだ音符が 1 つのときも確かめる (0 個と 1 個の両側)。
  - `va3_value_is_rounded_to_a_whole_percent`: 1.234 の音符で `123%`、1.235 で `124%` (丸めの両側)。 値は `manual` に直接入れる。
  - `va4_dragging_sets_all_selected_notes_and_pushes_one_history_step`:
    1. 倍率 0.5・1.0・1.8 の 3 つを選び、揺れのスライダーを 150% の位置へドラッグする。
    2. ドラッグの間 (離す前) の仮の版で、3 つとも `Some(1.5)` になり、履歴は増えていない。
    3. 離すと、履歴が 1 段だけ増える。
    4. Undo の 1 回で、0.5・`None`・1.8 に戻る。
  - `va4_click_at_a_different_value_pushes_one_step_and_same_value_pushes_none`: 150% の位置をクリックすると 1 段増える。 そのあと同じ 150% の位置をクリックしても増えない。
  - `va5_slider_stops_at_0_and_200_and_moves_by_one_percent`: レールの左端より左へドラッグすると 0.0、右端より右では 2.0。 隣り合う 1% の位置で、値が 0.01 ずつ変わる。
  - `rf1_changing_the_selection_mid_drag_keeps_the_dragged_notes`: ドラッグの途中で、選択を別の音符に変える (`selection_state_mut` で直接変える)。 そのあと動かして離しても、変わるのはドラッグを始めたときの音符だけ。
  - `rf2_pressing_a_slider_during_a_pitch_drag_does_nothing`: 音高のドラッグのトランザクションの最中に、スライダーを押す。 倍率は変わらない。
  - `rf3_a_slider_hidden_by_a_low_window_does_not_react`: 欄が窓の下で切れて見えない位置を押す。 倍率は変わらず、インスペクターのスライダーも動かない。
  - `drift_slider_changes_only_drift`: ふらつきのスライダーで、`drift_scale` だけが変わる。
  - `rf6_cancelling_a_drag_leaves_no_open_transaction`: ドラッグの途中で Esc を押したときと、フォーカスを失ったとき、それぞれ `session.in_transaction()` が偽になる。 値と履歴の扱いは、インスペクターの音量のスライダーの前例と同じにする。
- [ ] **Step 3: RED を確かめる** — `cargo test -p vox-app scale_slider`
- [ ] **Step 4: 実装する**
  - 計画で決めたことの 2〜7 のとおり。
  - `NoteScaleTool` の動き:
    - `on_press` で、トラックと音符の一覧を持つ。
    - `on_drag` と `on_click` で、その位置の値の `SetNoteScale` を作る。
  - 値の文字は `format!("{percent}%")`。
  - アクセシビリティのラベルは「揺れ」「ふらつき」。 テストは、このラベルでスライダーを探す。
- [ ] **Step 5: 通ることを確かめる** — `cargo test -p vox-app`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 6: コミット** — `feat: 「詳細」に揺れとふらつきのスライダーを加える (f054)`

### Task 4: 文書 (VA10)

**Files:**
- Modify: `docs/spec.md` (`## ボーカル編集` の「揺れの量の調整」の行 (85 行付近))
- Modify: `docs/glossary.md` (「揺れ」と `modulation_scale`、「ふらつき」と `drift_scale`、`SetNoteScale`・`NoteScaleKind` の行)
- Modify: `docs/tech-spec.md` (f052 の画面の記述 (286-298 行付近) に、「音符」の欄の 2 つのスライダーとトランザクションの扱いを足す)

- [ ] **Step 1: 書く** — spec.md の行は、feature doc の `### 文書` のとおりにする。 次の 4 点を書く。
  - 揺れ (ビブラートなどの速い動き) とふらつき (音符の中でゆっくり上下するずれ) を、選んだ音符ごとに調整できる。
  - 範囲は 0〜200% で、既定は 100%。
  - 右ペインの「詳細」に置く。
- [ ] **Step 2: 確かめる** — `cargo test --workspace`
- [ ] **Step 3: コミット** — `docs: 揺れとふらつきの量の調整を spec・tech-spec・glossary に反映する (f054)`
