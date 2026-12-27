# ホバーの説明、押せない理由、キーの表記 (f199、#436) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 画面に文を足さずに、設定の意味、押せない理由、使えるキーを、ホバーで分かるようにする。

**Architecture:** 押せるかどうかと理由を 1 つの値 `Availability` にまとめ、条件を決める関数を `app/availability.rs` の 1 か所に置く。 メニュー、ガイド、「詳細」、右クリックのメニューは同じ関数を使い、部品は `Availability` を受けて、押せないときだけ理由のホバーを付ける。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** `docs/superpowers/specs/2026-12-27-f199-hover-hints.md` (design doc: `docs/superpowers/specs/2026-12-27-operation-hints-design.md` の `### 押せない理由`)

## Global Constraints

- 文言は、feature doc の `### 説明の表`、`### 理由の表`、`### 分割と結合の理由` の字のとおり (`。` の後ろの半角の空白も含む)。 テストの期待値も、本番コードの定数を使わず literal で書く
- 常に画面に出る文は 1 つも足さない。 押せる条件とショートカットの割り当ては変えない
- 理由は 1 つだけ。 表に書いた順に見て、最初に当てはまるものを出す
- 読み上げの名前は変えない (キーの表記、説明、理由を名前に含めない)
- ホバーの見た目は `theme::hover_text` / `theme::disabled_hover_text` (12 px) を使う
- 理由を出さないのは design doc の 5 つだけ: 閉じる処理と終了の待ちだけ、ドラッグの間だけ、項目の文がそのまま理由、理由が同じ画面に出ている (`書き出す…` と 32 bit float のディザ)、「ヘルプ」の使えない項目
- 表にない押せない部品を見つけたら、文を作らず、報告に書く (設計ステージに差し戻すかをオーケストレーターが決める)
- 過去の feature doc は書き換えない。 依存ライブラリは変えない
- 識別子は英語、コメントと文書は日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 条件と理由を 1 か所にまとめる方法 | `availability.rs` の型 `Availability { enabled, reason: Option<&'static str> }` と、`app/availability.rs` の `impl VoxApp` の関数 (操作ごとに 1 つ)。 関数は今の押せる条件をそのまま呼び、偽のときだけ理由を順に見る。 閉じる処理やドラッグの条件は `and_quiet(bool)` で重ねる (文は足さず、別の理由があれば残す) |
| 名前とホバーの文を分ける方法 | `named_button::show` / `show_toggle` に、名前とは別の引数 `hint: &str` (有効のときの文) と `reason: Option<&str>` を足す。 無効のときは `<hint>\n<reason>`。 メニューの `item` / `check_item` / `radio_item` は `enabled: bool` の代わりに `Availability` を受ける。 `item_with_hint` はなくす |
| 名前と操作の部品が分かれているもの | 名前のラベルと操作の部品の両方に `theme::hover_text(説明)` を付ける。 理由は操作の部品だけに `disabled_hover_text` を付ける |
| サブメニューの項目 | `SubmenuEntry::Item(&str, Availability)` |
| 期待値が変わる既存のテスト | `app_tests/toolbar.rs`、`app_tests/rhea_widgets.rs` の `r10_the_tooltips_use_12_px` (名前にキーが付く、BPM の文)、`app_tests/tempo_window.rs` の `w1_the_toolbar_buttons_have_a_tooltip_...` (拍子のボタンで `テンポと拍子` を確かめる)、`app_tests/layout_and_hints.rs` の t2 (スライダーに理由が出る。 説明は出ない)、`merge_refusal` を使うテスト、メニューの部品を直に呼ぶテスト。 これ以外の期待値を変えるときは、理由を報告に書く |

## Review Focus

- 終了の待ちで画面全体が無効のとき、押せる条件を満たす部品に理由が出ないこと
- トランザクションの最中 (ドラッグ中) に、`元に戻せる操作がありません。` のような間違った理由が出ないこと
- 2 本のボーカルのうち選んでいない方の状態で、選んでいる方の理由が決まらないこと
- 解析のデータを読み込めていないトラックでも、値を持たなければ結合でき、理由が出ないこと
- 省略された手順の題の上で、題の全文と理由のどちらも失われないこと (今出ている全文は残す)

---

