# f027 vox-dsp と vox-analysis を作り pYIN で F0 を推定する Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** DSP の部品のクレート vox-dsp と解析のクレート vox-analysis を作り、差し替えられる F0 推定器のトレイトと、それを実装する pYIN を置く (Issue #70)。

**Architecture:** vox-dsp は窓関数・STFT・FFT による YIN の差分関数を持つ。 vox-analysis は `F0Estimator`・`AnalysisProgress` (トレイト)、`F0Track`、`Pyin` を持つ。 pYIN はフレームごとの候補の計算を rayon で並列にし (フレームの間で値を混ぜないので、スレッドの数によらず結果が同じ)、ビタビは順に計算する。 アプリの挙動は変えない。

**Tech Stack:** Rust (edition 2024)、rustfft、realfft、rayon、vox-model (`Cents`・`FrameCount`)、vox-testkit (開発用)。

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-12-f027-f0-estimation.md` (検証項目 F1〜F12)
- design doc: `docs/superpowers/specs/2026-12-12-phase2-analysis-display-design.md` (`### 解析の流れと出力`、`### クレートと依存の追加`)

## Global Constraints

- 新しいクレートの Cargo.toml は `edition.workspace = true`、`rust-version.workspace = true`、`license = "MIT"` を持つ
- vox-dsp の `[dependencies]` は rustfft・realfft だけ。 vox-analysis の `[dependencies]` は vox-dsp・vox-model・rayon だけ。 vox-testkit は `[dev-dependencies]` にだけ入れる (F10)
- 推定する音高の範囲は 55 Hz 以上 1760 Hz 以下。 受け付けるサンプルレートは 8000 Hz 以上 384000 Hz 以下
- `F0Track` の値: F0 は有声のフレームだけが持ち、有限。 有声確率は 0.0 以上 1.0 以下で NaN でない。 全サンプルが 0 でも有限でない値を作らない
- 同じ入力からは、スレッドの数によらずビット単位で同じ `F0Track` を返す
- 依存を加えたら `docs/adr/README.md` のテンプレートで ADR を書く (ADR の番号は 0028 から)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- 新しい公開の型・関数の名前は `docs/glossary.md` にあるものを使う。 glossary にない公開の名前 (`YinDifference` など) は glossary に行を足す
- コメント・doc コメントは日本語で書き、既存のクレート (vox-model、vox-testkit) の書き方に合わせる

## Review Focus

- 無音・デジタル無音の頭と末尾で 0 で割り、NaN や ±∞ を作る (F5) → Task 3 の `zero_frame_has_no_candidates` と Task 4 の `invariants_hold_for_zero_and_padded_input`
- 白色雑音を有声と判定する (pYIN の HMM の観測確率の作り方で起こりやすい) (F4) → Task 4 の `white_noise_and_silence_are_unvoiced`
- サンプルレートの両端 (8000 Hz で 1 周期 8 サンプル、384000 Hz で FFT が 32768 点) で精度が落ちる、または時間がかかりすぎる (F8) → Task 4 の `sample_rate_extremes_meet_f1_target`
- rayon の並列で、スレッドの数により浮動小数点の和の順番が変わる (F8) → Task 4 の `thread_count_does_not_change_result`
- キャンセルの後に部分的な結果を返す、または進捗が減る (F7) → Task 4 の `progress_is_monotonic_and_cancel_returns_none`

## 実装計画で決めること への回答

