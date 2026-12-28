# 画面の説明を減らす (f203、#445) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** いつも画面に出ている説明文を減らし、今の状態、直し方、決める前の確認だけを残し、必要な説明はホバーへ移す。

**Architecture:** ガイドに出す値を、文の列から「小さい文字の状態」と「今の大きさの直し方」を区別する型に替え、描く側は種類で大きさを決める。 ガイドの短い結果とステータス表示の全文は、同じ数 (`TimingOutcome`) から別々に作る。 「詳細」の欄の高さとボタンの並べ方は、1 つの判定の関数で決める。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** `docs/superpowers/specs/2026-12-28-f203-reduce-explanations.md` (design doc: `docs/superpowers/specs/2026-12-28-reduce-explanations-design.md`)。 文言、状態の表、検証項目 J1〜J27 は feature doc を正とし、本計画には書き写さない。 各タスクの実装者は、割り当てた節を読んでから始める。

## Global Constraints

- 文言は feature doc の字のとおり (空白を含む)。 テストの期待値は literal で書き、本番コードの定数や関数を参照しない。 境界のある振る舞いは両側の値で確かめる
- 「小さい文字」は 12 px (`theme::SMALL_TEXT_SIZE`)・`theme::WEAK_TEXT`。 「今の大きさ」は 14 px・`theme::TEXT`
- 常に画面に出る説明文を足さない。 押せる条件、操作の結果、編集履歴、保存形式、音、ステータス表示の文を変えない (`messages.rs` の発音位置のドラッグの文のボタンの名前だけは変える)
- 画面のテストは書体の幅に頼らない。 CI は Yu Gothic、手元は Noto Sans JP。 1 行に入る幅と入らない幅は、テストの中で部品の幅を測って決め、境は丸めの分だけ外側 (1 px 上と 2 px 下) で確かめる (`docs/thoughts/2026-12-26-f189-guide-row-right-margin.md` の 2 節)
- ホバーの部品の中で一律に句点を落とさない。 文の定数の側で外す
- 依存ライブラリと `.github/workflows/` は変えない。 過去の feature doc と design doc は書き換えない
- 識別子は英語、コメントと文書は日本語。 変えた関数とモジュールのコメントも今の動きに合わせる。 コミットメッセージは `<種別>: <要約>` で要約は日本語
- タスクは順番に行う (同じファイルを変えるため、並列にしない)

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| `CorrectionResult` と `timing_sentences` の間の値 | `TimingOutcome { corrected: Option<TimingCounts>, fixes: Vec<String> }` と `TimingCounts { moved, hand_placed }`。 `corrected` は、強さが 0、テンポがない、判定に含めるトラックのすべてで推定できない、のどれかなら `None`。 `timing_outcome(doc, results)` が作り、`timing_sentences` はそれから今と同じ文を組み立てる。 `CorrectionResult::Applied::timing` は `TimingOutcome` を持つ |
| 探索中かどうかを行の有無と分ける方法 | `alignment_row` を `alignment_step(session, selected) -> AlignmentStep` に替える。 `AlignmentStep { target, searching, row: Option<AlignmentRow> }`。 `searching` は行の有無に関わらず、表示対象の探索が動いているかで決める |
| 同じ文を、ホバーでは句点なし、ほかでは句点ありで出す持ち方 | 定数を 2 つ持つ (`MERGE_REFUSED_REASON` と `MERGE_REFUSED_MESSAGE`、`STRETCH_WARNING_HINT` と `STRETCH_WARNING_TEXT`)。 句点だけが違うことを単体テストで固定する。 書き出しの結果は `export_result_summary` (句点なし) に句点を足して `export_result_message` を作る |
| 「詳細」の 2 つのボタンが 1 行に入るかの求め方 | `auto_correction_section::buttons_fit_in_one_row(ui, section_width) -> bool` が、2 つの名前を `TextStyle::Button` で折り返さずに組んだ幅、左右の `button_padding`、間の 6 px の和を、欄の幅 − 16 px と比べる。 `section_height(ui, section_width) -> f32` (171 か 209) と、欄の中の並べ方の両方がこれを使う |
| 期待値が変わる既存のテスト | feature doc の `### 以前の feature からの意図した変更` の表と、`## 実装計画で決めること` の 4 ファイル。 加えて `pitch_move.rs` (244 行のウィンドウの高さの前提)、`autosave.rs` (1943 行)、`vocal_editor.rs`、`correction_result.rs`・`export_messages.rs`・`auto_correction.rs` の単体テストを調べる。 これ以外の期待値を変えるときは、理由を報告に書く |
| J27 を確かめる環境と手順 | Noto Sans JP が入っている開発機で、右ペインの既定の幅 (280 px) のアプリを `egui_kittest` の `wgpu`・`snapshot` の機能で画像にし、4 つの項目の四角の上端が同じことも数値で確かめる。 一時的なテストで行い、コミットしない (書体のない CI で落ちるため)。 オーケストレーターが行い、出力を PR に書く。 実機でもユーザーに見てもらう |
| ①-1 の `テンポとキーを判定する` の上の間 | 文が消えて `読み込む…` の行のすぐ下に来るので、①-2 の `音符に分ける` と同じ 6 px (`MANUAL_ITEM_GAP`) を空ける |

