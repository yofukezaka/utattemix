# f082 の U1 (`unsafe` のない `impl` がコンパイルできない) の確かめ方

- 日付: 2026-12-19
- 対象: Issue #183 (f082)。 `crates/vox-render/src/segment.rs` の `SourceSamples`
- 関連: [docs/superpowers/plans/2026-12-19-unsafe-source-samples.md](../superpowers/plans/2026-12-19-unsafe-source-samples.md)

## 判断

選択肢:

1. トレイトの doc コメントに `compile_fail,E0200` の doctest と、`unsafe impl` の例の doctest を置く
2. 確認の手順 (`unsafe` を外してコンパイルし、エラーを見る) を PR に書く
3. `trybuild` などのクレートでコンパイルの失敗を確かめる

選んだもの: 1

理由:

- 1 は `cargo test --workspace` (CI) で毎回走り、トレイトから `unsafe` が外れたら検出できる。 2 は 1 回きりで、退行を検出しない。
- 安定版の rustdoc は `compile_fail` に付けたエラーコード (E0200) を確かめない (コードレビューで、別のエラーで失敗する本体に `compile_fail,E0200` を付けても成功扱いになることを確かめた)。 ほかの理由 (書き間違い) の失敗を防ぐのは、同じ本体に `unsafe impl` を書いた doctest がコンパイルできることである。 このため 2 つの doctest の本体は同じに保つ。 E0200 は読む人への目印として残す。
- `unsafe impl` の例も置くと、境界の両側 (`impl` は失敗、`unsafe impl` は成功) を確かめられ、使い方の文書にもなる。
- 3 は依存を足すことになり (ADR が要る)、1 で足りる。
