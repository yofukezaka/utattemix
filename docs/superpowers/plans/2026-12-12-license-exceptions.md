# 「個別に判断」区分のライセンスをクレートごとの例外で許可する 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development で実行する。 手順はチェックボックス (`- [ ]`) で追う。

**Goal:** `deny.toml` の `allow` から「個別に判断」区分の 4 ライセンスを外し、それを要するクレートだけへの `[[licenses.exceptions]]` に移す。 規則を `docs/adr/README.md` に書き、ADR 0001・0003・0010 を合わせる。

**Architecture:** 設定ファイルと文書だけの変更。 コードは変えない。 検証は `cargo deny check licenses` と、リポジトリの外の一時的なワークスペースでの `cargo deny --config <一時ファイル> check licenses` で行う。

**Tech Stack:** cargo-deny 0.22.3 (外部ツール)、PowerShell 7

- Issue: #106
- feature doc: `docs/superpowers/specs/2026-12-12-f059-license-exceptions.md`
- design doc: `docs/superpowers/specs/2026-12-12-license-exceptions-design.md`

## 実装計画で決めること への答え

### V1〜V9 を確かめる手段

`cargo test` は使わない (Rust のコードを変えないため)。 すべて検証コマンドと目視で確かめ、完了報告に出力を貼る。

| ID | 手段 | 期待値 |
| --- | --- | --- |
| V1 | `Select-String -Path deny.toml -Pattern '"(MPL-2.0\|OFL-1.1\|Ubuntu-font-1.0\|BSD-1-Clause)"'` で、ヒットした行がすべて `[[licenses.exceptions]]` の表の中の `allow` の行であることを確かめる。 `[licenses]` の `allow` の配列を目視し、要素が `"MIT"`, `"Apache-2.0"`, `"BSD-2-Clause"`, `"BSD-3-Clause"`, `"ISC"`, `"Zlib"`, `"Unicode-3.0"` の 7 つちょうどであることを確かめる | `[licenses]` の `allow` に 4 つのどれもない。 要素は 7 つ |
| V2 | `Select-String -Path deny.toml -Pattern '^crate = '` の出力 | 10 行。 クレート名は symphonia、symphonia-core、symphonia-common、symphonia-metadata、symphonia-bundle-flac、symphonia-bundle-mp3、symphonia-codec-vorbis、symphonia-format-ogg、epaint_default_fonts、assert_no_alloc のちょうど 10 個 |
| V2 (組) | 各表の `allow` を目視 | symphonia の 8 表は `["MPL-2.0"]`、epaint_default_fonts は `["OFL-1.1", "Ubuntu-font-1.0"]`、assert_no_alloc は `["BSD-1-Clause"]` |
| V3 | `Select-String -Path deny.toml -Pattern 'version\|@'` | 出力なし (コメントにも `version` と `@` を書かない) |
| V4 | リポジトリのルートで `cargo deny check licenses` | `licenses ok`、exit 0 |
| V5 | 下の `### V5・V6 の一時的なワークスペース` の手順 V5-a・V5-b | V5-a は `licenses FAILED`・exit 0 以外 (実測では 4)、V5-b は `licenses ok`・exit 0 |
| V6 | 同じく V6-a・V6-b | V6-a は `licenses FAILED`・exit 0 以外、V6-b は `licenses ok`・exit 0 |
| V7 | `docs/adr/README.md` の `## 書き方` を目視し、`### ADR の README` の 6 つの箇条がすべて書かれていることを箇条ごとに確かめる。 `Select-String -Path docs/adr/README.md -Pattern 'MPL-2.0、LGPL'` が出力なし | 6 つすべてある。 列挙が残っていない |
| V8 | `Select-String -Path docs/adr/0001-gui-eframe-egui.md,docs/adr/0003-decoder-symphonia.md,docs/adr/0010-engine-realtime.md -Pattern '許可に加えるライセンス\|exceptions. は使わない\|allow. に加える'` | 出力は 0010 の rtrb・arc-swap の「`deny.toml` の `allow` に加える識別子はない」の 1 行だけ |
| V8 (組) | `Select-String -Path docs/adr/*.md -Pattern '^- 例外で許可するライセンス:'` | 4 行。 0001 に `OFL-1.1 (epaint_default_fonts)` と `Ubuntu-font-1.0 (epaint_default_fonts)`、0003 に `MPL-2.0 (` + symphonia の 8 クレート + `)`、0010 に `BSD-1-Clause (assert_no_alloc)`。 V2 の組と一致する |
| V9 | `git fetch origin main` のあと `git diff --name-only origin/main...HEAD` | `deny.toml`、`docs/adr/README.md`、`docs/adr/0001-gui-eframe-egui.md`、`docs/adr/0003-decoder-symphonia.md`、`docs/adr/0010-engine-realtime.md`、`docs/superpowers/plans/2026-12-12-license-exceptions.md` だけ (判断記録を足した場合は `docs/thoughts/` の新しいファイルも可) |

