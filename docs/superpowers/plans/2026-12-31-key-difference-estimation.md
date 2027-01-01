# キーの差の推定の計算 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 2 つの歌の音符の高さと長さから何半音違うかを推定する計算と、手元の曲で当たり方を測る道具を作る (Issue #494、f230)。

**Architecture:** vox-analysis に、音符の列だけを受け取る純粋な関数を 1 つのモジュール `transpose.rs` で足す。 1 セント刻みの輪の分布を作り、中心化して長さ 1 にそろえ、ずらしながら内積を取る。 vox-core には、2 つの音声を解析してこの関数に渡し、結果を標準出力に出す測定の道具だけを足す。

**Tech Stack:** Rust、既存の vox-analysis / vox-core / vox-testkit。 依存ライブラリは足さない。

**Spec:** `docs/superpowers/specs/2026-12-29-f230-key-difference-estimation.md` (f230) と `docs/superpowers/specs/2026-12-29-key-difference-design.md`

## Global Constraints

- 移調量 = 自分の歌 − お手本。 −24〜＋24 の整数
- 下限の音符の数 20 個。 ガウス窓の標準偏差 25 セント。 半音の前後 50 セント以内 (両端を含む)。 自信の条件は、点数の差 0.10 以上、かつ、答えと中央値の差との離れ方 400 セント以下 (どちらもちょうどを含む)
- 数値は `transpose.rs` の先頭に名前つきの定数で置く (測定で直すことがある)
- 同じ入力からはいつも同じ結果を返す。 音符を渡す順は結果をビット単位で変えない。 並列の和は使わない
- 進み具合とキャンセルは持たない。 アプリからは呼ばない (f231 で呼ぶ)
- 道具の出力と誤りの文に、ファイル名・パス・渡された引数の文字列を入れない。 入力を変えず、ファイルを作らない
- コードの名前は英語、コメントと文書は日本語。 曲名、人の名前、個人のパスをコミットに入れない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コミットメッセージは `<種別>: <日本語の要約> (#494)`

## 実装計画で決めること (f230) への答え

| 項目 | 決めたこと |
| --- | --- |
| 分布の刻み | 1 セント (1200 個)。 高さは最も近いセントに丸めて 1 周に畳む。 半音の境 (50 セント) が刻みにちょうど乗る |
| 相関係数の計算 | 分布から平均を引き、二乗和の平方根で割って長さ 1 にし、内積を取る。 平均を引いた後の二乗和が、引く前の二乗和の 1e-12 倍以下なら平らとみなし、すべて 0 の列にする (相関は 0) |
| 同点 | 点数の差が 1e-9 以下なら同点。 中央値の差との離れ方は、差が 1e-6 セント以下なら同じ。 点数の差の下限 0.10 にも 1e-9 の余裕を付ける |
| 重み付きの中央値 | 高さの順に長さを足し、全体の半分をはじめて超えた音符の高さ。 ちょうど半分 (全体の 1e-9 倍以内) で止まったら、その音符と次の音符の高さの平均。 長さがすべて同じなら、普通の中央値と同じになる |
| 使えない音符 | 高さか長さが有限でない音符と、長さが 0 以下の音符は、数える前に除く |
| 順によらないこと | 除いた後、高さ、長さの順に `f64::total_cmp` で並べてから計算する。 長さは、その歌の最長で割ってから足す (大きな値であふれないため) |
| 型と、上位のずれを渡す方法 | 下の Task 1 の Interfaces。 `align_songs` と同じく `_with_details` の関数を分ける |
| 道具の名前、引数、表示 | `measure_transpose <お手本にする歌声> <自分の歌>`。 表示は Task 2 |
| 検証項目の具体値 | 各タスクのテスト |

## Review Focus

