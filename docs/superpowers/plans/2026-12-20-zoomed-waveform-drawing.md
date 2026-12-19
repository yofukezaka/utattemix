# 拡大した波形の描画で読む量を抑える Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 上段のタイムラインの波形を 1 px あたり 256 サンプル未満に拡大したとき、1 回の描画で 1 本のレーンの 1 チャンネルについて読むサンプルとブロックの数を、表示の列 1 つあたりの平均で 32 以下にする (Issue #186、f085)。 見た目は今と見分けがつかない (横 1 列以内のずれ)。

**Architecture:** 波形ピークに、32 サンプル (段 5) のブロックの段を 1 つだけ足す (`WaveformPeaks` の中に段 8 以上とは別に持つ)。 段 5 は、段 8 を作るのと同じ 1 回の走査で作り、段 8 は段 5 の 8 ブロックから求める (読み込みの進捗の式は変えない)。 描画で読むものは、新しい関数 `select_zoomed_source` で選ぶ: 1 px あたりのサンプル数 s が 32 以上 256 未満なら段 5、それ以外は今の `select_level` の結果のまま (s < 32 はサンプルを直接読む、s ≥ 256 は今の段)。 `select_level` は変えない。 前のフレームの結果は取っておかない (毎フレーム、表示の範囲だけを読む) ので、範囲が変わるフレームでも上限は同じに守られる。

**Tech Stack:** Rust (vox-core の `peaks.rs`、vox-app の `timeline.rs`)

**Spec:** docs/superpowers/specs/2026-12-17-f085-zoomed-waveform-drawing.md (design doc: docs/superpowers/specs/2026-12-17-code-review-followup-design.md の f085)

## Global Constraints

- 1 回の描画で 1 本のレーンの 1 チャンネルについて読むサンプルとブロックの数は、表示の列 1 つあたりの平均で 32 以下。 1 px あたりのサンプル数によらない。 表示の範囲が毎フレーム変わるとき (スクロール、拡大・縮小、開始位置のドラッグ、再生) も守る
- 足すデータのメモリは、1 つの音源につき、その `.pcm` の大きさの 8 分の 1 以下
- 比べるのは表示の中 (表示幅の左端の列から右端の列まで) の列。 表示の中で縦線を描く列 (x) の集合は今と同じ。 差は横 1 列以内のずれだけ (新しい列の (最小, 最大) が今の同じ列と ±1 列の範囲の和に収まり、逆も収まる。 隣の列には表示の外の列も含める)
- 1 px あたり 1 サンプル未満の拡大で、前のサンプルとつなぐ描き方は今と同じ。 1 px あたり 256 サンプル以上のときの描画 (段のブロックを読む経路) と段の選び方は変えない
- 色、線の太さ、最小の線の長さ、ステレオを上下に分ける描き方、開始位置補正による位置は変えない
- 既存のテストは期待値 (literal) を変えずに成功する (`peaks_tests.rs` の `select_level(48000, 188.0, 25) == PeakSource::Samples` などを含む)
- 新しい依存を加えない

## 実装計画で決めること への答え

- **読む量を抑える方法:** 段 5 (32 サンプル) のブロックの段を 1 つ足す。 列の結果は取っておかない
  - 読む量: s が 32 以上 256 未満では、列 1 つあたり約 s ÷ 32 < 8 ブロック (端で +1〜2)。 s が 32 未満ではサンプルを直接読み、列 1 つあたり約 s < 32 (範囲の端で +1)。 s ≥ 256 は今の段で約 1〜2
  - メモリ: 段 5 はチャンネルごとに 1 フレームあたり 8 バイト ÷ 32 = 0.25 バイト。 `.pcm` は 1 フレームあたりチャンネル数 × 4 バイトなので、段 5 は `.pcm` の 16 分の 1 (上限の 8 分の 1 の半分)。 段 6・7 は足さない
  - 32 を境にする理由: s ≥ 32 なら、どの列も 1 つ以上のブロックの先頭を含むので、縦線を描く列の集合が今と同じになる。 s < 32 は直接読んでも上限に収まる
