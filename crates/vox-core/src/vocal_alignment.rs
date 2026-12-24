//! 歌い出しの自動補正 (f135) の、セッションの状態を持たない部分。 探索に渡す始まりの組み立て、適用の条件、
//! ①-2 に並べる位置、ステータス表示の結果の行の型を置く。
//!
//! 位置は「ボーカルの開始位置補正の秒 − 使うカラオケの開始位置補正の秒」の相対の秒で扱う。 ボーカルを後ろへ
//! 動かす向きが正。

use vox_analysis::{AlignmentSearch, ShiftRange, is_worth_moving};
use vox_model::{
    AnalysisFrames, Cents, Document, FrameOffset, Note, OFFSET_LIMIT_SECONDS, Seconds, SourceHash,
    TimeMap, Track, TrackId, VocalAnalysis,
};

use crate::{AlignmentOutcome, VocalAlignment};

/// 同じ位置とみなす差 (秒)。 これより小さければ同じ。
const SAME_POSITION_SECONDS: f64 = 0.001;

/// 秒の差を丸める単位の逆数 (1 ns)。
const DIFFERENCE_STEPS_PER_SECOND: f64 = 1e9;

/// ①-2 に並べる位置の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VocalPositionKind {
    /// 探索を始めたときの位置。
    Original,
    /// 最良の位置。
    Best,
    /// ほかの候補。
    Other,
}

/// ①-2 に並べる位置の 1 つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VocalPosition {
    pub kind: VocalPositionKind,
    /// 元の位置からの差。 ボーカルを後ろへ動かす向きが正。
    pub shift: Seconds,
    /// 押したときに `Command::SetOffset` に渡す値。
    pub offset: FrameOffset,
    /// 開始位置補正の限度の中か。
    pub selectable: bool,
    /// 今の位置か。
    pub current: bool,
}

/// ステータス表示の、探索の結果の行。
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentReport {
    pub track: TrackId,
    pub track_name: String,
    pub outcome: ReportOutcome,
}

/// 結果の行の中身。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReportOutcome {
    /// 動かした。 `shift` は元の位置からの差 (ボーカルを後ろへ動かす向きが正)。
    Moved { shift: Seconds },
    /// 30 ms 未満なので動かさなかった。
    InPlace,
    /// 合う位置がなかった。
    NotFound,
    /// 手の印があるので、自動では動かさなかった。
    KeptManual,
    /// 自動の探索が失敗した。
    Failed,
}

/// 探索を始めた時点の、ボーカルとカラオケの組と開始位置。 適用するときに、今の版と比べる。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AlignmentStart {
    pub(crate) track: TrackId,
    pub(crate) source: SourceHash,
    /// ボーカルのトラックの名前 (ジョブの行と、失敗の知らせに使う)。
    pub(crate) track_name: String,
    pub(crate) offset: FrameOffset,
    pub(crate) karaoke: TrackId,
    pub(crate) karaoke_source: SourceHash,
    pub(crate) karaoke_offset: FrameOffset,
    /// 自動で始めた探索か。
    pub(crate) automatic: bool,
}

impl AlignmentStart {
    /// ボーカルのトラックと音源の組。 同じトラックかどうかは、この組で決める。
    pub(crate) fn vocal_pair(&self) -> (TrackId, SourceHash) {
        (self.track, self.source)
    }

    /// 版 `document` に、始めたときのボーカルがあり、使うカラオケが始めたときと同じ組か。
    pub(crate) fn pairs_remain(&self, document: &Document) -> bool {
        let vocal = document
            .tracks()
            .iter()
            .any(|track| track.id == self.track && track.source == self.source);
        let karaoke = document
            .used_karaoke()
            .is_some_and(|track| (track.id, track.source) == (self.karaoke, self.karaoke_source));
        vocal && karaoke
    }

    /// 版 `document` に結果を適用してよいか。 組が同じで、ボーカルとカラオケの開始位置が始めたときのままであること。
    /// 自動で始めた探索は、ボーカルに手の印がないことも要る。
    pub(crate) fn still_applies(&self, document: &Document) -> bool {
        self.pairs_remain(document)
            && document
                .used_karaoke()
                .is_some_and(|karaoke| karaoke.offset == self.karaoke_offset)
            && document.tracks().iter().any(|track| {
                track.id == self.track
                    && track.offset == self.offset
                    && !(self.automatic && track.offset_by_hand)
            })
    }
}

