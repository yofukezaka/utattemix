# タイミングの補正の測定と試聴 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 拍に合わせる補正を手元の曲で測るコマンドと、聴くためのファイルを書くコマンドを作り、測った結果で数値を確定する (Issue #269)。

**Architecture:** 2 つの example は引数を渡すだけにし、本体を `vox_core::dev` に置く。 歌のデータへの補正とずらしは、2 つのコマンドが共有する純粋な部品 (`dev/timing_correction.rs`) にする。 補正は `beat_targets` (f136)、`plan_quantizes` (f139)、`resolve_time_map` (f137) を直接つなぎ、アプリの計画 `plan_correction` と一致することをテストで確かめる。

**Tech Stack:** Rust。 新しい依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f140-timing-measurement.md` (Y1〜Y9)、design doc `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` の `## 背景`・`### 線と推定`・`### 補正の計画`・`### 数値`・`### 測定と試聴`

## Global Constraints

- 2 つのコマンドは、入力のファイルを変えない。 出力と誤りの文に、ファイル名・パス・渡された引数の文字列を含めない。 ファイルの誤りでは何番目の引数かだけを出す (1 から数える)
- 測定のコマンドは、標準出力だけに出し、ファイルを書かない
- 試聴のコマンドは、どちらかの出力が、作業ツリーの中にある、入力のどれかと同じ、すでにある、のどれか、または 2 つの出力が同じなら、何も書かずに 0 でない終了コードで終わる
- 出力は 32-bit float の WAV。 同じ入力からは同じ結果を出す (乱数の種は固定)
- アプリの画面とコマンドの動きは変えない。 補正の規則 (`beat_targets`・`plan_quantizes`・`resolve_time_map`) を変えない。 `shift_vocal`・`shift_timing`・`measure_analysis` の動きと文も変えない
- 20 ms、100 ms、強さの 50%・80%・100% は合意要件の値で、変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない (Y1・Y4 の「直接渡した結果と一致」の照合は除く)。 境界を持つ振る舞いは、境界の両側の値で確かめる
- 識別子は英語、コメントと文書は日本語。 曲名・個人のパスを書かない。 実際の曲を使うテストを書かない
- コミットは `<種別>: <日本語の要約>`。 帰属行は、コミットするエージェント自身のセッションの指定に従って付ける

## 実装計画で決めたこと

| 項目 | 決定 |
| --- | --- |
| example の名前 | `measure_timing_correction` と `listen_timing_correction` |
| 測定の引数 | `<カラオケ> <ボーカル> [数値の引数]...`。 数値の引数は Task 2 の表 |
| 試聴の引数 | `<カラオケ> <ボーカル> <強さ> <細かさ> <出力 1> <出力 2> [オプション]...`。 強さは 0〜100 の数 (%)、細かさは `auto`・`4`・`8`・`8t`・`16`・`16t` |
| 測定の書式 | タブ区切りの表。 欄は Task 2 |
| ずらした歌のデータ | まとまりごとの乱数の量を狙いとして `plan_quantizes` に渡し、その結果を `resolve_time_map` で置いた位置を、新しい `src` とする。 解析のフレームの値は、出力の各フレームの時刻を `TimeMap::source_at` で元の時刻に戻し、最も近い元のフレームの値を写す。 限界は製品の規則がそのまま当たる |
| 試聴用のずらした歌 | 試聴のコマンドの `--shift-ms`・`--delay-ms`・`--seed`。 同じ計算でずらした音を製品のレンダラーで作り、それを入力のボーカルとみなして解析からやり直す。 強さ 0% なら、ずらしただけの音になる |
| 抜粋 | ずらす前のまとまりの連続する N 個 (N = 10・20・40・80)。 先頭から N/2 個おきに、収まるだけ全部取る。 音符だけを絞り、フレームの値と音源の長さは全体のまま使う。 乱数は歌全体でずらしたものを使う |
| 平均の取り方 | 抜粋と乱数の回ごとに値を求め、それらを等しい重みで平均する |
| 動かす音符が 0 個 | その回を「届かなかった割合」の平均から除く。 全部の回が 0 個なら `-` |
| 抜粋を取れない個数 | 4 つの条件の行を出さず、`抜粋 <N>: 取れない` の 1 行を出す。 終了コードは 0 |
| ずらさない条件 | 乱数を使わないので 1 回だけ計算する |
| 重ねたファイル | サンプルレートはボーカルのもの。 カラオケを `vox_dsp::StreamResampler` でそろえる。 チャンネル数は 2 つの多い方で、モノラルは全チャンネルに同じ値を置き、それ以外で足りないチャンネルは 0 とする。 長さは 2 つの長い方で、短い方の後ろは 0 |
| 下げた音量 | 標準出力に dB で出す (小数 3 桁)。 `--mix-gain-db` (0 以下) で渡すと、自動で求めずにその値を使う |
| 推定できない | 試聴のコマンドは `推定: できない (音符が足りない)` を出し、成功で終わる |
| 動かした音符の時刻 | 試聴で聴く所を探せるように、動かした音符の元の開始と動いた量の表も標準出力に出す |
| 安全の規則の共有 | `safe_output` の判定を、パスを含まない理由の型を返す関数に分け、`check_paths` はそれにパスを添える |

