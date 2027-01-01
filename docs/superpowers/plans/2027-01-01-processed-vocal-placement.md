# 声が加工された原曲での頭合わせ (#527、f252) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 今の頭合わせが「合わない」と答える、声が加工された原曲と MIX 前の録音を、正しい位置に合わせる。

**Architecture:** `align_original_vocal_with_details` が、今の計算で合わないときだけ、低い帯域の強さの和、高い帯域の強さの和、区間ごとの包絡のずれの中央値の順に進む。 `original_vocal.rs` を `original_vocal/` のフォルダにし、強さの和を `energy.rs`、包絡と区間のずれを `envelope.rs` に置く。

**Tech Stack:** Rust、rayon、vox-dsp (`whitened_cross_correlation`、`Stft`、`StreamResampler`)。 依存は足さず、vox-dsp は変えない

**Spec:** [f252](../specs/2027-01-01-f252-processed-vocal-placement.md)、[design doc](../specs/2027-01-01-processed-vocal-placement-design.md)、Issue #527。 食い違えば f252 と design doc を優先し、報告する。

## Global Constraints

- 今の計算で合う音の答えと、内訳の `best`・`second`・`ratio` は、ビット単位で変えない。 12 kHz への変換の出力もビット単位で変えない
- `align_original_vocal` の引数、戻り値、`VocalPlacement` の意味、受け付けるサンプルレートの範囲、画面、文言、保存形式を変えない
- 規則の数値は f252 の表のとおり: 前後 40 ms、300 ms、1.8 倍、150 ms 未満、2 秒の区間を 1 秒おき、前後 150 ms、刻み 2 ms、帯域 20、半分未満、0.15 以下、5 区間、32000 Hz、5000〜15900 Hz
- 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 並列の和は使わない
- テストの期待値は literal で書き、対象のクレートの本番コードの関数や定数で計算しない。 境界は両側の値で確かめる
- f252 の `### 以前の feature からの意図した変更` にないテストの期待値を変える必要が出たら、変えずに報告する
- 合わせるために規則や数値を変えない。 合成の音が規則を通らないときは、合成の音のほうを直す。 規則の変更が要ると思ったら報告する
- 曲名、人の名前、音源のファイル名、個人のパスを書かない。 `test-audio/local/` と作業ツリーの外の試作には触れない
- 外部クレートを足さない。 無関係な整形や移動をしない。 コメントは周りと同じ日本語で短く書く。 識別子は英語
- コミットは `<種別>: <要約> (#527)`。 帰属行は自分のセッションの指定に従う。 プッシュしない
- 重い `cargo` を同時に 2 つ走らせない。 途中は対象のテストだけを動かす

## Review Focus

- 同じ録音のサビを 2 か所に貼った原曲: どちらの位置にも合いうるときは「合わない」と答える (Task 1)
- ほとんど無音で、一部だけに声のあるボーカルのファイル: 声のある所で合い、無音の区間は数えない (Task 1)
- ボーカルの末尾が原曲より後ろまで続く: はみ出した区間を数えず、残りで合う (Task 1)
- 96 kHz の音源: 48 kHz と同じ位置に合う (Task 1)
- 高い帯域に一定の電子音だけがある原曲: 別の位置に「合う」と答えない (Task 1)

## 実装計画で決めること (Issue と f252) への答え

