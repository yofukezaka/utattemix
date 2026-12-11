# f020 ダーク基調の配色・役割の色・トラックの並び Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 画面を OS の設定によらずダーク基調にし、トラックの役割ごとに色を固定し、トラック一覧とレーンで歌ってみたボーカルを最上部に並べる。

**Architecture:** 配色と役割の色を新しいモジュール `crates/vox-app/src/theme.rs` に集め、`VoxApp::logic_pass` の最初の呼び出しで egui のテーマを Dark に固定して `Visuals` を差し替える。 表示の順は `track_list::display_order` 1 つで求め、トラック一覧・レーン・入力処理 (レーンの押下) が同じ順を使う。 ドキュメントと保存形式は変えない。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest 0.38.0

**Spec:** [feature doc f020](../specs/2026-12-11-f020-color-track-order.md)、[design doc](../specs/2026-12-11-gui-concept-design.md)、Issue #39

## Global Constraints

- 変更は `crates/vox-app` だけ。 vox-core・保存形式 (`project.json`、`history.bin`、自動保存) は変えない
- 色の値 (feature doc の表、literal): ウィンドウの背景 `#14161B`、パネルの背景 `#1C1F26`、レーンの背景 `#111318`、境界線 `#2A2F3A`、文字 `#E6E8EE`、補足・無効の文字 `#9AA1B2`、強調 `#FF9F45`、選んでいる行の背景 `#262A34`、再生位置 `#FFFFFF`
- 役割の色 (literal): `CoverVocal` `#FF9F45`、`Karaoke` `#4FD1C5`、`OriginalMix` `#B79CFF`、`OriginalVocal` `#5BB8FF`
- 参照切れの文字の色 (`track_list::MISSING_COLOR` と `timeline::LANE_NOTE_COLOR`) は変えない
- レーン・行の高さ 80 px、行の中身 (名前・役割・`参照切れ`) は変えない
- テストの期待値は literal で書き、本番コードの関数 (`role_color` など) で計算しない
- f003〜f007・f017 の既存テストは期待値 (literal) を変えない。 変えてよいのは Task 2 Step 6 の規則に当たるものだけ
- 文書・コメントは日本語、識別子は英語。 glossary の名前 (`role color` → `role_color`) を使う

## Review Focus

- 表示の順とドキュメントの順が違うときに、行のクリック・レーンのドラッグ・参照切れの表示 (`missing`、`notes`) が別のトラックに当たること → C5 と、Task 2 Step 1 の `c5b` (参照切れの文がそのトラックのレーンに出る) で確かめる
- 選択中のトラックの強調が、並べ替えの後に別の行に付くこと → C5 で、クリックした行が強調されることを確かめる
- Undo/Redo・削除の後に並びが更新されないこと → C6
- 既存テストの検出が波形の色 (`WAVEFORM_COLOR`) に依存しており、役割の色にすると黙って 0 本になり誤って通る・落ちること → Task 2 Step 3 で検出の補助を役割の色 4 つに改め、C3 で 0 本でないことを確かめる
- OS がライトのときに一部の部品 (メニューの背景、ダイアログ) だけ明るいまま残ること → C1 で `Theme::Light` の起動でも `ctx.theme()` が Dark で、Dark の `Visuals` が使われることを確かめる

---

### Task 1: 配色と役割の色 (`theme.rs`)

**Files:**
- Create: `crates/vox-app/src/theme.rs`
- Modify: `crates/vox-app/src/main.rs` (`mod theme;`)
- Modify: `crates/vox-app/src/app.rs` (`VoxApp` にフィールド `theme_applied: bool`、`logic_pass` の先頭で 1 回だけ `theme::apply(ctx)`、`show_central` の `CentralPanel` の frame を `Frame::NONE.fill(theme::WINDOW_BACKGROUND)` に)
- Modify: `crates/vox-app/src/track_list.rs`、`crates/vox-app/src/timeline.rs` (色の定数を `theme` の値に置き換え)
- Test: `crates/vox-app/src/theme.rs` (単体テスト)、`crates/vox-app/src/app_tests/theme.rs` (新規。 `app_tests.rs` に `mod theme;`)