// 自動の探索の待ち。 番号は、design doc の「待ちでいられる条件」と「探索が自動で始まる条件」の番号。
// 待ち 1 (同じ識別子と音源のトラックが今の版にある) は、`VocalState` を作れること。 開始 1 は、待ちの集合にあること。

/// 待ちと開始の判断に使う、ボーカル 1 つの今の状態。
#[derive(Debug, Clone, Copy)]
pub(crate) struct VocalState {
    pub(crate) offset_by_hand: bool,
    /// 試した結果があるか (前のカラオケでの結果を含む)。
    pub(crate) tried: bool,
    pub(crate) analyzed: bool,
    pub(crate) analyzing: bool,
    pub(crate) searching: bool,
}

/// 待ちと開始の判断に使う、使うカラオケの今の状態。
#[derive(Debug, Clone, Copy)]
pub(crate) struct KaraokeState {
    pub(crate) readable: bool,
    /// 判定済みか (判定に使ったカラオケが、使うカラオケである)。
    pub(crate) judged: bool,
    pub(crate) judging: bool,
    /// この起動で判定が最後まで動いたか。
    pub(crate) ran: bool,
}

/// 待ち 2: 手の印がなく、試した結果もない。
fn is_unmarked_and_untried(vocal: VocalState) -> bool {
    !vocal.offset_by_hand && !vocal.tried
}

/// 待ち 3: ボーカルが解析済みか、解析が動いている。
fn has_or_gets_analysis(vocal: VocalState) -> bool {
    vocal.analyzed || vocal.analyzing
}

/// 待ち 4: 使うカラオケがない。 または、音源を読め、判定済み・判定中・最後まで動いた、のどれかである。
fn karaoke_allows_waiting(karaoke: Option<KaraokeState>) -> bool {
    karaoke.is_none_or(|karaoke| {
        karaoke.readable && (karaoke.judged || karaoke.judging || karaoke.ran)
    })
}

/// 開始 2: ボーカルの解析が済んでいて、解析し直しも動いていない。
fn is_analysis_over(vocal: VocalState) -> bool {
    vocal.analyzed && !vocal.analyzing
}

/// 開始 3: 使うカラオケの音源を読める。
fn is_karaoke_readable(karaoke: Option<KaraokeState>) -> bool {
    karaoke.is_some_and(|karaoke| karaoke.readable)
}

/// 開始 4: 判定が動いておらず、判定済みか、この起動で最後まで動いた。
fn is_judgement_over(karaoke: Option<KaraokeState>) -> bool {
    karaoke.is_some_and(|karaoke| !karaoke.judging && (karaoke.judged || karaoke.ran))
}

/// 開始 5: そのトラックの探索が動いていない。
fn is_not_searching(vocal: VocalState) -> bool {
    !vocal.searching
}

/// 待ちでいられるか (待ち 1〜4)。 `vocal` は、待ちのトラックが今の版になければ `None`。
pub(crate) fn may_wait(vocal: Option<VocalState>, karaoke: Option<KaraokeState>) -> bool {
    vocal.is_some_and(|vocal| is_unmarked_and_untried(vocal) && has_or_gets_analysis(vocal))
        && karaoke_allows_waiting(karaoke)
}

/// 待ちのトラックの探索を始めるか (開始 2〜5)。
pub(crate) fn may_start(vocal: VocalState, karaoke: Option<KaraokeState>) -> bool {
    is_analysis_over(vocal)
        && is_karaoke_readable(karaoke)
        && is_judgement_over(karaoke)
        && is_not_searching(vocal)
}

/// 突き合わせに使う始まりの時刻 (カラオケの元音源の秒) と、ボーカルを動かせる範囲。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AlignmentInput {
    pub(crate) note_starts: Vec<Seconds>,
    pub(crate) voiced_starts: Vec<Seconds>,
    pub(crate) range: ShiftRange,
}

/// 開始位置補正 `offset` (サンプルレート `sample_rate` のフレーム) の秒。
pub(crate) fn offset_seconds(offset: FrameOffset, sample_rate: u32) -> f64 {
    offset.0 as f64 / f64::from(sample_rate)
}

/// `from` から `to` までの秒の差。 足し引きの丸めで 30 ms ちょうどが満たなくならないように、1 ns に丸める。
pub(crate) fn difference(from: Seconds, to: Seconds) -> Seconds {
    Seconds(((to.0 - from.0) * DIFFERENCE_STEPS_PER_SECOND).round() / DIFFERENCE_STEPS_PER_SECOND)
}

