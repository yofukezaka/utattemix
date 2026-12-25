# ループ範囲の画面 (f148) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ループ範囲を時間ルーラーとレーンに帯で見せ、時間ルーラーで両端をドラッグして直せるようにし、「再生」メニューの 2 つの項目を使えるようにする。

**Architecture:** 端の当たり判定・止まる所・帯の描画を、新しい `loop_band.rs` に置く。 端のドラッグは、時間ルーラーの既存の `RulerTool` (`EditTool`) の中で、押したときに端をつかんだかで分ける。 動かした後の範囲は、ポインターの位置から描画のたびに求め、離したときに 1 回だけ `Session::set_loop_range` に渡す。

**Tech Stack:** Rust、egui 0.38.0、vox-app だけ。 依存は増やさない。

**Spec:** [f148](../specs/2026-12-22-f148-loop-range-ui.md)、[design doc](../specs/2026-12-22-phase3-export-help-design.md) の合意要件 10〜12・14・26、Issue #278

## Global Constraints

- 帯の色は `#FF6FB5` の半透明で、始めと終わりに同じ色の縦線を引く。 ループ再生がオフの間は、帯も線も、オンのときの半分以下の濃さにする
- 時間ルーラーの順は、下から、背景、ループ範囲の帯、範囲選択の帯、目盛りと小節番号、再生位置の線。 レーンの順は、下から、背景、ループ範囲の帯、波形などの中身、範囲選択の帯、再生位置の線
- ボーカル編集の領域には描かない
- 端の近くのほかで始めたドラッグは、帯の上でも、今までどおり範囲選択になる。 動きが 4 px 未満なら再生位置を移す (`DRAG_THRESHOLD_PX`)
- 離すまで `Session` のループ範囲を変えない。 離したときに 1 回だけ変える。 ループ再生のオンとオフは変えない
- vox-core と vox-engine は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コミットメッセージは `<種別>: <要約>` の形で、要約は日本語

## Review Focus

- 端をドラッグしている間に、ホイールで拡大・縮小・スクロールする: 帯の端はポインターに付いたままで、離しても飛ばない
- 端が表示の外にあり、表示の端の近くを押す: 見えない端はつかまず、範囲選択になる
- トラック一覧の幅の境界と、x = 0 にある始めの線が重なる: 境界だけが動き、範囲は変わらない。 1 px 内側ではつかめる
- 端のドラッグ中に新規プロジェクトなどで範囲が消える、またはウィンドウがフォーカスを失う: 範囲を復活させず、次のドラッグにも残さない
- トラックを全部消して曲の長さが 0 になった後に端をドラッグする: 落ちず、終わりは動かない

どれも Task 1 のテストで確かめる。

## 「実装計画で決めること」への答え

| 項目 | 決定 |
| --- | --- |
| 端の当たり判定の幅 | 線から左右 5 px 以内 (5 px ちょうどを含む)。 線が見えている (x が 0 以上、表示幅以下) 端だけをつかめる |
| 押したときのずれ | 保って動かす。 押した瞬間に端が飛ばないようにするため。 端の x は 0 以上、表示幅以下に切り詰める (範囲選択のドラッグと同じ) |
| 濃さと太さ | 不透明度 (0〜255) は、オンの帯 48・線 230、オフの帯 20・線 90。 線の太さは 1.5 px |
| 描画の順への組み込み方 | `timeline::paint` で時間ルーラーの背景をはじめに塗る。 レーンの背景と区切り線の後、小節と拍の線の前に、ループ範囲の帯を時間ルーラーの上端からレーンの下端まで描く (範囲選択の帯と同じくレーンのない下の部分にも出る)。 範囲選択の帯と目盛りは今の所のまま。 背景が先になるので、範囲選択の帯が時間ルーラーでも見える |
| ドラッグの状態 | `RulerTool` が `Option<LoopEdgeDrag>` を持つ。 `on_press` で決め、離す・クリック・取り消しで `None` にする。 `None` のドラッグは今までの範囲選択 |
| 止まる所 | 始めは [0, min(終わり − 0.1, 曲の終わり)]、終わりは [始め + 0.1, 曲の終わり]。 下限が上限を 5e-10 秒より大きく超えたら動かない (浮動小数点数の誤差で、ちょうど 0.1 秒の所を落とさない) |
| テストの置き場所 | 計算は `loop_band.rs` の中、画面は `crates/vox-app/src/app_tests/loop_range.rs` (新規) |

