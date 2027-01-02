# お手本の音符の重ね表示 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ボーカル編集で、使うお手本の音符を自分の歌の音符の後ろに重ねて見せる (#499)。

**Architecture:** お手本の位置と高さの変換を、新しいモジュール `reference_overlay.rs` の `ReferencePlacement` に置く。 重ねる条件の判定も同じモジュールの 1 つの関数にまとめ、描画、ホバー、縦の位置合わせがすべてこれを読む。 `show_vocal_editor` は、表示対象かお手本のどちらかがあれば描く。

**Tech Stack:** Rust、egui/eframe、egui_kittest

**Spec:** [f235](../specs/2026-12-29-f235-reference-overlay.md)、[design doc](../specs/2026-12-29-reference-overlay-design.md)

## Global Constraints

- 応答、文書、コメントは日本語。 コード内の名前は英語。 コミットは `<種別>: <要約> (#499)` の形で、要約は日本語
- 変えるのは vox-app と `docs/` だけ。 保存形式、依存、`Command`、vox-core は変えない。 ADR は作らない
- ガイドの ②-1 と「解析」メニューは #498 の担当なので触らない
- 仕様にない操作、知らせ、説明文を足さない。 お手本を直す操作 (f236) は作らない
- お手本の帯: 色 `#727EF4`、塗りの不透明度 158 (0.62。 `NOTE_FILL_ALPHA` と同じ)、枠は 1 px で不透明、`StrokeKind::Inside`、高さ 16 px、角 3 px
- 横は `original_to_output` (今の版 `Session::document()`)、縦は `Note::effective_center` + 移調量 × 100 セント。 移調量は `Session::effective_transpose`、「なし」は 0
- ミュート、ソロ、参照切れは見ない。 使わない音符 (`muted`) は描かず、ホバーも受けず、縦の位置合わせにも数えない
- 選択の青 `#5BB8FF` と、ほかの役割の色は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。 CI の書体は手元と違うので、文字の幅や形によるテストを書かない
- 曲名、個人のパスを入れない

## Review Focus

- お手本と自分の歌のサンプルレートが違う (44100 Hz と 48000 Hz): 帯は秒で正しい位置に出る (Task 1)
- 歌ってみたボーカルはあるが未解析で、お手本だけ解析済み: お手本の帯とホバーが出る (Task 1)
- 移調した後の高さが、表示できる音高の範囲の外に出る: 落ちずに、範囲の外の帯を描かない (Task 1)
- お手本の音符が全部 `muted`: 段と線は出て、縦の位置合わせは起きない (Task 2)
- 前のプロジェクトに歌ってみたボーカルがあり、次に開いたプロジェクトは 0 本でお手本だけある: 開いた直後にお手本に 1 回合う (Task 2)

## 設計の「実装計画で決めること」への答え

