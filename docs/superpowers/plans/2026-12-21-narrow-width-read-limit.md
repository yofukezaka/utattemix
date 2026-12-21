# 拡大した波形の読み取りの上限を表示の幅 1 px でも守る 実装計画 (Issue #209 / f099)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 表示の幅がちょうど 1 px で段 5 の経路 (1 px あたり 32 以上 256 未満のサンプル) を読むとき、1 本のレーンの 1 チャンネルについて読む数を 32 以下にする。 ほかの幅と経路は今の実装のまま。

**Architecture:** `waveform_columns_counted` の段 5 の経路で、`vp.width_px == 1.0` のときだけ、feature doc の `### 上限と見た目の両立 (根拠)` の「w = 1 で見た目を保つ読み方の例」の読み方に切り替える。 1 タスクで行う。

**Tech Stack:** Rust、egui

**Spec:** [docs/superpowers/specs/2026-12-20-f099-narrow-width-read-limit.md](../specs/2026-12-20-f099-narrow-width-read-limit.md) (design doc: [2026-12-20-deferred-review-minors-design.md](../specs/2026-12-20-deferred-review-minors-design.md)、上限と見た目の正本: [f085](../specs/2026-12-17-f085-zoomed-waveform-drawing.md) の `### 読む量`・`### 見た目`)

## Global Constraints

- 読み方を変えるのは、`vp.width_px == 1.0` (ちょうど 1 px) かつ `select_zoomed_source` が `Level(ZOOMED_LEVEL)` を返すときだけ。 幅が 1 px を超えるとき、幅 1 px でもサンプルを直接読む経路と段 8 以上の経路は、読み方と縦線の列 (各列の x と最小・最大) を今の実装と同じにする。 幅 1 px 未満は対象外 (今のまま)
- 上限: 読む数 ≤ 32⌈w⌉。 見た目: f085 の `### 見た目` の条件 (表示の中の列の集合が今の描き方と同じで、各列の範囲が相手の ±1 列に両向きで収まる) を満たす
- 既存のテスト (`timeline_tests.rs` の R1・R2・R3・V1・V2・V3、`peaks_tests.rs`、`timeline.rs` のテスト) の期待値 (literal) と中身を変えない。 凍結した写し `reference_waveform_columns_counted` を変えない
- 足すデータを持たない (f085 のメモリの上限 R3 を保つ)。 依存ライブラリを足さない

## 実装計画で決めること への答え (行番号は b7bbac4 の時点)

- **幅 1 px の読み方:** feature doc の例に従う。 `crates/vox-app/src/timeline.rs` の段 5 の分岐 (696 行付近) で `vp.width_px == 1.0` のときに private の関数 (例: `zoomed_columns_one_pixel`) を呼び、`(Vec<Column>, usize)` の列と読んだ数を作る。 範囲の求め方 (`samples`、`range`) と `add` の列のまとめ方、`frame_time`・`time_to_x` の式は今の経路と同じものを使う
  - 左のブロック (先頭が `samples.start` より前): 今と同じく 1 回読み、先頭の時刻の列 (列 −1) に置く
  - 右のブロック (`(block + 1) << 5 > samples.end` で、かつ音源の中に見えないサンプルがある。 すなわち `((block + 1) << 5).min(frames) > samples.end`): 1 回だけ (`lane.peaks.block`) 読み、列 1 (表示の外) に置く
  - 全部見えるブロック (音源の終わりで切れたものを含む): 1 回読み、列 0 に置く (先頭の時刻の列。 1 px 未満の幅なので列 0)
  - 列 0 に置く値がない (全部見えるブロックがない) が見えているサンプルがあるとき: 見えているサンプルを 1 つ読んで列 0 に置く。 選ぶのは `samples.start` (見えている最初のサンプル) とする
  - 列 0 には、見えないサンプルを含む値を置かない (左のブロックと右のブロックの値を列 0 に足さない)。 今の経路の「見えている最後のサンプルの列にも最後のブロックを足す」(`last_x` の `add`) は、最後のブロックが全部見えるブロックのときだけ行い、右のブロックや左のブロックのときは行わない
  - `fill_empty_columns` は、列 −1・0・1 の間に空いた列ができない (列 0 に見えているサンプルがあれば必ず値を置く) ので、呼んでも呼ばなくても結果は同じ。 呼ぶかは実装者が決め、表示の外の列 −1 の値で表示の中の列 0 が埋まらないことをテストで確かめる
  - 列は x の昇順に並べる (−1、0、1)