### V5・V6 の一時的なワークスペース

- 置き場所はリポジトリの外 (実装者のセッションの scratchpad ディレクトリの下の `probe106/`) とする。 リポジトリのワークスペースの依存のグラフには何も足さない
- 構成
  - `probe106/probe-root/Cargo.toml`: `name = "probe-root"`、`license = "MIT"`、`publish = false`、`[dependencies] probe-dep = { path = "../probe-dep" }`、空の `[workspace]` の表 (親のワークスペースに入らないようにする)
  - `probe106/probe-dep/Cargo.toml`: `name = "probe-dep"`、`license = "MPL-2.0"`、`publish = false`
  - 両方に空の `src/lib.rs`
  - `probe106/deny.toml`: 変更後のリポジトリの `deny.toml` の `[graph]` と `[licenses]` の `allow` をそのまま写し、`[[licenses.exceptions]]` を 1 表だけ書く
- 実行は `probe106/probe-root` で `cargo deny --config ../deny.toml check licenses` (`--config` は `check` の前に置く)。 exit code は `$LASTEXITCODE` で確かめる
- V5 (クレートの名前だけを変える。 `probe-dep` の `license = "MPL-2.0"`)
  - V5-a: 例外の表が `crate = "probe-other"`、`allow = ["MPL-2.0"]` → 失敗
  - V5-b: 例外の表が `crate = "probe-dep"`、`allow = ["MPL-2.0"]` → 成功
- V6 (クレートのライセンスだけを変える。 例外の表は `crate = "probe-dep"`、`allow = ["MPL-2.0"]`)
  - V6-a: `probe-dep` の `license = "GPL-3.0-only"` → 失敗
  - V6-b: `probe-dep` の `license = "MPL-2.0"` → 成功
- path の依存が cargo-deny の検査の対象にならず V5-a・V6-a が成功してしまう場合は、検証の作り方の誤りであり、作業を止めて BLOCKED で報告する (deny.toml の設定を変えて合わせない)
- 後始末: 4 つの実行が終わったら `probe106/` を丸ごと消す。 `target/` もその中にできるため一緒に消える

### cargo-deny の警告の扱い

- 使われない許可 (`license-not-encountered`) と使われない例外 (`unnecessary exception` など) の警告は、V4 の判定に含めない。 成否は `licenses ok`/`licenses FAILED` と exit code で判定する
- ただしリポジトリの `deny.toml` に対する V4 で、10 クレートのどれかに「使われない例外」の警告が出た場合は、クレート名の誤記の疑いがあるため完了報告に書き、オーケストレーターの判断を仰ぐ
- 警告を抑える設定 (`unused-allowed-license` など) は `deny.toml` に加えない

### deny.toml のコメントと並び順