**Interfaces:**
- Produces (`crate::theme`):
  - `pub const WINDOW_BACKGROUND: Color32` (`#14161B`)、`PANEL_BACKGROUND` (`#1C1F26`)、`LANE_BACKGROUND` (`#111318`)、`BORDER` (`#2A2F3A`)、`TEXT` (`#E6E8EE`)、`WEAK_TEXT` (`#9AA1B2`)、`ACCENT` (`#FF9F45`)、`SELECTED_ROW` (`#262A34`)、`PLAYHEAD` (`#FFFFFF`)
  - `pub fn role_color(role: TrackRole) -> Color32`
  - `pub fn apply(ctx: &egui::Context)`: `ctx.set_theme(egui::ThemePreference::Dark)` と `ctx.set_visuals_of(egui::Theme::Dark, visuals())`
  - `fn visuals() -> egui::Visuals`: `Visuals::dark()` を元に次を置く (表にない部品の値はここで決める)
    - `panel_fill`・`window_fill` = `PANEL_BACKGROUND`、`extreme_bg_color` = `LANE_BACKGROUND`、`faint_bg_color` = `#181B21`、`window_stroke.color` = `BORDER`
    - `override_text_color` = `Some(TEXT)`。 無効の文字は egui の `weak_text_color` を使うため `widgets.noninteractive.fg_stroke.color` = `WEAK_TEXT`
    - `widgets.noninteractive`: `bg_fill`・`weak_bg_fill` = `PANEL_BACKGROUND`、`bg_stroke.color` = `BORDER`
    - `widgets.inactive`: `bg_fill`・`weak_bg_fill` = `BORDER` (`#2A2F3A`)、`fg_stroke.color` = `TEXT`
    - `widgets.hovered`: `bg_fill`・`weak_bg_fill` = `#323744`、`bg_stroke.color` = `#454B5A`
    - `widgets.active`・`widgets.open`: `bg_fill`・`weak_bg_fill` = `#3A4050`
    - `selection.bg_fill` = `#5A3B1F`、`selection.stroke.color` = `ACCENT`
- 色の定数の置き換え (Task 1 で行う。 値は literal):
  - `track_list.rs`: `BACKGROUND`・`HEADER_BACKGROUND` → `theme::PANEL_BACKGROUND`、`ROW_SEPARATOR` → `theme::BORDER`、`SELECTED_BACKGROUND` → `theme::SELECTED_ROW`
  - `timeline.rs`: `LANE_BACKGROUND` → `theme::LANE_BACKGROUND`、`LANE_BACKGROUND_ALT` → `#15171D`、`LANE_SEPARATOR` → `theme::BORDER`、`RULER_BACKGROUND` → `theme::PANEL_BACKGROUND`、`TICK_COLOR`・`TICK_LABEL_COLOR` → `theme::WEAK_TEXT`、`SCROLLBAR_GROOVE` → `theme::LANE_BACKGROUND`、`SCROLLBAR_THUMB` → `#3A4050`、`SELECTION_FILL` → `Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 40)`、`PLAYHEAD_COLOR` → `theme::PLAYHEAD`
  - `TICK_COLOR` と `PLAYHEAD_COLOR` はテストが使う `pub const` のまま残し、値だけ変える。 `TICK_COLOR` と `TICK_LABEL_COLOR` が同じ値になっても、テストの検出は線 (`line_segment`) と文字で別なので衝突しない。 衝突するテストがあれば Step 4 で報告する

- [ ] **Step 1: 失敗するテストを書く**

`theme.rs` の `#[cfg(test)] mod tests`:

