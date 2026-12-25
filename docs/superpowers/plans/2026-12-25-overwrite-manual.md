# 手で直した値の上書き Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「補正」メニューの `手で直した音符も補正する…` から、確認のうえで、手で直した値を消して補正し直せるようにする (Issue #272)。

**Architecture:** vox-core に、手の値を消してから補正を書く 2 つのコマンドと、消した後の版から計画を求める 2 つの口を足す。 消すことと補正は、音符ごとに 1 回の書き換えで行う。 vox-app は、メニューの項目と `egui::Modal` の確認の画面を足し、今の補正と同じ所に結果を出す。

**Tech Stack:** Rust (vox-model、vox-core、vox-app、egui 0.38.0)。 依存は増やさない。

**Spec:** `docs/superpowers/specs/2026-12-22-f143-overwrite-manual.md` (検証項目 F1〜F10)。 規則と文の正本は `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` の `### 手で直した値の上書き`・`### 文言`。

## Global Constraints

- 文は 1 字も変えない (全角・半角を含む)
  - メニュー: `手で直した音符も補正する…`
  - 題: `手で直した音符も補正しますか？`
  - 説明: `手で直した音の高さ・カーブ・揺れ・ふらつき・開始位置・長さを消して、自動で補正し直します。無音、発音位置の修正、分割と結合はそのまま残ります。「元に戻す」で戻せます。`
  - 対象: `すべての音符（手で直した音符 <数> 個）`、`選んだ音符（手で直した音符 <数> 個）`
  - ボタン: `消して補正する`、`キャンセル`
- 消す値: `center.manual`、`modulation_scale.manual`、`drift_scale.manual`、`curve_override`、`timing.manual`、`center.auto`、`pitch_correction_held`。 残す値: `muted`、`boundaries_edited`、`src`、`gain_db`、`timing.quantize` (補正の計画が書き換える分を除く)
- 「手で直した音符」の数は、`center.manual`・`curve_override`・`modulation_scale.manual`・`drift_scale.manual`・`timing.manual` のどれかを持つ音符の数。 `Note::is_hand_edited`・`Note::has_manual_edit` とは範囲が違い、この 2 つは変えない
- 1 回の上書きは 1 つの履歴。 トランザクションの最中と閉じる処理の最中は働かない
- ふつうの補正 (`ApplyPitchCorrection`・`ApplyPitchCorrectionToNotes`) の動きと、その既存のテストの期待値は変えない。 変えてよい既存の期待値は、「補正」メニューの項目の並びだけ
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 識別子は英語、コメントと文書は日本語。 秘密情報・個人のパス・曲名をコミットしない。 コミットは `<種別>: <日本語の要約>`。 素の `git stash` を使わない。 プッシュしない
- #279 (WAV 書き出し) と #282 には手を付けない

## 計画で決めたこと

`## 実装計画で決めること` への答え。 選択肢と理由は `docs/thoughts/2026-12-25-f143-plan-decisions.md` に書く。

- **コマンド**: 今のコマンドは広げず、`OverwriteManualEdits` と `OverwriteManualEditsOfNotes` を足す。 中身は今の補正と同じ関数に「先に手の値を消すか」を渡して共有する
- **消した後の版**: 音符 1 つの手の値を消す `note_edit::clear_manual_edits` を作り、`reset_to_analysis` (`ResetNotesToAnalysis`)、コマンド、計画のための版の 3 つで共有する。 音源が登録簿にないトラックは補正できないので、手の値も消さない
- **数え直して対象が 0 個になったとき**: 選ばれている対象は変えず、`消して補正する` を押せなくする。 `選んだ音符` から `すべての音符` へ黙って移すと、消す範囲が広がるためである。 画面は開いたままで、もう一方を選ぶか、閉じられる
- **数の求め方**: 開いている間は描画のたびに最後に確定した版から数える。 版の比べは持たない
- **画面の幅と間隔**: 中身の幅は 440 px まで。 題・説明・対象・ボタンの間は、今の確認の画面と同じ 8 px
- **テストの置き場所**: `crates/vox-model/src/analysis.rs`、新規 `crates/vox-core/src/overwrite_tests.rs`、新規 `crates/vox-app/src/app_tests/overwrite_manual.rs`

## Review Focus

