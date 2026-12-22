# テンポ・拍・小節の頭の判定 実装計画 (Issue #253 / f125)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** カラオケの音から、テンポの区切りの列 (`TempoSections`) を求める計算 `analyze_tempo` を vox-analysis に作る。

**Architecture:** 音を 12 kHz に変換し、音量をそろえて、4 ms 間隔の発音の強さの曲線を作る。 曲線の長い FFT で拍の速さを選び、曲全体の複素の和を最大にする周波数と位相で細かくする。 20 秒の窓ごとの速さが曲全体の速さからずれ続けるときだけ、区切りを探す。

**Tech Stack:** Rust、vox-dsp (`StreamResampler`・`Stft`・`realfft`)、rayon。 新しい依存は加えない。

**Spec:** [f125](../specs/2026-12-22-f125-tempo-analysis.md)、[design doc](../specs/2026-12-22-phase3-tempo-key-offset-design.md) (`### 判定と探索の数値`、「自動の区切り」、`### テンポの区切りと格子`)

## Global Constraints

- 識別子は英語、コメント・文書は日本語。 新しい依存を加えない。 vox-testkit は `[dev-dependencies]` にだけ入れ、vox-testkit 自身は何にも依存しない
- 初期値は design doc のとおり: 12 kHz、512 点の窓、4 ms (48 サンプル) 間隔、`log1p(30 × 振幅)`、0.5 秒の移動平均、時刻の補正 +8 ms、BPM 60〜200、最短 10 秒、窓 20 秒、区間 30 秒、BPM の差 1%
- 調整してよい値は `crates/vox-analysis/src/tempo/tuning.rs` の 1 か所に、根拠のコメントつきの定数で集める (f128 が変える)
- 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 並列にするのはフレームごと・窓ごとの写像だけとし、和は番号の順に 1 スレッドで足す
- テストの期待値は literal で書き、本番の関数で計算しない。 合成の伴奏が返す正解の時刻は、vox-testkit の値なので期待値に使ってよい。 境界は両側の値で確かめる
- `cargo test` は `opt-level = 1` で動く。 長い伴奏のテストは 12 kHz の PCM で作り、テスト 1 件を 5 秒以内、vox-analysis に加えるテストの合計を 60 秒以内に収める
- アプリからは呼ばない。 保存形式も変えない

## Review Focus

1. 有限でないサンプルと直流のずれを含む音: 誤りにならず、ない場合と同じテンポになる (Task 2・3)
2. 終わりに 60 秒の無音が付いた曲: 音量のそろえ方と判定が変わらない (Task 3)
3. 始まりの 30 秒に打楽器がなく、和音だけの曲: 区切りが入らず、テンポが合う (Task 4)
4. 10 分の曲: BPM と終わりの拍が合う (Task 3)
5. ちょうど一定の音 (サイン波だけ): 「判定できない」になる (Task 3)

## 実装計画で決めること への答え

| 項目 | 答え |
| --- | --- |
| 位相の当てはめ | Task 3 の「細かくする」。 複素の和の大きさが最大になる周波数を、格子を狭めながら探す |
| 区切りを探す計算 | Task 4 |
| 小節の頭の重み | 発音の強さと和音の変化を、それぞれ平均からの相対の差にし、1 対 1 で足す (`tuning.rs` で調整してよい) |
| 音量のそろえ方 | 0.1 秒のブロックの RMS のうち、最大のブロックの 1% 以上のものだけの二乗平均を求め、0.1 にそろえる (Task 2) |
| 進み具合の重み、並列の範囲 | 変換 0〜0.35、発音の強さ 0.35〜0.80、テンポ 0.80〜1.0。 並列は STFT のフレームの塊と、20 秒の窓 |
| 名前、具体値、置き場所 | 各 Task のとおり。 公開の API のテストは `crates/vox-analysis/tests/tempo.rs`、内部の関数のテストは各モジュールの中 |

---

### Task 1: 合成の伴奏 (vox-testkit)

**Files:** Create `crates/vox-testkit/src/accompaniment.rs`、Modify `crates/vox-testkit/src/lib.rs`

