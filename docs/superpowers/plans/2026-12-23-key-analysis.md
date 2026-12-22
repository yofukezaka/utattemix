# キーの判定 実装計画 (Issue #254 / f126)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** カラオケの音から、可能性の高い順に 3 つのキーを求める計算 `analyze_key` を vox-analysis に作る。

**Architecture:** 音を 12 kHz に変換し、フレームごとに、半音ごとのスペクトルの山の最大を 12 の音名に畳む。 合計を 1 にそろえて曲全体で平均し、24 のキーの型との相関の高い順に 3 つを返す。 音名の偏りが小さければ「判定できない」とする。

**Tech Stack:** Rust、vox-dsp (`StreamResampler`・`Stft`)、vox-model (`MusicalKey`)、rayon。 新しい依存は加えない。

**Spec:** [f126](../specs/2026-12-22-f126-key-analysis.md)、[design doc](../specs/2026-12-22-phase3-tempo-key-offset-design.md) (`### 判定と探索の数値`)。 数値の選び方の記録は [key-analysis-choices](../../thoughts/2026-12-23-key-analysis-choices.md)

## Global Constraints

- 識別子は英語、コメント・文書は日本語。 新しい依存を加えない。 vox-testkit は `[dev-dependencies]` にだけ入れ、vox-testkit 自身は何にも依存しない
- 初期値は design doc のとおり: 12 kHz、窓 8192 点、間隔 2048 点、最短 10 秒、長調の型 `3,0,1,0,2,1,0,2,0,1,0,1`、短調の型 `3,0,1,2,0,1,0,2,1,0,1,0`
- 調整してよい値は、根拠のコメントつきの定数で集める (f128 が変える)。 カラオケの解析で共通のものとキーのものは `crates/vox-analysis/src/karaoke_tuning.rs`、テンポだけのものは `tempo/tuning.rs`
- 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 並列にするのはフレームごとの写像だけとし、和は番号の順に 1 スレッドで足す
- テストの期待値は literal で書き、本番の関数で計算しない。 境界は両側の値で確かめる
- テスト 1 件を 5 秒以内、vox-analysis に加えるテストの合計を 30 秒以内に収める。 長い音は 12 kHz の PCM で作る
- `analyze_tempo`・`onset_envelope` と歌声の解析の結果を変えない。 アプリからは呼ばない。 保存形式も変えない
- 曲名・ファイル名・個人のパスを書かない

## Review Focus

1. 有限でないサンプルと直流のずれを含む音: 誤りにならず、ない場合と同じキーになる (Task 2)
2. 前後に長い無音が付いた曲: 3 つのキーが変わらない (Task 2)
3. 低音に寄った雑音だけの音: 「判定できない」になる (Task 2)
4. ごく小さい音量と最大の音量: 結果が変わらない (Task 2)
5. 長さ 0 の音: panic せず「判定できない」になる (Task 2)

## 実装計画で決めること への答え

| 項目 | 答え |
| --- | --- |
| 半音の範囲 | MIDI ノート番号 40 以上 87 以下 (E2〜Eb6)。 4 オクターブちょうどなので、どの音名も同じ数の半音を持つ |
| 山の拾い方 | 振幅が前のビンより大きく次のビン以上のビンを山とする。 前後 3 点の振幅の対数の放物線で周波数を求め、最も近い半音に入れる。 半音ごとに、山の振幅の最大を取る |
| 無音の時間 | 数える音域 (ノート 39.5 以上 87.5 未満の周波数のビン) の振幅の二乗和の平方根を、フレームの大きさとする。 大きさが最も大きいフレームの 1% に満たないフレーム、大きさがそのフレームの全ビンの二乗和の平方根の 1e-5 に満たないフレーム (直流だけの音の、窓の漏れと変換の丸めの雑音)、範囲の中に山のないフレームを除く。 窓 (中央から前後 4096 サンプル) が曲の始まりか終わりをはみ出すフレームは、最初から数えない (直流の段差が山になるため) |
| 「偏りがない」の基準 | 平均した 12 の値の、標準偏差 (12 で割る) ÷ 平均が 0.17 に満たない |
| 並列にする範囲 | フレームごとの 12 の値の計算。 64 フレームごとにキャンセルを確かめ、進捗を報告する |
| 進み具合の重み | 変換 0〜0.6、スペクトル 0.6〜1.0 |
| 名前、具体値、置き場所 | 各 Task のとおり。 公開の API のテストは `crates/vox-analysis/tests/key.rs`、内部の関数のテストは `src/key.rs` の中 |

---

### Task 1: 合成の伴奏の指定と、共通の値の置き場所

**Files:** Modify `crates/vox-testkit/src/accompaniment.rs`。 Create `crates/vox-analysis/src/karaoke_tuning.rs`。 Modify `crates/vox-analysis/src/lib.rs`・`karaoke.rs`・`onset_envelope.rs`・`tempo/tuning.rs`・`tempo/mod.rs` と、移した値を参照する所