- **変換の型と置き場所**: `crates/vox-app/src/reference_overlay.rs` の `ReferencePlacement<'a>`。 版、登録簿、トラック、サンプルレート、移調量を持つ。 元音源のフレームと画面の秒を両向きに変換し、セントに移調量を足す。 f236 のカーブ、無声区間、声の大きさ、当たりの判定は、同じ 3 つの関数 (`seconds_at`、`source_position_at`、`shifted`) で足りる
- **描く関数**: お手本は `paint_reference_notes`、灰青色は今の `paint_overlay_notes` のままとし、塗りと枠の 2 つの `RectShape` を出す部分だけを共通の `paint_plain_note(painter, rect, fill, outline)` にする。 位置の型が違い、f236 でお手本だけに描き分けが増えるため、全体は共用しない
- **`show_vocal_editor` の組み直し**: 「表示対象のトラックも、重ねるお手本もなければ戻る」に替える。 表示対象がない場合は、解析結果なし、チェックなし、半透明の音符なしとして同じ `paint` を通す
- **`PitchFit`**: 列挙は増やさず、`VocalEditorState` に 2 つの真偽値を足す。 `reference_fitted` は「お手本に合わせたとみなす」、`had_cover` は「前の `prepare` で表示対象があった」。 `note_no_vocal(reference_shown)` は毎フレーム呼ばれるので、`had_cover` が真のときだけ (1 本以上から 0 本になった最初の 1 回だけ) `reference_fitted = reference_shown` とし、`had_cover` を偽にする。 `Fitted` から `AwaitingNotes` に戻す動きは今のまま。 `request_recenter` は両方を偽に戻す
- **直すテスト**: `app_tests.rs` の `ORIGINAL_VOCAL_COLOR`、`theme.rs` の色のテスト、`app_tests/menu.rs` (`m2_view_menu_items`、`DISABLED_ITEMS`)、`app_tests/disabled_reasons_rest.rs` (`お手本のピッチ` の部分を外す)、`app_tests/vocal_editor.rs` (`e10_...` の 2 行)、`app_tests/reference_analysis.rs` の `t7_selecting_...` (灰青色と橙は変わらず、お手本の帯は出る、に直す)。 ほかに落ちたテストは、意図した変更の表に当たるものだけを直し、当たらなければ実装を直す

---

### Task 1: 役割の色、重ね表示、「表示」メニュー、ホバー (T1〜T7)

**Files:**
- Create: `crates/vox-app/src/reference_overlay.rs`、`crates/vox-app/src/app_tests/reference_overlay.rs`
- Modify: `theme.rs`、`vocal_editor.rs`、`vocal_editor_view.rs`、`correction_result.rs`、`app.rs`、`app/menu.rs`、モジュールの宣言 (`lib.rs` か `main.rs`、`app_tests.rs`)、上の「直すテスト」

**Interfaces (Produces):**

```rust
// reference_overlay.rs
pub struct ReferencePlacement<'a> { /* document, registry, track, sample_rate, transpose_cents */ }
impl ReferencePlacement<'_> {
    /// 元音源時刻 (端数つきのフレーム) の、画面の秒。
    pub fn seconds_at(&self, source_frame: f64) -> Option<Seconds>;
    /// `seconds_at` の逆。
    pub fn source_position_at(&self, seconds: Seconds) -> Option<f64>;
    /// 移調量を足した高さ。
    pub fn shifted(&self, cents: Cents) -> Cents;
}
pub struct ReferenceOverlay<'a> { pub analysis: &'a VocalAnalysis, pub placement: ReferencePlacement<'a> }
impl<'a> ReferenceOverlay<'a> {
    /// 使う (`muted` でない) 音符を、元音源の順に返す。
    pub fn notes(&self) -> impl Iterator<Item = &'a Note>;
    /// 使う音符の、移調量を足した高さ。 縦の位置合わせに使う。
    pub fn centers(&self) -> Vec<Cents>;
    /// 右の領域に重なる音符と、切らない本体の四角を、描く順に返す。 範囲は `source_position_at` で元音源時刻に直して選ぶ。
    pub fn visible_bodies(&self, geometry: &NoteGeometry<'_>) -> Vec<(&'a Note, Rect)>;
}
/// 重ねる条件 (使うお手本があり、解析済みで、`show` が真で、トラックが表示) を満たすお手本。
pub fn reference_overlay<'a>(session: &'a Session, document: &'a Document, show: bool) -> Option<ReferenceOverlay<'a>>;

// vocal_editor.rs
pub show_reference: bool, // 起動時 true。 保存せず、差し替えで変えない

// vocal_editor_view.rs
pub reference: Option<&'a ReferenceOverlay<'a>>, // VocalEditorView に足す

// correction_result.rs
pub fn reference_hover_text(note: &Note, shift: impl Fn(Cents) -> Cents) -> String;
```

