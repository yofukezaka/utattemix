# ガイドの ①-1〜①-3 と「補正」メニュー Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** f061 のピッチ補正を画面から使えるようにする (Issue #117、f062)。 対象は次の 4 か所である。
- ガイドの ①-1 (進み具合)
- ガイドの ①-2 (カラオケ音源の読み込みのボタン)
- ガイドの ①-3 (キー・補正の強さ・補正する・取り消す・結果の行・知らせ)
- 右ペインの「詳細」の `自動補正` の欄と、「補正」メニュー

**Architecture:**
- Task 1: vox-core に、解析のジョブの進捗を読む口を加える。 ガイドの ①-1 に進み具合を出し、①-2 を有効にする。 あわせて、`guide::show` の引数を `GuideView` にまとめる。
- Task 2: vox-app に `auto_correction` モジュールを新設する。 中身は、強さ、結果の行、知らせ、有効の条件の純粋な関数である。 ガイドの ①-3 を描き、`VoxApp` に補正の実行と結果の行の状態を置く。
- Task 3: 「詳細」に `自動補正` の欄を置き、選んだ音符への 2 つの操作をつなぐ。
- Task 4: 「補正」メニューの 2 つのサブメニューをつなぎ、文書を改める。

**Tech Stack:** Rust、egui 0.38、egui_kittest

**Spec:**
- feature doc (正本): `docs/superpowers/specs/2026-12-12-f062-guide-and-correction-ui.md`
- design doc: `docs/superpowers/specs/2026-12-12-phase2-auto-pitch-correction-design.md`
- Issue #117 (受け入れ条件 GC1〜GC13)

## Global Constraints

- **文言 (literal):** 次の文字列をそのまま使う。
  - ①-1 の解析中の文: `音符に分けています… <進捗>%`
  - ①-2・①-1 のボタン: `読み込む…`
  - ①-3 の部品: `キー`、`補正の強さ`、`弱い`、`ふつう`、`強い`、`補正する`、`補正を取り消す`
  - 結果の行 (補正):
    - `<targets> 個の音符を補正しました。手で直した <non_targets> 個はそのままです`
    - `non_targets` が 0 のときは、1 文目だけ: `<targets> 個の音符を補正しました`
  - 結果の行 (取り消し):
    - `<targets_with_auto> 個の音符の補正を取り消しました。手で直した <non_targets> 個はそのままです`
    - `non_targets` が 0 のときは、1 文目だけ。
  - 知らせ: `キーが変わりました。かけ直してください`、`解析し直しました。補正をかけ直してください`
  - 「詳細」の欄: 見出し `自動補正`、`補正率`、値 `<整数>%`、`選択中の音符を補正`、`選択中の音符の補正を消す`
  - 「補正」メニュー: `ボーカルを自動補正` の子は `全体を補正`・`補正を取り消す`、`補正を取り消す` の子は `自動補正`・`もっと補正`・`声の大きさ`・`バランスと音圧`
- **補正率:**
  - 強さの補正率は、弱い 0.5、ふつう 0.8、強い 1.0。
  - 「詳細」の補正率は、スライダーの値 ÷ 100。
  - 起動時は、強さが `ふつう`、スライダーが `80%`。
  - どちらもプロジェクトにもアプリの設定にも保存しない。 ドキュメントの差し替えでも変えない。
  - 強さとスライダーは別々の値である。
- **全体の補正の有効の条件:** 最後に commit した版について、`pitch_correction_counts` の `targets + non_targets >= 1`。
- **全体の取り消しの有効の条件:** `clearable >= 1`、または `Document::auto_pitch().is_some()`。
- **数を数える版:** 入力中の欄を確定した後、コマンドを適用する前の、`Session::committed_document()`。
- **結果の行:**
  - 補正・取り消しを押すたびに、新しい結果に替える。 ドキュメントが変わらず履歴が増えなくても出す。
  - 消すのは、Undo・Redo (履歴が実際に動いたとき) と、ドキュメントの差し替え (新規・開く・復旧) のときだけ。
  - 「詳細」の選んだ音符への操作と、ほかの編集では変えない。
- **知らせ:** 状態を持たず、毎フレーム、`committed_document()` の補正の記録から求める。
  - キーの知らせ: 記録があり、`record.key != doc.key()`。
  - 再解析の知らせ: 記録があり、`record.reanalyzed`。
  - 並びは、結果の行、キーの知らせ、再解析の知らせの順。
  - どれも右ペインの幅で折り返して全文を出す (`Label::wrap`)。
