# ワークスペースと CI の基盤 実装計画 (Issue #4 / f002)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cargo ワークスペースと 6 クレートの骨組み、toolchain の固定、ライセンス検査、CI、ADR の書式と検査スクリプトを作り、タイトル `Utattemix` の空のウィンドウで起動するアプリを用意する。

**Architecture:** ルートは仮想マニフェスト。 `crates/` の下に lib 5 つ (vox-model、vox-io、vox-render、vox-engine、vox-core) と bin 1 つ (vox-app) を置く。 vox-app は eframe (wgpu) でウィンドウを開き、起動前に Windows のシステムフォントを読んで egui のフォント定義の末尾に足す。 検証の多くは feature doc の `## 検証コマンド` と `## 境界の確認` の PowerShell 関数で行う。

**Tech Stack:** Rust 1.100.1 (edition 2024)、eframe / egui / egui_kittest 0.38、cargo-deny 0.22.3、PowerShell 7、GitHub Actions (windows-latest)

**Spec:** [docs/superpowers/specs/2026-12-09-f002-workspace-foundation.md](../specs/2026-12-09-f002-workspace-foundation.md) (以下 feature doc)。 Issue: https://github.com/yofukezaka/utattemix/issues/4

## Global Constraints

- toolchain: `rust-toolchain.toml` の `channel = "1.100.1"`、`components = ["rustfmt", "clippy"]`。 2026-12-10 に https://static.rust-lang.org/dist/channel-rust-stable.toml の `[pkg.rust]` の `version` が `1.100.1 (20ddd0171 2026-11-25)` であることを確かめた
- ルート `Cargo.toml`: `[package]` なし、`[workspace]` に `resolver = "3"`、`[workspace.package]` に `edition = "2024"` と `rust-version = "1.100"`
- 各クレートの `Cargo.toml`: `edition.workspace = true`、`rust-version.workspace = true`、`license = "MIT"` (literal。 `license.workspace = true` は不可)
- ワークスペース内の依存は vox-app → vox-core の 1 本だけ
- 依存の候補と確かめた版 (2026-12-10、`cargo info`): eframe 0.38.0 (MIT OR Apache-2.0、rust-version 1.95)、egui_kittest 0.38.0 (同)、epaint_default_fonts 0.38.0 (`(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`)、cargo-deny 0.22.3 (rust-version 1.95.0)
- 描画バックエンドは wgpu ([docs/tech-stack.md](../../tech-stack.md))。 eframe の glow は使わない
- `deny.toml`: `[licenses]` の `allow` に `MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0` を含める。 ほかは feature doc の `### ライセンス検査` の手順 (外せるなら外す。 既定のフォントと外せない場合だけ ADR に `- 許可に加えるライセンス: <識別子>` を書いてから加える。 GPL・AGPL は加えない)。 `exceptions` と `clarify` を書かない。 `[graph]` に `targets = ["x86_64-pc-windows-msvc"]`
- フォントの候補は `%WINDIR%\Fonts\` の `YuGothM.ttc`、`meiryo.ttc`、`msgothic.ttc` をこの順。 登録名 `system-jp`、face 番号 0、Proportional と Monospace の末尾に追加。 フォントファイルを同梱しない
- ウィンドウのタイトルは `Utattemix`
- 音声ファイルをリポジトリに追加しない
- コミットメッセージは `<種別>: <要約>` (要約は日本語。 種別は feat / fix / docs / refactor / test / ci / chore)
- 検証コマンドは PowerShell 7 で、worktree のルートで、feature doc の `## 検証コマンド` の前処理を同じセッションで 1 回実行してから実行する。 `## 境界の確認` の表の `\|` は `|` と読み替える

## Review Focus

