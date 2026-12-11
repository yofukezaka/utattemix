# f028: `named_button::show` の使われない引数を除き、`scan_ogg_pages_checked` の doc コメントを書き直す (feature doc)

- 日付: 2026-12-11
- design doc: [2026-12-11-phase1-small-leftovers-design.md](2026-12-11-phase1-small-leftovers-design.md)
- 対象クレート: vox-app、vox-io
- 依存: なし

## 目的

`named_button::show` の引数 `selected` は、呼び出しの 2 か所がどちらも `false` を渡し、使われていない。 `scan_ogg_pages_checked` の doc コメントは、テスト専用の `scan_ogg_pages` を基準に説明している (design doc の `### #60 使われない引数と、テスト専用の関数に頼る doc コメント`)。 引数を除き、doc コメントを自分の振る舞いだけで読める文にする。 挙動は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 5. `named_button::show` から `selected` を除く | `### named_button::show の引数` | 対象 | T1 |
| 6. `scan_ogg_pages_checked` の doc コメントを自分の振る舞いで説明する | `### scan_ogg_pages_checked の doc コメント` | 対象 | T2 |
| 7. 挙動は変えず、既存のテストがそのまま通る | `### 変えないもの` | 対象 | T3 |

## 実装範囲

### named_button::show の引数

- `crates/vox-app/src/named_button.rs` の `show` から引数 `selected` を除く。 内部の `place` には、押していない状態 (`false`) を渡す
- 呼び出しの 2 か所 (`crates/vox-app/src/toolbar.rs`、`crates/vox-app/src/app.rs`) を新しい引数に合わせる
- `show` の doc コメントのうち `selected` に触れる文 (押した状態の見た目にする、の文) を除き、押した状態の見た目が要るボタンは `show_toggle` を使うことを書く
- `show_toggle` と `place` の引数と振る舞いは変えない

### scan_ogg_pages_checked の doc コメント

- `crates/vox-io/src/ogg_scan.rs` の `scan_ogg_pages_checked` の doc コメントを、`scan_ogg_pages` に触れずに書き直す
- 説明する内容は次の 4 点とし、今のコードの振る舞いに合わせる
  - どこから読むか: 入力の先頭 (位置 0) から Ogg のページを走査し、壊れているかを判定する
  - 読み位置: 読み位置は戻さない (呼び出し側が戻す)
  - `Interrupted`: `Interrupted` は読み直し、それ以外の読み取りのエラーは `ScanError::Io` で返す
  - `check`: 元ファイルを読むひとまとまりの操作の直前ごとに呼び、`Err` を返したらそれ以上読まずに `ScanError::Sink` で返す
- `scan_ogg_pages` (テスト専用) の doc コメントは、`scan_ogg_pages_checked` を基準に説明してよい。 変えるかどうかは実装計画で決める

### 変えないもの

- 製品の挙動 (ボタンの見た目・読み上げ、Ogg の走査の結果とキャンセル) は変えない
- 既存のテストの入力と期待値は変えない。 引数の変更に合わせてテストの中の `show` の呼び出しを直す必要があれば、`selected` を除くことだけに限る

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| T1 | `named_button::show` が引数 `selected` を持たず、呼び出しのすべてがそれに合っている。 `show` の doc コメントが `selected` に触れず、押した状態の見た目には `show_toggle` を使うと書いている | なし | 5 |
| T2 | `scan_ogg_pages_checked` の doc コメントが `scan_ogg_pages` に触れず、`### scan_ogg_pages_checked の doc コメント` の 4 点を説明している | なし | 6 |
| T3 | 既存のテストが、入力と期待値を変えずにすべて通る (`named_button` を使うツールバーと拡大・縮小のボタンの GUI のテスト、`ogg_scan` の走査とキャンセルのテストを含む) | なし | 7 |

## 受け入れ条件

1. `## 検証項目` の T1〜T3 をすべて満たす

## 実装計画で決めること

- 2 つの doc コメントの文面
- `scan_ogg_pages` (テスト専用) の doc コメントを変えるかどうか
- T1〜T3 を確かめる手段 (`cargo test`・`cargo clippy` か検証コマンドか)、そのコマンドと期待値

## 範囲外

- `show_toggle` と `place` の変更
- Ogg の走査の処理の変更
