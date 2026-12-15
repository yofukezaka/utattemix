# f078 「比較して聴く」の補正前と左右で比較 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ツールバーと「再生」メニューの「比較して聴く」の「補正前」と「左右で比較」を有効にし、歌ってみたボーカルの補正前の音 (読み込んだ音源のまま) と補正後の音を、重ねて・左右に分けて聴き比べられるようにする。

**Architecture:** 比較の設定は vox-core の再生の状態 (ループと同じ、保存しない UI の状態) に持ち、再生のスナップショットを作るときに、歌ってみたボーカルのトラックの `TrackPlayback` に「補正前の要素の列」と「比較の出力の形 (`CompareRoute`)」を載せる。 トラックの識別 (`TrackId`・`input_version`) は変えないので、比較の切り替えは既存の再生中の切り替え (組になるトラックの 10 ms の切り替え) に乗る。 ミキサーは、`CompareRoute::Off` のトラックを今と同じ経路で足し (ビット単位で同じ)、そうでないトラックだけ補正前の流れを足す・左右に分ける。

**Tech Stack:** Rust、egui 0.38 (egui_kittest)、vox-engine (ミキサー・リサンプラーの置き場)、vox-core (再生のスナップショット)。

**Spec:** `docs/superpowers/specs/2026-12-15-f078-compare-uncorrected.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`## 合意要件` 18、`### 比較と書き出し`)、Issue #170、spec.md `## トラックと再生` の「補正後との比較」。

## Global Constraints

