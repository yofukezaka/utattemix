# f112: 声の時間伸縮と間の伸縮の部品 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音高と長さを 1 回の処理で変える PSOLA (`psola_stretch`) と、間の静かな所を削る・繰り返す部品 (`gap_shrink`・`gap_extend`) を vox-dsp に作り、合成音の自動テストで品質を確かめる。 製品のどこからもまだ使わない (f113 が使う)。

**Architecture:** vox-dsp に `stretch.rs` (声の時間伸縮と周期の端数) と `gap.rs` (間の伸縮) を足す。 `psola.rs` の窓の幅と重ね合わせを `pub(crate)` にして共有し、`psola_shift` の動作と結果は変えない。 品質テストは vox-core の `tests/time_stretch_quality.rs` に置き、今の `tests/psola_quality.rs` の測定器 (Pyin の F0、倍音の振幅、理想の復元の差) を `tests/common/quality.rs` に移して両方から使う。

**Tech Stack:** Rust (vox-dsp。 新しい依存なし)、vox-core の結合テスト (vox-analysis の `Pyin`、vox-testkit の `formant_voice`・`harmonic`・`noise`)

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-22-f112-time-stretch-dsp.md` (`## 実装範囲`、`## 検証項目` S1〜S8)
- design doc: `docs/superpowers/specs/2026-12-22-phase3-time-foundation-design.md` (`### 声の伸縮と周期の端数` 160 行、`### 間の伸縮` 177 行、`### 数値` 219 行)
- ADR 0042、Issue: #238

## Global Constraints

- `psola_shift`・`psola_shift_with_span` の動作と結果を変えない。 今の vox-dsp と vox-core の PSOLA のテストは、期待値を変えずに成功する
- 新しい依存を足さない。 vox-dsp はワークスペースのほかのクレートに依存しない
- 移調の比は `[0.5, 2.0]` に収める (有限の正の数でない比は 1)。 伸縮の比には上限を設けない
- 端数の吸収は 1 周期あたり 10 セント未満 (周期の長さの比で `2^(10/1200) − 1` 未満。 実装は 8 セント `2^(8/1200)` を上限に使う。 判断は docs/thoughts/2026-12-22-f112-time-stretch-quality-rulings.md)。 返す差は半周期以内
- つなぎの長さ (5 ms) と繰り返す長さ (20〜50 ms) は引数で受ける。 部品の中に既定値を持たない (既定値は f113・f114 が持つ)
- どの入力でも panic せず、出力は有限の値で、求めた長さちょうど。 同じ入力からビット単位で同じ結果を返す (乱数を使うなら入力の値から決める)
- 品質の基準を満たせないときは、基準を緩めず報告する (設計ステージに戻す)
- テストの期待値は literal (基準の値、長さ、合成信号の定義から決まる値) で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる

## Review Focus

