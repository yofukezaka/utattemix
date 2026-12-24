# 歌い出しの自動補正 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** カラオケとボーカルの解析が済んだら、ボーカルのトラックごとに 1 回だけ合う位置を探して動かし、候補の切り替えとやり直しができるようにする (Issue #263)。

**Architecture:** 試した結果は版の外 (`Session`) に持ち、`project.json` の最上位の `vocal_alignments` に保存する。 探索は 1 トラック 1 ジョブで動かし、UI スレッドで条件を確かめてから開始位置だけを変えるコマンドを 1 回適用する。 自動の開始は「待ち」の集合だけで表し、状態が変わる操作の最後に毎回 1 つの関数で「外す → 始める」を行う。 画面の文は、結果と今の位置から毎回決める。

**Tech Stack:** Rust、rayon、serde、egui 0.38 (既存)。 依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f135-vocal-alignment.md` (R1〜R18)。 design doc は `docs/superpowers/specs/2026-12-22-phase3-tempo-key-offset-design.md` の `### 歌い出しの探索と移動`、`### ボーカルを先に読み込む流れ`、`### 文言` (①-2、ステータス表示、失敗の表)、`### 文書と ADR`。

## Global Constraints

- 文言は design doc の `### 文言` を一字も変えない。 `<…>` と量だけを値に置き換える
- 探す範囲は前後 300 ms、動かす境は 30 ms (丸める前の値で `vox_analysis::is_worth_moving`)。 計算 (`search_alignment`) と定数は変えない
- 位置は「ボーカルの開始位置補正の秒 − 使うカラオケの開始位置補正の秒」の相対の秒で持つ。 差が 1 ms 未満なら同じ位置とみなす。 フレームへの丸めはボーカルのサンプルレートで行う
- 量の表示は、元の位置からの差をミリ秒の整数に四捨五入し、`120 ms 前`・`90 ms 後ろ` の形にする
- 1 つの移動は 1 つの履歴。 音符・補正・トラックのキー・手の印は変えない (候補のボタンだけは手の印を付ける)
- 試した結果だけの変化では、履歴を積まず、保存していない変更の印を付けない
- 同じトラック・同じカラオケかどうかは、`TrackId` と音源のハッシュの両方で決める
- キャンセルを要求したジョブは、動いているものに数えない
- 自動の開始は `SessionConfig::auto_analyze` に従う
- 保存形式の版は 8 のまま。 空の `vocal_alignments` を持つ今までのファイルが読める
- テストの期待値は literal で書く。 名前は英語、コメントは日本語。 個人のパス、音源のファイル名、曲名を書かない

## Review Focus

1. カラオケの読み込みを元に戻して別のカラオケを読み込む (同じ `TrackId`)。 前の探索や前の結果が、新しいカラオケの位置や画面に混ざらない → R11・R16 (Task 2・3)
2. ドラッグの間に判定・解析・探索が続けて終わる。 離した後に、保留した結果を反映してから条件を確かめ、手で動かしたトラックは動かさない → R9・R16 (Task 2・3)
3. 自動保存から復旧した後や、名前を付けて保存した後の ①-2。 文と候補が前と同じで、勝手に動かない → R13・R14 (Task 1・3)
4. 複数のボーカルの探索が 1 回の `poll` でまとめて終わる。 結果の行が全部残り、移動はトラックごとの履歴になる → R15 (Task 2・4)
5. 最も狭い右ペインで、候補が 3 つ (`元の位置`・最良・ほか 2 つなら 4 つ) 並ぶ。 折り返してすべて押せ、①-3 と重ならない → Task 4 のテスト

---

### Task 1: 試した結果のデータと保存 (vox-model、vox-io、vox-core)

**Files:**
- Create: `crates/vox-model/src/vocal_alignment.rs`、`docs/adr/0045-vocal-alignment-outside-document.md`
- Modify: `crates/vox-model/src/lib.rs`、`crates/vox-io/src/project_format.rs`、`project.rs`、`crates/vox-core/src/project_session.rs`、`session.rs`、自動保存と復旧の経路、`docs/adr/README.md`

