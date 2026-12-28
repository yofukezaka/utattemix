//! タイミングの補正の測定と試聴 (f140) が共有する部品。 歌 1 つのデータへの補正、正解の分かるずらした歌の組み立て、
//! 引数の数の読み取り。 どれもファイルを読み書きしない。
//!
//! 補正は `beat_targets`・`plan_quantizes`・`resolve_time_map` を直接つなぐ。 アプリの計画 (`plan_correction`) と
//! 一致することは、テストで確かめる。 歌の開始位置補正は 0 とする。

use std::collections::HashMap;
use std::sync::Arc;

use vox_analysis::{TempoAnalysis, analyze_tempo};
use vox_model::{
    AnalysisFrames, FrameCount, FrameOffset, Grid, Note, NoteId, OutputSpan, Phrase,
    QuantizeCluster, SAMPLE_RATE_RANGE, Seconds, SourceFrame, SourceRange, TempoSections, TimeMap,
    TimeMapInput, TimeMapParams, TimeSignature, TrackTimebase, plan_quantizes, resolve_time_map,
};

use crate::correction_plan::quantize_aim;
use crate::dev::shift_vocal::NoProgress;
use crate::{
    BeatEstimate, EstimateSettings, TargetStatus, TimingSettings, beat_targets, note_clusters,
};

/// ずらし方の、隣のまとまりとの相関。
const CORRELATION: f64 = 0.5;
/// 直前の音符との間がこれ (ms) を超えるまとまりで、相関を切る。
const MAX_CARRIED_GAP_MS: u64 = 300;

/// 歌 1 つのデータ。 開始位置補正は 0。
#[derive(Clone)]
pub(super) struct SongData {
    pub(super) sample_rate: u32,
    pub(super) source_len: FrameCount,
    pub(super) frames: AnalysisFrames,
    pub(super) phrases: Vec<Arc<Phrase>>,
}

/// 音符 1 つの補正の結果。 時間の順。
pub(super) struct CorrectedNote {
    /// 強さを掛けた狙いの動く量 (フレーム)。
    pub(super) aim: i64,
    /// 補正前の開始 (`src` の開始)。
    pub(super) before: i64,
    /// 時間マップで置いた開始。
    pub(super) after: i64,
}

impl CorrectedNote {
    /// 動かす音符 (狙いが 0 でない) が、狙いに 1 ms 以上届かなかったか。
    pub(super) fn misses_aim(&self, sample_rate: u32) -> bool {
        let short = (self.aim - (self.after - self.before)).abs();
        self.aim != 0 && short * 1000 >= i64::from(sample_rate)
    }
}

/// 歌 1 つの補正の結果。
pub(super) struct Corrected {
    pub(super) status: TargetStatus,
    pub(super) estimate: Option<BeatEstimate>,
    pub(super) notes: Vec<CorrectedNote>,
    /// 自動の値を書いたフレーズ。
    pub(super) phrases: Vec<Arc<Phrase>>,
}

/// 乱数のずらし方。 秒。
pub(super) struct Shift {
    pub(super) spread: f64,
    pub(super) delay: f64,
}

/// 歌を、格子に合わせて補正する。 アプリの全体の補正と同じ規則で自動の値を求めて書き、時間マップで置く。
///
/// 強さが 0、または狙う線が求められない (`NoTempo`・`CannotEstimate`) ときは、計画を通さず、どの音符も動かない結果
/// (狙い 0、フレーズはそのまま) を返す。
///
/// 前提: `timing.strength` は 0.0 以上 1.0 以下の有限の値。 アプリの計画と違って範囲に寄せないので、呼び出し側が守る。
///
/// # Errors
///
/// 補正の計画を求められないとき。
pub(super) fn correct(
    song: &SongData,
    grid: &Grid,
    timing: TimingSettings,
    settings: &EstimateSettings,
) -> Result<Corrected, String> {
    let notes = notes_of(&song.phrases);
    let timebase = TrackTimebase::new(song.sample_rate, FrameOffset(0));
    let lines = beat_targets(&notes, timebase, Some(grid), timing.resolution, settings);
    let befores: Vec<i64> = notes
        .iter()
        .map(|note| to_frame(note.src.start.0))
        .collect();
    if timing.strength == 0.0 || lines.status != TargetStatus::Found {
        return Ok(Corrected {
            status: lines.status,
            estimate: lines.estimate,
            notes: befores
                .into_iter()
                .map(|before| CorrectedNote {
                    aim: 0,
                    before,
                    after: before,
                })
                .collect(),
            phrases: song.phrases.clone(),
        });
    }
    let mut aims = vec![0; notes.len()];
    let clusters: Vec<QuantizeCluster> = lines
        .clusters
        .into_iter()
        .map(|found| {
            let members = found.cluster.notes;
            let at = timebase.seconds_at_source(notes[members.start].src.start);
            let aim = quantize_aim(found.target, at, timing.strength, timebase);
            aims[members.clone()].fill(aim.unwrap_or(0));
            QuantizeCluster {
                notes: members,
                aim,
            }
        })
        .collect();
    let phrases = planned_phrases(song, &clusters)?;
    let afters = time_map(song, &phrases);
    let notes = aims
        .into_iter()
        .zip(befores)
        .zip(afters.notes())
        .map(|((aim, before), placed)| CorrectedNote {
            aim,
            before,
            after: placed.span.start.0,
        })
        .collect();
    Ok(Corrected {
        status: lines.status,
        estimate: lines.estimate,
        notes,
        phrases,
    })
}