**Interfaces (Produces):**

```rust
/// 途中の時刻 at (秒) から後のテンポ。
pub struct TempoSpan { pub at: f64, pub bpm: f64 }

pub struct AccompanimentSpec {
    pub sample_rate: u32,
    pub seconds: f64,
    /// 最初の要素の at は使わない (曲の始まりから)。 2 つ目以降の at は、その時刻以降で最初の小節の頭から効く。
    pub tempo: Vec<TempoSpan>,
    /// 最初の小節の頭の時刻 (秒)。 lead_in が偽なら、それより前は無音。
    pub first_bar: f64,
    /// 真なら、最初の小節の頭より前にも、0 秒まで逆向きに拍を並べる (弱起)。
    pub lead_in: bool,
    pub beats_per_bar: usize,
    /// 小節ごとに順に繰り返す和音 (MIDI ノート番号の列)。
    pub chords: Vec<Vec<f64>>,
    pub drums: bool,
    /// ハイハットの刻み (既定は 8 分)。 Task 3 で加える。
    pub hats: HatDivision, // enum HatDivision { Quarters, Eighths }
    /// 打楽器を鳴らさない範囲 (秒)。
    pub drumless: Option<(f64, f64)>,
    /// 拍の揺れ。 振れ幅 (最大と最小の差。 秒) と周期 (秒) の正弦。
    pub sway: Option<(f64, f64)>,
    /// 打楽器の音を抜く割合 (0 以上 1 以下) と種。
    pub dropout: Option<(f64, u64)>,
    /// 雑音の振幅と種。
    pub noise: Option<(f64, u64)>,
    /// (始まりの時刻, 曲の終わりでの速さの倍率)。 始まりから終わりまで直線で変える。
    pub slowdown: Option<(f64, f64)>,
    /// 音を 0 にする範囲 (秒)。 拍は裏で進み続ける。
    pub mute: Option<(f64, f64)>,
    /// (時刻, ずらす秒)。 その時刻以降で最初の小節の頭から、後ろの拍をすべてずらす。
    pub phase_jump: Option<(f64, f64)>,
}
impl AccompanimentSpec { pub fn new(sample_rate: u32, seconds: f64, bpm: f64) -> Self }
pub struct Accompaniment { pub pcm: Vec<f32>, pub beats: Vec<f64>, pub bars: Vec<f64> }
pub fn accompaniment(spec: &AccompanimentSpec) -> Accompaniment
```

`new` の既定: `first_bar` 0.0、`lead_in` 偽、4 拍、和音は C・G・Am・F (`[60,64,67]`・`[55,59,62]`・`[57,60,64]`・`[53,57,60]`)、打楽器あり、ほかはなし。

**音の作り:** すべて減衰する正弦の和で作る (乱数の雑音はサンプルレートで中身が変わるため、`noise` だけに使う)。 ナイキスト周波数以上の成分は入れない。 音は 1 サンプル目から立ち上がり (立ち上がり 1 ms 以内)、始まりは `round(時刻 × sample_rate)` とする。

- キック: 1 拍目と 3 拍目 (偶数番目の拍)。 1 拍目は 3 拍目の 1.5 倍の振幅。 60 Hz と 120 Hz、減衰の時定数 60 ms
- スネア: 2 拍目と 4 拍目。 180・330・1200・2100・3300 Hz、時定数 50 ms
- ハイハット: すべての 8 分音符。 3100・3700・4300・5200 Hz、時定数 15 ms、小さい振幅
- 和音: 小節ごとに、各音の 1〜3 倍音 (振幅 1/k) を次の小節の頭まで鳴らす。 始まりに 5 ms のフェード、終わりに 5 ms のフェード
- 全体の最大の絶対値は 0.9 以下にする (固定の係数で。 曲ごとの正規化はしない)

