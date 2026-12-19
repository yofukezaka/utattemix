# 編集履歴の増え方の計測 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 長い作業で編集履歴 (版のスタック) が増えたときの `history.bin` の大きさ・メモリ・保存の時間を測り、上限が要るかを `docs/thoughts/2026-12-20-history-growth.md` に記録する (Issue #185、f084)。 アプリの挙動は変えない。

**Architecture:** 計測は vox-core のクレートの中の `#[cfg(test)]` のモジュール `history_growth.rs` に置き、`#[ignore]` のテストとして release で手で実行する (#152 の V5 と同じ形)。 クレートの中に置くので、`History`・`Command::apply`・`build_project_data` を本番と同じ経路で使える。 `history.bin` の大きさと書き出しの時間は公開の `vox_io::project::serialize_history` (中で `encode_history` を呼ぶ) で測る。 編集履歴のメモリは、版の列から届く `Document`・トラック・フレーズ・音符を、`Arc` のポインターで重複を除いて数える。 プロセスのメモリは、テストから `powershell` を起こして自分のプロセスの `PrivateMemorySize64`・`WorkingSet64` を読む (新しい依存を加えない)。

**Tech Stack:** Rust (vox-core のテスト)、`vox_io::project::serialize_history`、PowerShell の `Get-Process`

**Spec:** docs/superpowers/specs/2026-12-17-f084-history-growth-investigation.md (design doc: docs/superpowers/specs/2026-12-17-code-review-followup-design.md の f084)

## Global Constraints

- 上限の実装は含めない。 アプリの挙動は変えない。 アプリのコード (計測のための補助を除く) を変えない
- 既存のテストが期待値 (literal) を変えずに成功する。 計測のためのコードは CI (フォーマット・lint・テスト・ライセンス検査) を通る
- 新しい依存を加えない (ADR を要する変更をしない)
- 手元の音源を使わない。 音源をリポジトリに入れない (docs/test-audio.md)。 解析の結果は合成する
- 保存形式 (`history.bin`) を変えない
- 上限か別の対策が要る場合も Issue を作らず、記録とオーケストレーターへの報告にとどめる

## 実装計画で決めること への答え

- **筋書きの数:**
  - トラックは 3 本: カラオケ 1 本 (解析なし)、メインのボーカル 1 本 (音符 600、フレーズ 80)、ハモリのボーカル 1 本 (音符 300、フレーズ 40)。 4〜5 分の歌ってみたの規模
  - 筋書きは 4 つ。 それぞれ空の履歴から版を 10,000 まで積む。 測る点は版の数が 0・500・1,000・2,000・5,000・10,000 のとき
    - (a) 1 つの音符の操作: `SetNoteCenters` (音高のドラッグ)・`SetNoteScale` (揺れの量)・`DrawNoteCurve` (カーブを描く) を順に回し、対象の音符は決まった種から擬似乱数で選ぶ
    - (b) `ApplyPitchCorrection { amount: 1.0 }` と `ClearPitchCorrection` を交互に (キーは最初に `SetKey` で 1 回だけ決め、その版は数に含める)
    - (c) `SetOffset` をメインのボーカルに、値を 1 ずつ変えて
    - (m) 混ぜた筋書き: (a) 90%、(b) 5%、(c) 5% (実際の作業に近い割合の目安)
  - 数時間の作業で積まれる版の数の目安: 1 回の編集を 3〜5 秒とすると 3 時間で約 2,000〜3,600。 10,000 はそれを超える
- **メモリの測り方:**
  - 編集履歴のメモリ: 版の列から届く `Arc` (版の `Document`、トラック、フレーズ、解析結果など、`Arc` で共有される単位) をポインターで重複を除いて数え、それぞれ `size_of` と、持つ `Vec` などの `capacity × size_of` を足す。 `Arc` の数と合計のバイトの両方を出す。 数え方を確かめる単体のテストを置く (同じ `Arc` を 2 つの版が持っても 1 回だけ数える)
  - プロセスのメモリ: 測る点ごとに `powershell -NoProfile -Command "(Get-Process -Id <pid>).PrivateMemorySize64, (Get-Process -Id <pid>).WorkingSet64"` を起こして読む。 起こせないときは「測れない」と出して続ける
- **時間:** `build_project_data` (UI スレッドが全版を複製する時間) と `serialize_history` (ワーカーの `encode_history`) を、測る点ごとに 11 回測って中央値・最小・最大を出す。 `build_project_data` の `registry_sources`・`pitch_marks` は空、`view` は既定値でよい
- **計測のコードを残すか:** 残す。 `crates/vox-core/src/history_growth.rs` の `#[cfg(test)]` のモジュールにし、計測のテストは `#[ignore]`。 実行は `cargo test -p vox-core --release history_growth -- --ignored --nocapture --test-threads=1`。 CI では計測を走らせず、数え方の単体のテストだけが走る
- **記録のファイルの日付:** 2026-12-20 (`docs/thoughts/2026-12-20-history-growth.md`)
- **各検証項目の確かめ方:**
  - H1・H2: 計測のテストの出力 (表) を記録に貼る。 PR のレビューで、4 つの筋書きと 6 つの測る点の値がそろっていることを確かめる
  - H3: PR のレビューで、記録の項目 (条件、結果、結論と理由、要る場合の案と次の Issue の提案) を確かめる
  - H4: `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check`、`cargo deny check licenses`。 `git diff main --stat` で `#[cfg(test)]` の外のコードが変わっていないことを確かめる (lib.rs の `mod` の 1 行を除く)

## Review Focus

- 版が `Arc` を共有していても、数え方が二重に数えない (単体のテストで確かめる)。 逆に、共有していない複製を 1 回にまとめてしまわない (ポインターで比べ、内容で比べない)
- `Command::apply` が `None` (何も変えない) を返した操作を版として数えない。 筋書きの各操作が実際に新しい版を積んでいることをアサートで確かめる (版の数 = 積んだ回数)
- (b) で `ApplyPitchCorrection` が何も変えない (キーがない、音符がない) と版が積まれない。 キーと音符を持つ文書から始める
- 計測の結果は release で取る。 debug の値を記録に書かない。 記録に、計測した CPU・メモリ・OS・ビルドの種類を書く
- 結論は数値から導く。 選択肢 3 つ (上限は要らない / 上限が要る / 別の対策が要る) のどれかを選び、判断の基準 (たとえば、10,000 版でのメモリ・`history.bin` の大きさ・保存 1 回の UI の止まる時間が、どの値を超えたら問題とするか) を先に書いてから当てはめる

---

### Task 1: 計測のテストを足す

**Files:**
- Create: `crates/vox-core/src/history_growth.rs`
- Modify: `crates/vox-core/src/lib.rs` (`#[cfg(test)] mod history_growth;` の 1 行)

**Interfaces:**
- Produces:
  - `fn history_memory(versions: &[Arc<Document>]) -> MemoryTally` (`MemoryTally { arcs: usize, bytes: usize }`)
  - `fn growth_document() -> Document` (3 本のトラック、メイン 600 音符・80 フレーズ、ハモリ 300 音符・40 フレーズ、キーを持つ)
  - 筋書きを回して測る点ごとの行を出す関数と、4 つの `#[ignore]` のテスト `history_growth_a_single_note`・`history_growth_b_pitch_correction`・`history_growth_c_offset`・`history_growth_m_mixed`

- [ ] **Step 1: 数え方の単体のテストを書く**
  - `history_memory_counts_a_shared_arc_once`: 1 つの版の履歴と、その版から 1 つの音符だけを変えた版を足した履歴を比べ、2 版の `arcs` が 1 版の `arcs` より少しだけ多い (変わったフレーズ・トラック・`Document` の分だけ) こと、同じ `Arc<Document>` を 2 回並べた列の値が 1 回の列と同じであることを確かめる
  - `history_memory_counts_unshared_copies_twice`: `Document` を深く複製した (共有しない) 2 版の `bytes` が 1 版のおよそ 2 倍であることを確かめる
  - `growth_document_has_the_scenario_scale`: `growth_document()` のトラック数 3、音符の数 600・300、フレーズの数 80・40、キーがあること
- [ ] **Step 2: 失敗することを確かめる** (`cargo test -p vox-core history_growth`)
- [ ] **Step 3: `history_memory`・`growth_document` と筋書きの計測を実装する**
  - 版は `History::push` で積み、操作は `Command::apply` を本番と同じに使う (`apply` が `None` を返したら panic して知らせる)
  - 測る点ごとに 1 行: 筋書き、版の数、`history.bin` のバイト、版あたりの増え (前の点との差 ÷ 版の差)、`arcs`、`bytes`、プロセスの Private・WorkingSet、`build_project_data` と `serialize_history` の中央値・最小・最大
  - 合成の解析結果の作り方は既存のテスト (`pitch_correction.rs`・`command.rs` のテストの文書の組み立て) に合わせる
- [ ] **Step 4: 単体のテストが通り、計測のテストが `--ignored` で最後まで走ることを確かめる** (debug で 1 つの筋書きを短く回してよい。 版の数の上限を定数にし、テストの中で変えない)
- [ ] **Step 5: fmt・clippy・`cargo test --workspace` を通してコミット** (`test: 編集履歴の増え方を測るテストを足す`)

### Task 2: release で測り、記録を書く

**Files:**
- Create: `docs/thoughts/2026-12-20-history-growth.md`

**Interfaces:**
- Consumes: Task 1 の 4 つの `#[ignore]` のテスト

- [ ] **Step 1: release で 4 つの筋書きを測る**: `cargo test -p vox-core --release history_growth -- --ignored --nocapture --test-threads=1`。 出力をそのまま記録の付録に貼る
- [ ] **Step 2: 記録を書く** (形式は CLAUDE.md の `## 判断結果の記録`: 日付・対象・選択肢・選んだ理由)
  - 計測の条件: 筋書き、音符とトラックの数、版の数、計測した環境 (CPU・メモリ・OS)、ビルドの種類 (release)、実行のコマンド
  - 結果: 筋書きごとの表 (版の数ごとの `history.bin`・編集履歴のメモリ・プロセスのメモリ・2 つの時間) と、版あたりの増え方
  - 判断の基準を先に書き、結論 (上限は要らない / 上限が要る / 上限ではなく別の対策が要る) と理由
  - 上限か別の対策が要る場合は、原則 1 (すべての編集を Undo できる) との両立の案と、次に作る Issue の提案
- [ ] **Step 3: コミット** (`docs: 編集履歴の増え方の計測と上限の要否を記録する`)