- `[licenses]` の `allow` の上に、「docs/tech-stack.md の「個別に判断」区分のライセンスはここに加えず、下の例外でクレートごとに許可する (docs/adr/README.md)」の 1 行のコメントを置く
- 例外の表は ADR の番号順に並べる: epaint_default_fonts (0001)、symphonia の 8 クレート (0003)、assert_no_alloc (0010)
- 各 ADR のまとまりの直前に、出典の 1 行のコメントを置く。 文面は既存のコメントを引き継ぐ
  - `# eframe の既定のフォント (epaint_default_fonts)。 docs/adr/0001-gui-eframe-egui.md`
  - `# symphonia (FLAC・MP3・OGG Vorbis のデコード)。 docs/adr/0003-decoder-symphonia.md`
  - `# assert_no_alloc (コールバックの確保の検出)。 docs/adr/0010-engine-realtime.md`
- symphonia の 8 表の並びは feature doc の列挙順 (symphonia、symphonia-core、symphonia-common、symphonia-metadata、symphonia-bundle-flac、symphonia-bundle-mp3、symphonia-codec-vorbis、symphonia-format-ogg)
- 書式は `[[licenses.exceptions]]` の表の配列とする (`crate = "..."` と `allow = [...]` の 2 行)

### docs/adr/README.md の文面と配置

`## 書き方` の最後の 2 つの箇条 (`- 許可に加えるライセンス:` の箇条と、「使わない」・「個別に判断」の箇条) を、次の 4 つの箇条に置き換える。 ほかの箇条と `## 検査`・`## テンプレート` は変えない。

```markdown
- `docs/tech-stack.md` の `## ライセンス` の「個別に判断」区分に当たるライセンスは、`deny.toml` の `allow` に加えず、そのライセンスを要するクレートごとに `[[licenses.exceptions]]` で許可する。 例外は版を書かず、クレート名で指定する。 `allow` に加えると、あとから推移的に入るクレートが ADR なしに検査を通ってしまうためである。
  - 例外で許可する ADR には、`- 例外で許可するライセンス: <識別子> (<クレート名>, <クレート名>)` の行を書く。 1 行に 1 つのライセンスを書き、括弧の中に、そのライセンスを例外で許可するクレートをすべて書く。 `- 対象クレート:` の行にない、推移的に入るクレートも括弧の中に書く。 `<識別子>` の書き方は、下の `- 許可に加えるライセンス:` の行と同じとする。
  - この行は、例外で許可するクレートを持ち込む直接の依存 (そのクレート自身が直接の依存なら、そのクレート) を `- 対象クレート:` に持つ ADR に書く。
  - この行を書いてから `deny.toml` に例外を加える。 例外で許可するクレートを足すとき (依存の更新で同じライセンスのクレートが増えたときを含む) も、先に、そのクレートを持ち込む直接の依存を `- 対象クレート:` に持つ ADR の行の括弧に足す。
  - 「個別に判断」区分のライセンスを例外で許可する ADR には、配布形態と、そのライセンスが課す義務 (ソースの開示の範囲など) とその果たし方を書く。
- `docs/tech-stack.md` の「使ってよい」「個別に判断」「使わない」のどの区分の例にもないライセンスを `deny.toml` の `allow` に加える ADR には、`- 許可に加えるライセンス: <識別子>` の行を書く。 `<識別子>` は SPDX 識別子、または `LicenseRef-` で始まる識別子とする。 1 行に 1 つ書き、複数のライセンスを加えるときは行を分ける。 この行を書いてから `allow` に加える。 `allow` の既定は 7 つ (`MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0`) である。
- `docs/tech-stack.md` の「使わない」区分に当たるライセンスは、ADR を書いても `allow` にも例外にも加えない。
```

### 3 つの ADR の文面と配置

feature doc の `### ADR 0001・0003・0010` の表の各行を、次のとおり書き換える。 `- 対象クレート:` の行、確かめた版・API・義務と果たし方の記述は変えない。

