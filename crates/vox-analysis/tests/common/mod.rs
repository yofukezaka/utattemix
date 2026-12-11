//! 解析のテスト (`analyze_vocal`) の共通の補助。 テストのファイルが `mod common;` で取り込む。
//!
//! テストのファイルごとに使う部品が違うので、使わない部品の警告は出さない。
#![allow(dead_code)]

use std::cell::RefCell;

use vox_analysis::{AnalysisProgress, F0Estimator, F0Frame, F0Track, VocalAnalysisOutput};
use vox_model::{
    FrameClass, FrameCount, Layered, Note, NoteId, OutputSpan, TimingLayers, TrackFrame,
    group_phrases,
};

/// 決まった F0 を返すテスト用の推定器。 進捗は 0.0 と 1.0 を報告し、キャンセルされていたら `None` を返す。
/// PCM とサンプルレートは使わない (pYIN の誤差を入れずに、閾値の境界を確かめるため)。
pub struct ScriptedEstimator {
    pub hop: u64,
    pub frames: Vec<F0Frame>,
}

impl F0Estimator for ScriptedEstimator {
    fn estimate(
        &self,
        _pcm: &[f32],
        _sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track> {
        progress.report(0.0);
        if progress.is_cancelled() {
            return None;
        }
        progress.report(1.0);
        Some(F0Track::new(FrameCount(self.hop), self.frames.clone()))
    }
}

/// 報告を記録し、決めた条件でキャンセルを要求する進捗。
pub struct RecordingProgress {
    reports: RefCell<Vec<f64>>,
    cancel_from_start: bool,
    cancel_after_reports: Option<usize>,
    cancel_at_fraction: Option<f64>,
}

impl RecordingProgress {
    /// キャンセルを要求しない進捗。
    pub fn new() -> RecordingProgress {
        RecordingProgress {
            reports: RefCell::new(Vec::new()),
            cancel_from_start: false,
            cancel_after_reports: None,
            cancel_at_fraction: None,
        }
    }

    /// 最初からキャンセルを要求している進捗。
    pub fn cancelled_from_start() -> RecordingProgress {
        RecordingProgress {
            cancel_from_start: true,
            ..RecordingProgress::new()
        }
    }

    /// `count` 回目の報告の後にキャンセルを要求する進捗。
    pub fn cancel_after_reports(count: usize) -> RecordingProgress {
        RecordingProgress {
            cancel_after_reports: Some(count),
            ..RecordingProgress::new()
        }
    }

    /// `fraction` 以上の報告の後にキャンセルを要求する進捗。
    pub fn cancel_at_fraction(fraction: f64) -> RecordingProgress {
        RecordingProgress {
            cancel_at_fraction: Some(fraction),
            ..RecordingProgress::new()
        }
    }

    /// これまでの報告 (報告した順)。
    pub fn reports(&self) -> Vec<f64> {
        self.reports.borrow().clone()
    }
}

impl AnalysisProgress for RecordingProgress {
    fn report(&self, fraction: f64) {
        self.reports.borrow_mut().push(fraction);
    }

