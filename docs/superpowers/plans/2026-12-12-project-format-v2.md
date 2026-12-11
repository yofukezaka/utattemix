# f029 音符のデータ型と保存形式の版 2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** トラックが解析結果 (音符のフレーズの塊と、解析のフレームの値のファイルへの参照) を持てるようにし、`project.json` と `history.bin` を版 2 にする (Issue #72)。

**Architecture:** vox-model に音符の型と `Track::analysis` を置く (serde に依存しない)。 vox-io の `project_format.rs` の DTO に解析結果を加え、`history.bin` はフレーズを内容のハッシュで重複を除く。 版 1 → 版 2 の移行関数を `Migrations::default()` に入れる。 vox-core の `Command::SetOffset` は音符の出力時刻もずらす。 再生は解析結果を読まない。

**Tech Stack:** Rust、serde・serde_json (vox-io の既存)、blake3 (vox-io の既存)。

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-12-f029-project-format-v2.md` (V1〜V13)
- design doc: `docs/superpowers/specs/2026-12-12-phase2-analysis-display-design.md` (`### 解析結果の持ち方`、`### 保存形式の版 2`)

## Global Constraints

- vox-model に依存を加えない (serde も blake3 も入れない。 ハッシュの計算と JSON は vox-io が持つ)
- `Note` の浮動小数点の値はすべて有限、`confidence` は 0.0 以上 1.0 以下
- `project.json` のキーの順は feature doc の `### project.json` の表の順。 `auto`・`quantize`・`original`・`curve_override` は常に `null` で書く
- 版 1 と同じく、DTO に `#[serde(default)]` を付けない。 表のキーはすべて必須 (欠けたら不正)。 未知のキーは無視する
- `project.json` の不正は `OpenError::CannotOpen`、`history.bin` の不正は `OpenedProject.history == None`
- フレーズのハッシュとトラックのハッシュは、整形なしの JSON (`serde_json::to_vec`) の blake3 の 16 進 (小文字)
- テストの期待値は literal で書き、本番コードの関数で計算しない (blake3 クレートで literal のテキストのハッシュを求めるのは可)。 境界は両側を確かめる
- feature doc の `### 以前の feature からの意図した変更` に当たるテスト以外は、期待値を変えない (V13)
- glossary にない公開の名前は glossary に行を足す (`Layered`・`Phrase`・`TimingLayers`・`Note` などは既存の行を確かめる)

## Review Focus

- `Option` のフィールドは serde の既定でキーが欠けても `None` になり、「必須のキー」が守られない → Task 3 の `every_required_analysis_key_is_required`
- 版 1 のファイルを開いて保存すると版 2 になるが、移行した `history.bin` のトラックの鍵は版 1 のハッシュのまま (読むときの名前にしか使わないので可) → Task 3 の V8 のテスト
- `SetOffset` のドラッグ (トランザクション) で、音符が二重にずれる (下書きに何度も適用するため) → Task 2 の `drag_shifts_notes_by_the_net_change_once`
- 音符の順序と重なりの検査を、フレーズの中だけでなくトラック全体で行う → Task 3 の V7
- 再生の入力のバージョンが、解析結果だけの変更で上がる・音が変わる → Task 4 の V12

## 実装計画で決めること への回答

