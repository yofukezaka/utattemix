# 追加の部品が要らず黒い窓の出ない実行ファイル Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 次の 4 つを満たす実行ファイルにする (Issue #283、f153)。

- C ランタイムを静的に入れて、追加の部品がなくても起動できる
- リリースのビルドでは黒い窓を出さない
- 起動の失敗と panic の手がかりをログに残す
- 版を 1 か所で決める

**Architecture:**
- **静的リンク:** `.cargo/config.toml` で `+crt-static` を指定し、テスト・CI・配布で同じ設定を使う。
- **panic のログ:** panic のフックはプロセス全体で 1 つにして、vox-app の `main` で入れる。 フックはログの行を書き、前からあるフックも呼ぶ。 書き終えるのを待つのは、UI スレッド (メインスレッド) の panic だけとする。
- **起動の失敗:** `run_native` のエラーを ERROR で書いてから、ガードを落とす。

**Tech Stack:** Rust (MSVC)、eframe、tracing (自前の書き込みスレッド、ADR 0024)

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-22-f153-release-executable.md`
- design doc: `docs/superpowers/specs/2026-12-22-phase3-release-design.md`

## Global Constraints

- 静的リンクの設定は `.cargo/config.toml` の `[target.x86_64-pc-windows-msvc] rustflags = ["-C", "target-feature=+crt-static"]` の 1 か所に置く。 テストの期待値を取り直して通すことはしない。 静的リンクのために落ちるテストがあれば、差の大きさを記録して止まる (設計ステージに戻す)
- 黒い窓を消す条件は `#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]` とする
- panic と起動の失敗は、今のログのファイルに ERROR で書く
  - panic で書く内容: 内容 (`&str` か `String` のとき) と、位置 (ソースのファイル名と行)
  - 起動の失敗で書く内容: エラーの文
- アプリが終わる panic と起動の失敗の行は、書き終えるのを最大 2 秒 (今の `SHUTDOWN_WAIT`) 待つ。 オーディオコールバックの panic では待たない
- フックは、ログに書けなくても待ち続けない。 panic の扱い、終了コード、ワーカーの panic を失敗として扱う動きは変えない。 前からあるフックも続けて呼ぶ
- 画面に何も足さない。 保存形式と画面の文を変えない。 正常に使っている間に書くログの行を増やさない
- 版はルートの `[workspace.package] version = "0.1.0"` の 1 か所に置き、9 つのクレートは `version.workspace = true` にする
- 新しい依存クレートを足さない
- コミットメッセージは `<種別>: <要約>` (日本語)。 末尾に空行と `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` を付ける

## Review Focus

1. **同じ処理に入り直す:** ログを書いている途中 (書き込みスレッドや購読者の中) で panic が起きても、フックの中で同じ処理に入り直して止まらないこと。 スレッドごとの印で 2 回目を飛ばす
2. **フックを入れる順番:** フックは購読者を設定した後に入れる。 前のフックを `take_hook` で取ってから入れ、テストのフック (`app_tests/calibrate.rs`) と並べても壊れないこと
3. **書き込みスレッドが止まったまま:** 書き込みスレッドが止まっていても、UI スレッドの panic はおよそ 2 秒で抜けること
4. **CI のキャッシュ:** 設定を変えた後の最初の CI で、`Swatinem/rust-cache` が古い成果物を使わないこと。 キャッシュのキーに `.cargo/config.toml` が入るかを CI のログで確かめ、PR に書く
5. **ワーカーの panic:** ログに 2 行になるが、ジョブの失敗の知らせと、アプリが続く動きは今と同じであること

---

### Task 1: 静的リンクと版

**Files:**
- Create: `.cargo/config.toml`
- Modify: `Cargo.toml` (`[workspace.package]` に `version = "0.1.0"`)、`crates/*/Cargo.toml` の 9 つ (`version.workspace = true`)

- [ ] **Step 1: テスト用のプロファイルで確かめる**
  - 設定と版を入れ、`cargo test --workspace` で全件が期待値を変えずに通ることを確かめる (X1)
  - リサンプラーのビット単位のハッシュ `crates/vox-engine/src/resample_golden_tests.rs` も含む
