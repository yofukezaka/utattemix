# f075 ほかの歌ってみたボーカルの半透明の音符と鍵盤の枠 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集に、表示対象でない歌ってみたボーカルのトラックの音符を半透明で重ね、クリックでそのトラックに切り替え、音高のドラッグ中は左の列に音符と同じ縦の範囲の枠を出す。

**Architecture:** `VoxApp` が半透明に描くトラック (`overlay_tracks`) を 1 か所で求め、描画 (`VocalEditorView::overlays`) と当たり判定 (`NoteSelectEnv::overlays`) の両方に渡す。 `NoteSelectTool` は表示対象の音符の本体に当たらない押下で半透明の音符を覚え、ドラッグにならずに離したらトラックを返す。 `VoxApp` はトラック一覧の行のクリックと同じ手順で選び、縦の表示位置の合わせ直しだけを止める。 鍵盤の枠は `NoteSelectTool` の音高のドラッグの掴んだ音符から、今の版の有効な中心音高で描く。

**Tech Stack:** Rust、egui 0.38、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-15-f075-other-vocal-overlay.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`## 合意要件` 11〜13、`### トラックを選ぶ操作`、`### ボーカル編集の同じ領域を触る feature`)、Issue #167。

## Global Constraints

- 半透明の音符の対象: 役割が歌ってみたボーカル (`TrackRole::CoverVocal`)、解析結果あり、`visible == true`、ソースが登録済み、表示対象 (`vocal_editor_target`) でないトラック。 ミュート・ソロは見ない。 表示対象がないときは描かない
- 位置: そのトラック自身の `TrackTimebase::new(source.sample_rate, track.offset)` で横、表示対象と同じ `PitchAxis` で縦。 本体は `note_body_rect` と同じ (有効な中心音高 `note.center.effective()`、高さ 16 px、角の丸み 3)
- 描く順: 段の背景 → 無声区間の帯 → **半透明の音符** → 表示対象の音符 → カーブ → 再生位置 → 範囲の四角。 半透明のトラックどうしは `track_list::display_order` の順 (後のトラックが前面)
- 半透明の音符には、手で直した線・選択の枠・破線・ピッチカーブ・チェック・ホバーの文を描かない。 無音・信頼度の低さも描き分けない
- 色: 塗り `Color32::from_rgba_unmultiplied(0xB4, 0xBC, 0xCC, 56)`、輪郭 1 px `Color32::from_rgba_unmultiplied(0xB4, 0xBC, 0xCC, 110)` (`StrokeKind::Inside`)。 定数名 `OVERLAY_NOTE_RGB`・`OVERLAY_NOTE_FILL_ALPHA` (56)・`OVERLAY_NOTE_OUTLINE_ALPHA` (110)
- 半透明の音符のクリック (動き 4 px 未満、修飾キーに依らない) → そのトラックを `select_track` と同じ手順で選び、縦の表示位置 (縦のスクロール量と縦の拡大率) は変えない。 当たり判定は表示対象の音符の本体 (と `edge_body`) が優先、半透明どうしは前面 (後に描いた) が優先
- 半透明の音符からの 4 px 以上のドラッグは、空いた場所からのドラッグ (範囲のドラッグの選択) と同じ。 右クリック・中クリックは空いた場所と同じ
- 鍵盤の枠: 表示対象の音符の音高のドラッグ (閾値を超えて `NoteDrag` を始めた後) の間だけ、左の列 (`keys`) の幅いっぱいに、掴んだ音符の今の版 (トランザクションの仮の版) の有効な中心音高を中心とした高さ 16 px の枠。 線 2 px、色 `SELECTED_NOTE_STROKE`、`StrokeKind::Inside`、角の丸みなし、塗りなし。 音名の文字の後に描く。 定数名 `KEY_FRAME_STROKE_WIDTH` (2.0)
- テストの期待値は literal。 境界は両側の値で確かめる
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| 色と不透明度、無音・信頼度の低い音符 | Global Constraints の値。 無音・信頼度の低い音符も同じ見た目 |
| 描画に渡す値と走査 | `pub struct OverlayTrack<'a> { pub id: TrackId, pub timebase: TrackTimebase, pub analysis: &'a VocalAnalysis }` を `vocal_editor_view.rs` に足し、`VocalEditorView` に `pub overlays: &'a [OverlayTrack<'a>]` を足す。 `VoxApp::overlay_tracks(&self, document: &'d Document) -> Vec<OverlayTrack<'d>>` で描画と当たり判定の両方が同じ列を使う。 走査は表示対象の音符と同じく全音符を回し、`note_rect` (領域の外は `None`) で捨てる (今の表示対象の描画と同じ方法。 索引は作らない) |
| 当たり判定の並べ方 | `NoteSelectEnv` に `pub overlays: &'a [(TrackId, Rect)]` (描く順) を足す。 `VoxApp::overlay_body_rects()` が前のフレームの右の領域で作る。 `NoteSelectTool::on_press` は `pressed_on` と `edge_body` がともに `None` のときだけ、`overlays` を後ろから探して `pressed_overlay: Option<TrackId>` に入れる。 `on_click` で `pressed_overlay` が `Some` なら、選択を変えず (空いた場所のクリックの選択の解除もしない)、`clicked_track` に入れる。 `pub fn take_clicked_track(&mut self) -> Option<TrackId>`。 `on_drag_start` 以降は `pressed_overlay` を見ない (空いた場所からのドラッグのまま) |
| 縦の表示位置を変えない切り替え | `VocalEditorState::keep_position_for(&mut self, target: TrackId)`: `last_target = Some(target)`、`last_had_notes = true` にする (次の `prepare` で置き直さない)。 `VoxApp::select_track_from_overlay(id)`: トラックがドキュメントにあれば `select_track(id)` のあと `keep_position_for(id)`。 `input.rs` の左ボタンの `Release` の処理のあとに `note_select.take_clicked_track()` を取り出して呼ぶ |
| 鍵盤の枠 | `NoteSelectTool::grabbed_note(&self) -> Option<(TrackId, NoteId)>` (`drag` が `Some` の間だけ)。 `VocalEditorView` に `pub key_frame: Option<Cents>` を足し、`show_vocal_editor` が今の版から掴んだ音符の `center.effective()` を入れる (`draw_mode` の間は `drag` がないので出ない)。 `paint_keys` の後に `paint_key_frame(painter, keys, axis, cents)` |
| 意図した変更に当たるテスト | 歌ってみたボーカルのトラックを 2 つ以上読み込み、音符の領域や左の列の図形の数・並びを literal で確かめて落ちるテストだけ、半透明の音符・枠の分を足して改める。 それ以外の assert が落ちたら改めずに報告する。 改めたテストを報告に列挙する |
| 確かめる手段と置き場所 | すべて `cargo test`。 描画の図形は既存の音符の描画のテストと同じ方法 (描いた図形を取り出して数・位置・色を literal で比べる) で、新しい `crates/vox-app/src/app_tests/other_vocal_overlay.rs` に置く (`app_tests.rs` に `mod other_vocal_overlay;`)。 純粋な部分 (`keep_position_for`、`NoteSelectTool` の半透明の押下) は各ファイルの単体テスト |