- 1 つの高さだけを繰り返す歌 (語りに近い歌) → 落ちずに、その高さの差を返す (Task 1 の `a_single_pitch_song_...`)
- 解析が壊れた値 (NaN、無限大、長さ 0) を渡した → その音符だけを無視する (Task 1 の `unusable_notes_...`)
- 極端に長い音符や大きな長さの値 → 無限大や NaN にならない (Task 1 の `huge_lengths_...`)
- 無音の音声を道具に渡した → 失敗せず、0 個と「推定できない」を出す (Task 2)
- 2 つの歌のサンプルレートやチャンネル数が違う → 長さを秒で比べる (Task 2)

---

### Task 1: 推定の計算 (vox-analysis)

**Files:**
- Create: `crates/vox-analysis/src/transpose.rs` (テストは同じファイルの `mod tests`)
- Modify: `crates/vox-analysis/src/lib.rs` (mod、公開、先頭の説明に「2 つの歌のキーの差」を足す)

**Interfaces:**
- Consumes: `vox_model::Cents`
- Produces (すべて `vox_analysis` から公開):

```rust
/// 推定に使う音符 1 つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransposeNote { pub center: Cents, pub seconds: f64 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransposeEstimate {
    Estimated { semitones: i32, confident: bool },
    TooFewNotes,
}

/// 半音のずれの候補 1 つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransposeCandidate {
    pub semitones: i32,
    pub score: f64,
    /// 点数になったずれと semitones × 100 の差 (−50〜50)。 同点 (1e-9 以内) なら 0 に近いほう、負のほう
    pub offset_cents: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TransposeDetails {
    pub estimate: TransposeEstimate,
    /// 良い順の 12 個。 推定できないときは空
    pub candidates: Vec<TransposeCandidate>,
    /// 重み付きの中央値の差 (自分の歌 − お手本)。 推定できないときは None
    pub median_difference: Option<Cents>,
}

pub fn estimate_transpose_semitones(reference: &[TransposeNote], own: &[TransposeNote]) -> TransposeEstimate;
pub fn estimate_transpose_semitones_with_details(reference: &[TransposeNote], own: &[TransposeNote]) -> TransposeDetails;
```

- 内部の関数 (テストが直接呼ぶ): `fn nearest_octave(class: i32, difference: f64) -> i32` (class は 0〜11)、`fn best_candidate(candidates: &[TransposeCandidate], difference: f64) -> Option<usize>`、`fn is_confident(margin: f64, distance: f64) -> bool`、`fn weighted_median(notes: &[TransposeNote]) -> f64` (並べ替え済みの列)

候補の並びは、残りから `best_candidate` で 1 つずつ取り出して作る (余裕つきの比較は並べ替えの比較関数にできないため)。 `best_candidate` は、最大の点数から 1e-9 以内 → 離れ方の最小から 1e-6 以内 → 絶対値が最小 → 負、の順に絞る。

テストの共通の旋律 (`melody()`)。 長さはすべて 0.5 秒、高さは 6000 に次を足したもの (24 個)。

```rust
const STEPS: [f64; 24] = [
    0.0, 200.0, 400.0, 400.0, 200.0, 0.0, 700.0, 700.0, 900.0, 700.0, 400.0, 200.0,
    0.0, 0.0, 200.0, 400.0, 500.0, 400.0, 200.0, 0.0, -500.0, -300.0, 0.0, 0.0,
];
```

`shifted(cents)` は、旋律のすべての高さに `cents` を足した列とする。

- [ ] **Step 1: 失敗するテストを書く** (お手本は、断りがなければ `melody()`)

