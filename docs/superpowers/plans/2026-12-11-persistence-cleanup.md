# 永続化の整理 実装計画 (Issue #25)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** スキーマバージョンを `Migrations` から決まる 1 つの値にし、`project.json` と `history.bin` を 1 組の型定義から読み書きし、保存と自動保存のリネームの前に `sync_all` を行う。 保存形式 (版 1) のバイト列と、保存・開く・自動保存のユーザーから見える挙動は変えない。

**Architecture:** `crates/vox-io/src/project_format.rs` の JSON 用の構造体を、`Serialize` と `Deserialize` の両方を持つ所有する型の 1 組にまとめる。 読む側は `Value` → 版の確認 → 移行 → `serde_json::from_value` → 範囲の確認の順にし、`Value` を手で検査する部品をなくす。 現在の版は `Migrations::current_version()` の値を `u32` の引数で保存と自動保存に渡す。 書き出しは `FileOps` と `AutosaveFs` に、パスを取る既定のメソッドを足す。

**Tech Stack:** Rust 1.100、serde 1.0.230 (`derive`)、serde_json 1.0.157 (`float_roundtrip`)、blake3。 依存は増やさない。

**Spec:** [f014 feature doc](../specs/2026-12-11-f014-persistence-cleanup.md)、[design doc](../specs/2026-12-11-phase2-preparation-design.md)。 検証項目 P1〜P15 は feature doc を正とする。

## Global Constraints

- 版 1 の `project.json` と `history.bin` のバイト列を変えない (キーの順、`to_vec_pretty` と `to_vec`、先頭 12 バイト、トラックのハッシュ)
- 既存のテストの期待値 (literal) を変えない (P9、P12)。 関数の引数が増えたことによる呼び出しの式の修正は、期待値の変更に当たらない
- 判定の順 (1)〜(5)、「開けない」(`OpenError::CannotOpen`)・「アプリより新しい版」(`NewerVersion`)・「編集履歴を読み込めなかった」(`history` が `None`) の区別、範囲の端にしてから `versions[current]` と `document` を比べる順、同じ内容のトラックの `Arc` の共有を変えない
- 欠けたキーは不正、未知のキーは無視。 `#[serde(default)]`、欠けたキーを受ける `Option`、`#[serde(deny_unknown_fields)]` を使わない
- 新しいエラーの種類と文を加えない。 `crates/vox-app/src/messages.rs` を変えない
- 依存を増やさない。 vox-model を変えない
- 範囲外: `settings.json` と PCM キャッシュの `sync_all`、フォルダの `sync_all`、`session.json` の読み書きの方式、保存形式の版 2
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- 個人のパスや音源の名前を literal に書かない (テストは一時フォルダか、`C:\audio\vocal.wav` のような作り物のパスを使う)

## Review Focus

