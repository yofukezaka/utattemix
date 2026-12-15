# f073 ガイドの ①-2・①-3 の済みの印 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ガイドの ① の手順 2 (カラオケ音源のトラックがあるとき) と手順 3 (補正の済みが真のとき) に、番号の代わりに手順 1 と同じ済みの印を出す。

**Architecture:** 判定は `crates/vox-app/src/guide.rs` の 2 つの純粋な関数 (`Document` を受ける) に置き、`App` が最後に commit した版から求めて `GuideView` の真偽で渡す。 描画は手順 1〜3 で共有する 1 つの関数が、済みなら `paint_done_mark`、でなければ有効の色の番号を描く。

**Tech Stack:** Rust、egui 0.38、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-15-f073-guide-done-marks.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`### 補正をかけた後の判定`、`### 補正の結果の表示とガイドの範囲`)、Issue #165。

## Global Constraints

- 済みの印は ①-1 と同じ `paint_done_mark` (番号の丸と同じ中心・半径の `theme::DONE_GREEN` の塗りの丸に白の 2 本線のチェック)。 印を出すときは番号を描かない
- 判定に使う版は `Session::committed_document()` (①-1 と同じ)
- ①-2: 役割 `TrackRole::Karaoke` のトラックが 1 つ以上 (参照切れ・非表示・ミュートは見ない)
- ①-3 の補正の済み: `document.auto_pitch().is_some()` かつ、役割 `TrackRole::CoverVocal` で解析結果を持つトラックのどれかに `center.auto.is_some()` の音符が 1 つ以上 (手で直した音符も数える。 表示対象に依らない)
- 手順の題、題の下の部品 (ボタン・キーの選択・補正の強さ・結果の行・知らせ) は印の有無で変えない。 ①-3 の説明文は足さない
- f072 (`crates/vox-app/src/correction_result.rs`) のコードは使わない (design doc の契約)
- テストの期待値は literal。 境界は両側の値で確かめる
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| 状態を求める関数の名前と置き場所 | `guide.rs` に `pub fn karaoke_step_done(document: &Document) -> bool` と `pub fn correction_step_done(document: &Document) -> bool`。 `App` (ガイドを描く箇所、`crates/vox-app/src/app.rs` の `guide::GuideView { .. }` を作る所) が `self.session.committed_document()` から求め、`GuideView` の新しいフィールド `karaoke_done: bool`、`correction_done: bool` で渡す |
| `paint_done_mark` の共有の形 | `fn paint_step_marker(ui: &egui::Ui, center: Pos2, number: u8, done: bool)` を足す。 `done` なら `paint_done_mark(ui, center)`、でなければ `paint_number(ui, center, number, theme::TEXT)`。 `show_cover_vocal_step`・`show_karaoke_step`・`show_correction_step` の 3 つがこれを呼ぶ |
| spec.md の書き方 | ①-1 の済みの印の箇条 (見た目の説明) を「①-1〜①-3 の済みの印」として 1 か所にまとめて書き直し、①-2・①-3 の箇条には「いつ印を出すか」だけを書く |
| 意図した変更に当たるテスト | `app_tests/guide.rs` の `gc2_karaoke_step_has_only_the_load_button` (読み込んだ後の `done_marks()` が空、`guide_circles()[1]` の色の assert)。 ほかに、カラオケ音源を読み込む・補正をかけるテストで `done_marks()` の数や `guide_circles()` の数・並びを確かめて落ちるものがあれば、その印と番号の丸の assert だけを新しい期待値 (literal) に改める。 それ以外の assert が落ちたら改めずに報告する |
| 確かめる手段と置き場所 | すべて `cargo test`。 純粋な関数は `guide.rs` に `#[cfg(test)] mod tests` を新設、画面は `app_tests/guide.rs`。 D1 は grep |

## Review Focus

