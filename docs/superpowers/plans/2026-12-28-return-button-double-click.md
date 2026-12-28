# 再生位置へ戻る のダブルクリックをレーンに届かせない Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `再生位置へ戻る` を押して離した後の 0.5 秒間、ボタンがあった四角の中の左・中の押しをレーンに渡さない。

**Architecture:** 受け止めの判定は、egui の `Context` に触れない状態機械 `ReturnButtonGuard` に閉じ込める。 `VoxApp::handle_input` が、左と中の押す・離す・フォーカスの喪失を届いた順に 1 つずつ知らせ、押しの戻り値が真ならレーン (`region_at` の枝と `middle_press`) に渡さない。 `TimelineRects::return_button` と `region_at` は変えない。

**Tech Stack:** Rust、egui 0.38.0、egui_kittest 0.38.0。 依存は増やさない。

**Spec:** [feature doc f202](../specs/2026-12-28-f202-return-button-double-click.md)、[design doc](../specs/2026-12-28-return-button-double-click-design.md)、Issue #443

## Global Constraints

- 間隔は 0.5 秒 (ちょうどを含む)。 四角は端を含む (`Rect::contains`)。 対象は左と中
- ボタンの見た目、出る条件、消える条件、1 回押したときの動きは変えない。 画面の文を足さない
- `return_to_playhead.rs`、`grab_cursor.rs`、`lane_drag_text.rs` の既存のテストの期待値を変えない (補助関数の可視性を `pub(super)` にするのはよい)
- テストの期待値は literal で書き、本番の定数や関数で計算しない。 画面のテストは書体の幅に頼らず、点は `shown_button()` の四角から求める
- 識別子は英語、コメントと文書は日本語。 依存は増やさない

## 「実装計画で決めること」への答え

| 項目 | 決定 |
| --- | --- |
| 覚える場所と名前 | 新しいファイル `crates/vox-app/src/return_button_guard.rs` の `ReturnButtonGuard`。 `VoxApp::return_button_guard` に持つ。 覚えた四角を `TimelineRects::return_button` に入れない |
| 判定の単位 | 出来事ごと。 1 回の描画に離すと次の押しがまとまって届いても、届いた順に正しく決まる |
| 「離す」が届かない場合 | 2 か所で古い印を消す。 (1) 同じボタンの次の押しが来たら、前の押しの印を消してから判定する。 (2) `handle_input` の初めに、印があるのに egui の `pointer.button_down` が偽で、その描画にそのボタンの出来事もないものの印を消す (描画しない間に離した場合)。 どちらも、離した時刻が分からないので期限を延ばさない。 ほかに押している印も有効な期限もなければ、受け止めは終わり、その押しはレーンに届く |
| 時刻 | 描画ごとの `InputState::time` (`ctx.input(|i| i.time)`)。 同じ描画の出来事は同じ時刻とする |
| テストの刻み | 描画の前に `harness.input_mut().time = Some(t)` で時刻を直接与える (`with_step_dt` は変えない)。 0.5 秒ちょうどは `t0 + 0.5`、すぐ後は `t0 + 0.501`。 `t0` は 2 進で割り切れる値 (例: 1000.0) にする。 egui が時刻を読んだ後に `time` を保つか消すかは `RawInput::take` を読んで確かめる |
| テストの置き場所 | 状態機械は `return_button_guard.rs` の `#[cfg(test)]`、画面は `crates/vox-app/src/app_tests/return_button_guard.rs` |

## Review Focus

1. 1 回の描画に「押す・離す・押す・離す」がまとまって届く: 2 回目もレーンに届かない (画面のテスト)
2. 描画しない間に離して「離す」が届かない: 後の四角の中の押しを受け止め続けない (単体テスト `forget_missing_releases`)
3. 中ボタンの受け止めた押しを離しても、再生位置が動かない (`middle_press` を覚えない。 D1 の 4 通り)
4. 受け止めた左の押しの後、四角の外でふつうのクリックをすると、すぐ効く (D8)
5. ボタンが出たまま続けて押す (ボタンの外で離すなど): 毎回が新しい始まりになり、四角は新しいボタンのもの (単体テスト)

