# f223 プロジェクトの中に置く音源 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** アプリが作った音源を、プロジェクトのフォルダの `sources\` に保存し、開き直し、自動保存、復旧でも失わないようにする。

**Architecture:** ファイルの名前、確かめながらの写し、保存の手順への組み込みは vox-io に置く。 読む場所は今までどおり `SourceRegistry` の `Source::path` の 1 か所が持ち、ワーカーは「どこから写したか」を返すだけで、場所の付け替えは UI スレッドが `poll` で行う。 掃除は、保存と自動保存の成功を受け取った UI スレッドが残すものを決め、別のスレッドが消す直前に保護を確かめて消す。

**Tech Stack:** Rust、blake3、crossbeam-channel (依存は足さない)

**Spec:** [f223](../specs/2026-12-28-f223-project-sources.md)、[ボーカル分離の design doc](../specs/2026-12-28-vocal-separation-design.md) (`### 契約: 分離した音源の置き場所と寿命`、`### 契約: 分離した音源の印と保存形式の版 10`)、Issue #465

## Global Constraints

- 「中に置く音源」は `Source::generated` が `Some` の音源。 「読む場所」は登録簿の `Source::path`。 写す・置き換える・消すは、同じ名前のファイルの有無や大きさでなく、読む場所で決める。
- ファイルの名前は `<ファイル全体の blake3 の 64 桁の小文字の 16 進>.wav`。 写す途中は `<同じ名前>.wav.tmp`。 分離の一時ファイルは `separation-<10 進の番号>.wav`。 置くフォルダは `sources\`。
- 写すときは、一時ファイルに書き、書いた内容のハッシュが名前と合うことを確かめ、`sync_all` し、リネームで置く。 中身を全部メモリーに読まず、流しながら写す。
- `project.json` の中に置く音源の `path` は `sources\<ハッシュ>.wav` (相対) と書き、開くときは使わない。 保存形式の版は 10 のまま。
- 写せなかった音源の文 (このまま): `「<トラック名>」の音声をプロジェクトに入れられませんでした。 音声のファイルが見つからないか、読み込めないか、内容が変わっています。 ほかの内容は保存しました。`
- 保存と自動保存で読む場所を替えても、未保存の変更ありにしない (`relink_count` を増やさない)。
- 印のない音源の動きは変えない。 `sources\` に写さない。
- `sources\` のファイル操作は、保存でも自動保存でも `SessionConfig::fs` (`dyn FileOps`) で行う。 セッションの片付け (`SessionDir::remove`) だけは今の `AutosaveFs` を使う。
- UI スレッドでファイル操作をしない。 場所の比較は `std::path::absolute` と小文字化だけで行う (`project_session::same_folder` と同じ)。
- `lock_folder` は入れ子にしない。 プロジェクトの側は `lock_folder(<プロジェクト>)`、セッションの側は `lock_folder(<セッション>\sources)` を取る。
- f226 (分離のジョブ、画面) と、参照切れの文を分離に合わせることは作らない。
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。 時間では待たず、`StopHandle` と `poll` で待つ。
- コードの識別子は英語、コメントと文書は日本語。 コミットメッセージは `<種別>: <日本語の要約> (#465)`。
- 並走するセッションがビルドしている。 途中の確認は `cargo test -p <クレート> <名前>` に絞り、全体のテストはコミットの前に 1 回だけ流す。 cargo と git は 1 コマンドずつ実行する。

## Review Focus

- 復旧で、キャッシュのディスクがいっぱいなどで元のセッションの音源を用意できない。 強制の自動保存が成功しても、元のセッションを消さない (Task 3)。
- 保存の最中に編集して、保存した編集履歴にだけある音源が今の履歴から外れる。 保存した直後のプロジェクトを開いても、やり直しで戻れる版の音源がある (Task 5)。
- ドラッグの最中に読み込みが終わり、トラックの追加が保留されている間に掃除が走る。 その音源を消さない (Task 5)。
- どの版も使わなくなった中に置く音源と同じ内容のファイルを、ふつうに読み込む。 掃除で消えたか消える途中の場所を指し続けない (Task 4)。
- 復旧の直後の強制の自動保存と、同時に走る保存。 保存が写し終える前に、元のセッションの音源が消えない (Task 3)。

## `## 実装計画で決めること` への答え

| 項目 | 答え |
| --- | --- |
| 契約の関数と、スレッドの分担 | Task 4 の Interfaces。 UI スレッドが `Session::generated_intake()` で受け口を作り、f226 のジョブのワーカーが `place` を呼び (ハッシュ、写し、用意)、UI スレッドが `Session::accept_placed` で登録する。 どれも vox-core の中 (`pub(crate)`) に置く。 f226 のジョブも vox-core に置くため |
| 掃除から守る音源と一時ファイルの持ち方 | `SourceHolds` (`Arc<Mutex<..>>`)。 音源はハッシュで、分離の一時ファイルは場所で持つ。 印 (`SourceHold`) を捨てると外れる。 ハッシュで持つのは、守っている間に読む場所が替わっても効くようにするため |
| 復旧で元のセッションから移す方法と順番 | 写し。 強制の自動保存のワーカーが、`sources\` に写す → `analysis\` → 3 つのファイルの順に書く。 UI が読む場所を替えた後に、元のセッションを今のワーカー (`spawn_cleanup`) で消す |
| 復旧の直後の移動と、同時に走る保存 | 写しにして、保存が終わるまで元のセッションを消さない。 強制の自動保存が終わったときに保存の最中なら、`SessionDir` を持ったまま待ち、保存の結果を反映した後に消す |
| 保存に失敗したときの `sources\` | `AnalysisPlacement` と同じ形の `SourcePlacement` を `write_project_with_files` の中に置き、新しく置いたファイルと、この保存で作った `sources\` を消す |
| 一時ファイルの名前の形 | Global Constraints のとおり |
| 登録簿の場所を替える処理と `files_in_use.rs` | 場所を替える口は `SourceRegistry::set_place` と `adopt_generated` だけとし、`Session` の `move_sources` が、替えた直後に `publish_source_places` を呼ぶ |
| `sources\` を扱う位置 | 保存: 保存先の確認 → フォルダの作成 → `sources\` → `analysis\` → 今の手順 → 結果を返す → UI が読む場所を替える → 掃除。 自動保存: セッションのフォルダの用意 → `sources\` → `analysis\` → 3 つのファイル → 結果 → 読む場所 → 掃除 |
| 失敗の起こし方と具体値 | `ScriptFs` の `fail`・`stop`・`fail_write_after`・`panic`。 各 Task に書く |

---

### Task 1: vox-io の `sources\` のファイル操作

**Files:**
- Create: `crates/vox-io/src/source_files.rs`、`crates/vox-io/src/source_files_tests.rs`
- Modify: `crates/vox-io/src/project.rs`、`crates/vox-io/src/autosave_files.rs`、`crates/vox-io/src/lib.rs`
- Test: 上の 2 つと `project_tests.rs`、`autosave_files.rs` の `mod tests`

**Interfaces (Produces、すべて `pub`):**

```rust
// source_files.rs (lib.rs で `pub mod source_files;`)
pub const SOURCES_DIR: &str = "sources";
pub fn source_file_name(hash: &SourceHash) -> String;               // "<64 桁>.wav"
pub fn source_file_path(dir: &Path, hash: &SourceHash) -> PathBuf;  // dir\sources\<64 桁>.wav
/// `<64 桁の小文字の 16 進>.wav` か、その後ろに `.tmp` が付く名前のハッシュ。 ほかは None。
pub fn source_hash_in_file_name(name: &str) -> Option<SourceHash>;
pub fn separation_file_name(number: u64) -> String;                 // "separation-<番号>.wav"
pub fn is_separation_file_name(name: &str) -> bool;
/// 絶対パスにして、大文字・小文字を区別せずに同じ場所か。 ファイル操作はしない。
pub fn is_same_place(a: &Path, b: &Path) -> bool;

/// 写す音源。 `path` は読む場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile { pub hash: SourceHash, pub path: PathBuf }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied,
    /// `from` がないか、読めないか、内容のハッシュが違う。 何も置いていない。
    Unusable,
}
/// `Err` は書く側の失敗だけ。 どの場合も `.tmp` を残さない。 `folder` は、`from` を開けた後に (なければ) 作る。
pub fn copy_source_file(fs: &dyn FileOps, from: &Path, folder: &Path, hash: &SourceHash) -> io::Result<CopyOutcome>;

