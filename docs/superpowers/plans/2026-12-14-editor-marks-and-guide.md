# f056 声の大きさの帯・手で直した印・ガイドの ①-4 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集に声の大きさの帯と手で直した印を描き、ガイドの ① の手順 4 に説明・「半音に合わせる」・「揺れ」スライダーを出す (Issue #112)。

**Architecture:** 変更は vox-app だけ。 帯と印は `vocal_editor_view.rs` の描画に足す (当たり判定は変えない)。 ①-4 は `guide.rs` に描き、スライダーは f054 の部品 (`show_scale_slider`) と押下の経路 (`press_scale_slider` が見る `layout.modulation_slider`) をそのまま使う。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest

**Spec:** [docs/superpowers/specs/2026-12-12-f056-editor-marks-and-guide.md](../specs/2026-12-12-f056-editor-marks-and-guide.md) (design doc: [2026-12-12-phase2-manual-editing-design.md](../specs/2026-12-12-phase2-manual-editing-design.md))

## Global Constraints

- 対象クレートは vox-app (と docs)。 vox-model・vox-core・vox-render は変えない
- 期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- 既存テストの期待値は、`## 意図した変更のテスト` の表にあるものだけ変えてよい。 それ以外が変わるなら、変えずに止めて報告する
- 帯は表示だけ。 音符の選択・ドラッグの当たり判定 (`note_body_rect`、`note_body_rects`) を変えない
- 「声の大きさ」の表示の状態は `VocalEditorState` に持ち、起動時は表示。 プロジェクトにもアプリの設定 (eframe の永続化を含む) にも保存しない。 ドキュメントの差し替えで変えない
- ①-4 の説明の文は literal: 「音符を上下にドラッグすると音の高さが変わります。右クリックで分割・結合・無音にできます。」
- ①-4 に「ふらつき」のスライダーと「拍に合わせる」は置かない。 手順 2・3 は無効の表示のまま
- Phase 3 以降の機能に手を付けない

## 決めたこと (feature doc の `## 実装計画で決めること` への答え)

判断の記録: [docs/thoughts/2026-12-14-f056-plan-decisions.md](../../thoughts/2026-12-14-f056-plan-decisions.md)