## Review Focus

1. 半透明の音符のトラックを押してから離すまでに Undo などでそのトラックが消えた・表示対象が変わった → 選ばない (`select_track_from_overlay` はトラックがあるときだけ選ぶ)。 Task 2 に入れる
2. 半透明の音符をクリックして切り替えた直後に、そのトラックの音符をドラッグ → 縦の位置が動かないまま音高のドラッグができる (P1 の「続けて編集できる」)。 Task 2 に入れる
3. 半透明のトラックを非表示にした直後のフレーム → 描かれず、クリックも当たらない (描画と当たり判定が同じ `overlay_tracks` を使う)。 Task 1・2 に入れる
4. 縦の拡大率を変えた状態で半透明の音符をクリック → 縦の拡大率もスクロール量も変わらない。 Task 2 に入れる
5. 音高のドラッグ中に Esc で取り消す → 枠が同じフレームで消える。 カーブを描くモードのドラッグでは出ない。 Task 3 に入れる

---

### Task 1: 半透明の音符を描く

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`OverlayTrack`、`VocalEditorView::overlays`、`paint_overlay_notes`)
- Modify: `crates/vox-app/src/app.rs` (`overlay_tracks`、`show_vocal_editor`)
- Modify: 当たる既存テスト
- Test: `crates/vox-app/src/app_tests/other_vocal_overlay.rs` (新規)

**Interfaces:**
- Produces: `OverlayTrack<'a> { id, timebase, analysis }`、`VocalEditorView::overlays`、`VoxApp::overlay_tracks(&self, document) -> Vec<OverlayTrack<'_>>`

- [ ] **Step 1: テストを書く**
  - `o1_other_cover_vocal_notes_are_drawn_translucent`: 歌ってみたボーカル 2 つ (A を表示対象、B は開始位置補正を A と違う値にする)。 B の音符が、B の開始位置補正に従う x の範囲と有効な中心音高の y に、Global Constraints の塗りと輪郭の色で描かれる (位置は literal)。 A の音符は今までどおりの色
  - `o1_hidden_unanalyzed_and_other_role_tracks_are_not_drawn`: B を非表示 → 描かない、表示に戻す → 描く (両側)。 解析結果のない歌ってみたボーカル、カラオケのトラックの音符は描かない。 歌ってみたボーカルが 1 つだけのとき、図形の数と並びが f075 の前と同じ (R1)
  - `o1_mixer_or_no_target_draws_nothing`: 下段がミキサーのとき、表示対象がないとき描かない
  - `o2_overlay_is_behind_and_has_no_decorations`: A と B の音符が重なる位置で、B の図形が A の図形より前に (奥に) 並ぶ。 B に手で直した値・補正済み (チェックが出る条件)・選択を持たせても、手で直した線・選択の枠・破線・チェックの図形がない。 B のピッチカーブを描かない
  - Review Focus 3: B を非表示にした直後のフレームで描かない
