# お手本の解析のジョブと保存 (#492、f228) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** オリジナルボーカルを読み込むか、未解析のまま開くと、自動で音符に分け、プロジェクトに保存する。

**Architecture:** 今の解析のジョブ (`AnalyzeJob`) の相手を「トラック、音源、役割」の 3 つにし、役割で計算を選ぶ。 保存形式は版 11 に上げ、オリジナルボーカルの `analysis` を許す。 vox-app は「解析」メニューの項目、押せない理由、失敗の文だけを足す。

**Tech Stack:** Rust、egui。 依存は足さない

**Spec:** [f228](../specs/2026-12-29-f228-reference-analysis-job.md)、[design doc](../specs/2026-12-29-reference-vocal-analysis-design.md)、Issue #492。 食い違えば f228 と design doc を優先し、報告する。

## Global Constraints

- 画面の文は f228 の literal のまま使う。 テストの期待値は literal で書き、対象のクレートの本番コードの関数や定数で計算しない。 境界は両側の値で確かめる
- 歌ってみたボーカルの解析の結果、進み具合、文は変えない。 お手本の音符はまとめない
- `analyze_reference_vocal` にはチャンネル交互の PCM のまま渡し (`to_mono` を通さない)、`pool.install` の中で呼ぶ。 サンプルレートの範囲外は、呼ぶ前に今の確かめで弾く
- 同期は `GatedEstimator` などの止める口と `poll` で取り、時間では待たない。 本物の分離、モデル、通信は使わない
- 分離の結果からの自動の開始、②-1 の表示、分離で作った音源の参照切れの文、音符を直す操作は作らない (f229 以降)
- 無関係な整形や移動をしない。 コメントは周りと同じ日本語で短く書く。 識別子は英語
- コミットは `<種別>: <要約> (#492)`。 帰属行は自分のセッションの指定に従う。 プッシュしない
- 作業は worktree の中だけ。 ほかの worktree、ブランチ、プロセスに触れない。 曲名、人の名前、個人のパスを書かない
- ほかのセッションもビルドしているので、重い `cargo` を同時に 2 つ走らせない。 途中は対象のテストだけを動かし、`cargo test --workspace` はタスクの最後に 1 回とする

## Review Focus

- オリジナルボーカルを消して「元に戻す」と、同じ識別子が別の役割に使われる: 結果はほかの役割のトラックに入らない (Task 2)
- 同じファイルを歌ってみたボーカルとオリジナルボーカルの両方に読み込む: 2 つの解析が別に動き、それぞれの手法の結果が入る (Task 2)
- 壊れた版 10 以下のファイルのオリジナルボーカルに `analysis` がある: 「開けない」になり、落ちない (Task 1)
- 解析結果のファイルが欠けている: 未解析として開き、オリジナルボーカルも自動で解析し直す (Task 2)
- 歌ってみたボーカルを選んだまま `お手本の音符を解析し直す` を選ぶ: 使うお手本が対象になり、歌ってみたボーカルは解析されない (Task 3)

## 実装計画で決めること (Issue と f228) への答え

