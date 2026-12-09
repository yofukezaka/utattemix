# Issue の仕様レビューゲートで反映しない Minor

- 日付: 2026-12-10
- 対象: Issue #5 の Minor 4、Issue #8 の Minor M4 (受け入れ条件 1 の「`## テスト` のテストをすべて含む」を確かめる手段)

## 指摘

feature doc のテスト ID と Rust のテスト関数を対応付ける規約 (例: 関数名を ID を小文字にした接頭辞で始める) がなく、`cargo test --workspace` の出力からは全 ID がそろっているかを機械的に確かめられない。 feature doc と Issue の受け入れ条件に命名規則を加えることを提案された。

## 選択肢

1. f003〜f007 の feature doc と Issue に命名規則を加える
2. 反映せず、実装計画でテスト関数の命名を決め、コードレビューで ID の網羅を確かめる

## 選んだもの

2

## 理由

- 命名規則は実装の細部で、feature doc の振る舞いの定めを変えない。 Phase 1 の要件レビューでは、この粒度の書き足しが新しい指摘を生み続けたため、実装計画で決める方針をとった ([2026-12-10-phase1-review-per-feature.md](2026-12-10-phase1-review-per-feature.md))
- 実装計画 (superpowers:writing-plans) は feature doc のテスト ID ごとにタスクを作るため、そこでテスト関数名に ID を含める規則を定め、コードレビューで網羅を確かめれば同じ目的を達せられる
- 「実行件数が 1 件以上」は workflow-2 の手順 4 が既に求めている

Issue #8 の第 2 ラウンドの Minor 2 (同じ指摘) も同じ理由で反映しない。
