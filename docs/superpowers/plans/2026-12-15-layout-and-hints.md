# f076 上段と下段の初期の高さ・ボタンの余白・揺れの説明 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 起動時の上段と下段を 4:6 にし、ガイドとダイアログのボタンの余白を広げ、「詳細」の「揺れ」「ふらつき」のラベルにホバーで説明を出す。

**Architecture:** `LowerPaneHeight::resolve` の未決定の既定を定数の比率にする。 ボタンの余白は `theme.rs` の定数を、対象のボタンを描く間だけ `Ui` の `spacing_mut().button_padding` に入れる helper で当てる。 説明は `show_scale_slider` に説明を出すかの引数を足し、名前の列のラベルの `Response` に `on_hover_text` と `on_disabled_hover_text` を付ける。

**Tech Stack:** Rust、egui 0.38、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-15-f076-layout-and-hints.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`## 合意要件` 14〜16、`### 外部クレートの裏取り`)、Issue #168。

## Global Constraints

- 下段の初期の高さ = 中央の列の高さ × `LOWER_PANE_DEFAULT_RATIO` (0.6)。 そのあと今と同じく `MIN_PANE_HEIGHT` (120 px) で上下を切り詰める。 列が 240 px 未満は半分ずつ (今と同じ)。 境界をドラッグした後の扱い、保存しないことは変えない
- ボタンの余白: `theme::ROOMY_BUTTON_PADDING: Vec2 = vec2(14.0, 6.0)` (egui の既定 横 8・縦 2 より横・縦とも広い)。 当てるボタンは feature doc の `### ボタンの余白` に挙げたものだけ: ガイドの `読み込む…` (①-1・①-2)、`＋ 追加`、`補正する`、`補正を取り消す`、補正の強さの `弱い`・`ふつう`・`強い`。 ダイアログの `保存する`・`保存しない`・`キャンセル` (保存の確認)、`上書きする`・`キャンセル` (上書きの確認)、`復旧する`・`破棄する`、エラーの表示の `閉じる`
- 当てないもの: ガイドの手順の題 (見出しのボタン)、①-3 のキーの選択 (`toolbar::key_select`)、ツールバー・メニュー・インスペクター・「詳細」・ミキサー
- ガイドのボタンは右ペインを最も狭くしたときも右ペインに収まる (`j12_the_buttons_stay_inside_the_narrowest_side_pane` が通る)。 ①-1 の文の幅の計算 (`guide.rs` 476 行の `button_padding.x`) も新しい余白で求める
- 説明の文 (コードと spec.md で同じ):
  - 揺れ: `ビブラートなどの速い音の高さの動きの量です。100% で元のまま、0% で動きがなくなります。`
  - ふらつき: `音符の中でゆっくり上下する音の高さのずれの量です。100% で元のまま、0% でずれがなくなります。`
- 説明は「詳細」の「揺れ」「ふらつき」の名前のラベルのホバーだけ。 スライダーが無効でも出す。 ガイドの ①-4 の「揺れ」には出さない。 スライダーとパーセントの欄のホバーは変えない
- テストの期待値は literal。 境界は両側の値で確かめる
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| ボタンの余白の値・定数・当て方 | `theme::ROOMY_BUTTON_PADDING` = `vec2(14.0, 6.0)`。 当て方は helper `theme::with_roomy_buttons<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R` (`ui.scope` の中で `spacing_mut().button_padding` を置き換えて `add` を呼ぶ)。 対象のボタン (と補正の強さの `selectable_value`) だけをこれで囲む。 キーの選択と見出しは囲まない |
| 0.6 倍の定数と `resolve` | `lower_pane::LOWER_PANE_DEFAULT_RATIO: f32 = 0.6`。 `resolve` の `unwrap_or(column_height / 2.0)` を `unwrap_or(column_height * LOWER_PANE_DEFAULT_RATIO)` に。 列 < 240 px の分岐は今のまま。 doc コメントと `LowerPaneHeight` の doc も改める |
| 説明の吹き出し | `show_scale_slider` に引数 `hint: bool` を足す。 名前の列 (`fixed_column`) がラベルの `Response` を返すようにし、`hint` が真なら `on_hover_text(text)` と `on_disabled_hover_text(text)` を付ける。 文は `scale_slider.rs` の定数 `MODULATION_HINT`・`DRIFT_HINT`。 「詳細」(`note_section.rs`) は `true`、ガイドの ①-4 (`guide.rs`) は `false` |
| 意図した変更に当たるテスト | `lower_pane.rs` の `default_is_half_of_the_column` (0.6 倍の期待値に改め、名前も合わせる) と、下段の初期の高さ・上段の高さ・音符の領域の高さを literal で確かめて落ちるアプリのテスト、ガイドとダイアログのボタンの矩形の大きさ・位置を literal で確かめて落ちるテスト。 期待値は新しい literal に改める (数が多く、配置から座標を求めるテストの helper があるならそれを使う形に寄せてよい)。 それ以外の assert が落ちたら改めずに報告する。 改めたテストを報告に列挙する |
| 確かめる手段と置き場所 | すべて `cargo test`。 L1・L2 は `lower_pane.rs` の単体テストとアプリのテスト、B1・B2・T1・T2 は新しい `crates/vox-app/src/app_tests/layout_and_hints.rs` (`app_tests.rs` に `mod layout_and_hints;`)。 D1 は grep と目視 |

## Review Focus

