# 本体と右端のドラッグで開始位置と長さを変える Implementation Plan (#248)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集で、音符の本体の左右のドラッグで開始位置を、右端の左右のドラッグで長さを変えられるようにし、量・止まった理由・警告をポインターの近くに出す。

**Architecture:** 今の `NoteSelectTool` の本体のドラッグを、最初の動きで「音高」と「時間」に分ける。 時間のドラッグは、`Session::plan_timing` の計画を 1 回だけ作り、動きのたびに `TimingPlan::step` の結果を `update_transaction_from_base` で当て直す。 画面は限界も位置も計算せず、計画の結果と、押した時点と今の時間マップを読むだけにする。

**Tech Stack:** Rust、egui 0.38、vox-app (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f121-timing-drag.md`。 規則と理由の文の正本は `docs/superpowers/specs/2026-12-22-phase3-timing-edit-design.md` の `## 合意要件` と `### 理由の文の一覧`

## Global Constraints

- 縦横の距離 4 px 以上でドラッグ。 その時点の横の差が縦の差より大きければ横、そうでなければ縦 (同じなら縦)。 離すまで変えない
- 右端の範囲は、本体の右端の線から内側へ 6 px。 本体の幅の 3 分の 1 が 6 px より小さければその幅。 縦は本体と同じ
- 「カーブを描く」が ON の間と、解析のフレームの値がないトラックでは、右端も横のドラッグも働かない (前者は今のカーブを描く操作のまま、後者は何も変えない)
- 動かせる範囲と理由は `TimingPlan` だけから得る。 画面専用の限界の計算を作らない
- 量の書式は `+35 ms`・`-35 ms`・`0 ms` (整数に四捨五入。 記号は ASCII)
- 警告の文は「伸び縮みが大きいため、不自然に聞こえることがあります。」(今の `STRETCH_WARNING_TEXT` を使い、書き写さない)
- 音高のドラッグの既存のテストは期待値を変えない。 斜めの動きが向きの規則だけを理由に落ちたときは、入力を縦の動きに直してよい。 それ以外の理由で既存のテストが落ちたら、直さずに報告する
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない

## Review Focus

- ドラッグ中にポインターがウィンドウの左や上の外へ出る: 文がウィンドウの中に残る (Task 2)
- 狭いウィンドウで長い理由の文が出る: 折り返して全文が読める (Task 2)
- ドラッグ中に拡大率が変わる: 次の動きで、今の拡大率で量を求め直し、値は壊れない (Task 1)
- Ctrl で、選んである音符を押してドラッグする: 音高のドラッグと同じく、選択を外さずに動かす (Task 1)
- 押してすぐ大きく動かして離し、途中の動きの出来事がない: 向きが決まり、離した位置の量で確定する (Task 1)

## `## 実装計画で決めること` への答え

- **ドラッグの持ち方:** `NoteSelectTool::drag` を `Option<BodyDrag>` にする。 `BodyDrag` は `Undecided(PitchDrag)`・`Pitch(PitchDrag)`・`Timing(TimingDrag)`。 `can_begin` は今の値で `Undecided` を作り、最初の `on_drag` で向きを決めて置き換える。 計画も最初の `on_drag` で、仮の版を作る前に 1 回だけ作る (トランザクションは始まっているが、仮の版は基の版のままなので、M0 は押した時点の版になる)。 `Session::plan_timing` の説明のコメントを、この条件に合わせて直す
- **理由の文の置き場所:** `messages.rs` の `pub fn timing_stop_message(stop: TimingStop) -> &'static str`。 f122 の ← / → も同じ関数を使う
- **警告の比べ方:** ドラッグを始めたときの `Arc<TimeMap>` を `TimingDrag` が持つ。 今の時間マップの音符と識別子で組にし、`stretch.out_of_range` かつ (選んだ音符 または `span` が違う) ものが 1 つでもあれば出す
- **幅と折り返し:** ドラッグの文は、最大の幅を 420 px (ウィンドウの内容の幅から左右の余白を引いた方が小さければそれ) として折り返す。 行は改行でつなぐ。 音符のホバーの文は今のまま折り返さない
- **テストの置き場所:** 新しい `app_tests/timing_drag.rs` (画面)、`timing_drag.rs` と `messages.rs` と `vocal_editor_view.rs` の `mod tests` (純粋な関数)。 具体値は各 Task

---

### Task 1: 横のドラッグと右端

**Files:** Create: `crates/vox-app/src/timing_drag.rs`、`crates/vox-app/src/app_tests/timing_drag.rs`。 Modify: `note_select_tool.rs`、`app/input.rs`、`app.rs` (要るときだけ)、`main.rs`、`app_tests.rs`、`app_tests/pitch_move.rs` (`pm3_a_horizontal_move_does_not_change_the_pitch`)、`crates/vox-core/src/session.rs` (`plan_timing` のコメントだけ)

**Interfaces:**
- Consumes (vox-core。 変えない):
  - `Session::plan_timing(&self, TrackId, &[NoteId], TimingEdit) -> Option<TimingPlan>`、`TimingPlan::step(&self, i64) -> TimingStep { delta: i64, command: Option<Command>, stop: Option<TimingStop> }`
  - `Session::update_transaction_from_base(Command)`、`Session::revert_transaction_draft()`、`Session::time_map(TrackId) -> Option<Arc<TimeMap>>`
  - `timeline.rs` の `offset_delta_samples(px: f64, pixels_per_second: f64, sample_rate: u32)` (レーンのドラッグと同じ換算。 最も近いフレームに丸めることを確かめて使い、非公開なら `pub(crate)` にする)
- Produces:
  - `timing_drag.rs`:
    - `pub const RIGHT_EDGE_WIDTH_PX: f32 = 6.0;`
    - `pub fn right_edge_at(notes: &[(NoteId, Rect)], pos: Pos2) -> Option<NoteId>` (`notes` は描く順)
    - `pub struct TimingDrag { pub track: TrackId, pub edit: TimingEdit, pub selected: Vec<NoteId>, pub plan: TimingPlan, pub base_map: Arc<TimeMap>, pub pointer: Pos2, pub delta: i64, pub stop: Option<TimingStop> }`
  - `NoteSelectEnv` に `pub timing: Option<TimingDragEnv>`。 `pub struct TimingDragEnv { pub pixels_per_second: f64, pub sample_rate: u32 }`。 表示対象のトラックに解析のフレームの値があるときだけ `Some`
  - `NoteSelectTool::timing_drag(&self) -> Option<&TimingDrag>`。 横のドラッグの最中で、計画があるときだけ `Some`
  - `NoteSelectTool::grabbed_note` は `Pitch` のときだけ `Some` (横のドラッグで鍵盤の枠を出さない)

決まり:
1. `right_edge_at`: `pos` を (端を含めて) 含む最後の四角 F を探す。 `pos.x` が F の左端の線の上 (`==`) で、`pos` を含み右端が F の左端と同じ別の四角 P があれば P を返す (境目は前の音符の右端)。 そうでなければ、`pos.x >= F.right − min(6, F の幅 ÷ 3)` のとき F を返す
2. `on_press`: `draw_curve` が偽で `env.timing` が `Some` のとき、`right_edge_at` が返した音符を `pressed_on` にし、右端を押したことを覚える。 それ以外は今の当たり判定。 クリックと選び方は `pressed_on` への今の規則をそのまま使う
3. `distance` は、いつも縦横の両方で測る (`dx.hypot(dy)`)
4. 最初の `on_drag`: `|dx| > |dy|` なら横。 横で `env.timing` か計画がなければ、離すまで何もしない。 縦は今の処理のまま
5. 横の `on_drag`: δ = 今の x − 押した x を換算したもの。 `plan.step(δ)` の `command` があれば `update_transaction_from_base`、なければ `revert_transaction_draft`。 `delta`・`stop`・`pointer` を覚える

- [ ] **Step 1: スタブを置いてコンパイルを通し、落ちるテストを書く。** 画面の場面は `app_tests/time_map_view.rs` の `scene`・`voiced_at`・`moved` を `pub(super)` にして使う (48000 Hz、100 px/秒 なので 1 px = 10 ms = 480 フレーム、音源 10 秒、ホップ 240)。 時刻は ms で書き、48 を掛けてフレームにする
  - D1: (3.9, 0) は離すとクリック、(4, 0) はドラッグ。 (4, 4) は音高、(4.5, 4) は開始位置。 横で始めて縦に 40 px 動かしても音高は変わらず、縦で始めて横に 40 px 動かしても `timing.manual` は `None`
  - D2: 1000〜1300 の音符を +10 px で `timing.manual` = (1100 ms, 300 ms)、中心音高はそのまま。 右端をつかんで上へ 19 px で音高が +100 セント、`timing.manual` は `None`
  - D3: 「カーブを描く」ON で本体と右端を横になぞると `curve_override` が付き、`timing.manual` は `None`。 解析のフレームが `None` の場面で横に 40 px 動かしても、ドキュメントと履歴が変わらない
  - D4: 幅 30 px の音符で、右端の線から内側 6 px は右端、6.5 px は本体。 幅 12 px の音符で、内側 4 px は右端、4.5 px は本体。 右端を +10 px で長さが 100 ms 延び、開始はそのまま。 左端をつかむと開始が変わる。 つながった 2 つの境目の線の上は前の音符の右端、その 0.5 px 右は後ろの音符の本体。 `right_edge_at` の単体のテストに、縦の範囲の外と、音高が違って後ろの音符だけが `pos` を含む境目を足す
  - D6: [1000–1300、1300–1600、1600–1900 (手: 1600, 300)] で 2 を選び、+20 px (範囲の端 200 ms) と +25 px で開始が 1500 ms のまま、+25 から +19 px へ戻すと 1490 ms。 1000–1300 を手で (1000, 400) に延ばし、1300–1600、1600–1900 (手: 1600, 300) と続く場面で 1 を +15 px 動かすと、+100 ms で長さ 400 ms のまま止まる。 間が 0 と 10 ms の両方
  - D7: [500–800、800–1100、9600–9900] で 1 と 3 を選んで右へ動かすと、3 が曲の終わりに届く +90 ms で両方が止まる。 右端で 2 つの列を選んで動かすと、列の先頭の長さと 2 つ目以降の開始が変わる。 選んでいない音符を、修飾なし・Ctrl・Shift でつかんで横に動かした後の選択が、上へ動かした後の選択と同じ。 Ctrl で選んである音符をつかんでも選択が残る
  - D8: [1300–1600、1600–1900 (手: 1600, 300)] を間 0 と 10 ms で。 本体を +10 px で 1 が縮み (開始 1400、長さ 200)、2 は動かない。 右端を +10 px で 2 の開始が 100 ms 後ろ、終わりはそのまま、間の長さは同じ
  - D10: 1 回のドラッグで履歴が 1 増え、1 回の Undo で戻る。 押した点に戻して離すと増えず `manual` は `None`。 1 フレーム (1/480 px) 残して離すと 1 増える
  - D14: 右端のドラッグで値を書いた列の音符と C に手で直した線が付き、時間マップが縮めただけの隣には付かない (`manual_line_ranges`)
  - D9 (表示と音): ドラッグの間、隣の音符の本体、ピッチカーブ、上段の波形が動き、左の列の鍵盤の枠が出ない。 再生中の音が新しい位置に替わることは、既存の画面の音のテスト (`app_tests/audio.rs` の `read_left` を使うもの) の形に合わせて確かめる
  - フォーカスを失うとその時点の値で確定し、ドキュメントの差し替えでは確定しない
  - Review Focus の 3〜5 行目
- [ ] **Step 2:** `cargo test -p vox-app timing_drag` で、アサーションで落ちることを見る
- [ ] **Step 3:** 上の決まりのとおりに実装し、`note_select_tool.rs` の先頭の説明と各コメントを、今の動きに合わせて直す
- [ ] **Step 4:** `pm3_a_horizontal_move_does_not_change_the_pitch` を、解析のフレームのある場面で「ドラッグになり、開始位置が変わり、音高は変わらない」に直す
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` がすべて通る
- [ ] **Step 6:** `feat: 音符の本体と右端の左右のドラッグで開始位置と長さを変える (#248)` でコミットする

---

### Task 2: ポインターの近くの文と、ポインターの形

**Files:** Modify: `timing_drag.rs`、`messages.rs`、`correction_result.rs` (`STRETCH_WARNING_TEXT` を `pub(crate)` に)、`vocal_editor_view.rs`、`app.rs` (`show_vocal_editor`)、`app/input.rs`。 Test: `app_tests/timing_drag.rs` と各 `mod tests`

**Interfaces:**
- Consumes: Task 1 の `TimingDrag`、`NoteSelectTool::timing_drag`、`right_edge_at`
- Produces:
  - `messages.rs`: `pub fn timing_stop_message(stop: TimingStop) -> &'static str`
  - `timing_drag.rs`: `pub fn amount_text(delta: i64, sample_rate: u32) -> String`、`pub fn has_stretch_warning(drag: &TimingDrag, now: &TimeMap) -> bool`、`pub fn drag_text(drag: &TimingDrag, now: &TimeMap, sample_rate: u32) -> String` (量、理由、警告の順に、あるものだけを改行でつなぐ)
  - `vocal_editor_view.rs`: `pub fn paint_wrapped_hover_text(ctx: &egui::Context, pointer: Pos2, text: &str)`。 見た目は `paint_hover_text` と同じ部品を使い、`DRAG_TEXT_MAX_WIDTH: f32 = 420.0` で折り返す。 `hover_text_origin` は、左と上にもはみ出さないようにする

決まり:
1. 文は、`timing_drag()` が `Some` の間、`TimingDrag::pointer` の近くに出す。 領域の外へ出ても出し続け、離すと消える
2. 右端の「↔」は、ボタンを押していないとき、`over_note_area` かつ `is_base_layer_at` で、「カーブを描く」が OFF、表示対象に解析のフレームの値があり、`right_edge_at` が `Some` のときに設定する。 パネルの境界のカーソルより前に設定して、境界を勝たせる
3. 右端を横にドラッグしている間 (`edit == RightEdge`) は、ポインターの位置によらず「↔」。 境界のカーソルより後に設定する。 縦のドラッグと、本体の横のドラッグでは変えない

- [ ] **Step 1: スタブを置いてコンパイルを通し、落ちるテストを書く**
  - `timing_stop_message`: design doc の表の 14 行と、13・14 の「後ろの」の 2 行を、literal で全部確かめる
  - D11 `amount_text` (48000 Hz): 1680 → `+35 ms`、−1680 → `-35 ms`、0 → `0 ms`、23 → `0 ms`、24 → `+1 ms`、−23 → `0 ms`、−24 → `-1 ms`。 44100 Hz の 22 → `0 ms`、23 → `+1 ms`。 画面では、範囲の端 +200 ms の場面で +25 px 動かして `+200 ms`
  - D12 (画面): 次の表の場面で、範囲の端では理由の行がなく、その先で出る。 離すと文が消える

    | 文 | 音符 (ms。 「手」は手で決めた (開始, 長さ)) | 選択と操作 | 端 |
    | --- | --- | --- | --- |
    | 1 | 1300–1600、1600–1640 | 1、本体と右端 | 0 |
    | 2 | 1000–1040、1040–1340 | 2、本体 | 0 |
    | 3・5 | 1000–1300、1300–1600、1600–1900 (手 1600, 300) | 2、本体 | +200 で 3、−200 で 5 |
    | 4 | 同上 | 2、右端 | +200 |
    | 6 | 1000–1300、1400–1700、1800–2100 | 2、本体 | +290 |
    | 7・12 | 同上 | 2、右端 | +90 で 7、−200 で 12 |
    | 8 | 1000–1040、1100–1400 | 2、本体 | −50 |
    | 9 | 1000–1300 | 1、本体 | −995 |
    | 10 | 9000–9300 | 1、本体と右端 | +690 |
    | 11 | 1000–1040 | 1、右端 | 0 |
    | 13・14 (前の) | 1000–1300 (手 1300, 300)、1300–1600、1600–1900 | 2、本体で 13、右端の + で 14 | 0 |
    | 13 (後ろの)。 途中で跳ぶ手前 | `timing_plan_tests.rs` の `jump_to_value` (200 Hz) の各時刻に 1811 を足し、240 を掛けたフレーム | 2、本体 | +12 フレーム分 (6 px) では出ず、+16 (8 px) で出る |
    | 14 (後ろの) | `p9_a_displaced_note_behind_the_selection` の各時刻に 1862 を足し、240 を掛けたフレーム | 2、右端の − | 計画の範囲の外 |

    端が 0 の場面では、4 px 以上動かしてから押した点の 1 フレーム先 (1/480 px) へ戻し、`0 ms` と理由が出ることと、押した点ちょうどでは理由が出ないことを確かめる
  - D13: 伸縮比がちょうど 0.5 と 2.0 では警告がなく、1 フレーム外で出る。 動かした音符が外れる場合と、吸収した隣の音符が外れる場合の両方。 値は `docs/tech-spec.md` の時間マップの規則から手で求め、求め方をコメントに書く。 離れた音符が前から外れている場面では、別の音符を動かしても出ない
  - D5: 右端の線の内側 6 px で「↔」、6.5 px で違う。 右端の横のドラッグの間は領域の外でも「↔」、離すと戻る。 縦のドラッグ、本体の横のドラッグ、「カーブを描く」ON、解析のフレームなし、開いた音符のメニューの下では「↔」にならない
  - `hover_text_origin`: 左と上の外のポインターで、`bounds` の左上に収まる。 今の期待値は変えない。 理由 9 の文が 420 px 以内の幅で折り返し、全文が出る
  - 理由と警告が両方あるとき、量・理由・警告の順に出る
- [ ] **Step 2:** `cargo test -p vox-app` の対象のテストが、アサーションで落ちることを見る
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` がすべて通る
- [ ] **Step 5:** `feat: 動かした量と止まった理由をポインターの近くに出す (#248)` でコミットする

---

### Task 3: ガイドの文と文書

**Files:** Modify: `crates/vox-app/src/guide.rs`、`app_tests/guide.rs`、`app_tests/guide_manual_step.rs`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md`

**Interfaces:** Consumes: Task 1・2 の名前。 Produces: なし

- [ ] **Step 1:** 2 つのテストの説明の文を、feature doc の `### ガイドの文` の文に変え、落ちることを見る。 右ペインの幅で折り返して全文が出ることを確かめる今のテストが、新しい文でも確かめていることを見る (D15)
- [ ] **Step 2:** `guide.rs` の文を変え、テストを通す
- [ ] **Step 3:** feature doc の `### 文書` に挙げた箇所を、1 つずつ実装に合わせて直す (D16)。 ← / → とメニューと、発音位置の修正は、まだ使えないまま残す。 間の長さの数値は `docs/spec.md` に書かない。 理由の文は、design doc の表と 1 字ずつ一致させる
- [ ] **Step 4:** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 5:** `docs: ドラッグでのタイミングの編集をガイドと仕様書に書く (#248)` でコミットする
