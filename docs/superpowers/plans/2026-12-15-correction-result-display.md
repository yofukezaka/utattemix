# f072 補正結果のホバーの文とチェック Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集の元の位置の線 (f063) をやめ、音符へのホバーで元の高さ (補正の後は補正後の音名まで) を文で出し、補正をかけた後のトラックで半音 (キーの音) に合った音符の左端に緑のチェックを描く。

**Architecture:** 文とチェックの判定は egui の型を持たない純粋な関数 (`crates/vox-app/src/correction_result.rs`) に置き、`Note` に「手で直した音符」の判定メソッドを足す (vox-model)。 描画は `vocal_editor_view.rs` の `paint_notes` に音符ごとのチェックを加え、ホバーの文は `App::show_vocal_editor` が Tooltip の順位の層に描く。

**Tech Stack:** Rust、egui 0.38 / eframe、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-15-f072-correction-result-display.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (design doc の `### 補正をかけた後の判定`、`### 補正の結果の表示とガイドの範囲`、`### ボーカル編集の同じ領域を触る feature`)、Issue #164。

## Global Constraints

- 文の形 (区切りは半角の空白 1 つ、矢印は `→` U+2192): `元の高さ <元の音名>`、`元の高さ <元の音名> <ずれ>`、`元の高さ <元の音名> → <補正後の音名>`、`元の高さ <元の音名> <ずれ> → <補正後の音名>`
- 音名はシャープ (半角 `#`) の英字とオクターブ番号。 MIDI 60 (6000 セント) が `C4`。 フラットは使わない
- 最も近い半音は `vox_model::correction_target(cents, None)` と同じ規則 (ちょうど中間は高い方)。 自前で別の丸めを書かない
- ずれ: `(center.base − 元の半音) ÷ 100` を小数 1 桁に四捨五入 (ちょうど中間は 0 から遠い方)。 `+0.0`/`-0.0` になるときは書かない
- チェックの色は `theme::DONE_GREEN`。 表示だけで当たり判定に入れない
- 補正の済み = `Document::auto_pitch().is_some()` かつ表示対象のトラックに `center.auto.is_some()` の音符が 1 つ以上 (手で直した音符も数える)
- 有効な中心音高は `note.center.effective()` を使う (f080 が後で差し替える。 呼ぶ箇所を `correction_result.rs` の中に集める)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| ホバーの文を出す方法・待ち時間・大きさ・色・位置 | `egui::Tooltip` は使わない (応答 `Response` と遅延・ポインターの静止の判定を持ち、描く版のドキュメントと当たり判定の四角から直接決める本 feature の条件と合わないため)。 `ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("vocal_editor_hover_text")))` に、角の丸み 4 px・内側の余白 横 6 px 縦 4 px の背景 (`visuals.window_fill`、枠 `visuals.window_stroke`) と、`FontId::proportional(13.0)`・`visuals.text_color()` の文字を描く。 待ち時間なし (条件を満たしたフレームから出す)。 位置は背景の左上をポインター + (14, 18) px に置き、`ctx.content_rect()` からはみ出すときは右端・下端に収まるよう左・上へずらす |
| 音名・ずれ・文の関数の名前と置き場所 | 新しいモジュール `crates/vox-app/src/correction_result.rs` に egui の型を持たない純粋な関数として置く (Task 1 の Interfaces) |
| チェックの形・余白・切り方・描く順 | 開いた折れ線 3 点 (`PathShape::line`)、線の太さ 2 px、幅 9 px・高さ 7 px、本体の左端から 3 px の余白、本体の縦の中央にそろえる。 点は `(L+3, C)`、`(L+6.5, C+3.5)`、`(L+12, C−3.5)` (L は本体の左端、C は本体の縦の中央)。 `painter.with_clip_rect(body ∩ painter.clip_rect())` で本体の範囲に切る。 描く順は音符ごとに 塗り → 手で直した線 → 輪郭 → チェック |
| 手で直した音符の判定のメソッドの名前 | `Note::is_hand_edited(&self) -> bool` (vox-model。 f080 も使う) |
| 補正の済みを求める関数の置き場所と計算 | `correction_result::correction_applied(document: &Document, track: TrackId) -> bool`。 `show_vocal_editor` が描くフレームごとに 1 回呼ぶ (表示対象のトラックの音符を 1 回なめる。 キャッシュしない) |
| `correction_line.rs` の BL3 の置き場所 | BL3 の 2 テストを `app_tests/manual_line.rs` に移し、元の位置の線の判定を除いて手で直した線の判定だけを残す。 `correction_line.rs` は消す |
| 検証項目の確かめ方・期待値・置き場所 | すべて `cargo test`。 純粋な関数は `correction_result.rs` の `#[cfg(test)]`、`is_hand_edited` は `vox-model` の `analysis.rs` のテスト、画面は新しい `app_tests/correction_result.rs`。 D1 は Task 4 の grep。 R1 は `cargo test --workspace` の全件成功 |

