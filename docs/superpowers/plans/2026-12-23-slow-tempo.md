# 遅い曲のテンポの判定 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** カラオケのテンポの判定で、選んだ速さの半分の点数が 8 割以上なら半分に直し、遅い曲が 2 倍に判定されることを減らす (#315)。

**Architecture:** 粗い速さを選ぶときに、半分の速さの点数との比を求めて `BeatFit` に持たせる。 `find_sections` は、区切りを探し終えて区切りが 1 つのときだけ、その比で半分に直すかを決め、直すなら 8 分音符の位置を求め直してから小節の頭を探す。

**Tech Stack:** Rust (vox-analysis)

**Spec:** [f167](../specs/2026-12-23-f167-slow-tempo.md)、[design doc](../specs/2026-12-23-slow-tempo-design.md)

## Global Constraints

- 点数は `S(f) = P(f) + P(2f) + 0.5·P(4f)` のまま。 選んだ速さの点数は最大のビンの値、半分の点数は半分のビンと前後 3 ビンずつの中の最大 (60 BPM を下回るビンも数える)
- 比が 0.8 以上 (ちょうどを含む) なら半分に直す。 直した BPM が 60 未満になるなら直さない (60 ちょうどは直す)。 判断は細かくした後の BPM で行い、直した BPM は細かくした後の速さのちょうど半分
- 規則を当てるのは、`divide` の後、`find_bar_start` の前、区切りが 1 つのときだけ。 曲全体・20 秒の窓・区切りの前後の当てはめは変えない
- 「判定できない」の条件、進み具合、キャンセルの確認の回数、公開の形、スレッドの数によらずビット単位で同じ結果は変えない
- 既存のテストの期待値を変えない。 変えないと成功しないときは、作業を止めて報告する (設計ステージに戻す)
- 0.8 と 3 ビンの値を動かさない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界は両側の値で確かめる
- 音源、曲名、ファイル名、個人のパスをリポジトリに入れない
- 次には触らない (別のセッションが作業中): `crates/vox-model/src/time_map/`、`crates/vox-render` の `time_plan.rs`・`time_render.rs`・`time_key.rs`、`crates/vox-core/tests/time_rendering_quality.rs`。 `docs/tech-spec.md` の「時間マップ」と「レンダリングとキャッシュ」、`docs/spec.md` の「タイミング補正の共通ルール」

## Review Focus

- 半分に直した曲の 8 分音符の位置: 元の位置は新しい 8 分音符の裏に当たりうる (H3 が曲の終わりまでの拍と小節の頭で確かめる)
- 区切った曲の遅い区間: 比が高くても 2 倍のまま (H4 が、前の区間の比が約 0.99 の曲で確かめる)
- 途中で速さが変わるが区切りが 1 つの曲: 規則が当たる (H4)
- 60 BPM のすぐ下: 直すと `TempoSections` の範囲を外れて panic するので直さない (H2)

## 実装計画で決めること

| 項目 | 決定 |
| --- | --- |
| 関数の分け方と比の受け渡し | `coarse_frequency` が比も返し、`BeatFit` の新しい欄 `half_ratio` に入れる。 `periodicity.rs` に、判断だけの `supports_half` と、直した当てはめを返す `halved` を置く。 `sections.rs` は `halved` を呼ぶだけにする |
| ビンの番号が奇数のとき | 切り上げる (`bin.div_ceil(2)`)。 設計のときの測定と同じ丸め方。 前後 3 ビンを見るので、切り下げとの差は幅の端だけに出る |
| H4 の比べ方 | 変更の前の実装で得た値を literal で持ち、1e-6 (BPM と秒) 以内で比べる。 ビット単位にしないのは、FFT の経路が CPU で変わるため |
| 具体値とテストの置き場所 | Task 1 のとおり。 H1・H2 は `periodicity.rs` の単体テスト、H3〜H5 は `crates/vox-analysis/tests/tempo.rs` |
| 抜粋を測るプログラム | リポジトリの外の使い捨ての Cargo プロジェクト。 12 kHz モノラルに直した音を標準入力から読み、公開の `analyze_tempo` を、曲全体と、40 秒ずつ 20 秒おきの抜粋に当てる。 変更の前 (main) と後 (worktree) のクレートをそれぞれ参照する 2 つを作り、結果を抜粋ごとに比べる。 オーケストレーターが実行する |