`reference_overlay` は `VoxApp` のメソッドにしない (`self.session` を借りたまま `self.vocal_editor.prepare` を呼べるようにするため)。 `Session::document()` は `Arc` を複製してから渡す。 本体の四角の式は `note_body_rect` と共通にし、始まりと終わりの秒と中心の高さから四角を作る関数を `vocal_editor_view.rs` に取り出して両方から呼ぶ。 音符の範囲は `note.src` (`timing` は見ない)。

描く順は、無声区間 → 小節と拍の線 → お手本 → 灰青色の半透明の音符 → 表示対象の音符。 `paint_lines` の直後に `paint_reference_notes` を呼ぶ。

ホバーの文は `お手本 <高さ>`、`center.manual` があれば `お手本 <解析した高さ> → <今の高さ>` の 1 行だけ。 高さは `pitch_text` に移調量を足した値を渡す。 左は `center.base`、右は `effective_center`。 `show_hover_text` は、表示対象の音符に当たればその文、当たらなければお手本の `visible_bodies` を後ろから見て当たったものの文を出す。 表示対象に解析結果がなくても、お手本の文は出す。

- [ ] **Step 1: 失敗するテストを書く**

`app_tests/reference_overlay.rs`。 場面は `other_vocal_overlay.rs` と同じ (48000 Hz、100 px/秒、19 px/半音、`SCROLL_NOTCHES`。 中心 6000 セントは y 33.5〜49.5、1 半音 19 px)。 お手本の音符の基本は 3.0〜4.0 秒、5900 セント (x 300〜400、y 52.5〜68.5)。

| テスト | 具体値 |
| --- | --- |
| `t1_...color` | トラック一覧の帯、波形、お手本の枠が `#727EF4`。 選んだ音符の枠は `#5BB8FF`。 ほかの 4 つの役割の色は今の値 |
| `t2_...look` | 塗り `from_rgba_unmultiplied(0x72,0x7E,0xF4,158)`、枠 1 px `#727EF4`、角 3。 信頼度 0.2、`center.manual` あり、解析フレームありの音符でも、四角は塗りと枠の 2 つだけで、白い線、破線、チェック、カーブが増えない。 `muted` の音符は 0 個 |
| `t2_...order` | 3 種の音符を同じ場所に置き、図形の番号が お手本 < 灰青色 < 橙 |
| `t3_...one_reference` | オリジナルボーカル 0 本 → 0、1 本で未解析 → 0、解析済み → 1、2 本とも解析済み → 使う 1 本だけ。 先頭が未解析で 2 本目が解析済み → 0 |
| `t3_...switches_without_a_new_version` | 分離の印が付いて使うお手本が替わると、版を変えずに表示が替わる (`vocal_separation` の場面を使う) |
| `t3_...missing_source` | 参照切れで開いたプロジェクトでも出る (`reference_analysis.rs` の `make_reference_project` を使う) |
| `t4_...without_a_map` | 開始位置 24000 サンプル → x 350〜450。 組のドラッグ中 (トランザクションの仮の版) に付いて動き、取り消すと戻る。 自分の歌の開始位置と、自分の音符の `timing.manual` を変えても動かない |
| `t4_...with_a_map` | 曲の時間の対応 (0,0)(10,20) と、1.0〜2.0 秒の音符 → x 200〜400。 `Command::AlignOriginals` で入れる (`vox-core` の `originals_placement_tests.rs` を参照) |
| `t4_...edges` | 表示の左端と右端をまたぐ音符は出る。 終わりがちょうど左端、始まりがちょうど右端の音符は出ない。 それぞれ 1 px 内側に入る音符は出る。 対応があるときとないとき |
| `t4_...sample_rate` | お手本が 44100 Hz で 132300〜176400 フレーム → x 300〜400 |
| `t5_...` | 移調量が「なし」→ y 52.5、手で −1 → 71.5、0 → 52.5、+1 → 33.5。 推定した値でも足される (`key_difference_guide.rs` の `melody`・`shifted` を使う)。 `center.manual` 6000 と +1 → 14.5。 移調して範囲の外に出る音符は描かれない |
| `t6_...` | 起動時にチェックあり。 押すと帯が消え、もう一度で戻る。 お手本がなくても押せる。 新規と開くで値が変わらず、未保存の変更にならず、`project.json` に鍵がない。 トラックの非表示で消え、ミュートとほかのトラックのソロでは消えない |
| `t7_...` | `お手本 B3`、+1 で `お手本 C4`、`center.manual` 6100 で `お手本 B3 → C#4`。 5904 → `お手本 B3`、5905 → `お手本 B3 +0.1`。 自分の音符と重なれば `元の高さ` の文、灰青色と重なればお手本の文。 `muted`、オフ、非表示では出ない。 ボタンを押している間と、メニューの下では出ない。 表示対象が未解析でも出る |

