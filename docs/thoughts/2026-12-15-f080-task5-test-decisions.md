# f080 Task 5: 結果の行の数え方とテストの改め方の判断

- 日付: 2026-12-15
- 対象: Issue #172 / f080 の Task 5 (結果の行、アプリのテスト、E1・E2、文書)

## 1. `g2_drawn_curve_auto_left_after_clear_still_returns_to_the_number` の扱い

- 選択肢: (a) テストを消す、(b) 新しい挙動の上に作り直す
- 選択: (b)。 名前を `g2_drawn_curve_auto_is_cleared_too_and_returns_to_the_number` に改めた
- 理由: 前提 (取り消しでカーブの音符の補正の値が残る) は f080 で意図して変えた (取り消しはカーブの音符の値も消す)。 テストの狙い (補正の値が 0 個になれば ①-3 が番号に戻る) は、新しい挙動でも確かめる価値がある。 かけ直しで固定した `center.manual` が取り消しの後も残ることも、同じ場面で確かめられる

## 2. E1 の「4 条件 × manual の有無」の組み立て

- 選択肢: (a) 条件ごとに別のトラックを作る、(b) 6 音符のトラックに、manual なし・ありの 2 つの場面で条件を割り振る
- 選択: (b)
- 理由: 「隣の音符とのつなぎを含む」を確かめるには、トラックのすべての音符が手で直した音符で、出力の全体をビット単位で比べる必要がある。 (a) では隣が手で直していない音符になり、つなぎが補正で変わる。 場面は 2 つ (manual なし = すべて印が付く、manual あり = すべて印が付かない) とし、各場面で 4 条件 (manual、描いたカーブ、倍率、無音) と組み合わせを 1 つ以上含める

## 3. 結果の行のフィールド名

- `CorrectionResult::Applied { targets, non_targets }` を `Applied { notes, hand_edited }`、`Cleared { cleared, non_targets }` を `Cleared { cleared, kept }` に改めた。 「対象」「対象でない」の意味 (補正の対象の判定) がなくなったため