- derive した構造体は、`Value` の配列 (位置で並べた値) からも読めてしまう (serde_json 1.0.157 の `src/value/de.rs` の `deserialize_struct`)。 今の読み込みはオブジェクト以外を拒むので、各階層で配列を拒む → Task 1 の「配列に置き換えた階層は不正」のテスト
- 書く側 (u64) と読む側 (i64) の整数の幅の統一で、バイト列や受け付ける値が変わる → P3 のゴールデンと P5 の境界のテスト
- `history.bin` の、どの版も参照しない `tracks` の項目を検査してしまう → P15
- 移行関数を持つセッションで、保存が版 1 を書いてしまう (自動保存と強制の自動保存の経路を含む) → P2
- 書き出しの失敗で `.tmp` が残る、または前回の保存が壊れる → P11

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 型定義の形 | `project_format.rs` に所有する型 (`String`・`i64`・`u64`・`f64`・`bool`・`Vec`) の構造体を 1 組置き、`#[derive(Serialize, Deserialize)]` を付ける。 `id`・`next_track_id`・`fade_in`・`fade_out`・`offset` は `i64`、`sample_rate`・`channels`・`frames`・`current` は `u64`。 書く側はモデルの値を `i64::try_from` などで変換し、収まらなければ `None` を返す。 `role` は `String` とし、既存の `role_name`・`role_from_name` で変換する。 `history.bin` は `HistoryJson<T>` (`tracks: BTreeMap<String, T>`) とし、書く側は `T = TrackJson`、読む側は `T = Value` にする。 トラックのハッシュの計算は `project_format.rs` の中の 1 つの関数に置く。 配列を拒むため、各構造体は「オブジェクトであること」を確かめてから `from_value` する (包む型にするか、変換の前に確かめるかは実装者が決める) |
| 現在の版の渡し方 | `u32` の引数。 `serialize_project(data, schema_version)`、`serialize_history(history, schema_version)`、`write_project(dir, data, history, fs, schema_version)`。 `SaveJob` と `AutosaveSnapshot` に `schema_version: u32` を足し、`Session` が `self.config.migrations.current_version()` を入れる。 定数 `SCHEMA_VERSION` は消す |
| 書き出しの口 | `create_new` の戻り値は変えない。 `FileOps` に `fn sync_all(&self, path: &Path) -> io::Result<()>`、`AutosaveFs` に `fn sync_file(&self, path: &Path) -> io::Result<()>` を、実物に委ねる既定のメソッドとして足す。 実物は書き込みで開き直して `File::sync_all` を呼ぶ |
| `session.json` | 揃えない。 読む側 (`parse_session_json`) は `project_path` に null を許し、型にすると `Option` が要るためである。 検証項目にも含まれない |
| P3 の「前」の出力 | 型を変える前に、今のコードの出力を literal で持つゴールデンのテストを書いて成功させ、型を変えた後も同じテストが成功することで確かめる |
| 検証の手段 | P1〜P12・P15 は `cargo test` (置き場所は各タスク)。 P13・P14 は `## 検証コマンド` |

## 検証コマンド

リポジトリのルートで PowerShell 7 から実行する。

| ID | コマンド | 期待値 | 検証項目 |
| --- | --- | --- | --- |
| C1 | `@(Get-ChildItem crates -Recurse -Filter *.rs \| Select-String -Pattern 'SCHEMA_VERSION' -CaseSensitive).Count` | `0` | P13 |
| C2 | `@(Select-String -Path crates/vox-io/src/project_format.rs -Pattern 'fn (field\|string_field\|bool_field\|f64_field\|i64_field\|u64_field\|array_field)\b').Count` | `0` (`Value` を手で検査する部品が残っていない) | P13 |
| C3 | `@(git diff origin/main...HEAD -- docs/adr/0012-core-serde.md \| Select-String -Pattern '^-[^-]').Count` | `0` (既存の行を消していない) | P14 |
| C4 | `@(Select-String -Path docs/adr/0012-core-serde.md -Pattern '^## 追記').Count` | `2` | P14 |
| C5 | `git diff --name-only origin/main...HEAD -- crates/vox-app/src/messages.rs crates/vox-model crates/vox-engine crates/vox-render` | 出力なし | Global Constraints |
| C6 | `cargo test --workspace` の `test result:` の行 | `FAILED` がなく、合格の合計がベースライン (1416) より多い | P9、P12 |

P13 の「JSON の形が 1 組の型定義だけ」は、C2 に加えてコードレビューで確かめる。

---

### Task 1: ゴールデンのテストと、同じ型定義からの読み書き

**Files:**
- Modify: `crates/vox-io/src/project_format.rs`、`crates/vox-io/src/project.rs` (読み込みの流れが変わる場合だけ)、`crates/vox-io/src/project_tests.rs`、`docs/adr/0012-core-serde.md`