- pYIN のパラメーター (Task 3・4 で定数にする。 F1〜F4 を満たさない場合に限り値を調整してよく、調整したら報告に書く)
  - ホップ: `max(1, sample_rate / 200)` (整数の割り算。 約 5 ms。 44100 Hz で 220、48000 Hz で 240、8000 Hz で 40、384000 Hz で 1920)
  - 最大の遅れ `tau_max = ceil(sample_rate / 55)`、最小の遅れ `tau_min = max(2, floor(sample_rate / 1760))`、差分関数の積分の長さ `W = tau_max`、フレームの長さ `W + tau_max + 1`
  - i 番目の解析のフレームは、元音源のサンプル `i × hop − (W + tau_max + 1) / 2` (整数の割り算) から始まるフレームの長さの区間とし、音源の外は 0 で埋める (フレームの中央が元音源時刻 i × ホップに来る)。 フレームの数は PCM が空なら 0、そうでなければ `ceil(len / hop)`
  - 閾値: `s_k = 0.01 × k` (k = 1..=100)。 重みは Beta(α = 2, β = 18) の確率密度を各 `s_k` で求め、和が 1 になるように割ったもの
  - 候補: 各閾値について、`tau_min..=tau_max` で累積平均正規化差分 `d'` が閾値未満になる最初の極小 (その τ から `d'` が増えに転じるまで進めた位置) を候補とし、その閾値の重みを足す。 どの閾値でも見つからない分の重みの和に 0.01 を掛けた値を、`tau_min..=tau_max` で `d'` が最小の τ に足す。 同じ τ の候補は確率を合わせる
  - 候補の τ は、`d'` の 3 点による放物線補間で小数にする (分母が 0 なら整数の τ のまま)。 (実装では、8000 Hz の F8 を満たすため、補間を割る前の `d` の 3 点で行い、`d` が極小でないときだけ `d'` で行うように変えた。 `docs/thoughts/2026-12-12-f027-pyin-hmm-and-interpolation.md` の 1) 周波数は `sample_rate / τ`、音高は `6900 + 1200 × log2(f / 440)` セント
  - 無音の扱い: フレームの `Σ x_j²` (j < W + tau_max + 1) が 1e-12 以下なら候補を作らない。 `d'` の累積の和が 0 のときは `d'(τ) = 1` とする (0 で割らない)
  - HMM の状態: 音高のビンは 3300 セント (55 Hz) から 9300 セント (1760 Hz) まで 20 セントおきの 301 個。 有声のビン 301 個と無声のビン 301 個の計 602 状態
  - 遷移: 音高は前のビンから ±12 ビン以内へ、距離 d の重み `13 − |d|` (三角形) をビンの範囲の中で和が 1 になるように割って移る。 有声と無声の切り替わりは 0.01、とどまるのは 0.99。 無声のビンの間も同じ音高の遷移を使う。 初期は一様
  - 観測: 有声のビン b は、そのフレームの候補のうち最も近いビンが b のものの確率の和 × 0.5。 無声のビンは `(1 − 0.5 × Σ 候補の確率) / 301`
  - ビタビは対数で計算する (確率 0 は `f64::NEG_INFINITY`)。 同じ値のときは番号の小さい状態を選ぶ
  - 出力: 経路が有声のビン b にいるフレームは有声とし、その F0 は、そのフレームの候補のうち音高がビン b の中心に最も近いもの (補間した値) とする。 有声確率はそのフレームの候補の確率の和を 0.0〜1.0 に収めた値とする (無声のフレームも持つ)
- FFT による YIN の差分関数: `d(τ) = E0 + E(τ) − 2 r(τ)`。 `E0 = Σ_{j<W} x_j²`、`E(τ) = Σ_{j=τ}^{τ+W−1} x_j²` (f64 の累積和)、`r(τ) = Σ_{j<W} x_j x_{j+τ}` を realfft の相互相関で求める (FFT の長さはフレームの長さ + W 以上の 2 のべき)。 丸めで負になった値は 0 にする
- トレイトのメソッド:
  - `pub trait F0Estimator { fn estimate(&self, pcm: &[f32], sample_rate: u32, progress: &dyn AnalysisProgress) -> Option<F0Track>; }` (キャンセルされたら `None`)
  - `pub trait AnalysisProgress { fn report(&self, fraction: f64); fn is_cancelled(&self) -> bool; }` (推定器は呼び出し側のスレッドからだけ呼ぶ)
- 形:
  - `F0Track { hop: FrameCount, frames: Vec<F0Frame> }`。 `F0Track::new(hop: FrameCount, frames: Vec<F0Frame>) -> F0Track` (hop が 0 なら panic)、`hop()`、`frames() -> &[F0Frame]`、`len()`、`is_empty()`。 `#[derive(Debug, Clone, PartialEq)]`
  - `pub struct F0Frame { pub f0: Option<Cents>, pub voiced_probability: f64 }`。 有声の判定は `f0.is_some()` (`pub fn is_voiced(&self) -> bool`)。 F0 と有声の判定が食い違う値を作れない
  - `Stft::new(frame_len: usize, hop: usize) -> Stft` (frame_len < 2 または hop == 0 なら panic)、`frame_len()`、`hop()`、`bin_count()` (= frame_len / 2 + 1)、`frame_count(signal_len: usize) -> usize` (空なら 0、そうでなければ `ceil(signal_len / hop)`)、`magnitudes(&mut self, signal: &[f32], frame: usize, out: &mut [f64])` (フレームの中央を `frame × hop` に置き、外は 0 で埋め、`hann(frame_len)` を掛けた振幅スペクトルを `out` (長さ `bin_count()`) に書く)。 全フレームを一度に返さない (10 分で 12 万フレームあり大きいため)
  - `hann(len: usize) -> Vec<f64>`: 対称の窓 `0.5 − 0.5 cos(2πn / (len − 1))`。 len が 0 なら空、1 なら `[1.0]`
  - `YinDifference::new(window: usize, max_lag: usize) -> YinDifference`、`compute(&mut self, frame: &[f32], out: &mut [f64])` (`frame` の長さは `window + max_lag + 1`、`out` の長さは `max_lag + 1`)
  - `Pyin::new() -> Pyin` (`Default` も実装)
