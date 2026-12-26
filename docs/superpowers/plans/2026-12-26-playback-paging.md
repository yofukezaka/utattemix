# 再生中のページ送り Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 再生中に再生位置が表示の外へ出たら、表示をページ送りする (Issue #423、f192)。

**Architecture:** 判定は egui の型を持たない `PlaybackPaging` (新しい `playback_paging.rs`) に置き、`TimelineState` が持つ。 操作の経路は「手で動かした」「再生位置を移した」「再生を始めた」の印だけを付け、`show_central` の 1 か所で `update` を呼んで横軸を動かす。

**Tech Stack:** Rust、egui / eframe 0.38.0、egui_kittest 0.38.0 (どれも今の版のまま)

**Spec:** `docs/superpowers/specs/2026-12-26-playback-paging-design.md` (design doc。 動きの正本)、`docs/superpowers/specs/2026-12-26-f192-playback-paging.md` (feature doc。 検証項目 P1〜P16)

## Global Constraints

- 動きは design doc の `### 動かすときの決まり`、`### 手の操作に数えるもの`、`### ボタンを押している間` のとおり。 食い違うときは design doc を正とする。
- 動かすのは `TimeAxis::start_sec` だけで、最後に `TimeAxis::clamp` をかける。 拡大率、縦の位置、ドキュメント、履歴、未保存の印、音、保存形式は変えない。
- メニュー、ツールバー、ショートカットの項目、依存ライブラリ、`schedule_repaint` を変えない。
- vox-engine は変えない。 vox-core は、読むだけの `Session::is_output_reopening` を足すほかは変えない。
- 「追従」を名前にも文書にも使わない。
- テストの期待値は literal で書き、本番コードの定数や関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる。
- 既存のテストは、確かめる内容を変えない。 アサーションの削除、`#[ignore]`、許す誤差の拡大で通さない。
- 識別子は英語、コメントと文書は日本語。 コミットは `<種別>: <要約> (#423)`。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 状態の型と置き場所 | `crates/vox-app/src/playback_paging.rs` の `PlaybackPaging`。 `TimelineState::paging` に置く。 判定は `update` に集め、egui の型を受け取らない |
| 手の操作の見分け方 | 操作の経路で印を付ける。 `TimelineState` に、横軸を手で動かす 1 つの口 (`move_view_by_hand`) を作り、操作の前の横軸に `clamp` をかけた値と、操作の後の値を比べて、違えば印を付ける。 こうすると、`set_geometry` などの制限だけの変化と、端で止まった操作は数えない。 プロジェクトを開いたときの表示の復元は、この口を通さない |
| ボタンを押している間 | egui の `pointer.any_down()` (全部のボタン) を使う。 egui はフォーカスを失っても押した印を消さないので、`WindowFocused(false)` の後は、次にどれかのボタンを押すまで「押していない」とみなす `VoxApp::pointer_abandoned` を足す。 `primary_held` は変えない |
| 再生の始まり | 次のどちらか。 (1) 前の判定で再生していなかった。 (2) `toggle_play_pause` が `play` を呼んだ後に再生中だった (印を付ける。 描画と描画の間に止まって、すぐ始めたときを取りこぼさないため) |
| 飛び | 次のどちらか。 (1) `timeline::seek` の印。 開き直しの最中は使わずに取っておき、開き直しが終わってから使う。 最中かどうかは、`Session::is_output_reopening` を足して読む。 (2) 再生位置が前の判定より 1 ms を超えて戻った。 1 ms は、レートの変換の丸めを飛びと数えないため |
| 止まった間の折り返しで、後ろの時刻に見えるとき | 時刻が戻ったかだけで見分けてよい。 描画がループ 1 周の近くまで止まったときだけ起こり、右端から出たときの決まりで、再生位置は必ず表示に入る |
| 自動で止まる瞬間 | 印がなく、ループ再生が前も今もオフなのに時刻が戻ったときは、その描画では動かさず、飛びだけを覚える。 次の描画でまだ再生中なら動かす。 ループ再生がオフなら折り返しはないので、ふつうは止まる瞬間だけに当たる。 再生位置を先に、再生中かを後に読む |
| 誤差 | 表示の中は `-1e-6 <= x <= 表示幅 + 1e-6` (px)。 44100 Hz の 1 フレームは、既定の拡大率で 0.002 px なので、越えた直後を見逃さない |
| 既存のテスト | 期待値を変えるテストが見つかったら、直さずに報告する |
| テストの置き場所 | 決まりの表は `playback_paging.rs` の単体テスト、経路と描画は新しい `app_tests/playback_paging.rs` |

実装タスクは 1 件とする。 判定と配線は、1 つだけでは動きを確かめられないためである。 コミットは、判定、配線、文書で分ける。

## Review Focus