## Review Focus

- 出力 1 を書いた後に、出力 2 を書けなかったとき: 出力 1 も残さない (Task 3)
- 2 つの出力が、大文字小文字だけ違う同じファイルのとき: 同じと判定する (Task 3)
- 歌に音符が 1 つもないとき: panic せず、理由を出して失敗する (Task 2、Task 3)
- カラオケがボーカルより短い、または途中で終わるとき: 重ねたファイルにボーカルの終わりまで入る (Task 3)
- 数値の引数に `NaN`・`inf`・範囲が逆の値が渡されたとき: 読み込む前に失敗する (Task 2)

---

### Task 1: 歌のデータへの補正と、ずらし (`dev/timing_correction.rs`)

**Files:**
- Create: `crates/vox-core/src/dev/timing_correction.rs` (本体と単体のテスト)
- Modify: `crates/vox-core/src/dev/mod.rs`
- Modify: `crates/vox-core/src/correction_plan.rs` (`TrackInput::aim` の本体を `pub(crate) fn quantize_aim(target: BeatTarget, at: Seconds, strength: f64, timebase: TrackTimebase) -> Option<i64>` に出して、両方から使う。 動きは変えない)

**Interfaces:**
- Consumes: `beat_targets`、`note_clusters`、`EstimateSettings`、`BeatEstimate`、`TargetStatus`、`plan_quantizes`、`QuantizeCluster`、`resolve_time_map`、`TimeMap::source_at`、`TrackTimebase::new(rate, TrackFrame(0))`
- Produces (`pub(super)`):

```rust
/// 歌 1 つのデータ。 開始位置補正は 0。
#[derive(Clone)]
pub(super) struct SongData {
    pub(super) sample_rate: u32,
    pub(super) source_len: FrameCount,
    pub(super) frames: AnalysisFrames,
    pub(super) phrases: Vec<Arc<Phrase>>,
}
/// 音符 1 つの補正の結果。 時間の順。
pub(super) struct CorrectedNote {
    /// 強さを掛けた狙いの動く量 (フレーム)。
    pub(super) aim: i64,
    /// 補正前の開始 (`src` の開始)。
    pub(super) before: i64,
    /// 時間マップで置いた開始。
    pub(super) after: i64,
}
pub(super) struct Corrected {
    pub(super) status: TargetStatus,
    pub(super) estimate: Option<BeatEstimate>,
    pub(super) notes: Vec<CorrectedNote>,
    /// 自動の値を書いたフレーズ。
    pub(super) phrases: Vec<Arc<Phrase>>,
}
pub(super) fn correct(song: &SongData, grid: &Grid, timing: TimingSettings, settings: &EstimateSettings) -> Result<Corrected, String>;
/// 乱数のずらし方。 秒。
pub(super) struct Shift { pub(super) spread: f64, pub(super) delay: f64 }
/// まとまりごとの動く量の狙い (フレーム)。
pub(super) fn shift_aims(song: &SongData, shift: &Shift, seed: u64) -> Vec<i64>;
/// 狙いのとおりに (限界の中で) 動かした、自動の値を書いたフレーズ。
pub(super) fn shifted_phrases(song: &SongData, aims: &[i64]) -> Result<Vec<Arc<Phrase>>, String>;
/// `shifted_phrases` の配置を、新しい `src` と解析のフレームの値にした歌。
pub(super) fn shifted_song(song: &SongData, aims: &[i64]) -> Result<SongData, String>;
/// カラオケのモノラルの PCM から、格子を作る (起点 0、拍子は `TimeSignature::default()`)。 判定できなければ `None`。
pub(super) fn karaoke_grid(mono: &[f32], sample_rate: u32) -> Option<(Grid, TempoSections)>;
```

