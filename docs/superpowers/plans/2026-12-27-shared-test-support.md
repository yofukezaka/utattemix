# テストの補助の共通化 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** テストの補助の写しをまとめ、補助を直すときに 1 か所で済むようにする。 本番の動きと、テストが確かめる内容は変えない (Issue #430、f196)。

**Architecture:** ワークスペースの型を使わない一時フォルダは vox-testkit、vox-core と vox-app の両方が使う偽物は vox-core の `test-hooks` のモジュール `test_doubles`、1 つのクレートだけが使う補助はそのクレートのテスト用のモジュールに置く。

**Tech Stack:** Rust 1.100.1、egui_kittest 0.38 (依存ライブラリは増やさない)

**Spec:** `docs/superpowers/specs/2026-12-27-duplicate-code-cleanup-design.md` (design doc)、`docs/superpowers/specs/2026-12-27-f196-shared-test-support.md` (feature doc。 検証項目 T1〜T14)

## Global Constraints

- 変えるのは、テストのコード、`#[cfg(any(test, feature = "test-hooks"))]` のモジュール、vox-testkit、`Cargo.toml` のコメント、`docs/tech-spec.md` だけ。 本番コード、どのクレートの `[dependencies]`・`[dev-dependencies]` の項目、`.github/workflows/` も変えない。
- 既存のテストを消さず、名前、期待値、確かめる内容を変えない。 例外は `make_junction_needs_both_the_command_and_a_reachable_folder` の 2 つを 1 つにすることだけ。 期待値を変える必要が出たら、作業を止めて報告する。
- feature doc の `## 範囲外` と、各節の「対象外」に触らない。
- 一時フォルダは、その中のファイルを開いているもの (セッション、メモリマップなど) より後に捨てる。 今の捨てる順 (フィールドの並び) を変えない。
- 補助が失敗したときに、呼び出し側の行と、見つからなかった部品や項目の名前が分かるようにする。 失敗する補助と、それを呼ぶ補助に `#[track_caller]` を付ける。
- 新しい共通の補助には、その動きを確かめるテストを付ける。 期待値は literal で書く。 すでに動いているコードをまとめる作業なので、足すテストは変異 (補助を 1 か所だけ誤りに書き換える) で落ちることを確かめる。 変異はコミットしない。
- 識別子は英語、コメントと文書は日本語。 コミットは `test: <要約> (#430)` (文書は `docs:`)。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 共有のモジュールの名前と分け方 | `vox_core::test_doubles` の下に `stop`・`project_fs`・`autosave_fs`・`clock` (Task 2) |
| `Gate` と `StopHandle` の口 | 到着の知らせのチャンネルは標準ライブラリの `mpsc` にし、型の中に隠す。 止まる側と待つ側の組は `StopPoint::new` だけが作る。 毎回止まる `StopPoint` と、最初の 1 回だけ止まる `StopSignal` に分ける。 チャンネルの容量の違い (1、16、上限なし) は、上限なしにそろえる。 送る回数がどれも容量に届かないので、動きは変わらない |
| 各クレートの `TempDir` | vox-io は共通版を再公開する。 vox-core と vox-app の `app_tests` は、キャッシュ用の関数を持つ型の中に共通版を持つ (`Drop` は書かない)。 vox-app のほかの 4 つは共通版を使い、`fonts.rs` の `write` と `mkdir` は関数にする |
| `ffmpeg_inputs.rs` の、作る前に消す動き | なくす。 代わりに共通版が、同じ名前のフォルダが既にあれば次の番号を使う。 前の実行の残りを避ける目的を、すべてのクレートで満たす |
| `project_test_support.rs` の公開しない部分 | `stop_job_hook` は今のファイルに残す |
| 画面操作の補助の名前とファイル | `crates/vox-app/src/app_tests/ui_actions.rs` (Task 3) |
| カバレッジのコマンドと、テストのコードを除く方法 | f195 と同じ (`cargo llvm-cov --workspace --lcov --output-path <ファイル>`。 数えるのは手元のスクリプト。 リポジトリに入れない)。 オーケストレーターが行う |
| 検証項目の確かめ方 | 次の表 |