- 描画と描画の間に曲の終わりで止まり、すぐ Space で始めた。 期待: 休んでいても、始めた位置が左端に来る (Step 3・5)。
- ボタンを押したままウィンドウがフォーカスを失い、戻ってきた。 期待: その後もページ送りが続く (Step 5)。
- 出力の開き直しの最中にクリックし、終わるまでに表示が動いた。 期待: 開き直しの後、クリックした時刻が左端に来る (Step 3・5)。
- ジョブの完了などで曲が短くなり、表示開始時刻が縮んだ描画で、端で止まるホイールを回した。 期待: 休まない (Step 5)。
- 範囲選択の再生が自動で止まる瞬間に、再生中のまま位置だけ始めへ戻って見えた。 期待: 表示は動かない (Step 3)。

---

### Task 1: ページ送り

**Files:**
- Create: `crates/vox-app/src/playback_paging.rs`、`crates/vox-app/src/app_tests/playback_paging.rs`
- Modify: `crates/vox-app/src/main.rs` (`mod`)、`timeline.rs`、`app.rs`、`app/menu.rs` (`toggle_play_pause`)、`app_tests.rs` (`mod`)、`crates/vox-core/src/playback.rs`、`crates/vox-core/src/session.rs`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces:**

```rust
// vox-core
impl Session { /// 出力のストリームの開き直しの最中か (受けた操作は、終わってから効く)。
    pub fn is_output_reopening(&self) -> bool }        // Playback: reopen_in_flight > 0

// playback_paging.rs
#[derive(Debug, Clone, Copy)]
pub struct PagingInput {
    pub playhead: Seconds, pub playing: bool, pub looping: bool,
    pub reopening: bool, pub button_down: bool, pub project_len: Seconds,
}
#[derive(Debug, Default)]
pub struct PlaybackPaging { /* 非公開 */ }
impl PlaybackPaging {
    pub fn note_moved_by_hand(&mut self);
    pub fn note_seek(&mut self);
    pub fn note_play_started(&mut self);
    pub fn update(&mut self, viewport: &mut TimeAxis, input: PagingInput);
}
```

`update` の手順。 順序に意味があるので、ここで決める。

1. `width_px <= 0` なら、印も状態も変えずに戻る。
2. 再生していなければ、状態と印をすべて初めの値にして戻る。
3. `started` = 始まりの印を取り出した値、または前の判定で再生していない。 `seeked` = 開き直しの最中でなければ、移動の印を取り出した値 (最中は印を残す)。 `back` = `started` でなく、前の再生位置より 1 ms を超えて戻った。 `unsure` = `back` で、`seeked` でなく、ループ再生が前の判定も今もオフ。 手の操作の印を取り出す。 再生位置とループ再生を覚える。
4. `started` なら休みを解く。 `started`、`seeked`、`back` のどれかなら `jumped` (状態) を真にする。
5. 再生位置が表示の中なら、休みを解き、`jumped` を偽にして戻る。
6. 手の操作の印があり `started` でなければ、休む。
7. 休んでいれば、`jumped` を偽にして戻る。
8. ボタンを押しているか `unsure` なら戻る (`jumped` は残す)。
9. `jumped` なら取り出して、表示開始時刻を再生位置にし、`clamp`。 そうでなく右端から出ていれば、`view_sec` だけ足して `clamp` し、まだ表示の外なら、再生位置にして `clamp`。

- [ ] **Step 1: スタブを作る。** 上の型と、何もしない `update`。 `mod` を足してコンパイルを通す。
- [ ] **Step 2: 判定の単体テストを書く。** 表示幅 1000 px、100 px/秒 (1 画面 10 秒)、曲 60 秒。 動きがない場合も、開始時刻を literal で確かめる。
  - P1: 開始 0、再生中。 10.0 → 0 のまま、10.001 → 10。 開始 5 で 15.0 → 5、15.001 → 15
  - P2: 開始 45 で 55.001 → 50 (残り 5 秒)。 開始 35 で 45.001 → 45 (残り 15 秒)。 曲 10 秒と 9 秒は、どの位置でも 0。 折り返しの先と始まりが 49 → 49、51 → 50
  - P3: 開始 0、9.9 から 20.0 → 10、20.001 → 20.001
  - P4: 印の後、再生位置が中 (5) → 休まず、10.001 で 10。 右の外と左の外 → 動かない
  - P5: 休んだ後、進んで入る、表示が戻る、移動の印で入る、時刻が戻って入る、の後に右端から出ると動く。 飛んだ先が外なら動かず、その後の描画でも動かない
  - P6: 表示幅が 1000 → 800 で、8.0 は動かず、8.001 は 8
  - P7: ループ。 開始 10 で 14 から 2 へ戻る → 2。 2 周目も同じ値。 5 → 3 (どちらも中) は動かない。 ページの境をまたぐ 9.5〜10.5 は、10.001 → 10、9.5 → 9.5、その後は 10.5 まで動かない
  - P9: 始まりが 0 / 10 (中) → 動かない。 開始 20 で 5 (左) → 5、31 (右) → 31。 休んでいても同じ。 始まりの描画に手の印があっても動く。 始まりの印だけ (前の判定も再生中) でも動く。 開き直しの最中に再生位置が止まっていて、休んでいれば、終わった後も休んだまま
  - P10: 再生していなければ動かない。 止まった後に戻った位置が外でも動かない
  - P11・P12: 押している間は動かない。 離すと、始まりか飛びは左端 (15 → 15)、右端から出ただけは 1 画面 (12 → 10)、手の印と停止は動かない。 飛んだ後に中へ戻ってから右端を出て離すと 1 画面。 飛んだ後に手の印で外なら、離しても動かない
  - 移動の印: 開き直しの最中は使わず、終わった描画で、前より後ろの時刻 (12) でも左端 (12) に来る。 使った後に残らない
  - 止まる瞬間: ループ再生がオフで 14 → 2、再生中 → 動かない。 次が停止なら動かない。 次も再生中なら 2。 ループ再生が前だけオンなら、その描画で 2
  - 1 ms: ボタンを押したまま右の外で 0.5 ms 戻る → 離すと 1 画面 (飛びではない)。 2 ms 戻る → 左端
  - 表示幅 0: 動かず、その間に始まった再生は、幅が戻った描画で左端になる