## Review Focus

- 右ペインを、「詳細」のボタンが 1 行に入る幅と入らない幅の間でドラッグして往復しても、どのフレームでもボタンが欄からはみ出さないこと (Task 5)
- ウィンドウが低く、欄の高さが中身の高さで抑えられるときも、インスペクターの高さが負にならず落ちないこと (Task 5)
- 右ペインが最小の幅のとき、12 px にした長い結果 (長いファイル名、幅のあるテンポとキー) が、切れずに折り返すこと (Task 2、Task 3)
- 補正の結果に重ねたまま `補正を取り消す` を実行した後、前の補正のホバーの文が残らないこと (Task 4)
- 書き出しの画面で `モノラル` の一覧を開いたまま、確認の画面が出たときに、ホバーが残らないこと (Task 2)

---

### Task 1: ホバーの最後の句点

**Files:**
- Modify (`crates/vox-app/src/`): `availability.rs`、`app/availability.rs`、`app/menu.rs`、`app/note_ops.rs`、`guide.rs` (`BEYOND_OFFSET_LIMIT` だけ)、`tempo_window.rs`、`export_window.rs` (33・34 行だけ)、`inspector.rs`、`confirm_dialog.rs`、`messages.rs`、`toolbar.rs`、`note_section.rs`、`auto_correction_section.rs` (`RESOLUTION_TOOLTIP` だけ)、`scale_slider.rs`、`correction_result.rs`
- Test: 上の単体テストと、`app_tests/` の `disabled_reasons_notes.rs`、`disabled_reasons_rest.rs`、`hover_hints.rs`、`irreversible_hints.rs`、`correction_result.rs` ほか、落ちたもの

**Spec の節:** `### ホバーの最後の句点`。 検証項目 J23、J24。

**Interfaces:**
- Produces: `messages::MERGE_REFUSED_REASON` (ホバー用、句点なし) と、今の字のままの `messages::MERGE_REFUSED_MESSAGE` (J のステータス表示)。 `correction_result::STRETCH_WARNING_HINT` (音符のホバー、句点なし) と、今の字のままの `STRETCH_WARNING_TEXT` (`timing_drag.rs`)
- `TIMING_STRENGTH_HINT` は Task 4、書き出しの画面の説明の定数は Task 2 が扱うので、ここでは変えない

