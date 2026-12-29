# スライダーのまわりの使われない値と重複をなくす Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** スライダーの位置と、吹き出しの対象を、それぞれ 1 か所で決めるようにする。 アプリの動きは変えない。

**Architecture:** 使われない戻り値をなくす。 揺れとふらつきの位置は、見えている部分に切った 1 つの値だけを渡し、見えているかどうかはその値から求める。 吹き出しの対象かどうかの比較は、`slider_focus.rs` の 1 つの関数にまとめる。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f219](../specs/2026-12-29-f219-slider-cleanup.md)、[design doc](../specs/2026-12-29-slider-followups-design.md) の `### 整理の方針`・`### 変えないもの`、[Issue #479](https://github.com/yofukezaka/utattemix/issues/479)

## Global Constraints

- アプリの動きは変えない。 値の決まり方、枠、「元に戻す」の回数、吹き出しの出る条件と消える条件も同じである
- 揺れとふらつきの「置いたが、全部が見えない」と「置いていない」の区別を残す
- 既存のテストの期待値は変えない。 読む所を変えてよいのは、`InspectorState::press` の戻り値を読んでいたテストだけである
- 下の一覧にない重複は直さない。 見つけたら報告に書く (別の Issue にする)
- テストの期待値は literal で書く。 境界を持つ振る舞いは境界の両側で確かめる。 依存ライブラリは変えない
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 対象の箇所 (f214・f215 のマージ後の main で洗い直した): feature doc の表の 3 件がそのまま残っている
  1. `inspector.rs` の `InspectorState::press`。 本番の呼び出しは `app/input.rs` の 1 か所で、戻り値を読まない
  2. `note_section.rs` の `ScaleSliders` (`modulation`・`drift`・`drawn`) と、`guide.rs` の `GuideOutput` の `modulation_slider`・`drawn_modulation_slider`。 受け取るのは `app.rs` の右ペインの描画の 2 か所
  3. `app.rs` の `show_track_volume_text` と、`app/slider_focus.rs` の `focus_slider_by_press`。 どちらも `KeyedSlider::Volume { track, place: SliderPlace::TrackList }` を組み立てて比べる
- 名前・型・置き場所:
  - `ScaleSliders { pub modulation: SliderLayout, pub drift: SliderLayout }`。 どちらも欄の見えている部分に切ってあり、全部が隠れていれば正の面積を持たない。 `note_section::show` を呼ばない描画のために今 `Default` が要るなら、受け取る側を `Option<ScaleSliders>` にする
  - `GuideOutput::modulation_slider: Option<ScaleSliderLayout>`。 ① を開いていれば、全部が隠れていても `Some`。 `drawn_modulation_slider` はなくす
  - `SliderLayout::visible(self) -> Option<Self>` を `slider.rs` に置く。 正の面積を持てばその値、持たなければ `None`。 `note_section::visible_part` は、ほかに使う所がなくなれば消す
  - 吹き出しの対象: `slider_focus.rs` に `fn drop_track_volume_key_unless_on(&mut self, slider: Option<ShownSlider>)` を置く。 ← / → で出した吹き出し (`track_volume_key`) があり、`slider` がそのトラックの一覧の音量でなければ、吹き出しを捨てる。 2 か所はこれを呼ぶ
- `Layout::modulation_slider`・`drift_slider`: 残す。 押しの判定と多くの既存のテストが読むためである。 `app.rs` が、まとめた 1 つの値から `SliderLayout::visible` で求めて入れる。 全部が隠れたときに `None` になることは変わらない
- 直すテスト: `inspector.rs` の `only_a_press_on_a_list_volume_slider_is_a_pressed_track_volume` だけ

## Review Focus

1. 「音符」の欄が低い窓で切れて、ふらつきだけが全部隠れている: 押しても値が動かず、Tab で移ると枠が残る
2. ガイドを ① 以外の段階に変える: 揺れのスライダーは「置いていない」になり、枠が外れる
3. 「詳細」の音量に枠があるときの → : 一覧の吹き出しは出ない
4. 吹き出しが出ている間に、別の行の音量のスライダーを押す: 前の行の吹き出しがその場で消える

---

### Task 1: 使われない戻り値と 2 か所の重複をなくす

**Files:**
- Modify: `crates/vox-app/src/inspector.rs`、`note_section.rs`、`guide.rs`、`slider.rs`、`app.rs`、`app/slider_focus.rs`、`app/input.rs` (コメントが変わる所)
- Test: `inspector.rs` の上のテスト、`app_tests/` の `slider_focus.rs`・`track_row.rs`・`guide_manual_step.rs` (足りないものだけ足す)
- Modify: `docs/tech-spec.md`・`docs/glossary.md` の、名前か戻り値が変わった所だけ

- [ ] **Step 1: 今の動きを守るテストをそろえる**

動きを変えない整理なので、先に、変える前のコードで通るテストをそろえる。 次の各項目を確かめる既存のテストを探し、対応を報告の表に書く。 ないものだけを足す。

| 項目 | 確かめること |
| --- | --- |
| L1 | 「詳細」の音量の押しは、押した状態になるが、一覧の音量の押しとして扱われない。 一覧の音量の押しは扱われる。 どちらでもない所の押しは、押した状態にならない |
| L2 | 揺れとふらつきのそれぞれで、全部が隠れたスライダーへ Tab で移ると枠が残る。 見えていたものがスクロールか欄の切れで全部隠れると枠が外れる。 全部が隠れたスライダーがあった所を押しても、値も枠も変わらない。 少しでも見えていれば押せる (「詳細」とガイドの ①-4) |
| L3 | ← / → で出た吹き出しは、一覧の同じトラックの音量に枠がある間だけ出る。 「詳細」の同じトラックの音量、別の行の音量、スライダー以外を押すと、その場で消える |

- [ ] **Step 2: `InspectorState::press` の戻り値をなくす**

`pub fn press(&mut self, pos: Pos2, targets: &[SliderTarget], session: &mut Session)`。 `only_a_press_on_a_list_volume_slider_is_a_pressed_track_volume` は、戻り値の代わりに、押した後の状態 (`slider` の道具の状態と対象のトラック) で、どのスライダーを押したかを確かめる。 確かめる 3 つの位置は減らさない。

Run: `cargo test -p vox-app only_a_press_on_a_list_volume_slider`
Expected: PASS。 `arm` を呼ばない変異で失敗する

- [ ] **Step 3: 揺れとふらつきの位置を 1 つの値にする**

上の `ScaleSliders`、`GuideOutput::modulation_slider`、`SliderLayout::visible` のとおりにする。

Run: `cargo test -p vox-app slider_focus`、`cargo test -p vox-app guide_manual_step`、`cargo test -p vox-app scale_slider`
Expected: PASS。 `visible` がいつも `Some` を返す変異で、L2 の押しのテストが失敗する

- [ ] **Step 4: 吹き出しの対象の比較を 1 か所にする**

`drop_track_volume_key_unless_on` を置き、2 か所から呼ぶ。 時間が過ぎたら捨てる判定は、`show_track_volume_text` に残す。

Run: `cargo test -p vox-app track_row`
Expected: PASS。 比較でトラックを見ない変異と、「詳細」か一覧かを見ない変異のそれぞれで、L3 のテストが失敗する

- [ ] **Step 5: 文書を直す**

`docs/tech-spec.md` と `docs/glossary.md` で、`ScaleSliders`・`drawn`・`modulation_slider`・`drawn_modulation_slider`・`visible_part`・`InspectorState::press`・`track_volume_key` を検索し、名前か戻り値が変わった所だけを直す。

- [ ] **Step 6: 全体の検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて成功

コミット: `refactor: スライダーの使われない戻り値と、位置と吹き出しの判定の重複をなくす (f219)`
