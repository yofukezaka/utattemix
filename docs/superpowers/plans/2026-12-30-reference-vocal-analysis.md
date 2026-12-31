# お手本用の解析の計算 (f227) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 分離した歌声を、細切れにせず、広がったコーラスに引かれにくい形で音符に分ける `analyze_reference_vocal` と、手元の曲で測る道具を作る。

**Architecture:** `analyze_vocal` を「フレームの値と音符の範囲を求める部分」と「範囲から結果を組み立てる部分」に分け、お手本はその間に音符のまとめをはさむ。 前処理 (中央を残す「弱」) は STFT を固定の区切りごとに独立して計算し、メモリを抑えて並列にする。 測定の道具は、数値を引数で変えられる内訳つきの入口を呼ぶ。

**Tech Stack:** Rust、vox-analysis、vox-dsp の `ComplexStft`、rayon (どれも既存。 依存は足さない)

**Spec:** [f227](../specs/2026-12-29-f227-reference-analysis-method.md)、[design doc](../specs/2026-12-29-reference-vocal-analysis-design.md)、Issue #491

> **2026-12-31 の変更:** 音符のまとめをやめた (理由は [測定の記録](../../thoughts/2026-12-31-f227-measurement-interim.md))。 下の本文のうち、まとめ、隙間をまたぐ音符、境目の内訳、消えた境目、聴き比べに関わる所 (Global Constraints のまとめの初期値、答えの表の「当てる順」「候補を見る幅」「隙間のドリフト」「共通にする部分」「内訳の数え方」、Task 1 の分解、Task 3、Task 8 の消えた境目) は、経緯として残すだけで、**Task 10 が優先する。**

## Global Constraints

- `analyze_vocal` の結果はビット単位で変えない。 `METHOD_VERSION` は 1 のまま
- 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 並列にするのは固定の区切りごとの写像だけで、和は逐次に求める
- φ = 2Re(L·R*) ÷ (|L|² + |R|²)。 分子と分母をそれぞれ周波数と時刻の 3×3 で平均し、分母に 1e-12 を足し、0〜1 に収める。 出力は φ² × (L+R)/2 の逆変換
- STFT 4096、hop 1024、Hann (44.1 kHz と 48 kHz)。 モノラル、または曲全体の RMS が `(L+R)/2` より 10 dB を超えて小さくなる音源にはかけない。 ちょうど 10 dB ならかける
- まとめの初期値: 高さの差 50 セント以下、はさまれた音符 60 ms 以下、隙間 40 ms 以下、発音位置の候補 0.5 以上のある境目はつながない (どれも「ちょうど」を含む)
- 有限でないサンプルは 0 とみなす。 入力は変えない。 出力のフレーム数は入力と同じ
- 有声でないフレームには F0 もドリフトも持たせない。 フレームの区別は変えない
- 測定の道具は標準出力だけに出し、ファイル名、パス、引数の文字列を出さず、ファイルを作らない
- コメントと文は日本語、識別子は英語。 依存ライブラリは足さない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 音源、曲名、個人のパスをコミットしない

## 実装計画で決めることへの答え

| 項目 | 答え |
| --- | --- |
| ほかのレートの窓と hop | 窓 = 4096 × 2^round(log2(レート ÷ 44100))、hop = 窓 ÷ 4。 8 kHz は 1024、22.05 kHz は 2048、96 kHz は 8192、384 kHz は 32768 |
| 3×3 の端 | ある升だけの平均とする |
| RMS が 0 のとき | `(L+R)/2` の RMS が 0 なら、差は「なし」(道具では `—`) で、かけない。 かけた後だけが 0 なら差は無限大で、かけない |
| メモリと並列 | 出力を 128 hop の区切りに分け、区切りごとに、覆う枠と前後 1 枠だけを計算する。 区切りどうしは独立なので並列にする。 32 区切りごとにキャンセルを確かめる |
| 進み具合の重み | 前処理 0.00〜0.10、解析 0.10〜0.98、まとめと組み立て 0.98〜1.00 |
| 当てる順 | 前から順に、位置ごとに「接する違う高さ (3 つ)」「接する同じ高さ」「短い隙間」の順で見る。 まとめたら 2 つ前に戻って見直す。 長い音符どうしの元の高さで決めるため、3 つを先に見る |
| 候補を見る幅 | 前の音符の最後のフレームの次から後ろの音符の最初のフレームまでと、その前後 4 フレーム (20 ms)。 候補の山は、有声の始まりから数フレームずれるため |
| 隙間のドリフト | 隙間の F0 を直線で埋めて、今の `decompose` と同じ計算をし、有声でないフレームのドリフトを捨てる。 詰めてつなぐと、ビブラートの周期がくずれるため。 中心音高の中央値と信頼度には、有声のフレームだけを使う |
| 共通にする部分 | `analyze_frames` (範囲まで) と `FrameAnalysis::to_output` (組み立て)。 お手本の版は `REFERENCE_METHOD_VERSION = 1_000_001` で、1,000,001 から数える。 `METHOD_VERSION` を上げる変更がお手本の結果も変えるなら、両方を上げる |
| F 値の合わせ方 | 条件を満たす組の、最大の 1 対 1 の対応 (増加道)。 F = 2 × 組の数 ÷ (両方の音符の数の和) |
| 内訳の数え方 | 分離した声の各音符を、重なりが最も長い正解の音符に割り当てる。 続く 2 つが同じ正解に割り当てられた境目を「余分な境目」とする。 「ほぼ同じ」は 50 セント以下、「短い」は 100 ms 以下 (規則より広くとり、上限で漏れたものも種類が分かるようにする)。 どれにも入らないものは「その他」 |
| 測定のコマンド | `measure_reference_vocal <きれいな声> <分離した声> [オプション]`。 混ぜるのは `listen_timing_correction <カラオケ> <声> 0 16 <出力 1> <出力 2>` の出力 2 を使う |
| T1 の「変更の前と同じ」 | 変更の前後のビルドで、同じ入力の結果のハッシュを手元で比べて記録する。 FFT と数学関数は CPU と OS で最後のビットが変わりうるので、ハッシュの literal はテストに入れない。 自動テストは、まとめない設定のモノラルの結果が `analyze_vocal` と版のほかは同じことを確かめる |

