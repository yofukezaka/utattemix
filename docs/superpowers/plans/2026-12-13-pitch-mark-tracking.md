# ピッチマークを波形の同じ位置へ打ち続ける (f066) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ピッチマークの 2 つ目以降を直前の 1 周期との正規化相関で置き (求め方の版 2)、版 1 で保存したピッチマークを開くときに捨てて求め直させる。

**Architecture:** vox-analysis の `estimate_pitch_marks` の 2 つ目以降の置き方だけを差し替え、`PITCH_MARK_METHOD_VERSION` を 2 にする。 版 1 のファイルを捨てる検査は vox-io の `read_project_pitch_marks` の捨てる条件に 1 つ足す。 捨てた組は f046 の既存のピッチマークだけを求めるジョブがそのまま求め直すので、vox-core の本番コードは変えない (テストだけ足す)。

**Tech Stack:** Rust (edition はワークスペースのまま)。 新しい依存は足さない。

**Spec:** [docs/superpowers/specs/2026-12-13-f066-pitch-mark-tracking.md](../specs/2026-12-13-f066-pitch-mark-tracking.md) (feature doc)、[docs/superpowers/specs/2026-12-13-pitch-mark-tracking-design.md](../specs/2026-12-13-pitch-mark-tracking-design.md) (design doc)、Issue #123

## Global Constraints

