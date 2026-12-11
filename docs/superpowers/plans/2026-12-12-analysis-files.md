# 解析結果のファイル (f030) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 解析のフレームの値 (`AnalysisFrames`) を `analysis\` に内容のハッシュを名前にしたバイナリのファイルとして保存・自動保存し、開く・復旧で読み、セッションがハッシュで引ける形で持つ。

**Architecture:** vox-io に形式 (`analysis_file.rs`) と、保存・開くの前後の処理 (`project.rs` の新しい関数) と、自動保存のフォルダの処理 (`autosave_files.rs`) を置く。 vox-core のセッションに解析結果の保持の場所 (`AnalysisStore`) を足し、保存のジョブ・開くジョブ・自動保存のスナップショットがそれを使う。

**Tech Stack:** Rust、blake3 (vox-io の既存の依存)。 新しい依存は足さない。

**Spec:** [docs/superpowers/specs/2026-12-12-f030-analysis-files.md](../specs/2026-12-12-f030-analysis-files.md) (A1〜A14)。 design doc: [docs/superpowers/specs/2026-12-12-phase2-analysis-display-design.md](../specs/2026-12-12-phase2-analysis-display-design.md)

## Global Constraints

- ファイルの形式は feature doc の `### ファイルの形式` の表のとおり: マジック `VOXANLS1` (ASCII 8 バイト)、形式の版 u32 = 1、サンプルレート・ホップ・解析の手法の版 u32 ×3、フレームの数 N u64、F0 f64×N、ドリフト f64×N、有声確率 f32×N、音量 f32×N、区別 u8×N (0: `Silence`、1: `Unvoiced`、2: `Voiced`)。 すべてリトルエンディアン。
- 値を持たない F0 とドリフトは `f64::NAN` のビット列で書く。
- 名前は `<AnalysisHash の 64 桁の小文字の 16 進>.bin`。 ハッシュはファイルの全バイトの blake3。 名前の規則の判定は `AnalysisHash::from_hex` (64 桁の小文字だけを受け付ける) を使う。
- 壊れたファイルの条件は feature doc の `### ファイルの形式` の列挙のとおり (サンプルレートは 8000 以上 384000 以下)。 開くときは、トラックのソースのサンプルレートとの違いも壊れたファイルとする。
- 状態表示の文 `編集履歴を読み込めなかったため、編集履歴なしで開きました。` は vox-app の既存の `HISTORY_LOST_NOTICE` をそのまま使う (新しい文を作らない)。
- 新しい依存を足さない。 並列にしない (ファイルの読み書きは逐次)。
- 既存のテストの期待値 (literal) を変えない (A13)。 既存のテストの準備のコードを変える必要が出たら、理由を報告に書く。
- テストの期待値は literal で書き、本番コードの関数 (`encode_analysis_frames`・`analysis_hash` など) で計算しない。 ファイルの名前の期待値は、テストの中で `blake3` クレートを直接呼んで作る (vox-io は通常の依存、vox-core は dev-dependency に blake3 がある)。 境界を持つ振る舞いは境界の両側の値で確かめる。
- UI スレッドでファイルを書かない (保存と自動保存はワーカー、開くはジョブ)。
- 文書は日本語で書き、glossary に新しい公開の名前の行を足す。 判断に迷って選んだことは `docs/thoughts/YYYY-MM-DD-<topic>.md` に記録する。

## Review Focus

