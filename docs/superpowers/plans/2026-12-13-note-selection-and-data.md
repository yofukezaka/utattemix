# f051: 音符の選択と SelectionState、保存形式の版 4 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集で音符を選べるようにし、選択の状態を `SelectionState` 1 つにまとめる。 `Note` に `curve_override` (描いたカーブ) と `boundaries_edited` (境界の印) を加え、`has_manual_edit` を広げ、保存形式を版 4 にする。

**Architecture:** vox-model に `CurveOverride`・`CurveSpan` を検査つきの作り方で加える。 vox-io は移行の列に v3→v4 を足し、`NoteJson` の 2 つのキーを読み書きする。 vox-app は `SelectionState` を新しいモジュールに置き、ボーカル編集の右の領域に選択の `EditTool` を加え、`ShortcutTable` と「編集」メニューに 2 つの操作を足す。

**Tech Stack:** Rust (edition 2024)、egui/eframe、egui_kittest、serde_json

**Spec:** [docs/superpowers/specs/2026-12-12-f051-note-selection-and-data.md](../specs/2026-12-12-f051-note-selection-and-data.md) (Issue #107)

## Global Constraints

- 選択の操作はドキュメントを変えず、履歴を積まない。 選択は Undo/Redo の対象にせず、保存しない
- クリックとドラッグの分かれ目は `DRAG_THRESHOLD_PX` (4 px。 `interaction.rs:11`) を使い、`EditTool`・`ToolMachine` で決める
- 空いた場所の操作の修飾キーは、押した時点の状態で見る。 ショートカットの修飾キーは完全一致で見る
- ボーカル編集のキー (Ctrl+A・Esc) は、下段がボーカル編集のタブ (`vocal_editor_area` が `Some`) で、表示対象があり、文字の入力欄にフォーカスがないときだけ効く。 効かないときはキーを消費しない
- 選んだトラックと時間の範囲の今の挙動 (トラック一覧のクリック、範囲選択、`Session::set_selection`、削除・差し替え) を変えない
- `Note::has_render_edit` を変えない。 f067 の `scale_layer_from_json` (揺れとドリフトの `base` を 1.0 にそろえる処理) を消さない
- `auto`・`quantize`・`original` の鍵は今のとおり `null` だけを書き・読む
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる。 `sleep` しない
- `## 以前の feature からの意図した変更` の表にないテストの期待値 (literal) を変えない。 表にないテストが失敗したら、書き換えずに作業を止めて報告する
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| `SelectionState`・`NoteSelection` の形と置き場所、移し方 | 新しいモジュール `crates/vox-app/src/selection.rs`。 `pub struct SelectionState { pub track: Option<TrackId>, pub time: Option<TimeSelection>, pub notes: NoteSelection }` (`Default`)。 `pub struct NoteSelection { target: Option<TrackId>, ids: BTreeSet<NoteId>, anchor: Option<NoteId> }` とその操作 (`select_only`・`toggle`・`select_range`・`select_rect`・`add_rect`・`select_all`・`clear`、読み出し `target`・`ids`・`anchor`・`contains`)。 `VoxApp::selected_track` と `TimelineState::selection` をなくし、`VoxApp::selection: SelectionState` に移す。 timeline の関数は時間の範囲を `&mut Option<TimeSelection>` (または `&mut SelectionState`) で受ける。 テスト用のアクセサー `selected_track()`・`selection()` は名前と戻り値の型を変えずに中身を差し替える (テストの呼び出しを変えない) |
| 選んだ音符を改めるきっかけの検出 | `VoxApp` が前のフレームの `Arc<Document>` (`session.document()`。 トランザクションの仮の版を含む) と表示対象を覚え、`clear_stale_selection` と同じ場所 (`draw` の冒頭) で比べる。 表示対象が変われば空にする (起点もなくす)。 `Arc::ptr_eq` で版が変われば、表示対象のトラックにない識別子を外し、起点がなくなっていれば起点もなくす。 差し替え (`reset_for_replacement`) では空にする |
| 範囲のドラッグの四角と選んだ音符の見た目 | 選んだ音符: 塗りはそのまま、輪郭を 2 px の選択色の実線 (信頼度の低い音符も破線をやめて実線にする) で描く。 選択色は新しい定数 `SELECTED_NOTE_STROKE` (既存の音符の色・信頼度の低い音符の色と区別できる、明るい色。 値は実装者が theme の役割の色から選び、テストは literal で比べる)。 範囲の四角: 1 px の選択色の輪郭と、同じ色の alpha 40 の塗り。 領域の矩形で切って描く (`painter.with_clip_rect`) |
| 音符の本体の当たり判定 | `vocal_editor_view.rs` に純粋な関数 `pub(crate) fn note_body_rect(view_geometry, timebase, note) -> Rect` を置く (横は有効なタイミングの範囲、縦は有効な中心音高を中心にした 16 px。 領域で切らない)。 描画の `note_rect` は `note_body_rect` を領域で切ったものにする。 クリックの当たり判定と範囲の交差は `note_body_rect` を使う (辺を含む閉じた四角で比べる: 接するだけでも交差とする) |
| 押した時点の修飾キー | `InputEvent::Press` に `egui::Modifiers` を持たせる (`input.rs` の `input_event` で `Event::PointerButton` の `modifiers` を読む)。 選択のツール (`NoteSelectTool`。 新しいファイル `crates/vox-app/src/note_select_tool.rs`) は `on_press` で、`Env` から押した時点の修飾キーを受け取って覚える |
| `CurveOverride`・`CurveSpan` の型 | vox-model の `analysis.rs` (または新しい `curve.rs`) に、フィールドを非公開にした `CurveSpan { points: Vec<(SourceFrame, Cents)> }` と `CurveOverride { spans: Vec<CurveSpan> }`。 作り方は検査つきの `CurveSpan::new(points) -> Option<CurveSpan>` (2 点以上、元音源時刻が狭義に増える、相対値が有限) と `CurveOverride::new(spans, src: SourceRange) -> Option<CurveOverride>` (1 区間以上、すべての点が `src.start` 以上 `src.end` 未満、前の区間の最後の点 < 次の区間の最初の点 (接しない))。 読み出しは `spans()`・`points()` |
| 版 4 の移行関数の置き場所と不正の検査の順 | `crates/vox-io/src/project.rs` に `migrate_project_v3_to_v4` と `migrate_history_v3_to_v4` (今の v2→v3 と同じ形 `fn(Value) -> Value`) を置き、`Migrations::default()` の 2 つの列に足す。 project は `/document/tracks/*/analysis/phrases/*/notes/*`、history は `/phrases/*/notes/*` の各音符に `"boundaries_edited": false` を加える (オブジェクトでないものは変えない)。 不正の検査の順: serde の段階 (`boundaries_edited` の欠落・型、`curve_override` が `null` でも配列でもない・点が 2 要素の配列でない・相対値が数値でない) → `note_from_json` の `CurveOverride::new` (空の配列・点 1 つ・狭義に増えない・`src` の外・重なるか接する) |
| 各検証項目の手段と置き場所 | すべて `cargo test`。 NS13 は vox-model、NS14 は vox-core (`analysis_job_tests.rs` か再解析のテストのあるファイル)、NS15〜NS18 は vox-io の `project_tests.rs` (NS15 の自動保存からの復旧は vox-core の `recovery_tests.rs`)、NS1〜NS12 は vox-app の `app_tests/` (新しい `app_tests/note_selection.rs`) |

## 以前の feature からの意図した変更

| テスト | 変える形 |
| --- | --- |
| vox-app の `app_tests` で `selected_track()`・`selection()` を呼ぶテスト | アクセサーの中身だけを改め、テストの呼び出しと期待値は変えない |
| vox-model `has_manual_edit_is_true_for_each_single_manual_value_and_muted` | `curve_override` だけ・`boundaries_edited` だけの 2 つの場合を加える。 今の場合の期待値は変えない |
| `Note { .. }` を全フィールドで作っているテストの補助 (vox-analysis・vox-app・vox-core・vox-io・vox-model・vox-render のおよそ 20 か所) | `curve_override: None, boundaries_edited: false` を足す (値の期待は変えない) |
| 保存した版の番号を確かめるテスト | vox-io: `s2_schema_version_is_3_and_the_history_header_is_12_literal_bytes`、`s7_migration_applies_the_functions_in_order_and_sets_the_schema_version`、`the_default_migrations_have_current_version_3`、`p3_golden_bytes_of_*` (5 件)、`a_v1_project_opens_without_analysis_and_saves_as_v3`、`saving_an_opened_v2_project_writes_version_3_with_an_empty_pitch_marks_array`、`v2_project_json_has_the_documented_analysis_keys`。 vox-core: `autosave_tests.rs` の `p1_the_autosave_files_carry_schema_version_3`、`project_tests.rs` の `p1_the_default_session_saves_schema_version_3_in_both_files`、`recovery_tests.rs:743` と `pitch_marks_tests.rs:1546` の `schema_version == 3`。 vox-app: `app_tests/project.rs:2807` 付近の `"schema_version": 3`。 版の番号を 4 にする (名前の `3` は変えてよい) |
| 「4 を新しい版」として扱うテスト | vox-io `s8_a_newer_schema_version_is_not_opened`、vox-core `s21_a_newer_schema_version_fails_the_job_and_changes_nothing`・`p2_version_3_is_migrated_and_version_5_is_newer` (必要なら)・`recovery_tests.rs` の `a17_a_newer_version_keeps_the_folder_and_proposes_the_next`・`p2_the_forced_autosave_carries_the_version_of_the_session_migrations`、vox-app `s8_the_schema_version_decides_between_open_newer_and_broken`・`s8b_the_history_header_version_decides_between_newer_and_lost_history`・`s21_a_newer_project_leaves_the_document_and_shows_the_message`・`app_tests/autosave.rs` の `a17_a_newer_version_is_reported_and_kept_and_the_next_is_proposed`。 新しい版を 5 にする |
| 音符の JSON の全文を比べるテスト | vox-io の `NOTE1_TEXT`・`NOTE2_TEXT`、整形つきの音符の JSON (`project_tests.rs:3516`・`:3535`・`:3872`・`:3920` 付近)、`GOLDEN_*` に `boundaries_edited` を加え、版を 4 にする |
| `curve_override が null でない` (`project_tests.rs:4136`) | 版 4 の不正の規則 (数値の `0` は配列でも `null` でもないので不正) に改める |
| 鍵の欠落テスト (`project_tests.rs:4347`) | 一覧に `"boundaries_edited"` を加える |
| f067 のテスト (vox-io の `for version in [2, 3]`) | 一覧に版 4 を足す (テストのコメントの指示) |
| 「編集」メニューの `m2_edit_menu_items` と `DISABLED_ITEMS` (`app_tests/menu.rs`) | 「すべての音符を選択」だけを改める (表示対象が音符を持つときに有効、`Ctrl+A` の表記)。 `DISABLED_ITEMS` から外し、配列の長さを 19 にする |
| 実装で見つかった、版の番号の literal を持つテスト (表の 2 つの行と同じ扱い) | vox-io `a_v2_project_opens_as_v3_with_no_pitch_marks_and_an_unchanged_history_json` (3→4)、`s8_a_newer_project_json_wins_over_other_invalid_values`・`s8b_a_newer_history_header_does_not_open_the_whole_project` (新しい版 4→5)。 vox-core `p9_a_v1_project_opens_as_v3_and_starts_no_job_because_it_has_no_analysis`・`f046_p9_recovering_a_v2_autosave_session_starts_one_pitch_mark_job_per_pair` (3→4)、`pitch_marks_tests.rs` の `p9_a_v2_...` の history ヘッダー `[3,0,0,0]`。 vox-app `a39_the_error_window_can_be_closed_while_the_proposal_is_shown` (新しい版 4→5)。 `p3_golden_bytes_of_*` は 7 件 |

| `app_tests/menu.rs` の `m8_shortcut_text_only_on_four_items` (Task 5 で見つかった) | `expected` に `("編集", "すべての音符を選択", "Ctrl+A")` を加え、名前を `m8_shortcut_text_only_on_five_items` にする |
| `shortcut_table.rs` の `all_lists_every_action_once` | `ALL` に加えた 2 つの操作の arm と期待値 |
- 実装者は、上の表のほかに版の番号 `3`・`4` の literal を持つテストを grep で確かめ、表にないものが見つかったら止めて報告する

---

### Task 1: vox-model と vox-core — 描いたカーブの型、境界の印、has_manual_edit

**Files:**
- Modify: `crates/vox-model/src/analysis.rs` (または Create: `crates/vox-model/src/curve.rs`)、`crates/vox-model/src/lib.rs`
- Modify: `crates/vox-core/src/analysis_result.rs` (`notes_from_output`)
- Modify: `Note { .. }` を作っている各クレートのコードとテスト (表のとおり)
- vox-io の `project_format.rs` は、この task ではコンパイルを通すための最小の変更 (`note_from_json` で `curve_override: None, boundaries_edited: false`) だけにする。 版 4 は Task 2

**テスト:**
- [ ] `curve_span_needs_two_increasing_finite_points`: 点 1 つ → `None`、2 つ → `Some`。 同じ時刻・減る時刻 → `None`。 相対値が NaN・無限大 → `None`
- [ ] `curve_override_checks_range_order_and_gaps`: 空 → `None`。 `src.start` の点と `src.end − 1` の点 → `Some`。 `src.end` の点・`src.start − 1` の点 → `None`。 区間が接する (前の最後の点 = 次の最初の点) → `None`、1 フレーム離れる → `Some`。 重なる → `None`
- [ ] `ns13_has_manual_edit_sees_curve_override_and_boundaries_edited`: `curve_override` だけ → 真、`boundaries_edited` だけ → 真、どちらもなく今の値もない → 偽
- [ ] `has_manual_edit_is_true_for_each_single_manual_value_and_muted` に 2 つの場合を加える
- [ ] `notes_from_output_has_no_curve_and_no_boundary_mark`
- [ ] `ns14_reanalysis_keeps_phrases_with_a_curve_or_a_boundary_mark` (vox-core): `curve_override` だけ・`boundaries_edited` だけを持つ音符のフレーズが、「解析し直す → 音符」の後も同じ `Arc`・識別子・値で残る。 どちらも持たないフレーズは置き換わる

- [ ] RED → 実装 → GREEN → `cargo test --workspace` → clippy → コミット `feat: 描いたカーブの型と境界の印を音符に加える (#107)`

---

### Task 2: vox-io — 保存形式の版 4

**Files:**
- Modify: `crates/vox-io/src/project.rs` (移行)、`crates/vox-io/src/project_format.rs` (`NoteJson`・`note_json`・`note_from_json`)
- Modify: `crates/vox-io/src/project_tests.rs`、版の番号を持つ vox-core・vox-app のテスト (表のとおり)

**作るもの:** `## 実装計画で決めること への回答` の「版 4 の移行関数」のとおり。 `curve_override` は `null` か区間の配列、区間は点の配列、点は `[元音源時刻 (0 以上の整数), 相対値 (数値)]`。

**テスト:**
- [ ] `ns15_a_curve_and_a_boundary_mark_round_trip`: 区間 1 つと 2 つの `curve_override`、`boundaries_edited` 真を保存して開くと同じ値。 保存した `project.json` の `schema_version` と `history.bin` のヘッダーの版が 4
- [ ] `ns15_recovering_an_autosave_keeps_the_curve_and_the_mark` (vox-core の `recovery_tests.rs`)
- [ ] `ns16_v1_v2_v3_projects_open_as_v4`: どの音符も `boundaries_edited` が偽、`curve_override` が `None`。 編集履歴の版の数が変わらない
- [ ] `the_v3_to_v4_migrations_add_boundaries_edited_false_to_every_note`
- [ ] `ns17_invalid_v4_note_keys_cannot_be_opened`: `boundaries_edited` の欠落・`"true"`、`curve_override` の `0`・`[]`・点 1 つの区間・同じ時刻と減る時刻の点・`src.end` の点・`src.start − 1` の点・接する区間・重なる区間・相対値が文字列 → `project.json` は開けない、`history.bin` は編集履歴を読み込めない。 `src.start` の点・`src.end − 1` の点・1 フレーム離れる区間 → 開ける
- [ ] `ns18_version_5_is_newer`: `project.json` の版 5 と、`project.json` 版 4 で `history.bin` のヘッダー版 5 → `NewerVersion`。 版 4 は開ける
- [ ] 表の意図した変更

- [ ] RED → 実装 → GREEN → `cargo test --workspace` → clippy → コミット `feat: 保存形式を版 4 にし、描いたカーブと境界の印を保存する (#107)`

---

### Task 3: vox-app — SelectionState

**Files:**
- Create: `crates/vox-app/src/selection.rs`、Modify: `crates/vox-app/src/main.rs`
- Modify: `crates/vox-app/src/app.rs`、`timeline.rs`、`app/menu.rs`、`app/input.rs`、`app/project_flow.rs`、`guide.rs` など `selected_track`・`selection` を使う所
- Create: `crates/vox-app/src/app_tests/note_selection.rs` (`app_tests.rs` に `mod`)

**テスト:**
- [ ] `ns10_the_three_selections_are_read_from_one_selection_state` (選んだトラック・時間の範囲・選んだ音符が `SelectionState` から読める)。 既存のトラックの選択・範囲選択・範囲指定再生のテストが期待値を変えずに通る
- [ ] `selection.rs` の単体テスト: `select_only`・`toggle`・`select_range` (起点の前と後、起点なし)・`select_all`・`clear`・識別子の絞り込み (ドキュメントにある・ない、起点の扱い)
- [ ] `ns11_changing_the_target_clears_and_undo_drops_missing_ids`: 表示対象を変えると空。 Undo で選んだ音符がない版に戻ると、その識別子と (起点なら) 起点が外れ、残る音符の選択は保たれる
- [ ] `ns12_new_open_and_recover_clear_the_note_selection`

- [ ] RED → 実装 → GREEN → `cargo test --workspace` → clippy → コミット `refactor: 選択の状態を SelectionState にまとめる (#107)`

---

### Task 4: vox-app — 音符の選択の操作と見た目

**Files:**
- Create: `crates/vox-app/src/note_select_tool.rs`
- Modify: `crates/vox-app/src/app/input.rs` (`InputEvent::Press` に修飾キー、ボーカル編集の右の領域の押下を選択のツールへ)、`crates/vox-app/src/vocal_editor_view.rs` (`note_body_rect`、選んだ音符と四角の描画)、`crates/vox-app/src/app.rs`
- Modify: `crates/vox-app/src/app_tests.rs` (修飾キーつきのクリック・ドラッグの補助: `primary_button` に修飾キーを取る版)、`app_tests/note_selection.rs`

**テスト:**
- [ ] `ns1_clicking_a_note_body_selects_only_it`: 本体の上下と左右の端の内 (1 px 内側) で選ばれ、外 (1 px 外側) では選ばれない。 2 つ選んだ状態からクリックで 1 つになる。 起点になる
- [ ] `ns2_ctrl_click_toggles_and_sets_the_anchor`
- [ ] `ns3_shift_click_selects_the_range_from_the_anchor`: 起点の後と前、起点なし
- [ ] `ns4_dragging_a_rectangle_selects_touching_notes`: 本体の辺と四角の辺が接する・1 px かかる → 選ぶ、1 px 離れる → 選ばない (上下と左右のそれぞれ)。 修飾キーなし・Shift → 置き換え、Ctrl・Ctrl+Shift → 加える。 ドラッグの間、四角が描かれる。 領域の外へ出ても続く
- [ ] `ns5_empty_clicks_and_the_threshold`: 空いた場所のクリック (修飾キーなし) で空、Ctrl・Shift のクリックでは変わらない。 3 px の動きはクリック、4 px はドラッグ
- [ ] `ns8_selection_changes_neither_the_version_nor_the_history`
- [ ] `ns9_selected_notes_look_different`: 選んだ音符の輪郭が `SELECTED_NOTE_STROKE` で、選んでいない音符 (信頼度 0.5 と 0.49 のそれぞれ) と違う

- [ ] RED → 実装 → GREEN → `cargo test --workspace` → clippy → コミット `feat: ボーカル編集で音符を選べるようにする (#107)`

---

### Task 5: vox-app — Ctrl+A・Esc と「編集」メニュー

**Files:**
- Modify: `crates/vox-app/src/shortcut_table.rs` (`ShortcutAction::{SelectAllNotes, ClearNoteSelection}`、行、`ALL`)、`crates/vox-app/src/app/input.rs` (`handle_shortcuts` でボーカル編集の条件を満たすときだけその行を consume する)、`crates/vox-app/src/app/menu.rs` (「すべての音符を選択」)
- Modify: `app_tests/menu.rs` (表の意図した変更)、`app_tests/note_selection.rs`

**テスト:**
- [ ] `ns6_ctrl_a_selects_every_note_including_muted_ones`、`ns6_ctrl_a_is_not_consumed_in_text_edit_mixer_or_without_target` (選択が変わらず、キーが残る)
- [ ] `ns5_escape_clears_the_note_selection`
- [ ] `ns7_select_all_notes_menu_item`: 音符 0 個で無効、1 個で有効、`Ctrl+A` の表記、押すと Ctrl+A と同じ
- [ ] `ns8` の選択の操作に Ctrl+A・Esc・メニューを加える
- [ ] 既存の Esc を使う操作 (ダイアログを閉じるなど) が変わらない (`Key::Escape` を grep して確かめる)

- [ ] RED → 実装 → GREEN → `cargo test --workspace` → clippy → コミット `feat: Ctrl+A と Esc と「すべての音符を選択」で音符を選ぶ (#107)`

---

### Task 6: 文書 (spec.md、tech-spec、ADR、用語集)

**Files:**
- Modify: `docs/spec.md` (`## ボーカル編集` に選択の操作)
- Modify: `docs/tech-spec.md` (`## GUI の実装` の `SelectionState`、`### 音符（Note）` の `curve_override`・`boundaries_edited`・`has_manual_edit`、`## 永続化` の版 4 と移行)。 f067 の `### 音符（Note）` の記述を残す
- Create: `docs/adr/0036-curve-override-boundary-mark-and-schema-v4.md` (`docs/adr/README.md` のテンプレート。 `- 対象クレート: なし`。 PR を作る前に番号が空いているかをオーケストレーターが確かめる)。 README の索引を更新する
- Modify: `docs/glossary.md` (`SelectionState`・`Note::has_manual_edit` の行を改め、`NoteSelection`・起点の音符・`CurveOverride`・`CurveSpan`・`boundaries_edited` の行を加える)

- [ ] `pwsh scripts/check-adr.ps1` が通る
- [ ] コミット `docs: 音符の選択と保存形式の版 4 を文書に書く (#107)`

---

### 最後の確認 (オーケストレーター)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`、`pwsh scripts/check-adr.ps1`