- 比較なし (`CompareRoute::Off`) のとき、ミキサーの出力は本 feature の前とビット単位で同じ (原則 2)。 比較なしのトラックの経路に、0 の係数の足し算などを差し込まない。 ミュートのトラックなど既存の経路も変えない
- 比較の設定はプロジェクトにもアプリの設定にも保存せず、Undo の履歴に入れず、ドキュメントの変更 (保存していない変更の印) にならない。 起動時は比較なし・左右で比較はオフ。 プロジェクトの新規・開く・復旧で変えない
- 「オリジナル」は、ツールバーの一覧と「再生」メニューのどちらでも選べない (無効の項目として並べる)
- 補正前の音は、歌ってみたボーカルのトラックの読み込んだ音源をそのまま読んだ音 (`TrackPlayback::whole_source` と同じ列)。 手で直した値・補正の値・無音にした音符・ピッチカーブ・揺れのどれも当てない。 フェードと開始位置補正はそのトラックと同じに当てる
- 左右で比較のモノラル化は `(left + right) * 0.5` (モノラルの音源は左右に同じ値なので、そのままの値になる)
- 切り替えは 10 ms (`crossfade_frames`)、直線。 再生を止めず、再生位置を変えない。 比較だけを変えたスナップショットの作り直しで、トラックの `input_version` を変えない
- オーディオのコールバックの中でメモリを確保しない (既存の realtime テストの規則)
- 既存のテストの期待値 (literal) は、`### 以前の feature からの意図した変更` に当たるテスト (Task 1 に列挙) を除いて変えない。 `x10_added_and_removed_tracks_switch_without_a_crossfade`・`x10_an_input_version_change_switches_without_a_crossfade` を含む
- 依存ライブラリを足さない
- 書き出しは作らない (Phase 3)

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| 比較の設定を持つ場所 | vox-core の再生の状態 (`playback.rs`。 ループの `is_looping`/`set_loop` と同じ置き方。 ドキュメントの外)。 `Session` に `compare_target()`・`set_compare_target(CompareTarget)`・`split_compare()`・`set_split_compare(bool)` を置く。 設定を変えたら、再生のスナップショットを今のドキュメントから作り直す (`rebuild(document, document, …)` の経路。 `input_version` は変わらない) |
| スナップショットへの渡し方 | 補正前のために別の `TrackPlayback` を足さない (足すと組にならず、フェードなしで始まる・止まるため。 また `TrackId` を鍵にする箇所が多い)。 `TrackPlayback` に `uncorrected: Option<Arc<[PlaybackSegment]>>` と `compare: CompareRoute` を加える。 判断の記録: `docs/thoughts/2026-12-15-f078-compare-in-track-playback.md` |
| 切り替えのフェード | 比較の形 (`compare`) か補正前の列の有無が変わるトラックを、`needs_crossfade` が真にする。 切り替えの間、そのトラックの寄与は「古い形と古い係数で出した音 × (1 − r) + 新しい形と新しい係数で出した音 × r」(r = 経過 ÷ 長さ。 経過 0 は古い方そのもの、経過が長さ以上は新しい方そのもの)。 形が変わらないトラックは今の切り替えのまま。 足した・消したトラック (`TrackPlayback` そのもの) がフェードなしで始まる・止まる今の仕組みは変えない |
| `CompareTarget`・`SplitCompare` の型の置き場所 | `CompareTarget` (`None`・`Uncorrected`・`Original`) は vox-core (`playback.rs` か新しい `compare.rs`)。 左右で比較は `bool` (`split_compare`)。 エンジンには UI の設定でなく出力の形 `CompareRoute` (`Off`・`Overlay`・`Split`) を vox-engine の `snapshot.rs` に置く。 vox-core が設定とトラックの役割から `CompareRoute` を決める (歌ってみたボーカルで、比較対象が `Uncorrected` なら、左右で比較のオン・オフで `Split`・`Overlay`。 それ以外は `Off`。 `Original` は UI で選べないが、来たら `Off`)。 glossary の `SplitCompare` の行を `split_compare` に改め、`CompareRoute` の行を加える |
| 「再生」メニューの「比較して聴く」の形 | サブメニューの中にラジオの項目 3 つ (比較なし・補正前・オリジナル)。 オリジナルは無効。 選んでいる項目に印。 `menu_items` に `radio_item(ui, label, enabled, selected) -> bool` がなければ足す (`check_item` と同じ作り)。 「左右で比較」は `check_item` |
| 期待値を変えるテスト | `app_tests/toolbar.rs` の `b6_compare_parts_are_disabled` (有効であること、オリジナルは無効に改め、名前も改める)。 `app_tests/toolbar.rs` の `b12_only_the_expected_toolbar_parts_are_enabled` (有効な部品の集合に「比較なし」「左右で比較」を加える。 実装中に見つかり、ユーザーの承認を得て加えた)。 `app_tests/menu.rs` の「再生」メニューの無効の項目の一覧 (415〜428 行付近) と、無効のサブメニューの表 (1118〜1129 行付近)。 当たる行は `git grep -n "比較" crates/vox-app/src/app_tests` で確かめる。 これら以外の期待値は変えない |
| 検証の手段 | すべて `cargo test`。 U1〜U3 は vox-app の app_tests (egui_kittest)。 U2 の保存・Undo は vox-core の Session のテストと app_tests。 A1 は既存のヌルテスト (`crates/vox-core/src/null_tests.rs`) と新しいエンジンのテスト。 A2〜A4 は vox-engine のテスト (`engine/compare_tests.rs` を新しく作る) と vox-core のテスト (スナップショットの中身)。 D1 は grep |

## Review Focus

1. 出力と違うサンプルレートの歌ってみたボーカル (例: 44.1 kHz の音源、48 kHz の出力)。 リサンプラーを通る経路でも A2・A3・A4 が成り立つこと (補正前の流れも同じ位置から読む)。 各 Task のテストに、リサンプルするトラックの場合を入れる
2. モノラルの歌ってみたボーカルを左右で比較 (補正前を左、補正後を右。 モノラルの音源は 1 チャンネルでも出力は左右で違う値になる)
3. 比較なしで、左右で比較だけをオン・オフ: 出力はビット単位で同じで、切り替え (`needs_crossfade`) も起きない
4. ミュートのトラック、ソロで聞こえないトラック、開始位置補正・フェードのあるトラックの補正前の音
5. 比較の設定だけを変えたスナップショットで、`input_version` が変わらず、切り替え中に次の設定が来ても (`candidate` で待つ) 位置が飛ばない

---

### Task 1: 比較の設定と部品 (U1〜U3)

