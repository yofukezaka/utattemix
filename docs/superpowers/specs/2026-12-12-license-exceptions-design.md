# 「個別に判断」区分のライセンスをクレートごとの例外で許可する (design doc)

- 日付: 2026-12-12
- 対象: `deny.toml`、`docs/adr/README.md`、ADR 0001・0003・0010
- Phase: 該当なし (ライセンス検査の設定と文書の変更。 アプリのコードと挙動は変えない)
- 起点の Issue: #30

## 背景

- `deny.toml` の `[licenses]` の `allow` は、既定の 7 つ (`MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0`) に加えて、`OFL-1.1`、`Ubuntu-font-1.0` ([ADR 0001](../../adr/0001-gui-eframe-egui.md))、`MPL-2.0` ([ADR 0003](../../adr/0003-decoder-symphonia.md))、`BSD-1-Clause` ([ADR 0010](../../adr/0010-engine-realtime.md)) を持つ。 `allow` の許可はワークスペースの依存全体に効くため、今後の依存の追加で推移的に入る MPL-2.0 などのクレートが、ADR なしに `cargo deny check licenses` を通る
- `scripts/check-adr.ps1` は直接の依存だけを見るため、推移依存で入るクレートの ADR の欠けは検出しない
- [docs/tech-stack.md](../../tech-stack.md) の `## ライセンス` は、[f050](2026-12-12-f050-tech-stack-mpl-note.md) の後、MPL-2.0、LGPL、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause を「個別に判断」区分の例に挙げ、このうち LGPL 以外を ADR で許可したと書く
- `Cargo.lock` の版で、`allow` の既定の 7 つ以外のライセンスを要するクレートは次のとおりである (オーケストレーターが `cargo metadata` で確認した)
  - `MPL-2.0`: symphonia、symphonia-core、symphonia-common、symphonia-metadata、symphonia-bundle-flac、symphonia-bundle-mp3、symphonia-codec-vorbis、symphonia-format-ogg (いずれも 0.6.1)
  - `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`: epaint_default_fonts 0.38.0
  - `BSD-1-Clause`: assert_no_alloc 1.1.2
  - r-efi 7.2.0 は `MIT OR Apache-2.0 OR LGPL-2.1-or-later` で、`OR` のため `MIT` で満たされ、例外は要らない
  - ほかに「個別に判断」区分のライセンスを持つクレートはない
- [f002](2026-12-09-f002-workspace-foundation.md) の `### ライセンス検査` は、`deny.toml` に `exceptions` と `clarify` を書かず、許可はすべて `allow` で行うと定めていた。 ADR 0001・0003 と判断記録 ([2026-12-10-f003-pcm-cache-write.md](../../thoughts/2026-12-10-f003-pcm-cache-write.md) の 8) は、この規則を理由に `exceptions` を使わなかった

## 合意要件

1. `deny.toml` の `allow` から `MPL-2.0` を外し、`[[licenses.exceptions]]` で symphonia の 8 クレート (symphonia、symphonia-core、symphonia-common、symphonia-metadata、symphonia-bundle-flac、symphonia-bundle-mp3、symphonia-codec-vorbis、symphonia-format-ogg) にだけ MPL-2.0 を許可する
2. `OFL-1.1` と `Ubuntu-font-1.0` も `allow` から外し、epaint_default_fonts にだけ許可する。 `BSD-1-Clause` も `allow` から外し、assert_no_alloc にだけ許可する
3. 例外はクレート名だけで指定し、バージョンは固定しない (版を上げるたびに `deny.toml` を直さずに済むため。 同じクレートのライセンスが変われば CI は落ちる)
4. `cargo deny check licenses` が通る。 許可していないクレートに MPL-2.0 が入ったら落ちることをテストで確かめる
5. 「個別に判断」区分のライセンスは、`allow` に足さずクレートごとの例外として許可する。 この決まりを `docs/adr/README.md` に書き、ADR 0003・0001・0010 の記述を今の設定に合わせる

## 設計

### deny.toml (合意要件 1〜4)

- `allow` は既定の 7 つだけにする。 `MPL-2.0`、`OFL-1.1`、`Ubuntu-font-1.0`、`BSD-1-Clause` を外す
- 例外は `[[licenses.exceptions]]` の表で書き、既定の 7 つ以外のライセンスは次の組だけを許可する。 例外の `allow` は、そのクレートについて `[licenses]` の `allow` に足される (cargo-deny 0.22.3 での実測。 実行した形と結果は f059 の `### deny.toml` に書く)
  - symphonia の 8 クレート: `MPL-2.0`
  - epaint_default_fonts: `OFL-1.1`、`Ubuntu-font-1.0` (`MIT OR Apache-2.0` の部分は `allow` の 7 つで満たす)
  - assert_no_alloc: `BSD-1-Clause`
- 例外はクレート名 (`crate`) だけで指定し、版を書かない。 版を上げても `deny.toml` を直さずに通り、同じクレートのライセンスが例外と `allow` で満たせないものに変われば `cargo deny check licenses` が落ちる
- `[graph]` の `targets` は変えない
- 例外を使わないと定めた f002 の `### ライセンス検査` の規則は、本設計で置き換える。 f002 の feature doc と過去の判断記録は、決めた時点の記録として直さない

### ADR の規則 (合意要件 5)