```rust
#[test]
fn c2_role_colors_are_the_fixed_values_and_distinct() {
    assert_eq!(role_color(TrackRole::CoverVocal), Color32::from_rgb(0xFF, 0x9F, 0x45));
    assert_eq!(role_color(TrackRole::Karaoke), Color32::from_rgb(0x4F, 0xD1, 0xC5));
    assert_eq!(role_color(TrackRole::OriginalMix), Color32::from_rgb(0xB7, 0x9C, 0xFF));
    assert_eq!(role_color(TrackRole::OriginalVocal), Color32::from_rgb(0x5B, 0xB8, 0xFF));
    // 4 つが互いに異なる (HashSet に入れて 4 個)
}
```

`app_tests/theme.rs`: `Fixture` にシステムのテーマを与えて起動する入口 `Fixture::with_system_theme(label: &str, theme: egui::Theme) -> Fixture` を加える (`Harness::builder().with_theme(theme)`。 `egui_kittest-0.38.0/src/builder.rs` の 113 行)。 既存の `with_parts` に引数を足す形でも、builder を共有する形でもよいが、既存の呼び出しは変えない。

```rust
#[test]
fn c1_light_system_theme_starts_dark() { /* Theme::Light で起動 */ }
#[test]
fn c1_dark_system_theme_starts_dark() { /* Theme::Dark で起動 */ }
// どちらも 2 フレーム描画した後:
// assert_eq!(ctx.theme(), egui::Theme::Dark);
// assert_eq!(ctx.style().visuals.panel_fill, Color32::from_rgb(0x1C, 0x1F, 0x26));
// 中央の領域に Color32::from_rgb(0x14, 0x16, 0x1B) で塗った矩形の Shape がある (出力の shapes を探す)
// トラック一覧の背景に Color32::from_rgb(0x1C, 0x1F, 0x26) で塗った矩形がある
```

- [ ] **Step 2: テストが失敗することを確かめる**

Run: `cargo test -p vox-app c1_ c2_`
Expected: コンパイルエラー (`theme` がない) または FAIL

- [ ] **Step 3: `theme.rs` を実装し、`logic_pass`・`show_central`・色の定数を置き換える**

- [ ] **Step 4: テストを通す**

Run: `cargo test -p vox-app`
Expected: c1・c2 を含めすべて PASS。 既存テストの期待値は変えない (色の定数を参照するテストは定数経由なので変更不要)

- [ ] **Step 5: Commit**

```bash
git add crates/vox-app/src/theme.rs crates/vox-app/src/main.rs crates/vox-app/src/app.rs crates/vox-app/src/track_list.rs crates/vox-app/src/timeline.rs crates/vox-app/src/app_tests.rs crates/vox-app/src/app_tests/theme.rs
git commit -m "feat: 画面をダーク基調の配色にし役割の色を定める"
```

---

### Task 2: 役割の色の帯・波形と、歌ってみたボーカルを最上部に並べる

**Files:**
- Modify: `crates/vox-app/src/track_list.rs` (`display_order`、行の左端の帯)
- Modify: `crates/vox-app/src/timeline.rs` (`LaneSource` に `color: Color32`、`paint_waveform` はその色で描く。 `WAVEFORM_COLOR` を消す)
- Modify: `crates/vox-app/src/app.rs` (`show_central` で表示の順のトラック列を使う。 `Layout` に `track_strips`)
- Modify: `crates/vox-app/src/app/input.rs` (`track_ids` を表示の順で作る)
- Modify: 既存テストの補助 (`app_tests.rs`、`app_tests/lane.rs` の `WAVEFORM_COLOR` の検出)
- Test: `crates/vox-app/src/app_tests/theme.rs` (C3〜C6)、`crates/vox-app/src/track_list.rs` (単体テスト)

