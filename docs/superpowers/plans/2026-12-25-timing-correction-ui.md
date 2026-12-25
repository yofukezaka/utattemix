# タイミングの補正の画面 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ガイドの ①-3、「補正」メニュー、「詳細」から、音高と一緒にタイミングを補正し、結果・動いた量・かけ直しが要ることを文で伝える (Issue #270)。

**Architecture:** 計画とコマンドは vox-core に実装済み (`Session::plan_correction` など) で、画面は `CorrectionPlan::command` をそのまま `apply` し、`tracks` から文を作る。 文と設定の型は vox-app の純粋な関数 (`auto_correction.rs`・`correction_result.rs`) に置く。 vox-core に足すのは、選んだ音符の取り消しを押せるかの軽い判定だけである。

**Tech Stack:** Rust (vox-core、vox-app、egui)。 依存は増やさない。

**Spec:** `docs/superpowers/specs/2026-12-22-f141-timing-correction-ui.md` (検証項目 Z1〜Z12)。 文の正本は `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` の `### 文言`。

## Global Constraints

- 文は design doc の `### 文言` を 1 字も変えずに使う (半角・全角、句点の有無を含む)
- ①-3 のタイミングの強さ: `しない` 0.0・`弱い` 0.3・`ふつう` 0.5 (起動時)・`強い` 0.8。 `CorrectionStrength` (0.5・0.8・1.0) とは別の型にし、割合の値を共有しない。 `CorrectionStrength` は変えない
- 「詳細」のタイミングの強さ: 0〜100%、1% 刻み、起動時 50%。 細かさ: `自動`・`4分`・`8分`・`8分3連`・`16分`・`16分3連` の順、起動時 `自動`
- 上の 3 つの設定は、保存しない。 履歴に積まない。 プロジェクトの差し替え (新規・開く・復旧) で変えない。 吸い付きの `合わせる単位` (`VocalEditorState::snap_unit`) とは別の状態で、互いに影響しない
- 補正と取り消しは、どちらも 1 つの履歴。 ドラッグの最中 (トランザクション中) と閉じる処理の最中は働かない
- 済みの印 (①-3、音符のチェック) の条件は変えない。 vox-core の計画・記録・コマンドの動きは変えない
- 狙った線や、`自動` が決めた値は画面に出さない。 #272 (手で直した値の上書き) と #279 には手を付けない
- 既存のテストの期待値の変更は、feature doc の `### 以前の feature からの意図した変更` の理由に限る。 音高の期待値は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 識別子は英語、コメントと文書は日本語。 秘密情報・個人のパス・曲名をコミットしない。 コミットは `<種別>: <日本語の要約>`。 素の `git stash` を使わない。 プッシュしない

## 計画で決めたこと

`## 実装計画で決めること` への答え。 選択肢と理由は `docs/thoughts/2026-12-25-f141-plan-decisions.md` に書く。

