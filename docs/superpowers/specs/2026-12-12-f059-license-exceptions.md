# f059: 「個別に判断」区分のライセンスをクレートごとの例外で許可する (feature doc)

- 日付: 2026-12-12
- design doc: [2026-12-12-license-exceptions-design.md](2026-12-12-license-exceptions-design.md)
- type: chore
- 対象ファイル: `deny.toml`、`docs/adr/README.md`、`docs/adr/0001-gui-eframe-egui.md`、`docs/adr/0003-decoder-symphonia.md`、`docs/adr/0010-engine-realtime.md`
- 依存: なし

## 目的

`deny.toml` の `allow` にある「個別に判断」区分のライセンス (`MPL-2.0`、`OFL-1.1`、`Ubuntu-font-1.0`、`BSD-1-Clause`) を、それを要するクレートだけへの例外に移す。 今後の依存の追加で推移的に入るクレートが、ADR なしにこれらのライセンスで `cargo deny check licenses` を通らないようにする。 あわせて、この規則を `docs/adr/README.md` に書き、ADR 0001・0003・0010 の記述を新しい設定に合わせる。 アプリのコードと挙動は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. `allow` から MPL-2.0 を外し、symphonia の 8 クレートにだけ例外で許可する | `### deny.toml` | 対象 | V1、V2、V5 |
| 2. OFL-1.1・Ubuntu-font-1.0 を epaint_default_fonts に、BSD-1-Clause を assert_no_alloc にだけ許可する | `### deny.toml` | 対象 | V1、V2 |
| 3. 例外はクレート名だけで指定し、版を固定しない | `### deny.toml` | 対象 | V3、V6 |
| 4. `cargo deny check licenses` が通り、許可していないクレートの MPL-2.0 で落ちる | `### deny.toml` | 対象 | V4、V5 |
| 5. 「個別に判断」区分は例外で許可する規則を README に書き、ADR 0003・0001・0010 を合わせる | `### ADR の README`、`### ADR 0001・0003・0010` | 対象 | V7、V8 |

## 変更内容

### deny.toml

- `[licenses]` の `allow` を、`MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0` の 7 つだけにする。 `MPL-2.0`、`OFL-1.1`、`Ubuntu-font-1.0`、`BSD-1-Clause` を外す
- `[[licenses.exceptions]]` の表で、次の組だけを許可する。 各表は `crate = "<クレート名>"` と `allow = [...]` で書き、版を書かない
  - `MPL-2.0`: symphonia、symphonia-core、symphonia-common、symphonia-metadata、symphonia-bundle-flac、symphonia-bundle-mp3、symphonia-codec-vorbis、symphonia-format-ogg
  - `OFL-1.1` と `Ubuntu-font-1.0`: epaint_default_fonts
  - `BSD-1-Clause`: assert_no_alloc
- 例外の `allow` は、そのクレートについて `[licenses]` の `allow` に足される。 epaint_default_fonts の `(MIT OR Apache-2.0)` の部分は `[licenses]` の `allow` で満たし、例外には `OFL-1.1` と `Ubuntu-font-1.0` だけを書く
- 上の挙動の根拠は、オーケストレーターが 2026-12-12 に行った実測である。 cargo-deny 0.22.3 で、リポジトリのルートから `cargo deny --config <一時ファイル> check licenses` を実行した (`--config` は `check` の前に置く大域のオプションで、`cargo deny check --config ...` は引数エラーになる)。 一時ファイルは、`allow` を既定の 7 つにし、`[licenses]` の中に `exceptions = [ { crate = "symphonia", allow = ["MPL-2.0"] }, ... ]` の配列で上の 10 クレートの例外を書いたものである
  - この設定では `licenses ok` を出し、exit 0 で終わった。 epaint_default_fonts の `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` は、例外に既定の 7 つを足さずに満たされた
  - 同じ設定から symphonia の例外だけを外すと、`error[rejected]: failed to satisfy license requirements` と `rejected: license is not explicitly allowed`、`licenses FAILED` を出し、exit 4 で終わった