- **閉じる途中:** 閉じる処理の最中 (`self.flow.closing`) は、ガイドの補正のボタンと読み込みのボタンを無効にする。 「補正」メニューの項目も実行しない (`run_menu_outcome` の `.filter(|_| !closing)`)。
- **テストの書き方:**
  - 期待値は literal で書く。 境界は両側を確かめる。
  - 識別子は英語、コメントとテストのメッセージは日本語で書く。
  - 既存のテストの期待値 (literal) は、各 Task に挙げた「意図した変更」のほかは変えない (GC12)。
  - テストの補助関数の直しは、期待値の変更に当たらない。
  - 期待値を変えたテストは、名前と理由を報告に一覧で書く。

## 決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **進捗を読む口:**
   - `JobHost` に、次の関数を足す。 `any_active_of` と同じ条件 (キャンセル要求済みを除く) で、最初に合うエントリの `percent` を返す。
     ```rust
     pub(crate) fn active_percent_of<D: JobDefinition>(&self, matches: impl Fn(&D) -> bool) -> Option<u8>
     ```
   - `Session` に `pub fn analysis_percent(&self, track: TrackId) -> Option<u8>` を足す。
   - ステータス表示の行と同じ `entry.percent` を読む。
   - `JobStatus` は変えない (構築する箇所が多いため)。
2. **行の高さと部品:**
   - ①-2 は、題の行 28 px と、ボタンの行 28 px。 ボタンの左端は題の左端 (`title_left`) に合わせる。 ①-1 の結果の行と同じ作りにする。
   - ①-3 は、①-4 (`show_manual_step`) と同じ型にする: 題の行 28 px、子 Ui (左右 8 px、`item_spacing` (6,6)、上から下)、最後に `MANUAL_BOTTOM_PADDING` 8 px を `allocate_rect`。
   - 強さの 3 つは `ui.selectable_value` (トグルのボタン) で並べる。 選んでいるものは、egui の選択の背景で描き、アクセシビリティの `selected` が真になる。
   - 子 Ui の行は次の 5 つ。
     - キーの行: `horizontal`
     - 強さの行: `horizontal_wrapped`
     - ボタンの行: `horizontal_wrapped`
     - 結果の行: `Label::wrap`
     - 知らせ: `Label::wrap`
3. **キーの選択の共有:**
   - `toolbar::key_select(ui, current) -> Option<Option<MusicalKey>>` を `pub(crate)` にして、①-3 からも呼ぶ。
   - 選んだら、`GuideOutput.key_choice` で返し、`run_toolbar_command(ToolbarCommand::SetKey(key))` で実行する。
   - 表示する値は、どちらも `self.session.document().key()`。
4. **`guide::show` の引数:** 次の形にまとめる。 clippy の `too_many_arguments` を避けるためである。
   ```rust
   pub fn show(ui, rect, open: &mut GuideStage, view: GuideView<'_>) -> GuideOutput
   ```
   - `GuideView<'a> { cover: CoverVocalStep, load_enabled: bool, snap_to_semitone: &'a mut bool, scale: &'a ScaleView, correction: CorrectionView<'a> }`。 `correction` は Task 2 で足す。
   - `GuideOutput` に足す項目:
     - `karaoke_load_requested: bool` (Task 1)
     - `key_choice: Option<Option<MusicalKey>>` (Task 2)
     - `correction: Option<CorrectionRequest>` (Task 2)
   - `VoxApp.guide_load_requested` を `Option<TrackRole>` にし、`show_dialogs` に渡す。
5. **「詳細」の欄:**
   - `crates/vox-app/src/note_section.rs` の「音符」の欄の下に、`auto_correction_section::show` (新設 `crates/vox-app/src/auto_correction_section.rs`) の欄を置く。
   - 欄の高さは `AUTO_CORRECTION_SECTION_HEIGHT: f32 = 112.0` に固定する。
   - 上端に `theme::BORDER` の 1 px 線を引き、見出し `RichText::new("自動補正").strong()` を置く。 `PADDING` 8、`item_spacing` (6,6) は「音符」の欄と同じ。
   - 行の並び:
     - 補正率の行: 文字 `補正率`、`egui::Slider::new(&mut percent, 0..=100).step_by(1.0).show_value(false)`、値のラベル `<percent>%`
     - ボタン 2 つ: 上から下に 1 つずつ
   - 右ペインの割り付けは、下から `自動補正` の欄、`音符` の欄、残りにインスペクターの順。 2 つの欄の高さの和を、`rects.content.height()` までに抑える。
   - スライダーは f054 の部品を使わない。 f054 の部品は 0〜200% 固定で、`NoteScaleKind` の文言が固定のためである。 egui の `Slider` でコマンドを出さず、UI 状態の値 (`u8`) を直接書き換える。 アクセシビリティの名前は `補正率` にする。
