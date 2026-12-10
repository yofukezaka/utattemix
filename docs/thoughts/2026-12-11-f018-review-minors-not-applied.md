# f018: レビューの Minor のうち直さないもの

- 日付: 2026-12-11
- 対象: Issue #29 (f018 テスト基盤) のタスクレビューと最終レビューの Minor

## 直さないものと理由

- `crates/vox-io/tests/testkit_wav.rs` と `ffmpeg_inputs.rs` が、デコードの結果を集める受け手をそれぞれ自作している: `tests/` のファイルは別々のテストのバイナリで、共有には `tests/common/` が要る。 feature doc が置き換えの対象に挙げた重複ではないため、今回は直さない
- `crates/vox-core/benches/baseline.rs` の先頭のコメントが、測る前の確認の読み込みに触れておらず、「先に走る」が M1 を指定した場合に正確でない: 手元で実行する人への注意としては足りている。 次にベンチマークを足すとき (Phase 2 の解析・レンダリング) に直す
- ADR 0025 の「22 個である。 Windows (x64) で動く。」の主語が抜けている: 意味は取れる。 ADR を次に改めるときに直す
- `scripts/check-adr.ps1` が、`cargo metadata` の出力に非 ASCII の文字があると読めない (今回は vox-testkit の `description` を英語にして避けた): スクリプトは規約の側の成果物で、f018 の範囲外である。 別の Issue として提案する