- 冒頭の行
  - 0001: `- 許可に加えるライセンス: OFL-1.1` → `- 例外で許可するライセンス: OFL-1.1 (epaint_default_fonts)`、`- 許可に加えるライセンス: Ubuntu-font-1.0` → `- 例外で許可するライセンス: Ubuntu-font-1.0 (epaint_default_fonts)`
  - 0003: `- 許可に加えるライセンス: MPL-2.0` → `- 例外で許可するライセンス: MPL-2.0 (symphonia, symphonia-core, symphonia-common, symphonia-metadata, symphonia-bundle-flac, symphonia-bundle-mp3, symphonia-codec-vorbis, symphonia-format-ogg)`
  - 0010: `- 許可に加えるライセンス: BSD-1-Clause` → `- 例外で許可するライセンス: BSD-1-Clause (assert_no_alloc)`
- 0001 の `### ライセンス`
  - 30 行目の「どちらも「使わない」区分 (...) と「個別に判断」区分 (MPL-2.0、LGPL) のどちらにも当たらない。」を「どちらも `docs/tech-stack.md` の「個別に判断」区分に当たり、「使わない」区分には当たらない。」に改める。 同じ箇条の配布形態・THIRD-PARTY-NOTICES の文は変えない
  - 31 行目の「上の 2 つの識別子を `deny.toml` の `allow` に加える。 `exceptions` は使わない。」を「上の 2 つの識別子を、`deny.toml` の例外 (`[[licenses.exceptions]]`) で epaint_default_fonts にだけ許可する。」に改める
  - その直後に、理由と design doc へのリンクの箇条を足す (下の「共通の箇条」)
- 0001 の `## 決定`: 60 行目を「既定のフォントのライセンス `OFL-1.1` と `Ubuntu-font-1.0` を、`deny.toml` の例外で epaint_default_fonts にだけ許可する。」に改める
- 0003 の `### ライセンス`: 31 行目の「そのため `deny.toml` の `allow` に `MPL-2.0` を加える。 `exceptions` は使わない。」を「そのため `MPL-2.0` を、`deny.toml` の例外 (`[[licenses.exceptions]]`) で上の 8 クレートにだけ許可する。」に改め、直後に共通の箇条を足す
- 0003 の `## 決定`: 58 行目の「`deny.toml` の `allow` に `MPL-2.0` を加える。」を「`MPL-2.0` を、`deny.toml` の例外で symphonia の 8 クレートにだけ許可する。」に改める。 同じ箇条の THIRD-PARTY-NOTICES の文は変えない
- 0010 の `### ライセンス`: 27 行目
  - 「`docs/tech-stack.md` の「使ってよい」区分の例にはないが、「使わない」区分 (GPL、AGPL、非商用限定、ライセンス不明) には当たらない。」を「`docs/tech-stack.md` の「個別に判断」区分に当たり、「使わない」区分には当たらない。」に改める
  - 「したがって `deny.toml` の `allow` に `BSD-1-Clause` を加える (この ADR の `- 許可に加えるライセンス: BSD-1-Clause`)。」を「したがって `BSD-1-Clause` を、`deny.toml` の例外 (`[[licenses.exceptions]]`) で assert_no_alloc にだけ許可する (この ADR の `- 例外で許可するライセンス:` の行)。」に改める
  - BSD-1-Clause の許容性の説明と THIRD-PARTY-NOTICES の文は変えない
  - 27 行目の直後に配布形態の箇条を足す: 「アプリは MIT のオープンソースとして、ソースを公開リポジトリで、バイナリをインストーラー (MSI) とポータブル ZIP で配布する (`docs/tech-stack.md` の `## 配布`)。 assert_no_alloc は改変せずに、静的リンクで実行ファイルに入る。」
  - その後に共通の箇条を足す