| ID | 確かめ方 |
| --- | --- |
| T1、T12 | `git diff origin/main...HEAD` の読み合わせ (`Cargo.toml` はコメントの行だけ) |
| T2 | `cargo tree -p vox-app -e features,normal` の出力に `test-hooks` がない。 `cargo tree -p vox-app -e features,dev` にはある |
| T3 | `cargo check -p vox-core`、`cargo clippy -p vox-core --features test-hooks -- -D warnings`、`cargo test -p vox-core` (Task 2) |
| T4 | `temp.rs` のテスト (Task 1) と、`cargo test --workspace` の前後の一時フォルダの一覧の比較 |
| T5、T7 | `test_doubles` のテスト (Task 2) |
| T6 | 既存の自動保存のテスト |
| T8 | `ui_actions.rs` のテスト (Task 3) |
| T9 | 既存のテストと差分の読み合わせ (Task 4) |
| T10 | `cargo test --workspace`。 `ffmpeg_inputs.rs` は `cargo test -p vox-io --test ffmpeg_inputs -- --ignored` (ffmpeg のある環境) |
| T11 | `cargo test` の一覧の比較とカバレッジ (オーケストレーター) |
| T13 | feature doc の `### 探し方` の検索 |
| T14 | Task 2 の Step 6 の読み合わせ |

着手時の洗い直しで、f195 が足した `ThreadNameFs` の写し (`settings_store_tests.rs` と `recent_projects_tests.rs`) が見つかった。 同じ役目で同じ動きなので、Task 4 に含める。 `save_to_new_dir` と `save_v9_to_new_dir` は、今はどちらも版 9 で書くので、1 つの関数にする。

## Review Focus

- 前の実行が同じプロセス ID で残した一時フォルダがある。 期待: 残りを使わず、別の空のフォルダになる (Task 1)。
- 止めたままのテストが失敗した。 期待: 30 秒で失敗し、固まらない (Task 2)。
- 偽のファイル操作で、存在の確認に失敗の規則を付けた。 期待: 結果は実際の有無のまま変わらない (Task 2)。
- 同じ名前の文字が 2 つ描かれている。 期待: 補助が失敗する (Task 3)。

---

### Task 1: 一時フォルダ

**Files:**
- Modify: `crates/vox-testkit/src/temp.rs`
- Modify: `crates/vox-io/src/test_support.rs`、`crates/vox-io/tests/ffmpeg_inputs.rs`
- Modify: `crates/vox-core/src/test_support.rs`
- Modify: `crates/vox-app/src/app_tests.rs`、`edit_tool.rs`・`note_select_tool.rs`・`fonts.rs`・`tempo_window.rs` のテスト

**Interfaces (Produces):**

- `vox_testkit::TempDir` の口 (`new(label: &str)`、`path()`) は変えない。 `new` は、親のフォルダに `create_dir` で 1 つ作り、同じ名前が既にあれば次の番号で作り直す。 ほかのエラーでは panic する。 中身は `fn create_in(base: &Path, label: &str, counter: &AtomicU64) -> PathBuf` に分け、テストから呼ぶ
- vox-io: `pub(crate) use vox_testkit::TempDir;`
- vox-core と vox-app `app_tests`: `struct TempDir { dir: vox_testkit::TempDir }`。 今ある関数 (`path`、`cache_dir`、`pcm_dir`、`write`、`pcm_files`、`tmp_files`) の名前と動きをそのまま残す。 `write` が親のフォルダを作るか、`tmp_files` が並べ替えるかの違いも残す
- `tempo_window.rs` は、フォルダを先に作る形に変わるだけで、捨てる順 (セッションより後) は変えない
- `ffmpeg_inputs.rs` の `path(file_name)` を使う箇所は、`path().join(file_name)` にする

- [ ] **Step 1: `temp.rs` にテストを足す** (既存の `temp_dir_is_removed_on_drop` は残す)