1. 保存の途中の失敗 (解析結果の書き込み、`.tmp` の書き込み、`.bak` への退避、リネーム) のどこでも、`project.json`・`history.bin` が前のバイト列のまま残り、その保存で書いた解析結果のファイルと、その保存で作った `analysis\` が残らないこと。 新しいフォルダへの最初の保存が失敗した後に、次の保存が f006 の確認 (`project.json` を持たない空でないフォルダ) で拒まれないこと。
2. 開くときに、欠けた・壊れたファイルが現在の版だけ・古い版だけ・両方から参照される場合のそれぞれで、プロジェクトが開き、現在の版のトラックだけが解析結果を失い、編集履歴が「読み込めなかった」になること。 `history.bin` がもともと読めない場合と重なっても壊れないこと。
3. 掃除で消すのは名前の規則に合う `.bin` と `.bin.tmp` だけで、ほかのファイル・フォルダ (サブフォルダを含む) に触れないこと。 消せなくても保存と自動保存が成功すること。
4. 自動保存のセッションのフォルダの削除 (`SessionDir::remove`) が `analysis\` を消し、消せないときは `KeptPartial` になること。 `analysis\` のない既存のフォルダの消し方が変わらないこと。
5. 復旧の後の強制の自動保存が、自分のセッションのフォルダに解析結果のファイルを書き直してから元のフォルダを消すこと (解析結果を失わない)。

---

## 実装計画で決めること への回答

### 関数の形 (vox-io、`crates/vox-io/src/analysis_file.rs`、lib.rs で再公開)

```rust
pub fn encode_analysis_frames(frames: &AnalysisFrames) -> Vec<u8>;
pub fn decode_analysis_frames(bytes: &[u8]) -> Option<AnalysisFrames>; // 名前との一致は見ない
pub fn analysis_hash(bytes: &[u8]) -> AnalysisHash;                   // AnalysisHash(*blake3::hash(bytes).as_bytes())
pub fn analysis_file_name(hash: &AnalysisHash) -> String;            // format!("{hash}.bin")
pub const ANALYSIS_DIR: &str = "analysis";
```

- `decode_analysis_frames` は、ヘッダーと長さを確かめ、サンプルレートの範囲を確かめ、区別の値を 0〜2 に限り、F0 とドリフトの NaN を `None` にし、残りの検査 (ホップ 0、区別と F0 の一致、±∞、有声確率の範囲、音量の有限) は `AnalysisFrames::new` に任せる。 `AnalysisFrames::new` が受け付けない値は `None`。

### セッション (vox-core)

```rust
// crates/vox-core/src/analysis_store.rs
#[derive(Debug, Default, Clone)]
pub(crate) struct AnalysisStore { entries: HashMap<AnalysisHash, Arc<AnalysisFrames>> }

