# トラックを切り替えても、ボーカル編集の縦位置を動かさない Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** トラックの切り替えでボーカル編集の縦位置を動かさず、自動で合わせるのを、差し替えの直後と、その後の最初の音符だけにする (Issue #426、f194)。

**Architecture:** `VocalEditorState` の 3 つの値 (`last_target`、`last_had_notes`、`recenter_pending`) を、合わせ具合を表す 1 つの列挙型 `PitchFit` に置き換える。 `prepare` はこの状態と、今の表示対象と音符の有無だけで決める。 0 本になったことは、版が変わる操作の後と毎回の描画の初めに必ず通る `VoxApp::clear_stale_selection` で見る。

**Tech Stack:** Rust、egui / eframe、egui_kittest (どれも今の版のまま)

**Spec:** `docs/superpowers/specs/2026-12-27-keep-pitch-position-on-track-switch-design.md` (design doc。 動きの正本)、`docs/superpowers/specs/2026-12-27-f194-keep-pitch-position-on-track-switch.md` (feature doc。 検証項目 K1〜K12)

## Global Constraints

- 動きは design doc の `### 合わせるときの決まり` の表のとおり。 上から見て、最初に当てはまる行で決める。
- 縦の拡大率は、どの場合も変えない。 `PitchAxis::center_on`、`prepare` に渡す 2 つの高さ、`vocal_editor_target`、音域の端の制限は変えない。
- 横の表示位置、ドキュメント、履歴、未保存の印、音、保存形式を変えない。
- 変えるコードは vox-app だけ。 依存ライブラリを変えない。
- テストの期待値は literal で書き、本番コードの定数や関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる。
- 期待値を変えてよい既存のテストは、下の一覧だけである。 ほかのテストが落ちたら、直さずに報告する。 アサーションの削除、`#[ignore]`、許す誤差の拡大で通さない。
- 過去の design doc・feature doc は書き換えない。
- 識別子は英語、コメントと文書は日本語。 コミットは `<種別>: <要約> (#426)`。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 状態の持ち方と名前 | 3 つの値をなくし、`fit: PitchFit` に置き換える (下の表) |
| 0 本になったことの検出 | `clear_stale_selection` で、ドキュメントに表示対象になりうる歌ってみたボーカルがなければ (`vocal_editor_target(None, document).is_none()`) `VocalEditorState::note_no_vocal()` を呼ぶ。 `clear_stale_selection` は、`draw` の初め (タブに関係なく毎回) と、`run_edit_action` (元に戻す・やり直す)、`delete_selected_track` の最後に呼ばれる。 ボーカルが消える操作はこの 2 つだけなので、1 回の描画の中で 0 本を経て戻っても見逃さない |
| ボーカルがない間の縦位置 | 差し替えの後の最初の `prepare` で、表示対象がなければ C4 に 1 回だけ合わせ、`AwaitingVocal` に移る。 その後のホイールは今までどおり効き、ボーカルが表示されたときに合わせ直す。 起動時は `AwaitingVocal` から始める (決まりは差し替えの後と同じ。 ボーカルのない間の見えない位置だけが、今と同じ音域の上端のまま)。 0 本になっただけのときは動かさない |
| 差し替えと半透明の音符のクリックの重なり | `keep_position` は、`Replaced` と `AwaitingVocal` では何もしない。 差し替えが先に決まる |
| テストの置き場所 | 状態の表は `vocal_editor.rs` の単体テスト、経路は新しい `app_tests/pitch_position.rs` |

### `PitchFit`

| 値 | 意味 |
| --- | --- |
| `Replaced` | ドキュメントを差し替えて、まだボーカル編集を描いていない |
| `AwaitingVocal` | 起動か差し替えの後、歌ってみたボーカルがまだ表示されていない (起動時の値) |
| `AwaitingNotes` | まだ音符に合わせていない (C4 に合わせただけか、0 本になった) |
| `Fitted` | 音符に合わせた後 (半透明の音符のクリックを含む) |

`prepare` の動き。 ここにない組み合わせは、動かさず、状態も変えない。

| 今の状態 | 表示対象 | 音符 | 動き | 次の状態 |
| --- | --- | --- | --- | --- |
| `Replaced` | なし | — | C4 に合わせる | `AwaitingVocal` |
| `Replaced`、`AwaitingVocal` | あり | 0 個 | C4 に合わせる | `AwaitingNotes` |
| `Replaced`、`AwaitingVocal`、`AwaitingNotes` | あり | 1 個以上 | 中央値に合わせる | `Fitted` |

| 関数 | 動き |
| --- | --- |
| `request_recenter()` | どの状態からも `Replaced` |
| `keep_position()` | `AwaitingNotes` → `Fitted`。 ほかは変えない |
| `note_no_vocal()` | `Fitted` → `AwaitingNotes`。 ほかは変えない |

### 期待値を変える既存のテスト