| 項目 | 決定 |
| --- | --- |
| タスクの順 | Task 1 (計算) の後、すぐに Task 2 (手元の曲での測定) を行い、しきい値を確かめてから、Task 3 (測定の道具)、Task 4 (文書) に進む |
| 32 kHz にする口 | `karaoke.rs` に `resample_to(pcm, sample_rate, output_rate, progress)` を置き、`resample_karaoke` はそれに 12 kHz を渡すだけにする |
| 二乗和の位置の間隔と端 | 0.5 ms (12 kHz で 6、32 kHz で 16 サンプル) の区切りごとに二乗を f64 で足し、区切りの累積和から前後 80 区切り (`[中心 − 40 ms, 中心 + 40 ms)`) の和を求める。 中心は区切りの境目。 相互相関の外は 0 とみなし、端も飛ばさない |
| 2 番目の和が 0 | 一番大きい和が 0 より大きければ、はっきりしているとみなす。 比は `None`。 一番大きい和も 0 なら、比が足りない (高い帯域なら位置が合わない) とする |
| 300 ms と 150 ms | 300 ms は区切りの番号の差 600 以上。 150 ms は、ずれを 96 kHz の整数にそろえた差 (低い帯域 × 8、高い帯域 × 3) が 14400 未満。 浮動小数点で比べない |
| 包絡 | `Stft::new(240, 24)` (ハン窓 20 ms、FFT も 240 で 1 ビン 50 Hz、フレームの中央が `番号 × 2 ms`、数は切り上げ)。 音全体の RMS で割ってそろえる (無音なら値はすべて同じになる)。 帯域の値は `ln(ビンの強さの 2 乗の平均 ÷ 240 + 1e-3)`。 メルの尺度は `ln(1 + f / 700)`。 帯域の端は 50 Hz のビンに四捨五入する。 そのあと、帯域ごとに前後 250 フレームの平均を引く。 端では、ある分だけで平均する |
| 区間 | 声の 0、500、1000… フレーム目から 1000 フレーム。 最後まで入る区間だけ。 探すのは、低い帯域の位置を 2 ms に四捨五入した中心から ±75 フレーム。 原曲の範囲 `0 <= 始まり + 中心 − 75` かつ `始まり + 中心 + 75 + 1000 <= 原曲のフレーム数` を満たさない区間は使わない |
| 同じ高さの山 | 番号 (ずれ) の小さいほう |
| 並列とメモリ | 包絡のフレームと区間を `map_in_chunks` で並列にする。 12 kHz の相互相関は低い帯域の位置を求めたら、32 kHz の音は高い帯域の相互相関の後に、すぐ手放す。 2 つの変換と相互相関は並列にしない |
| 進み具合 | 12 kHz への変換 0.10、相互相関 0.20、32 kHz への変換 0.50、高い帯域の相互相関 0.80、包絡 0.95、区間 1.0 まで (Task 2 で測った時間に合わせて、初めの 0.40、0.90、0.97 から直した)。 キャンセルは、変換は 4096 フレームごと、相互相関は FFT 1 つごと、強さの和の前後、包絡は 4096 フレームごと、区間は 64 個ごとに確かめる |
| 内訳の型 | Task 1 の Interfaces のとおり |
| 測定の道具の行と理由の文 | Task 3 のとおり |
| 違う曲の断片 | 試作の記録と同じ曲の組、同じ始まりの秒を使う (全長 114、60 秒 110、30 秒 245、10 秒 180)。 f232 の組み替え 6 組は、別に測って数える |
| 曲 6 と曲 7 の断片 | 試作と同じ、曲と長さごとに 15 の始まり。 それに加えて、声の頭から 10 秒おきのすべての始まり (測る前に決めた)。 無音の所も除かない |
| まとめて測る方法 | 作業ツリーの外の使い捨ての道具から、本物の `align_original_vocal_with_details` を呼ぶ。 読み込みは製品の測定の道具と同じ結果になることを、曲 6 と曲 7 で確かめる。 コミットしない |
| メモリ | 測定のプロセスのワーキングセットの最大 (Windows の `PeakWorkingSet64`)。 音を読んだ後の値との差も出す。 10 分の音は、曲 6 の後ろに別の曲と別の声を足して作る |
| 曲 7 の「ビット単位で同じ」 | 同じ道具を、直す前の main のクレートと作業ツリーのクレートの両方に対してビルドし、位置と内訳の 3 つの値の `to_bits` を比べる。 12 kHz への変換は、それを使う公開の `onset_envelope` の値のビットを同じように比べる |
| 測定の記録 | 新しいファイル `docs/thoughts/2027-01-01-processed-vocal-placement-measurement.md` |
| 直すテスト | f252 の `### 以前の feature からの意図した変更` の 4 つ。 各検証項目の置き場所と値は、Task 1 と Task 3 の手順のとおり |

## 検証項目の置き場所

| ID | 置き場所 |
| --- | --- |
| T1〜T9 | Task 1 (`original_vocal/` の単体テスト、`tests/original_vocal.rs`、`tests/processed_vocal.rs`) |
| T10 | Task 1 (引数と戻り値は既存のテストがそのまま通ること)、Task 2 (ビットの比較) |
| T11 | Task 3 |
| T12〜T15 | Task 2。 Task 1 の計算を後で直したら、すべて測り直す |

---

### Task 1: 新しい計算

**Files:**
- Create: `crates/vox-analysis/src/parallel.rs` (`song_alignment/parallel.rs` を `git mv`。 中身は `pub(crate)` にするだけ)
- Create: `crates/vox-analysis/src/original_vocal/mod.rs` (`original_vocal.rs` を `git mv`)
- Create: `crates/vox-analysis/src/original_vocal/energy.rs`、`crates/vox-analysis/src/original_vocal/envelope.rs`
- Create: `crates/vox-analysis/tests/processed_vocal.rs`
- Modify: `crates/vox-analysis/src/karaoke.rs`、`crates/vox-analysis/src/lib.rs`、`crates/vox-analysis/src/song_alignment/{mod,chroma,windows}.rs` (`map_in_chunks` の参照だけ)
- Modify: `crates/vox-analysis/tests/original_vocal.rs`
- Modify: `crates/vox-core/src/dev/measure_song_alignment.rs` (テストの構造体の値に `..VocalPlacementDetails::default()` を足すだけ。 行は Task 3)

