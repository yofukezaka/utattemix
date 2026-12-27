# 本番コードの重複の共通化 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 本番コードにある 7 種類の同じ実装を、アプリの動きを変えずに 1 か所ずつにまとめる (Issue #429、f195)。

**Architecture:** 値と文字列の変換は vox-model、ファイルとフォルダの部品は vox-io、ジョブとワーカーの部品は vox-core に置く。 違いは、共通の部品の外 (呼び出し側の `match`) か、ワーカーの処理を表すトレイトの実装に残す。

**Tech Stack:** Rust 1.100.1 (依存ライブラリは増やさない)

**Spec:** `docs/superpowers/specs/2026-12-27-duplicate-code-cleanup-design.md` (design doc)、`docs/superpowers/specs/2026-12-27-f195-shared-production-code.md` (feature doc。 検証項目 R1〜R15)

## Global Constraints

- アプリの挙動、表示、文言、保存形式、音を変えない。 ログの文と項目、進捗の知らせの順、キャンセルできる位置も変えない。
- 既存のテストを消さず、期待値と確かめる内容を変えない。 期待値を変える必要が出たら、作業を止めて報告する。
- どのクレートの `Cargo.toml` も、`.github/workflows/` も変えない。
- design doc と feature doc の `## 範囲外` の項目には触らない (`migrate_*`、`setting_target`、`clears_alignment_reports`、`merge_scoops`、`merge_descents`、`merge_falls`、`MIN_OUTPUT_RATE`、`MAX_OUTPUT_RATE`、自動保存と保存のワーカーなど)。
- 共通の部品は、置いたクレートのテストですべての分岐を通す。 テストの期待値は literal で書く。
- すでに動いているコードをまとめる作業なので、足すテストは、変異 (本番コードを 1 か所だけ誤りに書き換える) で落ちることを確かめる。 変異はコミットしない。
- 識別子は英語、コメントと文書は日本語。 コミットは `refactor: <要約> (#429)`。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 共通の部品の名前とファイル | 各 Task の `Interfaces` のとおり |
| 2 つの書き込みワーカーの違いの渡し方 | トレイト `WriteHandler` の実装と、送れなかったときの結果を作るクロージャー (Task 3) |
| 読み込み・再リンク・プロジェクトを開くジョブの違いの渡し方 | 共通の関数は `Result<PreparedSource, LoadError>` を返し、違いは各ジョブの `match` に残す。 期待するハッシュは `Option`、段階の番号の始まりは引数で渡す (Task 2) |
| スレッドを始められない経路と、依頼を送れない経路のテスト | `WriteWorker::start_with` にスレッドの始め方を渡す。 失敗を返せば前者、受け取った処理を実行せずに捨てれば (受け手が閉じる) 後者になる (Task 3) |
| `cargo llvm-cov` のコマンド | `cargo llvm-cov --workspace --lcov --output-path <ファイル>`。 `#[cfg(test)]` の項目とファイル、`test-hooks` のときだけ作る項目、`tests/`、`benches/`、vox-testkit の行は、出力をスクリプトで数えるときに除く。 スクリプトはリポジトリに入れない。 計測はオーケストレーターが、分岐元とブランチの最後の 2 回行う |
| 直す順とコミットの分け方 | Task 1 → 2 → 3。 コミットは 7 種類ごとに分ける |
| 検証項目の確かめ方 | 次の表 |