6. **結果の行の状態:**
   - `VoxApp` に次の 3 つを足し、`with_parts` で既定を入れる。
     - `correction_strength: CorrectionStrength`
     - `correction_percent: u8`
     - `correction_result: Option<CorrectionResult>`
   - 消す処理は 2 か所に置く。
     - `run_edit_action` の Undo と Redo の腕。 `session.undo()`/`redo()` が真を返したとき。
     - `reset_for_replacement`。
   - テスト用のアクセサ `#[cfg(test)] pub fn correction_strength()`・`correction_percent()`・`correction_result_text() -> Option<String>` を足す。
7. **「補正」メニューの親の項目:** 「ボーカルを自動補正 ▸」と「補正を取り消す ▸」は、「解析し直す ▸」と同じく、いつでも開ける (`menu_items::submenu`)。 有効・無効は子の項目で示す。
8. **確かめる手段:** すべて `cargo test`。
   - vox-core: `session_tests.rs` または `job.rs` のテスト。
   - vox-app の純粋な関数: `auto_correction.rs` のユニットテスト。
   - 画面: `crates/vox-app/src/app_tests/` (egui_kittest)。 新しいテストは `app_tests/auto_correction.rs` に置く。 ①-1・①-2 は既存の `app_tests/guide.rs` に置く。

## Review Focus

1. **同じ強さで 2 回押す:** 2 回目は履歴が増えないが、結果の行は (同じ文で) 出る。 押す前の結果の行が別の文なら、新しい文に替わる。
2. **閉じる途中:** ガイドの補正のボタンは無効で、「補正」メニューの全体の補正・取り消しを選んでも、ドキュメントと結果の行が変わらない。
3. **ほかの編集の後の Undo:** 補正した後に別の編集 (例: 音符を無音にする) をして Undo すると、補正の値は残るが、結果の行は消える (Undo で消す規則)。
4. **選択が表示対象と違うトラック:** 「詳細」の 2 つのボタンは、選んだ音符が表示対象のトラックのものでなければ無効。 既存の `selected_notes_command` と同じ条件にする。
5. **キーの選択の重複:** ガイドの ①-3 のキーの選択と、ツールバーのキーの選択が同じ画面にある。 その状態で、既存の `app_tests/key_select.rs` の K1〜K8 が期待値を変えずに通る。

---

### Task 1: 解析の進捗の口と、ガイドの ①-1・①-2

**Files:**
- Modify: `crates/vox-core/src/job.rs`、`crates/vox-core/src/session.rs` (+ そのテスト)
- Modify: `crates/vox-app/src/guide.rs`、`crates/vox-app/src/app.rs`
- Test: `crates/vox-app/src/app_tests/guide.rs`、`crates/vox-app/src/app_tests/guide_manual_step.rs`

**Interfaces:**
- Produces:
  - `Session::analysis_percent(&self, track: TrackId) -> Option<u8>`
  - `CoverVocalStep::Analyzing { percent: u8 }`
  - `guide::GuideView<'a>` (この Task では `cover`・`load_enabled`・`snap_to_semitone`・`scale` を持つ)
  - `GuideOutput.karaoke_load_requested: bool`
  - `VoxApp.guide_load_requested: Option<TrackRole>`

- [ ] **Step 1: vox-core の失敗するテストを書く。** テスト名は `analysis_percent_reads_the_running_job_of_the_track`。
  - 解析のジョブの進捗を 0 にしたとき、`analysis_percent(track) == Some(0)` で、`jobs()` の同じジョブの `percent` と等しい。
  - 進捗を 100 にしたとき、`Some(100)`。
  - 別のトラックは `None`。
  - ジョブが終わった後は `None`。
  - キャンセル要求済みのジョブは `None` (`analysis_running` と同じ)。
  - 進捗を外から決める方法は、既存の解析のテスト (`session_tests.rs` の JobStatus の箇所) に合わせる。