/// まとまりごとの動く量の狙い (フレーム)。 狙いは `(spread × z + delay)` 秒で、`z` は隣との相関が 0.5 の標準正規の値。
/// 直前の音符との間が 300 ms を超えるまとまりで、相関を切る。 同じ種からは同じ値になる。
pub(super) fn shift_aims(song: &SongData, shift: &Shift, seed: u64) -> Vec<i64> {
    let notes = notes_of(&song.phrases);
    let rate = u64::from(song.sample_rate);
    let innovation = (1.0 - CORRELATION * CORRELATION).sqrt();
    let mut state = seed;
    let mut previous = 0.0;
    note_clusters(&notes, song.sample_rate)
        .iter()
        .map(|cluster| {
            let first = cluster.notes.start;
            // 曲の最初と、長い間の後は、前の値を引き継がない
            let carries = first.checked_sub(1).is_some_and(|before| {
                let gap = notes[first]
                    .src
                    .start
                    .0
                    .saturating_sub(notes[before].src.end.0);
                gap.saturating_mul(1000) <= rate * MAX_CARRIED_GAP_MS
            });
            let drawn = standard_normal(&mut state);
            previous = if carries {
                CORRELATION * previous + innovation * drawn
            } else {
                drawn
            };
            ((shift.spread * previous + shift.delay) * f64::from(song.sample_rate)).round() as i64
        })
        .collect()
}

/// 狙いのとおりに (限界の中で) 動かした、自動の値を書いたフレーズ。 `aims` はまとまりの順で、無音の音符は動かさない。
///
/// # Errors
///
/// `aims` の件数がまとまりの数と違うとき、または補正の計画を求められないとき。
pub(super) fn shifted_phrases(song: &SongData, aims: &[i64]) -> Result<Vec<Arc<Phrase>>, String> {
    let notes = notes_of(&song.phrases);
    let clusters = note_clusters(&notes, song.sample_rate);
    if aims.len() != clusters.len() {
        return Err("ずらす量の件数がまとまりの数と違います".to_string());
    }
    let clusters: Vec<QuantizeCluster> = clusters
        .into_iter()
        .zip(aims)
        .map(|(cluster, &aim)| QuantizeCluster {
            notes: cluster.notes,
            aim: (!cluster.muted).then_some(aim),
        })
        .collect();
    planned_phrases(song, &clusters)
}

/// `shifted_phrases` の配置を、新しい `src` と解析のフレームの値にした歌。 自動の値を持たない、解析したままの歌と
/// 同じ形にする。 フレーズの分け方は変えない。
///
/// # Errors
///
/// `shifted_phrases` が返すとき。
pub(super) fn shifted_song(song: &SongData, aims: &[i64]) -> Result<SongData, String> {
    let shifted = shifted_phrases(song, aims)?;
    let map = time_map(song, &shifted);
    let mut placed = map.notes().iter();
    let phrases = rebuilt_phrases(&shifted, |note| {
        // 時間マップの音符は、フレーズの音符と同じ順と件数
        if let Some(resolved) = placed.next() {
            let start = u64::try_from(resolved.span.start.0).unwrap_or(0);
            note.src = SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(start.saturating_add(resolved.span.len.0)),
            };
            note.timing.base = resolved.span;
            note.timing.quantize = None;
        }
    })?;
    Ok(SongData {
        sample_rate: song.sample_rate,
        source_len: song.source_len,
        frames: moved_frames(&song.frames, &map)?,
        phrases,
    })
}

