# f028 発音検出と HMM による音符分割、表現の分解 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** F0 推定の結果と音量から、解析のフレームの区別・音符・中心音高・ドリフト・タグ・信頼度を求める `analyze_vocal` を vox-analysis に作る (Issue #71)。

**Architecture:** `analyze_vocal` が、F0 推定 (`&dyn F0Estimator`) → 音量と区別 → 発音の強さ (SuperFlux・音量の立ち上がり・有声化) → 音符の HMM (ビタビ) と境界の規則 → 表現の分解・タグ・信頼度 の順に処理し、`VocalAnalysisOutput` (vox-model の `AnalysisFrames` と `AnalyzedNote` の列) を返す。 フレームごとの写像だけを rayon で並列にし、和・平均・中央値は逐次に求めてスレッドの数によらずビット単位で同じ結果にする。

**Tech Stack:** Rust、vox-dsp (`Stft`・`hann`)、vox-model、rayon (既存)、criterion (開発用。 ADR 0025)。

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-12-f028-note-segmentation.md` (N1〜N15)
- design doc: `docs/superpowers/specs/2026-12-12-phase2-analysis-display-design.md` (`### 解析の流れと出力`、`### 精度の検証とベンチマーク`)

## Global Constraints

- vox-analysis の `[dependencies]` は rayon・vox-dsp・vox-model のまま (既存の `tests/manifest.rs` が確かめる)。 criterion は `[dev-dependencies]` に加え、`[[bench]]` に `harness = false`
- 仕様が固定する値 (変えない): 無音の閾値 -50 dBFS (未満が無音)、ドリフトの低域通過 3 Hz、ビブラートの周期 4 Hz 以上 8 Hz 以下・振れ幅 30 セント以上・3 周期以上、しゃくりの 250 ms・50 セント・20 セント、フォールの 300 ms・100 セント、精度の目標 (音符の数が同じ、始まりと終わりの誤差 30 ms 以下、中心音高の誤差 10 セント以下)、解析の手法の版 1
- 調整してよい値 (下の「調整してよい値」の表): N1〜N4 と N14 を満たすためだけに変えてよい。 変えたら最終の値と理由を `docs/thoughts/2026-12-12-f028-segmentation-tuning.md` に記録する。 精度の目標・テストの入力の信号・仕様が固定する値は変えない
- `AnalysisFrames::new` の結果に `?` を使わない (`None` はキャンセルの意味になるため)。 `expect` に破った不変条件を書く
- 和・平均・中央値・正規化に使う統計は逐次に求める (`par_iter().sum()` は使わない)。 並列はフレームごとの写像 (STFT の振幅、フレームの特徴量) だけ
- `analyze_vocal` は panic しない入力の範囲を `# Panics` に書く (サンプルレートは `F0Estimator` と同じ 8000 Hz 以上 384000 Hz 以下)。 有限でないサンプルは 0 として扱う (f027 と同じ)
- テストの期待値は literal。 境界は両側を確かめる。 閾値の境界のテストは、決まった F0 を返すテスト用の推定器 (`ScriptedEstimator`) で行い、pYIN の誤差を入れない。 pYIN を通すテストは N1〜N5 と、Task 1 の決定性のテストだけ
- 公開の名前は glossary の行と合わせる (`analyze_vocal`・`VocalAnalysisOutput`・`AnalyzedNote` は f026 で行がある。 新しい公開の名前は行を足す)
- doc コメントとテストの説明は日本語

## Review Focus

- `ScriptedEstimator` のテストで閾値をまたぐ値が、低域通過の漏れや中央値の取り方で反対側に転ぶ → Task 3 の N8・N9 の境界のテストが両側を確かめる
- 同じ音高の 2 つの音符 (N2) が、立ち上げ直しなしでも分かれる、または立ち上げ直しでも分かれない → Task 2 の `n2_*` の 2 件
- ビブラートの付いた音符が、発音の強さの誤検出や音高の状態の切り替えで分かれる → Task 2 の `vibrato_note_is_not_split` と Task 3 の N4
- スレッドの数で結果が変わる (和の順序) → Task 1 の `n11_results_are_bit_identical_across_thread_counts` (Task 2・3 の後も通る)
- f029 の読む側が拒む値 (順序、重なり、`src_end` > PCM の長さ、`Voiced` でないフレーム) を作る → すべての解析のテストが共通の `assert_output_invariants` を通す