- 並列の区切りとキャンセル: 解析のフレームを 256 個ずつの区切りに分け、区切りを順に処理する。 区切りの中を rayon の `par_iter` で並列に計算し、順番を保って集める。 区切りの前ごとに `is_cancelled()` を確かめ、区切りの後ごとに進捗を報告する (候補の計算で 0.0〜0.9)。 ビタビも 256 フレームおきにキャンセルを確かめ、0.9〜1.0 を報告する。 最初に 0.0、結果を返す直前に 1.0 を報告する
- スレッドの数によらず同じ結果: 1 つのフレームの計算は 1 つのスレッドの中で閉じ、フレームの間で値を足し合わせない。 rayon の `collect` は順番を保つ。 ビタビは順に計算する
- F1 の音高: 58 Hz、110 Hz、220 Hz、440 Hz、880 Hz、1700 Hz (正弦波と倍音を持つ音のそれぞれ)。 倍音を持つ音は 5 倍音までで、k 倍音の振幅は 1/k (ナイキスト周波数以上の倍音は入れない)。 振幅 0.5、長さ 1.0 秒、サンプルレート 44100 Hz
- vox-testkit に足す部品: `pub fn harmonic(sample_rate: u32, frequency: f64, harmonics: usize, amplitude: f64, frames: usize) -> Vec<f32>` (k 倍音の振幅を `amplitude / k`、ナイキスト周波数以上の倍音は入れない)
- 確かめる手段と置き場所: すべて `cargo test`。 vox-dsp の単体テストは各モジュールの `#[cfg(test)]`、pYIN の候補の単体テストは `crates/vox-analysis/src/pyin/` の `#[cfg(test)]`、F1〜F8 は `crates/vox-analysis/tests/pyin_accuracy.rs` と `crates/vox-analysis/tests/estimator.rs`、F10 は `crates/vox-analysis/tests/manifest.rs` (Cargo.toml を文字列で読んで `[dependencies]` の節のキーを確かめる)、F11 は `pwsh scripts/check-adr.ps1` と `cargo deny check licenses`

## 判定の共通の定め (Task 4 のテスト)

- 判定対象のフレーム: 信号の始まりから 50 ms 後 (`sample_rate × 0.05` サンプル) 以上、終わりの 50 ms 前以下の元音源時刻 `i × hop` を持つフレーム。 有声と無音をつないだ信号では、区間ごとにその区間の始まりと終わりから 50 ms を除く
- F0 の誤差: `|f0 − 正解| `(セント)。 正解は一定の音高では `6900 + 1200 × log2(f / 440)`、グライドは `vox_testkit::signal::glide_cents(start, end, frames, i × hop)`、ビブラートは `vox_testkit::signal::vibrato_cents(sample_rate, center, depth, rate, i × hop)`
- 割合: 条件を満たすフレームの数 / 判定対象のフレームの数 ≥ 0.95

---

### Task 1: vox-dsp を作り、窓関数・STFT・YIN の差分関数と rustfft・realfft の ADR を置く

**Files:**
- Create: `crates/vox-dsp/Cargo.toml`、`crates/vox-dsp/src/lib.rs`、`crates/vox-dsp/src/window.rs`、`crates/vox-dsp/src/stft.rs`、`crates/vox-dsp/src/yin.rs`
- Create: `docs/adr/0028-rustfft.md`、`docs/adr/0029-realfft.md`
- Modify: `docs/glossary.md` (`YinDifference` の行を `## 解析` に足す)