- [ ] **Step 2: テストを走らせ、失敗することを確かめる。** `cargo test -p vox-core analysis_percent`。
- [ ] **Step 3: `JobHost::active_percent_of` と `Session::analysis_percent` を実装する。**
- [ ] **Step 4: ①-1・①-2 の失敗するテストを書く。** 置き場所は `app_tests/guide.rs`。
  - **`gc1_analyzing_text_shows_the_same_percent_as_the_status_row`:** `HoldingEstimator` で解析を止めた間、①-1 の文が `format!("音符に分けています… {p}%")` になる。 `p` は、ステータス表示の行の文 (`解析しています: <名前> <p>%`) から読んだ値。 解析を進めて終えると `音符に分けました（2 個）` (音符の数は fixture に合わせた literal) になる。 読み込みのボタンは、どちらの間も出る。
  - **`gc2_karaoke_step_has_only_the_load_button`:**
    - ①-2 の題と丸は有効の色 (`theme::TEXT`)。
    - 題の下の行に、押せる部品は `読み込む…` だけで、①-2 の済みの印と文はない。
    - 押すと、役割がカラオケ音源のファイルの選択が開く。 開く経路は、「トラック」>「カラオケ音源を読み込む…」と同じダイアログの要求で確かめる。 既存のテストに、メニューからの読み込みのダイアログを確かめる補助があれば使う。
    - カラオケ音源を読み込んだ後も、①-2 の行は同じ (テンポとキーの結果は出ない)。
    - 閉じる途中は、`読み込む…` が無効。
- [ ] **Step 5: テストを走らせ、失敗することを確かめる。**
- [ ] **Step 6: 実装する。**
  - `cover_vocal_step` は、`session.analysis_percent(target)` が `Some(p)` なら `Analyzing { percent: p }` を返す。
  - ①-2 は `show_karaoke_step` を足す (`guide.rs` の 229〜235 行の分岐)。
  - `guide::show` の引数を `GuideView` にまとめる (決めたこと 4)。
  - app.rs で `karaoke_load_requested` を `Some(TrackRole::Karaoke)` にして、`show_dialogs` に渡す。
- [ ] **Step 7: 意図した変更として、既存のテストの期待値を改める。**
  - `p8_only_the_open_stage_steps_are_shown_disabled`: 手順 2 を有効にし、押せる部品に ①-2 の `読み込む…` を加える。 手順 3 はまだ無効のまま (Task 2 で改める)。
  - `j12_no_vocal_shows_the_number_and_load_button`: 手順 2 の無効の値。
  - `j12_running_analysis_shows_analyzing_even_when_analysis_exists` ほか、解析中の文を見るテスト: 文の期待値だけ。
  - `dg5_opening_basic_shows_step_4_contents_in_order`: 手順 2 の丸の色と、押せる部品の並び。
  - 手順 2 の行が増えたため、位置の期待値が動くテストは、動いた分だけを改める。 名前と理由を報告に書く。
- [ ] **Step 8: 確かめる。** `cargo test --workspace` で FAILED が 0、`cargo clippy --workspace --all-targets -- -D warnings` が警告なし、`cargo fmt --all` を通す。
- [ ] **Step 9: コミットする。** メッセージ: `feat: ガイドの ①-1 に進み具合を出し ①-2 を有効にする (f062)`

### Task 2: ①-3 の補正・取り消し・結果の行・知らせ

**Files:**
- Create: `crates/vox-app/src/auto_correction.rs` (+ `lib.rs` か `main.rs` の `mod`)
- Modify: `crates/vox-app/src/guide.rs`、`crates/vox-app/src/toolbar.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/menu.rs` (`run_edit_action`)、`crates/vox-app/src/app/project_flow.rs` (`reset_for_replacement`)
- Test: `crates/vox-app/src/auto_correction.rs` の `#[cfg(test)]`、`crates/vox-app/src/app_tests/auto_correction.rs` (新設)、`app_tests/guide.rs`・`guide_manual_step.rs`

**Interfaces:**
- Consumes:
  - `vox_core::{pitch_correction_counts, PitchCorrectionCounts, Command, Document, MusicalKey, AutoPitchRecord}`
  - Task 1 の `GuideView`・`GuideOutput`
