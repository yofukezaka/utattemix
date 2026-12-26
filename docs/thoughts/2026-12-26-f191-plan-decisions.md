# 「解析」と「補正」のメニューの実装での判断 (#421)

- 日付: 2026-12-26
- 対象: `crates/vox-app/src/app/menu.rs`、`docs/superpowers/plans/2026-12-26-analysis-correction-menus.md`

## 「解析」の操作の型と、「テンポと拍子…」の持ち方

- 選択肢:
  1. `CorrectionAction` に残し、「テンポと拍子…」も加える
  2. `AnalysisAction` に分け、「テンポと拍子…」もその 1 つにする
  3. `AnalysisAction` に分け、「テンポと拍子…」は `MenuOutcome::open_tempo_window` にする
- 選んだもの: 3
- 理由: 解析し直す 3 つは閉じる途中に実行せず、「テンポと拍子…」にはその制限がない。 フィールドを分けると、制限の違いがそのまま形に出る。 設定の画面を開く項目と同じ持ち方でもある

## `AnalysisAction` の名前の接頭辞

- 選択肢:
  1. `Reanalyze` を外す (`TempoAndKey`、`VocalPosition`、`Notes`)
  2. `Reanalyze` を残し、この型だけ clippy の `enum_variant_names` を許す
- 選んだもの: 2
- 理由: 前と同じ名前なので、用語集と過去の文書から探せる。 `Session` にはじめての解析もあるため、やり直しであることが名前で分かるほうがよい

## 実装タスクの分け方

- 選択肢:
  1. メニュー、案内の文、文書を別のタスクにする
  2. 1 件にする
- 選んだもの: 2
- 理由: 3 つは同じ項目名を指し、1 つだけでは正しいと判断できない。 レビューも 1 回で済む