**Interfaces:**
- Consumes: 既存の `encode_project(data, schema_version) -> Option<Vec<u8>>`、`encode_history(history, schema_version) -> Option<Vec<u8>>`、`parse_project(&Value) -> Option<ProjectData>`、`parse_history(&Value, &[Source]) -> Option<HistoryData>`
- Produces: 同じ 4 つの関数のシグネチャと意味を保つ (呼び出し側の `project.rs` を変えずに済む形)。 公開の型 (`ProjectData`・`HistoryData`・`OpenError`・`SaveError`) は変えない

- [ ] **Step 1: ゴールデンのテストを書き、今のコードで成功させる (P3)**

`project_tests.rs` に加える。 期待値は、今のコードの出力を貼り付けた literal (文字列。 `history.bin` は先頭 12 バイトをバイト列の literal、本体を文字列の literal、トラックのハッシュ 64 桁も literal)。

```rust
#[test] fn p3_golden_bytes_of_an_empty_project()                       // トラックなし、既定の表示設定、版 1 つ
#[test] fn p3_golden_bytes_of_one_mono_track()                         // モノラルのソース 1 つ、トラック 1 つ
#[test] fn p3_golden_bytes_of_versions_sharing_a_track()               // 版 3 つ (トラック A だけ → A と B → A の音量を変えたもの)。 history.bin の tracks は 3 項目、versions は 3 つ、current は 1
#[test] fn p3_golden_bytes_of_a_stereo_track_with_a_negative_offset()  // ステレオのソース、offset = -48000、fade_in・fade_out が 0 でない
#[test] fn p3_golden_bytes_of_extreme_floats()                         // volume_db = 5e-324 に当たる値は範囲の端になるため、範囲の中の端の値 (-60.0、6.0、0.1 + 0.2 の結果、-0.0) と、pan = -1.0・1.0、表示設定の小数 (1 / 3 など) を使う
```

Run: `cargo test -p vox-io p3_golden`
Expected: PASS (今のコードで成功する。 これがリファクタリングの基準になる)

- [ ] **Step 2: ゴールデンのテストだけをコミットする**

```powershell
git add crates/vox-io/src/project_tests.rs
git commit -m "test: 保存形式の版 1 のバイト列のゴールデンを加える"
```

- [ ] **Step 3: 読む側の失敗するテストを書く (P5〜P8、P15、配列)**

既存のテストがすでに確かめている組み合わせは重ねない (既存の S28b〜S28d を読んでから書く)。 足すもの:

```rust
// P5: 整数の形
#[test] fn p5_integer_fields_written_as_fractions_exponents_or_2_pow_63_cannot_be_opened()
//   id・next_track_id・fade_in・fade_out・offset のそれぞれを 1.0、1e2、9223372036854775808 にしたもの (15 通り) がすべて CannotOpen
#[test] fn p5_i64_max_is_accepted_and_clamped()
//   next_track_id = 9223372036854775807 で開ける。 fade_in・fade_out = 9223372036854775807 で開け、値がフレーム数になる。 offset = 9223372036854775807 で開け、値が 3600 × サンプルレートになる
#[test] fn p5_an_id_must_stay_below_next_track_id_at_the_i64_limit()
//   next_track_id = 9223372036854775807 のとき、id = 9223372036854775806 は開け、id = 9223372036854775807 は CannotOpen
#[test] fn p5_volume_db_written_as_an_integer_is_accepted()            // "volume_db": 1 → 1.0
#[test] fn p5_sample_rate_limits()                                     // 7999 → CannotOpen、8000 → 開ける、384000 → 開ける、384001 → CannotOpen

// P6
#[test] fn p6_a_negative_fade_in_becomes_zero_and_a_fade_out_over_the_length_becomes_the_length()
//   fade_in = -1 → 0。 frames = 48000 のソースで fade_out = 48001 → 48000、48000 → 48000

// P7: キーの有無。 project.json の必須のキーをすべて (トップ 4、sources[] の 5、document の 2、tracks[] の 12、view の 5、panels の 5) 1 つずつ消す
#[test] fn p7_removing_any_required_key_of_project_json_cannot_be_opened()
#[test] fn p7_removing_any_required_key_of_history_bin_drops_the_history()
//   history.bin の tracks・versions・current、versions[] の next_track_id・tracks、参照されるトラックの 12 のキーを 1 つずつ消す → 開けるが history が None
#[test] fn p7_unknown_keys_at_every_level_are_ignored()
//   project.json と history.bin のすべての階層に "zz_unknown": 1 を足す → 履歴つきで開け、値が元と同じ

// 配列を拒む (Review Focus)
#[test] fn an_array_in_place_of_an_object_cannot_be_opened()
//   project.json の view.panels を [true,true,true,true,true] に、sources[0] と document.tracks[0] と view と document を位置で並べた配列にしたもの → それぞれ CannotOpen
//   history.bin の versions[0] と参照されるトラックを配列にしたもの → history が None

// P8
#[test] fn p8_a_duplicated_key_uses_the_later_value()
//   トラックに "volume_db": -3.0 の後へ "volume_db": 2.0 を足した project.json → 開け、2.0 になる

// P15
#[test] fn p15_a_broken_unreferenced_history_track_is_ignored_and_a_referenced_one_drops_the_history()
//   tracks に、name のキーがない項目・id が 1.0 の項目を足す。 どの版も参照しなければ履歴つきで開ける。 versions[0].tracks にそのキーを足すと history が None
```

