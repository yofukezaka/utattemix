# f082: `SourceSamples` を `unsafe trait` にして実装する側の条件を明記する (feature doc)

- 日付: 2026-12-17
- design doc: [2026-12-17-code-review-followup-design.md](2026-12-17-code-review-followup-design.md)
- 対象クレート: vox-render (トレイトの定義)、vox-core (実装と `SegmentView`)、テストのコード (各クレートのテストの実装)
- 依存: なし

## 目的

`SegmentView` (vox-core) は、`SourceSamples::interleaved` が返した場所を生のポインタで持ち続け、`unsafe` の中で読む。 その安全は「`interleaved` は毎回同じメモリを返す」という約束に頼っているが、今はトレイトの文書の約束だけで、安全なコードの実装が約束を破れる。 トレイトを `unsafe trait` にして、約束を実装する側が `unsafe impl` で引き受ける条件にする。 アプリの挙動は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 2. `SourceSamples` を `unsafe trait` にし、「`interleaved` は毎回同じメモリを返す」を実装する側が守る条件として明記する | `### 安全の条件`、`### 実装の箇所` | 対象 | U1、U2 |
| 2. アプリの挙動は変えない | `### 実装の箇所` | 対象 | U3 |

## 実装範囲

### 今のコードの事実 (根拠)

- トレイトの定義は `crates/vox-render/src/segment.rs` 7〜16 行。 文書 (9〜10 行) に「同じオブジェクトに対して、呼ぶたびに同じメモリを指す (オブジェクトが生きている間、場所も内容も変わらない)」とあるが、`pub trait` なので、安全なコードで約束を破る実装が書ける
- `SegmentView` (`crates/vox-core/src/source_adapter.rs` 38〜59 行) は、作るときに `Segment::samples` (`segment.rs` 36〜41 行。 `interleaved` を切り出す) の先頭のポインタと長さを持ち、`Send`・`Sync` を `unsafe impl` で付ける (45〜47 行)。 `SegmentSamples::interleaved` は `std::slice::from_raw_parts` で読み (61〜67 行)、SAFETY のコメント (62〜65 行) はトレイトの約束を根拠にしている
- 実装は 10 か所ある。 アプリの実装は `PcmSource` (`source_adapter.rs` 16 行。 メモリマップした `.pcm` を読む `PcmMap::samples` を返す)。 開発用は `MemorySource` (`crates/vox-core/src/dev/shift_vocal.rs` 150 行)。 テスト用は `render_jobs.rs` 299 行、`render_playback_tests.rs` 217 行、`source_adapter.rs` 148 行、`source_segments.rs` 78 行 (いずれも vox-core)、`crates/vox-core/tests/psola_quality.rs` 177 行、`crates/vox-core/tests/shift_vocal.rs` 60 行、`crates/vox-render/src/segment.rs` 83 行、`crates/vox-render/tests/psola_renderer.rs` 38 行

### 安全の条件

- `SourceSamples` を `pub unsafe trait SourceSamples: Send + Sync` にする。 ほかのメソッドの形と意味は変えない
- トレイトの文書に `# Safety` の節を置き、実装する側が守る条件として次を書く
  - 同じオブジェクトに対して `interleaved` を何度呼んでも、同じ先頭のアドレスと同じ長さのスライスを返す
  - オブジェクトが生きている間 (drop されるまで)、そのメモリの場所と内容は変わらない (どこからも書き換えない)
  - 長さは `frames() × channels()` である
- 条件を破ったときに起きること (`SegmentView` が解放済み、または書き換え中のメモリを読む) を一言書く
- `SegmentView` の SAFETY のコメントの根拠を、文書の約束から、`unsafe trait` の安全の条件に改める

### 実装の箇所

- 10 か所の実装をすべて `unsafe impl SourceSamples for ...` にし、それぞれに、条件を満たす理由を SAFETY のコメントで書く (例: `PcmSource` は `Arc<PcmMap>` を持ち、マップは読み取り専用で、生きている間は位置も内容も変わらない。 `Vec` を持つテスト用の実装は、`&self` からは `Vec` を変えられない)
- 実装の中身 (返す値) は変えない。 呼ぶ側 (`Segment`、`SegmentView`、レンダラー) は変えない
- `SegmentSamples` (vox-engine) は本 feature で変えない

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| U1 | `unsafe` を付けない `impl SourceSamples for ...` がコンパイルできない | `unsafe impl` と `impl` | 2 |
| U2 | トレイトの文書に `### 安全の条件` の 3 つの条件と、破ったときに起きることが書かれ、10 か所の実装すべてに条件を満たす理由の SAFETY のコメントがあり、`SegmentView` の SAFETY のコメントが `unsafe trait` の条件を根拠にしている | なし | 2 |
| U3 | 既存のテストが期待値 (literal) を変えずに成功し、`cargo clippy --workspace --all-targets -- -D warnings` が通る | なし | 2 |

## 受け入れ条件

1. `## 検証項目` の U1〜U3 をすべて満たす

## 実装計画で決めること

- U1 を確かめる手段 (`compile_fail` の doctest にするか、確認の手順を PR に書くか)
- `# Safety` の節の言い回しと、実装ごとの SAFETY のコメントの言い回し
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値

## 範囲外

- `SegmentSamples` (vox-engine) を `unsafe trait` にすること
- `PcmMap::open` のメモリマップの SAFETY (ほかのプロセスがファイルを書き換える場合。 `crates/vox-io/src/cache.rs` 103〜105 行)
- `SegmentView` の作りを、生のポインタを持たない形に変えること
