# ライセンス表記 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** アプリと、実行ファイルに入る依存・フォント・標準ライブラリ・C ランタイムの許諾文を、アプリの中で読めるようにし、古くなったら CI を失敗させる。

**Architecture:** PowerShell のスクリプトが、`cargo tree` と `cargo metadata`、クレートのソース、`licenses/` の手で置いた文から `THIRD-PARTY-NOTICES.txt` を作る。 vox-app はそれを `include_str!` で埋め込み、見えている行だけを描くウィンドウで出す。 CI は同じスクリプトの `-Check` を流す。

**Tech Stack:** PowerShell 7、cargo、egui 0.38.0 (`ScrollArea::show_rows`)。 依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f151-license-notices.md` (Issue #281)、`docs/superpowers/specs/2026-12-22-phase3-export-help-design.md`

## Global Constraints

- 載せるもの・選び方・失敗させる条件は、feature doc の `## 実装範囲` を正とする。 Microsoft の C ランタイムの文は、feature doc の全文を 1 文字も変えずに使う
- スクリプトはネットに取りに行かない。 読むのは `Cargo.lock`、`rust-toolchain.toml`、`cargo` が取得したソース、`licenses/`、`LICENSE.md`、`deny.toml` だけ
- 文書に、手元のパスと作った日時を入れない。 文書と `licenses/` は UTF-8 (BOM なし)、改行は LF で書く
- 許諾文と著作権の表示を、想像で書かない。 確かめられないものがあれば、作業を止めて報告する
- 応答・文書・コメントは日本語、識別子は英語。 期待値はリテラルで書く
- コミットは `<種別>: <日本語の要約> (#281)`。 プッシュはしない

## `## 実装計画で決めること` への答え

- **依存のたどり方**: 載せるクレートは `cargo tree --locked -p vox-app -e normal,no-proc-macro --target x86_64-pc-windows-msvc --prefix none -f '{p}'` で決める。 `no-proc-macro` が、手続きマクロと、それだけから届くものを除く。 `cargo metadata` の依存のグラフは、ワークスペース全体で機能の指定をまとめるので、`-p vox-app` のビルドに入らない 4 個 (glifo、termcolor、winapi-util、zlib-rs) が混ざる。 `cargo metadata --locked --filter-platform x86_64-pc-windows-msvc` は、ライセンスの式・ソースの場所・リポジトリの URL を得るためだけに使い、名前と版で結ぶ。 `source` が null のもの (ワークスペースのクレート) は除く。 2026-12-23 の数は 170
- **許諾文のファイルの探し方**: クレートの直下のファイルだけを見る。 名前 (大文字と小文字を区別しない) が `LICENSE`・`LICENCE`・`COPYING`・`UNLICENSE` で始まるものを候補とし、`THIRD-PARTY` を含むものを除く
- **式との対応**: 名前に印があればそれで決める (`MIT`、`APACHE`・`_A2`、`BSD`、`ZLIB`、`UNICODE` など。 `MIT0`・`A2LLVM`・`CC0`・`0BSD`・`GPL` を、`MIT`・`A2`・`BSD` と取り違えない)。 印がなければ (`LICENSE`、`LICENSE.txt`、`LICENSE.md`、`COPYING`) 中身の決まった語句で見分ける。 名前で決まったファイルがある識別子には、印のないファイルを使わない。 どの識別子にも当たらない印のないファイル (選べることの案内だけのもの) は使わない。 式は `OR`・`AND`・`WITH`・括弧と、古い書き方の `/` (`OR` と同じ) を読む。 `OR` は、MIT があれば MIT だけ、なければ `deny.toml` の `allow` とそのクレートの例外にあり文が見つかったすべて。 `AND` は両辺のすべて
- **NOTICE**: Apache-2.0 の文を載せるクレートの直下に、名前が `NOTICE` で始まるファイルがあれば載せる
- **`licenses/` の形式**: 1 つの文を 1 つのファイルにする。 名前は `<対象>-<ライセンス>.txt`。 先頭に見出しの行を置き、`---` だけの行の後に文を置く。 見出しは文書に写さない
  - クレート: `対象: egui 0.38.0, eframe 0.38.0` (名前と版を `, ` で並べる)、`ライセンス: MIT` (SPDX の識別子)、`確かめた場所: <コミットで固定した URL>`
  - 標準ライブラリ: `rust-std.txt`。 `対象: Rust の標準ライブラリ 1.100.1`、`確かめた場所:`
  - C ランタイム: `ms-c-runtime.txt`。 `対象: Microsoft の C ランタイム`、`確かめた場所:`、`確かめた日: 2026-12-22`。 版は書かない
  - 1 つのクレートに、文のファイルが複数あってよい。 式の選び方で要らない文でも、`licenses/` でそのクレートを対象にしたものはすべて載せる (accesskit の Chromium 由来の部分の BSD-3-Clause)。 ただし、ソースに文のあるクレートを対象にしたファイルは「使われない文」とする。 見出しに `種類: 追加の表示` のあるファイル (ソースのファイルの中の別の許諾文) は例外で、ソースの文に加えて載せ、式を満たす文の代わりにはしない