## Review Focus

- 左右のどちらかにだけ声がある音源 (φ が 0): かけずに `(L+R)/2` を解析し、音符が出る → Task 2
- 0 サンプルの入力と、チャンネル数で割り切れない端数: 落ちずに、音符 0 個。 端数は捨てる (`to_mono` と同じ) → Task 2、4
- f32 の上限に近い大きな値: 落ちずに終わり、有限の値だけを返す → Task 2
- 3 チャンネル以上: 平均して「かけない」とする → Task 2
- まとめた後の音符が曲の最後のフレームに届くとき: `end` は PCM の長さを超えない → Task 4

---

### Task 1: 解析の本体の分割と、隙間をまたぐ分解

**Files:**
- Modify: `crates/vox-analysis/src/vocal.rs`、`crates/vox-analysis/src/expression.rs`

**Interfaces:**
- Produces:
  - `expression::decompose(f0: &[Option<Cents>], voiced_probability: &[f32], hop: usize, sample_rate: u32) -> Decomposition` (`drift` は `f0` と同じ長さ。 有声でない所の値は意味を持たず、呼ぶ側が捨てる)
  - `expression::note_center(f0: &[Option<Cents>], hop: usize, sample_rate: u32) -> f64`
  - `vocal::FrameAnalysis { pub hop: u32, pub f0: Vec<Option<Cents>>, pub voiced_probability: Vec<f32>, pub loudness_db: Vec<f32>, pub onset: Vec<f64>, pub class: Vec<FrameClass>, pub ranges: Vec<FrameRange> }` (`pub(crate)`)
  - `vocal::analyze_frames(pcm: &[f32], sample_rate: u32, estimator: &dyn F0Estimator, overall: &OverallProgress, tuning: Tuning) -> Option<FrameAnalysis>` (`pub(crate)`。 進み具合は 0.0 から `SEGMENT_END` まで。 `Tuning` も `pub(crate)`)
  - `FrameAnalysis::to_output(&self, ranges: &[FrameRange], method_version: u32, sample_rate: u32, pcm_len: usize) -> VocalAnalysisOutput`

- [ ] **Step 1: 変更前の出力を控える。** 一時のテスト (コミットしない) で、`sequence_a`〜 と `noise(9, 0.3, 24000)`、`formant_voice` の入力を `Pyin` で解析し、`f0`・`drift`・`voiced_probability`・`loudness_db`・`center`・`confidence` の `to_bits()`、`src`、`tags`、`class`、`method_version` を順にテキストにして `$CLAUDE_JOB_DIR/tmp/before.txt` に書く。 同じテストを Step 4 の後に走らせて `after.txt` を作り、`cmp` で同じことを報告に貼る
- [ ] **Step 2: 失敗するテストを書く** (`expression.rs` の `tests`)。 既存の `decompose` のテストは、`&[f64]` を `Some(Cents(_))` の列にする補助を通す
  - `a_gap_is_not_counted_in_center_and_confidence`: F0 = 6900 が 20 個、`None` 4 個、6900 が 20 個。 有声確率は有声 0.8、隙間 0.1。 `center == 6900.0`、`(confidence - 0.8).abs() < 1e-6`、有声の所のドリフトの絶対値 < 1e-9
  - `a_gap_keeps_the_period_of_a_vibrato`: 200 フレーム/s、5.5 Hz、半振幅 40 セントの 200 フレームのうち 100〜107 を `None`。 タグに `Vibrato` があり、中心音高が 6900 から 5 セント以内
  - `voiced_frames_in_a_gap_count`: 6900 が 5 個、`None`、6940 が 3 個、`None`、6900 が 2 個で `note_center` が 6900.0。 6900 が 2 個、`None` 1 個、6940 が 3 個で 6940.0 (先頭のしゃくりとして外れる)
- [ ] **Step 3: RED を確かめる。** スタブは `None` を捨てずに 0.0 とする実装でよい。 `cargo test -p vox-analysis gap`
- [ ] **Step 4: 実装する。** `None` は前後の有声の値を直線で結んで埋める (端は近い方の値)。 安定した範囲、ドリフト、タグは埋めた列で求める。 中心音高は、安定した範囲の有声のフレームの中央値 (1 つもなければ全体の有声のフレーム)、信頼度は有声のフレームの平均。 全部が有声なら、今と同じ演算の順にする。 `build_notes` は、有声のフレームだけにドリフトを書く
- [ ] **Step 5: 確かめる。** `cargo test -p vox-analysis`、`cargo clippy -p vox-analysis --all-targets -- -D warnings`、Step 1 の比較
- [ ] **Step 6: コミット** `refactor: ボーカルの解析を、範囲までと組み立てに分ける (#491)`

### Task 2: 中央を残す「弱」

**Files:**
- Create: `crates/vox-analysis/src/center_focus.rs` (テストも同じファイル)
- Modify: `crates/vox-analysis/src/lib.rs` (`mod` だけ)

**Interfaces:**
- Produces:
  - `pub struct CenterFocus { pub applied: bool, pub drop_db: Option<f64> }` (`Debug, Clone, Copy, PartialEq`。 `drop_db` は、モノラル、3 チャンネル以上、`(L+R)/2` の RMS が 0 のとき `None`)
  - `pub(crate) fn focus_center(samples: &[f32], channels: u16, sample_rate: u32, max_drop_db: f64, stop: &mut dyn FnMut(f64) -> bool) -> Option<(Vec<f32>, CenterFocus)>` (`stop` は 32 区切りごとの前に済んだ割合で呼ぶ。 `channels` が 0 なら panic)
  - `pub(crate) const MAX_DROP_DB: f64 = 10.0`

