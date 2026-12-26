# 部品の形と文字の大きさを Rhea に合わせる Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 標準の部品の形と文字の大きさを shadcn/ui の Rhea テーマにそろえ、大きくなって切れる所を同じ変更で直す (Issue #417、f189)。

**Architecture:** 共通の値は `theme::apply` で egui の Style に設定し、Style だけで表せない部品は薄い関数で包む。 先に部品の関数を作って呼び出し側を移し (Task 2〜5)、高さを保つ所に範囲を限った Style を当ててから (Task 6)、最後に共通の値を切り替えて画面ごとの寸法を直す (Task 7・8)。 動作、キーボード操作、読み上げは egui のものを使い続ける。

**Tech Stack:** Rust、egui / eframe 0.38.0、egui_kittest 0.38.0 (どれも今の版のまま)

**Spec:** `docs/superpowers/specs/2026-12-26-f189-rhea-widgets.md` (feature doc)、`docs/superpowers/specs/2026-12-26-rhea-widgets-design.md` (design doc。 寸法と色の正本)

## Global Constraints

- 寸法、色、影、文字の大きさは design doc の `### 大きさと余白`、`### 32 px にしない部品`、`### 部品の色と状態`、`### スライダー`、`### メニュー、一覧、ツールチップ`、`### 確認のダイアログと別ウィンドウ`、`### 文字の大きさ` の値をそのまま使う。
- `Cargo.toml`、`Cargo.lock`、`THIRD-PARTY-NOTICES.txt`、`docs/spec.md`、ADR、過去の design doc / feature doc を変えない。 egui の `experimental` を有効にしない。
- 文言、アイコン、書体、文字の太さ、部品の並び順、色の値、ショートカット、読み上げの名前、保存データを変えない。
- `timeline.rs` と `vocal_editor_view.rs` の描画のコード、`extreme_bg_color` (`#111318`)、`window_fill`、`window_stroke`、`text_color` を変えない。
- 画面の条件は、ウィンドウ 1280x720 (論理ピクセル)、既定のペインの幅、表示倍率 1.0・1.25・1.5。
- テストの期待値は literal で書き、本番コードの定数や関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる。
- 既存のテストは、feature doc の `### 以前の検証項目の読み替え` にある項目のほかは、確かめる内容を変えない。 寸法の literal は新しい値に替えてよい。 欄が高くなってウィンドウが低すぎるときは、テストのウィンドウの高さを直す。 アサーションの削除、`#[ignore]`、許す誤差の拡大で通さない。
- コード内の識別子は英語、コメントと文書は日本語。 コミットは `<種別>: <要約> (#417)`。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 関数の名前、引数、分け方 | 各 Task の Interfaces。 `theme.rs` は色、`apply`、共通の Style の補助だけを持ち、部品は新しい `widgets.rs` (主なボタン、チェック、ラジオ、入力欄、ツールチップ、省略するラベル)、`menu_style.rs` (メニューと一覧)、`slider.rs`、`window_style.rs` (別ウィンドウとダイアログ) に置く。 feature doc が決めた名前 (`theme::primary_button`、`theme::show_window`、`theme::show_modal`、`theme::checkbox`、`theme::radio`) は `theme.rs` から `pub use` で出す |
| `interact_size` | 全体で 32 px にし、例外の行は `theme::with_row_height` で戻す。 ボタン、入力欄、ドロップダウンはどの画面にもあり、付け忘れが出ない側を既定にする |
| 題の帯だけ色を付けない方法 | `show_window` が、`Window::show` の直前に `ctx` の Style の `widgets.open.weak_bg_fill` を透明にした写しに替え、中身を描く前に元の Style を `ctx` と中身の `Ui` の両方に戻す。 `title_ui` は中身より先に呼ばれる。 中身が描かれないときのために、`show` の後にも戻す |
| メニューバーの見出しの開いている色 | `ui.next_auto_id()` に `.with("popup")` を付けた識別子 (`Popup::default_response_id` と同じ) を `Popup::is_id_open` で調べ、開いていれば `widgets.inactive` を `widgets.open` に替えて `menu_button` を呼び、直後に戻す (`SubMenuButton::ui` と同じやり方) |
| 補正率とタイミングの強さ | `egui::Slider` を不透明度 0 の子の `Ui` に置いて動作と読み上げを残し、返った矩形の上に共通の描画を重ねる。 `handle_shape` を `HandleShape::Rect { aspect_ratio: 8.0 / 9.6 }` にし、つまみの中心の範囲を両端から 8 px 内側にする (egui のつまみの半径は高さ 24 / 2.5 = 9.6 px) |
| 自前のスライダーの当たり判定と描く範囲 | 当たり判定は幅いっぱい × 24 px。 描画は部品の矩形で切らず、親の切り抜きで描く。 影は、つまみの中心から左右に 13 px、下に 15 px まで出る。 親の左右の余白は 8 px あるので切れない |
| `truncate` の吹き出し | `Label::show_tooltip_when_elided(false)` にし、省かれたとき (`intrinsic_size` の幅が矩形の幅を超えるとき) だけ、12 px の全文の吹き出しを付ける。 読み上げの全文は egui の `Label` が付けるものをそのまま使う |
| 入力欄の縦の中央 | `TextEdit::align(Align2::LEFT_CENTER)` |
| 2 つの欄の高さ | Task 8 で、3 つの表示倍率のすべてで下の余白が 8 px 以上になる最小の整数を測って決める。 ガイドのボタンの行は 32 px |
| 書き出しの画面と「ライセンス表記」 | Task 8 で測る。 収まらないときだけ `NOTICES_MAX_HEIGHT` を、収まる最大の整数まで下げる。 `WINDOW_DEFAULT_HEIGHT` は、本文の高さが 480 px になる値にする |
| 寸法の literal のテスト | 切り替えの Task で、新しい決まりの literal に替える |
| 「直す前」の基準 | Task 1 で、変更の前に 3 つの表示倍率で測り、literal のテストにする |
| 見本との見比べと実機の確認 | Task 9 の後に、実行ファイルを起動して画面を撮り、design doc の表と見比べる。 結果は PR の本文に書く。 100%・125%・150% の数値の確認は、`with_pixels_per_point` のテストで行う |