**乱数の規則:** `splitmix64` を `seed` から進め、Box-Muller で標準正規の値 `e_k` を作る。 `z_0 = e_0`、`z_k = 0.5·z_{k-1} + sqrt(1 − 0.25)·e_k`。 直前の音符の終わりから、まとまりの先頭の始まりまでの間が 300 ms を超えたら、`z_k = e_k` (相関を切る。 ちょうど 300 ms は切らない)。 狙いは `round((spread·z_k + delay)·rate)`。

強さ 0、`NoTempo`、`CannotEstimate` では、計画を通さず、どの音符も動かない結果 (`aim` 0、`after == before`、フレーズはそのまま) を返す。 `plan_quantizes` が `None` なら `Err("補正の計画を求められません")`。

- [ ] **Step 1: 型と、既定値を返すスタブを置く。** コンパイルが通ることを確かめる
- [ ] **Step 2: 失敗するテストを書く。** rate は 1000 Hz、音符の列と、有声のフレーム (hop 10) を直接組み立てる (`correction_plan_tests.rs` の `note`・`frames_of` と同じ作り方)
  - `a_twenty_millisecond_difference_moves_and_nineteen_does_not`: 120 BPM・小節の頭 0、`Sixteenth`、強さ 100%。 1020 に始まる音符は 1000 へ動き (`aim == -20`、`after == 1000`)、別の歌の 1019 に始まる音符は動かない (`aim == 0`、`after == 1019`)
  - `the_result_matches_the_plan_of_the_app`: 30 個以上の音符 (短い音符とつながる音符を混ぜる) で、`Auto` の 50%・80% と `Sixteenth` の 80% の `phrases` の自動の値が、同じ版に `correction_plan::plan_correction` のコマンドを当てた自動の値と全部一致する
  - `zero_strength_leaves_the_phrases_unchanged`: `Arc::ptr_eq` で同じ
  - `too_few_clusters_report_cannot_estimate`: まとまり 19 個で `CannotEstimate`、20 個で `Found`
  - `the_shift_starts_over_after_a_gap_longer_than_300_ms`: 間が 300 ms と 301 ms の 2 つの歌で、同じ種の 2 つ目のまとまりの狙いが違う。 301 ms の歌の値は、乱数の列の 2 つ目を `spread` 倍した値と一致する (乱数の列は、テストに literal で書く。 `splitmix64` の既知の出力 (種 0 の最初の値 `0xE220A8397B1DCDAF`) も確かめる)
  - `the_same_seed_gives_the_same_aims`: 同じ種なら同じ、違う種なら違う
  - `the_spread_and_the_delay_are_reached_on_average`: 2000 個のまとまりで、標準偏差が 0.040 ± 0.002 秒、平均が 0.030 ± 0.005 秒、隣との相関が 0.5 ± 0.05
  - `a_shifted_song_has_the_new_starts_and_the_frames_follow`: 間が十分にある 3 音符を +30、−20、0 動かす。 新しい `src` の開始は 30、−20、0 だけ違い、最初に有声になるフレームの番号も 3、−2、0 だけ違う。 音源の長さとフレームの数は変わらない
  - `a_shift_stops_at_the_limits`: つながった音符に大きい量 (−400 ms) を渡しても、新しい `src` が重ならず、時間の順に並ぶ
  - `a_zero_shift_gives_the_same_song`: `src`・フレームの値とも元と同じ