**Interfaces (Produces):**

```rust
// original_vocal/mod.rs。 lib.rs から公開する
/// 合ったときの計算。
pub enum PlacementMethod { Waveform, Sections }
/// 「合わない」の理由。
pub enum VocalMismatch { TooShortOrSilent, LowSampleRate, UnclearLowBand, BandsDisagree, FewSections }
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VocalPlacementDetails {
    pub best: Option<Seconds>, pub second: Option<Seconds>, pub ratio: Option<f64>, // 今のまま
    pub method: Option<PlacementMethod>,   // 合わなければ None
    pub reason: Option<VocalMismatch>,     // 合えば None
    pub low_band: Option<Seconds>, pub low_band_ratio: Option<f64>,
    pub high_band: Option<Seconds>,
    pub section_count: Option<usize>,      // 区間まで進んだときだけ Some (0 個でも Some(0))
}
// karaoke.rs
pub(crate) fn resample_to(pcm: &[f32], sample_rate: u32, output_rate: u32, progress: &dyn AnalysisProgress) -> Option<Vec<f32>>;
// energy.rs。 step は 0.5 ms のサンプル数
pub(super) struct EnergyPeaks { pub best: usize, pub best_energy: f64, pub second_energy: f64 } // best は values の番号
pub(super) fn strongest_energies(values: &[f32], step: usize) -> EnergyPeaks;
// envelope.rs
pub(super) struct BandEnvelope { bands: Vec<Vec<f32>> } // [帯域][フレーム]
pub(super) fn band_envelope(pcm_12k: &[f32], progress: &dyn AnalysisProgress) -> Option<BandEnvelope>;
/// 使える区間のずれ (フレーム)。 声の区間の順
pub(super) fn section_lags(song: &BandEnvelope, vocal: &BandEnvelope, center: i64, progress: &dyn AnalysisProgress) -> Option<Vec<i64>>;
```

比の確かめは `is_clear(best, second, ratio)` に広げ、今の計算 (1.5) と低い帯域 (1.8) の両方で使う。 帯域の一致は `bands_agree(low_lag_12k: i64, high_lag_32k: i64) -> bool`、中央値は `median_position(lags: &[i64]) -> Option<Seconds>` (5 つ未満は `None`。 フレーム × 0.002 秒) とする。

- [ ] **Step 1:** `map_in_chunks` を移し、`resample_to` を切り出す。 既存のテストが通ることと、`resample_to` が 48 kHz の 48000 サンプルを 32 kHz の 32000 サンプルにし、1000 Hz の正弦波が 32 kHz の正弦波と中央の 0.5 秒で差 0.01 未満になること、32 kHz → 32 kHz は写しになることのテストを書く
- [ ] **Step 2:** `energy.rs` の失敗するテストを書く。 値は 6 サンプルごと (`step = 6`、半径 480 サンプル、600 区切り = 3600 サンプル)
  - 1 点だけの山と、479 サンプル以内に分かれた 2 つの山で、後者の和が足されて大きくなる。 二乗和なので負の値でも同じ
  - 2 番目は 300 ms より近ければ数えない: 山の和がすべて同じ幅のとき、区切りの差 599 は数えず 600 は数える。 前と後ろの両方
  - 列の端の山も、ある分だけで和になる。 空の列とすべて 0 の列は `best_energy` 0
  - 同じ和なら番号の小さいほう
- [ ] **Step 3:** `energy.rs` を実装する (二乗の f64 の区切りの和 → 累積和)
- [ ] **Step 4:** `envelope.rs` の失敗するテストを書く
  - 無音と一定の音は、平均を引くとすべて 0 (差 1e-6 以内)。 空の音は 0 フレーム。 12 kHz の 24001 サンプルは 1001 フレーム
  - 音量を 10 倍にしても値が変わらない (差 1e-4 以内)
  - 1 秒の無音の後の 1000 Hz の音: 立ち上がりのフレームの増え方が一番大きいのは、1000 Hz を含む帯域で、500 フレーム目の前後 5 フレーム以内
  - `section_lags`: 乱数の `BandEnvelope` を 7 フレームずらした原曲で、すべての区間が 7。 中心が −20 や 60 でも 7。 中心から ±75 はちょうど見つかり、±76 の所は見つからない (答えは 7 にならない)
  - 使わない区間の 3 つの条件を両側で: 区間の強さが全体の 0.5 倍ちょうどは使い、わずかに下は使わない。 相関 0.15 は使わず、0.1501 は使う (`is_usable(section_power, vocal_power, correlation)` の単体)。 原曲のフレーム数が `始まり + 中心 + 75 + 1000` ちょうどは使い、1 少ないと使わない。 頭の側も `始まり + 中心 − 75` が 0 と −1
  - 声が 999 フレームなら区間は 0 個、1000 なら 1 個、1500 なら 2 個
  - 最初からキャンセルなら `None`
