# ボーカル編集の表示 (f031) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 下段の「ボーカル編集」に、表示対象の歌ってみたボーカルの音高の目盛り・段の背景・音符・ピッチカーブ・無声区間・再生位置を描き、縦のスクロールと拡大・縮小、横軸の共有、「表示」>「ピッチカーブ」の切り替えを作る。

**Architecture:** vox-app に純粋なロジックのモジュール `vocal_editor.rs` (`vocal_editor_target`、`PitchAxis`、ピッチカーブの間引き) と、描画のモジュール `vocal_editor_view.rs` を足す。 `VoxApp` が `VocalEditorState` (縦軸、カーブの表示、置き直しの判定) を UI 状態として持つ。 マウスホイールは既存の `WheelAccumulator` に Alt の状態を足して扱う。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest。 新しい依存は足さない。

**Spec:** [docs/superpowers/specs/2026-12-12-f031-vocal-editor-display.md](../specs/2026-12-12-f031-vocal-editor-display.md) (E1〜E13)。 design doc: [docs/superpowers/specs/2026-12-12-phase2-analysis-display-design.md](../specs/2026-12-12-phase2-analysis-display-design.md)

## Global Constraints

- 色・太さ・寸法は feature doc の `### 描くもの` の表の値を literal で使う。
  - 目盛り (左の列): 白鍵の段 `#2A2F3A`、黒鍵の段 `#14161B`。 段の下端の線は C の段 `#5A6274`、ほか `#1C1F26`。 音名の文字 `#D5D9E3`。 C の段だけ音名 (MIDI 60 = `C4`、`C{floor(m/12)-1}`)
  - 段の背景 (右の領域): 白鍵 `#191C22`、黒鍵 `#14161B`。 段の下端の線は C の段 `#3A4050`、ほか `#1E2129`
  - 黒鍵の音高クラス: 1、3、6、8、10
  - 音符: 高さ 16 px、塗り `#FF9F45` の不透明度 0.62、輪郭 `#FF9F45` の 1 px。 信頼度 0.5 未満は塗りの不透明度 0.2、輪郭は破線 (線 4 px・間 3 px)
  - ピッチカーブ: `#FFE2C2`、1.25 px
  - 無声区間: 右の領域の下端から 4 px 上、高さ 12 px、角の丸み 3 px。 135 度の斜線 `#6B7285` の 2 px の線と 3 px の間。 輪郭 `#4A5062` の 1 px
  - 再生位置: `#FFFFFF` の 1 px の縦線
- 描く順: 段の背景、無声区間、音符、ピッチカーブ、再生位置。 表示範囲の外は描かない。
- 縦軸: 範囲は MIDI 21 の段の下端 (2050 セント) から MIDI 108 の段の上端 (10850 セント)。 半音の段の中央が整数の MIDI ノート番号。 縦の拡大率の既定 19 px、下限 8 px、上限 48 px。 縦のスクロールは 1 段 40 px。 範囲の外を見せない (範囲が表示の高さより小さいときは範囲の上端を表示の上端に合わせる)。
- 縦の表示位置・拡大率・カーブの表示は UI 状態で、保存しない。 拡大率とカーブの表示は「新規プロジェクト」・開く・復旧で変えない。
- マウスホイールの 1 段の数え方は f003 のとおり (行単位、40 px のピクセル単位、修飾キーの状態ごとの端数の持ち越し)。 Alt は、ボーカル編集の中身の領域の上でだけ新しい状態として分ける。
- 既存のテストの期待値 (literal) を変えない (E12)。 例外は feature doc の `### 以前の feature からの意図した変更` の 2 つだけ。 新しい描画で既存のテストの補助関数 (画面全体の図形・文字を集めるもの) が影響を受ける場合は、補助関数の対象の領域を絞ってよい (期待値は変えない)。 その場合は報告に書く。
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。
- 新しい依存を足さない。 新しい公開の名前は glossary に行を足す。 迷って選んだことは `docs/thoughts/` に記録する。

## Review Focus