// project.rs
pub struct ProjectFiles<'a> {
    pub analysis: &'a [Arc<AnalysisFrames>],
    pub pitch_marks: &'a [(Arc<PitchMarks>, PitchMarksHash)],
    pub sources: &'a [SourceFile],
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedSources { pub copied: Vec<SourceHash>, pub unusable: Vec<SourceHash> }  // 渡した順
pub fn write_project_with_files(dir: &Path, data: &ProjectData, history: &HistoryData, files: &ProjectFiles<'_>,
    fs: &dyn FileOps, schema_version: u32) -> Result<SavedSources, SaveError>;
```

- `write_project_with_analysis` は `write_project_with_files` に空の `sources` を渡す形で残す。
- 読む場所が保存先のそのファイル (`is_same_place`) なら、`fs.exists` だけを見る。 あれば `copied` にも `unusable` にも入れない。 なければ `unusable`。 `open_read` しない。
- 何も置かなかったのに、この保存で作った `sources\` が空で残るときは消す。
- `SessionDir::remove` は、`sources\` も `analysis\` と同じく中のファイルを消してからフォルダを消す (`remove_analysis_dir` を名前を変えて共用する)。

- [ ] **Step 1: 失敗するテストを書く** (スタブを先に置く)
  - 名前: `SourceHash([0xab; 32])` → `"ab"×32 + ".wav"`。 `source_hash_in_file_name`: `.wav` と `.wav.tmp` は `Some`、63 桁・65 桁・大文字・`.bin`・`.wav.bak`・`x.wav` は `None`。 `is_separation_file_name`: `separation-0.wav`、`separation-12.wav` は真、`separation-.wav`、`separation-1.wav.tmp`、`separation-a.wav`、`Separation-1.wav` は偽
  - `copy_source_file`: 正しい元 → `Copied`、中身が同じ、`.tmp` なし。 同じ名前で大きさも同じ壊れたファイルを置き換える。 元がない・`OpenRead` の失敗・読み取りの途中の失敗・1 バイト違う内容 → `Unusable` で、前からあった同じ名前のファイルは変わらない。 元がないときは `folder` を作らない。 `CreateNew`・書き込みの途中 (`fail_write_after`)・`SyncAll`・`Rename` の失敗 → `Err` で `.tmp` なし
  - `write_project_with_files`: (T5) 読む場所が保存先のものは `OpenRead` が 0 回で `copied` は空。 ほかの場所からは、保存先に正しい同じ名前のファイルがあっても写し直す (`Rename` の記録が 1 回)。 `sources` が空なら `sources\` を作らない
  - (T6) 2 つ目の音源の書き込みで失敗、`analysis\` の書き込みで失敗、`project.json.tmp` のリネームで失敗、のそれぞれで、`WriteFailed`、前の `project.json` と `history.bin` が同じバイト列、新しく置いた音源がない、`.tmp` がない。 新しいフォルダへの初めての保存なら `sources\` もなく、同じ保存先への次の保存が成功する (`NotAProjectFolder` にならない)。 前からある `sources\` は消さない。 壊れた同じ名前のファイルを置き換えた後の失敗では、置き換えた正しいファイルが残る
  - 使えない音源だけ (`unusable`) の保存は成功し、空の `sources\` を残さない
  - `SessionDir::remove`: `sources\` に `<64 桁>.wav`、`separation-1.wav`、`note.txt` があっても `Removed` でフォルダがなくなる。 `sources\` の 1 つを消せなければ `KeptPartial` で、残りは消える
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-io source`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 検査** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
- [ ] **Step 5: コミット** `feat: プロジェクトのフォルダに音源を写して保存する (#465)`