- [ ] **Step 2: リリースのプロファイルで確かめる**
  - `cargo test --workspace --release` を動かす
  - 落ちるテストがあれば、設定を外して (`.cargo/config.toml` を一時的に退避) 同じテストを動かし、静的リンクのためかを見分ける
  - 静的リンクのために落ちるなら、差の大きさを報告して止まる (BLOCKED)
  - 設定を外しても落ちるなら、記録して別 Issue の候補として報告する
- [ ] **Step 3: 読み込む DLL を確かめる (X2)**
  - `cargo build --release -p vox-app` の `utattemix.exe` が `VCRUNTIME*.dll` と `api-ms-win-crt-*` を読み込まないことを確かめる
  - 確かめ方は `dumpbin /dependents` か、PE の import table を読む PowerShell の短い手順のどちらか
  - 設定を外したビルドでは読み込むことも確かめる
  - 手順と結果を報告に書く
- [ ] **Step 4: 版が 1 か所で決まることを確かめる (X8)**
  - `cargo metadata --no-deps` で 9 つのクレートの版がすべて `0.1.0` であることを確かめる
  - 一時的に `[workspace.package]` の版を変え、9 つのクレートと `CARGO_PKG_VERSION` が追従することを確かめる。 終わったら元に戻す
- [ ] **Step 5: コミット**: `build: C ランタイムを静的に入れ、版をワークスペースの 1 か所で決める`

### Task 2: panic と起動の失敗のログ、黒い窓

**Files:**
- Create: `crates/vox-core/src/panic_log.rs` (`pub mod` を `lib.rs` に)、テストは同じファイルか `panic_log_tests.rs`
- Modify:
  - `crates/vox-core/src/logging.rs`: フックから使う、待てる口。 `Logging::flush(&self, timeout)` を共有できる型 (例: `LogFlusher`) を `Logging` から取り出せるようにする
  - `crates/vox-app/src/main.rs`: `windows_subsystem`、フックを入れる、`run_native` のエラーのログ
  - `crates/vox-app/src/startup.rs`: `log_startup_failed(error: &dyn std::fmt::Display)` のような関数

**Interfaces:**
- Produces: `vox_core::panic_log::install(flusher: LogFlusher)`
  - 前のフックを取り、新しいフックを入れる
  - 新しいフックは次の順に処理する:
    1. `error!(target: "vox_core", message, file, line, thread, "panic")` を書く
    2. メインスレッドなら `flusher.flush(SHUTDOWN_WAIT)` で待つ
    3. 前のフックを呼ぶ
  - 内容が文字でなければ `message` は書かず、位置だけ書く。 `logging::panic_message` を使う
  - 同じスレッドで入り直したら、ログを飛ばして前のフックだけを呼ぶ (thread_local の印)
- Produces: `fn panic_record(info: &PanicHookInfo) -> PanicRecord { message: Option<String>, file: String, line: u32 }`
  - 純関数にしてテストできるようにする
- メインスレッドかの判定は、`std::thread::current().name() == Some("main")` か、`install` を呼んだスレッドの `ThreadId` を覚えて比べる。 後者を推奨する (テストのスレッドでも確かめられる)

- [ ] **Step 1: 失敗するテストを書く**
  - `a_text_panic_writes_its_message_and_location` (X6。 内容が `&str` と `String` のとき)
  - `a_non_text_panic_writes_only_its_location` (X6。 内容が文字でないとき)
  - `the_previous_hook_still_runs`
  - `a_panic_inside_the_hook_does_not_reenter`
  - `the_installing_thread_waits_for_the_line_but_other_threads_do_not` (X7)
    - `GatedFs` などで書き込みを止め、次の 2 つを確かめる
      - 入れたスレッドは 2 秒前後で抜ける
      - ほかのスレッドは待たずに抜ける (コールバック相当)
  - `a_worker_panic_writes_two_lines_and_the_job_still_fails` (X6。 job.rs の `catch_unwind` の行と、フックの行)
  - `a_startup_failure_writes_the_error_and_keeps_the_failing_result` (X5)
    - `eframe::Error` を作れる形で失敗を起こし、ログに書くことと、`main` の戻り値がエラーのままであることを確かめる
    - 例: `startup::finish(result, pid, guard) -> eframe::Result` を切り出し、`eframe::Error::AppCreation(..)` を渡す
  - `normal_use_writes_no_extra_lines` (X9): フックを入れても、起動から終了までの行が増えない
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装する**
  - `main.rs` の先頭に `#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]` を書く
  - 購読者を設定した直後に `panic_log::install` を呼ぶ
  - `run_native` が `Err` を返したら ERROR を書いてからガードを落とす
