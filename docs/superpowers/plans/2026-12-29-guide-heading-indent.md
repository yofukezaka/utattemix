# ガイドの見出しと手順の中身の左端 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ガイドの大項目の見出しと印を 16 px にし、①-3 と ①-4 の中身を題の左端にそろえ、強さの項目と ①-4 の説明を短くする。

**Architecture:** `guide.rs` の `show_heading`、`show_correction_step`、`show_manual_step` と、`auto_correction.rs` の 2 つの `label` だけを変える。 書体の順、ペインの幅、ボタンの余白、スライダーの部品には触れない。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest 0.38.0

**Spec:** [f214](../specs/2026-12-29-f214-guide-heading-indent.md)、[design doc](../specs/2026-12-29-guide-heading-indent-design.md)、[Issue #470](https://github.com/yofukezaka/utattemix/issues/470)

## Global Constraints

- 見出しと印は 16 px (別ウィンドウの題と同じ `TextStyle::Heading`)。 色は開いていれば `#E6E8EE` (`TEXT`)、閉じていれば `#9AA1B2` (`WEAK_TEXT`)、行の高さは 32 px のまま
- `任意` は 12 px (`theme::SMALL_TEXT_SIZE`)・`WEAK_TEXT`。 ② を開いても同じ。 位置の決まり (見出しの右 8 px、縦の中央) は変えない
- 印は、開いているとき U+23F7 (`⏷`)、閉じているとき U+23F5 (`⏵`)。 見出しの部品の文字は「印、空白 1 つ、見出し」の 1 続きのまま
- 文言: `弱い`→`弱`、`ふつう`→`中`、`強い`→`強`。 `しない` は変えない。 読み上げの名前は `補正の強さ: 弱`、`タイミングの強さ: 弱` の形。 ①-4 の説明は `音符はドラッグか矢印キーで動かせます`
- ①-3 と ①-4 の中身の左端は、ガイドの内容の左端から 34 px。 右の余白 8 px、項目の間 6 px、下の余白 8 px は変えない
- 変えない: 右ペインの幅 (280・200・480 px)、ボタンの左右の余白 12 px、スライダーの下限 40 px、強さの割合、起動時の選択、ホバーの文、書体の順、`usage_text.rs`、型と項目の名前 (`Weak` など)
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- **`status_body_ui` と `allocate_status_body`**: ①-3 は両方を使う (左端、右端、項目の間が同じになるため)。 ①-4 は、スライダーの識別子を保つ `scope_id(Id::unique("guide_manual_step"))` を残すため `status_body_ui` は使わず、左端を `title_left(center)` にして、最後の高さの確保だけ `allocate_status_body` を使う
- **見出しの大きさ**: `RichText::text_style(egui::TextStyle::Heading)` で渡す (`help_frame.rs` と同じ)。 `HEADING_TEXT_SIZE` は公開しない
- **`PERSISTED_NEEDLES`**: `弱い` を `"\"弱\""` (引用符を含む 5 バイト) に替える。 値を文字列で保存すれば JSON でも RON でも引用符が付き、バイナリとの偶然の一致も避けられる。 ほかの語 (`weak`、`strength`、`percent`) は残す
- **CI の書体**: CI は PR でしか動かないので、PR の最初の CI で確かめる。 S5 のテスト (字ごとの書体) と、ガイドを描くテストが失敗すれば、2 字がないと分かる。 そのときは、`app_tests.rs` の `with_fonts_and_setup` を、記号の書体が 2 字を持たない環境でも `allow_missing_glyphs` にし、S5 (H3 の字の位置と H4) は `SKIP` を知らせて飛ばす。 アプリの表示は変えない。 この扱いは、2 字がないと分かるまで入れない
- **直すテストと具体値**: Task 1 の各 Step のとおり

## Review Focus

1. 最小の幅で揺れの行が中身の幅を 12 px 超える。 値が最大の桁数 (`200%`) でも、右の余白の内側に収まって読める: Step 4
2. 最小の幅で、スライダーのつまみとフォーカスの白い枠が切り取られない: Step 4
3. Noto Sans JP 以外の日本語の書体で、4 つの項目が起動時の幅に入らなくても、折り返して押せる (既存の `assert_items_below_the_name` が折り返しの両側を確かめる): Step 3
4. 長いトラック名の入った直し方の文が、折り返した 2 行目も題の左端から始まり、下の部品と重ならない (既存の G5 のテスト): Step 3
5. 印の字が変わっても、見出しを文字で見分けているテストの補助 (`rhea_layout.rs` 963 行の `starts_with`) が、見出しを丸のボタンと取り違えない: Step 1

---

### Task 1: 見出し、字下げ、文言、文書

**Files:**
- Modify: `crates/vox-app/src/guide.rs`、`crates/vox-app/src/auto_correction.rs`、`crates/vox-app/src/fonts.rs` (コメントだけ)
- Modify: `docs/spec.md` (41、570、571、607 行)、`docs/design-system.md` (39、96、97 行、`### 右ペイン`)、`docs/tech-spec.md` (898〜900、905 行)、`docs/glossary.md` (281、282 行)
- Test: `crates/vox-app/src/app_tests/` の各ファイルと `src/auto_correction.rs` の単体テスト

**Interfaces:**
- 公開する型と関数は変えない。 `CorrectionStrength::label`、`TimingStrength::label` の返す文字だけが変わる

- [ ] **Step 1: 今の文字を前提にするテストを、新しい文字に替える**
  - 印 `▾`→`⏷`、`▸`→`⏵`: `border_press`、`disabled_reasons_rest`、`export`、`fonts_layout` (597〜600 行)、`guide`、`guide_manual_step`、`layout_and_hints`、`panes`、`remaining_text`、`rhea_layout` (963 行の `starts_with` を含む)、`rhea_unchanged`、`slider_focus`、`usage_window`。 `license_window.rs` は変えない
  - 強さの文言: `auto_correction`、`correction_off`、`guide`、`guide_correction_text`、`guide_manual_step`、`hover_hints`、`layout_and_hints`、`overwrite_manual`、`remaining_text`、`rhea_layout`、`timing_correction` と `src/auto_correction.rs` の単体テスト。 `ふつうの終了` のような一般の語は変えない。 `PERSISTED_NEEDLES` は上の答えのとおり
  - ①-4 の説明: `fonts_layout`、`guide`、`guide_correction_text`、`guide_manual_step`、`remaining_text`
- [ ] **Step 2: 見出しのテスト (H1〜H4)**
  - H1・H2 (新しいテスト `h1_...`、`h2_...` を `app_tests/guide_heading.rs` に置く): `painted_text` で得た文字の書式が、4 つの見出しで 16.0 px。 起動直後は ① が `#E6E8EE`、②〜④ が `#9AA1B2`、④ を開くと ④ が `#E6E8EE`、① が `#9AA1B2`。 見出しの部品の高さは 32 px。 `任意` は 12.0 px・`#9AA1B2` で、② を開く前と後で同じ
  - H3: ① を開いているとき `⏷ ① 基本補正`、④ を開いた後は `⏵ ① 基本補正` で、`①` の字の左端の x が前後で一致する (差 0.01 px 未満。 `galley` の字の位置から求める)。 表示倍率 1.0、1.25、1.5 で確かめる
  - H4: `s5_each_character_is_drawn_by_the_font_of_its_kind` の `▸▾` と `arrow_owners` をやめ、`("⏵⏷", "system-symbol")` を 4 つの日本語の書体すべてで期待する (`seguisym.ttf` がないときは今と同じく飛ばす)
- [ ] **Step 3: 左端と 1 行に入る幅のテスト (H5・H6)** (`guide_heading.rs`。 `rhea_layout.rs` の `guide_screen` を使う。 内容の左端は 0 + つかむ幅 6 なので、題の左端は x = 40)
  - H5: 幅 480・280・200 px で、①-3 の 2 つの欄の名前、各行の先頭の項目、`補正する` (と、折り返したときの `補正を取り消す`)、結果の文、直し方の文、知らせ、①-4 の説明、2 つのチェックボックス、`合わせる単位`、`揺れ` の左端が 40.0 (画素への丸めの 0.5 px 以内)。 ①-1 の `読み込む…`、①-2 の `＋ 追加`、④-1 の `MIX 音源を書き出す…` も 40.0 のまま。 折り返した文は、2 行目も 40.0 から始まる
  - H6: アプリの起動時の右ペインの幅が 280.0。 幅 280 px で、2 つの欄の 4 つの項目がそれぞれ同じ行、`補正する` と `補正を取り消す` が同じ行、①-4 の説明が 1 行。 `中` のボタンの幅は、文字の幅 + 24 px (差 1 px 以内)。 Noto Sans JP と Segoe UI がない環境では飛ばして知らせる (`report_missing_app_fonts` の今の使い方に合わせる)
  - H6 の境: 説明の文と、2 つのボタンの行について、ちょうど入る幅の 1 px 広い方で 1 行、2 px 狭い方で折り返す (4 つの項目の境は、既存の `assert_items_below_the_name` が確かめる)
- [ ] **Step 4: 最小の幅のテスト (H7)**
  - `guide_manual_step.rs` の `dg5` の左端を 34 px (つかむ幅の右から) に、`dg8` を、中身の幅 152 px、スライダー 40.0 px、レール 24.0 px に直す。 値の列の右端は中身の右端を 12 px 超えるので、その等式をやめ、描いた `100%` の文字の右端が右の余白 8 px の内側にあることを確かめる。 揺れを 200% にした `200%` でも確かめる
  - スライダーの長さの境: 右ペイン 213 px で 41.0 px、212 px で 40.0 px、211 px で 40.0 px
  - 最小の幅でスライダーにフォーカスがあるとき、枠とつまみの矩形が、切り抜きの矩形の内側にある (枠の描き方は `slider_focus.rs` の既存のテストを見る)
  - 既存の `r15_*` (最小の幅で収まり、押せる) と `s1`、`dg7` (ドラッグ) が通る
- [ ] **Step 5: 失敗を確かめる** — `cargo test -p vox-app --bins` で、直したテストと新しいテストが、期待した理由 (古い印、14 px、左端 14、古い文言) で失敗する
- [ ] **Step 6: 実装する** — `auto_correction.rs` の 2 つの `label`、`guide.rs` の `show_heading` (印、`TextStyle::Heading`、`任意` の大きさ)、`MANUAL_DESCRIPTION`、①-3 と ①-4 の左端。 `guide.rs` の先頭と各関数、`MANUAL_BOTTOM_PADDING`、`auto_correction.rs`、`fonts.rs` 19 行のコメントの、印の字・左端・文言の記述も合わせる (H8・H9 は Step 1 で直したテストが確かめる)
- [ ] **Step 7: 文書を直す**
  - `docs/spec.md`: 41、570、571 行の強さの文言 (起動時の選択と読み上げの名前を含む)、607 行の説明の文
  - `docs/design-system.md`: 39 行の文言。 96 行の 16 px の一覧に、ガイドの段階の見出しと開閉の印を加え、見出しの色の括弧は「ガイドの閉じている段階は `WEAK_TEXT`、ほかは `TEXT`」と分かるようにする。 97 行の 12 px の一覧に `任意` を加える。 `### 右ペイン` は、行の左右の余白が 8 px で、手順の中身は題の左端から始めること、段階の見出しの印が開いているとき `⏷` (U+23F7)、閉じているとき `⏵` (U+23F5) であることを書く
  - `docs/tech-spec.md`: 898 行の「①-4 と同じ左右の余白」、899・900 行の文言と読み上げの名前、905 行の左端と「題の丸の位置には揃えない」の理由 (最小の幅でスライダーは下限の 40 px になる)
  - `docs/glossary.md`: 281、282 行の文言
- [ ] **Step 8: 検査とコミット** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る。 `rg -n "▾|▸" crates` が `license_window.rs` だけ、`rg -n "か矢印キーで移動できます" crates docs/spec.md` が 0 件。 `feat: ガイドの見出しを大きくし、①-3 と ①-4 の中身を題の左端にそろえる (f214)`