**Interfaces:**
- Consumes: なし
- Produces: `vox_dsp::hann(len: usize) -> Vec<f64>`、`vox_dsp::Stft`、`vox_dsp::YinDifference` (形は「実装計画で決めること への回答」)

- [ ] **Step 1: 失敗するテストを書く**

`window.rs`:
```rust
#[test]
fn hann_is_zero_at_both_ends_and_one_at_center() {
    assert_eq!(hann(5), vec![0.0, 0.5, 1.0, 0.5, 0.0]);
    assert_eq!(hann(1), vec![1.0]);
    assert!(hann(0).is_empty());
}
```
`yin.rs` (手で計算した値):
```rust
#[test]
fn difference_matches_hand_computed_values() {
    let frame = [1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 1.0];
    let mut yin = YinDifference::new(4, 4);
    let mut out = [0.0; 5];
    yin.compute(&frame, &mut out);
    for (got, want) in out.iter().zip([0.0, 4.0, 8.0, 4.0, 0.0]) {
        assert!((got - want).abs() < 1e-9, "{got} != {want}");
    }
}
```
`stft.rs`:
```rust
#[test]
fn sine_peak_is_in_the_bin_of_its_frequency() {
    // 8000 Hz で 1000 Hz、frame_len 256 → ビンの幅 31.25 Hz、1000 Hz はビン 32
    let signal = vox_testkit::signal::sine(8000, 1000.0, 0.5, 4000);
    let mut stft = Stft::new(256, 64);
    let mut out = vec![0.0; stft.bin_count()];
    stft.magnitudes(&signal, 10, &mut out);
    let peak = out.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
    assert_eq!(peak, 32);
}
#[test]
fn frame_count_is_ceil_of_length_over_hop() {
    let stft = Stft::new(256, 64);
    assert_eq!(stft.frame_count(0), 0);
    assert_eq!(stft.frame_count(64), 1);
    assert_eq!(stft.frame_count(65), 2);
    assert_eq!(stft.bin_count(), 129);
}
```

- [ ] **Step 2: テストが失敗することを確かめる**

Run: `cargo test -p vox-dsp`
Expected: コンパイルエラー (`hann`・`Stft`・`YinDifference` が未定義)

- [ ] **Step 3: vox-dsp を実装する**

Cargo.toml は Global Constraints の形。 依存は `cargo add rustfft realfft -p vox-dsp` で最新版を入れ、vox-testkit を `[dev-dependencies]` に `path` で入れる。 `lib.rs` は 3 つを再公開する。 YIN の差分関数は「実装計画で決めること への回答」の式。

- [ ] **Step 4: テストが通ることを確かめる**

Run: `cargo test -p vox-dsp`
Expected: 4 件 PASS

- [ ] **Step 5: ADR 0028 (rustfft)・0029 (realfft) を書き、glossary に `YinDifference` を足す**

feature doc の `### ADR` の表の内容。 6 項目をすべて書き、ライセンスが「使ってよい」区分に入ることを `cargo deny check licenses` の結果で確かめて書く。

- [ ] **Step 6: 検査してコミットする**

Run: `cargo clippy -p vox-dsp --all-targets -- -D warnings`、`cargo deny check licenses`
Expected: 警告なし、`licenses ok`
```bash
git add crates/vox-dsp docs/adr/0028-rustfft.md docs/adr/0029-realfft.md docs/glossary.md Cargo.lock
git commit -m "feat: vox-dsp を作り窓関数・STFT・YIN の差分関数を置く"
```

### Task 2: vox-analysis を作り、推定器のトレイトと F0Track、rayon の ADR、vox-testkit の倍音の部品を置く

**Files:**
- Create: `crates/vox-analysis/Cargo.toml`、`crates/vox-analysis/src/lib.rs`、`crates/vox-analysis/src/f0.rs`
- Create: `crates/vox-analysis/tests/estimator.rs`、`crates/vox-analysis/tests/manifest.rs`
- Create: `docs/adr/0030-rayon.md`
- Modify: `crates/vox-testkit/src/signal.rs` (`harmonic` を足す)

**Interfaces:**
- Consumes: なし (vox-dsp は依存に加えるだけで、Task 3 から使う)
- Produces: `F0Estimator`、`AnalysisProgress`、`F0Track`、`F0Frame` (形は「実装計画で決めること への回答」)、`vox_testkit::signal::harmonic`

- [ ] **Step 1: 失敗するテストを書く**

