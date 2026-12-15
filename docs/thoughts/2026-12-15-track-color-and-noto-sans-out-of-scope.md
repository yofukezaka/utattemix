# トラックの色設定と Noto Sans を Phase 2 の使い勝手の改善の対象外にする

- 日付: 2026-12-15
- 対象: Phase 2 の使い勝手の改善の design doc ([2026-12-15-phase2-usability-feedback-design.md](../superpowers/specs/2026-12-15-phase2-usability-feedback-design.md)) の範囲
- 選択肢:
  1. トラックの色設定と UI フォントの Noto Sans を今回の feature に含める
  2. 今回の対象外にし、別途判断する
- 選んだもの: 2
- 理由:
  - Noto Sans は SIL Open Font License で、CLAUDE.md の「依存ライブラリと同梱するモデルは MIT で配布できるライセンスのものに限る」と docs/tech-stack.md の「ライセンス」の基準に照らした判断が要る。 同梱できるかを決めずに設計へ入れられない
  - トラックの色設定は、今回のユーザーの確認結果のほかの項目と独立で、合わせて設計する必要がない
  - ユーザーとの合意 (合意要件 19) で対象外とした