- [ ] **Step 1: 期待値を直し、テストを足す。** 既存のテストの期待を句点なしの literal にする。 足すもの: 2 組の定数が、最後の句点だけ違うこと (両方を literal で)。 結合できないとき、右クリックの「前の音符と結合」などの項目のホバーは句点なし、J のステータス表示は句点あり。 伸び縮みの警告は、音符のホバーでは句点なし、左右のドラッグの間の文では句点あり。 省いた文の全文を出すホバー (`truncated_label` と `job_row`) が、句点で終わる元の文をそのまま出す
- [ ] **Step 2: RED** `cargo test -p vox-app reason`、`cargo test -p vox-app hint`、`cargo test -p vox-app correction_result`。 新しい期待がアサーションで落ちること
- [ ] **Step 3: 実装する。** 終わったら、`theme::hover_text`・`disabled_hover_text`・`hints`・`named_button`・`menu_items` のすべての呼び出し元をたどり、句点で終わる説明と理由が残っていないか確かめる。 表にないものが見つかったら外し、報告に書く
- [ ] **Step 4: GREEN** `cargo test -p vox-app`
- [ ] **Step 5: 検査とコミット** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`。 `feat: ホバーの説明と理由の最後の句点を外す`

### Task 2: 書き出しの画面と ④-1

**Files:**
- Modify: `export_window.rs`、`export_messages.rs`、`app/export_flow.rs`、`app.rs` (④-1 に渡す結果)、`guide.rs` (`show_export_step`)
- Test: `export_messages.rs` の単体テスト、`app_tests/export.rs`、Create: `app_tests/export_hints.rs`

**Spec の節:** `### ④-1 MIX 音源を書き出す`、`### 書き出しの画面`、`### 共通`。 検証項目 J17〜J20 と、J25 の ④-1 の分。

**Interfaces:**
- Produces: `export_messages::export_result_summary(dest: &Path, attenuation_tenths_db: Option<u32>) -> String` (最後の句点なし)。 `export_result_message` は同じ引数で、今と同じ文を返す。 `VoxApp::export_result_summary(&self) -> Option<String>` を ④-1 に、今の `export_result_text` をステータス表示に使う
- Produces: `guide.rs` の `fn add_small_sentence(ui: &mut egui::Ui, sentence: &str) -> egui::Response` (小さい文字、選択できない、折り返す)。 Task 3 と Task 4 も使う。 今の `add_wrapped_sentence` は今の大きさのまま残す
- 書き出しの画面の `description` と `INTRO` と `DITHER_DESCRIPTION_FLOAT` の行は消す。 `ComboBox::from_label` の応答 (`show_ui(..).response`) に `theme::hover_text` を付ける。 ディザは `theme::hints(checkbox, 説明, 理由)` で、理由は `view.enabled` が真で 32 bit float のときだけ渡す

- [ ] **Step 1: テストを書く。** 単体: `export_result_summary` が、下げないとき `「mix.wav」に書き出しました`、1.2 dB 下げたとき `「mix.wav」に書き出しました。 音が割れないように、全体の音量を 1.2 dB 下げました`。 画面: ④-1 に説明がなく `MIX 音源を書き出す…` が最初にある、④-1 の結果と進み具合が 12 px・`WEAK_TEXT`、同じときステータス表示には句点がある (J17)。 サンプルレート・ビット深度の名前と欄、ディザの箱と文字の、それぞれの上でホバーの全文が出る (J18)。 `モノラル` の一覧の項目、選んだときの名前と欄に出て、`ステレオ` では出ない (J19)。 24 bit → 32 bit float → 24 bit と切り替え、理由と説明が入れ替わる。 確認の画面があるときと閉じる処理の途中では、どのホバーも出ない (J20)。 Review Focus: 一覧を開いたまま確認の画面が出たとき。 最小の幅で、長いファイル名の結果が右端を超えず全文が出る
- [ ] **Step 2: RED** `cargo test -p vox-app export`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンドの後、`cargo test -p vox-app`
- [ ] **Step 5: 検査とコミット** `feat: 書き出しの画面と ④-1 の説明をホバーへ移す`

### Task 3: ガイドの ①-1 と ①-2

