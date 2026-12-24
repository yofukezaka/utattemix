//! テンポ、拍子、テンポの区切りと起点。

use std::sync::Arc;

use crate::{Estimated, Seconds, TrackId};

/// 区切りの始まりや小節の頭と、ある時刻を同じとみなす幅 (秒)。 起点の秒を足し引きするときの丸めを吸収する。
pub const SAME_TIME_SECONDS: f64 = 1e-6;

/// 拍子。 曲全体で 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeSignature {
    TwoFour,
    ThreeFour,
    #[default]
    FourFour,
    FiveFour,
    SixEight,
}

impl TimeSignature {
    /// 選べる拍子のすべて (表示する順)。
    pub const ALL: [TimeSignature; 5] = [
        TimeSignature::TwoFour,
        TimeSignature::ThreeFour,
        TimeSignature::FourFour,
        TimeSignature::FiveFour,
        TimeSignature::SixEight,
    ];

    /// 1 小節の拍の数 (拍子の分子)。
    pub fn beats_per_bar(self) -> u32 {
        match self {
            TimeSignature::TwoFour => 2,
            TimeSignature::ThreeFour => 3,
            TimeSignature::FourFour => 4,
            TimeSignature::FiveFour => 5,
            TimeSignature::SixEight => 6,
        }
    }

    /// 1 拍の音符 (拍子の分母)。
    pub fn beat_note(self) -> u32 {
        match self {
            TimeSignature::TwoFour
            | TimeSignature::ThreeFour
            | TimeSignature::FourFour
            | TimeSignature::FiveFour => 4,
            TimeSignature::SixEight => 8,
        }
    }

    /// `4/4` の形の表記。
    pub fn name(self) -> &'static str {
        match self {
            TimeSignature::TwoFour => "2/4",
            TimeSignature::ThreeFour => "3/4",
            TimeSignature::FourFour => "4/4",
            TimeSignature::FiveFour => "5/4",
            TimeSignature::SixEight => "6/8",
        }
    }
}

/// テンポの時刻の起点。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TempoOrigin {
    /// カラオケのトラック。 出力時刻は、そのトラックの開始位置補正の秒を足して求める。
    Track(TrackId),
    /// 固定の秒 (出力時刻)。
    Fixed(Seconds),
}

/// テンポの区切り。 時刻は起点を 0 とする秒。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoSection {
    /// 区切りの始まり。 最初の区切りだけ `None`。
    pub start: Option<Seconds>,
    /// 1 分あたりの 4 分音符の数。
    pub bpm: f64,
    /// 小節の頭の時刻。
    pub bar_start: Seconds,
    /// 拍の位置が「判定のまま」の印。
    pub on_detected_beats: bool,
}

/// 1 つ以上の区切りの列。 `new` の条件を満たすものだけを持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct TempoSections(Arc<[TempoSection]>);

impl TempoSections {
    /// 空、最初の区切りに始まりがある、2 つ目以降に始まりがない、始まりが増える順でない、BPM が有限の正の数でない、
    /// 時刻が有限でない、のどれかなら `None`。
    pub fn new(sections: Vec<TempoSection>) -> Option<TempoSections> {
        let (first, rest) = sections.split_first()?;
        if first.start.is_some() {
            return None;
        }
        // 2 つ目以降の始まりは、すべて有限で、前より後にある。
        let mut previous = f64::NEG_INFINITY;
        for section in rest {
            let start = section.start?.0;
            if !start.is_finite() || start <= previous {
                return None;
            }
            previous = start;
        }
        let values_are_valid = sections.iter().all(|section| {
            section.bpm.is_finite() && section.bpm > 0.0 && section.bar_start.0.is_finite()
        });
        values_are_valid.then(|| TempoSections(sections.into()))
    }

    pub fn as_slice(&self) -> &[TempoSection] {
        &self.0
    }

    /// 起点からの秒 `time` を含む区切りの番号。 始まりの 1 µs 前から含む。
    pub fn index_at(&self, time: Seconds) -> usize {
        // 最初の区切りは始まりを持たないので、いつも当てはまる
        self.0
            .iter()
            .rposition(|section| {
                section
                    .start
                    .is_none_or(|start| start.0 <= time.0 + SAME_TIME_SECONDS)
            })
            .unwrap_or(0)
    }

    /// すべての始まりと小節の頭に `delta` を足した列。 結果が `new` の条件を満たさなければ `None`。
    pub fn shifted(&self, delta: Seconds) -> Option<TempoSections> {
        let shift = |time: Seconds| Seconds(time.0 + delta.0);
        let sections = self.0.iter().map(|section| TempoSection {
            start: section.start.map(shift),
            bar_start: shift(section.bar_start),
            ..*section
        });
        TempoSections::new(sections.collect())
    }
}

impl Estimated<TempoSections> {
    /// 有効な区切りの列。 手の値があればそれ、なければ判定値。
    pub fn effective(&self) -> Option<&TempoSections> {
        self.manual.as_ref().or(self.detected.as_ref())
    }
}