- **文書の区切り**: 上から、(1) `Utattemix は MIT ライセンスのソフトウェアです。` と `LICENSE.md`、(2) C ランタイムの文、(3) `Utattemix は、次のソフトウェアとフォントを使っています。` と一覧、(4) 許諾文。 (1)〜(4) の間は `=` 80 文字の行。 一覧は 1 行に `名前 版 | ライセンスの式`。 並びは、クレートの名前 (序数比較) と版、その後にフォント 5 行、標準ライブラリ 1 行。 各許諾文の前は `-` 80 文字の行と `対象: 名前 版, 名前 版` の行。 文は、最初に使うものの並びの順。 同じ文は、改行の種類とファイルの末尾の改行だけをそろえて、完全に一致したときに 1 つにまとめる
- **フォントの行**: `Hack`、`Noto Emoji`、`Ubuntu Light`、`emoji-icon-font`、`egui-icons`。 版は `epaint_default_fonts` の版。 式は順に `MIT AND Bitstream-Vera`、`OFL-1.1`、`Ubuntu-font-1.0`、`MIT`、`MIT`。 文は `Hack-Regular.txt`、`OFL.txt`、`UFL.txt`、`emoji-icon-font-mit-license.txt`、`egui-icons.txt`。 クレートの `fonts/` に、表にない `.ttf` があるか、文がないときは失敗する。 `epaint_default_fonts` 自身の式の `OFL-1.1` と `Ubuntu-font-1.0` は、フォントの行で満たす
- **blake3 と symphonia**: 許諾文の `対象:` の行の下に、blake3 は `blake3 は、選べるライセンスのうち Apache-2.0 を選んだ。`、MPL-2.0 のクレートは 1 つごとに `<名前> <版> のソース: https://crates.io/crates/<名前>/<版>` を置く
- **画面の折り返し**: スクリプトは折り返さない。 画面が、開いたときに 1 度だけ、文字の幅を足して 628 px (本文の幅 640 px から、浮いて重なるスクロールバーの分を除いた幅) に収まるように分ける (空白の後で切り、なければ文字の間で切る)。 結果を持ち続け、`pixels_per_point` が変わったときだけ作り直す
- **CI の位置**: `cargo clippy` の後、`cargo test` の前。 `pwsh scripts/update-license-notices.ps1 -Check` (依存の版を変えると一覧のテストも落ちるので、作り直すコマンドが出るように先に流す)
- **確かめ方**: スクリプトは、作り物のクレートを渡す `scripts/test-license-notices.ps1` で確かめる (手元で流す。 CI には、仕様どおり 1 段だけを加える)。 できた文書と画面は Rust のテスト。 実物の依存を変える確認は、写しで 1 度行う

| 検証項目 | 確かめるもの |
| --- | --- |
| N1 | Task 2 の、別の方法で数えた一覧との比較。 Task 1 の実物の収集 |
| N2 | Task 1 の S1〜S8、Task 2 の文書のテスト |
| N3、N10 | Task 2 の文書のテスト |
| N4 | Task 1 の S9〜S12、Task 2 の文書のテスト |
| N5、N6 | Task 1 の S9〜S17、Task 2 の写しでの確認 |
| N7、N8 | Task 3 |
| N9 | Task 2・3 の文書の直しとレビュー |

## Review Focus