- `[graph]` の `targets = ["x86_64-pc-windows-msvc"]` と、`[licenses]` のほかの設定は変えない。 `clarify` は書かない
- cargo-deny は依存クレートではなく外部ツール (CI と手元は 0.22.3) で、`[[licenses.exceptions]]` の書式は cargo-deny の文書に従う

### ADR の README

`docs/adr/README.md` の `## 書き方` に、次の規則を書く。

- `docs/tech-stack.md` の「個別に判断」区分のライセンスは、`deny.toml` の `allow` に加えず、そのライセンスを要するクレートごとに `[[licenses.exceptions]]` で許可する。 例外は版を書かずクレート名で指定する
- 例外で許可する ADR には、`- 例外で許可するライセンス: <識別子> (<クレート名>, <クレート名>)` の行を書く。 1 行に 1 つのライセンスを書き、括弧の中にそのライセンスを許可するクレートをすべて書く。 `- 対象クレート:` の行にない、推移的に入るクレートも括弧の中に書く。 行は、例外で許可するクレートを持ち込む直接の依存 (そのクレート自身が直接の依存ならそのクレート) を `- 対象クレート:` に持つ ADR に書く。 `<識別子>` の書き方は `- 許可に加えるライセンス:` の行と同じとする
- この行を書いてから `deny.toml` に例外を加える。 例外で許可するクレートを足すとき (依存の更新で同じライセンスのクレートが増えたときを含む) も、先に、そのクレートを持ち込む直接の依存を `- 対象クレート:` に持つ ADR の行の括弧に足す
- 「個別に判断」区分の ADR に、配布形態と、そのライセンスが課す義務とその果たし方を書く規則は残す。 今の「(MPL-2.0、LGPL)」の列挙は消し、区分に当たるライセンスは README の中で列挙せず `docs/tech-stack.md` の区分を参照する
- 既存の `- 許可に加えるライセンス: <識別子>` の行の規則は、「使ってよい」「個別に判断」「使わない」のどの区分の例にもないライセンスを `allow` に加えるときの規則として残す
- 「使わない」区分は、ADR を書いても `allow` にも例外にも加えない

`## 検査` と `## テンプレート` は変えない。

### ADR 0001・0003・0010

3 つの ADR を、例外でクレートを限って許可したという記述に合わせる。 次の行と記述が変える対象である。 `- 対象クレート:` の行、確かめた版・API・義務の内容は変えない。