- vox-model の型 (新しいファイル `crates/vox-model/src/analysis.rs`。 `lib.rs` で再公開):
  - `NoteId(pub u64)` (`Copy, Eq, Ord, Hash`)
  - `Layered<T> { pub base: T, pub manual: Option<T> }`、`fn effective(&self) -> T where T: Copy` (manual があれば manual)
  - `OutputSpan { pub start: TrackFrame, pub len: FrameCount }`
  - `TimingLayers { pub base: OutputSpan, pub manual: Option<OutputSpan> }`、`fn effective(&self) -> OutputSpan`
  - `ExpressionTag { Vibrato, Scoop, Fall }` (`Ord` を derive。 この順で書き出す)。 `Note::tags` は `BTreeSet<ExpressionTag>`
  - `Note { pub id, pub src: SourceRange, pub center: Layered<Cents>, pub modulation_scale: Layered<f64>, pub drift_scale: Layered<f64>, pub gain_db: Layered<f64>, pub confidence: f64, pub tags: BTreeSet<ExpressionTag>, pub timing: TimingLayers, pub muted: bool }`、`fn has_manual_edit(&self) -> bool`
  - `Phrase` はフィールドを非公開にし、`Phrase::new(notes: Vec<Note>) -> Option<Phrase>` (空、または元音源時刻の順でない・重なる列なら `None`)、`notes(&self) -> &[Note]`
  - `VocalAnalysis { pub frames: AnalysisHash, pub phrases: Vec<Arc<Phrase>>, pub next_note_id: NoteId }`、`fn shifted(&self, delta: FrameOffset) -> VocalAnalysis` (すべての音符の `timing.base.start` と `timing.manual` の開始を delta だけずらす。 `src` は変えない)
  - `AnalysisHash([u8; 32])` は `SourceHash` と同じ形 (`Display` で 64 桁の小文字の 16 進、`from_hex(&str) -> Option<AnalysisHash>`)
  - `FrameClass { Voiced, Unvoiced, Silence }`
  - `AnalysisFrames` は列ごとに持つ (f030 のファイルの形式が列ごとのため)。 フィールドは非公開で、`AnalysisFrames::new(sample_rate: u32, hop: u32, method_version: u32, f0: Vec<Option<Cents>>, drift: Vec<Option<Cents>>, voiced_probability: Vec<f32>, loudness_db: Vec<f32>, class: Vec<FrameClass>) -> Option<AnalysisFrames>` (列の長さが同じ、hop ≥ 1、F0 は `Voiced` のフレームだけが持ち `Voiced` は必ず持つ、F0・ドリフトは有限、有声確率は 0.0〜1.0 で NaN でない、音量は有限。 満たさなければ `None`)、各列の参照を返すメソッドと `len()`
  - すべての型は `Debug, Clone, PartialEq` を derive する (`read_history` が `versions[current] == document` で比べるため)
  - `Track` の最後に `pub analysis: Option<VocalAnalysis>` を加える
- 操作の形:
  - `Document::with_track_analysis(&self, id: TrackId, analysis: Option<VocalAnalysis>) -> Option<Document>` (トラックがなければ `None`。 ほかのトラックの `Arc` と渡されたフレーズの `Arc` を共有する)
  - `group_phrases(notes: Vec<Note>, sample_rate: u32) -> Vec<Arc<Phrase>>` (`analysis.rs`。 前の音符の `src.end` から次の `src.start` までのフレーム数 × 10 が `sample_rate` 以上なら次のフレーズ。 空の列なら空。 順でない・重なる列は panic (`# Panics`))
  - `Note::has_manual_edit(&self) -> bool`
