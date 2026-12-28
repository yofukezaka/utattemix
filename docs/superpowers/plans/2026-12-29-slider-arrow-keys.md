# スライダーの ← / → Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** すべてのスライダーで、押すと白い枠が付き、← / → で値を細かく変えられるようにする。

**Architecture:** フォーカスの移し方とキーの処理を、部品ではなくアプリの入力処理 (`app/input.rs` の出来事のループ) に集める。 ← / → の押下は、出来事の順にスライダーの分だけを egui の入力から抜き取り、ループの中で値に当てる。 部品 (`slider.rs`) は、枠を描くことと、egui がフォーカスを動かさないようにすることだけを受け持つ。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f212](../specs/2026-12-29-f212-slider-arrow-keys.md)、[design doc](../specs/2026-12-29-guide-slider-dialog-polish-design.md) の `### スライダーのフォーカスとキー`、[Issue #462](https://github.com/yofukezaka/utattemix/issues/462)

## Global Constraints

- 対象は、音量 (「詳細」とトラック一覧)、パン、揺れ (「詳細」とガイドの ①-4)、ふらつき、補正率、タイミングの強さのすべて。 「枠」はキーボードのフォーカスがあることを示し、部品の内側に 1 px の白い線、角は 12 px。 隠れた部分には描かない
- 1 回の増減は、音量 0.5 dB の倍数へ、パン 0.05 の倍数へ、揺れ・ふらつき・補正率・タイミングの強さは 1%。 刻みの間の値からは、押した向きの次の刻みへ動かす。 0.0 はちょうど 0.0 (`-0.0` でもない) にする。 範囲の端で止め、吸い付かない
- 音量、パン、揺れ、ふらつきは、1 回の押下が「元に戻す」の 1 回。 値が変わらなければ増やさない。 補正率とタイミングの強さは対象外
- 枠がある間、← / → は修飾キーの有無によらず音符を動かさない。 修飾キー付きではスライダーも動かさない。 ↑ / ↓ は今のまま音符の高さを動かし、枠は移らない
- 音符を選んでいるときの ↑ / ↓、吸い付き、クリックとドラッグでの値の決まり方、保存形式、アプリの設定、依存ライブラリは変えない。 egui の設定 (`SurrenderFocusOn`) も変えない (数値の欄が確定する時点が変わるため)
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## egui 0.38.0 の注意 (ソースで確かめた。 `~/.cargo/registry/src/*/egui-0.38.0`)

- `Memory::set_focus_lock_filter` は、前の描画でもフォーカスがあった部品にしか効かない (`src/memory/mod.rs` 929〜937 行)。 フォーカスを得た描画と同じ描画と、その次の描画に届いた矢印キーは、`begin_pass` がフォーカスの移動 (`focus_direction`) にし、`end_pass` が隣の部品へ移す (594〜640、655〜663 行)。 そこで、スライダーにフォーカスがある描画で矢印キーの押下があったら、描画の間に `Memory::move_focus(FocusDirection::None)` を呼んで移動を取り消す。 同じ描画で矢印の後に Tab があるときは、Tab の移動を消さない
- egui は、クリック (6 px 以下の移動、0.8 秒以下) を、その部品の上でない所で離すと、部品を置く時点でフォーカスを外す (`src/context.rs` 1863〜1872 行)。 スライダーを押して外で離したときは、部品を置いた直後、枠を描く前に `request_focus` し直す (1 描画でも枠が消えないようにする)。 `Response::has_focus` は呼んだ時点の状態を返す
- 描かれなくなった部品と無効になった部品のフォーカスは、egui が外す

## 実装計画で決めること への答え

- キーの処理の置き場所: 部品でもショートカットの処理でもなく、`handle_input` の出来事のループ。 `handle_shortcuts` の前に、出来事を届いた順に見て、その時点でスライダーにフォーカスがある (押しで移る分を含む) ときの ← / → の押下を egui の入力から抜き取り、残りの出来事との順を保ってループに渡す (`InputEvent::SliderArrow { … }`)。 抜き取った押下は、ショートカットにも `egui::Slider` にも届かない。 修飾キー付きの押下も抜き取り、何もしない
- 外の押しと上の押しの判定: ループの `Press`・`SecondaryPress`・`MiddlePress` の先頭 (`on_base_layer` の分岐より前)。 押した位置が、基本の層で、有効なスライダーの見えている部分の上なら、左ボタンのときだけフォーカスを渡す。 そうでなければ、フォーカスがスライダーにあるときだけ外す (入力欄などのフォーカスには触らない)。 補正率とタイミングの強さも、ここで `request_focus` する。 右と中のボタンは、スライダーの上でも外で押したのと同じに外す
- 補正率とタイミングの強さで縦の矢印と修飾キー付きを止める方法: 横は上の抜き取り。 縦は、`ui.add(Slider)` の後に、縦横とも真の `EventFilter` を設定し直す
- Space と Enter のクリック扱い: アプリはスライダーの `Response::clicked` を読まず、押しは元の出来事 (`Event::PointerButton`) で判定するので、フォーカスも吹き出しも反応しない。 テストで固定する
- 刻みの式: `position = value * steps_per_unit` (音量は 2.0、パンは 20.0)。 `|position - position.round()| <= 1e-9` なら刻みの上とみなして `round() ± 1`、そうでなければ向きに応じて `ceil` か `floor`。 結果を `i64` にしてから `steps_per_unit` で割り、範囲に収める (掛け算を重ねないので誤差がたまらず、0 はちょうど `0.0`)
- 吹き出しの残り時間: `track_volume_key: Option<(TrackId, f64)>` (期限。 `InputState::time` の秒 + 1.0)。 `time >= 期限` で消す。 出している間は、残りの秒数で `request_repaint_after` を呼ぶ
- 直すテストと具体値は、各タスクのとおり

## Review Focus

1. 描画が遅れて、1 フレームに「押し、離し、→、→」や「→、外の押し、→」がたまる: 出来事の順のとおりに効く (Task 1、2)
2. 「詳細」のトラックの切り替えで同じ識別子の部品が別のトラックを指し、前の枠のまま新しいトラックの音量が変わる (Task 1)
3. 押したまま外で離した描画で、枠が 1 描画だけ消えるか、直後の矢印キーでフォーカスが隣へ移る (Task 1)
4. ドラッグや確認の画面の間に届いた ← / → が、後からまとめて効くか、`egui::Slider` に届いて値が動く (Task 2)
5. 何も操作しないと次の描画が来ず、吹き出しが 1 秒を過ぎても残る (Task 3)

---

### Task 1: 枠とフォーカス

**Files:**
- Create: `crates/vox-app/src/app/slider_focus.rs` (スライダーの一覧、フォーカスの受け渡しと外し方。 `impl VoxApp`)
- Modify: `crates/vox-app/src/slider.rs` (枠、フィルター、外で離したときの保持)、`app/input.rs`、`app.rs` (`Layout` と状態、描画の後の見直し)、`auto_correction_section.rs`・`note_section.rs`・`guide.rs`・`inspector.rs`・`track_list.rs`・`scale_slider.rs` (描いたスライダーの位置を返す)
- Test: `crates/vox-app/src/app_tests/slider_focus.rs` (新規)、`slider.rs` の単体テスト、`app_tests/` の `inspector.rs`、`scale_slider.rs`、`track_row.rs`、`timing_nudge.rs`、`pitch_move.rs`、`shortcuts.rs` ほか、失敗したもの

**Interfaces:**
- Produces (Task 2 と 3 が使う):
  - `pub(crate) enum KeyedSlider { Volume { track: TrackId, place: SliderPlace }, Pan { track: TrackId }, Scale(NoteScaleKind), CorrectionPercent, TimingPercent }` (`Debug, Clone, Copy, PartialEq`)
  - `pub(crate) struct ShownSlider { pub target: KeyedSlider, pub id: Id, pub visible: Rect, pub enabled: bool }`。 `visible` は見えている部分 (全部が隠れていれば正の面積を持たない)
  - `Layout::sliders: Vec<ShownSlider>`: 直近の描画で置いたすべてのスライダー (全部が隠れているものと無効のものも含む)
  - `VoxApp::focused_slider(&self, ctx: &egui::Context) -> Option<ShownSlider>`
  - `InputEvent::SliderArrow { increase: bool, plain: bool }` (`plain` は修飾キーなし)。 Task 1 ではループで受けて何もしない

**決まり** (design doc の `#### 枠が付くとき、外れるとき` の表を正本とする):
- 枠は `draw_slider` と `percent_slider` で同じ関数で描く
- 描画の後に見直す: 枠のあるスライダーが見えたら「見えた」と覚え、覚えた後に全部が見えなくなったらフォーカスを外す。 一度も見えていない (Tab で移った) 間は外さない。 フォーカスを得たときの対象 (`KeyedSlider`) を覚え、同じ識別子の対象のトラックが変わったら外す。 `Scale` は選んだ音符が変わっても対象が同じなので残る
- スライダーにフォーカスがある間 (全部が見えていないときも) は、← / → を抜き取るので、音符は動かない。 フォーカスがなければ今のまま

- [ ] **Step 1: 失敗するテストを書く** (`app_tests/slider_focus.rs`。 8 本のスライダー (「詳細」の 6 本、トラック一覧、ガイドの ①-4) を表で回せるものは回す)
  - K1: つまみのクリック、溝のクリック、ドラッグのそれぞれで、ボタンを押した描画に枠が描かれる。 Tab で移っても付く。 音符を選んでいないときの揺れとふらつき (無効) には、押しても付かない
  - K2: 枠は `Rect` = 部品の矩形、内側、1 px、白、角 12 px で、すべて同じ。 トラック一覧で行が半分隠れるとき、枠の図形の切り抜きが一覧の表示の中
  - K3 (枠と音符の分): 音符を選んで枠がある間、←、→、Shift+←、Shift+→、Ctrl+→、Alt+→ で音符の `timing` も履歴の数も変わらず、枠が残る
  - K4: 音符のクリック、5 px と 7 px の動き、0.7 秒と 0.9 秒の押し、右ボタン、中ボタン、メニューの上、別ウィンドウの上の、押した描画で枠が消え、次の → で音符が 10 ms 動く。 ほかのスライダーを押すと枠がそちらへ移る
  - K5: スライダーを押して、部品の端の 2 px 外 (egui がクリックとみなす) と 50 px 外で離したとき、どの描画でも枠がある。 部品の端の 1 px 内側で離したときも同じ。 ホイールを回しても残る
  - K6: ↑ で選んだ音符の高さが動き、枠は同じスライダーに残る。 Esc で枠と音符の選択がなくなる
  - 押した次の描画と、押したのと同じ描画に ↑、→ が届いても、枠が隣の部品へ移らない (egui の注意の 1 つ目)
  - K7 (枠の分): design doc の表の「外れる」変化のすべて。 同じ `TrackId` でない別のトラックを「詳細」に出したとき。 スクロールで 1 px だけ見えている間は残り、全部が隠れると外れる。 Tab で全部が隠れているスライダーへ移ると残り、次の Tab で先の部品へ進み、その間の → で音符が動かない。 選んだ音符が 1 個以上の別の音符に変わると残り、0 個で外れる
  - Space と Enter で枠も値も変わらず、吹き出しも出ない
  - 1 フレームに「→、外の押し、→」がたまったとき、2 つ目の → だけが音符を動かす
- [ ] **Step 2: 実装する** — `draw_slider` と `percent_slider` のコメントと `scale_slider.rs`・`handle_shortcuts` のコメントの「キー操作では値を変えない」も合わせる
- [ ] **Step 3: 前提が変わったテストを直す** — 直してよいのは「枠がない」「スライダーにフォーカスがあっても音符が動く」前提のものだけ
- [ ] **Step 4: 検査とコミット** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る。 `feat: 押したスライダーに枠を付け、枠がある間は ← / → で音符を動かさない (f212)`

---

### Task 2: ← / → で値を変える

**Files:**
- Create: `crates/vox-app/src/slider_step.rs` (刻みの純粋な関数)
- Modify: `crates/vox-app/src/app/slider_focus.rs`、`app/input.rs`
- Test: `slider_step.rs` の単体テスト、`crates/vox-app/src/app_tests/slider_keys.rs` (新規)、`slider.rs` の `r6_the_arrow_keys_move_the_percent_slider_by_one` ほか、失敗したもの

**Interfaces:**
- Consumes: Task 1 の `KeyedSlider`、`ShownSlider`、`focused_slider`、`InputEvent::SliderArrow`
- Produces:
  - `pub(crate) fn step_volume(db: f64, increase: bool) -> f64`、`pub(crate) fn step_pan(pan: f64, increase: bool) -> f64`、`pub(crate) fn step_percent(percent: u32, increase: bool, max: u32) -> u32`
  - `VoxApp::step_slider(&mut self, ctx: &egui::Context, increase: bool)`: フォーカスのあるスライダーを 1 回動かす。 Task 3 がトラック一覧の音量の分岐に吹き出しを足す

**決まり:**
- 動かさない場面: 確認の画面 (`modal_open`)、ポップアップが開いている (`Popup::is_any_open`)、どれかのボタンを押しているかトランザクションの最中、`flow.closing`、文字の入力欄にフォーカス、`visible` が正の面積を持たない、`enabled` が偽、`plain` が偽。 抜き取った押下は捨て、後で効かせない
- 当てる前に `commit_pending_input` を呼ぶ。 音量とパンは値が同じならコマンドを送らない。 揺れとふらつきは、`scale_view` の % から 1% 動かした値を、選んだすべての音符に `Command::SetNoteScale` で当てる (端にいても当てる。 変わらなければ vox-core が履歴を増やさない)
- 補正率とタイミングの強さは `correction_percent`・`timing_percent` を直接変える

- [ ] **Step 1: 失敗するテストを書く**
  - 単体 (K8、K10): `step_volume`: -3.2 → 増 -3.0、減 -3.5。 -3.0 → 増 -2.5、減 -3.5。 -0.5 → 増 0.0、0.5 → 減 0.0 (`to_bits() == 0.0f64.to_bits()`)。 -0.2 → 増 0.0。 6.0 → 増 6.0、減 5.5。 -60.0 → 減 -60.0、増 -59.5。 5.8 → 増 6.0。 `-3.0 + 1e-13` は刻みの上とみなし、増で -2.5、減で -3.5。 -3.001 → 増 -3.0。 -2.999 → 減 -3.0
  - 単体: `step_pan`: 0.0 → 増 0.05、減 -0.05。 0.07 → 増 0.1、減 0.05。 0.3 から減を 6 回で、ちょうど 0.0。 1.0 → 増 1.0。 -1.0 → 減 -1.0。 0.0 から増 20 回と減 20 回で、ちょうど 0.0
  - 単体: `step_percent`: 49 → 50 → 51、99 → 100 → 100、1 → 0 → 0、199 → 200 → 200 (max 200)
  - 画面: K1 (8 本のそれぞれで → と ← が増減)、K3 (Shift+→、Ctrl+→、Alt+→ で値が変わらない)、K7 (外れた後の → で前のスライダーの値が変わらない。 別のトラックを出した後にそのトラックの音量とパンが変わらない。 選んだ音符が変わった後の → は今の選択に効く)、K9 (補正率 49 → 50 → 51、揺れ 99 → 100 → 101 で吸い付かない。 揺れが 80%、120%、100% の 3 つの音符で、基準の 80% から → で全部が 81%)、K10 (8 本の両端)
  - K11: → を 3 回 (うち 2 回は `repeat: true`) と、1 フレームに 3 回で、どちらも履歴が 3 増え、「元に戻す」1 回で 1 刻みだけ戻る。 端での押下では増えない。 音量の欄に入力中の値があるときは、その確定と合わせて 2 増える。 補正率とタイミングの強さでは増えない
  - K15: 確認の画面、「ファイル」メニュー、キーの一覧、別の操作のドラッグの最中、同じスライダーのドラッグの最中、閉じる処理の最中、文字の入力欄に入力している間に届いた → で値が変わらず、その状態が終わった後にも効かない
  - 1 フレームに「溝の押し、離し、→」がたまったとき、押した位置の値から 1 刻み動く
- [ ] **Step 2: 実装する**
- [ ] **Step 3: 検査とコミット** — Task 1 と同じ 3 つが通る。 `feat: スライダーの値を ← / → で変えられるようにする (f212)`

---

### Task 3: 音量の吹き出し、ショートカット一覧、文書

**Files:**
- Modify: `crates/vox-app/src/app.rs` (`show_track_volume_text`、再描画の要求)、`app/slider_focus.rs`、`volume_text.rs` (コメント)、`shortcut_window.rs`
- Test: `crates/vox-app/src/app_tests/track_row.rs` か `slider_keys.rs`、`shortcut_window.rs`、`fonts_layout.rs`
- Docs: f212 の `### 文書` の表のすべて (`docs/spec.md`、`docs/design-system.md`、`docs/tech-spec.md`、`docs/glossary.md`)

**Interfaces:**
- Consumes: Task 2 の `step_slider`

**決まり:** トラック一覧の音量に枠があって修飾キーなしの ← / → が効く場面で押したら、押した時点から 1 秒間、変えた後の値の吹き出しを `volume_text::paint` で出す。 押すたびに数え直し、端で値が変わらなくても出す。 枠が外れる、行が縮小・非表示・消滅する、つまみの全部が一覧の外にある、のどれかなら出さない。 枠が外れた後に枠を付け直しても、前の分は出さない。 マウスで押している間の吹き出しは変えない。 「詳細」の音量では出さない

- [ ] **Step 1: 失敗するテストを書く**
  - K12: 押した直後と 0.99 秒後に `-2.5 dB` が出て、1.0 秒後に消える。 0.9 秒後にもう一度押すと、そこから 1 秒。 端 (6.0 dB) での → でも `6.0 dB` が出る。 「詳細」の音量では出ない。 入力がなくても消えるように、次の描画の要求が残り時間以下で出ている
  - K13: 1 秒の間に、外の押し、行の縮小、トラック一覧を隠す、トラックの削除、別の行のスライダーの押し、のそれぞれで次の描画にない。 つまみが 1 px 見えていれば出て、全部が外なら出ない
  - K14: `("スライダー", "Alt を押しながらドラッグ", "吸い付かせずに動かす")` の次の行が `("", "クリックした後に ← / →", "値を減らす、増やす")`
- [ ] **Step 2: 実装する**
- [ ] **Step 3: 文書を直す** — f212 の `### 文書` の表のとおり。 スライダーに共通の決まり (枠、増減の量、効かない場面、「元に戻す」) は `docs/spec.md` の 95〜100 行の箇条に置き、ほかの箇所はそこを指す
- [ ] **Step 4: 検査とコミット** — Task 1 と同じ 3 つが通る。 `feat: 音量のキー操作で吹き出しを出し、ショートカット一覧に載せる (f212)`