| 項目 | 決定 |
| --- | --- |
| 相手の照合に役割を入れる方法 | `analyze_job.rs` に `AnalysisSubject { track: TrackId, source: SourceHash, role: TrackRole }` (`Copy`、`Eq`、`Hash`) を作る。 `AnalyzeJob::pair` を `subject()` に、`Session::cover_vocal_pair` を `analysis_subject(track) -> Option<AnalysisSubject>` に替える。 `analysis_subject` は、役割が解析結果を持てない (`TrackRole::holds_analysis` が偽) なら `None` |
| 解析結果を持てる役割 | vox-model に `TrackRole::holds_analysis(self) -> bool`。 すべての役割を並べた `match` で、`CoverVocal` と `OriginalVocal` だけ真 |
| 進み具合の段階 | 歌ってみたボーカルは今の `[0.99, 0.01]`。 お手本は 1 段 `[1.0]` |
| ピッチマーク | `AnalyzeOutput::Analyzed { output, marks: Option<Vec<SourceFrame>> }`。 お手本は `None` で、保持の場所に加えない |
| `used_reference_vocal` | `crates/vox-core/src/reference_vocal.rs` の `pub fn used_reference_vocal<'d>(document: &'d Document, registry: &SourceRegistry) -> Option<&'d Track>`。 `lib.rs` から公開する。 登録のない音源は、`has_prepared_original_vocal` と同じく印なしとみなす。 一覧は同じ役割をドキュメントの順に並べるので、ドキュメントの順で先頭を選ぶ |
| 推定器の渡し方 | 今の `SessionConfig::analysis_estimator` を、両方の役割で使う |
| 版 11 の移行関数 | `crates/vox-io/src/project.rs` の `migrate_project_v10_to_v11` と `migrate_history_v10_to_v11` (どちらも恒等)。 `Migrations::default` の末尾に足す |
| `track_from_json` での判定 | `project_format.rs` に `const REFERENCE_ANALYSIS_VERSION: u32 = 11;` と `fn may_hold_analysis(role: TrackRole, file_version: u32) -> bool` を作る。 `CoverVocal` は常に真、`OriginalVocal` は `file_version >= 11`、ほかは偽。 今の `role == TrackRole::CoverVocal` の条件を替える |
| 失敗の出来事 | `SessionEvent::AnalysisFailed { role, track_name, failure }`。 文は `analysis_failed_message(role, &track_name, failure)` |
| メニューの操作 | `AnalysisAction::ReanalyzeReference(TrackId)` |
| 差し替えのキャンセル | `Session::install` は、すでに `JobKind::Analyze` をすべてやめる。 変えずに、オリジナルボーカルでもやめることをテストで固定する |

### 直すテスト

| 場所 | 変え方 |
| --- | --- |
| `vox-io/src/project_tests.rs` の `invalid_analysis_cases` | 例の名前を `解析結果を持てない役割 (カラオケ音源) の解析結果` にする |
| 同じファイル、`vox-core` の `autosave_tests.rs`・`project_tests.rs`・`recovery_tests.rs`・`recent_projects_session_tests.rs`・`pitch_marks_tests.rs`、`vox-app` の `app_tests/project.rs`・`app_tests/autosave.rs` | 今の版の期待 10 を 11 に、「新しい版」の例 11 を 12 に替える。 版 10 のファイルを読む例は 10 のまま残す |
| `vox-core/src/analysis_job_tests.rs` の `start_analysis_refuses_...` | 始めない役割の例をカラオケ、オリジナル音源、オリジナルカラオケにする |
| `vox-app` の `app_tests/analysis.rs` の `ITEMS`・`expected_items`、`app_tests/menu.rs` | 新しい項目を足す |
| `vox-app` の `app_tests/guide.rs`・`app_tests/vocal_separation.rs`、`vox-core` の `separation_job_tests.rs` など、オリジナルボーカルを読み込むか開くもの | 解析が始まって期待が変わったものだけ、自動の開始を切るか終わりを待つ。 期待値を弱めない |

---

### Task 1: 保存形式の版 11

**Files:**
- Modify: `crates/vox-model/src/track.rs`、`crates/vox-model/src/analysis.rs` (`VocalAnalysis` の doc コメントを「歌ってみたボーカルとオリジナルボーカルのトラックが持つ解析結果」に)
- Modify: `crates/vox-io/src/project.rs`、`crates/vox-io/src/project_format.rs`
- Test: `crates/vox-io/src/project_tests.rs`、`crates/vox-model/src/track.rs` の中、上の表の版の番号のテスト

**Interfaces:**
- Produces: `TrackRole::holds_analysis(self) -> bool`。 `Migrations::default().current_version() == 11`

