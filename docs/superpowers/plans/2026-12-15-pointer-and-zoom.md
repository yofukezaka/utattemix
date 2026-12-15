# f074 横ホイール・中クリック・波形欄のクリック・無段階の横の拡大・縮小 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** マウスの横ホイールで左右にスクロールし、中クリックで再生位置を移し、上段のレーンの左クリックでトラックを選び、Ctrl+ホイールの横の拡大・縮小を 1 段 2 の 4 分の 1 乗倍の無段階にする。

**Architecture:** `crates/vox-app/src/app/input.rs` の `input_event` が今捨てている egui のホイールの横の成分と中ボタンを、新しい `InputEvent` の種類で拾う。 横の段は `WheelAccumulator` に別の端数で数え、Ctrl の拡大・縮小は端数を持ち越さず実数の段数で `TimeAxis` に渡す。 レーンのクリックは `LaneTool` が押したトラックを覚え、`TimelineTools` から `VoxApp` が受け取って、トラック一覧の行のクリックと同じ手順で選ぶ。

**Tech Stack:** Rust、egui 0.38 (`Event::MouseWheel { delta: Vec2 }`、`PointerButton::Middle`)、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-15-f074-pointer-and-zoom.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`### ボーカル編集の同じ領域を触る feature`、`### トラックを選ぶ操作`、`### 外部クレートの裏取り`)、Issue #166。

## Global Constraints

- 横ホイール: egui の `delta.x` が負なら後ろの時刻 (右) が見える方へ、正なら前へ。 1 段 = 1 行 (`Line`・`Page`) か 40 px (`Point`)、1 段で Shift+ホイールの 1 段と同じ量 (表示している時間の 10%)。 端数は縦とは別に持ち越す。 修飾キーに依らず左右のスクロール。 効く場所は今の縦のホイールと同じ
- 中クリック: 押してから離すまでの動きが 4 px 未満。 押した位置の x の時刻へ、時間ルーラーのクリックと同じ結果 (再生位置を移し、範囲選択を消す。 再生中は続ける)。 左ボタンを押している間は無視
- 中クリックが効く場所: 時間ルーラー、レーンの表示領域 (レーンのない下の部分を含む)、ボーカル編集の音符の領域のうち表示対象の音符の本体の外。 効かない場所: スクロールバー、拡大・縮小のボタン、トラック一覧、ボーカル編集の左の列と声の大きさの欄、表示対象の音符の本体の上、パネルの境界の上、浮いたウィンドウ・メニューの上
- レーンの左クリック (動き 4 px 未満) でトラックを選ぶ。 手順はトラック一覧の行のクリックと同じ (`commit_pending_input` → `selection.track = Some(id)` → `refresh_note_selection`)。 再生位置の移動は今までどおり行う。 非表示のトラックも選ぶ。 修飾キーは見ない
- Ctrl+ホイール: 倍率 `2^(−段数/4)` (段数は手前 (下) が正の実数、1 段 = 1 行か 40 px)。 端数を持ち越さない。 固定点は今と同じ。 拡大率は 0.5〜65536 px/秒で止める。 ボタンと「表示」メニューの「拡大」「縮小」は 2 倍刻みのまま
- 縦 (Alt+ホイール) の拡大・縮小は変えない
- テストの期待値は literal。 境界は両側の値で確かめる
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| 横の段の数え方と `InputEvent` の形 | `WheelAccumulator` に横の端数 `horizontal: f64` と `pub fn feed_horizontal(&mut self, delta: WheelDelta) -> i32` (後ろの時刻へ動かす向きが正) を足す。 `input_event` は 1 つの egui のイベントから最大 2 つの `InputEvent` を返す (`Vec` か `impl Iterator`)。 横の成分は新しい `InputEvent::HorizontalWheel(WheelDelta)` (値は `-delta.x`。 0 なら出さない) |
| 横の `Page` | `Line` と同じ 1 段 (縦と同じ) |
| 中ボタンの押す・離す | 状態機械 (`EditTool`) は使わない。 `InputEvent::MiddlePress(Pos2)`・`InputEvent::MiddleRelease(Pos2)` を足し、`VoxApp` に `middle_press: Option<Pos2>` と、左ボタンを押しているかの `primary_held: bool` (`Press` で真、`Release`・`FocusLost` で偽) を持つ。 押したときに効く場所か判定し、効く場所なら位置を覚える。 離したとき、覚えた位置との距離 (`Pos2::distance`) が 4.0 未満なら、押した位置の x で再生位置を移す。 `FocusLost` で忘れる |
| 拡大率の式と `zoom_by_notches_at` | `TimeAxis::zoom_by_steps_at(&mut self, x: f64, steps: f64, project_len_sec: Seconds)` を足す (倍率 `2f64.powf(-steps / 4.0)`。 `steps == 0.0` なら何もしない。 拡大率の範囲で止め、固定点を保ち、表示開始時刻の制限をかける)。 `zoom_by_notches_at` は呼ぶ所がなくなるので、関数とその単体テストを消す |
| レーンのクリックを返す方法 | `LaneTool` に `clicked: Option<TrackId>` を足し、`on_click` で押したトラック (`pressed`) を入れる。 `TimelineTools::take_clicked_track(&mut self) -> Option<TrackId>` で取り出す。 `input.rs` の `InputEvent::Release` の処理のあとに取り出し、`Some(id)` なら `VoxApp::select_track_from_lane(id)` (トラック一覧の行のクリックと同じ 3 手順。 `app.rs` 614〜620 行の手順を関数にして両方から呼ぶ) |
| 実機の確かめ方 | 自動化できないため、PR 本文に手順を書き、ユーザーに確認を頼む (横ホイールを右へ傾けると後ろの時刻が見える、中クリックで再生位置が移る)。 実装の完了の報告で未確認と伝える |
| 意図した変更に当たるテスト | `app_tests.rs` の `u18_wheel_notches_are_counted_per_modifier_state` の (g)、`u9_ctrl_wheel_zooms_around_the_pointer`、`u20_wheel_areas_and_modifiers` の Ctrl の部分、`time_axis.rs` の `zoom_by_notches_at` の単体テスト (関数とともに消す)。 ほかに Ctrl+ホイールの拡大率を literal で確かめて落ちるテストは、拡大率と表示開始時刻の期待値だけを新しい literal に改める。 レーンのクリックの後にトラックの選択が変わらないことを確かめて落ちるテストは、選ばれることに改める。 それ以外の assert が落ちたら改めずに報告する |
| 確かめる手段と置き場所 | すべて `cargo test`。 純粋な部分は `wheel.rs`・`time_axis.rs` の単体テスト、画面は `app_tests.rs` か新しい `app_tests/pointer_and_zoom.rs`。 D1 は grep |