impl Session {
    pub fn analysis_frames(&self, hash: &AnalysisHash) -> Option<Arc<AnalysisFrames>>;
    pub fn insert_analysis_frames(&mut self, frames: AnalysisFrames) -> AnalysisHash;
}
```

- `insert_analysis_frames` は `analysis_hash(&encode_analysis_frames(&frames))` を返す。 同じハッシュがすでにあれば加えずに同じハッシュを返す。
- 手放す時点: ドキュメントを差し替える `install()` (「新規プロジェクト」と開くジョブ・復旧の完了) だけで、保持の場所を差し替えた後のものに入れ替える。 版を作るとき (Undo の先を捨てるときを含む) には手放さない。 理由: f032 は解析結果を加えてから参照する版を作るので、版を作るたびに手放すと、加えたばかりで未参照の解析結果を捨てうる。 参照しなくなった解析結果は、次の差し替えまでメモリに残る。 保存と自動保存は、編集履歴のどれかの版が参照する解析結果だけを渡す。

### ファイル操作の口

- `FileOps` (f006) に `remove_dir(&Path) -> io::Result<()>` (空のフォルダを消す) を足す。 既定の実装は `RealFileOps` に任せる (既存の方式)。
- `AutosaveFs` (f007) には足さない (`list_dir`・`exists`・`write_file`・`sync_file`・`rename`・`remove_file`・`remove_dir` がすでにある)。

### 保存 (vox-io)

```rust
pub fn write_project_with_analysis(
    dir: &Path, data: &ProjectData, history: &HistoryData,
    analysis: &[Arc<AnalysisFrames>], fs: &dyn FileOps, schema_version: u32,
) -> Result<(), SaveError>;
```

- 既存の `write_project` は `write_project_with_analysis(.., &[], ..)` を呼ぶ形にする (既存のテストの呼び方と期待値を変えない)。
- 順: `check_destination` → `create_dir_all(dir)` → 解析結果の書き込み → `Save::run` → (成功) 掃除。
- 解析結果の書き込み: `analysis` の各要素をエンコードし、ハッシュから名前を作る。 書くものが 1 つもなければ `analysis\` を作らない (A7)。 `analysis\` がなければ作り、作ったことを覚える。 同じ名前があれば書かない。 なければ `<名前>.tmp` に書いて `sync_all` し、`<名前>` にリネームし、書いた名前を覚える。
- 失敗の後始末: 解析結果の書き込みか `Save::run` が失敗したら、覚えた名前のファイルと `.tmp` を消し、作った `analysis\` を `remove_dir` で消す。 後始末の失敗は無視して `SaveError::WriteFailed` を返す。
- 掃除: `analysis\` を `list_dir` し、`<64 桁の小文字の 16 進>.bin` と `<64 桁の小文字の 16 進>.bin.tmp` のうち、`history` のどの版のどのトラックも参照しない名前を `remove_file` する。 失敗は無視する。 `analysis\` がなければ何もしない。 参照の集め方は `HistoryData::versions` の全版の全トラックの `analysis.frames` (渡された `analysis` ではない)。

### 開く (vox-io)

```rust
pub struct AnalysisLoad { pub frames: Vec<(AnalysisHash, AnalysisFrames)> }
pub fn read_project_analysis(dir: &Path, opened: &mut OpenedProject, fs: &dyn FileOps) -> AnalysisLoad;
```

- 読む順番: `history` があれば全版、なければ `project.document` だけについて、参照する `AnalysisHash` を重複なく、版の順 (古い順) とトラックの順に集め、その順に `analysis\<名前>` を読む。
- 1 つのファイルの検査: 読めない・`decode_analysis_frames` が `None`・`analysis_hash(bytes)` が名前と違う・参照するトラックのソース (`opened.project.sources` の `hash == track.source`) のサンプルレートとファイルのサンプルレートが違う、のどれかで「使えない」。 1 つのハッシュを複数のソースのトラックが参照するときは、どれか 1 つでも違えば使えない。
- 使えないハッシュが 1 つでもあれば: `project.document` でそのハッシュを参照するトラックを `with_track_analysis(id, None)` で解析結果なしにし、`history` がそのハッシュを参照していれば `history = None` にする (`project.document` を変えたので、`history` が `Some` のままだと現在の版と食い違うため、`history` を `None` にするのは「現在の版が参照する」場合も含めて、どれかの版が参照するとき)。
- 使えるものを `AnalysisLoad::frames` に入れる。 ただし、上で `history` を `None` にした後に、`project.document` からも参照されないものは入れない。

### 開くジョブ (vox-core)

- `OpenJob::run` の読み取りの段階で、`read_project` の直後、同じ `lock_folder` の中で `read_project_analysis` を呼ぶ。 `ctx.report(0, 1.0)` はその後。 進捗の式と段階は変えず、読み取りの段階の中に刻みは足さない (S47・J3 の期待値を保つ)。
- `OpenedBundle` に `analysis: AnalysisStore` を足し、`install()` で差し替える。 `history` が `None` になったら、既存の `ProjectOpenedWithoutHistory` と `opened_without_history()` がそのまま状態表示の文を出す。

### 保存のジョブ・自動保存 (vox-core)

- `SaveJob` と `AutosaveSnapshot` に `analysis: Vec<Arc<AnalysisFrames>>` を足す。 UI スレッドでは、編集履歴の全版が参照するハッシュを集め、保持の場所から `Arc` を複製するだけにする (エンコードはワーカー)。 保持の場所にないハッシュは渡さない。
- 自動保存: vox-io の `SessionDir` に `write_with_analysis(&self, fs: &dyn AutosaveFs, files: &AutosaveFiles, analysis: &[Arc<AnalysisFrames>], referenced: &[AnalysisHash]) -> io::Result<()>` を足す。 解析結果のファイルを `### 保存` と同じ規則 (なければ `.tmp` → sync → リネーム、同じ名前は書かない) で書き、失敗すれば 3 つのファイルを書かずに `Err` を返す (→ `WriteFailed`)。 3 つのファイルを書いた後に、`referenced` にない名前の規則に合うファイルを消す (失敗は無視)。 自動保存では、失敗したときに書いた解析結果のファイルを消さない (次の自動保存で同じ名前は書き直さず使う。 feature doc は自動保存の後始末を求めていない)。 既存の `write` は `write_with_analysis(.., &[], &[])` を呼ぶ形にする。
- `SessionDir::remove`: `session.lock` 以外の残りを消す段階で、`analysis` という名前のフォルダは、中のファイルをすべて `remove_file` してから `remove_dir` する。 どれかが失敗すれば `KeptPartial`。 それ以外の挙動は変えない。

### 検証項目の確かめ方 (すべて `cargo test`)