/// カラオケのモノラルの PCM から、格子を作る (起点 0、拍子は `TimeSignature::default()`)。 判定できなければ (対応の
/// 範囲の外のサンプルレートを含む) `None`。
pub(super) fn karaoke_grid(mono: &[f32], sample_rate: u32) -> Option<(Grid, TempoSections)> {
    if !SAMPLE_RATE_RANGE.contains(&sample_rate) {
        return None;
    }
    let TempoAnalysis::Detected(sections) = analyze_tempo(mono, sample_rate, &NoProgress)? else {
        return None;
    };
    let grid = Grid::new(&sections, Seconds(0.0), TimeSignature::default());
    Some((grid, sections))
}

/// 引数の、有限の数。
pub(super) fn finite(value: &str) -> Option<f64> {
    value.parse().ok().filter(|number: &f64| number.is_finite())
}

/// 全フレーズの音符。
fn notes_of(phrases: &[Arc<Phrase>]) -> Vec<&Note> {
    phrases.iter().flat_map(|phrase| phrase.notes()).collect()
}

fn to_frame(source: u64) -> i64 {
    i64::try_from(source).unwrap_or(i64::MAX)
}

/// `song` の解析のフレームの値と数値の組で、`phrases` の時間マップを求める。
fn time_map(song: &SongData, phrases: &[Arc<Phrase>]) -> TimeMap {
    let params = TimeMapParams::default();
    resolve_time_map(&time_map_input(song, phrases, &params))
}

fn time_map_input<'a>(
    song: &'a SongData,
    phrases: &'a [Arc<Phrase>],
    params: &'a TimeMapParams,
) -> TimeMapInput<'a> {
    TimeMapInput {
        phrases,
        frames: Some(&song.frames),
        source_len: song.source_len,
        sample_rate: song.sample_rate,
        params,
    }
}

/// まとまりの狙いから計画を求め、書く自動の値を反映したフレーズ。
fn planned_phrases(
    song: &SongData,
    clusters: &[QuantizeCluster],
) -> Result<Vec<Arc<Phrase>>, String> {
    let params = TimeMapParams::default();
    let plan = plan_quantizes(&time_map_input(song, &song.phrases, &params), clusters)
        .ok_or_else(|| "補正の計画を求められません".to_string())?;
    let values: HashMap<NoteId, Option<OutputSpan>> = plan.quantizes.into_iter().collect();
    rebuilt_phrases(&song.phrases, |note| {
        if let Some(&value) = values.get(&note.id) {
            note.timing.quantize = value;
        }
    })
}

/// 音符を時間の順に `edit` で変えたフレーズ。 変わらないフレーズは `Arc` を共有したままにする。
fn rebuilt_phrases(
    phrases: &[Arc<Phrase>],
    mut edit: impl FnMut(&mut Note),
) -> Result<Vec<Arc<Phrase>>, String> {
    phrases
        .iter()
        .map(|phrase| {
            let mut notes = phrase.notes().to_vec();
            notes.iter_mut().for_each(&mut edit);
            if notes == phrase.notes() {
                return Ok(Arc::clone(phrase));
            }
            Phrase::new(notes)
                .map(Arc::new)
                .ok_or_else(|| "音符が重なります".to_string())
        })
        .collect()
}

/// 出力の各フレームの時刻を元の時刻に戻し、最も近い元のフレームの値を写した列。
fn moved_frames(frames: &AnalysisFrames, map: &TimeMap) -> Result<AnalysisFrames, String> {
    let hop = f64::from(frames.hop());
    let last = frames.len().saturating_sub(1);
    let origins: Vec<usize> = (0..frames.len())
        .map(|index| {
            let source = map.source_at(index as f64 * hop);
            ((source / hop).round() as usize).min(last)
        })
        .collect();
    AnalysisFrames::new(
        frames.sample_rate(),
        frames.hop(),
        frames.method_version(),
        copied(frames.f0(), &origins),
        copied(frames.drift(), &origins),
        copied(frames.voiced_probability(), &origins),
        copied(frames.loudness_db(), &origins),
        copied(frames.class(), &origins),
    )
    .ok_or_else(|| "解析のフレームの値を作れません".to_string())
}

/// `origins` の位置の値を順に並べた列。
fn copied<T: Copy>(values: &[T], origins: &[usize]) -> Vec<T> {
    origins.iter().map(|&origin| values[origin]).collect()
}