**Files:**
- Modify: `guide.rs`、`app.rs` (`GuideView` に渡す値)
- Test: `app_tests/guide.rs`、`karaoke_analysis.rs`、`vocal_alignment.rs`、`loading_hints.rs`、`rhea_layout.rs`、`fonts_layout.rs`、`layout_and_hints.rs` ほか落ちたもの、Create: `app_tests/guide_status.rs`

**Spec の節:** `### ①-1 カラオケ音源を読み込む`、`### ①-2 音符の行`、`### ①-2 歌い出しの行`、`### 共通`。 検証項目 J2〜J9 と、J25 の ①-1・①-2 の分。

**Interfaces:**
- Consumes: `add_small_sentence` (Task 2)
- Produces:

```rust
/// ガイドの状態の文 1 つ。 種類で大きさが決まる。
pub enum StatusLine {
    /// 今の状態 (小さい文字)。
    State(String),
    /// 直し方 (今の大きさ)。
    Fix(&'static str),
}

// KaraokeStep::Result { lines: Vec<StatusLine> }

/// 歌い出しの行の、候補の前か上に出すもの。
pub enum AlignmentHead {
    Status(StatusLine),
    /// 候補と同じ行の左端に置く `歌い出し`。
    Name,
}

pub struct AlignmentRow {
    /// `None` なら、ボタンだけの行。
    pub head: Option<AlignmentHead>,
    /// 並べる順は、head、候補、ボタン。
    pub positions: Vec<VocalPosition>,
    pub button: Option<AlignmentAction>,
    /// ボタンが `Align` で、位置を手で決めているとき真。 押せるときのホバーになる。
    pub kept_by_hand: bool,
}

pub struct AlignmentStep {
    pub target: Option<TrackId>,
    pub searching: bool,
    pub row: Option<AlignmentRow>,
}

pub fn alignment_step(session: &Session, selected: Option<TrackId>) -> AlignmentStep;
```

- `GuideView::alignment` は `AlignmentStep` にする。 済みの印は `AlignmentStep::searching` で決める
- `tempo_value`・`key_value` は `（推定）` を付けない。 `estimated_mark` は消す
- 判定の途中・解析の途中・`音符数` も `add_small_sentence` で描く。 出すものがない状態では `allocate_status_body` を呼ばない
- `テンポとキーを判定する` は `egui::Button::new(..).wrap()` で、上に `MANUAL_ITEM_GAP` を空ける

- [ ] **Step 1: テストを書く。** J2: 読み込む前と後、閉じる処理の途中、①-2 の 2 つのボタン。 J3: 表の 5 つの状態で、ガイドの ①-1 の範囲のラベルの全部を literal の列と比べる (テンポが 1 通り・`114〜126`、手の値、片方だけ有効の 2 通り、両方なし、`キー キーなし`)。 ツールバーと ①-3 の `推定` は残る。 J4: 1 行に入る幅と入らない幅で全文が描かれ、右端を超えない。 押すと判定が始まる。 J5: 0 個・1 個・解析の途中・未解析。 J6: 表のすべての行。 最良の位置とのずれ 29 ms と 30 ms、今の位置と候補の差が 1 ms の前後 (`Session::vocal_positions` の今の決まりの両側)。 J7: 行のない状態で、次の手順の題の上端が、ボタンの行の下端と同じ。 行がないまま探索が動いているとき番号が出る。 J8: 候補が折り返す幅と折り返さない幅で、すべて押せる。 J9: ボタンの出る 2 つの状態 × 手で決めているか × 押せるか、と `もう一度試す`。 J25: 12 px と 14 px の両方。 Review Focus: 最小の幅で `テンポ 114〜126 BPM、キー E major` が切れない
- [ ] **Step 2: RED** `cargo test -p vox-app guide`、`karaoke_analysis`、`vocal_alignment`、`loading_hints`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** `cargo test -p vox-app`
- [ ] **Step 5: 検査とコミット** `feat: ガイドの ①-1 と ①-2 の文を減らす`

