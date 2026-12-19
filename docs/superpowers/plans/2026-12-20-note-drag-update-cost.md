# 音符のドラッグの更新の費用を減らす Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符のドラッグなどの更新 1 回ごとの、選択数と全音符数の積に比例する検索、対象を含まないフレーズの一時的な複製、ドキュメント全体の値の比較、変わっていないフレーズのレンダリングのキーの作り直しをなくす (Issue #187、f086)。 編集の結果、音 (ビット単位)、Undo の単位は変えない。

**Architecture:** 3 か所を独立に直す。 (1) `ClearNoteCurves` を #150 の `selected_note_set` に寄せ、`replace_notes` に対象 (`NoteTargets`) を渡して、対象の音符を含まないフレーズは複製せずに前の `Arc` を使う。 (2) vox-model に、トラックとフレーズの `Arc` のポインタが同じならその中を比べない比較 `Document::same_content` を足し、セッションの仮の版の置き換え・確定・破棄の比較をこれにする。 (3) 再生の計画 (`segment_planner.rs`) で、トラックの前の計画の要素から、同じフレーズの `Arc` (ポインタ) と同じ入力 (音源・解析のフレームのハッシュ・ピッチマークのハッシュ・範囲・サンプルレート・方式) の `RenderKey` を引いて複製し、作り直さない。

**Tech Stack:** Rust (vox-core の `command.rs`・`pitch_correction.rs`・`session.rs`・`segment_planner.rs`、vox-model の `document.rs`)

**Spec:** docs/superpowers/specs/2026-12-17-f086-note-drag-update-cost.md (design doc: docs/superpowers/specs/2026-12-17-code-review-followup-design.md の f086)

## Global Constraints

- 編集の結果 (ドキュメントの値、どのフレーズが前の `Arc` のままか、`None` を返す条件、補正の保留の印)、音 (ビット単位)、Undo の単位は今と同じ
- 既存のテストは期待値 (literal) を変えずに成功する
- `RenderKey` の中身は変えない。 再生の計画のレンダリングのキー以外の部分は変えない
- レンダリングのキーを使い回すときは `Arc` を持って比べる。 生のポインタの値だけを覚えない
- 版の比較の短絡は、値の比較 (`==`) と同じ結果を返す (根拠: ドキュメントの浮動小数点の値はどれも有限。 有限なら `x == x`)
- 範囲外: #150 の対象のコマンドの検索、`selected_analysis` (`pitch_correction.rs` 175〜185 行) の検査、開始位置のドラッグの更新 (f087)
- 新しい依存を加えない

## 実装計画で決めること への答え