## Review Focus

- 一覧やメニューを開いたまま別ウィンドウを前面にする。 期待: Style の差し替えが漏れず、ツールバーのドロップダウンの開いているときの色が残る (Task 5)。
- 日本語の長い名前のトラックや、長いパスのダイアログ。 期待: 文が折り返し、ボタンが画面の外に出ない (Task 8)。
- 右ペインが最小の幅で、ボタンの文字が 2 行になる。 期待: 両端の丸に文字がかからず、下の行に重ならない (Task 8)。
- 無効の主なボタン。 期待: 橙のまま不透明度 0.5 で、押しても反応せず、ホバーの色にならない (Task 2)。
- スライダーの端を溝の外まで引く。 期待: 最小と最大で止まり、中央の 100% に届く (Task 3)。

---

### Task 1: 変えない部分の基準を測って、テストにする

**Files:**
- Create: `crates/vox-app/src/app_tests/rhea_unchanged.rs` (`app_tests.rs` に `mod` を足す)

**Interfaces:**
- Produces: 変更の前と後で同じでなければならない値のテスト。 `app_tests/fonts_layout.rs` の `screen_fixture`、`SCALES`、`glyph_rects`、`loaded_fixture` を `pub(super)` にして使う。

- [ ] **Step 1: 変更の前の値を 3 つの表示倍率で測る。** 測るもの: ステータス表示の「キャンセル」の高さとジョブの行の高さ、拡大・縮小のボタンの高さ、下段と右ペインのタブの見出しの高さと左右の余白 (見出しの幅 − 文字の幅)、下線の太さ・色・下端の位置と「長さ = 見出しの幅」、ボーカル編集のホバーの文の背景・枠線・文字の色と大きさ、時間ルーラーと鍵盤の文字の大きさ、レーンの背景の色、確認のダイアログの後ろの色 (`Color32::from_black_alpha(100)`)。 測った表を報告に書く。
- [ ] **Step 2: その値を literal にしたテストを書く。** 名前は `r3_the_cancel_button_and_its_row_keep_their_heights`、`r3_the_zoom_buttons_keep_their_height`、`r3_the_tabs_and_the_underline_are_unchanged`、`r8_the_backdrop_keeps_its_darkness`、`r11_the_hover_text_and_the_lane_are_unchanged`、`r11_the_texts_in_the_timeline_and_the_editor_keep_their_sizes`。
- [ ] **Step 3: すでに動くコードのテストなので、変異で確かめる。** テストごとに本番コードを 1 か所だけ変え、アサーションで落ちることを確かめて戻す。
- [ ] **Step 4: 1280x720 の既定の画面で `…` で省いている文の一覧を測り、報告に書く** (R13 の除外に使う)。
- [ ] **Step 5: コミット** `test: 部品の見た目の変更で変えない寸法と色を確かめる (#417)`

