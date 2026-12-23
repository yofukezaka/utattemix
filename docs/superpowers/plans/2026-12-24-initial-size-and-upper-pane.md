# 初回の大きさと、上段の高さを保つ規則 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 初回のウィンドウを 1280x720 (収まらなければ最大化) で開き、ウィンドウの高さを変えたときは上段の高さを保って下段を伸び縮みさせる (#339)。

**Architecture:** `lower_pane.rs` の `LowerPaneHeight` を、上段の元の高さを持つ `UpperPaneHeight` に置き換える。 画面の高さは、元の高さと列の高さから毎回求め、元の高さは書き換えない。 ウィンドウの位置と最大化は、新しいモジュール `window_placement` に、計算だけの関数と、ウィンドウに当てる `place_first_window` を分けて置く。

**Tech Stack:** Rust、eframe / egui / egui-winit 0.38.0、winit 0.30.13、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-23-f173-initial-size-and-upper-pane.md` (W・H・C・D の検証項目)、`docs/superpowers/specs/2026-12-23-window-layout-memory-design.md` (規則と数値の正本)

## Global Constraints

- 規則と数値は design doc の `### 初回の大きさと最大化` と `### 上段の高さの規則` を正とする。 変えたくなったら、変えずに報告する
- egui 系の版は 0.38.0 のまま上げない (`Cargo.lock`)。 `egui-winit` は `default-features = false` で加え、`winit` は直接の依存に加えない
- 変えないもの: トラック一覧と右ペインの幅の扱い、ウィンドウの題・アイコン・描画の方式、下段のタブ、境界をつかむ場所とカーソル、ドラッグの 4 px の閾値、取り消したときにその時点の高さのまま終えること
- 配置は何も保存しない (f174 の範囲)
- 上段の波形・音符・拍の線の描画と、vox-app 以外のクレートには触らない (別の作業の範囲)
- テストの期待値は literal で書く。 境界は両側の値で確かめる
- 個人のパスや環境の情報を、コード・文書・コミットに書かない
- コミットメッセージは `<種別>: <日本語の要約> (#339)`

## 決めたこと (feature doc の `## 実装計画で決めること`)

- 型 `UpperPaneHeight` は `crates/vox-app/src/lower_pane.rs` に置く。 口は Task 1 の Interfaces のとおり
- `place_first_window` は新しい `crates/vox-app/src/window_placement.rs` に置き、`main.rs` の `run_native` のクロージャーで、`VoxApp::new` の前に呼ぶ。 f174 は、この呼び出しを条件で囲む
- 最大化の判定と位置の計算は、モニターの左上・大きさ (ピクセル)・表示倍率と、枠を含む窓の大きさ (ピクセル) を受け取る関数にする
- 位置の計算は、余り (モニターの大きさ − 下端の 48 × 倍率 − 窓の大きさ) の半分を、0 以上にしてから切り捨て、モニターの左上に足す
- 枠の大きさは、判定では定数 (16 と 40) を使い、位置の計算では実際の窓 (`outer_size`) を使う
- 4:6 の式: 下段 = 列 × 6 ÷ 10、上段 = (列 − 下段) を 120 以上にしたもの。 今の `LOWER_PANE_DEFAULT_TENTHS` をそのまま使う
- 最初の描画の大きさ: 2026-12-24 に、使い捨てのプログラム (eframe・egui-winit 0.38.0、100%、3440x1440) で測った。 アプリを作るときに最大化すると、ウィンドウが隠れている間の最初の描画から、最大化した大きさ (3440x1369) で描かれた。 解除すると、先に決めた位置と 1280x720 に戻った。 4:6 を決めるのを待つ処理は入れない
- `calibrate` は、上段の元の高さを、今の上段の高さに窓の高さの変化を足した値にして、窓も同じだけ高くする。 下段の高さは今と同じになる
- ウィンドウの高さを直接変えるテストは、確かめる目的を見て分ける。 下段の高さが前と同じであることを前提にしているものは、`calibrate` と同じ口で前の配置を保つ。 高さの変化そのものを確かめるものは、新しい規則の値にする
- 本番で使わない `preferred` と `set_preferred` には、`#[cfg_attr(not(test), expect(dead_code, reason = "..."))]` を付ける (f174 が使う。 使い始めると警告で外し忘れに気付ける)

## Review Focus

- 押しただけ・3 px の動きで、縮んでいる上段の元の高さを失わないこと
- ウィンドウを狭くして 240 px 未満を通り、広げ直しても元の高さに戻ること
- 左上の座標が負のモニター (主モニターの左や上) で、位置がそのモニターの中に入ること
- モニターの大きさが 0 と報告されるときや、取れないときに、panic せず、位置を変えないこと
- 表示倍率が 125% や 150% で、48 と判定の大きさに倍率が正しく効くこと

---

### Task 1: 上段の元の高さを保つ規則