- [ ] **Step 5:** `envelope.rs` を実装する。 区間の相関は、20 帯域の積の和を f64 で足し、`sqrt(原曲の区間の強さ × 声の区間の強さ)` で割る。 分母が 0 なら 0。 原曲の区間の強さは、フレームごとの強さの累積和から求める
- [ ] **Step 6:** `mod.rs` の単体テストを書く: `is_clear` の 1.5 と 1.8 の両側 (1.8 倍ちょうどは合い、1.7999 倍は合わない)。 `bands_agree` は差 14399 で `true`、14400 で `false` (符号は両方。 例: 低い帯域 0、高い帯域 4799 と 4800)。 `median_position` は 4 つで `None`、5 つで真ん中、6 つで中央の 2 つの平均 (例: `[0, 1, 2, 5, 9, 9]` → 3.5 フレーム = 0.007 秒)、空で `None`
- [ ] **Step 7:** `tests/original_vocal.rs` を直す。 `assert_rejected_before_comparing` は `reason: Some(VocalMismatch::TooShortOrSilent)` と、ほかの足した値の `None` を明記する。 `assert_placed` に、`method == Some(PlacementMethod::Waveform)`、`reason`・`low_band`・`low_band_ratio`・`high_band`・`section_count` が `None` を足す (T1)。 進み具合の途中の値は 0.10 と 0.20。 `cancelling_returns_none` は 0.15 で取り消し、すべての報告が 0.20 未満。 `an_unrelated_vocal_is_not_placed` に `reason == Some(LowSampleRate)` を足す (12 kHz なので。 今の期待は変えない)
  - T1 の境界: 声を 2 か所 (7 秒と 27 秒) に、2 つ目の大きさを変えて埋めた 48 kHz の原曲を 2 つ作る。 `ratio` が 1.5 以上 1.7 未満の原曲では `Waveform` で `low_band` が `None`、1.3 以上 1.5 未満の原曲では `low_band` が `Some`
- [ ] **Step 8:** `tests/processed_vocal.rs` を書く。 合成の声は、音符ごとの 8 倍音の音 (`note_sequence`) と、音符の頭の 60 ms の子音 (5500〜15000 Hz の、音符ごとに違う 40 本の正弦波の和。 時刻の関数なので、サンプルレートによらず同じ波形になる) で作る。 原曲の声は、音符ごとに音程を ±30〜60 セント、時刻を動かす (35% は動かさず、残りは ±40 ms。 平均は 0 の近く)。 子音も音符と一緒に動かす。 長さは 20〜30 秒
  - T2: 48 kHz、位置 7.25、0.0、−2.0 秒で、`method == Sections`、誤差 20 ms 以内。 極性が逆、2 つとも 32000 Hz、44.1 kHz と 48 kHz、96 kHz でも同じ。 声が 2 秒はみ出して原曲が終わるとき、40 秒のうち 12 秒だけに声があるときも合う
  - T3・T5: 違う種の声 3 つは `NotPlaced`、`low_band` が `Some`、理由は `UnclearLowBand` か `BandsDisagree`。 加工した声を同じ大きさで 2 か所に貼った原曲は `UnclearLowBand`
  - T4: 子音だけを 1 秒ずらした原曲は `BandsDisagree`
  - 高い帯域に一定の 8000 Hz の音だけがある原曲と、子音のない声: `NotPlaced` か、誤差 20 ms 以内
  - T6: 加工した声で、原曲だけ 31999 Hz、声だけ 31999 Hz は `LowSampleRate` で `low_band` が `None`。 両方 32000 Hz は違う理由か合う。 今の計算で合う声は 31999 Hz でも `Waveform`。 12 kHz から作り直した 48 kHz の加工した声は `NotPlaced` か、誤差 20 ms 以内
  - T7: 5 秒の加工した声は `NotPlaced` で、0 秒に合うと答えない。 ほとんど無音の声 (0.5 秒だけ声)、原曲の端に 1 秒だけかかる声でも落ちない。 音符を 3 つのまとまりに分け、ずれを −30、0、+30 ms (区間の数は 0 が真ん中になるように) にすると、答えは 0 の前後 20 ms
  - T8: 新しい計算を通る音で、報告が減らず 1.0 で終わり、0.20、0.40、0.90、0.97 を通る。 0.05、0.15、0.30、0.60、0.93、0.98 で取り消すと `None`
  - T9: 2 回の結果と、1 スレッド、4 スレッドの結果が、`to_bits` で同じ。 NaN、無限大、1e38、`f32::MIN` を含む 48 kHz の音で落ちず、有限の値だけが内訳に入る
