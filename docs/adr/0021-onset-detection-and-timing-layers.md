# 0021: 発音検出を Phase 2 に前倒しし、タイミングの層を Phase 2 で型と保存形式に入れる

- 日付: 2026-12-11
- 対象クレート: なし
- 状態: 採用

## 背景

[docs/tech-spec.md](../tech-spec.md) と CLAUDE.md の Phase 表は、発音検出を Phase 3 (タイミング編集) に置き、クオンタイズ層を Phase 3 に置いていた。 `Note` のタイミングの層 (`TimingLayers`: `base`、`quantize`、`original`、`manual`) の型と保存形式をいつ入れるかは書いていなかった。 Phase 2 (ピッチ編集) の音符分割は、F0・有声確率・エネルギーを使う。 [docs/tech-spec.md](../tech-spec.md) は、内容を変えた場合に理由を `docs/adr/` に残すと定めるため、本 ADR に残す ([design doc](../superpowers/specs/2026-12-11-phase2-preparation-design.md) の `### 発音検出の前倒し`、`### タイミングの層`)。

## 選択肢

| 選択肢 | 内容 | 採否 |
| --- | --- | --- |
| A. Phase 2 は F0・有声確率・エネルギーだけで分割し、Phase 3 で発音検出を加えて再解析する | tech-spec のとおり | 採らない |
| B. 発音検出を Phase 2 に前倒しし、音符分割の内部でだけ使う | 発音位置の表示・修正とタイミング編集は Phase 3 のまま | 採る |
| C. タイミングの層の型と保存形式を、クオンタイズ層とともに Phase 3 で入れる | tech-spec が Phase 3 に置くクオンタイズ層に合わせる | 採らない |
| D. タイミングの層を Phase 2 で型と保存形式に入れ、`base` だけを使う | `quantize`・`original`・`manual` は Phase 2 では常に空とする | 採る |

## 決定

B と D を採る。

- 発音検出 (`onset`) を Phase 2 で作り、音符分割の内部でだけ使う。 発音位置の表示・修正と、タイミング編集 (開始位置と長さの変更、時間伸縮、クオンタイズ) は Phase 3 のままとする。
- CLAUDE.md の `## リリース段階` の Phase 表の Phase 2 の行に「音符分割に使う発音検出」を加え、Phase 3 の行の「BPM・拍・発音位置の解析」を「BPM・拍の解析、発音位置の表示と修正」にする。 `現在の Phase：1` は変えない。
- `Note` のタイミングの層は、Phase 2 で型と保存形式に入れる。 Phase 2 では解析値 (`base`) だけを使い、`quantize`・`original`・`manual` は常に空とする。 Phase 3 以降でそれぞれを埋める。

## 理由

- A は、同じ音高が続く音符が F0 と有声確率とエネルギーだけでは 1 つの長い音符になる。 Phase 3 で発音検出を加えて再解析しても、手動値を持つ音符がある区間は再分割しない ([docs/tech-spec.md](../tech-spec.md) の `### 音符（Note）`) ため、Phase 2 で手を入れた区間は恩恵を受けられない。
- 層の型と保存形式を Phase 2 の版 2 に入れると、保存形式の移行を Phase 2 と Phase 3 の 2 回にせず、Phase 2 の 1 回で済ませられる。

## 影響と扱い

- Phase 3 で層を埋めるときに保存形式の版を上げるかは、その時点の設計で決める。 Phase 2 の版 2 は、空の層を読み書きできる形にしておく ([ADR 0018](0018-phrase-structural-sharing.md) の版 2)。
- 実装は Phase 2 の該当 feature で行う。 Phase 2 準備 (f013〜f018) では実装しない。

## 追記 (2026-12-12)

Phase 2 round 1 (解析と表示) の設計 ([design doc](../superpowers/specs/2026-12-12-phase2-analysis-display-design.md)、[ADR 0027](0027-phase2-round1-analysis-model-and-worker-pool.md)) で、タイミングの層の扱いを次のとおり具体化した。 上の決定は変えない。

- `quantize`・`original` の層の型は、それぞれの補正を設計するとき (Phase 3 以降) に加える。 round 1 の `TimingLayers` は `base` と `manual` だけを持つ。
- round 1 は、保存形式 (版 2) に `quantize`・`original` の鍵だけを常に `null` で置く。 読むときに `null` 以外なら不正とする。 `auto`・`curve_override` の鍵も同じ扱いとする。