- [ ] **Step 1: 失敗するテストを書く**
  - `window_follows_the_rate`: 8000→1024、22050→2048、44100→4096、48000→4096、96000→8192、384000→32768
  - `drop_is_compared_with_the_limit`: エネルギー (10.0, 1.0) は差 10.0 で「かける」、(10.0001, 1.0) は「かけない」、(1.0, 0.0) は無限大で「かけない」、(0.0, 0.0) は差 `None` で「かけない」
  - `identical_channels_come_back_unchanged`: 48000 Hz で長さ 1、100、4095、4096、4097、140000 と、8000 Hz と 384000 Hz の長さ 40000。 左右が同じ `voice` の音で、`applied`、長さが同じ、最大の差 < 1e-4
  - `block_borders_match_a_single_pass`: 1 区切り (128 × 1024) をまたぐ長さ 300000 の、左右が違う音で、テストの中に素朴に書いた全体一括の計算 (`ComplexStft` を 1 回だけ使う) との差 < 1e-5
  - `wide_chorus_is_reduced_and_the_center_is_kept`: 48000 Hz、2 秒。 中央 440 Hz 振幅 0.3、左だけ 554.37 Hz 振幅 0.3、右だけ 659.26 Hz 振幅 0.3 (正弦波)。 中ほど 1 秒の、周波数ごとの振幅 (直交する正弦波との積) を `(L+R)/2` と比べ、440 Hz は ±1 dB、ほかの 2 つは 6 dB 以上小さい。 入力の列は前後で同じ
  - `one_sided_voice_is_not_focused`: 左だけの音は `applied == false` で、出力が左の半分とビット単位で同じ
  - `opposite_phase_and_silence_have_no_drop`: 逆相と無音は `applied == false`、`drop_db == None`、出力はすべて 0
  - `mono_and_three_channels_are_averaged`: モノラルはそのまま、3 チャンネル `[0.3, 0.6, 0.9]` は 0.6 (誤差 1e-6)。 どちらも `CenterFocus { applied: false, drop_db: None }`
  - `the_decision_is_made_once_for_the_whole_song`: 前半は左右別々の音、後半は 3 倍の振幅の中央の音。 `applied` で、前半も `(L+R)/2` より 6 dB 以上小さい
  - `non_finite_and_huge_samples_stay_finite`: NaN、±∞、`f32::MAX` を含む入力で、出力がすべて有限。 NaN と ∞ だけを 0 に置き換えた入力と、結果がビット単位で同じ
  - `empty_and_partial_frames`: 空は空。 ステレオの 5 サンプルは 2 フレーム
  - `results_do_not_depend_on_threads`: 1 と 4 スレッドでビット単位で同じ
  - `cancel_returns_none`: `stop` が `true` なら `None`
- [ ] **Step 2: RED を確かめる** (スタブは空の列と `applied: false`)。 `cargo test -p vox-analysis center_focus`
- [ ] **Step 3: 実装する。** 前後に窓の半分の 0 を足した座標で、枠 t は t × hop から始まり、枠の数は 1 + 長さ ÷ hop。 出力の区切り k は、サンプル [k × 128 × hop, (k+1) × 128 × hop)。 その区切りを覆う枠だけを逆変換し、`ComplexStft::synthesize` に、最初の枠から始まる区切りの長さで渡す。 φ は f64 で計算する。 差は 10 × log10(エネルギーの比) で、エネルギーは f64 で先頭から足す。 `(L+R)/2` は `to_mono` と同じ f32 の式とし、有限でない結果は 0 にする
- [ ] **Step 4: 通ることを確かめ、clippy を通す**
- [ ] **Step 5: コミット** `feat: ステレオの声から中央の成分を残す処理を足す (#491)`

### Task 3: 音符のまとめ

**Files:**
- Create: `crates/vox-analysis/src/note_merge.rs`
- Modify: `crates/vox-analysis/src/lib.rs` (`mod` だけ)

**Interfaces:**
- Consumes: `expression::note_center`、`segment::FrameRange`
- Produces:
  - `pub struct MergeRules { pub max_pitch_difference_cents: f64, pub max_sandwiched_ms: u64, pub max_gap_ms: u64, pub min_onset_strength: f64 }` (`Debug, Clone, Copy, PartialEq`、`Default` は 50.0、60、40、0.5)
  - `pub(crate) fn has_onset_at_boundary(onset: &[f64], previous: FrameRange, next: FrameRange, min_strength: f64) -> bool` (候補は 0 より大きく `min_strength` 以上の値。 幅は上の表のとおりで、列の端で切る)
  - `pub(crate) fn merge_fragments(ranges: &[FrameRange], f0: &[Option<Cents>], onset: &[f64], hop: usize, sample_rate: u32, rules: &MergeRules, stop: &mut dyn FnMut() -> bool) -> Option<Vec<FrameRange>>` (`stop` は最初と、見る位置が 256 進むごとに呼ぶ)

- [ ] **Step 1: 失敗するテストを書く** (48000 Hz、hop 240 = 5 ms。 範囲と F0 と候補を直接渡す)
  - `touching_notes_merge_up_to_50_cents`: 6900 と 6950 はまとまり、6900 と 6950.1 は 2 つのまま
  - `a_sandwiched_note_merges_up_to_60_ms`: 6900 / 7100 / 6900 の中が 12 フレームなら 1 つ、13 フレームなら 3 つ。 中が 12 フレームでも、外側の差が 50.1 セントなら 3 つ、50 セントなら 1 つ
  - `a_gap_merges_up_to_40_ms`: 隙間 8 フレームは 1 つ、9 フレームは 2 つ。 差が 50.1 セントなら 2 つ
  - `a_gap_with_voiced_frames_merges_the_same_way`: 8 フレームの隙間のうち 3 フレームが有声でも同じ。 9 フレームなら 2 つ
  - `an_onset_candidate_keeps_the_boundary`: 上の 3 種のそれぞれで、境目に強さ 0.5 の候補があればまとめない。 `min_onset_strength` 0.5 に対し 0.499 ならまとめる。 はさまれた音符は、2 つの境目のどちらの候補でもまとめない
  - `the_onset_window_is_4_frames`: 境目から 4 フレーム離れた候補はつながない、5 フレームならつなぐ (前と後ろの両方)
  - `many_fragments_become_one`: 6900 の 5 つ続きと、3 種が混ざった 6 つ続きが 1 つになる
  - `the_center_is_recomputed_before_the_next_comparison`: 6900 (10 フレーム)、6940 (40 フレーム)、6985 (40 フレーム) は 1 つになる (6900 と 6985 の差は 85)。 6900 (40)、6940 (10)、6985 (40) は、先頭の 2 つだけがまとまる
  - `cancel_returns_none`、空と 1 つはそのまま