**Interfaces (Produces):**

- `AccompanimentSpec` に 2 つのフィールドを足す。 `new` の値は今と同じ音になる 3 と 1.0
  - `chord_harmonics: u32` (和音の倍音の数。 1 以上。 k 倍音の振幅は 1/k)
  - `chord_gain: f64` (和音の振幅の倍率。 打楽器があれば 3.0 以下、なければ 6.0 以下を目安とする)
- `karaoke_tuning` に、`tempo/tuning.rs` の `ONSET_WINDOW_SAMPLES`・`ONSET_HOP_SAMPLES`・`ONSET_LOG_GAIN`・`ONSET_AVERAGE_HALF_FRAMES`・`ONSET_TIME_CORRECTION_SECONDS`・`LEVEL_TARGET_RMS`・`LEVEL_BLOCK_SAMPLES`・`LEVEL_GATE_RATIO`・`MIN_SECONDS` を、値も説明も変えずに移す。 `ONSET_PEAK_*` などテンポの判定だけの値は残す

- [ ] **Step 1:** テストを先に書く (`accompaniment.rs` の中)
  - `new` の 2 つの値が 3 と 1.0
  - 打楽器なし、和音 `[69.0]` だけの指定で、倍音 8 なら 8 倍音 (3520 Hz) の大きさが基音の 1/8 (相対誤差 1% 以内)、倍音 3 なら 4 倍音 (1760 Hz) の大きさが基音の 0.001 倍未満。 既存の `magnitude` を使う
  - `chord_gain` 2.0 の和音だけの PCM が、1.0 のときのサンプルごとの 2 倍 (差 1e-6 以内)
  - 打楽器あり・`chord_gain` 3.0 の最大の絶対値が 0.9 以下
- [ ] **Step 2:** 失敗を確かめ、実装する。 `chord_harmonics` が 0 なら panic とし、`# Panics` に書く
- [ ] **Step 3:** 共通の値を移す。 振る舞いは変えないので、既存のテストがそのまま通ることで確かめる
- [ ] **Step 4:** `cargo test -p vox-testkit -p vox-analysis`、clippy、fmt を通す。 コミットは `test:` (伴奏) と `refactor:` (移動) の 2 つに分ける

### Task 2: キーの判定

**Files:** Create `crates/vox-analysis/src/key.rs`、`crates/vox-analysis/tests/key.rs`。 Modify `lib.rs`・`karaoke_tuning.rs`・`Cargo.toml` (`description`)

**Interfaces:**

- Consumes: `resample_karaoke`、`OverallProgress`・`StageProgress`、`vox_dsp::Stft`、`vox_model::{MusicalKey, KeyMode}`、Task 1 の伴奏の指定
- Produces (vox-analysis から公開する):

```rust
/// キーの候補。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyCandidate { pub key: MusicalKey, /** 型との相関 (−1 以上 1 以下)。 */ pub correlation: f64 }

/// キーの判定の結果。
#[derive(Debug, Clone, PartialEq)]
pub enum KeyAnalysis {
    /// 判定できた。 相関の高い順の、違う 3 つのキー。
    Detected([KeyCandidate; 3]),
    /// 判定できない (短すぎる、無音、音名の偏りがない)。 誤りではない。
    Undetectable,
}

/// キャンセルなら None。 sample_rate が 8000 Hz 未満か 384000 Hz を超えるなら panic。
pub fn analyze_key(pcm: &[f32], sample_rate: u32, progress: &dyn AnalysisProgress) -> Option<KeyAnalysis>;
```

**計算:**

1. 長さは、変換する前のサンプルで `MIN_SECONDS` と比べる (`analyze_tempo` と同じ)
2. `Stft::new(8192, 2048)` の、窓が曲の中に収まるフレームで、`## 実装計画で決めること への答え` のとおりの大きさと、12 の音名の値 (オクターブの和) を求める
3. 無音の時間を除いたフレームを、合計 1 にそろえて番号の順に足し、フレームの数で割る。 残るフレームがなければ `Undetectable`
4. 標準偏差 ÷ 平均が 0.17 未満なら `Undetectable` (ちょうどなら判定する)
5. `MusicalKey::ALL` の 24 のキーごとに、主音の分だけ回した型とのピアソンの相関を求め、相関の大きい順に安定に並べる。 同じ相関なら `ALL` の順になる

定数は `karaoke_tuning.rs` に置く: `KEY_WINDOW_SAMPLES` 8192、`KEY_HOP_SAMPLES` 2048、`KEY_LOWEST_NOTE` 40、`KEY_HIGHEST_NOTE` 87、`KEY_LEVEL_GATE_RATIO` 0.01、`KEY_BAND_FLOOR_RATIO` 1e-5、`KEY_CONTRAST_MIN` 0.17、`KEY_MAJOR_PROFILE`、`KEY_MINOR_PROFILE`。