### Task 2: 主なボタン、チェック、ラジオ、入力欄、ツールチップ、省略するラベル

**Files:**
- Create: `crates/vox-app/src/widgets.rs`
- Modify: `theme.rs`、`main.rs`、`confirm_dialog.rs`、`recovery_dialog.rs`、`guide.rs`、`export_window.rs`、`toolbar.rs`、`note_section.rs`、`inspector.rs`、`cache_settings_window.rs`、`tempo_window.rs`、`named_button.rs`、`auto_correction_section.rs`、`scale_slider.rs`、`menu_items.rs`、`job_row.rs`
- Test: `crates/vox-app/src/app_tests/rhea_widgets.rs` (新規) と `widgets.rs` の単体テスト

**Interfaces:**
- Produces (`theme` から `pub use`):
  - `theme::ACCENT_HOVERED` = `#FFB26A`、`ACCENT_PRESSED` = `#E08630`、`ON_ACCENT` = `#14161B`、`CONTROL_HOVERED` = `#323744`、`CONTROL_PRESSED` = `#3A4050` (`toolbar.rs` の `PLAY_BUTTON_FILL*` と `visuals()` の直書きを、これに替える)
  - `primary_button(ui: &mut Ui, label: &str, enabled: bool) -> Response`
  - `checkbox(ui: &mut Ui, checked: &mut bool, label: &str, enabled: bool) -> Response`
  - `radio(ui: &mut Ui, selected: bool, label: &str, enabled: bool) -> Response`
  - `text_field<'t>(text: &'t mut String) -> TextEdit<'t>` (1 行、縦の中央)
  - `hover_text(response: Response, text: &str) -> Response`、`disabled_hover_text(response: Response, text: &str) -> Response` (12 px)
  - `truncated_label(ui: &mut Ui, text: RichText) -> Response` (選択できない。 省いたときだけ 12 px の全文の吹き出し)
  - `with_row_height<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R` (子の `Ui` の `interact_size.y` だけを替える)
  - `CHECK_ROW_HEIGHT: f32 = 24.0`、`SMALL_TEXT_SIZE: f32 = 12.0`

- [ ] **Step 1: 失敗するテストを書く。**
  - `r4_the_primary_button_is_filled_by_its_state`: 背景が、通常 `#FF9F45`、ホバー `#FFB26A`、押下 `#E08630`、フォーカス `#E08630` + 1 px の白い枠。 文字は `#14161B`。 無効は通常の色の不透明度 0.5 で、押しても `clicked()` が偽
  - `r2_the_check_and_the_radio_are_filled_when_on`: 行の高さ 24、印 16x16、チェックの角 5、ラジオは円で中の丸の直径 10、印と文字の間 8。 オフ `#3A4050`、オン `#FF9F45`、線と丸 `#14161B`。 ホバーと押下で印の色が変わらず、フォーカスで 1 px の白い枠
  - `r10_the_tooltips_use_12_px`: アイコンのボタンの名前、項目の説明、`truncated_label` の全文の吹き出しが 12 px。 ちょうど入る幅では吹き出しを出さず、1 px 狭い幅では出す。 読み上げの値はどちらも全文
  - `r4_only_the_nine_buttons_and_play_are_orange`: design doc の `### 主なボタン` の 9 つと再生だけが橙で、同じ画面のほかのボタン (`キャンセル`、`保存しない`、`残す`、`破棄する`、`補正を取り消す`、`閉じる`、`フォルダを開く`) は橙でない
  - `text_field` の文字の縦の中心が、欄の縦の中心と 1 px 以内で一致する (高さ 32 px の `with_row_height` の中)
