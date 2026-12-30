# 曲の位置合わせと頭合わせの計算 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 原曲とカラオケの時間の対応を求める `align_songs` と、別に用意したボーカルが原曲のどこに当たるかを求める `align_original_vocal` を作り、手元の曲で測る。

**Architecture:** 曲の位置合わせは vox-analysis の `song_alignment` に置く。 段は、音高クラスの列、窓ごとの候補、候補の続きと競合、発音の強さでの細かい直し、テンポの判定と点の列の順で、段ごとに 1 ファイルの純粋な計算に分ける。 頭合わせは、vox-dsp の区切った相互相関を vox-analysis の `original_vocal` が使う。 測定の道具は vox-core の `dev/measure_song_alignment` に置く。

**Tech Stack:** Rust、realfft (vox-dsp)、rayon (vox-analysis)。 外部クレートは足さない。

**Spec:** [f232](../specs/2026-12-29-f232-song-alignment-calculation.md)、[design doc](../specs/2026-12-29-song-alignment-design.md) の `### 契約: 曲の時間の対応` と `### 計算の方法`、[Issue #496](https://github.com/yofukezaka/utattemix/issues/496)

## Global Constraints

- vox-dsp の依存は realfft・rubato・rustfft だけ、vox-analysis の依存は rayon・vox-dsp・vox-model だけ (`crates/vox-analysis/tests/manifest.rs` が確かめる)
- FFT が要る計算は vox-dsp に置く。 並列は vox-analysis だけで行う
- 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 並列にするのは添字ごとの写像だけで、和は番号の順に 1 スレッドで足す
- 有限でないサンプルは 0、大きさが 65536 を超えるサンプルは ±65536 として扱う (`resample_karaoke` を通す)。 サンプルレートが `SAMPLE_RATE_RANGE` の外なら panic する (`analyze_key` と同じ)
- 進み具合は 0.0〜1.0 で減らさず、キャンセル以外は 1.0 で終わる。 キャンセルなら `None`
- 短すぎる音と無音は「合わない」で、失敗ではない
- 調整する値は `song_alignment/tuning.rs` と `original_vocal.rs` の先頭の定数だけに置き、doc コメントに意味と「f232 の初期値」を書く
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界は両側を確かめる
- 識別子は英語、コメントは日本語 (既存のファイルの書き方に合わせる)。 コミットメッセージは `<種別>: <要約>` で要約は日本語
- 音源、曲名、ファイル名をコミットしない。 測定の道具はファイル名とパスを出さず、ファイルを作らない

## 実装計画で決めたこと

「フレーム」は、断らなければ音高クラスのフレーム (0.1 秒) を指す。 フレーム `i` は時刻 `[0.1i, 0.1(i+1))` を受け持つ。 速さの比は「カラオケの時間 ÷ 原曲の時間」とする。

| 項目 | 決めたこと |
| --- | --- |
| 音高クラスの窓と間隔 | 12 kHz で窓 4096 (約 0.34 秒)、間隔 1200 (0.1 秒)。 フレーム `i` の窓の中央は `1200i + 600` サンプル。 MIDI 48〜95 の半音ごとの山の最大 (`key.rs` の `note_peaks` と同じ考え方) を 12 の音名に足す |
| フレームの値 | 音名の値の平方根を取り、平均を引き、長さ 1 にそろえる。 音域の大きさが、大きさが 0 でないフレームの 95% の位置のフレームの 1% 未満か、全ビンの大きさの 1e-5 未満か、長さが 0 のフレームは「無音」とし、すべて 0 にする |
| 似ている度合い | フレームどうしの内積 (−1〜1)。 窓の度合いは、窓の中の内積の和 ÷ 原曲の窓の無音でないフレームの数。 カラオケの外と無音は 0 として足す。 原曲の無音でないフレームが窓の半分に満たない窓は候補を持たない |
| 窓 | 長さ 200 フレーム、50 フレームおき。 最後に、曲の終わりにちょうど終わる窓を足す (直前の窓から 10 フレームに満たなければ足さない。 位置の刻みの 0.1 秒で、進みの比が範囲を外れるため) |
| 速さの比の刻み | `exp(k × ln(1.25) / 11)`、k = −11〜11 の 23 通り。 k = 0 が 1.0、両端が 0.80 と 1.25 |
| 探索を速くする方法 | 音名の回転を決めるときだけ、4 フレームの平均 (0.4 秒) の粗い列で全部の回転を調べる。 決めた回転だけ 0.1 秒の列で全部の位置を調べる。 窓ごとに、フレームの組の内積の表を先に作り、位置と比ではその表を足すだけにする |
| 並列にする所 | 音高クラスのフレームと、窓ごとの探索 |
| 残す候補 | 窓ごとに、度合いの高い順に、選んだ位置から 1 拍未満の位置を除きながら最大 24 個。 0.2 未満と、その窓の最高の 0.8 倍未満は残さない |
| 1 拍 | カラオケの発音の強さに `tempo::fit_beat` を当て、`periodicity::halved` で遅い曲の 2 倍の判定を直した速さから求め、0.4〜1.0 秒に収める。 求められなければ 0.5 秒 |
| 飛びの判定 | つなぐ 2 つの候補の窓の間が 3 窓分 (15 秒。 候補のない窓を 2 つまたぐ) 以下で、カラオケ側の進みが、原曲側の進み × 2 つの比の平均から `0.3 + 0.1 × (またいだ窓の数)` 秒以内で、カラオケ側の進みが原曲側の進みの 0.80〜1.25 倍に収まる (位置の刻みの 0.1 秒までは超えてよい) とき、つなぐ |
| 続きの選び方 | つながる候補の列のうち、原曲の時間で一番長いもの (同じなら度合いの和が高いもの、さらに同じなら先のもの) を取り出し、その道から 1 拍未満の候補を除いて繰り返し、最大 4 本を取る。 4 本それぞれの範囲を細かく求め、300 フレーム以上で、競合に負けず、度合いの下限を満たすものだけを残して、範囲の長さで選ぶ (1 本も残らなければ、一番長いもので「合わない」理由を決める)。 一番長いものでない続きを選び、テンポが違うとなったら「合わない」にする。 1 秒以内の差は同じ長さとみなし、先のほうを選ぶ |
| 続きの範囲 | 道に沿ったフレームの内積から「平均の半分」を引いた値の、連続する和が最大の範囲。 探す範囲は続きの窓の前後 10 秒までで、道は端の傾きで延ばす。 端が、鳴っている最初と最後のフレームから 1 秒以内なら、そこに合わせる |
| 合う長さ | 範囲が 300 フレーム以上 |
| 度合いの下限 | 範囲に全体が入る窓の度合いの平均が、「一部だけ」の続きでは 0.65 以上、曲の全体の続きでは 平均 × 範囲の秒 が 15 以上。 満たさなければ「合わない」(`LowSimilarity`) |
| 競合 | 範囲に中央が入る窓だけで比べる。 選んだ道から 1 拍以上離れた候補だけの続きのうち、窓の範囲の重なりが選んだ続きの窓の範囲の半分以上のもの。 重なる窓での度合いの和 A (選んだ続き) と C (競合) が `A < 1.1 × C` なら「合わない」 |
| 鳴っている時間 | 無音でないフレームの数。 範囲の中の無音でないフレームが、原曲かカラオケの全体の 90% に満たなければ「一部だけ」 |
| 細かい直し | 範囲の始まり + 4 秒から終わり − 4 秒まで 5 秒おきと最後に点を置く。 前後 4 秒の発音の強さの平方根を標準偏差 12 ms でならし、±0.25 秒のずれの正規化相関を前後 4 点で平均した山でまず合わせ、その後、点ごとに ±60 ms で合わせ直す。 山の相関が 0.2 未満か、範囲の端にあるか、近くの点の 3 本の線 (前後 4 点、前の近い 3 点、後ろの近い 3 点。 中央値で引く) のどれからも 20 ms を超えて外れる点は使わない。 合わせ直しの予測も 3 本を試し、相関が最も高いものを採る (途中で速さの比が変わる所の点を落とさないため)。 残る点が 3 未満なら、点ごとの 1 回目の答えも予測に加えて 1 回だけやり直す。 残る点が 3 未満なら「合わない」 |
| ずれの中央値 | 等しい重みで取る。 度合いの重みは、サビの拍だけに引かれるおそれがある |
| テンポが同じ | 残ったすべての点のずれが、中央値から 30 ms 以内 (ちょうどを含む) |
| 点の列を間引く規則 | 最初と最後を残し、間の点が直線から 10 ms 以内に収まるまで、最も外れた点を足していく (Douglas–Peucker)。 傾きが 0.80〜1.25 から外れる点は入れない |
| 相互相関を分ける長さ | 12 kHz で 2^19 サンプル (約 43.7 秒)。 FFT は 2^20。 ブロックの番号の差が同じ組のスペクトルの積を足してから 1 回だけ逆変換する |
| 残す帯域 | 200〜4000 Hz。 両端 50 Hz を余弦でならす |
| 周波数ごとの強さのそろえ方 | ブロックのスペクトル X を `|X| + 0.3 × M` で割る。 M は、そのファイルの全ブロックの二乗平均の平方根を前後 25 Hz でならしたもの。 小さい音の雑音を持ち上げすぎないため |
| 頭合わせの山 | 相互相関の絶対値 (声の極性が逆でも合う) |
| 結果の型の名前 | `SongAlignment` (`Aligned(AlignedSongs)`、`NotAligned`)、`AlignedSongs { position, partial, tempo }`、`SongTempo` (`Same`、`Different(Vec<TimePoint>)`)、`TimePoint { source, mapped }`、`VocalPlacement` (`Placed(Seconds)`、`NotPlaced`)。 測定用の `SongAlignmentDetails`、`VocalPlacementDetails` |
| 進み具合の重み | 曲: 変換 0.10、音高クラス 0.30、回転 0.50、窓 0.80、発音の強さ 0.95、残り 1.0。 頭合わせ: 変換 0.30、相互相関 0.95、残り 1.0 |
| 測定の道具 | `measure_song_alignment <songs\|vocal> <原曲> <カラオケかボーカル>` |

## Review Focus

1. 前奏が片方だけ長く、窓がカラオケの外にはみ出す: 位置が正しく、「一部だけ」にならない (Task 6 の T1)
2. 同じ和音の進行をくり返す本物らしい曲で、1 回分ずれた続きが選ばれる: 正しい位置か「合わない」で、ずれた位置は返さない (Task 6 の T5)
3. ボーカルのファイルの大半が無音 (サビだけの素材): 位置が正しい (Task 2)
4. 片方が極端に長い (10 分) か、片方だけ短い: 落ちず、範囲の外を読まない (Task 2、Task 3)
5. 途中に長い無音のある曲: 無音をまたいで 1 本の続きになり、無音は「一部だけ」の割合に入らない (Task 4)

---

### Task 1: vox-dsp の区切った相互相関

**Files:**
- Create: `crates/vox-dsp/src/correlation.rs` (テストも同じファイル)
- Modify: `crates/vox-dsp/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub struct CorrelationBand { pub low_hertz: f64, pub high_hertz: f64 }`
  - `pub fn whitened_cross_correlation(reference: &[f32], other: &[f32], sample_rate: u32, band: CorrelationBand, keep_going: &mut dyn FnMut(f64) -> bool) -> Option<CrossCorrelation>`
  - `pub struct CrossCorrelation`、`pub fn values(&self) -> &[f32]`、`pub fn lag_of(&self, index: usize) -> i64`。 ずれ `L` は `reference[n + L]` と `other[n]` を重ねる向き (`other` が `reference` の `L` サンプル目から始まる)。 ずれの範囲は `−(other.len() − 1)` から `reference.len() − 1` のすべて
  - `keep_going` には済んだ割合を渡し、`false` が返ったら `None` を返す。 どちらかが空か、帯域に音がなければ、値がすべて 0 の結果を返す

手順は「実装計画で決めたこと」の相互相関の 3 行のとおり。 計算は f32 の FFT でよい。

- [ ] **Step 1: 失敗するテストを書く**
  - `a_shifted_copy_peaks_at_its_lag`: 種 1 の雑音 (`noise`) 12000 サンプルを `other` とし、`reference` の 3000 サンプル目に置く。 絶対値が最大のずれは 3000
  - `a_copy_that_starts_before_the_reference_peaks_at_a_negative_lag`: `reference` が `other` の 5000 サンプル目から始まる。 最大のずれは −5000
  - `a_lag_beyond_one_block_is_found`: `reference` を 1_300_000 サンプル、置く位置を 1_200_000 とする (ブロック 2 つ分を超える)。 最大のずれは 1_200_000
  - `a_long_other_spanning_blocks_adds_up_at_one_lag`: `other` を 700_000 サンプルとし、`reference` の 30_000 に置く。 最大のずれは 30_000
  - `an_inverted_copy_has_a_negative_peak`: 符号を逆にすると、最大のずれの値が負
  - `sound_outside_the_band_does_not_move_the_peak`: `reference` に振幅 20 倍の 100 Hz の正弦を足しても、最大のずれは 3000
  - `values_cover_every_lag_once`: 長さ 5 と 3 で、値の数は 7、`lag_of(0)` は −2、`lag_of(6)` は 4
  - `empty_or_silent_input_is_all_zero`: 空、全部 0 で、値がすべて 0
  - `progress_does_not_decrease_and_stopping_returns_none`
- [ ] **Step 2: スタブを置いて `cargo test -p vox-dsp correlation` を実行し、アサーションで落ちることを確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test -p vox-dsp` がすべて通ることを確かめる**
- [ ] **Step 5: コミットする** (`feat: 区切った相互相関を vox-dsp に足す`)

### Task 2: 頭合わせ `align_original_vocal`

**Files:**
- Create: `crates/vox-analysis/src/original_vocal.rs`、`crates/vox-analysis/tests/original_vocal.rs`
- Modify: `crates/vox-analysis/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 の `whitened_cross_correlation`、`karaoke::resample_karaoke`、`progress::{OverallProgress, StageProgress}`
- Produces:
  - `pub fn align_original_vocal(song: &[f32], song_rate: u32, vocal: &[f32], vocal_rate: u32, progress: &dyn AnalysisProgress) -> Option<VocalPlacement>`
  - `pub fn align_original_vocal_with_details(同じ引数) -> Option<(VocalPlacement, VocalPlacementDetails)>`
  - `pub enum VocalPlacement { Placed(Seconds), NotPlaced }`。 秒は「ボーカルの開始位置 − 組の開始位置」。 相互相関のずれ ÷ 12000 に等しい
  - `pub struct VocalPlacementDetails { pub best: Option<Seconds>, pub second: Option<Seconds>, pub ratio: Option<f64> }`。 `ratio` は一番高い山 ÷ 20 ms 以上離れた 2 番目の山。 比べる前に「合わない」と決まれば、すべて `None`

長さは、変換する前のサンプルの数で `5 × sample_rate` と比べる (ちょうどは通す)。 2 番目の山は、一番高い山から 240 サンプル以上離れた値の最大とする。 比はちょうど 1.5 なら合う。 比の判定は `fn is_clear(best: f64, second: f64) -> bool` に分け、単体で境界を確かめる。

- [ ] **Step 1: 失敗するテストを書く** (原曲は 40 秒、12 kHz、`accompaniment` + `voice` か `note_sequence` の声。 声は毎回違う音高の列にし、伴奏の RMS は声の 3 倍以上)
  - `a_buried_vocal_is_placed` (T7): 声が原曲の 7.25 秒から始まる → 7.25、2 秒前から始まる → −2.0、頭がそろう → 0.0。 誤差 1 ms 以内
  - `a_vocal_file_cut_from_the_middle_is_placed` (T7)、`rates_may_differ` (原曲 44100 Hz、声 48000 Hz)
  - `a_mostly_silent_vocal_file_is_placed` (40 秒のうち声が 6 秒だけ)
  - `an_unrelated_vocal_is_not_placed` (T8。 種と音高の列が違う声。 種 3 通り)
  - `five_seconds_is_long_enough_and_one_sample_less_is_not` (T8。 原曲の側と声の側の両方)
  - `is_clear`: 1.5 対 1.0 は真、1.4999 対 1.0 は偽、1.0 対 0.0 は真、0.0 対 0.0 は偽
  - `silence_is_not_placed`、`non_finite_and_huge_samples_do_not_panic` (T6)
  - `progress_reaches_one_without_decreasing`、`cancelling_returns_none` (はじめから、0.5 で、の 2 通り)、`repeated_runs_agree` (T9。 1 スレッドと 4 スレッドの `rayon::ThreadPool` でも同じ)
- [ ] **Step 2: スタブで `cargo test -p vox-analysis original_vocal` がアサーションで落ちることを確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test -p vox-analysis original_vocal` が通ることを確かめる**
- [ ] **Step 5: コミットする** (`feat: 別に用意したボーカルの頭合わせの計算を足す`)

### Task 3: 音高クラスの列と、窓ごとの候補

**Files:**
- Create: `crates/vox-analysis/src/song_alignment/mod.rs` (モジュールの宣言だけ)、`song_alignment/tuning.rs`、`song_alignment/chroma.rs`、`song_alignment/windows.rs`
- Modify: `crates/vox-analysis/src/key.rs` (`note_peaks` と `peak_offset` を、ビンの間隔・一番低い音・半音の数を引数に取る形で共有できるようにする。 キーの結果は変えない)、`lib.rs`

**Interfaces:**
- Produces (すべて `pub(crate)`):
  - `struct Chroma { frames: Vec<[f32; 12]>, active: Vec<bool> }`、`fn chroma_of(pcm_12k: &[f32], progress: &dyn AnalysisProgress) -> Option<Chroma>`。 フレームの数は `pcm_12k.len() / 1200` (切り捨て)
  - `struct Candidate { window: usize, position: f64, ratio: f64, score: f64 }`。 `position` は、窓の中央に当たるカラオケの秒
  - `struct Window { start: usize, center: f64 }` (`start` は原曲のフレーム、`center` は秒)、`fn windows_of(frames: usize) -> Vec<Window>`
  - `fn choose_rotation(song: &Chroma, karaoke: &Chroma, windows: &[Window], progress) -> Option<usize>`。 返す `r` は、原曲の音名 `c` がカラオケの音名 `(c + r) % 12` に当たる。 同じ点なら小さい `r`
  - `fn window_candidates(song, karaoke, windows, rotation: usize, beat_seconds: f64, progress) -> Option<Vec<Vec<Candidate>>>`。 添字は窓。 度合いの高い順

- [ ] **Step 1: 失敗するテストを書く**
  - `chroma`: 440 Hz の正弦では音名 9 が最大で、ほかはすべて負。 どの有音のフレームも長さ 1 (誤差 1e-5)。 音量を 0.1 倍にしても同じ (誤差 1e-4)。 無音は `active` がすべて偽。 最大の 0.9% の音は無音、1.1% の音は有音。 12000 サンプルで 10 フレーム、11999 サンプルで 9 フレーム
  - `windows_of`: 300 → 始まりが 0・50・100。 320 → 0・50・100・120。 200 → 0 だけ。 199 → 空
  - `choose_rotation`: 手で作った乱数の音名の列を r だけ回したカラオケで、r = 0〜11 のすべてで r を返す
  - `window_candidates`: 同じ列を 37 フレーム後ろへずらしたカラオケで、どの窓も 1 番目の候補が `center + 3.7` (誤差 0.05)、比 1.0、度合い 0.99 以上。 比 0.80 と 1.25 で伸ばした列で、1 番目の比が 0.80・1.25 から 2.1% 以内。 どの 2 つの候補も `beat_seconds` 以上離れている。 0.2 と、最高の 0.8 倍の、それぞれ上と下の値。 24 個を超えない。 原曲の窓の無音でないフレームが 100 なら候補があり、99 なら空
  - 片方だけ 6000 フレーム、片方だけ 200 フレームでも落ちない
  - キャンセルで `None`。 1 スレッドと 4 スレッドで同じ値
- [ ] **Step 2: スタブで、対象のテストがアサーションで落ちることを確かめる**
- [ ] **Step 3: 実装する。** 内積の表は窓の中のフレームごとに連続した配列にし、位置についての和を内側のループにする
- [ ] **Step 4: `cargo test -p vox-analysis` が通ることを確かめる (キーの既存のテストを含む)**
- [ ] **Step 5: コミットする** (`feat: 曲の位置合わせの音高クラスと窓ごとの候補を足す`)

### Task 4: 続きと競合、続きの範囲、一部だけの判定

**Files:**
- Create: `crates/vox-analysis/src/song_alignment/chains.rs`、`song_alignment/span.rs`
- Modify: `song_alignment/mod.rs`、`song_alignment/tuning.rs`

**Interfaces:**
- Consumes: Task 3 の `Candidate`、`Window`、`Chroma`
- Produces (すべて `pub(crate)`):
  - `struct Chain { nodes: Vec<Candidate> }`。 `fn position_at(&self, windows: &[Window], song_seconds: f64) -> f64` (点の間は直線、外は端の候補の比で延ばす)、`fn window_frames(&self, windows: &[Window]) -> Range<usize>` (最初の窓の始まりから最後の窓の終わり)
  - `fn longest_chains(candidates: &[Vec<Candidate>], windows: &[Window], beat_seconds: f64) -> Vec<Chain>` (最大 4 本、取り出した順)
  - `struct Competitor { position_difference: f64, margin: f64, wins: bool }`。 `position_difference` は重なる窓での「競合 − 選んだ続き」の位置の差の中央値 (秒)、`margin` は `A / C − 1`、`wins` は `A < 1.1 × C`
  - `fn closest_competitor(chosen: &Chain, candidates: &[Vec<Candidate>], windows: &[Window], beat_seconds: f64) -> Option<Competitor>`。 半分以上重なる競合のうち、重なる窓での `Σ(1.1 × C − A)` が最大のもの。 一方の候補がない窓の度合いは 0 とする。 `A` と `C` は、競合の窓の範囲と選んだ続きの窓の範囲の両方に入る窓で足す
  - `fn matched_span(chain: &Chain, windows: &[Window], song: &Chroma, karaoke: &Chroma, rotation: usize) -> Range<usize>` (原曲のフレーム)
  - `fn choose_longest(spans: &[Range<usize>]) -> Option<usize>` (10 フレーム以内の差は同じとし、先のほう)
  - `fn is_partial(chain: &Chain, span: &Range<usize>, windows, song: &Chroma, karaoke: &Chroma) -> bool`

競合の探索は、候補ごと・始まりの窓ごとに和の最大を持つ動的計画法とする (窓 N、候補 24 で N² × 24 × 72 の手間)。

- [ ] **Step 1: 失敗するテストを書く** (候補と音名の列は手で作る)
  - つなぐ規則: 1 窓先で、ずれ 0.29 秒はつながり 0.31 秒はつながらない。 2 窓先で 0.39 と 0.41 秒。 3 窓先はつながり、4 窓先はつながらない。 進みの比 0.80 と 1.25 はつながり、0.79 と 1.26 はつながらない (候補の比も同じ値にする)
  - 飛びのある候補の列 (前 8 窓、後ろ 6 窓が −30 秒) から、2 本の続きが取れる
  - 競合: 選んだ続きの度合いが 1 窓 0.8、競合が 0.8 / 1.11 なら `wins` は偽、0.8 / 1.09 なら真
  - 重なり: 選んだ続きの窓の範囲が 80 秒のとき、競合の範囲の重なり 40 秒は数え、35 秒は数えない
  - 選んだ続きから 1 拍未満の候補は競合にならず、ちょうど 1 拍の候補はなる
  - 原曲の別の区間だけの続きは競合にならない
  - `matched_span`: 300 フレームが合い、後ろ 200 フレームが無関係の列で、終わりが 300 ± 10。 途中に 60 フレームの無音があっても 1 つの範囲。 端の 10 フレーム以内は、鳴っている端に合わせる
  - `choose_longest`: 600 と 611 は後のほう、600 と 610 は先のほう、610 と 600 は先のほう、空は `None`
  - `is_partial`: 鳴っている 1000 フレームのうち、範囲の中が 900 なら偽、899 なら真。 原曲だけ、カラオケだけが満たない場合も真。 無音のフレームは数えない
- [ ] **Step 2: スタブで、対象のテストがアサーションで落ちることを確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test -p vox-analysis song_alignment` が通ることを確かめる**
- [ ] **Step 5: コミットする** (`feat: 曲の位置合わせの続きと競合の判定を足す`)

### Task 5: 発音の強さでの細かい直しと、点の列

**Files:**
- Create: `crates/vox-analysis/src/song_alignment/refine.rs`、`song_alignment/time_points.rs`
- Modify: `song_alignment/mod.rs`、`song_alignment/tuning.rs`

**Interfaces:**
- Consumes: `OnsetEnvelope` (時刻は `time_of` だけで求める)
- Produces (すべて `pub(crate)`):
  - `struct MatchedPoint { song: f64, karaoke: f64 }` (秒)
  - `fn refine_points(song: &OnsetEnvelope, karaoke: &OnsetEnvelope, span_seconds: Range<f64>, predict: &dyn Fn(f64) -> f64) -> Vec<MatchedPoint>`。 `predict` は原曲の秒からカラオケの秒。 返す点は `song` も `karaoke` も増える
  - `enum TimeRelation { Constant(f64), Varying { position: f64, points: Vec<TimePoint> } }`、`fn time_relation(points: &[MatchedPoint]) -> Option<TimeRelation>`。 点が 3 未満なら `None`。 値は「カラオケの秒 − 原曲の秒」
  - 公開の型 `pub struct TimePoint { pub source: Seconds, pub mapped: Seconds }`。 `mapped` は「カラオケの秒 − position」で、最初の点では `source` と同じ値にする

- [ ] **Step 1: 失敗するテストを書く**
  - `refine_points`: 乱数の間隔 (0.2〜0.7 秒) のクリックの 60 秒の音と、1.234 秒ずらした同じ音で、予測に 0.12 秒の誤りを入れても、どの点もずれが 1.234 ± 0.003。 比 1.1 の列でも ±0.005。 片方だけに余分なクリックが半分あっても ±0.005。 片方が無音なら空。 範囲の中央の 10 秒だけ無関係の音なら、その中の点は返らず、ほかは残る
  - `time_relation`: ずれが 1.0 を中心に ±0.0299 の 3 点は `Constant(1.0)`、±0.0301 は `Varying`。 中央値は等しい重み (ずれ 1.000、1.001、1.020 → 1.001)。 点が 2 つなら `None`
  - `Varying` の点の列: 比 1.05 の直線の 20 点は 2 点になる。 途中で比が 1.0 から 1.1 に変わる列は 3 点で、中の点は変わり目 (±1 点)。 直線からのずれが 9.9 ms の点は落ち、10.1 ms の点は残る。 最初の点の 2 つの値は同じ。 どちらの値も点ごとに増える
- [ ] **Step 2: スタブで、対象のテストがアサーションで落ちることを確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: `cargo test -p vox-analysis song_alignment` が通ることを確かめる**
- [ ] **Step 5: コミットする** (`feat: 曲の位置合わせの細かい直しと点の列を足す`)

### Task 6: `align_songs` と合成の曲での確認

**Files:**
- Modify: `crates/vox-analysis/src/song_alignment/mod.rs`、`crates/vox-analysis/src/tempo/mod.rs` (拍の速さを返す `pub(crate) fn beat_seconds(envelope: &OnsetEnvelope) -> Option<f64>` を、`fit_beat` を使って足す)、`crates/vox-analysis/src/lib.rs`
- Test: `crates/vox-analysis/tests/song_alignment.rs`

**Interfaces:**
- Consumes: Task 3〜5
- Produces:
  - `pub fn align_songs(song: &[f32], song_rate: u32, karaoke: &[f32], karaoke_rate: u32, progress: &dyn AnalysisProgress) -> Option<SongAlignment>`
  - `pub fn align_songs_with_details(同じ引数) -> Option<(SongAlignment, SongAlignmentDetails)>`
  - `pub enum SongAlignment { Aligned(AlignedSongs), NotAligned }`、`pub struct AlignedSongs { pub position: Seconds, pub partial: bool, pub tempo: SongTempo }`、`pub enum SongTempo { Same, Different(Vec<TimePoint>) }`。 `position` は「組の開始位置 − カラオケの開始位置」
  - `pub struct SongAlignmentDetails { pub reason: Option<SongMismatch>, pub rotation: Option<u8>, pub ratio_range: Option<(f64, f64)>, pub span: Option<(Seconds, Seconds)>, pub competitor: Option<CompetitorDetails>, pub similarity: Option<f64>, pub point_count: usize }`、`pub struct CompetitorDetails { pub position: Seconds, pub margin: f64 }`、`pub enum SongMismatch { TooShort, Silent, NoCandidate, ShortMatch, Ambiguous, LowSimilarity, NoOnset }`。 `span` は原曲の秒。 `CompetitorDetails::position` は競合に当てたときの相対の位置。 `ratio_range` は、直した点の隣どうしの傾きの最小と最大 (点がなければ候補の比)
  - 「合わない」でも、そこまでに分かった値は `SongAlignmentDetails` に入れる

順は、長さの確認 (変換する前のサンプルの数で 30 秒。 ちょうどは通す)、変換、音高クラス、回転、発音の強さ、1 拍、窓、続き、範囲、長さの確認、競合、直し、テンポとする。 進み具合の重みは表のとおりで、段の順に減らさず報告する。

- [ ] **Step 1: 失敗するテストを書く。** 曲は `accompaniment` で作る。 和音は小節ごとに乱数の長三和音か短三和音 (くり返さない)、`chord_gain` 3.0、120 BPM、12 kHz。 原曲の側には、カラオケにない旋律と雑音を足す。 時間を縮めるため 60〜100 秒とする
  - T1: カラオケの前奏が 6.5 秒長い → +6.5、4 秒短い → −4.0、同じ → 0.0 (誤差 10 ms 以内)。 44100 Hz と 48000 Hz の組でも同じ。 `tempo` は `Same`、`partial` は偽
  - T2: カラオケの和音を 0〜11 半音上げた 12 通りで、位置が同じ (誤差 10 ms 以内)。 回転は 0〜11
  - T3: 比 0.80、0.90、1.25 で `Different`。 すべての拍で `mapped + position` が、カラオケの拍と 20 ms 以内。 全体のずれが中央から ±20 ms の速さの違いは `Same`、±40 ms は `Different`。 比 0.75 と 1.34 は `NotAligned`。 点の列は 2 点以上で、有限で、増え、最初の 2 値が同じ
  - T4: 間奏 24 秒と 8 秒 (窓より短い) を省いたカラオケで、長い側の位置、`partial` が真。 前 44 秒と後ろ 50 秒なら後ろ、前 48 秒と後ろ 48 秒なら前。 カラオケの後ろに無関係の音を足し、合う割合が 93% なら偽、85% なら真
  - T5: 違う曲 (種 3 通り)、30 秒ちょうどは合い 1 サンプル短いと合わない (原曲の側とカラオケの側)、無音、4 小節をくり返すだけの同じ伴奏は `NotAligned` で理由が `Ambiguous`。 共通の部分が 26 秒だけの曲は `NotAligned`、36 秒なら `Aligned` で一部だけ
  - T6: 有限でない値と 1e38 を混ぜても落ちず、1 秒に満たない混入なら位置も変わらない
  - T9: 進み具合が減らず 1.0 で終わる (合う曲、違う曲、短い音)。 はじめから、0.2、0.6、0.9 でのキャンセルで `None`。 2 回と、1 スレッドと 4 スレッドで同じ結果
  - `beat_seconds`: 120 BPM の伴奏で 0.5 (誤差 0.005)、無音で `None`
- [ ] **Step 2: スタブで `cargo test -p vox-analysis --test song_alignment` がアサーションで落ちることを確かめる**
- [ ] **Step 3: 実装する。** 前の Task の数値で通らないテストは、テストの正しさを確かめてから、表の数値か部品を直し、直した値と理由を報告に書く
- [ ] **Step 4: `cargo test -p vox-analysis` が通ることと、`song_alignment` のテストの合計の時間を確かめる (1 分を超えたら、テストの曲を短くするか組をまとめる)**
- [ ] **Step 5: コミットする** (`feat: 原曲とカラオケの位置合わせの計算を足す`)

### Task 7: 測定の道具

**Files:**
- Create: `crates/vox-core/src/dev/measure_song_alignment.rs`、`crates/vox-core/examples/measure_song_alignment.rs`
- Modify: `crates/vox-core/src/dev/mod.rs`、`docs/test-audio.md` (`### 曲の位置合わせの測定のコマンド` を足す)

**Interfaces:**
- Consumes: `align_songs_with_details`、`align_original_vocal_with_details`、`measure_analysis::{load, unicode_args}`。 `timed`、`seconds_text`、`write_lines`、`NoProgress` は `pub(super)` にして使い、写しを作らない
- Produces: `pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String>`

出力は 1 行 1 項目の `項目: 値`。 値がないときは `なし`。

- `songs`: `結果` (`合う`、`合わない (<理由>)`)、`相対の位置` (`+1.234 秒`)、`一部だけ` (`はい`、`いいえ`)、`テンポが違う` (`はい`、`いいえ`)、`音名の回転` (`+3 半音`。 −5〜+6 で書く)、`速さの比の範囲` (`0.9990〜1.0010`)、`続きの始まり`、`続きの終わり` (原曲の秒)、`一番近い競合の位置`、`一番近い競合との度合いの差` (`12.3%`)、`度合いの平均` (`0.912`)、`対応の点の数`、点ごとに `点 <番号>` (`原曲 12.345 秒 → カラオケ 13.579 秒`)、`かかった時間`
- `vocal`: `結果`、`相対の位置`、`2 番目の山の位置`、`2 番目の山との高さの比`、`かかった時間`

点のカラオケの秒は `mapped + position` とする。 正しい位置と 3 か所で比べるときに使う。

- [ ] **Step 1: 失敗するテストを書く** (`measure_analysis` のテストと同じ形)
  - 合う組、合わない組、テンポが違う組、ボーカルの、行の項目と値 (期待値は literal)
  - 回転 6 は `+6 半音`、7 は `-5 半音`
  - 引数の誤り (数、1 番目の語、読めないファイル、空の音) は、何番目の引数かだけを示す
  - T10: 出力にも誤りの文にもファイル名とフォルダ名が出ない。 入力の中身とフォルダのファイルの一覧が変わらない
- [ ] **Step 2: スタブで、対象のテストがアサーションで落ちることを確かめる**
- [ ] **Step 3: 実装し、`docs/test-audio.md` にコマンド、出力の項目、記録の決まり (曲は番号、測っていない条件も書く)、正しい位置をユーザーが測る前に決めることを書く**
- [ ] **Step 4: `cargo test -p vox-core measure_song_alignment` と `cargo build --release -p vox-core --example measure_song_alignment` が通ることを確かめる**
- [ ] **Step 5: コミットする** (`feat: 曲の位置合わせの測定のコマンドを足す`)

### Task 8: 文書

**Files:**
- Create: `docs/adr/0060-song-alignment-method.md` (0058 は #511、0059 は #465 が使う。 マージの前に main の最新と重ならないことを確かめる)
- Modify: `docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: ADR を書く。** `- 対象クレート: なし`。 書き方は ADR 0044 に合わせ、背景、選択肢 (採らなかった案と理由)、決定 (最後の形と数値)、限界を書く。 測定の結果の欄は、測定の後に足す (Task 9)
- [ ] **Step 2: tech-spec の手法の表に「曲の位置合わせ」と「頭合わせ」の行を足す。** 「時間軸同期」の行は歌どうしの対応で、曲の時間の対応とは別であると書く。 表の後ろに `align_songs` と `align_original_vocal` の契約を、`analyze_key` の項と同じ形で書く
- [ ] **Step 3: glossary に「曲の位置合わせ」と「頭合わせ」、公開の型、1 拍・続き・競合の意味を足す**
- [ ] **Step 4: 数値と名前がコードと一致することを、定数を 1 つずつ見て確かめ、`pwsh scripts/check-adr.ps1` の最後の行が `True` であることを確かめる**
- [ ] **Step 5: コミットする** (`docs: 曲の位置合わせの手法を記録する`)

### Task 9: 手元の曲での測定 (T11。 ユーザーの素材と正しい位置を待つ)

**Files:**
- Create: `docs/thoughts/<測った日付>-song-alignment-measurement.md`
- Modify: 数値を直したときは `tuning.rs`、テスト、ADR、tech-spec

- [ ] **Step 1: ユーザーから、素材の組と、測る前に決めた正しい位置を受け取る。** 種類と数は f232 の `### 測定`
- [ ] **Step 2: 組ごとに `measure_song_alignment` を `--release` で動かす**
- [ ] **Step 3: 誤差、符号つきの平均 (曲と頭合わせで分ける)、`### 合否` の 5 つを求める**
- [ ] **Step 4: 満たさなければ、原因を調べ、規則と数値を直して測り直す。** 数値を選ぶのに使った曲を記録する。 届かなければ、マージせずユーザーに相談する
- [ ] **Step 5: 記録と ADR を書き、コミットする**
