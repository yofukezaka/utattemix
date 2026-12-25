# パネルの境界を押したときに境界の操作だけを始める 実装計画 (#386、f183)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 3 つの境界 (トラック一覧、右ペイン、上段と下段) の 6 px を押したとき、境界の操作だけが始まるようにする。

**Architecture:** 自前の振り分け (`handle_input`) は、境界で押したらタイムラインの押しを始めず、残っている押しを終える。 egui の部品には、3 つの境界の範囲に `Sense::DRAG` の部品を最後に置いて押しを受け止める。 押しと動きが 1 フレームに収まる場合は、egui の `Plugin::input_hook` で、押した後のイベントを次のフレームに送り、押した位置で当たり判定をさせる。

**Tech Stack:** Rust、egui / eframe / egui_kittest 0.38 (依存は増やさない)

**Spec:** [f183](../specs/2026-12-25-f183-panel-border-press.md)、[design doc](../specs/2026-12-25-panel-border-press-design.md)、Issue #386

## Global Constraints

- つかめる範囲 (`panels::handle_rect`、`lower_pane::handle_rect` の 6 px、両端を含む)、カーソル、境界の線と背景の描画は変えない
- 受け止める部品はすべて `Sense::DRAG` (`Sense::drag()` はフォーカスも受けるので使わない)
- 既存のテストの期待値は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 1 フレームに収まる押しと動きは、離すのが同じフレームの場合と、後のフレームの場合の両方を確かめる

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 部品を置く場所と順 | `show_central` の最後 (`show_side_pane` の後) で、表示中の 3 つをまとめて置く。 見出しの行も含めて 1 か所にし、`show_tab_row` の `border` の部品と引数、使われなくなる `tab_border` は消す。 最後に置くので、内側の端ちょうどの同じ距離でも境界が前面になる |
| 1 フレームに収まる押しと動き | 候補 (2) の `input_hook`。 理由は [判断の記録](../../thoughts/2026-12-25-f183-plan-decisions.md) |
| `arm_loop_edge` | なくす。 境界で押したときは `TimelineTools::press` を呼ばないので、いつも真になる。 `RulerTool` の `edge_allowed` も消す。 #388 が先に main に入ったら、改名後の `arm_edges` を同じようになくす |
| 残っている押しを終える処理 | 境界で押したときは `TimelineTools::cancel(.., CancelKind::Commit)` を呼ぶ。 境界でない所の押しは、今の `finish_lane_drag` のまま |
| 既存のテスト | Issue に挙げた 4 ファイルのテストを、期待値を変えずに通す |
| テストでの押し方 | 1 フレームは `frame_with` に複数のイベントを渡す。 フレームの分かれたクリックとドラッグは `panes.rs` の `drag_frame_by_frame` と同じく 1 フレームずつ進め、`run` を挟まない (0.8 秒を超えるとクリックと数えない) |
| テストの置き場所 | 画面のテストは新しい `crates/vox-app/src/app_tests/border_press.rs`、イベントの分け方の単体テストは `border_press.rs` の中 |

## Review Focus

- 1 フレームに押す・離す・もう一度押すが届く: 順のとおりに処理し、イベントを落とさない
- 送ったイベントが残っている間に新しい入力が来ない: 再描画を要求し、離すイベントが止まらない
- 押した後にフォーカスを失うイベントやキーが続く: 順を保って次のフレームに届く
- 境界から遠い所の 1 フレームの操作: イベントを分けない (今と同じフレームで終わる)
- 境界の上に浮いたウィンドウやメニューが重なる: 前面の部品が今までどおり押される

## Task 1: 境界の押しを境界だけのものにする

**Files:**
- Create: `crates/vox-app/src/border_press.rs`、`crates/vox-app/src/app_tests/border_press.rs`
- Modify: `crates/vox-app/src/main.rs` (モジュール)、`app.rs` (`show_central`)、`app/input.rs` (`Press` の腕)、`timeline.rs` (`arm_loop_edge`、`edge_allowed`)、`lower_pane.rs` と `side_pane.rs` (`tab_border`、`show_tab_row` の `border`)、`app_tests.rs` (モジュール)
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces (`border_press.rs`):**