1. 表示対象の歌ってみたボーカルが解析結果を持つが、セッションがそのハッシュの `AnalysisFrames` を持たない場合 (f032 の途中など): 音符だけを描き、カーブと無声区間を描かず、パニックしない。
2. 音符の有効なタイミングや F0 が表示範囲の外・範囲の端・負の時刻 (開始位置補正が負) にある場合: 表示範囲の外を描かず、範囲の端で切れる。
3. 下段の高さを極端に小さく (内容の高さが 0 付近) した場合と、トラック一覧を隠した場合 (左の列の幅 0): 描画とホイールがパニックせず、縦軸の制限が保たれる。
4. 表示対象のトラックを削除した直後や Undo で解析結果が消えた直後: 表示対象と置き直しの判定が正しく変わる。
5. 非常に長い音源 (フレームが多い) を全体表示にしたとき: ピッチカーブの点が表示の幅に比例する数に抑えられる。

---

## 実装計画で決めること への回答

| 項目 | 決めたこと |
| --- | --- |
| 音符の帯の形 | 角の丸い四角 (丸み 3 px)。 塗りと通常の輪郭は 1 つの `Shape::Rect` (fill と stroke)。 信頼度の低い音符は塗りだけの `Shape::Rect` と、四角の 4 辺を閉じた折れ線にした `Shape::dashed_line` (角は丸めない)。 理由は docs/thoughts に記録する |
| 縦の拡大・縮小の 1 段の倍率 | 1.25 倍 (奥に 1 段で ×1.25、手前に 1 段で ÷1.25)。 下限 8 px と上限 48 px で止める |
| `PitchAxis` の型と置き場所 | `crates/vox-app/src/vocal_editor.rs` の `pub struct PitchAxis { px_per_semitone: f64, scroll_px: f64, view_height: f64 }`。 `scroll_px` は範囲の上端 (10850 セント) から表示の上端までの px |
| `vocal_editor_target` | `crates/vox-app/src/vocal_editor.rs` の `pub fn vocal_editor_target(selected: Option<TrackId>, document: &Document) -> Option<TrackId>`。 表示順は `track_list::display_order` を使う |
| ピッチカーブの間引き | 1 px の列 (x の整数部) ごとに、そのフレームの集まりの最初・最小の y・最大の y・最後の点を、時刻の順に残す (同じ点は 1 回)。 列に 1 フレームしかなければその点だけ。 `Voiced` でないフレームで線を切る (切った前後は別の列の集まりとして扱う) |
| 音名の文字 | 10 px の proportional の文字。 左の列の右端から 6 px 内側に右寄せし、段の上端から 2 px 下に文字の上端を置く (モックアップの値) |
| 検証の手段 | すべて `cargo test`。 純粋なロジックは各モジュールの `#[cfg(test)] mod tests`。 GUI は `crates/vox-app/src/app_tests/vocal_editor.rs` (新規) で egui_kittest の `Fixture::shapes()` を調べる |

### 解析結果をテストで入れる口

- vox-core が vox-model の `VocalAnalysis`・`Phrase`・`Note`・`NoteId`・`Layered`・`TimingLayers`・`OutputSpan`・`FrameClass`・`ExpressionTag` を再公開する (`crates/vox-core/src/lib.rs`)。 vox-app は vox-core にだけ依存するため。
- vox-core に cargo の機能 `test-hooks` を足し、`#[cfg(any(test, feature = "test-hooks"))] pub fn push_version_for_test(&mut self, document: Document)` (既存の `pub(crate)` を公開に広げる) を使えるようにする。 vox-app の `[dev-dependencies]` で `vox-core = { path = "../vox-core", features = ["test-hooks"] }` とする。 本番のビルド (`cargo build -p vox-app`) には入らない。
- テストは `Document::with_track_analysis` で解析結果を入れたドキュメントを作り、`Session::insert_analysis_frames` でフレームの値を入れてから `push_version_for_test` で版にする (feature doc の `## 検証項目` の前文のとおり)。

### UI 状態

```rust
// crates/vox-app/src/vocal_editor.rs
pub struct VocalEditorState {
    pub axis: PitchAxis,
    pub show_curve: bool,          // 既定 true
    last_target: Option<TrackId>,
    last_had_notes: bool,
    recenter_pending: bool,        // ドキュメントの差し替えで true
}
```