- [ ] **Step 1:** 失敗するテストを書く。 literal の期待値は次のとおり
  - `beats_follow_the_tempo`: 120 BPM、4 秒 → `beats` = `[0.0, 0.5, …, 3.5]`、`bars` = `[0.0, 2.0]` (誤差 1e-9)
  - `a_lead_in_fills_beats_before_the_first_bar`: 120 BPM、4 秒、`first_bar` 1.25、`lead_in` 真 → `beats` は `0.25, 0.75, 1.25, …, 3.75`、`bars` は `[1.25, 3.25]`。 偽なら `beats` は 1.25 から始まり、1.24 秒より前の PCM がすべて 0
  - `a_tempo_change_starts_at_the_next_bar`: 120 → 60 BPM、`at` 3.0、12 秒 → `bars` = `[0.0, 2.0, 4.0, 8.0]`
  - `a_phase_jump_shifts_later_beats`: 120 BPM、`(3.0, 0.1)`、8 秒 → `bars` = `[0.0, 2.0, 4.1, 6.1]`
  - `sway_moves_beats_by_half_the_range_at_most`: 振れ幅 0.04、周期 8 秒、120 BPM → 2.0 秒の拍が 2.02、6.0 秒の拍が 5.98 (`+ 0.02·sin(2πt/8)`)
  - `slowdown_stretches_the_last_beats`: 120 BPM、20 秒、`(10.0, 0.5)` → 10 秒より前の拍は 0.5 秒おき、最後の 2 拍の間隔は 0.8 秒以上 1.0 秒以下
  - `mute_silences_the_range`: 範囲の中がすべて 0 で、前後が 0 でない。 `beats` は変わらない
  - `the_same_spec_gives_the_same_pcm`、`peak_is_at_most_0_9`、`drumless` の範囲で 3 kHz 以上の成分が消えること (隣り合うサンプルの差の二乗和が、範囲の外の 10% 未満)
- [ ] **Step 2:** 既定値を返すスタブで失敗を確かめる: `cargo test -p vox-testkit accompaniment`
- [ ] **Step 3:** 実装する。 揺れ・飛び・減速は、鳴らす前の拍の時刻に適用する。 正弦は、複素の回転の漸化式で作って速くする (5 分・12 kHz の伴奏を `opt-level = 1` で 1.5 秒以内)
- [ ] **Step 4:** テストが通ることを確かめ、`feat: テスト用の合成の伴奏を作る` でコミットする

### Task 2: 発音の強さの曲線 (vox-dsp、vox-analysis)

**Files:** Create `crates/vox-dsp/src/spectrum.rs`、`crates/vox-analysis/src/karaoke.rs` (12 kHz への変換と音量)、`crates/vox-analysis/src/onset_envelope.rs`、`crates/vox-analysis/tests/tempo.rs`、`crates/vox-analysis/src/tempo/tuning.rs` (と `tempo/mod.rs`)。 Modify 両クレートの `lib.rs`、`crates/vox-analysis/src/vocal.rs` (`OverallProgress`・`StageProgress` を `progress.rs` に移して共有する。 サンプルレートの範囲の定数も共有する)

**Interfaces (Produces):**

```rust
// vox-dsp
/// 実数列の後ろに 0 を足して長さ fft_len にし、FFT の振幅 (fft_len / 2 + 1 個) を返す。 fft_len は signal.len() 以上で 2 以上 (違えば panic)。
pub fn real_magnitudes(signal: &[f64], fft_len: usize) -> Vec<f64>

// vox-analysis (公開。 f127 が使う)
pub struct OnsetEnvelope { /* values: Vec<f64> */ }
impl OnsetEnvelope {
    pub const FRAME_SECONDS: f64 = 0.004;
    pub fn values(&self) -> &[f64];
    /// フレーム index の元音源時刻。 時刻の補正はこの関数だけが行う。
    pub fn time_of(&self, index: usize) -> Seconds;
}
/// キャンセルなら None。 サンプルレートが 8000 未満か 384000 を超えれば panic (`analyze_vocal` と同じ)。
pub fn onset_envelope(pcm: &[f32], sample_rate: u32, progress: &dyn AnalysisProgress) -> Option<OnsetEnvelope>

// vox-analysis (内部。 f126 も使う)
pub(crate) const KARAOKE_SAMPLE_RATE: u32 = 12_000;
/// 有限でないサンプルを 0 にして 12 kHz にする。 長さは ceil(入力の長さ × 12000 / sample_rate)。
pub(crate) fn resample_karaoke(pcm: &[f32], sample_rate: u32, progress: &dyn AnalysisProgress) -> Option<Vec<f32>>
pub(crate) fn envelope_of(pcm_12k: &[f32], progress: &dyn AnalysisProgress) -> Option<OnsetEnvelope>
```