[docs/adr/README.md](../../adr/README.md) の `## 書き方` を次の規則に改める。

- `docs/tech-stack.md` の「個別に判断」区分のライセンスは、`deny.toml` の `allow` に加えず、そのライセンスを要するクレートごとに `[[licenses.exceptions]]` で許可する。 例外は版を書かずクレート名で指定する
- 例外で許可する ADR には、`- 例外で許可するライセンス: <識別子> (<クレート名>, <クレート名>)` の行を書く。 1 行に 1 つのライセンスを書き、括弧の中にそのライセンスを許可するクレートをすべて書く。 推移的に入るクレート (`- 対象クレート:` の行にないもの) も括弧の中に書く。 行は、例外で許可するクレートを持ち込む直接の依存 (そのクレート自身が直接の依存ならそのクレート) を `- 対象クレート:` に持つ ADR に書く。 この行を書いてから `deny.toml` に例外を加える
- 例外で許可するクレートを足すとき (依存の更新で同じライセンスのクレートが増えたときを含む) は、そのクレートを持ち込む直接の依存を `- 対象クレート:` に持つ ADR の行の括弧に足してから `deny.toml` の例外に加える
- 「個別に判断」区分の ADR に、配布形態と義務とその果たし方を書く規則は残す。 区分のライセンスを README に列挙せず、`docs/tech-stack.md` の区分を参照する
- 「使ってよい」「個別に判断」「使わない」のどの区分の例にもないライセンスを `allow` に加える経路 (`- 許可に加えるライセンス: <識別子>` の行) は、今の規則のまま残す。 「使わない」区分は ADR を書いても `allow` にも例外にも加えない

ADR 0001・0003・0010 は、`- 許可に加えるライセンス:` の行を `- 例外で許可するライセンス:` の行に置き換え、本文の「`allow` に加える」「`exceptions` は使わない」という記述を、例外でクレートを限って許可したという記述に改める。 ADR 0001 の、OFL-1.1 と Ubuntu-font-1.0 が「個別に判断」区分に当たらないという記述と、ADR 0010 の、BSD-1-Clause が「使ってよい」区分の例にはないが「使わない」区分には当たらないという記述も、f050 の後の `docs/tech-stack.md` に合わせて、「個別に判断」区分に当たると改める。 ADR 0010 には、README の規則が求める配布形態の記述がないため足す (ADR 0001・0003 は配布形態・義務・果たし方をすでに書いている)。 変える箇所は [f059](2026-12-12-f059-license-exceptions.md) で定める。

### 変えないもの

- `docs/tech-stack.md` は変えない。 「個別に判断」の行の「MPL-2.0、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause は ADR で許可した」は変更後も正しく、許可をクレートに限る規則は `docs/adr/README.md` と各 ADR が持つ
- `scripts/check-adr.ps1`、`.github/workflows/ci.yml`、`crates/` のコード、規約文書 (`docs/rules/`) は変えない。 CI はすでに `cargo deny check licenses` を実行しており、`deny.toml` の変更は `paths-ignore: docs/**` に当たらないため、PR で CI が動く
- ほかの ADR の「`deny.toml` の `allow` に加える識別子はない」という記述は、変更後も正しいため変えない

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| `allow` はそのままで、依存を足す PR で `cargo deny list` を確かめる手順を規約にする | 人の注意に頼るため見落としを防げない |
| 今のまま何もしない | 推移依存で入る MPL-2.0 などのクレートに気付けない問題が残る |
| BSD-1-Clause だけ全体の許可に残す (ユーザー確認時の当初案) | main にマージされた f050 ([2026-12-12-f050-tech-stack-mpl-note.md](2026-12-12-f050-tech-stack-mpl-note.md)) で `docs/tech-stack.md` が BSD-1-Clause を「個別に判断」区分として扱うようになり、合意要件 5 と食い違うため、ユーザーの確認を得て assert_no_alloc だけの許可に改めた |
| 例外にバージョンを書く | 版を上げるたびに `deny.toml` の修正が要る |

## feature doc

| feature-id | feature doc | 内容 |
| --- | --- | --- |
| f059 | [2026-12-12-f059-license-exceptions.md](2026-12-12-f059-license-exceptions.md) | `deny.toml` の「個別に判断」区分のライセンスを例外に移し、`docs/adr/README.md` に規則を書き、ADR 0001・0003・0010 を合わせる |

`deny.toml` と ADR の記述は同じ許可を表すため、食い違う期間を作らないよう 1 つの feature にまとめる。

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. `allow` から MPL-2.0 を外し、symphonia の 8 クレートにだけ例外で許可する | f059 | `### deny.toml` | 対象 |
| 2. OFL-1.1・Ubuntu-font-1.0 を epaint_default_fonts に、BSD-1-Clause を assert_no_alloc にだけ許可する | f059 | `### deny.toml` | 対象 |
| 3. 例外はクレート名だけで指定し、版を固定しない | f059 | `### deny.toml` | 対象 |
| 4. `cargo deny check licenses` が通り、許可していないクレートの MPL-2.0 で落ちる | f059 | `### deny.toml` | 対象 |
| 5. 「個別に判断」区分は例外で許可する規則を README に書き、ADR 0003・0001・0010 を合わせる | f059 | `### ADR の規則` | 対象 |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f059 「個別に判断」区分のライセンスをクレートごとの例外で許可する | #106 |
