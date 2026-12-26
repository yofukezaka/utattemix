//! ガイドの ①-3 と「補正」メニューが使う、お手本なしのピッチ補正の純粋な値と関数 (feature doc f062) と、一緒にかける
//! タイミングの補正の強さと結果の文 (feature doc f141)。 結果の文は「詳細」の選んだ音符の補正も使う。
//!
//! 強さ (弱い・ふつう・強い) と補正率、タイミングの強さ、結果の行の文、知らせの文、補正・取り消しの有効の条件を持つ。 画面にも
//! セッションにも触れない。 強さと結果の行は UI 状態で、プロジェクトにもアプリの設定にも保存しない。

use std::sync::Arc;

use vox_core::{Document, PitchCorrectionCounts, TimingStatus, TrackTimingResult};

/// `キーが変わりました。かけ直してください` (補正の記録のキーが今の有効なキーと違うときの知らせ)。
pub const KEY_CHANGED_NOTICE: &str = "キーが変わりました。かけ直してください";
/// `テンポか開始位置が変わり、…` (補正したタイミングが、今の拍の線とずれたときの知らせ)。
pub const TIMING_OFF_NOTICE: &str =
    "テンポか開始位置が変わり、補正したタイミングが拍とずれています。かけ直してください";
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

/// テンポがなくてタイミングを補正しなかったときの文。
const NO_TEMPO_SENTENCE: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";
/// どの拍に合わせるかを `自動` で決められず、タイミングを補正しなかったときの文。
const CANNOT_ESTIMATE_SENTENCE: &str = "音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください";

/// ①-3 のタイミングの強さ。 起動時は `Normal` (ふつう)。 `補正の強さ` とは別の設定で、割合も違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimingStrength {
    /// `しない`。
    Off,
    Weak,
    #[default]
    Normal,
    Strong,
}

impl TimingStrength {
    /// 左から並べる順。
    pub const ALL: [TimingStrength; 4] = [Self::Off, Self::Weak, Self::Normal, Self::Strong];

    /// 強さ (0.0〜1.0)。
    pub fn amount(self) -> f64 {
        match self {
            Self::Off => 0.0,
            Self::Weak => 0.3,
            Self::Normal => 0.5,
            Self::Strong => 0.8,
        }
    }

    /// 部品の文言。
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "しない",
            Self::Weak => "弱い",
            Self::Normal => "ふつう",
            Self::Strong => "強い",
        }
    }
}

/// タイミングの結果の文 (2 行目と、推定できないトラックの行)。 補正と全体の上書きの結果の行と、選んだ音符の補正と上書きの
/// ステータス表示で使う。 `doc` は適用する前の版 (上書きでは、手の値を消した版。 トラックの名前と音符の有無を読む)。
/// 強さが 0 なら空。 推定できないかは、音符がないトラックと、解析のフレームの値か計画がないトラックを除いて判定する。
pub fn timing_sentences(doc: &Document, results: &[TrackTimingResult]) -> Vec<String> {
    let any = |status| results.iter().any(|result| result.status == status);
    if any(TimingStatus::ZeroStrength) {
        return Vec::new();
    }
    if any(TimingStatus::NoTempo) {
        return vec![NO_TEMPO_SENTENCE.to_string()];
    }
    // 判定に含めるトラックを、ドキュメントの順で (名前, 推定できないか) にする
    let judged: Vec<(&str, bool)> = doc
        .tracks()
        .iter()
        .filter(|track| {
            track.analysis.as_ref().is_some_and(|analysis| {
                analysis
                    .phrases
                    .iter()
                    .any(|phrase| !phrase.notes().is_empty())
            })
        })
        .filter_map(|track| {
            let result = results.iter().find(|result| result.track == track.id)?;
            match result.status {
                TimingStatus::NoFrames | TimingStatus::NoPlan => None,
                status => Some((track.name.as_str(), status == TimingStatus::CannotEstimate)),
            }
        })
        .collect();
    if !judged.is_empty() && judged.iter().all(|&(_, cannot)| cannot) {
        return vec![CANNOT_ESTIMATE_SENTENCE.to_string()];
    }
    let moved: usize = results.iter().map(|result| result.moved).sum();
    let hand_placed: usize = results.iter().map(|result| result.hand_placed).sum();
    let mut sentences = vec![if moved == 0 {
        "タイミングを動かした音符はありません".to_string()
    } else if hand_placed == 0 {
        format!("{moved} 個の音符のタイミングを補正しました")
    } else {
        format!(
            "{moved} 個の音符のタイミングを補正しました。手で動かした {hand_placed} 個はそのままです"
        )
    }];
    sentences.extend(
        judged
            .iter()
            .filter(|&&(_, cannot)| cannot)
            .map(|(name, _)| format!("「{name}」は、{CANNOT_ESTIMATE_SENTENCE}")),
    );
    sentences
}