- [ ] **Step 2: RED を確かめる** (スタブは入力をそのまま返す)。 `cargo test -p vox-analysis note_merge`
- [ ] **Step 3: 実装する。** 長さの比較は整数 (`フレーム数 × hop × 1000 <= 上限 × レート`)。 順は上の表のとおり
- [ ] **Step 4: 通ることを確かめ、clippy を通す**
- [ ] **Step 5: コミット** `feat: 細切れの音符をまとめる規則を足す (#491)`

### Task 4: お手本の解析の入口

**Files:**
- Create: `crates/vox-analysis/src/reference.rs`、`crates/vox-analysis/tests/reference_vocal.rs`
- Modify: `crates/vox-analysis/src/lib.rs`、`crates/vox-analysis/tests/common/mod.rs` (`assert_output_invariants` に、音符の中の有声でないフレームを許す版を足す)

**Interfaces:**
- Consumes: Task 1〜3 のもの
- Produces (すべて公開):
  - `REFERENCE_METHOD_VERSION: u32 = 1_000_001`
  - `analyze_reference_vocal(samples: &[f32], channels: u16, sample_rate: u32, estimator: &dyn F0Estimator, progress: &dyn AnalysisProgress) -> Option<VocalAnalysisOutput>`
  - `struct ReferenceSettings { pub merge: MergeRules, pub max_drop_db: f64 }` (`Default` は製品の値)
  - `struct ReferenceDetails { pub output: VocalAnalysisOutput, pub unmerged: Vec<AnalyzedNote>, pub center: CenterFocus, .. }` と `ReferenceDetails::has_onset_between(&self, previous: &AnalyzedNote, next: &AnalyzedNote) -> bool` (設定の強さの下限で見る)
  - `analyze_reference_vocal_with(samples, channels, sample_rate, estimator, settings: &ReferenceSettings, progress) -> Option<ReferenceDetails>` (測定用。 製品の入口はこれを既定の設定で呼ぶ)
  - `CenterFocus`、`MergeRules` の再公開

- [ ] **Step 1: 失敗するテストを書く** (`tests/reference_vocal.rs`。 名前の頭に検証項目の番号)
  - `t1_a_mono_voice_without_merging_equals_the_vocal_analysis`: 上限を 0 セント・0 ms、候補の下限を 0 にした設定で、`sequence_a` の F0・ドリフト・有声確率・音量・区別・音符が `analyze_vocal` と同じ。 版は 1 と 1_000_001
  - `t1_thread_count_does_not_change_the_result`: ステレオの音で 1 と 4 スレッド
  - `t2_the_center_voice_becomes_the_notes`: 中央に 6900 セントの `voice` (振幅 0.2)、左だけに 7250、右だけに 7600 (それぞれ 0.3)。 2 秒。 音符の時間の 9 割以上が 6900 ± 30 セントの音符。 入力は変わらない
  - `t3_a_one_sided_voice_still_has_notes`: `center.applied == false` で、`sequence_a` と同じ数の音符
  - `t4_times_do_not_shift`: `sequence_a` を左右同じにした音で、各音符の始まりと終わりがモノラルの結果と 1 フレーム以内、`frames.len()` が同じ。 44100 Hz でも確かめる。 8000 Hz と 384000 Hz、長さ 0・1・100、無音 (音符 0 個)、NaN を含む音で落ちない
  - `t6_repeated_notes_stay_separate`: 6900 セントを 0.3 秒ずつ 5 回。 (a) 接していて、頭の 40 ms を 20 dB 下げて立ち上げ直す、(b) 30 ms の無音をはさむ、(c) 40 ms の無音をはさむ。 どれも 5 個
  - `t7_values_cover_the_merged_range`: `ScriptedEstimator` で、有声 40、無声 2、有声 (外れた高さ) 2、無声 2、有声 40 のフレーム、PCM は一定の音。 音符は 1 つで、範囲は最初から最後のフレームまで。 無声の 4 フレームは F0 とドリフトが `None` で、区別は `unmerged` のときと同じ。 有声の 2 フレームは F0 とドリフトを持つ。 信頼度は、有声の 82 フレームの有声確率 (0.9 と、はさまれた 2 つは 0.5) の平均 0.890243… (1e-6)
  - `t7_a_merged_note_ends_within_the_pcm`: 最後のフレームが半端な長さの PCM
  - `t8_a_centered_chorus_becomes_notes`: 前半は中央の声 6900 と左右のコーラス、後半は、中央寄りの声 (7200 を左 0.3・右 0.2) と、片側に寄った小さい声 (7700 を左 0.05・右 0.1) だけ。 `applied` で、後半に 7200 ± 30 の音符がある
  - `t9_progress_reaches_the_end_without_decreasing`: 0.0 で始まり、減らず、1.0 で終わる。 0.10 と 0.98 を報告する
  - `t9_cancel_stops_in_every_stage`: `cancel_from_start`、`cancel_at_fraction` の 0.05、0.10、0.5、0.98、0.99 のどれでも `None`
