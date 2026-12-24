# 細かさの線と狙う線 Implementation Plan (#265)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 有効なテンポから細かさごとの線を求め、音符のまとまりごとに、合わせる線か「動かさない」を返す純粋な計算を作る。

**Architecture:** 線の規則は vox-model の `grid.rs` だけが持つ。 拍と同じ `SectionBeats` と `choose_beats` を、1 つの線の間隔を長さにして使い回す。 まとまりと狙う線は vox-core の `beat_target.rs`、`自動` の推定は `beat_estimate.rs` に置く。 画面・音・保存形式・コマンドは変えない。

**Tech Stack:** Rust、vox-model、vox-core (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f136-beat-target.md`。 規則と数値の正本は `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` の `### 言葉`・`### 線と推定`・`### 数値`

## Global Constraints

- 線は、区切りの小節の頭 + 4 分音符の長さ × (4 分 1、8 分 1/2、8 分 3 連 1/3、16 分 1/4、16 分 3 連 1/6) の整数倍。 6/8 でも 4 分音符から数える。 `自動` は 16 分と同じ線
- 前の区切りの線のうち、次の区切りの最初の線まで、前の区切りの線の間隔の半分未満のものは入れない
- 時刻は出力時刻の `Seconds`。 フレームには丸めない。 補正前の位置は `src.start` + 開始位置補正で、`timing` の値は見ない
- 短い音符は 100 ms 未満 (ちょうどは短くない)。 動かさない差は 20 ms 未満 (ちょうどは動かす)。 確信は 0.7 以上で動かす。 推定に要るまとまりは 20 個以上
- 推定の初期値: w = 0.4・0.1・0.4・0.1、sd = 40 ms、b = 0、u = 0.1。 w に足す数 2、b は ±40 ms、sd は 12〜70 ms、u は 0.02〜0.5、40 回
- 同じ入力からは、ビット単位で同じ結果を返す (乱数、`HashMap` の順、並列を使わない)
- 既存の `Grid` の関数の意味と結果、既存のテストは変えない。 既存のテストが落ちたら、直さずに報告する
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない
- `unwrap`・`expect`・`panic!` の扱いは、そのクレートの既存のコードと lint に合わせる

## Review Focus

- 保存したファイルの BPM が極端 (`1e300`、`1e-300`) で、隣の区切りの線の間隔と大きく違う: 固まらず、メモリも使い切らない (Task 1)
- 線を 1 本も持たない短い区切りが続く所の音符: 候補の線が、その先の区切りから集まる (Task 1)
- 長い曲で、時刻の丸めの誤差 (`10.02 − 10.0 < 0.02`) のため、ちょうど 20 ms の音符が「動かさない」になる: ならない (Task 2)
- 音符が 0 個、またはすべて無音のトラック: panic せず、`自動` は「推定できない」(Task 2、3)
- すべての音符が線から遠く、確信がどれも 0 に近い: 0 で割った値が出ず、「動かさない」か「推定できない」になる (Task 3)

## `## 実装計画で決めること` への答え

- **型と関数の名前、置くモジュール:** 各 Task の Interfaces
- **区切りの境の近くで候補の線 8 本を集める方法:** `ResolutionLines::around` が、その時刻を含まない側へ区切りの列を 1 つずつたどり、足りない本数だけ区切りから取る。 時刻の窓を広げて探す方法は、極端な BPM の区切りで線の数があふれるので使わない
- **「以前」「より後ろ」と 1 µs の幅:** `around` は、線の時刻を `at` とそのまま比べる。 20 ms の境と、2 つの線の中間の判定だけ、`SAME_TIME_SECONDS` (1 µs) の幅で「ちょうど」とみなす。 1 フレーム (192 kHz で約 5 µs) より小さく、フレームで表せる位置の判定は変わらない
- **確信が同じ候補:** 後ろの線にする (`自動` 以外で同じ距離のときと同じ)
- **返す推定の値:** 40 回目の 3 で更新した後の w・b・sd・u。 確信は 40 回目の 2 の値
- **合成した列と乱数の種:** xorshift64 と Box–Muller をテストの中に置く。 種は 1・2・3 の 3 つで、すべての種で成り立つことを確かめる
- **各検証項目の具体値と、テストの置き場所:** 各 Task

判断の理由は `docs/thoughts/2026-12-25-f136-plan-decisions.md` に置く。

---

### Task 1: 細かさの線 (vox-model)

**Files:** Modify: `crates/vox-model/src/grid.rs`、`crates/vox-model/src/lib.rs`。 Test: `grid.rs` の `mod tests`、`crates/vox-core/src/tempo_edit_tests.rs` (H3)

**Interfaces:**
- Produces (vox-model の `lib.rs` から公開。 vox-core の `lib.rs` の再公開にも加える):
  - `pub enum BeatResolution { Auto, Quarter, Eighth, EighthTriplet, Sixteenth, SixteenthTriplet }`。 `Debug, Clone, Copy, PartialEq, Eq, Default`、既定は `Auto`。 `pub const ALL: [BeatResolution; 6]` (この順)、`pub fn lines_per_quarter(self) -> u32` (`Auto` は 4。 ほかは 1・2・3・4・6)
  - `pub struct ResolutionLine { pub at: Seconds, pub section: usize, pub index: i64 }`。 `index` は区切りの `bar_start` の線を 0 とする番号で、前は負。 `Debug, Clone, Copy, PartialEq`
  - `pub struct ResolutionLines` (`Debug, Clone`)
    - `lines_in(&self, range: Range<Seconds>) -> Vec<ResolutionLine>`: `start <= at < end`、早い順
    - `around(&self, at: Seconds, each_side: usize) -> Vec<ResolutionLine>`: `at` 以前の最後の `each_side` 本と、`at` より後ろの最初の `each_side` 本を、早い順に 1 列で返す
  - `Grid::resolution_lines(&self, resolution: BeatResolution) -> ResolutionLines`
  - `Grid::lines_in(&self, range: Range<Seconds>, resolution: BeatResolution) -> Vec<ResolutionLine>` (feature doc の「範囲と細かさから線を返す関数」。 `resolution_lines(resolution).lines_in(range)`)

**作り方:** `SectionBeats` の `length` を `quarter_seconds(bpm) / lines_per_quarter` にして `choose_beats` を通す。 拍と同じ半分の規則・1 µs の幅・残る線のない区切りの飛ばし方がそのまま当たる。 範囲の番号は `Grid::indices_in` と同じ求め方にし、二重に書かずに共有する。 `around` の 1 回の手間は、区切りの数と返す数に比例させる。

- [ ] **Step 1: 失敗するテストを書く** (`grid.rs` の `mod tests`。 名前は `h1_`・`h2_` で始める)
  - `h1`: 120 BPM・起点 0・`bar_start` 0 で、5 つの拍子 × 5 つの細かさについて `lines_in(0.0..1.0)` の時刻が literal の列と一致する (4 分 `0, 0.5`。 8 分 `0, 0.25, 0.5, 0.75`。 8 分 3 連は 1/6 秒おき 6 本。 16 分は 0.125 おき 8 本。 16 分 3 連は 1/12 秒おき 12 本)。 `index` は 0 から。 小節の頭 (2/4 は 1.0、3/4・6/8 は 1.5、4/4 は 2.0、5/4 は 2.5 秒おき) が、2 小節目と 3 小節目でも線にある。 `Auto` の列は `Sixteenth` の列と等しい。 `lines_per_quarter` と `Default` の値
  - `h1`: 範囲の始まりちょうどの線は入り、終わりちょうどの線は入らない。 空の範囲は空
  - `h2`: `[None 120 BPM bar 0.0] + [9.0 から 60 BPM bar 9.0]` の 8 分で、9.0 の前は 0.25 おき、後は 0.5 おき。 `section` が 0 と 1。 9.0 ちょうどの線は区切り 1 だけに 1 本
  - `h2`: 近さの境。 前の区切りが 120 BPM の 4 分 (間隔 0.5、半分 0.25) で、次の区切りの最初の線を、前の線の 0.25 秒後ちょうど (前の線は残る) と、0.25 秒 − 1 フレーム後 (前の線は入らない) に置く
  - `h2`: 最初の区切りの `bar_start` より前に線があり、`index` が負
  - `around`: 区切りの境の直前・ちょうど・直後で、`each_side = 4` の 8 本が literal と一致する。 `at` ちょうどの線は前の 4 本に入る。 線を持たない短い区切りをはさんでも 8 本になる。 `each_side = 0` は空
  - 極端な BPM (`1e300` と `1e-300` を隣り合わせに置く両方の順) で、`around(_, 4)` が 8 本以下をすぐに返し、早い順に並ぶ
  - `tempo_edit_tests.rs`: 判定値 120・手の値 90 のとき手の値の線、手の値がなければ判定値の線、テンポがなければ `Session::grid` が `None`。 カラオケの開始位置補正を 24000 フレーム動かすと、線が 0.5 秒動く (`h3_` で始める)
- [ ] **Step 2: 落ちることを確かめる** Run: `cargo test -p vox-model grid` Expected: 新しいテストが FAIL
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる** Run: `cargo test -p vox-model` と `cargo test -p vox-core tempo_edit` Expected: すべて PASS
- [ ] **Step 5: コミット** `feat: 細かさごとの線を格子から求める (#265)`

### Task 2: まとまりと、最も近い線 (vox-core)

**Files:** Create: `crates/vox-core/src/beat_target.rs`、`crates/vox-core/src/beat_target_tests.rs`。 Modify: `crates/vox-core/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 の `Grid::resolution_lines`・`ResolutionLines::around`・`ResolutionLine`・`BeatResolution`。 `TrackTimebase::seconds_at_source`、`SAME_TIME_SECONDS`
- Produces (`lib.rs` から公開):
  - `pub struct NoteCluster { pub notes: Range<usize>, pub muted: bool }` (`notes` は渡した列の中の位置)
  - `pub fn note_clusters(notes: &[&Note], sample_rate: u32) -> Vec<NoteCluster>`
  - `pub enum BeatTarget { Line(Seconds), Stay, NoAim }`。 `NoAim` は無音のまとまりだけ
  - `pub struct ClusterTarget { pub cluster: NoteCluster, pub target: BeatTarget, pub confidence: Option<f64> }`。 `confidence` は `自動` で推定できたときの、無音でないまとまりだけ `Some`
  - `pub enum TargetStatus { Found, NoTempo, CannotEstimate }`。 `Found` でないとき、無音でないまとまりはすべて `Stay`
  - `pub struct BeatTargets { pub status: TargetStatus, pub clusters: Vec<ClusterTarget>, pub estimate: Option<BeatEstimate> }` (`BeatEstimate` は Task 3。 Task 2 では `estimate` を置かず、Task 3 で足す)
  - `pub fn beat_targets(notes: &[&Note], timebase: TrackTimebase, grid: Option<&Grid>, resolution: BeatResolution) -> BeatTargets` (Task 3 で引数 `settings: &EstimateSettings` を最後に足す)
- Task 2 では `Auto` を `CannotEstimate` で返す。 Task 3 が置き換える。 コードには仮の実装と分かるコメントを残さず、報告に書く

**規則:** 音符 i が前のまとまりに入るのは、前の音符と間が 0 フレームで、i の長さ (`src`) が 100 ms 未満で、i も前の音符も無音でなく、どちらも `timing.manual` を持たないときだけ。 100 ms との比較は整数で行う (`len * 10 < sample_rate`)。 差の判定は先頭の音符だけで行う。

- [ ] **Step 1: 失敗するテストを書く** (`beat_target_tests.rs`。 48 kHz、120 BPM、起点 0 が基本)
  - `h4`: 16 分の線 1.0 と 1.125 のちょうど中間 1.0625 秒 (51000 フレーム) は後ろの 1.125、1 フレーム前 (50999) は 1.0、1 フレーム後 (51001) は 1.125。 5 つの細かさのそれぞれで、最も近い線になる音符を 1 つずつ
  - `h4`: 開始位置補正 −4800・0・+4800 フレームで、同じ `src` の音符の狙う線が、出力時刻で最も近い線になる (literal)
  - `h4`: `src.start` を直した音符 (`boundaries_edited` が真) は、直した位置に最も近い線
  - `h5`: 長さ 4800 フレーム (100 ms) は先頭、4799 は前のまとまりに入る。 続く短い音符も入る。 間が 0 フレームと 1 フレーム。 44.1 kHz の 4410 と 4409 も確かめる
  - `h5`: 無音の音符の前後、手で決めた音符の前後で切れる。 手で決めた音符のすぐ後ろの短い音符と、無音の音符のすぐ後ろの短い音符は先頭になり、後ろの短い音符を従える。 列の最初の短い音符も先頭になる
  - `h5`: 無音のまとまりは `NoAim`、動かさないまとまりは `Stay`。 テンポがないときと `CannotEstimate` のときも、無音は `NoAim`
  - `h6`: 差が 960 フレーム (20 ms) ちょうどは `Line`、959 は `Stay`。 線の前と後ろの両方で、1 秒・10 秒・600 秒の近くの 3 か所。 後ろの短い音符の差は結果を変えない。 `timing.manual` を付けても、同じ音符 1 つのまとまりの狙う線は変わらない
  - `h3`: `grid` が `None` なら `NoTempo` で、どのまとまりにも `Line` がない
  - 音符が 0 個、すべて無音: panic しない
- [ ] **Step 2: 落ちることを確かめる** Run: `cargo test -p vox-core beat_target` Expected: FAIL
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる** Run: `cargo test -p vox-core beat_target` Expected: PASS
- [ ] **Step 5: コミット** `feat: 音符のまとまりと、手で選んだ細かさの狙う線を求める (#265)`

### Task 3: `自動` の推定 (vox-core)

**Files:** Create: `crates/vox-core/src/beat_estimate.rs`、`crates/vox-core/src/beat_estimate_tests.rs`。 Modify: `beat_target.rs`、`beat_target_tests.rs` (引数の追加と、20 ms の境の `自動` の件)、`lib.rs`

**Interfaces:**
- Consumes: Task 1 の `ResolutionLines::around(_, 4)`、`Grid::quarter_at`。 Task 2 の `NoteCluster`・`BeatTargets`
- Produces (`lib.rs` から公開):
  - `pub struct EstimateSettings { pub min_clusters: usize, pub min_confidence: f64, pub weights: [f64; 4], pub spread: f64, pub bias: f64, pub unrelated: f64, pub weight_prior: f64, pub bias_limit: f64, pub spread_range: (f64, f64), pub unrelated_range: (f64, f64), pub iterations: usize }` (時間は秒)。 `Default` が Global Constraints の初期値。 数値はここにだけ書く
  - `pub struct BeatEstimate { pub weights: [f64; 4], pub spread: f64, pub bias: f64, pub unrelated: f64 }` (秒)
  - `beat_targets(notes, timebase, grid, resolution, settings: &EstimateSettings) -> BeatTargets` と、`BeatTargets::estimate: Option<BeatEstimate>` (`自動` で推定できたときだけ `Some`)

**式:** design doc の `### 線と推定` の 1〜5 のとおり。 4 分の中の位置は `index.rem_euclid(4)`。 4 分音符の長さは `Grid::quarter_at(補正前の位置)`。 使うのは無音でないすべてのまとまり (手で決めた音符も含む)。 途中で有限でない値が出たら `CannotEstimate`。 最も確信の高い候補が `min_confidence` 以上なら、20 ms の境を通して `Line` か `Stay`、未満なら `Stay`。

- [ ] **Step 1: 失敗するテストを書く** (`beat_estimate_tests.rs`)
  - `h7`: 120 BPM・400 まとまり。 線の 4 つの位置を 0.45・0.05・0.45・0.05 の割合で選び、正規乱数 30 ms と、全体の遅れ 0・+25・−25 ms でずらす。 種 1・2・3 のすべてで、`Line` を返したまとまりのうち、もとの線と一致する割合が、同じ列に `Sixteenth` を使ったときの割合より高い。 確信が 0.7 以上のまとまりは全体の半分 (200) 以上 (少しだけ選んで割合を上げていないことの確かめ。 `Line` の数で数えないのは、20 ms の境で動かないまとまりが、ばらつき 30 ms では約半分あるため)。 `bias` が与えた遅れの ±8 ms 以内
  - `h8`: 既定の `min_confidence` が 0.7。 ある列の 1 つのまとまりの確信 c (20 ms 以上ずれたもの) を結果から取り、`min_confidence` を c にすると `Line`、c の次に大きい `f64` にすると `Stay`。 既定の 0.7 をはさむ 2 つのまとまり (確信が 0.7 未満と以上) が列の中にあり、前者が `Stay`、後者が `Line`
  - `h9`: 無音でないまとまりが 20 個で `Found`、19 個で `CannotEstimate`。 無音のまとまりを 5 個足しても 19 個のまま。 短い音符が続いて音符が 20 個以上でも、まとまりが 19 個なら `CannotEstimate`。 19 個でも `Sixteenth` なら `Line` を返す
  - `h10`: 範囲の両端に当たる列をそれぞれ作り、literal と比べる: `bias` = 0.04 と −0.04、`spread` = 0.012 と 0.07、`unrelated` = 0.02 と 0.5。 どの列でも `weights` は 4 つとも 0 より大きく、合計は 1 ± 1e-12。 すべて同じ位置、線にちょうど乗る列、一様な乱数の列、3000 秒・10000 まとまりの列で panic しない
  - `h11`: 同じ入力の 2 回の結果が、確信・推定の値・狙う線のすべてで `to_bits` まで等しい。 120 → 90 BPM の区切りをまたぐ列で、区切りの始まりちょうどと 1 フレーム前のまとまりの狙う線が、その位置の区切りの線になる (literal)
  - `h6`: `自動` でも、差が 960 フレームは `Line`、959 は `Stay`
  - 極端な BPM (`1e-300`)、確信がどれも 0 になる列: panic せず、どのまとまりにも有限でない時刻の `Line` がない
- [ ] **Step 2: 落ちることを確かめる** Run: `cargo test -p vox-core beat_` Expected: FAIL
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる** Run: `cargo test -p vox-core beat_` Expected: PASS。 追加したテストの合計は 10 秒以内
- [ ] **Step 5: コミット** `feat: 歌全体から狙う線を推定する (#265)`

### Task 4: 文書

**Files:** Create: `docs/adr/0047-beat-target-estimation.md`。 Modify: `docs/adr/README.md` (一覧があれば)、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: ADR 0047 を書く。** 狙う線の推定の手法と、最も近い線に寄せる方法を既定にしない理由。 材料は design doc の `## 背景` の測定、`### 線と推定`、`## 検討した代替案`。 測っていないこと (2 曲だけ、製品の処理ではない、耳で確かめていない) と、数値は f140 で確定することも書く。 `- 対象クレート: なし`
- [ ] **Step 2: tech-spec を直す。** `### 小節と拍の格子（Grid）` に細かさの線、その後ろに、まとまりと狙う線の推定の節。 まだどの画面からも使っていないことを書く
- [ ] **Step 3: glossary を直す。** 細かさ、細かさの線、まとまり、狙う線、確信を足す。 グリッドの行の「8分、16分、3連などの細かさは Phase 3 の 4 回目が足す」を、細かさの線との違いに改める。 小節と拍の線 (画面の線) との違いも分かるようにする
- [ ] **Step 4: 確かめる。** Run: `pwsh scripts/check-adr.ps1` Expected: 最後の行が `True`。 書いた名前がコードにあることを `grep` で確かめる
- [ ] **Step 5: コミット** `docs: 細かさの線と狙う線の推定を文書に書く (#265)`

## 検証項目との対応

| 検証項目 | Task |
| --- | --- |
| H1、H2 | 1 |
| H3 | 1 (線)、2 (狙う線) |
| H4、H5 | 2 |
| H6 | 2 (手で選んだ細かさ)、3 (`自動`) |
| H7〜H11 | 3 |
| H12 | 4 |
