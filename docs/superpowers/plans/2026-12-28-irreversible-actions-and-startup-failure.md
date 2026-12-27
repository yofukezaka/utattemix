# 元に戻せない操作と起動の失敗 (f200、#437) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 元に戻せない `上書きする` を橙でなくし、確認の画面のホバーで元に戻せないことを伝え、画面が出る前の起動の失敗でメッセージを出す。

**Architecture:** 確認の画面は `confirm_dialog.rs` と `recovery_dialog.rs` のボタンに `theme::hover_text` を付ける。 起動の失敗は、アプリを作り終えたかの印を `main` が持ち、`startup::finish` がログを書き終えてから、差し替えられる口を通してメッセージを出す。

**Tech Stack:** Rust、egui/eframe 0.38.0、rfd 0.18.0 (依存も feature も変えない)

**Spec:** `docs/superpowers/specs/2026-12-27-f200-irreversible-actions-and-startup-failure.md` (design doc: `docs/superpowers/specs/2026-12-27-operation-hints-design.md`)

## Global Constraints

- 文言は feature doc の表と `### 起動の失敗のメッセージ` の字のとおり。 テストの期待値は literal で書く
- 確認の画面の文、ボタンの並び、間隔、Esc の動きは変えない。 常に画面に出る文は足さない
- 依存と feature、終了コード、`packaging/readme.txt` は変えない。 過去の feature doc は書き換えない
- 自動テストは、本物の OS のメッセージの画面を出さない
- 識別子は英語、コメントと文書は日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 作り終えたことを伝える方法 | `main` が `Rc<Cell<bool>>` を作り、`run_native` に渡すクロージャの最後、`VoxApp::new` が戻った後に `true` にする。 `finish` に値を渡す |
| 差し替える口 | `startup::finish` の引数 `show_message: impl FnOnce(&str, &str)` (題、文)。 本番は `startup::show_startup_message` (rfd の `MessageDialog`、`MessageLevel::Error`、`MessageButtons::Ok`)。 テストは呼ばれた内容を記録するクロージャを渡す |
| 文の置き場所 | 起動の失敗の文は `messages.rs` の `startup_failure_message(log_file: Option<&Path>) -> String`。 確認の画面のホバーの文は `messages.rs` の定数 |
| ログのファイルの有無 | ガードを drop した後に、`<ログのフォルダ>/<Logging::file_name()>` がファイルとしてあるかを見る |
| 本物の見た目を確かめる方法 | 開発用のビルドだけの、`#[ignore]` のテスト `shows_the_real_startup_message` (`show_startup_message` を本物の文で呼ぶ)。 手元で `cargo test -p vox-app shows_the_real_startup_message -- --ignored` で出す。 自動のテストでは動かない |
| 期待値が変わる既存のテスト | `app_tests/rhea_widgets.rs` 176・182 行 (`上書きする` の塗り)、`app_tests/logging.rs` の `finish_with` を使うテスト (引数)。 これ以外の期待値を変えるときは、理由を報告に書く |

## Review Focus

- ログのフォルダ自体を作れないとき、最後の段落がなく、対処の文までは出ること
- 起動した後の描画の失敗 (`run_native` が `Err`) でメッセージが出ないこと
- ログのパスに空白や日本語があっても、そのまま文に入ること
- `上書きする` に重ねたまま Esc を押すと、今までどおり取りやめになること
- キーボードのフォーカスだけでは、ホバーの文が出ないこと (今の部品のまま)

---

### Task 1: 確認の画面と起動の失敗のメッセージ

**Files:**
- Create: `crates/vox-app/src/app_tests/irreversible_hints.rs`
- Modify: `crates/vox-app/src/confirm_dialog.rs`、`recovery_dialog.rs`、`messages.rs`、`startup.rs`、`main.rs`、`app_tests.rs`、`app_tests/logging.rs`、`app_tests/rhea_widgets.rs`
- Modify: `docs/spec.md`、`docs/design-system.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/tech-stack.md`、`docs/adr/0007-app-rfd.md`

**Interfaces:**

```rust
// startup.rs
pub struct FinishedRun { pub result: eframe::Result, pub app_created: bool }
/// 失敗なら理由を書き、終了を書き、ログを書き終えるのを待つ (最大 2 秒)。 画面が出る前の失敗なら、そのあとで
/// `show_message` に題と文を渡す。 結果はそのまま返す。
pub fn finish(run: FinishedRun, pid: u32, guard: LogGuard, log_file: &Path,
              show_message: impl FnOnce(&str, &str)) -> eframe::Result;
pub fn show_startup_message(title: &str, text: &str);
// messages.rs
pub fn startup_failure_message(log_file: Option<&Path>) -> String;
```

- 題は `Utattemix`
- `ask_overwrite` は、ホバーの文を引数で受ける (保存先と書き出し先で違う)

- [ ] **Step 1: スタブを置き、テストを書く**
  - R1: 保存先と書き出し先の確認で、`上書きする` と `キャンセル` の塗りが橙 `#FF9F45` でなく、`キャンセル` と同じ。 左から `上書きする`、`キャンセル` の順で、Esc は `キャンセル` と同じ
  - R2: `保存する`、`一覧から消す`、`消して補正する`、`復旧する` の塗りが橙 (今のテストがあれば、それで足りる。 報告に名前を書く)
  - R3: 表の 4 つのボタンに重ねると表の文が 1 つ出て、`キャンセル` と `消して補正する` では出ない
  - R4: 重ねていないとき、4 つの画面に表の文が描かれていない
  - R5: `app_created: false` の失敗で、題 `Utattemix` と、feature doc の全文 (改行も字のとおり) に、ログのファイルのパスを入れた文が 1 回だけ渡る
  - R6: 成功 (`true` と `false`) と、`app_created: true` の失敗では渡らない
  - R7: ログのファイルがないとき、文が `…直らないときは、Windows Update で Windows を新しくしてください。` で終わる
  - R8: 渡された時点でファイルを読むと、`app failed to start` と `app exited` の行がある
  - R9: 返る結果が、渡した失敗と同じ
- [ ] **Step 2: RED** `cargo test -p vox-app irreversible_hints`、`cargo test -p vox-app logging`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンドと `cargo test -p vox-app`
- [ ] **Step 5: 文書** feature doc の `### 文書` の表のとおり。 glossary には起動の失敗のメッセージ (`startup_failure_message`、`show_startup_message`)
- [ ] **Step 6: 検査** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`pwsh scripts/check-adr.ps1`
- [ ] **Step 7: コミット** 種別は `feat`