## Task 1: 押しの受け止めと文書

実装タスクはこの 1 件だけである。

**Files:**
- Create: `crates/vox-app/src/return_button_guard.rs`、`crates/vox-app/src/app_tests/return_button_guard.rs`
- Modify: `crates/vox-app/src/main.rs` (か、ほかのモジュールを宣言している所。 `mod` の追加)、`crates/vox-app/src/app.rs` (フィールド)、`crates/vox-app/src/app/input.rs`、`crates/vox-app/src/app_tests.rs` (`mod` の追加)、`crates/vox-app/src/app_tests/return_to_playhead.rs` (補助関数の可視性だけ)
- Modify: `docs/spec.md`、`docs/design-system.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces (作るもの):**

```rust
/// 受け止める間隔 (秒)。 ちょうどを含む。
const GUARD_SECONDS: f64 = 0.5;

#[derive(Debug, Default)]
pub struct ReturnButtonGuard {
    /// 始まりの押しの時点のボタンの四角。 始まるまでは `None`。
    rect: Option<Rect>,
    /// 始まりの押しか受け止めた押しのうち、まだ離していないボタン (添字は `PointerButton as usize`)。
    held: [bool; NUM_POINTER_BUTTONS],
    /// 始まりの押しか受け止めた押しを、最後に離した時刻。
    released_at: Option<f64>,
}

/// 左か中の押し 1 つ。
pub struct GuardPress {
    pub button: PointerButton,
    pub pos: Pos2,
    pub time: f64,
    /// 今出ているボタンの四角 (`Layout::return_button`)。
    pub shown: Option<Rect>,
    /// ほかの層 (ウィンドウやメニュー) に隠れていないか (`panels::is_base_layer_at`)。
    pub on_base_layer: bool,
}

impl ReturnButtonGuard {
    /// 押しを知らせる。 レーンに渡さない押しなら真。
    pub fn press(&mut self, press: &GuardPress) -> bool;
    pub fn release(&mut self, button: PointerButton, time: f64);
    pub fn focus_lost(&mut self, time: f64);
    /// `is_held(button)` が偽のボタンの印を、期限を延ばさずに消す。
    pub fn forget_missing_releases(&mut self, is_held: impl Fn(PointerButton) -> bool);
}
```

**規則:**

- `press`: まず `held[button]` を消す (期限は変えない)。 `on_base_layer` が偽なら `false`。 `shown` の中なら新しい始まり (`rect = shown`、`held[button] = true`、`released_at` は `None`) で `true`。 そうでなく、`rect` の中で、かつ (`held` のどれかが真、または `time - released_at <= 0.5`) なら `held[button] = true` で `true`。 ほかは `false` で、何も変えない
- `release`: `held[button]` が真のときだけ、印を消して `released_at = Some(time)`
- `focus_lost`: `held` のどれかが真のときだけ、全部消して `released_at = Some(time)`
- `forget_missing_releases`: 印を消すだけで、`released_at` は変えない

**`input.rs` への組み込み:**

- `InputEvent` の列を作るのと同じ `ctx.input` の中で `time` も読む。 ループの前に `forget_missing_releases` を呼ぶ。 渡す `is_held` は「egui の `button_down` が真、またはこの描画の出来事にそのボタンの `Event::PointerButton` がある」
- `InputEvent::Press`: `primary_held` などの今の処理は変えない。 `is_base_layer_at` の `continue` より前に 1 回だけ `press` を呼び (層の判定の結果を渡す)、真なら `rects.region_at(pos)` の枝 (`timeline_tools.press`) に入らない。 境界、スライダー、音符の領域への処理は今のまま
- `InputEvent::MiddlePress`: `primary_held` の値に関係なく必ず `press` を呼び (短絡で飛ばさない)、真なら `middle_press` を `None` にする
- `Release`・`MiddleRelease`・`FocusLost`: それぞれ `release(Primary, ..)`・`release(Middle, ..)`・`focus_lost(..)` を呼ぶ。 ほかの処理は今のまま
- ポインターの形とページ送りの処理は変えない (受け止めた押しでは `holds_lane` が偽、egui の `any_down` が真、`any_button_held` が真なので、求める動きになる)
- ファイルの先頭の説明 (`//!`) に、この決まりを 1 行足す