- 毎フレームの描く前に、表示対象と音符の数から置き直しを判定する: 表示対象の `TrackId` が `last_target` と違う、`recenter_pending`、`last_had_notes == false` で音符が 1 個以上、のどれか。 置き直しは有効な中心音高の中央値 (偶数個なら中央の 2 つの平均) を表示の高さの中央に置き、制限をかける。 音符がなければ 6000 セント。
- `reset_for_replacement` (`app/project_flow.rs`) で `recenter_pending = true` にする。 `axis.px_per_semitone` と `show_curve` は変えない。
- 制限は、スクロール・拡大・縮小の後と、毎フレーム表示の高さを設定するとき (`set_view_height`) にかける。

### マウスホイール

- `WheelModifiers` に `Alt` を足し、`from_flags(ctrl, shift, alt)` は Ctrl を最優先、次に Alt、次に Shift とする。 `WheelAccumulator` に `alt` の端数を足す。
- タイムラインとトラック一覧の上では、Alt を落とした状態 (`from_flags(ctrl, shift, false)`) で今のとおり扱う。
- ポインターが「ボーカル編集」のタブの中身の領域 (左の列と右の領域) の上にあるとき: Ctrl は `TimeAxis::zoom_by_notches_at` (右の領域ではポインターの x、左の列では表示幅の中央)、Shift は `TimeAxis::scroll_by_notches`、Alt は縦の拡大・縮小 (ポインターの y の音高を保つ)、なしは縦のスクロール (手前で低い音高)。 端数はタイムラインと同じ `WheelAccumulator` で数える。 「ミキサー」のタブのときは何もしない。

---

### Task 1: 表示対象と縦軸のロジック (vox-core の再公開と test-hooks、vox-app `vocal_editor.rs`)

**Files:**
- Modify: `crates/vox-core/src/lib.rs` (再公開)、`crates/vox-core/Cargo.toml` (`[features] test-hooks = []`)、`crates/vox-core/src/session.rs` (`push_version_for_test` の公開)
- Modify: `crates/vox-app/Cargo.toml` (dev-dependency の機能)
- Create: `crates/vox-app/src/vocal_editor.rs` (`vocal_editor_target`、`PitchAxis`、`VocalEditorState`、カーブの間引きの関数)
- Modify: `crates/vox-app/src/lib.rs` または `main.rs` の mod 宣言
- Modify: `docs/glossary.md` (`PitchAxis`・`vocal_editor_target` の行を実装に合わせる)

**Interfaces:**
- Produces: `vocal_editor_target(selected: Option<TrackId>, document: &Document) -> Option<TrackId>`、`PitchAxis::{new, px_per_semitone, cents_to_y(Cents) -> f64, y_to_cents(f64) -> Cents, set_view_height(f64), scroll_by_notches(i32), zoom_by_notches_at(y: f64, notches: i32), center_on(Cents)}`、`VocalEditorState`、`thin_curve(points: &[(f64, f64)]) -> Vec<(f64, f64)>` (1 区間の (x, y) を間引く)

- [ ] **Step 1: テストを書く。**
  - `vocal_editor_target`: CoverVocal を選ぶとそれ。 Karaoke を選ぶ・選んでいない・存在しない TrackId を選ぶと、表示順で最も上の CoverVocal。 CoverVocal がないと `None`。
  - `PitchAxis`: 拡大率 19 px、表示の高さ 400 px、`scroll_px` 0 で `cents_to_y(Cents(10850.0)) == 0.0`、`cents_to_y(Cents(10750.0)) == 19.0`。 `scroll_by_notches(1)` で `scroll_px` が 40 増え、上端 (0) と下端 (88 × 19 − 400 = 1272) で止まる (1271 と 1272 の両側)。 拡大率 8 px・表示の高さ 800 px (範囲 704 px < 800) で `scroll_px` は常に 0。 表示の高さを小さくしてから大きくすると下端の制限がかけ直される。 `zoom_by_notches_at(y, -1)` (奥) で 19 → 23.75、ポインターの y の音高が同じ y に残る。 8 と 48 で止まる (47 → 48、48 → 48、9 → 8 ではなく 9 ÷ 1.25 = 7.2 → 8)。 `center_on(Cents(6000.0))` で 6000 セントの y が表示の高さの中央 (制限の範囲内なら)。
  - `thin_curve`: 1 px に 1 点以下なら入力のまま。 1 px に多数の点がある入力で、各列の最初・最小・最大・最後だけが残り、元の点の最大の y と最小の y がそのまま含まれる。
