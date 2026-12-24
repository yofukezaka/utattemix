# 取り消しの M に、タイミングの値だけを持つ音符を数えるか

- 日付: 2026-12-25
- 対象: [f139](../superpowers/specs/2026-12-22-f139-timing-correction-plan.md)、Issue #268。 `crates/vox-core/src/pitch_correction.rs` の `PitchCorrectionCounts::clearable_kept`
- 選択肢: (a) 今のまま、`center.auto` を持つ音符のうち、補正の保留の印か `center.manual` を持つものを数える (b) `clearable` を広げたのに合わせ、`timing.quantize` だけを持つ音符も数える
- 選択: (a)
- 理由: design doc `### 文言` は、取り消しの N だけを「音高かタイミングの補正の値を持つ音符の数」に広げ、M の数え方は今と同じとする。 M の文は「手で直した M 個の高さはそのままです」で、音高の値を消していない音符を数える理由がない
