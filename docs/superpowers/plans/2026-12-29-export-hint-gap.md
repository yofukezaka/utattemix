# 書き出しの画面の説明を間の空きでも出す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 書き出しの画面で、名前の左端から選ぶ欄の右端まで、間の空きを含むどこにポインターを置いても、その行の同じ説明を出す。

**Architecture:** 名前と選ぶ欄を置く `labeled_combo` が返す応答に、行の全体を占める入れ物 (`ui.horizontal` の応答) を合わせる。 説明は今と同じく、合わせた 1 つの応答に付くので、1 つだけ出る。 新しい部品は置かない。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f218](../specs/2026-12-29-f218-export-hint-gap.md)、[design doc](../specs/2026-12-29-slider-followups-design.md) の `### 書き出しの画面の説明`、[Issue #478](https://github.com/yofukezaka/utattemix/issues/478)

## Global Constraints

- 説明の文言、出す条件 (`範囲` は出さない、`サンプルレート` と `ビット深度` はいつも、`チャンネル` は `モノラル` のときだけ)、行の配置と大きさ、読み上げの名前は変えない
- 「オーディオ設定」の画面の見た目と動きは変えない
- 行の範囲の外側の説明の出方は変えない (選ぶ欄のすぐ外 5 px 以内で出ることがあるのも、今のまま)
- 空きは押せず、Tab で止まらず、読み上げの部品としても増えない
- 依存ライブラリは変えない。 テストのためだけの本番コードの変更はしない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 行の全体の重なりの受け取り方: `ui.horizontal(...)` が返す入れ物の応答を、名前と欄の応答に `union` する。 識別子は選ぶ欄のもの (今と同じ) を残すので、名前・空き・欄の間を動かしても同じ 1 つの説明が続く。 入れ物は egui がすでに置いているもので、`Sense::hover()` だけを持ち、押しも Tab も読み上げも増えない
- この方法で H1〜H5 のどれかが満たせないと分かったとき (たとえば別の部品が近くて入れ物が重なった扱いにならない) は、行の範囲に `ui.interact(rect, id, Sense::hover())` を置く方法に替えてよい。 替えた理由と、読み上げの部品が増えないことを報告に書く
- 各検証項目の具体値: 下の Step 1 のとおり

## Review Focus

1. 選ぶ欄の一覧を開いたまま、名前と欄の間の空きに置く: 一覧の説明と二重に出ない
2. ウィンドウを、下にほかの部品がある位置に置く: 空きの説明は、手前の書き出しの画面の分だけが出る
3. 空きから行の外へ出て隣の行の空きへ入る: 前の行の説明が残らず、隣の行の説明になる
4. `チャンネル` を `モノラル` から `ステレオ` に変えた後: 空きに置いても何も出ない

---

### Task 1: 行の全体で同じ説明を出す

**Files:**
- Modify: `crates/vox-app/src/labeled_combo.rs`
- Modify: `crates/vox-app/src/export_window.rs` (コメントが「名前と欄」だけを指す所)
- Test: `crates/vox-app/src/app_tests/export_hints.rs`
- Modify: `docs/spec.md` の「書き出し」の「設定」と「チャンネル」の項目、`docs/design-system.md` の「名前とプルダウンの行」の項目

- [ ] **Step 1: 失敗するテストを書く**

位置は、画面に出た名前と選ぶ欄の矩形から求める。 部品の幅を決め打ちにしない。 行の上端と下端は、高い方である選ぶ欄の上端と下端とする。

`h1_the_whole_row_shows_the_same_hint`: `サンプルレート`・`ビット深度`・`モノラル` を選んだ `チャンネル` の 3 行のそれぞれで、次のどこに置いても、その行の説明の 1 行だけが出る。

- 名前の文字の中央、名前の左端の 1 px 内側、名前の文字のすぐ上と下 (行の上端と下端の 1 px 内側)
- 名前の列の中で、文字の右に残る空き (名前がいちばん長い `サンプルレート` の行にはないので、残りの 2 行)
- 名前の列と選ぶ欄の間の中央
- 選ぶ欄の中央、右端の 1 px 内側

`h1_the_hint_stays_as_before_outside_the_row`: 外側では、変える前のコードで出た結果と同じになる。 変える前のコードで先に実行し、その結果を literal の期待値にする。

- 名前の左端の 1 px 外、行の上端と下端の 1 px 外 (名前の位置の横) では出ない
- 選ぶ欄の右端の 1 px 外と、5 px より外

`h2_moving_along_the_row_never_loses_the_hint`: 名前の左端から選ぶ欄の右端まで、4 px ずつ動かして止め、どの位置でも説明が 1 つ出る。

`h3_rows_without_a_hint_stay_silent_in_the_gap`: `範囲` の行と、`ステレオ` を選んだ `チャンネル` の行の空きでは、何も出ない。 `モノラル` に変えると出て、`ステレオ` に戻すと出ない。 「オーディオ設定」の 3 行の空きでも何も出ない。

`h4_...`: 確認の画面が出ている間と、閉じる処理の間は、空きでも出ない。 既存の J20 の場面を使う。 選ぶ欄の一覧を開いている間に、名前・空き・一覧の項目に置いたときの出方は、名前と項目については変える前と同じで、空きは名前と同じである。

`h5_the_gap_is_not_a_part`: 空きをクリックしても、選んだ値も、開いている一覧も、フォーカスも変わらない。 Tab で止まる部品の列と、読み上げの部品の (役割, 名前) の列が、変える前に記録した literal と同じである。

H6 (配置) は、既存の `dialog_rows.rs` の D1〜D3 が期待値を変えずに通ることで確かめる。

- [ ] **Step 2: 落ちることを確かめる**

Run: `cargo test -p vox-app export_hints`
Expected: `h1_the_whole_row_...`、`h2_...`、`h3_...` の `モノラル` の空きが、説明が出ないことで失敗する。 ほかは変える前から通ってよい

- [ ] **Step 3: `labeled_combo` の応答に、行の入れ物を合わせる**

入れ物を合わせる理由 (名前と欄の間の空きと、名前の文字の上下でも同じ説明を出す) をコメントに書く。 モジュールと関数の説明の「名前と欄を合わせた応答」も直す。

- [ ] **Step 4: テストが通ることを確かめる**

Run: `cargo test -p vox-app export_hints`、`cargo test -p vox-app dialog_rows`
Expected: すべて PASS。 部品の幅に関わるので、Yu Gothic でも通ることを確かめる

- [ ] **Step 5: 文書を直す**

- `docs/spec.md`: サンプルレートとビット深度の説明は「名前と選ぶ欄のどちらに重ねても出し」とある所を、名前の左端から選ぶ欄の右端まで、間の空きでも出すことに直す。 `モノラル` を選んでいるときの「名前と欄には」も、同じ範囲に直す
- `docs/design-system.md`: 行にホバーの説明を付けるときは、名前から選ぶ欄まで、間の空きも含めて出すことを足す

- [ ] **Step 6: 全体の検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて成功

コミット: `fix: 書き出しの画面で、名前と欄の間でも説明を出す (f218)`