- **部品の間隔と欄の高さ**: 間隔は今の 6 px のまま。 `AUTO_CORRECTION_SECTION_HEIGHT` は 112 から 164 (20 px の行と 6 px の間隔が 2 つ分) を目安にし、下端の余白 8 px が残る実測の値にする。 低い画面では今の規則 (「自動補正」の欄を優先し、「音符」の欄、インスペクターの順に縮む) のままとする
- **2 行目の場面の判定**: 音符が 1 つもないトラックと、`NoFrames`・`NoPlan` のトラックは、推定の可否の判定から除く。 残りが 1 つ以上あり、すべて `CannotEstimate` なら「すべてのトラックが推定できない」の文、一部だけなら K の文の下にトラックごとの行を出す。 残りが 0 なら K は 0 なので `タイミングを動かした音符はありません` になる
- **`AUTO_CORRECTION_SECTION_HEIGHT` を使うテスト**: `inspector.rs`・`track_key.rs`・`scale_slider.rs` は定数を引いているので式は変えず、窓が低くて前提 (欄の高さより中身が高い) が崩れるものだけ窓の高さを直す。 `pitch_move.rs` の `LOW_WINDOW_HEIGHT` は増えた分を足す
- **画面の止まり方**: 計画は UI のスレッドで求める。 3000 音符で 13.4 ms (f139 の測定) で、押したときに 1 回だけである。 スレッドは足さない
- **ステータス表示**: 今の「操作の理由の行」(`OperationNotice`) に出す。 文を持てるように `text` を `String` にし、複数の文は改行でつなぐ。 折り返しは今の `ui.label` に従う
- **読み上げの名前**: ①-3 の 2 つの強さは同じ文言の項目を持つので、新しい方の項目の読み上げの名前を `タイミングの強さ: 弱い` の形にする。 見た目の文言は `弱い` のままである
- **かけ直しの知らせ**: 最後に確定した版の `Arc<Document>` と結果を持ち、`Arc::ptr_eq` が違うときだけ `Session::timing_is_off_the_lines` を呼ぶ
- **テストの置き場所**: 画面のテストは新しい `crates/vox-app/src/app_tests/timing_correction.rs`、文は `auto_correction.rs`・`correction_result.rs` の単体テスト、vox-core の判定は `correction_plan.rs` の既存のテストの並び

## Review Focus

- 前の選んだ音符の補正の文がステータス表示に残ったまま、同じ版で全体の補正・取り消しを押して版が変わらなかった場合: 前の文は消える (Task 2)
- 音符が 1 つもないトラックがある場合: そのトラックについて「音符が少なく…」と言わない (Task 1)
- まとまりの後ろの短い音符だけが自動の値を持ち、先頭だけを選んだ場合: `選択中の音符の補正を消す` が押せ、押すと値が消える (Task 2)
- 右ペインが最小の 200 px のとき: `タイミングの強さ` のスライダーと値、`16分3連` を選んだ `細かさ` が右端からはみ出さない (Task 2)
- 知らせが出ている間に描画を続けた場合: 版が同じなら線を比べ直さない (Task 3)

---

### Task 1: ガイドの ①-3 と「補正」メニュー

**Files:**
- Modify: `crates/vox-app/src/auto_correction.rs`、`guide.rs`、`app.rs`
- Test: 上のファイルの中のテスト、`app_tests/auto_correction.rs`、`app_tests/guide.rs`、`app_tests.rs` (`mod timing_correction;`)、新規 `app_tests/timing_correction.rs`。 結果の文や部品の並びを直書きしたほかのテストも、理由が同じなら直す

**Interfaces:**
- Consumes: `Session::plan_correction(&self, amount: f64, timing: TimingSettings) -> Option<CorrectionPlan>`、`TrackTimingResult { track, status, moved, hand_placed }`、`TimingStatus`、`BeatResolution` (vox-core から再公開されていなければ `lib.rs` に足す)
- Produces:

```rust
// auto_correction.rs
#[derive(Default)] pub enum TimingStrength { Off, Weak, #[default] Normal, Strong }
impl TimingStrength { pub const ALL: [TimingStrength; 4]; pub fn amount(self) -> f64; pub fn label(self) -> &'static str; }
/// タイミングの結果の文 (2 行目と、推定できないトラックの行)。 `doc` は適用する前の版 (トラックの名前と音符の有無を読む)
pub fn timing_sentences(doc: &Document, results: &[TrackTimingResult]) -> Vec<String>;
pub enum CorrectionResult { Applied { notes: usize, hand_edited: usize, timing: Vec<String> }, Cleared { cleared: usize, kept: usize } } // Copy をやめる
impl CorrectionResult { pub fn lines(&self) -> Vec<String>; } // text() を置き換える
// VoxApp のフィールド
timing_strength: TimingStrength,
correction_resolution: BeatResolution, // 「詳細」の細かさ。 部品は Task 2
// guide::CorrectionView
pub timing_strength: &'a mut TimingStrength,
pub result: Vec<String>,
```

