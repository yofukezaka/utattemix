# 0051: 許諾文の一覧の作り方と CI の検査

- 日付: 2026-12-23
- 対象クレート: なし
- 状態: 採用

法的な助言ではない。 このプロジェクトの判断の記録である。

## 背景

アプリの「ライセンス表記」で、実行ファイルに入る依存ライブラリ、フォント、Rust の標準ライブラリ、Microsoft の C ランタイムの表示を読めるようにする。 依存が変わって表示が古くなったら、CI で分かるようにする。 Issue は #281 (f151)、仕様は [f151 の feature doc](../superpowers/specs/2026-12-22-f151-license-notices.md) である。 依存クレートは足さないので、対象クレートは「なし」とする。

## 確認した項目

この ADR の対象は、一覧を作る PowerShell のスクリプトと、その CI の段である。 6 項目は、これに当てはめて書く。

### Windows 対応状況と Rust との互換性

- スクリプトは PowerShell 7 で動く。 CI の `windows-latest` と、開発に使う Windows で同じものを流す
- クレートの一覧とソースの場所は、`cargo tree` と `cargo metadata` から得る。 `rust-toolchain.toml` の版の cargo を使うので、出力の形が変わるのは版を上げるときである。 読めない行があれば、スクリプトは失敗する

### メンテナンス状況

- スクリプトはこのリポジトリで保守する。 確認は `scripts/test-license-notices.ps1` (作り物のクレートを使う) を手元で流す。 CI では流さない

### ライセンス

- スクリプトは、このリポジトリの MIT ライセンスの一部である
- 依存に使えるライセンスの判断は、今までどおり `cargo deny check licenses` と [tech-stack.md](../tech-stack.md) の `## ライセンス` による。 この一覧は、使うと決めたものの表示を集めるだけである

### 処理速度と音質

- 音の処理には関わらない。 CI の段は、依存の取得とテストの後に流すので、追加の取得はない

### 既存ライブラリとの競合

- クレートは足さない。 クレートの情報から表示を集める道具を使っても、フォント、標準ライブラリ、C ランタイムの分は別に集める必要があるので、1 つのスクリプトにまとめた (そのような道具は試していない)
- `cargo deny` の検査は残す。 役割が違う (可否の判断と、表示の収集)

### 未成熟・実験的な場合のリスクと撤退方法

- 撤退は、CI の段を外し、`THIRD-PARTY-NOTICES.txt` を手で直す運用に戻すか、別の道具で同じファイルを作ることである。 アプリが使うのは、できたファイルだけである

## 決定

### 一覧の作り方

- リポジトリ直下の `THIRD-PARTY-NOTICES.txt` を、`pwsh scripts/update-license-notices.ps1` で作る。 手では直さない。 このファイルを実行ファイルに埋め込む
- スクリプトが読むのは、`Cargo.lock` (cargo を通す)、`rust-toolchain.toml`、cargo が取得したクレートのソース、`licenses/`、`LICENSE.md`、`deny.toml` だけである。 ネットに取りに行かない
- 載せるクレートは、`cargo tree -p vox-app -e normal,no-proc-macro --target x86_64-pc-windows-msvc` で決める ([判断の記録](../thoughts/2026-12-23-license-notices-collection.md))
- 許諾文の選び方と失敗の条件は、feature doc の `## 実装範囲` による。 迷った扱いは [判断の記録](../thoughts/2026-12-23-license-notices-selection-edge-cases.md) にある
- ソースに許諾文がないクレートの文は、`licenses/<対象>-<ライセンス>.txt` に置く。 見出し (`対象:`、`ライセンス:`、`確かめた場所:`)、`---` の行、文の順に書く。 文は上流のリポジトリの、コミットで固定した場所のものをそのまま使う
- `licenses/` の対象の版が使っている版と違うと失敗する。 依存の版を上げたときに、その版の上流の文を人が確かめるためである

### CI の検査

- `.github/workflows/ci.yml` の `cargo deny check licenses` の後に、`pwsh scripts/update-license-notices.ps1 -Check` を流す。 作り直した結果と置いてある文書が違えば失敗する。 改行の種類の違いは無視する
- CI は `docs/**` と `**/*.md` だけの変更では動かないので、一覧も `licenses/` の文も、`docs/` の外の `.md` でないファイルにする
- `LICENSE.md` だけを変えたときは CI が動かないので、同じ変更で一覧を作り直す

### 標準ライブラリの文

