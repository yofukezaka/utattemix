//! ガイドの ①-3 と「補正」メニューが使う、お手本なしのピッチ補正の純粋な値と関数 (feature doc f062) と、一緒にかける
//! タイミングの補正の強さと結果の文 (feature doc f141、f203、f211)。 タイミングの結果の文 (`timing_sentences`) は
//! 「詳細」の選んだ音符の補正のステータス表示に出し、ガイドは同じ数 (`timing_outcome`) から短い文を作る。
//!
//! 強さ (しない・弱い・ふつう・強い) と音の高さの扱い、タイミングの強さ、結果の文、知らせの文、補正・取り消しの
//! 有効の条件を持つ。 画面にもセッションにも触れない。 強さと結果の文は UI 状態で、プロジェクトにもアプリの設定にも保存しない。

use std::sync::Arc;

use vox_core::{
    Document, PitchCorrectionCounts, PitchStrength, TimingStatus, TrackTimingResult,
    has_pitch_correction,
};

/// `キーが変わりました。かけ直してください` (補正の記録のキーが今の有効なキーと違うときの知らせ)。
pub const KEY_CHANGED_NOTICE: &str = "キーが変わりました。かけ直してください";
/// `テンポか開始位置が変わりました。…` (補正したタイミングが、今の拍の線とずれたときの知らせ)。
pub const TIMING_OFF_NOTICE: &str = "テンポか開始位置が変わりました。かけ直してください";
/// `解析し直しました。かけ直してください` (再解析で自動の値が消えたときの知らせ。 補正の値 (`center.auto`) が
/// 残り、タイミングの自動の値 (`timing.quantize`) だけが消えたときも出る)。
pub const REANALYZED_NOTICE: &str = "解析し直しました。かけ直してください";

/// ①-3 の補正の強さ。 起動時は `Normal` (ふつう)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CorrectionStrength {
    /// `しない`。 音の高さを補正しない。
    Off,
    Weak,
    #[default]
    Normal,
    Strong,
}

impl CorrectionStrength {
    /// 左から並べる順。
    pub const ALL: [CorrectionStrength; 4] = [Self::Off, Self::Weak, Self::Normal, Self::Strong];

    /// 全体の補正での、音の高さの扱い。
    pub fn pitch(self) -> PitchStrength {
        match self {
            Self::Off => PitchStrength::Off,
            Self::Weak => PitchStrength::Amount(0.5),
            Self::Normal => PitchStrength::Amount(0.8),
            Self::Strong => PitchStrength::Amount(1.0),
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

/// タイミングの結果の数。 K (始まりが動いた音符) と T (開始位置か長さを手で変えた音符) の、トラックを合わせた値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingCounts {
    pub moved: usize,
    pub hand_placed: usize,
}

/// タイミングの補正の結果。 ガイドの短い文と、ステータス表示の文 (`timing_sentences`) を、同じ値から作る。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimingOutcome {
    /// タイミングの数を出さない状態では `None`。
    pub corrected: Option<TimingCounts>,
    /// 直し方の文 (上から順)。
    pub fixes: Vec<String>,
}

/// タイミングの結果。 `doc` は適用する前の版 (上書きでは、手の値を消した版。 トラックの名前と音符の有無を読む)。
/// 強さが 0 なら、数も直し方の文もない。 テンポがないときと、判定に含めるトラックがすべて推定できないときは、数がなく直し方の
/// 文だけになる。 推定できないかは、音符がないトラックと、解析のフレームの値か計画がないトラックを除いて判定する。
pub fn timing_outcome(doc: &Document, results: &[TrackTimingResult]) -> TimingOutcome {
    let without_counts = |fixes: Vec<String>| TimingOutcome {
        corrected: None,
        fixes,
    };
    let any = |status| results.iter().any(|result| result.status == status);
    if any(TimingStatus::ZeroStrength) {
        return without_counts(Vec::new());
    }
    if any(TimingStatus::NoTempo) {
        return without_counts(vec![NO_TEMPO_SENTENCE.to_string()]);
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
        return without_counts(vec![CANNOT_ESTIMATE_SENTENCE.to_string()]);
    }
    TimingOutcome {
        corrected: Some(TimingCounts {
            moved: results.iter().map(|result| result.moved).sum(),
            hand_placed: results.iter().map(|result| result.hand_placed).sum(),
        }),
        fixes: judged
            .iter()
            .filter(|&&(_, cannot)| cannot)
            .map(|(name, _)| format!("「{name}」は、{CANNOT_ESTIMATE_SENTENCE}"))
            .collect(),
    }
}

/// ステータス表示に出すタイミングの結果の文 (数の行と、直し方の文)。 選んだ音符の補正と上書きで使う。 `doc` と `results` は
/// `timing_outcome` と同じ。 強さが 0 なら空。
pub fn timing_sentences(doc: &Document, results: &[TrackTimingResult]) -> Vec<String> {
    let TimingOutcome { corrected, fixes } = timing_outcome(doc, results);
    let Some(TimingCounts { moved, hand_placed }) = corrected else {
        return fixes;
    };
    let sentence = if moved == 0 {
        "タイミングを動かした音符はありません".to_string()
    } else if hand_placed == 0 {
        format!("{moved} 個の音符のタイミングを補正しました")
    } else {
        format!(
            "{moved} 個の音符のタイミングを補正しました。手で動かした {hand_placed} 個はそのままです"
        )
    };
    std::iter::once(sentence).chain(fixes).collect()
}

/// 音の高さを補正したときの数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PitchCounts {
    /// `center.auto` を書いた音符の数 (N。 範囲のすべての音符)。
    pub notes: usize,
    /// そのうち補正をかける時点で手で直した音符の数 (M。 音の高さを保った音符)。
    pub hand_edited: usize,
}