### Task 2: 保存・開くと、読む場所の付け替え

**Files:**
- Create: `crates/vox-core/src/project_sources_tests.rs`
- Modify: `crates/vox-core/src/{registry,project_session,session,lib}.rs`、印のある音源の前提が変わる既存のテスト (`project_tests.rs` の f222 の節、`relink_tests.rs`、`recovery_tests.rs`)

**Interfaces:**
- Consumes: Task 1 の `source_file_path`、`is_same_place`、`SourceFile`、`write_project_with_files`、`SavedSources`
- Produces:

```rust
// registry.rs
/// `hash` の読む場所が今も `from` なら `to` に替えて true。 中身 (サンプル、印) は変えない。
pub(crate) fn set_place(&mut self, hash: &SourceHash, from: &Path, to: PathBuf) -> bool;
// project_session.rs
/// 版のどれかが参照する、参照切れでない中に置く音源 (`SourceFile { hash, path: 読む場所 }`)。 初めて参照した順。
pub(crate) fn generated_sources(versions: &[Arc<Document>], registry: &SourceRegistry) -> Vec<SourceFile>;
/// 保存した結果。 `copied` は (ハッシュ, 写した元の場所)。
SaveOutcome::Saved { copied: Vec<SourceFile>, unusable: Vec<SourceHash> }   // SaveOutcome は Copy をやめる
// SaveJob に足す: pub(crate) sources: Vec<SourceFile>
// OpenJob::new に足す引数: source_dirs: Vec<PathBuf>  中に置く音源を探すフォルダ (sources\ の親)。 先のものから探す
// session.rs
/// 写した音源の読む場所を `dir\sources\` に替え、使用中の一覧に写す。 写した元が今の読む場所でないものは替えない。
fn move_sources(&mut self, copied: &[SourceFile], dir: &Path);
SessionEvent::ProjectSourceNotSaved { source: SourceHash, document: Arc<Document> }
```

- `ProjectSourceNotSaved` は `ProjectSaved` の直後に、音源ごとに 1 つ出す。 `document` は、今の版 (`committed_document`) がその音源を使っていれば今の版、なければ編集履歴の中で最も新しい (位置が後ろの) 使っている版。 トラック名は vox-app が画面の並び順で選ぶ (Task 6)。
- `referenced_sources` は、中に置く音源の `path` を `sources\<ハッシュ>.wav` (相対) にする。 自動保存も同じ関数を通る。
- 開く: 中に置く音源は `project.json` の `path` を使わず、`source_dirs` の各フォルダの `source_file_path` を先から試す。 `NotFound`、ハッシュの違い、読めない、のどれでも次を試す。 どれも使えなければ参照切れで、`Source::path` は先頭の候補の場所、`MissingKind` は `NotFound` でない最初の候補のもの (なければ先頭の `NotFound`)。 `reading` の印は、読み取りの排他の中で、すべての候補の場所に付ける。 フォルダは `std::path::absolute` で絶対パスにしてから使う。 ふつうに開くときの `source_dirs` は開くフォルダだけ。 復旧は Task 3 で変えるので、この Task では開くフォルダだけを渡す