### Task 1: 部品、説明、キーの表記

**Files:**
- Create: `crates/vox-app/src/availability.rs`、`crates/vox-app/src/app_tests/hover_hints.rs`
- Modify: `named_button.rs`、`menu_items.rs`、`note_menu.rs`、`toolbar.rs`、`widgets.rs`、`note_section.rs`、`auto_correction_section.rs`、`inspector.rs`、`track_list.rs`、`guide.rs`、`app.rs`、`app/menu.rs`、`main.rs`、`app_tests.rs`、上の表の既存のテスト
- Modify: `docs/spec.md`、`docs/design-system.md`、`docs/glossary.md`

**Interfaces (後のタスクが使う):**

```rust
/// 押せるかどうかと、押せないときにホバーで出す理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability { enabled: bool, reason: Option<&'static str> }
impl Availability {
    pub const ENABLED: Self;
    /// 押せないなら `reason` を呼んで理由を決める。 押せるなら呼ばない。
    pub fn when(enabled: bool, reason: impl FnOnce() -> Option<&'static str>) -> Self;
    /// いつも押せない。
    pub const fn disabled(reason: &'static str) -> Self;
    /// 理由を出さない条件を重ねる。 `allowed` が偽なら押せない。 すでにある理由は残す。
    pub fn and_quiet(self, allowed: bool) -> Self;
    pub fn enabled(self) -> bool;
    pub fn reason(self) -> Option<&'static str>;
}
/// widgets.rs: 押せるときに `description`、押せないときに `reason` を出す。
pub fn hints(response: Response, description: Option<&str>, reason: Option<&str>) -> Response;
```

- `availability.rs` に共通の文の定数 (`### 理由の表` の最初の表。 まだない、ボーカルなし、…) も置く
- このタスクでは、まだ理由を決めていない所は `Availability::when(今の条件, || None)` で渡す (Task 2・3 が埋める)

**ふるまい:** feature doc の `### 出し方`、`### 説明の表`、`### キーの表記` のとおり。
- ツールバー: `元に戻す (Ctrl+Z)`、`やり直す (Ctrl+Y)`、`再生 (Space)`・`一時停止 (Space)`。 キーは `ShortcutTable::menu_text` から作る。 `先頭へ`、`停止`、`ループ再生`、拡大・縮小は名前だけ。 押せない元に戻す・やり直すの 2 行目は、それぞれ `元に戻せる操作がありません。`・`やり直せる操作がありません。` (トランザクションの最中は 2 行目を出さない)
- 音符のメニュー: 「ここで分割」`S`、「結合」`J`、「無音にする」`Delete` (選べないときも)。 `ShortcutTable::menu_text` の、分割・結合・無音化の操作から得る
- 説明の表の 9 行。 BPM と拍子は別の文にする。 `左右で比較` は「再生」メニューにも出す。 `曲のキーと同じ` は、選んでいるときの欄と一覧の項目だけ。 `参照切れ` は 3 種類で同じ文

- [ ] **Step 1: スタブを置き、テストを書く** (`app_tests/hover_hints.rs`)。 ポインターを置いて待ち、出た吹き出しの行を読む補助 (今の `hover_and_wait` を使う) を作り、次を確かめる
  - `Availability` の単体テスト: `when` が押せるときに理由を呼ばないこと、`and_quiet(false)` が元の理由を残すこと、理由がなければ `None` のままのこと
  - H1: 起動直後、ボーカルを読み込んだ後、「詳細」を開いた画面で、ポインターを重ねていないときに、説明の表の文が 1 つも描かれていない
  - H2: 説明の表のすべての部品とすべての場所 (名前と操作の部品の両方)。 拍子のボタンは `テンポと拍子` のまま。 `細かさ` の説明は選ぶ部品だけ、`揺れ`・`ふらつき` の名前の説明は押せないときも同じ (H12 の説明の側)
  - H4: 見つからない、内容が違う、読めない、の 3 種類と、再リンクの後
  - H13・H15、H14 の名前と読み上げ (`元に戻す` のまま)