| ID | 置き場所 | 手段 |
| --- | --- | --- |
| A1、A2 | `crates/vox-io/src/analysis_file.rs` の `#[cfg(test)] mod tests` | literal のバイト列との比較、1 バイトずつ・1 条件ずつ壊したバイト列 |
| A3〜A7、A9 (ファイルの段) | `crates/vox-io/src/project_tests.rs` の新しい `mod f030` | `write_project_with_analysis` と `read_project` + `read_project_analysis`。 失敗の差し込みは `FaultyFs` に名前の末尾 (`.bin.tmp` など) で合わせる口を足す |
| A8、A9 (状態表示と Undo)、A12、A5 (セッションの経路) | `crates/vox-core/src/project_tests.rs` | `Rig` と `insert_analysis_frames`、`opened_without_history()`、Undo できないこと |
| A10、A11 | `crates/vox-core/src/recovery_tests.rs`、`autosave_tests.rs` | `AutosaveRig`、`ScriptAutosaveFs` (名前のパターン "" か末尾) |
| A14 | `crates/vox-io/src/autosave_files.rs` の tests と `crates/vox-core/src/autosave_tests.rs`・`recovery_tests.rs` | `analysis\` を持つフォルダ。 `recovery_tests.rs` の `snapshot()` と `Writer::leftover` がサブフォルダを扱えるように直す (準備のコードの変更) |
| A13 | ワークスペース全体 | 既存のテストの期待値を変えずに `cargo test --workspace` が通る |

---

### Task 1: 解析結果のファイルの形式 (vox-io)

**Files:**
- Create: `crates/vox-io/src/analysis_file.rs`
- Modify: `crates/vox-io/src/lib.rs` (mod と再公開)
- Modify: `docs/glossary.md` (`encode_analysis_frames`・`decode_analysis_frames`・`analysis_hash` の行)

**Interfaces:**
- Consumes: vox-model の `AnalysisFrames::new`・アクセサー、`FrameClass`、`AnalysisHash`、`Cents`
- Produces: `encode_analysis_frames`、`decode_analysis_frames`、`analysis_hash`、`analysis_file_name`、`ANALYSIS_DIR` (上の「関数の形」)

- [ ] **Step 1: A1 のテストを書く。** フレーム 4 つ (Voiced で F0 6900.0・ドリフト 1.5・確率 0.9・音量 -20.0 / Unvoiced で F0 なし・ドリフトなし・0.1・-30.0 / Silence で F0 なし・ドリフトなし・0.0・-80.0 (−50 より小さい有限) / Voiced で F0 7000.25・ドリフトなし・1.0・-10.5)、サンプルレート 48000、ホップ 480、手法の版 1 の `AnalysisFrames` をエンコードし、(a) 期待のバイト列を表の順にテストの中で `to_le_bytes` で組み立てて等しい、(b) 2 回エンコードして等しい、(c) デコードした値の各列の `to_bits` が元と等しい、を確かめる。
- [ ] **Step 2: A2 のテストを書く。** Step 1 のバイト列を元に、1 条件ずつ壊して `decode_analysis_frames` が `None`: マジックの 1 バイト、形式の版 0 と 2、長さ −1 バイトと +1 バイト、サンプルレート 7999 と 384001 (8000 と 384000 は `Some`)、ホップ 0、区別 3、F0 が値ありなのに区別 Unvoiced、F0 が NaN なのに区別 Voiced、F0 +∞ と −∞、ドリフト +∞ と −∞、有声確率 NaN と −0.0001 と 1.0001 (0.0 と 1.0 は `Some`)、音量 NaN と +∞ と −∞。 F0 とドリフトの NaN は `Some` で値なしになる。 `analysis_hash` は `blake3::hash` を直接呼んだ値と等しい。
- [ ] **Step 3: RED を確かめる** (`cargo test -p vox-io analysis_file`)。
- [ ] **Step 4: 実装する** (上の「関数の形」と Global Constraints)。
- [ ] **Step 5: GREEN、clippy、fmt を確かめ、glossary に 3 行を足してコミットする** (`feat: 解析結果のファイルの形式を読み書きする`)。

### Task 2: 保存と開くでの解析結果のファイル (vox-io)

**Files:**
- Modify: `crates/vox-io/src/fs_ops.rs` (`remove_dir`)
- Modify: `crates/vox-io/src/project.rs` (`write_project_with_analysis`、`write_project` の委譲、`read_project_analysis`、`AnalysisLoad`)
- Modify: `crates/vox-io/src/project_tests.rs` (`FaultyFs` に末尾の一致と `remove_dir` の失敗、新しい `mod f030`)
- Modify: `crates/vox-io/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 の関数
- Produces: `FileOps::remove_dir`、`write_project_with_analysis`、`read_project_analysis`、`AnalysisLoad` (上の「保存 (vox-io)」と「開く (vox-io)」)