- 画面を開いている間に、選んでいた音符が解析の反映で消えた場合: 対象は `選んだ音符` のまま 0 個になり、`消して補正する` は押せない (Task 2)
- 保存の後に「新規」が進み、画面を開いたままプロジェクトが差し替わった場合: 画面は閉じ、新しいプロジェクトには何もしない (Task 2)
- 画面を開いている間にウィンドウを閉じようとした場合: ほかの確認の画面と同じく、閉じる要求を取り消す (Task 2)
- ふつうの補正を何度かかけて高さが `center.manual` に固定された音符: 上書きすると、固定した高さも消えて補正される (Task 1)
- 解析のフレームの値がないトラック: 手の値を消し、音高だけを補正し、自動の値と記録は変えない (Task 1)

---

### Task 1: vox-core のコマンドと計画

**Files:**
- Modify: `crates/vox-model/src/analysis.rs`、`crates/vox-core/src/note_edit.rs`、`pitch_correction.rs`、`command.rs`、`correction_plan.rs`、`session.rs`、`lib.rs`。 コマンドの種類を並べる既存のテスト (`note_targets_tests.rs`、`command.rs` のテストなど) にも 2 つを足す
- Create: `crates/vox-core/src/overwrite_tests.rs` (`correction_plan_tests.rs` の `Song` などの組み立ては `pub(crate)` にして共有し、写さない)
- Docs: `docs/tech-spec.md` (コマンド、計画の口)、`docs/glossary.md` (上書き、2 つのコマンド、計画の口)

**Interfaces:**
- Produces:

```rust
// vox-model
impl Note { /// 上書きで消す手の値を 1 つ以上持つか
    pub fn has_overwritable_edit(&self) -> bool; }

// note_edit.rs。 reset_to_analysis は、これに無音と自動の値を消すことを足したものにする
pub(crate) fn clear_manual_edits(note: &mut Note);

// command.rs。 setting_target は None、clears_alignment_reports は true
Command::OverwriteManualEdits { amount: f64, timings: Vec<(TrackId, TimingCorrection)> },
Command::OverwriteManualEditsOfNotes { track: TrackId, notes: BTreeSet<NoteId>, amount: f64, timing: TimingCorrection },

// correction_plan.rs (vox-core から公開)
pub struct OverwritePlan {
    pub correction: CorrectionPlan, // command は上の 2 つのどちらか
    /// 手の値を消した後の版。 結果の数と文はこの版から作る
    pub cleared: Document,
}

// session.rs。 どちらも最後に確定した版から求め、トランザクションの最中は None
impl Session {
    pub fn plan_overwrite(&self, amount: f64, timing: TimingSettings) -> Option<OverwritePlan>;
    pub fn plan_overwrite_of_notes(&self, track: TrackId, notes: &BTreeSet<NoteId>, amount: f64, timing: TimingSettings) -> Option<OverwritePlan>;
}

// pitch_correction.rs (vox-core から公開)。 解析結果を持つ歌ってみたボーカルだけを数える
pub fn overwritable_note_count(doc: &Document) -> usize;
pub fn overwritable_note_count_of(doc: &Document, track: TrackId, notes: &BTreeSet<NoteId>) -> usize;
```