## 実装計画で決めること への回答

### 公開 API (`crates/vox-analysis/src/vocal.rs`。 `lib.rs` で再公開)

- `pub const METHOD_VERSION: u32 = 1;`
- `pub fn analyze_vocal(pcm: &[f32], sample_rate: u32, estimator: &dyn F0Estimator, progress: &dyn AnalysisProgress) -> Option<VocalAnalysisOutput>`
- `pub struct VocalAnalysisOutput { pub frames: AnalysisFrames, pub notes: Vec<AnalyzedNote> }` (`Debug, Clone, PartialEq`)
- `pub struct AnalyzedNote { pub src: SourceRange, pub center: Cents, pub confidence: f64, pub tags: BTreeSet<ExpressionTag> }` (`Debug, Clone, PartialEq`)
- `pub fn modulation(frames: &AnalysisFrames, note: &AnalyzedNote, frame: usize) -> Option<Cents>`: そのフレームの F0 − 中心音高 − ドリフト。 F0 かドリフトがなければ `None` (f031 の表示と N7 が使う)
- `AnalysisFrames` の hop は `F0Track::hop()` (`FrameCount(u64)`) を `u32` にしたもの (`u32` に入らなければ panic。 hop は sr/200 なので入る)

### 内部の構成 (公開しない)

- `loudness.rs`: フレーム i の音量 = 区間 [i×hop − 2×hop, i×hop + 2×hop) (外は 0) の RMS の dBFS (20 log10 RMS。 振幅 1.0 の直流が 0 dBFS)。 下限 `LOUDNESS_FLOOR_DB = -120.0` (RMS が 0 のときも下限)。 区別は、有声 (F0 を持つ) → `Voiced`、音量 < -50.0 → `Silence`、ほか → `Unvoiced`
- `onset.rs`: 発音の強さ s[n] (0.0 以上 1.0 以下)
  - SuperFlux: `Stft::new(frame_len, hop)` (frame_len は `ceil(sr × 0.040)` 以上の最小の 2 の冪。 44100 Hz と 48000 Hz で 2048)。 振幅を frame_len / 2 で割り、L = ln(1 + 100 × 振幅)。 flux[n] = Σ_k max(0, L[n][k] − max(L[n−2][k−1..=k+1]))
  - 相対フラックス f[n] = min(1, max(0, flux[n] − 1.5 × m[n]) / (m[n] + 1e-9))。 m[n] は flux の ±20 フレームの平均 (逐次)
  - 音量の立ち上がり e[n] = min(1, max(0, 音量[n] − 音量[n−2]) / 12.0)
  - 有声化 v[n] = min(1, max(0, 有声確率[n] − 有声確率[n−2]) / 0.5)
  - s[n] = 0.4 f[n] + 0.4 e[n] + 0.2 v[n]。 発音位置の候補は、±6 フレームで最大かつ s[n] ≥ 0.2 のフレーム (同じ値なら番号の小さい方)。 候補でないフレームの強さは 0 として HMM に渡す