- [ ] **Step 4: GREEN を確かめる**: `cargo test --workspace`、`cargo test --workspace --release`
  - リリースでもテストの出力が見えること (X4 の「テストの出力」)
- [ ] **Step 5: コミット**: `feat: 起動の失敗と panic をログに残し、リリースのビルドで黒い窓を出さない`

### Task 3: 文書と ADR

**Files:**
- Create: `docs/adr/0052-release-distribution.md` (`docs/adr/README.md` のテンプレート。 対象クレートは「なし」)
- Modify: `docs/tech-stack.md` (`## ライセンス`)
- Modify:
  - `docs/adr/0024-core-tracing.md`
  - `docs/tech-spec.md`
  - `crates/vox-core/src/logging.rs` の冒頭のコメント

- [ ] **Step 1: ADR 0052 を書く** (2026-12-22 に設計の結論 (main cd885bf〜cfa71f2) に合わせて改めた)
  - design doc の `### 文書と ADR` の 0052 の行の内容と、f153 の `### 文書` の C ランタイムの 8 項目を書く
  - 条件・出典・解釈・却下した案は `docs/thoughts/2026-12-22-ms-c-runtime-notice.md` を根拠にする。 確かめた条項の製品と版 (Visual Studio の製品と年の版、Windows SDK の版)、GitHub の実行環境で使われる版、確かめた日を書く
    - 手元の版は、インストールされた Visual Studio と Windows SDK から確かめる
    - GitHub の実行環境の版は、`windows-latest` のイメージの公開の一覧 (actions/runner-images) で確かめ、URL を書く
  - まだないファイル (`THIRD-PARTY-NOTICES.txt`、ZIP の `LICENSE.txt` など) へはリンクしない
  - f155・f156 が書き足す部分は、見出しだけ置く
  - ADR 0001・0003・0010 の MSI と ZIP の記述は 0052 で改める、と書く
  - 結論に合わない事実が見つかったら、書かずに報告して止まる (設計ステージに戻す)
- [ ] **Step 1b: tech-stack に例外の 1 行を足す**
  - `docs/tech-stack.md` の `## ライセンス` に、Microsoft の C ランタイムは MIT の対象外の例外として、ADR 0052 を根拠に実行ファイルに入れて配ることを 1 行で書く。 ADR 0052 と食い違わないこと (X10)
- [ ] **Step 2: 例外を書く**
  - オーディオコールバックの panic の例外を、次の 4 か所に、食い違わない同じ内容で書く (X10)
    - ADR 0024
    - tech-spec の `## エラー処理`
    - tech-spec の `## スレッド設計` の表の「オーディオコールバック」の行
    - `logging.rs` の冒頭
  - tech-spec の `## エラー処理` には、起動の失敗と panic のログ、静的リンク、黒い窓が出ないビルドの条件も書く。 黒い窓の条件には、`cargo run --release` でも黒い窓と標準エラーの文が出なくなることを含める
- [ ] **Step 3: 検査する**: `pwsh scripts/check-adr.ps1`
- [ ] **Step 4: コミット**: `docs: 配布の形の ADR を書き、コールバックの panic の例外を文書に書く`

## 実機で確かめること (PR の前にユーザーに依頼する)

- **X3:** リリースのビルドが起動し、音源を読み込んで再生できる
- **X4:** リリースのビルドで黒い窓が出ない。 開発用のビルドでは出る
- 依頼するときは、ビルドの手順と、確かめることの一覧を渡す