- [ ] **Step 2: スタブを置いて RED を確かめる。**
- [ ] **Step 3: 実装し、上の Files の呼び出し側を移す。** オンの色は、呼び出しの間だけ子の `Ui` の `widgets.*.bg_fill` と `fg_stroke` を替えて付ける (`override_text_color` があるので文字の色は変わらない)。 `icon_width` 16、`icon_width_inner` 15 (ラジオ。 中の丸は幅の 1/3 が半径) と 8 (チェック)、`icon_spacing` 8 も子の `Ui` で当てる。 メニューのチェックとラジオの項目は Task 4 で移す。
- [ ] **Step 4: 全テストを通し、コミット** `feat: 主なボタンとチェックとツールチップの見た目を共通の部品にする (#417)`

### Task 3: スライダーを 1 種類にする

**Files:**
- Create: `crates/vox-app/src/slider.rs` (`SliderLayout`、`SLIDER_HEIGHT`、`draw_slider` を `inspector.rs` から移す)
- Modify: `inspector.rs`、`scale_slider.rs`、`note_section.rs`、`auto_correction_section.rs`
- Test: `app_tests/scale_slider.rs`、`app_tests/auto_correction.rs`、`app_tests/inspector.rs`、`slider.rs` の単体テスト

**Interfaces:**
- Consumes: `theme::ACCENT`、`theme::CONTROL_PRESSED`、`theme::with_row_height`
- Produces: `slider::SLIDER_HEIGHT: f32 = 24.0`、`slider::draw_slider(...)` (引数は今と同じ)、`slider::percent_slider(ui: &mut Ui, width: f32, percent: &mut u8, name: &str) -> Response`

- [ ] **Step 1: 失敗するテストを書く。** 6 つのスライダーで、溝の高さ 4 (両端が丸い)、左端からつまみの中心まで `#FF9F45`、残り `#3A4050`、つまみは直径 16 の白、輪は 1 px の黒の不透明度 10%、影は下へ 2・ぼかし 5・黒 90/255。 値が最小、中央、最大のとき、つまみと影の矩形が切り抜きの中に入る。 パンの中央の印がある。 溝の両端の外を押すと最小と最大、「揺れ」「ふらつき」の中央の物理画素で 100% (表示倍率 1.0・1.25・1.5)、その隣の画素で 100% でない。 補正率とタイミングの強さは、左右の矢印キーで 1 ずつ動き、0 と 100 で止まり、読み上げの値が値と同じで、フォーカスがあるときだけ部品の外周に 1 px の白い枠が付く。
- [ ] **Step 2: RED を確かめ、実装する。** 溝は部品の矩形の幅いっぱいに描く。 位置と値の対応は、つまみの中心の範囲 (両端から 8 px 内側) に合わせる。
- [ ] **Step 3: 全テストを通し、コミット** `feat: スライダーの見た目を 1 種類にそろえる (#417)`

### Task 4: メニューと一覧

**Files:**
- Create: `crates/vox-app/src/menu_style.rs`
- Modify: `app/menu.rs`、`menu_items.rs`、`note_menu.rs`、`panels.rs`、`app.rs` (`show_note_menu`)、`toolbar.rs`、`export_window.rs`、`audio_settings_window.rs`、`tempo_window.rs`
- Test: `crates/vox-app/src/app_tests/rhea_menus.rs` (新規)

**Interfaces:**
- Consumes: Task 2 の色と `SMALL_TEXT_SIZE`
- Produces:
  - `menu_style::popup_style(style: &mut Style)` (枠の余白 4、角 18、影 8/16/90、項目の高さ 28、余白 8、角 14、項目の間 0、通常は塗らない、枠線なし)
  - `menu_style::bar() -> MenuBar` (見出しの高さ 28、余白 6、角 18。 中のメニューは `popup_style`)
  - `menu_style::bar_button<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R)`
  - `menu_style::separator(ui: &mut Ui)` (1 px `#2A2F3A`、上下 4 px、枠の内側の端から端まで)
  - `menu_style::combo_box(combo: ComboBox<'_>) -> ComboBox<'_>` (`popup_style` と、16x16 の領域に `#9AA1B2` の印)
  - `menu_style::list_item(ui: &mut Ui, selected: bool, enabled: bool, label: &str) -> Response`
  - `menu_style::list_heading(ui: &mut Ui, text: &str)` (12 px、`#9AA1B2`、左右 8、上下 4)