| テスト (検証項目) | 確かめること |
| --- | --- |
| `the_estimate_is_own_minus_reference` (T1) | ずらした量 → 答え (どれも `confident: true`): −1200→−12、−300→−3、−100→−1、0→0、100→1、300→3、700→7、1200→12 |
| `the_estimate_stays_in_the_range` (T2) | −2400→−24 と 2400→24 は自信あり。 2500→13、−2500→−13、3000→18、−3000→−18 は自信なし |
| `the_nearest_semitone_is_chosen` (T3) | 49→0、50→0、51→1、−49→0、−50→0、−51→−1、149→1、150→1、151→2、−149→−1、−150→−1、−151→−2 |
| `the_offset_is_the_distance_from_the_semitone` | 330 の 1 位は semitones 3、offset 30。 −330 は −3、−30 |
| `a_shift_near_the_middle_of_two_semitones_is_not_confident` (T6) | 0 と 20 と −20 は自信あり、45 と −45 は値 0 で自信なし。 2 位は隣の半音 (45 では 1、−45 では −1) |
| `longer_notes_weigh_more` (T4) | 自分の歌 = 0 ずらし (0.1 秒ずつ) + 300 ずらし (1.0 秒ずつ) → 3。 長さを入れ替える → 0 |
| `the_order_of_the_notes_does_not_matter` (T4) | お手本と自分の歌 (330 ずらし、長さは 0.1〜の不ぞろい) を逆順と 7 つ回した順で渡しても、`TransposeDetails` が `==`。 2 回呼んでも `==` |
| `equal_scores_are_decided_by_the_fixed_order` (T4) | 6000 から 100 刻みの 24 個 (同じ長さ) どうし: 0→0、300→3、−300→−3、250→2、−250→−2。 どれも自信なし |
| `equal_candidates_follow_the_median_then_zero_then_negative` (T4) | `best_candidate`: 点数が同じ 5 と 2、差 200 → 2。 同じ −1 と 3、差 100 → −1。 同じ −3 と 3、差 0 → −3 (並びを逆にしても同じ)。 点数の差 2e-9 なら高いほう、0.5e-9 なら同点 |
| `the_octave_nearest_to_the_medians_is_chosen` (T2、T4) | `nearest_octave`: (6, 0)→−6、(0, 600)→0、(0, −600)→0、(0, 601)→12、(0, 1800)→12、(0, −1800)→−12、(0, 9999)→24、(1, 2500)→13、(11, −100)→−1 |
| `flat_distributions_do_not_break_the_estimate` (T4) | 5 セント刻みの 240 個 (同じ長さ) を、両方、お手本だけ、自分の歌だけに使う。 点数はすべて 0.0、自信なし。 両方のときの答えは 0 |
| `too_few_notes_cannot_be_estimated` (T5) | 旋律の先頭 n 個と m 個: (20, 20) は推定できる。 (19, 20)、(20, 19)、(0, 20)、(20, 0)、(0, 0) は `TooFewNotes`、候補は空、中央値の差は `None` |
| `a_confident_estimate_needs_both_conditions` (T6) | `is_confident`: (0.10, 400.0) は真、(0.0999, 400.0) と (0.10, 400.1) は偽、(0.9 − 0.8, 0.0) は真 |
| `an_unclear_octave_is_not_confident` (T6) | 自分の歌は、旋律の 6000 以下の 9 個だけを 1200 上げたもの → 値 0、中央値の差 500.0、自信なし。 6200 以下の 14 個を 1200 上げたもの → 値 12、中央値の差 850.0、自信あり |
| `the_weighted_median_averages_at_exactly_half` | (高さ, 秒): (0,1)(100,1) → 50、(0,1)(100,1)(200,1) → 100、(0,1)(100,3) → 100、(0,2)(100,1)(300,1) → 50 |
| `unusable_notes_are_ignored` | 旋律 24 個に、高さ NaN・無限大、長さ NaN・無限大・0・−1 の音符を足しても、足さない結果と `==`。 使える 19 個にこれらを足しても `TooFewNotes` |
| `a_single_pitch_song_is_compared_by_its_pitch` | 6000 が 20 個と 6300 が 20 個 → 3 |
| `huge_lengths_stay_finite` | 長さをすべて 1e308 にした旋律と 300 ずらし → 3、点数はすべて有限 |

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-analysis transpose`
Expected: スタブに対して、上のテストが assert で落ちる

- [ ] **Step 3: 実装する**

`transpose.rs` に上の関数を書く。 窓は輪の上で ±250 セント (標準偏差の 10 倍) まで掛け、音符のある刻みだけから配る。 相関は 1200 通りのずれをすべて求め、12 の半音ごとに前後 50 の最大を取る (境の 50 は両隣で同じ値を読む)。

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p vox-analysis transpose` と `cargo clippy -p vox-analysis --all-targets -- -D warnings`、`cargo fmt --all -- --check`
Expected: すべて成功

