//! ガイドの ①-3 と「補正」メニューが使う、お手本なしのピッチ補正の純粋な値と関数 (feature doc f062)。
//!
//! 強さ (弱い・ふつう・強い) と補正率、結果の行の文、知らせの文、補正・取り消しの有効の条件を持つ。 画面にも
//! セッションにも触れない。 強さと結果の行は UI 状態で、プロジェクトにもアプリの設定にも保存しない。

use vox_core::{Document, PitchCorrectionCounts};

/// `キーが変わりました。かけ直してください` (補正の記録のキーが今の有効なキーと違うときの知らせ)。
pub const KEY_CHANGED_NOTICE: &str = "キーが変わりました。かけ直してください";
/// `解析し直しました。補正をかけ直してください` (再解析で自動の値が消えたときの知らせ。 補正の値 (`center.auto`) が
/// 残り、タイミングの自動の値 (`timing.quantize`) だけが消えたときも出る)。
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
    /// 補正した。 `notes` は `center.auto` を書いた音符の数 (N。 範囲のすべての音符)、`hand_edited` はそのうち補正を
    /// かける時点で手で直した音符の数 (M。 画面と音を保った音符)。
    Applied { notes: usize, hand_edited: usize },
    /// 取り消した。 `cleared` は `center.auto` を消した音符の数 (N)、`kept` はそのうち適用する前の版で補正の保留の印か
    /// `center.manual` を持っていた音符の数 (M。 取り消しで画面と音が変わらない音符)。
    Cleared { cleared: usize, kept: usize },
}

impl CorrectionResult {
    /// 結果の行の文。 M (手で直した音符として画面と音を保った音符) が 0 個なら 1 文目だけ。
    pub fn text(self) -> String {
        let (sentence, kept) = match self {
            Self::Applied { notes, hand_edited } => {
                (format!("{notes} 個の音符を補正しました"), hand_edited)
            }
            Self::Cleared { cleared, kept } => {
                (format!("{cleared} 個の音符の補正を取り消しました"), kept)
            }
        };
        if kept == 0 {
            sentence
        } else {
            format!("{sentence}。手で直した {kept} 個はそのままです")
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
    // 比べる今のキーは、トラックごとの有効なキー。 削除したトラックの記録は見ない
    let key_changed = doc.tracks().iter().any(|track| {
        record
            .tracks
            .get(&track.id)
            .is_some_and(|recorded| recorded.key != track.key.effective(doc.key()))
    });
    if key_changed {
        found.push(KEY_CHANGED_NOTICE);
    }
    if record.reanalyzed {
        found.push(REANALYZED_NOTICE);
    }
    found
}

/// 全体の補正を押せるか。 音符が 1 個以上あるとき。
pub fn can_apply(counts: PitchCorrectionCounts) -> bool {
    counts.notes >= 1
}

/// 全体の取り消しを押せるか。 消せる補正の値が 1 個以上あるか、補正の記録があるとき。
pub fn can_clear(counts: PitchCorrectionCounts, doc: &Document) -> bool {
    counts.clearable >= 1 || doc.auto_pitch().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_core::{
        AutoPitchRecord, KeyChoice, KeyMode, MusicalKey, SourceHash, TrackCorrection, TrackId,
        TrackKey, TrackRole,
    };

    fn key(tonic: u8, mode: KeyMode) -> Option<MusicalKey> {
        MusicalKey::new(tonic, mode)
    }

    fn counts(notes: usize, hand_edited: usize, clearable: usize) -> PitchCorrectionCounts {
        PitchCorrectionCounts {
            notes,
            hand_edited,
            clearable,
            clearable_kept: 0,
        }
    }

    /// キーが `doc_key`、補正の記録が `record` で、歌ってみたボーカル 2 つ (識別子 1 と 2。 曲のキーと同じ) の
    /// ドキュメント。
    fn document(doc_key: Option<MusicalKey>, record: Option<AutoPitchRecord>) -> Document {
        tracks_of(&[TrackKey::SameAsSong, TrackKey::SameAsSong])
            .with_key(doc_key)
            .with_auto_pitch(record)
    }

    /// トラックのキーが `track_keys` の歌ってみたボーカル (識別子は 1 から順) のドキュメント。
    fn tracks_of(track_keys: &[TrackKey]) -> Document {
        let mut doc = Document::new();
        for &key in track_keys {
            doc = doc.with_track_added(TrackRole::CoverVocal, SourceHash([0; 32]), "t".to_string());
            let added = doc.tracks().last().map(|track| (**track).clone());
            assert!(added.is_some(), "足したトラックがある");
            let mut track = added.unwrap();
            track.key = key;
            let replaced = doc.with_track_replaced(track);
            assert!(replaced.is_some(), "トラックを置き換えられる");
            doc = replaced.unwrap();
        }
        doc
    }

    fn own(key: Option<MusicalKey>) -> TrackKey {
        TrackKey::Own(KeyChoice::from(key))
    }

    /// 曲のキーが `song_key`、トラックのキーが `track_keys`、補正の記録が `keys` (再解析の印なし) のドキュメント。
    fn recorded(
        song_key: Option<MusicalKey>,
        track_keys: &[TrackKey],
        keys: &[(u64, Option<MusicalKey>)],
    ) -> Document {
        tracks_of(track_keys)
            .with_key(song_key)
            .with_auto_pitch(Some(AutoPitchRecord {
                tracks: keys
                    .iter()
                    .map(|&(id, key)| (TrackId(id), TrackCorrection { key, timing: None }))
                    .collect(),
                reanalyzed: false,
            }))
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
        let text = |notes, hand_edited| CorrectionResult::Applied { notes, hand_edited }.text();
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
        let text = |cleared, kept| CorrectionResult::Cleared { cleared, kept }.text();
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
        let record = |key, reanalyzed| {
            Some(AutoPitchRecord {
                tracks: [(TrackId(1), TrackCorrection { key, timing: None })].into(),
                reanalyzed,
            })
        };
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
    fn the_key_notice_is_shown_when_any_record_differs_from_the_key() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let record = |keys: &[(u64, Option<MusicalKey>)]| {
            Some(AutoPitchRecord {
                tracks: keys
                    .iter()
                    .map(|&(id, key)| (TrackId(id), TrackCorrection { key, timing: None }))
                    .collect(),
                reanalyzed: false,
            })
        };
        // 2 つ目だけが違う
        assert_eq!(
            notices(&document(c, record(&[(1, c), (2, d)]))),
            vec![KEY_CHANGED_NOTICE]
        );
        // 1 つ目だけが違う
        assert_eq!(
            notices(&document(c, record(&[(1, d), (2, c)]))),
            vec![KEY_CHANGED_NOTICE]
        );
        // すべて同じ
        assert_eq!(
            notices(&document(c, record(&[(1, c), (2, c)]))),
            Vec::<&str>::new()
        );
        // 記録のキーがなければ、知らせはない
        assert_eq!(notices(&document(c, record(&[]))), Vec::<&str>::new());
    }

    #[test]
    fn the_key_notice_follows_the_song_key_only_for_tracks_that_follow_it() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let tracks = [TrackKey::SameAsSong, own(d)];
        let none = Vec::<&str>::new();
        assert_eq!(notices(&recorded(c, &tracks, &[(1, c), (2, d)])), none);
        // 曲のキーを D に変えると、「曲のキーと同じ」のトラック 1 の記録と違う
        assert_eq!(
            notices(&recorded(d, &tracks, &[(1, c), (2, d)])),
            vec![KEY_CHANGED_NOTICE]
        );
        // 自分のキーを持つトラック 2 だけの記録なら、曲のキーを変えても出ない
        assert_eq!(notices(&recorded(c, &tracks, &[(2, d)])), none);
        assert_eq!(notices(&recorded(d, &tracks, &[(2, d)])), none);
    }

    #[test]
    fn the_key_notice_compares_effective_keys() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let records = [(1, c), (2, d)];
        // 曲のキーと同じキーを自分のキーにしても、有効なキーは変わらない
        assert_eq!(
            notices(&recorded(c, &[own(c), own(d)], &records)),
            Vec::<&str>::new()
        );
        assert_eq!(
            notices(&recorded(c, &[own(None), own(d)], &records)),
            vec![KEY_CHANGED_NOTICE]
        );
    }

