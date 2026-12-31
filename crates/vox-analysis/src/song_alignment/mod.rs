//! 原曲とカラオケの時間の対応を求める。 段ごとに 1 ファイルの純粋な計算に分ける。

use std::ops::Range;

use vox_model::{SAMPLE_RATE_RANGE, Seconds};

use crate::AnalysisProgress;
use crate::karaoke::resample_karaoke;
use crate::onset_envelope::envelope_of;
use crate::progress::{OverallProgress, StageProgress};
use crate::stats::median;
use crate::tempo::beat_seconds;

use chains::{Chain, Competitor, closest_competitor, longest_chains};
use chroma::{Chroma, chroma_of};
use refine::{MatchedPoint, refine_points};
use span::{choose_chain, is_partial, matched_span};
use time_points::{TimeRelation, time_relation};
use tuning::{
    BEAT_SECONDS_DEFAULT, BEAT_SECONDS_MAX, BEAT_SECONDS_MIN, CHROMA_END, CHROMA_FRAME_SECONDS,
    KARAOKE_ENVELOPE_END, MIN_MATCH_FRAMES, MIN_SECONDS, PARTIAL_SCORE_MIN, RESAMPLE_END,
    ROTATION_END, SONG_ENVELOPE_END, WHOLE_SCORE_FRAMES_MIN, WINDOW_END,
};
use windows::{Window, choose_rotation, window_candidates, windows_of};

mod chains;
mod chroma;
mod parallel;
mod refine;
mod span;
mod time_points;
mod tuning;
mod windows;

pub use time_points::TimePoint;

/// 曲の位置合わせの結果。
#[derive(Debug, Clone, PartialEq)]
pub enum SongAlignment {
    Aligned(AlignedSongs),
    /// 合わない。 誤りではない。
    NotAligned,
}

/// 合った原曲とカラオケの時間の対応。
#[derive(Debug, Clone, PartialEq)]
pub struct AlignedSongs {
    /// 「組の開始位置 − カラオケの開始位置」の秒。
    pub position: Seconds,
    /// 原曲かカラオケの鳴っている時間の一部だけが合うか。
    pub partial: bool,
    pub tempo: SongTempo,
}

/// 原曲とカラオケのテンポの関係。
#[derive(Debug, Clone, PartialEq)]
pub enum SongTempo {
    Same,
    /// 原曲の元音源の秒から、対応した後の秒への点の列。 2 点以上で、どちらの値も点ごとに増え、最初の点は
    /// 2 つの値が同じ。
    Different(Vec<TimePoint>),
}

/// 測定用の内訳。 「合わない」でも、そこまでに分かった値を持つ。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongAlignmentDetails {
    /// 「合わない」の理由。 合ったら `None`。
    pub reason: Option<SongMismatch>,
    /// 音名の回転。 原曲の音名 `c` が、カラオケの音名 `(c + r) % 12` に当たる `r`。
    pub rotation: Option<u8>,
    /// 速さの比 (カラオケの時間 ÷ 原曲の時間) の最小と最大。 直した点の隣どうしの傾きで、点が 2 つに
    /// 満たなければ、選んだ続きの候補の比。
    pub ratio_range: Option<(f64, f64)>,
    /// 選んだ続きが合う、原曲の範囲。
    pub span: Option<(Seconds, Seconds)>,
    /// 選んだ続きの、全体が合う範囲に入る窓の候補の度合いの平均。 続きがないか、そういう窓がなければ
    /// `None`。
    pub similarity: Option<f64>,
    pub competitor: Option<CompetitorDetails>,
    /// 直せた点の数。
    pub point_count: usize,
}

/// 選んだ続きと競合する続き。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompetitorDetails {
    /// 競合に当てたときの相対の位置。
    pub position: Seconds,
    /// `A / C − 1`。 `A` は選んだ続き、`C` は競合の、重なる窓での度合いの和。 `C` が 0 なら正の無限大、
    /// 重なる窓に選んだ続きの候補がなければ `A` が 0 で −1。
    pub margin: f64,
}

/// 「合わない」の理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SongMismatch {
    /// どちらかの音が短い。
    TooShort,
    /// どちらかの音に、鳴っているフレームがない。
    Silent,
    /// 合う位置の候補がない。
    NoCandidate,
    /// 一番長く合う範囲が短い。
    ShortMatch,
    /// 合う範囲の中の、似ている度合いが低い。
    LowSimilarity,
    /// 競合する続きと見分けられないか、一番長く合う続きでないものを選んでテンポが違った。
    Ambiguous,
    /// 発音の強さで直せた点が足りない。
    NoOnset,
}