**Files:**
- Create/Modify: `crates/vox-core/src/playback.rs` (または `crates/vox-core/src/compare.rs`)、`crates/vox-core/src/session.rs` (の公開の口)、`crates/vox-core/src/lib.rs`
- Modify: `crates/vox-app/src/toolbar.rs` (先頭の説明も)、`crates/vox-app/src/app/menu.rs`、`crates/vox-app/src/menu_items.rs`、`ToolbarCommand` と、それを処理する `VoxApp` の箇所
- Modify: `docs/glossary.md` (`CompareTarget`・`split_compare`・`CompareRoute` の行)
- Test: `crates/vox-app/src/app_tests/toolbar.rs`、`crates/vox-app/src/app_tests/menu.rs`、vox-core の Session のテスト

**Interfaces:**
- Produces: `vox_core::CompareTarget { None, Uncorrected, Original }` (`Default` は `None`)、`Session::compare_target() -> CompareTarget`、`Session::set_compare_target(CompareTarget)`、`Session::split_compare() -> bool`、`Session::set_split_compare(bool)`。 `ToolbarCommand::SetCompareTarget(CompareTarget)`、`ToolbarCommand::SetSplitCompare(bool)`

- [ ] **Step 1: テストを書く**
  - `b6_compare_parts_are_enabled_and_original_is_disabled` (旧 `b6_compare_parts_are_disabled` を改める): 一覧と「左右で比較」のチェックが有効。 一覧を開くと「比較なし」「補正前」が選べ、「オリジナル」は無効
  - u1: ツールバーの一覧で「補正前」を選ぶと、`session.compare_target() == CompareTarget::Uncorrected` で、「再生」メニューの「比較して聴く」の「補正前」に印が付く。 メニューで「比較なし」を選ぶとツールバーの一覧の表示が「比較なし」。 「左右で比較」もツールバー → メニュー、メニュー → ツールバーの両方向で同じ値になる
  - u1: 比較なしのときも「左右で比較」をオンにできる
  - u2: 比較の設定を変えても、Undo の履歴の数、保存していない変更の印 (`is_dirty` に当たるもの)、ドキュメントの値が変わらない。 保存したプロジェクトのファイルの中身にも比較の設定の文字が出ない
  - u2: 起動直後は `CompareTarget::None`・`split_compare() == false`。 補正前・オンにしてから、プロジェクトの新規・開く・復旧をしても、補正前・オンのまま
  - u3: オリジナル音源のトラックを読み込んだ状態でも、ツールバーの一覧とメニューの「オリジナル」が無効 (クリックしても値が変わらない)
  - 歌ってみたボーカルのトラックがないときも部品が有効
  - menu.rs の「再生」メニューの無効の項目の一覧から「左右で比較」を外し、無効のサブメニューの表から「比較して聴く」を外す (期待値を改める)。 メニューの項目の並び (ラベルの順) の期待値は変えない
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (上の Interfaces。 比較の設定の変更は、この Task ではスナップショットを作り直さなくてよい (Task 2 で作り直す))。 toolbar.rs の先頭の説明の「比較の部品は Phase 1 では無効」を改める。 glossary の行を改める
- [ ] **Step 4:** `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all`
- [ ] **Step 5:** コミット `feat: 「比較して聴く」の部品と比較の設定を有効にする`

### Task 2: 補正前を重ねて流す (A1・A2)

**Files:**
- Modify: `crates/vox-engine/src/snapshot.rs` (`TrackPlayback` の 2 つの項目、`CompareRoute`、`TrackInput`)、`crates/vox-engine/src/mixer.rs`、`crates/vox-engine/src/resample.rs` (補正前の流れのリサンプラー)、必要なら `engine.rs`・`prefetch.rs`
- Modify: `crates/vox-core/src/playback.rs` (`rebuild` で補正前の列と `CompareRoute` を載せる、比較の設定を変えたら作り直す、補正前の流れのリサンプラーを用意する)
- Create: `crates/vox-engine/src/engine/compare_tests.rs`
- Test: vox-core の再生のテスト (`playback_tests.rs` か `render_playback_tests.rs`)