### Task 4: ガイドの ①-3 と ①-4

**Files:**
- Modify: `auto_correction.rs`、`auto_correction_section.rs` (`TIMING_STRENGTH_HINT` の文だけ)、`guide.rs`、`app.rs`
- Test: `auto_correction.rs` の単体テスト、`app_tests/` の `auto_correction.rs`、`timing_correction.rs`、`overwrite_manual.rs`、`autosave.rs`、`guide_manual_step.rs`、`hover_hints.rs` ほか落ちたもの、Create: `app_tests/guide_correction_text.rs`

**Spec の節:** `### ①-3 強さの欄`、`### ①-3 結果と知らせ`、`### ①-4 気になるところを手で直す`。 検証項目 J10〜J16 と、J25 の ①-3・①-4 の分。

**Interfaces:**
- Consumes: `add_small_sentence` (Task 2)
- Produces (`auto_correction.rs`):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingCounts { pub moved: usize, pub hand_placed: usize }

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimingOutcome {
    /// タイミングの数を出さない状態では `None`。
    pub corrected: Option<TimingCounts>,
    /// 直し方の文 (上から順)。
    pub fixes: Vec<String>,
}

pub fn timing_outcome(doc: &Document, results: &[TrackTimingResult]) -> TimingOutcome;
pub fn timing_sentences(doc: &Document, results: &[TrackTimingResult]) -> Vec<String>; // 文は今と同じ

impl CorrectionResult {
    pub fn summary(&self) -> String;       // 結果の短い文
    pub fn kept_hint(&self) -> Option<String>; // 結果のホバー
    pub fn fixes(&self) -> &[String];      // 直し方の文。 取り消しでは空
}
```

- `CorrectionResult::lines` は消す。 テスト用の `VoxApp::correction_result_text` は、`summary` と `fixes` を改行でつなぐ
- `CorrectionView::result` は `Option<&CorrectionResult>` にする。 結果は `add_small_sentence` に `theme::hover_text` を付け、`fixes` と知らせは今の大きさで続ける
- `補正の強さ` の説明は `guide.rs` の定数に置き、名前と 3 つの項目に付ける。 「詳細」の `補正率` には付けない
- `タイミングの強さ` は、名前のラベルの後に、項目だけの `horizontal_wrapped` を置く。 読み上げの名前は変えない

- [ ] **Step 1: テストを書く。** 単体: J10・J11 の表のすべての行を、N・K・M・T が 0 と 1 (と 128・96・3・2) の literal で。 `timing_sentences` の今のテストは期待値を変えずに通す (J13)。 推定できるトラックとできないトラックが混ざるとき、全部できないとき、判定に含めるトラックがないとき (K は 0)。 画面: 結果、直し方、知らせの順と大きさ (J12、J25)。 ラベルの読み上げの名前が結果の文のままで、ホバーの文は説明になる (J11)。 `選んだ音符` の補正と上書きのステータス表示が今の全文、`すべての音符` の上書きが短い結果 (J13)。 強さの名前と項目のホバー (J14 のガイドの分)。 4 つの項目が 1 行に入る幅と入らない幅で、名前の下に並び、全部押せる (J15)。 ①-4 の説明、ホバー、大きさ (J16)。 Review Focus: 結果に重ねたまま取り消した後のホバー
- [ ] **Step 2: RED** `cargo test -p vox-app correction`、`cargo test -p vox-app guide`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** `cargo test -p vox-app`
- [ ] **Step 5: 検査とコミット** `feat: ガイドの ①-3 と ①-4 の文を短くする`

### Task 5: 「詳細」の自動補正の欄と、残る文の一覧

**Files:**
- Modify: `auto_correction_section.rs`、`app.rs` (1200〜1270 行付近と `Layout`)、`messages.rs` (87 行付近のボタンの名前)
- Test: `app_tests/` の `border_press.rs`、`fonts_layout.rs`、`layout_and_hints.rs`、`rhea_layout.rs`、`rhea_sizes.rs`、`inspector.rs`、`scale_slider.rs`、`track_key.rs`、`onset_edit.rs`、`pitch_move.rs`、`timing_correction.rs` ほか落ちたもの、`messages.rs` の単体テスト、Create: `app_tests/auto_correction_layout.rs`、`app_tests/remaining_text.rs`

**Spec の節:** `### 「詳細」の自動補正の欄`、`### 変えないもの`、`## 目的`。 検証項目 J1、J14 (「詳細」の分)、J21、J22、J26。

