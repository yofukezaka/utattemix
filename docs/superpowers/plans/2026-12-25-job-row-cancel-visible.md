# ジョブの行の「キャンセル」をウィンドウの中に出す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 名前が長くてもウィンドウが狭くても、ジョブの行の「キャンセル」の全体をウィンドウの中に出す (#408)。

**Architecture:** 新しい `crates/vox-app/src/job_row.rs` に、文を短くする純粋な関数 `fit_job_row` と、1 行を描く `show_job_row` を置く。 `status.rs` の `show` は、ジョブごとに `show_job_row` を呼ぶ。 文字の幅は呼び出し側が渡すので、段階の境は画面なしで確かめられる。

**Tech Stack:** Rust、egui 0.38.0、egui_kittest 0.38.0。 依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-25-f186-job-row-cancel-visible.md` と `docs/superpowers/specs/2026-12-25-job-row-cancel-visible-design.md` (段階 (a)〜(d) は design doc の `### 短くする段階`)

## Global Constraints

- (a) 今の全文、(b) `<頭>: <名前の先頭>… <進捗>%` (名前 0 文字まで)、(c) `<頭>: <名前>` の先頭から入る分と `…` (進捗は一部も出さない。 `…` だけまで)、(d) 文なしでボタンだけ。 上から順に、入る最初の段階を使い、(b) と (c) で残す文字は入る範囲でいちばん長くする。 ちょうど入る場合は収まる
- 行は 1 行で、高さは今と同じ。 ボタンは文のすぐ右に今と同じ間隔、(d) では行の左端
- 行ごとに同じ中身の幅で決め、ほかの行の名前の長さに左右されない
- ホバーで全文を出すのは (b) と (c) だけ。 読み上げの行の文のノードの値は、どの段階でも全文 1 つで、説明 (description) は付けない
- 短くなった行をコピーすると、表示どおりの文字になる。 行の文は今と同じくマウスで選べる
- ほかの行、頭の文言、進捗の書式、行の順、`extra_rows_height` は変えない。 既存のテストの期待値を変えない
- 依存ライブラリを足さない。 `docs/glossary.md` と ADR は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境は両側で確かめる
- 識別子は英語、コメントは日本語

## 実装計画で決めること (feature doc の項目への答え)

- **短くする計算:** 文字のまとまりの境の一覧を二分探索し、入る最も長い先頭を選ぶ。 幅は、描くときと同じ `WidgetText::into_galley` (`TextWrapMode::Extend`) の `size().x` で測る。 galley の幅も配置も 1/32 px にそろうので、許容は 0 とし `<=` で比べる
- **まとまりの途中で切らない扱い:** 依存を足さず、`job_row.rs` に判定を書く。 理由は `docs/thoughts/2026-12-25-job-row-grapheme-boundary.md`
- **`job_row_text`:** 残す。 頭だけを返す `job_head(JobKind) -> Option<&'static str>` を `status.rs` に足し、`job_row_text` もそれを使う。 頭のないジョブ (`PitchMarks`) は `show` が行を描かずに飛ばす
- **ホバー:** `Response::on_hover_ui` で、`ui.set_max_width(ui.spacing().tooltip_width)` の後に全文の `Label` を置く (説明を足さない)
- **読み上げ:** (b)・(c) は `ui.ctx().accesskit_node_builder(response.id, |node| node.set_value(..))` で値だけを全文に上書きする。 `widget_info` をもう一度呼ぶ方法は、クリックのときに出来事を 2 回出すので使わない。 (d) は、行の左端の幅 0 の矩形を `ui.interact(.., Sense::hover())` で置き、`widget_info` で `Role::Label` の全文を付ける。 カーソルを進めないので、ボタンは左端に来る
- **具体値とテストの置き場所:** 下の Step のとおり。 計算は `job_row.rs` の `mod tests`、画面は `app_tests/job_row.rs`
- **描いた文字の確かめ方:** `harness.output().shapes` の `Shape::Text` (`Shape::Vec` は展開する) の galley の文字と行数を見る
- **ホバー中に同じ文が 2 つ見つかること:** 読み上げの数はホバーしていない状態で数える。 ホバーのテストは、描いた文字のうち全文のものの数 (前は 0、後は 1) を見る

## Review Focus