**Interfaces:**
- Consumes: `theme::role_color(role: TrackRole) -> Color32` (Task 1)
- Produces:
  - `pub fn track_list::display_order(tracks: &[Arc<Track>]) -> Vec<Arc<Track>>`: `CoverVocal` のトラックをドキュメントの順で先に、ほかの役割のトラックをドキュメントの順で後に並べた列 (安定)。 トラック一覧・レーン・`input.rs` のレーンの押下はこれだけを使う
  - `pub const track_list::ROLE_STRIP_WIDTH: f32 = 4.0` (行の左端の帯の幅 px)。 帯は行の左端から幅 4 px、行の高さいっぱいに `role_color(track.role)` で塗る。 非表示のトラックでも塗る
  - `Layout::track_strips: Vec<(TrackId, Color32)>`: 描いた行の帯 (表示の順。 `track_rows` と同じく表示の外の行も含む)
  - `LaneSource::color: Color32` (= `role_color(track.role)`)
  - テストの補助: `WAVEFORM_COLOR` の代わりに、役割の色 4 つのどれかの縦線を数える補助 (例: `Fixture::waveform_lines()`、`lane.rs` の補助は色を引数に取るか 4 色を数える)。 名前は実装者が決める

- [ ] **Step 1: 失敗するテストを書く**

`track_list.rs` の単体テスト:

```rust
#[test]
fn display_order_puts_cover_vocals_first_in_document_order() {
    // ドキュメントの順: Karaoke(id1), CoverVocal(id2), OriginalMix(id3), CoverVocal(id4)
    // 期待: [2, 4, 1, 3] (TrackId の列で比べる)
}
#[test]
fn display_order_keeps_document_order_without_cover_vocals() {
    // Karaoke(id1), OriginalVocal(id2) → [1, 2]
}
```

`app_tests/theme.rs` (読み込みはメニュー「ファイル」>「音声を読み込む」の既存の補助を使う。 音源は既存テストと同じ合成の WAV):

- `c3_strips_and_waveforms_use_the_role_colors`: 4 つの役割を 1 つずつ読み込む。 `layout().track_strips` の各トラックの色が、役割に対応する literal の色 (`#FF9F45` など) である。 各レーンの y の範囲に、その役割の literal の色の縦線が 1 本以上あり、ほかの 3 色の縦線は 0 本である。 1 つのトラックを非表示にした後は、そのトラックの帯の色は変わらず、そのレーンの範囲の役割の色の縦線は 0 本である (表示と非表示の両側)
- `c4_cover_vocals_are_listed_first`: カラオケ音源、歌ってみたボーカル、オリジナル音源、歌ってみたボーカルの順に読み込む。 `layout().track_rows` の TrackId の列が、ドキュメントの id で [2 番目に読み込んだもの, 4 番目, 1 番目, 3 番目] である (読み込み順の TrackId を literal の `TrackId(n)` で書く)。 `track_list_row_tops` と `lane_tops` が要素ごとに等しい
- `c5_clicks_and_drags_follow_the_display_order`: C4 の状態で、表示の 1 行目をクリックすると 2 番目に読み込んだトラックが選ばれ強調される。 3 行目をクリックすると 1 番目 (カラオケ音源) が選ばれる。 3 段目のレーンを横にドラッグすると、カラオケ音源のトラックの `offset` だけが変わり、ほかの 3 つの `offset` は 0 のまま
- `c5b_missing_note_is_on_the_lane_of_its_track`: 表示の順とドキュメントの順が違う状態で、ドキュメントの 1 番目 (カラオケ音源) の参照切れの文が表示の 3 段目のレーンの y の範囲に出る。 参照切れの作り方は既存の参照切れのテストの方法に合わせる (作るのが重い場合は、`missing` と `notes` を表示の順で作ることを `show_central` の単体の確認で代えてよい。 どちらにしたかを報告に書く)
- `c6_reorder_is_display_only`: C4 の状態で保存し、`project.json` のトラックの役割の並びが読み込んだ順 (Karaoke, CoverVocal, OriginalMix, CoverVocal) のままである。 `session().document().tracks()` の順も同じ。 表示の 1 行目の歌ってみたボーカルを選んで削除し、`track_rows` の 1 行目がもう 1 つの歌ってみたボーカルになることを確かめ、Undo すると `track_rows` の 1 行目が削除したトラックに戻り、ドキュメントの順も元に戻る