## Review Focus

1. ホバーした位置にポップアップ (音符のメニュー、浮動ウィンドウ) が重なっている → 文を出さない (`ctx.rect_contains_pointer(ui.layer_id(), area)` で層の重なりを見る)。 Task 3 にテストを置く
2. 本体が右の領域の外 (左の列・声の大きさの欄) にはみ出した音符で、ポインターが領域の外にある → 文を出さない。 Task 3 にテストを置く
3. 幅が 0〜1 px の音符 (極端な縮小) → チェックを切って描き、パニックしない。 Task 2 にテストを置く
4. ウィンドウの右下の端でホバー → 文の背景がウィンドウの中に収まる。 Task 3 にテストを置く
5. 負のオクターブ (MIDI 0 未満) → `C-1`、`B-2` のように `div_euclid` で番号を振る。 Task 1 にテストを置く

---

### Task 1: 手で直した音符の判定と、補正の結果の純粋な関数

**Files:**
- Modify: `crates/vox-model/src/analysis.rs` (`impl Note` に `is_hand_edited` を足し、同ファイルのテストに単体テストを足す)
- Create: `crates/vox-app/src/correction_result.rs`
- Modify: `crates/vox-app/src/main.rs` (または `mod` 宣言のある場所) に `mod correction_result;`

**Interfaces:**
- Produces:
  - `vox_model::Note::is_hand_edited(&self) -> bool` — `center.manual.is_some() || curve_override.is_some() || modulation_scale.effective() != 1.0 || drift_scale.effective() != 1.0 || muted`。 doc コメントに合意要件 20 の 4 条件であること、`has_manual_edit` (手で直した線の範囲) と違うことを書く
  - `correction_result::pitch_name(semitone: i64) -> String`
  - `correction_result::hover_text(note: &Note, applied: bool) -> String`
  - `correction_result::shows_check(note: &Note, key: Option<MusicalKey>) -> bool` — `!note.is_hand_edited()` かつ `|effective − correction_target(effective, key)| <= 5.0` セント (補正の済みは呼ぶ側が見る)
  - `correction_result::correction_applied(document: &Document, track: TrackId) -> bool`
  - 有効な中心音高はモジュール内の 1 つの私的関数 `fn effective_center(note: &Note) -> Cents` (中身は `note.center.effective()`) を通して読む (f080 の差し替え口)

- [ ] **Step 1: `is_hand_edited` の失敗するテストを書く** (`analysis.rs` のテスト)。 既定の音符 (手動値なし) を基に 1 つずつ変える:
  - 手動値なし → `false`
  - `center.manual = Some(Cents(6000.0))` (解析値と同じ値でも) → `true`
  - `curve_override = Some(..)` → `true`
  - `modulation_scale.manual = Some(0.5)` → `true`、`Some(1.0)` → `false` (100% は境界の内側)
  - `drift_scale.manual = Some(1.5)` → `true`、`Some(1.0)` → `false`
  - `muted = true` → `true`
  - `timing.manual = Some(..)` だけ → `false`、`boundaries_edited = true` だけ → `false`、`gain_db.manual = Some(-3.0)` だけ → `false` (いずれも `has_manual_edit()` は `true` であることも同じテストで assert する)
