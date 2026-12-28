# スライダーの吸い付きと補正率の既定値 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** すべてのスライダーをマウスで基準の値に吸い付かせ (Alt で外せる)、「詳細」の補正率の起動時の値を 50% にする。

**Architecture:** 吸い付くかの判定 (距離、端の優先、Alt) を `slider.rs` の純粋な関数 `snaps` 1 つに置く。 自前のスライダー (`SliderTool`、`NoteScaleTool`) は x を値にする所でこれを使い、Alt が変わったら入力処理の最後で当て直す。 `percent_slider` は、`egui::Slider` を置いた後に、ポインターで押している描画だけ値と読み上げの値を 50 に置き換える。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f207](../specs/2026-12-28-f207-slider-snap.md)、[design doc](../specs/2026-12-28-track-row-and-slider-snap-design.md)、[Issue #454](https://github.com/yofukezaka/utattemix/issues/454)

## Global Constraints

- 吸い付く範囲は、吸い付く位置の左右 4 px (ちょうどを含む)。 吸い付いた値は表の値ちょうど: 音量 `0.0` dB、パン `0.0`、揺れ・ふらつき 100%、補正率・タイミングの強さ 50
- つまみの中心が動く範囲の両端とその外側では、範囲に入っていても吸い付かず、今の割り当て (端の値) にする
- Alt は値を決める時点で見る。 押していれば今の割り当てのまま。 ボタンを離した後の Alt は値を変えない
- 吸い付くのはポインターの操作だけ。 矢印キー、数値入力、読み上げの機能の指定には効かせない
- 判定 (距離、端の優先、Alt) は `slider.rs` の `snaps` の 1 か所だけに置く。 音量の x から dB への変換は `SliderTool` (が使う `SliderKind::command`) だけが持つ (f209 が使う)
- 1 回のドラッグは「元に戻す」の 1 回。 値が変わらなければ回数を増やさない。 補正率とタイミングの強さは回数を増やさない
- ガイドの `補正の強さ` (`CorrectionStrength`、`ふつう` = 80%) は変えない。 スライダーのまわりに説明の文やホバーの文を足さない。 依存、保存形式、アプリの設定は変えない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界は両側の値で確かめる
- コードの名前は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語。 帰属行は、コミットするセッション自身の指定に従う
- 行番号は main (20c0bf6a) の時点のもの

## Review Focus

1. 同じ描画の中で、ボタンを離した直後に Alt が変わる: 離した出来事の時点の Alt で決まる (Task 1、Task 2)
2. Alt を押したままドラッグ中にウィンドウのフォーカスが外れる: その時点の値で確定し、その後の Alt では変わらない (Task 1)
3. ドラッグの途中で吸い付く範囲を通り抜ける: 範囲の外に出れば、今の割り当てに戻る (Task 1、Task 2)
4. 溝を押して動かさずに Alt だけを変える (音量など): 離すまで値も「元に戻す」の回数も変わらない (Task 1)
5. ポインターの座標の丸めで、ちょうど 4 px が範囲から外れる (Task 1)

## 実装計画で決めること への答え

- **判定の関数**: `snaps(x: f32, x0: f32, x1: f32, target: f64, alt: bool) -> bool`。 値は返さず、呼ぶ側が literal の基準の値を使う
- **`percent_slider`**: `egui::Slider` は 3 つの経路を同じ関数で入れるので、部品を置いた後に `Response::interact_pointer_pos()` がある描画だけ `snaps` で判定し、真なら `*percent = 50` にして、`accesskit_node_builder` で読み上げの値も 50 にする。 そのあとで見た目を描くので、同じ描画の中でそろう。 キーと読み上げの指定だけの描画では `interact_pointer_pos()` が `None` なので効かない。 選んだ理由は `docs/thoughts/2026-12-28-percent-slider-snap-path.md`
- **丸めの誤差**: 差は `f64` で測り、`4.0 + 1e-3` px 以下を範囲とする。 `f32` の座標の刻みは 4096 px 未満で約 0.00024 px、ポインターの刻みは物理画素 (0.2 px 以上) なので、1e-3 は誤差だけを吸収する。 端も同じ誤差を許し、端から 1e-3 px 以内は端とする
- **境の近くを押すテスト**: `app_tests/autosave.rs` 822 行と 2696 行の +2.0 dB は押すだけで値を決めない位置 (822 行はそのあと -6.0 dB へ動かし、2696 行は操作が効かないことを確かめる) なので、変えない。 ほかに吸い付く範囲へ入るテストは、下の一覧と、全テストの実行で見つける
- **押している間の Alt**: `handle_input` の出来事のループの後、`reapply_timing_snap` と並べて、ドラッグ中のスライダーに最後に当てた Alt が今の Alt と違えば、最後のポインターの位置の `Move` をもう 1 回届ける。 `percent_slider` は押している間は毎描画で値を決め直すので、特別な処理は要らない
- **離した時点の Alt**: 離した出来事 (`Event::PointerButton`) が持つ修飾キーを使う。 動いた出来事は修飾キーを持たないので、描画の修飾キーを使う
- **直すテストの一覧と具体値**: 各タスクに書く

---

### Task 1: 判定の関数と、音量・パン・揺れ・ふらつきの吸い付き

**Files:**
- Modify: `crates/vox-app/src/slider.rs`、`inspector.rs`、`scale_slider.rs`、`app/input.rs`
- Test: 上の 3 つの単体テスト、`crates/vox-app/src/app_tests/inspector.rs`、`app_tests/scale_slider.rs`、`app_tests/guide_manual_step.rs`

**Interfaces:**
- Produces (`slider.rs`): `pub(crate) fn snaps(x: f32, x0: f32, x1: f32, target: f64, alt: bool) -> bool`。 `x0`・`x1` はつまみの中心が動く範囲の両端、`target` は吸い付く位置の x。 `x1 <= x0` なら偽
- Produces (`inspector.rs`): `SliderKind::command(self, track, x, x0, x1, alt: bool) -> Command`、`InspectorState::move_to(pos, alt, session)`、`release(pos, alt, session)`、`reapply_snap(alt, session)`
- Produces (`scale_slider.rs`): `pub(crate) fn snapped_percent_at(x: f32, x0: f32, x1: f32, pixels_per_point: f32, alt: bool) -> u32`。 `percent_at` は変えず、Alt を押している間の割り当てとして使う

- [ ] **Step 1: `snaps` の失敗するテストを `slider.rs` に書く**

```rust
#[test]
fn snaps_within_4_px_of_the_target_on_both_sides() {
    for (x, expected) in [(145.9, false), (146.0, true), (150.0, true), (154.0, true), (154.1, false)] {
        assert_eq!(snaps(x, 100.0, 200.0, 150.0, false), expected, "x = {x}");
        assert!(!snaps(x, 100.0, 200.0, 150.0, true), "Alt、x = {x}");
    }
}

#[test]
fn snaps_absorbs_only_the_rounding_of_f32_positions() {
    // 4004.1 は f32 で 4004.10009765… になり、4000.1 からの差が 4 px をわずかに超える
    assert!(snaps(4004.1, 3900.0, 4100.0, 4000.1, false));
    assert!(!snaps(4004.11, 3900.0, 4100.0, 4000.1, false));
}

#[test]
fn the_ends_win_over_the_snap() {
    // 吸い付く位置 (130) と右端 (133) の間が 3 px
    for (x, expected) in [(132.9, true), (133.0, false), (134.0, false)] {
        assert_eq!(snaps(x, 100.0, 133.0, 130.0, false), expected, "x = {x}");
    }
    for (x, expected) in [(99.0, false), (100.0, false), (100.1, true)] {
        assert_eq!(snaps(x, 100.0, 133.0, 103.0, false), expected, "x = {x}");
    }
    assert!(!snaps(100.0, 100.0, 100.0, 100.0, false), "範囲が空");
}
```

- [ ] **Step 2: 実行して失敗を確かめる** — `cargo test -p vox-app snaps` と `the_ends_win`。 `snaps` がない (スタブを置いた後は、期待値の不一致で落ちる)
- [ ] **Step 3: `snaps` を実装する** — 距離 `SNAP_DISTANCE_PX: f64 = 4.0` と誤差 `ROUNDING_PX: f64 = 1e-3` の定数を置く。 拍の線への吸い付き (`beat_snap.rs`、8 px) とは別の量だとコメントに書く
- [ ] **Step 4: 音量・パン・揺れの割り当ての失敗する単体テストを書く**

`inspector.rs` (`SliderKind::command` の結果の値):

| 種類 | x0, x1 | x | Alt なし | Alt あり |
| --- | --- | --- | --- | --- |
| 音量 (2 px が 1 dB、0 dB は 220) | 100, 232 | 215.5 | -2.25 | -2.25 |
| | | 216 | 0.0 ちょうど | -2.0 |
| | | 224 | 0.0 ちょうど | 2.0 |
| | | 224.5 | 2.25 | 2.25 |
| 音量 (狭い。 0 dB は 130) | 100, 133 | 132.5 | 0.0 ちょうど | 5.0 |
| | | 133、140 | 6.0 | 6.0 |
| パン (中央は 150) | 100, 200 | 145.5 | -0.09 | -0.09 |
| | | 146 | 0.0 ちょうど | -0.08 |
| | | 154 | 0.0 ちょうど | 0.08 |
| | | 154.5 | 0.09 | 0.09 |

「ちょうど」は `assert_eq!(value, 0.0)`、ほかは 1e-9 以内。

`scale_slider.rs` (`snapped_percent_at`、x0 = 0):

| x1 | 拡大率 | 100% になる物理画素の番号の範囲 (Alt なし) | すぐ外の画素の値 |
| --- | --- | --- | --- |
| 200 | 1.0 | 96〜104 | 95 → 95、105 → 105 |
| 201 | 1.0 | 97〜105 | 96 → 95、106 → 105 |
| 201 | 1.25 | 121〜131 | 120 → 95、132 → 105 |
| 201 | 1.5 | 145〜157 | 144 → 95、158 → 105 |

範囲は、`percent_at_reaches_100_on_exactly_one_physical_pixel` と同じく格子の全画素を調べて、一覧の全体を literal の端と比べる。 Alt ありでは、x1 = 200、拡大率 1.0 の 96 → 96、99 → 99、100 → 100、104 → 104。

- [ ] **Step 5: 実行して失敗を確かめ、`SliderKind::command` と `snapped_percent_at` を実装する** — 音量の `target` は x0 + (x1 - x0) × `ratio_of_volume(0.0)`、パンは `ratio_of_pan(0.0)`、揺れは今の `snapped_center`。 `percent_at_` のテストは期待値を変えず、「吸着の帯を持たない」というコメントを「Alt を押している間の割り当て」に直す
- [ ] **Step 6: 画面のテストを書く (失敗を確かめる)** — `app_tests/inspector.rs` と `app_tests/scale_slider.rs`。 位置は `volume_slider_range` などの x0・x1 から literal の比で求め、期待値は literal にする

| 名前 | 確かめること |
| --- | --- |
| `s1_a_click_near_the_base_value_gives_exactly_it` | 音量 (初めは -12.0 dB) を 0 dB の位置から ±3.9 px でクリックすると `0.0` ちょうど、±4.5 px では `0.0` でなく、向きの符号が合う。 パン (初めは 0.5) も同じ。 揺れとふらつき (初めは 150%) は中央の画素から ±4 px で `100%`、±5 px で `100%` でない |
| `s1_a_drag_snaps_inside_and_follows_the_pointer_outside` | 音量を -30 dB で押し、0 dB の +3 px (0.0)、-10 px (0.0 でない)、-3 px (0.0) と動かして離す。 「元に戻す」は 1 回分増え、1 回で -12.0 に戻る。 揺れも同じ形で確かめる |
| `s2_the_scale_snap_is_centered_on_the_100_percent_pixel_at_every_scale` | `r6_only_the_center_physical_pixel_is_100_at_every_scale` を置き換える。 倍率 1.0・1.25・1.5 で、中央の画素から ±4・±5・±6 物理画素 (どれも 4 px) が `100%`、±5・±6・±7 物理画素が `100%` でない。 Alt を押せば、±1 画素が `100%` でなく、中央の画素が `100%` |
| `s3_a_narrow_pane_still_reaches_the_maximum_volume` | 右ペインを最小の幅にして、右端の x1 とその 1 px 外のクリックで 6.0。 最小の幅でも 0 dB と右端の間が 4 px 以上なら、狭い場合は Step 4 の単体テストが確かめるので、その旨をコメントに書く |
| `s4_alt_turns_the_snap_off_for_clicks_and_drags` | 音量・パン・揺れ・ふらつきの +3 px を、Alt を押したままクリック、ドラッグすると、基準の値にならない |
| `s5_alt_during_a_drag_changes_the_value_without_moving_the_pointer` | 音量と揺れ。 +3 px まで動かす (基準の値) → Alt を押すだけで基準の値でなくなる → Alt を離すだけで基準の値 → ボタンを離す → Alt を押しても変わらない。 履歴は 1 回分 |
| `s5_a_rail_click_uses_alt_at_the_release` | 音量・パン・揺れ・ふらつき。 (a) Alt なしで押し、Alt を押して離すと、基準の値でない。 (b) Alt を押して押し、Alt を離してから離すと、基準の値。 押している間に Alt だけを変えても、値も履歴も変わらない |
| `s5_alt_pressed_in_the_same_frame_after_the_release_is_ignored` | 離した出来事 (修飾キーなし) と、Alt を押した状態を 1 回の描画に入れると、基準の値 |
| `s5_losing_the_focus_with_alt_commits_the_value_at_that_time` | Alt を押した +3 px のドラッグ中にフォーカスを失うと、基準の値でない値で確定し、その後 Alt を離しても変わらない |
| `s6_the_volume_field_accepts_values_next_to_the_base` | 音量の欄に `0.1` と `-0.1` を入れると、そのまま 0.1 と -0.1 |
| `s7_a_click_that_keeps_the_base_value_pushes_no_history` | 音量 0.0 dB で +3 px をクリックしても、履歴が増えない |

`app_tests/guide_manual_step.rs` に、ガイドの揺れのスライダーが ±4 px で 100% になり、Alt で外れることを足す。 Alt の押し方は `app_tests/beat_snap.rs` の `i8_alt_…` にならう。

- [ ] **Step 7: 入力処理をつなぐ** — `InputEvent::Release` に、離した出来事の `Modifiers` を足す (`send_to_note_select` へ渡す修飾キーは変えない)。 `SliderTool` の `Env` と `NoteScaleEnv` に Alt を足し、`on_drag` と `on_click` で使う。 両方のツールは、最後に当てたポインターの位置と Alt を覚え、`handle_input` のループの後で、`ToolState::Dragging` で Alt が違うときだけ `Move` を届け直す
- [ ] **Step 8: 前提が変わる既存のテストを直す** — `app_tests/scale_slider.rs` の `va5_slider_stops_at_0_and_200_and_moves_by_one_percent` (99% と 101% は Alt を押して確かめる)、`va5_an_odd_wide_rail_can_still_select_100_at_a_whole_pixel` (98% と 102% は Alt を押して確かめる)。 `cargo test -p vox-app` で落ちたほかのテストは、押す位置が吸い付く範囲に入ったためかを 1 つずつ確かめ、意図を保つ位置へ離すか Alt を押す。 期待値だけを実測に合わせない
- [ ] **Step 9: 検査とコミット** — `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` がすべて通る。 `feat: 音量・パン・揺れ・ふらつきのスライダーを基準の値に吸い付かせる (f207)`

### Task 2: 補正率とタイミングの強さの吸い付き

**Files:**
- Modify: `crates/vox-app/src/slider.rs` (`percent_slider`)
- Test: `slider.rs`、`crates/vox-app/src/app_tests/auto_correction.rs`、`app_tests/timing_correction.rs`

**Interfaces:**
- Consumes: Task 1 の `snaps(x, x0, x1, target, alt)`
- Produces: `percent_slider` の引数と戻り値は変えない

- [ ] **Step 1: 失敗するテストを `slider.rs` に書く** — 幅 200 px (つまみの範囲は部品の左端から 8〜192 px、50% は 100 px)、表示倍率 4.0

| 名前 | 確かめること |
| --- | --- |
| `s1_the_percent_slider_snaps_to_50_within_4_px` | クリックで、95.75 → 48、96 → 50、104 → 50、104.25 → 52。 ドラッグ (20 px で押して動かす) でも同じ |
| `s4_alt_turns_the_percent_snap_off` | Alt を押したクリックとドラッグで、96 → 48、104 → 52、100 → 50 |
| `s5_alt_while_holding_the_percent_slider_changes_the_value_at_once` | 104 px を押す (50) → Alt を押すだけで 52 → 離すだけで 50 → ボタンを離す → Alt を押しても 50。 Alt を押したまま離すと 52 で残る |
| `s5_alt_pressed_in_the_release_frame_after_the_release_is_ignored` | 離した出来事 (修飾キーなし) と Alt を押した状態が 1 回の描画に入ると 50 |
| `s6_keys_and_the_screen_reader_reach_the_values_next_to_50` | フォーカスして、50 → 右キー → 51、50 → 左キー → 49、48 → 右キー → 49 → 右キー → 50 → 右キー → 51。 読み上げの指定 (`set_value_accesskit`) の 49、51 がそのまま入る |
| `s7_the_value_the_knob_and_the_screen_reader_agree_in_every_frame` | 104 px を押した最初の描画、押している間、離した描画、その後の描画のそれぞれで、値 50、読み上げの値 `Some(50.0)`、つまみが割合 0.5 の見た目 (`assert_slider_look`) |

- [ ] **Step 2: 実行して失敗を確かめる** — `cargo test -p vox-app slider::tests`
- [ ] **Step 3: `percent_slider` に吸い付きを足す** — 上の「答え」のとおり。 使う Alt は、この描画に左ボタンを離した出来事があれば、その最後のものの修飾キー、なければ描画の修飾キー。 キーと読み上げの指定に効かせない理由と、離した描画でも当てる理由をコメントに書く
- [ ] **Step 4: 既存のテストを直す** — `r6_the_percent_slider_maps_the_knob_range_to_0_to_100` は Alt を押してクリックする (期待値は変えない)。 `r6_the_arrow_keys_move_the_percent_slider_by_one` は 50 から始まる組を残す
- [ ] **Step 5: 画面のテストを足す** — 「詳細」の補正率とタイミングの強さのそれぞれで、つまみの範囲の中央から +3 px のクリックで 50 と `50%`、Alt を押したクリックで 50 でない。 どちらも履歴が増えない
- [ ] **Step 6: 検査とコミット** — Task 1 の Step 9 と同じ 3 つが通る。 `feat: 補正率とタイミングの強さのスライダーを 50% に吸い付かせる (f207)`

### Task 3: 補正率の既定値と、ショートカット一覧の行

**Files:**
- Modify: `crates/vox-app/src/auto_correction.rs` (`default_percent` を `50`)、`shortcut_window.rs` (マウスの操作の表)
- Test: `auto_correction.rs`、`app_tests/` の `auto_correction.rs`、`timing_correction.rs`、`timing_nudge.rs`、`remaining_text.rs`、`inspector.rs`、`overwrite_manual.rs`、`shortcut_window.rs`、`fonts_layout.rs`

**Interfaces:**
- Consumes: なし。 Produces: `default_percent() -> u8` は 50

- [ ] **Step 1: 失敗するテストを書く**
  - `s8_the_untouched_rate_corrects_the_selected_notes_at_50_percent` (`app_tests/auto_correction.rs`): 起動後に補正率を動かさず、解析値 6040 (目標 6000) の音符で `選択を補正` を押すと、補正の値が 6020
  - `s8_the_untouched_rate_overwrites_the_selected_notes_at_50_percent` (`app_tests/overwrite_manual.rs`): `手で直した音符も補正する…` の `選んだ音符` でも、補正率を動かさなければ 50% でかかる。 値はその場面の literal にする
  - `s8_the_guide_strength_still_starts_at_normal_80_percent` (`app_tests/auto_correction.rs`): `補正の強さ` は `ふつう` で始まり、`補正する` で 6040 → 6008
  - `app_tests/shortcut_window.rs` と `fonts_layout.rs` の一覧の、`音符` の最後の行の後、`ウィンドウ` の前に `("スライダー", "Alt を押しながらドラッグ", "吸い付かせずに動かす")` を足す
- [ ] **Step 2: 実行して失敗を確かめ、実装する**
- [ ] **Step 3: 80% で始まる前提のテストを直す**

| 場所 | 直し方 |
| --- | --- |
| `auto_correction.rs` 411 行 | 50 |
| `app_tests/auto_correction.rs` の `gc9_section_layout_and_slider_range` | 起動時の値を 50 に。 `50%` の文字はタイミングの強さの行にもあるので、補正率の行のものを確かめる (初めに `set_percent(80.0)` とするか、行の y で選ぶ)。 起動時の 50 は別に確かめる |
| 同 1277、1284、1320 行 (GC11) | 50 |
| 同 1654 行 (f189 の 2 つの行) | 2 つの行の値の文字を区別できるようにする |
| 同 `gc11_percent_survives_new_and_open_and_is_independent` | 起動時と起動し直した後を 50 に。 途中の値は 50 のままだと既定値と区別できないので 30 に変え、`assert_correction_values_not_persisted` がその値も見つけられるかを確かめて、必要なら語を足す |
| `app_tests/timing_correction.rs` 204、776 行 | 50 |
| 同 622 行の `selected_one` と、`cluster_scene` を使う Z4 のテスト | 80% の結果を確かめているものは、`set_percent(80.0)` を明示して期待値を保つ。 説明のコメントを直す |
| `app_tests/timing_nudge.rs` 269〜346 行 | 50。 矢印キーが補正率を動かさない確認として意味が残ることを確かめる |
| `app_tests/remaining_text.rs` 235、290 行 | `50%` |
| `app_tests/inspector.rs` の `r5_the_six_sliders_in_the_detail_share_one_look` | 比を 0.5、コメントを 50% に |

  ほかに落ちたものは、起動時の値が前提かを確かめ、結果を確かめるテストは `set_percent(80.0)` を明示し、起動時の値を確かめるテストは 50 にする。 ガイドの 80% の期待値は変えない
- [ ] **Step 4: 検査とコミット** — Task 1 の Step 9 と同じ 3 つが通る。 `feat: 補正率の既定値を 50% にし、ショートカット一覧にスライダーの行を足す (f207)`

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/design-system.md`

- [ ] **Step 1: f207 の `### 文書` の表の 10 行をすべて直す** — 決まりは design doc の `### 吸い付き` の文に合わせ、値と範囲をすべてのスライダーに共通の 1 か所 (`docs/spec.md` 94 行の付近) に書き、ほかの箇所は吸い付く値だけを書く。 `docs/tech-spec.md` には、`snaps` の 1 か所の判定、離した出来事の Alt、ドラッグ中の当て直し、`percent_slider` の置いた後の置き換えと読み上げの値を書く。 `docs/spec.md` 547・548 行と `docs/glossary.md` 279 行は直さない
- [ ] **Step 2: 残りがないことを確かめる** — `docs/spec.md`、`tech-spec.md`、`glossary.md`、`design-system.md` を `80`、`吸着`、`補正率`、`スライダー` で検索し、ガイドの 80% 以外に古い記述がない
- [ ] **Step 3: コミット** — `docs: スライダーの吸い付きと補正率の既定値を文書に反映する (f207)`

## 検証項目との対応

| 検証項目 | タスク |
| --- | --- |
| S1、S4、S5、S6、S7 | Task 1 (音量、パン、揺れ、ふらつき、ガイドの揺れ)、Task 2 (補正率、タイミングの強さ) |
| S2、S3 | Task 1 |
| S8 | Task 3 |
| S9 | Task 3 (ショートカット一覧)、Task 4 (文書) |