| テスト | 直し方 |
| --- | --- |
| `app_tests/pitch_centering.rs` の `p2_selecting_a_track_in_the_list_centers_its_median_pitch` | 合わせた後の切り替えでは動かない、に変える。 名前も `selecting_a_track_in_the_list_keeps_the_position` に変える |
| 同 `p2_removing_the_target_track_and_undoing_it_recenters` | 削除の後は動かない。 元に戻した後は、音符 1 個なら合い、0 個なら動かない |
| `app_tests/vocal_editor.rs` の `e11_a_new_target_centers_the_median_pitch_and_no_notes_centers_c4` | 2 本目と 3 本目への切り替えで動かない。 名前も合わせる |
| 同 `e11_notes_going_from_zero_to_some_recenter_but_other_changes_keep_the_scroll` | 最後の「もう一度 0 個から 1 個」で 280.0 のまま。 名前は、最初の音符だけで合うことが分かるものにする |
| 同 `removing_the_target_track_leaves_the_background_only_and_undo_brings_it_back` | 削除の後の縦位置は、削除の前の値 (6050 セントが中央。 912 − 高さ ÷ 2) のまま。 元に戻した後の値は変わらない |
| `vocal_editor.rs` の `prepare_recenters_when_the_target_changes_even_with_notes` | 切り替えでも、対象がなくなっても、戻っても動かない |
| 同 `prepare_recenters_again_after_the_notes_disappear_and_return` | 戻っても動かない |
| 同 `keep_position_for_skips_the_recenter_for_that_target_only`、`without_keep_position_for_the_same_switch_recenters` | 合わせた後の切り替えは、`keep_position` を呼ばなくても動かない。 対照は、`AwaitingNotes` で呼ばなければ合い、呼べば合わない、に組み替える |
| 同 `new_state_shows_the_curve_and_has_no_pending_recenter` | 消えた 3 つの値の代わりに `fit` が `AwaitingVocal` |

期待値を変えず、コメントだけ直すもの: `app_tests/pointer_and_zoom.rs` の `s1_a_lane_click_refits_the_vocal_editor_like_a_row_click` (まだ合わせていない間の切り替えなので合う)、`app_tests/onset_edit.rs` 345 行 (切り替えでは動かない。 位置を合わせ直す行は残してよい)、`app_tests/vocal_editor.rs` 2258 行付近 (新規の後だから C4)、`app_tests/other_vocal_overlay.rs` 680 行。

## Review Focus

- 1 回の描画で、最後の 1 本の読み込みを Ctrl+Z で取り消し、Ctrl+Y でやり直した。 期待: 0 本になったと数え、音符が出たときに合う (Step 4)。
- 「ミキサー」を出したまま最後の 1 本を消し、元に戻してからボーカル編集に戻した。 期待: 合う (Step 4)。
- 新規の後、ボーカルのない間にホイールを回し、それから読み込んだ。 期待: C4 が中央に来る (Step 4)。
- まだ合わせていない間に半透明の音符をクリックし、未解析のトラックへ戻って解析が終わった。 期待: 動かない (Step 4)。
- 開くのに失敗した、または確認のダイアログで取りやめた。 期待: 位置も状態も前のまま。 合わせた後なら次の解析で動かず、合わせる前なら次の音符で合う (Step 4)。

---

### Task 1: 縦位置を合わせるきっかけを変える

**Files:**
- Modify: `crates/vox-app/src/vocal_editor.rs`、`app.rs`、`app/project_flow.rs` (コメント)、`app_tests.rs` (`mod`)
- Create: `crates/vox-app/src/app_tests/pitch_position.rs`
- Test: 上の「期待値を変える既存のテスト」の表のファイル
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces:**

```rust
// vocal_editor.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PitchFit { Replaced, AwaitingVocal, AwaitingNotes, Fitted }
impl VocalEditorState {
    pub fn prepare(/* 引数は今と同じ */);
    pub fn request_recenter(&mut self);
    pub fn keep_position(&mut self);   // keep_position_for(target) を置き換える
    pub fn note_no_vocal(&mut self);
}
```

- [ ] **Step 1: スタブを作る。** `PitchFit` と `fit` を足し、`keep_position` と `note_no_vocal` を何もしない関数で足す。 `prepare` は今の動きのままにして、コンパイルを通す。
- [ ] **Step 2: 単体テストを書く (`vocal_editor.rs`)。** 今ある補助 `prepare` (高さ 400、拡大率 19) を使う。 位置の literal は、C4 と 6000 が 721.5、6200 が 683.5、1 段が 40 px。
  - 切り替え: 6200 で合わせ、3 段スクロール (803.5)。 別の対象の 0 個、6000 の 1 個、対象なし、元の対象のどれでも 803.5
  - 音符の出入り: 合わせた後に 0 個 → 1 個で動かない
  - C4 の後: 対象ありの 0 個で 721.5、2 段 (801.5)、別の対象の 0 個で 801.5、その対象の 6200 で 683.5。 2 回目は動かない
  - 起動: 対象なしで 0.0、スクロールした後に対象ありの 0 個で 721.5、1 個 (6200) で 683.5
  - `request_recenter`: 対象なしで 721.5 に 1 回だけ。 その後のスクロールは残り (801.5)、対象が現れると 0 個で 721.5、1 個 (6200) で 683.5
  - `note_no_vocal`: 合わせた後に呼ぶと、対象なしと、新しい対象の 0 個で動かず、1 個で合う。 `AwaitingVocal` と `Replaced` で呼んでも、次の対象の 0 個で C4 に合う
  - `keep_position`: `AwaitingNotes` で呼ぶと、次の 1 個で動かない。 呼ばなければ合う。 `request_recenter` の後に呼んでも合う。 呼んだ後に `note_no_vocal` を呼ぶと、次の 1 個で合う
  - 拡大率: 拡大した後 (23.75) も、合わせる・合わせないのどちらでも変わらない
  - 既存の単体テストを、上の表のとおりに直す