impl PitchCounts {
    /// 音の高さの扱い `pitch` の補正で、適用する前の版の数 `counts` から出す数。 音の高さを補正しなければ `None`。
    pub fn of(pitch: PitchStrength, counts: PitchCorrectionCounts) -> Option<Self> {
        match pitch {
            PitchStrength::Off => None,
            PitchStrength::Amount(_) => Some(Self {
                notes: counts.notes,
                hand_edited: counts.hand_edited,
            }),
        }
    }
}

/// 補正・取り消し・全体の上書きを押した後に出す結果。 数は、コマンドを適用する前の版で数えたもの (上書きでは、手の値を
/// 消した版)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorrectionResult {
    /// 補正した。
    Applied {
        /// 音の高さを補正した数。 音の高さを補正しなかった (`しない`) ときは `None`。
        pitch: Option<PitchCounts>,
        /// タイミングの結果 (`timing_outcome`)。
        timing: TimingOutcome,
    },
    /// 取り消した。 `cleared` は `center.auto` か `timing.quantize` を消した音符の数 (N)、`kept` はそのうち適用する前の版で補正の保留の印か
    /// `center.manual` を持っていた音符の数 (M。 取り消しで音の高さが変わらない音符)。
    Cleared { cleared: usize, kept: usize },
}

impl CorrectionResult {
    /// ①-3 に出す結果の短い文。 音の高さとタイミングのうち、数がある方を言う。 音の高さを補正せず、タイミングの数も
    /// ない補正は `None` (直し方の文だけを出す)。
    pub fn summary(&self) -> Option<String> {
        match self {
            Self::Applied { pitch, timing } => {
                let moved = timing.corrected.map(|counts| counts.moved);
                match (pitch.map(|counts| counts.notes), moved) {
                    (Some(notes), Some(moved)) => Some(format!(
                        "音の高さ {notes} 個、タイミング {moved} 個を補正しました"
                    )),
                    (Some(notes), None) => Some(format!("音の高さ {notes} 個を補正しました")),
                    (None, Some(moved)) => Some(format!("タイミング {moved} 個を補正しました")),
                    (None, None) => None,
                }
            }
            Self::Cleared { cleared, .. } => Some(format!("{cleared} 個の補正を取り消しました")),
        }
    }