- [ ] **Step 2: RED を確かめる。**
- [ ] **Step 3: 実装する。**
- [ ] **Step 4: GREEN、`cargo test -p vox-app -p vox-core`、clippy、fmt を確かめる。**
- [ ] **Step 5: コミットする** (`feat: ボーカル編集の表示対象と縦軸を作る`)。

### Task 2: 描画 (目盛り・段の背景・音符・カーブ・無声区間・再生位置)

**Files:**
- Create: `crates/vox-app/src/vocal_editor_view.rs`
- Modify: `crates/vox-app/src/app.rs` (`show_lower_pane` で左の列の矩形を求めて描画を呼ぶ。 `VoxApp` に `vocal_editor: VocalEditorState`)、`crates/vox-app/src/lower_pane.rs` (`paint_content` の呼び方)、`app/project_flow.rs` (`reset_for_replacement` で置き直し)
- Create: `crates/vox-app/src/app_tests/vocal_editor.rs` (と `app_tests.rs` の mod 宣言、テストの補助: 解析結果を入れる関数、`ALT` 定数)

**Interfaces:**
- Consumes: Task 1
- Produces: `VoxApp::vocal_editor()` (cfg(test) の取得口)、`Layout` に左の列の矩形 (`vocal_editor_keys: Option<Rect>`)

- [ ] **Step 1: テストを書く (E1 の画面、E2〜E6、E13、置き直しの一部)。** 48000 Hz の CoverVocal に、ホップ 240 のフレーム (Voiced・Unvoiced・Silence の区間を含む) と音符 2 つ (信頼度 0.5 と 0.49) を入れる。
  - E1: 表示対象なしでは背景だけ (段の色の矩形も音名もない)。 Karaoke だけのときも同じ。
  - E2: 段の塗りと下端の線の色を、C の段 (MIDI 60) と隣の段 (59、61)、白鍵と黒鍵で確かめる。 左の列の音名は C の段だけで、MIDI 60 の段に `C4`。 トラック一覧を隠すと左の列の矩形も音名もない。
  - E3: 音符の矩形の x が `TimeAxis` の有効なタイミングの始まり・終わりの x と一致し、y の中央が中心音高の y、高さ 16、塗り `#FF9F45` の α0.62、輪郭 1 px の `#FF9F45`。 Ctrl+ホイールでの横の拡大と Shift+ホイールでの横のスクロールの後も、タイムラインの同じ時刻の x と一致する。 `SetOffset` で波形と同じだけ動く。
  - E4: 信頼度 0.5 は実線 (Rect の stroke)、0.49 は塗りの α0.2 と破線 (線 4・間 3)。
  - E5: カーブの点が Voiced のフレームの F0 の y を通り、Voiced でないフレームで線が分かれる。 色と太さ。 間引く拡大率 (全体表示) で、間引かない拡大率と比べて表示範囲の F0 の最大・最小の y の差が 1 px 未満。
  - E6: Unvoiced の区間ごとに帯が 1 つ。 Silence と Voiced の区間にない。 帯の下端が右の領域の下端 − 4、高さ 12、角の丸み 3、斜線と輪郭の色と太さ。
  - E13: 右の領域の 1 px の白い縦線の x が、タイムラインの再生位置の x と一致する。 クリックで再生位置を動かした後と、再生を進めた後も一致する。
  - 解析結果を持つが、セッションがフレームの値を持たない表示対象: 音符だけを描き、パニックしない (Review Focus 1)。
