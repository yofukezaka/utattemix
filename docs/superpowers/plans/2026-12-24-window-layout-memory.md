# ウィンドウとペインの配置の記憶 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ウィンドウの位置・大きさ・最大化と、上段の高さ・2 つのペインの幅を覚え、次の起動で戻す。 プロジェクトを開いても配置を変えない (#340)。

**Architecture:** eframe の `persistence` でファイルの読み書きとウィンドウの復元を行い、新しいモジュール `layout_memory` が、4 つの値の読み出し・検査・書き込みと、最小化していない間のウィンドウの写しを受け持つ。 `log_bridge` が、eframe の保存の失敗だけを tracing に渡す。 `VoxApp` は、起動のときに値を受け取り、`App::save` で値を渡す。

**Tech Stack:** Rust、eframe / egui / egui-winit 0.38.0 (`persistence`)、log 0.4.35、tracing、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-23-f174-window-layout-memory.md` (M・P・R・L・F・D の検証項目)、`docs/superpowers/specs/2026-12-23-window-layout-memory-design.md` (規則と数値の正本)

## Global Constraints

- 規則と数値は design doc を正とする。 変えたくなったら、変えずに報告する
- 記憶のファイルは設定フォルダの `window_layout.ron`。 キーは `window`、`upper_pane_height`、`track_list_width`、`side_pane_width` の 4 つだけ
- egui 系の版は 0.38.0 のまま上げない (`Cargo.lock`)。 `log` は 0.4.35。 新しく増えるのは `ron` 0.12.3 とその依存だけの見込みで、ほかが増えたら報告する
- プロジェクトの保存形式 (キー、範囲、読むときの検査、版) と `settings.json`・`recent_projects.json` は変えない
- 失敗はログ (WARN) だけに残し、画面には出さない。 ファイルやキーがないことは失敗としない
- 自動テストは、本物の設定フォルダと `%APPDATA%` を読み書きせず、アプリのウィンドウを開かない
- 上段の波形・音符・拍の線の描画と、vox-app 以外のクレートには触らない (別の作業の範囲)
- テストの期待値は literal で書く。 境界は両側の値で確かめる
- 個人のパスや環境の情報を、コード・文書・コミットに書かない
- コミットメッセージは `<種別>: <日本語の要約> (#340)`

## 決めたこと (feature doc の `## 実装計画で決めること`)

- **写しを取る場所と頻度**: `eframe::App::logic` の先頭で毎回取る。 最小化して `ui` が呼ばれない間も呼ばれる。 停止中でも `IDLE_REPAINT_INTERVAL` (250 ms) ごとに呼ばれる。 最初の値は、`VoxApp::new` に渡す前 (ウィンドウの配置が決まった後) に取る
- **最小化の検出**: 写しを取る直前に `Window::is_minimized()` を見る。 `Some(true)` なら、写しを取らず前の値を保つ。 ウィンドウを持つスレッドで続けて読むので、間に状態は変わらない
- **直前の位置**: 窓を動かしてから 250 ms 以内に最小化・最大化すると、直前の位置を取り損ねることがある。 これを受け入れ、確かめるときは、動かした後に 1 秒おいてから操作する。 Win32 の `GetWindowPlacement` で取る案は、`WindowGeometry` の中身が非公開で、RON の形を自分で組み立てることになる (feature doc が禁じる) ので採らない
- **モジュール**: `crates/vox-app/src/layout_memory.rs` と `crates/vox-app/src/log_bridge.rs`。 口は各タスクの Interfaces のとおり
- **テストの口**: `eframe::Storage` を実装した、メモリーだけのテスト用の `FakeStorage` を使う。 `set_string` は値が違うときだけ、`remove_string` はいつも「変わった」と印を付ける (eframe の `FileStorage` と同じ)。 `WindowSettings` は、RON の literal を `eframe::try_get_value` で読んで作る
- **終了のときに必ず書く**: 終了の途中 (`shutting_down()`) の保存では、いつも書くキー `track_list_width` を `remove_string` で消してから書き直す。 自動の保存では行わない
- **開けないファイル**: eframe が読む前に、`main` でファイルを開いてみて、`NotFound` 以外の失敗なら WARN を 1 行書く
- **`log` の受け手**: 全体の購読者を設定した直後 (eframe がファイルを読む前) に設定する。 設定できなければ WARN を 1 行書いて続ける
- **差し替えの最中の境界**: `reset_for_replacement` が呼ぶ `cancel_tools(CancelKind::Discard)` が、境界のドラッグを終わらせている。 `apply_view` の `set_width` を外しても足りるはずで、P2 のテストで確かめる。 足りなければ、そこで終わらせる
- **最小化中の自動の保存**: eframe 0.38.0 のソースでは、画面を描かないときは `maybe_autosave` の前に戻る。 実際のアプリで 35 秒以上最小化して確かめる。 結果によらず、保存のたびに写しで置き換える
- **実際のアプリでの確認**: 環境変数 `LOCALAPPDATA` と `APPDATA` を一時フォルダに変えて起動し、本物の設定に触れない

## Review Focus

- 最大化したまま、起動と終了を何度繰り返しても、解いたときの位置と大きさが変わらないこと
- ウィンドウが小さく、上段が縮んだまま終了しても、覚えるのが元の高さであること
- 壊れた値 (数でない、無限大、範囲の外) が 1 つあっても、ほかの 3 つが戻ること
- 境界をドラッグしている最中に、開く処理が終わって差し替わっても、幅が飛ばないこと
- 記憶のファイルを書けないフォルダでも、起動・終了・プロジェクトの保存がふだんどおり終わること

---

### Task 1: プロジェクトの切り替えで幅を変えない

**Files:**
- Modify: `crates/vox-app/src/app/project_flow.rs` (`apply_view`、`reset_for_replacement` の説明)
- Test: `crates/vox-app/src/app_tests/panes.rs`、`app_tests/project.rs`、必要なら `app_tests/autosave.rs` (復旧)、`app_tests/recent.rs` (最近使ったプロジェクト)

**Interfaces:** なし。 `view_settings()` は変えない (幅を書くことは続ける)

- [ ] **Step 1: 失敗するテストを書く**
  - `p1_*`: 起動の後に、トラック一覧を 300、右ペインを 400、上段を既定から 50 px 動かす。 幅が 150 と 220 のプロジェクトを、開く・最近使ったプロジェクト・復旧のそれぞれで開いても 300 / 400 / 動かした高さのまま。 新規でも、開くのに失敗したとき (壊れたプロジェクト) でも同じ。 2 つのペインを隠した状態で切り替えても、出したときに 300 / 400
  - `p2_*`: トラック一覧の境界を押して 30 px 動かした最中に差し替えが起きると、幅は 230 のままで、続けて動かしても離しても 230。 右ペインの境界でも同じ (既定 280 から 30 px 広げて 310)
  - `p3_*`: トラック一覧を 300、右ペインを 400 にして両方を隠し、保存したファイルの `track_list_width` が 300、`inspector_width` が 400。 保存を始めた後に幅を変えても、書かれるのは始めた時点の値。 キーの名前と版が今と同じ
  - `p5_*`: 幅と上段の高さを変えただけでは、未保存にならず、自動保存も始まらない。 表示・非表示、拡大率、表示位置は、開くと戻り、新規で既定になる (`s12`・`s42`・`p9` が確かめているものは、新しく書かずに残す)
- [ ] **Step 2: 失敗を確かめる** (`p1`・`p2` が落ちる。 `p3`・`p5` は今の動きの確認なので初めから通ってよい。 通ったものは報告に書く)
- [ ] **Step 3: `apply_view` から 2 つの `set_width` を外し、説明のコメントを直す**
- [ ] **Step 4: 期待値が変わる既存のテストを直す**
  - `s42_…`・`p9_…`: 新規の後の幅は、既定に戻らず、変えた幅のまま
  - `s12_…`: 新規の後に別の幅に変えてから開き、変えた幅のままであることを確かめる。 ファイルに書いた幅は、ファイルを読んで確かめる
  - `s28_a_…`・`s28_c_…`: 幅の行は、開けること、編集履歴の扱いが今と同じこと、画面の幅が変わらないことを確かめる形にする。 端に丸めることは `crates/vox-io/src/project_tests.rs` が確かめていることを確認する (足りなければ報告する)。 P4 の両側の値 (119・120・480・481 と 199・200・480・481)、数でないとき、欠けているときが、どれかのテストにあることを報告に書く
- [ ] **Step 5: `cargo test -p vox-app`、fmt、clippy が通ることを確かめる**
- [ ] **Step 6: コミット** `feat: プロジェクトを開いてもペインの幅を変えない (#340)`

### Task 2: 配置を読み書きする

**Files:**
- Create: `crates/vox-app/src/layout_memory.rs`、`crates/vox-app/src/app_tests/layout_memory.rs`
- Modify: `crates/vox-app/src/main.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/lower_pane.rs` (`expect(dead_code)` を外す)、`crates/vox-app/src/icon_assets_tests.rs` (`native_options` の呼び方)、`crates/vox-app/Cargo.toml` (eframe に `persistence`)、`Cargo.lock`、`THIRD-PARTY-NOTICES.txt` (スクリプトで作り直す)

**Interfaces:**
- Produces (`layout_memory.rs`):
  - `pub fn file_path(settings_dir: &Path) -> PathBuf`: `<settings_dir>\window_layout.ron`
  - `pub struct PaneSizes { pub upper_height: Option<f32>, pub track_list_width: Option<f32>, pub side_pane_width: Option<f32> }` (`Default`、`PartialEq`、`Debug`、`Clone`、`Copy`)
  - `pub struct SavedLayout { pub window: Option<WindowSettings>, pub panes: PaneSizes }`
  - `pub fn load(storage: Option<&dyn eframe::Storage>) -> SavedLayout`: 値ごとに独立に読む。 復号できない値と有限でない値は `None` にし、値ごとに WARN を 1 行書く。 キーがなければ何も書かない。 範囲への丸めはしない (受け取る側の `set_width`・`set_preferred` が行う)
  - `pub fn normal_geometry_or_place(saved: Option<&WindowSettings>, place: impl FnOnce() -> Option<WindowGeometry>) -> Option<WindowGeometry>`: 読めていれば `normal_geometry()` を返し、`place` を呼ばない。 読めていなければ `place` の値を返す
  - `pub struct WindowMemory` (最新の `WindowSettings` と、最大化していないときの `WindowGeometry` を持つ)。 `new(normal: Option<WindowGeometry>)`、`observe(&mut self, minimized: bool, take: impl FnOnce(Option<WindowGeometry>) -> WindowSettings)` (最小化中は `take` を呼ばない)、`observe_window(&mut self, window: &Window)` (`WindowSettings::from_window(1.0, window, normal)` を渡す)、`latest(&self) -> Option<&WindowSettings>`
  - `pub fn save(storage: &mut dyn eframe::Storage, window: Option<&WindowSettings>, panes: PaneSizes, force: bool)`: `None` の値は書かない。 `upper_height` が `None` で、前のキーが残っていれば消す。 `force` は「決めたこと」のとおり
- `VoxApp::new` に、`PaneSizes` と `WindowMemory` を渡す引数を足す。 `with_parts` の引数は変えない。 ペインの値を当てる口 `restore_panes(&mut self, panes: PaneSizes)` を分け、テストから呼べるようにする
- `eframe::App for VoxApp`: `save`、`persist_egui_memory` (`false`)、`logic` の先頭で `observe_window`
- `native_options(persistence_path: PathBuf)`: `NativeOptions::persistence_path` に渡す

- [ ] **Step 1: 失敗するテストを書く**
  - `f1_*`: `file_path` の名前が `window_layout.ron`。 `native_options` の `persistence_path` が渡したパス。 保存した後のキーが 4 つだけで、`egui` のキーがない。 `persist_egui_memory` が `false`
  - `m1_*`: `WindowMemory` に写しを取ると、その値が `window` に書かれ、eframe が先に書いた別の値を置き換える
  - `m2_*`・`m7_*`: 最大化していない写し → 最大化した写しで、最大化していて、位置と大きさが前のもの。 そこから最小化しても変わらない。 `normal` を与えて最大化で始まり、一度も解かずに保存しても、`normal` の位置と大きさになる。 保存した値を読み直して同じことを 3 回繰り返しても変わらない
  - `m3_*`: 上段 200・トラック一覧 300・右ペイン 400 を保存し、別のアプリに読み込むと同じ値で表示される。 窓を低くして下段が 120 px になり上段が縮んだ状態で保存しても、書かれるのは 200。 下段が 121 px のときと 120 px のときで確かめる
  - `m4_*`: 一度も描いていなければ `upper_pane_height` を書かない。 列が 239 px なら書かず、240 px で描いた後は書く。 読み込んだ後は、列の高さが違っても 4:6 で決め直さない
  - `m5_*`: 2 つのペインを隠して保存しても幅が書かれ、読み込んだ後に出すとその幅になる。 下段の高さのキーがない
  - `m6_*`: `observe(true, …)` では `take` が呼ばれず、前の値が残る。 最小化中に保存しても前の値が書かれる
  - `r1_*`: storage が `None`、または空なら、すべて `None` で、`place` が呼ばれ、4:6・200・280 で始まる
  - `r2_*`: 4 つのうち 1 つだけがない場合と、復号できない (`"abc"`) 場合の 8 通りで、その値だけが `None` になる。 `window` を読めたときは `place` が呼ばれず、読めないときは 1 回呼ばれる
  - `r3_*`: 読んで画面に当てた値が、上段は 119 → 120、120 → 120、5000 → 元の高さ 5000 で表示だけ縮む。 トラック一覧は 119 → 120、120 → 120、480 → 480、481 → 480。 右ペインは 199 → 200、200 → 200、480 → 480、481 → 480。 `inf`、`-inf`、`NaN` は記憶なし
  - `r4_*`: 読めない値のある storage に保存すると、正しい値に書き直される
  - `f2_*`: 同じ値をもう一度保存すると、`force` が偽なら「変わった」とならず、真ならなる。 終了の途中の `VoxApp` の保存が `force` になり、終了を取り消した後は `force` にならない
  - `l2_*` (値の分): 復号できない値と有限でない値で WARN が値ごとに 1 行ずつ残り、キーがないだけなら何も残らない (`app_tests/logging.rs` の `keep_interest_dispatch` と同じ準備を使う)
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する**。 `main.rs` のクロージャーは、読む → 読めなければ `place_first_window` → `WindowMemory` を作って最初の写しを取る → `VoxApp::new` の順にする
- [ ] **Step 4: ライセンス表記の一覧を作り直す** (`pwsh scripts/update-license-notices.ps1`)。 `cargo tree -p vox-app` と `Cargo.lock` の差分で、増えたクレートを報告に書く
- [ ] **Step 5: `cargo test -p vox-app`、fmt、clippy、`cargo deny check licenses`、`pwsh scripts/update-license-notices.ps1 -Check` が通ることを確かめる**
- [ ] **Step 6: コミット** `feat: ウィンドウとペインの配置を覚えて次の起動で戻す (#340)`

### Task 3: 読み書きの失敗をログに残す

**Files:**
- Create: `crates/vox-app/src/log_bridge.rs`
- Modify: `crates/vox-app/src/main.rs`、`crates/vox-app/src/layout_memory.rs`、`crates/vox-app/Cargo.toml` (`log = "0.4.35"`)、`Cargo.lock`
- Test: `log_bridge.rs` の `tests` か `app_tests/logging.rs`、`app_tests/layout_memory.rs`

**Interfaces:**
- Produces:
  - `log_bridge::EframeStorageLog` (`log::Log` の実装): ターゲットが `eframe::native::file_storage` と等しく、レベルが WARN 以上の記録だけを、vox-app のターゲットの同じレベルの出来事にする。 ほかはすべて捨てる
  - `log_bridge::install()`: 受け手と最大のレベル (WARN) を設定する。 設定できなければ WARN を 1 行書く
  - `layout_memory::warn_if_unreadable(path: &Path)`: 「決めたこと」のとおり

- [ ] **Step 1: 失敗するテストを書く** (全体の受け手は設定せず、`EframeStorageLog` の `log` を直接呼ぶ。 ログは、vox-core の絞り込みを通したファイルで確かめる)
  - `l1_*`: `eframe::native::file_storage` の WARN と ERROR が 1 行ずつ残り、レベルと元の文が入っている
  - `l3_*`: 同じターゲットの INFO・DEBUG・TRACE、`eframe`・`eframe::native`・`eframe::native::file_storage::x`・`winit`・`wgpu_core` の ERROR と WARN が残らない
  - `l2_*` (ファイルの分): ファイルがないパスと、親のフォルダがないパスでは何も残らない。 開けないもの (同じ名前のフォルダ) では WARN が 1 行残る。 普通のファイルでは何も残らない
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する**。 `main.rs` では、全体の購読者を設定した後に `install`、`run_native` の前に `warn_if_unreadable` を呼ぶ
- [ ] **Step 4: `cargo test -p vox-app`、fmt、clippy、`cargo deny check licenses`、ライセンス表記の検査が通ることを確かめる**
- [ ] **Step 5: コミット** `feat: 配置の読み書きの失敗をログに残す (#340)`

### 確認: 実際のアプリ (オーケストレーター。 Task 3 のレビューの後)

`LOCALAPPDATA` と `APPDATA` を一時フォルダに変えて起動し、窓の座標・`window_layout.ron`・ログで確かめる。

- M1・M2・M6・M7・F1・F2、最小化中の自動の保存 (35 秒以上)
- M8: ファイルの位置を、モニターの外、端から一部はみ出す値に書き換えて起動する
- C3 (#339 の残り): 必ず最大化する手元だけの版で、解かずに終了したときの記憶が、中央の位置と 1280x720 であること
- R1・R4・L1・L2: 空のファイル、壊れたファイル、同じ名前のフォルダ、書き込めないファイル

### Task 4: 文書と ADR

**Files:**
- Modify: feature doc の `### 文書` に挙げたもの (`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/tech-stack.md`、`packaging/readme.txt`、`docs/release.md`、`docs/adr/0001-gui-eframe-egui.md`)
- Create: `docs/adr/0057-log.md` (`docs/adr/README.md` のテンプレート)

- [ ] **Step 1: 文書を直す**。 #339 で書いた「ウィンドウの位置、大きさ、最大化の状態は保存せず」「起動するたびにこの高さから始まる」「本番のコードはまだ呼ばない」も直す。 「決めたこと」の 250 ms の制限を `docs/tech-spec.md` に書く。 ADR 0057 には、`log` を直接の依存にする理由、`tracing-log` などと比べた結果、受け手が全体に 1 つであることを書く
- [ ] **Step 2: `pwsh scripts/check-adr.ps1` の最後の行が True、`cargo deny check licenses` とライセンス表記の検査が合格**
- [ ] **Step 3: コミット** `docs: 配置の記憶を文書に反映する (#340)`
