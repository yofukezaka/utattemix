# f015: `TrackTimebase` の外に残した変換と、最終レビューの Minor の扱い

- 日付: 2026-12-11
- 対象: Issue #26 (f015 時間と音高の型) の最終ブランチレビューの Minor 3 件

## 状況

feature doc の `### 変換` は、元音源時刻と出力時刻の変換、秒とトラックのフレームの変換を `TrackTimebase` に集めると定めている。 最終ブランチレビューは、次の箇所が `TrackTimebase` を通っていないこと、型の当て方に読み違えの余地があることを Minor として挙げた。

1. vox-core の `peaks::visible_range`
   - 引数 `start_sec: Seconds` が運ぶのは、表示開始時刻から開始位置補正を引いた、元音源時刻の秒である。 `Seconds` の定義 (トラックをまたぐ出力時刻) とずれる
   - 戻り値の `Range<u64>` は、`Samples` のときは元音源のフレーム番号、`Level` のときはブロックの添字である
   - 秒から元音源のフレームへの変換 (`ceil_sample`。 切り上げと 1e-6 の寄せ) が `TrackTimebase` の外にある
2. vox-engine の、出力時刻から元音源時刻への変換 (`TrackInput::index_at`・`fill`、`prefetch.rs` の `run_once` の中の変換)。 開始位置補正を素の整数で引いている
3. vox-app の T7 のテストの `assert!(rate > 0)` が literal の比較でない

## 選択肢

- A: 本 PR で `TrackTimebase` を通す形に直す
- B: 本 PR では変えず、理由を記録する

## 選んだもの

3 件とも B を選んだ。

## 理由

1. `visible_range`
   - `ceil_sample` の丸めは `TrackTimebase::frame_at` の四捨五入と違う。 `TrackTimebase` に移すと波形の描く範囲が変わりうる。 feature doc の「結果の値を 1 つも変えない」を優先する
   - 戻り値はサンプルかブロックの添字のどちらかで、1 つの時刻の型を当てられない
   - `start_sec` を `Seconds` にしたのは、素の `f64` の秒を vox-core の公開 API に残さないためである (T7)。 元音源時刻の秒を表す型は feature doc の 8 つの型にない。 Phase 2 でピッチ編集エリアの描画が同じ形の関数を要するときに、引数を `TrackTimebase` と表示開始時刻に分ける形を検討する
2. vox-engine の 3 か所
   - クレートの内部 (`pub(crate)`) の値で、feature doc の T11 (クレートの境目を越える受け渡し) の対象でない。 feature doc が移す対象として挙げた「今ある変換」にも入っていない
   - オーディオコールバックの中にあり、飽和で計算する。 `TrackTimebase::source_frame` (あふれを `None` にする) とは端の扱いが違い、置き換えると式が変わる
   - Phase 2 の再生経路のセグメント化で作り直す箇所である。 そのときに `TrackTimebase` を通す形にする
3. T7 のテスト
   - このテストの目的は、`Session` のメソッドが受け渡す型をコンパイルで確かめることである。 出力のレートの値は、テストの偽のデバイスの設定で決まり、ほかのテストが literal で確かめている。 型の確かめに影響しない
