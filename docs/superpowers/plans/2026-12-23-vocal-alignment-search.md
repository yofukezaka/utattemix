# 歌い出しの合う位置の計算 実装計画 (Issue #255 / f127)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** カラオケの発音の強さの曲線と、ボーカルの始まりの時刻の列から、合う位置とほかの候補を求める純粋な関数 `search_alignment` を vox-analysis に作る。

**Architecture:** 曲線の平方根をガウス窓でならし、平均 0・標準偏差 1 にする。 始まりの列を 4 ms ずつずらしながら、2 種類の始まりでの曲線の平均の和を求め、山を放物線で細かくする。 山の得点を始まりの数で割り引いた合い具合で、合う・合わないを決める。

**Tech Stack:** Rust、vox-model (`Seconds`)。 新しい依存は加えない。

**Spec:** [f127](../specs/2026-12-22-f127-vocal-alignment-calc.md)、[design doc](../specs/2026-12-22-phase3-tempo-key-offset-design.md) (`### 判定と探索の数値`)。 測定の記録は [vocal-alignment-search](../../thoughts/2026-12-23-vocal-alignment-search.md) と [vocal-alignment-threshold](../../thoughts/2026-12-22-vocal-alignment-threshold.md)

## Global Constraints

- 識別子は英語、コメント・文書は日本語。 新しい依存を加えない。 vox-testkit は `[dev-dependencies]` にだけ入れる
- design doc の値をそのまま使う: ならしの標準偏差 12 ms、合い具合の基準 4.5 (ちょうどなら合う)、音符の始まり 20 個以上、ほかの候補は最大 2 つで間隔 60 ms 以上、探す範囲は前後 300 ms (端を含む)、動かす最小のずれ 30 ms (ちょうどなら動かす)
- f128 が変えてよい値 (ならし、基準、始まりの数、候補の数と間隔、ずらす間隔) は `karaoke_tuning.rs` に根拠のコメントつきで集める。 合意要件で決めた 300 ms と 30 ms は、測定で変えないと分かるように `alignment.rs` に置く
- ずれの符号は、ボーカルを後ろへ動かす向きを正とする。 返す値は丸めない
- トラックやセッションを知らない純粋な関数とする。 並列・進捗・キャンセルは持たない (1 曲で数 ms)
- テストの期待値は literal で書き、本番の関数で計算しない。 境界は両側の値で確かめる。 テスト 1 件を 5 秒以内、合計を 20 秒以内に収める
- 今ある解析の結果を変えない。 アプリからは呼ばない。 保存形式も変えない。 曲名・ファイル名・個人のパスを書かない

## Review Focus

1. 有限でない時刻を含む始まりの列: 曲の外として扱い、panic しない (Task 1)
2. 得点が同じ値で続く平らな所: 両側で下がる場合だけ山とし、上がり続ける途中の平らな所は山にしない (Task 1)
3. 範囲を狭めたとき: 範囲の中の山の位置と合い具合が、広い範囲で探したときと同じ (Task 1)
4. 始まりの列が時刻の順でない、同じ時刻を含む: 順に並べたものと同じ結果になる (Task 1)
5. 幅が 0 の範囲: panic せず、結果を返す (Task 1)

## 実装計画で決めること への答え

| 項目 | 答え |
| --- | --- |
| ずらす間隔 | 4 ms (曲線のフレームの間隔と同じ)。 0 を含む 4 ms の倍数の位置で得点を求める。 範囲を狭めても山の決まり方が変わらないように、渡された範囲と前後 300 ms を合わせた範囲と、その外側の 1〜2 点で求めてから、範囲で絞る |
| 山の位置を細かくする方法 | 両隣より高い点は、3 点の放物線の頂点とする。 同じ得点が続く所は、その両側がどちらも低いときだけ、真ん中を山とする。 細かくした位置が範囲 (端を含む) の外なら山としない。 山の得点は、細かくした位置で求め直した値とする |
| 曲線の時刻と値 | フレームの時刻は `OnsetEnvelope::time_of`。 フレームの間は直線で補う。 最初のフレームより前と、最後のフレームより後は 0 |
| ならし | 標準偏差 3 フレームのガウス窓。 前後 12 フレーム (標準偏差の 4 倍) で打ち切り、曲の端は、ある分の重みの和で割る |
| 理由を確かめる順番 | 音符の始まりが足りない → 有声の区間の始まりがない → 曲線に変化がない → 山がない → 合い具合が足りない |
| 同じ合い具合の山の順 | ずれの大きさが小さい方、それも同じなら前へ動かす方を先にする |
| 名前、具体値、置き場所 | Task 1 のとおり。 公開の API のテストは `crates/vox-analysis/tests/alignment.rs`、内部の関数のテストは `src/alignment.rs` の中 |

---

### Task 1: 合う位置の計算

**Files:** Create `crates/vox-analysis/src/alignment.rs`、`crates/vox-analysis/tests/alignment.rs`。 Modify `lib.rs`・`karaoke_tuning.rs`・`Cargo.toml` (`description`)

**Interfaces:**

- Consumes: `OnsetEnvelope` (`values`、`time_of`、`FRAME_SECONDS`、テスト用の `from_values`)、`vox_model::Seconds`、vox-testkit の `accompaniment`
- Produces (vox-analysis から公開する):