---

### Task 1: ループ範囲の帯、端のドラッグ、メニュー、文書

変えるのは vox-app だけで、3 つの部分が同じ値を使うため 1 つのタスクにし、コミットを分ける。

**Files:**
- Create: `crates/vox-app/src/loop_band.rs`、`crates/vox-app/src/app_tests/loop_range.rs`
- Modify: `crates/vox-app/src/main.rs` (モジュールの宣言)、`theme.rs`、`timeline.rs`、`app.rs`、`app/input.rs`、`app/menu.rs`、`toolbar.rs`、`app_tests.rs`、`app_tests/menu.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md`

**Interfaces (Produces):**

```rust
// theme.rs
pub const LOOP_RANGE: Color32 = Color32::from_rgb(0xFF, 0x6F, 0xB5);

// loop_band.rs
pub const LOOP_EDGE_GRAB_PX: f64 = 5.0;
pub enum LoopEdge { Start, End }
/// つかめる端。 近い方、同じ距離なら終わり。
pub fn loop_edge_at(range: (Seconds, Seconds), vp: &TimeAxis, x: f64) -> Option<LoopEdge>;
/// `edge` を `time` へ動かした範囲。 止まる所に収める。 動ける所がなければ `range` のまま。
pub fn move_loop_edge(range: (Seconds, Seconds), edge: LoopEdge, time: Seconds, project_len: Seconds) -> (Seconds, Seconds);
pub struct LoopEdgeDrag { /* 押した時点の範囲、端、押した x から端の x までのずれ、ドラッグ中のポインターの x (Option) */ }
impl LoopEdgeDrag {
    /// 今の表示とポインターでの範囲。 ドラッグになる前は押した時点の範囲。
    pub fn range(&self, vp: &TimeAxis, project_len: Seconds) -> (Seconds, Seconds);
}
/// `area` は時間ルーラーの上端からレーンの下端まで。 見える部分の帯と、x が 0 以上・表示幅以下の端の線を描く。
pub fn paint_loop_band(painter: &egui::Painter, area: Rect, vp: &TimeAxis, range: (Seconds, Seconds), looping: bool);

// timeline.rs の TimelineTools
/// 次に押すとき、ループ範囲の端をつかんでよいか。 `press` の前に呼ぶ (`LaneTool::arm` と同じ形)。
pub fn arm_loop_edge(&mut self, allowed: bool);
/// 端をつかんでいるか (押してから離すまで)。
pub fn holds_loop_edge(&self) -> bool;
/// 描くループ範囲。 端のドラッグの最中は動かした範囲、ほかは `Session::loop_range`。
pub fn shown_loop_range(&self, session: &Session, vp: &TimeAxis, project_len: Seconds) -> Option<(Seconds, Seconds)>;

// toolbar.rs の ToolbarCommand に加える (「再生」メニューだけが返す)
LoopSelection, ClearLoopRange
```

`timeline::paint` は、描く範囲とループ再生のオン・オフを受け取る引数を加える。

**決まり:**
- 押した時点の範囲と `Session::loop_range` が違えば (新規などで消えた)、離しても何もせず、`shown_loop_range` は `Session` の値を返す
- 離した結果が押した時点の範囲と同じなら、`set_loop_range` を呼ばない
- `arm_loop_edge` には、パネルの境界を押していない (`!on_border`) を渡す
- カーソルは、ボタンを押していない間は、土台の層で、時間ルーラーの上で、パネルの境界の上でなく、`loop_edge_at` が `Some` のとき `ResizeHorizontal`。 端をつかんでいる間は、ポインターの位置によらず `ResizeHorizontal`
- `LoopSelection` は、`Session::loop_selection` が真のときだけ `selection.time` と `Session::set_selection` を `None` にする。 `ClearLoopRange` は `Session::set_loop_range(None)`

- [ ] **Step 1: 計算のテスト (`loop_band.rs`) を書き、スタブで RED を確かめる**

表示は開始 0 秒、100 px/秒、幅 1000 px。