文は `licenses/rust-std.txt` に置く。 版は `rust-toolchain.toml` と同じ 1.100.1 で、版を上げると検査が失敗する。 確かめたのは、配布物の `share/doc/rust/COPYRIGHT-library.html`、`x86_64-pc-windows-msvc` 向けの `lib/rustlib` の下の `.rlib`、1.100.1 のコミット (`20ddd01716a87c0fcf06ae4752d85a4abc15bcdf`) の上流のリポジトリである。 2 つから選べるものは MIT を選ぶ。

入れたもの:

| もの | 理由 |
| --- | --- |
| 標準ライブラリ本体 (MIT) | 実行ファイルに入る |
| `library/core/src/unicode` の文字の表 (Unicode-3.0) | 配布物の文書が例外として挙げる。 実行ファイルに入りうる |
| `library/stdarch` と `library/portable-simd` | `library/core/src/lib.rs` が取り込むので、実行ファイルに入りうる。 それぞれの `LICENSE-MIT` が別の著作権の表示を持つ。 配布物の文書は名前を挙げていない |
| compiler-builtins と、その中の libm | 実行ファイルに入る。 LLVM の compiler-rt と libm に由来し、`library/compiler-builtins` の `LICENSE.txt` と `libm/LICENSE.txt` が別の著作権の表示を持つ。 配布物の文書は名前を挙げていない |
| `library/backtrace`、`library/std/src/sync/mpmc` | 配布物の文書が例外として挙げる。 実行ファイルに入りうる |
| cfg-if 1.0.4、hashbrown 0.17.1、rustc-demangle 0.1.28 | 標準ライブラリが使う外部のクレートで、`.rlib` がある |

入れなかったもの:

| もの | 理由 |
| --- | --- |
| 配布物の文書の「University of Illinois」の例外 | 文書にはファイルの名前がない。 同じコミットの `license-metadata.json` では、コンパイラーの 2 ファイル (`compiler/` の下) の表示で、標準ライブラリではない |
| `library/std/src/sys/sync/mutex/fuchsia.rs` | Windows 向けのビルドに入らない |
| getopts | `test` だけが使う |
| `proc_macro` と rustc-literal-escaper | 手続きマクロのためのもので、実行ファイルに入らない |
| `profiler_builtins` | プロファイルを取るビルドだけが使う |
| 配布物の文書の windows-link | 標準ライブラリのビルドは、木の中の代わりのもの (`library/windows_link`) を使い、本体の表示に含まれる |
| 配布物の文書の windows-sys | 標準ライブラリのビルドが使う `library/windows-sys` は空の代わりのもので、Windows 向けのビルドではコンパイルされない |
| 配布物の文書が挙げる、ほかの外部のクレート | `x86_64-pc-windows-msvc` 向けの `.rlib` がない |

### Microsoft の C ランタイムの文

- 文は `licenses/ms-c-runtime.txt` に置く。 feature doc の全文をそのまま使う。 条件と出典は [ADR 0052](0052-release-distribution.md) による
- この文には版を持たせない。 C ランタイムの版はビルドした環境で変わり、GitHub の実行環境はリポジトリを変えなくても変わりうるためである。 代わりに、確かめた場所と日付を残す。 見直すきっかけは ADR 0052 に書いてある

### フォント

- egui の既定のフォント 5 つ (Hack、Noto Emoji、Ubuntu Light、emoji-icon-font、egui-icons) を載せる。 許諾文は `epaint_default_fonts` の `fonts/` のものを使う。 中身は照合せず、ないときと空のときは失敗する
- Noto Emoji と emoji-icon-font は、今の機能の指定 (`epaint_default_fonts` の `monochrome_emoji_fonts` が無効) では実行ファイルに入らない。 それでも表示を残す。 後で UI のフォントを Noto Sans に変える可能性があり、ユーザーがこのまま残すと決めたためである (2026-12-23)

### 残る限界

- スクリプトはソースのコメントを調べない。 コメントだけに別の由来の表示を持つクレートは、気づいたものを `licenses/` に加える (accesskit の Chromium 由来の部分がその例)
- 標準ライブラリも同じで、配布物の文書と、上の表で調べた `LICENSE` のファイルより細かい、ソースの中の表示は集めていない
- 見つかっている例は、`library/core/src/slice/memchr.rs` の冒頭の表示 (rust-memchr に由来する。 `Copyright 2015 Andrew Gallant, bluss and Nicolas Koch`) で、一覧には出ない