- **既存のテストを変えない入れ方:** `select_level` と `levels()` (8 以上の範囲) は変えない。 `pub fn select_zoomed_source(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> PeakSource` を足し、vox-app の `waveform_columns` だけがこれを使う。 段 5 のブロックは `PeakSource::Level(5)` で表し、`WaveformPeaks::block(channel, 5, index)` で読める (段 5 を持たないときは今の panic の約束と同じ)。 `visible_range` は `Level(5)` も今の式で扱える
- **作る時機と進捗:** 読み込み・開く・再リンクのジョブの `WaveformPeaks::build` の中で、段 8 と同じ走査で作る。 進捗の通知の回数と値 (`Stage::Peaks` の処理済みフレーム ÷ 全フレーム、最後に 1.0) は変えない
- **読んだ数を数える手段:** vox-app の `timeline.rs` に `pub(crate) fn waveform_columns_counted(vp, lane, channel) -> (Vec<Column>, usize)` を置き、`waveform_columns` はその列だけを返す。 数はサンプルを 1 つ読むごと、ブロックを 1 つ読むごとに 1 を足す
- **今の描き方を残す方法:** 今の `waveform_columns` の本体を、vox-app のテストのモジュールの中に `reference_waveform_columns` として凍結した写しで残し (`#[cfg(test)]`)、比べる相手にする。 写しは今の `select_level` を使う
- **確かめる手段:** すべて `cargo test` (vox-core の `peaks_tests.rs`、vox-app の `timeline.rs` のテストのモジュール、またはその隣のテストのファイルの今の置き方に合わせる)

## Review Focus

- 表示の開始が音源の先頭より前、音源の終わりが表示の中、開始位置補正が負で表示の左端に音源の途中が来るとき: 段 5 の最初のブロックの先頭が表示の外 (x < 0) になり、表示の中の列の集合が今と同じであること (表示の外の列は比べない)
- 音源の長さが 32 の倍数でないとき: 最後の段 5 のブロックが短く、その最小・最大が最後のサンプルまでを正しく含むこと
- ステレオでチャンネル 1 を描くとき: 段 5 がチャンネルごとに作られ、チャンネル 0 の値が混ざらないこと
- フレーム数が 0 の音源と、32 未満のフレーム数の音源: 段 5 が空か 1 ブロックで、描画が panic しないこと
- 1 px あたり 32 サンプルちょうど・その直下・256 の直下: 上限 32 を守り、列の集合が今と同じこと

---

### Task 1: 波形ピークに段 5 を足し、読むものを選ぶ関数を足す (vox-core)

**Files:**
- Modify: `crates/vox-core/src/peaks.rs`
- Modify: `crates/vox-core/src/lib.rs` (`select_zoomed_source` を公開する)
- Test: `crates/vox-core/src/peaks_tests.rs`

**Interfaces:**
- Produces:
  - `pub const ZOOMED_LEVEL: u32 = 5;` (`peaks.rs`、lib.rs から公開)
  - `WaveformPeaks::block(channel, ZOOMED_LEVEL, index)` が段 5 のブロックを返す (`levels()` は 8 以上のまま)
  - `pub fn select_zoomed_source(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> PeakSource`: 拡大率が正の有限値でない、または `max_level` が 8 未満のときは `Samples`。 s = `sample_rate` ÷ `pixels_per_second` が 32 以上 256 未満なら `Level(5)`。 それ以外は `select_level` と同じ
  - `pub fn zoomed_bytes(&self) -> usize` (段 5 のメモリ。 R3 のテストと PR への記載に使う)

- [ ] **Step 1: 失敗するテストを書く** (`peaks_tests.rs`)
  - 段 5 の値: 長さ 32 の倍数でない (たとえば 100 フレームの) ステレオの合成信号で、段 5 のブロック i が、チャンネルごとにサンプル i × 32 以上 (i + 1) × 32 未満の (最小, 最大) と等しい (最後のブロックは短い)
  - 段 8 以上が今と同じ: 同じ入力で、段 8 以上のすべてのブロックが、段 5 を足す前と同じ式 (サンプルから直接求めた値) と等しい。 `levels()` の範囲も変わらない
  - 進捗: 通知の列 (段階と値) が今と同じ (既存の進捗のテストが期待値を変えずに通る)。 キャンセルで `None`
  - フレーム数 0 と 1〜31: 段 5 は空と 1 ブロック
  - R3: 10 分・48 kHz・ステレオに当たるフレーム数で、`zoomed_bytes()` × 8 ≤ `.pcm` の大きさ (フレーム数 × チャンネル数 × 4)。 実際の値は `.pcm` の 16 分の 1 (チャンネルごと `ceil(frames / 32)` × 8 バイト) であることも literal で確かめる。 メモリを抑えるため、フレーム数は小さい値で式を確かめ、10 分の値は式で計算してよい
  - `select_zoomed_source`: 48 kHz で s = 256 ちょうど (187.5 px/秒) は `Level(8)`、s が 256 の直下は `Level(5)`、s = 32 ちょうど (1500 px/秒) は `Level(5)`、s が 32 の直下と s = 1 と s < 1 は `Samples`。 拡大率が 0・負・NaN・無限、`max_level` < 8 は `Samples`。 s ≥ 256 のいくつかの値で `select_level` と同じ