- [ ] **Step 3: RED を確かめてから `update` を実装する。** コミット `feat: 再生中のページ送りの判定を加える (#423)`。
- [ ] **Step 4: 画面のテストを書く (`app_tests/playback_paging.rs`)。** 既存の `Fixture::with_audio`、`FakeOutput::callback`、`loop_range.rs`・`loop_from_selection.rs` の補助を使う。 再生中は `run_steps` で進める。 表示幅は `calibrate` などで literal の値にそろえる。
  - P1・P11: 右端を越えた描画のうちに、時間ルーラー・レーン・ボーカル編集の再生位置の線が同じ x (新しい表示の値) に描かれる
  - P4: Shift+ホイール、横ホイール、Ctrl+ホイール (タイムラインの上とボーカル編集の上)、つまみ、溝、3 つのボタン、「表示」メニューの 3 項目のそれぞれで休む。 拡大率だけが変わる場合 (開始 0 のまま拡大) を含む。 再生位置が見えていれば休まない
  - P5: 見えている所のクリックと中クリックで再開する
  - P6: ウィンドウの幅、トラック一覧と右ペインの幅と表示の切り替え、曲の長さの変化、端で止まったホイールとつまみでは休まない。 幅が減って右端を越えると 1 画面動く
  - P7: 1 画面より長いループを 2 周。 P8: 「先頭へ」で曲の頭が外なら 0、中なら動かない
  - P9: 停止からの再生、一時停止からの再開、範囲選択の再生、曲の終わりからの再生。 再生中のバッファの変更で、休みが続く。 描画の間に終わりで止まり、Space で始めたとき
  - P10: 停止、曲の終わり、選択範囲の終わりでの停止、停止中の「先頭へ」、ループ範囲の設定
  - P11: 音符、スライダー、パネルの境界、スクロールバー、何もない所を、左・中・右のボタンで押している間 (押す前、押した直後、3 px、4 px、離した描画)。 右端を越えた後のクリックと中クリックは、押した所の時刻へ移る。 フォーカスを失った描画で動き、戻った後も続く
  - P12: 押している間の Space での開始と停止
  - 開き直しの最中のクリック (`block_reopen` と同じ作り方)
  - P13: ページ送りの前後で、版、`can_undo`、未保存の印が同じ。 ページ送りのある場面とない場面 (拡大率だけが違う) の出力のサンプルが同じ
  - P14: 既存のメニュー・ツールバー・ショートカットの一覧のテストが、変更なしで通ることで確かめる (新しいテストは足さない)
- [ ] **Step 5: RED を確かめてから配線する。** RED にならないもの (「動かない」ことの確認) は、配線の後に変異で確かめる。
  - `TimelineState::move_view_by_hand(&mut self, project_len: Seconds, change: impl FnOnce(&mut TimeAxis))` を作り、`apply_zoom`、`scroll_time_by_notches`、`zoom_by_wheel`、`ScrollbarTool` の `drag_thumb` と `click_groove` をこれに通す。 動く量は変えない
  - `timeline::seek` で `note_seek`、`toggle_play_pause` で `play` の後に `is_playing` なら `note_play_started`
  - `app.rs` の `draw` の、終了の待ちの分岐より前で `pointer_abandoned` を更新する (イベントを届いた順に見て、`WindowFocused(false)` で真、どのボタンでも押したら偽)
  - `show_central` の `show_zoom_buttons` の直後で `update` を呼ぶ。 再生位置は、`draw` で読んだ `self.timeline.playhead` を使う。 再生中かは、その後に読む
  - 全テストを通し、コミット `feat: 再生中に再生位置が表示の外へ出たら、表示をページ送りする (#423)`
- [ ] **Step 6: 文書を直す (P15)。** `docs/spec.md` の `## 波形とタイムライン` に合意要件 1〜6 と、手の操作に数えるものを利用者の言葉で足す (再生の決まりは変えない)。 `docs/tech-spec.md` の横軸とスクロールの項目の近くに、判定の場所、状態、印、`pointer_abandoned`、止まる瞬間の扱いを足す。 `docs/glossary.md` の再生位置の近くに「ページ送り」と「休む」を足し、「先読み」の「ページ」と別のものだと書く。 コミット `docs: 再生中のページ送りを文書に書く (#423)`。