- [ ] **Step 1: テストを書く**
  - `has_overwritable_edit` と 2 つの数 (F1・F2): 5 つの値を 1 つずつ持つ音符はそれぞれ真、5 つとも持つ音符は 1 個と数える。 無音だけ、`boundaries_edited` だけ、`gain_db.manual` だけ、`center.auto` だけ、`timing.quantize` だけは偽。 2 つのボーカルの合計になり、オリジナルのボーカルは数えない。 `_of` は渡した音符だけを数え、知らない音符とトラックは 0
  - `clear_manual_edits`: Global Constraints の消す値がすべて消え、残す値がすべて残る。 `ResetNotesToAnalysis` の既存のテストは期待値を変えずに通る
  - F5: 音高・カーブ・揺れ・ふらつき・開始位置と長さを直した音符と手つかずの音符が混ざる曲で、全体と選んだ音符のそれぞれについて、上書きした後の音符が、同じ音符の手の値だけを初めから持たない曲にふつうの補正をかけたものと等しい。 前の補正の値 (`center.auto`・`timing.quantize`) がある場合とない場合。 少なくとも 1 つの場面は、音高と自動の値の literal でも確かめる。 無音でない対象の音符に保留の印が付かない。 補正を 2 回かけて `center.manual` が固定された音符も、固定した高さが消える
  - F6: 無音・`boundaries_edited`・`src`・`gain_db.manual` が残る。 前の補正の値と手の値を持つ無音の音符は、`center.manual` が `None`、`center.auto` が新しい値、保留の印が付き、`timing.manual` が `None`、`timing.quantize` は前のまま
  - F7: `Session` で、履歴が 1 つ増え、1 回の undo で元の版と等しくなり、redo で上書き後と等しくなる
  - F8: 手の値のない対象の音符も補正される。 選んだ音符の隣の、選んでいない手で決めた音符は、`timing.manual` もほかの値も変わらない。 まとまりの後ろの短い音符だけを選ぶと、その手の値が消え、`timing.quantize` は変わらない。 `tracks` の `hand_placed` は対象がすべての音符なら 0、`pitch_correction_counts(&plan.cleared).hand_edited` は無音の音符の数になる
  - F9: 強さ 0%・テンポなし・推定できない (`自動` で 19 まとまり) のそれぞれで、`timing.manual` が消え、対象の `timing.quantize` も (前の値がある場合・ない場合とも) なくなり、音高だけが補正される。 強さ 1% では自動の値が書かれる。 `NoFrames` では手の値が消え、音高だけが補正され、自動の値と記録は変わらない
  - 何もしない条件: 有限でない補正率・強さ、空の選択、知らない音符、ボーカルでないトラック、トランザクションの最中は、計画が `None`。 コマンドは、不正な自動の値 (長さ 0、重複、知らない音符、対象でないトラック) があれば `None` で、手の値も消さない。 2 回続けて同じ上書きをすると、2 回目は `None`
  - 受け入れ条件 2: 同じ曲にふつうの補正をかけると、5 つの手の値がどれも変わらない
