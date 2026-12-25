# 選択範囲からのループ再生 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ループ再生をオンにしたときと、オンの間に範囲を選んだときに、選択範囲をループ範囲にする (Issue #391)。

**Architecture:** 範囲選択をループ範囲へ反映して消す関数を vox-app の `timeline.rs` に 1 つ置き、`run_toolbar_command` の `SetLoop(true)` と、`apply_timeline_edit` の `Select` の 2 つが呼ぶ。 出力の開き直しの最中のオン・オフは、vox-core に足す `Session::loop_requested` で読む。

**Tech Stack:** Rust (vox-core、vox-app)。 依存は増やさない。

**Spec:** `docs/superpowers/specs/2026-12-25-f181-loop-from-selection.md` (検証項目 P1〜P11)。 design doc は `docs/superpowers/specs/2026-12-25-loop-from-selection-design.md`。

## Global Constraints

- ループ範囲にできる条件は今の `Session::loop_selection` の判定のまま (曲の終わりで切った長さが 0.1 秒以上。 ちょうどを含む)。 画面側で判定を書き直さない
- 短すぎるときは、範囲選択だけを消し、ループ範囲・再生・再生位置に触れない。 知らせや確認は出さない
- 今ある `Session` の関数の意味は変えない。 vox-engine は変えない
- 「選択範囲をループ範囲にする」(`ToolbarCommand::LoopSelection`) の動きと選べる条件は変えない。 できないときに範囲選択を消さないことも含む
- `SetLoop(false)` は範囲選択に触れない
- ループ範囲とオン・オフを、履歴・プロジェクト・アプリの設定に入れない
- 既存のテストの期待値の変更は、f180 のテスト (`app_tests/selection_band.rs`) の、ループ再生がオンで離した後の部分に限る
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 識別子は英語、コメントと文書は日本語。 秘密情報・個人のパス・曲名をコミットしない。 コミットは `<種別>: <日本語の要約>`。 素の `git stash` を使わない

## 計画で決めたこと

`## 実装計画で決めること` への答え。 選択肢と理由は `docs/thoughts/2026-12-25-f181-plan-decisions.md` に書く。

- **反映の共有と置き場所**: `crates/vox-app/src/timeline.rs` の `pub fn loop_time_selection(session: &mut Session, time_selection: &mut Option<TimeSelection>) -> bool`。 `session.loop_selection()` を呼び、結果によらず範囲選択を画面と `Session` の両方から消し、その結果を返す。 `false` のとき、オンにするのは `SetLoop` 側の仕事
- **開き直しの最中のオン・オフ**: vox-core に `Session::loop_requested(&self) -> bool` を足す (本体は `Playback::loop_requested`)。 溜めた操作 `held` の最後の `HeldOp::SetLoop` の値、なければ `shadow.looping`。 `loop_selection` も `SetLoop(true)` を溜めるので、別の扱いは要らない。 `is_looping` と、それを読むボタンの表示は変えない
- **f180 との組み込み**: 新しく選ぶドラッグも端のドラッグも `apply_timeline_edit` の `TimelineEdit::Select` を通るので、そこだけで反映する。 `SelectionDrag` は変えない
- **テストの置き場所**: 画面は新しい `crates/vox-app/src/app_tests/loop_from_selection.rs`、`loop_requested` は `crates/vox-core/src/loop_range_tests.rs`

## Review Focus

- 開き直しの最中に「選択範囲をループ範囲にする」でオンにしてから、別の範囲を選ぶ: 後の範囲を繰り返し、範囲選択は残らない
- 開き直しの最中にオン・オフを何度も変えてから選ぶ: 最後の操作に従う
- 新しく選ぶドラッグの途中でループ再生をオンにして離す: 離した時点のオンに従い、ループ範囲になる
- 端のドラッグの途中でループ再生をオンにする: その時点の範囲選択がループ範囲になり、離しても何も変わらない
- 終わりが曲の終わりより後ろの範囲を、オンの間に選ぶ: 曲の終わりで切ったループ範囲になる

---