Run: `cargo test -p vox-io p5_ p6_ p7_ p8_ p15_ an_array`
Expected: 今のコードでも成功するテストが多い (挙動を変えないため)。 各テストが効いていることは、Step 4 の後に変異 (例: 構造体のフィールドに `#[serde(default)]` を付ける、`id` を `f64` にする、オブジェクトの確認を外す) で確かめ、完了報告に書く

- [ ] **Step 4: 型定義を 1 組にする**

`## 実装計画で決めること への回答` の「型定義の形」のとおり。 `field`・`string_field`・`bool_field`・`f64_field`・`i64_field`・`u64_field`・`array_field` を消し、`parse_*` は `from_value` で得た型からモデルの型への変換 (範囲の確認、端にする処理、`SourceHash::from_hex`、`build_document`) だけを行う。

- [ ] **Step 5: テストが成功することを確かめる**

Run: `cargo test -p vox-io`、続けて `cargo test -p vox-core -p vox-app`
Expected: PASS (ゴールデン 5 件、新しいテスト、既存のテストがすべて成功)

- [ ] **Step 6: ADR 0012 に追記する (P14)**

末尾に `## 追記: 読む側も同じ型定義へ変換する (f014)` の節を足す。 既存の行は消さない。 書くこと: 読む側を `Value` の明示的な検査から `Value` を経由した同じ型への変換に改めたこと、`Option` と既定値の指定を使わないので欠けたキーが今と同じく不正になること、`deny_unknown_fields` を使わないこと、`Value` を経由する理由 (移行関数が `Value` に働く、同じキーが 2 回現れたとき後の値を使う)、構造体が配列からも読めることへの対策。

- [ ] **Step 7: 検査とコミット**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、検証コマンド C2・C3・C4

```powershell
git add crates/vox-io docs/adr/0012-core-serde.md
git commit -m "refactor: project.json と history.bin を同じ型定義から読み書きする"
```

### Task 2: スキーマバージョンの正本を `Migrations` にする

**Files:**
- Modify: `crates/vox-io/src/project.rs`、`crates/vox-io/src/project_tests.rs`、`crates/vox-core/src/project_session.rs`、`crates/vox-core/src/session.rs`、`crates/vox-core/src/autosave.rs`、`crates/vox-core/src/project_tests.rs`、`crates/vox-core/src/autosave_tests.rs`、引数の増加で直す必要があるテストの補助のコード