- [ ] **Step 1: テストを書く**
  - `only_vocal_tracks_hold_an_analysis`: 5 つの役割で `holds_analysis` が、カラオケ `false`、オリジナル音源 `false`、オリジナルボーカル `true`、オリジナルカラオケ `false`、歌ってみたボーカル `true`
  - `t10_the_current_version_is_11`: `Migrations::default().current_version()` が 11
  - `t10_an_original_vocal_analysis_is_valid_from_version_11`: 同じ中身で、`project.json` と `history.bin` のそれぞれについて次を確かめる

    | ファイルの版 | 役割 | `project.json` | `history.bin` だけが当たるとき |
    | --- | --- | --- | --- |
    | 10 | オリジナルボーカル | `OpenError::CannotOpen` | `history: None` |
    | 11 | オリジナルボーカル | 開ける。 音符が元と同じ | 開ける |
    | 11 | カラオケ、オリジナル音源、オリジナルカラオケ | `CannotOpen` | `history: None` |
    | 10、11 | 歌ってみたボーカル | 開ける | 開ける |
    | 12 | (問わない) | `NewerVersion` | — |

    `history.bin` だけの行は、オリジナルボーカルの解析結果を現在でない版にだけ持たせて作る
  - `t10_version_10_files_open_unchanged`: 版 10 の形のプロジェクト (5 つの役割、`generated` のある音源とない音源、版が 2 つの履歴) を開くと、ドキュメント、音源、履歴が書いたものと等しい。 版 1〜9 は今あるテストが通ることで確かめる
  - `t11_edited_reference_notes_round_trip`: オリジナルボーカルの音符 1 の `center.manual` が 6100.0、音符 2 の `muted` が真、音符 3 は手つかずの解析結果を書いて読むと、3 つとも同じ値で、`has_manual_edit` が順に `true`、`true`、`false`
  - 今の不正の例 (`invalid_analysis_cases`) の全部を、オリジナルボーカル・版 11 でも「開けない」になることとして 1 つのテストで回す (役割を替える例は除く)
- [ ] **Step 2: `cargo test -p vox-io -p vox-model` で、新しいテストが期待どおりに失敗することを見る**
- [ ] **Step 3: 上の決定の表のとおりに実装する。** `Migrations` と `track_from_json` の doc コメントに、版 10 → 11 は中身を変えないことと、版で許す役割が違うことを書く
- [ ] **Step 4: 上の「直すテスト」の版の番号を直し、`cargo test --workspace` が通ることを見る。** `cargo fmt --all` と `cargo clippy --workspace --all-targets -- -D warnings` も通す
- [ ] **Step 5: コミットする** (`feat: 保存形式を版 11 にし、オリジナルボーカルの解析結果を保存できるようにする (#492)`)

### Task 2: 解析のジョブと使うお手本

**Files:**
- Create: `crates/vox-core/src/reference_vocal.rs`、`crates/vox-core/src/reference_analysis_tests.rs` (`lib.rs` に今のテストのモジュールと同じ形で足す)
- Modify: `crates/vox-core/src/analyze_job.rs`、`crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`
- Modify: `crates/vox-app/src/messages.rs`、`crates/vox-app/src/app/project_flow.rs` (出来事に役割が付くことと文)

**Interfaces:**
- Consumes: Task 1 の `TrackRole::holds_analysis`
- Produces: `vox_core::used_reference_vocal`、`SessionEvent::AnalysisFailed { role: TrackRole, track_name: String, failure: AnalysisFailure }`、`analysis_failed_message(role: TrackRole, track_name: &str, failure: AnalysisFailure) -> String`。 `start_analysis`・`can_start_analysis`・`analysis_running`・`analysis_percent` がオリジナルボーカルでも働く

**変える所:**

- `AnalyzeJob::new` に役割を足す。 `run` は、役割が `OriginalVocal` なら `analyze_reference_vocal(pcm.samples(), self.channels, sample_rate, estimator, &JobProgress { ctx, stage: 0 })`、`CoverVocal` なら今の計算
- `complete_analysis(subject, output, marks: Option<..>)` と `analysis_failed(subject, ..)` は、`analysis_subject(subject.track) == Some(subject)` のときだけ反映する
- `cancel_unreachable_analyses` は、解析結果を持てる役割のすべてのトラックの相手を残す
- `auto_analyze_tracks` と `analysis_target` の条件を `holds_analysis` にする
- `apply_now` は、加えた役割が `holds_analysis` なら `auto_analyze_tracks` を呼び、始めたら `cancel_unreachable_analyses` を呼ぶ。 歌い出しの探索の待ちと `vocal_alignments.remove_track` は、歌ってみたボーカルだけのままとする
- `start_missing_pitch_marks` は、歌ってみたボーカルのトラックの組だけを集める
- 「歌ってみたボーカル」と書いた doc コメントのうち、対象が広がったものを直す
- 失敗の文 (`OriginalVocal`):
  - 読めない: `「<トラック名>」の音符を解析できませんでした。音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「お手本の音符を解析し直す」でやり直してください。`
  - サンプルレート: 今の文
  - それ以外: `「<トラック名>」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「お手本の音符を解析し直す」でやり直してください。`

