# f045 で vox-dsp の依存に rubato を加え、f027 の F10 を置き換えた

- 日付: 2026-12-12
- 対象: Issue #98 (f045 リサンプラーの本体を vox-dsp へ移す)、`crates/vox-analysis/tests/manifest.rs`、f027 の feature doc の F10

## 状況

f027 (F0 推定) の F10 は「vox-dsp の依存は rustfft・realfft だけ」と定め、`crates/vox-analysis/tests/manifest.rs` の `dsp_depends_only_on_realfft_and_rustfft` がそれを確かめていた。 f045 の RS4 は、vox-dsp の `[dependencies]` を rustfft・realfft・rubato と決め直している。 f045 の実装で rubato を加えると、このテストが失敗した。

## 選択肢

1. テストを RS4 に合わせて `dsp_depends_only_on_realfft_rubato_and_rustfft` (期待値 `["realfft", "rubato", "rustfft"]`) に改め、f027 の feature doc と計画は変えない
2. テストを改め、f027 の feature doc の F10 と f027 の実装計画も書き換える
3. テストを消す

## 選んだもの

1。

## 理由

- RS4 は、f045 の設計で合意した依存の決め直しであり、3 つちょうどを確かめる形にすれば、F10 の趣旨 (vox-dsp に余計な依存を入れない) も保てる
- f027 の feature doc と実装計画は、その時点の判断の記録である。 f045 の feature doc の対象ファイルに含まれず、書き換えると f045 の差分の範囲を超える
- テストを消すと、vox-dsp に依存が増えたことを検出できなくなる
- 現在の vox-dsp の依存の正本は `docs/tech-spec.md` の `## クレート構成` の表 (f045 で rubato を加えた) であり、F10 の記述はこの記録で置き換わったものとして読む