| ADR | 変える箇所 | 変えた後の内容 |
| --- | --- | --- |
| 0001 | 冒頭の `- 許可に加えるライセンス: OFL-1.1` と `- 許可に加えるライセンス: Ubuntu-font-1.0` の 2 行 | `- 例外で許可するライセンス: OFL-1.1 (epaint_default_fonts)` と `- 例外で許可するライセンス: Ubuntu-font-1.0 (epaint_default_fonts)` |
| 0001 | `### ライセンス` の、OFL-1.1 と Ubuntu-font-1.0 が「個別に判断」区分 (MPL-2.0、LGPL) に当たらないとする記述 | 2 つは `docs/tech-stack.md` の「個別に判断」区分に当たり、「使わない」区分には当たらない |
| 0001 | `### ライセンス` の「`allow` に加える。 `exceptions` は使わない」と、`## 決定` の「`allow` に加える」 | `deny.toml` の例外で epaint_default_fonts にだけ許可する |
| 0003 | 冒頭の `- 許可に加えるライセンス: MPL-2.0` | `- 例外で許可するライセンス: MPL-2.0 (<symphonia の 8 クレート>)` |
| 0003 | `### ライセンス` の「`allow` に `MPL-2.0` を加える。 `exceptions` は使わない」と、`## 決定` の「`allow` に `MPL-2.0` を加える」 | `deny.toml` の例外で symphonia の 8 クレートにだけ許可する |
| 0010 | 冒頭の `- 許可に加えるライセンス: BSD-1-Clause` | `- 例外で許可するライセンス: BSD-1-Clause (assert_no_alloc)` |
| 0010 | `### ライセンス` の「`allow` に `BSD-1-Clause` を加える (この ADR の `- 許可に加えるライセンス: BSD-1-Clause`)」と、`## 決定` の「`allow` に加える」 | `deny.toml` の例外で assert_no_alloc にだけ許可する (この ADR の `- 例外で許可するライセンス:` の行) |
| 0010 | `### 未成熟・実験的な場合のリスクと撤退方法` の「`deny.toml` の `BSD-1-Clause` を消す」 | `deny.toml` の assert_no_alloc の例外を消す |
| 0010 | `### ライセンス` の、BSD-1-Clause が「使ってよい」区分の例にはないが「使わない」区分には当たらないとする記述 | BSD-1-Clause は `docs/tech-stack.md` の「個別に判断」区分に当たり、「使わない」区分には当たらない |
| 0010 | `### ライセンス` (足す記述) | 配布形態の記述を足す。 アプリは MIT のオープンソースとして、ソースを公開リポジトリで、バイナリをインストーラー (MSI) とポータブル ZIP で配布し (`docs/tech-stack.md` の `## 配布`)、assert_no_alloc は改変せずに静的リンクで実行ファイルに入る |

- README の「配布形態と、そのライセンスが課す義務とその果たし方」の規則に照らすと、ADR 0003 は 3 つとも書いてある。 ADR 0001 も、配布形態 (フォントのファイルを改変せずにバイナリに含めて配布する)、義務 (OFL-1.1 と Ubuntu-font-1.0 の再配布の条件)、果たし方 (THIRD-PARTY-NOTICES にライセンス表記を含める) を書いてあり、足す記述はない。 ADR 0010 は義務と果たし方を書いてあるが配布形態がないため、上の表の最後の行で足す
- 冒頭の「義務の内容は変えない」は、すでに書いてある義務と果たし方の記述を変えないという意味である。 ADR 0010 の配布形態は新しく足す記述で、義務と果たし方の記述は変えない
- 0003 の `<symphonia の 8 クレート>` は、`### deny.toml` の 8 つのクレート名をすべて書く
- 3 つの ADR の `### ライセンス` には、許可を `allow` 全体ではなく例外のクレートに限った理由 (推移的に入るクレートが ADR なしに通らないようにするため) と、本 feature の design doc へのリンクを書く

### 変えないもの