**Interfaces:**
- Produces:
  ```rust
  /// 歌い出しを試した結果。 位置は、カラオケの開始位置に対する相対の秒。
  pub struct VocalAlignment {
      pub track: TrackId, pub source: SourceHash,
      pub karaoke: TrackId, pub karaoke_source: SourceHash,
      pub original: Seconds,
      pub outcome: AlignmentOutcome,
  }
  pub enum AlignmentOutcome { NotFound, Found { best: Seconds, others: Vec<Seconds> } } // others は 2 つまで
  // ProjectData に足す
  pub vocal_alignments: Vec<VocalAlignment>,
  // Session (crate 内)。 組 (track, source) ごとに 1 つ
  fn set_vocal_alignment(&mut self, result: VocalAlignment);
  fn stored_vocal_alignment(&self, track: TrackId, source: SourceHash) -> Option<&VocalAlignment>;
  ```
  JSON の項目名: `track`、`source`、`karaoke`、`karaoke_source`、`original`、`found` (`null` か `{ "best": 秒, "others": [秒] }`)。 並びは `track`、`source` の順

- [ ] **Step 1: 失敗するテストを書く**
  - vox-io: 合う・合わない・候補 0〜2 個の結果が往復で同じ値になる。 JSON の形を literal で確かめる。 空の配列が読める。 不正な値 (項目が欠ける、有限でない、同じ組が 2 つ、`others` が 3 つ、ハッシュの形が違う) は、ほかの項目の不正と同じ扱いになる
  - vox-core (R13): 保存して開く、名前を付けて保存して開く、自動保存から復旧する、のそれぞれで同じ結果が戻る。 結果だけを変えても未保存の変更にならない。 編集履歴のどの版にもない組は保存しない (元に戻すで消えたトラックの組は、やり直せる間は保存する)。 新規プロジェクトと別のプロジェクトを開くと、前の結果が消える
  - 歌ってみたボーカルを加えると、同じ `TrackId` の古い結果が消える。 「やり直す」で戻したトラックの結果は残る
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-io vocal_alignment`、`cargo test -p vox-core vocal_alignment`
- [ ] **Step 3: 実装する** — 版の外の値の運び方は、ピッチマーク (`pitch_marks`) と同じ所を通す
- [ ] **Step 4: ADR 0045 を書く** — 試した結果を版の外に置く理由 (ADR 0031 と同じ考え)。 退けた案は「版の中に置く」(元に戻すで消え、また自動で動く)、「保存しない」(開き直すと候補が消える)。 `pwsh scripts/check-adr.ps1`
- [ ] **Step 5: 通ることを確かめる** — `cargo test -p vox-model -p vox-io -p vox-core`
- [ ] **Step 6: Commit** — `feat: 歌い出しを試した結果をプロジェクトに保存する (#263)`

---

### Task 2: 探索のジョブ、移動、候補 (vox-core)

**Files:**
- Create: `crates/vox-core/src/vocal_alignment_job.rs`、`crates/vox-core/src/vocal_alignment.rs` (入力の組み立て、適用の条件、候補)、`crates/vox-core/src/vocal_alignment_tests.rs`
- Modify: `crates/vox-core/src/job.rs`、`command.rs`、`session.rs`、`lib.rs`、`test_estimator.rs` (止められる計算)、`crates/vox-app/src/status.rs` (ジョブの行)

**Interfaces:**
- Consumes: Task 1 の型と 2 つの関数、`Session::time_map`、`vox_analysis::{onset_envelope, search_alignment, is_worth_moving, ShiftRange, AlignmentSearch}`、`SAMPLE_RATE_RANGE`、`AnalysisFailure`
- Produces:
  ```rust
  JobKind::AlignVocal // file_name はボーカルのトラックの名前

  pub trait VocalAligner {
      fn align(&self, karaoke_pcm: &[f32], sample_rate: u32, note_starts: &[Seconds], voiced_starts: &[Seconds],
               range: ShiftRange, progress: &dyn AnalysisProgress) -> Option<AlignmentSearch>; // キャンセルなら None
  }
  pub vocal_aligner: Option<Arc<dyn VocalAligner + Send + Sync>>, // SessionConfig。 None なら本物

  /// 開始位置だけを変える (手の印は変えない)。 範囲に収め、今と同じなら None
  Command::AlignVocalOffset { track: TrackId, source: SourceHash, offset: FrameOffset }

  impl Session {
      pub fn start_vocal_alignment(&mut self, track: TrackId) -> Option<JobId>; // ユーザーが始める
      pub fn can_start_vocal_alignment(&self, track: TrackId) -> bool;
      pub fn vocal_alignment_percent(&self, track: TrackId) -> Option<u8>;
      /// 今の使うカラオケで試した結果だけを返す
      pub fn vocal_alignment(&self, track: TrackId) -> Option<&VocalAlignment>;
      /// ①-2 に並べる位置 (元の位置、最良、ほかの順)。 結果がないか NotFound なら空
      pub fn vocal_positions(&self, track: TrackId) -> Vec<VocalPosition>;
      /// ステータス表示の結果の行 (トラックごとに 1 つ、出た順)
      pub fn alignment_reports(&self) -> &[AlignmentReport];
  }
  pub struct VocalPosition {
      pub kind: VocalPositionKind, // Original, Best, Other
      pub shift: Seconds,          // 元の位置からの差
      pub offset: FrameOffset,     // 押したときに SetOffset に渡す値
      pub selectable: bool,        // 開始位置補正の限度の中か
      pub current: bool,           // 今の位置か
  }
  pub struct AlignmentReport { pub track: TrackId, pub track_name: String, pub outcome: ReportOutcome }
  pub enum ReportOutcome { Moved { shift: Seconds }, InPlace, NotFound, KeptManual, Failed }
  // ユーザーが始めた探索の失敗だけ
  SessionEvent::VocalAlignmentFailed { track_name: String, failure: AnalysisFailure }
  ```

- [ ] **Step 1: 失敗するテストを書く** (この Task の探索は `start_vocal_alignment` で始める。 境の値は差し込んだ計算で、音からの確かめは本物の計算で)

  | 項目 | 確かめること |
  | --- | --- |
  | R4 | 開始位置だけが変わり、音符・補正・トラックのキー・手の印・補正の記録が同じ。 計算に渡る始まりは、開始位置や長さを動かした音符では動かした後の位置で、無音にした音符とその範囲から始まる有声の区間は入らない。 ボーカルとカラオケの開始位置補正を足し引きした秒になる (値は literal) |
  | R5・R6 | ずれが +0.030・−0.030 秒ちょうどで動き、±0.0299 秒では位置も履歴も変わらず `InPlace`。 `Moved` の量の符号と値。 44100 Hz のボーカルでフレームに丸まる。 本物の計算: 合成の伴奏と 120 ms ずらした合成のボーカルが、±10 ms の中で合う。 テンポが判定できない版でも探索できる |
  | R7 | `NotFound` は位置も履歴も変えず、結果を残す。 300 ms の外にずれたボーカルは合わず、手で近づけてから始めると、その位置が新しい `original` になって動く |
  | R8 | 位置の並び、元の位置から 30 ms 未満の最良とほかを出さないこと、候補 0・1・2 個。 今の位置との差が 0.9 ms なら `current`、1.1 ms なら違う。 カラオケを動かした後の `offset` がカラオケとの関係を保つ。 限度を超える候補は `selectable` が偽。 `SetOffset` で選ぶと手の印が付き、1 回で戻せ、結果の記録は変わらない |
  | R10 | 手の印があっても動き、印は残る。 カラオケがない・カラオケが参照切れ・ボーカルが未解析・そのトラックの探索が動いている、では `can_start` が偽。 ボーカルの参照切れでは始められる。 限度の近くでは範囲が狭まる |
  | R9・R16 の適用 | 探索の間に、ボーカルを動かす・カラオケを動かす・トラックを消す・読み込みを元に戻す・カラオケを替える・プロジェクトを差し替えると、動かず、結果も残らない。 ドラッグの間に終わると、離した後に条件を確かめて適用する (動かしていれば捨てる)。 キャンセルでは何も残らない |
  | R15 | 2 トラックの結果の行が、終わった順に両方残る。 同じトラックの新しい結果は行を置き換える。 ユーザーの編集・元に戻す・やり直す・差し替えで消え、判定・解析・探索の反映と、読み込みの完了では消えない |
  | R17 | カラオケの PCM を読めない・7999 Hz と 384001 Hz・panic で `VocalAlignmentFailed`。 位置も結果も変わらず、結果の行は出ない |
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-core vocal_alignment`
- [ ] **Step 3: 実装する**

  - 入力は、始めるときに UI スレッドで組み立てる (始まりの秒の列、範囲、カラオケの PCM)。 発音の強さはジョブごとに求め、共有しない。 進み具合は発音の強さが 0.99、突き合わせが 0.01
  - ジョブは、始めたときのボーカルの組・開始位置、カラオケの組・開始位置、自動かどうかを持ち、適用のときに今の版と比べる
  - トランザクションの間に終わった結果は、専用の保留に入れ、commit で保留したコマンドを適用した後に処理する。 その間の `vocal_alignment_percent` は 100
  - 結果の行は `Session` が持つ。 消すかどうかはコマンドの種類で決める (`AddTrack`・`ApplyAnalysis`・`ApplyKaraokeAnalysis`・`AlignVocalOffset` は消さない。 ほかのコマンドが版を変えたとき、元に戻す・やり直す、変わった commit、差し替えは消す)
  - 自動の探索の失敗は、`Failed` の行だけを出す (自動で始めるのは Task 3)
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`、`cargo test -p vox-app`
- [ ] **Step 5: Commit** — `feat: 歌い出しの位置を探して動かすジョブを加える (#263)`

---

### Task 3: 自動の探索と待ち (vox-core)

**Files:**
- Modify: `crates/vox-core/src/vocal_alignment.rs`、`session.rs`、`karaoke_analysis_job.rs`
- Test: `crates/vox-core/src/vocal_alignment_flow_tests.rs` (新規)

**Interfaces:**
- Consumes: Task 2 のジョブと適用、`Session::karaoke_analysis_run`、`karaoke_analysis_percent`、`analysis_running`、`Document::analyzed_karaoke`
- Produces: `pub fn vocal_alignment_waiting(&self, track: TrackId) -> bool` (`Session`)

- [ ] **Step 1: 失敗するテストを書く**

  | 項目 | 確かめること |
  | --- | --- |
  | R1・R2 | カラオケ先・ボーカル先 × 判定が先に済む・解析が先に済む の 4 通りで探索が 1 回だけ始まり、最後の位置が同じ。 本物の計算で両方の順を 1 件ずつ |
  | R3 | 手の印あり、補正済み、解析中、解析が失敗、参照切れ、結果あり、手の印と結果の両方、が混ざった所にカラオケを読み込み、トラックごとに design doc の表の「自動の動き」と「ステータス表示」になる。 1 つの探索の失敗がほかを止めない |
  | R9 | 待ちの間に、ボーカルかカラオケを手で動かすと待ちから外れ、動かない |
  | R11 | 自動の移動は判定の反映と別の履歴。 元に戻した後・保存して開き直した後・別のカラオケを読み込んだ後も自動では動かない。 同じファイルを読み込み直したトラックは合わせ直す。 カラオケの読み込みまで元に戻して別のカラオケを読み込むと (同じ `TrackId`・違う `TrackId`)、`vocal_alignment` が `None` で待ちにもならない |
  | R14 | 開いただけでは、ボーカルの解析が自動で動いた後も始まらない。 開いた後にカラオケを初めて読み込むと、結果も手の印もないボーカルを探索する。 開いてからボーカルを加えたとき: 判定済みなら探索する、未判定なら待ちにならず探索しない、`判定する` で両方とも判定できなかった後なら探索する、参照切れなら探索も失敗の出来事もない |
  | R16 | feature doc の R16 の場面を 1 つずつ: 判定のキャンセルと失敗 (未判定・両方できなかった後・判定済み)、判定し直しの間のカラオケの削除とその取り消し、待ちの間のカラオケの削除・読み込みの取り消し・やり直し、解析の失敗とキャンセルの後の解析し直し、解析済みのボーカルの解析し直しのキャンセル、カラオケの差し替え (前の探索が、新しい判定より先に終わる・後に終わる)、ドラッグの間の終わり |
  | 手の印の行 | カラオケの読み込みで始めた判定が最後まで動いたとき、手の印があり、結果のない、解析済みのトラックに `KeptManual`。 ユーザーが始めた判定と、キャンセル・失敗では出ない |
  | 設定 | `auto_analyze: false` では待ちに入らない |
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-core vocal_alignment_flow`
- [ ] **Step 3: 実装する**

  - 待ちは (`TrackId`, `SourceHash`) の集合 1 つだけで持つ。 入れるのは、歌ってみたボーカルの `AddTrack` の後 (そのトラック) と、カラオケの読み込みで自動の判定を始めた後 (その時点のすべての歌ってみたボーカル) だけで、どちらも「待ちでいられる条件」を満たすものに限る
  - 条件の判断は、design doc の番号 (待ち 1〜4、開始 1〜5) と 1 対 1 に対応する述語の関数にする
  - 1 つの関数が「満たさないものを外す → 満たすものを始める」の順で動き、トランザクションの間は何もしない。 呼ぶのは、`apply`・元に戻す・やり直す・commit・ジョブのキャンセル・判定と解析の開始・`poll` の、それぞれの最後。 `poll` の中では、届いた結果をすべて反映した後に 1 回だけ
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`、`cargo test -p vox-app`
- [ ] **Step 5: Commit** — `feat: カラオケとボーカルの解析が済んだら歌い出しを自動で合わせる (#263)`

---

### Task 4: ガイドの ①-2、ステータス表示、メニュー、エラー、文書 (vox-app)

**Files:**
- Modify: `crates/vox-app/src/guide.rs`、`app.rs`、`status.rs`、`messages.rs`、`app/menu.rs`、`app/project_flow.rs`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md`
- Test: `crates/vox-app/src/app_tests/vocal_alignment.rs` (新規)、`app_tests/guide.rs`・`app_tests/analysis.rs` (feature doc の `### 以前の feature からの意図した変更` のとおり)

**Interfaces:**
- Consumes: Task 2・3 の `Session` の関数と型
- Produces:
  ```rust
  /// ①-2 の歌い出しの行。
  pub struct AlignmentRow {
      pub text: String,
      pub button: Option<AlignmentButton>, // Align「歌い出しを合わせる」、Retry「もう一度試す」。 押せるかも持つ
      pub positions: Vec<VocalPosition>,
  }
  pub fn alignment_row(session: &Session, selected: Option<TrackId>) -> Option<AlignmentRow>; // 表の上から順。 None は「出さない」
  // GuideOutput に足す
  pub alignment_requested: bool,
  pub position_choice: Option<FrameOffset>,
  // menu.rs
  CorrectionAction::ReanalyzeVocalPosition(TrackId)
  pub fn alignment_report_text(report: &AlignmentReport) -> String;
  pub fn vocal_alignment_failed_message(track_name: &str, failure: AnalysisFailure) -> String;
  ```

- [ ] **Step 1: 失敗するテストを書く** (計算は差し込む)

  | 項目 | 確かめること |
  | --- | --- |
  | R12 | design doc の ①-2 の表の 15 行すべてで、文・ボタン・候補が決めたとおり。 手の印のあるボーカルと前のカラオケで試したボーカルが、判定の間も後も待ちの文にならない。 元に戻して結果より前の位置に戻ったときの 2 通り。 探索の間は済みの印が番号に戻る |
  | R7・R8 | `もう一度試す` と `歌い出しを合わせる` が探索を始める。 `元の位置`・`120 ms 前`・`90 ms 後ろ` のボタンの並び、選択の見た目、押すと動いて文が変わること、今の位置のボタンでは履歴が増えないこと |
  | R10 | 「解析し直す → 歌い出しの位置」が、表示対象のトラックだけを探索する。 選べない条件のそれぞれで選べない |
  | R15 | 結果の行の 5 つの文 (前・後ろを含む) がジョブの行のすぐ上に並び、次の編集で消える。 ガイドを隠していても出る |
  | R17 | 失敗の 3 つの文が「エラー」ウィンドウに出る。 自動の探索の失敗では、行だけが出る |
  | 入力の途中 | 「詳細」の開始位置の欄に入力したまま候補を押すと、入力した値が先に、別の履歴で確定する |
  | 選べない | 終了の待ちの間と確認のダイアログの間は、ボタンと候補を押しても何も起きない |
  | 幅 | 最も狭い右ペインで、最も長い文が折り返して全文描かれ、候補 4 つが折り返して領域に収まり、①-3 と重ならない |
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app vocal_alignment`
- [ ] **Step 3: 実装する** — 候補は `Command::SetOffset` で動かす (手の印が付く)。 `current` のボタンは何もしない。 文は毎回決め、覚えない
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-app`
- [ ] **Step 5: 文書を直す** — feature doc の `### 文書` に挙げた箇所すべて。 離れた所の古い記述 (「歌い出しの位置」が常に無効、`vocal_alignments` は空、歌い出しの自動補正がまだ使えない、など) を検索して直す。 `docs/tech-spec.md` のワーカープールの使い手の列挙に、テンポとキーの判定と歌い出しの探索を足す
- [ ] **Step 6: Commit** — `feat: 歌い出しの結果と候補をガイドとステータス表示に出す (#263)`