- [ ] **Step 1: 単体テストを書く** (`auto_correction.rs`)
  - `TimingStrength`: 並び `しない`・`弱い`・`ふつう`・`強い`、割合 0.0・0.3・0.5・0.8、既定 `Normal`。 `CorrectionStrength` の既存のテストは変えない
  - 1 行目 (Z5): 補正した・取り消した のそれぞれで M が 0 と 1。 例 `5 個の音符の音の高さを補正しました。手で直した 1 個の高さはそのままです`、`4 個の音符の補正を取り消しました`
  - 2 行目: `ZeroStrength` は 0 行。 `NoTempo`、すべて `CannotEstimate`、K が 0、K が 1 で T が 0、K が 1 で T が 1。 2 つのトラックの K と T は足す
  - 混ざる場合: `CannotEstimate` が一部なら、K の文の後に、`「<トラック名>」は、…` の行がドキュメントのトラックの順に並ぶ。 `CannotEstimate` と `NoFrames` だけなら「すべて」の文だけ。 `NoFrames` だけなら `タイミングを動かした音符はありません`。 音符のない `CannotEstimate` のトラックは、文にも「すべて」の判定にも入らない
- [ ] **Step 2: スタブで失敗を確かめ、実装し、通す** — `cargo test -p vox-app auto_correction`
- [ ] **Step 3: 画面のテストを書く** (`app_tests/timing_correction.rs`)。 解析のフレームの値を持つ音符 (`beat_snap.rs`・`time_map_view.rs` の場面の作り方) とカラオケとテンポを使う
  - Z1: 4 つの項目が `補正の強さ` の行のすぐ下の行に決めた順で並び、起動時は `ふつう`。 選んでもドキュメントが同じ `Arc` のままで、`補正の強さ` と「詳細」の補正率は変わらない。 新規・開くで変わらず、再起動で `ふつう` に戻る。 逆に `補正の強さ` を変えても変わらない
  - Z2: 線から離れた音符 1 つに、4 つの強さのそれぞれでかけ、自動の値の開始を literal のフレームで確かめる。 音高は `補正の強さ` の割合 (同じ名前の `弱い`・`強い` を両方で選んだ場合を含む) の値になる。 1 回の「元に戻す」で両方が戻る。 `しない` でかけ直すとタイミングだけが消える。 `補正を取り消す` で両方が消え、1 回で戻る。 `correction_resolution` を変えると、狙う線が変わる
  - Z5: 結果の行の数が、画面から見える動いた音符の数と合う。 右ペイン 200 px で折り返して全文が見える
  - Z6: テンポなし → BPM を入れてかけ直すと補正される。 音符が少ない `自動` → 細かさを `16分` にしてかけ直すと補正される。 2 トラックで一部だけ推定できない場合
  - Z8 (全体): タイミングの値だけを持つ版で、①-3 とメニューの 2 か所の `補正を取り消す` が押せ、値が 0 個で補正の記録もなければどちらも押せない。 トランザクション中と閉じる処理中は働かない
- [ ] **Step 4: 失敗を確かめ、実装し、通す**
  - `run_correction` の `Apply` は、確定後の版で `plan_correction(correction_strength.amount(), TimingSettings { strength: timing_strength.amount(), resolution: correction_resolution })` を求め、`None` なら何もしない。 文は適用する前の版から作り、`plan.command` を `apply` する。 ドキュメントが変わらなくても結果の行を置く (今と同じ)
  - ①-3 の新しい行は、`補正の強さ` の行と同じ書き方で、そのすぐ下に置く
