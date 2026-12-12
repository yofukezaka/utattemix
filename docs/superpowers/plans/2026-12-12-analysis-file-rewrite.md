# 名前と中身の合わない解析結果のファイルの書き直し (f033) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 保存 (名前を付けて保存を含む) と自動保存で、保存先の `analysis\` にある同じ名前のファイルの中身を確かめ、名前と合わなければ置き換える。

**Architecture:** 既存のファイルの判定を vox-io の `analysis_file.rs` の 1 つの関数にまとめ、保存 (`project.rs` の `AnalysisPlacement`) と自動保存 (`autosave_files.rs` の `write_analysis_files`) の両方から呼ぶ。 置き換えは、新しく書くときと同じく `.tmp` → 書き出し → リネームで行う。 リネームは既存のファイルを上書きする (`std::fs::rename` は Windows で `MOVEFILE_REPLACE_EXISTING` を使う)。 置き換えたファイルは、保存の失敗の後始末で消す対象に入れない。 vox-core のコードは変えない。 自動保存は今もワーカーで書くので、確かめの読み取りもワーカーで行われる。

**Tech Stack:** Rust、blake3 (既存)

**Spec:** [docs/superpowers/specs/2026-12-12-f033-analysis-file-rewrite.md](../specs/2026-12-12-f033-analysis-file-rewrite.md)。 Issue #82。

## Global Constraints

- 既存のファイルの扱いは次の 3 通りだけとする。 全バイトを読めて、`analysis_hash` が名前と一致すれば書かない。 全バイトを読めて一致しなければ (長さが違う場合を含む)、置き換える。 読めなければ (読み取りの失敗、同じ名前のフォルダ)、書かず、失敗にもしない。
- 比べるのはハッシュだけとする。 `decode_analysis_frames` による形式の検査はしない。
- 置き換えの手順は `<名前>.tmp` に書く → `sync_all` → `<名前>` へのリネームとする。 既存のものを先に消さない。
- 確かめは保存・自動保存のたびに行い、前の結果を使い回さない。
- 置き換えの失敗は、保存では `SaveError::WriteFailed` とし、自動保存では書き込みの失敗 (`WriteFailed`) とする。 保存の後始末では置き換えたファイルを消さない。 `.tmp` は消す。
- 意図して期待値を変える既存のテストは、vox-io `autosave_files.rs` の `write_with_analysis_does_not_write_a_file_whose_name_already_exists` の 1 件だけとする。 ほかの既存のテストは期待値 (literal) を変えない (B9)。
- 確かめの読み取りは、偽のファイル操作の操作の記録に入れない (既存のテストの記録の期待値を変えないため)。
- テストの期待値は literal で書き、本番コードの関数 (`analysis_hash`、`encode_analysis_frames` など) で計算しない。 正しいバイト列は既存のテストの `bytes_of(spec)` (literal から組み立てる) を使う。

## Review Focus

1. 同じ名前のフォルダがあるとき: 置き換えずに成功する。 リネームでフォルダを壊さない (B4 のテスト)。
2. 置き換えの後の段階で保存が失敗したとき: 後始末で置き換えたファイルを消すと、保存の前より悪くなる (B6 のテスト)。
3. 前の保存が落ちて残った `<名前>.tmp` があるとき: 置き換えの書き込みは既存の `write_new_file` のとおり消してから作る。 Task 1 のテストで確かめる。
4. 名前と一致するファイルが毎回読まれる: 読むだけで、`.tmp` もリネームも起きない (B1、更新時刻で確かめる)。
5. 古い版だけが参照するファイルが壊れているとき: 現在の版のファイルと同じく直る (B7・B8 の (b))。

## 実装計画で決めること への答え