```rust
// an_existing_folder_is_not_reused: 自分の一時フォルダを base にし、counter = 0 で create_in(base, "x")。
//   できたフォルダに "old.txt" を書く。 counter を 0 に戻して、もう一度 create_in(base, "x")
//   → 1 つ目と違うパス、中身は空、1 つ目の "old.txt" は残っている
// a_missing_base_fails: ない base では panic する (無限に回らない)
```

- [ ] **Step 2: 1 つ目がアサーションで落ちることを確かめてから実装し、`cargo test -p vox-testkit` を通す**
- [ ] **Step 3: 8 か所の写しを置き換え、`cargo test --workspace` を通してコミットする** (`test: 一時フォルダの補助を vox-testkit に 1 つにまとめる (#430)`)
- [ ] **Step 4: ffmpeg が PATH にあれば `cargo test -p vox-io --test ffmpeg_inputs -- --ignored` を実行し、結果を報告に書く**。 なければ、ないことを書く
- [ ] **Step 5: `cargo test --workspace` の前後で、一時フォルダの `utattemix-*`・`vox-*` の一覧を比べ、増えていないことを確かめる** (前からある残りは消さない)

---

### Task 2: 共有の偽物

**Files:**
- Create: `crates/vox-core/src/test_doubles.rs`、`crates/vox-core/src/test_doubles/{stop,project_fs,autosave_fs,clock}.rs` (テストは各ファイルの `mod tests`)
- Modify: `crates/vox-core/src/lib.rs` (`test_estimator` と同じ属性の `pub mod test_doubles;`)
- Modify: vox-core の `test_support.rs`・`project_test_support.rs`・`autosave_tests.rs`・`cache_cleaner_tests.rs` と、移した型を使うテスト
- Modify: vox-app の `app_tests.rs`・`app_tests/project.rs`・`app_tests/autosave.rs` と、移した型を使うテスト
- Modify: `crates/vox-core/Cargo.toml` と `crates/vox-app/Cargo.toml` のコメント、`docs/tech-spec.md`

**Interfaces (Produces):**

```rust
// stop.rs
/// 開くまで止める門。 一度開いたら開いたままにする。 30 秒を過ぎたら panic する。
pub struct Gate;            // new() -> Arc<Gate>、wait_open(&self)、open(&self)
/// テストから、止まったことを待って再開させる手。
pub struct StopHandle;      // wait_arrived(&self)、release(&self)
/// 呼ばれるたびに到着を知らせ、再開するまで止まる側。
pub struct StopPoint;       // Clone。 new() -> (StopPoint, StopHandle)、stop(&self)、release(&self)
/// 最初の 1 回だけ止まる側。
pub struct StopSignal;      // new() -> (Arc<StopSignal>, Arc<StopHandle>)、fire(&self)

// project_fs.rs
pub enum Op { OpenRead, CreateNew, SyncAll, Rename, RemoveFile, Exists }
pub struct ScriptFs;        // new、with_base、fail、stop、stop_read_after、fail_write_after、count (引数は今の vox-core のまま)

// autosave_fs.rs
pub enum Op { CreateDirAll, CreateDir, CreateLock, WriteFile, SyncFile, Rename, RemoveFile, RemoveDir }
pub struct ScriptAutosaveFs; // new、make_unreadable、fail、allow、stop、names (引数は今の vox-core のまま)

// clock.rs
pub struct FakeClock;       // new(wall_ns: i128) -> Arc<FakeClock>、set、set_both
```