| テスト | 入力 | 期待値 |
| --- | --- | --- |
| `u3_grab_width` | 範囲 (2, 4)、x = 194.9 / 195 / 205 / 205.1 / 395 / 300 | None / Start / Start / None / End / None |
| `u3_nearest_edge_and_tie` | 範囲 (2, 2.1) を 50 px/秒で表示 (線は 100 と 105)、x = 102 / 102.5 / 103 | Start / End / End |
| `hidden_edges_are_not_grabbed` | 開始 2 秒。 範囲 (1.98, 5) で x = 1、範囲 (2, 5) で x = 1。 範囲 (3, 12.02) で x = 999、範囲 (3, 12) で x = 999 | None / Start / None / End |
| `u4_start_stops` | 範囲 (1, 3)、曲 10 秒。 時刻 −1 / 0 / 2.5 / 2.9 / 2.95 / 5 | 始めが 0 / 0 / 2.5 / 2.9 / 2.9 / 2.9、終わりは 3 |
| `u4_end_stops` | 範囲 (1, 3)、曲 10 秒。 時刻 0 / 1.1 / 1.05 / 9.99 / 10 / 11 | 終わりが 1.1 / 1.1 / 1.1 / 9.99 / 10 / 10、始めは 1 |
| `u4_song_end_before_the_range_end` | 範囲 (1, 5)、曲 3 秒。 始めを 4 へ、終わりを 4.5 へ | (3, 5) / (1, 3) |
| `u4_no_room_does_not_move` | 曲 3 秒。 範囲 (2.95, 5) の終わりを 4 へ、範囲 (2.9, 5) の終わりを 4 へ、範囲 (4, 5) の終わりを 2 へ、範囲 (4, 5) の始めを 4.5 へ | (2.95, 5) / (2.9, 3) / (4, 5) / (3, 5) |
| `rounding_keeps_exactly_a_tenth` | 曲 0.3 秒、範囲 (0.2, 1) の終わりを 1 へ | (0.2, 0.3) |
| `empty_project` | 曲 0 秒、範囲 (1, 2) の終わりを 0.5 へ、始めを 0.5 へ | (1, 2) / (0, 2) |

比較は 1e-9 の許容差でよい。

- [ ] **Step 2: 計算を実装して GREEN にし、コミットする** (`feat: ループ範囲の端の当たり判定と止まる所を加える`)

- [ ] **Step 3: 帯の画面のテスト (`app_tests/loop_range.rs`) を書き、RED を確かめる**

範囲は `session_mut().set_loop_range` で決め、描かれた `Shape` の位置・色・並びの順で確かめる。 色は `Color32::from_rgba_unmultiplied(0xFF, 0x6F, 0xB5, 48 / 230 / 20 / 90)` を literal で書く。

- `u1`: 範囲 (1, 3) で、帯が x 100〜300、線が 100 と 300 にあり、時間ルーラーの上端からレーンの下端まで届く。 ループ再生オンとオフの色。 範囲がなければ帯も線もない。 ボーカル編集の領域と重ならない
- `u1` の拡大・スクロールと、端が表示の左端・右端ちょうどのとき (線が出る)、1 px 外のとき (帯だけが見える部分に出て、線は出ない)、範囲の全体が表示の外のとき (何も出ない)
- `u2`: 範囲選択 (2, 4) とループ範囲 (1, 3) があるとき、`shapes()` の順が、時間ルーラーの背景 < ループの帯 < 範囲選択の帯 < 目盛りと小節番号 < 再生位置の線、かつ、レーンの背景 < ループの帯 < 小節と拍の線 < 波形 < 範囲選択の帯

- [ ] **Step 4: 帯の描画を実装して GREEN にし、コミットする** (`feat: ループ範囲を時間ルーラーとレーンに帯で表示する`)

既存のテストで描画の順か図形の数を数えているものが落ちたら、f148 の「以前の feature からの意図した変更」に当たるかを確かめてから直し、報告に書く。

- [ ] **Step 5: ドラッグとカーソルの画面のテストを書き、RED を確かめる**