## Review Focus

1. Ctrl+ホイールで拡大率がちょうど上限 65536 / 下限 0.5 のときにさらに回す → 拡大率も表示開始時刻も変わらない (固定点の計算で表示開始時刻が動かない)。 Task 1 に入れる
2. 横ホイールで表示開始時刻が上限 (プロジェクトの長さ − 表示している時間) にあるとき、さらに後ろへ → 変わらず、端数が溜まり続けて戻すときに余計に動かない (今の縦の端数と同じ扱いでよいが、上限で止まった後に逆へ 1 段回すと 1 段分だけ戻る)。 Task 1 に入れる
3. 中ボタンを押したまま左ボタンを押して離す、のあと中ボタンを離す → 中クリックとして扱わない (押した時点では左を押していないが、左の操作が挟まった)。 決定: 中を押している間に左の `Press` が来たら `middle_press` を忘れる。 Task 2 に入れる
4. 中クリックの押す位置と離す位置が違う場所 (押す: 時間ルーラー、離す: トラック一覧) で動き 4 px 未満 → 押した位置で判定し移す。 Task 2 に入れる
5. レーンのクリックで、押してから離すまでに Undo でそのトラックが消えた → 選ばない (`select_track_from_lane` はドキュメントにトラックがあるときだけ選ぶ)。 Task 2 に入れる

---

### Task 1: 横ホイールと無段階の横の拡大・縮小