| 項目 | 決定 |
| --- | --- |
| 読み取りの操作 | 保存は、`FileOps` に確かめ専用の `read_all(&self, path: &Path) -> io::Result<Vec<u8>>` を足す。 既定の実装は `RealFileOps.read_all` に委ね、`RealFileOps` は `std::fs::read` とする。 `open_read` を使わないのは、vox-core と vox-app の `ScriptFs` が `open_read` を `Op::OpenRead` として記録するためである。 使うと、既存のテストの記録の期待値が変わる。 自動保存は既存の `AutosaveFs::read_file` を使う。 これを上書きする偽のファイル操作はなく、記録にも入らない |
| 読み取りの失敗の差し込み方 | vox-io `project_tests.rs` の `FaultyFs` に `fail_read_all: Option<PathPredicate>` を足す。 一致すれば `PermissionDenied` を返し、記録はしない。 vox-io `autosave_files.rs` の `ScriptFs` には、`fail_read(name)` で登録した名前だけ失敗する `read_file` の上書きを足す (記録はしない)。 vox-core `autosave_tests.rs` の `ScriptAutosaveFs` にも同じく、記録しない `read_file` の失敗の差し込みを足す (B4 の自動保存の状態を確かめるため) |
| 偽のファイル操作の上書きの再現 | 偽のファイル操作はどれも `RealFileOps.rename` / `RealAutosaveFs.rename` (`std::fs::rename`) に委ね、実際の一時フォルダで動く。 Windows の `std::fs::rename` は既存のファイルを置き換えるので、再現のための追加はしない |
| `FileOps::rename` の契約 | doc comment を「`to` にファイルがあれば置き換える」に改める。 実装は今のまま (`std::fs::rename`) とする。 置き換え専用の操作は足さない。 `fs_ops.rs` に、既存のファイルへのリネームで中身が置き換わることを確かめるテストを足す |
| 確かめの関数の置き場所 | `analysis_file.rs` に `pub(crate) enum ExistingAnalysisFile { Absent, Matching, Mismatched, Unreadable }` と `pub(crate) fn check_existing_analysis_file(exists: bool, read: impl FnOnce() -> io::Result<Vec<u8>>, expected: &AnalysisHash) -> ExistingAnalysisFile` を置き、保存と自動保存で共有する。 `exists` が false なら `Absent` とし、`read` を呼ばない |
| `AnalysisPlacement` の後始末 | `placed` には、その保存で新しく書いたファイル (判定が `Absent`) だけを入れる。 置き換えたファイル (判定が `Mismatched`) は入れない。 置き換えのリネームの前に失敗したときは、既存の `writing` (`.tmp`) の後始末で `.tmp` を消す |
| 検証の手段とテストの置き場所 | すべて `cargo test` で確かめる。 次の表のとおり |

| 検証項目 | テスト (ファイル: 関数名) |
| --- | --- |
| B1 | vox-io `project_tests.rs` の `f033` 内の `b1_a_matching_file_is_not_rewritten_by_a_save`。 vox-io `autosave_files.rs` の `b1_a_matching_file_is_not_rewritten_by_an_autosave` |
| B2 | vox-io `f033` 内の `b2_a_file_with_one_changed_byte_is_replaced_by_a_save` と `b2_saving_to_another_project_folder_replaces_its_changed_file`。 vox-io `autosave_files.rs` の `b2_a_file_with_one_changed_byte_is_replaced_by_an_autosave` |
| B3 | vox-io `f033` 内の `b3_a_shorter_longer_or_empty_file_is_replaced_by_a_save`。 vox-io `autosave_files.rs` の `b3_a_shorter_longer_or_empty_file_is_replaced_by_an_autosave` |
| B4 | vox-io `f033` 内の `b4_an_unreadable_file_or_a_folder_with_the_name_is_left_alone_by_a_save`。 vox-io `autosave_files.rs` の `b4_an_unreadable_file_or_a_folder_with_the_name_is_left_alone_by_an_autosave`。 vox-core `autosave_tests.rs` の `analysis_files` 内の `b4_an_unreadable_mismatched_file_is_not_a_write_failure` |
| B5 | vox-io `f033` 内の `b5_a_failed_replacement_fails_the_save_and_keeps_everything_as_before`。 vox-io `autosave_files.rs` の `b5_a_failed_replacement_fails_the_autosave_and_keeps_the_broken_file`。 vox-core `autosave_tests.rs` の `analysis_files` 内の `b5_b6_a_failed_replacement_or_a_later_failure_is_a_write_failure` (`Err` が `AutosaveStatus::WriteFailed` になることを確かめる) |
| B6 | vox-io `f033` 内の `b6_a_failure_after_a_replacement_keeps_the_replaced_file`。 vox-core `project_tests.rs` の `f033` 内の `b6_the_project_left_by_a_failed_save_opens_with_its_analysis_and_history`。 vox-io `autosave_files.rs` の `b6_a_failure_after_a_replacement_keeps_the_replaced_file_in_the_autosave`。 vox-core の上の `b5_b6_…` |
| B7 | vox-core `project_tests.rs` の `f033` 内の `b7_resaving_with_the_history_repairs_both_files_and_opens_with_history`。 vox-app `app_tests/project.rs` の `b7_a_repaired_project_opens_without_the_lost_history_notice` ((a)・(b) の両方) |
| B8 | vox-core `recovery_tests.rs` の `b8_the_next_autosave_repairs_a_changed_file_and_recovery_needs_no_analysis` |
| B9 | `cargo test --workspace` の全件 (Task 3 の検証の手順) |