- `segment.rs`: HMM とビタビ、境界の規則
  - 状態: 音符の外 `O`、音高 p (3300 + 100 p セント、p = 0..=60) ごとに「音符の始まり」`B_p` と「音符の続き」`N_p`。 計 123 状態
  - 費用 (負の対数。 小さいほど良い)。 観測: 有声でないフレームは `O` が 0、`B`・`N` は不可 (無限大)。 有声のフレーム (F0 = c) は `O` が `VOICED_OUTSIDE_COST`、`B_p`・`N_p` が min((c − c_p)², `OBS_CAP_CENTS`²) / (2 `OBS_SIGMA_CENTS`²)
  - 遷移: `O→O` 0、`O→B_q` 0、`B_p→N_p` 0、`N_p→O` 0、`N_p→N_p` = `ONSET_STAY_GAIN` × s[n]、`N_p→B_p` = `SAME_PITCH_NEW_NOTE_COST`、`N_p→B_q` (q ≠ p) = `PITCH_CHANGE_COST`
  - `N_p→B_q` (q ≠ p) の最良の前の状態は、全音高の `N` の最小と 2 番目の最小から求める (状態の数に比例する計算)。 後ろ向きの手がかりは `u8` (状態の番号 < 123)。 同じ費用なら番号の小さい状態を選ぶ
  - 音符 = `B_p` から次の `B`/`O` の前までのフレームの列
  - 境界の規則 (ビタビの後、この順):
    1. しゃくりの結合: 音符 A の直後に隙間なく音符 B が続き、A の長さ ≤ 250 ms、A の最初のフレームの F0 ≤ B の F0 の中央値 − 50、A のすべての F0 < B の F0 の中央値 + 20、境界の前後 2 フレームの音量の上昇 < `MERGE_MAX_RISE_DB` なら、A を B に含める
    2. フォールの結合: 音符 A の直後に隙間なく音符 B が続き、B の後が有声でない (または音源の終わり)、B の長さ ≤ 300 ms、B の最後の F0 ≤ A の F0 の中央値 − 100、B のすべての F0 < A の F0 の中央値 + 20、境界の音量の上昇 < `MERGE_MAX_RISE_DB` なら、B を A に含める
    3. 短い音符: 長さが `MIN_NOTE_FRAMES` 未満の音符は、隙間なく前に音符があれば前に、なければ隙間なく後ろの音符に含める。 どちらもなければ捨てる
  - 範囲: `src.start` = 最初のフレーム × hop、`src.end` = min((最後のフレーム + 1) × hop, PCM のフレーム数)
- `expression.rs`: 中心音高・ドリフト・タグ・信頼度
  - 中心音高: c0 = 音符のすべての F0 の中央値。 安定した部分 = 先頭から (最初の 250 ms の中で) F0 < c0 − 20 のフレームを除き、末尾から (最後の 300 ms の中で) F0 < c0 − 50 のフレームを除いた残り。 中心音高 = 安定した部分の F0 の中央値。 安定した部分が空なら c0。 中央値は偶数個なら中央の 2 つの平均
  - ドリフト: d[k] = F0[k] − 中心音高 を、4 次 Butterworth の低域通過 (遮断 3 Hz。 解析のフレームのレート sr/hop で双一次変換) で前向きと後ろ向きにかけた値 (位相ずれなし)。 端は奇の折り返し (2 x0 − x[i]) で min(12, 長さ − 1) フレームを足してからかけ、足した分を捨てる。 音符の外のフレームは `None`。 漏れ (前後でかけた後の振幅の比 1/(1 + (f/3)^8)): 1 Hz で 0.99985、4 Hz で 0.0910、5.5 Hz で 0.00780、8 Hz で 0.00039
  - 信頼度: 音符のフレームの、保存する `f32` の有声確率を `f64` にした値の平均 (逐次の和)。 0.0〜1.0 に収める
  - タグ (解釈は `docs/thoughts/2026-12-12-f028-expression-tag-interpretation.md` に記録する):
    - ビブラート: m[k] = F0 − 中心音高 − ドリフト。 m の極値 (音符の最初と最後のフレームを除き、m[k] > m[k−1] かつ m[k] ≥ m[k+1] なら山、小さい側も同様) を求め、山が続けば大きい方 (同じなら先) を残して山と谷を交互にし、放物線の当てはめでフレーム未満の時刻を求める。 隣り合う極値の組を「半周期」とし、振れ幅 |m の差| ≥ 30 セントかつ長さが 1/16 s − hop/2 以上 1/8 s + hop/2 以下 (hop は秒) なら有効。 有効な半周期が 5 つ以上続けば付ける (中心線から始まり中心線で終わる 3 周期の揺れは、極値 6 つ・半周期 5 つになるため)
    - しゃくり: 音符の最初のフレームの F0 ≤ 中心音高 − 50、かつ F0 ≥ 中心音高 − 20 になる最初のフレームの時刻 − 最初のフレームの時刻 ≤ 250 ms
    - フォール: 音符の最後のフレームの F0 ≤ 中心音高 − 100、かつ F0 ≥ 中心音高 − 20 である最後のフレームの時刻 ≥ 最後のフレームの時刻 − 300 ms
- 進捗の重み: F0 推定 0.0〜0.80 (推定器の報告を縮めて渡す包み)、音量と発音の強さ 0.80〜0.90、HMM 0.90〜0.95、分解 0.95〜1.0。 最初に 0.0、最後に 1.0 を報告する。 キャンセルは各段の前と、段の中の区切りごと (STFT は 1024 フレームごと、ビタビは 4096 フレームごと) に確かめる