**テストの伴奏:** 20 秒、120 BPM、12 kHz、打楽器なし。 主音の番号を `t` (0〜11) とし、和音は `48 + t` に次を足した MIDI ノート番号で、小節ごとに繰り返す。 長調 `[0,4,7]`・`[5,9,0]`・`[7,11,2]`・`[0,4,7]`、短調 `[0,3,7]`・`[5,8,0]`・`[7,10,2]`・`[0,3,7]`。 期待するキーは、`t` と長調・短調から `MusicalKey::new` で作る。

- [ ] **Step 1:** テストを先に書く
  - Q1: 24 のキーすべてで 1 位が正しい
  - Q2: 24 のキーすべてで、3 つが互いに違い、相関が大きい順で、平行調 (長調は主音 +9 の短調、短調は主音 +3 の長調) が 2 位か 3 位
  - Q3: 倍音 8 の 24 のキーで 1 位が正しい。 打楽器あり・`chord_gain` 3.0 の 24 のキーで 1 位が正しい。 C と B の長調・短調を、音量 2^-12 倍と、最大の絶対値が 1.0 になる倍率にしても 1 位が正しい。 同じ 4 つを 8000・44100・48000 Hz で作っても 1 位が正しい
  - Q4: 音高を −0.25 と +0.25 ずらした 24 のキーで 1 位が正しい
  - Q5: 次が `Some(Undetectable)`。 無音 20 秒、長さ 0、`vox_testkit::noise` の雑音 (種 1〜5、10 秒と 60 秒)、同じ雑音に `p = 0.98·p + 0.02·x` の低域通過を掛けたもの (10 秒)、C 長調の伴奏の先頭 119999 サンプル。 先頭 120000 サンプルなら `Detected` で 1 位が C 長調
  - Q6: 進捗が 0.0 以上 1.0 以下で減らず、最後が 1.0。 最初からのキャンセルと、進捗 0.3・0.8 を超えた後のキャンセルで `None`。 rayon の 1 本と 4 本のプールで `to_bits` まで同じ
  - Review Focus: 有限でないサンプルと直流 0.1 を混ぜても 1 位が同じ。 前後に無音を 30 秒ずつ付けても 3 つのキーが同じ。 44.1 kHz と 48 kHz で、一定の値 (0.001 と 0.1) だけの音は、10〜13 秒の間の 32 通りの長さと 20 秒で `Undetectable`、前後に無音 30 秒と全体に直流 0.0003・0.1 を付けた曲は 3 つのキーが直流なしと同じ。 サンプルレート 7999 と 384001 で panic
  - 内部: 山の周波数の補間 (12 kHz、440 Hz と、440 Hz の −49・+49 セントの正弦が、どれもノート 69 に入る)。 範囲の端 (ノート 40 と 87 は入り、39 と 88 は入らない)。 基準の両側 (平均した 12 の値を直接渡す関数で、標準偏差 ÷ 平均が 0.17 の少し上と少し下)。 相関が同じとき `ALL` の順 (12 のうち 1 つの音名だけ大きい値などで、順位が 2 回とも同じになること)
- [ ] **Step 2:** 失敗を確かめてから実装し、通す。 24 のキーを回すテストは、1 件 5 秒を超えるなら分ける
- [ ] **Step 3:** `cargo test -p vox-analysis`、clippy、fmt を通し、`feat: カラオケからキーを判定する` でコミットする

### Task 3: 文書

**Files:** Modify `docs/adr/0044-karaoke-analysis-method.md`、`docs/tech-spec.md`、`docs/glossary.md`、design doc の `### 判定と探索の数値` の表

- [ ] **Step 1:** ADR 0044 に、キーの手法、選択肢、試作で外れた方法 (粗い音名の和と一般的な型の組では、手元の 2 曲で 5 度上に外れた。 原因は特定できていない)、判定できない場合を書き足す。 題と冒頭がテンポだけを指す所は、キーも含むと分かるように直す
- [ ] **Step 2:** `docs/tech-spec.md`: 解析アルゴリズムの表にキーの判定の行を加え、節の本文に、入出力、手法、判定できない場合、限界 (転調は扱わず曲全体で 1 つ。 相関の差が小さい曲があり、上位 3 つから選び直す。 音域の下端の選び方で外れる曲がある)、測ったものと測っていないものを書く
- [ ] **Step 3:** `docs/glossary.md`: キーの判定 (`analyze_key`)、判定の結果 (`KeyAnalysis`)、キーの候補 (`KeyCandidate`)
- [ ] **Step 4:** design doc の表に、半音の範囲 (`KEY_LOWEST_NOTE`・`KEY_HIGHEST_NOTE`)、無音の時間 (`KEY_LEVEL_GATE_RATIO`)、偏りの下限 (`KEY_CONTRAST_MIN`) の行を、記録の測定を根拠として加える。 変えてよいのはこの表だけ
- [ ] **Step 5:** `pwsh scripts/check-adr.ps1` の最後が `True` であること、相対リンクが実在することを確かめ、`docs: カラオケのキーの判定の手法を記録する` でコミットする