- [ ] **Step 2: 失敗することを確かめる** (`cargo test -p vox-core peaks`)
- [ ] **Step 3: 実装する**: 段 5 のブロックを 1 回の走査で作り、段 8 のブロックは段 5 の 8 ブロックをまとめて作る (段 8 の値は今と同じになる)。 進捗の通知は今と同じ間隔と値
- [ ] **Step 4: 通ることを確かめる** (`cargo test -p vox-core`)。 既存の `peaks_tests.rs` の期待値は変えない
- [ ] **Step 5: fmt・clippy・`cargo test --workspace` を通してコミット** (`perf: 波形ピークに 32 サンプルの段を足す`)

### Task 2: 拡大した波形の描画で段 5 を読む (vox-app)

**Files:**
- Modify: `crates/vox-app/src/timeline.rs`
- Test: vox-app の `timeline.rs` のテストの今の置き場所 (なければ `timeline.rs` の `#[cfg(test)] mod tests`)
- Modify: `docs/tech-spec.md` (波形ピークの段と描画の経路を書いた所があれば、段 5 と選び方を足す)、`docs/glossary.md` の「波形ピーク」の行 (段 5 を足したことが分かるように)

**Interfaces:**
- Consumes: Task 1 の `select_zoomed_source`、`ZOOMED_LEVEL`、`WaveformPeaks::block(channel, 5, i)`
- Produces: `pub(crate) fn waveform_columns_counted(vp: &TimeAxis, lane: &LaneSource<'_>, channel: usize) -> (Vec<Column>, usize)`。 `waveform_columns` は今の署名のまま、これの列を返す

- [ ] **Step 1: 失敗するテストを書く**
  - 比べる相手 `reference_waveform_columns` (今の `waveform_columns` の凍結した写し、`#[cfg(test)]`) を置く
  - R1: 幅 1000 px、48 kHz の音源で、s = 256 の直下・256 ちょうど・32 の直下・32 ちょうど・32 の直上・1 のそれぞれで、`読んだ数 ÷ 表示の列の数 ≤ 32`。 s = 256 の直下では、今の描き方 (写し) が 32 を超えることも確かめる (テストが意味を持つ証拠)
  - R2: 同じレーンで、範囲を変えないフレームの後に、横のスクロール、拡大率の変更、開始位置補正の変更をした各フレームで R1 の上限を守る
  - V1: s = 256 の直下・128・32 ちょうど・32 の直下・1 で、モノラルとステレオ (両チャンネル)、開始位置補正が正・0・負、音源の先頭と終わりが表示の中、表示の開始が音源の先頭より前、の各場合に、表示の中の列について `### 見た目` の 2 つの包含 (±1 列) と、縦線を描く列の集合が同じことを確かめる。 包含を確かめる補助関数は 1 つにまとめる
  - V2: s = 1 の直上と直下 (s < 1) で、表示の中の列が写しとまったく同じ
  - V3: s = 256 ちょうどと、それ以上のいくつかの値で、列が写しとまったく同じ
  - 信号は、32 サンプルのブロックの中で最小と最大が列の境を挟む位置に来る合成信号 (たとえば短い周期の正弦波と、ところどころの尖ったサンプル) にする
- [ ] **Step 2: 失敗することを確かめる** (`cargo test -p vox-app waveform`)
- [ ] **Step 3: 実装する**: `waveform_columns_counted` で `select_zoomed_source` を使い、`Level(5)` のときは今の `Level` の経路と同じ処理 (ブロックの先頭の時刻の列に (最小, 最大) をまとめる) で読む。 `Samples` と段 8 以上の経路は変えない
- [ ] **Step 4: 通ることを確かめる** (`cargo test -p vox-app`)。 既存のテストの期待値は変えない
- [ ] **Step 5: 文書を直す** (tech-spec.md と glossary.md。 段 5 のメモリ (`.pcm` の 16 分の 1) と、32〜256 サンプルで段 5 を読むこと)
- [ ] **Step 6: fmt・clippy・`cargo test --workspace` を通してコミット** (`perf: 拡大した波形の描画で 32 サンプルの段を読む`)