- [ ] **Step 2:** `cargo test -p vox-model is_hand_edited` で FAIL (未定義) を確かめる
- [ ] **Step 3:** `is_hand_edited` を実装する
- [ ] **Step 4:** `correction_result.rs` の失敗するテストを書く (音符は `center.base` などを直接置いて作る):
  - `pitch_name`: `60→"C4"`、`61→"C#4"`、`59→"B3"`、`71→"B4"`、`72→"C5"`、`63→"D#4"`、`66→"F#4"`、`68→"G#4"`、`70→"A#4"`、`0→"C-1"`、`-1→"B-2"`
  - `hover_text(_, false)` (補正の前の形):
    - base 5970 → `"元の高さ C4 -0.3"`
    - base 6000 → `"元の高さ C4"`
    - base 6004.9 → `"元の高さ C4"`、6005.0 → `"元の高さ C4 +0.1"`、5995.1 → `"元の高さ C4"`、5995.0 → `"元の高さ C4 -0.1"` (5 セントの境)
    - base 6015.0 → `"元の高さ C4 +0.2"`、6014.9 → `"元の高さ C4 +0.1"`、5985.0 → `"元の高さ C4 -0.2"` (小数 1 桁の中間)
    - base 6050.0 → `"元の高さ C#4 -0.5"`、6049.9 → `"元の高さ C4 +0.5"` (半音の中間)
    - base 5900 → `"元の高さ B3"` (B と C の境)
    - auto や manual があっても `false` なら矢印を出さない: base 5970・auto 5900 → `"元の高さ C4 -0.3"`
  - `hover_text(_, true)` (補正の後の形):
    - base 5970・auto 5900 → `"元の高さ C4 -0.3 → B3"`
    - base 6000・auto 6000 → `"元の高さ C4 → C4"`
    - base 6000・auto なし → `"元の高さ C4 → C4"`
    - base 5970・auto 5900・manual 6200 → `"元の高さ C4 -0.3 → D4"`
    - base 6000・auto 6050 → `"元の高さ C4 → C#4"`、auto 6049.9 → `"元の高さ C4 → C4"` (有効な中心音高の中間)
  - `shows_check(_, None)`: effective 6005.0 → `true`、6005.1 → `false`、5995.0 → `true`、5994.9 → `false`、6000.0 → `true`
  - `shows_check(_, Some(C major))`: effective 6200 → `true`、6100 → `false` (音階の外の半音)、6205.0 → `true`、6205.1 → `false`
  - `shows_check` と手で直した音符: effective 6000 で `center.manual = Some(6000)` → `false`、`muted` → `false`、`curve_override` あり → `false`、`modulation_scale.manual = Some(0.5)` → `false`、`modulation_scale.manual = Some(1.0)` → `true`、`timing.manual` だけ → `true`、`boundaries_edited` だけ → `true`、`gain_db.manual` だけ → `true`
  - `correction_applied`: 記録なし・auto ありの音符 → `false`。 記録あり・表示対象のトラックに auto の音符 1 つ → `true`。 記録あり・表示対象のトラックに auto なし (ほかのトラックだけ auto あり) → `false`。 記録あり・auto を持つ音符が `center.manual` も持つだけ → `true`。 記録あり・auto 6000 == base 6000 (補正率 0%) → `true`。 存在しないトラック ID → `false`
- [ ] **Step 5:** `cargo test -p vox-app correction_result` で FAIL を確かめる
- [ ] **Step 6:** 関数を実装する。 半音は `correction_target(cents, None).0 / 100.0` を `i64` にしたもの。 ずれは `tenths = ((base − 100·semitone) / 10.0).round()` (`f64::round` は中間を 0 から遠い方へ丸める) を整数にし、0 なら書かず、そうでなければ符号と `abs / 10`・`abs % 10` で `+0.3` の形にする
- [ ] **Step 7:** テストが PASS することを確かめ、`cargo clippy --workspace --all-targets -- -D warnings` を通す。 Task 1 の時点では本番のコードから使わない関数があるので、`mod correction_result;` の宣言に `#[cfg_attr(not(test), allow(dead_code))]` を付ける (Task 3 の最後で外す)
- [ ] **Step 8:** コミット `feat: 手で直した音符の判定と補正の結果の文・チェックの判定を足す`

### Task 2: 元の位置の線をやめ、チェックを描く

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`ORIGINAL_POSITION_COLOR`・`ORIGINAL_POSITION_WIDTH`・`moved_by_correction`・`paint_original_position_lines` とその単体テスト (`moved_by_correction_*`) を消す。 `VocalEditorView` にフィールドを足し、`paint_notes` でチェックを描く)
- Modify: `crates/vox-app/src/app.rs` (`show_vocal_editor` で新しいフィールドを渡す)
- Delete: `crates/vox-app/src/app_tests/correction_line.rs` (と `app_tests.rs` の `mod correction_line;`)
- Modify: `crates/vox-app/src/app_tests/manual_line.rs` (BL3 の 2 テストを移す)
- Create: `crates/vox-app/src/app_tests/correction_result.rs` (と `mod correction_result;`)