**Interfaces:**
- Produces:
  - `pub fn serialize_project(data: &ProjectData, schema_version: u32) -> Option<Vec<u8>>`
  - `pub fn serialize_history(history: &HistoryData, schema_version: u32) -> Option<Vec<u8>>`
  - `pub fn write_project(dir: &Path, data: &ProjectData, history: &HistoryData, fs: &dyn FileOps, schema_version: u32) -> Result<(), SaveError>`
  - `SaveJob.schema_version: u32`、`AutosaveSnapshot.schema_version: u32`

- [ ] **Step 1: 失敗するテストを書く**

```rust
// vox-core project_tests.rs (RigOptions.migrations を使う)
#[test] fn p1_the_default_session_saves_schema_version_1_in_both_files()
//   project.json の schema_version == 1、history.bin の先頭 12 バイト == [0x56,0x4F,0x58,0x48,0x49,0x53,0x54,0x31,1,0,0,0]
#[test] fn p2_a_session_with_two_migrations_saves_version_3_and_opens_it_again()
//   何もしない移行関数を project と history に 2 つずつ与える → 保存 → schema_version == 3、ヘッダーの版のバイト == [3,0,0,0] → 同じ設定のセッションで開け、履歴つき (NewerVersion にならない)
#[test] fn p2_version_2_is_migrated_and_version_4_is_newer()
//   上で保存したファイルの schema_version とヘッダーの版を 2 にしたもの → 開ける。 4 にしたもの → 「アプリより新しい版」(ProjectOpenFailure::NewerVersion)

// vox-core autosave_tests.rs
#[test] fn p1_the_autosave_files_carry_schema_version_1()
#[test] fn p2_the_autosave_files_carry_the_version_of_the_session_migrations()   // 移行関数 2 つ → 3。 通常の自動保存と、復旧の強制の自動保存の両方の経路
```

Run: `cargo test -p vox-core p1_ p2_`
Expected: P2 のテストが FAIL (版 1 が書かれる)。 P1 は今も成功する (変異で確かめる)

- [ ] **Step 2: 実装する**

Interfaces のとおり引数を足し、`SCHEMA_VERSION` を消す。 `Session::save_project` と、`autosave_snapshot` を呼ぶ 2 か所で `self.config.migrations.current_version()` を渡す。 vox-io のテストの呼び出しは、版 1 を渡す補助の関数にまとめてよい。

- [ ] **Step 3: テストが成功することを確かめる**

Run: `cargo test --workspace`
Expected: PASS

- [ ] **Step 4: 検査とコミット**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、検証コマンド C1

```powershell
git add crates
git commit -m "refactor: 保存と自動保存が書く版を Migrations から決める"
```

### Task 3: リネームの前の `sync_all`

**Files:**
- Modify: `crates/vox-io/src/fs_ops.rs`、`crates/vox-io/src/project.rs` (`Save::write_new`)、`crates/vox-io/src/autosave_files.rs` (`AutosaveFs`、`SessionDir::write`)、テストの偽の実装 (`crates/vox-io/src/project_tests.rs` の `FaultyFs`、`autosave_files.rs` の `ScriptFs`、`crates/vox-core/src/project_test_support.rs` の `ScriptFs`、`crates/vox-core/src/autosave_tests.rs` の `ScriptAutosaveFs`、`crates/vox-app/src/app_tests/project.rs` の `ScriptFs`、`crates/vox-app/src/app_tests/autosave.rs` の `AutoFs`)

**Interfaces:**
- Produces:
  - `FileOps::sync_all(&self, path: &Path) -> io::Result<()>` (既定のメソッド。 実物に委ねる)
  - `AutosaveFs::sync_file(&self, path: &Path) -> io::Result<()>` (同上)