- [ ] **Step 2: RED** `cargo test -p vox-app hover_hints`、`cargo test -p vox-app availability`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンドと `cargo test -p vox-app`
- [ ] **Step 5: 文書** feature doc の `### 文書` の表のうち、説明とキーに当たるもの (spec のツールバー、「左右で比較」、「発音位置を直す」「タイミングの強さ」「拍に合わせる」「合わせる単位」の説明、音符のメニューのキー、design-system の名前のホバーのキー)。 glossary に `Availability` (押せない理由)
- [ ] **Step 6: 検査** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 7: コミット** 種別は `feat`

### Task 2: 音符と解析と補正の理由

**Files:**
- Create: `crates/vox-app/src/app/availability.rs`、`crates/vox-app/src/app_tests/disabled_reasons_notes.rs`
- Modify: `app.rs`、`app/menu.rs`、`app/note_ops.rs`、`guide.rs`、`note_menu.rs`、`note_section.rs`、`scale_slider.rs`、`auto_correction_section.rs`、`docs/spec.md`

**Interfaces:**
- Consumes: Task 1 の `Availability` と共通の文の定数
- Produces: `impl VoxApp` の `pub(super)` の関数。 どれも `Availability` を返す: `select_all_availability`、`merge_availability`、`mute_availability`、`reset_to_analysis_availability`、`reanalyze_notes_availability`、`karaoke_analysis_availability`、`vocal_alignment_availability`、`apply_correction_availability`、`overwrite_manual_availability`、`clear_correction_availability`、`draw_curve_availability`、`edit_onsets_availability`、`scale_availability`、`apply_to_selection_availability`、`clear_selection_correction_availability`