    #[test]
    fn the_key_notice_ignores_tracks_without_record() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let records = [(1, c), (2, d)];
        let none = Vec::<&str>::new();
        let tracks = [TrackKey::SameAsSong, own(d), TrackKey::SameAsSong];
        assert_eq!(notices(&recorded(c, &tracks, &records)), none);
        let tracks = [TrackKey::SameAsSong, own(d), own(d)];
        assert_eq!(notices(&recorded(c, &tracks, &records)), none);
    }

    #[test]
    fn the_key_notice_ignores_removed_tracks() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        // トラック 1 の記録だけが今のキーと違う
        let doc = recorded(c, &[own(d), own(d)], &[(1, c), (2, d)]);
        assert_eq!(notices(&doc), vec![KEY_CHANGED_NOTICE]);
        let removed = doc.with_track_removed(TrackId(1), |_| None);
        assert!(removed.is_some(), "トラック 1 を削除できる");
        assert_eq!(notices(&removed.unwrap()), Vec::<&str>::new());
    }

    #[test]
    fn apply_and_clear_conditions() {
        // 全体の補正: 音符が 0 個のとき偽、1 個以上のとき真
        assert!(!can_apply(counts(0, 0, 0)));
        assert!(can_apply(counts(1, 0, 0)));
        assert!(can_apply(counts(1, 1, 0)));
        // 全体の取り消し: 消せる値が 0 で記録なしは偽、1 で記録なしは真、0 で記録ありは真
        let record = Some(AutoPitchRecord {
            tracks: Default::default(),
            reanalyzed: false,
        });
        assert!(!can_clear(counts(3, 0, 0), &document(None, None)));
        assert!(can_clear(counts(3, 0, 1), &document(None, None)));
        assert!(can_clear(counts(3, 0, 0), &document(None, record)));
    }
}