- `u3`: 時間ルーラーの上の段と下の段のそれぞれで、端の上のカーソルが `ResizeHorizontal`、5 px を超えて離れると `Default`。 レーンの上では変わらない。 端を 100 px 動かすとその端だけが 1 秒動き、範囲選択はできない。 線から 3 px ずれた所を押しても、動いた量は 100 px ぶん
- `u3`: 端の上で押して 3 px 動かして離すと、範囲は変わらず再生位置が押した所へ移る。 4 px 動かすと端が 0.04 秒動き、再生位置は変わらない
- `u3`: 帯の中 (端から離れた所) のドラッグは範囲選択になり、ループ範囲は変わらない
- `u4`: 始めの線を終わりの右へ動かすと、終わりの 0.1 秒前で止まる。 1 秒の曲で終わりを右へ動かすと 1.0 秒で止まる。 範囲 (0.5, 3) の 1 秒の曲で始めを動かしても、終わりは 3 のまま
- `u4`: 押してから離すまで `session().loop_range()` は元の値で、描かれた帯だけが動く。 離すと変わる。 再生中 (`with_audio`) に行っても `is_playing()` は真のままで、ループ再生のオン・オフも変わらない (オンとオフの両方で確かめる)
- `u4`: ドラッグの途中で `WindowFocused(false)` を受けると、範囲は元のままで、帯も元の所に戻る。 その後のドラッグは普通に動く
- Review Focus の 5 件 (拡大・スクロール、見えない端、境界との重なり、途中での新規プロジェクト、長さ 0)

- [ ] **Step 6: ドラッグとカーソルを実装して GREEN にし、コミットする** (`feat: ループ範囲の両端を時間ルーラーでドラッグして直せるようにする`)

- [ ] **Step 7: メニューのテストを書き、RED を確かめる**

- `m2_playback_menu_items`: 項目に `ループ範囲を消す` が `選択範囲をループ範囲にする` のすぐ下に加わり、区切り線は `ループ範囲を消す` と `比較して聴く` の間になる。 起動直後は 2 つとも無効。 `m7` の `DISABLED_ITEMS` から `選択範囲をループ範囲にする` を除く (条件で決まる項目になるため)
- `u5`: 範囲選択 (0.25, 0.75) で項目を押すと、ループ範囲が (0.25, 0.75)、ループ再生がオン (ツールバーのボタンの見た目も)、範囲選択が `None`、帯が出る。 続けて再生すると、消した選択範囲ではなくループ範囲に従う
- `u6`: 1 秒の曲。 範囲選択がない / (0.5, 0.59) / (1.5, 2) / (0.91, 2) は無効。 (0.9, 2) と (0.5, 0.6) は有効で、(0.9, 2) を押すとループ範囲が (0.9, 1.0) になる
- `u7`: 再生中に `ループ範囲を消す` を押すと、範囲と帯が消え、再生は続き、ループ再生は変わらない (オンとオフの両方)。 範囲がなければ無効

- [ ] **Step 8: メニューを実装して GREEN にし、コミットする** (`feat: 選択範囲をループ範囲にする項目とループ範囲を消す項目を使えるようにする`)

- [ ] **Step 9: 文書を直してコミットする** (`docs: ループ範囲の帯と操作を文書に加える`)

- `docs/spec.md`: 「f148 で作る」の記述を、帯の見え方 (場所、色、オフのときの薄さ)、端のドラッグ (つかめる幅、4 px 未満のクリック、止まる所、曲が短くなったとき、離したときに反映、フォーカスを失うと取りやめ)、メニューの 2 項目と選べる条件の記述に替える。 範囲選択の帯が時間ルーラーにも出ることを書く
- `docs/tech-spec.md`: 時間ルーラーとレーンの描画の順、時間ルーラーで押した場所の見分け (`RulerTool` と `LoopEdgeDrag`)、離すまで `Session` を変えないこと。 「f148 で作る」に当たる記述があれば直す
- `docs/glossary.md`: 「ループ範囲の帯」と「ループ範囲の端」を加え、ループ範囲の行の「帯とメニューは f148」を直す
- `README.md` の開発状況の行: ループ範囲を加える
- 直した後に `grep -rn "f148" docs/spec.md docs/tech-spec.md docs/glossary.md` で、未実装として書いた記述が残っていないことを確かめる

- [ ] **Step 10: 全体の検査**

`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` がすべて通る (`FAILED` なし)。