- 許諾文が UTF-8 でない、または BOM が付くクレート: BOM は落とす。 UTF-8 として読めなければ、名前を出して失敗する (文字化けのまま載せない)
- 式を読めない、または `deny.toml` が許すものが 1 つもないクレート: 黙って飛ばさず、名前を出して失敗する
- 同じ名前で版の違うクレート (hashbrown、miniz_oxide など): 両方の行が載り、文の対象にも版で区別して並ぶ
- 1 行がとても長い許諾文 (Hack の文は段落が 1 行): 画面で右に切れず、折り返して全部読める
- コンソールの文字コードが 932 の環境: `cargo` の出力も、文書も化けない

---

### Task 1: 一覧を作るスクリプト

**Files:**
- Create: `scripts/update-license-notices.ps1`、`scripts/test-license-notices.ps1`

**Interfaces:**
- Produces: `pwsh scripts/update-license-notices.ps1 [-Check] [-Root <フォルダ>] [-PackagesFile <json>]`
  - `-Root` の既定はリポジトリの直下。 `LICENSE.md`・`deny.toml`・`rust-toolchain.toml`・`licenses/`・`THIRD-PARTY-NOTICES.txt` をこの下で読み書きする
  - `-PackagesFile` は確かめるためのもの。 `[{ "name", "version", "license", "directory" }]` を読み、`cargo` を呼ばない
  - 引数なしは文書を書く。 `-Check` は書かずに比べる。 成功は終了コード 0、失敗は 1
  - 失敗の文は、対象の名前と、することを含む。 見つかった失敗は 1 つで止めず、まとめて出す
  - `-Check` で違いがあるときは、`pwsh scripts/update-license-notices.ps1` を流すように出す

- [ ] **Step 1: `scripts/test-license-notices.ps1` を書く**。 一時フォルダに作り物の `-Root` とクレートを作り、1 件ごとに `S1 ok` / `S1 NG: 理由` を出し、1 つでも NG なら終了コード 1。 一時フォルダは、自分が作ったものだけを消す

| 番号 | 入力 | 期待 |
| --- | --- | --- |
| S1 | `MIT OR Apache-2.0`、`LICENSE-MIT` と `LICENSE-APACHE` | MIT の文だけ |
| S2 | `Apache-2.0/MIT`、`license-mit` と `license-apache-2.0` | MIT の文だけ |
| S3 | `BSD-3-Clause OR Apache-2.0`、`LICENSE.md` (BSD の文) と `LICENSE-APACHE.md` | 両方の文 |
| S4 | `CC0-1.0 OR MIT-0 OR Apache-2.0`、`LICENSE-CC0`・`LICENSE-MIT0`・`LICENSE-APACHE` | Apache の文だけ |
| S5 | `(MIT OR Apache-2.0) AND Unicode-3.0`、3 つの文 | MIT と Unicode の文 |
| S6 | `MIT OR Apache-2.0`、`LICENSE-MIT`・`LICENSE.txt` (案内だけ)・`LICENSE-THIRD-PARTY` | `LICENSE-MIT` の文だけ |
| S7 | 著作権の年だけが違う MIT の文 2 つと、CRLF と LF だけが違う MIT の文 2 つ | 前者は 2 つとも、後者は 1 つで `対象:` に 2 つの名前 |
| S8 | `Apache-2.0` で `NOTICE` がある。 `MIT` で `NOTICE` がある | 前者だけ `NOTICE` が載る |
| S9 | 文がなく、`licenses/` にもない。 あれば成功 | 失敗し、クレートの名前が出る |
| S10 | `licenses/` の対象の版が 1.0.0 で、クレートが 1.0.1 | 失敗し、名前と両方の版が出る |
| S11 | `licenses/` に、一覧にないクレートの文。 ソースに文のあるクレートの文 | どちらも失敗し、ファイルの名前が出る |
| S12 | `rust-std.txt` の版と `rust-toolchain.toml` の版が、同じ・違う・文がない | 成功・失敗・失敗 |
| S13 | `ms-c-runtime.txt` がある・ない | 成功・失敗 |
| S14 | 作った直後の `-Check`、文書を CRLF に直した後の `-Check` | どちらも成功し、文書を書き換えない |
| S15 | 文書の 1 文字を変える、クレートを足す・外す・版を変える | `-Check` が失敗し、作り直すコマンドが出る |
| S16 | 2 回続けて作る。 クレートの並びを逆にして渡す | 3 つがバイト単位で同じ |
| S17 | 式が `Foo-1.0`。 `GPL-3.0-only`。 許諾文が UTF-8 でない | どれも失敗し、名前が出る |
| S18 | 同じ名前で版が 0.8.9 と 0.10.0 のクレート | 2 行載り、0.8.9 が先 |