/// モノラルの PCM (原曲とカラオケ) から、時間の対応を求める。 キャンセルなら `None`。
///
/// どちらかの音が 30 秒に満たないか無音なら「合わない」。 有限でないサンプルは 0、大きさが 65536 を
/// 超えるサンプルは ±65536 として扱う。 同じ入力からは、スレッドの数によらずビット単位で同じ結果を
/// 返す。 進捗は 0.0 から 1.0 を報告する。
///
/// # Panics
///
/// `song_rate` か `karaoke_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき。
pub fn align_songs(
    song: &[f32],
    song_rate: u32,
    karaoke: &[f32],
    karaoke_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<SongAlignment> {
    align_songs_with_details(song, song_rate, karaoke, karaoke_rate, progress)
        .map(|(alignment, _)| alignment)
}

/// `align_songs` の結果と、測定用の内訳を返す。
///
/// # Panics
///
/// `align_songs` と同じ。
pub fn align_songs_with_details(
    song: &[f32],
    song_rate: u32,
    karaoke: &[f32],
    karaoke_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<(SongAlignment, SongAlignmentDetails)> {
    assert!(
        SAMPLE_RATE_RANGE.contains(&song_rate) && SAMPLE_RATE_RANGE.contains(&karaoke_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
    let overall = OverallProgress::new(progress);
    overall.report(0.0);
    if overall.is_cancelled() {
        return None;
    }
    let mut details = SongAlignmentDetails::default();
    let found = compare(
        (song, song_rate),
        (karaoke, karaoke_rate),
        &overall,
        &mut details,
    )?;
    // どの道でも、最後の報告の前の要求を受ける
    if overall.is_cancelled() {
        return None;
    }
    overall.report(1.0);
    let alignment = match found {
        Ok(songs) => SongAlignment::Aligned(songs),
        Err(reason) => {
            details.reason = Some(reason);
            SongAlignment::NotAligned
        }
    };
    Some((alignment, details))
}

/// 原曲とカラオケの (PCM, サンプルレート) を段の順に比べ、分かった値を `details` に入れる。
/// 外側の `None` はキャンセル、`Err` は「合わない」の理由。
fn compare(
    (song, song_rate): (&[f32], u32),
    (karaoke, karaoke_rate): (&[f32], u32),
    overall: &OverallProgress,
    details: &mut SongAlignmentDetails,
) -> Option<Result<AlignedSongs, SongMismatch>> {
    // 長さは、変換する前の元のサンプルで比べる
    let is_short = |pcm: &[f32], rate: u32| (pcm.len() as u64) < MIN_SECONDS * u64::from(rate);
    if is_short(song, song_rate) || is_short(karaoke, karaoke_rate) {
        return Some(Err(SongMismatch::TooShort));
    }
    let stage = |start, end| StageProgress {
        overall,
        start,
        end,
    };

    let half = RESAMPLE_END / 2.0;
    let song_12k = resample_karaoke(song, song_rate, &stage(0.0, half))?;
    let karaoke_12k = resample_karaoke(karaoke, karaoke_rate, &stage(half, RESAMPLE_END))?;
    let half = (RESAMPLE_END + CHROMA_END) / 2.0;
    let song_chroma = chroma_of(&song_12k, &stage(RESAMPLE_END, half))?;
    let karaoke_chroma = chroma_of(&karaoke_12k, &stage(half, CHROMA_END))?;
    let is_silent = |chroma: &Chroma| !chroma.active.contains(&true);
    if is_silent(&song_chroma) || is_silent(&karaoke_chroma) {
        return Some(Err(SongMismatch::Silent));
    }

    let windows = windows_of(song_chroma.frames.len());
    let rotation = choose_rotation(
        &song_chroma,
        &karaoke_chroma,
        &windows,
        &stage(CHROMA_END, ROTATION_END),
    )?;
    details.rotation = Some(rotation as u8);
    // カラオケの発音の強さは、拍と細かい直しの両方に使う
    let karaoke_envelope = envelope_of(&karaoke_12k, &stage(ROTATION_END, KARAOKE_ENVELOPE_END))?;
    let beat = beat_seconds(&karaoke_envelope).map_or(BEAT_SECONDS_DEFAULT, |beat| {
        beat.clamp(BEAT_SECONDS_MIN, BEAT_SECONDS_MAX)
    });
    let candidates = window_candidates(
        &song_chroma,
        &karaoke_chroma,
        &windows,
        rotation,
        beat,
        &stage(KARAOKE_ENVELOPE_END, WINDOW_END),
    )?;

    let chains = longest_chains(&candidates, &windows, beat);
    // 続きごとの、合う範囲と、一部だけか、度合い、競合、「合わない」の理由
    let (spans, judged): (Vec<Range<usize>>, Vec<_>) = chains
        .iter()
        .map(|chain| {
            let span = matched_span(chain, &windows, &song_chroma, &karaoke_chroma, rotation);
            // 範囲の外の窓 (カラオケにない所にはみ出す窓) は、どの位置でも度合いが低いので、競合は範囲の
            // 中の窓で調べる。 短いか度合いの低い続きは、競合を調べるまでもなく合わない
            let inside = chain.within(&windows, &span);
            // 度合いの平均は、全体が範囲に入る窓だけで取る。 端ではみ出す窓も入れると、範囲が短いほど
            // 平均が下がる。 そういう窓のない続きは、度合いを 0 とする
            let similarity = chain.entirely_within(&windows, &span).mean_score();
            let score = similarity.unwrap_or(0.0);
            let partial = is_partial(chain, &span, &windows, &song_chroma, &karaoke_chroma);
            let competitor = rejection(&span, partial, score, None)
                .is_none()
                .then(|| closest_competitor(&inside, &candidates, &windows, beat))
                .flatten();
            let reason = rejection(&span, partial, score, competitor.as_ref());
            (span, (partial, similarity, competitor, reason))
        })
        .unzip();
    // 長いだけで合わない続きに、合う続きが隠れないように、合わない理由のないものから選ぶ
    let rejected: Vec<bool> = judged.iter().map(|(.., reason)| reason.is_some()).collect();
    let Some(chosen) = choose_chain(&spans, &rejected) else {
        return Some(Err(SongMismatch::NoCandidate));
    };
    let (chain, span) = (&chains[chosen], &spans[chosen]);
    let (partial, similarity, competitor, rejected_reason) = judged[chosen];
    let seconds_of = |frame: usize| frame as f64 * CHROMA_FRAME_SECONDS;
    let span_seconds = seconds_of(span.start)..seconds_of(span.end);
    details.span = Some((Seconds(span_seconds.start), Seconds(span_seconds.end)));
    details.ratio_range = range_of(chain.nodes.iter().map(|node| node.ratio));
    details.similarity = similarity;
    // 相対の位置が決まる前は、続きの候補のずれの中央値で競合の位置を表す
    let chain_position = median(&offsets_of(chain, &windows));
    let competitor_at = |position: f64| {
        competitor.map(|found| CompetitorDetails {
            position: Seconds(position + found.position_difference),
            margin: found.margin,
        })
    };
    details.competitor = competitor_at(chain_position);
    if let Some(reason) = rejected_reason {
        return Some(Err(reason));
    }

    let song_envelope = envelope_of(&song_12k, &stage(WINDOW_END, SONG_ENVELOPE_END))?;
    let points = refine_points(
        &song_envelope,
        &karaoke_envelope,
        span_seconds,
        &|seconds| chain.position_at(&windows, seconds),
    );
    // 直す間の要求もここで受ける
    if overall.is_cancelled() {
        return None;
    }
    details.point_count = points.len();
    if let Some(range) = range_of(points.windows(2).map(slope_of)) {
        details.ratio_range = Some(range);
    }
    let (position, tempo) = match time_relation(&points) {
        Some(TimeRelation::Constant(position)) => (position, SongTempo::Same),
        Some(TimeRelation::Varying { position, points }) => {
            (position, SongTempo::Different(points))
        }
        None => return Some(Err(SongMismatch::NoOnset)),
    };
    details.competitor = competitor_at(position);
    if tempo != SongTempo::Same && is_passed_over(&spans, chosen) {
        return Some(Err(SongMismatch::Ambiguous));
    }
    Some(Ok(AlignedSongs {
        position: Seconds(position),
        partial,
        tempo,
    }))
}

/// `chosen` が、合わない理由を考えずに選ぶ続き (一番長く合うもの) でないか。
///
/// そういう続きは、テンポが同じときだけ採る。 一番長い続きが、似ている度合いの低さか競合で外れた
/// あとの次の続きは、誤った位置のまま「テンポが違う」になることがある。 間違った位置へ動かさない
/// ことを、合う組を増やすことより優先する。
///
/// 限界: テンポも構成も違う曲 (短い版など) で、正しい続きより長い続きが同じ理由で外れると、正しい
/// 続きがあっても「合わない」になる。
fn is_passed_over(spans: &[Range<usize>], chosen: usize) -> bool {
    choose_chain(spans, &vec![false; spans.len()]) != Some(chosen)
}

/// 続きの範囲の長さ、範囲の中の度合いの平均 `score`、競合から決まる「合わない」の理由。 合うなら
/// `None`。
///
/// 要る度合いは、曲の一部だけの続き (`partial`) か、曲の全体の続きかで変える。 旋律が大きい曲や、
/// 和音の構成が違うカラオケでは、正しい続きの度合いも低い。 違う曲の度合いも同じだけ下がるので、
/// 度合いだけでは分けられず、曲のどれだけが続くかも証拠に使う。
fn rejection(
    span: &Range<usize>,
    partial: bool,
    score: f64,
    competitor: Option<&Competitor>,
) -> Option<SongMismatch> {
    let is_alike = if partial {
        score >= PARTIAL_SCORE_MIN
    } else {
        score * span.len() as f64 >= WHOLE_SCORE_FRAMES_MIN
    };
    if span.len() < MIN_MATCH_FRAMES {
        Some(SongMismatch::ShortMatch)
    } else if !is_alike {
        Some(SongMismatch::LowSimilarity)
    } else if competitor.is_some_and(|found| found.wins) {
        Some(SongMismatch::Ambiguous)
    } else {
        None
    }
}

/// 続きの候補ごとの、「カラオケの秒 − 原曲の秒」。
fn offsets_of(chain: &Chain, windows: &[Window]) -> Vec<f64> {
    chain
        .nodes
        .iter()
        .map(|node| node.position - windows[node.window].center)
        .collect()
}

/// 隣り合う 2 点の傾き (速さの比)。
fn slope_of(pair: &[MatchedPoint]) -> f64 {
    (pair[1].karaoke - pair[0].karaoke) / (pair[1].song - pair[0].song)
}

/// 値の最小と最大。 値がなければ `None`。
fn range_of(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.fold(None, |range, value| {
        let (low, high) = range.unwrap_or((value, value));
        Some((low.min(value), high.max(value)))
    })
}

/// 境界の値を比べるときの、浮動小数の丸めの誤差の許し。
const ROUNDING: f64 = 1e-9;

/// 速さの比 (カラオケの時間 ÷ 原曲の時間) が、扱う範囲に収まるか。 両端を含む。
fn ratio_in_range(ratio: f64) -> bool {
    let limit = tuning::RATIO_LIMIT;
    (limit.recip() - ROUNDING..=limit + ROUNDING).contains(&ratio)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn competitor(wins: bool) -> Competitor {
        Competitor {
            position_difference: 8.0,
            margin: 0.0,
            wins,
        }
    }

    #[test]
    fn a_span_of_300_frames_is_long_enough_and_299_is_not() {
        for partial in [true, false] {
            assert_eq!(rejection(&(100..400), partial, 1.0, None), None);
            assert_eq!(
                rejection(&(100..399), partial, 1.0, None),
                Some(SongMismatch::ShortMatch)
            );
        }
    }

    #[test]
    fn a_partial_span_needs_a_similarity_of_0_65_however_long_it_is() {
        for frames in [300, 3000] {
            assert_eq!(rejection(&(0..frames), true, 0.65, None), None);
            assert_eq!(
                rejection(&(0..frames), true, 0.6499, None),
                Some(SongMismatch::LowSimilarity),
                "{frames}"
            );
        }
    }

    #[test]
    fn a_span_of_the_whole_song_needs_less_similarity_the_longer_it_is() {
        for (frames, enough, too_low) in [(300, 0.5, 0.4999), (2400, 0.0625, 0.0624)] {
            assert_eq!(
                rejection(&(0..frames), false, enough, None),
                None,
                "{frames}"
            );
            assert_eq!(
                rejection(&(0..frames), false, too_low, None),
                Some(SongMismatch::LowSimilarity),
                "{frames}"
            );
        }
    }

    #[test]
    fn a_low_similarity_is_told_before_a_competitor_and_after_a_short_span() {
        for partial in [true, false] {
            assert_eq!(
                rejection(&(0..300), partial, 0.3, Some(&competitor(true))),
                Some(SongMismatch::LowSimilarity)
            );
            assert_eq!(
                rejection(&(0..299), partial, 0.3, None),
                Some(SongMismatch::ShortMatch)
            );
        }
    }

    #[test]
    fn a_long_span_is_ambiguous_only_when_the_competitor_wins() {
        let lost = competitor(false);
        let won = competitor(true);
        for partial in [true, false] {
            assert_eq!(rejection(&(0..300), partial, 1.0, Some(&lost)), None);
            assert_eq!(
                rejection(&(0..300), partial, 1.0, Some(&won)),
                Some(SongMismatch::Ambiguous)
            );
            // 短ければ、競合より先に短いとする
            assert_eq!(
                rejection(&(0..299), partial, 1.0, Some(&won)),
                Some(SongMismatch::ShortMatch)
            );
        }
    }
}