- 公開する口に crossbeam-channel の型を出さない。 モジュールの中で `[dev-dependencies]` を使わない (`mod tests` の中では使ってよい)。
- 失敗の文 (`止まった処理が再開されない`、`ジョブが止まる位置に届く`、`偽のファイル操作の失敗 (テスト)` など) は今のまま残す。 待つ上限は 30 秒のまま。 上限を引数で渡す非公開の関数に中身を分け、上限のテストは短い値で行う。
- `ScriptFs` は vox-core 版に、vox-app 版の `Op::Exists` (記録と止める規則だけが効く) を足す。 `exists` の結果は今と同じく、`base` を使わずに `RealFileOps.exists(path)` を返す。 パスの照合は vox-core 版 (`*` を含む) にする。
- 移すのは型とその中身だけにする。 `test_support.rs` の `stopping_hook`、vox-app の `stopping_hook` (デコードの 0.5 で止まる) はそれぞれのクレートに残し、`StopSignal` を使う形にしてよい。 `block_create_new` と `cache_cleaner_tests.rs` の `block` は `StopPoint` を使う。
- `logging_tests.rs` と `render_playback_tests.rs` の `Gate` には触らない。
- 使う側は `crate::test_doubles::…` か `vox_core::test_doubles::…` を直接 `use` する。 古い場所からの再公開は残さない。

- [ ] **Step 1: 4 つのモジュールを作り、テストを足す**。 vox-core の今の実装を移してからテストを書き、変異で落ちることを確かめる。

```rust
// stop.rs
// a_gate_blocks_until_it_is_opened: 別のスレッドが wait_open に入り、開くまで終わりの知らせが来ない。 開くと来る。 開いた後の wait_open はすぐ戻る
// a_gate_fails_after_the_limit: 上限 50 ms で開かない → panic の文が "止まった処理が再開されない"
// a_handle_fails_when_nothing_arrives: 上限 50 ms で届かない → panic の文が "ジョブが止まる位置に届く" で始まる
// the_limit_is_thirty_seconds: 上限の定数が 30 秒
// a_stop_point_stops_every_time: 2 つのスレッドが stop を呼ぶ → wait_arrived を 2 回受け取れ、release の後に両方終わる
// a_stop_signal_stops_only_the_first_time: 1 回目の fire は止まる。 止まっている間に、別のスレッドの 2 回目の fire はすぐ戻る
// project_fs.rs (一時フォルダに 10 バイトのファイルを置く)
// a_failure_rule_works_the_given_number_of_times: times 2 → 1・2 回目は指定した種類のエラー、3 回目は成功。 count は 3
// a_read_stop_fires_after_the_given_bytes: 4 バイトの後で止める → 止まるまでに読めたのは 4 バイト、再開の後に残りの 6 バイト
// a_write_failure_starts_above_the_given_bytes: 4 バイトまで → 4 バイトちょうどは書ける、5 バイト目で指定した種類のエラー
// exists_is_recorded_and_can_stop_but_never_fails: fail(Op::Exists) を付けても、あるファイルは true、ないファイルは false。 count は 2。 stop(Op::Exists) では止まる
// patterns_match_a_name_a_path_end_or_a_wildcard: "a.bin"、"dir\\a.bin"、"a*.bin" が合い、"b.bin" は合わない
// relative_paths_are_read_under_the_base: with_base で相対パスの open_read が base の下を読む
// autosave_fs.rs
// rules_apply_until_allowed_and_calls_are_recorded: write_file の失敗 → allow の後は成功。 names は呼んだ順の 2 件。 read_file の失敗は names に載らない
// a_rename_is_matched_by_the_destination
// clock.rs
// the_two_times_move_separately: set(5) → 5 と 5、set_both(7, 3) → 7 と 3
```

- [ ] **Step 2: vox-core のテストを移した型に置き換え、`cargo test -p vox-core` を通す**
- [ ] **Step 3: vox-app のテストを置き換える**。 `AOp`・`AutoFs` は `autosave_fs` の `Op`・`ScriptAutosaveFs` にし、`app_tests/project.rs` の `Op`・`StopSignal`・`ScriptFs` と `app_tests.rs` の `Gate`・`StopHandle` を消す。 `app_tests.rs` の `gate` の項目を直接使う箇所は、`StopHandle` の `Arc` と `release` にする
- [ ] **Step 4: `cargo check -p vox-core`、`cargo clippy -p vox-core --features test-hooks -- -D warnings`、`cargo test -p vox-core` がそれぞれ通ることを確かめる** (警告なし)
- [ ] **Step 5: `cargo test --workspace` を通してコミットする** (`test: vox-core と vox-app の偽物を test-hooks のモジュールにまとめる (#430)`)
- [ ] **Step 6: 文書**。 2 つの `Cargo.toml` のコメントに、`Session::push_version_for_test` に加えて、テストの偽物 (`test_doubles`・`test_estimator`) を vox-app のテストと共有することを書く。 `docs/tech-spec.md` の `## テスト戦略` に、`test-hooks` の役目と vox-testkit との使い分け (ワークスペースの型を使わない部品は vox-testkit、vox-core の型を使い両方のテストが使う偽物は `test-hooks`、1 つのクレートだけが使う部品はそのクレート) を足す。 コミットは `docs: test-hooks の役目と vox-testkit との使い分けを書く (#430)`