**Interfaces:**
- Produces: `buttons_fit_in_one_row(ui: &Ui, section_width: f32) -> bool`、`section_height(ui: &Ui, section_width: f32) -> f32` (171.0 か 209.0)。 `AUTO_CORRECTION_SECTION_HEIGHT` は消す
- Produces: `Layout::auto_correction_section: Option<Rect>` (「詳細」のときの欄の四角)。 固定の高さから位置を計算していたテストは、これを使う。 高さそのものを確かめるテストは literal の 171 と 209 で書く

- [ ] **Step 1: テストを書く。** J21: 広い幅で 2 つのボタンの幅を測り、入る幅と入らない幅にして、欄の高さ、2 つの上端が同じか、左の順、間の 6 px、欄からはみ出さないこと、押せること、インスペクターの高さの差が 38 px。 J22: 押したときの操作、押せない理由 (句点なし)、発音位置のドラッグの文の全文。 J14: 「詳細」の `タイミングの強さ` の名前とスライダー、`補正率` には出ない。 J1: `remaining_text.rs` で、ガイドの ① (読み込む前、解析と補正の後) と ④、書き出しの画面、「詳細」の、描かれている文の全部を literal の列と比べる。 J26: 確認の画面の本文、解析の途中の勧め、書き出せない理由、`トラックを選んでください` を、すでに全文で確かめている既存のテストを挙げ、なければ足す。 Review Focus: 幅を 1 px ずつ往復させて、はみ出しがないこと。 ウィンドウを低くしたとき
- [ ] **Step 2: RED** `cargo test -p vox-app auto_correction_layout`、`remaining_text`、`onset`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** `cargo test -p vox-app`
- [ ] **Step 5: 検査とコミット** `feat: 「詳細」の自動補正の 2 つのボタンを 1 行に並べる`

### Task 6: 文書

**Files:** Modify: `docs/spec.md`、`docs/design-system.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Spec の節:** `### 文書` の表。 行番号は main の 8172100 の時点のものなので、中身で探す。

- [ ] **Step 1: 表のすべての行を反映する。** 画面の文は、実装したコードの字と 1 文字ずつ比べる。 `docs/glossary.md` の歌い出しの行は、`AlignmentStep`・`AlignmentRow` の持ち方に合わせる。 `docs/spec.md` の 617 行は、ステータス表示の文を全文で書く
- [ ] **Step 2: 古い文が残っていないか確かめる。** `docs/spec.md`、`docs/design-system.md`、`docs/tech-spec.md`、`docs/glossary.md` と `crates/` で、`選択中の音符を補正`、`選択中の音符の補正を消す`、`まだ音符に分けていません`、`まだ判定していません`、`音符に分けました（`、`左右を混ぜて 1 つにします）`、`AUTO_CORRECTION_SECTION_HEIGHT` を探す。 残っていれば直す (過去の feature doc、design doc、計画、`docs/thoughts/` は除く)
- [ ] **Step 3: コミット** `docs: 画面の説明を減らした後の文と配置に合わせる`

### Task 7: 検証 (オーケストレーター。 ファイルは変えない)

- [ ] J27 を、上の「J27 を確かめる環境と手順」で確かめる
- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`、`pwsh scripts/update-license-notices.ps1 -Check`
