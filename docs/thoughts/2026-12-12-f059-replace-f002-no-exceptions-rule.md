# f059: f002 の「`exceptions` を書かない」の規則を置き換える

- 日付: 2026-12-12
- 対象: [f059](../superpowers/specs/2026-12-12-f059-license-exceptions.md) (Issue #30)、[f002](../superpowers/specs/2026-12-09-f002-workspace-foundation.md) の `### ライセンス検査`

## 経緯

- f002 は `deny.toml` に `exceptions` と `clarify` を書かないと定めた。 [2026-12-10-f003-pcm-cache-write.md](2026-12-10-f003-pcm-cache-write.md) の 8 も、この規則を理由に symphonia の MPL-2.0 を例外ではなく `allow` で許可した
- その結果、推移依存で入る MPL-2.0 などのクレートが ADR なしに `cargo deny check licenses` を通る状態になった (Issue #30)
- ユーザーは、「個別に判断」区分のライセンスをクレートごとの例外で許可する案を選んだ (f059 の design doc の合意要件 1、2、5)

## 選択肢

| 選択肢 | 内容 | 採否 |
| --- | --- | --- |
| A. f059 の design doc で f002 の規則を置き換えたと書き、f002 と既存の判断記録は書き換えない | 過去の feature doc と判断記録は、当時の記録として残す | 採る |
| B. f002 の feature doc と f003 の判断記録も書き換える | 過去の記録を今の規則に合わせる | 採らない |

## 選んだ理由

- feature doc と `docs/thoughts/` は、その時点の設計と判断の記録である。 規則が変わった経緯は、新しい design doc と本記録から追える
- f048 が ADR 0020 を書き換えずに新しい ADR で置き換えた扱いと揃う

## 確かめた事実

cargo-deny 0.22.3 で、リポジトリのルートから `cargo deny --config <一時ファイル> check licenses` を実行して確かめた。 `--config` は `check` の前に置く大域のオプションである。

| 一時ファイルの設定 | 結果 |
| --- | --- |
| `allow` を MIT、Apache-2.0、BSD-2-Clause、BSD-3-Clause、ISC、Zlib、Unicode-3.0 の 7 つにした。 `exceptions` には次を書いた: symphonia の 8 クレート (MPL-2.0)、epaint_default_fonts (OFL-1.1、Ubuntu-font-1.0)、assert_no_alloc (BSD-1-Clause) | `licenses ok`、exit 0 |
| 上の設定から、symphonia 本体の例外だけを外した | `error[rejected]`、`licenses FAILED`、exit 4 |

例外の許可は、そのクレートについて全体の `allow` に足される。