- [ ] **Step 1: スタブを置く** — `press` は `false` を返し、ほかは何もしない。 `input.rs` への組み込みまで済ませて、コンパイルが通るようにする

- [ ] **Step 2: 単体テストを書く** (`return_button_guard.rs`)。 四角は `Rect::from_min_max(pos2(100.0, 200.0), pos2(220.0, 232.0))`

| テスト名 | 確かめること (literal) |
| --- | --- |
| `a_press_on_the_shown_button_is_captured` | 左、中とも真 |
| `a_press_within_half_a_second_of_the_release_is_captured` | 10.0 で離し、`shown: None` で 10.5 は真。 別の場面で 10.501 は偽 |
| `the_edges_of_the_rect_are_inside_and_1px_outside_is_not` | x 100・220、y 200・232 は真。 x 99・221、y 199・233 は偽 |
| `each_captured_release_restarts_the_half_second` | 10.0 で離す、10.4 で押す、13.0 で離す、13.5 は真。 別の場面で 13.501 は偽 |
| `another_button_is_captured_while_the_first_is_held` | 左を押したまま 100.0 秒後の中は真。 先に左を離しても、中を押している間は真 |
| `a_press_outside_leaves_the_deadline` | 10.0 で離し、10.2 に外を押して 10.4 に離す。 10.5 は真、別の場面で 10.501 は偽 |
| `a_covered_press_leaves_the_deadline` | 上と同じで、10.2 の押しは四角の中の `on_base_layer: false` (偽を返す) |
| `losing_focus_counts_as_a_release_and_a_later_release_does_not_extend` | 押したまま 20.0 でフォーカスを失い、20.4 に離す。 20.5 は真、別の場面で 20.501 は偽 |
| `losing_focus_without_a_held_press_leaves_the_deadline` | 10.0 で離し、10.4 でフォーカスを失う。 10.501 は偽 |
| `a_missing_release_does_not_capture_the_next_press_of_the_same_button` | 左を押したまま、離さずに、`shown: None` で同じボタンを四角の中で押すと偽。 続く中の押しも偽 |
| `forgetting_missing_releases_ends_the_capture_without_extending_it` | 左を押したまま `forget_missing_releases(\|_\| false)`。 その後の中の押しは偽。 `\|_\| true` なら真のまま |
| `the_next_shown_button_starts_over_with_its_own_rect` | 別の四角のボタンを押して離すと、新しい四角の中は真、古い四角の中だけの点は偽 |
| `a_press_beside_the_button_does_not_start_the_capture` | `shown` があり、その外を押して中で離した後、`shown: None` の中の押しは偽 |

- [ ] **Step 3: 画面のテストを書く** (`app_tests/return_button_guard.rs`)。 場面は `five_lane_scene` (5 本のレーンがボタンの下まで届く) に範囲選択を作ったもの。 「変わらない」は、再生位置 (再生は偽の出力なので進まない)、`selection()`、`selected_track()`、全トラックの `offset`、`history_len()` を、押す前の値と比べる共通の補助関数で確かめる。 「レーンに届く」は、再生位置が押した x の時刻になり、5 本目のトラックが選ばれることで確かめる

