# f072 ホバーの文の出し方

- 日付: 2026-12-15
- 対象: f072 (Issue #164) のボーカル編集の音符へのホバーの文 (実装計画 `docs/superpowers/plans/2026-12-15-correction-result-display.md`)

## 選択肢

1. `egui::Tooltip` (`Tooltip::always_open` / `Response::on_hover_text` など) を使う
2. Tooltip の順位の層 (`Order::Tooltip`) に、自前で背景と文字を描く

## 選んだもの

2。

## 理由

- ボーカル編集の右の領域は 1 つの応答 (`Response`) で、音符ごとの応答を持たない。 文の有無と中身は、描く版のドキュメントと、当たり判定と同じ本体の四角 (後ろから探して `Rect::contains`) から決める必要があり、egui の Tooltip が持つ応答・遅延・ポインターの静止の判定と条件が合わない
- 待ち時間を入れず条件を満たしたフレームから出すほうが、テスト (`painted_texts`) で決定的に確かめられる
- 層の重なり (メニューや浮動ウィンドウに隠れた位置では出さない) は、`ctx.rect_contains_pointer(ui.layer_id(), area)` で 1 の場合と同じく扱える