- [ ] **Step 2: RED を確かめる** (スタブは `None`)。 `cargo test -p vox-analysis --test reference_vocal`
- [ ] **Step 3: 実装する。** 解析の段は `StageProgress { start: 0.10, end: 0.98 }` を `OverallProgress::new` に渡して `analyze_frames` を呼ぶ。 その後に 0.98 を、まとめの後に 0.99 を報告し、それぞれの後にキャンセルを確かめる。 サンプルレートの範囲の外は、前処理の前に `analyze_vocal` と同じ文で panic する
- [ ] **Step 4: `cargo test -p vox-analysis` と clippy を通す**
- [ ] **Step 5: コミット** `feat: お手本の歌声を音符に分ける計算を足す (#491)`

合成した音でテストの条件が成り立たないとき (たとえば (a) の連打が今の解析でも分かれない) は、期待値や規則を変えずに、条件を満たす音に直し、直した理由を報告に書く。 規則のせいで連打がつながるなら、直さずに報告する。

### Task 5: 測定の道具

**Files:**
- Create: `crates/vox-core/src/dev/measure_reference_vocal.rs`、`crates/vox-core/examples/measure_reference_vocal.rs`
- Modify: `crates/vox-core/src/dev/mod.rs`、`docs/test-audio.md`

**Interfaces:**
- Consumes: Task 4 の公開の型、`measure_analysis::{load, load_interleaved, unicode_args}`
- Produces: `pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String>`

引数は `<きれいな声> <分離した声> [オプション]...`。 オプションは `--same-cents` (0 以上)、`--short-ms`・`--gap-ms` (0 以上の整数)、`--onset-min` (0 以上 1 以下)、`--max-drop-db` (0 以上) で、どれも 1 回まで。 書かなければ製品の値。 入力をすべて確かめてから測る。

出力 (1 行 1 項目、この順):

```text
正解の音符: 100 個
今の解析の音符: 140 個 (比 1.400)
今の解析の F 値: 0.650
まとめる前の音符: 138 個 (比 1.380)
まとめる前の F 値: 0.655
お手本の解析の音符: 115 個 (比 1.150)
お手本の解析の F 値: 0.700
中央を残す処理: かけた
音量の差: 1.2 dB
まとめる前の余分な境目: 38 個
  接する同じ高さ: 10 個 (候補あり 9 個)
  接する違う高さ: 12 個 (候補あり 3 個)
  短い無声の隙間: 8 個 (候補あり 2 個)
  その他: 8 個 (候補あり 4 個)
お手本の解析の余分な境目: 15 個
  (同じ 4 行)
音符の数が正解の 1.2 倍以下: 満たす
F 値が今の解析より下がらない: 満たす
```

かけなかったときは `かけない`、差がないときは `—`、差が無限大なら `無限大`、正解が 0 個なら比は `—`。 両方が 0 個なら F 値は `—` で、判定は `判定できない`。

- [ ] **Step 1: 失敗するテストを書く**
  - 合わせ方: 開始の差 50 ms ちょうど (48000 Hz で 2400 フレーム) は合い、2401 は合わない。 レートの違う 2 つ (48000 と 44100) でも 50 ms ちょうどが合う。 高さの差 50 は合い、50.1 は合わない。 1 つの音符は 1 回だけ (正解 1 つに近い 2 つがあれば組は 1)。 先着順では 1 組、最大の対応では 2 組になる並びで 2 組
  - F 値: 組 2、正解 3、結果 5 で 0.500。 判定は、正解 10 個に 12 個で「満たす」、13 個で「満たさない」。 F 値が同じなら「満たす」
  - 内訳: 4 種のそれぞれ 1 つずつを含む音符の列で、数と候補ありの数が 1 つずつ分かる。 正解の音符の境目にある切れ目は数えない。 「短い」は 100 ms と 105 ms、「ほぼ同じ」は 50 と 50.1 の両側
  - `run`: 合成した 2 つの WAV で全部の行がこの順に出る。 出力と誤りの文に、ファイル名、パス、引数の文字列がない。 入力のバイト列が変わらず、フォルダのファイルが増えない。 引数が 1 つ、知らないオプション、同じオプションが 2 回、値の誤りは `Err` で、何も出力しない
- [ ] **Step 2: RED を確かめる。** `cargo test -p vox-core measure_reference_vocal`
- [ ] **Step 3: 実装する。** 開始の比較は整数 (`|a × rb − b × ra| × 1000 <= 50 × ra × rb`、i128)。 判定も整数 (`数 × 10 <= 正解 × 12`、F 値はたすき掛け)
- [ ] **Step 4: `docs/test-audio.md` に `### お手本の解析の測定のコマンド` を足す。** 混ぜる、分離する (tech-spec の手順へのリンク)、測る、の 3 手順、引数、値の定義、ファイルを作らないこと、結果の残し方、`listen_timing_correction` はテンポを判定できない曲では使えないこと、混ぜた音と分離した音は作業ツリーの外に置くこと
- [ ] **Step 5: テストと clippy を通し、コミット** `feat: お手本の解析を手元の曲で測る道具を足す (#491)`

### Task 6: 文書

**Files:**
- Create: `docs/adr/0062-reference-vocal-analysis.md` (番号は着手のときに、origin/main と未マージのブランチの番号と重ならないことを確かめる)
- Modify: `docs/tech-spec.md` (`## 解析` の、ボーカルの解析の 3 項目の付近)、`docs/glossary.md` (解析の手法の版と、その付近)

- [ ] **Step 1: ADR を書く。** 「弱」を選んだ理由、かけない条件の値、まとめ方の規則と値、採らなかった案 (design doc の `## 検討した代替案` と、この計画の答えの表で退けた案)。 値は「初期値。 手元の曲での測定の後に最後の値にする」と書き、測定の後に直す
- [ ] **Step 2: tech-spec と glossary を直す。** 用語は、お手本の解析 (`analyze_reference_vocal`)、お手本の解析の手法の版 (`REFERENCE_METHOD_VERSION`)、中央を残す「弱」(`focus_center`)、音符のまとめ (`merge_fragments`)。 「お手本」「使うお手本」は f228 の担当なので足さない
- [ ] **Step 3: `pwsh scripts/check-adr.ps1` が `True`。 コミット** `docs: お手本の解析の計算を記録する (#491)`