- [ ] **Step 3: 失敗を確かめる。** `cargo test -p vox-core timing_correction` で、新しいテストがアサーションで落ちる
- [ ] **Step 4: 実装する。** ずらした歌の音符は、`timing.base` も新しい `src` に合わせ、`quantize` を消す。 `has_time_edit` のない、普通に解析した歌と同じ形にする
- [ ] **Step 5: 通ることを確かめ、`cargo fmt --all`、clippy を通す**
- [ ] **Step 6: コミットする。** `feat: 補正の測定と試聴が使う、歌への補正とずらしの部品を作る (#269)`

### Task 2: 測定のコマンド

**Files:**
- Create: `crates/vox-core/src/dev/measure_timing_correction.rs`、`crates/vox-core/examples/measure_timing_correction.rs` (`measure_analysis.rs` と同じ形。 `unicode_args` を使う)
- Modify: `crates/vox-core/src/dev/mod.rs`、`crates/vox-core/src/dev/measure_analysis.rs` (`load` を共有できる形にするだけ)
- Modify: `docs/test-audio.md` (使い方の表と、抜粋・平均・結果の書き方)、`docs/glossary.md` (コマンドの名前)

**Interfaces:**
- Consumes: Task 1 の全部、`shift_vocal::analyze_base` (歌の解析。 アプリと同じ `merge_analysis` を通る)
- Produces: `pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String>`

**数値の引数** (`--名前 値`。 どれも 1 回まで。 書かなければ `EstimateSettings::default()`):

| 引数 | 値 |
| --- | --- |
| `--min-clusters` | 1 以上の整数 (抜粋には当てない) |
| `--min-confidence` | 0 以上 1 以下 |
| `--weights` | `a,b,c,d` (どれも 0 より大きい。 合計が 1 になるように割る) |
| `--spread-ms`・`--bias-ms` | 正の数・有限の数 |
| `--unrelated` | 0 より大きく 1 未満 |
| `--weight-prior` | 0 以上 |
| `--bias-limit-ms` | 0 以上 |
| `--spread-range-ms`・`--unrelated-range` | `下限,上限` (0 < 下限 ≤ 上限。 無関係の割合の上限は 1 未満) |
| `--iterations` | 1 以上の整数 |

**出力:** 最初に `BPM: <小数 3 桁>` (区切りごとに 1 行)、`音符: <個数>`、`まとまり: <個数>`。 次に見出しの行と、`範囲` (`全体`、`10`、`20`、`40`、`80`) × `ずらし方` (`0`、`30`、`50`、`40+30`) × `細かさ` (`自動`、`16分`) × `強さ` (`50`、`80`) の行。 列は順に、`範囲`・`抜粋の数`・`ずらし方`・`細かさ`・`強さ`・`補正前の外れ (ms)`・`補正後の外れ (ms)`・`悪化 (%)`・`改善 (%)`・`動かした (%)`・`届かなかった (%)`・`使われ方`・`ばらつき (ms)`・`偏り (ms)`・`無関係 (%)`。 小数は 1 桁、使われ方は小数 2 桁を `/` でつなぐ。 推定の 4 列は `16分` では `-`。 全体で推定できないときは、推定の 4 列を `推定できない` とする。

**指標の計算** (`fn trial(truth: &[i64], corrected: &Corrected, sample_rate: u32) -> Trial`): 外れは `|before − 正解|` と `|after − 正解|`。 悪化は `(補正後の外れ − 補正前の外れ)` が 20 ms 以上 (ちょうどを含む。 整数のフレームで `差 × 50 >= rate` と比べる)、改善はその逆向き。 動かしたは `after != before`。 届かなかったは `aim != 0` のうち `|aim − (after − before)|` が 1 ms 以上 (`差 × 1000 >= rate`)。 乱数の回は 20 回で、種は回の番号 (0〜19)。 4 つの細かさと強さの組は、同じずらした歌で比べる。