- [ ] **Step 5: 既存のテストの文と並びを直し、`cargo test -p vox-app`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo fmt --all` を通してコミット** — `feat: ガイドの ①-3 と「補正」メニューからタイミングも補正する (#270)`

### Task 2: 「詳細」の細かさ・タイミングの強さと、選んだ音符の補正

**Files:**
- Modify: `crates/vox-core/src/correction_plan.rs`、`session.rs`、`crates/vox-app/src/auto_correction_section.rs`、`app.rs`、`app/note_ops.rs`、`app/timing_nudge.rs`
- Test: `correction_plan.rs` のテストのファイル、`app_tests/timing_correction.rs`、`app_tests/auto_correction.rs`、`scale_slider.rs`、`pitch_move.rs`、必要なら `inspector.rs`・`track_key.rs`

**Interfaces:**
- Consumes: Task 1 の `timing_sentences`、`VoxApp::correction_resolution`。 `Session::plan_correction_of_notes(track, &notes, amount, timing) -> Option<CorrectionPlan>`、`Session::plan_clear_correction_of_notes(track, &notes) -> Option<Command>`
- Produces:

```rust
// vox-core。 今の版 (`document`) で、選んだ音符の補正を消すと値が消えるか。 時間マップは解かない
impl Session { pub fn can_clear_correction_of_notes(&self, track: TrackId, notes: &BTreeSet<NoteId>) -> bool; }
// VoxApp
timing_percent: u8, // 起動時 50
fn set_operation_notice(&mut self, text: Option<String>)
```

- [ ] **Step 1: vox-core のテストを書き、失敗を確かめ、実装し、通す**。 真になる: 選んだ音符のどれかが `center.auto` を持つ、`timing.quantize` を持つ、選んだ先頭のまとまりの残りが `timing.quantize` を持つ。 偽になる: 値がない、まとまりの残りの `center.auto` だけがある、後ろの短い音符だけを選び先頭だけが値を持つ、空・知らない音符。 音源が登録簿にないトラックは選んだ音符だけを見る。 まとまりの求め方は `plan_clear_correction_of_notes` と共有する
- [ ] **Step 2: 画面のテストを書く**
  - Z3: `細かさ` の 6 つの項目の順、起動時 `自動`、吹き出しの文。 「詳細」で `8分` を選ぶと ①-3 の補正も 8 分の線に合う。 細かさを変えてもドラッグの吸い付く線は変わらず、`合わせる単位` を変えても細かさは変わらない。 新規・開くで変わらず、再起動で戻る。 音符を選んでいなくても変えられる
  - Z4: 0% と 100% の端、1% 刻み、起動時 50%。 動かしても履歴が増えない。 新規・開くで変わらない。 `選択中の音符を補正` が、選んだ音符の音高と、先頭を選んだまとまりのタイミングを補正し、選んでいない音符は変わらない。 0% では消え、100% では狙う位置 (`16分` で線ちょうど) になる。 ①-3 の 2 つの強さと結果の行は変わらない
  - Z7: 結果の文 (`<K> 個の…`、テンポなし、推定できない) がステータス表示に出る。 もう一度の補正で置き換わる。 `選択中の音符の補正を消す`、①-3 の補正と取り消し (版が変わらない場合を含む)、別の編集、選択の変更、表示対象の変更で消える。 0% の補正では前の文も消え、何も出ない
  - Z8: タイミングの値だけを持つ音符で `選択中の音符の補正を消す` が押せ、押すと消える。 「編集」の `音符を解析値に戻す` も選べる。 トランザクション中と閉じる処理中は働かない
  - 音符を選んでいる間、`タイミングの強さ` のスライダーにフォーカスがあっても ← / → は音符を動かし、値は変わらない
  - 欄の並び (補正率 → 細かさ → タイミングの強さ → 2 つのボタン) と下端の余白 8 px、右ペイン 200 px で右端に収まること
- [ ] **Step 3: 失敗を確かめ、実装し、通す**。 `細かさ` は `toolbar::list_select` に読み上げの名前と `on_hover_text` を付ける。 スライダーの行は補正率の行と共通の関数にする。 200 px で収まらなければ `MIN_SLIDER_WIDTH` を下げる
- [ ] **Step 4: 高さに依存する既存のテストを直し、`cargo test --workspace`・clippy・fmt を通してコミット** — `feat: 「詳細」から選んだ音符のタイミングも補正する (#270)`

### Task 3: ホバーの文と、線とずれた知らせ

**Files:**
- Modify: `crates/vox-app/src/correction_result.rs`、`auto_correction.rs`、`app.rs`
- Test: 上のファイルの中のテスト、`app_tests/timing_correction.rs`、`app_tests/correction_result.rs` (呼び出しの形だけ)

**Interfaces:**
- Produces:

```rust
// correction_result.rs。 `タイミング +35 ms`。 出さないときは None
pub fn timing_shift_text(note: &Note, sample_rate: u32) -> Option<String>;
pub fn hover_text(note: &Note, applied: bool, sample_rate: u32, stretch_warning: bool) -> String;
// auto_correction.rs
pub const TIMING_OFF_NOTICE: &str;
pub fn notices(doc: &Document, timing_off: bool) -> Vec<&'static str>; // キー、線、解析し直しの順
```

- [ ] **Step 1: 単体テストを書く**
  - Z9: 48000 Hz で、差 23 フレームは出さず、24 で `タイミング +1 ms`、-23 は出さず、-24 で `タイミング -1 ms`、1680 で `+35 ms`、-1680 で `-35 ms`。 44100 Hz で 22 は出さず 23 は `+1 ms`。 `quantize` がない、開始が同じで長さだけ違う、`timing.manual` がある音符は `None`。 伸び縮みの警告も出るときは、今の文・タイミング・警告の順の 3 行
  - 知らせ: 3 つの条件がすべて真のときの順、それぞれだけが真のとき、記録がないとき
- [ ] **Step 2: 失敗を確かめ、実装し、通す**
- [ ] **Step 3: 画面のテストを書き、失敗か変異で確かめ、実装し、通す**
  - Z9: 補正した音符にホバーして 2 行目が出る。 手で動かした音符と、動いていない隣の音符には出ない
  - Z10: 補正した後に、テンポ、カラオケの開始位置、ボーカルの開始位置をそれぞれ変えると知らせが出て、音符の自動の値は変わらない。 かけ直す・取り消す・元に戻す のそれぞれで消える。 キーの知らせ、解析し直しの知らせと一緒のときの順。 トランザクション中は変わらず、確定した後に変わる
  - #385: まとまりの後ろの短い音符だけを選んで別の細かさで補正しても、その後に線を動かさない限り、また線が合ったままの動かし方では、知らせが出ない
  - 判定の結果は版が同じ間は使い回す (呼んだ回数か、持っている版で確かめる)
  - Z11: 自動で動いた音符に、手で直した印の白い線が付かず、本体の左端が補正した位置に描かれる。 再生側は、`Session` の時間マップがその位置を返すことと、`app_tests/audio.rs` の方法で出力の音が補正した位置から鳴ることを確かめる
- [ ] **Step 4: `cargo test --workspace`・clippy・fmt を通してコミット** — `feat: 補正で動いた量と、線とずれた知らせを出す (#270)`

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md`、`crates/` の中の「まだ画面から呼ばない (f141)」の類いのコメント

- [ ] **Step 1: feature doc の `### 文書` に挙げた箇所をすべて直す** (Z12)。 `f141`・`まだ画面`・`まだない`・`①-3` を検索し、古い記述を残さない。 ほかの節にある「補正」の説明 (`docs/spec.md` のホバーの文、手で直した値の説明など) が新しい動きと矛盾しないかも見る
- [ ] **Step 2: 直した文と実装 (Task 1〜3 のコード) を 1 件ずつ突き合わせ、`cargo test --workspace` を通してコミット** — `docs: タイミングの補正の画面に文書を合わせる (#270)`