1. `%WINDIR%` が未設定の環境で起動した場合: パニックせず既定のフォントで起動するべき。 → Task 3 の `default_font_dir` は `WINDIR` がなければ `C:\Windows\Fonts` を返し、G2 と同じくファイルがなければ候補なしで続ける (テスト G2b を Task 3 に置く)
2. 候補のファイルが巨大・読み取り途中でエラー: 全バイトを読み取れたものだけ使い、失敗は次の候補へ (G2 (e) と同じ経路。 `std::fs::read` の失敗を飛ばす)
3. `cargo deny` が Windows 以外のターゲット向けの依存 (wayland、x11 など) のライセンスで落ちる: `[graph] targets` で Windows に限る (K4 の 3 行目)
4. check-adr.ps1 に `-Dependencies` を省略して ADR のフォルダが存在しない場合: 例外で止まらず、全依存を未対応として出し最後に `False` を出すべき (B24 は空のフォルダ。 存在しないフォルダは Task 2 の Step で確かめる)
5. CI で cargo-deny のインストールが toolchain の導入より前に走る: `rustup toolchain install` を最初の cargo より前に置く (B12e)

---

### Task 1: ワークスペースと toolchain の骨組み

**Files:**
- Create: `Cargo.toml`、`rust-toolchain.toml`、`.gitignore` (`/target` の 1 行)
- Create: `crates/vox-model/Cargo.toml`、`crates/vox-model/src/lib.rs` (vox-io、vox-render、vox-engine、vox-core も同じ形)
- Create: `crates/vox-app/Cargo.toml`、`crates/vox-app/src/main.rs`

**Interfaces:**
- Produces: ワークスペースのメンバー `crates/*`。 vox-app は `vox-core = { path = "../vox-core" }` に依存する。 5 つの lib は空 (公開する型なし)。 vox-app の `main.rs` はこの時点では空の `fn main() {}` でよい (Task 3 で置き換える)

- [ ] **Step 1: 失敗を確かめる**

前処理の後に実行: `Test-Workspace ([string[]]@()) @()` が `False`、`Test-Toolchain '' ''` が `False` であることを確かめる (ファイルがないため `cargo metadata` も失敗する)。

- [ ] **Step 2: ファイルを作る**

Global Constraints の値どおりに作る。 ルート `Cargo.toml` は `members = ["crates/*"]`。

- [ ] **Step 3: 検証**

Run: `cargo build --workspace` → 成功。 前処理を実行し直してから K1、K2、K3、K11、K12 (feature doc の `## 検証コマンド`) と B1〜B8b、B20、B21 を実行する。
Expected: すべて feature doc に書いた期待値 (K1 は `True` が 8 行、K2 は 2 行、K3・K11・K12 は `True`)。

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml rust-toolchain.toml .gitignore crates
git commit -m "feat: Cargo ワークスペースと 6 つのクレートの骨組みを作る"
```

### Task 2: ADR の書式と検査スクリプト

**Files:**
- Create: `docs/adr/README.md` (書き方とテンプレート。 feature doc の `### ADR の書式と検査スクリプト` の文面とテンプレートをそのまま使う)
- Create: `scripts/check-adr.ps1`

**Interfaces:**
- Produces: `scripts/check-adr.ps1 [-AdrDirectory <string> = 'docs/adr'] [-Dependencies <string[]>]`。 出力は未対応のクレート名を Ordinal 昇順に 1 行ずつ、最後に `True` / `False`。 `-Dependencies` 省略時は `cargo metadata --format-version 1 --no-deps` の全パッケージの `dependencies[].name` のうちワークスペースのパッケージ名でないものを重複なく集める (`$PSBoundParameters.ContainsKey('Dependencies')` で省略と空配列を区別する)
- 仕様の正本は feature doc の `### ADR の書式と検査スクリプト` の箇条 (README.md を読む対象から除く、`- 対象クレート: ` の行を `,` で分けて trim、大文字・小文字を区別、`[System.StringComparer]::Ordinal` で並べる)

- [ ] **Step 1: 失敗を確かめる**

B16 を実行する。 Expected: スクリプトがないためエラー (FAIL)。

- [ ] **Step 2: README.md とスクリプトを書く**

`-AdrDirectory` のフォルダが存在しない場合は ADR なしとして扱う (Review Focus 4)。 `- 対象クレート: なし` の `なし` はクレート名として扱われてよい (依存名と一致しないため影響しない)。

- [ ] **Step 3: 検証**

Run: K9、B16、B17、B17b、B17c、B18。 加えて `& ./scripts/check-adr.ps1 -AdrDirectory (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())) -Dependencies @('egui')` を実行する。
Expected: K9 は `True` が 7 行、B 系は表の期待値。 最後のコマンドは `egui`、`False` の 2 行 (例外なし)。

