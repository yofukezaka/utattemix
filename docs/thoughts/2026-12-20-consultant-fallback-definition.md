# consultant の予備のモデルを別の定義ファイルで持つ

- 日付: 2026-12-20
- 対象: [2026-12-20-advisor-replacement-design.md](../superpowers/specs/2026-12-20-advisor-replacement-design.md) の合意要件 1・3

## 課題

advisor の代わりに置く相談役の `consultant` は fable / high で動かす。 fable の週ごとの使用量の上限で dispatch が失敗したときは、opus / xhigh で相談し直したい。 ただし、現行の規約は model と effort を定義ファイルの frontmatter だけで管理し、dispatch のときに `model` を渡さない ([workflow-2-implementation-stage.md](../rules/workflow-2-implementation-stage.md) の dispatch の表の下の段落)。

## 選択肢

1. frontmatter を opus / xhigh にした予備の定義 `consultant-fallback.md` を作る
2. consultant を dispatch するときに `model: opus` で上書きする。 effort は frontmatter の high のままになり、合意要件の xhigh を満たさない
3. `Agent` ツールの `effort` の指定で上書きする。 今は `Agent` ツールに `effort` があるが、model と effort を一か所で管理するという現行の方針を崩す

## 選んだもの

選択肢 1。 model と effort を frontmatter だけで管理する現行の方針を保ったまま、opus / xhigh を確実に指定できるため。 ユーザーの確認を得て、合意要件 1・3 を改めた。