**計算:**
- 変換: `StreamResampler` を 1 チャンネル、容量 `INPUT_BUFFER_FRAMES` で作り、出力 4096 フレームずつ `render` する。 入力が尽きたら 0 を足す。 12 kHz の入力はそのまま写す。 `render` の失敗は起きないので `expect` とする
- 音量: 0.1 秒のブロックごとに自分の平均を引いた RMS (直流を除くため。 曲全体の平均は、無音を足すと変わるので使わない) のうち、最大のブロックの RMS の 1% 以上のものだけで二乗平均の平方根を求め、0.1 になる倍率を掛ける。 すべて 0 なら曲線もすべて 0
- 曲線: `Stft::new(512, 48)`。 振幅は `/ 256` してから `ln_1p(30 × 振幅)`。 前のフレームからの増分の正の部分を、周波数の低い方から足す (フレーム 0 は 0)。 前後 0.25 秒 (両側 62 フレーム。 端は、ある分だけで平均する) の移動平均を引き、負を 0 にする
- 時刻: `time_of(i) = i × 0.004 + 0.008`

- [ ] **Step 1:** 失敗するテストを書く
  - vox-dsp `real_magnitudes`: 長さ 1000、周期 10 の余弦を `fft_len` 1000 で → ビン 100 が 500 (誤差 1e-6)、ほかは 1e-6 以下。 奇数の長さ (1001) と、0 を足す場合の直流の値
  - `resample_karaoke`: 44100 Hz の 44100 フレーム → 12000、44101 → 12001、空 → 空。 12000 Hz は同じ値。 48000 Hz の 1000 Hz のサイン波 (1 秒) が、中央 0.5 秒で 12000 Hz のサイン波と 0.01 以内
  - T2: 無音の中の 1.0 秒・2.0 秒・3.5 秒の短い音 (`vox_testkit` のサイン波を貼る。 立ち上がりは急) で、曲線の山の `time_of` が、それぞれ 5 ms 以内。 48000 Hz と 44100 Hz。 補正が 2 回かかっても、かからなくても落ちる (差が 8 ms になる) ことを、変異で確かめる
  - 音量: 同じ伴奏を 2^-12 倍にした曲線と、差が 1e-6 以内。 60 秒の無音を後ろに付けても、もとの範囲の曲線の差が 1e-6 以内
  - NaN を含む音が、そこを 0 にした音と同じ曲線になる。 0.1 の直流を足した音の山の時刻が、足さない音と 4 ms 以内
  - 空・無音: 値がすべて 0 (空なら空)
- [ ] **Step 2:** 失敗を確かめる
- [ ] **Step 3:** 実装する。 `progress.rs` への移動は、挙動を変えない別のコミットにする (`refactor: 解析の進捗の口を共有する`)
- [ ] **Step 4:** テスト、clippy、fmt を通し、`feat: カラオケの発音の強さの曲線を求める` でコミットする。 時刻の補正が 5 ms に収まらなければ、値を変えずに、測った値を報告する

### Task 3: 一定のテンポ、小節の頭、判定できない場合

**Files:** Create `crates/vox-analysis/src/tempo/{mod,periodicity,downbeat}.rs`。 Modify `tuning.rs`、`lib.rs`。 Test `crates/vox-analysis/tests/tempo.rs`

**Interfaces (Produces):**

