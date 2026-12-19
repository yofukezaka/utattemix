# f081 で置き換えた数をログに書かない

- 日付: 2026-12-19
- 対象: Issue #182 (f081)。 `crates/vox-io/src/load.rs` の `CacheSink`
- 関連: [docs/superpowers/plans/2026-12-19-zero-non-finite-samples.md](../superpowers/plans/2026-12-19-zero-non-finite-samples.md)

## 判断: 有限でないサンプルを 0 にした数をログに書くか

選択肢:

1. 書かない
2. 読み込みのジョブの終わりに 1 回だけ書く

選んだもの: 1

理由:

- vox-io にはログの仕組み (`log`・`tracing` など) がなく、書くには依存か出力先を足すことになる。 依存を足すと ADR も要る。
- feature doc は置き換えを画面に出さないと決めている。 ログを読む人がいない今、数を数える状態を `CacheSink` に足す利点がない。
- 失うもの: 有限でない値を含む音源を読み込んだことを、後から調べる手がかりがない。 必要になれば、アプリ全体のログの仕組みを入れるときに足せる。

## 判断: Z2 (symphonia 経由) を確かめる手段

選択肢:

1. 差し替えのデコーダー (`FnDecoder`) で `CacheSink` に有限でない値を直接渡す
2. symphonia の形式で有限でない値を出す入力を作る

選んだもの: 1

理由:

- FLAC・MP3・Ogg Vorbis は整数か圧縮の形式で、デコードの結果に有限でない値を確実に出す入力を作る手段が不確か。
- symphonia のデコーダーも同じ `DecodeSink` の `samples` にサンプルを渡すので、`CacheSink` に直接渡すテストで同じ置き換えの所を確かめられる。