### Task 7: 検査と測定 (オーケストレーター。 ファイルの変更は記録だけ)

- [ ] 規約の手順 4 の検査を通す
- [ ] 合成した声と伴奏で、混ぜる、分離する (蒸留版と本家版)、測るまでが通ることを確かめる (T10)
- 手元の曲での測定 (T11) は Task 9 で行う

### Task 8: 合否の直しに測定の道具と文書を合わせる (2026-12-31 に追加)

> 直した f227 (main の 7f637279) に合わせてある。 経緯は `docs/thoughts/2026-12-31-f227-measurement-interim.md`。

製品の計算 (vox-analysis)、まとめの規則の値、`REFERENCE_METHOD_VERSION` は変えない。

**Files:**
- Modify: `crates/vox-core/src/dev/measure_reference_vocal.rs`、`docs/test-audio.md`、`docs/adr/0063-reference-vocal-analysis.md`、`docs/tech-spec.md` と `docs/glossary.md` (道具の説明が変わる所だけ)

**Interfaces:**
- Consumes: `analyze_reference_vocal_with`、`ReferenceDetails::{output, unmerged}`、`load`、`load_interleaved`、`to_mono`
- Produces: `run` の引数は変えない。 出力の行が変わる

決めること:

| 項目 | 内容 |
| --- | --- |
| 正解 | きれいな声をモノラル (1 チャンネル) にして `analyze_reference_vocal_with` に渡した結果の `output.notes`。 1 チャンネルなので「弱」はかからず、今の解析にまとめだけをかけたものになる。 規則は、お手本の側と同じ `settings` を使う |
| まとめる前の正解 | 同じ呼び出しの `unmerged`。 消えた境目を選ぶのに使う |
| 5 回の測定 | 0、1、2、3、4 ms の分だけ、2 つの入力の頭を切り落とす。 フレーム数は、それぞれのサンプルレートで `(ms × rate + 500) / 1000` (整数) |
| 数の判定 | 5 回のすべてで、お手本の解析の音符の数が正解の 1.2 倍以下 (ちょうどを含む) |
| F 値の判定 | 5 回の (お手本の解析 − 今の解析) の平均が −0.01 以上 (ちょうどを含む)。 f64 で計算し、丸めの分として 1e-12 だけ余裕を持たせる |
| F 値が決まらない回 | 正解と結果の音符が両方とも 0 個の回。 差は `—` と出し、平均も `—`、F 値の判定は `判定できない` にする (残りの回だけで平均しない)。 数の判定は、正解とお手本の解析が両方とも 0 個の回が 1 つでもあれば `判定できない`、なければ 1 回でも超えたら `満たさない` |
| 境目の時刻 | 分離した声の、まとめる前の音符のうち、境目の後ろの音符の開始。 隙間のある境目でも同じ。 秒で小数第 2 位まで出す |
| 消えた境目 | 0 ms の回で、上の時刻のうち、まとめた後 (`output.notes`) のどの音符の開始とも一致しないもの。 かつ、まとめる前の正解のどれかの音符の開始との差が 50 ms 以内 (ちょうどを含む) のもの。 高さの差は見ない |
| 1 か所と数える | 選んだ境目を時刻の順に見て、すぐ前の境目との差が 0.1 秒以内 (ちょうどを含む) なら同じか所に入れる。 3 つ以上続くときも、隣どうしの差だけで決めてつなげる (か所の全体は 0.1 秒を超えてよい)。 か所の時刻は、入れた境目の平均 |

境目の時刻、消えた境目、1 か所の数え方は、1、2 曲目の聴き比べのページを作ったときの定義と同じである。 1、2 曲目では 3 つ以上続く所はなかった。

出力は、今の行の後の 2 行の判定を、次で置き換える。 今の行 (数、F 値、内訳) は 0 ms の回の値とする。 数と F 値の正解は新しい正解にし、内訳だけは、f227 のとおり、まとめる前の正解と突き合わせる (今と同じ)。

```text
頭を 0 ms 切り落とす: 数の比 0.984、F 値の差 -0.0011
(1〜4 ms も同じ形。 計 5 行)
F 値の差の平均: +0.0062
音符の数が 5 回とも正解の 1.2 倍以下: 満たす
F 値の差の平均が -0.01 以上: 満たす
まとめで消えた境目: 15 か所
  34.81 秒
  (1 か所 1 行)
```

- [ ] **Step 1: 失敗するテストを書く**
  - 正解: 接する同じ高さに切れるきれいな声で、正解の数がまとめた後の数になり、内訳はまとめる前の音符と突き合わせたままである。 左右の違うステレオのきれいな声でも「弱」がかからない (モノラルにして渡した結果と同じ)
  - 切り落とし: 48000 Hz で 0・48・96・144・192 フレーム、44100 Hz で 0・44・88・132・176 フレーム。 レートの違う 2 つの入力で、それぞれのレートの数になる。 切り落とす長さより短い入力は、panic せず、その回が空の音になる
  - 平均の判定: 5 つの差がすべて −0.01 なら満たす。 平均が −0.0101 なら満たさない。 1 回だけ −0.03 でも、平均が −0.01 以上なら満たす
  - 数の判定: 5 回のうち 1 回だけ 1.2 倍を超えると満たさない。 ちょうど 1.2 倍は満たす
  - 消えた境目: 正解の開始との差が 50 ms ちょうどは入り、1 フレーム超えると入らない。 0.1 秒ちょうど離れた 2 つは 1 か所、1 フレーム超えると 2 か所。 80 ms ずつ離れた 3 つは 1 か所で、時刻は 3 つの平均。 0 か所のときは見出しの行だけ
  - 今の、出力の順、パスを出さない、ファイルを作らない、入力を変えない、のテストを、新しい行に合わせる