```rust
pub enum TempoAnalysis { Detected(TempoSections), Undetectable }
/// キャンセルなら None。 サンプルレートの範囲と panic は `onset_envelope` と同じ。
pub fn analyze_tempo(pcm: &[f32], sample_rate: u32, progress: &dyn AnalysisProgress) -> Option<TempoAnalysis>

// 内部。 Task 4 が使う。 range は曲線のフレームの範囲。
pub(crate) struct BeatFit { pub frequency: f64 /* 拍 (Hz) */, pub eighth_time: f64 /* 8 分音符の 1 つの時刻 (秒) */, pub salience: f64, pub coherence: f64 }
pub(crate) fn fit_beat(envelope: &OnsetEnvelope, range: Range<usize>) -> Option<BeatFit>
/// 小節の頭の時刻の 1 つ。 range の始まりから半拍前以降で最初のもの。
pub(crate) fn find_bar_start(envelope: &OnsetEnvelope, pcm_12k: &[f32], range: Range<usize>, fit: &BeatFit) -> f64
```

**計算:**
1. **長さ:** `pcm.len() < 10 × sample_rate` なら `Undetectable` (元のサンプルで比べる)
2. **粗い速さ:** `range` の曲線から平均を引き、ハン窓を掛け、長さの 4 倍以上の最小の 2 の冪で `real_magnitudes`。 60〜200 BPM のビンごとに `P(f) + P(2f) + 0.5·P(4f)` を求め、最大の `f` を選ぶ (同じなら遅いほう)
3. **際立ち:** `salience` は、最大の値を、60〜200 BPM の中の値の中央値で割ったもの。 `SALIENCE_MIN` 未満か、曲線がすべて 0 なら `None` (判定できない)。 もう 1 つの条件として、曲線の値が `ONSET_PEAK_MIN` 以上のフレームが、曲線が 0 でない最初から最後までのフレーム数の `ONSET_PEAK_RATIO` (初期値 0.64%) に満たなければ `None` とする (一定のサイン波の曲線は、小さいがほぼ完全に周期的に揺れるため)。 `ONSET_PEAK_MIN` は、サイン波の最大の側と、打楽器のある伴奏の側の間で決める。 `SALIENCE_MIN` の値は、雑音だけの音 (種 20 通り、10 秒・60 秒・300 秒) の最大と、テストの伴奏の最小の、幾何平均に近い切りのよい値にし、測った 2 つの値をコメントに書く
4. **細かくする:** `Z(f) = Σ e[n]·exp(−2πi·f·t_n)` (窓なし。 平均は引く。 `t_n` は `time_of`) として、`|Z(f)|² + |Z(2f)|² + 0.25·|Z(4f)|²` が最大の `f` を、粗い値の前後 1 ビンを 21 点の格子に分け、最大の点の両隣の間に狭めることを、幅が `f` の 1e-7 倍を下回るまで繰り返して求める。 範囲は 60〜200 BPM に収める
5. **位相:** `Re[Z(2f)·e^{2πi·2f·τ}] + 0.5·Re[Z(4f)·e^{2πi·4f·τ}]` が最大の `τ` (0 以上、8 分音符の長さ未満) を、64 点の格子と、その後の同じ狭め方で求め、`eighth_time` とする
6. **`coherence`:** `|Z(2f)|` を、`range` の曲線の和 (平均を引く前) で割ったもの (0 以上 1 以下)。 Task 4 が使う
7. **小節の頭:** 4/4 とみなし、小節の中の 8 つの 8 分音符の位置ごとに、次の 2 つを小節で平均する
   - 発音の強さ: その時刻の前後 3 フレームの最大値
   - 和音の変化: 1 − cos(後ろの 4 つの 8 分音符の音名の強さの平均, 前の 4 つの平均)。 音名の強さは、8 分音符の中央の `Stft` (4096 点) から、55〜2000 Hz の山の頂点だけを半音に割り当て、オクターブを畳み、長さを 1 にそろえたもの。 前後が 4 つそろわない所と、無音の所は除く
   - それぞれを `(値 − 平均) / (平均 + 0.02)` にして 1 対 1 で足し、最大の位置を選ぶ (同じなら前)
8. **結果:** 区切り 1 つ。 `start` は `None`、`bpm = 60 × frequency`、`bar_start` は `find_bar_start`、`on_detected_beats` は真