1. カラオケ音源を読み込む途中 (ジョブが動いていてドキュメントにまだトラックがない) → 番号のまま。 G1 のテストに入れる
2. 歌ってみたボーカルのトラックが解析結果を持たず、ほかの役割のトラックの音符が auto を持つことはないが、解析結果のない歌ってみたボーカルだけ + 記録あり → 番号。 単体テストに入れる
3. 補正の記録が残っていて `center.auto` が 0 個 (補正の値を消した解析し直しの後) → 番号。 単体テストに入れる
4. 右ペインが狭いとき、印を出しても題が省略記号で切れる位置は番号のときと同じ (題の左端が変わらない)。 G3 のテストに入れる
5. Undo/Redo で committed の版が変わったフレームで、印と番号が同時に描かれない (どちらか一方だけ)。 G1・G2 のテストで `done_marks()` と番号の文字の両方を確かめる

---

### Task 1: ①-2・①-3 の済みの印と文書

**Files:**
- Modify: `crates/vox-app/src/guide.rs`
- Modify: `crates/vox-app/src/app.rs`
- Modify: `crates/vox-app/src/app_tests/guide.rs`
- Modify: `docs/spec.md` (`## ガイド`)、`docs/tech-spec.md` (`## GUI の実装` の「ガイドの ①-2」「①-3」の項目)、`docs/glossary.md` (新しい名前の行)

**Interfaces:**
- Produces: `guide::karaoke_step_done(&Document) -> bool`、`guide::correction_step_done(&Document) -> bool`、`GuideView { karaoke_done: bool, correction_done: bool, .. }`

- [ ] **Step 1: 純粋な関数の失敗するテストを書く** (`guide.rs` の `mod tests`)
  - `karaoke_step_done`: トラックなし → `false`。 歌ってみたボーカルだけ → `false`。 オリジナル音源だけ → `false`。 カラオケ音源 1 つ → `true`。 カラオケ音源 1 つ (ソースの参照が切れていてもドキュメント上のトラックの有無だけを見るので、ソースの登録なしで作ったトラック) → `true`。 カラオケ音源 2 つ → `true`
  - `correction_step_done`:
    - 記録なし・歌ってみたボーカルに auto 6000 の音符 → `false`
    - 記録あり・どのトラックにも auto なし → `false` (Review Focus 3)
    - 記録あり・解析結果のない歌ってみたボーカルだけ → `false` (Review Focus 2)
    - 記録あり・歌ってみたボーカルの音符 1 つが auto を持つ → `true`
    - 記録あり・auto を持つ音符が `center.manual` も持つだけ → `true`
    - 記録あり・auto を持つ音符が描いたカーブを持つだけ → `true`
    - 記録あり・auto == base (補正率 0%) → `true`
    - 記録あり・歌ってみたボーカルのトラックが 2 つで、2 つ目 (表示対象でない) にだけ auto → `true`