/// SplitMix64 の次の値。
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 標準正規の次の値 (Box-Muller の余弦の側)。
fn standard_normal(state: &mut u64) -> f64 {
    // 上位 53 ビットを使う。 対数を取る方は (0, 1]、角度の方は [0, 1)
    const UNIT: f64 = 1.0 / (1u64 << 53) as f64;
    let radius = ((splitmix64(state) >> 11) + 1) as f64 * UNIT;
    let turn = (splitmix64(state) >> 11) as f64 * UNIT;
    (-2.0 * radius.ln()).sqrt() * (std::f64::consts::TAU * turn).cos()
}

#[cfg(test)]
mod tests {
    use std::panic::catch_unwind;

    use vox_model::{
        Cents, Document, Estimated, FrameClass, SongTempo, TempoOrigin, TempoSection, TrackFrame,
        TrackId, TrackRole,
    };
    use vox_testkit::{AccompanimentSpec, accompaniment};

    use super::*;
    use crate::BeatResolution::{self, Auto, Sixteenth};
    use crate::PitchStrength;
    use crate::analysis_store::AnalysisStore;
    use crate::correction_plan::plan_correction;
    use crate::pitch_correction_tests::{
        analysis_of, c_major, hash, muted, note_at, some, track_notes,
    };
    use crate::test_support::registry_with;

    /// 1 フレームが 1 ms。
    const RATE: u32 = 1000;
    /// 解析のフレームは 10 ms ごと。
    const HOP: u32 = 10;
    /// アプリの計画との照合のレート。 登録簿の PCM は 8000 Hz 以上だけを開ける。 1 ms は 8 フレーム。
    const APP_RATE: u32 = 8000;

    // ---- 組み立て ----

    fn note(id: u64, start: u64, end: u64) -> Note {
        note_at(id, start, end, 6040.0)
    }

    /// 長さ `len` の音源の解析のフレームの値。 `i` 番目は時刻 `i * hop` (10 ms ごと) で、`notes` の中は有声、ほかは無音。
    fn frames_of(rate: u32, len: u64, notes: &[Note]) -> AnalysisFrames {
        let hop = rate / RATE * HOP;
        let voiced: Vec<bool> = (0..len.div_ceil(u64::from(hop)))
            .map(|i| i * u64::from(hop))
            .map(|at| {
                notes
                    .iter()
                    .any(|note| note.src.start.0 <= at && at < note.src.end.0)
            })
            .collect();
        let frames = AnalysisFrames::new(
            rate,
            hop,
            1,
            voiced.iter().map(|&v| v.then_some(Cents(6000.0))).collect(),
            vec![None; voiced.len()],
            voiced.iter().map(|&v| if v { 1.0 } else { 0.0 }).collect(),
            voiced
                .iter()
                .map(|&v| if v { -10.0 } else { -60.0 })
                .collect(),
            voiced
                .iter()
                .map(|&v| {
                    if v {
                        FrameClass::Voiced
                    } else {
                        FrameClass::Silence
                    }
                })
                .collect(),
        );
        some(frames, "解析のフレームの値")
    }

    fn song(len: u64, notes: Vec<Note>) -> SongData {
        song_at(RATE, len, notes)
    }

    fn song_at(rate: u32, len: u64, notes: Vec<Note>) -> SongData {
        SongData {
            sample_rate: rate,
            source_len: FrameCount(len),
            frames: frames_of(rate, len, &notes),
            phrases: analysis_of(vec![notes]).phrases,
        }
    }

    /// (開始, 終わり) の組の音符を並べた歌。
    fn song_of(len: u64, ranges: &[(u64, u64)]) -> SongData {
        let notes = ranges
            .iter()
            .zip(1..)
            .map(|(&(start, end), id)| note(id, start, end))
            .collect();
        song(len, notes)
    }

    /// 120 BPM、小節の頭が 0 の区切り。
    fn sections() -> TempoSections {
        let section = TempoSection {
            start: None,
            bpm: 120.0,
            bar_start: Seconds(0.0),
            on_detected_beats: false,
        };
        some(TempoSections::new(vec![section]), "区切り")
    }

    fn grid() -> Grid {
        Grid::new(&sections(), Seconds(0.0), TimeSignature::FourFour)
    }

    fn timing(strength: f64, resolution: BeatResolution) -> TimingSettings {
        TimingSettings {
            strength,
            resolution,
        }
    }

