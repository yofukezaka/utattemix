# タイミングの試聴のコマンド (f114) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 手元の歌声の音符を動かした WAV を書き出す開発用コマンド `shift_timing` を作り、ユーザーの試聴で時間マップとレンダリングの数値を確定する。

**Architecture:**
- 本体は `vox_core::dev::shift_timing` に置き、`examples/shift_timing.rs` は薄い入口にする (`shift_vocal` と同じ形)。
- 解析は `shift_vocal::prepare` と同じ手順で行う。
- 音は次の順で作る。
  1. 変更を音符の `timing.manual` と `center.manual` に入れる。
  2. `resolve_time_map` で時間マップを作る。
  3. `plan_time_segments` で計画を作る。
  4. 計画の各要素を `PsolaRenderer`・`PsolaTimeRenderer`・`render_gap`・音源の参照で作り、出力時刻に並べる。
- 出力の安全の規則は `shift_vocal` から共有の部品に移し、2 つのコマンドで使う。

**Tech Stack:** Rust、vox-model (`time_map`)、vox-render (`time_plan`・`time_render`・`gap_render`)、vox-analysis、vox-io。

**Spec:** [f114](../specs/2026-12-22-f114-timing-listening-command.md)。 試聴のやり直しは [短い間](../specs/2026-12-23-short-gap-design.md) と [有声の子音](../specs/2026-12-23-voiced-consonant-design.md) の design doc。 数値は design doc [Phase 3 の 1 回目](../specs/2026-12-22-phase3-time-foundation-design.md) の `### 数値`、順番と試聴の追加は [Phase 3 の後始末](../specs/2026-12-22-phase3-followups-design.md)。

## Global Constraints

- **アプリの画面には何も足さない。** コードは `crates/vox-core/src/dev/` と `crates/vox-core/examples/` と、そのテストに置く。
- **出力の WAV**
  - 入力と同じサンプルレート・チャンネル数・フレーム数で、32-bit float にする。
  - 音は f113 の計画とレンダラーで作る。
- **安全の規則** (`shift_vocal` と同じ)
  - 何も書かずに 0 でない終了コードで終わるのは、次のどれかのとき。
    - 出力がリポジトリの作業ツリーの中 (main のチェックアウトを含む) にある
    - 出力が入力と同じ
    - 出力がすでにある
    - 出力がネットワークのパス
    - 出力の親フォルダがない
    - 引数が誤っている
    - 入力を読めない
    - ない音符の番号を指定した
  - 入力のファイルは変えない。
- **数値**
  - 既定値は `TimeMapParams::default()` と `TimeRenderParams::default()` の 1 か所に置く。
  - 出だしと残す母音の長さは変えられない (合意要件の値)。
- **数値の確定** (Task 8)
  - f112 の `### 品質テスト` の基準は変えない。
  - 規則の見直しが要ると分かったら、本 feature では直さず、設計ステージに戻す。
- **手元の音源**
  - 音源、試聴の音、分布を測るコードはコミットしない ([docs/test-audio.md](../../test-audio.md))。
  - 計画・記録・PR・Issue には、音源のファイル名・曲名・パスを書かない。
  - 歌声は f160 の記録と同じく「1 本目」「2 本目」「3 本目」と呼ぶ。
- エラーの文は日本語で書き、標準エラーに出す。 `shift_vocal` の文言に揃える。

## 実装計画で決めること (f114) への答え

### 引数の書き方

- `shift_timing list <ボーカル>`
  - 音符の一覧を標準出力に出す。
- `shift_timing render <ボーカル> <出力> <変更>... [数値の引数]...`
  - 変更を反映した WAV を書く。

**変更** は `<番号>:<移動量 ms>:<長さの変化量 ms>[:<移調量 セント>]` と書く。

- 例: `12:-30:0`、`12:0:40:-1200`
- 番号は一覧の番号で、1 から始まり、全フレーズを時刻の順に通して数える。
- 移動量と長さの変化量は、ミリ秒の整数 (負を許す) とする。 フレーム数への換算は `(|ms| × rate + 500) / 1000` に符号を付けたもので、`time_map::params::lengths` と同じ四捨五入である。
- 移調量は −1200 以上 1200 以下の整数とする (`parse_shift` を使う)。 省いたときは音高を変えない。
- 次のときは引数の誤りにする。
  - 同じ番号を 2 回指定した
  - 変更が 1 つもない
  - 変えた後の開始が負になる
  - 変えた後の長さが 1 フレーム未満になる