- **`ClearNoteCurves` の集合:** #150 の `selected_note_set(analysis, notes) -> Option<HashSet<NoteId>>` (`command.rs` 440 行、#193 でマージ済み) を使う。 `None` (ない識別子が 1 つでもある) なら `None`。 集合で `replace_notes` の対象を渡す
- **`replace_notes` に対象を渡す形:** `pub(crate) enum NoteTargets<'a> { All, Only(&'a HashSet<NoteId>) }` を足し、`replace_notes(doc, id, analysis, targets, edit)` にする。 `Only` のときは、どの音符も集合にないフレーズを、音符の列を複製せずに `Arc::clone` する。 呼び出しの改め方: `SetNoteCenters`・`ResetNoteCenters`・`SetNoteScale`・`ClearNoteCurves`・`ApplyPitchCorrectionToNotes`・`ClearPitchCorrectionOfNotes` は `Only` (それぞれが今持っている集合か、`selected_note_set` の結果。 `SetNoteCenters` の HashMap は `centers.keys()` の集合を作らずに済むなら HashMap からの判定でよいが、型は `NoteTargets` に合わせる)。 `ApplyPitchCorrection`・`ClearPitchCorrection` は `All`
- **飛ばす前提の確かめ:** `#[cfg(debug_assertions)]` で、飛ばしたフレーズの各音符に `edit` と `settle_correction_hold` を写しで施し、値が変わらないことを `debug_assert!` する (debug のビルドだけ複製する。 release は複製しない)。 前提が崩れる誤った呼び出しを、テストで検出できる (debug のテストで panic することを確かめるテストを 1 つ置く)
- **版の比較の短絡:** `PartialEq` は変えず、vox-model の `Document` に `pub fn same_content(&self, other: &Document) -> bool` を足す。 最上位の `Document` の値、トラックの列の長さ、各トラックは `Arc::ptr_eq` なら等しいとし、違えばトラックの値を比べる。 トラックの解析結果 (`VocalAnalysis`) の中のフレーズの列も、各フレーズを `Arc::ptr_eq` で短絡してから値で比べる。 セッションの `replace_transaction_draft` (613 行)、`commit_transaction` (634 行)、破棄の比較 (652 行付近) をこれにする (最上位の `Arc::ptr_eq` の短絡も、確定と破棄に足す)
- **レンダリングのキーの覚え方:** トラックごとの前の計画の要素 (`TrackColumn` の要素、またはそれに足した前の `PlanElement` の列) から、`PlanKind::Render { key, phrase }` を `Arc::ptr_eq(phrase)` と `key` の入力 (音源、解析のフレームのハッシュ、ピッチマークのハッシュ、範囲、サンプルレート、方式) の一致で引き、`key.clone()` を使う。 覚えたものは、そのトラックの次の計画を作ったときに置き換わり (前の要素と一緒に捨てる)、トラックが消えたら捨てる。 `Arc` を持つので、別のフレーズがたまたま同じアドレスに来ることはない
- **「比例しない」「複製しない」「比べない」「作り直さない」の確かめ方:** テストのときだけの数える補助を置く。 N1 は既存の `count_note_id_visit` (#150 の補助) で数える。 N2 は `Arc::ptr_eq` と、`replace_notes` が音符の列を複製した数 (テストのときだけ)。 N4 は `same_content` がフレーズの値を比べた数 (テストのときだけ)。 N6 は `RenderKey::new` を呼んだ数 (segment_planner のテストのときだけの数)
- **N3・N7 の「この変更の前と同じ」:** N3 は、今の `replace_notes` (対象を取らない版) をテストの中に凍結した写しとして残し、8 つのコマンドで、同じ入力から写しで作った結果と、値・`Arc` の共有の形 (どのフレーズがポインタで同じか)・`None` を同じにする。 N7 は、同じドラッグの列で、使い回しのある計画と、毎回キーを作り直す計画 (前の要素を持たない新しい計画) の再生の出力をビット単位で比べる。 1 回のドラッグが 1 回の Undo で戻ることは、既存のトランザクションのテストの形で確かめる
- **確かめる手段:** すべて `cargo test` (vox-core と vox-model の既存のテストの置き場所)

## Review Focus

- `NoteTargets::Only` で飛ばしたフレーズの音符が、`settle_correction_hold` で変わる場合 (補正の保留の印の不変条件が崩れていた入力): 今は複製して直していた。 正しいドキュメントでは起きないが、debug_assert で知らせること
- 分割・結合でフレーズの境が変わったとき: 新しいフレーズの `Arc` は新しいので、キーは作り直す。 隣のフレーズの範囲 (`render_ranges`) だけが変わったときも、範囲がキーの入力なので作り直す
- ピッチマークが届いたとき、解析の結果の置き換え、Undo・Redo: フレーズの `Arc` が同じでも、ピッチマークのハッシュや解析のフレームのハッシュが変われば作り直す。 Undo で前の版のフレーズの `Arc` が戻ったときは、前の計画にそのフレーズがなければ作り直す
- 違う `Arc` だが値が等しいトラック・フレーズ: `same_content` が値で比べて等しいとする (短絡は等しいときの近道だけ)
- 複数のトラック: あるトラックの更新で、ほかのトラックのキーを作り直さない

---

### Task 1: `ClearNoteCurves` と `replace_notes` の対象を絞る

**Files:**
- Modify: `crates/vox-core/src/command.rs`、`crates/vox-core/src/pitch_correction.rs`
- Test: 既存の `command.rs` のテストのモジュール (またはその置き場所)、`pitch_correction.rs` のテスト

**Interfaces:**
- Produces: `pub(crate) enum NoteTargets<'a> { All, Only(&'a HashSet<NoteId>) }`、`replace_notes(doc, id, analysis, targets: NoteTargets<'_>, edit) -> Option<Document>`

- [ ] **Step 1: 失敗するテストを書く**
  - N1: `ClearNoteCurves` の結果が今と同じ (消すカーブ、ない識別子が 1 つでもあれば `None`、同じ識別子が重なった選択、空の選択)。 `count_note_id_visit` の数が O(選択数 + 全音符数) (たとえば音符 200・選択 100 で、200 + 100 の定数倍以下の literal の上限)。 境界: 選んだ音符がすべてあるときと、1 つでもないとき
  - N2: `Only` で、対象の音符を含まないフレーズが前と同じ `Arc` (ポインタが同じ) で、音符の列を複製した数が対象を含むフレーズの数だけ
  - N3: 8 つのコマンドで、凍結した写しの結果と同じ (値、どのフレーズが前の `Arc` のままか、`None`、補正の保留の印)。 対象の音符の値が変わるときと変わらないとき
  - 前提の確かめ: debug のビルドで、対象でない音符を変える `edit` を `Only` で渡すと panic する (`#[should_panic]`、`#[cfg(debug_assertions)]`)
- [ ] **Step 2: 失敗することを確かめる**
- [ ] **Step 3: 実装する** (`ClearNoteCurves` を `selected_note_set` に寄せ、`replace_notes` に `NoteTargets` を足し、すべての呼び出しを改める)
- [ ] **Step 4: 通ることを確かめる** (既存のテストの期待値は変えない)
- [ ] **Step 5: fmt・clippy・`cargo test --workspace` を通してコミット** (`perf: 音符のコマンドで対象を含まないフレーズを複製しない`)

### Task 2: 版の比較を `Arc` のポインタで短絡する

**Files:**
- Modify: `crates/vox-model/src/document.rs` (と、フレーズの列の比較のために必要なら `analysis.rs`)、`crates/vox-core/src/session.rs`
- Test: vox-model の `document.rs` のテスト、vox-core のセッションのテスト

**Interfaces:**
- Produces: `Document::same_content(&self, other: &Document) -> bool`

- [ ] **Step 1: 失敗するテストを書く**
  - N4: `same_content` の結果が `==` と同じ: 同じ `Arc` (ポインタが同じ)、違う `Arc` で値が等しい、違う `Arc` で値が違う (トラックの値、フレーズの音符の値、フレーズの数、トラックの数、最上位の値) の各場合。 ポインタが同じトラック・フレーズでは、フレーズの値を比べた数が 0 (テストのときだけの数)
  - セッション: 仮の版の置き換え・確定・破棄が、今と同じ場面で再生に知らせ、履歴を積む (既存のテストが期待値を変えずに通ることと、違う `Arc` で値が等しい仮の版で確定しても履歴を積まないこと)
- [ ] **Step 2: 失敗することを確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 通ることを確かめる**
- [ ] **Step 5: fmt・clippy・`cargo test --workspace` を通してコミット** (`perf: 版の比較で同じ Arc のトラックとフレーズの値を比べない`)

### Task 3: レンダリングのキーを使い回す

**Files:**
- Modify: `crates/vox-core/src/segment_planner.rs`
- Test: segment_planner の既存のテストの置き場所、再生の出力を比べる既存のテストの形 (vox-core)

**Interfaces:**
- Consumes: Task 1・2 (直接の依存はないが、ドラッグの筋書きのテストで一緒に働く)

- [ ] **Step 1: 失敗するテストを書く**
  - N5: 使い回したキーが、同じ時点で新しく作ったキーと等しい。 音符の値の変更、隣のフレーズの変更 (範囲が変わる)、分割・結合でフレーズの境が変わったとき、ピッチマークが届いたとき、解析の結果の置き換え、Undo・Redo のそれぞれ
  - N6: 1 つの音符の音高のドラッグの更新 1 回で、`RenderKey::new` を呼んだ数が「変わったフレーズ + レンダリングの範囲が変わったフレーズ」の数と等しい (literal)。 ほかのフレーズとほかのトラックの分は呼ばない。 変わったフレーズの数 0 (同じ値への更新) と 1
  - N7: 音高のドラッグと、揺れ・ふらつきのスライダーのドラッグの後の再生の出力が、毎回キーを作り直す計画の出力とビット単位で同じ。 1 回のドラッグが 1 回の Undo で戻る
- [ ] **Step 2: 失敗することを確かめる**
- [ ] **Step 3: 実装する** (前の計画の要素から `Arc::ptr_eq(phrase)` と入力の一致でキーを引く。 覚えたものはトラックの次の計画で置き換え、トラックが消えたら捨てる)
- [ ] **Step 4: 通ることを確かめる**
- [ ] **Step 5: 文書を直す** (docs/tech-spec.md に再生の計画のキーの作り方を書いた所があれば、使い回しを 1 文足す)
- [ ] **Step 6: fmt・clippy・`cargo test --workspace` を通してコミット** (`perf: 変わっていないフレーズのレンダリングのキーを使い回す`)