- [ ] **Step 1: テストを書く (A3〜A7、A9 のファイルの段)。** 2 つの `AnalysisFrames` (F と G、Task 1 の形で値の違うもの) を用意し、版 0 のトラックが F、版 1 のトラックが G を参照する `HistoryData` (current = 1) で保存する。
  - A3: `analysis\` のファイルが 2 つで、名前が `blake3::hash(期待のバイト列)` の 16 進 + `.bin`、読むと元の値。
  - A4: 2 回目の保存で 2 つのファイルの `modified` とバイト列が変わらない。 別のフォルダへの保存で 2 つともできる。
  - A5: (i) 解析結果の `.bin.tmp` の作成の失敗、(ii) `project.json.tmp` のリネームの失敗、のそれぞれで `Err(WriteFailed)`、`project.json`・`history.bin` が前のバイト列 (前の保存がある場合) か存在しない (最初の保存)、`analysis\` がない (最初の保存) か前と同じファイルだけ。 最初の保存の失敗の後、失敗を差し込まない次の保存が `Ok`。
  - A6: 保存の前に `analysis\` に、参照されない `<64 桁の小文字>.bin` と `.bin.tmp`、`notes.txt`、63 桁の名前の `.bin`、大文字の 64 桁の `.bin`、サブフォルダを置く。 保存の後、前の 2 つだけが消える。 `remove_file` の失敗を差し込んでも `Ok`。
  - A7: 解析結果のないドキュメントの保存で `analysis\` ができない。 解析結果を参照するが `analysis` に何も渡さない保存でも `analysis\` ができない。
  - A9 (ファイルの段): A3 の保存から (a) G のファイルを消す (b) G のファイルの 1 バイトを書き換える (c) F のファイルを消す、(d) G のファイルのサンプルレートだけを 44100 にして名前を付け直す (ソースは 48000)、のそれぞれで `read_project` + `read_project_analysis` が、(a)(b)(d) で `project.document` のそのトラックの `analysis` が `None`、`history` が `None`、`frames` に G がない、(c) で `history` が `None`、`project.document` の解析結果は残り、`frames` に G がある (F はない)。 何も壊さない場合は両方が `frames` にあり、`history` は `Some`。
- [ ] **Step 2: RED を確かめる。**
- [ ] **Step 3: 実装する。**
- [ ] **Step 4: GREEN を確かめ、既存の vox-io のテストがすべて通ることを確かめる (A13)。 clippy、fmt。**
- [ ] **Step 5: コミットする** (`feat: 保存と開くで解析結果のファイルを書き、読む`)。

### Task 3: セッションの保持の場所と、保存・開くのジョブ (vox-core)

**Files:**
- Create: `crates/vox-core/src/analysis_store.rs`
- Modify: `crates/vox-core/src/session.rs` (フィールド、`analysis_frames`、`insert_analysis_frames`、`install`、保存のスナップショット)
- Modify: `crates/vox-core/src/project_session.rs` (`SaveJob`、`run_save`、`OpenJob::run`、`OpenedBundle`)
- Modify: `crates/vox-core/src/project_tests.rs`、必要なら `project_test_support.rs` (`ScriptFs` に `remove_dir` の失敗と末尾の一致)
- Modify: `docs/glossary.md` (`Session::analysis_frames`・`Session::insert_analysis_frames`・保持の場所の行)

**Interfaces:**
- Consumes: Task 1・2 の関数
- Produces: `Session::analysis_frames(&self, &AnalysisHash) -> Option<Arc<AnalysisFrames>>`、`Session::insert_analysis_frames(&mut self, AnalysisFrames) -> AnalysisHash`、`AnalysisStore` (pub(crate))、保存のスナップショットの `analysis`

- [ ] **Step 1: テストを書く。**
  - `insert_analysis_frames` が `blake3::hash(期待のバイト列)` のハッシュを返し、2 回目も同じハッシュで、`analysis_frames` で引ける。 入れていないハッシュは `None`。 Undo/Redo で引けるものが変わらない。
  - A8: `Rig` で F と G を入れ、版 0 が F・版 1 が G を参照する編集履歴にして保存し、開き直すと、`analysis_frames` で両方を引け、ドキュメントと編集履歴が等しい。
  - A9 (セッションの段): A8 の保存から G のファイルを消して開くと、開けて、現在のトラックの解析結果が `None`、Undo できず、`opened_without_history()` が真。 F のファイルを消した場合も Undo できず真。
  - A5 (セッションの経路): `ScriptFs` で解析結果の `.bin.tmp` の作成を失敗させた保存が `save_failed` になり、`project.json`・`history.bin` が前のまま。
  - A12: F を持つプロジェクトの後に「新規プロジェクト」で `analysis_frames(F)` が `None`。 F を持つプロジェクトの後に G だけを持つ別のプロジェクトを開くと F は `None`、G は `Some`。
  - 開くジョブの進捗の既存のテスト (S47・J3) が期待値を変えずに通る。
- [ ] **Step 2: RED を確かめる。**
- [ ] **Step 3: 実装する。** 解析結果を入れたドキュメントの作り方は既存のテストと同じ (`Document::with_track_analysis` と `reset_for_test`) とする。 `reset_for_test` は保持の場所を変えない。
- [ ] **Step 4: GREEN、vox-core の既存のテストがすべて通ること (A13)、clippy、fmt を確かめる。**
- [ ] **Step 5: glossary を更新してコミットする** (`feat: セッションが解析結果を持ち、保存と開くで受け渡す`)。

### Task 4: 自動保存と復旧、文書 (vox-io・vox-core)

**Files:**
- Modify: `crates/vox-io/src/autosave_files.rs` (`SessionDir::write_with_analysis`、`write` の委譲、`remove` の `analysis\`、tests)
- Modify: `crates/vox-core/src/autosave.rs` (`AutosaveSnapshot::analysis`、`write_once`)
- Modify: `crates/vox-core/src/session.rs` (`autosave_snapshot` に解析結果を渡す)
- Modify: `crates/vox-core/src/autosave_tests.rs`、`crates/vox-core/src/recovery_tests.rs` (`snapshot()` と `Writer::leftover` のサブフォルダの扱い、新しいテスト)
- Modify: `docs/tech-spec.md` (`## 永続化` の L193・L230 の「f030 で決める」を、形式・壊れたファイルの条件・保存の後始末・自動保存の順・フォルダの削除の実装に合わせて書き直す)

