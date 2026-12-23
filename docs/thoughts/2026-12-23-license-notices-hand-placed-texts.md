# 手で置く許諾文の中身

- 日付: 2026-12-23
- 対象: f151 (#281) の `licenses/`

## 判断 1: accesskit の `AUTHORS` を載せるか

- 選択肢:
  1. MIT の文のファイルに `AUTHORS` も入れる
  2. 上流の `LICENSE-MIT` だけを置く
- 選んだもの: 2
- 理由: 実装計画は「`LICENSE-MIT` が `AUTHORS` を指すなら `AUTHORS` も」と定める。 0.25.2 のコミットの `LICENSE-MIT` は `AUTHORS` を指さず、著作権の行も持たない。 上流の文に無い行を足さない
- 残る点: `src/lib.rs` の先頭には「The AccessKit Authors」の著作権の行がある。 一覧に出るのは、BSD の文の The Chromium Authors だけである
- 誤っていた場合: `licenses/accesskit-MIT.txt` に由来の分かる 1 行と `AUTHORS` を足して作り直す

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