`tests/estimator.rs` (F6):
```rust
struct FixedEstimator;
impl F0Estimator for FixedEstimator {
    fn estimate(&self, _pcm: &[f32], _sample_rate: u32, progress: &dyn AnalysisProgress) -> Option<F0Track> {
        progress.report(1.0);
        Some(F0Track::new(FrameCount(100), vec![
            F0Frame { f0: Some(Cents(6900.0)), voiced_probability: 0.75 },
            F0Frame { f0: None, voiced_probability: 0.25 },
        ]))
    }
}
```
推定器を `&dyn F0Estimator` で受け取る関数 `fn run(estimator: &dyn F0Estimator, pcm: &[f32]) -> Option<F0Track>` をテストの中に置き、`run(&FixedEstimator, &[0.0; 10])` が hop `FrameCount(100)`、2 フレーム、1 フレーム目 `Some(Cents(6900.0))`・0.75・有声、2 フレーム目 `None`・0.25・有声でない、を返すことを確かめる (Task 4 で同じ `run` に `&Pyin::new()` を渡すテストを足す)。

`F0Track::new(FrameCount(0), vec![])` が panic することを `#[should_panic]` で確かめる。

`tests/manifest.rs` (F10): `include_str!("../Cargo.toml")` と `include_str!("../../vox-dsp/Cargo.toml")` を読み、`[dependencies]` の節のキーが vox-analysis は `rayon`・`vox-dsp`・`vox-model`、vox-dsp は `realfft`・`rustfft` だけであり、両方に `license = "MIT"` の行があることを確かめる。

vox-testkit の `signal.rs` に `harmonic` のテスト: `harmonic(8000, 1000.0, 5, 1.0, 8)` は 4 倍音 (4000 Hz = ナイキスト) 以上を入れないので、`sine(8000, 1000.0, 1.0, 8)` と `sine(8000, 2000.0, 0.5, 8)` と `sine(8000, 3000.0, 1.0/3.0, 8)` のサンプルごとの和に等しい (差が 1e-6 以下)。

- [ ] **Step 2: テストが失敗することを確かめる**

Run: `cargo test -p vox-analysis` と `cargo test -p vox-testkit`
Expected: コンパイルエラー (未定義)

- [ ] **Step 3: 実装する**

依存は `cargo add rayon -p vox-analysis` と `path` の vox-dsp・vox-model、`[dev-dependencies]` に vox-testkit。 doc コメントに、`F0Track` の値の範囲の契約 (Global Constraints) と、i 番目のフレームが元音源時刻 i × ホップに当たることを書く。

- [ ] **Step 4: テストが通ることを確かめる**

Run: `cargo test -p vox-analysis` と `cargo test -p vox-testkit`
Expected: すべて PASS

- [ ] **Step 5: ADR 0030 (rayon) を書く**

feature doc の `### ADR` の表の rayon の行の内容 (vox-analysis のフレームの計算の並列化と、f032 が作る vox-core のワーカープール)。

- [ ] **Step 6: 検査してコミットする**

Run: `cargo clippy --workspace --all-targets -- -D warnings`、`cargo deny check licenses`、`pwsh scripts/check-adr.ps1`
Expected: 警告なし、`licenses ok`、最後の行が `True`
```bash
git add crates/vox-analysis crates/vox-testkit docs/adr/0030-rayon.md Cargo.lock
git commit -m "feat: vox-analysis を作り F0 推定器のトレイトと F0Track を置く"
```

### Task 3: pYIN のフレームごとの候補を計算する

**Files:**
- Create: `crates/vox-analysis/src/pyin/mod.rs`、`crates/vox-analysis/src/pyin/candidates.rs`

**Interfaces:**
- Consumes: `vox_dsp::YinDifference` (Task 1)
- Produces (crate の中だけ): `pub(crate) struct Candidate { pub cents: f64, pub probability: f64 }`、`pub(crate) fn cumulative_mean_normalized(d: &[f64], out: &mut [f64])`、`pub(crate) fn frame_candidates(d_prime: &[f64], tau_min: usize, tau_max: usize, sample_rate: u32) -> Vec<Candidate>`、`pub(crate) struct PyinFrameAnalyzer` (`new(sample_rate: u32)`、`hop()`、`analyze(&mut self, pcm: &[f32], frame: usize) -> Vec<Candidate>`。 フレームの切り出し・無音の扱い・差分関数・候補を 1 フレームぶん行う)