- [ ] **Step 1: 失敗するテストを書く (R7、R9)。** メニューバーのメニュー、サブメニュー、音符の右クリックのメニュー、ドロップダウンの一覧のそれぞれで、枠の余白・角・影・線、すべての項目 (押せる、無効、サブメニュー、チェック、ラジオ) の高さ 28 と左右の余白 8、項目の間 0、区切り線の位置を確かめる。 項目の背景は、ホバー `#323744`、押下とフォーカス `#3A4050` で枠なし、選んでいる項目は `#5A3B1F`、選んでいてフォーカスがある間は `#3A4050`。 チェックとラジオの項目の印は、オフ `#3A4050`、フォーカス中と押している間のオフは `#2A2F3A`、オンは橙。 ショートカットは 12 px `#9AA1B2` で項目の右端。 メニューバーの見出しは、開いている間 `#3A4050`、閉じると塗らない。 一覧は、中身がちょうど 200 px に入る 7 項目 (196 px) でスクロールせず、8 項目 (224 px) でスクロールして最後の項目を選べる。
- [ ] **Step 2: RED を確かめ、実装する。** チェックとラジオの項目は、印を `Atom::paint` で描いた `Button` にし、`widget_info` で `Role::CheckBox` / `Role::RadioButton` とオン・オフを付ける (`item_with_hint` と同じく、後の `widget_info` がノードの値になる)。 印の描き方は `widgets.rs` と共有する。 `check_item` はメニューを閉じ方を含め、今の動作のままにする。
- [ ] **Step 3: 全テストを通し、コミット** `feat: メニューと一覧の枠と項目をそろえる (#417)`

### Task 5: 別ウィンドウと確認のダイアログ

**Files:**
- Create: `crates/vox-app/src/window_style.rs`
- Modify: 6 つの別ウィンドウ (`export_window.rs`、`audio_settings_window.rs`、`cache_settings_window.rs`、`tempo_window.rs`、`license_window.rs`、`error_window.rs`)、`confirm_dialog.rs`、`recovery_dialog.rs`
- Test: `crates/vox-app/src/app_tests/rhea_windows.rs` (新規)

**Interfaces:**
- Produces (`theme` から `pub use`):
  - `show_window<R>(window: egui::Window<'_>, ctx: &egui::Context, add: impl FnOnce(&mut Ui) -> R) -> Option<InnerResponse<Option<R>>>`
  - `show_modal<R>(ctx: &egui::Context, id: egui::Id, add: impl FnOnce(&mut Ui) -> R) -> ModalResponse<R>`
  - `DIALOG_BUTTON_GAP: f32 = 12.0` (`add_space` に渡す値。 部品の間 4 px と合わせて 16 px)

- [ ] **Step 1: 失敗するテストを書く (R8)。** 6 つの別ウィンドウと 6 つのダイアログで、枠の余白 24、角 24、影 10/24/100、背景 `#1C1F26`、線 1 px `#2A2F3A`。 題の文字は 16 px で中央、閉じるボタンは右端、題の下端から中身の上端まで 16 px。 前面でもそうでなくても題の帯に色が付かない。 前面のウィンドウの中のドロップダウンを開くと、その背景は `#3A4050`。 別ウィンドウを開いたままツールバーのドロップダウンを開いても `#3A4050` で、描画の後の `ctx.global_style()` が前と等しい。 ダイアログの文とボタンの間 16 px、ボタンの間 8 px、「消して補正する」の画面は、問いと説明 12、説明とラジオ 12、ラジオの間 4、ラジオとボタン 16。
- [ ] **Step 2: RED を確かめ、実装する。** 枠の余白は左右と下を 24、上を 0 にし、`title_frame` の余白を左右 24、上 24、下 16 にする。 題の大きさは `TextStyle::Heading` を子の Style で 16 にする。
- [ ] **Step 3: 全テストを通し、コミット** `feat: 別ウィンドウと確認のダイアログの枠と間隔をそろえる (#417)`

