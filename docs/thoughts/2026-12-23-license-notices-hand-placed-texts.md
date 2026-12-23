# 手で置く許諾文の中身

- 日付: 2026-12-23
- 対象: f151 (#281) の `licenses/`

## 判断 1: accesskit 自身の著作権の表示

- 選択肢:
  1. MIT の文のファイルに、ソースの冒頭の表示の行と `AUTHORS` を、上流の `LICENSE-MIT` の前に入れる
  2. 上流の `LICENSE-MIT` だけを置く
- 選んだもの: 1
- 理由: `LICENSE-MIT` は著作権の行を持たないので、2 では accesskit 自身の著作権の表示が一覧のどこにも出ない。 仕様は著作権の表示を落とさないと定める。 表示は `accesskit/src/lib.rs` と `accesskit/src/geometry.rs` の冒頭 (kurbo に由来する部分の表示を含む) にあり、README は `AUTHORS` を著作権者の一覧と書いている
- はじめは 2 を選んだ。 実装計画の「`LICENSE-MIT` が `AUTHORS` を指すなら `AUTHORS` も」に当たらないためだったが、レビューの指摘で改めた
- 由来が分かるように、行の前にファイル名を書いた。 上流の行は書き換えていない
- 同じ理由で、`accesskit/src/lib.rs` の Chromium に由来する部分の表示 (2018 年。 `LICENSE.chromium` の年は 2015 年) を、BSD の文の前に入れた。 こちらは行の先頭の `// ` を除いた
- 誤っていた場合: 要らない行が増えるだけ

## 判断 2: compiler-builtins と libm の文の切り出し

- 選択肢:
  1. 使う部分のライセンスの文と著作権の表示だけを抜き出す
  2. 上流の `LICENSE.txt` と `libm/LICENSE.txt` を全部置く
- 選んだもの: 2
- 理由: 抜き出すと、著作権の表示を落とすおそれがある。 文書が長くなるだけで、不足は出ない

## 判断 3: 配布物の文書の「University of Illinois」の例外

- 選択肢:
  1. compiler-builtins の表示として載せる
  2. 載せない
- 選んだもの: 2
- 理由: `COPYRIGHT-library.html` のその例外はファイルの名前が空だが、同じコミットの `license-metadata.json` では `compiler/` の 2 ファイルの表示である。 compiler-builtins の表示は、その `LICENSE.txt` で載せる
- 誤っていた場合: `licenses/rust-std.txt` に表示の行を足して作り直す
