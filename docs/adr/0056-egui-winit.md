# 0056: egui-winit (初回のウィンドウの最大化と位置、配置の記憶のウィンドウの写し)

- 日付: 2026-12-24
- 改訂: 2026-12-24 (配置の記憶の呼び出し元を加えた。 #340)
- 対象クレート: egui-winit
- 状態: 採用

## 背景

初回のウィンドウは、内側を 1280x720 にして開き、開いたモニターに収まらなければ最大化で開く (Issue #339、f173)。 通常の大きさの画面が一瞬見えることも、最大化の動きが見えることもないように、最初に見える画面から最大化しておく。

収まるかどうかと中央の位置は、ウィンドウが開いたモニターの大きさと表示倍率で決まる。 これはウィンドウを作るまで分からないので、アプリを作るとき (ウィンドウはあるが、まだ隠れている間) に `CreationContext::winit_window` のウィンドウへ当てる。 このとき winit の `Window::set_maximized` をそのまま呼ぶと、Windows では `ShowWindow(SW_MAXIMIZE)` でウィンドウが一瞬表示される。 `egui_winit::set_maximized` は、隠れているウィンドウを DWM の cloak をかけてから最大化するので、画面に出ず、隠れたまま最大化の状態になる。 eframe 0.38.0 は `egui_winit` を再公開しないので、直接の依存にする。

## 確認した項目

### Windows 対応状況と Rust との互換性

- Windows で使う。 隠れているウィンドウを最大化する処理は、Windows 向けだけのコードである (egui-winit 0.38.0 `src/lib.rs` の `set_maximized`)。
- `rust-version` は 1.95。 `rust-toolchain.toml` の 1.100.1 でビルドできた。
- 実際のアプリ (表示倍率 100%、3440x1440 のモニター) で確かめた。 必ず最大化する手元だけの版では、最初に見える状態から最大化されていて、解除すると 1280x720 で中央に戻った。 100% 以外の表示倍率と、2 枚のモニターの実機では確かめていない (判定と位置の計算は自動のテストで確かめる)。
- winit 0.30.13 の Windows の実装では `Window::current_monitor` がいつも `Some` を返す。 「モニターの大きさが取れないときは位置を変えない」は、実際には、大きさが 0 と報告されたときに当たる。

### メンテナンス状況

- egui と同じリポジトリ (`emilk/egui`) のクレートで、版をそろえてリリースされる。 使う 0.38.0 は、eframe 0.38.0 と同じ 2026-12-01 に出た (crates.io の記録)。
- 最新版は 0.38.1 で、2026-12-15 に公開された (crates.io の記録)。
- eframe がこのクレートの上に作られている。 eframe を保守する間は、一緒に保守される。

### ライセンス

- `MIT OR Apache-2.0` で、MIT のままアプリを配布できる。 `deny.toml` は変えない。
- eframe がすでに使っているので、`Cargo.lock` に新しいクレートは増えない (差分は vox-app の依存の一覧の 1 行だけ)。 `THIRD-PARTY-NOTICES.txt` にはもともと載っていて、変わらない。

### 処理速度と音質

- 音には関わらない。 最大化を呼ぶのは起動のときの 1 回だけである。 配置の記憶 (#340) は、ウィンドウの写し (`WindowSettings::from_window`) を `App::logic` のたびに取る。

### 既存ライブラリとの競合

- eframe が使っているものと同じクレートである。 版の指定は eframe と同じ `0.38` で、`Cargo.lock` は 0.38.0 のまま上げない。 この変更の目的は初回の配置で、egui 系の版は eframe とそろえて別に上げるためである。 egui 系は版をそろえる必要があるので、eframe を上げるときは、このクレートの版の指定も同じ版にする。 ずれると、2 つの版が入り、`egui_winit` の型と eframe の型が合わなくなる。
- 既定の feature (`clipboard`、`links`、`wayland`、`x11`、`winit/default`) は有効にしない。 この依存を加えて有効になる feature はない。
- `Window` などの winit の型は、`egui_winit` が再公開する `egui_winit::winit` を使う。 `winit` を直接の依存に加えないので、eframe と別の版の winit が入らない。

### 未成熟・実験的な場合のリスクと撤退方法

- 未成熟ではない。 ただし 0.x で、版ごとに API が変わる。 使うのは `set_maximized`、`WindowGeometry`、`WindowSettings`、再公開の `winit` で、呼び出し元は `crates/vox-app/src/window_placement.rs` と `crates/vox-app/src/layout_memory.rs` (配置の記憶。 #340) の 2 か所である。
- egui-winit のソースには、隠れたウィンドウの最大化の回避策は winit が直れば消す、という注記がある。 `set_maximized` は公開の関数なので、呼び出し側は変わらない見込みである。
- egui 系 (eframe・egui-winit・winit) の版を上げるときは、実際のアプリで「動かす → 最大化 → 最小化 → 戻す → 終了 → 起動 → 最大化を解く」を行い、最大化の前の位置と大きさに戻ることを確かめる。 戻す瞬間に winit の最大化の状態が OS より遅れて変わることに依るもので、窓とのつなぎは自動テストが通らないためである (`crates/vox-app/src/layout_memory.rs` の `may_observe`)。
- 撤退するときは、`winit` を eframe と同じ版で直接の依存にし、隠れたまま最大化する処理を自前で書く (DWM の cloak は `windows-sys` の feature の追加と `unsafe` が要る)。 ちらつきを受け入れるなら、`ViewportCommand::Maximized` に置き換える。

## 決定

- `egui-winit` 0.38 を、`default-features = false` で `crates/vox-app` の `[dependencies]` に加える。 版は eframe にそろえる。
- eframe の口だけでは足りない理由は次のとおり。
  - `ViewportCommand::Maximized`: eframe 0.38.0 は、最初の描画の後にウィンドウを表示してから、ビューポートのコマンドを処理する (`src/native/wgpu_integration.rs` の `run_ui_and_paint`)。 通常の大きさの画面が一瞬見える。
  - `ViewportBuilder` (`with_maximized`、`with_position`): 組み立てるのはウィンドウを作る前で、開くモニターの大きさと表示倍率が分からない。 最大化するかどうかと位置を決められない。
  - `NativeOptions::centered`: 主モニターの中央に置く。 開いたモニター、枠、タスクバーの分を考えない。
- 比べた案: タスクバーを除いた作業領域を Win32 で取って「収まらない」を判定する。 却下した。 呼び出しと依存が増える割に、初回だけの判定である。 タスクバーは高さ 48 と見込み、実際の大きさ・位置・自動で隠す設定は見ない。