- [ ] **Step 1: テストを書く** (`reference_analysis_tests.rs`。 `analysis_job_tests.rs` の補助を使い回す。 名前は `t<番号>_...`)
  - **T1**: オリジナルボーカルだけを読み込むと `JobKind::Analyze` の行が出て、放すと音符が 1 つ以上入る。 履歴は 2。 オリジナル音源とオリジナルカラオケでは行が出ず、推定器も動かない。 2 本読み込むと 2 本とも入る。 左右の違うステレオのオリジナルボーカルでは、フレームの値の `method_version` が 1,000,001 で、値と音符の範囲が `vox_analysis::analyze_reference_vocal` を直に呼んだ結果と同じ。 同じファイルの歌ってみたボーカルは `analyze_vocal` にモノラルを渡した結果と同じで、手法の版は今の値 (literal)。 同じファイルを両方の役割に読み込んでも、それぞれそうなる
  - **T1 の範囲外のレート**: 7,999 Hz は `UnsupportedSampleRate { sample_rate: 7999 }` で失敗し、8,000 Hz は成功する (`run_failing_job` と同じ作りで、役割はオリジナルボーカル)
  - **T2**: 自動の解析を切ったセッションで未解析のまま保存したプロジェクトを、開く、復旧する、参照切れを再リンクする、のそれぞれで始まる。 解析済みは始まらず、参照切れは再リンクまで始まらない。 `undo` と `redo` では始まらない (解析を取り消した後と、トラックの追加を取り消してやり直した後)。 解析結果のファイルを消したプロジェクトを開くと、始まる
  - **T3**: 進み具合が減らず、止めている間は 99 以下、結果を受け取ると行が消える。 止めている間に、音量の変更、再生、保存、別の読み込み、書き出しが終わる。 キャンセルすると、ドキュメントと履歴が同じで、出来事が空で、`can_start_analysis` が真に戻り、もう一度始めると結果が入る
  - **T4**: `undo` 1 回で解析結果だけが消えてトラックは残り、もう 1 回でトラックが消える。 トランザクションの間に終わった結果は、確定の前は入らず、確定の後に別の 1 つの履歴で入る。 トラックを消す、新規プロジェクトに差し替える、のどちらでも入らない (差し替えでは `active_analyses_for_test` が空になる)。 自動の解析を切り、オリジナルボーカルの解析を止めたまま `undo` し、同じファイルを歌ってみたボーカルとして読み込んで (識別子も音源も同じ) から放すと、歌ってみたボーカルは未解析のまま。 `analysis_running` もその歌ってみたボーカルでは偽。 失敗のときも出来事が出ない。 自動の解析を入れ、オリジナルボーカルの解析の途中で歌ってみたボーカルを読み込むと、2 つとも動き、2 つとも入る。 オリジナルボーカルの読み込みを取り消してから別のオリジナルボーカルを読み込むと、前の解析がやめられる
  - **T7 (core)**: 手で直した音符 (`center.manual`、`muted`、`timing.manual`) を含む解析結果を持つオリジナルボーカルについて、次を、解析結果がないときと比べて同じか literal で確かめる。 再生の出力が元の音とビット単位で同じ、書き出しの音も同じ、`pitch_correction_counts` が全部 0、`Command::SetNoteCenters`・`SplitNote`・`ApplyPitchCorrection` が何も変えない、歌い出しの探索を始められない、使うテンポとキーが同じ。 解析の後、開いた後、再リンクの後のどれでも `JobKind::PitchMarks` のジョブが始まらず、保持の場所にピッチマークがない。 歌ってみたボーカルでは、ピッチマークのないプロジェクトを開くと今までどおり始まる
  - **T8** (`reference_vocal.rs` の中): 0 本で `None`、1 本でそれ。 [分離, 用意] で用意、[用意 A, 用意 B] で A、[分離 A, 分離 B] で A。 オリジナル音源とオリジナルカラオケは選ばれない。 使う 1 本のミュート、非表示、参照切れ、未解析では替わらない。 [用意 A, 用意 B] の A の音源に後から印を付けると B に替わる。 印は登録の音源に直に付ける
  - **T9**: 解析済みを保存して開き直すと、`analysis` と、フレームの値が元と等しく、解析のジョブが始まらない。 自動保存からの復旧でも同じ。 開き直した後の `undo` で未解析の版に戻り、`redo` で同じ値に戻る
  - **T11**: 3 つのフレーズ以上になる歌声を解析し、真ん中のフレーズの音符 1 つの `center.manual` を直し (別の例では `muted` を真に)、保存して開き直しても同じ。 解析し直すと、そのフレーズの範囲と値が残り、前後のフレーズの音符は新しい識別子になる。 残すフレーズの始まりの直前と終わりの直後の音符が、重ならずに入ることも確かめる
  - `messages.rs`: 2 つの役割 × 3 つの原因の 6 つの文を literal で確かめる