**Interfaces:**
- Consumes: `correction_result::{shows_check, correction_applied}`
- Produces: `VocalEditorView` の新しいフィールド `pub check_key: Option<Option<MusicalKey>>` — 補正の済みが真なら `Some(ドキュメントの今のキー)`、偽なら `None` (チェックを描かない)。 Task 3 は同じ `correction_applied` の結果を使う

テストの共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、100 px/秒、19 px/半音)。 中心 6000 セントの音符の本体は y 33.5〜49.5 (中心 41.5)。 識別子 1 は start 48000・len 24000 で x 100〜150。 補正の記録は `with_auto_pitch(Some(AutoPitchRecord { key: None, reanalyzed: false }))` の版を置いて作る (`auto_correction.rs` の `set_record` と同じやり方。 共有の helper にしてよい)。 チェックは「色 `#5FD38D` (`DONE_GREEN`) の開いた 3 点の `PathShape`」で見つける。 切る範囲を確かめるため、`harness.output().shapes` の `ClippedShape::clip_rect` を返す helper を足す。

- [ ] **Step 1: 失敗するテストを書く** (`app_tests/correction_result.rs`)
  - `c1_no_original_position_line_is_drawn`: base 6000・auto 6100・manual なしの音符 (f063 で線があった音符) と、選んだ・無音・信頼度 0.2 の同じ音符を置き、記録ありの版で、色 `Color32::from_rgba_unmultiplied(0xC8, 0xCC, 0xD6, 0x80)` の `LineSegment` が 0 本。 auto == base の音符の版でも 0 本
  - `k1_check_is_drawn_within_5_cents_without_key`: 記録あり・キーなし。 auto 6005.0 の音符 (識別子 1、x 100〜150) と auto 6005.1 の音符 (識別子 2、x 200〜250) → チェックは 1 つだけで、その左端の点の x が `area.left + 103.0` (識別子 1 の側)。 別の場面で auto 6000.0 の音符 (識別子 1) のチェックの 3 点が、右の領域の左上から `(103.0, 41.5)`、`(106.5, 45.0)`、`(112.0, 38.0)` (許容差 0.01)
  - `k1_with_key_only_scale_notes_get_the_check`: 記録あり・ドキュメントのキー C major。 auto 6200 → チェックあり、auto 6100 → なし
  - `k2_unmoved_notes_get_the_check_and_hand_edited_notes_do_not`: 記録あり。 auto 6000 == base の音符 → あり、auto なし base 6000 の音符と auto 6100 の音符の組で、auto なしの音符 → あり (auto を持つ音符がトラックにあるので済みは真)。 manual 6000 → なし、無音 → なし、揺れ 50% → なし、揺れ 100% (manual Some(1.0)) → あり、timing.manual だけ → あり (手で直した線も 1 本ある)、`boundaries_edited` だけ → あり、gain_db.manual だけ → あり
  - `k3_no_check_without_correction_applied`: 記録なし・auto 6000 の音符 → なし。 記録あり・表示対象のトラックに auto なし (2 本目の歌ってみたボーカルのトラックにだけ auto) → なし。 記録あり・2 つの音符の一方を manual にしても、もう一方 (auto あり・手で直していない) のチェックは残る
  - `k3_check_disappears_after_clear_and_undo`: 補正のコマンドで補正をかける → あり。 `ClearPitchCorrection` (取り消し) → なし。 Undo → あり。 もう一度 Undo (補正の前) → なし。 Redo → あり。 描いたカーブを持つ音符の `center.auto` が取り消し後に残る場合も、取り消し後はチェックなし
  - `k4_check_is_clipped_to_the_body_and_drawn_on_selected_and_weak_notes`: チェックの `clip_rect` が本体 (x 100〜150、y 33.5〜49.5) に含まれる。 選んだ音符・信頼度 0.2 の音符にも 1 つずつ。 len 480 (幅 1 px) の音符にもチェックの図形があり、`clip_rect` の幅が 1.0 以下
  - `k4_pressing_the_check_selects_the_note`: チェックの点 `(106.5, 41.5)` を押して離すと、音符 1 だけが選ばれる (本体を押したときと同じ)
  - `k5_other_vocal_tracks_get_no_check`: 歌ってみたボーカルのトラックを 2 本置き、表示対象でないトラックの音符 (auto 6000) の位置にチェックがない (表示対象のトラックの音符の数だけチェックがある)