- [ ] **Step 5: コミットする** — `feat: 2 つの歌の音符からキーの差を推定する計算を足す (#494)`

### Task 2: 測定の道具 (vox-core)

**Files:**
- Create: `crates/vox-core/src/dev/measure_transpose.rs`、`crates/vox-core/examples/measure_transpose.rs`
- Modify: `crates/vox-core/src/dev/mod.rs` (mod と先頭の一覧)、`docs/test-audio.md` (`### お手本の解析の測定のコマンド` の後に `### キーの差の測定のコマンド`)

**Interfaces:**
- Consumes: Task 1 の公開の型と `estimate_transpose_semitones_with_details`。 `vox_analysis::{analyze_reference_vocal, analyze_vocal, Pyin, AnalyzedNote}`。 `super::measure_analysis::{load_interleaved, unfinished, write_lines}`、`super::shift_vocal::NoProgress`、`crate::analyze_job::to_mono`
- Produces: `pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String>`

形は `measure_reference_vocal` にそろえる。 お手本はインターリーブのまま `analyze_reference_vocal`、自分の歌は `to_mono` してから `analyze_vocal` にかける。 秒は、音符の元音源での長さ (フレーム) ÷ その音声のサンプルレート。 引数がちょうど 2 つでなければ使い方の文 `使い方: measure_transpose <お手本にする歌声> <自分の歌>` を返す。

出力 (1 行 1 項目。 0 には符号を付けない):

```text
お手本の音符: 123 個
自分の歌の音符: 130 個
推定した移調量: -3 半音
自信: ある
1 位: -3 半音 (点数 0.912、端数 +12 セント)
2 位: +4 半音 (点数 0.701)
3 位: -10 半音 (点数 0.655)
中央値の差: -288.0 セント
```

推定できないときは、個数の 2 行に続けて `推定した移調量: 推定できない` の 1 行だけを出す。

- [ ] **Step 1: 失敗するテストを書く** (T7)

| テスト | 確かめること |
| --- | --- |
| `the_lines_follow_the_given_order_and_words` | 手で作った `TransposeDetails` と個数 (123、130) から、上の 8 行がそのまま出る。 値 0・端数 0・自信ない・中央値の差 0 では `0 半音`、`端数 0 セント`、`自信: ない`、`中央値の差: 0.0 セント` |
| `the_counts_are_shown_when_it_cannot_be_estimated` | `TooFewNotes` では 3 行だけ |
| `the_length_of_a_note_is_in_seconds` | 44100 Hz の 22050 フレームの音符と 48000 Hz の 24000 フレームの音符が、どちらも 0.5 秒になる |
| `the_command_estimates_from_two_files` | `vox_testkit::note_sequence` で作った 24 音 (Task 1 の旋律。 1 音 0.25 秒、間 0.05 秒) の WAV。 お手本はステレオ、自分の歌はモノラルで、サンプルレートが違い、300 セント低い → `お手本の音符: 24 個`、`自分の歌の音符: 24 個`、`推定した移調量: -3 半音`、`自信: ある`。 フォルダの中のファイルの名前と中身が前後で同じ。 出力に、特徴のあるフォルダ名とファイル名が出ない |
| `silent_files_are_reported_without_failing` | 無音の 2 つ → 0 個、0 個、推定できない |
| `errors_do_not_show_the_arguments` | 引数 0・1・3 個 → 使い方の文。 1 番目か 2 番目がないファイル → 何番目かを示し、パスを含まず、何も書かない |

- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-core --lib measure_transpose`
- [ ] **Step 3: 実装する** (`examples/measure_transpose.rs` は `examples/measure_reference_vocal.rs` と同じ形)
- [ ] **Step 4: `docs/test-audio.md` に節を足す** — 使い方 (`cargo run --release -p vox-core --example measure_transpose -- <お手本にする歌声> <自分の歌>`)、出力の各行の意味、お手本は原曲を蒸留版で分離した声 (`tech-spec.md` の「開発のときに分離を動かす手順」へのリンク) とすること、別に歌った声だけを使い、高さをずらして作った組は数えないこと、正しい値は測る前にユーザーが決めること、合否の正本は f230 の `### 合否`、結果は数値と所見だけを `docs/thoughts/` に書き曲は番号で呼ぶこと
- [ ] **Step 5: 通ることを確かめる** — Run: `cargo test -p vox-core --lib measure_transpose`、`cargo clippy -p vox-core --all-targets -- -D warnings`、`cargo fmt --all -- --check`、`cargo run -p vox-core --example measure_transpose` (使い方の文と終了コード 1)
- [ ] **Step 6: コミットする** — `feat: 手元の曲でキーの差の推定を測る道具を足す (#494)`

### Task 3: 文書と ADR

**Files:**
- Create: `docs/adr/0066-key-difference-estimation.md` (番号はマージの直前に確かめ直す)
- Modify: `docs/tech-spec.md` (616 行の表の行と、説明の項目)、`docs/glossary.md` (推定の関数。 測定の道具)

- [ ] **Step 1: tech-spec** — 表の「キー差の推定」を、音符の高さと長さで重み付けした 1 オクターブの分布の循環相関に直す。 ほかの解析の説明の項目と同じ形で、入力と結果、規則 1〜6、同点の決まり、自信の 2 つの条件、使えない音符、中央値の決まり、アプリからはまだ呼ばないこと (f231) を書く。 数値はコードの定数と同じにする
- [ ] **Step 2: glossary** — 「キーの差の推定」`estimate_transpose_semitones` (`TransposeEstimate`) と、「キーの差の測定のコマンド」`measure_transpose`。 移調量 (37 行) の意味は f231 が直すので変えない
- [ ] **Step 3: ADR** — `docs/adr/README.md` のテンプレートで、手法、数値 (初期値。 測定の後に確定)、採らなかった案 (音高のフレームの値で比べる。 原曲とカラオケの伴奏のキーを比べる。 12 個の音名だけに丸めてから比べる。 新しい AI モデル)、限界 (design doc の `## 限界`)。 決まっていない測定の結果を、測ったように書かない
- [ ] **Step 4: 確かめる** — Run: `pwsh scripts/check-adr.ps1`。 リンクが切れていないこと
- [ ] **Step 5: コミットする** — `docs: キーの差の推定の手法を書く (#494)`

### Task 4: 実際の曲では未測定であることの記録 (T8)

2027-01-01 に、ユーザーの決定で、手元の曲での測定を f231 (#495) へ移した (design doc の `### 2027-01-01 の変更`)。 本 Issue では実際の曲で測らない。

**Files:**
- Create: `docs/thoughts/2027-01-01-key-difference-unmeasured.md`
- Modify: `docs/adr/0066-key-difference-estimation.md`、`docs/tech-spec.md`、`docs/test-audio.md`

- [ ] **Step 1:** 記録に、実際の曲では未測定であること、f231 と f237 のどちらのマージよりも前に測ること、作った音符の列で分かっていること、測るときの手順を書く
- [ ] **Step 2:** ADR に、数値が実際の曲で確かめていない初期値であることと、測定を f231 が担当し、合格したら f231 がこの ADR を改めることを書く。 tech-spec と test-audio の測定の時期の記述も合わせる
- [ ] **Step 3:** リンクと `pwsh scripts/check-adr.ps1` を確かめ、コミットする
- [ ] **Step 4:** 完了の報告と PR の説明に、Step 1 の 2 つを書く