    fn corrected(song: &SongData, strength: f64, resolution: BeatResolution) -> Corrected {
        let result = correct(
            song,
            &grid(),
            timing(strength, resolution),
            &EstimateSettings::default(),
        );
        some(result.ok(), "補正できる")
    }

    fn shifted(song: &SongData, aims: &[i64]) -> SongData {
        some(shifted_song(song, aims).ok(), "ずらした歌")
    }

    fn notes_in(phrases: &[Arc<Phrase>]) -> Vec<Note> {
        phrases
            .iter()
            .flat_map(|phrase| phrase.notes().to_vec())
            .collect()
    }

    fn aims_of(result: &Corrected) -> Vec<i64> {
        result.notes.iter().map(|note| note.aim).collect()
    }

    fn befores_of(result: &Corrected) -> Vec<i64> {
        result.notes.iter().map(|note| note.before).collect()
    }

    fn afters_of(result: &Corrected) -> Vec<i64> {
        result.notes.iter().map(|note| note.after).collect()
    }

    /// 自動の値の (開始, 長さ)。
    fn values_of(phrases: &[Arc<Phrase>]) -> Vec<Option<(i64, u64)>> {
        notes_in(phrases)
            .iter()
            .map(|note| note.timing.quantize.map(|v| (v.start.0, v.len.0)))
            .collect()
    }

    fn sources_of(song: &SongData) -> Vec<(u64, u64)> {
        notes_in(&song.phrases)
            .iter()
            .map(|note| (note.src.start.0, note.src.end.0))
            .collect()
    }

    /// 有声が始まるフレームの番号。
    fn voiced_starts(frames: &AnalysisFrames) -> Vec<usize> {
        let class = frames.class();
        (0..class.len())
            .filter(|&i| {
                class[i] == FrameClass::Voiced && (i == 0 || class[i - 1] != FrameClass::Voiced)
            })
            .collect()
    }

    fn same_arcs(left: &[Arc<Phrase>], right: &[Arc<Phrase>]) -> bool {
        left.len() == right.len() && left.iter().zip(right).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    // ---- 補正 ----

    #[test]
    fn a_ten_millisecond_difference_moves_and_nine_does_not() {
        // 120 BPM の 16 分の線は 125 ms ごとで、1000 ms にある。
        let moved = corrected(&song_of(3000, &[(1010, 1310)]), 1.0, Sixteenth);
        assert_eq!(moved.status, TargetStatus::Found);
        assert_eq!(moved.estimate, None);
        assert_eq!(aims_of(&moved), [-10]);
        assert_eq!(befores_of(&moved), [1010]);
        assert_eq!(afters_of(&moved), [1000]);
        assert_eq!(values_of(&moved.phrases), [Some((1000, 300))]);

        let stayed_song = song_of(3000, &[(1009, 1309)]);
        let stayed = corrected(&stayed_song, 1.0, Sixteenth);
        assert_eq!(aims_of(&stayed), [0]);
        assert_eq!(befores_of(&stayed), [1009]);
        assert_eq!(afters_of(&stayed), [1009]);
        assert_eq!(values_of(&stayed.phrases), [None]);
    }

    /// 40 拍の歌 (レートは `APP_RATE`)。 4 分の線からのずれは 5 通りで、4 個に 1 個はつながる短い音符、ほかに
    /// つながる音符を持つ。
    fn mixed_notes() -> Vec<Note> {
        const OFFSETS: [i64; 5] = [30, -35, 45, 25, -28];
        let mut notes = Vec::new();
        for beat in 0..40_usize {
            let start = (1000 + 500 * beat as i64 + OFFSETS[beat % 5]) as u64;
            let mut push = |start: u64, end: u64| {
                let id = notes.len() as u64 + 1;
                // ミリ秒をフレームにする
                notes.push(note(id, start * 8, end * 8));
            };
            push(start, start + 300);
            if beat % 4 == 0 {
                push(start + 300, start + 360);
            } else if beat % 7 == 1 {
                push(start + 300, start + 410);
            }
        }
        notes
    }

    #[test]
    fn the_result_matches_the_plan_of_the_app() {
        const LEN: u64 = 176_000;
        let notes = mixed_notes();
        assert!(notes.len() >= 30, "{}", notes.len());
        let song = song_at(APP_RATE, LEN, notes.clone());

        let reg = registry_with("timing-correction", &[(1, APP_RATE, LEN)]);
        let mut store = AnalysisStore::default();
        let mut analysis = analysis_of(vec![notes.clone()]);
        analysis.frames = store.insert(song.frames.clone());
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, hash(1), "k".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(1), "v".to_string());
        let vocal = TrackId(2);
        let doc = some(doc.with_track_analysis(vocal, Some(analysis)), "解析結果")
            .with_tempo(SongTempo {
                origin: TempoOrigin::Track(TrackId(1)),
                layers: Estimated {
                    detected: None,
                    manual: Some(sections()),
                },
                time_signature: TimeSignature::FourFour,
            })
            .with_key(Some(c_major()));

        for (resolution, strength) in [(Auto, 0.5), (Auto, 0.8), (Sixteenth, 0.8)] {
            let settings = timing(strength, resolution);
            let plan = plan_correction(
                &doc,
                &reg.registry,
                &store,
                PitchStrength::Amount(1.0),
                settings,
            );
            let plan = some(plan, "アプリの計画");
            let applied = plan.command.apply_to(&doc, &reg.registry);
            let app: Vec<Note> = track_notes(&some(applied, "適用した版"), vocal);
            let app_values: Vec<Option<OutputSpan>> =
                app.iter().map(|note| note.timing.quantize).collect();
            // 照合が空にならないよう、アプリが値を書いていることを確かめる
            let written = app_values.iter().flatten().count();
            assert!(written >= 10, "{resolution:?} {strength}: {written}");

            let result = corrected(&song, strength, resolution);
            let values: Vec<Option<OutputSpan>> = notes_in(&result.phrases)
                .iter()
                .map(|note| note.timing.quantize)
                .collect();
            assert_eq!(values, app_values, "{resolution:?} {strength}");

            let app_phrases = analysis_of(vec![app]).phrases;
            let params = TimeMapParams::default();
            let map = resolve_time_map(&TimeMapInput {
                phrases: &app_phrases,
                frames: Some(&song.frames),
                source_len: FrameCount(LEN),
                sample_rate: APP_RATE,
                params: &params,
            });
            let heard: Vec<i64> = map.notes().iter().map(|note| note.span.start.0).collect();
            assert_eq!(afters_of(&result), heard, "{resolution:?} {strength}");
            let sources: Vec<i64> = notes.iter().map(|note| note.src.start.0 as i64).collect();
            assert_eq!(befores_of(&result), sources, "{resolution:?} {strength}");
        }
    }