- [ ] **Step 3: RED を確かめ、`prepare` と 3 つの関数を上の表のとおりに実装する。** `last_target`、`last_had_notes`、`recenter_pending` を消す。 `select_track_from_overlay` を `keep_position` に、`clear_stale_selection` に `note_no_vocal` の呼び出しを足す。 `note_no_vocal` の呼び出しは、Step 4 のテストの RED を見てから足す。
- [ ] **Step 4: 経路のテストを書く (`app_tests/pitch_position.rs`)。** 「動かない」は `scroll_px` と `px_per_semitone` の両方で確かめ、制限にかからない位置を使う。 `pitch_centering.rs` の補助 (`saved_song`、`assert_centered`、`scroll_away` など) は、必要なら `pub(super)` にして使う。
  - K1: 合わせて、縦スクロールと拡大の後、一覧の行、レーンのクリック、カラオケ音源の行 (一番上のボーカルに移る) で切り替える。 切り替え先が 0 個と 1 個
  - K2: 2 本で、一番上とそうでないほうのそれぞれについて、表示中のものと、表示中でないものを消す → 元に戻す → やり直す。 操作はメニューかショートカットで行う
  - K3: 新規・開く・復旧の後。 合わせた後の画面から、ボーカルのない間にスクロールしてから読み込む (0 個) と、開く (0 個と 1 個)。 ボーカルが 0 本のプロジェクトを開いてから読み込む。 開くのに失敗、確認のダイアログの「キャンセル」では、合わせた後と前のそれぞれで、位置と、次の音符での動きが変わらない
  - K4: 起動して最初の読み込みで C4
  - K5: 解析の完了、解析済みのトラックへの切り替え、スクロールの後の、それぞれで 1 回だけ合う。 切り替え先と解析の結果が 0 個なら動かず、次で合う
  - K6: 表示中の解析の完了、別のトラックを表示中の完了の後の切り替え、解析の Undo/Redo、やり直し
  - K7: 削除、削除のやり直し、読み込みの取り消し。 カラオケ音源が残る場合と、何も残らない場合。 その時点で動かず、元に戻すと合う (1 個)。 別のボーカルの読み込みでは動かず、音符が出ると合う。 対照として、1 本残れば合わない
  - K8: Review Focus の 4 つ目と、合わせた後のクリック
  - K9: 「ミキサー」の間に、開く、最初の解析、0 本を経て元に戻す、0 本を経て読み込んで解析する、2 本のまま対象が変わる。 タブを戻す前と後
  - K10: 切り替えと自動の合わせの前後で、`TimeAxis`、ドキュメント (`Arc::ptr_eq` か `==`)、履歴、未保存の印が同じ。 出力のサンプルは、トラックを切り替えた画面と切り替えない画面で同じ (`playback_paging.rs` の P13 と同じ作り方)。 保存した `project.json` に縦位置の状態がないことは、既存の `e10_the_curve_visibility_is_not_saved_and_survives_new_and_open` で足りる
  - Review Focus の 1 つ目: 2 つのキーを 1 回の描画に入れる
- [ ] **Step 5: RED を確かめてから配線し、既存の画面のテストを表のとおりに直す。** 初めから通るもの (「動かない」ことの確認など) は、変異で確かめる。 変異は少なくとも、`note_no_vocal` の呼び出しを消す、`keep_position` の呼び出しを消す、`note_no_vocal` を `prepare` の中だけで見る、の 3 つ。 全テストを通し、コミット `feat: トラックを切り替えても、ボーカル編集の縦位置を動かさない (#426)`。
- [ ] **Step 6: コメントを直す (K11)。** feature doc の `### コメント` の箇所と、上の「コメントだけ直すもの」。 `git grep` で、`keep_position_for`、`last_target`、`last_had_notes`、`recenter_pending` が `crates/` と `docs/*.md` に残っていないことを確かめる。 コードのコミットに含めてよい。
- [ ] **Step 7: 文書を直す (K11)。** feature doc の `### 文書` の表のとおり。 `docs/spec.md` は利用者の言葉で、合わせる 2 つの場面、0 本になったら改めて合わせること、切り替えで動かないこと、見えないときは縦にスクロールすることを書く。 合わせる高さの文は残す。 `docs/tech-spec.md` に `PitchFit` の状態と、0 本を見る場所を書く。 `docs/glossary.md` に `PitchFit` と `note_no_vocal` を足す。 コミット `docs: 縦位置を合わせるきっかけの変更を文書に書く (#426)`。