---

### Task 3: 画面操作の補助 (vox-app)

**Files:**
- Create: `crates/vox-app/src/app_tests/ui_actions.rs`
- Modify: `crates/vox-app/src/app_tests.rs` (`mod ui_actions;` と再公開) と、`app_tests/` の `beat_snap.rs`・`curve_draw.rs`・`guide_manual_step.rs`・`onset_edit.rs`・`pitch_move.rs`・`menu.rs`・`inspector.rs`・`overwrite_manual.rs`・`auto_correction.rs`・`karaoke_analysis.rs`・`vocal_alignment.rs`・`analysis.rs`・`recent.rs`・`split_merge_mute.rs`・`rhea_sizes.rs`・`toolbar.rs`・`rhea_menus.rs`・`rhea_windows.rs`

**Interfaces (Produces):**

```rust
impl Fixture {
    /// `label` のチェックボックスを押して、落ち着くまで描く。 なければ失敗する。
    #[track_caller]
    pub(super) fn click_checkbox(&mut self, label: &str)
    /// 開いているメニューの項目 `item` を押して、落ち着くまで描く。 なければ失敗する。
    #[track_caller]
    pub(super) fn press_open_menu_item(&mut self, item: &str)
}
/// 文が `text` で、中心が `area` の中にある、描いた文字。 ちょうど 1 つでなければ失敗する。
#[track_caller]
pub(super) fn text_in(shapes: &[Shape], area: Rect, text: &str) -> TextShape
```

- チェックボックスの 5 つの補助は消し、呼び出しを `click_checkbox(<ラベルの定数>)` にする。
- `choose_menu_item` は `click_menu` と `press_open_menu_item` にする。 `edit_menu`・`track_menu`・`choose_overwrite`・`choose_correction_item` は、名前を残して中身を `choose_menu_item` にする。
- 開き方が違う 6 つ (`choose_reanalyze_karaoke`、`choose_reanalyze_position`、`choose_notes`、`choose_recent`、`press_clear_menu_item`、`press_note_menu_item`) は、名前と開き方を残し、押す部分を `press_open_menu_item` にする。 `open_menu` の、サブメニューを開く繰り返しの中身も同じ形なので使う。
- 4 つの文字を探す補助は消し、`text_in` にする。 `rhea_menus.rs` は、描いた図形を取ってから渡す。
- 失敗する補助から呼ばれる `click_menu` などにも `#[track_caller]` を付ける。 描画の回数 (`run`・`run_steps`) は変えない。

- [ ] **Step 1: `ui_actions.rs` を作り、テストを足す** (panic の文は `catch_unwind` で取る)

```rust
// click_checkbox_toggles_the_named_box: 「右ペイン」の「詳細」で「半音に合わせる」を押すと、状態が反対になる
// click_checkbox_fails_with_the_name: "ない部品" → 文に "「ない部品」" を含む
// press_open_menu_item_fails_with_the_name: 「編集」を開いて "ない項目" → 文に "「ない項目」" を含む
// text_in_needs_exactly_one_match: 図形の列を自分で作る。 範囲の中に 1 個 → その文字。 0 個 → 失敗、文に名前を含む。
//   2 個 → 失敗。 同じ文が範囲の外にもう 1 個 → その 1 個だけが見つかる
```