- 0010 の撤退方法: 43 行目の「`deny.toml` の `BSD-1-Clause` を消す」を「`deny.toml` の assert_no_alloc の例外を消す」に改める
- 0010 の `## 決定`: 49 行目を「`BSD-1-Clause` を、`deny.toml` の例外で assert_no_alloc にだけ許可する (assert_no_alloc のライセンス)。」に改める
- 共通の箇条 (3 つの ADR の `### ライセンス` に 1 つずつ。 リンクの相対パスは ADR から見たもの)
  - 「許可を `allow` 全体ではなく例外のクレートに限るのは、あとから推移的に入るクレートが、ADR なしにこのライセンスで `cargo deny check licenses` を通らないようにするためである ([「個別に判断」区分のライセンスをクレートごとに許可する](../superpowers/specs/2026-12-12-license-exceptions-design.md))。」

### ADR の改訂の示し方

冒頭の `- 日付:` は採用した日付のまま変えない。 `- 日付:` の行の直後に `- 改訂: 2026-12-12 (「個別に判断」区分のライセンスを例外で許可する形に改めた。 #106)` の行を 1 行足す。 `scripts/check-adr.ps1` は `- 対象クレート:` の行だけを読むため、足した行は検査に影響しない (実装者は V9 の前に `pwsh scripts/check-adr.ps1` を実行し、最後の行が `True` であることを確かめる)。

## Task 1: deny.toml・ADR の README・ADR 0001・0003・0010 を改める

**Files:**
- Modify: `deny.toml`
- Modify: `docs/adr/README.md`
- Modify: `docs/adr/0001-gui-eframe-egui.md`
- Modify: `docs/adr/0003-decoder-symphonia.md`
- Modify: `docs/adr/0010-engine-realtime.md`

Rust のコードがないため、TDD の RED は「変更前の設定で V5-a が成功すること (= 今の `allow` の MPL-2.0 で path 依存が通ってしまう)」の確認で代える。

- [ ] **Step 1 (RED):** `### V5・V6 の一時的なワークスペース` を作り、`probe106/deny.toml` に **変更前の** リポジトリの `[licenses]` の `allow` (MPL-2.0 などを含む 11 個) を写し、例外の表は `crate = "probe-other"`。 `cargo deny --config ../deny.toml check licenses` が `licenses ok` で成功することを確かめ、出力を記録する (今の設定では許可していないクレートの MPL-2.0 が通ってしまうことの確認)
- [ ] **Step 2:** リポジトリの `deny.toml` を `### deny.toml のコメントと並び順` のとおりに書き換える
- [ ] **Step 3 (GREEN):** リポジトリのルートで `cargo deny check licenses` (V4)。 `probe106/deny.toml` の `allow` を変更後の 7 つに写し直し、V5-a・V5-b・V6-a・V6-b を実行する。 4 つの出力の末尾と `$LASTEXITCODE` を記録する
- [ ] **Step 4:** `probe106/` を消す
- [ ] **Step 5:** `docs/adr/README.md` を `### docs/adr/README.md の文面と配置` のとおりに書き換える
- [ ] **Step 6:** ADR 0001・0003・0010 を `### 3 つの ADR の文面と配置` と `### ADR の改訂の示し方` のとおりに書き換える
- [ ] **Step 7:** `pwsh scripts/check-adr.ps1` の最後の行が `True`。 V1・V2・V3・V7・V8 のコマンドを実行し、期待値と照らす
- [ ] **Step 8:** コミットする

```powershell
git add deny.toml docs/adr/README.md docs/adr/0001-gui-eframe-egui.md docs/adr/0003-decoder-symphonia.md docs/adr/0010-engine-realtime.md
git commit -m "chore: 「個別に判断」区分のライセンスをクレートごとの例外で許可する"
```

- [ ] **Step 9:** V9 のコマンドを実行する

## 完了検証 (オーケストレーター)

`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` の 4 つ。 加えて V1〜V3・V7〜V9 をオーケストレーターが再実行する。