    fn is_cancelled(&self) -> bool {
        let reports = self.reports.borrow();
        self.cancel_from_start
            || self
                .cancel_after_reports
                .is_some_and(|count| reports.len() >= count)
            || self
                .cancel_at_fraction
                .is_some_and(|limit| reports.iter().any(|fraction| *fraction >= limit))
    }
}

/// `VocalAnalysisOutput` が、値の範囲の契約 (feature doc の `### 値の範囲`) と、f029 の読む側が受け付ける
/// 条件を満たすことを確かめる。 破っていれば panic する。
///
/// - 音符が元音源時刻の順で重ならず、`src.start < src.end <= pcm_len`
/// - 音符の始まりはフレームの境界 (ホップの倍数) にあり、音符のフレームはすべて `Voiced`
/// - ドリフトは音符のフレームだけが持つ
/// - 中心音高は有限、信頼度は 0.0 以上 1.0 以下
/// - 音量 (dBFS) は有限で、下限 -120.0 以上
/// - `vox_model::group_phrases` に音符を渡して panic しない
pub fn assert_output_invariants(output: &VocalAnalysisOutput, pcm_len: usize) {
    let frames = &output.frames;
    let hop = frames.hop() as usize;
    for (frame, loudness) in frames.loudness_db().iter().enumerate() {
        assert!(
            loudness.is_finite() && *loudness >= -120.0,
            "フレーム {frame}: 音量 {loudness} が有限でないか、下限 -120.0 を下回る"
        );
    }
    let mut in_note = vec![false; frames.len()];
    let mut previous_end = 0_u64;
    for (index, note) in output.notes.iter().enumerate() {
        let (start, end) = (note.src.start.0, note.src.end.0);
        assert!(start < end, "note {index}: start < end: {start}..{end}");
        assert!(
            end <= pcm_len as u64,
            "note {index}: end {end} が PCM の長さ {pcm_len} を超える"
        );
        assert!(
            previous_end <= start,
            "note {index}: 前の音符と重なるか順が違う: 前の end {previous_end}、start {start}"
        );
        previous_end = end;
        assert_eq!(
            start % hop as u64,
            0,
            "note {index}: start {start} がフレームの境界でない"
        );
        let first = start as usize / hop;
        let last_exclusive = (end as usize).div_ceil(hop);
        assert!(
            last_exclusive <= frames.len(),
            "note {index}: フレーム {last_exclusive} が解析のフレームの数 {} を超える",
            frames.len()
        );
        for (offset, inside) in in_note[first..last_exclusive].iter_mut().enumerate() {
            let frame = first + offset;
            assert_eq!(
                frames.class()[frame],
                FrameClass::Voiced,
                "note {index}: フレーム {frame} が Voiced でない"
            );
            *inside = true;
        }
        assert!(
            note.center.0.is_finite(),
            "note {index}: 中心音高が有限でない"
        );
        assert!(
            (0.0..=1.0).contains(&note.confidence),
            "note {index}: 信頼度が範囲外: {}",
            note.confidence
        );
    }
    for (frame, inside) in in_note.iter().enumerate() {
        assert_eq!(
            frames.drift()[frame].is_some(),
            *inside,
            "フレーム {frame}: ドリフトは音符のフレームだけが持つ"
        );
    }
    let notes: Vec<Note> = output
        .notes
        .iter()
        .enumerate()
        .map(|(index, note)| Note {
            id: NoteId(index as u64 + 1),
            src: note.src,
            center: Layered {
                base: note.center,
                manual: None,
            },
            modulation_scale: Layered {
                base: 1.0,
                manual: None,
            },
            drift_scale: Layered {
                base: 1.0,
                manual: None,
            },
            gain_db: Layered {
                base: 0.0,
                manual: None,
            },
            confidence: note.confidence,
            tags: note.tags.clone(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(note.src.start.0 as i64),
                    len: FrameCount(note.src.end.0 - note.src.start.0),
                },
                manual: None,
            },
            muted: false,
        })
        .collect();
    let _ = group_phrases(notes, frames.sample_rate());
}

/// 音符が正解 `truth` (開始 (秒)、終了 (秒)、中心音高 (セント)) と、精度の目標を満たすか。
/// 目標: 音符の数が同じ、始まりと終わりの誤差が 0.030 s 以下、中心音高の誤差が 10.0 セント以下。
/// 満たさなければ、違反を説明する文字列を返す。
pub fn matches_truth(
    output: &VocalAnalysisOutput,
    truth: &[(f64, f64, f64)],
    sample_rate: u32,
) -> Result<(), String> {
    let rate = f64::from(sample_rate);
    let found: Vec<(f64, f64, f64)> = output
        .notes
        .iter()
        .map(|note| {
            (
                note.src.start.0 as f64 / rate,
                note.src.end.0 as f64 / rate,
                note.center.0,
            )
        })
        .collect();
    if found.len() != truth.len() {
        return Err(format!(
            "音符の数が違う: 正解 {} 個、結果 {} 個 ({found:?})",
            truth.len(),
            found.len()
        ));
    }
    for (index, (want, got)) in truth.iter().zip(&found).enumerate() {
        if (got.0 - want.0).abs() > 0.030 {
            return Err(format!(
                "音符 {index} の始まりの誤差が 0.030 s を超える: 正解 {:.4} s、結果 {:.4} s",
                want.0, got.0
            ));
        }
        if (got.1 - want.1).abs() > 0.030 {
            return Err(format!(
                "音符 {index} の終わりの誤差が 0.030 s を超える: 正解 {:.4} s、結果 {:.4} s",
                want.1, got.1
            ));
        }
        if (got.2 - want.2).abs() > 10.0 {
            return Err(format!(
                "音符 {index} の中心音高の誤差が 10 セントを超える: 正解 {:.1}、結果 {:.1}",
                want.2, got.2
            ));
        }
    }
    Ok(())
}