- [ ] **Step 1: 失敗するテストを書く**

```rust
#[test]
fn cumulative_mean_normalized_matches_hand_computed_values() {
    let mut out = [0.0; 5];
    cumulative_mean_normalized(&[0.0, 4.0, 8.0, 4.0, 0.0], &mut out);
    for (got, want) in out.iter().zip([1.0, 1.0, 4.0 / 3.0, 0.75, 0.0]) {
        assert!((got - want).abs() < 1e-12);
    }
}
#[test]
fn zero_difference_does_not_divide_by_zero() {
    let mut out = [0.0; 4];
    cumulative_mean_normalized(&[0.0, 0.0, 0.0, 0.0], &mut out);
    assert_eq!(out, [1.0, 1.0, 1.0, 1.0]);
}
#[test]
fn single_symmetric_dip_gives_one_candidate_at_its_lag() {
    // τ = 10 に深さ 0.05 の対称な谷。 sample_rate 1000 なら 100 Hz = 6900 + 1200 × log2(100 / 440) セント
    let mut d_prime = vec![1.0; 21];
    d_prime[9] = 0.5; d_prime[10] = 0.05; d_prime[11] = 0.5;
    let c = frame_candidates(&d_prime, 2, 20, 1000);
    assert_eq!(c.len(), 1);
    assert!((c[0].cents - 4334.995_771_5).abs() < 1e-6);
    assert!(c[0].probability > 0.70 && c[0].probability < 0.80);
}
```
Beta(2, 18) の累積分布は 0.05 で約 0.26 なので、確率は約 0.74 + 0.0026 になる。

`zero_frame_has_no_candidates`: `PyinFrameAnalyzer::new(44100)` に 44100 サンプルの 0 を渡し、フレーム 0・100・199 の候補が空。

`sine_frame_has_a_candidate_near_its_pitch`: 44100 Hz の 440 Hz の正弦波 (振幅 0.5、44100 サンプル) のフレーム 100 で、確率が最大の候補の音高と 6900 セントの差が 5 セント以下、確率の和が 0.0 より大きく 1.0 以下。 境界の反対側として、`frame_candidates` の確率の和が、谷が閾値の最大 (1.0) 以上の `d'` (すべて 1.0) では 0.01 (見つからない分の 0.01 倍だけ) であることを確かめる。

- [ ] **Step 2: テストが失敗することを確かめる**

Run: `cargo test -p vox-analysis pyin`
Expected: コンパイルエラー

- [ ] **Step 3: 実装する**

パラメーターは「実装計画で決めること への回答」。 Beta の確率密度は `x^(α−1) (1−x)^(β−1)` を各閾値で求め、和で割る (ベータ関数の定数は割ると消えるので計算しない)。 1.0 の閾値では密度は 0。

- [ ] **Step 4: テストが通ることを確かめる**

Run: `cargo test -p vox-analysis pyin`
Expected: PASS

- [ ] **Step 5: コミットする**
```bash
git add crates/vox-analysis/src
git commit -m "feat: pYIN のフレームごとの F0 の候補を計算する"
```

### Task 4: pYIN の HMM と `Pyin` を作り、精度・キャンセル・決定性を確かめる

**Files:**
- Create: `crates/vox-analysis/src/pyin/viterbi.rs`
- Modify: `crates/vox-analysis/src/pyin/mod.rs` (`Pyin` と `F0Estimator` の実装)、`crates/vox-analysis/src/lib.rs` (`Pyin` を公開)、`crates/vox-analysis/tests/estimator.rs` (`run(&Pyin::new(), ...)` を足す)
- Create: `crates/vox-analysis/tests/pyin_accuracy.rs`
- Modify (食い違いがある場合だけ): `docs/tech-spec.md` の `## クレート構成`・`## 解析アルゴリズム`

**Interfaces:**
- Consumes: Task 2 の `F0Estimator`・`AnalysisProgress`・`F0Track`・`F0Frame`、Task 3 の `PyinFrameAnalyzer`・`Candidate`
- Produces: `vox_analysis::Pyin` (`new()`、`Default`、`F0Estimator` の実装。 f028 と f032 が使う)

- [ ] **Step 1: 失敗するテストを書く** (`tests/pyin_accuracy.rs`。 判定は「判定の共通の定め」)

