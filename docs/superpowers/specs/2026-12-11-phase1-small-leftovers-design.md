# Phase 1 の小さな残り 3 件 (ADR の検査の文字コード、使われない引数と doc コメント、停止中の「停止」のテスト) (design doc)

- 日付: 2026-12-11
- 対象: `scripts/check-adr.ps1`、vox-app、vox-io
- Phase: 1 (既存の機能の修正と補い)
- 起点の Issue: #59、#60、#61

## 背景

### #59 ADR の検査がコンソールの文字コード 932 で失敗する

- `scripts/check-adr.ps1` は、`-Dependencies` を省略したときだけ、17 行目で `cargo metadata --format-version 1 --no-deps` を実行し、21 行目で出力を `ConvertFrom-Json` で読む
- `description = "テスト用の部品"` の一時クレートで、`[Console]::OutputEncoding` を `[System.Text.Encoding]::GetEncoding(932)` にしてから実行すると、21 行目の `ConvertFrom-Json` が「After parsing a value an unexpected character was encountered ... Path 'packages[0].description'」で失敗する。 文字コードが UTF-8 のときは `True` を出す
- PowerShell は外部コマンドの出力を `[Console]::OutputEncoding` で文字列にする。 `cargo metadata` は UTF-8 で書くため、932 のコンソールでは非 ASCII の文字が壊れる。 この環境の OEM コードページは 932 で、日本語版 Windows の既定である

### #60 使われない引数と、テスト専用の関数に頼る doc コメント

- `named_button::show(ui, rect, name, enabled, selected, paint)` の呼び出しは `crates/vox-app/src/toolbar.rs` と `crates/vox-app/src/app.rs` の 2 か所で、どちらも `selected` に `false` を渡す。 押した状態の見た目は `show_toggle` (内部の `place` に `selected` として `on` を渡す) が担う
- `crates/vox-io/src/ogg_scan.rs` の `scan_ogg_pages_checked` の doc コメントは「`scan_ogg_pages` に、…確かめを足したもの」と、`#[cfg(test)]` の `scan_ogg_pages` を基準に説明している。 製品のコードだけを読む人には、基準の関数が見えない

### #61 停止中の「停止」のテストが開始位置 0 の場合だけ

- `crates/vox-app/src/app_tests/menu.rs` の `m5_stop_item_while_stopped_returns_to_the_play_start_like_the_toolbar` は、ルーラーで再生位置を 24000 にしただけ (再生を始めていない) の状態で「停止」を選び、0 に戻ることを確かめる
- 再生の開始位置 (`play_start`。 [docs/glossary.md](../../glossary.md)) は最後に再生を始めた位置で、「停止」で戻る先である。 既存のテストでは開始位置が 0 のため、「停止」が開始位置に戻るのか、常に 0 に戻るのかを区別できない

## 合意要件

### #59 check-adr.ps1 (f027)
1. コンソールの文字コードが 932（日本語版 Windows の既定）でも、`cargo metadata` の出力に非 ASCII の文字があれば正しく読み、ADR のない依存の一覧と、最後の行の `True` / `False` を出す。
2. 直し方は、`cargo metadata` を実行する間だけ `[Console]::OutputEncoding` を UTF-8 にし、終わったら（失敗したときも）元に戻すものとする。
3. `-Dependencies` を渡したときの動きと、出力の形式は変えない。
4. 確かめる項目を 2 つ置く。 文字コードが 932 で、`description` が日本語のクレートの `cargo metadata` を読ませる項目と、実行の後に文字コードが元に戻っていることを確かめる項目である。

### #60 使われない引数と doc コメント (f028)
5. `named_button::show` から引数 `selected` を除く。 押した状態の見た目が要るボタンは、`show_toggle` を使う。
6. `scan_ogg_pages_checked` の doc コメントは、テスト専用の `scan_ogg_pages` に頼らず、自分の振る舞い（どこから読むか、読み位置、`Interrupted`、`check` の呼び出し時点と `Err` の扱い）を説明する。
7. 挙動は変えない。 既存のテストがそのまま通ることで確かめる。

### #61 停止中の「停止」 (f029)
8. 開始位置が 0 でない場合のテストを足す。 手順は、再生位置を 0.5 秒（24000 フレーム）に動かして再生し、進めてから一時停止し、停止中にメニューの「停止」を選ぶ。
9. このテストで、再生位置が 24000 に戻り、停止のままであることを、期待値を literal で書いて確かめる。
10. 既存の、開始位置が 0 の場合のテスト（`m5_stop_item_while_stopped_returns_to_the_play_start_like_the_toolbar`）は残す。
11. 製品のコードは変えない。

## 設計