**Interfaces:**
- Consumes: Task 1 の `CompareTarget`・`Session` の口
- Produces: `vox_engine::CompareRoute { Off, Overlay, Split }` (`Default` は `Off`)、`TrackPlayback::uncorrected: Option<Arc<[PlaybackSegment]>>`、`TrackPlayback::compare: CompareRoute`。 `compare == Off` のときは `uncorrected == None`。 既存の `TrackPlayback { .. }` の構築は `uncorrected: None, compare: CompareRoute::Off` を足す

- [ ] **Step 1: テストを書く**
  - エンジン: 同じレートのトラック、`Overlay`、補正後の列と補正前の列が違う中身のとき、出力の各フレームが「補正後の列だけの出力」+「補正前の列だけを同じ `TrackMix` (音量・パン・フェード・開始位置補正) で流した出力」に一致する (許容誤差 1e-6。 足す順の丸め)。 開始位置補正とフェードのあるトラックでも
  - エンジン: 上と同じことを、出力と違うレート (44.1 kHz のトラック、48 kHz の出力) で (補正前の流れは補正後と同じ出力のフレームの位置から読む)
  - エンジン: `audible` が偽 (係数 0) のトラックの補正前の音は足されない (出力が補正後だけと同じ)
  - エンジン: `compare == Off` のトラックの出力が、`uncorrected` と `compare` の項目を足す前と同じ (既存のテストがそのまま通ることと、新しいテストで `to_bits` の一致)
  - vox-core: 比較対象 `Uncorrected` のとき、歌ってみたボーカルのトラックだけ `compare == Overlay` で、`uncorrected` の列が `whole_source` (要素 1 つ、`Source`、範囲 `[0, 音源のフレーム数)`) であり、手で直した音符・補正のある音符があってもそうである。 カラオケ音源などほかの役割のトラックは `Off`・`None`
  - vox-core: 比較の設定だけを変えて作り直したスナップショットで、各トラックの `input_version` が変わらない
  - vox-core: 比較なしのとき、左右で比較のオン・オフでスナップショットが変わらない (全トラック `Off`・`None`)
  - 既存のヌルテスト (`null_tests.rs`) が期待値を変えずに通る (A1)
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**
  - `Overlay` の寄与: 補正後のフレーム (l, r) と補正前のフレーム (ul, ur) に同じ係数 (`left_gain`・`right_gain`) を掛けて足す。 補正前の列は、補正後と同じ `TrackMix` の開始位置補正とフェードで読む
  - リサンプルするトラックでは、補正前の流れに別のリサンプラーの状態を使う (補正後のリサンプラーと同じチャンネル数・レート)。 リサンプラーはコールバックの外で作って渡す既存の仕組み (受け渡し・予備) に乗せる。 置き場のスロットの鍵に「補正後か補正前か」を加える。 補正前のリサンプラーがまだ届いていないスナップショットは、既存の `can_adopt` と同じく、届くまで採用を待つ
  - `Off` のトラックの経路は変えない
- [ ] **Step 4:** テストと clippy と fmt
- [ ] **Step 5:** コミット `feat: 比較対象が補正前のとき補正前の音を重ねて流す`

### Task 3: 左右で比較 (A3)

**Files:**
- Modify: `crates/vox-engine/src/mixer.rs`、`crates/vox-engine/src/resample.rs`、`crates/vox-core/src/playback.rs`
- Test: `crates/vox-engine/src/engine/compare_tests.rs`、vox-core の再生のテスト

**Interfaces:**
- Consumes: Task 2 の `CompareRoute`・`uncorrected`

