//! トラックの時刻と画面の秒の対応。 ボーカル編集の描画と当たり判定が、時間の編集を反映した位置 (聞こえる位置) を
//! 求めるのに使う。

use std::sync::Arc;

use vox_core::{
    Note, OutputSpan, ResolvedNote, Seconds, SourceFrame, TimeMap, TrackFrame, TrackTimebase,
    VocalAnalysis,
};

/// トラックの時刻と画面の秒の対応: 開始位置補正 (`TrackTimebase`) と時間マップをまとめたもの。
#[derive(Clone)]
pub struct TrackTime {
    timebase: TrackTimebase,
    map: Arc<TimeMap>,
}

impl TrackTime {
    pub fn new(timebase: TrackTimebase, map: Arc<TimeMap>) -> TrackTime {
        TrackTime { timebase, map }
    }

    /// トラックのサンプルレート (Hz)。
    pub fn sample_rate(&self) -> u32 {
        self.timebase.sample_rate()
    }

    /// 元音源時刻の、画面の秒 (開始位置補正を含む)。
    ///
    /// 時間の編集がないトラックでは、`TrackTimebase::seconds_at_source` とビット単位で同じ値になる
    /// (時間マップは渡した値をそのまま返し、整数の和は `f64` で正確に表せる)。
    ///
    /// 描画は `seconds_at_sources` でまとめて求めるので、1 点の値はテストが読む。
    #[cfg(test)]
    pub fn seconds_at_source(&self, frame: SourceFrame) -> Seconds {
        self.seconds_at_output(self.map.output_at(frame.0 as f64))
    }

    /// 出力時刻 (開始位置補正を足す前) の、画面の秒。
    fn seconds_at_output(&self, output: f64) -> Seconds {
        Seconds((output + self.timebase.offset().0 as f64) / f64::from(self.sample_rate()))
    }

    /// 小さい順の元音源時刻の列の、画面の秒。 値は `seconds_at_source` とビット単位で同じで、時間マップを 1 回の走査で
    /// 写す (`TimeMap::outputs_at_ascending`)。 解析のフレームのように、多くの位置をまとめて求めるときに使う。
    pub fn seconds_at_sources(
        &self,
        frames: impl Iterator<Item = SourceFrame>,
    ) -> impl Iterator<Item = Seconds> {
        self.map
            .outputs_at_ascending(frames.map(|frame| frame.0 as f64))
            .map(|output| self.seconds_at_output(output))
    }

    /// 解決した後の範囲の、画面の秒の始まりと終わり。
    pub fn span_seconds(&self, span: OutputSpan) -> (Seconds, Seconds) {
        let start = span.start.0.saturating_add(self.timebase.offset().0);
        let end = start.saturating_add(i64::try_from(span.len.0).unwrap_or(i64::MAX));
        (
            self.timebase.seconds_at(TrackFrame(start)),
            self.timebase.seconds_at(TrackFrame(end)),
        )
    }

    /// 画面の秒の元音源時刻 (端数つき。 音源の外の値もそのまま)。
    pub fn source_position_at(&self, seconds: Seconds) -> f64 {
        let output = (seconds.0 - self.timebase.offset_seconds().0) * f64::from(self.sample_rate());
        self.map.source_at(output)
    }