- [ ] **Step 4: Commit**

```bash
git add docs/adr/README.md scripts/check-adr.ps1
git commit -m "feat: ADR の書式と依存と ADR の対応を検査するスクリプトを追加する"
```

### Task 3: vox-app のウィンドウ、システムフォント、ライセンス検査

**Files:**
- Modify: `crates/vox-app/Cargo.toml` (依存 `eframe = { version = "0.38", default-features = false, features = [...] }`、dev-dependencies `egui_kittest = "0.38"`。 egui は `eframe::egui` の再エクスポートを使い、直接の依存にしない)
- Modify: `crates/vox-app/src/main.rs`
- Create: `crates/vox-app/src/fonts.rs`、`crates/vox-app/src/app.rs`
- Create: `deny.toml`
- Create: `docs/adr/0001-gui-eframe-egui.md` (`- 対象クレート: eframe, egui_kittest`。 テンプレートの 6 項目を埋める)

**Interfaces:**
- Consumes: Task 2 の `scripts/check-adr.ps1`、`docs/adr/README.md` のテンプレート
- Produces (`fonts.rs`):
  - `pub const FONT_CANDIDATES: [&str; 3] = ["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"];`
  - `pub const SYSTEM_FONT_NAME: &str = "system-jp";`
  - `pub struct SelectedFont { pub file_name: &'static str, pub bytes: Vec<u8> }`
  - `pub fn select_system_font(dir: &std::path::Path) -> Option<SelectedFont>` — 候補を順に `std::fs::read` し、最初に成功したもの。 失敗は飛ばす
  - `pub fn default_font_dir() -> std::path::PathBuf` — 環境変数 `WINDIR` + `Fonts`。 `WINDIR` がなければ `C:\Windows\Fonts`
  - `pub fn add_system_font(defs: &mut egui::FontDefinitions, bytes: Option<Vec<u8>>)` — `Some` なら `font_data` に `system-jp` (`FontData::from_owned(bytes)`、`index = 0`) を登録し、Proportional と Monospace の列の末尾に `system-jp` を push。 `None` なら何もしない
- Produces (`app.rs`): `pub struct VoxApp`、`impl VoxApp { pub fn new(cc: &eframe::CreationContext<'_>) -> Self }`、`impl eframe::App for VoxApp` (中身は空の `CentralPanel`)
- `main.rs`: `main` の中で `select_system_font(&default_font_dir())` → `FontDefinitions::default()` に `add_system_font` → `eframe::run_native("Utattemix", NativeOptions { viewport: ViewportBuilder::default().with_title("Utattemix"), renderer: wgpu, .. }, ...)` の creation 内で `cc.egui_ctx.set_fonts(defs)`。 フォントの読み込みはイベントループの開始前 (`run_native` の呼び出し前) に行う

- [ ] **Step 1: テストを書く (`#[cfg(test)]`、vox-app の `src` の中)**

