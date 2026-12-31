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

- 音の処理には関わらない。 CI の段は、clippy で依存を取得した後に流すので、追加の取得はない

### 既存ライブラリとの競合

- クレートは足さない。 クレートの情報から表示を集める道具を使っても、フォント、標準ライブラリ、C ランタイムの分は別に集める必要があるので、1 つのスクリプトにまとめた (そのような道具は試していない)
- `cargo deny` の検査は残す。 役割が違う (可否の判断と、表示の収集)

### 未成熟・実験的な場合のリスクと撤退方法

- 撤退は、CI の段を外し、`THIRD-PARTY-NOTICES.txt` を手で直す運用に戻すか、別の道具で同じファイルを作ることである。 アプリが使うのは、できたファイルだけである

## 決定

2026-12-30: 配布物に `vox-separator.exe` と DLL を足したので、一覧の作り方を [ADR 0064](0064-separator-package.md) の `### 許諾文の集め方` で広げた。

### 一覧の作り方

- リポジトリ直下の `THIRD-PARTY-NOTICES.txt` を、`pwsh scripts/update-license-notices.ps1` で作る。 手では直さない。 このファイルを実行ファイルに埋め込む
- スクリプトが読むのは、`Cargo.lock` (cargo を通す)、`rust-toolchain.toml`、cargo が取得したクレートのソース、`licenses/`、`LICENSE.md`、`deny.toml` だけである。 ネットに取りに行かない
- 載せるクレートは、`cargo tree -p vox-app -e normal,no-proc-macro --target x86_64-pc-windows-msvc` で決める ([判断の記録](../thoughts/2026-12-23-license-notices-collection.md))
- 許諾文の選び方と失敗の条件は、feature doc の `## 実装範囲` による。 迷った扱いは [判断の記録](../thoughts/2026-12-23-license-notices-selection-edge-cases.md) にある
- ソースに許諾文がないクレートの文は、`licenses/<対象>-<ライセンス>.txt` に置く。 見出し (`対象:`、`ライセンス:`、`確かめた場所:`)、`---` の行、文の順に書く。 文は上流のリポジトリの、コミットで固定した場所のものをそのまま使う
- `licenses/` の対象の版が使っている版と違うと失敗する。 依存の版を上げたときに、その版の上流の文を人が確かめるためである
- ソースのファイルの中に書かれた別の許諾文は、見出しに `種類: 追加の表示` を足して `licenses/` に置く。 印のある文は、ソースに文のあるクレートでも「使われない文」にせず、ソースの文に加えて載せる。 式を満たす文の代わりにはしない。 対象のクレートと版、見出しのライセンスと中身の照合は、ほかの文と同じく確かめる。 知らない `種類:` の値は失敗させる

### CI の検査

- `.github/workflows/ci.yml` の `lint-and-bin` ジョブの `cargo clippy` の後に、`pwsh scripts/update-license-notices.ps1 -Check` を流す。 作り直した結果と置いてある文書が違えば失敗する。 改行の種類の違いは無視する
- 依存の版を変えたり外したりすると一覧の中身のテストも落ちるが、失敗しても残りの検査を流し、一覧の中身のテストは別のジョブ (`test-integration`) なので、順番によらず、作り直すコマンドが出る。 clippy の後に流すのは、依存の取得が済んでいるようにするためである
- CI は `docs/**` と `**/*.md` だけの変更では動かないので、一覧も `licenses/` の文も、`docs/` の外の `.md` でないファイルにする
- `LICENSE.md` だけを変えたときは CI が動かないので、同じ変更で一覧を作り直す

### ソースのファイルの中の許諾文

2026-12-23 に、一覧の 170 個のクレートの、Windows 向けにコンパイルされるソースを調べた。 `cargo build -p vox-app` の後に rustc が書く `.d` から集めた 3063 本と、blake3 のアセンブリを、許諾の文の書き出し (`Permission is hereby granted`、`Redistribution and use in source and binary forms`、`This software is provided 'as-is'`、`Permission to use, copy, modify` など) と、著作権や由来を示す語 (`Copyright`、`©`、`derived from`、`ported from` など) で検索した。

載せる基準:

- ソースに許諾の条件の文が書かれていて、その文が一覧に出ていないものは載せる。 著作権者の名前がほかの文 (musl の要約など) に出ていても、条件の文が出ていなければ載せる。 `moxcms`、`pxfm`、`assert_no_alloc` のソースの文は、それぞれの `LICENSE` のファイルの文が一覧にあるので足さない
- 第三者の著作権の行があり、ファイルが許諾の名前 (SPDX の行やライセンスの名前) を示すものは、条件の文がなくても、ソースの表示をそのまま置き、その後にそのライセンスの全文を並べて載せる (2 つから選べるものは MIT)。 同じ著作権者の表示と許諾の文が一覧にあるものは足さない
- 由来の記述だけで、著作権の行がないものは載せない。 クレートの著作者がクレートのライセンスで配ると表明していて、ソースに載せる表示がないためである。 由来の先の許諾文は調べに行かない。 上流のリポジトリに別の許諾文のファイルがあると分かっているもの (accesskit の Chromium 由来の部分) は載せる
- クレート自身の著作者の行 (`the Kurbo Authors` など) は、別の由来の表示として扱わない