### Task 1: 選択範囲をループ範囲へ反映する

**Files:**
- Modify: `crates/vox-core/src/playback.rs`、`crates/vox-core/src/session.rs`、`crates/vox-app/src/timeline.rs`、`crates/vox-app/src/app.rs`
- Test: `crates/vox-core/src/loop_range_tests.rs`、Create `crates/vox-app/src/app_tests/loop_from_selection.rs` (`app_tests.rs` に `mod` を足す)、Modify `crates/vox-app/src/app_tests/selection_band.rs`
- Docs: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md`

**Interfaces:** 上の「計画で決めたこと」の 2 つの関数。

画面のテストの前提: `loop_fixture` は 100 px/秒・20 秒、`one_second_fixture` は 1 秒、`with_audio` + `load_numbered` は 48000 Hz・1 秒で、フレーム i の値が (i + 1) / 65536。 音の期待値はこの式で求めた literal で書く。 再生中は `press`・`drag_ruler`・`choose_menu_item_stepping`・`settle` を使う (`harness.run()` は止まらない)。 範囲選択・ループ範囲の確認には既存の補助 (`assert_selection`、`assert_loop_range`、`assert_loop_drawn` など) を、必要なら `pub(super)` にして使う。

#### コミット 1: `loop_requested`

- [ ] **Step 1: 失敗するテストを `loop_range_tests.rs` に書く** (`fake.block_opens`・`wait_until_open_blocked`・`release_opens` は `l11_...` と同じ形)
  - 開き直しでないとき、`set_loop(true)`・`set_loop(false)` の後に `loop_requested()` が `true`・`false`
  - 開き直しの最中: オフから `set_loop(true)` で `loop_requested()` は `true`、`is_looping()` は `false` のまま。 続けて `set_loop(false)` で `false`。 続けて `loop_selection()` で `true`。 開き直しの後は、どちらも `true`
  - 開き直しの前からオンで、最中に何もしなければ `true`、`set_loop(false)` で `false`
- [ ] **Step 2: `false` を返すスタブで失敗を確かめ、実装して通す**
- [ ] **Step 3: コミット** — `feat: 開き直しの最中も、直前の操作で決まったループ再生のオン・オフを読めるようにする (#391)`

#### コミット 2: 2 つの入口

- [ ] **Step 1: `app_tests/loop_from_selection.rs` に失敗するテストを書く** (名前の頭に `p1_` などを付ける)
  - P1: 範囲 (2.0, 5.0) を選び、ツールバーの「ループ再生」とメニューの「ループ再生」のそれぞれでオンにする。 前のループ範囲なしと (7.0, 9.0) の両方で、ループ範囲が (2.0, 5.0)、範囲選択なし (画面と、`can_loop_selection()` が偽)、`is_looping()` が真、帯が x 200〜500 にオンの濃さで出る
  - P2・P5 の再生していないとき: 停止中と、一時停止中 (0.9 秒の位置) のそれぞれで、範囲 (0.25, 0.5) を、選んでからオンにする場合と、オンの間に選ぶ場合。 再生位置がフレーム 12000、再生は始まらない。 続けて再生した最初の値がフレーム 12000
  - P2・P5 の再生中: 同じ 2 つの場合で、位置がフレーム 23999 (範囲の終わりの直前) なら次の値は 12000 のフレームへ折り返し、24000 (ちょうど終わり) なら曲の終わり (47999) まで途切れず進んで 12000 へ折り返す。 どちらも再生は止まらない
  - P2 の選択範囲の再生中: ループオフで範囲 (0.25, 0.5) を再生し、途中でオンにしても、値が 1 フレームずつ続き、23999 の次に 12000 へ折り返す
  - P3: 範囲選択なしで、ループ範囲なしと (0.2, 0.8) のそれぞれでオンにする。 ループ範囲と再生位置が変わらず、前者は 47999 の次に 0、後者は 38399 の次に 9600
  - P4・P6: 1 秒の曲で、ループ範囲 (0.2, 0.8)・再生位置 0.3 秒を置き、範囲 x 90〜200 (切った長さがちょうど 0.1 秒) は (0.9, 1.0) になる。 91〜200、50〜59、150〜200 はループ範囲も再生位置も変わらず、範囲選択が消え、オンである。 50〜60 は (0.5, 0.6) になる。 選んでからオンにする場合 (P4) と、オンの間に選ぶ場合 (P6) の両方。 知らせの表示が操作の前後で変わらない
  - P4: トラックがないとき、範囲を選んでオンにすると、オンになり範囲選択が消え、ループ範囲はない。 選択範囲 (0.25, 0.3) の再生中にオンにすると、範囲選択が消えても 14399 の次に 12000 へ折り返して繰り返す
  - P6: オンの間に、押した位置へ戻して離すドラッグ (始めと終わりが同じ) は、ループ範囲 (1.0, 3.0) を変えず、範囲選択も残さない
  - P5: オンでループ範囲 (1.0, 3.0) のとき、x 500 で押して 700 へ動かす間はループ範囲が (1.0, 3.0)、離すと (5.0, 7.0) で、範囲選択なし
  - P7: オンでループ範囲 (1.0, 3.0) のとき、x 105 (端から 5 px ちょうど) からのドラッグは端だけを動かし、106 からと、帯の中の 150〜250 のドラッグは、その範囲がループ範囲になる。 フォーカスを失って取りやめると、ループ範囲が変わらず範囲選択もない
  - P7 の開き直し: `block_opens` と `set_buffer_size` で開き直しを止める。 最中に「ループ再生」を押してから範囲を選ぶと範囲選択が残らず、放した後にその範囲を繰り返す。 前からオンで最中にオフにしてから選ぶと、範囲選択が残り、ループ範囲は変わらない
  - P8: オンからオフにすると、帯がオフの濃さで残る。 オフの間に範囲を選ぶと残り、オフのままループ範囲も変わらない。 再生すると範囲の終わりで止まり、位置が範囲の始めに戻る。 「選択範囲をループ範囲にする」を選べ、選ぶとループ範囲になる
  - P9: オンでループ範囲 (1.0, 3.0) のとき、x 200 と x 600 のクリックは、再生位置だけを 2.0・6.0 秒へ移す。 「ループ範囲を消す」で消える
  - P10: P1 と P5 の操作の前後で、`history_len()`・`is_dirty()`・`can_undo()` が同じ。 履歴に 1 件ある状態で「元に戻す」「やり直す」をしても、ループ範囲とオンが変わらない
  - Review Focus の 5 件
- [ ] **Step 2: スタブで失敗を確かめ、`loop_time_selection` を実装して 2 か所から呼ぶ**。 `SetLoop(true)` は、反映が `false` なら `set_loop(true)` を呼ぶ。 `apply_timeline_edit` の `Select` は、今の代入の後に `session.loop_requested()` が真なら反映する。 `LoopSelection` の枝は変えない
- [ ] **Step 3: `selection_band.rs` の、オンで離した後の期待を直す**。 オンでは、離した範囲がループ範囲になり、範囲選択が残らない。 ドラッグの途中の表示とオフの期待は変えない
- [ ] **Step 4: 通ることを確かめてコミット** — `feat: ループ再生をオンにすると選択範囲がループ範囲になるようにする (#391)`

#### コミット 3: 文書 (P11)

- [ ] **Step 1:** feature doc の `### 文書` に挙げた箇所をすべて直す (f180 はマージ済みなので、`docs/spec.md` の `## 波形とタイムライン` の範囲選択の項目と、`docs/glossary.md` の範囲選択の行も。 `loop_requested` を `docs/tech-spec.md` の「`Session` の口」と `docs/glossary.md` のループ再生に)。 行番号はずれているので、項目の名前で探す。 README はループ範囲の決め方だけを直す。 `docs/superpowers/specs/` は直さない
- [ ] **Step 2: コミット** — `docs: ループ再生をオンにしたときの選択範囲の扱いを反映する (#391)`

#### 仕上げ

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す