---

### Task 1: vox-io: 確かめの関数と、保存での置き換え

**Files:**
- Modify: `crates/vox-io/src/analysis_file.rs` (判定の型と関数、そのユニットテスト)
- Modify: `crates/vox-io/src/fs_ops.rs` (`read_all`、`rename` の doc comment、テスト)
- Modify: `crates/vox-io/src/project.rs` (`AnalysisPlacement::write`、`write_project_with_analysis` の doc comment)
- Test: `crates/vox-io/src/project_tests.rs` (`FaultyFs` の `fail_read_all`、新しい `mod f033`)

**Interfaces:**
- Produces: `ExistingAnalysisFile`、`check_existing_analysis_file` (Task 2 が使う)、`FileOps::read_all`

- [ ] **Step 1: 失敗するテストを書く**
  - `analysis_file.rs` のユニットテスト: `check_existing_analysis_file` は、`exists = false` なら `Absent` を返し、`read` を呼ばない (呼ばれたら panic するクロージャで確かめる)。 `bytes_of` 相当の literal のバイト列とその blake3 の literal の 16 進なら `Matching` を返す。 1 バイト変えたものと空のものなら `Mismatched`、`Err(PermissionDenied)` なら `Unreadable` を返す。 期待するハッシュは、テストの中で `blake3::hash` に literal のバイト列を渡して作る (既存の f030 のテストの `hash_of` と同じ作り方)。
  - `fs_ops.rs`: `rename_replaces_an_existing_file` を足す。 `to` に `b"old"`、`from` に `b"new"` を置いて `RealFileOps.rename` を呼ぶと、`to` の中身が `b"new"` になり、`from` がなくなる。 `read_all_reads_every_byte_and_reports_not_found` を足し、`NotFound` を返すことも確かめる。
  - `project_tests.rs` の `mod f033` (f030 の `bytes_of`・`frames_of`・`build`・`save`・`saved_f_g`・`name_of`・`analysis_dir`・`FaultyFs` を使う。 f030 の非公開の補助は `pub(super)` にしてよい。 その場合も期待値は変えない):
    - B1: `saved_f_g` の後、50 ms 待って `FaultyFs::default()` で保存し直す。 F・G の更新時刻とバイト列が前と同じで、`FaultyFs` の記録に `<F の名前>.tmp`・`<G の名前>.tmp` の `sync_all`・`rename` がない。
    - B2 (保存): G のファイルの最後のバイトを `^= 0x01` して保存し直すと、G が `bytes_of(G)` になり、F の更新時刻は変わらない。 記録の `rename` に `<G の名前>.tmp` が 1 回ある。
    - B2 (名前を付けて保存): `copy.voxproj` に F と G を保存し、そのフォルダの F を 1 バイト化けさせる。 `song.voxproj` の保存とは別に、同じ内容を `copy.voxproj` に保存すると、`copy.voxproj` の F が `bytes_of(F)` になる。
    - B3: G のファイルを `bytes_of(G)` の最後の 1 バイトを除いたもの・`bytes_of(G)` に `0x00` を 1 バイト足したもの・空のものにした 3 通りで、それぞれ保存し直すと `bytes_of(G)` になる。
    - B4: (a) `FaultyFs` の `fail_read_all` で G の読み取りを失敗させ、G を化けたバイト列にしておくと、保存は `Ok(())` で、G は化けたバイト列のまま残り、記録に `<G の名前>.tmp` がない。 (b) G のファイルを消し、同じ名前の空のフォルダを作って保存すると `Ok(())` になる。 そのフォルダはフォルダのまま残り、`<G の名前>.tmp` も残らない。
    - B5: G を化けたバイト列にしたうえで、(a) `create_new_if` で `<G の名前>.tmp` の作成を失敗させる、(b) `rename_from(<G の名前>.tmp)` でリネームを失敗させる。 どちらも `Err(SaveError::WriteFailed)` になる。 `project.json`・`history.bin` は保存の前と同じバイト列で、G は化けたバイト列のまま残る。 `analysis\` の名前の一覧は `[F, G]` (並べ替え済み) で、`.tmp` はない。
    - B6: 2 回目の保存の内容を `build(&[F, G, H])` (H = `(48000, 7100.0)`。 f030 の vox-core の H と同じ値) にする。 G を化けさせ、H の `.tmp` の作成を失敗させると、`Err(SaveError::WriteFailed)` になる。 G は `bytes_of(G)` になって残り、H のファイルと `.tmp` は残らない。 `project.json` は保存の前と同じバイト列である。 さらに `rename_from("project.json.tmp")` の場合も、G は `bytes_of(G)` で残り、H は残らない。
    - Review Focus 3: G を化けさせ、`<G の名前>.tmp` に `b"leftover"` を置いて保存すると `Ok(())` になる。 G は `bytes_of(G)` になり、`.tmp` は残らない。

- [ ] **Step 2: テストを実行して失敗を確かめる**

Run: `cargo test -p vox-io f033` と `cargo test -p vox-io check_existing`
Expected: `check_existing_analysis_file` と `read_all` が未定義でコンパイルできない。 スタブを置けば、B2・B3・B6 と Review Focus 3 の置き換えを確かめる assert が失敗する (化けたバイト列が残る)。

- [ ] **Step 3: 実装する**
  - `analysis_file.rs`: `ExistingAnalysisFile` と `check_existing_analysis_file` を置く。 `analysis_hash(&bytes) == *expected` で比べる。
  - `fs_ops.rs`: `FileOps::read_all` を足す (既定は `RealFileOps.read_all`)。 `RealFileOps::read_all` は `std::fs::read` とする。 `rename` の doc comment を「`to` にファイルがあれば置き換える。 Windows ではほかのプロセスがメモリマップしていると失敗する。」に改める。
  - `project.rs` の `AnalysisPlacement::write`: `check_existing_analysis_file(self.fs.exists(&path), || self.fs.read_all(&path), &hash)` で分ける。 `Matching` と `Unreadable` は `continue` する。 `Absent` は今のとおり書き、`placed` に入れる。 `Mismatched` は同じ手順で書くが、`placed` に入れない。 `placed` の doc comment は「この保存で新しく置いたファイル (置き換えたものは含めない)」に改め、`write_project_with_analysis` の doc comment の「同じ名前があれば書かない」も本 feature の規則に改める。

- [ ] **Step 4: テストを実行して成功を確かめる**

Run: `cargo test -p vox-io`
Expected: 全件 PASS。 f030 の A4・A5 の期待値は変えない。

- [ ] **Step 5: コミット**

`git commit -m "fix: 保存で、名前と中身の合わない解析結果のファイルを置き換える"`

---

### Task 2: vox-io: 自動保存での置き換え

**Files:**
- Modify: `crates/vox-io/src/autosave_files.rs` (`write_analysis_files`、その doc comment、`ScriptFs` の `read_file` の失敗の差し込み、テスト)

**Interfaces:**
- Consumes: Task 1 の `ExistingAnalysisFile`、`check_existing_analysis_file`

- [ ] **Step 1: テストを書き、意図した変更を入れる**
  - `write_with_analysis_does_not_write_a_file_whose_name_already_exists` の期待値を変える (feature doc の `### 以前の feature からの意図した変更`)。 関数名を `write_with_analysis_replaces_a_file_whose_name_matches_but_content_does_not` に改める。 `b"existing"` の F は `analysis_bytes(F)` に置き換わり、`.tmp` の書き込みの一覧は `[tmp_name_of(F), tmp_name_of(G)]` になる。
  - 自動保存の B1〜B6 を足す。 準備は既存の `written_with` / `SessionDir::prepare` を使う。
    - B1: `written_with(&tmp, &fs, &[F, G])` の後、50 ms 待ち、同じ `dir` でもう一度 `write_with_analysis` する。 F・G の更新時刻とバイト列が変わらず、2 回目の `write_file` の一覧に `tmp_name_of(F)`・`tmp_name_of(G)` がない。
    - B2: 1 回目の後に F の最後のバイトを `^= 0x01` すると、2 回目で F が `analysis_bytes(F)` になる。
    - B3: −1 バイト・+1 バイト (`0x00`)・空の 3 通りで、同じく置き換わる。
    - B4: (a) `fs.fail_read(&name_of(F))` で読み取りを失敗させ、F を化けさせておくと、`write_with_analysis` は `Ok` で、F は化けたまま残り、2 回目の `write_file` に `tmp_name_of(F)` がない。 (b) F の名前のフォルダがあるときも `Ok` で、フォルダが残る。
    - B5: F を化けさせ、`write_file` / `rename` の失敗を `tmp_name_of(F)` / `name_of(F)` に差し込むと `Err` になる。 3 つのファイルの `rename` は起きず、F は化けたバイト列のまま残る。 `analysis\` に `.tmp` は残らない。
    - B6: 2 回目の内容を `[F, G, H]` にする。 F を化けさせ、G でなく H の `.tmp` の書き込みを失敗させると `Err` になる。 F は `analysis_bytes(F)` で残る。 3 つのファイルのうち `project.json` の `rename` だけを失敗させた場合も、F は `analysis_bytes(F)` で残る。

- [ ] **Step 2: 実行して失敗を確かめる**

Run: `cargo test -p vox-io autosave_files`
Expected: 置き換えを確かめる assert が失敗する (改めた既存のテスト、B2、B3、B6)。

- [ ] **Step 3: `write_analysis_files` を実装する**

`check_existing_analysis_file(fs.exists(&target), || fs.read_file(&target), &hash)` で分ける。 `Matching` と `Unreadable` は書かない。 `Absent` と `Mismatched` は今の手順で書く。 失敗の後始末 (`.tmp` を消す) は今のままでよい (自動保存は書いたファイルを消さない)。 doc comment を本 feature の規則に改める。

- [ ] **Step 4: 実行して成功を確かめる**

Run: `cargo test -p vox-io`
Expected: 全件 PASS。

- [ ] **Step 5: コミット**

`git commit -m "fix: 自動保存で、名前と中身の合わない解析結果のファイルを置き換える"`

---

### Task 3: vox-core・vox-app の通しのテストと文書

**Files:**
- Test: `crates/vox-core/src/project_tests.rs` (新しい `mod f033`。 f030 の `F`・`G`・`H`・`bytes_of`・`frames_of`・`name_of`・`rig_with_f_and_g`・`analysis_names` を使う)
- Test: `crates/vox-core/src/autosave_tests.rs` (`ScriptAutosaveFs` の記録しない `read_file` の失敗、`analysis_files` に B4)
- Test: `crates/vox-core/src/recovery_tests.rs` (B8)
- Test: `crates/vox-app/src/app_tests/project.rs` (B7 の表示)
- Modify: `docs/tech-spec.md` の `## 永続化` (235 行と 237 行の「同じ名前がないものだけ」「同じ名前は書き直さずに使う」)
- Modify: `docs/glossary.md` (`check_existing_analysis_file` の行)

