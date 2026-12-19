# SourceSamples を unsafe trait にする Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `SourceSamples` を `pub unsafe trait` にし、`SegmentView` が頼る「`interleaved` は毎回同じメモリを返す」という約束を、実装する側が `unsafe impl` で引き受ける条件にする。 アプリの挙動は変えない。

**Architecture:** トレイトの定義 (`crates/vox-render/src/segment.rs`) に `unsafe` と `# Safety` の節を足し、10 か所の実装を `unsafe impl` にして SAFETY のコメントを添える。 `SegmentView` (`crates/vox-core/src/source_adapter.rs`) の SAFETY のコメントの根拠を `unsafe trait` の条件に改める。

**Tech Stack:** Rust (vox-render、vox-core)、rustdoc の `compile_fail` の doctest

**Spec:** docs/superpowers/specs/2026-12-17-f082-unsafe-source-samples.md (design doc: docs/superpowers/specs/2026-12-17-code-review-followup-design.md)

## Global Constraints

- `pub unsafe trait SourceSamples: Send + Sync` にする。 ほかのメソッドの形と意味は変えない
- 実装の中身 (返す値) と、呼ぶ側 (`Segment`、`SegmentView`、レンダラー) のコードは変えない (`SegmentView` は SAFETY のコメントだけを変える)
- `SegmentSamples` (vox-engine)、`PcmMap::open` のメモリマップの SAFETY、`SegmentView` の作りは変えない
- 既存のテストの期待値 (literal) を変えない。 lint の警告を出さない

## 実装計画で決めること への答え

- U1 の手段: トレイトの doc コメントに 2 つの doctest を置く。 `unsafe` を付けない `impl` が E0200 で失敗する ```` ```compile_fail,E0200 ```` と、同じ型に `unsafe impl` を書くとコンパイルできる ```` ```rust ```` (境界の両側)。 `cargo test -p vox-render --doc` で走る (CI の `cargo test --workspace` にも含まれる)。 安定版の rustdoc はエラーコードを確かめないため、ほかの理由 (書き間違い) の失敗を防ぐのは、同じ本体の `unsafe impl` の doctest が成功することである (実装後のレビューで判明。 判断記録を参照)
- `# Safety` の節の言い回し: 下の Task 1 の Step 3 に文を決めた
- 実装ごとの SAFETY のコメント: 「`// SAFETY: <返すスライスの持ち主>は<なぜ場所と内容が変わらないか>。 長さは<なぜ frames() × channels() か>。」 の形で、3 つの条件に対応させる。 下の表の理由を使う
- 各検証項目の手段: 下の表

| ID | 手段 | 期待値 |
| --- | --- | --- |
| U1 | `cargo test -p vox-render --doc` | 2 つの doctest が成功 (`compile_fail,E0200` が E0200 で失敗する、`unsafe impl` の例がコンパイルできる) |
| U2 | レビューと `grep -rn "unsafe impl SourceSamples for" crates` | 10 件。 どれも直前の行に `// SAFETY:` がある。 トレイトの doc に `# Safety` の節と 3 つの条件と破ったときに起きること。 `SegmentView` の SAFETY が `unsafe trait` の条件を根拠にしている |
| U3 | `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings` | 失敗 0、警告 0 |

実装ごとの理由 (SAFETY のコメントに使う):

