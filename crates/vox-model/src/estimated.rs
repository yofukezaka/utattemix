//! 判定値と手の値の 2 層。

/// 判定値と手の値。 どちらもない場合がある。 有効な値は、手の値があればそれ、なければ判定値とする。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimated<D, M = D> {
    /// 解析で判定した値。
    pub detected: Option<D>,
    /// 手で決めた値。
    pub manual: Option<M>,
}

// `derive(Default)` は `D`・`M` にも `Default` を求めるので、手で実装する。
impl<D, M> Default for Estimated<D, M> {
    fn default() -> Self {
        Estimated {
            detected: None,
            manual: None,
        }
    }
}

impl<D, M> Estimated<D, M> {
    /// 「推定」と表示するか。 判定値があり、手の値がない。
    pub fn is_estimated(&self) -> bool {
        self.detected.is_some() && self.manual.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::fixtures;
    use crate::{KeyChoice, KeyMode, MusicalKey, SongKey, SongTempo, TempoSection, TempoSections};

    fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
        fixtures::expect_some(MusicalKey::new(tonic, mode), "キー")
    }

    /// 区切り 1 つのテンポ。
    fn sections(bpm: f64) -> TempoSections {
        let section = TempoSection {
            start: None,
            bpm,
            bar_start: crate::Seconds(0.0),
            on_detected_beats: false,
        };
        fixtures::expect_some(TempoSections::new(vec![section]), "区切り")
    }

    #[test]
    fn m1_song_key_effective_value_and_estimated_mark() {
        let e_major = key(4, KeyMode::Major);
        let detected = Some([e_major, key(1, KeyMode::Minor), key(11, KeyMode::Major)]);
        let a_minor = key(9, KeyMode::Minor);
        // (判定値, 手の値, 有効な値, 推定)
        let cases = [
            (None, None, None, false),
            (detected, None, Some(e_major), true),
            (detected, Some(KeyChoice::NoKey), None, false),
            (None, Some(KeyChoice::Key(a_minor)), Some(a_minor), false),
        ];
        for (detected, manual, effective, estimated) in cases {
            let song_key = SongKey { detected, manual };
            assert_eq!(song_key.effective(), effective, "{song_key:?}");
            assert_eq!(song_key.is_estimated(), estimated, "{song_key:?}");
        }
        // 手で選んだ「キーなし」と未判定は区別する。
        assert_ne!(
            SongKey {
                detected: None,
                manual: Some(KeyChoice::NoKey)
            },
            SongKey::default()
        );
        assert_eq!(
            SongKey::default(),
            SongKey {
                detected: None,
                manual: None
            }
        );
    }

    #[test]
    fn m1_song_tempo_layers_effective_value_and_estimated_mark() {
        // (判定値の BPM, 手の値の BPM, 有効な値の BPM, 推定)
        let cases = [
            (None, None, None, false),
            (Some(120.0), None, Some(120.0), true),
            (Some(120.0), Some(90.0), Some(90.0), false),
            (None, Some(90.0), Some(90.0), false),
        ];
        for (detected, manual, effective, estimated) in cases {
            let tempo = SongTempo {
                layers: Estimated {
                    detected: detected.map(sections),
                    manual: manual.map(sections),
                },
                ..SongTempo::default()
            };
            assert_eq!(
                tempo.layers.effective().map(|s| s.as_slice()[0].bpm),
                effective,
                "{detected:?} {manual:?}"
            );
            assert_eq!(
                tempo.layers.is_estimated(),
                estimated,
                "{detected:?} {manual:?}"
            );
        }
    }
}