**数値の引数** は、比べる候補のある値と伸縮の判定の範囲だけを受ける。

| 引数 | 書き方 | 写す先 |
| --- | --- | --- |
| `--consonant-max-ms` | 正の整数 | `TimeMapParams::consonant_max_ms` |
| `--quiet-range-db` | 正の実数 | `TimeMapParams::quiet_range_db` |
| `--repeat-ms` | `MIN-MAX` (MIN ≤ MAX、正の整数) | `TimeRenderParams::repeat_min_ms`・`repeat_max_ms` |
| `--stretch-range` | `MIN-MAX` (0 < MIN ≤ 1 ≤ MAX) | `TimeMapParams::stretch_min`・`stretch_max` |
| `--short-gap-max-ms` | 0 以上の整数 (0 は短い間なし) | `TimeMapParams::short_gap_max_ms` |

- 同じ引数を 2 回書く、知らない引数を書く、値が読めない、のどれも引数の誤りにする。
- `TimeMapParams::joint_ms` と `TimeRenderParams::joint_ms` は、どちらも既定値 (5) のままにする。

### 一覧と結果の書式

出力は、タブ区切りの見出しの行と値の行にする。

**一覧** の列は次のとおり。

| 列 | 値 |
| --- | --- |
| `番号` | 1 から始まる番号 |
| `開始 (s)` | 小数 3 桁 |
| `長さ (ms)` | 小数 1 桁 |
| `前の間 (ms)` | 前の音符の終わりから、この音符の始まりまで (小数 1 桁) |
| `後ろの間 (ms)` | この音符の終わりから、次の音符の始まりまで (小数 1 桁) |

- くっついていれば `0.0` と出す。 最初と最後の音符の、相手のない側は `-` と出す。
- 時刻はすべて有効値 (`timing.effective()`) の元音源時刻で数える。

**書き出し** の後の結果は、表を 2 つ、空行で区切って出す。

- **音符の表**: 変更した音符と、解決した位置か長さが値から変わった音符。 列は次のとおり。
  - `番号`
  - `開始 (s)` と `長さ (ms)`: 解決した後の値
  - `伸縮比`: 小数 3 桁。 伸縮がなければ `-`
  - `開始が値と違う`: `start_differs` を `yes`/`no` で出す
  - `長さが値と違う`: `len_differs` を `yes`/`no` で出す
  - `範囲の外`: `out_of_range` を `yes`/`no` で出す
- **間の表**: 時間マップの区分のうち `GapShrink`・`GapExtend` の区分。 列は次のとおり。
  - `元の開始 (s)`
  - `元の長さ (ms)`
  - `出力の開始 (s)`
  - `変わった長さ (ms)`: 出力の長さ − 元の長さ

### エラーの文言

`shift_vocal` の文言を使う (「入力を読めません: …」「出力のファイルが…」)。 足す文言は次のとおり。

- 「使い方: …」
- 「変更の書き方が誤っています: <変更>」
- 「ない音符の番号です: <番号> (音符は <数> 個)」
- 「同じ音符の番号を 2 回指定しています: <番号>」
- 「変えた後の長さが 1 フレームより短くなります: <番号>」
- 「変えた後の開始が音源の前になります: <番号>」
- 「数値の引数が誤っています: <引数>」

### 安全の規則のコードの分け方と、ほかの 2 条件のテスト

- `shift_vocal.rs` の次の部品を、新しい `crates/vox-core/src/dev/safe_output.rs` に移す。 中身は変えない。
  - `repository_folders`
  - `common_git_dir`
  - `is_network_path`
  - `resolve_output`
  - `wav_f32_bytes`
  - `read_input`
  - `run` の中の「出力の確かめ」と「`create_new` で書く」の部分