    #[test]
    fn zero_strength_leaves_the_phrases_unchanged() {
        let song = song_of(3000, &[(1040, 1340), (1540, 1840)]);
        let result = corrected(&song, 0.0, Sixteenth);
        assert!(same_arcs(&result.phrases, &song.phrases));
        assert_eq!(aims_of(&result), [0, 0]);
        assert_eq!(befores_of(&result), [1040, 1540]);
        assert_eq!(afters_of(&result), [1040, 1540]);
    }

    #[test]
    fn too_few_clusters_report_cannot_estimate() {
        // 4 分の線から 30 ms 後ろの音符。
        let of = |count: u64| {
            let ranges: Vec<(u64, u64)> = (0..count)
                .map(|i| (1030 + 500 * i, 1330 + 500 * i))
                .collect();
            song_of(12_000, &ranges)
        };
        let few = of(19);
        let result = corrected(&few, 1.0, Auto);
        assert_eq!(result.status, TargetStatus::CannotEstimate);
        assert_eq!(result.estimate, None);
        assert_eq!(aims_of(&result), [0; 19]);
        assert_eq!(afters_of(&result), befores_of(&result));
        assert_eq!(result.notes.len(), 19);
        assert!(same_arcs(&result.phrases, &few.phrases));

        let enough = corrected(&of(20), 1.0, Auto);
        assert_eq!(enough.status, TargetStatus::Found);
        assert!(enough.estimate.is_some());
    }

    #[test]
    fn notes_out_of_order_have_no_plan() {
        let mut song = song_of(3000, &[(1040, 1340), (1540, 1840)]);
        let notes = notes_in(&song.phrases);
        song.phrases = [notes[1].clone(), notes[0].clone()]
            .into_iter()
            .flat_map(|note| analysis_of(vec![vec![note]]).phrases)
            .collect();
        let result = correct(
            &song,
            &grid(),
            timing(1.0, Sixteenth),
            &EstimateSettings::default(),
        );
        assert_eq!(result.err(), Some("補正の計画を求められません".to_string()));
    }

    // ---- 乱数 ----

