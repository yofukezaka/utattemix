# 発音位置の表示と修正 Implementation Plan (#250)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 解析した音符の始まり (発音位置) に縦線を出し、左右のドラッグで直せるようにする。

**Architecture:** vox-core に、音符の始まりを動かすコマンドと、許す範囲・書く値・止まった理由を決める計画 (`OnsetPlan`) を置く。 計画は、押した時点の版から 1 回作り、解析のフレームの境を今の位置から外へ 1 つずつ、要る所まで調べて覚える。 画面は今の `NoteSelectTool` に「発音位置を直す」のモードを足し、計画の結果を `update_transaction_from_base` で当てるだけにする。

**Tech Stack:** Rust、egui 0.38、vox-model、vox-core、vox-app (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f123-onset-edit.md`。 規則と文の正本は `docs/superpowers/specs/2026-12-22-phase3-timing-edit-design.md` の `## 合意要件` の 11〜14、`### 操作の共通の決まり: 操作の計画`、`### 理由の文の一覧` の発音位置の表

## Global Constraints

- 位置は、押した時点の時間マップ (M0) で、音符の始まりの出力時刻に動かした量を足し、元音源時刻に写して、最も近い解析のフレームの境 (ホップの倍数) に丸める。 ちょうど中間は後ろ
- 線は色 `#FFE14D`、太さ 2 px、本体の上端の 8 px 上から下端の 8 px 下まで。 つかめる範囲は左右 4 px (端を含む)、縦は線の長さ。 横の動きが 4 px 以上でドラッグ
- 許す範囲と理由は `OnsetPlan` だけから得る。 画面専用の限界の計算を作らない
- 端を保てるかは `PlacementSolver` で解いて調べる。 別の式を作らない。 「結合の例外」は当てない
- 理由の文は design doc の発音位置の表と 1 字ずつ一致させる
- 音高の値 (解析値・補正の値・手の値)、揺れ・ふらつきの倍率、無音、信頼度、識別子、フレーズの分け方は変えない
- 「発音位置を直す」が OFF のときの動きは、今と変えない。 既存のテストの期待値は、欄の高さと配置のものだけを変える。 それ以外の理由で落ちたら、直さずに報告する
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- `crates/vox-model/src/time_map/resolve.rs`、`messages.rs` の `timing_stop_message`、`app_tests/timing_nudge.rs`、`docs/spec.md` の理由の文の表は、別の作業で変わる予定である。 今ある行を書き換えず、足すだけにする
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない

## Review Focus

- 速く大きく動かして途中の出来事が少ない: 許す範囲の端で止まり、飛び越えない (Task 2)
- 限界を越えてから戻る: 戻った位置の値になり、もとの位置では何も残らない (Task 2、4)
- 3000 音符で手の値がある曲で、線を一気に端まで動かす: 固まらない (Task 2 で測る)
- ON のまま、解析のフレームの値がないトラックに替える: 線は出ず、本体のドラッグは OFF のときと同じに動く (Task 3、4)
- 線をドラッグした直後に Undo、もう一度同じ線をドラッグする: 今の版から計画を作り直す (Task 4)

## `## 実装計画で決めること` への答え

- **コマンドと計画の名前:** `Command::MoveNoteOnset { track, note, at, timings }`、`OnsetPlan`・`OnsetStep`・`OnsetStop` (新しい `crates/vox-core/src/onset_plan.rs`)、`Session::plan_onset`。 分割・結合の計画とは、`has_hand_placed` と `split_span` を共有する (`split_merge_plan.rs` で `pub(crate)` にする)
- **縦線のドラッグの置き場所:** `NoteSelectTool` のモードにする。 押した線、本体、空いた場所、半透明の音符の優先と、クリックの規則を 1 か所で決めるため。 「カーブを描く」と同じやり方である。 線の形・当たり判定・ドラッグの値は、新しい `crates/vox-app/src/onset_line.rs`
- **カーブを切る処理:** 新しい `note_edit::move_note_start` を同じファイルに置き、`split_curve` と `rebuild_curve` をそのまま使う
- **欄の高さ:** `NOTE_SECTION_HEIGHT` を 156 から 184 にする (1 行 22 px と間隔 6 px)。 低い画面では今と同じく、高さを中身に抑え、入らない下の行を切る。 新しいチェックはいちばん下に置く
- **許す範囲を速く求める手順:** 押した時点では何も調べない。 動かした先まで、境を 1 つずつ調べて、調べた端を向きごとに覚える (同じ境は 2 回調べない)。 1 つの境は、`PlacementSolver` の材料のうち触った音符と前の間だけを作り直して解く (`PlacementSolver::move_note_start`)
- **ON のまま選べなくなったとき:** 本体のドラッグなども含めて、OFF と同じに扱う。 チェックを外せないので、ドラッグを止めたままにすると戻す手段がなくなるため
- **具体値とテストの置き場所:** 各 Task

---

### Task 1: 音符の始まりを動かすコマンド (vox-core)

**Files:** Modify: `crates/vox-core/src/note_edit.rs`、`command.rs`、`crates/vox-model/src/analysis.rs` (`src` と `boundaries_edited` の説明だけ)。 Test: `command.rs` の `mod tests`、`analysis_result.rs`、`project_tests.rs`

**Interfaces:**
- Produces:
  - `Command::MoveNoteOnset { track: TrackId, note: NoteId, at: SourceFrame, timings: Vec<(NoteId, OutputSpan)> }`。 `setting_target` は `Some(track)` (トランザクションで受ける)
  - `note_edit::move_note_start(analysis: &VocalAnalysis, note: NoteId, at: SourceFrame, timings: &[(NoteId, OutputSpan)]) -> Option<VocalAnalysis>`

決まり:
1. **触る音符**は、`note` と、トラックの中で (フレーズをまたいで) すぐ前にあり、`src.end` が `note` の `src.start` と等しい音符
2. `note` の `src.start` と、触る前の音符の `src.end` を `at` にする。 両方の `timing.base` を `base_timing` で作り直し、`boundaries_edited` を真にする。 間のある前の音符は変えない
3. カーブ: 後ろへ動かすと `note` のカーブの `at` より前を、前へ動かすと前の音符のカーブの `at` 以後を、`split_curve` で切る。 広がった側には足さない。 その後 `settle_correction_hold`
4. `timings` は、触る音符の `timing.manual` に書く値。 渡さない触る音符の `timing.manual` は `None` のままにする
5. 何も変えない (`None`): ない音符、`at` が今の `src.start`、`at >= note.src.end`、つながった前の音符で `at <= 前.src.start`、間のある前の音符で `at < 前.src.end`、長さ 0 の値、同じ識別子の重複、触らない音符の値、手の値を持つ触る音符に値がないとき。 解析のフレームの境かどうかと、1 フレームの長さは見ない (計画が決める)
6. 変わらないフレーズは `Arc` を共有する。 フレーズは分け直さない

- [ ] **Step 1: 落ちるテストを書く**
  - つながった [1000–2000、2000–3000] の 2 つ目を 2400 と 1700 へ: 両方の `src`、`timing.base` の開始、`boundaries_edited`。 間のある [1000–2000、2100–3000] では 1 つ目が `Arc` ごと同じ。 2000 (前の終わりちょうど) は通り、1999 は `None`
  - 前の音符が別のフレーズ: 両方のフレーズが変わり、フレーズの数と分け方は同じ
  - 音高の 3 層、倍率、無音、信頼度、識別子が、両方の音符で変わらない
  - O12: 点が新しい境ちょうど、1 フレーム前、またぐ区間 (補間の点が付く) のカーブ。 広がった側に点が増えない。 カーブがすべて消えると、補正の保留の印が外れる
  - 5 の `None` のそれぞれ。 `at` は `note.src.end − 1` と `note.src.end`、`前.src.start + 1` と `前.src.start` の両側
  - O13: 直した版を `ApplyAnalysis` で解析し直しても両方の `src` が残る (前の音符が別のフレーズの場合も)。 保存して開いても残る
  - トランザクションで 2 回当て直し、`revert_transaction_draft` すると、カーブと印が押した時点に戻る。 確定で履歴が 1 段
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-core -p vox-model` が通る
- [ ] **Step 5:** `feat: 音符の始まりを動かすコマンドを加える (#250)` でコミットする

---

### Task 2: 発音位置の計画 (vox-model、vox-core)

**Files:** Create: `crates/vox-core/src/onset_plan.rs`、`onset_plan_tests.rs`。 Modify: `crates/vox-model/src/time_map/resolve.rs` (口を 1 つ足すだけ)、`crates/vox-core/src/split_merge_plan.rs` (公開範囲)、`split_merge_plan_tests.rs` (`Song` などの公開範囲)、`session.rs`、`lib.rs`

**Interfaces:**
- Consumes: Task 1 の `Command::MoveNoteOnset`、`note_edit::move_note_start`
- Produces:
  - `PlacementSolver::move_note_start(&self, index: usize, at: SourceFrame, input: &TimeMapInput) -> Option<PlacementSolver>`。 `join_notes` と同じ考えで、音符 `index`、つながった前の音符、前の間の材料だけを作り直す。 結果は、動かした版から `new` で作ったものと同じ
  - `pub enum OnsetStop { PreviousNoteTooShort, NoteTooShort, PreviousNoteEnd, SongStart, MovesHeardPosition }` (表の優先 1〜5 の順)
  - `pub struct OnsetStep { pub at: SourceFrame, pub command: Option<Command>, pub stop: Option<OnsetStop> }`
  - `pub struct OnsetPlan`。 材料 (解析結果、フレームの値、M0 など) を自分で持ち、`pub fn step(&mut self, delta: i64) -> OnsetStep` (`delta` は出力時刻のフレーム数)
  - `Session::plan_onset(&self, track: TrackId, note: NoteId) -> Option<OnsetPlan>`。 解析のフレームの値がない、ない音符、解析結果のある歌ってみたボーカルでないときは `None`

決まり:
1. 目標の境 T は、`delta` が 0 なら今の `src.start`、ほかは Global Constraints の丸め。 曲の頭より前は負の倍数として扱う
2. 限界。 後ろ: `note.src.end` − ホップ以下の最大の倍数 (`NoteTooShort`)。 前: つながった前の音符があれば `前.src.start` + ホップ以上の最小の倍数 (`PreviousNoteTooShort`)、間のある前の音符があれば `前.src.end` (`PreviousNoteEnd`)、前に音符がなければ 0 (`SongStart`)。 限界が今の位置より内側なら、その向きの範囲は 0
3. 手の値を持つ音符がトラックに 1 つもなければ、2 だけで決め、値は書かない
4. あれば、今の位置から T か限界の近い方まで、境を 1 つずつ調べる。 1 つの境 p では、b = M0 で p を写して丸めた位置とし、触る音符の端を [M0 の始まり, b] と [b, M0 の終わり] (間のある前の音符は触らない) とする。 触る音符のどれかが手の値を持てば両方に値を書く。 持たなければ、書かずに解いて、だめなら両方に書く。 触った音符の端が上のとおりで、ほかの音符の端が M0 と同じなら、p は保てる。 長さ 0 になる b は保てない
5. 最初に保てない境の手前で止める。 その先は調べない
6. `at` は、T を限界と 5 の範囲に収めた位置。 `command` は、`at` が今の `src.start` なら `None`。 `stop` は、T が `at` より先のときだけ `Some` で、5 で止まったら `MovesHeardPosition`、限界なら 2 の理由
7. 向きごとに、調べた最後の境と、そこで止まったかを覚える。 書く値も覚えるか、作り直す

- [ ] **Step 1: 落ちるテストを書く** (1000 Hz、ホップ 5 の `Song`)
  - `PlacementSolver::move_note_start`: `split_merge_plan_tests.rs` の乱数の曲で、動かした版の `new` と、音符・間の材料が一致する (間 0、短い間の上限 10 と 11 をまたぐ所、間が 0 になる所を含む)
  - O5: つながった [100–400、400–700] の 2 つ目。 `delta` 2 は 400 (コマンドなし)、3 は 405。 ホップ 4 の曲で、ちょうど中間の `delta` 2 は後ろの 404、−2 は 400。 間 5 の [100–400、405–700] では 1 つ目が変わらない
  - O6: 上の曲で後ろは 695 まで、`delta` 295 は理由なし、300 は `NoteTooShort`。 前は 105 まで、−295 は理由なし、−300 は `PreviousNoteTooShort`。 間 5 の曲で前は 400 まで、−5 は理由なし、−10 は `PreviousNoteEnd`。 コマンドを当てた版で計画を作り直すと 395 へ動き、前の終わりも 395。 最初の音符 100–400 は 0 まで、−105 は `SongStart`。 もとから 1 フレームの長さの音符は、後ろへ動かず `NoteTooShort`
  - O7: `merge_songs`・`fixed_songs`・乱数の曲 (ホップ 5) の、すべての音符と両向きで、`step` の結果 (`at`・書く値・理由) が、テスト側で境を 1 つずつ `resolve_time_map` で解いた結果と一致する。 テスト側は `onset_plan.rs`・`note_edit.rs` の関数を使わない。 (動ける、途中で止まる、まったく動けない) の数がどれも十分にあること。 途切れた先でまた保てる場面が少なくとも 1 つ含まれること。 値の位置に置けずにいる音符が前・後ろにある場面、間が 10 と 11 をまたぐ場面を名前つきで置く
  - 大きな `delta` を 1 回渡した結果と、少しずつ渡した結果が同じ。 限界を越えて戻した結果も同じ
  - O11: 手で動かした音符、隣を動かして伸び縮みした音符 (出だしの終わり 50 の前後の境) で、コマンドを当てた版の端が literal のとおり
  - O9: 音の編集がないトラックで、`MoveNoteOnset` をトランザクションで当てても、再生の列が音源の参照のままで、ジョブが出ない (今の再生のテストの部品を使う)
  - O10: 音高・揺れ・無音を変えた音符で、編集の効く範囲が新しい境の前後で切り替わる
  - 計画の速さ: 3000 音符、すべて手の値、線を 200 境ぶん一気に動かす時間を測る `#[ignore]` のテスト。 release の値を報告に書く
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-core -p vox-model` が通る
- [ ] **Step 5:** `feat: 発音位置を動かせる範囲と理由を求める計画を加える (#250)` でコミットする

表のどれにも当たらない止まり方が見つかったら、直さずに報告する。

---

### Task 3: チェックと縦線の表示 (vox-app)

**Files:** Create: `crates/vox-app/src/onset_line.rs`、`app_tests/onset_edit.rs`。 Modify: `vocal_editor.rs`、`note_section.rs`、`app.rs`、`vocal_editor_view.rs`、`main.rs`、`app_tests.rs`、`app_tests/track_key.rs` など欄の配置のテスト

**Interfaces:**
- Produces:
  - `VocalEditorState::edit_onsets: bool` (起動時は偽。 保存しない)
  - `note_section::show` に `edit_onsets: &mut bool` と `edit_onsets_enabled: bool` を足す
  - `VoxApp::onset_edit_active(&self) -> bool`: `edit_onsets` が真で、表示対象に音符が 1 つ以上あり、解析のフレームの値があるとき真。 線の表示、ポインター、操作は、すべてこれで決める
  - `onset_line.rs`: `pub const ONSET_LINE_OVERHANG_PX: f32 = 8.0;`、`pub const ONSET_LINE_WIDTH_PX: f32 = 2.0;`、`pub fn onset_line(body: Rect) -> (f32, Rangef)` (x と縦の範囲)
  - `VocalEditorView::onset_lines: bool`

決まり: チェックの文は「発音位置を直す」。 どちらかを ON にしたら、もう一方を OFF にする (`note_section::show` の中で、押されたときだけ)。 「ガイド」への切り替えで、「カーブを描く」と同じ所で OFF にする。 線は、すべての音符とピッチカーブの後、再生位置の線の前に、`area` で切って描く。 x は、時間マップで写した本体の左端。

- [ ] **Step 1: 落ちるテストを書く**
  - O1: 起動時 OFF。 ON にして「ガイド」にすると OFF。 保存したファイルとアプリの設定に出ない。 ON にすると「カーブを描く」が OFF、その逆も。 表示対象なし、音符 0 個、フレームの値なしで無効、音符 1 個で有効。 右ペインを隠す、新規・開く、表示対象の切り替えでは変わらない (「カーブを描く」の今のテストと同じ場面)
  - O2: ON の間だけ、音符の数だけ線が出る (描いた図形の色・太さ・両端を literal で比べる)。 手で開始位置を動かした音符では動かした位置に、開始位置補正があればそれも足した位置に出る。 半透明の音符には出ない。 ON のままフレームの値のないトラックに替えると出ない
  - 欄: 高さ 184、チェックが「カーブを描く」の下にある
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 5:** `feat: 「発音位置を直す」のチェックと、音符の始まりの縦線を出す (#250)` でコミットする

---

### Task 4: 縦線のドラッグ (vox-app)

**Files:** Modify: `note_select_tool.rs`、`onset_line.rs`、`app/input.rs`、`app.rs` (`show_drag_text`)、`messages.rs`。 Test: `app_tests/onset_edit.rs`、`onset_line.rs`、`messages.rs`

**Interfaces:**
- Consumes: `Session::plan_onset`、`OnsetPlan::step`、`VoxApp::onset_edit_active`、`onset_line`
- Produces:
  - `onset_line.rs`: `pub const ONSET_GRAB_PX: f32 = 4.0;`、`pub fn onset_line_at(notes: &[(NoteId, Rect)], pos: Pos2) -> Option<NoteId>` (`notes` は描く順。 横の距離が最も近い線、同じなら後ろの要素)、`pub struct OnsetDrag { pub track: TrackId, pub plan: OnsetPlan, pub pointer: Pos2, pub stop: Option<OnsetStop> }`
  - `NoteSelectEnv::edit_onsets: bool` (`onset_edit_active` の値)、`NoteSelectTool::onset_drag(&self) -> Option<&OnsetDrag>`
  - `messages.rs`: `pub fn onset_stop_message(stop: OnsetStop) -> &'static str`

決まり:
1. 押した時点の `edit_onsets` を覚え、離すまで変えない。 真のとき、右端は探さず、`apply_press` (押した時点の仮の選択) もしない
2. 線の上を押したら、その音符の線を覚える。 本体・空いた場所・半透明の音符の当たり判定も今と同じに覚え、ドラッグにならずに離したら、その位置の今のクリックの規則を当てる
3. 線を押したときの距離は横だけで測る。 トランザクションを使う。 最初の `on_drag` の前に計画を 1 回作り、作れなければ始めない
4. 動きのたびに、x の差を `offset_delta_samples` でフレーム数にし、`step` の `command` があれば `update_transaction_from_base`、なければ `revert_transaction_draft`。 選択は変えない
5. 線でない所: 本体からのドラッグは何もしない (`can_begin` が偽)。 空いた場所と半透明の音符からは、今の範囲の選択
6. ポインター: `onset_edit_active` の間は、右端の上で変えず、線の上 (音符の領域の上、ほかの層に隠れていない、ボタンを押していない) と、線のドラッグの間は `ResizeHorizontal`。 境界のカーソルとの順は、右端の今の扱いと同じ
7. 文: 線のドラッグの間、`stop` があるときだけ `onset_stop_message` を `paint_wrapped_hover_text` で出す。 量は出さない

- [ ] **Step 1: 落ちるテストを書く** (`timing_drag.rs` の場面の部品を使う。 48000 Hz、100 px/秒、ホップ 240 なので 1 px = 480 フレーム = 境 2 つ)
  - O3: 線を横に 3.9 px はクリック、4 px はドラッグ。 縦に 40 px だけ動かして離すとクリック。 本体と右端の横・縦のドラッグで、版・履歴・選択が変わらない。 本体のクリックで選べ、Ctrl・Shift も今と同じ。 空いた場所からは範囲の選択。 線を動かしても、ほかの音符の選択が残る
  - O4: 線の左右 4 px ちょうどはつかめ、4.5 px はつかめない。 縦は上下 8 px の端と、その外。 6 px 離れた 2 つの線の間で近い方、ちょうど中間で手前の音符。 境目の線の 4.5 px 左 (前の音符の右端の範囲) でポインターが変わらず、ドラッグしても何も変わらない。 OFF に戻すと右端のポインターが出る
  - O5 (画面): 1300 ms の線を +10 px で、両方の `src` の境が 1400 ms
  - O8: 5 つの理由の場面で文が出て、止まる位置ちょうどでは出ない。 文は literal。 量の文は出ない
  - O14: 1 回のドラッグで履歴が 1 増え、Undo で両方の音符が戻る。 もとの位置で離すと増えない。 隣の境では増える。 Undo の後にもう一度ドラッグできる
  - O13 (画面): 直した音符と前の音符に白い線が付く
  - ON の間、右クリックのメニューと、← / →・↑ / ↓・S・J・Delete が今と同じに働く (代表の 2 つ)
  - ON のままフレームの値がないトラックでは、本体の縦のドラッグで音高が変わる
  - `onset_line_at` と `onset_stop_message` の単体のテスト
- [ ] **Step 2:** 対象のテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 5:** `feat: 縦線のドラッグで発音位置を直せるようにする (#250)` でコミットする

---

### Task 5: 文書

**Files:** Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md` (開発状況の行で、使える機能に足すだけ)

- [ ] **Step 1:** feature doc の `### 文書` に挙げた箇所を、1 つずつ実装に合わせて直す (O15)。 画面の文はコードの文字列と 1 字ずつ一致させる。 `docs/spec.md` には、発音位置の理由の文の表を、音符を動かすときの表とは別に置く (今の表は変えない)
- [ ] **Step 2:** `docs/` とコードのコメントを `f123`、`#250`、`発音位置`、「まだ」、`src` の「不変」で検索し、古くなった記述が残っていないことを見る (ほかの feature の分は残す)
- [ ] **Step 3:** `cargo fmt --all -- --check` と `cargo test -p vox-app` が通る
- [ ] **Step 4:** `docs: 発音位置の表示と修正を仕様書に書く (#250)` でコミットする