- [ ] **Step 1:** 失敗するテストを `tests/tempo.rs` に書く。 判定の比べ方は次で統一する。 拍のずれ = 伴奏の `beats` のそれぞれと、結果の格子 (`bar_start + k × 60 / bpm`) の最も近い点との差。 小節の頭のずれも `bars` で同じようにする
  - T1: 101・120・127.3・196 BPM、12 kHz、300 秒 (120 BPM は 600 秒でも)。 BPM が 0.2% 以内、最後の拍のずれが 20 ms 以内
  - T1 (100 以下): 62・99・100 BPM、300 秒。 結果の BPM が、正しい速さかその 2 倍の 0.2% 以内。 正しい速さなら `beats` と、2 倍なら `beats` とその中間の時刻を合わせた列と比べ、最後の拍のずれが 20 ms 以内。 今の式では 2 倍になることと、その理由の記録 (`docs/thoughts/2026-12-23-tempo-octave-error.md`) をコメントに書く
  - T2: 120 BPM、60 秒、48000 Hz で、すべての拍のずれが 10 ms 以内
  - T3: 小節の頭のずれが 20 ms 以内。 `first_bar` 0.0、`first_bar` 3.3 (前は無音)、`first_bar` 1.75 で `lead_in` 真 (110 BPM、60 秒)
  - T4: 110 BPM、30 秒の 44100・48000・96000 Hz で、`bar_start` と、30 秒の位置に最も近い拍の時刻が、互いに 2 ms 以内。 8000 Hz と 384000 Hz (12 秒) で BPM が 0.5% 以内。 同じ伴奏を 2^-12 倍と、最大の絶対値が 1.0 になる倍率にして、BPM の差が 1e-6 以内、`bar_start` の差が 1e-6 秒以内
  - T7: 無音 (30 秒)、雑音だけ (種 3 通り、30 秒)、440 Hz のサイン波 (10 秒と 300 秒)、長さ 0 が `Undetectable`。 12000 Hz の伴奏で 120000 サンプルが `Detected`、119999 サンプルが `Undetectable`
  - T8: 進み具合が減らず、最初が 0.0、最後が 1.0。 始まる前、変換の途中、曲線の途中、テンポの途中 (進み具合が 0.1・0.5・0.85 以上になったとき) のキャンセルで `None`
  - T9: スレッド 1 本と 4 本の `rayon::ThreadPool` で、`TempoAnalysis` が等しい (`f64` の `to_bits` で比べる)
  - 終わりに 60 秒の無音を付けた 120 BPM の 60 秒の伴奏、NaN を混ぜた伴奏で、BPM が 0.2% 以内
- [ ] **Step 2:** スタブ (`Some(TempoAnalysis::Undetectable)` を返す) で失敗を確かめる
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** テスト、clippy、fmt を通す。 5 分の曲を `--release` で計算した時間を測って報告に書く
- [ ] **Step 5:** `feat: カラオケのテンポと小節の頭を判定する` でコミットする

`P(f)` の重み・小節の頭の重み・`SALIENCE_MIN` は調整してよい。 design doc の初期値 (Global Constraints) を変えないとテストが通らないときは、変えずに `NEEDS_CONSULT` を返す。 伴奏の音色を、テストが通るように変えない。

### Task 4: 自動の区切り

**Files:** Create `crates/vox-analysis/src/tempo/sections.rs`。 Modify `tempo/mod.rs`、`tuning.rs`。 Test `tests/tempo.rs`

**Interfaces:** Consumes `fit_beat`、`find_bar_start`。 Produces `pub(crate) fn find_sections(envelope, pcm_12k, whole: &BeatFit, …) -> Vec<TempoSection>` (`analyze_tempo` が使う)