- 進捗が 9% から 10%、99% から 100% に変わるとき、行がはみ出さない → Step 4 の J1 で 0%・42%・100% を使う
- 結合文字や絵文字を含む名前が途中で切れて化けない → Step 1
- 名前が空、または 1 文字のとき、(b) に入らずに (c) へ進み、崩れない → Step 1
- 前の行が使える幅を広げても、後の行のボタンが外に出ない → Step 4 の J6 と、幅がボタンちょうどの J5
- 画面の倍率が 1.5 倍でも境で外に出ない → Step 4 の J1

---

### Task 1: ジョブの行を短くして描く

**Files:**
- Create: `crates/vox-app/src/job_row.rs`、`crates/vox-app/src/app_tests/job_row.rs`
- Modify: `crates/vox-app/src/status.rs`、`crates/vox-app/src/main.rs` (`mod job_row;`)、`crates/vox-app/src/app_tests.rs` (`mod job_row;`)、`docs/spec.md`、`docs/tech-spec.md`

**Interfaces:**

```rust
// job_row.rs
#[derive(Debug, PartialEq)]
pub enum JobRowText { Full, Shortened(String), Hidden }
pub fn fit_job_row(head: &str, name: &str, percent: u8, max_width: f32, width_of: impl FnMut(&str) -> f32) -> JobRowText;
/// 「キャンセル」が押されたら true。 `row_width` はパネルの中身の幅。
pub fn show_job_row(ui: &mut egui::Ui, head: &str, name: &str, percent: u8, row_width: f32) -> bool;
// status.rs
fn job_head(kind: JobKind) -> Option<&'static str>;
```

- [ ] **Step 1: `fit_job_row` のテストを書く** (`job_row.rs` の `mod tests`)

幅は 1 `char` = 10 px の仮の関数 (`|s| s.chars().count() as f32 * 10.0`)。 頭は `書き出しています`、進捗は 42。

| 名前 | `max_width` → 期待値 (`Shortened` の中身) |
| --- | --- |
| `あいうえお` | 190 → `Full`、189 → `書き出しています: あいう… 42%`、160 → `書き出しています: あ… 42%`、159 と 150 → `書き出しています: … 42%`、149 → `書き出しています: あいう…`、100 → `書き出しています:…`、10 → `…`、9.9・0・-5 → `Hidden` |
| `あ` | 150 → `Full`、149 → `書き出しています: あ…` |
| 空 | 140 → `Full`、139 → `書き出しています: …` |
| `100%: a… b` | 240 → `Full`、239 → `書き出しています: 100%: a…… 42%` |
| `か\u{3099}き\u{3099}` | 179 → `書き出しています: か\u{3099}… 42%`、169 → `書き出しています: … 42%` |
| `👩\u{200D}🎤あい` | 189 → `書き出しています: 👩\u{200D}🎤… 42%`、179 → `書き出しています: … 42%` |
| `🇯🇵🇺🇸` | 179 → `書き出しています: 🇯🇵… 42%`、169 → `書き出しています: … 42%` |
| `👍\u{1F3FD}あい` | 179 → `書き出しています: 👍\u{1F3FD}… 42%`、169 → `書き出しています: … 42%` |

- [ ] **Step 2: 常に `Full` を返すスタブで失敗を確かめる**

Run: `cargo test -p vox-app job_row::tests`
Expected: `Full` 以外を期待するテストが `assert_eq!` で FAILED

- [ ] **Step 3: `fit_job_row` を実装する**

(b) の候補は、名前全体を除く先頭 (0 文字を含む)。 (c) の候補は `<頭>: <名前>` 全体を含む先頭。 どちらも、まとまりの境の一覧で二分探索する。 次の文字の前では切らない: U+0300–036F、U+0483–0489、U+1AB0–1AFF、U+1DC0–1DFF、U+200D、U+20D0–20FF、U+3099–309A、U+FE00–FE0F、U+FE20–FE2F、U+FF9E–FF9F、U+1F3FB–1F3FF、U+E0020–E007F、U+E0100–E01EF。 U+200D の後でも切らない。 U+1F1E6–1F1FF は、続いた並びの先頭から 2 つずつを 1 組にする。

Run: `cargo test -p vox-app job_row::tests` → すべて ok

- [ ] **Step 4: 画面のテストを書く** (`app_tests/job_row.rs`)