---

### Task 1: 半分の速さの確認

**Files:**
- Modify: `crates/vox-analysis/src/tempo/tuning.rs`、`periodicity.rs`、`sections.rs`
- Modify: `crates/vox-analysis/src/tempo/downbeat.rs` (テストの `BeatFit` の組み立てに欄を足すだけ)
- Test: `crates/vox-analysis/src/tempo/periodicity.rs` の `tests`、`crates/vox-analysis/tests/tempo.rs`

**Interfaces:**
- Produces:
  - `tuning.rs`: `pub(crate) const HALF_RATIO_MIN: f64 = 0.8;`、`pub(crate) const HALF_SEARCH_BINS: usize = 3;`
  - `periodicity.rs`: `BeatFit { .., pub(crate) half_ratio: f64 }`、`fn supports_half(half_ratio: f64, frequency: f64) -> bool` (非公開)、`pub(crate) fn halved(envelope: &OnsetEnvelope, range: Range<usize>, fit: &BeatFit) -> Option<BeatFit>` (直さないなら `None`。 `range` は `fit` を当てはめた範囲)

- [ ] **Step 1: 変更の前の値を記録する (H4)**

`tests/tempo.rs` に `the_sections_of_a_song_with_a_tempo_change_do_not_change_even_if_the_slow_section_is_doubled` を書く。 12 kHz、120 秒、最初 96 BPM、60 秒から 120 BPM、`hats` は `HatDivision::Quarters`。 変更の前の判定は、区切りが 2 つで約 192 BPM と約 120 BPM (前の区間だけの比は約 0.99)。 区切りの数、2 つ目の `start`、それぞれの `bpm` と `bar_start` を、変更の前の実装の値の literal と 1e-6 以内で比べる。 本番コードを変えないまま成功することを確かめる。

- [ ] **Step 2: スタブを置き、失敗するテストを書く**

`half_ratio` は 0.0、`supports_half` は `false`、`halved` は `None` を返すスタブを置く。

`periodicity.rs` の `tests`:

```rust
#[test]
fn the_half_is_supported_from_a_ratio_of_0_8_and_60_bpm() {
    let below = |value: f64| f64::from_bits(value.to_bits() - 1);
    for (ratio, frequency, expected) in [
        (0.8, 3.0, true),
        (below(0.8), 3.0, false),
        (0.9, 2.0, true),          // 120 BPM の半分は 60 ちょうど
        (0.9, below(2.0), false),
    ] {
        assert_eq!(supports_half(ratio, frequency), expected, "{ratio}, {frequency}");
    }
}
```

次の曲線は、山の高さが 1 つおきに `1 : h` のとき、比が `(2.5 + 0.5h) ÷ (2.5 × (1 + h))` になる (山が鋭く、成分の大きさがそろうため)。 `pulses(7500, 10, 周期, 高さ)` で作る。

- `a_strong_half_replaces_the_speed` (H1): 周期 80 フレーム、高さ `[4.0, 1.0]` (比は 0.84)。 `fit` の速さは 187.5 BPM、`half_ratio` は 0.84 ± 0.02。 `halved` は `Some` で、`frequency` は `fit.frequency` の半分とビット単位で同じ。 8 分音符の 1 つの時刻が、山の時刻 (フレーム 10 と 90) の格子に 2 ms 以内で乗る
- `a_weak_half_keeps_the_speed` (H1): 周期 80、高さ `[2.0, 1.0]` (比は 0.733)。 速さは 187.5 BPM、`half_ratio` は 0.733 ± 0.02、`halved` は `None`
- `a_half_below_60_bpm_is_not_used` (H2): 高さ `[4.0, 1.0]`。 周期 124 フレーム (約 120.97 BPM) は `Some` で約 60.48 BPM、周期 126 フレーム (約 119.05 BPM) は `half_ratio` が 0.8 以上でも `None`

`tests/tempo.rs` (どれも 12 kHz、`hats` は `HatDivision::Quarters`):