- [ ] **Step 2: RED を確かめる。** `cargo test -p vox-core measure_reference_vocal`
- [ ] **Step 3: 実装する。** 5 回は順に測る (解析の中が並列なので、重ねない)
- [ ] **Step 4: 文書を直す。** `docs/test-audio.md` に、正解の作り方、5 回の測定、許す差、消えた境目の一覧と聴き比べの手順 (混ぜる場所、選択肢、8 割の数え方)。 ADR 0063 に、合否を直した理由と、2 曲の結果と記録へのリンク。 まとめの値の表は、3 曲目の後に「測った」に直す
- [ ] **Step 5: テスト、clippy、fmt、`check-adr.ps1` を通し、コミット** `feat: 測定の道具を、直した合否に合わせる (#491)`
- [ ] **Step 6 (オーケストレーター):** 曲 1 と曲 2 を測り直し、記録の参考の値 (平均 +0.006 と −0.002) と合うことを確かめる。 合わなければ、3 曲目を測る前に原因を調べる。 消えた境目は、曲 1 が 15 か所、曲 2 が 8 か所になるはずである。 途中の結果として `docs/thoughts/` に記録する

### Task 9: 3 曲目の測定、3 曲分の聴き直し、仕上げ (オーケストレーター)

- [x] 3 曲目を蒸留版と本家版で測る。 結果を見た後で、合否と規則の値を変えない
- [x] 3 曲目を前の聴かせ方で聴いてもらう。 確かめ用も同じ答えになったので、前の 2 回の答えは合否に使わない (経緯は `docs/thoughts/2026-12-31-f227-measurement-interim.md`)
- [ ] 文書を、f227 の `### 合否` の新しい聴かせ方と問いに合わせる (`docs/test-audio.md` の `#### 消えた境目の聴き比べ`、ADR 0063)
- [ ] 聴き直しのページを作る (下の定義)。 場所と答えのファイルの SHA-256 だけを、聴く前にコミットする
- [ ] ユーザーが聴く。 確かめ用が 7 か所以上合えば、曲ごとに「1 回だけ」の割合を出す。 6 か所以下か、8 割に届かない曲があれば、マージせずに相談する
- [ ] 場所と答えのファイルの中身を記録に載せ、ハッシュが同じことを示す
- [ ] 記録、ADR、PR 本文を最後の形に直す。 origin/main を取り込み、ADR の番号と検査一式を確かめ直してから、マージと後始末をする

聴き直しのページの定義 (f227 の `## 実装計画で決めること` のうち、聴き比べの項目):

- 消えた境目の時刻は、分離した声の、境目の後ろの音符の開始とする。 きれいな声の側の時刻は使わない
- 0.1 秒以内の境目が 3 つ以上続くときは、隣どうしの差だけでつなげて 1 か所とする。 1 曲で 25 か所を超えたら、時刻の順に等間隔で 25 か所を選ぶ (今の 3 曲は 15、8、8 か所で、減らさない)
- F 値が求まらない回が 1 つでもあれば、F 値の条件は「判定できない」とする
- 鳴らす範囲は、測定の道具と同じ解析にかけ、まとめた後の音符のうち、境目を含むものの始まりから終わりまでとする。 一度きりの作業なので、測定の道具には出させず、作業用のプログラムで求める。 か所の数と時刻が、測定の道具の一覧と同じことを確かめる
- まとめた 1 か所が 2 つの音符にまたがる所は、今の 31 か所にない。 出たら、聴く前にユーザーに相談して決める
- すべての音を同じサンプルレートにそろえ、最大値もそろえる。 くり返しの間に無音をはさむ。 半分の速さでも聴ける。 波形は、目で答えを決めないように出さない
- 並びは乱数で混ぜる。 曲の番号、確かめ用かどうか、時刻は、HTML にもファイル名にも入れない
- 確かめ用と見本の選び方の数値は、上の記録に書いたとおりとする。 聴き比べをやり直すときは、前に使った所と重ならない所から選び直す

> 上の未完了の項目は、まとめをやめたので行わない。 残りの仕上げは Task 10 と Task 11 で行う。 聴き直しの結果は、上の測定の記録にある。

### Task 10: 音符のまとめをやめる (2026-12-31 に追加)

> 直した f227 (main の bacc97ee) と突き合わせ済み。 正本は f227 の `### 測定`、`### 合否`、`### 文書`、`## 検証項目`。

お手本の解析は、前処理 (「弱」とモノラル化) の後に、歌ってみたボーカルと同じ解析をかけ、版の番号だけを変えたものになる。

**Files:**

| ファイル | すること |
| --- | --- |
| `crates/vox-analysis/src/note_merge.rs` | 消す |
| `crates/vox-analysis/src/expression.rs` | **origin/main と同じに戻す** (`None` を受ける `decompose`、`note_center`、`stable_center`、`fill_gaps` とそのテストを消す) |
| `crates/vox-analysis/tests/common/mod.rs` | **origin/main と同じに戻す** (`assert_output_invariants_with_gaps` を消す) |
| `crates/vox-analysis/src/vocal.rs` | origin/main に戻し、下の Interfaces の変更だけを足す |
| `crates/vox-analysis/src/reference.rs` | まとめを外す |
| `crates/vox-analysis/src/lib.rs` | `note_merge` と `MergeRules` を外す |
| `crates/vox-analysis/tests/reference_vocal.rs` | まとめのテストを消し、残りを直す |
| `crates/vox-core/src/dev/measure_reference_vocal.rs` | 内訳、消えた境目、まとめの引数を外す |
| `docs/test-audio.md`、`docs/adr/0063-reference-vocal-analysis.md`、`docs/tech-spec.md`、`docs/glossary.md` | まとめの記述を直す |

`center_focus.rs` は変えない。

**Interfaces:**

