# f010 の合意要件の型名の表記を残す

- 日付: 2026-12-10
- 対象: docs/superpowers/specs/2026-12-10-render-cache-release-design.md の `## 合意要件` 1

## 状況

要件レビューゲート (PASS) の Minor M1 で、`PlaybackState::document_replaced` は実在の型名 `Playback::document_replaced` の誤りと指摘された。 合意要件以外の 3 か所は直した。 合意要件 1 にも同じ表記がある。

## 選択肢

1. 合意要件をユーザーに再確認して再転記し、型名を直す
2. 合意要件の表記を残し、他の節の正しい型名で補う

## 選んだもの

2。 `document_replaced` は crates/vox-core/src/playback.rs に 1 つしかなく、二通りには読めない。 spec-reviewer も合意要件 1 は書き換えないよう指示した。 意味が変わらない表記の揺れのために、ユーザーへの再確認を増やさない。