    #[test]
    fn splitmix64_gives_the_known_values() {
        let mut state = 0;
        assert_eq!(splitmix64(&mut state), 0xE220_A839_7B1D_CDAF);
        assert_eq!(splitmix64(&mut state), 0x6E78_9E6A_A1B9_65F4);
    }

    // 種 0 の標準正規の値の列は e_0 = -0.452757740217458、e_1 = 2.650605812079669 (別に書いた計算で求めた値)。
    // 1 つの値に `splitmix64` の値を 2 つ使い、Box-Muller の余弦の側を取る。

    #[test]
    fn the_shift_starts_over_after_a_gap_longer_than_300_ms() {
        let shift = Shift {
            spread: 0.1,
            delay: 0.0,
        };
        // 前の音符は 1300 で終わる。 間が 300 ms なら、2 つ目は 0.5·e_0 + √0.75·e_1。
        let carried = song_of(4000, &[(1000, 1300), (1600, 1900)]);
        assert_eq!(shift_aims(&carried, &shift, 0), [-45, 207]);
        // 301 ms なら e_1。
        let cut = song_of(4000, &[(1000, 1300), (1601, 1901)]);
        assert_eq!(shift_aims(&cut, &shift, 0), [-45, 265]);
    }

    #[test]
    fn the_same_seed_gives_the_same_aims() {
        let shift = Shift {
            spread: 0.05,
            delay: 0.0,
        };
        let song = song_of(4000, &[(1000, 1300), (1600, 1900), (2200, 2500)]);
        let first = shift_aims(&song, &shift, 7);
        assert_eq!(first.len(), 3);
        assert_eq!(shift_aims(&song, &shift, 7), first);
        assert_ne!(shift_aims(&song, &shift, 8), first);
    }

    #[test]
    fn the_spread_and_the_delay_are_reached_on_average() {
        // 間は 100 ms なので、相関は切れない。
        let ranges: Vec<(u64, u64)> = (0..2000).map(|i| (200 * i, 200 * i + 100)).collect();
        let song = song_of(400_000, &ranges);
        let shift = Shift {
            spread: 0.04,
            delay: 0.03,
        };
        let aims: Vec<f64> = shift_aims(&song, &shift, 1)
            .iter()
            .map(|&aim| aim as f64 / 1000.0)
            .collect();
        assert_eq!(aims.len(), 2000);
        let mean = aims.iter().sum::<f64>() / 2000.0;
        let variance = aims.iter().map(|aim| (aim - mean).powi(2)).sum::<f64>() / 2000.0;
        let covariance = aims
            .windows(2)
            .map(|pair| (pair[0] - mean) * (pair[1] - mean))
            .sum::<f64>()
            / 1999.0;
        let correlation = covariance / variance;
        assert!((variance.sqrt() - 0.040).abs() <= 0.002, "{variance}");
        assert!((mean - 0.030).abs() <= 0.005, "{mean}");
        assert!((correlation - 0.5).abs() <= 0.05, "{correlation}");
    }

    // ---- ずらした歌 ----