- `g1_app_renders_three_frames`: egui_kittest の Harness で `VoxApp` (または同じ描画関数) を作り、3 フレーム進める。 パニックしないこと
- `g2_select_system_font`: 一時フォルダ (`std::env::temp_dir()` に一意な名前のフォルダを作り、テストの最後に消す) に feature doc G2 の (a)〜(e) を置き、`select_system_font(&dir).map(|f| f.file_name)` が (a) `Some("YuGothM.ttc")` (b) `Some("meiryo.ttc")` (c) `Some("msgothic.ttc")` (d) `None` (e) `Some("meiryo.ttc")`
- `g2b_default_font_dir_without_windir`: `default_font_dir` の `WINDIR` 未設定時の値の決め方を、環境変数を変えずに確かめられるよう、内部関数 `fn font_dir_from(windir: Option<std::ffi::OsString>) -> PathBuf` を置き、`font_dir_from(None)` が `PathBuf::from(r"C:\Windows\Fonts")`、`font_dir_from(Some("D:\\Win".into()))` が `PathBuf::from(r"D:\Win\Fonts")` (Review Focus 1)
- `g3_add_system_font`: feature doc G3 の (a)(b)。 既定の定義はテストの中で `egui::FontDefinitions::default()` を別に作って得る。 (a) は `[0u8, 1, 2, 3]` を渡し、各 family の最後が `"system-jp"`、長さが既定 + 1、最後を除いた列が既定と同じ、`font_data["system-jp"]` のバイト列が `[0, 1, 2, 3]` で `index == 0`。 (b) は `None` を渡し、両 family の列と `font_data` のキーの集合が既定と同じ

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-app`
Expected: 関数が未定義でコンパイルエラー (FAIL)。

- [ ] **Step 3: 実装する**

Interfaces のとおり。 eframe の features は wgpu を有効にし glow を含めない。 ほかの features (accesskit、default_fonts など) は G1・K10 が通り `cargo deny check licenses` が通る最小の組にする。

- [ ] **Step 4: deny.toml と ADR を書く**

`deny.toml` を Global Constraints のとおりに作り、`cargo deny check licenses` を実行する (cargo-deny 未導入なら `cargo install cargo-deny --locked --version 0.22.3`)。 7 つにないライセンスが出たら feature doc の `### ライセンス検査` の手順に従う。 既定のフォント (epaint_default_fonts の `OFL-1.1`、`Ubuntu-font-1.0`) は外さず、ADR 0001 に `- 許可に加えるライセンス: OFL-1.1` と `- 許可に加えるライセンス: Ubuntu-font-1.0` (実際に cargo-deny が報告する識別子に合わせる) を書いてから `allow` に加える。 外せない依存があれば、失われる機能と許可する識別子を ADR 0001 に書く。 GPL・AGPL が出たら作業を止めて報告する (BLOCKED)。

- [ ] **Step 5: 検証**

Run: `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check`、`cargo deny check licenses`、K4、K8、K10、B9、B10、B10b、B10c、B10d、B24
Expected: テストがすべて成功 (`test result:` に `FAILED` なし、件数 1 以上)、ほかの 3 つの検査が成功、K4 は `True` が 3 行、K8 は `True` の 1 行、K10 は `True` と `Utattemix`、B 系は表の期待値。

- [ ] **Step 6: Commit**

```bash
git add crates/vox-app deny.toml docs/adr/0001-gui-eframe-egui.md Cargo.lock
git commit -m "feat: タイトル Utattemix のウィンドウを開き日本語のシステムフォントを読み込む"
```

### Task 4: CI と規約文書・CLAUDE.md・README の更新

**Files:**
- Create: `.github/workflows/ci.yml`
- Modify: `docs/rules/workflow-2-implementation-stage.md` (手順 4 の 1 つ目の下位項目の 1 行だけ)
- Modify: `CLAUDE.md` (`## 開発コマンドと規約` の本文だけ)
- Modify: `README.md` (`## ビルド` の本文だけ)

**Interfaces:**
- Consumes: Task 3 で決まった cargo-deny の版 (0.22.3)
- 置き換える文面は feature doc の `### 規約文書・CLAUDE.md・README の更新` のコードブロックの中身をそのまま使う

- [ ] **Step 1: 失敗を確かめる**

Run: K5、K6、K7
Expected: ci.yml がない・文面が古いため `False` を含む (K5 はファイルがなくエラー)。

- [ ] **Step 2: ci.yml を書く**

feature doc の `### CI` と `$ciLines` の構成どおり: `on.push` と `on.pull_request` の両方に `branches: [main]` と `paths-ignore: ['docs/**']`、`runs-on: windows-latest`、steps は `actions/checkout@v7` → `run: rustup toolchain install` → `run: cargo install cargo-deny --locked --version 0.22.3` → 4 つの検査を 1 行 1 コマンドで。 ワークフローの `name:` は `CI`。

- [ ] **Step 3: 規約文書・CLAUDE.md・README を置き換える**

- [ ] **Step 4: 検証**

Run: K5、K6、K7、B11〜B12i、B13、B14、B15、B15b、B15c、B19、B19b、B19c、B22、B23、受け入れ条件 6 のコマンド
Expected: K5 は `True`、K6 は `True` が 2 行、K7 は `True` が 4 行、B 系は表の期待値、受け入れ条件 6 は `0`。

- [ ] **Step 5: Commit**

```bash
git add .github/workflows/ci.yml docs/rules/workflow-2-implementation-stage.md CLAUDE.md README.md
git commit -m "ci: GitHub Actions で 4 つの検査を実行し、規約文書と README を更新する"
```