- `vocal.rs`: `analyze_with_tuning` に `method_version: u32` の引数を足し、`pub(crate)` にする (`Tuning` も)。 `AnalysisFrames::new` に渡す版だけがこの値になる。 `analyze_vocal` は `METHOD_VERSION` を渡す。 `FrameAnalysis`、`analyze_frames`、`to_output`、`assert_sample_rate` は残さない。 origin/main との差分は、この引数、公開の範囲、`VocalAnalysisOutput` の doc コメントだけになる
- `ReferenceSettings { pub max_drop_db: f64 }`
- `ReferenceDetails { pub output: VocalAnalysisOutput, pub center: CenterFocus }`。 `unmerged` と `has_onset_between` は消す
- `analyze_reference_vocal`、`analyze_reference_vocal_with`、`REFERENCE_METHOD_VERSION` (1_000_001 のまま。 まだどこにも保存されていない) の名前と引数は変えない
- サンプルレートの範囲は、前処理の前に `reference.rs` で確かめる (`SAMPLE_RATE_RANGE`。 文は `analyze_vocal` と同じ)
- 測定の道具で、分離したステレオの声を今の `analyze_vocal` に渡すときのモノラル化は、きれいな声と同じ式 (全チャンネルの平均) とする。 F 値が求まらない回が 1 つでもあれば、F 値の判定は「判定できない」とする
- 進み具合: 前処理が 0.00〜0.10、解析が 0.10〜1.00。 最初に 0.0、最後に 1.0 を報告し、減らない
- 音符の範囲に、有声でないフレームは入らない (`analyze_vocal` と同じ契約)

**Steps:**

- [ ] **Step 1: 変更前の出力を控える。** 一時のテスト (コミットしない) で、Task 1 の Step 1 と同じ入力の `analyze_vocal` の出力のハッシュと、`analyze_reference_vocal_with` の `unmerged` のハッシュを控える
- [ ] **Step 2: テストを先に直す** (`tests/reference_vocal.rs`)
  - T1: モノラルの声では、結果が `analyze_vocal` と、版のほかはビット単位で同じ。 まとめない設定を渡していた所は、既定の設定にする
  - T1: 版が 1,000,001 で、スレッドの数で結果が変わらない (残す)
  - 新しいテスト `every_frame_in_a_note_is_voiced`: 接する同じ高さの音と、短い無声の隙間のある音 (今の `gapped_estimator` の並び) で、`assert_output_invariants` を通り、`analyze_vocal` に「弱」の後の音を渡したのと同じ数の音符になる
  - T2、T3、T4、T8、T9 は残す。 T9 のキャンセルの段からまとめの段を外す。 T6 と T7 は消す
- [ ] **Step 3: RED を確かめる。** 新しいテストが、まとめのある今のコードで落ちること
- [ ] **Step 4: vox-analysis を直す。** 終わりに `git diff origin/main -- crates/vox-analysis/src/expression.rs crates/vox-analysis/tests/common/mod.rs` が空になり、`vocal.rs` の差分が上のとおりであることを確かめる
- [ ] **Step 5: 変更の前後を比べる。** `analyze_vocal` のハッシュが同じで、お手本の解析の音符が、Step 1 の `unmerged` と同じ
- [ ] **Step 6: 測定の道具のテストを直し、RED を確かめてから、道具を直す**
  - 正解は、きれいな声をモノラルにして `analyze_vocal` にかけたもの。 お手本の解析は通さない
  - 出すもの: 正解の音符の数、今の解析とお手本の解析の音符の数、比、F 値、「弱」をかけたかと音量の差、頭を 0〜4 ms 切り落とした 5 回の比と F 値の差、差の平均、2 つの条件の判定
  - 外すもの: まとめる前の行、余分な境目の内訳、消えた境目、`--same-cents`・`--short-ms`・`--gap-ms`・`--onset-min`。 引数は `--max-drop-db` だけを残す
  - 使われなくなった定数、型、テストの部品を残さない
- [ ] **Step 7: 文書を直す**
  - tech-spec: 解析の手法の表の「お手本の解析」と「発音検出」の行、発音検出の段落、`お手本の音符のまとめ` の項目。 発音検出の 2 か所は origin/main と同じに戻す
  - glossary: 「お手本の解析」と「お手本の解析の測定のコマンド」を直し、「音符のまとめ」を消す
  - ADR 0063: 決定を「弱」だけにする。 まとめは「採らなかった案」に移し、試した規則、消えた歌い直しの数 (31 か所中 9)、見落としの原因、7 案の試算をまとめて書く。 `### 数値` の表から、まとめの 4 つの値を外す。 `## 合否の直し` を最後の形にする。 「弱」の根拠 (左右に広いコーラスの合成の曲での測定) と、実際の曲では確かめられていないこと (3 曲とコーラス入りの 1 曲) を書く
  - test-audio.md: `#### 消えた境目の聴き比べ` を消し、出力と引数の表を直す
- [ ] **Step 8: `cargo test -p vox-analysis`、`cargo test -p vox-core dev::`、clippy、fmt、`check-adr.ps1` を通す。** `grep -rn "まとめる前\|merge_fragments\|MergeRules\|has_onset_between\|note_merge" crates` に、お手本の解析の残りがない
- [ ] **Step 9: コミット** (vox-analysis、道具、文書で分ける): `refactor: お手本の解析から音符のまとめを外す (#491)`、`refactor: 測定の道具からまとめの内訳を外す (#491)`、`docs: お手本の解析の文書から音符のまとめを外す (#491)`

### Task 11: 測り直しと仕上げ (オーケストレーター)

- [ ] 測る前に、手順と「1 回だけ測り、結果で規則も基準も動かさない」ことを記録に書いてコミットする
- [ ] 直した道具で、3 曲を蒸留版と本家版で 1 回ずつ測る。 合否は蒸留版で、数の比が 5 回とも 1.2 以下と、F 値の差の平均が −0.01 以上。 1 曲でも満たさなければ、マージせずにユーザーに相談する
- [ ] 結果を記録、ADR、PR 本文に書く。 同じ 3 曲は案を選ぶときにも見たので、新しい曲での確かめではないことも書く
- [ ] origin/main を取り込み、ADR の番号と検査一式を確かめ直す。 最終ブランチレビューを受ける
- [ ] 下書きを外し、CI を確かめてからマージし、後始末をする (worktree の lock を外す、規約の手順 8〜10)