**Files:**
- Modify: `crates/vox-app/src/lower_pane.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/input.rs`
- Test: `lower_pane.rs` の `tests`、`crates/vox-app/src/app_tests.rs` (`calibrate`)、`app_tests/layout_and_hints.rs`、`app_tests/panes.rs`、ほか `set_size` を呼ぶテスト

**Interfaces:**
- Produces (`lower_pane.rs`。 `LowerPaneHeight` は消す):
  - `pub struct UpperPaneHeight` (`new()`、`Default`)
  - `pub fn resolve(&mut self, column_height: f32) -> f32`: 描画のときに呼び、画面の上段の高さを返す。 元の高さがなく、列が 240 px 以上なら 4:6 で決める。 決まっている値は書き換えない
  - `pub fn shown(&self, column_height: f32) -> Option<f32>`: 何も書き換えずに、画面の上段の高さを返す。 列が 240 px 未満なら半分。 240 px 以上で元の高さがなければ `None`
  - `pub fn set_dragged(&mut self, height: f32, column_height: f32)`: 上段の高さを受け取り、上段も下段も 120 px 以上になるように切り詰めて、元の高さにする。 列が 240 px 未満なら何もしない
  - `pub fn preferred(&self) -> Option<f32>`、`pub fn set_preferred(&mut self, height: f32)` (120 未満は 120。 上限は切り詰めない)
- `VoxApp` のフィールドは `upper_height: UpperPaneHeight`。 テスト用に、元の高さを読む・与える口を `#[cfg(test)]` で足す

- [ ] **Step 1: 失敗するテストを書く** — `lower_pane.rs` の単体テスト (値は上段の高さ)

```rust
// h1_default_is_four_tenths: 列 1000 → 400、705 → 282、800 → 320
// h1_default_keeps_the_upper_pane_at_120: 列 240・299・300 → 120、301 → 120.4 (1e-3 以内)
// h1_the_default_is_decided_once: 1000 で決めた後、2000 でも 400
// h2_a_small_column_does_not_decide: 239 → 119.5 で preferred() は None、続けて 240 → 120 で Some(120)
//   別の入力: 200 → 100 で None、続けて 800 → 320
// h3_only_the_lower_pane_changes: 元 300。 列 800・600・421 (下段 121)・420 (下段 120) のどれも 300
// h4_the_upper_pane_shrinks_and_returns: 元 300。 列 419 → 299、400 → 280、300 → 180、420 → 300、800 → 300。
//   3 回くり返しても同じで、preferred() はいつも Some(300)
// h5_a_small_column_keeps_the_preferred_height: 元 300。 239 → 119.5、set_dragged(50, 239) は何も変えない、
//   240 → 120、800 → 300
// h6_drag_is_clamped_to_120_on_both_sides: 列 600。 119・120・121 → 120・120・121、479・480・481 → 479・480・480
// c1_a_given_height_is_used: set_preferred 119 → 120、120 → 120、121 → 121。 5000 は列 800 で 680、preferred() は Some(5000)、
//   列 6000 で 5000
```

- [ ] **Step 2: 実行して、アサーションで失敗することを確かめる** — `cargo test -p vox-app lower_pane`
- [ ] **Step 3: 型と境界の操作を実装する** — `LowerBorderTool::on_press` は `shown` の値を起点にし、元の高さを変えない。 `on_drag` は、起点に下へ動かした量を足して `set_dragged` に渡す。 `show_central` は、上段の下端を `rect.top() + resolve(列の高さ)` にする
- [ ] **Step 4: 画面を通したテストを書く** — `app_tests/panes.rs` か `layout_and_hints.rs`。 既定の配置 (上段 440、下段 423) から始める
  - H3: 窓を 100 px 高くすると、上段 440・下段 523。 302 px 低くすると下段 121、303 px 低くすると下段 120 で、どちらも上段 440
  - H4: 304 px 低くすると上段 439・下段 120。 元の大きさに戻すと上段 440・下段 423
  - H6: 縮んでいる間 (400 px 低くして上段 343・下段 120) に境界を上へ 50 px ドラッグすると上段 293。 元の大きさに戻すと上段 293・下段 570
  - H7: 縮んでいる間に、押して離す・3 px 動かして離すの後、元の大きさに戻すと上段 440。 4 px 上へ動かすと、戻したときに上段 339
  - C2: 新規・開く・復旧の後も、元の高さが変わらない (復旧は既存のテストの仕組みを使う)
- [ ] **Step 5: `calibrate` と、落ちた既存のテストを直す** — 上の「決めたこと」の分け方に従う。 期待値を変えたテストは、変えた理由を報告に 1 行ずつ書く。 理由が付かない失敗は、直さずに報告する
- [ ] **Step 6: 全体を確かめる** — `cargo test -p vox-app`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 7: コミット** — `feat: ウィンドウの高さを変えても上段の高さを保つ (#339)`

### Task 2: 初回の大きさ・位置・最大化

**Files:**
- Create: `crates/vox-app/src/window_placement.rs`
- Modify: `crates/vox-app/src/main.rs`、`crates/vox-app/Cargo.toml`、`Cargo.lock` (vox-app の依存の行だけ)、`crates/vox-app/src/icon_assets_tests.rs`