/// F0 を持つフレームの続きの、最初のフレームの番号。
pub(crate) fn voiced_run_starts(f0: &[Option<Cents>]) -> impl Iterator<Item = usize> + '_ {
    f0.iter()
        .enumerate()
        .filter(|&(index, value)| value.is_some() && (index == 0 || f0[index - 1].is_none()))
        .map(|(index, _)| index)
}

/// ボーカルの探索の入力を作る。 音符の始まりと有声の区間の始まりを、時間マップ `map` で出力時刻に写し、ボーカルの
/// 開始位置補正を足し、カラオケの開始位置補正 `karaoke_offset` (秒) を引く。 無音にした音符と、始まりがその音符の
/// 元音源の範囲に入る有声の区間は除く。 範囲は、ボーカルの開始位置補正が限度を超えない分に狭める。
pub(crate) fn alignment_input(
    vocal: &Track,
    analysis: &VocalAnalysis,
    frames: Option<&AnalysisFrames>,
    map: &TimeMap,
    sample_rate: u32,
    karaoke_offset: f64,
) -> AlignmentInput {
    let rate = f64::from(sample_rate);
    let vocal_offset = offset_seconds(vocal.offset, sample_rate);
    let audible =
        |source: f64| Seconds(map.output_at(source) / rate + vocal_offset - karaoke_offset);
    let notes: Vec<&Note> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .collect();
    let note_starts = notes
        .iter()
        .filter(|note| !note.muted)
        .map(|note| audible(note.src.start.0 as f64))
        .collect();
    let voiced_starts = frames
        .into_iter()
        .flat_map(|frames| {
            let hop = u64::from(frames.hop());
            voiced_run_starts(frames.f0()).map(move |frame| frame as u64 * hop)
        })
        .filter(|&source| {
            !notes
                .iter()
                .any(|note| note.muted && (note.src.start.0..note.src.end.0).contains(&source))
        })
        .map(|source| audible(source as f64))
        .collect();
    let limit = OFFSET_LIMIT_SECONDS as f64;
    let full = ShiftRange::FULL;
    AlignmentInput {
        note_starts,
        voiced_starts,
        range: ShiftRange {
            earliest: Seconds(full.earliest.0.max(-limit - vocal_offset).min(0.0)),
            latest: Seconds(full.latest.0.min(limit - vocal_offset).max(0.0)),
        },
    }
}

/// 元の位置 `original` (相対の秒) から探した結果を、相対の秒の位置にする。
pub(crate) fn outcome_of(original: Seconds, search: &AlignmentSearch) -> AlignmentOutcome {
    let position = |shift: Seconds| Seconds(original.0 + shift.0);
    match search {
        AlignmentSearch::Found { best, others } => AlignmentOutcome::Found {
            best: position(best.shift),
            others: others.iter().map(|peak| position(peak.shift)).collect(),
        },
        AlignmentSearch::NotFound(_) => AlignmentOutcome::NotFound,
    }
}

/// ①-2 に並べる位置 (元の位置、最良、ほかの順)。 元の位置から 30 ms 未満の最良とほかは出さない。
/// 合う位置がなかった結果なら空。 `karaoke_offset`・`vocal_offset` は今の開始位置補正の秒、`sample_rate` は
/// ボーカルのサンプルレート。
pub(crate) fn positions_of(
    result: &VocalAlignment,
    karaoke_offset: f64,
    vocal_offset: f64,
    sample_rate: u32,
) -> Vec<VocalPosition> {
    let AlignmentOutcome::Found { best, others } = &result.outcome else {
        return Vec::new();
    };
    let position = |kind, at: Seconds| {
        let offset = ((karaoke_offset + at.0) * f64::from(sample_rate)).round() as i64;
        let limit = FrameOffset::limit(sample_rate).0;
        VocalPosition {
            kind,
            shift: difference(result.original, at),
            offset: FrameOffset(offset),
            selectable: (-limit..=limit).contains(&offset),
            current: (vocal_offset - karaoke_offset - at.0).abs() < SAME_POSITION_SECONDS,
        }
    };
    let candidates = std::iter::once((VocalPositionKind::Best, *best)).chain(
        others
            .iter()
            .map(|&other| (VocalPositionKind::Other, other)),
    );
    std::iter::once(position(VocalPositionKind::Original, result.original))
        .chain(
            candidates
                .map(|(kind, at)| position(kind, at))
                .filter(|listed| is_worth_moving(listed.shift)),
        )
        .collect()
}
