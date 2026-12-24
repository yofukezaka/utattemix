//! 自動補正の記録。

use std::collections::BTreeMap;

use crate::{BeatResolution, MusicalKey, TempoSection, TempoSections, TrackId};

/// 自動補正を最後に行ったときの記録。
#[derive(Debug, Clone, PartialEq)]
pub struct AutoPitchRecord {
    /// 補正したトラックごとの記録。
    pub tracks: BTreeMap<TrackId, TrackCorrection>,
    /// 再解析で自動の値 (`center.auto` か `timing.quantize`) を 1 つ以上消したなら真。
    pub reanalyzed: bool,
}

/// 補正の記録のトラックごとの項目。
#[derive(Debug, Clone, PartialEq)]
pub struct TrackCorrection {
    /// 補正したときの有効なキー。 キーなしで補正したなら `None`。
    pub key: Option<MusicalKey>,
    /// 補正したときの線。 タイミングを合わせていなければ `None`。
    pub timing: Option<TimingRecord>,
}

/// タイミングを合わせたときの線の記録。 有効なテンポの区切りと細かさ。
#[derive(Debug, Clone, PartialEq)]
pub struct TimingRecord {
    sections: TempoSections,
    resolution: BeatResolution,
}

impl TimingRecord {
    /// 区切りの時刻は、ボーカルの元音源時刻の秒。 `Auto` は `Sixteenth` にし、「判定のまま」の印は偽にそろえる
    /// (線の位置に関わらないため)。
    pub fn new(sections: TempoSections, resolution: BeatResolution) -> TimingRecord {
        let unmarked = sections.as_slice().iter().map(|section| TempoSection {
            on_detected_beats: false,
            ..*section
        });
        TimingRecord {
            sections: TempoSections::new(unmarked.collect())
                .expect("印を変えても区切りの条件は変わらない"),
            resolution: match resolution {
                BeatResolution::Auto => BeatResolution::Sixteenth,
                other => other,
            },
        }
    }

    pub fn sections(&self) -> &TempoSections {
        &self.sections
    }

    pub fn resolution(&self) -> BeatResolution {
        self.resolution
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Seconds;

    fn sections(on_detected_beats: bool) -> TempoSections {
        let section = |start: Option<f64>, bpm| TempoSection {
            start: start.map(Seconds),
            bpm,
            bar_start: Seconds(start.unwrap_or(0.25)),
            on_detected_beats,
        };
        TempoSections::new(vec![section(None, 120.0), section(Some(8.0), 90.0)])
            .expect("区切りを作れる")
    }

    #[test]
    fn a_timing_record_keeps_the_lines_with_auto_as_sixteenth_and_without_the_detected_mark() {
        for resolution in BeatResolution::ALL {
            let expected = match resolution {
                BeatResolution::Auto => BeatResolution::Sixteenth,
                other => other,
            };
            let record = TimingRecord::new(sections(true), resolution);
            assert_eq!(record.resolution(), expected, "{resolution:?}");
            assert_eq!(record.sections(), &sections(false), "{resolution:?}");
        }
    }
}