- [ ] **Step 2:** BL3 の 2 テスト (`bl3_auto_only_note_has_no_manual_mark_until_manual_is_added`、`bl3_applying_a_manual_pitch_edit_replaces_the_line_with_the_mark`) を `manual_line.rs` に移し、元の位置の線の assert (`has_original_line`、`original_line_count`) を消して、手で直した線 (`mark_lefts`) の assert だけを残す。 テスト名から `replaces_the_line_with_the` を `adds_the` に変える。 ほかの BL1・BL2 のテストは `correction_line.rs` ごと消す
- [ ] **Step 3:** `cargo test -p vox-app correction_result` で FAIL を確かめる (C1 は線があるので FAIL、K はチェックがないので FAIL)
- [ ] **Step 4:** 実装する。 `paint` から `paint_original_position_lines` の呼び出しと関連の定数・関数・単体テストを消す。 `paint_notes` の音符ごとの輪郭のあとに、`view.check_key` が `Some(key)` で `shows_check(note, key)` なら `paint_check(painter, body)` を呼ぶ (`body` は `note_body_rect`、`painter.with_clip_rect(body.intersect(painter.clip_rect()))` で描く)。 定数 `CHECK_PADDING_LEFT = 3.0`、`CHECK_WIDTH = 9.0`、`CHECK_HEIGHT = 7.0`、`CHECK_STROKE_WIDTH = 2.0`。 `paint_notes` の doc コメントから元の位置の線の記述を消す。 `app.rs` の `show_vocal_editor` で `correction_applied(&document, track.id)` を求め、`check_key` を渡す
- [ ] **Step 5:** `cargo test -p vox-app` がすべて PASS
- [ ] **Step 6:** コミット `feat: 元の位置の線をやめ、補正に合った音符にチェックを描く`

### Task 3: ホバーの文

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`pub fn hovered_note(rects: &[(NoteId, Rect)], pos: Pos2) -> Option<NoteId>` を足す。 中身は `note_select_tool.rs` 340〜341 行と同じ「後ろから探して `Rect::contains`」。 `paint_hover_text(ctx, pos, text)` を足す)
- Modify: `crates/vox-app/src/app.rs` (`show_vocal_editor` の描画のあとに文を出す)
- Modify: `crates/vox-app/src/app_tests/correction_result.rs`

**Interfaces:**
- Consumes: `correction_result::{hover_text, correction_applied}`、Task 2 の `correction_applied` の結果
- Produces: なし

出す条件: 表示対象のトラックの解析とソースがある、`ui.ctx().rect_contains_pointer(ui.layer_id(), area)` が真 (右の領域の中で、ほかの層に隠れていない)、`ctx.input(|i| !i.pointer.any_down())`、このフレームの幾何 (`area`・`timeline.viewport`・`vocal_editor.axis`) で求めた本体の四角に `hovered_note` が当たる。 文は描く版のドキュメントの音符から `hover_text(note, applied)` で作る。