1. 伸ばす区間が 1 周期より短い・ピッチマークが 0 か 1 つ: panic せず、求めた長さの有限の出力を返す (Task 1 の `degenerate_inputs_return_finite_output`)
2. 移調の比が NaN・0・負・無限大: 1 として扱う (Task 1)
3. `carry_in` が半周期を超える値・NaN: 半周期に収める、NaN は 0 (Task 2 の `carry_in_is_clamped`)
4. 間の素材が 1 サンプル・0 サンプル、出力の長さが 0: panic せず求めた長さ (Task 3 の `degenerate_gaps`)
5. 削る量が最大 (出力の長さ 1) のとき: 出力の両端が元のサンプルのまま (Task 3)

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 関数と型の名前、引数の形 | `stretch.rs`: `pub struct StretchInput<'a> { pub signal: &'a [f32], pub marks: &'a [usize], pub source_positions: &'a [f64], pub ratios: &'a [f64], pub carry_in: f64 }`、`pub struct StretchOutput { pub samples: Vec<f32>, pub carry_out: f64, pub cycle_ratios: Vec<f64> }`、`pub fn psola_stretch(input: &StretchInput) -> StretchOutput`。 `source_positions[i]` は出力のサンプル i に当たる元の位置 (`signal` の中の小数の位置。 単調に増える)、`ratios[i]` は出力のサンプル i の移調の比。 出力の長さは `source_positions.len()` (`ratios` が短ければ足りない分は 1)。 `gap.rs`: `pub fn gap_shrink(region: &[f32], out_len: usize, joint: usize) -> Vec<f32>`、`pub fn gap_extend(region: &[f32], material: &[f32], out_len: usize, joint: usize, repeat: (usize, usize)) -> Vec<f32>` (`region` は最も静かな所のサンプル、`material` は素材を広げてよい範囲のサンプル、`repeat` は繰り返す長さの下限と上限のサンプル数) |
| `psola.rs` と共有するコード | `window_widths`・`overlap_add`・`is_usable`・`MIN_WINDOW_SUM`・`MIN_RATIO`・`MAX_RATIO` を `pub(crate)` にする。 ほかは共有しない (`synthesis_marks` は今の経路だけが使う) |
| 周期の選び方 | 合成の位置 `τ_k` (出力の中の小数の位置) の元の位置 `s = source_positions[round(τ_k)]` (範囲外は端の値) に最も近い分析のマーク (同じ距離なら前) の切り出しを置く。 伸ばすときは同じ周期が繰り返し選ばれ、縮めるときは飛ばされる。 次の位置は `τ_{k+1} = τ_k + D_j / ratio(τ_k) × (1 + c_k)` (`D_j` は `j` の前方の間隔、`c_k` は端数の吸収の補正) |
| 合成の位置の始まりと終わり | 始まり: `s_0 = source_positions[0]` 以下で最も近い分析のマーク `m_a` を選び、`τ_0 = (m_a − s_0) + carry_in` (出力の 0 より前でよい)。 前の元のサンプルを `carry_in` だけ後ろへずらして続けた信号と位相が合う。 終わり: 窓の左の端が `out_len` に届くまで置く (`psola_shift` と同じ)。 窓の和が 1e-6 以下のサンプルは、`source_positions` の位置の元のサンプル (線形補間) を使う |
| 端数を周期に配る重み | 終わりの目標: `s_end = source_positions[out_len − 1] + 1` 以上で最も近い分析のマーク `m_b` が、出力の `out_len + (m_b − s_end)` に来ると位相が合う。 先読みで補正なしの軌道が届く位置との差を、その近くの別のマーク (前後のマーク) の中で差が最も小さいものを選んで半周期以内にし (`d`)、各周期へ等しい重みで配る (1 周期あたり上限 8 セント)。 配りきれない残りを `carry_out` (後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか。 符号つき、半周期以内) として返す。 始まりで受け取った `carry_in` も同じ配り方で 0 へ近づける (始まりと終わりの両方の差を合わせて先読みし、1 回の配り方で決める)。 `cycle_ratios` は各合成の周期の、補正の比 `1 + c_k` (テストが 10 セント未満を確かめるため) |
| 窓の形 | `psola_shift` と同じ非対称の Hann 窓 (左の幅 `m_j − m_{j−1}`、右の幅 `m_{j+1} − m_j`) |
| ピッチマークが 0 か 1 つ、使えないとき | 重ね合わせをせず、出力のサンプル i を `source_positions[i]` の元のサンプルの線形補間にする (範囲外は端の値)。 `carry_out` は 0、`cycle_ratios` は空 |
| 間のつなぎの形 | 等パワー (`sin`・`cos` の 1/4 周期) で重ねる。 雑音と無音の間は相関が低いため、線形だと音量が落ち込む |
| 縮める並べ方 | `region` の頭 `h = ceil(out_len / 2)` と尻 `out_len − h` を残し、その境で長さ `min(joint, h, out_len − h, 削る量)` のつなぎで、頭の続き (`region[h..h+j]`) と尻の手前 (`region[len−(out_len−h)−j .. len−(out_len−h)]`) を重ねる。 出力の両端は `region[0]` と `region[len−1]` のまま |
| 延ばす並べ方 | `region` を頭と尻の半分に分け、間に `material` から切り出した塊を並べる。 塊の長さは `repeat` の範囲、開始位置は `material` の中。 長さと開始位置は、入力 (`region.len()`、`material.len()`、`out_len`、塊の番号) から作る SplitMix64 の値で決める (同じ入力なら同じ並び。 周期が規則的にならない)。 隣り合う塊と頭・尻は `joint` (と塊の長さの半分の小さい方) の等パワーで重ねる。 `material` が `repeat.0` より短ければ、`material` の全体を塊として繰り返す。 `material` が空なら `region` を素材にする。 どちらも空なら 0 で埋める |
| S6 の音量の比べ方と基準 | 出力と元の素材を 10 ms の窓 (5 ms ずつ進める) の RMS (dB) にし、つなぎを含む窓の RMS が、元の素材の窓の RMS の最小 − 3 dB 以上、最大 + 3 dB 以下 |
| 合成音 | 一定の音高: 100 Hz・200 Hz・400 Hz (48 kHz で周期 480・240・120 サンプル。 整数の周期なので「周期が合う条件」を作れる)。 ビブラート: 220 Hz・5.5 Hz・±50 セント (今の品質テストと同じ)。 声色は `formant_voice`、端数の周期の測定は `harmonic` (倍音 10 個) を使う。 雑音は `noise` (シード固定)、小さい声の混じる雑音は雑音 + 200 Hz の `formant_voice` を −20 dB |
| 周期が合う条件と端数が残る条件 | 周期が合う: 一定の音高で、元の区間の長さと出力の長さが両方とも周期の整数倍 (例: 200 Hz で元 48 周期 (11520) → 出力 96 周期 (23040)、比 2.0)。 端数が残る: 出力の長さを周期の整数倍 + 0.37 周期にする |
| 継ぎ目の指標の範囲 | 元の信号の前 (100 ms) + 伸縮した部分 + 後ろ (100 ms、`carry_out` を四捨五入したサンプル数だけずらして続ける) をつないだ信号で、2 つの継ぎ目の前後 2 周期の 2 階差の絶対値の最大 ≤ 元の信号 (母音の中、端の 5 ms を除く) の 2 階差の絶対値の最大 × 1.1 |
| 各周期の端数のずれの測り方 | `cycle_ratios` の各値の `|1200 × log2(r)|` < 10 (自己申告の確認) と、`harmonic` の出力を、40 ms (1920 サンプル) 以上の窓を 1 周期ずつ進めて比が一定の部分のすべての周期を覆い、正規化自己相関のピーク (放物線補間) で測った周期 (測った窓が 0 個なら失敗)が、目標の周期から 10 セント未満 (独立の確認) |
| テストの置き場所 | vox-dsp の単体テスト (`stretch.rs`・`gap.rs` の `mod tests`) に S4・S5・S6・S7・S8。 vox-core の `tests/time_stretch_quality.rs` に S1・S2・S3 と S5 の継ぎ目 |