- [ ] **Step 2: テストが失敗することを確かめる**

Run: `cargo test -p vox-app display_order c3_ c4_ c5_ c5b_ c6_`
Expected: コンパイルエラーまたは FAIL

- [ ] **Step 3: 実装する**

- `display_order` を実装し、`show_central` の `tracks` を `display_order(self.session.document().tracks())` にする (`missing`・`notes`・`lanes` はこの列から作る)。 `input.rs` の `track_ids` も `display_order` から作る。 縦スクロールの制限 (`set_geometry` の `tracks.len()`) は数だけなので変わらない
- `track_list::show` で帯を描き `track_strips` に入れる (`show` の引数に `&mut Vec<(TrackId, Color32)>` を足すか、`rows` の要素を広げる。 どちらでもよい)
- `LaneSource` に `color` を足し、`paint_waveform` はその色で描く。 `WAVEFORM_COLOR` を消し、既存テストの検出の補助を役割の色に改める

- [ ] **Step 4: 新しいテストを通す**

Run: `cargo test -p vox-app display_order c3_ c4_ c5_ c5b_ c6_`
Expected: PASS

- [ ] **Step 5: 全体のテストを流す**

Run: `cargo test -p vox-app`
Expected: すべて PASS。 失敗したテストは Step 6 に従う

- [ ] **Step 6: 並びに依存する既存テストの扱い**

失敗した既存テストのうち、次の両方を満たすものだけ期待値を変えてよい (feature doc の `### Phase 1 からの意図した変更`)。
- 歌ってみたボーカルのトラックを、ほかの役割のトラックより後に読み込む (またはドキュメントで後ろに持つ)
- 失敗の原因が、行・レーンの位置を順番 (何行目・何段目、`row_tops[i]`・`lane_tops[i]`・クリックする y) で読む部分である

変えるときは、表示の順に合わせて読む位置 (添字や y) だけを変え、確かめる値 (literal) は変えない。 どちらにも当たらない失敗は実装の誤りとして直す。 変えたテストの名前と理由を報告に一覧で書く (PR に載せる)。 変えたテストが 1 つもなければ「なし」と書く

- [ ] **Step 7: Commit**

```bash
git add crates/vox-app/src
git commit -m "feat: トラック一覧とレーンに役割の色を付け、歌ってみたボーカルを最上部に並べる"
```

## 実装計画で決めることへの回答

| 項目 | 回答 |
| --- | --- |
| 表にない部品の色と egui の設定 | Task 1 の `visuals()` (egui の `Visuals` の各フィールド) と、`track_list.rs`・`timeline.rs` の定数の置き換え |
| 役割の色の関数の名前と置き場所 | `crate::theme::role_color(role: TrackRole) -> Color32` (`crates/vox-app/src/theme.rs`) |
| 行の帯の幅 | 4 px (`track_list::ROLE_STRIP_WIDTH`) |
| 表示の順の関数の置き場所 | `crate::track_list::display_order`。 トラック一覧・レーン・入力処理が同じ関数を使う |
| C1 で OS のテーマを与える方法 | `egui_kittest::HarnessBuilder::with_theme` (`egui_kittest-0.38.0/src/builder.rs` の 113 行) で `Theme::Light` と `Theme::Dark` を与える |
| 期待値を変えるテストの洗い出し | Task 2 Step 6 の規則で、全体のテストを流して失敗したものから選ぶ。 名前は実装者の報告と PR に挙げる |
| 検証の手段・期待値・置き場所 | C1〜C6 は `cargo test` (`app_tests/theme.rs`、`theme.rs`・`track_list.rs` の単体テスト)。 C7 は `cargo test --workspace` の全件成功と、Step 6 の一覧 |