足したもの:

| クレート | ソースのファイル | 文 | 見出しの識別子 |
| --- | --- | --- | --- |
| tracing-subscriber 0.3.23 | `src/fmt/time/datetime.rs` の冒頭 | musl の著作権の表示と許諾文の全体 ([ADR 0024](0024-core-tracing.md)) | MIT |
| cursor-icon 1.2.0 | `src/lib.rs` | W3C の表示と許諾文 | W3C-20150513 |
| winit 0.30.13 | `src/keyboard.rs` | W3C の表示と許諾文 | W3C-20150513 |
| libm 0.2.16 | `src/math/` の多くのファイル | Sun Microsystems の表示と許諾の文 (4 とおり) | SunPro |
| libm 0.2.16 | `src/math/exp2.rs`、`exp2f.rs` | David Schultz の表示と許諾文 | BSD-2-Clause |
| libm 0.2.16 | `src/math/cbrt.rs` | Alexei Sibidanov の表示 (CORE-MATH に由来する) と、libm の `LICENSE.txt` の MIT の全文 | MIT |
| image 0.25.10 | `src/lib.rs` | Guillaume Gomez の表示と、由来の doc-comment の上流の `LICENSE` の全文 | MIT |
| serde_json 1.0.157 | `src/lexical/mod.rs` | Alexander Huszagh の表示と、serde_json の `LICENSE-MIT` の全文 | MIT |

`W3C-20150513` と `SunPro` は、クレートのライセンスの式には出ないので `cargo deny` は見ない。 どちらも、表示を残せば複製・変更・配布を認める文なので、MIT で配布するアプリに入れられると判断し、ソースの中の表示に限って認めた ([tech-stack.md](../tech-stack.md) の「個別に判断」)。

見つけたが、足さなかったもの:

| もの | クレートと場所 |
| --- | --- |
| 著作権の行があるが、同じ著作権者の表示と許諾の文が一覧にある | harfrust の `src/unicode/emoji_table.rs` (`© 2026 Unicode®, Inc.`。 `unicode-properties` などの分の表示と Unicode-3.0 の文が載る)、arrayvec の `src/char.rs` などの `The Rust Project Developers` の行 |
| 由来の記述だけ | skrifa (FreeType)、harfrust (HarfBuzz)、kurbo (fonttools、lyon)、vello_common と vello_cpu (Skia、tiny-skia、kurbo、blurrr)、png (stb、oxipng、公開ドメインの実装)、epaint (lyon_geom、cosmic-text)、emath (AHEasing)、egui-wgpu (シェーダー)、naga (hexf、ndarray-image)、regex-lite (bstr)、serde_json (rust-lexical)、read-fonts (ttf-parser、Skia、fonttools)、hashbrown (SwissTable)、zmij、winit (druid、Chromium、Rust の標準ライブラリ)、tracing-subscriber (hyper の http)、libm (std-detect、hexfloat2)、blake3、smallvec、once_cell、libc、memchr (Rust の標準ライブラリなど) |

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
| `library/core/src/slice/memchr.rs` の冒頭の表示 | rust-memchr に由来する (`Copyright 2015 Andrew Gallant, bluss and Nicolas Koch`)。 1 行の著作権の表示だが、`core` の一部なので載せる |
| compiler-builtins の libm のソースの中の Sun Microsystems の表示 (2 とおり) | `x86_64-pc-windows-msvc` 向けの `libcompiler_builtins` の `.rlib` に、この表示を持つファイル (`k_cos.rs` など 8 本) のパスが入っている。 `LICENSE.txt` の要約には許諾の条件の文がない |

入れなかったもの:

| もの | 理由 |
| --- | --- |
| 配布物の文書の「University of Illinois」の例外 | 文書にはファイルの名前がない。 同じコミットの `license-metadata.json` では、コンパイラーの 2 ファイル (`compiler/` の下) の表示で、標準ライブラリではない |
| `library/std/src/sys/sync/mutex/fuchsia.rs` | Windows 向けのビルドに入らない |
| compiler-builtins の libm の `cbrt.rs` の表示 (Alexei Sibidanov) | `x86_64-pc-windows-msvc` 向けの `libcompiler_builtins` の `.rlib` に `cbrt` の名前がなく、コンパイルされない |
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

- スクリプトはソースのコメントを調べない。 ソースの中の許諾文は、上の調べ方で一度調べたもので、依存を足したときは検査が気づかない。 版を上げたときは、`licenses/` に文のあるクレートだけが版の違いで失敗する
- 語句で検索したので、ほかの言い回しの文は見落としうる
- 標準ライブラリのソースは、全体を調べていない。 載せたのは、配布物の文書、上の表で調べた `LICENSE` のファイル、気づいたソースの中の表示である