    /// 結果の文のホバー。 手で直した高さと、手で動かした位置が、そのままであること。 どちらもなければ `None`。 取り消しと、
    /// タイミングの数を出さない補正では、位置は言わない。
    pub fn kept_hint(&self) -> Option<String> {
        let (pitches, positions) = match self {
            Self::Applied { pitch, timing } => (
                pitch.map_or(0, |counts| counts.hand_edited),
                timing.corrected.map_or(0, |counts| counts.hand_placed),
            ),
            Self::Cleared { kept, .. } => (*kept, 0),
        };
        match (pitches, positions) {
            (0, 0) => None,
            (_, 0) => Some(format!("手で直した {pitches} 個の高さは、そのままです")),
            (0, _) => Some(format!("手で動かした {positions} 個の位置は、そのままです")),
            _ => Some(format!(
                "手で直した {pitches} 個の高さと、手で動かした {positions} 個の位置は、そのままです"
            )),
        }
    }

    /// 結果の文の下に出す直し方の文 (上から順)。 取り消しにはない。
    pub fn fixes(&self) -> &[String] {
        match self {
            Self::Applied { timing, .. } => &timing.fixes,
            Self::Cleared { .. } => &[],
        }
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
    50
}

/// 最後に commit した版の補正の記録から決める知らせ。 キー、線とのずれ、再解析の知らせの順。 `timing_off` は、同じ版に
/// ついての `Session::timing_is_off_the_lines` の結果 (`TimingOffMemo`)。
pub fn notices(doc: &Document, timing_off: bool) -> Vec<&'static str> {
    let Some(record) = doc.auto_pitch() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    // 比べる今のキーは、トラックごとの有効なキー。 削除したトラックの記録は見ない。 音の高さの補正の値を持たないトラックは
    // (`しない` で補正した後など)、キーを変えても変わるものがないので比べない
    let key_changed = doc.tracks().iter().any(|track| {
        record.tracks.get(&track.id).is_some_and(|recorded| {
            recorded.key != track.key.effective(doc.key()) && has_pitch_correction(track)
        })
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
    use crate::test_notes::base_note;
    use vox_core::{
        AnalysisHash, AutoPitchRecord, Cents, FrameCount, KeyChoice, KeyMode, MusicalKey, Note,
        NoteId, OutputSpan, Phrase, SourceHash, TimingStatus, TrackCorrection, TrackFrame, TrackId,
        TrackKey, TrackRole, VocalAnalysis,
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

    /// 音符が持つ補正の値。
    #[derive(Debug, Clone, Copy)]
    enum Value {
        /// 音の高さの補正の値 (`center.auto`)。
        Pitch,
        /// タイミングの補正の値 (`timing.quantize`) だけ。
        TimingOnly,
        /// どちらもない。
        Nothing,
    }

    /// トラック `id` の解析結果を、`value` を持つ音符 1 つにする。
    fn with_vocal_note(doc: &Document, id: u64, value: Value) -> Document {
        let mut note = short_note(0);
        match value {
            Value::Pitch => note.center.auto = Some(Cents(6000.0)),
            Value::TimingOnly => {
                note.timing.quantize = Some(OutputSpan {
                    start: TrackFrame(0),
                    len: FrameCount(24000),
                });
            }
            Value::Nothing => {}
        }
        let phrase = Phrase::new(vec![note]);
        assert!(phrase.is_some(), "フレーズを作れる");
        let analysis = VocalAnalysis {
            frames: AnalysisHash([0; 32]),
            phrases: vec![Arc::new(phrase.unwrap())],
            next_note_id: NoteId(100),
        };
        let replaced = doc.with_track_analysis(TrackId(id), Some(analysis));
        assert!(replaced.is_some(), "解析結果を置ける");
        replaced.unwrap()
    }

    /// トラックのキーが `track_keys` の歌ってみたボーカル (識別子は 1 から順) のドキュメント。 どのトラックも、音の高さの
    /// 補正の値を持つ音符がある。
    fn tracks_of(track_keys: &[TrackKey]) -> Document {
        let mut doc = Document::new();
        for &key in track_keys {
            doc = doc.with_track_added(TrackRole::CoverVocal, SourceHash([0; 32]), "t".to_string());
            let added = doc.tracks().last().map(|track| (**track).clone());
            assert!(added.is_some(), "足したトラックがある");
            let mut track = added.unwrap();
            track.key = key;
            let id = track.id;
            let replaced = doc.with_track_replaced(track);
            assert!(replaced.is_some(), "トラックを置き換えられる");
            doc = with_vocal_note(&replaced.unwrap(), id.0, Value::Pitch);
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
        assert_eq!(
            CorrectionStrength::ALL,
            [
                CorrectionStrength::Off,
                CorrectionStrength::Weak,
                CorrectionStrength::Normal,
                CorrectionStrength::Strong
            ]
        );
        // `しない` は、補正率 0% とは別の指定
        assert_eq!(
            CorrectionStrength::ALL.map(CorrectionStrength::pitch),
            [
                PitchStrength::Off,
                PitchStrength::Amount(0.5),
                PitchStrength::Amount(0.8),
                PitchStrength::Amount(1.0)
            ]
        );
        assert_eq!(
            CorrectionStrength::ALL.map(CorrectionStrength::label),
            ["しない", "弱い", "ふつう", "強い"]
        );
        assert_eq!(CorrectionStrength::default(), CorrectionStrength::Normal);
        assert_eq!(default_percent(), 50);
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

    /// 補正の結果。 `counts` は (K, T)。 `None` はタイミングの数を出さない状態。
    fn applied(
        notes: usize,
        hand_edited: usize,
        counts: Option<(usize, usize)>,
        fixes: &[&str],
    ) -> CorrectionResult {
        CorrectionResult::Applied {
            pitch: Some(PitchCounts { notes, hand_edited }),
            timing: TimingOutcome {
                corrected: counts.map(|(moved, hand_placed)| TimingCounts { moved, hand_placed }),
                fixes: fixes.iter().map(|fix| fix.to_string()).collect(),
            },
        }
    }

    /// 音の高さを補正しなかった結果。 `counts` は (K, T)。
    fn applied_without_pitch(counts: Option<(usize, usize)>, fixes: &[&str]) -> CorrectionResult {
        CorrectionResult::Applied {
            pitch: None,
            timing: outcome(counts, fixes),
        }
    }

    #[test]
    fn without_pitch_the_summary_names_only_the_timing_and_is_absent_without_counts() {
        let summary = |counts| applied_without_pitch(counts, &[]).summary();
        assert_eq!(
            summary(Some((0, 0))).as_deref(),
            Some("タイミング 0 個を補正しました")
        );
        assert_eq!(
            summary(Some((12, 0))).as_deref(),
            Some("タイミング 12 個を補正しました")
        );
        assert_eq!(
            summary(Some((12, 3))).as_deref(),
            Some("タイミング 12 個を補正しました")
        );
        assert_eq!(summary(None), None);
        // 直し方の文は、結果の文がなくても出す
        assert_eq!(applied_without_pitch(None, &["a"]).fixes(), ["a"]);
    }

    #[test]
    fn without_pitch_the_hint_names_only_the_kept_positions() {
        let hint = |counts| applied_without_pitch(counts, &[]).kept_hint();
        assert_eq!(hint(Some((0, 0))), None);
        assert_eq!(hint(Some((12, 0))), None);
        for counts in [(0, 3), (12, 3)] {
            assert_eq!(
                hint(Some(counts)).as_deref(),
                Some("手で動かした 3 個の位置は、そのままです"),
                "{counts:?}"
            );
        }
        assert_eq!(hint(None), None);
    }

    #[test]
    fn the_applied_summary_names_the_timing_only_when_it_was_corrected() {
        let summary = |notes, counts| applied(notes, 0, counts, &[]).summary();
        let cases = [
            (0, None, "音の高さ 0 個を補正しました"),
            (1, None, "音の高さ 1 個を補正しました"),
            (128, None, "音の高さ 128 個を補正しました"),
            (
                0,
                Some((0, 0)),
                "音の高さ 0 個、タイミング 0 個を補正しました",
            ),
            (
                1,
                Some((0, 0)),
                "音の高さ 1 個、タイミング 0 個を補正しました",
            ),
            (
                1,
                Some((1, 0)),
                "音の高さ 1 個、タイミング 1 個を補正しました",
            ),
            (
                128,
                Some((96, 2)),
                "音の高さ 128 個、タイミング 96 個を補正しました",
            ),
        ];
        for (notes, counts, expected) in cases {
            assert_eq!(summary(notes, counts).as_deref(), Some(expected));
        }
    }

    #[test]
    fn the_cleared_summary_counts_the_notes() {
        let summary = |cleared| CorrectionResult::Cleared { cleared, kept: 0 }.summary();
        for (cleared, expected) in [
            (0, "0 個の補正を取り消しました"),
            (1, "1 個の補正を取り消しました"),
            (128, "128 個の補正を取り消しました"),
        ] {
            assert_eq!(summary(cleared).as_deref(), Some(expected));
        }
    }

    #[test]
    fn the_applied_hint_names_the_kept_pitches_and_positions() {
        let hint = |hand_edited, counts| applied(128, hand_edited, counts, &[]).kept_hint();
        assert_eq!(hint(0, Some((96, 0))), None);
        assert_eq!(
            hint(1, Some((96, 0))).as_deref(),
            Some("手で直した 1 個の高さは、そのままです")
        );
        assert_eq!(
            hint(0, Some((96, 1))).as_deref(),
            Some("手で動かした 1 個の位置は、そのままです")
        );
        assert_eq!(
            hint(1, Some((96, 1))).as_deref(),
            Some("手で直した 1 個の高さと、手で動かした 1 個の位置は、そのままです")
        );
        assert_eq!(
            hint(3, Some((96, 2))).as_deref(),
            Some("手で直した 3 個の高さと、手で動かした 2 個の位置は、そのままです")
        );
        // K が 0 でも、T が 1 以上なら出す
        assert_eq!(
            hint(0, Some((0, 1))).as_deref(),
            Some("手で動かした 1 個の位置は、そのままです")
        );
        // タイミングの数を出さない状態では、T は 0
        assert_eq!(hint(0, None), None);
        assert_eq!(
            hint(3, None).as_deref(),
            Some("手で直した 3 個の高さは、そのままです")
        );
    }

    #[test]
    fn the_cleared_hint_names_only_the_kept_pitches() {
        let hint = |kept| CorrectionResult::Cleared { cleared: 128, kept }.kept_hint();
        assert_eq!(hint(0), None);
        assert_eq!(
            hint(1).as_deref(),
            Some("手で直した 1 個の高さは、そのままです")
        );
        assert_eq!(
            hint(3).as_deref(),
            Some("手で直した 3 個の高さは、そのままです")
        );
    }

    #[test]
    fn only_an_applied_result_has_fix_sentences() {
        assert_eq!(applied(2, 0, None, &["a", "b"]).fixes(), ["a", "b"]);
        assert_eq!(
            applied(2, 0, Some((1, 0)), &[]).fixes(),
            Vec::<String>::new()
        );
        let cleared = CorrectionResult::Cleared {
            cleared: 2,
            kept: 1,
        };
        assert_eq!(cleared.fixes(), Vec::<String>::new());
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
        base_note(index + 1, index * 48000, 24000)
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

    /// `timing_outcome` の期待値。 `counts` は (K, T)。
    fn outcome(counts: Option<(usize, usize)>, fixes: &[&str]) -> TimingOutcome {
        TimingOutcome {
            corrected: counts.map(|(moved, hand_placed)| TimingCounts { moved, hand_placed }),
            fixes: fixes.iter().map(|fix| fix.to_string()).collect(),
        }
    }

    #[test]
    fn timing_outcome_has_no_counts_at_zero_strength_without_tempo_and_when_none_can_be_estimated()
    {
        let doc = singing(&[("a", 1), ("b", 1)]);
        let zero = results(&[
            (1, TimingStatus::ZeroStrength, 0, 1),
            (2, TimingStatus::ZeroStrength, 0, 0),
        ]);
        assert_eq!(timing_outcome(&doc, &zero), outcome(None, &[]));
        let no_tempo = results(&[
            (1, TimingStatus::NoTempo, 0, 1),
            (2, TimingStatus::NoTempo, 0, 0),
        ]);
        assert_eq!(timing_outcome(&doc, &no_tempo), outcome(None, &[NO_TEMPO]));
        let cannot = results(&[
            (1, TimingStatus::CannotEstimate, 0, 1),
            (2, TimingStatus::CannotEstimate, 0, 0),
        ]);
        assert_eq!(
            timing_outcome(&doc, &cannot),
            outcome(None, &[CANNOT_ESTIMATE])
        );
    }

    #[test]
    fn timing_outcome_counts_the_moved_and_hand_placed_notes() {
        let doc = singing(&[("a", 1), ("b", 1)]);
        let of = |moved, hand_placed| {
            timing_outcome(
                &doc,
                &results(&[(1, TimingStatus::Corrected, moved, hand_placed)]),
            )
        };
        assert_eq!(of(0, 0), outcome(Some((0, 0)), &[]));
        assert_eq!(of(0, 1), outcome(Some((0, 1)), &[]));
        assert_eq!(of(1, 0), outcome(Some((1, 0)), &[]));
        assert_eq!(of(1, 1), outcome(Some((1, 1)), &[]));
        let both = results(&[
            (1, TimingStatus::Corrected, 32, 1),
            (2, TimingStatus::Corrected, 64, 2),
        ]);
        assert_eq!(timing_outcome(&doc, &both), outcome(Some((96, 3)), &[]));
    }

    #[test]
    fn timing_outcome_keeps_the_counts_when_only_some_tracks_cannot_be_estimated() {
        let doc = singing(&[("一", 1), ("二", 1)]);
        let mixed = results(&[
            (1, TimingStatus::CannotEstimate, 0, 0),
            (2, TimingStatus::Corrected, 1, 0),
        ]);
        let named = cannot_estimate_of("一");
        assert_eq!(
            timing_outcome(&doc, &mixed),
            outcome(Some((1, 0)), &[&named])
        );
    }

    #[test]
    fn timing_outcome_counts_zero_without_any_track_to_judge() {
        let empty = singing(&[("空", 0)]);
        let found = results(&[(1, TimingStatus::CannotEstimate, 0, 0)]);
        assert_eq!(timing_outcome(&empty, &found), outcome(Some((0, 0)), &[]));
        let doc = singing(&[("a", 1)]);
        let without_frames = results(&[(1, TimingStatus::NoFrames, 0, 0)]);
        assert_eq!(
            timing_outcome(&doc, &without_frames),
            outcome(Some((0, 0)), &[])
        );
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
        assert_eq!(REANALYZED_NOTICE, "解析し直しました。かけ直してください");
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
    fn the_key_notice_needs_a_pitch_value_on_the_recorded_track() {
        let c = key(0, KeyMode::Major);
        let d = key(2, KeyMode::Major);
        let base = recorded(
            d,
            &[TrackKey::SameAsSong, TrackKey::SameAsSong],
            &[(1, c), (2, d)],
        );
        // 記録のキーが違うのはトラック 1 だけ。 その音符の値が、音の高さの補正の値のときだけ知らせる
        for (value, expected) in [
            (Value::Pitch, vec![KEY_CHANGED_NOTICE]),
            (Value::TimingOnly, Vec::new()),
            (Value::Nothing, Vec::new()),
        ] {
            let doc = with_vocal_note(&base, 1, value);
            assert_eq!(notices(&doc, false), expected, "{value:?}");
        }
        // 解析結果がないトラックも同じ
        let without_analysis = base.with_track_analysis(TrackId(1), None);
        assert!(without_analysis.is_some(), "解析結果を外せる");
        assert_eq!(
            notices(&without_analysis.unwrap(), false),
            Vec::<&str>::new()
        );
        // 再解析と、線とのずれの知らせは、値がなくても出す
        let mut record = base.auto_pitch().cloned().unwrap();
        record.reanalyzed = true;
        let doc = with_vocal_note(&base, 1, Value::Nothing).with_auto_pitch(Some(record));
        assert_eq!(notices(&doc, true), [TIMING_OFF_NOTICE, REANALYZED_NOTICE]);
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
        const OFF: &str = "テンポか開始位置が変わりました。かけ直してください";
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
