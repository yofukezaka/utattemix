# カラオケのテンポとキーの自動判定 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** カラオケを読み込んだらテンポとキーを判定して曲に反映し、進み具合と結果をガイドの ①-1 に出す (Issue #262)。

**Architecture:** vox-core に、使うカラオケを判定するジョブを 1 種類足す。 結果は UI スレッドで、既存の `Command::ApplyKaraokeAnalysis` を 1 回適用して反映する。 vox-app は `Session` の読み口から ①-1 の状態を 1 つの enum に決め、文とボタンはその enum だけから作る。

**Tech Stack:** Rust、rayon、egui 0.38、egui_kittest (既存)。 依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f134-karaoke-analysis-job.md` (J1〜J14)。 design doc は `docs/superpowers/specs/2026-12-22-phase3-tempo-key-offset-design.md` の `### 判定の実行と反映` と `### 文言` (①-1、ステータス表示、失敗の表)。

## Global Constraints

- 文言は design doc の `### 文言` を一字も変えない。 `<…>` だけを値に置き換える
- 反映は `Command::ApplyKaraokeAnalysis` の 1 回だけで、1 つの履歴。 `tempo_edit::apply_karaoke_analysis` の規則は変えない
- 自動で始めるのは、カラオケが 1 つもない版にカラオケを加えたときだけ。 `SessionConfig::auto_analyze` に従う。 開く・復旧・再リンク・削除・元に戻す・やり直すでは始めない
- 同じカラオケかどうかは `(TrackId, SourceHash)` の組で決める
- `analyze_tempo`・`analyze_key` は 8000〜384000 Hz の外で panic する。 呼ぶ前に確かめ、失敗として返す
- 失敗とキャンセルでは、ドキュメントを変えない。 「判定できない」は失敗ではない
- テストの期待値は literal で書く。 本物の計算を使うテストの伴奏は `vox_testkit::accompaniment` で、100 BPM を超えるか、ハイハットを 4 分の刻みにする (それ以外は倍の速さと読むことがある)
- 名前は英語、コメントは日本語。 個人のパス、音源のファイル名、曲名を書かない
- 歌い出しの探索 (#263) には手を付けない。 「歌い出しの位置」の項目は無効のまま

## Review Focus

1. カラオケを読み込んだ直後、判定の間に「元に戻す」と別のカラオケの読み込みを続けて行う。 新しいほうだけが判定され、`TrackId` が同じでも前の結果が入らない → J12 (Task 1)
2. 「テンポと拍子」の画面で BPM を入力している間に判定が終わる。 打った文字は消えず、確定すると手の値になる → Task 2 のテスト
3. 参照切れのカラオケ、終了の待ちの間、確認のダイアログの間の `判定する`。 選べず、押しても始まらない → Task 2 のテスト
4. 最も狭い右ペイン。 ①-1 の長い文が折り返して全文読め、`判定する` と ①-2 が重ならない → Task 2 のテスト
5. 音の長さが 0 か数秒しかないカラオケ、無音のカラオケ。 アプリは落ちず、「判定できませんでした」の文になる → Task 1 のテスト (本物の計算)

---

### Task 1: 判定のジョブと反映 (vox-core)

**Files:**
- Create: `crates/vox-core/src/karaoke_analysis_job.rs`、`crates/vox-core/src/karaoke_analysis_tests.rs`
- Modify: `crates/vox-core/src/job.rs` (`JobKind`)、`session.rs`、`lib.rs`、`crates/vox-app/src/status.rs` (新しい種類の行)

**Interfaces:**
- Consumes: `vox_analysis::{analyze_tempo, analyze_key, TempoAnalysis, KeyAnalysis, AnalysisProgress}`、`analyze_job::{to_mono, JobProgress, SAMPLE_RATE_RANGE, AnalysisFailure}`、`Command::ApplyKaraokeAnalysis`、`Document::{used_karaoke, analyzed_karaoke}`、`JobHost::{any_active_of, active_percent_of, cancel_matching}`
- Produces:
  ```rust
  // job.rs。 file_name はカラオケのトラックの名前 (ジョブを始めた時点)
  JobKind::AnalyzeKaraoke

  /// 判定の計算。 テストは、止める・決めた結果を返す実装を差し込む。
  pub trait KaraokeAnalyzer {
      /// モノラルの PCM から判定する。 キャンセルなら None。
      fn analyze(&self, pcm: &[f32], sample_rate: u32,
                 tempo_progress: &dyn AnalysisProgress, key_progress: &dyn AnalysisProgress)
          -> Option<(TempoAnalysis, KeyAnalysis)>;
  }
  // SessionConfig に足す。 None なら本物の計算 (analyze_tempo の後に analyze_key)
  pub karaoke_analyzer: Option<Arc<dyn KaraokeAnalyzer + Send + Sync>>,

  /// この起動で最後まで動いた判定の結果。
  pub enum KaraokeAnalysisRun { Detected, Undetectable } // どちらか一方でも判定できたら Detected

  impl Session {
      /// 使うカラオケの判定を始める。 ない、参照切れ、使うカラオケの判定が動いている、なら None。
      pub fn start_karaoke_analysis(&mut self) -> Option<JobId>;
      pub fn can_start_karaoke_analysis(&self) -> bool;
      /// 使うカラオケの判定の進捗。 動いていない (キャンセルの要求の後を含む) なら None。
      pub fn karaoke_analysis_percent(&self) -> Option<u8>;
      /// 使うカラオケの、この起動で最後まで動いた判定。
      pub fn karaoke_analysis_run(&self) -> Option<KaraokeAnalysisRun>;
  }
  // 原因は、ボーカルの解析と同じ 3 つなので AnalysisFailure を使う
  SessionEvent::KaraokeAnalysisFailed { track_name: String, failure: AnalysisFailure }
  ```
  「判定済みか」は `document.analyzed_karaoke() == document.used_karaoke().map(|t| t.id)` で読む (使うカラオケがあるとき)

- [ ] **Step 1: 失敗するテストを書く** (`karaoke_analysis_tests.rs`。 状態の場面は差し込んだ計算で、音からの判定は本物の計算で確かめる)

  | 項目 | 確かめること |
  | --- | --- |
  | J1 | 本物の計算: 120 BPM・決まった調の伴奏を読み込むと `AnalyzeKaraoke` のジョブが 1 つ始まり、終わると判定値の BPM が 120 ± 0.5、キーの 1 位がその調。 途中でキャンセルするとドキュメントも履歴も変わらず、`karaoke_analysis_run` は `None`。 `auto_analyze: false` では始まらない |
  | J2 | 動いている間、`karaoke_analysis_percent` と `jobs()` の行の値が同じ。 差し込んだ計算が割合を報告する前は 0、終わる直前まで 99 以下。 動いている間に別の編集を適用でき、再生を始められる |
  | J3 | 1 つ目の判定の後に 2 つ目のカラオケを読み込んでも始まらない。 1 つ目を消しても判定値が残り、始まらない |
  | J4 | 1 つ目を消した後に `start_karaoke_analysis` を呼ぶと 2 つ目を判定する。 すべて消した後に読み込むと自動で始まる |
  | J5 | 反映は履歴 +1 で、「元に戻す」1 回でテンポ・キー・`analyzed_karaoke` が一緒に戻る。 同じ結果のやり直しで履歴は増えず、`karaoke_analysis_run` は `Detected`。 消して同じファイルを読み込み直すと、値が同じでも履歴 +1 |
  | J6 | テンポとキーの手の値がある間に反映しても有効な値は同じで、`ResetTempo`・`ResetKey` で新しい判定値になる。 判定の間に手の値を入れても残る |
  | J7 | 判定の反映で、音符、補正の値、補正の記録、トラックのキーが変わらない |
  | J8 | テンポだけ・キーだけ判定できると、そのほうだけが入る (`Detected`)。 両方できず前の値がなければ履歴は増えず `Undetectable`。 前のカラオケの判定値があれば履歴 +1 で消え、`analyzed_karaoke` が新しいカラオケになる。 手の値は残る。 どれも `KaraokeAnalysisFailed` を出さない |
  | J10・J11 | カラオケがない・参照切れ・動いている間は `can_start_karaoke_analysis` が偽で、始めても `None`。 判定していないプロジェクトを開く・復旧する・再リンクする、では始まらず、その後に手で始められる |
  | J12 | 判定の間に、カラオケを消す・読み込みを元に戻す・プロジェクトを差し替えると結果が入らず、`karaoke_analysis_run` も `None`。 元に戻してから別のファイルを読み込むと、同じ `TrackId` でも新しい判定が始まり、前のジョブはキャンセルされ、新しい結果だけが入る。 2 つ目を判定している間に 1 つ目の削除を元に戻すと、結果が入らない。 トランザクションの間に終わると、commit の後に別の履歴として入る |
  | J13 | 7999 Hz と 384001 Hz は `UnsupportedSampleRate`、8000 Hz と 384000 Hz は失敗しない。 PCM を読めない → `SourceUnreadable`、計算の panic とスレッドの作成の失敗 → `Internal`。 どれもドキュメントと履歴が変わらず、`karaoke_analysis_run` は `None` |
  | 覚えの消し方 | 判定が終わった後にやり直しを始めると、終わるまで `karaoke_analysis_run` が `None`。 プロジェクトの差し替えでも `None` |
  | 短い音 | 本物の計算で、2 秒の音と 30 秒の無音が `Undetectable` になる |
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-core karaoke_analysis`
- [ ] **Step 3: 実装する**

  - ジョブの形は `AnalyzeJob` に合わせる (確かめる順は、PCM、サンプルレート、プール、キャンセル)。 計算はプールの中で動かす。 失敗の知らせは、始めたときのカラオケの組が今の版にあるときだけ出す
  - 始めるとき: 始められることを確かめてから、ほかの `AnalyzeKaraoke` のジョブをすべてキャンセルし、その組の覚えを消す
  - 完了したとき: 最後に commit した版の使うカラオケが同じ組でなければ、何もしない。 同じなら、覚えてから `Session::apply` で反映する (トランザクションの間は、既存の保留に任せる)
  - 自動の開始は `apply_now` の `AddTrack` の所 (加える前の版にカラオケがなく、役割がカラオケ)
  - 覚えは `(TrackId, SourceHash)` ごとに持ち、`install` で空にする。 `install` のジョブのキャンセルに新しい種類が入ることを確かめる
  - 進み具合の重みは、release ビルドで約 4 分の伴奏の `analyze_tempo` と `analyze_key` の時間を測った比を 0.05 の単位に丸めて決め、測った値を `docs/thoughts/2026-12-25-f134-plan-decisions.md` に足す
  - ステータス表示の行は `テンポとキーを判定しています: <トラック名> <進捗>%`。 `status.rs` のテストも足す
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`、`cargo test -p vox-app`。 自動の判定が増えたことで落ちる既存のテストがあれば、期待を変える前に理由を報告に書く
- [ ] **Step 5: Commit** — `feat: カラオケのテンポとキーを判定するジョブを加える (#262)`

---

### Task 2: ガイドの ①-1、メニュー、エラー、文書 (vox-app)

**Files:**
- Modify: `crates/vox-app/src/guide.rs`、`app.rs`、`app/menu.rs`、`app/project_flow.rs`、`messages.rs`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md`
- Test: `crates/vox-app/src/app_tests/karaoke_analysis.rs` (新規)、`app_tests/guide.rs`・`app_tests/analysis.rs` (feature doc の `### 以前の feature からの意図した変更` のとおり)

**Interfaces:**
- Consumes: Task 1 の `Session` の 4 つの関数、`KaraokeAnalysisRun`、`SessionConfig::karaoke_analyzer`、`SessionEvent::KaraokeAnalysisFailed`。 `toolbar::format_bpm_value`
- Produces:
  ```rust
  /// ① の手順 1 の状態。
  pub enum KaraokeStep {
      NoKaraoke,
      Analyzing { percent: u8 },
      /// 「まだ判定していません」+ `判定する`
      NotAnalyzed { can_start: bool },
      /// 結果。 文を上から並べる (両方に有効な値があれば 1 行、なければ 2 行)
      Result { lines: Vec<String> },
  }
  pub fn karaoke_step(session: &Session) -> KaraokeStep; // design doc の表の上から順に決める
  pub fn karaoke_analysis_failed_message(track_name: &str, failure: AnalysisFailure) -> String;
  // GuideView の karaoke_done: bool を karaoke: KaraokeStep に替え、GuideOutput に足す
  pub karaoke_analysis_requested: bool,
  // menu.rs
  CorrectionAction::ReanalyzeTempoAndKey
  ```

- [ ] **Step 1: 失敗するテストを書く** (計算は差し込む)

  | 項目 | 確かめること |
  | --- | --- |
  | J2 | 判定の間、①-1 に `テンポとキーを判定しています… 42%`、ステータス表示に `テンポとキーを判定しています: <名前> 42%`。 済みの印が番号に戻り、終わる・キャンセルする・失敗すると済みに戻る |
  | J5 | 反映で `テンポ 114 BPM（推定）、キー E major（推定）`。 ツールバーは `114 BPM 推定` と `E major 推定` で、キーの一覧に 3 つの候補が出る。 元に戻すと `テンポとキーは、まだ判定していません` + `判定する` |
  | J7 | 先に補正をかけて判定で有効なキーが変わると、今の知らせが出る。 自分のキーを持つトラックだけを補正したとき、有効なキーが変わらないとき (手で選んだキー) は出ない |
  | J8 | テンポだけ・キーだけ・両方の判定できない場面で、2 行の文が決めたとおり。 「エラー」ウィンドウは出ない。 その後に「テンポと拍子」の画面で BPM を入れると、テンポの行が `テンポ 120 BPM` になる。 前のカラオケの判定値を消す反映の後も同じ文で、保存して開き直しても同じ。 元に戻すと「まだ判定していません」 |
  | J9 | design doc の表のすべての行。 手の値は `テンポ 114 BPM、キー E major`、手の「キーなし」は `キー キーなし`、区切り 2 つは `テンポ 114〜126 BPM（推定）`、手の値なら `テンポ 114〜126 BPM`、表示が同じになる 114.001 と 114.002 は `テンポ 114 BPM（推定）` |
  | J10 | 「解析し直す → テンポとキー」が選べ、押すと判定が始まる。 カラオケがない・参照切れ・判定の間は選べない |
  | J13 | 3 つの原因の文が「エラー」ウィンドウに、決めたとおりに出る |
  | 入力の途中 | 「テンポと拍子」の BPM の欄に `120` と打っている間に判定が終わっても、文字が残り、Enter で手の値 120 になる |
  | 選べない | 参照切れでは `判定する` が無効。 終了の待ちの間と確認のダイアログの間は、押しても始まらない |
  | 幅 | 右ペインが最も狭いとき、最も長い文が折り返して全文描かれ、`判定する` が領域に収まり、①-2 の題と重ならない |
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app karaoke_analysis`
- [ ] **Step 3: 実装する**

  - `NotAnalyzed` にするのは、使うカラオケが判定済みでなく、「`karaoke_analysis_run` が `Undetectable` で、判定値がどちらもない」でもないとき。 判定済みのときは、前の表の 4・5 行目に従う
  - 文は `読み込む…` の行の下に、今の案内の文と同じ左端・折り返しで置く。 `判定する` は文の下に独立した行で置く (`theme::with_roomy_buttons`)
  - 済みの印は、カラオケがあり、判定が動いていないとき
  - `判定する` とメニューは、同じ `Session::start_karaoke_analysis` を呼ぶ
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-app`
- [ ] **Step 5: 文書を直す** — feature doc の `### 文書` に挙げた 4 つのファイルの箇所すべて。 離れた所の古い記述 (判定が「まだ使えない」、`ApplyKaraokeAnalysis` を実行する画面がない、「テンポとキー」が常に無効、など) を検索して直す
- [ ] **Step 6: Commit** — `feat: 判定の進み具合と結果をガイドに出し、解析し直せるようにする (#262)`