- `docs/tech-stack.md`、`scripts/check-adr.ps1`、`.github/workflows/ci.yml`、`crates/` のコード、規約文書 (`docs/rules/`)、ほかの ADR、f002 の feature doc、過去の判断記録 (`docs/thoughts/` の既存のファイル) は変えない
- このほかに差分に含まれてよいのは、本 feature の実装ステージで新しく作る実装計画 (`docs/superpowers/plans/` の下の新しいファイル) と判断記録 (`docs/thoughts/` の下の新しいファイル) だけである
- 検証のために作る一時的なクレートや設定は、ワークスペースの依存のグラフに MPL-2.0 などの「個別に判断」区分のクレートを足さない (足すと CI の `cargo deny check licenses` が落ちる)

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| V1 | `deny.toml` の `[licenses]` の `allow` が既定の 7 つちょうどで、`MPL-2.0`、`OFL-1.1`、`Ubuntu-font-1.0`、`BSD-1-Clause` を含まない | 識別子が `allow` にあるかないか | 1、2 |
| V2 | `deny.toml` の例外のうち、既定の 7 つ以外のライセンスとクレートの組が `### deny.toml` の組 (symphonia の 8 クレートに `MPL-2.0`、epaint_default_fonts に `OFL-1.1` と `Ubuntu-font-1.0`、assert_no_alloc に `BSD-1-Clause`) ちょうどで、ほかにない。 例外の対象のクレートが、この 10 クレートのほかにない | クレートとライセンスの組が例外にあるかないか | 1、2 |
| V3 | `deny.toml` の各例外に版の指定がない | なし | 3 |
| V4 | リポジトリの `deny.toml` で `cargo deny check licenses` が成功する | なし | 4 |
| V5 | `MPL-2.0` を持つクレートが例外にないと `cargo deny check licenses` が失敗し、例外にあると成功する。 変更後のリポジトリの `deny.toml` の `[licenses]` と同じ内容の設定で、クレートの名前だけを変えて両側を確かめる | クレートが `MPL-2.0` の例外にあるかないか | 1、4 |
| V6 | 例外にあるクレートが、例外と `allow` のどちらでも満たせないライセンスを持つと `cargo deny check licenses` が失敗する。 例外に書いたライセンスを持つ場合は成功する。 変更後のリポジトリの `deny.toml` の `[licenses]` と同じ内容の設定で、クレートのライセンスだけを変えて両側を確かめる | クレートのライセンスが例外と `allow` で満たせるか満たせないか | 3 |
| V7 | `docs/adr/README.md` の `## 書き方` に、`### ADR の README` の規則 (「個別に判断」区分は例外で許可すること、`- 例外で許可するライセンス:` の行の書式と書く時点、区分を `docs/tech-stack.md` で参照すること、`- 許可に加えるライセンス:` の行を区分の例にないライセンスに残すこと、「使わない」区分を加えないこと) がすべて書かれている | なし | 5 |
| V8 | ADR 0001・0003・0010 が `### ADR 0001・0003・0010` の表の各箇所を変えた後の内容になり、3 つの ADR に `- 許可に加えるライセンス:` の行と、`allow` に加える・`exceptions` は使わないとする記述が残っていない (ADR 0010 の rtrb と arc-swap についての「`deny.toml` の `allow` に加える識別子はない」のような、`allow` に加えるものがないとする否定の記述は除く)。 各 ADR の `- 例外で許可するライセンス:` の行のクレートとライセンスの組が、`deny.toml` の例外のうち既定の 7 つ以外のライセンスとクレートの組と一致する | 既定の 7 つ以外のライセンスとクレートの組が、ADR の行と `deny.toml` の例外で一致するかしないか | 5 |
| V9 | 変更の差分に含まれるファイルが、本 doc の対象ファイルと `### 変えないもの` が認める新しいファイルだけである | 差分が認めた範囲の内か外か | 1、2、5 |

## 受け入れ条件

1. `## 検証項目` の V1〜V9 をすべて満たす

## 実装計画で決めること

- V1〜V9 を確かめる手段 (`cargo test` か、受け入れ条件の検証コマンドか)、そのコマンドと期待値
- V5・V6 で `cargo deny check licenses` を失敗させる入力の作り方 (リポジトリの外の一時的なワークスペース、`deny.toml` の一時的な書き換えなど) と、その入力を後始末する方法
- cargo-deny が出す警告 (使われない許可・使われない例外) の扱い。 警告を検証で許容するかどうかの扱いに限り、`cargo deny check licenses` の成否を変える設定は `deny.toml` に加えない
- `deny.toml` のコメント (各例外の出典の ADR を示すものなど) の置き場所と文面、例外の表の並び順
- `docs/adr/README.md` と 3 つの ADR の文面の言い回しと、節の中の配置
- ADR の改訂を示す書き方 (冒頭の `- 日付:` の扱いなど)

## 範囲外

- `docs/tech-stack.md` の「個別に判断」の行 (「ADR で許可した」は変更後も正しいため)
- 推移依存の ADR の欠けを `scripts/check-adr.ps1` で検出すること
- LGPL を許可すること (r-efi は `OR` の選択肢の `MIT` で満たされ、例外は要らない)
- THIRD-PARTY-NOTICES の作成