| ID | 確かめること |
| --- | --- |
| D1 | 始まり (左・中) × 次 (左・中) の 4 通り。 中で始めるときは、離した後に再生を止めてボタンを消す。 1 回の描画に、押す・離す・押す・離すをまとめた場合も (Review Focus 1) |
| D2 | ボタンを押して消した後、4 辺の端ちょうどは変わらず、1 px 外はレーンに届く |
| D3 | 受け止めた押しを 3 px と 5 px、さらに四角の外まで動かしても変わらない。 押している間の形は `Default`。 下段との境界の上へ動いたときの形は、境界の形。 押したまま再生位置を表示の右端の外へ進めても表示が動かず、離すと次の描画で動く |
| D4 | 離してから 0.5 秒は変わらず、0.501 秒はレーンに届く。 左と中の両方 |
| D5 | 4 連打。 受け止めた押しを 2 秒押し続けて離し、そこから 0.5 秒と 0.501 秒 |
| D6 | 押している間に `advance_to` でボタンを消す。 四角の中で離した場合と外で離した場合の、0.5 秒と 0.501 秒。 離す前の、もう一方のボタンの押し (左→中、中→左) |
| D7 | 受け止めている間の Shift+ホイールで、表示開始時刻が 1.0 秒動く |
| D8 | 間に四角の外を押すとレーンに届き、期限は変わらない。 押している間のフォーカスの喪失から 0.5 秒と 0.501 秒 (後から離しても同じ)。 始まりの後に開いたメニューかウィンドウが四角に重なっているとき、その上の押しはそちらに届き、レーンは変わらない |
| D9 | 重なったウィンドウの上の押し、ボタンの外で押して上で離したもの、右ボタン、部品への読み上げの押下 (`click_accesskit`)、押さずに停止でボタンが消えたことの、それぞれの直後の四角の中のクリックがレーンに届く |
| D10 | 0.5 秒の間に手で表示を動かしてボタンをまた出し、押すと再生位置に戻る。 ボタンが消えた直後、押していなければ、四角の中の形は `Grab` |

`0.501 秒` の押しは、`D3`〜`D8` のどれでも「届く」ことまで確かめる。 すでに今の動きと同じもの (D7、D9、D10 と、届く側の確認) は RED にならないので、変異で確かめる。 変異は少なくとも次の 3 つを行う。 (a) `on_base_layer` の判定を外す、(b) 四角の判定を外す、(c) `shown` を見ずに、どの押しでも始まるようにする

- [ ] **Step 4: RED を確かめる** — `cargo test -p vox-app return_button_guard`。 D1〜D6 のうち動きが変わるものがアサーションで落ちる
- [ ] **Step 5: 状態機械を実装し、同じコマンドがすべて通ることを確かめる**。 続けて Step 3 の変異を行い、元に戻す
- [ ] **Step 6: 既存のテストを確かめる (D11)** — `cargo test -p vox-app`
- [ ] **Step 7: 文書を直す (D12)**。 行番号は 699532be の時点のもの

| 文書 | 直す内容 |
| --- | --- |
| `docs/spec.md` 236 行 | 「ボタンの上での押し（左と中）と…」の項に、離してから 0.5 秒以内にボタンがあった四角の中で始めた左か中の押しも下のレーンに届かないこと、受け止めた押しを離すたびに数え直すこと、フォーカスを失ったときは失った時点から数えること、四角の外の押しと重なったウィンドウやメニューの上の押しは今までどおりで期限を変えないこと、その間もホイールは効くこと、ボタンがまた出たらふつうに押せることを書く |
| `docs/spec.md` 212 行 | 中クリックが効かない場所に、離した直後の 0.5 秒 (`再生位置へ戻る` の項) への参照を足す |
| `docs/spec.md` 91・92 行 | つかんでいる形と、左クリックでの選択に、同じ参照を足す |
| `docs/design-system.md` 259 行 | つかんでいる形に、`docs/spec.md` の `再生位置へ戻る` の項への参照を足す |
| `docs/tech-spec.md` 751 行 | `ReturnButtonGuard` の仕組み (出来事ごとの判定、`InputState::time`、離す出来事が届かない場合、`region_at` を通さない理由) |
| `docs/tech-spec.md` 759 行 | 中クリックは、`ReturnButtonGuard::press` が真の押しを覚えない |
| `docs/glossary.md` 190 行 | コード上の名前に `ReturnButtonGuard` を足し、押した直後の 0.5 秒の押しを受け止めることを 1 文で書く |

- [ ] **Step 8: 検査してコミット** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app`。 コミットメッセージは `fix: 再生位置へ戻るのダブルクリックをレーンに届かせない (#443)`