- `estimate_pitch_marks` の名前・引数・戻り値は変えない
- 最初のマーク、探す範囲 [low, high]、区間の決め方、T(x)、進捗、キャンセル、区間を順に処理することは版 1 から変えない
- 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す
- ファイルの形式 (`VOXPMRK1`、形式の版 1) とプロジェクトの保存形式の版 (3) は変えない。 `decode_pitch_marks` は版 1 も受け付ける
- 捨てるのは求め方の版が 1 のファイルだけ。 版 2 以上 (今より新しい版 3 を含む) は求め直さずに使う
- 開く・復旧で版 1 のファイルを消さず、`project.json` も書き換えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 手元の音源 (`test-audio\local\`) は抜粋も含めてリポジトリに入れない
- 新しい依存ライブラリは足さない

## 実装計画で決めること (feature doc / Issue) への答え

| 項目 | 答え |
| --- | --- |
| 正規化相関の和の型と順、速くする工夫 | 和はすべて `f64` (サンプルを `f64` にしてから掛ける)。 k = 0 から T(p) − 1 へ昇順に 1 本のループで足す。 分子 Σ x[p+k]·x[c+k]、直前の窓のエネルギー Σ x[p+k]²、候補の窓のエネルギー Σ x[c+k]² を候補ごとにそのまま求める。 累積和・スライドする和は使わない (丸めの違いで同じ相関の値が別の値になり、M4 (b) の同じ値の扱いが崩れるため。 計算量は 100 Hz で 1 秒あたり約 2,300 万回の積和で、ジョブの中で数秒に収まる)。 r = 分子 / √(直前のエネルギー × 候補のエネルギー)。 分母が 0 なら r = 0 |
| 版 1 のファイルを捨てる検査の置き場所 | vox-io の `read_project_pitch_marks` の捨てる条件 (`referenced && matches_source && !duplicated` に並べる)。 開くジョブ・復旧はどちらもこの関数を通り、戻り値がそのまま保持の場所に入るので、「保持の場所に入れる前」を満たす。 vox-io は vox-analysis に依存しないため、vox-io の `project.rs` に非公開の定数 `DISCARDED_PITCH_MARK_METHOD_VERSION: u32 = 1` を置く。 重複の判定より前に捨てる (同じ組の版 1 と版 2 が並べば版 2 を使う) |
| M1・M2 の合成信号 | 下の Task 1 の `two_peak_wave`。 48000 Hz、2 秒、音高 100・220・440・600 Hz (220 と 440 は周期が整数でない)。 2 つの山は幅の狭い正の山 (周期の 6% の幅のハン窓) で、位置は周期の位相 0.0 と 0.2、高さは 1 ± 0.2·sin(2π·3t) と 1 ∓ 0.2·sin(2π·3t) (毎秒 6 回入れ替わる)。 揺らぎは 1 周期ごとに、周期を平均の (1 + δ) 倍にする。 δ は種 (seed) から SplitMix64 で決まる [−0.02, 0.02] の一様分布。 M2 の種は 7 |
| M4 の各入力 | Task 1 の Step 1 の表 |
| 期待値を変えるテストの一覧 | 下の `## 期待値を変えるテスト` |
| ADR の番号と題 | `docs/adr/0032-pitch-marks-by-normalized-correlation.md`、題「0032: ピッチマークの 2 つ目以降を直前の 1 周期との正規化相関で置き、版 1 のピッチマークだけを求め直す」。 #100 のブランチの ADR (PSOLA) は、#100 を main に合わせるときに 0033 にする |
| 確かめる手段 | M1〜M8・M10 は `cargo test --workspace`。 M9 は文書の差分をレビューで確かめる。 テストの置き場所は各 Task の Files |

## 期待値を変えるテスト

feature doc の `### 以前の feature からの意図した変更` の行ごと。 これ以外の既存のテストの literal の期待値は変えない (M10)。

| 行 | テスト | 変え方 |
| --- | --- | --- |
| 版が 2 になる | vox-analysis `tests/pitch_marks.rs` の `the_method_version_is_1` | 名前を `the_method_version_is_2` にし、2 を確かめる |
| 版が 2 になる | vox-core `pitch_marks_tests.rs` の `p12_completing_the_analysis_stores_the_pitch_marks_of_the_pair_in_one_version` の `method_version()` と、`assert_marks` の `method_version()` | 1 → 2 |
| 版 1 のファイルを開くと捨てる | vox-core `pitch_marks_tests.rs` の `pitch_bytes_with_rate` (ヘッダーの求め方の版) と `marks_for`、vox-core `recovery_tests.rs` の `pitch_marks_for`、vox-io `project_tests.rs` の `marks_of` (とその `pitch_bytes_of`) のテストのデータの求め方の版 | 1 → 2。 これらを使う P6・P8・P9・P11 のテストは、データの版を変えるだけで期待値の literal は変えない。 ハッシュを literal で持つテストがあれば、版 2 のバイト列の blake3 を手で求め直して書き、どのテストかを完了報告に挙げる |
| 版 1 のファイルを開くと捨てる (変えない) | vox-io `pitch_marks_file.rs` の書き読みのテスト、vox-core `pitch_marks_tests.rs` の `sample_marks` と `SAMPLE_HASH_HEX` (ファイルを開く経路を通らない) | 版 1 のまま |
| 2 つ目以降の位置が変わる | vox-analysis `tests/pitch_marks.rs` の `the_search_range_is_a_quarter_period_on_each_side_of_the_prediction` | 6 つの組のうち 5 つ目 `(481,1.0),(841,1.0),(900,0.5)` の期待値を `[481, 900, 1380]`、6 つ目 `(481,1.0),(840,1.0),(900,0.5)` を `[481, 900, 1380]` にする。 1〜4 つ目は変えない (版 2 でも同じ値)。 コメントを相関の値で書き直す |
| 2 つ目以降の位置が変わる | vox-analysis `tests/pitch_marks.rs` の `equal_values_take_the_first_position` | 名前を `silence_places_the_later_marks_at_the_prediction` にし、期待値を `[480, 960]` にする (最初のマークは同じ値の先頭 480、次は相関がすべて 0 なので予測 960、その次の予測 1440 は区間の終わり) |
| 2 つ目以降の位置が変わる | vox-core `pitch_marks_tests.rs` の `p12_completing_the_analysis_stores_the_pitch_marks_of_the_pair_in_one_version` のマークの列 (`values.len()`、先頭 3 つ、末尾 3 つ) と、`JOB_MARKS_F`・`JOB_MARKS_G`・`JOB_MARKS_H` | 版 2 の求め方で値が変わる場合だけ変える。 新しい値は出力を貼らず、入力の波形と feature doc の求め方から手で検算した値を書き、検算の筋道をコメントに残す (既存のコメントと同じ形)。 変えたかどうかと検算の筋道を完了報告に書く |

## Review Focus

1. PCM の終わりの近く (e が 0 と負、c + T(p) が N と N + 1) で、窓が PCM の外を読まない (panic しない)。 Task 1 の M4 (d) で固定する
2. 有限でないサンプル (NaN、±∞) が相関の和に入って、r が NaN になり最大の選び方が崩れない。 Task 1 の M4 (e) で固定する
3. 同じ組の版 1 と版 2 のファイルが `pitch_marks` に両方並ぶプロジェクト (保存の途中で落ちたときなど) で、版 1 を先に捨ててから重複を判定し、版 2 を使う。 Task 2 の vox-io のテストで固定する
4. 自動保存のセッションのフォルダからの復旧で、版 1 のファイルの組にジョブが始まる (tech-spec の「ピッチマークのファイルを書いた自動保存のフォルダからの復旧では、ジョブは始まらない」の例外)。 Task 2 の M7 で固定する
5. 低い声 (100 Hz、T = 480) の 1 秒の信号でも、デバッグビルドのテストが時間内に終わる。 Task 1 の M1 のテストの時間を完了報告に書く

---

### Task 1: 求め方の版 2 (vox-testkit、vox-analysis)

**Files:**
- Modify: `crates/vox-testkit/src/signal.rs`、`crates/vox-testkit/src/lib.rs` (`two_peak_wave` と `TwoPeakWave` を足す)
- Modify: `crates/vox-analysis/src/pitch_marks.rs`
- Modify: `crates/vox-analysis/tests/pitch_marks.rs`
- Modify: `crates/vox-core/src/pitch_marks_tests.rs` (版の確かめと、`## 期待値を変えるテスト` の 2 つ目以降の位置の行のうち vox-core のもの)

**Interfaces:**
- Produces (vox-testkit):
  - `pub struct TwoPeakWave { pub pcm: Vec<f32>, pub phase: Vec<f64> }`。 `phase[i]` はサンプル i の位相 (周期の数。 0 から増える。 小数)
  - `impl TwoPeakWave { pub fn period_from(&self, start: usize) -> Option<f64> }`: 位相が `phase[start]` から 1 進むまでのサンプル数 (小数。 隣り合うサンプルの位相を線形に補間)。 PCM の中で 1 進まなければ `None`
  - `pub fn two_peak_wave(sample_rate: u32, frequency: f64, jitter: f64, seed: u64, frames: usize) -> TwoPeakWave`: 1 周期に 2 つの正の山 (位相 0.0 と 0.2 を中心に、幅が周期の 0.06 のハン窓の形)。 山の高さは、時刻 t 秒で 1 + 0.2·sin(2π·3t) (位相 0.0 の山) と 1 − 0.2·sin(2π·3t) (位相 0.2 の山)。 振幅の全体は 0.5 倍。 周期 k (位相が k 以上 k + 1 未満) の長さは (sample_rate / frequency)·(1 + δ_k)。 δ_k は `jitter` が 0 なら 0、そうでなければ `seed` から SplitMix64 (`noise` と同じ混ぜ方) で決まる [−jitter, jitter] の一様な値。 サンプル i の位相は、位相の増え方 1 / 周期の長さを 1 サンプルずつ足して求める
- Produces (vox-analysis): `PITCH_MARK_METHOD_VERSION = 2`。 `estimate_pitch_marks` の型は変えない

- [ ] **Step 1: 失敗するテストを書く**

`crates/vox-analysis/tests/pitch_marks.rs` に足す。 どのテストも、結果のマークが有声の区間の中にだけあり、狭義に増え、N より小さいことも確かめる (共通の確かめの関数を 1 つ作る)。

M1・M2 (`two_peak_wave` を使う。 F0 は全フレーム有声で信号の平均の音高 `cents_of(frequency)`。 長さ 96000):
- `m1_two_peak_constant_tones_keep_every_interval_within_5_percent`: 音高 100・220・440・600 Hz、`jitter` 0。 判定対象 (`judged_pairs`) のすべての組 (m, m') で |(m' − m) − period_from(m)| / period_from(m) ≤ 0.05。 判定対象の組が 1 つ以上あることも確かめる
- `m2_two_peak_tones_with_2_percent_jitter_keep_every_interval_within_5_percent`: 同じ音高、`jitter` 0.02、種 7。 基準は M1 と同じ
- 2 つとも、版 1 のコードで失敗することを Step 2 で確かめる
- `two_peak_wave` 自体のテスト (vox-testkit の `signal.rs` のテストに足す): `jitter` 0 の 600 Hz で `period_from(0)` が 80.0 (誤差 1e-9 以内)、440 Hz で 109.090_909_090_909_1 (同)。 `jitter` 0.02 で、すべての周期の長さが平均の 0.98 倍以上 1.02 倍以下で、同じ種から同じ PCM になる

M3 (最初のマーク。 区間は `run_480_to_1440`。 a = 480、T = 480、b = 1440、N = 2400。 パルスは `weighted_pulses`):
- `m3_the_first_mark_takes_the_last_sample_of_the_first_period_and_not_the_next`: `(959, 0.5), (960, 1.0)` で 1 つ目のマークが 959
- `m3_equal_maxima_in_the_first_period_take_the_first`: `(500, 1.0), (700, 1.0)` で 1 つ目が 500
- `m3_a_run_shorter_than_a_period_takes_the_maximum_inside_the_run`: フレーム 10 だけ有声 (a = 2400、b = 2640 < a + T = 2880)、N = 4800、パルス `(2500, 0.5), (2700, 1.0)` で結果が `[2500]`。 区間がちょうど 1 周期 (フレーム 10〜11、b = 2880 = a + T) で、パルス `(2879, 0.5), (2880, 1.0)` なら 1 つ目が 2879

M4 (2 つ目以降。 区間は `run_480_to_1440`、N = 2400、T = 480。 期待値は版 2 の値。 「版 1」の列は Step 2 で失敗を確かめるための参考):

| テスト | パルス (位置, 高さ) | 期待値 | 版 1 の値 |
| --- | --- | --- | --- |
| `m4a_the_mark_goes_to_the_best_correlation_and_not_to_the_highest_peak` | (481,1.0), (581,0.9), (961,0.9), (1061,1.0) | [481, 961] | [481, 1061] |
| `m4b_equal_correlations_take_the_first_candidate` | (481,1.0), (1000,1.5), (1020,3.0), (1490,6.0) | [481, 1000] (r(1000) = 1.5/√11.25 と r(1020) = 3/√45 はビット単位で等しい) | [481, 1020] |
| `m4c_a_silent_range_places_the_mark_at_the_prediction` | (481,1.0) | [481, 961] | [481, 841, 1201] |
| `m4c_a_tiny_positive_correlation_is_taken` | (481,1.0), (1050,0.01) | [481, 1050] | [481, 1050] |
| `m4c_all_negative_correlations_place_the_mark_at_the_prediction` | (481,1.0) と、841 以上 1081 以下のすべてに −0.5 | [481, 961] | 841 を含む |
| `m4f_the_low_end_of_the_range_is_taken_and_one_below_is_not` | (481,1.0), (482,1.0), (840,1.0), (841,1.0) | [481, 841, 1321] (r(840) ≈ 0.707 は範囲の外、r(841) ≈ 0.5) | — |
| `m4f_the_high_end_of_the_range_is_taken_and_one_above_is_not` | (481,1.0), (482,1.0), (1082,1.0), (1083,1.0) | [481, 1081] (r(1082) = 1 は範囲の外、r(1081) = 0.5) | [481, 1081] 以外 |
| `m4f_the_last_sample_of_the_run_is_taken_and_the_run_end_is_not` | (900,1.0), (901,1.0), (1440,1.0), (1441,1.0) | [900, 1439] (r(1440) = 1 は区間の外、r(1439) = 0.5) | — |

M4 (d) (有声の区間が PCM の終わりまで続く。 フレーム 2〜9 が有声で 100 Hz の 10 フレーム、N = 2400、b = 2400):

| テスト | パルス | 期待値 | 確かめること |
| --- | --- | --- | --- |
| `m4d_candidates_are_narrowed_to_windows_inside_the_pcm` | (959,1.0), (1439,1.0), (1917,1.0), (1920,0.5), (1921,1.0) | [959, 1439, 1920] | p = 1439、q = 1919、e = 1。 候補は 1918〜1920。 c + T = N の 1920 を採り、q − e − 1 の 1917 (r ≈ 0.471 > r(1920) ≈ 0.316) と c + T = N + 1 の 1921 を採らない |
| `m4d_e_of_0_places_the_only_candidate` | (480,1.0), (960,1.0), (1440,1.0), (1919,2.0) | [480, 960, 1440, 1920] | p = 1440、q = 1920、e = 0 |
| `m4d_a_negative_e_places_the_mark_at_the_prediction` | (481,1.0), (961,1.0), (1441,1.0), (1900,2.0) | [481, 961, 1441, 1921] | p = 1441、q = 1921、e = −1。 panic しない |

M4 (e): `m4e_non_finite_samples_count_as_zero`: `run_480_to_1440`、パルス (481,1.0), (961,1.0) に、970 に NaN、1000 に +∞、1100 に −∞ を置く。 結果が [481, 961] で狭義に増える。

テストの期待値の中の相関の値はコメントに書く (本番コードで計算しない)。 計画の期待値が feature doc の求め方と食い違うと分かったときは、テストを合わせずに、どちらが正しいかを完了報告に書く。

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-analysis --test pitch_marks` と `cargo test -p vox-testkit`
Expected: `two_peak_wave` が未定義でコンパイルエラー。 vox-testkit の部品を先に作ったあとは、M1・M2・M4 (a)(b)(c の無音と負)(d の 1 つ目) が、版 1 のコードで FAIL する。 FAIL の出力 (M1・M2 は超えた間隔の例) を完了報告に貼る

- [ ] **Step 3: `estimate_pitch_marks` の 2 つ目以降の置き方を版 2 にする**

`mark_run` のループで、範囲 [low, high] を求めるところまでは今のまま。 そのあと e = N − T(p) − q を符号付きで求め、e < 0 なら q を置く。 そうでなければ候補を [max(low, q − e), min(high, q + e)] にして、`argmax` の代わりに次の関数で選ぶ:

```rust
/// 候補 `start..=end` のうち、窓 [previous, previous + period) との正規化相関が最大の位置。
/// 同じ値は先頭。 最大が 0 以下なら `fallback`。 有限でないサンプルは 0。
fn best_correlation(pcm: &[f32], previous: usize, period: usize, start: usize, end: usize, fallback: usize) -> usize
```

モジュールの doc comment と `estimate_pitch_marks` の doc comment の「探し方」を版 2 に書き直す (特徴は直前の 1 周期の波形との正規化相関。 マークは隣り合う周期の間でそろった位置で、長い区間では端数ぶんずつ動く)。 `PITCH_MARK_METHOD_VERSION` を 2 にする。 最初のマークの `argmax` はそのまま使う。

- [ ] **Step 4: 期待値を変えるテストを改める**

`## 期待値を変えるテスト` の vox-analysis の 3 行と、vox-core の版の確かめ (2 か所) と、vox-core のマークの列の行を改める。

- [ ] **Step 5: 通ることを確かめる**

Run: `cargo test -p vox-testkit`、`cargo test -p vox-analysis`、`cargo test -p vox-core`
Expected: すべて PASS。 f046 の P1〜P4・進捗・キャンセルのテスト (M5) は期待値を変えずに PASS。 `m1_` のテストの実行時間を完了報告に書く

- [ ] **Step 6: 変異で確かめる**

一時的に次の 3 つを入れて、それぞれ M4 のどれかが FAIL することを確かめ、戻す: 同じ値で後ろを採る (`>=`)、最大 0 以下でも予測に置かない、候補を [low, high] のまま絞らない (PCM の外を読むなら panic で FAIL)。

- [ ] **Step 7: コミット**

`feat: ピッチマークの 2 つ目以降を直前の 1 周期との正規化相関で置く` (帰属行は自分のセッションの指定に従う)

---

### Task 2: 版 1 のピッチマークを開くときに捨てる (vox-io、vox-core のテスト)

**Files:**
- Modify: `crates/vox-io/src/project.rs` (`read_project_pitch_marks` と doc comment)
- Modify: `crates/vox-io/src/project_tests.rs`
- Modify: `crates/vox-core/src/pitch_marks_tests.rs`、`crates/vox-core/src/recovery_tests.rs` (テストのデータの版と、M6〜M8 のテスト)

**Interfaces:**
- Consumes: Task 1 の `PITCH_MARK_METHOD_VERSION = 2`
- Produces: `read_project_pitch_marks` の型は変えない。 求め方の版が 1 のファイルを返さない

- [ ] **Step 1: 失敗するテストを書く**

vox-io `project_tests.rs` (既存の `read_project_pitch_marks` のテストの並び。 データの作り方は既存の `marks_of` / `pitch_bytes_of` に求め方の版の引数を足した形):
- `a_pitch_marks_file_of_method_version_1_is_dropped`: 版 1 のファイル 1 つを並べると結果が空
- `pitch_marks_files_of_method_versions_2_and_3_are_used`: 別の組の版 2 と版 3 のファイルを並べると両方を返し、`method_version()` が 2 と 3
- `a_version_1_file_listed_before_a_version_2_file_of_the_same_pair_gives_the_version_2_file`: 同じ組の版 1 (列の先) と版 2 (列の後) で、版 2 のファイルとそのハッシュを返す
- 版 1 のファイルを捨てたあとも、`analysis\` のそのファイルと `project.json` のバイト列が変わらない (読むだけ) ことを 1 つ目のテストで確かめる

vox-core (`pitch_marks_tests.rs` の自動で求めるテストの並び。 既存の `auto_rig`・`saved_with_marks`・`set_listed`・`put_pitch_file`・`pitch_job_count`・`assert_marks` を使う。 版を選べる `pitch_bytes_with_version(source, spec, method_version, values)` を足す):
- M6 `m6_the_job_and_the_saved_file_record_method_version_2`: ピッチマークだけを求めるジョブが加えた `PitchMarks` の版が 2。 保存した `analysis\` のそのファイルのヘッダーの求め方の版 (オフセット 16 の u32) が 2
- M7 `m7_a_method_version_1_file_is_recomputed_on_open_and_replaced_on_save`: 版 3 のプロジェクトの組 F のファイルを版 1 のバイト列 (名前は内容の blake3) に置き換えて `pitch_marks` に並べる。 開いた直後 (ジョブの完了の前) は F を引けず、`pitch_job_count` が 1。 完了の後は F を版 2 で引ける。 ジョブの前後で `history_len`・Undo できる段の数・「未保存の変更あり」が変わらず、`jobs()` が空。 開いてジョブが終わった時点で、版 1 のファイルと `project.json` のバイト列は開く前と同じ。 保存すると、版 2 のファイルが `analysis\` にあって `pitch_marks` に並び、版 1 のファイルはない。 G の組 (版 2) は求め直さない
- M7 `m7_recovering_from_an_autosave_folder_recomputes_a_method_version_1_file` (`recovery_tests.rs`。 既存の P11 の復旧のテストの組み立てを使う): 自動保存のセッションのフォルダの F のピッチマークを版 1 のファイルにして復旧すると、F のジョブが始まり、完了すると版 2 で引ける。 G は求め直さない
- M8 `m8_method_version_2_and_3_files_are_used_without_a_job`: F を版 2、G を版 3 のファイルにして開くと、`pitch_job_count` が 0 で、F は版 2、G は版 3 のまま引ける

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-io read_project_pitch_marks` 相当のフィルターと `cargo test -p vox-core m6_ m7_ m8_`
Expected: 版 1 を捨てるテストと M7 が FAIL (版 1 のファイルがそのまま使われる)。 M6・M8 と版 2・3 を使うテストは PASS してよい (今の振る舞いの固定)

- [ ] **Step 3: `read_project_pitch_marks` で版 1 を捨てる**

`DISCARDED_PITCH_MARK_METHOD_VERSION` を置き、ファイルを読んだ直後 (重複の判定より前) に版がこれと等しければ `continue` する。 doc comment の捨てるファイルの並びに「求め方の版が 1」を足す。

- [ ] **Step 4: テストのデータの版を 2 にする**

`## 期待値を変えるテスト` の「版 1 のファイルを開くと捨てる」の行のとおり。 `sample_marks` と vox-io の `pitch_marks_file.rs` は変えない。

- [ ] **Step 5: 通ることを確かめる**

Run: `cargo test --workspace`
Expected: すべて PASS (`test result:` に FAILED がない)

- [ ] **Step 6: 変異で確かめる**

捨てる条件を `>= 1` (すべて捨てる) と `== 2` にして、それぞれ M8 と M7 が FAIL することを確かめ、戻す。

- [ ] **Step 7: コミット**

`feat: 求め方の版 1 のピッチマークを開くときに捨てて求め直す`

---

### Task 3: 文書 (tech-spec、glossary、ADR)

**Files:**
- Modify: `docs/tech-spec.md` (`## 解析アルゴリズム` の表のピッチマークの行と、ピッチマークの求め方の段落、`## 永続化` の開くときに捨てるファイル、`## スレッド設計` のジョブを自動で始める条件)
- Modify: `docs/glossary.md` (`estimate_pitch_marks` と `PITCH_MARK_METHOD_VERSION` の行)
- Create: `docs/adr/0032-pitch-marks-by-normalized-correlation.md`

- [ ] **Step 1: tech-spec を改める**

feature doc の `### 文書` のとおり。 求め方の段落は、特徴 (直前の 1 周期の波形との正規化相関)、2 つ目以降の置き方 (窓の長さ T(p)、候補を [q − e, q + e] に絞ること、平均を引かないこと、有限でないサンプル、同じ値、最大が 0 以下なら予測)、マークは隣り合う周期の間でそろった位置であること、版が 2 であること、版 1 だけを求め直す例外 (ADR 0032) を書く。 「保存したピッチマークは版が変わっても求め直さずに使う」は版 2 以上に限る旨に改める。 `## スレッド設計` の「ピッチマークのファイルを書いた自動保存のフォルダからの復旧では、ジョブは始まらない」に、版 1 のファイルの組を除く旨を足す。

- [ ] **Step 2: glossary を改める**

`estimate_pitch_marks`: 置く位置を「最初は波形の正の極大、2 つ目以降は直前の 1 周期の波形と形がいちばん揃う位置 (隣り合う周期の間でそろった位置)」に。 `PITCH_MARK_METHOD_VERSION`: 「初版は 1」のあとに「今の版は 2」を足す。

- [ ] **Step 3: ADR 0032 を書く**

ADR 0031 と同じ形 (日付・対象クレート (依存ではない判断なので `なし`。 docs/adr/README.md のとおり)・状態、背景、選択肢、決定、結果)。 決定は feature doc の `### 文書` の 3 つ。 背景と選択肢は design doc の `## 背景` と `## 検討した代替案` から。 ADR 0031 と f046 の feature doc は書き換えない。

- [ ] **Step 4: 確かめる**

Run: `pwsh scripts/check-adr.ps1`
Expected: エラーなし

- [ ] **Step 5: コミット**

`docs: ピッチマークの求め方の版 2 を tech-spec・glossary・ADR に書く`