決めること:
- プロジェクトの保存: `Save::write_new` で、書き込み口を閉じた後に `sync_all(path)` を呼ぶ。 失敗は書き込みの失敗と同じ経路 (`.tmp` を消して `SaveError::WriteFailed`) に乗せる
- 自動保存: `SessionDir::write` で、各ファイルの `write_file` と `rename` の間に `sync_file(&tmp)` を呼ぶ。 失敗は今の失敗の処理 (`.tmp` を消して `Err`) に乗せる
- 偽の実装には、書き出しを記録する操作 (`Op::SyncAll`、`Op::SyncFile` など) と、失敗を差し込む手段を足す。 既存の `count`・`names` の結果が変わらないようにする (既存のテストの期待値を変えない)

- [ ] **Step 1: 失敗するテストを書く**

```rust
// vox-io project_tests.rs
#[test] fn p10_each_tmp_file_is_synced_before_it_is_renamed()
//   呼ばれた順を記録する偽の FileOps で write_project → 記録の中で、"project.json.tmp" の sync_all が "project.json.tmp" からの rename より前、"history.bin.tmp" も同じ。 sync_all はちょうど 2 回
#[test] fn p11_a_failed_sync_of_history_tmp_keeps_the_previous_save()
//   1 回保存 → 内容を変えて、"history.bin.tmp" の sync_all が失敗する偽で保存 → Err(SaveError::WriteFailed)、project.json と history.bin の全バイトが 1 回目と同じ、フォルダに .tmp と .bak がない
#[test] fn p11_a_failed_sync_of_project_tmp_keeps_the_previous_save()   // "project.json.tmp" の側

// vox-io autosave_files.rs の tests
#[test] fn p10_autosave_syncs_each_tmp_file_before_its_rename()
//   記録が ("write_file","history.bin.tmp")、("sync_file","history.bin.tmp")、("rename","history.bin")、… の順で 3 ファイル分 (history → session → project) 並ぶ
#[test] fn p11_a_failed_autosave_sync_removes_the_tmp_file_and_writes_nothing_later()
//   "session.json.tmp" の sync_file が失敗 → Err、session.json.tmp がない、project.json は書かれない (rename の記録に "project.json" がない)

// vox-core project_tests.rs / autosave_tests.rs
#[test] fn p11_a_failed_sync_fails_the_save_like_a_failed_write()       // SessionEvent::ProjectSaveFailed (error は WriteFailed)、変更は未保存のまま
#[test] fn p11_a_failed_autosave_sync_is_reported_as_a_write_failure()  // AutosaveStatus::WriteFailed

// vox-app app_tests/project.rs / app_tests/autosave.rs
#[test] fn p11_a_failed_sync_shows_the_same_message_as_a_failed_save()          // 既存の s6 のテストと同じ literal の文が error_messages に 1 つ
#[test] fn p11_a_failed_autosave_sync_shows_the_same_status_as_a_failed_write() // 既存の a11 のテストと同じ literal のステータスの文
```

Run: `cargo test --workspace p10_ p11_`
Expected: FAIL (コンパイルエラー。 メソッドを既定の実装つきで足した後は、`sync_all` が呼ばれずアサーションで失敗する)

- [ ] **Step 2: 実装する**

Interfaces と「決めること」のとおり。 実物の `sync_all` は、書き込みで開き直して `File::sync_all` を呼ぶ (Windows では読み取り専用で開いたファイルの書き出しが失敗するため)。

- [ ] **Step 3: テストが成功することを確かめる**

Run: `cargo test --workspace`
Expected: PASS。 実物の `RealFileOps::sync_all` と `RealAutosaveFs::sync_file` が実際のファイルで成功すること (一時フォルダに書いたファイルで `Ok`、ないファイルで `Err`) のテストも含める

- [ ] **Step 4: 検査とコミット**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`、`pwsh scripts/check-adr.ps1`、検証コマンド C1〜C5

```powershell
git add crates
git commit -m "feat: 保存と自動保存でリネームの前にファイルを書き出す"
```