### Task 6: 高さを保つ所とツールバー

**Files:**
- Modify: `lower_pane.rs`、`guide.rs` (`show_heading`)、`status.rs`、`job_row.rs`、`time_axis.rs`、`app.rs`、`toolbar.rs`、`cache_settings_window.rs`、`tempo_window.rs`
- Test: `app_tests/toolbar.rs`、`app_tests/scrollbar.rs`、`app_tests/job_row.rs`、`app_tests/rhea_unchanged.rs`

**Interfaces:**
- Consumes: `theme::with_row_height`
- Produces: `time_axis::ZOOM_BUTTONS_WIDTH: f64 = 96.0`、ツールバーの部品の高さ 32

- [ ] **Step 1: 失敗するテストを書く (R1、R3)。** ツールバーのアイコンのボタンと再生は 32x32、表示と BPM・拍子のボタンと選択は高さ 32・左右の余白 12・文字が縦の中央、比較対象の選択は `比較なし`・`補正前`・`オリジナル` のどれでも同じ幅で切れない。 拡大・縮小は幅 32、`全体` の文字が左右とも切れず、両端が丸い (角がボタンの高さの半分以上)。 横スクロールバーは 24 px 短い。 「キャンセル」は左右の余白 12、両端が丸く、文字が切れない。 共通の `interact_size.y` を 32 にした Style でも、タブ、段階の見出し、「キャンセル」とその行、文字だけの行 (「キャッシュ設定」の使用量の行、「テンポと拍子」の最上段の行) の高さが変わらない。
- [ ] **Step 2: RED を確かめ、実装する。** タブの見出しは余白 8、角と枠線と背景を今の値に固定する。 `job_row.rs` の幅の計算は、当てた余白 12 を読む。
- [ ] **Step 3: 全テストを通し、コミット** `feat: ツールバーと狭い行のボタンの大きさをそろえる (#417)`

### Task 7: 共通の Style を切り替える

**Files:**
- Modify: `theme.rs` (`apply`)、`app.rs` (`ZOOM_BUTTON_FONT_SIZE` = 12)、`guide.rs` (`NUMBER_FONT_SIZE` = 12、`RESULT_ROW_HEIGHT` = 32、`with_roomy_buttons` の呼び出し)、`theme::with_roomy_buttons` と `ROOMY_BUTTON_PADDING` を使うすべての所 (2 つとも消す)、寸法を literal で確かめる既存のテスト
- Test: `theme.rs` の単体テスト、`app_tests/layout_and_hints.rs` (B1・B2 を読み替える)、`app_tests/fonts_layout.rs` (S7〜S10 を読み替える)

**Interfaces:**
- Consumes: Task 2〜6 のすべて
- Produces: 共通の値。 `interact_size.y` 32、`button_padding` (12, 6)、`icon_width` 16、`icon_spacing` 8、部品の角 18、ツールチップ用の `menu_margin` 横 12・縦 6 と `menu_corner_radius` 14、`popup_shadow` 8/16/90、`text_edit_bg_color` `#2A2F3A`、`widgets.inactive` と `widgets.hovered` の `bg_stroke` なし。 文字は `Small` 12、`Body`・`Button`・`Monospace` 14、`Heading` 16

- [ ] **Step 1: 失敗するテストを書く (R1、R9、R10)。** 右ペイン、ガイド、ダイアログ、別ウィンドウの代表のボタン、入力欄、ドロップダウンが、3 つの表示倍率で高さ 32、左右の余白 12、角 18、文字が縦の中央。 2 行に折り返したボタンは、文字の 1 行分だけ高い。 入力中の欄だけに橙の 1 px の枠が付き、背景は `#2A2F3A` のまま。 フォーカスのあるボタンとドロップダウンは `#3A4050` + 白い枠、選んでいるボタンは `#5A3B1F` + 白い枠。 `text_styles` が上の値。
- [ ] **Step 2: RED を確かめ、`apply` を切り替える。** Task 2〜6 の子の `Ui` で当てた値のうち、共通の値と同じになったものは消す。
- [ ] **Step 3: 落ちた既存のテストを直す。** 直したテストごとに、古い literal、新しい literal、その根拠 (design doc の節か、読み替えの行) を報告の表に書く。 「詳細」の 2 つの欄の高さは、この Task では中身が入る仮の整数にし、値は Task 8 で決める。
- [ ] **Step 4: 全テストを通し、コミット** `feat: 部品の高さと余白と文字の大きさを Rhea に合わせる (#417)`