- **N4 の「今の実装」の残し方:** `crates/vox-app/src/timeline_tests.rs` に、本 Issue の前の `waveform_columns_counted` (b7bbac4) を写した `previous_waveform_columns_counted` を置き、doc コメントに「f099 の前の実装を凍結した写し」と書く (f098 の後の `fill_empty_columns` のコメントと処理を含めて写す。 写しの中で使う private の関数は写しの中に写す)
- **音源:** `timeline_tests.rs` の既存の `Fixture` (67 行) を使う。 中身の値が列ごとに違う信号 (既存の V1 が使う音源) を使う
- **右のブロックの見えているサンプルが多くなる開始位置:** 開始位置を 1 サンプルずつ 64 通り (`start_sec = base + k / sample_rate`、k = 0..64) ずらして全部確かめる。 これで右のブロックの見えているサンプルが 0〜31 のすべてを通る
- **組 (N1〜N4):**
  - N1: 幅 1.0、s = 32 ちょうど・32 の直上 (32.000001 相当の拡大率)・255.9、各 64 通りの開始位置、モノラル。 読む数 ≤ 32
  - N2: 幅 `f64::from_bits(1.0_f64.to_bits() + 1)` (1 px の直上)・1.5・2.0、s = 255.9 と 31.9 (サンプルを直接読む経路)、各 64 通りの開始位置。 `reads as f64 / width_px.ceil() <= 32.0`
  - N3: 幅 1.0、s = 255.9 と 32 ちょうど、モノラルとステレオ (両チャンネル)、開始位置補正が正 (+1000)・0・負 (−1000) のフレーム、表示の中に音源の先頭があるとき・終わりがあるとき・表示の開始が音源の先頭より前のとき、各 64 通りの開始位置。 `assert_within_one_column(new, reference, 1.0, label)` (既存の 185 行の補助)
  - N4: 幅 1 px の直上・2.0・777.5・1000.0 で s = 31.9・32・32.1・255.9、および幅 1.0 で s = 31.9・256.0 (段 5 でない経路)。 開始位置は数通り (k = 0、7、31)。 `waveform_columns_counted` の列と読んだ数が `previous_waveform_columns_counted` と完全に同じ (`assert_eq!`。 `Column` が `PartialEq` でなければ x・min・max の `to_bits` で比べる)
  - 表示の外の列 −1 の値で列 0 が埋まらないこと: N3 の組の中で、幅 1.0 の新しい列 0 の (最小, 最大) が、見えているサンプルの値だけから作れる範囲 (見えているサンプルの最小と最大) に収まることを確かめる
- **テストの置き場所:** `crates/vox-app/src/timeline_tests.rs` に `n1_`〜`n4_` の名前で置く
- **確かめる手段:** すべて `cargo test`。 N5 は既存のテストが期待値を変えずに成功することと、`git diff` で `reference_waveform_columns_counted` が変わっていないことをレビューで確かめる

## Review Focus

- 表示の中に音源の終わりがあり、最後のブロックが 32 サンプルに満たない (全部見える): 列 0 に置き、列 1 に置かない
- ブロックが 1 つだけで、それが左のブロックでも右のブロックでもある場合は、32 ≤ s で起きない (1 ブロックは 1 px 未満)。 起きないことを前提にした `debug_assert!` を置くか、両方に当たるときの扱いを実装者が決めて報告する
- 開始位置補正が負で、表示の開始が音源の先頭より前: 左のブロックがない
- 浮動小数点数の誤差で、全部見えるブロックの先頭の時刻が列 1 に入る (`time_to_x` が 1.0 以上を返す): その場合でも列 1 には右のブロックの値と混ざって良いか、列 0 に入れるべきかを N3 のテストで確かめる

---

### Task 1: 幅 1 px の段 5 の経路の読み方を変える (vox-app)

**Files:**
- Modify: `crates/vox-app/src/timeline.rs` (`waveform_columns_counted` の段 5 の分岐、幅 1 px の読み方の private の関数)
- Modify: `crates/vox-app/src/timeline_tests.rs` (`previous_waveform_columns_counted`、N1〜N4 のテスト)

- [ ] **Step 1: テストを書く** — `previous_waveform_columns_counted` と N1〜N4 を書く
- [ ] **Step 2: 失敗を確かめる** — N1 が今の実装で失敗する (読む数が 32 を超える組がある)。 N2〜N4 は今の実装で成功する
- [ ] **Step 3: 実装する** — 上の「答え」のとおり
- [ ] **Step 4: 成功を確かめる** — `cargo test --workspace` 失敗 0、`cargo clippy --workspace --all-targets -- -D warnings` 警告なし
- [ ] **Step 5: 変異で失敗を確かめて戻す** (コミットしない。 完了報告に出力を貼る) — (a) 右のブロックの値を列 1 でなく列 0 に置く変異で N3 が失敗する、(b) 幅の条件を `width_px <= 2.0` に広げる変異で N4 が失敗する
- [ ] **Step 6: コミット** — `fix: 拡大した波形の読み取りの上限を表示の幅 1 px でも守る`