**Files:**
- Modify: `crates/vox-app/src/wheel.rs` (先頭の説明、横の端数)
- Modify: `crates/vox-app/src/time_axis.rs` (`zoom_by_steps_at` を足し、`zoom_by_notches_at` とその単体テストを消す)
- Modify: `crates/vox-app/src/timeline.rs` (`on_time_wheel` の Ctrl を実数の段数に。 横のスクロールの入口)
- Modify: `crates/vox-app/src/app/input.rs` (`input_event`、`InputEvent::HorizontalWheel`、ボーカル編集の Ctrl)
- Modify: 当たる既存テスト (`app_tests.rs` ほか)
- Test: `wheel.rs`・`time_axis.rs` の単体テスト、`crates/vox-app/src/app_tests/pointer_and_zoom.rs` (新規。 `app_tests.rs` に `mod pointer_and_zoom;`)

**Interfaces:**
- Produces: `WheelAccumulator::feed_horizontal(&mut self, delta: WheelDelta) -> i32`、`TimeAxis::zoom_by_steps_at(&mut self, x: f64, steps: f64, project_len_sec: Seconds)`、`InputEvent::HorizontalWheel(WheelDelta)`。 Task 2 は `input_event` が複数の `InputEvent` を返す形を使って中ボタンの種類を足す

- [ ] **Step 1: 単体テストを書く**
  - `wheel.rs`: `feed_horizontal(Pixels(39.0))` → 0、続けて `Pixels(1.0)` → 1 (合わせて 40 px)。 `Lines(1.0)` → 1、`Lines(-2.5)` → −2 で端数 −0.5 を持ち越し、次の `Lines(-0.5)` → −1。 横の端数は縦 (`feed(None, ..)`) の端数と独立 (`feed(None, Pixels(39.0))` → 0 のあと `feed_horizontal(Pixels(1.0))` → 0)
  - `time_axis.rs` (幅 1000 px、拡大率 100 px/秒、表示開始 0 秒、プロジェクト 100 秒の軸で): `zoom_by_steps_at(500.0, -1.0, 100s)` → 拡大率 118.92071150027211 (`2^(1/4)` × 100。 許容差 1e-9)、x 500 の時刻 5.0 秒が x 500 に残る。 `steps = -4.0` → 拡大率 200.0。 `steps = 1.0` → 84.08964152537145。 `steps = -0.5` (20 px) → 109.05077326652577。 `steps = 0.0` → 拡大率と表示開始時刻が変わらない。 拡大率 65536.0 で `steps = -1.0` → 65536.0 のまま、表示開始時刻も変わらない (Review Focus 1)。 0.5 で `steps = 1.0` → 0.5 のまま
- [ ] **Step 2: 画面のテストを書く** (`app_tests/pointer_and_zoom.rs`。 既存の `wheel` helper は `horizontal` の引数を持つ)
  - `w1_horizontal_wheel_scrolls_on_list_timeline_and_vocal_editor`: タイムラインの上で `wheel(Point, 0.0 縦, -40.0 横)` → 表示開始時刻が 1 段 (表示している時間 × 0.1) 後ろへ。 `+40.0` → 前へ。 縦のスクロール量 (レーンの軸) と拡大率は変わらない。 トラック一覧の上、ボーカル編集の中身の上 (音符の領域、左の列、声の大きさの欄) でも同じ。 `-39.0` → 動かない、続けて `-1.0` → 1 段。 Shift・Ctrl・Alt を押していても横の成分は同じく 1 段動く (Ctrl のとき拡大率は変わらない)。 表示開始時刻 0 で前へ → 0 のまま。 上限で後ろへ → 上限のまま、続けて前へ 1 段 → 上限 − 1 段 (Review Focus 2)。 期待値の秒は場面の値から literal で書く
  - `w2_horizontal_wheel_is_ignored_over_toolbar_menu_status_and_windows`: ツールバー・メニューバー・ステータス表示・浮いたウィンドウ (開ける既存のウィンドウ) の上では表示開始時刻が変わらない。 縦と横の両方の成分を持つイベント (縦 40 px 手前、横 −40 px) をタイムラインの上で送ると、レーンの縦のスクロールと横のスクロールの両方が 1 段ずつ動く
  - `z1_ctrl_wheel_zooms_by_a_quarter_octave_per_notch`: タイムラインの上で Ctrl+奥 1 段 (`Line` −1 → 縦の `toward_user` −1) → 拡大率 × 2^(1/4)、ポインターの x の時刻が同じ x に残る。 Ctrl+奥 4 段 → 2 倍。 Ctrl+奥 20 px → × 2^(1/8)。 Ctrl+奥 0 px のイベント (縦 0) → 変わらない
  - `z2_ctrl_wheel_stops_at_the_limits_and_matches_on_the_vocal_editor`: 上限・下限で止まる。 ボーカル編集の中身の上の Ctrl+奥 1 段も × 2^(1/4)
  - `z3_buttons_and_menu_keep_doubling_and_non_power_of_two_is_saved`: 拡大・縮小のボタンと「表示」>「拡大」「縮小」は 1 回で 2 倍・1/2 倍。 Ctrl+ホイールで 2 の累乗でない拡大率 (例 118.92071150027211) にしてから保存・開き直すと同じ拡大率 (f64 の `==`)
