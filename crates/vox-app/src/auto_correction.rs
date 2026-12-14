//! ガイドの ①-3 と「補正」メニューが使う、お手本なしのピッチ補正の純粋な値と関数 (feature doc f062)。
//!
//! 強さ (弱い・ふつう・強い) と補正率、結果の行の文、知らせの文、補正・取り消しの有効の条件を持つ。 画面にも
//! セッションにも触れない。 強さと結果の行は UI 状態で、プロジェクトにもアプリの設定にも保存しない。

use vox_core::{Document, PitchCorrectionCounts};

/// `キーが変わりました。かけ直してください` (補正の記録のキーが今のキーと違うときの知らせ)。
pub const KEY_CHANGED_NOTICE: &str = "キーが変わりました。かけ直してください";
/// `解析し直しました。補正をかけ直してください` (再解析で補正の値が消えたときの知らせ)。
pub const REANALYZED_NOTICE: &str = "解析し直しました。補正をかけ直してください";

/// ①-3 の補正の強さ。 起動時は `Normal` (ふつう)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CorrectionStrength {
    Weak,
    #[default]
    Normal,
    Strong,
}

impl CorrectionStrength {
    /// 左から並べる順。
    pub const ALL: [CorrectionStrength; 3] = [Self::Weak, Self::Normal, Self::Strong];

    /// 補正率 (0.0〜1.0)。
    pub fn amount(self) -> f64 {
        match self {
            Self::Weak => 0.5,
            Self::Normal => 0.8,
            Self::Strong => 1.0,
        }
    }

    /// 部品の文言。
    pub fn label(self) -> &'static str {
        match self {
            Self::Weak => "弱い",
            Self::Normal => "ふつう",
            Self::Strong => "強い",
        }
    }
}

/// 補正・取り消しを押した後に出す結果。 数は、コマンドを適用する前の版で数えたもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionResult {
    /// 補正した。 `targets` は対象の音符の数、`non_targets` は対象でない (手で直した) 音符の数。
    Applied { targets: usize, non_targets: usize },
    /// 取り消した。 `cleared` は補正の値を持っていた対象の音符の数。
    Cleared { cleared: usize, non_targets: usize },
}

impl CorrectionResult {
    /// 結果の行の文。 対象でない音符が 0 個なら 1 文目だけ。
    pub fn text(self) -> String {
        let (sentence, non_targets) = match self {
            Self::Applied {
                targets,
                non_targets,
            } => (format!("{targets} 個の音符を補正しました"), non_targets),
            Self::Cleared {
                cleared,
                non_targets,
            } => (
                format!("{cleared} 個の音符の補正を取り消しました"),
                non_targets,
            ),
        };
        if non_targets == 0 {
            sentence
        } else {
            format!("{sentence}。手で直した {non_targets} 個はそのままです")
        }
    }
}

/// ①-3 のボタンと「補正」メニューが求める操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionRequest {
    /// `補正する` / `全体を補正`。
    Apply,
    /// `補正を取り消す`。
    Clear,
}

/// 「詳細」の補正率のスライダーの起動時の値 (%)。
pub fn default_percent() -> u8 {
    80
}

/// 最後に commit した版の補正の記録から決める知らせ。 キーの知らせ、再解析の知らせの順。
pub fn notices(doc: &Document) -> Vec<&'static str> {
    let Some(record) = doc.auto_pitch() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if record.key != doc.key() {
        found.push(KEY_CHANGED_NOTICE);
    }
    if record.reanalyzed {
        found.push(REANALYZED_NOTICE);
    }
    found
}

/// 全体の補正を押せるか。 対象と対象でない音符が合わせて 1 個以上あるとき。
pub fn can_apply(counts: PitchCorrectionCounts) -> bool {
    counts.targets + counts.non_targets >= 1
}