/// 補正・取り消し・全体の上書きを押した後に出す結果。 数は、コマンドを適用する前の版で数えたもの (上書きでは、手の値を
/// 消した版)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorrectionResult {
    /// 補正した。 `notes` は `center.auto` を書いた音符の数 (N。 範囲のすべての音符)、`hand_edited` はそのうち補正を
    /// かける時点で手で直した音符の数 (M。 音の高さを保った音符)。
    Applied {
        notes: usize,
        hand_edited: usize,
        /// タイミングの結果の文 (`timing_sentences`)。
        timing: Vec<String>,
    },
    /// 取り消した。 `cleared` は `center.auto` か `timing.quantize` を消した音符の数 (N)、`kept` はそのうち適用する前の版で補正の保留の印か
    /// `center.manual` を持っていた音符の数 (M。 取り消しで音の高さが変わらない音符)。
    Cleared { cleared: usize, kept: usize },
}

impl CorrectionResult {
    /// 結果の行の文 (上から順)。 1 行目は音の高さの結果で、M (手で直した音符として音の高さを保った音符) が 0 個なら
    /// 1 文目だけ。 補正したときは、その下にタイミングの結果の文が続く。
    pub fn lines(&self) -> Vec<String> {
        let (sentence, kept, timing) = match self {
            Self::Applied {
                notes,
                hand_edited,
                timing,
            } => (
                format!("{notes} 個の音符の音の高さを補正しました"),
                *hand_edited,
                timing.as_slice(),
            ),
            Self::Cleared { cleared, kept } => (
                format!("{cleared} 個の音符の補正を取り消しました"),
                *kept,
                [].as_slice(),
            ),
        };
        let first = if kept == 0 {
            sentence
        } else {
            format!("{sentence}。手で直した {kept} 個の高さはそのままです")
        };
        std::iter::once(first)
            .chain(timing.iter().cloned())
            .collect()
    }
}

/// ①-3 のボタンと「補正」メニューが求める操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionRequest {
    /// `補正する` / `ボーカルを自動補正`。
    Apply,
    /// `補正を取り消す`。
    Clear,
}

/// 「詳細」の補正率のスライダーの起動時の値 (%)。
pub fn default_percent() -> u8 {
    80
}

/// 最後に commit した版の補正の記録から決める知らせ。 キー、線とのずれ、再解析の知らせの順。 `timing_off` は、同じ版に
/// ついての `Session::timing_is_off_the_lines` の結果 (`TimingOffMemo`)。
pub fn notices(doc: &Document, timing_off: bool) -> Vec<&'static str> {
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
    if timing_off {
        found.push(TIMING_OFF_NOTICE);
    }
    if record.reanalyzed {
        found.push(REANALYZED_NOTICE);
    }
    found
}