- [ ] **Step 2: スタブか変異で、新しいテストが正しい理由で失敗することを見る**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 期待が変わったほかのテストを、上の表の決まりで直す。 `cargo test --workspace`、`cargo fmt --all`、clippy を通す**
- [ ] **Step 5: コミットする** (`feat: オリジナルボーカルを自動で音符に分ける (#492)`)

### Task 3: 「解析」メニューと押せない理由

**Files:**
- Modify: `crates/vox-app/src/availability.rs`、`crates/vox-app/src/app/availability.rs`、`crates/vox-app/src/app/menu.rs`
- Create: `crates/vox-app/src/app_tests/reference_analysis.rs` (`app_tests.rs` に足す)
- Test: `crates/vox-app/src/app_tests/analysis.rs`、`crates/vox-app/src/app_tests/menu.rs`

**Interfaces:**
- Consumes: Task 2 の `used_reference_vocal`、`Session::can_start_analysis`、`VoxApp::separation_supported()`、`Fixture::with_gate`、`vocal_separation.rs` の `Setup` (`windows_10(19044)` で対応しない Windows)
- Produces: `VoxApp::reference_target(&self) -> Option<&Track>`、`VoxApp::reanalyze_reference_availability(&self) -> Availability` (f229 が ②-1 で使う)

**変える所:**

- 定数: `NO_SEPARATED_VOCAL = "ボーカルを分離すると使えます"`、`NO_ORIGINAL_OR_VOCAL = "オリジナル音源かオリジナルボーカルを読み込むと使えます"`、`NO_ORIGINAL_VOCAL = "オリジナルボーカルを読み込むと使えます"`
- `reference_target` は最後に確定した版で見て、選んでいるトラックがオリジナルボーカルならそれ、そうでなければ `used_reference_vocal`
- 理由の順: 対象なし (対応しない Windows なら `NO_ORIGINAL_VOCAL`、オリジナル音源があれば `NO_SEPARATED_VOCAL`、なければ `NO_ORIGINAL_OR_VOCAL`)、参照切れ (`SOURCE_MISSING`)、解析中 (`ANALYZING`)
- 項目 `お手本の音符を解析し直す` を `ボーカルを分離し直す` のすぐ下に置く。 `run_menu_outcome` の `closing` の確かめは今のまま通す