### Task 8: 画面への収まり

**Files:**
- Modify: `note_section.rs` (`NOTE_SECTION_HEIGHT`、`show_snap_unit_row`)、`auto_correction_section.rs` (`AUTO_CORRECTION_SECTION_HEIGHT`)、`guide.rs` (`show_cover_vocal_step`、`キー` の行)、`export_window.rs`、`license_window.rs`、必要なら別ウィンドウの中身の幅
- Test: `crates/vox-app/src/app_tests/rhea_layout.rs` (新規)、`app_tests/guide.rs` (j12)、`app_tests/auto_correction.rs` (gc9)、`app_tests/track_key.rs`、`app_tests/snap_unit.rs`、`app_tests/timing_correction.rs`、`app_tests/fonts_layout.rs`

**Interfaces:**
- Consumes: Task 7 の共通の値
- Produces: `show_snap_unit_row(ui: &mut Ui, unit: &mut SnapUnit, wrap: bool)` (ガイドだけが `true`)

- [ ] **Step 1: 失敗するテストを書く。**
  - R12: 3 つの表示倍率で、「音符」の欄の `発音位置を直す` と「自動補正」の欄の `選択中の音符の補正を消す` の下の余白が 8 px 以上。 欄の高さを 1 px 減らすと、どれかの表示倍率で 8 px を下回る (最小の整数であること。 測った値の表を報告に書く)。 「詳細」のすべてのボタンが、スクロールの後に押せる
  - R13: 既存の S10 の場面に、最も長いキー・小節・BPM (`400 BPM 推定`、`999 小節 6 拍`、最も長いキー名 + `推定`)、書き出しの勧めの欄が最も高いとき、「エラー」、残りの 5 つのダイアログ (長いパスを含む) を足す
  - R14: ①-2 の最も長い文 (`音符に分けました（12345 個）` と解析中 `100%`) が `…` にならず折り返し、`＋ 追加` と上下の行に重ならない。 文の幅がちょうど残りの幅のときは 1 行、1 px 狭いときは 2 行
  - R15: 右ペイン 200 px で、ガイドのすべてのボタンと選択が右ペインの中にあり押せて、文字が省かれない。 「詳細」のボタンは見えている部分を押せる
- [ ] **Step 2: RED を確かめ、実装する。** ①-2 の行の高さは、文とボタンの高い方 (32 px 以上) にする。 `キー` と `合わせる単位` の行は `horizontal_wrapped` にする。
- [ ] **Step 3: 読み替えの表にある既存のテストだけ、確かめる内容を表のとおり替える。**
- [ ] **Step 4: 全テストを通し、コミット** `feat: 大きくなった部品と文字を画面に収める (#417)`

### Task 9: 文書

**Files:**
- Modify: `docs/design-system.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: feature doc の `### 文書` に挙げた箇所を、実装の値に合わせて直す。** 共通の部品の大きさの表は、design doc の `### 大きさと余白` から、今の実装にあるものを写す。 欄の高さは Task 8 の値を書く。 新しいモジュール (`widgets.rs`、`menu_style.rs`、`slider.rs`、`window_style.rs`) を tech-spec の GUI の実装の節に足す。
- [ ] **Step 2: 確かめる (R18)。** `git grep -n "egui の既定" docs/design-system.md` の各行が、今も変えていない値だけを指すこと、`git grep -n "roomy\|ボタンの余白" docs/design-system.md docs/tech-spec.md docs/glossary.md crates` が何も出さないこと。
- [ ] **Step 3: コミット** `docs: 部品の大きさと文字の大きさを新しい決まりに合わせる (#417)`