---

### Task 1: 声の時間伸縮 (端数なし)

**Files:**
- Create: `crates/vox-dsp/src/stretch.rs`
- Modify: `crates/vox-dsp/src/psola.rs` (共有する関数と定数を `pub(crate)` にするだけ)、`crates/vox-dsp/src/lib.rs` (`mod stretch;`、`pub use stretch::{StretchInput, StretchOutput, psola_stretch};`、モジュールの doc)

**Interfaces:**
- Produces: `StretchInput`・`StretchOutput`・`psola_stretch` (上の表)。 本タスクでは `carry_in` を受けるが端数の吸収はせず、`carry_out` は先読みで求めた差 `d` (半周期以内) をそのまま返し、`cycle_ratios` はすべて 1.0。 Task 2 が吸収を足す

- [ ] **Step 1: 失敗するテストを書く** (`stretch.rs` の `mod tests`。 信号は 48 kHz の 200 Hz の `harmonic` を自前で作る (vox-dsp の dev-dependency の vox-testkit を使う)。 マークは周期 240 の倍数)
  - `output_has_the_requested_length`: 元 [2400, 14400) (50 周期) を出力 24000 (比 2.0) と 6000 (比 0.5) に → 長さ 24000・6000、全サンプル有限
  - `unit_map_reproduces_the_signal`: `source_positions[i] = 2400 + i`、比 1 → 出力と元の差の最大が 1e-4 以下 (重ね合わせを通るためビット一致は求めない)
  - `stretched_tone_keeps_the_period`: 比 2.0 の出力で、中央の正のゼロ交差の間隔の中央値が 240 ± 1
  - `ratio_changes_the_period`: 長さ比 1、移調の比 2.0 → 間隔の中央値 120 ± 1。 移調の比 0.5 → 480 ± 1
  - `invalid_ratios_are_one`: 比に NaN・0・−1・∞ → 比 1 と同じ出力 (ビット一致)
  - `degenerate_inputs_return_finite_output`: マーク 0 個・1 個・狭義に増えない → 長さどおり、有限、`source_positions` の線形補間と一致。 伸ばす区間が 100 サンプル (1 周期 240 より短い) → 長さどおり、有限。 出力の長さ 0 → 空
  - `same_input_same_bits`: 2 回呼んで `samples` がビット一致
  - `existing_psola_is_unchanged`: 今の `psola.rs` のテストがそのまま通る (コマンドで確かめる)