- [ ] **Step 2: 流して、スクリプトがないので失敗することを見る**
- [ ] **Step 3: `update-license-notices.ps1` を書く**。 `cargo` を呼ぶときの文字コードは `scripts/check-adr.ps1` と同じ扱いにする。 書き出しは、すべて確かめた後に 1 度だけ行う
- [ ] **Step 4: S1〜S18 が通ることと、実物で流して、`licenses/` がないことだけを理由に失敗する (12 個のクレート・標準ライブラリ・C ランタイムが並ぶ) ことを確かめる**
- [ ] **Step 5: コミット** `feat: 許諾文の一覧を作るスクリプトを加える (#281)`

### Task 2: 手で置く文、一覧の文書、CI、文書

**Files:**
- Create: `licenses/*.txt`、`THIRD-PARTY-NOTICES.txt` (スクリプトが作る)、`docs/adr/0051-license-notices.md`、`crates/vox-app/tests/license_notices.rs`
- Modify: `.github/workflows/ci.yml`、`docs/tech-stack.md`、`docs/tech-spec.md`、`CLAUDE.md` (`## 開発コマンドと規約` だけ)

**上流の文** (`gh api repos/<リポジトリ>/contents/<ファイル>?ref=<コミット>` で取る。 どれもクレートの `.cargo_vcs_info.json` のコミットに文があると確かめた)

| クレート | リポジトリとコミット | ファイル |
| --- | --- | --- |
| ecolor・eframe・egui・egui-wgpu・egui-winit・emath・epaint・epaint_default_fonts 0.38.0 | emilk/egui `21a8dcf42b84f2e8cbdcfd8b2b414488535d0d67` | `LICENSE-MIT` |
| accesskit 0.25.2 | AccessKit/accesskit `f3026222559c7f5f46d8f25cb7404de68eb149f0` | `LICENSE-MIT`、`LICENSE.chromium` (`src/lib.rs` が Chromium 由来と書くため)。 `LICENSE-MIT` が `AUTHORS` を指すなら `AUTHORS` も |
| dasp_sample 0.11.0 | RustAudio/dasp `97c3bb9b2363c0b46ac1633858bf1054fd02a980` | `LICENSE-MIT` |
| profiling 1.0.18 | aclysma/profiling `8271551172eb6fa4cba47369aedd93790c623df9` | `LICENSE-MIT` |
| spirv 0.4.0+sdk-1.4.341.0 | gfx-rs/rspirv `8afc3d0ac8e158128cd1410bb2e4b4c26ab11bb4` | `LICENSE` (Apache-2.0) |

**標準ライブラリの文**: 1.100.1 の配布物の `share/doc/rust/COPYRIGHT-library.html` で確かめる。 入れるのは、標準ライブラリ自身の MIT の文と、同じ文書が挙げる中の例外のうち Windows の実行ファイルに入りうるもの (`library/core/src/unicode`、compiler-builtins、`library/backtrace`、`library/std/src/sync/mpmc`)、外部のクレートのうち `lib/rustlib/x86_64-pc-windows-msvc/lib` に `.rlib` があり vox-app にリンクされるもの (cfg-if、hashbrown、rustc-demangle)。 `test` だけが使うもの (getopts)、`proc_macro`、`profiler_builtins` は入れない。 入れたものと入れなかったものの理由を ADR に書く

- [ ] **Step 1: `licenses/` を置き、スクリプトで文書を作る。 `-Check` が通ることを見る**
- [ ] **Step 2: `crates/vox-app/tests/license_notices.rs` に、置いた文書を読むテストを書く** (改行は LF にそろえて比べる)
  - 最初の行が `Utattemix は MIT ライセンスのソフトウェアです。` で、`LICENSE.md` の全文、C ランタイムの全文、`Utattemix は、次のソフトウェアとフォントを使っています。` がこの順に出る
  - C ランタイムの文は、feature doc の全文をテストにリテラルで書いて比べる。 `licenses/ms-c-runtime.txt` の `---` の後とも同じ
  - 一覧の行の名前と版が重ならず、すべて `Cargo.lock` にある (フォントと標準ライブラリを除く)。 `cpal 0.18.2 | Apache-2.0`、`Rust の標準ライブラリ 1.100.1`、フォント 5 行がある。 `proc-macro2`・`syn`・`egui_kittest` の行がない
  - symphonia の 8 個のソースの行、blake3 の選んだライセンスの行、`The Chromium Authors` がある
  - ドライブ名のパス、`.cargo`、`Users` を含まない