- [ ] **Step 2: 変異で落ちることを確かめる**。 あわせて、使う側の 1 か所の名前をわざと誤らせ、panic の行が使う側のファイルになることを、補助の 3 種類で確かめて報告に書く (戻す)
- [ ] **Step 3: 写しを置き換え、`cargo test -p vox-app` と `cargo test --workspace` を通してコミットする** (`test: 画面操作の補助を 1 つずつにまとめる (#430)`)

---

### Task 4: 同じクレートの中の写し

**Files:**
- Modify: vox-io の `test_support.rs`・`fs_ops.rs`・`instance_lock.rs`・`project_tests.rs`
- Modify: vox-core の `test_support.rs`・`command.rs` のテスト・`analysis_job_tests.rs`・`karaoke_analysis_tests.rs`・`vocal_alignment_job_tests.rs`・`test_estimator.rs`・`settings_store_tests.rs`・`recent_projects_tests.rs`

**Interfaces (Produces):**

- vox-io `test_support::make_junction(link: &Path, target: &Path) -> bool` (`#[cfg(windows)]`)。 確かめるテスト `make_junction_needs_both_the_command_and_a_reachable_folder` も `test_support.rs` の `mod tests` へ移し、1 つにする。 作れないときに呼び出し側が失敗することは変えない
- vox-io `project_tests.rs`: `save_v9_to_new_dir` を消し、同じ中身の `save_to_new_dir` を使う。 版 9 で書くことを説明に書く
- vox-core `test_support::load_track(session: &mut Session, tmp: &TempDir, role: TrackRole, name: &str, bytes: &[u8]) -> TrackId`。 3 つの `load` は名前を残して、これを呼ぶ
- vox-core `test_support::ThreadNameFs` (`SettingsFs` の偽物。 `create_dir_all` を呼んだスレッドの名前を控える。 `name() -> Option<String>`)。 `settings_store_tests.rs` と `recent_projects_tests.rs` の中の写しを消す
- vox-core `command.rs` のテスト: `fn three_note_analysis(edit: impl Fn(&mut Note)) -> VocalAnalysis` に音符の並びを置き、`pm_analysis` と `sc_analysis` は手で直した値だけを書く。 `manual_of` は `note_of` を使う
- vox-core `test_estimator.rs`: 止まって待つ部分を、モジュールの中だけの 1 つの関数にする

```rust
/// `step` が値を返すまで待つ。 上限を過ぎたら `what` の文で panic する。 `step` は、起こされるたびと、
/// キャンセルを見る間隔 (5 ms) ごとに呼ぶ。
fn wait_until<G, R>(
    changed: &Condvar,
    gate: MutexGuard<'_, G>,
    what: &str,
    step: impl FnMut(&mut G) -> Option<R>,
) -> R
```

  `GatedKaraokeAnalyzer` と `GatedVocalAligner` の `wait_for`、`analyze`、`align` が使う。 1 回の中の順 (キャンセル、割合の報告、放されたかの順) と、失敗の文 (`止めた判定が放されない (テストの上限)`、`止めた探索が放されない (テストの上限)` など) を残す。 `GatedEstimator` には触らない

- [ ] **Step 1: 置き換える**。 `wait_until` は、上限を引数で渡す形に分け、`mod tests` で、`step` がすぐ値を返す、別のスレッドの知らせの後に返す、上限 50 ms を過ぎると渡した文で panic する、の 3 つを確かめる
- [ ] **Step 2: 変異 (`three_note_analysis` の `edit` を呼ばない、`load_track` が別の名前で書く、`ThreadNameFs` が名前を控えない、`analyze`・`align` のキャンセルの確認を消す) で、既存のテストが落ちることを確かめる**
- [ ] **Step 3: vox-io と vox-core に分けてコミットする** (`test: vox-io のテストの補助の写しをまとめる (#430)`、`test: vox-core のテストの補助の写しをまとめる (#430)`)。 それぞれの前に `cargo test --workspace` を通す