**Interfaces:**
- Consumes: Task 1〜3
- Produces: `SessionDir::write_with_analysis`、`AutosaveSnapshot::analysis`

- [ ] **Step 1: テストを書く。**
  - A10: F と G を入れ、版 0 が F・版 1 が G の編集履歴で自動保存すると、セッションのフォルダの `analysis\` に 2 つのファイルがある。 そのフォルダを残ったセッションとして復旧すると、`analysis_frames` で G を引け、現在の版の解析結果が戻り、Undo すると F を参照する版になり F を引ける。 解析のジョブ (f032) はまだないので、「解析をやり直さない」は、復旧の後に解析結果が `Some` であることで確かめる。 強制の自動保存の後、自分のフォルダの `analysis\` に 2 つのファイルがある。
  - A11: `ScriptAutosaveFs` で解析結果の `.bin.tmp` の書き込みを失敗させると `AutosaveStatus::WriteFailed` になり、`history.bin`・`session.json`・`project.json` が書かれない。
  - A14: `analysis\` (ファイル 2 つ) を持つ自分のフォルダが、正常な終了で消え (`Removed`)、復旧の後にも元のフォルダが消える。 `analysis\` を持つ残ったフォルダが復旧の候補になり、破棄すると消える。 `project.json` がなく `analysis\` を持つ残ったフォルダは候補にならず消える。 `analysis\` の中のファイルの `remove_file` の失敗で `KeptPartial`。 `analysis\` のない既存のフォルダの削除のテストは期待値を変えずに通る。
- [ ] **Step 2: RED を確かめる。**
- [ ] **Step 3: 実装する。**
- [ ] **Step 4: tech-spec の `## 永続化` を実装に合わせる。**
- [ ] **Step 5: 4 つの検査 (`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`) を通してコミットする** (`feat: 自動保存と復旧で解析結果のファイルを引き継ぐ`)。
