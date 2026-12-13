# f057: キャッシュの掃除、更新時刻の書き換え、上限の保存 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** アプリ全体のキャッシュのフォルダの使用量が上限 (既定 10 GB、`settings.json` の `cache_limit_gb`) を超えたら、最後に使った時刻が古い `.pcm` からバックグラウンドで消す。 24 時間を過ぎた `.pcm.tmp` も消す。 開いているプロジェクトの音源と実行中の読み込みの `.pcm` は消さず、読み込みは掃除と重なっても失敗しない。 f058 の画面のために Session の API (上限の取得・変更、使用量の測定と状態) を用意する。

**Architecture:** 掃除と測定の本体は vox-io の新しいモジュール `cache_cleanup.rs` の関数 (`clean_cache`・`measure_cache`) にする。 キャッシュの名前の規則 (`pcm_path`・`tmp_path`) を持つクレートに置くため。 保護は vox-io の `PcmPins` (`.pcm` のパスごとの参照の数) で行う。 読み込みの関数がハッシュを求めた直後に保護を取り、読み込んだ `PcmMap` が保護を持ち続けるので、登録簿の要素が生きている間は保護される。 掃除は消す直前に、保護の判定と削除を同じロックの中で行う。 vox-core は専用のスレッド `cache-cleanup` (`CacheCleaner`) に依頼を送り、結果を `poll` で受け取って `CacheUsage` を更新し、ログを書く。 上限は `Playback` が `AudioSettings` の隣に持ち、`SettingsWriter` は種類の付いた依頼で 4 つのキーを書く。

**Tech Stack:** Rust (edition 2024)、memmap2、serde_json、crossbeam-channel、tracing