- [ ] **Step 1: 失敗するテストを書く** (`project_sources_tests.rs`)。 補助: ふつうに読み込んで保存した `project.json` に印を書き (`write_generated_mark`)、WAV を `sources\<ハッシュ>.wav` に写し、元の WAV を消す `generated_project`
  - (T2) 開くと参照切れでなく、`read` した音が literal の値 (`l1_wav` か 0.25 の音) と同じで、印が同じ。 保存した `project.json` の `path` は `"sources\\<blake3_hex で求めた 64 桁>.wav"`
  - (T3) フォルダを別の親と別の名前へ `rename` して開いても同じ
  - (T4) 名前を付けて保存すると、新しいフォルダだけを別の `Rig` で開ける。 元のフォルダのすべてのファイルの相対パスとバイト列が保存の前と同じ。 元のフォルダを消した後も、`read` で鳴り、続けて保存できて開き直せる
  - (T5) 2 回目の保存で、`sources\` の `CreateNew` と `Rename` が増えない。 読む場所が替わったことを `registry().get(..).path` で確かめ、`is_dirty()` は偽
  - 保存の最中に読む場所が替わったら替えない: `ScriptFs` で `project.json.tmp` のリネームを止め、`set_place` で別の場所へ替え、再開した後も別の場所のまま
  - (T6) 保存の書き込みを失敗させると、読む場所が替わらず、次の保存が成功する
  - (T7) `sources\` のファイルがない、`OpenRead` が失敗、同じ大きさで 1 バイト違う、のそれぞれで開け、その音源だけが参照切れ (`NotFound` / `Unreadable` / `HashMismatch`)。 正しいファイルを再リンクして保存すると、印が残り、保存先のファイルが正しいバイト列になり、開き直すと鳴る
  - (T8 の vox-core の分) 再リンクした D のファイルを、消す・`OpenRead` の失敗・1 バイト変える。 読む場所が保存先のファイルを消す。 どれも `ProjectSaved` の後に `ProjectSourceNotSaved` が 1 つ、`is_dirty()` は偽、ほかの編集 (音量) が保存される。 保存先に前からあった同じ名前のファイルは変わらず、それが正しければ開き直すと鳴り、なければ印を保った参照切れになる。 初めから参照切れの音源では出ない。 `document` は、今の版が使っていれば今の版、消した後なら最も新しい使っている版 (名前を変えた版で見分ける)
  - (T12) 保存先の中に置く音源の場所が `files_in_use().is_same_place` で真、替える前の場所は `loaded_paths` にあるときだけ真。 印のない音源を保存しても `sources\` ができない
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-core project_sources`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 前提の変わる既存のテストを直す。** 印のある音源を開くテストは、`sources\` に WAV を置く前提にする。 期待値は、場所のほかは変えない。 直したテストの名前を報告に書く
- [ ] **Step 5: 検査** (Task 1 の Step 4 と同じ)
- [ ] **Step 6: コミット** `feat: 中に置く音源を保存先から開き、読む場所を付け替える (#465)`

### Task 3: 自動保存と復旧

**Files:**
- Create: `crates/vox-core/src/project_sources_recovery_tests.rs`
- Modify: `crates/vox-core/src/{autosave,session,project_session,recovery}.rs`、`recovery_tests.rs` (補助の `leftover` が `sources\` もコピーする)

**Interfaces:**
- Consumes: `generated_sources`、`copy_source_file`、`Session::move_sources`、`OpenJob` の `source_dirs`
- Produces:

```rust
// autosave.rs: AutosaveSnapshot に足す
pub(crate) sources: Vec<SourceFile>,           // generated_sources の全部
pub(crate) source_fs: Arc<dyn FileOps>,
/// 強制の自動保存で、消す予定の元のセッションのフォルダ。
pub(crate) origin: Option<PathBuf>,
// AutosaveSession
pub(crate) fn take_copied_sources(&mut self) -> Vec<SourceFile>;       // 写し終えた (ハッシュ, 元の場所)
```

- 写すのは、読む場所が `source_file_path(<project_path>, hash)` でも `source_file_path(<自分のセッション>, hash)` でもないものだけ。 写せない音源 (`Unusable` と `Err` の両方) があっても続ける。 3 つのファイルの書き込みに失敗しても、写し終えたものは読む場所を替えてよい (置いたファイルは確かめてある)。
- 強制の自動保存の結果 (`take_forced_result`) は、書き込みが成功し、かつ `origin` の下から読んでいた音源をすべて写せたときだけ `Some(true)`。
- 復旧の開くジョブの `source_dirs` は、`[セッションのフォルダ, project_path (あれば)]`。 `OpenedBundle` に `unread_in_first_dir: bool` を足す。 先頭の候補が `NotFound` とハッシュの違い以外で失敗し、その音源がどの候補からも用意できなかったときに真。 真なら `Recovery` に覚え、強制の自動保存が成功しても元のセッションを残す (`finish_forced_autosave` と `shutdown_autosave` の両方)。
- 元のセッションを消すのは、保存の最中でないとき。 `finish_forced_autosave` で `is_saving()` なら `SessionDir` を `Session` の欄に持ち、`poll_saves` の後に `spawn_cleanup` する。 `recovery_in_progress` は、待っている間も真を返さない (次の提案は復旧で閉じている)。 終了では、保存は終わっているので `remove_now` で消す。

- [ ] **Step 1: 失敗するテストを書く** (`App`、`Writer`、`AutosaveRig` を使う)
  - 再リンクで D から読んでいる音源がある → 60 秒後の自動保存で自分のセッションの `sources\` に写り、読む場所が替わり、`is_dirty()` が変わらない。 次の自動保存 (120 秒、音量を変えた後) では `CreateNew` が増えない (T5)。 読む場所が保存済みのプロジェクトなら写さない
  - 自動保存の写しを止めている間に読む場所を替えると、替えた場所のまま
  - 写しの失敗 (`OpenRead`、`CreateNew`) でも `autosave_status()` は `Ok`、`count` が増え、出来事は出ない
  - (T9) 次のそれぞれで、元のセッションから復旧すると同じ音 (literal) で開き、続けて「復旧の直後のセッション」をもう一度残ったセッションとして復旧しても同じ音で開く: (a) セッションの `sources\` だけにある、(b) 保存済みで、プロジェクトの `sources\` だけにある、(c) プロジェクトの側が同じ大きさで壊れ、正しいものがセッションにある、(d) セッションの側が壊れ、正しいものがプロジェクトにある、(e) プロジェクトの側が壊れ、再リンクした場所から自動保存がセッションに写した
  - 復旧の後、(a) と (c) では新しいセッションの `sources\` にファイルがあり、読む場所がそこで、元のセッションのフォルダがない。 (c) ではプロジェクトのファイルは変わらない
  - 元のセッションから写せない (`CreateNew` を `<64 桁>.wav.tmp` で失敗させる) → 自動保存は成功し、元のセッションのフォルダと音源が残る。 強制の自動保存の最中に終了 (`shutdown_autosave`) しても残る
  - 復旧で、セッションの音源の用意が失敗する (`FailingDecoder`) → 参照切れで開き、元のセッションのフォルダが残る。 音源が壊れている (ハッシュの違い) だけなら消える
  - 復旧の直後に保存を始め、保存の `sources\` への写しを `ScriptFs` で止めたまま強制の自動保存を終える → 元のセッションのフォルダと音源が残っている。 保存を再開して終えると、保存は成功し、`ProjectSourceNotSaved` は出ず、元のセッションが消える
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-core project_sources_recovery`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 検査** (Task 1 の Step 4 と同じ)
- [ ] **Step 5: コミット** `feat: 中に置く音源を自動保存と復旧で失わないようにする (#465)`

### Task 4: 分離の結果の受け口 (f226 との契約) と、ふつうの読み込み

**Files:**
- Create: `crates/vox-core/src/generated_intake.rs`、`crates/vox-core/src/generated_intake_tests.rs`、`crates/vox-core/src/source_holds.rs`
- Modify: `crates/vox-core/src/{registry,session,load_job,lib}.rs`

**Interfaces:**
- Produces:

```rust
// source_holds.rs
#[derive(Clone, Default)] pub(crate) struct SourceHolds { .. }
#[must_use] pub(crate) struct SourceHold { .. }               // 捨てると外れる
impl SourceHolds {
    pub(crate) fn hold_source(&self, hash: SourceHash) -> SourceHold;
    pub(crate) fn hold_file(&self, path: &Path) -> SourceHold;
    pub(crate) fn holds_source(&self, hash: &SourceHash) -> bool;
    pub(crate) fn holds_file(&self, path: &Path) -> bool;
}
/// 登録簿の写し。 `publish_source_places` が入れ替え、ワーカーが読む。
#[derive(Clone, Default)] pub(crate) struct RegisteredPlaces { .. }
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegisteredPlace { pub(crate) path: PathBuf, pub(crate) generated: bool, pub(crate) missing: bool }
impl RegisteredPlaces { pub(crate) fn get(&self, hash: &SourceHash) -> Option<RegisteredPlace>; }

// generated_intake.rs
impl Session {
    /// 分離の結果と一時ファイルの受け口。 自動保存のセッションのフォルダと `session.lock` がなければ None
    /// (分離を始める前に尋ねる)。
    pub(crate) fn generated_intake(&self) -> Option<GeneratedIntake>;
    /// `place` の結果を登録する。 `None` は、もう登録簿にない (差し替えた後) ので捨てたこと。
    pub(crate) fn accept_placed(&mut self, placed: PlacedSource) -> Option<AcceptedSource>;
}
#[derive(Clone)] pub(crate) struct GeneratedIntake { .. }     // ワーカーへ渡せる (Send)
impl GeneratedIntake {
    /// 分離の一時ファイルの場所を登録する。 番号は起動の間で重ならない。 捨てると返す。 ファイルは作らない。
    pub(crate) fn separation_file(&self) -> SeparationFile;    // .path()
    /// `sources\` を作る (ワーカーで呼ぶ)。
    pub(crate) fn create_folder(&self) -> io::Result<()>;
    /// ワーカーで呼ぶ。 `wav` は消さず、変えない。 段階は `prepare_source` と同じ 3 つ。
    pub(crate) fn place(&self, ctx: &JobContext, first_stage: usize, wav: &Path, mark: GeneratedFrom) -> Result<PlacedSource, PlaceError>;
}
pub(crate) enum PlaceError { Unreadable, WriteFailed, Prepare(LoadError), Cancelled }
/// どちらも、トラックの追加が確定するか結果を捨てるまで `SourceHold` を持つ。
pub(crate) struct AcceptedSource { pub(crate) source: Source, pub(crate) _hold: SourceHold }
```

- `place` の順: `wav` のハッシュを求める → `hold_source` → 登録が、印あり・参照切れでない・(その場所のフォルダの排他の中で) ファイルがある、なら「今あるものを使う」で終わる → `lock_folder(<セッション>\sources)` の中で `copy_source_file` → 置いた場所を `prepare_source` (期待するハッシュを渡す)。
- `accept_placed`: 新しく置いたものは、登録がなければ登録する (未保存の変更はトラックの追加が作る)。 登録があれば `SourceRegistry::adopt_generated` で、読む場所を替え、印がなければ付け、参照切れなら直し、`relink_count` を 1 増やす。 参照切れだったときは `source_relinked` と同じ後始末をする。 「元に戻す」の回数は変えない。
- ふつうの読み込み: `LoadJob` のワーカーが、登録に印があり参照切れでなければ、その場所のファイルの有無を `fs.exists` で調べて結果に入れる。 `complete_load` は、印のある登録について、ファイルがないか、どの版も保留したコマンドもその音源を参照していなければ、読む場所を読み込んだファイルへ替え、`relink_count` を 1 増やす。 参照していないときも替えるのは、掃除で消えたか、消える途中のことがあるためである。
- f226 まで本番のコードから使わないものには `#[cfg_attr(not(test), expect(dead_code, reason = "f226 (#468) が使う"))]` を付ける。 Task 5 で使い始めるもの (`holds_source`、`holds_file` など) は、Task 5 で外す。

- [ ] **Step 1: 失敗するテストを書く。** ジョブの本体から `place` を呼ぶテスト用の `JobDefinition` を作る (f226 と同じ使い方)
  - (T1) 未保存と保存済みのそれぞれで、置いた音源が `<セッション>\sources\<64 桁>.wav` に入り、プロジェクトのフォルダの全ファイルが変わらない。 `AddTrack` で加えたトラックが鳴る。 保存するとプロジェクトに入り、読む場所が替わる
  - 使えるか: 自動保存を組み込まない、`CreateDir` の失敗、`CreateLock` の失敗 → `None`。 組み込めば `Some`
  - (T13) 参照切れ (ファイルなし、同じ大きさで中身だけ違う、の 2 通り) → 直る、`history_len()` は同じ、`is_dirty()` が真になる、保存して開き直すと鳴る
  - (T14) 読む場所のファイルを消してから渡す → 置き直す、未保存の変更あり、保存して開き直すと鳴る。 ファイルがあるとき → `sources\` のファイルの一覧が同じ、`is_dirty()` は偽のまま、`relink_count` も自動保存の契機も変わらない
  - (T15) 印なしで先に読み込んだ同じ内容 → 印が付く、`is_dirty()` 真、元のファイルのバイト列は同じ。 元を消しても保存でプロジェクトに入り、`ProjectSourceNotSaved` は出ない
  - 登録に別の印があれば変えない
  - 失敗: `wav` がない → `Unreadable`、`CreateNew` の失敗 → `WriteFailed` で `.tmp` なし、キャンセル → `Cancelled`
  - (T12) 置いた場所が書き出し先に選べない (`files_in_use`)
  - 一時ファイル: `separation_file()` の 2 つの場所が違い、`<セッション>\sources\separation-<番号>.wav` の形。 捨てる前は `holds_file` が真、捨てた後は偽
  - ふつうの読み込み: 印のある音源のファイルが消えていて、版は参照している → 読む場所が替わり、保存して開き直すと鳴る、印が残る。 ファイルがあり参照もある → 替わらない。 ファイルはあるがどの版も参照しない → 替わる
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-core generated_intake`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 検査** (Task 1 の Step 4 と同じ)
- [ ] **Step 5: コミット** `feat: 分離の結果をセッションのフォルダに置く受け口を作る (#465)`

### Task 5: 掃除

**Files:**
- Create: `crates/vox-core/src/source_cleanup.rs`、`crates/vox-core/src/source_cleanup_tests.rs`
- Modify: `crates/vox-core/src/{session,autosave,files_in_use,source_holds,lib}.rs`、`crates/vox-app/src/app/project_flow.rs` (`shutdown_blocked`)

**Interfaces:**
- Consumes: `SourceHolds`、`RegisteredPlaces`、`AutosaveSnapshot::sources`、`Session::move_sources`
- Produces:

```rust
// source_cleanup.rs
pub(crate) struct SourceCleanup {
    /// 掃除する `sources\`。
    pub(crate) folder: PathBuf,
    /// 排他の鍵のフォルダ (Global Constraints の `lock_folder`)。
    pub(crate) lock: PathBuf,
    /// 参照などで残すハッシュ (UI スレッドが、保存か自動保存の成功を受け取ったときに決める)。
    pub(crate) kept: HashSet<SourceHash>,
    /// 分離の一時ファイルも対象にするか (セッションの側だけ)。
    pub(crate) separation_files: bool,
    pub(crate) holds: SourceHolds,
    pub(crate) places: RegisteredPlaces,
    pub(crate) files_in_use: FilesInUse,
    pub(crate) fs: Arc<dyn FileOps>,
}
pub(crate) fn run_cleanup(job: &SourceCleanup);
// files_in_use.rs
/// `path` が読み込みの途中か読み込みを待つファイルか。 ファイル操作はしない。
pub(crate) fn is_being_read(&self, path: &Path) -> bool;
// source_holds.rs の RegisteredPlaces
/// `path` を、印のない音源として読んでいるか (印のない登録の場所と、読み込みに成功した場所。 名前のハッシュの
/// 登録に印があるものは除く)。
pub(crate) fn is_ordinary(&self, path: &Path) -> bool;
// Session
pub fn source_cleanup_running(&self) -> bool;   // セッションの側の掃除が動いているか
// autosave.rs
/// 成功した自動保存 1 回の内容。
pub(crate) struct AutosavedSources { pub(crate) project_path: Option<PathBuf>, pub(crate) places: Vec<SourceFile>, pub(crate) referenced: HashSet<SourceHash> }
// AutosaveSession
pub(crate) fn last_sources(&self) -> Option<&AutosavedSources>;        // 最後に成功した自動保存
pub(crate) fn in_flight_sources(&self) -> HashSet<SourceHash>;         // 書いている途中の自動保存が参照するもの
pub(crate) fn set_last_sources(&mut self, sources: AutosavedSources);  // 復旧の直後に、元のセッションの内容を入れる
```

- `referenced` は、書いた編集履歴の版が参照するすべてのハッシュ (印の有無、参照切れによらない)。
- 復旧で差し替えたら、`set_last_sources` に、開いた編集履歴の全版の参照と `project_path` を入れる。
- `run_cleanup` は、排他を取り、直下のエントリごとに、消す直前に確かめて消す。 対象は `source_hash_in_file_name` が `Some` の名前と、`separation_files` のときの `is_separation_file_name`。 音源は、`kept`・`holds_source`・`is_ordinary`・`is_being_read` のどれでもなければ消す。 一時ファイルは `holds_file` でなければ消す。 失敗は無視する。 ワーカーの panic は `logging::log_panic("source_cleanup", ..)`。
- プロジェクトの側 (保存の成功の後、`move_sources` の後): `kept` = 今の編集履歴の全版 ∪ `pending_commands` の `AddTrack` ∪ 保存した版の参照 ∪ `last_sources().referenced` ∪ `in_flight_sources()`。 別のプロジェクトを上書きしたときも同じ規則 (前のプロジェクトのハッシュは入らないので消える)。
- セッションの側 (自動保存の成功の後、`move_sources` の後): `kept` = 今の編集履歴の全版 ∪ `pending_commands` の `AddTrack` ∪ その自動保存の `referenced`、から次を除く: その自動保存の `places` での場所と、今の登録の場所が、どちらも `source_file_path(<その自動保存の project_path>, hash)` のもの。
- 保存は、始めるときに、写す音源の `hold_source` を取り、`Saving` が持って、読む場所を替えた後に捨てる。
- 掃除のスレッドが動いている間、`apply_pending_replacement` は差し替えない (プロジェクトの側だけ)。 開くプロジェクトの音源は、差し替えまで `is_being_read` で守られる。
- 終了: `shutdown_autosave` はセッションの側の掃除のスレッドを待ってからフォルダを消す。 `shutdown_blocked` に `source_cleanup_running()` を足し、UI スレッドで待たないようにする。 プロジェクトの側は待たない。

- [ ] **Step 1: 失敗するテストを書く。** テスト用に、掃除が終わるまで `poll` する補助を作る
  - (T10) 消す: どの版も自動保存も参照しない音源、`<64 桁>.wav.tmp`。 残す: 「元に戻す」で戻る版、「やり直す」で戻る版、最後の自動保存だけが参照する保存先のファイル、`AcceptedSource` を持っている間の音源、`note.txt`・大文字の 16 進・`separation-1.wav` (プロジェクトの側)・フォルダ `x`
  - (T10 の境界) 最後の版が履歴から消える: 「元に戻す」の直後の保存では残り、別の編集でやり直しの版が消えた後 (自動保存も参照しなくなった後) の保存で消える。 自動保存が参照しなくなる: 自動保存だけが参照する間の保存では残り、次の自動保存の成功の後の保存で消える
  - 写している途中: 保存の写しを `ScriptFs` で止め、その間にセッションの掃除を走らせても、写し元が残り、保存が成功する
  - セッションの側: 保存の直後 (自動保存の前) は、セッションの写しが残る。 保存先の場所を書いた自動保存の後に消え、トラックは鳴り、復旧でも開く。 保存の前に始めて保存の後に終わった自動保存では消えない
  - (T9 の残り) 自動保存の後に「元に戻す」と別の編集で外れた音源が、保存の直後の異常終了 (セッションのフォルダを残ったセッションとしてコピー) から復旧すると鳴る。 音源がセッションにある場合と、プロジェクトにある場合の 2 通り
  - (T11) 別のプロジェクト B へ `confirm_overwrite` で上書き → B の中に置く音源が消える。 今のプロジェクトが `B\sources\<64 桁>.wav` をふつうの音源として読み込んでいれば残り、鳴る
  - 保存の最中 (止めておく) に「元に戻す」と別の編集でやり直しの版を消す → 保存した直後の `project.json` を別の `Rig` で開き、やり直した版の音源が参照切れでない (Review Focus)
  - ドラッグの最中に同じ内容の読み込みが終わり、`AddTrack` が保留されている間の掃除で消えない (Review Focus)
  - (T14) 掃除で消えた後に同じ内容を `place` して渡すと置き直され、保存して開き直すと鳴る
  - (T16) 2 つの一時ファイルが、保存、名前を付けて保存、自動保存、新規の後の自動保存、開くの後の自動保存で残る。 返した後は、次の自動保存の掃除で消える。 登録していない `separation-9.wav` も消える。 残ったセッションの破棄でも消える
  - 新規の後、変更があって自動保存が成功すると、前のプロジェクトのための音源がセッションから消える
  - `RemoveFile` が失敗しても、保存は成功で、出来事は `ProjectSaved` だけ
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-core source_cleanup`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 検査** (Task 1 の Step 4 と同じ)
- [ ] **Step 5: コミット** `feat: 使わなくなった中に置く音源を掃除する (#465)`

### Task 6: 写せなかった音源の文と、続きの操作

**Files:**
- Modify: `crates/vox-app/src/messages.rs`、`crates/vox-app/src/app/project_flow.rs`、`crates/vox-app/src/app_tests.rs` (モジュールの宣言)
- Create: `crates/vox-app/src/app_tests/source_not_saved.rs`

**Interfaces:**
- Consumes: `SessionEvent::ProjectSourceNotSaved { source, document }`、`track_list::display_order`
- Produces: `pub fn source_not_saved_message(track_name: &str) -> String`

- 出来事を受けたら、`display_order(document.tracks())` で `source` を使う最初のトラックの名前で文を作り、`errors` に足し、`flow.after_save` と `flow.close_waiting` を空に戻す。 `ProjectSaved` の後に届くので、`continue_after_save` は進まない。

- [ ] **Step 1: 失敗するテストを書く** (T8 の画面の分)。 中に置く音源は、`project.json` に印を書き `sources\` に WAV を置いたプロジェクトを開いて用意し、開いた後にそのファイルを消す
  - 文が Global Constraints の文と同じ (トラック名 `lead` で literal)
  - 音量を変えて `閉じる`・`新規`・`開く` → `保存する`: 保存され、文が 1 つ出て、閉じない・差し替わらない・フォルダの選択が出ない。 もう一度同じ操作をすると、確認なしで進む
  - 保存の最中に閉じる → 保存の後に閉じず、文が出る。 もう一度閉じると閉じる
  - 同じ音源を 2 本のトラックが使うとき、画面で上にある方の名前 (ドキュメントでは後ろにあるカラオケ)。 音源が 2 つなら文も 2 つ
  - 初めから参照切れの音源では文が出ず、続きの操作が進む
  - 写せない音源がなければ、今までどおり続きの操作が進む
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-app source_not_saved`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 検査** (Task 1 の Step 4 と同じ)
- [ ] **Step 5: コミット** `feat: 中に入れられなかった音声を知らせ、続きの操作をやめる (#465)`

### Task 7: 文書

**Files:**
- Create: `docs/adr/0059-project-sources-folder.md` (0058 は #511 が使う)
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/adr/0019-analysis-storage-and-cache.md` (状態の行か末尾に、フォルダの中身を ADR 0059 で変えたことのリンク)

- [ ] **Step 1: ADR 0059。** ADR 0019 と同じ節 (背景、選択肢、決定、理由、影響と扱い)、`- 対象クレート: なし`。 選択肢は design doc の `## 検討した代替案` の置き場所に関する項目から取る。 決定: フォルダの中は `project.json`、`history.bin`、`analysis\`、`sources\`。 `sources\` にはアプリが作った音源だけを置き、ユーザーが読み込んだ音源は場所だけを覚える
- [ ] **Step 2: `docs/spec.md`。** 「音源ファイルは埋め込まない」に、アプリが分離して作った音声はプロジェクトのフォルダに保存することを足す。 `## エラー` に文を足す。 「保存の最中も編集できる」の項目の、保存が終わってから確かめる順に、写せない音声があれば続きの操作をやめて文を見せ、もう一度操作すれば進むことを足す
- [ ] **Step 3: `docs/tech-spec.md` の `## 永続化`。** フォルダの中身の一覧に `sources\`。 置き場所、名前の形、写し方、読む場所の付け替え、開くときの探し方、自動保存と復旧の順、元のセッションを残す条件、掃除で残すもの、排他、f226 の受け口。 版 10 の節の「場所の決め方は f223 で作る」に当たる記述を今の動きに直す
- [ ] **Step 4: 検査** `pwsh scripts/check-adr.ps1` の最後の行が `True`。 相対リンクの先があること
- [ ] **Step 5: コミット** `docs: プロジェクトの中に置く音源の仕様を書く (#465)`

## 検証項目と Task の対応

T1: 4。 T2・T3・T4: 2。 T5: 1・2・3。 T6: 1・2。 T7: 2。 T8: 2・6。 T9: 3・5。 T10・T11: 5。 T12: 2・4。 T13・T15: 4。 T14: 4・5。 T16: 4・5。 文書: 7。
