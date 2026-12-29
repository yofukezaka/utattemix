# 補正と説明のテストの足りない確認と重複を直す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「しない」の補正と画面の説明のテストに足りない確認を足し、同じ準備と確認の重複をまとめる。 本番のコードは変えない。

**Architecture:** テストだけを変える。 足した確認は、対応する本番のコードをわざと変えると失敗することで、効いていることを確かめる。

**Tech Stack:** Rust、egui_kittest

**Spec:** [f220](../specs/2026-12-29-f220-correction-test-gaps.md)、[design doc](../specs/2026-12-29-slider-followups-design.md) の `### 整理の方針`、[Issue #480](https://github.com/yofukezaka/utattemix/issues/480)

## Global Constraints

- 本番のコードを変えない。 足した確認で不具合が見つかったら、直さずに報告する (別の Issue にする)
- 既存のテストの期待値と、確かめている組み合わせを減らさない。 テストの名前から、どの feature の検証項目かをたどれるようにする
- 下の 6 件のほかのテストは整理しない
- 期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 対象の箇所 (f214 のマージ後の main で洗い直した): feature doc の 2 つの表の 6 件がそのまま残っている。 `guide_correction_text.rs` の先頭の説明には、f203 と f211 の項目だけがあり、f210 の G5 がない
- まとめた準備と確認の、名前と置き場所:
  - 知らせを 3 つ出す準備: `guide_correction_text.rs` の `impl Fixture` に `raise_three_notices(&mut self)`。 記録の `reanalyzed` を真にし、キーを `MusicalKey::new(2, KeyMode::Major)` にし、BPM を 100 にする。 `j12_the_three_notices_are_small` と `g5_the_fix_of_a_track_and_the_notices_fit_without_overlap_when_narrow` が使う。 知らせを 2 つ出す `j12_the_result_the_fix_and_the_notices_are_all_small` は、テンポがない場面なので、そのままにする
  - 文が省かれずに折り返すことの確認: 同じファイルに `assert_in_full(fixture, sentence, wraps) -> Rect` を切り出し、`j12_the_long_small_result_wraps_in_the_narrowest_side_pane` と `assert_in_full_without_overlap` が使う。 返す矩形は、重ならないことの確認に使う
  - 8 分の線から外れた音符 1 つの準備: `timing_correction.rs` の `off_line_scene` を `pub(super)` にして残し、`correction_off.rs` の `off_line` を消す
- 本番のコードをわざと変える箇所: 下の各 Step に書く。 1 つずつ変え、失敗を確かめてから戻す
- 2 つの書体でテストを通す手順: 通常の実行 (Noto Sans JP) に加えて、ビルド済みの vox-app のテストの実行ファイルを、`WINDIR` を Yu Gothic の書体だけを入れた一時フォルダに向けて実行する (共通の指示の「書体の注意」のとおり)
- 各検証項目の具体値: 下の各 Step のとおり

## Review Focus

1. 「しない」に渡すタイミングの値が、長さ 0 と正しい値の混ざった列: 正しい分も書かれず、曲が変わらない
2. 「しない」の上書きの前後で比べる値が、始めから既定値のまま: 比べても意味がないので、先に既定値でない値にしてある
3. 確認の画面のボタンに重なる位置で、書き出しの画面の説明も一緒に出る: 除いてしまわずに失敗する

---

### Task 1: 足りない確認を足し、重複をまとめる

**Files:**
- Modify: `crates/vox-core/src/pitch_correction_tests.rs`、`crates/vox-core/src/correction_plan_tests.rs`
- Modify: `crates/vox-app/src/app_tests/` の `correction_off.rs`、`export_hints.rs`、`guide_correction_text.rs`、`timing_correction.rs`

- [ ] **Step 1: T1 音源が登録されていないトラックへの「しない」**

`pitch_correction_tests.rs` に `t1_off_writes_the_timing_and_the_key_of_a_track_without_its_source` を足す。 `off_clears_a_track_without_its_source` と同じ、音源が登録されているトラックとされていないトラックの 2 つの場面で、`ApplyPitchCorrection` (`Off`) に両方のトラックのタイミングの値を渡す。

- 両方のトラックで、渡した値が音符に書かれる (例: 始まり 10_200、長さ 4800)
- 記録のキーが、記録にあった前のキーでなく、曲の今のキーになる。 前のキーと今のキーは違うものにする

変異: 音源のないトラックで、タイミングの値を書かずに飛ばす。 記録に前のキーを残す。 それぞれで失敗する。

- [ ] **Step 2: T2 「しない」が拒む値**

- `correction_plan_tests.rs`: `t2_a_non_finite_timing_strength_with_off_has_no_plan`。 「しない」とタイミングの強さ NaN・∞・-∞ で、全体の計画も選んだ音符の計画も `None`。 対照として、強さ 1.0 では `Some`
- `pitch_correction_tests.rs`: `t2_off_refuses_bad_timing_values`。 「しない」に、長さ 0 の値、同じ音符が 2 回ある値、正しい値と長さ 0 の値の混ざった列を渡すと、拒んで曲が変わらない。 対照として、長さ 1 の値と、同じ音符が 1 回だけの値は受ける

変異: `correction_plan.rs` のタイミングの強さが有限かの判定を外す。 `pitch_correction.rs` の長さ 0 の判定を外す。 重複の判定を外す。 それぞれで失敗する。

- [ ] **Step 3: T3 「しない」の上書きで残るもの**

`correction_off.rs` に `t3_n14_overwriting_with_off_keeps_onsets_splits_merges_and_volumes` を足す。 上書きの前に、手で直した発音位置、分割した音符と結合した音符、既定値でない音量 (音符とトラックのうち、今のデータモデルにあるもの) を作り、それぞれが既定値でないことを前提として確かめる。 `すべての音符` を「しない」で上書きした後、それぞれが上書きの前と同じである。 あわせて、手で直した中心音高か手動の時刻が消えていること (上書きが実際に効いたこと) を確かめる。

変異: 上書きの処理で、発音位置の修正、分割・結合の印、音量のそれぞれを既定値に戻す。 それぞれで失敗する。 分割と結合が音符の並びだけで表される場合は、並びが変わる変異にする。

- [ ] **Step 4: T4 除くのは確認の画面のボタンの説明だけ**

`export_hints.rs` の `Hovers::only_of_the_export_window` を、`without_confirm_button_hints` に変える。 除くのは、`閉じる` の確認の画面のボタンに付く説明の literal だけとし、ほかの文は残す。 `j20_the_confirm_dialog_leaves_no_hover` は、残ったものが `no_hovers()` と同じであることを確かめる。

`t4_only_the_hints_of_the_confirm_buttons_are_left_out`: 確認の画面のボタンの説明と、それ以外の文 (書き出しの画面の説明と、知らない文) を持つ `Hovers` で、前者だけが除かれる。

変異: 確認の画面のほかの部品に説明を付ける (T4 の位置に重なるもの)。 `j20_the_confirm_dialog_leaves_no_hover` が失敗する。

- [ ] **Step 5: T6 重複をまとめる**

上の「まとめた準備と確認の、名前と置き場所」のとおりにする。 `guide_correction_text.rs` の先頭の説明に、f210 の検証項目 G5 を足す。

- [ ] **Step 6: 全体の検査を通してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、Yu Gothic での vox-app の全テスト
Expected: すべて成功。 `git diff --stat` に、テストのほかのファイルがない

報告に、T5 の表 (わざと変えた所、失敗したテスト) を書く。

コミット: `test: 補正の「しない」と画面の説明のテストの、足りない確認と重複を直す (f220)`