**対象の行:** `### 理由の表` のうち、「編集」のすべての音符を選択・音符を分割・結合・無音化・解析値に戻す、音符のメニューのすべて、「解析」の 3 項目とガイド ①-1・①-2 のボタンと候補 (`音符に分ける` を含む。 f198 (#439) で足したボタンで、今は `CoverVocalStep::NotAnalyzed { can_start }` と `load_enabled` で決めている。 `can_start` を `reanalyze_notes_availability` に置き換え、`load_enabled` は `and_quiet` で重ねる)、「補正」の 3 項目とガイド ①-3 の 2 つ、「詳細」のカーブを描く・発音位置を直す・揺れ・ふらつき・選択中の音符の 2 つ、ガイド ①-4 の揺れ。

**決め方:**
- 表示対象のトラックの状態を、`理由の表` の下の箇条のとおりに決める 1 つの関数に置く (ボーカルなし、解析中 = まだ音符を持たず解析の途中か待ち、未解析、読み込めていない、音符なし)。 どの版 (最後に commit した版か、今の版か) を読むかは、その操作の今の押せる条件と同じにする
- 全体にかける操作 (`補正する`、`ボーカルを自動補正`、`手で直した音符も補正する…`) は、すべての歌ってみたボーカルで見る別の関数にする (箇条のとおり。 未解析が全部参照切れのときだけ参照切れの文)
- 未解析か読み込めていないに当てはまるトラックが参照切れなら、参照切れの文に替える
- 結合の 4 番 (読み込めていない) は、トラックのどれかの音符が `timing.quantize` か `timing.manual` を持ち、かつ解析のフレームを読み込めていないとき (`vox-core` の `plan_merge` が、そのときだけ材料なしで `None` を返す)。 7 番は、選んだ音符にすき間なく並ぶ 2 つ以上の列がないとき、8 番は今の `MERGE_REFUSED_MESSAGE`、9 番は残り
- J は今と同じく `MovesHandPlacedNote` のときだけステータス表示に出し、S は何も出さない
- 揺れ・ふらつきは、理由をスライダーの部分だけに付け、名前のラベルの説明は変えない。 ガイドの名前のラベルには何も出さない
- 閉じる処理と終了の待ち、トランザクションは `and_quiet`

- [ ] **Step 1: スタブを置き、テストを書く**
  - 上の「対象の行」のすべての部品について、表の理由を 1 つずつ起こし、押せるようになると理由が出なくなることを確かめる (H5)。 メニューとガイドのように場所が 2 つあるものは、両方を確かめる
  - H3 の「発音位置を直す」、H6 (ボーカルなしと選択なしの同時、解析中と選択なしの同時、参照切れへの置き換えと再リンクの後、全体の操作で未解析の 2 本のうち 1 本だけ参照切れと 2 本とも参照切れ)、H8 (閉じる処理だけ、閉じる処理と別の理由)
  - H9: 選んだ音符が 1 個と 2 個、間が 0 フレームと 1 フレーム、手で動かした後ろの音符、読み込めていないトラック (値あり・値なし)。 J のステータス表示は今と同じ場合だけ
  - H10: 分割できる位置の境の両側と、S で何も出ないこと
  - H12 の理由の側
  - f198 の L12: 参照切れの `音符に分ける` の文と、再リンクで消えること、閉じる処理だけでは出ないこと
- [ ] **Step 2: RED** `cargo test -p vox-app disabled_reasons_notes`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンドと `cargo test -p vox-app`
- [ ] **Step 5: 文書** `docs/spec.md` の、スライダー、発音位置、分割・結合・無音・解析値に戻す (「何も出さない」は J と S に限る)、音符のメニュー、ガイドの ①、補正の項の理由
- [ ] **Step 6: 検査とコミット** Task 1 の Step 6・7 と同じ

### Task 3: 残りの理由

**Files:**
- Create: `crates/vox-app/src/app_tests/disabled_reasons_rest.rs`
- Modify: `app/availability.rs`、`app/menu.rs`、`app/dialogs.rs`、`project_menu.rs`、`toolbar.rs`、`menu_style.rs`、`guide.rs`、`inspector.rs`、`tempo_window.rs`、`confirm_dialog.rs`、`export_window.rs`、`docs/spec.md`、`docs/design-system.md`

**Interfaces:**
- Consumes: Task 1 の `Availability` と定数、Task 2 の `app/availability.rs`

**対象の行:** `### 理由の表` の残りすべて。 「編集」の元に戻す・やり直す (メニューの側)、比較の「オリジナル」(ツールバーと「再生」)、お手本のピッチ、ガイドの ② と ③、「ファイル」、一覧をすべて消す、トラックを削除、選択範囲をループ範囲にする、ループ範囲を消す、再リンク (実行中)、「テンポと拍子」の 6 つ、手で直した音符も補正する画面 (0 個の対象と `消して補正する`)、書き出しの画面の 2 つの範囲。

**決め方:**
- 比較の「オリジナル」と、ガイドのまだない手順は、`compare_target_enabled` と `GuideStepKind::Unavailable` から決める。 手順の題が省略されているときに今出ている全文は残し、1 行目を全文、2 行目を理由とする。 省略されていなければ理由だけ
- 「最近使ったプロジェクトはありません」の項目には理由を出さない
- 「テンポと拍子」の理由は、`tempo_window.rs` の中で、今の押せる条件の横に置く。 ドキュメントの値から決め、`Command::apply_to` の失敗を、表の順で説明する
- 書き出しの範囲の理由は `ExportView` の `selection` / `loop_range` が `None` のときに出す

- [ ] **Step 1: スタブを置き、テストを書く**
  - 対象のすべての部品で、理由が出ることと、押せるようになると出なくなること (H5)。 H3 の「再リンク」、H7 (まだない機能がすべて同じ文)、H8 の残り (ヘルプの 3 項目、最近使ったプロジェクトなし、`書き出す…`、32 bit float のディザで文が出ない)
  - H6: 保存中と開いている途中の順、テンポなしが先に出ること
  - H11: BPM 40 と 39.99 の `半分にする`、200 と 200.01 の `2 倍にする`、ループにする範囲 0.1 秒と 0.099 秒 (曲の終わりをまたぐ範囲では切った後の長さ)、書き出しの範囲の始まりが曲の終わりの直前と、ちょうど終わり
  - H14 の「編集」メニューの側 (理由だけの 1 行)
- [ ] **Step 2: RED** `cargo test -p vox-app disabled_reasons_rest`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** 同じコマンドと `cargo test -p vox-app`。 `git grep -n "|| None"` で、理由を埋め忘れた所がないことを確かめ、残る所は理由を報告に書く
- [ ] **Step 5: 文書** feature doc の `### 文書` の表の残り (spec の「オリジナル」、「テンポと拍子」、ほかの理由、design-system の選べない項目の理由、理由の決め方と出さない 5 つ)
- [ ] **Step 6: 検査とコミット** Task 1 の Step 6・7 と同じ