- [ ] **Step 2: RED を確かめる**: `cargo test -p vox-dsp stretch`
- [ ] **Step 3: `psola_stretch` を実装する** (上の表の「周期の選び方」「合成の位置の始まりと終わり」「窓の形」「ピッチマークが 0 か 1 つ」)
- [ ] **Step 4: GREEN を確かめる**: `cargo test -p vox-dsp`
- [ ] **Step 5: コミット**: `feat: vox-dsp に音高と長さを 1 回で変える PSOLA を加える`

### Task 2: 周期の端数の吸収と持ち越し

**Files:**
- Modify: `crates/vox-dsp/src/stretch.rs`

**Interfaces:**
- Consumes: Task 1 の `psola_stretch`
- Produces: `carry_out` (吸収した後の残り)、`cycle_ratios` (各合成の周期の補正の比)。 規則は上の表の「端数を周期に配る重み」

- [ ] **Step 1: 失敗するテストを書く** (200 Hz、周期 240)
  - **S4** `carry_out_is_within_half_period`: 元 50 周期 → 出力 = 100 周期 + 0.37 周期 (24089) → `|carry_out| ≤ 120`。 出力 = 100 周期 + 0.5 周期 (24120) → `|carry_out| ≤ 120` (半周期ちょうどでも収まる)
  - **S4** `long_region_absorbs_to_zero`: 出力 = 100 周期 + 0.37 周期 → 100 周期 × 0.578% × 240 ≈ 138 サンプルまで吸収できるので `carry_out == 0.0`。 短い区間: 元 4 周期 → 出力 8 周期 + 0.37 周期 (2009) → 吸収できるのは約 11 サンプルなので `carry_out != 0.0` かつ `|carry_out| ≤ 120`
  - **S3 (単体)** `cycle_ratios_stay_under_10_cents`: 上の 2 つの場合で、すべての `cycle_ratios` が `|1200 × log2(r)| < 10.0`
  - **S5** `carry_in_is_absorbed`: `carry_in = 100.0`、元 50 周期 → 出力 50 周期 (12000、比 1) → `carry_out == 0.0`。 `carry_in = 100.0`、元 4 周期 → 出力 4 周期 → `|carry_out| ≤ 120`、`carry_out != 0.0`
  - **S5** `carry_in_aligns_the_start`: `carry_in = 60.0` で、出力の先頭 1 周期と「元の信号を 60 サンプル後ろへずらした信号」の、出力の位置 [0, 240) の差の RMS が、ずらさない信号との差の RMS より小さい
  - `carry_in_is_clamped`: `carry_in = 1000.0` は 120 と同じ出力、`carry_in = NaN` は 0 と同じ出力 (ビット一致)