| 実装 | 場所と内容が変わらない理由 | 長さの理由 |
| --- | --- | --- |
| `PcmSource` (`source_adapter.rs`) | `Arc<PcmMap>` を持ち、マップは読み取り専用で、`PcmSource` が生きている間はマップも生きていて、位置も内容も変わらない | `PcmMap::samples` の長さはヘッダーのフレーム数 × チャンネル数 (`PcmMap` が開くときに確かめる) |
| `MemorySource` (`dev/shift_vocal.rs`) | `&'a [f32]` を借りていて、借りている間は誰も書き換えられない | 実装ごとに確かめて書く (`frames()` が `len / channels` なので、`len` がチャンネル数で割り切れる入力だけを受けることを書く。 割り切れない入力がありうるなら、そのことを報告する) |
| `Vec<f32>` を持つテスト用の実装 (8 か所) | `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す | 実装ごとに `frames()`・`channels()` の定義を見て書く |
| `CountingSource` (`source_adapter.rs` のテスト) | 上と同じ。 `reads` (`AtomicUsize`) は数を数えるだけで、返すスライスに関わらない | 同上 |

## Review Focus

- 長さの条件 (`frames() × channels()`) を満たさないテスト用の実装がないこと (`frames()` を `len / channels` で求める実装で、`len` が割り切れない入力を渡すテストがないか)
- `compile_fail` の doctest が、`unsafe` がないこと以外の理由 (未定義の名前、メソッドの欠け) で失敗していないこと (エラーコード E0200 の指定で確かめる)
- `SegmentView` の `Send`・`Sync` の SAFETY のコメント (今の「指す先は…読み取り専用で変わらない」) も、`unsafe trait` の条件を根拠にしていること
- doctest がクレートの外から使う形 (`vox_render::SourceSamples`、`vox_model::FrameCount`) で書かれ、クレートの公開の API だけで閉じていること

---

### Task 1: `SourceSamples` を `unsafe trait` にし、実装に SAFETY を書く

**Files:**
- Modify: `crates/vox-render/src/segment.rs` (トレイト 7〜16 行、テストの実装 83 行)
- Modify: `crates/vox-core/src/source_adapter.rs` (`PcmSource` 16 行、`SegmentView` 45〜47 行と 61〜67 行、`CountingSource` 148 行)
- Modify: `crates/vox-core/src/dev/shift_vocal.rs` 150 行、`crates/vox-core/src/render_jobs.rs` 299 行、`crates/vox-core/src/render_playback_tests.rs` 217 行、`crates/vox-core/src/source_segments.rs` 78 行、`crates/vox-core/tests/psola_quality.rs` 177 行、`crates/vox-core/tests/shift_vocal.rs` 60 行、`crates/vox-render/tests/psola_renderer.rs` 38 行

**Interfaces:**
- Consumes: なし
- Produces: `pub unsafe trait SourceSamples: Send + Sync` (メソッドは今と同じ)

- [ ] **Step 1: 失敗するテスト (doctest) を書く**

トレイトの doc コメントの `# Safety` の節の後に、`# Examples` として 2 つの doctest を置く。 どちらも `Vec<f32>` を持つ同じ型 `Mono(Vec<f32>)` (チャンネル数 1、サンプルレート 48000、`frames()` は `FrameCount(self.0.len() as u64)`) を使う。
- ```` ```compile_fail,E0200 ````: `impl vox_render::SourceSamples for Mono { ... }` (`unsafe` なし)
- ```` ```rust ````: `unsafe impl vox_render::SourceSamples for Mono { ... }` (`// SAFETY:` のコメント付き) と、`let source = Mono(vec![0.25, -0.5]); assert_eq!(source.interleaved().as_ptr(), source.interleaved().as_ptr()); assert_eq!(source.interleaved().len(), 2);`

- [ ] **Step 2: RED を確かめる**

Run: `cargo test -p vox-render --doc` / Expected: `compile_fail` の doctest が FAIL (今はトレイトが `unsafe` でないのでコンパイルできてしまう)。 `unsafe impl` の例は、今は `unsafe impl` が E0199 でコンパイルできないので FAIL

- [ ] **Step 3: トレイトを `unsafe trait` にし、`# Safety` を書く**

`pub unsafe trait SourceSamples: Send + Sync`。 `interleaved` の doc の約束の文は `# Safety` へ移す。 `# Safety` の節の文:

```text
# Safety

実装する側は、次の 3 つを守る。 `SegmentView` (vox-core) は `interleaved` が返したスライスの先頭と長さを
覚えて、あとで生のポインタから読むため、破ると解放済み、または書き換え中のメモリを読む (未定義動作)。

- 同じオブジェクトに対して `interleaved` を何度呼んでも、同じ先頭のアドレスと同じ長さのスライスを返す。
- オブジェクトが生きている間 (drop されるまで)、そのメモリの場所と内容は変わらない (どこからも書き換えない)。
- スライスの長さは `frames() × channels()` である。
```

- [ ] **Step 4: 10 か所の実装を `unsafe impl` にし、SAFETY のコメントを書く**

各 `impl SourceSamples for X` を `unsafe impl SourceSamples for X` にし、直前の行に上の表の理由で `// SAFETY:` を書く。 実装の中身は変えない

- [ ] **Step 5: `SegmentView` の SAFETY を改める**

`unsafe impl Send/Sync for SegmentView` と `interleaved` の SAFETY のコメントの根拠を、「`SourceSamples` は `unsafe trait` で、実装は同じ先頭と長さを返し、生きている間は場所も内容も変わらないことを `# Safety` の条件として引き受けている」に改める。 コードは変えない

- [ ] **Step 6: GREEN と検査**

Run: `cargo test -p vox-render --doc` (2 つとも成功)、`cargo test -p vox-render`、`cargo test -p vox-core`、`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` (警告 0)、`grep -rn "unsafe impl SourceSamples for" crates` (10 件)

- [ ] **Step 7: コミット**

```bash
git add crates/vox-render crates/vox-core
git commit -m "refactor: SourceSamples を unsafe trait にして実装側の安全条件を明記する"
```