**計算** (範囲を引数に取り、区切りが見つかったら前後の範囲で繰り返す):
1. **局所の速さ:** 20 秒の窓を 2.5 秒おきに取り、窓ごとに `fit_beat` を求める (並列)。 範囲の速さとの比 `r` を求め、2 倍・半分・1.5 倍・3 分の 2 倍のそれぞれから 1% 以内なら、その倍率で割って 1 の近くに直す。 `None` の窓は、手順 2 の積み上げではずれを足さず (`r = 1` と同じ)、手順 3 の境目選びでは数えない
2. **きっかけ:** `r − 1` を時刻で積み上げた列 (拍の位置のずれの秒) の最大と最小の差が `DRIFT_MIN_SECONDS` (初期値 0.1。 実際の曲で測った 40 ms の 2.5 倍) 以下なら、区切らない
3. **候補:** 境目の時刻を 1 秒おきに動かし、前の窓の `r` と後ろの窓の `r` を、それぞれの中央値で代表させたときの、差の絶対値の和が最小の境目を選ぶ。 前後のどちらかの判定できた窓が 3 個に満たない境目は除く。 和が同じ境目が続くときは、その範囲の中央にする
4. **当てはめ直し:** 前後の範囲で拍を当てはめ直す。 鳴り始めの下限は、範囲全体で今の条件を満たすか、範囲の中のどこか 20 秒 (5000 フレーム。 分母は固定) に `ONSET_PEAK_MIN` 以上のフレームが 32 個 (`ONSET_PEAK_RATIO` × 5000) 以上あれば、満たすとみなす (曲全体と 20 秒の窓に使う `fit_beat` の条件は変えない)。 後ろの範囲の小節の頭のうち、手順 3 で和が同じ境目の範囲の先頭の 15 秒前から末尾の 15 秒後までにあるものから、`Σ(境目より前) e·c_前 + Σ(境目より後) e·c_後` が最大のものを、区切りの始まりに選ぶ。 `c` は、それぞれの当てはめの `cos(2π·2f·(t − eighth_time)) + 0.5·cos(2π·4f·(t − eighth_time))`。 選んだ始まりで、前後の範囲の当てはめと小節の頭をもう 1 度だけ求め直し、始まりを、後ろの小節の頭のうち最も近いものにする
5. **採否:** 次をすべて満たすときだけ区切る
   - 前後の区間が 30 秒以上。 推定の誤差の分 0.1 秒を許す。 最初と最後の区間は、曲線が 0 でない最初と最後のフレームから数える (前後の無音は長さに入れない)
   - `|後ろの BPM / 前の BPM − 1|` が 1% 以上。 推定の誤差の分 0.05 ポイントを許す
   - 比が、2 倍・半分・1.5 倍・3 分の 2 倍のどれからも 1% より離れている
   - 前後の `coherence` を区間の長さで重み付けした平均が、範囲全体の `coherence` の `SPLIT_GAIN_MIN` 倍 (1.05。 初めの 1.2 では、180 秒を超える曲の 30 秒の区間を区切れない) 以上で、前後のどちらの当てはめも `None` でない
6. **結果:** 後ろの区切りの `start` と `bar_start` は同じ値。 すべて `on_detected_beats` は真

- [ ] **Step 1:** 失敗するテストを書く。 区切りが 1 つ入る場合は、前後の BPM が 0.5% 以内、始まりが `bars` の変わり目から 1 小節以内、`start == bar_start` を確かめる
  - T5: 120 → 126 BPM (120 秒、60 秒で変わる)。 120 → 105。 150 → 110
  - T5 の境: 前が 30 秒 (120 BPM の 15 小節) で後ろが 60 秒 → 入る。 前が 26 秒 → 入らない。 後ろが 30 秒 → 入る、26 秒 → 入らない
  - T5 の境: 120 BPM から 0.9% → 入らない。 1.0% → 入る。 1.1% → 入る (前後 90 秒ずつ)
  - 2 回変わる曲 (120 → 128 → 112、60 秒ずつ) で、区切りが 2 つ入る
  - T6 (どれも区切りが 1 つだけ): 揺れ 0.04 秒 (周期 40 秒、180 秒の曲) + 雑音 + 打楽器の抜け 20%。 終わりの 15 秒の減速 (倍率 0.7)。 途中の 20 秒の無音。 位相の飛び 0.12 秒 (120 BPM、180 秒の 90 秒の所)。 途中での 2 倍 (80 → 160)、半分 (160 → 80) は、8 分と 4 分の刻みの両方で、区切りが入らないことだけを確かめる (80 BPM は 4 分の刻みでも 160 と判定されることがあり、2 倍・半分の規則を通るとは限らない)。 1.5 倍 (120 → 180)、3 分の 2 倍 (180 → 120)
  - 2 倍・半分の規則そのものは、`sections.rs` の内部のテストで確かめる。 `OnsetEnvelope::from_values` で、拍の山を 8 分の裏より強くした曲線を組み立て、片側の窓が 80 BPM、もう片側が 160 BPM と当てはまることをテストの中で確かめたうえで、区切りが入らないことを求める。 倍率で直す処理と採否の倍率の条件を外す変異で落ちることを確かめる
  - 始まりの 30 秒に打楽器がない曲で、区切りが 1 つだけで、BPM が 0.2% 以内