- [ ] **Step 2: RED を確かめる**: `cargo test -p vox-dsp stretch`
- [ ] **Step 3: 端数の吸収を実装する**
- [ ] **Step 4: GREEN を確かめる**: `cargo test -p vox-dsp`
- [ ] **Step 5: コミット**: `feat: vox-dsp の時間伸縮で周期の端数を吸収し、残りを返す`

### Task 3: 間の伸縮

**Files:**
- Create: `crates/vox-dsp/src/gap.rs`
- Modify: `crates/vox-dsp/src/lib.rs` (`mod gap;`、`pub use gap::{gap_extend, gap_shrink};`)

**Interfaces:**
- Produces: `gap_shrink`・`gap_extend` (上の表)。 SplitMix64 は `gap.rs` の中の private な関数

- [ ] **Step 1: 失敗するテストを書く** (48 kHz、joint 240 (5 ms)、repeat (960, 2400) (20〜50 ms)。 雑音は `vox_testkit::noise(7, 0.01, n)`)
  - **S6** `shrink_noise`: 雑音 4800 → 出力 1200 と 4799 (削る量が最大寄りと 1 サンプル) → 長さどおり、`out[0] == region[0]`、`out[last] == region[last]`、S6 の音量の基準 (上の表) を満たす
  - **S6** `shrink_to_one_sample`: 出力 1 → `[region[0]]`。 出力 2 → `[region[0], region[last]]`
  - **S6** `extend_noise`: 雑音 4800 (素材も同じ) → 出力 9600・48000 → 長さどおり、両端が元のまま、音量の基準を満たす
  - **S6** `extend_noise_with_a_quiet_voice`: 雑音 + 200 Hz の声 (−20 dB) の素材で、出力 48000 → 音量の基準を満たす。 出力の自己相関の、20〜50 ms のラグの最大が 0.5 未満 (繰り返しが規則的でない)
  - **S7** `silence_stays_silent`: 全部 0 の region と素材 → 縮める・延ばすの出力が全部 0
  - **S7** `degenerate_gaps`: 素材 1 サンプル、素材 239・240・241 サンプル (つなぎの長さの前後)、素材 0 サンプル、region 1 サンプル、出力の長さ 0 → panic せず長さどおり、有限
  - **S8** `gaps_are_deterministic`: 同じ入力で 2 回呼んでビット一致
- [ ] **Step 2: RED を確かめる**: `cargo test -p vox-dsp gap`
- [ ] **Step 3: `gap_shrink`・`gap_extend` を実装する**
- [ ] **Step 4: GREEN を確かめる**: `cargo test -p vox-dsp`
- [ ] **Step 5: コミット**: `feat: vox-dsp に間を削る・繰り返す部品を加える`

### Task 4: 品質テスト

**Files:**
- Create: `crates/vox-core/tests/common/mod.rs`、`crates/vox-core/tests/common/quality.rs`、`crates/vox-core/tests/time_stretch_quality.rs`
- Modify: `crates/vox-core/tests/psola_quality.rs` (測定器を `common::quality` から使う。 テストの中身と期待値は変えない)、`crates/vox-core/Cargo.toml` (vox-dsp が dev-dependency になければ足す)

**Interfaces:**
- Consumes: Task 1〜3 の `psola_stretch`・`StretchInput`・`StretchOutput`
- Produces: `common::quality` の `measure_f0`、`f0_error_median`、`envelope_rms`、`ideal_reconstruction_rms` (今の psola_quality.rs の同名・同等の関数を移したもの。 名前は移す前と同じにする)

