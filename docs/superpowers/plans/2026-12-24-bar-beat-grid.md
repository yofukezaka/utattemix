# 小節と拍の線と今の位置 Implementation Plan (#259)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** テンポの値から小節と拍を求め、タイムラインとボーカル編集の線、時間ルーラーの小節番号、ツールバーの今の位置として表示する。

**Architecture:** 格子の規則は vox-model の `Grid` だけが持つ。 `Grid` は、区切りの列・起点の出力時刻・拍子から作り、出力時刻で答える。 vox-core の `Session::grid` が今の版 (ドラッグの仮の版を含む) から作り、vox-app は、間引きと描画だけを行う。

**Tech Stack:** Rust、egui 0.38、vox-model、vox-core、vox-app (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f131-bar-beat-grid.md`。 規則の正本は `docs/superpowers/specs/2026-12-22-phase3-tempo-key-offset-design.md` の `## 合意要件` 3・10〜12・23、`### テンポの区切りと格子`、`### 文言`

## Global Constraints

- 1 拍は拍子の分母の音符。 BPM は拍子によらず 1 分あたりの 4 分音符の数。 6/8 の 1 小節は 8 分音符 6 つ
- 時刻は出力時刻の `Seconds` で返し、フレームには丸めない。 線にボーカルの時間マップは通さない
- 線は波形・音符・ピッチカーブより後ろ。 小節の頭は拍より濃い
- 線の間引き: 拍の間隔が 10 px 以上なら拍と小節の頭。 拍が 10 px 未満で小節が 10 px 以上なら小節の頭だけ。 小節が 10 px 未満なら、小節番号 1 から数えて 2・4・8…小節おきで、間隔が 10 px 以上になる最小の 2 の累乗。 番号のない小節の頭は 1 から前へ同じ間隔で数える。 区切りごとに、その区切りの BPM で決める
- 小節番号の間引き: 48 px 以上になる最小の 2 の累乗おき。 区切りごと。 区切りの境をはさむ 2 つの番号が 48 px 未満なら、前の区切りの側を省く
- 時間ルーラーは 40 px。 上の段は今の目盛りのまま、下の段が小節番号。 テンポがないとき、線を消しているときも 40 px
- 文言: `12 小節 3 拍`、`—`、`114 BPM 推定`、`114 BPM`、`— BPM`、`4/4`、`小節と拍の線`。 BPM は四捨五入で小数第 2 位まで、末尾の 0 を省く
- 線の表示の状態は、プロジェクトにもアプリの設定にも保存せず、ドキュメントの差し替えで変えない。 起動時は表示
- 音符・波形・当たり判定・クリックとドラッグの動きは変えない
- 既存のテストは、feature doc の `### 以前の feature からの意図した変更` の 3 種類だけを直す。 それ以外の理由で落ちたら、直さずに報告する
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない

## Review Focus

- 保存したファイルの BPM が極端に大きい (`1e300`) か小さい: 固まらず、メモリも使い切らない (Task 1、2)
- 10 分の曲を最も縮小する・最も拡大する: 線の本数が画面の幅に比例する範囲に収まる (Task 2)
- 短い区切りが並び、拍を 1 つも持たない区切りがある: 番号が通しのまま、同じ拍が 2 度出ない (Task 1)
- 再生中に小節が 9 → 10 → 100 と進む: ツールバーの後ろの部品が動かない (Task 3)
- 起点のカラオケが参照切れ: 線の位置が変わらない (Task 2)

## `## 実装計画で決めること` への答え

- **線の色と太さ:** 太さ 1 px。 白の半透明で、拍は `from_white_alpha(18)`、小節の頭は `from_white_alpha(56)`。 レーンの 2 色とボーカル編集の段の 3 色のどの背景でも、同じ濃さの差になるため
- **2 つの段の高さ:** 上 24 px (今の目盛りの描き方のまま)、下 16 px
- **ツールバーの幅:** 今の規則 (左から詰めて置き、比較の部品は右端から置く) のまま。 小節の欄だけ、`999 小節 6 拍` が入る最小の幅を持たせる。 内側の幅 1280 px で、最も長い表示でも比較の部品に重ならないことをテストで確かめる
- **名前とテストの置き場所:** 各 Task

判断の理由は `docs/thoughts/2026-12-24-f131-plan-decisions.md` に置く。

---

### Task 1: 格子 (vox-model、vox-core)

**Files:** Create: `crates/vox-model/src/grid.rs` (テストを含む)。 Modify: `crates/vox-model/src/tempo.rs`、`lib.rs`、`crates/vox-core/src/tempo_edit.rs`、`session.rs`、`lib.rs`。 Test: `grid.rs` の `mod tests`、`tempo_edit_tests.rs`

**Interfaces:**
- Produces (vox-model。 すべて `lib.rs` から公開):
  - `pub const SAME_TIME_SECONDS: f64 = 1e-6;` を `tempo.rs` に移し、`tempo_edit.rs` は読み込んで使う
  - `TempoSections::index_at(&self, time: Seconds) -> usize` (起点からの秒を含む区切り。 始まり − 1 µs から含む)。 `tempo_edit::locate` もこれを使う
  - `TimeSignature::beats_per_bar(self) -> u32` (2・3・4・5・6)、`TimeSignature::beat_note(self) -> u32` (4・4・4・4・8)
  - `pub struct GridBeat { pub at: Seconds, pub bar: Option<u32>, pub beat: u32 }` (`beat` は 1 から。 1 が小節の頭)
  - `pub struct GridPosition { pub bar: Option<u32>, pub beat: u32 }`
  - `pub struct Grid`。 `Grid::new(sections: &TempoSections, origin: Seconds, time_signature: TimeSignature) -> Grid`
  - `Grid::beats_in(&self, range: Range<Seconds>) -> Vec<GridBeat>` (契約 1。 `range.start <= at < range.end`)
  - `Grid::position_at(&self, at: Seconds) -> GridPosition` (契約 2)
  - `Grid::quarter_at(&self, at: Seconds) -> Seconds` (契約 3)、`Grid::bpm_at(&self, at: Seconds) -> f64`
  - `Grid::section_count(&self) -> usize`、`Grid::beat_seconds(&self, section: usize) -> f64`、`Grid::bar_seconds(&self, section: usize) -> f64`
  - `Grid::section_beats_in(&self, section: usize, range: Range<Seconds>) -> Vec<GridBeat>`
  - `Grid::section_bars_in(&self, section: usize, range: Range<Seconds>, every: u64) -> Vec<GridBeat>` (`every` 小節おきの頭)
- Produces (vox-core): `Session::grid(&self) -> Option<Grid>`。 `Session::document` の版から作る。 テンポがないか、起点の秒が求められなければ `None`

決まり:
1. 計算は起点からの秒で行い、返すときに起点の出力時刻を足す。 渡された出力時刻からは引く
2. 拍 k は `小節の頭の時刻 + k × 拍の長さ` (足し込まず、毎回掛ける)。 区切りの範囲は [始まり, 次の始まり)。 両端とも 1 µs 前までを同じ時刻とみなす
3. 後ろの区切りから順に、残る拍を決める。 区切りの拍のうち、後ろに残っている最初の拍まで「その区切りの半拍」未満のものを除く (1 µs の幅を認め、ちょうど半拍は残す)。 残る拍がない区切りは飛ばし、その先の最初の拍と比べる
4. 小節の頭を通しで数える。 起点を含む区切りの半拍前 (1 µs の幅を認める) 以降で最初の、残っている小節の頭が 1。 それより前は 0、−1… と数え、公開する `bar` は `None`。 区切りごとに最初と最後の番号を `new` で求めておき、範囲を頭から数えない
5. 拍の `bar` は、その拍以前の最後の小節の頭の番号。 区切りが小節の途中から始まるときは、前の区切りの小節の番号を引き継ぐ。 `beat` は、その区切りの小節の中の順番
6. `position_at` は、時刻 (+1 µs) 以前の最後の残っている拍。 `quarter_at`・`bpm_at` は `index_at` の区切り
7. `every` 小節おきは、番号 − 1 が `every` の倍数 (`rem_euclid`) の頭。 目的の番号へ直接とび、返す数だけの手間で終える
8. 番号の計算は飽和させ、あふれで panic しない

- [ ] **Step 1: 落ちるテストを書く** (起点は、書いていなければ 0 秒)
  - B1: 120 BPM、小節の頭 0 で、範囲 [0, 3) の拍の時刻・小節・番号。 2/4 は 0.5 秒おきで 1 小節 1.0 秒、3/4 は 1.5 秒、4/4 は 2.0 秒、5/4 は 2.5 秒、6/8 は 0.25 秒おきで 1 小節 1.5 秒・番号 1〜6。 `quarter_at` は 5 つとも 0.5。 90 BPM の `quarter_at` は 2/3 秒 (差 1e-12 以内)
  - B2: 120 BPM 4/4。 小節の頭 −0.25 は、そこが小節 1。 小節の頭 −0.26 は、そこに番号がなく 1.74 が小節 1。 起点 10 秒でも同じ (9.75、9.74)。 小節 1 より前の拍は `bar` が `None` で、`beat` は 1〜4
  - B3: 120 BPM (小節の頭 0) と、始まり 9・小節の頭 9・60 BPM の 2 つの区切り。 8 が小節 5、9 が小節 6、13 が小節 7。 8.5 (4 分音符 1 つ前) は小節 5 の 2 拍目。 [0, 20) の列を literal で比べる
  - B3 の境: 2 つ目の始まりと小節の頭が 9.25 なら拍 9.0 は残る。 9.2499 なら 9.0 は入らず 8.5 は残る
  - 残る拍がない区切り: 120 BPM、始まり 9.1・小節の頭 9.1・6 BPM の区切り (拍は 9.1 の 1 つ)、始まり 9.2・小節の頭 9.2・120 BPM。 literal の列で比べ、番号が通しで、時刻が増える順。 小節の頭が区切りの範囲の外で拍が 1 つもない区切りの例も 1 つ
  - 小節の途中から始まる区切り: 始まり 9、小節の頭 10、60 BPM 4/4。 9 は前の区切りの小節 5 のままで 4 拍目、10 が小節 6 の 1 拍目
  - 列と `position_at` の一致: 上のすべての格子で、列の各拍の時刻と、次の拍の 1/48000 秒前の `position_at` が、その拍と同じ。 `position_at(9.0)` と `position_at(9.0 − 1/48000)`、`quarter_at` は 9.0 で 1.0、9.0 − 1/48000 で 0.5
  - `section_bars_in` の `every` 2 と 4: 小節の頭 5 秒 (番号のない頭が 3 つ以上並ぶ起点) で、番号 1・3・5 と、番号のない側は 1 から 2 つずつ前
  - 極端な値: BPM `1e300` と `f64::MIN_POSITIVE`、小節の頭 `±1e300` で、`new`・`position_at`・`section_bars_in` (範囲 0〜1 秒、`every` は 1 << 40) がすぐ返り、panic しない
  - `TempoSections::index_at`: 始まりちょうどと、その 2 µs 前
  - `Session::grid`: テンポなしで `None`。 カラオケの開始位置を動かすトランザクションの途中・確定の後・元に戻した後に、拍の時刻が同じ量だけ動く。 起点のカラオケの音源が参照切れでも `Some`
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-model -p vox-core` が通る
- [ ] **Step 5:** `feat: テンポから小節と拍の格子を求める (#259)` でコミットする

---

### Task 2: 線、小節番号、「表示」メニュー (vox-app)

**Files:** Create: `crates/vox-app/src/grid_lines.rs` (テストを含む)、`app_tests/bar_lines.rs`。 Modify: `time_axis.rs`、`timeline.rs`、`vocal_editor_view.rs`、`app.rs`、`app/menu.rs`、`main.rs`、`app_tests.rs`、時間ルーラーの高さと「表示」メニューの並びを直書きしたテスト

**Interfaces:**
- Consumes: Task 1 の `Session::grid`、`Grid::{section_count, beat_seconds, bar_seconds, section_beats_in, section_bars_in}`、`GridBeat`
- Produces:
  - `RULER_HEIGHT = 40.0`、`RULER_TIME_ROW_HEIGHT: f64 = 24.0` (`time_axis.rs`)
  - `grid_lines::GridLine { x: f64, bar: bool }`、`visible_grid_lines(grid: &Grid, axis: &TimeAxis) -> Vec<GridLine>`、`visible_bar_numbers(grid: &Grid, axis: &TimeAxis) -> Vec<(f64, u32)>` (x は表示の左端から)
  - `grid_lines::paint_lines(painter: &Painter, area: Rect, lines: &[GridLine])`、`BEAT_LINE_COLOR`、`BAR_LINE_COLOR`
  - `VoxApp` の `show_grid_lines: bool` (起動時は真。 保存しない)
  - `timeline::paint` と `VocalEditorView` に、線の列を参照で渡す。 番号は `timeline::paint` だけに渡す

決まり:
1. 線は 1 フレームに 1 回だけ求め、タイムラインとボーカル編集で同じ列を使う。 x が 0 以上、表示幅未満のもの
2. タイムラインでは、すべてのレーンの背景と区切り線の後、波形より前に、レーンの表示領域の上端から下端まで引く。 レーンのない下の部分にも引く
3. ボーカル編集では、段の背景と無声区間の帯の後、半透明の音符より前に、音符の領域の上端から下端まで引く。 声の大きさの欄には引かない。 表示対象がなければ、今と同じく背景だけにする
4. 間引きの 2 の累乗が 2^52 を超える区切りは、線も番号も出さない
5. 番号は、x が −48 以上、表示幅 + 48 未満の範囲で求めて右の区切りから順に間隔を見て、x が表示幅未満のものを返す。 文字は x + 3 px から、下の段の上端 + 1 px に、時刻のラベルと同じ大きさと色で描く。 番号のない小節の頭には出さない
6. 上の段の目盛りの線は、上端から 16〜24 px のまま
7. メニューは「声の大きさ」の次。 外すと線と番号を出さない

- [ ] **Step 1: 落ちるテストを書く**
  - B5 (`grid_lines.rs`。 120 BPM 4/4、小節の頭 0): 20 px/秒で拍と小節、19.9 で小節だけ、5 で小節だけ、4.9 で小節 1・3・5…、0.5 で 16 小節おき。 小節の頭が起点より後ろで、番号のない頭も 1 から同じ間隔。 テンポの違う 2 つの区切り (120 と 60) で、12 px/秒のとき前は小節だけ、後ろは拍も出る
  - B7 (同): 24 px/秒ですべての番号、23.9 で 1・3・5…。 120 BPM の後に始まりと小節の頭が 10 の区切りがあり 24 px/秒なら、8 秒と 10 秒の番号が両方出る。 始まりと小節の頭が 9.99 なら 8 秒の番号が省かれ、9.99 の番号は残る
  - 極端な BPM (`1e300`、`f64::MIN_POSITIVE`) で空か数本で、すぐ返る。 10 分・400 BPM の 6/8 を 0.5 px/秒と 65536 px/秒、幅 3840 で、線が 385 本以下
  - B4 (`bar_lines.rs`): 描いた図形から、2 つの場所の線の x が同じで、色と太さが literal のとおり。 図形の順で、線が波形・音符・カーブより前 (背後)、レーンの背景より後
  - B6: テンポがなければ線の色の図形がない。 音符を手で動かしても線の x は同じ
  - B7: ルーラーの高さ 40、トラック一覧の見出しも 40、下の段の y に番号の文字。 上の段の時刻の文字の位置は今と同じ。 下の段のクリックで再生位置がその x の時刻になり、下の段のドラッグで範囲選択になる
  - B10: 起動時はチェックあり。 外すと 2 か所の線と番号が消え、ルーラーは 40 px のまま。 履歴の数と、保存していない変更の印は同じ。 新規・開くでは変わらない。 保存したファイルとアプリの設定に出ない (「声の大きさ」の今のテストと同じ場面)
  - B11: カラオケ 1 個と 2 個で、1 つ目のカラオケの帯を右へ 50 px ドラッグしている途中、離した後に線が 50 px 右、元に戻すと元の位置。 2 つ目を動かしても線は同じ。 1 つ目を消した後は線の位置が同じで、2 つ目を動かすと一緒に動く
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装し、高さとメニューの並びの既存のテストを直す
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 5:** `feat: 小節と拍の線と小節番号を表示する (#259)` でコミットする

---

### Task 3: ツールバーと文書

**Files:** Modify: `crates/vox-app/src/toolbar.rs`、`app.rs`、`app_tests/toolbar.rs`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces:**
- Consumes: `Session::grid`、`Grid::{position_at, bpm_at}`、`GridPosition`、`TimeSignature::name`
- Produces: `ToolbarState` に `bar_beat: String`、`bpm: String`、`time_signature: &'static str`。 `toolbar::format_bar_beat(position: Option<GridPosition>) -> String`、`toolbar::format_bpm(bpm: Option<f64>, estimated: bool) -> String`

決まり: 再生位置は `Session::playhead_seconds`。 「推定」は、テンポの判定値があり、手の値がないとき。 線を消していても出す。 値は文字だけの読み取り専用の欄のまま。

- [ ] **Step 1: 落ちるテストを書く**
  - B8: 120 BPM 4/4 で、再生位置 2 秒は `2 小節 1 拍`、その 1 フレーム前は `1 小節 4 拍`。 番号のない所は `—`。 テンポなしは `—` と `— BPM`、拍子は `4/4`。 6/8 にすると `6/8` と拍の番号 6 まで。 再生中 (偽のデバイス) に進めると変わる
  - B9: 区切りの境の前後で BPM が替わる。 判定値だけなら `114 BPM 推定`、手の値があれば `114 BPM`。 `format_bpm` は 114.0→`114`、113.5→`113.5`、113.254→`113.25`、120.125→`120.13`、119.996→`120`
  - B10 の残り: 線を消しても、ツールバーは同じ
  - 幅: 小節が 9・10・100 のとき、BPM の欄の左端が同じ。 内側の幅 1280 px で `100 小節 6 拍` と `120.25 BPM 推定` を出しても、キーの選択の右端が「比較して聴く」の左端より左
  - 並びの既存のテストは、`—` が小節の 1 つ、`4/4` が BPM の右でキーの左になるように直す
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4 (B12): 文書を直す。**
  - `docs/spec.md`: ツールバー (小節・BPM・拍子の表示と `推定`)、`小節・拍のグリッドとテンポマップを表示する` の項目 (線、間引き、カラオケと一緒に動く)、時間ルーラーの 2 段、「表示」メニューの項目
  - `docs/tech-spec.md`: 格子の契約と規則 (残す拍、番号、1 µs の幅)、時間ルーラーの段、線の描く順と間引き
  - `docs/glossary.md`: 拍、小節、`Grid` (今の説明は 3 連などの細かさを含む。 細かさは 4 回目が足すと書く)、小節番号、小節と拍の線
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 6:** `feat: ツールバーに今の小節と拍、BPM、拍子を出す (#259)` でコミットする