/// 全体の取り消しを押せるか。 消せる補正の値が 1 個以上あるか、補正の記録があるとき。
pub fn can_clear(counts: PitchCorrectionCounts, doc: &Document) -> bool {
    counts.clearable >= 1 || doc.auto_pitch().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_core::{AutoPitchRecord, KeyMode, MusicalKey};

    fn key(tonic: u8, mode: KeyMode) -> Option<MusicalKey> {
        MusicalKey::new(tonic, mode)
    }

    fn counts(targets: usize, non_targets: usize, clearable: usize) -> PitchCorrectionCounts {
        PitchCorrectionCounts {
            targets,
            non_targets,
            targets_with_auto: 0,
            clearable,
        }
    }

    /// キーが `doc_key`、補正の記録が `record` のドキュメント。
    fn document(doc_key: Option<MusicalKey>, record: Option<AutoPitchRecord>) -> Document {
        Document::new().with_key(doc_key).with_auto_pitch(record)
    }

    #[test]
    fn strength_amounts_and_labels() {
        assert_eq!(CorrectionStrength::Weak.amount(), 0.5);
        assert_eq!(CorrectionStrength::Normal.amount(), 0.8);
        assert_eq!(CorrectionStrength::Strong.amount(), 1.0);
        assert_eq!(CorrectionStrength::Weak.label(), "弱い");
        assert_eq!(CorrectionStrength::Normal.label(), "ふつう");
        assert_eq!(CorrectionStrength::Strong.label(), "強い");
        assert_eq!(CorrectionStrength::default(), CorrectionStrength::Normal);
        assert_eq!(
            CorrectionStrength::ALL,
            [
                CorrectionStrength::Weak,
                CorrectionStrength::Normal,
                CorrectionStrength::Strong
            ]
        );
        assert_eq!(default_percent(), 80);
    }

    #[test]
    fn applied_text_with_and_without_hand_edited_notes() {
        let text = |targets, non_targets| {
            CorrectionResult::Applied {
                targets,
                non_targets,
            }
            .text()
        };
        assert_eq!(
            text(5, 3),
            "5 個の音符を補正しました。手で直した 3 個はそのままです"
        );
        assert_eq!(
            text(5, 1),
            "5 個の音符を補正しました。手で直した 1 個はそのままです"
        );
        assert_eq!(text(5, 0), "5 個の音符を補正しました");
    }

    #[test]
    fn cleared_text_with_and_without_hand_edited_notes() {
        let text = |cleared, non_targets| {
            CorrectionResult::Cleared {
                cleared,
                non_targets,
            }
            .text()
        };
        assert_eq!(
            text(4, 2),
            "4 個の音符の補正を取り消しました。手で直した 2 個はそのままです"
        );
        assert_eq!(
            text(4, 1),
            "4 個の音符の補正を取り消しました。手で直した 1 個はそのままです"
        );
        assert_eq!(text(4, 0), "4 個の音符の補正を取り消しました");
    }

    #[test]
    fn notice_texts_are_literal() {
        assert_eq!(KEY_CHANGED_NOTICE, "キーが変わりました。かけ直してください");
        assert_eq!(
            REANALYZED_NOTICE,
            "解析し直しました。補正をかけ直してください"
        );
    }

    #[test]
    fn notices_follow_the_record() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let record = |key, reanalyzed| Some(AutoPitchRecord { key, reanalyzed });
        let cases: [(Option<AutoPitchRecord>, Option<MusicalKey>, Vec<&str>); 8] = [
            (None, None, vec![]),
            (None, d, vec![]),
            (record(c, false), c, vec![]),
            (record(c, false), d, vec![KEY_CHANGED_NOTICE]),
            (record(None, false), c, vec![KEY_CHANGED_NOTICE]),
            (record(c, true), c, vec![REANALYZED_NOTICE]),
            (
                record(c, true),
                d,
                vec![KEY_CHANGED_NOTICE, REANALYZED_NOTICE],
            ),
            (record(None, false), None, vec![]),
        ];
        for (index, (record, doc_key, expected)) in cases.into_iter().enumerate() {
            assert_eq!(
                notices(&document(doc_key, record)),
                expected,
                "ケース {index}"
            );
        }
    }

    #[test]
    fn apply_and_clear_conditions() {
        // 全体の補正: 対象と対象でない音符の合計が 0 のとき偽、1 のとき真
        assert!(!can_apply(counts(0, 0, 0)));
        assert!(can_apply(counts(1, 0, 0)));
        assert!(can_apply(counts(0, 1, 0)));
        // 全体の取り消し: 消せる値が 0 で記録なしは偽、1 で記録なしは真、0 で記録ありは真
        let record = Some(AutoPitchRecord {
            key: None,
            reanalyzed: false,
        });
        assert!(!can_clear(counts(3, 0, 0), &document(None, None)));
        assert!(can_clear(counts(3, 0, 1), &document(None, None)));
        assert!(can_clear(counts(3, 0, 0), &document(None, record)));
    }
}