- [ ] **Step 1: 測定器を移す**: psola_quality.rs の測定の関数 (Pyin の F0、Goertzel、包絡の差、理想の復元の差、中央値) を `common/quality.rs` に移し、psola_quality.rs から使う。 `cargo test -p vox-core --test psola_quality --release` が移す前と同じく全件成功することを確かめる
- [ ] **Step 2: 失敗するテストを書く** (`time_stretch_quality.rs`。 合成音と条件は上の表。 元の区間は母音の中。 伸縮した部分の前後に元の信号を 100 ms ずつつなぐ。 判定は伸縮した部分の端 50 ms を除いた範囲)
  - **S1** `stretch_only_meets_the_limits`: 100・200・400 Hz の一定の音高で、元 1.0 秒 (周期の整数倍に丸める) を比 0.5・1.0・2.0、元 100 ms を比 2.0 → F0 の誤差の中央値 ≤ 5 セント、包絡の差の上乗せ ≤ 1.5 dB (100・200 Hz) / 5.5 dB (400 Hz)、継ぎ目 ≤ 1.1 倍。 ビブラート (220 Hz) を比 0.5・2.0 → 目標は時間を伸ばしたビブラートの曲線 (出力の時刻 t の音高 = 元の時刻 `source_positions[t]` の音高) で、F0 の誤差の中央値 ≤ 5 セント、包絡 ≤ 1.5 dB、継ぎ目 ≤ 1.1 倍
  - **S2** `stretch_with_shift_meets_the_limits`: 200 Hz で、長さ比 0.5・2.0 × 移調の比 0.5・2.0 (−1200・+1200 セント) の 4 通り 。 移調の比は伸縮した部分の両端で 1 にし、内側で 50 ms 以下で目標の比へ移る (製品と同じ形) → 同じ 3 つの基準 (包絡の段は移調後の音高で決める)
  - **S3** `fraction_meets_the_limits`: 200 Hz と 400 Hz で、出力を周期の整数倍 + 0.37 周期 (長い区間 1.0 秒と短い区間 100 ms)、移調の比 1.0 と 1.5 (比 1.5 は S2 と同じく両端で 1 に戻す) → `cycle_ratios` と自己相関の周期のどちらでも各周期のずれ < 10 セント、`carry_out` を反映して後ろをつないだ信号で包絡と継ぎ目の基準を満たす (F0 の中央値の基準は当てない)
  - **S5** `carried_start_meets_the_seam_limit`: 前の元の信号を `carry_in = 60.0` サンプルずらして続けた信号の後ろに、`carry_in = 60.0` で伸縮した部分をつなぐ → 始まりの継ぎ目 ≤ 1.1 倍、`|carry_out| ≤ 半周期`
- [ ] **Step 3: RED を確かめる (コンパイルエラーか失敗)**: `cargo test -p vox-core --test time_stretch_quality --release`
- [ ] **Step 4: 基準を満たすまで Task 1〜3 の実装を直す** (基準を緩めない。 満たせなければ `NEEDS_CONSULT` か `BLOCKED` で報告する)
- [ ] **Step 5: GREEN を確かめる**: `cargo test -p vox-core --release --test time_stretch_quality --test psola_quality` と `cargo test -p vox-dsp`
- [ ] **Step 6: コミット**: `test: vox-core に時間伸縮の品質テストを加える`

### Task 5: 文書

**Files:**
- Modify: `docs/tech-spec.md` (`## ボーカル処理`、`## テスト戦略` の音質の回帰テストの行)、`docs/glossary.md`

- [ ] **Step 1: RED**: `grep -n 'psola_stretch\|gap_shrink\|gap_extend\|carry_out' docs/tech-spec.md docs/glossary.md` → 0 件
- [ ] **Step 2: `## ボーカル処理` に時間伸縮 (周期の選び方、始まりと終わりの位相)、端数 (8 セントの上限、等しい重み、`carry_in`・`carry_out` の意味)、間の伸縮 (等パワーのつなぎ、縮める・延ばす並べ方、SplitMix64 で決める並び) を書く。 `## テスト戦略` の音質の回帰テストの行に時間伸縮の基準 (周期が合う条件の F0 5 セント、端数の各周期 10 セント未満、包絡 1.5・5.5 dB、継ぎ目 1.1 倍、S6 の ±3 dB) を足す**
- [ ] **Step 3: `docs/glossary.md` に `psola_stretch`・`StretchInput`・`StretchOutput`・`gap_shrink`・`gap_extend` と、周期の端数の行のコード上の名前 (`carry_in`・`carry_out`) を足す**
- [ ] **Step 4: GREEN**: Step 1 の grep で各名前が 1 件以上
- [ ] **Step 5: コミット**: `docs: 時間伸縮と間の伸縮の方式を tech-spec と用語集に書く`