**Interfaces:**
- Consumes: Task 1・2 の振る舞い (コードの変更はない)

- [ ] **Step 1: テストを書く**
  - B6 (vox-core): `ScriptFs` を使う `rig_with_f_and_g` で `song.voxproj` に保存する。 G のファイルを 1 バイト化けさせ、H を保持の場所に入れて H を参照する版を積む (`push_version_for_test`)。 `<H の名前>.tmp` の `Op::CreateNew` を失敗させて保存すると、`save_failed(&dir, SaveError::WriteFailed)` になる。 G は `bytes_of(G)` になっている。 そのあと別のセッションで開くと、`ProjectOpenedWithoutHistory` が出ない。 `analysis_frames(&hash_of(G))` が `frames_of(G)` になり、`!opened_without_history()` で、`can_undo()` である。
  - B7 (vox-core): `saved_f_and_g` 相当で保存した後、(a) G のファイル、(b) F のファイルの、それぞれの 1 バイトを書き換える (2 つの場合を別々に作る)。 同じ `rig` (編集履歴を持ったまま) で保存し直してから、別のセッションで開く。 F と G の両方を引ける。 ドキュメントと `history_parts()` が保存したものと等しい。 `undo()` が true で、Undo の後の版が F を参照する。 開くときの出来事に `ProjectOpenedWithoutHistory` がない。
  - B7 (vox-app): 既存の f030 の app のテストの作り方で、2 つの版が別の解析結果を参照するプロジェクトを保存する。 (a) 現在の版のファイル、(b) 古い版だけが参照するファイル、のそれぞれについて別々に、1 バイト化けさせ、保存し直し、開き直す。 ステータス表示に `LOST_HISTORY` (`編集履歴を読み込めなかったため、編集履歴なしで開きました。`) が出ない。 vox-app に f030 の 2 版の補助がなければ、vox-core の `rig_with_f_and_g` と同じ手順 (`insert_analysis_frames`、`reset_for_test`、`push_version_for_test`) を app のフィクスチャのセッションで行う。
  - B4 (vox-core): `autosaving_f_and_g` で 1 回自動保存する。 F を化けさせ、`ScriptAutosaveFs` の `read_file` の失敗を F に差し込み、変更を作って `tick_at(s(120))` すると、`autosave_status()` が `AutosaveStatus::Ok` で、`count()` が 2 になる。 F は化けたまま残る。
  - B5・B6 (vox-core `autosave_tests.rs` の `analysis_files`): 1 回自動保存した後に F を化けさせ、(a) `tmp_name_of(F)` の `Op::WriteFile` を失敗させる、(b) F は置き換えられるが H (新たに参照させた版) の `.tmp` の `Op::WriteFile` を失敗させる。 変更を作って `tick_at(s(120))` すると、どちらも `autosave_status()` が `AutosaveStatus::WriteFailed { dir: rig.root.clone() }` になり、`count()` は 1 のままである。 (a) では F は化けたまま、(b) では F は `bytes_of(F)` になっている。
  - B8 (vox-core `recovery_tests.rs`): 書く側のセッションは `auto_analyze: false` とする (`load_f_and_g` の `add_file` で自動の解析が始まり、`ApplyAnalysis` で版が増えるのを避けるため)。 そのセッションで、版 0 が F、版 1 が G を参照する編集履歴にする。 自動保存を 1 回書いた後、(a) G、(b) F のファイルの 1 バイトを書き換え (2 つの場合を別々に作る)、変更を作って次の自動保存を書く。 そのファイルが `bytes_of` のバイト列になっている。 そのあと、`auto_analyze: true` で、解析の推定器に #75 の `test_estimator::GatedEstimator` (開けない限り、始まった解析のジョブは終わらない) を渡した別のセッションで、そのフォルダから復旧する。 `analysis_running()` が false である (始まっていれば、ゲートで止まったまま true になる)。 F・G の両方を引け、`undo()` で前の版に戻り、その版の参照する解析結果を引ける。 (a) では解析のジョブが始まらないことが、(b) では復旧の後に F を引けることが、変異で失敗する確かめになる。 復旧の補助は既存の `recovery_tests.rs` (`a8_setup`、`recover`、1895 行の `auto_analyze: true` の例) に、`GatedEstimator` の渡し方は `analysis_job_tests.rs` に合わせる。