- [ ] **Step 2:** 失敗を確かめる (T6 の列は、区切りを入れる変異で落ちることを確かめる)
- [ ] **Step 3:** 実装し、テスト・clippy・fmt を通す。 きっかけの積み上げの値と `coherence` の比を、T5 と T6 のそれぞれの件で測り、2 つの基準の両側の値として報告に書く。 `DRIFT_MIN_SECONDS` と `SPLIT_GAIN_MIN` は、その間で調整してよい
- [ ] **Step 4:** `feat: 途中でテンポが変わる所に区切りを入れる` でコミットする

### Task 5: 文書

**Files:** Create `docs/adr/0044-karaoke-analysis-method.md`。 Modify `docs/tech-spec.md`、`docs/glossary.md`、`docs/superpowers/specs/2026-12-22-phase3-tempo-key-offset-design.md` (`### 判定と探索の数値` の表だけ)

- [ ] **Step 1:** ADR 0044 を、ADR 0043 と同じ節の構成で書く (`対象クレート: なし`、日付 2026-12-23)。 動的計画法の拍追跡をやめた理由、曲全体の周期と区切りで表す理由、音量のそろえ方、既知の限界 (途中のテンポの変化・ドラムのない曲を実際の曲で測っていない、小節の頭は決めきれないことがある、6/8 は付点 4 分音符の速さになりうる、100 BPM 以下の曲は 2 倍に判定されることがあり「半分にする」で直す)。 キーの手法は f126 が書き足すことも書く
- [ ] **Step 2:** `docs/tech-spec.md`: 解析アルゴリズムの表の「拍・テンポ」の行をこの手法に改め、「拍の強さ」を消す。 節の本文に、発音の強さの時刻の定義、判定できない場合、途中のテンポの変化を実際の曲で測っていないこと、100 BPM 以下の曲が 2 倍に判定されることがあり「半分にする」で直すことを加える。 4 分の刻みの合成の伴奏では、66 BPM 以下でまれに 3 倍に判定された (300 秒では 0 件) ので、そのときは BPM を手で入力して直すことも加える。 中ほどだけ速さが変わって元に戻り、変わる部分が前後のどちらよりも長くない曲は、区切りが入らないことがあるので、区切りを手で加えて直すことも加える。 `crates/` の説明 (vox-dsp、vox-testkit、vox-analysis) に古い所があれば直す
- [ ] **Step 3:** `docs/glossary.md`: 発音の強さ (カラオケ。 `OnsetEnvelope`) と歌声用の発音検出との違い、`TempoAnalysis`
- [ ] **Step 4:** design doc の表に、`SALIENCE_MIN`・`ONSET_PEAK_MIN`・`ONSET_PEAK_RATIO`・`DRIFT_MIN_SECONDS`・`SPLIT_GAIN_MIN` の意味と値を「初期値」の行として加える。 根拠の列に、Task 3・4 で測った両側の値を書く。 「試作になかった」という段落が、値を加えた後も正しいように最小限で直す
- [ ] **Step 5:** `docs/adr/README.md` には一覧がないので変えない。 `pwsh scripts/check-adr.ps1` の最後が `True` であることを確かめ、`docs: カラオケのテンポの判定を ADR と仕様書に書く` でコミットする