1. **帯の太さの写し方:** フレーム n の太さ `t = clamp((db − (−60)) / 50, 0, 1) × 6` px。 定数は `LOUDNESS_MIN_DB = -60.0`、`LOUDNESS_MAX_DB = -10.0`、`LOUDNESS_BAND_MAX_HEIGHT = 6.0`。 −60 dB 以下は 0 (描かない)、−10 dB 以上は 6 px
2. **帯の位置:** 音符の本体の下端から `LOUDNESS_BAND_GAP = 2.0` px 下を上端とし、下へ太さの分だけ伸ばす。 横はフレーム n が覆う元音源時刻 `[n·hop, (n+1)·hop)` (ピッチカーブの表示が点を置く `n·hop` を左端とする) を、トラックの `TrackTimebase` で x にした範囲を、音符の本体の横の範囲 (`note_body_rect` の left..right) に切ったもの
3. **帯の色と描き方:** 音符ごとに `egui::Mesh` を 1 つ (`Shape::Mesh`)。 太さが 0 より大きいフレームごとに矩形 (頂点 4 つ) を足す (最終ブランチレビューで、x の整数部が同じ 1 px の列ごとに最大の太さの矩形 1 つへまとめる形に改めた。 判断の記録の §8)。 色は `NOTE_COLOR` の不透明度 77 (`LOUDNESS_BAND_ALPHA = 77`)。 無音の音符は `MUTED_NOTE_COLOR` の不透明度 77 (薄くはしない。 色で無音を示す)。 信頼度の低い音符も同じ帯。 帯は音符の本体より先に描く
4. **帯を描かないとき:** `show_loudness` が偽のとき、解析のフレームがないとき (`AnalysisView.frames` が `None`)、音符の本体が見えている領域の外のとき
5. **手で直した印:** `Note::has_manual_edit` が真の音符の本体の左上に、直角三角形を `Shape::convex_polygon` で塗る。 頂点は `(left+2, top+2)`、`(left+2+L, top+2)`、`(left+2, top+2+L)`、`L = min(7.0, body.width() − 4.0)`。 `L < 2.0` なら描かない。 色は `MANUAL_MARK_COLOR = Color32::WHITE`、輪郭なし。 本体・輪郭 (選択・無音・破線) の後に描く。 選んだ音符の輪郭 (内側 2 px) の内側に収まる
6. **①-4 の並べ方:** 手順 4 の題の行 (高さ 28、丸は有効の色 `theme::TEXT`) の下に、ガイドの内容の左端 (左の `HANDLE_WIDTH` を除いた範囲) から `SIDE_PADDING` (8) 内側、右も `SIDE_PADDING` 内側の幅 W に、上から説明の文 (折り返す `Label`、色 `theme::TEXT`、`.truncate()` しない)、`ui.checkbox(snap, "半音に合わせる")`、`show_scale_slider(ui, W, NoteScaleKind::Modulation, view.modulation_percent, view.enabled)` を並べる。 項目の間は 6 px、スライダーの下に 8 px。 題の丸の位置の揃え (題の左端) には合わせない (最小の幅 200 px で W = 178 px、スライダーのレールが 66 px 取れるため)
7. **①-4 のスライダーの当たり判定:** `guide::show` が返すスライダーの `SliderLayout` を、ガイドの `ScrollArea` の見えている範囲 (と左の `HANDLE_WIDTH` を除いた範囲) で切り、`Guide` の腕で `layout.modulation_slider` に入れる (`layout.drift_slider` は `None` のまま)。 切る関数は `note_section.rs` の `visible_part` を `pub(crate)` にして使う。 押下・ドラッグ・取り消しは f054 の経路 (`press_scale_slider`、`NoteScaleTool`) のまま。 表示の値は `App::scale_view()` を使う
8. **`guide::show` の形:** `pub fn show(ui, rect, open: &mut GuideStage, cover: CoverVocalStep, load_enabled: bool, snap_to_semitone: &mut bool, scale: &ScaleView) -> GuideOutput`。 `pub struct GuideOutput { pub load_requested: bool, pub modulation_slider: Option<ScaleSliderLayout> }`。 ① を開いていないときは `modulation_slider` が `None`
9. **DG7 の再生の確かめ方:** 出力の差し替え (ジョブが終わるたびに、そのフレーズが仮の版の出力に替わる) は、vox-core の VA8 (`render_playback_tests.rs` の `va8_dragging_a_scale_replaces_the_phrase_each_time_a_job_finishes`) が `update_transaction` の経路で確かめている。 ①-4 のスライダーは「詳細」と同じ `press_scale_slider` → `NoteScaleTool` → `update_transaction` を通るので、vox-app のテストでは、その経路に載っていることと、レンダラーに仮の版が渡ることを確かめる。 手段は次のとおり
   - vox-app の `[dev-dependencies]` に、ワークスペースのクレート `vox-render` を足す (外部の依存ではないので ADR は要らない。 `scripts/check-adr.ps1` はワークスペースのクレートを除く)
   - `session_mut().set_voice_renderer_for_test(..)` (vox-core の `test-hooks`) に、受けた `PhraseRenderInput` の音符の揺れの倍率を記録してから `PsolaRenderer` に任せるレンダラーを入れる
   - 再生中にガイドのスライダーを 150% までドラッグし (離さない)、`in_transaction()` が真のまま、記録に 1.5 の倍率を持つジョブが現れることを、`WAIT_LIMIT` を上限に待って確かめる。 続けて 180% まで動かし、1.8 のジョブが現れることを確かめる。 離すと履歴が 1 段増える
   - 基準を取る前に、動いているジョブの結果がすべて届くまで待つ (#110 の VA2 の規則)
   - 再生中でないとジョブが出ない作りなら、再生を始めてから確かめる。 記録に現れない場合は、仕組みを作り足さずに止めて報告する
10. **確かめる手段:** DG1〜DG9 は `cargo test` (egui_kittest の `Fixture`、`Fixture::shapes()`、読み上げのノード)。 DG10 はレビューで確かめる

## 意図した変更のテスト

| テスト | 変えてよいこと |
| --- | --- |
| `crates/vox-app/src/app_tests/menu.rs` の `m2_view_menu_items` | 項目の並びの「ピッチカーブ」の次に「声の大きさ」を足す。 区切りの組 `("ピッチカーブ", "拡大")` を `("声の大きさ", "拡大")` にする。 「声の大きさ」のチェックが `Toggled::True` であることを足す |
| `crates/vox-app/src/app_tests/guide.rs` の、① を開いたときの手順 4 についての期待値 (`p8_only_the_open_stage_steps_are_shown_disabled` と、`j12_*` の手順の題の一覧) | 手順 4 の題が有効 (無効でない) になる。 手順 4 の丸の線の色が `theme::TEXT` になる。 ① を開いたときの押せる部品に、手順 4 のチェックボックス「半音に合わせる」とスライダー「揺れ」が加わる。 手順 2・3 と、ほかの段階の期待値は変えない |

- 起動直後の右ペインはガイドで、① が開いている。 そのため Task 3 の後は、既存のテストの画面のほとんどに、手順 4 のチェックボックス「半音に合わせる」とスライダー「揺れ」と `layout.modulation_slider` の矩形が加わる。 計画の時点で grep した範囲 (`Role::CheckBox`・`Role::Slider` を数えるテスト、`modulation_slider`、`guide_circles` の半径 9 の丸とスライダーのつまみ (半径 7) の区別) では、上の表のほかに期待値が変わるテストは見つからなかった。 ほかのテストが変わる場合は、変えずに止めて報告する
- `"半音に合わせる"` を `query_by_role_and_label` で 1 つだけ取るテスト (`pitch_move.rs` の `snap_checkbox` など) は、ガイドにも同じ文言のチェックボックスが出ると、どちらか一方を取れなくなるおそれがある。 そうなったら、テストの補助の側で「詳細」の領域に絞る形に直してよい (期待値は変えない)

## Review Focus

1. ガイドを縦にスクロールしてスライダーが半分隠れたとき、見えている部分だけが押下に反応し、隠れた部分 (と右ペインの外) を押しても揺れの倍率が変わらない
2. ガイドのスライダーをドラッグしている最中に、右ペインを「詳細」に切り替えたり、フォーカスを失ったり、ドキュメントが差し替わったりしても、トランザクションが開いたまま残らない
3. トラックの開始位置補正 (オフセット) が 0 でないとき、帯の横の位置が音符の本体と揃う
4. 本体の幅が 6 px 未満の短い音符でも、印の計算が panic せず、印は描かれない (幅 6 px と 5 px の両側)
5. 縮小して 1 px に多数のフレームが入っても、帯の描画が見えている音符だけで済む (画面の外の音符で Mesh を作らない)

各項目のテストは、その項目のコードを持つタスクに入れた。

---

### Task 1: 声の大きさの帯と「表示」メニューの「声の大きさ」

**Files:**
- Modify: `crates/vox-app/src/vocal_editor.rs` (`VocalEditorState.show_loudness`)
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (帯の描画、`VocalEditorView.show_loudness`)
- Modify: `crates/vox-app/src/app/menu.rs` (「表示」メニュー)
- Modify: `crates/vox-app/src/app.rs` (表示の状態を渡す)
- Create: `crates/vox-app/src/app_tests/loudness_band.rs` (と `app_tests.rs` の `mod`)
- Modify: `crates/vox-app/src/app_tests/menu.rs` (`m2_view_menu_items`。 意図した変更)

**Interfaces:**
- Produces: `VocalEditorState { pub show_loudness: bool, .. }` (`new()` で `true`)。 定数 `LOUDNESS_MIN_DB`、`LOUDNESS_MAX_DB`、`LOUDNESS_BAND_MAX_HEIGHT`、`LOUDNESS_BAND_GAP`、`LOUDNESS_BAND_ALPHA` (`vocal_editor_view.rs`、`pub(crate)`)

- [ ] **Step 1: テストを書く** (`loudness_band.rs`)。 声の大きさの列を差し替えられる fixture の補助 (今の `frames_from` は −30 dB 固定) を足し、帯の `Shape::Mesh` を色で拾う補助を書く
  - `dg1_the_band_is_drawn_under_each_note_and_grows_with_loudness`: 起動直後、表示対象の各音符に帯が 1 つ。 フレームの dB が −60 → 太さ 0 (矩形なし)、−59 → 0.12、−35 → 3.0、−11 → 5.88、−10 → 6.0、0 → 6.0。 上端は本体の下端 + 2.0。 横は本体の横の範囲に収まる
  - `dg1_a_muted_note_has_a_gray_band`: 無音の音符の帯の色が `MUTED_NOTE_COLOR` の不透明度 77
  - `dg1_no_band_without_analysis_frames`: 解析のフレームがないとき帯はない
  - `dg1_the_band_follows_the_track_offset` (Review Focus 3): オフセット 0.5 秒のトラックで、帯の左端・右端が本体の左端・右端と一致する
  - `dg1_no_mesh_for_notes_outside_the_view` (Review Focus 5): 画面の外の音符の帯の Mesh がない
  - `dg2_view_menu_toggles_the_band`: 「表示」メニューの「ピッチカーブ」の下に「声の大きさ」、起動直後チェックあり、押すと帯が消えてチェックが外れ、もう一度押すと戻る
  - `dg2_new_and_open_keep_the_setting_and_it_is_not_saved`: 非表示にして新規・開くの後も非表示。 save_as の project.json・settings のフォルダ・`eframe::App::save` の書き込みに `"show_loudness"` と「声の大きさ」がない (解析のフレームのファイルは `loudness_db` の列を持つので、`"loudness"` では探さない)。 `Fixture::with_config` で起動し直すと表示に戻る (前例: `pitch_move.rs` の PM9、`curve_draw.rs` の `cd3_draw_curve_starts_off_and_is_not_saved`)
  - `dg3_pressing_the_band_does_not_select_the_note`: 帯の上 (本体の下端 + 3 px) の押下で音符の選択もドキュメントも変わらず、空いた場所の操作 (選択の解除) になる。 本体の下端 − 1 px の押下は音符を選ぶ (境界の両側)
- [ ] **Step 2: 実行して RED を確かめる** — `cargo test -p vox-app loudness_band` が、帯がない・項目がないことで落ちる
- [ ] **Step 3: 実装する** — `決めたこと` 1〜4。 「表示」メニューの項目は `menu_items::check_item(ui, "声の大きさ", true, self.vocal_editor.show_loudness)` を「ピッチカーブ」の次に置く。 `m2_view_menu_items` を表のとおり改める
- [ ] **Step 4: `cargo test -p vox-app` が通ることを確かめる**
- [ ] **Step 5: コミット** — `feat: ボーカル編集に声の大きさの帯を描き、「表示」メニューで切り替える (f056)`

### Task 2: 手で直した印

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`paint_notes` の後に印)
- Create: `crates/vox-app/src/app_tests/manual_mark.rs` (と `mod`)