- [ ] **Step 3:** 単体テストと画面のテストが FAIL することを確かめる (コンパイルエラーは RED と認めない。 先にスタブを置く)
- [ ] **Step 4: 実装する** (回答の表のとおり)。 縦の Ctrl は `feed` を通さず、`WheelDelta` を実数の段数 (`Lines(l)` → `l`、`Pixels(p)` → `p / PIXELS_PER_NOTCH`) にして `zoom_by_steps_at` に渡す。 `wheel.rs` 先頭の「水平成分は呼び出す側が捨て」の説明を改める
- [ ] **Step 5:** 意図した変更に当たる既存テストを改める (回答の表の範囲だけ。 u18 の (g) は、水平成分だけのイベントで表示開始時刻が 1 段動くことを確かめる形に)。 改めたテストと assert を報告に列挙する
- [ ] **Step 6:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 7:** コミット `feat: 横ホイールのスクロールと無段階の横の拡大・縮小を足す`

### Task 2: 中クリックの再生位置とレーンのクリックのトラックの選択

**Files:**
- Modify: `crates/vox-app/src/app/input.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/timeline.rs`
- Modify: 当たる既存テスト
- Test: `crates/vox-app/src/app_tests/pointer_and_zoom.rs`

**Interfaces:**
- Consumes: Task 1 の `input_event` の複数を返す形
- Produces: `InputEvent::MiddlePress(Pos2)`、`InputEvent::MiddleRelease(Pos2)`、`TimelineTools::take_clicked_track(&mut self) -> Option<TrackId>`、`VoxApp::select_track_from_lane(&mut self, id: TrackId)`、`timeline::seek_at_x` (下記)

中クリックの時刻: `pub fn seek_at_x(session: &mut Session, env: &mut TimelineEnv<'_>, x: f64)` を `timeline.rs` に足し、`LaneTool::on_click` と同じ `resolve_gesture(Surface::LaneArea, Gesture::Click(x), ..)` → `apply_timeline_edit` で再生位置を移す (`x` はタイムラインの左端を 0 とした x。 ボーカル編集の音符の領域の x の範囲はタイムラインと同じなので、ボーカル編集では `pos.x - timeline.left` を渡す)。 `LaneTool::on_click` もこれを呼ぶ形にしてよい。

効く場所の判定 (押したとき): `panels::is_base_layer_at(ctx, pos)` が真、パネルの境界の上でない (`press_borders` と同じ当たり判定。 押し始めはしない)、かつ次のどれか: `timeline_rects.region_at(pos)` が `Ruler` か `Lanes`、または `layout.over_note_area(pos)` で `note_body_rects()` のどの本体にも当たらない (`Rect::contains`)。