- Produces (`auto_correction.rs`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum CorrectionStrength { Weak, #[default] Normal, Strong }`。 `pub const ALL: [CorrectionStrength; 3]`、`pub fn amount(self) -> f64`、`pub fn label(self) -> &'static str` を持つ。
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum CorrectionResult { Applied { targets: usize, non_targets: usize }, Cleared { cleared: usize, non_targets: usize } }`。 `pub fn text(self) -> String` を持つ。
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum CorrectionRequest { Apply, Clear }`
  - `pub const KEY_CHANGED_NOTICE: &str`、`pub const REANALYZED_NOTICE: &str`
  - `pub fn notices(doc: &Document) -> Vec<&'static str>`
  - `pub fn can_apply(counts: PitchCorrectionCounts) -> bool`
  - `pub fn can_clear(counts: PitchCorrectionCounts, doc: &Document) -> bool`
  - `pub fn default_percent() -> u8` (80)。 Task 3 が使う。
- Produces (`VoxApp`):
  - `pub(crate) fn run_correction(&mut self, request: CorrectionRequest)`。 処理の順は次のとおり。
    1. `commit_pending_input`
    2. `committed_document` で数える
    3. `session.apply`
    4. `correction_result` を置く
  - `pub(crate) fn correction_enabled(&self) -> (bool, bool)`。 (`can_apply`, `can_clear`) を `committed_document` から求める。 Task 4 のメニューも使う。
  - フィールド `correction_strength`・`correction_percent`・`correction_result`。 テスト用のアクセサは、決めたこと 6 のとおり。
  - `toolbar::key_select` を `pub(crate)` にする。
  - `GuideView.correction: CorrectionView<'a> { key: Option<MusicalKey>, strength: &'a mut CorrectionStrength, can_apply: bool, can_clear: bool, result: Option<String>, notices: Vec<&'static str> }`
  - `GuideOutput.key_choice`、`GuideOutput.correction`

- [ ] **Step 1: 純粋な関数の失敗するテストを書く** (`auto_correction.rs`)。
  - `strength_amounts_and_labels`: 3 つの強さの補正率は、弱い 0.5、ふつう 0.8、強い 1.0。 文言は、弱い `弱い`、ふつう `ふつう`、強い `強い`。 既定は `Normal`。
  - `applied_text_with_and_without_hand_edited_notes`:
    - `Applied{targets: 5, non_targets: 3}` → `5 個の音符を補正しました。手で直した 3 個はそのままです`
    - `{5, 1}` → 2 文目は `手で直した 1 個はそのままです`
    - `{5, 0}` → `5 個の音符を補正しました`
  - `cleared_text_with_and_without_hand_edited_notes`: 取り消しで同じく 0 と 1 の両側。
  - `notices_follow_the_record`。 補正の記録と `doc.key()` の組み合わせごとに、次を返す。

    | 補正の記録 | `doc.key()` | 返す値 |
    | --- | --- | --- |
    | `None` | 何でも | `[]` |
    | `{C major, false}` | C major | `[]` |
    | `{C major, false}` | D major | `[KEY_CHANGED_NOTICE]` |
    | `{None, false}` | C major | `[KEY_CHANGED_NOTICE]` |
    | `{C major, true}` | C major | `[REANALYZED_NOTICE]` |
    | `{C major, true}` | D major | `[KEY_CHANGED_NOTICE, REANALYZED_NOTICE]` |

  - `apply_and_clear_conditions`:
    - `can_apply`: `targets + non_targets` が 0 のとき偽、1 のとき真。 `targets` 0・`non_targets` 1 でも真。
    - `can_clear`: 次の 3 つを確かめる。
      - `clearable` 0 で記録が `None` → 偽
      - `clearable` 1 で記録が `None` → 真
      - `clearable` 0 で記録が `Some` → 真
- [ ] **Step 2: テストを走らせ、失敗することを確かめ、`auto_correction.rs` を実装し、テストが通ることを確かめる。**
- [ ] **Step 3: 画面の失敗するテストを書く** (`app_tests/auto_correction.rs`)。 補正の対象の 6 種の音符を持つ fixture を作る。
  - 6 種: 手の値なし、手で音高を直した、無音、描いたカーブ、揺れの倍率だけを直した、境界の印だけ。
  - 2 つの歌ってみたボーカルのトラックに入れられるようにする。 既存の `install_analysis_on` と、`vocal_editor.rs` の音符の補助を使う。
  - **`gc3_step_3_lists_key_strength_and_buttons_in_order`:**
    - ①-3 の題と丸が有効の色。
    - 上から次の順に並ぶ: `キー` とキーの選択、`補正の強さ` と `弱い`・`ふつう`・`強い`、`補正する`・`補正を取り消す`。
    - タイミングの補正量の部品はない。
    - 起動直後は `ふつう` だけが selected。
  - **`gc4_step_3_key_select_and_toolbar_show_the_same_key`:**
    - ①-3 で `D major` を選ぶと、ツールバーの表示が `D major` になり、履歴が 1 増える。
    - ツールバーで `キーなし` を選ぶと、①-3 の表示も `キーなし` になる。
    - ガイドの中のキーの選択だけを取る補助を足す。
  - **`gc5_apply_counts_and_replaces_with_the_new_strength`:**
    - 2 トラックで、手で直した音符が 3 つ (手で音高を直した・無音・描いたカーブ) あり、揺れの倍率だけを直した音符がある。
    - `強い` で `補正する` を押すと、両方のトラックの対象の音符の `center.auto` が、補正率 1.0 の値 (literal) になる。 結果の行は `<N> 個の音符を補正しました。手で直した 3 個はそのままです` で、履歴が 1 増える。 `N` は、揺れの倍率だけの音符を含む literal にする。
    - `弱い` にして押すと、補正率 0.5 の値に置き換わる。
    - 手で直した音符がない fixture では、2 文目がない。
  - **`gc5_apply_is_disabled_without_notes`:**
    - 解析結果を持つ歌ってみたボーカルがないとき、`補正する` は無効。
    - 解析結果があり音符が 0 個のときも無効。
    - 音符が 1 個のときは有効。
  - **`gc6_clear_enabled_conditions_and_text`:** 次の境界を両側で確かめる。
    - 消せる値の 0 個と 1 個。
    - 補正の値を持つのが、手で音高を直した音符だけ (有効)、無音の音符だけ (有効)、描いたカーブの音符だけ (無効) のとき。
    - 記録の有無。
    - 押した後の結果の行と、履歴 1 段。
  - **`gc6_clear_after_zero_percent_selected_notes_counts_two`:** `run_correction` を通さず、`Command::ApplyPitchCorrectionToNotes { amount: 0.0 }` を 2 つの音符に適用した後、`補正を取り消す` が有効で、結果の行の数が 2。 「詳細」の欄は Task 3 なので、ここではコマンドで状態を作る。
  - **`gc7_notices_appear_and_disappear`:**
    - 補正の後にキーを変えると、キーの知らせが出る。
    - 次のどれでも消える: `補正する`、`補正を取り消す`、キーを元に戻す、キーの変更の Undo。
    - 再解析で補正の値が消えると、再解析の知らせが出る。 `補正する`・`補正を取り消す`・Undo で消える。
    - 両方そろうと、結果の行、キーの知らせ、再解析の知らせの順に並ぶ (y の昇順)。
    - 記録がなければ、キーを変えても出ない。
  - **`gc8_result_row_lifetime_and_wrapping`:**
    - 結果の行は、選んだ音符への操作 (無音にする) と手の編集の後も残る。
    - Undo・Redo・新規・開く・復旧の後に消える。
    - 右ペインを最小の幅にしても、結果の行と 2 つの知らせの文が省略されずに全文で出る。 描いた文字に `…` を含まず、文の全文が描いた文字の連結に含まれる。
  - **`gc11_strength_survives_new_and_open_but_not_restart`:** この Task で確かめるのは強さの部分だけである。
    - `弱い` にした後、新規・開くの後も `弱い` のまま。
    - 新しい `Fixture` (起動し直し) は `ふつう`。
  - **Review Focus 1〜3 のテスト:**
    - `same_strength_twice_keeps_history_and_shows_the_row`
    - `closing_disables_correction_buttons`
    - `undo_of_another_edit_clears_the_result_row`
- [ ] **Step 4: テストを走らせ、失敗することを確かめる。**
- [ ] **Step 5: 実装する。**
  - ①-3 は `show_correction_step` を足す (決めたこと 2)。
  - `VoxApp` には次を足す。
    - フィールドと `run_correction`・`correction_enabled`
    - app.rs のガイドの腕で、`key_choice` を `run_toolbar_command(SetKey)` に、`correction` を `run_correction` につなぐ
    - `run_edit_action` と `reset_for_replacement` で結果の行を消す
- [ ] **Step 6: 意図した変更として、既存のテストの期待値を改める。**
  - `p8_only_the_open_stage_steps_are_shown_disabled`: 手順 3 を有効にし、①-3 の部品を押せる部品に加える。
  - `j12_no_vocal_shows_the_number_and_load_button`: 手順 3 の無効の値。
  - `dg5_opening_basic_shows_step_4_contents_in_order`: 手順 3 の丸の色と、押せる部品の並び。
  - ①-3 の行が増えたため、位置の期待値が動くテスト (`dg5_*`・`dg7_*`・`dg8_*`・`p8_*`) は、動いた分だけを改める。 名前と理由を報告に書く。
  - `guide_step_titles`・`guide_result_text` などの補助は、①-3 のラベルを除くように直してよい。
- [ ] **Step 7: 確かめる。** `cargo test --workspace` で FAILED が 0。 `app_tests/key_select.rs` の K1〜K8 は、期待値を変えずに通る (Review Focus 5)。 clippy と fmt も通す。
- [ ] **Step 8: コミットする。** メッセージ: `feat: ガイドの ①-3 で補正と取り消しをできるようにする (f062)`

### Task 3: 「詳細」の `自動補正` の欄

**Files:**
- Create: `crates/vox-app/src/auto_correction_section.rs`
- Modify: `crates/vox-app/src/app.rs` (「詳細」の割り付け)、`crates/vox-app/src/app/note_ops.rs`
- Test: `crates/vox-app/src/app_tests/auto_correction.rs`

**Interfaces:**
- Consumes:
  - Task 2 の `correction_percent`・`default_percent`
  - `Command::{ApplyPitchCorrectionToNotes, ClearPitchCorrectionOfNotes}`
  - `Note::keeps_pitch_correction_on_clear`
- Produces:
  - `auto_correction_section::show(ui, rect, percent: &mut u8, can_apply: bool, can_clear: bool) -> AutoCorrectionOutput { apply: bool, clear: bool }`
  - `AUTO_CORRECTION_SECTION_HEIGHT: f32 = 112.0`
  - `VoxApp` に、選んだ音符への 2 つの操作 (`note_ops.rs` の既存の型に合わせる) と、2 つの有効の判定を足す。
    - 補正の有効の条件: 表示対象のトラックについて、`selection.notes.target() == Some(track)` で、`ids()` が空でない。
    - 消すの有効の条件: 選んだ音符のうち、`center.auto.is_some() && !keeps_pitch_correction_on_clear()` の音符が 1 つ以上ある。
    - 補正は `ApplyPitchCorrectionToNotes { track, notes: ids().clone(), amount: percent as f64 / 100.0 }`、消すは `ClearPitchCorrectionOfNotes { track, notes }` を 1 回だけ適用する。
    - トランザクション中は、既存の `set_selected_notes_muted` と同じく何もしない。

- [ ] **Step 1: 失敗するテストを書く。**
  - **`gc9_section_layout_and_slider_range`:**
    - 「詳細」を出すと、「音符」の欄の下に、見出し `自動補正`、`補正率`、スライダー、`80%`、`選択中の音符を補正`、`選択中の音符の補正を消す` が、上から順に並ぶ。
    - 欄は右ペインの下端に収まる。 右ペインを最小の幅にしても、2 つのボタンの右端が右ペインの内側にある。
    - スライダーをキーで操作したとき、次のとおりに動く。
      - 0% で左へ動かすと 0% のまま。
      - 100% で右へ動かすと 100% のまま。
      - 1 回で 1% 動く (例: 80% → 81%)。
    - スライダーを動かしても、履歴は増えない。
  - **`gc9_selected_notes_get_their_own_amount_then_the_global_apply_replaces_it`:**
    1. `ふつう` で全体を補正する。
    2. 2 つの音符を選び、スライダーを 30% にして `選択中の音符を補正` を押す。 その 2 つだけが補正率 0.3 の値 (literal) になり、ほかは 0.8 のまま。 履歴は 1 増える。
    3. `補正する` を押すと、2 つも 0.8 の値になる。
  - **`gc9_button_enabled_conditions`:** 次の境界を両側で確かめる。
    - 選んだ音符の 0 個と 1 個で、`選択中の音符を補正` が無効と有効。
    - `選択中の音符の補正を消す` は、補正の値を持ち、描いたカーブのない音符を選んだときだけ有効。 選ぶ音符が、手で音高を直した音符だけ、無音の音符だけなら有効。 描いたカーブの音符だけなら無効。 補正の値のない音符だけなら無効。
    - Review Focus 4: 選んだ音符が表示対象と違うトラックのものなら、どちらも無効。
  - **`gc9_clear_of_selected_notes_keeps_the_result_row`:** `選択中の音符の補正を消す` を押しても、①-3 の結果の行は変わらない。
  - **`gc11_percent_survives_new_and_open_and_is_independent`:**
    - スライダーを 50% にした後、新規・開くの後も 50%。 新しい `Fixture` は 80%。
    - 強さを変えても、スライダーの値は変わらない。 その逆も同じ。
- [ ] **Step 2: テストを走らせ、失敗することを確かめる。**
- [ ] **Step 3: 実装する** (決めたこと 5)。
- [ ] **Step 4: 意図した変更を確かめる。** 「詳細」の割り付けが変わる。 「音符」の欄とインスペクターの位置を読む既存のテストが落ちたら、動いた分だけ期待値を改め、名前と理由を報告に書く。
- [ ] **Step 5: 確かめる。** `cargo test --workspace` で FAILED が 0。 clippy と fmt も通す。
- [ ] **Step 6: コミットする。** メッセージ: `feat: 「詳細」に選んだ音符の自動補正の欄を置く (f062)`

### Task 4: 「補正」メニューと文書

**Files:**
- Modify: `crates/vox-app/src/app/menu.rs`
- Modify: `docs/spec.md`、`docs/glossary.md`、`README.md`
- Test: `crates/vox-app/src/app_tests/menu.rs`、`crates/vox-app/src/app_tests/auto_correction.rs`

**Interfaces:**
- Consumes: Task 2 の `run_correction`・`correction_enabled`
- Produces: `CorrectionAction::{ApplyAll, ClearAll}`

- [ ] **Step 1: 失敗するテストを書く。**
  - **`gc10_menu_apply_and_clear_match_step_3`:**
    - 「補正」>「ボーカルを自動補正」の子は `全体を補正`・`補正を取り消す`。
    - 有効・無効が ①-3 の 2 つのボタンと同じ。 補正がない状態と、補正した後の状態の両方で確かめる。
    - `全体を補正` を押すと、①-3 で選んでいる強さで補正される。 強さ 3 つのそれぞれで、`center.auto` の literal の値、履歴 1 段、結果の行を確かめる。
    - `補正を取り消す` を押すと、①-3 の `補正を取り消す` と同じ結果になる。
  - **`gc10_undo_submenu_auto_correction_clears`:**
    - 「補正を取り消す」>「自動補正」が、①-3 の `補正を取り消す` と同じ条件で有効になる。
    - 押すと、同じ取り消しの結果 (補正の値、履歴 1 段、結果の行) になる。
    - `もっと補正`・`声の大きさ`・`バランスと音圧` は無効。
  - **`gc10_closing_does_not_run_menu_corrections`** (Review Focus 2): 閉じる途中の `run_menu_outcome` では、ドキュメントと結果の行が変わらない。
- [ ] **Step 2: テストを走らせ、失敗することを確かめる。**
- [ ] **Step 3: 実装する。**
  - `correction_menu` で、先頭の `disabled_item("ボーカルを自動補正")` を `menu_items::submenu(ui, "ボーカルを自動補正", &[("全体を補正", can_apply), ("補正を取り消す", can_clear)])` にする。
  - `disabled_submenu("補正を取り消す", ..)` を `submenu(ui, "補正を取り消す", &[("自動補正", can_clear), ("もっと補正", false), ("声の大きさ", false), ("バランスと音圧", false)])` にする。
  - `run_menu_outcome` で、`ApplyAll`・`ClearAll` を `run_correction` につなぐ。
  - `correction_menu` のコメントを直す。
- [ ] **Step 4: 意図した変更として、既存のテストの期待値を改める。**
  - `m2_correction_menu_items`: `popup_disabled_labels` から `ボーカルを自動補正` と `補正を取り消す` を除く。 2 つは、いつでも開けるサブメニューになったため。 並びと区切り線は変えない。
  - `m7_disabled_items_do_nothing`: `DISABLED_ITEMS` から `("補正", "ボーカルを自動補正")`・`("補正", "補正を取り消す")` を除いて 15 個にする。 `DISABLED_SUBMENU_CHILDREN` から `補正を取り消す` を除く。
  - これらの直しは、feature doc の「意図した変更」の表の「この 2 項目だけを改める」に当たる。
- [ ] **Step 5: 文書を改める** (feature doc の `### 文書`)。
  - `docs/spec.md` の `## 画面`: 「インスペクター、補正率の操作、…」の文を改め、補正率のスライダーは「詳細」に、3 段階の強さはガイドの ①-3 に置く形にする。
  - `docs/spec.md` の `## ガイド`: 次を書く。
    - ①-1 の進み具合
    - ①-2 の読み込みのボタン
    - ①-3 の中身 (キー、補正の強さ、2 つのボタン、結果の行、2 つの知らせ)
    - ①-2 の「テンポとキーを自動で判定し、歌い出しを補正する」と、自動補正の手順の「ピッチとタイミングの補正量を選び」は、そのまま残す。
  - `docs/glossary.md`:
    - 補正の強さ (`CorrectionStrength`、弱い・ふつう・強い)、結果の行 (`CorrectionResult`)、2 つの知らせ (`KEY_CHANGED_NOTICE`・`REANALYZED_NOTICE`) の行を加える。
    - ガイドの ①-1 の状態の行に、進捗を足す。
    - `GuideOutput` の行を改める。
  - `README.md` の `> **開発状況**` の行: 「音符の編集、自動補正、WAV書き出しはまだ使えません」を改める。
    - 今使える機能を書く: 音符の編集と、お手本なしのピッチ補正 (キーを選んで全体・選んだ音符に補正をかける)。
    - WAV 書き出しがまだ使えないことは残す。
    - Phase の表は変えない。
- [ ] **Step 6: 確かめる。** `cargo test --workspace` で FAILED が 0。 clippy と fmt も通す。 README に「自動補正」が使えないという記述が残っていないことを、`grep -n "自動補正" README.md` で確かめる (GC13)。
- [ ] **Step 7: コミットする。** メッセージは 2 つ。
  - `feat: 「補正」メニューから全体を補正・取り消しできるようにする (f062)`
  - `docs: ガイドの ①-1〜①-3 と補正の欄の仕様と用語を書く (f062)`
