# 範囲選択のドラッグ中の表示と両端のドラッグ Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 時間ルーラーで選んでいる範囲をドラッグの間も帯と縦線で見せ、できた範囲選択の両端をつかんで直せるようにする (Issue #388)。

**Architecture:** 押してから離すまでの状態を `SelectionDrag` (動かない側の時刻と、動かす側のポインターの x) に持ち、描く範囲と離したときの値を、同じ計算 (`resolve_gesture` のドラッグの分岐) から求める。 `RulerTool` は、押した時点でループ範囲の端・範囲選択の端・新しい範囲選択のどれかを決める。 範囲選択の値は離したときに 1 回だけ変える。

**Tech Stack:** Rust、egui 0.38 (既存)。 依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-25-f180-selection-band-drag.md` (U1〜U13)。 挙動の正本は design doc `docs/superpowers/specs/2026-12-25-selection-band-drag-design.md` の `## 設計`。

## Global Constraints

- vox-app だけを変える。 vox-core、`Cargo.toml`、`README.md`、過去の design doc / feature doc は変えない
- 帯の色は今と同じ `#FF9F45`・不透明度 40。 縦線は同じ色で不透明度 230、太さ 1.5 px、時間ルーラーの 2 段の中だけ。 ドラッグ中だけ出す
- 時間ルーラーの重なりは、下から、背景、ループ範囲の帯と線、範囲選択の帯、範囲選択の縦線、目盛りと小節番号、再生位置の線
- つかめる距離は左右 5 px (ちょうどを含む)。 ドラッグになる距離は 4 px (ちょうどを含む)。 近い方、同じ距離なら終わり。 ループ範囲の端が 5 px 以内にあれば、近さとループ再生のオン・オフによらずループ範囲の端
- カーソルは `CursorIcon::ResizeHorizontal`
- ドラッグの間、範囲選択の値 (`SelectionState::time` と `Session` の選択) を変えない。 離したときに 1 回だけ変え、再生位置と再生は変えない
- パネルの境界を押したときに始まる新しい範囲選択のドラッグ (#386) と、ループ再生がオンのときのループ範囲への反映 (別の設計) には手を付けない
- 既存のテストで変えてよいのは、feature doc の `### 以前の feature からの意図した変更` の 2 件だけ。 ほかが落ちたら、直さずに報告する
- テストの期待値は literal で書き、本番の関数で計算しない。 境界は両側の値で確かめる。 名前は英語、コメントは日本語

## Review Focus

1. 押す・動かす・離すが 1 フレームにまとまって届く。 端のドラッグでも新しいドラッグでも、離した位置の範囲になる
2. 表示倍率で、ポインターの x が整数にならない (0.8 px 刻みなど)。 押した位置に戻せば、長さ 0 で消える、または元の範囲のまま残る
3. 端のドラッグ中にポインターが時間ルーラーの外 (レーンの上、表示の右の外) へ出る。 帯と線は付いて動き、表示の端で止まる
4. 端のドラッグの途中で「先頭へ」などで範囲選択が消える。 離しても復活しない
5. 縮小して 2 つの端がほぼ同じ x にある範囲選択。 端をつかんでも壊れず、始め ≦ 終わりを保つ

## 実装計画で決めること (feature doc) への答え

| 項目 | 答え |
| --- | --- |
| 誤差の値 | ポインターの x との比較に `POINTER_TOLERANCE_PX = 1e-3` を使う。 x が 2048〜4096 px のとき `f32` の丸めは 1 回 1.2e-4 px で、押す・離すの 2 回の換算を足しても 1e-3 px に届かない。 物理 px の最小の動き (倍率 5 倍でも 0.2 px) よりずっと小さい。 `loop_band.rs` の 1e-6 px では足りないが、ループ範囲の動きは変えないので、ループ範囲の判定は 1e-6 のままにする。 表示の端ちょうどの判定は `f64` だけの計算なので、どちらも 1e-6 とする |
| 状態の持ち方と `resolve_gesture` | `SelectionDrag` に持つ。 `resolve_gesture` のドラッグの分岐は残し、`Gesture::Drag { fixed: Seconds, to: f64 }` に変える。 描画と離したときの両方が使う |
| `loop_band.rs` との共有 | 端の種類、線の位置、当たり判定を新しい `range_edge.rs` に移して共有する。 止まる所と描画は共有しない |
| `paint` に渡す形 | `Option<ShownSelection>` (描く範囲と、ドラッグ中か) |
| 元の位置に戻したとき | 動かす側の x が、つかんだ端の元の時刻の x と `POINTER_TOLERANCE_PX` 以内なら、押した時点の `TimeSelection` をそのまま返す。 長さ 0 の判定を先にする (2 つの端が同じ x に見えるときは消える) |
| 具体値とテストの置き場所 | Task 1 の表。 画面のテストは `app_tests/selection_band.rs`、計算の単体テストは `selection_band.rs` と `interaction.rs` |

---

### Task 1: 範囲選択のドラッグの表示と端のドラッグ

**Files:**
- Create: `crates/vox-app/src/range_edge.rs` (範囲の端の種類、線の位置、当たり判定)
- Create: `crates/vox-app/src/selection_band.rs` (`SelectionDrag`、`ShownSelection`、帯と縦線の描画)
- Create: `crates/vox-app/src/app_tests/selection_band.rs`
- Modify: `crates/vox-app/src/loop_band.rs`、`interaction.rs`、`timeline.rs`、`app.rs`、`app/input.rs`、`app_tests.rs` (`mod` の行)、`app_tests/loop_range.rs`、モジュール宣言のあるファイル
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces:**

```rust
// range_edge.rs
pub const EDGE_GRAB_PX: f64 = 5.0; // loop_band.rs の LOOP_EDGE_GRAB_PX を移して改名
pub enum RangeEdge { Start, End }  // derive は LoopEdge と同じ
/// 表示の中 (両端ちょうどを含む。 誤差 1e-6 px) にある端の x。 loop_band.rs から移す
pub fn edge_line_x(vp: &TimeAxis, time: Seconds) -> Option<f64>;
/// 今の loop_edge_at の中身。 距離の比較で許す誤差を tolerance で受ける
pub fn edge_at(range: (Seconds, Seconds), vp: &TimeAxis, x: f64, tolerance: f64) -> Option<RangeEdge>;

// loop_band.rs (単体テストは変えない)
pub type LoopEdge = RangeEdge;
pub fn loop_edge_at(range, vp, x) -> Option<LoopEdge>; // edge_at(.., 1e-6)

// interaction.rs
pub const POINTER_TOLERANCE_PX: f64 = 1e-3;
pub enum Gesture { Click(f64), Drag { fixed: Seconds, to: f64 } } // to は動かす側の x (切り詰める前)

// selection_band.rs
pub fn selection_edge_at(selection: TimeSelection, vp: &TimeAxis, x: f64) -> Option<RangeEdge>;
pub struct SelectionDrag { /* 非公開 */ }
impl SelectionDrag {
    /// 端をつかむ。 つかめる端がなければ None
    pub fn press_edge(selection: TimeSelection, vp: &TimeAxis, x: f64) -> Option<Self>;
    /// 新しく選ぶ。 動かない側は、今の表示での x の時刻
    pub fn press_new(vp: &TimeAxis, x: f64) -> Self;
    pub fn move_to(&mut self, x: f64);
    pub fn holds_edge(&self) -> bool;
    /// current は今の範囲選択。 離したときの結果。 端のドラッグで current が押した時点と違えば TimelineEdit::None
    pub fn release(&self, current: Option<TimeSelection>, vp: &TimeAxis) -> TimelineEdit;
    /// 今描くもの。 ドラッグになる前と、端のドラッグで current が押した時点と違うときは、current をそのまま (dragging: false)
    pub fn shown(&self, current: Option<TimeSelection>, vp: &TimeAxis) -> Option<ShownSelection>;
}
pub struct ShownSelection { pub range: TimeSelection, pub dragging: bool } // 長さ 0 のドラッグ中は始め = 終わり = 動かない側
/// 帯と、dragging なら時間ルーラーの中の縦線
pub fn paint_selection_band(painter: &egui::Painter, ruler: Rect, lanes: Rect, vp: &TimeAxis, shown: &ShownSelection);

// timeline.rs の TimelineTools
pub fn arm_edges(&mut self, allowed: bool);   // arm_loop_edge を改名
pub fn holds_edge(&self) -> bool;             // holds_loop_edge を改名。 ループ範囲か範囲選択の端
pub fn shown_selection(&self, current: Option<TimeSelection>, vp: &TimeAxis) -> Option<ShownSelection>;
// timeline::paint の time_selection: Option<&TimeSelection> は selection: Option<ShownSelection> にする
```

**決めたこと:**
- `resolve_gesture(Ruler, Drag { fixed, to })`: `to` を 0 以上、表示幅以下に切り詰めた x と、`fixed` の x (切り詰めない) の差が `POINTER_TOLERANCE_PX` 以下なら `ClearSelection`。 ほかは 2 つの時刻の早い方を始めにした `Select`。 クリックとレーンの分岐は変えない
- 端のドラッグの `to` は、ポインターの x + (押した時点の端の x − 押した x)。 `Select` になったうえで、切り詰めた x がつかんだ端の元の時刻の x と `POINTER_TOLERANCE_PX` 以内なら、押した時点の `TimeSelection` をそのまま `Select` にする
- `RulerTool` は、押した操作を 1 つの enum (ループ範囲の端 / 範囲選択) の `Option` で持つ。 押したとき、`edge_allowed` ならループ範囲の端、範囲選択の端の順に試し、どれでもなければ (`edge_allowed` が偽のときも) `press_new`。 クリック、離す、取り消しで空にする
- `input.rs` の `over_loop_edge` は `over_ruler_edge` に改め、同じ条件 (時間ルーラーの上、土台の層、パネルの境界でない) でループ範囲か範囲選択の端を見る
- `SELECTION_FILL` は `selection_band.rs` へ移す

- [ ] **Step 1: スタブを置く。** 上の型と関数を、既定値を返す形で足し、コンパイルが通るようにする

- [ ] **Step 2: 計算の単体テストを書く**

`interaction.rs` の既存のドラッグのテストは、`from: x` を `fixed: Seconds(その x の時刻)` に直すだけで、期待値は変えない (表示開始 0、100 px/秒。 `selection_uses_viewport_start` は表示開始 2 秒で `fixed: Seconds(3.0)`)。 足すテスト (`fixed` 3.0 秒、100 px/秒):

| `to` | 期待値 |
| --- | --- |
| 300.0005、299.9995 | `ClearSelection` |
| 300.01 | `Select(3.0, 3.0001)` (誤差 1e-9) |
| 299.99 | `Select(2.9999, 3.0)` (誤差 1e-9) |

`fixed` が表示の左の外 (表示開始 5 秒、`fixed` 3.0、`to` 0) は `Select(3.0, 5.0)` で、消えない。

`selection_band.rs` (表示は開始 0、100 px/秒、幅 1000):
- `selection_edge_at`: 範囲 (2, 4) で、x = 194.9 は `None`、195.0・194.9995・205.0・205.0005 は `Start`、205.1 は `None`、395.0 は `End`。 50 px/秒の範囲 (2.0, 2.1) で、102.0 は `Start`、102.5・103.0 は `End`。 表示開始 2 秒で、始め 1.98 は x = 1 で `None`、2.0 は `Start`。 終わり 12.02 は x = 999 で `None`、12.0 は `End`
- 端を x = 201.3 (`f32` から直した値) でつかみ、500 へ動かして 201.3 に戻すと、`release` が押した時点の値とビット単位で同じ `Select` を返す。 範囲は `(Seconds(2.013_456_789), Seconds(4.1))` のような、2 進数で割り切れない値にする
- 0.5 px/秒で、範囲 (2.0, 2.0001) の端をつかみ、10 px 右へ動かすと、始め 2.0、終わり 22.0001 (誤差 1e-9)。 元の位置に戻すと `ClearSelection`
- 端のドラッグで `current` が `None`、または別の範囲なら、`release` は `TimelineEdit::None`、`shown` は `current` のまま (`dragging: false`)

- [ ] **Step 3: 画面のテストを書く** (`app_tests/selection_band.rs`)

拡大率 100 px/秒、表示幅 1000 px、表示開始 0、長さ 20 秒。 補助 `assert_selection_drawn(band: Option<(f32, f32)>, lines: &[f32])` は、帯が時間ルーラーの上端からレーンの下端まで、縦線が時間ルーラーの上端から下端まで (レーンには出ない)、色・不透明度・太さが Global Constraints のとおりであることを確かめる。 `loop_range.rs` の `assert_loop_drawn` と同じ作りにする。 `loop_fixture`・`one_second_fixture`・`ruler_at`・`put_loop_range` などは `pub(super)` にして使ってよい。 「範囲」は `app().selection()`、表の (a, b) は秒、`→` は動かす順で、離すまでは範囲が変わらないことも確かめる。

| ID | 操作と期待 |
| --- | --- |
| U1・U2 | ループ再生のオン・オフの両方で。 範囲 (6, 8) を作る。 200 で押す・203: 帯 (600, 800)、線なし。 204: 帯 (200, 204)、線 200・204。 500: (200, 500)、線も。 100: (100, 200)、線も。 200: 帯なし、線 200・200、範囲は (6, 8) のまま。 離す: 範囲なし、帯なし、線なし。 別に 200 → 500 で離す: 帯 (200, 500)、線なし |
| U2 の表示の端 | 200 で押して 500 へ動かし、Shift+ホイールで 1 秒ずつスクロール: 表示開始 2 秒で線 0・500、3 秒で帯 (0, 500)・線 500 だけ。 表示開始 2 秒で 900 を押して 500 へ動かし、戻す: 1 秒で線 500・1000、0 秒で帯 (500, 1000)・線 500 だけ。 500 で押して 1000: 線 500・1000。 1200 (表示の右の外): 帯 (500, 1000)、線 500・1000 |
| U3 のカーソル | 範囲 (2, 4)、2 段とも: 200・195・205・400 は左右の矢印、194・206・194.9・300 は `Default`。 レーンの上の 200 は `Default` |
| U3 のドラッグ | 範囲 (2, 4)、2 段とも: 203 → 303 で (3, 4)。 続けて 397 → 497 で (3, 5)。 途中の帯と線は動かした範囲。 再生位置は 0 のまま。 つかんだままレーンの上 (600) へ動かすとカーソルは左右の矢印のまま、離すと `Default`。 新しく選ぶドラッグ (100 で押す) が端の上 (400) を通ってもカーソルは `Default` |
| U3 の隠れた所 | 範囲選択の端を、浮いたウィンドウかメニューで隠れた位置に置く。 その位置が土台の層でないことを `panels::is_base_layer_at` で確かめたうえで、カーソルが左右の矢印にならず、ドラッグしても範囲が変わらない。 表示開始 1 秒で始め 0.98 秒は x = 1 でつかめず (新しい範囲選択になる)、1.0 秒はつかめる。 右も同じ (終わり 11.02 秒と 11.0 秒、x = 999) |
| U4 | ループ再生のオン・オフの両方で。 範囲 (2, 4)、ループ範囲 (2.06, 6): 201 → 301 でループ範囲 (3.06, 6)、範囲は (2, 4) のまま、途中でオレンジの線なし・帯 (200, 400)。 ループ範囲 (2.061, 6): 201 → 301 で範囲 (3, 4)、ループ範囲は変わらない |
| U5 | 範囲 (2, 4) の始めを 200 から、500 → (4, 5)、399 → (3.99, 4)、401 → (4, 4.01)、400 → 範囲なし。 終わりを 400 から 100 → (1, 2)。 203 で押して 403 → 範囲なし。 203 で押し 303 へ動かし、`lines(-4.0, CTRL)` (ちょうど 2 倍) の後に 500 で離す → 範囲なし (4 秒の線は x = 497)。 1 秒の曲で範囲 (0.5, 0.8) の終わりを 80 から、100 → 1.0、101 → 1.01、300 → 3.0 |
| U6 | `FakeOutput` と `load_numbered`。 (a) 範囲 (0.25, 0.75) で再生し、始めを 25 → 50 へ動かす: 離す前は範囲 (0.25, 0.75)、離すと (0.5, 0.75)。 再生は続き、読んだ値は離す前から途切れず 1/65536 ずつ増える。 止めて再生し直すと、最初の値は 0.3662261962890625 (フレーム 24000)。 (b) 端のドラッグの途中で `session_mut().play()`: 最初の値は 0.1831207275390625 (フレーム 12000)、離しても再生は続く。 (c) 再生中に新しく選ぶドラッグ (範囲の端から 5 px より離れた所から): (a) と同じく離すまで変わらず、再生は途切れない。 (a) と (c) は、ループ再生がオンでも、離した後の範囲と帯が同じ |
| U7 | 新しく選ぶ: 200 で押し 400 へ、1 秒スクロール、離す → (2, 5)。 3 秒スクロールして離す → (2, 7)、途中の帯は (0, 400)、線は 400 だけ。 200 で押し 203 へ動かし、そこで `lines(-4.0, CTRL)`、403 で離す → (2, 3.03)。 端: 範囲 (2, 6) の始めを 200 → 300、1 秒スクロール、離す → (4, 6)。 縮小 `lines(4.0, CTRL)` でも動かない側が元の値のまま。 範囲 (2, 4) の始めを 200 → 350、1 秒スクロールだけで帯 (300, 350)、離す → (4, 4.5) |
| U8 | 範囲 (2, 4)。 200 で押し 203.9: 帯 (200, 400)、線なし。 離す → 再生位置 2.0、範囲なし。 200 → 204 で離す → (2.04, 4)、再生位置は動かない |
| U9 | 前の範囲がある場合 (端のドラッグと新しいドラッグ) とない場合 (新しいドラッグ) で、フォーカスを失う・閉じる要求・離さずに次の押下 (レーンと時間ルーラー) のそれぞれ: 帯は前の範囲 (なければなし)、線なし、範囲は前のまま。 フォーカスを失った後に動かして離しても変わらず、次のドラッグは普通に働く。 閉じる要求は、保存の確認が出て閉じない状態で確かめる |
| U10 | 範囲 (0, 2)。 x = 0 の上はカーソルが左右の矢印。 0 で押し、同じフレームで 100 へ動かして離す: トラック一覧の幅 +100、範囲は (1, 2) にならない (`assert_ne!`。 #386 の後も成り立つ形)。 1 → 101 で (1, 2)。 右ペインを出し、範囲 (8, 10): x = 1000 は境界の上であることを確かめ、1000 → 900 で (8, 9) にならない。 範囲を戻し、999 → 899 で (8, 9) |
| U11 | `lines(-1.0, CTRL)` の後に作った範囲を覚え、始めの線から 2 px の所で押し、100 px 動かして戻して離す: 覚えた値と `==`。 端のドラッグの途中で、範囲を消す (`run_toolbar_command(ToStart)`)・別の範囲に替える (`selection.time` に直接入れる): 帯は今の範囲、線なし、離しても変わらない。 端と新しいドラッグの途中で新規プロジェクト (`reset_for_replacement` を通る経路): 離しても範囲なし |
| U12 | テンポ 120、ループ範囲 (1, 3) で、200 → 400 のドラッグ中: ループの帯と線 < 範囲選択の帯 < 縦線 < 目盛り・小節番号 < 再生位置の線。 `loop_range.rs` の U2 と同じ調べ方 |
| Review Focus 1 | 押す・動かす・離すを `frame_with` 1 回で届ける。 端 200 → 300 で (3, 4)、新しい 500 → 700 で (5, 7) |
| Review Focus 2 | 始めを 200.8 で押し 400.8 で離すと範囲なし。 新しく 500.8 で押し、600 を経て 500.8 で離すと範囲なし |

- [ ] **Step 4: 失敗を確かめる。** `cargo test -p vox-app selection_band` と `cargo test -p vox-app interaction`。 新しい動きのテストがアサーションで落ちる (今も成り立つテストは、実装後に変異で確かめる)

- [ ] **Step 5: 実装して、テストを通す**

- [ ] **Step 6: 既存のテストを直す。** `app_tests/loop_range.rs` の `u6_the_selection_item_is_disabled_without_a_long_enough_selection_inside_the_song` は、各ドラッグの前に、端から離れた所のクリックで範囲選択を消す。 最後の、曲の終わりをまたぐドラッグの前でも消す。 期待値は変えない

- [ ] **Step 7: 文書を直す**
- `docs/spec.md`: `## 波形とタイムライン` に「範囲選択の表示と操作」の項目を足す (ドラッグ中の帯と縦線、端のつかみ方とループ範囲の優先、入れ替わりと長さ 0、離したときだけ変わること、途中の拡大・スクロール、4 px 未満はクリック、取りやめ、境界)。 「ループ範囲の表示と操作」の重なりの順に縦線を足し、「端の近くのほかで始めたドラッグは…範囲選択になる」に、範囲選択の端の近くではその端が動くことを足す
- `docs/tech-spec.md`: `SelectionState` の項目の `timeline::paint` に渡す値。 「ループ範囲の画面」の描く順、押した場所の見分け、カーソルを、改めた名前と範囲選択の端に合わせる。 範囲選択のドラッグの状態、計算、誤差の値、反映の決まりを足す
- `docs/glossary.md`: 「範囲選択」に、離したときに変わることと端の操作。 「範囲選択の帯」「範囲選択の端」の行を足す。 「ループ範囲の端」の行の、改めた名前を直す

- [ ] **Step 8: 検査してコミットする。** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` がすべて通る。 コミットメッセージは `feat: 範囲選択の帯をドラッグの間も見せ、両端をつかんで直せるようにする (#388)`