- [ ] **Step 1: 失敗するテストを書く** (`fixture.hover(pos)` のあと `painted_texts()` を見る)
  - `h0_before_correction_the_text_has_only_the_original_pitch`: 記録なし・base 5970 の音符の中央 → `"元の高さ C4 -0.3"` がある。 base 6000 → `"元の高さ C4"`。 記録あり・表示対象のトラックに auto なし (ほかのトラックにだけ auto) でも base 5970 → `"元の高さ C4 -0.3"` (矢印なし)
  - `h1_text_appears_only_inside_the_body_without_buttons`: 本体 x 100〜150・y 33.5〜49.5 の音符。 (100.0, 41.5) と (150.0, 41.5) と (125, 33.5)・(125, 49.5) → 文あり (`Rect::contains` は端を含む)。 (99.0, 41.5)・(151.0, 41.5)・(125, 32.5)・(125, 50.5) → `元の高さ` で始まる文なし。 本体の上で左ボタンを押したまま (`harness` に press だけ送る) → なし、離したあと → あり
  - `h1_text_form_follows_the_correction_state`: 補正のコマンドで補正 → `→` を含む形。 取り消し → 矢印なし。 Undo → 矢印あり。 Redo (取り消し) → なし。 「選択中の音符の補正を消す」で表示対象のトラックの auto が 0 になったら → なし。 補正の後に全音符へ manual を置いても → 矢印あり
  - `h2_deviation_and_original_name_on_screen`: base 6005.0 → `"元の高さ C4 +0.1"`、6004.9 → `"元の高さ C4"`、6050.0 → `"元の高さ C#4 -0.5"` (純粋な関数の網羅は Task 1。 画面では経路を確かめる)
  - `h3_corrected_name_uses_the_effective_center`: 記録あり。 base 5970・auto 5900 → `"元の高さ C4 -0.3 → B3"`。 base 6000・auto 6000 → `"元の高さ C4 → C4"`。 base 5970・auto 5900・manual 6200 → `"元の高さ C4 -0.3 → D4"` (本体は 6200 の位置 y −4.5〜11.5 にあるので、その中央をホバーする)
  - `h4_black_keys_use_sharps`: base 6100 → `"元の高さ C#4"`。 どの文にも `♭` と `b` の音名表記 (`Db` など) がない
  - `h5_only_the_target_track_notes_show_text_and_the_front_note_wins`: 表示対象でない歌ってみたボーカルのトラックにだけある音符の位置 → 文なし。 表示対象のトラックで本体が重なる 2 音符 (識別子 1 base 5970 が先、識別子 2 base 6000 が後、同じ x・y) の重なりの位置 → `"元の高さ C4"` (後に描いた方) だけ
  - Review Focus の 1: 音符の上で音符のメニュー (右クリック) を開き、メニューの項目の上 (音符の本体と重なる位置) にポインターを置く → 文なし
  - Review Focus の 2: 本体が右の領域の左端の外まで伸びた音符で、左の列 (領域の外、本体の四角の中) にポインター → 文なし
  - Review Focus の 4: 右の領域の右下の隅の近くの音符をホバー → 文 (`Shape::Text`) の `visual_bounding_rect()` が `ctx.content_rect()` に含まれる
- [ ] **Step 2:** `cargo test -p vox-app correction_result` で FAIL を確かめる
- [ ] **Step 3:** 実装する (`## 実装計画で決めること` の回答の表の 1 行目の値)
- [ ] **Step 4:** `mod correction_result;` の `#[cfg_attr(not(test), allow(dead_code))]` を外し、`cargo clippy --workspace --all-targets -- -D warnings` と `cargo test -p vox-app` がすべて通る。 既存の禁止語・文言のテスト (`texts_to_scan_for_forbidden_words` を使うもの) が通ることも確かめる
- [ ] **Step 5:** コミット `feat: 音符へのホバーで元の高さと補正後の音名を出す`

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md` (`## ボーカル編集`)、`docs/glossary.md`、`docs/tech-spec.md` (`## GUI の実装`)

feature doc の `### 文書` のとおりに改める。 glossary に足す行: 「ホバーの文」(`correction_result::hover_text`)、「チェック (補正に合った印)」(`correction_result::shows_check`、`vocal_editor_view::paint_check`)、「補正の済み」(`correction_result::correction_applied`)、「手で直した音符 (チェックを付けない・f080 が使う範囲)」(`Note::is_hand_edited`)。 tech-spec には描く順 (塗り → 手で直した線 → 輪郭 → チェック → ピッチカーブ)、チェックの形と切り方、ホバーの文の層・出す条件・位置 (本計画の回答の表の値) を書く。 f063 の feature doc・design doc と `docs/thoughts/` は変えない。

- [ ] **Step 1:** 3 つの文書を改める
- [ ] **Step 2:** 検証: `git grep -n "元の位置の線\|元の位置（解析した中心音高）\|補正で動いた音符の元の位置" -- docs/spec.md docs/glossary.md docs/tech-spec.md` の出力が 0 行。 `git diff --name-only origin/main...HEAD -- docs/superpowers/specs docs/thoughts` に f063 の doc が含まれない
- [ ] **Step 3:** コミット `docs: 補正の結果のホバーの文とチェックを仕様に書く`