| ID | 確かめ方 |
| --- | --- |
| R1 | 新しい `app_data` のテスト (値なし、空、1 文字)、既存の `load_tests.rs`・`logging_tests.rs` |
| R2 | 新しい `sample_rate` のテスト (7999、8000、384000、384001)、使う箇所ごとの既存のテスト。 片側の境界がない箇所は足す (Task 1 の Step 3) |
| R3 | 既存の再生のテスト (`playback_tests.rs`、`render_playback_tests.rs`、`relink_tests.rs` など) |
| R4 | 新しい `hex` のテスト (63・64・65 桁、大文字、`/`・`:`・`` ` ``・`g`)、3 つの型の既存のテスト |
| R5、R6 | 既存の `session_tests.rs`・`relink_tests.rs`・`project_tests.rs`・`cache_job_tests.rs` と、Task 2 で足すテスト |
| R7、R8 | 新しい `write_worker_tests.rs`、既存の `settings_store_tests.rs`・`recent_projects_tests.rs`・`logging_events_tests.rs` |
| R9 | 新しい `byte_reader` のテスト、既存の `analysis_file.rs`・`pitch_marks_file.rs` のテスト |
| R10 | `cargo test --workspace` |
| R11、R12 | `cargo test --workspace -- --list` の比較と `cargo llvm-cov` (オーケストレーター) |
| R13 | `git diff --name-only origin/main...HEAD` に `Cargo.toml`・`Cargo.lock`・`.github/` がない |
| R14 | feature doc の `### 探し方` の検索 |
| R15 | `docs/tech-spec.md`・`docs/glossary.md` の読み合わせ (Task 3 の Step 6) |

## Review Focus

- プロジェクトを開いている途中、2 つ目の音源の波形ピークの段階でキャンセルした。 期待: 何も変わらず、全体がキャンセルで終わる (Task 2)。
- 設定フォルダに書けない PC で、最近使った項目の書き込みが panic した後、次の操作を渡した。 期待: 失敗した操作も次の書き込みに入る (既存のテストと Task 3)。
- 依頼が 2 件以上たまったまま書き手を捨てた。 期待: すべて書いてから戻る (Task 3)。
- 依頼を送れなかったのに待ちの数が残る。 期待: `wait_idle` がすぐ戻る (Task 3)。

---

### Task 1: 値とファイルの小さな部品 (16 進変換、サンプルレートの範囲、バイト列の Reader、基準フォルダ)

**Files:**
- Create: `crates/vox-model/src/hex.rs`、`crates/vox-model/src/sample_rate.rs`、`crates/vox-io/src/byte_reader.rs`、`crates/vox-io/src/app_data.rs` (テストは各ファイルの `mod tests`)
- Modify: vox-model の `lib.rs`・`source.rs`・`pitch_marks.rs`・`analysis.rs`
- Modify: vox-analysis の `lib.rs` と、`MIN_SAMPLE_RATE`・`MAX_SAMPLE_RATE` を使う `key.rs`・`onset_envelope.rs`・`pyin/mod.rs`・`tempo/mod.rs`・`vocal.rs`
- Modify: vox-io の `lib.rs`・`decode.rs`・`cache.rs`・`analysis_file.rs`・`pitch_marks_file.rs`・`project_format.rs`・`load.rs`
- Modify: vox-core の `lib.rs`・`analyze_job.rs` と、`SAMPLE_RATE_RANGE` を使う各ファイル、`session.rs` (`default_settings_dir`)、`logging.rs` (`log_dir_under`)
- Modify: vox-app の `startup.rs` (`default_dir`)

**Interfaces (Produces):**

```rust
// vox-model/src/hex.rs (クレートの外には出さない)
/// 32 バイトを 64 桁の小文字 16 進数で書く。
pub(crate) fn write_hex(bytes: &[u8; 32], f: &mut fmt::Formatter<'_>) -> fmt::Result
/// 64 桁の小文字 16 進数を読む。 桁数が違う、大文字を含む、16 進数でない文字を含む場合は `None`。
pub(crate) fn parse_hex(text: &str) -> Option<[u8; 32]>

// vox-model/src/sample_rate.rs (lib.rs から公開)
pub const MIN_SAMPLE_RATE: u32 = 8000;
pub const MAX_SAMPLE_RATE: u32 = 384_000;
pub const SAMPLE_RATE_RANGE: RangeInclusive<u32> = MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE;

// vox-io/src/byte_reader.rs (クレートの外には出さない)
pub(crate) struct Reader<'a> { /* bytes, position */ }
impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Reader<'a>
    pub(crate) fn take(&mut self, len: usize) -> Option<&'a [u8]>
    pub(crate) fn read_u32(&mut self) -> Option<u32>
    pub(crate) fn read_u64(&mut self) -> Option<u64>
}

// vox-io/src/app_data.rs (lib.rs から公開し、vox-core も再公開する)
/// `local_app_data` (`%LOCALAPPDATA%` の値) があり空でなければその値、それ以外は `temp_dir`。
pub fn app_data_base_from(local_app_data: Option<OsString>, temp_dir: &Path) -> PathBuf
/// 今の環境の `%LOCALAPPDATA%` と一時フォルダから決める。
pub fn app_data_base() -> PathBuf
```

- 3 つのハッシュ型の `Display` と `from_hex` は残し、中身を `write_hex` と `parse_hex` にする。 `hex_digit` は `hex.rs` へ移して非公開にする。
- `SAMPLE_RATE_RANGE` は、範囲を確かめる箇所で使う。 各クレートの定数は消し、`use vox_model::…` にする。 `project_format.rs` は `u64` に変えた両端で比べる (今と同じく `u32` に入らない値も範囲の外)。 panic の文、画面の文言、失敗の種類は変えない。
- `read_cents_column`・`read_f32_column` は `analysis_file.rs`、`read_hash` は `pitch_marks_file.rs` に、`&mut Reader<'_>` を受ける関数として残す。
- `cache_dir_under(Option<OsString>)`、`log_dir_under(Option<OsString>, &Path)`、`default_autosave_dir(&Path)` の名前と引数は変えない。 `Utattemix` 以下の名前は今の箇所に残す。

- [ ] **Step 1: 16 進変換**。 `hex.rs` のテスト `write_hex_is_lowercase`、`parse_hex_reads_exactly_64_lowercase_digits`:

```rust
// 先頭が 0x0f、末尾が 0xa0、ほかは 0x00 の 32 バイト
// 書くと "0f" + "00" を 30 個 + "a0"。 読み戻すと同じ 32 バイト
// "0" を 63 個: None、64 個: Some([0; 32])、65 個: None
// 64 桁の先頭を "/"、":"、"`"、"g"、"A"、"F" に替える: どれも None
// 64 桁の先頭を "9"、"a"、"f" に替える: 先頭のバイトは 0x90、0xa0、0xf0
```

- [ ] **Step 2: 変異で落ちることを確かめ、`cargo test -p vox-model` を通してコミットする** (`refactor: ハッシュ型の 16 進変換を 1 つにまとめる (#429)`)

- [ ] **Step 3: サンプルレートの範囲**。 `sample_rate.rs` のテスト `the_range_includes_both_ends` は 7999 → 含まない、8000 → 含む、384000 → 含む、384001 → 含まない。 使う箇所 (vox-analysis の 6 つの確認、vox-io の `check_format`・PCM のヘッダー・解析結果・ピッチマーク・プロジェクト、vox-core の 3 つのジョブと `dev/` の確認) ごとに、範囲の両側 4 つの値を確かめる既存のテストがあるかを調べる。 足りない側だけ、その箇所のテストに足す。 どこに何を足したかを報告に書く。 `dev/` は、既存のテストに範囲の確認があるときだけ足す。
- [ ] **Step 4: 変異で落ちることを確かめ、`cargo test --workspace` を通してコミットする** (`refactor: サンプルレートの範囲を vox-model の 1 か所に置く (#429)`)

- [ ] **Step 5: `Reader`**。 `byte_reader.rs` のテスト:

```rust
// take: [1, 2, 3] から take(2) → Some([1, 2])、take(2) → None、続けて take(1) → Some([3]) (失敗しても位置は進まない)
// take(usize::MAX) を位置 1 で呼ぶ → None (足し算があふれない)
// read_u32: [0x04, 0x03, 0x02, 0x01] → Some(0x0102_0304)、3 バイト → None
// read_u64: [8, 7, 6, 5, 4, 3, 2, 1] → Some(0x0102_0304_0506_0708)、7 バイト → None
```

- [ ] **Step 6: 変異で落ちることを確かめ、`cargo test -p vox-io` を通してコミットする** (`refactor: バイト列の Reader を 1 つにまとめる (#429)`)

- [ ] **Step 7: 基準フォルダ**。 `app_data.rs` のテスト `the_base_is_the_value_or_the_temp_folder`:

```rust
// temp_dir は "C:\\tmp"
// None → "C:\\tmp"、Some("") → "C:\\tmp"、Some("D") → "D"、Some("C:\\Users\\a\\AppData\\Local") → その値
```

  `app_data_base()` は、環境変数を書き換えずに、`load_tests.rs` の `default_cache_dir` のテストと同じ書き方で、今の環境の値から literal の手順で求めた期待値と比べる。
- [ ] **Step 8: 変異で落ちることを確かめ、`cargo test --workspace` を通してコミットする** (`refactor: アプリのデータの基準フォルダの決め方を 1 つにまとめる (#429)`)

---

### Task 2: 読み込みの手順と `RenderInputs` の組み立て

**Files:**
- Create: `crates/vox-core/src/source_load.rs`、`crates/vox-core/src/source_load_tests.rs`
- Modify: `crates/vox-core/src/lib.rs`、`load_job.rs`、`relink.rs`、`project_session.rs`、`session.rs`、`segment_planner.rs`
- Test: `relink_tests.rs`、`project_tests.rs`、`cache_job_tests.rs`

**Interfaces (Produces):**

```rust
// source_load.rs
/// 音源を用意して波形ピークまで作った結果。
pub(crate) enum PreparedSource {
    Ready { info: Source, pcm: PcmMap, peaks: WaveformPeaks }, // 型は今の `LoadOutput::Loaded` の項目に合わせる
    HashMismatch,
    Cancelled,
}

/// 読む音源と、ジョブの中での段階の番号の始まり。
pub(crate) struct SourceToPrepare<'a> {
    pub path: &'a Path,
    pub cache_dir: &'a Path,
    /// 期待するハッシュ。 `None` なら確かめない。
    pub expected: Option<SourceHash>,
    /// ハッシュの段階の番号 (続く 2 つがデコードと波形ピーク)。
    pub first_stage: usize,
}

/// ハッシュ、デコード、波形ピークの順に進める。 更新時刻を書けなければ警告を残して続ける。
pub(crate) fn prepare_source(
    ctx: &JobContext,
    env: &LoadEnv,
    source: &SourceToPrepare<'_>,
) -> Result<PreparedSource, LoadError>

// segment_planner.rs (`RenderInputs` の隣)
/// 再生の計画に使う保持の場所 3 つ。 `Session` が 1 つのフィールドとして持つので、`transaction` や `playback` を
/// 可変で借りたままでも `inputs` を呼べる。
pub(crate) struct RenderStores { pub analysis: AnalysisStore, pub pitch_marks: PitchMarkStore, pub time_maps: TimeMapStore }
impl RenderStores { pub(crate) fn inputs(&self) -> RenderInputs<'_> }
```

- `prepare_source` は `load_source_expecting(.., source.expected)` を呼ぶ。 `load_source` は `None` を渡すだけの関数なので、読み込みの動きは変わらない。
- 3 つのジョブに残すのは結果の `match` だけにする。 違いは feature doc の `### 読み込みと再リンク` の表のとおり。 `LoadJob` の `HashMismatch` は `Cancelled` のまま、「期待するハッシュを渡さない読み込みでは起きない」のコメントも残す。
- `Session` の `analysis`・`pitch_marks`・`time_maps` を `render_stores: RenderStores` の 1 つにする。 `RenderInputs { .. }` を組み立てるのは `RenderStores::inputs` だけにする (`session.rs` の 11 か所をすべて置き換える。 ほかのファイルのテストが自分の値で組み立てる箇所は変えない)。
- `complete_pitch_marks`、`poll`、`source_relinked` の「ドキュメントを取り、組み立て、`playback.refresh`」は `rebuild_playback` を呼ぶ。 呼ぶ位置と回数は変えず、呼び出しの前のコメントも残す。 `rebuild_playback` の説明は、比較の設定のほかの用途にも合う文に直す。

- [ ] **Step 1: 変える前の動きを確かめるテストを足す** (今のコードで成功すること)。 既存のテストで確かめているものは足さず、どのテストかを報告に書く。

```rust
// relink_tests.rs
// cancelling_a_relink_during_peaks_changes_nothing: stopping_hook(Stage::Peaks, 0.5) で止めてキャンセル。
//   再リンクの知らせは 0 件、参照切れのまま、音源のパスも元のまま、未保存の印も付かない
// a_failed_time_update_is_logged_and_the_relink_still_completes: 更新時刻を書けないファイル操作で、
//   使い回しのキャッシュから再リンクする。 完了し、"cache file time not updated" の行が 1 行増える
// project_tests.rs
// cancelling_an_open_during_the_peaks_of_the_second_source_changes_nothing: 音源が 2 つのプロジェクトで、
//   2 つ目のピークの途中で止めてキャンセル。 開いた知らせも失敗の知らせも 0 件で、ドキュメントの版とプロジェクトのパスは元のまま
// a_failed_time_update_is_logged_and_the_project_still_opens: 開くことに成功し、同じ文の行が増える (音源 1 つに 1 行)
// a_missing_first_source_does_not_stop_the_next_one: 1 つ目が見つからず、2 つ目は読める。
//   1 つ目は MissingKind::NotFound、2 つ目は登録済み。 逆の順 (最後が参照切れ) も確かめる
```

- [ ] **Step 2: テストを足した状態で `cargo test -p vox-core` を通し、コミットする** (`test: 再リンクとプロジェクトを開くジョブの途中のキャンセルと警告を確かめる (#429)`)

- [ ] **Step 3: `prepare_source` を作り、3 つのジョブを置き換える**。 `source_load_tests.rs` は、`JobContext` を使うほかのテスト (`job_tests.rs`) の作り方にならい、次を確かめる: 成功 (期待するハッシュなしと一致)、ハッシュ違い (`HashMismatch`)、`LoadError::NotFound`、ピークの段階の開始でのキャンセルと途中でのキャンセル (どちらも `Cancelled`)、`first_stage` が 0 と 3 のときに進む段階の番号。
- [ ] **Step 4: 変異 (期待するハッシュを常に `None` にする、`Stage::Peaks` の開始の判定を消す、警告を消す) で、それぞれ足したテストか既存のテストが落ちることを確かめ、`cargo test --workspace` を通してコミットする** (`refactor: 音源を用意して波形ピークを作る手順を 1 つにまとめる (#429)`)

- [ ] **Step 5: `RenderStores` を作って置き換える**。 新しい動きはないので、テストは足さない。 変異 (`source_relinked` の `rebuild_playback` の呼び出しを消す、`poll` の呼び出しを消す、`complete_pitch_marks` の呼び出しを消す) で、それぞれ既存のテストが落ちることを確かめる。 落ちないものがあれば、その呼び出しの効き目を確かめるテストを足す。
- [ ] **Step 6: `cargo test --workspace` を通してコミットする** (`refactor: RenderInputs の組み立てと再生の計画の作り直しを 1 か所にまとめる (#429)`)

---

### Task 3: 書き込みワーカー

**Files:**
- Create: `crates/vox-core/src/write_worker.rs`、`crates/vox-core/src/write_worker_tests.rs`
- Modify: `crates/vox-core/src/lib.rs`、`settings_store.rs`、`recent_projects.rs`
- Test: `settings_store_tests.rs`、`recent_projects_tests.rs`、`logging_events_tests.rs`
- Modify: `docs/tech-spec.md`、必要なら `docs/glossary.md`

**Interfaces (Produces):**

```rust
// write_worker.rs
/// 書き込みワーカーごとに違う部分。 ワーカースレッドが持つ。
pub(crate) trait WriteHandler: Send + 'static {
    type Request: Send + 'static;
    type Output: Send + 'static;
    const THREAD_NAME: &'static str;
    /// パニックのログの `task` の名前。
    const PANIC_LOG_NAME: &'static str;
    fn handle(&mut self, request: &Self::Request) -> Self::Output;
    /// `handle` がパニックしたときの結果。
    fn after_panic(&mut self, request: &Self::Request) -> Self::Output;
}

/// 依頼を渡した順にワーカースレッドで処理する。 捨てるときは、残りの依頼を終えてから戻る。
pub(crate) struct WriteWorker<H: WriteHandler> { /* requests, results_tx, results, pending, worker */ }
impl<H: WriteHandler> WriteWorker<H> {
    pub(crate) fn start(handler: H) -> WriteWorker<H>
    /// スレッドの始め方を渡す版 (テスト用の口。 `start` もこれを使う)。
    fn start_with(
        handler: H,
        spawn: impl FnOnce(std::thread::Builder, Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>>,
    ) -> WriteWorker<H>
    /// 待たずに戻る。 ワーカーがいない、または送れないときは、`rejected` が作る結果を結果の列に入れる。
    pub(crate) fn submit(&self, request: H::Request, rejected: impl FnOnce(H::Request) -> H::Output)
    pub(crate) fn try_recv_result(&self) -> Option<H::Output>
    /// すべて終わるまで待つ。 上限を過ぎたら `false`。
    pub(crate) fn wait_idle_for(&self, limit: Duration) -> bool
}
```

- 順番は今のとおりにする。
  - ワーカーは、結果を送ってから待ちの数を減らす。
  - 送れなかったときは、待ちの数を減らしてから失敗の結果を入れる。
  - スレッドを始められなかったときは、待ちの数を触らずに失敗の結果を入れる。
- スレッドには `logging::inherit` を通した処理を渡す。
- `Pending`・`lock`・`finish_one`・`WAIT_IDLE_LIMIT` は `write_worker.rs` へ移し、外で使わないものは非公開にする。
- `SettingsWriter` と `RecentProjectsWriter` の公開の口 (`new`・`write`・`submit`・`try_recv_result`・`wait_idle`・`wait_idle_for`) は、名前、引数、公開の範囲を変えない。 中身は `WriteWorker<…>` を 1 つ持つ形にする。 `SettingsWriter` の `rejected` は `SettingsWriteError::for_dir(&self.dir)` を、依頼の種類と組にして返す。
- `RecentProjectsWriter::wait_idle` は、今と同じく `cfg(test)` で、上限を過ぎたら同じ文で panic する。
- 名前は、設定が `settings-writer` と `settings_write`、最近使った項目が `recent-projects-writer` と `recent_projects_write`。

- [ ] **Step 1: 変える前の動きを確かめるテストを足す** (今のコードで成功すること)

```rust
// settings_store_tests.rs: the_writer_runs_on_the_settings_writer_thread
//   create_dir_all で今のスレッドの名前を控えるファイル操作 → Some("settings-writer")
// recent_projects_tests.rs: the_writer_runs_on_the_recent_projects_writer_thread → Some("recent-projects-writer")
// logging_events_tests.rs: 最近使った項目のパニックのログの名前が "recent_projects_write"
//   (settings_write のテストと同じ形。 既にあれば足さない)
```

- [ ] **Step 2: `cargo test -p vox-core` を通してコミットする** (`test: 書き込みワーカーのスレッドとログの名前を確かめる (#429)`)

- [ ] **Step 3: `write_worker.rs` を既定値を返すスタブで作り、テストを書いて、アサーションで落ちることを確かめる** (`write_worker_tests.rs`。 依頼は数字、結果は文字列の偽の `WriteHandler`)

```rust
// results_come_back_in_the_order_given: 1, 2, 3 → "done 1", "done 2", "done 3"、その後は None
// dropping_an_idle_worker_returns: 依頼 0 件で捨てても戻る
// dropping_the_worker_finishes_every_queued_request: 1 件目で止め、2 件目と 3 件目をためて捨てる。 処理した列は [1, 2, 3]
// a_panic_is_answered_by_the_handler_and_the_next_request_is_handled: 2 でパニック → "done 1", "panicked 2", "done 3"
// the_result_is_available_once_idle: wait_idle_for が true を返した時点で、結果を取り出せる
// wait_idle_for_reports_a_timeout: 止めている間は 50 ms で false、再開した後は true
// a_worker_that_cannot_start_rejects_every_request: start_with に Err を返す始め方 → submit(1) の結果は "rejected 1"、
//   wait_idle_for はすぐ true
// a_request_that_cannot_be_sent_is_rejected: 渡された処理をその場で捨て、空のスレッドを返す始め方 → "rejected 1"、
//   wait_idle_for はすぐ true (待ちの数が残らない)
```

- [ ] **Step 4: 中身を書いて `cargo test -p vox-core write_worker` を通す**
- [ ] **Step 5: `SettingsWriter` と `RecentProjectsWriter` を置き換え、`cargo test --workspace` を通してコミットする** (`refactor: 設定と最近使った項目の書き込みワーカーを 1 つにまとめる (#429)`)
- [ ] **Step 6: 文書**。 `docs/tech-spec.md` の `SettingsWriter` と `RecentProjectsWriter` の説明に、どちらも `write_worker.rs` の `WriteWorker` を使うことを足す。 `RenderInputs`・`TimeMapStore` の説明 (`Session` が持つ) が `RenderStores` を通す形と合うか、`docs/tech-spec.md` と `docs/glossary.md` を Task 1〜3 で変えた名前と置き場所で検索して読み合わせ、違うものだけを直す。 コミットは `docs: 共通化した部品の名前と置き場所を内部仕様に合わせる (#429)`