- [ ] **Step 2: 画面の失敗するテストを書く** (`app_tests/guide.rs`。 番号の丸の中心は、印のない状態で `guide_circles()` から先に取っておき、印の中心と比べる)
  - `g1_karaoke_track_shows_the_done_mark_on_step_2`: カラオケ音源を読み込む前は `done_marks()` が空で、番号 `2` の文字がある。 読み込んだ後は `done_marks()` が `[①-2 の番号の丸の中心]` だけ、番号 `2` の文字がガイドにない。 読み込みのジョブが終わる前 (ドキュメントにトラックがないフレーム) は番号のまま (Review Focus 1。 既存のジョブを止めておく仕組みがあれば使う。 なければこの assert を省いて報告する)。 Undo → 番号に戻り印が消える。 Redo → 印。 トラックを削除 → 番号
  - `g1_hidden_or_missing_karaoke_tracks_still_show_the_mark`: カラオケ音源のトラックを非表示にしても印。 参照切れ (ソースのファイルを消して開き直す既存の仕組みがあれば使う。 なければ非表示だけ確かめて報告する) でも印
  - `g1_other_roles_keep_the_number`: 歌ってみたボーカルだけ、オリジナル音源だけでは ①-2 は番号 (`done_marks()` は ①-1 の印だけ、または空)
  - `g2_correction_shows_the_done_mark_on_step_3`: 解析済みの歌ってみたボーカル (①-1 は印) で、①-3 の `補正する` を押す前は ①-3 は番号 `3`、押した後は `done_marks()` が `[①-1 の中心, ①-3 の中心]`。 `補正を取り消す` ボタン → ①-3 は番号。 Undo → 印。 Undo (補正の前) → 番号。 Redo → 印。 「補正」メニューの「補正を取り消す」→ 番号
  - `g2_drawn_curve_auto_left_after_clear_still_returns_to_the_number`: 描いたカーブの音符を含む場面で補正 → 印。 取り消し → その音符の `center.auto` が残っていることを assert したうえで、①-3 は番号
  - `g2_all_notes_hand_edited_keep_the_mark`: 補正の後、すべての音符に `center.manual` を置く (コマンド) → 印のまま
  - `g2_clearing_selected_notes_until_no_auto_returns_to_the_number`: 補正の後、全音符を選んで「選択中の音符の補正を消す」→ 番号。 1 つだけ残すと印のまま (境界 0 と 1)
  - `g2_auto_only_on_a_non_target_vocal_track_shows_the_mark`: 歌ってみたボーカル 2 本、表示対象でない方にだけ auto と記録 → ①-3 は印
  - `g3_marks_have_the_same_shape_and_keep_the_parts`: ①-2・①-3 の印の丸の半径が 9.0・色が `#5FD38D`、白の線分がそれぞれ 2 本 (①-1 と合わせて 6 本)。 印のある状態とない状態で、①-2・①-3 の題 (`カラオケ音源を読み込む`、`ボーカルを自動補正`) と題の下の部品の位置 (`rect`) と有効・無効が同じ。 右ペインを最小の幅にしても題の左端が同じ (Review Focus 4)
  - `g4_no_description_is_added_to_step_3`: 補正の前と後で、①-3 の題の下のラベルの文言の一覧が、結果の行と知らせを除いて同じ
- [ ] **Step 3:** `cargo test -p vox-app guide` で FAIL を確かめる (未定義のコンパイルエラーは RED と認めない。 先にフィールドと関数をスタブで足し、assert で落ちることを確かめる)
- [ ] **Step 4: 実装する** (`## 実装計画で決めること` への回答の表のとおり)。 `show_karaoke_step` の doc コメントの「(文・済みの印は置かない)」を改める
- [ ] **Step 5:** 意図した変更に当たる既存テストを改める (回答の表の 4 行目の範囲だけ)。 改めたテストと assert を報告に列挙する
- [ ] **Step 6: 文書を改める**
  - spec.md の `## ガイド`: ①-2 の箇条に「カラオケ音源のトラックがあるときは、番号の代わりに済みの印を出す」。 ①-3 の手順に「補正をかけた後 (補正の記録が残っていて、どれかの歌ってみたボーカルの音符に補正の値があるとき。 すべての音符を手で直していても) は番号の代わりに済みの印を出し、補正を取り消すと番号に戻る」をユーザーの言葉で。 ①-1 の済みの印の見た目の箇条を ①-1〜①-3 に共通の記述にまとめる
  - tech-spec.md: 「ガイドの ①-2」の項目の「(文・済みの印は置かない)」を「文は置かない。 済みの印はカラオケ音源のトラックがあるとき (`karaoke_step_done`)」に、①-3 の項目に済みの印の条件 (`correction_step_done`) を加える
  - glossary.md: `karaoke_step_done`・`correction_step_done` の行を足す (「済みの色」の行は変えない)
  - 検証: `git grep -n "文・済みの印は置かない\|済みの印は置かない" -- docs/spec.md docs/tech-spec.md crates/vox-app/src/guide.rs` が 0 行
- [ ] **Step 7:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` がすべて通る
- [ ] **Step 8:** コミット `feat: ガイドの ①-2・①-3 に済みの印を出す`