```rust
/// ボーカルを動かせる範囲 (秒)。 両端を含む。 後ろへ動かす向きが正。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShiftRange { pub earliest: Seconds, pub latest: Seconds }
impl ShiftRange { /** 前後 300 ms。 */ pub const FULL: ShiftRange; }

/// 得点の山。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignmentPeak { /** ボーカルを動かす量。 */ pub shift: Seconds, /** 合い具合。 */ pub fit: f64 }

#[derive(Debug, Clone, PartialEq)]
pub enum AlignmentSearch {
    /// 合う位置があった。 `others` は合い具合の高い順に最大 2 つ。
    Found { best: AlignmentPeak, others: Vec<AlignmentPeak> },
    /// 合う位置がない。
    NotFound(NoAlignment),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NoAlignment {
    TooFewNotes,
    NoVoicedStart,
    FlatEnvelope,
    NoPeak,
    /// 最も高い山の合い具合が基準に満たない。
    LowFit(AlignmentPeak),
}

/// 始まりの時刻は、カラオケの元音源時刻に直した秒。 範囲の端が有限でないか、`earliest` が `latest` より後なら panic。
pub fn search_alignment(envelope: &OnsetEnvelope, note_starts: &[Seconds], voiced_starts: &[Seconds], range: ShiftRange) -> AlignmentSearch;

/// 動かすべきずれか。 丸める前の大きさが 30 ms 以上なら真。
pub fn is_worth_moving(shift: Seconds) -> bool;
```

**計算:** 得点 `S(d) = (Σ z(n + d)) / 音符の数 + (Σ z(v + d)) / 有声の区間の数`。 合い具合 `S / √(1/音符の数 + 1/有声の区間の数)`。 数は渡した列の長さで、曲の外に出たものも含む。 和が列の順で変わらないように、時刻を `total_cmp` で並べ替えてから足す。 「曲線に変化がない」は、曲線が空か、ならした曲線の標準偏差が 0 のとき。 ほかの候補は、合い具合が基準以上の山を高い順に見て、最良の位置とも、すでに選んだ候補とも 60 ms 以上離れたものを取る。

**定数 (`karaoke_tuning.rs`):** `ALIGN_SMOOTHING_FRAMES` 3.0 (標準偏差 12 ms)、`ALIGN_STEP_SECONDS` 0.004、`ALIGN_FIT_MIN` 4.5、`ALIGN_MIN_NOTES` 20、`ALIGN_MAX_OTHERS` 2、`ALIGN_MIN_SEPARATION_SECONDS` 0.060。

**テストの伴奏:** `AccompanimentSpec::new(12000, 30.0, 80.0)` (拍の間隔 0.75 秒。 前後 300 ms の中に、正しい拍は 1 つだけ入る)。 音符の始まりは返された拍の時刻のすべて、有声の区間の始まりは小節の頭の時刻のすべて。

- [ ] **Step 1:** テストを先に書く
  - L1: 始まりの列を −0.290・−0.100・0・+0.100・+0.290 秒ずらすと、最良の位置が、その符号を逆にした値から 10 ms 以内
  - L2: 音符と有声の始まりに、振れ幅 ±40 ms の種つきの乱数 (`vox_testkit::noise`) を足すと、足した値の平均の符号を逆にした値から 30 ms 以内。 種 3 通り
  - L3: 合う位置が +0.100 のとき、範囲の上端が 0.110 なら見つかり、0.090 なら 0.090 を超える位置を返さない (理由つきの「ない」でも、別の山でもよい)。 範囲を ±0.300 と、合う位置を含む狭い範囲にしたときで、最良の位置と合い具合が同じ
  - L4: `is_worth_moving` が 0.030・−0.030 で真、0.0299999・−0.0299999・0.0 で偽
  - L5 (公開の口): 伴奏と無関係な始まり (0〜30 秒の一様な乱数。 音符 40 個、有声 10 個、種 5 通り) が `LowFit` か `NoPeak`。 無音の曲線が `FlatEnvelope`。 音符だけ・有声だけが空の場合の理由
  - L5 (内部): 手で作った曲線で、範囲の端へ向かって上がり続ける場合が `NoPeak`。 合い具合の式: 音符 20 個・有声 5 個なら得点 2.25 がちょうど 4.5。 基準ちょうどは合い、わずかに小さいと `LowFit` でその山を持つ。 始まりの半分を曲の外に出すと、数は減らず、得点がその分だけ下がる
  - L6: 音符 20 個なら探し、19 個なら `TooFewNotes`。 長さ 0 の曲線、空の列、すべて曲の外の列で panic しない
  - L7 (内部。 山の列から候補を選ぶ関数に直接渡す): 間隔 0.060 ちょうどは入り、0.0599 は入らない。 基準ちょうどは入り、わずかに小さいと入らない。 条件に合う山が 0・1・2・3 個のとき、返る数が 0・1・2・2。 順は合い具合の高い順。 最良とは離れていても、選んだ候補に近すぎる山は入らない
  - L8: 2 回呼んで `to_bits` まで同じ
  - Review Focus の 1〜5
- [ ] **Step 2:** 失敗を確かめてから実装し、通す
- [ ] **Step 3:** `cargo test -p vox-analysis`、clippy、fmt を通し、`feat: 歌い出しの合う位置を計算する` でコミットする

### Task 2: 文書

**Files:** Modify `docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1:** `docs/tech-spec.md` の解析アルゴリズムの表に、歌い出しの位置の行を加える。 節の本文に、入出力、得点と合い具合、山の決め方、「合う位置がない」の理由、動かすかどうかの判断、限界、測ったものを書く
- [ ] **Step 2:** `docs/glossary.md`: 歌い出しの位置の探索 (`search_alignment`)、得点と合い具合 (`AlignmentPeak::fit`)、合う位置がない (`NoAlignment`)、候補 (`AlignmentSearch::Found` の `others`)、動かせる範囲 (`ShiftRange`)
- [ ] **Step 3:** 相対リンクが実在することを確かめ、`docs: 歌い出しの位置の計算の手法を記録する` でコミットする