- [ ] **Step 1: テストを書く**
  - エンジン: `Split` のトラック (ステレオ) の寄与: 左 = `(ul + ur) * 0.5 * left_gain`、右 = `(l + r) * 0.5 * right_gain` (literal の値の入力で、期待値を literal で)
  - エンジン: モノラルのトラックで、左 = 補正前のサンプル × `left_gain`、右 = 補正後のサンプル × `right_gain` (左右で違う値)
  - エンジン: 上の 2 つを、出力と違うレートのトラックで (許容誤差は既存のリサンプルのテストと同じ考え方で、同じ入力をリサンプルした値との比較)
  - エンジン: `Split` のトラックと `Off` のトラック (カラオケ音源) を一緒に流すと、`Off` のトラックの寄与は左右とも今と同じ
  - vox-core: 比較対象 `Uncorrected` で左右で比較がオンのとき、歌ってみたボーカルのトラックは `compare == Split` で、`mix` の係数がパンを使わない値 (`TrackMix::new(volume_db, 0.0, audible, …)` と同じ。 パン 0.7 のトラックでも左右の係数が同じ)。 ほかの役割のトラックの `mix` はパンを使ったまま
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (Global Constraints のモノラル化の式。 補正前と補正後をそれぞれのリサンプラーで出してから左右に振る)
- [ ] **Step 4:** テストと clippy と fmt
- [ ] **Step 5:** コミット `feat: 左右で比較で補正前を左、補正後を右に流す`

### Task 4: 再生中の切り替え (A4)

**Files:**
- Modify: `crates/vox-engine/src/snapshot.rs` (`needs_crossfade`)、`crates/vox-engine/src/mixer.rs`、`crates/vox-engine/src/resample.rs`
- Test: `crates/vox-engine/src/engine/compare_tests.rs`、vox-core の再生のテスト

- [ ] **Step 1: テストを書く**
  - `needs_crossfade`: `compare` が違う (Off → Overlay、Overlay → Split、Split → Off) と真。 `uncorrected` の有無が違うと真。 同じなら今と同じ判定
  - エンジン (再生中、同じレート): Off → Overlay で、切り替えの最初のフレームは古い出力そのもの、`crossfade_frames` 目以降は新しい出力そのもの、その間は「古い × (1 − r) + 新しい × r」(r = 経過 ÷ 長さ。 許容誤差 1e-6)。 再生位置が切り替えの前後で連続する (止まらず飛ばない)
  - エンジン: Overlay → Off (補正前の音のフェードアウト)、Overlay → Split、Split → Overlay で同じ
  - エンジン: 上を出力と違うレートのトラックで (補正前の流れのリサンプラーは、切り替えの始まりの位置から読み始める)
  - エンジン: 比較なしのまま左右で比較だけを変えたスナップショット (どのトラックも `Off`) では切り替えが起きない (`needs_crossfade` が偽で、出力はビット単位で同じ)
  - 既存の `x10_*` を含む切り替えのテストが期待値を変えずに通る
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (`## 実装計画で決めること` の「切り替えのフェード」の式。 形が変わらないトラックは今の経路)
- [ ] **Step 4:** テストと clippy と fmt
- [ ] **Step 5:** コミット `feat: 比較の切り替えを 10 ms でつなぐ`

### Task 5: 文書 (D1)

**Files:**
- Modify: `docs/spec.md` (`## トラックと再生` の「補正後との比較」)、`docs/tech-spec.md` (216 行付近)

- [ ] **Step 1:** spec.md に、補正前の音の決め方 (読み込んだ音源のまま)、左右で比較のときのパン (使わない) とステレオの扱い (左右の平均)、ほかのトラックの扱い (今と同じ左右)、設定を保存しないこと、再生中の切り替え (止めない、10 ms)、オリジナルは Phase 4 まで選べないことを書く
- [ ] **Step 2:** tech-spec.md に、比較の設定の置き場 (vox-core の再生の状態、ドキュメントの外)、スナップショットへの渡し方 (`TrackPlayback::uncorrected`・`compare`、`CompareRoute`)、左右で比較の出力の組み立て (モノラル化の式、係数)、補正前の流れのリサンプラー、切り替えのフェードを書く
- [ ] **Step 3:** `git grep -n "Phase 1 では無効" crates/vox-app/src/toolbar.rs` が 0 行。 glossary の `CompareTarget`・`split_compare`・`CompareRoute` の行が実装の名前と一致
- [ ] **Step 4:** コミット `docs: 比較して聴くの補正前と左右で比較を書く`
