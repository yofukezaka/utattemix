# f067: 揺れとドリフトの倍率の解析値を読み込みで 1.0 にそろえる 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `project.json` と `history.bin` を読むとき、音符の `modulation_scale.base` と `drift_scale.base` を、1.0 以外の有限の値なら 1.0 にそろえる。 `pitch_shift_curve` と `Note::has_render_edit` は変えない。

**Architecture:** vox-io の `project_format.rs` の `note_from_json` (`project.json` と `history.bin` の全版が共通で通る) で、2 つの倍率の層の `base` を 1.0 にする。 `null`・文字列・範囲外の数は、今のとおり serde の段階で不正になる (`LayerJson.base: f64`)。 そろえる処理は、読んだ値を捨てるだけで、知らせ・版・dirty に触れない。

**Tech Stack:** Rust (edition 2024)、serde_json

**Spec:** [docs/superpowers/specs/2026-12-13-f067-scale-base-normalization.md](../specs/2026-12-13-f067-scale-base-normalization.md) (Issue #132)

## Global Constraints

- `pitch_shift_curve` (vox-render) と `Note::has_render_edit` (vox-model) の定義を変えない
- 対象は `modulation_scale` と `drift_scale` の `base` だけ。 `center`・`gain_db` の `base`、すべての `manual` (ビット単位で読んだ値のまま)、`confidence` の扱いは変えない
- 新しい知らせ・エラーを作らない。 保存形式の版を上げない。 開いただけでファイルを書き換えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる。 `sleep` しない
- `## 以前の feature からの意図した変更` の表にないテストの期待値 (literal) を変えない (B10)。 表にないテストが失敗したら、書き換えずに作業を止めて報告する
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| そろえる処理を書く場所 | `note_from_json` の中に、`layer` とは別の `scale_layer` クロージャ (または同じファイルの小さな関数 `scale_layer_from_json`) を置き、`modulation_scale` と `drift_scale` だけに使う。 `base` は常に `1.0`、`manual` は `layer.manual`。 doc コメントで、`base` が 1.0 の決まりと、serde が `null`・数でない・範囲外を先に不正にすることを書く |
| `Note` の doc コメントの不変条件 | 書き加える。 vox-model の `Note` の `modulation_scale` と `drift_scale` のフィールドの doc に「解析値 (`base`) は常に 1.0。 `pitch_shift_curve` と `has_render_edit` はこの決まりの下で一致する」 |
| B1 | 新しいテストを加える: vox-core の `analysis_job_tests.rs` に `b1_analyzed_notes_have_unit_scale_bases` (解析の結果を反映した後のすべての音符で 2 つの `base` が `1.0`)。 既存のテストが同じことを確かめていても、境界の明示のために置く |
| B2〜B5・B7 の置き場所 | vox-io の `project_tests.rs` (版 2 の書き方は既存の版 2 用の補助関数 (109 行付近・259 行付近) を使う) |
| B6 の置き場所 | vox-core の `project_tests.rs` (開く) と `recovery_tests.rs` (自動保存のセッションのフォルダからの復旧) |
| B8 の置き場所と入力 | vox-core の `project_tests.rs` (vox-core は vox-io と vox-render に依存するため、dev-dependency を足さない)。 `project.json` を書いて vox-io の読み込みで読んだ音符と、ドリフトとモジュレーションが 0 でない有声のフレームを持つ `AnalysisFrames` (手で作る。 値は実装者が literal で決め、少なくとも 1 フレームでドリフト ≠ 0 かつモジュレーション ≠ 0) を `pitch_shift_curve` に渡す。 `base` は 0.5 と 1.5 の両方、`manual` は なし・1.0・1.0 以外 (2.0) |
| ほかの意図した変更のテスト | 実装者が `cargo test --workspace` の失敗と、`modulation_scale`/`drift_scale` の `base` に 1.0 以外を書いて読むテストの grep で確かめる。 表の 1 件以外が見つかったら止めて報告する |
| 各検証項目の手段 | B1〜B8・B10 は `cargo test`。 B9 は Task 2 の `git diff` |

## 以前の feature からの意図した変更

| テスト | 変える形 |
| --- | --- |
| `crates/vox-io/src/project_tests.rs` の `roundtrip_restores_every_64_bit_float_bit_for_bit` (`floaty_analysis`) | `floaty_analysis` の `modulation_scale.base` と `drift_scale.base` を `1.0` にする。 `manual` と `center`・`gain_db`・`confidence` の値はそのまま |

---

### Task 1: vox-io と vox-model と vox-core — そろえる処理とテスト

**Files:**
- Modify: `crates/vox-io/src/project_format.rs` (`note_from_json`)
- Modify: `crates/vox-model/src/analysis.rs` (`Note` の doc コメントだけ)
- Modify: `crates/vox-io/src/project_tests.rs` (B2〜B5・B7、意図した変更)
- Modify: `crates/vox-core/src/analysis_job_tests.rs` (B1)、`crates/vox-core/src/project_tests.rs` (B6・B8)、`crates/vox-core/src/recovery_tests.rs` (B6 の復旧)

**テスト (名前は検証項目の番号で始める):**
- [ ] `b1_analyzed_notes_have_unit_scale_bases`
- [ ] `b2_non_unit_scale_bases_are_read_as_one_in_project_json_and_history_bin`: 版 2 と版 3 のそれぞれ、`project.json` と `history.bin` のそれぞれで、`modulation_scale.base` と `drift_scale.base` を 1 つずつ次の値にする: `1.0` (そのまま)、`1.0000000000000002` (1 ULP 上)、`0.9999999999999999` (1 ULP 下)、`0.0`、`-0.0`、`0.5`、`1.5`、`-2.0`。 開けて、`base` が `1.0` (ビット列 `0x3FF0000000000000`)、同じ音符の `center.base` と `gain_db.base` が読んだ値のまま
- [ ] `b3_scale_manuals_keep_their_bits`: `manual` が `null`、`1.0`、そろえる前の `base` と同じ値 (`0.5`)、それ以外 (`2.5`) のとき、ビット単位で読んだ値のまま
- [ ] `b4_null_string_and_out_of_range_bases_are_still_invalid`: `base` が `null`・`"1.0"`・`1e400` のとき、`project.json` は開けない。 `history.bin` の現在の版以外の版にだけあると編集履歴を読み込めない。 `1e400` は `history.bin` の現在の版にあっても編集履歴を読み込めない。 比べる側として、範囲の中の `0.5` は開ける (B2)
- [ ] `b5_every_history_version_is_normalized_and_one_sided_differences_still_match`: 現在の版とそれ以外の版の両方に 1.0 以外の `base` → どの版も `1.0`。 `project.json` だけ / `history.bin` の現在の版だけに 1.0 以外の `base` → 編集履歴を読める
- [ ] `b6_opening_does_not_write_dirty_or_add_undo_steps` (vox-core): ファイルのバイト列が開く前と同じ、`is_dirty()` 偽、`history_lost` 偽、ダイアログなし、自動保存の契機なし、Undo の段の数が `base` 1.0 の同じ内容のプロジェクトと同じ
- [ ] `b6_recovering_from_an_autosave_session_normalizes_scale_bases` (vox-core の `recovery_tests.rs`)
- [ ] `b7_saving_writes_unit_bases_to_every_version`: 開いて保存 → `project.json` と `history.bin` のすべての版で 2 つの `base` が `1.0`、`manual` は読んだ値。 開き直すと、保存の前と同じドキュメントと編集履歴
- [ ] `b8_loaded_non_unit_bases_agree_between_has_render_edit_and_pitch_shift_curve` (vox-core): `base` 0.5 と 1.5 で、`manual` なし → `has_render_edit` 偽・変化量がすべて `0.0`。 `manual` 1.0 → 同じ。 `manual` 2.0 → `has_render_edit` 真・変化量が 0 でないフレームがある

**意図した変更:** 表のとおり `floaty_analysis` を書き換える。

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` で表にないテストが失敗しないこと (B10) → `cargo clippy --workspace --all-targets -- -D warnings` → コミット `feat: 揺れとドリフトの倍率の解析値を読み込みで 1.0 にそろえる (#132)`

---

### Task 2: tech-spec

**Files:**
- Modify: `docs/tech-spec.md` (`### 音符（Note）`)

**書くこと:** 揺れの倍率とドリフトの倍率の `base` は常に 1.0 であること、`project.json` と `history.bin` を読むときに 1.0 以外の有限の値を 1.0 にそろえること (`manual` は読んだ値のまま、知らせは出さない)。 `## 永続化`、glossary、ADR、f029 と f047 の feature doc は変えない。

- [ ] `git diff origin/main --stat` で、文書の変更が `docs/tech-spec.md` だけ (と、この計画) であることを確かめる (B9)
- [ ] コミット `docs: 倍率の解析値の決まりを tech-spec に書く (#132)`

---

### 最後の確認 (オーケストレーター)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`