### #59 ADR の検査の文字コード (合意要件 1〜4)

- `cargo metadata` を実行する直前に、そのときの `[Console]::OutputEncoding` を覚えて UTF-8 にし、実行が終わったら覚えた値に戻す。 `cargo metadata` が失敗した場合 (終了コードが 0 でない場合や、実行で例外が出た場合) も戻す
- UTF-8 にするのは `cargo metadata` の実行の間だけとする。 `ConvertFrom-Json` と ADR のファイルの読み取り (`Get-Content -Encoding utf8`)、最後の出力は、今の文字コードのまま行う
- `-Dependencies` を渡したときは `cargo metadata` を実行しないため、文字コードに触れない。 引数、出力 (ADR のない依存のクレート名を 1 行ずつ、最後の行に `True` か `False`)、終了の仕方は変えない
- 確かめる項目は合意要件 4 の 2 つとし、詳細は f027 で定める

### #60 使われない引数と doc コメント (合意要件 5〜7)

- `named_button::show` から `selected` を除き、呼び出し 2 か所を合わせる。 押した状態の見た目は `show_toggle` だけが持つ
- `scan_ogg_pages_checked` の doc コメントを、自分の振る舞いだけで読める文にする。 説明する内容は合意要件 6 の 4 点とする
- 挙動は変えない。 既存のテストを変えずに通す

### #61 停止中の「停止」のテスト (合意要件 8〜11)

- 開始位置が 0 でない場合のテストを、既存の開始位置 0 のテストと同じファイルに足す。 2 つのテストで、開始位置が 0 の場合と 0 でない場合の両方を確かめる
- 製品のコードは変えない

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| #59 で、`cargo metadata` の出力を一時ファイルに書かせて UTF-8 で読む | ファイルの後始末が増える |
| 3 件を別々の design doc にする | いずれも小さく、合意要件の確認とレビューをまとめるため、1 つの design doc と 3 つの feature doc にした (各 feature は独立して実装・マージできる) |

## feature doc

| feature-id | feature doc | 内容 | Issue |
| --- | --- | --- | --- |
| f027 | [2026-12-11-f027-check-adr-utf8.md](2026-12-11-f027-check-adr-utf8.md) | `check-adr.ps1` が `cargo metadata` を実行する間だけ文字コードを UTF-8 にする | #59 |
| f028 | [2026-12-11-f028-unused-arg-and-doc-comment.md](2026-12-11-f028-unused-arg-and-doc-comment.md) | `named_button::show` から `selected` を除き、`scan_ogg_pages_checked` の doc コメントを書き直す | #60 |
| f029 | [2026-12-11-f029-stop-while-stopped-nonzero-start.md](2026-12-11-f029-stop-while-stopped-nonzero-start.md) | 開始位置が 0 でない場合の、停止中の「停止」のテストを足す | #61 |

3 つの feature は変えるファイルが重ならず、互いに依存しない。 どの順でも独立して実装・マージできる。

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. 文字コード 932 でも非 ASCII を含む `cargo metadata` を読み、一覧と `True` / `False` を出す | f027 | `### #59 ADR の検査の文字コード` | 対象 |
| 2. `cargo metadata` の間だけ UTF-8 にし、失敗したときも元に戻す | f027 | `### #59 ADR の検査の文字コード` | 対象 |
| 3. `-Dependencies` を渡したときの動きと出力の形式は変えない | f027 | `### #59 ADR の検査の文字コード` | 対象 |
| 4. 確かめる項目を 2 つ置く | f027 | `### #59 ADR の検査の文字コード` | 対象外 (構成) |
| 5. `named_button::show` から `selected` を除く | f028 | `### #60 使われない引数と doc コメント` | 対象 |
| 6. `scan_ogg_pages_checked` の doc コメントを自分の振る舞いで説明する | f028 | `### #60 使われない引数と doc コメント` | 対象 |
| 7. 挙動は変えず、既存のテストがそのまま通る | f028 | `### #60 使われない引数と doc コメント` | 対象 |
| 8. 開始位置が 0 でない場合のテストを足す | f029 | `### #61 停止中の「停止」のテスト` | 対象 |
| 9. 再生位置が 24000 に戻り停止のままであることを literal で確かめる | f029 | `### #61 停止中の「停止」のテスト` | 対象 |
| 10. 既存の開始位置 0 のテストを残す | f029 | `### #61 停止中の「停止」のテスト` | 対象 |
| 11. 製品のコードは変えない | f029 | `### #61 停止中の「停止」のテスト` | 対象 |

## 登録 Issue

| feature-id | Issue |
| --- | --- |
| f027 | #59 |
| f028 | #60 |
| f029 | #61 |