1. 列の高さが 300 px のとき 0.6 倍 = 180、上段 120 でちょうど下限 → 下段 180。 列 299 px → 0.6 倍 179.4、上段 119.6 < 120 → 下段 179 (上段 120)。 両側を `lower_pane.rs` の単体テストで確かめる (Task 1)
2. 境界をドラッグした後にウィンドウを小さく・大きくしても、0.6 に戻らない (今の保ち方)。 新規・開く (プロジェクトの差し替え) でも、決めた高さは保ったまま (今と同じ)。 Task 1
3. 余白を広げたボタンを持つダイアログ (保存の確認など) が最小のウィンドウの大きさで切れない、とまでは求めない。 ただしダイアログのボタンの行の高さが新しい余白で `14×2 + 文字` の幅、`6×2 + 文字` の高さになることを literal で確かめる (Task 2)
4. 説明の吹き出しは egui のツールチップの遅れがあるので、テストはホバーしてから十分なフレームを進めて確かめる。 ポインターをスライダーとパーセントの欄に置いたときは出ない (Task 3)
5. スライダーが無効 (音符を選んでいない) のときに、ラベルのホバーで説明が出る。 有効のときも出る (両側。 Task 3)

---

### Task 1: 上段と下段の初期の高さ 4:6

**Files:**
- Modify: `crates/vox-app/src/lower_pane.rs`
- Modify: 当たる既存テスト
- Test: `lower_pane.rs` の単体テスト、`app_tests/layout_and_hints.rs` (新規)

- [ ] **Step 1: テストを書く**
  - 単体: 列 1000 → 600。 列 300 → 180 (上段 120)。 列 299 → 179 (上段 120。 0.6 倍の 179.4 を上段の下限で切る)。 列 240 → 120 (0.6 倍 144 で上段 96 < 120 → 120)。 列 239 → 119.5 (半分ずつ)。 決めた後 (`set_dragged(400, 1000)`) に列 1000 → 400、列 2000 → 400 (0.6 に戻らない)
  - アプリ: 起動直後の下段の高さが中央の列の高さの 0.6 倍 (今のテストの場面の列の高さから literal で)。 境界をドラッグした後、新規・プロジェクトを開き直しても下段の高さは変わらない。 保存したプロジェクトのファイルに高さの値が入らない (形式が同じ。 既存のテストで確かめているなら流用)
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**
- [ ] **Step 4:** 意図した変更に当たる既存テストを改める (一覧を報告に)
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 6:** コミット `feat: 起動時の上段と下段の高さを 4:6 にする`

### Task 2: ガイドとダイアログのボタンの余白

**Files:**
- Modify: `crates/vox-app/src/theme.rs`、`guide.rs`、`confirm_dialog.rs`、`recovery_dialog.rs`、`error_window.rs`
- Modify: 当たる既存テスト
- Test: `app_tests/layout_and_hints.rs`

- [ ] **Step 1: テストを書く**
  - `b1_guide_and_dialog_buttons_use_the_roomy_padding`: Global Constraints に挙げた各ボタンについて、矩形の幅 = 文字の幅 + 28、高さ = max(文字の高さ + 12, `interact_size.y`) (文字の大きさは egui の `TextStyle::Button` で求めた galley の大きさ。 期待値は場面の値で literal)。 少なくとも各ダイアログの 1 つずつと、ガイドの `読み込む…`・`＋ 追加`・`補正する`・`弱い` を確かめる
  - `b2_other_widgets_keep_the_default_padding`: ガイドの手順の題、①-3 のキーの選択、ツールバーのボタン 1 つ、「詳細」のチェックボックスの大きさが変わらない (既定の余白 横 8・縦 2 での大きさ)。 右ペインを最も狭くしたときガイドのボタンが右ペインの中に収まる (`j12` が通ることで確かめる)
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (回答の表のとおり。 `guide.rs` 476 行の幅の計算は `theme::ROOMY_BUTTON_PADDING.x` で)
- [ ] **Step 4:** 意図した変更に当たる既存テストを改める (一覧を報告に)
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 6:** コミット `feat: ガイドとダイアログのボタンの余白を広げる`

### Task 3: 揺れとふらつきの説明と文書

**Files:**
- Modify: `crates/vox-app/src/scale_slider.rs`、`note_section.rs`、`guide.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`
- Test: `app_tests/layout_and_hints.rs`

- [ ] **Step 1: テストを書く**
  - `t1_detail_labels_show_the_hints`: 「詳細」の「揺れ」のラベルにポインターを置き、ツールチップが出るまでフレームを進める → `MODULATION_HINT` の文がツールチップに出る (文は Global Constraints の literal)。 「ふらつき」も同じ。 音符を選んでいない (無効) ときと選んでいる (有効) ときの両方
  - `t2_guide_label_and_slider_parts_show_no_hint`: ガイドの ①-4 の「揺れ」のラベル → 出ない。 「詳細」のスライダーとパーセントの欄の上 → 出ない
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 文書** (feature doc の `### 文書` のとおり。 spec.md の `## 画面` の下段の高さに最初は 4:6、`## ボーカル編集` の「詳細」の揺れ・ふらつきにホバーの説明の文面 (コードと同じ文)。 tech-spec.md の `## GUI の実装` の下段の高さを 0.6 倍 (`LOWER_PANE_DEFAULT_RATIO`) に、ボタンの余白を広げる部品の範囲と `ROOMY_BUTTON_PADDING`・`with_roomy_buttons`。 glossary.md に新しい名前の行)。 書く値がコードと一致することを確かめる
- [ ] **Step 5:** 検証: `git grep -n "まだ決めていないときは半分\|左の列の高さの半分" -- docs/spec.md docs/tech-spec.md crates/vox-app/src` が 0 行 (古い記述が残っていない)。 説明の 2 文が spec.md とコードの両方に 1 回以上ある (`git grep -c`)
- [ ] **Step 6:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 7:** コミット `feat: 揺れとふらつきのラベルに説明を出し、仕様に書く`