    #[test]
    fn a_shifted_song_has_the_new_starts_and_the_frames_follow() {
        let original = song_of(4000, &[(1000, 1300), (2000, 2300), (3000, 3300)]);
        assert_eq!(voiced_starts(&original.frames), [100, 200, 300]);
        let new = shifted(&original, &[30, -20, 0]);
        assert_eq!(sources_of(&new), [(1030, 1330), (1980, 2280), (3000, 3300)]);
        assert_eq!(voiced_starts(&new.frames), [103, 198, 300]);
        assert_eq!(new.sample_rate, 1000);
        assert_eq!(new.source_len, FrameCount(4000));
        assert_eq!(new.frames.len(), 400);
        let span = |start: i64| OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(300),
        };
        let notes = notes_in(&new.phrases);
        let bases: Vec<OutputSpan> = notes.iter().map(|note| note.timing.base).collect();
        assert_eq!(bases, [span(1030), span(1980), span(3000)]);
        assert_eq!(values_of(&new.phrases), [None, None, None]);
    }

    #[test]
    fn the_frames_take_the_nearest_original_frame() {
        let original = song_of(3000, &[(1000, 1300)]);
        // 出力の 1030 ms は元の 997 ms で、100 番 (1000 ms) が最も近い。
        let near = shifted(&original, &[33]);
        assert_eq!(voiced_starts(&near.frames), [103]);
        // 出力の 1030 ms は元の 993 ms で、99 番 (990 ms) が最も近い。
        let far = shifted(&original, &[37]);
        assert_eq!(voiced_starts(&far.frames), [104]);
    }

    #[test]
    fn the_frame_past_the_end_uses_the_last_frame() {
        // 終わりの間が 100 ms から 300 ms に延び、出力の 1390 ms は元の 1397 ms (140 番。 列は 139 番まで)。
        let new = shifted(&song_of(1400, &[(1000, 1300)]), &[-200]);
        assert_eq!(sources_of(&new), [(800, 1100)]);
        assert_eq!(new.frames.len(), 140);
        assert_eq!(new.frames.class()[139], FrameClass::Silence);
    }

    #[test]
    fn a_shift_stops_at_the_limits() {
        // 1 つ目の母音は 250 ms で、175 ms までしか縮まないので、2 つ目は 125 ms しか早くならない。
        let original = song_of(3000, &[(1000, 1300), (1300, 1600), (1600, 1900)]);
        let new = shifted(&original, &[0, -400, 0]);
        assert_eq!(sources_of(&new), [(1000, 1175), (1175, 1600), (1600, 1900)]);
    }

    #[test]
    fn a_zero_shift_gives_the_same_song() {
        let original = song_of(3000, &[(1000, 1300), (1300, 1600), (1700, 2000)]);
        let new = shifted(&original, &[0, 0, 0]);
        assert_eq!(notes_in(&new.phrases), notes_in(&original.phrases));
        assert_eq!(new.frames, original.frames);
    }

    #[test]
    fn a_muted_note_is_not_shifted() {
        let notes = vec![muted(note(1, 1000, 1300)), note(2, 2000, 2300)];
        let phrases = some(
            shifted_phrases(&song(3000, notes), &[30, 30]).ok(),
            "フレーズ",
        );
        assert_eq!(values_of(&phrases), [None, Some((2030, 300))]);
    }

    #[test]
    fn a_wrong_number_of_aims_is_an_error() {
        let song = song_of(3000, &[(1000, 1300), (2000, 2300)]);
        let message = Some("ずらす量の件数がまとまりの数と違います".to_string());
        // 1 つ足りない
        assert_eq!(shifted_phrases(&song, &[30]).err(), message);
        // 1 つ余る
        assert_eq!(shifted_phrases(&song, &[30, 30, 30]).err(), message);
        assert_eq!(shifted_phrases(&song, &[30, 30]).err(), None);
    }

    // ---- 格子 ----

    #[test]
    fn karaoke_grid_reads_the_tempo_of_the_accompaniment() {
        // 対応の範囲の下限と上限のレート。 伴奏は 120 BPM・4/4 で、最初の小節の頭が 0 秒。
        for rate in [8000, 384_000] {
            let pcm = accompaniment(&AccompanimentSpec::new(rate, 12.0, 120.0)).pcm;
            let (grid, sections) = some(karaoke_grid(&pcm, rate), "判定できる");
            assert_eq!(sections.as_slice().len(), 1, "{rate}");
            let beat = grid.beat_seconds(0);
            assert!((beat - 0.5).abs() < 0.005, "{rate}: {beat}");
            let bar = grid.bar_seconds(0);
            assert!((bar - 2.0).abs() < 0.02, "{rate}: {bar}");
            let heads: Vec<(Option<u32>, f64)> = grid
                .beats_in(Seconds(-0.25)..Seconds(8.25))
                .iter()
                .filter(|found| found.beat == 1)
                .map(|found| (found.bar, found.at.0))
                .collect();
            let bars: Vec<Option<u32>> = heads.iter().map(|&(bar, _)| bar).collect();
            assert_eq!(
                bars,
                [Some(1), Some(2), Some(3), Some(4), Some(5)],
                "{rate}: {heads:?}"
            );
            for (&(_, at), expected) in heads.iter().zip([0.0, 2.0, 4.0, 6.0, 8.0]) {
                assert!((at - expected).abs() < 0.05, "{rate}: {heads:?}");
            }
        }
    }

    #[test]
    fn karaoke_grid_is_none_without_a_tempo_or_outside_the_rates() {
        assert!(karaoke_grid(&vec![0.0; 96_000], 8000).is_none());
        for rate in [7999, 384_001] {
            let found = catch_unwind(|| karaoke_grid(&[0.0; 100], rate).is_none());
            assert!(matches!(found, Ok(true)), "{rate}");
        }
    }
}