- [ ] **Step 1: スタブを置き、失敗するテストを書く**
  - `trial` の境目: rate 1000 で、悪化の差 20 と 19、改善の差 20 と 19、届かなかった差 1 と 0、`aim` が全部 0 のときの `-`、平均の外れの literal
  - 抜粋の取り方: まとまり 25 個から 10 個の抜粋は、先頭が 0・5・10・15 の 4 つ。 9 個なら 0 で `抜粋 10: 取れない`。 80 個ちょうどなら 80 個の抜粋が 1 つ
  - 平均: 値の分かる 2 つの `Trial` の平均が literal と一致し、`-` の回は除かれる
  - 数値の引数: 表の各行の境目の両側、重複、知らない名前、値なし、`NaN`、`inf`、逆の範囲。 ファイルを読む前に失敗する (ないファイルを渡しても、引数の誤りの文が出る)。 文は何番目の引数かだけ
  - `run` を合成の伴奏 (`accompaniment`、120 BPM) と歌 (`note_sequence`。 まとまり 25 個前後) で通す: 見出し、行の数、`10`・`20` の行、`抜粋 40: 取れない` が出る。 `全体`・`0`・`16分`・`80` の行の補正後の外れが、`correct` を直接呼んで求めた値と一致する。 2 回動かすと同じ文字列になる
  - 引数 0 個・1 個、読めないファイル、音声でないファイル、8000 Hz 未満のファイル、無音の伴奏 (`1 番目の引数: テンポを判定できません`)、無音の歌 (`2 番目の引数: 音符が見つかりません`) で `Err`。 文にファイル名とパスが出ない
  - 入力のファイルのバイト列が変わらず、フォルダに新しいファイルができない
- [ ] **Step 2: 失敗を確かめる。** `cargo test -p vox-core measure_timing_correction`
- [ ] **Step 3: 実装する。** 抜粋では `min_clusters` を 1 にする。 回ごとの計算は独立なので、`rayon` (導入済み) で並べてよい。 結果の順は変えない
- [ ] **Step 4: 通ることを確かめ、文書を書き、`cargo fmt --all`、clippy、`cargo test -p vox-core` を通す**
- [ ] **Step 5: コミットする。** `feat: タイミングの補正を手元の曲で測るコマンドを作る (#269)`

### Task 3: 試聴のコマンド

**Files:**
- Create: `crates/vox-core/src/dev/listen_timing_correction.rs`、`crates/vox-core/examples/listen_timing_correction.rs`、`crates/vox-core/tests/listen_timing_correction.rs` (Y4 のうち公開の関数で書けるもの。 書けないものは単体のテストに置く)
- Modify: `crates/vox-core/src/dev/mod.rs`、`crates/vox-core/src/dev/safe_output.rs`
- Modify: `docs/test-audio.md`、`docs/glossary.md`、`docs/tech-spec.md` (テスト戦略に、合成したデータの自動テストが保証することとしないこと。 design doc の `### 測定と試聴` の最後の段落)

**Interfaces:**
- Consumes: Task 1 の全部、`shift_timing::{analyze, render_track, Analyzed}`、`safe_output::{read_input, write_new_wav}`
- Produces: `pub fn run(args: &[String], workspace_root: &Path) -> Result<String, String>`、`safe_output` の `OutputRefusal` (理由の型。 `Display` はパスを含まない) と `pub(crate) fn check_output(output: &Path, inputs: &[PathBuf], workspace_root: &Path) -> Result<PathBuf, OutputRefusal>`

**オプション:** `--mix-gain-db <0 以下の有限の数>`、`--shift-ms <0 以上>`、`--delay-ms <有限の数>`、`--seed <0 以上の整数>` (既定 0)。 `--shift-ms` か `--delay-ms` があれば、ずらした歌を作る。