- [ ] **Step 2:** FAIL を確かめる (コンパイルエラーは RED と認めない。 先にスタブを置く)
- [ ] **Step 3: 実装する** (回答の表と Global Constraints のとおり)
- [ ] **Step 4:** 当たる既存テストを改める (回答の表の範囲だけ。 一覧を報告に)
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 6:** コミット `feat: ほかの歌ってみたボーカルの音符を半透明で重ねる`

### Task 2: 半透明の音符のクリックでトラックを切り替える

**Files:**
- Modify: `crates/vox-app/src/note_select_tool.rs`、`crates/vox-app/src/app/input.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/vocal_editor.rs`
- Test: `app_tests/other_vocal_overlay.rs`、`note_select_tool.rs`・`vocal_editor.rs` の単体テスト

**Interfaces:**
- Consumes: Task 1 の `overlay_tracks`
- Produces: `NoteSelectEnv::overlays: &[(TrackId, Rect)]`、`NoteSelectTool::take_clicked_track()`、`VocalEditorState::keep_position_for(TrackId)`、`VoxApp::overlay_body_rects() -> Vec<(TrackId, Rect)>`、`VoxApp::select_track_from_overlay(TrackId)`

- [ ] **Step 1: テストを書く**
  - 単体: `keep_position_for(B)` のあと `prepare(Some(B), ..)` で縦のスクロール量が変わらない。 `keep_position_for` なしで `prepare(Some(B), ..)` → 置き直す (両側)。 `NoteSelectTool`: 表示対象の本体に当たらず半透明に当たる押下 → クリックで `take_clicked_track() == Some(B)`、選択は変わらない。 表示対象の本体にも当たる → `None`。 2 つ重なる → 後の方
  - `p1_clicking_an_overlay_note_selects_its_track_and_keeps_the_view`: B の音符の本体を押して 3 px 動かして離す → `selection.track == Some(B)`、表示対象が B、音符の選択はトラック一覧で B を選んだときと同じ (前の A の選択が残らない)、縦のスクロール量と縦の拡大率が押す前と同じ (Review Focus 4: 縦の拡大率を変えておく)。 続けて B のその音符を上へドラッグすると音高が変わる (Review Focus 2)。 A の音符が半透明で描かれる。 Shift・Ctrl を押したクリックも同じ。 4 px 動かして離す → トラックは変わらず、範囲のドラッグの選択になる (A の音符で範囲に触れるものが選ばれる)、ドキュメントと履歴は変わらない
  - `p2_target_note_wins_and_front_overlay_wins`: A と B の本体が重なる位置のクリック → A の音符の操作 (A の音符が選ばれ、トラックは A のまま)。 A の本体の端の 1 px 外で B の本体の中 → B が選ばれる。 B と C (3 つ目の歌ってみたボーカル) が重なる位置 → 前面 (`display_order` で後) のトラック
  - `o3_overlay_notes_are_not_editable`: すべて選択、範囲のドラッグ (B の音符だけに触れる四角) → 音符の選択に B の音符が入らない。 矢印キー・Delete・分割・結合で B のドキュメントが変わらない。 B の音符の上の右クリックはメニューを開かない (空いた場所と同じ)。 B の本体の端の内と外のクリック (外は空いた場所のクリック = 選択の解除)
  - Review Focus 1: B を押した後、離す前に Undo で B を消す → 選ばない
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (回答の表のとおり)
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 5:** コミット `feat: 半透明の音符のクリックでトラックを切り替える`

### Task 3: 鍵盤の枠と文書

**Files:**
- Modify: `crates/vox-app/src/note_select_tool.rs` (`grabbed_note`)、`crates/vox-app/src/vocal_editor_view.rs` (`key_frame`、`paint_key_frame`)、`crates/vox-app/src/app.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`
- Test: `app_tests/other_vocal_overlay.rs`

- [ ] **Step 1: テストを書く**
  - `b1_pitch_drag_draws_a_key_frame`: 音符を押して 3 px 上へ動かした時点 → 枠なし。 4 px 上へ → 左の列に、掴んだ音符の今の有効な中心音高の y を中心に高さ 16 px、左の列の幅いっぱい、色 `SELECTED_NOTE_STROKE`、2 px の枠 (位置は literal)。 さらに動かすと枠も動く (「半音に合わせる」ON で半音ごと、OFF で連続)。 2 つ選んでドラッグしても枠は 1 つ (掴んだ音符)。 離す → 消える。 Esc で取り消す → 消える (Review Focus 5)
  - `b2_other_operations_draw_no_key_frame`: 矢印キーの音高の変更、「カーブを描く」ON のドラッグ、空いた場所からの範囲のドラッグ、開始位置の操作 (あれば) では枠なし
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 文書** (feature doc の `### 文書` のとおり。 spec.md の `## ボーカル編集` の表示内容・操作・鍵盤の枠、tech-spec.md の `## GUI の実装` の音符の領域の描く順と当たり判定、glossary.md に `OverlayTrack`・`overlay_tracks`・`key_frame`・`keep_position_for` などの行と「ボーカル編集の描画」の行)。 書く値がコードと一致することを確かめる
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 6:** コミット `feat: 音高のドラッグ中に鍵盤の枠を出し、仕様に書く`
