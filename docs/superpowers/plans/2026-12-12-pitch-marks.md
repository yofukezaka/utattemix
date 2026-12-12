# ピッチマークを求めて保存する 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 声の 1 周期ごとの基準点 (ピッチマーク) を、音源と解析のフレームの値から求め、ドキュメントの版の外に持ち、プロジェクトの `analysis\` に変更不可のファイルとして保存・復元する。 再生される音と画面は変えない。

**Architecture:** vox-model に `PitchMarks`・`PitchMarksHash`、vox-io にファイルの形式 (`VOXPMRK1`)、vox-analysis に `estimate_pitch_marks` を置く。 vox-core は (音源のハッシュ、解析のフレームの値のハッシュ) で引く `PitchMarkStore` をセッションに持ち、保存・自動保存・開く・復旧でファイルを読み書きする。 保存形式は版 3 (`project.json` の最上位の `pitch_marks`)。 解析のジョブはピッチマークも求め、ピッチマークのない組には、ステータス表示に出ない「ピッチマークだけを求めるジョブ」を自動で始める。

**Tech Stack:** Rust (edition 2024)、blake3、serde_json、rayon

**Spec:** `docs/superpowers/specs/2026-12-12-f046-pitch-marks.md` (Issue #99、design doc `docs/superpowers/specs/2026-12-12-phase2-render-foundation-design.md`)

## Global Constraints

- ピッチマークはドキュメントの版 (`VocalAnalysis`) に入れない。 加えても版は増えず (Undo の段が増えない)、「未保存の変更あり」にならず、自動保存の契機にならない
- 再生される音と画面は変えない。 ピッチマークは再生に使わない (f048 まで)
- vox-analysis の `[dependencies]` は rayon・vox-dsp・vox-model のまま (`crates/vox-analysis/tests/manifest.rs` が固定している)
- 解析のフレームの値のファイル (`VOXANLS1`) の形式と、その読み書きの扱い (f030・f033) は変えない
- 同じ入力からは、スレッドの数によらずビット単位で同じピッチマークを返す
- テストの期待値は literal で書く (本番コードの関数で計算しない)。 境界を持つ振る舞いは境界の両側で確かめる
- `### 以前の feature からの意図した変更` (下の Task 4 の一覧) のほかは、既存のテストの期待値を変えない

## 実装計画で決めること への答え

- **特徴の選び方と探し方:** 波形の正の極大 (最大値のサンプル)。 低域通過はかけない。 有声の区間ごとに、(1) 区間の始まり `a = i × hop` から 1 周期 `T(a)` の範囲 `[a, min(a + T(a), b))` (`b = min((j + 1) × hop, 音源のフレーム数)`) の最大値の位置を最初のマークにする。 (2) 直前のマーク `p` から、予測 `q = p + T(p)` を中心に `[q - T(p)/4, q + T(p)/4]` を `(p, b)` に切った範囲の最大値の位置を次のマークにする (同じ値は先頭を採る)。 範囲が空になるか `q ≥ b` なら区間を終える。 `T(x)` は `x / hop` のフレームの F0 (セント → Hz: `440 × 2^((c − 6900)/1200)`) の周期 `sample_rate / f` を四捨五入したサンプル数 (最小 1)。 区間の端のマークは (1) と (2) の規則どおりで、特別に扱わない
- **`estimate_pitch_marks`:** `pub fn estimate_pitch_marks(pcm: &[f32], sample_rate: u32, frames: &AnalysisFrames, progress: &dyn AnalysisProgress) -> Option<Vec<SourceFrame>>` (`crates/vox-analysis/src/pitch_marks.rs`)。 `pcm` はモノラル。 キャンセルなら `None`。 有声の区間を順に (並列にせず) 処理し、区間ごとに `is_cancelled` を確かめ、処理したサンプル数の割合を `report` する。 `pub const PITCH_MARK_METHOD_VERSION: u32 = 1;`
- **`PitchMarks`** (`crates/vox-model/src/pitch_marks.rs`): フィールドは非公開。 `pub fn new(source: SourceHash, analysis: AnalysisHash, sample_rate: u32, method_version: u32, marks: Vec<SourceFrame>) -> Option<PitchMarks>` (狭義に増えなければ `None`)、読み出し `source()`・`analysis()`・`sample_rate()`・`method_version()`・`marks() -> &[SourceFrame]`。 `#[derive(Debug, Clone, PartialEq, Eq)]`
- **`PitchMarksHash`**: `pub struct PitchMarksHash(pub [u8; 32])`。 導出・`Display`・`from_hex` は `AnalysisHash` と同じ形 (`from_hex` は 64 桁の小文字だけ受ける)
- **vox-io** (`crates/vox-io/src/pitch_marks_file.rs`): `pub fn encode_pitch_marks(&PitchMarks) -> Vec<u8>`、`pub fn decode_pitch_marks(&[u8]) -> Option<PitchMarks>` (名前との一致は見ない。 呼び出し側が見る)、`pub fn pitch_marks_hash(&[u8]) -> PitchMarksHash`、`pub fn pitch_marks_file_name(&PitchMarksHash) -> String`。 同じ名前のファイルの確かめは、`check_existing_analysis_file` を、期待するハッシュを `[u8; 32]` で受ける形に一般化して共用する
- **保持の場所:** `pub(crate) struct PitchMarkStore { entries: HashMap<(SourceHash, AnalysisHash), (Arc<PitchMarks>, PitchMarksHash)> }` (`crates/vox-core/src/pitch_mark_store.rs`)。 `get`、`insert(PitchMarks) -> PitchMarksHash` (同じ組があれば加えず、あるもののハッシュを返す)、`from_load`、`referenced_by(&[Arc<Document>]) -> Vec<(Arc<PitchMarks>, PitchMarksHash)>` (どれかの版のトラックが参照する組だけ。 `PitchMarksHash` の昇順)、`contains`
- **`Session` の操作:** `pub fn pitch_marks(&self, source: &SourceHash, analysis: &AnalysisHash) -> Option<(Arc<PitchMarks>, PitchMarksHash)>`、`pub fn insert_pitch_marks(&mut self, marks: PitchMarks) -> PitchMarksHash`
- **`pitch_marks` に並べる順:** `PitchMarksHash` の 16 進の昇順
- **ピッチマークだけを求めるジョブ:** f016 の `JobHost` に `JobKind::PitchMarks` と `PitchMarkJob` を足す (キャンセル・終了時の待ち・panic の扱いを共用するため)。 ステータス表示に出さないため、`Session::jobs()` は `JobKind::PitchMarks` を除いて返す (`JobHost::statuses()` は変えない)。 vox-app の `job_row_text` の match には到達しない腕を足す (文は `String::new()`)。 失敗 (`Failed`・panic・スレッドを作れない) はログに warn を出すだけで `SessionEvent` を積まない。 失敗した組は `Session` の `pitch_marks_failed: HashSet<(SourceHash, AnalysisHash)>` に入れ、`install` で空にし、`source_relinked(hash)` でその音源の組を除く。 自動の開始は `config.auto_analyze` が有効なときだけ (解析のジョブの自動の開始と同じ切り替え。 `SessionConfig` の内部の設定で、ユーザーが切り替える UI はない。 既定は `true`。 テストは無効にして使う)。 差し替えで結果を反映しないことは、`install` の `cancel_matching` で `JobKind::PitchMarks` を `true` にして、解析のジョブと同じく「キャンセルを要求したジョブは何も反映しない」仕組みで保証する
- **解析のジョブの 2 つの段の重み:** `[0.99, 0.01]` (音符、ピッチマーク)。 既存の `j2_percent_is_99_or_less_late_in_the_run_and_exactly_100_once_the_body_finished` の下限 79 (F0 の終わり 0.80 × 0.99 = 0.792) を割らないため
- **P1〜P3 の信号:** 48000 Hz。 一定の音高は 100・220・440・1000 Hz の `harmonic(48000, f, 8, 0.3, 48000)` (1 秒)。 グライドは `voice` に `glide_cents(220.0, 440.0, 48000, i)` を渡した 8 倍音の 1 秒。 ビブラートは `voice` に `vibrato_cents(48000, 330.0, 50.0, 5.5, i)` を渡した 8 倍音の 1 秒。 パルス列は `pulse_train(480, 1.0, 48000)` (100 Hz) と `pulse_train(48, 1.0, 48000)` (1000 Hz)。 解析のフレームの値は `AnalysisFrames::new` で直接組む (全フレーム Voiced、F0 は真の音高、ホップ 240)。 vox-testkit に部品は足さない。 マークは整数のサンプル位置なので、周期が整数でない音高 (220・440 Hz) は間隔が ±1 サンプル揺れる (440 Hz の周期 109.09 では最大 0.83% で目標の 2% に収まる)
- **検証の手段:** すべて `cargo test`。 置き場所は各タスクの Files に書く

## Review Focus

- 有声の区間が 1 フレームだけ、または区間の長さが 1 周期より短い → マークは区間の中に 0 個か 1 個で、区間の外に出ない (Task 2 のテストで固定)
- F0 が区間の途中で大きく変わる (オクターブの跳び) → 探索の範囲が予測の ±T/4 なので、マークが逆行せず狭義に増える (Task 2)
- 音源の末尾がフレームの境界の途中で終わる → マークは音源のフレーム数より小さい (Task 2)
- ピッチマークのファイルが `analysis\` の掃除で消える (解析のフレームの値のファイルと同じ名前の形のため) → `pitch_marks` に並べたファイルは消えない (Task 4)
- 版 2 のファイルを今のアプリで開いて保存する → 版 3 になり、round 1 のアプリでは「新しい版」になる (Task 4)

---

### Task 1: `PitchMarks` の型とファイルの形式

**Files:**
- Create: `crates/vox-model/src/pitch_marks.rs`、`crates/vox-io/src/pitch_marks_file.rs`
- Modify: `crates/vox-model/src/lib.rs`、`crates/vox-io/src/lib.rs`、`crates/vox-io/src/analysis_file.rs` (同じ名前のファイルの確かめの一般化)、`crates/vox-core/src/lib.rs` (再公開)

**Interfaces:** Produces: `実装計画で決めること への答え` の `PitchMarks`・`PitchMarksHash`・vox-io の 4 つの関数。

- [ ] **Step 1: テストを書く** (vox-model の単体テストと `pitch_marks_file.rs` の `tests`)
  - `new` は `[10, 11]` で `Some`、`[10, 10]` と `[11, 10]` で `None`、空の列で `Some`
  - P5: 次の `PitchMarks` (音源のハッシュ `[1; 32]`、解析のハッシュ `[2; 32]`、48000 Hz、版 1、マーク `[100, 209, 318]`) のエンコードが、表の順と型の literal のバイト列 (`b"VOXPMRK1"`、`1u32`、`48000u32`、`1u32`、32 バイト × 2、`3u64`、`100u64`・`209u64`・`318u64`、すべてリトルエンディアン、計 92 + 24 = 116 バイト) と一致する。 デコードで同じ値に戻る。 2 回エンコードして同じバイト列
  - P5 の壊れたファイル: マジックの 1 バイト違い、形式の版 0 と 2、長さ 115 と 117 (±1)、サンプルレート 7999 と 384001 (8000 と 384000 は `Some`)、マーク `[100, 100, 318]` (等しい値)、`[100, 99]` を、それぞれ literal のバイト列を書き換えて作り `None` を確かめる
  - `pitch_marks_hash` が `blake3::hash` の値 (テストでは literal の 16 進で書く) と一致し、`pitch_marks_file_name` が `"<64 桁>.bin"`
  - `from_hex` は 63 桁・大文字を含む値で `None`
- [ ] **Step 2: 失敗を確かめる** (`cargo test -p vox-model -p vox-io pitch_marks`)
- [ ] **Step 3: 実装する。** デコードは `analysis_file.rs` の `Reader` と同じ書き方。 マジック `b"VOXPMRK1"`、ヘッダー 92 バイト
- [ ] **Step 4: 成功を確かめる。** `cargo test -p vox-model -p vox-io` と、f033 の既存テスト (`project_tests.rs` の `mod f030` の `b1`〜`b7`) が変わらずに通ること
- [ ] **Step 5: コミット** (`feat: ピッチマークの型とファイルの形式を加える`)

### Task 2: `estimate_pitch_marks`

**Files:**
- Create: `crates/vox-analysis/src/pitch_marks.rs`、`crates/vox-analysis/tests/pitch_marks.rs`
- Modify: `crates/vox-analysis/src/lib.rs` (`estimate_pitch_marks`・`PITCH_MARK_METHOD_VERSION` の公開)

**Interfaces:** Consumes: Task 1 は使わない (`SourceFrame` と `AnalysisFrames` だけ)。 Produces: `estimate_pitch_marks`、`PITCH_MARK_METHOD_VERSION`。

- [ ] **Step 1: テストを書く** (`tests/pitch_marks.rs`。 判定対象は有声の区間の始まりと終わりからそれぞれ 50 ms = 2400 サンプルを除いた範囲)
  - `p1_constant_harmonic_tones_keep_95_percent_of_intervals_within_2_percent`: 100・220・440・1000 Hz。 判定対象の隣り合うマークの間隔のうち、`|間隔 − 48000/f| / (48000/f) ≤ 0.02` の割合が 0.95 以上
  - `p2_glide_and_vibrato_keep_95_percent_of_intervals_within_3_percent`: その位置 (間隔の始まりのマーク) の真の周期は `48000 / (440 × 2^((cents − 6900)/1200))` で、cents は `glide_cents`・`vibrato_cents`
  - `p3_pulse_train_marks_are_aligned_within_5_percent_of_the_period`: 判定対象のすべてのマークで、最寄りのパルス (480 か 48 の倍数) との符号つきの差の (最大 − 最小) が周期の 5% 以下 (480 なら 24 以下、48 なら 2.4 以下)
  - `p4_marks_stay_inside_voiced_runs_and_increase`: `note_sequence` で 0.2〜0.5 秒と 0.7〜1.0 秒に音符を置いた 1.2 秒の信号と、その区間だけを Voiced にした `AnalysisFrames`。 マークがすべて `[i × 240, (j + 1) × 240)` の中、狭義に増え、48000 × 1.2 より小さい。 区間の端の境界として、区間の最後のフレームの終わり `(j + 1) × 240 − 1` と `(j + 1) × 240` の両側を、区間の端に置かれたマークで確かめる (`(j + 1) × 240` にマークがない)
  - `p4_noise_and_silence_give_no_marks`: `noise(7, 0.3, 48000)` と `silence(48000)` の解析のフレームの値は `analyze_vocal(..., &Pyin::default(), ...)` の結果を使い、マークが 0 個。 境界の他方として、`harmonic(48000, 220.0, 8, 0.3, 48000)` の `analyze_vocal` の結果では 1 個以上
  - `p4_results_are_bit_identical_across_thread_counts`: 1 スレッドと 4 スレッドの rayon のプールの `install` の中で求めた結果が等しい
  - Review Focus: 1 フレームだけの有声の区間でマークが 0 か 1 個で区間の中、F0 が途中で 1 オクターブ跳ぶ区間で狭義に増える、音源の末尾がフレームの途中で終わる (48000 + 100 サンプル) とき最後のマークが 48100 より小さい
  - キャンセル: `RecordingProgress::cancelled_from_start()` で `None`
- [ ] **Step 2: 失敗を確かめる** (スタブが空の列を返す状態で、P1〜P3 と非 0 の検査がアサーションで落ちる)
- [ ] **Step 3: 実装する** (`実装計画で決めること への答え` の探し方)
- [ ] **Step 4: 成功を確かめる。** `cargo test -p vox-analysis` (既存の manifest テストを含む)
- [ ] **Step 5: コミット** (`feat: ピッチマークを求める estimate_pitch_marks を加える`)

### Task 3: セッションの保持の場所

**Files:**
- Create: `crates/vox-core/src/pitch_mark_store.rs`
- Modify: `crates/vox-core/src/session.rs` (フィールド `pitch_marks: PitchMarkStore`、`pitch_marks`・`insert_pitch_marks`、`install` での入れ替え)、`crates/vox-core/src/lib.rs`

**Interfaces:** Consumes: Task 1 の `PitchMarks`・`encode_pitch_marks`・`pitch_marks_hash`。 Produces: `PitchMarkStore` (`get`、`insert`、`contains`、`from_load(Vec<(PitchMarks, PitchMarksHash)>)`、`referenced_by`)、`Session::pitch_marks`、`Session::insert_pitch_marks`。

- [ ] **Step 1: テストを書く** (`crates/vox-core/src/pitch_mark_store.rs` の `tests` と `crates/vox-core/src/pitch_marks_tests.rs`)
  - `insert` は `pitch_marks_hash(&encode_pitch_marks(..))` を返し (テストでは Task 1 の literal の 16 進と比べる)、同じ組を 2 回入れると 2 回目は加えず 1 回目のハッシュを返す
  - `Session::insert_pitch_marks` の前後で、`history` の版の数、`can_undo`、「未保存の変更あり」が変わらない
  - 「新規プロジェクト」で保持の場所が空になる。 `referenced_by` は、どの版も参照しない組を含まない
- [ ] **Step 2〜4: 失敗の確認、実装、成功の確認** (`cargo test -p vox-core pitch_mark`)
- [ ] **Step 5: コミット** (`feat: ピッチマークをセッションの版の外に持つ`)

### Task 4: 保存形式の版 3 と保存・自動保存

**Files:**
- Modify: `crates/vox-io/src/project.rs` (`ProjectData` に `pub pitch_marks: Vec<PitchMarksHash>`、`Migrations::default` に `migrate_project_v2_to_v3`・`migrate_history_v2_to_v3`、`write_project_with_analysis` に `pitch_marks: &[(Arc<PitchMarks>, PitchMarksHash)]` の引数、掃除の参照に `data.pitch_marks` を足す)、`crates/vox-io/src/project_format.rs` (`ProjectJson` の `pitch_marks: Vec<String>` (欠けたキーは不正)、検査)、`crates/vox-io/src/autosave_files.rs` (`write_with_analysis` にピッチマーク、掃除の参照)
- Modify: `crates/vox-core/src/project_session.rs` (`SaveJob` に `pitch_marks`、`build_project_data`)、`crates/vox-core/src/autosave.rs` (`AutosaveSnapshot` に `pitch_marks`、`write_once`)、`crates/vox-core/src/session.rs` (`autosave_snapshot`・`save_project` で `self.pitch_marks.referenced_by(history.versions())` の `Arc` の複製を渡す)
- Modify (意図した変更): 下の一覧の既存テストと、`ProjectData` を組む箇所 (`pitch_marks: Vec::new()` を足すだけ)
- Test: `crates/vox-io/src/project_tests.rs` に `mod f046`、`crates/vox-core/src/pitch_marks_tests.rs`

**Interfaces:** Consumes: Task 1・3。 Produces: 版 3 の `project.json`、`pub fn migrate_project_v2_to_v3(Value) -> Value` (`pitch_marks: []` を足す)、`pub fn migrate_history_v2_to_v3(Value) -> Value` (恒等)。

- 書く順と失敗の扱い: 解析のフレームの値のファイルの後に、同じ `AnalysisPlacement` (書いたファイルの記録と巻き戻し) でピッチマークのファイルを書く。 同じ名前のファイルの確かめと置き換えは f033 と同じ。 自動保存も `write_analysis_files` の後に同じ規則で書く
- 版 3 の `pitch_marks` の検査: 配列でない、要素が文字列でない、`PitchMarksHash::from_hex` が `None` (63 桁・大文字)、同じ値が 2 回 → `CannotOpen`。 空の配列は可
- 意図した変更の既存テスト (版 2 → 3、新しい版 3 → 4、キー一覧とゴールデンのバイト列に `pitch_marks` を足す):
  - vox-io `project_tests.rs`: `s1_project_json_has_exactly_the_documented_keys_and_values`、`s2_schema_version_is_2_and_the_history_header_is_12_literal_bytes` (名前の `2` も `3` に改める)、`the_default_migrations_have_current_version_2` (同)、`s8_a_newer_schema_version_is_not_opened`、`s8_a_newer_project_json_wins_over_other_invalid_values`、`s8_an_invalid_project_json_wins_over_a_newer_history_header`、`s8b_a_newer_history_header_does_not_open_the_whole_project`、`s8b_a_history_header_version_that_differs_from_the_project_json_one_is_not_read`、`s28c_j_an_invalid_project_json_wins_over_a_newer_history_header`、`p3_golden_bytes_of_*` の 7 つと `GOLDEN_*` 定数、`v2_project_json_has_the_documented_analysis_keys`、`a_v1_project_opens_without_analysis_and_saves_as_v2` (名前を `..._saves_as_v3` に)
  - vox-core: `project_tests.rs` の `s21_a_newer_schema_version_fails_the_job_and_changes_nothing`、`p1_the_default_session_saves_schema_version_2_in_both_files` (名前も)、`p2_a_session_with_two_migrations_saves_version_3_and_opens_it_again`・`p2_version_2_is_migrated_and_version_4_is_newer` (`two_migrations()` を恒等 3 本の `three_migrations()` に改め、版 4 と 5 で確かめる)。 `autosave_tests.rs` の `p1_the_autosave_files_carry_schema_version_2` (名前も)、`p2_the_autosave_files_carry_the_version_of_the_session_migrations`。 `recovery_tests.rs` の `a_v1_autosave_session_recovers_like_a_v1_project`、`a17_a_newer_version_keeps_the_folder_and_proposes_the_next`、`p2_the_forced_autosave_carries_the_version_of_the_session_migrations`
  - vox-app: `app_tests/project.rs` の `s8_the_schema_version_decides_between_open_newer_and_broken`、`s8b_the_history_header_version_decides_between_newer_and_lost_history`、`s21_a_newer_project_leaves_the_document_and_shows_the_message`、`s28c_*` の未知のキーのケース、`s28c_j_broken_project_json_wins_over_a_newer_history_header` (新しい版のヘッダーの入力を 3 から 4 に。 期待値は変えない。 実装時に足した)。 `app_tests/autosave.rs` の `a17_a_newer_version_is_reported_and_kept_and_the_next_is_proposed`、`a39_the_error_window_can_be_closed_while_the_proposal_is_shown`
  - 一覧にないテストが版 3 のために失敗したら、期待値を変えずに実装者は報告で知らせる (オーケストレーターが一覧に足すかを決める)
  - 版 2 のファイルを再現するテストの補助として、`downgrade_to_v2` (`pitch_marks` を除き、版を 2 にする) を `project_tests.rs` と `recovery_tests.rs` の補助の隣に足す

- [ ] **Step 1: 新しいテストを書く**
  - P10: 版 3 の `pitch_marks` が欠けている・`{}`・`[1]`・63 桁・64 桁の大文字・同じ値 2 回で「開けない」。 空の配列と 64 桁の小文字 1 つは開ける
  - P6 (vox-io): 2 つの組のピッチマークを渡して保存すると `analysis\` に 2 ファイル (名前は内容の blake3)、`pitch_marks` に昇順で並ぶ。 もう 1 度保存すると 2 ファイルの更新の時刻と中身が変わらない。 名前を付けて保存の先にもできる。 `pitch_marks` に並べないピッチマークのファイル (前の保存の残り) は掃除で消え、並べたものは消えない。 ピッチマークのファイルの書き込みの失敗を差し込むと `WriteFailed` で、`project.json`・`history.bin` が変わらない
  - P7: 名前と中身の合わない同じ名前のピッチマークのファイルを置くと、保存と自動保存で置き換わる。 名前と中身が合えば書き直さない
  - P11 の前半: 自動保存のセッションのフォルダの `analysis\` にピッチマークのファイルができ、`project.json` の `pitch_marks` に並ぶ
  - 版 2 の `project.json` を移行すると `pitch_marks` が `[]` になり、`history.bin` の JSON は変わらない
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装し、一覧の既存テストを改める**
- [ ] **Step 4: 成功を確かめる。** `cargo test --workspace`
- [ ] **Step 5: コミット** (`feat: 保存形式を版 3 にしてピッチマークのファイルを保存する`)

### Task 5: 開く・復旧でピッチマークを読む

**Files:**
- Modify: `crates/vox-io/src/project.rs` (`pub fn read_project_pitch_marks(dir: &Path, opened: &OpenedProject, fs: &dyn FileOps) -> Vec<(PitchMarks, PitchMarksHash)>`)、`crates/vox-core/src/project_session.rs` (`OpenJob::run` で `read_project_analysis` の後に呼ぶ。 `OpenedBundle` に `pitch_marks: PitchMarkStore`)、`crates/vox-core/src/session.rs` (`apply_pending_replacement` で `install` に渡す)
- Test: `crates/vox-io/src/project_tests.rs` の `mod f046`、`crates/vox-core/src/pitch_marks_tests.rs`

- 比べる音源の値: (d) のサンプルレートと (e) のフレーム数は、`opened.project.sources` の、ヘッダーの音源のハッシュの項目 (`sample_rate`・`frames`) と比べる (`read_project_analysis` と同じ。 デコード済みの PCM は使わない)。 音源のファイルが参照切れでも、この項目と合えばピッチマークは使う。 項目がなければ捨てる
- 捨てる条件: 読めない・壊れている (`decode_pitch_marks` が `None`)・全バイトの blake3 が名前と違う・ヘッダーの組を対象の版 (編集履歴があれば全版、なければ現在の版) のどのトラックも参照しない・サンプルレートがその音源と違う・最後のマークがその音源のフレーム数以上。 同じ組のファイルが 2 つ以上あれば列の最初のもの。 捨てても `opened.history` は変えず、ステータス表示に何も出さない。 進捗の刻みは足さない

- [ ] **Step 1: テストを書く**
  - P8: 2 つの組のピッチマークを持つプロジェクトを保存して開くと、両方を `Session::pitch_marks` で引ける。 (a) 消す (b) 1 バイト書き換える (c) ヘッダーの組をどの版も参照しないものにする (d) サンプルレートを音源と違える (e) 最後のマークを音源のフレーム数と等しくする、のそれぞれで、開け、`can_undo` が真、イベントに失敗がなく、その組だけ引けない。 (c)(d)(e) は正しい形のファイルを作り直し、名前を blake3 に合わせ、`pitch_marks` に並べる。 最後のマークがフレーム数 − 1 のファイルは捨てない。 同じ組のファイルを 2 つ並べると最初のものを使う
  - 名前だけ違う: 中身は正しい (デコードできる) ピッチマークのファイルを、blake3 と違う 64 桁の名前で置き、`pitch_marks` にその名前を並べると捨てる
  - P11 の後半: 自動保存のセッションのフォルダから復旧すると、ピッチマークを引ける (ピッチマークだけを求めるジョブは始まらない。 Task 7 の後に `jobs` の種類で確かめる行を Task 7 で足す)
- [ ] **Step 2〜4: 失敗の確認、実装、成功の確認**
- [ ] **Step 5: コミット** (`feat: プロジェクトを開くときにピッチマークのファイルを読む`)

### Task 6: 解析のジョブでピッチマークも求める

**Files:**
- Modify: `crates/vox-core/src/analyze_job.rs` (`AnalyzeOutput::Analyzed` に `marks: Vec<SourceFrame>` を足す。 `stages()` を `[0.99, 0.01]`、`analyze_vocal` の後に `estimate_pitch_marks` を同じ `pool.install` の中で呼ぶ。 進捗は段 1 に)、`crates/vox-core/src/session.rs` (`complete_analysis` で `insert_analysis_frames` の後、`apply` の前に `PitchMarks::new(source, hash, sample_rate, PITCH_MARK_METHOD_VERSION, marks)` を `insert_pitch_marks`)
- Test: `crates/vox-core/src/pitch_marks_tests.rs`

- [ ] **Step 1: テストを書く**
  - P12: 歌ってみたボーカルを読み込むと、解析の完了で (音源、解析のフレームの値) の組のピッチマークを引け、版が 1 つだけ増え、ステータス表示の行の文が `解析しています: <名前> <進捗>%` のまま。 「解析し直す」の後に新しい組のピッチマークも引ける。 解析の前と後で再生のバッファがビット単位で同じ (f032 の J15 の書き方に倣う)
  - ピッチマークの段でキャンセルすると、解析のジョブのキャンセルと同じく版が増えない
- [ ] **Step 2〜4: 失敗の確認、実装、成功の確認** (`analysis_job_tests.rs` の `j2_*` が変わらずに通ること)
- [ ] **Step 5: コミット** (`feat: 解析のジョブでピッチマークも求める`)

### Task 7: ピッチマークだけを求めるジョブ

**Files:**
- Create: `crates/vox-core/src/pitch_mark_job.rs` (`PitchMarkJob: JobDefinition`)。 `to_mono` を `analyze_job.rs` から `pub(crate)` で共用する
- Modify: `crates/vox-core/src/job.rs` (`JobKind::PitchMarks`、`kind_name`)、`crates/vox-core/src/session.rs` (`jobs()` で除く、`install` の match、`start_missing_pitch_marks` を `apply_pending_replacement` の差し替えの後と `source_relinked` の中で呼ぶ、`pitch_marks_failed`)、`crates/vox-app/src/status.rs` (`job_row_text` の腕)
- Test: `crates/vox-core/src/pitch_marks_tests.rs`

- 対象の組: 編集履歴のどれかの版のトラックが参照する (音源、解析のフレームの値) のうち、保持の場所になく、`registry.pcm` が `Some`、解析のフレームの値が `AnalysisStore` にあり、その組のジョブが動いておらず、`pitch_marks_failed` にない組。 組ごとに 1 つ
- 完了: `complete_pitch_marks` は、その組を今の編集履歴のどれかの版が参照するときだけ `insert_pitch_marks` する

- [ ] **Step 1: テストを書く**
  - P8 の後半: Task 5 の (a)〜(e) のそれぞれで、その組のジョブが始まり、完了すると引け、Undo できる段の数と「未保存の変更あり」が変わらない
  - P9: round 1 の版 2 のプロジェクト (`downgrade_to_v2` で作る。 2 つの版が別の解析のフレームの値を参照する) を開くと版 3 に移行して開け、ジョブが組ごとに始まり (2 つ)、完了すると両方を引ける。 その前後でドキュメントの版・音符・Undo の段の数・「未保存の変更あり」が変わらない。 保存すると版 3 でピッチマークのファイルができる。 版 1 も開ける。 版 2 の自動保存のセッションのフォルダからの復旧でも同じ
  - P11 の後半の追加: 自動保存のフォルダからの復旧では、`JobKind::PitchMarks` のジョブが始まらない
  - P13: ジョブが動いている間 `Session::jobs()` に行がない。 PCM を読めない状態と panic を差し込むと、`SessionEvent` に失敗が出ず、ドキュメントが変わらず、ログに warn が 1 行あり、その組は開き直すか再リンクするまで求め直さない (開き直しと再リンクの後に始まる)。 ジョブが動いている間に別のプロジェクトを開く・同じプロジェクトを開き直す・「新規プロジェクト」にすると、そのジョブの結果が新しい保持の場所に入らない (開き直しでは、新しく始まったジョブの結果だけが入る)。 音源が参照切れの組ではジョブが始まらず、再リンクの完了で始まる
- [ ] **Step 2〜4: 失敗の確認、実装、成功の確認** (`cargo test --workspace`。 既存の `jobs().is_empty()` を確かめるテストが変わらずに通ること)
- [ ] **Step 5: コミット** (`feat: ピッチマークだけを求めるジョブを加える`)

### Task 8: 文書 (P15)

**Files:**
- Modify: `docs/tech-spec.md` (`## データモデル`、`## 解析アルゴリズム`、`## スレッド設計`、`## 永続化`)、`docs/glossary.md`
- Create: `docs/adr/<次の番号>-pitch-marks-outside-document.md` (`- 対象クレート: なし`。 番号は PR を作る時点の `docs/adr/` の最大 + 1。 計画の時点では 0031)

- [ ] **Step 1:** tech-spec の 4 つの節に、ピッチマークを版の外に持つこと、求め方 (正の極大と探索の範囲)、ピッチマークだけを求めるジョブ (ステータス表示に出さない、失敗はログだけ)、ファイルの形式と `pitch_marks`・版 3・保存・開く・自動保存の扱いを書く
- [ ] **Step 2:** ADR を書く: 決定 (ピッチマークをドキュメントの版の外に置き、`project.json` の `pitch_marks` で参照し、保存形式を版 3 にした) と理由 (design doc の `## 検討した代替案`。 ADR 0019 の「ドキュメントはハッシュで参照する」からの変更)
- [ ] **Step 3:** glossary に `PitchMarks` (ピッチマーク)、`PitchMarksHash`、ピッチマークだけを求めるジョブ (`PitchMarkJob`、`JobKind::PitchMarks`) の行を足す
- [ ] **Step 4: 確かめる:** `Select-String -Path docs/tech-spec.md -Pattern 'ピッチマーク'` が 4 つの節のそれぞれに 1 行以上、`Select-String -Path docs/glossary.md -Pattern 'PitchMarks`|PitchMarksHash'` が 2 行以上、`pwsh scripts/check-adr.ps1` の最後の行が `True`
- [ ] **Step 5: コミット** (`docs: ピッチマークと保存形式の版 3 を仕様・ADR・用語集に書く`)