**Spec:** [docs/superpowers/specs/2026-12-12-f057-cache-cleanup.md](../specs/2026-12-12-f057-cache-cleanup.md) (Issue #104)。 design doc: [2026-12-12-pcm-cache-limit-design.md](../specs/2026-12-12-pcm-cache-limit-design.md)

## Global Constraints

- 上限の定数は vox-core に公開する: `pub const CACHE_LIMIT_DEFAULT_GB: u32 = 10;`、`pub const CACHE_LIMIT_MIN_GB: u32 = 1;`、`pub const CACHE_LIMIT_MAX_GB: u32 = 1000;`、`pub const BYTES_PER_GB: u64 = 1024 * 1024 * 1024;`。 上限のバイト数は `gb as u64 * BYTES_PER_GB`
- 消してよいのは、`<キャッシュのフォルダ>\pcm\` の直下の、名前が `<ハッシュ>.pcm` (ハッシュは 64 桁の小文字の 16 進数。 `SourceHash::from_hex` が `Some` を返すもの) のファイルと、`<ハッシュ>.<10 進の数字の並び>-<10 進の数字の並び>.pcm.tmp` のファイルだけ。 ほかのファイルとフォルダには触れない。 フォルダを作らない
- 一時ファイルは `now − 更新時刻 > 24 時間` (86400 秒より大きい) のものだけ消す。 ちょうど 24 時間と、更新時刻が `now` より後のものは消さない
- `.pcm` は「使用量 > 上限のバイト数」の間だけ、更新時刻の古いものから消す。 ちょうど上限なら消さない。 更新時刻が同じものはファイル名の昇順で消す
- 再解析ポイント (Windows のファイル属性 `FILE_ATTRIBUTE_REPARSE_POINT` = `0x400` を持つもの) は、たどらず、数えず、消さない
- 読み込み・プロジェクトを開く・再リンクの読み込みは、キャッシュの `.pcm` が消された (別のプロセスの掃除を含む) ことで失敗しない
- 掃除と測定のファイルの列挙・削除を UI スレッドで行わない
- テストの期待値は literal で書き、本番コードの関数で計算しない (例: 上限のバイト数は `1_073_741_824` と書き、`BYTES_PER_GB` から求めない)。 境界を持つ振る舞いは境界の両側の値で確かめる。 時刻はテストが `now` と更新時刻を秒の単位で与え、`sleep` しない
- `## 以前の feature からの意図した変更` の表に挙げたテスト以外の既存テストの期待値 (literal) を変えない (C15)。 関数の引数が増えたことによる呼び出しの書き換えは期待値の変更ではないので構わない。 表にないテストが失敗したら、そのテストを書き換えずに作業を止めて報告する
- ほかの Issue と並行して変わる `session.rs`・`playback.rs` への変更は、呼び出しと値の受け渡しの差し込みにとどめ、本体は新しいモジュールに置く
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 掃除と測定の本体の置き場所、テストの口 | vox-io の新しいモジュール `crates/vox-io/src/cache_cleanup.rs`。 `pub fn clean_cache(cache_dir: &Path, limit_bytes: u64, now: SystemTime, fs: &dyn FileOps, pins: &PcmPins, stop: &AtomicBool) -> CleanupReport` と `pub fn measure_cache(cache_dir: &Path, fs: &dyn FileOps, stop: &AtomicBool) -> u64`。 上限はバイト数、時刻は `now` で与える。 `CleanupReport { removed: Vec<PathBuf>, failed: Vec<PathBuf>, bytes_after: u64 }`。 `stop` が真になったら列挙・削除を途中でやめる (セッションを閉じるときのため。 そのときの `bytes_after` は使わない)。 vox-io は tracing を持たないので、ログは vox-core が `CleanupReport` から書く |
| 更新時刻の書き換え | `FileOps` に `fn set_modified(&self, path: &Path, time: SystemTime) -> io::Result<()>` を足す (既定は `RealFileOps`)。 `RealFileOps` は Windows では `OpenOptions::new().access_mode(0x100)` (`FILE_WRITE_ATTRIBUTES`。 `std::os::windows::fs::OpenOptionsExt`) で開いて `File::set_modified` を呼ぶ。 Windows 以外では `OpenOptions::new().write(true)`。 書き込みの権限で開かないのは、メモリマップ中のファイル (l12 の共有) でも確実に書き換えるため |
| 再解析ポイントの見分け方 | `FileOps` に `fn inspect(&self, path: &Path) -> io::Result<EntryInfo>` を足す。 `RealFileOps` は `std::fs::symlink_metadata` を使い、Windows では `file_attributes() & 0x400 != 0` を `EntryKind::Reparse`、それ以外は `is_dir()` で `Dir`、ほかは `File` とする (Windows 以外では `file_type().is_symlink()` を `Reparse`)。 `pub struct EntryInfo { pub kind: EntryKind, pub len: u64, pub modified: SystemTime }`、`pub enum EntryKind { File, Dir, Reparse }`。 フォルダの子は既存の `list_dir` で得る。 キャッシュのフォルダ自身が `Dir` でない (ない、再解析ポイント、ファイル) なら使用量 0 で何もしない |
| `SettingsWriter` に渡す値と結果の振り分け | `pub struct StoredSettings { pub audio: AudioSettings, pub cache_limit_gb: u32 }` (既存の private な直列化用の型は `StoredSettingsJson` に名前を変える)、`pub enum SettingsWriteKind { Audio, CacheLimit }`。 `SettingsWriter::write(&self, kind: SettingsWriteKind, values: StoredSettings)`、`try_recv_result() -> Option<(SettingsWriteKind, Result<(), SettingsWriteError>)>` (依頼の種類を結果に付けて返す)。 `write_settings(dir, values: &StoredSettings, fs)` |
| `settings.json` の上限の読み方 | `SettingsLoad` は変えない。 `pub fn read_stored_settings(dir, fs) -> (SettingsLoad, u32)` を足し、同じバイト列から、オーディオ設定 (今の `parse_settings`) と上限 (`parse_cache_limit_gb(&[u8]) -> u32`) を独立に求める。 `read_settings` は `read_stored_settings(..).0` を返す。 上限は JSON のオブジェクトの `cache_limit_gb` が `Value::as_u64()` で `Some(n)` かつ 1〜1000 のときだけ `n`、ほかはすべて 10。 `1e3` (serde_json は浮動小数点の数として読む) と `1.0` と `1000.0` は「整数でない」とし 10 (判断を `docs/thoughts/2026-12-13-f057-plan-decisions.md` の 1. に記録) |
| `settings.json` の書き方 | キーの順は `output_device`、`sample_rate`、`buffer_size`、`cache_limit_gb`。 形は今と同じ `to_vec_pretty` と末尾の改行 |
| 上限の持ち場所 | `Playback` が `settings: AudioSettings` の隣に `cache_limit_gb: u32` を持つ (起動時に `read_stored_settings` の値)。 オーディオ設定の変更 (`change_settings`) と上限の変更のどちらの書き込みも `StoredSettings { audio: self.settings.clone(), cache_limit_gb: self.cache_limit_gb }` を送る。 上限の変更は `Playback::set_cache_limit_gb(gb)` (書き込みを依頼するだけ。 `unreadable`・`saved_device_missing` に触れない。 再オープンしない) |
| 知らせの種類の名前 | `Notice::CacheLimitNotSaved { dir: PathBuf }`。 `status_notices` の順は `SettingsNotSaved` の後。 `Playback` に `limit_not_saved: Option<PathBuf>`。 結果が `Ok` なら (種類によらず) `not_saved` と `limit_not_saved` を両方 `None`。 `Err` なら種類が `Audio` は `not_saved`、`CacheLimit` は `limit_not_saved` に `error.dir`。 vox-app の文: `キャッシュの上限を保存できませんでした。フォルダ「{}」に書き込めるかを確かめてください。今回の上限は、次回の起動時には使われません。` (`{}` は `dir.display()`) |
| 保護の判定の時点と、実行中のジョブの `.pcm` の伝え方 | 消す直前。 vox-io の `pub struct PcmPins` (`Mutex<HashMap<PathBuf, usize>>`。 キーは `.pcm` のパス = `pcm_path(cache_dir.join("pcm"), hash)`) と、参照の数を 1 つ持つ `pub struct PcmPin` (Drop で減らす)。 `PcmPins::pin(self: &Arc<Self>, cache_dir: &Path, hash: SourceHash) -> PcmPin`。 掃除は `PcmPins::remove_unless_pinned(&self, path, fs) -> Removal { Removed, Pinned, Failed }` で、ロックを持ったまま判定して `fs.remove_file` を呼ぶ。 読み込みの関数は、ハッシュを求めた直後 (`.pcm` の有無を見る前) に保護を取り、返す `PcmMap` に保護を持たせる (`PcmMap` に `pin: Option<PcmPin>` を足す。 `PcmMap::open` は `None`)。 登録簿の `Ready` の要素は `Arc<PcmMap>` を持つので、登録簿 (Undo の履歴やレンダリングの共有を含む) が要素を持つ間は保護される。 `Missing` の要素は `register_missing(source, kind, pin: PcmPin)` で保護を受け取って持つ。 プロジェクトを開くジョブは、開始時に project.json のすべての音源のハッシュの保護を取り、`run` が戻るまで持つ。 セッションは 1 つの `Arc<PcmPins>` を持ち、`LoadEnv` (新しいフィールド `pins: Arc<PcmPins>`) と掃除のスレッドに渡す |
| 消された `.pcm` の代わりを読み込む方法 | (1) 使い回し: 保護を取った後に `.pcm` を見つけて正しいと確かめた後、`map` が `NotFound` で失敗したら、デコードに進む (それ以外の `map` の失敗は今のとおり `CacheWriteFailed`)。 (2) デコード: 一時ファイルに書いた後、**リネームの前に一時ファイルをメモリマップし**、それからリネームする。 マップは、元のファイルがリネームされても消されても中身を持ち続ける (Rust の標準ライブラリの削除は Windows でもマップ中のファイルを消せる。 Task 2 の前提の確認で観測)。 そのため、リネームの後に別のプロセスに消されても、この読み込みは失敗しない (消された `.pcm` は次に読み込むときにデコードし直される)。 (3) リネームの失敗: 今のとおり、正しい `.pcm` があればそれをメモリマップし、成功したら一時ファイルのマップを捨てて一時ファイルを消す。 そのマップが `NotFound` で失敗したら、壊れたものを消す今の流れと同じく 1 回だけリネームし直す。 それも失敗したら、一時ファイルのマップをそのまま使い、一時ファイルを残して読み込みを完了する (24 時間後の掃除が消す)。 Task 2 の最初のテストで、Windows の実際のファイルシステムでのこの前提 (マップ中のファイルのリネームができ、マップが中身を保つ。 マップ中のファイルを消しても、マップが中身を保つ) を確かめる |
| 掃除のスレッドの名前、作る時点、依頼をまとめるか | 名前は `cache-cleanup`。 `Session::new` で作り、作った直後に起動時の掃除を依頼する。 依頼はまとめず、来た順に 1 つずつ行う (保護は消す直前に生きた状態で判定するので、古い依頼でも保護の対象は最新。 上限は依頼に入れた値) |
| ジョブが `.pcm` を作ったことの伝え方 | `LoadRequest` に `pub pcm_created: Arc<AtomicBool>` を足し、読み込みの関数は一時ファイルを `.pcm` にリネームできたとき (リネームのやり直しで成功したときを含む。 既存のものを使ったときと、一時ファイルのマップをそのまま使ったときを除く) に真にする。 vox-core の `JobContext` が 1 つのジョブにつき 1 つの `Arc<AtomicBool>` を持ち (`JobContext::cache_grew()`)、`HostEntry` も同じものを持つ。 `handle_done` はどの分岐 (完了・失敗・panic・キャンセル・キャンセルの旗で捨てたもの) でも、`apply`・`discarded` の後に、旗が真なら `Session::request_cache_cleanup()` を呼ぶ |
| 更新時刻が同じファイルの順番 | ファイル名の昇順 |
| テストのための `SessionConfig` の口 | `pub cache_cleanup_fs: Arc<dyn FileOps>` を足す (既定 `RealFileOps`)。 掃除と測定はこの操作を使い、読み込み (`config.fs`) の偽の操作に掃除の呼び出しが届かないようにする。 起動時の掃除は止めない (すべてのテストの `SessionConfig` は `cache_dir` を一時フォルダにしていることを計画の時点で確かめた)。 vox-core の中のテスト用に `#[cfg(test)] Session::set_cache_limit_bytes_for_test(bytes: u64)` (バイト数の上限にして掃除を依頼する)、`#[cfg(test)] Session::cleanup_requests_for_test() -> usize` (依頼の数) を足す |
| 使用量の状態 | vox-core の `pub enum CacheUsage { Measuring, Measured { bytes: u64 }, Unavailable }`。 `CacheCleaner` が、結果を受け取っていない依頼の数 `pending` と最後の結果 `last` を持つ。 `pending > 0` なら `Measuring`、0 なら `last` (`Measured` か `Unavailable`)。 本体の panic は `catch_unwind` で捕まえ、`logging::log_panic("cache_cleanup", ..)` を書いて `Unavailable` の結果を送る。 スレッドを作れなかったら、依頼のたびにすぐ `Unavailable` の結果を (自分の送り口から) 積む |
| ログ | 消したファイルごとに `tracing::info!(path, "cache file removed")`、消せなかったファイルごとに `tracing::warn!(path, "cache file not removed")`、更新時刻の書き換えの失敗は vox-io の `LoadOutcome::Loaded` の新しいフィールド `touch_failed: bool` を見て、ジョブ (vox-core) が `tracing::warn!(path, "cache file time not updated")`。 何も消さなかった掃除はログを書かない (ログの行を数える既存のテストを変えないため) |
| 意図した変更の表のテストの名前 | `## 以前の feature からの意図した変更` を参照 |
| 各検証項目を確かめる手段・置き場所 | C14 以外は `cargo test`。 vox-io: `crates/vox-io/src/cache_cleanup_tests.rs` (新規)、`fs_ops.rs` の `mod tests`、`load_tests.rs`。 vox-core: `crates/vox-core/src/cache_cleaner_tests.rs` (新規)、`settings_store_tests.rs`、`playback_tests.rs`。 vox-app: `messages.rs` の `mod tests`。 C14 は Task 7 の手順の `git diff` と `grep` |

### 名前 (glossary に加える)

| 用語 | コード上の名前 |
| --- | --- |
| キャッシュの上限 | `cache_limit_gb` (`Session::cache_limit_gb`) |
| キャッシュの使用量 | `CacheUsage` |
| キャッシュの掃除 | cache cleanup (`clean_cache`、スレッド `cache-cleanup`) |

## 以前の feature からの意図した変更

| テスト | 変える形 |
| --- | --- |
| `crates/vox-core/src/settings_store_tests.rs` の `s1_write_creates_the_documented_json_and_reads_back_the_same_values` | 期待する JSON に `"cache_limit_gb": 10` を足す (3 つのキーの値は変えない) |
| 同 `write_default_settings_uses_null_and_the_two_keywords` | 同上 |
| 同 `write_keeps_the_documented_key_order` | `buffer_size` の後に `cache_limit_gb` が来ることを足す |
| 同 `write_replaces_an_existing_file` | 期待する JSON に `"cache_limit_gb": 10` を足す |
| `crates/vox-core/src/playback_tests.rs` の `s2_a_missing_saved_device_is_reported_and_kept_in_the_settings_when_another_value_changes` | 期待する JSON (オブジェクト全体の比較) に `"cache_limit_gb": 10` を足す |
| `crates/vox-io/src/load_tests.rs` の `l18_b_a_rename_failure_without_an_existing_pcm_is_cache_write_failed` (Task 6 で追加) | リネームが `PermissionDenied` で失敗し、行き先の `.pcm` がない場合を、削除中のファイルに当たったものとして扱う。 期待値を `CacheWriteFailed` から、一時ファイルのマップを使った `Loaded` (`pcm_created == false`、`.pcm` なし、一時ファイルが 1 つ残る) に変え、名前を `l18_b_a_denied_rename_without_an_existing_pcm_uses_the_mapped_tmp` に変える (判断は `docs/thoughts/2026-12-13-f057-plan-decisions.md` の「5 の見直し」) |
| `crates/vox-app/src/app_tests/audio.rs` の `u4_a_missing_saved_device_is_listed_first_and_disappears_when_another_is_chosen`、`u8_an_unsupported_buffer_size_is_listed_first_and_disappears_when_another_is_chosen`、`u9_an_unsupported_sample_rate_is_kept_until_the_user_chooses_that_item` (2 か所)、`s5_a_settings_file_that_cannot_be_written_is_reported_and_clears_after_a_write`、`s6_choosing_a_setting_clears_the_startup_read_notices` | 比べる文字列の末尾に `, "cache_limit_gb": 10` を足す (3 つのキーの値は変えない) |

- 書き込みの関数の引数の変化による呼び出しの書き換え (`write_settings`、`SettingsWriter::write`、`LoadRequest`・`LoadEnv` のリテラル、`register_missing`) は期待値の変更ではない
- feature doc の「起動時に掃除を始める」の行: 起動時の掃除は上限 (10 GB) を超えない一時フォルダで何も消さず何も作らないので、キャッシュのフォルダのファイルの一覧や数を確かめる既存のテスト (`session_tests.rs` の l12・l15・l17・l18・l34・l36、`null_tests.rs` の `assert_second_load_uses_the_cache`、vox-app の `app_tests.rs` の `tmp_files()` を使うもの) は変えない見込み。 失敗したら書き換えずに報告する

## Review Focus

1. 保護の窓: 読み込みが `.pcm` の有無を見る前に保護を取り、掃除が判定と削除を同じロックの中で行う。 保護が `PcmMap` と `Missing` の要素で生き続ける (C6・C11)
2. 消された `.pcm` の扱い: 使い回しの `NotFound` からデコードに戻る。 リネームの前にマップする。 どの分岐でも読み込みが失敗しない (C11)
3. 境界: 24 時間ちょうど、使用量 = 上限、更新時刻が同じ、名前の規則 (C5・C7・C8)
4. `settings.json`: 上限の読み方がオーディオ設定の結果と知らせを変えない。 上限の変更の書き込みが 2 つの知らせを消さず、保存された選択の値を書く (C1・C2・C16)
5. `.pcm` を作ったジョブの判定が、`handle_done` のすべての分岐で働く (C9)
6. UI スレッドでファイルを列挙・削除しない。 掃除の panic でアプリが止まらない (C10)

---

### Task 1: vox-io — ファイル操作の追加と保護 (`PcmPins`)

**Files:**
- Modify: `crates/vox-io/src/fs_ops.rs` (`set_modified`、`inspect`、`EntryInfo`、`EntryKind`)
- Create: `crates/vox-io/src/pins.rs` (`PcmPins`、`PcmPin`、`Removal`)
- Modify: `crates/vox-io/src/cache.rs` (`PcmMap` に `pin: Option<PcmPin>` と、保護を付ける `pub(crate) fn with_pin(self, pin: PcmPin) -> PcmMap`)
- Modify: `crates/vox-io/src/lib.rs` (公開)

**作るもの:** `## 実装計画で決めること への回答` の「更新時刻の書き換え」「再解析ポイントの見分け方」「保護の判定の時点…」のとおり。 `PcmPins::new() -> PcmPins`、`pin`、`remove_unless_pinned`、テスト用に `pub fn is_pinned(&self, path: &Path) -> bool`。 参照の数が 0 になったらキーを消す。

**テスト:**
- [ ] `set_modified_sets_the_time_of_a_real_file`: 一時フォルダのファイルの更新時刻を `UNIX_EPOCH + 1_700_000_000 s` にし、`metadata` で読むと同じ値
- [ ] `set_modified_works_on_a_memory_mapped_file`: `PcmMap` でマップ中の正しい `.pcm` の更新時刻を書き換えられる
- [ ] `inspect_tells_files_folders_and_lengths`: 3 バイトのファイル → `File`・`len 3`、フォルダ → `Dir`
- [ ] `inspect_reports_a_reparse_point_as_reparse`: フォルダのジャンクション (`mklink /J` 相当。 `std::process::Command::new("cmd").args(["/C", "mklink", "/J", ..])`) を作れたら `Reparse`。 作れない環境ではテストの中で return し、その旨を出力する (CI の windows-latest では作れる)
- [ ] `a_pinned_path_is_not_removed_and_an_unpinned_one_is`: 保護したパスは `Pinned` で残り、保護を drop した後は `Removed` で消える。 2 つの保護を取って 1 つ drop しても `Pinned`
- [ ] `a_failing_remove_is_reported_as_failed`: `remove_file` が失敗する偽の `FileOps` で `Failed`
- [ ] `pins_are_per_cache_folder`: 同じハッシュでもキャッシュのフォルダが違えば保護しない
- [ ] `a_pcm_map_keeps_its_pin_alive`: `with_pin` した `PcmMap` を持つ間は `is_pinned` が真、drop すると偽

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo clippy -p vox-io --all-targets -- -D warnings` → コミット `feat: キャッシュのファイル操作と保護を加える (#104)`

---

### Task 2: vox-io — 読み込みの更新時刻の書き換えと、消された `.pcm` の扱い

**Files:**
- Modify: `crates/vox-io/src/load.rs`
- Modify: `crates/vox-io/src/load_tests.rs`
- Modify: vox-io 内のほかの `LoadRequest`・`LoadEnv` のリテラル (`ogg_scan_cancel_tests.rs`、`tests/ffmpeg_inputs.rs`)、vox-core の `session.rs` の `load_env`・`load_job.rs`・`project_session.rs`・`relink.rs`・`job_tests.rs`・`benches/baseline.rs` (この Task では `pins: Arc::new(PcmPins::new())` と `pcm_created: Arc::new(AtomicBool::new(false))` を渡してコンパイルを通すだけ。 本当の受け渡しは Task 6)

**作るもの:**
- `LoadEnv` に `pub pins: Arc<PcmPins>`、`LoadRequest` に `pub pcm_created: Arc<AtomicBool>`、`LoadOutcome::Loaded` に `touch_failed: bool`
- ハッシュを求めて期待のハッシュと比べた直後に `env.pins.pin(&req.cache_dir, hash)` を取り、`Loaded` の `PcmMap` に `with_pin` で持たせる
- 更新時刻の書き換え (`fs.set_modified(pcm_file, SystemTime::now())`): 使い回しのマップの後、リネームの後、リネームに失敗して既存のものを使うとき。 失敗は `touch_failed = true` にして続ける
- `## 実装計画で決めること への回答` の「消された `.pcm` の代わりを読み込む方法」の (1)〜(3)
- `pcm_created` は「ジョブが `.pcm` を作ったことの伝え方」のとおり

**テスト (`load_tests.rs`):**
- [ ] `windows_keeps_a_mapping_across_a_rename_and_a_delete` (最初に書く。 前提の確認): 実際のファイルシステムで、正しい `.pcm` の形のファイルをマップし、リネームでき、リネームの後もマップの中身 (サンプル) が同じ。 マップ中のファイルを `remove_file` で消しても、マップの中身 (サンプル) が同じ。 前提が違ったら実装を進めずに BLOCKED で報告する
- [ ] `c4_a_created_pcm_gets_a_new_modified_time`: デコードしてリネームした `.pcm` の更新時刻が、読み込みの前に記録した `SystemTime::now()` 以上
- [ ] `c4_a_reused_pcm_gets_a_new_modified_time`: 既存の正しい `.pcm` の更新時刻を `now − 2 日` にしてから読み込むと、更新時刻が読み込みの前の時刻以上 (境界の反対側として、読み込みの前は 2 日前)
- [ ] `c4_a_rename_failure_that_uses_the_existing_pcm_updates_its_time`: リネームが失敗する偽の操作 (`rename_hook` で先に正しい `.pcm` を置く) で、既存の `.pcm` の更新時刻が新しくなる
- [ ] `c4_a_failing_time_update_does_not_fail_the_load`: `set_modified` が失敗する偽の操作で、作ったときと使い回したときのどちらも `Loaded` で `touch_failed == true`。 成功するときは `false`
- [ ] `pcm_created_is_set_only_by_a_successful_rename`: デコードしてリネーム → 真。 使い回し → 偽。 リネームに失敗して既存のものを使う → 偽。 リネームの前にキャンセル → 偽。 リネームの後にキャンセル (`Decode` の 1.0 で `Cancel`) → 真で結果は `Cancelled`
- [ ] `c11_a_pcm_deleted_between_the_check_and_the_map_is_decoded_again`: `map` の前に `.pcm` を消す偽の操作 (`map` のフックで 1 回目だけ消してから実際のマップに任せる) で、読み込みが `Loaded` で `decoded == true`、`pcm_created` が真
- [ ] `c11_a_mapping_is_taken_before_the_rename`: `rename` のフックで、リネームの直前に一時ファイルがマップされている (`map` の呼び出しの記録で、一時ファイルのパスの `map` が `rename` より前) ことを確かめる
- [ ] `c11_an_existing_pcm_that_vanishes_after_a_rename_failure_is_replaced`: リネームが 1 回目だけ失敗し、そのときある正しい `.pcm` が `map` の前に消える偽の操作で、リネームのやり直しが成功して `Loaded`、`pcm_created` が真
- [ ] `c11_when_every_rename_fails_the_mapped_tmp_is_used`: リネームが常に失敗し、既存の `.pcm` もない (消された) 偽の操作で、`Loaded` (サンプルが正しい)、一時ファイルが残る、`pcm_created` が偽
- [ ] `the_load_holds_a_pin_from_hashing_on`: `exists` のフックで `pins.is_pinned(<その .pcm のパス>)` が真、`Loaded` の `PcmMap` を drop すると偽
- [ ] 既存の「`map` の失敗は `CacheWriteFailed`」のテストが、`NotFound` 以外の失敗で今のとおり通ること (`NotFound` で失敗させているなら、表にない失敗として報告する)

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` で表にないテストが失敗しないことを確かめる → clippy → コミット `feat: 読み込みでキャッシュの更新時刻を書き換え、消された .pcm を作り直す (#104)`

---

### Task 3: vox-io — 掃除と測定の本体 (`cache_cleanup.rs`)

**Files:**
- Create: `crates/vox-io/src/cache_cleanup.rs`、`crates/vox-io/src/cache_cleanup_tests.rs`
- Modify: `crates/vox-io/src/lib.rs`

**作るもの:** feature doc の `### 掃除` の 1.〜4. と `## 実装計画で決めること への回答` の「掃除と測定の本体の置き場所…」「再解析ポイントの見分け方」。 列挙は `inspect` と `list_dir` で再帰的に行い、`inspect`・`list_dir` が失敗したものは数えず消さずに飛ばす。 `.pcm` の候補は `pcm\` の直下の `File` で名前が `<ハッシュ>.pcm` のもの。 `(modified, file_name)` の昇順に並べ、`使用量 > limit_bytes` の間だけ `pins.remove_unless_pinned` を呼ぶ。 `Removed` なら使用量からその大きさを引き、`removed` に足す。 `Pinned` は飛ばす。 `Failed` は `failed` に足して飛ばす。 一時ファイルの削除は保護を見ない (`fs.remove_file`。 失敗は `failed`)。

**テスト (偽の `FileOps` でファイルの大きさと更新時刻を与える。 実際のファイルシステムのテストは小さなファイルと `set_modified` で秒の単位の時刻にする):**
- [ ] `c5_usage_equal_to_the_limit_removes_nothing`: `.pcm` 3 つ (100・200・300 バイト、更新時刻 t+1・t+2・t+3)、上限 600 → 何も消さない
- [ ] `c5_one_byte_over_removes_the_oldest_until_within_the_limit`: 同じ 3 つ、上限 599 → t+1 の 100 バイトだけ消え、`bytes_after == 500`。 上限 399 → t+1 と t+2 が消え、t+3 が残る (`bytes_after == 300`)
- [ ] `c5_equal_times_are_removed_in_name_order`: 更新時刻が同じ 2 つは名前の昇順で消える
- [ ] `c6_a_pinned_pcm_is_kept_even_if_it_is_the_oldest`: 最も古いものを保護すると、次に古いものが消える
- [ ] `c6_a_pcm_that_cannot_be_removed_is_skipped`: 最も古いものの削除が失敗する偽の操作で、それを `failed` に入れ、次に古いものを消す
- [ ] `c6_staying_over_the_limit_ends_quietly`: 全部保護か削除の失敗で、`bytes_after` が上限を超えたまま、関数は戻る (panic しない)
- [ ] `c7_tmp_files_older_than_24_hours_are_removed`: `now` から 86401 秒前の一時ファイルは消え、86400 秒前、86399 秒前、`now + 1 秒` のものは残る。 上限を超えていなくても消える
- [ ] `c7_tmp_names_outside_the_rule_are_kept`: 86401 秒前の `abc.1-2.pcm.tmp` (ハッシュでない)、`<ハッシュ>.x-2.pcm.tmp`、`<ハッシュ>.1-2.pcm.tmp.bak`、`<大文字のハッシュ>.1-2.pcm.tmp` は残る
- [ ] `c8_usage_counts_every_file_under_the_folder`: `pcm\` の外のファイル、下のフォルダの中のファイル、残した一時ファイル、名前の規則に合わないファイル (`foo.pcm`、`pcm\sub\<ハッシュ>.pcm`) を数え、上限を超えても消えない (`.pcm` の候補がなければ何も消さない)
- [ ] `c8_reparse_points_are_not_followed_or_counted`: 偽の `inspect` が `Reparse` を返すフォルダとファイルは、数えず、子を列挙せず、消さない
- [ ] `c8_a_missing_folder_is_zero_and_nothing_is_created`: 実際のファイルシステムで、ないフォルダに対して使用量 0、フォルダが作られない
- [ ] `c8_unreadable_entries_are_skipped`: `inspect` が失敗するファイルと `list_dir` が失敗するフォルダは数えず消さず、ほかは数える
- [ ] `measure_counts_like_cleanup_and_removes_nothing`: 上限を大きく超え、古い一時ファイルがある状態でも、`measure_cache` は何も消さず、合計を返す
- [ ] `a_set_stop_flag_ends_the_work_early`: `stop` が真なら何も消さない
- [ ] `real_files_are_removed_oldest_first`: 実際のファイルシステムで、3 つの `.pcm` (`set_modified` で 1 秒ずつ違う時刻) から最も古いものが消える

- [ ] テストを書いて RED を確認 → 実装 → GREEN → clippy → コミット `feat: キャッシュの掃除と使用量の測定を加える (#104)`

---

### Task 4: vox-core と vox-app — 上限の値、`settings.json`、知らせ

**Files:**
- Create: `crates/vox-core/src/cache_limit.rs` (4 つの定数と `clamp_cache_limit_gb(gb: u32) -> u32`)
- Modify: `crates/vox-core/src/settings_store.rs`、`settings_store_tests.rs`
- Modify: `crates/vox-core/src/playback.rs` (`cache_limit_gb`、`set_cache_limit_gb`、結果の振り分け、`Notice::CacheLimitNotSaved`)、`playback_tests.rs`
- Modify: `crates/vox-core/src/session.rs` (`cache_limit_gb()` の公開だけ。 `set_cache_limit_gb` は Task 5 で掃除の依頼と一緒に作る)
- Modify: `crates/vox-core/src/lib.rs`
- Modify: `crates/vox-app/src/messages.rs` (文とテスト)、`crates/vox-app/src/app_tests/audio.rs` (意図した変更の表)

**作るもの:** `## 実装計画で決めること への回答` の「`SettingsWriter` に渡す値と結果の振り分け」「`settings.json` の上限の読み方」「`settings.json` の書き方」「上限の持ち場所」「知らせの種類の名前」。 `Playback::set_cache_limit_gb(gb)` は値を変え、`SettingsWriteKind::CacheLimit` の書き込みを依頼する (同じ値かどうかの判定と端へのそろえは Task 5 の `Session::set_cache_limit_gb`)。

**テスト:**
- [ ] `c1_the_limit_is_read_at_the_ends_of_the_range`: `cache_limit_gb` が 1 → 1、1000 → 1000
- [ ] `c1_values_outside_the_range_or_not_integers_give_10`: 0、1001、-1、10.5、1.0、1e3、`"10"`、`null`、キーなし → 10。 それぞれでオーディオ設定の読み込みの結果 (`Loaded` の値) が、`cache_limit_gb` のない同じファイルと同じ
- [ ] `c1_an_unreadable_or_missing_file_gives_10_and_keeps_the_audio_result`: ファイルなし → `(Missing, 10)`、読み出せない → `(Invalid, 10)`、JSON でない → `(Invalid, 10)`、オーディオ設定が不正で `cache_limit_gb: 5` → `(Invalid, 5)` (上限は独立に読む)
- [ ] `c2_an_old_file_without_the_limit_still_loads_the_audio_settings`
- [ ] `c2_written_files_have_four_keys_and_read_back_the_same`: `StoredSettings { audio: s1, cache_limit_gb: 37 }` を書いて読むと同じ値、キーの順が 4 つ
- [ ] `the_writer_tags_each_result_with_its_kind`: 失敗する `Audio`、成功する `CacheLimit` を順に依頼すると、結果が `(Audio, Err)`、`(CacheLimit, Ok)` の順
- [ ] `c12_a_failed_limit_write_shows_its_notice_and_the_next_success_clears_both` (`playback_tests.rs`): 書けないフォルダで上限を変えると `Notice::CacheLimitNotSaved { dir }` が出て `cache_limit_gb()` は新しい値。 オーディオ設定の書き込みも失敗させて両方の知らせが出た後、書けるようにしてから上限を変える (または オーディオ設定を変える) と両方消える (2 通り)
- [ ] `c12_a_failed_audio_write_shows_only_the_audio_notice`
- [ ] `c16_a_limit_change_after_an_unreadable_file_writes_the_defaults_and_keeps_the_notice`: 壊れた `settings.json` で起動 → 上限を変える → ファイルのオーディオ設定が既定 (`null`、`"match_cover_vocal"`、`"device_default"`)、`Notice::SettingsUnreadable` が残る
- [ ] `c16_a_limit_change_with_a_missing_device_keeps_its_name_and_the_notice`: 見つからないデバイス名の `settings.json` で起動 → 上限を変える → ファイルの `output_device` がその名前、`Notice::SavedDeviceMissing` が残る
- [ ] `c16_an_audio_change_still_clears_both_notices`: 上の 2 つの状態からオーディオ設定を変えると、今のとおり 2 つの知らせが消える
- [ ] `c16_a_limit_change_without_notices_writes_the_current_settings_and_adds_none`
- [ ] `cache_limit_not_saved_message` (`messages.rs`): `C:\\s\\settings\\` で feature doc の文と完全に一致する

**意図した変更:** `## 以前の feature からの意図した変更` の表の vox-core の 5 つと vox-app の 6 つ (u9 は 2 か所)。

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` で表にないテストが失敗しないことを確かめる → clippy → コミット `feat: キャッシュの上限を settings.json に保存する (#104)`

---

### Task 5: vox-core — 掃除のスレッド (`CacheCleaner`) と Session の API

**Files:**
- Create: `crates/vox-core/src/cache_cleaner.rs`、`crates/vox-core/src/cache_cleaner_tests.rs`
- Modify: `crates/vox-core/src/session.rs` (フィールドと呼び出しの差し込みだけ: `Session::new` で作って起動時の掃除を依頼、`poll` で結果を受け取る、API)
- Modify: `crates/vox-core/src/lib.rs`、`crates/vox-core/src/test_support.rs` (`config` に `cache_cleanup_fs`)

**作るもの:**
- `CacheCleaner::new(cache_dir: PathBuf, fs: Arc<dyn FileOps>, pins: Arc<PcmPins>) -> CacheCleaner` (スレッド `cache-cleanup`。 `logging::inherit` と `catch_unwind`。 作れなければ以後の依頼にすぐ `Unavailable`)、`clean(limit_bytes: u64)`、`measure()`、`poll(&mut self)` (結果を受け取り、`pending` を減らし、`last` を更新し、`removed`・`failed` をログに書く)、`usage() -> CacheUsage`、Drop (stop の旗を立て、チャンネルを閉じ、join する)
- `Session` に `pins: Arc<PcmPins>` (Task 6 で `LoadEnv` に渡す) と `cache_cleaner: CacheCleaner` を足す
- `Session::cache_limit_gb()`、`Session::set_cache_limit_gb(gb)` (`clamp_cache_limit_gb` で端にそろえ、今と同じなら何もしない。 違えば `Playback::set_cache_limit_gb` と `request_cache_cleanup`)、`Session::measure_cache_usage()`、`Session::cache_usage()`、`pub(crate) fn request_cache_cleanup(&mut self)` (今の上限のバイト数で `clean`)
- `#[cfg(test)]` の `set_cache_limit_bytes_for_test`、`cleanup_requests_for_test`

**テスト (`cache_cleaner_tests.rs`。 `cache_cleanup_fs` に、呼ばれたスレッドの名前を記録し、削除をゲートで止められ、指定した回だけ panic できる偽の `FileOps` を使う):**
- [ ] `c3_values_just_outside_the_range_are_clamped`: 0 → 1、1001 → 1000、1 → 1、1000 → 1000 (`cache_limit_gb()` と書いた `settings.json` の `cache_limit_gb`)
- [ ] `c3_the_same_value_requests_nothing_and_a_new_value_one_write_and_one_cleanup`: 今と同じ 10 で、掃除の依頼の数と `settings.json` の書き込みの数 (偽の `SettingsFs` の `rename` の数) が増えない。 11 で 1 ずつ増える
- [ ] `c9_a_session_cleans_up_at_startup`: `Session::new` の直後に `cleanup_requests_for_test() == 1`、`cache_usage() == Measuring`
- [ ] `c10_cleanup_runs_off_the_ui_thread`: 記録したすべての `list_dir`・`inspect`・`remove_file` のスレッド名が `cache-cleanup`
- [ ] `c10_poll_and_edits_return_while_a_cleanup_is_blocked`: 削除をゲートで止めている間 (上限をバイト数で小さくして削除まで進める)、`poll` と編集のコマンド (例: トラックの音量の変更と Undo) が戻り、`jobs()` が空
- [ ] `c10_a_panicking_cleanup_keeps_the_app_running`: 1 回目の掃除の本体が panic → `Unavailable`、その後の掃除が成功して `Measured`
- [ ] `c13_usage_goes_from_measuring_to_measured`: 起動直後 `Measuring` → 結果の後 `Measured { bytes }` (`bytes` は置いたファイルの大きさの合計の literal)。 `measure_cache_usage` の後 `Measuring` → `Measured`。 測定は何も消さない
- [ ] `c13_the_value_after_a_cleanup_is_the_usage_after_removal`: バイト数の上限で消した後の `Measured` の値が残ったファイルの合計
- [ ] `c13_a_panicking_measure_gives_unavailable_and_the_next_one_recovers`: `Unavailable` → 測定を依頼すると `Measuring` → `Measured`
- [ ] `c13_a_cleanup_requested_during_a_measure_keeps_measuring`: 測定をゲートで止めて掃除を依頼 → 測定の結果を受け取った後も `Measuring`、掃除の結果で `Measured`
- [ ] `c6_no_notice_or_event_when_the_limit_stays_exceeded`: 消せない (保護や削除の失敗で) まま上限を超えて終わっても、`status_notices()` が変わらず、`poll` が返すイベントに何も増えない

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` で表にないテストが失敗しないことを確かめる → clippy → コミット `feat: キャッシュの掃除をバックグラウンドのスレッドで行う (#104)`

---

### Task 6: vox-core — ジョブとの結び付け (保護の受け渡しと、`.pcm` を作ったジョブの後の掃除)

**Files:**
- Modify: `crates/vox-core/src/job.rs` (`JobContext::cache_grew()`、`HostEntry` の旗、`handle_done` の最後で掃除を依頼)
- Modify: `crates/vox-core/src/session.rs` (`load_env` に `Arc::clone(&self.pins)`)
- Modify: `crates/vox-core/src/load_job.rs`、`project_session.rs`、`relink.rs` (`pcm_created: ctx.cache_grew()`、`touch_failed` のログ、プロジェクトを開くジョブの開始時の保護、`register_missing` に保護)
- Modify: `crates/vox-core/src/registry.rs` (`Missing` の要素が `PcmPin` を持つ)
- Create or modify: `crates/vox-core/src/cache_cleaner_tests.rs` (ジョブとの結び付けのテスト)

**作るもの:** `## 実装計画で決めること への回答` の「保護の判定の時点…」と「ジョブが `.pcm` を作ったことの伝え方」のとおり。

**テスト (読み込みの段階での停止・キャンセル・panic は既存の `ObserverHook` で作る):**
- [ ] `c9_a_load_that_created_a_pcm_starts_a_cleanup`: 読み込みの完了で依頼の数が 1 → 2
- [ ] `c9_a_load_that_only_reused_starts_none`: 2 回目の読み込み (使い回し) で増えない
- [ ] `c9_a_rename_failure_that_used_the_existing_pcm_starts_none`
- [ ] `c9_cancel_fail_and_panic_after_the_rename_still_start_one`: `Decode` の 1.0 でキャンセル、ピークの段階で panic、それぞれで 1 増える
- [ ] `c9_cancel_and_panic_before_the_rename_start_none`: `Decode` の 0.0 でキャンセル、デコード中の panic でそれぞれ増えない
- [ ] `c9_a_job_cancelled_by_the_user_after_the_rename_still_starts_one`: キャンセルの旗で捨てられる (`handle_done` の最初の分岐) ジョブでも増える
- [ ] `c9_open_project_and_relink`: 2 つの音源のプロジェクトを開くジョブが 1 つ目の `.pcm` を作った後に 2 つ目でキャンセル・失敗・panic → 1 増える。 どの音源も使い回しただけ → 増えない。 再リンクで `.pcm` を作る → 1 増える、使い回し → 増えない
- [ ] `c4_open_project_and_relink_update_the_modified_time`: プロジェクトを開く・再リンクで使い回した `.pcm` の更新時刻が、`set_modified` で 2 日前にした値より新しくなる
- [ ] `c6_registered_sources_are_kept_even_when_oldest`: 読み込んだソースの `.pcm` (`set_modified` で最も古くする) と、登録簿にない古い `.pcm` を置き、バイト数の上限を 1 にして掃除すると、登録簿にないものだけ消える
- [ ] `c6_a_missing_source_of_an_open_project_is_kept`: 参照切れの音源を持つプロジェクトを開いた後、その `.pcm` (置いておく) が消えない
- [ ] `c6_the_pins_are_released_when_the_project_is_replaced`: 新しいプロジェクトにすると、前のソースの `.pcm` が掃除で消える (境界の反対側)
- [ ] `c11_a_running_load_keeps_its_pcm`: 使い回しの読み込みを `Decode` の段階で止めておき、その間にバイト数の上限 1 で掃除しても、その `.pcm` が残り、読み込みが完了する
- [ ] `c11_a_load_racing_a_cleanup_never_fails`: 同じハッシュの `.pcm` を、掃除 (保護のない状態で消すもの) と読み込みで 20 回重ねて (スレッドを並べて、`sleep` は使わずにバリアで揃える)、すべての読み込みが `TrackAdded` で終わる

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` で表にないテストが失敗しないことを確かめる → clippy → コミット `feat: 読み込みのジョブとキャッシュの掃除を結び付ける (#104)`

---

### Task 7: 文書 (tech-spec、ADR、用語集)

**Files:**
- Modify: `docs/tech-spec.md` (`### 音源（Source）` と `## 永続化`。 `## レンダリングとキャッシュ` は変えない)
- Create: `docs/adr/0035-pcm-cache-limit-and-cleanup.md` (番号は PR を作る時点で `docs/adr/` の次の番号を確かめ、違えば変える)
- Modify: `docs/glossary.md` (`## プロジェクト` の `ソースキャッシュ` の行の後に 3 行)

**書くこと:** feature doc の `### 文書` のとおり。 ADR は `- 対象クレート: なし`、`- 状態: 採用`、`## 背景` `## 選択肢` (表) `## 決定` `## 理由` `## 影響と扱い`。 ADR 0005 の「キャッシュは自動では削除しない。 容量の管理 (古いキャッシュの整理) は Phase 1 では扱わない。」を置き換えることを書き、design doc の `## 検討した代替案` の却下理由を写す。 ADR 0005 は変えない。

- [ ] `git diff main -- docs/adr/0005-pcm-cache-location.md` が空、`git diff main -- docs/tech-spec.md` の変更が `### 音源（Source）` と `## 永続化` の中だけ (`## レンダリングとキャッシュ` の行が変わっていない) ことを確かめる (C14)
- [ ] `grep -n "cache_limit_gb\|CacheUsage\|cache cleanup" docs/glossary.md` で 3 行
- [ ] コミット `docs: キャッシュの上限と掃除を tech-spec・ADR・用語集に書く (#104)`

---

### 最後の確認 (オーケストレーター)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`
- [ ] C1〜C16 の対応表 (検証項目 → テスト名) を PR の本文に書く