- [ ] **Step 2: RED を確かめる。**
- [ ] **Step 3: 実装する。** 描く範囲は右の領域と左の列の矩形でクリップする。 既存のテストが新しい図形・文字の影響を受けたら、Global Constraints のとおり補助関数の領域を絞る (期待値は変えない)。
- [ ] **Step 4: GREEN、`cargo test -p vox-app`、clippy、fmt を確かめる。**
- [ ] **Step 5: コミットする** (`feat: ボーカル編集に音符とピッチカーブを描く`)。

### Task 3: マウスホイール、置き直し、「表示」>「ピッチカーブ」、文書

**Files:**
- Modify: `crates/vox-app/src/wheel.rs` (`Alt`)、`crates/vox-app/src/app/input.rs` (ボーカル編集の中身の領域への振り分け)、`crates/vox-app/src/timeline.rs` (ホイールの端数を共有する口)、`crates/vox-app/src/app/menu.rs` (「ピッチカーブ」の有効化と切り替え)、`crates/vox-app/src/vocal_editor_view.rs` (カーブの表示の切り替え)
- Modify: `crates/vox-app/src/app_tests/panes.rs` (`lower_pane_ignores_wheel_and_press` のホイールの部分を「ミキサー」のタブにする)、`crates/vox-app/src/app_tests/menu.rs` (M2 の無効の項目と M7 の対象から「ピッチカーブ」を除く)、`crates/vox-app/src/app_tests/vocal_editor.rs`
- Modify: `docs/tech-spec.md` (`## GUI の実装` を実装に合わせる: 間引きの方法、縦の拡大の倍率、Alt の扱い)

**Interfaces:**
- Consumes: Task 1・2

- [ ] **Step 1: テストを書く (E7〜E11)。**
  - E7: 右の領域の上で修飾キーなしのホイールを手前に 1 段回すと、縦の表示位置が 40 px 動き低い音高が見える。 上端と下端で止まる。 下端までスクロールした後に下段を高くしても範囲の外が見えない。 下段を高くし拡大率を 8 px にすると範囲の上端が表示の上端に来る。
  - E8: Alt+ホイールで拡大率が変わり、ポインターの y の音高が同じ y に残る。 8 px と 48 px で止まる。 Alt+Shift も縦の拡大・縮小。
  - E9: 右の領域の上の Ctrl+ホイールと Shift+ホイールの後の `viewport()` の拡大率と表示開始時刻が、タイムラインの同じ x の上で同じ操作をした場合と等しい。 左の列の上の Ctrl+ホイールで拡大率が変わり、表示幅の中央の時刻が変わらない。 「ミキサー」のタブでは何も変わらない。 タイムラインの上の Alt+ホイールは今のとおり縦のレーンのスクロール。
  - E10: 「表示」>「ピッチカーブ」が有効でチェックあり。 押すとカーブの線が消えチェックが外れ、もう一度押すと戻る。 非表示のまま「新規プロジェクト」・開く・復旧しても非表示のまま。 保存した `project.json` に状態のキーがない。 「お手本のピッチ」は無効のまま。
  - E11: 表示対象を別のトラックに変えると、その音符の中心音高の中央値が表示の高さの中央。 音符がないと C4 が中央。 音符が 0 個から 1 個以上になると中央値が中央。 縦にスクロールした後、音符が変わっても (1 個以上のまま) 縦の表示位置は変わらない。 縦にスクロールし拡大率を変えた後に、同じ TrackId の CoverVocal (音高の違う音符) を持つ別のプロジェクトを開くと、中央値が中央に来て拡大率は変わらない。 「新規プロジェクト」と復旧の後も拡大率は変わらない。
  - E12: 既存のテストの意図した変更 (上の 2 つ) 以外は期待値を変えない。
- [ ] **Step 2: RED を確かめる。**
- [ ] **Step 3: 実装する。**
- [ ] **Step 4: tech-spec と glossary を実装に合わせる。**
- [ ] **Step 5: 4 つの検査 (`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`) を通してコミットする** (`feat: ボーカル編集の縦のスクロールと拡大・縮小、ピッチカーブの切り替えを作る`)。