/// 線とずれたかの判定 (`Session::timing_is_off_the_lines`) の結果を、版が同じ間は使い回す。 線を並べて比べるので、
/// 描画のたびには判定しない。 再リンクは音源の長さとサンプルレートを変えないため、鍵は版だけでよい。
#[derive(Default)]
pub struct TimingOffMemo {
    /// 最後に判定した版と、その結果。 版は `Arc::ptr_eq` で比べる (持っている間は、同じ番地に別の版が作られない)。
    last: Option<(Arc<Document>, bool)>,
    /// 判定した回数。
    #[cfg(test)]
    checks: usize,
}

impl TimingOffMemo {
    /// 版 `doc` の判定の結果。 前と同じ版なら `check` を呼ばない。
    pub fn get(&mut self, doc: &Arc<Document>, check: impl FnOnce() -> bool) -> bool {
        if let Some((checked, off)) = &self.last
            && Arc::ptr_eq(checked, doc)
        {
            return *off;
        }
        let off = check();
        self.last = Some((Arc::clone(doc), off));
        #[cfg(test)]
        {
            self.checks += 1;
        }
        off
    }

    #[cfg(test)]
    pub fn checks(&self) -> usize {
        self.checks
    }
}

/// 全体の補正を押せるか。 音符が 1 個以上あるとき。
pub fn can_apply(counts: PitchCorrectionCounts) -> bool {
    counts.notes >= 1
}