- [ ] **Step 1: 画面のテストを書く** (中ボタンの押す・離すは `egui::Event::PointerButton { button: PointerButton::Middle, .. }` を harness に送る helper を足す)
  - `m1_middle_click_seeks_on_ruler_lanes_and_empty_vocal_editor`: 時間ルーラー・レーン・レーンのない下の部分・ボーカル編集の空いた場所で、押して 3 px 動かして離す → 再生位置が押した位置の x の時刻 (literal の秒) に移り、範囲選択が消える。 4 px 動かして離す → 変わらない。 ドキュメントの版 (`history` の長さと現在の位置)、トラックの選択、音符の選択は変わらない。 再生中に中クリック → 再生中のまま、再生位置が移った位置から進む (既存の再生のテストの確かめ方に合わせる)
  - `m2_middle_click_is_ignored_on_other_places`: スクロールバー、拡大・縮小のボタン、トラック一覧、ボーカル編集の左の列と声の大きさの欄、表示対象の音符の本体の上 (本体の端の 1 px 内側) とその 1 px 外側 (外側では移る)、パネルの境界の上、メニューを開いてその項目の上 → 再生位置が変わらない (外側の 1 点を除く)。 左ボタンを押したまま中クリック → 変わらない。 中を押した後に左を押して離し、そのあと中を離す → 変わらない (Review Focus 3)。 押す位置がルーラー、離す位置がトラック一覧 (3 px 以内) → 移る (Review Focus 4)
  - `m3_left_click_and_drag_are_unchanged`: 時間ルーラーの左クリックの再生位置の移動、ルーラーのドラッグの範囲選択、レーンのドラッグの開始位置補正 (選択は変わらない)、ボーカル編集の空いた場所の左クリックの選択の解除が、これまでと同じ結果 (既存のテストの期待値を流用して literal で)
  - `s1_left_click_on_a_lane_selects_the_track`: トラック 2 本。 2 本目のレーンを左クリック → `selection.track` が 2 本目、トラック一覧の行の選択の表示・インスペクターの名前・ボーカル編集の表示対象が 2 本目 (トラック一覧の行のクリックと同じ)、再生位置も押した x の時刻へ。 非表示にしたトラックのレーンでも選ばれる。 インスペクターの入力中の欄があれば、確定してから選ぶ (欄の値が前のトラックに入る)。 最後のレーンの下端の 1 px 内側 → 選ぶ、1 px 外側 (レーンのない部分) → 選ばない
  - `s2_lane_drag_empty_area_and_ruler_clicks_keep_the_selection`: レーンを水平に 4 px 動かすドラッグ → 選択は変わらない (開始位置補正は変わる)。 3 px → 選ぶ。 レーンのない下の部分のクリック、時間ルーラーのクリック → 選択は変わらない
  - Review Focus 5: レーンを押した後、離す前に Undo でそのトラックを消す → 選ばない
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (回答の表と上の判定のとおり)。 `app.rs` 614〜620 行の 3 手順を `select_track_from_lane` (名前は両方から呼ぶので `select_track` でもよい) に移し、トラック一覧の行のクリックからも呼ぶ
- [ ] **Step 4:** 意図した変更に当たる既存テストを改める (レーンのクリックで選択が変わらないことを確かめているものだけ)。 改めたテストを報告に列挙する
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る
- [ ] **Step 6:** コミット `feat: 中クリックで再生位置を移し、レーンのクリックでトラックを選ぶ`

### Task 3: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

feature doc の `### 文書` のとおりに改める。 spec.md: `## 波形とタイムライン` に横ホイールのスクロール、中クリックの再生位置の指定 (効く場所)、Ctrl+ホイールの細かい拡大・縮小 (1 段で約 1.19 倍、4 段で 2 倍。 ボタンとメニューは 2 倍刻み)。 `## トラックと再生` か `## 画面` にレーンのクリックでトラックを選ぶこと。 `## ボーカル編集` の操作に空いた場所の中クリック。 tech-spec.md の `## GUI の実装` のホイールとタイムラインの入力に、横の成分 (`feed_horizontal`、`InputEvent::HorizontalWheel`)、中ボタン (`MiddlePress`・`MiddleRelease`、4 px 未満、効く場所)、拡大率の式 (`2^(−段数/4)`、`zoom_by_steps_at`)、レーンのクリックの選択 (`take_clicked_track`) を加える。 glossary.md に新しい名前の行を足す。 実装を読んで、書く値がコードと一致することを確かめる。

- [ ] **Step 1:** 3 つの文書を改める
- [ ] **Step 2:** 検証: `git grep -n "水平成分は呼び出す側が捨て\|水平成分だけのイベントは無視" -- docs crates/vox-app/src` が 0 行
- [ ] **Step 3:** コミット `docs: 横ホイール・中クリック・レーンのクリック・無段階の拡大・縮小を仕様に書く`