- [ ] **Step 2: 落ちることを確かめる**: `cargo test -p vox-app reference_overlay` が、仕様どおりの値との違いで失敗する
- [ ] **Step 3: 実装する** (上の Interfaces と順のとおり)。 `SELECTED_NOTE_STROKE` のコメントの「元ボーカルの色と同じ値」も直す。 「表示」メニューの項目は `ピッチカーブ` と同じ形で切り替える
- [ ] **Step 4: 既存のテストを「直すテスト」のとおりに直し、`cargo test -p vox-app` が通る**
- [ ] **Step 5: `cargo fmt --all` と `cargo clippy --workspace --all-targets -- -D warnings` を通し、コミットする** (`feat: お手本の音符を自分の音符の後ろに重ねる (#499)`)

### Task 2: 歌ってみたボーカルがないときの表示と、縦の位置合わせ (T8〜T10)

**Files:**
- Modify: `vocal_editor.rs`、`app.rs`、`vocal_editor_view.rs` のコメント
- Test: `vocal_editor.rs` の単体テスト、`app_tests/reference_overlay.rs`

**Interfaces:**
- Consumes: Task 1 の `reference_overlay`、`ReferenceOverlay::{notes, centers}`
- Produces:

```rust
/// 縦の表示位置を合わせる相手の音符。 `centers` は合わせるときだけ呼ぶ。
pub struct NotesToFit<F: FnOnce() -> Vec<Cents>> { pub count: usize, pub centers: F }
pub fn prepare(&mut self, target: Option<TrackId>, view_height: f64, centering_height: f64,
    own: NotesToFit<impl FnOnce() -> Vec<Cents>>, reference: NotesToFit<impl FnOnce() -> Vec<Cents>>);
pub fn note_no_vocal(&mut self, reference_shown: bool);
```

`prepare` の決まり:

- `target` が `Some`: 今の規則のまま。 `had_cover = true` にする。 お手本には合わせない
- `target` が `None` で、`reference.count > 0`、`!reference_fitted`、`fit != Fitted`: お手本の中央値に合わせ、`reference_fitted = true`、`fit = AwaitingNotes` にする (この後に音符のない歌ってみたボーカルが出ても C4 に合わせず、音符が出たら自分の歌に合わせる)
- `target` が `None` で、上に当たらない: 今の規則のまま (`Replaced` なら C4 に合わせて `AwaitingVocal`)

`clear_stale_selection` は `note_no_vocal` に「重ねる条件を満たし、使う音符が 1 個以上ある」を渡す。

- [ ] **Step 1: 単体テストを書く** (`vocal_editor.rs`。 高さ 400。 C4 は 721.5、中央値 6200 は 683.5)
  - 起動の後、対象なし、お手本 [6200] → 683.5。 スクロールした後は動かず、お手本 0 個 → [6000] でも動かない。 毎フレーム `note_no_vocal` を呼んでも動かない
  - 続けて対象あり、音符 0 個 → 位置を保つ (C4 にしない)。 自分の [6000] → 721.5
  - 対象ありで自分の音符 0 個のとき、お手本があってもお手本に合わせない
  - 自分に合わせる → `note_no_vocal(false)` → お手本 0 個では動かない → お手本 [6200] で 1 回だけ 683.5
  - 自分に合わせる → `note_no_vocal(true)` → お手本 [6200] でも動かない → 新しい対象に音符が出たら合わせる
  - 差し替えの後、対象なし、お手本 [6200] → 683.5。 差し替えの前に対象があっても同じ (`note_no_vocal(true)` を間にはさむ)