**標準出力:** `BPM: ...` (区切りごと)、`推定: できない (音符が足りない)` (そのときだけ)、`動かした音符: <個数> / <全体の個数>`、`狙いに届かなかった音符: <個数>`、`重ねた音量: <dB> dB`、空行、`元の開始 (s)`・`動いた量 (ms)` のタブ区切りの表 (動かした音符だけ)。

- [ ] **Step 1: スタブを置き、失敗するテストを書く**
  - 強さ 0% の出力 1 が、入力とビット単位で同じ (モノラルとステレオ)
  - 強さ 80%・`16` の出力 1 が、`correct` の `phrases` を `render_track` で直接作った結果とビット単位で同じ。 入力とは違う (補正が当たっている)
  - `mix` (純粋な関数にする): 和の最大がちょうど 1.0 なら 0 dB でそのまま、1.25 なら全サンプルが 0.8 倍、`--mix-gain-db -6` ならその倍率で、和の最大を見ない。 モノラルの歌とステレオのカラオケ、長さの違う 2 つ (どちらが長い場合も)
  - サンプルレートの違うカラオケ (24 kHz) と歌 (48 kHz): 出力 2 は 48 kHz で、カラオケの 1 kHz の正弦の周期が 48 サンプルのまま、始まりのずれが 1 ms 未満
  - `--shift-ms 40 --delay-ms 30`: 強さ 0% の出力 1 が入力と違い、同じ種なら 2 回とも同じ、違う種なら違う
  - 安全の規則 (Y5): 作業ツリーの中・入力 1 と同じ・入力 2 と同じ・すでにある、を出力 1 だけと出力 2 だけの両方で、また 2 つの出力が同じ (同じ文字列、大文字小文字だけ違う、`.` を挟むパス) で、どちらのファイルもできず、文は `<5 か 6> 番目の引数: <理由>` でパスを含まない
  - 出力 2 を書けないとき (`write` の失敗を起こせる形に関数を分ける)、出力 1 が消える
  - 引数の不足、強さ −1・101・`NaN`、知らない細かさ、`--mix-gain-db 0.1` で、ファイルを読む前に失敗する
  - 推定できない短い歌 (`auto`) で成功し、`推定: できない` と `動かした音符: 0 /` が出る
  - 入力のバイト列が変わらない。 `shift_timing`・`shift_vocal` の既存のテストがそのまま通る
- [ ] **Step 2: 失敗を確かめる。** `cargo test -p vox-core listen_timing_correction`
- [ ] **Step 3: 実装する。** 書く順は、すべての確認と計算を終えてから出力 1、出力 2。 リサンプルは `vox-analysis` の `karaoke.rs` の使い方にならい、遅延を捨てて頭をそろえる
- [ ] **Step 4: 通ることを確かめ、文書を書き、`cargo fmt --all`、clippy、`cargo test -p vox-core` を通す**
- [ ] **Step 5: コミットする。** `feat: タイミングの補正を聴くためのファイルを書くコマンドを作る (#269)`

### Task 4: 測定と、数値の確定

測定と記録はオーケストレーターが行う。 数値を変えるコードと design doc の変更は、それぞれ `implementer` と `spec-writer` に渡す。

- [ ] **Step 1:** 手元の 2 曲で測り、「設計ステージに戻す条件」1〜4 と、推定に要るまとまりの数を判定する。 1 つでも当たれば数値を確定させず、設計ステージに戻す
- [ ] **Step 2:** 当たらなければ、feature doc の `### 測定と確定` の 3 の条件で、数値を変える候補を調べる
- [ ] **Step 3:** 結果を `docs/thoughts/2026-12-25-f140-timing-measurement.md` に書く (曲は番号で呼ぶ。 測っていない条件も書く)
- [ ] **Step 4:** design doc の `### 数値` の表を「確定した値」にし、`EstimateSettings::default()` と `docs/tech-spec.md` を合わせる。 `cargo test --workspace` を通す
- [ ] **Step 5:** 試聴の音を書き出し、依頼を出す。 合否が伝わるまで、Issue を閉じる PR をマージしない