**Interfaces:**
- Produces: 定数 `MANUAL_MARK_COLOR`、`MANUAL_MARK_SIZE = 7.0`、`MANUAL_MARK_INSET = 2.0` (`pub(crate)`)

- [ ] **Step 1: テストを書く** (`manual_mark.rs`)。 `Shape::Path` (convex_polygon、塗り `MANUAL_MARK_COLOR`、3 点) を拾う補助
  - `dg4_only_manually_edited_notes_have_the_mark`: 中心音高・揺れの倍率・無音化・描いたカーブ・境界の印・開始位置の `manual`・長さの `manual` のそれぞれを持つ音符に印があり、頂点が `決めたこと` 5 の literal。 手で直していない音符に印がない
  - `dg4_the_mark_is_seen_together_with_other_styles`: 信頼度の低い音符 (破線)、選んだ音符 (選択の輪郭)、無音の音符 (灰色の塗り) に、それぞれの表示と印が同時に出る
  - `dg4_reverting_the_pitch_removes_the_mark`: 音高を動かして印が出て、「音高を元に戻す」で消える
  - `dg4_setting_the_scale_back_to_100_removes_the_mark`: 「詳細」の「揺れ」で 150% にすると印が出て、100% に戻すと消える。 101% では残る (境界の両側)
  - `dg4_a_narrow_note_has_no_mark` (Review Focus 4): 本体の幅 6 px で L = 2.0 の印があり、幅 5 px で印がない。 panic しない
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装する** — `決めたこと` 5
- [ ] **Step 4: `cargo test -p vox-app` が通ることを確かめる**
- [ ] **Step 5: コミット** — `feat: 手で直した音符の左上に印を描く (f056)`