- [ ] **Step 2: スタブで失敗を確かめる** — `cargo test -p vox-model overwritable`、`cargo test -p vox-core --lib overwrite`
- [ ] **Step 3: 実装する**。 `apply_to_all`・`apply_to_notes` に、書く前に `clear_manual_edits` を通すかを渡す。 1 回の `replace_notes` の中で「消す → `write_correction` → 自動の値」と書くので、値が同じ音符のフレーズは共有されたままになる。 音源が登録簿にないトラックでは手の値を消さない。 `write_correction` は変えない。 計画は、対象の手の値を消した `Document` を作り、今の `plan_correction`・`plan_correction_of_notes` に渡して、返ったコマンドを上書きのコマンドに詰め替える。 記録も消した後の版で決める
- [ ] **Step 4: 文書を直す**
- [ ] **Step 5: 通してコミット** — `cargo test -p vox-model`、`cargo test -p vox-core`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all`。 `feat: 手で直した値を消して補正し直すコマンドを足す (#272)`

### Task 2: メニューと確認の画面

**Files:**
- Modify: `crates/vox-app/src/messages.rs`、`confirm_dialog.rs`、`app.rs`、`app/menu.rs`、`app/dialogs.rs`、`app/project_flow.rs`、`app/note_ops.rs`
- Create: `crates/vox-app/src/app_tests/overwrite_manual.rs`
- Test: `app_tests/menu.rs` の `m2_correction_menu_items` (項目が 1 つ増える)
- Docs: `docs/spec.md` (`## 自動補正` の、手で直した値を消して置き換える操作の項目に、置き場所・対象・消す値と残す値・確認・強さ・結果の出る所を書く。 「補正」メニューの項目を挙げた所と、①-3 の結果の行が出る条件も合わせる)、`docs/tech-spec.md` (確認の画面、「補正」メニュー)、`docs/glossary.md`

**Interfaces:**
- Consumes: Task 1 の `Session::plan_overwrite`・`plan_overwrite_of_notes`、`OverwritePlan`、`overwritable_note_count`・`overwritable_note_count_of`。 今ある `auto_correction::timing_sentences`・`CorrectionResult::Applied`・`set_operation_notice`・`selected_notes_of_target`・`commit_pending_input`・`confirm_open`・`sync_hold`
- Produces:

```rust
// confirm_dialog.rs
pub enum ManualOverwriteTarget { AllNotes, SelectedNotes }
pub struct ManualOverwriteCounts { pub all: usize, pub selected: usize }
pub enum ManualOverwriteChoice { Overwrite, Cancel }
pub fn manual_overwrite(ctx: &egui::Context, target: &mut ManualOverwriteTarget, counts: ManualOverwriteCounts) -> Option<ManualOverwriteChoice>;
// menu.rs: CorrectionAction::OverwriteManual
// project_flow.rs: Flow::manual_overwrite: Option<ManualOverwriteTarget> (confirm_open に含める)
```

- [ ] **Step 1: 画面のテストを書く**。 場面は `app_tests/timing_correction.rs`・`auto_correction.rs` の組み立てを使う
  - F1: 項目は `ボーカルを自動補正` のすぐ下で、区切り線は変わらない。 手で直した音符が 0 個 (無音だけ、発音位置の修正だけ、分割・結合だけ、補正の値だけのそれぞれ) なら押せず、1 個なら押せる。 手で直した音符が、表示していないボーカルにだけあっても押せる。 閉じる処理の最中とトランザクションの最中は、選んでも画面が開かない
  - F2: 題・説明・2 つの対象・2 つのボタンの文。 2 つのボーカルの数が `すべての音符` に足され、`選んだ音符` は表示対象の選択だけを数える
  - F3: 選択なし、選んだ音符のうち手で直したものが 0 個、のどちらでも `選んだ音符` は選べず、`すべての音符` が選ばれている。 1 個なら `選んだ音符` が選ばれている
  - F4: `キャンセル` と Esc で、版が同じ `Arc` のままで履歴も増えず、画面が閉じる。 背景のクリックでは閉じない。 対象を選び替えただけでは何も変わらない。 開いている間は、Ctrl+Z・Space・Delete、メニュー、①-3 のボタンが働かない。 開いている間に版が変わると数が変わり、選ばれている対象が 0 個になると対象はそのままで `消して補正する` が押せず、Review Focus の 1 つ目のとおりになる。 プロジェクトが差し替わると閉じる。 閉じる要求は取り消され、画面が残る
  - F7・F8: `すべての音符` は ①-3 の 2 つの強さで補正し、結果の行に出て (手で直した <M> 個は無音の音符の数、T は 0)、ステータス表示の前の文は消える。 `選んだ音符` は「詳細」の補正率と強さで補正し、結果の行は変わらず、ステータス表示に出る。 ①-3 と「詳細」に違う値を入れ、音高と自動の値を literal で確かめる。 どちらも 1 回の「元に戻す」で戻り、「やり直す」で進む
  - F9: タイミングの強さ `しない` (全体) と 0% (選んだ音符)、テンポなしで、開始位置の手の値と前の自動の値が消え、音高だけが補正される。 テンポなしの文が、それぞれの所に出る
- [ ] **Step 2: スタブで失敗を確かめる** — `cargo test -p vox-app overwrite_manual`
- [ ] **Step 3: 実装する**
  - メニューの有効: 最後に確定した版の `overwritable_note_count` が 1 以上で、トランザクションの最中でない。 `run_menu_outcome` は今と同じく `closing` で実行しない
  - 開くとき: トランザクションの最中なら何もしない。 入力中の欄を確定してから数え、F3 の対象で開き、`sync_hold` を呼ぶ
  - `confirm_dialog`: 今の 3 つと同じ作り (Esc はキャンセル)。 `ui.set_max_width(440.0)`。 対象はラジオボタンで、0 個なら `add_enabled(false, …)`。 選ばれている対象が 0 個なら `消して補正する` を押せない
  - 実行: 計画を求め、`CorrectionResult::Applied` の数は `pitch_correction_counts(&plan.cleared)`、文は `timing_sentences(&plan.cleared, …)` から作る。 強さの読み取りは、今の `run_correction`・`apply_correction_to_selected_notes` と共通の関数にする
  - `reset_for_replacement` で画面を閉じる
- [ ] **Step 4: 文書を直す**。 Issue のコメントにある `docs/spec.md` の「…手で変えた音符も、1 つで 1 つのまとまりになり」の「も」も「は」に直す
- [ ] **Step 5: 通してコミット** — `cargo test -p vox-app`、`cargo test -p vox-core --lib`、clippy、fmt。 `feat: 「補正」メニューから手で直した音符も補正し直せるようにする (#272)`