- 移した部品に、2 つの関数を足す。
  - `check_paths(input, output, workspace_root) -> Result<(PathBuf, PathBuf), String>`: 実体の入力と出力のパスを返す。
  - `write_new_wav(output_resolved, output_display, channels, sample_rate, samples) -> Result<(), String>`
- 2 つのコマンドは、どちらもこの 2 つの関数を呼ぶ。
- **ネットワークのパス** と **出力の親フォルダがない** の 2 条件は、`safe_output` のテストで直接確かめる。 `shift_timing` のテストでは繰り返さない。 2 つのコマンドが同じ関数を通ることで足りるとする。
- 既存の `shift_vocal` のテストは、移した先でそのまま通す。

### 分布を測る手元のコードと記録のファイル名

- 分布を測るコードは scratchpad の下に置き、コミットしない。 今の `resolve_time_map` を、全部の音符を 1 つずつ前後に動かした入力で呼び、区分と内部の長さを集める。
  - 内部の値 (直前の子音とみなす部分の長さ、最も静かな所の長さ、持ち越した端数) が公開の型から読めなければ、時間マップのモジュールのテストの位置 (`#[cfg(test)]`) に、一時的な測る関数を置いて測る。 その関数は、測った後に消し、コミットしない。
- 記録は `docs/thoughts/2026-12-23-f114-timing-listening.md` とする。
- 分布は分位 (5%・25%・50%・75%・95%) と最小・最大で書く。

### 試聴に使う音符の選び方と、書き出すファイルの数

試聴の材料は Task 5 で作る。 歌声は 3 本 (f160 と同じ対応) である。

| 区分 | 選び方 | 数 |
| --- | --- | --- |
| くっついた音符を前・後ろへ | 前と後ろの間が 0 の音符を、−40 ms と +40 ms 動かす | 2 本 × 2 |
| 間のある音符を前・後ろへ | 前の間が 100 ms 以上の音符を、−60 ms と +60 ms 動かす | 2 本 × 2 |
| 縮める・伸ばす | 300 ms 以上の音符を 0.55・0.5・0.45 倍と 1.8・2.0・2.2 倍の長さにする | 1 本 × 6 |
| 間を縮める・延ばす | ブレスで埋まった間 (前の間 150 ms 以上) の後ろの音符を、−80 ms と +80 ms 動かす。 1 ホップ (約 5 ms) の間の後ろの音符を +40 ms 動かす | 1 本 × 3 |
| 音高の変更と合わせる | 間のある音符を +60 ms 動かして −300 セント | 1 |
| 比べる候補 | 「間を縮める・延ばす」の 3 件を、`--consonant-max-ms 30`・`80`、`--quiet-range-db 3`、`--repeat-ms` の 2 通り (`10-30`、`30-80`) で作る | 3 × 5 |
| #289 で変わった音 | 音高だけ: −300・−700・−1200 セント、+300・+700 セント。 時間の編集と下げ: +60 ms と −700 セント、1.5 倍と −1200 セント | 7 |

- 1 本で選べないときは、ほかの歌声から選ぶ。 合計は約 40 ファイルである。
- 置き場所は `test-audio/local/f114/` (gitignore されている) とする。
- 一覧 (`list.md`) には、1 ファイルごとに次のものを書く。
  - 番号
  - 何本目の歌声か
  - 区分
  - 変更
  - 数値の引数
  - 曲の中の時刻
  - コマンドが出した結果
- 書き出しは歌声 1 本分の全体だが、聴く所は一覧の時刻で示す。

### 各検証項目の具体値と、テストの置き場所

テストは `crates/vox-core/tests/shift_timing.rs` (結合テスト) と、`dev/shift_timing.rs` と `dev/safe_output.rs` の `#[cfg(test)]` に置く。 合成の歌声は `vox_testkit::signal::note_sequence` で作る。

**音符の並び**

| 音符 | 長さ | 前の間 | 音 |
| --- | --- | --- | --- |
| 1 | 400 ms | - | 220 Hz |
| 2 | 400 ms | 0 (くっつく) | 247 Hz |
| 3 | 400 ms | 150 ms | 262 Hz |

- 前後に 300 ms の無音を置く。 48000 Hz で、モノラルとステレオを作る。
- 解析して 3 つにならない並びなら、近い並びに直して、テストのコメントに書く。