### Task 3: ガイドの ①-4

**Files:**
- Modify: `crates/vox-app/src/guide.rs` (手順 4 の中身、`GuideOutput`)
- Modify: `crates/vox-app/src/app.rs` (`Guide` の腕)
- Modify: `crates/vox-app/src/note_section.rs` (`visible_part` を `pub(crate)`)
- Modify: `crates/vox-app/Cargo.toml` (`[dev-dependencies]` に `vox-render`。 `決めたこと` 9)
- Create: `crates/vox-app/src/app_tests/guide_manual_step.rs` (と `mod`)
- Modify: `crates/vox-app/src/app_tests/guide.rs` (意図した変更の表のとおり)

**Interfaces:**
- Consumes: `scale_slider::show_scale_slider`、`ScaleSliderLayout`、`note_section::ScaleView`、`App::scale_view()`、`input.rs` の `press_scale_slider` (`layout.modulation_slider` を見る)
- Produces: `guide::show(..) -> GuideOutput` (`決めたこと` 8)

- [ ] **Step 1: テストを書く** (`guide_manual_step.rs`)
  - `dg5_opening_basic_shows_step_4_contents_in_order`: ① を開くと、手順 4 の題が有効で丸が `theme::TEXT`、その下に説明の文・チェックボックス「半音に合わせる」・スライダー「揺れ」がこの順 (上から)。 「ふらつき」と「拍に合わせる」はない。 手順 2・3 は無効のまま。 ② を開くと (① は閉じる) これらがない
  - `dg6_the_guide_checkbox_and_the_detail_checkbox_share_the_setting`: ガイドで切り替えると `snap_to_semitone` が変わり、「詳細」に切り替えるとそのチェックボックスも同じ値。 「詳細」で変えてガイドに戻ると同じ値。 音高のドラッグのスナップがその値になる
  - `dg7_the_slider_is_disabled_without_a_selection_and_shows_the_anchor_value`: 選んだ音符 0 個で無効・100%。 1 個選ぶと起点の値 (例: 150%) を出す
  - `dg7_dragging_the_guide_slider_sets_the_scale_with_one_history_step`: ドラッグで選んだ音符の揺れの倍率が変わり、履歴が 1 段増える
  - `dg7_dragging_during_playback_replaces_the_phrase_each_time_a_job_finishes`: `決めたこと` 9
  - `dg8_the_description_wraps_at_the_narrowest_side_pane`: 右ペインを最小の幅 (200 px) にしても、説明の文の読み上げの文言が全文で、描いた文字に省略記号がなく、文の矩形がガイドの領域の左右の内側にあり、2 行以上 (高さが 1 行の 2 倍以上)
  - `dg8_a_partly_scrolled_slider_reacts_only_in_the_visible_part` (Review Focus 1): 窓を低くしてガイドをスクロールし、スライダーの見えている部分の押下だけで倍率が変わり、隠れた部分の押下では変わらない
  - `dg7_switching_to_detail_mid_drag_leaves_no_transaction` (Review Focus 2): ガイドのスライダーをドラッグ中にフォーカスを失う・ドキュメントを差し替える、の後にトランザクションが残らない (f054 の rf6 と同じ確かめ方)
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装する** — `決めたこと` 6〜8。 `app_tests/guide.rs` の期待値を表のとおり改める
- [ ] **Step 4: `cargo test -p vox-app` が通ることを確かめる**
- [ ] **Step 5: コミット** — `feat: ガイドの ①-4 に説明・半音に合わせる・揺れのスライダーを出す (f056)`

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md` (`## ボーカル編集` の表示内容、`## ガイド` の ①-4)
- Modify: `docs/glossary.md` (声の大きさの帯、手で直した印)
- Modify: `docs/tech-spec.md` (`## GUI の実装` にガイドの ①-4 のスライダーの当たり判定が `layout.modulation_slider` を共有すること。 既存の記述が f056 の内容と食い違えば直す)

- [ ] **Step 1: feature doc の `### 文書` のとおりに書く** — 「拍・半音に合わせる切り替え」の記述は残す。 名前と定数はコードに合わせる
- [ ] **Step 2: `cargo test --workspace` が通ることを確かめる**
- [ ] **Step 3: コミット** — `docs: 声の大きさの帯・手で直した印・ガイドの ①-4 を spec と glossary に反映する (f056)`
