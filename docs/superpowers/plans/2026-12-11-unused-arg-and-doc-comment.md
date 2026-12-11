# 使われない引数と doc コメントの整理 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `named_button::show` の使われない引数 `selected` を除き、`scan_ogg_pages_checked` の doc コメントを自分の振る舞いだけで読める文にする (Issue #60)。 挙動は変えない。

**Architecture:** `show` は内部の `place` に `selected = false` を渡す。 doc コメントだけを書き直し、コードの振る舞いとテストの入力・期待値は変えない。

**Tech Stack:** Rust、egui/eframe

**Spec:** [docs/superpowers/specs/2026-12-11-f028-unused-arg-and-doc-comment.md](../specs/2026-12-11-f028-unused-arg-and-doc-comment.md)、design doc [2026-12-11-phase1-small-leftovers-design.md](../specs/2026-12-11-phase1-small-leftovers-design.md)

## Global Constraints

- 製品の挙動 (ボタンの見た目・読み上げ、Ogg の走査の結果とキャンセル) は変えない
- `show_toggle` と `place` の引数と振る舞い、Ogg の走査の処理は変えない
- 既存のテストの入力と期待値は変えない (呼び出しの `selected` を除くことだけは許す)

## Review Focus

- `show` の呼び出しが 3 つ目以降にないこと (V1 で、`named_button::show(` の呼び出しが `app.rs` と `toolbar.rs` の 2 か所だけ)
- `place` に渡す値が `false` であること (押していない見た目。 従来の呼び出しの 2 か所はどちらも `false` を渡していた)

## 実装計画で決めること への答え

| 項目 | 決定 |
| --- | --- |
| `show` の doc コメント | 「`rect` に、名前が `name` のボタンを置く。 押せるのは `enabled` のときだけで、無効のときは押せず、無効の見た目にする。 押した状態の見た目が要るボタン (切り替えのボタン) は `show_toggle` を使う。」の後に、今の背景と `paint` の説明の 2 文をそのまま続ける |
| `scan_ogg_pages_checked` の doc コメント | 「入力の先頭 (位置 0) から Ogg のページを走査し、壊れているかを判定する。」「読み位置は戻さない (呼び出し側が戻す)。 `Interrupted` は読み直し、それ以外の読み取りのエラーは `ScanError::Io` で返す。」「`check` は、元ファイルを読むひとまとまりの操作の直前ごとに呼ぶ。 `check` が `Err` を返したら、それ以上読まずに `ScanError::Sink` で返す。」の 3 段落 |
| `scan_ogg_pages` (テスト専用) の doc コメント | 変える。 「`scan_ogg_pages_checked` を、キャンセルを確かめない (常に続ける) `check` で呼ぶ。 読み取りのエラーは `io::Error` で返す。 走査の単体テストだけが使う (デコーダーは `scan_ogg_pages_checked` を使う)。」とし、走査の説明を `scan_ogg_pages_checked` に寄せる |
| T1〜T3 を確かめる手段 | T1・T2 は下の検証コマンド、T3 は `cargo test --workspace` (`FAILED` なし) と、テストの差分が `selected` の除去だけであること (V4) |

## 検証コマンド

リポジトリのルートで、PowerShell 7 で実行する。

| ID | コマンド | 期待値 | 検証項目 |
| --- | --- | --- | --- |
| V1 | `(Select-String -Path crates/vox-app/src/*.rs, crates/vox-app/src/*/*.rs -Pattern 'named_button::show\(' \| ForEach-Object { "$($_.Filename):$($_.LineNumber)" }).Count` | `2` (`app.rs` と `toolbar.rs`。 呼び出しの数は変わらない) | T1 |
| V2 | `$f = Get-Content crates/vox-app/src/named_button.rs -Raw; $s = $f.Substring(0, $f.IndexOf('pub fn show_toggle')); [pscustomobject]@{ selected = $s.Contains('selected'); toggle = $s.Contains('`show_toggle` を使う') }` | `selected` が `False`、`toggle` が `True` (`show` の doc コメントと引数に `selected` がなく、`show_toggle` を使うと書いている) | T1 |
| V3 | `$lines = Get-Content crates/vox-io/src/ogg_scan.rs; $i = [array]::FindIndex($lines, [Predicate[string]]{ $args[0].StartsWith('pub(crate) fn scan_ogg_pages_checked') }); $j = $i - 1; while ($lines[$j].StartsWith('///')) { $j-- }; $d = $lines[($j + 1)..($i - 1)] -join "`n"; [pscustomobject]@{ mentions_old = $d.Contains('scan_ogg_pages`'); start = $d.Contains('位置 0'); seek = $d.Contains('読み位置は戻さない'); interrupted = $d.Contains('Interrupted'); io = $d.Contains('ScanError::Io'); sink = $d.Contains('ScanError::Sink') }` | `mentions_old` が `False`、ほかの 5 つが `True`。 今のコードでは `mentions_old` と `sink` が `True`、ほかが `False` | T2 |
| V4 | `git diff origin/main...HEAD -- '*tests*' crates/vox-app/src/app_tests` | 出力が空 (テストのファイルを変えていない) | T3 |

V3 は、`scan_ogg_pages_checked` の宣言の直前に続く `///` の行を doc コメントとして読む。

---

### Task 1: 引数を除き、doc コメントを書き直す

**Files:**
- Modify: `crates/vox-app/src/named_button.rs` (`show`)
- Modify: `crates/vox-app/src/app.rs:579`、`crates/vox-app/src/toolbar.rs:153` (呼び出し)
- Modify: `crates/vox-io/src/ogg_scan.rs:126-146` (doc コメント)

**Interfaces:**
- Produces: `pub fn show(ui: &mut Ui, rect: Rect, name: &str, enabled: bool, paint: impl FnOnce(&Painter, Rect, Color32, &Response)) -> Response`

- [ ] **Step 1: RED を確かめる**

V2 が `selected = True`、`toggle = False`、V3 が表の「今のコード」の値になる。

- [ ] **Step 2: 実装する**

`show` から `selected` を除いて `place(ui, rect, name, enabled, false, None, paint)` を呼ぶ。 呼び出しの 2 か所から `false` の引数を除く。 doc コメント 3 つを上表の文面にする。

- [ ] **Step 3: GREEN を確かめる**

V1 が `2`、V2 が `selected = False`・`toggle = True`、V3 が `mentions_old = False` と残り 5 つ `True`、V4 が空。
Run: `cargo test -p vox-app` と `cargo test -p vox-io` → `FAILED` なし。
Run: `cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` → 成功。

- [ ] **Step 4: Commit**

```powershell
git add crates/vox-app/src/named_button.rs crates/vox-app/src/app.rs crates/vox-app/src/toolbar.rs crates/vox-io/src/ogg_scan.rs
git commit -m "refactor: 使われない引数を除き、Ogg の走査の doc コメントを直す"
```