```rust
/// 表示中の境界の範囲。 右ペイン、下段、トラック一覧の順。
pub type Borders = [Option<Rect>; 3];

/// 押した後のイベントを次のフレームに送る egui のプラグイン。
#[derive(Default)]
pub struct BorderPressPlugin { borders: Borders, deferred: Vec<Event> }
impl egui::Plugin for BorderPressPlugin { /* debug_name, input_hook */ }

/// 境界の範囲に受け止める部品を置き、プラグインに範囲を知らせる。 `show_central` の最後に呼ぶ。
pub fn show(ui: &egui::Ui, borders: Borders);

/// このフレームで渡すイベントと、次のフレームに送るイベントに分ける。
fn split_after_press(events: Vec<Event>, borders: &Borders) -> (Vec<Event>, Vec<Event>);
```

- `split_after_press` の規則: 左ボタンの押しのうち、後にポインターのイベント (`PointerMoved`、`PointerButton`) があり、押した位置か、その後のポインターの位置のどれかが境界の上 (両端を含む) にある、最初のものを探す。 あれば、その押しまでを渡し、残りをすべて順のまま送る。 なければ全部渡す
- `input_hook`: 送っておいたイベントを `input.events` の前に足してから `split_after_press` を呼ぶ。 残りがあれば `ctx.request_repaint()` を呼ぶ
- プラグインは `ctx.plugin_or_default::<BorderPressPlugin>()` で登録する。 ロックを持ったまま部品を置かない (egui は部品を置くときにプラグインをロックする)

- [ ] **Step 1: `split_after_press` の単体テストを書く** (境界は x 194〜200、y 0〜100 の 1 つ)
  - 境界で押して外へ動く: 押しまでと、残りに分かれる
  - x 193 で押して 194 へ動く: 分かれる。 193.9 まで: 分かれない
  - 境界だけの押し (後のイベントなし): 全部渡し、残りは空
  - 押す・離す・押す・動く: 2 回続けて呼ぶと、元の順のまま全部が渡る
  - 押した後の `WindowFocused(false)` とキー: 残りに順のまま入る
- [ ] **Step 2: 画面のテスト B1〜B10 を書く。** 値は Issue の受け入れ条件の「境界の位置」のとおり (線ちょうど 0 px、途中 3 px、内側の端 6 px、すぐ外 7 px など)。 「変わらない」は、再生位置、範囲選択、ループ範囲、選んだトラック、開始位置補正、表示の位置と拡大率、履歴の件数を 1 つの値にまとめて前後で比べる補助を作る。 再生位置は 5 秒、ループ範囲と範囲選択はある状態から始める
  - 送ったイベントが新しい入力なしで届くこと (`frame_with` の後に `harness.run()` だけで離した状態になる) と、境界の上にメニューを開いて項目を押せることも確かめる
- [ ] **Step 3: 直す前のコードで失敗することを確かめる。** `cargo test -p vox-app border_press`。 今の動きが変わるもの (B1〜B6) が、アサーションで失敗する
- [ ] **Step 4: 実装する。** `handle_input` の `Press` の腕は、`on_border` なら `TimelineTools::cancel` を呼んで `press` を呼ばず、そうでなければ今までどおりにする。 `inspector.press` と `press_scale_slider` の呼び出しは変えない (残っているスライダーの押しは範囲外)
- [ ] **Step 5: 文書を直す (B12)。**
  - `docs/spec.md` の `## 画面` のサイズ変更の項目の下に 1 項目: 「境界を押したときは、境界の操作だけが始まる。 下や近くにある時間目盛り、レーン、スクロールバー、ボタン、見出しは動かない」
  - `docs/tech-spec.md`: 右ペインの項目の近くに境界の押しの振り分け (受け止める部品、`input_hook`、残っている押しの扱い)。 `arm_loop_edge` の説明を直す
  - `docs/glossary.md`: 「ループ範囲の端」の行から `arm_loop_edge` を除き、`BorderPressPlugin` を足す
- [ ] **Step 6: 通ることを確かめる。** `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` がすべて成功し、既存のテストの期待値を変えていない
- [ ] **Step 7: コミットする。** `fix: パネルの境界を押したときに境界の操作だけを始める (#386)`