    /// `analysis` の音符と、解決した結果の組 (音符の順)。
    ///
    /// 時間マップは同じ版の同じ音符から求めるので、解決した結果は音符と同じ順に同じ数だけある。 画面は描くたびに
    /// 全音符の位置を求めるので、識別子で探さず (`TimeMap::note` は線形の探索)、先頭から組にする。
    pub fn placed_notes<'a>(
        &'a self,
        analysis: &'a VocalAnalysis,
    ) -> impl Iterator<Item = (&'a Note, &'a ResolvedNote)> {
        let notes = || analysis.phrases.iter().flat_map(|phrase| phrase.notes());
        debug_assert_eq!(notes().count(), self.map.notes().len());
        notes().zip(self.map.notes()).inspect(|(note, resolved)| {
            debug_assert_eq!(note.id, resolved.id);
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use vox_core::{
        AnalysisFrames, AnalysisHash, Cents, FrameClass, FrameCount, FrameOffset, Layered, NoteId,
        Phrase, SourceRange, TimeMapInput, TimeMapParams, TimingLayers, TrackFrame,
        resolve_time_map,
    };

    use super::*;

    /// 元音源の `start..end` の音符。 `manual` は手で決めた (開始位置, 長さ)。
    fn note(id: u64, start: u64, end: u64, manual: Option<(i64, u64)>) -> Note {
        let layered = |base: f64| Layered {
            base,
            auto: None,
            manual: None,
        };
        let span = |start: i64, len: u64| OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        };
        Note {
            id: NoteId(id),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Layered {
                base: Cents(6000.0),
                auto: None,
                manual: None,
            },
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 1.0,
            tags: BTreeSet::new(),
            timing: TimingLayers {
                base: span(start as i64, end - start),
                manual: manual.map(|(start, len)| span(start, len)),
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    /// 音符 1 つずつのフレーズの解析結果。
    fn analysis_of(notes: Vec<Note>) -> VocalAnalysis {
        VocalAnalysis {
            frames: AnalysisHash([0; 32]),
            phrases: notes
                .into_iter()
                .map(|note| Arc::new(Phrase::new(vec![note]).expect("音符のあるフレーズ")))
                .collect(),
            next_note_id: NoteId(100),
        }
    }

    /// 48000 Hz、ホップ 240、2 秒 (400 フレーム) の全フレーム有声の解析のフレーム。
    fn voiced_frames() -> AnalysisFrames {
        AnalysisFrames::new(
            48000,
            240,
            1,
            vec![Some(Cents(6000.0)); 400],
            vec![None; 400],
            vec![1.0; 400],
            vec![-20.0; 400],
            vec![FrameClass::Voiced; 400],
        )
        .expect("列の長さがそろっている")
    }

    /// 48000 Hz で開始位置補正 `offset` のトラックの、長さ 96000 の音源の対応。
    fn track_time(
        offset: i64,
        analysis: &VocalAnalysis,
        frames: Option<&AnalysisFrames>,
    ) -> TrackTime {
        let map = resolve_time_map(&TimeMapInput {
            phrases: &analysis.phrases,
            frames,
            source_len: FrameCount(96000),
            sample_rate: 48000,
            params: &TimeMapParams::default(),
        });
        TrackTime::new(
            TrackTimebase::new(48000, FrameOffset(offset)),
            Arc::new(map),
        )
    }

    #[test]
    fn w2_without_a_time_edit_the_seconds_are_bit_identical_to_the_timebase() {
        let analysis = analysis_of(vec![note(1, 48000, 72000, None)]);
        // (開始位置補正, 元音源時刻, 秒)
        let cases: [(i64, u64, f64); 7] = [
            (0, 48000, 1.0),
            (0, 1, 1.0 / 48000.0),
            (24000, 48000, 1.5),
            (24000, 1, 24001.0 / 48000.0),
            (-24000, 48000, 0.5),
            (-24000, 1, -23999.0 / 48000.0),
            // 音源の長さより後ろ
            (-24000, 144_000, 2.5),
        ];
        for (offset, frame, seconds) in cases {
            let time = track_time(offset, &analysis, Some(&voiced_frames()));
            assert_eq!(
                time.seconds_at_source(SourceFrame(frame)).0.to_bits(),
                seconds.to_bits(),
                "補正 {offset}、元音源時刻 {frame}"
            );
        }
    }

    #[test]
    fn w2_the_span_and_the_source_position_add_and_remove_the_offset() {
        let analysis = analysis_of(vec![note(1, 48000, 72000, None)]);
        let span = OutputSpan {
            start: TrackFrame(48000),
            len: FrameCount(24000),
        };
        // (開始位置補正, 範囲の始まりと終わりの秒, 1.0 秒の元音源時刻)
        for (offset, (start, end), position) in [
            (0, (1.0, 1.5), 48000.0),
            (24000, (1.5, 2.0), 24000.0),
            (-72000, (-0.5, 0.0), 120_000.0),
        ] {
            let time = track_time(offset, &analysis, None);
            assert_eq!(
                time.span_seconds(span),
                (Seconds(start), Seconds(end)),
                "{offset}"
            );
            assert_eq!(time.source_position_at(Seconds(1.0)), position, "{offset}");
        }
        // 音源の外 (0 より前) もそのまま返す
        let time = track_time(72000, &analysis, None);
        assert_eq!(time.source_position_at(Seconds(1.0)), -24000.0);
    }

    #[test]
    fn w4_a_time_edit_maps_between_the_source_and_the_seconds() {
        // 音符 48000..72000 を +4800 動かす。 開始位置補正は 24000
        let analysis = analysis_of(vec![note(1, 48000, 72000, Some((52800, 24000)))]);
        let time = track_time(24000, &analysis, Some(&voiced_frames()));
        for (source, seconds) in [(48000, 1.6), (72000, 2.1)] {
            assert_eq!(
                time.seconds_at_source(SourceFrame(source)),
                Seconds(seconds)
            );
            // 秒を経るので、端数の丸めの分だけ違ってよい
            let position = time.source_position_at(Seconds(seconds));
            assert!(
                (position - source as f64).abs() < 1e-6,
                "{position} は {source} のはず"
            );
        }
    }

    #[test]
    fn w4_seconds_at_sources_is_bit_identical_to_the_one_by_one_conversion() {
        let analysis = analysis_of(vec![note(1, 48000, 72000, Some((52800, 24000)))]);
        for (offset, frames) in [
            (24000, Some(voiced_frames())),
            (-24000, Some(voiced_frames())),
            (12345, None),
        ] {
            let time = track_time(offset, &analysis, frames.as_ref());
            // ホップ 240 の列。 時間の編集の前後と、音源の長さより後ろを含む
            let sources = || (0..700u64).map(|index| SourceFrame(index * 240 + index % 3));
            let actual: Vec<u64> = time
                .seconds_at_sources(sources())
                .map(|seconds| seconds.0.to_bits())
                .collect();
            let expected: Vec<u64> = sources()
                .map(|source| time.seconds_at_source(source).0.to_bits())
                .collect();
            assert_eq!(actual, expected, "{offset}");
        }
    }

    #[test]
    fn placed_notes_pair_each_note_with_its_own_result() {
        // 音符が元音源時刻の順でない解析結果 (時間マップは恒等になる)
        let analysis = analysis_of(vec![
            note(7, 48000, 72000, Some((52800, 24000))),
            note(3, 0, 24000, None),
            note(5, 72000, 96000, None),
        ]);
        let time = track_time(0, &analysis, Some(&voiced_frames()));
        let pairs: Vec<(u64, u64, i64, u64)> = time
            .placed_notes(&analysis)
            .map(|(note, resolved)| {
                (
                    note.id.0,
                    resolved.id.0,
                    resolved.span.start.0,
                    resolved.span.len.0,
                )
            })
            .collect();
        assert_eq!(
            pairs,
            [(7, 7, 48000, 24000), (3, 3, 0, 24000), (5, 5, 72000, 24000),]
        );
    }
}