**L1**

- 一覧の行の値を、テストの中で `analyze_vocal` から求めた音符 (同じ手順) と比べる。 比べる値は、開始・長さ・間を、出力と同じ丸めで文字列にしたもの。
- 2 番目の音符の前の間が `0.0` であることを確かめる。

**L2**

- 変更 `2:+30:0`・`3:0:+80:-300` で書き出す。
- 出力の WAV のヘッダー (32-bit float、レート、チャンネル数、フレーム数) を確かめる。
- サンプルを、テストの中で直接組み立てた計画とレンダリングの結果とビット単位で比べる。 組み立ては `tests/time_rendering_quality.rs` の `render` と同じ手順で、コマンドのコードを通さない。
- モノラルとステレオの両方で確かめる。

**L3**

- 変更 `1:0:0`・`2:0:0` で書き出し、出力のサンプルが入力とビット単位で同じであることを確かめる。

**L4**

- L2 の書き出しの標準出力を読む。 解決した開始・長さ・伸縮比・2 つの印・範囲の外・間の表を、テストの中で求めた `resolve_time_map` の結果を同じ書式にしたものと比べる。
- `--stretch-range` の境界を確かめる。 伸縮比がちょうど MAX になる変更で、`範囲の外` が `no` になる。 MAX を 0.01 下げると `yes` になる。
- `--consonant-max-ms 30` と既定で、間の表か書き出しのサンプルが変わる。

**L5**

- 次の場合ごとに、0 でない終了と、出力のファイルがないこと (すでにある場合は中身が変わらないこと) を確かめる。
  - 作業ツリーの中 (`env!("CARGO_MANIFEST_DIR")` の下)
  - 入力と同じ
  - すでにある
  - 引数の誤り (変更の書き方・数値の引数・使い方)
  - 読めない入力
  - ない音符の番号 (4)
- 入力のファイルのバイト列が、前と後で同じであることを確かめる。
- テストは `run(args, workspace_root)` を直接呼び、`Err` を確かめる。 終了コードは example の `main` が `Err` を `ExitCode::FAILURE` にすることで保つ (`shift_vocal` と同じ形)。

## Review Focus

1. 番号の数え方が、一覧と書き出しで食い違う (フレーズをまたぐ音符)。 L1 と L2 の変更に、2 つ目のフレーズの音符を含める (音符 3 は 150 ms の間の後ろなので別のフレーズになる見込み。 ならなければテストで確かめる)。
2. 負のミリ秒の換算で、四捨五入の向きが正と違う。 `-30 ms` と `+30 ms` が同じ大きさのフレーム数になることをテストする。
3. 移調量を指定しない音符の `center.manual` が、`None` のまま残らない (計画が音を作る音符にしてしまう)。 移調量を省いた変更では `center.manual` を触らないことと、L3 のビット一致で確かめる。
4. 出力が作業ツリーの中かの判定が、`shift_vocal` から移した後に変わる。 既存の `shift_vocal` のテストを移した先でそのまま通し、`shift_timing` でも作業ツリーの中のテストを置く。
5. 計画の要素を並べたときに、隙間か重なりがある。 組み立ての関数で、要素が [0, N) を隙間なく覆わなければ `Err` にし、テストで確かめる。

---

### Task 1: 安全の規則を共有の部品に分ける

**Files:**
- Create: `crates/vox-core/src/dev/safe_output.rs`
- Modify: `crates/vox-core/src/dev/shift_vocal.rs`、`crates/vox-core/src/dev/mod.rs`、`crates/vox-core/src/dev/measure_downshift.rs` (`read_input` の参照)

**Interfaces:**
- Produces:
  - `pub(crate) fn check_paths(input: &Path, output: &Path, workspace_root: &Path) -> Result<(PathBuf, PathBuf), String>`
  - `pub(crate) fn write_new_wav(output_resolved: &Path, output_display: &Path, channels: u16, sample_rate: u32, samples: &[f32]) -> Result<(), String>`
  - `pub(crate) fn read_input(path: &Path) -> Result<(Vec<f32>, AudioFormat), String>`