- `a_slow_song_chosen_at_double_speed_is_halved` (H3): 96 BPM、300 秒と、96 BPM、60 秒で `first_bar` 1.75・`lead_in` 真。 BPM は 96 の 0.2% 以内、すべての拍 (`beat_error`) と小節の頭 (`bar_error`) のずれが 20 ms 以内
- `a_song_with_a_short_tempo_change_is_halved_as_one_tempo` (H4): 60 秒、最初 96 BPM、45 秒から 120 BPM。 区切りは 1 つ。 BPM は 96.0 ± 0.1 (変更の前は 192.004)
- `the_halved_tempo_does_not_depend_on_the_number_of_threads` (H5): 96 BPM、60 秒。 スレッド 1 本と 4 本で結果が `==`、BPM は 96 の 0.2% 以内

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p vox-analysis tempo`
Expected: Step 2 のテストがアサーションで失敗し (期待が `false` か `None` だけのものを除く)、Step 1 のテストと既存のテストは成功する。

- [ ] **Step 4: 実装する**

- `tuning.rs`: 2 つの定数を、design doc (`2026-12-23-slow-tempo-design.md`) の `### 数値` を根拠として示すコメントとともに置く。 冒頭のコメントに、この 2 つの出典が別の design doc であること、遅い曲を含む 7 曲で決めたことを加える
- `periodicity.rs`: `coarse_frequency` で、最大のビン `d` に対し、`d.div_ceil(2)` と前後 `HALF_SEARCH_BINS` ビンの点数の最大を、`d` の点数で割る。 点数の式は 1 か所にまとめる。 `halved` は、`supports_half` が真のとき、速さを半分にし、8 分音符の位置とそろい方 (`coherence`) を、`fit_periodicity` と同じ計算で直した速さから求める (平均を引く処理と計算を 2 回書かない)。 `salience` と `half_ratio` は元の値のままとする
- `sections.rs`: `find_sections` で、`divide` の後、`spans` が 1 つだけなら `halved` を当てる。 キャンセルの確認は増やさない。 `find_sections` の説明に規則を当てる場所と理由を書く
- `tests/tempo.rs` の `assert_slow_tempo` の説明を実装に合わせる (半分に直す規則があり、比が 0.8 に届かない曲では 2 倍が残ること)

- [ ] **Step 5: 成功を確かめる**

Run: `cargo test -p vox-analysis`
Expected: すべて成功し、既存の期待値は変わっていない。

- [ ] **Step 6: コミットする**

`cargo fmt --all -- --check` と `cargo clippy --workspace --all-targets -- -D warnings` に指摘がないことを確かめ、`feat: 遅い曲のテンポが 2 倍に判定されることを減らす (#315)` でコミットする。

### Task 2: 文書を合わせる

オーケストレーターの測定 (下の「測定」) が合格した後に行う。

**Files:**
- Modify: `docs/spec.md` (`## 自動解析`)、`docs/tech-spec.md` (`## 解析アルゴリズム`)、`docs/adr/0044-karaoke-analysis-method.md`

**Interfaces:**
- Consumes: 測定の記録 `docs/thoughts/2026-12-23-slow-tempo-measurement.md` (数字はここから写す)

- [ ] **Step 1: feature doc の `### 文書` の、`docs/spec.md`・`docs/tech-spec.md`・ADR 0044 の項目のとおりに直す**

100 BPM 以下の曲の制限がすでに `docs/spec.md` に書かれていれば、その文にまとめる。 ADR 0044 は本文を書き換えず、末尾に `## 追記 (2026-12-23、f167)` を置く。 却下した案 G の比 `P(f/2) ÷ P(f)` と、今回の比 `S(f/2) ÷ S(f)` が別であることを書く。

- [ ] **Step 2: 検査してコミットする**

Run: `pwsh scripts/check-adr.ps1`
Expected: 合格する。

`docs: 遅い曲のテンポの判定の説明を実装に合わせる (#315)` でコミットする。

## 測定 (H6、オーケストレーター)

Task 1 のレビューの後に行う。 7 曲の全体と抜粋 67 か所を、変更の前後で測り、`docs/thoughts/2026-12-23-slow-tempo-measurement.md` に、曲ごとの判定と区切りの数、抜粋の正しい数、抜粋ごとの前後の比較 (新しく誤った数) を書いてコミットする。 「正しい」は、正しい BPM との差が 0.2% 以内。

合格の条件: 7 曲すべてが正しく、区切りが 1 つで、抜粋の 63 か所以上が正しく、変更の前に正しかった曲と抜粋に新しく誤ったものがない。 満たさなければ、値を動かさず設計ステージに戻す。