- [ ] **Step 3: 写しで、N1・N5・N6 を実物で確かめる**。 (a) 一覧の名前と版を、`cargo tree` を使わない方法で数えたものと比べる (違いは 4 個のはず)。 (b) `CARGO_NET_OFFLINE=true` で作り直して同じ文書になる。 (c) 依存を足す・外す・版を変える、`rust-toolchain.toml` の版だけを変えるの 4 つで `-Check` が失敗し、出る文を報告に写す
- [ ] **Step 4: CI の段、ADR 0051、文書を書く**
  - ADR は `docs/adr/README.md` のテンプレートに従い、`- 対象クレート: なし`。 `docs/adr/README.md` に一覧の節はないので、README は変えない
  - `docs/tech-stack.md`: feature doc の `### 文書` が挙げる項目。 `docs/tech-spec.md`: CI の検査。 `CLAUDE.md`: コマンドの表に `pwsh scripts/update-license-notices.ps1` と `-Check`、CI の検査が 5 つになること
- [ ] **Step 5: コミット** `feat: 許諾文の一覧を置き CI で古さを検査する (#281)`

### Task 3: ライセンス表記のウィンドウ

**Files:**
- Create: `crates/vox-app/src/license_window.rs`、`crates/vox-app/src/app_tests/license_window.rs`
- Modify: `crates/vox-app/src/main.rs`、`app.rs`、`app/menu.rs` (`help_menu` と `MenuOutcome` だけ)、`app/dialogs.rs`、`app_tests.rs`、`app_tests/menu.rs`、`docs/spec.md`、`docs/tech-spec.md`、必要なら `docs/glossary.md`

**Interfaces:**
- Consumes: `THIRD-PARTY-NOTICES.txt` (リポジトリの直下)
- Produces: `LicenseWindow` (`Default`)、`open(&mut self)`、`show(&mut self, ctx: &egui::Context)`、`wrap_line(line: &str, max_width: f32, width: impl FnMut(char) -> f32) -> Vec<&str>`

題は `ライセンス表記`。 閉じ方と置き方は、`cache_settings_window.rs` と同じにする。 モーダルにしない。 本文は幅 640 px、高さ 480 px 以内のスクロールで、`show_rows` を使う。 どの行も同じ高さで描く。 開いているときにもう 1 度選んでも、1 つのまま。

- [ ] **Step 1: 失敗するテストを書く**
  - `wrap_line`: 1 文字の幅を 10 として、幅 50 で `"abcde"` → `["abcde"]`、`"abcdef"` → `["abcde", "f"]`、`"ab cdef"` → `["ab ", "cdef"]`、`""` → `[""]`、`"あいうえおか"` → `["あいうえお", "か"]`。 どれもつなぐと元の行に戻る
  - N7: メニューから開き、最初の行が見える。 末尾までスクロールすると、文書の最後の行が見える。 すべての行をつなぐと、埋め込んだ文書 (改行を LF にそろえたもの) と同じになる
  - 640 px を超える行がない (実物の文書と、実際のフォントで)
  - N8: 開いたまま Space で再生が始まり、音符の編集ができる。 新規と開くの後も残る。 描く本文の行の数が、実物の文書と、その 10 倍の長さの文書とで同じ
  - `m2_help_menu_items`: 無効は `使い方`・`ショートカット一覧`・`バージョン情報`。 `DISABLED_ITEMS` は 12 個
- [ ] **Step 2: 失敗を見る → 実装する → 通す**
- [ ] **Step 3: 開いた直後と末尾の画像を描き出し、日本語と英語の文が切れず重ならないことを目で見る**
- [ ] **Step 4: `docs/spec.md` のヘルプの「ライセンス表記」と、`docs/tech-spec.md` の画面を直す**
- [ ] **Step 5: コミット** `feat: ライセンス表記を開けるようにする (#281)`