- [ ] **Step 1:** `safe_output` のテストを書く。
  - ネットワークのパス (UNC) を拒む。
  - 出力の親フォルダがないときに拒む。
  - 作業ツリーの中を拒む。
  - すでにあるファイルを拒む。
  - 入力と同じファイルを拒む。
  - 書いた WAV を読み戻すと、同じサンプルになる。
- [ ] **Step 2:** テストが、関数がないことで落ちるのを確かめる。
- [ ] **Step 3:** 部品を移し、`shift_vocal::run` と `measure_downshift` を新しい関数に切り替える。 文言と順序は変えない。
- [ ] **Step 4:** `cargo test -p vox-core` を通す。 既存の `shift_vocal` のテストもすべて通ることを確かめる。
- [ ] **Step 5:** コミットする (`refactor: 試聴のコマンドの出力の安全の規則を共有の部品に分ける`)。

### Task 2: 一覧 (`shift_timing list`)

**Files:**
- Create: `crates/vox-core/src/dev/shift_timing.rs`、`crates/vox-core/examples/shift_timing.rs`、`crates/vox-core/tests/shift_timing.rs`
- Modify: `crates/vox-core/src/dev/mod.rs`、`crates/vox-core/src/dev/shift_vocal.rs` (解析の手順を共有するなら)

**Interfaces:**
- Produces:
  - `pub fn run(args: &[String], workspace_root: &Path) -> Result<String, String>`: 標準出力に出す文を返す。 書き出しも同じ関数で行う。
  - `pub struct Analyzed { pub sample_rate: u32, pub channels: u16, pub frames: AnalysisFrames, pub pitch_marks: PitchMarks, pub phrases: Vec<Arc<Phrase>> }`
  - `pub fn analyze(samples: &[f32], channels: u16, sample_rate: u32) -> Result<Analyzed, String>`: `shift_vocal::prepare` と同じ解析の手順。 音符は変えない。 共通部分は `shift_vocal` と分け合ってよい。
  - `pub fn list_table(analyzed: &Analyzed) -> String`

- [ ] **Step 1:** L1 のテストを書く (上の具体値)。
- [ ] **Step 2:** テストが落ちるのを確かめる。
- [ ] **Step 3:** 実装する。
  - example の `main` は、`Ok` を標準出力に出して 0 で、`Err` を標準エラーに出して 1 で終わる。
  - ワークスペースのルートは `shift_vocal` の example と同じ方法で求める。
- [ ] **Step 4:** テストを通す。
- [ ] **Step 5:** コミットする (`feat: タイミングの試聴のコマンドで音符の一覧を出す`)。

### Task 3: 書き出し (`shift_timing render`)

**Files:**
- Modify: `crates/vox-core/src/dev/shift_timing.rs`、`crates/vox-core/tests/shift_timing.rs`

**Interfaces:**
- Consumes: Task 1 の `check_paths`・`write_new_wav`・`read_input`。 Task 2 の `Analyzed`・`analyze`。
- Produces:
  - `pub struct NoteEdit { pub number: usize, pub shift_ms: i32, pub len_delta_ms: i32, pub cents: Option<i32> }`
  - `pub fn parse_edit(text: &str) -> Result<NoteEdit, String>`
  - `pub fn apply_edits(analyzed: &Analyzed, edits: &[NoteEdit]) -> Result<Vec<Arc<Phrase>>, String>`
  - `pub fn render_track(samples: &[f32], analyzed: &Analyzed, phrases: &[Arc<Phrase>], map_params: &TimeMapParams, render_params: &TimeRenderParams) -> Result<(Vec<f32>, TimeMap), String>`
  - `render_track` の組み立ての手順は、`tests/time_rendering_quality.rs` の `render` と同じにする。 ただし `assert` は `Err` にする。

- [ ] **Step 1:** テストを書く。
  - L2 と L3 (上の具体値)
  - L5 (ない音符の番号を含む)
  - `parse_edit` の単体テスト: 正しい書き方、4 つ目を省く、数でない、欠けている、`-30` と `+30` のフレーム数の大きさが同じ
  - Review Focus の 3 と 5
