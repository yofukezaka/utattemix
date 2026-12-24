# テンポと拍子の画面 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ツールバーの BPM か拍子を押すと開く小さな画面で、テンポ・拍子・小節の頭・区切りを手で直せるようにする (Issue #260)。

**Architecture:** 画面は `crates/vox-app/src/tempo_window.rs` の `TempoWindow` が持つ (開いているかと、入力中の BPM の欄)。 書き換えの規則は vox-core の既存のコマンドだけが持ち、画面は再生位置を渡して 1 回適用する。 ボタンを選べるかは、同じコマンドを `Command::apply_to` で試した結果で決め、規則を 2 か所に書かない。

**Tech Stack:** Rust、egui 0.38、egui_kittest (既存)。 依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f132-tempo-window.md` (W1〜W12)。 design doc は `docs/superpowers/specs/2026-12-22-phase3-tempo-key-offset-design.md` の `### 自動の値と手の値` の操作の表と `### 文言` の「そのほか」。

## Global Constraints

- 文言 (一字も変えない): 題 `テンポと拍子`。 `BPM`、`半分にする`、`2 倍にする`、`拍子`、`再生位置を小節の頭にする`、`再生位置からテンポを変える`、`この区切りを削除する`、`自動判定の値に戻す`、区切りが 2 つ以上なら `<n> 小節目からのテンポ`。 項目はこの順に並べる (区切りの行だけは最上段。 判断の記録を参照)
- 入力できる BPM は 20 以上 400 以下 (`vox_core::TEMPO_BPM_MIN`・`TEMPO_BPM_MAX`)。 範囲の外は端に収める
- BPM の表示は四捨五入で小数第 2 位まで、末尾の 0 を省く (`toolbar::format_bpm` と同じ規則)。 中の値は丸めない
- 1 つの操作は 1 つの履歴。 キー、音符、開始位置は変えない
- 開いているかどうかは保存しない。 外側を押しても閉じない
- 画面を開いたまま、再生・停止、再生位置の移動、表示の拡大・縮小ができる
- テストの期待値は literal で書き、境界は両側の値で確かめる。 名前は英語、コメントは日本語。 個人のパス、音源のファイル名、曲名を書かない
- 判定値のあるドキュメントは `Command::ApplyKaraokeAnalysis` で作る
- 仮の実装を残さない。 先の Issue (#261 のキーの一覧、#262 の自動の判定) に手を付けない

## Review Focus

1. 入力の途中で再生位置が次の区切りへ進む (再生中)。 入力を始めた区切りだけが変わる → Task 2
2. 「区切りを足す」と行が増えて、ボタンがポインターの下でずれ、続けて押すと別の操作になる。 区切りの行の高さをいつも空けておき、ボタンは動かない → Task 2
3. 終了の待ちの間 (`shutting_down`) に画面から編集できてしまう (ウィンドウは別の層なので `ui.disable()` が効かない)。 画面の部品も操作できない → Task 3
4. BPM を入力したまま、保存、終了、「元に戻す」、ツールバーでの画面の閉じる操作をする。 入力した値が先に確定する。 プロジェクトの差し替えでは捨てる → Task 2・3
5. 再生中に「再生位置を小節の頭にする」を押す。 ボタンを離すまでの間に再生位置が進んでも、押した時点の位置を使う → Task 3

---

### Task 1: 区切りの最初の小節の番号 (vox-model)

**Files:**
- Modify: `crates/vox-model/src/grid.rs` (テストも同じファイルの `mod tests`)

**Interfaces:**
- Produces:
  - `Grid::section_at(&self, at: Seconds) -> usize`: 出力時刻 `at` の区切りの番号 (`bpm_at` と同じ決め方。 `bpm_at` もこれを使う)
  - `Grid::section_first_bar(&self, section: usize) -> u32`: 画面に出す、区切りの最初の小節の番号。 `section` は `section_count()` 未満

- [ ] **Step 1: 失敗するテストを書く**

  4/4、起点 0 秒。 テストの補助 `section(start, bpm, bar_start)`・`grid(..)` は既存。

  | テスト | 区切り | 期待 |
  | --- | --- | --- |
  | `w2_the_first_section_is_labelled_bar_1` | `(None, 120, 4.0)` だけ (起点より後ろに小節の頭) | `section_first_bar(0) == 1` |
  | `w2_a_section_is_labelled_with_its_first_bar` | `(None, 120, 0)`、`(8.0, 60, 8.0)` | `section_first_bar(1) == 5`。 `section_at(8.0) == 1`、`section_at(8.0 - FRAME) == 0` |
  | `w2_a_section_starting_inside_a_bar_uses_the_next_bar_head` | `(None, 120, 0)`、`(8.0, 60, 10.0)` | 区切り 1 の最初の小節の頭 (10.0 秒) の `beats_in` の番号と同じ値。 期待値は、番号の規則から手で求めた literal で書く |
  | `w2_a_section_without_a_bar_head_uses_the_bar_at_its_start` | `(None, 120, 0)`、`(9.0, 120, 8.5)`、`(9.5, 120, 9.5)` (区切り 1 の範囲 9.0〜9.5 秒に小節の頭がない) | 区切りの始まり 9.0 秒の `position_at` の番号。 literal で書く |
  | `w2_a_section_without_any_number_is_labelled_bar_1` | 起点より十分前で始まって終わる 2 つ目の区切り `(None, 120, -20.0)`、`(-10.0, 120, -9.0)`、`(-9.5, 120, 0.0)` (範囲に小節の頭がなく、始まりの位置にも番号がない) | `section_first_bar(1) == 1` |

- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-model w2_`。 期待: `section_at`・`section_first_bar` がなくコンパイルできない
- [ ] **Step 3: 実装する**

  決め方 (順に): `section == 0` なら 1。 区切りの拍の範囲 `[first, end)` に小節の頭があれば、最初の頭の番号。 なければ、区切りの始まりの出力時刻の `position_at` の番号。 番号がない (`None`) なら 1。 小節の頭の番号が 1 未満のときも 1 とする。 手間は区切りの数に比例する範囲 (拍を列にしない)。
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-model`
- [ ] **Step 5: Commit** — `feat: 区切りの最初の小節の番号を求める (#260)`

### Task 2: 画面の部品 (vox-app の `tempo_window.rs`)

**Files:**
- Create: `crates/vox-app/src/tempo_window.rs`
- Modify: `crates/vox-app/src/lib.rs` か `main.rs` (モジュールの宣言。 ほかの `*_window` と同じ所)、`crates/vox-app/src/toolbar.rs` (`format_bpm` から数字の部分を `pub(crate) fn format_bpm_value(bpm: f64) -> String` に分け、`format_bpm` もこれを使う)
- Test: `crates/vox-app/src/tempo_window.rs` の `mod tests` (純粋な関数)

**Interfaces:**
- Consumes: Task 1 の `Grid::section_at`・`section_first_bar`、`Session::grid`・`playhead_seconds`・`document`・`registry`・`apply`、`Command::{SetTempoBpm, SetBarStart, AddTempoSection, RemoveTempoSection, ResetTempo, SetTimeSignature}`、`Command::apply_to(&self, &Document, &SourceRegistry) -> Option<Document>`、`number_input::parse_number`
- Produces:
  ```rust
  #[derive(Default)]
  pub struct TempoWindow { /* open, edit, pressed_at */ }
  impl TempoWindow {
      pub fn is_open(&self) -> bool;
      /// ツールバーの BPM か拍子を押したとき。 閉じるときは入力中の欄を確定する。
      pub fn toggle(&mut self, session: &mut Session);
      /// 入力中の欄があれば、フォーカスが外れたときと同じ規則で確定する。
      pub fn commit_pending(&mut self, session: &mut Session);
      /// 確定せずに閉じる (ドキュメントの差し替え)。
      pub fn close_and_discard(&mut self);
      /// 描く。 押されたボタンか選ばれた拍子のコマンドを返す (適用は呼び出し側)。 BPM の欄の確定は中で適用する。
      pub fn show(&mut self, ctx: &egui::Context, session: &mut Session, default_pos: egui::Pos2, enabled: bool) -> Option<Command>;
  }
  /// 欄の確定のしかた。
  enum Commit { Enter, Blur }
  /// 欄の文字を確定するコマンド。 `current` は、入力を始めたときの区切りの今の BPM (テンポがなければ `None`)。
  fn bpm_command(shown: &str, text: &str, commit: Commit, at: Seconds, current: Option<f64>) -> Option<Command>;
  ```

- [ ] **Step 1: `bpm_command` の失敗するテストを書く** (`at` は `Seconds(1.0)`。 返るコマンドは `SetTempoBpm { at, bpm, keep_beats: false }`)

  | テスト | shown / text / commit / current | 期待の bpm |
  | --- | --- | --- |
  | `w4_enter_without_a_change_keeps_the_exact_value` | `"113.25"` / 同じ / Enter / 113.254 | 113.254 |
  | `w4_blur_without_a_change_does_nothing` | `"113.25"` / 同じ / Blur / 113.254 | `None` |
  | `w3_a_changed_text_is_committed_by_enter_and_blur` | `"113.25"` / `"113.3"` / 両方 / 113.254 | 113.3 |
  | `w3_the_ends_of_the_range` | `"100"` / `"20"`・`"19.99"`・`"400"`・`"400.01"`・`"-5"` / Enter / 100.0 | 20・20・400・400・20 |
  | `w3_a_very_long_number_is_the_upper_end` | `"100"` / 1 の後に 0 が 400 個 / Enter | 400 |
  | `w3_an_unreadable_text_does_nothing` | `"100"` / `""`・`"abc"`・`"１２０"`・`"1e2"` / 両方 | `None` |
  | `w3_enter_on_the_empty_field_without_tempo_does_nothing` | `""` / `""` / Enter / `None` | `None` |

- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app tempo_window`
- [ ] **Step 3: `bpm_command` と画面を実装する**

  画面の決まり:
  - `egui::Window` (題 `テンポと拍子`、`.open(..)`、`.collapsible(false)`、`.resizable(false)`、`.default_pos(default_pos)`)。 中身の幅は 240 px で固定し、ボタンは幅いっぱいにする (「半分にする」と「2 倍にする」は 1 行に並べて半分ずつ)
  - 最上段は区切りの行。 区切りが 1 つ以下でも同じ高さを空ける (下の部品を動かさない)
  - `BPM` の欄は、フォーカスがない間は再生位置の区切りの値 (`format_bpm_value`。 テンポがなければ空) を出す。 フォーカスを得たときに、その時点の再生位置 `at`、表示の文字 `shown`、入力の文字 `text` を覚え、確定か取り消しまで再生位置が動いても替えない
  - Enter で外れたら `Commit::Enter`、ほかで外れたら `Commit::Blur`、Esc で外れたら捨てる。 `current` は、確定の時点の `Session::grid` の `bpm_at(at)`。 閉じるボタンで閉じたフレームは `Commit::Blur`
  - 「半分にする」「2 倍にする」は、再生位置の区切りの BPM の 0.5 倍・2 倍を `keep_beats: true` で渡す
  - 「再生位置を小節の頭にする」「再生位置からテンポを変える」は、ポインターでは押した (press) フレームの再生位置を覚えて、離して確定したときに使う。 キーボードで押したときは、その時点の再生位置を使う
  - 選べる条件: 「再生位置を小節の頭にする」はテンポがあるとき。 ほかのボタンは、今の再生位置で作ったコマンドの `apply_to(document, registry)` が `Some` のとき。 BPM の欄と拍子はいつも使える
  - 拍子は `ComboBox` (名前 `拍子`)。 2/4・3/4・4/4・5/4・6/8 の順。 選んでいるものを選び直しても何も返さない
  - `enabled` が偽なら、すべての部品を操作できない見た目にする
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-app tempo_window`、`cargo test -p vox-app toolbar`
- [ ] **Step 5: Commit** — `feat: テンポと拍子の画面の部品を作る (#260)`

  Task 3 で使うまで未使用になる公開の関数があって clippy が落ちるなら、`allow` を付けずに Task 3 とまとめて 1 つのコミットにしてよい。

### Task 3: ツールバーとアプリへのつなぎ込みと文書

**Files:**
- Modify: `crates/vox-app/src/toolbar.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/app/dialogs.rs`、`crates/vox-app/src/app/project_flow.rs`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`
- Create: `crates/vox-app/src/app_tests/tempo_window.rs`
- Test: 上のほか `crates/vox-app/src/app_tests/toolbar.rs` (feature doc が認める変更: BPM と拍子を文字の表示として探すテストを、ボタンとして探す形に直す。 期待する文字は変えない)

**Interfaces:**
- Consumes: Task 2 の `TempoWindow`
- Produces: `ToolbarCommand::ToggleTempoWindow`、`toolbar::show` の戻り値に BPM のボタンの左端の x を加える (`pub struct ToolbarOutput { pub command: Option<ToolbarCommand>, pub bpm_left: f32 }`)

- [ ] **Step 1: 失敗するテストを書く** (`app_tests/tempo_window.rs`。 判定値は f124 の反映のコマンドで作る。 時刻は特に書かなければ 4/4、起点 0 秒)

  - **W1**: `120 BPM` のボタンで開き、もう一度で閉じる。 `4/4` でも同じ。 BPM で開いて拍子で閉じる。 閉じるボタンで閉じる。 画面の外 (レーン) を押しても閉じない。 「新規」で閉じる。 起動直後は閉じている
  - **W2**: 区切り `(None, 120)`・`(8.0, 60)`。 開いたままルーラーの上を押して再生位置を動かせる。 8.0 秒ちょうどで欄が `60`、行が `5 小節目からのテンポ`。 1 フレーム (1/48000 秒) 前で `120`、`1 小節目からのテンポ`。 区切りが 1 つなら行の文がない。 区切りの中に小節の頭がない場合の番号
  - **W3**: テンポがないときに `120` + Enter で、線と小節番号が出て、ツールバーが `120 BPM` (「推定」なし)。 `20`・`19`・`400`・`401` は 20・20・400・400。 `abc` は何も変わらず欄が元の表示に戻る。 7.9 秒で入力を始めて 9.0 秒へ移ってから確定すると、1 つ目の区切りだけが変わる
  - **W4**: 判定値 113.254 で、欄が `113.25`。 そのまま Enter で、手の値が 113.254 ちょうど、ツールバーが `113.25 BPM`。 フォーカスを外しただけなら履歴が増えず `113.25 BPM 推定` のまま
  - **W5**: 判定値 120 の区切りで「半分にする」が 60、「2 倍にする」が 240。 ほかの区切りは変わらない。 40 は半分にでき (20)、39.9 はできない。 200 は 2 倍にでき (400)、200.1 はできない。 テンポがなければ両方選べない
  - **W6**: 3/4 を選ぶとツールバーが `3/4`、小節の頭の時刻 (`bar_start`) は同じ、線の小節の間隔が変わり、「推定」が残る。 5 つの拍子がこの順に並ぶ
  - **W7**: 判定した拍のある 120 BPM (8 分音符は 0.25 秒) で、1.12 秒は 1.0 秒、1.13 秒は 1.25 秒が小節の頭になる。 手で BPM を入れた区切りは 1.12 秒のまま。 使うカラオケが未判定なら 1.12 秒のまま。 再生中は、押したフレームの再生位置が使われ、離すまでに進んだ分は入らない
  - **W8**: 判定した拍のある 120 BPM で 8.12 秒に区切りを足すと始まりが 8.0 秒。 続けて BPM を 60 にすると新しい区切りだけが変わる。 8.0 秒の区切りの始まりから 0.12 秒の所では (吸い付くので) 選べず、0.13 秒の所では選べる
  - **W9**: 区切り 2 つで、2 つ目を消すと 1 つになり、1 つ目の BPM が最後まで続く。 1 つ目の区切り・区切りが 1 つのときは選べない
  - **W10**: 手の値を消して判定値と「推定」に戻る。 拍子は変わらない。 判定値がない、手の値がない、のそれぞれで選べない
  - **W11**: 8 つの操作のそれぞれで、履歴が 1 つ増え、「元に戻す」1 回で前のテンポと拍子に戻り、キー・音符・開始位置が前後で同じ
  - 確定と捨てる: 入力中に「保存」「元に戻す」(Ctrl+Z ではなくボタン)、ツールバーでの閉じる操作をすると、入力した値が先に確定する。 入力中の差し替えでは捨てる
  - 終了の待ちの間は、欄もボタンも操作できない
  - 区切りを足す前後で、「再生位置からテンポを変える」のボタンの位置が同じ
  - 初回に開いたとき、画面が時間ルーラーに重ならない (内側の大きさ 1280 × 720)
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app tempo_window`
- [ ] **Step 3: つなぐ**

  - ツールバーの BPM と拍子を `egui::Button` にする。 文字は今の表示のまま、読み上げの名前も同じ文字、ツールチップは `テンポと拍子`。 画面が開いている間は選択の見た目にする (`ToolbarState` に `tempo_window_open: bool`)。 前後の部品の位置と、内側の幅 1280 px で比較の部品に重ならないことを保つ
  - 開く位置: x は BPM のボタンの左端、y は時間ルーラーの下端 + 8 px (ルーラーの矩形は `Layout::ruler`。 ルーラーがなければツールバーの下端 + 8 px)
  - `show_dialogs` で描き、返ったコマンドは `commit_pending_input` の後に `Session::apply` へ渡す。 `enabled` は `!self.shutting_down()`
  - `commit_pending_input` に `TempoWindow::commit_pending` を加える。 `reset_for_replacement` で `close_and_discard` を呼ぶ
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-app`
- [ ] **Step 5: 文書を直す**

  - `docs/spec.md`: ツールバーの BPM と拍子は押すと画面が開くこと (「読み取り専用」は小節だけに直す)、画面の操作とできない条件、吸い付き、6/8 の曲で判定した BPM が付点 4 分音符の速さになることがあり BPM を手で入力して直すこと、100 BPM 以下の曲が 2 倍の速さに判定されることがあり「半分にする」で直すこと
  - `docs/tech-spec.md`: 画面の持ち方、選べる条件を `apply_to` で決めること、押した時点の再生位置
  - `docs/glossary.md`: `テンポと拍子` の画面と `TempoWindow`
- [ ] **Step 6: Commit** — `feat: ツールバーからテンポと拍子の画面を開く (#260)`
