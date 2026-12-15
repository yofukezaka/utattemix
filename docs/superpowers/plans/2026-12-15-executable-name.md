# f077 実行ファイル名を utattemix.exe にする Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** vox-app の bin のターゲットの名前を `utattemix` にして `utattemix.exe` を作り、vox-app のログがこれまでどおりファイルに書かれるようにする。

**Architecture:** `crates/vox-app/Cargo.toml` に `[[bin]] name = "utattemix" path = "src/main.rs"` を 1 つだけ置く。 vox-app の出来事のターゲットの先頭が `utattemix` になるので、vox-core のログの購読者の `Targets` に `utattemix` を INFO 以上で加える (`vox_app` は残す)。

**Tech Stack:** Rust (Cargo)、tracing / tracing-subscriber。

**Spec:** `docs/superpowers/specs/2026-12-15-f077-executable-name.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`## 合意要件` 17、`### 外部クレートの裏取り`)、Issue #169。

## Global Constraints

- パッケージ名 `vox-app`、ほかのクレートの名前と依存、ウィンドウの題 (`APP_TITLE`) は変えない
- bin のターゲットは `utattemix` の 1 つだけ。 `cargo run -p vox-app` が `--bin` なしで動く
- `Targets` は `vox_core`・`vox_app`・`utattemix` を INFO 以上。 ほかのターゲット (winit など) は書かない
- 依存ライブラリは足さない (ADR は新規に書かない。 ADR 0024 の記述だけを改める)
- 既存のテストの期待値 (literal) を変えない
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| E1 を確かめる手段 | 検証コマンド `cargo metadata --no-deps --format-version 1` の出力で、パッケージ `vox-app` の `kind` が `bin` のターゲットの名前の一覧が `["utattemix"]` (Python か jq で取り出す)。 加えて `cargo build -p vox-app` の後に `target/debug/utattemix.exe` があり、`target/debug/vox-app.exe` が新しくできていない (古いファイルが残っていれば作成時刻で見分ける) |
| README.md に実行ファイルの場所を書くか | 書く。 `cargo build --release -p vox-app` の説明の近くに「実行ファイルは `target/release/utattemix.exe` にできる」を 1 行足す (配布物を探す人が迷わないため) |
| 各検証項目を確かめる手段 | E1: 上の検証コマンド。 E2: `cargo test --workspace`・`cargo clippy --workspace --all-targets -- -D warnings` が通り、`cargo run -p vox-app` が `--bin` なしで起動する (起動の確認は `cargo run -p vox-app` をバックグラウンドで数秒動かしてプロセスが立つことを見て止める。 GUI の目視は不要)。 E3: 既存の題のテスト (`APP_TITLE` を確かめるもの) が通る。 G1: vox-core の `logging_tests.rs` に新しいテスト (下)。 既存の vox-app の `app_tests/logging.rs` が変えずに通る。 D1: grep。 R1: `cargo test --workspace` |

## Review Focus

1. `Targets` の前方一致は文字列の前方一致なので、`utattemix` は `utattemix::startup` などに当たる。 依存に `utattemix` で始まるクレートはない (確かめる)
2. vox-app のテストの中の出来事 (`app_tests/logging.rs`) は、テストのバイナリでも bin のクレート名 `utattemix` がモジュールのパスの先頭になる (確かめる。 通れば十分)
3. 古い `target/debug/vox-app.exe` がワークスペースに残っていても、E1 の判定は `cargo metadata` を正とする
4. CI (`.github/workflows/ci.yml`) と CLAUDE.md・README のコマンドは書き換えない
5. ログのファイルの行に出るターゲットが `utattemix::...` になることを、新しいテストで literal に確かめる

---

### Task 1: bin のターゲットの名前とログの絞り込みと文書

**Files:**
- Modify: `crates/vox-app/Cargo.toml`、`crates/vox-core/src/logging.rs`
- Modify: `docs/tech-spec.md`、`docs/adr/0024-core-tracing.md`、`README.md`
- Test: `crates/vox-core/src/logging_tests.rs`

- [ ] **Step 1: テストを書く** (`logging_tests.rs` の既存の絞り込みのテスト (764〜777 行付近) と同じ形で)
  - `utattemix_targets_are_written_at_info_and_above`: `target: "utattemix::startup"` の `info!` と `error!` が書かれ、行にターゲット `utattemix::startup` が出る。 同じターゲットの `debug!`・`trace!` は書かれない (INFO の境界の両側)。 `target: "winit::window"` の `error!` は書かれない。 既存の `vox_app::startup` の確認は変えない
- [ ] **Step 2:** FAIL を確かめる (`utattemix` の行が書かれない)
- [ ] **Step 3: 実装する**: `Cargo.toml` に `[[bin]]` (名前 `utattemix`、`path = "src/main.rs"`)。 `logging.rs` の `Targets` に `.with_target("utattemix", Level::INFO)` を足し、コメントを「vox-core と vox-app (bin のクレート名 `utattemix` と、`vox_app`) の INFO 以上」の趣旨に改める
- [ ] **Step 4: 文書**: tech-spec.md のクレート構成の vox-app の行に実行ファイル名 `utattemix.exe`、ログの記述 (393 行付近) に vox-app の出来事のターゲットが `utattemix` で始まり絞り込みに加えていること。 ADR 0024 の 17・39・50 行の `vox_core` と `vox_app` の記述に `utattemix` を加える。 README.md に実行ファイルの場所の 1 行
- [ ] **Step 5: 検証**
  - `cargo metadata --no-deps --format-version 1` から vox-app の bin のターゲットの名前の一覧が `["utattemix"]`
  - `cargo build -p vox-app` の後 `target/debug/utattemix.exe` がある
  - `cargo run -p vox-app` が `--bin` なしで起動する (数秒後に止める)
  - `git grep -n "vox-app.exe" -- . ':!docs/superpowers' ':!docs/thoughts'` が 0 行
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` が通る
- [ ] **Step 6:** コミット `feat: 実行ファイル名を utattemix.exe にする`