- [ ] **Step 2:** テストが落ちるのを確かめる。
- [ ] **Step 3:** 実装する。
  - `apply_edits` は、変更した音符の `timing.manual` を、有効値に移動量と長さの変化量を足した `OutputSpan` にする。
  - 移調量があれば `center.manual` を `base + cents` にする。
  - 書き出しは `check_paths` → `read_input` → `analyze` → `apply_edits` → `render_track` → `write_new_wav` の順に行う。
  - 引数の誤りは、入力を読む前に返す。
- [ ] **Step 4:** テストを通す。
- [ ] **Step 5:** コミットする (`feat: タイミングの試聴のコマンドで音符を動かした音を書き出す`)。

### Task 4: 結果の出力と数値の引数

**Files:**
- Modify: `crates/vox-core/src/dev/shift_timing.rs`、`crates/vox-core/tests/shift_timing.rs`、`crates/vox-core/examples/shift_timing.rs` (doc の使い方)、`docs/glossary.md` (コマンドの名前)

**Interfaces:**
- Consumes: Task 3 の `render_track` と `TimeMap`。
- Produces:
  - `pub fn result_table(analyzed: &Analyzed, edited: &[Arc<Phrase>], edits: &[NoteEdit], map: &TimeMap, sample_rate: u32) -> String`
  - `pub fn parse_params(args: &[String]) -> Result<(TimeMapParams, TimeRenderParams), String>`

- [ ] **Step 1:** テストを書く。
  - L4 (上の具体値)
  - `parse_params` の単体テスト: 4 つの引数、既定値、2 回書く、知らない引数、`MIN-MAX` の誤り (MIN > MAX、0、`--stretch-range 1.2-2`)
- [ ] **Step 2:** テストが落ちるのを確かめる。
- [ ] **Step 3:** 実装する。 `run` が書き出しの後に結果の表を返す。
- [ ] **Step 4:** テストを通す。 `cargo clippy --workspace --all-targets -- -D warnings` も通す。
- [ ] **Step 5:** glossary にコマンドの名前 (`shift_timing`) を加える。
- [ ] **Step 6:** コミットする (`feat: タイミングの試聴のコマンドで解決した位置と間の伸び縮みを出す`)。

### Task 5: 分布を測り、試聴の材料を作る (コミットしない)

**Files:** リポジトリの中は変えない。

- [ ] **Step 1:** 3 本で、`#232` の後の今の解析による分布を測る。 分布を測る手元のコードは上の決め方で作る。 測るのは次のもの。
  - 間の長さ
  - 直前の子音とみなす部分の長さ
  - 最も静かな所の長さ
  - 持ち越した端数の大きさ
- [ ] **Step 2:** 上の選び方で、`test-audio/local/f114/` に試聴の音と `list.md` を作る。 release ビルドで `shift_timing` を使う。
- [ ] **Step 3:** 報告する。 報告に書くものは次のとおり。 ファイル名・パス・曲名は書かない。
  - 分布の数値
  - ファイルの数
  - 一覧の内容 (ファイル名を除く)
- [ ] **Step 4:** (オーケストレーター) f160 の材料と合わせて、試聴の依頼をエスカレーションの経路で出す。 合否が届くまで待つ。

### Task 6: 短い間の上限の引数を足す