- [ ] **Step 2: 実行して確かめる**

Run: `cargo test -p vox-core f033`、`cargo test -p vox-core b4_`、`cargo test -p vox-core b8_`、`cargo test -p vox-app b7_`
Expected: PASS (Task 1・2 で振る舞いは入っている)。 RED を確かめるには、Task 1・2 の置き換えの分岐を一時的に `continue` に戻す変異を入れ、B6・B7・B8 が失敗することを確かめてから戻す。 結果を報告に書く。

- [ ] **Step 3: 文書を改める**

`docs/glossary.md` の 182 行 (解析結果のファイルのバイト列の作成・読み取り・ハッシュ) の近くに、`check_existing_analysis_file` (保存先に同じ名前のものがあるとき、名前と中身が一致するか・置き換えるか・読めないかを決める vox-io の関数) の行を足す。 `docs/tech-spec.md` の `## 永続化` の保存と自動保存の記述を改める。 既存の同じ名前のファイルは全バイトのハッシュを名前と比べ、一致すれば書かず、一致しなければ `.tmp` からのリネームで置き換え、読めなければ書かない。 保存の失敗の後始末では置き換えたファイルを消さない。 自動保存の「同じ名前は書き直さずに使う」も合わせる。

- [ ] **Step 4: 全体を確かめる (B9)**

Run: `cargo test --workspace`
Expected: 全件 PASS。 意図して変えた 1 件のほかに、既存のテストの期待値は変えていない (`git diff` で、既存のテストの literal の変更がないことを確かめる)。

- [ ] **Step 5: コミット**

`git commit -m "test: 壊れた解析結果のファイルが保存・自動保存で直り、開く・復旧で解析結果と編集履歴が戻ることを確かめる"`