- [ ] **Step 2: 画面のテストを書く** (`app_tests/reference_overlay.rs`)
  - `t8`: 0 本で条件を満たすと、鍵盤、段、小節と拍の線、帯、再生位置が出る。 ホバーの文、縦と横のホイール、Ctrl と Alt のホイール、中クリックの移動が効く。 声の大きさの欄は背景と「音量」だけで、グラフの `Mesh` がない。 欄を隠せば出ない。 条件を 1 つずつ外す (未解析、オフ、非表示) と、オリジナルボーカルがないときと同じ図形になる。 全部 `muted` でも段と線は出る。 1 本あれば今の表示に帯が加わるだけ
  - `t9`: f235 の T9 の順に、画面を通して `scroll_px` を確かめる。 トラックの削除、「元に戻す」、オフとオン、プロジェクトの差し替えを含む
  - `t10`: お手本の上のクリック、4 px 以上のドラッグ、右クリック、中クリックが、空いた場所と同じ結果になる (選択、履歴、再生位置、メニュー、範囲の四角。 歌ってみたが 0 本と 1 本)。 範囲の選択と Ctrl+A にお手本の識別子が入らない。 オリジナルボーカルを選んでも、「解析」「補正」のメニューの状態とガイドの対象が変わらない
- [ ] **Step 3: 落ちることを確かめてから実装し、`cargo test -p vox-app` を通す**。 表示対象がないときの `overlay_tracks` は今のまま空。 `show_vocal_editor`、`paint`、`VocalEditorView::overlays` のコメントも直す
- [ ] **Step 4: fmt と clippy を通し、コミットする** (`feat: 歌ってみたボーカルがなくてもお手本を表示する (#499)`)

### Task 3: 文書

**Files:** `docs/spec.md`、`docs/design-system.md`、`docs/tech-spec.md`、`docs/glossary.md`

行番号は 2027-01-02 の main のもの。 同じ行に別の事柄があれば残す。

- [ ] `spec.md`: 87 行から「お手本のピッチ」を外す。 308 行の中クリックの場所にお手本の音符の上を足す。 小節と拍の線を引く条件 (316 行の前後) に「お手本があれば引く」を足す。 `## ボーカル編集` (364〜371 行とホバーの文) に、重ねる条件、位置、高さ、見た目、順、ホバーの文、操作の対象にならないこと、歌ってみたボーカルがないときの表示、縦の位置合わせを書く。 750 行の「画面に出ない」「ボーカル編集は変わらない」を直す。 814 行のオニオンスキンを今の動きに合わせる。 「表示」メニューの `お手本のピッチ` の説明を足す
- [ ] `design-system.md`: 役割の色の表を `#727EF4` にし、「選択の青と同じ値」の文を直し、お手本の帯の見た目を足す
- [ ] `tech-spec.md`: 描く順 (989、1058 行)、位置の変換 (1008 行。 `ReferencePlacement`)、縦の位置合わせ (948 行の付近)、半透明の音符 (1063 行) の次にお手本の音符の項目
- [ ] `glossary.md`: 156〜174 行の縦の表示位置と `VocalEditorState`、325 行のオニオンスキン、お手本の音符の行。 コード上の名前を実装に合わせる
- [ ] コメントと文書に、古い色 `#5BB8FF` をオリジナルボーカルの色とする記述が残っていないことを検索で確かめ、コミットする (`docs: お手本の音符の重ね表示を仕様書に書く (#499)`)

### Task 4: 完了検証 (オーケストレーター)

- [ ] fmt、clippy、`cargo test --workspace`、`cargo deny check licenses` を通す
