# f197: テストの音符を、基本の音符との差分で書く (feature doc)

- 日付: 2026-12-27
- design doc: [2026-12-27-duplicate-code-cleanup-design.md](2026-12-27-duplicate-code-cleanup-design.md)
- 対象: vox-model、vox-io、vox-render、vox-core、vox-app のテストのコード
- 依存: なし。 #288 ([f158](2026-12-22-f158-release-0-1-0.md)) は f197 が閉じてから始める。 #282 ([f152](2026-12-22-f152-help-windows.md)) とは、マージの順を問わない。 f195 と f196 とは、マージの順を問わない (推奨は最後)

## 目的

`Note` の全項目を並べる組み立てが、テストの 20 か所あまりにある。 `Note` に項目を足すたびに全部を直すことになり、どの項目がそのテストに大事なのかも読み取りにくい。 クレートごとに基本の音符を 1 つ用意し、テストは差分だけを書く。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 挙動、表示、文言、保存形式、音を変えない | `## 実装範囲` | 対象 | N1 |
| 2. テストカバレッジを下げない | `### 音符の値を変えない` | 対象 | N2、N3、N4 |
| 3. 計測は手元で行い、CI に加えない | `## 実装範囲` | 対象 | N5 |
| 6. 基本の音符を用意し、差分だけを書く | `### 基本の音符`、`### 置き換える箇所` | 対象 | N2、N6 |
| 7. 変えないもの | `## 範囲外` | 対象外 (範囲外) | なし |
| 8. 着手は #288 を待たず、変更を初期リリースに含める | ヘッダーの依存 | 対象外 (着手の時期) | なし |

## 実装範囲

変えるのはテストのコードだけとする。 本番コードと、`Cargo.toml` は変えない。 カバレッジは、design doc の `### テストカバレッジの比べ方` で比べる。

### 基本の音符

- vox-model、vox-io、vox-render、vox-core、vox-app のそれぞれに、基本の音符を 1 つ置く。 全項目を並べるのは、`### 置き換えない箇所` を除けば、クレートの中でこの 1 か所だけになる
- 基本の音符は、手で直した値、自動の値、描いたカーブを持たず、無音でもない音符とする
- クレートをまたいで共有しない。 `test-hooks` からも公開しない。 vox-testkit にも置かない (vox-testkit は vox-model に依存できない)
- 基本の音符は、全項目を値で書く。 本番の `Note` に `Default` を足さず、本番の組み立ての関数も使わない。 本番の関数で作ると、その関数の間違いがテストの前提にも入り、見つからなくなるためである
- vox-model は `analysis.rs` の `fixtures` の `note1`、vox-io は `project_tests.rs` の `note1` が既にあり、多くのテストがその差分で書いてある。 この 2 つを基本の音符とする

### 置き換える箇所

全項目を並べている次の補助を、基本の音符との差分にする。

| クレート | 箇所 |
| --- | --- |
| vox-model | `pitch_target.rs` の `note` |
| vox-render | `test_fixture.rs`、`cache.rs`、`plan.rs`、`target.rs` の `note` |
| vox-core | `test_support.rs` の `example_note1`、`analysis_result.rs` の `plain_note`、`beat_target_tests.rs` の `note`、`command.rs` の `pm_note`、`dev/shift_timing.rs` の `hand_note`、`history_growth.rs` の `growth_note`、`history_index_tests.rs`・`note_edit.rs`・`note_targets_tests.rs`・`render_jobs.rs`・`render_playback_tests.rs`・`timing_plan_tests.rs` の `note`、`pitch_correction_tests.rs` の `note_at`、`segment_planner.rs` のテストの中の 1 つ |
| vox-app | `app_tests/vocal_editor.rs` の `note`、`auto_correction.rs` の `short_note`、`correction_result.rs`・`guide.rs`・`selection.rs`・`track_time.rs` の `note`、`timeline_tests.rs` の `timed_note`、`vocal_editor_view.rs` の `note_at` |