### 調整してよい値 (初期値)

| 名前 | 初期値 | 意味 |
| --- | --- | --- |
| `OBS_SIGMA_CENTS` | 50.0 | 音高の状態の観測の幅 |
| `OBS_CAP_CENTS` | 200.0 | 観測の費用の上限を決める距離 |
| `VOICED_OUTSIDE_COST` | 3.0 | 有声のフレームが音符の外になる費用 |
| `PITCH_CHANGE_COST` | 8.0 | 違う音高の音符に続ける費用 |
| `SAME_PITCH_NEW_NOTE_COST` | 6.0 | 同じ音高で音符を区切る費用 |
| `ONSET_STAY_GAIN` | 20.0 | 発音位置の候補で音符を続ける費用の係数 |
| 発音の強さの重み・候補の閾値・±6 フレーム・±20 フレーム・1.5 倍 | 上のとおり | |
| `MERGE_MAX_RISE_DB` | 6.0 | 結合してよい境界の音量の上昇 |
| `MIN_NOTE_FRAMES` | ceil(0.030 × sr / hop) | 最短の音符の長さ (30 ms) |
| 音量の窓 | 4 × hop | |

N2 の確認 (初期値で): 立ち上げ直しのある場合、候補のフレームで s ≈ 0.4 e + 0.4 f ≥ 0.33 なら、続ける費用 20 × 0.33 = 6.6 > 区切る費用 6 で区切る。 立ち上げ直しのない一定の音では候補がなく (s = 0)、続ける費用 0 < 6 で区切らない。

### テストで使う値

- 共通の補助 (`crates/vox-analysis/tests/common/mod.rs`):
  - `ScriptedEstimator { hop: u64, frames: Vec<F0Frame> }` (`F0Estimator` を実装し、進捗 0.0 と 1.0 を報告し、キャンセルなら `None`)
  - `RecordingProgress` (報告を記録し、n 回目の報告の後に `is_cancelled` を真にできる)
  - `assert_output_invariants(output, pcm_len)`: 音符が順で重ならない、start < end、end ≤ pcm_len、音符のフレームがすべて `Voiced`、中心音高と信頼度が範囲の中、`vox_model::group_phrases` に `vox_model::Note` に直した列を渡して panic しない
  - `matches_truth(output, truth: &[(f64, f64, f64)], sr)`: 音符の数が同じで、各音符の始まりと終わりの誤差 ≤ 0.030 s、中心音高の誤差 ≤ 10.0 セント (違反を説明する文字列を返す)
- vox-testkit に足す (`signal.rs`。 クレートのルートから再公開):
  - `pub fn voice(sample_rate: u32, frames: usize, harmonics: usize, pitch_cents: impl Fn(usize) -> f64, amplitude: impl Fn(usize) -> f64) -> Vec<f32>`: サンプルごとの音高 (セント) と振幅で、位相を足し合わせる倍音の音 (k 倍音の振幅は amplitude/k、ナイキスト以上は入れない)
  - `pub struct SynthNote { pub start: f64, pub end: f64, pub cents: f64 }` (秒) と `pub fn note_sequence(sample_rate: u32, total_seconds: f64, notes: &[SynthNote]) -> Vec<f32>`: 8 倍音、振幅 0.3、各音符の始まりと終わりに 5 ms の上げ下げ (余弦)。 隣の音符と接する (end == 次の start) ときは上げ下げを入れずに音高だけを変える (位相は連続)
- 精度の列 (48000 Hz、`Pyin::new()`):
  - (a) {0.10–0.50 s 6900}、{0.60–1.00 s 7200}、{1.10–1.60 s 6700}、全体 1.80 s
  - (b) {0.10–0.50 s 6900}、{0.50–0.90 s 7100}、{0.90–1.30 s 6600}、全体 1.50 s
  - (c) 6900 の音を 0.10–0.90 s に置き、振幅を 0.48–0.50 s で 0.3 から 0.03 へ直線で下げ、0.50–0.505 s で 0.3 へ戻す。 正解は {0.10–0.50}、{0.50–0.90}。 下げない同じ音では正解は {0.10–0.90}
  - (d) {0.10–0.50 s 6900}、0.55–0.70 s に `noise(7, 0.05, …)`、{0.75–1.15 s 7100}、全体 1.30 s
  - (e) 0.10–0.90 s に中心 6900・5.5 Hz・振れ幅 100 セント (山と谷の差) のビブラートの音、1.00–1.60 s に 6900 から 7100 へ 120 ms で直線に上がって 7100 を保つ音。 正解は {0.10–0.90 6900}、{1.00–1.60 7100}