`egui::Panel::bottom("status")` の中で `status::show` を呼ぶ `Harness` を作る。 フォントは `app_tests/export.rs` の `alone` と同じ用意をする。 `cancelled` は状態にためる。 比べる元は、直す前と同じ `ui.horizontal(|ui| { ui.label(全文); ui.button("キャンセル") })` を同じパネルに描いた別の `Harness` の矩形とし、本番コードで計算しない。 文の幅も、別の `Harness` に `ui.label` で描いて測る。 全文が収まる画面の幅は「文の幅 + 8 + ボタンの幅 + 16」、わずかに狭い幅はそこから 0.25 引いた値。 7 種類は `Load`・`OpenProject`・`Relink`・`Analyze`・`AnalyzeKaraoke`・`AlignVocal`・`Export`。

- J1: 7 種類 × 名前 (`mix.wav`、`a` 60 個、`a` 150 個、`歌` 100 個) × 幅 (1920、1280、800、400) と、7 種類で全文がちょうど収まる幅と 0.25 狭い幅。 進捗 0・42・100。 「キャンセル」の矩形が画面の矩形に入り、押すと `cancelled` がその ID 1 つになる。 倍率 1.5 でも `Export`・`a` 150 個・幅 400 で確かめる
- J2: 7 種類で、ちょうどの幅は全文を描き、0.25 狭いと「頭 + `: ` + 名前の先頭 + `… 42%`」を 1 行で描く。 描いた名前に次の 1 文字を足した文の幅は、使える幅を超える。 名前が 1 文字残る幅 (`<頭>: 歌… 42%` がちょうど入る幅) と、そこから 0.25 引いて 0 文字になる幅。 名前 `100%: a… b` を 20 回つないだものでも同じ
- J3: (a) はホバーしても全文の描画が増えない。 0.25 狭い (b)、(c) (`…` がちょうど入る幅) では、文にホバーすると全文が 1 つ描かれる。 (d) では行の左端とボタンにホバーしても描かれない
- J4: ちょうどの幅と 1280 で、文とボタンの矩形が、比べる元と等しい
- J5: `<頭>: … 42%` がちょうど入る幅は (b)、0.25 狭いと (c) で `%` も `42` も描かない。 `…` がちょうど入る幅は `…`、0.25 狭いと文を描かずボタンの左端が 8。 「ボタンの幅 + 16」ちょうどの幅でもボタンが画面に入り押せる。 どの幅でもボタンの高さと行の高さは広い幅のときと等しい
- J6: 1 行目 `歌` 200 個、2 行目 `mix.wav`、3 行目 `a` 150 個 (幅 500)。 3 つのボタンが画面に入り、2 行目は全文を描く。 2 行目を押すと 2 行目の ID だけが入る。 ボタンちょうどの幅より 4 狭い幅でも、3 行のボタンの左端がそろう
- J8: (a)〜(d) のそれぞれで、`Role::Label` で値が全文のノードが 1 つだけあり、`description` が `None`。 (b) と (c) で文を端から端までドラッグして `Event::Copy` を送ると、`OutputCommand::CopyText` が描いた文字と等しい

- [ ] **Step 5: 直す前の `show` で失敗を確かめる**

Run: `cargo test -p vox-app app_tests::job_row`
Expected: J1・J2・J3・J5・J6 と J8 のコピーがアサーションで FAILED。 J4 は直す前から通るので、実装の後に、間隔を変える変異で落ちることを確かめる

- [ ] **Step 6: `show_job_row` を実装し、`status.rs` から呼ぶ**

`row_width` は、`show` の先頭 (名前の行を描く前) の `ui.available_width()` を全ジョブで使う。 文に使える幅は `row_width - ui.spacing().item_spacing.x - ボタンの幅`、ボタンの幅は `FontSelection::Default` の galley の幅 (egui 0.38.0 のボタンの文字は `TextStyle::Body` で描かれる) + `2.0 * ui.spacing().button_padding.x`。

Run: `cargo test -p vox-app job_row` → すべて ok

- [ ] **Step 7: 文書を直す**

- `docs/spec.md` 48 行の項目の下に子の項目を足す: 行に収まらないときは名前の後ろを `…` にして 1 行に収め、進捗を残すこと。 マウスを重ねると全文が出ること。 極端に狭いときは文を削って `キャンセル` を優先し、さらに狭いと `キャンセル` だけにすること
- `docs/tech-spec.md` の「上段と下段の高さ」の項目 (子の項目を含む) の直後に、「ジョブの行」の項目を足す: `job_row.rs` の (a)〜(d)、幅の測り方、読み上げは全文で説明を付けないこと

- [ ] **Step 8: 検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて exit 0、`FAILED` なし。 既存のテストの期待値に変更なし (J7)

`fix: ジョブの行のキャンセルをいつもウィンドウの中に出す (#408)` の 1 コミットにする。