- [ ] **Step 1: テストを書く**
  - **T5**: 項目の並びが上から `テンポとキーを解析し直す`、`歌い出しの位置を解析し直す`、`音符を解析し直す`、`ボーカルを分離し直す`、`お手本の音符を解析し直す`。 オリジナルボーカル 2 本 (A が上) で、何も選ばないか歌ってみたボーカルを選ぶと A、B を選ぶと B だけの解析が始まる。 歌ってみたボーカルの解析は始まらない。 未解析でも解析済みでも選べ、解析済みでやり直すと履歴が 1 つ増える。 `run_menu_analysis_for_test` に `closing: true` を渡すと始まらず、`false` なら始まる
  - **T6**: ホバーの文を literal で確かめる。 何もない → `オリジナル音源かオリジナルボーカルを読み込むと使えます`、オリジナル音源だけ → `ボーカルを分離すると使えます`、対応しない Windows (ビルド 19044) では両方とも `オリジナルボーカルを読み込むと使えます`、19045 では上の 2 つの文。 対応しない Windows でもオリジナルボーカルがあれば選べる。 参照切れ → 今の参照切れの文、解析中 → `音符に分け終わると使えます`。 推定器を panic させると、「エラー」ウィンドウに「それ以外」の文が `お手本の音符を解析し直す` の名前で出て、前の音符が残る。 歌ってみたボーカルでは今の文のまま
  - **T3 (画面)**: 止めている間のステータス表示の行が `解析しています: <名前> <n>%` で、`キャンセル` を押すと行が消え、「エラー」が出ない
  - **T7 (画面)**: 解析済みのオリジナルボーカルを選んでも、ボーカル編集の対象は歌ってみたボーカルのままで (いなければなし)、半透明の音符が増えない。 ①-2 の音符数、「ボーカルを自動補正」と「音符を解析し直す」の押せる条件と理由が、オリジナルボーカルの解析の有無で変わらない
- [ ] **Step 2: 失敗を見る**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 並びを固定しているテストを直し、`cargo test --workspace`、`cargo fmt --all`、clippy を通す**
- [ ] **Step 5: コミットする** (`feat: 「解析」メニューにお手本の音符の解析し直しを足す (#492)`)

### Task 4: 文書と ADR

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/design-system.md`、`docs/adr/README.md` (一覧があれば)
- Create: `docs/adr/0066-reference-analysis-storage.md` (番号はマージの直前に、origin/main、未マージの PR、ほかのブランチと重ならないかを確かめる)

design doc の `### 文書の更新` の f228 の欄にある項目を、行番号でなく内容で探して直す。 書く内容は実装したコードを読んで合わせる。

- [ ] **Step 1: `docs/spec.md`**: 「解析」の並び、閉じる処理の最中、解析し直す項目の数、押せない理由 (3 つの文と、対応しない Windows の扱い)、自動の解析の対象と始まり方、`お手本の音符を解析し直す` の対象と条件 (「その解析ができるようになったときに加える」の行を置き換える)、保存の内容、失敗の文。 分離で加わったトラックの解析は、分離の直後には始まらず、開き直すかメニューから始まることも、今の動きとして書く (f229 で変わる)
- [ ] **Step 2: `docs/tech-spec.md`**: 解析結果を持つ役割、使うお手本、解析の対象の役割と計算の違い、ジョブの相手 (3 つ)、進み具合の段、自動の開始、ピッチマークを求めないことと対象を歌ってみたボーカルに限ること、版 11 (版 10 の節の後)
- [ ] **Step 3: `docs/glossary.md`**: `トラックの解析結果`、解析のジョブ、失敗の通知、解析し直すを直し、`お手本` と `使うお手本` (`used_reference_vocal`) を足す
- [ ] **Step 4: `docs/design-system.md`**: 押せない理由の順に、オリジナルボーカルがないことを足す
- [ ] **Step 5: ADR**: `docs/adr/README.md` のテンプレートで、解析結果を持てる役割を増やした理由 (同じ型と操作を使い回せる) と、版を上げた理由 (前の版のアプリが「開けない」でなく「新しい版」と伝えられる)、採らなかった案を書く
- [ ] **Step 6: `pwsh scripts/check-adr.ps1` を通し、`git grep` で「歌ってみたボーカルだけ」「版 10」の古い記述が残っていないかを確かめ、コミットする** (`docs: お手本の解析のジョブと版 11 を文書に書く (#492)`)