- N5 (48000 Hz): 有声 0.0–0.5 s (6900 の `voice`)、雑音 0.5–1.0 s (`noise(3, 0.05, …)`)、無音 1.0–1.5 s (振幅 1e-5 の雑音)。 区間の端から 20 ms を除くフレームで区別を確かめる。 境界: 一様な雑音の RMS は振幅/√3 なので、-49 dBFS は振幅 0.0061455、-51 dBFS は振幅 0.0048816。 前者は `Unvoiced`、後者は `Silence`

---

### Task 1: 合成の部品、テストの補助、フレームの値と `analyze_vocal` の骨組み

**Files:**
- Modify: `crates/vox-testkit/src/signal.rs`、`crates/vox-testkit/src/lib.rs`
- Create: `crates/vox-analysis/src/vocal.rs`、`crates/vox-analysis/src/loudness.rs`、`crates/vox-analysis/tests/common/mod.rs`、`crates/vox-analysis/tests/vocal_frames.rs`
- Modify: `crates/vox-analysis/src/lib.rs`、`crates/vox-analysis/Cargo.toml` (`description` を「F0 推定と音符分割」に)

**Interfaces:**
- Produces: 公開 API の全体 (この Task では `notes` は常に空、ドリフトはすべて `None`)、`voice`・`SynthNote`・`note_sequence`、テストの共通の補助

- [ ] **Step 1: 失敗するテストを書く**
  - vox-testkit: `voice_with_constant_pitch_matches_harmonic` (一定の音高と振幅で `harmonic` と各サンプルの差が 1e-6 以下)、`note_sequence_is_silent_outside_notes_and_ramps_in_5_ms` (0.0–0.10 s が 0、0.10 s から 240 サンプルで振幅が上がる)、`touching_notes_have_no_ramp_between_them`
  - N5 `n5_frames_are_voiced_unvoiced_and_silence` と `n5_noise_just_above_and_below_minus_50_dbfs`、`n5_digital_silence_is_finite_and_silence` (全サンプル 0 と、頭と末尾 0.3 s が 0 の信号。 音量はすべて -120.0、区別は `Silence`)
  - N11 (2) `n11_cancel_before_start_returns_none`・`n11_cancel_during_f0_returns_none`・`n11_cancel_after_f0_returns_none` (0.8 以上の報告の後に取り消し)。 (3) `n11_progress_starts_at_0_ends_at_1_and_never_decreases`。 (4) `n11_results_are_bit_identical_across_thread_counts` (1 スレッドと 4 スレッドの `ThreadPool::install`、(a) の列と白色雑音で `==`)
  - N15 の一部: 全サンプル 0 と `noise(5, 0.3, 48000)` で音符が 0 個、`assert_output_invariants` が通る
- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-analysis -p vox-testkit` / Expected: コンパイルエラー
- [ ] **Step 3: 実装する** — 「回答」の公開 API・`loudness.rs`・進捗の包み。 音符はまだ作らない
- [ ] **Step 4: 通ることを確かめる** — Run: `cargo test -p vox-analysis -p vox-testkit` / Expected: PASS。 vox-analysis のテストの時間 (debug) を報告に書く
- [ ] **Step 5: コミットする** — `feat: analyze_vocal の骨組みとフレームの音量・区別を作る`

### Task 2: 発音の強さ、音符の HMM、境界の規則

**Files:**
- Create: `crates/vox-analysis/src/onset.rs`、`crates/vox-analysis/src/segment.rs`、`crates/vox-analysis/tests/vocal_segmentation.rs`
- Modify: `crates/vox-analysis/src/vocal.rs`
- Create (調整したとき): `docs/thoughts/2026-12-12-f028-segmentation-tuning.md`

**Interfaces:**
- Consumes: Task 1 の骨組み・補助
- Produces: `notes` の範囲。 中心音高はこの Task では音符の F0 の中央値 (Task 3 で安定した部分にする)、信頼度は 0.0、タグは空

- [ ] **Step 1: 失敗するテストを書く**
  - 単体 (`onset.rs`・`segment.rs` の `#[cfg(test)]`): 一定の音で候補がない、音量を 0.1 倍から戻すと候補が 1 つ、候補の同点で番号の小さい方、ビタビで有声でないフレームが `O`、`N_p→B_q` の最小と 2 番目の最小が総当たりと同じ結果 (ランダムな費用で 100 回)
  - N1 `n1_silence_separated_notes_meet_targets` ((a))、`n1_legato_notes_meet_targets` ((b))
  - N2 `n2_same_pitch_with_reattack_splits_in_two`、`n2_same_pitch_without_reattack_is_one_note`
  - N3 `n3_breath_noise_is_unvoiced_and_in_no_note` ((d)。 雑音の区間の端から 20 ms を除くフレームが `Unvoiced`、どの音符も 0.55–0.70 s と重ならない)
  - `vibrato_note_is_not_split` ((e) の前半だけで音符 1 つ)
  - N6 `n6_no_note_contains_a_non_voiced_frame` ((a)〜(e) で確かめる)
  - N14 `n14_note_ends_never_exceed_the_pcm` (`ScriptedEstimator`、hop 240、6900 の有声): PCM の長さ 48000 (hop の倍数。 フレーム 200 個がすべて有声) → 最後の音符の `src.end` == 48000。 PCM の長さ 48100 (倍数でない。 フレーム 201 個がすべて有声。 (200 + 1) × 240 = 48240 > 48100) → `src.end` == 48100。 フレーム 0–99 だけ有声 → `src.end` == 24000。 加えて `Pyin` で末尾まで有声の 1.0 s の `voice` (PCM 48000 と 48100) の最後の音符の `src.end` ≤ PCM の長さ
  - N11 (1) `n11_scripted_f0_becomes_the_notes`: `ScriptedEstimator` (hop 240、48000 Hz) で、フレーム 10–59 を 6900、60–109 を 7200、ほかを無声 → 音符 {2400..14400}、{14400..26400}
- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-analysis` / Expected: FAIL
- [ ] **Step 3: 実装する** — 「回答」の `onset.rs`・`segment.rs`。 調整してよい値だけを変えて N1〜N4・N14 を満たす。 変えたら記録する
- [ ] **Step 4: 通ることを確かめる** — Run: `cargo test -p vox-analysis` / Expected: PASS (Task 1 のテストを含む)
- [ ] **Step 5: コミットする** — `feat: 発音の強さと HMM で音符に分ける`

### Task 3: 表現の分解、タグ、信頼度

**Files:**
- Create: `crates/vox-analysis/src/expression.rs`、`crates/vox-analysis/tests/vocal_expression.rs`、`docs/thoughts/2026-12-12-f028-expression-tag-interpretation.md`
- Modify: `crates/vox-analysis/src/vocal.rs`

**Interfaces:**
- Consumes: Task 2 の音符の範囲
- Produces: 中心音高 (安定した部分)、ドリフト、`modulation`、タグ、信頼度

- [ ] **Step 1: 失敗するテストを書く** (N4 以外は `ScriptedEstimator`、48000 Hz、hop 240、有声確率 0.9。 音符は前後を無声にした 1 つ)
  - N4 `n4_vibrato_and_scoop_notes_meet_targets` ((e) を `Pyin` で。 音符 2 つ、範囲と中心音高が目標の中、1 つ目に `Vibrato`、2 つ目に `Scoop`)
  - N7 `n7_vibrato_goes_to_modulation_and_slow_sway_to_drift`: 1.2 s、中心 6900 に 5.5 Hz・振れ幅 100 の正弦 → 端から 0.2 s を除くフレームで |ドリフト| ≤ 5.0。 1 Hz・振れ幅 100 → 端から 0.2 s を除くフレームで |ドリフト − (F0 − 中心音高)| ≤ 5.0。 両方の全フレームで 中心音高 + ドリフト + `modulation` == F0 (差 ≤ 1e-9)
  - N8 `n8_vibrato_tag_boundaries`: 1.0 s の音符、5.5 Hz の振れ幅 32 → 付く、28 → 付かない。 振れ幅 100 の 4.0 Hz・8.0 Hz → 付く、3.5 Hz・9.0 Hz → 付かない。 一定の音高 → 付かない。 一定の音高の中に 5.5 Hz・振れ幅 100 の揺れを中心線から 3 周期だけ入れる → 付く、2 周期 → 付かない
  - N9 `n9_scoop_and_fall_tag_boundaries`: 1.0 s の音符で中心 7000 (hop 240 で 1 フレーム 5 ms)。 しゃくり: 最初のフレームが 6950 で 100 ms で 7000 へ直線 → 付く、6951 → 付かない。 6900 から直線で上がりフレーム 50 (250 ms) で 6980 に達し、その後 7000 → 付く。 フレーム 51 (255 ms) で 6980 に達する → 付かない。 6900 から 6979 までしか上がらずフレーム 52 (260 ms) で 7000 に跳ぶ → 付かない。 フォール: 最後の 200 ms で 7000 から 6900 へ下がって終わる → 付く、6901 → 付かない。 7000 を最後に取るのがちょうど 300 ms 前 → 付く、305 ms 前 → 付かない
  - N10 `n10_confidence_is_the_mean_voiced_probability`: 有声確率をフレームごとに 0.5、0.7、0.9 と繰り返す → 信頼度が保存した `f32` の平均と `==`、0.0〜1.0
  - N15 `n15_values_stay_in_range`: 頭と末尾 0.3 s がデジタル無音の (a)、`MIN_NOTE_FRAMES` ちょうどの有声の短い音符、しゃくりとフォールだけの 0.1 s の音符 (安定した部分が空) で `assert_output_invariants` が通り、音符が 1 つ以上、中心音高・ドリフト・信頼度が有限で範囲の中
- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-analysis` / Expected: FAIL
- [ ] **Step 3: 実装する** — 「回答」の `expression.rs`。 解釈 (3 周期 = 有効な半周期 5 つ、「始まる」= 最初のフレーム、「終わって」= 最後のフレーム、時刻はフレーム未満の放物線の当てはめ) を thoughts に記録する
- [ ] **Step 4: 通ることを確かめる** — Run: `cargo test -p vox-analysis` / Expected: PASS
- [ ] **Step 5: コミットする** — `feat: 音符を中心音高・ドリフトに分解しタグと信頼度を付ける`

### Task 4: ベンチマーク、ADR、文書

**Files:**
- Create: `crates/vox-analysis/benches/analyze.rs`、`docs/thoughts/2026-12-12-analysis-benchmark.md`
- Modify: `crates/vox-analysis/Cargo.toml` (`[dev-dependencies]` に criterion を vox-core と同じ指定で、`[[bench]] name = "analyze" harness = false`)、`docs/adr/0025-criterion-and-testkit.md` (vox-analysis でも使う追記)、`docs/tech-spec.md` (`## 解析アルゴリズム` の発音検出の行を「音符分割の内部だけで使い、結果は返さない」に。 ほかに食い違いがあれば合わせる)、`docs/glossary.md`

- [ ] **Step 1: ベンチマークを書く** — 10 分・48000 Hz の合成 (`note_sequence` と `voice` で、0.3〜0.8 s の音符、ビブラート、グライド、0.15 s のブレスの雑音を繰り返す) を作り、`analyze_vocal` (既定のスレッドの数) と `Pyin::estimate` (1 スレッドと既定) を測る。 `sample_size(10)`
- [ ] **Step 2: 実行して記録する** — Run: `cargo bench -p vox-analysis` / 記録: 測った日、CPU、スレッドの数、各時間、ビタビ (f027 と本 feature) のメモリの見積もり (f027 の約 72 MB と、音符の HMM の 123 × フレーム数 バイト)、`map_init` で解析器を作る回数 (1 スレッドと既定の時間の差から分かる範囲で。 計らなかったなら理由)
- [ ] **Step 3: 文書を合わせる** — tech-spec・glossary・ADR 0025。 Run: `pwsh scripts/check-adr.ps1` / Expected: True
- [ ] **Step 4: 全体の検査** — Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` / Expected: すべて成功。 既存のテスト (f027 を含む) の期待値は変えていない (N13)
- [ ] **Step 5: コミットする** — `docs: 解析のベンチマークを記録し tech-spec と ADR を合わせる`
