# ダイアログの名前とプルダウンの並べ方 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** オーディオ設定と書き出しのウィンドウで、名前を左、プルダウンを右に置き、プルダウンの左端をそろえる。

**Architecture:** 名前とプルダウンを別の部品にした 1 行を描く共有の関数を作り、2 つのウィンドウで使う。 名前の列の幅は、そのウィンドウの名前の文字の幅の最大から求める。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f213](../specs/2026-12-29-f213-dialog-label-order.md)、[design doc](../specs/2026-12-29-guide-slider-dialog-polish-design.md) の `### ダイアログの並べ方`、[Issue #463](https://github.com/yofukezaka/utattemix/issues/463)

## Global Constraints

- 行と順は、オーディオ設定が `出力デバイス`、`サンプルレート`、`バッファサイズ`、書き出しが `範囲`、`サンプルレート`、`ビット深度`、`チャンネル`。 名前の列の幅はウィンドウごとに最も長い名前に合わせ、2 つのウィンドウの間ではそろえない
- プルダウンの幅は 280 px のまま。 行の間、書き出しの中身の幅 (480 px)、ウィンドウの大きさ (書き出し)、ディザのチェックボックス、注意の文、ボタンの位置は変えない
- 名前に重ねても、今と同じ説明が出る (サンプルレートとビット深度はいつも、チャンネルは `モノラル` のときだけ)。 確認の画面が出ている間と、閉じる処理の途中は出さない
- プルダウンの読み上げの名前は、今のまま (`Response::labelled_by` で結び付ける)
- 選べる項目、既定値、文言、キャッシュ設定、「テンポと拍子」のウィンドウ、保存形式、依存ライブラリは変えない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 名前の列の幅: 文字の幅から求める (`Grid` の 2 列は、前の描画の幅を使うので開いた最初の描画でずれ、書き出しの縦の並びも変わる)。 名前とプルダウンの間は、行の標準の間 (`ui.spacing().item_spacing.x`)
- 共有: する。 `crates/vox-app/src/labeled_combo.rs` に行の関数を置く。 オーディオ設定の 1 列の `Grid` は、行の間が変わらないならやめてよい
- 直すテストと具体値は Task 1 のとおり

## Review Focus

1. 開いた最初の描画でプルダウンの左端がずれる: 最初の描画の位置で確かめる
2. 名前とプルダウンの間の空きに重ねたときや、名前を無効にしたときの説明: 確認の画面が出ている間は出ない (D-4)

---

### Task 1: 行の並べ方と文書

**Files:**
- Create: `crates/vox-app/src/labeled_combo.rs`
- Modify: `crates/vox-app/src/audio_settings_window.rs`、`export_window.rs`、モジュールの宣言、`docs/spec.md` (`## 設定画面` の 192 行の付近と 797 行)、`docs/design-system.md` (`### 別ウィンドウ`)
- Test: `crates/vox-app/src/app_tests/` の `audio.rs`、`export.rs`、`export_hints.rs`、`rhea_windows.rs` ほか、失敗したもの

**Interfaces:**
- Produces:
  - `pub(crate) fn label_column_width(ui: &egui::Ui, labels: &[&str]) -> f32`: 本文の書体で最も広い名前の幅
  - `pub(crate) fn labeled_combo(ui: &mut egui::Ui, label: &str, label_width: f32, combo: egui::ComboBox, add_items: impl FnOnce(&mut egui::Ui)) -> egui::Response`: 名前 (左寄せ、行の縦の中央) とプルダウンを 1 行に置き、`labelled_by` で結び付け、名前とプルダウンの応答を合わせて (`Response::union`) 返す。 呼び出し側は、これに今と同じホバーを付ける。 `ComboBox` は `ComboBox::from_id_salt` で作る

- [ ] **Step 1: 失敗するテストを書く**
  - D-1、D-2: 2 つのウィンドウのすべての行で、名前の右端がプルダウンの左端以下。 名前とプルダウンの縦の中心の差が 1 px 以下。 プルダウンの左端の差は 0.5 px 以下で、最も長い名前とプルダウンの間が正。 行の順は上から Global Constraints のとおり。 開いた最初の描画で確かめる
  - D-3: プルダウンの幅が 280 px (今のテストの測り方と同じ)。 書き出しのウィンドウの大きさ、ディザのチェックボックス、注意の文、ボタンの位置が、直す前の main で測った値 (literal) と同じ。 各行の右端が中身の幅 480 px に収まる
  - D-4: 名前とプルダウンのそれぞれに重ねて、サンプルレートとビット深度の説明が出る。 チャンネルは `ステレオ` で出ず、`モノラル` で出る。 確認の画面が出ている間と、閉じる処理の途中は出ない
  - D-5: 読み上げの名前 (`出力デバイス`、`サンプルレート`、`バッファサイズ`、`範囲`、`ビット深度`、`チャンネル`) で `ComboBox` の部品を 1 つずつ取れる。 書き出しのウィンドウが押せない間、名前もプルダウンも無効の薄さで描かれる
- [ ] **Step 2: 実装する**
- [ ] **Step 3: 名前がプルダウンの右にある前提のテストを直す**
- [ ] **Step 4: 文書を直す** — `docs/spec.md` の 2 か所に「名前を左、選ぶ欄を右に置き、選ぶ欄の左端をそろえる」こと、`docs/design-system.md` の `### 別ウィンドウ` に行の並べ方と左端のそろえ方を書く。 説明のホバーの記述は変えない
- [ ] **Step 5: 検査とコミット** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る。 `feat: オーディオ設定と書き出しの画面で、名前を選ぶ欄の左に置く (f213)`