**Interfaces:**
- Produces (`window_placement.rs`):
  - `pub const INITIAL_INNER_SIZE: egui::Vec2` = 1280x720 (px)
  - `pub fn place_first_window(window: &egui_winit::winit::window::Window) -> egui_winit::WindowGeometry`: 位置を決めて当て、`WindowGeometry::from_window(1.0, window)` を取ってから、必要なら `egui_winit::set_maximized(window, true)` を呼び、取っておいた値を返す。 モニターが取れない、または大きさが 0 なら、位置も最大化も変えずに、今の値を返す
  - 計算の関数 (モジュールの中だけ): `struct Monitor { left: i32, top: i32, width: u32, height: u32, scale: f64 }` と枠を含む大きさ `(u32, u32)` から、`struct Placement { left: i32, top: i32, maximize: bool }` を返す `fn first_placement(monitor: Monitor, outer: (u32, u32)) -> Placement`

- [ ] **Step 1: 失敗するテストを書く** — `window_placement.rs` の単体テスト。 モニターは (左, 上, 幅, 高さ, 倍率)

| テスト | モニター | 窓の大きさ | 期待 |
| --- | --- | --- | --- |
| `w1_width_boundary` | (0,0,1295,2000,1.0) / (0,0,1296,2000,1.0) | 1296x760 | 最大化する / しない |
| `w1_height_boundary` | (0,0,3000,807,1.0) / (0,0,3000,808,1.0) | 1296x760 | 最大化する / しない |
| `w1_examples` | 1366x768 100%、1280x800 100%、1920x1080 150%、1920x1080 125% | 1296x759 | する、する、する、しない |
| `w1_scaled_boundary` | (0,0,1943,3000,1.5) / (0,0,1944,3000,1.5)、(0,0,4000,1211,1.5) / (0,0,4000,1212,1.5) | 1944x1140 | する / しない、する / しない |
| `w2_centered` | (0,0,1920,1080,1.0) | 1296x759 | (312, 136) |
| `w2_second_monitor` | (−1920,200,1920,1080,1.0) / (3440,−300,1920,1080,1.0) | 1296x759 | (−1608, 336) / (3752, −164) |
| `w2_scaled` | (0,0,1920,1080,1.25) | 1618x945 | (151, 37) |
| `w2_no_vertical_room_left` | (0,0,1296,808,1.0) | 1296x760 | (0, 0)、最大化しない |
| `w4_stays_inside_the_monitor` | (0,0,1366,768,1.0) / (−1920,−1080,1920,1080,1.5) | 1296x759 / 1944x1139 | (35, 0) / (−1920, −1080)、どちらも最大化する |

`icon_assets_tests.rs` の `the_window_title_and_size_are_unchanged` は、`with_title` に `with_inner_size([1280.0, 720.0])` を足した値と比べる形に直し、名前も内容に合わせる (題・アイコン・描画の方式が変わらないことの確認は残す)。

- [ ] **Step 2: 実行して、アサーションで失敗することを確かめる** — `cargo test -p vox-app window_placement`、`cargo test -p vox-app icon_assets`
- [ ] **Step 3: 実装する** — `native_options` に `with_inner_size(INITIAL_INNER_SIZE)`。 `run_native` のクロージャーで、`cc.winit_window()` が `Some` なら `place_first_window` を呼んでから `VoxApp::new` を呼ぶ。 位置は最大化の前に当てる (位置を変えると最大化が解けるため)
- [ ] **Step 4: 確かめる** — `cargo test -p vox-app`、fmt、clippy、`cargo deny check licenses`、`pwsh scripts/update-license-notices.ps1 -Check`、`git diff Cargo.lock` が vox-app の依存の 1 行だけ
- [ ] **Step 5: コミット** — `feat: 初回のウィンドウを 1280x720 で開き、収まらなければ最大化する (#339)`

### Task 3: 文書と ADR

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/tech-stack.md`
- Create: `docs/adr/0056-egui-winit.md` (0056 が使われていれば、次の番号)

- [ ] **Step 1: 書く** — f173 の `### 文書` に挙げた箇所をすべて直す
- [ ] **Step 2: 確かめる** — `pwsh scripts/check-adr.ps1` の最後の行が `True`。 `LowerPaneHeight` と「下段の高さ」を文書とコードで検索し、古い説明が残っていない
- [ ] **Step 3: コミット** — `docs: 初回の大きさと上段の高さの規則を文書に反映する (#339)`

### 確認 (オーケストレーター。 Task 2 のレビューの後)

- [ ] 実際のアプリを起動し、内側 1280x720 で、枠を含む窓が、下端の 48 を除いた範囲の中央に開くことを、窓の座標で確かめる (W2)
- [ ] 判定の定数を手元だけで大きくした版 (コミットしない) で起動し、最初に見える画面から最大化されていること、上段と下段が 4:6 であること、解除すると 1280x720 で中央に戻ることを確かめる (W3、W4)
