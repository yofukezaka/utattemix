# 補正率とタイミングの強さを届いた順に効かせる Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 1 回の描画に入力がたまっても、スライダーの操作と「元に戻す」「やり直す」が、届いた順のとおりの結果になるようにする。

**Architecture:** 補正率とタイミングの強さ (以下「2 本」) の透明な `egui::Slider` をやめ、`handle_input` の出来事のループが押し・動き・離しから値を決める。 部品 (`percent_slider`) は、描くことと読み上げの操作だけを受け持つ。 「元に戻す」「やり直す」の押下も、← / → と同じように届いた順のまま同じループに渡す。

**Tech Stack:** Rust、egui/eframe 0.38.0 (emath 0.38.0 を含む)、egui_kittest

**Spec:** [f215](../specs/2026-12-29-f215-percent-slider-event-order.md)、[design doc](../specs/2026-12-29-slider-followups-design.md) の `### スライダーの操作の順` (`O1`〜`O20`)・`### 値と吸い付き`・`### 押しを受ける範囲と、終わる時`・`### 読み上げと Tab`、[Issue #475](https://github.com/yofukezaka/utattemix/issues/475)

## Global Constraints

- `O1`〜`O20` の表と、上の 4 つの節が、動きの正本である。 この計画と違う所があれば、spec を優先して報告する
- 2 本の値は、ポインターの位置の左右 1 物理画素の範囲で切りのよい値を選び (`emath::smart_aim::best_in_range_f64`)、1% に丸めて決める。 線形の計算に変えない。 50% への吸い付き (`snaps`。 左右ちょうど 4 px を含む。 両端では吸い付かない) は変えない。 Alt は吸い付きだけを外す
- 2 本は、左のボタンだけで値が変わる。 押した時点で値が変わる。 「元に戻す」の対象にせず、履歴もトランザクションも増やさない
- 音量、パン、揺れ、ふらつきの値の決まり方、吸い付き、枠、履歴の回数は変えない。 `InspectorState::press` の戻り値と、吹き出しの対象の比較も変えない (f219 の範囲)
- 「元に戻す」「やり直す」のほかのショートカットの選ばれ方と順は変えない。 ツールバーとメニューの「元に戻す」「やり直す」は、今と同じく、その描画の入力を処理し終えた後に行う
- スライダーの大きさ、位置、色、文言、Tab の順、依存ライブラリは変えない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 例外は P10 の比べる相手に使う本物の `egui::Slider` だけである。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 2 本の操作の状態: `VoxApp` の `percent_press: Option<PercentPress>` (新しい `app/percent_press.rs`)。 `ToolMachine` は使わない。 `ToolMachine` は、押した時点でなく動きか離しで値を決める形で、待機中でない間の押しを無視するためである。 押していなければ `None`。 音量・パンの状態 (`InspectorState`) とは別に持ち、同時に両方が押されることはない
- 「元に戻す」「やり直す」の渡し方: `take_input_events` が、ショートカットの処理より前に `ShortcutTable::history_presses` で押下の位置を求め、その押下を egui の入力から抜き取って、届いた順のまま `InputEvent::History` にする。 この描画では `handle_shortcuts` は操作を選ばない (残った ← / → を捨てる処理だけは今と同じに行う)
- 「元に戻す」の後の求め直し: 選択は、`run_edit_action` が呼ぶ `clear_stale_selection` が改める。 ループの前に 1 回だけ求めている `project_len` を `let mut` にし、`InputEvent::History` の後で求め直す。 位置 (`Layout`) は前の描画のものを使う (画面に見えていた位置で押したため)。 `Layout` の指すトラックがもうなければ、何もしない
- 確認の画面が出る描画: 層の判定だけでは足りない。 `modal_open()` は描画の前に真になるが、画面の層は描いた後にしかできないためである。 2 本の押しは、`modal_open()` が真か `flow.closing` が真なら受けない (値も枠も変えず、スライダーの外の押しと同じに扱う)。 音量などの判定は変えない
- 切りのよい値の計算: `slider.rs` に `percent_at` を置き、`eframe::egui::emath::smart_aim::best_in_range_f64` を呼ぶ。 変える前の値とは、テストの中に置いた本物の `egui::Slider` (変える前と同じ `handle_shape`・`step_by(1.0)`) を同じ位置で押した値と比べる
- 読み上げの操作: 部品は `Sense::drag()` で置く (今と同じ。 クリックを受けないので、Space、Enter、読み上げの「押す」では何も起こらない)。 値の指定と増減は、部品を置くときに `ui.input` の `num_accesskit_action_requests` と `accesskit_action_requests` から受け取り、描く前に値へ当てる。 同じ描画に増減と値の指定があれば、増減の後に値の指定を当てる (egui と同じ)
- ポインターがウィンドウの外へ出た出来事 (`Event::PointerGone`): 使わない。 値はそのままで、操作も終えない。 戻ってきた動きで続ける (音量・パンと同じ)
- 直すテストと具体値は、各タスクのとおり

## Review Focus

1. 押している間に部品がなくなり、離しも届かない (右ペインを隠した後に最小化など): 次に「詳細」を出したとき、押していないのに値が動かない (Task 1)
2. 左で押したまま右ボタンを押し、枠が外れた後に Esc を押す: 枠がなくても、値の動きは止まる (Task 1)
3. 「元に戻す」でトラックが消えた後、同じ描画で、そのトラックの音量のスライダーを押す・← / → を押す: 何も起こらず、落ちない (Task 2)
4. 入力欄に入力中のまま Ctrl+Z、スライダーの押し、Ctrl+Z が 1 回の描画に届く: 曲に効くのは後の 1 回だけ (Task 2)
5. Ctrl+Z、↑ (選んだ音符がある) が 1 回の描画に届く: 今と同じく「元に戻す」だけを行い、↑ で音符は動かない (Task 2)

---

### Task 1: 2 本の押し・動き・離しを入力処理で受ける

O2・O13〜O19 と、P2・P6〜P9 は Task 2 で扱う。 それ以外の O と P は、このタスクで満たす。 P3 と P5 は、Task 1 と 2 のそれぞれの O で満たす。

**Files:**
- Create: `crates/vox-app/src/app/percent_press.rs` (2 本を押している状態と、値の当て方、終わらせ方。 `impl VoxApp`)
- Create: `crates/vox-app/src/app_tests/percent_press.rs` (O1、O3〜O11、O20 と P13〜P22 の画面のテスト)
- Modify: `crates/vox-app/src/slider.rs`、`app/input.rs`、`app/slider_focus.rs`、`app.rs`、`auto_correction_section.rs` (要れば)
- Modify: `docs/spec.md` 97〜109 行、`docs/tech-spec.md` 730〜735・883・885・891〜894 行、`docs/glossary.md` 159 行 (f215 の `### 文書` のうち、2 本の仕組みと読み上げの分)
- Test: 上の 2 つと、`slider.rs` の単体テスト、`app_tests/` の `slider_keys.rs`・`slider_focus.rs`・`auto_correction.rs`・`timing_correction.rs`・`timing_nudge.rs`

**Interfaces:**
- Produces (Task 2 が使う): `handle_input` のループと `take_input_events` の形。 ループの中で、離しの後の状態がすべて確定していること

- [ ] **Step 1: 変える前の動きを確かめる**

`app_tests/percent_press.rs` に、`Which::Rate` と `Which::Timing` のそれぞれで、次のテストを書く。 出来事は `frame_with` で 1 回の描画に入れる。 期待値の求め方: 部品の左端の内側 1 px は 0、右端の内側 1 px は 100。 部品の中央より右の値は、`knob_range` の式を使わず、位置と値の組を literal で書く (部品の幅を前提の `assert_eq!` で固定する)。

| テスト名 | 並び | 期待する結果 |
| --- | --- | --- |
| `o1_an_arrow_after_a_click_steps_from_the_clicked_value` | 値 50、左端の内側を押す、離す、→ | 1 |
| `o3_a_press_inside_the_edge_then_a_move_outside_starts_a_drag` | 上端の 1 px 内側を押し、2 px 外へ動かす。 次の描画で右端へ動かす | 押した描画で枠が付く。 次の描画で 100 |
| `o4_a_press_outside_the_edge_then_a_move_inside_does_nothing` | 上端の 2 px 外を押し、中へ動かす | 値は 50 のまま、枠なし |
| `o5_the_drag_after_a_focus_loss_and_a_new_press_continues` | 左端で押したまま、1 回の描画に `WindowFocused(false)`、`WindowFocused(true)`、左端の押し。 次の描画で右端へ動かす | 100 |
| `o6_…`〜`o10_…` | O6〜O10 の並び | O6〜O10 の結果 |
| `o20_an_arrow_after_the_release_applies_when_the_guide_opens` | 右端で押している間に、1 回の描画に、離す、←、「ガイド」への切り替え (`click_accesskit`) | 「詳細」へ戻すと 99 |

それぞれを、出来事ごとに別の描画に分けて届けた場合も同じ結果になることを、同じテストの中の繰り返し (`one_frame` の真偽) で確かめる (P3)。

Run: `cargo test -p vox-app o5_ -- --nocapture` と、残りのテスト
Expected: 変える前のコードで、`o1`・`o3`・`o4`・`o6`〜`o9`・`o20` が 1 描画の場合に失敗する。 `o5` は #475 の手順 5 で、**失敗するかどうかが未確認である**。 変える前のコードでの結果 (失敗したか、そのときの値) を、報告に必ず書く。

- [ ] **Step 2: 値の計算のテストを書く (P10、P11)**

`slider.rs` の単体テスト:

- `percent_at_matches_the_egui_slider_over_the_whole_rail`: 本物の `egui::Slider` (`Slider::new(&mut value, 0..=100).step_by(1.0).show_value(false)`、高さ 24 px、`handle_shape` は変える前と同じ `HandleShape::Rect { aspect_ratio: 8.0 / 9.6 }`) を置いた画面で、押したまま部品の左端の 2 px 外から右端の 2 px 外まで 1 物理画素ずつ動かし、各位置で `percent_at(x, x0, x1, aim_radius, true)` (Alt) と同じ値になる。 倍率 1.0・1.5・2.0、幅 32 と 200 の組み合わせのすべてで見る。 比べた位置の数が 0 でないことも確かめる
- `percent_at_maps_the_knob_range_to_0_to_100`: 幅 200 px (x0 = 8、x1 = 192)、`aim_radius` 0.25、Alt。 `(1.0, 0)`、`(8.0, 0)`、`(26.4, 10)`、`(54.0, 25)`、`(100.0, 50)`、`(146.0, 75)`、`(173.6, 90)`、`(192.0, 100)`、`(199.0, 100)`
- `percent_at_snaps_to_50_within_4_px`: 同じ幅で、Alt なしは `(95.75, 48)`、`(96.0, 50)`、`(104.0, 50)`、`(104.25, 52)`。 Alt ありは `(96.0, 48)`、`(104.0, 52)`、`(100.0, 50)`

- [ ] **Step 3: `percent_at` を実装する**

`slider.rs`:

```rust
/// ポインターの x に当たる 0〜100 の整数。 (説明は、切りのよい値の選び方と吸い付きの順を書く)
pub(crate) fn percent_at(x: f32, x0: f32, x1: f32, aim_radius: f32, alt: bool) -> u8
```

先に `snaps(x, x0, x1, 中央, alt)` を見て、真なら 50。 そうでなければ、`x - aim_radius` と `x + aim_radius` の割合 (`emath::remap_clamp` で 0.0〜1.0 にしてから `f64` で 100 倍) を `best_in_range_f64` に渡し、0〜100 に収めて丸める。

- [ ] **Step 4: 部品を描き直す**

`percent_slider` の引数と戻り値 (`Response`) は変えない。 中身を、`ui.allocate_exact_size(vec2(width, SLIDER_HEIGHT), Sense::drag())`、読み上げの操作の受け取り、`paint_slider`、`WidgetInfo::slider(ui.is_enabled(), …)`、`accesskit_node_builder` での宣言、`show_focus` にする。 宣言は egui の `declare_accesskit_slider` と同じ (最小 0、最大 100、刻み 1、値の指定。 100 未満なら増やす、0 より大きければ減らす)。 値の指定は 0〜100 に収めて丸め、数でない値 (NaN) は無視する。 `snap_to_half`、縁の外を受け止める部品、`EGUI_HANDLE_RADIUS`、使わなくなる `use` を消す (`percent_at` のテストだけが使うものはテストのモジュールへ移す)。

単体テスト (P17):
- `the_percent_slider_tells_the_screen_reader_its_range_and_actions`: 値 0・50・100 で、名前 `Rate`、役割 `Slider`、値、最小 0.0、最大 100.0、刻み 1.0、`SetValue`・`Increment`・`Decrement` を受けるか (0 では減らすがなく、100 では増やすがない)。 `ui.disable()` で無効と伝える
- `the_screen_reader_sets_the_value_without_a_frame`: 枠なしで、値の指定 49・51・49.6・-5・120 が 49・51・50・0・100 になり、増やすと減らすで 1 ずつ動き、フォーカスは `None` のまま
- `s7` の置き換え: 値の指定の描画で、値、つまみの位置、読み上げの値がそろう
- `space_enter_and_the_screen_reader_click_leave_the_value`: フォーカスを置いて Space・Enter・`Action::Click` を送っても、値もフォーカスも変わらない

`s1`・`s4`・`s5`・`s6`・`r6_*` は、部品にポインターを当てる書き方なので消し、上のテストと Step 5 の画面のテストへ移す。 消したテストのそれぞれについて、確かめていたことの移し先を報告に表で書く。

- [ ] **Step 5: 押している状態を実装する**

`app/percent_press.rs`:

```rust
/// 補正率かタイミングの強さを、左のボタンで押している間の状態。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PercentPress {
    /// 押したスライダー (`CorrectionPercent` か `TimingPercent`)。
    target: KeyedSlider,
    /// 押した時点の、値が最小・最大になる x (隠れた部分で切る前)。
    x0: f32,
    x1: f32,
    /// 最後に値を当てた x と Alt。
    x: f32,
    alt: bool,
}

impl VoxApp {
    /// `slider` が 2 本のどちらかなら、押しを始めて、押した位置の値にする。 ほかのスライダーなら何もしない。
    pub(super) fn begin_percent_press(&mut self, ctx: &egui::Context, slider: ShownSlider, pos: Pos2, alt: bool);
    /// 押していれば、`pos` の値にする。
    pub(super) fn move_percent_press(&mut self, ctx: &egui::Context, pos: Pos2, alt: bool);
    /// 押していれば、離した位置の値にして終える。
    pub(super) fn release_percent_press(&mut self, ctx: &egui::Context, pos: Pos2, alt: bool);
    /// 押していれば、今の値のまま終える。
    pub(super) fn end_percent_press(&mut self);
    /// 押している間に Alt が変わっていれば、最後の位置で値を決め直す。
    pub(super) fn reapply_percent_snap(&mut self, ctx: &egui::Context);
    /// 描画の後に、押しているスライダーをこの描画で置かなかったか、無効なら終える。
    pub(super) fn review_percent_press(&mut self);
}
```

- `ShownSlider` に `x0`・`x1` を足す (`SliderLayout` から写す。 `clipped` は x0・x1 を変えない)
- `focus_slider_by_press` は、フォーカスを渡したスライダーを `Option<ShownSlider>` で返す。 2 本は、`modal_open()` か `flow.closing` なら渡さず、外の押しと同じに扱う。 値が変わる押しと枠が付く押しを、この 1 つの条件にする
- `InputEvent::Press` の先頭 (ほかの層の判定より前) で `end_percent_press`、続けて `focus_slider_by_press` の戻り値で `begin_percent_press`。 Alt は、押しの出来事の修飾キーを使う。 右と中の押しでは終えない
- `Move` は描画の修飾キー、`Release` は出来事の修飾キーの Alt を使う (音量・パンと同じ)
- Esc: 修飾キーによらず、枠があってもなくても終える (egui のドラッグと同じ)。 新しい `InputEvent::Escape` を届いた順に出し、枠を外す `SliderEscape` の条件は変えない
- `cancel_tools` で終える (フォーカスの喪失、差し替え、`書き出す…`、保存に続く確認)。 値は戻さない
- 離しが届かなかったとき: `handle_input` の始めに、`return_button_guard.forget_missing_releases` と同じ条件 (左ボタンが押されておらず、この描画に左ボタンの出来事がない) で終える。 条件は 2 か所に書き写さず 1 つにする
- `draw` の `review_slider_focus` の後で `review_percent_press` を呼ぶ
- 消すもの: `step_slider` と `on_slider_arrow` の `after_release`、`apply_deferred_slider_arrows`、`deferred_slider_arrows`、`stop_strength_drag`、`handle_input` の `release_seen`

- [ ] **Step 6: 残りの検証項目のテストを書いて通す**

`app_tests/percent_press.rs` に、2 本のそれぞれで次を書く。

- P11・P12: 中央の右 3 px を押すと 50。 押したまま Alt を押すと、動かさなくても 50 より大きい値 (literal) になり、Alt を離すと 50。 離した後の Alt と、離しと同じ描画の後の `ModifiersChanged(ALT)` では 50 のまま。 Alt を押したまま離すと、吸い付かない値のまま
- P13: 縦に 100 px 動かしても値は同じ。 右端の 60 px 外で 100、左端の 60 px 外で 0。 ウィンドウを低くして部品の下半分を隠した場面で、見えている部分の同じ x を押すと、隠れていないときと同じ値
- P14: ドラッグ中の Esc の後に動かしても値は変わらず、枠がない。 音量のドラッグは Esc の後も続く。 左で押したまま右を押して (枠が外れる) Esc を押した後も、値は変わらない (Review Focus 2)
- P15: 「ファイル」メニューがスライダーに重なる場面が作れなければ、別ウィンドウ (使い方) を重ねて、その上を押す。 確認の画面が出ている間と、出る描画 (`push_close` と同じ描画の押し) で、値も枠も変わらず、「キャンセル」の後に動かしても変わらない。 パネルの境界と重なる位置 (「詳細」の左端) の押しで変わらない。 `細かさ` の一覧を開いたまま、一覧に隠れていない側のスライダーを押すと値が変わる
- P16: 左端で押したまま離しを届けず、ステータス表示を押して動かしても 0 のまま。 描画しない間に離した場合は、`forget_missing_releases` の今のテストと同じ作り方で確かめる
- P18: 2 本の押し・ドラッグ・← / → の後で履歴の数が同じ。 Tab で移る順 (`補正率`、`細かさ`、`タイミングの強さ`、`選択を補正`) が変わらない
- P19: `細かさ` の部品の上端の 3 px 外と、下端の 1.5 px 外を押して離すと一覧が開き、2 本の値は 50 のまま。 上端の 5 px 外では開かない
- P20: `slider_focus.rs` の `k4_a_press_just_outside_…`・`k4_a_press_just_inside_…` が、そのまま通る (期待値を変えない)。 枠があるスライダーの 2 px 外を押すと枠が外れることを足す
- P21: 右・中のボタンで押して動かしても 50 のまま、枠なし。 左端で押したまま右を押して離し、右端へ動かすと 100
- P22: 左端で押している間に、次のそれぞれを起こし、元の画面へ戻して右端へ動かしても 0 のまま。 「ガイド」への切り替え、右ペインを隠す、プロジェクトの差し替え (`replace_project`)、`書き出す…`、閉じる要求の確認、`WindowFocused(false)`、閉じる処理。 「ガイド」と右ペインは、離しを届けない場合も見る (Review Focus 1)

既存のテストは次のように直す。 期待値を変えるのは表の 2 つだけである。

| テスト | 直すこと |
| --- | --- |
| `slider_keys.rs` の `an_arrow_after_a_click_in_the_same_frame_…` | 2 本を飛ばす `continue` と、そのコメントを消す |
| 同 `an_arrow_between_a_press_and_a_release_in_one_frame_is_dropped` | `Which::Volume` だけでなく `ALL` で見る (O11。 期待値は、各スライダーの上端の値) |
| 同 `a_deferred_arrow_goes_to_…`・`a_deferred_arrow_survives_…` | 名前とコメントを「離した後の ← / →」に改める。 同じ x を押す工夫をやめ、別の x を押す |
| 同 `a_deferred_arrow_is_dropped_when_its_slider_is_not_shown` | **期待値を変える**。 → が効いて 1 になる (O20。 Step 1 の `o20` と重なるなら、こちらを消す) |
| `slider_focus.rs`、`auto_correction.rs`、`timing_correction.rs`、`timing_nudge.rs` | `egui::Slider` を前提にした説明と書き方があれば直す。 期待値は変えない |

ほかに失敗するテストがあれば、期待値を変えずに報告する。

- [ ] **Step 7: 文書とコメントを直す**

f215 の `### 文書` のうち、このタスクで変わる所を実装に合わせる。 `docs/spec.md` には、2 本が左のボタンだけで変わること、左で押している間にほかのボタンを押して離しても続くこと、押している間に画面の切り替えなどが起きたらその時点の値で終わることを書く。 `docs/glossary.md` は、`snap_to_half` を `percent_at` に替える。 `slider.rs`・`app/slider_focus.rs`・`app/input.rs`・`auto_correction_section.rs` の説明のコメントも合わせる。 過去の設計文書と `docs/thoughts/` は変えない。

- [ ] **Step 8: 全体の検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: どれも成功。 `FAILED` がない

```bash
git commit -m "fix: 補正率とタイミングの強さの押し・動き・離しを、届いた順に入力処理で受ける (f215)"
```

---

### Task 2: 「元に戻す」「やり直す」を届いた順に行う

**Files:**
- Create: `crates/vox-app/src/app_tests/history_order.rs` (O2、O12〜O19 と P7〜P9 の画面のテスト)
- Modify: `crates/vox-app/src/shortcut_table.rs`、`app/input.rs`
- Modify: `docs/spec.md` 97〜109 行 (たまった操作と「元に戻す」「やり直す」が届いた順に効くこと)、`docs/tech-spec.md` 730〜735・907 行
- Test: `shortcut_table.rs` の単体テスト、`app_tests/pitch_position.rs` 639〜640 行のコメント

**Interfaces:**
- Consumes: Task 1 の `take_input_events` と `handle_input` のループ
- Produces:

```rust
/// 「元に戻す」か「やり直す」の押下 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryPress {
    /// 出来事の一覧の中の位置。
    pub index: usize,
    /// `Undo` か `Redo`。
    pub action: ShortcutAction,
}

impl ShortcutTable {
    /// `events` で「元に戻す」か「やり直す」が選ばれるなら、その両方の押下を届いた順に全部返す。 表で上の行 (保存) が
    /// 当たるか、どちらの押下もなければ空。 `typing[i]` は、出来事 `i` の時点で文字の入力欄に入力中か。
    pub fn history_presses(events: &[egui::Event], typing: &[bool]) -> Vec<HistoryPress>;
}
```

- [ ] **Step 1: 変える前の動きを確かめる**

`app_tests/history_order.rs` に、次のテストを書く。 1 回の描画と、出来事ごとに分けた描画の両方で同じ結果になることを確かめる。

| テスト名 | 並びと期待する結果 |
| --- | --- |
| `o2_undo_after_an_arrow_returns_the_volume` | 音量 -3.0・枠あり。 →、Ctrl+Z で -3.0。 トラック一覧の音量でも |
| `o12_an_arrow_after_tab_is_dropped` | すべてのスライダーで、Tab、→。 元のスライダーの値は変わらない |
| `o13_undo_after_an_arrow_on_a_percent_slider_undoes_the_song` | 音量を -3.0 にした後、2 本に枠、値 50。 →、Ctrl+Z で、2 本は 51、音量は元の値 |
| `o14_undo_after_an_arrow_at_the_end_undoes_the_previous_step` | 音量を -3.0、6.0 の順にした後、枠あり。 →、Ctrl+Z で -3.0。 値が 5.5 のとき (端でない) は、→ で 6.0、Ctrl+Z で 5.5 |
| `o15_undo_after_a_click_returns_the_volume` | 音量 -3.0。 右端の内側を押す、離す、Ctrl+Z で -3.0 |
| `o16_undo_after_a_release_undoes_the_drag` | 音量のドラッグと、音符の横のドラッグ。 前の描画で動かし、離す、Ctrl+Z で、ドラッグの前の値 |
| `o17_an_arrow_after_undo_steps_from_the_undone_value` | 音量を -3.0、-10.0 の順にした後、枠あり。 Ctrl+Z、→ で -2.5 |
| `o18_two_undos_in_one_frame_go_back_two_steps` | 音量を -3.0、-10.0、-20.0 の順にした後、Ctrl+Z を 2 回で -3.0 |
| `o19_undo_and_redo_in_one_frame_return_to_the_start` | Ctrl+Z、Ctrl+Y と、Ctrl+Z、Ctrl+Shift+Z で、値も履歴の位置も元のまま |

Run: `cargo test -p vox-app history_order`
Expected: 1 回の描画の場合に、`o12` を除いて失敗する (`o14` の端の場合は、変える前も通ることがある)。 `o2` は #475 の手順 2 で、**起きるかどうかが未確認である**。 変える前のコードでの結果 (失敗したか、そのときの値) を、報告に必ず書く。 RED は Task 1 の後のコードで確かめてよい (Task 1 は「元に戻す」の処理を変えない)。

- [ ] **Step 2: `history_presses` のテストを書いて実装する**

`shortcut_table.rs` の `consume_takes_both_when_undo_and_redo_arrive_together` と `consume_takes_both_redo_rows_when_undo_arrives_with_them` を、次に置き換える。

- `history_presses_lists_undo_and_both_redo_rows_in_order`: `[Ctrl+Y, Ctrl+Z, A, Ctrl+Shift+Z]` で `[(0, Redo), (1, Undo), (3, Redo)]`
- `history_presses_yields_to_save`: Ctrl+S を前か後ろに足すと空
- `history_presses_ignores_the_presses_while_typing`: `[Ctrl+Z, Ctrl+Z]`、`typing` が `[true, false]` で `[(1, Undo)]`、`[true, true]` で空
- `history_presses_requires_the_exact_modifiers`: Ctrl+Alt+Z と、離す出来事は数えない。 繰り返しの押下は数える

実装は `ROWS` の行から引く (キーを書き写さない)。 `consume_scope` の、「元に戻す」が当たったら「やり直す」を捨てる処理を消し、`consume` の説明を直す。

- [ ] **Step 3: ループで順に行う**

- `take_input_events`: `modal_open()` でなければ、出来事ごとの `typing` を求めて `history_presses` を呼ぶ。 `typing` は、描画の始めの `ctx.text_edit_focused()` から始め、左の押しでスライダーに枠が移る時点 (`on_slider` が真になる所と同じ条件) から後は偽にする。 逆の向き (入力欄の押しで真にする) はしない。 押下を egui の入力から抜き取り、`InputEvent::History(EditAction)` を届いた順の位置に入れる
- `handle_shortcuts` は、抜き取った押下があったかを受け取り、あれば操作を選ばない。 残った ← / → を捨てる `discard_note_start_presses` は、今と同じ条件で呼ぶ
- ループの `InputEvent::History(action)`: `run_edit_action(action)`、続けて `project_len` を求め直す

- [ ] **Step 4: P7〜P9 と Review Focus のテストを書いて通す**

- P7: 2 つ目のトラックの読み込みを最後の操作にし、そのトラックを選んで音量に枠を付ける。 1 回の描画に、Ctrl+Z、→ を入れても落ちず、残ったトラックの値と、やり直しの後の値が変わらない。 Ctrl+Z、消えたトラックの一覧の音量の押し、離す、も同じ (Review Focus 3)。 Ctrl+Z、残っているトラックの音量の右端の押し、離すでは、そのトラックが 6.0 になる。 曲が短くなる Ctrl+Z の後の、短くなった分の位置での時間ルーラーの押しは、別々の描画に分けたときと同じ再生位置になる。 音符を分割した直後の Ctrl+Z と、分割で生まれた音符の位置の押しは、戻った後の音符を選ぶ
- P8: Ctrl+S と Ctrl+Z を一緒に送ると、保存の要求だけが出て、曲は戻らない (両方の順)。 Ctrl+Z と Space では再生が始まらない。 Ctrl+Z と ↑ (音符を選ぶ) では、1 つ前の操作が戻り、↑ では動かない (Review Focus 5)
- P9: 確認の画面が出ている間、入力欄に入力中、音量のドラッグの途中の Ctrl+Z で、曲が変わらない。 入力欄に入力中の Ctrl+Z の後、欄の文字だけが戻る。 入力欄に入力中に、1 回の描画に、2 本の押し、離す、Ctrl+Z を入れると、曲の操作が 1 つ戻る。 Ctrl+Z、2 本の押し、離す、Ctrl+Z でも、戻るのは 1 つだけ (Review Focus 4)。 何も入力していないときに、入力欄の押し、離す、Ctrl+Z で、曲の操作が 1 つ戻る
- P18: 2 本を押している最中の Ctrl+Z で、曲の操作が 1 つ戻り、2 本の値はそのままで、続けて動かすと値が変わる

`pitch_position.rs` 639〜640 行のコメント (「Ctrl+Y は捨てられるので」) を、今の動きに合わせる。 期待値は変えない。

- [ ] **Step 5: 文書とコメントを直す**

f215 の `### 文書` のうち、「元に戻す」「やり直す」の順の所を実装に合わせる。 `docs/tech-spec.md` 907 行と `shortcut_table.rs` の「1 フレームで行う操作は 1 つ」という説明に、「元に戻す」「やり直す」の例外を書く。

- [ ] **Step 6: 全体の検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: どれも成功。 `FAILED` がない

```bash
git commit -m "fix: 1 回の描画にたまった「元に戻す」「やり直す」を、ほかの操作と届いた順に行う (f215)"
```