- [ ] **Step 9:** `align_original_vocal_with_details` に流れをつなぐ。 途中で「合わない」と決まったら、そこまでの内訳と理由を入れて 1.0 を報告する
- [ ] **Step 10:** `cargo test -p vox-analysis`、`cargo test -p vox-core measure_song_alignment`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check`。 足したテストの時間の合計も報告する
- [ ] **Step 11:** コミット `feat: 声が加工された原曲でもボーカルの頭を合わせる (#527)`

### Task 2: 手元の曲での測定 (オーケストレーター。 コードは変えない)

- [ ] 直す前の main と作業ツリーのそれぞれに使い捨ての道具をビルドし、曲 7 とほかの合う組、`onset_envelope` のビットを比べる
- [ ] 曲 6、曲 7、違う曲 (組み替え 6、全長 114、断片 535)、曲 6 と曲 7 の断片を測る。 f252 の 4 つの条件に当てはめる
- [ ] 時間 (約 4 分の曲。 直す前と後、今の計算で合うときと最後まで進むとき)、10 分の音の時間とメモリを、ほかの処理がないときに測る
- [ ] 満たさなければ f252 の `満たさないとき` に従う。 測定の記録を書いてコミットする

### Task 3: 測定の道具

**Files:** Modify: `crates/vox-core/src/dev/measure_song_alignment.rs`

**Interfaces:** Consumes: Task 1 の `VocalPlacementDetails`、`PlacementMethod`、`VocalMismatch`

`vocal_lines` の行は、次の順と文にする。 値がなければ `なし`。

```text
結果: 合う | 合わない (<理由>)
相対の位置: +7.250 秒
合わせた計算: 波形の重なり | 場所ごとのずれ
2 番目の山の位置: -0.500 秒
2 番目の山との高さの比: 2.346
低い帯域の位置: -0.041 秒
低い帯域の 2 番目との比: 5.488
高い帯域の位置: -0.063 秒
使えた区間の数: 120
かかった時間: 1.500 秒
```

理由: `音が短いか無音`、`サンプルレートが足りない`、`低い帯域の比が足りない`、`2 つの帯域の位置が合わない`、`使える区間が足りない`。

- [ ] **Step 1:** `the_lines_of_a_vocal_show_the_position_or_the_reason` を、今の計算で合う、新しい計算で合う、5 つの理由のそれぞれの全部の行に書き直し、失敗を確かめる。 行わなかった段は `なし` (例: `低い帯域の比が足りない` は低い帯域の 2 行に値があり、高い帯域と区間の数は `なし`。 `使える区間が足りない` は区間の数が `4`)
- [ ] **Step 2:** `vocal_lines` を実装する。 合わない理由が `None` のときは `合わない` だけを書く (`song_lines` と同じ)
- [ ] **Step 3:** ファイルを通すテスト `vocal_places_a_processed_vocal_without_names` を足す: 48 kHz の違う声で新しい計算まで進み、`低い帯域の位置` に値があり、名前とパスが出ず、フォルダが変わらない
- [ ] **Step 4:** `cargo test -p vox-core measure_song_alignment`、clippy、fmt。 コミット `feat: 頭合わせの測定の道具に新しい計算の内訳を出す (#527)`

### Task 4: 文書

**Files:** Modify: `docs/adr/0060-song-alignment-method.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/test-audio.md`、`docs/superpowers/plans/` は変えない

- [ ] f252 の `### 文書` のとおりに直す。 ADR の追記は、規則と数値 (計画の表の形も含む)、採らなかった案 (design doc の `## 検討した代替案`)、Task 2 の測定の結果、限界、置き換える本文の箇所を書く。 2 つの限界 (補正された実際の曲は曲 6 の 1 曲だけ。 場所ごとにタイミングが動く曲では 1 つの位置で全体は合わない) を必ず入れる。 数値は測定の記録とコードから写し、食い違いがないことを確かめる
- [ ] コミット `docs: 頭合わせの新しい計算を ADR と仕様に書く (#527)`