/// 曲のテンポ。
#[derive(Debug, Clone, PartialEq)]
pub struct SongTempo {
    pub origin: TempoOrigin,
    /// 区切りの列の判定値と手の値。 起点は 2 つの層で共有する。
    pub layers: Estimated<TempoSections>,
    pub time_signature: TimeSignature,
}

impl Default for SongTempo {
    fn default() -> Self {
        SongTempo {
            origin: TempoOrigin::Fixed(Seconds(0.0)),
            layers: Estimated::default(),
            time_signature: TimeSignature::default(),
        }
    }
}

/// 有効な区切りの列と起点。
#[derive(Debug, Clone, PartialEq)]
pub struct TempoMap {
    pub origin: TempoOrigin,
    pub sections: TempoSections,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::fixtures;

    fn section(start: Option<f64>, bpm: f64, bar_start: f64) -> TempoSection {
        TempoSection {
            start: start.map(Seconds),
            bpm,
            bar_start: Seconds(bar_start),
            on_detected_beats: false,
        }
    }

    fn accepted(sections: &[TempoSection]) -> bool {
        TempoSections::new(sections.to_vec()).is_some()
    }

    #[test]
    fn time_signature_names_follow_the_order_of_all() {
        assert_eq!(
            TimeSignature::ALL.map(TimeSignature::name),
            ["2/4", "3/4", "4/4", "5/4", "6/8"]
        );
        assert_eq!(TimeSignature::default().name(), "4/4");
    }

    #[test]
    fn tempo_sections_new_rejects_invalid_sections() {
        let first = section(None, 120.0, 0.0);
        assert!(!accepted(&[]));
        assert!(accepted(&[first]));
        // 始まりは増える順。
        assert!(!accepted(&[
            first,
            section(Some(10.0), 120.0, 10.0),
            section(Some(10.0), 120.0, 10.0)
        ]));
        assert!(accepted(&[
            first,
            section(Some(10.0), 120.0, 10.0),
            section(Some(10.5), 120.0, 10.5)
        ]));
        assert!(!accepted(&[
            first,
            section(Some(10.5), 120.0, 10.5),
            section(Some(10.0), 120.0, 10.0)
        ]));
        // BPM は有限の正の数。
        for bpm in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(!accepted(&[section(None, bpm, 0.0)]), "{bpm}");
        }
        assert!(accepted(&[section(None, f64::MIN_POSITIVE, 0.0)]));
        // 最初の区切りだけ始まりを持たない。
        assert!(!accepted(&[section(Some(0.0), 120.0, 0.0)]));
        assert!(!accepted(&[first, section(None, 120.0, 0.0)]));
        // 時刻は有限。
        assert!(!accepted(&[section(None, 120.0, f64::NAN)]));
        assert!(!accepted(&[section(None, 120.0, f64::INFINITY)]));
        assert!(!accepted(&[first, section(Some(f64::NAN), 120.0, 0.0)]));
        assert!(!accepted(&[
            first,
            section(Some(f64::INFINITY), 120.0, 0.0)
        ]));
    }

    #[test]
    fn tempo_sections_keep_the_given_sections() {
        let given = [section(None, 120.0, 0.25), section(Some(8.0), 90.0, 8.5)];
        let sections = fixtures::expect_some(
            TempoSections::new(given.to_vec()),
            "区切りは 2 つとも正しい",
        );
        assert_eq!(sections.as_slice(), given);
    }

    #[test]
    fn tempo_sections_shifted_adds_to_starts_and_bar_starts_and_checks_again() {
        let marked = TempoSection {
            on_detected_beats: true,
            ..section(Some(8.0), 90.0, 8.5)
        };
        let sections = fixtures::expect_some(
            TempoSections::new(vec![section(None, 120.0, 0.25), marked]),
            "区切りは 2 つとも正しい",
        );
        let shifted = fixtures::expect_some(sections.shifted(Seconds(2.0)), "ずらせる");
        assert_eq!(
            shifted.as_slice(),
            [
                section(None, 120.0, 2.25),
                TempoSection {
                    on_detected_beats: true,
                    ..section(Some(10.0), 90.0, 10.5)
                }
            ]
        );
        assert_eq!(sections.shifted(Seconds(f64::INFINITY)), None);
        // 丸めで始まりが並ぶと、増える順でなくなる。
        let close = fixtures::expect_some(
            TempoSections::new(vec![
                section(None, 120.0, 0.0),
                section(Some(1.0), 120.0, 1.0),
                section(Some(2.0), 120.0, 2.0),
            ]),
            "区切りは 3 つとも正しい",
        );
        assert_eq!(close.shifted(Seconds(1e17)), None);
    }

    #[test]
    fn song_tempo_default_is_fixed_zero_unestimated_four_four() {
        let tempo = SongTempo::default();
        assert_eq!(tempo.origin, TempoOrigin::Fixed(Seconds(0.0)));
        assert_eq!(tempo.layers.detected, None);
        assert_eq!(tempo.layers.manual, None);
        assert_eq!(tempo.time_signature, TimeSignature::FourFour);
    }
}