1 回目の試聴の不合格 (短い間を延ばす規則) を受けて足した Task である。 main の f164 (#323) と f169 (#322) は取り込んである。

**Files:**
- Modify: `crates/vox-core/src/dev/shift_timing.rs` (`USAGE`、`parse_params` とその説明、`#[cfg(test)]`)
- Modify: `crates/vox-core/examples/shift_timing.rs` (引数の表と例)
- Modify: `crates/vox-core/tests/shift_timing.rs`

**Interfaces:**
- Consumes: `TimeMapParams::short_gap_max_ms: u32` (既定 50。 上限ちょうどの間は短い間)
- Produces: `render` の `--short-gap-max-ms <0 以上の整数>`。 書かなければ既定値。 ほかの数値の引数と同じく、2 回書くと誤り

有声の子音の上限の引数は足さない (f114 に比べる候補がない)。

- [ ] **Step 1: 引数のテストを書く**。 `10`・`50`・`0` が `short_gap_max_ms` に入る。 `-1`・`1.5`・空・値なし・2 回書いたときは「数値の引数が誤っています」で、何も書かない (L5)
- [ ] **Step 2: 結果のテストを書く** (L4)
  - 通しのテスト (`run`): 既存の音符の並び (音符 2 と 3 の間が 150 ms の見込み) で、音符 3 を後ろへ 40 ms 動かす。 上限を解析した間の長さちょうどにすると、間の表に行がなく、音符 2 が 40 ms 伸びる。 1 ms 短くすると、間の表に +40 ms の行が出て、音符 2 は変わらない。 どちらも、標準出力が、同じ数値の `resolve_time_map` の結果を同じ書式にしたものと一致する。 間の長さは、テストの中で解析した値を使う
  - 境界の 1 フレーム: 間が上限のフレーム数ちょうどのときと、1 フレーム長いときで、結果の表が分かれる。 解析の間は 1 ホップ単位なので、`dev/shift_timing.rs` の `#[cfg(test)]` に、手で組んだ音符 (間の長さをフレームで決める) を表の関数に通すテストを置く
- [ ] **Step 3: 失敗を確かめる** `cargo test -p vox-core shift_timing`
- [ ] **Step 4: 実装する**。 使い方の文と、example の表にも足す
- [ ] **Step 5: 通ることを確かめる**。 `cargo test -p vox-core --test shift_timing`、`cargo test -p vox-core --lib dev::`。 L1〜L5 の既存のテストが、main を取り込んだ後もすべて通る。 期待値が main の変更で変わるテストがあれば、直さずに理由を報告する
- [ ] **Step 6: 検査してコミット** fmt、`cargo clippy --workspace --all-targets -- -D warnings`。 `feat: タイミングの試聴のコマンドで短い間の上限を変えられるようにする (#240)`

### Task 7: 2 回目の試聴の材料を作る (コミットしない)

**Files:** リポジトリの中は変えない。 置き場所は main のチェックアウトの `test-audio/local/f114-2/`。 1 回目の `test-audio/local/f114/` は読むだけにする。

聴くものと観点は f114 の `### 試聴のやり直し` の 2 つの表と箇条が正本である。

- [ ] **Step 1:** release ビルドの `shift_timing` で、1 回目の 40 件を同じ引数で作り直し、サンプルを 1 回目と比べる (WAV のデータ部をビット単位で)。 同じ、違う、違うサンプルの範囲 (秒) と最大の差を表にする
- [ ] **Step 2:** f114 の「聴くもの」の表の、残りの行の音符を選んで作る。 数の目安は次のとおりで、条件に合う例がなければ近いものを選び、どう違うかを書く

| 区分 | 選び方 | 目安 |
| --- | --- | --- |
| 短い間 (10 ms を超え 50 ms 以下) | 間の長さの違う 3 か所。 静かな所のない間を 1 つ以上含める。 後ろの音符を前と後ろへ動かし、`--short-gap-max-ms` 50 と 10 で作る | 3 × 2 × 2 |
| 動かない例 | 短い間の隣が伸ばせず、動かない音符 | 1 |
| #322 の 6 か所 | [聴き比べの記録](../../thoughts/2026-12-23-voiced-consonant-listening.md)の後ろの音符を `+40:-40` (終わりは変えない) | 6 |
| 大きく縮める | 有声の子音のある境とない境のそれぞれで、前の音符の伸縮比が 0.5 の少し上のものと、最短の長さの近くのもの | 4 |
| 子音の一部だけが 1:1 | 前の音符が短く、P が子音の長さより短いもの。 伸ばす向きと縮める向き | 2 |
| 子音ではない谷 | しゃくり、フォール、ビブラートの谷が有声の子音とみなされた境で、前の音符を伸び縮みさせたもの | 3 まで。 なければ、探した方法を書く |
| 5 ms の有声の間で端数を戻す所 | 17 か 15 と同じ編集で兼ねられれば足さない | 0〜1 |
| 伸び縮みした母音の後の無声の子音 | 1 回目の編集で兼ねられれば足さない | 0〜1 |
| 比べる候補 | 1 回目の 19〜33 のうち、音が変わったものだけ | Step 1 の結果による |

- [ ] **Step 3:** 聴きやすいように、聴く所だけの短い WAV を作る。 1 件ごとに、元の声と、編集した音を、同じ範囲 (変えた所の 1 秒前から 1 秒後) で切り出す。 50 ms と 10 ms のように比べるものは、同じ番号に並べる。 サンプルが 1 回目と同じもの、ほかの件と同じものは作らず、一覧にそのことを書く
- [ ] **Step 4:** `list.md` に、番号、歌声、区分、変更、数値の引数、曲の中の時刻、短い WAV の中で変わる所の時刻 (秒)、聴く観点、コマンドが出した結果を書く
- [ ] **Step 5:** 報告する。 ファイルの数、1 回目と比べた表、選び方の条件との違い、聴く前に気づいた音の異常 (クリック、無音、2 階差の大きい所)
- [ ] **Step 6:** (オーケストレーター) ユーザーに試聴を依頼し、合否を待つ

### Task 8: 数値を確定し、文書と記録を書く

短い間の上限の扱いは f114 の `### 数値の確定`、2 回目の記録に書くものは L8〜L10 と `### 試聴のやり直し` の「記録」に従う。 1 回目の記録は消さず、同じファイルに 2 回目を書き足す。

2 回目の試聴は合格した。 記録はオーケストレーターが書いた (Step 4 は済み)。 **短い間の上限は 10 ms に確定し、ほかの数値は変えない。** f114 の `### 数値の確定` の「10 ms に決まったら」に従う。

- コード: `TimeMapParams::default()` の `short_gap_max_ms` を 10 にする。 `voiced_consonant_max_ms` などほかの既定値、手法の版、レンダラーは変えない
- テスト: 短い間の上限の境界を使う具体値だけを、10 ms (48000 Hz で 480 フレーム) に合わせる。 境界ちょうどと 1 フレーム先を確かめる形は保つ。 上限を変えて確かめるテスト (f164 の S6) と品質の基準は弱めない。 既定が 50 ms だから短い間になっていた場面は、何を確かめるテストかを読み、間を短くするか、長い間の規則の期待値にするかを決め、報告に 1 件ずつ理由を書く。 数値と関係のない期待値が変わったら、止めて報告する
- f111〜f113、f164 の feature doc と短い間の design doc の具体値と合意要件の文面は、決めた時点の記録なので直さない。 直す design doc は土台の `### 数値` の表と、同じ doc で初期値の 50 ms を今の値として書いている所だけとする

**Files:**
- Modify (確定値が既定値と違う場合):
  - `crates/vox-model/src/time_map/params.rs`、`crates/vox-render/src/time_plan.rs`
  - 数値の境界を使うテスト
- Modify (どの場合も):
  - `docs/superpowers/specs/2026-12-22-phase3-time-foundation-design.md` の `### 数値`
  - `docs/tech-spec.md`、`docs/glossary.md`
  - `docs/adr/0042-time-map-shape-and-voice-stretch.md` (追記だけ)
- Modify: `docs/thoughts/2026-12-23-f114-timing-listening.md` (1 回目の記録は書いてある)

- [ ] **Step 1:** 合否と確定値を受けて、既定値を直す。
- [ ] **Step 2:** f111〜f113、f164、f169 のテストを通し直す。 数値の境界を使うテストの具体値だけを、新しい値に合わせて直す。
- [ ] **Step 3:** 文書を直す。
  - design doc の表の「初期値」を「確定した値」に改める。
  - tech-spec と glossary の「初期値」「f114 の試聴の後に確定する」「(候補の値) と比べる」を、確定した値に直す。
  - ADR 0042 に、確定した値と記録へのリンクを追記する。
- [ ] **Step 4:** 記録を書く。 書くものは次のとおり。 #289 の所見は別の項に書く。 届いていなければ、そのことを書く。
  - 日付
  - 動かし方ごとの所見
  - 比べた候補
  - 確定した数値
  - 合否
  - 測った分布
  - #289 で変わった音の所見
- [ ] **Step 5:** 完了検証 (fmt・clippy・test・licenses・check-adr) を通し、コミットする。