- `project_format.rs` の型: 解析結果の DTO をフレーズの表し方で総称にする。 `AnalysisJson<P> { frames: String, next_note_id: i64, phrases: Vec<P> }`、`TrackJson<P>` の最後に `analysis: Option<AnalysisJson<P>>` (キーは必須。 `deserialize_with` などで欠けたら誤りにする)。 `project.json` は `TrackJson<PhraseJson>`、`history.bin` は `TrackJson<String>` (フレーズのハッシュ)。 `PhraseJson { notes: Vec<NoteJson> }`、`NoteJson` のキーは表の順、層は `LayerJson { base: f64, auto: Null, manual: Option<f64> }`、タイミングは `TimingJson { base: SpanJson, quantize: Null, original: Null, manual: Option<SpanJson> }`、`SpanJson { start: i64, len: i64 }`。 `Null` は `null` だけを読み書きする型。 `HistoryJson` に `phrases: BTreeMap<String, P2>` (書くときは `PhraseJson`、読むときは `Value`) を `tracks` の前に加える
- 移行関数の置き場所: `crates/vox-io/src/project.rs` の `Migrations` の隣に `pub fn migrate_project_v1_to_v2(Value) -> Value` と `pub fn migrate_history_v1_to_v2(Value) -> Value` を置く。 `#[derive(Default)]` を外し、`impl Default for Migrations` で 2 つを入れる (現在の版が 2)
- 意図した変更に当たるテスト (Task 3・4 で改める。 これ以外の既存のテストの期待値は変えない):
  - 版を 2 にする: vox-io `the_default_migrations_have_current_version_1`、`s2_schema_version_is_1_and_the_history_header_is_12_literal_bytes`、`s1_project_json_has_exactly_the_documented_keys_and_values`、`serialized_bytes_are_exactly_the_bytes_that_write_project_puts_in_the_files`、`GOLDEN_HISTORY_HEADER`。 vox-core `p1_the_autosave_files_carry_schema_version_1`、`p1_the_default_session_saves_schema_version_1_in_both_files`
  - 形が変わる: vox-io の P3 の golden (`p3_golden_bytes_of_*` の 6 件と `GOLDEN_*`)、`history_bin_has_the_documented_shape_and_keys_tracks_by_the_blake3_of_their_json`、`s5_history_writes_a_track_with_the_same_content_once`、`track_json_value`・`TRACK_JSON_TEXT`・`second_track_json`・`positional` を使うテスト、`p5_*`・`p7_*` の必須のキーの一覧、`roundtrip_restores_every_64_bit_float_bit_for_bit`
  - 「新しい版」として版 2 を使っていたテスト (`s8_a_newer_schema_version_is_not_opened`、`s8_a_newer_project_json_wins_over_other_invalid_values`、`s8_an_invalid_project_json_wins_over_a_newer_history_header`、`s8b_a_newer_history_header_does_not_open_the_whole_project`、`s28c_j_*`、vox-core `s21_a_newer_schema_version_fails_the_job_and_changes_nothing`、`a17_a_newer_version_keeps_the_folder_and_proposes_the_next`、vox-app `s8_the_schema_version_decides_between_open_newer_and_broken`、`s8b_the_history_header_version_decides_between_newer_and_lost_history`、`s21_a_newer_project_leaves_the_document_and_shows_the_message`、`s28c_j_broken_project_json_wins_over_a_newer_history_header`、`a17_a_newer_version_is_reported_and_kept_and_the_next_is_proposed`、`a39_the_error_window_can_be_closed_while_the_proposal_is_shown`): 入力の「新しい版」を 3 にする (期待する結果は変えない)。 `"schema_version": 1` の literal で文字列を置き換えるテスト (vox-app の (r) と missing の場合) は 2 にする
  - 実装者は、上の一覧にないテストの期待値を変える必要が出たら、変えずに報告する
- 確かめる手段と置き場所: すべて `cargo test`。 vox-model の V5・V6・V11 は `analysis.rs`・`document.rs` の `#[cfg(test)]`、V10 は `crates/vox-core/src/command.rs` のテストと `session.rs` のトランザクションのテスト、V1〜V4・V7・V8 は `crates/vox-io/src/project_tests.rs`、V9 は `crates/vox-core/src/recovery_tests.rs`、V12 は `crates/vox-core/src/null_tests.rs`、V13 は `cargo test --workspace`
- 版 1 のファイルの作り方 (V8・V9): リポジトリに版 1 のファイルは置かれていない。 テストの補助関数 `downgrade_to_v1(dir)` で、版 2 で保存したファイルから `analysis` のキーと `history.bin` の `phrases` を除き、`schema_version` とヘッダーの版を 1 にする。 解析結果を持たないドキュメントでだけ使う

## テストで使う値