- `steady_tones_meet_target` (F1): 44100 Hz で 58・110・220・440・880・1700 Hz の `sine` と `harmonic(…, 5, …)` (振幅 0.5、44100 サンプル) のそれぞれで、有声かつ誤差 10 セント以下のフレームの割合 ≥ 0.95
- `glide_meets_target` (F2): 44100 Hz、220 Hz → 440 Hz、44100 サンプルの `glide` で、誤差 20 セント以下の割合 ≥ 0.95
- `vibrato_meets_target` (F3): 44100 Hz、中心 440 Hz、振れ幅 50 セント、5.5 Hz、88200 サンプルの `vibrato` で、誤差 20 セント以下の割合 ≥ 0.95
- `white_noise_and_silence_are_unvoiced` (F4): `noise(1, 0.5, 44100)` と `silence(44100)` で、有声でないフレームの割合 ≥ 0.95。 440 Hz の正弦波 22050 サンプル + 無音 22050 サンプル + 正弦波 22050 サンプルで、無音の区間の判定対象のフレームの 95% 以上が F0 を持たず、正弦波の 2 つの区間の判定対象のフレームの 95% 以上が有声 (切り替わりの両側)
- `invariants_hold_for_zero_and_padded_input` (F5): F1〜F4 と次の入力のすべてのフレームで、`f0` が `Some` なら有限、有声確率が `0.0..=1.0` で NaN でない。 入力は全サンプルが 0 (44100 サンプル)、無音 4410 + 440 Hz の正弦波 44100 + 無音 4410
- `run_accepts_pyin_through_the_trait` (F6、`tests/estimator.rs`): `run(&Pyin::new(), &sine(44100, 440.0, 0.5, 44100))` が `Some` で、hop が `FrameCount(220)`、フレームの数が 200
- `progress_is_monotonic_and_cancel_returns_none` (F7): 報告を `RefCell<Vec<f64>>` に記録する進捗で、最初が 0.0、最後が 1.0、減らない。 `is_cancelled` が 3 回目の呼び出しから `true` を返す進捗では `None`。 最初から `true` なら `None`、ずっと `false` なら `Some` (キャンセルの前と後)
- `thread_count_does_not_change_result` (F8): `rayon::ThreadPoolBuilder::new().num_threads(1)` と `num_threads(4)` のプールの `install` の中で、44100 Hz の 440 Hz の `vibrato` (88200 サンプル) を推定し、フレームごとの `f0` の `to_bits` と有声確率の `to_bits` が同じ。 rayon は `[dev-dependencies]` に入れなくても `[dependencies]` にあるので使える
- `sample_rate_extremes_meet_f1_target` (F8): 8000 Hz の 440 Hz と 1000 Hz、44100 Hz・48000 Hz・384000 Hz の 440 Hz の正弦波 (それぞれ 1 秒) で、F1 の目標を満たす。 8000 Hz の hop は 40、384000 Hz の hop は 1920

- [ ] **Step 2: テストが失敗することを確かめる**

Run: `cargo test -p vox-analysis`
Expected: コンパイルエラー (`Pyin` が未定義)

- [ ] **Step 3: 実装する**

`viterbi.rs` に HMM (状態・遷移・観測は「実装計画で決めること への回答」)。 `Pyin::estimate` は、サンプルレートが範囲外なら panic (`# Panics` に書く)、PCM が空なら進捗 0.0 と 1.0 を報告して 0 フレームの `F0Track` を返す。 並列の区切り・キャンセル・進捗は「実装計画で決めること への回答」。 rayon のスレッドプールは作らない (呼び出し側のプールで動く)。 F1〜F4 を満たさない場合は、パラメーターを調整してよい (観測の 0.5 の係数、切り替わりの確率、Beta の母数など)。 調整した値と理由を報告に書く。

- [ ] **Step 4: テストが通ることを確かめる**

Run: `cargo test -p vox-analysis`
Expected: すべて PASS。 debug ビルドで `pyin_accuracy` が 60 秒を超える場合は報告に書く

- [ ] **Step 5: tech-spec と照らし、全体の検査をしてコミットする**

`docs/tech-spec.md` の `## クレート構成`・`## 解析アルゴリズム` と実装が食い違えば合わせる。
Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`、`pwsh scripts/check-adr.ps1`
Expected: すべて成功。 既存のテストは期待値を変えずに通る (F12)
```bash
git add crates/vox-analysis docs/tech-spec.md
git commit -m "feat: pYIN の HMM と Pyin を作り F0 を推定する"
```