- vox-io は、全項目を並べるのが基本の音符だけなので、置き換える箇所はない。 着手時の洗い直しで増えていれば置き換える
- 各ファイルの補助は、名前と引数を残し、中身だけを差分にする。 呼び出し側のテストは変えない
- `note_targets_tests.rs` の `note` は、`pitch_correction_tests.rs` の `note` と同じ音符を作る。 この 2 つは 1 つにまとめる

### 音符の値を変えない

- 補助によって、中心音高、信頼度、タグ、識別子の決め方が違う。 基本の音符と違う値は、必ず差分に書く
- 差分を書き忘れると、音符の値が変わってもテストが成功し、確かめる内容だけが弱くなることがある。 そのため、テストの成功だけで合格とせず、置き換えの前後で、どの補助が作る音符も全項目が同じ値であることを確かめる

### 置き換えない箇所

- 全項目を並べること自体に意味がある箇所。 vox-model の `note_with_every_option` と `assert_every_change_is_seen` を使うテスト、保存形式の読み書きの期待値
- 本番の組み立て。 `analysis_result.rs` の本番の部分、`project_format.rs`、`note_edit.rs` の `merged_note`
- 全項目を取り出す分解 (`let Note { .. }` の形)。 項目を足したときに、コンパイラーが漏れを知らせる
- 統合テスト。 vox-render の `tests/psola_renderer.rs`、vox-core の `tests/psola_quality.rs`、vox-analysis の `tests/common/mod.rs`。 クレートの中のテスト用の部品を使えない

### 探し方

着手時に、`crates` の `*.rs` で `Note {` と `pitch_correction_held:` を検索し、全項目を並べている箇所を `### 置き換える箇所` と比べる。 `SynthNote`・`AnalyzedNote`・`DrawableNote` と、戻り値の型の `-> Note {` は別のものである。

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| N1 | 変更が、テストのコードだけに収まる。 実装計画 (`docs/superpowers/plans/`) と判断の記録 (`docs/thoughts/`) は除く。 本番の `Note` に `Default` などの実装が足されていない | なし | 1 |
| N2 | 置き換えた補助のそれぞれが作る音符が、置き換えの前と全項目で同じ値である | 引数で値や項目が変わる補助は、変わる前と後 (`growth_note` のタグが付く識別子と付かない識別子など) | 2、6 |
| N3 | 既存のテストが、期待値と確かめる内容を変えずにすべて成功する。 置き換えた補助を使う `#[ignore]` のテストを含む | なし | 2 |
| N4 | テストの一覧と、本番コードのテストされていない行の数が、design doc の `### テストカバレッジの比べ方` を満たす。 テストは 1 つも減らない | 分岐元の main と同じ数と、1 行多い数 | 2 |
| N5 | `.github/workflows/` のファイルと、各クレートの `Cargo.toml` が変わらない | なし | 3 |
| N6 | 5 つのクレートのそれぞれで、`Note` の全項目を並べるテストのコードが、基本の音符と `### 置き換えない箇所` だけになる | なし | 6 |

## 受け入れ条件

1. `## 検証項目` の N1〜N6 をすべて満たす

## 実装計画で決めること

- vox-render、vox-core、vox-app の基本の音符の名前、置くファイル、各項目の値。 今の補助の 1 つをそのまま使うか、新しく置くか
- 開始位置と長さから音符を作るような、差分の書き方の小さな補助を置くか
- N2 の確かめ方。 置き換えの間だけ、前の補助を残して比べるテストを置くなど。 確かめるために置いたものは、マージの前に消し、結果を PR に書く
- まとめた `note` (`note_targets_tests.rs` と `pitch_correction_tests.rs`) を置く場所
- `cargo llvm-cov` のコマンドと、テストのコードを数から除く方法 (f195 か f196 が先なら、同じものを使う)

## 範囲外

- 本番コードの共通化 (f195) と、ほかのテストの補助の整理 (f196)
- design doc の `## 範囲外` の項目。 特に、突き合わせ用の実装と、値だけが違うテストの表形式化
- `Note` 以外の型 (`VocalAnalysis`、`Phrase`、`Track` など) の組み立ての整理
- `unit_layer` や `layered` のような、値の層を作る小さな補助を、残っている箇所でまとめること。 差分にして使わなくなったものは消す