- 音符の例 (Task 1・3): ソースは 48000 Hz・48000 フレーム。 音符 1 は id 1、`src` 4800..9600、`center.base` 6900.0、`modulation_scale.base` 1.0、`drift_scale.base` 1.0、`gain_db.base` 0.0、`confidence` 0.75、`tags` {Vibrato}、`timing.base` start 4800・len 4800、手動値なし、`muted` false。 音符 2 は id 2、`src` 14400..19200 (音符 1 との間 4800 フレーム = 100 ms で別のフレーズ)、`center.base` 7100.0、`center.manual` 7000.0、`confidence` 0.5、`tags` {Scoop, Fall}、`timing.base` start 14400・len 4800、`timing.manual` start 14000・len 5000、ほかの層は音符 1 と同じ
- `frames` のハッシュ: `"ab"` を 32 回繰り返した 64 桁

---

### Task 1: vox-model に音符の型と `Track::analysis`、3 つの操作を置く

**Files:**
- Create: `crates/vox-model/src/analysis.rs`
- Modify: `crates/vox-model/src/lib.rs`、`crates/vox-model/src/track.rs`、`crates/vox-model/src/document.rs`
- Modify (`Track` の構造体リテラルに `analysis: None` を足すだけ): `crates/vox-io/src/project_format.rs:362`、`crates/vox-io/src/project_tests.rs:55`、`crates/vox-app/src/inspector.rs:661`、`crates/vox-app/src/track_list.rs:160`、`crates/vox-core/benches/baseline.rs:170`
- Modify: `docs/glossary.md` (足りない名前があれば)

**Interfaces:**
- Produces: 「実装計画で決めること への回答」の型と操作 (Task 2〜4、f028・f030〜f032 が使う)

- [ ] **Step 1: 失敗するテストを書く**
  - V6 `group_phrases_splits_at_exactly_100_ms`: 44100 Hz で音符 A (`src` 0..4410) と B (`src` 8820..13230。 間 4410 フレーム) → 2 つのフレーズ。 B を 8819..13230 (間 4409) にすると 1 つのフレーズ。 48000 Hz で間 4800 → 2 つ、間 4799 → 1 つ。 空の列 → 空
  - V11 `has_manual_edit_is_true_for_each_single_manual_value_and_muted`: 手動値なし・`muted` false の音符は偽。 `center`・`modulation_scale`・`drift_scale`・`gain_db` の `manual` と `timing.manual` のそれぞれ 1 つだけを持つ音符と、`muted` が真の音符は真
  - V5 `with_track_analysis_shares_other_tracks_and_given_phrases`: 3 トラックのドキュメントで 2 番目のトラックの解析結果を置き換えると、1・3 番目の `Arc` が `Arc::ptr_eq`、渡した `Vec<Arc<Phrase>>` の各要素も `ptr_eq`。 ないトラックの id では `None`
  - `phrase_new_rejects_empty_unordered_and_overlapping`: 空・順でない・重なる (前の `src.end` が次の `src.start` より大きい) 列は `None`、接する (前の end == 次の start) 列は `Some`
  - `shifted_moves_base_and_manual_starts_and_keeps_src`: 「テストで使う値」の 2 音符で `shifted(FrameOffset(-300))` → 音符 1 の `timing.base.start` 4500、音符 2 の `timing.manual.start` 13700、`src` は同じ
  - `analysis_frames_new_checks_the_contract`: 長さが違う列、hop 0、`Voiced` で F0 なし、`Unvoiced` で F0 あり、F0 が NaN、有声確率 1.0001・−0.0001 (不正) と 0.0・1.0 (正しい)、音量が ∞ → `None`。 正しい 2 フレームの列 → `Some` で `len() == 2`
  - `analysis_hash_round_trips_lowercase_hex`: `from_hex` に 64 桁の `"ab"`×32 → `Display` で同じ文字列。 63 桁・65 桁・`"g"` を含む → `None`
- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-model` / Expected: コンパイルエラー
- [ ] **Step 3: 実装する** (形は「回答」。 `Track` の構造体リテラルの全箇所に `analysis: None`)
- [ ] **Step 4: 通ることを確かめる** — Run: `cargo test -p vox-model` と `cargo build --workspace --all-targets` / Expected: PASS、ビルドが通る
- [ ] **Step 5: コミットする** — `feat: vox-model に音符の型とトラックの解析結果を置く`

### Task 2: 開始位置補正の変更で音符の出力時刻をずらす

**Files:**
- Modify: `crates/vox-core/src/command.rs` (`SetOffset` の腕)、そのテスト、`crates/vox-core/src/session.rs` のトランザクションのテスト

**Interfaces:**
- Consumes: Task 1 の `VocalAnalysis::shifted`、`Document::with_track_analysis`

- [ ] **Step 1: 失敗するテストを書く** (V10)
  - `set_offset_shifts_every_note_by_the_offset_change`: 解析結果 (「テストで使う値」の 2 音符) を持つ歌ってみたボーカルのトラックで、`SetOffset` を 0 → +1000 にすると、音符 1 の `timing.base.start` 5800、音符 2 の `timing.base.start` 15400 と `timing.manual.start` 15000、`src` は変わらない。 0 → −500 では 4300、13900、13500
  - `undo_restores_the_notes`: 上の後に Undo すると解析結果が元と等しい
  - `drag_shifts_notes_by_the_net_change_once`: トランザクションで +100、+300、+700 と更新して確定すると、音符 1 の `timing.base.start` 5500 (4800 + 700) で、履歴は 1 つ増える
  - `set_volume_does_not_touch_notes`: `SetVolume` の後、解析結果の `Arc<Phrase>` が `ptr_eq`
  - 補正が上限で切られる場合は、切られた後の変化量だけずれる (`offset_limit` の外を指定して確かめる)
- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-core command` / Expected: FAIL
- [ ] **Step 3: 実装する** — `change` の閉包の中で、`t.offset` を書き換える前の値との差で `t.analysis` を `shifted` にする
- [ ] **Step 4: 通ることを確かめる** — Run: `cargo test -p vox-core` / Expected: PASS
- [ ] **Step 5: コミットする** — `feat: 開始位置補正の変更で音符の出力時刻をずらす`

### Task 3: `project.json` と `history.bin` を版 2 にし、読むときの検査と版 1 からの移行を置く

**Files:**
- Modify: `crates/vox-io/src/project_format.rs`、`crates/vox-io/src/project.rs`、`crates/vox-io/src/project_tests.rs`

**Interfaces:**
- Consumes: Task 1 の型
- Produces: `Migrations::default().current_version() == 2`、`migrate_project_v1_to_v2`・`migrate_history_v1_to_v2`

- [ ] **Step 1: 失敗するテストを書く**
  - V1 `v2_project_json_has_the_documented_analysis_keys`: 解析結果 (2 音符・2 フレーズ) を持つ歌ってみたボーカル、`phrases` が空の解析結果を持つ歌ってみたボーカル、解析結果なしのカラオケの 3 トラックを保存すると、`schema_version` 2、ヘッダーの版 2、各トラックの最後のキーが `analysis`、音符のキーと値が表の順と値 (literal の JSON で比べる)、`auto`・`quantize`・`original`・`curve_override` が `null`、空の解析結果は `"phrases": []`、カラオケは `"analysis": null`
  - V2 `v2_round_trip_restores_notes_phrases_and_history`: V1 のプロジェクトと 2 版の履歴を開くと、ドキュメントと履歴が保存したものと等しい
  - V3 `history_writes_an_unchanged_phrase_once_and_shares_it_on_read`: 2 つの版で 2 番目のフレーズの音符 2 の `center.manual` だけが違う。 `history.bin` の `phrases` の数が 3、開くと 2 つの版の 1 番目のフレーズが `Arc::ptr_eq`
  - V4 `phrase_and_track_hashes_are_the_blake3_of_their_compact_json`: literal で書いたフレーズの JSON テキストとトラックの JSON テキスト (`phrases` はハッシュの配列) の blake3 が、`history.bin` の鍵と等しい
  - V7 `each_invalid_analysis_value_cannot_be_opened`: 表の各不正を 1 つずつ含む `project.json` → `CannotOpen`。 同じ不正を `versions[current]` 以外の版にだけ含む `history.bin` → 履歴なし。 境界: `src_end` == ソースのフレーム数 (48000) は開ける、48001 は不正。 `phrases: []` は開ける、`notes: []` は不正。 層の `base` が `null`・`confidence` が `null` は不正、`manual` の `null` は手動値なし。 `confidence` 1.5 → 1.0、−0.5 → 0.0、0.0 と 1.0 はそのまま。 未知のキーと `tags` の `"Unknown"` は無視して開ける。 音符の順序・重なりは、フレーズをまたいでも確かめる
  - `every_required_analysis_key_is_required`: `analysis`、`frames`・`next_note_id`・`phrases`、`notes`、音符の 12 個のキー、層の 3 個、タイミングの層の 4 個、`start`・`len` のどれか 1 つを除くと開けない
  - V8 `a_v1_project_opens_without_analysis_and_saves_as_v2`: 解析結果を持たない 2 版の履歴のプロジェクトを保存し `downgrade_to_v1` → 開ける、すべてのトラックが `analysis == None`、Undo で前の版に戻る、保存すると `schema_version` 2・ヘッダー 2
  - `the_default_migrations_have_current_version_2` (既存の `..._1` を改める)
- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-io` / Expected: FAIL
- [ ] **Step 3: 実装する** — DTO と書き出し、読むときの検査 (`track_from_json` で、`source` が分かったところで `src_end` を確かめる)、`parse_history` でフレーズを `HashMap<&str, Arc<Phrase>>` で共有、移行関数と `impl Default for Migrations`
- [ ] **Step 4: 意図した変更に当たる vox-io のテストを改める** — 「回答」の一覧のうち vox-io のもの。 golden の literal は feature doc の表から手で書き、エンコーダーの出力を貼り付けない
- [ ] **Step 5: 通ることを確かめる** — Run: `cargo test -p vox-io` / Expected: PASS
- [ ] **Step 6: コミットする** — `feat: project.json と history.bin を版 2 にし解析結果を保存する`

### Task 4: vox-core・vox-app を版 2 に合わせ、復旧・再生・文書を確かめる

**Files:**
- Modify: `crates/vox-core/src/autosave_tests.rs`、`crates/vox-core/src/project_tests.rs`、`crates/vox-core/src/recovery_tests.rs`、`crates/vox-core/src/null_tests.rs`、`crates/vox-app/src/app_tests/project.rs`、`crates/vox-app/src/app_tests/autosave.rs`
- Modify (食い違いがある場合だけ): `docs/tech-spec.md` の `### 音符（Note）`・`## 永続化`

**Interfaces:**
- Consumes: Task 1〜3 のすべて

- [ ] **Step 1: 失敗するテストを書く**
  - V9 `a_v1_autosave_session_recovers_like_a_v1_project`: 自動保存のセッションのフォルダの `project.json`・`history.bin` を `downgrade_to_v1` と同じ方法で版 1 にし、復旧すると開け、すべてのトラックが解析結果なし、Undo で前の版に戻る
  - V12 `notes_do_not_change_the_playback`: 歌ってみたボーカルのトラックに解析結果 (「テストで使う値」) を入れたドキュメントと入れないドキュメントで、再生用スナップショットの各トラックの値が等しく、エンジンの出力が `to_bits` で同じ (`null_tests.rs` の `assert_bit_identical` を使う)
- [ ] **Step 2: 失敗を確かめる** — Run: `cargo test -p vox-core` / Expected: V9 が FAIL (補助関数がない) か、V12 が通る場合はその旨を報告 (V12 は既存の設計で通りうる確認のテスト)
- [ ] **Step 3: 意図した変更に当たる vox-core・vox-app のテストを改める** — 「回答」の一覧のうち vox-core・vox-app のもの
- [ ] **Step 4: tech-spec と照らす** — `### 音符（Note）`・`## 永続化` と実装が食い違えば合わせる
- [ ] **Step 5: 全体の検査** — Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` / Expected: すべて成功。 f018 のヌルテストは期待値を変えずに通る
- [ ] **Step 6: コミットする** — `test: vox-core と vox-app のテストを保存形式の版 2 に合わせる`