/// 全体の取り消しを押せるか。 消せる補正の値が 1 個以上あるか、補正の記録があるとき。
pub fn can_clear(counts: PitchCorrectionCounts, doc: &Document) -> bool {
    counts.can_clear(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_core::{
        AnalysisHash, AutoPitchRecord, Cents, FrameCount, KeyChoice, KeyMode, Layered, MusicalKey,
        Note, NoteId, OutputSpan, Phrase, SourceFrame, SourceHash, SourceRange, TimingLayers,
        TimingStatus, TrackCorrection, TrackFrame, TrackId, TrackKey, TrackRole, VocalAnalysis,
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
    fn timing_strength_amounts_and_labels() {
        assert_eq!(
            TimingStrength::ALL,
            [
                TimingStrength::Off,
                TimingStrength::Weak,
                TimingStrength::Normal,
                TimingStrength::Strong
            ]
        );
        assert_eq!(
            TimingStrength::ALL.map(TimingStrength::label),
            ["しない", "弱い", "ふつう", "強い"]
        );
        assert_eq!(
            TimingStrength::ALL.map(TimingStrength::amount),
            [0.0, 0.3, 0.5, 0.8]
        );
        assert_eq!(TimingStrength::default(), TimingStrength::Normal);
    }

    #[test]
    fn applied_lines_with_and_without_hand_edited_notes() {
        let lines = |notes, hand_edited| {
            CorrectionResult::Applied {
                notes,
                hand_edited,
                timing: Vec::new(),
            }
            .lines()
        };
        assert_eq!(
            lines(5, 1),
            ["5 個の音符の音の高さを補正しました。手で直した 1 個の高さはそのままです"]
        );
        assert_eq!(lines(5, 0), ["5 個の音符の音の高さを補正しました"]);
    }

    #[test]
    fn applied_lines_put_the_timing_sentences_after_the_pitch_sentence() {
        let result = CorrectionResult::Applied {
            notes: 2,
            hand_edited: 0,
            timing: vec!["a".to_string(), "b".to_string()],
        };
        assert_eq!(
            result.lines(),
            ["2 個の音符の音の高さを補正しました", "a", "b"]
        );
    }

    #[test]
    fn cleared_lines_with_and_without_hand_edited_notes() {
        let lines = |cleared, kept| CorrectionResult::Cleared { cleared, kept }.lines();
        assert_eq!(
            lines(4, 1),
            ["4 個の音符の補正を取り消しました。手で直した 1 個の高さはそのままです"]
        );
        assert_eq!(lines(4, 0), ["4 個の音符の補正を取り消しました"]);
    }

    const NO_TEMPO: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";
    const CANNOT_ESTIMATE: &str = "音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください";
    const NOTHING_MOVED: &str = "タイミングを動かした音符はありません";

    fn cannot_estimate_of(name: &str) -> String {
        format!("「{name}」は、{CANNOT_ESTIMATE}")
    }

    /// `(名前, 音符の数)` の歌ってみたボーカル (識別子は 1 から順) のドキュメント。
    fn singing(tracks: &[(&str, usize)]) -> Document {
        let mut doc = Document::new();
        for &(name, count) in tracks {
            doc =
                doc.with_track_added(TrackRole::CoverVocal, SourceHash([0; 32]), name.to_string());
            let id = doc.tracks().last().map(|track| track.id);
            assert!(id.is_some(), "足したトラックがある");
            let phrases = (0..count as u64)
                .map(|index| {
                    let phrase = Phrase::new(vec![short_note(index)]);
                    assert!(phrase.is_some(), "フレーズを作れる");
                    Arc::new(phrase.unwrap())
                })
                .collect();
            let analysis = VocalAnalysis {
                frames: AnalysisHash([0; 32]),
                phrases,
                next_note_id: NoteId(100),
            };
            let replaced = doc.with_track_analysis(id.unwrap(), Some(analysis));
            assert!(replaced.is_some(), "解析結果を置ける");
            doc = replaced.unwrap();
        }
        doc
    }

    fn short_note(index: u64) -> Note {
        let start = index * 48000;
        fn layered<T>(base: T) -> Layered<T> {
            Layered {
                base,
                auto: None,
                manual: None,
            }
        }
        Note {
            id: NoteId(index + 1),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(start + 24000),
            },
            center: layered(Cents(6000.0)),
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 1.0,
            tags: Default::default(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(24000),
                },
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    /// (トラックの識別子, 状態, K, T)。
    fn results(of: &[(u64, TimingStatus, usize, usize)]) -> Vec<TrackTimingResult> {
        of.iter()
            .map(|&(track, status, moved, hand_placed)| TrackTimingResult {
                track: TrackId(track),
                status,
                moved,
                hand_placed,
            })
            .collect()
    }

    #[test]
    fn timing_sentences_are_empty_at_zero_strength() {
        let doc = singing(&[("a", 1), ("b", 1)]);
        let zero = results(&[
            (1, TimingStatus::ZeroStrength, 0, 1),
            (2, TimingStatus::ZeroStrength, 0, 0),
        ]);
        assert_eq!(timing_sentences(&doc, &zero), Vec::<String>::new());
    }

    #[test]
    fn timing_sentences_say_that_there_is_no_tempo() {
        let doc = singing(&[("a", 1)]);
        let found = results(&[(1, TimingStatus::NoTempo, 0, 1)]);
        assert_eq!(timing_sentences(&doc, &found), [NO_TEMPO]);
    }

    #[test]
    fn timing_sentences_say_once_that_no_track_can_be_estimated() {
        let doc = singing(&[("a", 1), ("b", 1)]);
        let found = results(&[
            (1, TimingStatus::CannotEstimate, 0, 1),
            (2, TimingStatus::CannotEstimate, 0, 0),
        ]);
        assert_eq!(timing_sentences(&doc, &found), [CANNOT_ESTIMATE]);
    }

    #[test]
    fn timing_sentences_count_the_moved_and_hand_placed_notes() {
        let doc = singing(&[("a", 1), ("b", 1)]);
        let of = |moved, hand_placed| {
            timing_sentences(
                &doc,
                &results(&[(1, TimingStatus::Corrected, moved, hand_placed)]),
            )
        };
        assert_eq!(of(0, 0), [NOTHING_MOVED]);
        assert_eq!(of(0, 1), [NOTHING_MOVED]);
        assert_eq!(of(1, 0), ["1 個の音符のタイミングを補正しました"]);
        assert_eq!(
            of(1, 1),
            ["1 個の音符のタイミングを補正しました。手で動かした 1 個はそのままです"]
        );
        let both = results(&[
            (1, TimingStatus::Corrected, 2, 1),
            (2, TimingStatus::Corrected, 3, 2),
        ]);
        assert_eq!(
            timing_sentences(&doc, &both),
            ["5 個の音符のタイミングを補正しました。手で動かした 3 個はそのままです"]
        );
    }

    #[test]
    fn timing_sentences_list_the_tracks_that_cannot_be_estimated_in_document_order() {
        let doc = singing(&[("一", 1), ("二", 1), ("三", 1)]);
        // 結果の順は、ドキュメントの順と逆にする
        let found = results(&[
            (3, TimingStatus::CannotEstimate, 0, 0),
            (2, TimingStatus::Corrected, 1, 0),
            (1, TimingStatus::CannotEstimate, 0, 0),
        ]);
        assert_eq!(
            timing_sentences(&doc, &found),
            [
                "1 個の音符のタイミングを補正しました".to_string(),
                cannot_estimate_of("一"),
                cannot_estimate_of("三"),
            ]
        );
        let none_moved = results(&[
            (1, TimingStatus::CannotEstimate, 0, 0),
            (2, TimingStatus::Corrected, 0, 0),
        ]);
        assert_eq!(
            timing_sentences(&doc, &none_moved),
            [NOTHING_MOVED.to_string(), cannot_estimate_of("一")]
        );
    }

    #[test]
    fn timing_sentences_leave_tracks_without_frames_or_plan_out_of_the_judgement() {
        let doc = singing(&[("a", 1), ("b", 1)]);
        for status in [TimingStatus::NoFrames, TimingStatus::NoPlan] {
            let mixed = results(&[(1, TimingStatus::CannotEstimate, 0, 0), (2, status, 0, 0)]);
            assert_eq!(
                timing_sentences(&doc, &mixed),
                [CANNOT_ESTIMATE],
                "{status:?}"
            );
            let alone = results(&[(1, status, 0, 0), (2, status, 0, 0)]);
            assert_eq!(
                timing_sentences(&doc, &alone),
                [NOTHING_MOVED],
                "{status:?}"
            );
        }
    }

    #[test]
    fn timing_sentences_leave_tracks_without_notes_out_of_the_judgement() {
        let doc = singing(&[("空", 0), ("b", 1)]);
        let of = |status, moved| {
            timing_sentences(
                &doc,
                &results(&[
                    (1, TimingStatus::CannotEstimate, 0, 0),
                    (2, status, moved, 0),
                ]),
            )
        };
        // 音符のないトラックの行は出さない
        assert_eq!(
            of(TimingStatus::Corrected, 1),
            ["1 個の音符のタイミングを補正しました"]
        );
        // 音符のあるトラックがすべて推定できなければ、「すべて」の文になる
        assert_eq!(of(TimingStatus::CannotEstimate, 0), [CANNOT_ESTIMATE]);
        // 判定に残るトラックがなければ、K は 0
        assert_eq!(of(TimingStatus::NoFrames, 0), [NOTHING_MOVED]);
        let empty = singing(&[("空", 0)]);
        assert_eq!(
            timing_sentences(&empty, &results(&[(1, TimingStatus::CannotEstimate, 0, 0)])),
            [NOTHING_MOVED]
        );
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
                notices(&document(doc_key, record), false),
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
            notices(&document(c, record(&[(1, c), (2, d)])), false),
            vec![KEY_CHANGED_NOTICE]
        );
        // 1 つ目だけが違う
        assert_eq!(
            notices(&document(c, record(&[(1, d), (2, c)])), false),
            vec![KEY_CHANGED_NOTICE]
        );
        // すべて同じ
        assert_eq!(
            notices(&document(c, record(&[(1, c), (2, c)])), false),
            Vec::<&str>::new()
        );
        // 記録のキーがなければ、知らせはない
        assert_eq!(
            notices(&document(c, record(&[])), false),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn the_key_notice_follows_the_song_key_only_for_tracks_that_follow_it() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let tracks = [TrackKey::SameAsSong, own(d)];
        let none = Vec::<&str>::new();
        assert_eq!(
            notices(&recorded(c, &tracks, &[(1, c), (2, d)]), false),
            none
        );
        // 曲のキーを D に変えると、「曲のキーと同じ」のトラック 1 の記録と違う
        assert_eq!(
            notices(&recorded(d, &tracks, &[(1, c), (2, d)]), false),
            vec![KEY_CHANGED_NOTICE]
        );
        // 自分のキーを持つトラック 2 だけの記録なら、曲のキーを変えても出ない
        assert_eq!(notices(&recorded(c, &tracks, &[(2, d)]), false), none);
        assert_eq!(notices(&recorded(d, &tracks, &[(2, d)]), false), none);
    }

    #[test]
    fn the_key_notice_compares_effective_keys() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let records = [(1, c), (2, d)];
        // 曲のキーと同じキーを自分のキーにしても、有効なキーは変わらない
        assert_eq!(
            notices(&recorded(c, &[own(c), own(d)], &records), false),
            Vec::<&str>::new()
        );
        assert_eq!(
            notices(&recorded(c, &[own(None), own(d)], &records), false),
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
        assert_eq!(notices(&recorded(c, &tracks, &records), false), none);
        let tracks = [TrackKey::SameAsSong, own(d), own(d)];
        assert_eq!(notices(&recorded(c, &tracks, &records), false), none);
    }

    #[test]
    fn the_key_notice_ignores_removed_tracks() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        // トラック 1 の記録だけが今のキーと違う
        let doc = recorded(c, &[own(d), own(d)], &[(1, c), (2, d)]);
        assert_eq!(notices(&doc, false), vec![KEY_CHANGED_NOTICE]);
        let removed = doc.with_track_removed(TrackId(1), |_| None);
        assert!(removed.is_some(), "トラック 1 を削除できる");
        assert_eq!(notices(&removed.unwrap(), false), Vec::<&str>::new());
    }

    #[test]
    fn the_timing_notice_sits_between_the_key_and_the_reanalysis_notices() {
        const OFF: &str =
            "テンポか開始位置が変わり、補正したタイミングが拍とずれています。かけ直してください";
        assert_eq!(TIMING_OFF_NOTICE, OFF);
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let record = |reanalyzed| {
            Some(AutoPitchRecord {
                tracks: [(
                    TrackId(1),
                    TrackCorrection {
                        key: c,
                        timing: None,
                    },
                )]
                .into(),
                reanalyzed,
            })
        };
        // 3 つの条件がすべて真
        assert_eq!(
            notices(&document(d, record(true)), true),
            [KEY_CHANGED_NOTICE, OFF, REANALYZED_NOTICE]
        );
        // それぞれだけが真
        assert_eq!(
            notices(&document(d, record(false)), false),
            [KEY_CHANGED_NOTICE]
        );
        assert_eq!(notices(&document(c, record(false)), true), [OFF]);
        assert_eq!(
            notices(&document(c, record(true)), false),
            [REANALYZED_NOTICE]
        );
        // 記録がない
        assert_eq!(notices(&document(d, None), false), Vec::<&str>::new());
        assert_eq!(notices(&document(d, None), true), Vec::<&str>::new());
    }

    #[test]
    fn the_timing_off_memo_checks_each_version_once() {
        let first = Arc::new(Document::new());
        let second = Arc::new(Document::new());
        let mut memo = TimingOffMemo::default();
        assert!(memo.get(&first, || true));
        // 同じ版の間は、判定せずに前の結果を返す
        assert!(memo.get(&first, || false));
        assert!(memo.get(&Arc::clone(&first), || false));
        assert_eq!(memo.checks(), 1);
        // 版が替われば判定し直す。 中身が同じでも、別の `Arc` は別の版である
        assert!(!memo.get(&second, || false));
        assert!(!memo.get(&second, || true));
        assert_eq!(memo.checks(), 2);
        // 前の版に戻っても、判定し直す
        assert!(memo.get(&first, || true));
        assert_eq!(memo.checks(), 3);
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
